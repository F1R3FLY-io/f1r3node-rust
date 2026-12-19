# CbC Evidence: casper/src/rust/casper.rs


## Claim CLAIM-CHAIN-QUARANTINE-LENGTH-001

```json
{
  "artifact": {
    "path": "casper/src/rust/casper.rs",
    "commit": "95511eda1468b33a12d558ae1612d0de5fb05ee3"
  },
  "claim": "# Chain quarantine length\n\n```yaml\nclaim_id: CLAIM-CHAIN-QUARANTINE-LENGTH-001\nstatus: pending\nregistered_at: 2026-11-29\nimplementation_baseline: 3cc796622b5e21086d7b30d33818425fa1293458\nartifacts:\n  - casper/src/main/resources/PoS.rhox\n  - casper/src/rust/rholang/runtime.rs\n  - casper/src/rust/casper.rs\n  - casper/tests/util/rholang/runtime_manager_test.rs\n  - casper/tests/helper/test_node.rs\n  - node/src/rust/api/web_api.rs\n  - node/tests/epoch_spec.rs\n  - formal/rocq/chain_quarantine/theories/MainTheorem.v\n  - formal/tlaplus/chain_quarantine/ChainQuarantine.tla\nrefutation: formal/tlaplus/chain_quarantine/MC_ChainQuarantine.cfg\nconstruction: ChainQuarantine.MainTheorem.response_is_chain_value\nconstruction_assumptions: 0\nbinding: pending\nindependent_acceptance: pending\n```\n\n## Scope\n\n[Issue #1111](https://github.com/F1R3FLY-io/f1r3node-rust/issues/1111) concerns the source of the quarantine length returned by the epoch API.\nThe PoS contract returns quarantine length as the sixth field of `getConsensusParameters`.\nStartup adopts all six parameters from one strict query and one decoder.\nThe standalone `getQuarantineLength` getter remains available.\nThis changes the genesis contract: genesis must be regenerated.\nAn existing five-field response is rejected; there is no second-query fallback.\nThe existing legacy path for a completely absent consensus getter remains unchanged.\n\n## Required properties\n\n1. Startup reads the quarantine length at the approved block's post-state hash.\n2. The adopted shard configuration contains the chain value, even when the local setting differs.\n3. A running node returns that adopted value through the epoch API.\n   Finalized-block and explicit-block requests use the same source.\n4. Missing tuple fields, repeated results, non-integer fields, or out-of-range values produce an error.\n   Runtime execution errors propagate.\n5. Integer conversion preserves every value representable by the existing `i32` configuration field, including zero.\n6. Reading parameters does not change the stored chain state.\n\n## Verification\n\nThe HTTP regression must fail before the fix and pass afterward.\nThe runtime tests must read real genesis state and verify adoption over a different local configuration.\nBoundary tests must reject malformed query results and values outside the existing integer representation.\n\nThe original registration preceded implementation; this revision records the combined-query contract.\nThe [formal package](../../formal/rocq/chain_quarantine/README.md) records the model, theorem correspondence, and assumptions.\nIndependent acceptance is pending.\nPassing Rust tests alone does not discharge this claim.\n\n### Rust results\n\nThe original implementation recorded the following checks at commit\n`2b603d680e963e0bb7694dc3ad55264178482af9`.\nThe three HTTP regression tests failed before the production fix because the response used the local quarantine length.\nAll three pass after the fix.\n\n| Check | Result |\n| --- | --- |\n| Runtime unit tests, including malformed results and integer bounds | 8 passed |\n| Epoch HTTP regressions and existing validator-status regression | 4 passed |\n| Real-genesis consensus parameter reads and startup adoption | 5 passed |\n| Strict exploratory-query execution failure regression | 1 passed |\n| Existing quarantined-stake slashing regression | 1 passed |\n| Clippy for `casper` and `node`, all targets, warnings denied | Passed |\n| Workspace formatting check | Passed |\n| Local links in changed Markdown files and the linked issue URL | Passed |\n\nThe tests ran on `nightly-2026-02-09` through the repository test-lock wrapper with one Cargo build job.\nThese are focused checks, not a full workspace test run or a live multi-node deployment.\n\n### Formal status\n\nThe added TLA+ model passed its clean configuration with 210 distinct states.\nAll five negative controls exited with code 12 on their expected invariant.\nRocq 9.1.1 compiled the construction model and its kernel checker accepted the module.\nAll 14 theorem assumption sets were closed under the global context.\nThe CI gates now register these models and checks.\nThese results verify the models under the assumptions in the formal package.\nThe Rust binding results and independent review remain separate obligations.\n\n### Review follow-up\n\nThe prior [verification report](../cbc-evidence/runs/chain-quarantine-1212/report.json)\nand [source digests](../cbc-evidence/runs/chain-quarantine-1212/sources.sha256)\nidentify the follow-up proof package and decoder correction.\nThe decoder now rejects an integer combined with another Rholang process.\nIts new regression failed before that correction and passed afterward.\nThe formal gate inventory includes the new Rocq sources and detects changes to them.\n\nThe strict CbC discharge check still has unresolved claims for `casper/src/rust/casper.rs`.\nIts claim set retains `CLAIM-CASPER-BUFFER-001` and adds this claim.\nBoth claims require current evidence before that check can pass.\nThis package supplies refutation, construction, and proposed Rust binding evidence for the quarantine claim.\nIt does not provide independent maintainer acceptance or discharge the older buffer claim.\nThe implementation and the mandatory proof requirement therefore remain separate review items.\n\n### Combined consensus query\n\nThe current [verification report](../cbc-evidence/runs/chain-quarantine-1212-single-query/report.json)\nand [source digests](../cbc-evidence/runs/chain-quarantine-1212-single-query/sources.sha256)\nbind the six-field PoS contract and shared decoder.\nThe abstract models are unchanged; their projection onto the combined result is documented in the formal package.\nGenesis must be regenerated for this contract revision.",
  "adapter": "tlc-rocq-rust-binding",
  "status": "pending",
  "evidence": {
    "kind": "verification-report",
    "ref": "docs/cbc-evidence/runs/chain-quarantine-1212-single-query/report.json",
    "counterexample": null,
    "detail": "Fourteen Rust binding tests pass for the combined query. Historical model inputs are unchanged; correspondence is updated. Independent acceptance and the older buffer claim remain pending."
  },
  "waiver": null,
  "verified_at": "2026-12-01T06:45:30.279154Z",
  "claim_id": "CLAIM-CHAIN-QUARANTINE-LENGTH-001",
  "schema": "cbc-claim/v1",
  "verification_id": "c92fbd6b-4393-40a9-9c0e-59937c49ef6c",
  "inputs": {
    "artifact": "casper/src/rust/casper.rs",
    "source_sha256": "bb8333a4243be07cd3aa720f04369fd2deae9209da71573113a45f02b6840048",
    "claim": {
      "path": "docs/claims/chain-quarantine-length.md",
      "sha256": "f8d27694462cc89d9ca63a6a10e8dfa9c075c18cd81abcc1ebeaab492e0e0ea2"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/runs/chain-quarantine-1212-single-query/report.json": "6cb3134b42104e839caaf39402cdb77ea2f99f2484a75f0f7fd830ad962a9971"
  }
}
```


## Claim CLAIM-PROTOCOL-7-ADOPTION-001

```json
{
  "artifact": {
    "path": "casper/src/rust/casper.rs",
    "commit": "827c848418824b6e28b94d83befb299a48eb7e7b",
    "commit_is_base": true,
    "working_tree": true
  },
  "claim": "Normal startup adopts the approved version and sets the Protocol 7 policy limits.",
  "adapter": "tlc-rocq-rust-binding",
  "status": "discharged",
  "evidence": {
    "kind": "verification-report",
    "ref": "docs/cbc-evidence/protocol-7-pr-1118.md"
  },
  "tiers": {
    "refutation": "recorded",
    "construction": "recorded",
    "binding": "recorded"
  },
  "verified_at": "2026-12-03T15:55:59Z",
  "claim_id": "CLAIM-PROTOCOL-7-ADOPTION-001",
  "schema": "cbc-claim/v1",
  "verification_id": "634c8f50-c743-4a5b-8432-00803c27805c",
  "inputs": {
    "artifact": "casper/src/rust/casper.rs",
    "source_sha256": "383519451db749a64c30ccfdc2d6e8a0ffea1565b6105ce34d4c7f2d73fc19ae",
    "claim": {
      "path": "docs/claims/protocol-7-adoption.md",
      "sha256": "b041519602548ee976dd61c6bf27a59445a61aff685f95471da44de13d70a2e3"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/protocol-7-pr-1118.md": "7ebddb6e79af66bd6e0ddcbc680d32fa43f5cf5ba241f5c6bc8ecc5bec709788"
  }
}
```
