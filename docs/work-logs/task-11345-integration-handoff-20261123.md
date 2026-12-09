# Task 11345: authoritative integration handoff

Task 11345 supplies this record under its 2026-11-01 amendment.
The amendment limits the leaf to the authoritative target, existing merge result, and exact remaining integration slice.
This record does not perform or claim a merge.

Task 11343 still owns the actual forward merge.
It sits under task 10069 and the overall integration task 9930.
Task 11346 owns the affected regression checks.
Closing the record leaf does not close those implementation requirements.

This distinction clarifies the ownership shorthand in the [task 11344 report](task-11344-cost-forward-delta-20261123.md).
The task 11344 inventory and its recorded hashes remain unchanged.

## Authoritative target and existing result

Task 9930 names `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang` as the authoritative target.
The target branch is `feature/f1r3lang-mettail-only`.
Its current pinned commit is `db0ea930a9271194f1372cedf68c685cde69cd9c`.
The old integration worktree at `29b729551fbbf3a5e84365eb81ede8e2bdd4f5d1` is obsolete under task 9930.

The target already contains merge `ae35ec0322a712dd9abaaa9f04df06234f9b7327`.
That merge incorporates cost commit `4c58a925f2b63e4aa3721383a0b885e2f330a145` after the earlier integration checkpoints.
Task 9930 progress 23744 records the existing result and its validation limits.
Those merges must not be repeated.

## Exact remaining slice

| Input | Immutable commit |
| --- | --- |
| Original source baseline | `37730e1ff6efe7cd7786b2ca1eea8b5571e43695` |
| Last integrated cost ancestor | `4c58a925f2b63e4aa3721383a0b885e2f330a145` |
| Current committed cost source | `d94cec67fedd80db4463a4fbf2084c28bd1a63e1` |
| Authoritative target | `db0ea930a9271194f1372cedf68c685cde69cd9c` |

The remaining slice is `4c58a925f2b63e4aa3721383a0b885e2f330a145..d94cec67fedd80db4463a4fbf2084c28bd1a63e1`.
It contains 973 commits, 33 first-parent steps, and 1,381 file records with rename detection.
The [task 11344 machine inventory](task-11344-cost-forward-delta-20261123.json) lists every changed file and the 299 overlapping paths.
Its SHA-256 is `b867a8d5ac85ce193c58f80fcc8b46b06cc17307ac20f19d548ba01b00e4d7bf`.

The source worktree's unfinished merge and dirty content remain excluded.
Only committed source objects form this slice.
Task 11343 must recheck the source and target pins before implementation.
A newer source commit requires an updated delta record.
Task 9930 requires semantic review of each overlap and forbids broad `ours` or `theirs` resolution.

## Native replay prerequisites

These are implementation handoffs within existing ownership.
This record does not create tracker dependencies or change scheduling gates.

| Existing owner | Required handoff |
| --- | --- |
| 11343, under 10069 and 9930 | Integrate the pinned source semantics while preserving the target's frontend, DDL, FLT, and Resting semantics |
| 11346 | Record scoped checks for the resulting integration, including cost, epoch, frontend, OSLF, and Regex behavior |
| 10778 | Complete the authenticated RSpace Resting transition and accepting replay path within the integrated mechanism |
| 10779 | Retain applicable exact source revalidation while reconciling historical host-work premises with DR-131 |
| 12038 | Complete checked V3 evidence consumption and Casper rig/cache binding, with actual replay and post-state equality checks |

DR-132 removes `deterministic_reduction.rs` and selects native replay rows by exact source occurrence.
DR-134 and DR-135 replace body-only execution with offered execution and owner funding.
The integrated replay service must supply those semantics before a new Resting consumer uses it.
The committed source does not supply a completed Resting V3 consumer.
The missing consumer remains task 12038's obligation.

DR-131 already removed host-work metering from the target.
Older task wording does not authorize restoring it.
Existing proof receipts must match the integrated source and its applicable premises before production changes.
The exact Resting assignment, epoch refusal, complete evidence, and post-state equality requirements remain unchanged.

## Scoped checks for this record

Read-only Git checks confirmed both branch pins remain unchanged from task 11344.
The common ancestor remains `4c58a925f2b63e4aa3721383a0b885e2f330a145`.
The prior merge is an ancestor of the target.
The current source tip is not an ancestor of the target.
These checks establish that a committed integration slice remains.

No source code, upstream worktree, index, branch, or merge state changed.
No build, proof run, commit, task status change, or final completion audit occurred.
The remaining merge and regression work stays open under its existing owners.
