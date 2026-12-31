//! gRPC (`abeds.v1`): the same calls as REST for the same credentials, over the same services.
//!
//! ```text
//! call -> Gate      who is calling, and whether they bought the module
//!      -> Calls     whether they call too often, the session log, and what a crash becomes
//!      -> service   message -> engine -> message
//! ```
//!
//! A call that only reads content is no part of a sale: it goes through `unrecorded` instead of `Calls`
//! and stays out of the session log.
//!
//! No portal session is taken here, because a browser never calls gRPC.

pub mod booking;
pub mod content;
pub mod geography;
pub mod messaging;
pub mod search;
pub mod webhooks;

use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Instant;

use abeds_auth::{Clients, Module, Principal, partner};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json;
use abeds_sessionlog::step::{Answered, Step, Waiting, id_of};
use abeds_sessionlog::{HEADER, Kind, Meta, Recorder, Relation};
use futures_util::FutureExt as _;
use jiff::Timestamp;
use serde::Serialize;
use serde_json::json as value;
use tonic::metadata::MetadataMap;
use tonic::service::Interceptor;
use tonic::{Extensions, Request, Response, Status};

use crate::session::Sessions;

/// The limit for a message in both directions. The largest ordinary search answer has 1.8 MB.
const MAX_MESSAGE: usize = 8 << 20;

/// Lets a service be called by partners, and only by those who bought its module when it has one.
#[derive(Clone)]
pub struct Gate {
    clients: Arc<Clients>,
    module: Option<Module>,
}

impl Gate {
    pub fn new(clients: &Arc<Clients>, module: Option<Module>) -> Self {
        let clients = clients.clone();
        Self { clients, module }
    }
}

impl Interceptor for Gate {
    fn call(&mut self, mut request: Request<()>) -> Result<Request<()>, Status> {
        let Some(credential) = request.metadata().get("authorization") else {
            return Err(Status::unauthenticated(
                "missing authorization metadata: expected \"ABEDS apikey=…,signature=…,timestamp=…\"",
            ));
        };
        let credential = credential.to_str().unwrap_or_default();
        let client = partner::authenticate_grpc(&self.clients, credential, Timestamp::now()).map_err(|refusal| {
            tracing::warn!(reason = refusal.message, "a gRPC call was refused");
            // It may be a good key that this server has not loaded. As a wrong one the partner would look for the mistake
            // on their side.
            if self.clients.has_partner() {
                status(refusal)
            } else {
                Status::unavailable(
                    "the Partner API is not available on this server right now: no partner key is loaded; try again later",
                )
            }
        })?;
        let caller = Principal::Partner(client);
        if let Some(module) = self.module
            && !caller.has_module(module)
        {
            let name = module.as_str();
            tracing::warn!(module = name, caller = caller.log_name(), "a gRPC call was refused");
            let message = format!("this credential is not entitled to the \"{name}\" module");
            return Err(status(ApiError::new(Code::NotEntitled, message)));
        }
        request.extensions_mut().insert(caller);
        request.extensions_mut().insert(self.clone());
        Ok(request)
    }
}

/// Who is calling, unless they call too often. The gate cannot wait for the count, so every call begins with this.
async fn admitted<'e>(name: &str, extensions: &'e Extensions) -> Result<&'e Principal, Status> {
    let expected = "the gate comes first";
    let caller = extensions.get::<Principal>().expect(expected);
    let Gate { clients, module } = extensions.get::<Gate>().expect(expected);
    clients.admit(caller, *module).await.map_err(|refusal| {
        let (caller, reason) = (caller.log_name(), &refusal.message);
        tracing::warn!(method = name, caller, reason, "a gRPC call was refused");
        status(refusal)
    })?;
    Ok(caller)
}

/// What a client is told. The field and the details of an error have no place in a gRPC status.
fn status(error: ApiError) -> Status {
    let ApiError { code, message, .. } = error;
    match code {
        Code::InvalidRequest => Status::invalid_argument(message),
        Code::Unauthorized => Status::unauthenticated(message),
        Code::Forbidden | Code::NotEntitled => Status::permission_denied(message),
        Code::NotFound => Status::not_found(message),
        Code::NotSupported | Code::Conflict | Code::RuleViolation => Status::failed_precondition(message),
        Code::RateLimited => Status::resource_exhausted(message),
        Code::Internal => Status::internal(message),
    }
}

/// One call on its way to a service's method.
struct Call<Message> {
    message: Message,
    caller: Principal,
    recorder: Option<Recorder>,
}

/// What a method answers, and what the log keeps of it.
enum Reply<T> {
    Whole {
        answer: T,
        log: Vec<u8>,
    },
    /// A stream: the method's own task ends the step when the stream has ended.
    Streamed(T),
}

/// Ends the step of a stream. Dropping it leaves the session in progress, as after a crash.
struct End(Option<Step>);

impl End {
    async fn answered(self, sent: Result<Vec<u8>, ApiError>) {
        if let Some(step) = self.0 {
            step.answered(recorded(sent)).await;
        }
    }

    async fn client_left(self) {
        if let Some(step) = &self.0 {
            drop(Waiting::new(step));
        }
    }
}

/// Runs the calls of all services in the session log.
#[derive(Clone)]
struct Calls(Sessions);

impl Calls {
    /// `name` is `<service>/<method>`. The answer names the session, and so does a refusal.
    async fn run<M: Serialize, T>(
        &self,
        name: &str,
        kind: Kind,
        request: Request<M>,
        method: impl AsyncFnOnce(Call<M>, End) -> Result<Reply<T>, ApiError>,
    ) -> Result<Response<T>, Status> {
        self.run_on(name, kind, None, request, method).await
    }

    /// The same for a call about a booking that was there before. Its session is found by the
    /// itinerary, whether or not that is the caller's.
    async fn run_on<M: Serialize, T>(
        &self,
        name: &str,
        kind: Kind,
        itinerary_id: Option<&str>,
        request: Request<M>,
        method: impl AsyncFnOnce(Call<M>, End) -> Result<Reply<T>, ApiError>,
    ) -> Result<Response<T>, Status> {
        let started = Instant::now();
        let (metadata, extensions, message) = request.into_parts();
        let caller = admitted(name, &extensions).await?.clone();
        let recorder = self.0.begin(kind, &caller, text(&metadata, HEADER)).await;
        let step = recorder.clone().map(|recorder| {
            let itinerary_id = itinerary_id.map(|id| ("itinerary_id", id));
            let meta = [("transport", "grpc"), ("method", name)]
                .into_iter()
                .chain(itinerary_id);
            let meta = meta.map(|(name, text)| (name.to_owned(), value!(text)));
            Step::new(recorder, name.to_owned(), Meta::from_iter(meta))
        });

        if let (Some(recorder), Some(itinerary_id)) = (&recorder, itinerary_id) {
            recorder.link(itinerary_id, Relation::Touched).await;
        }
        let waiting = step.as_ref().map(Waiting::new);
        if let Some(step) = &step {
            let body = json::to_vec(&message).unwrap_or_default();
            step.asked("application/json", &body, Meta::new()).await;
        }
        let signed_in_as = caller.log_name();
        let session = recorder.clone();
        let call = Call {
            message,
            caller,
            recorder,
        };
        let answer = AssertUnwindSafe(method(call, End(step.clone()))).catch_unwind().await;
        // Only now: a quote goes on in the session of its search, which its method finds.
        let id = id_of(session.as_ref()).await;
        if let Some(waiting) = waiting {
            waiting.end();
        }
        let end = End(step);
        let answer = match answer {
            Ok(Ok(Reply::Whole { answer, log })) => {
                end.answered(Ok(log)).await;
                Ok(answer)
            }
            Ok(Ok(Reply::Streamed(answer))) => Ok(answer),
            Ok(Err(error)) => {
                end.answered(Err(error.clone())).await;
                Err(status(error))
            }
            Err(_) => Err(crashed(name)),
        };
        // For a stream this is the moment of its first event, as in the log of REST.
        log(name, &signed_in_as, started, answer.as_ref().err());

        let id = id.as_str().parse().expect("an id is plain ASCII");
        match answer {
            Ok(answer) => {
                let mut response = Response::new(answer);
                response.metadata_mut().insert(HEADER, id);
                Ok(response)
            }
            Err(mut refusal) => {
                refusal.metadata_mut().insert(HEADER, id);
                Err(refusal)
            }
        }
    }
}

/// Runs a call that stays out of the session log.
async fn unrecorded<M, T>(
    name: &str,
    request: Request<M>,
    method: impl AsyncFnOnce(M, &Principal) -> Result<T, ApiError>,
) -> Result<Response<T>, Status> {
    let started = Instant::now();
    let (_, extensions, message) = request.into_parts();
    let caller = admitted(name, &extensions).await?;
    let answer = AssertUnwindSafe(method(message, caller)).catch_unwind().await;
    let answer = answer.map_or_else(|_| Err(crashed(name)), |answer| answer.map_err(status));
    log(name, &caller.log_name(), started, answer.as_ref().err());
    answer.map(Response::new)
}

fn crashed(method: &str) -> Status {
    tracing::error!(method, "a gRPC call panicked");
    Status::internal("internal error")
}

fn log(method: &str, caller: &str, started: Instant, refusal: Option<&Status>) {
    let milliseconds = started.elapsed().as_millis();
    let code = refusal.map_or(tonic::Code::Ok, Status::code);
    if code == tonic::Code::Internal {
        tracing::error!(method, ?code, milliseconds, caller, "grpc");
    } else {
        tracing::info!(method, ?code, milliseconds, caller, "grpc");
    }
}

/// An answer as the log keeps it. A failure has no body in gRPC, so what it was stands beside it.
fn recorded(answer: Result<Vec<u8>, ApiError>) -> Answered {
    let content_type = "application/json".to_owned();
    match answer {
        Ok(body) => Answered {
            status: 200,
            content_type,
            body,
            ..Default::default()
        },
        Err(error) => {
            let ApiError {
                code, message, field, ..
            } = &error;
            let code = value!(code);
            let mut text = format!("{}: {message}", code.as_str().unwrap_or_default());
            if !field.is_empty() {
                text += &format!(" (field={field})");
            }
            Answered {
                status: if error.code == Code::Internal { 500 } else { 400 },
                content_type,
                meta: Meta::from_iter([("error_code".to_owned(), code), ("error".to_owned(), value!(text))]),
                ..Default::default()
            }
        }
    }
}

fn text<'m>(metadata: &'m MetadataMap, name: &str) -> &'m str {
    let value = metadata.get(name).and_then(|value| value.to_str().ok());
    value.unwrap_or_default()
}
