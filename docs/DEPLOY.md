# Shipping

One image (`Dockerfile`) holds the server and every console command. `docker-compose.yml` runs it on Dokploy, beside the
Go service and against the same database. **Nothing is deployed yet**, and two things have to be there first:

- a backup of `own_portal` that somebody has restored once,
- the service that talks to the suppliers. Without it nothing can be searched or booked here.

The Go service has to be at migration `0103` as well. This one reads the partner keys from the columns it adds, and never
changes the schema itself.

## The image

The program is compiled in `rust:1.100-slim-trixie` and goes into `debian:trixie-slim` together with `resources/`. The
migrations and the proto files are inside the program. `public/` and the React files stay out, because no page uses them.

- It runs as user 10001, listens at 8080 (pages and REST) and 9090 (gRPC), and writes only below `/app/storage`.
- Compiling took 5 minutes, 3.5 GB of memory and 4 GB of disk on eight cores, and a minute and a half after a change.
  Where that is done is not decided yet: on GitHub, or on the server.
- An empty database needs `psql` for the first `migrate`, and the image has none. The live database never is empty.

## Beside the Go service

| | Go service | This one |
| --- | --- | --- |
| Compose file | its own application in Dokploy | another one: two services in one file would restart together |
| Schema | changes it at every start | never touches it. `migrate` is not run on the live database until the Go service is retired, and then only after `baseline:adopt`, once |
| Session log, and photos of hotels once `IMAGE_CDN_MODE` is on (up to 20 GB) | volume `abeds_sessions` | volume `abeds_engine_storage`. Two servers must not write to the same files |
| Database connections | up to 25 | up to 25 more, of the 200 that all projects share |
| Names in Traefik | `abeds-grpc`, `abeds-grpc-svc` | `abeds-engine-grpc`, `abeds-engine-web`. The same name would join both to one service |

Give this service hosts of its own at first, one for the portal and one for the agencies, each as an entry in the Domains
tab with port 8080. Both services work on the same bookings, so our own staff can compare them on the live data before
any customer moves.

## Settings

Everything goes into the Environment tab. `.env.example` explains each variable.

**The same values as in the Go service**, because both read what the other one has written:

| Variable | What happens otherwise |
| --- | --- |
| `SUPPLIER_CREDENTIALS_KEY` | Stored supplier credentials, partner keys and open offers cannot be read |
| `PARTNER_TOKEN_SIGNING_KEY`, `PARTNER_OAUTH`, `PARTNER_TOKEN_TTL` | An access token that a partner got from the other service is refused |
| `SESSION_SECRET` | Everybody has to sign in again when a host moves |
| `PORTAL_USERS`, `ENABLED_MODULES` | A partner gets another answer after the move |
| `MAILGUN_*`, `MAIL_FROM`, `CHANGE_REQUEST_EMAIL`, `PRICE_DISPUTE_EMAIL` | E-mails stay in the log |
| `IMAGE_CDN_MODE`, `IMAGE_CDN_BASE_URL`, `PUBLIC_BASE_URL`, `IMAGE_CDN_SIGNING_KEY` | Links to photos that a partner got from the other service do not open |
| `PAYMENT_GATEWAY` and the keys of the provider | Agencies cannot pay by card. **Not to be switched on in either service yet:** an agency that shares its limit with an API client could go above it |
| `SF_*` | Disputes and tickets never reach our staff |

**Its own:**

| Variable | Value |
| --- | --- |
| `APP_KEY` | `docker run --rm IMAGE key:generate --show` |
| `APP_URL` | The address of the portal. A page is refused at a host that is neither this one, nor below it, nor in one of the two lists |
| `RETAIL_HOST`, `SESSION_LOG_HOST` | The hosts of the retail site and of the session log |
| `PARTNER_HOST` | The host of the portal again, for the gRPC router in the compose file |
| `DATABASE_URL` | A database role of its own that does not own the tables. Behind PgBouncer see [`crates/db`](../crates/db/README.md#connecting) |
| `PARTNER_REQUESTS_PER_MINUTE` | Not set: a partner may send any number, as in the Go service. Later a few times of what the busiest one sends |
| `RUN_RERUN_IMAGE` | This image, for the command that the portal shows for starting a job again |
| `QUEUE_CONNECTION` | `sync`: e-mails leave from this process and are lost when it dies. `database` once the live schema has the two tables of the queue and a second container of the image runs `queue:work` |

**Partner keys** are rows of `own_portal.api_credentials`, and both services read them there. Moving them out of
`API_CLIENTS` is done once, with the Go service: see section 11 of its `docs/DEPLOY-DOKPLOY.md`. `partner-keys:import`
does the same from here, and `--dry-run` shows what it would copy. From then on the table is the only copy of the
partners' secrets, so the backup comes first. While `API_CLIENTS` is still set, the start names in the log the keys
that the table lacks.

A key that is disabled, or a secret that is replaced at once, ends right away in the service whose portal was used. **The
other service still takes it until it reads the table again:** up to 10 seconds here and 30 in the Go service, longer
while it cannot reach the database. After a leak, look at the key in the portal of both: "Not in force yet" beside it
says that the service is still behind.

**Not read here:** `IMAGE_CDN_TRUSTED_PROXIES` of the Go service. The address of a caller is what Traefik and Cloudflare
say, whatever the caller claims, and Cloudflare's networks are in `src/http/caller.rs`. Whoever knows the address of the
server itself can still come past our zone at Cloudflare: Authenticated Origin Pulls, with a certificate of our own,
close that way in Traefik.

## What only one of them may do

These jobs run by themselves. While both services are up, exactly one of them does each, and the setting changes in both
at the same time: first `off` there, then `on` here.

| Job | Here | In the Go service |
| --- | --- | --- |
| Sending booking events to the clients' own servers | `PARTNER_WEBHOOK_DELIVERY` | `PARTNER_WEBHOOK_DELIVERY`, **on** when it is not set |
| Following up open and failed creates and waiting changes, and telling our staff in Salesforce | `BOOKING_RECONCILE` | `BOOKING_RECONCILE`, **on** when it is not set |
| The same for the bookings and card payments of agencies | `BOOKING_RECONCILE` too | runs as long as it has a `RETAIL_HOST`, and needs a switch of its own first: without that host, an operator's cancellation no longer reaches the ledger of the agency |
| Bringing disputes and tickets to Salesforce, and the answers back | `RETAIL_CASES` | runs as long as it has a `RETAIL_HOST` and `SF_*` |

All of them are `off` here unless they are switched on. Exchange rates and the counts of the mapping are refreshed by
both, which does no harm. The matching jobs are started by hand. **Nothing keeps two of them apart**, so look at the list
of runs in the portal before starting one, in either service.

## Moving customers

- **A partner** moves by its API key. [`parity/routing/partners.yml`](../parity/routing/partners.yml) is the rule: put it
  into Traefik's folder of rules with the real host and key. It works at once and without a deploy, for REST and gRPC.
  Taking the key out moves the partner back.
- **The retail site and the portal** move as a whole, by moving their host in the Domains tab from one application to the
  other. Name the host in `RETAIL_HOST` or `APP_URL` here first. The portal shares its host with the partner API, so it
  goes last: whichever partner is still with the Go service moves with it.
- What a customer has searched stays in the memory of the service it was searched in. After a move, in either direction,
  the open searches and quotes of that customer are gone. Bookings are not: both services can show, change and cancel
  what the other one has booked.

`parity/routing/labels.sh` tries all of this with the real Traefik, the compose file and two stand-ins.

Before each move: `parity/go-changes.sh` has to report nothing. It lists what has changed in the Go service since it was
taken over here.

## Checking a deploy

```bash
curl -s https://HOST/health                       # {"db":"up", … "status":"healthy"}
grpcurl HOST:443 list                             # needs gRPC switched on for the zone in Cloudflare
docker logs CONTAINER 2>&1 | grep -E "WARN|ERROR" # what could not be loaded at the start
```

`/metrics` answers an operator who is signed in, or an internal token.

A wrong setting stops the server at its start and is named in the log, such as a signing key that is too short, a
switch that is neither `on` nor `off`, or a missing `SUPPLIER_CREDENTIALS_KEY`. While the server stops, it finishes what is
in progress for up to 20 seconds.

When the database starts again, the server opens new connections and goes on. When its machine vanishes without closing
any, whatever waited for an answer just then is given up: requests after one to five minutes, the work in the background
after ten. By itself such a connection would wait for two hours, for which the framework has no setting.

## Memory

What the server holds grows with the searches of the last minutes, up to these limits:

| What | At most | About |
| --- | --- | --- |
| Offers that can still be quoted, for 15 minutes | `SEARCH_OFFER_REGISTRY_CAPACITY`, 200,000 | 240 MB |
| Searches of the portal, for 10 minutes | 64, and together `SEARCH_KEPT_OFFERS` offers, 500,000 | 600 MB |
| Searches of agents, for 30 minutes | 300, and together as many offers | 600 MB |
| Searches of operators as an agency, for 15 minutes | 128, and together as many offers | 600 MB |
| Hotels of the places searched last | 150,000 | 25 MB |

An offer takes about 1.2 KB, half of it what its supplier wants back for a quote. One that stands in two rows takes its
place once. When a limit is reached, the oldest go before their time: a client searches again, and the server goes on.
What is over is freed within half a minute, and everything else that is kept (quotes, sign-ins, test bookings) is small.
All limits reached at once would be 2 GB. A server that answers 24 searches at a time holds 150 to 230 MB, see
[`parity/search-time`](../parity/search-time/).

## Jobs

The commands are those of the program: `docker run --rm IMAGE list`. A long one gets a container of its own, with the same
settings and network:

```bash
docker run -d --name abeds-engine-match-annotate --network udp-network --env-file PATH/.env IMAGE match:annotate
```

It stands on the list of runs in the portal under Mapping, and stops cleanly with `docker stop`.

The backup of the session log is a daily schedule in Dokploy, and needs a folder outside of the volume:

```bash
/app/abeds-engine session-log:backup DIRECTORY
```

## Tried, and not yet tried

- **The image**, built for ARM and for x86: `parity/routing/image.sh IMAGE` runs it with this compose file behind the real
  Traefik, on an empty database. It starts with nothing but the settings above, signs a user in, answers at both hosts and
  over gRPC, calls others over https and refuses one whose certificate nobody vouches for, keeps its session log in the
  volume, holds about 20 MB of memory then, and stops in time. When the database is
  away for a moment it goes on by itself, and nobody has to sign in again.
- **The program with production settings**, from a folder that has only what the image has: the pages of all three sites
  and every download.
- **The routing** of single partners, as described above.
- **Refusals behind Traefik**: whoever sends long bodies with a wrong key does not end the connections that the requests of
  others come over. For the same reason an unused connection stays open for 120 seconds, longer than Traefik keeps it
  (90): the image sets `SERVER_IDLE_TIMEOUT`.
- **What GitHub does with a push**: everything in `.github/workflows/ci.yml`, in Linux, with exactly the files that a push
  would send.

Nothing has run on Dokploy yet, and nothing has met a real supplier, card provider, Mailgun or Salesforce.
