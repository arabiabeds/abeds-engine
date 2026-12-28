//! An operator who acts for somebody else: searches as a client or an agency, and books for an agency.
//!
//! ```text
//! subject    whom the operator searches as      the platform runs the search as them
//! seen_by    what they would see of it          an agency's prices and terms, for every rate of the answer
//!            one hotel, for an agency  ──> kept as a search of that agency which only this operator finds
//! quote      an offer of such a search          the agency's own quote, with what the supplier and every level gets
//! book       that quote, on the agency's credit
//! ```
//!
//! A quote and a booking are made as a user of the agency: the prices, the credit, the ledger and the e-mails are those of
//! any other booking of theirs. The agency reads that we did it, and not which of us. The name of the operator stands in
//! a journal of its own (see `operator_actions`).
//!
//! The searches lie apart from those of the agents. There is only room for so many, and an operator must not push out the
//! search of somebody who is about to book.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use abeds_auth::internal::Operator;
use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::retail_bookings::CREDIT;
use abeds_db::subjects::{self, BuyingAgency, Wanted};
use abeds_db::{Result, retail_agencies, retail_users};
use abeds_foundation::error::{ApiError, Code};
use abeds_foundation::json::to_raw;
use abeds_search::act_as::{ActingAs, Subject, SubjectKind};
use abeds_search::offer::Refundability;
use abeds_search::{Answer, Revision, lower_case};
use abeds_sessionlog::Recorder;
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

use crate::bookings::{BookingPage, LeadGuest, NewBooking};
use crate::input::invalid;
use crate::pricing::Chain;
use crate::quote::{LevelCredit, QuotePage, Quoted};
use crate::search::{Occupancy, Owner, Rate, Run, SearchInput, State, View, Wishes};
use crate::settings::Settings;
use crate::taxes::Taxes;
use crate::terms::CancelStep;
use crate::{OperatorDesk, RetailService, refused};

/// What an agency reads as the name of whoever of us acted on its booking.
pub(crate) const ON_BEHALF: &str = "arabiabeds";

/// What an agency would see of a search: `act_as` in the operator's answer.
#[derive(Serialize)]
struct SeenByAgency<'a> {
    kind: SubjectKind,
    id: i64,
    name: &'a str,
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    path: &'a [String],
    currency: &'a str,
    /// From the root to the agency itself.
    chain: Vec<SeenLevel<'a>>,
    /// How much earlier than for us free cancellation ends.
    #[serde(skip_serializing_if = "is_zero")]
    buffer_hours: i64,
    /// By offer id. A rate the agency would not see has none.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    rates: BTreeMap<&'a str, SeenRate<'a>>,
    /// What a quote for the agency names. Only a search for one hotel has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    retail_search_id: Option<String>,
}

#[derive(Serialize)]
struct SeenLevel<'a> {
    agency_id: i64,
    name: &'a str,
    percent: f64,
}

#[derive(Serialize)]
struct SeenRate<'a> {
    net_nightly: f64,
    net_total: f64,
    refundability: Refundability,
    #[serde(skip_serializing_if = "String::is_empty")]
    cancel_deadline: String,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    deadline_known: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    taxes: Option<Taxes<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cancel_schedule: Option<Vec<CancelStep>>,
}

/// An offer of a search the operator made as the agency.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct QuoteOnBehalf {
    pub agency_id: i64,
    pub search_id: String,
    pub offer_ids: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct BookingOnBehalf {
    pub agency_id: i64,
    pub quote_id: String,
    pub guest: LeadGuest,
    pub special_requests: String,
    /// Empty, or the word for credit.
    pub payment_method: String,
}

/// The quote as the agency gets it, and what only the operator sees.
#[derive(Debug, Serialize)]
pub struct QuotedOnBehalf {
    pub quote: Arc<QuotePage>,
    pub supplier_total: f64,
    pub supplier_currency: String,
    /// What the booking costs every level and what each has left, the root first.
    pub credit_levels: Vec<CreditLevel>,
    pub booked_for: BookedFor,
    pub owner: BookingOwner,
}

#[derive(Debug, Serialize)]
pub struct CreditLevel {
    pub agency_id: i64,
    pub agency_name: String,
    pub currency: String,
    pub available: f64,
    pub needed: f64,
    pub sufficient: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unlimited: bool,
}

#[derive(Debug, Serialize)]
pub struct BookedFor {
    pub agency_id: i64,
    pub agency_name: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<String>,
}

/// The user of the agency whose booking it is.
#[derive(Debug, Serialize)]
pub struct BookingOwner {
    pub user_id: i64,
    pub full_name: String,
}

#[derive(Debug, Serialize)]
pub struct BookedOnBehalf {
    pub booking: BookingPage,
    pub booked_for: BookedFor,
    pub operator: String,
}

impl OperatorDesk<'_> {
    /// The clients and agencies of the operator's organization whose name has `text` in it, by name.
    pub async fn subjects(&self, text: &str, limit: usize) -> Result<Vec<Subject>> {
        let wanted = Wanted {
            organization_id: self.workplace()?,
            id: None,
            text,
        };
        let agencies = subjects::agencies(wanted, limit as i64).await?;
        let mut found = self.clients_of(wanted).await?;
        found.extend(agencies.into_iter().map(as_agency));
        found.sort_by_cached_key(|subject| lower_case(&subject.name));
        found.truncate(limit);
        Ok(found)
    }

    /// Whom the operator's browser names: `client:<id>` or `agency:<id>`. Somebody who cannot buy today is not told from
    /// somebody who does not exist.
    pub async fn subject(&self, named: &str) -> Result<Subject> {
        let organization_id = self.workplace()?;
        let parts = named.trim().split_once(':');
        let id = parts
            .and_then(|(_, id)| id.trim().parse::<i64>().ok())
            .filter(|id| *id > 0);
        let kind = [SubjectKind::Client, SubjectKind::Agency]
            .into_iter()
            .find(|kind| parts.is_some_and(|(name, _)| name == kind.as_str()));
        let (Some(id), Some(kind)) = (id, kind) else {
            let message = "X-Abeds-Act-As must be client:<id> or agency:<id>";
            return Err(refused(ApiError::invalid(message)));
        };
        if kind == SubjectKind::Agency {
            return self.agency(id).await;
        }
        let wanted = Wanted {
            organization_id,
            id: Some(id),
            text: "",
        };
        self.clients_of(wanted).await?.pop().ok_or_else(nobody)
    }

    /// What the subject would see of a search that ran as them. `answer` is the one the operator gets of it.
    pub async fn seen_by(
        &self,
        subject: &Subject,
        found: &Arc<Revision>,
        answer: &Answer<'_>,
    ) -> Result<Box<RawValue>> {
        let currency = answer.currency;
        if subject.kind == SubjectKind::Client {
            let seen = ActingAs::client(subject.id, &subject.name, currency, &answer.properties);
            return Ok(to_raw(&seen)?);
        }
        let retail = self.retail;
        let path = retail_agencies::chain(subject.id).await?;
        let settings = Settings::read().await;
        let now = (retail.clock)();
        let request = found.outcome.request();
        let is_for_one_hotel = request.property_ids.len() == 1;
        let party = request.party.iter().map(|room| Occupancy {
            adults: room.adults.into(),
            children_ages: room.children_ages.iter().map(|age| i64::from(*age)).collect(),
        });
        let view = View {
            chain: Chain::new(&path, settings.default_markup_percent),
            cancel_buffer: settings.cancel_buffer,
            wishes: Wishes::default(),
            checkin: request.checkin,
            checkout: request.checkout,
            nights: request.nights,
            currency: currency.to_owned(),
            is_for_one_hotel,
            reference: None,
            party: party.collect(),
        };
        let setup = retail.search.setup();
        let hotels = view.hotels(&answer.properties, &setup.tax_labels, now);
        let rooms = hotels.into_iter().flat_map(|hotel| hotel.rooms);
        let rates = rooms
            .flat_map(|room| room.rates)
            .map(|rate| (rate.offer_id, SeenRate::from(rate)));
        let mut seen = SeenByAgency {
            kind: subject.kind,
            id: subject.id,
            name: &subject.name,
            path: &subject.path,
            currency,
            chain: view.chain.percents().zip(&path).map(SeenLevel::from).collect(),
            buffer_hours: settings.cancel_buffer.as_hours(),
            rates: rates.collect(),
            retail_search_id: None,
        };
        let mut party = SearchInput {
            occupancies: view.party.clone(),
            ..Default::default()
        };
        // The platform takes larger parties than an agency can book.
        if !is_for_one_hotel || answer.properties.is_empty() || party.check_party().is_err() {
            return Ok(to_raw(&seen)?);
        }
        let id = format!("rs_{}", hex::encode(rand::random::<[u8; 16]>()));
        seen.retail_search_id = Some(id.clone());
        let seen = to_raw(&seen)?;
        let run = Run::new(id, self.owner_of(subject.id), now, Duration::ZERO, view);
        run.publish(State::finished(found.clone(), now));
        retail.adopted.keep(Arc::new(run), now);
        Ok(seen)
    }

    /// Quotes an offer of [`seen_by`](Self::seen_by) for the agency.
    pub async fn quote_on_behalf(&self, recorder: Option<Recorder>, asked: QuoteOnBehalf) -> Result<QuotedOnBehalf> {
        self.workplace()?;
        let search_id = asked.search_id.trim();
        check_agency(asked.agency_id)?;
        if search_id.is_empty() {
            return Err(invalid("search_id", "search_id is required"));
        }
        if asked.offer_ids.is_empty() {
            return Err(invalid("offer_ids", "offer_ids must name at least one offer"));
        }
        let (subject, owner) = self.acting_for(asked.agency_id, recorder.as_ref()).await?;
        let retail = self.retail;
        let run = retail
            .adopted
            .of(&self.owner_of(subject.id), search_id, (retail.clock)());
        let run = run.ok_or_else(|| refused(ApiError::not_found("this search has expired; search again")))?;
        let operator = Some(&*self.operator.name);
        let quoted = retail
            .quote_run(&owner, recorder, &run, &asked.offer_ids, operator)
            .await?;
        let Quoted {
            page,
            supplier_total,
            supplier_currency,
            credits,
        } = quoted;
        let path = retail_agencies::chain(subject.id).await?;
        let level = |level: LevelCredit| CreditLevel {
            agency_id: level.charge.agency_id,
            agency_name: name_in(&path, level.charge.agency_id),
            sufficient: level.is_enough(),
            available: level.credit.available,
            unlimited: level.credit.unlimited,
            currency: level.credit.credit_currency,
            needed: level.charge.credit_amount,
        };
        Ok(QuotedOnBehalf {
            quote: page,
            supplier_total,
            supplier_currency,
            credit_levels: credits.into_iter().map(level).collect(),
            booked_for: subject.into(),
            owner: BookingOwner {
                user_id: owner.user.id,
                full_name: owner.user.full_name,
            },
        })
    }

    /// The agency, and the user of it whose booking it becomes.
    async fn acting_for(&self, agency_id: i64, recorder: Option<&Recorder>) -> Result<(Subject, RetailPrincipal)> {
        let subject = self.agency(agency_id).await?;
        let owner = owner_in(agency_id).await?;
        if let Some(recorder) = recorder {
            recorder.summarize(subject.summary(&self.operator.name)).await;
        }
        Ok((subject, owner))
    }

    async fn agency(&self, id: i64) -> Result<Subject> {
        let wanted = Wanted {
            organization_id: self.workplace()?,
            id: Some(id),
            text: "",
        };
        let agency = subjects::agencies(wanted, 1).await?.pop();
        agency.map(as_agency).ok_or_else(nobody)
    }

    /// Those with a key that works here and is not for trying things out.
    async fn clients_of(&self, wanted: Wanted<'_>) -> Result<Vec<Subject>> {
        let clients = subjects::clients(wanted).await?.into_iter();
        let clients = clients.filter(|client| self.retail.has_live_key(&client.api_key));
        let subject = |client: subjects::BuyingClient| Subject {
            kind: SubjectKind::Client,
            id: client.id,
            name: client.name,
            path: Vec::new(),
            default_currency: String::new(),
            tenant: client.api_key,
        };
        Ok(clients.map(subject).collect())
    }

    /// The organization in which the operator looks for somebody.
    fn workplace(&self) -> Result<i64> {
        if self.operator.has_chosen {
            return Ok(self.operator.organization_id);
        }
        let message = "select an Organization context before searching as a client or agency";
        Err(refused(ApiError::forbidden(message)))
    }

    fn owner_of(&self, agency_id: i64) -> Owner {
        Owner::Operator {
            name: self.operator.name.clone(),
            agency_id,
        }
    }
}

impl RetailService {
    /// Books a quote that an operator made for an agency. It is paid with the agency's credit, and with nothing else.
    pub async fn book_on_behalf(
        self: &Arc<Self>,
        operator: &Operator,
        recorder: Option<Recorder>,
        new: BookingOnBehalf,
    ) -> Result<BookedOnBehalf> {
        let desk = self.desk(operator);
        desk.workplace()?;
        let BookingOnBehalf {
            agency_id,
            quote_id,
            mut guest,
            special_requests,
            payment_method,
        } = new;
        check_agency(agency_id)?;
        let quote_id = quote_id.trim().to_owned();
        if quote_id.is_empty() {
            return Err(invalid("quote_id", "quote_id is required"));
        }
        if !matches!(payment_method.trim(), "" | CREDIT) {
            let message = "a booking on behalf of an agency is paid from its credit only";
            return Err(invalid("payment_method", message));
        }
        let (subject, owner) = desk.acting_for(agency_id, recorder.as_ref()).await?;
        guest.phone = international(&guest.phone)?;
        let booking = NewBooking {
            quote_id,
            guest,
            special_requests,
            payment_method: String::new(),
        };
        let operator = &operator.name;
        let booking = self.book_as(&owner, recorder, booking, Some(operator)).await?;
        Ok(BookedOnBehalf {
            booking,
            booked_for: subject.into(),
            operator: operator.clone(),
        })
    }
}

/// The first one who looks after the agency's users and may book on credit, or else the first who may book on credit. It
/// goes by what they may do, not by what their role is called.
async fn owner_in(agency_id: i64) -> Result<RetailPrincipal> {
    let users = retail_users::of_agency(agency_id).await?.into_iter();
    let users = users.filter_map(RetailPrincipal::of);
    let buyers = users.filter(|user| user.can(Permission::Book) && user.can(Permission::PayWithCredit));
    let owner = buyers.min_by_key(|user| (!user.can(Permission::ManageUsers), user.user.id));
    owner.ok_or_else(|| {
        let message = "the agency has no active user who may book on credit; ask the agency to add or reactivate one";
        refused(ApiError::new(Code::RuleViolation, message).with_detail("reason", &"no_booking_user"))
    })
}

fn as_agency(agency: BuyingAgency) -> Subject {
    let BuyingAgency {
        id,
        name,
        default_currency,
        path,
    } = agency;
    Subject {
        kind: SubjectKind::Agency,
        id,
        name,
        // A root is above everybody it could be mistaken for.
        path: if path.len() > 1 { path } else { Vec::new() },
        default_currency,
        tenant: abeds_auth::retail::commerce_tenant(id),
    }
}

fn nobody() -> abeds_db::Error {
    refused(ApiError::not_found("no such client or agency to search as"))
}

fn check_agency(id: i64) -> Result<()> {
    if id > 0 {
        return Ok(());
    }
    Err(invalid("agency_id", "agency_id must be a positive integer"))
}

/// The number without what people put between its digits. A supplier needs one that works from anywhere, and an operator
/// has no agency's own number to fall back on.
fn international(phone: &str) -> Result<String> {
    let phone: String = phone.trim().chars().filter(|c| !" -().".contains(*c)).collect();
    let digits = phone.strip_prefix('+').unwrap_or_default();
    let is_number = digits.bytes().all(|digit| digit.is_ascii_digit()) && !digits.starts_with('0');
    if is_number && (7..=15).contains(&digits.len()) {
        return Ok(phone);
    }
    let message = "the guest's phone is required in international form, for example +971501234567";
    Err(invalid("guest.phone", message))
}

pub(crate) fn name_in(path: &[retail_agencies::Level], agency_id: i64) -> String {
    let level = path.iter().find(|level| level.agency_id == agency_id);
    level.map(|level| level.name.clone()).unwrap_or_default()
}

fn is_zero(hours: &i64) -> bool {
    *hours == 0
}

impl From<Subject> for BookedFor {
    fn from(subject: Subject) -> Self {
        Self {
            agency_id: subject.id,
            agency_name: subject.name,
            path: subject.path,
        }
    }
}

impl<'a> From<((i64, f64), &'a retail_agencies::Level)> for SeenLevel<'a> {
    fn from(((agency_id, percent), level): ((i64, f64), &'a retail_agencies::Level)) -> Self {
        Self {
            agency_id,
            name: &level.name,
            percent,
        }
    }
}

impl<'a> From<Rate<'a>> for SeenRate<'a> {
    fn from(rate: Rate<'a>) -> Self {
        Self {
            net_nightly: rate.price.net_nightly,
            net_total: rate.price.net_total,
            refundability: rate.refundability,
            cancel_deadline: rate.cancel_deadline,
            deadline_known: rate.deadline_known,
            taxes: rate.taxes,
            cancel_schedule: rate.cancel_schedule,
        }
    }
}
