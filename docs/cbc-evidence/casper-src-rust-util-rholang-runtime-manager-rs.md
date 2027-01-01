# CbC evidence: replay diagnostics

Status: discharged. The named maintainer accepted this record at revision `68312594d` on 2026-10-01 (PR #441, comment 5936251202). The artifact bytes changed on 2026-10-02 through the dev merge `369dbfcc4` (`spawn_runtime` result type). The branch change is unchanged, and the acceptance stands for it.

The diagnostic timers must preserve replay results, cache decisions, semaphore ownership, mergeable-channel persistence, and typed errors.

The regression tests provide bounded evidence. No formal proof or waiver covers this change.

The earlier embedded verifier returned exit code 3 because Verus was unavailable. This refresh did not rerun formal verification.

A Rust proof specification and implementation connection remain necessary.

The [work log](../work-logs/task-soak-finalization-attribution-2026-09-17.md) records the test commands and verification limits.

On 2027-01-01 pull request #1537 changed the report capture code of this file. The three records below were verified again at `16faea2bc`, and the [run record](runs/observer-oom-1536-16faea2bc-01/README.md) lists the results. Maintainer acceptance is pending for all three. The acceptance of 2026-10-01 covered earlier bytes and is kept in the `previous_record` of `PR441-REPLAY-DIAGNOSTICS`.

```json
{
  "artifact": {
    "path": "casper/src/rust/util/rholang/runtime_manager.rs",
    "commit": "16faea2bcc2dad1c2a0c778dc1e0b949d4f3c347",
    "commit_is_base": false,
    "working_tree": false,
    "id": "casper-src-rust-util-rholang-runtime-manager-rs"
  },
  "claim": "Diagnostic timers preserve replay results, cache decisions, semaphore ownership, mergeable-channel persistence, and typed errors.",
  "adapter": "embedded",
  "status": "discharged",
  "evidence": {
    "kind": "bounded-regression-tests",
    "ref": "docs/cbc-evidence/runs/observer-oom-1536-16faea2bc-01/README.md",
    "counterexample": null,
    "detail": "Formal verification is unavailable. Regression tests do not discharge unrestricted semantic equivalence. Refresh of 2027-01-01 (PR #1537): the change to runtime_manager.rs is limited to report capture and leaves the diagnostic timers unchanged. At 16faea2bc the regression tests of the earlier record passed: runtime_manager_test (51), repeat_deploy (31), the runtime_manager unit tests (10) and history_repository_tests (40). The earlier evidence is docs/work-logs/task-soak-finalization-attribution-2026-09-17.md. Maintainer acceptance is pending; the acceptance of 2026-10-01 in previous_record covered earlier bytes."
  },
  "waiver": null,
  "verified_at": "2027-01-01T16:28:26Z",
  "previous_record": {
    "path": "docs/cbc-evidence/casper-src-rust-util-rholang-runtime-manager-rs.md",
    "commit": "34eb1bc365ca6d77bb47000e0e6956b1b96157ec",
    "status": "discharged",
    "verification_id": null,
    "source_sha256": "dc895a96ad3e54d246749e3e1a8476e5ad15760233108577daa3e8a99f66ff9b",
    "verified_at": "2026-10-02T14:33:57+00:00",
    "acceptance": {
      "accepted_by": "jltatbeach",
      "record": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/441#issuecomment-5936251202",
      "revision": "68312594d6bb48ab6b57f95eb6e03bf7371eb818",
      "reviewed_at": "2026-10-01T16:54:31Z",
      "statement": "I accept casper-src-rust-validate-rs (29dc4691\u2026768) and casper-src-rust-util-rholang-runtime-manager-rs (70e0c44b\u2026809) at 68312594d on the evidence in task-soak-finalization-attribution-2026-09-17.md."
    }
  },
  "claim_id": "PR441-REPLAY-DIAGNOSTICS",
  "schema": "cbc-claim/v1",
  "verification_id": "578e7b55-8060-4822-9367-dd529d9235e3",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/runtime_manager.rs",
    "source_sha256": "166e6a7f24256aef665f21009d9769d11122a0b6b3f1317007d25ab64218fd81",
    "claim": null
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/observer-oom-1536-16faea2bc-01/README.md": "9bb250f4a9f6b8d9e5781de122df0744bb4ad70cdb07096ec1983f7d20f148b4"
  }
}
```


## Claim CLAIM-CASPER-PARENT-CACHE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/util/rholang/runtime_manager.rs",
    "commit": "16faea2bcc2dad1c2a0c778dc1e0b949d4f3c347",
    "commit_is_base": false,
    "working_tree": false,
    "id": "casper-src-rust-util-rholang-runtime-manager-rs"
  },
  "claim": "Equal parent state cache keys preserve the main parent, the multiset of secondary hashes and the snapshot and buffer context.",
  "adapter": "rocq-tlc-rust",
  "status": "discharged",
  "evidence": {
    "kind": "proof-and-regression",
    "ref": "casper/tests/merging/floor_fallback_spec.rs",
    "counterexample": null,
    "detail": "A main-parent swap uses a separate entry and matches a fresh merge. A secondary swap returns a marker from the cached result. Evicting that entry made the marker assertion fail. TLC checked all 36 order pairs. Refresh of 2027-01-01 (PR #1537): the change to runtime_manager.rs is limited to report capture and leaves the parent state cache unchanged. At 16faea2bc, CI run 53139148737 checked MC_ParentStateCache clean and MC_ParentStateCache_pre_fix failed on Inv_CacheMatchesFresh; floor_fallback_spec passed locally (3 tests). The Rocq construction and the RED control were not rerun; their sources and the cache code are unchanged. The run record docs/cbc-evidence/runs/observer-oom-1536-16faea2bc-01/README.md lists the results. Maintainer acceptance is pending.",
    "red_exit": 101,
    "formal_red_exit": 12,
    "green_exit": 0,
    "formal_green_exit": 0,
    "invariant": "Inv_CacheMatchesFresh",
    "construction": "parent_state_key_sound",
    "construction_assumptions": 0
  },
  "waiver": null,
  "verified_at": "2027-01-01T16:28:26Z",
  "previous_record": {
    "path": "docs/cbc-evidence/casper-src-rust-util-rholang-runtime-manager-rs.md",
    "commit": "34eb1bc365ca6d77bb47000e0e6956b1b96157ec",
    "status": "discharged",
    "verification_id": "1ae37825-0a29-4b86-9c97-9be2933d33cd",
    "source_sha256": "e83d933df14f86a158dbb45c99f57e1edce84ecf6f90b99e247d20780d23dbfc",
    "verified_at": "2026-12-16T04:00:35Z"
  },
  "claim_id": "CLAIM-CASPER-PARENT-CACHE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "e04767cd-7347-4108-bd16-139a8912ee1e",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/runtime_manager.rs",
    "source_sha256": "166e6a7f24256aef665f21009d9769d11122a0b6b3f1317007d25ab64218fd81",
    "claim": {
      "path": "docs/claims/casper-parent-state-cache.md",
      "sha256": "2071abe362639327bf6fdb87795b60b5a9389c1dc968bc266c0b71ac95f07878"
    }
  },
  "evidence_files": {
    "casper/tests/merging/floor_fallback_spec.rs": "1e4bd33e469fa3d1074698628850d7f8f19b13087bf06dc94399c59e3451c9ef"
  }
}
```


## Claim CLAIM-REPORT-CAPTURE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/util/rholang/runtime_manager.rs",
    "commit": "16faea2bcc2dad1c2a0c778dc1e0b949d4f3c347",
    "commit_is_base": false,
    "working_tree": false,
    "id": "casper-src-rust-util-rholang-runtime-manager-rs"
  },
  "claim": "CLAIM-REPORT-CAPTURE-001 (docs/claims/report-capture-replay-equivalence.md): with report capture on, the validation replay gives the same post-state, mergeable channel data, block hash leaves, error type, and verdict as with report capture off, and a used captured report has the post-state of its block.",
  "adapter": "embedded",
  "status": "discharged",
  "evidence": {
    "kind": "tla+rocq+bisimilarity",
    "ref": "docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256",
    "counterexample": null,
    "detail": "Evidence is the source digest manifest of the Rocq project, the TLA+ model and configurations, and the area README; the Rocq gate checks it. Refutation: TLC 1.7.4 checks ReportCapture.cfg clean (1,032,687 distinct states) and each of five defect configurations fails on its named invariant with exit 12. Construction: Rocq 9.3.0 and coqchk; five MainTheorem theorems are closed under the global context. Binding: rspace++/tests/report_capture_bisim_spec.rs and casper/tests/batch1/report_capture_spec.rs, with three RED controls on production code. The review round of 2026-12-15 bounds the capture buffer by bytes, bounds pending encodes, requires enabled reporting, skips verification without a pre-state, and removes reports by generation; a skipped capture leaves no report, which the model contains. The pull request CI ran the tests of that round. The model and the proof did not change. Trusted assumptions A1 to A4 are in the claim. The review round of 2026-12-21 bounds the collection of the events: four capture slots and 256 MiB of events for each block. A replay without a slot is the replay without capture, and a trace beyond its limit is a failed report read; the model contains both. The rspace properties, the casper capture tests, and five new RED controls ran locally on 2026-12-21; the area README lists the results. The rspace property for repeated events with a diverging replay now accepts each end that a replay without capture also has. The review round of 2027-01-01 (PR #1537, issue #1536) shares one 128 MiB budget among the four captures, omits continuations from the trace, bounds an on-demand replay at 256 MiB of events, and moves the events into the protobuf when a report is encoded; a capture beyond the budget and a replay beyond its limit leave no report, which the model contains. At 16faea2bc, CI run 53139148737 checked ReportCapture.cfg clean, each of the five defect configurations failed on its named invariant, and the Rocq project built with its five theorems closed. The rspace properties and the casper capture tests passed locally, and two RED controls failed their named tests: the logger ignoring the byte limit, and submitting the report before the post-state check. The run record docs/cbc-evidence/runs/observer-oom-1536-16faea2bc-01/README.md lists the commands and results. Maintainer acceptance is pending."
  },
  "waiver": null,
  "verified_at": "2027-01-01T16:28:26Z",
  "previous_record": {
    "path": "docs/cbc-evidence/casper-src-rust-util-rholang-runtime-manager-rs.md",
    "commit": "34eb1bc365ca6d77bb47000e0e6956b1b96157ec",
    "status": "discharged",
    "verification_id": "58b2a87a-db0c-4199-ab39-e8c23711d839",
    "source_sha256": "8610a1f50f5fbba6b9f5fefc99d022c0f89cdc7059e3ea81397c5f03a22bb944",
    "verified_at": "2026-12-21T09:06:36Z"
  },
  "claim_id": "CLAIM-REPORT-CAPTURE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "d6c0a9e9-6c7c-4666-8af2-8720638ffb75",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/runtime_manager.rs",
    "source_sha256": "166e6a7f24256aef665f21009d9769d11122a0b6b3f1317007d25ab64218fd81",
    "claim": {
      "path": "docs/claims/report-capture-replay-equivalence.md",
      "sha256": "3815f160c549cd3d999066d93a69a769e4ceb5265915ed1a47f60c05c20b026a"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256": "0dc0c6dd8ac837a30ce92e56768d9969182f28f5f84393f3af78736f1f1815f5"
  }
}
```
