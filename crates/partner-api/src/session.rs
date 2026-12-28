//! Whose session a request of REST or gRPC belongs to. What is recorded of it is in
//! [`abeds_sessionlog::step`].

use abeds_auth::Principal;
use abeds_sessionlog::step::continue_named;
use abeds_sessionlog::{Kind, NewSession, Recorder, Store};

/// Puts endpoints into the session log, or only names a session when there is no log.
#[derive(Clone)]
pub struct Sessions(pub Option<Store>);

impl Sessions {
    /// The recorder of one request, in the session it named or in a new one of this kind. `None` when
    /// nothing is logged.
    pub(crate) async fn begin(&self, kind: Kind, caller: &Principal, named: &str) -> Option<Recorder> {
        let recorder = Recorder::new(self.0.clone()?, new_session(kind, caller));
        continue_named(&recorder, named.trim()).await;
        Some(recorder)
    }
}

fn new_session(kind: Kind, caller: &Principal) -> NewSession {
    NewSession {
        kind,
        principal: caller.commerce_tenant(),
        client_id: match caller {
            Principal::Portal(_) => String::new(),
            Principal::Partner(_) | Principal::InternalToken(_) => caller.commerce_tenant(),
        },
        organization_id: match caller {
            Principal::Portal(user) => user.effective_organization_id().or(user.organization_id),
            _ => caller.organization_id(),
        }
        .unwrap_or_default(),
    }
}
