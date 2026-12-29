# HTTP deploy lookup verification

The [claim](../claims/http-deploy-lookup.md) concerns response construction in [Block API](../../casper/src/rust/api/block_api.rs) and [Web API](../../node/src/rust/api/web_api.rs). The [Rust tests](../../node/src/rust/api/deploy_grpc_service_v1.rs) use an in-memory block store and a local engine.

| Check | Evidence |
| --- | --- |
| Oracle calls | `deploy_lookup_skips_fault_tolerance_in_both_views` counts calls to `fault_tolerance_or_unknown` within the test task. On the original code at `1addc5e9`, summary reached it twice. Both views now have a zero-call assertion for each block state. A light block query is the positive control for an unfinalized block. |
| Response fields | The test compares the JSON for the second deploy in a block. It checks a pending deploy with a prior rejection even when the block is finalized. |
| Body reads | The canonical summary reads the body once. Full reads it once more for the report API's checks. The counter measures full body reads through `KeyValueBlockStore::get`, excluding signature probes during a scan. |
| Fallback and errors | The test covers an absent lifecycle entry, a missing canonical body, a mismatched signature, an unavailable report, an unknown signature and invalid hex. Membership in the selected body is checked before reading the lifecycle status, so the status lookup needs no second membership probe. |
| Transfers | `block_rpc_and_http_handlers_preserve_exact_amounts_from_cached_reports` checks the default HTTP deploy route against cached transfers. A separate empty report yields an empty array. |

Run `scripts/ci/run-tests.sh cargo test --locked -p node --lib rust::api::deploy_grpc_service_v1::tests::` to repeat these checks. This is Rust binding evidence. It does not measure CPU time or establish a bound on report replay.
