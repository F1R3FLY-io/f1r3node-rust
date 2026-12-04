# CbC Evidence: formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing_epoch_unsafe.cfg

The user accepted this bounded pre-merge binding and ratified the workflow tag. Live execution remains outside this discharge.

The maintainer accepted the issue #1248 committee exclusion change of this file on 2026-12-03 (PR #1250, comment 7366958918) at revision `e657df510`.

```json
{
  "artifact": {
    "path": "formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing_epoch_unsafe.cfg",
    "id": "formal-tlaplus-casper-soak-profiles-slashing-MC-Slashing-epoch-unsafe-cfg",
    "commit": "e657df5100926aebac2a02cd5c09d9b4e5998805",
    "commit_is_base": false,
    "working_tree": true,
    "sha256": "97eeaa86d2350b522c6dcc353c3b85bc0837ae1ee71d305f6af979c2f198b05e",
    "sha256_before_committee_exclusion": "cdc39f894cd45a1dbd9223ac926322d7d99f6cf4d0adea959107ffdecaa9bcc6"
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
    "member": "formal-tlaplus-casper-soak-profiles-slashing-MC-Slashing-epoch-unsafe-cfg.md",
    "member_sha256": "6f30743589989dd8dd39af3176d120556d1096afe464daba8a8c9cfe27a52db1"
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
