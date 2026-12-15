# CbC Evidence: formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing_committee_unsafe.cfg

The maintainer accepted this new negative control of the issue #1248 committee exclusion family on 2026-12-03 (PR #1250, comment 7366958918) at revision `e657df510`. Live execution remains outside this discharge.

```json
{
  "artifact": {
    "path": "formal/tlaplus/casper_soak/profiles/slashing/MC_Slashing_committee_unsafe.cfg",
    "id": "formal-tlaplus-casper-soak-profiles-slashing-MC-Slashing-committee-unsafe-cfg",
    "commit": "e657df5100926aebac2a02cd5c09d9b4e5998805",
    "commit_is_base": false,
    "working_tree": true,
    "sha256": "5e8eb64de04cc8690ad7361f4ad331f9342baa9fdfe58a73b32214a20ea56e70"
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
  "acceptance": {
    "accepted_by": "jltatbeach",
    "record": "https://github.com/F1R3FLY-io/f1r3node-rust/pull/1250#issuecomment-7366958918",
    "revision": "e657df5100926aebac2a02cd5c09d9b4e5998805",
    "reviewed_at": "2026-12-03T03:48:36Z"
  }
}
```
