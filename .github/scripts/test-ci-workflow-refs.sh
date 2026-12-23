#!/usr/bin/env bash
set -euo pipefail

ROOT="${1:-$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)}"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

ruby -ryaml - "$ROOT" "$TMP" <<'RUBY'
root, temporary = ARGV
load_workflow = ->(name) { YAML.load_file(File.join(root, ".github/workflows", name)) }
events = ->(workflow) { workflow["on"] || workflow[true] || {} }
checkout = ->(step) { step["uses"].to_s.start_with?("actions/checkout@") }
ci = load_workflow.("ci.yml")
triggers = events.(ci)
abort "ordinary CI must support pull_request and workflow_dispatch" unless %w[pull_request workflow_dispatch].all? { |event| triggers.key?(event) }
abort "ordinary CI must not run as pull_request_target" if triggers.key?("pull_request_target")

ci.fetch("jobs").each do |name, job|
  Array(job["steps"]).select(&checkout).each do |step|
    ref = step.dig("with", "ref")
    expected = name == "build_base" ? "${{ steps.target.outputs.target_sha }}" : "${{ needs.build_base.outputs.TARGET_SHA }}"
    abort "#{name} must not persist checkout credentials" unless step.dig("with", "persist-credentials") == false
    next if name == "promotion_source" && ref.nil?
    if %w[release_docker_image release_packages].include?(name) && ref.nil?
      abort "#{name} must remain restricted to push events" unless job["if"].to_s.include?("github.event_name == 'push'")
      next
    end
    abort "#{name} must check out the resolved event or exact-target revision" unless ref == expected
  end
end
policy = ci.dig("jobs", "commit_policy", "steps").find { |step| step["name"] == "Verify commit identities in pull request commits" }
abort "Commit Policy must use GitHub's proposed merge revision" unless policy&.dig("env", "MERGE_SHA") == "${{ github.sha }}"
pipeline = ci.dig("jobs", "pipeline")
abort "CI must call the reusable workflow from its own revision" unless pipeline["uses"] == "./.github/workflows/_integration-pipeline.yml"
abort "the reusable pipeline must receive the resolved target" unless pipeline.dig("with", "checkout_ref") == "${{ needs.build_base.outputs.TARGET_SHA }}"
abort "ordinary CI must not receive promotion app credentials" if ci.to_s.match?(/PROMOTION_APP_(ID|PRIVATE_KEY)/)
abort "ordinary CI must not receive membership app credentials" if ci.to_s.match?(/IDENTITY_APP_(ID|PRIVATE_KEY)/)
abort "Commit Policy must retain read-only credentials" unless ci.dig("jobs", "commit_policy", "permissions") == {"contents" => "read", "pull-requests" => "read", "actions" => "read"}
abort "Commit Policy must bind team snapshots to its own run attempt" unless policy.dig("env", "CI_RUN_ID") == "${{ github.run_id }}" && policy.dig("env", "CI_RUN_ATTEMPT") == "${{ github.run_attempt }}"
abort "Commit Policy must use accepted team policy" unless policy["run"].include?('${policy_revision}:.github/scripts/commit-policy-team.sh')
team = load_workflow.("commit-policy-team.yml")
abort "membership lookup must run from the default branch on every CI attempt" unless events.(team) == {"workflow_run" => {"workflows" => ["CI"], "types" => ["in_progress"]}}
snapshot = team.dig("jobs", "snapshot")
abort "membership lookup must retain the master-only credential environment" unless snapshot["environment"] == "release-credentials"
abort "membership lookup must only serve PR CI" unless snapshot["if"].include?("github.event.workflow_run.event == 'pull_request'") && snapshot["if"].include?("github.event.workflow_run.path == '.github/workflows/ci.yml'")
team_steps = snapshot.fetch("steps")
guard = team_steps.first
abort "membership credentials require an explicit master guard" unless guard.dig("env", "REF") == "${{ github.ref }}" && guard["run"] == 'test "$REF" = refs/heads/master'
abort "membership lookup must not check out branch code" unless team_steps.select(&checkout).all? { |step| step.dig("with", "ref") == "${{ github.sha }}" && step.dig("with", "persist-credentials") == false }
token = team_steps.find { |step| step["id"] == "membership" }.fetch("with")
abort "membership lookup must use a separate read-only app" unless token["private-key"] == "${{ secrets.IDENTITY_APP_PRIVATE_KEY }}" && token.select { |key, _| key.start_with?("permission-") } == {"permission-members" => "read"}
publication = team_steps.find { |step| step["uses"].to_s.start_with?("actions/upload-artifact@") }
abort "membership artifact must bind the originating CI attempt" unless publication.dig("with", "name") == "commit-policy-maintainers-${{ github.event.workflow_run.id }}-${{ github.event.workflow_run.run_attempt }}"
abort "workflow revision tests must run in Script Tests" unless ci.dig("jobs", "script_tests", "steps").any? { |step| step["run"].to_s.include?("bash .github/scripts/test-ci-workflow-refs.sh") }
abort "team regression tests must run in Script Tests" unless ci.dig("jobs", "script_tests", "steps").any? { |step| step["run"].to_s.include?("bash .github/scripts/test-commit-policy-team.sh") }

integration = load_workflow.("_integration-pipeline.yml")
abort "the integration pipeline must not receive promotion app credentials" if integration.to_s.match?(/PROMOTION_APP_(ID|PRIVATE_KEY)/)
resolver = integration.dig("jobs", "resolve_harness")
abort "CI must resolve its harness from the candidate even when dispatched from master" unless resolver
resolution = resolver.fetch("steps").find { |step| step["id"] == "pin" }
abort "CI pin resolution must use the selected repository and exact code revision" unless resolution&.dig("env", "SOURCE_REPOSITORY") == "${{ inputs.checkout_repository != '' && inputs.checkout_repository || github.repository }}" && resolution&.dig("env", "SOURCE_SHA") == "${{ inputs.checkout_ref != '' && inputs.checkout_ref || github.sha }}"
abort "CI must parse the candidate pin without sourcing candidate configuration" unless resolution["run"].include?('read-system-integration-pin.sh --repository "$SOURCE_REPOSITORY" "$SOURCE_SHA"')
abort "CI pin resolution must retain the approval gate" unless Array(resolver["needs"]).include?("await_approval")
integration.fetch("jobs").each do |name, job|
  Array(job["steps"]).select(&checkout).each do |step|
    expected = if name == "resolve_harness"
      "${{ github.workflow_sha }}"
    elsif step.dig("with", "repository") == "F1R3FLY-io/system-integration"
      %w[integration_tests slash_tests ucc_tests].include?(name) ? "${{ needs.resolve_harness.outputs.system_integration_ref }}" : "${{ env.SYSTEM_INTEGRATION_REF }}"
    else
      "${{ inputs.checkout_ref != '' && inputs.checkout_ref || github.sha }}"
    end
    abort "#{name} must retain the selected code revision or pinned trusted harness" unless step.dig("with", "ref") == expected
    abort "#{name} must not persist checkout credentials" unless step.dig("with", "persist-credentials") == false
  end
end
%w[integration_tests slash_tests ucc_tests].each do |name|
  job = integration.dig("jobs", name)
  abort "#{name} must depend on candidate pin resolution" unless job["needs"].include?("resolve_harness")
  abort "#{name} must not receive privileged credentials" if job.to_s.match?(/secrets\.|environment/)
end
abort "CI must reject a missing candidate pin before spending runner resources" unless integration.dig("jobs", "build_docker_image", "needs").include?("resolve_harness")

oci = load_workflow.("oci-validation.yml")
validation = oci.dig("jobs", "validate_pr", "steps")
pr = validation.find { |step| step["id"] == "pr" }.fetch("run")
candidate = validation.find { |step| step["id"] == "candidate" }.fetch("run")
abort "Full OCI PR tests must use the reviewed head's pin" unless pr.include?('read-system-integration-pin.sh --repository "$head_repo" "$head_sha"') && !pr.include?("source .github/oci-validation.env")
abort "Full OCI candidate tests must bind the source pin to release evidence" unless candidate.include?('read-system-integration-pin.sh --repository "$GH_REPO" "$source_sha"') && candidate.include?('"$candidate_pin" = "$(jq -r')
launcher = oci.dig("jobs", "launch_ephemeral_runners", "steps").find { |step| checkout.(step) }
abort "Full OCI credentials must retain the trusted launcher pin" unless launcher.dig("with", "ref") == "${{ needs.validate_pr.outputs.launcher_ref }}"
abort "Full OCI must pass the candidate pin to its test workflow" unless oci.dig("jobs", "oci_validation", "with", "system_integration_ref") == "${{ needs.validate_pr.outputs.system_integration_ref }}"

heartbeat = load_workflow.("heartbeat-timing.yml")
benchmark_resolution = heartbeat.dig("jobs", "await_approval", "steps").find { |step| step["id"] == "resolve" }.fetch("run")
abort "heartbeat tests must use their target's pin" unless benchmark_resolution.include?('read-system-integration-pin.sh --repository "$GITHUB_REPOSITORY" "$target_sha"')
heartbeat_launcher = heartbeat.dig("jobs", "launch_ephemeral_runners", "env", "SYSTEM_INTEGRATION_REF")
abort "heartbeat credentials must retain the control pin" unless heartbeat_launcher == "${{ needs.await_approval.outputs.launcher_sha }}"

soak = load_workflow.("merge-recovery-soak.yml")
preview = events.(soak).dig("workflow_dispatch", "inputs", "test_dev_workflow")
abort "the dev workflow must require explicit opt-in" unless preview && preview["type"] == "boolean" && preview["default"] == false
%w[schedule_gate campaign_plan].each do |job|
  abort "#{job} must verify the workflow branch first" unless Array(soak.dig("jobs", job, "needs")).include?("workflow_ref")
end
ref_check = soak.dig("jobs", "workflow_ref", "steps", 0)
abort "the branch check must run without credentials" unless soak.dig("jobs", "workflow_ref", "permissions") == {}
File.write(File.join(temporary, "soak-ref.sh"), ref_check.fetch("run"))
soak_steps = soak.dig("jobs", "soak", "steps")
soak_pin = soak_steps.find { |step| step["id"] == "pin" }
abort "soak tests must continue reading the target's pin" unless soak_pin["working-directory"] == "node-under-test" && soak_pin["run"].include?("env_file=.github/oci-validation.env")
soak_harness = soak_steps.find { |step| step.dig("with", "repository") == "F1R3FLY-io/system-integration" }
abort "soak tests must check out the resolved target pin" unless soak_harness.dig("with", "ref") == "${{ steps.pin.outputs.system_integration_ref }}"

%w[protected-head-guard.yml ci-heavy-label.yml].each do |name|
  workflow = load_workflow.(name)
  abort "#{name} must execute trusted pull_request_target code" unless events.(workflow).keys == ["pull_request_target"]
  workflow.fetch("jobs").each_value do |job|
    Array(job["steps"]).select(&checkout).each do |step|
      ref = step.dig("with", "ref")
      abort "#{name} must fetch trusted base scripts" unless ref.nil? || ref == "${{ github.event.pull_request.base.sha }}"
      abort "#{name} must not persist checkout credentials" unless step.dig("with", "persist-credentials") == false
    end
  end
end

%w[promote-and-backmerge.yml ca-daily-sync.yml].each do |name|
  workflow = load_workflow.(name)
  workflow.fetch("jobs").each_value do |job|
    abort "#{name} must use release-credentials" unless job["environment"] == "release-credentials"
    steps = job.fetch("steps")
    guard = steps.first
    abort "#{name} must check the actual dispatch ref first" unless guard.dig("env", "REF") == "${{ github.ref }}"
    body = guard.fetch("run")
    abort "#{name} must reject refs outside master" unless body.include?("refs/heads/master") && body.include?("exit 1")
    Array(steps).select(&checkout).each do |step|
      abort "#{name} must retain trusted master scripts" unless step.dig("with", "ref").nil? || step.dig("with", "ref") == "master"
      abort "#{name} must not persist checkout credentials" unless step.dig("with", "persist-credentials") == false
    end
    File.write(File.join(temporary, name + ".guard.sh"), body)
  end
end

train = load_workflow.("deployment-train.yml")
daily = load_workflow.("ca-daily-sync.yml")
open_backmerge = daily.dig("jobs", "sync", "steps").find { |step| step["name"] == "Open the back-merge pull request" }
abort "only the schedule event may mark a back-merge automatic" unless open_backmerge.dig("env", "BACKMERGE_SCHEDULED") == "${{ github.event_name == 'schedule' && '1' || '0' }}"
abort "manual daily back-merges must name their initiator" unless open_backmerge.dig("env", "BACKMERGE_TRIGGERED_BY") == "${{ github.event_name == 'workflow_dispatch' && github.triggering_actor || '' }}"
abort "the opener must not force scheduled mode for manual dispatches" if open_backmerge["run"].match?(/BACKMERGE_SCHEDULED\s*=/)
controls = train.fetch("jobs").values.flat_map { |job| Array(job["steps"]) }.find { |step| checkout.(step) && step.dig("with", "path") == "ci-control" }
abort "exact-merge release dispatch must retain trusted default-branch controls" unless controls&.dig("with", "ref") == "${{ github.event.repository.default_branch }}"
dispatch = train.fetch("jobs").values.flat_map { |job| Array(job["steps"]) }.map { |step| step["run"].to_s }.join("\n")
abort "exact-merge release dispatch must retain separate workflow and candidate revisions" unless dispatch.include?('gh workflow run ci.yml --ref "$DEFAULT_BRANCH"') && dispatch.include?('-f target_sha="$merge_sha"')
RUBY

check_soak_ref() {
	local expected="$1" branch="$2" preview="$3" result=0
	shift 3
	env GITHUB_REF="$branch" GITHUB_EVENT_NAME=workflow_dispatch DEV_TEST="$preview" \
		DURATION=daily-24h SLOT='' GATE='' CANDIDATE='' CAMPAIGN='' \
		"$@" bash -euo pipefail "$TMP/soak-ref.sh" >"$TMP/soak-ref.log" || result=$?
	if [ "$result" != "$expected" ]; then
		printf 'Unexpected soak dispatch result %s for %s (preview=%s) %s\n' "$result" "$branch" "$preview" "$*" >&2
		exit 1
	fi
	if [ "$expected" != 0 ]; then grep -q '::error::.*master' "$TMP/soak-ref.log"; fi
}

check_soak_ref 0 refs/heads/master false GATE=ca-release
check_soak_ref 0 refs/heads/master false GITHUB_EVENT_NAME=schedule
check_soak_ref 0 refs/heads/dev true
check_soak_ref 1 refs/heads/dev false
check_soak_ref 1 refs/heads/master true
for ref in refs/heads/ca-canary refs/heads/ca-release refs/heads/dev-preview refs/tags/master refs/tags/dev; do
	check_soak_ref 1 "$ref" false
	check_soak_ref 1 "$ref" true
done
for mode in GITHUB_EVENT_NAME=schedule SLOT=123 GATE=ca-item GATE=ca-release CANDIDATE=v1.0.0-canary.1 CAMPAIGN='{}' DURATION=campaign-preflight; do
	check_soak_ref 1 refs/heads/dev true "$mode"
done

for guard in "$TMP"/*.guard.sh; do
	REF=refs/heads/master bash -euo pipefail "$guard"
	for rejected_ref in refs/heads/ci/workflow-preview refs/heads/dev refs/heads/master-preview refs/tags/master; do
		if REF="$rejected_ref" bash -euo pipefail "$guard" >"$TMP/rejected.log" 2>&1; then
			printf 'FAIL: %s reached protected promotion execution\n' "$rejected_ref" >&2
			exit 1
		fi
	done
done

printf 'PASS: CI uses the selected revision, local reusable workflows follow their caller, and promotion credentials remain restricted to master.\n'
