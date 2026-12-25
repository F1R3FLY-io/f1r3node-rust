#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat >&2 <<'TEXT'
usage: scripts/bench/scaling/run-o6-splitter-imac.sh [--bins DIR] BASE O6
Compares the builds M-base and M-O-6 on the three T-2 cells (none x number x distinct,
none x monoid3 x distinct, none x number x shared), stages on, at each thread count.
First a counts pass: on the two distinct cells the rows of `--counts`, with both hashes,
must be equal on the two builds, or the run stops with status 1 before any timing.
Then the rounds: each round runs one repetition of each build, after one warm-up, the
two builds one after the other; the build that goes first changes every round.
The binaries M-base.plain and M-O-6.plain are taken from DIR. Without --bins, or if one
is not there, the commits BASE and O6 are built in release with `f1r3lang-ddl`, without
the lock probes; the checkout must then be clean, and it is put back where it was.
Output, in target/scaling/o6-<UTC time>/:
  counts.csv  the rows of the counts pass, with first column `build`
  o6.csv      the timed rows, with first columns `build` and `round`
  load.txt    the load of the machine (uptime) before each round
Environment:
  THREADS         default "1 10"
  WIDTH_DISTINCT  default 1024
  WIDTH_SHARED    default 256
  ROUNDS          default 15
  CARGO_TARGET_DIR, RUST_MIN_STACK (default 8388608)
TEXT
	exit 2
}

if [ -z "${O6_COPY:-}" ]; then
	copy="$(mktemp -d)/run-o6-splitter-imac.sh"
	cp "${BASH_SOURCE[0]}" "$copy"
	root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
	O6_COPY=1 O6_ROOT="$root" exec bash "$copy" "$@"
fi

root="$O6_ROOT"
target="${CARGO_TARGET_DIR:-${root}/target}"
bins=""
if [ "${1:-}" = --bins ]; then
	bins="$2"
	shift 2
fi
[ $# -eq 0 ] || [ $# -eq 2 ] || usage
labels="M-base M-O-6"

threads="${THREADS:-1 10}"
width_distinct="${WIDTH_DISTINCT:-1024}"
width_shared="${WIDTH_SHARED:-256}"
rounds="${ROUNDS:-15}"
export RUST_MIN_STACK="${RUST_MIN_STACK:-8388608}"

there() {
	[ -n "$1" ] && [ -x "$1/M-base.plain" ] && [ -x "$1/M-O-6.plain" ]
}

out="${target}/scaling/o6-$(date -u +%Y%m%dT%H%M%SZ)"
mkdir -p "$out"
if ! there "$bins"; then
	[ $# -eq 2 ] || {
		echo "no binaries in '${bins}'; give the commits of M-base and M-O-6 to build them" >&2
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
			--bin bench_par_scaling --features f1r3lang-ddl) >&2
		cp "${target}/release/bench_par_scaling" "$bins/$label.plain"
	done
	git -C "$root" checkout -q "$back"
	trap - EXIT
fi
echo "binaries: $bins" >&2

counts="$out/counts.csv"
echo "build,$("$bins/M-O-6.plain" --counts --header)" >"$counts"
differ=0
for payload in number monoid3; do
	for t in $threads; do
		for label in $labels; do
			"$bins/$label.plain" --guard none --payload "$payload" --shape distinct \
				--width "$width_distinct" --threads "$t" --counts >"$out/row.$label" || true
			sed "s/^/$label,/" "$out/row.$label" >>"$counts"
		done
		if ! cmp -s "$out/row.M-base" "$out/row.M-O-6"; then
			echo "COUNTS DIFFER: none x $payload x distinct, $t threads" >&2
			differ=1
		fi
	done
done
rm -f "$out/row.M-base" "$out/row.M-O-6"
if [ "$differ" -ne 0 ]; then
	echo "the counts pass failed; no timing was taken. See $counts" >&2
	exit 1
fi
echo "counts pass: equal on both builds" >&2

csv="$out/o6.csv"
echo "build,round,$("$bins/M-O-6.plain" --csv --header)" >"$csv"
for cell in "number distinct $width_distinct" "monoid3 distinct $width_distinct" \
	"number shared $width_shared"; do
	set -- $cell
	for t in $threads; do
		round=1
		while [ "$round" -le "$rounds" ]; do
			order="M-base M-O-6"
			[ "$((round % 2))" -eq 0 ] && order="M-O-6 M-base"
			echo "cell=$1/$2 threads=$t round=$round $(uptime)" >>"$out/load.txt"
			echo "none $1 $2, $3 COMMs, $t threads, round $round of $rounds" >&2
			for label in $order; do
				"$bins/$label.plain" --guard none --payload "$1" --shape "$2" \
					--width "$3" --threads "$t" --warmup 1 --repetitions 1 --stages --csv |
					sed "s/^/$label,$round,/" >>"$csv"
			done
			round="$((round + 1))"
		done
	done
done
echo "$out"
