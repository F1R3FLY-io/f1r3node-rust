# CbC Evidence: rholang/src/rust/interpreter/reduce.rs

- **Status:** waived
- **Adapter:** waiver
- **Commit:** d4d0023db8
- **Verified:** 2026-12-10T22:26:27Z

Claim:

> (none)

```json
{
  "schema": "cbc-claim/v1",
  "claim_id": "PR1322-SEAL-INTERNING",
  "artifact": {
    "path": "rholang/src/rust/interpreter/reduce.rs",
    "commit": "d4d0023db8",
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
    "reason": "PR #1322 seal-interning changes (memoized seal entry in eval_cost_signed_term, stored_continuation_seal rewrite, origin_digest comparisons). Review: a memo hit skips only check_region_signature for signatures that name signers by index; that check charges no phlo (substitute_cost_signature keeps Signer and Compound values, signature_owner_among and held_or_signed are pure), its result depends only on the running record and the signer key, and only successful entries are stored. Entries are per run (funded_by scope) and keyed by the shared record, so play and replay cannot read another run's entry. stored_continuation_seal keeps the seals_recorded guard, the same to_proto encoding, the same origin digest (now cached on the record), and the same phlo-limit rule. Tests: casper/tests/v6/executor_spec.rs repeated_entries_of_one_deployment_seal_cost_the_same_and_replay_agrees (persistent receives fired 0-4 and 32 times plus chained contracts; first firing misses and later firings hit; every firing costs the same phlo; play and replay agree on comm and compute phlo, outcome, user log, and roots) and seal.rs an_entered_record_is_remembered_for_its_run_record_signers_kind_and_limit. Control: a panic on the hit branch fails the executor test with 1, 2, 3, 31, and 15 hits. Waiver because the CbC adapters cannot run a prover against .rs artifacts. PR #1327 seal-attribution timing (c57a3feb51): eval_cost_signed_term starts a membrane::AttributionSpan before the seal check and drops it before each body eval, on early returns, and on errors. The span reads the scoped MembraneMeter and, on drop, adds elapsed nanoseconds and one span to two atomic counters. It charges no phlo and changes no record, seal, or evaluation order; record.enter is still evaluated before the body. Only casper v6 record_envelope reads the counters, for the v6.envelope.time and accounting.seal-attribution histograms and the replayed-block log line, never for consensus data. Tests: membrane.rs span tests; casper/tests/v6/executor_spec.rs each_envelope_records_its_time_and_seal_attribution_in_play_and_replay and the memo test above pass with the spans in place.",
    "by": "1573697+jeffrey-l-turner@users.noreply.github.com",
    "at": "2026-12-10T22:26:27Z"
  },
  "verified_at": "2026-12-10T22:26:27Z",
  "verification_id": "e8a167c4-3ece-4074-a293-3805abf02815",
  "inputs": {
    "artifact": "rholang/src/rust/interpreter/reduce.rs",
    "source_sha256": "8acad58a5275b139f8b3bbf70c7827ae7b0263da1ef8e06b0a34e5c1935ba13d",
    "claim": null
  },
  "evidence_files": {}
}
```


## Claim CLAIM-REV-AMOUNT-256-001

```json
{
  "artifact": {
    "path": "rholang/src/rust/interpreter/reduce.rs",
    "commit": "e5b7a5ddf",
    "id": "rholang-src-rust-interpreter-reduce-rs"
  },
  "claim": "CLAIM-REV-AMOUNT-256-001 (docs/claims/rev-amount-uint256.md), stack payment part: stack_payees counts one RevAmount unit for each cost signature of a payee, and pay_stacks_from adds the units with checked_sum. The total is the exact sum, or the payment is refused before it writes a cell. For each payee list, the units and the total are the same as with the u64 arithmetic before the change.",
  "adapter": "embedded",
  "status": "pending",
  "evidence": {
    "kind": "property-and-regression-tests",
    "ref": "docs/work-logs/task-rev-amount-cbc-evidence-2026-12-15.md",
    "counterexample": null,
    "detail": "Binding tier only. New rev_stack tests compile amount_literal for 0, 2^256 - 1, 2^k - 1, 2^k, and 2^k + 1 (k = 1, 32, 63, 64, 127, 128, 160, 192, 255) and for random 256-bit amounts, and require amount_par, amount_arg, and stored_amount to give the same amount. Property tests compare checked_sum and saturating_add with BigUint addition. v6_genesis_wallets_spec (5), rev_genesis_spec (14), and signed_region_spec (13) pass. Mutants (a literal without the n suffix, two units for a repeated signature) fail these tests. No TLA+ model, Rocq theorem, or Kani harness covers the claim. Sampled tests do not cover the whole amount domain."
  },
  "waiver": null,
  "verified_at": null,
  "claim_id": "CLAIM-REV-AMOUNT-256-001",
  "schema": "cbc-claim/v1",
  "verification_id": "b30a1cf6-f545-4f4c-a9f8-4f50dda251b2",
  "inputs": {
    "artifact": "rholang/src/rust/interpreter/reduce.rs",
    "source_sha256": "ef05096be13e6add410abc1b2914b925183817afd98266af3324cd89c185a97b",
    "claim": {
      "path": "docs/claims/rev-amount-uint256.md",
      "sha256": "851fa3056b9b0c7a71d11f4a563b921069834874c4b15187be960bb07ef3d69a"
    }
  },
  "evidence_files": {
    "docs/work-logs/task-rev-amount-cbc-evidence-2026-12-15.md": "d29626729d99fe0f6cfdcd1b0ac061ef936a66b626fe071909d0c1fe6cf6cda6"
  }
}
```
