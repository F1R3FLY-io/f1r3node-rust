# Balance-query block reuse

## Claim

A balance query reads and decodes the target block body one time. It keeps deploy-signature verification, the state-retention checks, the execution limits, the validator restrictions, and the order of target errors and busy errors.

## Scope

The claim covers HTTP balance queries through [Web API](../../node/src/rust/api/web_api.rs), `BlockAPI::query_state`, `get_block_message`, and `run_exploratory` in [Block API](../../casper/src/rust/api/block_api.rs). It covers latest-finalized and explicit full-hash targets. Resolvable prefixes retain the previous rejection and busy-error precedence.

The balance term and parameters enter the existing runtime method against the selected block's post-state. The request keeps one verified body. It does not cache blocks between requests or pin state against pruning. A pruning race can still produce the existing translated error during an [execution attempt](../Glossary.md#execution-attempt).

## Verification

The [verification report](../cbc-evidence/balance-query-block-reuse.md) maps the claim to Rust regressions and source review. It does not claim a new TLA+ or Rocq proof, or discharge the historical deploy-reconciliation claim.
