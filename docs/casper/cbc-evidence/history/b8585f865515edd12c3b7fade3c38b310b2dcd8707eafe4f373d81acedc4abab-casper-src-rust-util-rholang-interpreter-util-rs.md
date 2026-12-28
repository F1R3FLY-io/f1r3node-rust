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
  "verification_id": "0a470150-a7f3-4f6a-800a-8ef4087c1525",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/interpreter_util.rs",
    "source_sha256": "b0266bdc65ef784fee998edcfc1d99c59c1beebc048b0b6ffa49a9798ef1c44e",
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
