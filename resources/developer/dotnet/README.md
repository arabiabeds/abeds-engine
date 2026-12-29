# ArabiaBeds.Sdk 1.3.0 — .NET SDK for the ArabiaBeds Partner API

The official .NET client for **version 1 of the ArabiaBeds Partner API** (`/client/v1`): hotel
content, geography, live availability search, quote and booking, booking management, messaging
and booking event notifications.

One client, two transports, one set of DTOs. `AbedsClient` talks **gRPC** by default and falls
back to **REST/JSON** automatically; both return the exact same types from `ArabiaBeds.Sdk.Models`,
so switching transport never changes your code.

* Target framework: `net8.0` (nullable reference types and XML documentation enabled).
* API host: `https://engine.arabiabeds.online` — REST and gRPC (TLS, port 443) on the same host.

## Installation

Add the `ArabiaBeds.Sdk` package, version `1.3.0`, from the package source ArabiaBeds gave you:

```bash
dotnet add package ArabiaBeds.Sdk --version 1.3.0
```

If you received the SDK as source, reference the project instead:

```bash
dotnet add reference path/to/ArabiaBeds.Sdk/ArabiaBeds.Sdk.csproj
```

## Credentials and test mode

Every call is signed with your API key and secret. Keep the secret on your server — never ship it
in a browser or mobile app.

A credential is either **live** or **test**. Test mode is a property of the credential, not of the
request:

* Reads — including search — return **real** content and **real** live availability.
* Quote and create run the full validation, exactly as in live mode, and return a normal success
  payload with `test_mode: true` and `TEST-` ids. No hotel is booked and nothing is stored.
* Test bookings are always recorded with the guest name "Test Test". Reading a `TEST-` itinerary
  back returns a deterministic synthetic record, not the hotel you booked.
* `webhooks/simulate` is not available to test keys.

The public sandbox credential is a test key:

| | |
|---|---|
| API key | `abeds_test_pk_7f3c1d29` |
| API secret | `abeds_test_sk_2b9e5a41c6d8` |

## Quickstart: search → quote → book (test mode)

```csharp
using ArabiaBeds.Sdk;
using ArabiaBeds.Sdk.Models;

using var client = new AbedsClient(new AbedsClientOptions
{
    BaseUrl   = "https://engine.arabiabeds.online",
    ApiKey    = "abeds_test_pk_7f3c1d29",       // public sandbox (test-mode) credential
    ApiSecret = "abeds_test_sk_2b9e5a41c6d8",
});

var checkin  = DateTime.UtcNow.Date.AddDays(30).ToString("yyyy-MM-dd");
var checkout = DateTime.UtcNow.Date.AddDays(32).ToString("yyyy-MM-dd");

// 1. Search live availability in Dubai (region 6053839).
var search = await client.Search.SearchByLocationAsync(new AbedsSearchRequest
{
    RegionId  = "6053839",
    Checkin   = checkin,
    Checkout  = checkout,
    Occupancy = 2,                              // adults per room
    // ChildrenAges = new List<int> { 7 },      // optional: ages of the children in every room
    Limit     = 10,
    // Currency is optional: leave it null to price in your account's default currency.
});

var hotel = search.Properties.First(p => p.Rooms.Count > 0);
var room  = hotel.Rooms[0];
var rate  = room.Rates[0];
Console.WriteLine($"{hotel.Name} / {room.Name}: {rate.TotalRate:0.00} {rate.Currency} " +
                  $"({rate.BoardType}, {rate.Refundability})");

// 2. Quote the rate. The rate id is all a quote needs; it is valid for 15 minutes after the search.
var quote = await client.Bookings.QuoteAsync(rate.RateId);
Console.WriteLine($"Locked {quote.TotalRate:0.00} {quote.Currency} " +
                  $"(= {quote.DisplayTotalRate:0.00} {quote.DisplayCurrency}), confirmation: {quote.Confirmation}");

// 3. Book with the one-time prebook token.
var booking = await client.Bookings.CreateAsync(new AbedsCreateBookingRequest
{
    PrebookToken = quote.PrebookToken,
    Guest = new AbedsGuest { FirstName = "Jane", LastName = "Doe", Email = "jane.doe@example.com" },
    SpecialInstructions = "Late arrival",
});
Console.WriteLine($"{booking.Status} itinerary={booking.ItineraryId} booking={booking.BookingId} " +
                  $"test_mode={booking.TestMode}");
```

Every method is `async` and takes an optional `CancellationToken`.

## The booking flow

1. **Search** — `SearchByLocationAsync` (a `RegionId`, a `Geo` circle or a free-text
   `Destination`) or `SearchByPropertyAsync` (`PropertyIds`). Property ids are canonical
   `H##########` ids; they are accepted everywhere a property id is. Each property comes back with
   its rooms, and each room with its bookable rates; search always returns the best rate per room.
   Every rate carries an opaque **`RateId`** (32 hex characters), bound to your credential and
   quotable for 15 minutes. `Occupancy` is adults per room; `ChildrenAges` (optional, each 0-17, at
   most 6) gives the ages of the children in every room.
2. **Quote** — `QuoteAsync(rateId)`, optionally with a display `currency`. You may also send the
   stay fields (`PropertyId`, `RoomId`, `Checkin`, `Checkout`, `Occupancy`) in an
   `AbedsQuoteRequest` as a check; if any differs from what the search returned the quote is
   refused with `Conflict` and `Field` naming it.
   * unknown, expired or another credential's rate id → `NotFound` (field `rate_id`) — search again
   * a value that is not a rate id a search issued → `InvalidRequest` (field `rate_id`)
   * a rate whose price or terms changed since the search → `Conflict`
   The quote (a *prebook*: a price and availability check valid for 15 minutes; it does not block
   inventory) returns a one-time **`PrebookToken`** (`HoldToken` is its deprecated alias, same
   value), its expiry, the locked price and `Confirmation`:
   `instant` (the booking will be `CONFIRMED`) or `on_request` (it will be `PENDING` until the hotel
   confirms it).
3. **Book** — `CreateAsync` with the `PrebookToken` and the lead guest — that is all it needs.
   `FirstName`, `LastName` and a valid `Email` are required. `Title` (`MR`/`MRS`/`MS`) and
   `BirthDate` (`YYYY-MM-DD`) are optional; some hotels require them, defaults are applied when they
   are absent, and a rate that cannot be booked without them answers `RuleViolation`. The prebook fixes property, room,
   rate, dates, occupancy and price. The response carries the `ItineraryId` (your handle for every later call)
   and the `BookingId` (`ABD-BKG-…`; `TEST-BKG-…` in test mode).
4. **Manage** — `ListAsync`, `GetAsync`, `UpdateAsync` (guest details, special instructions),
   `GetCancelPenaltiesAsync`, `CancelAsync`, `GetNotificationsAsync` (property notes such as
   check-in instructions), and the messaging thread via `client.Messaging`.

### Cancelling some rooms

A multi-room booking can have some of its rooms cancelled while the rest stay booked (suppliers that
support it; others answer `NotSupported` on REST). Pass the 0-based room indexes; `rooms[]` of the
booking read says which index is which room.

```csharp
// What would cancelling room 1 cost?
var quote = await client.Bookings.GetCancelPenaltiesAsync(itineraryId, new[] { 1 });
// quote.RoomIndexes == [1], quote.Rooms[0].RefundAmount, quote.Rooms[0].IsFreeCancellation ...

// Cancel it; room 0 stays booked.
var result = await client.Bookings.CancelAsync(itineraryId, "Guest request", new[] { 1 });
// result.Status == "CONFIRMED", result.PartiallyCancelled, result.CancelledRoomIndexes == [1],
// result.ActiveRoomCount == 1, result.ActiveTotalAmount, result.Rooms[0].RefundAmount

// Cancel the remaining rooms (no selection): RefundAmount is the cumulative refund of the whole booking,
// and rooms cancelled earlier come back with AlreadyCancelled = true.
var done = await client.Bookings.CancelAsync(itineraryId);
```

The new fields are `null` or empty on a plain whole cancellation, so existing code is unaffected;
`AbedsBooking.Rooms[i].Status` is `"CANCELLED"` for a cancelled room and `AbedsBooking.ActiveTotalAmount`
is what is still booked (`TotalAmount` never changes). Over gRPC the error `details` do not exist, so a
refusal such as `details.reason: "booking_pending_confirmation"` is **not available** there: you get
the status code and the message only; use REST when you must branch on the reason. A custom
`IAbedsTransport` that does not implement the room-selecting methods throws `NotSupportedException` for a
non-empty selection (it never cancels the whole booking instead).

### Prices

* `TotalRate` is the amount charged for the stay, its included taxes inside it. When the supplier
  itemises its taxes and fees, `TaxLines` lists them (`Included` lines are inside `TotalRate`, the
  others are payable at the property, each with its `LocalAmount`/`LocalCurrency` when the supplier
  states one), `TaxesAndFees` is their sum, `DueAtProperty` the part payable at the property and
  `TotalWithTaxes` is `TotalRate + DueAtProperty`. With no lines `TaxesAndFees` is 0 and
  `TotalWithTaxes` equals `TotalRate`. The same fields are on a quote (`AbedsQuote`: the lines its
  price check confirmed, plus `Remarks`) and on a booking (`AbedsBooking.TaxLines`, `DueAtProperty`
  and `Remarks`: what the supplier confirmed at booking), over both REST and gRPC.
* Each tax line's `Name` is the supplier's own identifier. `Type` is ArabiaBeds' tax type that name
  is mapped to (`local_tax`, `taxes_and_fees`, …: an open list, so ignore a value you do not know)
  and `Category` its category (`tax`, `service_fee`, `property_fee`, `resort_fee`, `other`). A
  name not mapped yet has an empty `Type` and `Category` `other`. Prefer `Type` over `Name`: two
  suppliers' different names for one charge share one type.
* `NightlyRate` is `TotalRate` divided by the number of nights.
* Search prices are in the request `Currency`, or your account's default currency (USD unless
  agreed otherwise) when you leave it null. The quote returns `Currency`/`TotalRate` in the
  settlement currency of the booking plus `DisplayTotalRate`/`DisplayCurrency` in the request
  currency.
* Some properties charge local fees at the property; see `GetPropertyAsync(...).Fees`.

### Rates

* `BoardType` is normalised: `RO` room only, `BB` breakfast, `HB` half board, `FB` full board,
  `AI` all inclusive (empty when it could not be classified; `BoardName` keeps the hotel's wording).
* `Refundability` is `refundable`, `non_refundable` or `partially_refundable`. Non-refundable rates
  can be quoted and booked like any other.
* `CancelDeadline` is the first moment cancelling costs money; `CancelPenalties` lists the windows
  (amount, percentage or nights) when they are known at search time.
* Filter with `AbedsSearchFilters.BoardTypes` and `AbedsSearchFilters.Refundability`; the
  response's `Facets.BoardTypes`/`Facets.Refundability` count what the candidate set offers.

### Dates and occupancy

Check-in must be today (UTC) or later; a stay is at most 30 nights. A check-out on or before the
check-in, or a stay over 30 nights, is `InvalidRequest` on `checkout`; a check-in in the past is a
`RuleViolation` (`IsCheckinRule`). Children ages outside 0-17, or more than 6 of them, are
`InvalidRequest` on `children_ages`.

## Progressive search

`client.Search.SearchStreamAsync` runs the same search as `SearchByLocationAsync` /
`SearchByPropertyAsync` (set a location form **or** `PropertyIds`), but yields the result as it is
built: the first supplier's hotels arrive as soon as it answers, and later suppliers are folded in as
further revisions. Over gRPC it is the server stream `SearchService.SearchStream`; over REST (since
1.3.0) it is the Server-Sent Events stream `POST /client/v1/search/by-location/stream` /
`/by-property/stream`. Both carry the same events.

```csharp
var acc = new AbedsSearchStreamAccumulator();
await foreach (var e in client.Search.SearchStreamAsync(request, cancellationToken))
{
    acc.Apply(e);                                   // upsert by property id, remove, reorder
    Render(acc.Properties, $"{acc.SuppliersAnswered}/{acc.SuppliersTotal} suppliers");
}

AbedsSearchResult result = acc.Result!;             // what SearchByLocationAsync would have returned
```

Each event is a complete, self-consistent answer of the server for the offers received so far; it
carries only what changed. The rules:

* **Replace by property id, never merge yourself.** A hotel arrives whole; an event's `Properties`
  replace your copies, `RemovedPropertyIds` delete, and `OrderedPropertyIds` is the full page order.
  `AbedsSearchStreamAccumulator` does exactly this and rejects an event that does not fit
  (`InvalidOperationException`).
* **Prices and content can change between revisions.** A later supplier can undercut an earlier
  one, and the hotel is described by the supplier whose rates make its price, so a hotel's name,
  images and rooms can change too. Do not cache a price from an early revision as final.
* **A rate you showed stays quotable.** Every `rate_id` seen in any revision stays valid for its
  normal 15-minute lifetime, even if a later revision replaced that hotel.
* **Revision numbers may skip** (a slow reader gets fewer, larger events); only their order matters.
  `PartialResults` means suppliers are outstanding until the last event, where it means a supplier failed.
* **The last event has `Complete` set** and carries the `Summary`; `acc.Result` is then the full
  `AbedsSearchResult` (summary plus properties in display order). A stream that throws, or is
  cancelled, did not finish: do not treat `acc.Properties` as a final result.
* Errors are the same `AbedsApiException` types as the unary search (also when they happen mid-stream);
  cancelling the token ends the enumeration with `OperationCanceledException`. `Timeout` bounds the
  whole stream.

**REST and fallback.** Since 1.3.0 the REST transport reads the real stream, so the code above works
unchanged on either transport and yields the same kind of events (1.2.0 ran the ordinary search on REST
and yielded exactly one complete event). On REST a request that fails before the first event throws
the same `AbedsApiException` as the unary search; a failure after it arrives as an `error` event and is
thrown the same way. With
the automatic fallback, a stream that cannot connect over gRPC **before its first event** is run on REST
(and the switch latches, as for any call). A stream that has **already yielded an event** is never
restarted on REST: a later connection failure is thrown as `AbedsTransportUnavailableException`, and you
decide whether to search again.

## Sub-clients

| Property | Methods |
|---|---|
| `client` | `GetHealthAsync`, `GetFxRatesAsync` (always sent over REST) |
| `client.Content` | `ListPropertiesAsync`, `GetPropertyAsync`, `ListRoomsAsync`, `GetStatsAsync` |
| `client.Geography` | `ListRegionsAsync`, `GetRegionAsync`, `AutocompleteAsync` |
| `client.Search` | `SearchByLocationAsync`, `SearchByPropertyAsync`, `SearchStreamAsync` (progressive search) |
| `client.Bookings` | `QuoteAsync`, `CreateAsync`, `ListAsync`, `GetAsync`, `UpdateAsync`, `CancelAsync` (also with `roomIndexes`), `GetCancelPenaltiesAsync` (also with `roomIndexes`), `GetNotificationsAsync` |
| `client.Messaging` | `ListMessagesAsync`, `SendMessageAsync` |
| `client.Webhooks` | `ListNotificationsAsync` |

Notes:

* `ListPropertiesAsync` pages with `Limit`/`Offset`, or — much faster for deep paging over REST —
  with `Cursor` set to the previous page's `NextCursor`.
* `GetPropertyAsync(...).Policies` and `.Fees` are keyed JSON values (`JsonElement`): usually an
  array of strings, sometimes a single string.
* `SendMessageAsync` sends as `GUEST` (the only sender type a partner may use); `Category` defaults
  to `GENERAL`.
* `ListNotificationsAsync` returns the booking events received for your itineraries;
  `RawPayload` is the event as a `JsonElement` and `Headers` maps each header to its values.

## Transports

```csharp
new AbedsClientOptions { Transport = AbedsTransport.Grpc }   // default
new AbedsClientOptions { Transport = AbedsTransport.Rest }   // pure REST/JSON
```

* **gRPC** — `https://engine.arabiabeds.online` (TLS, port 443), seven proto files in package
  `abeds.v1`. The SDK carries them and generates the client at build time; you do not need protoc.
  Override the endpoint with `GrpcEndpoint` only if ArabiaBeds tells you to.
* **REST** — `https://engine.arabiabeds.online/client/v1/...`, snake_case JSON.

### Automatic fallback

With `Transport = Grpc` and `EnableRestFallback = true` (both defaults):

1. Calls go to gRPC.
2. **Only** a connection-level failure (gRPC `UNAVAILABLE`, failed TCP/DNS/TLS connect) falls back;
   the SDK reports those as `AbedsTransportUnavailableException`.
3. The failed call is retried once over REST and the switch is **latched**: later calls go straight
   to REST. `client.HasFallenBackToRest` reports it.
4. Anything the server actually answered — 401, 404, 409, 422, even 500 — is a real API error and is
   **never** retried on the other transport, so a write is never submitted twice.
5. If REST cannot connect either, its exception is what you see.
6. A progressive search (`SearchStreamAsync`) falls back only before its first event; see
   [Progressive search](#progressive-search).

Set `EnableRestFallback = false` for a strictly gRPC client. A corporate proxy that blocks HTTP/2
is the usual reason to choose `Transport = Rest` outright.

## Authentication

```
signature = SHA512(api_key + api_secret + unix_seconds)      // lowercase hex
Authorization: ABEDS apikey=<key>,signature=<hex>,timestamp=<unix_seconds>
```

The server accepts ±300 seconds of clock skew. The SDK signs **every call afresh** (REST header and
gRPC `authorization` metadata alike), so a long-lived client never goes stale — but your machine's
clock must be right (use NTP).

The API also accepts an OAuth 2.0 access token (`POST /client/v1/oauth/token`, then
`Authorization: Bearer <access_token>`). The SDK does not use it and needs nothing from you: signing is
not deprecated. If you call the API without the SDK, either works; see "Access tokens" in the developer
documentation.

```csharp
// Also usable on its own, e.g. for curl scripts:
var header = AbedsSignature.BuildHeader(apiKey, apiSecret);
```

## Error handling

Errors arrive as `{"error":{"code","message","field"?,"details"?}}` and are thrown as
`AbedsApiException` (or a subclass):

```csharp
try
{
    await client.Bookings.QuoteAsync(request);
}
catch (AbedsApiException ex) when (ex.Code == AbedsErrorCode.NotFound)
{
    // the rate id expired (15 minutes after the search) or is unknown: search again
}
catch (AbedsApiException ex) when (ex.Code == AbedsErrorCode.Conflict)
{
    // a stay field you sent does not match the rate (ex.Field), or the price/terms changed
}
catch (AbedsRuleViolationException ex) when (ex.IsCheckinRule)
{
    // check-in is in the past
}
catch (AbedsAuthException ex) when (ex.IsStaleTimestamp)
{
    // your clock is off by more than 300 s; ex.Details["skew_seconds"] says by how much
}
catch (AbedsTransportUnavailableException)
{
    // neither transport could be reached
}
catch (AbedsApiException ex)
{
    Console.WriteLine($"{ex.WireCode} field={ex.Field} http={ex.HttpStatus} grpc={ex.StatusCode}: {ex.Message}");
}
```

| `AbedsErrorCode` | wire `code` | HTTP | Meaning |
|---|---|---|---|
| `InvalidRequest` | `invalid_request` | 400 | Malformed request or value out of range; `Field` names it |
| `Unauthorized` | `unauthorized` | 401 | Missing or wrong credentials, or a stale timestamp (`Field` = `timestamp`) |
| `Forbidden` | `forbidden` | 403 | Not allowed for this credential (e.g. a live-only call with a test key) |
| `NotEntitled` | `not_entitled` | 403 | Your account is not enabled for this part of the API |
| `NotFound` | `not_found` | 404 | Unknown id, or an unknown/expired rate id |
| `Conflict` | `conflict` | 409 | Request conflicts with the current state (stay field mismatch, changed rate) |
| `NotSupported` | `not_supported` | 409 | Feature not supported for this property or rate |
| `RuleViolation` | `rule_violation` | 422 | A business rule was violated (check-in in the past) |
| `RateLimited` | `rate_limited` | 429 | Too many requests; back off and retry |
| `Internal` | `internal` | 500 | Server-side failure; safe to retry reads |
| `Unknown` | — | — | A code this SDK version does not know; treat by `HttpStatus` |

`HttpStatus` is set for REST failures, `StatusCode` for gRPC ones. Over gRPC no field is reported,
and `conflict`/`not_supported` arrive as `FAILED_PRECONDITION`, which the SDK reports as
`RuleViolation`; use REST when you need to tell them apart.

## Versioning

This is version 1 of the ArabiaBeds Partner API (`/client/v1`). Within v1 we only make
backward-compatible changes: new endpoints, new optional request fields, new response fields, new
enum values where documented as open. Your client must ignore response fields it does not know.
Anything that would break an existing integration ships as a new version (`/client/v2`) alongside
v1.

The SDK follows the same rule with semantic versioning: `1.x` releases add members and never remove
or change existing ones, and the DTOs ignore unknown response fields, so an older `1.x` SDK keeps
working as the API grows.
