//! Puts the application together: database, routes, middleware, the partner API and what runs in the
//! background.
//!
//! The background work is ticks, all in server processes only:
//!
//! - `reload-partner-keys`, every 10 seconds: partner keys that another process has changed.
//! - `reload-search-setup`, every 30 seconds: supplier rules, exchange rates, supplier order and tax
//!   names, which operators change in either service.
//! - `refresh-exchange-rates`, every 6 hours: from their source into the database.
//! - `send-webhooks`, every 5 seconds: events for the clients' own servers, when that is switched on.
//! - `follow-up-open-creates`, every 5 seconds: asks suppliers about creates whose answer never came.
//! - `follow-up-bookings`, every minute: failed creates that the supplier may have booked, and changes that
//!   wait for a hotel. Both follow-ups run only where they are switched on, and with them the next one and the three
//!   for agencies below.
//! - `escalate-bookings`, every minute: what our operations have to settle with a supplier, to them in Salesforce.
//! - `settle-open-retail-bookings`, every minute: tells agencies what came of such creates.
//! - `catch-up-retail-bookings`, every 5 minutes: confirmations of hotels, and settled cancellations.
//! - `look-after-card-payments`, every 5 minutes: holds nobody went on with, and late captures.
//! - `look-after-cases`, every 3 minutes: disputes and support tickets of agencies to our staff in Salesforce and the
//!   answers back, when that is switched on.
//! - `forget-old-searches`, every 30 seconds: what searches found, out of the memory.
//! - `reload-photo-visitors`, every 30 seconds: who may load the photos of hotels from us. This and the next two only where
//!   we serve them.
//! - `write-photo-counters`, every minute and at the end: how much everybody loads.
//! - `tidy-photos`, every 30 minutes: photos that nobody has loaded for long, when they take too much room.
//! - `count-mapping`, every hour: how many hotels and rooms are mapped, when the last count is some hours old.
//! - `delete-old-session-logs`, daily: retention of the session log.
//! - `flush-session-log`: writes what is queued, and above all does so when the server stops.
//!
//! A tick never overlaps itself, and one that fails or takes too long is reported and runs again at its next turn.

use std::sync::{Arc, OnceLock};

use abeds_auth::{Clients, api_clients};
use abeds_foundation::error::ApiError;
use abeds_search::SearchService;
use laravel::container::Callback;
use laravel::foundation::ApplicationBuilder;
use laravel::http::middleware::Timeout;
use laravel::prelude::*;
use laravel::task::{self, Tick, Ticks};
use laravel::time::Span;
use laravel::{Application, inertia};

use crate::config::database::limit_statements;
use crate::config::mail::Mailgun;
use crate::config::payments::Payments;
use crate::config::platform::SignIn;
use crate::config::sites::{Site, Sites};
use crate::console;
use crate::http::answers;
use crate::http::caller::OUR_NETWORKS;
use crate::http::middleware::{self, HandleInertiaRequests, SiteHeaders};
use crate::routes;
use crate::services::photos::OwnPhotos;
use crate::services::retail::{catch_up, look_after_cases, look_after_payments, settle_open_bookings};
use crate::services::salesforce::Staff;
use crate::services::session_log;
use crate::services::{
    bookings, exchange_rates, mailgun, mapping, partner_api, payments, photos, search, sign_in, webhooks,
};

/// The application before it is created, so that a test can change its settings first.
pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_migrations(abeds_db::migrations())
        .with_schema(abeds_db::schema())
        .with_commands(|commands, _| console::register(commands))
        .with_routing(|routing, config| {
            let config = config.clone();
            routing
                .web(routes::web::routes)
                .routes(move |route| routes::sites(route, &config))
                .health("/up");
        })
        .with_middleware(|middleware, config| {
            middleware.web(|web| {
                web.append(inertia::middleware(HandleInertiaRequests));
            });
            middleware.trust_proxies(OUR_NETWORKS);
            let sites = config.section::<Sites>();
            let named: Vec<_> = sites
                .retail_hosts()
                .into_iter()
                .chain(sites.session_log_hosts())
                .collect();
            if !named.is_empty() {
                middleware.trust_hosts(own_hosts(&config.app.url).into_iter().chain(named));
            }
            // The framework itself drops a handler after half a minute, and a list from a cold database can take longer.
            // Routes that wait for a supplier or a card provider have limits of their own.
            middleware.append(Timeout::after(1.minute()));
            middleware.append(SiteHeaders {
                sites: sites.clone(),
                is_secure: config.app.env.is_production() || config.app.url.starts_with("https://"),
            });
            // Each of them stands in front of the one before.
            middleware.prepend(middleware::check_host);
            middleware.prepend(middleware::PartnerApi { sites: sites.clone() });
            middleware.prepend(middleware::read_to_the_end);
        })
        .with_errors(|errors, config| {
            let sites = config.section::<Sites>().clone();
            errors.respond(move |response, error, request| {
                // The page of the framework is for whoever mistypes an address of the portal. What we refuse ourselves says
                // why, and everything else is asked for by scripts.
                let is_ours = error.downcast_ref::<ApiError>().is_some();
                let is_elsewhere = sites.at(&request.host()) != Site::Portal;
                if is_ours || is_elsewhere || routes::is_for_scripts(request.path()) {
                    answers::refusal(response, error, request)
                } else {
                    response
                }
            });
        })
        .with_services(mailgun::register)
        .with_services(abeds_retail::register)
        .with_ticks(|ticks, _| {
            // Ten seconds is how long a disabled key can go on working: the Go service disables
            // keys too, and nothing tells this process about it.
            in_servers(ticks, 10.seconds(), sign_in::reload_partner_keys)
                .name("reload-partner-keys")
                .immediately();
            in_servers(ticks, 30.seconds(), search::reload_setup).name("reload-search-setup");
            in_servers(ticks, 30.seconds(), search::forget_old).name("forget-old-searches");
            in_servers(ticks, 30.seconds(), photos::reload_visitors).name("reload-photo-visitors");
            in_servers(ticks, 1.minute(), photos::write_counters)
                .name("write-photo-counters")
                .run_on_shutdown();
            in_servers(ticks, 30.minutes(), photos::tidy)
                .name("tidy-photos")
                .immediately();
            in_servers(ticks, 6.hours(), exchange_rates::refresh)
                .name("refresh-exchange-rates")
                .immediately();
            in_servers(ticks, 5.seconds(), webhooks::send_due).name("send-webhooks");
            in_servers(ticks, 5.seconds(), bookings::follow_up_open).name("follow-up-open-creates");
            in_servers(ticks, 1.minute(), bookings::follow_up_rest).name("follow-up-bookings");
            in_servers(ticks, 1.minute(), bookings::escalate).name("escalate-bookings");
            in_servers(ticks, 1.minute(), settle_open_bookings).name("settle-open-retail-bookings");
            in_servers(ticks, 5.minutes(), catch_up).name("catch-up-retail-bookings");
            in_servers(ticks, 5.minutes(), look_after_payments).name("look-after-card-payments");
            in_servers(ticks, 3.minutes(), look_after_cases).name("look-after-cases");
            in_servers(ticks, 1.hour(), mapping::count_when_due)
                .name("count-mapping")
                .immediately();
            in_servers(ticks, 24.hours(), session_log::delete_old_days)
                .name("delete-old-session-logs")
                .immediately();
            // The log writes by itself all the time. This is here for its last run, after the
            // last request has ended: what is queued then would be lost with the process.
            in_servers(ticks, 1.minute(), session_log::flush)
                .name("flush-session-log")
                .run_on_shutdown();
        })
}

/// Adds work that every server process repeats. It is dropped when it has not ended after ten minutes, far longer than any
/// of it takes, and what it leaves behind is found again as after a crash of the server.
///
/// The next turn only comes after this one, so work that waits for an answer that never comes would stop for good. A
/// database whose machine is gone does not even close its connections.
fn in_servers<H, Args>(ticks: &mut Ticks, interval: Span, work: H) -> &mut Tick
where
    H: Callback<Args, Output = laravel::Result<()>>,
{
    let work = Arc::new(work);
    let limited = move || {
        let work = Arc::clone(&work);
        async move { task::timeout(10.minutes(), work.call()).await?? }
    };
    ticks.every(interval, limited).when(|host| host.is_server())
}

pub fn create() -> Application {
    configure().create()
}

/// The hosts that are answered without being named: that of `APP_URL` and everything below it. Naming one more host
/// replaces them, so they have to be named with it.
fn own_hosts(url: &str) -> Vec<String> {
    let host = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = host.split(['/', ':']).next().unwrap_or_default();
    vec![host.to_owned(), format!("*.{host}")]
}

/// The application as a server. The other commands do without all of this: `migrate` has to work
/// before any of it can, and needs no port.
pub fn create_server() -> Application {
    // The hook runs inside the application, which the requests over gRPC need as a value.
    let created: Arc<OnceLock<Application>> = Arc::default();
    let application = configure()
        .with_config(limit_statements)
        .booted({
            let created = created.clone();
            async move |_| {
                prepare().await?;
                let application = created.get().expect("it is set before anything runs");
                let Some(grpc) = partner_api::listen(application.clone()).await? else {
                    return Ok(());
                };
                tracing::info!(address = %grpc.address, "gRPC is listening");
                // When the server stops, the framework waits for background work as it does for
                // requests, and ends it at the same deadline.
                task::background(grpc.serving)
            }
        })
        .create();
    created.get_or_init(|| application.clone());
    application
}

/// Checks what the server cannot work without, so that a wrong setting stops it instead of every
/// request.
///
/// The framework builds a service when it is first used. Asking for the ones that can fail makes
/// that happen before the server takes its first request.
pub async fn prepare() -> laravel::Result<()> {
    mailgun::check(laravel::config().section::<Mailgun>())?;
    payments::gateway(laravel::config().section::<Payments>())?;
    webhooks::is_sending(laravel::config().section())?;
    let staff = laravel::resolve::<Staff>().await?;
    staff.cases()?;
    if bookings::is_following_up(laravel::config().section())? && !staff.is_connected() {
        tracing::warn!("without the settings SF_* our operations do not hear of bookings they have to settle");
    }
    let config = laravel::config();
    let settings = config.section::<SignIn>();
    sign_in::seed_portal_users(settings).await?;
    // Loaded here and not only by the tick, or every partner would be refused right after a start. A failure keeps nobody
    // else out: the tick tries again.
    if let Err(error) = laravel::resolve::<Clients>().await?.reload().await {
        tracing::error!(%error, "the partner keys could not be loaded, so the partner API is not available yet");
    }
    api_clients::report_left_over(&settings.api_clients).await;
    // Until the supplier rules are read only our own staff can search. The tick tries again.
    let search = laravel::resolve::<SearchService>().await?;
    if let Err(error) = search::reload_setup(search).await {
        tracing::warn!(%error, "a part of the search setup could not be loaded");
    }
    if let Err(error) = photos::reload_visitors(laravel::resolve::<OwnPhotos>().await?).await {
        tracing::warn!(%error, "the addresses that may load photos could not be loaded");
    }
    // It is made of all the others, the session log among them.
    laravel::resolve::<partner_api::Rest>().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::future::pending;

    use laravel::task::TimedOut;

    use super::*;

    fn with_work_that_hangs() -> Application {
        Application::configure()
            .for_testing(env!("CARGO_MANIFEST_DIR"))
            .with_ticks(|ticks, _| {
                in_servers(ticks, 1.minute(), async || pending::<laravel::Result<()>>().await).name("hangs");
            })
            .create()
    }

    #[laravel::test(app = with_work_that_hangs)]
    async fn work_that_hangs_makes_room_for_its_next_turn(app: Application) {
        tokio::time::pause();
        let given_up = app.tick("hangs").await.unwrap_err();
        assert!(given_up.is::<TimedOut>());
    }
}
