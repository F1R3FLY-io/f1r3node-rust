# CbC Evidence: formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing_authorization_unsafe.cfg

The user accepted this bounded pre-merge binding and ratified the workflow tag. Live execution remains outside this discharge.

The maintainer accepted the issue #1248 committee exclusion change of this file on 2026-12-03 (PR #1250, comment 7366958918) at revision `e657df510`.

```json
{
  "artifact": {
    "path": "formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing_authorization_unsafe.cfg",
    "id": "formal-tlaplus-casper-soak-profiles-slashing-MC-Slashing-authorization-unsafe-cfg",
    "commit": "e657df5100926aebac2a02cd5c09d9b4e5998805",
    "commit_is_base": false,
    "working_tree": true,
    "sha256": "3286fa4a7a3bf04604513bb1ef1226f05edede7dc2b63ec32989514040f940dc",
    "sha256_before_committee_exclusion": "938955b64080a1049dd7d57da178228dec0f4ac4779557fb4415af8c8f14044f"
  },
  "claim": "docs/claims/casper-soak-slashing.md",
  "claim_ids": [
    "CLAIM-CASPER-SOAK-006"
  ],
  "claim_digests": {
    "docs/claims/casper-soak-slashing.md": "3aa565ca402bf59b758e7b6a1830b5f44b3404d72a3c76cbe833b4a3ffb80d03"
  },
  "adapter": "embedded",
  "status": "discharged",
  "scope": "bounded-slashing-profile",
  "evidence": {
    "kind": "accepted-committee-exclusion",
    "ref": "docs/casper/cbc-evidence/runs/casper-slashing-committee-exclusion-acceptance-20261203-01/report.json",
    "sha256": "535125c63d1e888021e37bf8c958ac4f94186605f7ec17e45322516a8686ed7b"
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
  "soak": "pending",
  "waiver": null,
  "verified_at": "2026-12-03T03:50:36Z",
  "pending": [
    "external-evidence-publication"
  ],
  "previous_ledger": {
    "path": "docs/casper/cbc-evidence/runs/casper-slashing-ratification-20260919-01/previous-ledgers.tar.gz",
    "sha256": "084343234fa3ce8b30c87a0de1143cbd32f91b7685873ade6dacce906ddfb998",
    "member": "formal-tlaplus-casper-soak-profiles-slashing-MC-Slashing-authorization-unsafe-cfg.md",
    "member_sha256": "1170c945ea91631cef21719f7f4c68a4116057c28b132642a7708bef01a43f6d"
  },
  "claim_digests_before_committee_exclusion": {
    "docs/claims/casper-soak-slashing.md": "6954ff5fe9edb29909f88f94b328aced5229ac5c7387b67d02c185c4b717845b"
  },
  "evidence_before_committee_exclusion": {
    "kind": "ratified-bounded-refutation-and-executable-fixtures",
    "ref": "docs/casper/cbc-evidence/runs/casper-slashing-ratification-20260919-01/report.json",
    "sha256": "b47dc09e4d3f901503b88ae0ce346c94aecc4a0fc60d3b76079c8b19f54070ca"
  },
  "acceptance": {
    "accepted_by": "jltatbeach",
    "record": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/1250#issuecomment-7366958918",
    "revision": "e657df5100926aebac2a02cd5c09d9b4e5998805",
    "reviewed_at": "2026-12-03T03:48:36Z"
  }
}
```
