> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only design agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of gate G3. The owner decisions Q1 to Q9 of section 6 are open.

# M1 plan part: lookahead, host profiles, registry, observation calls, unknown-state leaves

The brief says 33 leaves but names 32 ids. This plan covers those 32. "Verified" means verified by reading: I ran no build and no test. For 9866 I hashed four source sections with read-only commands.

Path prefixes:
- `R` = `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust`
- `N` = `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang`
- `RR` = `R/rholang-runtime/src`
- `T` = `R/formal/rocq/runtime_grammar/theories`

"Public" tests are in `mod prepared_route_tests` in `N/node/src/rust/api/repl_grpc_service.rs`.

## 1. Leaves

| Leaf | Requirement | Class | Smallest sound implementation | Gate test | Rocq first |
|---|---|---|---|---|---|
| 8998 | Derive the owner handle from the FLT selector and support native roots. | E, plus W-S | `direct_flt_lookahead_binding` (`RR/rholang_ast.rs:3565`) and `admit_binding` (`RR/speculation/server.rs:570`) cover Text, Int and Bool. Add one surface-syntax native root. Keep the typed refusal for BigInt, BigRat and Fixed (`server.rs:591`). | Existing: `direct_lexical_flt_lookahead_carries_its_original_selector`, public `public_native_lookahead_refuses_forged_owner_without_reply`. New: surface native root in the public Regex test. | No |
| 12025 | Process holes keep telescope, occurrence and active-child handle. | W-S slice, Q3 | The provider admits one closed root (`RR/speculation/installed_provider.rs:99`). It refuses mixed state (`:176`) and nonzero context (`server.rs:579`). Add a repeated-hole positive and typed refusals. | New public `public_lookahead_refuses_open_and_effectful_holes`. | No. The multi-slot model exists. |
| 12026 | Cross-owner fill needs exact admitted morphism evidence. | W-S refusal, Q3 | `TheoryMorphismV1` (`R/grammar-core/src/language_core.rs:748`) has no runtime consumer. Keep the refusal in `admit_top_level_subject` (`server.rs:524`). | New public `public_lookahead_refuses_cross_owner_subject`. | Only for a positive case |
| 12028 | Typed edge firing keeps conflicts, three outcomes and resumption. | W-S, Q2 | Host resume refuses a retained guest (`RR/speculation/service.rs:526`). Add stale-locator and conflict properties. Add a test cancel predicate, because production passes `never_cancelled` (`installed_provider.rs:47`). | Existing: `checked_guest_cut_retains_slots_and_resume_revalidates_before_firing`, `host_only_resume_refuses_a_retained_installed_guest`. | No |
| 9001 | One host COMM or one guest rewrite is one `[n]` step. | E for the count, W-S for names. Block replay is M2. | `RR/speculation.rs:113-124` states that `ReplayRSpace` refuses RestingCOMM. Add a repeat-request name comparison. | Existing: public `[0]`, `[1]` and mixed assertions. New public `public_lookahead_names_are_stable`. | No |
| 12030 | A versioned extension carries truncation and continuation. | E for the report, W-S tests, Q2 | The datum `[2, truncatedPathMap]` exists (`RR/lookahead.rs:120`, `server.rs:1269`). `publish_response` drops the handles (`server.rs:1233`). | Existing: `versioned_bound_keeps_truncation_off_the_public_reply`, public nine-report assertion. New: wrong-version and v1 compatibility cases. | No |
| 12031 | The FIPS route keeps equal-target different-proof traces. | W-S | Section 4. | Section 4. | Regression only |
| 12032 | Every name in P belongs to the authorized RSpace. | ILL-POSED, Q6 | The node has one RSpace. A name has no space identity. `N` has no `rho:space` code. | None is possible. | No |
| 12033 to 12035 | Path-aware traversal of PathMap keys and zipper segments. | W-M, Q4 | Replace the refusal at `RR/speculation/occurrences.rs:531`. Reuse `visit_canonical_par_tree` (`N/models/src/rust/rholang/par_children.rs:859`) and `decode_trie_path` (`N/models/src/rust/canonical_path.rs:1595`). | Existing: `nonempty_pathmap_refuses_instead_of_hiding_an_occurrence`. New: the five categories of item 9364. | Yes, path injectivity in `T/InstalledLookaheadEveryTrace.v` |
| 9007 | Refine the FIPS and the Regex contract after acceptance. | W-M, last, Q9 | Document the differences in section 4. | The runnable example equals the public test output. | No |
| 12023 | Authorized Reduce selects the authored relation without Data actions. | W-S, Q7 | `select_semantic_operation` needs a named action (`RR/semantic_service.rs:1696`). The `[1]` lookahead already runs the authored relation (`installed_provider.rs:444`). Compare six entry rosters with `regex_gslt_with_actions.rho`. | New R property. New public six-entry `[1]` case. | No. Depends on 9059. |
| 12064 | Constructors and field carriers share `SemanticAdapterLayout`. | W-L, Q5 | `R/macros/src/gen/runtime/metadata.rs`. Scalar and selected-route fragments exist. | Extend `R/languages/tests/rholang_host_profile.rs`. | No |
| 12066, 12067 | An inert withheld leaf. Receiver and ordered arguments round-trip. | W-L, Q5 | The refusal is at `R/macros/src/gen/runtime/dovetail_report/semantic_adapter.rs:1843`. | New round-trip and no-nested-rewrite properties. | Yes |
| 8714 | Pin the Rholang grammar version and register the built-in profile. | W-S, blocked, Q5 | `R/languages/src/rholang.rs:52` holds `1.4-preview.1`. `from_generated` (`RR/host_profile.rs:97`) refuses a version or fingerprint mismatch. The V1 fragment has no `host::Proc`. | Existing: `generated_rholang_host_profile_is_a_checked_exact_fragment`. | No |
| 12072, 12073 | Trust covers the profile payload. A profile needs an installed codec. | Follows Q1 | Reuse `verify_module_trust` and `signed_payload` (`R/mettail-elab/src/registry.rs:218`). | R tests with the `MemoryRegistry` pattern (`RR/language_install.rs:4129`). | Yes, 8717 |
| 8717 | Prove profile identity, selection, revocation and codec laws. | W-S | Section 5. | `rocqchk` | It is the Rocq work |
| 8719 | Map each formal premise to a Rust check and a test. | W-M | One table after 8717. | Tests at `RR/host_profile.rs:592-969`. | No |
| 9301 | Route Regex output through explicit projected strings. | E, plus W-S | The fixture uses `display!` (lines 516-521, 602-656). Add one refusal case. | Existing: public `regex.derivative`, `regex.search` and `regex.replace-first` assertions. | No |
| 12007 | A decision table for structural membership and nominal identity. | W-S | One small theory beside `T/CarrierProjectionBinding.v`. | Rocq counterexamples. Public two-category case in `prepared_route_tests/projection.rs`. | It is the Rocq work |
| 12010 to 12012 | Admitted record, exact URI lookup, injected pinned snapshot. | W-M, Q1 | Section 3. | Section 3. | Section 3 |
| 9092 | Retrieve Regex by versioned URI, install it and select the export by name. | E for one evaluation, W-S | Fixture lines 13 and 497-512. Add a second version, a wrong version, a wrong export and a two-request case. | Existing: `actual_regex_application_uses_shared_provider_public_route`. New: `public_registry_install_in_later_evaluation`, `public_inline_regex_installs_without_registry`. | No |
| 9089 | Remove limits equal to defaults and table the effective limits. | W-S, documentation | No fixture has `max_steps` now. Defaults are at `language_core.rs:856`. The meet is at `RR/semantic_service.rs:88`. | Existing Regex tests. | No |
| 9090 | Readable observation calls with safe defaults. | W-S | The wrappers exist (fixture 516-521). Add one inherited and one attenuated case. | New case in `RR/semantic_service/wire/tests.rs`. | No |
| 9096 | Find the cause of the S-expression arity mismatch and add regressions. | E | The shadow witness is at `R/prattail/src/automata/codegen.rs:1307`. Fixture line 363 runs on the public route. | `reserved_identifier_shadow_only_removes_shorter_identifiers`, `T/ReservedIdentifierShadow.v`, the public Regex test. | Done |
| 9866 | Explain the stale PNew digest. | W-S, Q8 | All four pins match commit `af981221`. Commit `19983e68` changed the PNew and `Kont::New` sections. Commit `b2d445ae` changed `construction.rs`. | `R/scripts/verify-fresh-descriptor-boundary.mjs` passes with unchanged pins. | No |
| 12019 | Resolve two oracle tests. | Unknown | The tests are at `R/rholang-runtime/tests/support/rholang_ast_recursive_oracle.rs:2138` and `:2331`. No log or progress note exists. Run them first. | The two tests. | Unknown |

## 2. Batches

| Batch | Leaves | Crates | Upstream of `languages` | Gate |
|---|---|---|---|---|
| A | 8717, 12007, 9866, 9089 | `R/formal`, `R/scripts`, documents | No | `make -C formal check-capped FORMAL_CAPPED_TARGET=rocq-runtime-grammar` and the zero-admission script |
| B | 8998, 12025, 12026, 12028, 9001, 12030, 12023, 9090, 12019 | `R/rholang-runtime` only | No | Focused tests for `speculation::`, `semantic_service::`, `recursive_oracle::` |
| C | 12031, 9092, 9301, the new public tests | `N/node` only | No | `prepared_route_tests` |
| D | 12064, 12066, 12067, 8714 | `R/macros`, `R/grammar-core`, `R/runtime`, `R/languages` | Yes, one rebuild | Host-profile tests, then the public suite |
| E | 8719, 9007 | Documents | No | Runnable example |

- A, B and C use disjoint crates and can run at the same time. One integration gate follows B and C.
- D runs alone, after A, and only if Q5 selects it.
- E is last.
- The leaves that wait on Q1 (12010 to 12012, 12072, 12073) and Q4 (12033 to 12035) are in no batch.

## 3. Registry design

**The REPL runtime has the registry contract.** `N/node/src/rust/runtime/setup.rs:293` calls `ensure_eval_registry`, which installs the embedded `VERSIONED_REGISTRY` (`N/node/src/rust/runtime/f1r3lang.rs:91-154`). The public Regex test already publishes with `insertVersion` and reads with `lookupVersion` in one evaluation.

**A later evaluation needs no new host code.** Request 1 publishes. Request 2 calls `lookupVersion` and then `install!(value)`. The only work is the two-request public test under 9092.

**The host snapshot (12010 to 12012) needs four things, all in `N/node`:**
1. A type `PinnedVersionedRegistry` that implements `RegistrySnapshot` (`RR/language_install.rs:99`). Inject it at `f1r3lang.rs:220` through the existing `new(snapshot, ...)` parameter.
2. A fill step after `ensure_eval_registry` for a configured list of exact URIs. It runs the registry's own `lookupVersion` in one trusted evaluation under a soft checkpoint, the same method that `ensure_eval_registry` uses. Prefix policy reuses `versioned_urn::parse_urn` and `select_best_version` (`N/rholang/src/rust/interpreter/system_processes.rs:1663-1670`).
3. A `verify_module_trust` that compares the payload with the pinned `signed_payload()` and checks the URI publisher against a node trust list. The installer already calls it (`language_install.rs:880`), and `PinnedRegistryReader` detects equivocation.
4. An application that installs by `{"mettail": "mettail-registry-module-ref/1", "uri": ...}` (`language_install.rs:3756`).

**Rocq:** a startup pin keeps the snapshot constant and needs only a regression property. A per-request pin changes `owner_snapshot` in `N/formal/rocq/cost_accounted_rho/theories/LanguageProviderLifecycle.v`, so that model must change first.

**Signer limit:** the REPL uses `DeployData::empty()` (`N/rholang/src/rust/interpreter/rho_runtime.rs:1655`), so the publisher is a fixed placeholder key. A wrong-signer case needs a signed deploy, which is M2 by ruling 1.

**Do not build for M1:**
- a read of the private store channel
- a change to `VersionedRegistry.rho`
- a new signature scheme or record wire
- a filesystem loader
- a nested evaluation inside `install!`
- rights that come from a record
- a list operation

## 4. Lookahead

Differences from `[WORKSPACE_ROOT]/FIPS/approved/2026-01-08-Lookahead/2026-01-08-Lookahead.md` that 9007 must document:

| FIPS text | Implemented behavior | Source |
|---|---|---|
| Each trace of length `n` goes to `success`. `[0]` equals a plain send (lines 7, 41). | `success` holds only quiescent leaves. A branch cut at the bound goes to a third collection. `[0]` on a reducible subject gives an empty `success`. | `R/docs/design/exploring/lookahead-traces-as-a-pathmap.md:57-60,279`, public test lines 1001-1044 |
| "The names of `success` and `failure`" go on `x`. | One datum holds two PathMap values. Truncation is `[2, pathmap]` on `^spec-truncated-v2`. | `server.rs:1243`, `RR/lookahead.rs:120-124` |
| Failure appends `[code, message]`. | The same for aborts. An admission refusal gives no reply and one report on `^spec-err`. | `public_native_lookahead_refuses_forged_owner_without_reply` |
| The step unit is open for guests. | One host COMM or one guest transition. | `R/docs/design/plans/installed-gslt-lookahead-integration.md:45` |
| Names belong to one RSpace. A fresh RSpace comes from the space agent. | One RSpace, one sandbox, no check. | Leaf 12032 |
| No guest limits. | One closed root or one top-level expression. Nested, transported and multiple guests refuse. A nonempty PathMap subject refuses. | Plan line 23, `installed_provider.rs:99`, `occurrences.rs:531` |
| Out of gas is a failure. | Each committed sandbox COMM charges host phlogiston. Host work is not metered. Casper and `ReplayRSpace` refuse RestingCOMM. | Item 9001 body, `RR/speculation.rs:111-124` |
| A trace is a state sequence. | `[input, saturated-initial, ..., terminal]` with proof markers and the terminal state last. | `T/InstalledLookaheadEveryTrace.v:1368` |

Host-only surface syntax still lowers to the v1 bare reply (`RR/rholang_ast.rs:4321`). That is leaf 12029, which is not in my list.

**Decision for 12031: the public route uses `EveryTrace` with no switch.** Evidence:
- The FIPS says "all possible rewrite paths".
- Plan line 47 says "The public FIPS route uses the every-trace mode".
- Item 9003 says the same.
- The model header (`T/InstalledLookaheadEveryTrace.v:10-19`) limits the host refinement to `EveryTrace`. `equal_target_distinct_proofs_collide_in_process_path` (line 1359) shows what a merge loses.

Guest requests already force `EveryTrace` (`RR/speculation/search.rs:936-946`), and the public twins assertion shows the stated acceptance case. The defect is in host-only requests: the engine default is `IndependenceReduced` (`search.rs:223-240`, `server.rs:401`, `server.rs:1169`) and the node does not select a mode.

**Fix:**
- Write `LookaheadEngine::new().with_trace_mode(TraceMode::EveryTrace).with_language_runtime(runtime.clone())` at `N/node/src/rust/runtime/f1r3lang.rs:254`.
- Correct the stale comment at `search.rs:912`.
- Add public test `public_host_only_lookahead_keeps_both_interleavings`. It sends a raw `^spec-all-v2` envelope with empty bindings and two independent COMMs, and expects two success traces.

## 5. Leaf 8717

The premises are `generated_check_sound` (line 118), `authenticate_sound` (123) and `codec_check_sound` (132) in `T/HostProfileLifecycle.v`. The zero-admission script does not flag `Hypothesis` (`R/formal/scripts/check_rocq_zero_admission.py:24-28`). The module is also absent from `RUNTIME_GRAMMAR_SECURITY_MODULES` in `R/formal/rocq/runtime_grammar/Makefile`, so `rocqchk` does not check it.

1. **`generated_check_sound`.** Define `generated_provenance d l := l = generate d` and `generated_check d l := equalb layout_eq_dec l (generate d)`. `generate` is a function variable with no premise. The lemma follows from `equalb_true_iff` (line 91).
2. **`authenticate_sound`.** Add a `TrustStore` record with a compiled manifest, trusted publishers, attestations and revoked publishers. Define `authenticated_origin` as an inductive relation on the store, and `authenticate` as its Boolean decision. Prove soundness with `existsb_exists`. Add unsigned, wrong-signer and revoked-signer counterexamples. Signature verification and BLAKE3 collision resistance stay explicit antecedents, in the style of `collision_free_on` (line 236).
3. **`codec_check_sound`.** Give the section a concrete length-prefixed codec for `HostValue` and prove the round trip, as `GroundBooleanCodec` does (lines 811-841). State the general law with `codec_correct p` as an explicit antecedent. Leaf 8719 then owns the obligation that the compiled codec refines the model codec.
4. **Makefile.** Add `RuntimeGrammar.HostProfileLifecycle` to the list. The duplicate, stale and revocation counterexamples already exist (lines 328, 546, 615, 620, 634).

## 6. Owner decisions

- **Q1. Registry scope (12010 to 12012, 12072, 12073).**
  - (a) The in-Rholang path is the M1 registry demo, and the host snapshot moves to M2.
  - (b) Build the snapshot with a startup pin.
  - (c) Build it with a per-request pin.
  - I recommend (a). `N/docs/node/f1r3lang-evaluation.md:161-167` already states this split, and the REPL has no signer.
- **Q2. Public resume (12030, 12028).**
  - (a) No wire resume in M1. Document the handle as a name only.
  - (b) Add a versioned resume request.
  - I recommend (a), because (b) is a new protocol.
- **Q3. Hole and cross-owner scope (12025, 12026).**
  - (a) M1 covers the one-root slice and typed refusals, as item 8993 states.
  - (b) Build multi-slot state and morphism dispatch now.
  - I recommend (a).
- **Q4. PathMap key traversal (12033 to 12035).**
  - (a) Defer, as the parent title says "Post-demo", and keep the typed refusal.
  - (b) Build it in Batch B.
  - I recommend (a).
- **Q5. Complete descriptor, withheld leaf and version pin (12064, 12066, 12067, 8714).**
  - (a) M1 keeps the `ExactFragment` profile and `1.4-preview.1`.
  - (b) Run Batch D after the syntax design settles, with a version string from you.
  - I recommend (a).
- **Q6. Leaf 12032.**
  - (a) Record it as not expressible until reified RSpaces exist.
  - (b) Add a check that cannot fail.
  - I recommend (a).
- **Q7. Leaf 12023.**
  - (a) The `[1]` lookahead is the public Reduce.
  - (b) Add a version 2 tuple on `rho:mettail:flt:reduce`.
  - I recommend (a).
- **Q8. Leaf 9866.**
  - (a) Anchor each boundary script at its reviewed commit.
  - (b) Write new reviewed pins for all later commits.
  - I recommend (a).
- **Q9. Leaf 9007.**
  - (a) Add an implementation-status section and leave the approved FIPS text unchanged.
  - (b) Amend the approved text.
  - I recommend (a).

## 7. Risks and unverified hypotheses

**Risks**
- Leaves outside my list block mine: 12029, 12027, 9059, 9299, 9300 and 12062 to 12075.
- Another session has uncommitted edits in `ast`, `grammar-core`, `macros` and `prattail`. Batch D must wait for them.
- Seven other theories under `T` have 14 lines that match `Hypothesis`, `Axiom`, `Parameter` or `Conjecture`. Ruling 3 applies to them too.
- The FIPS statement for `[0]` conflicts with the implemented truncation rule.

**Not verified by reading**
- I saw no pass of any named existing test.
- The count of two in the new host-only test is a prediction from `server.rs:498`, `server.rs:1169` and `service.rs:444`.
- I infer from `execute_code` that a registry insert in one REPL request is visible to the next.
- Options (b) and (c) of Q1 need a public function that turns a stored DDL module value into `CanonicalModuleValue`. I did not find one.
- The cause of 12019 is unknown.
- `finite_public_funding_exhaustion_rolls_back_and_next_request_is_clean` may not cover lookahead COMM charges.

### Critical Files for Implementation
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/runtime/f1r3lang.rs
- [WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/node/src/rust/api/repl_grpc_service.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/speculation/server.rs
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/formal/rocq/runtime_grammar/theories/HostProfileLifecycle.v
- [WORKSPACE_ROOT]/mettail-module-dev/mettail-rust/rholang-runtime/src/language_install.rs
