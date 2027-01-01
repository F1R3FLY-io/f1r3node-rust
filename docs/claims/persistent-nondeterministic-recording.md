# Persistent sends to non-deterministic processes

## Claim

Play records the outcome of each call to a non-deterministic system process on the produce event and the COMM that the call's send logged, and on no other event. A persistent send (`!!`) is issued again each time it fires, so its calls can overlap. Replay takes each call's recorded COMM in trace order and returns the outcome recorded on it, so replay reproduces the deploy's cost and failure status without calling the process.

## Scope

- `rspace++/src/rspace/rspace/trace_log.rs` and `rspace++/src/rspace/rspace/ops_produce.rs`. A send that fires returns the log positions of its produce event and its COMM.
- `rspace++/src/rspace/rspace/ispace_impl.rs`. `update_produce` writes the outcome at those two positions only.
- `rholang/src/rust/interpreter/reduce.rs`. The outcome of each dispatch is recorded when the dispatch completes, in every branch of `continue_produce_process`. A persistent send's reissue and its errors do not remove the record.
- `rspace++/src/rspace/replay_rspace.rs`. A fired send reads its outcome from the `consume_replay_index` entry that the match removes. Equal COMMs are removed in trace order.

The claim does not change how a persistent produce is counted: persistent produces are not counted, as before. The claim does not cover sends that a deferred dispatch scope runs, because system processes are never deferred.

## Verification

The [verification report](../cbc-evidence/persistent-nondeterministic-recording.md) maps the claim to Rust regressions. No TLA+ model or Rocq proof covers the claim. The refutation and construction tiers are pending.
