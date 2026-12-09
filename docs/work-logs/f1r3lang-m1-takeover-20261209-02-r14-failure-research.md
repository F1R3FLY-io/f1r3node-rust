> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only design agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of gate G1. The report describes check r14 of 2026-12-07.

# M1 paused campaign: R14 research report (sections A–E)

R14 ran 39 selectors: 2 passed, 1 failed, and 36 never ran because one test file does not compile. Nothing was built or run for this report, so every hypothesis below is unconfirmed. I wrote one scratch file, `[SCRATCHPAD]/untracked-v.txt` (a list of 8 paths).

- **B (hypothesis):** the failing case is the homogeneous Map fixture (key category equals value category). The binder classifier claims its synthetic Map-literal rule before the collection classifier does, and `prepare_synthetic` then refuses the non-`Collection` observation.
- **C (fact, fix is a hypothesis):** the fixture requires two traits and one method that `language!` never emits for generated categories. The smallest fix is in the test file.

## A. R14 definition and results

### Facts

**Definition files** (untracked in the node repo):
- `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/docs/work-logs/m1-source-publication-r14-checks.json` holds two checks; its parsed content is identical to `m1-source-publication-r13-checks.json`.
- `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/docs/work-logs/m1-source-publication-r14-sources.json` pins 340 sources (R13 pinned 337).

**Commands** (run with cwd at the MeTTaIL root):
- Check 1 (task 14792, 3 expected tests): `cargo test --locked -p mettail-grammar-core -p prattail -p mettail-elab -p rholang-codegen -p rholang-runtime -p macros -p ast --no-default-features --features rholang-runtime/rholang-runtime --lib --no-fail-fast -- --exact <3 selectors> --test-threads=1`
- Check 2 (task 14809, 36 expected tests): the same packages and features, then `--lib --test cross_category_prefix_frame --test owned_engine_parity --test collection_category_observations --test authored_declaration_observations --no-fail-fast -- --exact <36 selectors> --test-threads=1`

**Toolchain:** neither command has a `+toolchain` argument, so `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rust-toolchain.toml:6` (`channel = "nightly"`) applies. The installed nightly is rustc `1.100.0-nightly (2e2b193f8 2026-09-02)`, the same compiler as `nightly-2026-09-03`. The dev profile uses Cranelift (`[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/Cargo.toml:104-105`).

**Runner:** `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/target/scratch/m1-source-evidence-batch.py`, with an identical tracked copy at `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/prattail_wpda_runtime/evidence/20261203-stored-source-batch-r1/run-batch.py`.
- Line 25: `assert policy == {'memory.max': str(14 * 1024**3), 'memory.swap.max': '0'}`
- Line 27 sets `CARGO_BUILD_JOBS=1`, `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_PROFILE_TEST_DEBUG=0`, `RUST_TEST_THREADS=1`, `TMPDIR=<root>/target/tmp`, `CARGO_TARGET_DIR=<root>/target`.

**Wrapper:** the R14 launcher line itself is not retained. The R11 launcher at `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/target/scratch/14804-14805-r11-batch/run-command.txt` shows the shape: `systemd-run --user --scope -p MemoryMax=14G -p MemorySwapMax=0 python3 <runner> --root … --checks … --sources … --out … --attempt rust-r11`. `rust-r14-inputs.json` records `memory.max 15032385536` and `memory.swap.max 0`.

**Results** (in `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rewrite_extension/evidence/20261204-complete-source-publication-r1/`):

| Check | Exit | Passed | Failed | Seconds | Log |
|---|---|---|---|---|---|
| 1 | 101 | 2 | 1 | 1213.452 | `rust-r14-check-1.log` (1782 lines) |
| 2 | 101 | 0 | 0 | 16.878 | `rust-r14-check-2.log` (3571 lines) |

- Check 2 ended with 12 compile errors; its last line (3571) is ``error: could not compile `macros` (test "owned_engine_parity") due to 12 previous errors``.
- `rust-r14-check-{1,2}.json` and `rust-r14-summary.json` sit beside the logs; `source_unchanged` is true.
- Both logs are ignored by git (`.gitignore:37`, `*.log`), so they exist only in the working tree.
- No Rust source changed after the R14 inputs were frozen (newest `.rs` mtime 2026-12-07 01:26:38 local; inputs written 01:27).

**History of the failing selector:** it has never passed in a retained run. R9, R10, R11 and R13 stopped at compile errors. R12 check 2 failed it at fixture decode (`source_publication.rs:67`).

**HOL run (task 12079):** `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rewrite_extension/evidence/20261207-hol-capability-oracle-r1/rust-r1-check-1.log` (682 lines) ends during `Compiling macros`. There is no result file.

### The 39 selectors

Check 1:
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install/tests/source_publication/collection_binding.rs`
  - `language_install::tests::source_publication::collection_binding::generated_collection_source_binding_preserves_admitted_row` (:251) — FAILED
  - `…::generated_collection_source_binding_refuses_incomplete_action` (:355) — ok
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install/tests/source_publication.rs`
  - `language_install::tests::source_publication::generated_installed_source_publication_preserves_complete_fields` (:343) — ok

Check 2 (none executed):
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/runtime_source/carrier_tests.rs` — `runtime_source::carrier_tests::`
  - `generated_owned_closed_collection_normalization` (:159)
  - `legacy_semantic_bytes_stay_exact_with_source_wrappers` (:283)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_owned/actions/tests.rs` — `wpda_owned::actions::tests::`
  - `generated_owned_synthesized_role_authority` (:878)
  - `generated_owned_synthesized_first_refusal` (:961)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/collection/assembly.rs` — `wpda_rule_analysis::collection::assembly::tests::`
  - `original_table_fields_and_optional_empty_rows` (:576)
  - `collision_skips_later_labels_but_not_remaining_discovery` (:622)
  - `equal_discovery_retains_first_origin_and_conflict_does_not_mutate` (:663)
  - `selected_repetition_part_is_checked_not_total_part_count` (:705)
  - `first_element_lookup_preserves_absence_duplicates_and_width` (:721)
  - `category_and_rule_widths_are_checked_when_original_cast_is_reached` (:735)
  - `existence_and_delimiter_workers_retain_distinct_original_probe_order` (:756)
  - `declared_map_descriptor_requires_both_original_categories` (:784)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_walker/borrowed_descriptor_tests.rs` — `wpda_walker::borrowed_descriptor_tests::`
  - `owned_descriptor_views_borrow_all_original_fields` (:66)
  - `walker_projects_frame_context_from_owned_storage` (:106)
  - `generated_declared_map_category_positions` (:127)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/collection.rs` — `wpda_rule_analysis::collection::tests::`
  - `collection_clone_waits_for_both_lists_singleton_and_base_element` (:217)
  - `collection_clone_precedes_syntax_refusal_but_pair_resolver_stays_lazy` (:249)
  - `collection_pair_resolver_runs_once_after_clone_and_none_is_success` (:305)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/authored_collection/tests.rs`
  - `wpda_rule_analysis::authored_collection::tests::declaration_identity_and_kind_differ_from_parameter_spelling_and_kind` (:140)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/authored_normalization/synthetic_tests.rs`
  - `wpda_rule_analysis::authored_normalization::synthetic_tests::owned_synthetic_all_six_recipe_families_use_existing_reader_and_preserve_prefix` (:156)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/authored_synthesis/tests.rs`
  - `wpda_rule_analysis::authored_synthesis::tests::authored_synthesis_collection_uses_original_defaults_and_known_none_fallback` (:433)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_owned/semantic_roster/tests.rs` — `wpda_owned::semantic_roster::tests::`
  - `synthetic_collection_roster_preserves_exact_declared_pair` (:744)
  - `generated_source_roster_rejects_role_context_mismatch` (:589)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/schema/stored_layouts_tests.rs` — `schema::stored_layouts_tests::`
  - `generated_source_stored_layouts_preserve_generated_roles` (:405)
  - `generated_source_stored_layouts_reject_changed_declarations` (:484)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/support/owned_synthesis_reuse.rs`
  - `gen::runtime::wpda_codegen::synthetic::tests::owned_synthesis_reuse::owned_synthesis_matches_original_five_collection_kinds` (:163)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/support/declared_map_categories.rs` — `declared_map_categories::`
  - `generated_declared_map_original_parse` (:85)
  - `generated_declared_map_term_operations_use_exact_factors` (:329)
  - `generated_declared_map_keys_preserve_pair_roles` (:392)
  - `generated_declared_map_checked_operations_preserve_refusal` (:444)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/support/owned_cross_category_prefix.rs`
  - `owned_cross_category_prefix::generated_owned_cross_category_lexical_variants` (:358)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/support/owned_engine_parity.rs`
  - `parity::owned_binder_optional_walker_preserves_action_observations` (:1591)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/lib.rs`
  - `expansion_boundary::declared_map_factors_refuse_before_generation` (:747)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/generatability.rs`
  - `gen::generatability::tests::generated_sole_map_dispatch_preserves_pair_fields` (:723)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/ast/tests/collection_category_observations.rs`
  - `original_collection_observation_native_first_argument_is_shallow` (:111)
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/ast/tests/authored_declaration_observations.rs`
  - `declared_collection_kind_and_all_delimiter_fields_remain_separate_from_native_type` (:199)

## B. The failing public construction test

### Facts

**The failure is not an `assert_eq!`.** It is an `unwrap()` on a production refusal. `rust-r14-check-1.log:1770-1771`:

```
panicked at rholang-runtime/src/language_install/tests/source_publication.rs:119:14:
called `Result::unwrap()` on an `Err` value: Parse(Parse(Image("shared WPDA preparation: Source(\"Observation(Source(\\\"synthetic source observation mismatch\\\"))\")")))
```

- Line 119 is the `.unwrap()` on `parse_template` inside `Fixture::source` (`source_publication.rs:102-122`). Installation succeeded; the first parse failed.
- The log holds one panic, no `minimal failing input`, and there is no `collection_binding` regression file. The failing input is not retained.

**The test** (proptest, 64 cases; `collection_binding.rs:251-258`):
- It draws `selector in 0..4`, `width`, `reverse`, `heterogeneous`.
- It builds `fixture_value(kind, map && heterogeneous)`, then calls `parsed_term(&fixture, "a", "Expr")`.
- `fixture_value` (:23-84) gives `Items` the carrier `["map", if heterogeneous {"Name"} else {"Expr"}, "Expr"]` for Map (:28-30).
- Both passing tests use heterogeneous Maps only.

**The two sides of the "equality."** The message has one producer, the `invalid()` closure at `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_owned/actions/provider.rs:513-514`. It is shared by 31 return sites in `prepare_synthetic` (:501-722), so the log cannot say which fired. In the `SyntheticRole::Collection` arm (:554-598):
- One side is the declared carrier (`carrier.kind`, `carrier.key`, `carrier.value`).
- The other side is the rule-analysis observation, which must be `AuthoredActionObservation::Collection { shape, .. }` (:572).
- The arm then compares `shape.element_cat`, `shape.value_cat` and `shape.coll_kind` against the carrier (:575-579).

**Code on the path:**
- Classification order is binder first, then collection: `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/authored_action.rs:235-249` (unmodified).
- `binder_shape` has no gate on the synthetic role: `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/authored_prefix.rs:325-331`.
- The binder classifier's Class-5 exclusion matches only `BinderTypeObservation::Collection { .. }`: `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/binder/rule.rs:233-237` (unmodified).
- Its Map arm continues when key and value names are equal, and returns `Ok(None)` when they differ (`rule.rs:314-323`).
- The uncommitted change at `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/synthetic.rs:517-520` gives every Map literal rule a `SyntheticType::Map` parameter. At HEAD it was `SyntheticType::Collection` for every kind.
- That type reaches the classifier as `BinderTypeObservation::Map` (`[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/authored.rs:295-296`).

**Modified files on the path** (all under `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/`):
- `prattail/src/wpda_owned/actions/provider.rs` (+146 −18)
- `prattail/src/wpda_owned/semantic_roster.rs` (+72 −33)
- `prattail/src/wpda_owned/semantic_keys.rs` (+109 −16)
- `prattail/src/wpda_rule_analysis/synthetic.rs` (+6 −1)
- `prattail/src/wpda_rule_analysis/authored_synthesis.rs` (+35)
- `prattail/src/wpda_rule_analysis/authored_normalization.rs` (+24)
- `prattail/src/wpda_rule_analysis/collection.rs` (+20 −3)
- `prattail/src/wpda_rule_analysis/collection_projection.rs` (+10)
- `grammar-core/src/dynamic.rs` (+18 −1) and `grammar-core/src/runtime_source/view.rs` (+32 −1)
- `rholang-runtime/src/language_install.rs` (+231 −30)
- `rholang-codegen/src/dynamic_reflection.rs` (+553 −130)
- Untracked: both test files, plus `rholang-runtime/src/installed_flt/source_publication.rs` (751 lines) and `rholang-runtime/src/installed_flt/source_publication/payload.rs` (349 lines).

### Hypothesis

The failing case is `selector == 3 && !heterogeneous`, the carrier `map(Expr, Expr)`. The chain:
1. The Map literal rule now carries a Map-typed parameter, so the Class-5 exclusion no longer applies.
2. Key and value names are equal, so the binder classifier accepts the rule and the observation is `Binder`.
3. `prepare_synthetic` refuses at `provider.rs:572-574`. The differing "field" is the observation variant, not a span or a category.

Supporting argument: `synthetic_action_fields` (:537-545) already checks kind, element and value against the collection classifier's shape (`[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_owned/semantic_roster.rs:457-468`). The only new requirement in the arm is therefore the observation variant. Heterogeneous Maps fail `names_equal` and fall through to the collection classifier. List, Bag and Set keep `SyntheticType::Collection`.

**Candidate fixes** (all in `prattail`, which standing rules say needs the owner's explicit permission):
- Skip the binder classifier for payloads with `synthetic_role == Collection` at `authored_action.rs:235`. This is the narrowest.
- Extend the exclusion at `binder/rule.rs:237` to `BinderTypeObservation::Map`. This also reclassifies authored homogeneous-Map rules.
- Keep `SyntheticType::Collection` when value equals key, and relax the two new `value_cat` checks.

**Discriminating experiment:** a fixed case `fixture_value(CollectionKind::Map, false)` followed by one parse should fail with the same message. `(Map, true)`, List, Bag and Set should pass.

**Second hypothesis (why no input was printed):** a plain panic bypasses proptest's `catch_unwind` under the Cranelift build. All 22 `Test failed:` lines in retained logs are `prop_assert`-style, and R12 also shows single panics. A rerun would then not print the input either.

## C. The Map fixture compile errors

### Facts

**Fixture:** `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/support/declared_map_categories.rs` (untracked, 507 lines). It is included by `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/owned_engine_parity.rs:7-8`. The draft handoff says it was never built: `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/target/scratch/14809-map-operation-tests/handoff.json` ("No build, MTL write, or completion claim").

**Every use in the fixture:**
- Imports at :138-141: `CheckedIterativeBinding`, `CheckedIterativeComparison`, `CheckedIterativeHash`, `IterativeBinding`.
- `checked_term<T>` bounds at :295-297.
- Calls inside `checked_term`: `try_copy_iterative` (:301), `try_eq_iterative` (:306), `try_cmp_iterative` (:311), `try_hash_iterative` (:319).
- `checked_term(...)` call sites: :484, :485, :498, :499, :502.
- `close_iterative`, twice on :495.
- `optional.try_copy_iterative` at :504, which compiles.

**The 12 errors** (`rust-r14-check-2.log:3146-3356`):
- E0277 for `Map: CheckedIterativeComparison` and `Map: CheckedIterativeHash` (:484).
- The same pair for `Boxed` at :485, :498, :499, :502 (8 errors).
- E0599 ``no method named `close_iterative` `` for `&Key` and `&Value` (:495), with the help ``there is a method `close_term` with a similar name``.

**Definitions and emission:**
- The traits are defined in `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/runtime/src/`: `checked_binding.rs:228`, `checked_cmp.rs:34`, `checked_hash.rs:52`, `binding.rs:35-41`.
- `IterativeBinding` is implemented only for `Arc<T>` (:43) and `OrdVar` (:476). Nothing under `macros/src` mentions it.
- `CheckedIterativeBinding` is emitted in production: `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/iterative_clone.rs:227, :235, :2385`, staged at `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/mod.rs:433`.
- `CheckedIterativeComparison` is emitted only by `generate_checked_iterative_cmp` (`[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/iterative_cmp.rs:1206, :1221`). Its only callers are lib unit tests (`iterative_cmp_checked_tests.rs:22, :77`; `iterative_hash_checked_tests.rs:229`).
- `CheckedIterativeHash` is emitted only when `emission.admitted()` (`[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/iterative_hash.rs:1635-1638`). The only checked emission is the test fixture at :1958.
- The regenerated output confirms this. `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/target/generated/declaredmapcategories/checked_binding.rs` holds 4 `CheckedIterativeBinding` impls. There is no `close_iterative` anywhere in that directory.

### Hypothesis (smallest fix)

Change the fixture only:
- Drop the comparison and hash bounds (:296-297) and the blocks at :304-322.
- Replace the :495 expected value with something generated types support. `close_term` is not a drop-in.

The property map still claims those oracles (`[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rho_bridge/property-maps/GeneratedMapOperationCategories.json:190-207`). They would need to move to a lib unit test following the existing pattern at `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/support/indexed_scope_consumers.rs:88-93, :110-117`, or the map would need amending.

Emitting both traits from `language!` is a production change for every language. Check 2 failed in 16.9 s, so iterating on the fixture compile is cheap.

## D. Uncommitted MeTTaIL work

### Facts

**Size:** `git diff --shortstat` reports `70 files changed, 2998 insertions(+), 689 deletions(-)`. Nothing is staged. There are 113 untracked entries (169 files).

**Modified, by top-level directory** under `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/`:

| Directory | Files | Added | Removed |
|---|---|---|---|
| `macros/` | 35 | 929 | 310 |
| `prattail/` | 18 | 729 | 84 |
| `rholang-codegen/` | 2 | 556 | 132 |
| `rholang-runtime/` | 4 | 294 | 53 |
| `formal/` | 3 | 227 | 10 |
| `docs/` | 2 | 123 | 4 |
| `languages/` | 1 | 64 | 92 |
| `grammar-core/` | 3 | 51 | 2 |
| `ast/` | 2 | 25 | 2 |

Largest files:
- `rholang-codegen/src/dynamic_reflection.rs` (+553 −130)
- `rholang-runtime/src/language_install.rs` (+231 −30)
- `formal/rocq/rewrite_extension/property-maps/InstalledSourcePublicationResult.json` (+224 −10)
- `prattail/src/wpda_owned/semantic_roster/tests.rs` (+154)
- `prattail/src/wpda_owned/actions/provider.rs` (+146 −18)
- `prattail/src/wpda_owned/semantic_keys.rs` (+109 −16)
- `macros/src/gen/term_ops/iterative_hash.rs` (+91 −30)
- `macros/src/gen/term_ops/iterative_clone.rs` (+84 −61)

**Untracked, by top-level directory:**
- `formal/`: 155 files.
  - `rocq/prattail_wpda_runtime/evidence` 73
  - `rocq/rewrite_extension/evidence` 61
  - `rocq/rho_bridge/evidence` 13
  - property maps 5
  - theories 3
- `rholang-runtime/`: 6 files.
  - `src/installed_flt/source_publication.rs`
  - `src/installed_flt/source_publication/payload.rs`
  - `src/language_install/tests/source_publication.rs`
  - `src/language_install/tests/source_publication/collection_binding.rs`
  - 2 proptest-regression files
- `docs/work-logs/`: 5 files.
  - `2026-12-04-declared-map-value-category.md`
  - `2026-12-05-generated-collection-source-binding.md`
  - `2026-12-05-generated-collection-source-binding-result.md`
  - `2026-12-06-generated-map-operation-categories.md`
  - `2026-12-06-selected-map-sampling-admission.md`
- `rholang-codegen/src/dynamic_reflection/tests/source_tests.rs` (398 lines)
- `macros/tests/support/declared_map_categories.rs`
- `mettail-elab/proptest-regressions/schema/stored_layouts_tests.txt`

**Rocq files:** 8 untracked `.v` files, none under `rewrite_extension`.
- Three theories:
  - `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/prattail_wpda_runtime/theories/DeclaredMapCategoryConnection.v`
  - `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/prattail_wpda_runtime/theories/GeneratedCollectionSourceBinding.v`
  - `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rho_bridge/theories/GeneratedMapOperationCategories.v`
- The other five are two evidence copies and three 2-line `Print Assumptions` probes.
- The theories are wired into the build by uncommitted edits to the two `_CoqProject` files (+2 and +1 lines).
- Counts across all 8: `Admitted.` 0, `admit.` 0, `Axiom ` 0, `Parameter ` 0, `Hypothesis` 0.
- `GeneratedCollectionSourceBinding.v:126-132` has 7 section `Variable`s, all of function or value type.

**Snapshots:** there is no stash and no backup ref for this work; the newest backup or WIP ref dates from 2026-07-15. The branch has no upstream. `Cargo.lock` is ignored (`.gitignore:15`) even though R14 uses `--locked`.

**Scratch at risk:** the runner (mtime 2026-12-04) and `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/target/scratch/m1-five-commit-staging-20261207/` sit under `target/`, which the 14-day age cleaner prunes.

## E. Build entry points

### Facts

**Feature:** `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/Cargo.toml:8-9` has `default = []` and `mettail-frontend = ["dep:mettail-rholang-runtime"]`. Line 20 is the optional path dependency; lines 81-83 are three non-optional MeTTaIL path dependencies.

**Test module:** `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/api/repl_grpc_service.rs:196-198` (`#[cfg(all(test, feature = "mettail-frontend"))] mod prepared_route_tests { mod projection;`). It has 8 tests:
- `configured_route_prepares_once_and_never_reparses_the_source` (:252)
- `unconfigured_route_refuses_before_any_legacy_parse` (:298)
- `finite_public_funding_exhaustion_rolls_back_and_next_request_is_clean` (:427)
- `public_preparation_refusal_preserves_storage_and_next_request_runs` (:504)
- `public_native_lookahead_refuses_forged_owner_without_reply` (:552)
- `actual_regex_application_uses_shared_provider_public_route` (:580), which embeds the demo by `include_str!` at :749-750
- `nonactivated_public_source_routes_fail_closed` (:1085)
- `projection::actual_named_projections_and_reverse_typed_holes_use_public_route` (`[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/api/repl_grpc_service/prepared_route_tests/projection.rs:110`)

**Demo from the CLI:** no script exists. The commands are documented in `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/docs/node/f1r3lang-evaluation.md`:
- Build (:86): `cargo +nightly-2026-09-03 build --locked -p node --features mettail-frontend`
- Eval against a running standalone node (:99-101): `target/debug/node --grpc-host=127.0.0.1 --grpc-port=40402 --grpc-max-recv-message-size=33554432 eval --timeout 10m --language rho ../mettail-module-dev/mettail-rust/rholang-runtime/tests/fixtures/regex_gslt_application.rho`
- Focused test (:239-242): `cargo +nightly-2026-09-03 test --locked -p node --no-default-features --features mettail-frontend --lib rust::api::repl_grpc_service::prepared_route_tests -- --nocapture --test-threads=1`

The fixture is tracked: `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/tests/fixtures/regex_gslt_application.rho` (49,986 bytes).

**Toolchains:**
- Node: `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/rust-toolchain.toml:2`, `channel = "nightly-2026-09-03"`.
- MeTTaIL: floating `nightly` with `rustc-codegen-cranelift-preview` (`rust-toolchain.toml:6-7`).

## Not found

- **R13 or R14 launcher line.** Searched node `target/scratch/` and `docs/work-logs/`.
- **A recorded R14 root-cause diagnosis.** Searched `m1-progress-20261130-continuation.json`, `m1-status-20261208-current.txt` and `.json`, and `m1-systemic-retrospective-20261208-findings.json`. The progress file's `resume_from` says "Recover the two bounded R14 root-cause diagnoses."
- **The failing proptest input.** See section B.
- **A demo script.** Searched node `scripts/` and `Justfile` (no `mettail`, `f1r3lang` or `regex_gslt` match) and found no `run.sh` outside `target/`. The `run.sh` named in the work logs is `target/scratch/14780-14784-shared-batch/run.sh`, another task's batch script. MeTTaIL's `scripts/verify-inline-ddl-demo.sh` and `scripts/verify-registry-module-demo.sh` wrap other demos.
