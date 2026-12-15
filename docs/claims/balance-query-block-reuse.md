# Balance-query block reuse

## Claim

Successful balance queries and other exploratory-deploy callers resolve, read, and decode the selected block body once per request. Deploy-signature verification, state-retention checks, execution limits, and validator restrictions remain in place. Block-hash syntax and block-body availability errors are classified before the exploratory capacity check.

## Scope

The claim covers HTTP balance queries and the other exploratory-deploy callers through [Web API](../../node/src/rust/api/web_api.rs), `BlockAPI::exploratory_deploy`, `resolve_exploratory_target`, `get_block_message`, and `run_exploratory` in [Block API](../../casper/src/rust/api/block_api.rs). It covers latest-finalized targets and explicit targets, including resolvable hash prefixes.

The balance term and parameters enter the existing runtime method against the selected block's post-state. The request keeps one verified body. It does not cache blocks between requests or pin state against pruning. A pruning race can still produce the existing translated error during an [execution attempt](../Glossary.md#execution-attempt).

## Verification

The [verification report](../cbc-evidence/balance-query-block-reuse.md) maps the claim to Rust regressions and source review. It does not claim a new TLA+ or Rocq proof, or discharge the historical deploy-reconciliation claim.
