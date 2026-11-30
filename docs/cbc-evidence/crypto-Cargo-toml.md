# CbC Evidence: crypto/Cargo.toml

- **Status:** waived
- **Adapter:** waiver
- **Commit:** 715ddf94e
- **Verified:** 2026-11-29T19:39:42Z

Claim:

> (none)

```json
{
  "artifact": {
    "path": "crypto/Cargo.toml",
    "commit": "715ddf94e",
    "id": "crypto-Cargo-toml"
  },
  "claim": "",
  "adapter": "waiver",
  "status": "waived",
  "evidence": {
    "kind": "waiver",
    "ref": null,
    "counterexample": null,
    "detail": "explicit waiver"
  },
  "waiver": {
    "reason": "Waived by the maintainer on 2026-11-29 for the RUSTSEC-2026-0620 hotfix (PR #1214). The change is one dependency version line, ed25519-dalek 2.1.1 to 3.0.0. cargo deny check passes, and the crypto tests pass.",
    "by": "1573697+jeffrey-l-turner@users.noreply.github.com",
    "at": "2026-11-29T19:39:42Z"
  },
  "verified_at": "2026-11-29T19:39:42Z",
  "verification_id": "c7ad29f1-0798-4d14-a40e-c2a937323178",
  "inputs": {
    "artifact": "crypto/Cargo.toml",
    "source_sha256": "e23932eec1bb7a717f68d39cc9eae1177b58bd9c520f3fa371070337fabd2d0f",
    "claim": null
  },
  "evidence_files": {}
}
```
