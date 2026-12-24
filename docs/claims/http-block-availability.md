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

See the [Rust fixture evidence](../cbc-evidence/http-block-availability.md).
