# Claims: deploy admission and expiry records

```yaml
claim_id: CLAIM-DEPLOY-POOL-LIMITS-001
artifacts:
  - block-storage/src/rust/deploy/key_value_deploy_storage.rs
  - block-storage/src/rust/deploy/deploy_record_quarantine.rs
  - casper/src/rust/engine/multi_parent_casper/block_admission.rs
  - casper/src/rust/casper_conf.rs
  - node/src/rust/web/shared_handlers.rs
status: pending
adapter: agentic
mechanization: none
references:
  - https://github.com/F1R3FLY-io/f1r3node-rust/issues/710
```

The deploy store bounds its stored records by count and encoded bytes.
The records of a store are its legacy deploy records and its offered deploy envelopes, and one set of totals counts both.
The check and the insert run under the store lock that every insert, deletion, and quarantine move takes, so concurrent submissions cannot exceed a limit.
Only a deletion that removed the record, or a quarantine move, releases its charge.
The totals after a restart include every stored record, even above lowered limits, and no record is deleted to meet a limit.
A record larger than the byte limit and a full pool have distinct HTTP refusals.
Duplicate detection precedes both refusals.
A deploy refused by the limit check before the lifecycle write produces no pool insertion, lifecycle row, or proposal signal.
A deploy refused at the insert produces no pool insertion or proposal signal. Its lifecycle row settles to the deploy's actual outcome.
An offered deploy submitted through `/deploy/offered` or gRPC gets the same refusals.

```yaml
claim_id: CLAIM-DEPLOY-EXPIRY-001
artifacts:
  - block-storage/src/rust/dag/block_dag_key_value_storage.rs
  - block-storage/src/rust/dag/deploy_lifecycle_types.rs
  - casper/src/rust/engine/multi_parent_casper/block_admission.rs
  - casper/src/rust/finality/deploy_lifecycle.rs
status: pending
adapter: agentic
mechanization: none
references:
  - https://github.com/F1R3FLY-io/f1r3node-rust/issues/710
```

Admission opens the lifecycle row of an offered deploy before the pool insert.
A deploy that no block carries settles `Expired` past its window end plus the citability horizon, whether or not the local validator creates blocks.
Admission never reopens a row behind a terminal record.
Rows persist across restart.

An Expired verdict rests on premise P-late, which this claim records.
Once the verdict basis is above the bound, no carrier outside the closure of the basis enters the closure of a later LFB.
Equivalently, every carrier that this node does not yet hold has a height of at most `valid_after` plus the deploy lifespan.
Validation bounds the floor of a carrier, not its height (`Validate::transaction_expiration`), so validation does not establish the premise.
On protocol 6 the register reads the first persisted status of each envelope, and it never writes Expired for an envelope with an Included status.
`formal/rocq/finalized_floor/theories/SettledStateWalk.v` proves both results without axioms (`status_never_expires_an_executed_deploy`, `expired_safe_under_p_late`), and `expired_unsafe_without_p_late` is the control without the premise (DR-142).

The independent API submission limit is disabled by default and requires an explicit positive value.
When enabled, HTTP and both gRPC services share this limit before decoding deploy bodies.
Excess submissions receive the existing admission-busy response without waiting for a permit.
Blocking submission work keeps its permit after client cancellation until completion or unwinding.
Queries and peer block processing do not take submission permits.

The [specification](../specs/deploy-admission.md) defines the bounds and test scenarios.
The claims remain pending until review accepts the test evidence.
