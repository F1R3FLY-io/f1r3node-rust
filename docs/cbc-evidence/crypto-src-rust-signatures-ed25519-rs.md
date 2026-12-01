# CbC Evidence: crypto/src/rust/signatures/ed25519.rs


## Claim CLAIM-CRYPTO-ED25519-001

```json
{
  "artifact": {
    "path": "crypto/src/rust/signatures/ed25519.rs",
    "commit": "715ddf94e",
    "id": "crypto-src-rust-signatures-ed25519-rs"
  },
  "claim": "docs/claims/ed25519-key-generation.md",
  "adapter": "waiver",
  "status": "waived",
  "evidence": {
    "kind": "waiver",
    "ref": null,
    "counterexample": null,
    "detail": "explicit waiver"
  },
  "waiver": {
    "reason": "Waived by the maintainer on 2026-11-29 for the RUSTSEC-2026-0620 hotfix (PR #1214). The change updates ed25519-dalek to 3.0.0 and makes the secret key from 32 getrandom bytes. The known-answer tests for the public key, the signature, and the verification pass unchanged, and the 119 crypto tests pass. No installed prover can verify this Rust source, so formal discharge is deferred.",
    "by": "1573697+jeffrey-l-turner@users.noreply.github.com",
    "at": "2026-11-29T19:39:41Z"
  },
  "verified_at": "2026-11-29T19:39:41Z",
  "claim_id": "CLAIM-CRYPTO-ED25519-001",
  "schema": "cbc-claim/v1",
  "verification_id": "0a997182-afdc-4603-bf92-1136b1070a4f",
  "inputs": {
    "artifact": "crypto/src/rust/signatures/ed25519.rs",
    "source_sha256": "bfb7e44acdd1d5e26ee0138bf60588aeaa1741f57798f881a3cb9e7d21014914",
    "claim": {
      "path": "docs/claims/ed25519-key-generation.md",
      "sha256": "dd8b79d562b55ca758f2f93df8059817d86dc643f3b8b3a4dfff2bb7dcb5efe3"
    }
  },
  "evidence_files": {}
}
```
