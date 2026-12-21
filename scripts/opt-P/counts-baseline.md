# OPT-P baseline: per-workload counts (from the workspace)

The W1–W11 definitions are in [workloads.md](../../docs/f1r3lang-ca/optimization/workloads.md).

Read in process on the opt-P branch with the counter feature on:

```
cargo test -p rholang --features "f1r3lang-ddl shared/perf-counters" \
  --test opt_workloads -- --ignored --nocapture baseline
```

Each workload plays and replays to the same post-state root (asserted in
`Pair::run`). `produces`/`consumes` are the tuple-space I/O events in the
deploy's log; `comms` the COMMs fired in play; `guard_charges` the
where-guard charge records; `seal_phlo` the phlo booked to seal payers on
the ledger; `cost` the deploy's phlo counter. The `perf_counters` columns
(allocations, bytes hashed, store reads/writes, locks, matcher calls, guard
evaluations, parse items) are zero here until Sessions Q/R/S add call sites
on top of 5f5a4804; rerun to fill them.

These figures supersede the first baseline. In that one the harness funded
the deployer/seal wallet with exactly 1,000,000,000, one short of each COMM's
hold (~1e9+130), so `seal::holds_comm` refused every play COMM and none
fired; replay followed the log and the harness passed silently. With the
wallet funded above the hold the COMMs fire: `comms` is non-zero on every
firing workload, continuation sends now run (so `produces` rises), and the
guard-bearing figures change — W6 `seal_phlo` is now 687 / 6,870 / 93,432 at
size 1/4/16 (was 10,992 / 175,872 at 4/16 when the guarded COMM never
committed).

| W | size | produces | consumes | comms | guard_charges | seal_phlo | cost |
| --- | --- | --- | --- | --- | --- | --- | --- |
| W1 plain COMMs | 1 | 2 | 1 | 1 | 0 | 1488 | 67 |
| W1 | 8 | 16 | 8 | 8 | 0 | 5513 | 424 |
| W1 | 32 | 64 | 32 | 32 | 0 | 19423 | 1714 |
| W1 | 64 | 128 | 64 | 64 | 0 | 37983 | 3442 |
| W2 sealed COMMs | 1 | 3 | 1 | 1 | 1 | 1802 | 98 |
| W2 | 8 | 24 | 8 | 8 | 8 | 8060 | 707 |
| W2 | 32 | 96 | 32 | 32 | 32 | 29626 | 2861 |
| W2 | 64 | 192 | 64 | 64 | 64 | 58396 | 5741 |
| W3 theory install | 1 | 2 | 1 | 2 | 0 | 20138 | 7382 |
| W4 typed-channel terms | 1 | 2 | 1 | 1 | 0 | 1472 | 213 |
| W4 | 4 | 8 | 4 | 4 | 0 | 6704 | 762 |
| W4 | 16 | 32 | 16 | 16 | 0 | 41876 | 2964 |
| W5 boolean-guard where | 1 | 2 | 1 | 1 | 1 | 1694 | 85 |
| W5 | 8 | 16 | 8 | 8 | 8 | 7196 | 603 |
| W5 | 32 | 64 | 32 | 32 | 32 | 26192 | 2467 |
| W5 | 64 | 128 | 64 | 64 | 64 | 51536 | 4963 |
| W6 generated-logic where | 1 | 2 | 1 | 1 | 1 | 3524 | 669 |
| W6 | 4 | 8 | 4 | 4 | 4 | 24086 | 2586 |
| W6 | 16 | 32 | 16 | 16 | 16 | 402188 | 10260 |
| W7 mixed block | 1 | 6 | 3 | 3 | 2 | 3014 | 214 |
| W7 | 8 | 48 | 24 | 24 | 16 | 17756 | 1635 |
| W7 | 32 | 192 | 96 | 96 | 64 | 68652 | 6727 |
| W7 | 64 | 384 | 192 | 192 | 128 | 136556 | 13543 |
| W8 n data, one receive | 1 | 2 | 1 | 1 | 0 | 1457 | 72 |
| W8 | 8 | 9 | 1 | 1 | 0 | 2271 | 163 |
| W8 | 32 | 33 | 1 | 1 | 0 | 5086 | 498 |
| W8 | 64 | 65 | 1 | 1 | 0 | 8841 | 946 |
| W9 term size (k, n=4) | 3 | 8 | 4 | 4 | 0 | 10273 | 461 |
| W9 | 31 | 8 | 4 | 4 | 0 | 81877 | 1357 |
| W9 | 127 | 8 | 4 | 4 | 0 | 328269 | 4429 |
| W10 receive matches every datum | 1 | 2 | 1 | 1 | 0 | 1500 | 72 |
| W10 | 8 | 9 | 1 | 1 | 0 | 2356 | 170 |
| W10 | 32 | 33 | 1 | 1 | 0 | 5314 | 528 |
| W10 | 64 | 65 | 1 | 1 | 0 | 9261 | 1008 |
| W11 join fed by arriving send | 1 | 3 | 1 | 1 | 0 | 1923 | 81 |
| W11 | 8 | 10 | 1 | 1 | 0 | 3248 | 144 |
| W11 | 32 | 34 | 1 | 1 | 0 | 7814 | 382 |
| W11 | 64 | 66 | 1 | 1 | 0 | 13905 | 702 |

The `seal_phlo` column is the sum over **all** seal payers. An earlier
revision filtered it to unforgeable wallets only, which excluded the
produce-storage charge (it rides the deployer's public-key wallet); those
figures — including a `seal_phlo` of 0 for W1/W3/W4/W8/W9/W10/W11 and
W6's 687 / 6,870 / 93,432 — are **withdrawn** and replaced by the values
above. `cost`, `produces`, `consumes`, `comms` and `guard_charges` are
unchanged.

Notes:
- W1/W2/W4/W5/W7/W10/W11 scale linearly in size; W8, W9 and W6 are noted
  separately below.
- `comms` is the firing check: non-zero on every workload but W3 (an install,
  no user COMM), asserted in `report`.
- W8 fires one COMM (its receive matches the highest value); `produces` is
  the `n` stored data plus the one continuation send, `consumes` is 1.
- W9's "size" column is `k`, the term's constructor count (not a pair count:
  `n` is held at 4, so `comms` is 4 throughout). It is the only workload that
  varies term size; `cost` rises with `k` while the event counts stay fixed.
- W6's `seal_phlo` grows super-linearly (687 → 6,870 → 93,432 at 1/4/16): the
  generated-logic guard is the heaviest per-arrival path and the first target
  for allocation and hashing counters once Q/R/S land them.
- Each deploy draws a fresh seed, so `new` names do not repeat across deploys
  in one runtime; W3 is clean at every size.
- W6's `seal_phlo` grows super-linearly (687 → 10,992 → 175,872 across
  1/4/16): the generated-logic guard is by far the heaviest per-arrival
  cost in the set — the first place to point allocation and hashing
  counters once Q/R/S land them.
- W3 "large" uses the same regex theory as "small" for now; a genuinely
  larger install awaits a bigger admitted grammar (System F, App-left)
  from Session D's `f1r3lang-ca/L-2-admission`.
- The wide-par workloads overflow a default test-thread stack past
  size ~96; the timing scripts set a larger stack (`RUST_MIN_STACK`).
