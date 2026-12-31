# CbC evidence for scripts/ci/check-formal-invariants.sh

The node-observation records retain their original source digests and review decisions. The heartbeat CI record applies to the current source.

## Claim CLAIM-CASPER-NODE-OBSERVATION-001

This record retains the shared 001 and 002 acceptance at Git revision `c3e7854f3`.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-001",
  "artifact": {
    "path": "scripts/ci/check-formal-invariants.sh",
    "id": "scripts-ci-check-formal-invariants-sh",
    "commit": "78d696ea6780ca72105d9b35d2266b0329d777ed",
    "commit_is_base": true,
    "working_tree": true,
    "sha256": "5118a35df0edf44f881d17d567357f139635409e0598302a68f9e6af53ed48cc"
  },
  "claim": "docs/claims/casper-node-observation.md",
  "claim_ids": [
    "CLAIM-CASPER-NODE-OBSERVATION-001",
    "CLAIM-CASPER-NODE-OBSERVATION-002"
  ],
  "claim_digests": {
    "docs/claims/casper-node-observation.md": "b865e33216b210a8915662e6ebd4f91d2b397a68f8f4dcf31fcd306aa8ca6c38",
    "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822"
  },
  "adapter": null,
  "status": "discharged",
  "scope": "task-019-4-handoff-cycle-02",
  "evidence": {
    "kind": "tiered-evidence-accepted",
    "ref": "docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01/report.json",
    "sha256": "79361b7df306cde8f0b157d0749dd4b09e2a33b24dd9ad99710ff9d198ee43d2"
  },
  "tiers": {
    "refutation": "recorded",
    "construction": "recorded-partial",
    "binding": "recorded-partial"
  },
  "soak": "pending",
  "waiver": null,
  "verified_at": "2026-09-23T16:55:28Z",
  "previous_record": {
    "path": "docs/cbc-evidence/scripts-ci-check-formal-invariants-sh.md",
    "sha256": "811df6d38ce13c14349f19cad11b5f4bd25c198df096a5080d493a72c252bbc6",
    "commit": "03d7f1b27544b2c5a93b664d8684b24ea16cf3e9"
  },
  "accepted_claim_digests": {
    "docs/claims/casper-node-observation.md": "703418566c148f28a4d952e29e7dc135843242ea7fbb7e3fdc3111b6e4373274",
    "docs/claims/casper-node-authority-snapshot.md": "234b65b479864c0ce6b45c45f8c2f2c971d01e7639fc2343ad0256a3d728e723"
  },
  "acceptance": {
    "reviewer": "jltatbeach",
    "review_id": 5294038948,
    "url": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#pullrequestreview-5294038948",
    "revision": "4c0c0dbe7c8958debefdb02f2b21795786c45900",
    "submitted_at": "2026-09-23T16:55:28Z",
    "package": "docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01",
    "decisions": "A1, A2, A8, A10, B13 accepted as bounded by design; construction gaps A3, A4, A9, B9, B11, B12 and the A7 and B2 deadline parts accepted as recorded"
  }
}
```

## Claim CLAIM-CASPER-NODE-OBSERVATION-002

This record retains the shared 001 and 002 acceptance at Git revision `c3e7854f3`.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-002",
  "artifact": {
    "path": "scripts/ci/check-formal-invariants.sh",
    "id": "scripts-ci-check-formal-invariants-sh",
    "commit": "78d696ea6780ca72105d9b35d2266b0329d777ed",
    "commit_is_base": true,
    "working_tree": true,
    "sha256": "5118a35df0edf44f881d17d567357f139635409e0598302a68f9e6af53ed48cc"
  },
  "claim": "docs/claims/casper-node-observation.md",
  "claim_ids": [
    "CLAIM-CASPER-NODE-OBSERVATION-001",
    "CLAIM-CASPER-NODE-OBSERVATION-002"
  ],
  "claim_digests": {
    "docs/claims/casper-node-observation.md": "b865e33216b210a8915662e6ebd4f91d2b397a68f8f4dcf31fcd306aa8ca6c38",
    "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822"
  },
  "adapter": null,
  "status": "discharged",
  "scope": "task-019-4-handoff-cycle-02",
  "evidence": {
    "kind": "tiered-evidence-accepted",
    "ref": "docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01/report.json",
    "sha256": "79361b7df306cde8f0b157d0749dd4b09e2a33b24dd9ad99710ff9d198ee43d2"
  },
  "tiers": {
    "refutation": "recorded",
    "construction": "recorded-partial",
    "binding": "recorded-partial"
  },
  "soak": "pending",
  "waiver": null,
  "verified_at": "2026-09-23T16:55:28Z",
  "previous_record": {
    "path": "docs/cbc-evidence/scripts-ci-check-formal-invariants-sh.md",
    "sha256": "811df6d38ce13c14349f19cad11b5f4bd25c198df096a5080d493a72c252bbc6",
    "commit": "03d7f1b27544b2c5a93b664d8684b24ea16cf3e9"
  },
  "accepted_claim_digests": {
    "docs/claims/casper-node-observation.md": "703418566c148f28a4d952e29e7dc135843242ea7fbb7e3fdc3111b6e4373274",
    "docs/claims/casper-node-authority-snapshot.md": "234b65b479864c0ce6b45c45f8c2f2c971d01e7639fc2343ad0256a3d728e723"
  },
  "acceptance": {
    "reviewer": "jltatbeach",
    "review_id": 5294038948,
    "url": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#pullrequestreview-5294038948",
    "revision": "4c0c0dbe7c8958debefdb02f2b21795786c45900",
    "submitted_at": "2026-09-23T16:55:28Z",
    "package": "docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01",
    "decisions": "A1, A2, A8, A10, B13 accepted as bounded by design; construction gaps A3, A4, A9, B9, B11, B12 and the A7 and B2 deadline parts accepted as recorded"
  }
}
```

## Claim CLAIM-CASPER-NODE-OBSERVATION-003

This record retains the Batch B2 acceptance at Git revision `fc30018b8`.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-003",
  "artifact": {
    "path": "scripts/ci/check-formal-invariants.sh",
    "id": "scripts-ci-check-formal-invariants-sh",
    "commit": "d69e12151082d111f18c9e8f818ed7f3ba4f9377",
    "commit_is_base": true,
    "working_tree": true,
    "sha256": "d69aa2f8f72db96be2703f7ab8deb37c24ee0a96ee599c0d175c8bf22d1dda66",
    "accepted_sha256": "d69aa2f8f72db96be2703f7ab8deb37c24ee0a96ee599c0d175c8bf22d1dda66"
  },
  "claim": "docs/claims/casper-node-observation.md",
  "claim_ids": [
    "CLAIM-CASPER-NODE-OBSERVATION-001",
    "CLAIM-CASPER-NODE-OBSERVATION-002",
    "CLAIM-CASPER-NODE-OBSERVATION-003"
  ],
  "claim_digests": {
    "docs/claims/casper-node-observation.md": "b865e33216b210a8915662e6ebd4f91d2b397a68f8f4dcf31fcd306aa8ca6c38",
    "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
    "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081"
  },
  "adapter": null,
  "status": "discharged",
  "scope": "batch-b2-construction-01",
  "evidence": {
    "kind": "tiered-evidence-accepted",
    "ref": "docs/cbc-evidence/runs/casper-node-authority-b2-d69e12151-02/report.json",
    "sha256": "4a9a8d296e921baab5e006be3e6aa5eb0181af8515921aa49330bb3f9bb43bf5"
  },
  "tiers": {
    "refutation": "inherited-models-only",
    "construction": "recorded-partial",
    "binding": "recorded"
  },
  "soak": "pending",
  "waiver": null,
  "acceptance": {
    "claim_ids": [
      "CLAIM-CASPER-NODE-OBSERVATION-003"
    ],
    "reviewer": "jltatbeach",
    "review_id": 5294038948,
    "url": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#pullrequestreview-5294038948",
    "revision": "237e43d723b9867985cd47fdfe312fd8d06352e8",
    "verified_at": "2026-09-23T21:01:02Z",
    "review_edited_in_place": true,
    "package": "docs/cbc-evidence/runs/casper-node-authority-b2-d69e12151-02",
    "decisions": "C1, C13 accepted as bounded by design; construction gaps C2, C6, C10, C11, C14, C15 and the C4, C9, C12 remaining parts accepted as recorded; C7, C8 extension accepted",
    "artifact_sha256_at_acceptance": "d69aa2f8f72db96be2703f7ab8deb37c24ee0a96ee599c0d175c8bf22d1dda66",
    "claim_digests_at_acceptance": {
      "docs/claims/casper-node-observation.md": "b865e33216b210a8915662e6ebd4f91d2b397a68f8f4dcf31fcd306aa8ca6c38",
      "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
      "docs/claims/casper-node-authority-evaluation.md": "5956cff23feb6e32e175976019d4e483dc7755bc7a9040b6f2d35a0bebf758fe"
    }
  },
  "accepted_claim_digests": {
    "docs/claims/casper-node-observation.md": "b865e33216b210a8915662e6ebd4f91d2b397a68f8f4dcf31fcd306aa8ca6c38",
    "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
    "docs/claims/casper-node-authority-evaluation.md": "5956cff23feb6e32e175976019d4e483dc7755bc7a9040b6f2d35a0bebf758fe"
  },
  "previous_record": {
    "path": "docs/cbc-evidence/scripts-ci-check-formal-invariants-sh.md",
    "sha256": "a04073da177f2e6a78fa644712c1303cff5b42752a094440242a138472d3405b",
    "commit": "78d696ea6780ca72105d9b35d2266b0329d777ed"
  },
  "accepted_at": "2026-09-23T21:01:02Z",
  "acceptance_scope": "The acceptance of CLAIM-CASPER-NODE-OBSERVATION-003 applies at revision 237e43d723b9867985cd47fdfe312fd8d06352e8 and the accepted digest. The earlier acceptance of claims 001 and 002 at revision 4c0c0dbe7c8958debefdb02f2b21795786c45900 is retained in acceptances.",
  "verified_at": "2026-09-23T21:01:02Z",
  "acceptances": [
    {
      "reviewer": "jltatbeach",
      "review_id": 5294038948,
      "url": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#pullrequestreview-5294038948",
      "revision": "4c0c0dbe7c8958debefdb02f2b21795786c45900",
      "submitted_at": "2026-09-23T16:55:28Z",
      "package": "docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01",
      "decisions": "A1, A2, A8, A10, B13 accepted as bounded by design; construction gaps A3, A4, A9, B9, B11, B12 and the A7 and B2 deadline parts accepted as recorded",
      "claim_ids": [
        "CLAIM-CASPER-NODE-OBSERVATION-001",
        "CLAIM-CASPER-NODE-OBSERVATION-002"
      ],
      "artifact_sha256_at_acceptance": "5118a35df0edf44f881d17d567357f139635409e0598302a68f9e6af53ed48cc",
      "claim_digests_at_acceptance": {
        "docs/claims/casper-node-observation.md": "703418566c148f28a4d952e29e7dc135843242ea7fbb7e3fdc3111b6e4373274",
        "docs/claims/casper-node-authority-snapshot.md": "234b65b479864c0ce6b45c45f8c2f2c971d01e7639fc2343ad0256a3d728e723"
      },
      "verified_at": "2026-09-23T16:55:28Z"
    },
    {
      "claim_ids": [
        "CLAIM-CASPER-NODE-OBSERVATION-003"
      ],
      "reviewer": "jltatbeach",
      "review_id": 5294038948,
      "url": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#pullrequestreview-5294038948",
      "revision": "237e43d723b9867985cd47fdfe312fd8d06352e8",
      "verified_at": "2026-09-23T21:01:02Z",
      "review_edited_in_place": true,
      "package": "docs/cbc-evidence/runs/casper-node-authority-b2-d69e12151-02",
      "decisions": "C1, C13 accepted as bounded by design; construction gaps C2, C6, C10, C11, C14, C15 and the C4, C9, C12 remaining parts accepted as recorded; C7, C8 extension accepted",
      "artifact_sha256_at_acceptance": "d69aa2f8f72db96be2703f7ab8deb37c24ee0a96ee599c0d175c8bf22d1dda66",
      "claim_digests_at_acceptance": {
        "docs/claims/casper-node-observation.md": "b865e33216b210a8915662e6ebd4f91d2b397a68f8f4dcf31fcd306aa8ca6c38",
        "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
        "docs/claims/casper-node-authority-evaluation.md": "5956cff23feb6e32e175976019d4e483dc7755bc7a9040b6f2d35a0bebf758fe"
      }
    }
  ]
}
```

## Claim CLAIM-CASPER-NODE-OBSERVATION-005

This record retains the Batch E acceptance on dev at `3c6a46d2`. The maintainer accepted claim 005 in PR #447 on 2026-10-01.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-005",
  "artifact": {
    "path": "scripts/ci/check-formal-invariants.sh",
    "id": "scripts-ci-check-formal-invariants-sh",
    "commit": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "8cf26f199b4ac1970cb74a6bf8f5c803bba411a5662b06367db99651ca618213",
    "sha256_at_registration": "d69aa2f8f72db96be2703f7ab8deb37c24ee0a96ee599c0d175c8bf22d1dda66",
    "sha256_before_refresh": "d69aa2f8f72db96be2703f7ab8deb37c24ee0a96ee599c0d175c8bf22d1dda66",
    "sha256_before_verification_refresh": "8cf26f199b4ac1970cb74a6bf8f5c803bba411a5662b06367db99651ca618213"
  },
  "claim": "docs/claims/casper-node-display-projection.md",
  "claim_ids": [
    "CLAIM-CASPER-NODE-OBSERVATION-001",
    "CLAIM-CASPER-NODE-OBSERVATION-002",
    "CLAIM-CASPER-NODE-OBSERVATION-003",
    "CLAIM-CASPER-NODE-OBSERVATION-005"
  ],
  "claim_digests": {
    "docs/claims/casper-node-observation.md": "b865e33216b210a8915662e6ebd4f91d2b397a68f8f4dcf31fcd306aa8ca6c38",
    "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
    "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
    "docs/claims/casper-node-display-projection.md": "6310f626415a6ba2d1250e2d656fdcb576415c6153deda1a26da55c617b8faad"
  },
  "status": "discharged",
  "scope": "batch-e-acceptance-01",
  "previous_record": {
    "artifact": "scripts/ci/check-formal-invariants.sh",
    "path": "docs/cbc-evidence/scripts-ci-check-formal-invariants-sh.md",
    "sha256": "2d59a2499c3742b7f1e12d5853c6bb4a38c3bb8147935ff72e450e82c9f54ba5",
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
    "path": "docs/cbc-evidence/scripts-ci-check-formal-invariants-sh.md",
    "commit": "7b023678c8ab6e32fe8266624cf10e087ef89d57",
    "sha256": "99b68c3d313c9389c8152cc7945145d26aeb1d203299f99e0a68f2d5d29df984"
  },
  "claim_digests_before_refresh": {
    "docs/claims/casper-node-observation.md": "b865e33216b210a8915662e6ebd4f91d2b397a68f8f4dcf31fcd306aa8ca6c38",
    "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
    "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
    "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
  },
  "refreshed_at": "2026-10-01T01:06:08.639Z",
  "refresh_scope": "batch-e-final-source-evidence-renewal",
  "claim_digests_before_verification_refresh": {
    "docs/claims/casper-node-observation.md": "b865e33216b210a8915662e6ebd4f91d2b397a68f8f4dcf31fcd306aa8ca6c38",
    "docs/claims/casper-node-authority-snapshot.md": "741d16a73647f7107d44f7416dc1b878054ffbc4ae78136365b5fd536b271822",
    "docs/claims/casper-node-authority-evaluation.md": "15cc3c2951f8291b4670cf9554103755833777b857cd700feac1776d02924081",
    "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
  },
  "verification_refresh_record": {
    "path": "docs/cbc-evidence/scripts-ci-check-formal-invariants-sh.md",
    "commit": "c83b16f30b28fd9ef3fb7dcdccaa1ff4876cbd03",
    "sha256": "175f52478a274f8e0b46c342e85298a2dcb01946fbc58cde60a8ed40c4a12a6b"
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
}
```


## Claim CLAIM-HEARTBEAT-WAKE-CI-001

```json
{
  "artifact": {
    "path": "scripts/ci/check-formal-invariants.sh",
    "commit": "53177da44a9000c466ce75380daf5ea531a385e3",
    "id": "scripts-ci-check-formal-invariants-sh"
  },
  "claim": "docs/claims/heartbeat-wake-ci.md",
  "adapter": "manual",
  "status": "discharged",
  "scope": "heartbeat-rocq-registration-and-declaration-guard",
  "evidence": {
    "kind": "runner-delta-and-execution-binding",
    "ref": "docs/cbc-evidence/runs/heartbeat-wake-ci-rebind-20261130-01/report.json",
    "counterexample": null,
    "detail": "The current runner adds only the dag_insert registration. The heartbeat steps and the scan, build, and assumption functions are unchanged. The full Rocq runner at this digest passed locally and in CI run 46478665000 with 94 closed statements, which includes the seven HeartbeatWake theorems. The earlier record, with its declaration controls and 2026-11-27 review, is in the ledger history."
  },
  "waiver": null,
  "verified_at": "2026-11-30T18:31:15Z",
  "claim_id": "CLAIM-HEARTBEAT-WAKE-CI-001",
  "schema": "cbc-claim/v1",
  "verification_id": "42aa1476-491d-4c6e-983b-efc6987e7e5d",
  "inputs": {
    "artifact": "scripts/ci/check-formal-invariants.sh",
    "source_sha256": "66d1185babef35a8596cbb24fd7b9f9a0befe96de65494f122585c7e82901689",
    "claim": {
      "path": "docs/claims/heartbeat-wake-ci.md",
      "sha256": "f2243fdad69cce95f8e7dc9958bb20364ba8fa1eb693deed119c0e8a5d44b63f"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/heartbeat-wake-ci-rebind-20261130-01/report.json": "06be7a41c7a69453a76af1ca8e1a3802eb6e21e018405cc7b1d900105724b9a0"
  }
}
```


## Claim CLAIM-DAG-INSERT-PROOF-GATE-001

```json
{
  "artifact": {
    "path": "scripts/ci/check-formal-invariants.sh",
    "commit": "cf77d0ffb343d4f65e8a4b2d56edd683879ecf0e",
    "id": "scripts-ci-check-formal-invariants-sh",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "docs/claims/dag-insert-proof-gate.md",
  "adapter": "manual",
  "status": "discharged",
  "scope": "dag-insert-construction",
  "evidence": {
    "kind": "kernel-and-production-binding",
    "ref": "docs/cbc-evidence/runs/dag-insert-construction-20261128-01/report.json",
    "counterexample": null,
    "detail": "The complete Rocq runner kernel-checked the DAG insert module and verified the eight closed statements. The declaration scan rejected a prohibited declaration. The assumption audit rejected a theorem that relied on an open assumption."
  },
  "waiver": null,
  "verified_at": "2026-11-28T20:23:16Z",
  "claim_id": "CLAIM-DAG-INSERT-PROOF-GATE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "4b2c4c6c-3497-430b-9056-965ca22fc249",
  "inputs": {
    "artifact": "scripts/ci/check-formal-invariants.sh",
    "source_sha256": "66d1185babef35a8596cbb24fd7b9f9a0befe96de65494f122585c7e82901689",
    "claim": {
      "path": "docs/claims/dag-insert-proof-gate.md",
      "sha256": "52b080e6042f1fa03e0af3b3d24c84cdf3951c808af7afbbee4ec75a4e5aa8b9"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/dag-insert-construction-20261128-01/report.json": "279eb404ff72cce7e4a1f063d6a145f22cdeb360e64949994742f5f644463e86"
  }
}
```


## Claim CLAIM-REPORT-CAPTURE-REGISTRATION-001

```json
{
  "artifact": {
    "path": "scripts/ci/check-formal-invariants.sh",
    "commit": "71934a68c8060d9605e9ad1c1259ace4604934d3",
    "commit_is_base": true,
    "working_tree": true,
    "id": "scripts-ci-check-formal-invariants-sh"
  },
  "claim": "CLAIM-REPORT-CAPTURE-REGISTRATION-001 (docs/claims/report-capture-model-registration.md): the TLA+ gate runs the report capture model and its five negative controls in both tiers, the fixture checks both tiers, and the Rocq runner checks the source digest manifest, builds ReportCapture, and counts five closed theorems.",
  "adapter": "embedded",
  "status": "discharged",
  "evidence": {
    "kind": "gate-run",
    "ref": "docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256",
    "counterexample": null,
    "detail": "check-tla-invariants.sh --soak-pr passed 21 clean configurations and 112 negative controls with the report capture entries before the dev merge; the merge added the finalized_floor/MC_ParentStateCache branch next to the report capture branch. test-check-tla-invariants.sh passed. check-formal-invariants.sh --rocq passed with five closed ReportCapture theorems, and a scratch Admitted made it fail. The manifest check passed on the committed sources and failed after one added byte in Capture.v. The full gates after the merge and the manifest check run in the pull request CI. On 2026-12-21 the manifest was refreshed after a change of the area README, and its check passed. The gate scripts, the model, and the proof did not change. Maintainer acceptance is pending."
  },
  "waiver": null,
  "verified_at": "2026-12-21T09:06:36Z",
  "claim_id": "CLAIM-REPORT-CAPTURE-REGISTRATION-001",
  "schema": "cbc-claim/v1",
  "verification_id": "07e81f7a-b33e-42d3-b720-e1600ba86b98",
  "inputs": {
    "artifact": "scripts/ci/check-formal-invariants.sh",
    "source_sha256": "4c81c29d70ac8ef8942b0352e288ebbbbfd07f69b398bc50569a42ec5218dfa9",
    "claim": {
      "path": "docs/claims/report-capture-model-registration.md",
      "sha256": "eeddf73253533f3583aaa87aaebb302156e25170113a8793d2fbcbed740e56ff"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/report-capture-20261217-01/sources.sha256": "0dc0c6dd8ac837a30ce92e56768d9969182f28f5f84393f3af78736f1f1815f5"
  }
}
```
