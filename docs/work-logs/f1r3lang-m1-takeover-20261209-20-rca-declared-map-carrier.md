> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> Author: a briefed read-only subagent of the takeover session. The text is the report of that subagent.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Report received on 2026-12-09. Applied in gate g1i: `prattail/src/grammar_core_bridge.rs` `lower_carrier` maps `HashMapLit<` to the Map carrier. `declared_map_categories::generated_declared_map_original_parse` passes.

## Declared Map test: root cause and draft repair

**Root cause:** `lower_carrier` in `prattail/src/grammar_core_bridge.rs` (lines 372-378) recognizes `HashMap<` but not `HashMapLit<`. The parser (`ast/src/language/parse.rs:584-613`) rewrites every declared `Map` from `HashMap<K,V>` to `mettail_runtime::HashMapLit<K,V>` before that function runs. So every macro-declared Map falls through to `HostOpaque` (line 393), and Core loses K and V. HEAD and the WIP ref have the same bug. The new synthesis check is the first code that reads this carrier, which is why the test now fails.

I edited no repository file and ran no cargo, rustc or make. Tags: [V] means I read it on disk or ran it; [I] means inferred.

### 1. Which return fires: line 685
- **Run [V]:** the target panics at `declared_map_categories.rs:89` with `AbsentNativeObservation(3)`.
- **Data [V]:** I decoded the GrammarCoreV1 bytes embedded in the test binary (`[SCRATCHPAD]/rca-dmc/decode_categories.py`, output in `decode_categories.log`). The categories are:
  - 0 `Key`: Dynamic
  - 1 `Value`: Dynamic
  - 2 `Boxed`: Dynamic
  - 3 `Map`: `HostOpaque { stable_name: "mettail_runtime::HashMapLit < Key, Value >" }`

  So category 3 is Map, as you guessed.
- **Code path [V]:**
  - `grammar_core_bridge.rs:87-93` binds authored index i to `CategoryId(i)`.
  - The error is not `MissingCategoryBinding`, so the lookups at lines 672-683 succeeded.
  - The carrier is `HostOpaque`, so the let-else at 684-686 returns at line 685. Lines 688 and 693 need a `Collection` carrier, so they are never reached.
- **Line 572 cannot fire [V]:** `synthetic.rs:437-457` calls `literal_label` only for categories that have a native type and no collection. `Key`, `Value` and `Boxed` have no native type (`authored_capture.rs:340-343`), and `Map` has a collection.
- **`collection_element_for_category` for Map [I]:** it returns `Key`. Map's declaration has a collection, and its element observation comes from `element_ident_from_native_type` (`model.rs:1130`) on the rewritten type, whose first argument is `Key`.

### 2. Which side is wrong: the macro's Core
- Task 14805's body says "macro authority is the second native-type argument".
- The 2026-12-04 work log says "The owned recipe reads the same categories from the admitted Core carrier."
- The 14805 evidence file `source-correspondence.json` assumes "Core retains value directly." The macro Core breaks that assumption. 14809 never touches Core.
- In the model, `failed_value_lookup_refuses` makes refusal the specified outcome when V is missing. So the new check is correct.
- The test is correct too: the property map says it covers `exact_source_adapters`, and its expected result is "Exact descriptors retain both categories."
- grammar-core agrees: `native_type.rs:41-46` treats `HashMapLit` as a Map collection. The other new readers (`semantic_roster.rs:429`, `provider.rs:560`, `semantic_keys.rs:106`) and the existing check at `stored_layout.rs:397` also require a `Collection` carrier.

### 3. Repair
The patch is `[SCRATCHPAD]/rca-dmc/repair.patch`. It adds one row to `lower_carrier`'s table, with a comment:
```rust
        // `parse_types` rewrites a declared Map's `HashMap<K, V>` to the
        // `mettail_runtime::HashMapLit<K, V>` wrapper before this bridge runs.
        // The wrapper is the same Map carrier, so Core keeps both K and V.
        ("HashMapLit<", core::CollectionKind::Map, 2),
```
- `git apply --check` passes, and `rustfmt --check` passes on a scratch copy [V].
- A Python copy of the function (`lower_carrier_model.py`) gives the same `HostOpaque` as the decoded bytes before the change, and `Collection{Map, "Key", Some("Value")}` after [V, model only]. Lines 687-693 should then pass [I].
- Not checked: whether the test's later assertions (descriptors, parsing) pass.

Existing tests that cover the changed function, and why the repair should not break them:
- **`prattail` lib `grammar_core_bridge` tests:** their only collection is a Bag, and the new row matches only `HashMapLit<…>` with exactly two arguments [V].
- **`macros` lib `every_compile_time_grammar_has_a_lossless_structural_language3_value`:** it covers every grammar in the inventory. Rholang's and the calculator's Maps change to `Collection{Map, Proc, Proc}`. The round trip uses derived serde, which preserves every carrier variant. The structural theory has no sorts or layouts, and `GrammarCoreV1::validate` does not read carriers [V], so the test should still pass [I].
- **`macros` lib `owned_synthesis_matches_original_*`:** its `HashMap<Int,Bool>`, `HashSetLit` and `PathMapLit` carriers do not change [V].
- **`semantic_adapter` tests (their fixture uses `HashMapLit<Proc,Proc>`):** neither validation nor the scalar host profile reads non-scalar carriers [V].
- **`owned_engine_parity` binary:** only the declared-Map fixture has a Map, and its other three tests never read Core [V].
  - A full run of the existing binary gave 28 passed and 3 failed [V]: the target, plus `owned_and_generated_engines_drive_the_same_walker_to_real_terms` and `typed_unary_publication_generated_and_owned_input_contract`.
  - Those two have no Map in their fixtures. Their source file `support/owned_engine_parity.rs` changed at 06:01, after the binary was built at 05:45. They are unrelated to this bug.
- No test pins a grammar fingerprint value [searched; I].

The fix is in product code. The formal model already states this behavior as a premise: `exact_source_adapters` takes `left = Some d` and `right = Some d`. No Rocq change is needed (ruling D9). `source-correspondence.json` should list `lower_carrier` as the macro-side producer of the Core carrier; I did not edit it.

### 4. Commands to confirm, once the build is free
```
cd [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust
git apply [SCRATCHPAD]/rca-dmc/repair.patch
cargo test -p macros --test owned_engine_parity -- --exact declared_map_categories::generated_declared_map_original_parse --nocapture --test-threads=1 2>&1 | tee [SCRATCHPAD]/rca-dmc/after-target.log
cargo test -p macros --test owned_engine_parity 2>&1 | tee [SCRATCHPAD]/rca-dmc/after-parity.log
cargo test -p prattail --lib grammar_core_bridge 2>&1 | tee [SCRATCHPAD]/rca-dmc/after-prattail.log
cargo test -p macros --lib -- every_compile_time_grammar_has_a_lossless_structural_language3_value owned_synthesis_matches_original semantic_adapter 2>&1 | tee [SCRATCHPAD]/rca-dmc/after-macros-lib.log
rustfmt --check prattail/src/grammar_core_bridge.rs
```
For the full parity run, expect 29 passed, with only the two failures above still failing.

I added progress note 32600 to task 14805 (`mettail-m1-declared-map-value-category`) in pgmcp. All other drafts and logs are in `[SCRATCHPAD]/rca-dmc/`.
