//! What an agency sends to prove its point.

use abeds_retail::RetailService;
use laravel::http::Download;
use laravel::http::header::{CACHE_CONTROL, X_CONTENT_TYPE_OPTIONS};
use laravel::prelude::*;

use crate::http::retail::{Agent, answer, id, read_up_to};

/// 5 MB of file are about 7 MB of base64. The route takes no more either.
pub const MAX_BODY: usize = 8 << 20;

pub async fn store(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params(dispute): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let id = id("dispute_id", &dispute)?;
    let evidence = read_up_to(MAX_BODY, &request)?;
    let dispute = service.add_evidence(&who, id, evidence).await?;
    answer(StatusCode::CREATED, &dispute)
}

/// Always a file to save: a browser must not run what somebody sent.
pub async fn show(
    service: Inject<RetailService>,
    who: Authenticated<Agent>,
    Params((dispute, file)): Params<(String, String)>,
) -> laravel::Result<Response> {
    let id_of_dispute = id("dispute_id", &dispute)?;
    let file = service.evidence(&who, id_of_dispute, id("file_id", &file)?).await?;
    let response = Download::new(file.filename, file.data).into_response();
    Ok(response
        .with_header(X_CONTENT_TYPE_OPTIONS, "nosniff")
        .with_header(CACHE_CONTROL, "private, no-store"))
}
