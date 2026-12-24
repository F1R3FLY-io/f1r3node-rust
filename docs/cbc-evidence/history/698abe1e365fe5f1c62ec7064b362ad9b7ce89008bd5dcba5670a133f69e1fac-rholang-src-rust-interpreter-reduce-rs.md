# CbC Evidence: rholang/src/rust/interpreter/reduce.rs

- **Status:** waived
- **Adapter:** waiver
- **Commit:** d4d0023db8
- **Verified:** 2026-12-10T22:26:27Z

Claim:

> (none)

```json
{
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
