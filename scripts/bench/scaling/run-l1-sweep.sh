#!/usr/bin/env bash
# L1 reducer scaling sweep: one process for each point, pinned to P physical cores.
# Usage: scripts/bench/scaling/run-l1-sweep.sh [--out DIR] [--bin PATH] [--label TEXT]
# Environment (space-separated lists):
#   PROCESSORS  default "1 2 4 8 16 32 64", cut to the cores of this host
#   WORKLOADS   default "a1"            a1 antichain, a2 fan-out, a3 fork-collect
#   WIDTHS      default "256"           a width of the form "4P" is 4 x processors (weak scaling)
#   DEPTHS      default "256"
#   METERS      default "legacy seals v6"
#   MODES       default "play replay"
#   WARMUP      default 3
#   REPETITIONS default 10
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
out="${root}/target/scaling/$(date -u +%Y%m%dT%H%M%SZ)"
bin="${root}/target/release/bench_par_scaling"
label=""
while [ $# -gt 0 ]; do
	case "$1" in
	--out) out="$2" ;;
	--bin) bin="$2" ;;
	--label) label="$2" ;;
	*)
		echo "unknown option: $1" >&2
		exit 2
		;;
	esac
	shift 2
done

[ -x "$bin" ] || {
	echo "missing $bin: cargo build --release -p rholang --bin bench_par_scaling" >&2
	exit 1
}
command -v taskset >/dev/null || {
	echo "taskset is required" >&2
	exit 1
}

PROCESSORS="${PROCESSORS:-1 2 4 8 16 32 64}"
WORKLOADS="${WORKLOADS:-a1}"
WIDTHS="${WIDTHS:-256}"
DEPTHS="${DEPTHS:-256}"
METERS="${METERS:-legacy seals v6}"
MODES="${MODES:-play replay}"
WARMUP="${WARMUP:-3}"
REPETITIONS="${REPETITIONS:-10}"

mkdir -p "$out"
results="$out/l1.jsonl"
: >"$results"

# One usable logical CPU for each physical core, in NUMA node order.
allowed="$(taskset -cp $$ | sed 's/.*: //')"
mapfile -t usable < <(lscpu -p=CPU,CORE,SOCKET,NODE | grep -v '^#' |
	while IFS=, read -r cpu core socket node; do
		if taskset -c "$cpu" true 2>/dev/null; then echo "$cpu,$core,$socket,$node"; fi
	done |
	awk -F, '{ key = $3 "-" $2; if (!(key in seen)) { seen[key] = 1; print $4 "," $1 } }' |
	sort -t, -k1,1n -k2,2n | cut -d, -f2)
host_cores="${#usable[@]}"

commit="$(git -C "$root" rev-parse HEAD 2>/dev/null || echo unknown)"
branch="$(git -C "$root" rev-parse --abbrev-ref HEAD 2>/dev/null || echo unknown)"
dirty="$(git -C "$root" status --porcelain 2>/dev/null | wc -l | tr -d ' ')"
governor="$(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null || echo unavailable)"
{
	echo "commit=$commit"
	echo "branch=$branch"
	echo "uncommitted_files=$dirty"
	echo "label=$label"
	echo "kernel=$(uname -r)"
	echo "physical_cores_usable=$host_cores"
	echo "affinity_at_start=$allowed"
	echo "governor=$governor"
	echo "memory_kb=$(awk '/MemTotal/ { print $2 }' /proc/meminfo)"
	echo "rustc=$(rustc --version 2>/dev/null || echo unknown)"
	echo "--- lscpu"
	lscpu
} >"$out/host.txt"

for p in $PROCESSORS; do
	if [ "$p" -gt "$host_cores" ]; then
		echo "skip P=$p: this host has $host_cores usable physical cores" >&2
		continue
	fi
	cpus="$(
		IFS=,
		echo "${usable[*]:0:$p}"
	)"
	for workload in $WORKLOADS; do
		for width_spec in $WIDTHS; do
			case "$width_spec" in
			*P) width=$((${width_spec%P} * p)) ;;
			*) width="$width_spec" ;;
			esac
			for depth in $DEPTHS; do
				for meter in $METERS; do
					for mode in $MODES; do
						echo "P=$p cpus=$cpus $workload width=$width depth=$depth $meter $mode" >&2
						taskset -c "$cpus" "$bin" \
							--workload "$workload" --width "$width" --depth "$depth" \
							--threads "$p" --meter "$meter" --mode "$mode" \
							--warmup "$WARMUP" --repetitions "$REPETITIONS" \
							--label "${label}|width=${width_spec}" >>"$results"
					done
				done
			done
		done
	done
done

if [ ! -s "$results" ]; then
	echo "no sweep point ran: no processor count in PROCESSORS fits the $host_cores usable physical cores" >&2
	exit 1
fi
echo "$results"
