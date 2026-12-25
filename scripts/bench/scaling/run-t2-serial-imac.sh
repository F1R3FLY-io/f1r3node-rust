#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat >&2 <<'TEXT'
usage: scripts/bench/scaling/run-t2-serial-imac.sh [--out FILE] [--no-build] [--bin PATH]
Runs three cells with no guard, at 1 and 10 threads, with the evaluation split into its
stages and the lock probes on: number x distinct, monoid3 x distinct, number x shared.
Each repetition is two rows, play and replay. The stage columns are setup, compile,
reduce and after, wall and CPU; the lock columns are acquisitions, contended and wait
for each probed site.
Output: FILE (default target/scaling/t2-<UTC time>.csv).
Environment:
  THREADS         default "1 10"
  WIDTH_DISTINCT  default 1024   COMMs of one run, shape distinct
  WIDTH_SHARED    default 256    COMMs of one run, shape shared
  WARMUP          default 1
  REPETITIONS     default 5
  CARGO_TARGET_DIR, RUST_MIN_STACK (default 8388608)
TEXT
	exit 2
}

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
target="${CARGO_TARGET_DIR:-${root}/target}"
out="${target}/scaling/t2-$(date -u +%Y%m%dT%H%M%SZ).csv"
bin="${target}/release/bench_par_scaling"
build=1
while [ $# -gt 0 ]; do
	case "$1" in
	--out)
		out="$2"
		shift 2
		;;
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
width_distinct="${WIDTH_DISTINCT:-1024}"
width_shared="${WIDTH_SHARED:-256}"
warmup="${WARMUP:-1}"
repetitions="${REPETITIONS:-5}"
export RUST_MIN_STACK="${RUST_MIN_STACK:-8388608}"

commit="$(git -C "$root" rev-parse HEAD)"
if [ "$build" = 1 ]; then
	(cd "$root" && SCALING_COMMIT="$commit" cargo build --release -p rholang \
		--bin bench_par_scaling --features "f1r3lang-ddl scaling-probes")
fi
[ -x "$bin" ] || {
	echo "missing $bin" >&2
	exit 1
}

mkdir -p "$(dirname "$out")"
"$bin" --csv --header >"$out"
for cell in "number distinct $width_distinct" "monoid3 distinct $width_distinct" \
	"number shared $width_shared"; do
	set -- $cell
	for t in $threads; do
		echo "timing: none $1 $2, $3 COMMs, $t threads" >&2
		"$bin" --guard none --payload "$1" --shape "$2" --width "$3" --threads "$t" \
			--warmup "$warmup" --repetitions "$repetitions" --stages --csv >>"$out"
	done
done
echo "$out"
