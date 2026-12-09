> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only analysis agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of gate G1 (repairs d). Repair R1 needs no decision. The choice between Variant P and Variant T is an owner decision.

# Cluster D: root cause and repair design (mettail-elab, 4 library tests)

Two causes, one origin: commit c58d15e4 made public lowering call the new source stored-layout producer. Both repairs are small and touch only `mettail-elab`; the second needs an owner decision. I compiled nothing and changed no repository file. The repairs are checked by simulation only, so the writer's build is the real proof.

Short names used below:
- `schema.rs` = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/schema.rs
- `stored_layouts.rs` = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/schema/stored_layouts.rs
- `stored_layouts_tests.rs` = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/schema/stored_layouts_tests.rs
- `graph_declarations_tests.rs` = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/schema/graph_declarations_tests.rs
- `tests.rs` = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/theory_compile/rewrite_family/tests.rs
- `R` = [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust (for the remaining paths)

## Direct answer to your question

Public lowering of a language with rewrite families is not broken for every input, and the failing inputs are not fixtures that lack stored-layout data. It refuses one class of valid languages.
- **Refused today:** any OSLF `language/3` with a term context parameter typed `PathMap(K, V)` (any K, V) or `Map(K, V)` with K different from V. Rewrite families are irrelevant: the family-free control at `stored_layouts_tests.rs:536-545` is refused the same way.
- **Lowers today:** families over a plain category `P`, an arrow `[Q -> P]` and `List(P)` (traced per case in gdb). `public_rule_batch_refuses_a_later_invalid_family_atomically` passes.
- **Not a fixture gap:** lowering derives the table itself and refuses a supplied one (`stored_layouts.rs:55-57`).
- **Exposure:** a bounded text search found no language source outside Rust test fixtures, in either repository, that declares such a parameter. So this is a product regression on the public lowering path, but it only reaches an M1 language that has such a constructor.

## D1: the two `graph_declarations_tests` (limits diagnostics)

1. **Reproduced:** yes.
   - `canonical_graph_declarations_retain_projection_path_and_final_limits`: `graph_declarations_tests.rs:329:5: assertion failed: format!("{error:?}").contains("invalid LanguageCore")`
   - `canonical_graph_declarations_preserve_complete_ordered_rosters`: `graph_declarations_tests.rs:70:1`, `message.contains("invalid LanguageCore")` at `:114`, minimal input `seed = 0, parents = [0], shift = 0`.
2. **Cause, class (a) product defect (wrong diagnostic).** `lower_language_base` calls the producer at `schema.rs:5450`, before the final validation at `5451-5453`. The tests set `oslf.limits.max_steps = 0`. The producer builds rows, then its own `language.validate()` (`stored_layouts.rs:274-276`) fails on that earlier error and returns `$.oslf.stored_layouts: "stored source declarations are invalid: [Theory(ZeroLimit)]"` (seen in gdb). The `$.oslf: "invalid LanguageCore: ..."` diagnostic is therefore unreachable for any OSLF language with a base error. This contradicts the leaf's own rule, "Preserve current image and source rejection behavior apart from the declared version changes" (`R/docs/work-logs/2026-12-02-stored-layout-image-transport.md:48`).
3. **Origin:** c58d15e4 (2026-12-03 13:52:32 -0500, "Transport exact stored layouts through semantic images"), the `schema.rs` hunk that adds the producer call. The producer body is from 9cda4d9a (2026-12-03 13:22:03 -0500, "Preserve complete source stored-layout declarations"). `mettail-elab` is unmodified against HEAD, so the uncommitted tree is not the origin. Last recorded pass I found: 2026-11-16, `R/formal/rocq/rewrite_extension/evidence/20261116-registration-storage-r1/tests-r2.log`.
4. **Repair R1:** replace `schema.rs:5450` with the block below; lines `5451-5454` stay. The producer leaves the language unchanged on every error path (it only assigns at `:273` and restores at `:275`).
   ```rust
           if let Err(error) = stored_layouts::prepare_source_stored_layouts(&mut language) {
               // A refused producer leaves the base language unchanged. An error that
               // predates the source table keeps the public `$.oslf` diagnostic.
               language.validate().map_err(|errors| {
                   ValueDecodeError::new("$.oslf", format!("invalid LanguageCore: {errors:?}"))
               })?;
               return Err(error);
           }
   ```
   Proof: the two tests above, with no expectation change. I do not propose moving the validation ahead of the producer, because that alters the success path.
5. **Size S, risk low:** every input that lowers today takes the identical path; only refusal messages change. Crate: `mettail-elab` only.
6. **Owner decision:** none.

## D2: the two `rewrite_family` tests

1. **Reproduced:** yes.
   - `public_language_lowering_preserves_family_and_ordinary_rule_correspondence`: `tests.rs:685:80: called Result::unwrap() on an Err value: Decode(ValueDecodeError { path: "$.oslf.stored_layouts", message: "original semantic roster is unavailable" })`
   - `public_lowering_refuses_duplicate_unknown_and_invalid_pathmap_descriptors_without_mutation`: `tests.rs:714:9`, same error value.
2. **Cause.** `stored_layouts.rs:73-74` turns a `None` from `derive_from_synthesis` into a hard error, and `schema.rs:5450` propagates it. The roster is `None` for the whole grammar when any authored field is `Unmodelled` (`R/prattail/src/wpda_owned/semantic_roster.rs:342`): a Map with different key and value categories (`R/prattail/src/wpda_rule_analysis/binder_action_fields.rs:577-591`) or any other non-collection root such as keyed PathMap (`:593`). In gdb, `PathMap(P, Q)` and `Map(P, Q)` return `None`; the other three cases of the first test produce a roster. The second test uses `PathMap(P, Q)` in both of its first loops (`tests.rs:704-752`).
   **Class (a), product regression, contested.** The commit declared the refusal on purpose for one shape only: "The heterogeneous authored Map now refuses at public lowering" (same work log `:61`, and `R/formal/rocq/rewrite_extension/property-maps/StoredLayoutImageTransport.json:89`). Nothing declares it for keyed PathMap. Both contradict these committed tests and `R/grammar-core/docs/rewrite-families.md:631-632`, which lists `Map(A, B)` and `PathMap(A, B)` among accepted context types. The commit neither ran nor updated these tests.
3. **Origin:** the same c58d15e4 hunk. The refusal branch is from 9cda4d9a, when public lowering did not yet call it.
4. **Repair, Variant P (recommended):** an unavailable roster means "publish no source table", the convention prattail already uses ("Availability, not a failed-key fallback", `R/prattail/src/wpda_owned/semantic_keys.rs:52-66`).
   - `stored_layouts.rs:45-47`: rename the existing function to `pub(super) fn prepare_available_source_stored_layouts(...) -> Result<bool, ValueDecodeError>`. Lines `50` and `278` return `Ok(true)`. Lines `73-74` become `let Some(roster) = derive_from_synthesis(grammar, &occurrences, &synthesis) else { return Ok(false); };`.
   - Add a strict wrapper under the old name, so the re-export at `R/mettail-elab/src/canonical.rs:10` and the caller at `R/rholang-runtime/src/installed_flt/argument_plan_tests.rs:30` keep their contract:
     ```rust
     pub fn prepare_source_stored_layouts(
         language: &mut core::LanguageCoreV1,
     ) -> Result<(), ValueDecodeError> {
         if prepare_available_source_stored_layouts(language)? {
             Ok(())
         } else {
             Err(invalid("original semantic roster is unavailable"))
         }
     }
     ```
   - `schema.rs:5450`: inside the R1 block, call `prepare_available_source_stored_layouts` instead.
   - `stored_layouts_tests.rs:538-545`: restore the control to its 9cda4d9a form, written by the same author 30 minutes before the regression:
     ```rust
             let mut heterogeneous = value_to_language_core(&heterogeneous_value).unwrap();
             prop_assert!(heterogeneous.theory.stored_layouts.is_empty());
             let before_heterogeneous = heterogeneous.clone();
             let error = prepare_source_stored_layouts(&mut heterogeneous).unwrap_err();
             prop_assert_eq!(error.path.as_str(), "$.oslf.stored_layouts");
             prop_assert_eq!(error.message.as_str(), "original semantic roster is unavailable");
             prop_assert_eq!(heterogeneous, before_heterogeneous);
     ```
   - Update the one prose sentence at `StoredLayoutImageTransport.json:89`. No `.v` file under `R/formal/rocq` mentions stored layouts, so no modeled semantics changes.
   - Proof: both tests above pass unchanged, plus `schema::stored_layouts_tests::generated_source_stored_layouts_reject_changed_declarations` with the restored control.
   - **Consequence to accept:** such a language gets an empty table, so none of its constructors has a source layout, and source publication refuses per term ("selected source layout is absent", `R/rholang-runtime/src/installed_flt/source_publication.rs:252`). An OSLF core with an empty table is already valid (`R/grammar-core/src/stored_layout.rs:78-99` has no completeness rule; `prepare()` at `stored_layouts_tests.rs:252-267` validates one). The consumers I read use checked lookups; I did not audit every consumer in the uncommitted `rholang-runtime` tree.
   - **Alternatives:** Variant T keeps the refusal and rewrites cases 3-4 of the first test, the second loop of the second test, and the dovetail test below. It weakens tests with no design-doc basis for PathMap, so I propose it only if the owner rules for it. Variant S, modelling these shapes in the roster, is size M to L and edits `prattail` (heavy rebuild); out of this batch.
5. **Size S** (under 1 hour together with R1). Code risk low: only inputs that fail today with this exact message change behaviour. Crates: `mettail-elab` only, plus one JSON prose line.
6. **Owner decision:** should public lowering accept a language whose constructor parameters the source roster cannot model, and publish no source layouts for it (Variant P, the behaviour until 2026-12-03)? Or refuse it (ratify c58d15e4, Variant T, and state the restriction in `rewrite-families.md`)? Rows for only the modelled constructors would need `prattail` changes.

## Evidence for the repairs (simulation, not a build)

In gdb, on the prebuilt test binary, I overwrote the producer's result where it returns into `lower_language_base`.
- Variant P alone: both `rewrite_family` tests pass. R1 alone: both `graph_declarations_tests` pass.
- Whole binary with both: 290 passed, 1 failed. The failure is the control at `stored_layouts_tests.rs:539`, which Variant P rewrites. With those five filtered: 286 passed, 0 failed, and no other elab test reaches the roster refusal.
- By reasoning only: R1 without Variant P moves the second `rewrite_family` test's failure from `:714` to the unwraps at `tests.rs:747-751`.

## Notes outside the cluster

- **Same cause, by reading only:** `R/dovetail-runtime/tests/rewrite_families.rs:101-103` and `:226-234` lower `map(N, P)`, `pathmap(P, N)` and `pathmap(N, P)` with `.expect(...)`. `families_in_registered_collections_preserve_typed_context_and_exact_keys` should therefore fail for `which` 3 to 5. It is an integration target outside the library census, with no prebuilt binary, so I could not run it.
- **Other clusters:** the census log shows the roster message only for these two tests, so D1 and D2 explain no `rholang-runtime` or `macros` failure.
- **Seed file:** the census run created the untracked `R/mettail-elab/proptest-regressions/schema/graph_declarations_tests.txt` (`census-r1.log:3934`). It replays the failing seed first and should pass after R1; keep or delete it deliberately.
- **Concurrent edits:** between 03:30 and 03:37 another process edited ten files in `macros`, `prattail`, `rholang-runtime` and `docs`. None is in `mettail-elab`, so the line numbers above hold.
- Progress note recorded on `rholang14-f1r3lang-working-revision` as `claude-m1-rca-d`. Scratch scripts and logs are in [SCRATCHPAD]/rca-d/.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/schema.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/schema/stored_layouts.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/schema/stored_layouts_tests.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/theory_compile/rewrite_family/tests.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rewrite_extension/property-maps/StoredLayoutImageTransport.json
