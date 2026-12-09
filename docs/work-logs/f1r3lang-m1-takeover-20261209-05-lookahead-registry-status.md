> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only design agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of gate G3.

# Leaf status report: lookahead, where-guards, host profiles, registry, node frontend, Regex

All 70 leaf ids have a row below. I ran no build, test or proof, so every status is a judgement from source, tests-as-written and retained evidence files. Whether the public-route tests pass in the current checkout is unknown.

Time of this read: 2026-12-09T04:13:40Z (`date -u`).

## Path prefixes

Every path below is one of these absolute prefixes plus the remainder.

- `M` = `[WORKSPACE_ROOT]/mettail-module-dev/mettail-rust`
- `N` = `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang`
- `RR` = `M/rholang-runtime/src`
- `SP` = `RR/speculation`
- `SS` = `RR/semantic_service`
- `LT` = `RR/language_install/tests`
- `GC` = `M/grammar-core/src`
- `FIX` = `M/rholang-runtime/tests/fixtures/regex_gslt_application.rho`
- `NRT` = `N/node/src/rust/api/repl_grpc_service.rs` (module `prepared_route_tests`)
- `NPJ` = `N/node/src/rust/api/repl_grpc_service/prepared_route_tests/projection.rs`
- `NF` = `N/node/src/rust/runtime/f1r3lang.rs`
- REGEX-PUB = `actual_regex_application_uses_shared_provider_public_route` (NRT:580)
- PROJ-PUB = `actual_named_projections_and_reverse_typed_holes_use_public_route` (NPJ:110)
- "Pub:" marks a test in the NODE public-route module.

## Cross-cutting facts

- **Tracker:** all 70 ids are in `N/docs/work-logs/m1-status-20261208-current.json`. 8997 and 9090 are `in_progress`, 9096 and 9866 are `triage`, the rest are `pending`. `reconciliation_ready` is `[8353, 8354]`.
- **Dirty trees:** NODE builds METTAIL by path (`N/node/Cargo.toml:20`). METTAIL head `d233f818` has 183 `git status --short` entries. NODE head `4f90bdc38` has 118.
- **Recorded pass:** `M/docs/design/audits/flt-boolean-e2e-proof-property-map.json` records REGEX-PUB as passed in run `m1-projection-node-runtime-r1`. The recorded hashes of `repl_grpc_service.rs` (`9db51703…`) and `f1r3lang.rs` (`307f6607…`) equal the current files. The three Regex fixture hashes also equal the hashes recorded in `installed-projection-adapter-proof-property-map.json`.
- **Evidence against a current pass:** `M/docs/design/audits/task-8997-lookahead-request-abi-evidence.json` reports 10 passed and 2 failed with `Reflection(SourceValuePublication)`. `N/docs/work-logs/m1-systemic-retrospective-20261208-findings.json` says "The current checkout cannot serve as a stable application-development handoff."

## Table

| id | status | key code | tests | what appears missing | conf. |
|---|---|---|---|---|---|
| 8997 | IMPLEMENTED+TESTED | `RR/lookahead.rs:92-129` channels, `:212-303` `LookaheadOwnerBinding`, `spec_envelope_v2`, `spec_envelope_v3`. `SP/server.rs:464-692` `admit_subject`, `admit_top_level_subject`, `admit_binding`. `:938-947` six definitions | `SP/server.rs:2861`, `:3155`, `:3067`, `:2494`, `:2587`. Pub: NRT:552 `public_native_lookahead_refuses_forged_owner_without_reply`. NF:524 | Evidence JSON status `incomplete_source_publication_dependency`. Two mapped tests fail in fixture construction (`SP/server.rs:2310`, `:2123`). Owner task 14785 | high |
| 8998 | PARTIAL | `RR/rholang_ast.rs:3565-3641` `direct_flt_lookahead_binding`, `lookahead_payload_binding`. `:4299-4361` `Kont::SpecAll`, `Kont::SpecN`. Native roots `SP/server.rs:591-646` | `M/rholang-runtime/tests/x5_lookahead_lowering.rs:136`, `:160`, `:176`. `SP/server.rs:1967`. Pub: REGEX-PUB native and received (NRT:917-1000) | Selector kept only for a directly staged FLT. Received and native roots need the raw `@"^spec-all-v2"!([2, v, [[[], *regex, "Scalar", 0]]], r)` (FIX:529, :533). `SP/server.rs:591-593`: BigInt, BigRat, Fixed roots not admitted | high |
| 12025 | PARTIAL | Typed hole in a root FLT (FIX:532). Provider `SP/installed_provider.rs:99-101` | `x5_lookahead_lowering.rs:190`. Pub: REGEX-PUB `hole.success` (NRT:902-916) | Refusals: "installed lookahead currently requires one closed root binding" (`installed_provider.rs:100`), "v2 nonzero guest context is not supported by closed-term admission" (`SP/server.rs:580`) | high |
| 12026 | ABSENT | Data record only: `TheoryMorphismV1` (`GC/language_core.rs:748-756`). "morphism" has 0 hits in `RR` and `M/dovetail-runtime/src` | Refusal only: `RR/language_install.rs:4910`. None in NODE | No checked-morphism path for cross-owner fills. Plan doc line 23 lists "cross-owner morphisms" as remaining | high |
| 12027 | IMPLEMENTED+TESTED | `SP/installed_provider.rs:394-588` `complete_roster` (`prepare_rewrite_roster`, `execute_step_roster_accounted`, `CheckedGuestEdge`). `SP/search.rs:936-946` `with_checked_guest_provider` | `installed_provider.rs:810`, `:879`, `:1067`. `SP/search.rs:2189`. Pub: REGEX-PUB choices and twins (NRT:812-875) | Scope is one closed root or one top-level expression | high |
| 12028 | PARTIAL | `SP/installed_provider.rs:248-341` `composite_public`, `prepare_host_program`. `:590-630` `after_host_comm` | `installed_provider.rs:1139`, `:1324`, `:1189`, `:1235`. Pub: REGEX-PUB mixed (NRT:876-901) | Root path refuses "installed lookahead mixed host/guest state is not yet supported" (`installed_provider.rs:197`). Host-only resume refuses a retained guest (`SP/service.rs:526-530`) | high |
| 9001 | PARTIAL | Count: `SP/delivery.rs:2076` `deliver` | `RR/speculation.rs:2550` `generated_mixed_trace_preserves_every_edge_and_terminal_state`. Pub: REGEX-PUB mixed count | Replay absent. `RR/speculation.rs:113-122`: "standalone local only … `ReplayRSpace` currently refuses RestingCOMM" | high |
| 12029 | IMPLEMENTED+TESTED | `SP/server.rs:1256-1258` `delivery.fips_reply()` as one datum. `SP/delivery.rs:1965` | `SP/server.rs:1898` `versioned_reply_is_one_two_pathmap_datum`. `SP/delivery.rs:1442`. Pub: REGEX-PUB (NRT:786-811) | None found | high |
| 12030 | PARTIAL | Truncation report `[2, truncatedPathMap]` on `^spec-truncated-v2` (`SP/server.rs:1269-1279`). Rust resume API `SP/service.rs:469-554` | `SP/server.rs:1941`. `M/rholang-runtime/tests/s2_lookahead_service.rs:239`. Pub: nine reports (NRT:1023-1044) | No wire-level resume request. Installed guests refuse resume. No specification of the versioned format found | high |
| 12031 | PARTIAL | Forced for installed bindings: `SP/search.rs:936-946`, `SP/service.rs:444-455` | `SP/search.rs:2189` (mode asserted at `:2195`). `installed_provider.rs:1139`. Pub: twins "must not coalesce" | Host-only requests use the default `IndependenceReduced` (`SP/search.rs:229-230`, `SP/server.rs:401`, `:1169`). NF:254 does not call `with_trace_mode` | high |
| 12032 | ABSENT | No name-versus-RSpace check found. `validate_reifiable_host_par` (`SP/occurrences.rs:193-215`) checks depth and nested guests only | None | The approved Lookahead FIPS (line 41) requires a runtime error. Plan gate 5 still lists the check | medium |
| 9006 | IMPLEMENTED+TESTED | FIX:523-534. NF:229-273 | Pub: REGEX-PUB covers `[*]`, `[0]`, `[1]`, choices, twins, mixed, hole, received, native | Current pass state not verified | high (code) |
| 9007 | PARTIAL | `M/docs/design/plans/installed-gslt-lookahead-integration.md` (status "partial implementation"). `M/docs/design/audits/installed-lookahead-demo-proof-property-map.md` | Not applicable (documentation) | No `.md` under `M/docs` or `N/docs` names `^spec-all-v2` or `^spec-truncated-v2`. No usage contract records the differences from the FIPS | medium |
| 9059 | IMPLEMENTED-NO-TEST (specification) | `M/docs/design/plans/data-free-oslf-observation-contract.md` ("Status: implementation contract") | Not applicable | Doc: "Node application acceptance and registry-backed retrieval remain separate verification obligations" | high |
| 12023 | PARTIAL | `SS.rs:1790` `prepare_rewrite_roster`, `:1925` `execute_relation_accounted`. `SS/relation_observation.rs:295` `normalize_relation` | `LT/regex_gslt.rs:667`. `LT/source_derivation.rs:576` | `rho:mettail:flt:reduce` still selects a named action. `select_semantic_operation` returns `UnknownAction` without `theory.actions` (`SS.rs:1686-1712`). No data-free reduce endpoint | medium |
| 12024 | IMPLEMENTED+TESTED | `SS/relation_observation.rs:13` `RelationObservationRequest`, `:77` `select_relation_query`, `:473`, `:569`. Wire `SS/wire.rs:24`, `:608` | `LT/regex_gslt.rs:667`. `SS/relation_observation/carrier_tests.rs:48`, `:88`. Pub: REGEX-PUB observations (NRT:781-785, :1045-1061) | None found | high |
| 9061 | IMPLEMENTED+TESTED | `regex_gslt.rho` and FIX contain no `Data` token | `M/rholang-runtime/tests/inline_ddl_demo.rs:66` | `regex_gslt_with_actions.rho:464` keeps `Data({"oslf": …})` by design. `regex_extension.rho:3`, `:34`, `:95` also have `Data({`. The test string `"Data {"` would not match that spelling | high |
| 9062 | IMPLEMENTED+TESTED | NRT:699-701 and :749-750 include both data-free fixtures | Pub: REGEX-PUB | Current pass state not verified | high (code) |
| 12033 | ABSENT | Refusal only: `ScanError::OpaquePathMap` (`SP/occurrences.rs:30-33`) | `SP/occurrences.rs:668`, `:679` | "their iterative decoder has no budgeted materialization bound" | high |
| 12034 | ABSENT | Same refusal | Same | Encoded-key FLTs are refused, not rostered | high |
| 12035 | ABSENT | Same refusal | Same | "Zipper cursors likewise contain encoded segments. Refuse rather than miss one." | high |
| 8408 | IMPLEMENTED+TESTED | `RR/guard_predicate.rs:15-28` `encode_flt_predicate_descriptor`, `:39-53` `capture`. Emitted at `RR/rholang_ast.rs:3851` | `RR/guard_predicate.rs:122`. `RR/rholang_ast/preparation_capture_tests.rs:224`. Pub: REGEX-PUB guards (NRT:1062-1081) | None found | high |
| 8409 | IMPLEMENTED+TESTED | `SS/predicate.rs:506-530` `prepare_where_predicate`. `RR/guard_par_substrate.rs:1254-1363` `prepare_installed_guard` | `LT/predicate_where.rs:729`. `SS/predicate.rs:538`. `LT/regex_gslt.rs:32` | None found | high |
| 12040 | IMPLEMENTED+TESTED | Evidence held in `PreparedCommit::guarded` (`RR/guard_par_substrate.rs:1349-1352`). `PredicateCommit::new` (`SS/predicate.rs:436-453`) | `LT/predicate_where.rs:911`, `:48` | HYP: "matcher checkpoint" means `PreparedCommit`. No symbol named checkpoint exists in this path | low |
| 12041 | IMPLEMENTED+TESTED | `SS/predicate.rs:456-482` `ProduceCommitGuard for PredicateCommit` | `LT/predicate_where.rs:342`, `:376`, `:418`, `:779`, `:849`. `SS/predicate/carrier_tests.rs:424`, `:485` | None found | high |
| 12043 | IMPLEMENTED+TESTED | `RR/host_profile.rs:223-239` `bool_to_host`, `bool_from_host`. `SS/projection.rs:98`, `:305`, `:372` | `LT/predicate_where.rs:303`, `:327`. `SS/projection/tests.rs:124` | `via carrier` has 0 occurrences in `N/node/src` and in the `.rho` fixtures. No public-route test | medium |
| 9096 | CANNOT-TELL | No reproduction or fix marker found. Elaborator enforces exact arity (`M/mettail-elab/src/theory_compile.rs:2939-2940`) | `LT/regex_gslt.rs:739` installs the theory | Needs a run of `language_install::tests::regex_gslt` | low |
| 9299 | IMPLEMENTED+TESTED (model) | `M/formal/rocq/runtime_grammar/theories/ExactStringCarrierProjection.v:70`, `:99`, `:138`. `DerivedSExprProjection.v:126` | `SS/wire/tests.rs:105` (assert at `:170`: "a private capability is never rendered") | `.vo` files exist, proof not rerun. No property map for these two models found | medium |
| 9300 | IMPLEMENTED+TESTED | `RR/host_profile.rs:243-258` `string_to_host`, `string_from_host`. Generator `M/macros/src/gen/runtime/dovetail_report/semantic_adapter.rs:959` | `RR/host_profile.rs:742`. `M/languages/tests/rholang_host_profile.rs:10` | Ground literals only | high |
| 9301 | PARTIAL | App uses `rho:mettail:flt:display` (FIX:2, :519-521). `SS/display.rs:1-16`, `:192` | `SS/wire/tests.rs:105`. NODE does not assert the `stdout!` strings | FIX declares only `host::Bool` projections (FIX:471-481) | medium |
| 12062 | IMPLEMENTED+TESTED | `GC/projection_core.rs:95-110` `ProjectionHostProfilePayloadV1`. `:273-287` `canonical_bytes`, `decode_canonical` | `GC/projection_core.rs:749`, `:837` | None found | high |
| 12063 | IMPLEMENTED+TESTED | `GC/projection_core.rs:21-23` domains, `:292-314` `digests`, `:340-345` `ClaimedDigestMismatch` | `GC/projection_core.rs:773`, `:798` | Digests are content commitments, not signatures (`:91-93`) | high |
| 12064 | PARTIAL | `M/macros/src/gen/runtime/dovetail_report/semantic_adapter.rs:959` `derive_scalar_host_profile_record`, `:1126` `derive_compound_host_profile_record_v2` | `M/languages/tests/rholang_host_profile.rs:10`. `rholang_host_inverse.rs:56` | Not complete. Rholang coverage is `ExactFragment`. Compound is always `ExactFragment` (`:1415`) | high |
| 12065 | IMPLEMENTED+TESTED | `M/runtime/src/metadata.rs:82`, `:87`, `:95`. Emitted at `M/macros/src/gen/runtime/metadata.rs:353`, `:361`, `:385` | `rholang_host_profile.rs:10`. `RR/host_profile.rs:742` | None found | high |
| 12066 | ABSENT | Generated typed lane only: `M/macros/src/gen/runtime/dovetail_report/withholding.rs:101` | `M/languages/tests/congruence_withholding.rs:21` | `semantic_adapter.rs:1843-1848` refuses: "withholding requires a structural-child coefficient projection". 0 hits in `M/dovetail-runtime/src` and `GC` | high |
| 12067 | ABSENT | Generated `M/macros/src/gen/runtime/dovetail_report/reconstruct.rs` only | Same | No withheld field in the shared codec. `COMPOUND_ROUTES` (`RR/host_profile.rs:35-57`) has no `MethodCall` route | medium |
| 12068 | IMPLEMENTED+TESTED | `GC/installed/host_profile.rs:295-406` `install_host_profile`, `:411-519` | `GC/installed/host_profile.rs:1011`, `:1091`. `RR/host_profile.rs:621` | None found | high |
| 12069 | IMPLEMENTED+TESTED | `GC/installed/host_profile.rs:35-57` `InstalledHostProfileHandle`, `:83-88` `HostProfileRevocationAuthority`, `:100-103`, `:725-761` | `GC/installed/host_profile.rs:957`. `RR/host_profile.rs:684` | None found | high |
| 12070 | IMPLEMENTED+TESTED | `SS/projection.rs:176-290` `prepare_projection` (`authorize_host_profile` with `Bridge`, `:222-234`) | `SS/wire/tests/projection.rs:42`, `:352`. `LT/selected_projection.rs:670`. Pub: PROJ-PUB | Boolean and String endpoints only ("unsupported checked scalar codec", `:155`) | high |
| 12071 | IMPLEMENTED+TESTED | `SS/projection.rs:98` `checked_scalar_binding`, `:133`, `:430-462` `check_candidate` | `SS/projection/tests.rs:10`, `:497`. `RR/host_profile.rs:793` | None found | high |
| 8714 | PARTIAL | `M/languages/src/rholang.rs:52` `version: "1.4-preview.1"`. `RR/language_install.rs:417`, `:457` `builtin_host_profile_binding`. NF:201-208 | `RR/host_profile.rs:774`. `RR/language_install.rs:8729` | The version is a preview label. Plan line 44: pin the first final version after the syntax roster settles | high |
| 12072 | ABSENT | No code. No path joins Registry records and host profiles | None | No signature check on a profile payload | high |
| 12073 | ABSENT | No Registry profile path. Local record-versus-provider check only (`GC/installed/host_profile.rs:295-406`) | `:1011` (local) | Nothing Registry-distributed to match | high |
| 12074 | IMPLEMENTED+TESTED | `SS/projection.rs:430-462` | Pub: PROJ-PUB asserts nine receipt fields (NPJ:286-327). `LT/selected_projection.rs:482` | None found | high |
| 12075 | IMPLEMENTED+TESTED | `GC/installed/host_profile.rs:567-591` `with_authorized_language_and_host`, `:596-627` | `:847`, `:909`. `SS/wire/tests/projection.rs:229`. `LT/predicate_where.rs:489`. `LT/regex_gslt/projections.rs:323` | None found | high |
| 8717 | IMPLEMENTED-NO-TEST (proof not rerun) | `M/formal/rocq/runtime_grammar/theories/HostProfileLifecycle.v` (877 lines, `_CoqProject:170`, `.vo` present). `HostCompoundFragment.v` | Needs `coqc` and `coqchk` | Three section `Hypothesis` premises at `:118`, `:123`, `:132` (`generated_check_sound`, `authenticate_sound`, `codec_check_sound`) | medium |
| 8719 | PARTIAL | `M/docs/design/audits/installed-projection-adapter-proof-property-map.json` (two `HostProfileLifecycle` laws). `carrier-projection-proof-property-map.json` | Tests named in those maps | No dedicated host-profile audit found. Carrier map: "They are not a machine-checked proof of Rust." | medium |
| 12007 | ABSENT | Nearest text: `M/docs/design/plans/gslt-projection-rules.md:628`. Comment `RR/installed_flt.rs:730-732` | Not applicable | No document states the same-carrier rule. FIX:26-31 has six `noadmit` categories on shared carriers | medium |
| 12008 | IMPLEMENTED+TESTED | `RR/installed_flt.rs:733-755` `select_category`. `SP/server.rs:570-692`. `RR/guard_par_substrate.rs:1196-1203` | `RR/language_install.rs:4910`, `:5982`. `SP/server.rs:2383` | HYP: no public-route case sends a `Scalar` where `Text` is expected | medium |
| 12009 | IMPLEMENTED+TESTED | `SS/projection.rs:133` `select_projection` | `LT/selected_projection.rs:86`, `:447`, `:640`. `SS/projection/tests.rs:555`. Pub: PROJ-PUB raw host Boolean fill refuses (NPJ:330-346) | None found | medium |
| 12010 | PARTIAL | `M/mettail-elab/src/registry.rs:34`, `:183`, `:218`. Hook `RR/language_install.rs:99-108`, call `:880-882` | `registry.rs:1265`, `:1284`, `:1323`. `RR/language_install.rs:7853`, `:7874` | No production verifier. Only `EmptyRegistrySnapshot` (`:113`, always `Err`) and test doubles. No signature-scheme code found | high |
| 12011 | PARTIAL | `RR/language_install.rs:868-892`, `:1045-1071` `PinnedRegistryReader` | `:7317`, `:7770`, `:7828`. `M/rholang-runtime/tests/inline_ddl_demo.rs:458` | In-memory test snapshots only | high |
| 12012 | ABSENT | NF:213 "registry reads remain unavailable". NF:220 `Arc::new(EmptyRegistrySnapshot)` | None | `F1r3langComposition::new` accepts a snapshot (NF:230). Startup passes the empty one | high |
| 9092 | PARTIAL | FIX:13-502 (`insertVersion`, `lookupVersion`, `install!`). NF:91-154 `ensure_eval_registry` | Pub: REGEX-PUB. NF:384, :411 | Retrieval uses the in-Rholang registry, then installs an inline value. The signed snapshot path is not used | high |
| 9089 | ABSENT | FIX:483-492 keeps 16384 / 16384 / 256 / 128. Defaults are 1_000_000 / 1_000_000 / 100_000 / 4096 (`GC/language_core.rs:860-865`) | `LT/regex_gslt.rs:493`, `:855` | No audit record found. Explicit limits remain | medium |
| 9090 | PARTIAL | App-local wrappers `observeRegex`, `displayRegex` (FIX:516-521) | Pub: REGEX-PUB | Positional lists, not named arguments. Replies are raw tuples (FIX:597). Raw `^spec-all-v2` tuples at FIX:529, :533 | high |
| 8372 | IMPLEMENTED+TESTED | NF:229-273 `F1r3langComposition::new`. `N/node/src/rust/runtime/setup.rs:230` | NF:524, :576 | None found | high |
| 8374 | IMPLEMENTED+TESTED | NRT:58-183 `execute_code` (single `prepare_program`, :88-95) | Pub: NRT:252, :298 | None found | high |
| 8375 | IMPLEMENTED+TESTED (helper level) | `N/node/src/rust/runtime/mod.rs:9-17` `require_legacy_source_route`, 13 call sites. `setup.rs:110`, `:699` | Pub: NRT:1085 (two route names). NF:431, :437 | No per-route test. HYP: full route coverage is not proven by a test | medium |
| 8376 | IMPLEMENTED+TESTED | Independent expected owner (NRT:699-723) | Pub: REGEX-PUB, PROJ-PUB | Current pass state not verified | high (code) |
| 8377 | IMPLEMENTED+TESTED | Soft checkpoint and revert (NRT:132-153) | Pub: NRT:427, :504, :552. NPJ:350-376. NF:452, :465 | None found | high |
| 9866 | CANNOT-TELL | Public id `mettail-m1-stale-worklist-source-correspondence-pin`. No `PNew` digest pin found in `RR/rholang_ast*`, test support, or `M/scripts` | Unknown | Needs the tracker body of 9866 to name the checker | low |
| 12019 | CANNOT-TELL | `M/rholang-runtime/tests/support/rholang_ast_recursive_oracle.rs` (included at `RR/rholang_ast.rs:67-68`) | `:2138`, `:2331` | Needs `cargo test -p rholang-runtime --lib rholang_ast::recursive_oracle` | low |
| 8353 | IMPLEMENTED+TESTED | FIX:211, :359-366 | `LT/regex_gslt.rs:748-776` (13 cases), `:823`. Pub: `regex.match` | Evidence file: "No test or proof ran during this review" | high |
| 8354 | IMPLEMENTED+TESTED | FIX:214-219, :368-385 | `LT/regex_gslt.rs:777-796` (6 cases). Pub: `regex.search` gives span 2..6 | Same | high |
| 12020 | IMPLEMENTED+TESTED | FIX:227-231, :389-393 | `LT/regex_gslt.rs:812-819` gives "b[aa]c" | The app uses only `literal(…)` (FIX:582, :585). `whole` and `append` have no public-route case | high |
| 12021 | IMPLEMENTED+TESTED | FIX:222, :396-399 | `LT/regex_gslt.rs:798`, `:800`. Pub: `regex.replace-first` = "xba" | None found | high |
| 12022 | IMPLEMENTED+TESTED | FIX:223, :400-416 | `LT/regex_gslt.rs:801-804` (empty pattern on "ab" gives "xaxbx") | No empty-match case on the public route | high |
| 8356 | IMPLEMENTED+TESTED | FIX (687 lines) | `LT/regex_gslt.rs:419`. `RR/rholang_ast/prepared_frontend_tests.rs:366`, `:424`. Pub: REGEX-PUB | Raw tuple protocol at call sites (see 9090) | high |
| 8357 | IMPLEMENTED+TESTED | NRT:749-750 `include_str!` of the unchanged fixture | Pub: REGEX-PUB | Current pass state not verified | high (code) |

## (a) NODE public-route test functions

In `N/node/src/rust/api/repl_grpc_service.rs`, `mod prepared_route_tests` (line 197):

- `configured_route_prepares_once_and_never_reparses_the_source` (252)
- `unconfigured_route_refuses_before_any_legacy_parse` (298)
- `finite_public_funding_exhaustion_rolls_back_and_next_request_is_clean` (427)
- `public_preparation_refusal_preserves_storage_and_next_request_runs` (504)
- `public_native_lookahead_refuses_forged_owner_without_reply` (552)
- `actual_regex_application_uses_shared_provider_public_route` (580)
- `nonactivated_public_source_routes_fail_closed` (1085)

In `N/node/src/rust/api/repl_grpc_service/prepared_route_tests/projection.rs`:

- `actual_named_projections_and_reverse_typed_holes_use_public_route` (110)

Neither file has an `#[ignore]`. `N/node/src/rust/runtime/f1r3lang.rs` has ten more unit tests (lines 350 to 576).

## (b) METTAIL test targets

- **Regex fixture:** `M/rholang-runtime/tests/inline_ddl_demo.rs` is the only target under `tests/` that loads it. The other Regex tests are in-crate: `LT/regex_gslt.rs`, `LT/regex_gslt/projections.rs`, `LT/regex_quantifiers.rs`, `LT/source_derivation.rs`.
- **Lookahead:** `x5_lookahead_lowering.rs`, `x7_lookahead_end_to_end.rs`, `s2_lookahead_service.rs`, `lookahead_demo.rs` and `x8_publication_is_scheduler_invariant.rs`. None of these loads a Regex fixture. Installed-guest lookahead tests are in-crate under `SP/`.
- **Projections:** in-crate only. `LT/selected_projection.rs`, `LT/predicate_where.rs`, `SS/projection/tests.rs`, `SS/wire/tests/projection.rs`, `SS/predicate/carrier_tests.rs`.
- **Host profiles:** no target under `M/rholang-runtime/tests/`. Tests are in `RR/host_profile.rs`, `GC/installed/host_profile.rs`, `GC/projection_core.rs` and `M/languages/tests/rholang_host_profile.rs`.

## (c) Deliberate boundaries

From `N/docs/node/f1r3lang-evaluation.md:161-192`:

- "The installed-language service still receives an empty immutable `RegistrySnapshot`; it does not directly resolve arbitrary registry URIs on behalf of `install!`."
- "Filesystem loading remains unavailable."
- "Signed deploys, exploratory deploys … and legacy LSP validation explicitly refuse under this feature."
- "This is not a production consensus/replay cutover."
- "Incoming Casper peer packets explicitly refuse without decoding or executing their source."
- "Production consensus and replay activation remain separate work."

## Hypotheses

Only these items are inference:

1. The public-route tests can fail in the current dirty tree. Confirm with `cargo +nightly-2026-09-03 test --locked -p node --no-default-features --features mettail-frontend --lib rust::api::repl_grpc_service::prepared_route_tests -- --nocapture --test-threads=1`.
2. 12040: "matcher checkpoint" means the prepared commit.
3. 8375: full route coverage is not proven by a test.
4. 12008: no public-route case sends a `Scalar` where `Text` is expected.
5. `M/docs/design/plans/rholang-host-profile-projection-plan.md:3` is stale. It says projected guest images are "not yet installed or executable through FLT guards", but `RR/host_profile.rs:793` and `LT/predicate_where.rs:418` exercise that path.

## One comment conflict found

`SP/search.rs:912-913` names `DistinctConfigurations` as the default mode. The `#[default]` attribute is on `IndependenceReduced` (`SP/search.rs:229-230`).
