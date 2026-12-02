#!/usr/bin/env bash
set -euo pipefail
ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
GATE="$ROOT/scripts/ci/check-formal-gate.sh"
mkdir -p "$WORK/bin" "$WORK/repo/.github/workflows" "$WORK/repo/scripts/ci"
cp "$ROOT/.github/workflows/slashing-tests.yml" "$WORK/repo/.github/workflows/"
cp "$ROOT/.github/workflows/casper-merge-accounting.yml" "$WORK/repo/.github/workflows/"
cp "$GATE" "$ROOT/scripts/ci/test-check-formal-gate.sh" "$WORK/repo/scripts/ci/"
printf 'fixture\n' > "$WORK/repo/Cargo.toml"
cp "$WORK/repo/.github/workflows/slashing-tests.yml" "$WORK/workflow.yml"
cat > "$WORK/bin/git" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
case "$1" in
    rev-parse) printf '%s\n' "$TEST_HEAD" ;;
    diff) exit "${TEST_DIRTY:-0}" ;;
    show) [[ "${TEST_GIT_FAILURE:-}" != show ]] || exit 2; cat "$TEST_WORKFLOW" ;;
    ls-files)
        case "${2:-}" in
            --others) [[ "${TEST_GIT_FAILURE:-}" != untracked ]] || exit 2; printf '%s' "${TEST_UNTRACKED:-}" ;;
            --error-unmatch) test -f scripts/ci/check-formal-gate.sh && test -f scripts/ci/test-check-formal-gate.sh ;;
            *)
                if [[ "${TEST_GIT_FAILURE:-}" == inventory ]]; then printf '%s\n' Cargo.toml; exit 2; fi
                [[ " $* " == *' .github/workflows/casper-merge-accounting.yml '* ]] || exit 2
                printf '%s\n' .github/workflows/slashing-tests.yml .github/workflows/casper-merge-accounting.yml scripts/ci/check-formal-gate.sh scripts/ci/test-check-formal-gate.sh Cargo.toml
                [[ -z "${TEST_INVENTORY_EXTRA:-}" ]] || cat "$TEST_INVENTORY_EXTRA" ;;
        esac ;;
    *) exit 2 ;;
esac
SH
chmod +x "$WORK/bin/git"
export PATH="$WORK/bin:$PATH"
export GITHUB_SHA=1111111111111111111111111111111111111111
export GITHUB_WORKFLOW_SHA=$GITHUB_SHA TEST_HEAD=$GITHUB_SHA
export GITHUB_REPOSITORY=F1R3FLY-io/f1r3node-rust
export GITHUB_WORKFLOW_REF=F1R3FLY-io/f1r3node-rust/.github/workflows/slashing-tests.yml@refs/pull/1/merge
export GITHUB_RUN_ID=123 GITHUB_RUN_ATTEMPT=1 GITHUB_EVENT_NAME=pull_request
export FORMAL_TLA_RESULT=success FORMAL_ROCQ_RESULT=success TEST_WORKFLOW="$WORK/workflow.yml"
cd "$WORK/repo"
count=0
reject() {
    local code
    set +e
    "$@" > "$WORK/rejected.txt" 2>&1
    code=$?
    set -e
    [[ "$code" == 1 ]] || { printf 'Expected exit 1, observed %s\n' "$code" >&2; cat "$WORK/rejected.txt" >&2; exit 1; }
    count=$((count+1))
}
bash "$GATE" status
for state in failure cancelled skipped neutral timed_out action_required stale ''; do
    reject env FORMAL_TLA_RESULT="$state" bash "$GATE" status
    reject env FORMAL_ROCQ_RESULT="$state" bash "$GATE" status
done
for job in tla-model-check rocq-build; do
    bash "$GATE" record "$job" "receipts/$job"
    bash "$GATE" complete "$job" "receipts/$job"
done
bash "$GATE" verify receipts
# A large formal tree gives a source inventory larger than the 128 KiB that
# Linux allows for one argument. Recording it must still succeed.
large_dir=formal/a-large-formal-tree-with-long-model-names-to-exceed-the-single-argument-limit-of-linux
mkdir -p "$large_dir"
for index in $(seq 1 700); do
    path=$(printf '%s/model-%04d-with-a-long-name-for-the-source-inventory.cfg' "$large_dir" "$index")
    printf '%s\n' "$index" > "$path"
    printf '%s\n' "$path"
done > "$WORK/large-inventory.txt"
TEST_INVENTORY_EXTRA="$WORK/large-inventory.txt" bash "$GATE" record tla-model-check large-record
jq -e '.sources | length == 705' large-record/inputs.json > /dev/null
[[ $(jq -c '.sources' large-record/inputs.json | wc -c) -gt 131072 ]]
rm -rf formal large-record
reject env GITHUB_RUN_ATTEMPT=2 bash "$GATE" verify receipts
reject env GITHUB_RUN_ID=124 bash "$GATE" verify receipts
reject env GITHUB_EVENT_NAME=push bash "$GATE" verify receipts
reject env GITHUB_WORKFLOW_SHA=2222222222222222222222222222222222222222 bash "$GATE" verify receipts
reject env GITHUB_SHA=2222222222222222222222222222222222222222 bash "$GATE" verify receipts
reject env GITHUB_SHA=bad bash "$GATE" verify receipts
reject env GITHUB_RUN_ID=0 bash "$GATE" verify receipts
reject env GITHUB_REPOSITORY=other/repository bash "$GATE" verify receipts
reject env GITHUB_WORKFLOW_REF=other/workflow bash "$GATE" verify receipts
reject env TEST_DIRTY=1 bash "$GATE" verify receipts
reject env TEST_UNTRACKED=extra-input bash "$GATE" verify receipts
for failure in show untracked inventory; do
    reject env TEST_GIT_FAILURE="$failure" bash "$GATE" verify receipts
done
reject env FORMAL_TLA_RESULT=skipped bash "$GATE" verify receipts
reject bash "$GATE" record unknown-job new-record
cp receipts/tla-model-check/receipt.json "$WORK/valid.json"
for mutation in '.result = "pending"' '.job = "rocq-build"' '.sources = []' '.sources[0].sha256 = "wrong"' '.sources += [.sources[0]]' '.repository = "other/repository"'; do
    jq -S "$mutation" "$WORK/valid.json" > receipts/tla-model-check/receipt.json
    reject bash "$GATE" verify receipts
done
printf '{"result":"failure",' > receipts/tla-model-check/receipt.json
reject bash "$GATE" verify receipts
awk 'NR == 1 {print; print "  \"result\": \"failure\","; next} {print}' "$WORK/valid.json" > receipts/tla-model-check/receipt.json
reject bash "$GATE" verify receipts
dd if=/dev/zero of=receipts/tla-model-check/receipt.json bs=1048577 count=1 2>/dev/null
reject bash "$GATE" verify receipts
cp "$WORK/valid.json" receipts/tla-model-check/receipt.json
printf '\000' >> receipts/tla-model-check/receipt.json
reject bash "$GATE" verify receipts
rm receipts/tla-model-check/receipt.json
reject bash "$GATE" verify receipts
ln -s "$WORK/valid.json" receipts/tla-model-check/receipt.json
reject bash "$GATE" verify receipts
rm receipts/tla-model-check/receipt.json
cp "$WORK/valid.json" receipts/tla-model-check/receipt.json
bash "$GATE" record tla-model-check drift
printf 'changed\n' >> Cargo.toml
reject bash "$GATE" complete tla-model-check drift
reject bash "$GATE" verify receipts
printf 'fixture\n' > Cargo.toml
printf 'wrong workflow\n' > "$WORK/workflow.yml"
reject bash "$GATE" verify receipts
cp .github/workflows/slashing-tests.yml "$WORK/workflow.yml"
bash "$GATE" verify receipts
printf '\n' >> .github/workflows/casper-merge-accounting.yml
reject bash "$GATE" verify receipts
cp "$ROOT/.github/workflows/casper-merge-accounting.yml" .github/workflows/casper-merge-accounting.yml
bash "$GATE" verify receipts
awk '/^  formal-verification-gate:/{active=1;next} active && /^  [a-zA-Z0-9_-]+:/{exit} active{print}' .github/workflows/slashing-tests.yml > "$WORK/job.yml"
grep -Fxq '    if: always()' "$WORK/job.yml"
grep -Fxq '    needs: [tla-model-check, rocq-build]' "$WORK/job.yml"
grep -Fq 'needs.tla-model-check.result' "$WORK/job.yml"
grep -Fq 'needs.rocq-build.result' "$WORK/job.yml"
grep -Fq 'check-formal-gate.sh status' "$WORK/job.yml"
grep -Fq 'check-formal-gate.sh verify target/formal-receipts' "$WORK/job.yml"
! grep -Eq 'continue-on-error|pull_request_target' .github/workflows/slashing-tests.yml
for kind in tla rocq; do
    [[ $(grep -Fc "name: formal-provenance-$kind-\${{ github.run_id }}-\${{ github.run_attempt }}" .github/workflows/slashing-tests.yml) == 2 ]]
done
cat > "$WORK/bin/java" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
[[ "$*" == -version ]]
exit "${TEST_JAVA_FAILURE:-0}"
SH
cat > "$WORK/bin/curl" <<'SH'
#!/usr/bin/env bash
set -euo pipefail
[[ "$*" == "--fail --silent --show-error --location --proto =https --proto-redir =https --connect-timeout 10 --max-time 60 --retry 2 --retry-max-time 120 $TLA_TOOLS_URL -o $TEST_TLC_TARGET" ]]
printf 'download\n' >> "$HOME/downloads"
[[ "${TEST_DOWNLOAD_FAILURE:-0}" == 0 ]] || exit 1
printf '%s' "${TEST_TLC_BYTES:-fixture}" > "$TEST_TLC_TARGET"
SH
chmod +x "$WORK/bin/java" "$WORK/bin/curl"
export TLA_TOOLS_URL=https://example.invalid/tla2tools.jar
export TLA_TOOLS_SHA256
TLA_TOOLS_SHA256=$(printf fixture | sha256sum | awk '{print $1}')
export JAVA_HOME_21_X64="$WORK" GITHUB_PATH="$WORK/github-path"
for workflow in slashing-tests casper-merge-accounting; do
    export HOME="$WORK/$workflow-home" RUNNER_TEMP="$WORK/$workflow-runner"
    export GITHUB_PATH="$WORK/$workflow-github-path"
    mkdir "$HOME" "$RUNNER_TEMP"
    if [[ "$workflow" == slashing-tests ]]; then
        step='Prepare Java and TLC'
        export TEST_TLC_TARGET="$HOME/.tla/tla2tools.jar"
    else
        step='Install the verifier'
        export TEST_TLC_TARGET="$RUNNER_TEMP/casper-merge-accounting-tools/tla2tools.jar"
    fi
    awk -v step="$step" '
        $0 == "      - name: " step { active=1; next }
        active && /^      - / { exit }
        active { print }
    ' ".github/workflows/$workflow.yml" > "$WORK/setup-step.yml"
    grep -Fxq '        timeout-minutes: 3' "$WORK/setup-step.yml"
    grep -Fq 'https://github.com/tlaplus/tlaplus/releases/download/v1.7.4/tla2tools.jar' "$WORK/setup-step.yml"
    grep -Fq '936a262061c914694dfd669a543be24573c45d5aa0ff20a8b96b23d01e050e88' "$WORK/setup-step.yml"
    ! grep -Eq 'apt-get|sudo|wget|continue-on-error' "$WORK/setup-step.yml"
    awk '
        /^        run: \|$/ { active=1; next }
        active { sub(/^          /, ""); print }
    ' "$WORK/setup-step.yml" > "$WORK/setup-tlc.sh"
    [[ -s "$WORK/setup-tlc.sh" ]]
    reject env -u JAVA_HOME_21_X64 bash -euo pipefail "$WORK/setup-tlc.sh"
    [[ ! -e "$HOME/downloads" && ! -e "$TEST_TLC_TARGET" && ! -e "$GITHUB_PATH" ]]
    reject env TEST_JAVA_FAILURE=1 bash -euo pipefail "$WORK/setup-tlc.sh"
    [[ ! -e "$HOME/downloads" && ! -e "$TEST_TLC_TARGET" ]]
    reject env TEST_DOWNLOAD_FAILURE=1 bash -euo pipefail "$WORK/setup-tlc.sh"
    [[ ! -e "$TEST_TLC_TARGET" ]]
    reject env TEST_TLC_BYTES=altered bash -euo pipefail "$WORK/setup-tlc.sh"
    bash -euo pipefail "$WORK/setup-tlc.sh"
    [[ "$(< "$TEST_TLC_TARGET")" == fixture ]]
    grep -Fxq "$JAVA_HOME_21_X64/bin" "$GITHUB_PATH"
    printf '%s TLC setup: bounded download and failure controls passed.\n' "$workflow"
done
printf 'Formal gate: positive round trips, workflow wiring, and %s exact-exit refusal controls passed.\n' "$count"
