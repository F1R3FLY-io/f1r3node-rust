# HTTP block body availability verification

The [claim](../claims/http-block-availability.md) covers the request path.
The [Block API](../../casper/src/rust/api/block_api.rs) checks the full hash before
lookup. `get_block_message` reads the body and checks DAG membership.
`check_block_availability` compares the stored hash with the requested hash and
returns before the block information path.

## Rust fixtures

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

The [router tests](../../node/src/rust/web/web_api_routes.rs) use a stub Web API.

- `block_availability_is_advertised_and_served_only_on_the_public_router` reads
  `/api-docs/openapi.json` from each router and calls the same probe on both.
  Only the public router lists the operation and returns HTTP 200. The admin
  router returns HTTP 404 with `endpoint_not_found`.
- `block_availability_disables_caching_on_path_rejection` checks that the public
  router returns HTTP 400, `invalid_path_parameter` and `Cache-Control: no-store`
  when the decoded hash contains invalid UTF-8.

## Results

Both router tests failed against the original handlers at
`3e4f2fca170b53d2f77fa1db93b6f0b9974ed9d8`. The admin schema listed the probe.
The response to `GET /api/block/%FF/availability` lacked the cache header.

All four tests passed on the sources below. Run
`scripts/ci/run-tests.sh cargo test --release --locked -p node --lib block_availability`.
These checks do not measure latency or establish a bound on body decoding cost.

| File | SHA-256 |
| --- | --- |
| `casper/src/rust/api/block_api.rs` | `9837723e90f40baa168ee8176aba0a51abe05b8a26ca028cf5d6bcfecaf3c21c` |
| `casper/src/rust/api/block_report_api.rs` | `2956fcbdbc08b24ebae3c5f0eef5c843e12faacdbe516b8ea735ae49ed8cd296` |
| `node/src/rust/api/deploy_grpc_service_v1.rs` | `25ddd444ac189e8ecd614ce245d490059b5ed41c3e2063d7773dfc7386ded1ea` |
| `node/src/rust/api/web_api.rs` | `f09b412d96c0338abb2f738c1367521a90fc564dc5b72ea95e9ff622bd812844` |
| `node/src/rust/web/routes.rs` | `e8746c0f23b8504e91a60902989daee23ff3b9b594b5edf1d59e2c67f42ac232` |
| `node/src/rust/web/shared_handlers.rs` | `18ed53ffab931882d8443cf5e23d8914b3d9acb541894ad1725244fe4fbfa33a` |
| `node/src/rust/web/web_api_docs.rs` | `08dfd1281433821a3391a74606f8eeceb2e1a9cea22760210388ecbb961e0d4e` |
| `node/src/rust/web/web_api_routes.rs` | `d7bc99963e34772f8300f66146b60550fad83b6b05feff4accc2fecb6f5f381d` |
