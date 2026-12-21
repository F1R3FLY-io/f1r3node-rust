#!/usr/bin/env bash
# OPT-P single-node timing with flame graphs, for macOS (Meredith's iMac).
# Times are measured here; they are not read in a session workspace.
#
# Builds the opt_workloads baseline test in release with debug symbols and
# profiles it with cargo-flamegraph (dtrace). One flame graph per run; the
# SVG lands in the output directory.
#
# Timing runs with the counter feature OFF (`shared/perf-counters` is not in
# the feature set): with it on, every allocation goes through the counting
# allocator and the profile times the counting, not the work. Counts are a
# separate concern — take them from a counters-on baseline run, not from here.
#
# Prereqs: cargo-flamegraph (`cargo install flamegraph`).
#
# Usage: scripts/opt-P/timing-macos-flamegraph.sh [OUTDIR]
set -euo pipefail

outdir="${1:-target/opt-P/flamegraph}"
mkdir -p "$outdir"

export RUST_MIN_STACK="${RUST_MIN_STACK:-134217728}"   # 128 MiB for wide par
export CARGO_PROFILE_RELEASE_DEBUG=1                   # symbols for the graph
features="f1r3lang-ddl"                                # counters OFF for timing

echo "Building the baseline test (release, with symbols)..."
cargo test -p rholang --release --features "$features" \
  --test opt_workloads --no-run

echo "Profiling the baseline run with dtrace..."
# --root: on macOS dtrace requires elevated privileges, so cargo-flamegraph
# re-runs the target under sudo. Drop --root only if you have granted dtrace
# to your shell (e.g. disabled SIP's dtrace restriction or use a signed
# dtrace); otherwise dtrace exits "permission denied" and the profile fails.
# --test selects the integration test binary tests/opt_workloads.rs; args
# after -- are the test harness's (filter `baseline`, --ignored, --exact).
cargo flamegraph --root \
  --output "$outdir/opt_workloads_baseline.svg" \
  --test opt_workloads -- baseline --ignored --exact \
  || {
    echo "cargo-flamegraph failed; falling back to a timed run without a graph." >&2
    /usr/bin/time -l cargo test -p rholang --release --features "$features" \
      --test opt_workloads -- --ignored --nocapture baseline \
      | tee "$outdir/opt_workloads_baseline.timing.txt"
    exit 0
  }

echo "Flame graph: $outdir/opt_workloads_baseline.svg"
