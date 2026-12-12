# Design note: the commit check on the replay consume path

Follow-up to tranche P4b-1 of "f1r3lang on the cost-accounted line". Branch `f1r3lang-ca/P4b-1`. It answers surprise S-1 of the [P4b-1 record](../decisions/P4b-1.md).

This note is a proposal for Meredith to decide. It changes no node behaviour. The change that it proposes is consensus-visible: it changes which blocks pass [block validation](../../casper/GLOSSARY.md#block-validation).

**Verification.** Every statement about existing code comes from reading `ca-canary` at eb8b1e146. Section 3 first predicted two failures by reading. Tests T-1, T-2 and T-6 then ran on 2026-12-11 and confirmed them, and a third: see [Test results](#test-results).

## Correction of 2026-12-12

**Defect 3.2 and open item O-1 are not reachable by a deploy.** The interpreter refuses a join with two binds on one channel before it reaches RSpace: the compiler reports an error when the join names one channel twice, and the reducer drops the join without a consume when two names resolve to one channel. This note missed both checks. Its example in section 3.2 does not compile.

The end-to-end tests are on branch `f1r3lang-ca/P4b-0-tests`, with the record `docs/f1r3lang-ca/decisions/P4b-0-tests.md`. At the interpreter level, a join whose names resolve to one channel fired in 0 of 64 runs, and play and replay reached the same post-state hash in 64 of 64 runs.

What stays true:

- Defect 3.1, a recorded COMM whose guard is false, does not depend on a same-channel join. Option H-A answers it.
- Inside RSpace, replay does bind a same-channel join differently from play. The RSpace tests show it. It is a latent defect that the two checks of the interpreter hide.

What changes:

- Section 3.2 describes a defect of RSpace replay, not of the node. The words "an honest block can fail replay" are wrong for the node as it is.
- O-1 needs no escalation as a consensus defect. Options H-C and H-E matter only if the restriction on same-channel joins is lifted.
- The summary's claim of two defects reduces to one that a block can show.

## Gate for any tranche that lifts the same-channel restriction

**A tranche that lifts the restriction on joins with two binds on one channel must first fix the binding order in replay.** Its gate is the three-bind test `t6_send_arrives_replay_binds_an_unguarded_three_bind_join_as_play_did` in `rspace++/tests/replay_guard_tests.rs` on branch `f1r3lang-ca/P4b-0-tests`: the test must pass with its `#[ignore]` mark removed, together with the two-bind tests T-2 and T-6 for the receive that arrives at stored data.

"Lifts the restriction" means either of these:

- the compile-time check in the normalizer is removed or weakened;
- the run-time check in the reducer is removed or weakened, or a reducer without it is taken.

The second case is not hypothetical. The reducer of `feature/f1r3lang-mettail-only` at 1b55b49cc has the compile-time check and does **not** have the run-time check. The record `docs/f1r3lang-ca/decisions/P4b-0-tests.md` on branch `f1r3lang-ca/P4b-0-tests`, section 3b, gives the references. An integration that takes that reducer lifts the restriction for joins whose names resolve to one channel at run time.

## Follow-up of 2026-12-12: defect 3.1 at the interpreter level

Defect 3.1 is confirmed through the interpreter. A proposer that ignores guards plays `for (@x <- @"c" where x > 5) { @"out"!(x) }` against the stored datum 1. Honest replay of its log raises no error, leaves no unused COMM, and reaches the same post-state hash. When the send arrives at the stored receive, replay refuses the log. The costs of play and replay are the same as in an honest case. The tests and the limits of this evidence are in section 3a of the same record. Casper block validation was not run.

## Status

- **Tests.** T-1, T-2 and T-6 ran on 2026-12-11. All three show the defect. T-6 shows that the defect of section 3.2 also exists with no guard. See [Test results](#test-results).
- **Rollout (O-2).** Meredith's team keeps this decision. This note makes no further proposal on it.
- **Activation.** Meredith ruled on 2026-12-11 that the new protocol version activates only at a fresh genesis, with no activation on a running chain. Option (2) of O-2 therefore means: the correction first applies on a shard that starts at the new version, and no recorded block is replayed under both rules.
- **Not ruled.** Option H-A of section 5. Options H-C and H-E are not needed while the interpreter refuses same-channel joins (see the correction above).

## Test results

The tests are in [`replay_guard_tests.rs`](../../../rspace++/tests/replay_guard_tests.rs). They work at the RSpace level, with a test matcher that implements `check_commit`. Each test asserts the correct behaviour. The three that fail today carry `#[ignore]` with a reference to this note, so that the default test run passes.

| Test | Asserts | Result on `ca-canary` at eb8b1e146 |
|---|---|---|
| T-1 | Replay does not accept a recorded COMM whose guard is false, when the receive arrives at the stored datum. | **Fails.** Replay returns the COMM. Defect 3.1 is confirmed. |
| T-2 | For the join of section 3.2, replay binds the data as play did. Two orders of the sends. | **Fails.** With the sends in the order 1, 2, play bound (1, 2) and replay bound (2, 1). With the order 2, 1 they agreed. Defect 3.2 is confirmed. |
| T-3 | Replay accepts a true guard when the receive arrives. | Passes. |
| T-4 | Replay does not accept a false guard when the send arrives. | Passes. |
| T-6 | For a join with two binds on one channel and **no guard**, replay binds the data as play did. 64 runs. | **Fails.** Play and replay bound differently in 31 of 64 runs. Three more executions gave 30, 31 and 36. O-1 is confirmed. |

Limits of this evidence:

- **Compiler.** This environment cannot download the pinned compiler `nightly-2026-02-09`. The tests ran on stable Rust 1.97.0 with `RUSTC_BOOTSTRAP=1`, which lets the stable compiler accept the nightly feature that one dependency enables. The tests exercise logic, not compiler behaviour, but a run on the pinned compiler is still necessary.
- **Level.** The tests compare the order of the matched data that RSpace returns. They do not run a Rholang body. A Rholang test that sends *x* and *y* to different channels remains to be written.
- **Path.** T-2 and T-6 cover the receive that arrives at stored data. The send that arrives at a stored join was not tested.
- **Other suites.** The existing replay tests of the same test binary passed with the new module present (26 passed, 3 ignored, filter `replay_`). No other suite ran.

## 1. Summary

When a receive arrives at stored data, play decides the `where` guard with `check_commit`. Replay does not. Replay passes a predicate that is always true.

The note proposes one change: the replay consume path calls the same `check_commit` that play calls, with the same continuation and the same matched data. A recorded COMM whose guard refuses every assignment of its data becomes a named replay failure.

The change closes two defects, not one. The first is a safety defect: a proposer can record a COMM that the guard forbids. The second is a correctness defect for honest blocks: for a join with two binds on one channel, replay can bind the data to the variables in another order than play did.

## 2. Findings

| # | Finding | Reference |
|---|---|---|
| H1 | In play, a receive that arrives at stored data searches with the predicate `check_commit(continuation, matched)`. | [`ops_consume.rs`](../../../rspace++/src/rspace/rspace/ops_consume.rs) lines 87–98 |
| H2 | In replay, the same path builds the candidates with the predicate `\|_\| true`. The comment gives the reason: the data are narrowed to the recorded COMM, so "the guard necessarily holds". | [`replay_rspace.rs`](../../../rspace++/src/rspace/replay_rspace.rs) lines 891–920 |
| H3 | The narrowing keeps a datum when the recorded COMM lists its produce and the produce's repeat count agrees. | [`replay_rspace.rs`](../../../rspace++/src/rspace/replay_rspace.rs) lines 896–908 and 1043–1051 |
| H4 | Replay then builds a COMM from the candidates and asserts that the recorded list holds an equal COMM. | [`replay_rspace.rs`](../../../rspace++/src/rspace/replay_rspace.rs) lines 826–851 |
| H5 | A COMM holds its produces sorted by channel hash, produce hash and persistence. It does not record which datum went to which bind. | [`event.rs`](../../../rspace++/src/rspace/trace/event.rs) lines 24–30 and 39–73 |
| H6 | The search assigns data to binds depth-first, in the order of the stored data, and takes the first assignment that the predicate accepts. | [`space_matcher.rs`](../../../rspace++/src/rspace/space_matcher.rs) lines 197–242 |
| H7 | In replay, a send that arrives at a stored receive goes through `extract_first_match`, which does call `check_commit`. | [`replay_rspace.rs`](../../../rspace++/src/rspace/replay_rspace.rs) lines 1383–1406; [`space_matcher.rs`](../../../rspace++/src/rspace/space_matcher.rs) lines 164–173 |
| H8 | `check_commit` is `guard_holds && admits_comm`. `guard_holds` is a function of the continuation and the matched data only. In replay `admits_comm` returns true. | [`matcher/match.rs`](../../../rholang/src/rust/interpreter/matcher/match.rs) lines 97–131; [`seal.rs`](../../../rholang/src/rust/interpreter/accounting/rev_stack/seal.rs) lines 147–163 |
| H9 | When no candidate is found, replay stores the receive and goes on. | [`replay_rspace.rs`](../../../rspace++/src/rspace/replay_rspace.rs) lines 821–825 |
| H10 | At the end of a deploy, a recorded COMM that was not used is the error `UnusedCommEvent`. Replay accepts that error when the evaluation of the deploy failed. | [`replay_rspace.rs`](../../../rspace++/src/rspace/replay_rspace.rs) lines 480–496; [`replay_runtime.rs`](../../../casper/src/rust/rholang/replay_runtime.rs) lines 854–888 |
| H11 | The existing pattern for "a replayed COMM that must not be accepted" is an error from the charging layer, raised after the COMM. | [`charging_rspace.rs`](../../../rholang/src/rust/interpreter/storage/charging_rspace.rs) lines 546–569 |
| H12 | Two earlier documents asked for this hook. The where-clause plan made it step 6. The hook note of Decision 79 names the gap and says that a disagreement there must make the block invalid. | [`where-clauses-and-match-guards-2026-04-29.md`](../../plans/where-clauses-and-match-guards-2026-04-29.md) lines 929–933; [`D79-matcher-hook.md`](../../rev-stacks/decisions/D79-matcher-hook.md) lines 14–18 |
| H13 | The replay tests of RSpace hold no test of a guard. A text search of the file for `check_commit` and `guard` found only a lock variable. | [`replay_rspace_tests.rs`](../../../rspace++/tests/replay_rspace_tests.rs) line 29 |
| H14 | The install path also uses the always-true predicate. It runs at startup on an empty store. | [`ops_install.rs`](../../../rspace++/src/rspace/rspace/ops_install.rs) lines 49–54 |

## 3. The two defects

### 3.1 A proposer can record a COMM that the guard forbids

A receive *R* with a guard arrives at a stored datum *d*. The guard is false on *d*. An honest play stores *R*. A proposer that records the COMM (*R*, *d*) passes replay: H3 keeps *d*, H2 accepts it, H4 finds the recorded COMM. The body of *R* then runs on a datum that its guard forbids.

The same proposer cannot do this on the other path. If *R* is stored first and *d* arrives, replay evaluates the guard (H7) and finds no candidate.

### 3.2 Replay can bind a same-channel join in another order (RSpace only; see the correction of 2026-12-12)

Take one receive with two binds on one channel and a guard that is not symmetric:

```
for (@x <- c & @y <- c where x < y) { P }
```

The data 2 and 1 wait on `c`, in that stored order, and the receive arrives.

- Play tries the assignment *x* = 2, *y* = 1. The guard refuses it. Play goes back and takes *x* = 1, *y* = 2 (H1, H6).
- Replay keeps both data (H3) and takes the first assignment, *x* = 2, *y* = 1, because the predicate is always true (H2, H6).
- The COMM that replay builds is equal to the recorded one, because a COMM does not record the assignment (H5). The assertion of H4 passes.
- Replay then runs *P* with *x* and *y* exchanged. Any later event that depends on them differs from the record.

Test T-2 confirmed this at the RSpace level on 2026-12-11 ([Test results](#test-results)).

## 4. The proposal

1. `run_matcher_consume` takes the continuation of the arriving receive and passes `|matched| self.matcher.check_commit(continuation, matched)` in place of `|_| true`. `get_comm_and_consume_candidates` passes the continuation through. `locked_consume` has it in `wk.continuation` ([`replay_rspace.rs`](../../../rspace++/src/rspace/replay_rspace.rs) lines 732–740).
2. The predicate is the one that play uses (H1). No second implementation of the guard exists after the change.
3. A recorded COMM is **refused** when each channel has a datum that the pattern accepts and the predicate refuses every assignment. A refusal is a new error variant of `RSpaceError`, beside `UnusedCommEvent` and `SearchMismatch` ([`errors.rs`](../../../rspace++/src/rspace/errors.rs) lines 17–28). It is raised when no recorded COMM for the receive gives a candidate and one of them was refused.
4. The replay produce path gets the same error for the same condition, so that the two paths report alike.
5. The install path does not change (H14).

### Why a refusal is never honest

The guard is a function of the continuation and the matched data (H8). The receive's hash covers the continuation, and a produce's hash covers its datum ([P4b-1 record](../decisions/P4b-1.md), findings F4 and F5). A recorded COMM therefore fixes the continuation and the set of data. If play recorded it, the guard accepted one assignment of exactly these data. Replay tries every assignment (H6). The order in which play and replay reach the receive does not matter.

### What the change does not do

- It does not check a COMM that is missing. Replay still accepts that a guarded receive did not fire ([P4b-1 record](../decisions/P4b-1.md), finding F17).
- It does not charge. On protocol 7 searches are free, and the legacy search charge is computed from the log and does not depend on this predicate ([P4b-1 record](../decisions/P4b-1.md), findings F25 and F26).
- It does not add the funding test of Decision 79. `admits_comm` stays true in replay (H8), and the test after the COMM stays where it is (H11).

## 5. Options

| | **H-A: call the hook, named error (recommended)** | H-B: call the hook, no new error | H-C: record the assignment in the COMM | H-D: no change |
|---|---|---|---|---|
| Content | Section 4 | Item 1 of section 4 only. A refusal stores the receive (H9). | The COMM event records which produce went to which bind. Replay follows it and still calls the hook. | — |
| Defect 3.1 | Closed, with a named error at the event | Closed if the stored receive leads to `UnusedCommEvent`. That error is accepted when the deploy's evaluation failed (H10). This note did not trace every such case. | Closed | Open |
| Defect 3.2 | Closed for guards that fix the assignment. Open when two assignments pass the guard, or when no guard exists: see section 6, O-1. | As H-A | Closed in all cases | Open |
| Change to the log format | None | None | Yes: a new field in the COMM event | None |
| Size of the change | Two signatures, one predicate, one error variant | Two signatures, one predicate | Event format, both RSpace implementations, the merge code | — |

**Recommendation: H-A now, and H-E for the assignment.** H-A is small, uses play's predicate, and does not change the log. It does not close O-1, which test T-6 confirmed. H-E closes O-1 without a change to the log. H-C closes it with one. Neither is ruled.

**Option H-E: a canonical assignment.** When a search has chosen the set of data for a COMM, play and replay both assign that set to the binds by one fixed rule: a depth-first search over the chosen data in the order of their produce hashes, taking the first assignment that the predicate accepts. Play keeps its random choice of the set. The assignment inside the set is then a function of the COMM and the predicate, so replay reaches it with no record. The cost is a second, small search in play for a join that has two binds on one channel.

## 6. Escalations and open questions

| # | Item | Options | Recommendation |
|---|---|---|---|
| O-1 | **Unguarded joins on one channel.** For `for (@x <- c & @y <- c) { P }` both assignments pass, in play and in replay. Play shuffles the data ([`ops_consume.rs`](../../../rspace++/src/rspace/rspace/ops_consume.rs) lines 153–162); replay takes the stored order (H6). If they differ, *P* runs with *x* and *y* exchanged. Test T-6 shows that nothing at the RSpace level prevents it. | (1) H-E, a canonical assignment (section 5). (2) H-C, the assignment in the COMM record. | **Confirmed by T-6.** Needs H-E or H-C. This note recommends H-E: it changes no format. The defect exists on `ca-canary` today for honest blocks, and its owner must decide the priority. |
| O-2 | **Rollout.** The change makes replay stricter in one case (3.1) and more permissive in another (3.2). Old and new nodes can therefore disagree on a block. Honest play does not make a block of the first kind. | (1) Ship as a correction on `ca-canary` for every protocol version. (2) Gate it with the new f1r3lang protocol version. | **With Meredith's team (2026-12-11).** This note's earlier view: (1), **if** no shard that carries value runs this code with guarded receives. |
| O-3 | **The block verdict.** This note did not trace how an `RSpaceError` from `locked_consume` becomes a verdict on the block. | — | The implementing tranche confirms that a refusal makes the block invalid, and is not an internal error that a node retries. |
| O-4 | **Relation to the ruling for Option B+.** Under B+, replay runs every charged check of an arrival. | — | Keep this hook a check of the verdict only. The charge walk of B+ is a separate step that can share the evaluator. |

## 7. Tests

| # | Test | Expected today | Expected after H-A |
|---|---|---|---|
| T-1 | RSpace replay. A log records a COMM for a guarded receive that arrives at a stored datum on which the guard is false. | Replay accepts. **Observed.** | Replay fails with the new error. |
| T-2 | Rholang play then replay. The join of section 3.2, with the data stored so that the first assignment fails the guard, and a body that sends *x* on one channel and *y* on another. | Replay diverges. **Observed at the RSpace level**, without a Rholang body. | Replay passes. |
| T-3 | Play then replay. A guarded receive arrives at stored data, and the guard is true. | Passes. | Passes. |
| T-4 | Play then replay. A send arrives at a stored guarded receive, guard true and guard false. | Passes. | Passes. A recorded COMM with a false guard gives the new error. |
| T-5 | The existing replay suites, with no guard. | Pass. | Pass, with no change in the count of matcher calls for unguarded receives. |
| T-6 | Play then replay, many runs. The unguarded join of O-1, with a body that is not symmetric in *x* and *y*. | **Observed: differs in about half of the runs.** | Not changed by H-A. |

The tests T-1, T-2, T-3, T-4 and T-6 exist ([Test results](#test-results)). T-5 is the existing suite.
