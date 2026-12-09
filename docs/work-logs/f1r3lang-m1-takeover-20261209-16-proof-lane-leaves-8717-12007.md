> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> Author: the proof lane (a briefed subagent of the takeover session that edits only R/formal/rocq/runtime_grammar). The text is the report of that subagent.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Report received on 2026-12-09. Nothing is committed. The zero-admission target fails on a false positive at HEAD (CarrierProjection.v:375); the main thread repairs it.

Proof lane report (agent `claude-m1-proof-lane`; I continue the predecessor that stopped on the usage limit). Times are copied from `date -u`.

The Rocq build passes and the kernel checker accepts both modules. The zero-admission check fails with exit 2, but only on a file this lane did not touch (`CarrierProjection.v:375`, see build results). Nothing is committed, and every edit is under `R/formal/rocq/runtime_grammar/`.

**Files changed (R = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust)**
- `R/formal/rocq/runtime_grammar/Makefile`: `RuntimeGrammar.HostProfileLifecycle` (line 112) and `RuntimeGrammar.SameCarrierCategoryIdentity` (line 116) are now in `RUNTIME_GRAMMAR_SECURITY_MODULES`. This is the predecessor's edit; I checked it and kept it.
- `R/formal/rocq/runtime_grammar/_CoqProject`: the new theory is listed after `CarrierProjectionBinding.v` (line 164). The file is grouped by topic, not dependency order (`HostProfileLifecycle.v` is at line 171), and `coqdep` orders the build. Kept.
- `R/formal/rocq/runtime_grammar/theories/HostProfileLifecycle.v`: header comment only, 23 lines added at 15-37, none removed.
  - I kept the predecessor's text and fixed two wordings: the codec premise now says the decode returns the same value (`codec_correct`), and the sentence on premises now says exactly which theorems take them.
  - I verified the header's claims against the proofs: only theorem 185 calls the three hypotheses, only theorems 203, 219 and 238 call 185, and no other theory uses any of the four.
- `R/formal/rocq/runtime_grammar/theories/SameCarrierCategoryIdentity.v`: new, 227 lines (the predecessor's draft had 271).
  - I kept its proofs.
  - Fixes: four blank cells in the header table; a refusal premise with three redundant disjuncts; a concrete example that covered only the sibling row.
  - Row exactness is now stated once against a specification (`row_holds`), and preservation is folded into the transport theorem.

**Law table, leaf 8717.** "All 3" means the theorem depends on all three premises (`generated_check_sound` line 141, `authenticate_sound` 146, `codec_check_sound` 155).

| Law | Theorem | Line | Premises |
|---|---|---|---|
| identity | `checked_admission_has_generated_provenance` | 185 | all 3, directly |
| identity | `admission_pins_every_identity_dimension` | 203 | all 3, through 185 |
| identity | `changed_payload_is_refused_even_with_a_recomputed_digest` | 219 | all 3, through 185 (its content needs none) |
| selection | `selected_binding_is_live_and_exact`, `selected_binding_is_the_only_matching_member`, `successful_install_is_atomic_and_unique` | 325, 339, 441 | none |
| duplicates | `duplicate_matching_occurrences_are_refused`, `duplicate_installation_is_refused` | 351, 461 | none |
| version | `stale_profile_version_cannot_be_selected`; stale codec: `changed_codec_or_epoch_prevents_publication` | 657, 643 | none |
| revocation | `revocation_changes_epoch_and_removes_authority`, `reinstalling_identical_content_does_not_revive_old_handles`, `revoked_profile_cannot_be_selected`, `revocation_during_execution_prevents_publication`, `a_revoked_host_blocks_even_a_revalidated_guest`, `revoked_host_cannot_admit_projected_image` | 524, 529, 569, 638, 684, 742 | none |
| codec | `admitted_codec_preserves_withheld_receiver_and_argument_order` | 238 | all 3; `codec_check_sound` is the essential one |
| codec | `every_admitted_generated_boolean_round_trips`, `variables_and_other_host_values_remain_outside_the_fragment`, `admitted_decode_is_injective` | 849, 854, 859 | none |
| no source authority | `installation_cannot_use_admission_as_authority`, `unauthenticated_content_cannot_be_admitted`, `content_identity_cannot_replace_a_seal`, `generated_install_binds_the_exact_admitted_candidate` | 437, 231, 407, 491 | none |

Every law of the acceptance text has a theorem, so I wrote none.

**Theorems of the new theory**
- `category_relation_exact` (80): each of the five rows holds exactly when its specification `row_holds` holds.
- `same_category_relation_exact` (93): the `SameCategory` row holds exactly when the two categories are equal.
- `boundary_decision_exact` (125): `Accept` iff same category and member; `RefuseCarrier` iff same category and not a member; `RefuseCategory` iff the categories differ.
- `member_is_accepted_only_under_its_own_category` (146): a structural member is accepted under a category only if that category constructed it.
- `boundary_decision_is_transport_acceptance` (163): for a binding's input category and carrier, `Accept` holds exactly when `CarrierProjection.transport` succeeds; the output keeps its body and takes the binding's output category.
- Example `bool_and_flag_share_one_carrier_and_stay_distinct` (209): `Bool` (7) and `Flag` (8) of owner 1 both select the one Boolean entry through `source_selection`. The literal true is accepted as `Bool` and refused as `Flag`, as category 7 of owner 2, and as host sort 7. The carrier refuses byte 2.

The theory has no `Hypothesis`, `Axiom`, `Parameter`, `Admitted` or `admit`, and relies on no standard-library axiom. `in_domain` is a section variable, as in `CarrierProjection`. `Print Assumptions` prints "Closed under the global context" three times.

**Build and check results** (from R, memory capped at 25769803776 / 23622320128 bytes, `-j1`, one run at a time; logs in [SCRATCHPAD]/proof-lane-a/)
- **Before the build:** 161 compiled files for 167 listed theories (168 `.v` files, not the 811 the brief mentions); 8 compiled files were missing and 9 stale.
- **Build 1:** 09:59:18 to 10:00:19Z, exit 0, 27 theories compiled, 1 min 1 s, peak 777.4 MB. The kernel check (`rocqchk -silent` over the security list, both modules included) passed. The three dovetail dependencies were already up to date.
- **Build 2**, after the two wording fixes: 10:02:02 to 10:02:39Z, exit 0, 8 theories, 36.8 s, peak 702 MB. The kernel check passed again.
- **Zero-admission target:** 10:02:54 to 10:02:56Z, exit 2. Its only failure is `formal/rocq/runtime_grammar/theories/CarrierProjection.v:375`, `(list nat * ProjectionEvidence) receipt_pair admit.`
  - Here `admit` is the section variable `Variable admit : Candidate -> option Value.` (line 370), and the script's pattern `(?<![A-Za-z0-9_])admit\s*\.` mistakes it for the tactic.
  - That file is unchanged and the line is identical at HEAD (last changed in commit 06b2c028), so the target fails at HEAD too. I did not repair it.
  - The script reports every failure, and neither lane file was flagged. The same scanner run directly on the two lane files passed with exit 0.

**Open points**
1. **Zero-admission false positive.** Someone has to choose the fix: rename the variable in `CarrierProjection.v` or narrow the script's pattern. Until then the target fails at HEAD.
2. **Length of the new theory.** It is 227 lines against the brief's aim of under 200. Cutting the `source_selection` witness (about 20 lines) or the preservation theorem (27 lines) would meet the aim but lose coverage, so I kept both.
3. **Leaf 12007, rest of its acceptance.** Criterion 25086 is not done in this lane: proof sources, dependency hashes, invariant-to-behavior map, implementation-property owners, documentation. The Rust gate test (the public two-category case in `prepared_route_tests/projection.rs`) was not run, because the brief forbids cargo.
4. **Leaf 8717, gaps in the file.** `collision_free_on` (259) is defined but no theorem uses it. The unproved implementation refinements are in scattered comments (lines 9-14, 424, 471, 693, 749, 826) rather than one list. Prerequisite 8709 is still pending.
5. **Theorem 219's premises.** It depends on the three premises only through its proof route; a proof without them exists, which would leave leaf 8719 fewer premises to map. I left it unchanged, because the brief forbids proof changes in that file.

No status was changed on either leaf.
