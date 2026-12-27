//! Holds the matcher to what the Go service decides, line by line. The pages and how to record them
//! again are in `parity/goldens/matching`.

mod hotels;
mod page;
mod rooms;

use page::{assert_same, extra, goldens};

#[test]
fn hotel_scores_equal_the_go_golden() {
    assert_same(&goldens(), "score_golden", hotels::lines(&goldens(), "score_inputs"));
}

#[test]
fn hotel_scores_equal_go_on_hostile_text_and_every_kind_of_evidence() {
    assert_same(
        &goldens(),
        "score_stress_golden",
        hotels::lines(&goldens(), "score_stress_inputs"),
    );
}

#[test]
fn a_shortlist_is_proposed_exactly_as_its_pairs_score() {
    hotels::assert_proposals_match_scores(&goldens(), "score_stress_inputs");
}

#[test]
fn room_decisions_equal_the_go_golden() {
    assert_same(&goldens(), "room_golden", rooms::lines(&goldens(), "room_inputs"));
}

#[test]
fn room_decisions_equal_go_with_codes_rejections_and_merges() {
    assert_same(
        &goldens(),
        "room_stress_golden",
        rooms::lines(&goldens(), "room_stress_inputs"),
    );
}

#[test]
#[ignore = "needs the large pages, whose directory MATCHING_EXTRA names"]
fn large_pages_equal_go() {
    assert_same(
        &extra(),
        "score_stress_golden",
        hotels::lines(&extra(), "score_stress_inputs"),
    );
    assert_same(
        &extra(),
        "room_stress_golden",
        rooms::lines(&extra(), "room_stress_inputs"),
    );
}
