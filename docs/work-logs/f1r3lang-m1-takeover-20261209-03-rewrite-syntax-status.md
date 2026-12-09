> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only design agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of gate G2.

Paths use two aliases: `R` = `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust`, `N` = `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/docs/work-logs`, and `K` = `R/dovetail-runtime/src/semantic_transition_kernel.rs`. Everything is from reading the working tree; nothing was built or run.

## 1. Design doc (`R/grammar-core/docs/rewrite-families.md`, 1401 lines)

- **Status header:** L12 "Status: proposal for review. The implementation still accepts the parameterized spelling documented below." L43: "They are not runnable examples of the current parser."
- **Named graph, DDL (L22-25):** `Rewrites R(Proc) { Scope(f:[Name -> R]): (New ^x.(s (f x))) ~> (New ^x.(t (f x))); }`
- **Named graph, macro (L37-40):** `rewrites R(Proc) { Scope . f:[Name -> R] |- (New ^x.(s (f x))) ~> (New ^x.(t (f x))); }`
- **Context rules (L86-102):** `Fst(r:R, q:P): (App (s r) q) ~> (App (t r) q);`, `Snd(p:P, r:R): …`, `Body(f:[P -> R]): (Lam ^x.(s (f x))) ~> (Lam ^x.(t (f x)));`, `Scope(f:[N -> R]): …`
- **Legacy runnable form (L574-575):** `Body . f:[Name -> Rewrite(Proc)] |- (New ^x.(s (f x))) ~> (New ^x.(t (f x)));`, under "Implemented endpoint-only baseline" (L560-565).
- **Transformer (L160):** `MakeXForm . xform:[R -> R] |- "K" "<" xform ">" : RewriteTransformer;`. L147: "These forms are not implemented by the current rewrite-family adapter." L282-283: the arrow parameter "falls back to `Box<dyn Any>`. That fallback does not establish typed storage or execution of Mike's example."
- **Nested graphs (L380-402):** `Rewrites R2(R) { Prefer(p:Proc): (First p) ~> (Second p); }`
- **Freshness (L448-452):** `ScopeExtrusion(p:Proc, q:[Name -> Proc]): (Par p (New q)) == (New ^x.(Par p (eval q x)));`. L476-478: "The module equation representation and generated DDL equation forms need the missing context transport."
- **Implemented versus planned:**
  - L312: "implementation tracked in M1 tasks 11977–11983"; task table at L539-547.
  - L505: "The integrated extension has a checked formal model. Its implementation remains in progress."
  - L992-1034: "The primary DDL grammar accepts named rewrite blocks, recursive constructor fields, and named typed equations… Complete decoder and semantic admission remain separate implementation tasks."
  - L1030: "Grammar acceptance alone does not establish executable rewrite evidence, transformer application, or freshness semantics."
  - L1168: "Complete witness admission, endpoint projection, transformer execution, and graph-qualified matching remain separate components."
  - L495-501 requires one composed fixture through primary DDL; L319-322: "Macro tests alone cannot satisfy this requirement."

## 2. Fixtures and tests

**Composed Mike fixture (12369): none exists that lowers, installs, or executes.** The nearest artifact is parse-only: `R/languages/tests/rholang_ddl_extension.rs:226` `integrated_declarations_keep_transformer_higher_graphs_and_scope_equation`. It parses a `Theory Demo()` with `Rewrites R(Proc)`, `Rewrites R2(R) { Prefer… }`, `Rewrites R3(R2) {}`, `MakeXForm . xform:[Rewrite(Proc) -> Rewrite(Proc)]`, `New . ^x.body:[Name -> Proc]`, and `ScopeExtrusion(p:Proc, q:[Name -> Proc])`. `MakeXForm` appears in only two source files in the repository (this one and `function_demand.rs` below).

- **DDL grammar (parse only):** `R/languages/tests/rholang_ddl_extension.rs` — `graph_headers_keep_bases_order_and_duplicates` (:110), `equations_keep_context_freshness_and_endpoints` (:133), `malformed_graph_and_equation_headers_are_rejected` (:202).
- **DDL lowering (emit only):** `R/rholang-runtime/src/ddl_ast/context_tests.rs` — `extension_binders_keep_legacy_bytes_and_complete_recursive_types` (:451), `extension_graph_wire_keeps_header_order_and_duplicates` (:506), `extension_equation_wire_keeps_empty_context_and_freshness` (:535), `extension_plan_refusals_do_not_return_a_completed_prefix` (:575). The helper `check_extension_wire` (:422-448) never calls `decode_ddl_value`.
- **Family execution, canonical, legacy types, no graphs:** `R/dovetail-runtime/tests/rewrite_families.rs` — `families_under_nested_binders_execute_as_ordinary_transition_rules` (:459), `families_in_registered_collections_preserve_typed_context_and_exact_keys` (:463), `independent_families_execute_in_declaration_order` (:467, both siblings step), `ordinary_transition_rule_under_one_binder_preserves_its_binding` (:473).
- **Family execution, macro, legacy:** `R/languages/tests/rewrite_families.rs:46` `generated_dovetail_executes_the_existing_transition_under_binders`.
- **Family planning and adapters:** `R/ast/tests/rewrite_families.rs` (e.g. :48, :373, :523); `R/grammar-core/tests/rewrite_family.rs` (`named_families_preserve_four_context_shapes` :750); `R/mettail-elab/src/theory_compile/rewrite_family/tests.rs` (:169, :216, :660).
- **Named graphs:**
  - `R/languages/tests/named_rewrite_graphs.rs` — :26, :73 `macro_graphs_generated_default_execution_excludes_named_rules`, :103.
  - `R/grammar-core/tests/named_rewrite_graphs.rs` — :164, :180, :244.
  - `R/dovetail-runtime/src/theory_image_compiler/tests/graph_carrier.rs` — :206, :241, :279, :311.
  - `R/mettail-elab/src/schema/graph_membership_tests.rs:81`; `K:16723`; `R/ast/tests/named_rewrite_graphs.rs`; `R/rholang-codegen/tests/named_rewrite_graphs.rs`.
- **Derivation registration:** `R/rholang-runtime/src/installed_flt/optional_grammar_tests.rs:195` `registered_derivations_leave_ordinary_installed_syntax_available`; `R/dovetail-runtime/src/theory_image_compiler/tests/registration_storage.rs:110`.
- **Function fields:**
  - `R/languages/tests/function_field_readback.rs` (:45, :59, :77) — structural round trip of Lam/MLam/Apply/MApply, no application.
  - `R/macros/tests/support/function_demand.rs:209` `sole_transformer_field_supplies_demand_before_carrier_registration` — pins a refusal (see 12366).
  - `R/rholang-runtime/src/installed_flt/argument_types.rs` (:418, :443, :535); `stored_field_tests.rs` (:353, :392, :438, :479).
- **Freshness:** explicit premises only — `K:16291`; `R/dovetail-runtime/src/semantic_transition_kernel/tests/freshness_worklist.rs` (:126, :175, :223). Dependency metadata: `R/mettail-elab/src/theory_compile/tests/context_compilation.rs`.
- **Source publication (untracked):** `R/rholang-runtime/src/language_install/tests/source_publication.rs` (:343, :400, :481, :531); `source_publication/collection_binding.rs` (:251, :355).
- **Not present:** no file under `R/languages/src` uses a family or named graph, and `R/languages/src/ambient.rs:89` still writes `ScopeExtrusion . | x # ...rest |- …`. No `#[ignore]`, `todo!`, or `unimplemented!` appears in any relevant module.

## 3. Per-leaf status

Statuses for 14792-14810 come from the work logs; current pass or fail is CANNOT-TELL without running the named properties. For thirteen of the leaves, `R/formal/rocq/rewrite_extension/contracts/` holds planned properties marked `planned` with empty `test_functions`.

| id | status | implementing code | tests | concretely missing | conf. |
|---|---|---|---|---|---|
| 12345 | ABSENT (module leg) | `R/mettail-elab/src/ast.rs:188-201` (`Builder` has no graph variant), `:403-409` (`Equation` has no name or context); `parse.rs:537` expects `{` right after the keyword; `parse.rs:889-912` `sort()` accepts only HashBag/Set/List | none; zero hits for `Rewrites X(`, `rewrites-named`, `equation-typed` in `R/mettail-elab` | module AST variants, parser productions, composition, canonical encoding (45 planned properties) | high |
| 12347 | PARTIAL | emit: `R/rholang-runtime/src/ddl_ast.rs:500` (`binder-typed`), `:541/:559` (`equation-typed`), `:1255` (`rewrites-named`); census `ddl_ast/admission.rs:180,211,359` | `context_tests.rs:451,506,535,575` (emit only) | decoder arms in `R/mettail-elab/src/wire.rs` (Section 4); 79 planned properties; `admission_tests.rs`, `carrier_tests.rs`, `receipt_tests.rs` predate the extension | high |
| 12348 | PARTIAL | docs: `R/grammar-core/docs/{named-rewrite-graphs,macro-rewrite-graphs,canonical-rewrite-graphs,graph-storage}.md` | per-adapter only (Section 2, named graphs) | one expected-signature corpus through macro, module, canonical, DDL; module and DDL-decode legs cannot pass yet | med-high |
| 12357 | PARTIAL | `R/mettail-elab/src/theory_compile/rewrite_family.rs:638-828`; premise execution `K:4378-4449` | `R/dovetail-runtime/tests/rewrite_families.rs:459-473`; `R/languages/tests/rewrite_families.rs:46` | the four named rules; isolated Fst/Snd with unchanged sibling; unrelated-transition negatives; any installed-path test. Blocker: the family premise always uses the unnamed relation (`K:2279-2283`) and named members are `Suppressed` (`languages/tests/named_rewrite_graphs.rs:60-67`) | med-high |
| 12359 | ABSENT | metadata produced at `R/mettail-elab/src/theory_compile.rs:2106-2170`; copied at `R/dovetail-runtime/src/theory_image_compiler.rs:1084-1085`; only consumer `:1518-1528` | none | kernel and `installed_flt.rs` never read `dependency_scope` or `local_binder` (only fixture literals at `K:15025-15069`); no capture checks at matching or reconstruction | high |
| 12360 | ABSENT | `R/ast/src/analysis/binder_float.rs:618-666`: "a MISSING freshness condition rejects"; zero `type_context` references; last commit 2026-09-09 | none | everything; `macros/src/gen/term_ops/normalize.rs` has no context use | high |
| 12361 | ABSENT | n/a | components only: `rholang_ddl_extension.rs:133`, `context_tests.rs:535` | the four-path corpus; module has no equation context; DDL decode refuses `equation-typed` | high |
| 12351 | ABSENT | storage only: `R/grammar-core/src/rewrite_registration.rs:10,58`; `R/mettail-elab/src/theory_compile/source_registration.rs:33` | tests pin refusal: `optional_grammar_tests.rs:185-190` `UnsupportedOrMalformed("kernel constructor binding")`; `:244` derivation `grammar.is_none()` | witness values, adoption, support; kernel has no registration consumer (`K:14281` fixture only); 91 planned properties | high |
| 12352 | ABSENT | classifier records `SourceProjection`/`TargetProjection` (`R/grammar-core/src/rewrite_family/binding_roles.rs:28-33`); no consumer in `mettail-elab/src`, `ast/src`, `macros/src` | `R/grammar-core/tests/rewrite_binding_roles.rs:161` (classification only) | lowering and execution of `s`/`t` on values | med-high |
| 12353 | ABSENT | only a refusal: `theory_compile.rs:372-373` "equations cannot select a rewrite graph" | none | validity, premise-retention and endpoint checks; 39 planned properties. CANNOT-TELL whether an equation over derivation constructors compiles structurally | medium |
| 14196 | PARTIAL, blocked | `R/rholang-runtime/src/installed_flt/argument_types.rs:74-116` ("argument Function multiple flag" :108); `argument_plan.rs:533-558` | `argument_types.rs:418,443,535`; `argument_plan_tests.rs:609` | the composed typed caller. Tracker: "Inputs: completed C1,12364,12365 and12342"; "Separate metadata and validator tests do not establish completion." | med-low |
| 12365 | ABSENT (installed); generated beta exists | generated: `R/macros/src/gen/term_ops/normalize.rs:4518-4700` (`instantiate_scope_<domain>`). Kernel: `Substitution` only in signature validation `K:10709-10724` | none installed | no `instantiate_scope` or beta anywhere in `dovetail-runtime/src` or `rholang-runtime/src`. Tracker: "Kernel Substitution signature validation alone does not execute application." | high |
| 12366 | ABSENT | refusal: `R/macros/src/gen/type_expr_walk.rs:89-95` "function field requires generated HOL pair (…)" | `function_demand.rs:222-228` asserts `unwrap_err()` contains "generated HOL pair (Steps, Steps)" and that the enum generator emits `compile_error` | any MakeXForm store, extract, or apply execution; 20 planned properties | high |
| 12367 | IMPLEMENTED+TESTED by reading (tracker pending) | `R/grammar-core/src/theory_image.rs:107-110` `RewriteGraph { endpoint, rewrites }`; `theory_compile.rs:447-461`; levels and cycles `R/grammar-core/src/rewrite_family/named_graphs.rs:13,71-92` | `graph_carrier.rs:206,279,311`; `named_rewrite_graphs.rs:180` `same_endpoint_graphs_keep_identity_and_refuse_implicit_choice`; `graph_membership_tests.rs:81` | `level` is not stored in the image; 15 contract properties still `planned`. CANNOT-TELL whether the leaf needs more than evidence reconciliation | medium |
| 12368 | ABSENT | `K:1231-1235` selection is only `Action`, `RewriteRelation`, `RewriteStep`; `SelectedPrograms` built only at `K:2136` | exclusion tests only | graph-selected entry point in kernel and `semantic_service.rs`; First/Second/Prefer run | high |
| 12369 | ABSENT | n/a | parse-only `rholang_ddl_extension.rs:226` | lower, decode, install, execute; depends on 12347, 12345, 12365, 12368, 12359; 52 planned properties | high |
| 12370 | ABSENT | n/a | none | composed signature via macro, module, canonical; the macro leg hits the HOL-pair refusal, the module leg needs 12345 | high |
| 12371 | ABSENT | doc L12 "proposal for review"; `R/formal/rocq/rewrite_family/README.md` last commit 2026-10-26 | n/a | evidence index; nothing for this group in `R/docs/design/audits` | high |
| 14792 | PARTIAL (applied, uncommitted) | `R/rholang-runtime/src/installed_flt/source_publication.rs:320` `publish_source`; caller `language_install.rs:2210` | `source_publication.rs:343,400,481,531` | log: "Two public checks passed. The collection-row failure remains open." A failing seed is recorded in `R/rholang-runtime/proptest-regressions/language_install/tests/source_publication.txt:7` | high (log) |
| 14804 | PARTIAL (applied) | `R/prattail/src/wpda_owned/actions/provider.rs` (+164 uncommitted); `R/grammar-core/src/runtime_source.rs` | `collection_binding.rs:251,355` | log: "One public construction property fails with synthetic source observation mismatch." | high (log) |
| 14805 | PARTIAL (applied) | `R/ast/src/language/parse.rs`; `R/macros/src/gen/runtime/wpda_codegen/{collection,synthetic}.rs`; `R/prattail/src/wpda_rule_analysis/collection/assembly.rs` | `R/macros/tests/support/declared_map_categories.rs:85`; `R/prattail/src/wpda_walker/borrowed_descriptor_tests.rs:127` | log: "Shared generator validation remains incomplete." | high (log) |
| 14809 | PARTIAL (applied, fixture does not compile) | `R/macros/src/gen/term_ops/{iterative_clone,iterative_cmp,iterative_hash,semantic_hash,subst,ground,depth}.rs` | `declared_map_categories.rs:329,392,444` | log: "The fixture has 12 compiler errors involving checked traits and close_iterative methods." | high (log) |
| 14810 | CANNOT-TELL (applied, test never ran) | `R/macros/src/gen/generatability.rs:493` | `generatability.rs:723` | log: "Its shared property run did not execute because the fixture failed to compile." | high (log) |

## 4. Primary DDL path

- **Grammar** (`R/languages/src/rholang.rs`): named blocks `DdlTheoryRewritesNamed` (L2714-2715) and `…Implicit` (L2745-2746); typed and binder bindings (L2817-2819); typed equations (L2841-2845); nine context type forms (L2858-2876); typed rewrites (L2883-2888). All Mike forms parse. The one rejection is a non-identifier endpoint such as `Rewrites R(Rewrite(P)) {}` (`rholang_ddl_extension.rs:208`).
- **Lowering** (`R/rholang-runtime/src/ddl_ast.rs`, `DdlLowerPlan::try_build`): emits every form. Its only refusal there is L1361-1363, "a projection Boolean literal must be an exact true or false value".
- **The refusal is in the decoder.** Install calls `decode_ddl_value` (`R/rholang-runtime/src/language_install.rs:3769`), and `R/mettail-elab/src/wire.rs` has no arm for the new tags:
  - `decode_builder` L413: `Some(tag) => Err(wrong_tag(path, tag, "a DDL builder"))` — refuses `rewrites-named`.
  - `decode_binding` L775: `Some(tag) => Err(wrong_tag(path, tag, "a term binding"))` — refuses `binder-typed`.
  - `decode_sort` L791: `_ => Err(wrong_tag(path, &tag, "a sort"))` — refuses `xform:[Rewrite(Proc) -> Rewrite(Proc)]`.
  - `decode_equation` L831: `expect_node(value, "equation", Some(3), …)` — refuses `equation-typed`.
- **`wire.rs` has not changed since the contract was written.** Its current sha256 (`bd441983b8b8…`) equals the hash in `R/formal/rocq/rewrite_extension/contracts/RewriteDdlLoweringTransport.json`, whose note reads "decode_builder, decode_binding, and decode_equation require matching extension branches." That contract (2026-11-04) predates the emit commit `d13497df` (2026-11-05), so its `planned` status for the emit side is stale.
- **What decodes today:** only a legacy family rule in an unnamed block (`"rewrite" | "rewrite-typed"`, `wire.rs:968`). No test installs and steps one — CANNOT-TELL whether that works end to end without writing and running such a test.

## 5. Work logs

- **`N/m1-progress-20261130-continuation.json`**
  - `latest_user_status`: "Campaign remains paused… 160 unfinished leaves… Mike syntax 19… Paused work set: 14804,14805,14809,14810,14792,12079. R14: 2 public checks passed, 1 collection source-observation failure; shared Map fixture failed compilation before its 36 tests… No work resumed."
  - `user_pause.resume_from`: "Inspect the stopped HOL run before restarting it.", "Recover the two bounded R14 root-cause diagnoses.", "Preserve the seven claimed_done closures and frozen R14 receipts."
  - `next_batch`: task 14792, "Apply reviewed production and property edits before one fixed-source test batch."
  - `retrospective_20261206`: "Pending task wording obscured the difference between missing implementation, missing evidence, and a remaining defect."
  - 12369 appears only in the inventory, as "Execute the composed Mike fixture through primary DDL".
- **`N/m1-status-20261208-current.txt`**: "Campaign state: PAUSED." All 18 Mike leaves are `[pending]`; 14792, 14804, 14805, 14809 and 14810 are `[in_progress]`.
- **`R/docs/work-logs/2026-12-03-installed-source-publication-result.md`**: "Task 14792 passed sixteen checks and failed its four public properties. Three failures reach the existing owned-engine rejection of cross-category unary rules." The function property's "later full-key assertion incorrectly equates ordinary rewrite output with stored source construction."
- **`R/formal/rocq/rewrite_extension/property-maps/InstalledSourcePublicationResult.json`**, `remaining`: connect "the original cross-category unary path in the owned engine"; correct the function property "then rerun all four publication properties"; correct the whitespace property; complete the commit.
- **`R/docs/work-logs/2026-12-06-generated-map-operation-categories.md`**: "HEAD still constructs HashMapLit<K,K> in that action"; "The shared Cargo batch has not run."
- **Other untracked logs:** `2026-12-04-declared-map-value-category.md` (14805, "Rust validation remains pending"), `2026-12-05-generated-collection-source-binding-result.md` (14804, "This draft does not claim that the Table test passed"), `2026-12-06-selected-map-sampling-admission.md` (14810, "Compilation and the property test remain pending").
- **The only JSON log in the MeTTaIL repo**, `2026-11-30-identifier-admission-component.json`, is about task 14584, not the Mike group.

## 6. Property maps

None of the 37 maps in `R/formal/rocq/rewrite_extension/property-maps/` is owned by an open Mike leaf. Planned properties for those leaves live in `R/formal/rocq/rewrite_extension/contracts/` (47 files).

**`rewrite_extension/property-maps/`** (task; recorded status):
- `ActionOccurrenceSelection` (14212; passed) — ordinary parameter occurrence selection.
- `CompleteSelectedLayouts` (14780; passed) — selected layout annotations to the physical roster.
- `CompleteStoredHeadAdmission` (14783; passed) — stored outer heads keep layout and presence.
- `CompleteStoredPayloadRecords` (14783; passed) — one positional payload record observation.
- `ContextPreparationAst` (14506) / `ContextPreparationCanonical` (14507) — context preparation and classifier inputs, per adapter.
- `CopiedStoredFieldAdoption` (14746; parent controls open) — copied stored field adoption.
- `FieldLayoutCallbacks`, `FieldLayoutCompletion`, `FieldLayoutFold`, `FieldLayoutSyntax`, `OwnedFieldLayout` (all 14523) — field layout traces, completion, fold, syntax walk, source extraction.
- `FieldLayoutConsumers` (14417-14420, 14206, 14207; passed) — consumers of slot and traversal laws.
- `IndexedScopeConsumerOperations` (14205, 14206, 14209, 14211; passed) — 49 scope consumer mappings.
- `InstalledArgumentInverse`, `InstalledArgumentJoin` (14547; passed) — indexed gather and source join for installed argument plans.
- `InstalledMlamSource` (14789; passed) — MLam source transport.
- `InstalledRawInputCoordinates` (14783; Rust draft tests pending) — raw input paths and coordinates.
- `InstalledSourceProducerAmendment` (14785; draft) — four producer claims.
- `InstalledSourcePublication` (14785; final gate pending) — the three publication laws.
- `InstalledSourcePublicationResult` (14785/14792; "implementation-applied-r4-failed…") — law-to-property status and `remaining`.
- `InstalledStoredFieldTransport` (14586; implementation pending) — selected scope keeps paths and payload.
- `LocalConnectionProofResults` (no task; Rust pending) — local connection proof results.
- `NamedFamilyPlanning` (12354) — named-family observations in the shared plan.
- `NominalFreeTransport` (14790; passed) — nominal Free transport.
- `RegistrationStorage` (14513, 14514) — source registrations and image framing.
- `RetainedFamilyOutputAst` (14508) / `RetainedFamilyOutputCanonical` (14509) — retained role, graph and planner observations.
- `ScopeLayoutActivation` (14213; passed) — scope layout activation.
- `SoleMapPairDispatch` (14733; passed) — sole Map pair dispatch.
- `SourceBindingReaderAst` (14504) / `SourceBindingReaderCanonical` (14505) — observations fed to the binding-role classifier.
- `SourceRewriteRegistration` (14512) — derivation descriptor preparation.
- `SourceStoredLayoutDeclarations` (14781; passed) — stored layout declarations.
- `StoredFieldReflectedCodec` (14734; commit pending) — reflected codec for stored fields.
- `StoredFieldValidationWorklist` (14745; passed) — validation worklist order and multiplicity.
- `StoredLayoutImageTransport` (14782; passed) — layout table transport to the image.

**`rho_bridge/property-maps/`**: `GeneratedMapOperationCategories` (14809; batch pending); `SelectedMapSamplingAdmission` (14810; "Rust validation pending").

**`runtime_grammar/property-maps/`** (by name): `BooleanProjectionSelection` (12042), `DefaultWhitespacePrefix` (14798), `InstalledFltOptionalGrammar` (14518), `InstalledSharedRoute` (12013), `InstalledSourceRoots` (14519), `SemanticFailureEvidenceTransfer` (8995), `SemanticNormalizationKernelDiff` (8996).

**`prattail_wpda_runtime/property-maps/`** (34 files). Relevant to the open leaves:
- `GeneratedCollectionSourceBinding` and `…Result` (14804; "implemented-in-scratch-tests-pending").
- `DeclaredMapCategoryConnection` (14805; "formal-passed-rust-pending").
- `AccountedRuntimeSourceView` (14784), `AccountedSelectedComparison` (14791), `CanonicalCollectionObservation` and `…Result` (14803), `DdlTerminalObservation` (14799), `OwnedGuestPredicateSource` (14788), `SharedPassivePayloadRecords` (14787).

The other 24 are parser and owned-engine maps, listed by name only: `AdmittedAuthoredReader`, `AuthoredActionOccurrences`, `AuthoredMultiTypeProjection`, `GeneratedLeadingRoutes`, `IndependentGrammarPublication`, `LeadingCallRegressionGate`, `LeadingCategoryContinuation`, `OwnedActionSourceRetention`, `OwnedBinderDispatchConnection`, `OwnedBinderPatternErasure`, `OwnedClosedSemanticKeys`, `OwnedClosedSourceView`, `OwnedIdentifierRepeatConnection`, `OwnedLeadingRoutes`, `OwnedLeadingTokenCapture`, `OwnedReductionSourceProjection`, `OwnedSourceConstructorRoster`, `OwnedSourceValueCarrier`, `OwnedSynthesizedActions`, `OwnedSynthesizedProviderPublication`, `RecoveryEventIndex`, `RecoveryMarkerAttachment`, `RuntimeIdentifierSelection`, `StructuralIdentifierRoutes`.

## Hypotheses (not established by reading)

- **H1.** 12367 needs evidence reconciliation, not new code; it looks satisfied by work landed under 13965-13969.
- **H2.** Named context rules cannot fire as specified until a family typed by graph `R` can premise on `R`'s own relation. The image `Transition { source, target }` premise (`R/grammar-core/src/theory_image.rs:322-325`) has no graph field, so this is a design choice tied to 12368.
- **H3.** The macro legs of 12366 and 12370 need a HOL carrier pair for a graph sort before `[R -> R]` can compile.
- **H4.** 12369 is gated by, in order: 12347 decode arms with 12345 AST storage, then 12368, 12365, 12359; and 12351-12353 if the fixture must return "the same admitted evidence".

## Key files (absolute)

- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/docs/rewrite-families.md
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/wire.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/ddl_ast.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/ddl_ast/context_tests.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/languages/tests/rholang_ddl_extension.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/dovetail-runtime/src/semantic_transition_kernel.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/dovetail-runtime/tests/rewrite_families.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/theory_compile.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/src/gen/type_expr_walk.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/macros/tests/support/function_demand.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/ast/src/analysis/binder_float.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/installed_flt/optional_grammar_tests.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install/tests/source_publication.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rewrite_extension/contracts/RewriteDdlLoweringTransport.json
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/rewrite_extension/property-maps/InstalledSourcePublicationResult.json
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/docs/work-logs/m1-progress-20261130-continuation.json
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/docs/work-logs/m1-status-20261208-current.txt
