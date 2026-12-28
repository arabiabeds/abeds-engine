//! What an agency pays for a rate, and what it asks its customer for.
//!
//! ```text
//! supplier's total -> per night -> × every level of the chain -> rounded up = net     what the agency pays
//!                                                 net × the agent's markup -> rounded up = sale
//! ```
//!
//! An agency never sees cents. A price is rounded up per night and then multiplied, so that an agent can explain the
//! total to a customer.
//!
//! What a booking costs the levels above the agency is the same calculation, ended at that level. The first one is what
//! we sell the rate for ourselves.

use abeds_db::retail_agencies::Level;
use serde::Serialize;

/// 100 × 1.1 is 110.00000000000001 for a computer, and must not become 111.
const ROUNDING_SLACK: f64 = 1e-6;

/// What every level above and including the agency adds: at the root our own markup, below it what each parent earns on
/// its child.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Chain {
    /// From the root to the agency itself.
    links: Vec<Link>,
}

#[derive(Clone, Debug, PartialEq)]
struct Link {
    agency_id: i64,
    percent: f64,
    /// What this level and all above it add together.
    multiplier: f64,
}

/// What one level pays the one above it, and the root pays us.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LevelPrice {
    pub agency_id: i64,
    /// What the level above earns on it.
    pub percent: f64,
    pub net_total: f64,
}

impl Chain {
    /// `path` goes from the root to the agency itself. A root without a commission has the default markup; below it a
    /// missing one adds nothing.
    pub fn new(path: &[Level], default_markup_percent: f64) -> Self {
        let mut multiplier = 1.0;
        let links = path.iter().enumerate().map(|(depth, level)| {
            let default = if depth == 0 { default_markup_percent } else { 0.0 };
            let percent = level.commission_percent.unwrap_or(default);
            multiplier *= 1.0 + percent / 100.0;
            Link {
                agency_id: level.agency_id,
                percent,
                multiplier,
            }
        });
        Self { links: links.collect() }
    }

    /// What every level adds in percent, with the agency it is about, the root first.
    pub fn percents(&self) -> impl Iterator<Item = (i64, f64)> {
        self.links.iter().map(|link| (link.agency_id, link.percent))
    }

    /// `total` is the supplier's, already in the currency of the search.
    pub fn price(&self, total: f64, nights: u32, markup_percent: f64) -> Price {
        let multiplier = self.links.last().map_or(1.0, |link| link.multiplier);
        let net_nightly = net_nightly(total, nights, multiplier);
        let nights = f64::from(nights.max(1));
        let nightly = if markup_percent > 0.0 {
            // On the rounded price, so that 10 % on 100 reads 110.
            round_up(net_nightly * (1.0 + markup_percent / 100.0))
        } else {
            net_nightly
        };
        Price {
            net_nightly,
            net_total: net_nightly * nights,
            nightly,
            total: nightly * nights,
        }
    }

    /// The price of rates that are booked together. Each is rounded on its own, or the sum would not be that of the
    /// prices the agent has seen.
    pub fn price_together(&self, totals: &[f64], nights: u32, markup_percent: f64) -> Price {
        let mut sum = Price::default();
        for total in totals {
            let price = self.price(*total, nights, markup_percent);
            sum.net_nightly += price.net_nightly;
            sum.net_total += price.net_total;
            sum.nightly += price.nightly;
            sum.total += price.total;
        }
        sum
    }

    /// What every level pays for the same rates, the root first.
    pub fn levels(&self, totals: &[f64], nights: u32) -> Vec<LevelPrice> {
        let net_total = |link: &Link| {
            let nightly = |total: &f64| net_nightly(*total, nights, link.multiplier);
            totals
                .iter()
                .fold(0.0, |sum, total| sum + nightly(total) * f64::from(nights.max(1)))
        };
        let level = |link: &Link| LevelPrice {
            agency_id: link.agency_id,
            percent: link.percent,
            net_total: net_total(link),
        };
        self.links.iter().map(level).collect()
    }
}

fn net_nightly(total: f64, nights: u32, multiplier: f64) -> f64 {
    round_up(total / f64::from(nights.max(1)) * multiplier)
}

/// A rate as the agency sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Price {
    /// What the agency pays.
    pub net_nightly: f64,
    pub net_total: f64,
    /// What it asks its customer for: the same without a markup.
    pub nightly: f64,
    pub total: f64,
}

fn round_up(amount: f64) -> f64 {
    if amount <= 0.0 {
        return 0.0;
    }
    (amount - ROUNDING_SLACK).ceil()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chain<const N: usize>(percents: [Option<f64>; N], default: f64) -> Chain {
        let mut agency_id = 0;
        let level = |commission_percent| {
            agency_id += 1;
            Level {
                agency_id,
                name: String::new(),
                commission_percent,
            }
        };
        Chain::new(&percents.map(level), default)
    }

    #[test]
    fn every_level_adds_to_the_price_and_only_the_root_has_a_default() {
        let price = |chain: Chain| chain.price(300.0, 3, 0.0).net_nightly;
        assert_eq!(price(chain([None], 10.0)), 110.0);
        assert_eq!(price(chain([Some(0.0)], 10.0)), 100.0);
        assert_eq!(price(chain([Some(10.0), Some(5.0), None], 50.0)), 116.0);
    }

    #[test]
    fn a_price_is_rounded_up_per_night_and_the_markup_comes_on_top_of_that() {
        let price = chain([None], 0.0).price(200.02, 2, 10.0);
        let wanted = Price {
            net_nightly: 101.0,
            net_total: 202.0,
            nightly: 112.0,
            total: 224.0,
        };
        assert_eq!(price, wanted);
        assert_eq!(chain([None], 0.0).price(-5.0, 0, 0.0).total, 0.0);
    }

    #[test]
    fn rates_booked_together_cost_what_they_cost_one_by_one() {
        let chain = chain([Some(10.0), Some(5.0)], 0.0);
        let price = chain.price_together(&[200.0, 100.5], 2, 10.0);
        // 100 × 1.155 and 50.25 × 1.155, each rounded up.
        assert_eq!((price.net_nightly, price.net_total), (116.0 + 59.0, 350.0));
        assert_eq!((price.nightly, price.total), (128.0 + 65.0, 386.0));
        let level = |agency_id, percent, net_total| LevelPrice {
            agency_id,
            percent,
            net_total,
        };
        let levels = chain.levels(&[200.0, 100.5], 2);
        // 110 and 55.275 for the root.
        assert_eq!(levels, [level(1, 10.0, 332.0), level(2, 5.0, 350.0)]);
    }
}
