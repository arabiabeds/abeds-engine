//! The retail site: its API and its pages.
//!
//! The site has a host of its own, and the host decides before the address does: nothing else is served there, and
//! none of this anywhere else.

use std::time::Duration;

use abeds_sessionlog::Kind;
use laravel::auth::Authenticate;
use laravel::http::middleware::{LimitBody, Timeout};
use laravel::prelude::*;

use crate::http::handlers::retail::{
    agencies, api_booking_cancellation, api_booking_change, api_booking_change_requests, api_booking_summary,
    api_booking_voucher, api_bookings, booking_cancellation, booking_change, booking_export, booking_guest,
    booking_invoice, booking_notifications, booking_proforma, booking_voucher, booking_voucher_share, bookings,
    card_payments, commissions, credit, destinations, dispute_comments, dispute_files, disputes, hotel_rooms, hotels,
    ledger, ledger_export, logo, me, my_password, offer_hotels, offer_letters, offer_lines, offer_pdf, offers, pages,
    payment_booking, payment_cards, payment_notices, payment_options, quotes, report, report_export, search_events,
    searches, session, sign_in_page, support_config, support_conversations, support_messages, support_ticket_comments,
    support_tickets, user_password, users,
};
use crate::http::handlers::{assets, health};
use crate::http::retail::{Agents, only_json};
use crate::http::retail_session::recorded;
use crate::http::web_files::{compressed, served};
use crate::routes::{CARD_PROVIDER, SUPPLIER, nothing_else};

/// A search shows its first hotels when a supplier has answered, and the slowest one gets half a minute.
const FIRST_HOTELS: Duration = Duration::from_secs(60);

/// A change books at one supplier and then cancels at another.
const TWO_SUPPLIERS: Duration = Duration::from_secs(240);

/// The assistant can ask its model three times for one reply, and look something up in between.
const ASSISTANT: Duration = Duration::from_secs(180);

/// The addresses of the page. `web/retail/app.js` knows the same ones, and any other gets a 404.
const PAGES: [&str; 18] = [
    "/",
    "/search",
    "/hotels/{*rest}",
    "/checkout",
    "/bookings",
    "/bookings/{*rest}",
    "/api-bookings/{*rest}",
    "/disputes",
    "/disputes/{*rest}",
    "/support",
    "/support/{*rest}",
    "/offers",
    "/offers/{*rest}",
    "/finance",
    "/agencies",
    "/agencies/{*rest}",
    "/users",
    "/profile",
];

/// What the pages load, below `resources/web`.
const ASSETS: [&str; 5] = [
    "/retail/{*file}",
    "/brand/{*file}",
    "/icons.svg",
    "/leaflet.css",
    "/leaflet.js",
];

pub fn routes(route: &mut Router, host: &str) {
    let api = route.domain(host).prefix("/retail/v1");
    let api = api.middleware((compressed(), only_json));
    api.group(|route| {
        route.post("/auth/login", session::store);
        route.post("/auth/logout", session::destroy);
        route.post("/payments/webhook", payment_notices::store);

        route.middleware(Authenticate::via::<Agents>()).group(|route| {
            route.get("/me", me::show);
            route.put("/me", me::update);
            route.post("/me/password", my_password::update);

            route.get("/agencies", agencies::index);
            route.post("/agencies", agencies::store);
            route.get("/agencies/{agency_id}", agencies::show);
            route.put("/agencies/{agency_id}", agencies::update);
            route.get("/agencies/{agency_id}/credit", credit::show);
            route.get("/agencies/{agency_id}/ledger", ledger::index);
            route.get("/agencies/{agency_id}/ledger/export", ledger_export::show);
            route.post("/agencies/{agency_id}/payments", ledger::store);
            route.get("/agencies/{agency_id}/logo", logo::show);
            route.put("/agencies/{agency_id}/logo", logo::update);
            route.delete("/agencies/{agency_id}/logo", logo::destroy);
            route.get("/commissions", commissions::index);
            route.get("/reports/summary", report::show);
            route.get("/reports/bookings", report_export::show);

            route.get("/agencies/{agency_id}/users", users::index);
            route.post("/agencies/{agency_id}/users", users::store);
            route.put("/users/{user_id}", users::update);
            route.post("/users/{user_id}/password", user_password::update);

            route.get("/destinations", destinations::index);
            route
                .post("/searches", searches::store)
                .middleware((recorded(Kind::Shopping), Timeout::after(FIRST_HOTELS)));
            route
                .get("/searches/{search_id}", searches::show)
                .middleware(Timeout::after(FIRST_HOTELS));
            route.get("/searches/{search_id}/events", search_events::index);
            route.get("/hotels/{property_id}", hotels::show);
            route.get("/hotels/{property_id}/rooms", hotel_rooms::index);

            // Both go on in the session of the search, so neither starts one that is about a booking.
            route
                .post("/quotes", quotes::store)
                .middleware((recorded(Kind::Shopping), Timeout::after(SUPPLIER)));
            route
                .post("/bookings", bookings::store)
                .middleware((recorded(Kind::Shopping), Timeout::after(SUPPLIER)));
            route.get("/payments/config", payment_options::show);
            route
                .post("/payments/sessions", card_payments::store)
                .middleware(Timeout::after(CARD_PROVIDER));
            route
                .post("/payments/sessions/{session_id}/abort", card_payments::destroy)
                .middleware(Timeout::after(CARD_PROVIDER));
            route
                .get("/payments/sessions/{session_id}/parts/{seq}", payment_cards::show)
                .middleware(Timeout::after(CARD_PROVIDER));
            route
                .post(
                    "/payments/sessions/{session_id}/parts/{seq}/authorise",
                    payment_cards::update,
                )
                .middleware(Timeout::after(CARD_PROVIDER));
            route
                .post("/payments/sessions/{session_id}/complete", payment_booking::store)
                .middleware((recorded(Kind::Shopping), Timeout::after(SUPPLIER)));

            route.get("/bookings", bookings::index);
            route.get("/bookings/export", booking_export::show);
            route.get("/bookings/{booking_id}", bookings::show);
            route.get("/bookings/{booking_id}/voucher", booking_voucher::show);
            route.post("/bookings/{booking_id}/voucher/share", booking_voucher_share::store);
            route.get("/bookings/{booking_id}/notifications", booking_notifications::index);
            route.get("/bookings/{booking_id}/proforma", booking_proforma::show);
            route.get("/bookings/{booking_id}/invoice", booking_invoice::show);
            route
                .put("/bookings/{booking_id}/guest", booking_guest::update)
                .middleware((recorded(Kind::Update), Timeout::after(SUPPLIER)));
            route
                .get("/bookings/{booking_id}/cancellation", booking_cancellation::show)
                .middleware((recorded(Kind::CancelQuote), Timeout::after(SUPPLIER)));
            route
                .post("/bookings/{booking_id}/cancel", booking_cancellation::store)
                .middleware((recorded(Kind::Cancellation), Timeout::after(SUPPLIER)));
            route
                .post("/bookings/{booking_id}/change", booking_change::store)
                .middleware((recorded(Kind::Change), Timeout::after(TWO_SUPPLIERS)));

            route.get("/offers", offers::index);
            route.post("/offers", offers::store);
            route.get("/offers/{offer_id}", offers::show);
            route.put("/offers/{offer_id}", offers::update);
            route.delete("/offers/{offer_id}", offers::destroy);
            route.post("/offers/{offer_id}/lines", offer_lines::store);
            route.put("/offers/{offer_id}/lines/{line_id}", offer_lines::update);
            route.delete("/offers/{offer_id}/lines/{line_id}", offer_lines::destroy);
            route.delete("/offers/{offer_id}/hotels/{property_id}", offer_hotels::destroy);
            route.get("/offers/{offer_id}/pdf", offer_pdf::show);
            route.post("/offers/{offer_id}/send", offer_letters::store);
            route.get("/offers/{offer_id}/notifications", offer_letters::index);

            route.get("/disputes", disputes::index);
            route.post("/disputes", disputes::store);
            route.get("/disputes/{dispute_id}", disputes::show);
            route.post("/disputes/{dispute_id}/comments", dispute_comments::store);
            route
                .post("/disputes/{dispute_id}/attachments", dispute_files::store)
                .middleware(LimitBody::bytes(dispute_files::MAX_BODY));
            route.get("/disputes/{dispute_id}/attachments/{file_id}", dispute_files::show);

            route.get("/support/config", support_config::show);
            route
                .post("/support/messages", support_messages::store)
                .middleware(Timeout::after(ASSISTANT));
            route.get("/support/conversations/{conversation_id}", support_conversations::show);
            route.get("/support/tickets", support_tickets::index);
            route.post("/support/tickets", support_tickets::store);
            route.get("/support/tickets/{ticket_id}", support_tickets::show);
            route.post("/support/tickets/{ticket_id}/comments", support_ticket_comments::store);

            // Those of the API client that is linked to the agency.
            route.get("/api-bookings", api_bookings::index);
            route.get("/api-bookings/summary", api_booking_summary::show);
            route.get("/api-bookings/{itinerary_id}", api_bookings::show);
            route.get("/api-bookings/{itinerary_id}/voucher", api_booking_voucher::show);
            route
                .get(
                    "/api-bookings/{itinerary_id}/cancellation",
                    api_booking_cancellation::show,
                )
                .middleware((recorded(Kind::CancelQuote), Timeout::after(SUPPLIER)));
            route
                .post("/api-bookings/{itinerary_id}/cancel", api_booking_cancellation::store)
                .middleware((recorded(Kind::Cancellation), Timeout::after(SUPPLIER)));
            route
                .post("/api-bookings/{itinerary_id}/change", api_booking_change::store)
                .middleware((recorded(Kind::Change), Timeout::after(TWO_SUPPLIERS)));
            route.get(
                "/api-bookings/{itinerary_id}/change-requests",
                api_booking_change_requests::index,
            );
            route
                .post(
                    "/api-bookings/{itinerary_id}/change-requests",
                    api_booking_change_requests::store,
                )
                .middleware((recorded(Kind::Update), Timeout::after(SUPPLIER)));
        });
    });

    route.domain(host).middleware(served()).group(|route| {
        route.get("/login", sign_in_page::show);
        for page in PAGES {
            route.get(page, pages::show);
        }
        for asset in ASSETS {
            route.get(asset, assets::show);
        }
    });
    route.domain(host).group(|route| {
        route.get("/health", health::show);
        route.any("/{*path}", nothing_else);
    });
}
