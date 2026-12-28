# photos goldens

What the photo service of the Go engine answers: `photos.json`, read by `tests/photos.rs`.

| Field | Holds |
| --- | --- |
| `key`, `base` | what the links are signed with and what they start with, both made up |
| `ranges` | who is on the list. Their numbers are those of `visits` |
| `sources` | what the made-up suppliers have under each address: the first bytes of a file and its size, or a status |
| `exchanges` | the requests, one after the other, and the answers |
| `asked` | how often each supplier was asked |
| `visits` | the counters at the end |

A request names the photo it wants (`source`), or has the last two parts of a link as they are (`link`). `peer` is who
opens the connection, which is Traefik in most cases of who asks for what. `THE TAG` stands for the `ETag` that the photo had
before, because each service makes its own.

An address with a letter like ü is sent to its supplier as it is by the Go service, and encoded here, as the standard has
it. The test compares both in the encoded form.

Left out: photos in AVIF and HEIC, which the Go service sends as `application/octet-stream` and this one by their names.

`record.sh` also writes `crates/photos/src/placeholder.png`, the picture for a photo that is not there. It needs no
database and no network.
