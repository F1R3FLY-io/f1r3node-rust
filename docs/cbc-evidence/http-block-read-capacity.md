# HTTP block read verification

The [claim](../claims/http-block-read-capacity.md) concerns live fault
tolerance calculations for a single block. These tests use an in-memory
block store, a DAG snapshot and a blocking worker.

## Request lifetime

The [worker tests](../../casper/src/rust/api/block_read.rs) use channels
to control the order of events.

- `block_read_refuses_abandoned_work_before_taking_a_slot` closes the
  receiver before admission. The worker returns an error and leaves the
  slot free.
- `block_read_stops_an_active_walk_when_the_client_goes_away` pauses a
  worker inside a calculation. The test drops the receiver and checks
  that the worker still holds the slot. The next traversal and expansion
  checks fail. The slot becomes available when the worker exits.

## HTTP and Block API results

The [node tests](../../node/src/rust/api/deploy_grpc_service_v1.rs)
exercise the HTTP router and the Block API.

- `block_read_saturation_preserves_lookup_errors_and_finalized_reads`
  holds both slots. Both views return HTTP 503 with `observer_busy` and
  `Retry-After: 1`. Invalid and unknown hashes retain HTTP 400 and 404.
  Finalized metadata still permits a successful read. After the test
  releases the slots, the unfinalized block also returns HTTP 200.
- `block_read_limits_only_live_oracle_work_and_preserves_results`
  compares scoped and unscoped block results for both finality states.
  It holds the only slot in a test semaphore. The scoped live calculation
  returns a busy error. The unscoped call still returns its original result.

## Reproduction

```bash
bash scripts/ci/run-tests.sh cargo test --release --locked --lib -p node -p casper block_read_
```

All four tests passed. This [discharge](../Glossary.md#discharge) covers the
listed cases. It does not establish a time bound for cancellation.
