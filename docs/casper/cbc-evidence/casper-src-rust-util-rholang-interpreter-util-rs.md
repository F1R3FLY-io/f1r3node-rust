# CbC Evidence: casper/src/rust/util/rholang/interpreter_util.rs

## PR299-REJECTION-COUNTS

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

## History of CLAIM-FINALITY-001

The first two records describe earlier revisions. The last record covers the name-seed scan.

### 2026-08-27 — CLAIM-FINALITY-001 (settled-effect probe batching)

- **Status:** discharged
- **Adapter:** agentic
- **Commit:** c9aff7732 (landed; review-remediation refinements follow on the same branch)
- **Verified:** 2026-08-27T23:01:30Z

Claim:

> CLAIM-FINALITY-001 (docs/claims/settled-effect-probe-equivalence.md): the merge's `sig_settled_in_base` and `sig_settled_in_floor` probes answer by membership in lazily built applied-sig sets whose construction is the reference walk batched (C2), so every probe verdict is unchanged.

```text
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-FINALITY-001",
  "artifact": {
    "path": "casper/src/rust/util/rholang/interpreter_util.rs",
    "commit": "c9aff7732",
    "id": "casper-src-rust-util-rholang-interpreter-util-rs"
  },
  "claim": "CLAIM-FINALITY-001: the settled-sig probe closures answer by membership in sets built by settled_sigs_of_lineage (one walk on first probe; floor probe = FloorSettledProbe with the reference loop's in-order per-floor short-circuit), preserving every reference verdict.",
  "adapter": "agentic",
  "status": "discharged",
  "evidence": {
    "kind": "test+mechanization",
    "ref": "casper::rust::finality::deploy_lifecycle::tests::batched_walk_matches_the_reference_walk_on_generated_lineages; formal/rocq/finalized_floor/theories/SettledEffectProbe.v (walk_collect_equiv for the base probe; walk_segment_composition for the per-floor form; floor_probe_matches_the_reference_floor_loop and floor_probe_short_circuit_skips_unavailable_later_floors pin the probe)",
    "counterexample": null,
    "detail": "Closure bodies changed from per-sig effect_in_state_of walks to set membership; bounds are byte-identical to the previous closures (floor_block_number - deploy_lifespan for the base; per-floor saturating bound for the floors). Laziness preserves no-probe-no-walk behavior. The settled-probe wrapper counters keep running and now time membership lookups - the before/after telemetry for issue #24. End-to-end acceptance per the claim's discharge plan item 4 (InvalidRejectedDeploy equality) rides the existing casper merge/validation suites plus the next soak preflight."
  },
  "verified_at": "2026-08-27T23:01:30Z"
}
```

---

### 2026-11-25 — CLAIM-FINALITY-001 (base probe follows the merge base)

- **Status:** discharged
- **Adapter:** agentic
- **Commit:** be4b3bec2
- **Verified:** 2026-11-25T01:23:39Z

Claim:

> CLAIM-FINALITY-001 (docs/claims/settled-effect-probe-equivalence.md): `sig_settled_in_base` and the name-seed scan walk the state lineage of the merge base, the block whose state the merge builds on, so a merge that falls back to the floor drops no work of the main parent's lineage without a rejection record.

```text
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-FINALITY-001",
  "artifact": {
    "path": "casper/src/rust/util/rholang/interpreter_util.rs",
    "commit": "be4b3bec2",
    "id": "casper-src-rust-util-rholang-interpreter-util-rs"
  },
  "claim": "CLAIM-FINALITY-001: sig_settled_in_base and merge_name_seeds take the scope anchor (the merge base), not the main parent, so the settled set describes the state the merge applies scope chains to.",
  "adapter": "agentic",
  "status": "discharged",
  "evidence": {
    "kind": "test",
    "ref": "casper merging::floor_fallback_spec::a_merge_re_based_on_the_floor_accounts_for_the_main_parents_work",
    "counterexample": null,
    "detail": "The test drives compute_parents_post_state with real blocks onto the floor fallback path. With the main parent as the probe base, deploys of the main parent's lineage above the floor reach neither the merged state nor a rejection record, and the test fails. With the merge base, each either reaches the state or is recorded, and the test passes. The reference walk and the batched set (C2) are unchanged; only the probe argument moved."
  },
  "verified_at": "2026-11-25T01:23:39Z"
}
```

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


## Claim CLAIM-CASPER-PARENT-CACHE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/util/rholang/interpreter_util.rs",
    "commit": "ab431e72c08e09ab6cd42b42844786feb9db4a4b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim_id": "CLAIM-CASPER-PARENT-CACHE-001",
  "claim": "Equal parent state cache keys preserve the main parent, the multiset of secondary hashes and the snapshot and buffer context.",
  "adapter": "rocq-tlc-rust",
  "status": "discharged",
  "evidence": {
    "kind": "proof-and-regression",
    "ref": "casper/tests/merging/floor_fallback_spec.rs",
    "counterexample": null,
    "detail": "A main-parent swap uses a separate entry and matches a fresh merge. A secondary swap returns a marker from the cached result. Evicting that entry made the marker assertion fail. TLC checked all 36 order pairs.",
    "red_exit": 101,
    "formal_red_exit": 12,
    "green_exit": 0,
    "formal_green_exit": 0,
    "invariant": "Inv_CacheMatchesFresh",
    "construction": "parent_state_key_sound",
    "construction_assumptions": 0
  },
  "previous_record": {
    "commit": "ab431e72c08e09ab6cd42b42844786feb9db4a4b",
    "sha256": "6b7a05b4e311cac8d0cd8559fde59be258abceea7ac5457907fe198f1e735af2"
  },
  "verified_at": "2026-12-16T04:00:35Z",
  "schema": "cbc-claim/v1",
  "verification_id": "d58586b1-4206-42fa-8dc7-e104552152c1",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/interpreter_util.rs",
    "source_sha256": "2ee139435bb7b08518ba7cb7bdcbb49576e82cef4e49034479e37e90f44793cc",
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
    "path": "casper/src/rust/util/rholang/interpreter_util.rs",
    "commit": "71934a68c8060d9605e9ad1c1259ace4604934d3",
    "commit_is_base": true,
    "working_tree": true,
    "id": "casper-src-rust-util-rholang-interpreter-util-rs"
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
  "verification_id": "46405549-8bca-4c32-8920-dcc8eaad5963",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/interpreter_util.rs",
    "source_sha256": "79811948eafab3b294250710ad25a274badc77cecc7060991cb52cac63257a05",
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
