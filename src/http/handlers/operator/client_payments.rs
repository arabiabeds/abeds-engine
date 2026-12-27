//! What a client of the partner API paid us.

use abeds_auth::internal::Operator;
use abeds_db::clients::Payment;
use abeds_retail::{ClientAccount, RetailService};
use axum::Extension;
use laravel::prelude::*;
use serde::Serialize;

use crate::http::answers::{answer, id, ok};
use crate::http::operator::read;

#[derive(Serialize)]
struct Payments {
    total: usize,
    payments: Vec<Payment>,
}

/// A payment, and where the client stands with it.
#[derive(Serialize)]
struct Recorded {
    payment: Payment,
    client: ClientAccount,
}

pub async fn index(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(client): Params<String>,
) -> laravel::Result<Response> {
    let client_id = id("client_id", &client)?;
    let payments = service.desk(&operator).client_payments(client_id).await?;
    ok(&Payments {
        total: payments.len(),
        payments,
    })
}

pub async fn store(
    service: Inject<RetailService>,
    Extension(operator): Extension<Operator>,
    Params(client): Params<String>,
    request: Request,
) -> laravel::Result<Response> {
    let client_id = id("client_id", &client)?;
    let form = read(&request)?;
    let (payment, client) = service.desk(&operator).record_client_payment(client_id, form).await?;
    answer(StatusCode::CREATED, &Recorded { payment, client })
}
