# CbC Evidence: casper/src/rust/api/block_api.rs

This merge combines the `ca-canary` target resolver with protocol-aware exploratory execution. The selected block supplies the protocol for the [execution attempt](../Glossary.md#execution-attempt).
The [balance query](../claims/balance-query-block-reuse.md) and [protocol 7 state reads](../claims/protocol-7-state-read.md) are discharged against this merged source. Their current [balance-query report](balance-query-block-reuse-merge-20261215.md) and [state-read report](protocol-7-state-read-merge-20261215.md) record the verification.
The [deploy reconciliation](../claims/deploy-reconciliation.md) record retains its earlier waiver. The merge does not change the reconciliation path.

## Merge verification on 2026-12-15

The merged Block API source has SHA-256 `a8a77a36d96253faa491b8da0e39bf13b5b57014ead31a3a0ab8cc6e94db224f`. The new resolver passes one verified block to `run_exploratory`. That method passes the block's protocol version to `play_exploratory_deploy_for_protocol`.

The following local tests passed:

| Test | Result |
| --- | --- |
| `api::state_query_reads_spec` | 4 passed, 0 failed in debug and release builds |
| [Protocol 7 exploratory API](../../casper/tests/multi_node/v6_order_then_execute.rs): `protocol_7_exploratory_api_preserves_stored_origins_and_state` | 1 passed in debug and release builds |
| [Stored-origin runtime](../../casper/tests/util/rholang/runtime_manager_test.rs): `exploratory_deploy_preserves_nested_stored_origins_without_committing` | 1 passed |
| [Protocol 7 attested state](../../casper/tests/multi_node/v6_order_then_execute.rs): `protocol_7_exposes_attested_data_continuations_and_a_completed_verdict` | 1 passed |

The two protocol 7 network tests emitted background task-cancellation warnings as their fixtures ended.

`cbc discharge --strict` reports zero gaps for this artifact. The balance-query and state-read claims are discharged. The prior deploy-reconciliation waiver remains in force.

## Claim CLAIM-BALANCE-QUERY-BLOCK-REUSE-001

```json
{
  "artifact": {
    "commit": "e06e81fa",
    "working_tree": true,
    "merge_head": "0c9f0d29",
    "path": "casper/src/rust/api/block_api.rs"
  },
  "claim": "# Balance-query block reuse\n\n## Claim\n\nSuccessful balance queries and other exploratory-deploy callers resolve, read, and decode the selected block body once per request. Deploy-signature verification, state-retention checks, execution limits, and validator restrictions remain in place. Block-hash syntax and block-body availability errors are classified before the exploratory capacity check.\n\n## Scope\n\nThe claim covers HTTP balance queries and the other exploratory-deploy callers through [Web API](../../node/src/rust/api/web_api.rs), `BlockAPI::exploratory_deploy`, `resolve_exploratory_target`, `get_block_message`, and `run_exploratory` in [Block API](../../casper/src/rust/api/block_api.rs). It covers latest-finalized targets and explicit targets, including resolvable hash prefixes.\n\nThe balance term and parameters enter the existing runtime method against the selected block's post-state. The request keeps one verified body. It does not cache blocks between requests or pin state against pruning. A pruning race can still produce the existing translated error during an [execution attempt](../Glossary.md#execution-attempt).\n\n## Verification\n\nThe [verification report](../cbc-evidence/balance-query-block-reuse.md) maps the claim to Rust regressions and source review. It does not claim a new TLA+ or Rocq proof, or discharge the historical deploy-reconciliation claim.\n",
  "adapter": "rust-regression",
  "status": "discharged",
  "evidence": {
    "kind": "rust-binding-tests",
    "ref": "docs/cbc-evidence/balance-query-block-reuse-merge-20261215.md",
    "detail": "Merged-source release regressions and source correspondence recorded in the report"
  },
  "verified_at": "2026-12-15T17:12:49Z",
  "claim_id": "CLAIM-BALANCE-QUERY-BLOCK-REUSE-001",
  "schema": "cbc-claim/v1",
  "verification_id": "7560b9a6-afd2-449a-9a5d-bb26f581816e",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "a8a77a36d96253faa491b8da0e39bf13b5b57014ead31a3a0ab8cc6e94db224f",
    "claim": {
      "path": "docs/claims/balance-query-block-reuse.md",
      "sha256": "4a3b5f3e4e5140de6424f212089dc9d3638cd248a3816504792761c2516fc595"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/balance-query-block-reuse-merge-20261215.md": "e6ac194102479bf51294d08bc27976f78897c48cff578c9c419a7a45c5c4b5ff"
  }
}
```

## Claim CLAIM-DEPLOY-RECONCILIATION-001

```json
{
  "artifact": {
    "path": "casper/src/rust/api/block_api.rs",
    "commit": "528766daf",
    "id": "casper-src-rust-api-block-api-rs"
  },
  "claim": "Signed reconciliation checks identity and reads the adopted floor. Signature-only requests use the register.",
  "adapter": "waiver",
  "status": "waived",
  "evidence": {
    "kind": "waiver",
    "ref": null,
    "counterexample": null,
    "detail": "explicit waiver"
  },
  "waiver": {
    "reason": "PR #1307 changes only the exploratory runtime selection in this file: an exploratory deploy uses the protocol version of its block (block_api.rs:2622-2637). Deploy reconciliation, its identity check, the adopted floor, and the register reads are unchanged. The claim record was already pending at merged ca-canary 5f7b930c1, and its evidence is unchanged.",
    "by": "516519+dylon@users.noreply.github.com",
    "at": "2026-12-14T21:55:10Z"
  },
  "verified_at": "2026-12-14T21:55:10Z",
  "claim_id": "CLAIM-DEPLOY-RECONCILIATION-001",
  "schema": "cbc-claim/v1",
  "verification_id": "3b3d10df-732e-4b73-848e-186bd4253405",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "7bd1f17a29b1e649435a528d6100bee14244f5595214e11a89dfa3b7f509b0d0",
    "claim": {
      "path": "docs/claims/deploy-reconciliation.md",
      "sha256": "aaade0deafda4545fce67f39e78ef49f6faea6aeeb4012de3035ebdce9b949d6"
    }
  },
  "evidence_files": {}
}
```

## Claim CLAIM-PROTOCOL-7-STATE-READ-001

```json
{
  "artifact": {
    "commit": "e06e81fa",
    "working_tree": true,
    "merge_head": "0c9f0d29",
    "path": "casper/src/rust/api/block_api.rs"
  },
  "claim": "# Protocol 7 state reads\n\nClaim ID `CLAIM-PROTOCOL-7-STATE-READ-001`.\n\nFor a held, validated protocol 7 block with available state, the [Block API](../../casper/src/rust/api/block_api.rs) reads data and continuations for the requested names at the block's attested root.\nThe block can carry an empty deploy log.\nA protocol 7 block carries an empty pre-state hash, and its post-state hash is the attested root.\nFor a protocol 7 block, `proto_util::pre_state_hash` selects the post-state hash, so a read at the pre-state uses the attested root.\nProtocol 1 retains its log filter. It reads the selected pre-state or post-state root for a matching log.\n\nThe property applies to any name and any valid attested root.\nThe trusted inputs are the [validated block format](../../casper/src/rust/v6/validity.rs) and the runtime's lookup at the supplied root.\nThe claim covers the root and read decision, with binding tests at the public Block API.\nSee the [verification package](../../formal/rocq/protocol7/README.md).\n",
  "adapter": "tlc-rocq-rust-binding",
  "status": "discharged",
  "evidence": {
    "kind": "verification-report",
    "ref": "docs/cbc-evidence/protocol-7-state-read-merge-20261215.md",
    "detail": "TLC, Rocq kernel and assumptions, and release Rust bindings recorded in the report"
  },
  "tiers": {
    "refutation": "recorded",
    "construction": "recorded",
    "binding": "recorded"
  },
  "verified_at": "2026-12-15T17:12:49Z",
  "claim_id": "CLAIM-PROTOCOL-7-STATE-READ-001",
  "schema": "cbc-claim/v1",
  "verification_id": "e50d6df2-016e-4672-8124-cc889cfa54b6",
  "inputs": {
    "artifact": "casper/src/rust/api/block_api.rs",
    "source_sha256": "a8a77a36d96253faa491b8da0e39bf13b5b57014ead31a3a0ab8cc6e94db224f",
    "claim": {
      "path": "docs/claims/protocol-7-state-read.md",
      "sha256": "71eef62957e9f23c04c286d88dfed327cef17f6ffadbc2649decc25f91edb7e4"
    }
  },
  "evidence_files": {
    "docs/cbc-evidence/protocol-7-state-read-merge-20261215.md": "faff887b244d4c2e1f890f65cc7b4aeaaf4f1ab195c515afcd913585e8028f53"
  }
}
```
