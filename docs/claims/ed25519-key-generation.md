# Ed25519 key generation

```yaml
claim_id: CLAIM-CRYPTO-ED25519-001
artifacts:
  - crypto/src/rust/signatures/ed25519.rs
status: pending
```

`Ed25519::new_key_pair` obtains a 32-byte seed from the operating system random source. It constructs a signing key only after that read succeeds. If the read returns an error, the function stops without returning a key pair.

The function returns the 32-byte seed and the 32-byte public key derived from the same signing key. The hotfix retains the key and signature formats. Existing signature vectors and the generated-key round trip check compatibility for the tested inputs.

The claim assumes the documented contracts of `getrandom` and `ed25519-dalek`. Formal verification remains pending. The [hotfix waiver](../cbc-evidence/crypto-src-rust-signatures-ed25519-rs.md) records the passing tests and the maintainer's waiver for PR #1214.
