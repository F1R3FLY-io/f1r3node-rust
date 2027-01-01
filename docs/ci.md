# CI Jobs and Check Names

This page lists the jobs of `.github/workflows/ci.yml`, `.github/workflows/ci-fork-pr.yml`, and `.github/workflows/_integration-pipeline.yml`. Each job has one purpose, and its name states that purpose. A red check therefore tells the reader which kind of work failed.

## Workflow revisions and branch previews

Ordinary `pull_request` CI already runs the proposed merge revision.
`Resolve Target` selects `github.sha`, and the test jobs check out that revision.
The local call to `_integration-pipeline.yml` uses the same revision as its caller.
Its code checkouts receive the resolved target SHA.
CI changes can therefore be tested in a pull request before promotion to `master`.

For a manual branch preview, select **CI**, select **Run workflow**, and choose the pushed branch under **Use workflow from**.
Leave `target_sha` and `top_pull_request` empty.
The workflow and source checkout then use the selected branch revision.
The equivalent command is:

```bash
env -u GITHUB_TOKEN gh workflow run ci.yml --ref ci/workflow-preview
```

Replace `ci/workflow-preview` with the pushed branch name.
This dispatch runs the existing GitHub-hosted checks.
Full OCI validation still uses a pull request with `ci-heavy` and the existing eligibility rules.
Manual previews do not publish images or releases.
The workflow must already exist on the default branch for GitHub to offer its dispatch entry point.

Trusted execution keeps separate revision rules:

| Path | Workflow and script revision | Reason |
| --- | --- | --- |
| Protected Head Guard and CI Heavy Label | Trusted base branch under `pull_request_target` | Pull request changes cannot supply scripts to their write tokens. |
| Fork integration validation | Trusted workflow, approved fork source, and candidate harness pin | Existing launch approval and credential isolation remain required. |
| Commit Policy Team | `master` under `workflow_run` | Reads organization membership without exposing its App credential to PR CI. |
| Promote and Back-merge and Release Train Daily Back-merge | `master` only | The protected `release-credentials` environment holds the promotion app credentials. |
| Merge Recovery Soak | `master`, except for [manual workflow tests on `dev`](soak-benchmarks.md#test-a-soak-workflow-change-on-dev) | `target_ref` selects the code to test, not the workflow branch. |
| Deployment Train exact-merge CI | Trusted default-branch workflow, separate candidate `target_sha` | Release evidence binds the control revision separately from the candidate revision. |

The deployment train dispatch intentionally retains the trusted default branch, currently `master`.
Use ordinary PR CI or a plain branch dispatch to test workflow changes.
Promotion operations retain temporary `promote/*` and `backmerge/*` heads.
Their operation input selects the direction, while their workflow branch remains `master`.

`test-ci-workflow-refs.sh` checks these boundaries.
`test-ci-stack-gate.sh` checks event revision selection and exact-target dispatches with mocked GitHub responses.
See the GitHub documentation for [workflow events](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows) and [local reusable workflows](https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows).

### Action pins

Each `uses:` reference to an action in another repository gives the full 40-character commit SHA.
A trailing comment gives the release tag of that commit, for example `# v4.6.2`.
A tag or a branch name is not a permitted reference, because its owner can move it to different code.
Local references that start with `./` do not need a pin.
The only exception is a workflow that the workflow dependency lockfile covers.

The repository setting **Require actions to be pinned to a full-length commit SHA** enforces this rule.
A workflow run that reaches a reference without a full SHA fails, unless the lockfile covers the workflow.
To update an action, replace the SHA and the tag comment in one change.

The rule also applies to the actions that a pinned action uses.
A composite action can have a full SHA and still call a second action by tag.
The run then fails when it reaches the second action.
Before you pin an action, make sure that the release pins its own actions.
For example, `actions/upload-pages-artifact` pins its inner action from v4.0.0.

Three workflows publish the soak dashboard to GitHub Pages: `merge-recovery-soak.yml`, `soak-checkpoint-publish.yml`, and `soak-dashboard-pages.yml`.
Each one uses `actions/upload-pages-artifact` one time, and all three use the same commit.
`check-workflow-invariants.sh` checks this rule.
Update the three references in one change.
`merge-recovery-soak.yml` is a soak cleanup artifact, so the change also needs a new signed soak-cleanup package.

### Workflow dependency lockfile

`.github/workflows/actions.lock` is the workflow dependency lockfile.
For each covered workflow, it records the commit of each action that the workflow uses.
It also records the commits of the actions that those actions use.
GitHub Actions runs the recorded commit and refuses a commit that the recorded tag does not contain.

The `gh actions-lock` extension of the GitHub CLI writes the lockfile.
Do not edit the lockfile by hand.
The lockfile covers `ci.yml` and `_integration-pipeline.yml`.
The other workflows keep full commit SHA references.

In a covered workflow, each `uses:` reference gives the full release tag, for example `actions/checkout@v5.1.0`.
The extension replaces a full SHA with the release tag of the same commit.
The `supply-chain` test accepts a tag only when the lockfile lists the reference for that workflow with a commit.

To update an action in a covered workflow:

1. Change the release tag in the `uses:` reference.
2. Run `gh actions-lock .github/workflows/ci.yml .github/workflows/_integration-pipeline.yml`.
3. Commit the workflow and the lockfile in one change.

Always give the workflow paths.
A run without paths adds all workflows to the lockfile and replaces their SHA references.

When you review a lockfile change, a different `commit` value means that the workflow runs different code.
A different `owner_id` or `repo_id` value means that a different repository now has the action name.
Find the cause before you approve that change.

### Candidate integration pins

The test harness follows `SYSTEM_INTEGRATION_REF` in `.github/oci-validation.env` at the exact node commit under test.
The workflow branch does not override this value.

| Test path | Pin source |
| --- | --- |
| Ordinary PR CI | Proposed merge commit |
| Plain manual CI dispatch | Selected branch commit |
| Deployment Train exact-merge CI | Candidate `target_sha`, even when the workflow runs from `master` |
| Approved fork CI and Full OCI PR validation | Reviewed head commit in its source repository |
| Full OCI candidate validation | Candidate source commit, checked against the release evidence |
| Soak integration preflight and segments | Resolved soak target commit |
| Heartbeat benchmark | Resolved benchmark target commit |

The [pin reader](../.github/scripts/read-system-integration-pin.sh) treats candidate configuration as data.
It requests the file at the full commit SHA and requires exactly one valid pin declaration.
A missing or malformed pin fails validation without a fallback to the workflow pin.
The reader does not execute the configuration file or candidate scripts.

Credential-bearing runner launch and cleanup jobs retain the pin from their trusted workflow or control revision.
Candidate pins select the test harness in jobs that do not hold OCI or promotion app credentials.
Promotion and back-merge credentials remain restricted to `master`.
The soak workflow already separates its candidate harness from its trusted launcher.

[Candidate-pin tests](../.github/scripts/test-system-integration-pin.sh) execute the CI and Full OCI resolution steps with different candidate and control pins.
The heartbeat tests exercise the same separation.
Workflow revision tests preserve the soak target-pin wiring and credential boundaries.

Existing queued or completed runs retain their original workflow revision.
Push these changes to test ordinary PR CI.
Promote the trusted control changes through `dev` to `master` before validating the default-branch dispatch paths.
Then confirm that the reported integration pin matches each selected candidate.

## Categories

| Category | Meaning |
| --- | --- |
| Gate | Collects the results of other jobs into one check. It runs no check of its own. |
| Static check | Reads files and history. It runs no program under test. |
| Script test | Runs a behavioral test of a CI, release, or soak script. It needs no Rust build. |
| Soak harness test | Builds the `casper-soak` harness and runs the real soak driver, also in Docker containers. |
| Unit test | Runs the tests of a crate once under `cargo llvm-cov` and records the line coverage of that run. |
| Build | Builds a release artifact or a Docker image. |
| Integration test | Runs a node network on ephemeral runners. |
| Setup | Resolves the target commit and the run decisions for the other jobs. |

## Jobs of `ci.yml`

| Job id | Check name | Category | Needs |
| --- | --- | --- | --- |
| `build_base` | Resolve Target | Setup | none |
| `promotion_source` | Promotion Source | Static check | none |
| `ci_parity` | CI Parity | Static check | `build_base` |
| `commit_policy` | Commit Policy | Static check | `build_base` |
| `static_checks` | Static Checks | Static check | `build_base` |
| `script_tests` | Script Tests | Script test | `build_base` |
| `soak_harness_tests` | Soak Harness Tests | Soak harness test | `build_base` |
| `deny` | cargo-deny | Static check | `build_base` |
| `markdown_link_check` | Markdown Link Check | Static check | `build_base` |
| `test` | Test (*crate*) | Unit test | `build_base`, `static_checks` |
| `test_casper` | Test (casper *n*/2) | Unit test | `build_base`, `static_checks` |
| `coverage_summary` | Coverage Summary | Gate | `build_base`, `test`, `test_casper` |
| `test_casper_gate` | Test Gate (casper) | Gate | `test_casper`, `coverage_summary` |
| `pipeline` | Integration Pipeline | Build and integration test | `build_base`, `static_checks`, `script_tests` |
| `integration_tests_amd64` | Integration Gate (amd64) | Gate | `build_base`, `pipeline` |
| `integration_tests_arm64` | Integration Gate (arm64) | Gate | `build_base`, `pipeline` |
| `notify_queue_failure` | Notify Queue Failure | Notification | `pipeline`, both integration gates |
| `release_docker_image` | Release Docker Image | Build | the checks above |
| `release_packages` | Release Packages | Build | the checks above |

The Integration Pipeline waits for Static Checks and Script Tests. A failed inexpensive check therefore does not start ephemeral OCI runners. Script Tests covers the runner launch, tagging, and reclaim scripts that the pipeline uses.

The Integration Pipeline does not wait for Soak Harness Tests. That job tests only the casper-soak tool, which the pipeline does not run, and it takes approximately 18 minutes. The merge queues and the release jobs still require it.

### Workflow cancellation

A new pull request revision or a `ci-heavy` rerun can cancel a workflow before the tests finish.
With `always()`, four jobs could still run and report failures caused by that cancellation.

- Coverage Summary found no coverage files because the test jobs stopped before upload.
- Test Gate (casper) treated the cancelled shard matrix as a test failure.
- Integration Gate (amd64) and Integration Gate (arm64) reported failures for cancelled tests on their respective architectures.

These jobs now use `!cancelled()` so they stop or skip when GitHub cancels the workflow.
The integration gates for pull requests from forks use the same condition.
The gates still evaluate failed dependencies while the workflow remains active.
They reject missing required coverage, a cancelled Casper shard, or a failed integration test.

### Unit tests and coverage

Each Test job runs the tests of its crate one time, under `cargo llvm-cov`, with `.github/scripts/run-crate-tests.sh`. The job writes the line coverage of that run as an lcov file and uploads it as the `coverage-<crate>` artifact. The two casper shards upload `coverage-casper-1` and `coverage-casper-2`. The job writes the report before the doctests run, so doctests do not count toward coverage.

On a pull request, Coverage Summary reads these files with `.github/scripts/coverage-summary.sh`. The script counts each source line of a crate one time, from the `DA` records of the lcov files. A line is covered when any shard ran it. Each crate and the workspace must have at least 80% line coverage. Test Gate (casper) fails when Coverage Summary fails.

The `DA` count can be different from the line totals that `cargo llvm-cov report --json` prints. Across the crates, it gives a result from 0.03 points lower to 1.8 points higher. The script uses the `DA` count because the shards of one crate can be merged line by line only from those records.

### Static Checks

1. Verify workflow security invariants (first, before the toolchain install)
2. Verify Dockerfile workspace copies: every Cargo workspace member has a `COPY` into the builder stage of `node/Dockerfile`
3. Verify supply-chain controls
4. Check formatting
5. Run clippy

### Markdown Link Check

The job checks local links and repository-hosting URLs. It excludes one immutable copy of the prior validation ledger: `docs/cbc-evidence/history/f373d6ce5659b6b342c6e7f3e5993b84d770e0e108c24f58a080ac5cfd745f58-casper-src-rust-validate-rs.md`.
That copy retains links relative to the original ledger directory. Its bytes and content digest remain unchanged. Current ledgers and other history files still receive link checks.

Lychee accepts HTTP 502, 503, and 504 from repository hosts, even if the error persists.
If the check fails for another reason, the job waits 15 seconds and runs the same check again.
A persistent HTTP 404 or 500 response fails the job.

PR #1009 uses the integration harness pin of `master`, system-integration `54f89b684fb64aa0357e23d266d734782f17cb62`. It descends from merge `e155ed6d22466747a8fa73d3a2e8d0acf84e59bb`, which includes the standalone recreation fix from PR #182.
The fix replaces stale Docker handles and preserves retired logs and their test ownership.

```yaml cross-reference
reference:
  purpose: evidence
  repository: https://github.com/F1R3FLY-io/system-integration
  checkout: ../../system-integration
  revision: 54f89b684fb64aa0357e23d266d734782f17cb62
  path: integration-tests/test/infra/providers/docker.py
  url: https://github.com/F1R3FLY-io/system-integration/blob/54f89b684fb64aa0357e23d266d734782f17cb62/integration-tests/test/infra/providers/docker.py
```

### Commit Policy

The job verifies commit identities in pull requests. It reads the pull request head SHA, so it has no cache step. A cache step in the same job matches the CodeQL rule `actions/cache-poisoning/poisonable-step`. The step fetches commit objects only.

Ordinary pull requests use the base commit's checker and denied identities list. Before these files reach the base branch, the step uses the copies in the pull request. Approved workflow transfers can use verified source policy as described below.

The policy base is the first parent of GitHub's proposed merge commit, pinned by `github.sha`.
The job requires two parents and verifies that the second matches the event's PR head.
PR payload metadata can retain an older base SHA after the target branch advances.
The original payload base SHA serves only transfer metadata checks.
The resolved merge target selects trusted policy, ratified history, and the checked commit range.

`.github/scripts/commit-policy-exemptions.sh` lists the exempt commits: the commits of a human pull request author, and the contributor commits of an imported fork pull request. The step runs the base copy of that script.

Approved branch transfers can also use source history to ratify identities. This prevents a target branch from rejecting authors already accepted on the source.

| Target | Temporary head | Protected source |
|---|---|---|
| `master` | `promote/*` | `dev` |
| `dev` | `backmerge/master-*` | `master` |
| `ca-canary` | `ca/sync-dev-*` | `dev` |
| `ca-canary` | `backmerge/ca-release-*` | `ca-release` |
| `ca-release` | `promote/ca-release-*` | `ca-canary` |

The base copy of `.github/scripts/commit-policy-source.sh` normally validates each transfer. Both PR repositories must match the workflow repository. The API head must match the event head. The source must be protected.

After validation, the checker finds all merge bases between the PR head and the protected source tip. Those shared ancestors add accepted source authors to the ratified set. This supports snapshots and later base updates. PR-only commits and later source commits cannot ratify identities absent from shared history. Denied identities and forbidden trailers still fail. Ordinary feature PRs and forks retain their existing checks.

Workflow transfers can install policy when the target lacks the source validator. This also replaces the older checker used by such targets. The PR author must be `f1r3node-promotion[bot]`, with account type `Bot`. The temporary head must match an approved route above.

Before loading source code, inline workflow checks verify both repositories, branch names, commit SHAs, and the author against the event. The source branch must be protected. The job selects a common ancestor of the event head and the captured source tip as the policy revision. This revision belongs to accepted source history and the transferred history.

The job loads the source validator, checker, and exemption script from that verified revision. It combines the target and source denied lists. Target history and shared source history both ratify identities. A missing policy file or failed validator stops the job. Unmerged head edits and later source policy cannot replace the selected policy.

Targets with the source validator retain their existing policy. Other PRs into targets without the validator use target-only ratification and report a notice. They never execute a PR copy of the source validator. A trusted validator failure stops the job.

After this fix reaches `dev`, the normal promotion workflow can transfer its policy into `ca-canary`. No separate policy-only PR or force push is required. An existing sync needs the updated CI workflow in its head before it can use this behavior.

#### Sync commit identity

For a [dev sync](#dev-sync), the promotion app can create one empty commit on the selected `dev` commit. The [Commit Policy job](../.github/workflows/ci.yml) checks the app identity on the pull request and the GitHub signature verification result for that commit. The branch suffix must match the shared `dev` commit. The sync commit must have that single parent, the same tree, and the expected sync message.

The exemption covers only that commit. The [identity checker](../.github/scripts/check-commit-trailers.sh) accepts the same commit in later transfers without granting general trust to the app email. Denied identities and forbidden trailers still fail. The rules for human authors and `ci-maintainers` stay the same.

#### Maintainer author identities

Active members of `@F1R3FLY-io/ci-maintainers` can author PR commits without a separate identity registry.
GitHub must attribute each exempt commit to that member's human account.
The check uses the commit's author account, not its committer, display name, or an email domain.
This association does not verify a cryptographic commit signature.

The existing history and contributor exemptions run first.
If the checker still rejects an unknown author, CI loads `commit-policy-team.sh` from the accepted policy revision.
Approved transfers can use the verified source policy revision described above.
A PR-only script cannot supply its own team exemptions.
The helper skips authors already accepted through history or the existing contributor exemptions.

[Commit Policy Team](../.github/workflows/commit-policy-team.yml) runs when ordinary PR CI enters `in_progress`, including reruns.
The `workflow_run` event uses trusted `master` code.
The helper checks out only that trusted revision and reads active team members with a separate App token.
The protected `release-credentials` environment and an explicit branch guard restrict this credential to `master`.
The helper never checks out or executes PR code.

The helper publishes a temporary membership artifact for the originating CI run ID and attempt.
Ordinary CI has read-only API permissions and receives no App credential.
It checks the artifact publisher's repository, workflow path, event, branch, and successful completion.
It also checks the snapshot's repository, team, run ID, and attempt.
A snapshot from another run, an earlier attempt, or a branch-controlled publisher cannot grant an exemption.
Artifacts expire after one day and are not committed to the repository.

CI matches the team snapshot against GitHub's author attribution for each candidate commit SHA.
For commits missing from the PR API's 250-commit listing, it reads the individual commit endpoint.
Unmapped accounts, bots, and nonmembers receive no team exemption.
A failed API request or unavailable trusted snapshot cannot grant an exemption.
CI waits up to five minutes for a successful publisher before reporting that the team snapshot is unavailable.
Known authors do not acquire this dependency when the existing check passes.

The [denied identities](../.github/denied-identities.txt) still take precedence, including domain denials.
Co-author identities still need accepted history, and forbidden session trailers still fail.
The local commit hook retains its history-based behavior and makes no team API request.

Removing someone from the team removes this additional author exemption on later CI runs.
It does not revoke identities already accepted through history or other existing exemptions.
Use the denied list when an identity must be blocked regardless of its history or membership.
Existing reviews, required check names, Mergify conditions, and release policies remain unchanged.

Rollout requires these maintainer steps:

1. Install a dedicated identity-reader GitHub App in `F1R3FLY-io` with organization **Members: read** permission and no repository write permissions.
2. Configure `IDENTITY_APP_ID` and `IDENTITY_APP_PRIVATE_KEY` in the existing `release-credentials` environment as a variable and secret, respectively.
3. Retain that environment's `master`-only deployment rule and existing approval controls.
4. Merge the reviewed change into `dev`, then promote it to `master` so the trusted helper can run.
5. Run `just ca-sync` to transfer the accepted policy to `ca-canary` through its workflow-created PR and Mergify.
6. Refresh affected PR merge revisions and run fresh CI. Check the corresponding **Commit Policy Team** run if membership lookup fails.

Until the helper reaches `master` and its App is configured, new team exemptions cannot take effect.
Existing history and contributor exemptions still work.
Membership is captured for each CI attempt. A rerun reads a new snapshot.
GitHub documents the [team API permissions](https://docs.github.com/en/rest/teams/members#list-team-members) and [workflow run events](https://docs.github.com/en/actions/reference/workflows-and-actions/events-that-trigger-workflows#workflow_run).

### Script Tests

The release workflow tests check that this job runs both the pre-push hook tests and the stack CI gate tests.
They separately check that the local pre-push hook runs the stack CI gate tests.
Contributors can skip local hooks, so the local check alone cannot ensure that GitHub runs both suites.

The job runs these script tests:

- Commit trailer check
- Commit Policy exemptions
- Commit Policy team membership
- Commit Policy source history
- Commit Policy bootstrap
- Workflow revision selection
- Candidate integration pin selection
- Pre-push hook
- Stack CI gate
- Image publish tags
- Soak schedule routing
- System-integration node capability contract
- System-integration repin helper
- Release evidence
- Release gates
- Promotion pull request opener
- Release promotion
- Release gate evidence
- Deployment train validator
- Deployment train manifests
- Release workflows
- TLA+ gate classification and routing
- Coverage summary aggregation
- Soak summary aggregation
- Soak verdicts
- Latency benchmark readiness and finalization
- Integration preflight driver
- Heartbeat timing driver
- Soak dashboard restoration
- Casper crash backtraces

### Casper crash backtraces

The `Test (casper N/2)` jobs keep the core file of a crashed test process. After a failure, `casper-crash-backtraces.sh report` prints a backtrace of every thread to the job log. The jobs also upload it in the `test-logs-casper-*` artifact. The script deletes each core file after it reads the file. It does not change the result of the job. See issue #911.

### Soak Harness Tests

1. Build the soak harness
2. Verify soak fail-closed driver (`scripts/bench/test-run-merge-recovery-soak.sh`)
3. Verify isolated disk admission and emergency scenarios (`scripts/bench/test-soak-disk-admission.sh`)
4. Verify the disk admission failure report and bounded-command liveness (`scripts/bench/test-soak-disk-admission-timing.sh`, with `SOAK_DISK_TEST_SKIP_TIMING=1`)
5. Test the PR discharge check and run it on pull requests, including fork contributions.

#### CbC discharge on pull requests

Soak Harness Tests checks the PR head in a clean local clone. It uses the merge base of the event's base and head commits.
Changes on the target branch after that merge base do not add work to the PR.
The check uses the same trusted public signers as the cleanup check, including the pinned fallback for forks.

The check selects added and modified `cbc=mandatory` paths, including rename destinations.
If Git attributes change, it also checks existing mandatory paths whose effective scope, evidence directory or acceptance policy changed.
Deleted paths have no candidate bytes to verify. Unchanged historical gaps are outside the PR check.

The pinned runtime resolves each [ledger record](Glossary.md#ledger-record) and checks every declared claim.
The check requires current [discharge](Glossary.md#discharge) or an applicable waiver.
It generates an unsigned payload to check source, claim and referenced evidence digests.
It verifies signed [binding acceptance](Glossary.md#binding-acceptance) for both statuses when `cbc-acceptance=required`.
For paths without that requirement, a waiver must already exist in an unchanged ledger at the merge base.
The `ci-heavy` waiver does not exempt a PR from this check.

To reproduce the result, use a clean checkout of the PR head with Bash 5 and Git 2.43 or later.
Fetch the target history and replace `origin/dev` with the event's base SHA for an exact rerun.
For signed records, set the local Git key `cbc.acceptanceAllowedSigners` to the absolute path of the approved public signers file outside the checkout.

```bash
bash scripts/ci/install-cbc-runtime.sh
bash scripts/ci/check-cbc-pr.sh origin/dev
bash scripts/ci/test-cbc-pr.sh
```

Use the reported artifact path and claim ID to locate the affected evidence.
Rerun the relevant verification and obtain fresh acceptance when required.
Preserve the historical record. A digest update alone cannot renew acceptance.

### Heartbeat timing benchmark

Routine integration preflight excludes the optional heartbeat timing benchmark from collection and execution.
The preflight still rejects a skipped test in its selected suites.

The manual `Heartbeat Timing Benchmark` workflow runs the timing benchmark against a selected node revision.
It uses one 64 GB OCI runner and defaults to 20 measured repetitions after one warm-up.
The timing test has a 45-minute limit.
The full runner job has a 100-minute limit, which includes the node image build and artifact upload.
The workflow records the node revision, harness revision, image identity, test output, and timing measurements.
Runner cleanup applies after success, failure, or cancellation.
The benchmark does not publish a preflight or release-gate result.

Select `Heartbeat Timing Benchmark` in GitHub Actions, then select `Run workflow`.
Set `target_ref` to the node branch, tag, or commit.
Set `repetitions` to an integer from 1 to 20.
The workflow enables `HEARTBEAT_TIMING=1` for this benchmark only.
No repository variable is required.
The workflow must reach the default branch before GitHub exposes its manual entry point.

The `target_ref` input must resolve to a commit that a branch or a tag of this repository contains.
The commits API also resolves a commit that only a fork or a pull request ref holds.
The workflow rejects a commit that no branch or tag of this repository contains.
The check runs after the launch approval and before the runner launch.
A fork head that a maintainer pushes to a branch of this repository is accepted.
`.github/scripts/require-repository-commit.sh` makes this check from the commit graph of the branches and tags.

## Jobs of the integration pipeline

`_integration-pipeline.yml` runs as the Integration Pipeline job of `ci.yml` and of `ci-fork-pr.yml`. Its check names start with `Integration Pipeline /`.

| Job | Category |
| --- | --- |
| Await Launch Approval | Gate |
| Build Docker Image (*arch*) | Build |
| Launch Ephemeral Runners | Setup |
| Integration Tests (*arch*-*provider*) | Integration test |
| Integration Tests (*arch*-*provider*, slash) | Integration test |
| Integration Tests (*arch*-*provider*, ucc) | Integration test |
| Reclaim Ephemeral Runners | Setup |
| Smoke Test (Docker Standalone), (Docker Shard), (Local Standalone) | Integration test |

The input `oci_tests` (default `true`) controls Launch Ephemeral Runners. When it is `false`, the integration, slash, and UCC tests and Reclaim Ephemeral Runners skip too. The image build and the smoke tests always run.

The slash legs run `test_slash.py` and `test_validator_lifecycle.py` for each architecture and provider. The main integration job deselects these two files. The two files take about 50 minutes in sequence, and the main job ran close to its 90-minute limit on arm64 with them.

## Old and new check names

| Old name | New name | Change |
| --- | --- | --- |
| Build Base | Resolve Target | The job builds nothing. It resolves the target commit and the run decisions. |
| Lint | Commit Policy, Static Checks, Script Tests, Soak Harness Tests | The job ran the commit identity check, static checks, 20 script tests, and the soak harness tests. |
| Test (casper) | Test Gate (casper) | The job is a gate over the casper shards and the coverage summary. |
| Heavy Pipeline / *job* | Integration Pipeline / *job* | The caller job is the integration pipeline. |
| Integration Tests (amd64), (arm64) | Integration Gate (amd64), (arm64) | The jobs are gates over the integration test slots. |

Check names on pull requests and runs from before the change keep the old names.

## Required checks

The `devProtect` ruleset requires these checks:

- Commit Policy, Static Checks, Script Tests, and Soak Harness Tests
- cargo-deny
- Test (*crate*) for each crate, and Test (casper 1/2) and Test (casper 2/2)
- Integration Gate (amd64) and Integration Gate (arm64)

The `masterProtect` ruleset requires Promotion Source, Commit Policy, Static Checks, Script Tests, Soak Harness Tests, cargo-deny, Test (*crate*) for each crate, and Test Gate (casper).

The heavy reuse gate in the `build_base` target step and `release-train.sh validate-ci-evidence` read Integration Gate (amd64) and (arm64). A pull request run from before TASK-023-4 has only the old names. A merge group therefore cannot reuse the heavy result of such a run, and it runs the Integration Pipeline again.

A push to `dev` carries the commit that its merge group tested. The target step finds the newest `ci.yml` merge group run of the pushed commit. If both Integration Gate jobs of that run concluded success, the push run sets `oci_tests` to `false`.

Mergify merges a pull request with a merge commit whose second parent is the pull request head. Without a merge group run, the target step compares the tree of the pushed commit with the tree of that head. If they are equal, it reads the newest `ci.yml` pull request run of that head. If both Integration Gate jobs of that run concluded success, the push run sets `oci_tests` to `false`. Any other commit always runs the OCI tests. The Integration Pipeline then builds the images and runs the smoke tests, but it launches no OCI runners.

When the push run reuses a merge group or pull request result, both Integration Gate jobs name the reused run. They pass only if the image build and the smoke tests of the push run succeeded. Release Docker Image still publishes the images. If the target step finds no such run, or an API call fails, the push run runs the OCI tests. A push to `master`, a tag, a pull request, and a merge group always run them.

`ci-fork-pr.yml` also has Integration Gate jobs, and it runs for every pull request. For a pull request from this repository, these jobs are skipped and report as Integration Gate (amd64, fork PRs only) and (arm64, fork PRs only). A skipped check counts as a pass. With the required names, the skipped checks would pass the gate before the `ci.yml` gate finishes. A `ci-heavy` pull request could then enter the merge queue during its own heavy run, and the merge group would run the Integration Pipeline again. `check-workflow-invariants.sh` rejects a fork-only job that reports a `ci.yml` check name when it is skipped.

## Promotion from dev to master

Run `just promote` to open the promotion pull request. The command runs `.github/scripts/open-promotion-pr.sh`. It creates a temporary `promote/<UTC timestamp>` branch at the `origin/dev` commit and opens the pull request to `master` with your `gh` login. The pull request has the `ci-heavy` label, so the heavy pipeline runs on it. `just ca-promote` also adds the label.

GitHub applies closing keywords only to pull requests into `master`, so a `Closes #N` line in a pull request into `dev` does not close the issue. The promotion body therefore lists a `Closes #N` line for each issue that a promoted pull request closes in its current description. GitHub closes those issues when the promotion merges. The script ignores fenced code blocks, inline code, HTML comments, and issues in other repositories.

The script recognizes `close`, `closes`, `closed`, `fix`, `fixes`, `fixed`, `resolve`, `resolves`, and `resolved`, with an optional colon. As on GitHub, each issue needs its own keyword: `Closes #10, closes #11` closes both issues, but `Closes #10, #11` closes only issue #10. The script finds the promoted pull requests from their `Merge pull request #N` merge commits, which the Mergify `merge` method creates.

Before the merge, remove the line of an issue that must stay open, for example a tracking issue. If the script cannot read the closing issues of a promoted pull request, the body names that pull request. Close its issues by hand after the merge. A `ca-canary` to `ca-release` promotion lists no issues, because `ca-release` is not the default branch.

You can also use the **Promote and Back-merge** workflow:

1. Open the **Actions** tab and select **Promote and Back-merge**.
2. Click **Run workflow** and keep the `master` branch.
3. Set **operation** to `promote`, and click **Run workflow** again.

The workflow runs the same script, so the rules for the branch and the pull request are the same. GitHub shows the button only for a workflow on `master`. A workflow merged to `dev` gets its button after the next promotion.

The **operation** input selects the direction. The **Use workflow from** branch does not select it. A run from any branch other than `master` fails, because the `release-credentials` environment allows `master` only. Code merged to `dev` therefore never runs with the app token.

A pull request opened with `GITHUB_TOKEN` starts no CI, so the workflow opens the pull request with a dedicated promotion GitHub App. The app installation grants only **Contents: write** and **Pull requests: write**. The app must not be a bypass actor on the `devProtect` or `masterProtect` ruleset. The CI automation app is a bypass actor on both rulesets, so the workflow does not use it. The `release-credentials` environment holds `PROMOTION_APP_ID` and `PROMOTION_APP_PRIVATE_KEY`, and it allows `master` only.

The app is the pull request author. The user who started the workflow can therefore approve the pull request. CI does not prevent this approval. The rule that a different maintainer approves is a convention. The pull request body names the user who started the workflow and asks a different member of `@F1R3FLY-io/ci-maintainers` to approve.

Do not open a promotion with head `dev`. The repository deletes the head branch of a merged pull request. GitHub then retargets every open pull request based on that branch to the base of the merged pull request. Two promotions from `dev` moved every open `dev` pull request to `master` (2026-10-04 and 2026-10-09). The `Promotion Source` check rejects a pull request from `dev` to `master`.

## Back-merge from master to dev

After a `hotfix/` pull request merges into `master`, merge `master` back into `dev`. Run `just backmerge` to open the back-merge pull request. The command runs `.github/scripts/open-backmerge-pr.sh`. It creates a temporary `backmerge/master-<12-character SHA>` branch at the `origin/master` commit. It then opens the pull request to `dev` with your `gh` login. If `dev` already contains `master`, the command does nothing.

The rulesets require an up-to-date head. After the script opens the pull request, it comments `@Mergifyio update` on the URL that `gh pr create` printed. When `dev` has commits that `master` does not have, Mergify merges `dev` into the branch. The required checks thus run on the merged result before the queue. The queue runs them again only if `dev` changes before the merge. The `ca-backmerge` and `ca-sync` commands use the same script and do the same.

Mergify creates the merge commit with its existing ratified identity. The [sync commit exemption](#sync-commit-identity) does not apply to merge commits. If the comment fails, the script prints a warning. Post the comment by hand.

By default, Mergify accepts `update` from a sender with write permission, or from the author of a fork pull request. The promotion app has no repository role, and its pull requests do not come from a fork. The `commands_restrictions` rule in `.mergify.yml` therefore also accepts `update` from the promotion app on its own pull requests. The head must be a `backmerge/master-*`, `backmerge/ca-release-*`, or `ca/sync-dev-*` branch. Mergify reads this rule from `master`.

A posted comment does not prove that Mergify did the update. If the pull request stays behind, read the Mergify reply on the pull request.

The `opened` event starts CI on the first head. The Mergify update then starts CI on the new head, and the concurrency group cancels the first run.

You can also run the **Promote and Back-merge** workflow from `master` with **operation** set to `backmerge`. It runs the same script with the promotion app token. The pull request body then names the user who started the workflow and asks a different member of `@F1R3FLY-io/ci-maintainers` to approve.

If a `backmerge/*` pull request to `dev` is open, the command names it and does nothing. Merge or close that pull request first. The branch name contains the `master` commit. A second run for the same commit therefore fails at branch creation, also when both runs are concurrent.

The back-merge must be a merge commit, because `dev` must keep the `master` history. The Mergify `dev` queue merges it with a merge commit.

Do not open a back-merge with head `master`. A pull request with a protected head shows the **Update branch** button. That button merges the base into the head through the admin bypass of the ruleset. On #747 (head `master`, base `dev`), it pushed `dev` onto `master` outside promotion (`bf4915d57`, 2026-10-16).

## Protected head guard

`.github/scripts/check-promotion-source.sh` rejects every pull request from this repository with head `master`, `dev`, `ca-canary`, or `ca-release`, whatever its base. A pull request from a branch of a fork with one of these names is accepted. Two workflows run the script:

| Workflow | Event | Token | Action |
|---|---|---|---|
| `ci.yml`, job `Promotion Source` | `pull_request` | read-only | Fails the check. `masterProtect` requires this check. |
| `protected-head-guard.yml`, job `Protected Head Guard` | `pull_request_target` | `pull-requests: write` | Closes the pull request with a comment that gives the remedy and the reason. |

The guard runs the workflow file and the script from the base branch, not from the pull request. Code that a pull request changes therefore never runs with the write token. The guard also runs when the pull request has a merge conflict, and `pull_request` workflows do not. A closed pull request has no **Update branch** button and cannot merge, so the guard also covers `dev`, where `Promotion Source` is not required.

The guard uses the workflow of the base branch. It protects pull requests to `dev` after this workflow is on `dev`, and pull requests to `master` after the next promotion. The close happens a few seconds after the pull request opens. Only a ruleset blocks a direct push to `master` or `dev` at all times. The change of the human bypass actors from `always` to `pull_request` is still open (TASK-023-13).

## Release train branches

The cost-accounting release train of issue #764 adds two long-lived branches. `ca-canary` has the role of `dev`, and `ca-release` has the role of `master`. Issue #791 tracks the CI work for them.

| Flow | Command | Temporary branch |
|---|---|---|
| Promotion from `ca-canary` to `ca-release` | `just ca-promote`, or operation `ca-promote` | `promote/ca-release-<UTC timestamp>` |
| Back-merge from `ca-release` to `ca-canary` | `just ca-backmerge` | `backmerge/ca-release-<12-character SHA>` |
| Occasional sync from `dev` to `ca-canary` | `just ca-sync`, or operation `ca-sync` | `ca/sync-dev-<12-character SHA>` |

The commands run the same scripts as `just promote` and `just backmerge`. The operations are inputs of the **Promote and Back-merge** workflow, which runs the same scripts from `master` with the promotion app token. Do not open a pull request with head `dev` into `ca-canary`, because the protected head guard closes it. Use `ca-sync` instead. The scripts accept only these three pairs and the `dev` and `master` pairs. The protected head guard rejects and closes a pull request with head `ca-canary` or `ca-release`.

CI treats the two branches like `dev` and `master`:

- A push to `ca-canary` or `ca-release` runs the heavy pipeline. The merge group reuse applies to `dev` only, so every push runs the OCI integration tests.
- A pull request to `ca-canary` or `ca-release` with the `ci-heavy` label runs the heavy pipeline. Mergify adds the label when the pull request opens. Into `ca-canary`, Mergify labels only a `ca/` head. The head must not be a protected branch.
- After a successful 60-hour soak, [Promote and Back-merge](#release-tag) tags the current `ca-release` head. The tag starts the heavy pipeline. The GitHub release job skips CA tags.

Docker Hub and Oracle Cloud Infrastructure Registry (OCIR) use the same tags.

| Reference | Version tag | Channel pointer |
|---|---|---|
| Push to `ca-release` | None | No change |
| Tag `ca-v<version>` | `:ca-v<version>` | `:ca-latest` and `:ca-release` |
| Passing [release candidate](Glossary.md#release-candidate) soak on `master` | `:v<version>-rc.<run number>` | `:rc` |

`ca-canary` does not publish images. A `ca-*` reference never moves `:latest` or `:dev`. `test-image-publish-tags.sh` checks these tags.

The heavy pipeline and the soaks use the `oci-credentials` environment. It must allow `branch:ca-canary`, `branch:ca-release`, and `tag:ca-v*`.

Only `dev` and `master` branch pushes publish through `protected-branch-image-publish`. The `ca-v*` tag waits for a required reviewer of `ephemeral-launch` before CI publishes either image. `check-workflow-invariants.sh` checks this rule.

### Dev sync

The [sync script](../.github/scripts/open-backmerge-pr.sh) creates one empty commit through the GitHub API before it opens the pull request. The commit has the same tree as the selected `dev` commit and has that commit as its only parent. The branch name and pull request description identify the source commit. The promotion and sync can run concurrently with different head SHAs. If GitHub cannot create the distinct commit, the command stops before it creates the branch.

`dev` reaches the release train only through an occasional sync. A maintainer runs `just ca-sync`. The command opens a pull request from `dev` into `ca-canary` with the `ci-heavy` label. Its `ca/` head puts it in the `ca-item` queue, which uses the existing CI and review requirements. A merge into `ca-canary` does not require a soak. `ca-release` gets `dev` code only through a promotion from `ca-canary`.

### Release train items

A release train item is a pull request from a `ca/<type>-<topic>` head into `ca-canary`. Examples are `ca/feature-seal-limits` and `ca/fix-refund-payer`. The `ca-sync` operation owns the `ca/sync-dev-` prefix.

An item branch starts from `ca-canary`. It must not merge `dev`, because `dev` code reaches `ca-canary` only through the sync. If an item needs `dev` changes, a maintainer runs `ca-sync` first. The item then merges `ca-canary`.

The `ca-item` queue accepts only a `ca/` head into `ca-canary`. Mergify does not add `ci-heavy` to a `ca-canary` pull request with another head. That pull request matches no queue, and the Mergify comment shows that it waits for queue conditions. GitHub cannot change the head of an open pull request. To recover, push the head commit to a `ca/` branch and open a new pull request.

### Daily back-merge

`ca-daily-sync.yml` (Release Train Daily Back-merge) runs from `master` at 01:30Z. It opens the back-merge from `ca-release` to `ca-canary`, which brings the promotion merge commits and any hotfix back to `ca-canary`. It does nothing when `ca-canary` already contains `ca-release` or a back-merge pull request is open.

The workflow uses the promotion app token from `release-credentials`, as the Promote and Back-merge workflow does. The pull request body says that Mergify merges it. Until `ca-canary` and `ca-release` exist, the workflow does nothing.

### Mergify

Mergify merges every pull request into `dev`, `master`, `ca-canary`, and `ca-release`. Every merge is a merge commit. Each queue checks one pull request at a time. Mergify first merges the current base into the pull request, and then it waits for the checks on the pull request head.

The rulesets require a branch to be up to date before a merge. Mergify then accepts only in-place checks on the pull request head, not checks on a temporary draft pull request. A draft pull request has no `ci-heavy` label, so it would get no Integration Gate result.

The repository uses Mergify's [default serial mode](https://docs.mergify.com/merge-queue/queue-modes/) without a scope source.
The following settings in [`.mergify.yml`](../.mergify.yml) keep the checks on the pull request head.

- `merge_queue.max_parallel_checks: 1`
- `merge_queue.queue_controls_comment: true` and `merge_queue.status_comments: all`
- `batch_size: 1` and `max_checks_retries: 0` in each queue
- `merge_conditions` identical to `queue_conditions` in each queue

Each queue lists its checks in both condition lists.
A pull request enters a queue only after its checks pass.

Human-managed pull requests require an explicit merge request, including features, fixes, promotions, manual back-merges, and `ca/` items.
Use either Mergify control:

- Tick **Queue this pull request** in the Mergify comment.
- Post `@Mergifyio queue` in a pull request comment.

Both controls select an eligible queue and preserve its reviews, required checks, branch restrictions, and merge method.
The initial checkbox appears when the pull request is ready to queue.
A comment command can wait for the eligibility conditions.
A human push cancels a pending request or removes a queued pull request.
Review the new commits and request the queue again.
See the [Mergify queue command](https://docs.mergify.com/commands/queue/).

The daily release-train back-merge retains automatic queueing.
Its rule requires `ca-canary`, a `backmerge/ca-release-<12-character SHA>` head, and the promotion app author.
It also requires the scheduled-workflow marker in the generated PR body.
Only the schedule event sets that marker.
A manual dispatch of the daily workflow names its initiator and waits for an explicit queue request.

Its existing queue still requires `CA Daily Provenance` and all its CI checks.
No other pull request rule queues automatically.

Mergify adds the `ci-heavy` label to every open pull request of this repository into `dev`, `master`, `ca-canary`, and `ca-release`. It does not label a protected head, or a `ca-canary` pull request that is not a `ca/` item. A draft gets the label when it is ready for review. If someone removes the label without a valid waiver, Mergify adds it again. The label runs the heavy pipeline on the pull request.

Each push to a labeled pull request runs the heavy pipeline again. Each heavy run uses OCI instances from the shared daily quota, so push in batches. A `LimitExceeded` error means that the quota is used up for the day.

Without a waiver, a queue merges only when both Integration Gate checks succeed. A skipped check does not satisfy `check-success`.

A member of `@F1R3FLY-io/ci-maintainers` can waive the heavy run on the member's own pull request into `dev`, `master`, or `ca-canary`. To waive, remove the `ci-heavy` label. To avoid any heavy run, open the pull request with `--label ci-heavy-waived`.

When the author removes `ci-heavy`, the **CI Heavy Label** workflow adds `ci-heavy-waived`. If Mergify adds `ci-heavy` again before it sees the waiver, the workflow removes `ci-heavy` one more time. The workflow then cancels the running CI run, including its OCI jobs, and reruns CI with the current labels. The heavy pipeline is skipped, and the Integration Gate checks report skipped. Failed gate results of an earlier heavy run are replaced in the same way. If `ci-heavy` is back after that, the workflow reports a warning, and the heavy pipeline runs.

The `dev`, `master`, and `ca-item` queues accept the waiver only when the author is a ci-maintainers member. The workflow records a removal as a waiver only when the remover is the author and an organization member. For another author, Mergify adds `ci-heavy` again and keeps it, so the heavy pipeline runs. `devProtect` requires both Integration Gate checks, and GitHub counts a skipped gate job as passing, so a waived pull request can merge into `dev`. `masterProtect` does not require the gates. The `ca-release` queue has no waiver.

On `master`, the waiver covers a hotfix that a ci-maintainers member authored. The promotion app is the author of every promotion, so a promotion always needs `ci-heavy` and both gates. A waiver into `master` skips only the heavy run before the merge. The push to `master` runs the heavy pipeline. A release needs a CI run of its source that has all Integration Pipeline jobs.

CI does not run on a `labeled` event. A run for a label replaces the checks of the pull request head with pending checks. The merge queue adds the `queued` label when it queues a pull request, so the required checks became pending and the merge failed (pull request #826).

The **CI Heavy Label** workflow reruns the newest CI run of the head when the `ci-heavy` label is added, and when a waiver takes effect. It does not rerun a run whose heavy pipeline already runs or passed, so the label that Mergify adds at open does not restart CI. The rerun keeps the `pull_request` event, and Resolve Target reads the current labels to start or skip the heavy pipeline. Other labels, for example `queued` and `dequeued`, do not start CI. An edit of the pull request still starts CI, because a base change arrives as an edit.

The workflow uses the head commit of the label event. It reads the pull request head before it looks for the CI run. If the head moved after the label event, the workflow cancels nothing and reruns nothing. A rerun of the old run would cancel the run of the new head, because the two runs are in one concurrency group (pull request #1358, 2026-12-12). The run of the new head starts after the label event, so it reads the current labels.

The head can move during the run lookup or during the wait for a cancelled run. Thus the workflow reads the head again immediately before the rerun request. If the head moved, the workflow can cancel the run of the old head, but it does not rerun that run. The cancel request has no effect on the run of the new head. The head can also move between the second check and the rerun request. The workflow does not prevent a rerun in that short interval.

| Queue | Pull requests | Queue and merge conditions |
|---|---|---|
| `dev` | Any pull request of this repository into `dev`, also the `master` back-merge | An approval or a `ci-maintainers` author, requested reviews, no requested changes, the `devProtect` checks, Promotion Source, and `ci-heavy` with the gates, or a maintainer waiver |
| `master` | Head `promote/<UTC timestamp>` or `hotfix/*` into `master` | An approving review, no requested changes, the `masterProtect` checks, Promotion Source, the casper shards, and `ci-heavy` with the Integration Gates, or a maintainer waiver |
| `ca-item` | Head `ca/*` into `ca-canary`, also the dev sync | As for `dev`. No pre-merge soak requirement. |
| `ca-daily` | Head `backmerge/ca-release-<SHA>` into `ca-canary`, opened by the promotion app | The light `ci.yml` checks and `CA Daily Provenance`. No review and no heavy run. The trusted validator accepts the release source and clean base merges only. |
| `ca-release` | Head `promote/ca-release-<UTC timestamp>` into `ca-release` | An approving review, no requested changes, the `ci-heavy` label with the Integration Gates and no waiver, `CI Parity`, and the `dev` checks |

To merge a pull request into `master` or `ca-release`, get an approving review.

A member of `@F1R3FLY-io/ci-maintainers` can merge a pull request into `dev` or `ca-canary` without an approval. Any other author needs an approving review. In both cases, each requested reviewer or team must submit a review, and no review can request changes. A reviewer who does not agree must use **Request changes**. A comment-only review removes the request and does not block the merge.

To merge any other pull request into `dev`, get an approving review.
Mergify adds `ci-heavy` when the pull request opens.
After the checks pass, tick the queue checkbox or post `@Mergifyio queue`.
A push to the pull request starts the checks again.

To merge a `ca/<item>` pull request:

1. Get an approving review, or be a member of `@F1R3FLY-io/ci-maintainers`. Each requested reviewer must submit a review.
2. Wait for the required CI checks to pass.
3. Tick the queue checkbox or post `@Mergifyio queue`.

Mergify adds `ci-heavy` when the pull request opens.
It queues the pull request after the explicit request and all eligibility conditions.

#### Rollout of merge controls

The queue controls take effect after this configuration reaches the default branch, currently `master`.
Validate the configuration in the pull request, merge it into `dev`, and promote it through the existing protected workflow.
Until promotion completes, the deployed Mergify configuration can still queue human-managed pull requests automatically.

During rollout, inspect existing queued human-managed pull requests and remove entries that have no explicit merge request.
After promotion, check the initial checkbox and comment command on an eligible human-managed pull request.
Confirm that the scheduled daily back-merge still queues automatically.
No live repository protection changes are required.
Mergify documents the default-branch requirement in its [configuration reference](https://docs.mergify.com/configuration/file-format/).

A pull request from a fork gets no heavy run, so no queue accepts it. A maintainer pushes the fork head unchanged to a branch of this repository. The maintainer then opens a pull request from that branch with this body line:

```
Imports fork pull request #<N>.
```

Commit Policy then exempts each commit that the fork pull request lists and attributes to its author. The commit must also be in the new pull request. A rebase or an amended commit gets a new SHA, so it loses the exemption.

#### Queue priority

The priority rules of `.mergify.yml` set the order of the queued pull requests across all queues. The queue order in the file does not set a priority. In each tier, the pull requests keep the order in which they entered the queue.

| Priority | Pull requests | Interrupts running checks |
|---|---|---|
| 6000 | Security fixes: the `security` label, or a head that contains `security` or `rustsec` | Yes |
| 5000 | `fix/*` into `dev`, and `hotfix/*` into `master` | No |
| 4000 | The release flow: `promote/*`, `backmerge/*`, and `ca/*` heads | No |
| 3000 | `perf/*` into any branch | No |
| 2500 | `ci/*` | No |
| 2000 | Every other head, for example `feat/*`, `feature/*`, `docs/*`, and `chore/*` | No |

Name a security fix `hotfix/security-<topic>` into `master` or `fix/security-<topic>` into `dev`. Mergify then adds the `security` label. If a security fix has another name, add the `security` label by hand. A security fix interrupts the checks of the pull request that Mergify checks, and that pull request goes back into the queue. Its heavy run starts again later. A pull request of a lower tier waits until the running checks complete.

`test-mergify-config.sh` checks the queues. It holds copies of the required checks of `devProtect` and `masterProtect`. A change of a ruleset changes that copy and both condition lists of `.mergify.yml` in the same pull request. The test also checks the serial in-place settings.

The Mergify app must be installed in the organization. Mergify reads `.mergify.yml` only from the default branch, `master`. The queues start to operate after a `dev` to `master` promotion carries the file. The `ci-maintainers` team owns `.mergify.yml` through `.github/CODEOWNERS`.

An optional item soak can record diagnostic results for a `ca/*` head. Its `ca-soaked` label does not control queue entry or merge into `ca-canary`. The 60-hour soak of `ca-release` still gates each `ca-v*` tag.

### Merge rulesets

On 2026-10-21, PR #794 merged into `dev` outside the merge queue. An organization admin used the bypass of `devProtect`, so the required checks and the merge queue did not run. The push to `dev` then failed the image build. These ruleset changes make Mergify the only path into `dev` and `master`.

| Ruleset | Change |
|---|---|
| `mergify-only` (new) | Targets `dev`, `master`, `ca-canary`, and `ca-release`. The **Restrict updates** rule blocks every update of the branch. The bypass actors are the Mergify app (10562) and the CI automation app (4428544) only. |
| `devProtect` | Remove the `merge_queue` rule, so Mergify can merge. Keep the pull request and required check rules. |
| `masterProtect` | No change. |

GitHub applies the rules of every ruleset that targets a branch. A bypass of `devProtect` or `masterProtect` therefore does not pass the **Restrict updates** rule of `mergify-only`. No person can merge into `dev` or `master`, organization admins included. The bypass actors of `devProtect` and `masterProtect` stay, but they allow no merge.

An organization admin who must merge by hand changes `mergify-only` first. The organization audit log records that change.

Apply the changes in this order:

1. Merge the pull request that adds the `dev` and `master` queues into `dev`.
2. Promote `dev` to `master`. This promotion is the last merge by a person.
3. Create `mergify-only`, and remove the `merge_queue` rule of `devProtect`.

Until step 3, the GitHub merge queue stays on `dev`, and the target step still reuses its merge group results.

### Daily provenance

`ca-daily-provenance.yml` runs on `pull_request_target` and checks out only the captured base commit.
It fetches pull request commit objects without checking out or executing pull request code.
The validator requires a same-repository head and the promotion app as the pull request author.

The named source must belong to `ca-release`.
The head can be that source or up to 128 clean base merges after it.
Each merge must have the previous head as its first parent and a captured base ancestor as its second parent.
The validator compares each actual tree with the clean tree from `git merge-tree --write-tree`.
An extra commit, altered tree, conflict, or missing object fails the check.

The workflow posts `CA Daily Provenance` directly on the event head SHA, not the workflow base SHA.
A failed or incomplete validation posts failure when the result step can run.
A missing or pending status also blocks the daily queue.
The workflow and validator must reach `ca-canary` before the queue can pass this gate.
The [design](plans/ca-daily-provenance.md) gives the verification scope.

### CI parity

The CI control files are every file under `.github/` and `.mergify.yml`.
The release train must not change these files on its own branches.
A CI change goes into `dev`, then into `master` through promotion, and then into `ca-canary` through `ca-sync`.

The `CI Parity` job of `ci.yml` runs only for a `promote/ca-release-*` pull request into `ca-release`.
It runs `.github/scripts/check-ci-parity.sh` from `master`, not from the pull request.
For each CI control file in the proposed merge revision, the content and the mode must equal the file in `master` or in `dev`.
A file that is absent from the revision must also be absent from `master` or from `dev`.
A `dev` change that waits for promotion therefore passes.
A file that was added, changed, or deleted only on `ca-canary` or `ca-release` fails, and the job names each such file.

The `ca-release` queue requires `CI Parity`.
To correct a failure, make the change on `dev`, promote it, run `just ca-sync`, and open the release promotion again.
After this check reaches `master`, run `just ca-sync` before the next `just ca-promote`.
Mergify reads its configuration from `master`, so the `ca-release` queue requires the check immediately.
A promotion from a `ca-canary` without the job never gets the check.

### Soak routing

Scheduled daily and weekend soaks have separate concurrency groups.
A manual run without a release train gate gets its own group and runner label.
Its checkpoint and final reports stay in the run artifacts on GitHub Actions.
It cannot replace a scheduled dashboard report.

An automatic retry can use the scheduled group only for the original series, target branch, and window.
The workflow checks the retry job name on the parent run for the series and the window end time.
For an OCI dispatch, it also checks the scheduled slot in the run title.
If the checks fail or GitHub cannot return the parent data, the retry runs in isolation.
The [release train gates](#soak-gates) keep their own groups and retry rules.

If the [soak harness](Glossary.md#soak-harness) stops before it records a [committed outcome](Glossary.md#committed-outcome), the report identifies the interrupted iteration.
The report counts only completed iterations in the failure rate and retains earlier test failures.
An incomplete run cannot pass or update the dashboard history.

### Checkpoint dispatch

The [soak harness](Glossary.md#soak-harness) uploads each checkpoint before it requests publication.
The soak runner uses its OCI instance identity to invoke the [checkpoint dispatcher](../oci/soak-checkpoint-dispatch/README.md).
The dispatcher obtains a new GitHub App token for each request.
The separate preflight status dispatch still uses the job token and needs `actions: write`.

Set the repository variable `SOAK_CHECKPOINT_FUNCTION_ID` to the OCID of the deployed dispatcher before the soak starts.
If the variable is missing or dispatch fails, the workflow logs a warning and continues the soak.
An uploaded artifact alone does not update the dashboard.

### Recover a missing dashboard report

Use [Soak Dashboard Pages](../.github/workflows/soak-dashboard-pages.yml) on `master` before the results artifact expires.
Select a scheduled run, a verified automatic retry, or a `ca-release` gate run from `master`.
In the same attempt, `Merge Recovery Soak` must have succeeded and `Publish Soak Dashboard` must have failed.
For a scheduled retry, use the retry run ID and artifact duration.
The schedule gate sets `run.trigger_source` to `scheduled-retry` after it verifies the parent run and window.
Recovery rejects retries without this marker.

1. Set `restore_run_id`, `restore_run_attempt`, and `restore_series` to the values for that run.
2. Set `restore_duration_seconds` to the duration in the artifact name, for example `216000` for a [60h stability soak](Glossary.md#60h-stability-soak).
3. Leave `remove_run_id` empty. A removal replaces the latest report with the specified predecessor instead.
4. Run the workflow. Verify that the history contains the run ID once and that any newer checkpoint is still visible.

Recovery compares run IDs first and attempts second to preserve a newer checkpoint, even when an older run finishes later.
Recovery does not restart the soak or change the gate status.

### Soak gates

`ca-soak-dispatch.yml` (Release Train Soak Dispatch) starts the gate soaks. `.github/scripts/ca-soak-dispatch.sh` does the work, and `test-ca-soak-dispatch.sh` checks it.

| Event | Action |
|---|---|
| The `ca-soak` label on a `ca/*` pull request into `ca-canary` | Removes `ca-soaked` and starts an optional 22-hour soak of the head, gate `ca-item` |
| A push to that pull request by Mergify | Nothing. Mergify only merges the base. |
| A push to that pull request by anyone else | Removes `ca-soak` and `ca-soaked` and cancels the queued and running soaks of the pull request. A new soak needs the `ca-soak` label again. |
| A push to `ca-release` | Starts the 60-hour soak of the pushed commit, gate `ca-release` |

The dispatcher runs `merge-recovery-soak.yml` from `master` with the inputs `gate`, `gate_pr`, and `target_ref` as a commit SHA. A gate run differs from a `daily` or `weekend` run in these ways:

- It has its own concurrency group: one for each `ca/*` pull request, and one for `ca-release`. Item soaks run in parallel, and a gate run never cancels a `daily` or `weekend` run.
- Its soak runner registers under a label of its own run, `f1r3fly-rust-soak-run-<run ID>`, so a parallel soak cannot take its VM.
- A `ca-item` run publishes no dashboard series. A `ca-release` run publishes checkpoints and completed reports to its own series. At 07:30 and 13:00 Pacific, `soak-checkpoint-publish.yml` updates the pending `Soak Gate` status with the hours soaked, iterations, and failures.
- Its one restart after an infrastructure failure soaks a full new window, not the rest of the old one.

At the start, the run posts `Soak Gate (22h)` or `Soak Gate (60h)` as pending on the soaked commit. At the end, `.github/scripts/report-soak-gate.sh` posts the result:

- Success: the soak completed, its integration preflight passed, and its verdict is `pass`.
- Error: the soak was cancelled.
- Failure: any other result.

A run never replaces the status of a newer run. After a successful item soak, the script adds `ca-soaked` to the pull request. It does this only when the pull request is open into `ca-canary` and its head is still the soaked commit. The script then reads the head again and removes the label if the head moved. A final item result that is not a success removes `ca-soaked` from the soaked head, also after a manual dispatch. `test-soak-gate.sh` checks these rules, and `docs/claims/soak-release-gates.md` states them as a CbC claim.

### Release tag

[Promote and Back-merge](../.github/workflows/promote-and-backmerge.yml) runs on `master` after a successful CA release soak. It calls [the CA tag script](../.github/scripts/tag-ca-release.sh) with `--auto`. The script checks that the same run and attempt posted the successful `Soak Gate (60h)` on the current `ca-release` head. The soak workflow enforces the 60-hour profile, preflight, completion and passing verdict.

The workflow reads the version from [node/Cargo.toml](../node/Cargo.toml) at the soaked commit. For version `0.4.46` and soak run number 506, it creates the annotated Git tag `ca-v0.4.46-rc.506`. The promotion app uses the `release-credentials` environment to create the tag and start CI.

Tag CI builds the amd64 and arm64 images from the tagged source because the CA soak tests a local build. Before registry login and each channel update, CI checks the current head and the successful soak that owns the gate. For an RC tag, the version must match the tagged source and the suffix must match the current soak run number. A newer successful soak supersedes the older RC even on the same commit. Manual tags of the form `ca-v<version>` have no run suffix.

The versioned image indexes in Docker Hub and OCIR must have the same digest. CI copies that index by digest to `:ca-release` and `:ca-latest` in each registry. It reads back each channel and fails publication if the digest differs.

Retry the failed **Tag soaked ca-release** run to reuse the same soak number. If the tag already exists at the verified commit, retry the failed tag CI job. For a missed event, a maintainer can run `just ca-tag 0.4.46-rc.506` with the corresponding version and soak number. The same publication checks apply.

Deploy the workflow through [CI parity](#ci-parity). Promote `dev` to `master`, sync to `ca-canary`, then promote to `ca-release`. The tagged commit must contain the updated CI workflow.

### Master release candidate tags

After the branches converge, dispatch Merge Recovery Soak from `master` with the canary tag in `candidate_tag` and the `weekend-60h` profile. The scheduled source soak monitors `master` and cannot create an RC. The [60h stability soak](Glossary.md#60h-stability-soak) uses the recorded OCIR image digest.

[Release Promotion](../.github/workflows/release.yml) checks the run, attempt, source and [release evidence](Glossary.md#release-evidence) from the soak. After CI, preflight, the soak and the regression verdict gate pass, it can publish an RC while other stable checks are pending. The protected `release-credentials` job checks the amd64 and arm64 manifests in both registries. It creates the Git tag `v<version>-rc.<soak run number>` and copies the recorded index by digest to the matching image tag. It verifies both copies before it updates `:rc`.

Every promotion attempt uses the candidate's recorded soak, including manual dispatches and resumes from other gates. Stable promotion requires successful RC publication in both registries. If publication stops partway through, rerun Release Promotion with the same candidate. It checks the existing copies and completes missing writes. A retry cannot replace a conflicting version or roll back `:rc` to an earlier run number.

The RC job leaves `:latest` and stable tags unchanged. CI excludes the master RC tags from tag builds and excludes both RC and CA tags from branch version selection. Existing `master` push publication continues. [Stable artifact promotion](release-process.md#11-stable-promotion) still requires all release gates.

### Proposed rulesets

These rulesets are a plan. They are not applied.

| Rule | `ca-canary` | `ca-release` |
|---|---|---|
| Deletion and non-fast-forward | Blocked | Blocked |
| Required checks | The `devProtect` checks. Mergify requires no soak status or label. | The `masterProtect` checks. Automatic and manual tags require `Soak Gate (60h)` on the `ca-release` head. |
| Pull request review | One code-owner approval for `ca/*` heads | One code-owner approval for `promote/ca-release-*` heads |
| Merge method | Merge commit only | Merge commit only |
| GitHub merge queue | None (Mergify) | None (Mergify) |
| Restrict updates | Bypass by the Mergify app only, as in `mergify-only` | Bypass by the Mergify app only, as in `mergify-only` |

A ruleset cannot require a review for some heads only. The review rule therefore needs a decision: a separate ruleset for each head pattern, or a review in Mergify only.
