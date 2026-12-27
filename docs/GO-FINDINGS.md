# What the rewrite found in the Go service

Every part of the Go service was read and its answers were recorded before the part was written here. This is what looked
wrong on the way. Nothing in the Go repository was changed. The places are those of commit `2ef616b` of 24 December 2026.
Many of these were seen in recorded answers, others were only read in the code. Every row was read again at its place.

Each row stands for itself and can be taken over or left. The last column says how it is in this project. A number leads
to [`SORULAR.md`](SORULAR.md): an `S` is still open for an answer, a `D` says what this project does instead. Where Go and
this project differ on purpose for other reasons, only `SORULAR.md` has it.

When one of these is corrected in Go, `parity/go-changes.sh` shows the commit here, and the recording of that part has to be
made anew.

## First

Money, security, or one bad record that stops the work for everybody.

| No | What happens | Where | Here |
|---|---|---|---|
| G1 | The sign-in pages send people to another site: `/login?next=/\elsewhere.example` passes the check, which only refuses `//`, and a browser reads `/\` like `//`. Let the browser compute the address and compare its origin. | `web/login.js`<br>`web/retail/login.js` | S38, D127 |
| G2 | Stripe's answer to a capture names the card only by its id, and `stripeIntent` expects an object there. The answer cannot be read, so the money is taken and we note that it was not. `Get` asks for the object with `expand[]=payment_method`, `Capture` does not. Read from the code and from Stripe's documentation, not tried against Stripe. | `internal/payments/stripe.go`: `Capture`, `stripeIntent` | S32 |
| G3 | The pass over waiting changes takes the 50 oldest, also those whose hotel has not answered. Fifty of them, and no later one gets its turn: the new stay is confirmed and the old one is never cancelled. | `internal/db/booking_changes.go`: `AwaitingBookingChanges` | S30 |
| G4 | One webhook secret that cannot be opened makes the whole batch fail, so no partner gets anything. | `internal/db/partner_webhooks.go`: `claimDeliveries` | D23 |
| G5 | One hold whose party cannot be read makes the whole batch fail, so the open bookings that were claimed together with it are never followed up. They come back together every time. | `internal/db/unknown_creates.go`: `ClaimUnknownCreates` | fixed here |
| G6 | The first searches of a destination can find no hotels, because the hotels and the pieces of the outline are read in two statements while another request is cutting it. It happened in 14 of 600 searches at once. | `internal/db/search_candidates_geo.go`: `hotelsInDestination`, `buildDestinationParts` | S15 |
| G7 | The sign-in throttle believes any `X-Forwarded-For`, so whoever tries passwords names another address each time. | `internal/auth/throttle.go` | S31 |
| G8 | Without a card provider a cancelled booking that was paid by card is cancelled and the card gets nothing back. Nothing is logged, only the e-mail to the agency says that the card got 0.00. | `internal/retail/cardpay.go`: `refundCardsFrom`<br>`internal/retail/cancel.go`: `recordWholeCancellation` | D43 |

## Partner API and bookings

| No | What happens | Where | Here |
|---|---|---|---|
| G9 | Over gRPC a search, change, cancellation or message opens a new session although the client names one in `x-abeds-session`. The log then says that the session is unknown. | `internal/grpcadapter/session.go`: `logged` | S19 |
| G10 | Over gRPC the answers of create, get and list show the supplier's own rate code, `rate_plan_id`. REST hides it. | `internal/grpcapi/convert.go`<br>`internal/grpcadapter/convert.go` | S22 |
| G11 | When a supplier does not repeat the board in its last confirmation, the rooms of the booking have none. Only the line keeps it. | `internal/commerce/selection.go`: `refreshSelectionTerms` | S23 |
| G12 | A token with spaces around it is not found when it books: it is checked without them and used with them. The change of a booking and the test mode take them off. | `internal/booking/prebook.go`: `resolvePrebookToken`<br>`internal/booking/create.go`: `createLive` | D12 |
| G13 | Asking what the cancellation of a cancelled booking would cost answers 500. | `internal/booking/cancel.go`: `cancelPenaltiesWhole` | S26 |
| G14 | Asking what the cancellation of a room would cost, while the supplier is still at work, answers that nobody knows whether it was cancelled. Nobody cancelled anything. | `internal/booking/cancel_rooms.go` | S26 |
| G15 | When the first of several suppliers has cancelled and the second is not set up any more or has no reference, the answer is a plain error and does not say that a part is gone. | `internal/commerce/service.go`: `cancelLine` | S26 |
| G16 | Of two cancellations of one booking at the same moment the later one can answer 500. | `internal/commerce/service.go`: `Cancel` | D19 |
| G17 | Cancelling a room while the whole booking is being cancelled can answer 404. | `internal/db/room_cancellations.go`: `claimRoomCancelLine` | D31 |
| G18 | Cancelling a room answers 500 when the whole booking is cancelled between the read and the cancellation, or when it lost other rooms before it was cancelled as a whole. | `internal/commerce/room_cancel.go`: `roomSupplier` | D66 |
| G19 | The whole booking can be cancelled while a change of it is running. The guest has cancelled and still ends up with the new booking. A single room is refused. | `internal/booking/cancel.go`<br>`internal/booking/change.go` | S27 |
| G20 | A message to the hotel goes nowhere, and a second later the hotel "answers" that it has noted the request. | `internal/booking/messaging.go` | S29 |
| G21 | The notices of a booking are made up: check-in at 15:00, parking reserved for the guest. Correcting a guest changes our record only, and the answer says that it was updated. | `internal/booking/bookings.go` | S24 |
| G22 | A portal user with the role `viewer` can change and cancel the bookings of every client, and can book. | `internal/server/respond.go`: `bookingCaller` | S25 |
| G23 | A sender name over 128 characters answers 500. | `internal/booking/messaging.go` | D22 |

## Agency site: search, bookings, changes

| No | What happens | Where | Here |
|---|---|---|---|
| G24 | `NaN` is accepted as the default markup. The VAT beside it checks for it. | `internal/retail/settings.go`: `parseMarkup`, `parseVAT` | fixed here |
| G25 | A search without dates uses its default dates and shows empty ones. | `internal/retail/search.go` | D35 |
| G26 | `rateSteps` believes that the platform's search does not convert the amounts of cancellation windows. It does, so an agency that searches in another currency than the supplier's sees no schedule for a rate with such a window. | `internal/retail/cancel_schedule.go`: `rateSteps` | same here |
| G27 | `GET /retail/v1/commissions` with a negative offset and the booking list with a date that cannot be read answer 500. | `internal/retail/http_agencies.go`: `commissions`<br>`internal/db/retail_booking.go`: `ListRetailBookings` | D33, D38 |
| G28 | `%` and `_` in a searched text mean anything instead of themselves. | `internal/db/retail_booking.go`: `ListRetailBookings`<br>`internal/db/retail_offer.go`: `ListRetailOffers` | D39 |
| G29 | A payment under half a cent writes a ledger row of 0.00. | `internal/retail/credit.go`: `payment` | D32 |
| G30 | The answer to a cancellation shows the penalty unrounded, for example `0.10000000000000009`. | `internal/retail/cancel.go` | D42 |
| G31 | When an operator cancels and the agency's side cannot be written, the booking stays `cancelling`. A whole one can be taken over with Retry after 3 minutes. One that lost single rooms and was paid by card has to be corrected by hand. | `internal/retail/platform_cancel.go`: `settle`, `followRooms` | D44 |
| G32 | A booking whose change is waiting for the hotel can be changed again. The guest then has two new bookings, or the old one is never cancelled. For a linked agency the new booking that its API client waits for can be changed, with the same end. | `internal/retail/change.go`: `Change`<br>`internal/retail/api_booking_change.go`: `APIChange` | D49, D64 |
| G33 | That the old booking of a change is to be cancelled (`cancel_replaced_on_confirm`) is written only after the supplier has answered, and not at all when it confirms at once. A crash in between leaves both bookings. | `internal/retail/change.go`: `Change` | D50 |
| G34 | The pass over replacements forgets a change while its new booking is only being cancelled. A cancellation of the old one that fails is only logged. | `internal/retail/change.go`: `SettlePendingReplacements` | D51 |

## Cards

| No | What happens | Where | Here |
|---|---|---|---|
| G35 | A payment session that is `completing` when the server stops is not always looked at again. Before the booking is reserved, or between the end of the booking and the capture or the release of its cards, the card stays blocked or the booking is never charged. | `internal/retail/cardpay.go`: `captureOrRelease`<br>`internal/retail/confirming.go`: `confirmFollowedUp`, `failFollowedUp`<br>`internal/db/retail_payment.go`: `RetailSessionsAwaitingCapture` | D45 |
| G36 | When a booking is confirmed later, it is confirmed first and charged afterwards. A cancellation in between computes its refund before the card was charged. | `internal/retail/confirming.go`<br>`internal/retail/cardpay_capture.go` | D46 |
| G37 | The webhook of the provider keeps the text of a declined card and drops its code, also one that was stored before. | `internal/retail/cardpay_capture.go`: `applyPaymentEvent`<br>`internal/payments/checkout.go`: `VerifyWebhook` | D48 |
| G109 | A payment can end while the provider still answers about one of its cards: the page is closed, or nobody went on for 30 minutes. The hold is then written into a payment that nobody looks at any more, and the customer's card stays blocked until the hold runs out at the provider. Only with a provider that takes a token, as Checkout.com does. Read from the code. | `internal/retail/cardpay_token.go`: `AuthorisePart`<br>`internal/retail/cardpay.go`: `AbortCardPayment`<br>`internal/db/retail_payment.go`: `SetRetailPaymentPartRef` | D151 |
| G110 | Two cards of one payment are given free with the same idempotency key, when the first one was flagged after the check of the bank and the agent gave another. Checkout.com answers a key it knows with its stored answer for 72 hours, so the second card may stay blocked. Its documents do not say whether a key counts for each payment, and it was not tried. | `internal/retail/cardpay_token.go`: `PartState`<br>`internal/retail/cardpay.go`: `releaseParts` | D153 |
| G111 | The hotel sweep goes over its legs again until no pair is left over, but only when the sweep itself has merged something. When the queue that it decides first has merged one of the two hotels, the pair is left for the next sweep. | `internal/matching/settle.go`: `runUntilSettled` | D161 |

## Papers and e-mails

| No | What happens | Where | Here |
|---|---|---|---|
| G38 | One character above U+FFFF in a remark, which most emoji are, makes the voucher answer 500. | `internal/retail/voucher.go`: `RenderVoucher` | D53 |
| G39 | Chinese text is printed as empty boxes, because the font has no such characters, and one is lost at each break of a line. | `internal/retail/voucher.go` | D53 |
| G40 | In the proforma a row at the end of a page puts its amount alone on a further page. A refund of nothing is printed as `-0.00`. | `internal/retail/proforma.go`: `RenderProforma` | D55 |
| G41 | In an offer a room whose text crosses the page has its price far down on the next page, long names run off the sheet, photos are fetched one after the other, and a photo with an `http://` address is never printed. | `internal/retail/offers_pdf.go`: `hotel`, `header`, `fetchOfferImage`<br>`internal/retail/offers_send.go`: `doc` | D68, D69 |
| G42 | The check for a rate that is in the offer already never finds one: it compares the party as text with what the database made of it. | `internal/retail/offers.go`: `lineKey` | D67 |
| G43 | After a change whose new booking is confirmed later the agency is not told that the old one was gone already or could not be cancelled. When the supplier's answer to the new one had been outstanding, it hears nothing at all, not even that it is booked. | `internal/retail/change.go`: `SettlePendingReplacements`<br>`internal/retail/confirming.go`: `confirmFollowedUp` | D56 |
| G44 | E-mails are sent in the background and are lost when the server stops. That includes the ones to suppliers about a change. | `internal/retail/notifier.go`<br>`internal/booking/change_request.go` | S28, S35 |
| G45 | The credit warning and the e-mail with an invoice go twice to one address that the agency and one of its admins write differently. | `internal/db/retail_notify.go`: `RetailAgencyMailbox` | D58 |

## Reports

| No | What happens | Where | Here |
|---|---|---|---|
| G46 | The export of the ledger holds the 500 newest rows and does not say so. | `internal/retail/reports.go` | D59 |
| G47 | The other exports and the period summary stop at 20,000 bookings. | `internal/db/retail_booking.go`: `MaxRetailExportRows` | D60, D61 |

## Disputes, support, Salesforce

| No | What happens | Where | Here |
|---|---|---|---|
| G48 | Two people can open the same dispute at once. | `internal/db/retail_dispute.go`: `CreateRetailDispute` | D73 |
| G49 | A comment over 4,000 bytes can never reach the Case and holds up the ones behind it. | `internal/retail/dispute_sf.go`<br>`internal/retail/dispute_sync.go` | D75 |
| G50 | A claim of less than half a cent is stored as 0.00. | `internal/retail/dispute.go` | D72 |
| G51 | After a crash in the middle of a create the key to look the booking up at the supplier is there and is written into the Case, but the supplier is never asked with it: a lookup wants its own reference. | `internal/commerce/attempts.go`: `hasLookup` | same here |
| G52 | A price dispute is attached to the newest `Booking__c` whose `Code__c` or `Agency_Ref_ID__c` equals the supplier's reference or our itinerary id, whoever the supplier is. Not checked with real data. | `internal/pricedisputes/sf.go` | same here |
| G53 | The support assistant hands the model the messages of internal errors, which tell to look into the server logs. | `internal/retail/support_assistant.go` | D76 |
| G54 | `/support/tickets/N` answers 404 when the page is loaded again. | `internal/server/retail_host.go` | D77 |

## Portal and administration

| No | What happens | Where | Here |
|---|---|---|---|
| G55 | The portal's host hands out files of `web/` that no page asks for, such as `/README.md` and `/package.json`. | `internal/server/handlers_static.go`: `handleRoot` | D125 |
| G56 | The files in the archive of the proto files lie side by side, so their imports `abeds/v1/…` do not resolve. | `internal/server/handlers_static.go`: `handleProtoZip` | D129 |
| G57 | `/dev/sdk/dotnet.zip` and the archive of the proto files say nothing about caching. Cloudflare keeps `.zip` files and would give them to people who are not signed in. | `internal/server/handlers_static.go`: `handleDotnetSDK`, `handleProtoZip` | D128 |
| G58 | Changes under `/internal/v1` and `/portal` are taken with any content type and from any origin, so a page on another of our subdomains can send a POST with the session of an operator. | `internal/server/routes_internal.go`<br>`internal/auth/session.go` | D78 |
| G59 | Creating a portal user in an organization that does not exist, or moving one there, answers 500. | `internal/db/portal_users.go`<br>`internal/server/handlers_portal_users.go` | D96 |
| G60 | Two people who disable or delete the last two accounts at the same moment leave nobody who can sign in: each of the two still counts the account of the other. | `internal/db/portal_users.go`: `UpdatePortalUser`, `DeletePortalUser` | D97 |
| G61 | A developer who moves to another organization keeps a working key of the old one. | `internal/db/portal_users.go`<br>`internal/server/handlers_dev_keys.go` | S42 |
| G62 | Every operator can read the session log of every organization. | `internal/server/sessions.go` | S41 |
| G63 | The export of a session writes large numbers as `1.2e+06` and nested values as `map[…]`. | `internal/server/sessions_export.go`: `writeEntry` | D99 |

## Clients, suppliers, back office

| No | What happens | Where | Here |
|---|---|---|---|
| G64 | A negative or a very large credit limit, and a client's payment under half a cent, answer 500. | `internal/server/handlers_clients.go`<br>`internal/db/clients.go`: `RecordClientPayment` | D82 |
| G65 | The moments of a client are written with `+00` at the end, which some programs cannot read. | `internal/db/clients.go` | D84 |
| G66 | The payments of another organization's client, or of one that does not exist, answer 200 with `"payments": null` instead of 404. | `internal/server/handlers_clients.go`: `handleInternalListClientPayments` | D83 |
| G67 | Switching a supplier to active while it has an enabled profile without credentials makes every later save of an account answer 500 and of a profile 400, also for other suppliers. Deleting a supplier answers 500 then, and it is deleted all the same, because the deletion does not run in the transaction around it. | `internal/db/suppliers_org.go`: `DeleteOrganizationSupplier`<br>`internal/server/handlers_supplier_accounts.go`: `refreshAfterAccountWrite` | D88 |
| G68 | The credentials of a disabled profile are stored even when one of the values is no text, and can never be read again. | `internal/db/supplier_profiles.go`: `SaveSupplierAdapterProfileTx`, `validateAdapterProfile` | D86 |
| G69 | A supplier without a code answers 500 for the list of its accounts and when its profile is enabled, because the missing code is read into a `string`. | `internal/db/supplier_account_bindings.go`: `ListUnboundSupplierSubjects`<br>`internal/db/supplier_profiles.go`: `LoadRuntimeProfiles` | D89 |
| G70 | A hotel confirmation number can be written to the line of any booking, whichever booking the address names. | `internal/db/booking_lines.go`: `UpdateLineHCN` | D91 |
| G71 | Replacing a line that is no longer active answers 500, and a replaced line always has one room. | `internal/db/booking_lines.go`: `ExecuteSafeRebook` | D90, D92 |
| G72 | A confirmation number over 255 characters answers 500, and so does a supplier code that two organizations use. | `internal/server/handlers_backoffice.go`: `handleInternalUpdateBookingHCN`, `handleInternalUpdateLineHCN`<br>`internal/backoffice/service.go`: `resolveSupplier` | D93, D94 |
| G73 | Settling a room whose line is no longer held answers 404. | `internal/booking/room_cancel_settle.go`: `SettleRoomCancellation` | fixed here |
| G74 | An operator of one organization can see and change the bookings of another one. | `internal/backoffice/service.go` | S40 |

## Search and geography

| No | What happens | Where | Here |
|---|---|---|---|
| G75 | A search by a name or a city that more properties have than are examined takes any of them, and which ones can change from one search to the next. Read them in the order of their ids: on 53,719 properties that took 19 ms instead of 3 ms for "suites", and nothing more for rarer and for more common texts. | `internal/db/search_candidates.go`: `candidateWhere` | S16 |
| G76 | A property whose photos are not a list fails the whole search. | `internal/db/search_candidates.go`: `imagesExpr` | S17 |
| G77 | The supplier filter of a program is ignored without a word, although the answer names the suppliers. | `internal/server/handlers_search.go`: `bindSearchTenant` | D102 |
| G78 | A drawn outline with heights answers 500, and so does one of several polygons that names a `crs`. | `internal/ingest/geodetails.go`: `NormalizePolygon`<br>`internal/db/geo.go`: `SaveDestinationGeometryOverride` | D101 |
| G79 | An alias may have 256 bytes, and the message says characters. Arabic ones are refused at half of that. | `internal/server/handlers_geography_admin.go` | D100 |

## Mapping workbench

| No | What happens | Where | Here |
|---|---|---|---|
| G80 | Every decision that is not `accept` is a final rejection, a misspelt one too. Rejecting a proposal that does not exist answers 200. | `internal/server/handlers_mapping.go` | D103 |
| G81 | A merged pair can be turned into a rejected one, and accepting it again replaces the name of who decided. | `internal/db/proposals.go`: `RecordMappingProposalDecision` | D104 |
| G82 | A pair whose hotel is gone counts as accepted although nothing was merged, also with "merge all". | `internal/server/handlers_mapping.go` | D105 |
| G83 | "Merge all" gets stuck behind 200 pairs that cannot be merged, and counts skipped pairs several times. | `internal/server/handlers_mapping.go` | D105 |
| G84 | Detaching one property twice at the same moment can leave an empty hotel. | `internal/db/hotel_detach.go`: `DetachHotelMember` | D106 |
| G85 | An import ignores the `action` column and the hotel code of a room, says ok to destination rows and skips them, does not say which line failed, and announces "merge A into B" although B may be the one that goes. It can be committed twice at the same moment. | `internal/mappingimport/dryrun.go`: `DryRun`<br>`internal/mappingimport/commit.go`: `Commit`<br>`internal/db/importtx.go`: `ResolveCanonicalID`, `MarkImportCommitted` | D106, D108 |
| G86 | A limited room run judges its last hotel by a part of its rooms, and answers 500 when a hotel has a supplier without a code. | `internal/db/proposals.go`: `GetRoomProposalCandidates`<br>`internal/server/handlers_mapping.go`: `handleInternalRunRoomProposals` | D107 |
| G87 | The numbers beside the filters "cluster" and "corroborated" are smaller than their lists, because a pair is counted under one of them only. | `internal/db/proposal_evidence.go`: `HotelQueueFacetCounts` | same here |

## Matching jobs

| No | What happens | Where | Here |
|---|---|---|---|
| G88 | A pair that an operator rejects while a run is at work can still be merged by that run. Nothing keeps two runs apart. | `internal/matching/run.go`: `Run` | D111 |
| G89 | `-match-retire-unrefreshed` with a single pair of suppliers also retires the waiting pairs of all others. | `internal/matching/run.go`: `retireUnrefreshed` | D112 |
| G90 | Which of equally good candidates come first is up to the database: the order ends with the name and the distance. | `internal/db/matching_candidates.go`: `CounterpartHotelCandidates` | D113 |
| G91 | The room matching ends when a page of 5,000 hotels has no rooms at all. | `internal/db/proposals.go`: `RoomProposalCandidatesPage`<br>`internal/matching/room_run.go` | D118 |
| G92 | `-mode tag-rooms` sets the `max_occupancy` of HyperGuest and iOL rooms in `room_tags` to 0. | `internal/roomtag/retag.go`: `TagAllRooms`<br>`internal/db/rooms.go`: `SaveRoomTagsBatch` | D124 |

## Evidence jobs

| No | What happens | Where | Here |
|---|---|---|---|
| G93 | A photo that failed once is never fetched again. | `internal/imagehash/run.go`<br>`internal/db/image_hashes.go` | D140 |
| G94 | After an import of new places, `resolve-places` skips everything it has resolved within twelve months unless `-places-force` is given. | `cmd/abeds/mode_places.go` | D139 |
| G95 | One question that Google refuses stops every new run at the same batch. | `internal/extplaces/google.go`: `SearchIDs`<br>`cmd/abeds/mode_places.go` | same here |
| G96 | A property whose position changes keeps its building until `resolve-buildings` runs after the next import or with `-buildings-force`. | `cmd/abeds/mode_buildings.go` | same here |
| G97 | The `-*-limit` options always take the first properties, so a second run with the same limit never gets further. | `cmd/abeds/mode_hashimages.go`: `propertySelection` | D141 |
| G98 | The "start again" command of a job that reads a file does not mount its folder. | `internal/server/handlers_runs.go`: `rerunCommand` | fixed here |

## map-supplier-file

| No | What happens | Where | Here |
|---|---|---|---|
| G99 | Answers with the labels of an earlier run (`c2`) are applied to a shortlist that has changed meanwhile. | `internal/suppliermap/arbitration.go`: `ReadArbitrationVerdicts` | D144 |
| G100 | The packets of an earlier run stay in the folder. A second `web` numbers its batches anew, so new answers overwrite old ones, and it asks about unclear rows again. | `internal/suppliermap/web.go`: `WriteWebPackets`, `SelectForWeb`<br>`internal/suppliermap/arbitration.go`: `writeBatches` | D145 |
| G101 | A web confirmation with any phone number counts as confirmed by phone (96), although the text says "if the phone agrees". | `internal/suppliermap/web.go`: `ApplyWeb` | D146 |
| G102 | A misspelt verdict changes nothing and is still counted as applied. The confidence can go over 100 when only the model decides and names a number over 125. | `internal/suppliermap/web.go`: `ApplyWeb`<br>`internal/suppliermap/combine.go`: `Combine` | D147 |
| G103 | Hotels without a name are offered as candidates and counted when the rarity of a word is computed. | `internal/suppliermap/match.go`<br>`internal/suppliermap/catalogue.go` | D148 |
| G104 | A cell `NaN` makes `normalize` fail, a position written as `37,942,333` counts as none, and one opening quote too many swallows the lines behind it. | `internal/suppliermap/source.go`: `ParseNumber`, `readCSV` | fixed here, but for the position |
| G105 | A phone number of the open map with dots in it is not read, a member whose supplier has no code breaks the read of the market, and the report on namespaces of an earlier run stays in the workbook when that step is skipped. | `internal/suppliermap/enrich.go`: `ParseOverture`<br>`internal/db/suppliermap.go`: `SupplierMapHotels`<br>`internal/suppliermap/pipeline.go`: `codes` | fixed here |

## Operation and tests

| No | What happens | Where | Here |
|---|---|---|---|
| G106 | `RETAIL_HOST` has a default in the compose file, so emptying it in Dokploy does not switch the agencies' background jobs off. They need a switch of their own before the agency site moves. | `docker-compose.yml` | S37 |
| G107 | `admin.spec.ts` fills the form of the commercial terms (lines 795 to 798) right after it saved the identity, while the page is still being drawn again. On this computer it failed against the Go service itself 5 of 6 times on a wide screen and 4 of 4 on a narrow one. | `e2e/tests/admin.spec.ts` | a test of Go |
| G108 | Kept searches are limited by their number alone: 64 of the portal and 300 of the agencies. One of the portal with 12,000 offers held about 51 MB when measured, so a busy hour can take gigabytes. What is over stays in memory until somebody searches again. | `internal/search/run_cache.go`: `MaxRuns`, `evictExpiredLocked`<br>`internal/retail/search.go`: `maxStoredSearches` | D150 |

## Questions about production

Asked on 26 December 2026. No card provider is live as far as the team's session knows, and the documents name Checkout.com
as the one that is meant for it, so nobody has met G2 and G8 yet. The others only somebody who sees production can answer:

- Does Traefik pass on the caller's address that Cloudflare names (`forwardedHeaders.trustedIPs`)?
- Is `IMAGE_CDN_MODE=rewrite` used?
- Did the jobs for photos, places and buildings already run?
- Does a partner still use the old addresses under `/api/v1/expedia/`?
- Does the API client read `rate_plan_id` of its bookings over gRPC (G10)?
- Does anybody cancel or change bookings with the role `viewer` (G22)?
