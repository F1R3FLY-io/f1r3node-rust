# CbC Evidence: casper/src/rust/merging/dag_merger.rs

- **Status:** waived
- **Adapter:** waiver
- **Commit:** fd72f2aae
- **Verified:** 2026-08-22T03:59:59Z

Claim:

> Every adjudication site uses complete authenticated counts and maximum member priority with deterministic equal-count ties.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "PR299-ADJUDICATION",
  "artifact": {
    "path": "casper/src/rust/merging/dag_merger.rs",
    "commit": "fd72f2aae",
    "id": "casper-src-rust-merging-dag-merger-rs"
  },
  "claim": "Every adjudication site uses complete authenticated counts and maximum member priority with deterministic equal-count ties.",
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
    "at": "2026-08-22T03:59:59Z"
  },
  "verified_at": "2026-08-22T03:59:59Z"
}
```

---

## 2026-11-25 — R-CREATOR (number-cell writes need their creator)

- **Status:** discharged
- **Adapter:** agentic
- **Commit:** b94b3cb40
- **Verified:** 2026-11-25T01:23:39Z

Claim:

> R-CREATOR (docs/casper/theory/merge-algebra/merge-algebra-specification.md): `split_unavailable_branch_consumes` rejects a chain that holds a value on a number cell it did not create when the base holds no value there and no surviving chain creates it, so no merge makes a number cell from nothing (S9, issue #1040).

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "R-CREATOR",
  "artifact": {
    "path": "casper/src/rust/merging/dag_merger.rs",
    "commit": "b94b3cb40",
    "id": "casper-src-rust-merging-dag-merger-rs"
  },
  "claim": "R-CREATOR: a chain's number-cell delta is applied only when the base holds the cell, the chain created it, or a surviving chain of the merge creates it; otherwise the chain is unavailable and rejected inside the retry loop.",
  "adapter": "agentic",
  "status": "discharged",
  "evidence": {
    "kind": "test",
    "ref": "casper merging::number_cell_creator_spec (a_write_to_a_number_cell_whose_creator_an_earlier_merge_rejected_is_rejected; a_write_to_a_number_cell_whose_creator_the_merge_keeps_is_kept)",
    "counterexample": null,
    "detail": "The first test fails when the check is disabled (the merge applies E); the second fails when the check ignores cells that surviving chains create (E is wrongly rejected). A 3-validator probe that reproduced the issue-1040 stall on dev (33 of 33 proposals failed on a number cell holding 2 values) shows 0 failed proposals with the check. Under capacity load at 4/s (two runs) and the CI-shaped test_load and capacity ramp, the check fired 0 times (dag.merge.rejected.number-cell-without-creator), so normal merges are unchanged. Inputs are the chains' recorded state changes and the base state, so the verdict is a pure function of the merge inputs (R-DET)."
  },
  "verified_at": "2026-11-25T01:23:39Z"
}
```

---

## 2026-11-25 — R-CREATOR (a creator and its users in one block)

- **Status:** discharged
- **Adapter:** agentic
- **Commit:** 24cde6d68
- **Verified:** 2026-11-25T16:00:19Z

Claim:

> R-CREATOR (docs/casper/theory/merge-algebra/merge-algebra-specification.md): a deploy that uses the value another deploy of its block left on a number cell the block's pre-state lacks is in that deploy's chain (`depends_within_block`, `block_index.rs`), so no merge keeps a write through a cell whose creator in the same block it rejects.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "R-CREATOR-SAME-BLOCK",
  "artifact": {
    "path": "casper/src/rust/merging/dag_merger.rs",
    "commit": "24cde6d68",
    "id": "casper-src-rust-merging-dag-merger-rs"
  },
  "claim": "R-CREATOR, same-block case: the creator of a number cell and the deploys of its block that use the cell's new value form one chain, so the merge keeps or rejects them together.",
  "adapter": "agentic",
  "status": "discharged",
  "evidence": {
    "kind": "test",
    "ref": "casper merging::number_cell_creator_spec::a_writer_in_the_creators_block_is_rejected_with_the_creator",
    "counterexample": null,
    "detail": "D creates a TreeHashMap node and E inserts through it in one block; a sibling block makes the merge reject D. With plain depends, D and E are separate chains, E counts as the node's creator, and the merge keeps E. With depends_within_block, D and E are one chain and the merge rejects both. A 3-validator probe of this shape on the same tree without the link failed 33 of 33 proposals with 'pre-state values; single-value invariant violated' after D's recovery, and failed none with it. The link adds only cells the block's pre-state lacks, so writers of existing cells such as the PoS vault stay independent; the full casper suite passes."
  },
  "verified_at": "2026-11-25T16:00:19Z"
}
```

---

## 2026-12-02 — MERGE-SAMPLE (merge sample line)

- **Status:** discharged
- **Adapter:** manual
- **Commit:** fdcf6cdb7
- **Verified:** 2026-12-02T02:07:32Z

Claim:

> MERGE-SAMPLE: when the f1r3fly.merge.sample target is enabled, each successful resolver pass in merge writes one line with n (user deploys in the resolver merge set), the scope anchor, the number of merged blocks, and the three stage times; the line does not change the merge result.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "MERGE-SAMPLE",
  "artifact": {
    "path": "casper/src/rust/merging/dag_merger.rs",
    "commit": "fdcf6cdb7",
    "id": "casper-src-rust-merging-dag-merger-rs"
  },
  "claim": "MERGE-SAMPLE: when the f1r3fly.merge.sample target is enabled, each successful resolver pass in merge writes one line with n (user deploys in the resolver merge set), the scope anchor, the number of merged blocks, and the three stage times; the line does not change the merge result.",
  "adapter": "manual",
  "status": "discharged",
  "evidence": {
    "kind": "test",
    "ref": "casper merging::merge_sample_spec (a_merge_writes_one_sample_with_the_user_deploys_it_resolves; each_resolver_pass_of_a_retried_merge_writes_its_own_sample)",
    "counterexample": null,
    "detail": "Two sibling blocks with 2 and 3 user deploys give one sample with n = 5 and two merged blocks. The R-CREATOR unavailable-creator merge gives one sample for each resolver pass, n = 1 and then n = 0. The count and the anchor encoding run only when the target is enabled. The sample reads the resolver result and changes no merge input: the merging integration specs (34) and merging unit tests (56) pass unchanged, including number_cell_creator_spec, which R-CREATOR and R-CREATOR-SAME-BLOCK cite."
  },
  "verified_at": "2026-12-02T02:07:32Z"
}
```


## Claim PR1515-REJECTED-ANCESTRY

```json
{
  "artifact": {
    "path": "casper/src/rust/merging/dag_merger.rs",
    "commit": "78c545b9062fd312fbe09b0946f880379b52c47d",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "In the Rust fixtures, the rejection probe preserves the ordered strict-ancestry result or first error. A shallow match after a miss adds at most six metadata reads for either parent order at depths 4, 32 and 99. Duplicate parent edges count against the probe budget before queue growth.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/rejected-ancestry.md",
    "detail": "The new test failed on the depth-first probe with 208 reads versus 7. The breadth-first probe and ordered fallback used 11 or 14 reads at each tested depth. The ordered result, missing-parent and duplicate-edge tests passed. This record covers only the Rust fixtures. It does not record maintainer acceptance."
  },
  "waiver": null,
  "verified_at": "2026-12-25T15:00:53Z",
  "claim_id": "PR1515-REJECTED-ANCESTRY",
  "schema": "cbc-claim/v1",
  "verification_id": "6c7d4e7a-264d-4cad-8a27-010c0cc35bd0",
  "inputs": {
    "artifact": "casper/src/rust/merging/dag_merger.rs",
    "source_sha256": "7b203d1914050fa8b2e6252b59ed7b44e61638f9d77d36b4fc5e62473328c946",
    "claim": {
      "path": "docs/claims/rejected-ancestry.md",
      "sha256": "8ba12680c65378c347ec824a7374df025645a3b10ba671562bb90ff5c90c6881"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/rejected-ancestry.md": "f662636c10350feb310f6853f15a1880622746570ad96a80d7e4d87208ea433c"
  }
}
```
