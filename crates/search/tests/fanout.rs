//! Which calls a search makes, in which order, and for how long. The cases are the Go service's own.
//!
//! The clock stands still while anything can run and jumps when everything waits, so a test of
//! several seconds takes none and its times are exact.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use abeds_search::catalogue::{Candidate, Candidates};
use abeds_search::fanout::{Asking, Budget, Fanout, Gathered, Question};
use abeds_search::plan::{Job, Member, Plan, plan};
use abeds_search::{TaxLabel, TaxLabels, TaxText};
use abeds_supplier::{
    BedOption, Booking, BookingRequest, CancelQuote, CancelResult, CreateFailure, Error, ErrorKind, Offer, Quote,
    Reference, Result, RevalidationRequest, RoomOccupancy, SearchRequest, Snapshot, Supplier, TaxLine,
};
use async_trait::async_trait;
use jiff::civil::date;
use tokio::time::{Instant, sleep};

const fn ms(milliseconds: u64) -> Duration {
    Duration::from_millis(milliseconds)
}

const S1: Duration = Duration::from_secs(1);
const S2: Duration = Duration::from_secs(2);
const S3: Duration = Duration::from_secs(3);
const S4: Duration = Duration::from_secs(4);

/// The calls all suppliers of a test got, as `code@time limit`, in the order in which they came.
type Log = Arc<Mutex<Vec<String>>>;

/// How long a supplier takes for a call with this time limit, and what it says then.
type Script = Box<dyn Fn(Option<Duration>) -> (Duration, Result<Vec<Offer>>) + Send + Sync>;

struct Scripted {
    code: &'static str,
    max_codes: usize,
    one_country: bool,
    takes_limit: bool,
    log: Log,
    script: Script,
}

impl Scripted {
    fn new(code: &'static str, log: &Log) -> Self {
        Self {
            code,
            max_codes: 500,
            one_country: false,
            takes_limit: false,
            log: log.clone(),
            script: Box::new(move |_| (Duration::ZERO, Ok(vec![offer(code, 100.0)]))),
        }
    }

    /// A supplier that answers within the time limit it is told.
    fn with_ladder(code: &'static str, log: &Log) -> Self {
        Self {
            takes_limit: true,
            ..Self::new(code, log)
        }
    }

    fn doing(
        self,
        script: impl Fn(Option<Duration>) -> (Duration, Result<Vec<Offer>>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            script: Box::new(script),
            ..self
        }
    }

    fn job(self) -> Job {
        Job {
            supplier_id: 1,
            property_ids: vec![format!("{}-p", self.code)],
            supplier: Arc::new(self),
        }
    }
}

#[async_trait]
impl Supplier for Scripted {
    fn code(&self) -> &str {
        self.code
    }

    fn max_codes_per_request(&self) -> usize {
        self.max_codes
    }

    fn one_country_per_request(&self) -> bool {
        self.one_country
    }

    fn honours_engine_timeout(&self) -> bool {
        self.takes_limit
    }

    async fn search(&self, request: &SearchRequest<'_>) -> Result<Vec<Offer>> {
        let limit = request.engine_timeout;
        let told = limit.map_or("-".to_owned(), |limit| format!("{limit:?}"));
        self.log.lock().unwrap().push(format!("{}@{told}", self.code));
        let (takes, answer) = (self.script)(limit);
        sleep(takes).await;
        answer
    }

    async fn revalidate(&self, _: &[u8], _: &RevalidationRequest) -> Result<Quote> {
        unreachable!()
    }

    async fn create(&self, _: &[u8], _: &BookingRequest) -> Result<Booking, Box<CreateFailure>> {
        unreachable!()
    }

    async fn retrieve(&self, _: &Reference) -> Result<Option<Snapshot>> {
        unreachable!()
    }

    async fn cancellation_quote(&self, _: &Reference) -> Result<CancelQuote> {
        unreachable!()
    }

    async fn cancel(&self, _: &Reference, _: &str) -> Result<CancelResult> {
        unreachable!()
    }
}

fn offer(code: &str, total_amount: f64) -> Offer {
    Offer {
        supplier_code: code.to_owned(),
        property_id: format!("{code}-p"),
        room_id: "R".to_owned(),
        room_name: "Double Room".to_owned(),
        rate_id: "rate".to_owned(),
        board: None,
        board_name: String::new(),
        refundable: true,
        refundability: None,
        cancel_penalties: Vec::new(),
        total_amount,
        currency: "USD".to_owned(),
        confirmation: None,
        expires_at: None,
        tax_lines: Vec::new(),
        remarks: Vec::new(),
        room_indexes: Vec::new(),
        bed_options: Vec::new(),
        nonrefundable_ranges: Vec::new(),
        state: b"state".to_vec(),
    }
}

fn candidates(jobs: &[Job]) -> Candidates {
    let hotels = jobs.iter().map(|job| Candidate {
        hotel_id: format!("H-{}", job.supplier.code()).into(),
        ..Default::default()
    });
    let hotel_of = jobs.iter().zip(0..);
    Candidates {
        hotels: hotels.collect(),
        hotel_of: hotel_of
            .map(|(job, at)| (job.property_ids[0].as_str().into(), at))
            .collect(),
        ..Default::default()
    }
}

fn start(jobs: Vec<Job>, budget: &Budget, concurrency: usize) -> Fanout {
    let asking = Asking {
        question: Question {
            checkin: date(2099, 4, 1),
            checkout: date(2099, 4, 3),
            party: vec![RoomOccupancy {
                adults: 2,
                children_ages: Vec::new(),
            }],
            currency: "USD".to_owned(),
            nationality: String::new(),
            point_of_sale: String::new(),
            is_for_one_hotel: false,
        },
        candidates: Arc::new(candidates(&jobs)),
        tax_labels: Arc::default(),
        recorder: None,
        jobs,
    };
    Fanout::start(asking, budget, NonZeroUsize::new(concurrency).unwrap())
}

/// Plays a search to its end. The replies are `code#tier`, with a `!` for a failed one.
async fn play(mut fanout: Fanout) -> (Gathered, Vec<String>) {
    let (mut gathered, mut replies) = (Gathered::default(), Vec::new());
    while let Some(reply) = fanout.next().await {
        let code = fanout.jobs()[reply.job].supplier.code().to_owned();
        let failed = if reply.offers.is_err() { "!" } else { "" };
        replies.push(format!("{code}#{}{failed}", reply.tier));
        gathered.add(&code, reply);
    }
    (gathered, replies)
}

/// The prices of a job's hotel.
fn prices(gathered: &Gathered, job: usize) -> Vec<f64> {
    let offers = gathered.answers.offers(job, &[]);
    offers.iter().map(|offer| offer.total_amount).collect()
}

fn ladder(limits: &[Duration]) -> Budget {
    Budget::ladder(limits.iter().copied()).unwrap()
}

fn calls(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

#[test]
fn a_ladder_is_sorted_and_has_no_step_twice() {
    assert_eq!(ladder(&[S4, S1, Duration::ZERO, S4]), ladder(&[S1, S4]));
    assert_eq!(Budget::ladder([Duration::ZERO]), None);
    let eight = Duration::from_secs(8);
    assert_eq!(Budget::for_stream(eight), ladder(&[S2, S4, eight]));
    assert_eq!(Budget::for_stream(S3), ladder(&[S2, S3]));
    assert_eq!(Budget::for_stream(S1), ladder(&[S1]));
}

#[test]
fn properties_are_split_by_supplier_size_and_country() {
    let log = Log::default();
    let small: Arc<dyn Supplier> = Arc::new(Scripted {
        max_codes: 2,
        ..Scripted::new("b", &log)
    });
    let per_country: Arc<dyn Supplier> = Arc::new(Scripted {
        one_country: true,
        ..Scripted::new("a", &log)
    });
    let member = |supplier_code, property_id, country_code| Member {
        supplier_id: 1,
        supplier_code,
        property_id,
        country_code,
    };
    let members = [
        member("b", "b1", "TR"),
        member("a", "a1", ""),
        member("a", "a2", "TR"),
        member("b", "b2", "AE"),
        member("a", "a3", "AE"),
        member("", "nobody", ""),
        member("a", "a4", "TR"),
        member("b", "b3", ""),
    ];
    let connection = |code: &str| match code {
        "a" => Some(per_country.clone()),
        "b" => Some(small.clone()),
        _ => None,
    };
    let Plan { jobs, not_connected } = plan(members, connection);
    let jobs: Vec<_> = jobs
        .iter()
        .map(|job| (job.supplier.code(), job.property_ids.join(" ")))
        .collect();
    let expected = [("a", "a3"), ("a", "a2 a4"), ("a", "a1"), ("b", "b1 b2"), ("b", "b3")];
    assert_eq!(jobs, expected.map(|(code, ids)| (code, ids.to_owned())));
    assert_eq!(not_connected, [""]);
}

#[tokio::test(start_paused = true)]
async fn an_ordinary_search_asks_once_and_tells_no_limit() {
    let log = Log::default();
    let slow = Scripted::with_ladder("slow", &log).doing(|_| (S3, Ok(vec![offer("slow", 1.0)])));
    let broken = Scripted::new("broken", &log).doing(|_| (ms(5), Err(Error::new(ErrorKind::Unavailable, "down"))));
    let buggy = Scripted::new("buggy", &log).doing(|_| panic!("a bug"));
    let jobs = vec![broken.job(), buggy.job(), Scripted::new("fine", &log).job(), slow.job()];
    let started = Instant::now();
    let (gathered, replies) = play(start(jobs, &Budget::once(S2), 20)).await;

    assert_eq!(started.elapsed(), S2);
    assert_eq!(calls(&log), ["broken@-", "buggy@-", "fine@-", "slow@-"]);
    assert_eq!((gathered.done, gathered.failed, replies.len()), (4, 3, 4));
    assert_eq!(prices(&gathered, 2), [100.0]);
    let timings = gathered.timings();
    let errors: Vec<_> = timings
        .iter()
        .map(|t| (&*t.supplier, t.duration_ms, &*t.error))
        .collect();
    let expected = [
        ("broken", 5, "supplier: unavailable: down"),
        ("buggy", 0, "the supplier's code panicked"),
        ("fine", 0, ""),
        ("slow", 2000, "timed out after 2s"),
    ];
    assert_eq!(errors, expected);
}

/// With one place the calls run one by one, so their order can be seen.
#[tokio::test(start_paused = true)]
async fn first_calls_go_first_then_the_longest_then_the_rest() {
    let log = Log::default();
    let jobs = vec![
        Scripted::new("a", &log).job(),
        Scripted::with_ladder("j1", &log).job(),
        Scripted::with_ladder("j2", &log).job(),
    ];
    let (gathered, _) = play(start(jobs, &ladder(&[S1, S2, S3, S4]), 1)).await;
    let expected = "a@4s j1@1s j2@1s j1@4s j2@4s j1@2s j2@2s j1@3s j2@3s";
    assert_eq!(calls(&log).join(" "), expected);
    assert_eq!((gathered.done, gathered.failed), (3, 0));
}

/// Another supplier holds the only place for a while, and the first call of `j` comes late by it.
#[tokio::test(start_paused = true)]
async fn a_late_call_gets_what_is_left_of_its_time() {
    let ten = Duration::from_secs(10);
    for (tier, waited, told) in [
        (S1, ms(50), Some("1s")),
        (S1, ms(99), Some("1s")),
        (S1, ms(100), Some("900ms")),
        (S1, ms(150), Some("900ms")),
        (S1, ms(450), Some("600ms")),
        (S1, ms(599), Some("500ms")),
        (S1, ms(600), None),
        (S1, ms(1050), None),
        (S1, ms(1550), None),
        (ms(150), ms(150), None),
        (ms(200), ms(150), Some("100ms")),
    ] {
        let log = Log::default();
        let holds = Scripted::new("a", &log).doing(move |_| (waited, Ok(Vec::new())));
        let jobs = vec![holds.job(), Scripted::with_ladder("j", &log).job()];
        let (gathered, replies) = play(start(jobs, &ladder(&[tier, ten]), 1)).await;

        let mut expected = vec!["a@10s".to_owned()];
        expected.extend(told.map(|told| format!("j@{told}")));
        expected.push("j@10s".to_owned());
        assert_eq!(calls(&log), expected, "{tier:?} after {waited:?}");
        // Nobody hears of a skipped call.
        assert_eq!(replies.len(), expected.len());
        assert_eq!((gathered.done, gathered.failed), (2, 0));
    }
}

#[tokio::test(start_paused = true)]
async fn a_late_call_is_skipped_once_the_longest_has_answered() {
    for (first_takes, longest_fails, expected) in [
        // The middle call gets its place on time, so it is made.
        (ms(50), false, "j@1s j@4s j@2s j@3s"),
        (ms(250), false, "j@1s j@4s"),
        // After a failure the shorter calls may still bring offers.
        (ms(250), true, "j@1s j@4s j@1.8s j@2.8s"),
    ] {
        let log = Log::default();
        let supplier = Scripted::with_ladder("j", &log).doing(move |limit| match limit {
            Some(S1) => (first_takes, Ok(vec![offer("j", 1.0)])),
            Some(S4) if longest_fails => (Duration::ZERO, Err(ErrorKind::Unavailable.into())),
            Some(S4) => (Duration::ZERO, Ok(vec![offer("j", 4.0)])),
            _ => (Duration::ZERO, Ok(vec![offer("j", 2.0)])),
        });
        let (gathered, _) = play(start(vec![supplier.job()], &ladder(&[S1, S2, S3, S4]), 1)).await;
        assert_eq!(calls(&log).join(" "), expected);
        assert_eq!((gathered.done, gathered.failed), (1, usize::from(longest_fails)));
        assert_eq!(prices(&gathered, 0), [if longest_fails { 2.0 } else { 4.0 }]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_longer_answer_replaces_a_shorter_one_and_never_the_other_way() {
    let log = Log::default();
    // The longest call is the fastest, and the middle one fails.
    let supplier = Scripted::with_ladder("j", &log).doing(|limit| match limit {
        Some(S1) => (ms(900), Ok(vec![offer("j", 1.0), offer("j", 1.5)])),
        Some(S2) => (ms(300), Err(ErrorKind::Unavailable.into())),
        _ => (ms(600), Ok(vec![offer("j", 4.0)])),
    });
    let other = Scripted::new("a", &log).doing(|_| (ms(700), Ok(vec![offer("a", 9.0)])));
    let mut fanout = start(vec![other.job(), supplier.job()], &ladder(&[S1, S2, S4]), 20);
    let mut gathered = Gathered::default();
    let mut news = Vec::new();
    while let Some(reply) = fanout.next().await {
        let code = fanout.jobs()[reply.job].supplier.code().to_owned();
        let is_news = gathered.add(&code, reply);
        news.push((code, is_news, gathered.done));
    }
    let expected = [("j", false, 0), ("j", true, 1), ("a", true, 2), ("j", false, 2)];
    assert_eq!(
        news,
        expected.map(|(code, is_news, done)| (code.to_owned(), is_news, done))
    );
    assert_eq!(prices(&gathered, 1), [4.0]);
    assert_eq!(gathered.failed, 0);
    let timings = gathered.timings();
    assert_eq!(timings.iter().map(|t| t.duration_ms).collect::<Vec<_>>(), [700, 600]);
}

#[tokio::test(start_paused = true)]
async fn dropping_a_search_breaks_off_its_calls() {
    struct OnDrop(Log);
    impl Drop for OnDrop {
        fn drop(&mut self) {
            self.0.lock().unwrap().push("broken off".to_owned());
        }
    }
    struct Endless(Log);
    #[async_trait]
    impl Supplier for Endless {
        fn code(&self) -> &str {
            "endless"
        }
        fn max_codes_per_request(&self) -> usize {
            1
        }
        async fn search(&self, _: &SearchRequest<'_>) -> Result<Vec<Offer>> {
            let _guard = OnDrop(self.0.clone());
            std::future::pending().await
        }
        async fn revalidate(&self, _: &[u8], _: &RevalidationRequest) -> Result<Quote> {
            unreachable!()
        }
        async fn create(&self, _: &[u8], _: &BookingRequest) -> Result<Booking, Box<CreateFailure>> {
            unreachable!()
        }
        async fn retrieve(&self, _: &Reference) -> Result<Option<Snapshot>> {
            unreachable!()
        }
        async fn cancellation_quote(&self, _: &Reference) -> Result<CancelQuote> {
            unreachable!()
        }
        async fn cancel(&self, _: &Reference, _: &str) -> Result<CancelResult> {
            unreachable!()
        }
    }
    let log = Log::default();
    let job = Job {
        supplier_id: 1,
        supplier: Arc::new(Endless(log.clone())),
        property_ids: vec!["p".to_owned()],
    };
    let mut fanout = start(vec![job], &Budget::once(S4), 1);
    assert!(tokio::time::timeout(S1, fanout.next()).await.is_err());
    drop(fanout);
    sleep(ms(1)).await;
    assert_eq!(calls(&log), ["broken off"]);
}

#[tokio::test(start_paused = true)]
async fn an_offer_gets_ids_and_our_own_tax_types() {
    let bed = |id: &str, description: &str, state: &[u8]| BedOption {
        id: id.to_owned(),
        description: description.to_owned(),
        beds: Vec::new(),
        state: state.to_vec(),
    };
    let with_everything = Offer {
        bed_options: vec![bed("1", "1 King Bed", b"state"), bed("2", "2 Twin Beds", b"twin")],
        tax_lines: ["Sales_Tax ", "unknown"]
            .map(|name| TaxLine {
                name: name.to_owned(),
                ..Default::default()
            })
            .into(),
        ..offer("a", 1.0)
    };
    let log = Log::default();
    let answer = vec![with_everything];
    let job = Scripted::new("a", &log)
        .doing(move |_| (Duration::ZERO, Ok(answer.clone())))
        .job();
    let candidates = candidates(std::slice::from_ref(&job));
    let mut tax_labels = TaxLabels::default();
    let taxes = TaxLabel {
        tax_type: "taxes".into(),
        category: "tax".into(),
        text: TaxText::default(),
    };
    tax_labels.insert("A", "sales_tax", taxes);
    let asking = Asking {
        jobs: vec![job],
        question: Question {
            checkin: date(2099, 4, 1),
            checkout: date(2099, 4, 3),
            party: Vec::new(),
            currency: "USD".to_owned(),
            nationality: String::new(),
            point_of_sale: String::new(),
            is_for_one_hotel: true,
        },
        candidates: Arc::new(candidates),
        tax_labels: Arc::new(tax_labels),
        recorder: None,
    };
    let fanout = Fanout::start(asking, &Budget::once(S1), NonZeroUsize::MIN);
    let (gathered, _) = play(fanout).await;

    let offers = gathered.answers.offers(0, &[]);
    let types: Vec<_> = offers[0]
        .tax_lines
        .iter()
        .map(|line| (line.tax_type, line.category))
        .collect();
    assert_eq!(types, [("taxes", "tax"), ("", "other")]);

    let beds = &offers[0].bed_options;
    assert_eq!(beds[0].rate_id, offers[0].offer_id);
    let twin = gathered.answers.find(beds[1].rate_id).unwrap();
    assert_eq!((twin.bed, twin.state, twin.hotel_id), (1, &b"twin"[..], "H-a"));
    assert_eq!(gathered.answers.find(offers[0].offer_id).unwrap().state, b"state");
}
