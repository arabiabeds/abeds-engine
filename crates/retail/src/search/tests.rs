//! Who gets which state of a search, and what an open page is told of it. No supplier is needed for that.

use jiff::SignedDuration;
use serde_json::{Value, json};

use super::*;

const NOW: Timestamp = Timestamp::constant(1_800_000_000, 0);

fn run(id: &str, user_id: i64, started_at: Timestamp) -> Arc<Run> {
    let input = SearchInput {
        destination: "Riyadh".to_owned(),
        ..Default::default()
    };
    let view = View {
        chain: Chain::new(&[], 0.0),
        cancel_buffer: SignedDuration::ZERO,
        wishes: input.clone().check("USD").unwrap(),
        checkin: "2027-02-01".parse().unwrap(),
        checkout: "2027-02-03".parse().unwrap(),
        nights: 2,
        currency: "USD".to_owned(),
        party: Vec::new(),
        is_for_one_hotel: false,
        reference: None,
    };
    let longest = Duration::from_secs(10);
    Arc::new(Run::new(id.to_owned(), Owner::User(user_id), started_at, longest, view))
}

fn state(number: u32, is_complete: bool) -> State {
    State {
        number,
        is_complete,
        is_cut_short: false,
        suppliers_total: 3,
        suppliers_answered: number as usize,
        at: NOW,
        elapsed: Duration::ZERO,
        found: Err(ApiError::internal()),
    }
}

#[test]
fn a_search_is_only_its_users_and_only_for_half_an_hour() {
    let runs = Runs::of_agents(0);
    runs.keep(run("rs_1", 7, NOW), NOW);
    let is_found = |id, user, minutes| {
        let at = NOW + SignedDuration::from_mins(minutes);
        runs.of_user(id, user, at).is_some()
    };
    assert!(is_found(" rs_1 ", 7, 30));
    assert!(!is_found("rs_1", 8, 0));
    assert!(!is_found("rs_2", 7, 0));
    assert!(!is_found("rs_1", 7, 31));
    assert!(!is_found("rs_1", 7, 0), "what is over is forgotten");
}

#[test]
fn the_oldest_search_makes_room_for_a_new_one() {
    let runs = Runs::of_agents(0);
    for number in 0..301 {
        let started_at = NOW + SignedDuration::from_secs(number);
        runs.keep(run(&format!("rs_{number}"), 7, started_at), started_at);
    }
    let last = NOW + SignedDuration::from_secs(300);
    assert!(runs.of_user("rs_0", 7, last).is_none());
    assert!(runs.of_user("rs_1", 7, last).is_some());
    assert!(runs.of_user("rs_300", 7, last).is_some());
}

#[tokio::test(start_paused = true)]
async fn a_reader_waits_for_what_is_new_until_nothing_more_comes() {
    let run = run("rs_1", 7, NOW);
    let after = async |seen| {
        let state = run.after(seen, Duration::from_secs(25)).await;
        state.map(|state| state.number)
    };
    assert_eq!(after(0).await, None);
    let publish = async {
        tokio::time::sleep(Duration::from_secs(20)).await;
        run.publish(state(1, false));
    };
    assert_eq!(tokio::join!(after(0), publish).0, Some(1));
    assert_eq!(after(1).await, None);
    run.publish(state(2, true));
    assert_eq!(after(1).await, Some(2));
    assert_eq!(
        after(2).await,
        Some(2),
        "the last state answers whatever the reader has"
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_is_told_everything_once_and_then_nothing() {
    let run = run("rs_1", 7, NOW);
    let mut updates = Updates {
        run: run.clone(),
        labels: Arc::default(),
        sent: None,
        ends_at: Instant::now() + Duration::from_secs(15),
    };
    run.publish(state(1, false));
    let first = updates.next().await.unwrap();
    assert_eq!((first.name, first.revision), ("snapshot", 1));
    let first: Value = serde_json::from_str(&first.data).unwrap();
    assert_eq!(first["error"]["code"], "internal");
    assert_eq!(first["hotels"], json!([]));

    run.publish(state(2, false));
    run.publish(state(3, true));
    let last = updates.next().await.unwrap();
    assert_eq!((last.name, last.revision), ("update", 3), "two states become one event");
    assert!(updates.next().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_page_does_not_wait_longer_than_a_search_can_take() {
    let started = Instant::now();
    let mut updates = Updates {
        run: run("rs_1", 7, NOW),
        labels: Arc::default(),
        sent: None,
        ends_at: started + Duration::from_secs(15),
    };
    assert!(updates.next().await.is_none());
    assert_eq!(started.elapsed().as_secs(), 15);
}

#[test]
fn an_update_has_the_hotels_that_differ() {
    let hotel = |property_id, min_total| Hotel {
        property_id,
        name: "",
        address: "",
        city: "",
        country_code: "",
        star_rating: 0.0,
        image_url: "",
        latitude: None,
        longitude: None,
        content_key: String::new(),
        distance_m: None,
        reference: false,
        min_nightly: min_total,
        min_total,
        boards: Vec::new(),
        refundability: Vec::new(),
        rooms: Vec::new(),
    };
    let prints = |hotels: &[Hotel]| {
        let prints = hotels.iter().map(|hotel| (hotel.property_id.to_owned(), print(hotel)));
        prints.collect::<Vec<_>>()
    };
    let before = prints(&[hotel("same", 100.0), hotel("gone", 110.0), hotel("cheaper", 120.0)]);
    let run = run("rs_1", 7, NOW);
    let state = state(2, false);
    let labels = TaxLabels::default();
    let result = SearchResult {
        hotels: vec![hotel("cheaper", 90.0), hotel("same", 100.0), hotel("new", 130.0)],
        total_hotels: 3,
        ..result(&run, &state, &labels)
    };
    let update = update(&result, &before, &prints(&result.hotels));
    let update = serde_json::to_value(&update).unwrap();
    assert_eq!(update["order"], json!(["cheaper", "same", "new"]));
    assert_eq!(update["removed"], json!(["gone"]));
    assert_eq!(update["hotels"][0]["min_total"], 90.0);
    assert_eq!(update["hotels"][1]["property_id"], "new");
    assert_eq!(update["hotels"].as_array().unwrap().len(), 2);
    assert_eq!(update["total_hotels"], 3);
}
