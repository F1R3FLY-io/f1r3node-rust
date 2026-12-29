#!/usr/bin/env bash
set -Eeuo pipefail
# Many assertions are plain test and grep commands. Name the one that fails.
trap '[[ $- == *e* ]] && printf "FAIL: line %s: %s\n" "$LINENO" "$BASH_COMMAND" >&2' ERR

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TMP="$(mktemp -d)"
DRIVER_PID=""
cleanup() {
	local pid_file
	[ -z "$DRIVER_PID" ] || kill "$DRIVER_PID" 2>/dev/null || true
	for pid_file in "$TMP"/fake-writer-*.pid "$TMP"/fake-unmarked-*.pid "$TMP"/stale-writer-*.pid "$TMP/unrelated.pid"; do
		[ ! -s "$pid_file" ] || kill -KILL "$(cat "$pid_file")" 2>/dev/null || true
	done
	rm -rf "$TMP"
}
trap cleanup EXIT
# live_pid PID: the process runs and is not a zombie.
live_pid() {
	local state
	state="$(awk '{print $3}' "/proc/$1/stat" 2>/dev/null)" || return 1
	[ -n "$state" ] && [ "$state" != Z ]
}
# The harness wrapper fails host-control stop-owned when FAKE_STOP_OWNED_FAIL=1.
REAL_SOAK_HARNESS_BIN="${SOAK_HARNESS_BIN:-$ROOT/target/debug/casper-soak}"
mkdir -p "$TMP/harness"
cat >"$TMP/harness/casper-soak" <<SH
#!/usr/bin/env bash
if [ "\${FAKE_STOP_OWNED_FAIL:-0}" = 1 ] && [ "\${1:-} \${2:-}" = 'host-control stop-owned' ]; then
	echo 'simulated stop-owned failure' >&2
	exit 1
fi
exec "$REAL_SOAK_HARNESS_BIN" "\$@"
SH
chmod +x "$TMP/harness/casper-soak"
mkdir -p "$TMP/bin" "$TMP/system-integration/conf"
printf 'protocol-version = 1\n' >"$TMP/system-integration/conf/rust.conf"
cat >"$TMP/bin/poetry" <<'SH'
#!/usr/bin/env bash
trap 'exit 143' TERM INT
printf '%s\n' "$$" >"$FAKE_POETRY_PID_FILE"
# A subprocess node runs in its own session, so the timeout(1) signal to the
# pytest process group does not reach it. Only the owner marker that it
# inherits identifies it.
if [ -n "${FAKE_WRITER_PID_FILE:-}" ]; then
	setsid bash -c 'printf "%s\n" "$$" >"$1"; while :; do sleep 1; done' fake-node "$FAKE_WRITER_PID_FILE" \
		</dev/null >/dev/null 2>&1 &
fi
# A real subprocess node names its session directory in its arguments. In soak
# 39711861154 the owner marker did not match such nodes after a deadline stop,
# so this node has no marker and only its argument identifies it.
if [ -n "${FAKE_UNMARKED_PID_FILE:-}" ]; then
	mkdir -p "$FAKE_ARCHIVE_DIR/session/validator2"
	env -u SOAK_PROCESS_OWNER setsid bash -c 'printf "%s\n" "$$" >"$1"; while :; do sleep 1; done' fake-node \
		"$FAKE_UNMARKED_PID_FILE" "$FAKE_ARCHIVE_DIR/session/validator2" </dev/null >/dev/null 2>&1 &
fi
# Docker sessions write monitor artifacts under log-archive/. Subprocess
# sessions write them under .subprocess-data/. The first scenario splits
# telemetry across the archive and legacy data roots.
mkdir -p "$FAKE_ARCHIVE_DIR/session" "$FAKE_DATA_DIR/session"
# Every harness CSV below is written CRLF (sed 's/$/\r/'): the real harness
# writes them with Python csv.writer, whose default line terminator is \r\n,
# so a fixture with bare \n would pass extractors that break in production.
cat <<'CSV' | sed 's/$/\r/' >"$FAKE_ARCHIVE_DIR/session/resource-timeseries.csv"
elapsed_s,node,memory_mb,cpu_percent,memory_limit_mb
1.0,rnode.test.validator1,256.0,10.0,0
1.0,rnode.test.validator2,512.0,20.0,0
CSV
# Per-core telemetry for validator1 only: validator2 must keep its "all"
# fallback row in the summary grid (mixed real/fallback rendering). The
# __system__ row is host state and must not become a grid node, and the
# non-numeric core id is a malformed row that must be rejected — the grid
# assertion below proves both filters.
# validator1 appears under BOTH container namings — the legacy
# "rnode.<network>." prefix and the bare per-iteration shard hash
# ("f6f7eb46.") that once leaked 42 columns into the published grid. The
# node id is the name's final dot-segment, so both rows must fold into one
# "validator1" key with the per-cell max (7.5 beats 3.0).
# CRLF matters most here: cpu_percent is the LAST column, so without
# CR-stripping every row fails the numeric check (smoke run 31547587950
# published an all-fallback grid exactly this way).
cat <<'CSV' | sed 's/$/\r/' >"$FAKE_ARCHIVE_DIR/session/resource-percore-timeseries.csv"
elapsed_s,node,core,cpu_percent
1.0,f6f7eb46.validator1,0,3.0
2.0,rnode.test.validator1,0,7.5
1.0,rnode.test.validator1,1,42.0
1.0,__system__,0,93.0
1.0,rnode.test.validator1,not-a-core,88.0
CSV
cat <<'CSV' | sed 's/$/\r/' >"$FAKE_DATA_DIR/session/node-metrics-timeseries.csv"
elapsed_s,node,metric,value
1.0,rnode.test.validator1,replay_cache_entries,12
1.0,rnode.test.validator1,replay_cache_retained_bytes,1048576
CSV
# The identical node log in BOTH roots (teardown archives a copy of a log
# that also lives under data/): counting metrics must see it once.
cat >"$FAKE_DATA_DIR/session/validator1.log" <<'LOG'
proposal rejected: too far ahead of the last finalized block
Propose timing: total_ms=3525
LOG
cp "$FAKE_DATA_DIR/session/validator1.log" "$FAKE_ARCHIVE_DIR/session/validator1.log"
printf 'fake pytest started\n'
if [ "${FAKE_CURRENT_FINALITY_FORMAT:-false}" = "true" ]; then
	printf '  Phase sustained: inclusion p50=18.3s p95=87.6s, finalization p50=85.1s p95=120.6s, LFB #19->#27 (7.9 blk/min), unfinalized=0\r\n'
	printf '  Phase sustained first node: finalization p50=500.0s p95=600.0s\n'
else
	printf 'low      |      30 |    1.0 |    1.9    5.9    5.9 |   90.0  100.0  101.0 |   45.4\r\n'
	printf 'sustained |    1200 |    4.0 |   18.3   87.6  106.6 |   85.1  120.6  133.3 |  -20.2\r\n'
fi
printf 'All-node LFBs at drain: {validator1: 12, validator2: 9} (spread 3 blocks)\n'
printf '  Phase high: inclusion p50=6.5s p95=11.6s, finalization p50=27.7s p95=35.6s, LFB #19->#27 (7.9 blk/min), unfinalized=13\n'
printf '  Node internals (validator1):\n'
printf 'ISSUE24_METRICS {"counters": {"block_creator_empty_block_built": {"delta": 4.0, "unit": "events"}}, "histograms": {}}\n'
if [ "${FAKE_EMIT_SOAK_METRIC:-false}" = "true" ]; then
	printf 'SOAK_METRIC name=lfb_spread value=4 phase=drain\n'
fi
while :; do sleep 1; done
SH
cat >"$TMP/bin/docker" <<'SH'
#!/usr/bin/env bash
[ -z "${FAKE_DOCKER_CALLS:-}" ] || printf '%s\n' "$*" >>"$FAKE_DOCKER_CALLS"
# FAKE_OWNED_CONTAINER is a node container of the soak owner. It is listed only
# after pytest ends, so the log probe of the running session does not read it.
owned_listed() {
	[ -n "${FAKE_OWNED_CONTAINER:-}" ] && [ -s "$FAKE_POETRY_PID_FILE" ] &&
		! kill -0 "$(cat "$FAKE_POETRY_PID_FILE")" 2>/dev/null &&
		printf '%s\n' "$*" | grep -q 'label=io.f1r3fly.soak.owner='
}
if [ "$1" = ps ] && owned_listed "$@"; then
	printf '%s\n' "$FAKE_OWNED_CONTAINER"
	exit 0
fi
if [ "$1" = inspect ] && [ "${!#}" = "${FAKE_OWNED_CONTAINER:-}" ]; then
	printf '%s\n' "$SOAK_WRITER_OWNER"
	exit 0
fi
case "$1" in
	ps)
		if printf '%s\n' "$*" | grep -q -- '--format' && [ -s "$FAKE_POETRY_PID_FILE" ]; then
			printf 'rnode.test.validator1\n'
		fi
		;;
	inspect) cat "$FAKE_POETRY_PID_FILE" ;;
	port) printf '0.0.0.0:40413\n' ;;
	rm|kill) exit 0 ;;
esac
SH
cat >"$TMP/bin/curl" <<'SH'
#!/usr/bin/env bash
if [ "${FAKE_V6_AUDIT:-0}" = 1 ]; then
	printf '%s\n' 'v6_conservation_audit_runs_total 9' 'v6_conservation_audit_failures_total 2'
else
	printf '%s\n' 'v7_conservation_audit_runs 3'
fi
cat <<'METRICS'
replay_cache_entries{source="casper"} 12
replay_cache_retained_bytes{source="casper"} 1048576
block_processing_active{source="block-processor"} 2
block_processing_parallel_limit{source="block-processor"} 2
block_processing_queue_pending{source="block-processor"} 7
v7_envelope_time_sum{source="casper",phase="play"} 0.0004
v7_envelope_time_count{source="casper",phase="play"} 10
v7_envelope_time_sum{source="casper",phase="replay"} 0.0006
v7_envelope_time_count{source="casper",phase="replay"} 10
accounting_seal_attribution_time_sum{source="casper",phase="play"} 0.0001
accounting_seal_attribution_time_count{source="casper",phase="play"} 20
rspace_comm_start_micros 1798000000123456
rspace_comm_cpu_seconds 2.5
rspace_comm_wall_seconds 10
rspace_comm_events{phase="execution",cpu="2"} 15
rspace_comm_events{cpu="3",phase="execution"} 5
rspace_comm_events{phase="replay",cpu="3"} 4
METRICS
SH
chmod +x "$TMP/bin/poetry" "$TMP/bin/docker" "$TMP/bin/curl"

test ! -e "$TMP/output"
PATH="$TMP/bin:$PATH" \
	FAKE_POETRY_PID_FILE="$TMP/fake-poetry.pid" \
	FAKE_DATA_DIR="$TMP/system-integration/integration-tests/data" \
	FAKE_ARCHIVE_DIR="$TMP/system-integration/integration-tests/log-archive" \
	SOAK_DURATION_SECONDS=120 \
	F1R3FLY_PROTOCOL_VERSION=7 \
	SOAK_COMM_THROUGHPUT=1 \
	SYSTEM_INTEGRATION_DIR="$TMP/system-integration" \
	SOAK_OUTPUT_DIR="$TMP/output" \
	SOAK_RSS_CEILING_MB=0 \
	SOAK_HOST_FREE_FLOOR_MB=0 \
	SOAK_GUARDIAN_POLL_SECONDS=1 \
	SOAK_MONITOR_SNAPSHOT_SECONDS=0.1 \
	"$ROOT/scripts/run-merge-recovery-soak.sh" >"$TMP/driver.log" 2>&1 &
DRIVER_PID=$!

for _ in $(seq 1 20); do
	[ -e "$TMP/output/iteration-00001-docker/.started" ] && break
	sleep 0.25
done
test -e "$TMP/output/iteration-00001-docker/.started"
grep -qx 'SAVED_PROTOCOL_VERSION=7' "$TMP/output/.soak-state"
jq -e '
  .target_ref == "unknown"
  and .protocol_version == 7
  and .target_sha == "unknown"
  and (.started_at | type) == "number"
  and .requested_seconds == 120
  and .iterations == 1
  and .failures == 0
' "$TMP/output/.soak-checkpoint-state.json" >/dev/null
for _ in $(seq 1 20); do
	[ -s "$TMP/output/iteration-00001-docker/resource-timeseries.csv" ] &&
		[ -s "$TMP/output/iteration-00001-docker/resource-percore-timeseries.csv" ] &&
		[ -s "$TMP/output/iteration-00001-docker/node-metrics-timeseries.csv" ] &&
		[ -s "$TMP/output/iteration-00001-docker/comm-validator1-1798000000123456.json" ] &&
		grep -q 'test.validator1.*12.*1048576.*2.*2.*7' \
			"$TMP/output/iteration-00001-docker/node-memory-timeseries.tsv" 2>/dev/null && break
	sleep 0.25
done
test -s "$TMP/output/iteration-00001-docker/resource-timeseries.csv"
test -s "$TMP/output/iteration-00001-docker/resource-percore-timeseries.csv"
test -s "$TMP/output/iteration-00001-docker/node-metrics-timeseries.csv"
grep -q 'test.validator1.*12.*1048576.*2.*2.*7' \
	"$TMP/output/iteration-00001-docker/node-memory-timeseries.tsv"
CA_LOG="$TMP/output/iteration-00001-docker/cost-accounting-metrics.log"
grep -qx 'SOAK_METRIC name=ca_envelope_mean_us value=50.000 node=rnode.test.validator1' "$CA_LOG"
grep -qx 'SOAK_METRIC name=ca_seal_attribution_mean_us value=5.000 node=rnode.test.validator1' "$CA_LOG"
grep -qx 'SOAK_METRIC name=ca_conservation_audit_failures value=0 node=rnode.test.validator1' "$CA_LOG"
grep -qx 'SOAK_METRIC name=ca_conservation_audit_runs value=3 node=rnode.test.validator1' "$CA_LOG"
test "$(grep -c 'name=ca_envelope_mean_us' "$CA_LOG")" -eq 1
printf '%s\n' 'injected orchestrator host guardian breach' \
	>"$TMP/output/host-guardian-breach.txt"

for _ in $(seq 1 20); do
	kill -0 "$DRIVER_PID" 2>/dev/null || break
	sleep 0.5
done
if kill -0 "$DRIVER_PID" 2>/dev/null; then
	cat "$TMP/driver.log" >&2
	echo 'soak driver did not stop promptly after guardian breach' >&2
	exit 1
fi
set +e
wait "$DRIVER_PID"
status=$?
set -e
DRIVER_PID=""
[ "$status" -eq 1 ]
test -s "$TMP/system-integration/integration-tests/log-archive/session/validator1.log"

test "$(find "$TMP/output" -maxdepth 1 -type d -name 'iteration-*' | wc -l | tr -d ' ')" = 1
grep -q '^host_protection_breach:' "$TMP/output/early-exit.txt"
grep -q '^early_exit_reason=host_protection_breach$' "$TMP/output/summary.txt"
jq -e '
  .iterations == 1
  and .failures == 1
  and .protocol_version == 7
  and .rss_peak_mb == 768
  and .cpu_peak_pct == 30
  and .cpu_peak_core_grid_pct == {"validator1": {"0": 7.5, "1": 42}, "validator2": {"all": 20}}
  and .comm_throughput.validator1.execution == {events:20,per_cpu:{"2":15,"3":5},events_per_second:2,events_per_cpu_second:8}
  and .comm_throughput.validator1.replay.events == 4
  and .iteration_metrics[0].exit_code == 1
  and .iteration_metrics[0].rss_peak_mb == 768
  and .iteration_metrics[0].finalization_latency == {p50_ms: 85100, p95_ms: 120600, p99_ms: 133300, samples: 2}
  and .finalization_p50_ms == 85100
  and .finalization_p95_ms == 120600
  and .finalization_p99_ms == 133300
  and .iteration_metrics[0].cpu_peak_per_node_pct == {"validator1": 10, "validator2": 20}
  and .iteration_metrics[0].cpu_peak_per_node_core_pct == {"validator1": {"0": 7.5, "1": 42}}
  and .iteration_metrics[0].too_far_ahead_errors == 1
  and .iteration_metrics[0].metrics.lfb_spread == {p50: 3, p95: 3, max: 3, min: 3, samples: 1}
  and .tracked_metrics.lfb_spread == {p50: 3, p95: 3, max: 3, samples: 1}
  and .tracked_metrics.ca_envelope_mean_us == {p50: 50, p95: 50, max: 50, samples: 1}
  and .tracked_metrics.ca_seal_attribution_mean_us == {p50: 5, p95: 5, max: 5, samples: 1}
  and .tracked_metrics.ca_conservation_audit_failures.max == 0
  and .tracked_metrics.ca_conservation_audit_runs.max == 3
' "$TMP/output/summary.json" >/dev/null
grep -q 'replay_cache_retained_bytes,1048576' \
	"$TMP/output/iteration-00001-docker/node-metrics-timeseries.csv"
jq -e -s 'length == 1 and .[0].session == 1 and .[0].provider == "docker" and .[0].phase == "high" and .[0].unfinalized == 13 and .[0].counters.block_creator_empty_block_built == 4' \
	"$TMP/output/iteration-00001-docker/issue24-phases.jsonl" >/dev/null
test ! -e "$TMP/output/iteration-00001-docker/.pytest-output.fifo"
test -s "$TMP/fake-poetry.pid"
if live_pid "$(cat "$TMP/fake-poetry.pid")"; then
	echo 'the fake pytest process survived the guardian stop' >&2
	exit 1
fi

# Scenario 2: the soak window ends mid-iteration. timeout(1) kills pytest and
# reports 124; the driver must write the deadline marker, NOT count the
# iteration as a failure (exit 0, no exit-code.txt, no early-exit), and still
# publish telemetry from the subprocess monitor root before the kill.
# The fake session also starts a detached node with the owner marker. The test
# starts a process with another owner marker. The end of the segment must stop
# only the node of its own owner.
# shellcheck disable=SC2016 # The inner bash expands $$ and $1.
SOAK_PROCESS_OWNER=00000000-0000-4000-8000-000000000000 \
	setsid bash -c 'printf "%s\n" "$$" >"$1"; while :; do sleep 1; done' unrelated "$TMP/unrelated.pid" \
	</dev/null >/dev/null 2>&1 &
disown
for _ in $(seq 1 20); do
	[ -s "$TMP/unrelated.pid" ] && break
	sleep 0.25
done
live_pid "$(cat "$TMP/unrelated.pid")"
mkdir -p "$TMP/si2/conf"
printf '  protocol-version = 1\n' >"$TMP/si2/conf/rust.conf"
PATH="$TMP/bin:$PATH" \
	FAKE_POETRY_PID_FILE="$TMP/fake-poetry-2.pid" \
	FAKE_WRITER_PID_FILE="$TMP/fake-writer-2.pid" \
	FAKE_UNMARKED_PID_FILE="$TMP/fake-unmarked-2.pid" \
	FAKE_DOCKER_CALLS="$TMP/docker-calls-2.txt" \
	FAKE_OWNED_CONTAINER=0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef \
	FAKE_DATA_DIR="$TMP/si2/integration-tests/data" \
	FAKE_ARCHIVE_DIR="$TMP/si2/integration-tests/.subprocess-data" \
	FAKE_EMIT_SOAK_METRIC=true \
	FAKE_V6_AUDIT=1 \
	FAKE_CURRENT_FINALITY_FORMAT=true \
	SOAK_DURATION_SECONDS=6 \
	SYSTEM_INTEGRATION_DIR="$TMP/si2" \
	SOAK_OUTPUT_DIR="$TMP/output2" \
	SOAK_RSS_CEILING_MB=0 \
	SOAK_HOST_FREE_FLOOR_MB=0 \
	SOAK_GUARDIAN_POLL_SECONDS=1 \
	SOAK_MONITOR_SNAPSHOT_SECONDS=0.1 \
	"$ROOT/scripts/run-merge-recovery-soak.sh" >"$TMP/driver2.log" 2>&1 &
DRIVER_PID=$!

writer_live_before_deadline=0
for _ in $(seq 1 60); do
	kill -0 "$DRIVER_PID" 2>/dev/null || break
	if [ "$writer_live_before_deadline" -eq 0 ] && [ -s "$TMP/fake-writer-2.pid" ] &&
		[ ! -e "$TMP/output2/iteration-00001-docker/deadline.txt" ] &&
		live_pid "$(cat "$TMP/fake-writer-2.pid")"; then
		writer_live_before_deadline=1
	fi
	sleep 0.5
done
if kill -0 "$DRIVER_PID" 2>/dev/null; then
	cat "$TMP/driver2.log" >&2
	echo 'soak driver did not stop at its deadline' >&2
	exit 1
fi
set +e
wait "$DRIVER_PID"
status=$?
set -e
DRIVER_PID=""
if [ "$status" -ne 0 ]; then
	cat "$TMP/driver2.log" >&2
	echo "deadline-killed iteration must not fail the soak (driver exited $status)" >&2
	exit 1
fi

test -e "$TMP/output2/iteration-00001-docker/deadline.txt"
test ! -e "$TMP/output2/iteration-00001-docker/exit-code.txt"
test ! -e "$TMP/output2/early-exit.txt"
test ! -e "$TMP/output2/writer-stop-failure.txt"
grep -q '^early_exit_reason=none$' "$TMP/output2/summary.txt"
# A deadline stop skips the failure-evidence copy. The evidence of the stopped
# session is its log, its monitor snapshots, and its metrics. That evidence must
# remain after the writer stop. The stop kills owned containers and does not
# remove them, so their logs also remain on the host.
grep -q '^fake pytest started' "$TMP/output2/iteration-00001-docker/pytest.log"
test -s "$TMP/output2/iteration-00001-docker/resource-timeseries.csv"
grep -q '^kill 0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef$' "$TMP/docker-calls-2.txt" || {
	echo 'the writer stop did not kill the owned container' >&2
	exit 1
}
if grep -q '^rm ' "$TMP/docker-calls-2.txt"; then
	echo 'the writer stop removed a container' >&2
	exit 1
fi
# The node-metrics copy is gzipped once its iteration ends (scenario 1 keeps
# it plain because the guardian breach runs under the emergency deadline).
test ! -e "$TMP/output2/iteration-00001-docker/node-metrics-timeseries.csv"
gzip -dc "$TMP/output2/iteration-00001-docker/node-metrics-timeseries.csv.gz" |
	grep -q 'replay_cache_retained_bytes,1048576'
jq -e '
  .iterations == 1
  and .failures == 0
  and .protocol_version == 1
  and .providers.docker == {iterations: 1, failures: 0, avg_duration_s: .providers.docker.avg_duration_s}
  and .rss_peak_mb == 768
  and .cpu_peak_pct == 30
  and .cpu_peak_core_grid_pct == {"validator1": {"0": 7.5, "1": 42}, "validator2": {"all": 20}}
  and .comm_throughput == null
  and .tracked_metrics.ca_conservation_audit_runs.max == 9
  and .tracked_metrics.ca_conservation_audit_failures.max == 2
  and .iteration_metrics[0].exit_code == 124
  and .iteration_metrics[0].deadline_truncated == true
  and .iteration_metrics[0].rss_peak_mb == 768
  and .iteration_metrics[0].finalization_latency == {p50_ms: 85100, p95_ms: 120600, p99_ms: null, samples: 2}
  and .finalization_p50_ms == 85100
  and .finalization_p95_ms == 120600
  and .finalization_p99_ms == null
  and .iteration_metrics[0].cpu_peak_per_node_pct == {"validator1": 10, "validator2": 20}
  and .iteration_metrics[0].cpu_peak_per_node_core_pct == {"validator1": {"0": 7.5, "1": 42}}
  and .iteration_metrics[0].metrics.lfb_spread == {p50: 4, p95: 4, max: 4, min: 4, samples: 1}
  and .tracked_metrics.lfb_spread == {p50: 4, p95: 4, max: 4, samples: 1}
' "$TMP/output2/summary.json" >/dev/null
test -s "$TMP/fake-poetry-2.pid"
if live_pid "$(cat "$TMP/fake-poetry-2.pid")"; then
	echo 'the fake pytest process survived the deadline stop' >&2
	exit 1
fi
# The segment owns the node, and the next segment gets a new owner marker,
# so no later segment stops a node that survives this one (most likely the
# disk growth of runs 39194089405 and 39369559337).
[ "$writer_live_before_deadline" -eq 1 ] || {
	echo 'the detached node did not run before the deadline' >&2
	exit 1
}
if live_pid "$(cat "$TMP/fake-writer-2.pid")"; then
	echo 'a node of the deadline-stopped session survived the segment' >&2
	exit 1
fi
live_pid "$(cat "$TMP/unrelated.pid")" || {
	echo 'the segment stopped a process of another owner' >&2
	exit 1
}
test -s "$TMP/fake-unmarked-2.pid"
if live_pid "$(cat "$TMP/fake-unmarked-2.pid")"; then
	echo 'a node without the owner marker survived the segment' >&2
	exit 1
fi
grep -Eq "^segment=1 pid=$(cat "$TMP/fake-unmarked-2.pid") name=bash reason=arguments environment=readable owner=absent\$" \
	"$TMP/output2/residual-writers.txt" || {
	cat "$TMP/output2/residual-writers.txt" >&2 2>/dev/null || true
	echo 'the residual record does not name the unmarked node' >&2
	exit 1
}

mkdir -p "$TMP/bin3" "$TMP/si3" "$TMP/tmp3/test-stale" "$TMP/tmp3/test-live" "$TMP/runner3/_diag"
perl -e 'utime $^T - 7200, $^T - 7200, @ARGV' "$TMP/tmp3/test-stale"
printf '7000\n' >"$TMP/fake-df-avail"
cat >"$TMP/bin3/df" <<'SH'
#!/usr/bin/env bash
printf 'Filesystem 1M-blocks Used Available Capacity Mounted on\n'
printf '/dev/fake 47000 40000 %s 85%% /\n' "$(cat "$FAKE_DF_AVAIL_FILE")"
SH
cat >"$TMP/bin3/docker" <<'SH'
#!/usr/bin/env bash
exit 0
SH
chmod +x "$TMP/bin3/df" "$TMP/bin3/docker"
PATH="$TMP/bin3:$TMP/bin:$PATH" \
	FAKE_DF_AVAIL_FILE="$TMP/fake-df-avail" \
	FAKE_POETRY_PID_FILE="$TMP/fake-poetry-3.pid" \
	FAKE_DATA_DIR="$TMP/si3/integration-tests/data" \
	FAKE_ARCHIVE_DIR="$TMP/si3/integration-tests/log-archive" \
	SOAK_DURATION_SECONDS=120 \
	SYSTEM_INTEGRATION_DIR="$TMP/si3" \
	SOAK_OUTPUT_DIR="$TMP/output3" \
	SOAK_RSS_CEILING_MB=0 \
	SOAK_HOST_FREE_FLOOR_MB=0 \
	SOAK_TMP_ROOT="$TMP/tmp3" \
	SOAK_RUNNER_ROOT="$TMP/runner3" \
	SOAK_GUARDIAN_POLL_SECONDS=1 \
	SOAK_MONITOR_SNAPSHOT_SECONDS=0.1 \
	"$ROOT/scripts/run-merge-recovery-soak.sh" >"$TMP/driver3.log" 2>&1 &
DRIVER_PID=$!

for _ in $(seq 1 60); do
	kill -0 "$DRIVER_PID" 2>/dev/null || break
	sleep 0.5
done
if kill -0 "$DRIVER_PID" 2>/dev/null; then
	cat "$TMP/driver3.log" >&2
	echo 'soak driver did not stop when hygiene left free space inside the band' >&2
	exit 1
fi
set +e
wait "$DRIVER_PID"
status=$?
set -e
DRIVER_PID=""
if [ "$status" -ne 1 ]; then
	cat "$TMP/driver3.log" >&2
	echo "a no-op hygiene pass inside the band must fail the soak closed (driver exited $status)" >&2
	exit 1
fi

test -d "$TMP/tmp3/test-stale"
test -d "$TMP/tmp3/test-live"
grep -q 'free disk 7000MB inside hygiene band (floor 4096MB + band 4096MB); reclaiming' "$TMP/driver3.log"
grep -q '^disk hygiene: 7000MB free -> 7000MB free$' "$TMP/driver3.log"
if grep -q '^disk usage: ' "$TMP/driver3.log"; then
	echo 'a no-op hygiene pass printed a disk usage snapshot' >&2
	exit 1
fi
grep -q '^host_protection_breach: disk floor: free 7000MB still inside hygiene band (floor 4096MB + band 4096MB) after hygiene$' \
	"$TMP/output3/early-exit.txt"
grep -q 'still inside hygiene band' "$TMP/output3/protection-breach.txt"
grep -q '^early_exit_reason=host_protection_breach$' "$TMP/output3/summary.txt"
grep -q "$TMP/output3" "$TMP/output3/disk-floor-breach.txt"
grep -q "$TMP/runner3/_diag" "$TMP/output3/disk-floor-breach.txt"
grep -q "$TMP/tmp3/test-live" "$TMP/output3/disk-floor-breach.txt"
test "$(find "$TMP/output3" -maxdepth 1 -type d -name 'iteration-*' | wc -l | tr -d ' ')" = 0
test ! -e "$TMP/fake-poetry-3.pid"

# A later segment of the ended soak does no work. Its summary must keep the
# reason of the earlier stop (run 39369559337 published early_exit_reason=none).
# The disk floor writes no guardian marker. A guardian marker restores the
# reason by another path, so this restart must not have one.
test ! -e "$TMP/output3/host-guardian-breach.txt"
PATH="$TMP/bin3:$TMP/bin:$PATH" \
	FAKE_DF_AVAIL_FILE="$TMP/fake-df-avail" \
	FAKE_POETRY_PID_FILE="$TMP/fake-poetry-3.pid" \
	FAKE_DATA_DIR="$TMP/si3/integration-tests/data" \
	FAKE_ARCHIVE_DIR="$TMP/si3/integration-tests/log-archive" \
	SOAK_DURATION_SECONDS=120 \
	SYSTEM_INTEGRATION_DIR="$TMP/si3" \
	SOAK_OUTPUT_DIR="$TMP/output3" \
	SOAK_RSS_CEILING_MB=0 \
	SOAK_HOST_FREE_FLOOR_MB=0 \
	SOAK_TMP_ROOT="$TMP/tmp3" \
	SOAK_RUNNER_ROOT="$TMP/runner3" \
	SOAK_GUARDIAN_POLL_SECONDS=1 \
	SOAK_MONITOR_SNAPSHOT_SECONDS=0.1 \
	timeout --signal=TERM --kill-after=2 60 "$ROOT/scripts/run-merge-recovery-soak.sh" >"$TMP/driver3b.log" 2>&1 || true
grep -q '^soak already ended (host_protection_breach: disk floor' "$TMP/driver3b.log"
grep -q '^segments=2$' "$TMP/output3/summary.txt"
grep -q '^early_exit_reason=host_protection_breach$' "$TMP/output3/summary.txt" || {
	cat "$TMP/output3/summary.txt" >&2
	echo 'a segment after the stop lost the early exit reason' >&2
	exit 1
}
test ! -e "$TMP/fake-poetry-3.pid"

# The writer stop at the end of a segment fails. The soak must fail closed: a
# failure marker, at least one saved failure, and a nonzero exit. A failed stop
# raises a count of 0 to 1 and keeps a higher count.
# writer_stop_failure_case NAME DURATION FLOOR_MB [PATH_PREFIX [NAME=VALUE...]]:
# runs one segment with a failing stop-owned and sets status.
writer_stop_failure_case() {
	local name="$1" duration="$2" floor="$3" prefix="${4:-}"
	shift 3
	[ "$#" -eq 0 ] || shift
	mkdir -p "$TMP/si-$name"
	status=0
	timeout --signal=TERM --kill-after=2 90 env PATH="$prefix$TMP/bin3:$TMP/bin:$PATH" "$@" \
		SOAK_HARNESS_BIN="$TMP/harness/casper-soak" \
		FAKE_STOP_OWNED_FAIL=1 \
		FAKE_DF_AVAIL_FILE="$TMP/fake-df-avail" \
		FAKE_POETRY_PID_FILE="$TMP/fake-poetry-$name.pid" \
		FAKE_WRITER_PID_FILE="$TMP/fake-writer-$name.pid" \
		FAKE_DATA_DIR="$TMP/si-$name/integration-tests/data" \
		FAKE_ARCHIVE_DIR="$TMP/si-$name/integration-tests/.subprocess-data" \
		SOAK_DURATION_SECONDS="$duration" \
		SYSTEM_INTEGRATION_DIR="$TMP/si-$name" \
		SOAK_OUTPUT_DIR="$TMP/output-$name" \
		SOAK_RSS_CEILING_MB=0 \
		SOAK_HOST_FREE_FLOOR_MB=0 \
		SOAK_DISK_FREE_FLOOR_MB="$floor" \
		SOAK_TMP_ROOT="$TMP/tmp3" \
		SOAK_RUNNER_ROOT="$TMP/runner3" \
		SOAK_GUARDIAN_POLL_SECONDS=1 \
		SOAK_MONITOR_SNAPSHOT_SECONDS=0.1 \
		"$ROOT/scripts/run-merge-recovery-soak.sh" >"$TMP/driver-$name.log" 2>&1 || status=$?
	[ "$status" -ne 124 ] || { cat "$TMP/driver-$name.log" >&2; echo "the $name scenario did not finish" >&2; exit 1; }
}

# Without an earlier stop reason, the failed stop becomes the reason.
writer_stop_failure_case stop-fail 6 0
[ "$status" -ne 0 ] || { cat "$TMP/driver-stop-fail.log" >&2; echo 'a failed writer stop passed the soak' >&2; exit 1; }
test -s "$TMP/output-stop-fail/writer-stop-failure.txt"
grep -q '^writer_stop_failed:' "$TMP/output-stop-fail/early-exit.txt"
grep -q '^FAILURES=1$' "$TMP/output-stop-fail/.soak-state"
grep -q '^failures=1$' "$TMP/output-stop-fail/summary.txt"
grep -q '^early_exit_reason=writer_stop_failed$' "$TMP/output-stop-fail/summary.txt"

# After a disk floor stop, the failed stop writes its marker. The soak has
# already failed for the same unconfirmed termination, so the count stays 1
# and the reason stays.
writer_stop_failure_case breach-stop-fail 120 4096
[ "$status" -ne 0 ] || { cat "$TMP/driver-breach-stop-fail.log" >&2; echo 'a failed writer stop passed the soak' >&2; exit 1; }
test -s "$TMP/output-breach-stop-fail/writer-stop-failure.txt"
grep -q '^host_protection_breach: disk floor' "$TMP/output-breach-stop-fail/early-exit.txt"
grep -q '^FAILURES=1$' "$TMP/output-breach-stop-fail/.soak-state"
grep -q '^early_exit_reason=host_protection_breach$' "$TMP/output-breach-stop-fail/summary.txt"

# A later segment of that soak does no work, and its writer stop also fails.
# It writes its marker, and the count and the reason of the earlier stop stay.
rm -f "$TMP/output-breach-stop-fail/writer-stop-failure.txt"
writer_stop_failure_case breach-stop-fail 120 4096
[ "$status" -ne 0 ] || { cat "$TMP/driver-breach-stop-fail.log" >&2; echo 'a failed writer stop passed the soak' >&2; exit 1; }
grep -q '^soak already ended (host_protection_breach: disk floor' "$TMP/driver-breach-stop-fail.log"
test -s "$TMP/output-breach-stop-fail/writer-stop-failure.txt"
grep -q '^host_protection_breach: disk floor' "$TMP/output-breach-stop-fail/early-exit.txt"
grep -q '^FAILURES=1$' "$TMP/output-breach-stop-fail/.soak-state"
grep -q '^segments=2$' "$TMP/output-breach-stop-fail/summary.txt"
grep -q '^early_exit_reason=host_protection_breach$' "$TMP/output-breach-stop-fail/summary.txt"

# Four owned node containers remain at the end of a segment. FAKE_STOP_MODE
# selects the docker behavior: slow (each inspect and kill takes
# FAKE_STOP_DELAY seconds, default 1), slow-inspect (only each inspect takes
# that time), vanish (each container exits before its inspect), exits (each
# container exits before its kill), or stuck (kill fails and the containers
# keep running).
mkdir -p "$TMP/bin-stop"
cat >"$TMP/bin-stop/docker" <<'SH'
#!/usr/bin/env bash
ended() {
	[ "${FAKE_ALWAYS_LIST:-0}" = 1 ] && return 0
	[ -s "$FAKE_POETRY_PID_FILE" ] && ! kill -0 "$(cat "$FAKE_POETRY_PID_FILE")" 2>/dev/null
}
if [ "$1" = ps ] && printf '%s\n' "$*" | grep -q 'label=io.f1r3fly.soak.owner='; then
	ended || exit 0
	for f in "$FAKE_CONTAINER_DIR"/*; do
		[ -e "$f" ] || continue
		if [ "$(cat "$f")" = running ] || [ "$2" = -aq ]; then basename "$f"; fi
	done
	exit 0
fi
if [ "$1" = inspect ] && [ -e "$FAKE_CONTAINER_DIR/${!#}" ]; then
	case "$FAKE_STOP_MODE" in slow | slow-inspect) sleep "${FAKE_STOP_DELAY:-1}" ;; esac
	if [ "$FAKE_STOP_MODE" = vanish ]; then
		rm -f "$FAKE_CONTAINER_DIR/${!#}"
		printf 'Error: No such container: %s\n' "${!#}" >&2
		exit 1
	fi
	printf '%s\n' "$SOAK_WRITER_OWNER"
	exit 0
fi
if [ "$1" = kill ]; then
	shift
	[ "$FAKE_STOP_MODE" != slow ] || sleep "${FAKE_STOP_DELAY:-1}"
	status=0
	for cid in "$@"; do
		case "$FAKE_STOP_MODE" in
			exits)
				printf 'exited\n' >"$FAKE_CONTAINER_DIR/$cid"
				printf 'Error: container %s is not running\n' "$cid" >&2
				status=1
				;;
			stuck)
				printf 'Error: cannot kill container: %s\n' "$cid" >&2
				status=1
				;;
			*) printf 'exited\n' >"$FAKE_CONTAINER_DIR/$cid" ;;
		esac
	done
	exit "$status"
fi
exec "$FAKE_BASE_DOCKER" "$@"
SH
chmod +x "$TMP/bin-stop/docker"

# writer_stop_case MODE [PATH_PREFIX [NAME=VALUE...]]: runs one segment with
# four owned containers and sets status. Each NAME=VALUE overrides a setting.
writer_stop_case() {
	local mode="$1" prefix="${2:-}" n
	shift
	[ "$#" -eq 0 ] || shift
	mkdir -p "$TMP/si-stop-$mode" "$TMP/containers-$mode"
	for n in 1 2 3 4; do
		printf 'running\n' >"$TMP/containers-$mode/$(printf 'c0ffee00000%s%052d' "$n" 0)"
	done
	status=0
	timeout --signal=TERM --kill-after=2 90 env PATH="$prefix$TMP/bin-stop:$TMP/bin3:$TMP/bin:$PATH" \
		FAKE_STOP_MODE="$mode" \
		FAKE_CONTAINER_DIR="$TMP/containers-$mode" \
		FAKE_BASE_DOCKER="$TMP/bin3/docker" \
		FAKE_DF_AVAIL_FILE="$TMP/fake-df-avail" \
		FAKE_POETRY_PID_FILE="$TMP/fake-poetry-stop-$mode.pid" \
		FAKE_WRITER_PID_FILE="$TMP/fake-writer-stop-$mode.pid" \
		FAKE_DATA_DIR="$TMP/si-stop-$mode/integration-tests/data" \
		FAKE_ARCHIVE_DIR="$TMP/si-stop-$mode/integration-tests/.subprocess-data" \
		SOAK_DURATION_SECONDS=6 \
		SYSTEM_INTEGRATION_DIR="$TMP/si-stop-$mode" \
		SOAK_OUTPUT_DIR="$TMP/output-stop-$mode" \
		SOAK_RSS_CEILING_MB=0 \
		SOAK_HOST_FREE_FLOOR_MB=0 \
		SOAK_DISK_FREE_FLOOR_MB=0 \
		SOAK_TMP_ROOT="$TMP/tmp3" \
		SOAK_RUNNER_ROOT="$TMP/runner3" \
		SOAK_GUARDIAN_POLL_SECONDS=1 \
		SOAK_MONITOR_SNAPSHOT_SECONDS=0.1 \
		"$@" \
		"$ROOT/scripts/run-merge-recovery-soak.sh" >"$TMP/driver-stop-$mode.log" 2>&1 || status=$?
	[ "$status" -ne 124 ] || { cat "$TMP/driver-stop-$mode.log" >&2; echo "the $mode stop scenario did not finish" >&2; exit 1; }
}

# writer_stop_confirmed MODE: the stop of that case succeeded, and the soak
# records no stop failure.
writer_stop_confirmed() {
	local out="$TMP/output-stop-$1"
	if [ -e "$out/writer-stop-failure.txt" ] || grep -q '^writer_stop_failed' "$out/early-exit.txt" 2>/dev/null; then
		cat "$out/writer-stop-failure.txt" "$TMP/driver-stop-$1.log" >&2 2>/dev/null || true
		echo "the $1 stop scenario failed a confirmed writer stop" >&2
		exit 1
	fi
	grep -q '^failures=0$' "$out/summary.txt"
	! cat "$TMP/containers-$1"/* 2>/dev/null | grep -qx running
}

# A slow docker daemon must not exhaust the stop budget of the segment end.
writer_stop_case slow
writer_stop_confirmed slow

# A container that exits before its inspect or its kill is stopped.
writer_stop_case vanish
writer_stop_confirmed vanish
grep -q "No such container" "$TMP/output-stop-vanish/writer-stop.log"
writer_stop_case exits
writer_stop_confirmed exits

# A container that still runs after the kill fails the soak, and the failure
# record names the container and the docker error.
writer_stop_case stuck
[ "$status" -ne 0 ] || { cat "$TMP/driver-stop-stuck.log" >&2; echo 'a stuck container passed the soak' >&2; exit 1; }
grep -q '^writer_stop_failed:' "$TMP/output-stop-stuck/early-exit.txt"
grep -q '^container c0ffee000001 remains after docker kill$' "$TMP/output-stop-stuck/writer-stop-failure.txt"
grep -q 'cannot kill container' "$TMP/output-stop-stuck/writer-stop-failure.txt"

# An iteration fails without its teardown, and the state write after it fails.
# The driver exits 2 between iterations. The exit cleanup must still stop the
# owned writers of the segment.
mkdir -p "$TMP/bin-persist"
cat >"$TMP/bin-persist/poetry" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$$" >"$FAKE_POETRY_PID_FILE"
printf 'fake pytest failed\n'
exit 1
SH
cat >"$TMP/bin-persist/jq" <<SH
#!/usr/bin/env bash
if [ -s "\$FAKE_POETRY_PID_FILE" ] && ! kill -0 "\$(cat "\$FAKE_POETRY_PID_FILE")" 2>/dev/null &&
	[[ " \$* " == *" trigger_source "* ]]; then
	echo 'simulated state write failure' >&2
	exit 1
fi
exec "$(command -v jq)" "\$@"
SH
chmod +x "$TMP/bin-persist/poetry" "$TMP/bin-persist/jq"
writer_stop_case persist "$TMP/bin-persist:"
[ "$status" -eq 2 ] || { cat "$TMP/driver-stop-persist.log" >&2; echo "the persist scenario exited $status, not 2" >&2; exit 1; }
if cat "$TMP/containers-persist"/* 2>/dev/null | grep -qx running; then
	cat "$TMP/driver-stop-persist.log" >&2
	echo 'an exit between iterations left owned writers running' >&2
	exit 1
fi

# The first pytest dies from SIGKILL without its teardown. Its owned writers
# must stop before the next iteration starts, not at the end of the segment.
mkdir -p "$TMP/bin-sigkill"
cat >"$TMP/bin-sigkill/poetry" <<'SH'
#!/usr/bin/env bash
if [ -e "$FAKE_POETRY_PID_FILE" ]; then
	if cat "$FAKE_CONTAINER_DIR"/* 2>/dev/null | grep -qx running; then
		printf 'running\n' >>"$FAKE_LEAK_FILE"
	fi
	printf '%s\n' "$$" >"$FAKE_POETRY_PID_FILE"
	printf 'fake pytest passed\n'
	exit 0
fi
printf '%s\n' "$$" >"$FAKE_POETRY_PID_FILE"
kill -KILL "$$"
SH
chmod +x "$TMP/bin-sigkill/poetry"
writer_stop_case sigkill "$TMP/bin-sigkill:" FAKE_LEAK_FILE="$TMP/leak-sigkill" SOAK_DURATION_SECONDS=45
if [ -s "$TMP/leak-sigkill" ]; then
	cat "$TMP/driver-stop-sigkill.log" >&2
	echo 'the writers of a killed pytest ran into the next iteration' >&2
	exit 1
fi
grep -q 'fake pytest passed' "$TMP/driver-stop-sigkill.log" "$TMP/output-stop-sigkill"/iteration-*/pytest.log 2>/dev/null

# After a host protection breach, the writer stop keeps the emergency budget,
# so a slow docker daemon cannot delay the breach records. One inspect takes
# longer than that budget, so no stop can complete.
writer_stop_case breach "" FAKE_STOP_MODE=slow FAKE_STOP_DELAY=3 FAKE_ALWAYS_LIST=1 \
	SOAK_DURATION_SECONDS=120 SOAK_DISK_FREE_FLOOR_MB=4096
[ "$status" -ne 0 ] || { cat "$TMP/driver-stop-breach.log" >&2; echo 'the breach scenario passed the soak' >&2; exit 1; }
grep -q '^host_protection_breach: disk floor' "$TMP/output-stop-breach/early-exit.txt"
grep -q '^The stop did not complete within 2 s\.$' "$TMP/output-stop-breach/writer-stop-failure.txt" || {
	cat "$TMP/output-stop-breach/writer-stop-failure.txt" "$TMP/driver-stop-breach.log" >&2 2>/dev/null || true
	echo 'the stop after a breach did not keep the emergency budget' >&2
	exit 1
}

# Each inspect takes 1 s and the emergency budget is 2 s. The first confirmed
# container must stop before the next inspect, so four inspects cannot use the
# whole budget before the first kill.
writer_stop_case breach-inspect "" FAKE_STOP_MODE=slow-inspect FAKE_ALWAYS_LIST=1 \
	SOAK_DURATION_SECONDS=120 SOAK_DISK_FREE_FLOOR_MB=4096
[ "$status" -ne 0 ] || { cat "$TMP/driver-stop-breach-inspect.log" >&2; echo 'the breach-inspect scenario passed the soak' >&2; exit 1; }
grep -q '^host_protection_breach: disk floor' "$TMP/output-stop-breach-inspect/early-exit.txt"
grep -qx exited "$TMP/containers-breach-inspect/$(printf 'c0ffee00000%s%052d' 1 0)" || {
	cat "$TMP/driver-stop-breach-inspect.log" >&2
	echo 'no container stopped within the emergency budget' >&2
	exit 1
}

# A successful early exit leaves the count at 0. The failed stop after it makes
# the soak fail with a count of 1, and the reason of the early exit stays.
mkdir -p "$TMP/bin-pass"
cat >"$TMP/bin-pass/poetry" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$$" >"$FAKE_POETRY_PID_FILE"
printf 'fake pytest passed\n'
exit 0
SH
chmod +x "$TMP/bin-pass/poetry"
git init -q --bare "$TMP/target-origin.git"
git init -q "$TMP/target-node"
git -C "$TMP/target-node" -c user.name=fixture -c user.email=fixture@example.com commit -q --allow-empty -m first
first_sha="$(git -C "$TMP/target-node" rev-parse HEAD)"
git -C "$TMP/target-node" -c user.name=fixture -c user.email=fixture@example.com commit -q --allow-empty -m second
git -C "$TMP/target-node" remote add origin "$TMP/target-origin.git"
git -C "$TMP/target-node" push -q origin HEAD:refs/heads/fixture
writer_stop_failure_case advanced-stop-fail 60 0 "$TMP/bin-pass:" \
	SOAK_TARGET_REF=fixture SOAK_TARGET_SHA="$first_sha" \
	SOAK_NODE_REPO_DIR="$TMP/target-node" SOAK_MERGE_EXIT_MIN_SECONDS=1
[ "$status" -ne 0 ] || { cat "$TMP/driver-advanced-stop-fail.log" >&2; echo 'a failed writer stop passed the soak' >&2; exit 1; }
test -s "$TMP/output-advanced-stop-fail/writer-stop-failure.txt"
grep -q "^target_advanced: fixture advanced past $first_sha" "$TMP/output-advanced-stop-fail/early-exit.txt"
test -z "$(find "$TMP/output-advanced-stop-fail" -name exit-code.txt)"
grep -q '^FAILURES=1$' "$TMP/output-advanced-stop-fail/.soak-state"
grep -q '^early_exit_reason=target_advanced$' "$TMP/output-advanced-stop-fail/summary.txt"

# A later segment of that soak does no work. Its summary keeps the reason of
# the early exit.
writer_stop_failure_case advanced-stop-fail 60 0 "$TMP/bin-pass:" \
	SOAK_TARGET_REF=fixture SOAK_TARGET_SHA="$first_sha" \
	SOAK_NODE_REPO_DIR="$TMP/target-node" SOAK_MERGE_EXIT_MIN_SECONDS=1
grep -q '^soak already ended (' "$TMP/driver-advanced-stop-fail.log"
grep -q '^early_exit_reason=target_advanced$' "$TMP/output-advanced-stop-fail/summary.txt" || {
	grep early_exit_reason "$TMP/output-advanced-stop-fail/summary.txt" >&2
	echo 'a restart after target_advanced lost the reason' >&2
	exit 1
}

# Several failed iterations come before the failed stop. The stop keeps their
# count.
mkdir -p "$TMP/bin-fail"
cat >"$TMP/bin-fail/poetry" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$$" >"$FAKE_POETRY_PID_FILE"
printf 'fake pytest failed\n'
exit 1
SH
chmod +x "$TMP/bin-fail/poetry"
writer_stop_failure_case failed-stop-fail 40 0 "$TMP/bin-fail:"
[ "$status" -ne 0 ] || { cat "$TMP/driver-failed-stop-fail.log" >&2; echo 'a failed writer stop passed the soak' >&2; exit 1; }
failed_iterations="$(find "$TMP/output-failed-stop-fail" -name exit-code.txt | wc -l | tr -d ' ')"
[ "$failed_iterations" -ge 2 ] || { cat "$TMP/driver-failed-stop-fail.log" >&2; echo 'the scenario ran fewer than two failed iterations' >&2; exit 1; }
test -s "$TMP/output-failed-stop-fail/writer-stop-failure.txt"
grep -q "^FAILURES=$failed_iterations\$" "$TMP/output-failed-stop-fail/.soak-state"
grep -q '^early_exit_reason=writer_stop_failed$' "$TMP/output-failed-stop-fail/summary.txt"

# Scenario 4: two failed iterations. Each fake session writes its own archive
# directory and exits 1. The second iteration's failure evidence must hold only
# its own session, and the harness archive must not keep the first session:
# run 37153082817 copied every earlier session into each failed iteration and
# reached the disk floor after 15 iterations.
mkdir -p "$TMP/bin4" "$TMP/si4"
cat >"$TMP/bin4/poetry" <<'SH'
#!/usr/bin/env bash
count="$(($(cat "$FAKE_SESSION_COUNTER" 2>/dev/null || printf 0) + 1))"
printf '%s\n' "$count" >"$FAKE_SESSION_COUNTER"
mkdir -p "$FAKE_ARCHIVE_DIR/session-$count"
printf 'session %s log\n' "$count" >"$FAKE_ARCHIVE_DIR/session-$count/validator1.log"
printf 'fake pytest session %s failed\n' "$count"
exit 1
SH
chmod +x "$TMP/bin4/poetry"
status=0
timeout --signal=TERM --kill-after=5 150 env PATH="$TMP/bin4:$TMP/bin:$PATH" \
	FAKE_POETRY_PID_FILE="$TMP/fake-poetry-4.pid" \
	FAKE_SESSION_COUNTER="$TMP/fake-session-counter" \
	FAKE_ARCHIVE_DIR="$TMP/si4/integration-tests/log-archive" \
	SOAK_DURATION_SECONDS=40 \
	SYSTEM_INTEGRATION_DIR="$TMP/si4" \
	SOAK_OUTPUT_DIR="$TMP/output4" \
	SOAK_RSS_CEILING_MB=0 \
	SOAK_HOST_FREE_FLOOR_MB=0 \
	SOAK_DISK_FREE_FLOOR_MB=0 \
	SOAK_GUARDIAN_POLL_SECONDS=1 \
	SOAK_MONITOR_SNAPSHOT_SECONDS=0.1 \
	"$ROOT/scripts/run-merge-recovery-soak.sh" >"$TMP/driver4.log" 2>&1 || status=$?
[ "$status" -ne 124 ] || { cat "$TMP/driver4.log" >&2; echo 'soak driver did not finish the two-failure scenario' >&2; exit 1; }
second="$(find "$TMP/output4" -maxdepth 1 -type d -name 'iteration-00002-*' | head -1)"
[ -n "$second" ] || { cat "$TMP/driver4.log" >&2; echo 'the two-failure scenario ran fewer than two iterations' >&2; exit 1; }
test -s "$second/log-archive/session-2/validator1.log"
test ! -e "$second/log-archive/session-1"
test ! -e "$TMP/si4/integration-tests/log-archive/session-1"
test -z "$(ls -A "$TMP/si4/integration-tests/log-archive")"
jq -e '.failures >= 2' "$TMP/output4/summary.json" >/dev/null

# Scenario 5: the archive reset cannot delete. The driver must log the failed
# reset with its root and continue, and the session stays in place.
mkdir -p "$TMP/bin5" "$TMP/si5"
cat >"$TMP/bin5/find" <<SH
#!/usr/bin/env bash
for argument in "\$@"; do
	[ "\$argument" != -delete ] || { echo 'find: cannot delete: Permission denied' >&2; exit 1; }
done
exec $(command -v find) "\$@"
SH
chmod +x "$TMP/bin5/find"
status=0
timeout --signal=TERM --kill-after=5 120 env PATH="$TMP/bin5:$TMP/bin4:$TMP/bin:$PATH" \
	FAKE_POETRY_PID_FILE="$TMP/fake-poetry-5.pid" \
	FAKE_SESSION_COUNTER="$TMP/fake-session-counter-5" \
	FAKE_ARCHIVE_DIR="$TMP/si5/integration-tests/log-archive" \
	SOAK_DURATION_SECONDS=5 \
	SYSTEM_INTEGRATION_DIR="$TMP/si5" \
	SOAK_OUTPUT_DIR="$TMP/output5" \
	SOAK_RSS_CEILING_MB=0 \
	SOAK_HOST_FREE_FLOOR_MB=0 \
	SOAK_DISK_FREE_FLOOR_MB=0 \
	SOAK_GUARDIAN_POLL_SECONDS=1 \
	SOAK_MONITOR_SNAPSHOT_SECONDS=0.1 \
	"$ROOT/scripts/run-merge-recovery-soak.sh" >"$TMP/driver5.log" 2>&1 || status=$?
[ "$status" -ne 124 ] || { cat "$TMP/driver5.log" >&2; echo 'soak driver did not finish the failed-reset scenario' >&2; exit 1; }
grep -q "harness archive reset incomplete for $TMP/si5/integration-tests/log-archive .*Permission denied" "$TMP/driver5.log" ||
	{ cat "$TMP/driver5.log" >&2; echo 'the failed archive reset was not logged' >&2; exit 1; }
test -s "$TMP/si5/integration-tests/log-archive/session-1/validator1.log"

for state_case in valid interrupted matching legacy changed unbound benchmark conflict executable duplicate unknown missing overflow; do
	state_output="$TMP/state-$state_case"
	mkdir -p "$state_output"
	printf 'STARTED_AT=1\nITERATIONS=0\nFAILURES=0\nSEGMENT=1\n' >"$state_output/.soak-state"
	case "$state_case" in
		interrupted) printf 'STARTED_AT=1\nITERATIONS=49\nINFLIGHT_ITERATION=1\nFAILURES=1\nSEGMENT=1\nSAVED_PROTOCOL_VERSION=1\n' >"$state_output/.soak-state" ;;
		matching|legacy|changed|unbound|conflict)
			printf 'STARTED_AT=1\nITERATIONS=1\nFAILURES=0\nSEGMENT=1\n' >"$state_output/.soak-state"
			case "$state_case" in
				matching|conflict) printf 'SAVED_PROTOCOL_VERSION=1\n' >>"$state_output/.soak-state" ;;
				legacy) printf '{"protocol_version":1}\n' >"$state_output/.soak-checkpoint-state.json" ;;
				changed) printf 'SAVED_PROTOCOL_VERSION=7\n' >>"$state_output/.soak-state" ;;
			esac
			if [ "$state_case" = conflict ]; then
				printf '{"protocol_version":7}\n' >"$state_output/.soak-checkpoint-state.json"
			fi
			;;
		benchmark) printf 'BENCH_SEGMENTS=1\n' >>"$state_output/.soak-state" ;;
		executable) printf 'printf executed >"$OUTPUT_DIR/executed"\nexit 2\n' >>"$state_output/.soak-state" ;;
		duplicate) printf 'ITERATIONS=0\n' >>"$state_output/.soak-state" ;;
		unknown) printf 'UNRECOGNIZED=0\n' >>"$state_output/.soak-state" ;;
		missing) printf 'STARTED_AT=1\nITERATIONS=0\nFAILURES=0\n' >"$state_output/.soak-state" ;;
		overflow) printf 'STARTED_AT=1\nITERATIONS=0\nFAILURES=0\nSEGMENT=99999999999999999999\n' >"$state_output/.soak-state" ;;
	esac
	cp "$state_output/.soak-state" "$state_output/before.txt"
	status=0
	timeout --signal=TERM --kill-after=2 15 env PATH="$TMP/bin:$PATH" \
		FAKE_POETRY_PID_FILE="$TMP/state-child.pid" \
		SOAK_DURATION_SECONDS=1 F1R3FLY_PROTOCOL_VERSION=1 SYSTEM_INTEGRATION_DIR="$TMP/system-integration" \
		SOAK_OUTPUT_DIR="$state_output" SOAK_RSS_CEILING_MB=0 \
		SOAK_HOST_FREE_FLOOR_MB=0 SOAK_DISK_FREE_FLOOR_MB=0 \
		"$ROOT/scripts/run-merge-recovery-soak.sh" >"$TMP/state-$state_case.log" 2>&1 || status=$?
	if [[ "$state_case" = valid || "$state_case" = matching || "$state_case" = legacy ]]; then
		[ "$status" -eq 0 ] || { cat "$TMP/state-$state_case.log" >&2; exit 1; }
		grep -q '^SEGMENT=2$' "$state_output/.soak-state"
		grep -qx 'SAVED_PROTOCOL_VERSION=1' "$state_output/.soak-state"
		jq -e '.protocol_version == 1' "$state_output/.soak-checkpoint-state.json" >/dev/null
	elif [ "$state_case" = interrupted ]; then
		[ "$status" -eq 1 ] || { cat "$TMP/state-$state_case.log" >&2; exit 1; }
		grep -q '^interrupted_iteration: iteration 49 ' "$state_output/early-exit.txt"
		jq -e '.iterations == 49 and .failures == 2' "$state_output/summary.json" >/dev/null
		SOAK_DIR="$state_output" OUT_DIR="$TMP/interrupted-report" "$ROOT/scripts/bench/aggregate-perf-report.sh"
		jq -e '.run.interrupted_iteration == 49 and .passive.iterations == 48 and
			.passive.failures == 1 and .passive.failure_rate == (1 / 48)' "$TMP/interrupted-report/weekly-summary.json" >/dev/null
		jq -e '.verdict == "incomplete" and (.failures | length) == 1' "$TMP/interrupted-report/verdict.json" >/dev/null
	else
		[ "$status" -eq 2 ] || { printf 'Invalid state accepted: %s (exit %s)\n' "$state_case" "$status" >&2; exit 1; }
		[ ! -e "$state_output/executed" ] || { printf 'Saved state executed shell input.\n' >&2; exit 1; }
		cmp "$state_output/before.txt" "$state_output/.soak-state"
	fi
	[ ! -e "$TMP/state-child.pid" ]
done

# Scenario 6: a stale subprocess session still writes. A deadline stop left its
# node running in soak 39711861154, and each failure-evidence copy took 1.6 to
# 5.7 GB of its logs. The copy must take only the sessions that the failed
# iteration started, and the end of the segment must stop the stale writer.
mkdir -p "$TMP/bin6" "$TMP/si6/integration-tests/.subprocess-data/stale"
cat >"$TMP/bin6/poetry" <<'SH'
#!/usr/bin/env bash
mkdir -p "$FAKE_ARCHIVE_DIR/session-6"
printf 'session 6 log\n' >"$FAKE_ARCHIVE_DIR/session-6/validator1.log"
printf 'fake pytest session 6 failed\n'
sleep 1
exit 1
SH
chmod +x "$TMP/bin6/poetry"
# shellcheck disable=SC2016 # The inner bash expands $$, $1, and $2.
setsid bash -c 'printf "%s\n" "$$" >"$1"; while :; do printf x >>"$2/validator1.log"; sleep 0.2; done' stale-writer \
	"$TMP/stale-writer-6.pid" "$TMP/si6/integration-tests/.subprocess-data/stale" </dev/null >/dev/null 2>&1 &
disown
for _ in $(seq 1 20); do
	[ -s "$TMP/stale-writer-6.pid" ] && break
	sleep 0.25
done
live_pid "$(cat "$TMP/stale-writer-6.pid")"
sleep 1
status=0
timeout --signal=TERM --kill-after=5 120 env PATH="$TMP/bin6:$TMP/bin:$PATH" \
	FAKE_POETRY_PID_FILE="$TMP/fake-poetry-6.pid" \
	FAKE_ARCHIVE_DIR="$TMP/si6/integration-tests/.subprocess-data" \
	SOAK_DURATION_SECONDS=8 \
	SYSTEM_INTEGRATION_DIR="$TMP/si6" \
	SOAK_OUTPUT_DIR="$TMP/output6" \
	SOAK_RSS_CEILING_MB=0 \
	SOAK_HOST_FREE_FLOOR_MB=0 \
	SOAK_DISK_FREE_FLOOR_MB=0 \
	SOAK_GUARDIAN_POLL_SECONDS=1 \
	SOAK_MONITOR_SNAPSHOT_SECONDS=0.1 \
	"$ROOT/scripts/run-merge-recovery-soak.sh" >"$TMP/driver6.log" 2>&1 || status=$?
[ "$status" -ne 124 ] || { cat "$TMP/driver6.log" >&2; echo 'soak driver did not finish the stale-session scenario' >&2; exit 1; }
first="$(find "$TMP/output6" -maxdepth 1 -type d -name 'iteration-00001-*' | head -1)"
[ -n "$first" ] || { cat "$TMP/driver6.log" >&2; echo 'the stale-session scenario ran no iteration' >&2; exit 1; }
test -s "$first/.subprocess-data/session-6/validator1.log"
if [ -e "$first/.subprocess-data/stale" ]; then
	echo 'the failure-evidence copy took the files of a stale session' >&2
	exit 1
fi
if live_pid "$(cat "$TMP/stale-writer-6.pid")"; then
	echo 'the stale session writer survived the segment' >&2
	exit 1
fi
grep -Eq "^segment=1 pid=$(cat "$TMP/stale-writer-6.pid") name=bash reason=arguments environment=readable owner=absent\$" \
	"$TMP/output6/residual-writers.txt"

printf 'legacy soak driver tests passed (fail-closed + deadline + segment writer stop + disk-band + restart reason + writer stop failure + writer stop races + evidence scope + failed reset + restart state + residual writer stop + stale session scope)\n'
