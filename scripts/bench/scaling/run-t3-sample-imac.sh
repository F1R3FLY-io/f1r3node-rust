#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat >&2 <<'TEXT'
usage: scripts/bench/scaling/run-t3-sample-imac.sh [--no-build] [--bin PATH]
Runs the cell none x number x distinct in the repeated-reduce mode at 1 and at 10 threads
and takes a 10 second sample of each with the macOS sampler.
Output: target/scaling/t3-1.sample.txt and target/scaling/t3-10.sample.txt, and beside
each a t3-<threads>.passes.txt with one line. passes and reduce_ms are counted in the first
SAMPLE_SECONDS after the sampler was started (window_ms), whatever time the sampler then took
to write (sampler_ms). long=1 when the sampler took more than twice SAMPLE_SECONDS.
ended_early=1 when the run had stopped before the sampler returned.
In a sample, the reduce of a pass is under sampled_reduce on the task that runs the loop
and under the tokio workers; the setup of a pass (a fresh space) is under sampled_setup.
Environment:
  THREADS         default "1 10"
  WIDTH           default 1024   COMMs of one pass
  LEAD_SECONDS    default 4      run time before the sample starts
  SAMPLE_SECONDS  default 10
  SAMPLE_GRACE    default 1800   seconds the sampled run is kept alive for the sampler
  CARGO_TARGET_DIR, RUST_MIN_STACK (default 8388608)
TEXT
	exit 2
}

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
target="${CARGO_TARGET_DIR:-${root}/target}"
bin="${target}/release/bench_par_scaling"
build=1
while [ $# -gt 0 ]; do
	case "$1" in
	--no-build)
		build=0
		shift
		;;
	--bin)
		bin="$2"
		build=0
		shift 2
		;;
	*) usage ;;
	esac
done

threads="${THREADS:-1 10}"
width="${WIDTH:-1024}"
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

command -v sample >/dev/null || {
	echo "the macOS sampler 'sample' is not on this host" >&2
	exit 1
}
if [ "$build" = 1 ]; then
	(cd "$root" && cargo build --release -p rholang --bin bench_par_scaling \
		--features f1r3lang-ddl) >&2
fi
[ -x "$bin" ] || {
	echo "missing $bin" >&2
	exit 1
}

mkdir -p "${target}/scaling"
for t in $threads; do
	out="${target}/scaling/t3-${t}.sample.txt"
	passes="${target}/scaling/t3-${t}.passes.txt"
	log="${target}/scaling/t3-${t}.passes.log"
	"$bin" --guard none --payload number --shape distinct --width "$width" --threads "$t" \
		--reduce-seconds "$((lead + seconds + grace))" >/dev/null 2>"$log" &
	pid=$!
	sleep "$lead"
	from="$(now_ms)"
	sample "$pid" "$seconds" -file "$out" >/dev/null 2>&1
	to="$(now_ms)"
	early=0
	kill "$pid" 2>/dev/null || early=1
	wait "$pid" 2>/dev/null || true
	passes_line "$log" "$from" "$to" "$t" "" "$early" >"$passes"
	rm -f "$log"
	cat "$passes"
done
