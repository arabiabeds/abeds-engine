# search goldens

What the Go service's searches make of generated input. Every value is synthetic, except the hotel
content in `pipeline.jsonl.gz`, `http.jsonl.gz` and `grpc.jsonl.gz`.

| File | Holds | Read by |
| --- | --- | --- |
| `requests.jsonl.gz` | 12,008 searches as JSON bodies and query strings, with the request Go reads or its refusal | `crates/search/tests/requests.rs` |
| `merge.jsonl.gz` | 260 destinations with their content and supplier answers, 12 requests each with the whole answer, and one stream each with everything it sends | `crates/search/tests/merge.rs` |
| `runs.jsonl.gz` | 2,500 pairs of requests and whether a kept search of the first answers the second; 60 sequences of keeping and finding | `crates/search/tests/kept_searches.rs` |
| `pipeline.jsonl.gz` | 423 cases with 549 whole answers on real hotel content: the place, the supplier rules, the suppliers, the page and the kept search | `crates/search/tests/pipeline.rs` |
| `http.jsonl.gz` | 343 requests to the search routes of REST with the bytes of the answer, what a stream leaves its client with, and for the last 12 what the session log keeps | `crates/partner-api/tests/search.rs` |
| `grpc.jsonl.gz` | 334 calls of `abeds.v1.SearchService` in the same way | `crates/partner-api/tests/search_grpc.rs` |
| `test-rates.jsonl.gz` | 1,500 stays with the rates and the room test mode makes up for them | `crates/search/tests/test_rates.rs` |

A body with a value of the wrong type is refused on both sides, but Go names its own types in the
message. There only the words before that are compared.

The destinations of `merge.jsonl.gz` are small and their values come from short lists, so that ties,
equal rooms and equal names meet all the time. Among them are the values that are easy to get wrong:
prices of 0, currencies without a rate, stars of 0 and below, half a position, names that differ only
in case, terms with an unreadable date. Terms start before 2021 or after 2089, so that no answer
depends on the day it was recorded.

The suppliers of `pipeline.jsonl.gz` are made up. Their offers are a function of the question alone,
written once in Go and once in Rust, so whatever one side asks differently comes back as other prices.
Both sides read the clone of [`../catalogue`](../catalogue/). Record it with `record-pipeline.sh` after
every new copy of the data, and `http.jsonl.gz` and `grpc.jsonl.gz` with `record-http.sh`. Those two come
from the real servers of the Go service, with its sign-in and its session log, and with the same made-up
suppliers. Both have to be recorded on one day.

A search reads at most 2,000 properties with a word in their name, whichever come first, and that is
another choice in every copy. So no case asks for a word that more of them have.

Two things differ on purpose. The session log of REST leaves out the headers that every answer has. And
over gRPC the Go service starts a new session for every search, also when the client names one; here the
search continues it, as over REST.

To record the others again, copy the files of `recorder/` into `internal/search` and those of
`recorder/avail/` into `internal/avail` of a copy of the Go repository and run, there:

    GOARCH=amd64 SEARCH_GOLDEN_DIR=<this folder> go test ./internal/search -run "TestParity(Requests|Merge|Runs|TestRates)" -count=1 -v

`GOARCH=amd64` matters on an ARM machine. Go joins a multiplication and an addition into one step
there, without the rounding between them, and a tax or a distance can then differ in its last digit.
Rust never does that.
