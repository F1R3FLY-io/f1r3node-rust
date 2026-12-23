# CbC evidence for scripts/ci/test-check-tla-invariants.sh

The node-observation records retain their pending status for the merged bytes on dev. The earlier Batch E acceptance in PR #447 remains in Git at `e38e7433e`.

## Claim CLAIM-CASPER-NODE-OBSERVATION-004

This record retains the shared 004 and 005 pending record from dev at `3c6a46d2`.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-004",
  "artifact": {
    "path": "scripts/ci/test-check-tla-invariants.sh",
    "id": "scripts-ci-test-check-tla-invariants-sh",
    "commit": "c9ca128214ce137708f852cdc252840e217df7a2",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "a17031a06f349c91dc877cf1acff173b84eddb2d3637b93360fc93a5194e5654",
    "sha256_at_registration": "af7fd80db3397c204e96da3ec706083e9c39e89430dc9970384af075c66025e6",
    "sha256_before_refresh": "af7fd80db3397c204e96da3ec706083e9c39e89430dc9970384af075c66025e6",
    "sha256_before_verification_refresh": "ac647001494500c87fdff20b5c1743508e643fab96cc41505b15762fbf7b8c00"
  },
  "claim": "docs/claims/casper-node-display-projection.md",
  "claim_ids": [
    "CLAIM-CASPER-NODE-OBSERVATION-004",
    "CLAIM-CASPER-NODE-OBSERVATION-005"
  ],
  "claim_digests": {
    "docs/claims/casper-node-fork-choice-observation.md": "c007214aad05afbcd100c0e37fd18b166463147b5fa2e1e797743ab814b15a49",
    "docs/claims/casper-node-display-projection.md": "6310f626415a6ba2d1250e2d656fdcb576415c6153deda1a26da55c617b8faad"
  },
  "status": "pending",
  "scope": "stack-merge-refresh-20261001-01",
  "previous_record": {
    "artifact": "scripts/ci/test-check-tla-invariants.sh",
    "path": "docs/cbc-evidence/scripts-ci-test-check-tla-invariants-sh.md",
    "sha256": "c11b46b862dc89d091e545c4b36133dec7d96c78be14fb9aa4ad3f863ec966ab",
    "commit": "c9ca128214ce137708f852cdc252840e217df7a2",
    "status": "discharged",
    "scope": "batch-e-acceptance-01"
  },
  "evidence": null,
  "tiers": {
    "refutation": "pending",
    "construction": "pending",
    "binding": "pending"
  },
  "soak": "pending",
  "waiver": null,
  "verified_at": null,
  "previous_refresh_record": {
    "path": "docs/cbc-evidence/scripts-ci-test-check-tla-invariants-sh.md",
    "commit": "7b023678c8ab6e32fe8266624cf10e087ef89d57",
    "sha256": "6d5ec6c42eac1250387178bf620942317162c0d7e1974660ff5a8b6b83bd4cfa"
  },
  "claim_digests_before_refresh": {
    "docs/claims/casper-node-fork-choice-observation.md": "24619b06b7c3c4b3849227cea5126c237a9f45e97c628205003866ee6c3c1940",
    "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
  },
  "refreshed_at": "2026-10-01T01:06:08.639Z",
  "refresh_scope": "batch-e-final-source-evidence-renewal",
  "claim_digests_before_verification_refresh": {
    "docs/claims/casper-node-fork-choice-observation.md": "c007214aad05afbcd100c0e37fd18b166463147b5fa2e1e797743ab814b15a49",
    "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
  },
  "verification_refresh_record": {
    "path": "docs/cbc-evidence/scripts-ci-test-check-tla-invariants-sh.md",
    "commit": "c83b16f30b28fd9ef3fb7dcdccaa1ff4876cbd03",
    "sha256": "4bfd9be2599dc204d2910e77a6d0db64261cbd244e4a106dae630c0b9dd89630"
  },
  "verification_observation": {
    "scope": "batch-e-final-source-verification-20261001-01",
    "refutation": "bounded-models-passed",
    "construction": "scoped-integer-proofs-passed-with-declared-gaps",
    "binding": "named-source-tests-passed-not-refinement",
    "adapter_discharge": false
  },
  "refresh_reason": "The merge c9ca12821 of feature/casper-node-observation into formal/soak-casper-consensus combined the changes of both branches to this script. The accepted record applies to the earlier bytes only."
}
```

## Claim CLAIM-CASPER-NODE-OBSERVATION-005

This record retains the shared 004 and 005 pending record from dev at `3c6a46d2`.

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-005",
  "artifact": {
    "path": "scripts/ci/test-check-tla-invariants.sh",
    "id": "scripts-ci-test-check-tla-invariants-sh",
    "commit": "c9ca128214ce137708f852cdc252840e217df7a2",
    "commit_is_base": true,
    "working_tree": false,
    "sha256": "a17031a06f349c91dc877cf1acff173b84eddb2d3637b93360fc93a5194e5654",
    "sha256_at_registration": "af7fd80db3397c204e96da3ec706083e9c39e89430dc9970384af075c66025e6",
    "sha256_before_refresh": "af7fd80db3397c204e96da3ec706083e9c39e89430dc9970384af075c66025e6",
    "sha256_before_verification_refresh": "ac647001494500c87fdff20b5c1743508e643fab96cc41505b15762fbf7b8c00"
  },
  "claim": "docs/claims/casper-node-display-projection.md",
  "claim_ids": [
    "CLAIM-CASPER-NODE-OBSERVATION-004",
    "CLAIM-CASPER-NODE-OBSERVATION-005"
  ],
  "claim_digests": {
    "docs/claims/casper-node-fork-choice-observation.md": "c007214aad05afbcd100c0e37fd18b166463147b5fa2e1e797743ab814b15a49",
    "docs/claims/casper-node-display-projection.md": "6310f626415a6ba2d1250e2d656fdcb576415c6153deda1a26da55c617b8faad"
  },
  "status": "pending",
  "scope": "stack-merge-refresh-20261001-01",
  "previous_record": {
    "artifact": "scripts/ci/test-check-tla-invariants.sh",
    "path": "docs/cbc-evidence/scripts-ci-test-check-tla-invariants-sh.md",
    "sha256": "c11b46b862dc89d091e545c4b36133dec7d96c78be14fb9aa4ad3f863ec966ab",
    "commit": "c9ca128214ce137708f852cdc252840e217df7a2",
    "status": "discharged",
    "scope": "batch-e-acceptance-01"
  },
  "evidence": null,
  "tiers": {
    "refutation": "pending",
    "construction": "pending",
    "binding": "pending"
  },
  "soak": "pending",
  "waiver": null,
  "verified_at": null,
  "previous_refresh_record": {
    "path": "docs/cbc-evidence/scripts-ci-test-check-tla-invariants-sh.md",
    "commit": "7b023678c8ab6e32fe8266624cf10e087ef89d57",
    "sha256": "6d5ec6c42eac1250387178bf620942317162c0d7e1974660ff5a8b6b83bd4cfa"
  },
  "claim_digests_before_refresh": {
    "docs/claims/casper-node-fork-choice-observation.md": "24619b06b7c3c4b3849227cea5126c237a9f45e97c628205003866ee6c3c1940",
    "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
  },
  "refreshed_at": "2026-10-01T01:06:08.639Z",
  "refresh_scope": "batch-e-final-source-evidence-renewal",
  "claim_digests_before_verification_refresh": {
    "docs/claims/casper-node-fork-choice-observation.md": "c007214aad05afbcd100c0e37fd18b166463147b5fa2e1e797743ab814b15a49",
    "docs/claims/casper-node-display-projection.md": "ace855346324009b5f08972b5c12e043abaf8889ff40501b525d0fa09cd49dce"
  },
  "verification_refresh_record": {
    "path": "docs/cbc-evidence/scripts-ci-test-check-tla-invariants-sh.md",
    "commit": "c83b16f30b28fd9ef3fb7dcdccaa1ff4876cbd03",
    "sha256": "4bfd9be2599dc204d2910e77a6d0db64261cbd244e4a106dae630c0b9dd89630"
  },
  "verification_observation": {
    "scope": "batch-e-final-source-verification-20261001-01",
    "refutation": "bounded-models-passed",
    "construction": "scoped-integer-proofs-passed-with-declared-gaps",
    "binding": "named-source-tests-passed-not-refinement",
    "adapter_discharge": false
  },
  "refresh_reason": "The merge c9ca12821 of feature/casper-node-observation into formal/soak-casper-consensus combined the changes of both branches to this script. The accepted record applies to the earlier bytes only."
}
```


## Claim CLAIM-HEARTBEAT-WAKE-CI-001

```json
{
  "artifact": {
    "path": "scripts/ci/test-check-tla-invariants.sh",
    "id": "scripts-ci-test-check-tla-invariants-sh",
    "commit": "60853a71900c38021f0315a9f14fae71d6e1553b"
  },
  "claim": "docs/claims/heartbeat-wake-ci.md",
  "adapter": "manual",
  "status": "discharged",
  "previous_record": {
    "path": "docs/cbc-evidence/scripts-ci-test-check-tla-invariants-sh.md",
    "commit": "60853a71900c38021f0315a9f14fae71d6e1553b",
    "sha256": "649b0b4a7497f8114b66f79b5fa797cf999c0a8029219d1b17eaefc7a863d9d7"
  },
  "evidence": {
    "kind": "formal-gate-registration-check",
    "ref": "formal/tlaplus/heartbeat_wake/README.md",
    "detail": "The 2026-11-27 review accepted the heartbeat registration checks and the updated negative-control fixture. The fixture classified all 101 negative controls and verified routing to both tiers. The local pull request tier passed 19 positive configurations and 101 expected negative controls."
  },
  "waiver": null,
  "verified_at": "2026-11-26T23:43:46Z",
  "verification_id": "8aec0731-f864-40fd-ae95-f18eb605f144",
  "inputs": {
    "artifact": "scripts/ci/test-check-tla-invariants.sh",
    "source_sha256": "98830ea9f2b08b237b718d39a438db3fd182646dacf0371609c726a7ae926f26",
    "claim": {
      "path": "docs/claims/heartbeat-wake-ci.md",
      "sha256": "f2243fdad69cce95f8e7dc9958bb20364ba8fa1eb693deed119c0e8a5d44b63f"
    }
  },
  "evidence_files": {
    "formal/tlaplus/heartbeat_wake/README.md": "925efffc5914b988249cfeee7de9b41ca3c05a0d61496a37f0a9ca88816a570a"
  },
  "scope": "heartbeat-tla-registration-and-control-fixture",
  "manual_review": {
    "reviewed_on": "2026-11-27",
    "revision": "60853a71900c38021f0315a9f14fae71d6e1553b",
    "technical_review": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/768#issuecomment-7219211333",
    "approval_ref": "Maintainer approval to proceed with step 7 on 2026-11-27"
  },
  "claim_id": "CLAIM-HEARTBEAT-WAKE-CI-001",
  "schema": "cbc-claim/v1"
}
```


## Claim CLAIM-CASPER-PARENT-CACHE-001

```json
{
  "artifact": {
    "path": "scripts/ci/test-check-tla-invariants.sh",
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
    "ref": "scripts/ci/check-tla-invariants.sh",
    "counterexample": null,
    "detail": "The workflow fixture checked both configurations in the PR and full tiers. The PR suite passed 22 positive configurations and all 113 expected violations. The old key failed on the second state.",
    "invariant": "Inv_CacheMatchesFresh",
    "formal_red_exit": 12,
    "formal_green_exit": 0,
    "green_exit": 0
  },
  "previous_record": {
    "commit": "ab431e72c08e09ab6cd42b42844786feb9db4a4b",
    "sha256": "2db52fecc1758568deba2d23f1e8f24b8d5e9afaf8a0d037f022977f0bdc9ce4"
  },
  "verified_at": "2026-12-16T04:03:19Z",
  "schema": "cbc-claim/v1",
  "verification_id": "504e84a4-55bc-4440-b89c-e6be6d41ade8",
  "inputs": {
    "artifact": "scripts/ci/test-check-tla-invariants.sh",
    "source_sha256": "0611bc9b953d85dcf3240a14e1ee868b43b46262aa8b333db82b95d83a151167",
    "claim": {
      "path": "docs/claims/casper-parent-state-cache.md",
      "sha256": "2071abe362639327bf6fdb87795b60b5a9389c1dc968bc266c0b71ac95f07878"
    }
  },
  "evidence_files": {
    "scripts/ci/check-tla-invariants.sh": "cf94ed5aee66bfd160738e3086c72b659e7c6260b871ebfd93eda23cd69bee9f"
  }
}
```


## Claim CLAIM-REPORT-CAPTURE-REGISTRATION-001

```json
{
  "artifact": {
    "path": "scripts/ci/test-check-tla-invariants.sh",
    "commit": "71934a68c8060d9605e9ad1c1259ace4604934d3",
    "commit_is_base": true,
    "working_tree": true,
    "id": "scripts-ci-test-check-tla-invariants-sh"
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
  "verification_id": "71729962-5907-455c-a426-9337b0ec916d",
  "inputs": {
    "artifact": "scripts/ci/test-check-tla-invariants.sh",
    "source_sha256": "c5b6101d77d896c46b2c9e225f5d1dc8aac3300eb4da006273d8b5db32e86887",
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
