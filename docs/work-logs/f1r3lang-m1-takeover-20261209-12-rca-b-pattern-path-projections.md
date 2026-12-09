> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only analysis agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of gate G1 (repairs d). Repair B1 and repair S1 are applied by the main thread. Decisions D1 to D3 are reported to the owner.

# Cluster B root-cause report (rholang-runtime, 18 tests): two causes

Both causes are product defects, and both repairs stay inside `rholang-runtime`. I compiled nothing and edited nothing, so the repair effects below are predicted from code reading and still need a run.

- `R` = `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust`, `RT` = `R/rholang-runtime/src`.
- 14 of 18 tests were rerun in isolation with the prebuilt binary; logs are in `[SCRATCHPAD]/rca-b/`. The four `generated_*` proptests in `selected_projection.rs` were not rerun; the census shows the same mismatch for them.
- Line numbers refer to file states of 2026-12-04/05, still unchanged at 03:35 local today. Other files in the tree were being modified at 03:30-03:32.

## B1: `prepare_pattern` refuses Source-valued parses (4 tests)

Tests: `language_install::tests::{host_capture_budget_counts_repeated_pattern_occurrences, pattern_preparation_rejects_ambiguous_structural_meanings, prepared_pattern_root_admission_rejects_another_category, repeated_flt_hole_matches_once_and_rejects_unequal_occurrences_atomically}`.

1. **Reproduced:** yes, all four. `RT/language_install.rs:9808:9`, `:7232:9` and `:8479:14` report `Reflection(SourceValuePublication)`. `:9065:18` reports `rho:mettail:flt:pattern: dynamic syntax reflection failed: source value has no portable projection`.
2. **Root cause, class (a) product defect:** `prepare_pattern` (`RT/language_install.rs:2351-2356`) calls the unbudgeted `dynamic_template_hole_categories` and `dynamic_syntax_to_ground_term`. Their `DynamicValue::Source` arm needs a budget and otherwise returns `SourceValuePublication` (`R/rholang-codegen/src/dynamic_reflection.rs:167-170`).
   - Parses of text pieces are Source-valued; hole-only patterns are not, so the hole-only pattern tests pass.
   - All four fixtures are `language/2` values with the StructuralOnly profile (`RT/language_install.rs:4207-4335`).
   - The construct path already selects the budgeted reflectors for that profile (`:2158-2159`, `:2236-2264`); the pattern path does not.
3. **Origin:** `e614f1d5` (2026-12-01, "Preserve raw reduction projections and native input shapes") made parses Source-valued. The refusal is from `26d19adf` (2026-12-01). The tests date from `f050b292` (2026-09-02). The uncommitted tree repaired only the construct path.
4. **Repair:** replace `RT/language_install.rs:2351-2356` with:
```rust
let structural = language.language_core().theory.profile
    == mettail_grammar_core::TheoryProfileV1::StructuralOnly;
let limits = self.service.policy().semantic_service;
let mut work = 0;
let mut cancel = || false;
let mut budget = mettail_rholang_codegen::ReflectedCodecBudget::new(
    &mut work, limits.execution.work, limits.boundary_payload_bytes, &mut cancel);
let mut recognized = None;
for parse in parses {
    let categories = if structural {
        dynamic_template_hole_categories_with_budget(&parse.syntax, holes.len(), &mut budget)
    } else {
        dynamic_template_hole_categories(&parse.syntax, holes.len())
    }
    .map_err(LanguageFltConstructionError::Reflection)?;
    let ground = if structural {
        dynamic_syntax_to_ground_term_with_budget(&parse.syntax, core, &hole_names, &mut budget)
    } else {
        dynamic_syntax_to_ground_term(&parse.syntax, core, &hole_names)
    }
    .map_err(LanguageFltConstructionError::Reflection)?;
    // `match &recognized { .. }` (old lines 2357-2365) stays unchanged
}
```
   Proving tests: the four above.
5. **Size and risk:** S (about 18 lines), low risk, `rholang-runtime` only.
6. **Owner decision:** text-bearing receive patterns on theory-bearing (Oslf) languages stay refused, as now.
   - The raw path must not be extended to them: a raw ordinary pattern can never match stored-form data, so it would fail silently.
   - If M1 needs them, the repair is a pattern mode of `publish_source` (size M, not designed here).
   - No cluster B test needs it, and neither does the node test in `prepared_route_tests/projection.rs`.

## B2/B3/B4: positional constructors are published under stored heads (14 tests, one cause)

- **B2 (4):** `RT/language_install/tests/predicate_where.rs:737:5` (`DontKnow`, expected `Sat`), `:843:13`, `:126:9` (`Sat`, expected `DontKnow`); `RT/semantic_service/predicate/carrier_tests.rs:262:90` ("action outcome").
- **B3 (9):** `RT/language_install/tests/selected_projection.rs:208:13` (ContentKey mismatch), `:315:9`, `:699:5`, the four `generated_*` proptests; `RT/semantic_service/wire/tests/projection.rs:103:17`, `:415:13`.
- **B4 (1):** `RT/language_install.rs:6871:9`.

1. **Reproduced:** yes for 10 of the 14 (all except the four proptests).
2. **Root cause, class (a) product defect in the uncommitted publisher; B2 and B4 are class (d) consequences.** `publish_source` gives every authored constructor the head `^stored/1/<layout>` (`RT/installed_flt/source_publication.rs:445-460`). Everything else on the M1 path uses the ordinary constructor form:
   - **Kernel outputs:** rule outputs are ordinary constructor nodes, and `reflect_roots` emits the ordinary label (`RT/installed_flt.rs:1861-1894`, `:2370`).
   - **Kernel identity (B3):** the kernel keeps the two forms distinct (`R/dovetail-runtime/src/semantic_transition_kernel.rs:8535-8547`, `:10356-10363`), so a projection output never equals a literal construction.
   - **Carrier refusal (B3 `:699`):** `theory_positional_native_view` answers `InvalidImageEvidence` for a stored operator (`:11879-11928`), so the expected `Refuted(RequestRejected)` is not produced. This one is from code reading only.
   - **Role selection (B2):** `select_role` and `select_projected_observation` compare `head.label()` with constructor names (`RT/semantic_service/predicate.rs:35`, `:115`). The role is not selected, or an overlap is not detected.
   - **Legacy admission (B4):** `DynamicSyntaxAdmission` knows no stored label (`R/rholang-codegen/src/dynamic_admission.rs:249`; used at `RT/language_install.rs:1699`, `:1708`, `:2269`).
   - The adapter already defines when the ordinary form is valid: no argument plan, or `plan.whole` (`RT/installed_flt.rs:1054-1098`, `:1441-1471`; `RT/installed_flt/argument_plan.rs:763-800`).
3. **Origin:** by reading `git diff HEAD`, the committed construct path refuses Source values since `e614f1d5`. The uncommitted edit (`RT/language_install.rs:2160-2235` plus the untracked `source_publication.rs`) replaced that failure with this mismatch. Last recorded passes are 2026-11-14 (where/carrier tests) and 2026-11-17 (selected_projection tests) in `R/formal/rocq/runtime_grammar/evidence/`. I found no pass record for B4 or the two wire tests.
4. **Repair S1 (recommended):** publish the ordinary label when the selected authored row is exactly the positional carrier. All product edits are in `RT/installed_flt/source_publication.rs`.
   (a) Add after `source_layout` (ends at line 253), in the same `impl`:
```rust
fn ordinary_label<C: FnMut() -> bool>(&self, layout: u32, budget: &mut ReflectedCodecBudget<'_, C>)
    -> Result<Option<&'a str>, InstalledFltError> {
    let Some(row) = self.bindings.image.stored_layouts.get(layout as usize) else { return Ok(None) };
    let StoredLayoutOrigin::Authored { constructor, .. } = row.origin else { return Ok(None) };
    let Some(binding) = self.bindings.constructor_by_id(constructor, budget)? else { return Ok(None) };
    let plan = self.bindings.argument_plans.get(constructor.0 as usize).and_then(Option::as_ref);
    if plan.is_some_and(|plan| plan.whole.is_none()) { return Ok(None); }
    let whole = plan.and_then(|plan| plan.whole.as_ref());
    let sorts = whole.map_or(&binding.signature.domain, |whole| &whole.sorts);
    budget.charge(row.fields.len(), 0)?;
    let positional = binding.signature.grammar.is_some()
        && binding.signature.codomain == row.result_sort
        && row.fields.len() == sorts.len()
        && row.fields.iter().zip(sorts).enumerate().all(|(index, (field, sort))| {
            !field.shape.optional
                && matches!(field.shape.kind, SourceSemanticFieldKind::Term(_)
                    | SourceSemanticFieldKind::Collection { .. } | SourceSemanticFieldKind::Text)
                && field.nominal_sort == Some(*sort)
                && field.argument_ordinal.map(|ordinal| ordinal as usize)
                    == Some(whole.map_or(index, |whole| whole.ordinals[index]))
        });
    Ok(positional.then_some(binding.label))
}
```
   (b) In the Term arm, replace the tuple at lines 454-459 with:
```rust
let label = match self.ordinary_label(layout, budget)? {
    Some(label) => {
        budget.charge(label.len(), label.len())?;
        label.to_owned()
    },
    None => ReflectedStoredField::Outer { layout }.encode(budget)?,
};
(label, fields, StoredChildren::Fields { layout, slot: 0, value: false }, sort)
```
   (c) In the fill category check, replace the `None` arm at lines 637-639 with:
```rust
None => {
    admission.admits_category(fill, &self.fingerprint, *category)
        || self.bindings.constructor(sort, head.label(), budget)?.is_some_and(|binding| {
            binding.signature.grammar.is_some_and(|grammar| grammar.category == *category)
        })
},
```
   - **Why (c) is needed:** after (b), a constructed value can be an ordinary head over stored children (`named v` becomes `Named(^free..)`). The legacy automaton rejects that, which would break the currently passing `RT/language_install/tests/source_publication.rs:359`. The typed admission at line 647 still checks the whole fill.
   - **Unchanged:** child obligations and the final re-admission at line 746. Rows with optional, scope, guest, guard or payload-text fields, and all generated roles, keep stored heads.

   (d) Test realignment. None of it weakens a committed test.
   - **`RT/language_install.rs`:** revert three uncommitted hunks.
     - Delete the helper `assert_regex_group_forwards_literal` (4667-4724).
     - At 4785-4804 restore `assert_eq!(context.view(&outputs[0].term, &mut budget).expect("view").expect("closed head").label(), label);`.
     - At 5463-5478 restore `assert_eq!((head.label(), head.children().len()), (label, arity));`.
     - Keep the `regex_semantic_test_input` hunk (4564-4599).
   - **Untracked `RT/language_install/tests/source_publication.rs`:**
     - Delete `selected_recipe` (172-190) and its two uses (355, 418).
     - Change line 447 to `prop_assert_eq!(&source_expected, &expected);`.
     - Lines 367, 372, 408 and 468 stay as they are.

   Proving tests: the 14 above, plus the node test `actual_named_projections_and_reverse_typed_holes_use_public_route`.
5. **Size and risk:** product S (about 40 lines in one untracked file); M with the test realignment. Risk is medium:
   - It changes the public form of every positional constructor on theory-bearing languages relative to the uncommitted tree; that is the form the committed tests expect.
   - `Zero`, `Pair`, `Named`, `C` and `D` becoming ordinary in the publication tests is inferred from their declarations, not from the image.
   - Crates: `rholang-runtime` only, so no heavy rebuild.
6. **Owner decisions:**
   - **D1, canonical public form.** S1 reverses the chain's recorded oracle correction (`R/docs/work-logs/2026-12-03-installed-source-publication-result.md:88-91,114-116`; `R/formal/rocq/rewrite_extension/property-maps/InstalledSourcePublicationResult.json`, entries `remaining[2]` and `implementation.regex_oracle_correction`). It adds no representation equivalence and changes no kernel identity.
     - The alternative, keeping stored heads everywhere, needs changes in `predicate.rs`, the kernel native view and the legacy admission automaton.
     - It must also relax 9 committed tests and the node public-route equality (`[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/api/repl_grpc_service/prepared_route_tests/projection.rs:176-196,251,272`).
     - `R/docs/design/plans/gslt-projection-rules.md:476-483,598` gives no ground for that.
   - **D2, constructors with several authored rows.** S1 publishes the ordinary label for each positional row, so the row index is not visible in the public term. To keep it, restrict (a) to constructors with exactly one authored row. The fixture constructors of the 14 tests have one production each, but I did not count their image rows. Multi-row positional constructors would then keep the mismatch.
   - **D3, fill check.** Edit (c) widens the fill category check for ordinary constructor heads. The typed admission stays as the bound.
   - **D4, formal.** No new proof. `R/formal/rocq/rewrite_extension/theories/InstalledSourcePublication.v:6-18` is parametric in `row_head`, so its laws are unaffected. The JSON entries and the work log need an amendment note.
   - **Latent, not needed by the 18 tests:** `predicate.rs:35,115` still cannot select a role whose input constructor has no positional carrier.

## Notes for other clusters

- `semantic_service::wire::tests::explicit_display_projects_checked_regex_pattern_to_host_string` (`Undetermined(InvalidImageEvidence)`) shows the stored-operator signature. S1 probably repairs it; not traced.
- The Regex `Reflection(PayloadByteLimit)` group fails on the same new construct path, but from another defect; not traced.
- So does `semantic_service_rejects_cross_owner_and_wrong_sort_inputs_before_kernel_execution` (`language_install.rs:4920`, "native literal carrier"); not traced.
- The census run created the untracked seed file `R/rholang-runtime/proptest-regressions/language_install/tests/selected_projection.txt`. My isolated runs wrote no file in either repository.

## Verification after the batch

- The 18 cluster tests.
- `language_install::tests::source_publication::` (four slow `generated_installed_*` tests, 2-5 minutes each, and `collection_binding`).
- The two Regex oracle tests named in (d).
- `installed_flt::complete_stored_tests` and `installed_flt::stored_field_tests`.
- `selected_projection::generated_projection_rejects_foreign_handles_and_wrong_guest_membership`.
- `installed_regex_literal_fill_preserves_direct_scalar_category`.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/installed_flt/source_publication.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install/tests/source_publication.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/installed_flt.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/semantic_service/predicate.rs
