# CbC Evidence: scripts/ci/check-tla-invariants.sh

The refreshed record covers node observation model registration. Named maintainer acceptance remains pending.

The gate retains its separate `CLAIM-CASPER-SOAK-001` obligations. Its prior discharge applies to the source bytes in the previous record.
The prior harness evidence remains recorded below. This package does not automatically extend that discharge to changed source bytes.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-001",
  "artifact": {
    "path": "scripts/ci/check-tla-invariants.sh",
    "id": "scripts-ci-check-tla-invariants-sh",
    "commit": "4aa93d11cf7a4c318074975dd4266208575c8aca",
    "commit_is_base": true,
    "working_tree": true,
    "sha256": "a12e47c0c9d4bb6c488dadc55baa77e3e5c108f32d2df3e888bc641a25dc442e"
  },
  "claim": "docs/claims/casper-node-observation.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-001",
    "CLAIM-CASPER-NODE-OBSERVATION-001",
    "CLAIM-CASPER-NODE-OBSERVATION-002"
  ],
  "claim_digests": {
    "docs/claims/casper-node-observation.md": "b6552635d07fae63ac49c0d63cb670b35e6de045e20551deced1ac7f327275d8",
    "docs/claims/casper-node-authority-snapshot.md": "c2bd97d63c74e4fad19a8817a21e044fc358957623c3e8968c3f8535b60964c6",
    "docs/claims/casper-soak-harness.md": "b6d4f83f958af79037c9b938edd52f0a91ef6f4e8858d6a85a2e4aa8b6346faf"
  },
  "adapter": null,
  "status": "pending",
  "scope": "node-observation-model-registration",
  "evidence": {
    "kind": "bounded-models-and-gate-regression-awaiting-acceptance",
    "ref": "docs/cbc-evidence/runs/casper-node-claim-gate-4aa93d11c-03/report.json",
    "sha256": "dc7acd04b4da21aaac99b8a19d0bd56193a85a24a914e9bb09f0334892c6300c"
  },
  "previous_record": {
    "commit": "4aa93d11cf7a4c318074975dd4266208575c8aca",
    "path": "docs/casper/cbc-evidence/scripts-ci-check-tla-invariants-sh.md",
    "sha256": "519c3c3b0e2bb8dd546538b4fa4c4f6399ceda1c51d0e9e7c39377ffb75bcadc"
  },
  "tiers": {
    "refutation": "pending",
    "construction": "pending",
    "binding": "pending"
  },
  "waiver": null,
  "verified_at": null,
  "prior_harness_evidence": {
    "scope": "bounded-harness-only",
    "status": "discharged",
    "evidence": {
      "kind": "hosted-source-bound-workflow-renewal",
      "ref": "docs/casper/cbc-evidence/runs/casper-formal-gate-renewal-20260919-01/report.json",
      "sha256": "a7397d9c2fa35436452872d3112bdaae755bc0de0f947955e847d1bf9e4b8831"
    },
    "tiers": {
      "refutation": "bounded-safety-pass",
      "construction": "not-applicable",
      "binding": "passed"
    },
    "phase_status": {
      "pre_pr216_merge": "discharged",
      "post_pr216_merge": "blocked"
    },
    "verified_at": "2026-09-19T22:43:31Z",
    "previous_ledger": {
      "path": "docs/casper/cbc-evidence/runs/casper-formal-gate-renewal-20260919-01/previous-metadata.tar.gz",
      "sha256": "855516a6685384190c8a4f427ff547fc2c8a0f2b6d894849d26dea9fde91b6d9",
      "member": "prior/ledgers/scripts-ci-check-tla-invariants-sh.md",
      "member_sha256": "53d6a6e981a22618e072840cee7af91a33acb3d872c55ac1d29b3d232f9f29cd"
    },
    "review_candidate": "docs/casper/cbc-evidence/runs/casper-driver-rebind-20260918-01/candidate-ledgers/scripts-ci-check-tla-invariants-sh.md"
  },
  "previous_working_tree_record": {
    "archive": "target/task-019-4-rust-verification/previous-metadata.tar.gz",
    "archive_sha256": "b595d2a87fc11dadec09f4d8ac50cc09a977ffc537b945edf06900c742e2243d",
    "member": "docs/casper/cbc-evidence/scripts-ci-check-tla-invariants-sh.md",
    "sha256": "4f00bf92dc209855ab2a55e880742a51ac07d967e48530317ee370e459e35d14"
  }
}
```

## Claim CLAIM-CASPER-NODE-OBSERVATION-005

This record moved from `docs/cbc-evidence/scripts-ci-check-tla-invariants-sh.md` during the EPIC-026 R8 migration. The original bytes are Git blob `c4a7284a05682aedf155d606f23bd5dd5e1ae1d1` at `docs/cbc-evidence/scripts-ci-check-tla-invariants-sh.md` in commit `a59d92667685e3d655f269afd6a010df2fb720a9`.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-005",
  "artifact": {
    "path": "scripts/ci/check-tla-invariants.sh",
    "id": "scripts-ci-check-tla-invariants-sh",
    "commit": "1a9839b0e52e494e20ab13c0a79a55bd2164e34f",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "e66529c2356c4cbca0f10da9b3e72495450178f99f5c45699f7750a1083bf0b6",
    "sha256_at_registration": "ca116baad47417a16dc7ad4f60cacf18cdb54fb5e7916bbb174965459632a3ed",
    "sha256_before_refresh": "ca116baad47417a16dc7ad4f60cacf18cdb54fb5e7916bbb174965459632a3ed",
    "sha256_before_verification_refresh": "e66529c2356c4cbca0f10da9b3e72495450178f99f5c45699f7750a1083bf0b6"
  },
  "claim": "docs/claims/casper-node-display-projection.md",
  "claim_ids": [
    "CLAIM-SOAK-GATE-001",
    "CLAIM-CASPER-NODE-OBSERVATION-005"
  ],
  "claim_digests": {
    "docs/claims/casper-node-display-projection.md": "6310f626415a6ba2d1250e2d656fdcb576415c6153deda1a26da55c617b8faad"
  },
  "status": "discharged",
  "scope": "batch-e-acceptance-01",
  "previous_record": {
    "artifact": "scripts/ci/check-tla-invariants.sh",
    "path": "docs/cbc-evidence/scripts-ci-check-tla-invariants-sh.md",
    "sha256": "48ab8170ab49c620e1eb01d1b587a28138238736e1921a195c0503f570204cd7",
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
    "path": "docs/cbc-evidence/scripts-ci-check-tla-invariants-sh.md",
    "commit": "7b023678c8ab6e32fe8266624cf10e087ef89d57",
    "sha256": "c20e890a0430bad7e0ab6d70065368c54e11e8e2d3cd67902bf5d573a995cd41"
  },
  "claim_digests_before_refresh": {
    "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
  },
  "refreshed_at": "2026-10-01T01:06:08.639Z",
  "refresh_scope": "batch-e-final-source-evidence-renewal",
  "claim_digests_before_verification_refresh": {
    "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
  },
  "verification_refresh_record": {
    "path": "docs/cbc-evidence/scripts-ci-check-tla-invariants-sh.md",
    "commit": "c83b16f30b28fd9ef3fb7dcdccaa1ff4876cbd03",
    "sha256": "845d77d915ca90f43ce8b3aa9efbed516f45442ef09a247233f3ce6c05403ea2"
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


## Claim CLAIM-HEARTBEAT-WAKE-REGISTRATION-001

```json
{
  "artifact": {
    "path": "scripts/ci/check-tla-invariants.sh",
    "commit": "60853a71900c38021f0315a9f14fae71d6e1553b",
    "id": "scripts-ci-check-tla-invariants-sh"
  },
  "claim": "docs/claims/heartbeat-wake-model-registration.md",
  "adapter": "manual",
  "status": "discharged",
  "scope": "heartbeat-wake-model-registration",
  "evidence": {
    "kind": "formal-gate-registration-check",
    "ref": "formal/tlaplus/heartbeat_wake/README.md",
    "detail": "The 2026-11-27 review accepted the heartbeat registration claim. The fixture checked all four heartbeat configurations in both tiers. The source-bound pull request tier passed 19 positive configurations and 101 expected negative controls."
  },
  "waiver": null,
  "verified_at": "2026-11-27T13:27:15Z",
  "claim_id": "CLAIM-HEARTBEAT-WAKE-REGISTRATION-001",
  "schema": "cbc-claim/v1",
  "verification_id": "be12f28a-338b-4ccb-9c68-c27817b46f54",
  "inputs": {
    "artifact": "scripts/ci/check-tla-invariants.sh",
    "source_sha256": "54b10f2ba7e4667ab5ebb6f59b017802bd532cfeba2d6239f85c99469a1a3292",
    "claim": {
      "path": "docs/claims/heartbeat-wake-model-registration.md",
      "sha256": "507fe1b40a849f49db935b30e53487e3cfd2452a9374bfc006639a242a882e43"
    }
  },
  "evidence_files": {
    "formal/tlaplus/heartbeat_wake/README.md": "925efffc5914b988249cfeee7de9b41ca3c05a0d61496a37f0a9ca88816a570a"
  },
  "manual_review": {
    "reviewed_on": "2026-11-27",
    "revision": "60853a71900c38021f0315a9f14fae71d6e1553b",
    "technical_review": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/768#issuecomment-7219211333",
    "approval_ref": "Maintainer approval to proceed with step 7 on 2026-11-27"
  }
}
```


## Claim CLAIM-CASPER-PARENT-CACHE-001

```json
{
  "artifact": {
    "path": "scripts/ci/check-tla-invariants.sh",
    "commit": "ab431e72c08e09ab6cd42b42844786feb9db4a4b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim_id": "CLAIM-CASPER-PARENT-CACHE-001",
  "claim": "Both TLC tiers check the fixed key and require the old key to violate Inv_CacheMatchesFresh with a trace and exit code 12.",
  "adapter": "tlc-and-gate-fixture",
  "status": "discharged",
  "evidence": {
    "kind": "gate-regression",
    "ref": "scripts/ci/test-check-tla-invariants.sh",
    "counterexample": null,
    "detail": "The workflow fixture checked both configurations in the PR and full tiers. The PR suite passed 22 positive configurations and all 113 expected violations. The old key failed on the second state.",
    "invariant": "Inv_CacheMatchesFresh",
    "formal_red_exit": 12,
    "formal_green_exit": 0,
    "green_exit": 0
  },
  "previous_record": {
    "commit": "ab431e72c08e09ab6cd42b42844786feb9db4a4b",
    "sha256": "962c2011f24a6daaba2add1eca072f9cb554948c951329830a7bd4ee88532dc4"
  },
  "verified_at": "2026-12-16T04:03:18Z",
  "schema": "cbc-claim/v1",
  "verification_id": "b209bb56-9d85-4d4d-a488-3a511b5ae90f",
  "inputs": {
    "artifact": "scripts/ci/check-tla-invariants.sh",
    "source_sha256": "cf94ed5aee66bfd160738e3086c72b659e7c6260b871ebfd93eda23cd69bee9f",
    "claim": {
      "path": "docs/claims/casper-parent-state-cache.md",
      "sha256": "2071abe362639327bf6fdb87795b60b5a9389c1dc968bc266c0b71ac95f07878"
    }
  },
  "evidence_files": {
    "scripts/ci/test-check-tla-invariants.sh": "0611bc9b953d85dcf3240a14e1ee868b43b46262aa8b333db82b95d83a151167"
  }
}
```


## Claim CLAIM-REPORT-CAPTURE-REGISTRATION-001

```json
{
  "artifact": {
    "path": "scripts/ci/check-tla-invariants.sh",
    "commit": "71934a68c8060d9605e9ad1c1259ace4604934d3",
    "commit_is_base": true,
    "working_tree": true,
    "id": "scripts-ci-check-tla-invariants-sh"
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
  "verification_id": "b52e8ca7-48a5-4f44-9a19-cb03de0c1f39",
  "inputs": {
    "artifact": "scripts/ci/check-tla-invariants.sh",
    "source_sha256": "ae059c7345b2076f765ea5bb4057fa7e948b3419116cdedea9b974f609559232",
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
