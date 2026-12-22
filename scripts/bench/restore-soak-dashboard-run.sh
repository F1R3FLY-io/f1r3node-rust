#!/usr/bin/env bash
set -euo pipefail

SITE_DIR="${SITE_DIR:?SITE_DIR is required}"
REMOVE_RUN_ID="${REMOVE_RUN_ID:-}"
RESTORE_RUN_ID="${RESTORE_RUN_ID:?RESTORE_RUN_ID is required}"
RESTORE_RUN_ATTEMPT="${RESTORE_RUN_ATTEMPT:?RESTORE_RUN_ATTEMPT is required}"
RESTORE_SERIES="${RESTORE_SERIES:?RESTORE_SERIES is required}"

for id in "${REMOVE_RUN_ID:-1}" "$RESTORE_RUN_ID" "$RESTORE_RUN_ATTEMPT"; do
	if ! [[ "$id" =~ ^[1-9][0-9]*$ ]]; then
		echo "run IDs and attempts must be positive integers" >&2
		exit 2
	fi
done
case "$RESTORE_SERIES" in
daily) suffix="-daily" ;;
weekend) suffix="" ;;
ca-release) suffix="-ca-release" ;;
*)
	echo "RESTORE_SERIES must be daily, weekend, or ca-release" >&2
	exit 2
	;;
esac

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
origin=local
if [ "${1:-}" = --download ]; then
	repo="${GITHUB_REPOSITORY:?}"
	if ! [[ "${RESTORE_DURATION_SECONDS:-}" =~ ^[1-9][0-9]*$ ]]; then
		echo "Expected the duration in the artifact name" >&2
		exit 2
	fi
	if [ -z "$REMOVE_RUN_ID" ]; then
		attempt="repos/$repo/actions/runs/$RESTORE_RUN_ID/attempts/$RESTORE_RUN_ATTEMPT"
		origin="$(gh api "$attempt" | jq -er --arg series "$RESTORE_SERIES" '
          select(.path == ".github/workflows/merge-recovery-soak.yml" and .head_branch == "master")
          | if $series == "ca-release" then select(.display_title == "Merge Recovery Soak [ca-release]") | "gate"
            elif .event == "schedule" or (.display_title | test("^Merge Recovery Soak \\[scheduled:[0-9]+\\]$")) then "scheduled"
            elif .event == "workflow_dispatch" and .display_title == "Merge Recovery Soak"
              and .actor.login == "github-actions[bot]" then "retry"
            else empty end
        ')" || {
			echo "Expected a scheduled soak or the ca-release gate on master" >&2
			exit 1
		}
		gh api "$attempt/jobs?per_page=100" | jq -e '
          any(.jobs[]; .name == "Merge Recovery Soak" and .conclusion == "success") and
          any(.jobs[]; .name == "Publish Soak Dashboard" and .conclusion == "failure")
        ' >/dev/null || {
			echo "Expected a successful soak and a failed dashboard job" >&2
			exit 1
		}
	fi
	artifact="merge-recovery-soak-${RESTORE_DURATION_SECONDS}s-${RESTORE_RUN_ID}-${RESTORE_RUN_ATTEMPT}"
	gh run download "$RESTORE_RUN_ID" --repo "$repo" --name "$artifact" --dir "$work/restore"
	RESTORE_REPORT_DIR="$work/restore/report"
fi
: "${RESTORE_REPORT_DIR:?RESTORE_REPORT_DIR is required}"
history="$SITE_DIR/history${suffix}.json"
summary="$RESTORE_REPORT_DIR/weekly-summary.json"
verdict="$RESTORE_REPORT_DIR/verdict.json"
report="$RESTORE_REPORT_DIR/perf-report.md"

jq -se 'length == 1 and (.[0] | type == "array")' "$history" >/dev/null
jq -se --slurpfile results "$verdict" --arg run_id "$RESTORE_RUN_ID" \
	--argjson attempt "$RESTORE_RUN_ATTEMPT" --arg series "$RESTORE_SERIES" '
  length == 1 and ($results | length == 1) and .[0].run == $results[0].run
  and (.[0].run | (.run_id | tostring) == $run_id and .run_attempt == $attempt
       and (.series // .kind) == $series and .status == "complete")
  and ($results[0] | (has("status") | not) or .status == "complete")
  and ($results[0].verdict == "pass" or $results[0].verdict == "regress")
' "$summary" >/dev/null || {
	echo "Expected matching final reports for $RESTORE_SERIES run $RESTORE_RUN_ID attempt $RESTORE_RUN_ATTEMPT" >&2
	exit 1
}
test -s "$report"

tmp="$work/history.json"
update_latest=true
if [ -n "$REMOVE_RUN_ID" ]; then
	jq -e --arg remove "$REMOVE_RUN_ID" --arg restore "$RESTORE_RUN_ID" '
      length as $before | map(select((.run.run_id | tostring) != $remove))
      | if length != $before - 1 then error("expected one entry for run \($remove)")
        elif (last.run.run_id | tostring) != $restore then error("wrong predecessor")
        else . end
    ' "$history" >"$tmp"
else
	jq -e --arg series "$RESTORE_SERIES" --arg origin "$origin" '
      select(.run.kind == (if $series == "ca-release" then "weekend" else $series end)
        and (.run.target_sha | test("^[0-9a-f]{40}$")) and (.passive | type == "object"))
      | select($origin != "retry" or (.run.trigger_source == "scheduled-retry"
          and .run.restarted == true and .run.retry_attempt == 1
          and .run.target_ref == (if $series == "daily" then "dev" else "master" end)))
      | .run.date | fromdateiso8601
    ' "$summary" >/dev/null || { echo "Invalid report or unverified scheduled retry" >&2; exit 1; }
	jq -es --arg id "$RESTORE_RUN_ID" --arg series "$RESTORE_SERIES" '
      .[0] as $history | .[1] as $new
      | ($history | map(select((.run.run_id | tostring) == $id))) as $existing
      | if $existing == [$new] then $history
        elif $existing != [] then error("conflicting history for run \($id)")
        else ($history + [$new] | sort_by(.run.date)) end
      | if $series == "daily" then .[-120:] else . end
    ' "$history" "$summary" >"$tmp"
	if [ "$(jq -r 'last.run.run_id' "$tmp")" != "$RESTORE_RUN_ID" ]; then
		update_latest=false
	fi
	for latest in "$SITE_DIR/latest-summary${suffix}.json" "$SITE_DIR/latest-verdict${suffix}.json"; do
		[ -e "$latest" ] || continue
		decision="$(jq -er --argjson id "$RESTORE_RUN_ID" --argjson attempt "$RESTORE_RUN_ATTEMPT" '
          [(.run.run_id | tonumber), ((.run.run_attempt // 1) | tonumber)] as $current
          | if $current > [$id,$attempt] or ($current == [$id,$attempt] and .run.status != "in_progress")
            then "keep" else "replace" end
        ' "$latest")"
		[ "$decision" = replace ] || update_latest=false
	done
fi
mv "$tmp" "$history"
[ "$update_latest" = true ] || exit 0

cp "$summary" "$SITE_DIR/latest-summary${suffix}.json"
cp "$verdict" "$SITE_DIR/latest-verdict${suffix}.json"
cp "$report" "$SITE_DIR/latest-report${suffix}.md"

for spec in badge.json:badge-soak badge-stability.json:badge-stability badge-perf.json:badge-perf; do
	source="$RESTORE_REPORT_DIR/${spec%%:*}"
	target="$SITE_DIR/${spec##*:}${suffix}.json"
	if [ -s "$source" ]; then
		cp "$source" "$target"
	else
		rm -f "$target"
	fi
done
