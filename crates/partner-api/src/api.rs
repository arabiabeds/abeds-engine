//! What one deployment offers partners: the endpoints of the modules it serves, over REST and gRPC.
//!
//! A module that is not served here does not exist for anybody: its paths are unknown and its gRPC
//! service cannot be found. That a partner has not bought a module is another matter, which the
//! guard and the gate decide per caller.

use std::sync::Arc;

use abeds_auth::{Module, Modules};
use axum::{Extension, Router};
use tonic::service::Routes;
use tonic::service::interceptor::InterceptedService;
use tonic_reflection::server::Builder;

use crate::agencies::Agencies;
use crate::booking::Bookings;
use crate::content::Contents;
use crate::grpc::Gate;
use crate::rest::gateway;
use crate::rest::guard::Guard;
use crate::search::Searches;
use crate::session::Sessions;
use crate::webhooks::Hooks;
use crate::{grpc, pb, rest};

pub struct Api {
    pub guard: Arc<Guard>,
    pub searches: Arc<Searches>,
    pub contents: Arc<Contents>,
    pub bookings: Bookings,
    pub hooks: Hooks,
    pub sessions: Sessions,
    pub modules: Modules,
    /// Whether clients come over HTTPS, so that browsers can be told to stay with it.
    pub https: bool,
    /// The retail site of this deployment, if it has one.
    pub agencies: Option<Arc<dyn Agencies>>,
    /// Whether a gRPC client can ask which services and messages there are.
    pub reflection: Reflection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reflection {
    Off,
    /// For callers with a valid key.
    SignedIn,
    /// For everybody. The answer is no secret: partners get the same `.proto` files.
    Open,
}

impl Api {
    pub fn rest(&self) -> Router {
        let guard = &self.guard;
        let mut routes = rest::meta::routes(self.searches.clone(), guard).merge(rest::oauth::routes(&guard.clients));
        if self.modules.allow(Module::Content) {
            routes = routes.merge(rest::content::routes(self.contents.clone(), guard));
        }
        if self.modules.allow(Module::Geography) {
            routes = routes.merge(rest::geography::routes(guard));
        }
        if self.modules.allow(Module::Search) {
            routes = routes.merge(rest::search::routes(self.searches.clone(), guard, &self.sessions));
        }
        if self.modules.allow(Module::Booking) {
            routes = routes.merge(rest::booking::routes(self.bookings.clone(), guard, &self.sessions));
            routes = routes.merge(rest::change::routes(self.bookings.clone(), guard, &self.sessions));
        }
        if self.modules.allow(Module::Messaging) {
            routes = routes.merge(rest::messaging::routes(self.bookings.clone(), guard, &self.sessions));
        }
        if self.modules.allow(Module::Webhooks) {
            let (bookings, hooks) = (self.bookings.clone(), self.hooks.clone());
            routes = routes.merge(rest::webhooks::routes(bookings, hooks, guard, &self.sessions));
        }
        if let Some(agencies) = &self.agencies {
            routes = routes.layer(Extension(agencies.clone()));
        }
        gateway::serve(routes, self.https)
    }

    pub fn grpc(&self) -> Router {
        let clients = &self.guard.clients;
        let mut routes = Routes::default();
        // Reflection names itself too. Without any name it would list the services not served here.
        let mut names = vec![
            "grpc.reflection.v1.ServerReflection",
            "grpc.reflection.v1alpha.ServerReflection",
        ];
        if self.modules.allow(Module::Content) {
            routes = routes.add_service(grpc::content::service(self.contents.clone(), clients));
            names.push(pb::content_service_server::SERVICE_NAME);
        }
        if self.modules.allow(Module::Geography) {
            routes = routes.add_service(grpc::geography::service(clients));
            names.push(pb::geography_service_server::SERVICE_NAME);
        }
        if self.modules.allow(Module::Search) {
            routes = routes.add_service(grpc::search::service(self.searches.clone(), clients, &self.sessions));
            names.push(pb::search_service_server::SERVICE_NAME);
        }
        if self.modules.allow(Module::Booking) {
            routes = routes.add_service(grpc::booking::service(self.bookings.clone(), clients, &self.sessions));
            names.push(pb::booking_service_server::SERVICE_NAME);
        }
        if self.modules.allow(Module::Messaging) {
            let service = grpc::messaging::service(self.bookings.clone(), clients, &self.sessions);
            routes = routes.add_service(service);
            names.push(pb::messaging_service_server::SERVICE_NAME);
        }
        if self.modules.allow(Module::Webhooks) {
            routes = routes.add_service(grpc::webhooks::service(clients));
            names.push(pb::webhook_service_server::SERVICE_NAME);
        }

        let known = || {
            let known = Builder::configure().register_encoded_file_descriptor_set(pb::DESCRIPTOR);
            names.iter().fold(known, |known, &name| known.with_service_name(name))
        };
        let readable = "the descriptor comes from the build";
        // Many tools still ask in the older version of the protocol.
        let (current, older) = (known().build_v1(), known().build_v1alpha());
        let (current, older) = (current.expect(readable), older.expect(readable));
        routes = match self.reflection {
            Reflection::Off => routes,
            Reflection::Open => routes.add_service(current).add_service(older),
            Reflection::SignedIn => {
                let gate = Gate::new(clients, None);
                routes
                    .add_service(InterceptedService::new(current, gate.clone()))
                    .add_service(InterceptedService::new(older, gate))
            }
        };
        routes.into_axum_router()
    }
}
