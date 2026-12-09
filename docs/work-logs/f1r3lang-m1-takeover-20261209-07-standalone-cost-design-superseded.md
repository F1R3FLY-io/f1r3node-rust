> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only design agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Superseded. Decisions D11 and D12 of 2026-12-09 moved the base to `ca-canary`. This design is for the old base and is not implemented. Phase B0 of the base replacement can use its findings.

# M1 standalone cost integration: design report

**Roots.** R = `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust` (HEAD d233f818). N = `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang` (HEAD 4f90bdc38). Every path below is absolute under one of these roots.

**Tags.** [V] verified by reading. [P] design proposal. [H] unverified hypothesis.

I ran no build and no test, and I wrote no file. Tracker text comes from `N/docs/work-logs/m1-status-20261206-refresh-tree.json`.

**Main result.** A costed theory with rewrites cannot be installed from source today, and the funding path runs only in tests. Two owner rulings block closure: the standalone supply mapping for 10851, and the authoring surface for 10846 and 10847.

## 1. Cost(G) authoring surface (10846, 10847, 12054-12058)

**Verified facts**

- [V] One spelling exists: canonical `language/3` data. The decoders are in `R/mettail-elab/src/schema.rs`: `decode_interactive` :2375-2387, `decode_continued` :2389-2420, `decode_cost` :2422-2461, `decode_cost_grade_rules` :2463-2484, `decode_resource_projection` :2486-2499.
- [V] The primary DDL already transports this data. `Data({"oslf": {...}})` becomes a canonical fragment (`R/mettail-elab/src/interp.rs:386-411`, :743-835). Equal duplicates merge (`schema.rs:1147-1175`).
- [V] The `language!` macro and module authoring have no spelling. The paper defines the structure only (`continued-gslt-cost-v2.tex:674-694` in the publications tree).
- [V] No producer builds a grade root. A grade row is `[rewrite_name, u32 arena index]` (`schema.rs:2476-2481`). `compile_rewrite` compiles only left, premises and right, then seals the arena (`R/mettail-elab/src/theory_compile.rs:715-728`, :786). Rewrite rows accept no `grade` key (`schema.rs:3833-3849`).
- [V] Consequence: a source-authored costed theory with rewrites fails with `MissingCostGrade` (`R/grammar-core/src/language_core.rs:476-482`). The only passing canonical test has no rewrites (`schema.rs:7151-7349`).
- [V] Approved documents restrict new syntax:
  - `R/docs/design/plans/module-ddl-full-surface-syntax.md:222` says no standalone builder follows from the `oslf.interactive`, `oslf.continued` and `oslf.cost` fields.
  - `R/docs/design/plans/oslf-authored-witness-admission.md:13-17` forbids new mandatory authoring blocks.
  - `R/docs/architecture/cost-g-funding-projection-v2.md:120-122` puts the funding selector in `Options` and holds the spelling for review.

**Proposal**

- [P] **Step 1, the grade producer (the real blocker).**
  1. Accept a term pattern as the second element of a `grade_rules` row. Keep the `u32` form.
  2. Retain the rows as pending role values (precedent `schema.rs:410-416`).
  3. In `compile_rewrite`, compile the pattern after the right side and before `compiler.finish()`, with `compile_pattern(.., Some(signature_sort), Side::Right, ..)`.
  4. Emit `CostGradeRuleV1 { rewrite, term }`. The grade then shares the rule substitution, as `language_core.rs:797-800` requires.
- [P] **Step 2, optional sections in `Options { Semantics { ... } }`.** Add `Interactive`, `Continued`, `Cost` and `Funding` beside `Limits`. Use the canonical key names as field names, so no mapping table exists.

```
Options { Semantics {
  Interactive { cut = "..."; channel_sort = Chan; datum_sort = Datum; continuation_sort = Kont; }
  Continued   { k = "..."; kp = "..."; ke = "..."; k_prime = "..."; near = "..."; compute = "...";
                section = "..."; wrappability = "..."; quote_faithfulness = "..."; }
  Cost { base = "..."; signature_sort = Sig; stack_sort = Stack; wrapped_sort = Wrapped;
         located_sort = Located; product = SigProduct; unit = SigUnit;
         rules = [...]; eta = "..."; mu = "..."; map = "..."; laws = [...];
         Grades { default = (SigTick); StartNullable = (SigUnit); } }
  Funding { projection = GradeDemand; }
  Limits { max_grade_bits = 128; }
} }
```

| Layer | File and anchor | Change |
|---|---|---|
| Grammar | `R/languages/src/rholang.rs:2788-2791`, keyword list :82 | New `DdlOptionSection` alternatives, `DdlProfileAssignment`, `DdlGradeAssignment` (value `DdlRuleAst`). Declare them last (:2666-2672, :2683-2685). |
| Source policy | `R/languages/src/rholang/source_profile_policy.rs:161-173` | Field policy rows |
| Lowering | `R/rholang-runtime/src/ddl_ast.rs:355-372`, `ddl_ast/admission.rs:142,361,376` | Tags `option-semantics-interactive`, `-continued`, `-cost`, `-funding`. Nodes `profile-assignment`, `grade-assignment`. Admission rows. |
| Decode | `R/mettail-elab/src/wire.rs:418-505` | Arms in `decode_options_builder`, with the same duplicate and unknown-field refusals |
| AST | `R/mettail-elab/src/ast.rs:187-230` | New `OptionSection` variants |
| Compose | `R/mettail-elab/src/interp.rs:671-741` | Add `oslf.interactive`, `oslf.continued`, `oslf.cost` to the fragment that carries `limits` |
| Canonical | `schema.rs:2463-2484`, :5436-5455. `theory_compile.rs:698-795` | Step 1 |

**Reused validation.**
- `ContinuedRequiresInteractive` and `CostRequiresContinued` (`language_core.rs:168-173`).
- Sort and constructor checks (:379-452).
- Unique and complete grade rosters (:453-482).
- `CostImageV1::compile` and `validate` (`R/grammar-core/src/cost_image.rs:149-291`).
- Install sealing (`R/grammar-core/src/installed.rs:2257-2271`).

**12058.** [P] "Approved checked default expansion" can mean one thing only:
- The author writes `default = <closed Sig term>`.
- Elaboration expands it to explicit rows before validation.
- Canonical output holds explicit rows only, so the DDL and data spellings give one fingerprint.
- No row and no default still gives `MissingCostGrade`.
- I found no approval record. The owner must approve the keyword.

[H] `rewrite_family::normalize` (`theory_compile.rs:708-709`) can create derived rules. Check that derived rules keep the authored name before you bind grades by name.

## 2. Graded execution and funding (10848-10851)

| Stage | Anchor | State |
|---|---|---|
| Install seals the cost image | `R/grammar-core/src/installed.rs:2257-2271`. Profile from `theory.cost`: `R/dovetail-runtime/src/theory_image_compiler.rs:131-150` | [V] works |
| Step to grade | `R/dovetail-runtime/src/semantic_transition_kernel.rs:3906-3954` | [V] Only `Action` and `RewriteStep` accept a cost image. |
| Relation route | Same file :3531-3560 | [V] Passes `cost_image: None`. A costed `observe-relation` returns `ResourceGradeUnavailable` (wire code 4, `R/rholang-runtime/src/semantic_service/wire.rs:454`). |
| Service | `R/rholang-runtime/src/semantic_service.rs:729-849` (actions), :1994-2031 (step rosters). Lookahead: `R/rholang-runtime/src/speculation/installed_provider.rs:51-75` | [V] Carries `Checked` and `CheckedTraceV2`. |
| Public wire | `R/rholang-runtime/src/semantic_wire/receipt.rs:270-322` | [V] The resource is at receipt index 9. |
| Grade to host demand | `semantic_service.rs:917-1132`, `semantic_service/funding_projection.rs:84-376`, `R/rholang-runtime/src/rholang_ast.rs:1000-1037` | [V] No production caller. Tests only (`funding_roster_tests.rs:334`, :557). |
| Demand to funding check | `N/rholang/src/rust/interpreter/accounting/resource_logic.rs:69-153`, :200-258 | [V] "No live gate calls this checker" (:20-23, :196-199). |
| Standalone supply | `N/node/src/rust/runtime/f1r3lang.rs:229-273`, `N/node/src/rust/api/repl_grpc_service.rs:127-133`, `N/rholang/src/rust/interpreter/rho_runtime.rs:307-321` | [V] One scalar grant. No allocation is installed. |

**What the tests show** [V by reading, not rerun]
- `funding_roster_tests.rs` installs a hand-built costed core with the verifier and the compound host profile.
- `source_grade_binding.rs` has a property test that the grade shares the completed substitution.
- `signature_laws.rs` covers recognition of the signature monoid laws.
- `funding_projection.rs` checks the receipt envelope.
- The tracker reports 17 funding tests passing on 2026-10-10.

| Leaf | Exists [V] | Missing | Size |
|---|---|---|---|
| 10848 | `CheckedFiniteGradeRosterV2::check` (`R/grammar-core/src/finite_grade_projection.rs:388-555`), verifier :243-359, five unit tests :563-700 | Retained Cargo and Rocq runs. No source-authored roster can reach it. | S |
| 10849 | One whole root is projected (`semantic_service.rs:1017-1028`). Only `Checked` is accepted (:956-971). | An iterative fold: unit gives empty demand, a generator gives the template, a product gives one signed term through native `compound_cost_signatures`. Also a fold of `CheckedTraceV2` hops. | M |
| 10850 | Compound lowering already uses the unmetered sorter (`rholang_ast.rs:3988-4012`). | `lower_rholang_host_proc_with_budget` admits one template only. Admit compound trees over that hash leaf and refuse all else. | S-M |
| 10851 | Nothing is wired. | See below. | L plus a ruling |

[V] The roster verifier requires each rule grade to be a nullary unit or generator. A product can therefore occur only in traces. `R/formal/rocq/rho_bridge/theories/FiniteCostGradeFold.v` has 15 theorems, with no section variables and no admits.

**10851 binding without Casper** [P]

1. In `f1r3lang.rs:251`, build the service with `LanguageInstallService::new_with_funding_verifier_v2` (`R/rholang-runtime/src/language_install.rs:383-394`).
2. In `install_candidate_set` (:542-781), install the compound profile (`R/rholang-runtime/src/host_profile.rs:380-536`) and build `FundingProjectedV2`. Today the loop builds only `Projected` (:640) and `Legacy` (:703), with the scalar profile (:553-557).
3. Add a canonical selector spelling. [V] `mettail-elab` has none. The author names the projection. The verifier supplies the ABI strings and the commitment.
4. Use the lookahead provider as the call site. `_host: RuntimeBudget` already arrives there and is unused (`installed_provider.rs:87-97`). Call `prepare_checked_host_demand_v2`, then native `demand_bound` and `is_funded_bound` (`resource_logic.rs:72-107`).
5. Get an owner ruling on the supply mapping.

**Why the ruling is necessary**
- [V] The template demands one unit on the `#Nil` lane (`N/rholang/src/rust/interpreter/accounting/delta_sigma.rs:439-448`).
- [V] The grant is a scalar on the budget lane, so a lane-exact check always refuses.
- [V] Evaluation of the template fires no COMM (`N/rholang/src/rust/interpreter/reduce.rs:3002-3045`).
- [V] Every native consumption path is a COMM reservation (`N/rholang/src/rust/interpreter/accounting/mod.rs:1453-1557`). A charge for a guest step would be a manufactured COMM, which DR-131 forbids.

**Recommended ruling** [P]
- Funding at M1 is an admission check and never a charge.
- Supply is the remaining scalar grant, checked with the native scalar judgment `is_funded(&DemandEntry, i64)` (`resource_logic.rs:109`). The standalone evaluation already runs in scalar mode.
- Isolate the mapping in one function in `f1r3lang.rs`.
- [H] The negative control is weak with this ruling, because each folded demand is one unit.

**Alternative** [P]
- Use an operator lane allocation through `evaluate_prepared_with_native_phlo` (`rho_runtime.rs:357-378`).
- A missing lane then gives a deterministic refusal.
- This turns on `enforce_allocation` for every COMM of the request and needs a new operator setting.

## 3. Costed public fixture (10852)

[P] Add a sibling, `R/rholang-runtime/tests/fixtures/regex_gslt_costed_application.rho`, and keep the uncosted fixture unchanged. Reasons [V]:
- The application uses `observe!` (fixture :517), which a costed theory refuses.
- `noadmit Grade = BigInt;` (fixture :31) fails `OpenGradeSort`.
- At least nine R files and `repl_grpc_service.rs:701`, :750 reference the Regex fixtures.

**Theory content** [P]
- Sorts: `noadmit Sig;` with no carrier, plus opaque `Stack`, `Wrapped`, `Located`, `Chan`, `Datum`, `Kont`.
- Constructors: nullary `SigUnit`, binary `SigProduct`, nullary `SigTick`. No other `Sig` constructor.
- Equations: the monoid equations for `Sig`.
- No rewrite with a `Sig` root.
- One relation: `projection GradeDemand : Sig ~> host::Proc` with one closed rule from `SigTick` to the fixed template.
- Options: the four sections of section 1.
- Actions: named actions with `"grade": "Sig"`.

[H] The DDL rule term can spell a compound host value. Existing fixtures use only `true` and `false` (fixture :471-481).

| Observation | Expected | Status |
|---|---|---|
| Values | Same as uncosted: nullable `true`, derivative `(PStar (PLiteral "a"))`, full match `true`, span `[2,6)`, `xba`, `xbx` (`N/docs/node/f1r3lang-evaluation.md:234-289`) | [V] uncosted, [P] costed |
| Single-step action, field 9 | `[1, "Sig", bytes(SigTick), cost_image_fingerprint]` | [P] |
| Normalize action, field 9 | `[2, "Sig", grade, fingerprint, entry_grade, hops]`, where the grade is the hop-count fold of `SigTick` | [P]. Capture hop counts from one retained run and cross-check against the uncosted step counts. |
| Fingerprint | The test derives it from the install receipt, as the existing test derives the owner fingerprint | [P] |
| Demand | A generator gives the template. Unit gives an empty `Par`. The bound is one unit on one lane (`R/rholang-adapter/tests/finite_host_template.rs`). | [V] native side |
| Refusals | Wrong commitment or missing verifier at install (`installed.rs:2006-2087`). Small `max_grade_bits`. Costed `observe-relation` gives code 4. | [V] in code, [P] at the node |

**Node tests** [P]: a new sub-module `prepared_route_tests/costed.rs` beside `projection.rs`.
- `costed_regex_application_reports_exact_checked_grades`: copy `actual_regex_application_uses_shared_provider_public_route` (`repl_grpc_service.rs:580`).
- `costed_regex_unfunded_step_refuses_and_next_request_is_clean`: copy the exhaustion test (:427-501).
- `costed_regex_wrong_funding_proof_is_refused`.

## 4. The other leaves

Classes: (i) satisfied, needs evidence. (ii) small fix. (iii) substantial. (iv) Casper only, M2.

| Leaf | Class | Anchor | Smallest sound approach |
|---|---|---|---|
| 9956 | (i) | `rholang_ast.rs:2999-3008`. Tests `rholang_cost_lowering.rs:101-108` and `rholang_ast/preparation_tests.rs:10` | Retain both runs. The leaf text is stale: `()` now lowers to `ETupleBody([])`. |
| 11002 | (i) | `R/languages/tests/rholang_cost_syntax.rs:66-81`, :83, :99 | Retain one run. |
| 9973 | (i) | Same file :204, plus the macro and PraTTaIL suites | Run after the tree repair. |
| 12076-12078, 12080 | (i) | `N/docs/work-logs/m1-noadmit-evidence-20261207.json` | Recover the formal receipt. Attach the individual controls, the :204 pass, and a deep-drop result. |
| 12079 | (ii) | Same evidence file | Correct the corpus oracle (obsolete category square). |
| 12081 | (i) | `R/formal/rocq/runtime_grammar/theories/UnorderedPatternAssignment.v`, `_CoqProject:59` | Retain the compile. |
| 12082 | (i) | `R/runtime/src/matchings.rs:43-126` | Reconcile the leaf text. The code is existential with no limit. |
| 10060, 12083 | (ii)-(iii) | `R/macros/src/gen/term_ops/match_pattern.rs:806-871`, residuals :516-520, :543-589, doc :69-90 | See below. |
| 10082 | (ii) | Live site `semantic_service.rs:1852-1869`. Negative control `semantic_service/projection/tests.rs:310-317`. | The static audit is positive. Add the missing Rocq model. |
| 9951-9953 | (i), then (iii) | `R/rholang-runtime/src/speculation/delivery.rs:1861`, tests :263-320, :377 | The refusal is in place and no signature becomes `None`. Defer the positive carry. |
| 10071 | (i), then (iv) | Feature gate `repl_grpc_service.rs:34-79`. Test `rholang_cost_lowering.rs:33`. | The standalone half needs evidence. The offered-funded half is M2. |
| 9926 | (i) | `R/rholang-runtime/tests/rho_net_ambient_float.rs` | Record the claim support only. |
| 11003 | (ii)-(iii) [H] | Tracker text | Triage after the tree repair. |
| 11294 | Conditional [H] | `N/rholang/src/rust/interpreter/deterministic_reduction.rs:921`, :1119 | No confirmed bug record found. Close it under 11033 evidence. |

**10060 and 12081-12083**
- [V] Bag, set and map arms call `mettail_runtime::first_perfect_matching` and then merge the bindings of the one witness. The function uses iterative augmenting paths with at most n³ predicate calls.
- [V] Three paths bypass it:
  - Literal wrappers use whole equality (:516-520).
  - The native PathMap literal sorts and zips (:543-589).
  - Non-Vec binder pre-scope fields use structural equality.
- [H] A variable shared by two unordered elements can make the first witness fail at merge when another assignment succeeds. I did not check how `merge` handles conflicts.
- A complete search must enumerate assignments with an explicit stack (`enumerate_matchings`, `matchings.rs:131-193`), check the merged bindings, and return a typed refusal at a limit.
- [V] The Regex fixture cannot observe the defect. It has no collection field, and installed theories run in the dovetail kernel.
- [H] The Mike fixtures cannot observe it at the node either.

## 5. Order

| Batch | Leaves | Files | Mike-syntax overlap | Gate | Size |
|---|---|---|---|---|---|
| A0 | Evidence rows of section 4, 10848 | None | None | Named tests and both Rocq projects | M |
| A1 | 12057, 12058 (data half) | `schema.rs`, `theory_compile.rs` | `theory_compile.rs` | New test: source core equals the hand-built roster core. The grade property test stays green. | M |
| A2 | 10849, 10850 | `semantic_service.rs`, `funding_projection.rs`, `rholang_ast.rs`, `funding_roster_tests.rs` | None | Unit, product, trace and deep-chain roster tests. Differential against the adapter test. | M-L |
| A3 | 12079, 12083, 10082 | `match_pattern.rs`, corpus test, new Rocq file | None. Inside the tree under repair. | Matching property tests. | M-L |
| B1 | 12054-12056, 12058 (DDL half) | The seven DDL files of section 1 | `rholang.rs`, `ddl_ast.rs`, `wire.rs` | DDL and `Data` spellings give one fingerprint. Refusal tests. | L |
| B2 | 10851 install | `schema.rs`, `language_install.rs`, `host_profile.rs` | None | Source install accepted. Refused with no verifier or a wrong commitment. | L |
| C1 | 10851 binding | `installed_provider.rs`, `f1r3lang.rs` | None | Node route tests | M |
| C2 | 10852 | New fixture, `costed.rs`, node doc | None | `prepared_route_tests` | M-L |

- A1, A2 and A3 run in parallel.
- B1 and B2 follow A1 and run in parallel.
- C1 follows A2, B2 and the supply ruling. C2 is last.
- The critical path is A1, B2, C1, C2. The fixture can use `Data` first, so B1 stays off that path.
- Do B1 in series with the Mike-syntax work.

## 6. Risks and ill-posed items

**Three highest risks**

1. **Supply for 10851.** No standalone supply lane matches the demand, and DR-131 forbids a charge for a guest step. Without a ruling, C1 and the "insufficient supply" control cannot close.
2. **Authoring approval.** The approved documents reject new mandatory blocks and hold the funding spelling for review. `cost-g-funding-projection-v2.md:248-250` says receipts stay "semantic evidence only" until the spelling and the host-carrier ABI are accepted. The same document (:116-118) says the restricted template subset must not be reported as activated V2 support.
3. **Unresolved witnesses and the relation route.** `ContinuedDeclV1` strings are unchecked labels, so M1 can claim a checked cost image and checked grades. It cannot claim a checked continued presentation. Costed relation observation needs kernel work (XL), so the costed fixture must use actions and steps.

**Ill-posed or not observable**
- 10851 acceptance names replay parity, depends on 11380, and maps to 11362-11378. These parts are Casper scope and belong in M2.
- 10852 "revocation": I found `revoke` functions (`language_install.rs:814`, :2459) but no public URN. [H] Test it at the composition level.
- 12082 text and code disagree, as section 4 states.
- `R/formal/rocq/rho_bridge/theories/AuthoredCostInterpretation.v:20` and :133 use `Hypothesis` in sections. The owner must decide whether this breaks the no-assumptions rule.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/theory_compile.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/mettail-elab/src/schema.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/semantic_service.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/runtime/f1r3lang.rs
