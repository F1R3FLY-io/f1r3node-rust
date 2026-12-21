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
