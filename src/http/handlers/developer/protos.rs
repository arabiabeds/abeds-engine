//! The gRPC contract. It is one contract in several files, which name each other, so a client needs all of them.

use abeds_foundation::error::ApiError;
use abeds_partner_api::PROTOS;
use laravel::http::Download;
use laravel::prelude::*;

use super::archive;
use crate::http::answers::refused;

pub async fn index() -> laravel::Result<Download> {
    let files = PROTOS.map(|(path, text)| (path.to_owned(), text.as_bytes().to_vec()));
    archive("abeds-protos.zip", files.into()).await
}

pub async fn show(Params(name): Params<String>) -> laravel::Result<Download> {
    let file = PROTOS
        .into_iter()
        .find(|(path, _)| path.rsplit('/').next() == Some(&*name));
    let (_, text) = file.ok_or_else(|| {
        let message = format!("there is no proto file {name}; /dev/proto/abeds-protos.zip has the whole contract");
        refused(ApiError::not_found(message))
    })?;
    Ok(Download::new(name, text).with_header("content-type", "text/plain; charset=utf-8"))
}
