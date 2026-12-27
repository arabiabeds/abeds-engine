//! A supplier's confirmation of a price, in the words of the documents we store.

use abeds_db::booking_room::{BookingRoom, CancelPenalty, TaxLine};
use abeds_search::TaxLabels;
use abeds_supplier::{self as supplier, Board, Confirmation, Refundability, Supplier};

/// What holds for the whole selection, and the rooms as far as the supplier states them one by one.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Confirmed {
    pub nightly: f64,
    pub total: f64,
    pub refundable: bool,
    pub refundability: Option<Refundability>,
    pub cancellation_policy: String,
    /// Windows whose amounts are for all rooms together. Empty for a supplier whose windows only sum
    /// up those of the rooms.
    pub cancel_penalties: Vec<CancelPenalty>,
    /// The first moment cancelling costs something; empty when the supplier states none.
    pub cancel_deadline: String,
    pub confirmation: Confirmation,
    pub tax_lines: Vec<TaxLine>,
    pub remarks: Vec<String>,
    pub bed: String,
    /// One per requested room, or empty.
    pub rooms: Vec<BookingRoom>,
}

impl Confirmed {
    /// `confirmation` is the quote's own: a quote without one cannot be sold.
    pub fn new(
        quote: supplier::Quote,
        confirmation: Confirmation,
        supplier: &dyn Supplier,
        labels: &TaxLabels,
    ) -> Self {
        let taxes = |lines: Vec<supplier::TaxLine>| -> Vec<TaxLine> {
            let lines = lines.into_iter();
            lines.map(|line| tax_line(line, supplier.code(), labels)).collect()
        };
        Self {
            nightly: quote.nightly_amount,
            total: quote.total_amount,
            refundable: quote.refundable,
            refundability: quote.refundability,
            cancellation_policy: quote.cancellation_policy,
            cancel_penalties: if supplier.quote_windows_cover_rooms() {
                penalties(quote.cancel_penalties)
            } else {
                Vec::new()
            },
            cancel_deadline: quote.cancel_deadline,
            confirmation,
            tax_lines: taxes(quote.tax_lines),
            remarks: quote.remarks,
            bed: quote.bed.map(|bed| bed.description).unwrap_or_default(),
            rooms: quote
                .rooms
                .into_iter()
                .map(|room| BookingRoom {
                    room_index: room.room_index as i64,
                    room_id: room.room_id,
                    room_name: room.room_name,
                    rate_plan_id: room.rate_id,
                    board_type: room.board.map_or("", Board::as_str).to_owned(),
                    adults: room.adults.into(),
                    children_ages: room.children_ages.into_iter().map(i64::from).collect(),
                    nightly_amount: room.nightly_amount,
                    total_amount: room.total_amount,
                    refundable: room.refundable,
                    refundability: room.refundability.map_or("", Refundability::as_str).to_owned(),
                    cancellation_policy: room.cancellation_policy,
                    cancel_deadline: room.cancel_deadline,
                    cancel_penalties: penalties(room.cancel_penalties),
                    tax_lines: taxes(room.tax_lines),
                    remarks: room.remarks,
                    ..Default::default()
                })
                .collect(),
        }
    }
}

fn penalties(windows: Vec<supplier::CancelPenalty>) -> Vec<CancelPenalty> {
    let windows = windows.into_iter();
    windows
        .map(|window| CancelPenalty {
            start: window.start,
            end: window.end,
            amount: window.amount,
            percent: window.percent,
            nights: window.nights,
            currency: window.currency,
        })
        .collect()
}

fn tax_line(line: supplier::TaxLine, supplier_code: &str, labels: &TaxLabels) -> TaxLine {
    let (tax_type, category) = labels.find(supplier_code, &line.name);
    TaxLine {
        r#type: tax_type.to_owned(),
        category: category.to_owned(),
        kind: line.kind,
        name: line.name,
        description: line.description,
        amount: line.amount,
        currency: line.currency,
        included: line.included,
        local_amount: line.local_amount,
        local_currency: line.local_currency,
    }
}
