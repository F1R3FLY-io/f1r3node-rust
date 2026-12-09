> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only design agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of gate G2. Decision D9 replaced the four proposed kernel lemmas with property tests.

# Mike's syntax (11803): implementation architecture and build order

This agent is read-only, so I wrote no plan file and this report is the deliverable. I ran no builds or tests. "Verified" means verified by reading.

Paths: `R` = `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust`, `K` = `R/dovetail-runtime/src/semantic_transition_kernel.rs`, `N` = `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang`, `F` = `R/formal/rocq/rewrite_extension`.

## 0. Hypothesis verdicts

| H | Verdict | Evidence |
|---|---|---|
| H1 (12367 needs only evidence) | Holds | Membership is stored and checked at `R/grammar-core/src/theory_image.rs:107`, `K:1319-1379` and `R/grammar-core/src/rewrite_registration.rs:45-85`. Levels, cycles and common root are at `R/grammar-core/src/rewrite_family/named_graphs.rs:60-93`. The image stores no level; the endpoint chain derives it. |
| H2 (no premise on R's own relation) | Holds, both parts | The `Transition` premise calls `match_rewrite_relation_accounted(source_declaration.sort, ..)` (`K:4437-4452`), which applies the unnamed mask (`K:2278-2283`, `K:1295-1313`). `Transition { source, target }` has no graph field (`theory_image.rs:322-325`). |
| H2 correction | No image change is needed | The image already carries `rewrite_registrations` with `program`, `graph`, and per-family `premise`, `premise_index`, `plan.graph` (`theory_image.rs:594-601`, `770-857`). The kernel never reads them (only `K:14281`, a test fixture). |
| H3 (macro needs a HOL carrier pair) | Holds | `compute_hol_domain_pairs` iterates only `language.types` (`R/macros/src/logic/common.rs:44-68`). Graphs live in `language.rewrite_graphs` (`R/ast/src/language/model.rs:67`). `[R -> R]` therefore fails at `R/macros/src/gen/type_expr_walk.rs:89-95`. The macro emits only graph metadata (`R/macros/src/gen/runtime/metadata.rs:101`). |
| H4 (gate order for 12369) | Incomplete | The decode and storage part holds. Four prerequisites are missing from the list; see below. |

Missing from H4:

1. **Premise graph fix (H2).** No context rule fires without it.
2. **Scope bridge.** Rule patterns use nominal `Abstraction{sort}[binder, body]` (`R/dovetail-runtime/src/theory_image_compiler.rs:1110-1116`). Installed terms use locally nameless `StoredFieldHead::Scope` and `Bound{depth,slot}` (`K:41-75`, `R/rholang-runtime/src/installed_flt.rs:823-864`, `1032-1050`). The unifier requires operator equality (`K:10411`). `installed_flt.rs` contains no `Abstraction` handling (grep). So no rule can open or build a binder on the installed route.
3. **Graph sorts in the installed adapter.** Every non-syntax sort is `InstalledFltSort::Unsupported` (`installed_flt.rs:459`). `R/rholang-runtime/src` never mentions `RewriteGraph`.
4. **Canonical emission.** `presentation_to_value` emits `language/2` with no `graph`, no `rewrite_graphs`, and no equation context (`R/mettail-elab/src/canonical.rs:555-688`).

## 1. Formal coverage

**Verified facts**

- `F/theories` has 111 files. A scan finds no `Axiom`, `Parameter`, `Admitted`, or `admit`. `verify.py:148` forbids them, and `verify.py:163` requires "Closed under the global context" for each exported law.
- G01 (`RewriteIntegratedExtension.v`) fixes one finite fixture: sorts `R:Proc`, `R2:R`, `R3:R2`, function sorts 40-43, derivation constructors 70-77, `MakeXForm` 99. Its `meaning` is hand-enumerated. `G01.md` states that it does not establish that the Rust interfaces accept the extension.
- The checked model fixes these meanings:

| Topic | Theory and anchor |
|---|---|
| Declaration resolution, aliases, levels | `NamedRewriteGraphs.v` (`registry_admission_is_exact`, `closed_cycle_refuses_registry_admission`, `conflicting_roots_refuse_registry_admission`) |
| Binding roles, typing | `RewriteBindingRoles.v`, `RewriteEvidenceTyping.v:48,79,110` |
| Family meaning | `RewriteScopedFamilyEvidence.v:464-475`: the child must be `RegisteredEvidence` in the declared graph. The base `valid_transition` (`RewriteEvidence.v:191-201`) is graph-agnostic. |
| Derivation values | `RewriteEvidence.v` (`distinct_source_rules_remain_distinct_evidence`, `a_rule_cannot_move_to_another_graph_with_the_same_endpoint`) |
| Transformers | `RewriteStoredFunctionSafety.v:284,408` |
| Nested graphs | `RewriteGraphLevelClosure.v:118,137,159` |
| Freshness | `TypedRewriteContext.v:43-51,242-246,269,280`; `RewriteRuleContextBoundary.v:116,249,273-297` |
| Elaboration transport | `RewriteDdlLoweringTransport.v:234-268`; the Module, Macro and Canonical transport files |

**Premises that count as assumptions if not discharged**

- The frontend and kernel correspondences are conditional theorems. Section `Variable`s stand for Rust calls: `decode_ddl`, `elaborate_ddl`, `encode_presentation` (`RewriteIntegratedExtension.v:5119-5121`), `compile_context` (`:4934`), `macro_compile` (`:4762`), `validation_result` (`:4728`), and about 90 more in `SourceConnection` (`:2892-3069`).
- There are 19 `Hypothesis` lines. The ones that carry semantic weight:
  - `encoded_exact` (`RewriteIntegratedExtension.v:692`)
  - `comparison_refines` (`RewriteEvidenceEquationUse.v:65`)
  - `seed_*` (`RewriteEvidenceSupport.v:1204-1209`)
  - `field_check_sound`, `assembly_observation` (`InstalledSourcePublication.v:14,16`)
  - `signature_prefix`, `image_prefix` (`RewriteUnkeyedFieldCorrespondence.v:1051,1054`)
  - `next_exact`, `visit_exact`, `initial_exact` (`RewriteFieldLayoutFold.v:65-71`)
  - `Hencoded` (`RewriteGraphLevelClosure.v:396`)
- They are logically closed. A strict reading of "no assumptions written in the repository" needs an owner ruling.

**Minimal additional proofs (proposal)**

| Id | Precedes | Theorem in words | Size |
|---|---|---|---|
| P-A | Kernel graph selection | A membership table built from graph sorts and registrations selects exactly the rules registered in graph g. A premise with no registered graph selects exactly the current unnamed set. | S |
| P-C | Scope bridge, freshness, application | For stored `Scope[b]` and a fresh atom a: close(open(b,a),a) = b. The opened atoms that occur in a matched value equal the formal `dependencies`. The check "every opened atom outside `dependency_scope` is absent" is equivalent to `check_dependency_bound`. open(b, arg) on a closed argument equals `MonikerScopeInstantiation`. | L |
| P-D | Derivation values | Replay admits a constructor term `c(args)` iff a `RegisteredEvidence` witness reads back to it. Template instantiation of the registered left and right sides yields the witness endpoints. | M |
| P-E | Macro classifier and carrier | Context-implied freshness equals the explicit premise set. Adding graph sorts to the HOL pair set leaves languages without graphs unchanged. | S |

Decode, storage and canonical emission need no new proof. The existing transport theorems cover them once properties discharge their observations.

## 2. Kernel and type design

| Item | Verified anchor | Proposal |
|---|---|---|
| (a) Premise on a graph's own relation; suppression | Mask in `SemanticTransitionMatcher.unnamed_rewrite_programs` (`K:1256-1263`). A family lowers to `["typed", source, endpoint]` plus `["~>", source, target]` (`R/mettail-elab/src/theory_compile/rewrite_family.rs:785-801`), so the source variable is `OrdinaryValue`. | Replace the mask with `graph_membership: Option<Box<[Option<TheorySortId>]>>`. Add a sorted `family_premise_graphs: Box<[(TheoryRuleProgramId, u32, TheorySortId)]>` built in `restore` (`K:1382`) from `image.rewrite_registrations`. Fail closed if the registered premise is not the matching `Transition`. Add `TransitionRuleSelection::GraphRelation { graph, upper_exclusive, membership }`. Dispatch at `K:4437` on (rule, premise). Legacy families and explicit `if S ~> T` keep the unnamed relation. |
| (b) Graph-selected entry | `SemanticExecutionSelection` (`K:1230-1235`); `RewriteStep` arm (`K:3816-3865`); `retain_evidence` (`K:3699`). `ActionRules` ignores the mask (`K:1290`). Actions select rules by name (`theory_image_compiler.rs:2110-2124`, `2173-2182`). | Kernel: `GraphStep(TheorySortId)` reusing the step-roster path, with input sort = endpoint and right `Reduce`. Service: `SemanticOperation::Step(&'a str)` resolved against `theory.sorts` of kind `RewriteGraph` in `select_semantic_operation` (`R/rholang-runtime/src/semantic_service.rs:1686-1763`). Graph and ordinary names share one namespace (`named_graphs.rs:56-58`). The first slice needs neither: a `Data` action `"transition":["rewrite","Fst"]`, `"execution":"one_step"` (`R/mettail-elab/src/schema.rs:1990`) already selects one member. |
| (c) Derivation values | Each graph rule reserves a constructor whose domain is the original value declarations (`R/mettail-elab/src/theory_compile/source_registration.rs:33-78`). The equation carrier already treats graph sorts as constructor sorts (`equation_section/carrier.rs:225,246-253,298`). Receipts hold `Transition { rule, premise, child_rule }` (`K:7357-7361`). `FamilyAsValue` is refused (`R/grammar-core/src/rewrite_family/binding_roles.rs:320-324`). | No new operator or sort kind. A value of sort g is a constructor term. Introduction: at frame completion of a registered program, build `c(args)` from the registration context. Ordinary args come from the substitution. A family with no domain takes the child derivation. A family with domains takes the closed scope over it. `endpoint(d, side)` instantiates the registered left or right side. `admit(d)` replays the registered program with a forced substitution and recursively admits children. Identity is the e-class of the term, never the endpoint pair. Equations between derivations run only as declared equation programs through an action (`["equation", name]`), with an elaboration-time endpoint comparison. No authority is added: values are inert, and every execution still requires `Reduce`. |
| (d) Application (12365) | `Substitution` is structural only (`K:10709-10724`). `instantiate_rule_term` has no beta (`K:12792+`). | In the `Apply{Substitution}` arm: if the function value is a stored `Scope`, return open(body, argument). Otherwise keep the node. The generated `instantiate_scope` operates on generated enums, so it stays the macro-lane mechanism. Kernel reuse: `StoredScopeFrame` and `validate_stored_bound` (`K:7736`, `8909-9223`). |
| (e) Context freshness (12359) | The kernel never reads `dependency_scope` or `local_binder` (grep). An unbound slot gives `InvalidImageEvidence` (`K:12694-12696`). `freshness_holds` (`K:12548-12599`). | Open on match: unify clause `Abstraction` with ground `Scope` by binding the binder to a fresh `Free{sort}` atom and matching the opened body. After matching, call `freshness_holds(atom, value(v))` for each opened atom outside `dependency_scope(v)`. Close on reconstruct. Allocate a fresh atom for a `local_binder` slot. Refuse any output that still contains an atom from this execution; this is the escaped-dependency negative. For the reverse equation direction, add the Miller pattern rule `(eval q x)` with `x` the enclosing binder. |
| (e) 12360 macro classifier | The classifier needs `B(^x. Var)` and explicit premises (`R/ast/src/analysis/binder_float.rs:472-486`, `622-666`). `Equation.type_context` exists (`model.rs:290`). | Normalize `B(q)` with `(eval q x)` to the existing shape. Synthesize `x # p` for each context-declared floated variable. Then call the unchanged `premises_are_exactly_float_freshness`. |
| (f) HOL carrier (12366) | See H3. `R/macros/src/gen/compose_gen.rs:244` is a `Box<dyn Any>` field emitter. | Treat each graph as a synthetic category: one enum variant per member rule, plus `Lam` and `Apply` per demanded pair. Extend `compute_hol_domain_pairs`. Emit no `dyn Any`. |
| (g) Module leg (12345) | `Builder` has no graph variant (`R/mettail-elab/src/ast.rs:187-201`). `Equation` has no name or context (`:402-409`). `Sort` is `Cat` or `Coll` only (`:343-347`). The parser expects `{` right after `Rewrites` (`parse.rs:537`, `599-609`). `Presentation` has no graphs (`pres.rs:73-91`). | Add `graph: Option<Ident>` to `RewriteDecl`, a graph header entry in `Presentation` with lattice rules, `name` and `context` on `Equation`, and a complete-type sort variant. Emit `rewrite_graphs`, `graph`, and context, and promote to `language/3` (the schema already accepts them: `schema.rs:3825-3896`). |
| (h) Wire arms (12347) | `decode_builder` tags (`R/mettail-elab/src/wire.rs:387-416`), `decode_binding` (`:752-778`), `decode_equation` (`:830-848`). Emission at `R/rholang-runtime/src/ddl_ast.rs:538-587`, `1244-1264`. | Add arms `rewrites-named`, `equation-typed`, `binder-typed`, and complete-type `binding`. |

## 3. Build order

Sub-batches in one batch touch disjoint files and can run in parallel. Kernel work is serial because `K` is one file of 16,763 lines. Put new kernel code in submodules beside `equation_section.rs`.

| Batch | Leaves | Files | Formal prerequisite | Gate test | Size |
|---|---|---|---|---|---|
| 1a | — | `F/theories` (new selection file), contract JSON | — | `verify.py` run for P-A | S |
| 1b | 12347 (graphs), 12345 (storage) | `mettail-elab/src/{ast,wire,interp,pres,canonical}.rs` | Existing transport | The actual `mettail-ddl-ast/2` value of `Rewrites R(Proc){First;Fst;Snd}` elaborates to a hand-written `language/3` value with one graph and three registrations | M |
| 1c | 12357 blocker, 12368 selection | `K`, new `semantic_transition_kernel/graph_selection.rs` | P-A | New property in `R/dovetail-runtime/tests/rewrite_families.rs`: a named family fires only members of its graph, a legacy family fires only unnamed rules, and the receipt names the child | M |
| 1d | 12369 (first slice) | New `R/rholang-runtime/tests/fixtures/rewrite_graph_slice.rho`, new `R/rholang-runtime/tests/rewrite_graph_slice.rs` | 1a-1c | Install through inline DDL. `Reduce("fst")` on `app(mark(0),z)` returns exactly `app(0,z)` twice (First and Second). Unnamed step returns nothing. | S |
| 2a | — | `F` | — | P-C checked | L |
| 2b | 12347 rest, 12345 rest | `mettail-elab/src/{ast,wire,parse,interp,pres,canonical}.rs` | Existing transport | Typed equation and `[R -> R]` field round trip. Module text equals DDL value. | L |
| 2c | 12366 macro, 12360 | `macros/src/logic/common.rs`, `macros/src/gen/types/enums.rs`, `macros/src/gen/type_expr_walk.rs`, `ast/src/analysis/binder_float.rs` | P-E | Macro fixture with `MakeXForm` compiles. Classifier accepts the typed-context extrusion and still rejects a missing premise. | L |
| 2d | 12368 public, 12367 evidence | `rholang-runtime/src/semantic_service.rs`, `installed_flt.rs`, `semantic_service/wire.rs` | P-A | `Step("R")` roster equals the union of per-rule actions. An R value round-trips through the adapter. | M |
| 3 | 12359, 12365, 12357 (Body, Scope) | `K`, new `scope_bridge.rs` | P-C | `Scope` under one and two binders, ScopeExtrusion forward, capture and escape refusals, all on the installed route | XL |
| 4a | — | `F` | — | P-D checked | M |
| 5 | 12351, 12352, 12353, 12366 installed | `K`, new `derivation.rs` | P-D | Identity transformer returns the same exact key. `Fst` lift is admitted. `Prefer` steps `First(p)` to `Second(p)`. | XL |
| 6 | 12369 | New fixture, test module, and `N/node/src/rust/api/repl_grpc_service.rs` test | All above | Composed fixture, install level and node route | M-L |
| 7 | 12348, 12361, 12370, 12371 | `mettail-elab/tests/corpus.rs`, `macros/tests`, `ast/tests`, `dovetail-runtime/tests`, contracts, docs | — | Four frontends give equal `TheoryCoreV1` and equal step rosters | L |

## 4. Fixtures and properties

**Fixture (proposal).** `R/rholang-runtime/tests/fixtures/rewrite_composition.rho`, plus `rewrite_composition_application.rho` for the node. Outline:

```
Types { Proc; Name; noadmit RewriteTransformer; noadmit Job; }
Terms { Zero; Mark p; App p q; Par p q; Use n; New ^x.body:[Name -> Proc];
        MakeXForm . xform:[R -> R] |- "K" "<" xform ">" : RewriteTransformer;
        IdSeed; FstSeed q; Run k d:R : Job; Ran d:R : Job; }
Rewrites R(Proc) { First; Second; Fst; Snd; Scope(f:[Name -> R]) }
Rewrites R2(R)   { Prefer(p:Proc): (First p) ~> (Second p); }
Rewrites { MkId: (IdSeed) ~> (MakeXForm ^r.r);
           MkFst(q:Proc): (FstSeed q) ~> (MakeXForm ^r.(Fst r q));
           ApplyXForm(xform:[R -> R], d:R): (Run (MakeXForm xform) d) ~> (Ran (eval xform d)); }
Equations { ScopeExtrusion(p:Proc, q:[Name -> Proc]): ... }
Data({"oslf": {"actions": [one_step actions per rule; ["equation","ScopeExtrusion"]]}})
```

Rules produce the transformers, so the fixture needs no surface syntax for lambdas or derivations. Every constructor has terminals, and no field is a collection.

**Expected exact results**

- `Scope` on `new x. mark(use(x))`: two occurrences with equal target `new x. use(x)` and distinct child rules.
- `Fst` leaves the sibling unchanged.
- Extrusion of `par(use(a), new x. use(x))` gives `new x. par(use(a), use(x))`.
- Identity application returns the same exact key.
- `Prefer` on `First(0)` gives `Second(0)` once, and nothing on `Second(0)`.

**Negatives**

| Case | Variant | Refusal site |
|---|---|---|
| Capture | Reverse extrusion on `new x. par(use(x), use(x))` | Runtime dependency check (batch 3) |
| Escaped dependency | `Leak(f:[Name -> R]): (New ^x.(s (f x))) ~> (t (f x))` | Output atom scan (batch 3) |
| Wrong level | `Rewrites R2(R) { Bad(p:Proc): (Mark p) ~> p; }` | `source_registration.rs:238-252` |
| Unresolved alias | `xform:[Rewrite(Name) -> Rewrite(Name)]` | `R/mettail-elab/src/schema/graph_aliases.rs:55-58` |

A rule-context `Rewrite(X)` with no graph silently stays a legacy family (`R/mettail-elab/src/schema/rule_context.rs:105-124`). It is not a negative.

**Drivers**

- Install level: copy `R/rholang-runtime/src/language_install/tests/regex_gslt.rs:936-1021` (`rholang_ddl_candidate`, `install_all`, `construct_template`, `execute_semantic`, exact `Par` equality) into `language_install/tests/rewrite_composition.rs`.
- Until the `source_publication` unit-test module compiles (`language_install.rs:4106`), keep the gate as an integration test beside `R/rholang-runtime/tests/inline_ddl_demo.rs`. That target does not compile unit-test modules.
- Node: copy `actual_regex_application_uses_shared_provider_public_route` (`N/node/src/rust/api/repl_grpc_service.rs:579-850`): independent expected install, `service.eval`, `get_data` on named channels, and comparison with `reflected_constructor`. The reduce call shape is `[1, *lang, "action", term, ...]` (`R/rholang-runtime/src/semantic_service/wire/tests.rs:665`).

**Contract mapping (verified)**

- A row carries `implementation_property_status` and `test_functions`, a list of strings.
- Many rows may cite one function: 40 functions already carry 478 citations, and one function is cited by 56 rows. Property maps use `law`, `test_file(s)`, `test_functions`, with up to 32 laws per function.
- `verify.py` does not read `test_functions`.
- The Mike leaves own 478 planned rows. That is 339 rows without 12345, 12347 and 12367, which matches the "about 340" figure.
- The 478 rows fall into exactly 46 distinct `behavior_contract` texts (30 for the 339-row subset).

Proposal: write one generator-driven property function per behavior contract, 46 in total. Each holds a `LAWS` table and one assertion per row name. Add a name-existence check to the evidence run.

**Generator (proposal).** Follow the precedent `language(context, explicit, salt)` in `R/dovetail-runtime/tests/rewrite_families.rs:139-235`.

- Generate salted category, graph, rule and constructor names; chain length 1 to 3; declaration order permutations; equal binder spellings; bodies of at most 12 nodes with a binder-use probability and ambient free names.
- An independent first-order oracle with named terms computes successors, derivation trees, and free dependencies.
- The macro leg uses fixed salts, because a proc macro cannot run on generated text.

## 5. Dependence on the source-publication chain

- `publish_source` (`R/rholang-runtime/src/installed_flt/source_publication.rs:320-748`) runs when a template parse carries a `source` and the profile is not `StructuralOnly` (`R/rholang-runtime/src/language_install.rs:2158-2235`). It is the only construction path that emits stored `Scope`, `Bound`, `Free`, and layout nodes (`source_publication.rs:444-523`).
- Mike features that need it: every fixture input with a binder (`New`, `Lam`) and every stored function field (`K<xform>`). They use the `Term`, `Scope`, `BoundVariable`, `FreeVariable`, and `TemplateHole` arms, which exist.
- I did not confirm when a parse carries a `source` for binder-free terms. If it always does in a non-structural theory, the first slice (1d) also depends on `publish_source`.
- Cross-category unary rules and collection and Map source binding (`:524-583`) can be deferred until after the composed fixture passes. The condition is that the fixture grammar has no collection or Map field and no terminal-free unary production. The outline above satisfies it.

## 6. Size and risk

Honest total: about 3 weeks for one writer. Batches 3 and 5 are each XL.

**Top risks**

1. **Two scope representations.** Everything under a binder on the public route needs the open and close bridge, which changes matching, reconstruction, and the exact keys in receipts. It also needs P-C.
2. **Values without syntax.** Graph sorts have no grammar category. A field `d:R`, and any route by which a caller obtains or passes a derivation, has no verified transport. This needs an owner decision before batch 5.
3. **Conditional formal model and a serial kernel file.** The design could diverge from G01's fixed handles and indices. The tree also has 70 modified and 113 untracked files.

**Leaves already satisfied or ill-posed**

- 12367: satisfied; map its 15 rows.
- 12368: per-rule graph entry already exists through actions. Only roster selection and public naming remain.
- 12352: 3 rows; it is the same template instantiation as 12351. Merge them.
- 12348, 12361, 12370: one corpus, three citations.
- "Wrong graph level": only an endpoint-sort mismatch is detectable. State it that way.
- 12360: larger than stated. Mike's equation is outside the present classifier shape.

## 7. Unverified hypotheses

- Image premise numbering equals the core arena numbering used by registrations.
- The certified equation section tolerates an equation with an RHS-local binder at install time.
- `bindings.constructor` resolves a derivation constructor once graph sorts are admitted.
- An action may name an equation whose reverse program never matches.
- The module-language `Data` path carries actions identically in all four frontends.
- I did not re-read `R/macros/src/gen/term_ops/normalize.rs:4518-4700`.

### Critical Files for Implementation

- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/dovetail-runtime/src/semantic_transition_kernel.rs`
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/wire.rs`
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/canonical.rs`
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/installed_flt.rs`
- `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/grammar-core/src/theory_image.rs`
