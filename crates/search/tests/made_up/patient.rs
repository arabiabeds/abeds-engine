//! A supplier for the tests of what happens at the same moment: it answers once the test lets it.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use abeds_supplier::{
    Booking, BookingRequest, CancelQuote, CancelResult, Confirmation, CreateFailure, Offer, Price, Quote, Reference,
    RevalidationRequest, RoomDetailsChange, RoomDetailsChanger, SearchRequest, Snapshot, Status, Supplier,
};
use async_trait::async_trait;
use laravel::Result;
use tokio::sync::{Notify, Semaphore};

use super::MadeUp;

/// A supplier that confirms every price, and answers everything else once the test lets it. A cancellation
/// gives back what was paid.
pub struct Patient {
    pub offers: MadeUp,
    /// What it says a create needs.
    pub state: &'static [u8],
    /// What it asks when a quote is booked.
    pub price_at_booking: f64,
    /// What its confirmation of the booking says, when it says anything about the price.
    pub price_booked: Option<Price>,
    pub hotel_confirmation_number: Option<String>,
    pub was_asked: Notify,
    pub may_answer: Semaphore,
    pub creates: AtomicUsize,
    pub retrieves: AtomicUsize,
    pub cancels: AtomicUsize,
    /// It cancels nothing any more.
    pub keeps_all: AtomicBool,
    pub details: Mutex<Vec<RoomDetailsChange>>,
}

#[async_trait]
impl Supplier for Patient {
    fn code(&self) -> &str {
        self.offers.code()
    }

    fn max_codes_per_request(&self) -> usize {
        self.offers.max_codes_per_request()
    }

    async fn search(&self, request: &SearchRequest<'_>) -> abeds_supplier::Result<Vec<Offer>> {
        self.offers.search(request).await
    }

    async fn revalidate(&self, state: &[u8], request: &RevalidationRequest) -> abeds_supplier::Result<Quote> {
        let is_booking = !state.contains(&b'|');
        // The state of an offer has its price in cents.
        let price = str::from_utf8(state).unwrap().split('|').nth(2);
        let total_amount = price.map_or(self.price_at_booking, |cents| cents.parse::<f64>().unwrap() / 100.0);
        Ok(Quote {
            nightly_amount: total_amount,
            total_amount,
            currency: request.currency.clone(),
            refundable: true,
            refundability: None,
            cancellation_policy: String::new(),
            cancel_penalties: Vec::new(),
            cancel_deadline: String::new(),
            confirmation: Some(Confirmation::Instant),
            expires_at: None,
            remarks: Vec::new(),
            bed: None,
            nonrefundable_ranges: Vec::new(),
            tax_lines: Vec::new(),
            rooms: Vec::new(),
            state: if is_booking { self.state } else { b"quoted" }.to_vec(),
        })
    }

    async fn create(&self, _: &[u8], request: &BookingRequest) -> Result<Booking, Box<CreateFailure>> {
        self.creates.fetch_add(1, Ordering::Relaxed);
        self.answer().await;
        Ok(Booking {
            reference: Reference {
                id: Some("S-1".to_owned()),
                lookup_key: Some(request.idempotency_key.clone()),
                // Without one the booking could not be cancelled.
                state: b"booked".to_vec(),
            },
            status: Status::Confirmed,
            supplier_status: String::new(),
            payment_status: None,
            hotel_confirmation_number: self.hotel_confirmation_number.clone(),
            price: self.price_booked.clone(),
            bed: None,
            raw: Vec::new(),
        })
    }

    async fn retrieve(&self, reference: &Reference) -> abeds_supplier::Result<Option<Snapshot>> {
        self.retrieves.fetch_add(1, Ordering::Relaxed);
        self.answer().await;
        Ok(Some(Snapshot {
            reference: reference.clone(),
            status: Status::Confirmed,
            supplier_status: String::new(),
            payment_status: None,
            partially_cancelled: false,
            rooms: Vec::new(),
            hotel_confirmation_number: self.hotel_confirmation_number.clone(),
            property_id: None,
            checkin: String::new(),
            checkout: String::new(),
            lead_guest: String::new(),
            total_amount: 0.0,
            currency: String::new(),
            cancel_penalties: Vec::new(),
            bed: None,
            nonrefundable_ranges: Vec::new(),
            raw: Vec::new(),
        }))
    }

    async fn cancellation_quote(&self, _: &Reference) -> abeds_supplier::Result<CancelQuote> {
        Ok(CancelQuote {
            penalty_amount: 0.0,
            refund_amount: None,
            currency: "USD".to_owned(),
            deadline: None,
        })
    }

    async fn cancel(&self, _: &Reference, _: &str) -> abeds_supplier::Result<CancelResult> {
        self.cancels.fetch_add(1, Ordering::Relaxed);
        self.answer().await;
        if self.keeps_all.load(Ordering::Relaxed) {
            return Err(abeds_supplier::Error::rejected("too late to cancel"));
        }
        Ok(CancelResult {
            cancelled: true,
            refund_amount: None,
            penalty_amount: Some(0.0),
            currency: "USD".to_owned(),
        })
    }

    fn room_details(&self) -> Option<&dyn RoomDetailsChanger> {
        Some(self)
    }
}

#[async_trait]
impl RoomDetailsChanger for Patient {
    async fn change_room_details(&self, _: &Reference, change: &RoomDetailsChange) -> abeds_supplier::Result<()> {
        self.details.lock().unwrap().push(change.clone());
        self.answer().await;
        Ok(())
    }
}

impl Default for Patient {
    fn default() -> Self {
        Self {
            offers: MadeUp {
                code: "expedia",
                account: 0,
                is_by_room: false,
                delay: Duration::ZERO,
                rooms: Arc::default(),
            },
            state: b"quoted",
            price_at_booking: 0.0,
            price_booked: None,
            hotel_confirmation_number: None,
            was_asked: Notify::new(),
            may_answer: Semaphore::new(0),
            creates: AtomicUsize::new(0),
            retrieves: AtomicUsize::new(0),
            cancels: AtomicUsize::new(0),
            keeps_all: AtomicBool::new(false),
            details: Mutex::default(),
        }
    }
}

impl Patient {
    async fn answer(&self) {
        self.was_asked.notify_one();
        self.may_answer.acquire().await.unwrap().forget();
    }
}
