# auth

Three separate systems plus retail users. They never accept each other's credentials.

- Partner: `SHA512(key + secret + timestamp)`, ±300 s, one implementation for REST and gRPC. Keys come
  from `API_CLIENTS` and from the portal; the second kind is read again every ten seconds, because
  the Go service issues and disables them too. A key can be limited to a number of requests a minute.
- Portal: `abeds_session` cookie; the account is read on every request.
- Internal: `Bearer abeds_int_…`, scoped, `/internal/v1/**` only.
- Retail: own table, own cookie, principal re-read on every request.

Cookie and password-hash formats are the Go service's, so a cut-over signs nobody out.

Two answers differ from Go on purpose:

- An organization's name in `API_CLIENTS` is looked up, and an unknown one stops the start. Go reads
  the name and then works as organization 1.
- An unknown portal user name takes as long to refuse as a wrong password.
