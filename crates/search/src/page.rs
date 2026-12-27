//! One page of a search, priced from the supplier answers when it is asked for.

use std::cmp::Ordering;

use crate::answer::Hotel;
use crate::facets::FacetCounter;
use crate::filter::filtered;
use crate::hotel::hotel;
use crate::money::compare;
use crate::request::Sort;
use crate::text::lower_case;
use crate::{Answers, Audience, Facets, Search};

/// The hotels of one page and what is known about all the others.
pub struct Page<'a> {
    /// Over every hotel the search found, before the filters, so that a chosen filter does not hide
    /// the other choices.
    pub facets: Facets,
    /// How many hotels the filters leave.
    pub total: usize,
    /// Whether some offer is in a currency without an exchange rate, also when the filters drop its
    /// hotel. The answer is then a partial one: the offer was not compared with the others.
    pub has_unknown_currency: bool,
    /// Empty for a page past the end.
    pub hotels: Vec<Hotel<'a>>,
}

/// Prices every hotel but keeps only what ranks it, then builds the page's hotels again. Holding
/// every priced hotel instead would cost many times the offers themselves.
///
/// A hotel without offers, or one that cannot take the whole party, is not a result: neither the
/// total nor the facets count it.
///
/// `answers` must have been collected with the catalogue's candidates, because they know a hotel by
/// its place among them.
pub fn page<'a>(answers: &'a Answers, search: &Search<'a>) -> Page<'a> {
    let request = search.request;
    let candidates = &search.catalogue.candidates.hotels;
    let build = |index| build(index, answers, search);
    let mut facets = FacetCounter::default();
    let mut has_unknown_currency = false;
    let mut ranking: Vec<(Rank, usize)> = Vec::new();
    for index in 0..candidates.len() {
        let Some(hotel) = build(index) else { continue };
        facets.add(&hotel);
        has_unknown_currency |= hotel.has_unknown_currency;
        if let Some(hotel) = filtered(hotel, search) {
            ranking.push((Rank::of(&hotel, request.sort), index));
        }
    }
    // The hotel id last, so that the same offers always give the same page.
    let id = |index: usize| &candidates[index].hotel_id;
    ranking.sort_unstable_by(|(a, a_index), (b, b_index)| a.compare(b).then_with(|| id(*a_index).cmp(id(*b_index))));

    let mut facets = facets.finish();
    if search.audience == Audience::Operator {
        facets.suppliers = answers.hotels_per_supplier();
    }
    let shown = ranking.iter().skip(request.offset).take(request.limit);
    let hotels = shown.filter_map(|(_, index)| {
        let mut hotel = filtered(build(*index)?, search)?;
        hotel.show_to(search.audience);
        Some(hotel)
    });
    Page {
        hotels: hotels.collect(),
        facets,
        total: ranking.len(),
        has_unknown_currency,
    }
}

/// One hotel as [`page`] would show it, whether or not it has a place on the page. `None` when it is no
/// result.
pub(crate) fn one<'a>(hotel_id: &str, answers: &'a Answers, search: &Search<'a>) -> Option<Hotel<'a>> {
    let candidates = &search.catalogue.candidates.hotels;
    let index = candidates.iter().position(|hotel| &*hotel.hotel_id == hotel_id)?;
    let mut hotel = filtered(build(index, answers, search)?, search)?;
    hotel.show_to(search.audience);
    Some(hotel)
}

fn build<'a>(index: usize, answers: &'a Answers, search: &Search<'a>) -> Option<Hotel<'a>> {
    let mut offers = answers.offers(index, &search.request.filters.suppliers);
    if offers.is_empty() {
        return None;
    }
    for offer in &mut offers {
        offer.room_name = search.catalogue.room_name(offer);
    }
    hotel(&search.catalogue.candidates.hotels[index], &offers, search)
}

/// What a hotel is ordered by. The lower one comes first.
enum Rank {
    Number(f64),
    Name(String),
    NameFromTheEnd(String),
}

impl Rank {
    /// An unknown star or distance comes last in both directions of its order.
    fn of(hotel: &Hotel, sort: Sort) -> Self {
        match sort {
            Sort::Recommended => Self::Number(-score(hotel)),
            Sort::PriceAsc => Self::Number(hotel.min_rate_per_night),
            Sort::PriceDesc => Self::Number(-hotel.min_rate_per_night),
            // We hold no guest ratings, so the order by rating is the one by star.
            Sort::StarDesc | Sort::RatingDesc => Self::Number(-hotel.star_rating),
            Sort::StarAsc if hotel.star_rating > 0.0 => Self::Number(hotel.star_rating),
            Sort::StarAsc => Self::Number(f64::INFINITY),
            Sort::DistanceAsc => Self::Number(hotel.distance_km.unwrap_or(f64::INFINITY)),
            Sort::NameAsc => Self::Name(lower_case(hotel.name)),
            Sort::NameDesc => Self::NameFromTheEnd(lower_case(hotel.name)),
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => compare(*a, *b),
            (Self::Name(a), Self::Name(b)) => a.cmp(b),
            (Self::NameFromTheEnd(a), Self::NameFromTheEnd(b)) => b.cmp(a),
            // One search has one order.
            _ => Ordering::Equal,
        }
    }
}

/// The star and value blend behind the recommended order. Cheaper hotels score higher, with a
/// diminishing effect; a hotel without a star is ranked on its price alone.
///
/// A price below 1 counts as 1, so that a price of 0 does not score infinitely high. The weights
/// are the Go service's: another value reorders the pages of every caller.
fn score(hotel: &Hotel) -> f64 {
    hotel.star_rating.max(0.0) * 20.0 + 260.0 / hotel.min_rate_per_night.max(1.0).sqrt()
}
