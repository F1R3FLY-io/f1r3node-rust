# X-canary-trial: merging ca-canary into the f1r3lang line (trial)

Scratch branch `f1r3lang-ca/X-canary-trial`, cut from
`f1r3lang-ca/integration` at `575e9d9e9`. Nothing here goes to
integration. Session D, 24 December 2026.

## What was merged

| | |
|---|---|
| ca-canary head | `beec9076513b23a68ab54275636062e06ff0d369` (merge of PR 1492) |
| Merge base with integration | `81eb0e3f8` (merge of PR 1439, 19 December) |
| Canary past the base | 146 commits, 287 files, +19,145 -2,421 |
| Canary past `59257ee1a` | 122 commits |
| Integration past the base | 298 commits |

`59257ee1a` is an ancestor of the merge base, so the base git uses is
later than the root named in the hand-off note. The "more than 300" in the
request matches our side's count (298), not canary's.

## Result of the merge

**No textual conflict.** `git merge` completed by itself. Thirteen files
were changed on both sides and all thirteen merged automatically.

**It does not compile as merged.** The cause is one change on canary: REV
amounts became a 256-bit type, `RevAmount` (`rev_stack/amount.rs`), where
they were `u64` at the base. Our guard charging was written against `u64`.

The merge commit `a579500fc` is the automatic merge with nothing resolved.

## The thirteen files both sides changed

Lines are canary's, then ours, since the base.

| Area | File | Canary | Ours | Kind |
|---|---|---|---|---|
| casper protocol | `engine/multi_parent_casper/block_admission.rs` | +91 -1 | +12 | textual; to be read |
| casper protocol | `casper/src/rust/rholang/replay_runtime.rs` | +107 -3 | +10 | textual; to be read |
| casper protocol | `casper/tests/batch1/mod.rs` | +2 | +5 | textual |
| v6 executor | `casper/src/rust/v6/executor.rs` | +2 -2 | +213 -5 | **real**: `held` is now `RevAmount` |
| v6 executor | `casper/tests/v6/region_spec.rs` | +78 -26 | +202 | textual; passes or not is unknown |
| node | `node/Cargo.toml` | +2 | +2 | textual |
| accounting | `accounting/membrane.rs` | +33 -13 | +10 | **real**: the meter's amounts widened under our added lines |
| reducer | `interpreter/reduce.rs` | +5 -4 | +202 -203 | textual: canary's lines are in the stack payout, ours in the comparison arms |
| rspace | `rspace/replay_rspace.rs` | +20 | +97 -7 | textual; one point to read (below) |
| rspace | `rspace/reporting_rspace.rs` | +132 -26 | +8 | textual; to be read |
| rspace | `rspace/mod.rs`, `tests/history/history_repository_tests.rs` | +3 -1 | +4 | textual |
| Cargo | `Cargo.lock` | +3 | +622 -142 | textual |
| compiler | none | | | canary did not touch the compiler |

## Not resolved: each touches a charge or a recorded event

Listed, not decided. The patch beside this file,
`X-canary-trial.patch`, holds the mechanical widening I applied **in the
working tree only** to find what lay behind the first errors. It is not
applied on the branch and is not a proposal for the charge sites.

1. **`rholang/src/rust/interpreter/guard.rs`, about line 356** (ours): the
   phlo a seal can still pay for is `meter.available(wallet) / price`.
   `available` is now 256-bit. The quotient has to become an `i64` phlo
   figure. What it is when the wallet holds more than `i64::MAX` units is
   a charge decision.
2. **`guard.rs`, about line 418** (ours): what a guard holds is
   `phlo * price`, saturating at `u64::MAX`, put into the meter's `needs`,
   which is now a map to `RevAmount`. Whether it stays saturating at 64
   bits or becomes exact is a charge decision; canary's own change is
   titled "settle sums above u64::MAX".
3. **`accounting/membrane.rs`, line 97** (ours, in `available`): the
   default for a wallet with nothing held is written `0`; it is now
   `RevAmount::ZERO`. Trivial, in the charge path.
4. **`casper/src/rust/v6/core.rs`, lines 1259 and 1268** (canary's new
   tests): they build a `ProduceEvent` and a `ConsumeEvent` without our
   field `guard_charges`. The field is part of a recorded event. The
   obvious value is empty.
5. **`casper/src/rust/v6/executor.rs`, line 1534** (our test in the
   library), **`casper/tests/v6/guard_charge_settlement_spec.rs`** and
   **`casper/tests/batch1/f1r3lang_end_to_end_spec.rs`** (ours): they
   read `settlement.debits` and wallet balances as `u64` and compare them
   with the guard's charge. Canary made both `RevAmount`. Six sites.
6. **Test harnesses that fund a meter** (ours): `Funding::limit` now
   returns `RevAmount`, and `deposit` and `hold` take it. The compiler
   named ten sites in six files with the feature off (`guard.rs`'s own
   tests, `elaboration_unwind_spec`, `guard_arrival_spec`,
   `guard_replay_spec`, `sealed_comm_admission_spec`,
   `sealed_continuation_spec`) and one each in four more with it on
   (`f1r3lang_where_e2e`, `guard_comparison_spec`,
   `expression_guard_fixed_point_spec`, `where_guard_spelled_leaf_spec`).
   A check stops at a file's first errors, so there may be more: there are
   21 definitions of `fn limit` outside the accounting directory.

No refusal text is involved in any of these.

## Do the two builds compile after the obvious resolutions?

With the trial patch in the working tree (items 1 to 3 widened
mechanically, and the six rholang test files that build with the feature
off):

| Build | Libraries | Tests |
|---|---|---|
| feature off: `rholang`, `rspace_plus_plus` | compile | compile |
| feature off: `casper`, `node` | compile | `casper` does not: items 4 and 5 (5 errors) |
| `f1r3lang-ddl`: `rholang` | compiles | four test files do not: item 6 |
| `f1r3lang-ddl`: `casper` | compiles | does not: items 4, 5 and 6 (9 errors) |

So every library compiles in both builds once items 1 to 3 are settled,
and what is left is in test code. I did not resolve items 4 to 6, so I
have not seen the test targets compile, and **no test was run**.

## What the compiler cannot show

To be read by the owner before anyone trusts the merge:

- **Canary rewrote settlement** (`v6/settle.rs` +334 -97, "settle wide
  close charges and net transfer flows exactly"). Our guard charges enter
  the same settlement from `executor.rs`. They are different files and
  merged cleanly; whether a guard charge still settles to the same wallet
  for the same amount is what `guard_charge_settlement_spec` tests, and it
  does not compile yet.
- **Canary added amount rules for replay** (`rev_stack/rules.rs`, "keep
  old-rules replay"). Our line is its own protocol version that starts at
  a fresh genesis. Which rules our version runs under has to be said.
- **`ReplayRSpace::spawn_with_logger`** (canary, for report capture)
  builds a replay space by another constructor. Ours gained two tables
  for guard replay. They are created empty there, which is right for a
  fresh space; whether a report of a block with guards replays them the
  same way was not checked.
- `block_admission.rs` and `replay_runtime.rs`: canary added about a
  hundred lines to each around our ten.

## How much of canary's change is on the host side

Source files only (under `src/`), since the base:

| Side | Files | Added | Removed |
|---|---|---|---|
| **Host** | | | |
| v6 executor (`casper/src/rust/v6`) | 9 | 1,046 | 211 |
| casper runtime, runtime manager, genesis, PoSV6 | 7 | 347 | 55 |
| accounting and rev_stack | 16 | 850 | 260 |
| reducer | 1 | 5 | 4 |
| rspace | 7 | 241 | 27 |
| **Host total** | 40 | 2,489 | 557 |
| **Protocol and node** | | | |
| casper engine, validate, blocks, api, reporting | 20 | 2,840 | 600 |
| node, comm, block storage | 20 | 1,539 | 229 |
| **Protocol total** | 40 | 4,379 | 829 |

About 36% of canary's added source is on the host side. Within it:

- More than half of the executor's figure is `v6/core.rs` (+548), most of
  it twelve new tests inside the source file; the behaviour change is
  `settle.rs` (+334 -97) with `conservation.rs`, `gate.rs` and
  `surface.rs` following the amount type.
- The accounting figure is the 256-bit amount: `amount.rs` (+241, new),
  `rules.rs` (+60, new), and the type carried through the other files;
  `tests.rs` is +241 of it.
- The reducer is five lines. The compiler is untouched. `models` is
  untouched, so the recorded event types are as we left them.
- rspace is report capture (`reporting_rspace.rs`), a throughput counter
  and the new spawn.

By commit subject the 146 commits are mostly protocol and operations:
casper fixes (15), CI (15), state export, comm and transport, soak
tooling, CBC evidence documents. Two concern REV amounts and one the v6
executor.

For an effort that replaces the CBC protocol and keeps the v6 executor as
host: the protocol two-thirds is what that effort would discard or
rewrite, so merging it first buys little there. The host third is the
part to take, and all of the breakage found here is in it.

## Estimate to do it properly

About two to three working days of session time, most of it waiting on
test runs.

| Who | What | Size |
|---|---|---|
| C (owner of guard charging and replay charging) | items 1 to 4; read `settle.rs` against guard charges; say which amount rules our version uses | half a day to a day, with a decision memo for items 1 and 2 |
| S | item 6 in the where-condition and parser harnesses; rerun the consensus list | a few hours |
| Q | item 6 in `guard_comparison_spec`; confirm the reducer's comparison is untouched by canary's five lines | an hour or two |
| R | item 6 in `expression_guard_fixed_point_spec` and `where_guard_spelled_leaf_spec` | an hour |
| P | rerun the acceptance suite on the result | a run |
| D | the merge itself, item 5 once C has ruled, the list twice, the two builds | half a day |
| B | nothing: mettail is not touched and no pin moves | none |

Sessions that would need to re-merge their open branches afterwards: Q
(`G-6-guard-operators`) and S (the method-call refusal), both second-drop
work that touches `guard.rs` or its tests.

## What was run and what was read

Run: the merge; `cargo check --tests --keep-going` for `rholang` and
`rspace_plus_plus`, for `casper` and `node`, and for `rholang` and
`casper` with `f1r3lang-ddl`, all with the trial patch in the tree.

Read: canary's side of the thirteen shared files in part (executor,
reducer, replay space in full; the others by size only); the amount
type's interface.

Not run: any test. Not read: `settle.rs`, `rules.rs`,
`block_admission.rs`, `replay_runtime.rs`, `reporting_rspace.rs` line by
line.
