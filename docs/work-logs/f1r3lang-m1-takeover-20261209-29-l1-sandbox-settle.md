# F1R3Lang M1 takeover, report 29: batch L1 work log (sandbox services and settle)

> **Status:** Phase 2 gates passed on 2026-12-10 (section 6). Batches L1 and L3 are not yet committed.

This work log records batch L1 of design report 27
([f1r3lang-m1-takeover-20261209-27-latent-flt-activation-design.md](f1r3lang-m1-takeover-20261209-27-latent-flt-activation-design.md),
sections 5.1, 8, 9 and 12). The batch is record 14845 (`mettail-m1-latent-sandbox-settle`) of
epic 5996, under record 14840. R is the `mettail-rust` repository.

## 1. Terms

- **FLT**: a foreign-language term, a term of an installed language inside Rholang.
- **Latent FLT**: an installed FLT with a run-time selector in a body.
- **Trampoline**: the lowering of a latent FLT. The body asks the construct service for the term
  and waits for the reply before the rest of the body runs.
- **Administrative closure**: `administrative_closure` of the sandbox, which report 27 calls
  settle. It fires the service rendezvous and the confined replies with no trace step.

## 2. Corrections of report 27 section 1 to report 25

Report 27 section 1 corrected three statements of report 25. This batch records them.

| Report 25 text | Correction | Evidence |
|---|---|---|
| Baseline row: "The N reducer raises an error on any expression other than EVar or EMethod in process position" | `owned_evaluation_terms` keeps only EVar and EMethod expressions. It drops every other expression without an error, a reflected FLT root included. The `Undefined term` arm never receives an EList. | UM:145-154, RD:2370-2373 |
| Risk 6: a returned composite state that a program runs can hit reduce.rs:2370 | Ordinary evaluation drops the slot expressions without a signal. The guest part disappears, and nothing reports the loss. | UM:145-154 |
| Risk 7: a COMM that moves a Data FLT into process position aborts the branch | Ordinary evaluation and the sandbox drop the FLT without a signal. With report 27, it activates under its grant, or the branch aborts. | UM:145-154 |

UM is `rholang/src/rust/interpreter/util/mod.rs` of N, and RD is
`rholang/src/rust/interpreter/reduce.rs` of N (the abbreviations of report 27).

## 3. The rule

Owner answer OQ10 (a), verbatim: "Option 1, each lookead step corresponds to a rewrite
transition, not a COMM event. Multiple COMMs might be required for a single rewrite transition."
The construct COMM, the pattern COMM and the reply COMM of a trampoline are administrative
reduction. They are never trace steps, and `[0]` includes them.

## 4. What changed in R

| File | Change |
|---|---|
| `rholang-runtime/src/language_install.rs` | `language_sandbox_definitions` holds the construct and pattern services. The pattern request decoder is available to the closure. |
| `rholang-runtime/src/speculation.rs` | The constructor `with_language_services` adds these services and the matcher of the runtime. `administrative_closure` runs after `saturate` and after each `fire`. |
| `rholang-runtime/src/speculation/service.rs` | A request with a live runtime gets the sandbox with the services. |
| `rholang-runtime/src/speculation/server.rs` | A host-only request gets the runtime of the engine, so its latent FLTs do not stall. |
| `rholang-runtime/tests/s1_speculative_sandbox.rs` | Test t9 compares the whole closed configuration of a trampoline with the ordinary reducer. |
| `docs/design/plans/installed-gslt-lookahead-integration.md` | The new section "Sandbox services and the administrative closure" and its figure. |

The closure fires through `fire`, which refuses outside a standalone CostV2 sandbox. So in a legacy
or consensus request, a trampoline that the closure must fire makes saturation fail with one failure,
where it stalled before. This fails closed, and the coordinator accepted it on 2026-12-10.

The integration plan of R gives the design of the closure and its relation to the τ classes of the
step display. It also gives the reason that confinement makes the closure sound. The law is theorem 13, `confined_admin_closure_preserves_traces`, of
`formal/rocq/runtime_grammar/theories/LookaheadLatentActivation.v` (R commit `4a62744d3`).

## 5. Tests

Command in R: `cargo test -p rholang-runtime --lib speculation::`.

| Test | Result that it checks |
|---|---|
| `latent_flt_body_runs_like_ordinary_evaluation` | The body of a latent FLT runs in the sandbox as in ordinary evaluation. It fails before this batch. |
| `construct_and_reply_are_not_trace_steps` | The trace has the host COMM only, and the budget meters both closure COMMs. |
| `unconfined_reply_stays_a_host_step` | A reply name that another process holds gives a host COMM. |
| `foreign_receive_on_construct_channel_blocks_settle` | A program receive on the construct channel blocks the closure. |
| `install_service_is_absent_in_sandbox` | The sandbox has the construct and pattern services only. |
| `installed_pattern_receive_matches_in_sandbox` | A receive with an installed FLT pattern matches as in ordinary evaluation (report 25 risk 3, owner answer OQ14 (a)). |
| `settle_order_does_not_change_the_state` | Each firing order of the eligible rendezvous gives the same state. |

The integration test `t9_a_closed_trampoline_reaches_the_ordinary_configuration` of
`rholang-runtime/tests/s1_speculative_sandbox.rs` compares the whole closed configuration of a
trampoline with the configuration of the ordinary reducer.

## 6. Results

Phase 2 applied batches L1 and L3 to R `0823bf3d5` and N `48a9b0b7b`, with the fixes of audit B.
The gates ran on 2026-12-10, one after the other.

| Gate | Result |
|---|---|
| R build (`gate-r.sh l1l3b build`) | passed |
| R census | 7241 of 7242 passed and 3 skipped. The one failure is the baseline failure `host_profile::tests::compiled_compound_provider_binds_exact_typed_inverse_roster`. No new failure. |
| R integ | 106 of 106 passed |
| R dovetail | 248 of 248 passed |
| R `tests/s1_speculative_sandbox.rs` | 18 of 18 passed, test t9 included |
| N `prepared_route_tests` (`gate-n.sh l1l3b`) | 29 of 29 passed |

The seven L1 tests passed in the census, and so did the four L3 tests.

The build and the tests needed three fixes:

1. Three test initializers of the lowering drive did not set the new field of batch L3.
2. One S1 test expected one granted language. Under the rule of L3, it now expects two.
3. Test t9 builds its language value as a `BTreeMap`.
