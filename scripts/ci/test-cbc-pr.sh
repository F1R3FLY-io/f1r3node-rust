#!/usr/bin/env bash
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd -P)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
tmp=$(cd "$tmp" && pwd -P)
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE
git init -q "$tmp/repo"
cd "$tmp/repo"
git config user.name Fixture
git config user.email fixture@example.invalid
git config commit.gpgSign false
git config core.hooksPath /dev/null
mkdir -p scripts/ci src
cp "$root"/scripts/{cbc.sh,cbc-runtime.lock.json} scripts/
cp "$root/scripts/ci/install-cbc-runtime.sh" scripts/ci/
cbc=scripts/cbc.sh
snapshot() {
    git add -A
    git commit -qm "$1"
}
expect() {
    local result=$1 pattern=$2 name=$3 code=0
    bash "$root/scripts/ci/check-cbc-pr.sh" "$target" >"$tmp/log" 2>&1 || code=$?
    if [[ $code != "$result" ]] || ! grep -Fq "$pattern" "$tmp/log"; then
        printf 'FAIL: %s (exit %s)\n' "$name" "$code" >&2
        cat "$tmp/log" >&2
        exit 1
    fi
    echo "PASS: $name"
}
record() {
    jq -n --arg path "$path" --arg status "$1" '{
        artifact:{path:$path,commit:"fixture"},claim:"fixture",adapter:"fixture",
        verified_at:"2026-12-31T00:00:00Z",status:$status,evidence:{ref:"report.json"}
    }' | bash "$cbc" record "$path" "$ledger" claim.md '' "${2:-}" >/dev/null
}

echo '*.rs cbc=mandatory cbc-evidence=docs/fixtures' >src/.gitattributes
echo old >src/debt.rs
echo old >src/plain
echo old >src/renamed.txt
snapshot baseline
base=$(git rev-parse HEAD)
echo advanced >src/debt.rs
snapshot advanced
target=$(git rev-parse HEAD)
git checkout -q --detach "$base"
echo other >readme
snapshot unrelated
expect 0 'no changed mandatory' 'target-only changes and historical debt are excluded'
echo 'plain cbc=mandatory' >>src/.gitattributes
snapshot policy
expect 1 'src/plain' 'new mandatory scope on an unchanged path'
git checkout -q --detach "$base"
mv src/renamed.txt src/renamed.rs
snapshot rename
expect 1 'src/renamed.rs' 'rename into mandatory scope'
git checkout -q --detach "$base"
path='src/new file.rs'
echo current >"$path"
echo claim >claim.md
echo report >report.json
snapshot added
expect 1 'src/new' 'missing ledger'
ledger=$(bash "$cbc" attributes evidence-path "$path")
[[ $ledger == docs/fixtures/* ]]
bash "$cbc" claim-set "$path" --claim-id FIRST --claim-id SECOND >/dev/null
record discharged FIRST
record pending SECOND
snapshot pending
expect 1 '[SECOND] pending' 'one pending claim blocks the artifact'
record discharged SECOND
snapshot discharged
valid=$(git rev-parse HEAD)
expect 0 '[SECOND] discharged' 'all named claims are current'
for input in "$path" claim.md report.json; do
    echo changed >>"$input"
    snapshot stale
    expect 1 'could not verify current' "stale $input"
    git checkout -q --detach "$valid"
done

git checkout -q --detach "$base"
path=src/signed.rs
echo current >"$path"
echo claim >claim.md
echo report >report.json
echo 'signed.rs cbc-acceptance=required' >>src/.gitattributes
ledger=$(bash "$cbc" attributes evidence-path "$path")
record discharged
snapshot unsigned
expect 1 acceptance_required 'signature is required'
ssh-keygen -q -t ed25519 -N '' -f "$tmp/key"
printf 'fixture %s\n' "$(cat "$tmp/key.pub")" >"$tmp/signers"
git config cbc.acceptanceAllowedSigners "$tmp/signers"
bash "$cbc" acceptance-payload "$path" |
    jq '.accepted_by="fixture" | .approved_at="2026-12-31T00:00:00Z" | .approval_ref="fixture"' >"$tmp/approval"
ssh-keygen -Y sign -f "$tmp/key" -n cbc-acceptance "$tmp/approval" >/dev/null 2>&1
bash "$cbc" accept "$path" --approval "$tmp/approval" --signature "$tmp/approval.sig" >/dev/null
snapshot signed
expect 0 discharged 'trusted signature'
signed=$(git rev-parse HEAD)
awk '
    /^      - name: Require current discharge for changed mandatory artifacts$/ { step=1; next }
    step && /^        run: \|$/ { body=1; next }
    body && /^          / { sub(/^          /, ""); print; next }
    body { exit }
' "$root/.github/workflows/ci.yml" >"$tmp/step.sh"
git checkout -q --detach "$signed^"
runtime=$(bash scripts/ci/install-cbc-runtime.sh --check)
CBC_RUNTIME_CACHE=$(cd "$runtime/../../.." && pwd -P) \
PR_HEAD="$signed" PR_BASE="$target" GITHUB_WORKSPACE="$root" RUNNER_TEMP="$tmp" \
    bash -euo pipefail "$tmp/step.sh" >"$tmp/log"
grep -Fq 'src/signed.rs [artifact] discharged' "$tmp/log"
echo 'PASS: workflow checks the specified head with the configured trust'
git checkout -q --detach "$signed"
ssh-keygen -q -t ed25519 -N '' -f "$tmp/other"
printf 'fixture %s\n' "$(cat "$tmp/other.pub")" >"$tmp/signers"
expect 1 acceptance_required 'signature from a different key'

git checkout -q --detach "$base"
echo waiver >src/waived.rs
bash "$cbc" waive src/waived.rs --reason 'fixture scope' >/dev/null
snapshot waived
expect 1 'unsigned waiver differs' 'a PR cannot authorize its own unsigned waiver'
echo 'waived.rs !cbc' >>src/.gitattributes
snapshot exempt
target=$(git rev-parse HEAD)
echo 'waived.rs cbc=mandatory cbc-acceptance=required' >>src/.gitattributes
snapshot required
expect 1 acceptance_required 'an existing waiver cannot bypass required acceptance'
git checkout -q --detach "$target"
echo 'waived.rs cbc=mandatory' >>src/.gitattributes
snapshot mandatory
expect 0 waived 'a current waiver covers identical bytes'
echo changed >>src/waived.rs
snapshot expired
expect 1 'could not verify current' 'waiver for different source bytes'
