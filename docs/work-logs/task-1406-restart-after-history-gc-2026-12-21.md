---
task: restart-after-history-gc
branch: issue-1406
base_commit: 17e05477b
claim: CLAIM-PROTOCOL-7-ADOPTION-001
handoff_status: pending-maintainer-acceptance
next_steps:
  - The maintainer reviews the new source of the resource policy and the record, and accepts or rejects the record in the pull request for issue 1406.
  - After acceptance, record the acceptance and set the record status to discharged.
---

# A protocol 7 node restarts after the history GC swept its approved state

## Problem

On the testbed, `validator-set-shrink` stopped in its restart phase. Two validators did not start again after the history GC. Each one failed with `Missing trie node` directly after it verified the on-chain token metadata.

`hash_set_casper` in `casper/src/rust/casper.rs` reads the chain parameters at the post-state of the last finalized block. The resource policy of protocol 7 was the exception. The function read it at the post-state of the stored approved block. That block is the genesis block on a validator that started the shard. The history GC sweeps the genesis state when the retention floor passes it, so the read failed and the node did not start.

The first change on this branch does not cover this failure. It keeps the state that a running executor reads.

## Change

- `hash_set_casper` reads the resource policy at the post-state of the last finalized block. The history GC always retains this state.
- The warning for a state without a policy names the last finalized state.
- The claim [Protocol 7 adoption](../claims/protocol-7-adoption.md) states the source of the policy.

The genesis ceremony writes the policy. The change does not add a way to replace it, so both states give the same policy.

## Tests

`multi_node::v6_order_then_execute::a_protocol_7_node_restarts_after_history_gc_swept_its_stored_approved_state` runs three protocol 7 validators until the finalized state leaves the genesis state. It runs three GC passes and checks that the approved state is not readable. It then calls `hash_set_casper` with the stored approved block. The node must start with the same phlo limit and the same canonical chain length.

The mutant that reads the policy at the approved state fails this test with `MissingNode`, the error of the testbed.

## Evidence limits

- The evidence is the binding tier only. The formal models do not include the state that supplies the policy.
- The earlier evidence for the claim binds the earlier source and the earlier claim text. The record is therefore pending.

## Review of 2026-12-21

### P1: the GC pass stops when it cannot read an executor root

`live_roots` skipped a canonical position when a read gave no value. The LMDB store changed a read error into no value. An incomplete set of live roots let the GC pass sweep a state that the executor still needs.

- `RecordStore` has two new read methods, `canonical_at_checked` and `executed_checked`. They return the read error. The LMDB store implements both methods.
- `live_roots` returns an error when a position or its root in the canonical suffix is missing or unreadable.
- `LiveRoots::live_roots` and `retain_roots` return this error. `prune_history_once` stops before it moves the cold store retention or sweeps the history.

Tests:

- `v6::core::tests::live_roots_fail_when_a_canonical_root_in_the_suffix_cannot_be_read` removes or breaks the root of one fixed block. `live_roots` must fail while that block is in the suffix and must succeed after the LFB passes it.
- `multi_node::v6_order_then_execute::history_gc_stops_when_a_root_of_the_executor_suffix_cannot_be_read` deletes the root row of a block above the LFB on a running node. Three GC passes must fail. The approved state must stay readable. After the row returns, three passes must succeed.

### P2: the restart test uses a policy that is not the default

`GenesisBuilder::with_policy` installs a given resource policy. The restart test installs a policy with a demand cap of 2,000,000 and an envelope limit of 7. The node restarts with a configuration that permits more: a phlo limit of 50,000,000 and 500 deploys for each block. The test checks that the policy at the LFB is the given policy, and that the restarted node uses its two limits.

### Mutants

| Mutant | Result |
| --- | --- |
| `live_roots` skips a missing position or root | The unit test and the multi-node GC test fail. |
| `prune_history_once` ignores the error of `live_roots` | The multi-node GC test fails. |
| Startup uses the default policy in place of the stored policy | The restart test fails. |

### Checks

- `cargo fmt --all -- --check` and `cargo clippy -p casper -p node --all-targets -- -D warnings` pass.
- `casper` library tests: 1058 passed.
- `casper` `mod` tests: all pass, except `validators_agree_on_racing_blocks_without_merging_or_replaying_on_the_consensus_path`. That test also fails on the base commit in a local debug build and passes in CI.

## Review of 2026-12-23 on #1485

### P2: a malformed executor root stops the GC pass

`LiveRoots::live_roots` in `v6/engine.rs` returns an error when a live root does not have 32 bytes. Before, the engine wrapped the bytes as a hash without a length check, and the mark walk skipped the unknown trie entry. `prune_history_once` stops before it moves the cold store retention or sweeps the history.

`history_gc_stops_when_a_root_of_the_executor_suffix_cannot_be_read` now also writes the root row of the lost block with one byte less. Three GC passes must fail, and the original state must stay readable.

### P3: the genesis cache key includes the resource policy

The key of the shared genesis cache is the genesis parameters and the effective policy: the given policy, or the default policy for a protocol 7 genesis. A genesis with a custom policy and a genesis with the default policy no longer share a cache entry.

`the_genesis_cache_keeps_a_custom_policy_apart_from_the_default_one` builds both genesis blocks with the same parameters through the cache, starts a node on each one, and reads the policy at the genesis state.

### P2: evidence digest

The evidence binding uses the SHA-256 of this work log after this section. The claim stays pending until the maintainer accepts it.

### Mutants

| Mutant | Result |
| --- | --- |
| The engine accepts a root of any nonzero length | `history_gc_stops_when_a_root_of_the_executor_suffix_cannot_be_read` fails |
| The cache key leaves out the policy | `the_genesis_cache_keeps_a_custom_policy_apart_from_the_default_one` fails |

### Checks

- `cargo fmt` and `cargo clippy -p casper --all-targets -- -D warnings` pass.
- `v6::core::tests::live_roots_*` pass.
- `history_gc_*`, `the_genesis_cache_*` and `a_protocol_7_node_restarts_*` in `multi_node::v6_order_then_execute` pass.
