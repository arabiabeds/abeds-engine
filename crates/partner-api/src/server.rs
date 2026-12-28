//! The gRPC listener that the application starts next to its own server.
//!
//! No proxy in front is relied on to get rid of dead clients, because the route of gRPC goes around the proxy's own
//! limits. So they are asked from here whether they are still there.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use tokio::net::TcpListener;
use tonic::service::Routes;
use tonic::transport::Server;
use tonic::transport::server::TcpIncoming;

/// How often a client is asked whether it is still there, and how long it may take to say so.
const STILL_THERE: Duration = Duration::from_secs(60);
const ANSWERS_WITHIN: Duration = Duration::from_secs(20);

/// The port, taken before anything is served so that a taken port fails the start.
#[derive(Debug)]
pub struct Listener(TcpListener);

impl Listener {
    pub async fn bind(address: SocketAddr) -> io::Result<Self> {
        let listener = TcpListener::bind(address).await;
        let listener =
            listener.map_err(|error| io::Error::new(error.kind(), format!("the gRPC port {address}: {error}")));
        Ok(Self(listener?))
    }

    /// Where the listener is. This matters for port 0, which means any free one.
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.0.local_addr()
    }

    /// Serves until SIGTERM or Ctrl+C, then stops accepting and finishes the requests in progress.
    ///
    /// There is no deadline here: the caller drops the future at its own.
    pub async fn serve(self, routes: Router) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let incoming = TcpIncoming::from(self.0).with_nodelay(Some(true));
        let server = Server::builder()
            .http2_keepalive_interval(Some(STILL_THERE))
            .http2_keepalive_timeout(Some(ANSWERS_WITHIN))
            .add_routes(Routes::from(routes))
            .serve_with_incoming_shutdown(incoming, terminate()?);
        Ok(server.await?)
    }
}

/// Resolves on the signals the framework's own server stops on, which it does not share.
fn terminate() -> io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
    })
}
