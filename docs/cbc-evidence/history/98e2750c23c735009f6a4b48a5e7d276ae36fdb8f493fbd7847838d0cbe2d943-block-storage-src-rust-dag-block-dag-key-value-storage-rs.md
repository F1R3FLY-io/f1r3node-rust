# CbC Evidence: block-storage/src/rust/dag/block_dag_key_value_storage.rs

This ledger uses named claims since the migration of 2026-11-25. Before the migration, it held one legacy record for `CLAIM-CASPER-NODE-OBSERVATION-002`, `-003`, and `-005`. A named maintainer accepted each claim separately: 002 at `4c0c0dbe7` and 003 at `237e43d72` (PR #447, review 5294038948), and 005 at `1a9839b0e` (PR #447, comment 5924422936).

The original bytes are in `history/66249e5087ae81aa66fd33ddcd02701e301d536a2148199192da00b58c72128b-block-storage-src-rust-dag-block-dag-key-value-storage-rs.md`. The run package `docs/cbc-evidence/runs/block-dag-storage-named-claims-20261125-01/report.json` gives the mapping.

The file changed after each acceptance. The records for 002, 003, and 005 therefore have the status `pending` until a maintainer accepts them for the current bytes. Each of these records cites its own acceptance in its `acceptance` field, and keeps the original combined record in its `historical` field.

[PR #1149](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1149) added a finalization snapshot lock and a finalized-height accessor: `finalization_snapshot_lock`, `get_representation_after_finalization`, and `last_finalized_height`. `record_directly_finalized` holds the read side of the lock until its effect returns, so a recovery snapshot reads the DAG after an in-flight finalization is visible. The records for 002, 003, and 005 bind source `cd61784b203b00fd1cf902b2329ab02ac5dc46dfb4865914330aa64ebd31274c` and cite `runs/observer-report-recovery-20261125-01/report.json`. The regression `recovery_snapshot_waits_for_in_flight_finalization` passes on that source. Claim acceptance for these bytes remains pending.


## Claim CLAIM-DAG-INSERT-BATCH-001

```json
{
  "artifact": {
    "path": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
    "commit": "53177da44a9000c466ce75380daf5ea531a385e3",
    "id": "block-storage-src-rust-dag-block-dag-key-value-storage-rs"
  },
  "claim": "docs/claims/dag-insert-batched-writes.md",
  "adapter": "manual",
  "status": "discharged",
  "scope": "dag-insert-lock-scope",
  "evidence": {
    "kind": "production-binding",
    "ref": "docs/cbc-evidence/runs/dag-insert-lock-scope-20261130-01/report.json",
    "counterexample": null,
    "detail": "The insert now takes the carrier guard only for blocks with deploys, and releases the guards before the timing warnings and, without persistence, before the in-memory publication. The Rocq model, TLA+ model, and test sources are unchanged, so the prior construction run still applies to them. The full block-storage release suite passed on the changed source, including the per-item history trace and the LMDB rollback regression."
  },
  "waiver": null,
  "verified_at": "2026-11-30T18:29:45Z",
  "claim_id": "CLAIM-DAG-INSERT-BATCH-001",
  "schema": "cbc-claim/v1",
  "verification_id": "788e3744-d5f8-4052-823c-17f47af7e389",
  "inputs": {
    "artifact": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
    "source_sha256": "b663f16213fa8c5653c915b8adb21eac5b5b44755329b1145b3e40780a022b52",
    "claim": {
      "path": "docs/claims/dag-insert-batched-writes.md",
      "sha256": "37c31fcb06eb770f16decdbbea04f97b8bf81540281f25b8093a0cca83ab9e0d"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/dag-insert-lock-scope-20261130-01/report.json": "808a1194493193a0c628c5991082250050b961f317481532bed401838b33c75a"
  }
}
```


## Claim CLAIM-CASPER-NODE-OBSERVATION-002

```json
{
  "artifact": {
    "path": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
    "commit": "6e71b61712e95f9558dd9af0a30f32369bf4f8c0",
    "id": "block-storage-src-rust-dag-block-dag-key-value-storage-rs"
  },
  "claim": "docs/claims/casper-node-authority-snapshot.md",
  "adapter": null,
  "status": "pending",
  "scope": "awaiting-maintainer-acceptance",
  "evidence": {
    "kind": "binding-tests-supporting",
    "ref": "docs/cbc-evidence/runs/observer-report-recovery-20261125-01/report.json",
    "counterexample": null,
    "detail": "A maintainer accepted this claim at revision 4c0c0dbe7. The file changed after that acceptance. The finalization snapshot-ordering regression in this run passes on the current bytes. The node observation binding tests remain the supporting evidence for the authority paths. The claim waits for a new acceptance."
  },
  "waiver": null,
  "verified_at": "2026-11-28T03:14:33Z",
  "acceptance": {
    "accepted_by": "jltatbeach",
    "accepted_at": "2026-09-23T16:55:28Z",
    "revision": "4c0c0dbe7c8958debefdb02f2b21795786c45900",
    "record": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#pullrequestreview-5294038948",
    "package": "docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01",
    "source": "docs/claims/casper-node-authority-snapshot.md"
  },
  "historical": {
    "artifact": {
      "path": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
      "id": "block-storage-src-rust-dag-block-dag-key-value-storage-rs",
      "commit": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f",
      "commit_is_base": true,
      "working_tree": false,
      "sha256": "8d74386319993358bccd1a2674f970c0c49c2187614fd60f19733f1619638ab2",
      "sha256_at_registration": "9296a9f4e27c6ec0939fe90071985d2d7778705945096bf0345f1c09899ed966",
      "sha256_before_refresh": "9296a9f4e27c6ec0939fe90071985d2d7778705945096bf0345f1c09899ed966",
      "sha256_before_verification_refresh": "8d74386319993358bccd1a2674f970c0c49c2187614fd60f19733f1619638ab2"
    },
    "claim": "docs/claims/casper-node-display-projection.md",
    "claim_ids": [
      "CLAIM-CASPER-NODE-OBSERVATION-002",
      "CLAIM-CASPER-NODE-OBSERVATION-003",
      "CLAIM-CASPER-NODE-OBSERVATION-005"
    ],
    "claim_digests": {
      "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
      "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
      "docs/claims/casper-node-display-projection.md": "6310f626415a6ba2d1250e2d656fdcb576415c6153deda1a26da55c617b8faad"
    },
    "status": "discharged",
    "scope": "batch-e-acceptance-01",
    "previous_record": {
      "artifact": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
      "path": "docs/cbc-evidence/block-storage-src-rust-dag-block-dag-key-value-storage-rs.md",
      "sha256": "fc02b9a019f31c04bd77045040fcb0ccbcf7640c26585ca6ce89a86676029dce",
      "commit": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f"
    },
    "evidence": {
      "kind": "tiered-evidence-accepted",
      "ref": "docs/cbc-evidence/runs/casper-node-display-projection-batch-e-01/report.json",
      "sha256": "52f766491135dcf59b72d935e8ef697251fba1cebbe2a5d3f11ae5d47f87393a"
    },
    "tiers": {
      "refutation": "recorded",
      "construction": "recorded-partial",
      "binding": "recorded"
    },
    "soak": "pending",
    "waiver": null,
    "verified_at": "2026-10-01T03:59:08+00:00",
    "previous_refresh_record": {
      "path": "docs/cbc-evidence/block-storage-src-rust-dag-block-dag-key-value-storage-rs.md",
      "commit": "7b023678c8ab6e32fe8266624cf10e087ef89d57",
      "sha256": "91df4bc20cc2a38cc11e08d515fea9b70c88e8b041992da77188528e1770d256"
    },
    "claim_digests_before_refresh": {
      "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
      "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
      "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
    },
    "refreshed_at": "2026-10-01T01:06:08.639Z",
    "refresh_scope": "batch-e-final-source-evidence-renewal",
    "claim_digests_before_verification_refresh": {
      "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
      "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
      "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
    },
    "verification_refresh_record": {
      "path": "docs/cbc-evidence/block-storage-src-rust-dag-block-dag-key-value-storage-rs.md",
      "commit": "c83b16f30b28fd9ef3fb7dcdccaa1ff4876cbd03",
      "sha256": "413b9ddeec57072ef4f474f83bd98b5bc22389e94a6b6a6beb239ceee182392c"
    },
    "verification_observation": {
      "scope": "batch-e-final-source-verification-20261001-01",
      "refutation": "bounded-models-passed",
      "construction": "scoped-integer-proofs-passed-with-declared-gaps",
      "binding": "named-source-tests-passed-not-refinement",
      "adapter_discharge": false
    },
    "acceptance": {
      "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-005",
      "accepted_by": "jltatbeach",
      "record": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#issuecomment-5924422936",
      "revision": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f",
      "reviewed_at": "2026-10-01T03:56:25Z"
    }
  },
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-002",
  "schema": "cbc-claim/v1",
  "verification_id": "e4cbb139-939c-4791-8af3-3df82327fcc6",
  "inputs": {
    "artifact": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
    "source_sha256": "cd61784b203b00fd1cf902b2329ab02ac5dc46dfb4865914330aa64ebd31274c",
    "claim": {
      "path": "docs/claims/casper-node-authority-snapshot.md",
      "sha256": "fccdbb13c9e437d577764db7306db43ee8f4b5bdffbab9d2580e2baf2a8be8d1"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/observer-report-recovery-20261125-01/report.json": "de3d0e11d1bf16d47a36dcdbede273e3602c7db689d3b8466a0740ce375a1b5f"
  }
}
```


## Claim CLAIM-CASPER-NODE-OBSERVATION-003

```json
{
  "artifact": {
    "path": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
    "commit": "6e71b61712e95f9558dd9af0a30f32369bf4f8c0",
    "id": "block-storage-src-rust-dag-block-dag-key-value-storage-rs"
  },
  "claim": "docs/claims/casper-node-authority-evaluation.md",
  "adapter": null,
  "status": "pending",
  "scope": "awaiting-maintainer-acceptance",
  "evidence": {
    "kind": "binding-tests-supporting",
    "ref": "docs/cbc-evidence/runs/observer-report-recovery-20261125-01/report.json",
    "counterexample": null,
    "detail": "A maintainer accepted this claim at revision 237e43d72. The file changed after that acceptance. The finalization snapshot-ordering regression in this run passes on the current bytes. The node observation binding tests remain the supporting evidence for the evaluation paths. The claim waits for a new acceptance."
  },
  "waiver": null,
  "verified_at": "2026-11-28T03:14:33Z",
  "acceptance": {
    "accepted_by": "jltatbeach",
    "accepted_at": "2026-09-23T21:01:02Z",
    "revision": "237e43d723b9867985cd47fdfe312fd8d06352e8",
    "record": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#pullrequestreview-5294038948",
    "package": "docs/cbc-evidence/runs/casper-node-authority-b2-d69e12151-02",
    "source": "docs/claims/casper-node-authority-evaluation.md"
  },
  "historical": {
    "artifact": {
      "path": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
      "id": "block-storage-src-rust-dag-block-dag-key-value-storage-rs",
      "commit": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f",
      "commit_is_base": true,
      "working_tree": false,
      "sha256": "8d74386319993358bccd1a2674f970c0c49c2187614fd60f19733f1619638ab2",
      "sha256_at_registration": "9296a9f4e27c6ec0939fe90071985d2d7778705945096bf0345f1c09899ed966",
      "sha256_before_refresh": "9296a9f4e27c6ec0939fe90071985d2d7778705945096bf0345f1c09899ed966",
      "sha256_before_verification_refresh": "8d74386319993358bccd1a2674f970c0c49c2187614fd60f19733f1619638ab2"
    },
    "claim": "docs/claims/casper-node-display-projection.md",
    "claim_ids": [
      "CLAIM-CASPER-NODE-OBSERVATION-002",
      "CLAIM-CASPER-NODE-OBSERVATION-003",
      "CLAIM-CASPER-NODE-OBSERVATION-005"
    ],
    "claim_digests": {
      "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
      "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
      "docs/claims/casper-node-display-projection.md": "6310f626415a6ba2d1250e2d656fdcb576415c6153deda1a26da55c617b8faad"
    },
    "status": "discharged",
    "scope": "batch-e-acceptance-01",
    "previous_record": {
      "artifact": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
      "path": "docs/cbc-evidence/block-storage-src-rust-dag-block-dag-key-value-storage-rs.md",
      "sha256": "fc02b9a019f31c04bd77045040fcb0ccbcf7640c26585ca6ce89a86676029dce",
      "commit": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f"
    },
    "evidence": {
      "kind": "tiered-evidence-accepted",
      "ref": "docs/cbc-evidence/runs/casper-node-display-projection-batch-e-01/report.json",
      "sha256": "52f766491135dcf59b72d935e8ef697251fba1cebbe2a5d3f11ae5d47f87393a"
    },
    "tiers": {
      "refutation": "recorded",
      "construction": "recorded-partial",
      "binding": "recorded"
    },
    "soak": "pending",
    "waiver": null,
    "verified_at": "2026-10-01T03:59:08+00:00",
    "previous_refresh_record": {
      "path": "docs/cbc-evidence/block-storage-src-rust-dag-block-dag-key-value-storage-rs.md",
      "commit": "7b023678c8ab6e32fe8266624cf10e087ef89d57",
      "sha256": "91df4bc20cc2a38cc11e08d515fea9b70c88e8b041992da77188528e1770d256"
    },
    "claim_digests_before_refresh": {
      "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
      "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
      "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
    },
    "refreshed_at": "2026-10-01T01:06:08.639Z",
    "refresh_scope": "batch-e-final-source-evidence-renewal",
    "claim_digests_before_verification_refresh": {
      "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
      "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
      "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
    },
    "verification_refresh_record": {
      "path": "docs/cbc-evidence/block-storage-src-rust-dag-block-dag-key-value-storage-rs.md",
      "commit": "c83b16f30b28fd9ef3fb7dcdccaa1ff4876cbd03",
      "sha256": "413b9ddeec57072ef4f474f83bd98b5bc22389e94a6b6a6beb239ceee182392c"
    },
    "verification_observation": {
      "scope": "batch-e-final-source-verification-20261001-01",
      "refutation": "bounded-models-passed",
      "construction": "scoped-integer-proofs-passed-with-declared-gaps",
      "binding": "named-source-tests-passed-not-refinement",
      "adapter_discharge": false
    },
    "acceptance": {
      "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-005",
      "accepted_by": "jltatbeach",
      "record": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#issuecomment-5924422936",
      "revision": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f",
      "reviewed_at": "2026-10-01T03:56:25Z"
    }
  },
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-003",
  "schema": "cbc-claim/v1",
  "verification_id": "c4bc602a-a7fc-4ba4-8866-07bdaaeca021",
  "inputs": {
    "artifact": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
    "source_sha256": "cd61784b203b00fd1cf902b2329ab02ac5dc46dfb4865914330aa64ebd31274c",
    "claim": {
      "path": "docs/claims/casper-node-authority-evaluation.md",
      "sha256": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/observer-report-recovery-20261125-01/report.json": "de3d0e11d1bf16d47a36dcdbede273e3602c7db689d3b8466a0740ce375a1b5f"
  }
}
```


## Claim CLAIM-CASPER-NODE-OBSERVATION-005

```json
{
  "artifact": {
    "path": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
    "commit": "6e71b61712e95f9558dd9af0a30f32369bf4f8c0",
    "id": "block-storage-src-rust-dag-block-dag-key-value-storage-rs"
  },
  "claim": "docs/claims/casper-node-display-projection.md",
  "adapter": null,
  "status": "pending",
  "scope": "awaiting-maintainer-acceptance",
  "evidence": {
    "kind": "binding-tests-supporting",
    "ref": "docs/cbc-evidence/runs/observer-report-recovery-20261125-01/report.json",
    "counterexample": null,
    "detail": "A maintainer accepted this claim at revision 1a9839b0e. The file changed after that acceptance. The finalization snapshot-ordering regression in this run covers the changed synchronization: a recovery snapshot reads the DAG after an in-flight finalization is visible. The claim waits for a new acceptance."
  },
  "waiver": null,
  "verified_at": "2026-11-28T03:14:33Z",
  "acceptance": {
    "accepted_by": "jltatbeach",
    "accepted_at": "2026-10-01T03:56:25Z",
    "revision": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f",
    "record": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#issuecomment-5924422936",
    "source": "the acceptance field of the original record"
  },
  "historical": {
    "artifact": {
      "path": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
      "id": "block-storage-src-rust-dag-block-dag-key-value-storage-rs",
      "commit": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f",
      "commit_is_base": true,
      "working_tree": false,
      "sha256": "8d74386319993358bccd1a2674f970c0c49c2187614fd60f19733f1619638ab2",
      "sha256_at_registration": "9296a9f4e27c6ec0939fe90071985d2d7778705945096bf0345f1c09899ed966",
      "sha256_before_refresh": "9296a9f4e27c6ec0939fe90071985d2d7778705945096bf0345f1c09899ed966",
      "sha256_before_verification_refresh": "8d74386319993358bccd1a2674f970c0c49c2187614fd60f19733f1619638ab2"
    },
    "claim": "docs/claims/casper-node-display-projection.md",
    "claim_ids": [
      "CLAIM-CASPER-NODE-OBSERVATION-002",
      "CLAIM-CASPER-NODE-OBSERVATION-003",
      "CLAIM-CASPER-NODE-OBSERVATION-005"
    ],
    "claim_digests": {
      "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
      "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
      "docs/claims/casper-node-display-projection.md": "6310f626415a6ba2d1250e2d656fdcb576415c6153deda1a26da55c617b8faad"
    },
    "status": "discharged",
    "scope": "batch-e-acceptance-01",
    "previous_record": {
      "artifact": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
      "path": "docs/cbc-evidence/block-storage-src-rust-dag-block-dag-key-value-storage-rs.md",
      "sha256": "fc02b9a019f31c04bd77045040fcb0ccbcf7640c26585ca6ce89a86676029dce",
      "commit": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f"
    },
    "evidence": {
      "kind": "tiered-evidence-accepted",
      "ref": "docs/cbc-evidence/runs/casper-node-display-projection-batch-e-01/report.json",
      "sha256": "52f766491135dcf59b72d935e8ef697251fba1cebbe2a5d3f11ae5d47f87393a"
    },
    "tiers": {
      "refutation": "recorded",
      "construction": "recorded-partial",
      "binding": "recorded"
    },
    "soak": "pending",
    "waiver": null,
    "verified_at": "2026-10-01T03:59:08+00:00",
    "previous_refresh_record": {
      "path": "docs/cbc-evidence/block-storage-src-rust-dag-block-dag-key-value-storage-rs.md",
      "commit": "7b023678c8ab6e32fe8266624cf10e087ef89d57",
      "sha256": "91df4bc20cc2a38cc11e08d515fea9b70c88e8b041992da77188528e1770d256"
    },
    "claim_digests_before_refresh": {
      "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
      "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
      "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
    },
    "refreshed_at": "2026-10-01T01:06:08.639Z",
    "refresh_scope": "batch-e-final-source-evidence-renewal",
    "claim_digests_before_verification_refresh": {
      "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
      "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
      "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
    },
    "verification_refresh_record": {
      "path": "docs/cbc-evidence/block-storage-src-rust-dag-block-dag-key-value-storage-rs.md",
      "commit": "c83b16f30b28fd9ef3fb7dcdccaa1ff4876cbd03",
      "sha256": "413b9ddeec57072ef4f474f83bd98b5bc22389e94a6b6a6beb239ceee182392c"
    },
    "verification_observation": {
      "scope": "batch-e-final-source-verification-20261001-01",
      "refutation": "bounded-models-passed",
      "construction": "scoped-integer-proofs-passed-with-declared-gaps",
      "binding": "named-source-tests-passed-not-refinement",
      "adapter_discharge": false
    },
    "acceptance": {
      "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-005",
      "accepted_by": "jltatbeach",
      "record": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#issuecomment-5924422936",
      "revision": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f",
      "reviewed_at": "2026-10-01T03:56:25Z"
    }
  },
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-005",
  "schema": "cbc-claim/v1",
  "verification_id": "070e2256-7bce-4113-aaab-07af6b644819",
  "inputs": {
    "artifact": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
    "source_sha256": "cd61784b203b00fd1cf902b2329ab02ac5dc46dfb4865914330aa64ebd31274c",
    "claim": {
      "path": "docs/claims/casper-node-display-projection.md",
      "sha256": "fc708010cdb35534168ba72b63ee5fd9c0f83b319694255bc89d8d5b114bc459"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/observer-report-recovery-20261125-01/report.json": "de3d0e11d1bf16d47a36dcdbede273e3602c7db689d3b8466a0740ce375a1b5f"
  }
}
```


## Claim CLAIM-FINALITY-002

```json
{
  "artifact": {
    "path": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
    "commit": "75886902ee5865a140422d8f0ccf8d6a67432ca6",
    "id": "block-storage-src-rust-dag-block-dag-key-value-storage-rs"
  },
  "claim": "docs/claims/repeat-deploy-carrier-index-equivalence.md",
  "adapter": "manual",
  "status": "pending",
  "scope": "dag-insert-construction",
  "evidence": {
    "kind": "kernel-and-production-binding",
    "ref": "docs/cbc-evidence/runs/dag-insert-construction-20261128-01/report.json",
    "counterexample": null,
    "detail": "Closed Rocq proofs cover insert-side carrier completeness and uniqueness from states that satisfy those properties. The full claim requires typed verdict equivalence over unavailable history and qualifying soak evidence."
  },
  "waiver": null,
  "verified_at": "2026-11-28T20:23:16Z",
  "claim_id": "CLAIM-FINALITY-002",
  "schema": "cbc-claim/v1",
  "verification_id": "a14ab369-4051-41d5-b479-17bf7a8e6ab8",
  "inputs": {
    "artifact": "block-storage/src/rust/dag/block_dag_key_value_storage.rs",
    "source_sha256": "0acd4bcf90630c87b5b6a3e09cc70cf0b6e9765c6b4cce37f7e321243babcf8b",
    "claim": {
      "path": "docs/claims/repeat-deploy-carrier-index-equivalence.md",
      "sha256": "e00ffbfe2950a31eeb8b41daff1727a2d9c2dba166071ed3a7aec6b820d2f189"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/dag-insert-construction-20261128-01/report.json": "279eb404ff72cce7e4a1f063d6a145f22cdeb360e64949994742f5f644463e86"
  }
}
```
