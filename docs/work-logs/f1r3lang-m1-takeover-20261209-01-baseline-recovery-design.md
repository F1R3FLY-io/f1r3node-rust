> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only design agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of gate G1. The library census of 2026-12-09 found 58 failed tests. Repair d of gate G1 is larger than this report states.

# Gate 1 design report: green, committed, reproducible baseline

Path prefixes (every path below is absolute under one of these):
- `R` = `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust`
- `N` = `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang`
- `P` = `[WORKSPACE_ROOT]/mettail-module-dev/rholang-rs-mettail` (third build input, section 2.5)

## 1. Verdict

- **Homogeneous Map:** the hypothesis is verified. The fix is one line in the binder classifier, preceded by one line in its Rocq model.
- **Map fixture:** route (i), in two parts that must land in one commit.
- **Source publication:** the named cross-category rejection no longer exists at HEAD. `InstalledSourcePublicationResult.json` is frozen at R4.
- **Measurement:** the first MeTTaIL batch needs no compilation and already covers the Regex and lookahead layers.
- **Deadlines:** scratch expiry starts 2026-12-11. Free disk is 17 GB.

## 2. Facts

### 2.1 Homogeneous Map

The failure chain, in order:
1. `R/prattail/src/wpda_rule_analysis/synthetic.rs:518` now emits `SyntheticType::Map { key, value }` for every declared map. At HEAD the synthetic rule was `Collection{HashMap}`.
2. The Class-5 exclusion at `R/prattail/src/wpda_rule_analysis/binder/rule.rs:233-264` tests only `BinderTypeObservation::Collection { .. }` (:237), so a Map-typed sole parameter is not excluded.
3. The Map arm (`rule.rs:314-324`) declines heterogeneous maps (:320-322) and accepts homogeneous ones. This is why `Table = Map(Name, Expr)` is green at r14 and the homogeneous row is red.
4. `R/prattail/src/wpda_rule_analysis/authored_action.rs:235-238` then reports `Binder`.
5. The return site is `R/prattail/src/wpda_owned/actions/provider.rs:572-574`: `let AuthoredActionObservation::Collection { shape, .. } = observation else { return Err(invalid()); }`. It surfaces as `Image("shared WPDA preparation: ... synthetic source observation mismatch")` at `R/rholang-runtime/src/language_install/tests/source_publication.rs:119`.
6. The collection classifier already claims the same rule (`collection_projection.rs:64-73`, `collection.rs:95-174`). The working tree therefore has a double claim for every homogeneous Class-5 Map rule.

| Candidate | Effect on authored homogeneous Map rules | Verdict |
|---|---|---|
| (a) special-case synthetic rows at the action observation | Authored Class-5 `HashMap(K,K)` rules stay claimed by both classifiers | Wrong. It leaves the conflict that the comment at `rule.rs:222-232` says the exclusion exists to prevent |
| (b) extend the structural exclusion to `Map` | Authored Class-5 rules move to the collection selector, the one heterogeneous rules already use. Non-Class-5 rules stay on the binder Map arm (`R/macros/tests/support/owned_closed_semantic_keys.rs:25`, `R/languages/tests/definitions/class2hashmapsmoke.rs:65`, `map_param_refusal_demo.rs:85`) | Right. One selector per rule; restores the HEAD decision table for synthetic maps |
| (c) accept a `Binder` observation at `provider.rs:572` | None | Wrong. It weakens a check and contradicts the models |

Edits for (b), model first:
- `R/formal/rocq/prattail_wpda_runtime/theories/BinderRuleProjection.v:357`: `| CollectionType _ _ =>` becomes `| CollectionType _ _ | MapType _ _ =>`. `MapType` is defined at :94; the correspondence theorem is at :368-374.
- `rule.rs:237`: `BinderTypeObservation::Collection { .. } | BinderTypeObservation::Map { .. }`, plus the comment at :222-232.

No rule falls through: every Class-5 rule the Map arm accepted satisfies `collection.rs:95-174`.

Justification against the models:
- `R/formal/rocq/prattail_wpda_runtime/property-maps/DeclaredMapCategoryConnection.json` states "Original syntax/collection classification remains its checked worker" and "Original macro Map replacement and owned duplicate refusal remain distinct".
- `GeneratedMapOperationCategories.json` requires "homogeneous controls retain existing policy".
- Both untracked theories treat the generated Map row as a collection row. Fix (b) makes the classifier meet that premise for K = K, as it already does for K ≠ V.
- The only authored Class-5 homogeneous rule in either repository is the fixture rule `Homogeneous` (`R/macros/tests/support/declared_map_categories.rs:47`).

### 2.2 Map fixture

- `language!` emits `Clone` and `CheckedIterativeBinding` only (`R/macros/src/gen/mod.rs:405-433`).
- `generate_checked_iterative_cmp` is `#[allow(dead_code)]` (`R/macros/src/gen/term_ops/iterative_cmp.rs:1205-1206`). The checked hash impl is reachable only through a `#[cfg(test)]` fixture (`iterative_hash.rs:1957-1964`).
- `IterativeBinding` has impls for `Arc<T>` and `OrdVar` only (`R/runtime/src/binding.rs:43`, :476).
- All 12 errors are in one test: five `checked_term` calls (:484, :485, :498, :499, :502) times two missing traits, plus two `close_iterative` calls (:495).
- `GeneratedMapOperationCategories.v` proves slot and role laws (`original_pair_slots`, `original_request_and_homogeneous_erasure`). It does not say which traits `language!` emits. The over-reach is only in the property map (`implemented_property_checks`, :203-208).
- No production code consumes `CheckedIterativeComparison` or `CheckedIterativeHash`.

Decision: route (i). Route (ii) would add two engines to every generated language, and change public generated surface, for the sake of one test.

Edits (i-a), all in `R/macros/tests/support/declared_map_categories.rs`:
1. :133 becomes `use std::hash::Hash;`.
2. :137-142: remove `CheckedFxHasher`, `CheckedIterativeComparison`, `CheckedIterativeHash`, `IterativeBinding`, `KeyHashFailure`. Keep `NativeComparisonFailure` (used at :458, :470, :474). Add `use moniker::BoundTerm;`.
3. Delete `hash_refusal` (:254-259). Keep `comparison_refusal`.
4. `checked_term` (:288-323): bounds become `T: Clone + Eq + Debug + CheckedIterativeBinding`. Keep the copy block (:299-303); remove :304-322, the `other` parameter and :480-483; adjust the five call sites.
5. :494-496: clone each key and value and call `close_term(state, &roster)` on the clones, as in `R/runtime/tests/checked_binding.rs:325`.

Edits (i-b):
- Add `R/macros/tests/support/declared_map_consumers.rs`, wired after `R/macros/src/gen/term_ops/mod.rs:39` in the same way as `indexed_scope_consumers` (:37-39).
- It holds the removed Eq, Ord and Hash refusal-prefix oracles for a Key ≠ Value language.
- Update the property map at :203-208 to name both oracle homes.

Part (i-a) alone would drop assertions, so both parts go in one commit.

Unblocked selectors: all 36.
- Five live in the broken target: `parity::owned_binder_optional_walker_preserves_action_observations` and the four `declared_map_categories::*`.
- The other 31 were collateral, because a compile error aborts the whole cargo invocation.

### 2.3 Source publication

| Producer | Site | Refuses |
|---|---|---|
| `SourceValuePublication` | `R/rholang-codegen/src/dynamic_reflection.rs:170`, :353 | any `DynamicValue::Source` on the unbudgeted entry points |
| same | :198, :536, :616 | view values GuestBody, Predicate, Scope, Optional; heads Apply, MApply, Lam, MLam, Collection |
| same | :623, :626, :645, :657, :667 | frame underflow, child-count mismatch, incomplete root, non-Reduction projection, any view admission error |
| `UnsupportedOrMalformed("selected ...")` | `R/rholang-runtime/src/installed_flt/source_publication.rs:333-734` | structural worker refusals: root owner, child width, nominal sort, Optional field, Scope descriptor, collection sort or kind, product width, scalar carrier, guest or predicate field |
| `OwnedEngineError::Unsupported` | `R/prattail/src/wpda_owned/engine.rs:218`, :333, :478-481, :499, :508-511, :536-539, :555-558, :647-650 | factored spine routing; collection element category; cross-category leading operand; inconsistent nullary; cross-category LHS policy; cross-category operator policy; mixfix repetition; no admitted dispatch row |
| same | `engine/binder.rs:92-209`, `actions/provider.rs:294-469` | guard or guest binder positions; variable, literal-token, key/value and ranked nonflat actions |

- The recorded feature string "cross-category realization metadata" was removed by HEAD `d233f818`. `CrossCatProjection` and `CrossCatPrefixUnary` are accepted (`engine.rs:514-515`).
- On the construct path, non-structural profiles with a source use `publish_source` (`R/rholang-runtime/src/language_install.rs:2158-2211`).
- The pattern path still calls the unbudgeted entry points (:2353, :2355).

| `remaining` entry | State | Closed by |
|---|---|---|
| [0] whitespace property | green at r5 | 14798 |
| [1] cross-category unary in the owned engine | green by r7, r8, r12 | 14800, 14802, 14803 (HEAD) |
| [2] function property | green at r5 | 14792 |
| [3] completion commit | open | none |

Tasks 14804, 14805, 14809 and 14810 resolved none of these four.
- 14804 and 14805 closed a later blocker that is not listed: the heterogeneous `Table`. `...preserves_complete_fields` is green at r14.
- 14809 and 14810 have no executed evidence.
- The r5 to r8 passes predate all four tasks' edits.

Predictions (hypotheses H4 and H5):

| Target | Prediction | Basis |
|---|---|---|
| Two lookahead tests (`R/rholang-runtime/src/speculation/server.rs:2123-2132`, :2310-2319) | They pass the recorded boundary. The rest of each test has never executed | The same fixture and input pass in two `language_install` tests at r4 and r5 |
| Four Regex fixtures | No refusal | The only cross-category rule is unary `PLiteral` (`regex_gslt_application.rho:40`). `JoinPieces` (:100) is a five-item List slot. No Map; no pattern-position FLT. Last observed 11-13 |
| Eight node tests | Six install no theory. Regex application: as above. Projection test: highest risk, because its reverse typed holes use the unbudgeted pattern path | `N/node/src/rust/api/repl_grpc_service/prepared_route_tests/projection.rs:110` |

### 2.4 Known-red inventory (deduplicated; a lower bound)

| # | Selector | Last status | Recorded reason |
|---|---|---|---|
| 1 | `rholang-runtime` lib `...collection_binding::generated_collection_source_binding_preserves_admitted_row` | FAILED r12, r14 (12-07) | observation mismatch (2.1) |
| 2 | The 36 check-2 selectors | not run (12-07) | `macros --test owned_engine_parity` does not compile (2.2) |
| 3 | `speculation::server::tests::generated_top_level_admission_requires_exact_live_owner_and_locator` and `...generated_request_channels_keep_legacy_host_and_installed_authority_disjoint` | FAILED 12-03, never rerun | `Reflection(SourceValuePublication)` before the generated cases |
| 4 | `macros` lib `gen::generatability::tests::the_intersection_matrix_is_computed_not_written_down` | FAILED 11-05, 11-12, 11-30; never green | ledger `(91,183,114,87,31,58)` against `(79,168,101,75,20,45)` at `R/macros/src/gen/generatability.rs:1147` |
| 5 | `macros` lib `gen::term_ops::checked_source::tests::actual_rholang_checked_source_tags_cover_every_original_constructor` | FAILED 11-05 | 2329 against 2324 |
| 6 | `languages --test hol_family_demand_driven` (2 tests) | FAILED 11-06; 12-07 run stopped | eight languages without generated `ast_enums.rs`; depends on build state; task 12079 |
| 7 | `testkit` `ctor::recursive_oracle::constructor_emitter_matches_the_recursive_specification` | FAILED 11-05 | iterative and recursive emitters differ on `PathMapLit::Set` |
| 8 | `logic::common::function_demand::sole_transformer_field_enables_existing_consumers_without_a_binder` | ambiguous 11-06 | conflicting logs with equal mtimes |
| 9 | N tests that own the 9 changed or new `proptest-regressions` files (`casper .../costacc/prepaid_receipts/physical.txt`, `rholang .../accounting/lexical/stack_safety_tests.txt`, others) | unknown | new seeds record a past failure; no result record |

Coverage gaps:
- No unfiltered lib run of `macros` (4073 tests), `prattail` (989) or `rholang-runtime` (813) is retained.
- `regex_gslt` and `regex_quantifiers` were last seen 11-13.
- `source_derivation`, `inline_ddl_demo`, `prepared_frontend_tests` and all eight node tests have no retained observation.

### 2.5 Build and measurement

- No build input in R (`*.rs`, `*.toml`, `*.rho`) is newer than the r14 records (12-07 01:47); the newest source is 01:26. The r14 lib test binaries are current.
- Fingerprint inputs are `CARGO_INCREMENTAL=0`, `CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_PROFILE_TEST_DEBUG=0`, the seven `-p` flags and `--no-default-features --features rholang-runtime/rholang-runtime`. Job count, test threads, TMPDIR and the cgroup cap are not.
- `R/target/debug/build` is 33 GB, of which 5.2 GB was written since 12-06. About 20 GB are older variants of `rholang-runtime`, `languages`, `macros` and `prattail`; all four must rebuild in every configuration.
- `N/target/debug` is 1.8 GB, so the node build is from scratch.
- R floats `nightly` with Cranelift (`R/rust-toolchain.toml`, `R/Cargo.toml:104-106`). N pins `nightly-2026-09-03` with LLVM and `debug = true` (`N/Cargo.toml:88-89`). Both are commit `2e2b193f8` today.
- The Cranelift component is installed for `nightly` only.
- `R/grammar-core/build/native_comparison_profile.rs` enables the checked profile only for that commit and only without a rustc wrapper.
- `R/Cargo.lock` is ignored (`R/.gitignore:15`) and present, sha256 `1d752e5b66caad00ccd5ceb04b3c5c677a2c4516caf0f648dbd251815d2e1b22`. r14 passed `--locked` and no manifest changed since. The file is in no commit; a recovery ref will not capture it.
- Only `prattail` lib tests mutate the process environment (`R/prattail/src/cost_benefit.rs`, 12 sites under `ENV_MUTEX` :2298; `R/prattail/src/tests/hang_dump_tests.rs`). No other rationale for `--test-threads=1` is recorded.
- `language!` writes `include!`d files in place to `R/target/generated/<lang>/` (`R/macros/src/logic/writer.rs:33-41`, :60-74, :133-142). The root comes from the caller's manifest directory, so a node build writes into the same R directory.
- Only `N/node` depends on R (`N/node/Cargo.toml:9`, :20, :81-83).
- R depends on `N/models` (`R/Cargo.toml:82`). That crate changed in the 11 commits since the pin `R/.github/f1r3node-revision` (6 files, +668).
- N patches its parser crates to P (`N/Cargo.toml:91-99`). P is clean at `02cef80d`, as recorded there.
- `/tmp` is tmpfs. The nextest `ci` profile ends a test after 600 s (`R/.config/nextest.toml`).
- `languages` test targets ran out of memory at 4 and 6 GiB caps (`R/formal/rocq/rewrite_extension/evidence/20261106-function-demand-r1/languages-*-oom.log`).

### 2.6 Tree, receipts, scratch

- R has 70 modified files and 169 untracked files, 155 of them under `R/formal/rocq`.
- `*.log` is ignored (`R/.gitignore:37`), yet 2067 logs are already tracked (21 MB).
- The three new theories have no `.vo` in the tree; their `_CoqProject` entries were never built in place.
- `N/target/scratch` holds 3280 files, 158.5 MB. The oldest is dated 2026-11-27 23:57, so deletions start 12-11. The bulk is dated 12-04 and 12-05 and expires on 12-18 and 12-19.
- Uncommitted receipts cite scratch paths; `campaign-253006b4` has 2795 citations in 30 files.
- The prepared five-commit partition (`N/docs/work-logs/m1-five-component-partition-20261207.json`) needs hunk-level index splits. It states that intermediate snapshots were not executed, and it pins three files that this gate changes.
- 37 files pin the current `rule.rs` hash: 11 uncommitted, plus `R/formal/rocq/rewrite_extension/property-maps/InstalledRawInputCoordinates.json`. 36 pin `BinderRuleProjection.v`.
- `R/formal/rocq/rewrite_extension` has no Makefile. `RewriteFieldLayoutSyntax.v` and `RewriteFunctionParameterProduction.v` import the model and are checked by per-proof scripts.

## 3. Hypotheses (unverified)

- **H1.** After (b), the fixture's `language!` expansion compiles, and static languages with homogeneous map literals (Rholang `HashMap<Proc, Proc>`) behave as at HEAD. Before the fix they carry the same double claim, so command 1 may show extra reds that (b) clears.
- **H2.** `class5_structural_gate_correspondence` and its importers re-check unchanged.
- **H3.** nextest reuses the r14 artifacts. Check: no `Compiling` line for a workspace crate.
- **H4, H5.** The predictions in 2.3.
- **H6.** Sizing: 4 GB per test process, 14 GB per rustc unit, and a node build under 15 GB of disk with debug information off.
- **H7.** The other three check-2 `--test` targets and `inline_ddl_demo` compile.
- **H8.** Spill-file bytes are the same in R and N builds. If not, each node build dirties R's `languages` fingerprint.
- **H9.** Edits (i-a) leave no other unused item, and `&roster` satisfies `close_term` for the fixture types.
- **H10.** The invocation flags of the two `rewrite_extension` checkers, and which of the 12 hash-checking `R/scripts/verify-*.py` fail after the edits.
- **H11.** The heavy `language_install` proptests were serial for memory, not correctness.
- **H12.** Why r14 printed no minimal failing input.

## 4. Ordered repair list

| # | Step | Size |
|---|---|---|
| 0 | Recovery refs. Archive `N/target/scratch`, `R/target/scratch`, `R/target/verification` and a copy of `R/Cargo.lock` outside `target/`; record sha256. Deadline 12-11 | S |
| 1 | Command 1, then serial confirmation of every non-pass | S |
| 2 | Capped in-place Rocq build of the three untracked theories, unedited (may overlap step 1) | S to M |
| 3 | Reclaim stale build variants (owner approval), then command 2. No R edits while it compiles | M |
| 4 | Model edit at `BinderRuleProjection.v:357`; capped rebuild; rerun the two `rewrite_extension` checkers | M |
| 5 | `rule.rs:237` and comment; add a K = K Class-5 case (binder `None`, collection `SimpleMap`) to the existing `collection.rs` tests | S |
| 6 | Fixture edits (i-a) | S |
| 7 | Consumers module (i-b) and property map | M |
| 8 | Fixes for acceptance-path reds found in steps 1 and 3, batched with 5 to 7 | unknown, S to L |
| 9 | Command 3 (one heavy R build), then the serial r14 commands for receipts | M |
| 10 | Command 2 again on the fixed tree | M |
| 11 | Standing reds 4 to 8: find the cause or record them as owner-acknowledged. No expectation edits without a cause | S each, L if real |
| 12 | Commits R1 to R4 and N1 to N3; regenerate stale receipts | M |

Proposed definition of green:
- the 39 r14 selectors and the lookahead pair pass in serial form;
- `inline_ddl_demo` (8) and the Regex lib families pass;
- the eight node tests pass;
- the census has no unexplained non-pass.

## 5. Exact commands

Run with raw output, bypassing the output-compressing command hook. Never overlap scopes whose caps sum above 64G.

Pre-checks (read-only):
```
rustc +nightly -vV | grep commit-hash      # 2e2b193f8ada105f27608b7be81c293e0d7292cb
sha256sum [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/Cargo.lock
env | grep -E '^(RUSTC_WRAPPER|RUSTC_WORKSPACE_WRAPPER|RUSTFLAGS|CARGO_ENCODED_RUSTFLAGS)='   # must be empty
df -h --output=avail /                     # 30G or more before command 2
```

Command 1 (MeTTaIL census; no compile expected):
```
cd [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust && mkdir -p target/tmp && \
systemd-run --user --scope -p MemoryMax=32G -p MemorySwapMax=0 -p IOWeight=30 \
 env CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 TMPDIR="$PWD/target/tmp" \
 cargo nextest run --locked --profile ci --no-fail-fast -j 8 --failure-output final \
 -p mettail-grammar-core -p prattail -p mettail-elab -p rholang-codegen -p rholang-runtime -p macros -p ast \
 --no-default-features --features rholang-runtime/rholang-runtime --lib
```
- **Jobs and incremental:** `CARGO_BUILD_JOBS=1` is deliberate here. A compile means a fingerprint input differs, so it must be slow and visible. Incremental stays off because it is a fingerprint input and a second cache on a full disk.
- **Threads:** nextest gives each test its own process. That covers the `prattail` environment tests, bounds hangs, and keeps one abort from hiding the rest of a binary.
- **`--locked`:** kept, because without it cargo may re-resolve silently.
- **Targets:** `--lib` only. `owned_engine_parity` would abort everything, and `languages` test targets are the out-of-memory source.

Confirm every FAIL, TIMEOUT or signal in the retained serial form. Keep all seven `-p` flags; a narrower set changes feature unification and forces a rebuild.
```
systemd-run --user --scope -p MemoryMax=14G -p MemorySwapMax=0 \
 env CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 RUST_TEST_THREADS=1 TMPDIR="$PWD/target/tmp" \
 cargo test --locked -p mettail-grammar-core -p prattail -p mettail-elab -p rholang-codegen -p rholang-runtime -p macros -p ast \
 --no-default-features --features rholang-runtime/rholang-runtime --lib --no-fail-fast -- --exact <names> --test-threads=1
```

Disk reclaim before command 2. This listing is read-only; delete the listed directories only with owner approval.
```
cd [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/target/debug/build && \
for p in rholang-runtime languages macros prattail; do for d in $p/*/; do
 [ -z "$(find "$d" -type f -newermt '2026-12-06' -print -quit)" ] && echo "$d"; done; done
```

Command 2 (node batch; from-scratch LLVM build):
```
cd [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang && mkdir -p target/tmp && \
systemd-run --user --scope -p MemoryMax=48G -p MemorySwapMax=0 -p IOWeight=30 \
 env CARGO_BUILD_JOBS=6 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 TMPDIR="$PWD/target/tmp" \
 cargo +nightly-2026-09-03 test --locked -p node --no-default-features --features mettail-frontend --lib --no-fail-fast \
 rust::api::repl_grpc_service::prepared_route_tests -- --nocapture --test-threads=1
```
- N has no cache to preserve, so debug information is turned off to save disk and memory.
- `--test-threads=1` is the documented form and costs little for eight tests.

Command 3 (after steps 4 to 8): command 1 with `MemoryMax=56G` and `CARGO_BUILD_JOBS=4`, which keeps the proven 14G per job. Append:
```
--test cross_category_prefix_frame --test owned_engine_parity --test collection_category_observations --test authored_declaration_observations --test inline_ddl_demo
```
Then rerun the exact command lines stored in `rust-r14-check-1.json` and `rust-r14-check-2.json` under the 14G scope. They need no rebuild.

Rocq (the owner's wrapper around the Makefile's inner targets; `FORMAL_CAPPED_RUN=1` is the variable `check-capped` itself sets at `R/formal/Makefile:90`):
```
cd [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust && \
systemd-run --user --scope -p MemoryMax=32G -p MemorySwapMax=0 -p CPUQuota=1800% -p IOWeight=30 -p TasksMax=200 \
 make -C formal -j1 FORMAL_CAPPED_RUN=1 TMPDIR="$PWD/.formal-tmp" prepare-tmp rocq-prattail-wpda rocq-rho-bridge
```

## 6. Commit partition

Use one Rust commit, not the prepared five. The five need hunk-level index splits whose intermediate trees cannot be built without a worktree or stash. Put the task-to-path map in the commit body instead.

| Commit | Contents | Condition |
|---|---|---|
| R1 `[agent] formal: Class-5 exclusion covers Map; declared Map models` | `BinderRuleProjection.v`, three theories, two `_CoqProject`, three `*Assumptions.v`, five property maps | Rocq build green, assumptions closed |
| R2 `[agent] prattail, macros, runtime: declared Map categories and single Class-5 Map selector` | all modified and untracked Rust and test files, `rule.rs`, the consumers module. Excludes `languages/tests/hol_family_demand_driven.rs` (task 12079, unrun) | step 9 green |
| R3 `[agent] docs: work logs and receipts for 14792, 14804, 14805, 14809, 14810` | work logs, regenerated `InstalledSourcePublicationResult.json`, source-like receipts, one final summary receipt, scratch index note | none |
| R4 `[agent] ci: pin tested node revision` | `R/.github/f1r3node-revision` | after N1 |
| N1 `[agent] docs: M1 pause records` | untracked `N/docs/work-logs`, except six generated dumps over 0.7 MB (10 MB total) | none |
| N2 proptest seeds | 9 files | owner decision; default is to hold for the owning task |
| N3 `[agent] docs: tested revision triple` | R, N and P hashes, toolchain commit, `Cargo.lock` sha256 | after R2 |

N's CLAUDE.md forbids attribution trailers. Stage explicit paths only.

| Class of the 155 untracked formal files | Files | Size | Treatment |
|---|---|---|---|
| Theories, property maps, assumption drivers | 11 | 66 K | R1 |
| Checker scripts, frozen attempt models, frozen doc copy | 7 | 38 K | R3 |
| Receipt JSON (`proof-before-rust`, `source-correspondence`, `implementation-manifest`, `root-review`, others) | 51 | 325 K | R3, after re-pinning the two edited files |
| Draft patches | 4 | 81 K | archive only |
| Run outputs (`attempt-N`, `rust-rN-check-M`, `-summary`, `-inputs`, batch records, source lists) | 82 | 1.01 MB | archive only |

The 83 ignored logs stay ignored. Removing the 2067 tracked logs is an owner decision outside this gate.

Scratch to relocate:
- **Archive whole:** all of `N/target/scratch`. The workspace already uses sibling archive directories with a manifest (`[WORKSPACE_ROOT]/FIPS-dynamic-modules-archive`). The owner names the location.
- **Promote into the repo:** the six unique `*Assumptions.v` drivers, next to their theories.
- **Index, do not rewrite:** add one note in `R/docs/work-logs` that maps the cited prefixes to the archive. The 2795 citations stay as they are.
- **Archive only:** `m1-five-commit-staging-20261207` and `StoredFieldCheckedShift.v` (cancelled task 14735).

## 7. Fallback: localize a Regex regression in place

1. **Use the layers command 1 already runs**, bottom-up: `prepared_frontend_tests`; then `language_install::tests::regex_gslt::*`, `regex_quantifiers` and `source_derivation`; then `inline_ddl_demo`; then the node route. The lowest failing layer names the component.
2. **Read the error.** `Unsupported { category, rule, feature }` gives the rule index in the theory. Each "selected ..." string is unique to one line. `SourceValuePublication` has the ten sites in 2.3.
3. **Compare control with application.** `regex_extension.rho` passed on 12-03. `regex_gslt_application.rho` adds ranked operators (:176-181), `JoinPieces` (:100), native `noadmit` categories (:16-31), guards and lookahead. The difference is the suspect set.
4. **Search history without a checkout.** `git log -S'<literal from the error>' -- prattail rholang-runtime rholang-codegen grammar-core` finds the commit that introduced the refusal; follow with `git show <rev>:<path>`. `git bisect` is excluded because it needs a checkout.
5. **Only for a wrong result that is not a refusal:** add the reduced theory as a lib-level regression test beside `regex_gslt.rs` in the next batched build. It remains as the property test for the fix.

## 8. Risks

1. **Disk.** 17 GB is free. Stop any build when free space falls below 10 GB.
2. **Toolchain drift.** `rustup update` or a rustc wrapper invalidates the cache and turns off the checked profile. Pinning R needs the Cranelift component on the dated toolchain, which is an owner decision.
3. **Shared spill directory.** R and N compile phases must never overlap, and R edits must wait until N has compiled.
4. **Feature sets.** `R/scripts/verify-inline-ddl-demo.sh` uses default features and forces a separate `languages` build. Run it once, last.
5. **nextest against serial.** Stack size and the 600 s limit can produce false reds, which is why every non-pass is confirmed serially.
6. **Stale hash pins.** Old receipts are history; pin-checking scripts need a rerun (H10).
7. **Scope.** `N/docs/work-logs/m1-systemic-retrospective-20261208-findings.json` names boundary growth as the main cause of delay. Reds 4 to 8 predate the paused work, so whether they block this gate is an owner decision.
8. **Stale pin.** `R/.github/f1r3node-revision` names a `models` crate that R no longer builds against.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/prattail/src/wpda_rule_analysis/binder/rule.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/prattail_wpda_runtime/theories/BinderRuleProjection.v
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/support/declared_map_categories.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/term_ops/mod.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs
