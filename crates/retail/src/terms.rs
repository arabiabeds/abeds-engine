//! What a cancellation costs the agency, and until when it is free.
//!
//! Free time ends earlier for an agency than for us, by the buffer an operator set. That leaves us time to cancel at
//! the supplier. So the agency is charged at any moment what we are charged one buffer later, and never less than what
//! we are charged right then:
//!
//! ```text
//! our share back   100 % ─────────────────────┐ 50 % ─────┐ 0 %
//! the agency's     100 % ─────────┐ 50 % ─────┐ 0 %
//!                                 └─ buffer ──┘
//! ```
//!
//! Everything here is a calculation over the steps of our own refund (see [`abeds_booking::schedule`]). The label of a
//! rate, its deadline, its schedule and the refund itself come from the same rule, or a page would promise what a
//! cancellation does not give.

use abeds_booking::Step;
use abeds_foundation::json::rfc3339_nano;
use abeds_search::offer::Refundability;
use abeds_search::round2;
use jiff::tz::Offset;
use jiff::{SignedDuration, Timestamp};
use serde::Serialize;

/// From when on a cancellation costs how much, in the agency's own prices.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CancelStep {
    /// Left out when it costs that already.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub from: String,
    /// Of what the agency pays.
    pub penalty: f64,
    pub refund: f64,
    /// Of what the agency asks its customer for.
    pub sale_penalty: f64,
    /// Nothing comes back.
    pub full: bool,
}

/// How a rate is shown to the agency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Label {
    pub refundability: Refundability,
    /// Until when the agency cancels for free. `None` when it cannot, or when nobody knows.
    pub deadline: Option<Timestamp>,
    pub is_deadline_known: bool,
}

impl Label {
    const NON_REFUNDABLE: Self = Self {
        refundability: Refundability::NonRefundable,
        deadline: None,
        is_deadline_known: true,
    };
}

/// The rule for one rate: its steps, which are never empty, and the buffer.
#[derive(Clone, Copy)]
pub(crate) struct AgencyTerms<'a> {
    pub steps: &'a [Step],
    pub buffer: SignedDuration,
}

impl AgencyTerms<'_> {
    /// `refundability` and `deadline` are the supplier's.
    pub fn label(self, refundability: Refundability, deadline: Option<Timestamp>, now: Timestamp) -> Label {
        if refundability == Refundability::NonRefundable {
            return Label::NON_REFUNDABLE;
        }
        let share = self.share_at(now);
        if share <= 0.0 {
            return Label::NON_REFUNDABLE;
        }
        if share < 1.0 {
            return Label {
                refundability: Refundability::PartiallyRefundable,
                deadline: None,
                is_deadline_known: true,
            };
        }
        let Some(deadline) = deadline else {
            return Label {
                refundability,
                deadline: None,
                is_deadline_known: false,
            };
        };
        match earlier(deadline, self.buffer) {
            // A supplier can state a deadline that lies behind the start of its first window.
            own if own > now => Label {
                refundability,
                deadline: Some(self.first_charge(now).map_or(own, |charged| charged.min(own))),
                is_deadline_known: true,
            },
            _ => Label::NON_REFUNDABLE,
        }
    }

    /// The stretches in which a cancellation costs something. Empty when it never does. `net` and `sale` are the
    /// totals of the rate.
    pub fn schedule(self, refundability: Refundability, net: f64, sale: f64, now: Timestamp) -> Vec<CancelStep> {
        let mut schedule: Vec<CancelStep> = Vec::new();
        for at in self.moments(now) {
            let share = match refundability {
                Refundability::NonRefundable => 0.0,
                _ => self.share_at(at),
            };
            let refund = round2(net * share);
            let penalty = round2(net - refund);
            let sale_penalty = round2(sale - round2(sale * share));
            let costs = schedule
                .last()
                .map_or((0.0, 0.0), |last| (last.penalty, last.sale_penalty));
            if costs == (penalty, sale_penalty) {
                continue;
            }
            schedule.push(CancelStep {
                from: if at > now {
                    rfc3339_nano(at, Offset::UTC)
                } else {
                    String::new()
                },
                penalty,
                refund,
                sale_penalty,
                full: (penalty - net).abs() < 0.005,
            });
        }
        schedule
    }

    /// Every moment from `now` on at which the agency's share can change.
    fn moments(self, now: Timestamp) -> Vec<Timestamp> {
        let starts = self.steps.iter().map(|step| step.from);
        let charged = starts.clone().map(|start| earlier(start, self.buffer));
        let mut moments: Vec<Timestamp> = starts.chain(charged).filter(|at| *at > now).collect();
        moments.push(now);
        moments.sort_unstable();
        moments.dedup();
        moments
    }

    fn first_charge(self, now: Timestamp) -> Option<Timestamp> {
        let moments = self.moments(now).into_iter();
        moments.filter(|at| *at > now).find(|at| self.share_at(*at) < 1.0)
    }

    /// What the agency gets back at a moment, as a share of what it paid.
    fn share_at(self, at: Timestamp) -> f64 {
        let later = at.saturating_add(self.buffer).unwrap_or(Timestamp::MAX);
        self.own_share_at(at).min(self.own_share_at(later))
    }

    /// What we get back. The first step counts for the time before it too.
    fn own_share_at(self, at: Timestamp) -> f64 {
        let begun = self.steps.iter().rfind(|step| step.from <= at);
        begun.or(self.steps.first()).map_or(0.0, |step| step.share)
    }
}

/// The buffer a booking was sold with. Before it was stored, all that is left of it is the time between the two
/// deadlines; a buffer of zero cannot be told from that.
pub(crate) fn buffer_of(
    stored: SignedDuration,
    agency_deadline: Option<Timestamp>,
    supplier_deadline: Option<Timestamp>,
) -> SignedDuration {
    if !stored.is_zero() {
        return stored;
    }
    let gap = agency_deadline.zip(supplier_deadline);
    let gap = gap.map(|(own, supplier)| supplier.duration_since(own));
    gap.unwrap_or_default().max(SignedDuration::ZERO)
}

pub(crate) fn earlier(at: Timestamp, by: SignedDuration) -> Timestamp {
    at.saturating_sub(by).unwrap_or(Timestamp::MIN)
}
