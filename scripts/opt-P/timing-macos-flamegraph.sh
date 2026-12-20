#!/usr/bin/env bash
# OPT-P single-node timing with flame graphs, for macOS (Meredith's iMac).
# Times are measured here; they are not read in a session workspace.
#
# Builds the opt_workloads baseline test in release with debug symbols and
# profiles it with cargo-flamegraph (dtrace). One flame graph per run; the
# SVG lands in the output directory. Counts come from the counter feature;
# this script is for where the time goes.
#
# Prereqs: cargo-flamegraph (`cargo install flamegraph`), and dtrace
# permissions (run under sudo, or grant the terminal Developer Tools).
#
# Usage: scripts/opt-P/timing-macos-flamegraph.sh [OUTDIR]
set -euo pipefail

outdir="${1:-target/opt-P/flamegraph}"
mkdir -p "$outdir"

export RUST_MIN_STACK="${RUST_MIN_STACK:-134217728}"   # 128 MiB for wide par
export CARGO_PROFILE_RELEASE_DEBUG=1                   # symbols for the graph
features="f1r3lang-ddl shared/perf-counters"

echo "Building the baseline test (release, with symbols)..."
cargo test -p rholang --release --features "$features" \
  --test opt_workloads --no-run

echo "Profiling the baseline run with dtrace..."
# --root uses sudo for dtrace on macOS; drop it if your terminal is granted.
cargo flamegraph --root \
  --output "$outdir/opt_workloads_baseline.svg" \
  --unit-test rholang -- opt_workloads baseline --ignored --exact \
  || {
    echo "cargo-flamegraph failed; falling back to a timed run without a graph." >&2
    /usr/bin/time -l cargo test -p rholang --release --features "$features" \
      --test opt_workloads -- --ignored --nocapture baseline \
      | tee "$outdir/opt_workloads_baseline.timing.txt"
    exit 0
  }

echo "Flame graph: $outdir/opt_workloads_baseline.svg"
