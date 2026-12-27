//! The agencies of the retail site, as far as the partner API has to know them: some of the bookings here are theirs.
//!
//! On the portal an operator cancels such a booking like any other. But the agency has paid for it from an account of
//! its own, and gets its money back there. Only the retail site knows how, and this crate does not know the retail
//! site. So the application puts [`Agencies`] into the API, and the endpoints an operator can cancel through tell it.
//!
//! An operator can also search as an agency or a client, and only the retail site knows who they are and what an agency
//! pays.
//!
//! A partner can never cancel the booking of an agency, nor be somebody else. So for partners nothing of this happens,
//! over gRPC neither.

use std::sync::Arc;

use abeds_auth::Principal;
use abeds_auth::portal::PortalPrincipal;
pub use abeds_db::operator_actions::{Action, OperatorAction};
use abeds_foundation::error::ApiError;
pub use abeds_search::act_as::Subject;
use abeds_search::{Answer, Revision};
use axum::Extension;
use serde_json::value::RawValue;
use tonic::async_trait;

#[async_trait]
pub trait Agencies: Send + Sync {
    /// Refunds the agency behind the booking, and says how that ended. `None` when no agency made it.
    ///
    /// It cannot fail, because the booking is cancelled already and the operator has to learn that.
    async fn follow(&self, cancellation: OperatorAction) -> Option<&'static str>;

    /// Whom the operator wants to search as. `named` is what their browser sent. A viewer is refused.
    async fn subject(&self, operator: &PortalPrincipal, named: &str) -> Result<Subject, ApiError>;

    /// What the subject would see of a search that ran as them, for `act_as` in the answer.
    async fn seen_by(
        &self,
        operator: &PortalPrincipal,
        subject: &Subject,
        found: &Arc<Revision>,
        answer: &Answer<'_>,
    ) -> Result<Box<RawValue>, ApiError>;
}

/// What an endpoint takes. An API without a retail site has none.
pub(crate) type Told = Option<Extension<Arc<dyn Agencies>>>;

/// Tells the retail site about a cancellation, if it was one of an operator. The text is for `retail_settlement` in the
/// answer, and empty when there is nothing to say.
pub(crate) async fn tell(
    agencies: Told,
    caller: &Principal,
    cancellation: impl FnOnce(String) -> OperatorAction,
) -> String {
    let (Some(Extension(agencies)), Principal::Portal(operator)) = (agencies, caller) else {
        return String::new();
    };
    let settlement = agencies.follow(cancellation(operator.username.clone())).await;
    settlement.unwrap_or_default().to_owned()
}
