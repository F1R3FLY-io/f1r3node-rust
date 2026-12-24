# HTTP block body availability verification

The [claim](../claims/http-block-availability.md) covers the request path.
The [tests](../../node/src/rust/api/deploy_grpc_service_v1.rs) use a local engine,
an in-memory block store and a DAG snapshot.

- `block_availability_skips_fault_tolerance_transfers_and_reports` calls the
  [Web API](../../node/src/rust/api/web_api.rs) ten times for the same unfinalized
  block. It checks ten body reads and zero calls to `fault_tolerance_or_unknown`,
  `enrich_transfers` and [`block_report_with_permit`](../../casper/src/rust/api/block_report_api.rs).
  The report counter covers both cache reads and requests that could trigger replay.
  Summary exercises the oracle. Full exercises all three counters.
- `block_availability_http_checks_body_and_dag_and_preserves_errors` uses the HTTP
  router to check both finality states, invalid hashes, unknown blocks, stored bodies
  outside the DAG, mismatched hashes, unreadable bodies and missing bodies at and
  above the prune floor.

Run `scripts/ci/run-tests.sh cargo test --release --locked -p node --lib block_availability`.
These checks do not measure latency or establish a bound on body decoding cost.
