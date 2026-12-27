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
    "commit": "a1067ed47",
    "id": "rspace-src-rspace-replay-rspace-rs"
  },
  "claim": "CLAIM-REPORT-CAPTURE-001 (docs/claims/report-capture-replay-equivalence.md), replay space part: spawn_with_logger builds a replay space at the given root with the same history, hot store, matcher, and installs as spawn. Only the logger differs.",
  "adapter": "embedded",
  "status": "pending",
  "evidence": {
    "kind": "bisimilarity-and-regression-tests",
    "ref": "docs/work-logs/task-report-capture-cbc-evidence-2026-12-15.md",
    "counterexample": null,
    "detail": "Binding tier only. validation_replay_gives_the_same_result_with_and_without_report_capture replays blocks with the capture off (the oracle) and on, and compares the post-state, the stored mergeable data, the replay error for a changed deploy cost, and the validate_block_checkpoint verdict for a valid block and for a block with a wrong post-state. A mutant without mergeable tags on the capturing runtime fails the test on the mergeable data. Three regression tests in report_capture_spec.rs, runtime_manager_test (48), and replay_rspace_tests (24) pass. Pull request #1340 records five testbed runs with about 23,500 compared blocks and the same post-state. No TLA+ model or Rocq theorem covers the claim. Tests do not discharge unrestricted semantic equivalence."
  },
  "waiver": null,
  "verified_at": null,
  "claim_id": "CLAIM-REPORT-CAPTURE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "7aa165e8-128b-4e76-9297-e7d1ed418b2a",
  "inputs": {
    "artifact": "rspace++/src/rspace/replay_rspace.rs",
    "source_sha256": "d57a8e7ab63b9a7853f85f37c97822d9a0878a1900c7cdbe5d18382e6ccedbe5",
    "claim": {
      "path": "docs/claims/report-capture-replay-equivalence.md",
      "sha256": "61b087a3c39e0ee04336b587e4f4c2746fb06ae86bb6b481ba67eaafcfaeb892"
    }
  },
  "evidence_files": {
    "docs/work-logs/task-report-capture-cbc-evidence-2026-12-15.md": "13dfe2f24b396e51f1aff8311cc8cb7339889a39a84ee967611ac786bf6d7cc4"
  }
}
```
