# CbC Evidence: casper/src/rust/casper.rs


## Claim CLAIM-CHAIN-QUARANTINE-LENGTH-001

```json
{
  "artifact": {
    "path": "casper/src/rust/casper.rs",
    "commit": "2b603d680e963e0bb7694dc3ad55264178482af9"
  },
  "claim": "# Chain quarantine length\n\n```yaml\nclaim_id: CLAIM-CHAIN-QUARANTINE-LENGTH-001\nstatus: pending\nregistered_by: codex-session-chain-quarantine-length\nregistered_at: 2026-11-29\nimplementation_baseline: 3cc796622b5e21086d7b30d33818425fa1293458\nartifacts:\n  - casper/src/rust/rholang/runtime.rs\n  - casper/src/rust/casper.rs\n  - casper/tests/util/rholang/runtime_manager_test.rs\n  - casper/tests/helper/test_node.rs\n  - node/src/rust/api/web_api.rs\n  - node/tests/epoch_spec.rs\n  - formal/rocq/chain_quarantine/theories/MainTheorem.v\n  - formal/tlaplus/chain_quarantine/ChainQuarantine.tla\nrefutation: formal/tlaplus/chain_quarantine/MC_ChainQuarantine.cfg\nconstruction: ChainQuarantine.MainTheorem.response_is_chain_value\nconstruction_assumptions: 0\nbinding: pending\nindependent_acceptance: pending\n```\n\n## Scope\n\n[Issue #1111](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1111) concerns the source of the quarantine length returned by the epoch API.\nThe PoS contract already exposes this value through `getQuarantineLength`.\nThe change reads that getter at the existing startup adoption point.\nThe contract source, genesis format, and existing five-value consensus response remain unchanged.\n\n## Required properties\n\n1. Startup reads the quarantine length at the approved block's post-state hash.\n2. The adopted shard configuration contains the chain value, even when the local setting differs.\n3. A running node returns that adopted value through the epoch API.\n   Finalized-block and explicit-block requests use the same source.\n4. Missing, repeated, non-integer, or out-of-range query results produce an error.\n   Runtime execution errors propagate.\n5. Integer conversion preserves every value representable by the existing `i32` configuration field, including zero.\n6. Reading parameters does not change the stored chain state or the PoS contract interface.\n\n## Verification\n\nThe HTTP regression must fail before the fix and pass afterward.\nThe runtime tests must read real genesis state and verify adoption over a different local configuration.\nBoundary tests must reject malformed query results and values outside the existing integer representation.\n\nThis registration precedes implementation.\nThe [formal package](../../formal/rocq/chain_quarantine/README.md) records the model, theorem correspondence, and assumptions.\nIndependent acceptance is pending.\nPassing Rust tests alone does not discharge this claim.\n\n### Rust results\n\nThe original implementation recorded the following checks at commit\n`2b603d680e963e0bb7694dc3ad55264178482af9`.\nThe three HTTP regression tests failed before the production fix because the response used the local quarantine length.\nAll three pass after the fix.\n\n| Check | Result |\n| --- | --- |\n| Runtime unit tests, including malformed results and integer bounds | 8 passed |\n| Epoch HTTP regressions and existing validator-status regression | 4 passed |\n| Real-genesis consensus parameter reads and startup adoption | 5 passed |\n| Strict exploratory-query execution failure regression | 1 passed |\n| Existing quarantined-stake slashing regression | 1 passed |\n| Clippy for `casper` and `node`, all targets, warnings denied | Passed |\n| Workspace formatting check | Passed |\n| Local links in changed Markdown files and the linked issue URL | Passed |\n\nThe tests ran on `nightly-2026-02-09` through the repository test-lock wrapper with one Cargo build job.\nThese are focused checks, not a full workspace test run or a live multi-node deployment.\n\n### Formal status\n\nThe added TLA+ model passed its clean configuration with 210 distinct states.\nAll five negative controls exited with code 12 on their expected invariant.\nRocq 9.1.1 compiled the construction model and its kernel checker accepted the module.\nAll 14 theorem assumption sets were closed under the global context.\nThe CI gates now register these models and checks.\nThese results verify the models under the assumptions in the formal package.\nThe Rust binding results and independent review remain separate obligations.\n\n### Review follow-up\n\nThe [verification report](../cbc-evidence/runs/chain-quarantine-1212/report.json)\nand [source digests](../cbc-evidence/runs/chain-quarantine-1212/sources.sha256)\nidentify the follow-up proof package and decoder correction.\nThe decoder now rejects an integer combined with another Rholang process.\nIts new regression failed before that correction and passed afterward.\nThe formal gate inventory includes the new Rocq sources and detects changes to them.\n\nThe strict CbC discharge check still has unresolved claims for `casper/src/rust/casper.rs`.\nIts claim set retains `CLAIM-CASPER-BUFFER-001` and adds this claim.\nBoth claims require current evidence before that check can pass.\nThis package supplies refutation, construction, and proposed Rust binding evidence for the quarantine claim.\nIt does not provide independent maintainer acceptance or discharge the older buffer claim.\nThe implementation and the mandatory proof requirement therefore remain separate review items.",
  "adapter": "tlc-rocq-rust-binding",
  "status": "pending",
  "evidence": {
    "kind": "verification-report",
    "ref": "docs/cbc-evidence/runs/chain-quarantine-1212/report.json",
    "counterexample": null,
    "detail": "Model checks and Rust regressions passed on the merged working tree identified by the report digests. Independent acceptance remains pending. The older Casper buffer claim is not discharged."
  },
  "waiver": null,
  "verified_at": "2026-11-30T14:31:01Z",
  "claim_id": "CLAIM-CHAIN-QUARANTINE-LENGTH-001",
  "schema": "cbc-claim/v1",
  "verification_id": "0086f4a9-2011-43d5-8ec8-c2be10437fd8",
  "inputs": {
    "artifact": "casper/src/rust/casper.rs",
    "source_sha256": "bb8333a4243be07cd3aa720f04369fd2deae9209da71573113a45f02b6840048",
    "claim": {
      "path": "docs/claims/chain-quarantine-length.md",
      "sha256": "bcba8721087e0655800aae664ed62ad98f5ac2e58f65e72f4963c7655119906a"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/chain-quarantine-1212/report.json": "cf387cbda49e732baf7ba1eb926e53ba67ecc6966d5d914d2b10db2735c70c0f"
  }
}
```
