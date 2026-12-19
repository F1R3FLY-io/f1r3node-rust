# CbC Evidence: casper/src/rust/rholang/replay_runtime.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** dc286a4fc6b7d36cd64844fc1aa3111bf10d87d8
- **Verified:** 2026-12-18T12:22:00.360890+00:00

Claim:

> A system deploy that returns no reply during normal play returns `ConsumeFailed` without calling the replay-only `check_replay_data()` on the play space. Replay still calls `check_replay_data()` and reports leftover replay data as a `ReplayFailure`. The proposer worker survives the failed proposal and handles the next request.

```json
{
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "dc286a4fc6b7d36cd64844fc1aa3111bf10d87d8"
  },
  "claim": "A system deploy that returns no reply during normal play returns `ConsumeFailed` without calling the replay-only `check_replay_data()` on the play space. Replay still calls `check_replay_data()` and reports leftover replay data as a `ReplayFailure`. The proposer worker survives the failed proposal and handles the next request.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/system-deploy-missing-reply.md"
  },
  "verified_at": "2026-12-18T12:22:00.360890+00:00",
  "verification_id": "adf96789-7a60-4e0a-b7f1-9f20ce2ace7a",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "01feff43615e96cc5b334ff1d39c4e288517cc51045771c742dda7215248810a",
    "claim": {
      "path": "docs/claims/system-deploy-missing-reply.md",
      "sha256": "292a358bfffb673bb23c4d69ffc7a7235697edb173e9abf35885a2eb6ef0a989"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/system-deploy-missing-reply.md": "142cd8df29a665d5110c16006fb2ef01d1bedee447b50396dd92835b7866175d"
  }
}
```
