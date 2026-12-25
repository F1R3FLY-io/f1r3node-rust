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
  "claim": "Play records the outcome of each call to a non-deterministic system process on the produce event and the COMM that the call's send logged, and on no other event. A persistent send calls the process again after each call. Replay takes each call's recorded COMM in trace order and returns the outcome recorded on it, so replay reproduces the deploy's cost and failure status without calling the process.",
  "adapter": "rust-regression",
  "status": "pending",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/persistent-nondeterministic-recording.md"
  },
  "verified_at": "2026-12-24T00:30:00Z",
  "tiers": {
    "refutation": "pending",
    "construction": "pending",
    "binding": "recorded"
  },
  "claim_id": "PERSISTENT-NONDET-RECORDING",
  "schema": "cbc-claim/v1",
  "verification_id": "8dd7e283-733d-4e02-9513-aca525b50652",
  "inputs": {
    "artifact": "rholang/src/rust/interpreter/reduce.rs",
    "source_sha256": "4c6a28e5d54b837630c0aade25ec40c2a1caffe48cdd9a1256351bb018e96e5c",
    "claim": {
      "path": "docs/claims/persistent-nondeterministic-recording.md",
      "sha256": "34643bb48fb338fe76652baf26f6cf89d51d25bdcb7d3c0fbb3d73b988c1d0b8"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/persistent-nondeterministic-recording.md": "120e7e41a023672a08968df8cc4b674893da478f83eddad7ef99eabdff19559d"
  }
}
```
