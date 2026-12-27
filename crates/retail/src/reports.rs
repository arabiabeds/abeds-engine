//! What an accountant needs: the bookings and the money of a period for every agency of the tree, who owes whom, and the
//! same as files for a spreadsheet.

mod table;

use abeds_auth::retail::{Permission, RetailPrincipal};
use abeds_db::credit::{self, AgencyCredit};
use abeds_db::retail_bookings::{CONFIRMED, Filter, ON_REQUEST};
use abeds_db::retail_reports::{self, ClientLine, Line, Turnover};
use abeds_db::{Result, retail_agencies, retail_ledger};
use abeds_foundation::error::ApiError;
use abeds_search::request::calendar_day;
use abeds_search::round2;
use laravel::lang;
use serde::Serialize;

pub use self::table::Export;
use self::table::{Cell, Format, Table};
use crate::api_bookings::{ApiCounts, nights, retail_status};
use crate::bookings::BookingList;
use crate::input::invalid;
use crate::wording::{day, language_of, moment};
use crate::{RetailService, lacks, reach, refused, require};

/// The most rows of a file. Whoever has more takes them in parts: a file that silently ends early looks complete.
const MOST: u64 = 20_000;

/// Which bookings a report is about, as the address says it. An empty field, or a zero, leaves its part open.
#[derive(Clone, Debug, Default)]
pub struct Period {
    /// The first and the last day, `YYYY-MM-DD`.
    pub from: String,
    pub to: String,
    /// Whether the days are those of arrival. Otherwise they are those on which the bookings were made.
    pub is_by_checkin: bool,
    pub agency_id: i64,
    pub status: String,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub from: String,
    pub to: String,
    pub by_checkin: bool,
    pub agencies: Vec<AgencyReport>,
    pub balances: Vec<Balance>,
    /// The site asks for it. Nothing is ever left out here, because the database adds up.
    pub truncated: bool,
    /// The bookings of the client that is linked to the agency, if it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api: Option<ApiCounts>,
}

#[derive(Debug, Serialize)]
pub struct AgencyReport {
    pub agency_id: i64,
    pub name: String,
    /// How far it is below the user's agency.
    pub depth: i32,
    pub bookings: i64,
    pub confirmed: i64,
    pub on_request: i64,
    pub cancelled: i64,
    pub by_card: i64,
    pub totals: Vec<CurrencyTotal>,
}

#[derive(Debug, Serialize)]
pub struct CurrencyTotal {
    pub currency: String,
    pub sale: f64,
    /// What the user's agency was charged for these bookings.
    pub cost: f64,
    pub refund: f64,
}

/// What an agency owes the one above it, or gets from it when that is negative.
#[derive(Debug, Serialize)]
pub struct Balance {
    pub name: String,
    pub depth: i32,
    #[serde(flatten)]
    pub credit: AgencyCredit,
}

impl RetailService {
    pub async fn report(&self, who: &RetailPrincipal, period: Period) -> Result<Report> {
        self.reach_period(who, &period).await?;
        require(who, Permission::ViewFinance)?;
        period.check()?;
        let above = who.user.agency_id;
        let below = retail_agencies::all_below(above).await?;
        let mut sums = retail_reports::turnover(&period.filter(above)).await?;
        let mut credits = credit::of_all_below(above).await?;

        let (mut agencies, mut balances) = (Vec::with_capacity(below.len()), Vec::with_capacity(below.len()));
        for agency in below {
            let of_agency = sums.extract_if(.., |sum| sum.agency_id == agency.id).collect();
            if let Some(at) = credits.iter().position(|credit| credit.agency_id == agency.id) {
                let mut credit = credits.swap_remove(at);
                credit.outstanding = round2(credit.outstanding);
                credit.available = round2(credit.available);
                balances.push(Balance {
                    name: agency.name.clone(),
                    depth: agency.depth,
                    credit,
                });
            }
            agencies.push(AgencyReport::of(agency.id, agency.name, agency.depth, of_agency));
        }
        let api = match self.reported_client(who, &period).await {
            Some(client) => client.counts(&period).await,
            None => None,
        };
        Ok(Report {
            from: period.from,
            to: period.to,
            by_checkin: period.is_by_checkin,
            agencies,
            balances,
            truncated: false,
            api,
        })
    }

    /// The bookings of a period, with what they cost the user's agency. An empty language stands for the user's. The
    /// bookings of the agency's client come after its own, and then a last column tells the two apart.
    pub async fn export_report(
        &self,
        who: &RetailPrincipal,
        period: Period,
        format: &str,
        language: &str,
    ) -> Result<Export> {
        self.reach_period(who, &period).await?;
        require(who, Permission::Export)?;
        period.check()?;
        let format = format_of(format)?;
        let lines = lines(&period.filter(who.user.agency_id)).await?;
        let of_client = match self.reported_client(who, &period).await {
            Some(client) => Some(client.lines(&period, MOST + 1).await?),
            None => None,
        };
        is_complete(lines.len() + of_client.as_ref().map_or(0, Vec::len))?;
        speak(who, language);
        let columns = [
            column(lang::get!("Booked on"), |line| made_on(line).into()),
            column(lang::get!("Reference"), |line| line.itinerary_id.clone().into()),
            column(lang::get!("Agency"), |line| line.agency_name.clone().into()),
            column(lang::get!("Booked by"), |line| line.user_name.clone().into()),
            column(lang::get!("Hotel"), |line| line.hotel_name.clone().into()),
            column(lang::get!("Room"), |line| line.room_name.clone().into()),
            column(lang::get!("Board"), |line| line.board_type.clone().into()),
            column(lang::get!("Check-in"), |line| day(line.checkin).into()),
            column(lang::get!("Check-out"), |line| day(line.checkout).into()),
            column(lang::get!("Nights"), |line| f64::from(line.nights).into()),
            column(lang::get!("Guest"), |line| line.guest.clone().into()),
            column(lang::get!("Status"), |line| line.status.clone().into()),
            column(lang::get!("Payment"), |line| line.payment_method.clone().into()),
            column(lang::get!("Currency"), |line| line.currency.clone().into()),
            column(lang::get!("Sale total"), |line| line.sale_total.into()),
            column(lang::get!("Your cost"), |line| line.cost.into()),
            column(lang::get!("Refund"), |line| line.refund.into()),
            column(lang::get!("Cancelled on"), |line| cancelled_on(line).into()),
        ];
        let filename = format!("bookings-{}", period.name());
        let mut table = table(lang::get!("Bookings"), columns, &lines);
        if let Some(of_client) = of_client {
            table.header.push(lang::get!("Channel"));
            for row in &mut table.rows {
                row.push("website".to_owned().into());
            }
            let of_client = of_client.into_iter();
            table
                .rows
                .extend(of_client.map(|line| client_row(&who.user.agency_name, line)));
        }
        table.export(format, filename).await
    }

    /// What the list of bookings shows for the same questions, on one page and with the hotels' confirmation numbers.
    pub async fn export_bookings(
        &self,
        who: &RetailPrincipal,
        list: &BookingList,
        format: &str,
        language: &str,
    ) -> Result<Export> {
        require(who, Permission::Export)?;
        check_day("from", &list.from)?;
        check_day("to", &list.to)?;
        let filter = list.filter(who).await?;
        let format = format_of(format)?;
        let lines = lines(&filter).await?;
        speak(who, language);
        let columns = [
            column(lang::get!("Reference"), |line| line.itinerary_id.clone().into()),
            column(lang::get!("Hotel confirmation no."), |line| {
                line.hotel_confirmation_number.clone().into()
            }),
            column(lang::get!("Hotel"), |line| line.hotel_name.clone().into()),
            column(lang::get!("Guest"), |line| line.guest.clone().into()),
            column(lang::get!("Check-in"), |line| day(line.checkin).into()),
            column(lang::get!("Check-out"), |line| day(line.checkout).into()),
            column(lang::get!("Nights"), |line| f64::from(line.nights).into()),
            column(lang::get!("Status"), |line| line.status.clone().into()),
            column(lang::get!("Agency"), |line| line.agency_name.clone().into()),
            column(lang::get!("Payment"), |line| line.payment_method.clone().into()),
            column(lang::get!("Currency"), |line| line.currency.clone().into()),
            column(lang::get!("Total"), |line| line.sale_total.into()),
            column(lang::get!("Booked on"), |line| made_on(line).into()),
        ];
        table(lang::get!("Bookings"), columns, &lines)
            .export(format, "my-bookings".to_owned())
            .await
    }

    /// The ledger of an agency, the oldest row first, as an accountant reads it.
    pub async fn export_ledger(
        &self,
        who: &RetailPrincipal,
        agency_id: i64,
        format: &str,
        language: &str,
    ) -> Result<Export> {
        if !(who.can(Permission::ViewFinance) && who.can(Permission::Export)) {
            return Err(lacks(Permission::Export));
        }
        reach(who, agency_id).await?;
        let format = format_of(format)?;
        let entries = retail_ledger::history(agency_id, MOST + 1).await?;
        is_complete(entries.len())?;
        speak(who, language);
        let header = vec![
            lang::get!("Date"),
            lang::get!("Entry"),
            lang::get!("Amount"),
            lang::get!("Currency"),
            lang::get!("Booking"),
            lang::get!("Note"),
            lang::get!("By"),
        ];
        let rows = entries.into_iter().map(|entry| {
            let booking = entry.booking_id.map(|id| id.to_string());
            vec![
                moment(entry.created_at).into(),
                entry.kind.into(),
                entry.amount.into(),
                entry.currency.into(),
                booking.unwrap_or_default().into(),
                entry.note.into(),
                entry.created_by.into(),
            ]
        });
        let table = Table {
            name: lang::get!("Ledger"),
            header,
            rows: rows.collect(),
        };
        table.export(format, format!("ledger-{agency_id}")).await
    }

    async fn reach_period(&self, who: &RetailPrincipal, period: &Period) -> Result<()> {
        if period.agency_id > 0 {
            reach(who, period.agency_id).await?;
        }
        Ok(())
    }
}

impl Period {
    pub(crate) fn check(&self) -> Result<()> {
        check_day("from", &self.from)?;
        check_day("to", &self.to)
    }

    fn filter(&self, above: i64) -> Filter<'_> {
        let (from, to) = (&*self.from, &*self.to);
        let filter = Filter {
            above,
            agency_id: Some(self.agency_id).filter(|id| *id > 0),
            status: &self.status,
            ..Filter::default()
        };
        if self.is_by_checkin {
            Filter { from, to, ..filter }
        } else {
            Filter {
                made_from: from,
                made_to: to,
                ..filter
            }
        }
    }

    /// Part of the name of its file.
    fn name(&self) -> String {
        match (&*self.from, &*self.to) {
            ("", "") => "all".to_owned(),
            (from, "") => from.to_owned(),
            ("", to) => to.to_owned(),
            (from, to) => format!("{from}_{to}"),
        }
    }
}

impl AgencyReport {
    fn of(agency_id: i64, name: String, depth: i32, sums: Vec<Turnover>) -> Self {
        let count = |part: fn(&Turnover) -> i64| sums.iter().map(part).sum();
        Self {
            agency_id,
            name,
            depth,
            bookings: count(|sum| sum.bookings),
            confirmed: count(|sum| sum.confirmed),
            on_request: count(|sum| sum.on_request),
            cancelled: count(|sum| sum.cancelled),
            by_card: count(|sum| sum.by_card),
            totals: sums.into_iter().map(CurrencyTotal::from).collect(),
        }
    }
}

impl From<Turnover> for CurrencyTotal {
    fn from(sum: Turnover) -> Self {
        Self {
            currency: sum.currency,
            sale: round2(sum.sale),
            cost: round2(sum.cost),
            refund: round2(sum.refund),
        }
    }
}

pub(crate) fn check_day(field: &str, day: &str) -> Result<()> {
    if day.is_empty() || calendar_day(day).is_some() {
        return Ok(());
    }
    Err(invalid(field, format!("{field} must be YYYY-MM-DD")))
}

fn format_of(format: &str) -> Result<Format> {
    match format {
        "" | "csv" => Ok(Format::Csv),
        "xlsx" => Ok(Format::Xlsx),
        _ => Err(invalid("format", "format must be csv or xlsx")),
    }
}

/// What is written from here on is in this language, or in the user's when it is empty.
fn speak(who: &RetailPrincipal, language: &str) {
    lang::set_locale(language_of(language, Some(who.language()), "en"));
}

async fn lines(filter: &Filter<'_>) -> Result<Vec<Line>> {
    let lines = retail_reports::lines(filter, MOST + 1).await?;
    is_complete(lines.len())?;
    Ok(lines)
}

fn is_complete(rows: usize) -> Result<()> {
    if rows as u64 <= MOST {
        return Ok(());
    }
    let message = format!("a file has at most {MOST} rows and this one would have more; choose a shorter period");
    Err(refused(ApiError::invalid(message)))
}

type Column = (String, fn(&Line) -> Cell);

fn column(name: String, cell: fn(&Line) -> Cell) -> Column {
    (name, cell)
}

fn table<const N: usize>(name: String, columns: [Column; N], lines: &[Line]) -> Table {
    let row = |line| columns.iter().map(|(_, cell)| cell(line)).collect();
    let rows = lines.iter().map(row).collect();
    Table {
        name,
        header: columns.into_iter().map(|(name, _)| name).collect(),
        rows,
    }
}

/// In the order of the columns of [`export_report`](RetailService::export_report). A client's booking has no sale here,
/// and a cancelled one has no cost.
fn client_row(agency: &str, line: ClientLine) -> Vec<Cell> {
    let blank = || Cell::from(String::new());
    let status = retail_status(&line.status).map_or_else(|| line.status.to_lowercase(), str::to_owned);
    let cost = match &*status {
        CONFIRMED | ON_REQUEST => line.still_booked.into(),
        _ => blank(),
    };
    vec![
        day_of(line.created_at).into(),
        line.itinerary_id.into(),
        agency.to_owned().into(),
        blank(),
        line.hotel_name.into(),
        line.room_name.into(),
        line.board_type.into(),
        day(line.checkin).into(),
        day(line.checkout).into(),
        f64::from(nights(line.checkin, line.checkout)).into(),
        line.guest.into(),
        status.into(),
        blank(),
        line.currency.into(),
        blank(),
        cost,
        blank(),
        blank(),
        "api".to_owned().into(),
    ]
}

fn made_on(line: &Line) -> String {
    day_of(line.created_at)
}

fn cancelled_on(line: &Line) -> String {
    line.cancelled_at.map(day_of).unwrap_or_default()
}

fn day_of(at: jiff::Timestamp) -> String {
    at.strftime("%d.%m.%Y").to_string()
}
