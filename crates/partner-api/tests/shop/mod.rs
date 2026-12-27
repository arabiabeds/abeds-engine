//! What the search tests of REST and gRPC share: the engine on the clone with its made-up suppliers, a
//! session log, and the keys. Every key is synthetic.

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use abeds_auth::{Client, Clients, Mode, Modules, Secret};
use abeds_foundation::seal::Sealer;
use abeds_partner_api::search::{PartnerImages, Searches};
use abeds_partner_api::session::Sessions;
use abeds_search::{Connections, SearchService};
use abeds_sessionlog::store::{LoggedEntry, LoggedSession};
use abeds_sessionlog::{SessionId, Store};
use abeds_supplier::{
    Booking, BookingRequest, CancelQuote, CancelResult, CreateFailure, Offer, Quote, Reference, RevalidationRequest,
    SearchRequest, Snapshot, Supplier,
};
use async_trait::async_trait;
use jiff::Timestamp;
use laravel::db::DatabaseManager;
use laravel::{Application, Result};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha512};

use crate::made_up::MadeUp;
use crate::{golden, made_up};

pub struct Shop {
    pub service: Arc<SearchService>,
    pub log: Store,
    pub images: PartnerImages,
    _directory: tempfile::TempDir,
}

/// Noon of the day the answers were recorded on.
pub fn clock() -> Timestamp {
    static NOW: OnceLock<Timestamp> = OnceLock::new();

    *NOW.get_or_init(|| {
        let lines = golden::lines::<Value>("http.jsonl.gz");
        let today = lines[0]["today"].as_str().unwrap();
        format!("{today}T12:00:00Z").parse().unwrap()
    })
}

pub fn clients() -> Arc<Clients> {
    Arc::new(Clients::new(
        [
            "key-free",
            "key-some",
            "key-unknown",
            "key-nothing",
            "key-test",
            "key-content",
        ]
        .map(|key| Client {
            key: key.to_owned(),
            secret: Secret::new(format!("secret of {key}")),
            mode: if key == "key-test" { Mode::Test } else { Mode::Live },
            name: key.to_owned(),
            modules: Modules::parse(if key == "key-content" { "content" } else { "" }).unwrap(),
            organization_id: 1,
        }),
    ))
}

/// A signed `authorization` for a key.
pub fn signed(key: &str) -> String {
    let now = Timestamp::now().as_second();
    let signature = hex::encode(Sha512::digest(format!("{key}secret of {key}{now}")));
    format!("ABEDS apikey={key},signature={signature},timestamp={now}")
}

impl Shop {
    pub async fn open(app: &Application) -> Result<Self> {
        let directory = tempfile::tempdir()?;
        let databases = app.resolve::<DatabaseManager>().await.into();
        let sealer = Sealer::new("BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=")?;
        let settings = abeds_sessionlog::store::Settings::new(directory.path());
        Ok(Self {
            service: made_up::service().await?,
            log: Store::open(databases, sealer, settings).await?,
            images: PartnerImages::default(),
            _directory: directory,
        })
    }

    pub fn sessions(&self) -> Sessions {
        Sessions(Some(self.log.clone()))
    }

    pub fn searches(&self, ceiling: Duration) -> Arc<Searches> {
        Arc::new(Searches {
            service: self.service.clone(),
            clock,
            ceiling,
            images: self.images.clone(),
        })
    }

    /// Leaves two suppliers: one answers at once and one never. Both sell through the
    /// main account, so the key must not be bound to one of its own.
    pub fn with_an_endless_supplier(&self) {
        let answers = MadeUp {
            code: "hyperguest",
            account: 0,
            is_by_room: false,
            delay: Duration::ZERO,
            rooms: Arc::default(),
        };
        let mut connections = Connections::default();
        connections.insert_main(1, Arc::new(Endless));
        connections.insert_main(1, Arc::new(answers));
        self.service.change(|setup| setup.connections = Arc::new(connections));
    }

    /// The text without what differs each time. Every handle is looked up as a quote does it and
    /// replaced by the supplier's own rate id, which is what the recorded answers have.
    pub fn comparable(&self, tenant: &str, text: &str) -> String {
        let mut parts: Vec<String> = text.split('"').map(str::to_owned).collect();
        for part in &mut parts {
            if part.len() == 32 && part.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                let live = self.service.offer(tenant, part, Timestamp::MIN);
                let live = live.unwrap_or_else(|| panic!("{part} is shown but cannot be quoted"));
                let found = live.found();
                *part = match found.bed {
                    0 => found.offer.rate_id.to_owned(),
                    bed => format!("{}+{bed}", found.offer.rate_id),
                };
            }
        }
        for at in 1..parts.len() {
            if parts[at - 1].ends_with("_ms") {
                let end = parts[at].find([',', '}']).unwrap();
                parts[at] = format!(":0{}", &parts[at][end..]);
            }
        }
        parts.join("\"")
    }

    /// A session as the Go recorder writes it.
    pub async fn logged(&self, id: &str) -> Result<Value> {
        let (session, recorded) = self.ended(id).await?;
        let mut entries = Vec::new();
        for entry in recorded {
            if entry.name.starts_with("fanout:") {
                continue;
            }
            let body = self.log.body(&session, entry.seq).await?.unwrap_or_default();
            let body = String::from_utf8(body).unwrap();
            if let Some(first) = entry.meta.get("first_event_ms") {
                assert!(first.as_u64().unwrap() > 0);
            }
            let mut meta = json!(entry.meta).to_string();
            meta = meta.replace("api.example", "<host>");
            let mut meta: Value = serde_json::from_str(&nameless(&self.comparable("", &meta))).unwrap();
            if let Some(events) = meta.get_mut("events_sent") {
                assert!(events.as_u64().unwrap() > 0);
                *events = "some".into();
            }
            entries.push(json!({
                "step": entry.step,
                "kind": entry.kind,
                "name": entry.name,
                "status": entry.status,
                "content_type": entry.content_type,
                "meta": meta,
                "body": self.comparable(&session.principal, &body),
            }));
        }
        Ok(json!({
            "kind": session.kind,
            "status": session.status,
            "client_id": session.client_id,
            "principal": session.principal,
            "steps": session.steps,
            "summary": session.summary,
            "entries": entries,
        }))
    }

    /// A session whose last step has its answer in the log. A stream writes it after its client has
    /// everything.
    pub async fn ended(&self, id: &str) -> Result<(LoggedSession, Vec<LoggedEntry>)> {
        self.ended_after(id, 1).await
    }

    /// The same for a session with at least this many steps.
    pub async fn ended_after(&self, id: &str, steps: i64) -> Result<(LoggedSession, Vec<LoggedEntry>)> {
        for _ in 0..2000 {
            self.log.flush().await;
            let session = self.log.find(&SessionId::parse(id).unwrap()).await?.unwrap();
            let entries = self.log.entries(&session).await?;
            let last = entries.last().unwrap();
            if last.kind == "client_response" && session.steps == last.step && last.step >= steps {
                return Ok((session, entries));
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        panic!("the last step of {id} has no answer in the log");
    }
}

/// The text without the ids of sessions, which are new each time.
pub fn nameless(text: &str) -> String {
    let length = SessionId::mint(Timestamp::UNIX_EPOCH).as_str().len() - "ses_".len();
    let mut parts = text.split("ses_");
    let mut nameless = parts.next().unwrap().to_owned();
    for part in parts {
        nameless.push_str("<session>");
        nameless.push_str(&part[length..]);
    }
    nameless
}

/// A supplier that never answers.
struct Endless;

#[async_trait]
impl Supplier for Endless {
    fn code(&self) -> &str {
        "expedia"
    }

    fn max_codes_per_request(&self) -> usize {
        100
    }

    async fn search(&self, _: &SearchRequest<'_>) -> abeds_supplier::Result<Vec<Offer>> {
        std::future::pending().await
    }
    async fn revalidate(&self, _: &[u8], _: &RevalidationRequest) -> abeds_supplier::Result<Quote> {
        unreachable!()
    }
    async fn create(&self, _: &[u8], _: &BookingRequest) -> Result<Booking, Box<CreateFailure>> {
        unreachable!()
    }
    async fn retrieve(&self, _: &Reference) -> abeds_supplier::Result<Option<Snapshot>> {
        unreachable!()
    }
    async fn cancellation_quote(&self, _: &Reference) -> abeds_supplier::Result<CancelQuote> {
        unreachable!()
    }
    async fn cancel(&self, _: &Reference, _: &str) -> abeds_supplier::Result<CancelResult> {
        unreachable!()
    }
}
