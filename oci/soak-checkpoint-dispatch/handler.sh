#!/usr/bin/env bash
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
if [ -f "$here/github-app.sh" ]; then
	source "$here/github-app.sh"
else
	source "$here/../soak-scheduler/github-app.sh"
fi

checkpoint_inputs() {
	jq -ces '
		def number_string: type == "string" and test("^[1-9][0-9]{0,19}\\z");
		select(length == 1) | .[0] |
		select(keys == ["artifact_id","gate","gate_pr","kind","label","run_attempt","run_id","target_sha"]) |
		select((.run_id | number_string) and (.run_attempt | number_string) and (.artifact_id | number_string)) |
		select(.label | test("^segment-[1-5]\\z")) |
		select(.target_sha | test("^[0-9a-f]{40}\\z")) |
		select(
			(.gate == "" and .gate_pr == "" and (.kind == "daily" or .kind == "weekend")) or
			(.gate == "ca-item" and .kind == "daily" and (.gate_pr | number_string)) or
			(.gate == "ca-release" and .kind == "weekend" and .gate_pr == "")
		) |
		.artifact = "soak-checkpoint-\(.run_id)-\(.run_attempt)-\(.label)" |
		del(.label)'
}

main() {
	local request token run artifact payload run_id artifact_id delay
	local repo=/repos/F1R3FLY-io/f1r3node-rust
	request="$(checkpoint_inputs)" || { echo 'Invalid checkpoint request' >&2; return 1; }
	run_id="$(jq -r .run_id <<<"$request")"
	artifact_id="$(jq -r .artifact_id <<<"$request")"
	token="$(github_installation_token "$(date -u +%s)")" || return 1
	run="$(github_api GET "$repo/actions/runs/$run_id" "$token")" || return 1
	jq -e --argjson req "$request" '
		(.id | tostring) == $req.run_id and (.run_attempt | tostring) == $req.run_attempt
		and .repository.full_name == "F1R3FLY-io/f1r3node-rust"
		and .path == ".github/workflows/merge-recovery-soak.yml"
		and .head_branch == "master" and .status == "in_progress"
		and (.event == "schedule" or .event == "workflow_dispatch")
		and (if $req.gate == "ca-item" then .display_title == "Merge Recovery Soak [ca-item:#\($req.gate_pr)]"
		     elif $req.gate == "ca-release" then .display_title == "Merge Recovery Soak [ca-release]"
		     else .display_title == "Merge Recovery Soak" or (.display_title | test("^Merge Recovery Soak \\[scheduled:[0-9]+\\]$")) end)
	' <<<"$run" >/dev/null || { echo 'Invalid source soak run' >&2; return 1; }
	for delay in 0 2 5; do
		sleep "$delay"
		artifact="$(GITHUB_API_ATTEMPTS=1 github_api GET "$repo/actions/artifacts/$artifact_id" "$token")" && break
		artifact=""
	done
	[ -n "$artifact" ] || return 1
	jq -e --argjson req "$request" '
		(.id | tostring) == $req.artifact_id and .name == $req.artifact
		and .expired == false and (.workflow_run.id | tostring) == $req.run_id
	' <<<"$artifact" >/dev/null || { echo 'Invalid checkpoint artifact' >&2; return 1; }
	payload="$(jq -c '{ref:"master",inputs:(del(.artifact_id) |
		if .gate == "" then del(.gate,.gate_pr,.target_sha) else . end)}' <<<"$request")"
	GITHUB_API_ATTEMPTS=1 github_api POST "$repo/actions/workflows/soak-checkpoint-publish.yml/dispatches" \
		"$token" "$payload" >/dev/null || return 1
	jq -cn --arg id "$artifact_id" '{status:"dispatched",artifact_id:$id}'
}

if [[ "${BASH_SOURCE[0]}" == "$0" ]]; then
	main
fi
