# HTTP deploy lookup

## Claim

For a deploy in a held block, both views of `GET /api/deploy/{deploy_id}` can return the deploy without computing the block's fault tolerance. Summary reads skip the transfer report. Full reads retain the report policy and the distinction between an unavailable report and a report with no transfers.

## Scope

[Block API](../../casper/src/rust/api/block_api.rs) resolves the canonical block or scans recent blocks when the canonical body is unavailable. The HTTP lookup checks DAG membership and selects the processed deploy by its signature bytes. It reads the block's finalized flag separately from the deploy lifecycle. The block timestamp, execution cost and failure flag come from the selected block.

[Web API](../../node/src/rust/api/web_api.rs) only converts the selected deploy for a full response, including its [deploy parameters](../Glossary.md#deploy-parameter). A full read can still replay a block on a report cache miss. The claim excludes that work, block queries and gRPC responses that expose fault tolerance.

## Verification

The [binding evidence](../cbc-evidence/http-deploy-lookup.md) covers the request path and its limits. Consensus and finality rules are outside this change.
