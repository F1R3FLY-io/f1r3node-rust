#!/usr/bin/env bash
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
SYSTEM_INTEGRATION_DIR=${SYSTEM_INTEGRATION_DIR:?SYSTEM_INTEGRATION_DIR is required}
NODE_REPO_DIR=${NODE_REPO_DIR:?NODE_REPO_DIR is required}
DEFAULT_PROFILE=full-suite.txt
SUITE_ROOTS='shared|custom|standalone'
EXPECTED_TESTS=(
	integration-tests/test/tests/shared/
	integration-tests/test/tests/custom/
	integration-tests/test/tests/standalone/
)
if [ "${F1R3FLY_PROTOCOL_VERSION:-}" = 7 ]; then
	DEFAULT_PROFILE=protocol-7-suite.txt
	SUITE_ROOTS=protocol7
	EXPECTED_TESTS=(integration-tests/test/tests/protocol7/)
fi
PROFILE_FILE=${PREFLIGHT_PROFILE_FILE:-$SYSTEM_INTEGRATION_DIR/integration-tests/test/$DEFAULT_PROFILE}
OUTPUT_DIR=${PREFLIGHT_OUTPUT_DIR:-/tmp/merge-recovery-soak/preflight}
PROVIDER=${PREFLIGHT_PROVIDER:-docker}
TIMEOUT_SECONDS=${PREFLIGHT_TIMEOUT_SECONDS:-10800}
RSS_CEILING_MB=${PREFLIGHT_RSS_CEILING_MB:-45056}
HOST_FREE_FLOOR_MB=${PREFLIGHT_HOST_FREE_FLOOR_MB:-8192}
CAPABILITY_READER=$ROOT/.github/scripts/read-system-integration-node-capabilities.sh
CAPABILITIES_FILE=$NODE_REPO_DIR/.github/system-integration-node-capabilities.txt
TIMING_BENCHMARK=integration-tests/test/tests/custom/test_heartbeat_timing.py

case "$PROVIDER" in
	docker | subprocess) ;;
	*) printf 'unsupported preflight provider: %s\n' "$PROVIDER" >&2; exit 2 ;;
esac
for value_name in TIMEOUT_SECONDS RSS_CEILING_MB HOST_FREE_FLOOR_MB; do
	value=${!value_name}
	if ! [[ "$value" =~ ^[0-9]+$ ]] || { [ "$value_name" = TIMEOUT_SECONDS ] && [ "$value" -eq 0 ]; }; then
		printf '%s must be a valid integer\n' "$value_name" >&2
		exit 2
	fi
done
[ -f "$PROFILE_FILE" ] || { printf 'preflight profile not found: %s\n' "$PROFILE_FILE" >&2; exit 2; }
[ -d "$SYSTEM_INTEGRATION_DIR" ] || { printf 'system-integration directory not found: %s\n' "$SYSTEM_INTEGRATION_DIR" >&2; exit 2; }
[ -x "$CAPABILITY_READER" ] || { printf 'capability reader is not executable: %s\n' "$CAPABILITY_READER" >&2; exit 2; }

mkdir -p "$OUTPUT_DIR"
TESTS=()
seen='|'
while IFS= read -r selector || [ -n "$selector" ]; do
	selector=${selector%$'\r'}
	[ -n "$selector" ] || continue
	if [[ ! "$selector" =~ ^integration-tests/test/tests/($SUITE_ROOTS)/$ ]]; then
		printf 'invalid preflight selector: %s\n' "$selector" >&2
		exit 2
	fi
	case "$seen" in
	*"|$selector|"*) printf 'duplicate preflight selector: %s\n' "$selector" >&2; exit 2 ;;
	esac
	[ -d "$SYSTEM_INTEGRATION_DIR/$selector" ] || { printf 'preflight target not found: %s\n' "$selector" >&2; exit 2; }
	seen="${seen}${selector}|"
	TESTS+=("$selector")
done <"$PROFILE_FILE"
if [ "${TESTS[*]}" != "${EXPECTED_TESTS[*]}" ]; then
	printf 'preflight profile must select these suite roots in order: %s\n' "${EXPECTED_TESTS[*]}" >&2
	exit 2
fi
printf '%s\n' "${TESTS[@]}" >"$OUTPUT_DIR/selection.txt"
printf '%s\n' "$TIMING_BENCHMARK" >"$OUTPUT_DIR/excluded-tests.txt"

NODE_CAPABILITIES=$("$CAPABILITY_READER" "$CAPABILITIES_FILE")
NODE_CAPABILITY_ARGS=()
while IFS= read -r capability; do
	[ -z "$capability" ] || NODE_CAPABILITY_ARGS+=("--node-capability=$capability")
done <<<"$NODE_CAPABILITIES"

COLLECTION_LOG=$OUTPUT_DIR/collection.log
JUNIT_XML=$OUTPUT_DIR/junit.xml
PYTEST_LOG=$OUTPUT_DIR/pytest.log
REPORT=$OUTPUT_DIR/report.txt
rm -f "$COLLECTION_LOG" "$JUNIT_XML" "$PYTEST_LOG" "$REPORT" "$OUTPUT_DIR"/junit-*.xml "$OUTPUT_DIR"/pytest-*.log
set +e
(
	cd "$SYSTEM_INTEGRATION_DIR"
	poetry run pytest \
		"${TESTS[@]}" \
		--ignore="$TIMING_BENCHMARK" \
		--provider="$PROVIDER" \
		"${NODE_CAPABILITY_ARGS[@]}" \
		--run-all-node-capability-tests \
		--collect-only -q
) 2>&1 | tee "$COLLECTION_LOG"
collection_status=${PIPESTATUS[0]}
set -e
collected_tests=$(grep -Ec "^integration-tests/test/tests/($SUITE_ROOTS)/.+::" "$COLLECTION_LOG" || true)
if [ "$collection_status" -ne 0 ] || [ "$collected_tests" -eq 0 ]; then
	printf 'tests=0 collected=%s failures=0 errors=1 skipped=0\n' "$collected_tests" >"$REPORT"
	printf 'collection_status=%s\n' "$collection_status" >>"$REPORT"
	printf 'failed\n' >"$OUTPUT_DIR/result"
	printf '## Integration preflight\n\n- Result: `failed`\n- Provider: `%s`\n- Collected tests: `%s`\n- Report: `%s`\n' \
		"$PROVIDER" "$collected_tests" "$(head -1 "$REPORT")" >"$OUTPUT_DIR/summary.md"
	exit 1
fi

started=$(date +%s)
deadline=$((started + TIMEOUT_SECONDS))
pytest_status=0
suite_statuses=()
junit_files=()
: >"$PYTEST_LOG"
for selector in "${TESTS[@]}"; do
	suite=${selector%/}
	suite=${suite##*/}
	suite_junit=$OUTPUT_DIR/junit-$suite.xml
	suite_log=$OUTPUT_DIR/pytest-$suite.log
	junit_files+=("$suite_junit")
	remaining=$((deadline - $(date +%s)))
	if [ "$remaining" -le 0 ]; then
		suite_status=124
		printf 'preflight timeout exhausted before suite: %s\n' "$selector" | tee "$suite_log" | tee -a "$PYTEST_LOG"
	else
		printf '\n===== preflight suite: %s =====\n' "$selector" | tee -a "$PYTEST_LOG"
		set +e
		(
			cd "$SYSTEM_INTEGRATION_DIR"
			timeout --signal=TERM --kill-after=30 "${remaining}s" \
				poetry run pytest \
				"$selector" \
				--ignore="$TIMING_BENCHMARK" \
				--provider="$PROVIDER" \
				"${NODE_CAPABILITY_ARGS[@]}" \
				--run-all-node-capability-tests \
				--monitor \
				--rss-ceiling-mb "$RSS_CEILING_MB" \
				--host-free-floor-mb "$HOST_FREE_FLOOR_MB" \
				-v --tb=short --instafail --maxfail=20 \
				-n 1 --dist=loadgroup --timeout=1200 \
				--junitxml="$suite_junit"
		) 2>&1 | tee "$suite_log" | tee -a "$PYTEST_LOG"
		suite_status=${PIPESTATUS[0]}
		set -e
	fi
	suite_statuses+=("$suite:$suite_status")
	if [ "$suite_status" -ne 0 ]; then
		pytest_status=1
	fi
done
elapsed=$(( $(date +%s) - started ))

set +e
python3 - "$JUNIT_XML" "$collected_tests" "${junit_files[@]}" >"$REPORT" <<'PY'
import pathlib
import sys
import xml.etree.ElementTree as ET

output_path = pathlib.Path(sys.argv[1])
expected_tests = int(sys.argv[2])
input_paths = [pathlib.Path(value) for value in sys.argv[3:]]
combined = ET.Element("testsuites")
missing_reports = 0
for path in input_paths:
    if not path.is_file():
        missing_reports += 1
        continue
    try:
        root = ET.parse(path).getroot()
    except ET.ParseError:
        missing_reports += 1
        continue
    if root.tag == "testsuite":
        combined.append(root)
    else:
        for suite in root.findall("testsuite"):
            combined.append(suite)
ET.ElementTree(combined).write(output_path, encoding="utf-8", xml_declaration=True)
cases = combined.findall(".//testcase")
tests = len(cases)
failures = sum(case.find("failure") is not None for case in cases)
errors = sum(case.find("error") is not None for case in cases) + missing_reports
skipped = sum(case.find("skipped") is not None for case in cases)
print(
    f"tests={tests} collected={expected_tests} failures={failures} "
    f"errors={errors} skipped={skipped}"
)
raise SystemExit(
    0
    if tests == expected_tests and failures == 0 and errors == 0 and skipped == 0
    else 1
)
PY
report_status=$?
set -e
cat "$REPORT"
printf 'provider=%s suite_roots=%s elapsed_seconds=%s pytest_status=%s collection_status=%s suite_statuses=%s\n' \
	"$PROVIDER" "${#TESTS[@]}" "$elapsed" "$pytest_status" "$collection_status" "${suite_statuses[*]}" >>"$REPORT"

result=passed
if [ "$pytest_status" -ne 0 ] || [ "$report_status" -ne 0 ]; then
	result=failed
fi
printf '%s\n' "$result" >"$OUTPUT_DIR/result"
# On failure, keep the per-node shard logs. The pytest log carries the
# scanner's forbidden-line excerpts, but diagnosing a consensus failure
# needs the surrounding node context (justification maps, floor traces,
# verdict streams). The soak job's always() artifact upload ships
# $OUTPUT_DIR wholesale, and a passed preflight deletes log-archive right
# after this script returns — so failure is the only moment to save them.
LOG_ARCHIVE=$SYSTEM_INTEGRATION_DIR/integration-tests/log-archive
if [ "$result" != passed ] && [ -d "$LOG_ARCHIVE" ]; then
	cp -R "$LOG_ARCHIVE" "$OUTPUT_DIR/log-archive"
fi
printf '## Integration preflight\n\n- Result: `%s`\n- Provider: `%s`\n- Suite roots: `%s`\n- Collected tests: `%s`\n- Elapsed seconds: `%s`\n- Report: `%s`\n' \
	"$result" "$PROVIDER" "${#TESTS[@]}" "$collected_tests" "$elapsed" "$(head -1 "$REPORT")" >"$OUTPUT_DIR/summary.md"
[ "$result" = passed ]
