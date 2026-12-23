# CbC Evidence: casper/src/rust/rholang/replay_runtime.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** 8a9384e61028596316f54b68418319c52e793ce2
- **Verified:** 2026-12-21T12:32:34.5735603+00:00

Claim:

> When a system deploy returns no reply, normal evaluation returns `ConsumeFailed` without inspecting replay data. Replay reports leftover data as `ReplayFailure::InternalError`. After the block creator isolates a missing precharge or refund reply, a proposal that permits empty blocks retries once with only system deploys. Other queued deploys remain available. The same proposer worker can handle a heartbeat after a failed manual proposal.

```json
{
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "1e4097936e5651b98706632a34b15998b8448ebd",
    "commit_is_base": true,
    "working_tree": true,
    "id": "casper-src-rust-rholang-replay-runtime-rs"
  },
  "claim": "When a system deploy returns no reply, normal evaluation returns `ConsumeFailed` without inspecting replay data. Replay reports leftover data as `ReplayFailure::InternalError`. After the block creator isolates a missing precharge or refund reply, a proposal that permits empty blocks retries once with only system deploys. Other queued deploys remain available. The same proposer worker can handle a heartbeat after a failed manual proposal.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/system-deploy-missing-reply.md",
    "detail": "The seven regressions of the verification report passed on the merged source at 1e4097936 (pull request #1340, merge of dev). The merge added report capture to this file; the other inputs did not change. The section \"Merge with report capture\" of the verification report lists the commands and the new digest."
  },
  "waiver": null,
  "verified_at": "2026-12-22T13:09:09Z",
  "claim_id": "PR1429-SYSTEM-DEPLOY-MISSING-REPLY",
  "schema": "cbc-claim/v1",
  "verification_id": "9b722f7e-8771-4040-810d-48673948439f",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "413816e99883e9ebb5ab3f26c4ec1fa260e0aeb6c6d74cf4c5c488702a9d6e3d",
    "claim": {
      "path": "docs/claims/system-deploy-missing-reply.md",
      "sha256": "2bdfe92d1f3348058e7bc4b62495049ab684d048d8a85a9137551f6abec273c4"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/system-deploy-missing-reply.md": "3895b7b10c2e6418f9d848ddd44c7a28f506baf8f549c8a8785f10cba7fd7a49"
  }
}
```

## Claim CLAIM-REPORT-CAPTURE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "2af6fec3e35699d89b033bfc13dbf9f76304e493",
    "commit_is_base": true,
    "working_tree": true,
    "id": "casper-src-rust-rholang-replay-runtime-rs"
  },
  "claim": "CLAIM-REPORT-CAPTURE-001 (docs/claims/report-capture-replay-equivalence.md): with report capture on, the validation replay gives the same post-state, mergeable channel data, block hash leaves, error type, and verdict as with report capture off, and a used captured report has the post-state of its block.",
  "adapter": "embedded",
  "status": "discharged",
  "evidence": {
    "kind": "tla+rocq+bisimilarity",
    "ref": "docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256",
    "counterexample": null,
    "detail": "Evidence is the source digest manifest of the Rocq project, the TLA+ model and configurations, and the area README; the Rocq gate checks it. Refutation: TLC 1.7.4 checks ReportCapture.cfg clean (1,032,687 distinct states) and each of five defect configurations fails on its named invariant with exit 12. Construction: Rocq 9.3.0 and coqchk; five MainTheorem theorems are closed under the global context. Binding: rspace++/tests/report_capture_bisim_spec.rs and casper/tests/batch1/report_capture_spec.rs, with three RED controls on production code. The review round of 2026-12-15 bounds the capture buffer by bytes, bounds pending encodes, requires enabled reporting, skips verification without a pre-state, and removes reports by generation; a skipped capture leaves no report, which the model contains. The pull request CI ran the tests of that round. The model and the proof did not change. Trusted assumptions A1 to A4 are in the claim. The review round of 2026-12-21 bounds the collection of the events: four capture slots and 256 MiB of events for each block. A replay without a slot is the replay without capture, and a trace beyond its limit is a failed report read; the model contains both. The rspace properties, the casper capture tests, and five new RED controls ran locally on 2026-12-21; the area README lists the results. The rspace property for repeated events with a diverging replay now accepts each end that a replay without capture also has. On 2026-12-22 the merge of dev brought the system deploy missing reply change (PR #1429) into this file. That change is in the system deploy replay and does not touch the capture steps; the capture tests ran again on the merged source. Maintainer acceptance is pending."
  },
  "waiver": null,
  "verified_at": "2026-12-22T11:30:36Z",
  "claim_id": "CLAIM-REPORT-CAPTURE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "c8b28a08-6fc6-4855-b7ec-09444a65597f",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "413816e99883e9ebb5ab3f26c4ec1fa260e0aeb6c6d74cf4c5c488702a9d6e3d",
    "claim": {
      "path": "docs/claims/report-capture-replay-equivalence.md",
      "sha256": "c1e3d43d5103a6288cc1400633fc3b30aaae9b61909274844cbcb4805d9425e0"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256": "0dc0c6dd8ac837a30ce92e56768d9969182f28f5f84393f3af78736f1f1815f5"
  }
}
```

## Claim FAILED-DEPLOY-ACCOUNTING

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** ba53cb11346f8ca6e152faa01a09141158a162e3
- **Verified:** 2026-12-21T14:40:50.589894+00:00

Claim:

> Cost-accounted replay rejects failed-deploy logs with inconsistent status, cost or user event boundaries before replaying the deploy.

```json
{
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "557be439ff9ccdb5a4dd0750c849c49547d029e6",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "Cost-accounted replay rejects failed-deploy logs with inconsistent status, cost or user event boundaries before replaying the deploy.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/failed-deploy-merge-accounting.md"
  },
  "verified_at": "2026-12-23T09:02:04Z",
  "claim_id": "FAILED-DEPLOY-ACCOUNTING",
  "schema": "cbc-claim/v1",
  "verification_id": "7fb14862-8e84-45f6-93bd-f2b5d38e9c31",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "975a3f4206466ae6c69f3adf484c38089c6f25939a388ff2744c094708cca8b0",
    "claim": {
      "path": "docs/claims/failed-deploy-merge-accounting.md",
      "sha256": "661c9c4ecc63e7773da0cb22fa0f5b96ca1ae779c707665c8c4f73b3a52a486e"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/failed-deploy-merge-accounting.md": "42dd5d2d3100885fbfe61fa0a26e86763e448a7308b86d208306d0327af9571e"
  }
}
```
