# CbC Evidence: rholang/src/rust/interpreter/reduce.rs


## Claim PERSISTENT-NONDET-RECORDING

```json
{
  "artifact": {
    "path": "rholang/src/rust/interpreter/reduce.rs",
    "commit": "3b4c5fd8ba3fdd2a5f1aeebacb0b72783ca572b4",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "Play records the outcome of each call to a non-deterministic system process on the produce event and the COMM that the call's send logged, and on no other event. A persistent send is issued again each time it fires, so its calls can overlap. Replay takes each call's recorded COMM in trace order and returns the outcome recorded on it, so replay reproduces the deploy's cost and failure status without calling the process.",
  "adapter": "rust-regression",
  "status": "pending",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/persistent-nondeterministic-recording.md"
  },
  "verified_at": "2026-12-31T17:00:00Z",
  "tiers": {
    "refutation": "pending",
    "construction": "pending",
    "binding": "recorded"
  },
  "claim_id": "PERSISTENT-NONDET-RECORDING",
  "schema": "cbc-claim/v1",
  "verification_id": "f6111d02-4179-4468-bb0c-9806ae3f5a49",
  "inputs": {
    "artifact": "rholang/src/rust/interpreter/reduce.rs",
    "source_sha256": "4c6a28e5d54b837630c0aade25ec40c2a1caffe48cdd9a1256351bb018e96e5c",
    "claim": {
      "path": "docs/claims/persistent-nondeterministic-recording.md",
      "sha256": "1ac8bd12f150e2a4ebe068d233722a3ff74eaccdc49f7661bf6a085ae941b3c0"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/persistent-nondeterministic-recording.md": "0451d83b1d1ebc1da6a18b136aca04ea4fb40190e1ae2d6a62ad54e6001a72b8"
  }
}
```
