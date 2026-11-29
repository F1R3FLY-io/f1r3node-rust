# Chain quarantine length

```yaml
claim_id: CLAIM-CHAIN-QUARANTINE-LENGTH-001
status: pending
registered_by: codex-session-chain-quarantine-length
registered_at: 2026-11-29
implementation_baseline: 3cc796622b5e21086d7b30d33818425fa1293458
artifacts:
  - casper/src/rust/rholang/runtime.rs
  - casper/src/rust/casper.rs
  - casper/tests/util/rholang/runtime_manager_test.rs
  - casper/tests/helper/test_node.rs
  - node/src/rust/api/web_api.rs
  - node/tests/epoch_spec.rs
refutation: pending
construction: pending
binding: pending
```

## Scope

[Issue #1111](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1111) concerns the source of the quarantine length returned by the epoch API.
The PoS contract already exposes this value through `getQuarantineLength`.
The change reads that getter at the existing startup adoption point.
The contract source, genesis format, and existing five-value consensus response remain unchanged.

## Required properties

1. Startup reads the quarantine length at the approved block's post-state hash.
2. The adopted shard configuration contains the chain value, even when the local setting differs.
3. A running node returns that adopted value through the epoch API.
   Finalized-block and explicit-block requests use the same source.
4. Missing, repeated, non-integer, or out-of-range query results produce an error.
   Runtime execution errors propagate.
5. Integer conversion preserves every value representable by the existing `i32` configuration field, including zero.
6. Reading parameters does not change the stored chain state or the PoS contract interface.

## Verification

The HTTP regression must fail before the fix and pass afterward.
The runtime tests must read real genesis state and verify adoption over a different local configuration.
Boundary tests must reject malformed query results and values outside the existing integer representation.

This registration precedes implementation.
Formal evidence and independent acceptance are pending.
Passing Rust tests alone does not discharge this claim.

### Rust results

The three HTTP regression tests failed before the production fix because the response used the local quarantine length.
All three pass after the fix.

| Check | Result |
| --- | --- |
| Runtime unit tests, including malformed results and integer bounds | 8 passed |
| Epoch HTTP regressions and existing validator-status regression | 4 passed |
| Real-genesis consensus parameter reads and startup adoption | 5 passed |
| Strict exploratory-query execution failure regression | 1 passed |
| Existing quarantined-stake slashing regression | 1 passed |
| Clippy for `casper` and `node`, all targets, warnings denied | Passed |
| Workspace formatting check | Passed |
| Local links in changed Markdown files and the linked issue URL | Passed |

The tests ran on `nightly-2026-02-09` through the repository test-lock wrapper with one Cargo build job.
These are focused checks, not a full workspace test run or a live multi-node deployment.

### Formal status

The strict CbC discharge check reports no current proof records for `casper/src/rust/casper.rs`.
Its claim set retains `CLAIM-CASPER-BUFFER-001` and adds this claim.
Both claims require current evidence before that check can pass.
The Rust regression results above do not supply the missing refutation, construction, or independent acceptance records.
The implementation and the mandatory proof requirement therefore remain separate review items.
