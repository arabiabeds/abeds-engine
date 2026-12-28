//! Asks the supplier to confirm the price of a rate and keeps it for the client under a token.
//!
//! A client names the rate by the id its search returned. The rest of the stay is known from that
//! search, so a client may leave it out, but what it sends has to agree. The portal still sends an older
//! form: the id as `offer_id`, and the whole stay next to it.
//!
//! What the client pays when the supplier's price has moved since the search:
//!
//! | Now | The client pays |
//! | --- | --- |
//! | lower | the price of the search; the difference stays with us |
//! | higher | the new price, which it sees before it books |
//!
//! An agency of the retail site is not asked for more. It pays the price of the search as long as the supplier's is not
//! above what we sell it for, and there is no quote when it is.

use std::time::{Duration, Instant};

use abeds_db::booking_room::{BookingRoom, TaxLine, TermsLink};
use abeds_db::holds::{NewHold, Party, PartyRoom};
use abeds_db::{attempts, holds};
use abeds_foundation::error::ApiError;
use abeds_search::request::MAX_ROOMS;
use abeds_search::{Pool, normalize_currency, round2, sandbox};
use abeds_sessionlog::SessionId;
use abeds_supplier::{Confirmation, Refundability, RevalidationRequest, Supplier};
use jiff::{SignedDuration, Timestamp};
use laravel::db;
use serde::Deserialize;

use crate::amounts::scaled;
use crate::confirmed::Confirmed;
use crate::create::TEST_TOKEN;
use crate::failure::Failure;
use crate::rooms::{at_searched_prices, rooms};
use crate::selection::{Item, Picked, Selection, partition, refused};
use crate::stay::{Named, Stay, invalid};
use crate::test_mode::TestHold;
use crate::{BookingService, Buyer, test_mode};

/// How long a made-up price is kept, and what a client is told when a hold ends at this very moment.
const TEST_HOLD: SignedDuration = SignedDuration::from_mins(15);

/// The names are those of the JSON body.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct QuoteRequest {
    /// Our id in the older form, in which `rate_id` is the supplier's own code.
    pub offer_id: String,
    pub property_id: String,
    pub room_id: String,
    pub rate_id: String,
    /// One rate per requested room, instead of `rate_id`.
    pub rate_ids: Vec<String>,
    pub checkin: String,
    pub checkout: String,
    pub occupancy: i64,
    /// Only for showing the total in it.
    pub currency: String,
    /// Of the supplier's terms documents. Partners get them in the supplier's usual one.
    #[serde(skip)]
    pub language: String,
}

/// Gives the most a supplier may charge for offers that had these prices in the search, all in this currency. `None`
/// when that cannot be told, and then the supplier may not charge more than it did.
pub type SaleCeiling<'a> = &'a (dyn Fn(&[f64], &str) -> Option<f64> + Send + Sync);

/// Below this a difference is rounding.
const TOLERANCE: f64 = 0.005;

/// A price that is kept for the client.
#[derive(Clone, Debug, PartialEq)]
pub struct Quote {
    /// Books the quote, once.
    pub token: String,
    pub expires_at: Timestamp,
    pub expires_in: SignedDuration,
    /// The stay as the client knows it: our hotel and the id by which it named the rate.
    pub property_id: String,
    pub room_id: String,
    pub rate_id: String,
    pub nightly: f64,
    /// What the client pays, in the supplier's currency.
    pub total: f64,
    pub currency: String,
    /// The total in the currency the client asked for, or unchanged when that has no exchange rate.
    pub display_total: f64,
    pub display_currency: String,
    pub refundable: bool,
    pub cancellation_policy: String,
    pub cancel_deadline: String,
    pub confirmation: Confirmation,
    pub tax_lines: Vec<TaxLine>,
    pub remarks: Vec<String>,
    pub terms_links: Vec<TermsLink>,
    pub bed_type: String,
    pub is_test: bool,
    pub took: Duration,
    /// Every requested room. They keep the supplier's own rate codes, which a partner must not see.
    pub rooms: Vec<BookingRoom>,
}

/// A price that was confirmed and kept, before it is put into the client's words.
struct Held {
    token: String,
    expires_at: Timestamp,
    nightly: f64,
    total: f64,
    currency: String,
    confirmed: Confirmed,
    rooms: Vec<BookingRoom>,
    terms_links: Vec<TermsLink>,
}

/// What the client pays for a price that the supplier confirmed. The table at the top has the rule.
struct ClientPrice {
    nightly: f64,
    total: f64,
    rooms: Vec<BookingRoom>,
}

impl ClientPrice {
    /// With a `ceiling` the client never pays more than the price of its search. Fails when the supplier wants more than
    /// that, and more than the ceiling as well.
    fn of(selection: &Selection, confirmed: &Confirmed, ceiling: Option<SaleCeiling<'_>>) -> Result<Self, Failure> {
        let offer = &selection.lead().found.offer;
        let (supplier, wanted) = (offer.supplier_code, confirmed.total);
        let searched_total = selection.searched_total();
        let is_risen = |searched: f64| wanted > searched + TOLERANCE;
        if let Some(ceiling) = ceiling.filter(|_| searched_total.is_some_and(is_risen)) {
            let most = ceiling(&selection.searched_totals(), offer.currency);
            if most.is_none_or(|most| wanted > most + TOLERANCE) {
                tracing::warn!(
                    supplier,
                    ?searched_total,
                    confirmed = wanted,
                    ?most,
                    "a price rose above what we sell for; no quote"
                );
                return Err(Failure::OfferChanged);
            }
        }

        let rooms = rooms(selection, confirmed);
        let keeps_price = |&searched: &f64| wanted < searched || (ceiling.is_some() && is_risen(searched));
        let Some(searched) = searched_total.filter(keeps_price) else {
            return Ok(Self {
                nightly: confirmed.nightly,
                total: wanted,
                rooms,
            });
        };
        tracing::info!(
            supplier,
            searched,
            confirmed = wanted,
            "a price moved since the search; the client keeps the price of the search"
        );
        Ok(Self {
            nightly: scaled(confirmed.nightly, searched, wanted),
            total: searched,
            rooms: at_searched_prices(selection, rooms),
        })
    }
}

impl BookingService {
    pub async fn quote(&self, buyer: &Buyer, request: QuoteRequest) -> Result<Quote, ApiError> {
        self.quote_within(buyer, request, None).await
    }

    /// Like [`quote`](Self::quote), for a client that never pays more than the price of its search.
    pub async fn quote_within(
        &self,
        buyer: &Buyer,
        mut request: QuoteRequest,
        ceiling: Option<SaleCeiling<'_>>,
    ) -> Result<Quote, ApiError> {
        let started = Instant::now();
        let mut offers = Vec::new();
        let mut handle = None;
        if let Some(Handles { field, ids }) = handles(&mut request)? {
            for id in ids {
                let live = self.offer(buyer, &id).map_err(|_| unknown_rate(field, &id))?;
                offers.push(Picked { id, live });
            }
            let lead = match &offers[..] {
                [_] => 0,
                several => cover(several)?,
            };
            handle = Some(offers[lead].id.clone());
            bind(&mut request, &Item::new(&offers[lead]))?;
        }

        let named = Named {
            property_id: &request.property_id,
            room_id: &request.room_id,
            rate_id: &request.rate_id,
            checkin: &request.checkin,
            checkout: &request.checkout,
            occupancy: request.occupancy,
            currency: &request.currency,
        };
        let stay = named.check((self.clock)())?;
        if offers.is_empty() {
            if request.offer_id.trim().is_empty() {
                if buyer.is_test && is_test_rate(&request.rate_id) {
                    return self.quote_test_rate(&named, &stay, started).await;
                }
                return Err(not_a_rate());
            }
            let id = request.offer_id.clone();
            let live = self.offer(buyer, &id)?;
            offers.push(Picked { id, live });
        }

        let held = self.hold(buyer, &request, &offers, ceiling).await?;
        let (display_total, display_currency) = self.displayed(held.total, &held.currency, &stay.currency);
        Ok(Quote {
            token: held.token,
            expires_at: held.expires_at,
            expires_in: self.left_until(held.expires_at),
            property_id: request.property_id,
            room_id: request.room_id,
            rate_id: handle.unwrap_or(request.rate_id),
            nightly: held.nightly,
            total: held.total,
            currency: held.currency,
            display_total,
            display_currency,
            refundable: held.confirmed.refundable,
            cancellation_policy: held.confirmed.cancellation_policy,
            cancel_deadline: held.confirmed.cancel_deadline,
            confirmation: held.confirmed.confirmation,
            tax_lines: held.confirmed.tax_lines,
            remarks: held.confirmed.remarks,
            terms_links: held.terms_links,
            bed_type: held.rooms[0].bed_type.clone(),
            is_test: buyer.is_test,
            took: started.elapsed(),
            rooms: held.rooms,
        })
    }

    /// The offer with this id, if it is the buyer's and may still be sold to them.
    fn offer(&self, buyer: &Buyer, id: &str) -> Result<abeds_search::LiveOffer, Failure> {
        let now = (self.clock)();
        let offer = self.search.offer(&buyer.tenant, id, now);
        let offer = offer
            .filter(|offer| offer.expires_at > now)
            .ok_or(Failure::OfferUnavailable)?;
        self.check_access(buyer, offer.found().offer.supplier_code)?;
        Ok(offer)
    }

    /// Whether the buyer may still be sold this supplier. The rules can have changed since it saw the
    /// offer.
    pub(crate) fn check_access(&self, buyer: &Buyer, supplier_code: &str) -> Result<(), Failure> {
        let setup = self.search.setup();
        let access = setup.access_of(&buyer.tenant).ok_or(Failure::Unavailable)?;
        match access.allows(supplier_code) {
            true => Ok(()),
            false => Err(Failure::OfferUnavailable),
        }
    }

    /// Confirms the offers and keeps the price.
    async fn hold(
        &self,
        buyer: &Buyer,
        request: &QuoteRequest,
        offers: &[Picked],
        ceiling: Option<SaleCeiling<'_>>,
    ) -> Result<Held, Failure> {
        let selection = Selection::plan(offers)?;
        let lead = selection.lead();
        let search = &lead.live.search;
        if !buyer.is_test
            && let Some(recorder) = &buyer.recorder
            && let Some(session) = SessionId::parse(&search.session_id)
        {
            // What the supplier is asked now belongs next to what it was asked in the search.
            recorder.resolve(&session).await;
        }

        let setup = self.search.setup();
        let (seller, supplier_code) = (lead.live.seller, lead.found.offer.supplier_code);
        let supplier = setup
            .connections
            .for_sale(search.organization_id, supplier_code, seller.account_id);
        // In test mode nobody is asked, so the main account may be missing. An account of its own is
        // part of what the client may be sold, and that is checked here as well.
        let is_sold = supplier.is_some() || (buyer.is_test && seller.account_id.is_none());
        if !is_sold || !is_named(lead, request) {
            return Err(Failure::OfferChanged);
        }
        if selection.is_combined() && supplier.is_some_and(|supplier| supplier.multi_room().is_none()) {
            return refused(
                "this supplier books one room per reservation; quote a rate that prices every requested room, \
                 or search the rooms separately",
            );
        }
        let links = supplier.map(|supplier| terms_links(&**supplier, &request.language));
        let links = links.unwrap_or_default();
        if buyer.is_test {
            return Ok(self.hold_test(buyer, &selection, links));
        }

        let supplier = supplier.ok_or(Failure::OfferChanged)?;
        let quote = confirm(&**supplier, &selection).await?;
        if quote.currency != lead.found.offer.currency {
            return Err(Failure::OfferChanged);
        }
        let Some(confirmation) = quote.confirmation.filter(|_| quote.total_amount >= 0.0) else {
            tracing::error!(
                supplier = supplier_code,
                "a supplier's quote has no price or no confirmation"
            );
            return Err(Failure::Rejected);
        };
        let expires_at = selection.expires_at().min(quote.expires_at.unwrap_or(Timestamp::MAX));
        if expires_at <= (self.clock)() {
            return Err(Failure::OfferUnavailable);
        }
        let sealed_state = self.sealer.seal(&quote.state);
        let confirmed = Confirmed::new(quote, confirmation, &**supplier, &setup.tax_labels);
        let price = ClientPrice::of(&selection, &confirmed, ceiling)?;
        let kept = self.keep(buyer, &selection, &confirmed, &price, sealed_state, expires_at);
        Ok(Held {
            token: kept.await?,
            expires_at,
            nightly: price.nightly,
            total: price.total,
            currency: lead.found.offer.currency.to_owned(),
            confirmed,
            rooms: price.rooms,
            terms_links: links,
        })
    }

    /// Keeps the price of the search as if the supplier had confirmed it.
    fn hold_test(&self, buyer: &Buyer, selection: &Selection<'_>, terms_links: Vec<TermsLink>) -> Held {
        let lead = selection.lead();
        let (search, offer) = (&lead.live.search, &lead.found.offer);
        let confirmed = test_mode::as_searched(selection);
        let rooms = rooms(selection, &confirmed);
        let token = format!("{TEST_TOKEN}{}", random_hex::<12>().to_uppercase());
        let expires_at = selection.expires_at();
        let hold = TestHold {
            supplier_code: offer.supplier_code.to_owned(),
            hotel_id: lead.found.hotel_id.to_owned(),
            property_id: offer.property_id.to_owned(),
            room_id: offer.source_room_id.to_owned(),
            rate_id: offer.rate_id.to_owned(),
            checkin: search.checkin,
            checkout: search.checkout,
            adults: lead.adults(),
            currency: offer.currency.to_owned(),
            total: confirmed.total,
            refundable: confirmed.refundable,
            confirmation: confirmed.confirmation,
            expires_at,
            rooms: rooms.clone(),
        };
        let now = (self.clock)();
        self.test_holds
            .keep(token.clone(), &buyer.tenant, expires_at, hold, now);
        Held {
            token,
            expires_at,
            nightly: round2(confirmed.nightly),
            total: round2(confirmed.total),
            currency: offer.currency.to_owned(),
            confirmed,
            rooms,
            terms_links,
        }
    }

    /// Writes the price down and returns the token that books it.
    async fn keep(
        &self,
        buyer: &Buyer,
        selection: &Selection<'_>,
        confirmed: &Confirmed,
        price: &ClientPrice,
        sealed_state: Vec<u8>,
        expires_at: Timestamp,
    ) -> Result<String, Failure> {
        let lead = selection.lead();
        let (search, seller, offer) = (&lead.live.search, lead.live.seller, &lead.found.offer);
        let token = random_hex::<32>();
        let session_id = match &buyer.recorder {
            Some(recorder) => Some(recorder.id().await.to_string()),
            None => None,
        };
        let hold = NewHold {
            organization_id: search.organization_id,
            token: &token,
            client_id: &buyer.tenant,
            supplier_id: seller.supplier_id,
            supplier_code: offer.supplier_code,
            account_id: seller.account_id,
            hotel_id: lead.found.hotel_id,
            property_id: offer.property_id,
            room_id: offer.source_room_id,
            rate_id: offer.rate_id,
            checkin: search.checkin,
            checkout: search.checkout,
            party: party(lead),
            currency: offer.currency,
            total: price.total,
            searched_total: selection.searched_total(),
            supplier_total: confirmed.total,
            refundable: confirmed.refundable,
            cancellation_policy: &confirmed.cancellation_policy,
            confirmation: confirmed.confirmation.as_str(),
            sealed_state,
            expires_at,
            session_id: session_id.as_deref(),
            rooms: &price.rooms,
        };
        let id = db::transaction(async |tx| {
            let id = holds::create(tx, &hold).await?;
            if let Some(id) = id {
                attempts::record_quote(tx, id, offer.supplier_code, &token).await?;
            }
            Ok(id)
        })
        .await?;
        if id.is_none() {
            tracing::error!(
                supplier = offer.supplier_code,
                "an offer names an account of another supplier"
            );
            return Err(Failure::Unavailable);
        }
        Ok(token)
    }

    /// The price of a made-up rate.
    async fn quote_test_rate(&self, named: &Named<'_>, stay: &Stay, started: Instant) -> Result<Quote, ApiError> {
        let test_mode::Found {
            property_id,
            room_id,
            rate,
            confirmation,
            ..
        } = test_mode::find(named, stay, &self.search.amenities()).await?;
        let expires_at = (self.clock)() + TEST_HOLD;
        let cancellation_policy = rate.cancellation_policy();
        let refundable = rate.is_refundable();
        let room = BookingRoom {
            room_id: room_id.clone(),
            rate_id: named.rate_id.to_owned(),
            nightly_amount: rate.nightly,
            total_amount: rate.total,
            refundable,
            refundability: Refundability::of(refundable).as_str().to_owned(),
            cancellation_policy: cancellation_policy.clone(),
            adults: named.occupancy,
            ..Default::default()
        };
        // A made-up price has the same number in every currency.
        Ok(Quote {
            token: format!("{TEST_TOKEN}{}", random_hex::<5>().to_uppercase()),
            expires_at,
            expires_in: TEST_HOLD,
            property_id,
            room_id,
            rate_id: named.rate_id.to_owned(),
            nightly: rate.nightly,
            total: rate.total,
            currency: stay.currency.clone(),
            display_total: rate.total,
            display_currency: stay.currency.clone(),
            refundable,
            cancellation_policy,
            cancel_deadline: String::new(),
            confirmation,
            tax_lines: Vec::new(),
            remarks: Vec::new(),
            terms_links: Vec::new(),
            bed_type: String::new(),
            is_test: true,
            took: started.elapsed(),
            rooms: vec![room],
        })
    }

    /// A total in the currency the client asked for.
    fn displayed(&self, total: f64, currency: &str, wanted: &str) -> (f64, String) {
        let converted = (normalize_currency(currency) != wanted)
            .then(|| self.search.setup().fx.convert(total, currency, wanted))
            .flatten();
        (converted.map_or(total, round2), wanted.to_owned())
    }

    fn left_until(&self, expires_at: Timestamp) -> SignedDuration {
        match expires_at.duration_since((self.clock)()) {
            left if left.as_secs() > 0 => left,
            _ => TEST_HOLD,
        }
    }
}

/// The rates a client named by our ids, and the field it named them in.
struct Handles {
    field: &'static str,
    ids: Vec<String>,
}

/// `None` for the older form and for a made-up rate, whose stay the client sends itself.
fn handles(request: &mut QuoteRequest) -> Result<Option<Handles>, ApiError> {
    let mut rate_ids = std::mem::take(&mut request.rate_ids);
    if !rate_ids.is_empty() && !(request.rate_id.trim().is_empty() && request.offer_id.trim().is_empty()) {
        return Err(invalid("rate_ids", "send rate_id or rate_ids, not both"));
    }
    if rate_ids.len() > 1 {
        return several(rate_ids).map(Some);
    }
    if let Some(only) = rate_ids.pop() {
        request.rate_id = only;
    }

    let QuoteRequest { offer_id, rate_id, .. } = &*request;
    if Pool::is_id(rate_id) && (offer_id.is_empty() || offer_id == rate_id) {
        return Ok(Some(Handles {
            field: "rate_id",
            ids: vec![rate_id.clone()],
        }));
    }
    if offer_id.is_empty() && !is_test_rate(rate_id) {
        return Err(not_a_rate());
    }
    Ok(None)
}

fn several(rate_ids: Vec<String>) -> Result<Handles, ApiError> {
    if rate_ids.len() > MAX_ROOMS {
        let message = format!("rate_ids names at most {MAX_ROOMS} rates, one per requested room");
        return Err(invalid("rate_ids", message));
    }
    let mut ids: Vec<String> = Vec::with_capacity(rate_ids.len());
    for id in rate_ids {
        let id = id.trim();
        if !Pool::is_id(id) {
            let message = "every rate_ids element must be a rate_id a search returned";
            return Err(invalid("rate_ids", message));
        }
        if ids.iter().any(|other| other == id) {
            return Err(invalid("rate_ids", format!("rate_ids names {id} twice")));
        }
        ids.push(id.to_owned());
    }
    Ok(Handles { field: "rate_ids", ids })
}

fn is_test_rate(rate_id: &str) -> bool {
    rate_id.starts_with(sandbox::ID_PREFIX)
}

fn not_a_rate() -> ApiError {
    invalid("rate_id", "rate_id must be the rate_id a search returned")
}

fn unknown_rate(field: &str, id: &str) -> ApiError {
    let message = format!(
        "rate_id {id} is unknown or has expired (a rate is quotable for 15 minutes after the search); search again"
    );
    ApiError::not_found(message).with_field(field)
}

/// The place of the offer that prices the first room. Refuses offers that do not price every requested
/// room exactly once.
fn cover(offers: &[Picked]) -> Result<usize, Failure> {
    let items: Vec<Item> = offers.iter().map(Item::new).collect();
    let covers = items.iter().map(|item| &item.found.offer.room_indexes[..]);
    Ok(partition(items[0].requested_rooms(), covers)?[0])
}

/// Fills in the stay behind an offer. What the client sent has to agree with it.
fn bind(request: &mut QuoteRequest, item: &Item) -> Result<(), ApiError> {
    let offer = &item.found.offer;
    let hotel_id = item.found.hotel_id;
    let (checkin, checkout) = (
        item.live.search.checkin.to_string(),
        item.live.search.checkout.to_string(),
    );
    let adults = i64::from(item.adults());
    let agrees = |sent: &str, with: &[&str]| sent.trim().is_empty() || with.contains(&sent.trim());
    for (field, agrees) in [
        (
            "property_id",
            agrees(&request.property_id, &[offer.property_id, hotel_id]),
        ),
        ("room_id", agrees(&request.room_id, &[offer.source_room_id])),
        ("checkin", agrees(&request.checkin, &[&checkin])),
        ("checkout", agrees(&request.checkout, &[&checkout])),
        ("occupancy", [0, adults].contains(&request.occupancy)),
    ] {
        if !agrees {
            let message =
                format!("rate_id was issued for a different {field}; send the values the search returned or omit them");
            return Err(ApiError::conflict(message).with_field(field));
        }
    }
    let property_id = if hotel_id.is_empty() {
        offer.property_id
    } else {
        hotel_id
    };
    request.property_id = property_id.to_owned();
    request.room_id = offer.source_room_id.to_owned();
    request.rate_id = offer.rate_id.to_owned();
    request.checkin = checkin;
    request.checkout = checkout;
    request.occupancy = adults;
    Ok(())
}

/// Whether the stay of the request is that of the offer. It decides in the older form, in which the
/// client sends all of it.
fn is_named(item: &Item, request: &QuoteRequest) -> bool {
    let offer = &item.found.offer;
    let search = &item.live.search;
    let is_property = request.property_id == offer.property_id
        || (!item.found.hotel_id.is_empty() && request.property_id == item.found.hotel_id);
    is_property
        && (request.room_id.as_str(), request.rate_id.as_str()) == (offer.source_room_id, offer.rate_id)
        && (&request.checkin, &request.checkout) == (&search.checkin.to_string(), &search.checkout.to_string())
        && request.occupancy == i64::from(item.adults())
}

/// Asks the supplier. It hears its own names and currency, never ours or the client's.
async fn confirm(supplier: &dyn Supplier, selection: &Selection<'_>) -> Result<abeds_supplier::Quote, Failure> {
    let lead = selection.lead();
    let offer = &lead.found.offer;
    let request = RevalidationRequest {
        property_id: offer.property_id.to_owned(),
        room_id: offer.source_room_id.to_owned(),
        rate_id: offer.rate_id.to_owned(),
        checkin: lead.live.search.checkin.to_string(),
        checkout: lead.live.search.checkout.to_string(),
        occupancy: lead.adults(),
        currency: offer.currency.to_owned(),
    };
    let states = selection.states();
    let quote = match supplier.multi_room().filter(|_| selection.is_combined()) {
        Some(supplier) => supplier.revalidate_selection(&states, &request).await,
        None => supplier.revalidate(states[0], &request).await,
    };
    Ok(quote?)
}

fn party(lead: &Item) -> Party {
    let rooms = lead.party().iter();
    Party {
        adults: lead.adults(),
        rooms: rooms
            .map(|room| PartyRoom {
                adults: room.adults,
                children_ages: room.children_ages.clone(),
            })
            .collect(),
    }
}

pub(crate) fn terms_links(supplier: &dyn Supplier, language: &str) -> Vec<TermsLink> {
    let links = supplier.terms_links(language).into_iter();
    links
        .map(|link| TermsLink {
            r#type: link.kind,
            label: link.label,
            url: link.url,
        })
        .collect()
}

pub(crate) fn random_hex<const BYTES: usize>() -> String {
    let mut bytes = [0; BYTES];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    hex::encode(bytes)
}
