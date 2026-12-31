# Testing

Most of what this engine does is held to the Go service: a recording of what Go answered, and a test that asks the same and
compares every answer and every row. The rest of the tests hold what a recording cannot show.

## 1. Two kinds of tests

| | Needs | Runs on GitHub |
| --- | --- | --- |
| **Without the copy** | nothing, or an empty database, which the test makes itself (`abeds_test_1`, …) | yes |
| **With the copy** | the clone `abeds_catalogue`: real hotel content, 1.4 GB | no, the data never leaves the computer it is on |

A test program that needs the clone says so in its head: the word `abeds_catalogue` in a `//!` line. `parity/test-db/tests.sh
with|without` sorts them by that word and prints the arguments for Cargo. A new program without the word ends up among those
that GitHub runs.

## 2. The databases

Everything is in one container, `abeds-engine-db`, at `127.0.0.1:5435`. Only this computer reaches it. **No test ever
connects to anything else**, and the live database is never the source of a copy.

```bash
parity/test-db/up.sh                 # the container; makes it when there is none
parity/test-db/copy.sh               # abeds_copy: own_portal out of the local development database, read only
parity/goldens/catalogue/clone.sh    # abeds_catalogue: a clone of the copy, with made-up clients and rules, about 25 s
export PATH=$PWD/parity/test-db/bin:$PATH    # a psql that reaches this container and nothing else
```

- `abeds_copy` is a template. Work on a clone of it, never on it.
- `abeds_catalogue` is shared by all tests with the copy. Nothing else may use it while they run.
- What a test writes is rolled back when it ends. The dead rows stay, and with enough of them PostgreSQL chooses other plans
  and tests run into their time limits. Therefore `parity/goldens/catalogue/tidy.sh` before a round of all tests.
- `src/testing.rs` seals with a key of its own, so nothing from a real database can be opened in a test.

## 3. Running them

```bash
cargo test --workspace --test pages                                # one program
cargo test --workspace --test pages a_role_opens_its_own_pages     # one test
cargo test --workspace --lib $(parity/test-db/tests.sh without)    # what GitHub runs
cargo test --workspace $(parity/test-db/tests.sh with)             # the comparisons with the copy
```

- **Disk:** all programs together take more than 10 GB below `target/`. With less room run one after the other.
- **Time:** the comparisons of the retail site are the longest, some of them several minutes each.
- **At once:** the programs without the copy can run side by side. Those with the copy share one database, so run them one
  after the other when a time limit matters.
- `cargo test --workspace --test serve -- --ignored` is no test. It starts the application with made-up suppliers to click
  through, see [`parity/browser`](../parity/browser/README.md).

## 4. How a comparison works

Each folder in `parity/goldens/` has a README that says what is in it and which test reads it. Most have the same parts:

| File | What it is |
| --- | --- |
| `*.jsonl.gz` | the recording: requests, Go's answers, and often the rows that each request has changed |
| `recorder/` | the Go test that writes it. It is copied into a copy of the Go repository and never into the repository itself |
| `setup.sql`, `agencies.sql` | the made-up people and bookings that both sides start from |
| `rows.sql` | what is read after each step to compare the database |
| `recorded_at` | the moment of the recording. The tests and their database live at that moment |
| `record.sh` | records it again |

The comparison leaves out what is new each time, such as ids and moments. It names every other difference that is accepted, one
by one, in the test itself. **A difference that is not named fails the test.** When you accept one, name it there and write it
into [`DIFFERENCES-FROM-GO.md`](DIFFERENCES-FROM-GO.md).

Nothing in a recording is real: names, addresses, keys and card numbers are made up, and the hotels are the only content that
comes from the copy. Recorded exchanges with suppliers contain data of customers and are never committed.

### When the Go service has changed

1. `parity/go-changes.sh ../booking-engine` names the parts and the commits.
2. Port the change.
3. Record the goldens of that part again, from a copy of the Go repository at the new commit.
4. Run the tests of the part.
5. Move `base` in `parity/go-sources.txt`, and run `parity/web.sh` when pages or downloads have changed.

A recorder that is not told something the Go server does at its start records the wrong answers, and they look right. Compare
the first lines with what the running service answers.

## 5. What a recording cannot show

Two requests at the same moment, a client that hangs up, a server that stops in the middle, a supplier that does not answer.
These tests are written by hand and are mostly in files that end in `_alone.rs`. For work with money or bookings one of them
is expected:

- **two at once:** the same request twice at the same moment books, charges or refunds once;
- **the client hangs up:** what has begun is finished;
- **it broke off:** the row that is left behind is found and brought to its end.

## 6. Nothing leaves the computer

`src/testing.rs` empties every key and address of an outside service, whatever `.env` has. What stands in for them:

| Outside | In a test |
| --- | --- |
| Suppliers | scripted ones behind `crates/supplier` |
| Card providers | the framework's fake of the HTTP client, and `tests/desk/card_provider.rs` |
| Mailgun, Salesforce, the AI gateway, Google | the framework's fake of the HTTP client |
| The servers of clients | a server on this computer, which the rule for addresses is told to allow |

Call `prevent_stray_requests()` on a fake of the HTTP client. Without it a request that nobody expected gets an empty `200`, and
a forgotten call is not seen.

## 7. Speed and memory

These are measurements and not tests: nothing fails when they get worse. Run them on a quiet computer, Go beside Rust.

- [`parity/search-memory`](../parity/search-memory/README.md): what a kept search takes.
- [`parity/search-time`](../parity/search-time/README.md): time, processor and memory of whole searches over HTTP.
- [`parity/phase0`](../parity/phase0/README.md): locks, PgBouncer and the baseline.
- [`parity/routing`](../parity/routing/): the real image behind the real Traefik.

## 8. Writing one

- Name the behaviour, as a sentence: `a_repeated_cancellation_waits_for_the_first`.
- Test what this application does, not what the framework does.
- Ask over HTTP or gRPC where a client would, and look at the rows afterwards.
- When a test passes at once, break the rule on purpose and see it fail.
- When a rule of [`ENFORCED-RULES.md`](ENFORCED-RULES.md) gets its test, name the test there.
