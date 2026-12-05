# Protocol 7 deploy verdicts

Claim ID `CLAIM-PROTOCOL-7-VERDICT-001`.

The [finalizer](../../casper/src/rust/engine/multi_parent_casper/finalization_runner.rs)
passes the persisted verdict basis to the [deploy lifecycle](../../casper/src/rust/finality/deploy_lifecycle.rs).
On protocol 7 it supplies the [executor](../../casper/src/rust/v6/engine.rs) as the source of execution facts.

1. A successful durable lookup of a completed run at or below the basis is sufficient for `Finalized`.
2. An incomplete run at or below the basis can give `Failed` once the basis height is strictly past the contestability bound.
3. Confirmed absence or a discarded run can give `Expired` once the basis height is strictly past the bound.
4. A missing executor basis, a run above the basis, or an unreadable outcome gives no terminal verdict.
5. Settlement keeps any previously written terminal verdict.

The [contestability rules](../rev-stacks/decisions/FX-17.md#contestability-bounds) define the saturating bound and the unlimited case.
A row needs a recorded valid-after height for the verdict calculation.
Settlement of rejection-only rows and signed reconciliation follow their existing rules.

The claim starts with a resolved floor and uses the first persisted executor outcome for each signature.
It covers the verdict decision and the wiring that supplies the outcome.
The [settlement triggers without a new block](../casper/CONSENSUS_PROTOCOL.md#settlement-without-a-new-block) are a separate liveness requirement.

See the [verification package](../../formal/rocq/protocol7/README.md) for the model, binding checks, and limits.
