#!/usr/bin/env bash
set -euo pipefail

usage() {
	cat >&2 <<'TEXT'
usage: scripts/bench/scaling/run-t1-matrix.sh --threads "1 2 4" [--out FILE] [--no-build] [--bin PATH]
Runs every cell of the T-1 throughput matrix (guard x payload x shape) under --meter v6.
For each cell it first runs --counts once at 1 thread. A cell that does not fire is written
as rows with its refusal in the note column and is never timed. A cell that fires is timed
at each thread count, play and replay as separate rows. A thread count above the cores of
this host is left out.
Output: FILE (default target/scaling/t1-<UTC time>.csv) and FILE with the suffix
.counts.csv, the rows of the --counts runs.
Environment:
  GUARDS          default "none true structural behavioral scalar"
  PAYLOADS        default "number builtin-term monoid3 wide31 regex"
  SHAPES          default "distinct shared"
  WIDTH_DISTINCT  default 1024   COMMs of one run, shape distinct
  WIDTH_SHARED    default 256    COMMs of one run, shape shared
  WARMUP          default 3
  REPETITIONS     default 10
  CARGO_TARGET_DIR, RUST_MIN_STACK (default 8388608)
TEXT
	exit 2
}

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
target="${CARGO_TARGET_DIR:-${root}/target}"
out="${target}/scaling/t1-$(date -u +%Y%m%dT%H%M%SZ).csv"
threads=""
build=1
bin="${target}/release/bench_par_scaling"
while [ $# -gt 0 ]; do
	case "$1" in
	--threads)
		threads="$2"
		shift 2
		;;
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
[ -n "$threads" ] || usage

guards="${GUARDS:-none true structural behavioral scalar}"
payloads="${PAYLOADS:-number builtin-term monoid3 wide31 regex}"
shapes="${SHAPES:-distinct shared}"
width_distinct="${WIDTH_DISTINCT:-1024}"
width_shared="${WIDTH_SHARED:-256}"
warmup="${WARMUP:-3}"
repetitions="${REPETITIONS:-10}"
export RUST_MIN_STACK="${RUST_MIN_STACK:-8388608}"

commit="$(git -C "$root" rev-parse HEAD)"
if [ "$build" = 1 ]; then
	(cd "$root" && SCALING_COMMIT="$commit" cargo build --release -p rholang \
		--bin bench_par_scaling --features f1r3lang-ddl)
fi
[ -x "$bin" ] || {
	echo "missing $bin" >&2
	exit 1
}

cores="$(getconf _NPROCESSORS_ONLN)"
kept=""
for t in $threads; do
	if [ "$t" -le "$cores" ]; then
		case " $kept " in
		*" $t "*) ;;
		*) kept="$kept $t" ;;
		esac
	else
		echo "left out: $t threads, this host has $cores cores" >&2
	fi
done

mkdir -p "$(dirname "$out")"
counts="${out%.csv}.counts.csv"
"$bin" --csv --header >"$out"
"$bin" --counts --header >"$counts"

for shape in $shapes; do
	width="$width_distinct"
	[ "$shape" = shared ] && width="$width_shared"
	for payload in $payloads; do
		for guard in $guards; do
			cell="--guard $guard --payload $payload --shape $shape --width $width"
			proof="$("$bin" $cell --threads 1 --counts | tail -n 1)"
			echo "$proof" >>"$counts"
			if [ "$(echo "$proof" | cut -d, -f6)" != yes ]; then
				note="$(echo "$proof" | cut -d, -f15-)"
				echo "not measurable: $guard $payload $shape: $note" >&2
				for t in $kept; do
					for mode in play replay; do
						echo "$guard,$payload,$shape,$t,$mode,,,,,,,,$commit,$note" >>"$out"
					done
				done
				continue
			fi
			for t in $kept; do
				echo "timing: $guard $payload $shape, $t threads" >&2
				"$bin" $cell --threads "$t" --warmup "$warmup" --repetitions "$repetitions" \
					--csv >>"$out"
			done
		done
	done
done
echo "$out"
echo "$counts"
