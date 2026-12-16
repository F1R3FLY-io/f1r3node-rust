#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
TOOL="$ROOT/.github/scripts/open-backmerge-pr.sh"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

fail() {
	printf 'FAIL: %s\n' "$*" >&2
	exit 1
}

git_quiet() {
	git -c user.name=Test -c user.email=test@example.com -c commit.gpgsign=false "$@" >/dev/null 2>&1
}

git init --quiet --bare "$TMP/remote.git"
git_quiet clone --quiet "$TMP/remote.git" "$TMP/seed"
git_quiet -C "$TMP/seed" commit --allow-empty -m base
git_quiet -C "$TMP/seed" push --quiet origin HEAD:refs/heads/master HEAD:refs/heads/dev
git_quiet clone --quiet "$TMP/remote.git" "$TMP/work"

mkdir -p "$TMP/bin"
cat >"$TMP/bin/gh" <<'SH'
#!/usr/bin/env bash
printf '%s\n' "$*" >>"$GH_LOG"
if [[ "$2" == */git/ref/heads/ci/pending-dev/* ]]; then path="${2%/*}"; echo "${path##*/}"; exit 0; fi
if [ "$1 $2" = "api user" ]; then echo test-user; exit 0; fi
if [[ "$*" == "pr list "*"--state all"* ]]; then echo "${GH_STATE-OPEN}"; exit "${GH_FAIL_STATE:-0}"; fi
if [[ "$1 $2" = "pr list" && -n "${GH_SYNC_HEAD:-}" ]]; then
	jq -n -r --arg head "$GH_SYNC_HEAD" "[{headRefName:\$head}] | ${!#}"
	exit $?
fi
if [ "$1 $2" = "pr list" ]; then printf '%s\n' "${GH_OPEN_BACKMERGE:-}"; exit "${GH_FAIL_PR_LIST:-0}"; fi
if [ "${GH_FAIL_REF:-0}" = 1 ] && [ "$1" = api ] && [ "$2" != -X ]; then exit 1; fi
if [ "${GH_FAIL_PR_CREATE:-0}" = 1 ] && [ "$1 $2" = "pr create" ]; then exit 1; fi
if [ "$1 $2" = "pr create" ]; then printf '%s\n' "${GH_PR_URL-https://github.com/example/repo/pull/42}"; fi
if [ "${GH_FAIL_PR_COMMENT:-0}" = 1 ] && [ "$1 $2" = "pr comment" ]; then exit 1; fi
SH
chmod +x "$TMP/bin/gh"

run_tool() {
	(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" BACKMERGE_REPOSITORY=example/repo \
		BACKMERGE_TIMESTAMP="$1" bash "$TOOL")
}

: >"$TMP/gh.log"
out="$(run_tool 20261016-1600)"
[[ "$out" == *"Nothing to back-merge"* ]] || fail "master equal to dev did not report nothing to back-merge: $out"
[[ ! -s "$TMP/gh.log" ]] || fail "master equal to dev still called gh: $(cat "$TMP/gh.log")"

git_quiet -C "$TMP/seed" commit --allow-empty -m feature
git_quiet -C "$TMP/seed" push --quiet origin HEAD:refs/heads/dev

: >"$TMP/gh.log"
out="$(run_tool 20261016-1601)"
[[ "$out" == *"Nothing to back-merge"* ]] || fail "dev ahead of master did not report nothing to back-merge: $out"
[[ ! -s "$TMP/gh.log" ]] || fail "dev ahead of master still called gh: $(cat "$TMP/gh.log")"

git_quiet -C "$TMP/seed" checkout --quiet -b hotfix origin/master
git_quiet -C "$TMP/seed" commit --allow-empty -m hotfix
git_quiet -C "$TMP/seed" push --quiet origin HEAD:refs/heads/master
master_sha="$(git -C "$TMP/seed" rev-parse HEAD)"
branch="backmerge/master-${master_sha:0:12}"

: >"$TMP/gh.log"
out="$(run_tool 20261016-1602)"
[[ "$out" == *"Created $branch at ${master_sha:0:9}"* ]] || fail "the backmerge branch was not reported: $out"
grep -Fxq "api repos/example/repo/git/refs -f ref=refs/heads/$branch -f sha=$master_sha" "$TMP/gh.log" ||
	fail "the backmerge branch was not created at the master commit: $(cat "$TMP/gh.log")"
grep -q "^pr create --repo example/repo --base dev --head $branch --title Back-merge master into dev (20261016-1602) " "$TMP/gh.log" ||
	fail "the pull request was not opened from the backmerge branch to dev: $(cat "$TMP/gh.log")"
grep -Fq '@Mergifyio queue' "$TMP/gh.log" || fail 'the manual back-merge does not explain the explicit merge request'
grep -Fxq "pr comment https://github.com/example/repo/pull/42 --body @Mergifyio update" "$TMP/gh.log" ||
	fail "the back-merge did not ask Mergify to update the pull request it opened: $(cat "$TMP/gh.log")"
[[ "$out" == *"Asked Mergify to merge dev into $branch."* ]] ||
	fail "the Mergify update request was not reported: $out"
if grep -q -- '--head master' "$TMP/gh.log"; then
	fail "the pull request used master as its head branch"
fi
grep -Fq 'created by `just backmerge`.' "$TMP/gh.log" ||
	fail "the just backmerge body changed: $(cat "$TMP/gh.log")"
if grep -q 'A different member' "$TMP/gh.log"; then
	fail "the just backmerge body asked for a different approver"
fi

: >"$TMP/gh.log"
(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" BACKMERGE_REPOSITORY=example/repo \
	BACKMERGE_TIMESTAMP=20261016-1607 BACKMERGE_TRIGGERED_BY=octo-cat bash "$TOOL") >/dev/null
grep -Fq 'created by the Promote and Back-merge workflow for @octo-cat.' "$TMP/gh.log" ||
	fail "the workflow body does not name the user who started it: $(cat "$TMP/gh.log")"
grep -Fxq '@octo-cat started this back-merge. A different member of @F1R3FLY-io/ci-maintainers approves it.' "$TMP/gh.log" ||
	fail "the workflow body does not ask a different maintainer to approve: $(cat "$TMP/gh.log")"

: >"$TMP/gh.log"
if ! out="$(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" GH_FAIL_PR_COMMENT=1 BACKMERGE_REPOSITORY=example/repo \
	BACKMERGE_TIMESTAMP=20261016-1609 bash "$TOOL" 2>"$TMP/err")"; then
	fail "a failed Mergify update request failed the command: $(cat "$TMP/err")"
fi
grep -Fq "WARNING: Mergify was not asked to update $branch." "$TMP/err" ||
	fail "a failed Mergify update request was not reported: $(cat "$TMP/err")"

# GitHub logins have at most 39 characters.
for login in 'x; rm' octo- -octo a--b "$(printf 'a%.0s' {1..40})"; do
	: >"$TMP/gh.log"
	# A missing remote makes git fetch fail. The login error must come first.
	if (cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" BACKMERGE_REPOSITORY=example/repo \
		BACKMERGE_REMOTE=no-such-remote BACKMERGE_TIMESTAMP=20261016-1608 BACKMERGE_TRIGGERED_BY="$login" \
		bash "$TOOL") >/dev/null 2>"$TMP/err"; then
		fail "the invalid login '$login' did not fail the command"
	fi
	grep -q 'BACKMERGE_TRIGGERED_BY is not a GitHub login' "$TMP/err" ||
		fail "the invalid login '$login' was not rejected before git fetch: $(cat "$TMP/err")"
	[[ ! -s "$TMP/gh.log" ]] || fail "the invalid login '$login' still called gh: $(cat "$TMP/gh.log")"
done

: >"$TMP/gh.log"
if (cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" GH_FAIL_PR_CREATE=1 BACKMERGE_REPOSITORY=example/repo \
	BACKMERGE_TIMESTAMP=20261016-1603 bash "$TOOL") >/dev/null 2>"$TMP/err"; then
	fail "a failed pull request creation did not fail the command"
fi
grep -Fxq "api -X DELETE repos/example/repo/git/refs/heads/$branch" "$TMP/gh.log" ||
	fail "a failed pull request creation did not delete the backmerge branch: $(cat "$TMP/gh.log")"

grep -q '^pr list --repo example/repo --base dev --state open ' "$TMP/gh.log" ||
	fail "the open back-merge pull requests were not listed: $(cat "$TMP/gh.log")"

: >"$TMP/gh.log"
out="$(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" GH_OPEN_BACKMERGE='#747' BACKMERGE_REPOSITORY=example/repo \
	BACKMERGE_TIMESTAMP=20261016-1604 bash "$TOOL")"
[[ "$out" == *"already open: #747"* ]] || fail "an open back-merge pull request was not reported: $out"
if grep -qE '^(api|pr create)' "$TMP/gh.log"; then
	fail "an open back-merge pull request still created a branch or a pull request: $(cat "$TMP/gh.log")"
fi

: >"$TMP/gh.log"
if (cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" GH_FAIL_PR_LIST=1 BACKMERGE_REPOSITORY=example/repo \
	BACKMERGE_TIMESTAMP=20261016-1605 bash "$TOOL") >/dev/null 2>"$TMP/err"; then
	fail "a failed pull request list did not fail the command"
fi
grep -q 'could not be listed' "$TMP/err" || fail "a failed pull request list was not reported: $(cat "$TMP/err")"
if grep -qE '^(api|pr create)' "$TMP/gh.log"; then
	fail "a failed pull request list still created a branch or a pull request: $(cat "$TMP/gh.log")"
fi

: >"$TMP/gh.log"
if (cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" GH_FAIL_REF=1 BACKMERGE_REPOSITORY=example/repo \
	BACKMERGE_TIMESTAMP=20261016-1606 bash "$TOOL") >/dev/null 2>"$TMP/err"; then
	fail "a failed branch creation did not fail the command"
fi
grep -q "$branch was not created" "$TMP/err" || fail "a failed branch creation was not reported: $(cat "$TMP/err")"
if grep -q '^pr create' "$TMP/gh.log"; then
	fail "a failed branch creation still opened a pull request: $(cat "$TMP/gh.log")"
fi

run_ca_tool() {
	(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" BACKMERGE_REPOSITORY=example/repo \
		BACKMERGE_SOURCE=ca-release BACKMERGE_TARGET=ca-canary BACKMERGE_TIMESTAMP="$1" bash "$TOOL")
}

git_quiet -C "$TMP/seed" push --quiet origin HEAD:refs/heads/ca-canary HEAD:refs/heads/ca-release

: >"$TMP/gh.log"
out="$(run_ca_tool 20261020-1300)"
[[ "$out" == *"Nothing to back-merge: origin/ca-canary already contains origin/ca-release"* ]] ||
	fail "ca-release equal to ca-canary did not report nothing to back-merge: $out"
[[ ! -s "$TMP/gh.log" ]] || fail "ca-release equal to ca-canary still called gh: $(cat "$TMP/gh.log")"

git_quiet -C "$TMP/seed" commit --allow-empty -m promotion
git_quiet -C "$TMP/seed" push --quiet origin HEAD:refs/heads/ca-release
release_sha="$(git -C "$TMP/seed" rev-parse HEAD)"
ca_branch="backmerge/ca-release-${release_sha:0:12}"

: >"$TMP/gh.log"
out="$(run_ca_tool 20261020-1301)"
[[ "$out" == *"Created $ca_branch at ${release_sha:0:9} (origin/ca-release, 1 commits not on ca-canary)"* ]] ||
	fail "the ca-canary backmerge branch was not reported: $out"
grep -q '^pr list --repo example/repo --base ca-canary --state open ' "$TMP/gh.log" ||
	fail "the open back-merge pull requests to ca-canary were not listed: $(cat "$TMP/gh.log")"
grep -Fxq "api repos/example/repo/git/refs -f ref=refs/heads/$ca_branch -f sha=$release_sha" "$TMP/gh.log" ||
	fail "the ca-canary backmerge branch was not created at the ca-release commit: $(cat "$TMP/gh.log")"
grep -q "^pr create --repo example/repo --base ca-canary --head $ca_branch --title Back-merge ca-release into ca-canary (20261020-1301) " "$TMP/gh.log" ||
	fail "the pull request was not opened from the backmerge branch to ca-canary: $(cat "$TMP/gh.log")"
grep -Fq 'created by `just ca-backmerge`.' "$TMP/gh.log" ||
	fail "the just ca-backmerge body does not name just ca-backmerge: $(cat "$TMP/gh.log")"
grep -Fq 'so that `ca-canary` keeps the `ca-release` history.' "$TMP/gh.log" ||
	fail "the just ca-backmerge body does not ask for a merge commit into ca-canary: $(cat "$TMP/gh.log")"
grep -Fq '@Mergifyio queue' "$TMP/gh.log" || fail 'the manual release back-merge does not request the queue'
grep -Fxq "pr comment https://github.com/example/repo/pull/42 --body @Mergifyio update" "$TMP/gh.log" ||
	fail "a back-merge that was not behind ca-canary when it was checked did not ask Mergify to update: $(cat "$TMP/gh.log")"
if grep -Fq 'created by the scheduled Release Train Daily Back-merge workflow' "$TMP/gh.log"; then
	fail 'the manual release back-merge identifies itself as scheduled'
fi
if grep -q -- '--head ca-release' "$TMP/gh.log"; then
	fail "the pull request used ca-release as its head branch"
fi

: >"$TMP/gh.log"
out="$(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" GH_OPEN_BACKMERGE='#792' BACKMERGE_REPOSITORY=example/repo \
	BACKMERGE_SOURCE=ca-release BACKMERGE_TARGET=ca-canary BACKMERGE_TIMESTAMP=20261020-1302 bash "$TOOL")"
[[ "$out" == *"already open: #792. Merge or close it, then run just ca-backmerge again."* ]] ||
	fail "an open ca-canary back-merge pull request was not reported: $out"

for pair in dev:master master:ca-canary ca-release:dev ca-canary:ca-release dev:ca-release; do
	: >"$TMP/gh.log"
	if (cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" BACKMERGE_REPOSITORY=example/repo \
		BACKMERGE_REMOTE=no-such-remote BACKMERGE_SOURCE="${pair%%:*}" BACKMERGE_TARGET="${pair#*:}" \
		BACKMERGE_TIMESTAMP=20261020-1303 bash "$TOOL") >/dev/null 2>"$TMP/err"; then
		fail "the back-merge pair $pair did not fail the command"
	fi
	grep -q "no back-merge from '${pair%%:*}' to '${pair#*:}'" "$TMP/err" ||
		fail "the back-merge pair $pair was not refused before git fetch: $(cat "$TMP/err")"
	[[ ! -s "$TMP/gh.log" ]] || fail "the back-merge pair $pair still called gh: $(cat "$TMP/gh.log")"
done

run_sync_tool() {
	(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" BACKMERGE_REPOSITORY=example/repo \
		BACKMERGE_SOURCE=dev BACKMERGE_TARGET=ca-canary BACKMERGE_TIMESTAMP="$1" bash "$TOOL")
}

git_quiet -C "$TMP/seed" fetch --quiet origin
git_quiet -C "$TMP/seed" push --quiet origin origin/ca-canary:refs/heads/dev --force

: >"$TMP/gh.log"
out="$(run_sync_tool 20261020-1400)"
[[ "$out" == *"Nothing to sync: origin/ca-canary already contains origin/dev"* ]] ||
	fail "dev contained in ca-canary did not report nothing to sync: $out"
[[ ! -s "$TMP/gh.log" ]] || fail "dev contained in ca-canary still called gh: $(cat "$TMP/gh.log")"

git_quiet -C "$TMP/seed" checkout --quiet -B dev-work origin/dev
git_quiet -C "$TMP/seed" commit --allow-empty -m dev-change
git_quiet -C "$TMP/seed" push --quiet origin HEAD:refs/heads/dev
sync_sha="$(git -C "$TMP/seed" rev-parse HEAD)"
sync_branch="ca/sync-dev-${sync_sha:0:12}"

: >"$TMP/gh.log"
out="$(run_sync_tool 20261020-1401)"
[[ "$out" == *"Created $sync_branch at ${sync_sha:0:9} (origin/dev, 1 commits not on ca-canary)"* ]] ||
	fail "the sync branch was not reported: $out"
grep -q '^pr list --repo example/repo --base ca-canary --state open ' "$TMP/gh.log" ||
	fail "the open sync pull requests to ca-canary were not listed: $(cat "$TMP/gh.log")"
grep -q 'startswith("ca/sync-")' "$TMP/gh.log" ||
	fail "the open pull request check does not filter on ca/sync-: $(cat "$TMP/gh.log")"
grep -q "^pr create --repo example/repo --base ca-canary --head $sync_branch --label ci-heavy --title Sync dev into ca-canary (20261020-1401) " "$TMP/gh.log" ||
	fail "the sync pull request was not opened from the sync branch to ca-canary with ci-heavy: $(cat "$TMP/gh.log")"
grep -Fq 'created by `just ca-sync`.' "$TMP/gh.log" ||
	fail "the sync body does not name just ca-sync: $(cat "$TMP/gh.log")"
if grep -Eq 'ca-soak|after the soak passes' "$TMP/gh.log"; then
	fail "the sync body requires a soak before merge: $(cat "$TMP/gh.log")"
fi
grep -Fq '@Mergifyio queue' "$TMP/gh.log" ||
	fail "the sync body does not explain the explicit merge request: $(cat "$TMP/gh.log")"
if grep -q -- '--label ca-soak' "$TMP/gh.log"; then
	fail "the sync pull request started a soak: $(cat "$TMP/gh.log")"
fi

: >"$TMP/gh.log"
run_ca_tool 20261020-1402 >/dev/null
if grep -q -- '--label' "$TMP/gh.log"; then
	fail "the ca-canary back-merge got a label: $(cat "$TMP/gh.log")"
fi

: >"$TMP/gh.log"
out="$(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" GH_OPEN_BACKMERGE='#793' BACKMERGE_REPOSITORY=example/repo \
	BACKMERGE_SOURCE=dev BACKMERGE_TARGET=ca-canary BACKMERGE_TIMESTAMP=20261020-1403 bash "$TOOL")"
[[ "$out" == *"A sync pull request is already open: #793. Merge or close it, then run just ca-sync again."* ]] ||
	fail "an open sync pull request was not reported: $out"

mkdir -p "$TMP/work/.github/scripts"
cp "$TOOL" "$ROOT/.github/scripts/open-promotion-pr.sh" "$TMP/work/.github/scripts/"
ruby -ryaml -e 'puts YAML.load_file(ARGV[0]).dig("jobs","open","steps").last.fetch("run")' \
	"$ROOT/.github/workflows/promote-and-backmerge.yml" >"$TMP/retry.sh"

retry_transfer() {
	: >"$TMP/gh.log"
	printf '%s\t%s\n' "$1" "$2" >"$TMP/dev-transfers"
	(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" REPOSITORY=example/repo \
		GITHUB_EVENT_NAME=schedule RUNNER_TEMP="$TMP" bash -euo pipefail "$TMP/retry.sh")
}

run_promote_tool() {
	(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" PROMOTE_REPOSITORY=example/repo \
		PROMOTE_TIMESTAMP=20261216-085943 bash .github/scripts/open-promotion-pr.sh)
}

promotion=promote/20261216-085943
for operation in ca-sync promote; do
	if [ "$operation" = ca-sync ]; then
		other="$promotion" branch="$sync_branch" opener=run_sync_tool
	else
		other="$sync_branch" branch="$promotion" opener=run_promote_tool
	fi
	pending="refs/heads/ci/pending-dev/$operation/$sync_sha/test-user"
	git_quiet -C "$TMP/seed" push origin "$sync_sha:refs/heads/$other"
	for state in OPEN ''; do
		: >"$TMP/gh.log"
		GH_STATE="$state" "$opener" 20261020-1401 >/dev/null
		grep -Fxq "api repos/example/repo/git/refs -f ref=$pending -f sha=$sync_sha" "$TMP/gh.log" || fail "$operation lost the pending request"
		grep -Fxq "api -X DELETE repos/example/repo/git/refs/heads/$branch" "$TMP/gh.log" || fail "$operation kept its unused branch"
		if grep -q '^pr create' "$TMP/gh.log"; then fail "$operation opened a conflicting PR"; fi
	done
	retry_transfer "$pending" "$sync_sha" >/dev/null
	if grep -Eq 'DELETE .*pending-dev|^pr create|ref=refs/heads/ci/pending-dev' "$TMP/gh.log"; then fail "retry consumed or duplicated a blocked request"; fi
	if GH_FAIL_STATE=1 retry_transfer "$pending" "$sync_sha" >"$TMP/out" 2>"$TMP/err"; then fail "ignored failed lookup"; fi
	if retry_transfer "$pending" "$master_sha" >"$TMP/out" 2>"$TMP/err"; then fail "accepted a moved request"; fi
	if [ "$operation" = ca-sync ]; then
		GH_SYNC_HEAD=ca/sync-dev-0123456789ab retry_transfer "$pending" "$sync_sha" >/dev/null
		if grep -Eq 'DELETE .*pending-dev|^pr create' "$TMP/gh.log"; then fail "another sync consumed our request"; fi
		GH_SYNC_HEAD="$sync_branch" retry_transfer "$pending" "$sync_sha" >/dev/null
		grep -Fxq "api -X DELETE repos/example/repo/git/$pending" "$TMP/gh.log" || fail "kept duplicate sync request"
		if grep -q '^pr create' "$TMP/gh.log"; then fail "opened duplicate sync"; fi
		git_quiet -C "$TMP/seed" commit --allow-empty -m later-dev-change
		git_quiet -C "$TMP/seed" push origin HEAD:refs/heads/dev
		if GH_STATE=CLOSED GH_FAIL_PR_CREATE=1 retry_transfer "$pending" "$sync_sha" >"$TMP/out" 2>"$TMP/err"; then fail "hid a failed sync"; fi
		if grep -Fq "DELETE repos/example/repo/git/$pending" "$TMP/gh.log"; then fail "failed retry lost request"; fi
		GH_STATE=CLOSED retry_transfer "$pending" "$sync_sha" >/dev/null
		grep -Fq "ref=refs/heads/$sync_branch -f sha=$sync_sha" "$TMP/gh.log" || fail "retry used a newer dev commit"
		grep -Fq '@Mergifyio update' "$TMP/gh.log" || fail "sync omitted Mergify update"
		git_quiet -C "$TMP/seed" push origin "$sync_sha:refs/heads/dev" --force
	else
		git_quiet -C "$TMP/seed" push origin HEAD:refs/heads/$other
		retry_transfer "$pending" "$sync_sha" >/dev/null
	fi
	grep -q '^pr create .*--label ci-heavy' "$TMP/gh.log" || fail "$operation skipped heavy CI"
	grep -Fq 'pending request that names @test-user' "$TMP/gh.log" || fail "lost requester"
	grep -Fxq "api -X DELETE repos/example/repo/git/$pending" "$TMP/gh.log" || fail "kept fulfilled request"
	git_quiet -C "$TMP/seed" push origin ":refs/heads/$other"
done

if retry_transfer "refs/heads/ci/pending-dev/promote/$release_sha/test-user" "$release_sha" >"$TMP/out" 2>"$TMP/err"; then
	fail "accepted a commit outside dev history"
fi

: >"$TMP/gh.log"
(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" BACKMERGE_REPOSITORY=example/repo \
	BACKMERGE_SOURCE=ca-release BACKMERGE_TARGET=ca-canary BACKMERGE_TIMESTAMP=20261020-1404 BACKMERGE_SCHEDULED=1 \
	bash "$TOOL") >/dev/null
grep -Fq 'created by the scheduled Release Train Daily Back-merge workflow.' "$TMP/gh.log" ||
	fail "the scheduled back-merge body does not name the daily back-merge workflow: $(cat "$TMP/gh.log")"
grep -Fxq 'Mergify merges this back-merge when its CI passes. It needs no review.' "$TMP/gh.log" ||
	fail "the scheduled back-merge body does not say that Mergify merges it: $(cat "$TMP/gh.log")"
if grep -Fq '@Mergifyio queue' "$TMP/gh.log"; then
	fail 'the scheduled back-merge asks for a manual merge request'
fi

: >"$TMP/gh.log"
out="$(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" BACKMERGE_REPOSITORY=example/repo \
	BACKMERGE_SOURCE=ca-release BACKMERGE_TARGET=ca-canary BACKMERGE_SCHEDULED=0 \
	BACKMERGE_TRIGGERED_BY=octo-cat bash "$TOOL")"
grep -Fq '@octo-cat started this back-merge.' "$TMP/gh.log" || fail 'the manual daily dispatch does not name its initiator'
grep -Fq 'created by the Release Train Daily Back-merge workflow for @octo-cat' "$TMP/gh.log" || fail 'the manual daily dispatch names the wrong workflow'
grep -Fq '@Mergifyio queue' "$TMP/gh.log" || fail 'the manual daily dispatch does not request the queue'
if grep -Fq 'A different member' "$TMP/gh.log"; then
	fail 'the manual daily dispatch adds a review requirement to the daily queue'
fi
if grep -Fq 'created by the scheduled Release Train Daily Back-merge workflow' "$TMP/gh.log"; then
	fail 'the manual daily dispatch identifies itself as scheduled'
fi

for scheduled in master:dev dev:ca-canary; do
	: >"$TMP/gh.log"
	if (cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" BACKMERGE_REPOSITORY=example/repo \
		BACKMERGE_REMOTE=no-such-remote BACKMERGE_SOURCE="${scheduled%%:*}" BACKMERGE_TARGET="${scheduled#*:}" \
		BACKMERGE_TIMESTAMP=20261020-1405 BACKMERGE_SCHEDULED=1 bash "$TOOL") >/dev/null 2>"$TMP/err"; then
		fail "a scheduled $scheduled run did not fail the command"
	fi
	grep -q 'BACKMERGE_SCHEDULED applies only to the ca-release to ca-canary back-merge' "$TMP/err" ||
		fail "a scheduled $scheduled run was not refused before git fetch: $(cat "$TMP/err")"
	[[ ! -s "$TMP/gh.log" ]] || fail "a scheduled $scheduled run still called gh: $(cat "$TMP/gh.log")"
done

for bad_url in '' 'https://github.com/other/repo/pull/42' 'pull request opened'; do
	: >"$TMP/gh.log"
	(cd "$TMP/work" && PATH="$TMP/bin:$PATH" GH_LOG="$TMP/gh.log" GH_PR_URL="$bad_url" BACKMERGE_REPOSITORY=example/repo \
		BACKMERGE_SOURCE=ca-release BACKMERGE_TARGET=ca-canary BACKMERGE_TIMESTAMP=20261020-1407 bash "$TOOL") >/dev/null 2>"$TMP/err" ||
		fail "an unexpected pull request URL '$bad_url' failed the command: $(cat "$TMP/err")"
	grep -Fq 'WARNING: gh did not print the pull request URL.' "$TMP/err" ||
		fail "an unexpected pull request URL '$bad_url' was not reported: $(cat "$TMP/err")"
	if grep -q '^pr comment' "$TMP/gh.log"; then
		fail "an unexpected pull request URL '$bad_url' still got a comment: $(cat "$TMP/gh.log")"
	fi
done

printf 'PASS: just backmerge opens the dev pull request from backmerge/master-<sha> at the master commit, just ca-backmerge opens the ca-canary pull request from backmerge/ca-release-<sha> at the ca-release commit, just ca-sync opens the ca-canary pull request from ca/sync-dev-<sha> at the dev commit with ci-heavy and without ca-soak, marks the scheduled ca-release back-merge for Mergify and refuses any other scheduled pair, other branch pairs are refused, skips when the target contains the source, refuses a second open pull request of the same kind, reports a failed branch creation for the same master commit, names the user who started the workflow, and deletes the branch when the pull request fails, and asks Mergify to update the pull request it opened, by its URL only.\n'
