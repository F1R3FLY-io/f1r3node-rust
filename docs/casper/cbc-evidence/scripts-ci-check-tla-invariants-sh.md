# CbC Evidence: scripts/ci/check-tla-invariants.sh

The node observation record below is a waiver for PR #1307, which adds only the protocol 7 model area to this gate.
The previous pending record, its prior harness evidence, and the separate `CLAIM-CASPER-SOAK-001` obligations are in this file at commit `528766daf`.
Named maintainer acceptance of the node observation claim remains pending.

```json
{
  "artifact": {
    "path": "scripts/ci/check-tla-invariants.sh",
    "commit": "fa7169210",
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
    "reason": "PR #1307 adds only the protocol7 model area: its clean model, nine negative controls, and the model mapping. One control comes from ca-canary b8289d64e and is registered by the merge of that revision. The node observation entries and the shared gate logic are unchanged. The claim was already pending maintainer acceptance at merged ca-canary 5f7b930c1.",
    "by": "516519+dylon@users.noreply.github.com",
    "at": "2026-12-14T23:36:20Z"
  },
  "verified_at": "2026-12-14T23:36:20Z",
  "claim_id": "CLAIM-CASPER-NODE-OBSERVATION-001",
  "schema": "cbc-claim/v1",
  "verification_id": "1192fe89-6112-4fd8-944c-ce421fb50695",
  "inputs": {
    "artifact": "scripts/ci/check-tla-invariants.sh",
    "source_sha256": "443a46b24f5a7d545c3c8e044ccf2a3e8ceab98f4f7d76c205153bc200404559",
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
