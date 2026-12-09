> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only analysis agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of gate G1 (repairs d). Test 1 concerns an old-base cost form and is recorded only (plan rule 12).

# Cluster C root-cause report: 5 tests in `rholang-runtime`

Four tests need a small test-side repair and one is recorded only; none needs a product change. Nothing was compiled and no repository file was touched, so the repairs are designed by reading and have not been run. All five failures reproduce in isolation at the census panic lines.

**The charge that grew** is one call: `budget.charge(prepared.observation_slots, prepared.observation_bytes)` at AP:1109, the prepared-descriptor observation tariff (`R/prattail/src/wpda_owned/backend_admission.rs:405-421`). For the small Regex fixture it is 182,287 bytes and 9,880 work units. For the full Regex fixture it is 23,566,262 bytes and 1,030,894 work units, against 16,773,067 remaining bytes. It is intended for binding construction since d83e4391, and it is also the cause of the other cluster's `Reflection(PayloadByteLimit)` failures.

| # | Test | Class | Origin | Repair | Size |
|---|---|---|---|---|---|
| 1 | `host_profile::tests::compiled_compound_provider_binds_exact_typed_inverse_roster` | test defect; old-base cost form | 1a9b78f5 | recorded, not repaired | - |
| 2 | `...installed_flt_bindings_allow_repeated_productions_without_duplicate_entries` | (c) fixture | d83e4391 | one test line | S |
| 3 | `...installed_flt_bindings_charge_setup_and_lookup_without_resetting_work` | (b) stale expectation | d83e4391 | test + test-only accessor | S |
| 4 | `...semantic_service_rejects_cross_owner_and_wrong_sort_inputs_before_kernel_execution` | (c) fixture, exposed by uncommitted edit | uncommitted | test fixture | S |
| 5 | `...semantic_service_preserves_declared_tight_limit_without_partial_outputs` | (b) stale expectation | d83e4391 (by reading) | test | S |

Every proposed edit is in `rholang-runtime` only, so no `languages` rebuild is forced. `R` = `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust`. LI = `R/rholang-runtime/src/language_install.rs`, IF = `R/rholang-runtime/src/installed_flt.rs`, AP = `R/rholang-runtime/src/installed_flt/argument_plan.rs`, SP = `R/rholang-runtime/src/installed_flt/source_publication.rs` (untracked), HP = `R/rholang-runtime/src/host_profile.rs`. gdb traces are in `[SCRATCHPAD]/rca-c/`.

## 1. Host profile (recorded, not repaired)
- **Reproduced:** yes, HP:643.
- **Cause:** the test installs with `install_compound_host_profile_v2` (HP:521-529), then authorizes with the V1 call `authorize_host_profile` (HP:643-645). `R/grammar-core/src/installed/host_profile.rs:533-538` returns `WrongProfileVersion` for every compound handle. The sibling `scalar_and_compound_host_profile_epochs_are_separate` (HP:683-739) asserts that refusal and passes.
- **Origin:** test added by 1a9b78f5 (2026-10-26 14:03:27, "[agent] Integrate M1 language services with the standalone node runtime"). The guard came one commit earlier in 411aed8e (2026-10-26 14:03:05, "[agent] Integrate checked semantic execution and binder rewrite families"), so the test cannot have passed since it was added.
- **Scope:** the compound provider's roster (HP:35-57) holds only cost-signed, CostSig and CostStack routes and serves only the funding projection. This concerns only old-base cost forms.
- **If wanted anyway:** change HP:644 to `authorize_compound_host_profile_v2` (S, test-only).

## 2. Repeated productions
- **Reproduced:** yes, LI:5877, `InconsistentBinding("missing source argument alternative")`.
- **Cause:** LI:6005-6009 clones `productions[0]` with its typed `authored` rule but does not add it to `grammar.wpda_original_occurrences`. Plan construction observes one action per receipt occurrence, so production 12 gets no alternative, and AP:1266-1268 refuses because the production is typed. `R/docs/architecture/authored-action-occurrences.md` says a failed typed association never retries the positional path.
- **Origin:** d83e4391 (2026-11-22 14:44:38 -0500, "Build checked installed argument plans and preserve source types"). The test (c43e1468, 2026-09-07) predates typed contexts and the receipt. Last recorded pass: `R/formal/rocq/runtime_grammar/evidence/20261117-optional-grammar-r1/tests-r5-0.log:1622`.
- **Repair:** insert `repeated.authored = None;` after LI:6008. The copy is then source-less and takes the positional path (AP:1287-1295, AP:802-874). No layout recomputation is needed: `check_stored_layout_bindings` (IF:167-201) and stored-layout validation (`R/grammar-core/src/stored_layout.rs:85-97`) are row-driven. Passing precedent: the "mixed" case of `installed_flt::argument_plan_tests::generated_alternative_agreement` (`argument_plan_tests.rs:700-716`). Proof: the test itself.
- **Size/risk:** S, low.

## 3. Charge schedule (189793 vs 498)
- **Reproduced:** yes, LI:6168.
- **Cause:** a trace of all 322 byte-charging calls sums to 189,793: 498 for the index schedule (IF:283-347), 182,287 in the tariff charge at AP:1109, and 7,008 for plan slots. `InstalledFltBindings::new` builds argument plans under the same budget (IF:396). d83e4391 corrected the sibling `installed_flt::optional_grammar_tests::mixed_index_preserves_complete_reservations_and_cancellation` to `index_bytes + plan_bytes` (`optional_grammar_tests.rs:101-115`), but validated with the selector `installed_flt::`, which excludes this test (`R/formal/rocq/rewrite_extension/property-maps/InstalledArgumentJoin.json`, runtime-r2 and r3).
- **Origin:** d83e4391. AP and the prattail tariff files are unmodified in the working tree.
- **Repair, part 1:** add after IF:416, inside `impl InstalledFltBindings`:
```rust
/// Test-only: payload reserved by argument-plan construction alone.
#[cfg(test)]
pub(crate) fn argument_plan_payload_bytes(&self, installed: &InstalledLanguage) -> usize {
    let mut work = 0;
    let mut cancel = || false;
    let mut budget = ReflectedCodecBudget::new(&mut work, u64::MAX, usize::MAX, &mut cancel);
    argument_plan::build_plans(installed, &self.constructors, &mut budget)
        .expect("the retained roster already admitted these plans");
    usize::MAX - budget.finish()
}
```
- **Part 2:** at LI:6164-6167 rename `exact_payload` to `index_bytes`, then replace LI:6168 with:
```rust
let plan_bytes = bindings.argument_plan_payload_bytes(&installed);
assert!(plan_bytes > 0, "typed Regex terms retain argument plans");
let exact_payload = index_bytes + plan_bytes;
assert_eq!(1_000_000 - remaining, exact_payload, "index schedule plus argument-plan reservation");
```
- **Part 3:** at LI:6209 iterate `[index_bytes - 1, exact_payload - 1, exact_payload]`, and keep the `12 * image.constructors.len() - 1` assertion (LI:6221-6225) only when `allowance < index_bytes`. LI:6169-6208 stay valid.
- **Size/risk:** S, low. The cancellation loop (LI:6178-6196) will run about 2,100 partial setups (estimated 5 to 10 s) and exercise every cancellation point of plan construction.

## 4. Cross-owner and wrong-sort inputs
- **Reproduced:** yes, LI:4920, `SourceAdmission(InvalidSelection("native literal carrier"))`.
- **Cause:** for source `true` at category `Bool` (carrier `bool`), the trace shows only engine action (category 1, rule 2): `literal` then `decode_token(token 14, "true")`, never `reduce`. That is the synthetic native-literal row (`R/prattail/src/wpda_owned/actions/provider.rs:314-338`, run at 1281-1298), not `BTrue`. Elaborated terminals carry `TokenDecoder::Unit` (`R/mettail-elab/src/schema.rs:5297-5308`), so the leaf is `Unit`. The new `publish_source` emits `^dynamic-unit` at the Bool sort (SP:680-682), re-admits its own result (SP:746), and IF:1105-1123 refuses it; LI:2166 maps the error. The old path returned the same `^dynamic-unit` leaf unchecked, so the test's "valid term of a different installed sort" was never valid at Bool. The refusal is the edit's stated behavior (`R/docs/work-logs/2026-12-03-installed-source-publication-result.md:38,49`).
- **Origin:** uncommitted (LI:2160-2234 and SP). Whether it passed at HEAD is not determined. By reading it would fail at LI:4940, because constructor parses carry `DynamicValue::Source` (e614f1d5) and the committed reflection refuses them (26d19adf).
- **Repair:** replace LI:4912-4920 with a canonical native Boolean of that sort:
```rust
let owner = grammar_fingerprint_label(installed.commitment().language_fingerprint);
let wrong_sort = mettail_rholang_codegen::reflect_ground_term_par(
    &dynamic_syntax_to_ground_term(
        &mettail_grammar_core::DynamicValue::Boolean(true),
        installed.core(),
        &BTreeMap::new(),
    )
    .expect("native Boolean value of a different installed sort"),
    &owner,
);
```
  The passing test `installed_flt_adapter_native_carriers_and_malformed_inputs_are_exact` (LI:5587-5627) shows this value is admitted at Bool and refused elsewhere with "native literal carrier", which maps to `InvalidSelection` (`semantic_service.rs:213`).
- **Size/risk:** S, low to medium. The rest of the test (LI:4921-4958) could not be exercised because it panics first.

## 5. Declared tight limit
- **Reproduced:** yes, LI:4661.
- **Cause:** the first operation reaches work 685, then `prepare_semantic_results` (`R/rholang-runtime/src/semantic_service.rs:739`) builds the adapter and AP:1109 charges 9,880 units against 4096. `WorkLimit` is returned before the kernel starts, so `kernel_work` is `None`. The assertions at LI:4643-4660 still pass.
- **Measured schedule** (default limits, the passing sibling `semantic_service_executes_regex_reductions_and_observations_with_one_budget`): adapter setup runs from 685 to 16,156, the kernel stage ends between 16,291 and 16,369, and totals are 18,710 to 21,150. The test's meaning holds for a ceiling in [16,369, 18,709]. The tight-limit run matches the default run unit for unit over its first 275 charges.
- **Origin:** d83e4391 by code reading (the charge is unconditional for typed fixtures at that commit). No recorded run of this test exists in the evidence tree.
- **Repair:** derive the ceiling instead of fixing it. Name the fixture token `default_token`, bind the five pairs of LI:4618-4631 to `operations`, and before LI:4610 add:
```rust
let mut tight = u64::MAX;
for (source, operation) in operations {
    let input = regex_semantic_test_input(&runtime, &default_token, source);
    let baseline = runtime.execute_semantic(
        SemanticServiceRequest { handle: &default_token, operation, input: &input,
            limits: SemanticServiceLimits::default() },
        || false,
    );
    assert!(baseline.outcome.is_ok(), "{operation:?}: {baseline:?}");
    tight = tight.min(baseline.work - baseline.kernel_work.expect("kernel ran"));
}
```
  Then set `max_steps = u32::try_from(tight).expect("declared ceiling")` (the field is `u32`) and replace both literals `4096` (LI:4649, 4660) with `tight`. All original assertions stay.
- **Size/risk:** S, low. Justification is the same design text as test 3.

## Other clusters
- `Reflection(PayloadByteLimit)` in the full Regex fixture: same charge at AP:1109, reached through the new adapter at LI:2183. Traced on `regex_gslt::practical_regex_guest_boolean_uses_its_authored_where_projection`.
- `Reflection(SourceValuePublication)` on the pattern path, by reading only: `prepare_pattern` still uses the committed reflection that refuses `DynamicValue::Source`; only construction was connected to source publication.

## Owner decisions
1. **Per-call tariff.** Every adapter construction pays it, about 15,500 work units for the small fixture and 23.5 MB for the full one. Keeping it means tests 3 and 5 change as above and the full-Regex cluster stays blocked; changing it touches modeled accounting (`InstalledArgumentJoin`). The repairs for 3 and 5 are measurement-derived, so they hold either way.
2. **`true` in a `bool`-carrier category decodes to `Unit`** and public construction now refuses it. Fixing that is a prattail or mettail-elab change (heavy rebuild, modeled semantics). The test repair above avoids it.
3. **Test 1:** record only, or take the one-line fix.
4. **Optional:** `GrammarCoreV1::validate` (`R/grammar-core/src/core.rs:190-205`) admits a typed production with no receipt occurrence; bindings refuse it later.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/installed_flt.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/installed_flt/argument_plan.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/installed_flt/source_publication.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/host_profile.rs
