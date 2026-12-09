> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> Author: a briefed read-only subagent of the takeover session. The text is the report of that subagent.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Report received on 2026-12-09. Both patches applied unchanged (hashes verified). Gate g1i: the new regression test passes. The node gate decides the public Regex route.

## Pattern publication: report

**Files written: none.** Read-only mode forbids creating files, /tmp included. Save the two appendices yourself:
- Appendix A → `pattern-publication/repair.patch`. SHA-256 `8aeeec0dedd8c9c8fc8c0023feab8c7a02d004b78f68c55aa658645498cec537`, 492 lines.
- Appendix B → `pattern-publication/regression-test.patch`. SHA-256 `ac96bedbcba6aedefee625568877438a65ae0211901c4e45705cfa666dd7fd60`, 162 lines.

Each hash covers the text between the fences, ending with a newline.

**What was checked:**
- Both patches pass `rustfmt --edition 2021 --check` (repo config, via stdin).
- Both pass `git -C R apply --check` against the current dirty tree, where `source_publication.rs` is untracked.
- No cargo, rustc or make was run, so nothing has been compiled or tested.

R = mettail-rust, N = f1r3node-rust-f1r3lang. V = verified on disk, I = inferred.

### Q1. The published forms
**Kernel results.** The four receives (fixture lines 600/624/638/652, V) see results from `observe-relation` (line 517). These go through `reflect_roots` (`installed_flt.rs:1839`), V:
- constructors: `context.assemble(binding.label, ..)` (:2413);
- literals: `encode_dynamic_native_label` plus `assemble(label, [])` (:1938-1965).

`assemble_positional_node` (`rho_net_lower.rs:3137-3179`, V) builds each node as G[label, marker, children]:
- the list is `EList[GPrivate(reflect_tag(fp,label)), ^gnd|^nog, children..]`;
- the marker is present only for marked labels;
- the node is `new_elist_par(.., lf, false, None, lf, false)`.

**Result shapes** (V for the builders, I for the composition):
- `doneText(t)` = G[DoneText, ^gnd, G[^dynamic-text:<utf8-hex>]]
- `donePattern(p)` = G[DonePattern, ^gnd, ⟦p⟧]
- `doneMatch(found(2,6,t))` = G[DoneMatch, ^gnd, G[MatchFound, ^gnd, G[^dynamic-integer:2], G[^dynamic-integer:6], G[^dynamic-text:..]]]

For these exactly positional rows the kernel form equals the `construct` form, V. `authored_regex_terminal_judgments_observe_all_result_categories_without_actions` (`regex_gslt.rs:722-791`) asserts `cmp == Equal` for all three constructors. It passed: `[SCRATCHPAD]/named-g1z-rt.log` line 26.

**Pattern-mode forms.** Write P = `new_elist_par(.., [], true, None, [], true)`, W = Wildcard, F0 = FreeVar(0). Every pattern has free_count 1 and no guards:
- `donePattern(${pattern:Pattern})` → P[DonePattern, W, F0]
- `doneMatch(found(2,6,${found:Text}))` → P[DoneMatch, W, P[MatchFound, W, G[^dynamic-integer:2], G[^dynamic-integer:6], F0]]
- `doneText(${output:Text})` → P[DoneText, W, F0]

Hole-free leaves come from the same walk and the same leaf writer as the results. The pattern nodes have the `reflect_flt_pattern` form (`rho_net_flt.rs:280-300`). V for the code, I for the values.

### Q2. B1's claim
B1 (`language_install.rs:2354-2356`) says a raw pattern "can never match a value in the published form". **It is partly wrong** (V):
- **Exactly positional rows:** publication uses ordinary labels, the same leaf writer and `assemble_positional_node`. Here the raw form is the published form.
- **`^stored/1/<layout>` rows:** the claim holds.
- **The real blocker:** the portable reflectors refuse Source values (`SourceValuePublication`, `dynamic_reflection.rs:62`, leaf 14785). That is the node error. The patch corrects the comment.

### Q3. The repair (Appendix A)
1. **`rho_net_flt.rs`:** moves the `PatternWalk` node build, unchanged, into `assemble_pattern_node`. Both pattern routes now share one builder.
2. **`reflected_codec.rs`:** adds `ReflectedPositionalContext::assemble_pattern`, charged to the budget like `assemble`.
3. **`source_publication.rs`:** `publish_source` becomes `publish_selected(.., SourceHoles::Fill)`. The new `publish_source_pattern` runs the same event walk in `Bind` mode:
   - Each hole binds a FreeVar at the next pre-order level. A repeated hole also gets a `(first, repeat)` guard, and all of this is budgeted.
   - An End above a binder becomes a pattern node.
   - A hole under a collection carrier is refused (C5).
   - The root `to_kernel_at_sort` call is skipped.
   - In Bind mode only binders and pattern nodes set `connective_used`. `payload.rs` builds no connective (V, grep).
4. **`language_install.rs`, `prepare_pattern`:** a theory-bearing language whose first parse is Source-valued uses `publish_source_pattern`. Every alternative parse must also be Source-valued, with equal sort, categories and reflection. Otherwise the result is `AmbiguousPattern`. StructuralOnly and Source-free parses keep the old loop, verbatim.

**Unchanged:** `capture_limit`, `PreparedCapturePlan::compile` (`:1579-1627`), admission, token registration and the portable reflectors.

**Not compiled (I).** I checked on disk:
- the `From` impls (`installed_flt.rs:549`, `source_publication.rs:22,28`);
- the helper signatures (`installed_flt.rs:2439,2458,2584`);
- that `SemanticInputLimits` is Copy (it is used by value in a loop, `language_install.rs:2212-2226`);
- that `let mode` at `source_publication.rs:620` is block-local.

### Q4. Regression test (Appendix B)
Test `practical_regex_typed_receive_patterns_match_observed_relation_results` in `R/rholang-runtime/src/language_install/tests/regex_gslt.rs`. It uses the fixture's four inputs (lines 574-586). For each input:
1. Take the observe-relation result.
2. Call `prepare_pattern`.
3. Call `SubstrateGuardMatcher::get` on the token envelope.
4. Expect exactly one capture.
5. Check that `construct_template` on the capture equals the result.

The test also checks two negatives (another constructor; span 1,4 against 2,6), and that the doneText pattern is exactly P[result tag, W, F0]. I expect it to fail today at `prepare_pattern` and pass after the repair (I, not run).

### Q5. Formal coverage (D9)
The repair restores existing receive patterns and adds no language semantics, so D9 sets no formal obligation (I).
- `formal/rocq/rewrite_extension/theories/InstalledSourcePublication.v` treats `assemble` abstractly over Begin/End events, and both modes are instances of it.
- `formal/rocq/rho_bridge/theories/FltRetainedSetAutomaton.v` models FreeVar/Wildcard matching. Its Rust image is `SubstrateGuardMatcher::get`.
- Optional gap: no theorem says a template's pattern matches exactly its published instances.
- `InstalledSourcePublicationResult.json` holds draft hashes. Refresh it if a check pins `source_publication.rs`.

### Q6. Confirmation commands (not run)
In R:
```
cargo test -p rholang-runtime --lib language_install::tests::regex_gslt::practical_regex_typed_receive_patterns_match_observed_relation_results
cargo test -p rholang-runtime --lib language_install::tests
cargo test -p rholang-codegen --lib rho_net_flt
cargo test -p rholang-runtime --test inline_ddl_demo
cargo clippy -p rholang-runtime -p rholang-codegen --all-targets
```
In N. The form comes from `docs/node/f1r3lang-evaluation.md:238-243`; the test is now at `repl_grpc_service.rs:670`:
```
cargo +nightly-2026-09-03 test --locked -p node --no-default-features --features mettail-frontend --lib rust::api::repl_grpc_service::prepared_route_tests::actual_regex_application_uses_shared_provider_public_route -- --nocapture --test-threads=1
```

### Residual risks (I)
1. **Stored-head rows:** the pattern follows the construct form, and I did not confirm which head the kernel uses for them. None of the four shapes is a stored-head row.
2. **Legacy admission:** `admits_subject` and `admits_captures` still use it. The test exercises both.
3. **Fill mode:** it now resolves the hole sort before the fill, which changes only the order of two refusals.
4. **Multi-hole patterns:** binder order follows the selected events, so a reordered layout fails closed in `compile`.
5. **Transcription:** in Appendix A, the context line from `rho_net_flt.rs:309` ends in 73 `─`. If `apply --check` rejects it, copy that line from the source.

### Appendix A: repair.patch
```diff
diff --git a/rholang-codegen/src/rho_net_flt.rs b/rholang-codegen/src/rho_net_flt.rs
--- a/rholang-codegen/src/rho_net_flt.rs
+++ b/rholang-codegen/src/rho_net_flt.rs
@@ -283,20 +283,13 @@
                         .checked_sub(child_count)
                         .expect("FLT pattern PDA lost a child result");
                     let child_values = values.split_off(first);
-                    let tag = GPrivateBuilder::new_par_from_string(reflect_tag(
+                    let node = assemble_pattern_node(
+                        &term.constructor,
+                        child_values.into_iter().map(|(child, _)| child),
                         self.fingerprint,
-                        &term.constructor,
-                    ));
-                    let mut elements = Vec::with_capacity(child_values.len() + 2);
-                    elements.push(tag);
-                    if is_marked_object_label(&term.constructor) {
-                        elements.push(new_wildcard_par(Vec::new(), true));
-                    }
-                    elements.extend(child_values.into_iter().map(|(child, _)| child));
-                    values.push((
-                        new_elist_par(elements, Vec::new(), true, None, Vec::new(), true),
-                        true,
-                    ));
+                        Vec::with_capacity(child_count + 2),
+                    );
+                    values.push((node, true));
                 },
             }
         }
@@ -304,6 +297,25 @@
         debug_assert_eq!(values.len(), 1);
         Ok(values.pop().expect("FLT pattern PDA produced no result"))
     }
+}
+
+/// One hole-bearing pattern node (C1): the reflected tag, a `Wildcard` in the marker slot of a
+/// marked label, then the already reflected children in order. The P1 walk above and the
+/// pattern mode of installed source publication share it, so both give one pattern form.
+pub(crate) fn assemble_pattern_node(
+    label: &str,
+    children: impl IntoIterator<Item = Par>,
+    fingerprint: &str,
+    mut elements: Vec<Par>,
+) -> Par {
+    debug_assert!(elements.is_empty());
+    let tag = GPrivateBuilder::new_par_from_string(reflect_tag(fingerprint, label));
+    elements.push(tag);
+    if is_marked_object_label(label) {
+        elements.push(new_wildcard_par(Vec::new(), true));
+    }
+    elements.extend(children);
+    new_elist_par(elements, Vec::new(), true, None, Vec::new(), true)
 }
 
 // ── flt_receive_par ─────────────────────────────────────────────────────────────────────────
diff --git a/rholang-codegen/src/reflected_codec.rs b/rholang-codegen/src/reflected_codec.rs
--- a/rholang-codegen/src/reflected_codec.rs
+++ b/rholang-codegen/src/reflected_codec.rs
@@ -377,6 +377,46 @@
             self.fingerprint,
             elements,
         ))
+    }
+
+    /// Assemble one hole-bearing receive-pattern node over already reflected
+    /// children: the node `reflect_flt_pattern` gives a template node above a
+    /// hole. A pattern node is not a value, so its ground bit is false, and it
+    /// keeps no free-name metadata. It is charged as `assemble` is, except
+    /// that its marker slot holds a wildcard instead of a marker tag.
+    pub fn assemble_pattern<C: FnMut() -> bool>(
+        &self,
+        label: &str,
+        children: Vec<(Par, bool)>,
+        budget: &mut ReflectedCodecBudget<'_, C>,
+    ) -> Result<(Par, bool), DynamicReflectionError> {
+        let planning_work = children
+            .len()
+            .checked_add(label.len())
+            .and_then(|units| units.checked_add(1))
+            .ok_or(DynamicReflectionError::WorkLimit)?;
+        budget.charge(planning_work, 0)?;
+        let marked = crate::is_marked_object_label(label);
+        let scalar_bytes = reflected_tag_payload_bytes(self.fingerprint.len(), label.len())?;
+        let element_slots = children
+            .len()
+            .checked_add(2)
+            .ok_or(DynamicReflectionError::PayloadByteLimit)?;
+        // Element-buffer slots, the tag unforgeable, the wildcard, outer expression.
+        let bytes = element_slots
+            .checked_add(2 + usize::from(marked))
+            .and_then(|slots| slots.checked_mul(4))
+            .and_then(|slots| slots.checked_add(scalar_bytes))
+            .ok_or(DynamicReflectionError::PayloadByteLimit)?;
+        budget.charge(bytes, bytes)?;
+        let mut elements = Vec::new();
+        elements
+            .try_reserve_exact(element_slots)
+            .map_err(|_| DynamicReflectionError::AllocationFailed)?;
+        let children = children.into_iter().map(|(child, _)| child);
+        let node =
+            crate::rho_net_flt::assemble_pattern_node(label, children, self.fingerprint, elements);
+        Ok((node, false))
     }
 
     /// Observe a single closed positional head, retaining the original child
diff --git a/rholang-runtime/src/installed_flt/source_publication.rs b/rholang-runtime/src/installed_flt/source_publication.rs
--- a/rholang-runtime/src/installed_flt/source_publication.rs
+++ b/rholang-runtime/src/installed_flt/source_publication.rs
@@ -4,11 +4,22 @@
     RuntimeSourceOrigin, RuntimeSourceProjection, RuntimeSourceViewAdmissionError,
     RuntimeSourceViewEvent, RuntimeSourceViewSite, RuntimeSourceViewValue, StoredLayoutRole,
 };
-use mettail_rholang_codegen::DynamicSyntaxAdmission;
+use mettail_rholang_codegen::{DynamicSyntaxAdmission, FltPatternReflection};
+use models::rust::utils::new_freevar_par;
 use std::collections::BTreeMap;
 
 pub(crate) struct PublishedSource {
     pub value: Par,
+    pub sort: TheorySortId,
+    pub hole_categories: Vec<CategoryId>,
+}
+
+/// The pattern mode of a selected source publication. `reflection.pattern` has the form that
+/// `reflect_flt_pattern` gives a template: a pattern variable at each hole occurrence and a
+/// `Wildcard` marker on each node above one. Each hole-free subterm is the value that
+/// `publish_source` publishes for it.
+pub(crate) struct PublishedSourcePattern {
+    pub reflection: FltPatternReflection,
     pub sort: TheorySortId,
     pub hole_categories: Vec<CategoryId>,
 }
@@ -54,6 +65,57 @@
     base: usize,
     prefix: usize,
     ready: Option<(Par, bool)>,
+}
+
+/// How the selected-source walk publishes a template hole occurrence.
+enum SourceHoles<'f> {
+    /// `construct`: the occurrence is the checked fill of its hole.
+    Fill {
+        fills: &'f BTreeMap<String, Par>,
+        admission: &'f DynamicSyntaxAdmission,
+        limits: SemanticInputLimits,
+    },
+    /// A receive pattern: the occurrence binds the next pattern variable.
+    Bind(SourceBinders),
+}
+
+/// The pattern variables of the pattern mode, in the order of `reflect_flt_pattern`: levels
+/// follow first appearance in the pre-order event stream, a repeated hole binds a new variable,
+/// and a `(first, repeat)` guard records each repetition for the linearity check.
+struct SourceBinders {
+    first: Vec<Option<i32>>,
+    bindings: OccurrenceBuffer<(String, i32)>,
+    guards: OccurrenceBuffer<(i32, i32)>,
+}
+
+impl SourceBinders {
+    fn bind<C: FnMut() -> bool>(
+        &mut self,
+        id: u32,
+        name: &str,
+        budget: &mut ReflectedCodecBudget<'_, C>,
+    ) -> Result<(Par, bool), InstalledFltError> {
+        let level = i32::try_from(self.bindings.len())
+            .map_err(|_| invalid("selected pattern binder level"))?;
+        let slot = self
+            .first
+            .get_mut(id as usize)
+            .ok_or(DynamicReflectionError::InvalidHoleId(id))?;
+        match *slot {
+            Some(first) => push_occurrence(&mut self.guards, (first, level), 8, budget)?,
+            None => *slot = Some(level),
+        }
+        budget.charge(name.len(), name.len())?;
+        let mut owned = String::new();
+        owned
+            .try_reserve_exact(name.len())
+            .map_err(|_| DynamicReflectionError::AllocationFailed)?;
+        owned.push_str(name);
+        push_occurrence(&mut self.bindings, (owned, level), 8, budget)?;
+        // The variable, its expression and the enclosing message.
+        budget.charge(1, 12)?;
+        Ok((new_freevar_par(level, Vec::new()), false))
+    }
 }
 
 fn invalid(reason: &'static str) -> InstalledFltError {
@@ -387,6 +449,62 @@
         limits: SemanticInputLimits,
         budget: &mut ReflectedCodecBudget<'_, C>,
     ) -> Result<PublishedSource, SourcePublicationError> {
+        let mut mode = SourceHoles::Fill { fills, admission, limits };
+        self.publish_selected(source, category, hole_names, &mut mode, budget)
+    }
+
+    /// The pattern mode of `publish_source`, for an installed-language receive pattern.
+    ///
+    /// It runs the same walk over the same selected events, so each hole-free subterm is the
+    /// value that `publish_source` publishes for it. A hole occurrence binds the next pattern
+    /// variable, and a node above one is a pattern node with a `Wildcard` marker, as in
+    /// `reflect_flt_pattern`. A pattern is not a kernel input, so the root is not converted;
+    /// the matcher admits the subject and every capture.
+    pub(crate) fn publish_source_pattern<C: FnMut() -> bool>(
+        &self,
+        source: &RuntimeSource,
+        category: CategoryId,
+        hole_names: &BTreeMap<u32, String>,
+        budget: &mut ReflectedCodecBudget<'_, C>,
+    ) -> Result<PublishedSourcePattern, InstalledFltError> {
+        let mut first = reserve_occurrences(hole_names.len(), 5, budget)?;
+        first.resize(hole_names.len(), None);
+        let mut mode = SourceHoles::Bind(SourceBinders {
+            first,
+            bindings: OccurrenceBuffer::new(),
+            guards: OccurrenceBuffer::new(),
+        });
+        let published = self
+            .publish_selected(source, category, hole_names, &mut mode, budget)
+            .map_err(|error| match error {
+                SourcePublicationError::Conversion(error) => error,
+                SourcePublicationError::FillCategory { .. } => invalid("selected pattern fill"),
+            })?;
+        let SourceHoles::Bind(binders) = mode else {
+            return Err(invalid("selected pattern mode"));
+        };
+        let free_count = i32::try_from(binders.bindings.len())
+            .map_err(|_| invalid("selected pattern binder count"))?;
+        Ok(PublishedSourcePattern {
+            reflection: FltPatternReflection {
+                pattern: published.value,
+                free_count,
+                hole_bindings: binders.bindings.values,
+                linearity_guards: binders.guards.values,
+            },
+            sort: published.sort,
+            hole_categories: published.hole_categories,
+        })
+    }
+
+    fn publish_selected<C: FnMut() -> bool>(
+        &self,
+        source: &RuntimeSource,
+        category: CategoryId,
+        hole_names: &BTreeMap<u32, String>,
+        mode: &mut SourceHoles<'_>,
+        budget: &mut ReflectedCodecBudget<'_, C>,
+    ) -> Result<PublishedSource, SourcePublicationError> {
         if source.node().origin.grammar_fingerprint != self.bindings.image.grammar_fingerprint
             || source.node().origin.category != category
         {
@@ -436,7 +554,30 @@
                             budget,
                         )?;
                         children.extend(values.drain(frame.base..));
-                        context.assemble(&frame.label, children, budget)?
+                        // Pattern mode: a node above a pattern variable is the pattern node of
+                        // `reflect_flt_pattern`. Among published values only pattern variables
+                        // and pattern nodes use a connective.
+                        let bound = match *mode {
+                            SourceHoles::Fill { .. } => false,
+                            SourceHoles::Bind(_) => {
+                                budget.charge(children.len(), 0)?;
+                                children.iter().any(|(child, _)| child.connective_used)
+                            },
+                        };
+                        if bound {
+                            // As in `reflect_flt_pattern`, a hole inside a collection carrier
+                            // has no flat positional image.
+                            budget.charge(frame.label.len(), 0)?;
+                            if matches!(
+                                ReflectedStoredField::decode(&frame.label),
+                                Some(ReflectedStoredField::Collection(_))
+                            ) {
+                                return Err(invalid("selected collection pattern hole").into());
+                            }
+                            context.assemble_pattern(&frame.label, children, budget)?
+                        } else {
+                            context.assemble(&frame.label, children, budget)?
+                        }
                     };
                     push_occurrence(&mut values, value, REFLECTED_VALUE_SLOT_BYTES, budget)?;
                 },
@@ -660,7 +801,7 @@
                         RuntimeSourceViewValue::Scalar(DynamicValue::TemplateHole {
                             id,
                             category,
-                        }) => {
+                        }) => 'hole: {
                             let previous = holes
                                 .get_mut(*id as usize)
                                 .ok_or(DynamicReflectionError::InvalidHoleId(*id))?;
@@ -673,14 +814,30 @@
                             let name = hole_names
                                 .get(id)
                                 .ok_or(DynamicReflectionError::UnknownHole(*id))?;
-                            let fill = fills
-                                .get(name)
-                                .ok_or(DynamicReflectionError::UnknownHole(*id))?;
                             let sort = nominal.unwrap_or(
                                 self.bindings
                                     .sort_for_category(*category, budget)?
                                     .ok_or_else(|| invalid("selected hole category"))?,
                             );
+                            let (fills, admission, limits) = match &mut *mode {
+                                SourceHoles::Fill { fills, admission, limits } => {
+                                    (*fills, *admission, *limits)
+                                },
+                                // Pattern mode: the occurrence binds a pattern variable. The
+                                // matcher admits its capture at the hole category.
+                                SourceHoles::Bind(binders) => {
+                                    ready = Some(binders.bind(*id, name, budget)?);
+                                    break 'hole (
+                                        String::new(),
+                                        0,
+                                        StoredChildren::Nominal(sort),
+                                        sort,
+                                    );
+                                },
+                            };
+                            let fill = fills
+                                .get(name)
+                                .ok_or(DynamicReflectionError::UnknownHole(*id))?;
                             let head = context.head(fill, budget)?.ok_or(
                                 SourcePublicationError::FillCategory {
                                     hole: *id,
@@ -832,7 +989,10 @@
             hole_categories
                 .push(category.ok_or(DynamicReflectionError::MissingHole(index as u32))?);
         }
-        self.to_kernel_at_sort(&value, sort, limits, budget)?;
+        // A pattern is not a kernel input. The matcher admits its subject and each capture.
+        if let SourceHoles::Fill { limits, .. } = *mode {
+            self.to_kernel_at_sort(&value, sort, limits, budget)?;
+        }
         Ok(PublishedSource { value, sort, hole_categories })
     }
 }
diff --git a/rholang-runtime/src/language_install.rs b/rholang-runtime/src/language_install.rs
--- a/rholang-runtime/src/language_install.rs
+++ b/rholang-runtime/src/language_install.rs
@@ -2351,10 +2351,16 @@
         // Changed on 2026-12-09 (F1R3Lang M1 gate G1, cluster B, repair B1). A parse of a text
         // piece is Source-valued since `e614f1d5`, and the unbudgeted reflectors refuse a Source
         // value. A structural-only language has no stored form, so its pattern is the raw
-        // structural term, as in `construct_template_with_budget`. A theory-bearing language
-        // keeps the unbudgeted reflectors and so the refusal, because a raw pattern can never
-        // match a value in the published form. The earlier text called the unbudgeted
-        // reflectors for every profile.
+        // structural term, as in `construct_template_with_budget`. The earlier text called the
+        // unbudgeted reflectors for every profile.
+        //
+        // Changed on 2026-12-09 (F1R3Lang M1 gate G1, cluster B, pattern publication). A
+        // theory-bearing language publishes a Source-valued pattern with the pattern mode of
+        // `publish_source`: the published form at each hole-free subterm, a binder at each hole
+        // occurrence and a wildcard marker above each binder. A raw pattern has the published
+        // form only for exactly positional rows, and the unbudgeted reflectors refuse a Source
+        // value. Before this change such a language kept those reflectors, so the pattern was
+        // refused.
         let structural = language.language_core().theory.profile
             == mettail_grammar_core::TheoryProfileV1::StructuralOnly;
         let reflection_limits = self.service.policy().semantic_service;
@@ -2366,50 +2372,91 @@
             reflection_limits.boundary_payload_bytes,
             &mut reflection_cancel,
         );
-        let mut recognized = None;
-        for parse in parses {
-            let categories = if structural {
-                dynamic_template_hole_categories_with_budget(
-                    &parse.syntax,
-                    holes.len(),
-                    &mut reflection_budget,
-                )
-            } else {
-                dynamic_template_hole_categories(&parse.syntax, holes.len())
-            }
-            .map_err(LanguageFltConstructionError::Reflection)?;
-            let ground = if structural {
-                dynamic_syntax_to_ground_term_with_budget(
-                    &parse.syntax,
-                    core,
-                    &hole_names,
-                    &mut reflection_budget,
-                )
-            } else {
-                dynamic_syntax_to_ground_term(&parse.syntax, core, &hole_names)
-            }
-            .map_err(LanguageFltConstructionError::Reflection)?;
-            match &recognized {
-                Some((first, first_categories))
-                    if first != &ground || first_categories != &categories =>
+        let fingerprint = grammar_fingerprint_label(handle.fingerprint());
+        let selected = parses
+            .first()
+            .and_then(|parse| parse.source.as_ref())
+            .filter(|_| !structural);
+        let (reflection, capture_categories) = if let Some(source) = selected {
+            let budget = &mut reflection_budget;
+            let map_error = |error| match error {
+                crate::installed_flt::InstalledFltError::Resource(error)
+                | crate::installed_flt::InstalledFltError::Binding(
+                    crate::installed_flt::InstalledFltBindingError::Resource(error),
+                ) => LanguageFltConstructionError::Reflection(error),
+                error => LanguageFltConstructionError::SourceAdmission(error.into()),
+            };
+            let adapter = crate::installed_flt::InstalledFltAdapter::new(&language, budget)
+                .map_err(map_error)?;
+            let published = adapter
+                .publish_source_pattern(source, category, &hole_names, budget)
+                .map_err(map_error)?;
+            for parse in parses.iter().skip(1) {
+                budget
+                    .charge(1, 0)
+                    .map_err(LanguageFltConstructionError::Reflection)?;
+                let other = parse
+                    .source
+                    .as_ref()
+                    .ok_or(LanguageFltConstructionError::AmbiguousPattern)?;
+                let other = adapter
+                    .publish_source_pattern(other, category, &hole_names, budget)
+                    .map_err(map_error)?;
+                if published.sort != other.sort
+                    || published.hole_categories != other.hole_categories
+                    || published.reflection != other.reflection
                 {
                     return Err(LanguageFltConstructionError::AmbiguousPattern);
-                },
-                Some(_) => {},
-                None => recognized = Some((ground, categories)),
+                }
             }
-        }
-        let (ground, capture_categories) =
-            recognized.ok_or(LanguageFltConstructionError::AmbiguousPattern)?;
-        let fingerprint = grammar_fingerprint_label(handle.fingerprint());
+            (published.reflection, published.hole_categories)
+        } else {
+            let mut recognized = None;
+            for parse in &parses {
+                let categories = if structural {
+                    dynamic_template_hole_categories_with_budget(
+                        &parse.syntax,
+                        holes.len(),
+                        &mut reflection_budget,
+                    )
+                } else {
+                    dynamic_template_hole_categories(&parse.syntax, holes.len())
+                }
+                .map_err(LanguageFltConstructionError::Reflection)?;
+                let ground = if structural {
+                    dynamic_syntax_to_ground_term_with_budget(
+                        &parse.syntax,
+                        core,
+                        &hole_names,
+                        &mut reflection_budget,
+                    )
+                } else {
+                    dynamic_syntax_to_ground_term(&parse.syntax, core, &hole_names)
+                }
+                .map_err(LanguageFltConstructionError::Reflection)?;
+                match &recognized {
+                    Some((first, first_categories))
+                        if first != &ground || first_categories != &categories =>
+                    {
+                        return Err(LanguageFltConstructionError::AmbiguousPattern);
+                    },
+                    Some(_) => {},
+                    None => recognized = Some((ground, categories)),
+                }
+            }
+            let (ground, capture_categories) =
+                recognized.ok_or(LanguageFltConstructionError::AmbiguousPattern)?;
+            let reflection = reflect_flt_pattern(&ground, &reflection_holes, &fingerprint)
+                .map_err(LanguageFltConstructionError::Construction)?;
+            (reflection, capture_categories)
+        };
         let admission = self.admission_for(handle.fingerprint(), core)?;
         let FltPatternReflection {
             pattern,
             free_count,
             mut hole_bindings,
             linearity_guards,
-        } = reflect_flt_pattern(&ground, &reflection_holes, &fingerprint)
-            .map_err(LanguageFltConstructionError::Construction)?;
+        } = reflection;
         hole_bindings.sort_by_key(|(_, level)| *level);
         let occurrence_count = usize::try_from(free_count)
             .map_err(|_| LanguageFltConstructionError::PatternTelescopeMismatch)?;
```

### Appendix B: regression-test.patch
```diff
diff --git a/rholang-runtime/src/language_install/tests/regex_gslt.rs b/rholang-runtime/src/language_install/tests/regex_gslt.rs
--- a/rholang-runtime/src/language_install/tests/regex_gslt.rs
+++ b/rholang-runtime/src/language_install/tests/regex_gslt.rs
@@ -788,6 +788,158 @@
         let expected = text_computation(&runtime, handle, &["doneText(", ")"], &[expected_text]);
         observe(operation, "CheckTextTerminal", &input, &expected);
     }
+}
+
+/// The four typed receive patterns that `regex_gslt_application.rho` applies to Regex kernel
+/// results. A theory-bearing pattern with a text piece is published by the pattern mode of
+/// `publish_source`. Each pattern must match the exact term that
+/// `rho:mettail:flt:observe-relation` returns and capture exactly its hole: the template
+/// constructed from the capture is that term again.
+#[test]
+fn practical_regex_typed_receive_patterns_match_observed_relation_results() {
+    use crate::guard_par_substrate::SubstrateGuardMatcher;
+    use models::rhoapi::expr::ExprInstance;
+    use models::rhoapi::{BindPattern, ListParWithRandom};
+    use models::rust::utils::{new_elist_par, new_freevar_par, new_wildcard_par};
+    use rspace_plus_plus::rspace::r#match::Match;
+
+    let runtime = Arc::new(RholangLanguageRuntime::new(Arc::new(LanguageInstallService::new(
+        Arc::new(MemoryRegistry::default()),
+        LanguageInstallPolicy::default(),
+    ))));
+    let batch = runtime
+        .install_all(rholang_ddl_candidate(DATA_FREE_SOURCE))
+        .expect("complete Regex theory installs");
+    let handle = &batch.exports[0].handle;
+    let matcher = SubstrateGuardMatcher::with_language_runtime(Arc::clone(&runtime));
+    let receive = |pattern: &BindPattern, subject: &Par| {
+        matcher.get(
+            pattern,
+            &ListParWithRandom {
+                pars: vec![subject.clone()],
+                random_state: Vec::new(),
+                ..ListParWithRandom::default()
+            },
+        )
+    };
+    let mut prepared = Vec::new();
+    for (judgment, input, [prefix, suffix], (name, category)) in [
+        (
+            "CheckPatternTerminal",
+            computation(&runtime, handle, "derivative(a,a+)"),
+            ["donePattern(", ")"],
+            ("pattern", "Pattern"),
+        ),
+        (
+            "CheckMatchTerminal",
+            text_computation(&runtime, handle, &["search(λ+,", ")"], &["éλλx"]),
+            ["doneMatch(found(2,6,", "))"],
+            ("found", "Text"),
+        ),
+        (
+            "CheckTextTerminal",
+            text_computation(
+                &runtime,
+                handle,
+                &["replaceFirst(a+,literal(", "),", ")"],
+                &["x", "aaba"],
+            ),
+            ["doneText(", ")"],
+            ("output", "Text"),
+        ),
+        (
+            "CheckTextTerminal",
+            text_computation(
+                &runtime,
+                handle,
+                &["replaceAll(a+,literal(", "),", ")"],
+                &["x", "aaba"],
+            ),
+            ["doneText(", ")"],
+            ("output", "Text"),
+        ),
+    ] {
+        let report = runtime.execute_relation_observation(
+            RelationObservationRequest {
+                handle,
+                relation_category: "Computation",
+                terminal_judgment: judgment,
+                terminal_projection: "TerminalVerdict",
+                input: &input,
+                limits: SemanticServiceLimits::default(),
+            },
+            || false,
+        );
+        let results = report.outcome.unwrap_or_else(|error| {
+            panic!("{judgment}: {error:?}; work={}; kernel={:?}", report.work, report.kernel_work)
+        });
+        assert_eq!(results.len(), 1, "{judgment}: one admitted complete normal form");
+        let result = results[0].term.clone();
+        let label = format!("{prefix}${{{name}:{category}}}{suffix}");
+        let pieces = [
+            RuntimeTemplatePiece::Text(prefix.into()),
+            RuntimeTemplatePiece::Hole(0),
+            RuntimeTemplatePiece::Text(suffix.into()),
+        ];
+        let holes = [NamedRuntimeTemplateHole {
+            id: 0,
+            name: name.into(),
+            category: Some(category.into()),
+        }];
+        let token = runtime
+            .prepare_pattern(handle, &pieces, &holes, Some("Computation"))
+            .unwrap_or_else(|error| panic!("{label}: {error:?}"));
+        let envelope = crate::language_install::dynamic_flt_pattern_token_pattern(token.clone());
+        let pattern = BindPattern {
+            patterns: vec![envelope],
+            remainder: None,
+            free_count: 1,
+        };
+        let captures = receive(&pattern, &result)
+            .unwrap_or_else(|| panic!("{label} matches the observed {result:?}"));
+        assert_eq!(captures.pars.len(), 1, "{label}: one typed capture");
+        let filled = runtime
+            .construct_template(
+                handle,
+                &pieces,
+                &holes,
+                Some("Computation"),
+                &BTreeMap::from([(name.to_string(), captures.pars[0].clone())]),
+            )
+            .unwrap_or_else(|error| panic!("{label}: the capture fills its hole: {error:?}"));
+        assert_eq!(filled.cmp(&result), std::cmp::Ordering::Equal, "{label}: exact capture");
+        prepared.push((token, pattern, result));
+    }
+    // A pattern binds only its hole: another result constructor and other ground fields of
+    // the same constructor do not match.
+    assert!(receive(&prepared[2].1, &prepared[0].2).is_none(), "doneText is not donePattern");
+    assert!(
+        receive(&prepared[0].1, &prepared[1].2).is_none(),
+        "donePattern is not doneMatch"
+    );
+    let other_span = text_computation(&runtime, handle, &["doneMatch(found(1,4,", "))"], &["λλ"]);
+    assert!(receive(&prepared[1].1, &other_span).is_none(), "the span 2,6 is ground");
+    // The exact form: the observed result's own constructor tag, a wildcard in its marker slot
+    // and the binder of the hole. `reflect_flt_pattern` gives a template the same form.
+    let (token, _, result) = &prepared[3];
+    let [node] = result.exprs.as_slice() else {
+        panic!("one reflected doneText node: {result:?}");
+    };
+    let Some(ExprInstance::EListBody(list)) = &node.expr_instance else {
+        panic!("a reflected doneText node: {result:?}");
+    };
+    assert_eq!(list.ps.len(), 3, "doneText: tag, marker and text");
+    let elements = vec![
+        list.ps[0].clone(),
+        new_wildcard_par(Vec::new(), true),
+        new_freevar_par(0, Vec::new()),
+    ];
+    let expected = new_elist_par(elements, Vec::new(), true, None, Vec::new(), true);
+    let resolved = runtime
+        .resolve_prepared_pattern(token)
+        .expect("the prepared pattern is live");
+    assert_eq!(resolved.pattern().patterns, vec![expected]);
+    assert_eq!(resolved.pattern().free_count, 1);
 }
 
 #[test]
```

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/installed_flt/source_publication.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-codegen/src/rho_net_flt.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-codegen/src/reflected_codec.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install/tests/regex_gslt.rs
