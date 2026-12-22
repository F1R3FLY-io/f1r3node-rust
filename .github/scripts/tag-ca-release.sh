#!/usr/bin/env bash
# Tags the current ca-release head as ca-v<version> for the cost-accounting
# release train (issue #791). `just ca-tag <version>` runs it.
#
# The tag is created only when the head commit has a successful
# "Soak Gate (60h)" commit status, so every ca-v* tag passed the 60-hour soak.
# The tag push starts CI, which runs the heavy pipeline and publishes the
# :ca-v<version> and :ca-latest images after a reviewer approves the
# ephemeral-launch environment. The rust-client master branch pins this tag.
#
# The tag is created through the GitHub API, so no local checkout or push is
# needed. An existing tag is never moved.
set -euo pipefail

mode="${1:-}"
case "$mode" in
--auto|--verify) ;;
*) [[ "$mode" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$ ]] ||
	{ echo "ERROR: give the version as MAJOR.MINOR.PATCH or MAJOR.MINOR.PATCH-rc.N." >&2; exit 2; } ;;
esac
repo="${CA_TAG_REPOSITORY:-$(env -u GITHUB_TOKEN gh repo view --json nameWithOwner -q .nameWithOwner)}"
gate="Soak Gate (60h)"

api() {
	env -u GITHUB_TOKEN gh api "repos/$repo/$1" "${@:2}"
}

head_sha() {
	api git/ref/heads/ca-release --jq .object.sha
}

check_gate() {
	local status state
	status="$(api "commits/$sha/statuses?per_page=100" --paginate |
		jq -cs --arg gate "$gate" 'add | map(select(.context == $gate)) | first // {}')"
	state="$(jq -r '.state // empty' <<<"$status")"
	if [[ "$state" != success ]]; then
		echo "ERROR: ca-release ${sha:0:9} has no successful \"$gate\" status (state: ${state:-none})." >&2
		exit 1
	fi
	if [[ "$mode" == --auto || "$mode" == --verify ]]; then
		owner="$(jq -er 'select(.creator.login == "github-actions[bot]") | .target_url' <<<"$status")"
		[[ "$owner" == "${gate_url:-$owner}" ]] || { echo "A different run owns the soak gate." >&2; exit 1; }
	fi
}

sha="$(head_sha)"
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || exit 1
if [[ "$mode" == --auto || "$mode" == --verify ]]; then
	check_gate
	gate_url="$owner"
	prefix="${GITHUB_SERVER_URL:-https://github.com}/$repo/actions/runs/"
	[[ "$gate_url" == "$prefix"* && "${gate_url#"$prefix"}" =~ ^([1-9][0-9]*)/attempts/([1-9][0-9]*)$ ]] || exit 1
	run="${BASH_REMATCH[1]}"
	attempt="${BASH_REMATCH[2]}"
	number="$(api "actions/runs/$run" | jq -er --arg repo "$repo" --argjson attempt "$attempt" '
		select(.head_repository.full_name == $repo and .head_branch == "master" and .event == "workflow_dispatch"
			and .path == ".github/workflows/merge-recovery-soak.yml" and .display_title == "Merge Recovery Soak [ca-release]"
			and .run_attempt == $attempt and .status == "completed" and .conclusion == "success") | .run_number')" ||
		{ echo "The gate requires a successful ca-release soak from master." >&2; exit 1; }
	[[ "$number" =~ ^[1-9][0-9]*$ ]] || exit 1
	if [[ "$mode" == --verify ]]; then
		[[ "$GITHUB_SHA" == "$sha" ]] || exit 1
		if [[ "$GITHUB_REF" =~ ^refs/tags/ca-v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then exit 0; fi
	else
		[[ "$run" == "$SOAK_RUN_ID" && "$attempt" == "$SOAK_ATTEMPT" && -n "$CA_TAG_WRITE_TOKEN" ]] || exit 1
	fi
	version="$(api "contents/node/Cargo.toml?ref=$sha" -H 'Accept: application/vnd.github.raw+json' |
		awk -F '"' '/^\[/ { package = ($0 == "[package]") } package && /^version[[:space:]]*=/ {print $2}')"
	[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
	tag="ca-v$version-rc.$number"
	if [[ "$mode" == --verify ]]; then
		[[ "$GITHUB_REF" == "refs/tags/$tag" ]] || { echo "The current soak requires $tag." >&2; exit 1; }
		exit 0
	fi
else
	tag="ca-v$mode"
fi

if existing="$(api "git/ref/tags/$tag" 2>/dev/null)"; then
	if [[ "$mode" == --auto && "$(jq -r '.object.type' <<<"$existing")" == tag ]]; then
		object="$(jq -r '.object.sha' <<<"$existing")"
		if api "git/tags/$object" |
			jq -e --arg sha "$sha" '.object.type == "commit" and .object.sha == $sha' >/dev/null; then
			echo "$tag already names $sha. No tag changed."
			exit 0
		fi
	fi
	echo "ERROR: $tag already exists. A release train tag is never moved." >&2
	exit 1
fi

check_gate
tag_object="$(GH_TOKEN="${CA_TAG_WRITE_TOKEN:-${GH_TOKEN:-}}" api "git/tags" -f tag="$tag" -f object="$sha" -f type=commit \
	-f message="Release train $tag at ca-release ${sha:0:9}, after \"$gate\" passed." --jq .sha)"
[[ "$tag_object" =~ ^[0-9a-f]{40}$ ]] || { echo "ERROR: the tag object for $tag was not created." >&2; exit 1; }
check_gate
[[ "$(head_sha)" == "$sha" ]] || { echo "ERROR: ca-release moved before tagging." >&2; exit 1; }
GH_TOKEN="${CA_TAG_WRITE_TOKEN:-${GH_TOKEN:-}}" api "git/refs" -f ref="refs/tags/$tag" -f sha="$tag_object" >/dev/null
echo "Created $tag at ca-release ${sha:0:9}."
