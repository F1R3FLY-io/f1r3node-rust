---
run: observer-oom-1536-16faea2bc-01
branch: fix/1536-observer-oom
base_commit: 34eb1bc365ca6d77bb47000e0e6956b1b96157ec
verified_commit: 16faea2bcc2dad1c2a0c778dc1e0b949d4f3c347
claims:
  - CLAIM-REPORT-CAPTURE-001
  - CLAIM-CASPER-PARENT-CACHE-001
  - PR441-REPLAY-DIAGNOSTICS
handoff_status: pending-maintainer-acceptance
next_steps:
  - The maintainer reviews the three refreshed records of runtime_manager.rs in PR #1537, and accepts or rejects each one.
---

# Observer OOM (#1536): CbC refresh of runtime_manager.rs

## Scope

Pull request #1537 changes one file that carries `cbc=mandatory`: `casper/src/rust/util/rholang/runtime_manager.rs`. Its ledger holds three claims. The change is limited to report capture:

- `spawn_reporting_replay_runtime` takes the trace limit of its capture permit and builds the reporting space with `ReportContinuations::Omit`.
- `replay_compute_state_capturing_report` gets that limit from the permit instead of a byte count.
- `submit_captured_report` passes the report to `encode_captured_report` by value, so the events move into the protobuf instead of being copied.

Nothing in the parent state cache or in the replay diagnostic timers changed. No file under `formal/` changed.

## Verification at 16faea2bc

### Refutation and construction in CI

[Slashing tests run 53139148737](https://github.com/F1R3FLY-io/f1r3node-rust/actions/runs/53139148737) checked the pull request head `16faea2bc`:

| Job | Result |
| --- | --- |
| [TLA+ invariant check](https://github.com/F1R3FLY-io/f1r3node-rust/actions/runs/53139148737/job/164552840829) | `report_capture/ReportCapture` passed. `CaptureErrorAborts`, `CaptureSurvivesRetry`, `DrainTouchesCore`, `LoggerFeedback` and `SubmitWithoutCheck` failed on their named invariants, as expected. `finalized_floor/MC_ParentStateCache` passed, and `MC_ParentStateCache_pre_fix` failed on `Inv_CacheMatchesFresh`, as expected. |
| [Rocq construction](https://github.com/F1R3FLY-io/f1r3node-rust/actions/runs/53139148737/job/164555218795) | `report_capture` builds, its source digests match `docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256`, and its five theorems are closed under the global context. |
| [Formal verification gate](https://github.com/F1R3FLY-io/f1r3node-rust/actions/runs/53139148737/job/164562377672) | Both receipts match the sources of the head. |

The CI does not build the Rocq proof of the parent state cache (`formal/rocq/finalized_floor`). This refresh did not rerun it. Its sources and the cache code are unchanged.

### Rust binding

Run locally at `16faea2bc` with `RUSTFLAGS="-C target-feature=+aes,+sse2"`, rustc 1.95.0-nightly (6efa357bf 2026-02-08). The digest of `runtime_manager.rs` was the same before and after the tests.

| Command | Result |
| --- | --- |
| `cargo test --locked --release -p rspace_plus_plus --test report_capture_bisim_spec` | 6 passed |
| `cargo test --locked --release -p rspace_plus_plus --test replay_rspace_tests` | 24 passed |
| `cargo test --locked --release -p rspace_plus_plus --test mod history::history_repository_tests` | 40 passed |
| `cargo test --locked --release -p casper --test mod batch1::report_capture_spec` | 12 passed |
| `cargo test --locked --release -p casper --test mod merging::floor_fallback_spec` | 3 passed |
| `cargo test --locked --release -p casper --test mod runtime_manager_test` | 51 passed |
| `cargo test --locked --release -p casper --test mod repeat_deploy` | 31 passed |
| `cargo test --locked --release -p casper --lib rust::util::rholang::runtime_manager::tests` | 10 passed |
| `cargo test --locked --release -p casper --test report_capture_memory_spec` | 1 passed |

No selected test failed or was ignored. The CI casper test jobs of the same head passed.

### RED controls

Each control ran on a scratch copy of `16faea2bc`. The source was restored after each one.

| Control | Result |
| --- | --- |
| The logger ignores the byte limit (`ReportingLogger::reserve` always reserves) | rspace: `a_report_beyond_its_limit_is_discarded_and_stays_stopped`, `reports_that_share_a_budget_charge_it_together_and_free_it_when_dropped` and `a_report_that_omits_continuations_keeps_and_charges_none` fail. casper: `saturated_slots_and_an_oversized_trace_keep_the_validation_verdict`, `captures_alive_together_stay_within_one_shared_trace_budget` and `a_block_beyond_the_capture_budget_is_replayed_only_within_a_trace_limit` fail. |
| `replay_block` submits the captured report before it compares the post-state | `validation_keeps_a_captured_report_only_for_the_post_state_of_the_block` fails. |

The earlier controls of the parent state cache and of the replay diagnostics were not rerun. The code they guard is unchanged.

## Records

The three records in `docs/cbc-evidence/casper-src-rust-util-rholang-runtime-manager-rs.md` bind the bytes of `runtime_manager.rs` at `16faea2bc`. `CLAIM-REPORT-CAPTURE-001` also binds the current claim document, which this pull request changed for the shared capture budget and the replay limit. Each record keeps its claim and evidence reference and names this run record. Maintainer acceptance is pending for all three.
