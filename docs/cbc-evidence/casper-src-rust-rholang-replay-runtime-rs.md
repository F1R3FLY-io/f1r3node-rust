# CbC Evidence: casper/src/rust/rholang/replay_runtime.rs

- **Status:** discharged
- **Adapter:** rust-regression
- **Commit:** dc4d6663b1acd937c16992582d3754372c1526c6
- **Verified:** 2026-12-21T10:05:39.497026+00:00

Claim:

> When a system deploy returns no reply, normal evaluation returns `ConsumeFailed` without inspecting replay data. Replay checks for leftover data and reports it as `ReplayFailure::InternalError`. During block creation, a missing precharge or refund reply enters the payment retry path. Once isolated, the affected deploy is removed from proposal storage so the next heartbeat can create a block.

```json
{
  "artifact": {
    "path": "casper/src/rust/rholang/replay_runtime.rs",
    "commit": "dc4d6663b1acd937c16992582d3754372c1526c6"
  },
  "claim": "When a system deploy returns no reply, normal evaluation returns `ConsumeFailed` without inspecting replay data. Replay checks for leftover data and reports it as `ReplayFailure::InternalError`. During block creation, a missing precharge or refund reply enters the payment retry path. Once isolated, the affected deploy is removed from proposal storage so the next heartbeat can create a block.",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/system-deploy-missing-reply.md"
  },
  "verified_at": "2026-12-21T10:05:39.497026+00:00",
  "verification_id": "69bf9b5a-8e95-4703-adf8-6765ac5145a8",
  "inputs": {
    "artifact": "casper/src/rust/rholang/replay_runtime.rs",
    "source_sha256": "01feff43615e96cc5b334ff1d39c4e288517cc51045771c742dda7215248810a",
    "claim": {
      "path": "docs/claims/system-deploy-missing-reply.md",
      "sha256": "7fb7d2bfd10d83df6516d768112ded06d6d0a0ab4b4cad05e0d551d01b3a4193"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/system-deploy-missing-reply.md": "f3be05218a9e918c55ec2f3a059a425a822fb55e05aa20f7c5c71ff83189a09c"
  }
}
```
