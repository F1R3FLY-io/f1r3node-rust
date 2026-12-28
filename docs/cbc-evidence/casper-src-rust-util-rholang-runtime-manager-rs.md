# CbC evidence: replay diagnostics

Status: discharged. The named maintainer accepted this record at revision `68312594d` on 2026-10-01 (PR #441, comment 5936251202). The artifact bytes changed on 2026-10-02 through the dev merge `369dbfcc4` (`spawn_runtime` result type). The branch change is unchanged, and the acceptance stands for it.

The diagnostic timers must preserve replay results, cache decisions, semaphore ownership, mergeable-channel persistence, and typed errors.

The regression tests provide bounded evidence. No formal proof or waiver covers this change.

The earlier embedded verifier returned exit code 3 because Verus was unavailable. This refresh did not rerun formal verification.

A Rust proof specification and implementation connection remain necessary.

The [work log](../work-logs/task-soak-finalization-attribution-2026-09-17.md) records the test commands and verification limits.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "PR441-REPLAY-DIAGNOSTICS",
  "artifact": {
    "path": "casper/src/rust/util/rholang/runtime_manager.rs",
    "commit": "42b990dfde6c2dfe59f25a6463fd1709a741039e",
    "id": "casper-src-rust-util-rholang-runtime-manager-rs",
    "sha256": "dc895a96ad3e54d246749e3e1a8476e5ad15760233108577daa3e8a99f66ff9b",
    "working_tree": false,
    "commit_is_base": false,
    "accepted_revision": "68312594d6bb48ab6b57f95eb6e03bf7371eb818",
    "sha256_at_acceptance": "70e0c44b642b35aa0470a021a16bcda3f456ffeafecffd6bdebe627a272f7809"
  },
  "claim": "Diagnostic timers preserve replay results, cache decisions, semaphore ownership, mergeable-channel persistence, and typed errors.",
  "adapter": "embedded",
  "status": "discharged",
  "acceptance": {
    "accepted_by": "jltatbeach",
    "record": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/441#issuecomment-5936251202",
    "revision": "68312594d6bb48ab6b57f95eb6e03bf7371eb818",
    "reviewed_at": "2026-10-01T16:54:31Z",
    "statement": "I accept casper-src-rust-validate-rs (29dc4691…768) and casper-src-rust-util-rholang-runtime-manager-rs (70e0c44b…809) at 68312594d on the evidence in task-soak-finalization-attribution-2026-09-17.md."
  },
  "evidence": {
    "kind": "bounded-regression-tests",
    "ref": "docs/work-logs/task-soak-finalization-attribution-2026-09-17.md",
    "local_report": "target/soak-attribution-evidence/7f0ae8182-20260919-01/report.json",
    "local_report_sha256": "63f8934c369271eecf104438594a7b4484a10b55174306bc2a4fcbffa29e52d1",
    "counterexample": null,
    "detail": "Formal verification is unavailable. Regression tests do not discharge unrestricted semantic equivalence."
  },
  "waiver": null,
  "verified_at": "2026-10-02T14:33:57+00:00",
  "previous_record": {
    "path": "docs/cbc-evidence/casper-src-rust-util-rholang-runtime-manager-rs.md",
    "sha256": "4641696e0c186799ec8c4e41dbb1095c1649dfb6f7a83a6e61d78d3df5e06652",
    "status": "discharged",
    "artifact_sha256": "70e0c44b642b35aa0470a021a16bcda3f456ffeafecffd6bdebe627a272f7809"
  },
  "refresh": {
    "date": "2026-10-02",
    "reason": "The dev merge 369dbfcc4 changed spawn_runtime and spawn_replay_runtime to return Result<RhoRuntimeImpl, CasperError> and made mergeable_tags crate-private. The branch diagnostic timers are unchanged.",
    "delta_source": "dev fbeb927f8..369dbfcc4 (PR #469, PR #457)",
    "branch_bytes_unchanged": true,
    "evidence": {
      "cargo check --locked -p casper -p node --tests": "ok",
      "cargo test -p casper --test mod runtime_manager_test": "36 passed",
      "cargo test -p casper --test mod repeat_deploy": "24 passed",
      "cargo test -p casper --lib rust::util::rholang::runtime_manager::tests": "5 passed"
    },
    "acceptance_scope": "The acceptance of 2026-10-01 covers the branch change. The merged dev bytes are outside the branch scope and carry their own review in PR #469 and PR #457."
  }
}
```


## Claim CLAIM-CASPER-PARENT-CACHE-001

```json
{
  "artifact": {
    "path": "casper/src/rust/util/rholang/runtime_manager.rs",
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
    "sha256": "dd2c2f934de7c1fae19c7debc7e88eac919f862b8b79c0d7dc3a32c8464385bd"
  },
  "verified_at": "2026-12-16T04:00:35Z",
  "verification_id": "1ae37825-0a29-4b86-9c97-9be2933d33cd",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/runtime_manager.rs",
    "source_sha256": "e83d933df14f86a158dbb45c99f57e1edce84ecf6f90b99e247d20780d23dbfc",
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
    "commit": "71934a68c8060d9605e9ad1c1259ace4604934d3",
    "commit_is_base": true,
    "working_tree": true,
    "id": "casper-src-rust-util-rholang-runtime-manager-rs"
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
  "verification_id": "58b2a87a-db0c-4199-ab39-e8c23711d839",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/runtime_manager.rs",
    "source_sha256": "8610a1f50f5fbba6b9f5fefc99d022c0f89cdc7059e3ea81397c5f03a22bb944",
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

```json
{
  "artifact": {
    "path": "casper/src/rust/util/rholang/runtime_manager.rs",
    "commit": "557be439ff9ccdb5a4dd0750c849c49547d029e6",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "Equal parent state cache keys preserve the main parent, the multiset of secondary hashes and the snapshot and buffer context. Replay validates failed log boundaries before looking up the cache, whose input identity includes the processed failed deploy.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/failed-deploy-merge-accounting.md"
  },
  "verified_at": "2026-12-23T09:02:04Z",
  "claim_id": "FAILED-DEPLOY-ACCOUNTING",
  "schema": "cbc-claim/v1",
  "verification_id": "8168420c-d074-4a90-bd1c-71441ea2f7b8",
  "inputs": {
    "artifact": "casper/src/rust/util/rholang/runtime_manager.rs",
    "source_sha256": "262a209ef39fb6782327e4276d91d4127d3d874bfa160565a638d8ba5733706a",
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
