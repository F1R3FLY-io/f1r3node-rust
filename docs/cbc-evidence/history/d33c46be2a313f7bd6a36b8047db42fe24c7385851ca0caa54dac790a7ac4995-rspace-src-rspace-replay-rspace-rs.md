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
  "claim": "CLAIM-REPORT-CAPTURE-001 (docs/claims/report-capture-replay-equivalence.md): with report capture on, the validation replay gives the same post-state, mergeable channel data, block hash leaves, error type, and verdict as with report capture off, and a used captured report has the post-state of its block.",
  "adapter": "embedded",
  "status": "discharged",
  "evidence": {
    "kind": "tla+rocq+bisimilarity",
    "ref": "formal/tlaplus/report_capture/README.md",
    "counterexample": null,
    "detail": "Refutation: TLC 1.7.4 checks ReportCapture.cfg clean (1,032,687 distinct states), and each of five defect configurations fails on its named invariant with exit 12. Construction: Rocq 9.3.0 compiles formal/rocq/report_capture, coqchk passes, and five MainTheorem theorems are closed under the global context. Binding: rspace++/tests/report_capture_bisim_spec.rs passes with 2000 generated cases per property; casper/tests/batch1/report_capture_spec.rs passes 5 tests, including the capture-on and capture-off bisimilarity test of the first cycle; three RED controls on production code make the tests fail. Trusted assumptions A1 to A4 are in the claim. Maintainer acceptance is pending."
  },
  "waiver": null,
  "verified_at": "2026-12-15T09:03:11Z",
  "claim_id": "CLAIM-REPORT-CAPTURE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "5b0a0462-db89-4694-b23b-700245a6445f",
  "inputs": {
    "artifact": "rspace++/src/rspace/replay_rspace.rs",
    "source_sha256": "d57a8e7ab63b9a7853f85f37c97822d9a0878a1900c7cdbe5d18382e6ccedbe5",
    "claim": {
      "path": "docs/claims/report-capture-replay-equivalence.md",
      "sha256": "84be76348fba03454c956be84e0f9b52241f819f83a8fcc42615688225565ae3"
    }
  },
  "evidence_files": {
    "formal/tlaplus/report_capture/README.md": "da871400080bdc1ddd80e1005a235468cd570448ff9a234fed0be0b6a3fcdeaf"
  }
}
```
