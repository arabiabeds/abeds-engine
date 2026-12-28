//! Gives back to the cards what a cancellation refunds.

use abeds_db::retail_bookings::RetailBooking;
use abeds_db::retail_payments::{self, Payment};
use abeds_db::{Error, Result};
use abeds_payments::to_minor;
use abeds_search::round2;

use super::{TOLERANCE, noted};
use crate::RetailService;

/// What the cards of a booking got back, in its currency.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CardRefund {
    /// By earlier cancellations.
    pub before: f64,
    pub now: f64,
}

impl RetailService {
    /// Refunds so much to the cards of a booking, each in proportion to what it can still give back.
    ///
    /// It cannot fail, because the booking is cancelled already. What does not reach a card is an error in the log, and
    /// the caller books only what did.
    pub(crate) async fn refund_cards(&self, booking: &RetailBooking, wanted: f64) -> CardRefund {
        let id = booking.id;
        let refund = match self.refund_payment(booking, wanted).await {
            Ok(refund) => refund,
            Err(error) => {
                tracing::error!(%error, id, "the cards of a cancelled booking cannot be refunded");
                CardRefund::default()
            }
        };
        if refund.now < wanted - TOLERANCE {
            let refunded = refund.now;
            tracing::error!(
                id,
                wanted,
                refunded,
                "cards got back too little; refund the rest at the provider"
            );
        }
        refund
    }

    async fn refund_payment(&self, booking: &RetailBooking, wanted: f64) -> Result<CardRefund> {
        let (Some(cards), Some(payment)) = (&self.cards, payment_of(booking).await?) else {
            return Err(Error::msg("there is no card provider, or no payment"));
        };
        // Money that is only on its way cannot be given back.
        let parts = self.settle_captures(payment).await?.parts;
        let left: Vec<f64> = parts
            .iter()
            .map(|part| (part.captured_amount - part.refunded_amount).max(0.0))
            .collect();
        let mut refund = CardRefund {
            before: parts.iter().fold(0.0, |sum, part| sum + part.refunded_amount),
            now: 0.0,
        };
        for (part, cents) in parts.iter().zip(spread(wanted, &left)) {
            if cents == 0 {
                continue;
            }
            let amount = cents as f64 / 100.0;
            let mut key = format!("refund-{}-{}", booking.id, part.seq);
            // A provider answers a key it knows with the refund it has made for it. So the next refund of the same card
            // needs another one, and the same after a crash.
            if part.refunded_amount > 0.0 {
                key = format!("{key}-{}", to_minor(part.refunded_amount, &part.currency));
            }
            let (gateway_ref, minor) = (&part.gateway_ref, to_minor(amount, &part.currency));
            if let Err(error) = cards.gateway.refund(gateway_ref, minor, &key).await {
                tracing::error!(%error, booking.id, gateway_ref, amount, "a card was not refunded; do it at the provider");
                continue;
            }
            noted(retail_payments::refunded(gateway_ref, round2(part.refunded_amount + amount)).await);
            refund.now += amount;
        }
        Ok(refund)
    }

    /// What the cards of a booking got back by now.
    pub(crate) async fn refunded_to_cards(&self, booking: &RetailBooking) -> Result<f64> {
        let payment = payment_of(booking).await?;
        let parts = payment.map(|payment| payment.parts).unwrap_or_default();
        Ok(round2(parts.iter().fold(0.0, |sum, part| sum + part.refunded_amount)))
    }
}

async fn payment_of(booking: &RetailBooking) -> Result<Option<Payment>> {
    match &booking.payment_session_id {
        Some(id) => retail_payments::find(id).await,
        None => Ok(None),
    }
}

/// Splits an amount over cards that have `left` to give back, in cents. The parts add up to the amount, or to all there
/// is when that is less.
///
/// The Go service splits in the same way, down to which card gets a cent that is over: a refund that one of them begins
/// and the other repeats must be the same refund, or the provider refuses its key.
fn spread(wanted: f64, left: &[f64]) -> Vec<i64> {
    let all = left.iter().fold(0.0, |sum, left| sum + left);
    if all <= 0.0 {
        return vec![0; left.len()];
    }
    let wanted = wanted.min(all);
    let left_cents: Vec<i64> = left.iter().map(|left| cents(*left)).collect();
    let last = left_cents.iter().rposition(|left| *left > 0).unwrap_or_default();
    let mut over = cents(wanted);
    let mut shares = Vec::with_capacity(left.len());
    for (at, (card, most)) in left.iter().zip(&left_cents).enumerate() {
        let share = if at == last { over } else { cents(wanted * card / all) };
        let share = share.clamp(0, *most);
        over -= share;
        shares.push(share);
    }
    // Rounding can leave the last card more than it has, or can have given out more than there was.
    for (share, most) in shares.iter_mut().zip(&left_cents) {
        let more = over.clamp(0, most - *share);
        *share += more;
        over -= more;
    }
    for share in shares.iter_mut().rev() {
        let less = (-over).clamp(0, *share);
        *share -= less;
        over += less;
    }
    shares
}

fn cents(amount: f64) -> i64 {
    (amount * 100.0).round() as i64
}

#[cfg(test)]
mod tests {
    use super::spread;

    #[test]
    fn every_card_gives_back_its_part() {
        assert_eq!(spread(50.0, &[60.0, 40.0]), [3000, 2000]);
        assert_eq!(spread(100.0, &[60.0, 40.0]), [6000, 4000]);
        assert_eq!(spread(0.0, &[60.0, 40.0]), [0, 0]);
        assert_eq!(spread(10.0, &[]), [0; 0]);
    }

    #[test]
    fn cards_with_nothing_left_give_nothing() {
        assert_eq!(spread(30.0, &[0.0, 40.0, 0.0]), [0, 3000, 0]);
        assert_eq!(spread(30.0, &[0.0, 0.0]), [0, 0]);
        assert_eq!(spread(80.0, &[20.0, 40.0]), [2000, 4000]);
    }

    /// The first two cards round down, and the last one has not enough for what is over.
    #[test]
    fn a_cent_that_is_over_goes_to_a_card_that_has_it() {
        let left = [33.34, 33.34, 0.02];
        let shares = spread(66.69, &left);
        assert_eq!(shares.iter().sum::<i64>(), 6669);
        assert!(
            shares
                .iter()
                .zip(left)
                .all(|(share, left)| *share as f64 <= left * 100.0 + 1e-6)
        );
    }

    #[test]
    fn a_small_amount_over_many_cards_is_not_exceeded() {
        assert_eq!(spread(0.02, &[1.0, 1.0, 1.0, 1.0]), [1, 1, 0, 0]);
        assert_eq!(spread(0.01, &[1.0, 1.0, 1.0, 1.0]).iter().sum::<i64>(), 1);
    }

    #[test]
    fn whatever_is_asked_the_parts_add_up() {
        let cards = [
            [0.01, 99.99, 13.37, 1.0],
            [250.55, 0.0, 0.07, 33.33],
            [1.0, 1.0, 1.0, 0.01],
        ];
        for left in cards {
            let all: i64 = left.iter().map(|left| super::cents(*left)).sum();
            for wanted in 0..=all + 5 {
                let shares = spread(wanted as f64 / 100.0, &left);
                assert_eq!(shares.iter().sum::<i64>(), wanted.min(all), "{wanted} of {left:?}");
                let fits = shares
                    .iter()
                    .zip(left)
                    .all(|(share, left)| (0..=super::cents(left)).contains(share));
                assert!(fits, "{shares:?} of {left:?}");
            }
        }
    }
}
