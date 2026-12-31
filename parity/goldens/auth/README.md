# Sign-in goldens

What the Go service answers to every kind of credential. Every key, secret and password is synthetic.

| File | Holds |
|---|---|
| `signature.json.gz` | Signed partner requests, right and wrong, over REST and gRPC |
| `tokens.json.gz` | Access tokens, right and wrong, and the `Authorization` headers they come in |
| `reference.json.gz` | The table of partner requests that the Go service freezes for itself, with tokens on and off |
| `oauth.json.gz` | Exchanges at the token endpoint, with their headers |
| `config.json.gz` | `API_CLIENTS`, `PORTAL_USERS` and `ENABLED_MODULES`, read or refused |
| `sessions.json.gz`, `passwords.json.gz` | Cookies and password hashes Go wrote |
| `portal.json.gz`, `internal.json.gz` | The answers of the portal's and the internal API's guards |
| `retail_roles.json.gz` | What each retail role may do |

`tests/partner_sign_in.rs` reads `reference.json.gz` and `oauth.json.gz`, and `crates/auth/tests` the others.

To record again, in a copy of the Go repository:

- copy `recorder/` into `internal/auth` and run `AUTH_GOLDEN_DIR=… go test ./internal/auth -run TestParityAuth`
- copy `token_recorder/` into `internal/server` and run `AUTH_GOLDEN_DIR=… go test ./internal/server -run TestParityOAuth`
- `reference.json.gz` is `internal/server/testdata/partner_auth_reference.json`, packed
