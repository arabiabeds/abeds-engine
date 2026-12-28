# The OpenAPI document of partners

Our staff can download the whole document from the portal. Everybody else gets the part that is about the partner API,
and the Go service takes it out of the whole one on every request.

`partners.json.gz` is that part of `resources/developer/openapi.json`. The test in
`src/http/handlers/developer/openapi.rs` compares.

Record it with `record.sh <copy of the Go repository>` after `parity/web.sh` has brought a newer document. It needs no
database.
