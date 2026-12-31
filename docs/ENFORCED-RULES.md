# What a test enforces

Every row is a rule that fails a test when it is broken, so a reader can tell which sentences of
[`CLAUDE.md`](../CLAUDE.md) are guaranteed and which are only current. Add a row when you add a rule. When a rule has no test,
write it into the last section instead of hinting at one.

Everything that is compared with the Go service is held by the comparisons themselves, see [`TESTING.md`](TESTING.md). This
list has the rules that stand beyond a single answer.

## Money and bookings

| Rule | Test |
| --- | --- |
| The same create twice, at once or one after the other, books once | `crates/partner-api/tests/create_alone.rs` · `creates_at_the_same_moment_book_once`, `a_repeated_create_books_nothing_while_the_first_is_under_way` |
| Two bookings do not spend the same credit | `tests/retail_bookings_alone.rs` · `two_bookings_do_not_spend_the_same_credit`; `crates/partner-api/tests/create_alone.rs` · `what_another_create_sets_aside_is_no_credit` |
| What has begun at a supplier is finished when the client hangs up | `crates/partner-api/tests/create_alone.rs` · `a_client_that_hangs_up_has_booked`; `cancel_alone.rs` · `a_client_that_hangs_up_has_cancelled`; `change_alone.rs` · `a_client_that_hangs_up_has_changed`; `crates/db/tests/to_the_end.rs` · `work_goes_on_when_nobody_waits` |
| A booking that cannot be stored becomes an incident | `crates/partner-api/tests/create_alone.rs` · `a_booking_that_cannot_be_stored_becomes_an_incident` |
| A confirmation without a state is not booked | `crates/partner-api/tests/create_alone.rs` · `a_confirmation_without_a_state_is_not_booked` |
| Cancellations at the same moment reach the supplier once | `crates/partner-api/tests/cancel_alone.rs` · `cancellations_at_the_same_moment_reach_the_supplier_once` |
| An outcome that cannot be stored is unknown, not failed | `crates/partner-api/tests/cancel_alone.rs` · `an_outcome_that_cannot_be_stored_is_unknown` |
| A refund follows the terms of the day of the cancellation, and the first one written stays | `crates/partner-api/tests/cancel_alone.rs` · `an_old_cancellation_is_refunded_by_the_terms_of_its_day`, `the_first_refund_that_is_written_down_stays` |
| An open attempt is looked up by one server at a time | `crates/partner-api/tests/follow_up_alone.rs` · `an_attempt_is_looked_up_by_one_server` |
| A booking takes part in one change at a time | `tests/retail_bookings_alone.rs` · `a_booking_takes_part_in_one_change_at_a_time`; `crates/partner-api/tests/change_alone.rs` · `a_booking_that_is_being_changed_is_not_changed_again` |
| An agency is refunded once, also after a server has stopped in the middle | `tests/retail_bookings_alone.rs` · `a_booking_is_cancelled_and_refunded_once`, `a_cancellation_that_broke_off_is_refunded_once` |
| A card that nobody goes on with is given free | `tests/retail_payments.rs` · `cards_are_given_free_when_nobody_goes_on`, `a_payment_that_a_crash_left_behind_is_ended`; `tests/retail_bookings_alone.rs` · `a_card_that_is_held_too_late_is_given_free` |
| A booking on a card is not cancelled without its provider | `tests/retail_bookings_alone.rs` · `a_booking_on_a_card_is_not_cancelled_without_its_provider` |
| A notice of a card provider counts only when it is signed | `tests/retail_payments.rs` · `a_notice_counts_only_with_its_signature`; `crates/payments/tests/checkout.rs` · `a_notice_counts_only_when_it_is_signed_and_new` |

## Partner API v1

| Rule | Test |
| --- | --- |
| Every address of the Go service is answered here | `tests/pages.rs` · `every_address_of_the_go_service_is_here` |
| Every type of answer has Go's bytes | `crates/partner-api/tests/v1_answers.rs`, `v1_recorded.rs`, `v1_grpc.rs` · `every_message_type_is_listed` |
| JSON text is that of Go's `encoding/json` | `crates/foundation/tests/json.rs`, `decode.rs` · `reads_like_go` |
| A module that is not served does not exist | `crates/partner-api/tests/deployment.rs` · `a_module_that_is_not_served_does_not_exist` |
| A search has a ceiling | `crates/partner-api/tests/search.rs`, `search_grpc.rs` · `a_search_has_a_ceiling` |
| Clients reach only the modules they have | `crates/auth/tests/goldens.rs` · `a_client_reaches_only_the_modules_it_has` |

## Signing in

| Rule | Test |
| --- | --- |
| Signatures, tokens, cookies and password hashes are the Go service's | `crates/auth/tests/goldens.rs` |
| Tokens change nothing for signed requests, and a token is as good as its key | `tests/partner_sign_in.rs` · `tokens_change_nothing_for_signed_requests`, `a_token_is_as_good_as_its_key` |
| What a change of a key takes away ends without reading the table again | `tests/partner_keys_in_force.rs` · `what_a_change_takes_away_ends_without_a_reading` |
| A new or enabled key waits for the supplier rules | `tests/partner_keys_in_force.rs` · `a_new_key_waits_for_the_supplier_rules`, `an_enabled_key_waits_also_where_nobody_saw_it_disabled` |
| A change brings back no secret that has ended | `tests/partner_keys_in_force.rs` · `a_change_brings_back_no_secret_that_another_server_ended` |
| The key of a developer ends with the account | `tests/partner_keys_in_force.rs` · `the_key_of_a_developer_ends_with_the_account` |
| The import of keys takes all of them or none | `tests/startup.rs` · `an_import_takes_all_or_nothing` |
| One key that cannot be opened costs one partner | `tests/startup.rs` · `a_key_that_cannot_be_opened_is_left_out_alone` |
| Guessing is slowed down, whatever address the caller claims | `tests/partner_sign_in.rs` · `guessing_a_secret_is_slow`; `tests/retail.rs` · `wrong_passwords_count_for_the_caller_whatever_it_claims` |
| Somebody can always sign in to the portal | `crates/auth/tests/database.rs` · `somebody_can_always_sign_in` |
| A page of another site changes nothing | `tests/operator.rs` · `a_page_of_another_site_changes_nothing` |

## Sites and the server

| Rule | Test |
| --- | --- |
| The retail host has the retail site only, the host of the session log has the log only | `tests/retail.rs` · `the_retail_host_serves_the_retail_site_only`; `tests/pages.rs` · `the_host_of_the_session_log_has_nothing_else` |
| A browser runs no scripts but ours | `tests/retail.rs` · `a_browser_runs_nothing_but_our_own_scripts` |
| A wrong setting stops the start | `tests/startup.rs` · `a_missing_credentials_key_stops_the_start`, `a_switch_that_is_neither_on_nor_off_stops_the_start`, `a_host_that_two_sites_claim_stops_the_start`; `tests/search_setup.rs` · `a_wrong_setting_stops_the_start` |
| No command deletes all tables | `tests/startup.rs` · `no_command_deletes_all_tables` |
| The database of the Go service is taken over once | `tests/startup.rs` · `the_database_of_the_go_service_is_taken_over_once` |
| A refusal leaves the connection to the next request | `tests/connections.rs` · `a_refusal_leaves_the_connection_to_the_next_request` |
| A statement ends soon after its caller has gone | `tests/connections.rs` · `a_statement_ends_soon_after_its_caller` |
| Every session of the database has its limits | `tests/partner_api.rs` · `every_session_of_the_database_has_its_limits` |
| Work that only one service may do is left to the other one while it is switched off | `tests/ticks.rs` · `another_service_can_be_the_one_that_finishes_them`; `tests/retail_settling.rs` · `another_service_can_be_the_one_that_ends_them`; `tests/retail_payments.rs` · `another_service_can_look_after_the_payments`; `tests/escalations.rs` · `an_incident_is_left_to_the_go_service` |

## What is kept and what leaves

| Rule | Test |
| --- | --- |
| Secrets are cut out of the session log as in Go | `crates/sessionlog/tests/goldens.rs` · `secrets_are_cut_like_in_the_go_service` |
| Sealed states open in both services | `crates/foundation/tests/seal.rs` · `opens_what_go_sealed`, `refuses_a_wrong_key_and_changed_bytes` |
| Kept searches have a limit by their offers | `tests/retail_search.rs` · `the_oldest_search_goes_when_they_hold_too_many_offers` |
| Our own network is never called for a client or for a photo | `crates/webhooks/tests/deliveries.rs` · `our_own_network_is_never_called`; `tests/photos.rs` · `nothing_in_our_own_network_is_asked_and_nothing_huge_is_kept` |
| A slow client does not hold up the others | `crates/webhooks/tests/deliveries.rs` · `a_client_cannot_hold_us_up` |
| Two servers do not send the same event | `crates/webhooks/tests/deliveries.rs` · `two_servers_do_not_send_the_same_event` |
| Without a key no e-mail leaves | `tests/mailgun.rs` · `without_a_key_nothing_leaves` |
| A long file is whole or refused, never cut | `tests/retail.rs` · `a_long_ledger_is_whole_or_refused`, `a_long_report_is_whole_or_refused` |

## Matching

| Rule | Test |
| --- | --- |
| Scores have the bits of Go on amd64 | `crates/matching/tests/goldens/` |
| What an operator has rejected is neither merged nor proposed again | `tests/matching.rs` · `what_an_operator_has_rejected_is_neither_merged_nor_proposed` |
| What is decided stays as it was decided | `tests/mapping.rs` · `what_is_decided_stays_as_it_was_decided` |
| A word that is no decision decides nothing | `tests/mapping.rs` · `a_word_that_is_no_decision_decides_nothing` |
| A dry run writes a file and nothing else | `tests/matching.rs` · `a_dry_run_writes_a_file_and_nothing_else` |

## Held by the compiler

- Whatever writes money takes a transaction as an argument, so a call without one does not compile.
- `foundation`, `supplier`, `matching`, `content`, `search` and `partner-api` do not depend on the framework, except in their
  tests. Their `Cargo.toml` does not name it.
- Dependencies between crates point one way, as [`crates/README.md`](../crates/README.md) draws them.

## Not enforced by anything

These are only current. Distrust them first when something does not fit.

- Every statement against `own_portal` is in `crates/db`.
- `resources/web/` and `resources/developer/` are changed by `parity/web.sh` only.
- `docs/CODEMAP.md` names files that exist.
- `parity/go-sources.txt` names every Go file that a part was written from.
- A new difference from Go is written into `docs/DIFFERENCES-FROM-GO.md`.
- What `docs/DEPLOY.md` says about Dokploy, Traefik and Cloudflare. Nothing has run there yet.
