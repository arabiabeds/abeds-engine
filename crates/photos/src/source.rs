//! Fetches a photo from where its supplier keeps it.
//!
//! The address comes from a supplier, so the rule for the addresses of our clients' servers holds here too: nothing in our
//! own network is asked, also not by a redirect.

use std::sync::Arc;
use std::time::Duration;

use abeds_webhooks::Network;
use laravel::http::StatusCode;
use laravel::http::client::{Client, reqwest};
use laravel::stream::TryStreamExt as _;
use laravel::task;
use reqwest::redirect::Policy;
use tokio::io::AsyncWriteExt as _;
use url::Url;

use crate::folder::{Folder, Kept, Key};
use crate::kind::Kind;

/// For all of it, from the first connection to the last byte.
const PATIENCE: Duration = Duration::from_secs(15);
const LARGEST: u64 = 15 << 20;

/// What a host has under an address.
pub(crate) enum Found {
    Photo(Kept),
    /// No photo, and how we know. It will have none tomorrow either, while an error can be over in a moment.
    Nothing(String),
}

pub(crate) struct Source {
    http: Client,
    network: Network,
}

impl Source {
    pub fn new(network: Network) -> Self {
        let ours = network.clone();
        let http = Client::new()
            .user_agent("ArabiaBeds-ImageCDN/1.0")
            .configure_transport(move |transport| {
                let network = ours.clone();
                transport
                    // A proxy would connect for us, and to anywhere.
                    .no_proxy()
                    .dns_resolver(Arc::new(ours.clone()))
                    .redirect(Policy::custom(move |next| match network.check_literal(next.url()) {
                        Ok(()) => Policy::default().redirect(next),
                        Err(refusal) => next.error(refusal),
                    }))
            });
        Self { http, network }
    }

    /// Fetches the photo into the folder. It is written as it comes, so the memory holds none of them.
    pub async fn fetch(&self, source: &str, folder: &Folder, key: Key) -> laravel::Result<Found> {
        task::timeout(PATIENCE, self.fetch_patiently(source, folder, key)).await?
    }

    async fn fetch_patiently(&self, source: &str, folder: &Folder, key: Key) -> laravel::Result<Found> {
        self.network.check_literal(&Url::parse(source)?)?;
        let answer = self.http.get(source).accept("image/*").stream().await?;
        let status = answer.status();
        if status.is_client_error() {
            return Ok(Found::Nothing(format!("HTTP {status}")));
        }
        if status != StatusCode::OK {
            return Err(laravel::Error::msg(format!("HTTP {status}")));
        }

        let mut draft = folder.draft(key).await?;
        let (mut start, mut size) = (Vec::with_capacity(Kind::LENGTH), 0);
        let mut chunks = answer.chunks();
        while let Some(chunk) = chunks.try_next().await? {
            size += chunk.len() as u64;
            if size > LARGEST {
                return Ok(Found::Nothing(format!("more than {LARGEST} bytes")));
            }
            start.extend(chunk.iter().take(Kind::LENGTH - start.len()));
            if start.len() == Kind::LENGTH && Kind::of(&start).is_none() {
                break;
            }
            draft.file.write_all(&chunk).await?;
        }
        let Some(kind) = Kind::of(&start) else {
            return Ok(Found::Nothing("a file that is no photo".to_owned()));
        };
        draft.file.flush().await?;
        let path = draft.finish().await?;
        Ok(Found::Photo(Kept { path, kind, size }))
    }
}
