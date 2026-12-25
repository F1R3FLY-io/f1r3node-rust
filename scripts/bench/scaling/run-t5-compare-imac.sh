#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat >&2 <<'TEXT'
usage: scripts/bench/scaling/run-t5-compare-imac.sh [--bins DIR] BASE O1 O2 O3 ALL
BASE, O1, O2, O3 and ALL are the commits of the five measuring builds, named M-base,
M-O-1, M-O-2, M-O-3 and M-all in the output.
1. Builds each commit in turn, in release, with and without the lock probes, and keeps
   the ten binaries. The checkout must be clean; it is put back where it was.
2. Counts: every distinct cell at 1 thread on each build, at WIDTH COMMs, and the regex
   payload at REGEX_WIDTH COMMs. Without REGEX_WIDTH the script doubles the width from 64
   on M-base while one regex cell takes 6 seconds or less, up to WIDTH, so that the five
   regex cells of a build take about a minute. If any row of a
   build (COMMs, events, phlo, ledger, event-log hash, ledger hash, note) differs from
   M-base's, the differing rows are printed and the script stops with status 1 before any
   timing. KEEP_GOING=1 times the builds all the same.
3. Times: none x number x distinct, none x monoid3 x distinct and none x number x shared at
   each thread count, stages on, the five builds one after the other for each cell.
4. Samples: none x number x distinct in the repeated-reduce mode at each thread count, the
   five builds one after the other.
Output, in target/scaling/t5-<UTC time>/:
  t5.csv                           the timed rows, with a first column `build`
  counts-<build>.csv               the rows of the counts pass
  t5-<build>-<threads>.sample.txt  the sample
  t5-<build>-<threads>.passes.txt  the passes during the sample: passes and reduce_ms are
                                   counted in the first SAMPLE_SECONDS after the sampler
                                   was started (window_ms), whatever time the sampler
                                   then took to write (sampler_ms). long=1 when the sampler
                                   took more than twice SAMPLE_SECONDS: read that sample
                                   with care. ended_early=1 when the run had stopped
                                   before the sampler returned.
  bin/                             the ten binaries
  notes.txt                        what differs between the builds' columns
--bins DIR uses the binaries of an earlier run (its bin directory) and builds nothing.
Environment:
  THREADS         default "1 10"
  WIDTH           default 1024   COMMs of a run, shape distinct, and of the counts pass
  REGEX_WIDTH     COMMs of a regex cell of the counts pass; found by the script if unset
  WIDTH_SHARED    default 256
  WARMUP          default 1
  REPETITIONS     default 5
  LEAD_SECONDS    default 4
  SAMPLE_SECONDS  default 10
  SAMPLE_GRACE    default 1800   seconds the sampled run is kept alive for the sampler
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
[ $# -eq 5 ] || usage
labels="M-base M-O-1 M-O-2 M-O-3 M-all"
commits="$1 $2 $3 $4 $5"

threads="${THREADS:-1 10}"
width="${WIDTH:-1024}"
width_shared="${WIDTH_SHARED:-256}"
warmup="${WARMUP:-1}"
repetitions="${REPETITIONS:-5}"
lead="${LEAD_SECONDS:-4}"
seconds="${SAMPLE_SECONDS:-10}"
grace="${SAMPLE_GRACE:-1800}"
export RUST_MIN_STACK="${RUST_MIN_STACK:-8388608}"

passes_line() {
	awk -v from="$2" -v to="$3" -v threads="$4" -v lead="$5" -v short="$6" -v width="$width" \
		-v seconds="$seconds" '
		BEGIN {
			until = from + seconds * 1000
			if (to < until) until = to
		}
		$1 == "pass" && $4 >= from && $4 <= until {
			passes += 1
			start = $3 < from ? from : $3
			reduce += $4 - start
		}
		END {
			long = (to - from > 2 * seconds * 1000) ? 1 : 0
			printf "%sthreads=%s comms_per_pass=%s sampler_ms=%d window_ms=%d passes=%d reduce_ms=%d long=%d ended_early=%d\n",
				lead, threads, width, to - from, until - from, passes, reduce, long, short
		}' "$1"
}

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

cat >"$out/notes.txt" <<TEXT
Builds: $labels
Commits: $commits
storage_rule_* columns: on M-base, M-O-2 and M-O-3 they are the one storage-rule mutex of
the meter. On M-O-1 and M-all that mutex is gone; the probe is on the lock of one shard of
the storage rule, so the columns are not the same lock.
cost_state_* columns: on M-O-1 and M-all no lock is taken at this site; they read 0.
On M-O-2 and M-all the compile pool is set to --threads before it is made.
TEXT

regex_width="${REGEX_WIDTH:-}"
if [ -z "$regex_width" ]; then
	regex_width=64
	while [ "$((regex_width * 2))" -le "$width" ]; do
		began=$SECONDS
		"$bins/M-base.plain" --guard scalar --payload regex --shape distinct \
			--width "$regex_width" --threads 1 --counts >/dev/null
		[ "$((SECONDS - began))" -le 6 ] || break
		regex_width="$((regex_width * 2))"
	done
fi
echo "regex width of the counts pass: $regex_width" >>"$out/notes.txt"

echo "counts: every distinct cell, 1 thread, $width COMMs, regex at $regex_width" >&2
for label in $labels; do
	rows="$out/counts-$label.csv"
	"$bins/$label.plain" --counts --header >"$rows"
	for payload in number builtin-term monoid3 wide31 regex; do
		cells="$width"
		[ "$payload" = regex ] && cells="$regex_width"
		for guard in none true structural behavioral scalar; do
			"$bins/$label.plain" --guard "$guard" --payload "$payload" --shape distinct \
				--width "$cells" --threads 1 --counts | tail -n 1 >>"$rows"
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
				--reduce-seconds "$((lead + seconds + grace))" >/dev/null 2>"$log" &
			pid=$!
			sleep "$lead"
			from="$(now_ms)"
			sample "$pid" "$seconds" -file "$out/t5-$label-$t.sample.txt" >/dev/null 2>&1
			to="$(now_ms)"
			early=0
			kill "$pid" 2>/dev/null || early=1
			wait "$pid" 2>/dev/null || true
			passes_line "$log" "$from" "$to" "$t" "build=$label " "$early" \
				>"$out/t5-$label-$t.passes.txt"
			rm -f "$log"
			cat "$out/t5-$label-$t.passes.txt" >&2
		done
	done
fi
[ "$differs" = 1 ] && exit 1
echo "$out"
