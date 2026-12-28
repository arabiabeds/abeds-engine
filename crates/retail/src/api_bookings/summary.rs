//! What the bookings of an API client come to: on a page of their own, and in the reports of the agency.
//!
//! Only what is still booked is summed. There is no sale and no profit in it, because the client does not tell us what
//! it asks its own customers for.

use std::collections::BTreeMap;

use abeds_auth::retail::RetailPrincipal;
use abeds_db::Result;
use abeds_db::bookings::{self, Filter, Order};
use abeds_db::retail_reports::{self, ClientLine, ClientTurnover};
use abeds_search::round2;
use jiff::tz::TimeZone;
use serde::Serialize;

use super::{ApiAccess, ApiBooking, platform_status};
use crate::reports::Period;
use crate::{RetailService, no_such};

/// How many of the next stays a summary shows.
const NEXT_STAYS: usize = 5;

#[derive(Debug, Default, Serialize)]
pub struct ApiCounts {
    pub bookings: i64,
    pub confirmed: i64,
    pub on_request: i64,
    pub cancelled: i64,
    /// By the code of the currency.
    pub totals: Vec<ApiTotal>,
}

#[derive(Debug, Serialize)]
pub struct ApiTotal {
    pub currency: String,
    pub active_total: f64,
}

#[derive(Debug, Serialize)]
pub struct ApiSummary {
    pub has_live_key: bool,
    pub from: String,
    pub to: String,
    pub by_checkin: bool,
    #[serde(flatten)]
    pub counts: ApiCounts,
    /// The next stays, whatever the period is.
    pub upcoming: Vec<ApiBooking>,
}

impl RetailService {
    /// The period has neither an agency nor a status here.
    pub async fn api_summary(&self, who: &RetailPrincipal, period: Period) -> Result<ApiSummary> {
        let access = self.client_of(who).await?.ok_or_else(|| no_such("endpoint"))?;
        period.check()?;
        let mut summary = ApiSummary {
            has_live_key: access.has_live_key,
            counts: ApiCounts::default(),
            upcoming: Vec::new(),
            by_checkin: period.is_by_checkin,
            from: period.from.clone(),
            to: period.to.clone(),
        };
        if !access.key.is_empty() {
            let turnover = retail_reports::client_turnover(&access.filter(&period, "")).await?;
            summary.counts = turnover.into();
            summary.upcoming = self.next_stays(who, &access).await?;
        }
        Ok(summary)
    }

    async fn next_stays(&self, who: &RetailPrincipal, access: &ApiAccess) -> Result<Vec<ApiBooking>> {
        let today = (self.clock)().to_zoned_datetime(TimeZone::UTC).date().to_string();
        let mut next = Vec::new();
        for status in ["CONFIRMED", "PENDING"] {
            let filter = Filter {
                client_id: Some(&access.key),
                status,
                checkin_from: &today,
                ..Filter::default()
            };
            next.extend(bookings::page(&filter, Order::Arrival, 0, NEXT_STAYS as u64).await?);
        }
        next.sort_by(|a, b| (a.checkin, &a.itinerary_id).cmp(&(b.checkin, &b.itinerary_id)));
        next.truncate(NEXT_STAYS);
        Ok(next.into_iter().map(|booking| self.api_page(who, booking)).collect())
    }

    /// The client whose bookings belong in a report: `None` for an agency without one, and for a report about an agency
    /// below. The agency's own figures do not wait for it, so an error is `None` too.
    pub(crate) async fn reported_client(&self, who: &RetailPrincipal, period: &Period) -> Option<ApiAccess> {
        if ![0, who.user.agency_id].contains(&period.agency_id) {
            return None;
        }
        self.client_of(who).await.unwrap_or_else(|error| {
            tracing::error!(%error, "a report is made without the bookings of the agency's client");
            None
        })
    }
}

impl ApiAccess {
    /// `None` when they cannot be read.
    pub(crate) async fn counts(&self, period: &Period) -> Option<ApiCounts> {
        let Some(status) = self.reported_status(period) else {
            return Some(ApiCounts::default());
        };
        let turnover = retail_reports::client_turnover(&self.filter(period, status)).await;
        let turnover = turnover.inspect_err(|error| {
            tracing::error!(%error, "a report is made without the bookings of the agency's client");
        });
        Some(turnover.ok()?.into())
    }

    pub(crate) async fn lines(&self, period: &Period, most: u64) -> Result<Vec<ClientLine>> {
        match self.reported_status(period) {
            Some(status) => retail_reports::client_lines(&self.filter(period, status), most).await,
            None => Ok(Vec::new()),
        }
    }

    /// `None` when no booking of the client can be in the report. An agency's booking can have states these have not.
    fn reported_status(&self, period: &Period) -> Option<&'static str> {
        match &*period.status {
            _ if self.key.is_empty() => None,
            "" => Some(""),
            status => platform_status(status),
        }
    }

    fn filter<'a>(&'a self, period: &'a Period, status: &'a str) -> Filter<'a> {
        let (from, to) = (&*period.from, &*period.to);
        let filter = Filter {
            client_id: Some(&self.key),
            status,
            ..Filter::default()
        };
        if period.is_by_checkin {
            Filter {
                checkin_from: from,
                checkin_to: to,
                ..filter
            }
        } else {
            Filter {
                made_from: from,
                made_to: to,
                ..filter
            }
        }
    }
}

impl From<Vec<ClientTurnover>> for ApiCounts {
    fn from(turnover: Vec<ClientTurnover>) -> Self {
        let mut counts = Self::default();
        let mut totals = BTreeMap::<String, f64>::new();
        for part in turnover {
            counts.bookings += part.bookings;
            let count = match &*part.status {
                "CONFIRMED" => &mut counts.confirmed,
                "PENDING" => &mut counts.on_request,
                "CANCELLED" => {
                    counts.cancelled += part.bookings;
                    continue;
                }
                _ => continue,
            };
            *count += part.bookings;
            *totals.entry(part.currency).or_default() += part.still_booked;
        }
        let totals = totals.into_iter().map(|(currency, total)| ApiTotal {
            currency,
            active_total: round2(total),
        });
        counts.totals = totals.collect();
        counts
    }
}
