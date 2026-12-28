# retail view goldens

What an agency sees of the hotels a search has found: its own prices, cancel terms, taxes, filters and order.

| File | Holds | Read by |
| --- | --- | --- |
| `views.jsonl.gz` | 4,000 made-up results with 25,854 rates, each with what the Go service shows of it | `crates/retail/src/search/answer/tests.rs` |

Every line is one result, the search it belongs to, and the agency: the markups of the chain above it, the platform's
default and the safety margin before a cancel deadline. The values are chosen to meet the borders: prices per night
just above and below a whole amount, deadlines on the second they pass, windows that overlap, times that cannot be read, rates of
the same price, hotels without a position, and filters that leave nothing.

Record it with `record.sh`. It needs no database.
