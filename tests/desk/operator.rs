//! An operator who works with a booking on the portal, over the partner API.

use abeds_auth::portal::Session;
use abeds_auth::session::SessionKey;
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use laravel::http::Method;
use laravel::testing::prelude::*;

/// The portal's users have other names on the clone than at the recorder.
pub struct Operator {
    pub name: String,
    cookie: String,
    app: Application,
}

impl Operator {
    pub async fn sign_in(app: &Application) -> laravel::Result<Self> {
        let name = db::query!(
            "SELECT username FROM own_portal.portal_users WHERE role = 'operator' AND status = 'active' ORDER BY id LIMIT 1"
        );
        let name = name.scalar::<String>().await?.unwrap();
        let session = Session {
            username: name.clone(),
            expires_at: Timestamp::now() + SignedDuration::from_hours(1),
            selected_organization_id: None,
        };
        Ok(Self {
            name,
            cookie: format!(
                "abeds_session={}",
                session.seal(&SessionKey::new("synthetic-session-secret"))
            ),
            app: app.clone(),
        })
    }

    pub async fn send(&self, method: &str, target: &str, body: &str) -> (u16, String) {
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        let request = self
            .app
            .request(method, format!("http://portal.parity.example{target}"));
        let request = request.header("cookie", &self.cookie);
        let response = request.body(body.to_owned()).await;
        (response.status().as_u16(), response.text())
    }
}
