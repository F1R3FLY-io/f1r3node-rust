#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
source oci/soak-checkpoint-dispatch/handler.sh
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

ruby -ryaml - "$tmp" <<'RUBY'
steps = YAML.safe_load(File.read(".github/actions/soak-segment/action.yml")).fetch("runs").fetch("steps")
upload = steps.find { |s| s["id"] == "upload" }
publish = steps.find { |s| s["name"].start_with?("Publish checkpoint") }
abort unless upload && steps.index(upload) < steps.index(publish)
abort unless publish["if"].include?("steps.upload.outcome == 'success'") && publish["if"].include?("inputs.label != 'final'")
abort unless publish.dig("env", "ARTIFACT_ID") == "${{ steps.upload.outputs.artifact-id }}"
File.write("#{ARGV[0]}/dispatch", publish.fetch("run"))
gate = YAML.safe_load(File.read(".github/workflows/soak-checkpoint-publish.yml")).dig("jobs", "gate_status", "steps")
body = gate.find { |s| s["name"] == "Download checkpoint" }.fetch("run")
File.write("#{ARGV[0]}/actor", body.split('case "$GATE:$KIND"').first)
RUBY

export GITHUB_RUN_ID=42 GITHUB_RUN_ATTEMPT=2 ARTIFACT_ID=73 LABEL=segment-4
export GATE='' GATE_PR='' KIND=weekend TARGET_SHA=1111111111111111111111111111111111111111
export SOAK_CHECKPOINT_FUNCTION_ID=fixture GH_TOKEN=expired
timeout() {
	[[ "$*" == *"oci --auth instance_principal"*"fn function invoke --function-id fixture"* ]] || return 1
	while [ "$1" != --body ]; do shift; done
	printf '%s\n' "$2" >"$tmp/request"
	case "${fault:-}" in
		transport) return 1 ;;
		empty) return 0 ;;
		mismatch) echo '{"status":"dispatched","artifact_id":"74"}' ;;
		*) echo '{"status":"dispatched","artifact_id":"73"}' ;;
	esac
}
run_segment() (
	set -euo pipefail
	source "$tmp/dispatch"
)
for fault in transport empty mismatch; do
	output="$(run_segment)"
	[[ "$output" == *"::warning::"* ]]
done
unset fault
github_installation_token() {
	printf '%s\n' "$hour" >>"$tmp/mints"
	echo "fresh-$hour"
}
github_api() {
	[ "$3" = "fresh-$hour" ] || return 1
	case "$1 $2" in
		"GET /repos/F1R3FLY-io/f1r3node-rust/actions/runs/42") cat "$tmp/run" ;;
		"GET /repos/F1R3FLY-io/f1r3node-rust/actions/artifacts/73") cat "$tmp/artifact" ;;
		"POST /repos/F1R3FLY-io/f1r3node-rust/actions/workflows/soak-checkpoint-publish.yml/dispatches")
			[ "${fault:-}" != rejected ] || return 1
			printf '%s\n' "$4" >>"$tmp/posts" ;;
		*) return 1 ;;
	esac
}
run='{"id":42,"run_attempt":2,"repository":{"full_name":"F1R3FLY-io/f1r3node-rust"},"path":".github/workflows/merge-recovery-soak.yml","status":"in_progress","head_branch":"master","event":"workflow_dispatch","display_title":"Merge Recovery Soak [scheduled:123]"}'
artifact='{"id":73,"name":"soak-checkpoint-42-2-segment-4","workflow_run":{"id":42},"expired":false}'
echo "$artifact" >"$tmp/artifact"
echo "$run" >"$tmp/run"
for hour in 12 25 48 59; do
	output="$(run_segment)"
	[[ "$output" == *"dispatched for artifact 73"* ]]
	main <"$tmp/request" >"$tmp/result"
	jq -e '.status=="dispatched" and .artifact_id=="73"' "$tmp/result" >/dev/null
done
[ "$(paste -sd, "$tmp/mints")" = "12,25,48,59" ]
jq -es 'length==4 and all(.[]; . == {ref:"master",inputs:{run_id:"42",run_attempt:"2",artifact:"soak-checkpoint-42-2-segment-4",kind:"weekend"}})' "$tmp/posts" >/dev/null

reject() {
	if main >/dev/null 2>&1; then echo "Unexpected dispatch" >&2; exit 1; fi
}
for change in '.run_attempt="1"' '.label="final"' '.gate="ca-item"' '.ref="other"' '.run_id="42/.."'; do
	jq "$change" "$tmp/request" | reject
done
for change in '.path="other"' '.head_branch="feature"' '.status="completed"' '.display_title="Merge Recovery Soak [ca-release]"'; do
	jq "$change" <<<"$run" >"$tmp/run"
	reject <"$tmp/request"
done
echo "$run" >"$tmp/run"
for change in '.workflow_run.id=41' '.expired=true' '.name="other"'; do
	jq "$change" <<<"$artifact" >"$tmp/artifact"
	reject <"$tmp/request"
done
echo "$artifact" >"$tmp/artifact"
fault=rejected reject <"$tmp/request"
[ "$(wc -l <"$tmp/posts")" -eq 4 ]
for GATE in ca-item ca-release; do
	KIND=weekend GATE_PR='' title=ca-release
	if [ "$GATE" = ca-item ]; then KIND=daily GATE_PR=12 title=ca-item:#12; fi
	jq --arg title "$title" '.display_title="Merge Recovery Soak [\($title)]"' <<<"$run" >"$tmp/run"
	run_segment >/dev/null
	main <"$tmp/request" >/dev/null
	tail -1 "$tmp/posts" | jq -e '.inputs | .gate==env.GATE and .kind==env.KIND and .gate_pr==env.GATE_PR and .target_sha==env.TARGET_SHA' >/dev/null
done
GITHUB_ACTOR='f1r3node-soak-scheduler[bot]' GITHUB_ACTOR_ID=312798271 bash -eu "$tmp/actor"
GITHUB_ACTOR='github-actions[bot]' bash -eu "$tmp/actor"
if GITHUB_ACTOR='f1r3node-soak-scheduler[bot]' GITHUB_ACTOR_ID=1 bash -eu "$tmp/actor" >/dev/null; then exit 1; fi
if GITHUB_ACTOR=other GITHUB_ACTOR_ID=312798271 bash -eu "$tmp/actor" >/dev/null; then exit 1; fi
echo 'Checkpoint dispatch tests passed'
