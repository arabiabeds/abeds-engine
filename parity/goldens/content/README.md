# content goldens

What the Go service answers about hotels and places: the property list, one property, its rooms and its
document, regions, suggestions, counters and rates.

| File | Holds |
| --- | --- |
| `http.jsonl.gz` | 2,491 requests over REST with the bytes of the answer, or their SHA-256 where there are many |
| `grpc.jsonl.gz` | 321 calls of `ContentService` and `GeographyService` with the message or the error |
| `links.json` | Image addresses with our signed link to each, read by `crates/foundation/tests/image_links.rs` |
| `setup.sql` | Made-up properties, rooms and regions whose documents have what no copied one has |
| `record.sh`, `recorder/` | Records both from a copy of the Go repository |

`crates/partner-api/tests/content.rs` sends the same calls and compares every byte. The calls with `links` go
to a second server that names images by our own address. Both sides read the
clone of [`../catalogue`](../catalogue/), whose `clone.sh` also loads `setup.sql`. Record again after every
new clone, and record `../catalogue` again after a change to `setup.sql`: some of its calls read every
property there is.

    ./record.sh <copy of the Go repository>   # about 40 s

Two things of the Go service are not compared. Of two cities with the same name and the same number of
hotels it may show either one first; here the one without a country comes last. And when the database
fails while it looks for the property behind one of our own hotel ids, it answers 404; here that is a
500, because the hotel may well exist.
