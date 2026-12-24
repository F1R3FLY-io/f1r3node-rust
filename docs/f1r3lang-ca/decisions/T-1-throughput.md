# T-1-throughput decisions

Base: `f1r3lang-ca/integration` at `4a884af60`. Session B.

This file cites no Glossary anchors. The STE Check and the reference
checker were not run. No time was taken or kept in the session workspace:
every number below is a count.

## What was built

Changed files: `rholang/src/bin/bench_par_scaling.rs`,
`rholang/src/rust/interpreter/test_utils/scaling_workloads.rs`, three scripts
in `scripts/bench/scaling/`, and this file. No other source is changed.

| flag | values | meaning |
|---|---|---|
| `--guard` | `none`, `true`, `structural`, `behavioral`, `scalar` | the where-clause of each receive |
| `--payload` | `number`, `builtin-term`, `monoid3`, `wide31`, `regex` | the datum of each send |
| `--shape` | `distinct`, `shared` | one channel for each COMM, or one channel for all |
| `--csv` | switch | two rows for each repetition, play and replay |
| `--counts` | switch | one run, one row of counters, no time |
| `--header` | switch | prints the header of the rows and stops |

Any of the first three flags selects a cell. A cell is `--width` COMMs, each
of one send and one guarded receive, in one deploy. `--depth` and
`--workload` are not read. A cell needs `--meter v6` and `--form one`, which
are the defaults: seal records on, funding set, and
`charge_storage_left_in_space`, as `arm` already did for `v6`.

A run of a cell is valid when the play log holds `--width` COMMs, the ledger
counts `--width` cells, the guard was decided the expected number of times,
replay uses every recorded event, and replay's cost and tally equal play's.
A guard decision is one `GuardCharge` on a produce or consume event of the
play log.

## The text of each cell

| payload | theory | datum | receive pattern |
|---|---|---|---|
| `number` | none | `7` | `@c` |
| `builtin-term` | `T1Int`: `C . x:Int \|- "c(" x ")" : E`, `Int` mentioned and not declared | ``T1Int:E`c(7)` `` | ``@T1Int:E`${c}` `` |
| `monoid3` | `T1Monoid`: `E`, `A`, `Mult` | ``T1Monoid:M`(e*(a*a))` `` | ``@T1Monoid:M`${c}` `` |
| `wide31` | `T1Wide`: `K0` to `K29` and `N . x:W, y:W` | ``T1Wide:W`n(k0,n(k17,k29))` `` | ``@T1Wide:W`${c}` `` |
| `regex` | `RegexNullable`, the file of `rholang/tests/f1r3lang_oslf` | 126 times `.\|` and then `"x"*`: 256 bytes | ``@RegexNullable:Pattern`${c}` `` |

| guard | text |
|---|---|
| `true` | `where true` |
| `structural` | `where c matches (T:S`...${_}...`)`: ``c(${_})``, ``(e*${_})``, ``n(k0,${_})``, ``${_}\|${_}*``; for `number`, `where c matches 7` |
| `behavioral` | `where c matches (<\|\|> true)`; for `regex`, ``where c matches (<\|RegexNullable:Computation`nEval(${[]},nNil)`\|> true)`` |
| `scalar` | the receive binds the scalar: `@a where a < 100` (`number`), ``@T1Int:E`c(${a:Int})` where a < 100``, ``@RegexNullable:Pattern`${p:Pattern}\|${a:Scalar}*` where a == "x"`` |

## Decisions

1. **`true` is the expression guard `where true`** for every payload, as in
   P's G1. The checker is not entered.
2. **A behavioral test needs a rewrite.** `T1Int` has `Tick : (C X) ~> (C X)`,
   `T1Monoid` has `UnitLeft : (Mult (E) X) ~> X`, `T1Wide` has
   `Left : (N X Y) ~> X`. Each datum has one step, so `<||> true` holds.
   `T1Int` still has one production.
3. **`scalar` uses the kind of the stored scalar.** The order's example is
   `x < 100i32`; the payloads hold an `Int`, so the guard is `a < 100`. For
   `regex` the scalar is the `String` of `PLiteral` and the guard is
   `a == "x"`. `monoid3` and `wide31` hold no scalar: the harness writes
   their `scalar` cells as not measurable without running them.
4. **A guard decision is counted from the play log** (`guard_charges`). The
   feature `shared/perf-counters` of P's design is not on the candidate and
   is not added. `--counts` prints COMMs, decisions, events, phlo, phlo for
   each COMM, ledger cells, surfaces and work phlo.
5. **On one channel the expected number of decisions is a range**, `N` to
   `N(N+1)/2` for `N` COMMs. See the findings. On distinct channels it is
   exactly `N`.
6. **`--csv` gives play and replay from the same repetition.** The harness
   already timed both; `--mode` is not read under `--csv`. Columns:
   `guard,payload,shape,threads,mode,comms,wall_s,comm_per_s,comm_per_s_per_thread,decisions,phlo_per_comm,repetition,commit,note`.
7. **A cell that does not fire has no time.** Under `--csv` the first
   repetition that is not valid ends the run with one row for play and one
   for replay whose time columns are empty and whose note is the refusal.
   The scripts run `--counts` first and time a cell only when it fires.
8. **The scripts set `RUST_MIN_STACK=8388608`**, the value of
   `.cargo/config.toml`. See the findings.
9. **Widths of the timed runs are guesses**: 1024 COMMs on distinct
   channels, 256 on one channel (`WIDTH_DISTINCT`, `WIDTH_SHARED`). They
   were not sized by time here.

## Counts

Debug build, `--width 16`, `--counts`, 1 and 2 threads, 100 runs.

### Distinct channels

The counts at 1 thread and at 2 threads are equal in every cell. Each
firing cell: 16 COMMs, 48 events, 16 ledger cells; 16 decisions, or 0 for
`none`. The number is the deploy's phlo for the 16 COMMs.

| payload | none | true | structural | behavioral | scalar |
|---|---|---|---|---|---|
| `number` | 3,997 | 4,317 | not measurable (a) | not measurable (b) | 4,909 |
| `builtin-term` | 9,853 | 11,357 | 21,021 | 21,437 | 16,157 |
| `monoid3` | 30,941 | 37,213 | 47,757 | 47,293 | not measurable (c) |
| `wide31` | 31,053 | 37,309 | 47,789 | 47,389 | not measurable (c) |
| `regex` | 1,365,725 | 1,673,677 | 1,685,181 | 1,687,261 | 1,991,597 |

### One channel

Each firing cell: 16 COMMs, 48 events, 16 ledger cells at both thread
counts. Decisions and phlo depend on the schedule. Each entry is
decisions / phlo.

| payload | threads | none | true | structural | behavioral | scalar |
|---|---|---|---|---|---|---|
| `number` | 1 | 0 / 4,597 | 16 / 7,012 | (a) | (b) | 16 / 10,069 |
| `number` | 2 | 0 / 3,712 | 16 / 4,756 | (a) | (b) | 16 / 5,366 |
| `builtin-term` | 1 | 0 / 18,103 | 16 / 112,352 | 16 / 132,726 | 16 / 133,627 | 16 / 214,887 |
| `builtin-term` | 2 | 0 / 14,853 | 70 / 19,664 | 16 / 28,048 | 93 / 41,707 | 19 / 26,631 |
| `monoid3` | 1 | 0 / 70,371 | 16 / 533,613 | 16 / 555,642 | 16 / 554,888 | (c) |
| `monoid3` | 2 | 0 / 58,570 | 107 / 105,621 | 88 / 109,641 | 85 / 106,387 | (c) |
| `wide31` | 1 | 0 / 70,473 | 16 / 533,299 | 16 / 555,184 | 16 / 554,574 | (c) |
| `wide31` | 2 | 0 / 65,148 | 101 / 101,144 | 71 / 94,892 | 16 / 66,057 | (c) |
| `regex` | 1 | 0 / 3,384,920 | 16 / 27,248,042 | 16 / 27,271,726 | 16 / 27,275,446 | 16 / 51,136,307 |
| `regex` | 2 | 0 / 3,673,465 | 136 / 6,289,342 | 136 / 6,314,766 | 136 / 6,318,726 | 136 / 8,932,537 |

The rows at 2 threads are one run each. A second run of the same cell gave
other numbers (for example `builtin-term` `structural`: 35 decisions in one
run, 16 in the next).

### Not measurable

- (a) `number` x `structural`: `where c matches 7` with the datum `7`. The
  guard is decided (16 times on distinct channels, 31 and 81 on one channel)
  and no COMM fires: `0 COMMs, expected 16`.
- (b) `number` x `behavioral`: ``play errors: Parser error: Normalizer error: a modality `<|..|>` stands only in the where-condition of a receive, `x matches (cond)` (at 1:50 - 1:59)``.
- (c) `monoid3`, `wide31` x `scalar`: `the payload holds no scalar for the receive to bind` (the harness's own text; nothing is run).

21 of 25 cells fire, in both shapes.

## Findings

1. **On one channel the guard is decided for more than one candidate.** With
   16 holding guards the play log holds between 16 and 136 = 16 x 17 / 2
   decisions. 136 is what all receives waiting before the first send gives
   when each arrival decides the guard for every candidate. Not traced in
   the node; read from the counts only.
2. **On one channel the phlo of a deploy depends on the schedule**, with and
   without a guard. P's design (section 4) takes phlo for each COMM as
   independent of the processor count; on one channel it is not. Each CSV
   row carries its own `decisions` and `phlo_per_comm`.
3. **On one channel at 1 thread a guard multiplies the phlo by 6 to 8** over
   `none` while the decisions stay at one for each COMM (`builtin-term`
   18,103 to 112,352; `regex` 3,384,920 to 27,248,042). Not traced.
4. **`where c matches 7` does not hold for the datum `7`** on an untyped
   channel, and `where c matches _` gives `Substitute error: Illegal
   Substitution [Var { var_instance: Some(Wildcard(WildcardMsg)) }]`. Not
   traced, not changed.
5. **The `regex` payload overflows the stack without `RUST_MIN_STACK`** in a
   debug build: `fatal runtime error: stack overflow, aborting`, at
   `--guard none`, 4 COMMs, 1 thread. With `RUST_MIN_STACK=8388608` it runs.
   `cargo run` in this repository sets the variable; a binary started
   directly does not have it. Not checked in a release build.
   `node/src/main.rs` sets no stack size for its workers (read only).
6. **The wall time of a cell includes compiling the deploy**: `--width`
   typed quotes and conditions are parsed inside the timed `evaluate`. The
   existing workloads compile one small term. A cell's COMM rate is
   therefore a rate for compile and COMM together.

## To run

On the iMac, 1 thread and all cores, release build, one CSV:

```
scripts/bench/scaling/run-t1-imac.sh
```

On the Oracle host, 1, 2, 4, 8, 16 and 32 threads, cut to the cores of the
host:

```
scripts/bench/scaling/run-t1-oracle.sh
```

Both call `run-t1-matrix.sh`, which builds
`cargo build --release -p rholang --bin bench_par_scaling --features f1r3lang-ddl`,
runs `--counts` for each cell and then times the cells that fire. Output:
`target/scaling/t1-<UTC time>.csv` and the same name with `.counts.csv`.
`--out FILE`, `--no-build`, `--bin PATH`, and the environment variables
`GUARDS`, `PAYLOADS`, `SHAPES`, `WIDTH_DISTINCT`, `WIDTH_SHARED`, `WARMUP`,
`REPETITIONS` are read.

The counts of this file, in a session workspace:

```
RUST_MIN_STACK=8388608 target/debug/bench_par_scaling \
  --guard behavioral --payload regex --shape distinct --width 16 --threads 1 --counts
```

## What was run and what was only read

Run: the binary built in debug with `--features f1r3lang-ddl`; `--counts`
for the 25 cells in both shapes at 1 and 2 threads, `--width 16`; the 7 unit
tests of `scaling_workloads` (4 new); one run of the old workload `a1`
(valid); `run-t1-matrix.sh` on 6 cells at `--width 2` with the debug binary,
to check its rows, with its times discarded.

Not run: a release build; `run-t1-imac.sh` and `run-t1-oracle.sh` as
written; any timed run that was kept; any other test of the node; the
pre-push gate; `rustfmt` (the repository's configuration needs a nightly
formatter, which is not installed here; the new lines were kept under 100
columns by hand).

Only read: P's `matrix-design.md` on `f1r3lang-ca/opt-T`,
`where_condition_spec.rs`, `guard_comparison_spec.rs`,
`f1r3lang_where_e2e.rs`, `node/src/main.rs`.
