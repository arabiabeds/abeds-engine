# auth

Three separate systems plus retail users. They never accept each other's credentials.

- Partner: `SHA512(key + secret + timestamp)`, ±300 s, or an access token from `POST /client/v1/oauth/token`.
  One implementation for REST and gRPC. Keys are in `api_credentials`, with sealed secrets, and are read
  again every ten seconds, because the Go service issues and disables them too. A key can be limited to a
  number of requests a minute.
- Portal: `abeds_session` cookie; the account is read on every request.
- Internal: `Bearer abeds_int_…`, scoped, `/internal/v1/**` only.
- Retail: own table, own cookie, principal re-read on every request.

Cookie and password-hash formats are the Go service's, so a cut-over signs nobody out.

## Access tokens

A token is signed and stored nowhere: it names its key, its end and a fingerprint of the secret it was
bought with. So it ends early in three ways only: its key is disabled, that secret ends, or
`PARTNER_OAUTH=off`. Both services derive the signing key in the same way, and with the same settings each
takes the tokens of the other. A request that names one way to sign in is never tried in the other.

## Partner keys

`partner-keys:import` copies the keys of `API_CLIENTS` into the table: all of them or none, by hand and not at
a start. Nothing else reads that setting. A row whose secret cannot be opened costs one partner. When no row
can be opened, the credentials key of the server is the wrong one, and the keys it had stay.

What a change takes away (a key, an older secret, a module) ends at once on the server that makes it, also when the
table cannot be read again right after. A new or enabled key works only after the supplier rules were read behind it,
because without its client's rule it would be sold every supplier. Until then the answers say `in_force: false`, and so
does the portal. Another server follows with its next reading.

One answer differs from Go on purpose: an unknown portal user name takes as long to refuse as a wrong
password.
