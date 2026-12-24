# CbC Evidence: casper/src/rust/util/rholang/interpreter_util.rs

- **Status:** waived
- **Adapter:** waiver
- **Commit:** eac5665a0
- **Verified:** 2026-08-22T03:12:00Z

Claim:

> Consensus-visible rejection counts use complete authenticated history or return `BlockNotHeld`.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "PR299-REJECTION-COUNTS",
  "artifact": {
    "path": "casper/src/rust/util/rholang/interpreter_util.rs",
    "commit": "eac5665a0",
    "id": "casper-src-rust-util-rholang-interpreter-util-rs"
  },
  "claim": "Consensus-visible rejection counts use complete authenticated history or return BlockNotHeld.",
  "adapter": "waiver",
  "status": "waived",
  "evidence": {
    "kind": "waiver",
    "ref": null,
    "counterexample": null,
    "detail": "explicit waiver"
  },
  "waiver": {
    "reason": "PR #299 records phase-1 implementation evidence. PR #311 will discharge the formal Rust-conformance claims.",
    "by": "maintainer",
    "at": "2026-08-22T03:12:00Z"
  },
  "verified_at": "2026-08-22T03:12:00Z"
}
```

---

## Earlier verifications of CLAIM-FINALITY-001

The tooling accepts one record for each claim identifier. The record below is the newest verification of `CLAIM-FINALITY-001`. These earlier records left this ledger on 2026-12-15 (pull request #1340). Git keeps their bytes in this file at commit `a1067ed47`:

- 2026-08-27, commit `c9aff7732`, status discharged: settled-effect probe batching (C2).
- 2026-11-25, commit `be4b3bec2`, status discharged: the base probe follows the merge base. Test: `merging::floor_fallback_spec::a_merge_re_based_on_the_floor_accounts_for_the_main_parents_work`.

---

## 2026-11-25 — CLAIM-FINALITY-001 (the name-seed scan follows the merge base)

- **Status:** discharged
- **Adapter:** agentic
- **Commit:** 1f1a21eac
- **Verified:** 2026-11-25T16:00:19Z

Claim:

> CLAIM-FINALITY-001 (docs/claims/settled-effect-probe-equivalence.md): `merge_name_seeds` walks the merge base, so when the base falls back to a floor outside the main parent's ancestry, a seed the floor already holds keeps its holder and no second deploy with that seed is applied.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-FINALITY-001",
  "artifact": {
    "path": "casper/src/rust/util/rholang/interpreter_util.rs",
    "commit": "1f1a21eac",
    "id": "casper-src-rust-util-rholang-interpreter-util-rs"
  },
  "claim": "CLAIM-FINALITY-001, name-seed half: merge_name_seeds takes the scope anchor, so the seeds held by the merge base include those of a floor the main parent's ancestry does not reach.",
  "adapter": "agentic",
  "status": "discharged",
  "evidence": {
    "kind": "test",
    "ref": "casper merging::floor_fallback_spec::a_merge_re_based_on_the_floor_keeps_the_floors_holder_of_a_name_seed",
    "counterexample": null,
    "detail": "X and Y share a name seed; X lands in the floor F and Y in a sibling S of F. Merging S as the main parent with a child of F re-bases on F. With the main parent as the scan base, the scan misses F's X, the merge applies Y on top of it, and the test fails; with the merge base, the merge keeps X as the seed's holder and drops Y, and the test passes. The settled-sig half is covered by a_merge_re_based_on_the_floor_accounts_for_the_main_parents_work."
  },
  "verified_at": "2026-11-25T16:00:19Z"
}
```


## Claim CLAIM-REPORT-CAPTURE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/util/rholang/interpreter_util.rs",
    "commit": "a1067ed47",
    "id": "casper-src-rust-util-rholang-interpreter-util-rs"
  },
  "claim": "CLAIM-REPORT-CAPTURE-001 (docs/claims/report-capture-replay-equivalence.md), validation part: replay_block uses the capturing replay only when report capture is on, keeps the same retry and verdict rules, and submits a captured report only when the computed post-state equals the post-state of the block.",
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
  "verification_id": "5802ecde-8a54-4239-b5df-00c59cab500a",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/interpreter_util.rs",
    "source_sha256": "b0266bdc65ef784fee998edcfc1d99c59c1beebc048b0b6ffa49a9798ef1c44e",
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
