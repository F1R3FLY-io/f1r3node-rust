#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat >&2 <<'TEXT'
usage: scripts/bench/scaling/run-x1-alloc-imac.sh [--bins DIR]
The allocator experiment. Run it from a checkout of f1r3lang-ca/X-1-allocator.
Builds the harness binary of this checkout twice, in release with the lock probes: with
the system allocator, and with mimalloc as its global allocator (feature bench-mimalloc).
Then runs none x number x distinct, none x monoid3 x distinct and none x number x shared at
each thread count, stages on. Each round runs one repetition of each allocator, after one
warm-up, one after the other; the allocator that goes first changes every round.
Output, in target/scaling/x1-<UTC time>/:
  x1.csv     the rows, with first columns `allocator` and `round`
  load.txt   the load of the machine (uptime) before each round
  bin/       the two binaries
--bins DIR uses the binaries of an earlier run and builds nothing.
Environment:
  THREADS        default "1 10"
  WIDTH          default 1024   COMMs of a run, shape distinct
  WIDTH_SHARED   default 256
  ROUNDS         default 5
  CARGO_TARGET_DIR, RUST_MIN_STACK (default 8388608)
TEXT
	exit 2
}

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
target="${CARGO_TARGET_DIR:-${root}/target}"
bins=""
if [ "${1:-}" = --bins ]; then
	bins="$2"
	shift 2
fi
[ $# -eq 0 ] || usage

threads="${THREADS:-1 10}"
width="${WIDTH:-1024}"
width_shared="${WIDTH_SHARED:-256}"
rounds="${ROUNDS:-5}"
export RUST_MIN_STACK="${RUST_MIN_STACK:-8388608}"

out="${target}/scaling/x1-$(date -u +%Y%m%dT%H%M%SZ)"
mkdir -p "$out"
if [ -z "$bins" ]; then
	bins="$out/bin"
	mkdir -p "$bins"
	commit="$(git -C "$root" rev-parse HEAD)"
	(cd "$root" && SCALING_COMMIT="$commit" cargo build --release -p rholang \
		--bin bench_par_scaling --features "f1r3lang-ddl scaling-probes") >&2
	cp "${target}/release/bench_par_scaling" "$bins/system"
	(cd "$root" && SCALING_COMMIT="$commit" cargo build --release -p rholang \
		--bin bench_par_scaling --features "f1r3lang-ddl scaling-probes bench-mimalloc") >&2
	cp "${target}/release/bench_par_scaling" "$bins/mimalloc"
fi
for allocator in system mimalloc; do
	[ -x "$bins/$allocator" ] || {
		echo "missing $bins/$allocator" >&2
		exit 1
	}
done

csv="$out/x1.csv"
echo "allocator,round,$("$bins/system" --csv --header)" >"$csv"
for cell in "number distinct $width" "monoid3 distinct $width" "number shared $width_shared"; do
	set -- $cell
	for t in $threads; do
		round=1
		while [ "$round" -le "$rounds" ]; do
			order="system mimalloc"
			[ "$((round % 2))" -eq 0 ] && order="mimalloc system"
			echo "none $1 $2 threads=$t round=$round $(uptime)" >>"$out/load.txt"
			echo "none $1 $2, $3 COMMs, $t threads, round $round of $rounds" >&2
			for allocator in $order; do
				"$bins/$allocator" --guard none --payload "$1" --shape "$2" --width "$3" \
					--threads "$t" --warmup 1 --repetitions 1 --stages --csv |
					sed "s/^/$allocator,$round,/" >>"$csv"
			done
			round="$((round + 1))"
		done
	done
done
echo "$out"
