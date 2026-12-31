//! What the pages of our own staff call: the session of the portal and the Internal Control API.
//!
//! It is at the address of the portal. The host of the session log has a part of it (see
//! [`session_log`](super::session_log)).

use std::time::Duration;

use abeds_db::supplier_access::Kind;
use abeds_retail::MAX_INVOICE;
use abeds_sessionlog::Kind as SessionKind;
use laravel::http::middleware::{LimitBody, LimitUploads, Timeout};
use laravel::prelude::*;

use crate::http::handlers::operator::act_as::{bookings as bookings_on_behalf, quotes, subjects};
use crate::http::handlers::operator::back_office::{
    booking_changes, booking_confirmation, booking_hotel_number, booking_line_hotel_number, booking_lines,
    booking_replacements, booking_room_cancellations, booking_settlement, bookings, change_request_letter,
    change_request_settlement, change_requests, price_dispute_settlement, price_disputes, room_cancellations,
    room_settlement, stats, webhook_deliveries, webhook_redelivery,
};
use crate::http::handlers::operator::geography::{destination_outline, region_aliases, region_correction, regions};
use crate::http::handlers::operator::mapping::{
    audit, bulk_acceptances, decisions, destination_proposals, detachments, import_commits, import_rollbacks,
    import_template, imports, proposals, room_proposals, room_runs, runs, statistics,
};
use crate::http::handlers::operator::search::{by_location, by_property};
use crate::http::handlers::operator::{
    adapters, agencies, agency_ledger, agency_users, all_supplier_accounts, booking_invoice, client_link,
    client_link_candidates, client_link_history, client_link_preview, client_payments, clients, disputes, invoices, me,
    metrics, organization_context, organization_settings, organizations, partner_key_activity, partner_key_events,
    partner_key_secret, partner_keys, photo_ranges, photo_usage, portal_user_password, portal_users, retail_settings,
    session, session_log, supplier_access, supplier_access_history, supplier_accounts, supplier_capabilities,
    supplier_credentials, supplier_profiles, supplier_terms, suppliers, taxes, tokens,
};
use crate::http::operator::{Who, holder, in_person, only_our_pages, operator, recorded, signed_in, viewer};
use crate::http::web_files::compressed;
use crate::routes::{CARD_PROVIDER, SUPPLIER, nothing_else};

const PORTAL: &str = "/portal";
const INTERNAL: &str = "/internal/v1";

/// An invoice and what stands on it. One that is a little too large still gets an answer that says so.
const INVOICE_FORM: usize = MAX_INVOICE + (1 << 20);
/// The same for a drawn outline.
const OUTLINE: usize = destination_outline::MAX_BODY + (1 << 20);

/// A list can have a thousand pairs of hotels, and what is not merged when the time is over has to be asked for again.
const MANY_PAIRS: Duration = Duration::from_secs(300);

/// `has_mapping` is whether this deployment has the workbench where hotels, rooms and taxes of the suppliers are mapped. The
/// corrections of the map are always there.
pub fn routes(route: &mut Router, has_mapping: bool) {
    sessions(route);
    route
        .get("/metrics", metrics::show)
        .middleware(operator("suppliers:read"));

    let internal = route.prefix(INTERNAL).middleware((compressed(), only_our_pages));
    internal.group(|route| {
        route.middleware(signed_in(Who::PlatformOwner)).group(|route| {
            route.get("/organizations", organizations::index);
            route.post("/organization-context", organization_context::store);
            route.delete("/organization-context", organization_context::destroy);
        });
        route
            .get("/organization-settings", organization_settings::show)
            .middleware(viewer("organization:read"));
        route
            .put("/organization-settings", organization_settings::update)
            .middleware(operator("organization:manage"));
        route
            .get("/adapters", adapters::index)
            .middleware(operator("adapters:read"));
        route
            .prefix("/search")
            .middleware((viewer("search:read"), recorded(SessionKind::Shopping)))
            .group(|route| {
                route.post("/by-location", by_location::store);
                route.post("/by-property", by_property::store);
            });
        route
            .prefix("/act-as")
            .middleware((operator("search:read"), in_person("searching as a client or agency")))
            .group(|route| {
                route.get("/subjects", subjects::index);
                route
                    .post("/bookings/quote", quotes::store)
                    .middleware((recorded(SessionKind::Shopping), Timeout::after(SUPPLIER)));
                route
                    .post("/bookings", bookings_on_behalf::store)
                    .middleware((recorded(SessionKind::Shopping), Timeout::after(SUPPLIER)));
            });
        route.middleware(operator("suppliers:read")).group(supplier_reads);
        route.middleware(operator("suppliers:write")).group(supplier_writes);
        route.prefix("/backoffice").group(|route| {
            route.middleware(operator("suppliers:read")).group(back_office_reads);
            route.middleware(operator("suppliers:write")).group(back_office_writes);
        });
        route
            .prefix("/suppliers/{supplier_id}")
            .middleware(operator("supplier_credentials:read"))
            .group(|route| {
                route.get("/credentials", supplier_credentials::index);
                route.get("/profiles/{adapter_id}/credentials", supplier_credentials::show);
            });
        route.prefix("/clients").group(|route| {
            route.middleware(operator("clients:read")).group(client_reads);
            route.middleware(operator("clients:write")).group(client_writes);
        });
        route.prefix("/partner-keys").group(|route| {
            route.middleware(operator("clients:read")).group(|route| {
                route.get("/", partner_keys::index);
                route.get("/{api_key}/events", partner_key_events::index);
            });
            // A secret is shown to a person, once.
            route
                .middleware((operator("clients:write"), in_person("managing partner keys")))
                .group(|route| {
                    route.post("/", partner_keys::store);
                    route.put("/{api_key}", partner_keys::update);
                    route.post("/{api_key}/rotate", partner_key_secret::store);
                    route.post("/{api_key}/enable", partner_key_activity::store);
                    route.post("/{api_key}/disable", partner_key_activity::destroy);
                });
        });
        route.prefix("/retail").group(|route| {
            route.middleware(operator("retail:read")).group(retail_reads);
            route.middleware(operator("retail:write")).group(retail_writes);
        });
        route.middleware(operator("mapping:read")).group(geography_reads);
        route.middleware(operator("mapping:write")).group(geography_writes);
        if has_mapping {
            route
                .prefix("/mapping")
                .middleware(operator("mapping:read"))
                .group(mapping_reads);
            route
                .prefix("/mapping")
                .middleware(operator("mapping:write"))
                .group(mapping_writes);
        }
        route
            .prefix("/portal-users")
            .middleware(operator("users:manage"))
            .group(|route| {
                route.get("/", portal_users::index);
                route.post("/", portal_users::store);
                route.put("/{user_id}", portal_users::update);
                route.delete("/{user_id}", portal_users::destroy);
                route.post("/{user_id}/password", portal_user_password::store);
            });
        route
            .prefix("/tokens")
            .middleware(operator("tokens:manage"))
            .group(|route| {
                route.get("/", tokens::index);
                route.post("/", tokens::store);
                route.delete("/{id}", tokens::destroy);
            });
        // Somebody whose session has ended hears that, also from a page that asks for something we do not have.
        route.get("/{*path}", nothing_else).middleware(viewer(""));
    });
    logged_sessions(route);
}

/// Signing in and out. The host of the session log has it too.
pub fn sessions(route: &mut Router) {
    route.prefix(PORTAL).middleware(only_our_pages).group(|route| {
        route.post("/login", session::store);
        route.post("/logout", session::destroy);
        route.get("/me", me::show);
    });
}

/// The session log, on every host that has it.
pub fn logged_sessions(route: &mut Router) {
    route
        .prefix(&format!("{INTERNAL}/sessions"))
        .middleware((compressed(), operator("suppliers:read")))
        .group(|route| {
            route.get("/", session_log::sessions::index);
            route.get("/stats", session_log::stats::show);
            route.get("/{session_id}", session_log::sessions::show);
            route.get("/{session_id}/entries/{seq}", session_log::entries::show);
            route.get("/{session_id}/export", session_log::transcript::show);
        });
}

fn supplier_reads(route: &mut Router) {
    route.get("/suppliers", suppliers::index);
    route.get("/suppliers/{supplier_id}", suppliers::show);
    route.get("/suppliers/{supplier_id}/profiles", supplier_profiles::index);
    route.get("/suppliers/{supplier_id}/accounts", supplier_accounts::index);
    route.get("/supplier-accounts", all_supplier_accounts::index);
    route.get("/cdn/allowlist", photo_ranges::index);
    route.get("/cdn/usage", photo_usage::index);
}

fn supplier_writes(route: &mut Router) {
    route.prefix("/cdn/allowlist").group(|route| {
        route.post("/", photo_ranges::store);
        route.put("/{id}", photo_ranges::update);
        route.delete("/{id}", photo_ranges::destroy);
    });
    route.prefix("/suppliers").group(|route| {
        route.post("/", suppliers::store);
        route.put("/{supplier_id}", suppliers::update);
        route.delete("/{supplier_id}", suppliers::destroy);
        route.put("/{supplier_id}/capabilities", supplier_capabilities::update);
        route.put("/{supplier_id}/commercial-terms", supplier_terms::update);
        route.put("/{supplier_id}/profiles/{adapter_id}", supplier_profiles::update);
        route.post("/{supplier_id}/accounts", supplier_accounts::store);
        route.put("/{supplier_id}/accounts/{account_id}", supplier_accounts::update);
    });
}

fn geography_reads(route: &mut Router) {
    route.get("/geography/regions", regions::index);
    route.get("/geography/regions/{region_id}", regions::show);
}

fn geography_writes(route: &mut Router) {
    route.prefix("/geography").group(|route| {
        route.put("/regions/{region_id}/override", region_correction::update);
        route.delete("/regions/{region_id}/override", region_correction::destroy);
        route.post("/regions/{region_id}/aliases", region_aliases::store);
        route.delete("/aliases/{alias_id}", region_aliases::destroy);
        route
            .put("/destinations/{destination_id}/geometry", destination_outline::update)
            .middleware(LimitBody::bytes(OUTLINE));
        route.delete("/destinations/{destination_id}/geometry", destination_outline::destroy);
    });
}

fn mapping_reads(route: &mut Router) {
    route.get("/proposals", proposals::index);
    route.get("/rooms/proposals", room_proposals::index);
    route.get("/destinations/proposals", destination_proposals::index);
    route.get("/audit", audit::show);
    route.get("/stats", statistics::show);
    route.get("/runs", runs::index);
    route.get("/template", import_template::show);
    route.get("/taxes", taxes::mapping::show);
}

fn mapping_writes(route: &mut Router) {
    route
        .post("/proposals/accept-all", bulk_acceptances::store)
        .middleware(Timeout::after(MANY_PAIRS));
    route.post("/proposals/{id}/decide", decisions::store);
    route.post("/proposals/{id}/decision", decisions::store);
    route
        .post("/rooms/proposals/run", room_runs::store)
        .middleware(Timeout::after(MANY_PAIRS));
    route.post("/detach", detachments::store);
    route
        .post("/imports", imports::store)
        .middleware(Timeout::after(MANY_PAIRS));
    route
        .post("/imports/{import_id}/commit", import_commits::store)
        .middleware(Timeout::after(MANY_PAIRS));
    route.post("/imports/{import_id}/rollback", import_rollbacks::store);
    route.prefix("/taxes").group(|route| {
        route.put("/types/{code}", taxes::types::update);
        route.delete("/types/{code}", taxes::types::destroy);
        route.put("/mappings", taxes::names::update);
        route.delete("/mappings", taxes::names::destroy);
        route.put("/notices/{supplier_code}", taxes::notices::update);
        route.delete("/unmapped", taxes::unmapped_names::destroy);
    });
}

fn back_office_reads(route: &mut Router) {
    route.get("/stats", stats::show);
    route.get("/bookings/{itinerary_id}", bookings::show);
    route.get(
        "/bookings/{itinerary_id}/room-cancellations",
        booking_room_cancellations::index,
    );
    route.get("/room-cancellations", room_cancellations::index);
    route.get("/booking-changes", booking_changes::index);
    route.get("/change-requests", change_requests::index);
    route.get("/price-disputes", price_disputes::index);
    route.get("/webhook-deliveries", webhook_deliveries::index);
}

fn back_office_writes(route: &mut Router) {
    route.prefix("/bookings/{itinerary_id}").group(|route| {
        route
            .post("/rebook", booking_replacements::store)
            .middleware(recorded(SessionKind::Rebook));
        route
            .delete("/lines/{line_id}", booking_lines::destroy)
            .middleware(recorded(SessionKind::Cancellation));
        route.middleware(recorded(SessionKind::Backoffice)).group(|route| {
            route.put("/hcn", booking_hotel_number::update);
            route.put("/confirm", booking_confirmation::update);
            route.post("/lines", booking_lines::store);
            route.put("/lines/{line_id}/hcn", booking_line_hotel_number::update);
            // Both can give money back to cards.
            route
                .post("/room-cancellations/{id}/settle", room_settlement::store)
                .middleware(Timeout::after(CARD_PROVIDER));
            route
                .post("/retail-settlement", booking_settlement::store)
                .middleware(Timeout::after(CARD_PROVIDER));
        });
    });
    route.post("/change-requests/{id}/resolve", change_request_settlement::store);
    route.post("/change-requests/{id}/resend", change_request_letter::store);
    route.post("/price-disputes/{id}/resolve", price_dispute_settlement::store);
    route.post("/webhook-deliveries/{id}/redeliver", webhook_redelivery::store);
}

/// Reads what the client or agency of the address may be served.
fn access_reads(route: &mut Router) {
    route.get("/supplier-access", supplier_access::show);
    route.get("/supplier-access/history", supplier_access_history::index);
}

fn client_reads(route: &mut Router) {
    route.get("/", clients::index);
    route.get("/{client_id}", clients::show);
    route.get("/{client_id}/payments", client_payments::index);
    route.get("/{client_id}/retail-link/candidates", client_link_candidates::index);
    route.get("/{client_id}/retail-link/preview", client_link_preview::show);
    route.get("/{client_id}/retail-link/history", client_link_history::index);
    route
        .prefix("/{client_id}")
        .middleware(holder(Kind::Client))
        .group(access_reads);
}

fn client_writes(route: &mut Router) {
    route.post("/", clients::store);
    route.put("/{client_id}", clients::update);
    route.post("/{client_id}/payments", client_payments::store);
    route.put("/{client_id}/retail-link", client_link::update);
    route.delete("/{client_id}/retail-link", client_link::destroy);
    route
        .put("/{client_id}/supplier-access", supplier_access::update)
        .middleware(holder(Kind::Client));
}

fn retail_reads(route: &mut Router) {
    route.get("/agencies", agencies::index);
    route.get("/agencies/{agency_id}", agencies::show);
    route.get("/agencies/{agency_id}/users", agency_users::index);
    route.get("/agencies/{agency_id}/ledger", agency_ledger::index);
    route
        .prefix("/agencies/{agency_id}")
        .middleware(holder(Kind::Agency))
        .group(access_reads);
    route.get("/disputes", disputes::index);
    route.get("/settings", retail_settings::show);
    route.get("/invoices", invoices::index);
    route.get("/bookings/{booking_id}/invoice", booking_invoice::show);
}

fn retail_writes(route: &mut Router) {
    route.post("/agencies", agencies::store);
    route.put("/agencies/{agency_id}", agencies::update);
    route.post("/agencies/{agency_id}/users", agency_users::store);
    route.post("/agencies/{agency_id}/payments", agency_ledger::store);
    route
        .put("/agencies/{agency_id}/supplier-access", supplier_access::update)
        .middleware(holder(Kind::Agency));
    route.put("/users/{user_id}", agency_users::update);
    route.put("/settings", retail_settings::update);
    route
        .post("/bookings/{booking_id}/invoice", booking_invoice::store)
        .middleware(LimitUploads::bytes(INVOICE_FORM));
    route.delete("/bookings/{booking_id}/invoice", booking_invoice::destroy);
}
