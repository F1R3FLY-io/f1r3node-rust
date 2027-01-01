# CbC Evidence: rspace++/src/rspace/replay_rspace.rs

- **Status:** waived
- **Adapter:** waiver
- **Commit:** aa599cb49
- **Verified:** 2026-08-27T01:17:25Z

Claim:

> (none)

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-RSPACE-001",
  "artifact": {
    "path": "rspace++/src/rspace/replay_rspace.rs",
    "commit": "aa599cb49",
    "id": "rspace-src-rspace-replay-rspace-rs"
  },
  "claim": "",
  "adapter": "waiver",
  "status": "waived",
  "evidence": {
    "kind": "waiver",
    "ref": null,
    "counterexample": null,
    "detail": "explicit waiver"
  },
  "waiver": {
    "reason": "CLAIM-RSPACE-001 mechanized: formal/rocq/rspace_guards proves the guard-parity capstones (5x Closed under the global context; gate scripts/check-rspace-guards-ALL.sh green). This artifact is the replay side of the parity claim: rspace_replay_log_gated (D2) shows replay's log-gated consume path (replay_rspace.rs:787-811) commits only op ids recorded in the play log, exactly substituting for the check_commit verdict it never evaluates, and rspace_replay_guard_complete shows every replayed COMM therefore passed its play-time guard. The replay produce path (replay_rspace.rs:1335-1355) reuses the shared extract_first_match guard gate. Waiver retained because the CbC adapters cannot run a prover against .rs artifacts directly; the Rocq development plus the cited call sites are the evidence. Residual: D1 install-path guard deviation, bounded and conservative",
    "by": "1573697+jeffrey-l-turner@users.noreply.github.com",
    "at": "2026-08-27T01:17:25Z"
  },
  "verified_at": "2026-08-27T01:17:25Z"
}
```


## Claim CLAIM-REPORT-CAPTURE-001

```json
{
  "artifact": {
    "path": "rspace++/src/rspace/replay_rspace.rs",
    "commit": "71934a68c8060d9605e9ad1c1259ace4604934d3",
    "commit_is_base": true,
    "working_tree": true,
    "id": "rspace-src-rspace-replay-rspace-rs"
  },
  "claim": "CLAIM-REPORT-CAPTURE-001 (docs/claims/report-capture-replay-equivalence.md): with report capture on, the validation replay gives the same post-state, mergeable channel data, block hash leaves, error type, and verdict as with report capture off, and a used captured report has the post-state of its block.",
  "adapter": "embedded",
  "status": "discharged",
  "evidence": {
    "kind": "tla+rocq+bisimilarity",
    "ref": "docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256",
    "counterexample": null,
    "detail": "Evidence is the source digest manifest of the Rocq project, the TLA+ model and configurations, and the area README; the Rocq gate checks it. Refutation: TLC 1.7.4 checks ReportCapture.cfg clean (1,032,687 distinct states) and each of five defect configurations fails on its named invariant with exit 12. Construction: Rocq 9.3.0 and coqchk; five MainTheorem theorems are closed under the global context. Binding: rspace++/tests/report_capture_bisim_spec.rs and casper/tests/batch1/report_capture_spec.rs, with three RED controls on production code. The review round of 2026-12-15 bounds the capture buffer by bytes, bounds pending encodes, requires enabled reporting, skips verification without a pre-state, and removes reports by generation; a skipped capture leaves no report, which the model contains. The pull request CI ran the tests of that round. The model and the proof did not change. Trusted assumptions A1 to A4 are in the claim. The review round of 2026-12-21 bounds the collection of the events: four capture slots and 256 MiB of events for each block. A replay without a slot is the replay without capture, and a trace beyond its limit is a failed report read; the model contains both. The rspace properties, the casper capture tests, and five new RED controls ran locally on 2026-12-21; the area README lists the results. The rspace property for repeated events with a diverging replay now accepts each end that a replay without capture also has. Maintainer acceptance is pending."
  },
  "waiver": null,
  "verified_at": "2026-12-21T09:06:36Z",
  "claim_id": "CLAIM-REPORT-CAPTURE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "603c4f18-ba86-492b-9b35-4a0099871436",
  "inputs": {
    "artifact": "rspace++/src/rspace/replay_rspace.rs",
    "source_sha256": "d57a8e7ab63b9a7853f85f37c97822d9a0878a1900c7cdbe5d18382e6ccedbe5",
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


## Claim PERSISTENT-NONDET-RECORDING

```json
{
  "artifact": {
    "path": "rspace++/src/rspace/replay_rspace.rs",
    "commit": "3b4c5fd8ba3fdd2a5f1aeebacb0b72783ca572b4",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "Play records the outcome of each call to a non-deterministic system process on the produce event and the COMM that the call's send logged, and on no other event. A persistent send is issued again each time it fires, so its calls can overlap. Replay takes each call's recorded COMM in trace order and returns the outcome recorded on it, so replay reproduces the deploy's cost and failure status without calling the process.",
  "adapter": "rust-regression",
  "status": "pending",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/persistent-nondeterministic-recording.md"
  },
  "verified_at": "2026-12-31T17:00:00Z",
  "tiers": {
    "refutation": "pending",
    "construction": "pending",
    "binding": "recorded"
  },
  "claim_id": "PERSISTENT-NONDET-RECORDING",
  "schema": "cbc-claim/v1",
  "verification_id": "e6c491f8-3dea-44ca-b604-2c13bd2c86f1",
  "inputs": {
    "artifact": "rspace++/src/rspace/replay_rspace.rs",
    "source_sha256": "ea038e249352e960e89b113e16c5a1949a852b706f7fc2d1c3eae21959d8b02f",
    "claim": {
      "path": "docs/claims/persistent-nondeterministic-recording.md",
      "sha256": "1ac8bd12f150e2a4ebe068d233722a3ff74eaccdc49f7661bf6a085ae941b3c0"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/persistent-nondeterministic-recording.md": "0451d83b1d1ebc1da6a18b136aca04ea4fb40190e1ae2d6a62ad54e6001a72b8"
  }
}
```
