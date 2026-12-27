# CbC Evidence: rholang/src/rust/interpreter/reduce.rs

- **Status:** waived
- **Adapter:** waiver
- **Commit:** 5d49c7d0df
- **Verified:** 2026-12-10T22:20:09Z

Claim:

> (none)

```json
{
  "artifact": {
    "path": "rholang/src/rust/interpreter/reduce.rs",
    "commit": "5d49c7d0df",
    "id": "rholang-src-rust-interpreter-reduce-rs"
  },
  "claim": "",
  "adapter": "waiver",
  "status": "waived",
  "evidence": {
    "kind": "waiver",
    "ref": null,
    "counterexample": null,
    "detail": "explicit waiver"
  },
  "waiver": {
    "reason": "PR #1322 seal-interning changes (memoized seal entry in eval_cost_signed_term, stored_continuation_seal rewrite, origin_digest comparisons). Review: a memo hit skips only check_region_signature for signatures that name signers by index; that check charges no phlo (substitute_cost_signature keeps Signer and Compound values, signature_owner_among and held_or_signed are pure), its result depends only on the running record and the signer key, and only successful entries are stored. Entries are per run (funded_by scope) and keyed by the shared record, so play and replay cannot read another run's entry. stored_continuation_seal keeps the seals_recorded guard, the same to_proto encoding, the same origin digest (now cached on the record), and the same phlo-limit rule. Tests: casper/tests/v6/executor_spec.rs repeated_entries_of_one_deployment_seal_cost_the_same_and_replay_agrees (persistent receives fired 0-4 and 32 times plus chained contracts; first firing misses and later firings hit; every firing costs the same phlo; play and replay agree on comm and compute phlo, outcome, user log, and roots) and seal.rs an_entered_record_is_remembered_for_its_run_record_signers_kind_and_limit. Control: a panic on the hit branch fails the executor test with 1, 2, 3, 31, and 15 hits. Waiver because the CbC adapters cannot run a prover against .rs artifacts.",
    "by": "1573697+jeffrey-l-turner@users.noreply.github.com",
    "at": "2026-12-10T22:20:09Z"
  },
  "verified_at": "2026-12-10T22:20:09Z",
  "verification_id": "3e8c4a79-0a38-4225-bfe2-0615ec050db4",
  "inputs": {
    "artifact": "rholang/src/rust/interpreter/reduce.rs",
    "source_sha256": "da1506363dc6fe547abacc79236b4f23a0eb1171506911cc0fee0d9ea9c1883d",
    "claim": null
  },
  "evidence_files": {}
}
```
