# Differences from the Go service

This engine has to answer like `booking-engine`. Where it does not, on purpose, it stands here with the reason. **Whatever is
not listed is a bug here, and whatever is listed is not to be repaired.**

Add a row when you add a difference, in the commit that makes it, and name it in the comparison that would fail otherwise
(see [`TESTING.md`](TESTING.md)). An empty cell says that nothing more is to know. When the Go service is retired this file has
no use any more.

Many of the rows have the same few reasons, so they are said once:

- **The mistake is the caller's.** Go answers `500` to an input that no table takes. Here it is a `400`, `404` or `409` that
  names the field or the reason.
- **An outage is told as one.** Go sometimes answers "not found" or "wrong password" when the database did not answer.
- **What has begun is finished.** The work goes on when the client hangs up.
- **Two at once.** What two people do at the same moment is done once, or one of them is told why not.
- **No half answers.** A file or a page that is not complete says so instead of looking complete.

## Start, settings and commands

| Here | In the Go service | Why |
| --- | --- | --- |
| No start without `SUPPLIER_CREDENTIALS_KEY`, or when the folder of the session log cannot be opened | starts, and fails later | A missing setting is seen in the first minute |
| Webhooks to clients start switched off (`PARTNER_WEBHOOK_DELIVERY=on`) | on unless switched off | Only one of the two services may send them |
| Following up open bookings starts switched off (`BOOKING_RECONCILE=on`) | on unless switched off | The same |
| `partner-keys:import` uses the organization that a record names, and copies nothing when it does not know the name | reads the name, warns and uses organization 1 | No booking for the wrong organization |
| `migrate:fresh` is refused everywhere | has no such command | The framework's deletes the tables of every project in the database |
| `baseline:adopt` marks a database that Go has made, and refuses one that differs by a single migration | does not exist | Has to run once before the first `migrate` |
| The matching jobs are commands (`match:hotels`, `match:destinations`, …) with names of their own for the options | `-mode match …` | The form of the framework. A wrong option is refused before the job starts |
| `match:annotate` is a command of its own | an option of the matching | It decides nothing, and is not mixed up with the job that merges |
| The job that tags rooms by their name (`tag-rooms`) is not here | exists | Tags belong to whoever fetches the rooms. Started by hand it also removes the occupancy of some suppliers' rooms |
| With production settings the portal answers only at `APP_URL` and below it, and `400` to every other host. The partner API and the health address answer at every host | answers at every host | A made-up host cannot turn links to another site |
| The example address `/api/version` of the framework is gone | does not exist | It told everybody which version runs |

## HTTP and connections

| Here | In the Go service | Why |
| --- | --- | --- |
| A broken request line or header gets `400` with an empty text. Headers above 400 KB get `431` | has a text, and takes up to 1 MB | The HTTP library answers before we do |
| What a refused request has not sent yet is read for up to 30 seconds and thrown away. When it does not end, the answer says that the connection closes | reads 256 KB and closes half a second later | Otherwise the next request over that connection from Traefik gets `502` |
| The statement of a client that has gone ends within three seconds | ends at once | The framework only closes the connection |
| Nothing ends a connection whose client never reads its answer | ends after a minute | The framework has no setting for it |
| An answer may take a minute. What asks a supplier or a card provider has 2 to 4 minutes, uploads of mapping lists and accepting all have 5 | every answer has a minute, and the work goes on behind it | An operator sees the result of a long list |
| The address of a caller is what Cloudflare and our own network say. Wrong passwords over IPv6 count for the network (/64). `X-Forwarded-Host` has to name the host of the request, except for the partner API | other rules | One caller counts as one |
| The text after `malformed JSON body:` and after `connection failed:` has other words | | It comes from the library |
| A slash too many at the end of an address does not matter. Of a setting that is written twice in a query the last one counts | `404`; the first one counts | The framework's way. Our pages send neither |

## Partner API

| Here | In the Go service | Why |
| --- | --- | --- |
| A database error while a hotel id is looked up is `500` | `404` | An outage is told as one |
| Spaces around an offer key are always taken away | not when booking, which then finds no offer | No booking is lost to a space |
| A date that cannot be read in the list of bookings is `400` | `500` | The mistake is the caller's |
| The name of whoever writes to a hotel has at most 128 characters, else `400` | `500` | The same |
| In a made-up supplier notice, a confirmation number above 255 characters or a sender above 128 is `400` | `500` | The same |
| The archive of the proto files keeps their folders (`abeds/v1/…`) | puts all into one folder | They import each other by that path |
| Without `PUBLIC_BASE_URL` the example on the keys page has the address of the page | has a fixed address | No live address in a test deployment |
| Downloads for developers are marked private | not marked | Cloudflare keeps `.zip` files for everybody unless it is told not to |

## Search

| Here | In the Go service | Why |
| --- | --- | --- |
| A price for a hotel we did not ask for is skipped | the whole answer of that supplier is thrown away | One wrong row does not cost the other hotels |
| A crash inside a supplier's code fails that one call | ends the whole service | One fault does not touch everybody |
| A database error while a place is looked up fails the search | tries to read the text as something else | No hotels of the wrong place |
| Of two suggested cities with the same name and number of hotels, the one without a country comes last | any order | The same text gives the same list |
| A program with an internal token can ask for some suppliers only | the filter is ignored without a word | No prices that nobody asked for |
| Kept searches are limited by their number and by their offers together (`SEARCH_KEPT_OFFERS`). The oldest goes first, and what is over is freed within half a minute | limited by their number | A large city takes a hundred times the room of a small place |
| Test prices that are kept: when the shelf is full, the one that ends first goes | a tenth goes at random | A test that was just made is not lost |

## Quotes, bookings, changes and cancellations

| Here | In the Go service | Why |
| --- | --- | --- |
| A booking, a change or a cancellation that has begun is finished when the client hangs up | with most suppliers it breaks off | What has begun is finished: the supplier may have done it |
| A confirmation of a price without what is needed to book it is refused | the order is sent anyway | No order that nobody can read |
| A status from a supplier that we do not know is written into the reason of the failure | the reason is empty | Our staff knows what to look for |
| A correction of the guest reads the booking again under a lock | writes back what it read at first | Two at once: none is lost, and a cancelled booking stays as it is |
| When the record of a cancellation price cannot be written, the client gets the price and the log the error | the question fails | A trouble with a record is not the client's |
| Of two cancellations at once, the later one gets "in progress" or the result of the first | sometimes `500` | Two at once |
| A refusal of an online change is kept with what the supplier said | only with the kind of error | Our staff sees why. A partner does not see it |
| The hotel's confirmation number and the state "confirmed" are written together | one after the other | No half record |
| Open bookings are asked about at the same time, each by one server | one after the other | A slow supplier does not hold up the others |
| An open booking without a time for its next question is asked about at once | never | Nothing stays open for ever |
| Cancelling one room while the whole booking is being cancelled says "in progress" | rarely `404` | The booking exists |
| Cancelling one room says why when the booking was cancelled meanwhile, or nothing is left to cancel (`409`) | `500` | The mistake is the caller's |
| A booking takes part in one change at a time, also through the linked agency. The second one is `409` | allowed | The guest would end with two bookings |
| "The old one is cancelled once this is confirmed" is written together with the new booking | after the supplier's answer, and not at all when it is confirmed at once | A server that stops in between leaves no second booking |
| When the old booking cannot be cancelled afterwards, our staff gets a record | only the log knows | Nobody looks at a screen at that moment |
| The name to look for at a supplier comes from its connection, and only the value is written | worked out for each supplier, with the name of its field | Rules of one supplier do not live here |

## Cases and webhooks

| Here | In the Go service | Why |
| --- | --- | --- |
| A webhook secret that cannot be opened holds up its own client only | holds up all clients | One client's trouble is its own |
| Cases name a supplier as the portal does | some names are fixed in the code | A new supplier needs no change here |
| Cases are taken and sent one at a time, every minute | 25 at a time | A server that stops leaves one record waiting for ten minutes |
| A Case that broke off is looked for in the last 90 days, those of agencies too | those of agencies in 30 days | One way for all |

## Retail: agencies, search and bookings

| Here | In the Go service | Why |
| --- | --- | --- |
| Amounts below half a cent are refused: payments of agencies and clients, disputed amounts, invoices | stored as 0.00 | An amount of nothing means nothing |
| A page before the first one of a list is the first page | `500` in one list | The mistake is not worth an error |
| The cookie of a session that is over or broken is taken out of the browser | only when the user may not sign in any more | It is of no use |
| A search without dates answers with the dates it has used | empty dates | The agency sees which nights the prices are for |
| The page of a hotel shows the supplier with the best price in the newest result, also when the hotel fell out of the first 200 | looks at when the hotel was last shown | One rule |
| A date in the list of bookings that cannot be read is `400` | `500` | The mistake is the caller's |
| `%` and `_` in a searched text are ordinary characters, in every list | stand for anything | Who types `a_b` looks for `a_b` |
| A booking whose outcome is not known is looked at every minute | when it is learned, or every 5 minutes | One way. The money is reserved meanwhile |
| The last free moment of a supplier is written in UTC | with the supplier's offset | The same moment, like every other time |
| What a cancellation costs is rounded to cents | sometimes `0.10000000000000009` | The same amount, readable |
| When the money of an operator's cancellation cannot be written, the booking goes back to its state and can be tried again | can stay "cancelling" | On credit nothing was written, so nothing is refunded twice |
| When the new booking of a change is confirmed late and the old one is gone or cannot be cancelled, the agency gets the e-mail about the confirmation | no e-mail | It learns that the booking stands |

## Retail: cards

| Here | In the Go service | Why |
| --- | --- | --- |
| A booking on a card is not cancelled while no card provider is set | is cancelled, and nothing goes back to the card | A late cancellation is better than a lost refund |
| A payment that a stopped server left behind is ended after 10 minutes: charged when there is a booking, given free when there is none | some of them are never looked at again | Either we lose the money, or the card stays held for days |
| When the outcome is learned later, the money is taken first and "confirmed" is written then | the other way round | A cancellation in between would refund what was never taken |
| When a refund went to the card and cannot be written, the booking stays "cancelling" for somebody to settle | goes back to its state | A second cancellation would refund the card twice |
| The code of a declined card is kept when it comes with a notice, too | only the text | Our staff finds the reason in one place |
| Money that is held after the payment was given up is given free at once | is written to the closed payment | The card would stay held for days |
| The request that frees a second card of a payment has a number of its own | both cards share one | The provider answers a known number with its old answer for 72 hours |

## Retail: papers, e-mails, reports and offers

| Here | In the Go service | Why |
| --- | --- | --- |
| PDF files are made by `krilla`. The place and the text of every line are Go's | another library | The framework makes none |
| A character that the font lacks is printed as an empty box | the voucher fails when the hotel's note has one emoji | A guest does not travel without a paper |
| Vouchers, offers and report files are sent with `private, no-store` | partly `no-store` only | They have names of guests |
| An amount at the end of a page moves to the next one with its text. A refund of nothing is `0.00` | the amount can stand alone; `-0.00` | Readable |
| The sum in a Turkish e-mail is called "Toplam", as in the papers | "Tutar" | One number, one name |
| A warning about credit goes once to each address, without spaces around it | twice when agency and administrator share one | |
| A ledger file has all rows | the newest 500, without saying so | No half answers |
| A file of more than 20,000 rows is refused with the advice to take a shorter period. The bookings of a linked API client count too | the first 20,000 | The same |
| The sums of a period come from the database and are never cut | from at most 20,000 bookings in memory | The same, and no memory |
| Only spaces in place of a date mean no date | refused | The framework's way |
| A rate that is in an offer already is not added again, and keeps the agent's price | stands there twice | A customer does not see one room twice |
| The photos of an offer are downloaded at the same time, 15 seconds for all, and made smaller | one after the other, 5 seconds each, in full size | An offer of many hotels stays quick and fits into an e-mail |
| Long names and addresses go on in the next line | run off the paper | Readable |
| A changed line answers with the new time of the offer | with the old one | Screen and record agree |
| The e-mail about an invoice does not leave when that invoice was deleted or replaced meanwhile | leaves | No invoice that does not count |
| An empty address is no recipient of an invoice | is sent to | The provider can refuse the whole e-mail |

## Retail: disputes and support

| Here | In the Go service | Why |
| --- | --- | --- |
| A booking has one open dispute, and nothing is written into a closed one, also when two people try at once | two can be opened | Two at once |
| A picture has to open as one. A request above 8 MB is `413`. Files are kept neither by browsers nor on the way | | Our staff gets no broken files |
| A comment longer than Salesforce takes is sent in parts | is never sent, and holds up those behind it | Our staff reads all of it |
| When the assistant cannot reach something it is told only that | is told to look into the log of the server | Nothing internal reaches an agency |
| A page below `/support/` opens when it is loaded again | `404` | An address can be kept |

## Portal and back office

| Here | In the Go service | Why |
| --- | --- | --- |
| A database error at sign-in is `500` | `401` | Nobody thinks that the password is wrong |
| An unknown name takes as long to refuse as a wrong password | | The answer does not tell which names exist |
| A change has to come from a page of the portal itself, or from a program with a token | | An open session is not used by another page |
| The sign-in page goes on only to pages of the portal | | The same |
| An invoice form above 11 MB is `413` | | Told as what it is |
| The limit of a client cannot be negative, and the answer names the field | `500` | The mistake is the caller's |
| The payments of another organization's client are `404` | an empty list | Like every other page of a client |
| Opening and change times of clients look like all others (`2026-12-25T10:00:00Z`) | end in `+00` | Some programs cannot read that |
| Supplier rules are not read twice at once | can be | A slow old reading does not cover a new rule |
| A value in a supplier's credentials that is no text is refused | is stored, and cannot be read again | No broken record |
| The list of supplier accounts has no state of the connection | has one | No connection is made here |
| The profile of a supplier that is switched off may lack credentials. When both are on, they have to be complete | | Things can be prepared |
| The profile of an active supplier without a code cannot be opened, and says why (`409`) | `500`, and so does its list of accounts | The mistake is in the record |
| Changing a booking line that does not count any more says why (`409`) | `500` | The mistake is the caller's |
| A hotel number is written only to a line of the booking in the address | the booking is not looked at | A wrong link does not change another guest's number |
| A line that replaces another is for as many rooms | always for one | Three rooms do not become one |
| A hotel number, room code, meal or cost that is too long or too large names its field (`400`) | `500` | The mistake is the caller's |
| A supplier code that two organizations have adds no line, and says so (`400`) | `500` | No line at the wrong supplier |
| The back office fails when what stands beside a booking cannot be read | leaves it out | Nobody takes a gap for "there is none" |
| An account for an organization that does not exist is `400` | `500` | The mistake is the caller's |
| The last account that can sign in stays, also when two people remove the last two at once | both can go | Two at once |
| A token's end that has passed or cannot be read names its own field | another field | The right box is marked |
| Large numbers and nested values in a session's text are written as they are read | `1.2e+06`, `map[…]` | People read this file |
| A spelling of a region has up to 256 characters | 256 bytes, half of that in Arabic | The message says characters |
| Height and coordinate system in a drawn outline are ignored | `500` | Drawing programs write them by themselves |
| Only the files that a page loads are served | everything in the folder | Nothing leaves that nobody needs |
| An address that does not exist shows a page, and JSON only to scripts | JSON | A person has mistyped it |
| `/metrics` can be read with a token and has the memory of the process. The counter of cancelled rooms is not there | a portal session only | A collector cannot sign in to a portal |

## Mapping by operators

| Here | In the Go service | Why |
| --- | --- | --- |
| A decision that is misspelt is `400`, and one about a pair that does not exist `404` | whatever is not "accept" rejects for good | A typing error does not part two hotels for ever |
| A decision stays: a merged pair cannot be rejected (`409`), and a second "accept" keeps the first name. Merge and decision are written together | can be written over | A merge cannot be undone, so the record says what happened |
| "Accept all" takes only pairs that can be merged, counts the others once, and takes pairs without a hotel out of the queue | can stop at 200 pairs that cannot be merged, and counts pairs without a hotel | The button does what it says |
| Detaching the same hotel or taking the same list twice at once is done once | can leave an empty hotel behind | Two at once |
| Matching rooms skips a hotel whose rooms were cut off by the limit, and goes on after a supplier without a code | judges by half of the rooms; `500` | No proposal from half of the facts |
| In an uploaded list a room is found by its hotel's code too, only `link` is an action, regions are taken over, and a mistake names its line | looks at neither, and says "fine" to regions without doing them | What the list says happens |
| A list saved by Excel is read as it is | the mark at its start and empty lines are in the way | Operators work in Excel |
| A hotel with only a latitude or only a longitude has no position | is drawn in the wrong place | |
| Only a run that writes nothing is called a dry run | also one that fills the queue | A job that fills the queue is not taken for a trial |

## Matching jobs

| Here | In the Go service | Why |
| --- | --- | --- |
| A run respects what an operator decides while it works | uses the list it read hours ago | A merge cannot be undone |
| `--retire` takes only pairs of the suppliers that this run has looked at out of the queue, and cannot be used with a limit | those of other suppliers too | Who did not look cannot say that it is gone |
| Of candidates that are equally good the one with the lower number comes first | the order of the database | Two runs over the same data agree |
| The evidence of a proposal is written with it, and that of a merge with the merge. Neither this nor "best for each other" can be switched off | both can | An operator sees a reason for every pair |
| Pairs whose hotel is gone leave the queue at the start | at the end | Nobody works on them for hours |
| `--classes` merges only some kinds of evidence. The option "not without this signal" is not here | has both | They did the same |
| The room job goes on when none of the next thousand hotels has a room | takes itself for finished | Hotels without rooms do not hide the others |
| `--no-merge` also leaves rooms alone that one supplier lists several times | folds them | No merge means none |
| The file of a dry run of rooms lists every fold inside one supplier | only their number | What cannot be undone can be read first |
| A merge out of the waiting queue starts a second round, too | only one that the sweep found | A hotel that three suppliers sell becomes one in one run |

## Evidence, and the hotel list of a supplier

| Here | In the Go service | Why |
| --- | --- | --- |
| The jobs for photos, buildings and places have no dry run | can write a file instead | They change no hotel and go on where they stopped |
| PostGIS says in which building a hotel stands. Distances differ by up to 10 cm | code of its own | Less code. The building was the same for all 1,676 hotels |
| After a new export of the map all hotels are looked at again | only with an option | Whoever loads the file wants that |
| A photo that failed once is tried again with `--again` | never | A passing error does not cost a photo for good |
| `--limit` counts only hotels that are looked at for the first time | counts from the start each time | A long job can be done in parts |
| The second number of a photo (`phash`) is not written | written | Nobody reads it |
| The hotel list reads places from the table that `evidence:import-places` fills, with all their names | wants a file of its own, and reads the main name | One download |
| The choices in a question to the assistant have our hotel numbers | c1, c2, … | An old answer cannot mean another hotel |
| A hotel that has its answer is not asked about again, and an answer is not written over | everything is asked again | Every question costs money and time |
| A confirmation from the web is worth 96 when its phone number is ours, and 92 otherwise. An answer that names no hotel does not count | 96 with any phone number | Another number proves nothing |
| A broken file of answers stops the job and is named | is skipped without a word | Nobody would notice |
| A hotel of ours without a name is no choice, and is found only by a supplier's code | is a choice | Nobody can say that it is the same |

## Photos at our own address

| Here | In the Go service | Why |
| --- | --- | --- |
| AVIF and HEIC are sent as what they are | as an unknown file | |
| A photo is written to the disk while it arrives | collected in memory, up to 15 MB | Memory |
| A wrong setting stops the start | switches the photos off and writes to the log | A mistake is seen |
| The version mark (`ETag`) is another one | | A browser downloads each photo once more after the move |

## E-mails through Mailgun

| Here | In the Go service | Why |
| --- | --- | --- |
| The request has a simpler form with the same content. What would be lost, such as a hidden recipient, is an error | | No e-mail leaves incomplete without a word |
