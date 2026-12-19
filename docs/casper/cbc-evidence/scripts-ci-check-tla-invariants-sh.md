# CbC Evidence: scripts/ci/check-tla-invariants.sh

The node observation record below is a waiver for PR #1307, which adds only the protocol 7 model area to this gate.
The previous pending record, its prior harness evidence, and the separate `CLAIM-CASPER-SOAK-001` obligations are in this file at commit `528766daf`.
Named maintainer acceptance of the node observation claim remains pending.

```json
{
  "artifact": {
    "path": "scripts/ci/check-tla-invariants.sh",
    "commit": "13bdc3ff6",
    "id": "scripts-ci-check-tla-invariants-sh"
  },
  "claim": "docs/claims/casper-node-observation.md",
  "adapter": "waiver",
  "status": "waived",
  "evidence": {
    "kind": "waiver",
    "ref": null,
    "counterexample": null,
    "detail": "explicit waiver"
  },
  "waiver": {
    "reason": "PR #1307 adds only the protocol7 model area: its clean model, nine negative controls, and the model mapping. One control comes from ca-canary b8289d64e and is registered by the merge of that revision. The merge of ca-canary 81eb0e3f8 keeps its cold_store_compression and finalized_floor ParentStateCache registrations beside the protocol7 entries without change. The node observation entries and the shared gate logic are unchanged. The claim was already pending maintainer acceptance at merged ca-canary 5f7b930c1.",
    "by": "516519+dylon@users.noreply.github.com",
    "at": "2026-12-19T20:28:37Z"
  },
  "verified_at": "2026-12-19T20:28:37Z",
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-001",
  "schema": "cbc-claim/v1",
  "verification_id": "e1758acb-2488-46df-a3e2-51a7f78884d7",
  "inputs": {
    "artifact": "scripts/ci/check-tla-invariants.sh",
    "source_sha256": "450e5d93f8bafd0baa04ab5bd2dee3b3c355e904adb344d11934638f669e356a",
    "claim": null
  },
  "evidence_files": {}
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
