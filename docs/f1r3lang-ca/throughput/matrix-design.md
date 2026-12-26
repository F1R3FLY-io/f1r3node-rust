# OPT-T: COMM/s/processor over (guard) x (payload)

Branch `f1r3lang-ca/opt-T`, cut from `f1r3lang-ca/integration` at
`2c7679ef`. This note records what Meredith's existing harness measures, the
matrix to add, the CSV it emits, which cells are live on the candidate and
which are not (with reasons, not gaps), and the exact host commands. Timings
are never taken in a session workspace; the workspace produces only counts.

## 1. Meredith's harness (read, not reinvented)

The harness is in the candidate tree, not under the branch names i was given
(`ca/feature-throughput-scaling-suite`, `ca/perf-seal-interning` are not on
this origin — they were cut in a fresh clone). It is:

- `rholang/src/bin/bench_par_scaling.rs` — the runner.
- `rholang/src/rust/interpreter/test_utils/scaling_workloads.rs` — the
  `Workload` (a1 antichain, a2 fan-out, a3 fork-join) and `Form` (one,
  two-same, two-foreign, compound seal cases) generators.

What it measures, per repetition: it builds a tokio multi-thread runtime,
evaluates a workload term under play (and, timed apart, replay), and records
wall time (`Instant`), CPU time and context switches (`getrusage`), COMM count
and event count (from the event log), the cost ledger tally (surfaces, cells,
`work_phlo`), the deploy `phlo`, and per-site lock-probe counts. It emits one
JSON object per repetition (`"layer":"L1"`, `comms_per_second`, `processors`,
`phlo`, …), after `--warmup` discarded repetitions.

How it sets the processor count: `--threads P` sets
`tokio::runtime::Builder::worker_threads(P)`; it also records
`available_parallelism()` as `affinity`. Meter modes: legacy / seals / v6
(`set_seal_records(true)` + `set_funding` + `charge_storage_left_in_space`).
Play vs replay are timed apart via `--mode`.

Can it run on `2c7679ef` as-is? Yes — it is a bin in that tree and builds and
runs there under `--features f1r3lang-ddl`. Two gaps for this task, nothing
more: (a) it has no guard x payload axis — only workload/form; (b) it emits
JSON, not CSV. The matrix and the CSV are what opt-T adds; the measurement
core, the envelope/seal arming, the play/replay-apart timing and the
validity checks are reused unchanged.

## 2. The matrix

Guards (the where-clause):

- **G0** no where clause — `for (@x <- ch) { … }`.
- **G1** `where {% true %}[t1]` — a trivial sealed guard.
- **G2** a simple structural boolean on the captured value, no checker —
  `where {% <boolean on x> %}[t1]`.
- **G3** a one-step behavioral test, one modality of the generated logic —
  `where {% c matches (<| <modality> |> <body>) %}[t1]`, the OSLF modality
  form (cf. `f1r3lang_where_e2e.rs` `RETURNS_YES`).

Payloads (the stored datum):

- **P0** a rho integer on an untyped channel — `@"ch"!(n)`.
- **P1** a theory term of a builtin numeric sort — **see §5: not expressible
  on the candidate.**
- **P2** Monoid, 3 constructors.
- **P3** 31 constructors.
- **P4** RegexNullable, body padded up to the 256-byte cap.
- **P5** a term of a theory with binders (System F).

Shapes (each live cell is run in both):

- **distinct** — independent COMMs on distinct channels (antichain shape);
  the scale-out case.
- **one-channel** — all data on one channel (contention / join search); run
  with a smaller top size than `distinct`.

Processors: 1, 2, 4, 8, 16, 32, skipping counts above the host's `nproc`.
Seal records on (meter v6). Play and replay timed apart. Each cell sized by
the counts (§4) so a run lasts single-digit seconds.

## 3. CSV (one row per run)

```
guard,payload,shape,processors,phase,comms,wall_s,comm_per_s,comm_per_s_per_proc,phlo_per_comm,note
```

`phase` is play or replay. `note` carries the reason for an N/A / refused row
(whose timing columns are empty), so a skipped cell is a row, not a gap.
`comms` and `phlo_per_comm` come from the counters-on run (§4); the timing
columns from the counters-off run (§6).

## 4. Counts (workspace, counters on)

Counts — COMMs and phlo per COMM per cell — are a counters-on run and are
workspace-appropriate (counts, not times). The workspace has `nproc = 2`, so
it validates the 1- and 2-processor rows and supplies `comms` and
`phlo_per_comm` for every live cell; the 4/8/16/32 rows are host-only and
their counts match the 1/2 rows (COMMs and phlo per COMM do not depend on the
processor count). These feed the CSV's `comms` and `phlo_per_comm` columns for
all processor rows.

## 5. Live / not-expressible cells on the candidate (with reasons)

Recorded as rows, not gaps:

| Cell | State | Reason |
| --- | --- | --- |
| G3 x P0 | N/A | a bare rho integer on an untyped channel has no generated logic, so there is no modality for G3 to test |
| P1 (whole column) | N/A | **this turn's finding** — an integer literal of a builtin numeric sort is rejected at the lexer before it reaches a term (`Parse(Lex)` at the first digit, every surface); the only builtin literal that lexes, a boolean, is dropped to a `^dynamic-unit` placeholder. No builtin-numeric term can be stored, so no cell in the P1 column has an inhabitant. Pinned by `rholang/tests/opt_t_p1_builtin_literal_spec.rs` |
| G2 x P5 | refused | R-11 — a structural/modal condition on a theory with binders is refused by name |
| G3 x P5 | refused | R-11 — likewise |

G0/G1 x P5 (store a binders term, guard-free or where-true) are expressible.
G0–G3 x {P2, P3, P4} and G0–G2 x P0 are the live body of the matrix.

## 6. Exact host commands

Build is the same on the iMac and the Oracle hosts; only `nproc` and the
processor sweep differ. Set `SCALING_COMMIT` so each row carries the commit.

Counters OFF (the timed runs), per live cell and shape, sweeping processors up
to the host `nproc`, play and replay timed apart:

```sh
# from the f1r3node-rust checkout, on the branch f1r3lang-ca/opt-T
export SCALING_COMMIT=$(git rev-parse --short HEAD)
export CARGO_PROFILE_RELEASE_DEBUG=0 RUSTUP_TOOLCHAIN=stable
MAX=$(nproc)                       # iMac: the core count; Oracle: 8 / 16 / 32
for P in 1 2 4 8 16 32; do
  [ "$P" -le "$MAX" ] || continue
  for PHASE in play replay; do
    cargo run --release --bin bench_par_scaling --features "f1r3lang-ddl" -- \
      --guard <g0|g1|g2|g3> --payload <p0|p2|p3|p4|p5> --shape <distinct|one> \
      --threads "$P" --mode "$PHASE" --meter v6 \
      --warmup 3 --repetitions 10 --label "<cell>-$PHASE-$P" --csv
  done
done
```

Counters ON (counts only, a separate run; not timed), same cells, one
processor count is enough since counts do not vary with processors:

```sh
cargo run --release --bin bench_par_scaling \
  --features "f1r3lang-ddl shared/perf-counters" -- \
  --guard <g> --payload <p> --shape <distinct|one> \
  --threads 1 --mode play --meter v6 --warmup 1 --repetitions 1 --counts
```

The `--guard/--payload/--shape/--csv/--counts` flags are the opt-T additions
to `bench_par_scaling`; `--workload/--form/--threads/--mode/--meter/--warmup/
--repetitions/--label` are Meredith's existing flags. Replay is timed by its
own invocation (`--mode replay`), never in the same process as play.
