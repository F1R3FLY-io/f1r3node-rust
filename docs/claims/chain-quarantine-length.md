# Chain quarantine length

```yaml
claim_id: CLAIM-CHAIN-QUARANTINE-LENGTH-001
status: pending
registered_at: 2026-11-29
implementation_baseline: 3cc796622b5e21086d7b30d33818425fa1293458
artifacts:
  - casper/src/main/resources/PoS.rhox
  - casper/src/rust/rholang/runtime.rs
  - casper/src/rust/chain_parameters.rs
  - casper/src/rust/casper.rs
  - casper/tests/util/rholang/runtime_manager_test.rs
  - casper/tests/helper/test_node.rs
  - node/src/rust/api/web_api.rs
  - node/tests/epoch_spec.rs
  - formal/rocq/chain_quarantine/theories/MainTheorem.v
  - formal/tlaplus/chain_quarantine/ChainQuarantine.tla
refutation: formal/tlaplus/chain_quarantine/MC_ChainQuarantine.cfg
construction: ChainQuarantine.MainTheorem.response_is_chain_value
construction_assumptions: 0
binding: pending
independent_acceptance: pending
```

## Scope

[Issue #1111](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1111) concerns the source of the quarantine length returned by the epoch API.
The PoS contract returns the quarantine length as the `quarantineLength` entry of the `getChainParameters` map.
The node reads all seven chain parameters from one strict query and checks each with `ChainParameters::checked`.
The node has no local setting for these parameters.
The standalone `getQuarantineLength` getter remains available.
This changes the genesis contract: genesis must be regenerated.
A genesis without `getChainParameters` is rejected; there is no fallback.

## Required properties

1. Startup reads the quarantine length at the post-state hash of the node's last finalized block.
2. Consensus uses the chain value. No local setting can replace it.
3. A running node returns the chain value through the epoch API.
   Finalized-block and explicit-block requests use the same source.
4. Missing map entries, repeated results, non-integer values, or out-of-range values produce an error.
   Runtime execution errors propagate.
5. Integer conversion preserves every value representable by the existing `i32` configuration field, including zero.
6. Reading parameters does not change the stored chain state.

## Verification

The HTTP regression must fail before the fix and pass afterward.
The runtime tests must read real genesis state and verify adoption over a different local configuration.
Boundary tests must reject malformed query results and values outside the existing integer representation.

The original registration preceded implementation; this revision records the combined-query contract.
The [formal package](../../formal/rocq/chain_quarantine/README.md) records the model, theorem correspondence, and assumptions.
Independent acceptance is pending.
Passing Rust tests alone does not discharge this claim.

### Rust results

The original implementation recorded the following checks at commit
`2b603d680e963e0bb7694dc3ad55264178482af9`.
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

The added TLA+ model passed its clean configuration with 210 distinct states.
All five negative controls exited with code 12 on their expected invariant.
Rocq 9.1.1 compiled the construction model and its kernel checker accepted the module.
All 14 theorem assumption sets were closed under the global context.
The CI gates now register these models and checks.
These results verify the models under the assumptions in the formal package.
The Rust binding results and independent review remain separate obligations.

### Review follow-up

The prior [verification report](../cbc-evidence/runs/chain-quarantine-1212/report.json)
and [source digests](../cbc-evidence/runs/chain-quarantine-1212/sources.sha256)
identify the follow-up proof package and decoder correction.
The decoder now rejects an integer combined with another Rholang process.
Its new regression failed before that correction and passed afterward.
The formal gate inventory includes the new Rocq sources and detects changes to them.

The strict CbC discharge check still has unresolved claims for `casper/src/rust/casper.rs`.
Its claim set retains `CLAIM-CASPER-BUFFER-001` and adds this claim.
Both claims require current evidence before that check can pass.
This package supplies refutation, construction, and proposed Rust binding evidence for the quarantine claim.
It does not provide independent maintainer acceptance or discharge the older buffer claim.
The implementation and the mandatory proof requirement therefore remain separate review items.

### Combined consensus query

The [verification report](../cbc-evidence/runs/chain-quarantine-1212-single-query/report.json)
and [source digests](../cbc-evidence/runs/chain-quarantine-1212-single-query/sources.sha256)
bind the six-field `getConsensusParameters` contract that `getChainParameters` replaced.
They do not bind the current contract. The binding needs a new evidence run.
The abstract models are unchanged; their projection onto the combined result is documented in the formal package.
Genesis must be regenerated for this contract revision.
