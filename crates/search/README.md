# search

The hot path: place → hotels → suppliers → content → page. A transport calls `SearchService` and
writes its answer; the offers stay here for the quote that follows.

- An offer is kept once, in the pool of its supplier call. The page, a kept search and a quote all read
  that pool; built hotels are never kept.
- A mapping finds the price, never the product: what the customer sees is the winning supplier's
  own content.
- Our content is read after the suppliers have answered, and only for what they offered.
- The last page of a streamed search equals the ordinary answer, because both are made by the same
  function from the same offers.
- Whoever may not see the suppliers gets an answer without them, in one last step. A search without a
  stated audience is a partner's, who sees the least.
- A supplier that fails costs its own offers, and the answer says so. When none answers there is an
  error: an outage must not look like a place without free rooms.

Everything is checked against the Go service, on the recordings in
[`parity/goldens/search`](../../parity/goldens/search/). `tests/pipeline.rs` runs whole searches on
real hotel content and needs the test database. What a search costs in memory is measured by
[`parity/search-memory`](../../parity/search-memory/).

## What the caller must do

- Decide the audience before an operator's search as a client asks for the best rate only.
- Ask for the best rate only for a partner.
- Name the owner of a kept search, and answer its id only to a portal user.
- Load the setup at the start and replace its parts when an operator changes them.
- Limit the time of a whole search. The service limits only each supplier call.
- Run the search inside the application, because it reads the database.
- Give a partner's search the image links when the deployment names images by our own address.

`crates/partner-api` does all of this for partners, and the application loads the setup.
