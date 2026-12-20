# OPT-P baseline: per-workload counts (from the workspace)

The W1–W7 definitions are in [workloads.md](../../docs/f1r3lang-ca/optimization/workloads.md).

Read in process on the opt-P branch with the counter feature on:

```
cargo test -p rholang --features "f1r3lang-ddl shared/perf-counters" \
  --test opt_workloads -- --ignored --nocapture baseline
```

Each workload plays and replays to the same post-state root (asserted in
`Pair::run`). `produces`/`consumes` are the tuple-space I/O events in the
deploy's log; `guard_charges` the where-guard charge records; `seal_phlo`
the phlo booked to seal payers on the ledger; `cost` the deploy's phlo
counter. The `perf_counters` columns (allocations, bytes hashed, store
reads/writes, locks, matcher calls, guard evaluations, parse items) are
zero here until Sessions Q/R/S add call sites on top of 5f5a4804; rerun to
fill them.

| W | size | produces | consumes | guard_charges | seal_phlo | cost |
| --- | --- | --- | --- | --- | --- | --- |
| W1 plain COMMs | 1 | 1 | 1 | 0 | 0 | 67 |
| W1 | 8 | 8 | 8 | 0 | 0 | 424 |
| W1 | 32 | 32 | 32 | 0 | 0 | 1714 |
| W1 | 64 | 64 | 64 | 0 | 0 | 3442 |
| W2 sealed COMMs | 1 | 1 | 1 | 1 | 0 | 98 |
| W2 | 8 | 8 | 8 | 8 | 0 | 707 |
| W2 | 32 | 32 | 32 | 32 | 0 | 2861 |
| W2 | 64 | 64 | 64 | 64 | 0 | 5741 |
| W3 theory install | 1 | 2 | 1 | 0 | 0 | 7447 |
| W4 typed-channel terms | 1 | 1 | 1 | 0 | 0 | 213 |
| W4 | 4 | 4 | 4 | 0 | 0 | 762 |
| W4 | 16 | 16 | 16 | 0 | 0 | 2964 |
| W5 boolean-guard where | 1 | 1 | 1 | 1 | 23 | 85 |
| W5 | 8 | 8 | 8 | 8 | 184 | 603 |
| W5 | 32 | 32 | 32 | 32 | 736 | 2467 |
| W5 | 64 | 64 | 64 | 64 | 1472 | 4963 |
| W6 generated-logic where | 1 | 1 | 1 | 1 | 687 | 669 |
| W6 | 4 | 4 | 4 | 4 | 10992 | 2586 |
| W6 | 16 | 16 | 16 | 16 | 175872 | 10260 |
| W7 mixed block | 1 | 3 | 3 | 2 | 23 | 214 |
| W7 | 8 | 24 | 24 | 16 | 184 | 1635 |
| W7 | 32 | 96 | 96 | 64 | 736 | 6727 |
| W7 | 64 | 192 | 192 | 128 | 1472 | 13543 |
| W8 n data, one receive | 1 | 1 | 1 | 0 | 0 | 72 |
| W8 | 8 | 8 | 1 | 0 | 0 | 163 |
| W8 | 32 | 32 | 1 | 0 | 0 | 498 |
| W8 | 64 | 64 | 1 | 0 | 0 | 946 |

Notes:
- W1/W2/W4/W5/W7/W8 scale linearly in size, as expected.
- W8 has `n` produces (the stored data) and one consume (the single receive).
- Each deploy draws a fresh seed, so `new` names do not repeat across deploys
  in one runtime. The W1–W7 figures above are byte-for-byte the same under
  per-deploy seeding as before it, so the published baseline is unaffected;
  W3 is now clean at every size (its multi-install loop previously reused one
  seed, but only W3 size 1 — a single install — was ever published).
- W6's `seal_phlo` grows super-linearly (687 → 10,992 → 175,872 across
  1/4/16): the generated-logic guard is by far the heaviest per-arrival
  cost in the set — the first place to point allocation and hashing
  counters once Q/R/S land them.
- W3 "large" uses the same regex theory as "small" for now; a genuinely
  larger install awaits a bigger admitted grammar (System F, App-left)
  from Session D's `f1r3lang-ca/L-2-admission`.
- The wide-par workloads overflow a default test-thread stack past
  size ~96; the timing scripts set a larger stack (`RUST_MIN_STACK`).
