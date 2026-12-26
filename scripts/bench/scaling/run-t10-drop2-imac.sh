#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat >&2 <<'TEXT'
usage: scripts/bench/scaling/run-t10-drop2-imac.sh [--bins DIR] DROP2 DROP2_OPT
Compares the builds M-drop2 and M-drop2-opt.
First a counts pass: on every T-1 distinct cell (5 guards x 5 payloads) at each thread
count of COUNT_THREADS, the rows of `--counts`, with both hashes, are compared on the two
builds. At 1 thread a row must be equal in full. At more than 1 thread the counts and the
ledger hash must be equal; a row that differs in the event-log hash only is printed and
counted, and does not stop the run, because which of a produce and a consume carries a
guard charge follows their order of arrival. Any other difference stops the run with
status 1 before any timing.
Then it waits until the 1-minute load average is under LOAD_MAX, for at most LOAD_WAIT
seconds, and records the load and the wait. It goes on when the wait ends, met or not.
Then the rounds, on the three T-2 cells (none x number x distinct, none x monoid3 x
distinct, none x number x shared), stages on, at each thread count of THREADS: each
round runs one repetition of each build, after one warm-up, the two builds one after the
other; the build that goes first changes every round.
The binaries M-drop2.plain and M-drop2-opt.plain are taken from DIR. Without --bins, or
if one is not there, the commits DROP2 and DROP2_OPT are built in release, without the
lock probes: M-drop2 with `f1r3lang-ddl`, M-drop2-opt with `f1r3lang-ddl bench-mimalloc`.
The checkout must then be clean, and it is put back where it was.
Output, in target/scaling/t10-<UTC time>/:
  counts.csv  the rows of the counts pass, with first column `build`
  firing.txt  for each build, how many rows of the counts pass fire
  t10.csv     the timed rows, with first columns `build` and `round`
  load.txt    the load wait, then the load of the machine (uptime) before each round
Environment:
  THREADS         default "1 10"
  COUNT_THREADS   default "1 2"
  WIDTH_COUNTS    default 64 (the regex payload: WIDTH_COUNTS_REGEX, default 16)
  WIDTH_DISTINCT  default 1024
  WIDTH_SHARED    default 256
  ROUNDS          default 15
  LOAD_MAX        default 2
  LOAD_WAIT       default 300
  CARGO_TARGET_DIR, RUST_MIN_STACK (default 8388608)
TEXT
	exit 2
}

if [ -z "${T10_COPY:-}" ]; then
	copy="$(mktemp -d)/run-t10-drop2-imac.sh"
	cp "${BASH_SOURCE[0]}" "$copy"
	root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
	T10_COPY=1 T10_ROOT="$root" exec bash "$copy" "$@"
fi

root="$T10_ROOT"
target="${CARGO_TARGET_DIR:-${root}/target}"
bins=""
if [ "${1:-}" = --bins ]; then
	bins="$2"
	shift 2
fi
[ $# -eq 0 ] || [ $# -eq 2 ] || usage
labels="M-drop2 M-drop2-opt"

threads="${THREADS:-1 10}"
count_threads="${COUNT_THREADS:-1 2}"
width_counts="${WIDTH_COUNTS:-64}"
width_counts_regex="${WIDTH_COUNTS_REGEX:-16}"
width_distinct="${WIDTH_DISTINCT:-1024}"
width_shared="${WIDTH_SHARED:-256}"
rounds="${ROUNDS:-15}"
load_max="${LOAD_MAX:-2}"
load_wait="${LOAD_WAIT:-300}"
export RUST_MIN_STACK="${RUST_MIN_STACK:-8388608}"

there() {
	[ -n "$1" ] && [ -x "$1/M-drop2.plain" ] && [ -x "$1/M-drop2-opt.plain" ]
}

features() {
	if [ "$1" = M-drop2-opt ]; then
		echo "f1r3lang-ddl bench-mimalloc"
	else
		echo "f1r3lang-ddl"
	fi
}

load_now() {
	uptime | sed 's/.*load average[s]*: *//' | tr -d ',' | cut -d' ' -f1
}

out="${target}/scaling/t10-$(date -u +%Y%m%dT%H%M%SZ)"
mkdir -p "$out"
if ! there "$bins"; then
	[ $# -eq 2 ] || {
		echo "no binaries in '${bins}'; give the commits of M-drop2 and M-drop2-opt" >&2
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
		echo "building $label at $commit with: $(features "$label")" >&2
		git -C "$root" checkout -q --detach "$commit"
		(cd "$root" && SCALING_COMMIT="$commit" cargo build --release -p rholang \
			--bin bench_par_scaling --features "$(features "$label")") >&2
		cp "${target}/release/bench_par_scaling" "$bins/$label.plain"
	done
	git -C "$root" checkout -q "$back"
	trap - EXIT
fi
echo "binaries: $bins" >&2

counts="$out/counts.csv"
echo "build,$("$bins/M-drop2-opt.plain" --counts --header)" >"$counts"
differ=0
noted=0
cells=0
for guard in none true structural behavioral scalar; do
	for payload in number builtin-term monoid3 wide31 regex; do
		width="$width_counts"
		[ "$payload" = regex ] && width="$width_counts_regex"
		for t in $count_threads; do
			for label in $labels; do
				"$bins/$label.plain" --guard "$guard" --payload "$payload" \
					--shape distinct --width "$width" --threads "$t" --counts \
					>"$out/row.$label" 2>/dev/null || true
				sed "s/^/$label,/" "$out/row.$label" >>"$counts"
			done
			cells="$((cells + 1))"
			if ! cmp -s "$out/row.M-drop2" "$out/row.M-drop2-opt"; then
				what="counts"
				if cmp -s <(sed -E 's/,[0-9a-f]{64}(,[0-9a-f]{64})$/\1/' "$out/row.M-drop2") \
					<(sed -E 's/,[0-9a-f]{64}(,[0-9a-f]{64})$/\1/' "$out/row.M-drop2-opt"); then
					what="the event-log hash only"
				fi
				echo "COUNTS DIFFER: $guard x $payload x distinct, $t threads: $what" >&2
				if [ "$what" = counts ] || [ "$t" -eq 1 ]; then
					differ=1
				else
					noted="$((noted + 1))"
				fi
			fi
		done
	done
done
rm -f "$out/row.M-drop2" "$out/row.M-drop2-opt"
for label in $labels; do
	fired="$(awk -F, -v b="$label" '$1 == b && $7 == "yes"' "$counts" | wc -l | tr -d ' ')"
	echo "cells firing: $label $fired of $cells rows" | tee -a "$out/firing.txt" >&2
done
if [ "$differ" -ne 0 ]; then
	echo "the counts pass failed; no timing was taken. See $counts" >&2
	exit 1
fi
echo "counts pass: $cells rows; none stops the run;" \
	"$noted differ in the event-log hash only at more than 1 thread" | tee -a "$out/firing.txt" >&2

waited=0
first="$(load_now)"
load="$first"
while awk -v l="$load" -v m="$load_max" 'BEGIN { exit !(l >= m) }' &&
	[ "$waited" -lt "$load_wait" ]; do
	sleep 10
	waited="$((waited + 10))"
	load="$(load_now)"
done
met=yes
awk -v l="$load" -v m="$load_max" 'BEGIN { exit !(l >= m) }' && met=no
echo "load wait: 1-minute load $first at the start, $load after ${waited}s;" \
	"under $load_max: $met" | tee "$out/load.txt" >&2

csv="$out/t10.csv"
echo "build,round,$("$bins/M-drop2-opt.plain" --csv --header)" >"$csv"
for cell in "number distinct $width_distinct" "monoid3 distinct $width_distinct" \
	"number shared $width_shared"; do
	set -- $cell
	for t in $threads; do
		round=1
		while [ "$round" -le "$rounds" ]; do
			order="M-drop2 M-drop2-opt"
			[ "$((round % 2))" -eq 0 ] && order="M-drop2-opt M-drop2"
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
