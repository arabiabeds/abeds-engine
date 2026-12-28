# foundation

Types and rules every other crate shares. No I/O.

- Money is `f64` with the Go service's rounding (half away from zero, same operation order). A move
  to decimals is a separate decision, taken after parity.
- JSON that matches Go's `encoding/json` byte for byte where a contract or a signature depends on
  it: HTML escaping, `omitempty`, sorted map keys, RFC 3339 nano times.
- The error envelope: code, HTTP status, message, field, details.
- Our own signed address for a supplier's image, the same as the Go service's.
- Sealing: AES-256-GCM in today's byte layout, so contexts sealed by Go still open.
