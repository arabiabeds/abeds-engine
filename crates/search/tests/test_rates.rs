//! The made-up rates and rooms of test mode, compared with the Go service: see
//! `parity/goldens/search`.

mod golden;

use abeds_search::offer::Board;
use abeds_search::sandbox::{self, Stay, TestRoom};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
struct Case {
    property_id: String,
    room_id: String,
    star: f64,
    checkin: String,
    nights: u32,
    rates: Vec<Value>,
    room: Value,
}

#[test]
fn test_mode_keeps_its_prices() {
    let mut found = Vec::new();
    for case in golden::lines::<Case>("test-rates.jsonl.gz") {
        let stay = Stay {
            property_id: &case.property_id,
            room_id: &case.room_id,
            star: case.star,
            checkin: case.checkin.parse().unwrap(),
            nights: case.nights,
        };
        let rates = sandbox::rates(&stay);
        for rate in &rates {
            assert_eq!(sandbox::find(&stay, &rate.id(&stay)).as_ref(), Some(rate));
        }
        let rust: Vec<Value> = rates
            .iter()
            .map(|rate| {
                json!({
                    "rate_id": rate.id(&stay),
                    "name": rate.name(),
                    "refundable": rate.is_refundable(),
                    "cancellation_policy": rate.cancellation_policy(),
                    "cancel_deadline": rate.cancel_deadline,
                    "nightly_rate": rate.nightly,
                    "total_rate": rate.total,
                    "taxes_and_fees": rate.taxes,
                    "total_with_taxes": rate.total_with_taxes,
                    "includes_breakfast": rate.board != Board::RoomOnly,
                    "includes_wifi": rate.includes_wifi,
                    "board_type": rate.board.as_str(),
                    "payment_type": rate.payment_type,
                })
            })
            .collect();
        // Go fills a whole rate plan, with fields that say nothing about the rate.
        let go: Vec<Value> = case.rates.iter().cloned().map(without_the_rest).collect();
        found.extend(golden::differences(&go.into(), &rust.into()));

        let room = TestRoom::of(&case.property_id);
        let rust = json!({
            "room_id": TestRoom::id(&case.property_id),
            "name": room.name,
            "bed_summary": room.bed_summary,
            "category": room.category,
            "max_occupancy": room.max_occupancy,
        });
        found.extend(golden::differences(&case.room, &rust));
    }
    golden::assert_none(&found);
}

fn without_the_rest(mut plan: Value) -> Value {
    let fields = plan.as_object_mut().unwrap();
    for name in [
        "currency",
        "supplier_currency",
        "supplier_total_rate",
        "refundability",
        "confirmation",
    ] {
        fields.remove(name).unwrap();
    }
    plan
}

#[test]
fn only_an_id_of_test_mode_finds_a_rate() {
    let stay = Stay {
        property_id: "123",
        room_id: "9",
        star: 4.0,
        checkin: "2027-03-01".parse().unwrap(),
        nights: 3,
    };
    assert!(sandbox::find(&stay, "rate_123_9_flex").is_some());
    for id in [
        "rate_123_9_flexible",
        "rate_123_flex",
        "rate_124_9_flex",
        "123_9_flex",
        "rate_",
        "",
    ] {
        assert_eq!(sandbox::find(&stay, id), None, "{id}");
    }
}
