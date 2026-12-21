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
    "commit": "17e05477b",
    "id": "casper-src-rust-casper-rs"
  },
  "claim": "CLAIM-PROTOCOL-7-ADOPTION-001 (docs/claims/protocol-7-adoption.md): normal startup adopts the approved version and sets the protocol 7 policy limits. It reads the resource policy at the post-state of the last finalized block, which the history GC retains.",
  "adapter": "embedded",
  "status": "pending",
  "evidence": {
    "kind": "regression-tests",
    "ref": "docs/work-logs/task-1406-restart-after-history-gc-2026-12-21.md",
    "counterexample": null,
    "detail": "Binding tier only for the new source of the policy. One protocol 7 regression test in v6_order_then_execute.rs starts a node from its stored approved block after the history GC swept that state. The mutant that reads the policy at the approved state fails it with MissingNode. The formal models do not include the state that supplies the policy. The earlier evidence in docs/cbc-evidence/protocol-7-pr-1118.md binds the earlier source and claim text."
  },
  "waiver": null,
  "verified_at": null,
  "claim_id": "CLAIM-PROTOCOL-7-ADOPTION-001",
  "schema": "cbc-claim/v1",
  "verification_id": "e55a2ee1-54cc-48be-9ce6-3d7145a4eb63",
  "inputs": {
    "artifact": "casper/src/rust/casper.rs",
    "source_sha256": "ee894b9030ea755e0dfd33688a347fabdc3bca65e9efa1483a40590df8903757",
    "claim": {
      "path": "docs/claims/protocol-7-adoption.md",
      "sha256": "3dda6b47f5868fb4d79c040c9ef834b29767825bd476ab672d57cdb342e78b32"
    }
  },
  "evidence_files": {
    "docs/work-logs/task-1406-restart-after-history-gc-2026-12-21.md": "9ec622816eb97e4448c17ec2fb15f48bbd162fe19f441805ce5f90acf9fa59ee"
  }
}
```
