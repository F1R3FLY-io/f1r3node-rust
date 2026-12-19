#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$TMP/site" "$TMP/restore"
cat >"$TMP/site/history-daily.json" <<'JSON'
[
  {"run":{"run_id":"100","kind":"daily","status":"complete","date":"2026-01-01T00:00:00Z"}},
  {"run":{"run_id":"200","kind":"daily","status":"complete","date":"2026-01-02T00:00:00Z"}}
]
JSON
printf '%s\n' '{"run":{"run_id":"200"}}' >"$TMP/site/latest-summary-daily.json"
printf '%s\n' '{"run":{"run_id":"200"}}' >"$TMP/site/latest-verdict-daily.json"
printf '%s\n' canary >"$TMP/site/latest-report-daily.md"
printf '%s\n' '{}' >"$TMP/site/badge-soak-daily.json"
printf '%s\n' '{}' >"$TMP/site/badge-stability-daily.json"
printf '%s\n' '{}' >"$TMP/site/badge-perf-daily.json"
printf '%s\n' '{"run":{"run_id":"100","run_attempt":1,"kind":"daily","status":"complete"}}' \
	>"$TMP/restore/weekly-summary.json"
printf '%s\n' '{"run":{"run_id":"100","run_attempt":1,"kind":"daily","status":"complete"},"verdict":"regress"}' \
	>"$TMP/restore/verdict.json"
printf '%s\n' restored >"$TMP/restore/perf-report.md"

SITE_DIR="$TMP/site" RESTORE_REPORT_DIR="$TMP/restore" REMOVE_RUN_ID=200 \
	RESTORE_RUN_ID=100 RESTORE_RUN_ATTEMPT=1 RESTORE_SERIES=daily \
	"$ROOT/scripts/bench/restore-soak-dashboard-run.sh"

jq -e 'length == 1 and .[0].run.run_id == "100"' "$TMP/site/history-daily.json" >/dev/null
jq -e '.run.run_id == "100"' "$TMP/site/latest-summary-daily.json" >/dev/null
jq -e '.run.run_id == "100"' "$TMP/site/latest-verdict-daily.json" >/dev/null
grep -qx restored "$TMP/site/latest-report-daily.md"
test ! -e "$TMP/site/badge-soak-daily.json"
test ! -e "$TMP/site/badge-stability-daily.json"
test ! -e "$TMP/site/badge-perf-daily.json"

if SITE_DIR="$TMP/site" RESTORE_REPORT_DIR="$TMP/restore" REMOVE_RUN_ID=999 \
	RESTORE_RUN_ID=100 RESTORE_RUN_ATTEMPT=1 RESTORE_SERIES=daily \
	"$ROOT/scripts/bench/restore-soak-dashboard-run.sh" >/dev/null 2>&1; then
	echo 'missing removal target was accepted' >&2
	exit 1
fi

mkdir -p "$TMP/ca-site" "$TMP/ca-restore"
cat >"$TMP/ca-site/history-ca-release.json" <<'JSON'
[
  {"run":{"run_id":"300","kind":"weekend","series":"ca-release","status":"complete","date":"2026-01-03T00:00:00Z"}},
  {"run":{"run_id":"400","kind":"weekend","series":"ca-release","status":"complete","date":"2026-01-10T00:00:00Z"}}
]
JSON
printf '%s\n' '[{"run":{"run_id":"400"}}]' >"$TMP/ca-site/history.json"
printf '%s\n' '{"run":{"run_id":"300","run_attempt":1,"kind":"weekend","series":"ca-release","status":"complete"}}' \
	>"$TMP/ca-restore/weekly-summary.json"
printf '%s\n' '{"run":{"run_id":"300","run_attempt":1,"kind":"weekend","series":"ca-release","status":"complete"},"verdict":"pass"}' \
	>"$TMP/ca-restore/verdict.json"
printf '%s\n' restored >"$TMP/ca-restore/perf-report.md"
printf '%s\n' '{"label":"soak · ca-release"}' >"$TMP/ca-restore/badge.json"

if SITE_DIR="$TMP/ca-site" RESTORE_REPORT_DIR="$TMP/ca-restore" REMOVE_RUN_ID=400 \
	RESTORE_RUN_ID=300 RESTORE_RUN_ATTEMPT=1 RESTORE_SERIES=weekend \
	"$ROOT/scripts/bench/restore-soak-dashboard-run.sh" >/dev/null 2>&1; then
	echo 'a ca-release report was restored into the weekend series' >&2
	exit 1
fi
jq -e 'length == 1' "$TMP/ca-site/history.json" >/dev/null

SITE_DIR="$TMP/ca-site" RESTORE_REPORT_DIR="$TMP/ca-restore" REMOVE_RUN_ID=400 \
	RESTORE_RUN_ID=300 RESTORE_RUN_ATTEMPT=1 RESTORE_SERIES=ca-release \
	"$ROOT/scripts/bench/restore-soak-dashboard-run.sh"
jq -e 'length == 1 and .[0].run.run_id == "300"' "$TMP/ca-site/history-ca-release.json" >/dev/null
jq -e '.run.run_id == "300"' "$TMP/ca-site/latest-summary-ca-release.json" >/dev/null
jq -e '.run.run_id == "300"' "$TMP/ca-site/latest-verdict-ca-release.json" >/dev/null
grep -qx restored "$TMP/ca-site/latest-report-ca-release.md"
jq -e '.label == "soak · ca-release"' "$TMP/ca-site/badge-soak-ca-release.json" >/dev/null
jq -e 'length == 1' "$TMP/ca-site/history.json" >/dev/null

series=ca-release
backfill() {
	SITE_DIR="$TMP/site" RESTORE_REPORT_DIR="$TMP/ca-restore" REMOVE_RUN_ID='' \
		RESTORE_RUN_ID=300 RESTORE_RUN_ATTEMPT=1 RESTORE_SERIES="$series" \
		bash "$ROOT/scripts/bench/restore-soak-dashboard-run.sh" "$@"
}

history="$TMP/site/history-ca-release.json"
summary="$TMP/ca-restore/weekly-summary.json"
verdict="$TMP/ca-restore/verdict.json"
printf '[]\n' >"$history"
jq '.run += {date:"2026-01-03T00:00:00Z",target_sha:("a" * 40)} | .passive = {iterations:10}' \
	"$TMP/ca-site/latest-summary-ca-release.json" >"$summary"
jq '{run, status:"complete", verdict:"pass"}' "$summary" >"$TMP/final"
for invalid in '.status="in_progress"' '.run.status="in_progress"' '.run.run_attempt=2' '.run.series="weekend"' \
	'.run.target_sha=("b" * 40)' '.run.run_id="301"' '.verdict="incomplete"'; do
	jq "$invalid" "$TMP/final" >"$verdict"
	if backfill >/dev/null 2>&1; then
		echo "invalid backfill accepted: $invalid" >&2
		exit 1
	fi
	jq -e 'length == 0' "$history" >/dev/null
	test ! -e "$TMP/site/latest-verdict-ca-release.json"
done
cp "$TMP/final" "$verdict"
mkdir "$TMP/bin"
cat >"$TMP/bin/gh" <<'BASH'
#!/usr/bin/env bash
set -eu
case "$*" in
'api repos/fixture/node/actions/runs/300/attempts/1')
	jq -n --arg title "$TITLE" --arg actor "${ACTOR:-operator}" --arg event "${EVENT:-workflow_dispatch}" \
		'{path:".github/workflows/merge-recovery-soak.yml",head_branch:"master",display_title:$title,event:$event,actor:{login:$actor}}' ;;
'api repos/fixture/node/actions/runs/300/attempts/1/jobs?per_page=100')
	jq -n --arg soak "$SOAK" --arg publish "$PUBLISH" '{jobs:[
	  {name:"Merge Recovery Soak",conclusion:$soak},{name:"Publish Soak Dashboard",conclusion:$publish}]}' ;;
"run download 300 --repo fixture/node --name merge-recovery-soak-${RESTORE_DURATION_SECONDS}s-300-1 --dir "*)
	mkdir -p "$9"
	cp -R "$RESTORE_REPORT_DIR" "$9/report" ;;
*) exit 1 ;;
esac
BASH
chmod +x "$TMP/bin/gh"
export PATH="$TMP/bin:$PATH" GITHUB_REPOSITORY=fixture/node RESTORE_DURATION_SECONDS=216000
export TITLE='Merge Recovery Soak [ca-release]' SOAK=success PUBLISH=failure
if TITLE='Merge Recovery Soak' backfill --download 2>/dev/null ||
	SOAK=failure backfill --download 2>/dev/null || PUBLISH=skipped backfill --download 2>/dev/null; then
	echo 'an ineligible run was accepted' >&2
	exit 1
fi
backfill --download
backfill
jq -e 'length == 1 and .[0].run.run_id == "300"' "$history" >/dev/null
cmp "$summary" "$TMP/site/latest-summary-ca-release.json"
cmp "$verdict" "$TMP/site/latest-verdict-ca-release.json"
cmp "$TMP/ca-restore/badge.json" "$TMP/site/badge-soak-ca-release.json"

jq '[.run.run_id="400" | .run.date="2026-01-10T00:00:00Z"]' "$summary" >"$history"
jq '.run += {run_id:"500",date:"2026-01-15T00:00:00Z",status:"in_progress"}' "$summary" >"$TMP/site/latest-summary-ca-release.json"
jq '{run,verdict:"in_progress"}' "$TMP/site/latest-summary-ca-release.json" >"$TMP/site/latest-verdict-ca-release.json"
printf 'checkpoint\n' >"$TMP/site/latest-report-ca-release.md"
printf '{}\n' >"$TMP/site/badge-soak-ca-release.json"
backfill
jq -e 'map(.run.run_id) == ["300","400"]' "$history" >/dev/null
printf '[]\n' >"$history"
backfill
jq -e 'map(.run.run_id) == ["300"]' "$history" >/dev/null
for f in summary verdict; do
	jq -e '.run.run_id == "500"' "$TMP/site/latest-$f-ca-release.json" >/dev/null
done
grep -qx checkpoint "$TMP/site/latest-report-ca-release.md"
jq -e '. == {}' "$TMP/site/badge-soak-ca-release.json" >/dev/null
jq -e 'map(.run.run_id) == ["100"]' "$TMP/site/history-daily.json" >/dev/null

check_checkpoint() {
	local identity="$1" date="$2" expected="$3"
	jq --argjson key "$identity" --arg date "$date" '.run += {run_id:$key[0],run_attempt:$key[1],status:"in_progress",date:$date}' \
		"$summary" >"$TMP/site/latest-summary-ca-release.json"
	jq '{run,verdict:"in_progress"}' "$TMP/site/latest-summary-ca-release.json" >"$TMP/site/latest-verdict-ca-release.json"
	backfill
	if [ "$expected" = keep ]; then
		jq -e --argjson key "$identity" '[.run.run_id,.run.run_attempt] == $key' "$TMP/site/latest-verdict-ca-release.json" >/dev/null
		grep -qx checkpoint "$TMP/site/latest-report-ca-release.md"
	else
		cmp "$verdict" "$TMP/site/latest-verdict-ca-release.json"
	fi
}
check_checkpoint '["1000",1]' 2026-01-01T00:00:00Z keep
check_checkpoint '["300",2]' 2026-01-01T00:00:00Z keep
check_checkpoint '["300",1]' 2026-01-05T00:00:00Z replace
check_checkpoint '["99",3]' 2026-01-05T00:00:00Z replace

export TITLE='Merge Recovery Soak' ACTOR='github-actions[bot]' RESTORE_DURATION_SECONDS=18000
mkdir "$TMP/soak"
for series in daily weekend; do
	suffix=-daily
	target=dev
	window=79200
	if [ "$series" = weekend ]; then suffix=''; target=master; window=216000; fi
	printf '[]\n' >"$TMP/site/history${suffix}.json"
	SOAK_OUTPUT_DIR="$TMP/soak" SOAK_METRICS_REGISTRY="$ROOT/scripts/bench/soak-metrics.json" \
		SOAK_TARGET_REF="$target" SOAK_TARGET_SHA=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa SOAK_TRIGGER_SOURCE=scheduled-retry \
		SOAK_STARTED_AT=1000 SOAK_FINISHED_AT=19000 SOAK_DURATION_SECONDS=18000 SOAK_ITERATIONS=1 SOAK_FAILURES=0 \
		SOAK_BENCH_SEGMENTS=0 SOAK_BENCH_FAILURES=0 "$ROOT/scripts/bench/write-soak-summary.sh"
	SOAK_DIR="$TMP/soak" OUT_DIR="$TMP/ca-restore" RUN_ID=300 RUN_ATTEMPT=1 SOAK_KIND="$series" \
		DURATION_SECONDS=18000 WINDOW_SECONDS="$window" RETRY_ATTEMPT=1 "$ROOT/scripts/bench/aggregate-perf-report.sh"
	cp "$summary" "$TMP/retry"
	cp "$verdict" "$TMP/retry-verdict"
	for invalid in '.run.trigger_source="manual"' '.run.retry_attempt=0' '.run.target_ref="ca-canary"'; do
		jq "$invalid" "$TMP/retry" >"$summary"
		jq "$invalid" "$TMP/retry-verdict" >"$verdict"
		if backfill --download 2>/dev/null; then echo "accepted invalid retry: $invalid" >&2; exit 1; fi
	done
	cp "$TMP/retry" "$summary"
	cp "$TMP/retry-verdict" "$verdict"
	if ACTOR=operator backfill --download 2>/dev/null || PUBLISH=skipped backfill --download 2>/dev/null; then
		echo 'accepted an isolated retry' >&2
		exit 1
	fi
	jq -e 'length == 0' "$TMP/site/history${suffix}.json" >/dev/null
	backfill --download
	jq -e 'map(.run.run_id) == ["300"]' "$TMP/site/history${suffix}.json" >/dev/null
	cmp "$verdict" "$TMP/site/latest-verdict${suffix}.json"
done

printf 'soak dashboard restoration tests passed\n'
