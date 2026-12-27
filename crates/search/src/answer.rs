//! A search answer: a hotel, its rooms and their rate plans.
//!
//! The types borrow from the pool, the catalogue and the request, so building a hotel copies almost
//! no text. A field the contract calls optional is left out when it is empty; every other list is
//! written as `[]` and every other text as `""`.
//!
//! A hotel is built with everything we know about its suppliers. [`Hotel::show_to`] takes away what
//! its reader may not see, in one place and as the last step.

use std::borrow::Cow;

use serde::Serialize;

use crate::Audience;
use crate::catalogue::Image;
use crate::offer::{BedOption, Board, CancelPenalty, Confirmation, Refundability, TaxLine};
use crate::offer::{board_or_empty, is_zero};

/// One hotel of a search answer. Its content is that of the supplier property behind its price.
#[derive(Debug, Default, Serialize)]
pub struct Hotel<'a> {
    /// Our canonical hotel id, not a supplier's.
    pub property_id: &'a str,
    /// The supplier property the content is read from; empty when we hold no content.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub content_property_id: &'a str,
    pub name: &'a str,
    pub city: &'a str,
    pub country_code: &'a str,
    pub address: &'a str,
    /// 0 means the star is unknown.
    pub star_rating: f64,
    pub category_name: &'a str,
    /// The hero of `images`, or the first of them.
    pub image_url: &'a str,
    pub images: &'a [Image],
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    /// From the point of a search around one; absent in every other search and for a hotel whose
    /// position is unknown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distance_km: Option<f64>,
    /// Empty in the best-price view even for an operator, whose rooms and rates still name theirs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suppliers: Vec<&'a str>,
    /// The cheapest way to book the whole party, per night. With several rooms this can be a sum,
    /// not the cheapest single rate.
    pub min_rate_per_night: f64,
    /// The total of the same selection as `min_rate_per_night`.
    pub total_amount: f64,
    pub currency: &'a str,
    /// Whether any rate is refundable, not necessarily the one behind the price.
    pub refundable: bool,
    pub amenities: Vec<Amenity<'a>>,
    pub themes: Vec<&'static str>,
    pub property_tags: Vec<&'static str>,
    pub room_tags: Vec<&'a str>,
    pub rooms: Vec<Room<'a>>,
    /// Whether an offer of this hotel is in a currency without an exchange rate. Such an offer lost
    /// to every other one without being compared, so the prices are not the whole truth.
    #[serde(skip)]
    pub(crate) has_unknown_currency: bool,
}

impl Hotel<'_> {
    /// Takes away what the reader may not know about the suppliers.
    pub(crate) fn show_to(&mut self, audience: Audience) {
        if audience == Audience::Operator {
            return;
        }
        let is_partner = audience == Audience::Partner;
        self.suppliers.clear();
        if is_partner {
            self.content_property_id = "";
        }
        for room in &mut self.rooms {
            room.supplier_code = "";
            room.suppliers.clear();
            for rate in &mut room.rates {
                rate.supplier_code = "";
                if is_partner {
                    rate.property_id = "";
                    // Only a rate of test mode has no handle, and its id is our own.
                    if !rate.offer_id.is_empty() {
                        rate.rate_id = rate.offer_id;
                    }
                }
            }
        }
    }
}

/// One supplier room with every offer for it, cheapest first; in the best-price view one canonical
/// room, described as the supplier of its one rate sells it.
#[derive(Debug, Serialize)]
pub struct Room<'a> {
    /// The supplier's own room id, which is the one a client can book.
    pub room_id: &'a str,
    pub name: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub supplier_code: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub suppliers: Vec<&'a str>,
    pub bed_summary: &'a str,
    /// 2 when it is unknown.
    pub max_occupancy: u32,
    pub room_category: &'a str,
    /// Always empty in a search; the content answer has a room's photos.
    pub images: &'a [Image],
    pub amenities: Vec<Amenity<'a>>,
    pub tags: Vec<&'a str>,
    pub rates: Vec<RatePlan<'a>>,
}

/// One offer as the caller sees it: in the requested currency, or in the supplier's own when that
/// one has no exchange rate.
#[derive(Debug, Serialize)]
pub struct RatePlan<'a> {
    /// The supplier's rate code, or our own handle in a partner's answer. The code is not unique: one
    /// rate priced for two requested rooms is two plans.
    pub rate_id: &'a str,
    /// Our own handle of the offer, which is what a quote needs.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub offer_id: &'a str,
    pub name: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub supplier_code: &'a str,
    /// The supplier's own boolean. Suppliers disagree on it for a partially refundable rate, so
    /// `refundability` is the value to read.
    pub refundable: bool,
    pub cancellation_policy: Cow<'static, str>,
    /// When cancelling starts to cost money, in RFC 3339; empty when no window with a readable
    /// start charges.
    pub cancel_deadline: Cow<'a, str>,
    pub nightly_rate: f64,
    pub total_rate: f64,
    pub currency: &'a str,
    /// The supplier's own quote before conversion. Always set: equal to `currency` and `total_rate`
    /// when nothing was converted.
    pub supplier_currency: &'a str,
    pub supplier_total_rate: f64,
    /// Every itemised tax and fee, inside the total or paid at the property.
    pub taxes_and_fees: f64,
    /// The total plus `due_at_property`. 0 means that the supplier itemised no taxes, not that the
    /// stay is free: `total_rate` is then the whole price.
    pub total_with_taxes: f64,
    pub includes_breakfast: bool,
    /// Only a rate of test mode states it.
    pub includes_wifi: bool,
    /// Empty when the supplier's meal plan could not be classified; `board_name` then still has the
    /// supplier's wording.
    #[serde(serialize_with = "board_or_empty")]
    pub board_type: Option<Board>,
    #[serde(skip_serializing_if = "str::is_empty")]
    pub board_name: &'a str,
    pub refundability: Refundability,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cancel_penalties: Vec<CancelPenalty<'a>>,
    /// `pay_now` or `pay_at_property`; only a rate of test mode states it.
    pub payment_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub confirmation: Option<Confirmation>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tax_lines: Vec<TaxLine<'a>>,
    /// The part of the taxes and fees that `total_rate` does not include.
    #[serde(skip_serializing_if = "is_zero")]
    pub due_at_property: f64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub remarks: Vec<&'a str>,
    /// The first of `bed_options`, which is the rate's default bed.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub bed_type: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bed_options: Vec<BedOption<'a>>,
    /// The requested rooms this rate prices, its amounts being for them together. Empty when it
    /// prices the whole party.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub room_indexes: Vec<u8>,
    /// The supplier property the rate belongs to, not the canonical hotel id.
    #[serde(skip_serializing_if = "str::is_empty")]
    pub property_id: &'a str,
    /// The supplier the rate belongs to, kept when `supplier_code` is hidden. Rates of one
    /// supplier property can be combined into one selection for the party.
    #[serde(skip)]
    pub member_supplier: &'a str,
}

/// One entry of the shared amenity vocabulary, or a room's own amenity under the fallback icon.
///
/// The field order is the order of an answer: by code, then by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Amenity<'a> {
    pub code: &'static str,
    pub name: &'a str,
    pub icon: &'static str,
}
