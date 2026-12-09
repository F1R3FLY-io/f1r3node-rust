# Task 11344: committed cost delta

This record classifies committed changes for task `f1r3lang-cost-forward-delta-classification`.
It supplies the source inventory for task 11345.
It does not perform a merge or a completion audit.

The [machine record](task-11344-cost-forward-delta-20261123.json) contains the complete file inventories, Git checks, commit records, and source hashes.
All source content comes from immutable Git objects.
The source worktree's index and working files are excluded.

## Pinned inputs

| Role | Commit | Location or branch |
| --- | --- | --- |
| Original source | `37730e1ff6efe7cd7786b2ca1eea8b5571e43695` | Original integration baseline |
| Current committed source | `d94cec67fedd80db4463a4fbf2084c28bd1a63e1` | `feature/cost-accounted-rho` |
| Authoritative target | `db0ea930a9271194f1372cedf68c685cde69cd9c` | `feature/f1r3lang-mettail-only` |
| Common ancestor | `4c58a925f2b63e4aa3721383a0b885e2f330a145` | Last integrated cost documentation commit |
| Local remote-tracking reference | `1b5a92f13ca7e23605150aa66fd795a36a7ae8f1` | `origin/feature/cost-accounted-rho` |

Task 9930 names `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang` as the authoritative target.
The cost source is `[WORKSPACE_ROOT]/f1r3node-rust`.
The older `f1r3node-rust-cost-rho-integration` worktree remains at `29b729551fbbf3a5e84365eb81ede8e2bdd4f5d1`.
Task 9930 marks that worktree as obsolete.

The source worktree has 2,162 tracked dirty paths at inspection.
Its unfinished merge names `0380cbbd494cf8d1194d20830036fa56d8109c3d` in `MERGE_HEAD`.
Neither the dirty content nor the unfinished merge forms part of this source pin.
No fetch, merge, index write, or upstream file write occurred.

## Existing integration

The original source is an ancestor of both pins.
The current source is not an ancestor of the target.
The source contains 1,537 commits after the original baseline.
The common ancestor accounts for 564 of those commits.
The remaining source range contains 973 commits and 33 first-parent steps.

| Existing merge | Integrated source or result |
| --- | --- |
| `e5102e945e21dd6e78e2ae73ef48ed71304238bc` | Original snapshot checkpoint through `29b729551` |
| `aed9f44275b89fd1937f685bec19228b64e1e61f` | Cost source through `dd03e0f0ccf7af364dca934f8523664ec5e95af1`, with F1R3Lang integration |
| `b45659ae29b364c6033c93260e1f98cd2ffa1d26` | DR-131 host-work removal through `75de2dc396c79424ed608eab40c312243f31c2a9` |
| `ae35ec0322a712dd9abaaa9f04df06234f9b7327` | DR-131 documentation through the current common ancestor |

Task 9930 progress 23744 records the prior merge checks and their limits.
Those historical results do not validate the remaining delta.
Task 11345 must not repeat the completed merges.

## Remaining file classification

The remaining range is `4c58a925f2b63e4aa3721383a0b885e2f330a145..d94cec67fedd80db4463a4fbf2084c28bd1a63e1`.
It has 1,381 file records with rename detection.
The diff contains 165,557 inserted lines and 25,401 deleted lines.
Without rename detection, 299 paths changed on both sides.
An overlap identifies required review and does not establish a textual merge conflict.

| Review domain | File records | Responsibility |
| --- | ---: | --- |
| Cost, consensus, and runtime | 674 | Preserve upstream cost and consensus semantics across target mechanisms |
| Frontend with cost syntax overlap | 8 | Preserve F1R3Lang frontend semantics and apply required cost syntax behavior |
| Documentation and formal evidence | 541 | Match the integrated implementation and preserve applicable target evidence |
| Build, operations, and repository policy | 158 | Review each dependency or policy change within its existing scope |

The domains group files for review.
They do not authorize whole-file `ours` or `theirs` resolution.
The machine record lists each file, its domain, and its target overlap.

Cost and consensus changes cover Casper funding, replay, settlement, RSpace operations, protocol models, and node policy.
The F1R3Lang boundary includes the checked frontend, normalizer, CostStack representation, DDL, and FLT integration.
Shared interpreter and model files require both sets of semantics.
The Cargo manifests and lockfile require dependency review that preserves the target's MeTTaIL integration.

## Replay integration boundary

The committed source contains no `RestingCOMM`, `RestingComm`, `rig_cost_v2`, or `NativeOperationRecordV3` matches in its RSpace, Rholang, or Casper source trees.
The target retains Resting commit, ordered-cursor, V3 wire, and model files through the earlier integration checkpoints.
The machine record pins their source and target blob hashes.
This evidence does not establish a complete Resting replay implementation.

| Committed change | Effect on the next integration |
| --- | --- |
| `97d020154a1c94bd20ce4ce7b23e22f931cfd42d`, DR-132 | Deletes `deterministic_reduction.rs` and selects replay rows by exact source occurrence |
| `799444bc1d2d723f6638b2cda08a0f63824d1f16`, DR-134 and DR-135 | Removes legacy metering and body-only execution, then adds offered-only execution and owner funding |
| `d94cec67fedd80db4463a4fbf2084c28bd1a63e1` | Permits grant-drain event permutations with equal multiplicities |

DR-132 replaces deterministic scheduling with racing evaluation and a replay stall rule.
The Resting consumer must use that integrated replay mechanism.
DR-134 changes the available settlement entry points.
The grant-drain change does not permit unordered Resting assignment.

Host-work metering was already removed by DR-131 in the target.
Older task notes do not authorize its restoration.
Historical proof premises that require the removed meter need reconciliation before reuse.

| Existing owner | Source boundary and handoff |
| --- | --- |
| 10778, `merge-v7-resting-comm` | RSpace Resting commit and replay transition, including `replay_rspace.rs`, the ordered cursor, and `ops_resting.rs` |
| 10779, `merge-v7-resting-comm-metered-hot-revalidation` | Historical hot-only source revalidation and its current applicable semantics |
| 12038, `mettail-m1-component-10792-1` | Checked V3 journal, trace, session, offered-evidence bridge, Casper rig, and replay cache |
| 11345, `f1r3lang-cost-forward-isolated-merge` | Integrate the exact remaining committed delta into the authoritative target |

Tasks 10778 and 10779 remain pending.
Their latest notes, 20287 and 20069, report partial implementation.
They do not establish a newer committed upstream transition.
Task 12038 notes 30351 and 30352 describe the remaining consumer boundaries.
No task, dependency, or ownership record changed during this classification.

## Finite integration sequence

1. Recheck both branch tips before starting task 11345.
2. Use this pinned range if the source tip remains unchanged.
3. Preserve active worktrees and exclude the unfinished source merge.
4. Reconcile the 33 first-parent steps and their two committed dev merges.
5. Apply cost and consensus changes through the target's frontend and runtime mechanisms.
6. Resolve the DR-132 replay boundary before implementing a new native transition.
7. Verify proof source and receipts against the resulting implementation.
8. Complete only the remaining 10778, 10779, and 12038 behavior within their existing ownership.
9. Run the existing scoped cost, frontend, epoch, replay, and Regex checks after independent edits are ready.
10. Obtain separate consent for any commit.

No new formal model is needed for this read-only classification.
Resting and native replay laws remain candidates for reuse after their premises match the integrated source.
No Rust test, proof build, or merge validation ran for task 11344.
