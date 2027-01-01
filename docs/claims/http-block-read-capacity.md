# Fault tolerance calculations for HTTP block reads

## Claim

For [a block read by hash](../node/api-reference.md#get-apiblockhash), the
full and summary views share two slots per HTTP application state. Only a
live fault tolerance calculation takes a slot. If both slots are in use, the
request returns `503 observer_busy` with `Retry-After: 1`.

The worker holds its slot until the calculation exits. After the HTTP handler
drops the receiver, the next metered step stops the calculation.

## Scope

The [HTTP handler](../../node/src/rust/web/shared_handlers.rs) sets the
[request scope](../../casper/src/rust/api/block_read.rs) inside the blocking
worker. The [Block API](../../casper/src/rust/api/block_api.rs) still checks
the hash and reads the block before it needs a slot. It uses stored fault
tolerance for finalized metadata. Calls outside this scope keep their
existing oracle path.

The [discharge](../Glossary.md#discharge) covers the
[Rust fixtures](../cbc-evidence/http-block-read-capacity.md).
The limit applies to concurrent calculations. It sets no deadline for a
storage read and no limit on the number of HTTP connections.
