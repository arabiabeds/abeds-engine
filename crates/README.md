# crates/

The engine by domain. **Of the framework a crate uses only what its own work needs:** the database layer, the HTTP
client, in `auth` also the count of requests, and in `booking` and `retail` mail, the queue and the translations. Routing,
sessions and settings are the application's. `foundation`, `supplier`, `matching`, `content`, `search` and `partner-api` do not name the framework at
all, so a breaking release of it does not reach the rules of the search and the matching, or the frozen API.

| Crate | Owns | Go source it replaces |
| --- | --- | --- |
| [`foundation`](foundation/) | ids, money rounding, time, Go-compatible JSON, error envelope, sealing, things kept in memory for their owner | `apierr`, `model`, parts of `db` |
| [`db`](db/) | every `own_portal` statement, transactions, locks | `db` |
| [`auth`](auth/) | partner signature and access token, partner keys, portal session, internal token, retail session | `auth` |
| [`supplier`](supplier/) | what the engine asks of a supplier; the integrations live in a library of their own | the contract of `supplier-integrations-library` |
| [`matching`](matching/) | hotel, room and destination matching | `matching`, `roomlist` |
| [`mapping`](mapping/) | the jobs that find the pairs and what else tells about them, what operators decide (queues, merges, uploaded lists), and the hotel list of a new supplier | `mappingimport`, `imagehash`, `extbuildings`, `extplaces`, `suppliermap`, the matching modes of `cmd/abeds`, mapping handlers in `server` |
| [`search`](search/) | destination, fan-out, offer registry, merge, streaming | `search`, `avail`, `supplieraccess`, `fx`, `icons` |
| [`content`](content/) | what one supplier says about a hotel and its rooms, destination suggestions | `content` |
| [`booking`](booking/) | quote, hold, book, cancel, change, reconcile, partner events, what our operations settle with suppliers | `commerce`, `booking`, `markup`, `incidents`, `pricedisputes` |
| [`payments`](payments/) | card providers behind one interface: Stripe and Checkout.com | `payments` |
| [`photos`](photos/) | the photos of hotels at our own address: who may load them, the folder they are kept in | `imagecdn` |
| [`retail`](retail/) | agencies, pricing chain, ledger, card payments, documents | `retail` |
| [`registry`](registry/) | the suppliers of an organization as our staff looks after them: profiles, accounts, access, terms | supplier handlers in `server` |
| [`salesforce`](salesforce/) | signing in to Salesforce, asking it and adding to it, opening Cases | `go-kit/salesforce` |
| [`sessionlog`](sessionlog/) | session recording, redaction, storage | `sessionlog` |
| [`webhooks`](webhooks/) | a client's subscription and the delivery of its events | `partnerhooks` |
| [`partner-api`](partner-api/) | the frozen v1: REST, SSE and gRPC transports | `grpcapi`, `grpcadapter`, v1 handlers in `server` |

Dependencies point one way: `partner-api` and `retail` → `booking`, `content` → `search` → `supplier`,
`db` → `foundation`. The application uses both, and they do not know each other. A transport never reaches `db` directly.
`booking` and `retail` → `salesforce`, where our staff settles what the engine cannot. `photos` → `webhooks`, whose rule
says which addresses are asked at all.
`mapping` → `db`, `matching` stands beside them: no traveller's request needs it.

What has no crate here: the Go packages that fetch content and geography from suppliers (`ingest`), because that work stays
with the integrations, and the audit of the matching (`cmd/scorecard`), which needs a table of the live database.
