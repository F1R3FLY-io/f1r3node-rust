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

printf 'soak dashboard restoration tests passed\n'
