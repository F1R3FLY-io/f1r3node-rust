#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat >&2 <<'TEXT'
usage: scripts/bench/scaling/run-t6-rerun-imac.sh [--bins DIR] [O2 ALL]
Reruns one cell, none x monoid3 x distinct, on the builds M-O-2 and M-all, stages on, at
each thread count. Each round runs one repetition of each build, after one warm-up, the
two builds one after the other; the build that goes first changes every round.
The binaries are taken from DIR, or without --bins from the bin directory of the newest
target/scaling/t5-* run. Only if M-O-2.probes or M-all.probes is not there are the two
commits O2 and ALL built, in release with the lock probes; the checkout must then be
clean, and it is put back where it was.
Output, in target/scaling/t6-<UTC time>/:
  t6.csv     the rows, with first columns `build` and `round`
  load.txt   the load of the machine (uptime) before each round
Environment:
  THREADS   default "1 10"
  WIDTH     default 1024
  ROUNDS    default 15
  CARGO_TARGET_DIR, RUST_MIN_STACK (default 8388608)
TEXT
	exit 2
}

if [ -z "${T6_COPY:-}" ]; then
	copy="$(mktemp -d)/run-t6-rerun-imac.sh"
	cp "${BASH_SOURCE[0]}" "$copy"
	root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
	T6_COPY=1 T6_ROOT="$root" exec bash "$copy" "$@"
fi

root="$T6_ROOT"
target="${CARGO_TARGET_DIR:-${root}/target}"
bins=""
if [ "${1:-}" = --bins ]; then
	bins="$2"
	shift 2
fi
[ $# -eq 0 ] || [ $# -eq 2 ] || usage
labels="M-O-2 M-all"

threads="${THREADS:-1 10}"
width="${WIDTH:-1024}"
rounds="${ROUNDS:-15}"
export RUST_MIN_STACK="${RUST_MIN_STACK:-8388608}"

there() {
	[ -n "$1" ] && [ -x "$1/M-O-2.probes" ] && [ -x "$1/M-all.probes" ]
}

if [ -z "$bins" ]; then
	bins="$(ls -d "${target}"/scaling/t5-*/bin 2>/dev/null | tail -n 1 || true)"
fi
out="${target}/scaling/t6-$(date -u +%Y%m%dT%H%M%SZ)"
mkdir -p "$out"
if ! there "$bins"; then
	[ $# -eq 2 ] || {
		echo "no binaries in '${bins}'; give the commits of M-O-2 and M-all to build them" >&2
		exit 1
	}
	bins="$out/bin"
	mkdir -p "$bins"
	git -C "$root" diff --quiet && git -C "$root" diff --cached --quiet || {
		echo "the checkout has changes; commit or set them aside first" >&2
		exit 1
	}
	back="$(git -C "$root" symbolic-ref -q --short HEAD || git -C "$root" rev-parse HEAD)"
	trap 'git -C "$root" checkout -q "$back"' EXIT
	for label in $labels; do
		commit="$(git -C "$root" rev-parse --verify "$1^{commit}")"
		shift
		echo "building $label at $commit" >&2
		git -C "$root" checkout -q --detach "$commit"
		(cd "$root" && SCALING_COMMIT="$commit" cargo build --release -p rholang \
			--bin bench_par_scaling --features "f1r3lang-ddl scaling-probes") >&2
		cp "${target}/release/bench_par_scaling" "$bins/$label.probes"
	done
	git -C "$root" checkout -q "$back"
	trap - EXIT
fi
echo "binaries: $bins" >&2

csv="$out/t6.csv"
echo "build,round,$("$bins/M-all.probes" --csv --header)" >"$csv"
for t in $threads; do
	round=1
	while [ "$round" -le "$rounds" ]; do
		order="M-O-2 M-all"
		[ "$((round % 2))" -eq 0 ] && order="M-all M-O-2"
		echo "threads=$t round=$round $(uptime)" >>"$out/load.txt"
		echo "threads $t, round $round of $rounds" >&2
		for label in $order; do
			"$bins/$label.probes" --guard none --payload monoid3 --shape distinct \
				--width "$width" --threads "$t" --warmup 1 --repetitions 1 --stages --csv |
				sed "s/^/$label,$round,/" >>"$csv"
		done
		round="$((round + 1))"
	done
done
echo "$out"
