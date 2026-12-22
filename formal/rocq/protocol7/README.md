# Protocol 7 decision verification

The package covers [deploy verdicts](../../../docs/claims/protocol-7-verdict.md),
[state reads](../../../docs/claims/protocol-7-state-read.md), and
[startup adoption](../../../docs/claims/protocol-7-adoption.md).

## Refutation

[Protocol7.tla](../../tlaplus/protocol7/Protocol7.tla) checks settlement of one signature.
It enumerates all outcome classes, basis availability, and three height relations to a finite bound.
It also covers unlimited contestability.
The height relations represent strictly below, equal to, and strictly above the computed bound.
Every transition keeps a terminal verdict.

State reads use two representative roots to cover equality and inequality.
A third value represents the empty pre-state field of a protocol 7 block.
Adoption checks versions 0, 1, 6, 7, and 8. The Rocq theorem covers all versions.

Two negative controls violate `ValidVerdict` by treating an unreadable row as absence or allowing failure at the bound.
The other controls require a deploy log for a protocol 7 read and allow a legacy fallback for unsupported versions.
One more control reads the pre-state field of a protocol 7 block.

Run the configurations from `formal/tlaplus/protocol7`.

```bash
for config in Protocol7*.cfg; do
    java -jar "$TLA_TOOLS_JAR" -workers 1 -config "$config" Protocol7.tla
done
```

The clean configuration must exit 0. Each negative control must exit 12 with a violation of its configured invariant.

## Construction

[MainTheorem.v](theories/MainTheorem.v) uses unbounded integers for positions, heights, roots, versions, and limits.
`verdict_finalized_exact`, `failed_exact`, and `expiry_exact` prove the terminal conditions.
The remaining verdict theorems cover missing inputs, unreadable outcomes, unlimited contestability, and write-once settlement.
`v7_reads_attested_root` and `v1_log_filter` prove root selection under the validated block contract.
`adoption_exact` proves executor selection for all versions.
`adopted_limits_respect_caps` proves the limits supplied by the two minima.

For protocol 7, the model selects the post-state root for each read, and `v7_reads_attested_root` holds for any pre-state value.

The verdict model receives the computed contestability bound.
Rust tests cover the saturating arithmetic and inclusion height inputs.
The proof assumes that validation has established that the post-state root of a protocol 7 block equals the attested root.
It also assumes that the runtime reads the supplied root.
It also assumes that an approved block and a validated resource policy are available at startup.

The proofs cover the decision functions and treat LMDB, executor history, consensus finality, and the RSpace state reader as trusted inputs.
The bindings below exercise those dependencies through the Rust call paths.

## Rust bindings

| Property | Evidence |
| --- | --- |
| Verdict at the adopted floor | [Lifecycle settlement tests](../../../casper/src/rust/finality/deploy_lifecycle.rs) cover the terminal rules, side-parent carriers, the strict bound, and executor lag. |
| Outcome provenance and durable state | [Executor core](../../../casper/src/rust/v6/core.rs) tests distinguish an unreadable outcome from absence and compare canonical positions. [Store tests](../../../casper/src/rust/v6/store.rs) cover malformed rows and restart. |
| Empty pre-state field | The [structural check](../../../casper/src/rust/v6/validity.rs) tests refuse a protocol 7 block that carries a pre-state hash and require that the post-state hash equals the attested root. The [`pre_state_hash` test](../../../casper/src/rust/util/proto_util.rs) covers the selection of the post-state hash for a block with the v6 body extension. |
| Reads at the attested root | The [Protocol 7 integration test](../../../casper/tests/multi_node/v6_order_then_execute.rs) queries both pre-state and post-state data, a continuation, and the completed deploy verdict. [Protocol 1 controls](../../../casper/tests/api/listening_name_api_test.rs) exercise its existing read path. |
| Approved version and limits | The [startup tests](../../../casper/tests/engine/casper_launch_spec.rs) cover accepted protocol 1 and 7 blocks, the protocol 7 caps, and refusal of protocol 6. |

The [branch verification record](../../../docs/cbc-evidence/protocol-7-pr-1118.md) identifies the inputs and executed checks.
The [record for PR #1376](../../../docs/cbc-evidence/protocol-7-pr-1376.md) covers the change to an empty pre-state field.

## Execution API and restore decisions

The [execution-boundary claim](../../../docs/claims/protocol-7-execution-boundaries.md)
extends this package to exploratory origins, executor anchors, checked roots,
rollback reports, and historical prior selection.

The model uses three representative identities and roots, an unavailable-root
value, and both Boolean values. Four additional negative controls remove stored
origin retention, substitute the approved block for genesis, accept an unchecked
report root, or report a void block as successful. The clean configuration and
all nine negative controls are registered in the
[TLC gate](../../../scripts/ci/check-tla-invariants.sh).

The six additional Rocq theorems cover these decision functions over unbounded
integers. `historical_prior_exact` receives the already computed lifespan bound;
Rust uses its existing saturating addition. These proofs do not establish the
correctness of canonical ordering, record replay, genesis execution, storage,
or seal elaboration. Those are explicit dependencies. They do establish that
the modeled decisions preserve their supplied identities and reject a mismatched
execution root. This is not a proof of the complete network restore algorithm.

The Rust bindings are the nested exploratory regression in
[runtime manager tests](../../../casper/tests/util/rholang/runtime_manager_test.rs),
the separate-runtime restore and native report tests in
[conservation tests](../../../casper/tests/v6/conservation_spec.rs),
the tampered-record tests in
[executor tests](../../../casper/tests/v6/block_executor_spec.rs),
the whole-block rollback report in
[close tests](../../../casper/tests/v6/close_charge_spec.rs), and
the canonical API and restart test in
[engine state tests](../../../casper/tests/multi_node/v6_engine_state.rs).
The [repair evidence](../../../docs/cbc-evidence/protocol-7-execution-repairs.md)
records test results.

## Checkpoint import decisions

[CheckpointImport.tla](../../tlaplus/protocol7/CheckpointImport.tla) models a node
that imports an executor checkpoint from a bounded block window and then follows
the chain. The clean configuration must exit 0. Each control must exit 12:

| Control | Fault | Invariant |
| --- | --- | --- |
| `missing_block_unsafe` | Accepts a window with a missing block | `RepeatExact` |
| `wrong_root_unsafe` | Accepts a root that is not attested | `ExactRoots` |
| `short_window_unsafe` | Accepts a window that is too short for the deploy statuses | `RepeatExact` |
| `order_floor_unsafe` | Keeps the old order floor | `LinearizerNotHeld` |

```bash
for config in CheckpointImport*.cfg; do
    java -jar "$TLA_TOOLS_JAR" -workers 1 -config "$config" CheckpointImport.tla
done
```

`imported_checkpoint_exact` proves that an import yields only the attested root.
`covered_reach_holds_every_earlier_run` proves that an accepted window holds each
height at which a pending deploy could already have run.
`uncovered_reach_misses_a_possible_run` proves that the bound is not stricter than
necessary. The proofs trust the entries that the bootstrap sends and the block
store. The [import tests](../../../casper/tests/v6/conservation_spec.rs) and the
[network tests](../../../casper/tests/engine/state_sync_v7_checkpoint_spec.rs)
bind these decisions to the Rust code.
