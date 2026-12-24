#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat >&2 <<'TEXT'
usage: scripts/bench/scaling/run-t5-compare-imac.sh [--bins DIR] BASE O1 O2 O12
BASE, O1, O2 and O12 are the commits of the four measuring builds, named M-base, M-O-1,
M-O-2 and M-O-12 in the output.
1. Builds each commit in turn, in release, with and without the lock probes, and keeps
   the eight binaries. The checkout must be clean; it is put back where it was.
2. Counts: every distinct cell at WIDTH COMMs and 1 thread on each build. If any row of a
   build (COMMs, events, phlo, ledger, event-log hash, ledger hash, note) differs from
   M-base's, the differing rows are printed and the script stops with status 1 before any
   timing. KEEP_GOING=1 times the builds all the same.
3. Times: none x number x distinct, none x monoid3 x distinct and none x number x shared at
   each thread count, stages on, the four builds one after the other for each cell.
4. Samples: none x number x distinct in the repeated-reduce mode at each thread count, the
   four builds one after the other.
Output, in target/scaling/t5-<UTC time>/:
  t5.csv                           the timed rows, with a first column `build`
  counts-<build>.csv               the rows of the counts pass
  t5-<build>-<threads>.sample.txt  the sample
  t5-<build>-<threads>.passes.txt  the passes during the sample
  bin/                             the eight binaries
--bins DIR uses the binaries of an earlier run (its bin directory) and builds nothing.
Environment:
  THREADS         default "1 10"
  WIDTH           default 1024   COMMs of a run, shape distinct, and of the counts pass
  WIDTH_SHARED    default 256
  WARMUP          default 1
  REPETITIONS     default 5
  LEAD_SECONDS    default 4
  SAMPLE_SECONDS  default 10
  SKIP_SAMPLE     set to 1 to leave step 4 out
  KEEP_GOING      set to 1 to go on after a difference in step 2
  CARGO_TARGET_DIR, RUST_MIN_STACK (default 8388608)
TEXT
	exit 2
}

if [ -z "${T5_COPY:-}" ]; then
	copy="$(mktemp -d)/run-t5-compare-imac.sh"
	cp "${BASH_SOURCE[0]}" "$copy"
	root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
	T5_COPY=1 T5_ROOT="$root" exec bash "$copy" "$@"
fi

root="$T5_ROOT"
target="${CARGO_TARGET_DIR:-${root}/target}"
bins=""
if [ "${1:-}" = --bins ]; then
	bins="$2"
	shift 2
fi
[ $# -eq 4 ] || usage
labels="M-base M-O-1 M-O-2 M-O-12"
commits="$1 $2 $3 $4"

threads="${THREADS:-1 10}"
width="${WIDTH:-1024}"
width_shared="${WIDTH_SHARED:-256}"
warmup="${WARMUP:-1}"
repetitions="${REPETITIONS:-5}"
lead="${LEAD_SECONDS:-4}"
seconds="${SAMPLE_SECONDS:-10}"
export RUST_MIN_STACK="${RUST_MIN_STACK:-8388608}"

now_ms() {
	perl -MTime::HiRes=time -e 'printf "%d\n", time * 1000'
}

if [ "${SKIP_SAMPLE:-}" != 1 ]; then
	command -v sample >/dev/null || {
		echo "the macOS sampler 'sample' is not on this host; SKIP_SAMPLE=1 leaves it out" >&2
		exit 1
	}
fi

out="${target}/scaling/t5-$(date -u +%Y%m%dT%H%M%SZ)"
mkdir -p "$out"

if [ -z "$bins" ]; then
	bins="$out/bin"
	mkdir -p "$bins"
	git -C "$root" diff --quiet && git -C "$root" diff --cached --quiet || {
		echo "the checkout has changes; commit or set them aside first" >&2
		exit 1
	}
	back="$(git -C "$root" symbolic-ref -q --short HEAD || git -C "$root" rev-parse HEAD)"
	trap 'git -C "$root" checkout -q "$back"' EXIT
	set -- $commits
	for label in $labels; do
		commit="$(git -C "$root" rev-parse --verify "$1^{commit}")"
		shift
		echo "building $label at $commit" >&2
		git -C "$root" checkout -q --detach "$commit"
		(cd "$root" && SCALING_COMMIT="$commit" cargo build --release -p rholang \
			--bin bench_par_scaling --features f1r3lang-ddl) >&2
		cp "${target}/release/bench_par_scaling" "$bins/$label.plain"
		(cd "$root" && SCALING_COMMIT="$commit" cargo build --release -p rholang \
			--bin bench_par_scaling --features "f1r3lang-ddl scaling-probes") >&2
		cp "${target}/release/bench_par_scaling" "$bins/$label.probes"
	done
	git -C "$root" checkout -q "$back"
	trap - EXIT
fi
for label in $labels; do
	for kind in plain probes; do
		[ -x "$bins/$label.$kind" ] || {
			echo "missing $bins/$label.$kind" >&2
			exit 1
		}
	done
done

echo "counts: every distinct cell, $width COMMs, 1 thread" >&2
for label in $labels; do
	rows="$out/counts-$label.csv"
	"$bins/$label.plain" --counts --header >"$rows"
	for payload in number builtin-term monoid3 wide31 regex; do
		for guard in none true structural behavioral scalar; do
			"$bins/$label.plain" --guard "$guard" --payload "$payload" --shape distinct \
				--width "$width" --threads 1 --counts | tail -n 1 >>"$rows"
		done
	done
done
differs=0
for label in $labels; do
	[ "$label" = M-base ] && continue
	if ! diff "$out/counts-M-base.csv" "$out/counts-$label.csv" >"$out/counts-$label.diff"; then
		differs=1
		echo "=======================================================================" >&2
		echo "COUNTS DIFFER: $label against M-base ('<' is M-base, '>' is $label)" >&2
		cat "$out/counts-$label.diff" >&2
		echo "=======================================================================" >&2
	else
		rm -f "$out/counts-$label.diff"
		echo "counts equal: $label and M-base" >&2
	fi
done
if [ "$differs" = 1 ] && [ "${KEEP_GOING:-}" != 1 ]; then
	echo "stopped before timing; the rows are in $out" >&2
	exit 1
fi

csv="$out/t5.csv"
echo "build,$("$bins/M-base.probes" --csv --header)" >"$csv"
for cell in "number distinct $width" "monoid3 distinct $width" "number shared $width_shared"; do
	set -- $cell
	for t in $threads; do
		for label in $labels; do
			echo "timing: $label, none $1 $2, $3 COMMs, $t threads" >&2
			"$bins/$label.probes" --guard none --payload "$1" --shape "$2" --width "$3" \
				--threads "$t" --warmup "$warmup" --repetitions "$repetitions" --stages --csv |
				sed "s/^/$label,/" >>"$csv"
		done
	done
done

if [ "${SKIP_SAMPLE:-}" != 1 ]; then
	for t in $threads; do
		for label in $labels; do
			echo "sampling: $label, $t threads" >&2
			log="$out/t5-$label-$t.passes.log"
			"$bins/$label.plain" --guard none --payload number --shape distinct \
				--width "$width" --threads "$t" \
				--reduce-seconds "$((lead + seconds + 2))" >/dev/null 2>"$log" &
			pid=$!
			sleep "$lead"
			from="$(now_ms)"
			sample "$pid" "$seconds" -file "$out/t5-$label-$t.sample.txt" >/dev/null 2>&1
			to="$(now_ms)"
			wait "$pid"
			awk -v from="$from" -v to="$to" -v threads="$t" -v width="$width" \
				-v build="$label" '
				$1 == "pass" && $4 >= from && $4 <= to {
					passes += 1
					start = $3 < from ? from : $3
					reduce += $4 - start
				}
				END {
					printf "build=%s threads=%s comms_per_pass=%s sampler_ms=%d passes=%d reduce_ms=%d\n",
						build, threads, width, to - from, passes, reduce
				}' "$log" >"$out/t5-$label-$t.passes.txt"
			rm -f "$log"
			cat "$out/t5-$label-$t.passes.txt" >&2
		done
	done
fi
[ "$differs" = 1 ] && exit 1
echo "$out"
