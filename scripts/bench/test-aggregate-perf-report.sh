#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

mkdir -p "$TMP/failed" "$TMP/failed-report"
cat >"$TMP/failed/summary.json" <<'JSON'
{
  "target_ref": "dev",
  "target_sha": "0123456789abcdef",
  "version": "0.4.43",
  "started_at": 1000,
  "finished_at": 1100,
  "elapsed_seconds": 100,
  "iterations": 1,
  "failures": 1,
  "failure_rate": 1,
  "iterations_per_hour": 36,
  "rss_peak_mb": 17100,
  "cpu_peak_pct": 100,
  "cpu_peak_core_grid_pct": {"validator1": {"all": 55.5}, "bootstrap": {"all": 12}},
  "comm_throughput": {"validator1":{"execution":{"per_cpu":{"2":15}}}},
  "finalization_p50_ms": null,
  "finalization_p95_ms": null,
  "finalization_p99_ms": null,
  "too_far_ahead_errors": 0,
  "providers": {
    "docker": {"iterations": 1, "failures": 1, "avg_duration_s": 100},
    "subprocess": {"iterations": 0, "failures": 0, "avg_duration_s": null}
  },
  "tracked_metrics": {}
}
JSON
SOAK_DIR="$TMP/failed" OUT_DIR="$TMP/failed-report" RUN_ID=1 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=1 \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '
  .verdict == "regress"
  and .bootstrap == true
  and (.failures | any(test("1 passive soak iteration\\(s\\) failed")))
  and .run.shard_up_seconds == null
' "$TMP/failed-report/verdict.json" >/dev/null

# A checkpoint keeps the in_progress verdict but surfaces mid-run-valid
# failures (completed iteration failures), and the badge turns orange.
mkdir -p "$TMP/checkpoint-report"
SOAK_DIR="$TMP/failed" OUT_DIR="$TMP/checkpoint-report" RUN_ID=1 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=1 \
	SOAK_STATUS=in_progress \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '
  .verdict == "in_progress"
  and (.failures | any(test("1 passive soak iteration\\(s\\) failed")))
  and .warnings == []
' "$TMP/checkpoint-report/verdict.json" >/dev/null
jq -e '.color == "orange" and (.message | endswith("· failing"))' \
	"$TMP/checkpoint-report/badge.json" >/dev/null

mkdir -p "$TMP/recovered" "$TMP/recovered-report"
cat >"$TMP/recovered/.soak-checkpoint-state.json" <<'JSON'
{
  "target_ref": "dev",
  "target_sha": "fedcba9876543210",
  "protocol_version": 7,
  "trigger_source": "manual",
  "slot_delay_seconds": 0,
  "version": "0.4.43",
  "started_at": 1000,
  "requested_seconds": 1800,
  "iterations": 1,
  "failures": 1,
  "bench_segments": 0,
  "bench_failures": 0
}
JSON
SOAK_DIR="$TMP/recovered" OUT_DIR="$TMP/recovered-report" RUN_ID=9 RUN_ATTEMPT=2 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	SOAK_STATUS=in_progress CAPACITY_OUTCOME=cancelled \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.verdict == "in_progress" and .run.capacity_outcome == "cancelled"
  and .run.protocol_version == 7
  and (.failures | length == 2 and any(. == "capacity escalation was cancelled"))' \
	"$TMP/recovered-report/verdict.json" >/dev/null
jq -e '
  .target_ref == "dev"
  and .target_sha == "fedcba9876543210"
  and .started_at == 1000
  and (.elapsed_seconds | type) == "number"
  and .elapsed_seconds >= 0
  and .iterations == 1
  and .failures == 1
' "$TMP/recovered/summary.json" >/dev/null
jq -e '
  .run.status == "in_progress"
  and .run.run_id == "9"
  and .run.run_attempt == 2
  and .run.kind == "daily"
  and .run.started_at == 1000
  and (.run.elapsed_seconds | type) == "number"
' "$TMP/recovered-report/weekly-summary.json" >/dev/null

mkdir -p "$TMP/unrecoverable" "$TMP/unrecoverable-report"
printf '%s\n' '{"started_at":null}' >"$TMP/unrecoverable/.soak-checkpoint-state.json"
if SOAK_DIR="$TMP/unrecoverable" OUT_DIR="$TMP/unrecoverable-report" \
	RUN_ID=10 RUN_ATTEMPT=1 SOAK_KIND=daily DURATION_SECONDS=1800 \
	WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 SOAK_STATUS=in_progress \
	"$ROOT/scripts/bench/aggregate-perf-report.sh" >"$TMP/unrecoverable.log" 2>&1; then
	echo "checkpoint aggregation must reject absent summary and state metadata" >&2
	exit 1
fi
grep -q 'no valid summary or recoverable persisted state' "$TMP/unrecoverable.log"

mkdir -p "$TMP/passing" "$TMP/passing-report"
jq '.failures = 0 | .failure_rate = 0 | .providers.docker.failures = 0
	| .protocol_version = 1
	| .shard_up_seconds = 90' \
	"$TMP/failed/summary.json" >"$TMP/passing/summary.json"
SOAK_DIR="$TMP/passing" OUT_DIR="$TMP/passing-report" RUN_ID=2 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.verdict == "pass" and .bootstrap == true and .failures == []
	and .run.shard_up_seconds == 90' \
	"$TMP/passing-report/verdict.json" >/dev/null

# A healthy checkpoint stays clean: no failures, neutral badge.
mkdir -p "$TMP/passing-checkpoint-report"
SOAK_DIR="$TMP/passing" OUT_DIR="$TMP/passing-checkpoint-report" RUN_ID=2 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	SOAK_STATUS=in_progress \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.verdict == "in_progress" and .failures == []' \
	"$TMP/passing-checkpoint-report/verdict.json" >/dev/null
jq -e '.color == "lightgrey" and (.message | contains("failing") | not)' \
	"$TMP/passing-checkpoint-report/badge.json" >/dev/null

# The "no passive summary" line is a completion-only signal: a checkpoint
# before the first summary write must not paint a healthy soak red.
mkdir -p "$TMP/nodata" "$TMP/nodata-checkpoint-report"
cat >"$TMP/nodata/.soak-checkpoint-state.json" <<'JSON'
{
  "target_ref": "dev",
  "target_sha": "0123456789abcdef",
  "trigger_source": "manual",
  "slot_delay_seconds": 0,
  "version": "0.4.43",
  "started_at": 1000,
  "requested_seconds": 1800,
  "iterations": 0,
  "failures": 0,
  "bench_segments": 0,
  "bench_failures": 0
}
JSON
SOAK_DIR="$TMP/nodata" OUT_DIR="$TMP/nodata-checkpoint-report" RUN_ID=5 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	SOAK_STATUS=in_progress \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.verdict == "in_progress" and .failures == []' \
	"$TMP/nodata-checkpoint-report/verdict.json" >/dev/null

mkdir -p "$TMP/segments/bench-segment-00001/bench" "$TMP/segments-report"
cp "$TMP/passing/summary.json" "$TMP/segments/summary.json"
cat >"$TMP/segments/bench-segment-00001/metrics.json" <<'JSON'
{
  "segment_index": 1,
  "offset_seconds": 60,
  "ok": true,
  "latency": {"p50_ms": 10, "p95_ms": 20},
  "observed_throughput": 2,
  "finalization_rate": 1,
  "rss_peak_mb": 100
}
JSON
cat >"$TMP/segments/bench-segment-00001/bench/metrics.json" <<'JSON'
{"segment_index": null, "offset_seconds": null, "ok": true}
JSON
SOAK_DIR="$TMP/segments" OUT_DIR="$TMP/segments-report" RUN_ID=4 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '
  .active.segments_total == 1
  and .active.segments_ok == 1
  and .active.segments_failed == 0
  and .active.segments_attempted == 1
  and (.active.segments | length) == 1
  and .active.segments[0].offset_seconds == 60
  and .passive.cpu_peak_core_grid_pct == {"validator1": {"all": 55.5}, "bootstrap": {"all": 12}}
  and .passive.comm_throughput.validator1.execution.per_cpu == {"2":15}
' "$TMP/segments-report/weekly-summary.json" >/dev/null

# A bench segment whose shard never starts writes no metrics.json, so the
# segment list alone cannot show it. Soak 38184406100 had two such segments
# while the summary showed 15/15. The run state count makes them visible.
mkdir -p "$TMP/bench-failed/bench-segment-00001" "$TMP/bench-failed-report"
jq '.bench_segments = 3 | .bench_failures = 2' "$TMP/passing/summary.json" \
	>"$TMP/bench-failed/summary.json"
cp "$TMP/segments/bench-segment-00001/metrics.json" \
	"$TMP/bench-failed/bench-segment-00001/metrics.json"
SOAK_DIR="$TMP/bench-failed" OUT_DIR="$TMP/bench-failed-report" RUN_ID=10 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '
  .active.segments_total == 1
  and .active.segments_ok == 1
  and .active.segments_failed == 2
  and .active.segments_attempted == 3
' "$TMP/bench-failed-report/weekly-summary.json" >/dev/null
jq -e '.warnings | any(. == "2 active benchmark segment(s) failed")' \
	"$TMP/bench-failed-report/verdict.json" >/dev/null
grep -Fq '| segments ok | 1/3 (2 failed) |' "$TMP/bench-failed-report/perf-report.md"

# Every bench segment failed before it wrote metrics: the all-failed warning
# must fire, as it does when failed segments did write metrics.
mkdir -p "$TMP/bench-all-failed" "$TMP/bench-all-failed-report"
jq '.bench_segments = 2 | .bench_failures = 2' "$TMP/passing/summary.json" \
	>"$TMP/bench-all-failed/summary.json"
SOAK_DIR="$TMP/bench-all-failed" OUT_DIR="$TMP/bench-all-failed-report" RUN_ID=11 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.warnings | any(. == "all active benchmark segments failed")' \
	"$TMP/bench-all-failed-report/verdict.json" >/dev/null
jq -e '.active.segments_attempted == 2 and .active.segments_ok == 0' \
	"$TMP/bench-all-failed-report/weekly-summary.json" >/dev/null

mkdir -p "$TMP/breach" "$TMP/breach-report"
cp "$TMP/passing/summary.json" "$TMP/breach/summary.json"
printf '%s\n' 'host_protection_breach: injected guardian marker' \
	>"$TMP/breach/early-exit.txt"
SOAK_DIR="$TMP/breach" OUT_DIR="$TMP/breach-report" RUN_ID=3 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '
  .verdict == "regress"
  and .run.protection_breach == true
  and (.failures | any(. == "host protection breach aborted the soak"))
' "$TMP/breach-report/verdict.json" >/dev/null

# A breach is a completed fact mid-run too: a checkpoint after the guardian
# fired reports it instead of a neutral "running".
mkdir -p "$TMP/breach-checkpoint-report"
SOAK_DIR="$TMP/breach" OUT_DIR="$TMP/breach-checkpoint-report" RUN_ID=3 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	SOAK_STATUS=in_progress \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '
  .verdict == "in_progress"
  and (.failures | any(. == "host protection breach aborted the soak"))
' "$TMP/breach-checkpoint-report/verdict.json" >/dev/null

# A long soak's summary.json outgrows MAX_ARG_STRLEN (128 KB on Linux), the
# cap on a single argv entry. Passing it with --argjson "$(cat ...)" made jq
# exit 126 "Argument list too long" and lost the final report of a 49-iteration
# run. Every JSON input must reach jq through --slurpfile, including the
# baseline (a previous weekly-summary.json embeds the same large passive block).
ARG_STRLEN_LIMIT=131072
mkdir -p "$TMP/large" "$TMP/large-report" "$TMP/large-baselined-report"
jq --argjson n 4000 '
	.iterations = 49
	| .tracked_metrics = ([range(0; $n)]
		| map({key: "metric_\(.)", value: {samples: [range(0; 8)], unit: "ms"}})
		| from_entries)' \
	"$TMP/passing/summary.json" >"$TMP/large/summary.json"
[ "$(wc -c <"$TMP/large/summary.json")" -gt "$ARG_STRLEN_LIMIT" ] || {
	echo "large summary fixture must exceed MAX_ARG_STRLEN to exercise the regression" >&2
	exit 1
}
SOAK_DIR="$TMP/large" OUT_DIR="$TMP/large-report" RUN_ID=6 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.verdict == "pass" and .bootstrap == true' \
	"$TMP/large-report/verdict.json" >/dev/null
jq -e '.passive.iterations == 49 and (.passive.tracked_metrics | length) == 4000' \
	"$TMP/large-report/weekly-summary.json" >/dev/null
grep -q '^## Verdict: PASS' "$TMP/large-report/perf-report.md"
[ "$(wc -c <"$TMP/large-report/weekly-summary.json")" -gt "$ARG_STRLEN_LIMIT" ]
SOAK_DIR="$TMP/large" OUT_DIR="$TMP/large-baselined-report" RUN_ID=7 RUN_ATTEMPT=1 \
	SOAK_KIND=daily DURATION_SECONDS=1800 WINDOW_SECONDS=79200 RETRY_ATTEMPT=0 \
	BASELINE_JSON="$TMP/large-report/weekly-summary.json" \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.verdict == "pass" and .bootstrap == false and .baseline_run.run_id == "6"' \
	"$TMP/large-baselined-report/verdict.json" >/dev/null
grep -q '| iterations | 49 | 49 |' "$TMP/large-baselined-report/perf-report.md"
[ ! -e "$TMP/large-baselined-report/.null.json" ]

jq -e '.run.kind == "daily" and .run.series == "daily"' \
	"$TMP/large-baselined-report/weekly-summary.json" >/dev/null

mkdir -p "$TMP/ca-release" "$TMP/ca-release-report"
jq '.target_ref = "1111111111111111111111111111111111111111"
  | .protocol_version = 7
  | .finalization_p50_ms = 20000 | .finalization_p95_ms = 26000' \
	"$TMP/passing/summary.json" >"$TMP/ca-release/summary.json"
SOAK_DIR="$TMP/ca-release" OUT_DIR="$TMP/ca-release-report" RUN_ID=11 RUN_ATTEMPT=1 \
	SOAK_KIND=weekend SOAK_SERIES=ca-release DURATION_SECONDS=216000 WINDOW_SECONDS=216000 \
	RETRY_ATTEMPT=0 CAPACITY_OUTCOME=success "$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.run.kind == "weekend" and .run.series == "ca-release" and .run.capacity_outcome == "success"
  and .passive.finalization_p50_ms == 20000 and .passive.finalization_p95_ms == 26000
  and .passive.finalization_p99_ms == null' \
	"$TMP/ca-release-report/weekly-summary.json" >/dev/null
jq -e '.run.series == "ca-release" and .bootstrap == true and .verdict == "pass"' \
	"$TMP/ca-release-report/verdict.json" >/dev/null
jq -e '.label == "soak · ca-release"' "$TMP/ca-release-report/badge.json" >/dev/null
jq -e '.baseline_lookup == "bootstrap"' "$TMP/ca-release-report/verdict.json" >/dev/null
jq -e '.baseline_lookup == "found"' "$TMP/large-baselined-report/verdict.json" >/dev/null
grep -q 'Protocol 7' "$TMP/ca-release-report/perf-report.md"
for protocol in 1 null '"7"' 7; do
	jq --argjson protocol "$protocol" '.run.protocol_version = $protocol | .passive.finalization_p95_ms = 20000' \
		"$TMP/ca-release-report/weekly-summary.json" >"$TMP/baseline.json"
	SOAK_DIR="$TMP/ca-release" OUT_DIR="$TMP/comparison" RUN_ID=12 SOAK_KIND=weekend SOAK_SERIES=ca-release \
		BASELINE_LOOKUP=found BASELINE_JSON="$TMP/baseline.json" "$ROOT/scripts/bench/aggregate-perf-report.sh"
	if [ "$protocol" = 7 ]; then
		jq -e '.verdict == "regress" and .baseline_run.protocol_version == 7
		  and (.failures | any(contains("finalization p95")))' "$TMP/comparison/verdict.json" >/dev/null
	else
		jq -e '.verdict == "pass" and .bootstrap and .baseline_run == null and .baseline_lookup == "bootstrap"' \
			"$TMP/comparison/verdict.json" >/dev/null
		grep -q 'no compatible baseline' "$TMP/comparison/perf-report.md"
	fi
done
mkdir -p "$TMP/boundary"
for latency in 24000 24001; do
	jq --argjson latency "$latency" '.finalization_p95_ms = $latency' \
		"$TMP/ca-release/summary.json" >"$TMP/boundary/summary.json"
	SOAK_DIR="$TMP/boundary" OUT_DIR="$TMP/comparison" RUN_ID=12 SOAK_KIND=weekend SOAK_SERIES=ca-release \
		BASELINE_JSON="$TMP/baseline.json" "$ROOT/scripts/bench/aggregate-perf-report.sh"
	jq -e --argjson latency "$latency" '.baseline_lookup == "found" and
	  .verdict == (if $latency == 24000 then "pass" else "regress" end)' "$TMP/comparison/verdict.json" >/dev/null
done
jq '.run.series = "weekend"' "$TMP/baseline.json" >"$TMP/other-series.json"
SOAK_DIR="$TMP/ca-release" OUT_DIR="$TMP/comparison" RUN_ID=12 SOAK_KIND=weekend SOAK_SERIES=ca-release \
	BASELINE_JSON="$TMP/other-series.json" "$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.bootstrap and .baseline_run == null' "$TMP/comparison/verdict.json" >/dev/null
printf '{}\n' >"$TMP/invalid.json"
SOAK_DIR="$TMP/ca-release" OUT_DIR="$TMP/comparison" RUN_ID=12 SOAK_KIND=weekend SOAK_SERIES=ca-release \
	BASELINE_LOOKUP_REQUIRED=true BASELINE_JSON="$TMP/invalid.json" "$ROOT/scripts/bench/aggregate-perf-report.sh" 2>"$TMP/invalid.log"
jq -e '.baseline_lookup == "failed" and .verdict == "regress"' "$TMP/comparison/verdict.json" >/dev/null

SOAK_DIR="$TMP/ca-release" OUT_DIR="$TMP/ca-release-checkpoint" RUN_ID=16 RUN_ATTEMPT=1 \
	SOAK_KIND=weekend SOAK_SERIES=ca-release DURATION_SECONDS=216000 WINDOW_SECONDS=216000 \
	SOAK_STATUS=in_progress CAPACITY_OUTCOME=failure "$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.run.series == "ca-release" and .run.capacity_outcome == "failure" and .passive.failures == 0' \
	"$TMP/ca-release-checkpoint/weekly-summary.json" >/dev/null
jq -e '.verdict == "in_progress" and .run.capacity_outcome == "failure"
  and .failures == ["capacity escalation failed"]' "$TMP/ca-release-checkpoint/verdict.json" >/dev/null
jq -e '.color == "orange" and (.message | contains("failing"))' "$TMP/ca-release-checkpoint/badge.json" >/dev/null
grep -Fq 'FAIL: capacity escalation failed' "$TMP/ca-release-checkpoint/perf-report.md"

SOAK_DIR="$TMP/ca-release" OUT_DIR="$TMP/ca-release-capacity-report" RUN_ID=16 RUN_ATTEMPT=1 \
	SOAK_KIND=weekend SOAK_SERIES=ca-release DURATION_SECONDS=216000 WINDOW_SECONDS=216000 \
	RETRY_ATTEMPT=0 CAPACITY_OUTCOME=failure BASELINE_JSON="$TMP/ca-release-report/weekly-summary.json" \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.verdict == "regress" and .run.capacity_outcome == "failure"
  and .baseline_run.series == "ca-release" and .baseline_lookup == "found"
  and .failures == ["capacity escalation failed"]' "$TMP/ca-release-capacity-report/verdict.json" >/dev/null
grep -q '^# CA Release Soak Benchmark Report$' "$TMP/ca-release-capacity-report/perf-report.md"
grep -q 'FAIL: capacity escalation failed' "$TMP/ca-release-capacity-report/perf-report.md"
grep -Fq '| finalization p95 (ms) | 26000 | 26000 |' "$TMP/ca-release-capacity-report/perf-report.md"
jq -e '.warnings | any(contains("passive finalization p95 is unavailable"))' \
	"$TMP/passing-report/verdict.json" >/dev/null

mkdir -p "$TMP/lookup-soft-report"
SOAK_DIR="$TMP/ca-release" OUT_DIR="$TMP/lookup-soft-report" RUN_ID=14 RUN_ATTEMPT=1 \
	SOAK_KIND=weekend SOAK_SERIES=ca-release DURATION_SECONDS=216000 WINDOW_SECONDS=216000 \
	RETRY_ATTEMPT=0 BASELINE_LOOKUP=failed \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
grep -q 'Baseline:\*\* lookup failed (no comparison)' "$TMP/lookup-soft-report/perf-report.md"
grep -q 'WARN: baseline lookup failed' "$TMP/lookup-soft-report/perf-report.md"
mkdir -p "$TMP/lookup-required-report"
SOAK_DIR="$TMP/passing" OUT_DIR="$TMP/lookup-required-report" RUN_ID=13 RUN_ATTEMPT=1 \
	SOAK_KIND=weekend DURATION_SECONDS=216000 WINDOW_SECONDS=216000 \
	RETRY_ATTEMPT=0 BASELINE_LOOKUP=failed BASELINE_LOOKUP_REQUIRED=true \
	"$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.verdict == "regress" and .bootstrap == false and .baseline_lookup == "failed"
  and (.failures | any(test("baseline lookup failed"))) and (.warnings | any(test("baseline lookup")) | not)' \
	"$TMP/lookup-required-report/verdict.json" >/dev/null
grep -q 'FAIL: baseline lookup failed' "$TMP/lookup-required-report/perf-report.md"
jq -e '.verdict == "pass" and .bootstrap == false and .baseline_lookup == "failed"
  and .failures == [] and (.warnings | any(test("baseline lookup failed")))' \
	"$TMP/lookup-soft-report/verdict.json" >/dev/null
if SOAK_DIR="$TMP/ca-release" OUT_DIR="$TMP/lookup-soft-report" RUN_ID=15 RUN_ATTEMPT=1 \
	SOAK_KIND=weekend DURATION_SECONDS=216000 WINDOW_SECONDS=216000 RETRY_ATTEMPT=0 \
	BASELINE_LOOKUP=missing "$ROOT/scripts/bench/aggregate-perf-report.sh" 2>/dev/null; then
	echo "an unknown BASELINE_LOOKUP value must be refused" >&2
	exit 1
fi

if SOAK_DIR="$TMP/ca-release" OUT_DIR="$TMP/ca-release-report" RUN_ID=12 RUN_ATTEMPT=1 \
	SOAK_KIND=weekend SOAK_SERIES=ca-item DURATION_SECONDS=216000 WINDOW_SECONDS=216000 \
	RETRY_ATTEMPT=0 "$ROOT/scripts/bench/aggregate-perf-report.sh" >"$TMP/bad-series.log" 2>&1; then
	echo "an unknown soak series was accepted" >&2
	exit 1
fi
grep -q "SOAK_SERIES must be" "$TMP/bad-series.log"

mkdir -p "$TMP/interrupted"
printf 'interrupted_iteration: iteration 49 has no committed outcome. Writer termination is unconfirmed.\n' >"$TMP/interrupted/early-exit.txt"
for failures in 1 2; do
	jq --argjson count "$failures" '.iterations=49 | .failures=$count | .failure_rate=($count/49)' \
		"$TMP/failed/summary.json" >"$TMP/interrupted/summary.json"
	SOAK_DIR="$TMP/interrupted" OUT_DIR="$TMP/interrupted-report" "$ROOT/scripts/bench/aggregate-perf-report.sh"
	jq -e --argjson failed "$((failures - 1))" '
	  .run.status == "incomplete" and .run.interrupted_iteration == 49
	  and .passive.iterations == 48 and .passive.failures == $failed
	  and .passive.failure_rate == ($failed / 48)
	' "$TMP/interrupted-report/weekly-summary.json" >/dev/null
	jq -e --argjson failed "$((failures - 1))" '
	  .verdict == "incomplete" and (.failures | length) == $failed
	  and (.warnings | any(contains("Iteration 49")))
	' "$TMP/interrupted-report/verdict.json" >/dev/null
	jq -e '.message == "incomplete"' "$TMP/interrupted-report/badge.json" >/dev/null
done

mkdir -p "$TMP/inflight"
printf 'ITERATIONS=1\nINFLIGHT_ITERATION=1\nFAILURES=0\n' >"$TMP/inflight/.soak-state"
jq '.failures=0 | .failure_rate=0' "$TMP/failed/summary.json" >"$TMP/inflight/summary.json"
SOAK_DIR="$TMP/inflight" OUT_DIR="$TMP/inflight-report" "$ROOT/scripts/bench/aggregate-perf-report.sh"
jq -e '.run.status == "incomplete" and .passive.iterations == 0 and .passive.failure_rate == null' \
	"$TMP/inflight-report/weekly-summary.json" >/dev/null

printf 'soak report verdict tests passed\n'
