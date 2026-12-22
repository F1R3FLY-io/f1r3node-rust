#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
ruby -ryaml - \
  "$ROOT/.github/workflows/release.yml" \
  "$ROOT/.github/workflows/release-evidence.yml" \
  "$ROOT/.github/workflows/soak-in.yml" \
  "$ROOT/.github/workflows/canary-publish.yml" \
  "$ROOT/.github/workflows/oci-validation.yml" \
  "$ROOT/.github/workflows/merge-recovery-soak.yml" \
  "$ROOT/.github/workflows/ci.yml" \
  "$ROOT/.github/workflows/deployment-train.yml" \
  "$ROOT/.githooks/pre-push" <<'RUBY'
def trigger(document)
  document["on"] || document[true]
end

def fail_if(condition, message)
  abort(message) if condition
end

def pinned_action?(reference, action, workflow_path)
  name, version = reference.split("@", 2)
  return false unless name == action && version
  full_sha = version.match?(/\A[0-9a-f]{40}\z/)
  lock_path = File.join(File.dirname(workflow_path), "actions.lock")
  lock = File.file?(lock_path) ? YAML.load_file(lock_path) : {}
  workflow = ".github/workflows/#{File.basename(workflow_path)}"
  entries = lock.dig("workflows", workflow)
  return full_sha if entries.nil?
  key = "#{name.downcase}@#{version}"
  entries.include?(key) && lock.dig("dependencies", key, "commit").to_s.match?(/\Asha1-[0-9a-f]{40}\z/)
end

release_path, evidence_path, soakin_path, canary_path, oci_path, soak_path, ci_path, train_path, pre_push_path = ARGV
release = YAML.load_file(release_path)
evidence = YAML.load_file(evidence_path)
soakin = YAML.load_file(soakin_path)
canary = YAML.load_file(canary_path)
release_trigger = trigger(release)
evidence_trigger = trigger(evidence)
soakin_trigger = trigger(soakin)
canary_trigger = trigger(canary)
fail_if(evidence_trigger.keys != ["workflow_dispatch"], "release evidence must be manual only")
fail_if(evidence.dig("permissions", "actions") != "read", "release evidence must have read-only actions permission")
fail_if(evidence.dig("permissions", "contents") != "read", "release evidence must have read-only contents permission")

# Promotion controller (Phase 4): manual start plus automatic resume from the
# gate workflows, a read-only gates job, and a promote job that runs only on
# a promotable verdict under the protected release-credentials environment.
fail_if(release_trigger.keys.sort != ["workflow_dispatch", "workflow_run"], "release promotion must trigger on dispatch and gate workflow_run only")
fail_if(release_trigger.dig("workflow_run", "types") != ["completed"], "release promotion must resume on completed gate runs")
resume_from = release_trigger.dig("workflow_run", "workflows").to_a.sort
fail_if(resume_from != ["Full OCI Validation", "Merge Recovery Soak", "Slashing test suite"], "release promotion must resume from exactly the three gate workflows")
fail_if(release_trigger.dig("workflow_dispatch", "inputs", "candidate_tag", "required") != true, "release promotion dispatch must require candidate_tag")
fail_if(release["permissions"] != {}, "release promotion must default to no permissions")
fail_if(release.fetch("jobs").keys != ["gates", "publish_rc", "promote"], "unexpected promotion jobs")
gates = release.dig("jobs", "gates")
rc = release.dig("jobs", "publish_rc")
promote = release.dig("jobs", "promote")
fail_if(gates["permissions"] != {"actions" => "read", "contents" => "read"}, "gates job must be read-only")
fail_if(gates.key?("environment"), "gates job cannot use a protected environment")
fail_if(promote["environment"] != "release-credentials", "promote job must use the release-credentials environment")
fail_if(rc["needs"] != "gates" || rc["if"] != "needs.gates.outputs.rc != '' && github.ref == 'refs/heads/master'", "RC publication needs a verified master plan")
fail_if(rc["environment"] != "release-credentials" || rc["permissions"] != {"contents" => "write"}, "RC publication must use protected release credentials")
rc_plan = gates.fetch("steps").find { |s| s["id"] == "rc" }
fail_if(!rc_plan["if"].include?("workflow_run.path == '.github/workflows/merge-recovery-soak.yml'") || !rc_plan["if"].include?("steps.candidate.outputs.candidate_tag != ''"), "RC publication requires an exact candidate soak")
fail_if(promote["needs"] != ["gates", "publish_rc"], "promotion must wait for RC publication")
expected_gate = "!cancelled() && needs.gates.result == 'success' && needs.gates.outputs.promotable == 'true' && (needs.gates.outputs.rc == '' || needs.publish_rc.result == 'success')"
fail_if(promote["if"].to_s.strip != expected_gate, "stable promotion requires all gates and any scheduled RC publication")
fail_if(promote.dig("permissions", "contents") != "write", "promote job needs contents: write at the job level")
fail_if(promote.dig("permissions", "pull-requests") != "write", "promote job needs pull-requests: write for the next-version pull request")
fail_if(promote.dig("permissions", "actions"), "promote job must not read Actions; the gates job supplies the evaluation")
[gates, promote].each do |job|
  checkout = job.fetch("steps").first
  fail_if(checkout["uses"].to_s !~ /\Aactions\/checkout@[0-9a-f]{40}\z/, "release jobs must start with a pinned checkout")
  fail_if(checkout.dig("with", "ref") != "${{ github.event.repository.default_branch }}", "release jobs must check out trusted controls from the default branch")
  fail_if(checkout.dig("with", "persist-credentials") != false, "release checkouts must not persist credentials")
  uses = job.fetch("steps").map { |step| step["uses"] }.compact.reject { |value| value.start_with?("./") }
  fail_if(uses.any? { |value| !value.match?(/@[0-9a-f]{40}$/) }, "release promotion actions must use full commit SHAs")
end
release_text = File.read(release_path)
fail_if(release_text.match?(/docker\s+build\b|cargo\s+build\b|buildx\s+build\b|docker\s+push\b/), "release promotion must never rebuild or push layers")
fail_if(release_text.match?(/--force|-f\s+ref=refs\/tags.*--method\s+PATCH|git\s+push\s+.*(--force|-f\b)/), "release promotion must never move a tag")
fail_if(!release_text.include?("imagetools create"), "release promotion must copy the candidate image by digest")
fail_if(!release_text.include?("--verify-tag"), "release promotion must create the release on the verified tag")
fail_if(release_text.include?("--prerelease"), "release promotion must create a stable release, not a prerelease")
fail_if(!release_text.include?("release-gates.sh evaluate"), "release promotion must evaluate gates with release-gates.sh")
fail_if(!release_text.include?("promote-release.sh plan"), "release promotion must execute a promote-release.sh plan")
fail_if(!release_text.include?("promote-release.sh verify-binaries"), "release promotion must verify candidate binaries before publishing")
gates_text = release_text[/  gates:.*?\n  publish_rc:/m].to_s
fail_if(gates_text.match?(/secrets\.(?!GITHUB_TOKEN)/), "gates job may use only the GITHUB_TOKEN")
fail_if(gates_text.match?(/docker login|gh release create|git push|refs\/tags.*-f sha/), "gates job must not publish")
generate = evidence.dig("jobs", "generate")
fail_if(!generate.is_a?(Hash), "release evidence generate job is missing")
expected_condition = "github.ref_name == github.event.repository.default_branch"
fail_if(generate["if"] != expected_condition, "release evidence must run from the default branch")
fail_if(generate.key?("environment"), "release evidence cannot use a protected environment")
external_uses = generate.fetch("steps").map { |step| step["uses"] }.compact.reject { |value| value.start_with?("./") }
fail_if(external_uses.empty?, "release evidence has no pinned actions")
fail_if(external_uses.any? { |value| !value.match?(/@[0-9a-f]{40}$/) }, "release evidence actions must use full commit SHAs")
evidence_text = File.read(evidence_path)
fail_if(!evidence_text.include?("/attempts/${run_attempt}/jobs"), "release evidence must read jobs from the recorded run attempt")

# Shard soak-in enrollment: held state, no permissions, dispatch + stable
# release publication only.
fail_if(soakin_trigger.keys.sort != ["release", "workflow_dispatch"], "soak-in must trigger on release and dispatch only")
fail_if(soakin_trigger.dig("release", "types") != ["published"], "soak-in release trigger must use types: [published]")
fail_if(soakin["permissions"] != {}, "soak-in must have no permissions")
fail_if(soakin.fetch("jobs").keys != ["held"], "soak-in must contain only the held-state job")
fail_if(soakin.dig("jobs", "held", "permissions"), "held soak-in job cannot add permissions")
soakin_text = File.read(soakin_path)
fail_if(!soakin_text.include?("prerelease"), "soak-in must gate out prereleases")

# Canary publisher: workflow_run from CI plus dispatch, least privilege,
# protected environment, pinned actions, and never a rebuild.
fail_if(canary_trigger.keys.sort != ["workflow_dispatch", "workflow_run"], "canary publish must trigger on workflow_run and dispatch only")
fail_if(canary_trigger.dig("workflow_run", "workflows") != ["CI"], "canary publish must follow the CI workflow")
fail_if(canary_trigger.dig("workflow_run", "types") != ["completed"], "canary publish must trigger on completed runs")
fail_if(canary["permissions"] != {}, "canary publish must default to no permissions")
publish = canary.dig("jobs", "publish")
fail_if(!publish.is_a?(Hash), "canary publish job is missing")
fail_if(publish.dig("permissions", "contents") != "write", "canary publish needs contents: write only at the job level")
fail_if(publish.dig("permissions", "actions") != "read", "canary publish needs actions: read at the job level")
fail_if(publish["environment"] != "protected-branch-image-publish", "canary publish must use the protected-branch-image-publish environment")
job_condition = publish["if"].to_s
%w[workflow_run.conclusion workflow_run.event head_branch].each do |fragment|
  fail_if(!job_condition.include?(fragment), "canary publish gate must check #{fragment}")
end
canary_uses = publish.fetch("steps").map { |step| step["uses"] }.compact.reject { |value| value.start_with?("./") }
fail_if(canary_uses.empty?, "canary publish has no pinned actions")
fail_if(canary_uses.any? { |value| !value.match?(/@[0-9a-f]{40}$/) }, "canary publish actions must use full commit SHAs")
canary_text = File.read(canary_path)
fail_if(!canary_text.include?("/attempts/${run_attempt}/jobs"), "canary publish must read jobs from the recorded run attempt")
fail_if(canary_text.match?(/docker\s+build\b|cargo\s+build\b|buildx\s+build\b/), "canary publish must never rebuild")
fail_if(canary_text.match?(/--force|-f\s+ref=refs\/tags.*--method\s+PATCH/), "canary publish must never move a tag")
fail_if(!canary_text.include?("--prerelease"), "canary publish must create a prerelease, not a release")

forbidden = [
  /contents:\s*write/,
  /packages:\s*write/,
  /git push/,
  /docker push/,
  /docker manifest push/,
  /create-github-app-token/,
  /release-action@/,
  /secrets\./,
]
[evidence_path, soakin_path].each do |path|
  text = File.read(path)
  forbidden.each do |pattern|
    fail_if(text.match?(pattern), "#{path} contains publishing or credential access: #{pattern.source}")
  end
end
fail_if(File.read(canary_path).match?(/create-github-app-token|release-action@/), "canary publish must not mint tokens or use release actions")
fail_if(release_text.match?(/create-github-app-token|release-action@/), "release promotion must not mint tokens or use release actions")
# Gate workflows (Phase 3): candidate mode publishes section 8.1 documents
# from one job that alone holds contents: write under release-credentials,
# and the candidate image is pulled by digest, never rebuilt, in that mode.
canary_text = File.read(canary_path)
fail_if(!canary_text.include?("Publish canary images to OCIR"), "canary publish must dual-publish the index to OCIR")
fail_if(!canary_text.match?(/record-images[^\n]*\\\n(?:[^\n]*\n){4}[^\n]*ocir-index-digest/m), "canary publish must record the OCIR index digest")
{ "oci-validation" => oci_path, "merge-recovery-soak" => soak_path }.each do |label, path|
  doc = YAML.load_file(path)
  publish = doc.dig("jobs", "publish_candidate_evidence")
  fail_if(!publish.is_a?(Hash), "#{label} must define the publish_candidate_evidence job")
  fail_if(publish["environment"] != "release-credentials", "#{label} gate publication must use the release-credentials environment")
  fail_if(publish.dig("permissions", "contents") != "write", "#{label} gate publication needs contents: write at the job level")
  fail_if(publish["if"].to_s !~ /candidate_tag != ''/, "#{label} gate publication must run only in candidate mode")
  doc.fetch("jobs").each do |name, job|
    next if name == "publish_candidate_evidence"
    fail_if(job.dig("permissions", "contents") == "write", "#{label} job #{name} must not hold contents: write")
  end
  text = File.read(path)
  fail_if(!text.include?("release-gate-evidence.sh"), "#{label} must write gate documents with release-gate-evidence.sh")
  fail_if(!text.include?("name: release-candidate"), "#{label} must upload the release-candidate marker artifact")
end
# The OCI image steps live in the reusable workflow; the soak's live inline.
reusable_text = File.read("#{File.dirname(oci_path)}/reusable-oci-validation.yml")
fail_if(!reusable_text.match?(/docker pull --platform [^\n]*@\$\{ARCH_DIGEST\}/), "OCI validation candidate mode must pull the image by digest")
fail_if(!reusable_text.match?(/Build Docker Image\n\s+if: inputs\.candidate_tag == ''/m), "OCI validation must skip the source build in candidate mode")
soak_text = File.read(soak_path)
fail_if(!soak_text.match?(/docker pull --platform [^\n]*@\$\{amd64_digest\}/), "soak candidate mode must pull the image by digest")
fail_if(!soak_text.match?(/Build node image\n\s+if: needs\.schedule_gate\.outputs\.candidate_tag == ''/m), "soak must skip the source build in candidate mode")
ci = YAML.load_file(ci_path)
ci_trigger = trigger(ci)
pull_request_trigger = ci_trigger["pull_request"]
fail_if(!pull_request_trigger.is_a?(Hash) || pull_request_trigger.key?("branches"), "CI must run checks for every pull request base")
fail_if(!pull_request_trigger.fetch("types", []).include?("edited"), "CI must rerun when a stacked pull request base changes")
fail_if(pull_request_trigger.fetch("types", []).include?("labeled"), "CI must not run on labeled events: a label run replaces the checks of the head")
heavy_label = YAML.load_file("#{File.dirname(ci_path)}/ci-heavy-label.yml")
heavy_label_trigger = trigger(heavy_label)
fail_if(heavy_label_trigger.keys != ["pull_request_target"] || heavy_label_trigger.dig("pull_request_target", "types") != ["labeled", "unlabeled"], "CI Heavy Label must run on pull_request_target labeled and unlabeled events only")
rerun = heavy_label.dig("jobs", "rerun")
fail_if(rerun.nil? || rerun["if"].to_s !~ /github\.event\.label\.name == 'ci-heavy'/ || rerun["if"].to_s !~ /head\.repo\.full_name == github\.repository/, "CI Heavy Label must act only on the ci-heavy label of a pull request from this repository")
waiver_terms = ["github.event.label.name == 'ci-heavy-waived'", "github.event.action == 'unlabeled'", "contains(github.event.pull_request.labels.*.name, 'ci-heavy-waived')", "!contains(github.event.pull_request.labels.*.name, 'ci-heavy')"]
fail_if(rerun && waiver_terms.any? { |x| !rerun["if"].to_s.include?(x) }, "CI Heavy Label must rerun CI when a waiver takes effect: ci-heavy-waived present and ci-heavy absent")
rerun_env = rerun && rerun.fetch("steps", []).map { |step| step["env"] }.compact.reduce({}, :merge)
fail_if(rerun && rerun_env["WANT_HEAVY"] != "${{ contains(github.event.pull_request.labels.*.name, 'ci-heavy') }}", "CI Heavy Label must pass the current ci-heavy state as WANT_HEAVY")
fail_if(rerun && rerun["permissions"] != {"actions" => "write", "contents" => "read", "pull-requests" => "write"}, "CI Heavy Label must hold only actions: write, contents: read, and pull-requests: write for labels")
removal_terms = ["github.event.sender.login == github.event.pull_request.user.login", "contains(fromJSON('[\"OWNER\", \"MEMBER\"]'), github.event.pull_request.author_association)", "github.event.pull_request.base.ref != 'ca-release'"]
fail_if(rerun && removal_terms.any? { |x| !rerun["if"].to_s.include?(x) }, "CI Heavy Label must treat a ci-heavy removal by an organization member who authored the pull request as a waiver, except into ca-release")
record = rerun && rerun.fetch("steps", []).find { |step| step["run"].to_s.include?("record-ci-heavy-waiver.sh") }
fail_if(rerun && (record.nil? || (removal_terms + ["!contains(github.event.pull_request.labels.*.name, 'ci-heavy-waived')"]).any? { |x| !record["if"].to_s.include?(x) }), "CI Heavy Label must record the author's removal as ci-heavy-waived before the rerun")
fail_if(rerun && record && rerun["steps"].index(record) > rerun["steps"].index { |step| step["run"].to_s.include?("rerun-ci-for-heavy-label.sh") }.to_i, "CI Heavy Label must record the waiver before it reruns CI")
fail_if(rerun && rerun.fetch("steps", []).any? { |step| step.dig("with", "ref") }, "CI Heavy Label must check out the base branch")
fail_if(!File.read(ci_path).include?("pull_request_has_heavy_label"), "Resolve Target must read the current ci-heavy label for a rerun")
promote_flow = YAML.load_file("#{File.dirname(ci_path)}/promote-and-backmerge.yml")
{ "target_ref" => YAML.load_file(soak_path), "operation" => promote_flow }.each do |field, workflow|
  inputs = trigger(workflow).fetch("workflow_dispatch").fetch("inputs")
  fail_if(inputs.keys.first != field || !inputs.dig(field, "description").to_s.start_with?("Leave “Use workflow from” set to master."),
          "#{workflow.fetch("name")} must show the master branch instruction on its first input (#{field})")
end
fail_if(trigger(promote_flow).dig("workflow_dispatch", "inputs", "operation", "options") != %w[promote backmerge ca-promote ca-sync], "Promote and Back-merge must offer promote, backmerge, ca-promote, and ca-sync")
fail_if(trigger(promote_flow)["workflow_run"] != {"branches"=>["master"], "workflows"=>["Merge Recovery Soak"], "types"=>["completed"]}, "CA tags must follow master soak completions")
guard = promote_flow.dig("jobs", "open", "if")
fail_if(!guard.include?("Merge Recovery Soak [ca-release]") || !guard.include?("conclusion == 'success'") || !guard.include?("head_repository.full_name == github.repository"), "CA tags require a passing CA soak from this repository")
tag = promote_flow.dig("jobs", "open", "steps").find { |s| s["run"].to_s.include?("tag-ca-release.sh --auto") }
fail_if(tag["if"] != "github.event_name == 'workflow_run'" || tag.dig("env", "CA_TAG_WRITE_TOKEN") != '${{ steps.promotion-token.outputs.token }}', "CA tag CI requires the promotion app after the soak")
open_step = promote_flow.dig("jobs", "open", "steps").to_a.find { |step| step["name"] == "Open the pull request" }
fail_if(open_step["if"] != "github.event_name == 'workflow_dispatch'", "a completed soak must never open a promotion pull request")
fail_if(open_step.nil? || open_step["run"].to_s !~ /ca-sync\)\s*\n\s*BACKMERGE_SOURCE=dev BACKMERGE_TARGET=ca-canary \\\n.*open-backmerge-pr\.sh/m, "The ca-sync operation must open a dev -> ca-canary sync with open-backmerge-pr.sh")
fail_if(ci_trigger.dig("workflow_dispatch", "inputs", "target_sha", "default") != "", "CI dispatch must accept an optional exact target SHA")
fail_if(ci_trigger.dig("workflow_dispatch", "inputs", "top_pull_request", "default") != "", "CI dispatch must accept an optional top pull request")
build_base = ci.dig("jobs", "build_base")
fail_if(build_base.dig("outputs", "TARGET_SHA") != "${{ steps.target.outputs.target_sha }}", "Resolve Target must export the validated target SHA")
fail_if(build_base.dig("outputs", "MERGE_BASE_SHA") != "${{ steps.target.outputs.merge_base_sha }}", "Resolve Target must export the synthetic base SHA")
fail_if(build_base.dig("outputs", "RUN_HEAVY") != "${{ steps.target.outputs.run_heavy }}", "Resolve Target must export the Integration Pipeline decision")
build_steps = build_base.fetch("steps")
target_step = build_steps.find { |step| step["id"] == "target" }
target_body = target_step&.dig("run").to_s
fail_if(!target_body.include?('compare/${base}...${merge_base}'), "CI must verify synthetic base ancestry")
fail_if(target_body.include?("stack-children"), "an open child pull request must not bypass protected-branch Integration Pipeline")
target_upload = build_steps.find { |step| step["name"] == "Upload exact target evidence" }
fail_if(!pinned_action?(target_upload&.dig("uses").to_s, "actions/upload-artifact", ci_path), "CI target evidence upload must use a full action SHA or a locked release tag")
pipeline = ci.dig("jobs", "pipeline")
fail_if(pipeline["if"] != "needs.build_base.outputs.RUN_HEAVY == 'true'", "Integration Pipeline must use the validated stack decision")
fail_if(pipeline.dig("with", "checkout_ref") != "${{ needs.build_base.outputs.TARGET_SHA }}", "Integration Pipeline must check out the validated target SHA")
ci_text = File.read(ci_path)
fail_if(!ci_text.include?("merge_commit_sha"), "CI must validate the current pull request synthetic merge")
fail_if(!ci_text.include?('run_heavy=$run_heavy'), "CI must persist the Integration Pipeline decision")
fail_if(!ci_text.include?("ci-target-${{ github.run_attempt }}"), "CI must upload attempt-specific target evidence")
%w[commit_policy static_checks script_tests soak_harness_tests deny markdown_link_check test].each do |job_name|
  checkout = ci.dig("jobs", job_name, "steps").find { |step| step["name"] == "Checkout" }
  fail_if(checkout&.dig("with", "ref") != "${{ needs.build_base.outputs.TARGET_SHA }}", "#{job_name} must check out the validated target SHA")
end
script_steps = ci.dig("jobs", "script_tests", "steps")
fail_if(script_steps.none? { |step| step["run"].to_s.include?("test-pre-push-hook.sh") }, "Script Tests must test pre-push hook behavior")
fail_if(script_steps.none? { |step| step["run"].to_s.include?("test-ci-stack-gate.sh") }, "Script Tests must run CI stack gate tests")
def check_gate(workflow, job, *conditions)
  terms = workflow.dig("jobs", job, "if").to_s.split("&&").map(&:strip)
  expected = ["!cancelled()", *conditions]
  fail_if(terms.sort != expected.sort, "#{workflow['name']} / #{job} must require #{expected.join(' && ')}")
end

check_gate(ci, "coverage_summary", "github.event_name == 'pull_request'", "needs.test.result != 'skipped'", "needs.test_casper.result != 'skipped'")
check_gate(ci, "test_casper_gate", "needs.test_casper.result != 'skipped'")
fork_ci = YAML.load_file("#{File.dirname(ci_path)}/ci-fork-pr.yml")
%w[integration_tests_amd64 integration_tests_arm64].each do |job_name|
  check_gate(ci, job_name, "needs.pipeline.result != 'skipped'")
  check_gate(fork_ci, job_name, "github.event.pull_request.head.repo.fork == true")
end
link_job = ci.dig("jobs", "markdown_link_check")
link_condition = link_job["if"].to_s
fail_if(!link_condition.include?("github.event_name != 'pull_request'"), "Markdown link checks must run outside pull requests")
fail_if(!link_condition.include?("github.base_ref"), "Markdown link checks must limit pull-request bases")
link_steps = link_job.fetch("steps")
first_link_check, link_retry = link_steps.select { |step| step["uses"].to_s.start_with?("lycheeverse/lychee-action@") }
fail_if(first_link_check.nil? || link_retry.nil?, "Markdown Link Check must have an initial check and a retry")
fail_if(first_link_check["continue-on-error"] != true, "The initial link check must allow the retry to run")
fail_if(link_retry["if"] != "steps.#{first_link_check.fetch('id')}.outcome == 'failure'", "Retry link checks only after the initial check fails")
fail_if(link_retry["continue-on-error"] == true || link_retry.dig("with", "fail") != true, "A failed retry must fail Markdown Link Check")
fail_if(first_link_check["uses"] != link_retry["uses"] || first_link_check["with"] != link_retry["with"], "Both link checks must use the same action and inputs")
fail_if(first_link_check.dig("with", "args") != '${{ env.MARKDOWN_LINK_CHECK_ARGS }}', "Both link checks must use the shared Markdown link arguments")
accepted = link_job.dig("env", "MARKDOWN_LINK_CHECK_ARGS").to_s.scan(/--accept\s+(\S+)/).flatten
fail_if(accepted.size != 1 || accepted.first.split(",").sort != %w[200..=299 403 429 502 503 504], "Markdown Link Check must accept HTTP 502, 503 and 504 and reject 404 and 500")

# Deployment train setup (Phase 5): manual, default-branch only, one job
# whose only write permission is actions (the optional ci.yml dispatch), no
# protected environment, pinned actions, and never a tag, release, image,
# or branch mutation.
train = YAML.load_file(train_path)
train_trigger = trigger(train)
fail_if(train_trigger.keys != ["workflow_dispatch"], "deployment train must be manual only")
fail_if(train_trigger.dig("workflow_dispatch", "inputs", "manifest_path", "required") != true, "deployment train dispatch must require manifest_path")
fail_if(train["permissions"] != {}, "deployment train must default to no permissions")
fail_if(train.fetch("jobs").keys != ["setup"], "deployment train must contain the setup job only")
setup = train.dig("jobs", "setup")
fail_if(setup["if"] != "github.ref_name == github.event.repository.default_branch", "deployment train must run from the default branch")
fail_if(setup["permissions"] != {"actions" => "write", "contents" => "read", "pull-requests" => "read"}, "deployment train setup permissions must be actions:write, contents:read, pull-requests:read")
fail_if(setup.key?("environment"), "deployment train setup cannot use a protected environment")
setup_uses = setup.fetch("steps").map { |step| step["uses"] }.compact.reject { |value| value.start_with?("./") }
fail_if(setup_uses.empty?, "deployment train has no pinned actions")
fail_if(setup_uses.any? { |value| !value.match?(/@[0-9a-f]{40}$/) }, "deployment train actions must use full commit SHAs")
train_text = File.read(train_path)
fail_if(train_text.match?(/docker\s+(build|push|login)|buildx|gh release|git push|refs\/tags|secrets\.(?!GITHUB_TOKEN)/), "deployment train setup must not publish or use secrets beyond GITHUB_TOKEN")
fail_if(!train_text.include?("release-train.sh validate-manifest"), "deployment train must validate the manifest with release-train.sh")
fail_if(!train_text.include?("release-train.sh validate-stack"), "deployment train must verify the stack chain with release-train.sh")
fail_if(!train_text.include?("release-train.sh validate-top-merge"), "deployment train must verify the top synthetic merge")
fail_if(!train_text.include?("release-train.sh validate-version"), "deployment train must verify the source version with release-train.sh")
fail_if(!train_text.include?("release-train.sh plan-ci"), "deployment train must plan CI evidence with release-train.sh")
fail_if(!train_text.include?("release-train.sh validate-ci-evidence"), "deployment train must validate exact CI target and Integration Pipeline evidence")
fail_if(train_text.scan("release-train.sh validate-stack").length != 2, "deployment train must validate the full stack before and after CI")
fail_if(!train_text.include?("release-train.sh validate-current-stack"), "deployment train must compare the post-CI stack record")
fail_if(!train_text.include?(".stack.members[].pull_request"), "deployment train must refresh every stack member after CI")
fail_if(!train_text.include?("--paginate"), "deployment train must read every matching CI run page")
fail_if(!train_text.include?("--jq '.workflow_runs[]'"), "deployment train must combine paginated CI runs")
fail_if(!train_text.include?("-f event=workflow_dispatch"), "deployment train must filter CI runs by event")
fail_if(!train_text.include?('-f branch="$DEFAULT_BRANCH"'), "deployment train must filter CI runs by trusted branch")
fail_if(!train_text.include?('gh workflow run ci.yml --ref "$DEFAULT_BRANCH"'), "deployment train must dispatch the trusted default-branch CI workflow")
fail_if(!train_text.include?('-f target_sha="$merge_sha" -f top_pull_request="$top"'), "deployment train must dispatch CI for the exact top merge")
fail_if(!train_text.include?('/attempts/${run_attempt}/jobs'), "deployment train must read jobs from the selected run attempt")
fail_if(!train_text.match?(/\.github\/deployment-trains\/\*\.yml\)/), "deployment train must constrain manifest_path to .github/deployment-trains/")
pre_push_text = File.read(pre_push_path)
[
  "check-workflow-invariants.sh",
  "test-ci-stack-gate.sh",
  "test-release-train.sh",
  "test-release-workflows.sh",
].each do |script|
  fail_if(!pre_push_text.include?(script), "pre-push must run #{script}")
end
fail_if(!pre_push_text.include?('pid_ci'), "pre-push must wait for the CI unit test suite")
fail_if(!pre_push_text.include?('SKIP_CI_TESTS'), "pre-push must expose the CI unit test skip control")
puts "release workflow tests passed"
RUBY
