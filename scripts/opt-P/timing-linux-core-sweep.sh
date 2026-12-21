#!/usr/bin/env bash
# OPT-P 1/8/16/32-core sweep, for Linux hosts (Oracle). Times are measured
# here; they are not read in a session workspace.
#
# For each core count it pins the process to that many cores (taskset),
# caps Rayon's thread pool to match, runs the opt_workloads baseline, and
# records wall-clock time per core count. The counts themselves do not
# change with cores (they are deterministic); this measures how execution
# time scales with cores on each workload mix.
#
# Timing runs with the counter feature OFF (`shared/perf-counters` is not in
# the feature set): with it on, every allocation goes through the counting
# allocator and the wall time is the counting, not the work. Take counts from
# a separate counters-on baseline run, not from this sweep.
#
# Usage: scripts/opt-P/timing-linux-core-sweep.sh [OUTDIR]
set -euo pipefail

outdir="${1:-target/opt-P/core-sweep}"
mkdir -p "$outdir"

export RUST_MIN_STACK="${RUST_MIN_STACK:-134217728}"
features="f1r3lang-ddl"   # counters OFF for timing

echo "Building the baseline test (release)..."
CARGO_PROFILE_RELEASE_DEBUG=0 cargo test -p rholang --release \
  --features "$features" --test opt_workloads --no-run

# The test binary path (last freshly built artifact for this target).
bin="$(CARGO_PROFILE_RELEASE_DEBUG=0 cargo test -p rholang --release \
  --features "$features" --test opt_workloads --no-run --message-format=json 2>/dev/null \
  | jq -r 'select(.profile.test == true and (.target.name == "opt_workloads")) | .executable' \
  | tail -1)"
echo "test binary: $bin"

total_cores="$(nproc)"
for cores in 1 8 16 32; do
  if (( cores > total_cores )); then
    echo "skip ${cores}c: host has ${total_cores} cores" | tee -a "$outdir/sweep.txt"
    continue
  fi
  mask="0-$((cores - 1))"
  echo "=== ${cores} cores (taskset -c $mask, RAYON_NUM_THREADS=$cores) ===" \
    | tee -a "$outdir/sweep.txt"
  RAYON_NUM_THREADS="$cores" TOKIO_WORKER_THREADS="$cores" \
    taskset -c "$mask" \
    /usr/bin/time -v "$bin" baseline --ignored --nocapture --exact \
    >"$outdir/run-${cores}c.log" 2>"$outdir/time-${cores}c.log" || true
  grep -E "Elapsed \(wall|Maximum resident" "$outdir/time-${cores}c.log" \
    | sed "s/^/  ${cores}c: /" | tee -a "$outdir/sweep.txt"
done

echo "Sweep summary: $outdir/sweep.txt"
