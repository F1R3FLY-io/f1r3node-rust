#!/usr/bin/env bash
# Opens a promotion pull request from a temporary promote/* branch at the
# current commit of the source branch. Two promotions exist:
#
#   dev -> master            `just promote`, branch promote/<stamp>
#   ca-canary -> ca-release  `just ca-promote`, branch promote/ca-release-<stamp>
#
# PROMOTE_SOURCE and PROMOTE_TARGET select the promotion. They default to dev
# and master, and any other pair is refused.
#
# Do not promote from the source branch itself. The repository deletes the
# head branch of a merged pull request, and GitHub then retargets every open
# pull request based on that branch to the merged pull request's base. A
# promotion with head dev moved all open dev pull requests to master
# (2026-10-04 and 2026-10-09). The Promotion Source check in ci.yml rejects a
# pull request with a protected head.
#
# The branch is created through the GitHub API, so no local checkout or push
# (and no pre-push hook) is needed. The pull request is opened with the
# caller's gh login, so CI runs on it.
#
# The Promote and Back-merge workflow runs this script with a GitHub App token
# and sets PROMOTE_TRIGGERED_BY. The app is then the pull request author, so the
# user who started the workflow could approve the promotion alone. The body
# names that user and asks a different ci-maintainer to approve.
set -euo pipefail

dev_snapshot() {
	if [ -n "${DEV_TRANSFER_SHA:-}" ]; then
		[[ "$DEV_TRANSFER_SHA" =~ ^[0-9a-f]{40}$ ]] && git merge-base --is-ancestor "$DEV_TRANSFER_SHA" "$remote/dev" ||
			{ echo "ERROR: the requested commit is outside the fetched dev history." >&2; exit 1; }
		sha="$DEV_TRANSFER_SHA"
	fi
}

check_dev_head() {
	local operation="$1" actor="$2" heads oid ref other state pending
	trap 'gh api -X DELETE "repos/$repo/git/refs/heads/$branch" >/dev/null' EXIT
	heads="$(git ls-remote --heads "$remote" 'refs/heads/promote/[0-9]*' 'refs/heads/ca/sync-dev-*')"
	while read -r oid ref; do
		other="${ref#refs/heads/}"
		[[ "$oid" = "$sha" && "$other" != "$branch" ]] || continue
		[[ "$other" =~ ^(promote/[0-9]+-[0-9]+|ca/sync-dev-[0-9a-f]{12})$ ]] || continue
		state="$(gh pr list --repo "$repo" --head "$other" --state all --limit 1 --json state --jq '.[0].state // empty')"
		case "$state" in
			CLOSED|MERGED) continue ;;
			OPEN) if [[ "$other" == "$prefix"* ]]; then echo "$other already covers ${sha:0:12}."; exit 0; fi ;;
		esac
		echo "$other also uses dev at ${sha:0:12}."
		[ -z "${DEV_TRANSFER_SHA:-}" ] || exit 75
		actor="${actor:-$(gh api user --jq .login)}"
		pending="ci/pending-dev/$operation/$sha/${actor%"[bot]"}"
		gh api "repos/$repo/git/refs" -f ref="refs/heads/$pending" -f sha="$sha" >/dev/null ||
			[ "$(gh api "repos/$repo/git/ref/heads/$pending" --jq .object.sha)" = "$sha" ]
		echo "Queued $pending for automatic retry."
		exit 0
	done <<<"$heads"
	trap - EXIT
}

if [ "${BASH_SOURCE[0]}" != "$0" ]; then return; fi

source_branch="${PROMOTE_SOURCE:-dev}"
target_branch="${PROMOTE_TARGET:-master}"
case "$source_branch:$target_branch" in
	dev:master)
		recipe="just promote"
		prefix="promote/"
		;;
	ca-canary:ca-release)
		recipe="just ca-promote"
		prefix="promote/ca-release-"
		;;
	*)
		echo "ERROR: no promotion from '$source_branch' to '$target_branch'. Use dev to master or ca-canary to ca-release." >&2
		exit 2
		;;
esac

# Check the login first, before any git or gh call.
creator="created by \`$recipe\`"
review=""
if [ -n "${PROMOTE_TRIGGERED_BY:-}" ]; then
	login="${PROMOTE_TRIGGERED_BY%"[bot]"}"
	[[ ${#login} -le 39 && "$PROMOTE_TRIGGERED_BY" =~ ^[A-Za-z0-9](-?[A-Za-z0-9])*(\[bot\])?$ ]] ||
		{ echo "ERROR: PROMOTE_TRIGGERED_BY is not a GitHub login." >&2; exit 2; }
	creator="created by the Promote and Back-merge workflow for @$PROMOTE_TRIGGERED_BY"
	review="

@$PROMOTE_TRIGGERED_BY started this promotion. A different member of @F1R3FLY-io/ci-maintainers approves it."
	if [ -n "${DEV_TRANSFER_SHA:-}" ]; then
		creator="created by the Promote and Back-merge workflow from a pending request that names @$PROMOTE_TRIGGERED_BY"
		review="

A different member of @F1R3FLY-io/ci-maintainers approves this promotion."
	fi
fi

visible_text() {
	awk -v RS='\001' '{
		n = split($0, line, "\n")
		text = ""
		fence = ""
		for (i = 1; i <= n; i++) {
			if (fence == "") {
				if (match(line[i], /^(   |  | )?(```+|~~~+)/)) {
					fence = substr(line[i], RSTART, RLENGTH)
					sub(/^ +/, "", fence)
					continue
				}
				text = text line[i] "\n"
			} else if (match(line[i], /^(   |  | )?(```+|~~~+)[ \t]*$/)) {
				closer = substr(line[i], RSTART, RLENGTH)
				gsub(/[ \t]/, "", closer)
				if (substr(closer, 1, 1) == substr(fence, 1, 1) && length(closer) >= length(fence)) fence = ""
			}
		}
		while ((start = index(text, "<!--")) > 0) {
			rest = substr(text, start + 4)
			stop = index(rest, "-->")
			if (stop == 0) {
				text = substr(text, 1, start - 1)
				break
			}
			text = substr(text, 1, start - 1) " " substr(rest, stop + 3)
		}
		gsub(/``[^`]*``/, " ", text)
		gsub(/`[^`]*`/, " ", text)
		printf "%s", text
	}'
}

remote="${PROMOTE_REMOTE:-origin}"
repo="${PROMOTE_REPOSITORY:-$(gh repo view --json nameWithOwner -q .nameWithOwner)}"
stamp="${PROMOTE_TIMESTAMP:-$(date -u +%Y%m%d-%H%M%S)}"

git fetch --quiet "$remote" "$source_branch" "$target_branch"
sha="$(git rev-parse "$remote/$source_branch")"
if [ "$source_branch" = dev ]; then dev_snapshot; fi
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || { echo "ERROR: $remote/$source_branch does not resolve to a commit." >&2; exit 2; }

if git merge-base --is-ancestor "$sha" "$remote/$target_branch"; then
	echo "Nothing to promote: $remote/$target_branch already contains $remote/$source_branch (${sha:0:9})."
	exit 0
fi

count="$(git rev-list --count "$remote/$target_branch..$sha")"

links=""
if [ "$target_branch" = master ]; then
	issue_url="https://github[.]com/$(printf '%s' "$repo" | sed 's/[.]/[.]/g')/issues/"
	issues=""
	unread=""
	for pr in $(git log --merges --format=%s "$remote/$target_branch..$sha" |
		sed -nE 's/^Merge pull request #([0-9]+) from .*/\1/p' | sort -un); do
		if body="$(gh pr view "$pr" --repo "$repo" --json body --jq .body)"; then
			found="$(printf '%s\n' "$body" | visible_text |
				grep -oiE "(^|[^[:alnum:]_])(close[sd]?|fix(e[sd])?|resolve[sd]?):?[[:space:]]+(#|$issue_url)[0-9]+" |
				grep -oE '[0-9]+$' || true)"
			issues="$issues
$found"
		else
			unread="$unread, PR #$pr"
		fi
	done
	issues="$(printf '%s\n' "$issues" | grep -E '^[1-9][0-9]*$' | sort -un || true)"
	if [ -n "$issues" ]; then
		links="

The descriptions of the promoted pull requests close these issues. GitHub closes them when this pull request merges into \`master\`. Remove a line before the merge if its issue must stay open:

$(printf '%s\n' "$issues" | sed 's/^/Closes #/')"
	fi
	if [ -n "$unread" ]; then
		echo "WARNING: the closing issues of${unread#,} could not be read. Close their issues by hand." >&2
		links="$links

The closing issues of these pull requests could not be read. Close their issues by hand after the merge:${unread#,}."
	fi
fi

branch="$prefix$stamp"
gh api "repos/$repo/git/refs" -f ref="refs/heads/$branch" -f sha="$sha" >/dev/null
if [ "$source_branch" = dev ]; then check_dev_head promote "${PROMOTE_TRIGGERED_BY:-}"; fi
echo "Created $branch at ${sha:0:9} ($remote/$source_branch, $count commits not on $target_branch)."

if ! gh pr create --repo "$repo" --base "$target_branch" --head "$branch" --label ci-heavy \
	--title "Promote $source_branch to $target_branch ($stamp)" \
	--body "Promotes \`$source_branch\` at \`${sha:0:9}\` to \`$target_branch\` ($count commits).$links

This pull request comes from the temporary branch \`$branch\`, $creator. GitHub deletes \`$branch\` after the merge. No open pull request targets it, so no pull request is retargeted.$review

After the required reviews and checks, tick the Mergify queue checkbox or comment \`@Mergifyio queue\`."; then
	opened="$(gh pr list --repo "$repo" --head "$branch" --state open --json url -q '.[0].url' 2>/dev/null || true)"
	if [ -n "$opened" ]; then
		echo "WARNING: gh reported an error, but $opened is open. Adding the ci-heavy label again." >&2
		gh pr edit "$opened" --repo "$repo" --add-label ci-heavy >/dev/null ||
			echo "WARNING: add the ci-heavy label to $opened by hand." >&2
		exit 0
	fi
	echo "ERROR: the pull request was not opened. Deleting $branch." >&2
	gh api -X DELETE "repos/$repo/git/refs/heads/$branch" >/dev/null ||
		echo "WARNING: delete $branch by hand." >&2
	exit 1
fi
