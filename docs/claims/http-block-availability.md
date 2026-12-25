# HTTP block body availability

## Claim

For a full hash, `GET /api/block/{hash}/availability` succeeds only when the node reads a
decodable body and the DAG contains the block. The check is independent of finality.
It does not build block information, enrich transfers or request a report.

## Scope

The [Block API](../../casper/src/rust/api/block_api.rs) uses the existing
`get_block_message` lookup. The [HTTP route](../../node/src/rust/web/web_api_routes.rs)
returns the [documented result](../node/api-reference.md#get-apiblockhashavailability)
for that read. It does not reserve the body for a later request or change
[block validation](../Glossary.md#block-validation).

The public HTTP server lists and serves the operation. The admin server does neither.
The public route sets `Cache-Control: no-store` even when path decoding fails.

The [ledger record](../cbc-evidence/casper-src-rust-api-block-api-rs.md#claim-pr1516-http-block-availability)
for `PR1516-HTTP-BLOCK-AVAILABILITY` covers the [Rust fixtures](../cbc-evidence/http-block-availability.md).
Its [discharge](../Glossary.md#discharge) applies only to those cases.
