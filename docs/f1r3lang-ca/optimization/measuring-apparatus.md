# OPT-P: the measuring apparatus

Branch `f1r3lang-ca/opt-P`, from the candidate `f1r3lang-ca/integration`
at `6b5996f4`. The survey measures first and changes no behaviour. Casper
the consensus protocol is out of scope; execution code in the casper crate
(deploy replay, the v6 gate, settlement, guard-charge records) is in scope.
Timing runs happen on Meredith's iMac and on Oracle hosts, never in a
session workspace. Glossary anchors: [Glossary](../../Glossary.md).

## What the tree already measures

### The throughput scaling suite (PR #1327, `ca/feature-throughput-scaling-suite`)

- Entry point: `casper/tests/equivocation_scaling_bench.rs`, the ignored
  async test `equivocation_handling_cost_by_stored_equivocations`
  (`#[ignore = "Release measurement; run explicitly with --ignored
  --nocapture"]`).
- What it reports: for a stored-equivocation count in `[0, 1_000, 4_000,
  8_000]`, it times four execution operations — `snapshot`,
  `neglect_check`, `slash_candidates`, `equivocation_insert` — and prints,
  through `report(...)`, the sample distribution per operation and the
  invalid-block count. It is a cost-vs-stored-equivocations curve, not a
  TPS figure.
- How to run: `cargo test -p casper --test equivocation_scaling_bench --
  --ignored --nocapture`, env filter
  `f1r3fly.bench.equivocation_scaling=info`.
- In scope for us only as execution cost: the operations it times touch the
  DAG/slashing path (consensus), so it is reference, not a workload we tune.

### Seal interning (PR #1322, `ca/perf-seal-interning`)

- The performance change already in the candidate. The soak design doc
  below treats it as the candidate against a baseline with the three
  performance commits reverted.
- Its effect is on COMM events that carry sealed names and vault transfers:
  the seal of a continuation and the surface of a charge are interned so a
  repeated seal is not re-encoded or re-hashed per COMM.

### The soak (`docs/designs/seal-interning-throughput-soak.md`)

- A multi-host A/B soak: the candidate against a baseline whose only
  difference is the three performance commits. It is a distributed,
  rate-ramped run, not an in-process measurement.
- Roles `candidate` and `baseline`; sessions `setup_smoke`, `rate_ramp`,
  `fixed_rate`, `scaling_ramp`; a seal mode adds a `seal` deploy kind.
- Base workload: the replay-pressure workload, `test_capacity_ramp` with
  `CAPACITY_WORKLOAD=mix`, defined in `scripts/casper-soak`
  (`src/profiles/replay_pressure.rs`, bin `casper-replay-pressure`). Rates
  ramp `[1,2,3,4,6,8]`, 600 s warmup, 3600 s measured, 600 s drain.
- Equivalence: a readonly observer runs the other role's binary and must
  accept every block with no replay mismatch — the change must not change
  execution. Block hashes are not compared between runs (timing changes the
  DAG).
- Verdict: a gain ratio with a bootstrap interval, `MIN_REPLAYED_BLOCKS =
  500` per window.

### The v6 scaling test (P3-06, commit cb09a7c3)

- `casper/tests/v6/exit_spec.rs`, with the runbook
  `docs/rev-stacks/runbook-soak-and-scaling.md`. It profiles the v6
  envelope path — where an envelope's run time goes — and includes the
  ignored measurement test `one_envelope_profile`.
- `one_envelope_profile` is `#[ignore]`d (a measurement, not a correctness
  test) and fails on the canary with `RootNotFound` at
  `spawn_runtime(&pre)`; it is excluded by the default test filter and
  touches none of the execution paths this survey tunes. Context only.

### `scripts/casper-soak`

- A Rust harness (its own crate) plus shell drivers (`campaign*.sh`,
  `check-*.sh`). It orchestrates multi-host campaigns, collects observations
  through a transport, and renders verdicts. The `casper-replay-pressure`
  bin runs the replay-pressure profile.
- Not an in-process counter source; it reports wall-clock throughput and
  finality on real nodes.

### The bench L1 sweep (`scripts/bench`)

- `scripts/bench/*.sh` drive single-host latency and soak-metric collection
  (`latency-benchmark.sh`, `profile-casper-latency.sh`,
  `collect-soak-metrics.sh`, `aggregate-perf-report.sh`,
  `run-bench-segment.sh`). The soak doc's "L1 reducer evidence" is the
  per-reducer cost read from these.
- `scripts/bench/fixtures/casper-lifecycle-executor.sh` is a soak-harness
  observation-transport fixture (a test double for the campaign control
  loop), not a core sweep.

## The OPT-P workloads

### In-process workloads W1–W11 (`rholang/tests/opt_workloads.rs`)

- The counter/cost workloads this survey adds: W1 plain COMMs, W2 sealed
  COMMs, W3 theory install, W4 typed-channel terms, W5 boolean-guard where,
  W6 generated-logic where, W7 mixed block, W8 n data with one waiting
  receive (matching one), W9 term-size pairs, W10 n data with a receive that
  matches every datum, W11 a two-channel join fed by an arriving send.
  Definitions in [workloads.md](workloads.md); baseline counts in
  [`../../../scripts/opt-P/counts-baseline.md`](../../../scripts/opt-P/counts-baseline.md).
- Each plays and replays to the same post-state root. Counts come from the
  `perf-counters` feature (counts-on run); times come from the two timing
  scripts with the feature OFF (see below).

### S-BLOCK (casper-level, Session S)

- `casper/tests/v6/opt_s_block_compiles_spec.rs` — S's casper-level workload
  (S-03), parametrized at sizes of the form `3n+1` and `5n+1`. It exercises
  the block-compile path (execution code in the casper crate, in scope; the
  consensus protocol is not). Counts/times recorded as S reports them.

### Timing scripts (`scripts/opt-P/`)

- `timing-macos-flamegraph.sh` (iMac, single-node flame graph) and
  `timing-linux-core-sweep.sh` (Oracle, 1/8/16/32-core sweep) run the
  `opt_workloads` baseline with the counter feature OFF, so the counting
  allocator does not enter the timing. Counts are taken from a separate
  counters-on run, not from these.

## Summary

Nothing in the tree yet reports the per-operation COUNTS this survey wants
(allocations, bytes hashed, store reads/writes, locks, matcher calls, guard
evaluations, parse items). The existing apparatus reports times and
throughput, from real or multi-host runs. OPT-P adds the counter feature
(below) and the in-process workloads W1..W11 (plus the casper-level S-BLOCK)
that read counts from the workspace; times stay on Meredith's hosts. The
workload definitions are in [workloads.md](workloads.md).
