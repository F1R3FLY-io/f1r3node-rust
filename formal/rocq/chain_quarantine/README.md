# Chain quarantine parameter

This area verifies the model for `CLAIM-CHAIN-QUARANTINE-LENGTH-001`.
The [claim](../../../docs/claims/chain-quarantine-length.md) remains pending independent review.

## Scope and assumptions

The model covers startup adoption and successful epoch responses after startup.
The quarantine parameter is immutable in the current PoS contract.
The approved block supplies the state hash for the single consensus-parameter query.

`QueryResult` abstracts the quarantine field after the six-field consensus tuple is classified.
A valid tuple with valid other parameters projects to `Results [Some value]`.
Malformed tuples or fields project to an invalid result; repeated results and execution failures remain errors.
The legacy path for an absent consensus getter is outside successful chain-parameter adoption.
This model does not prove the complete tuple decoder; Rust regressions check that correspondence.
The model uses unbounded integers and checks the complete signed 32-bit range.
Zero and negative values remain valid, as in the existing configuration domain.

The state model assumes the strict exploratory runtime restores the supplied snapshot.
It states the approved-snapshot read and the absence of a modeled state update.
These Rocq properties follow from the definitions of the abstract operations.
The Rust correspondence establishes which snapshot the implementation supplies.
The TLA+ wrong-hash control checks that the modeled hash invariant detects an incorrect selection.
It does not prove the Rholang interpreter, registry, compiler, or storage implementation.
The PoS getter includes the quarantine genesis literal, and the Rust query uses the existing strict runtime path.

The Rocq compiler checks the model, not the Rust executable.
The source correspondence and Rust regressions below are proposed binding evidence.
An independent reviewer must assess this correspondence and the stated assumptions.
This package does not discharge `CLAIM-CASPER-BUFFER-001` or other existing claims.

## Correspondence

| Property | Model theorem | Rust source and binding |
| --- | --- | --- |
| Accept the quarantine field as one signed 32-bit integer | `decode_valid`, `decode_sound`, `decode_overflow`, `decode_bad_count`, `decode_non_integer` | [`RuntimeOps::parse_consensus_parameters`](../../../casper/src/rust/rholang/runtime.rs), and its quarantine-field unit tests; tuple-shape tests are Rust-only evidence, outside these theorems |
| Propagate execution failure | `decode_execution_failure`, `failed_query_has_no_response` | Strict runtime query and [`strict_exploratory_query_propagates_execution_failure`](../../../casper/tests/util/rholang/runtime_manager_test.rs) |
| Adopt the chain value regardless of local configuration | `adoption_ignores_local`, `response_is_chain_value` | [`hash_set_casper`](../../../casper/src/rust/casper.rs) and the real-genesis adoption regression |
| Use the approved state | `approved_state_source` | The post-state argument in `hash_set_casper` and the real-genesis parameter read |
| Preserve the supplied snapshot | `read_preserves_state` | `play_exploratory_par_with_mode` resets the runtime before and after the query |
| Return one value for both request modes | `request_modes_agree` | [`WebApiImpl::get_epoch`](../../../node/src/rust/consensus/casper/api/web_api.rs) and [`epoch_spec`](../../../node/tests/epoch_spec.rs) |
| Preserve zero | `zero_preserved` | Runtime, real-genesis, and HTTP zero regressions |

## Refutation model

The [TLA+ model](../../tlaplus/chain_quarantine/ChainQuarantine.tla) explores 90 initial states and 210 distinct reachable states.
It includes five chain values, three local values, six query classes, and both HTTP request modes.
Those finite instances do not prove the complete integer domain.
The Rocq theorems cover that domain separately.

| Configuration | Expected result |
| --- | --- |
| `MC_ChainQuarantine` | No invariant violation |
| `MC_ChainQuarantine_local_pre_fix` | Exit 12 on `Inv_ChainResponse` |
| `MC_ChainQuarantine_adoption_pre_fix` | Exit 12 on `Inv_Adoption` |
| `MC_ChainQuarantine_invalid_pre_fix` | Exit 12 on `Inv_FailClosed` |
| `MC_ChainQuarantine_state_pre_fix` | Exit 12 on `Inv_StatePreserved` |
| `MC_ChainQuarantine_hash_pre_fix` | Exit 12 on `Inv_ApprovedHash` |

The local-response and adoption controls model the original defect.
The invalid-query, state-update, and wrong-hash controls test the other invariants.
They do not assert that the original Rust had those defects.

## Reproduce

Run the registered TLA+ configurations through the existing PR gate:

```bash
TLA_TOOLS_JAR=/path/to/tla2tools.jar bash scripts/ci/check-tla-invariants.sh --soak-pr
```

Run the construction gate with the repository's Rocq toolchain:

```bash
bash scripts/ci/check-formal-invariants.sh --rocq
```

The gate builds `ChainQuarantine.MainTheorem`, runs the kernel checker, and checks all 14 theorem assumption sets.
The gate rejects `Axiom`, `Admitted`, `Parameter`, and conjecture declarations.

Run the focused Rust bindings through the repository test lock:

```bash
source scripts/lib/test-lock.sh
acquire_test_lock
trap release_test_lock EXIT
cargo test --locked -p casper --lib quarantine_length
cargo test --locked -p casper --lib consensus_parameters_rejects
cargo test --locked -p casper --test mod consensus_parameters_
cargo test --locked -p casper --test mod strict_exploratory_query_propagates_execution_failure
cargo test --locked -p node --test epoch_spec
```
