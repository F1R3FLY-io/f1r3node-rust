#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TOOL="$ROOT/.github/scripts/tag-ca-release.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

fail() {
	printf 'FAIL: %s\n' "$*" >&2
	exit 1
}

SHA=1111111111111111111111111111111111111111
TAG_OBJECT=2222222222222222222222222222222222222222

mkdir -p "$TMP/bin"
cat >"$TMP/bin/gh" <<'FAKE'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$GH_LOG"
filter=""
args=("$@")
for ((i = 0; i < ${#args[@]}; i++)); do
	[ "${args[i]}" = --jq ] && filter="${args[i + 1]}"
done
emit() {
	if [ -n "$filter" ]; then jq -r "$filter" <<<"$1"; else printf '%s\n' "$1"; fi
}
case "$2" in
	*/actions/runs/50)
		jq -n --arg branch "${CONTROL_BRANCH:-master}" --arg state "${CONCLUSION:-success}" --argjson number "${RUN_NUMBER:-506}" '{
			head_repository:{full_name:"example/repo"},head_branch:$branch,event:"workflow_dispatch",
			path:".github/workflows/merge-recovery-soak.yml",display_title:"Merge Recovery Soak [ca-release]",
			run_attempt:1,status:"completed",conclusion:$state,run_number:$number}' ;;
	*/contents/node/Cargo.toml\?ref="$FAKE_SHA")
		printf '[package]\nversion = "%s"\n[dependencies]\nversion = "ignored"\n' "${NODE_VERSION:-0.4.46}" ;;
	*/git/ref/heads/ca-release)
		if grep -q '/git/tags -f' "$GH_LOG"; then FAKE_SHA="${MOVED_SHA:-$FAKE_SHA}"; fi
		emit "{\"object\": {\"sha\": \"$FAKE_SHA\"}}" ;;
	*/git/ref/tags/*) [ "${FAKE_TAG_EXISTS:-0}" = 1 ] || exit 1; emit "{\"object\":{\"type\":\"tag\",\"sha\":\"$FAKE_TAG_OBJECT\"}}" ;;
	*/git/tags/*) emit "{\"object\":{\"type\":\"commit\",\"sha\":\"${EXISTING_SHA:-$FAKE_SHA}\"}}" ;;
	*/commits/*/statuses\?per_page=100) printf '%s\n' "${FAKE_STATUS:-[]}" ;;
	*/git/tags) emit "{\"sha\": \"$FAKE_TAG_OBJECT\"}" ;;
	*/git/refs) emit '{}' ;;
	*) printf 'unexpected gh invocation: %s\n' "$*" >&2; exit 1 ;;
esac
FAKE
chmod +x "$TMP/bin/gh"

# run VERSION: sets status, out, and gh.log.
run() {
	: >"$TMP/gh.log"
	set +e
	out="$(PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" CA_TAG_REPOSITORY=example/repo FAKE_SHA="$SHA" \
		FAKE_TAG_OBJECT="$TAG_OBJECT" bash "$TOOL" "$1" 2>&1)"
	status=$?
	set -e
}

status_json() {
	jq -n --arg state "$1" --arg context "$2" '[{context: $context, state: $state}]'
}

for version in '' 0.5 v0.5.0 0.5.0-beta.1 '0.5.0; rm' 0.5.0-rc.; do
	run "$version"
	[ "$status" -eq 2 ] || fail "the version '$version' was accepted: $out"
	[[ ! -s "$TMP/gh.log" ]] || fail "the version '$version' still called gh: $(cat "$TMP/gh.log")"
done

run 0.5.0-rc.1
[ "$status" -eq 1 ] || fail "a commit without a soak gate status was tagged: $out"
[[ "$out" == *'no successful "Soak Gate (60h)" status (state: none)'* ]] || fail "a missing soak gate was not reported: $out"

FAKE_STATUS="$(status_json failure 'Soak Gate (60h)')" run 0.5.0-rc.1
[ "$status" -eq 1 ] || fail "a failed soak gate was tagged: $out"
[[ "$out" == *"(state: failure)"* ]] || fail "a failed soak gate was not reported: $out"

FAKE_STATUS="$(status_json success 'Soak Gate (22h)')" run 0.5.0-rc.1
[ "$status" -eq 1 ] || fail "a 22-hour soak gate counted as the 60-hour gate: $out"

export FAKE_STATUS
FAKE_STATUS="$(status_json success 'Soak Gate (60h)')"
FAKE_TAG_EXISTS=1 run 0.5.0-rc.1
[ "$status" -eq 1 ] || fail "an existing tag was moved: $out"
[[ "$out" == *"ca-v0.5.0-rc.1 already exists"* ]] || fail "an existing tag was not reported: $out"
if grep -q 'git/tags\|git/refs' "$TMP/gh.log"; then
	fail "an existing tag still created a tag object or a reference: $(cat "$TMP/gh.log")"
fi

run 0.5.0-rc.1
[ "$status" -eq 0 ] || fail "a soaked commit was not tagged: $out"
[[ "$out" == *"Created ca-v0.5.0-rc.1 at ca-release 111111111."* ]] || fail "the tag was not reported: $out"
grep -q "^api repos/example/repo/git/tags -f tag=ca-v0.5.0-rc.1 -f object=$SHA -f type=commit " "$TMP/gh.log" ||
	fail "the annotated tag object was not created at the ca-release head: $(cat "$TMP/gh.log")"
grep -Fxq "api repos/example/repo/git/refs -f ref=refs/tags/ca-v0.5.0-rc.1 -f sha=$TAG_OBJECT" "$TMP/gh.log" ||
	fail "the tag reference does not point to the tag object: $(cat "$TMP/gh.log")"

run 1.0.0
[ "$status" -eq 0 ] || fail "a release version without -rc was refused: $out"

export SOAK_RUN_ID=50 SOAK_ATTEMPT=1 CA_TAG_WRITE_TOKEN=test
url=https://github.com/example/repo/actions/runs/50/attempts/1
FAKE_STATUS="$(jq --arg url "$url" '.[0] += {target_url:$url,creator:{login:"github-actions[bot]"}}' <<<"$FAKE_STATUS")"
reject_auto() {
	run --auto
	if [[ "$status" == 0 ]] || grep -q '/git/refs' "$TMP/gh.log"; then fail "Unexpected approval for $1"; fi
}
FAKE_STATUS="$(jq '.[0].creator.login="other"' <<<"$FAKE_STATUS")" reject_auto creator
FAKE_STATUS="$(jq '[.[0]+{state:"pending"}] + .' <<<"$FAKE_STATUS")" reject_auto superseded
SOAK_RUN_ID=51 reject_auto run
SOAK_ATTEMPT=2 reject_auto attempt
CONTROL_BRANCH=dev reject_auto branch
CONCLUSION=failure reject_auto failure
NODE_VERSION=invalid reject_auto version
MOVED_SHA="$TAG_OBJECT" reject_auto moved
FAKE_TAG_EXISTS=1 EXISTING_SHA="$TAG_OBJECT" reject_auto conflict
FAKE_TAG_EXISTS=1 run --auto
if [[ "$status" != 0 ]] || grep -q '/git/refs' "$TMP/gh.log"; then fail 'A repeated automatic run must be a no-op'; fi
run --auto
if [[ "$status" != 0 ]] || ! grep -q 'ref=refs/tags/ca-v0.4.46-rc.506 ' "$TMP/gh.log"; then fail "Automatic tag failed: $out"; fi
export GITHUB_REF=refs/tags/ca-v0.4.46-rc.506 GITHUB_SHA="$SHA"
run --verify
if [[ "$status" != 0 ]] || grep -q '/git/refs' "$TMP/gh.log"; then fail 'Publication needs a read-only gate check'; fi
GITHUB_SHA="$TAG_OBJECT" run --verify
[[ "$status" != 0 ]] || fail 'Stale tag accepted for publication'
RUN_NUMBER=507 run --verify
[[ "$status" != 0 ]] || fail 'A superseded RC on the same head was accepted'
for ref in refs/tags/ca-v0.4.45-rc.506 refs/tags/ca-v0.4.46-rc.0506 refs/heads/ca-v0.4.46-rc.506; do
	GITHUB_REF="$ref" run --verify
	[[ "$status" != 0 ]] || fail "Unexpected publication for $ref"
done
GITHUB_REF=refs/tags/ca-v0.5.0 run --verify
[[ "$status" == 0 ]] || fail 'Manual version tag rejected'

printf 'PASS: just ca-tag accepts only MAJOR.MINOR.PATCH[-rc.N], tags the ca-release head as an annotated ca-v<version> tag only after a successful Soak Gate (60h) status, and never moves an existing tag.\n'
