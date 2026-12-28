# Sign-in goldens

What the Go service answers to every kind of credential. Every key, secret and password is synthetic.

| File | Holds |
|---|---|
| `signature.json.gz` | Signed partner requests, right and wrong, over REST and gRPC |
| `config.json.gz` | `API_CLIENTS`, `PORTAL_USERS` and `ENABLED_MODULES`, read or refused |
| `sessions.json.gz`, `passwords.json.gz` | Cookies and password hashes Go wrote |
| `portal.json.gz`, `internal.json.gz` | The answers of the portal's and the internal API's guards |
| `retail_roles.json.gz` | What each retail role may do |

All are read by `crates/auth/tests`. To record again, copy `recorder/` into `internal/auth` of a copy
of the Go repository and run `AUTH_GOLDEN_DIR=… go test ./internal/auth -run TestParityAuth`.
