# Stack-safe PDA and EPathMap proof kernel

This Rocq development proves the algorithmic obligations shared by the generated Rust machines.

- `compile_run_equivalence` proves that an explicit post-order instruction/value-stack machine equals the mutually recursive fold for every finite typed tree and every algebra. Clone, equality, hashing, ordering, debug formatting, bincode/protobuf encoding, encoded length, clear, and teardown are instances of that theorem.
- `decoder_machine_equivalent_to_recursive_rebuild` instantiates the same machine with the tree-building algebra and proves exact reconstruction.
- `compiled_program_has_one_instruction_per_node` proves linear work and one completion instruction per node.
- `EPathMap.v` proves neutral-empty mode laws, set lattice laws, exact map-value conflict behavior, and the prefix-restriction subset law.
- `EPM1.v` models the actual envelope rather than an opaque suffix: canonical base-128 length fields, the length-framed ACTree03 arena, the ordered count-delimited generated-PDA value table, exact end-of-input checks, mode well-formedness, and ordinal-to-value association. It proves framing round trips, malformed/truncated/trailing rejection, ordinal uniqueness/range, and equality of generated-PDA versus recursive value bodies.
- `formal/verus/epathmap_canonical_worklist.rs` binds the canonical-key implementation shape to machine-checked Rust arithmetic: relative snapshot subranges cannot overflow or escape their enclosing region, and cursor-driven worklist validation is equivalent to recursive validation of the same result sequence. Verus runs with `--no-cheating`.
- `SpatialMatcher.v` instantiates the PDA theorem with the matcher's state-transformer algebra. It proves equivalence to recursive matching for every finite matcher tree and initial `FreeMap`, and separately proves retry/disjunction and negation snapshot isolation, consistent/conflicting binding behavior, and semantic preservation of the singleton PathMap owned-zipper move optimization.

The theorem kernel is schema-parametric. The generated Rust equivalence manifest binds each concrete schema surface to a theorem and an independent recursive-oracle differential. The manifest test is the coverage proof: a new generated traversal cannot remain converted without a theorem/differential row. PathMap still owns the internal ACTree03 byte grammar and parser. `EPM1.v` preserves that arena byte-for-byte and proves the surrounding framing and the association law parametrically over the executable ordinal extractor; PathMap topology parsing remains an executable-library obligation checked by the Rust differential and malformed-input suites.

The development contains no axioms, admitted goals, opaque assumptions, Verus `assume`, or external proof bodies.

## EMatches oracle correspondence

`SpatialMatcherOracle` creates a fresh matcher context and copies its two borrowed inputs.
The generated `Par::clone` uses the existing explicit worklist.
The oracle then calls the existing spatial matcher and returns whether matching succeeds.
Task 10058 requires regression coverage for this composition.
It does not require another clone implementation or a new depth limit.

The [oracle tests](../../../rholang/src/rust/interpreter/matcher/match.rs) contain two controls.
`ematches_deep_stack_256k` builds depth-128 send chains on a 256 KiB thread stack.
It checks matching and mismatching leaves, including normal destruction.
Its expected verdicts come from the existing recursive matcher on depth-eight inputs.
`generated_ematches_oracle_preserves_recursive_verdict_and_call_isolation` compares the actual oracle with that independent matcher.
Its 64 generated cases vary depth zero through twelve and full-width integer leaves.
Each case checks exact, unequal, free-variable, and type patterns across repeated calls.

The [signature substitution property](../../../rholang/src/rust/interpreter/substitute/cost_signature_stack_safety_tests.rs)
is `generated_quote_ematches_preserves_target_and_pattern_scope`.
Its 256 cases vary enclosing depth, environment shift, reference depth, and replacement value.
The property compares the implementation with the existing target substitution oracle.
Independent assertions check each resulting operand.
The target uses the enclosing depth, while the pattern uses one additional binder depth.
References at other depths remain unchanged.
The former native same-depth oracle is not valid for this target scope.

| Formal obligation | Behavior correspondence |
|---|---|
| `compile_run_equivalence`, `pda_fold_equivalent_to_recursive_fold` | The generated traversal manifest retains the Clone correspondence. The deep oracle test checks its concrete composition with matching and destruction. |
| `spatial_match_pda_equivalent_to_recursive_match` | The generated oracle differential and `recursive_oracle_and_pda_agree_on_the_semantic_corpus` compare independent implementations. |
| `failed_disjunct_retries_from_the_original_snapshot`, `successful_disjunct_commits_only_its_own_state` | The existing semantic corpus checks branch snapshots. Repeated oracle calls also check fresh-context isolation. |
| `successful_negation_restores_the_original_snapshot`, `refused_negation_discards_the_child_state` | The existing semantic corpus checks negation and binding isolation. |
| `binding_is_idempotent_for_the_same_value`, `binding_rejects_a_conflicting_value_without_mutation` | The existing semantic corpus and `production_list_pda_matches_the_oracle_across_orderings_duplicates_and_nonlinearity` check repeated and conflicting bindings. |
| `owned_singleton_path_move_preserves_match_semantics` | The existing semantic corpus checks singleton PathMap sets and maps, including key and value mismatches. |
| `SpatialMatcherEquivalence.TypeInvariant`, `NoInstructionUnderflow` | These are safety obligations of the abstract instruction machine. The finite model check covers them. |
| `SpatialMatcherEquivalence.CompletedEquivalent`, `FailedBranchesCarryNoBindings` | The independent matcher differential and branch controls check the corresponding implementation behavior. |
| `MeteredSubstitutionScope.InvScope` | The generated quoted-EMatches property checks the target depth and the additional pattern binder depth. |

DR-131 removed host-work metering. The two older wrapper models remain historical records.
Their invariant classifications are explicit below.

| Historical model invariants | Current meaning |
|---|---|
| `MeteredEMatchesOracle.InvCredit`, `InvChargeOrder`, `InvNoUnreservedClone`, `InvTypedRejection` | These describe the removed host-work contract. They impose no current runtime requirement. |
| `MeteredEMatchesOracle.InvCloneOrder` | This records the old wrapper sequence. It proves neither clone semantics nor stack use. |
| `MeteredEMatchesOracle.InvNoPrematureVerdict` | Only its Boolean-result component corresponds to the current oracle differential. Its charge premise is historical. |
| `MeteredEMatchesOracle.InvBinderDepth` | This preserves a supplied abstract depth. It does not prove the caller's additional pattern binder depth. |
| `MeteredSubstitutionScope.InvAdmittedPrefix`, `InvAppliedPrefix`, `InvOnePending`, `InvCredit`, `InvProjection`, `InvHostOnly`, `InvRejected`, `InvFinished` | These describe historical reservations and their ordered application. Only `InvScope` supplies the scope distinction used by this task. |

The existing proof receipt is `target/verification/merge2-1-9-check-stack-safe-pda-proofs-20261020.log`.
The relevant models and generated Clone code are unchanged from that verified source.
The receipt covers Rocq, Verus, Z3, and the finite TLA+ checks.
The spatial-matcher model explored 478 distinct states.
These models do not prove every concrete Rust field correspondence or native-stack bound.
The independent behavior properties and constrained-stack test supply those focused executable checks.

Run the focused oracle and scope checks from the repository root:

```sh
cargo +nightly-2026-09-03 test --locked -p rholang --lib ematches_ -- --test-threads=1
```

Run the Rholang library and integration tests:

```sh
cargo +nightly-2026-09-03 nextest run --locked -p rholang --lib --tests --test-threads 2 --retries 0 --no-fail-fast
```
