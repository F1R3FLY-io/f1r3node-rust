#!/usr/bin/env bash
# Aggregate a weekend-soak run into the weekly benchmark record, compute the
# week-over-week regression verdict, and render the markdown report.
#
# Inputs (a soak output directory):
#   summary.json               passive per-iteration metrics rollup (TASK-010-1/2)
#   bench-segment-*/metrics.json  active controlled-rate segments
#
# Outputs (OUT_DIR):
#   weekly-summary.json   the record appended to the dashboard data history
#   verdict.json          pass/regress + per-metric deltas (release gate input)
#   badge.json            shields.io endpoint badge (soak verdict)
#   badge-stability.json  endpoint badge: iteration success rate
#   badge-perf.json       endpoint badge: finalization p95 + throughput
#   perf-report.md        human summary (step summary / artifact)
#
# Verdict policy (thresholds file, maintainer-approved EPOCH-010):
#   passive metrics FAIL the run: failure rate (+pts), peak RSS (+%),
#   finalization p95 (+%), iteration throughput (-%). Active-segment
#   metrics WARN. A run with no passive summary.json FAILS (no data is
#   never a silent pass). First run (no baseline) passes as bootstrap.
#
# Environment:
#   SOAK_DIR (required)   soak output directory
#   OUT_DIR (required)    report output directory
#   THRESHOLDS_JSON       gate config (default: sibling soak-gate-thresholds.json)
#   BASELINE_JSON         previous weekly-summary.json (absent on first run)
#   BASELINE_LOOKUP       found | bootstrap | failed (default: from BASELINE_JSON)
#   BASELINE_LOOKUP_REQUIRED  true makes a failed lookup a verdict failure
#   SOAK_STATUS           complete (default) | in_progress
#   RUN_ID, DURATION_SECONDS, DASHBOARD_URL   metadata
#
# in_progress is for a mid-run checkpoint. It publishes what has happened so
# far but computes no verdict: a partial run has fewer iterations, a lower
# peak RSS and a throughput figure over a shorter window than the baseline it
# would be compared against, so a regression verdict at that point would be
# measuring the clock rather than the code.

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SOAK_DIR="${SOAK_DIR:?SOAK_DIR is required}"
OUT_DIR="${OUT_DIR:?OUT_DIR is required}"
THRESHOLDS_JSON="${THRESHOLDS_JSON:-$SCRIPT_DIR/soak-gate-thresholds.json}"
BASELINE_JSON="${BASELINE_JSON:-}"
CAPACITY_OUTCOME="${CAPACITY_OUTCOME:-}"
case "$CAPACITY_OUTCOME" in
'' | success | failure | skipped | cancelled) ;;
*)
	echo "Invalid capacity escalation outcome: $CAPACITY_OUTCOME" >&2
	exit 2
	;;
esac
SOAK_STATUS="${SOAK_STATUS:-complete}"
case "$SOAK_STATUS" in
complete | in_progress) ;;
*)
	echo "SOAK_STATUS must be 'complete' or 'in_progress'" >&2
	exit 2
	;;
esac
# Belt and braces: the verdict is overridden for a checkpoint anyway, but
# dropping the baseline here means none of the comparison branches can fire
# even if that override is later changed.
[ "$SOAK_STATUS" = "in_progress" ] && BASELINE_JSON=""
BASELINE_LOOKUP="${BASELINE_LOOKUP:-}"
if [ -z "$BASELINE_LOOKUP" ]; then
	BASELINE_LOOKUP=bootstrap
	if [ -n "$BASELINE_JSON" ] && [ -s "$BASELINE_JSON" ]; then BASELINE_LOOKUP=found; fi
fi
case "$BASELINE_LOOKUP" in
found | bootstrap | failed) ;;
*)
	echo "BASELINE_LOOKUP must be 'found', 'bootstrap', or 'failed'" >&2
	exit 2
	;;
esac
BASELINE_LOOKUP_REQUIRED="${BASELINE_LOOKUP_REQUIRED:-false}"
RUN_ID="${RUN_ID:-unknown}"
RUN_ATTEMPT="${RUN_ATTEMPT:-1}"
SOAK_KIND="${SOAK_KIND:-unknown}"
if ! [[ "$RUN_ATTEMPT" =~ ^[1-9][0-9]*$ ]]; then
	echo "RUN_ATTEMPT must be a positive integer" >&2
	exit 2
fi
case "$SOAK_KIND" in
daily | weekend | unknown) ;;
*)
	echo "SOAK_KIND must be 'daily', 'weekend', or 'unknown'" >&2
	exit 2
	;;
esac
SOAK_SERIES="${SOAK_SERIES:-$SOAK_KIND}"
case "$SOAK_SERIES" in
daily | weekend | ca-release | unknown) ;;
*)
	echo "SOAK_SERIES must be 'daily', 'weekend', 'ca-release', or 'unknown'" >&2
	exit 2
	;;
esac
DURATION_SECONDS="${DURATION_SECONDS:-0}"
# Restart provenance. A run restarted mid-window covers only part of its
# series' nominal span; the run object records both spans so the report and
# dashboard can say "restarted; covered Nh of Mh" instead of presenting a
# partial weekend as a full one. WINDOW_SECONDS is the series' nominal
# window (79200 daily / 216000 weekend); 0 means unknown and falls back to
# the requested duration, which is exact for non-restarted runs.
RETRY_ATTEMPT="${RETRY_ATTEMPT:-0}"
if ! [[ "$RETRY_ATTEMPT" =~ ^[0-9]+$ ]]; then
	echo "RETRY_ATTEMPT must be a non-negative integer" >&2
	exit 2
fi
WINDOW_SECONDS="${WINDOW_SECONDS:-0}"
if ! [[ "$WINDOW_SECONDS" =~ ^[0-9]+$ ]]; then
	echo "WINDOW_SECONDS must be a non-negative integer" >&2
	exit 2
fi
DASHBOARD_URL="${DASHBOARD_URL:-https://f1r3fly-io.github.io/f1r3node-rust/}"

command -v jq >/dev/null || {
	echo "jq not found" >&2
	exit 2
}
mkdir -p "$OUT_DIR"

valid_checkpoint_summary() {
	jq -e '
    type == "object"
    and (.target_ref | type) == "string"
    and (.target_sha | type) == "string"
    and (.started_at | type) == "number"
    and (.elapsed_seconds | type) == "number"
    and .started_at > 0
    and .elapsed_seconds >= 0
  ' "$SOAK_DIR/summary.json" >/dev/null 2>&1
}

recover_checkpoint_summary() {
	local state="$SOAK_DIR/.soak-checkpoint-state.json"
	local finished_at
	jq -e '
    type == "object"
    and (.target_ref | type) == "string"
    and (.target_sha | type) == "string"
    and (.trigger_source | type) == "string"
    and (.slot_delay_seconds | type) == "number"
    and (.version | type) == "string"
    and (.started_at | type) == "number" and .started_at > 0
    and (.requested_seconds | type) == "number" and .requested_seconds > 0
    and (.iterations | type) == "number" and .iterations >= 0
    and (.failures | type) == "number" and .failures >= 0
    and (.bench_segments | type) == "number" and .bench_segments >= 0
    and (.bench_failures | type) == "number" and .bench_failures >= 0
  ' "$state" >/dev/null 2>&1 || return 1
	finished_at="$(date +%s)"
	SOAK_OUTPUT_DIR="$SOAK_DIR" \
		SOAK_METRICS_REGISTRY="$SCRIPT_DIR/soak-metrics.json" \
		SOAK_TARGET_REF="$(jq -r '.target_ref' "$state")" \
		SOAK_TARGET_SHA="$(jq -r '.target_sha' "$state")" \
		SOAK_TRIGGER_SOURCE="$(jq -r '.trigger_source' "$state")" \
		SOAK_SLOT_DELAY_SECONDS="$(jq -r '.slot_delay_seconds' "$state")" \
		SOAK_VERSION="$(jq -r '.version' "$state")" \
		SOAK_PROTOCOL_VERSION="$(jq -c '.protocol_version' "$state")" \
		SOAK_STARTED_AT="$(jq -r '.started_at' "$state")" \
		SOAK_FINISHED_AT="$finished_at" \
		SOAK_DURATION_SECONDS="$(jq -r '.requested_seconds' "$state")" \
		SOAK_ITERATIONS="$(jq -r '.iterations' "$state")" \
		SOAK_FAILURES="$(jq -r '.failures' "$state")" \
		SOAK_BENCH_SEGMENTS="$(jq -r '.bench_segments' "$state")" \
		SOAK_BENCH_FAILURES="$(jq -r '.bench_failures' "$state")" \
		"$SCRIPT_DIR/write-soak-summary.sh"
	valid_checkpoint_summary
}

if [ "$SOAK_STATUS" = "in_progress" ] && ! valid_checkpoint_summary; then
	recover_checkpoint_summary || {
		echo "checkpoint has no valid summary or recoverable persisted state" >&2
		exit 2
	}
fi

SEGMENTS_JSON="$OUT_DIR/.segments.json"
find "$SOAK_DIR" -mindepth 2 -maxdepth 2 -type f \
	-path '*/bench-segment-*/metrics.json' -print0 |
	sort -z |
	xargs -0 --no-run-if-empty cat |
	jq -s 'sort_by(.segment_index)' >"$SEGMENTS_JSON"
[ -s "$SEGMENTS_JSON" ] || echo '[]' >"$SEGMENTS_JSON"

# Every JSON input is handed to jq with --slurpfile, never --argjson "$(cat)":
# Linux caps a single argv entry at 128 KB (MAX_ARG_STRLEN) and a long soak's
# summary.json exceeds that once per-iteration tracked metrics accumulate,
# which made jq fail with "Argument list too long" and lost the final report.
# A slurped file binds as a one-element array, so each program unwraps [0].
NULL_JSON="$OUT_DIR/.null.json"
echo 'null' >"$NULL_JSON"

PASSIVE_FILE="$NULL_JSON"
if [ -s "$SOAK_DIR/summary.json" ]; then
	PASSIVE_FILE="$SOAK_DIR/summary.json"
fi

interrupted=null
counted=false
if grep -q '^interrupted_iteration:' "$SOAK_DIR/early-exit.txt" 2>/dev/null; then
	interrupted="$(sed -nE 's/^interrupted_iteration: iteration ([1-9][0-9]*) .*/\1/p' "$SOAK_DIR/early-exit.txt")"
	counted=true
elif grep -qx 'INFLIGHT_ITERATION=1' "$SOAK_DIR/.soak-state" 2>/dev/null; then
	interrupted="$(sed -nE 's/^ITERATIONS=([1-9][0-9]*)$/\1/p' "$SOAK_DIR/.soak-state")"
fi
if [ "$interrupted" != null ]; then
	[[ "$interrupted" =~ ^[1-9][0-9]*$ ]] || { echo "Invalid interrupted iteration" >&2; exit 2; }
	SOAK_STATUS=incomplete
	BASELINE_JSON=""
fi

BASELINE_FILE="$NULL_JSON"
PROTOCOL_VERSION="$(jq -c '.protocol_version' "$PASSIVE_FILE")"
if ! [[ "$PROTOCOL_VERSION" =~ ^[1-9][0-9]*$ ]]; then
	PROTOCOL_VERSION=null
fi
if [ "$SOAK_STATUS" = complete ] && [ "$BASELINE_LOOKUP" = found ]; then
	if [ ! -s "$BASELINE_JSON" ] || [ "$PROTOCOL_VERSION" = null ]; then
		BASELINE_LOOKUP=failed
	elif ! compatible="$(jq -ser --arg series "$SOAK_SERIES" --argjson protocol "$PROTOCOL_VERSION" '
		if length != 1 or (.[0].run | type) != "object" then error("invalid baseline report")
		elif (.[0].run.series // .[0].run.kind) == $series and .[0].run.protocol_version == $protocol
		then "found" else "bootstrap" end' "$BASELINE_JSON")"; then
		BASELINE_LOOKUP=failed
	elif [ "$compatible" = found ]; then
		BASELINE_FILE="$BASELINE_JSON"
	else
		BASELINE_LOOKUP=bootstrap
	fi
fi

PROTECTION_BREACH=false
if [ -s "$SOAK_DIR/host-guardian-breach.txt" ] ||
	grep -q '^host_protection_breach:' "$SOAK_DIR/early-exit.txt" 2>/dev/null; then
	PROTECTION_BREACH=true
fi

jq -n \
	--slurpfile segments "$SEGMENTS_JSON" \
	--slurpfile passive_file "$PASSIVE_FILE" \
	--arg run_id "$RUN_ID" \
	--argjson run_attempt "$RUN_ATTEMPT" \
	--arg kind "$SOAK_KIND" \
	--arg series "$SOAK_SERIES" \
	--argjson protocol "$PROTOCOL_VERSION" \
	--argjson duration "$DURATION_SECONDS" \
	--argjson retry_attempt "$RETRY_ATTEMPT" \
	--argjson window "$WINDOW_SECONDS" \
	--argjson interrupted "$interrupted" \
	--argjson counted "$counted" \
	--argjson protection_breach "$PROTECTION_BREACH" \
	--arg date "$(date -u +%Y-%m-%dT%H:%M:%SZ)" \
	--arg status "$SOAK_STATUS" \
	--arg capacity_outcome "$CAPACITY_OUTCOME" \
	'
  def median: sort | if length == 0 then null else .[(length - 1) / 2 | floor] end;
  ($passive_file[0] | if $interrupted != null and .iterations == $interrupted then
      .iterations -= 1
      | if $counted and .failures > 0 then .failures -= 1 else . end
      | .failure_rate = (if .iterations > 0 then .failures / .iterations else null end)
      | .iterations_per_hour = (if .elapsed_seconds > 0 then (.iterations * 360000 / .elapsed_seconds | floor) / 100 else null end)
    else . end) as $passive
  | ($segments[0]) as $segs
  | ($segs | map(select(.ok == true))) as $ok
  | {
      run: {
        date: $date,
        run_id: $run_id,
        run_attempt: $run_attempt,
        kind: $kind,
        series: $series,
        protocol_version: $protocol,
        target_ref: ($passive.target_ref // "unknown"),
        target_sha: ($passive.target_sha // "unknown"),
        # How the run was triggered and how late it started relative to its
        # intended slot (oci-resource-scheduler | cron-fallback | manual).
        # Optional by construction like version below: runs predating the
        # field carry the defaults and the dashboard must tolerate that.
        trigger_source: ($passive.trigger_source // "unknown"),
        slot_delay_seconds: ($passive.slot_delay_seconds // null),
        # Optional by construction: soaks that ran before the soak script began
        # emitting it, and any run where the node checkout was unreadable, have
        # no version. History entries are never backfilled, so the dashboard
        # must tolerate the field being absent on older rows.
        version: ($passive.version // "unknown"),
        started_at: ($passive.started_at // null),
        finished_at: ($passive.finished_at // null),
        duration_seconds: $duration,
        # The series nominal span vs this run budget: equal for a normal
        # run, window > duration for one restarted mid-window.
        window_seconds: (if $window > 0 then $window else $duration end),
        restarted: ($retry_attempt > 0),
        retry_attempt: $retry_attempt,
        status: $status,
        capacity_outcome: (if $capacity_outcome == "" then null else $capacity_outcome end),
        interrupted_iteration: $interrupted,
        protection_breach: $protection_breach,
        # Seconds actually soaked so far, against the run
        # budget — lets the dashboard show progress on a checkpoint.
        elapsed_seconds: ($passive.elapsed_seconds // null),
        # Shard uptime (summed wall-clock of iterations that completed their
        # full cycle; see write-soak-summary.sh). Optional by construction:
        # runs that predate the field carry null and the dashboard uptime
        # bar collapses rather than rendering a bar with no data.
        shard_up_seconds: ($passive.shard_up_seconds // null)
      },
      passive: (if $passive == null then null else {
        iterations: $passive.iterations,
        failures: $passive.failures,
        failure_rate: $passive.failure_rate,
        iterations_per_hour: $passive.iterations_per_hour,
        rss_peak_mb: $passive.rss_peak_mb,
        cpu_peak_pct: $passive.cpu_peak_pct,
        cpu_peak_core_grid_pct: $passive.cpu_peak_core_grid_pct,
        comm_throughput: $passive.comm_throughput,
        finalization_p50_ms: $passive.finalization_p50_ms,
        finalization_p95_ms: $passive.finalization_p95_ms,
        finalization_p99_ms: $passive.finalization_p99_ms,
        too_far_ahead_errors: $passive.too_far_ahead_errors,
        providers: $passive.providers,
        tracked_metrics: ($passive.tracked_metrics // {})
      } end),
      active: {
        segments_total: ($segs | length),
        segments_ok: ($ok | length),
        # A segment whose shard never starts writes no metrics.json and so is
        # missing from $segs. The run state counts every failed segment.
        segments_failed: ($passive.bench_failures // 0),
        # Every segment the driver started, with or without metrics. The driver
        # never retries a segment, so attempted counts each segment once.
        segments_attempted: ([($passive.bench_segments // 0), ($segs | length)] | max),
        p50_ms: ($ok | map(.latency.p50_ms) | median),
        p95_ms: ($ok | map(.latency.p95_ms) | median),
        throughput: ($ok | map(.observed_throughput) | median),
        finalization_rate: ($ok | map(.finalization_rate) | median),
        rss_peak_mb: ($ok | map(.rss_peak_mb) | median),
        segments: $segs
      }
    }
' >"$OUT_DIR/weekly-summary.json"

jq -n \
	--slurpfile current_file "$OUT_DIR/weekly-summary.json" \
	--slurpfile baseline_file "$BASELINE_FILE" \
	--slurpfile thresholds_file "$THRESHOLDS_JSON" \
	--argjson protection_breach "$PROTECTION_BREACH" \
	--arg status "$SOAK_STATUS" \
	--arg baseline_lookup "$BASELINE_LOOKUP" \
	--arg baseline_lookup_required "$BASELINE_LOOKUP_REQUIRED" \
	'
  def pct_over(cur; base; pct):
    (cur != null and base != null and base > 0 and cur > (base * (1 + pct)));
  def pct_under(cur; base; pct):
    (cur != null and base != null and base > 0 and cur < (base * (1 - pct)));

  ($current_file[0]) as $current
  | ($baseline_file[0]) as $baseline
  | ($thresholds_file[0]) as $thresholds
  | ($current.passive) as $p
  | ($baseline.passive // null) as $bp
  | ($current.active) as $a
  | ($baseline.active // null) as $ba
  # Failures that are completed facts even mid-run: a failed iteration stays
  # failed and a guardian breach stays breached no matter how much of the
  # window remains. These survive into checkpoint verdicts, unlike the
  # completion-only signals below.
  | (
      []
      | if $p != null and (($p.failures // 0) > 0)
          then . + ["\($p.failures) passive soak iteration(s) failed"] else . end
      | if $protection_breach
          then . + ["host protection breach aborted the soak"] else . end
      | if $current.run.capacity_outcome == "failure"
          then . + ["capacity escalation failed"]
        elif $current.run.capacity_outcome == "cancelled"
          then . + ["capacity escalation was cancelled"] else . end
    ) as $midrun_failures
  | (
      $midrun_failures
      | if $p == null
          then . + ["no passive soak summary was produced (no data)"] else . end
      | if $baseline_lookup == "failed" and $baseline_lookup_required == "true"
          then . + ["baseline lookup failed, so the verdict has no performance comparison"] else . end
      | if $bp != null and $p != null and $p.failure_rate != null and $bp.failure_rate != null
           and $p.failure_rate > ($bp.failure_rate + $thresholds.failure_rate_max_increase_pts)
          then . + ["failure rate \($p.failure_rate) exceeds baseline \($bp.failure_rate) by more than \($thresholds.failure_rate_max_increase_pts * 100)pts"] else . end
      | if $bp != null and $p != null and pct_over($p.rss_peak_mb; $bp.rss_peak_mb; $thresholds.rss_peak_max_increase_pct)
          then . + ["peak RSS \($p.rss_peak_mb)MB > baseline \($bp.rss_peak_mb)MB +\($thresholds.rss_peak_max_increase_pct * 100)%"] else . end
      | if $bp != null and $p != null and pct_over($p.finalization_p95_ms; $bp.finalization_p95_ms; $thresholds.finalization_p95_max_increase_pct)
          then . + ["finalization p95 \($p.finalization_p95_ms)ms > baseline \($bp.finalization_p95_ms)ms +\($thresholds.finalization_p95_max_increase_pct * 100)%"] else . end
      | if $bp != null and $p != null and pct_under($p.iterations_per_hour; $bp.iterations_per_hour; $thresholds.throughput_max_decrease_pct)
          then . + ["iteration throughput \($p.iterations_per_hour)/h < baseline \($bp.iterations_per_hour)/h -\($thresholds.throughput_max_decrease_pct * 100)%"] else . end
    ) as $failures
  | (
      []
      | if ($a.segments_failed // 0) > 0
          then . + ["\($a.segments_failed) active benchmark segment(s) failed"] else . end
      | if (($a.segments_total > 0) or (($a.segments_failed // 0) > 0)) and ($a.segments_ok == 0)
          then . + ["all active benchmark segments failed"] else . end
      | if $baseline_lookup == "failed" and $baseline_lookup_required != "true"
          then . + ["baseline lookup failed, so the verdict has no performance comparison"] else . end
      | if ($p.iterations // 0) > 0 and $p.finalization_p95_ms == null
          then . + ["passive finalization p95 is unavailable, so the verdict has no passive latency comparison"]
        elif $bp != null and $p.finalization_p95_ms != null and $bp.finalization_p95_ms == null
          then . + ["baseline passive finalization p95 is unavailable, so the verdict has no passive latency comparison"] else . end
      | if $ba != null and pct_over($a.p95_ms; $ba.p95_ms; $thresholds.active_p95_warn_increase_pct)
          then . + ["active-segment p95 \($a.p95_ms)ms > baseline \($ba.p95_ms)ms +\($thresholds.active_p95_warn_increase_pct * 100)%"] else . end
      | if $ba != null and pct_under($a.throughput; $ba.throughput; $thresholds.active_throughput_warn_decrease_pct)
          then . + ["active-segment throughput \($a.throughput)/s < baseline \($ba.throughput)/s -\($thresholds.active_throughput_warn_decrease_pct * 100)%"] else . end
    ) as $warnings
  | {
      # A checkpoint reports progress, never a full judgement: baseline
      # comparisons on a partial run measure the clock, and the no-data
      # line is an artefact of a run that has not written a summary yet —
      # both wait for completion. But $midrun_failures are completed facts,
      # and hiding them left run 31563121791 showing a healthy "running"
      # tab for 14 hours while every iteration failed. The verdict stays
      # in_progress (a checkpoint is still not a release-gate result);
      # consumers read .failures for the provisional state.
      verdict: (if $status != "complete" then $status
                elif ($failures | length) > 0 then "regress" else "pass" end),
      status: $status,
      bootstrap: ($status == "complete" and $baseline == null and $baseline_lookup != "failed"),
      baseline_lookup: (if $status == "complete" then $baseline_lookup else null end),
      failures: (if $status == "complete" then $failures else $midrun_failures end),
      warnings: (if $status == "incomplete" then ["Iteration \($current.run.interrupted_iteration) was interrupted before the harness recorded its outcome."]
                 elif $status == "in_progress" then [] else $warnings end),
      thresholds: $thresholds,
      run: $current.run,
      baseline_run: ($baseline.run // null)
    }
' >"$OUT_DIR/verdict.json"

# Shields.io endpoint badge for the README, derived from verdict.json rather
# than recomputed from the inputs: a badge that can disagree with the dashboard
# is worse than no badge at all.
#
# The endpoint schema is used, not shields' dynamic/json, because dynamic/json
# cannot vary colour by value — it would render "regress" in the same colour as
# "pass", which is the exact failure the static badges this replaces already had.
jq \
	'
  def branch_label:
    # Prefer the branch actually soaked, so the badge self-corrects if the
    # weekend/daily targeting ever changes. Fall back to the series name when
    # the ref is a sha or anything else that would not read as a branch — a
    # manual dispatch can pass either.
    (.run.target_ref // "") as $r
    | if ($r | test("^[A-Za-z0-9._/-]{1,24}$")) and (($r | test("^[0-9a-f]{7,40}$")) | not)
      then $r else (.run.series // .run.kind // "soak") end;
  def hours: if . == null then null else (. / 3600 * 10 | floor / 10) end;
  {
    schemaVersion: 1,
    label: "soak · \(branch_label)",
    # A checkpoint shows progress rather than a verdict, matching the
    # in_progress handling above; "pass · no baseline" keeps a bootstrap run
    # from claiming a comparison it never made.
    message:
      (if .verdict == "in_progress"
         then (((.run.elapsed_seconds | hours) as $e
                | (.run.duration_seconds | hours) as $t
                | if $e == null or $t == null then "in progress"
                  else "\($e)h/\($t)h" end)
               + (if (.failures | length) > 0 then " · failing" else "" end))
       elif .verdict == "incomplete" then "incomplete"
       elif .verdict == "regress" then "regress"
       elif .bootstrap then "pass · no baseline"
       else "pass" end),
    color:
      (if .verdict == "in_progress"
         then (if (.failures | length) > 0 then "orange" else "lightgrey" end)
       elif .verdict == "incomplete" then "orange"
       elif .verdict == "regress" then "red"
       elif .bootstrap then "yellowgreen"
       else "brightgreen" end)
  }
' "$OUT_DIR/verdict.json" >"$OUT_DIR/badge.json"

# Stability readout: how often a full bring-up -> load -> finalize iteration
# succeeded. Deliberately NOT called uptime — the soak builds a fresh shard per
# iteration rather than watching a standing one, so this is a success rate, not
# an availability measurement, and labelling it uptime would claim monitoring
# this repo does not have.
#
# The colour bands are advisory and absolute; the release gate is relative
# (week-over-week deltas) and stays with the verdict badge. A run can be
# brightgreen here and `regress` there, which is correct: perfect iterations
# that got slower are still a regression.
jq \
	--slurpfile verdict_file "$OUT_DIR/verdict.json" \
	'
  ($verdict_file[0]) as $verdict
  | (.passive // null) as $p
  | ($verdict.status != "complete") as $partial
  | if $p == null or (($p.iterations // 0) == 0)
    then {schemaVersion: 1, label: "stability", message: "no data", color: "lightgrey"}
    else (((1 - ($p.failure_rate // 0)) * 1000 | round) / 10) as $pct
      | {schemaVersion: 1,
         label: "stability",
         message: "\($pct)% · \($p.iterations) iters",
         color: (if $partial then "lightgrey"
                 elif $pct >= 100 then "brightgreen"
                 elif $pct >= 99 then "green"
                 elif $pct >= 95 then "yellow"
                 else "orange" end)}
    end
' "$OUT_DIR/weekly-summary.json" >"$OUT_DIR/badge-stability.json"

# Performance readout: the two headline numbers, finalization p95 and iteration
# throughput. Always blue — a readout, not a judgement. Performance has no
# absolute threshold here (the gate is week-over-week), so colouring it green or
# red would invent a standard that does not exist; the verdict badge carries the
# pass/regress call.
jq \
	--slurpfile verdict_file "$OUT_DIR/verdict.json" \
	'
  # One decimal, always, including the .0. jq drops a trailing zero — 2966.9ms
  # would render "p95 3s", which reads like a suspiciously round number rather
  # than a measurement — so the tenths digit is assembled by hand.
  def one_dp: (. * 10 | round) as $t | "\($t / 10 | floor).\($t % 10)";
  def ms_short: if . == null then null
                elif . >= 1000 then "\((. / 1000) | one_dp)s"
                else "\(. | round)ms" end;
  ($verdict_file[0]) as $verdict
  | (.passive // null) as $p
  | ($verdict.verdict == "in_progress") as $partial
  | if $p == null then {schemaVersion: 1, label: "perf", message: "no data", color: "lightgrey"}
    else [($p.finalization_p95_ms | ms_short | if . == null then null else "p95 \(.)" end),
          (if $p.iterations_per_hour == null then null
           else "\($p.iterations_per_hour | one_dp)/h" end)]
         | map(select(. != null))
      | {schemaVersion: 1,
         label: "perf",
         # Grey whenever there is nothing to report, matching the stability
         # badge — a blue "no data" reads as a healthy reading.
         message: (if length == 0 then "no data" else join(" · ") end),
         color: (if length == 0 or $partial then "lightgrey" else "blue" end)}
    end
' "$OUT_DIR/weekly-summary.json" >"$OUT_DIR/badge-perf.json"

jq -r \
	--slurpfile verdict_file "$OUT_DIR/verdict.json" \
	--slurpfile baseline_file "$BASELINE_FILE" \
	--arg dashboard "$DASHBOARD_URL" \
	'
  def fmt: if . == null then "-" else tostring end;
  ($verdict_file[0]) as $verdict
  | ($baseline_file[0]) as $baseline
  | ($baseline.passive // {}) as $bp
  | ($baseline.active // {}) as $ba
  | "# \(if .run.series == "ca-release" then "CA Release" elif .run.kind == "daily" then "Daily" elif .run.kind == "weekend" then "Weekend" else "Soak" end) Soak Benchmark Report",
  "",
  "- **Date:** \(.run.date)",
  "- **Soak protocol:** \(if .run.protocol_version == null then "unknown" else "Protocol \(.run.protocol_version)" end)",
  "- **Target:** `\(.run.target_ref)` @ `\(.run.target_sha[0:12])`",
  ("- **Run:** \(.run.run_id), \(.run.duration_seconds)s soak"
    + (if .run.restarted
       then " — restarted; covered \((.run.elapsed_seconds // 0) / 3600 | floor)h of the \(.run.window_seconds / 3600 | floor)h window"
       else "" end)),
  "- **Baseline:** \($verdict.baseline_run.date // (if $verdict.baseline_lookup == "failed" then "lookup failed (no comparison)" elif $verdict.bootstrap then "no compatible baseline (bootstrap)" else "no comparison" end))",
  (if .run.capacity_outcome != null then "- **Capacity escalation:** \(.run.capacity_outcome)" else empty end),
  "- **Dashboard:** \($dashboard)",
  "",
  "## Verdict: \($verdict.verdict | ascii_upcase)",
  "",
  ($verdict.failures[] | "- FAIL: \(.)"),
  ($verdict.warnings[] | "- WARN: \(.)"),
  "",
  "## Passive soak metrics (whole run)",
  "",
  "| metric | this run | baseline |",
  "|---|---|---|",
  "| iterations | \(.passive.iterations // null | fmt) | \($bp.iterations | fmt) |",
  "| failure rate | \(.passive.failure_rate // null | fmt) | \($bp.failure_rate | fmt) |",
  "| iterations/hour | \(.passive.iterations_per_hour // null | fmt) | \($bp.iterations_per_hour | fmt) |",
  "| peak RSS (MB) | \(.passive.rss_peak_mb // null | fmt) | \($bp.rss_peak_mb | fmt) |",
  "| peak CPU (%) | \(.passive.cpu_peak_pct // null | fmt) | \($bp.cpu_peak_pct | fmt) |",
  "| finalization p50 (ms) | \(.passive.finalization_p50_ms // null | fmt) | \($bp.finalization_p50_ms | fmt) |",
  "| finalization p95 (ms) | \(.passive.finalization_p95_ms // null | fmt) | \($bp.finalization_p95_ms | fmt) |",
  "| finalization p99 (ms) | \(.passive.finalization_p99_ms // null | fmt) | \($bp.finalization_p99_ms | fmt) |",
  "| too-far-ahead errors | \(.passive.too_far_ahead_errors // null | fmt) | \($bp.too_far_ahead_errors | fmt) |",
  "",
  "## Active benchmark segments (controlled-rate, medians)",
  "",
  "| metric | this run | baseline |",
  "|---|---|---|",
  "| segments ok | \(.active.segments_ok)/\(.active.segments_attempted // .active.segments_total)\(if (.active.segments_failed // 0) > 0 then " (\(.active.segments_failed) failed)" else "" end) | \($ba.segments_ok | fmt)/\(($ba.segments_attempted // $ba.segments_total) | fmt) |",
  "| p50 latency (ms) | \(.active.p50_ms | fmt) | \($ba.p50_ms | fmt) |",
  "| p95 latency (ms) | \(.active.p95_ms | fmt) | \($ba.p95_ms | fmt) |",
  "| throughput (deploys/s) | \(.active.throughput | fmt) | \($ba.throughput | fmt) |",
  "| finalization rate | \(.active.finalization_rate | fmt) | \($ba.finalization_rate | fmt) |",
  "| peak RSS (MB) | \(.active.rss_peak_mb | fmt) | \($ba.rss_peak_mb | fmt) |",
  "",
  "## Segment progression (performance vs. soak depth)",
  "",
  "| # | offset (h) | p50 ms | p95 ms | tput/s | finalized | RSS MB | ok |",
  "|---|---|---|---|---|---|---|---|",
  (.active.segments[] |
    "| \(.segment_index) | \((.offset_seconds / 3600 * 10 | floor) / 10) | \(.latency.p50_ms // null | fmt) | \(.latency.p95_ms // null | fmt) | \(.observed_throughput // null | fmt) | \(.finalized // 0)/\(.submitted // 0) | \(.rss_peak_mb | fmt) | \(.ok) |")
' "$OUT_DIR/weekly-summary.json" >"$OUT_DIR/perf-report.md"

rm -f "$SEGMENTS_JSON" "$NULL_JSON"
echo "wrote weekly-summary.json, verdict.json, badge.json, badge-stability.json, badge-perf.json, perf-report.md to $OUT_DIR" >&2
jq -r '"verdict: \(.verdict)" + (if .failures | length > 0 then " — " + (.failures | join("; ")) else "" end)' \
	"$OUT_DIR/verdict.json" >&2
