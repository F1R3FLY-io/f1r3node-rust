# Retry frontier search

## Claim

In the [regression cases](../cbc-evidence/retry-frontier-search.md), the
[block creator](../Glossary.md#block-creator) returns the same coverage
decision or first storage error as an independent breadth-first search for
each eligible pair. It reads fewer parent lists when different old messages
share history. The claim covers these Rust tests on stable DAG metadata.

## Coverage

[The proposer](../../casper/src/rust/blocks/proposer/block_creator.rs)
checks the [retry gate](../Glossary.md#retry-gate) before it checks
[merged-frontier retry packaging](../Glossary.md#merged-frontier-retry-packaging).
One selected parent must cover all applicable
[latest messages](../casper/GLOSSARY.md#latest-message). Each parent starts
with its own set of checked hashes. Invalid targets and references from
other validators still pass through the same filter before deduplication.
The first uncovered target ends the check for that parent. An error ends
the operation. The [retry frontier lease](../casper/GLOSSARY.md#retry-frontier-lease)
applies per deploy only after every parent fails to cover the frontier.

## Reuse within one proposal

Assume a given height or parent lookup has the same result throughout the
check. The [reference search](../../block-storage/src/rust/dag/block_dag_key_value_storage.rs)
tests the target hash before it prunes a branch at or below the target
height. It adds all parents in storage order.

- **Same parent.** When the search finds its target, it can keep that block
  at the head of the queue. It resumes only if it pruned no branch and each
  expanded block lies strictly above the next target. A fresh search would
  expand the same prefix and reach the same queue and visited set.
- **Earlier match.** If the search reaches a watched hash before any prune
  and every earlier expansion lies strictly above its height, a fresh search
  for that hash would follow the same prefix. Merely adding the hash to the
  queue gives no such result. Earlier entries can still fail.
- **Different parents.** A stored answer requires the same target and the
  same complete queue in the same order. Each earlier block passed its
  lookup and target check. Its successors under the height rule are either
  earlier blocks or already in this queue. Starting from the queue alone can
  therefore revisit earlier blocks, but these visits cannot add a new
  successor, find the target or produce an error. Removing them leaves the
  order of all other visits intact. This is why the previous visited sets
  can differ.

The search stores only completed answers. A miss continues the ordered
walk. The search makes no speculative storage reads. A later transient
failure of a previously successful read falls outside the stable lookup
assumption.

## Later convergence

Two tips can reach the same queue after different numbers of visits.
The search checks the height of the first pending block after it checks
that block for equality with the target. During the first 16 discoveries
it considers each queue. Afterward it considers queues whose first block
has a height divisible by 16. The same block has the same height on both
walks, even when the tips start at different heights.

Height only determines when to look for an answer. The target and the
entire ordered queue must still match. If two walks share no sampled
queue, both can still traverse the full history.

## Bounds

The search keeps at most one ordinary queue and visited set. These can grow
with the history. It watches hashes from the first 64 justifications.
A walk saves at most 32 queues of at most eight hashes each. The proposal
stores at most 256 answers. When a limit prevents reuse, the walk continues.
The proposer drops all search state at the end of the coverage check.
It creates none without retry candidates.
