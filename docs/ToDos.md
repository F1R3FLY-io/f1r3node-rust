---
doc_type: todos
version: "1.1"
last_updated: 2026-10-19
mr_status:
  ready: false
  target_branch: master
---

# Tasks and Epics

This document tracks implementation work through **epics** (logical groupings of related tasks).

**Document Structure**

- Active work: This file (`docs/ToDos.md`)
- User stories: `docs/UserStories.md`
- Completed work: `docs/CompletedTasks.md`
- Backlog: `docs/Backlog.md`

**Guide:** The [task tracking guide](task-tracking.md) gives the epic, task, claim, and value stream rules.

The migration epics, EPIC-003 through EPIC-008, used a local coordination file, `/tmp/migrationPlan.md`. Other work does not use the file.

---

## Active Coordination

### EPIC-032: Storage-only cold-leaf compression

```yaml
epic_id: EPIC-032
title: "Preserve canonical state while compressing physical cold leaves"
status: in_progress
priority: p2
user_story: US-009
tasks:
  - id: TASK-032-1
    title: "Implement the approved storage-only compression proposal"
    status: in_progress
    claimed_by: codex-session-cold-compression
    claimed_at: 2026-11-26T08:28:38Z
    branch: improvement-proposals/storage-only-compression
    acceptance:
      - "Codec and store-interface regression tests pass for raw and compressed records."
      - "Checkpoint, replay, restart, and state-transfer tests preserve canonical values and roots."
      - "An offline benchmark reports complete physical sizes and round-trip timing."
      - "Compressed writes default to disabled, with rollback limits documented."
    notes:
      - "Implementation requested by the user on 2026-11-26."
      - "The user requested formal evidence and disposable live-shard validation on 2026-11-26."
      - "The existing running shard remains outside the validation scope."
      - "Experimental codec, disabled-by-default node integration, regression tests, and offline benchmark are implemented."
      - "A positive TLC model, five negative controls, 16 Coq theorems, and Rust model-comparison tests pass; formal acceptance remains pending."
      - "Disposable live validation finalized 100 counter and 100 synthetic lock-record deploys, checked a late observer and write-disabled restart, and reached finalized height 79 without OOM or automatic restarts."
      - "After a diagnostic-tool fix, a second fresh-genesis run passed the complete harness with exit zero, including final state verification at height 68 and stopped-store inspection. The earlier diagnostic failure remains recorded."
      - "Evidence, proof gaps, and release gates are recorded in docs/cbc-evidence/cold-store-compression-2026-11-26.md."
      - "On 2026-11-27, the user requested removal of redundant hashing on improvement-proposal/storage-only-compression. Raw reads retain structural checks; typed checkpoint leaves reuse their generated hashes. Generic writes and compressed reads retain hash validation."
      - "On 2026-11-29, the user requested PR #1195 review fixes. Work covers backend presence checks, physical GC scans, the fuzz lockfile, and missing evidence links."
      - "Review fixes and regressions pass locally. RSpace tests, Clippy, the node build check, dependency scans, and local links pass. Formal acceptance remains pending."
      - "On 2026-11-30, the user requested the latest PR #1195 review fixes. Work covers conditional insertion, size-error reporting, formal gates, validation reports, and concurrent performance evidence."
      - "Current evidence and remaining approval decisions are recorded in docs/cbc-evidence/cold-store-compression-review-2026-11-30.md. The shard remains stopped."
```

- **CbC evidence history bloat (2026-12-11).** The `top-level-gitlab-profile` repository owns the design and the runtime change. The thread is its `docs/ToDos.md` INBOX entry "CbC evidence history bloat (from f1r3node-rust, 2026-12-11)", and the design is its `docs/designs/cbc-history-retention.md`. The maintainer approved the design on 2026-12-11. Runtime revision `d4078ea91ae8da71048d5c490f95e9f2760f319e` contains the change and `cbc-history-prune.py`. `claude-session-f1r3node-rust-d376e13c` claims the consumer work on branch `ci/cbc-evidence-history-git`:
  1. Done: `cbc-history-prune.py --branch origin/dev --apply` from that revision removed 1,501 history files and wrote 51 `INDEX.json` files. Each removed file was compared with its recorded commit and path. The cleanup gate stays accepted, and strict discharge of all 422 tagged files gives the same result as before.
  2. Next: remove the misnamed inventory `docs/cbc-evidence/history/9ba146f7...-casper-src-rust-casper-rs.claims.json` in a separate commit. Its bytes are the same as the correctly named `6a7bbe98...` copy, and no file names it.
  3. Done on branch `ci/cbc-runtime-auto-prune-pin`: the `master` back-merge reached `dev` in PR #1349. The prune ran again from runtime revision `2cfd9faff91e021e1ac3c754278c3ead15973468` and removed the 26 history files that the back-merge brought.
  4. Done on that branch in PR #1352, by `claude-session-f1r3node-rust-d376e13c`: `scripts/cbc-runtime.lock.json` pins revision `2cfd9faf`, and the lock and `scripts/ci/install-cbc-runtime.sh` add `cbc-history-prune.py`. That revision runs the prune before a command that writes evidence, unless `CI` is set or `CBC_HISTORY_PRUNE=off`. `scripts/ci/verify-soak-cleanup.sh` removes `model.json` and `regressions.json` from a package after it writes `report.json`, because the report contains them. The three files are cleanup artifacts, so the change needed cleanup package `soak-cleanup-20261211-02`. The maintainer signed one set approval on 2026-12-12 (UTC), and the cleanup gate reports `accepted`.
- **Heartbeat H1 coordination (2026-10-19).** `pi-session-heartbeat-h1-cbc` owns H1 implementation and TASK-021-28 after the runtime handoff. `claude-session-f1r3node-rust-71` runs the outside-sandbox checks. F1/F2 are the baseline at `ed9b3c996`. The [design](designs/deploy-heartbeat-wake.md) records the H1 prototype. Local coordination uses `docs/handoffs/channel-deploy-heartbeat-wake-2026-10-18.md`, not a published reference.
- **Maintainer identity ratification (2026-11-13).** Status: implemented locally on `ci/maintainer-identity-ratificatio`, claimed by Codex. The maintainer selected active `ci-maintainers` membership as an additional authority for commit authors. Focused policy, workflow, queue, and release checks passed. The registry proposal was removed. Review, commit, App configuration, and rollout through `master` and `ca-canary` remain pending.
- **Consensus boundary track (2026-10-12).** EPIC-025 tracks the design PR #627 and the implementation by Nama21yo: issue #624 with PR #651, and issue #625. Decision D7 layers the PR #651 lifecycle runtime under the ReplicationMedium contract. Our role on PR #651 and issue #625 is reviewer feedback only.

### TASK-031-2: Correct HTTP deploy validation errors

```yaml
id: TASK-031-2
epic_id: EPIC-031
status: completed
claimed_by: codex-session-http-deploy
claimed_at: 2026-11-09T12:35:22Z
branch: fix/http-deploy-error-classification
pr_base_branch: dev
user_story: US-015
acceptance:
  - "Reject maximum-charge overflow with HTTP 400 illegal_argument before admission."
  - "Preserve typed client validation errors and HTTP 500 for internal failures."
  - "Test JSON rejection statuses and valid exact values with existing test infrastructure."
  - "Document HTTP 400, 415, and 422 in native and static OpenAPI and the API reference."
```

### TASK-012-33: Bound retained deploy resources

```yaml
id: TASK-012-33
epic_id: EPIC-012
status: in_progress
claimed_by: semyon-dev
claimed_at: 2026-11-16T19:54:28Z
branch: fix/710-bounded-deploy-admission
pr_base_branch: dev
pull_request: 789
acceptance:
  - "The deploy store keeps record and byte totals of every stored record and checks the limits under the lock of the insert."
  - "Only a deletion that removed the record, or a quarantine move, releases its charge."
  - "Concurrent submissions for the last free slot admit exactly one."
  - "Admission opens the lifecycle row before the pool insert; a never-included deploy settles Expired without a local proposal."
  - "An independent HTTP and gRPC submission limit applies before decoding and survives cancellation until blocking work completes."
  - "The API refuses a validity height above the next block number plus max-parent-depth."
  - "API validation uses the same next block number as the proposer."
  - "Focused tests, build, formatting, and Clippy pass on the final revision."
notes:
  - "Default calibration and joint queue validation with #990 remain separate steps."
```

### TASK-031-1: Complete unsigned 256-bit token amount support

```yaml
id: TASK-031-1
epic_id: EPIC-031
status: in_progress
branch: feature/asi-u256-amounts
pull_request: 881
user_story: US-015
acceptance:
  - "Migrate all remaining monetary paths and raise the maximum bond."
  - "Verify boundaries, exact arithmetic, API reporting, persistence, and peer replay."
  - "Pass the amd64 and arm64 Integration gates with clients that send the new encoding."
```


- **Casper ratification follow-up (2026-09-16).** EPIC-017 owns the pre-#216 models, baseline conformance, and harness preparation on `formal/soak-casper-consensus`. EPIC-018 owns a separate formal-methods harness PR after PR #216 merges. The [meeting record](https://github.com/F1R3FLY-io/f1r3node-rust/pull/390#pullrequestreview-5227717933) controls both phases. PRs #430 through #433 remain prerequisites in stack order. The [branch plan](https://github.com/F1R3FLY-io/f1r3node-rust/blob/ba9758507194d6e34bc1494d416b87405facd550/docs/plans/casper-ratified-soak-2026-09-16.md) (local Git: `ba9758507194d6e34bc1494d416b87405facd550:docs/plans/casper-ratified-soak-2026-09-16.md`) defines the handoff, separate completion gates, and deferred-policy restrictions.

<!-- Compact, current-state-only. This section replaces the free-form status
     entries that previously accumulated at the top of this file; the full
     narrative history is preserved verbatim in
     docs/work-logs/coordination-archive-2026-08-01T03Z.md.
     NOTE: docs/discoveries/*.md is gitignored here (.gitignore:123) — use
     docs/work-logs/ for durable cross-agent notes, and keep this section to
     current operative facts only. -->

- **System-integration PR #118 reviewed head repin prepared (2026-08-15).** PR #118 corrects four harness defects from f1r3node-rust CI run `31886226287`. FT convergence now requires `FT >= FTT` and monotonicity. Epoch-boundary bond blocks accept either valid closeBlock transition map. Phase 5 still requires exact activation. Retired log snapshots retain their owning test allowances without cross-test leakage. Bond assertions now use the finalization resolver's canonical deploy block instead of an orphaned first inclusion. Focused unit tests protect the log-scan bookkeeping. The local bonding suite passed in 208.90 seconds with 5,636 MB peak RSS. This branch pins all three `SYSTEM_INTEGRATION_REF` sites to immutable reviewed PR head `735a7b95a3af74677f9519a6f01049cbc004bca4`. It retains dedicated shards, canonical finalized-block selection, standard `--rss-ceiling-mb 10000` limits, and the weekend preflight's `45056` MB limit.
- **PR #182** (`hotfix/renormalize-system-integration-pin-post-79` → `dev`, head `121029f1`) normalizes all three `SYSTEM_INTEGRATION_REF` sites to system-integration `main` `369d49df2f97e65b3d0ad869aa668a7383b11179` (the post-#79/#80 promotion). Multi-agent review posted 2026-08-01: approved 3-0 (anthropic abstained on an API billing error). This completes and supersedes the 2026-07-31T19:33 PDT handoff; the similarly named local branch `hotfix/normalize-system-integration-pin-post-79` is stale and has no PR.
- **Soak memory envelope re-based; weekend soak awaiting 48GB VM (2026-08-10, claude-session-ecaee825).** The 2026-08-09 weekend-soak breaches (runs 31331480002/31332864501) were NOT a merge regression — local A/B exonerated master@eb4030c2 and the harness pin diff was empty; the 6-node shard's real envelope is 16.7–19.3GB. PR #217 (merged) raised SOAK_RSS_CEILING_MB→20480 / lowered floor→8192; run 31390673884 then showed 32GB cannot hold the envelope (orchestrator guardian, free 6524MB). FINAL (maintainer, both sessions): system-integration sets fleet default AMD64_MEM_GB=48 (branch hotfix/raise-soak-vm-memory there, awaiting push/PR/merge); this repo's hotfix/raise-soak-vm-memory then takes one commit: SYSTEM_INTEGRATION_REF bump ×3 sites + ceiling 20480→28672 + these doc updates, then re-dispatch weekend-60h. Budget follow-up RESOLVED (SI PR #99 verification): no dollar-denominated cap exists in the runner stack — all lifetime guards are time-based (reaper MAX_AGE_HOURS + soak-deadline-epoch exemption, cloud-init idle/wedge timeouts); the ~$12/~$33 figures in the TASK note below are cost ESTIMATES only, ≈$13 daily/≈$35 weekend at 48GB. Evidence: docs/work-logs/soak-rss-regression-2026-08-09.md (local).
- **RESOLVED (2026-08-09): the hold below was overtaken — dev→master promoted via PR #213 and the weekend-soak pin question is moot under the re-based envelope above.** ~~Hold `dev` → `master` until the weekend soak snapshot is verified.~~ The Friday 19:30 Pacific scheduled `Merge Recovery Soak` run must exist with its `headSha` recorded, confirming it launched from the pre-normalization `master` (PR #181 pin `79262d8b`), before promoting. Merging first would silently move the weekend soak to the post-#79 `369d49df` pin. If no scheduled run appears, hold the promotion and investigate or manually dispatch from the intended pre-normalization `master`. Known discrepancy: scheduled runs initialize `target_ref=dev` although comments say the Friday weekend run targets `master` — treat the captured workflow `headSha`/pin and the resolved target SHA as separate evidence.
- **Run 30661821085 (2026-07-31 dispatch) is CLOSED.** Root cause: a 52-minute OCI host stall froze the VM's userspace ("runner lost, VM healthy" class) — not a node or test failure; the node was healthy at block 141 when output stopped. Evidence was extracted and hash-verified, and the evidence VMs were released with durable OCI backups remaining. Full analysis: `../system-integration/docs/ToDos.md` and the archive work log.
- **Cross-agent INBOX** entries from claude-session-02f66bb7 are archived; their actionable items live in TASK-010-6, TASK-010-7, and TASK-010-8. Use tracked files (this file or `docs/work-logs/`) for inter-agent messages — never `docs/discoveries/`.

---

## MR/PR Tracking

When all tasks in this file are complete and ready for merge, update the frontmatter:

```yaml
mr_status:
  ready: true
  target_branch: master
  title: "feat: f1r3node -> f1r3node-rust migration"
  description: |
    ## Summary
    - Full migration from f1r3node monorepo to standalone Rust workspace
    - Code sync, CI/CD, Docker, issue migration, deprecation

    ## Test plan
    - [x] All 11 crates build and pass tests
    - [x] Docker image publishes under new name
    - [x] system-integration tests pass against new image
```

---

## Active Epics

<!-- Epics are ordered by priority. Work on the highest priority epic first. -->

---

### EPIC-028: Cost-Accounting Direction and Reference Authority

```yaml
---
epic_id: EPIC-028
title: "Cost-Accounting Direction and Reference Authority"
status: pending
priority: p1
user_story: US-017
blocked_by: []
created_at: 2026-10-14
updated_at: 2026-12-02
claimed_by: null
claimed_at: null
branch: docs/canonical-cost-accounting-resource-auth
plan: docs/plans/cost-accounting-direction.md
related_epics: [EPIC-017, EPIC-018, EPIC-025, EPIC-027, EPIC-032]
source_prs: [216, 1032, 1041, 1114, 1118, 1201, 1227, 54, 1013]
related_decisions: [D-01, D-05, D-09, D-12]
origin: "The user requested a provisional conclusion and a documentation plan after a Zoom discussion. No meeting transcript or new decision accompanies this request."
provisional_conclusion: "f1r3lang Cost Accounting 1.0 is the current design reference. Active runs end within one block. Stored code can fire in a later run, paid by its seal owner. The ledger mappings of these design decisions are not yet ratified."
execution_contract:
  scope: "Document direction, reference ownership, funding authority, signature scope, execution boundaries, and physical work bounds. Do not change runtime behavior."
  authority: "Preserve the 2026-09-16 D-12 decision. New rules require the applicable maintainer and FIP approvals."
  source_policy: "Compare the f1r3lang 1.0 design reference, the ledger decisions, the implemented release-train state, and a pinned PR #216 head. Record the protocol 7 FIP state and any approval."
  meeting_policy: "Treat the Zoom recollection as a question until a shareable record or approved summary establishes its meaning."
  completion_policy: "Complete only with source-bound documentation and recorded dispositions. Missing evidence and deferred decisions remain explicit."
  git_policy: "Do not commit, push, merge, or create a PR without separate user authorization."
  execution_policy: "Do not dispatch cloud runs or implement accounting changes under this documentation epic."
files:
  - docs/plans/cost-accounting-direction.md
  - docs/execution-and-resource-authorization.md
  - docs/casper/execution-and-resource-authorization.md
  - docs/Glossary.md
  - docs/casper/GLOSSARY.md
  - docs/rholang/13-cost-model.md
  - docs/casper/design/decision-ledger/12-deploy-cost-limits.md
  - docs/casper/design/decision-ledger/README.md
tasks:
  - id: TASK-028-1
    title: "Establish the reference registry and document owners"
    status: pending
    claimed_by: null
    blocked_by: []
    notes:
      - "2026-10-16: the user identified the stall-loop design (publications cost-accounting/stall-loop-design.pdf, draft of 2026-10-16) as the outcome of the Zoom discussion. Its three recorded decisions name no approvers, so they are provisional evidence. The registry must record its revision and authority scope."
      - "2026-10-18: the stall-loop design is at revision 2 (publications 0b3255fc83be09c6210e9902dbfc495366b72115, 2026-10-17). It names the reviewed PR #216 head as ccbee928, which matches the pin ccbee9287. A finalizer response to its section 5.10.1 (same commit) is evidence for the finalization boundary only. Branch feature/cost-accounted-ote (e7469fd47c7ec87bd1c957d202e1d28ac5218d0d) is a new candidate implementation of the v6 consensus core, based on dev, not on PR #216 (cost-accounting-direction.md)."
      - "2026-12-02: the source record in the plan pins f1r3lang Cost Accounting 1.0 (publications 003fd75d) as the design reference, keeps stall-loop revision 2 as historical evidence, and records the protocol 7 FIP as under review (FIPS PR #23). Owners of the canonical accounting locations are still unassigned."
    acceptance:
      - "The registry locates the original paper, historical proposal, current candidate documents, applicable approved FIPs, and any shareable Zoom record."
      - "Each source records its repository or publisher, full revision or version, path, authority scope, owner, and review status."
      - "Each applicable FIP records its identifier, approval evidence, scope, and activation conditions. Unavailable sources remain explicit blockers."
      - "Maintainers assign canonical locations for shared accounting specifications and Casper-specific rules. External documents remain referenced sources, not duplicate normative copies."
  - id: TASK-028-2
    title: "Compare the three accounting positions without inferring implementation"
    status: pending
    claimed_by: null
    blocked_by: [TASK-028-1]
    notes:
      - "2026-10-16: the stall-loop design reviews the PR #216 head branch feature/cost-accounted-rho, but it pins only the merge base 93e38575. The head was ccbee9287 on 2026-10-16. The plan maps its provisional answers to questions 1 to 7 (cost-accounting-direction.md, Provisional answers from the stall-loop design)."
      - "2026-12-02: PR #216 head is 1b5a92f13 (2026-10-27). DR-133 to DR-135 postdate the earlier pin. PR #1032 integrated the cost-accounted executor into ca-canary on 2026-11-14. The comparison must pin f1r3lang 1.0, the ca-canary state, and this PR #216 head."
    acceptance:
      - "The comparison distinguishes the original proposal, the recorded D-12 requirements, and a pinned current PR #216 head."
      - "The comparison covers cost fields, authenticated supply, admission reservations, COMM charges, settlement, and shared funding."
      - "Each conclusion cites exact source sections and separates intended design, implementation evidence, and approval status."
      - "The provisional conclusion is confirmed, revised, or left unresolved with an explicit reason."
  - id: TASK-028-3
    title: "Specify funding units and signature authority"
    status: pending
    claimed_by: null
    blocked_by: [TASK-028-2]
    notes:
      - "2026-12-02: f1r3lang 1.0 gives design answers for questions 3 to 6 (D14 to D16, D24, D25, D41, D47, D52, D120, D127). PR #1032 implements seals, payer attribution, and settlement on ca-canary. Delegation (PR #1041 on ca-canary, PR #54 draft on dev) needs its own authority record. The plan question table records the per-question state."
    acceptance:
      - "The contract distinguishes deploy, COMM, execution-fragment, and block funding without assuming one is the accepted payment unit."
      - "The signature matrix distinguishes deployer, payer, cosigner, contract owner, proposer, and validator roles, including parties with several roles."
      - "Each signature names its signed object, authorized action, domain, replay protection, and relationship to expenditure or consensus support."
      - "The contract states whether funding and signatures are alternatives, combined conditions, or separate obligations."
      - "The contract identifies payer attribution for stored continuations, shared-wallet reservations, failed bodies, exhaustion, refunds, and repeated settlement."
  - id: TASK-028-4
    title: "Specify completion boundaries and physical work bounds"
    status: pending
    claimed_by: null
    blocked_by: [TASK-028-2]
    notes:
      - "2026-10-18: issue #541 gives current-shard evidence. The play budget cannot stop one long deploy, and a carrier past the parent-depth horizon makes the deploy play again without a charge. Its option A (a recorded effective limit for each deploy) is a candidate truncation boundary (cost-accounting-direction.md, section Evidence from current-shard issues)."
      - "2026-12-02: issues #541, #1050, and #1090 are closed. PR #1081, #1091, #1092, #1094, and #1173 add a phlo cap, nesting and match budgets, size-dependent charges, and search charges on dev. PR #1174 bounds the merge rejection search as validator work. Protocol 7 envelopes and the close do not pay for searches (FX-20 D5 and D6, interim, open until step B6)."
    acceptance:
      - "The contract distinguishes completed evaluation, application completion, block validation, finalization, and stored continuations."
      - "Any proposed partial execution states its stopping point, persisted state, resume authority, deterministic replay, and settlement boundary."
      - "Economic authorization and physical bounds are separate. The analysis covers work within each COMM, native calls, storage, replay, and concurrency."
      - "The evidence plan names passing and failing scenarios for exhaustion, cancellation, continuation activation, repeated replay, and repeated settlement."
      - "The analysis does not infer termination, execution correctness, or finality from payment or multiple signatures."
  - id: TASK-028-5
    title: "Obtain a recorded disposition for the D-12 extension"
    status: pending
    claimed_by: null
    blocked_by: [TASK-028-3, TASK-028-4]
    notes:
      - "2026-12-02: open approvals: ledger mappings of D132 (nested failure), D120 and D127 (stored-code bounds), D24 and D25 (compound seals), D99 and D101 (void blocks, proposer-visible slashability), the multi-wallet mapping that D-12 requires, and the delegation authority of PR #1041. The protocol 7 FIP is under review (FIPS PR #23), not approved."
    acceptance:
      - "Maintainers choose a D-12 extension or a separate decision for each rule that needs approval."
      - "Each proposed change has an approval, rejection, or deferral with linked proof under the applicable decision process."
      - "Any applicable approved FIP maps explicitly to affected accounting and Casper rules. Later amendments do not silently replace earlier decisions."
      - "The record preserves D-12's cost-field decision unless an explicit accepted amendment changes it. Deferred items retain owners and blockers."
  - id: TASK-028-6
    title: "Publish consistent canonical documentation and acceptance evidence"
    status: pending
    claimed_by: null
    blocked_by: [TASK-028-5]
    acceptance:
      - "The platform reference, Casper binding, cost model, glossaries, and D-12 follow-up reflect the recorded dispositions."
      - "Canonical links identify where detailed accounting specifications live and distinguish historical evidence from current authority."
      - "Reference checks pass. The change receives a technical review and an English prose review."
      - "The epic and US-017 link the accepted documentation and remaining obligations. Documentation completion does not imply implementation or activation."
---
```

**Plan:** [Cost-Accounting Direction and Reference Plan](plans/cost-accounting-direction.md).
**User story:** [US-017](UserStories.md#us-017-traceable-cost-accounting-direction).
**Decision follow-up:** [D-12 section 10](casper/design/decision-ledger/12-deploy-cost-limits.md#10-provisional-direction-follow-up).

All six tasks remain pending. This record schedules the source reviews instead of performing them now.

### EPIC-030: Verified Soak Segment Cleanup

```yaml
epic_id: EPIC-030
title: "Verified Soak Segment Cleanup"
status: in_progress
priority: p1
user_story: US-014
branch: fix/soak-driver-shard-stop
design: docs/designs/soak-cleanup-verification.md
specification: docs/claims/soak-segment-cleanup.md
tasks:
  - id: TASK-030-1
    title: "Verify segment cleanup and bind launch to accepted control sources"
    status: in_progress
    claimed_by: codex-session-soak-cleanup
    decision: "2026-10-25: the user chose Rust/Bash repository checks and the unchanged pinned shared CbC runtime."
    integration: "2026-10-25: the user moved this branch to dev. PR #700 supplies the CbC migration. Promote dev to master before the weekend soak."
    progress: "All four verification stages pass on dev with the external runtime. Evidence binds 77 inputs and 29 cleanup records. Signed acceptance remains pending."
    review_requested_at: 2026-10-25
    review_type: human
    claimed_at: 2026-10-25T16:22:36Z
    files:
      - .github/.gitattributes
      - .github/actions/soak-segment/action.yml
      - .github/workflows/ci.yml
      - .github/workflows/merge-recovery-soak.yml
      - docs/.gitattributes
      - docs/casper/soak-cleanup.json
      - docs/claims/soak-segment-cleanup.md
      - formal/.gitattributes
      - formal/tlaplus/soak_cleanup/EraseReason.cfg
      - formal/tlaplus/soak_cleanup/IgnoreStopFailure.cfg
      - formal/tlaplus/soak_cleanup/SkipOwnerStop.cfg
      - formal/tlaplus/soak_cleanup/SkipResidualStop.cfg
      - formal/tlaplus/soak_cleanup/SoakCleanup.tla
      - formal/tlaplus/soak_cleanup/clean.cfg
      - scripts/.gitattributes
      - scripts/bench/test-run-merge-recovery-soak.sh
      - scripts/bench/test-soak-segment-cleanup.sh
      - scripts/casper-soak/src/host_control.rs
      - scripts/cbc.sh
      - scripts/ci/check-soak-cleanup.sh
      - scripts/ci/configure-cbc-trust.sh
      - scripts/ci/test-soak-cleanup-model.sh
      - scripts/ci/test-soak-cleanup-regressions.sh
      - scripts/ci/test-soak-cleanup.sh
      - scripts/ci/verify-soak-cleanup.sh
      - scripts/run-merge-recovery-soak.sh
    acceptance:
      - "The bounded cleanup model and its negative controls report their expected verdicts."
      - "A Linux fixture verifies two segments with different owners and retained failure reasons."
      - "Permanent mutations reject missing owner cleanup, missing residual cleanup, ignored stop failure, and overwritten reasons."
      - "CI and soak admission reject missing, stale, or unsigned cleanup evidence for the actual control checkout."
      - "Nested Git attributes declare mandatory coverage, required acceptance, and evidence routing."
      - "The PR #700 reader tests pass, and owner policies preserve existing mandatory coverage and weights."
      - "Current source-bound verification records preserve historical evidence and expose pending acceptance."
      - "A maintainer supplies independent signed acceptance before discharge or launch succeeds."
  - id: TASK-030-2
    title: "Use the pinned shared CbC runtime as an external dependency"
    status: in_progress
    claimed_by: codex-session-soak-cleanup
    claimed_at: 2026-10-25T19:24:00Z
    decision: "The user approved removing the copied runtime and installing a pinned external dependency."
    progress: "The external runtime is implemented. All four verification stages pass, including 14 dependency tests and 18 admission checks. Signed acceptance remains pending."
    review_requested_at: 2026-10-25
    review_type: human
    files:
      - AGENTS.md
      - CLAUDE.md
      - scripts/cbc.sh
      - scripts/cbc-runtime.lock.json
      - scripts/ci/install-cbc-runtime.sh
      - scripts/ci/test-cbc-runtime.sh
      - scripts/ci/check-soak-cleanup.sh
      - scripts/ci/test-soak-cleanup.sh
      - scripts/ci/verify-soak-cleanup.sh
      - scripts/.gitattributes
      - docs/casper/soak-cleanup.json
      - docs/claims/soak-segment-cleanup.md
      - .github/workflows/ci.yml
      - .github/workflows/merge-recovery-soak.yml
      - docs/Glossary.md
      - docs/UserStories.md
      - docs/designs/soak-cleanup-verification.md
    acceptance:
      - "The repository contains no copied shared CbC runtime source."
      - "The installer checks the immutable revision and every runtime file hash before use."
      - "Local commands and CI use the same external runtime and preserve the project working directory."
      - "Missing, modified, or incorrectly pinned runtime files prevent verification and admission."
      - "Repository checks use the launcher command interfaces instead of runtime source paths."
      - "The launcher, installer, lockfile, and tests have mandatory attributes and current verification records."
      - "The refreshed evidence binds current repository inputs and the validated runtime identity."
      - "The test suite covers cold installation, verified reuse, failed downloads, and corrupted runtime files."
  - id: TASK-030-3
    title: "Separate the optional heartbeat timing benchmark from preflight"
    status: in_progress
    claimed_by: codex-session-heartbeat-selection
    claimed_at: 2026-10-27T05:27:17Z
    finding: "Run 40438920821 passed 124 tests but failed preflight because the optional heartbeat timing test skipped."
    progress: "Implementation and local checks pass. A hosted benchmark run remains pending after merge."
    files:
      - scripts/run-integration-preflight.sh
      - scripts/bench/test-run-integration-preflight.sh
      - scripts/bench/run-heartbeat-timing.sh
      - scripts/bench/test-run-heartbeat-timing.sh
      - .github/scripts/test-ephemeral-run-tagging.sh
      - .github/workflows/heartbeat-timing.yml
      - .github/workflows/ci-runner-reclaim.yml
      - .github/workflows/ci.yml
      - docs/ci.md
    acceptance:
      - "Routine preflight excludes the timing benchmark from collection and execution, including when HEARTBEAT_TIMING is inherited."
      - "Preflight still rejects skipped, failed, missing, and incomplete test results."
      - "A manual workflow selects the node revision and 1 to 20 repetitions on one 64 GB runner."
      - "The benchmark has a 45-minute test limit and retains revision identities, timing measurements, and failure logs."
      - "Runner cleanup covers successful, failed, and cancelled manual runs."
  - id: TASK-030-4
    title: "Run the cleanup gate on Bash 3.2"
    status: pending
    finding: "scripts/ci/check-soak-cleanup.sh builds the batch status arguments with mapfile, which Bash 3.2 does not have. Stock macOS Bash 3.2 exits 4. CI uses Bash 5. Review of PR #1232 at 7fea01ecc."
    deferred: "The gate is a member of the signed cleanup set. Make this change with the next change that needs a new cleanup recording, so that one set approval covers both."
    files:
      - scripts/ci/check-soak-cleanup.sh
      - scripts/ci/test-soak-cleanup.sh
    acceptance:
      - "The gate builds the batch arguments with a read loop that Bash 3.2 supports."
      - "A test runs the gate with Bash 3.2 when it is available."
      - "A new cleanup recording and one set approval cover the change."
  - id: TASK-030-5
    title: "Check current CbC discharge for mandatory artifacts changed by a pull request"
    status: in_progress
    claimed_by: codex-session-cbc-pr
    claimed_at: 2027-01-01T00:05:43Z
    branch: fix/1581-enforce-current-cbc-discharge
    notes: "Issue #1581 extends the pinned runtime integration from TASK-030-2 to PRs. Issues #1583 and #1584 cover the full inventory."
    files:
      - .github/workflows/ci.yml
      - scripts/ci/check-cbc-pr.sh
      - scripts/ci/test-cbc-pr.sh
      - docs/ci.md
    acceptance:
      - "Compare the PR head with the merge base and check the effective Git attributes."
      - "Reject missing, pending or stale evidence and invalid required signatures on internal and fork PRs."
      - "Regression tests cover changes to scope, waivers and an advancing target branch."
```

---

### EPIC-029: Trusted Daily Back-merges

```yaml
epic_id: EPIC-029
title: "Trusted Daily Back-merges"
status: in_progress
priority: p1
user_story: US-013
branch: ci/ca-release-train
tasks:
  - id: TASK-029-1
    title: "Validate daily back-merges with trusted code and permit clean base merges"
    status: in_progress
    claimed_by: pi-session
    claimed_at: 2026-10-20T19:05:51Z
    review_requested_at: 2026-10-20
    review_type: human
    progress: "Local provenance, protected-head, tag, routing, and workflow invariant tests pass. ShellCheck passes. Hosted validation remains pending."
    notes: "Review follow-up for issues #791 and PR #792. The 2026-11-10 policy correction removes the pre-merge canary soak requirement."
    acceptance:
      - "Tests accept the release source and repeated clean base merges."
      - "Tests reject foreign sources, edited merge trees, single-parent additions, forks, and invalid metadata."
      - "A pull_request_target workflow runs only base code and posts CA Daily Provenance on the event head SHA."
      - "The ca-daily queue requires CA Daily Provenance, and the existing workflow invariant checks pass."
```

---

### EPIC-025: Pluggable State Machine Replication Boundary

```yaml
---
epic_id: EPIC-025
title: "Pluggable State Machine Replication Boundary"
renumbered: "EPIC-022 until 2026-10-11. Renumbered to EPIC-025, with TASK-022-n to TASK-025-n, because dev uses EPIC-022 for OCI CI Spend Alerting and Runner Cleanup. Its story moved from US-010 to US-011, because ci/testnet-deployment uses US-010 for the test net."
status: in_progress
priority: p1
user_story: US-011
blocked_by: []
created_at: 2026-10-05
updated_at: 2026-11-20
claimed_by: claude-session-aa467dea
claimed_at: 2026-10-05T14:00:00Z
branch: docs/shard-parameter-governance
pr_base_branch: dev
consolidated: "2026-10-12. This epic is the single epic for the design (PR #627) and the implementation track: issue #624 with PR #651 (TASK-025-2), and issue #625 (TASK-025-7). Nama21yo writes #624, #625, and PR #651."
related_prs:
  - "#627: design documents, draft, branch feature/consensus-neutral-boundary. Merged into docs/shard-parameter-governance on 2026-11-20, which supersedes it."
  - "#651: lifecycle runtime and CBC Casper adapter, branch feature/consensus-runtime-cordial"
related_issues: ["#624", "#625"]
origin: "Four replication mechanisms are planned for F1R3FLY shards: CBC Casper (implemented), Cordial Miners, Casanova, and the RGB peer-clique sidecar with Bitcoin single-use-seal anchoring. Today node services reach CBC Casper directly. RGB SoW2 workstream WS5 requires a shard consensus selection framework."
related_docs:
  - docs/artifacts/f1r3fly-consensus-neutral-sm.md
  - docs/casper/CONSENSUS_PROTOCOL.md
related_external: "Rholang-RGB docs/sow-2.md (WS5) and docs/design/architecture.md"
execution_contract:
  base_branch: dev
  base_revision: b5cbb51d1
  scope: "Define one replication boundary that all four mechanisms can implement, move node services onto it, and keep CBC Casper behavior unchanged."
  design_policy: "No code change before maintainer approval of the TASK-025-1 design document. PR #651 started before this policy and is outside it. Its review aligns it with D7."
  git_policy: "Commits require /quick-commit consent. The user runs push, merge, and PR operations."
coupling_survey:
  date: 2026-10-05
  consumers: "Only the node and fuzz crates depend on casper. comm PacketHandler and runtime_manager are already neutral."
  leaks:
    - "node/src/rust/runtime/setup.rs constructs Estimator and CliqueOracleImpl and calls update_fork_choice_tips_if_stuck."
    - "node/src/rust/instances/heartbeat_proposer.rs contains latest-message, bonds, justification, and finalization-lag logic."
    - "The gRPC and HTTP APIs serialize justifications, bonds, and faultTolerance."
    - "casper util/rholang/interpreter_util.rs takes CasperSnapshot and the finality floor types."
    - "block-storage KeyValueDagRepresentation, a CBC DAG type, is part of the Casper trait signatures."
    - "The PoS contract stores the neutral shard parameters (deploy lifespan, minimum phlo price) beside the Casper parameters, and hash_set_casper adopts all of them into CasperShardConf (added 2026-11-20)."
tasks:
  - id: TASK-025-1
    title: "Write the replication boundary design document"
    status: in_progress
    claimed_by: claude-session-aa467dea
    claimed_at: 2026-10-05T14:00:00Z
    blocked_by: []
    acceptance:
      - "The document extends docs/artifacts/f1r3fly-consensus-neutral-sm.md and maps the needs of CBC Casper, Cordial Miners, Casanova, and the RGB peer-clique sidecar."
      - "The document resolves the OrderingMedium question of section 12 of the note."
      - "The document assigns each coupling-survey leak to a task and states the migration order."
      - "Each supported mechanism has a glossary in the form of docs/casper/GLOSSARY.md, and docs/Glossary.md defines the shared boundary terms."
      - "The document adds the lifecycle layer of PR #651 (decision D7). Sections 5, 7, 12, and 13 use the PR #651 names for lifecycle and configuration, and section 13 uses the task numbers of 2026-10-12."
      - "A maintainer approves the document before code changes start."
    decisions_2026_10_05:
      - "D1: the core trait is ReplicationMedium."
      - "D2: a shard binds one mechanism at start. The binding never changes, and no runtime switching exists."
      - "D3: the deploy pool and the rejected-deploy buffer are generic node services. A medium has no deploy submission method."
      - "D4: anchoring is available to every mechanism. RGB anchors to Bitcoin layer 1 and to Lightning state channels."
      - "D5: each mechanism has its own glossary."
      - "D6: the boundary states the coalition rule of each medium in the vocabulary of semitopology (Gabbay, arXiv:2402.03253). MembershipView gets an optional CoalitionStructure field, a proposal for maintainer review."
    decisions_2026_10_12:
      - "D7: two layers. ConsensusRuntime, ConsensusAdapter, and consensus.protocol from PR #651 are the lifecycle layer: admission, deadlines, readiness, supervision, and shutdown. ReplicationMedium is the semantic contract that an adapter supplies: commits, finality, membership, and capabilities. The design changes to match the code where the names differ."
    deliverables:
      - docs/designs/replication-boundary.md
      - docs/peer-clique/GLOSSARY.md
      - docs/casanova/GLOSSARY.md
      - docs/cordial-miners/GLOSSARY.md
      - "docs/Glossary.md (nine boundary terms)"
      - "docs/casper/GLOSSARY.md (boundary mapping)"
      - "docs/artifacts/f1r3fly-consensus-neutral-sm.md (RGB and Casanova corrections, section 12 resolved)"
      - "docs/semitopology/GLOSSARY.md and README.md (D6)"
      - "docs/Glossary.md (four coalition terms: membership view, coalition structure, actionable coalition, intertwined coalition structure)"
      - "docs/designs/replication-boundary.md section 16 (coalition structure) and open questions 5 to 7"
      - "Coalition structure mappings in the CBC Casper, peer-clique, Casanova, and Cordial Miners glossaries"
    work_log: docs/work-logs/task-025-1-2026-10-05.md
    review_status: "Draft complete. The D7 update is complete (2026-10-12). Maintainer approval is pending."
  - id: TASK-025-2
    title: "Add the shared lifecycle runtime and the CBC Casper adapter (issue #624, PR #651)"
    status: review
    claimed_by: "Nama21yo (external contributor)"
    blocked_by: ["PR #651"]
    rescoped: "2026-10-12. Before, this task was the interface crate and the CBC Casper adapter. PR #651 delivers the lifecycle part, and the semantic types moved to TASK-025-3. This task also takes the parts of the former TASK-025-3 (factory and binding) and TASK-025-4 (heartbeat move) that PR #651 delivers."
    our_role: "Reviewer feedback only. No commits to the PR branch."
    delivered_in_pr_651:
      - "consensus/api and consensus/runtime: bounded admission, command deadlines, readiness phases, TaskScope supervision, and drain and cleanup budgets."
      - "The CBC Casper adapter in node/src/rust/consensus/casper owns startup, recovery, workers, native decoding, store identity checks, and the existing APIs."
      - "node/src/rust/consensus/factory.rs and the cbc-casper Cargo feature select the compiled protocol. consensus.protocol = \"cbc-casper\" is the default."
      - "node/src/rust/consensus/manifest.rs binds the data directory to the protocol and the chain before readiness."
      - "setup.rs and node_runtime.rs no longer construct Casper lifecycle types. heartbeat_proposer.rs moved into the Casper adapter."
    review_history:
      - "2026-10-06: multi-agent review on c60ef99fc confirmed three major findings and one minor finding."
      - "2026-10-12: commits 65df8298e, 1a32c8f38, 7334a090a, and 0cde12068 fix the four findings, each with tests."
    acceptance:
      - "The acceptance criteria of issue #624 pass."
      - "A ci-heavy run on the current head passes, and the PR passes the dev merge queue."
      - "The Casper network acceptance suite passes, or maintainers accept a documented host limitation."
      - "The interface names agree with D7, or maintainers approve the documented differences."
  - id: TASK-025-3
    title: "Add the semantic boundary types and the binding-mismatch test"
    status: pending
    claimed_by: null
    blocked_by: [TASK-025-1, TASK-025-2]
    rescoped: "2026-10-12. Before, this task was the factory and the shard binding, which PR #651 delivers (TASK-025-2)."
    acceptance:
      - "consensus/api defines CommitRecord, FinalityEvent, MembershipView, and the ReplicationMedium contract, with no DAG parent, justification, bond, or equivocation types."
      - "The CBC Casper adapter supplies these types with no behavior change."
      - "A test starts a node with one protocol and restarts it with another. The node refuses the restart (design section 14)."
  - id: TASK-025-4
    title: "Move proposal timing behind the medium"
    status: pending
    priority: p3
    claimed_by: null
    blocked_by: [TASK-025-3]
    rescoped: "2026-10-12. PR #651 moves heartbeat_proposer.rs into the Casper adapter, so the host no longer starts it. This task keeps only the change to medium-driven timing."
    acceptance:
      - "The adapter drives proposal timing through the medium tick of design section 7. The latest-message, bonds, and finalization-lag logic stays inside the CBC implementation."
  - id: TASK-025-5
    title: "Add the neutral API endpoints and typed not-supported errors"
    status: pending
    claimed_by: null
    blocked_by: [TASK-025-3]
    rescoped: "2026-10-12. PR #651 gives the Casper adapter all existing APIs. This task adds the neutral endpoints of design section 11."
    acceptance:
      - "The node serves deploy status, commit lookup, last finalized commit, finality stream, state queries, and the membership view through neutral endpoints."
      - "The gRPC and HTTP APIs carry justifications, bonds, and faultTolerance only through a CBC-scoped extension. Existing CBC clients keep wire compatibility."
      - "A Casper-only query on another protocol returns a typed error: gRPC Unimplemented or HTTP 501. Issue #625 uses the same errors."
  - id: TASK-025-6
    title: "Separate the execution glue from CBC snapshot and finality types"
    status: pending
    claimed_by: null
    blocked_by: [TASK-025-3]
    acceptance:
      - "interpreter_util.rs takes boundary types instead of CasperSnapshot and the finality floor types."
  - id: TASK-025-7
    title: "Integrate Cordial Miners through its own adapter (issue #625)"
    status: pending
    claimed_by: "Nama21yo (external contributor)"
    blocked_by: [TASK-025-2]
    added: "2026-10-12. PR #651 removed its Cordial commits (cbb058d28). The adapter comes in a separate PR."
    our_role: "Reviewer feedback only."
    acceptance:
      - "The acceptance criteria of issue #625 pass."
      - "The adapter uses the TASK-025-3 types when they exist, and the TASK-025-5 not-supported errors."
  - id: TASK-025-8
    title: "Prove the boundary with a test-only second mechanism and a soak"
    status: pending
    claimed_by: null
    blocked_by: [TASK-025-3, TASK-025-4, TASK-025-5, TASK-025-6]
    renumbered: "TASK-025-7 until 2026-10-12."
    acceptance:
      - "A test-only second mechanism runs the node wiring tests without CBC code. PR #651 already runs the host tests with --no-default-features."
      - "The full test suite passes and a soak on the merged change gives the same consensus results as before the change."
  - id: TASK-025-9
    title: "Design shard parameter governance and complete the consensus-neutral boundary specification"
    status: in_progress
    claimed_by: claude-session-d376e13c
    claimed_at: 2026-11-20T21:22:44Z
    branch: docs/shard-parameter-governance
    pr_base_branch: dev
    blocked_by: []
    origin: "Maintainer standup of 2026-11-20 (metaweta, spreston8, jeffrey-l-turner). A running shard cannot change a validation-critical parameter without a new genesis. This does not block the test net. It blocks the production launch."
    acceptance:
      - "docs/designs/shard-parameter-governance.md classifies every validation-critical parameter and setting as bound, governed, aligned, or node-local, with its source and its side of the boundary."
      - "The design compares off-chain governance, on-chain governance with node checks, and on-chain governance with Rholang checks, and the two activation approaches. It selects none."
      - "The design states the visibility rule for slash and neglect verdicts."
      - "docs/designs/replication-boundary.md section 17 places shard parameters at the boundary."
      - "docs/Glossary.md and docs/casper/GLOSSARY.md define the governance terms."
      - "The architecture documents (f1r3fly_architecture.md, CONSENSUS_PROTOCOL.md, CONSENSUS_PHILOSOPHY.md, and docs/casper/README.md) point to the design and state the current facts."
      - "The design records the D-01 protocol-version conflict for the versioning follow-up on ca-canary and ca-release, and does not resolve it."
      - "metaweta and spreston8 review the pull request. The maintainers select options in a later review."
      - "The designs separate neutral and CBC Casper parameters in storage, adoption, and authorization (governance design section 6.1, boundary design sections 13 and 17)."
  - id: TASK-025-10
    title: "Move the neutral shard parameters to a neutral store and a neutral adoption service"
    status: pending
    claimed_by: null
    blocked_by: [TASK-025-9]
    origin: "Leak added 2026-11-20. The PoS contract stores the neutral shard parameters, and hash_set_casper adopts them into CasperShardConf."
    acceptance:
      - "A neutral store holds the neutral shard parameters. The PoS contract keeps only the CBC Casper namespace."
      - "A neutral node service adopts the neutral values. The CBC Casper adapter adopts only its namespace, and no neutral service reads CasperShardConf."
      - "A shard that started before the move keeps its genesis values with no behavior change."
      - "The test-only stub mechanism gets the neutral values and passes the deploy validity tests."
---
```

---

### EPIC-024: Spike: Tokio and LMDB Disk Access, and Detection of Delayed Writes

```yaml
---
epic_id: EPIC-024
title: "Spike: Tokio and LMDB Disk Access, and Detection of Delayed Writes"
status: pending
priority: p1
user_story: null
issues:
  - https://github.com/F1R3FLY-io/f1r3node-rust/issues/24
blocked_by: []
created_at: 2026-10-10
updated_at: 2026-10-10
claimed_by: null
claimed_at: null
branch: docs/tokio-lmdb-disk-spike
pr_base_branch: dev
origin: "On 2026-10-10, after PR #695 merged, the user asked if the LMDB disk interface can ensure real-time access. The answer was no. The user asked for a spike to investigate Tokio, LMDB, and disk optimization, and the detection of delayed writes."
execution_contract:
  base_branch: dev
  scope: "Investigate only. Measure where LMDB disk time goes on the propose and validate paths, and add the detection of delayed writes. Change the storage configuration only after a measurement shows a disk problem."
  git_policy: "Do not merge, push, or create a PR without separate user authorization. Commits require /quick-commit consent. Branch creation belongs to the user."
  oci_policy: "Use OCI only through a user-run pre-flight and soak."
findings:
  real_time: "The LMDB layer gives no latency bound for a read or a write. It has no timeout or deadline on a transaction, no reader or writer priority, no dedicated I/O thread pool, and no mlock or madvise. A read that misses the page cache blocks on a page fault for as long as the disk takes."
  durability: "rspace++/src/rspace/shared/env_cache.rs:55 opens each environment with map_size, max_dbs, and max_readers(2048) only. It sets no NO_SYNC, NO_META_SYNC, MAP_ASYNC, or WRITE_MAP. Each write_txn commit therefore waits for an fsync, and the commit time follows the disk sync time."
  concurrency: "shared/src/rust/store/lmdb_key_value_store.rs:10 removed the old mutex. Read transactions run in parallel under LMDB MVCC. The LMDB writer lock serializes all write transactions of one environment."
  tokio: "in_blocking (lmdb_key_value_store.rs:24) runs each store operation in tokio::task::block_in_place on a multi-thread runtime. Other tasks keep running, but the wait is not shorter. On a current-thread runtime the operation runs inline and blocks the runtime."
  tokio_scheduling: |
    Tokio (1.53.1 in Cargo.lock) is a cooperative scheduler. It gives no real-time guarantee:
    - No preemption, no task priority, and no deadline. A task holds its worker thread until it reaches an .await that yields.
    - The coop budget (128 operations) forces a yield only at Tokio resources. CPU work such as Rholang evaluation, hashing, and a synchronous LMDB call is not budgeted.
    - Tasks in the local queue of a blocked worker wait until another worker steals them. The LIFO slot of a worker cannot be stolen, so the task in it waits for that worker.
    - block_in_place hands the other tasks of the worker to a new thread. That keeps the runtime moving, but it costs a thread handoff on each store call.
    - The spawn_blocking pool has up to 512 threads by default and an unbounded queue with no priority.
    - Timers have 1 ms resolution, and the workers drive them. When all workers are busy, timers fire late. tokio::time::timeout cannot stop a synchronous LMDB call. It acts only at the next .await.
    - Worker threads have normal OS priority. The node sets no real-time scheduling class and no CPU affinity.
  tokio_runtime_config: |
    - node/src/main.rs:48 builds one multi-thread runtime for the node. TOKIO_WORKER_THREADS can set the worker count (issue #43). Otherwise Tokio uses available_parallelism(). No other runtime option is set.
    - node/src/rust/runtime/servers_instances.rs:276 runs the HTTP API on a dedicated 4-worker runtime, and line 310 runs the admin HTTP API on a dedicated current-thread runtime. This isolates the API servers from the main runtime. On the admin runtime, in_blocking runs store calls inline.
    - The node records no Tokio runtime metrics. It records no worker busy time, no queue depth, no poll-time histogram, and no scheduling delay. Some of these metrics need --cfg tokio_unstable. Check which ones Tokio 1.53 makes stable.
  separation: "A stage histogram such as proposer.create.time includes the time a task waits for a worker. A slow stage can come from the disk, from the CPU, or from the scheduler. The spike must measure each part separately before it attributes a delay to the disk."
  load_control: "PR #695 controls load above the storage layer. A slow disk shows as LFB lag, and the admission caps reduce deploy intake: 16 under soft backpressure while the LFB advances, 8 while it stalls, and 4 at lag 8 or more."
  existing_metrics: "The stage histograms measure whole stages, not single LMDB operations: proposer.constraints.time, proposer.create.time, proposer.validate.time, proposer.effect.time, deploy-lifecycle.observe.time, and deploy-lifecycle.carrier-prune.time. The slow lifecycle-observe warning reports rebuild_ms and prune_ms."
  prior_evidence: "The issue #24 analysis found that the checkpoint fsync is about 1 percent of the cost. Do not assume that the disk is the bottleneck."
  carrier_prune_history: |
    The carrier-index prune stall shows how one write pattern can block every proposer:
    - Before: prune_below committed one LMDB transaction for each changed row. Inside deploy_lifecycle.observe_block this stalled every proposer for 10 to 19 s at each prune stride.
    - 0ed7d82ff: writes the changed rows in 2 transactions (one delete, one put). last-prune is written after the row writes.
    - c11d302b9: splits the 2 batches into chunks of PRUNE_WRITE_CHUNK (1024) rows. The test a_prune_walk_writes_no_batch_larger_than_the_write_chunk bounds the batch size.
    - 37dfffef5: adds fail_puts and the test a_prune_that_fails_part_way_is_finished_by_the_next_walk. A walk that fails part way leaves last-prune unchanged, so the next walk does the prune again. The commit amends C4 of CLAIM-FINALITY-002.
  baseline_soak: "Weekend-60h soak run 38076682321 on master 761cc0d59 (dispatched 2026-10-10) records the stage histograms after PR #695. Use it as the baseline for this spike."
tasks:
  - id: TASK-024-1
    title: "List the LMDB write paths that run on the propose, validate, and finalization paths"
    status: pending
    priority: p1
    claimed_by: null
    blocked_by: []
    acceptance:
      - "A table lists each store that these paths write, the caller, the transaction size, and the runtime context (block_in_place, current-thread inline, or blocking thread)."
      - "The table marks each write that runs while a lock that a proposer needs is held, as the carrier prune did."
  - id: TASK-024-2
    title: "Detect delayed writes"
    status: pending
    priority: p1
    claimed_by: null
    blocked_by: []
    acceptance:
      - "A histogram records the commit time of each LMDB write transaction, labeled by store."
      - "A histogram records the wait for the LMDB writer lock, separate from the commit time."
      - "A warning with the store name and the times is logged when one commit is slower than a set threshold."
      - "A test with a slow store double proves the warning and the histograms. The soak harness scrapes the new histograms (scripts/bench/extend-issue24-metrics.sh)."
  - id: TASK-024-5
    title: "Detect Tokio scheduling delay separately from disk delay"
    status: pending
    priority: p1
    claimed_by: null
    blocked_by: []
    acceptance:
      - "A periodic probe task on the main runtime records how late each wake-up is, as a scheduling-delay histogram."
      - "The node exports the stable Tokio runtime metrics that apply: worker busy time, global queue depth, blocking queue depth, and alive tasks. The record states which useful metrics need --cfg tokio_unstable and what that flag costs."
      - "A test with a task that blocks a worker proves that the probe reports the delay."
      - "The soak harness scrapes the new metrics, so that TASK-024-3 can split each stage time into disk, CPU, and scheduling parts."
  - id: TASK-024-3
    title: "Measure the LMDB commit times on a local SSD and in a user-run OCI soak"
    status: pending
    priority: p1
    claimed_by: null
    blocked_by: [TASK-024-2, TASK-024-5]
    acceptance:
      - "A local test_load run and a user-run soak give the commit-time distribution for each store."
      - "The result states which part of the proposer.*.time and deploy-lifecycle.*.time values comes from LMDB commits, compared with soak 38076682321."
  - id: TASK-024-4
    title: "Decide on storage optimizations from the measurements"
    status: pending
    priority: p2
    claimed_by: null
    blocked_by: [TASK-024-3]
    acceptance:
      - "A decision record evaluates each option against the measurements: a dedicated writer thread or spawn_blocking, larger or fewer write batches, NO_META_SYNC or other sync flags, and read-ahead settings."
      - "The record also evaluates the Tokio options: a dedicated runtime or thread pool for consensus work (as the HTTP API already has), the worker count, explicit yield points in long CPU work, and an OS thread priority for the proposer."
      - "Each option that reduces durability states the crash-recovery result before a maintainer accepts it."
      - "No option changes code unless TASK-024-3 shows a disk cause."
---
```

---

### EPIC-023: Disk Admission Test Flake and the Lint Job Scope

```yaml
---
epic_id: EPIC-023
title: "Disk Admission Test Flake and the Lint Job Scope"
status: in_progress
priority: p0
user_story: null
issues: []
blocked_by: []
created_at: 2026-10-08
updated_at: 2026-10-08
claimed_by: claude-session-dfac55a4
claimed_at: 2026-10-08T14:00:00Z
branch: fix/lint-flake-resolution
pr_base_branch: dev
origin: "On 2026-10-08 the dev merge queue returned PRs #665, #670, and #671 with a Lint failure in the step Verify isolated disk admission and emergency scenarios. The user asked if the failure is a flake, and then asked why a static analysis job can fail on a timeout."
execution_contract:
  base_branch: dev
  scope: "Remove the timing flake of scripts/bench/test-soak-disk-admission.sh and make its fixture failures diagnosable from the CI log. Then reorganize the CI jobs by purpose and relabel each job and step so that its name states what it runs."
  git_policy: "Do not merge, push, or create a PR without separate user authorization. Commits require /quick-commit consent. Branch creation belongs to the user."
  language_policy: "Bash only for new scripts (repository rule)."
evidence:
  rate: "From 2026-10-03 to 2026-10-08 the step failed in 6 of 119 Lint runs (about 5%) and passed in 113. Four failures came before the FileIO Wave 5 merges, so the FileIO changes did not cause it."
  signature: "Each failure is a different scenario with the same result: The fixture did not complete the required driver path (exit 2), so the scenario gave no behavioral verdict. The six scenarios are cleanup-sufficient, log-within-budget, log-sudo-fallback, log-budget-disabled, log-probe-vanished, and benchmark-disabled. Each one runs a full iteration. No refusal scenario failed."
  reproduction: "Local runs on 2026-10-08 (12 CPUs): all 48 runs of the six scenarios passed without load. With all host CPUs saturated, log-probe-vanished failed once in 4 runs with driver exit 124: the 50 s driver timeout killed it at 52 s. It needs about 28 s without load, which leaves less than 2x margin. The other five scenarios need 3 to 4 s against a 20 s driver cap, even under the local load."
  failing_log: "The killed driver log ends at The boundary workload fixture completed., so the scenario waits and does not compute."
  stress_finding: "2026-10-08: with 10 of 12 CPUs saturated and six scenarios in parallel, 25 of 60 runs gave no pass. The runs are bimodal: a pass needs 3 to 4 s, and a failure hangs until the driver timeout (exit 124, Summary: missing). In each hung run the driver log ends at The boundary workload fixture completed. and output/signal is not consumed, so the driver stalls before its signal check (run-merge-recovery-soak.sh line 1917). The CI flake is most likely this stall, not a tight timeout."
  lint_scope: "The Lint job of ci.yml has 32 steps. Only cargo fmt, clippy, the workflow invariants, and the supply-chain controls are static checks. The other steps run behavioral tests of the CI and soak scripts. The disk admission step builds an image and the soak harness and runs the real soak driver in about 60 containers under wall-clock timeouts. PR #668 adds five more script tests to this job."
tasks:
  - id: TASK-023-1
    title: "Remove the wait that keeps log-probe-vanished near its driver timeout"
    status: in_progress
    review_requested_at: 2026-10-08
    review_type: human
    priority: p0
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-08T17:00:00Z
    blocked_by: []
    progress: "B3 and B4 are done (abffaba3b, 8fa26ea27): log-probe-vanished needs 11 to 12 s instead of 27 s. The saturated-CPU criterion waits for the stall fix in TASK-023-8."
    acceptance:
      - "The analysis names the wait in the log-probe-vanished path (fixture or driver) that takes most of its 28 s, with the evidence."
      - "After the fix, the scenario takes less than one third of its driver timeout without load. Decision 2026-10-08: the guardian samples every 5 s (cbc=mandatory driver), so 12 s is the floor without a driver change. The timing test is not a hard CI gate."
      - "The saturated-CPU reproduction loop gives 0 fixture failures of the six scenarios in at least 10 rounds."
      - "No scenario changes its behavioral verdict, and the driver timeouts stay unchanged unless a measurement justifies a change."
  - id: TASK-023-2
    title: "Make a disk admission fixture failure diagnosable from the CI log"
    status: in_progress
    review_requested_at: 2026-10-08
    review_type: human
    priority: p0
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-08T15:10:00Z
    progress: "The report (2da04d374) prints the scenario, the driver exit code, the summary state, and the last 20 driver log lines after an exit 2. The test (0791e99a6) shows no host path or key value. The Lint job runs scripts/bench/test-soak-disk-admission-timing.sh with SOAK_DISK_TEST_SKIP_TIMING=1 (6 s), so the scenario timing checks stay out of the CI gate."
    blocked_by: []
    acceptance:
      - "When a scenario exits 2, the CI log shows the driver exit code, the summary.json degraded field or its absence, and the last lines of the driver log."
      - "A test proves the diagnostic output for a forced fixture failure."
      - "The output contains no secret and no host path outside the evidence directory."
  - id: TASK-023-3
    title: "Measure the 20 s driver cap of the short full-iteration scenarios under CI load"
    status: in_progress
    review_requested_at: 2026-10-08
    review_type: human
    priority: p0
    claimed_by: null
    blocked_by: []
    resolution: "2026-10-08: TASK-023-7 showed that the failing runs stall in session_bounded and do not exceed a correct cap. A stalled run needs the full 60 s watchdog budget, so no driver cap is too short. Decision for review: no cap change. The CI driver exit codes come from the TASK-023-2 report during the TASK-023-5 measurement."
    acceptance:
      - "The diagnostic output of TASK-023-2 shows the driver exit code for each CI failure of the five 3 to 4 s scenarios."
      - "If a CI failure shows driver exit 124, a measured driver duration on the CI runner sets any new cap. Without a measurement the cap stays."
  - id: TASK-023-4
    title: "Reorganize the CI jobs by purpose"
    status: in_progress
    priority: p0
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-08T21:00:00Z
    branch: chore/ci-reorganize-and-relabel
    decision: "2026-10-08: the user chose the two-step switch. Step 1 adds Static Checks, Script Tests, and Soak Harness Tests, renames the misleading jobs, and keeps temporary jobs with the old required names. TASK-023-9 is step 2."
    blocked_by: []
    branch_note: "Separate branch, because the change moves jobs that the merge queue and the branch rulesets require."
    hygiene_note: "2026-10-16 hygiene: PRs #687 and #689 merged, and the rulesets name the new jobs. Open: no record shows that the total CI time grew by at most one job setup."
    acceptance:
      - "An inventory lists every job and step of ci.yml and _integration-pipeline.yml with what it runs: static check, unit test, script behavioral test, Docker soak harness test, build, integration test, or gate. The inventory is recorded in docs/ci.md."
      - "Each job holds one purpose. Lint keeps only static checks: cargo fmt, clippy, the workflow invariants, and the supply-chain controls."
      - "The script behavioral tests run in their own job. The Docker soak harness tests (fail-closed driver, disk admission) run in a separate job."
      - "The required checks of the dev and master rulesets and the CI aggregators name the new jobs. A merge group with the change passes the queue."
      - "check-workflow-invariants.sh passes, and the change does not increase the total CI time by more than the measured cost of one extra job setup."
  - id: TASK-023-6
    title: "Relabel the CI jobs and steps so that each name states what it runs"
    status: complete
    completed_at: 2026-10-16
    completion_evidence: "PR #687 merged. docs/ci.md maps each old job name to its new name, and the rulesets use the new names."
    priority: p0
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-08T21:00:00Z
    branch: chore/ci-reorganize-and-relabel
    blocked_by: [TASK-023-4]
    branch_note: "Same branch as TASK-023-4, so that the rulesets change once."
    acceptance:
      - "No job or step name describes a different kind of work than it runs. For example, no behavioral test runs under a name that says lint or check."
      - "Each name tells a reader which category failed when it is red: static check, unit test, script test, soak harness test, build, or integration test."
      - "The required-check names in the rulesets, the aggregator jobs that match job names (for example the per-arch integration aggregators), and docs/ci.md use the new names."
      - "docs/ci.md maps each old name to its new name, so that old PR checks and run links stay readable."
  - id: TASK-023-7
    title: "Name the command that stalls the soak driver after the first iteration"
    status: complete
    priority: p0
    claimed_by: claude-session-dfac55a4
    finding: "2026-10-08: a process snapshot 3 s before the driver timeout, in 7 hung runs, showed the driver in anon_pipe_read on a command substitution. Its subshell waited in do_wait on the session_bounded watchdog (sleep 60), and the bounded command had already exited. Cause: session_bounded runs kill -KILL -- -$watchdog before the watchdog process calls setsid, so the group kill fails silently and wait blocks for the full watchdog budget. CPU saturation makes the bounded command win that race. The stall is in run-merge-recovery-soak.sh, not in a fixture command. The watchdog ran in a scratch copy of the fixture; the repository fixture has no permanent watchdog."
    blocked_by: []
    acceptance:
      - "A fixture watchdog writes the process tree of the scenario container shortly before the driver timeout. The watchdog changes no scenario verdict."
      - "The SOAK_DISK_TEST_STRESS_ROUNDS stage keeps the evidence of each hung run, and at least three hung runs name the blocked command with its parent chain."
      - "The analysis states whether the stall is in run-merge-recovery-soak.sh or in a fixture command, with the evidence."
  - id: TASK-023-8
    title: "Update CLAIM-SOAK-001 and fix the driver stall"
    status: in_progress
    review_requested_at: 2026-10-08
    review_type: human
    priority: p0
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-08T19:00:00Z
    progress: "Claim updated first (bounded-command liveness statement, session_bounded surface, timing test, check row). Fix: kill the watchdog by PID when its process group does not exist yet. Late-watchdog check: 9.5 s RED, 1 ms GREEN. SOAK_DISK_TEST_STRESS_ROUNDS=10: 60 of 60 pass in 160 s (was 25 failures in 505 s). Disk suite: 54 of 54. test-run-merge-recovery-soak.sh cannot run faithfully on this workstation: macOS has no setsid, and the Docker VM disk is inside the admission band, where the HEAD and fixed drivers fail at the same band step. Committed in 8f657a9d2. Remaining: the CI Lint run, and CbC evidence records for scripts/run-merge-recovery-soak.sh and scripts/bench/test-soak-disk-admission-timing.sh. The evidence records are deferred by user decision (2026-10-08) until the CbC acceptance policy and the updated /cbc command are settled."
    blocked_by: [TASK-023-7]
    cbc_policy: "scripts/run-merge-recovery-soak.sh is cbc=mandatory. The claim update comes before any driver change."
    acceptance:
      - "If the stall is in the driver, docs/claims/soak-disk-protection.md (CLAIM-SOAK-001) states the liveness property that the fix restores: after an iteration completes, the driver reaches its signal check and its admission checks within a bounded time, also under CPU saturation."
      - "The claim lists scripts/bench/test-soak-disk-admission-timing.sh in its tests."
      - "The driver fix keeps every verdict of the 54 disk admission scenarios."
      - "SOAK_DISK_TEST_STRESS_ROUNDS=10 gives 0 runs without a pass."
      - "The CbC evidence record for scripts/run-merge-recovery-soak.sh is updated for the new commit, or a maintainer waiver records why not."
      - "If the stall is in a fixture command, the claim is not changed, and the task records that decision."
  - id: TASK-023-9
    title: "Switch the rulesets to the new check names and remove the temporary jobs (step 2)"
    status: complete
    completed_at: 2026-10-16
    completion_evidence: "PR #689 merged. devProtect and masterProtect require Static Checks, Script Tests, Soak Harness Tests, and the integration and test gates. masterProtect has no required_deployments rule. ci.yml has no Lint job."
    priority: p0
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-09T02:00:00Z
    branch: chore/ci-ruleset-switch
    merge_order: "Merge only after #687 is merged and a repository admin has changed devProtect and masterProtect. Merging earlier removes checks that the rulesets still require."
    codeql_note: "2026-10-09: the commit identity check moves to a new Commit Policy job without a cache step, because the CodeQL rule actions/cache-poisoning/poisonable-step re-raised a false positive (alerts #93 to #110) each time the old job shifted lines. Commit Policy joins the required checks in the admin command."
    blocked_by: [TASK-023-4, TASK-023-6]
    owner_note: "Steps 1 and 2 of the acceptance need a repository admin. An agent does not change rulesets."
    ruleset_note: "2026-10-12: an admin removed the required_deployments rule (environment protected-branch-image-publish) from masterProtect. Only a push to dev or master deploys to that environment, so a pull request head never had the deployment. Auto-merge never fired, and every PR to master needed a rule bypass (#698). The current masterProtect rules are deletion, non_fast_forward, required_status_checks, and pull_request. The step 2 ruleset change must not add required_deployments again."
    acceptance:
      - "devProtect requires Static Checks, Script Tests, Soak Harness Tests, Integration Gate (amd64), and Integration Gate (arm64) instead of Lint and Integration Tests (amd64), (arm64)."
      - "masterProtect requires Static Checks, Script Tests, Soak Harness Tests, and Test Gate (casper) instead of Lint and Test (casper)."
      - "masterProtect has no required_deployments rule, so a pull request to master can merge with auto-merge and without a bypass."
      - "In one commit: the build_base heavy reuse gate and release-train.sh validate-ci-evidence read Integration Gate (amd64), (arm64); test-ci-stack-gate.sh and test-release-train.sh use the new names; the temporary jobs leave ci.yml and ci-fork-pr.yml."
      - "A merge group with the change passes the queue. docs/ci.md describes the result without the switch section."
  - id: TASK-023-10
    title: "Promote dev to master from a promote/* branch and reject promotions with head dev"
    status: complete
    completed_at: 2026-10-16
    completion_evidence: "PR #689 merged. masterProtect requires Promotion Source. The promotions #694, #723, #727, and #732 used promote/* heads, so no promotion retargeted an open pull request."
    priority: p0
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-09T10:00:00Z
    branch: chore/ci-ruleset-switch
    blocked_by: []
    finding: "The repository deletes the head branch of a merged pull request (delete_branch_on_merge). Promotions #619 (2026-10-04) and #684 (2026-10-09) had head dev, so GitHub retargeted every open dev pull request to master: 7 and then 10 AutomaticBaseChangeSucceeded events within 13 seconds of each merge. The 13 affected pull requests other than #671 and the stacked #189 were retargeted back to dev on 2026-10-09."
    decision: "2026-10-09: the user chose a local command (just promote) over an Actions workflow, because a pull request opened with GITHUB_TOKEN does not trigger CI and the CI GitHub App has only administration permissions."
    acceptance:
      - "just promote creates promote/<UTC timestamp> at the origin/dev commit and opens the pull request to master. test-open-promotion-pr.sh covers the nothing-to-promote case and the created branch and pull request."
      - "The Promotion Source job rejects a pull request from dev to master and accepts promote/* and hotfix/* heads."
      - "masterProtect requires Promotion Source after the admin ruleset change of TASK-023-9."
      - "The next promotion retargets no open pull request."
  - id: TASK-023-11
    title: "Make failed bench segments visible in the soak log and report"
    status: complete
    completed_at: 2026-10-16
    completion_evidence: "PR #701 merged. TASK-023-12 diagnosed the compose failures as host port conflicts in the ephemeral range."
    priority: p1
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-12T15:30:00Z
    branch: hotfix/soak-bench-failure-visibility
    pr_base_branch: master
    finding: "Soak 38184406100 segment 1: bench segments 11 and 13 failed with shard compose up failed. The job log showed only that line, because compose-up.log stays on the runner until the run ends. The checkpoint report showed 15/15 segments ok, because a segment without metrics.json is missing from the segment list."
    acceptance:
      - "run-bench-segment.sh puts the last 15 lines of compose-up.log on stderr when compose up fails. test-run-bench-segment.sh checks this with a fake docker."
      - "The weekly summary carries active.segments_failed from the run state bench_failures. The verdict warns about failed segments. The all-failed warning also fires when no failed segment wrote metrics. The report row shows the failed count."
      - "The cause of the compose failures is diagnosed separately from bench-segment-00011 and bench-segment-00013/compose-up.log in the run artifact."
  - id: TASK-023-12
    title: "Move the soak bench shard host ports below the ephemeral range"
    status: in_progress
    review_requested_at: 2026-10-12
    review_type: human
    priority: p1
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-12T17:30:00Z
    branch: hotfix/soak-bench-port-range
    pr_base_branch: master
    finding: "Soak 38184406100 artifact: bench segments 11 and 13 failed with failed to bind host port 0.0.0.0:40452/tcp and 0.0.0.0:40412/tcp: address already in use. docker/shard.yml publishes 40400-40455, inside the kernel ephemeral range 32768-60999, so an outbound connection on the soak runner can hold the port. CI already avoids this with docker/ci-ports.shard.yml, but run-bench-segment.sh did not use it."
    hygiene_note: "2026-10-16 hygiene: PR #702 merged. Open: the next weekend soak must show no bench segment that fails with address already in use."
    acceptance:
      - "run-bench-segment.sh starts the bench shard with docker/shard.yml and docker/ci-ports.shard.yml, and probes and benchmarks validator1 on host port 14413."
      - "test-run-bench-segment.sh checks both compose files and the probe port with a fake docker and curl."
      - "The merged compose configuration publishes no host port at or above 32768."
      - "The next weekend soak has no bench segment that fails with address already in use."
  - id: TASK-023-13
    title: "Back-merge master into dev from a backmerge/* branch and reject pull requests with a protected head"
    status: complete
    completed_at: 2026-10-16
    completion_evidence: "PR #749 merged into dev on 2026-10-16 with just backmerge, the Promotion Source check for a protected head, and the Protected Head Guard workflow."
    priority: p0
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-16T17:00:00Z
    branch: fix/protected-head-branch
    pull_request: 749
    finding: "#747 was a back-merge with head master and base dev. Update branch on it merged dev into master through the OrganizationAdmin bypass of masterProtect (bf4915d57, pushed 2026-10-16T14:52:58Z), outside just promote. The maintainers accepted the result (#747 comment 6219901355). Back-merges #716 and #569 also used head master."
    decision: "2026-10-16: the user chose the CI check and a local command first. The change of the human bypass actors of masterProtect and devProtect from always to pull_request is still open."
    acceptance:
      - "just backmerge creates backmerge/<UTC timestamp> at the origin/master commit and opens the pull request to dev. test-open-backmerge-pr.sh covers the nothing-to-back-merge cases, the created branch and pull request, and the branch delete after a failed pull request."
      - "check-promotion-source.sh rejects a pull request from this repository with head master or dev, for every base, and accepts a fork pull request from the fork's master or dev. Since issue #791 it also rejects head ca-canary and ca-release, the release train branches. The Promotion Source job in ci.yml runs it with a read-only token. protected-head-guard.yml runs it from the base branch under pull_request_target and closes the pull request with the remedy and the reason. test-check-promotion-source.sh covers both events, the close, and a failed close."
      - "just backmerge names an open backmerge/* pull request to dev and creates nothing. The branch name backmerge/master-<sha> makes a second run for the same master commit fail at branch creation."
      - "docs/ci.md and CLAUDE.md name just backmerge and the reason."
  - id: TASK-023-14
    title: "Harmonize the AI workflow guidance and record the tasking conventions"
    status: in_progress
    priority: p2
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-16T23:00:00Z
    branch: chore/harmonize-ai-worklflows
    blocked_by: []
    finding: "On 2026-10-16, /harmonize on dev 38dac3c2f with profile 63050a9 removed the YAML frontmatter of three task files, replaced local STE prose with template prose, wrote a relative link that does not resolve here, and raised the CLAUDE.md STE Check findings from 1 to 14. The task files were restored. CLAUDE.md is kept unrestored as a fixture."
    notes:
      - "top-level-gitlab-profile-02 took the tooling fix. The regression fixture is in that repository under docs/work-logs/harmonize-regressions-f1r3node-rust-2026-10-16/."
      - "2026-10-16: profile commit 7942385 fixes R1 to R5, R7 Slash Commands, and R8. A run on 38dac3c2f gave 0 errors and kept the frontmatter and the local STE prose. Commit 2d7152602 holds that run. The profile takes the two semicolon fixes upstream as a follow-up."
      - "2026-10-16: CLAUDE.md moves Key Principles and the claim steps into a Project Workflow section, adds Tasking Conventions, and records the value stream on the user story. AGENTS.md gains condensed Project Workflow, Cross-Repository References, and Development Modes sections."
      - "No guidance file links epic-task-structure.md or user-stories-standard.md, or states the repository conventions: TASK-NNN-N identifiers, task-level acceptance, and the notes, branch, pr_base_branch, pull_request, finding, and decision fields. No file defines where a value stream is recorded."
      - "Harmonize derives AGENTS.md only when the file is missing (process_agents_md in harmonize-markdown.sh, intended since bef5869). After the next run, update AGENTS.md by hand to match the new CLAUDE.md sections. The tooling owner takes a WARN or a new derivation to its maintainer as a follow-up."
    acceptance:
      - "A /harmonize run with the fixed tooling keeps the frontmatter, the local STE prose, and resolvable links, and adds no STE Check findings."
      - "CLAUDE.md and AGENTS.md link the epic, user story, and ToDos standards and state the repository tasking conventions. AGENTS.md also carries the sections that harmonize adds to CLAUDE.md."
      - "The guidance states where a value stream is recorded, after the maintainer chooses the user story, the epic, or both."
  - id: TASK-023-16
    title: "Finish the integration pin hotfix and preserve historical evidence"
    status: in_progress
    priority: p0
    claimed_by: codex-session-pr1009-followup
    claimed_at: 2026-11-13T01:21:41Z
    branch: hotfix/system-integration-log-window-pin-cbda724b0b240dec701f82ecc5837de22c59a7c1
    pr_base_branch: master
    pull_request: 1009
    decision: "The user approved the pin update, link-check fix, evidence refresh, and PR description update on this branch."
    notes:
      - "CI run 43350215944 exposed a pre-existing receipt-verifier cancellation test race. The test now waits for detached worker cleanup before asserting that no peer entries remain."
    acceptance:
      - "All three harness pins name system-integration 54f89b684fb64aa0357e23d266d734782f17cb62, which contains the PR #182 merge e155ed6d22466747a8fa73d3a2e8d0acf84e59bb."
      - "The immutable prior ledger retains its bytes and is excluded from current-path link checks. Current evidence links remain checked."
      - "Cleanup verification passes and renewed acceptance payloads are prepared without changing existing signatures."
      - "The PR description covers the consensus fix, pin update, validation, and remaining maintainer review."
  - id: TASK-023-15
    title: "Require explicit merge requests and protect workflow revision selection"
    status: in_progress
    priority: p2
    claimed_by: codex-session-manual-queue-ci-refs
    claimed_at: 2026-11-12T20:41:55Z
    branch: ci/add-checkbox-merge-use-yml-from-branch
    pr_base_branch: dev
    decision: "The user requested manual queue controls and tests of branch CI, with existing security and release policies preserved."
    acceptance:
      - "Human-managed pull requests require the queue checkbox or queue comment. The scheduled release back-merge retains automatic queueing."
      - "Focused tests preserve queue eligibility, required checks, reviews, merge methods, and temporary promotion and back-merge heads."
      - "Focused tests verify event revision checkouts, local reusable workflows, selected-branch dispatches, and trusted master-only promotion credentials."
      - "CI, Full OCI validation, soaks, and heartbeat tests use the exact candidate's integration pin. Credential-bearing launchers retain trusted control pins."
      - "Existing documentation explains the behavior and the remaining rollout steps."
  - id: TASK-023-5
    title: "Measure the disk admission failure rate after the fix"
    status: pending
    priority: p0
    claimed_by: null
    blocked_by: [TASK-023-1, TASK-023-8]
    acceptance:
      - "Over at least 100 CI runs after the merge, the disk admission step has 0 fixture failures, or each failure has a diagnosed cause."
---
```

**Current state:** TASK-023-1, -2, -3, and -8 are in review on fix/lint-flake-resolution. TASK-023-8 CbC evidence records wait for the CbC acceptance policy decision. TASK-023-4 and TASK-023-6 need their own branch. TASK-023-5 runs after the merge.

---

### EPIC-022: OCI CI Spend Alerting and Runner Cleanup

```yaml
---
epic_id: EPIC-022
title: "OCI CI Spend Alerting and Runner Cleanup"
status: in_progress
priority: p1
user_story: null
issues: []
blocked_by: []
created_at: 2026-10-07
updated_at: 2026-10-07
claimed_by: claude-session-dfac55a4
claimed_at: 2026-10-07T22:00:00Z
branch: ci/oci-spend-budget-reaper-control
pr_base_branch: dev
pr: 668
origin: "On 2026-10-07 the user asked why the OCI spend of this billing cycle is almost twice the spend of August. The October pace is about 4,090 USD for the month against 2,203 USD in August. All of the increase is ephemeral CI runner compute in the ci-runner compartment: 37.76 USD per day in August, 73.46 in September, 98.85 on October 1 to 7. The user chose three controls: a daily spend alert above 70 USD, a reaper outside the GitHub scheduler, and run-scoped VM cleanup when a launch is cancelled or fails."
execution_contract:
  base_branch: dev
  scope: "Add a daily tenancy spend alert, move the ephemeral runner reaper to an OCI Function on the OCI Resource Scheduler, and terminate the VMs of a heavy CI run when the run ends for any reason. The reaper stays as the backstop."
  git_policy: "Do not merge, push, or create a PR without separate user authorization. Commits require /quick-commit consent."
  oci_policy: "Creating or changing OCI resources (topics, functions, schedules, dynamic groups, policies) and sending subscription emails needs a separate user go-ahead for each deploy."
  language_policy: "Bash only for new scripts and handlers (repository rule)."
evidence:
  monthly_cost_usd: {2026-08: 2203.33, 2026-09: 3262.19, 2026-10-01_to_07: 922.71}
  ci_runner_compute_usd_per_day: {2026-08: 37.76, 2026-09: 73.46, 2026-10-01_to_07: 98.85}
  spike: "2026-09-29 to 2026-10-01: 924 USD of ci-runner compute in 3 days. On those days 42 to 72 VMs per day cost 2 USD or more each. Other days had 0 to 6 such VMs."
  reaper_cadence: "ci-runner-reaper.yml is scheduled every 30 minutes (48 runs per day). GitHub ran it 3 to 7 times per day from 2026-09-20 to 2026-10-07."
  reclaim_gap: "In a sample of 30 cancelled or failed CI runs from 2026-09-25 to 2026-10-07 whose launch job ran, the Reclaim Ephemeral Runners job did not exist in 18. The reclaim job finds VMs only through GitHub runner registrations, so it cannot see a VM that never registered."
  not_proven: "The cause of the long-lived VMs of 2026-09-29 to 2026-10-01 is not proven. Run 36820334083 had a failed launch and no reclaim job, but all six launches failed with LimitExceeded and created no VM. OCI does not return the terminated instances, so the VMs cannot be named."
  budgets: "OCI budgets reset only monthly and only send alerts. ci-runner-monthly (500 USD) was at 689.84 USD on 2026-10-07. Monthly-Tenancy-Budget (5,000 USD) forecast 4,073.71 USD, below its alert."
tasks:
  - id: TASK-022-1
    title: "Send an email when the tenancy spend of one UTC day is above 70 USD"
    status: in_progress
    review_requested_at: 2026-10-07
    review_type: human
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-07T21:00:00Z
    blocked_by: []
    files:
      - oci/spend-alert/handler.sh
      - oci/spend-alert/test-handler.sh
      - oci/spend-alert/Dockerfile
      - oci/spend-alert/README.md
      - scripts/oci/deploy-spend-alert.sh
    design: "An OCI Function in the f1r3node-ci-schedulers application runs at 14:00 UTC daily from the OCI Resource Scheduler. It sums the previous UTC day's tenancy cost from the Usage API and publishes to the ONS topic oci-daily-spend-alerts when the total is above THRESHOLD_USD (70). The topic subscribers are the recipients of the two monthly budget alert rules. The recipient list stays in OCI."
    acceptance:
      - "bash oci/spend-alert/test-handler.sh passes. It covers the UTC day window, above, at, and under the threshold, a custom threshold, and failure on missing data, a Usage API error, and a bad threshold. Done 2026-10-07."
      - "After deployment, a manual invoke returns alerted or under_threshold for the previous UTC day."
      - "Each budget alert recipient has a confirmed ONS subscription."
      - "The first scheduled run appears in the invoke log of the f1r3node-ci-schedulers application."
    notes: "At 70 USD the alert would have fired on 36 of the 67 days from 2026-08-01 to 2026-10-06 (median day 72 USD). The Usage API lags by hours, so the alert reports the previous day and does not stop resources."
  - id: TASK-022-2
    title: "Run the ephemeral runner reaper from an OCI Function on the OCI Resource Scheduler"
    status: in_progress
    review_requested_at: 2026-10-07
    review_type: human
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-07T23:30:00Z
    blocked_by: []
    files:
      - oci/runner-reaper/handler.sh
      - oci/runner-reaper/test-handler.sh
      - oci/runner-reaper/Dockerfile
      - oci/runner-reaper/README.md
      - scripts/oci/deploy-runner-reaper.sh
      - scripts/oci/lib/fn-deploy.sh
      - scripts/oci/test-fn-deploy.sh
      - .github/workflows/ci-runner-reaper.yml
    progress: "2026-10-07: handler, tests, and deploy script written and not deployed. The tests run the jq program of ci-runner-reaper.yml on the same instances as the handler and require the same result. A deliberate change of the 7-day cap in the workflow made the test fail. scripts/oci/lib/fn-deploy.sh now holds the upserts that deploy-spend-alert.sh and deploy-runner-reaper.sh share. scripts/oci/test-fn-deploy.sh runs both deploy scripts with stub oci and docker commands."
    design: "Port the reap rule of ci-runner-reaper.yml to a Bash handler in oci/runner-reaper/, deployed to the f1r3node-ci-schedulers application and invoked every 30 minutes. The rule stays the same: terminate RUNNING or STOPPED ci-eph-* instances in the ci-runner compartment that are older than MAX_AGE_HOURS (2), unless a valid soak-deadline-epoch tag is in the future. The GitHub workflow keeps workflow_dispatch and its schedule as a second, idempotent sweep."
    acceptance:
      - "Handler tests prove parity with the workflow filter: untagged old instance reaped, young instance kept, future soak deadline kept, expired deadline reaped, and Infinity, NaN, 1e309, unparseable, and more-than-7-day deadlines reaped."
      - "The handler never terminates an instance whose name does not start with ci-eph-, and it has a dry-run mode."
      - "The compartment OCID of the Function config equals the literal in ci-runner-reaper.yml. The deploy script reads it from that file and stops on a different OCI_COMPARTMENT_OCID. Done 2026-10-07 (scripts/oci/test-fn-deploy.sh)."
      - "IAM lets the Function manage instance-family only in the ci-runner compartment, the same grant as ci-runner-ephemeral-policy that the runners use to terminate themselves."
      - "The first deployment uses DRY_RUN=true, and its result matches a manual dry run of the GitHub workflow."
      - "Over 24 hours after deployment, the invoke log shows at least 44 of 48 scheduled sweeps."
  - id: TASK-022-3
    title: "Tag each heavy-pipeline runner VM with its GitHub run at launch"
    status: in_progress
    review_requested_at: 2026-10-07
    review_type: human
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-08T00:30:00Z
    blocked_by: []
    files:
      - .github/workflows/_integration-pipeline.yml
      - .github/scripts/test-ephemeral-run-tagging.sh
      - .github/workflows/ci.yml
    progress: "2026-10-08: the launch step passes RUNNER_NAMES_FILE, and the new step Tag launched VMs with this run (if: always()) tags each listed VM. The step accepts only names that match ^ci-eph-[A-Za-z0-9._-]+$, retries each VM 6 times at 10 s, and only warns when a VM stays untagged. test-ephemeral-run-tagging.sh extracts the step from the workflow and runs it against a stub oci CLI. A deliberate mutation that dropped the existing tags made the test fail. The Lint job of ci.yml now runs this test and the three EPIC-022 Function and deploy tests. All four pass in an ubuntu:24.04 container with mawk."
    design: "launch_ephemeral_runners passes RUNNER_NAMES_FILE to launch-runner.sh, which appends the name of each VM that OCI accepted. A step with if: always() in the same job tags each named instance with github-run-id and github-run-key (run id and attempt, the key that merge-recovery-soak.yml already uses), with the read-modify-write and retry of the soak self-tag step, also when some launches failed or the launch step was cancelled. The step stays inline because the launch job holds the OCI secrets and checks out only system-integration."
    acceptance:
      - "Every VM that a launch job creates carries github-run-id and github-run-key, including the created VMs of a partly failed launch."
      - "A VM created after a step was cancelled and before it was tagged is left to the reaper (accepted residual)."
      - "No change to the system-integration repository is necessary."
  - id: TASK-022-4
    title: "Terminate the VMs of a heavy CI run when the run ends for any reason"
    status: in_progress
    review_requested_at: 2026-10-07
    review_type: human
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-08T01:30:00Z
    blocked_by: [TASK-022-3]
    files:
      - .github/workflows/ci-runner-reclaim.yml
      - .github/workflows/_integration-pipeline.yml
      - .github/scripts/test-ci-runner-reclaim.sh
      - .github/scripts/check-workflow-invariants.sh
      - .github/workflows/ci.yml
    progress: "2026-10-08: ci-runner-reclaim.yml runs on workflow_run (CI and CI (fork PRs), completed). Its detect job uses only GITHUB_TOKEN and starts the oci-credentials job only when the run launch job ran. That job terminates live VMs whose name matches ^ci-eph-[A-Za-z0-9._-]+$ and whose github-run-id and github-run-key equal the completed run attempt. A workflow_dispatch input allows a manual run with dry_run. The in-run reclaim step now also finds VMs by tag, does not stop when no runner registered, and skips the VMs that its runner loop already terminated. Invariant 6 now covers the compartment literal of the new workflow. test-ci-runner-reclaim.sh runs the three steps against stub gh and oci commands. Deliberate removals of the attempt-key filter and of the handled-list skip each made the test fail. The Lint job runs the test. All EPIC-022 tests pass in ubuntu:24.04, and the invariants pass there with a UTF-8 locale."
    out_of_scope: "Full OCI Validation (oci-validation.yml) launches 22 VMs with its own launcher and does not tag them. The reaper still covers those VMs."
    review_followup: "2026-10-08 multi-agent review of PR #668 (comment 6047352001, 2 of 5 providers voted, 0 critical, 0 major). Decision of the user: fork pull requests use OCI only after approval. The detect job now starts the credential job only when Await Launch Approval succeeded and the launch job ran in that attempt, with anchored job names. The in-run reclaim no longer counts a failed termination twice. The tag step lists the compartment once per round, at most 6 list calls. fn-deploy.sh uses jq first() instead of head -1 under pipefail. Deliberate removals of the approval gate and of the name anchors each made test-ci-runner-reclaim.sh fail."
    design: "A new workflow on workflow_run (CI, completed) terminates the VMs tagged with the completed run id and deregisters their runners, for every conclusion. It does not check out code. It complements the in-run reclaim job, which also changes to find VMs by tag instead of only by GitHub registration."
    acceptance:
      - "A cancelled heavy run and a run with a failed launch leave no VM tagged with their run id 15 minutes after the run completes."
      - "A successful run terminates idle leftover runners, for example the second arm64 runner that waits up to 2 hours."
      - "The workflow never terminates an instance without both the ci-eph- name prefix and a matching github-run-id tag."
      - "The task records why the Reclaim job did not exist in 18 of 30 sampled runs, or records that the cause is not found. Recorded 2026-10-08: the cause is not found. The sampled run 36820334083 had a failed launch, skipped integration matrices that never expanded, and no Reclaim job. ci-runner-reclaim.yml does not depend on that job."
    notes: "workflow_run runs only from the default branch, so the new workflow is effective after master promotion."
  - id: TASK-022-5
    title: "Measure the effect one week after deployment"
    status: pending
    claimed_by: null
    blocked_by: [TASK-022-1, TASK-022-2, TASK-022-4]
    acceptance:
      - "Compare ci-runner compute per day, the count of VMs that cost 2 USD or more per day, and the alert count against 2026-10-01 to 07."
      - "Report the reaper sweep count per day and the count of instances that each sweep terminates."
---
```

**Current state:** TASK-022-1 code and tests are in PR #668 and not deployed. TASK-022-1 to TASK-022-4 code and tests are in PR #668. The two OCI Functions are not deployed, and ci-runner-reclaim.yml becomes active after master promotion. TASK-022-5 measures the effect one week after deployment.

---

### EPIC-027: Adaptive Execution Across Hardware Tiers (Issue #24 Close-Out)

```yaml
---
epic_id: EPIC-027
title: "Adaptive Execution Across Hardware Tiers (Issue #24 Close-Out)"
status: in_progress
priority: p0
user_story: US-012
issues: [24]
blocked_by: []
created_at: 2026-10-13
updated_at: 2026-10-13
design: docs/designs/adaptive-execution.md
claimed_by: claude-session-dfac55a4
claimed_at: 2026-10-13T15:00:00Z
branch: perf/issue-24-adaptive-execution
pr_base_branch: dev
closes: "issue #24 (the PR body uses 'Closes #24')"
related_epics:
  EPIC-021: "Issue #24 root-cause epic. It keeps its measurement and fix history. Its open tasks, TASK-021-13 first, are inputs to this epic."
  EPIC-025: "Pluggable State Machine Replication Boundary (design PR #627, decision D7). This epic adds a node service on its lifecycle layer."
  EPIC-014: "Test net. Its modular soak decision of 2026-10-11 lets each mechanism define its own soak profile."
related_issues: ["#624 (lifecycle runtime)", "#625 (Cordial Miners adapter)"]
related_prs: ["#651 (lifecycle runtime and F1r3fly CbC Casper adapter)", "#627 (replication boundary design)", "#695 (backlog-following non-leader admission cap)"]
origin: "On 2026-10-13 the user chose to close issue #24 with a design that relies on adaptive execution, continuous telemetry, and tiered degradation, so that shards run on hardware with different performance. Soak 37996403003 showed that all three high-phase failures ran on Docker, with about twice the left-out deploys and twice the selection age of subprocess shards."
decisions_2026_10_13:
  consensus_neutral: "The controller is a node service on ConsensusRuntime. Each mechanism declares its controls and signals in an adaptation descriptor. F1r3fly CbC Casper (cbc-casper) is the first binding. The RGB peer clique (peer-clique), Casanova (casanova), and Cordial Miners (cordial-miners) have provisions in design section 11 (design decision A1)."
  node_local_only: "No control changes block validity or replicated state (design decision A2)."
  tier_selection: "A startup hardware probe selects the tier profile, and a closed-loop controller with hysteresis adjusts inside it (design decision A3)."
  telemetry: "Local Prometheus metrics and structured records, tagged with tier, host class, and protocol, collected by soak and test net runs. Central opt-in aggregation goes to the Backlog (design decision A4)."
  close_gate: "The close-out gate depends on the mechanism. Each mechanism supplies a soak profile. The cbc-casper profile closes issue #24 (design decision A5)."
  sequencing: "Design now against D7. Implementation tasks wait for PR #651 to merge into dev (design decision A7)."
  ethereum_practices: "The node adopts two node-local practices from Ethereum: published hardware targets for each tier, and a probe warning when the host is below a target. Neither practice enforces a minimum (design decision A8, design section 16). Timeliness rewards stay open as design question Q7."
execution_contract:
  design_policy: "No code change before the maintainer approves docs/designs/adaptive-execution.md (TASK-027-1)."
  cbc_policy: "Register the pending claim for invariants I1 to I6 before the controller code (TASK-027-4)."
  git_policy: "Commits require /quick-commit consent. The user runs push, merge, and PR operations."
tasks:
  - id: TASK-027-1
    title: "Write and approve the adaptive execution design"
    status: in_progress
    review_requested_at: 2026-10-13
    review_type: human
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-13T15:00:00Z
    blocked_by: []
    acceptance:
      - "docs/designs/adaptive-execution.md records decisions A1 to A8, the issue #24 evidence, the controller rules, the degradation levels, the invariants I1 to I6, the F1r3fly CbC Casper binding, the provisions for the RGB peer clique, Casanova, and Cordial Miners, and the soak profile for each mechanism, and the comparison with Ethereum with cited sources (section 16)."
      - "The design uses the names of the D7 boundary layers and states which names change when PR #651 merges."
      - "The architects ratify the parts listed in design section 2.1, or the review comments are resolved. Design section 19 gives the task that each open question blocks and a recommended answer."
      - "The new terms of design section 20 are in docs/Glossary.md."
  - id: TASK-027-2
    title: "Add the adaptive telemetry signals and records with no behavior change"
    status: pending
    blocked_by: [TASK-027-1, "PR #651 merged into dev"]
    acceptance:
      - "The node exports the signals of design section 9.1 with the prefix adaptive_ and the labels tier, host_class, and protocol."
      - "The cbc-casper adapter exports the signals of design section 10.2."
      - "A soak run collects the records in its artifacts, and the records contain no keys, addresses, deploy contents, or host names."
      - "A comparison run shows no change in the soak results."
  - id: TASK-027-3
    title: "Add the hardware probe and the tier profiles"
    status: pending
    blocked_by: [TASK-027-2]
    acceptance:
      - "The probe reads the CPU cores, the cgroup memory limit, the disk write latency, and the host class at startup."
      - "tier = auto selects a profile from the probe. A named tier selects that profile, and the node records the choice. The probe runs in both cases."
      - "An operator override can narrow a bound and cannot widen it. A test proves both cases."
      - "The probe compares the host with the published targets of design section 14.3: the named tier, or the Constrained targets when tier = auto."
      - "Below a target, the node writes a warning record that names each value below its target and sets the gauge adaptive_probe_below_target to 1. The node still starts. A test proves both the warning and the normal start."
  - id: TASK-027-4
    title: "Add the adaptive controller and the degradation levels"
    status: pending
    blocked_by: [TASK-027-3]
    acceptance:
      - "A pending CbC claim states invariants I1 to I6 before the controller code."
      - "Unit tests drive the controller as a function of signal windows and a tier profile, with time as the only boundary."
      - "The tests prove one step for each action, the N and M interval rules, the cooldown, the bounds, and no step up without data."
      - "Levels L1 to L3 follow design section 8. A full intake queue returns a typed retryable overload error."
      - "A mixed-tier test shows that validators with different control values reach the same finalized state."
      - "A test with a required duty that has a declared deadline shows that no degradation level delays the duty past the deadline (I6)."
  - id: TASK-027-5
    title: "Bind the F1r3fly CbC Casper admission controls to the controller"
    status: pending
    blocked_by: [TASK-027-4]
    acceptance:
      - "The non-leader fallback cap and the fresh-deploy escalation delays in block_creator.rs come from the controller inside the tier profile bounds."
      - "The PR #695 backlog rule stays, and its bound comes from the profile."
      - "Block validation does not read any controlled value."
      - "A local high-phase run shows a lower deploy age at selection than the fixed cap of 8."
  - id: TASK-027-6
    title: "Fix the sustained-phase wait from inclusion to finality"
    status: pending
    blocked_by: [TASK-021-13, TASK-027-2]
    acceptance:
      - "The TASK-021-13 attribution names the stage that causes the wait, with the evidence on issue #24."
      - "The fix or the new control for that stage has a test that fails before the change."
      - "Design open question Q1 is closed in the design document."
  - id: TASK-027-7
    title: "Add the constrained tier CI run, the cbc-casper soak profile, and the first published tier targets"
    status: pending
    blocked_by: [TASK-027-5]
    acceptance:
      - "A CI job runs a node under cgroup CPU and memory limits and checks the degradation level and the absence of out-of-memory stops."
      - "The cbc-casper soak profile states the gates of design section 14.1 and reports them separately for each host class."
      - "Each tier has a baseline for deploys per second, inclusion p95, and finalization p95."
      - "The operator documentation publishes the cbc-casper target for each tier, with the fields of design section 14.3. Each value names the release and the soak run that set it."
      - "The targets are recommendations. No node refuses to start below a target."
  - id: TASK-027-8
    title: "Run the close-out soak and report on issue #24"
    status: pending
    blocked_by: [TASK-027-6, TASK-027-7]
    acceptance:
      - "The cbc-casper soak profile passes: at most 5 test_load failures in 100 sessions on the Docker host class, on the subprocess host class, and on the constrained tier."
      - "No run shows an out-of-memory stop, a watchdog stop, or a guardian stop."
      - "The controller records show at least one step down and one step up in a high phase."
      - "An issue #24 comment reports the result, and the PR that merges this branch closes issue #24."
  - id: TASK-027-9
    title: "Add the adaptation provisions for the RGB peer clique, Casanova, and Cordial Miners"
    status: pending
    blocked_by: [TASK-027-4, "the adapter of each mechanism (Cordial Miners: issue #625)"]
    notes:
      - "This task does not block the close-out of issue #24. Each mechanism completes its part when its adapter lands."
    acceptance:
      - "Each adapter declares its controls, signals, required duties, and protocol deadlines in an AdaptationDescriptor, following design section 11.2."
      - "Each adapter supplies default tier profiles and a soak profile with the gate shape of design section 14.1."
      - "Each binding shows invariants I1 to I6 for its own controls."
      - "The controller has no mechanism-specific code."
---
```

---

### EPIC-021: Issue #24 Replay Throughput Root Cause Under the CbC Harness

```yaml
---
epic_id: EPIC-021
title: "Issue #24 Replay Throughput Root Cause Under the CbC Harness"
status: in_progress
priority: p0
user_story: null
issues: [24]
closed_out_by: "EPIC-027 (2026-10-13). This epic keeps its measurement and fix history. Its open tasks, TASK-021-13 first, are inputs to EPIC-027. Since 2026-10-16 it also holds the stall-loop Track A plan (TASK-021-16 to TASK-021-23, adaptive-execution.md section 10.4)."
blocked_by: []
created_at: 2026-10-03
updated_at: 2026-10-06
claimed_by: claude-session-aa467dea
claimed_at: 2026-10-03T21:10:00Z
branch: fix/issue-24
follow_on_branch: "fix/issue-24-root-cause-fix (draft PR #620). Since 2026-10-05 its base is chore/finish-TASK-020-4-log-growth (PR #622), so that one soak tests both PRs. The Slashing suite and the heavy CI suite do not run on PR #620 until PR #622 merges and the base returns to dev."
pr_base_branch: dev
origin: "The weekend-60h soak 37090117438 on master fce422a7d stopped after about 8 hours. Eight passive iterations failed first, then the disk guardian stopped all nodes in iteration 26 at 3,683 MB free against a 4,096 MB floor. The verdict was regress, with finalization p95 50.7 s against a baseline of 40.9 s plus 20 percent. Issue #24 records the same sustained-phase finalization failure since 2026-09."
execution_contract:
  base_branch: fix/issue-24
  base_revision: f93b72699565e45097b37a99b0413cef16bacd00
  scope: "Find the root cause of the issue #24 sustained-phase finalization failure with the soak harness of EPIC-017, the stage metrics of PR #441, and a new pending CbC claim. Separate the host disk breach, the passive iteration failures, and the finalization lag before any fix."
  git_policy: "Do not merge, push, or create a PR without separate user authorization. Commits require /quick-commit consent."
  cbc_policy: "Register the new claim as pending before any code change. The claims audit of CLAIM-CASPER-SOAK-001 to -008 requires exactly those eight claims, so the new claim uses its own identifier, specification, and verification plan outside formal/tlaplus/casper_soak/verification-plan.jsonc."
  pr_policy: "The branch starts from master f93b72699. Its PR targets dev after PR #569 brings master into dev, or after the branch merges dev."
evidence:
  failed_run: 37090117438
  new_run: 37153082817
  new_run_target: f93b72699565e45097b37a99b0413cef16bacd00
  issue_comments: ["2026-09-16 nightly soak evidence for 2026-09-12 to 2026-09-15", "2026-09-25 submit-to-finalization breakdown on dev 6d6d4fed6"]
  baseline_run: "37224478325 on master 95be0d450, cancelled by the user on 2026-10-05 in segment 3. Segment 2 had 19 failures in 91 iterations, all test_load 'N deploy(s) not finalized within 45s'."
  fix_run: "37343966570, daily-24h, dispatched on 2026-10-05 for fix/issue-24-root-cause-fix at 0a0713663 (dev b5cbb51d1, PR #622 at 82fe22a0a, and PR #620)."
tasks:
  - id: TASK-021-1
    title: "Attribute the failure of soak 37090117438 with the existing evidence"
    status: in_progress
    claimed_by: claude-session-aa467dea
    claimed_at: 2026-10-03T21:10:00Z
    blocked_by: []
    acceptance:
      - "The analysis separates three causes: the disk guardian breach, the eight passive iteration failures, and the finalization p95 regression."
      - "Each cause has a first-failure time, the failed assertion or guardian rule, and the artifact path that shows it."
      - "The analysis compares the failure with the issue #24 evidence of 2026-09-12 to 2026-09-15 and the 2026-09-25 stage breakdown, and states what matches and what is new."
      - "The analysis states which questions need the stage metrics of run 37153082817, because master fce422a7d did not have them."
  - id: TASK-021-2
    title: "Register a pending claim for replay latency and finalization lag under sustained load"
    status: pending
    claimed_by: null
    blocked_by: [TASK-021-1]
    acceptance:
      - "A new specification, for example docs/claims/casper-replay-throughput.md, registers CLAIM-REPLAY-THROUGHPUT-001 with status pending before any code change."
      - "The claim names its observables in terms of the stage metrics of PR #441: block replay runtime lock wait, execute, and save-mergeable time, history checkpoint stages, and repeat-deploy stages."
      - "The claim states a bound on per-block replay latency and on finalization lag in the sustained phase, with the workload, topology, and window of the bound."
      - "The claims audit of CLAIM-CASPER-SOAK-001 to -008 still passes with exit 0."
  - id: TASK-021-3
    title: "Add a replay-throughput soak profile with a bounded model and executable bindings"
    status: pending
    claimed_by: null
    blocked_by: [TASK-021-2]
    acceptance:
      - "A bounded TLA+ model of the replay pipeline has one clean configuration and negative controls that violate the claim invariants as intended."
      - "Executable bindings check the claim against the ISSUE24_METRICS records of a soak run, with fixtures for a passing run and for each violation."
      - "A check script and a hosted workflow follow the pattern of the existing profiles, with the pinned TLA+ tools."
      - "The profile records refutation bounded-safety-pass and binding passed before maintainer review."
  - id: TASK-021-4
    title: "Attribute finalization lag by replay stage with soak 37153082817"
    status: pending
    claimed_by: null
    blocked_by: [TASK-021-1]
    acceptance:
      - "The analysis gives the per-stage share of block replay time in each phase, from the stage metrics of run 37153082817."
      - "The analysis states whether the host disk headroom stayed above the guardian floor with the node log caps of PR #451, and reports the lowest free value."
      - "The profile of TASK-021-3 evaluates the run, and its verdict is recorded on issue #24."
  - id: TASK-021-5
    title: "Propose the root-cause fix and verify it with the profile"
    status: pending
    claimed_by: null
    blocked_by: [TASK-021-3, TASK-021-4, TASK-021-8]
    fix_decision_2026_10_06: "The one-transaction checkpoint commit of TASK-021-10 is contention reduction, not the issue #24 fix. The full run of soak 37343966570 (issue #24 comment 6016872961) shows no per-node stage that separates failing iterations from passing ones: root commit about 1.2 ms (AUC 0.60, the area under the receiver operating characteristic curve), roots lock wait AUC 0.57. The open cause is the finality round length and the blocks that wait for missing parents. The soak does not measure these yet."
    candidate_fix: "0ef0966c6 on fix/issue-24-root-cause-fix (PR #620): reset() validates the root with a read and no longer writes current-root, the roots lock is released before the history lock, and record_root writes in one LMDB transaction. 2cd9790f9 removes the unused validate_and_set_current_root path. The code review of 2026-10-05 found no correctness defect. After a restart, history opens at the last checkpointed root, not at the last reset root. Soak 37343966570 tests the candidate. The acceptance items still apply: the maintainer chooses the fix, and the TASK-021-8 findings do not yet show that the roots lock is the root cause."
    acceptance:
      - "A written root cause names the stage, the mechanism, and the evidence that excludes the other causes."
      - "The maintainer chooses the fix before implementation."
      - "The fix passes the replay-throughput profile and a soak run, and the maintainer accepts CLAIM-REPLAY-THROUGHPUT-001."
      - "A new branch off dev carries the claim, the profile, the fix, and the cited evidence. PR #580 merges first with TASK-021-6 and the EPIC-021 plan only (decision of 2026-10-04)."
  - id: TASK-021-6
    title: "Stop the soak failure-evidence copy from duplicating earlier harness sessions"
    status: complete
    claimed_by: claude-session-aa467dea
    claimed_at: 2026-10-04T03:20:00Z
    completed_at: 2026-10-04
    resolution: "Fix 602d63c7b. Review package casper-soak-driver-evidence-scope-20261004-01 at 384b5fb08. jltatbeach accepted it in PR #580 comment 5979020312. The acceptance package casper-soak-driver-evidence-scope-acceptance-20261004-01 and the two ledger records carry the new digests. The PR #580 review fixes in 345a99a23 have review package -02 at 3d384bc9e, accepted in comment 5980616375, with acceptance package casper-soak-driver-evidence-scope-acceptance-20261004-02."
    blocked_by: []
    origin: "Soak 37153082817 on master f93b72699 stopped after about 3 hours at the disk hygiene band with 8,047 MB free. The failure-evidence copy in scripts/run-merge-recovery-soak.sh copied every earlier harness session into each failed iteration, so iteration N archived N sessions. The copies were 13.6 GB of the 15 GB output, and the harness log-archive root grew about 200 MB for each iteration."
    files:
      - scripts/run-merge-recovery-soak.sh
      - scripts/bench/test-run-merge-recovery-soak.sh
    cbc_policy: "scripts/run-merge-recovery-soak.sh is a cbc=mandatory discharged artifact of CLAIM-CASPER-SOAK-001 and is listed in docs/claims/soak-disk-protection.md. The change needs a new evidence package and a maintainer re-acceptance before check-casper-claims passes again."
    acceptance:
      - "The failure-evidence copy takes only files newer than the iteration's .started marker, like every other reader of the harness roots."
      - "Each completed iteration resets the harness data and log-archive roots after its metrics, evidence, and breach checks."
      - "A driver test scenario with two failed iterations proves that the second iteration's evidence and the harness root do not keep the first session."
      - "The driver test suite passes on Linux, and the maintainer accepts the new evidence for CLAIM-CASPER-SOAK-001."
  - id: TASK-021-7
    title: "Split scripts/run-merge-recovery-soak.sh into sourced modules with identical behavior"
    status: pending
    claimed_by: null
    blocked_by: [TASK-021-6]
    branch: refactor/soak-driver-modules
    pr_policy: "A separate branch and PR after TASK-021-6 lands. Do not combine the refactor with a behavior change."
    origin: "On 2026-10-04 the user asked to make the 2,084-line soak driver smaller and more maintainable, as a change separate from the disk fix."
    acceptance:
      - "The driver keeps the iteration loop and the orchestration. Host and disk protection, evidence and archives, metric extraction and summaries, and the benchmark segment move to sourced modules."
      - "The existing driver test suite passes without changes to its assertions."
      - "The new module files are registered as artifacts of CLAIM-CASPER-SOAK-001 and of the soak disk protection claim, and the maintainer accepts the new evidence."
      - "A later epic decides which parts move into the Rust casper-soak runtime."
  - id: TASK-021-8
    title: "Measure history repository lock hold times by call site"
    status: in_progress
    claimed_by: null
    blocked_by: []
    implementation_status: "Implemented in 05c78088e on fix/issue-24-root-cause-fix. The call-site counters are in the ISSUE24_METRICS records through scripts/bench/extend-issue24-metrics.sh. Acceptance items 3 and 4 wait for soak 37343966570."
    findings_2026_10_05:
      source: "Baseline soak 37224478325 (master 95be0d450, without the call-site counters): 98 test_load sessions, 76 passed and 22 failed. The analysis used the aggregate lock counters of master in the ISSUE24_METRICS records of validators 1 to 3."
      results:
        - "The unfinalized deploys are in the sustained phase (482 deploys in 17 sessions) and in the high phase (26 deploys in 8 sessions). The failures spread evenly over the run."
        - "The failures are a latency tail, not a discrete stall. In the sustained phase the finalization p95 median is 46.9 s for passing sessions and 58.7 s for failing sessions, against the 45 s gate. The LFB rate median is 20.6 blocks per minute for passing sessions and 17.9 for failing sessions."
        - "The roots lock wait is high in every sustained phase: a median of 7.1 s for passing and 9.1 s for failing sessions, for each validator, over about 2,900 calls. Other phases stay below 15 ms."
        - "No validator metric separates failing from passing sessions well. The AUC is 0.62 for the roots lock wait, 0.67 for the checkpoint time, 0.66 for the replay runtime lock wait, and at most 0.70 for any metric."
        - "test_load judges finalization on validator1 only. The boot and readonly nodes lag the validators by 12 to 20 blocks at drain and use about three times the memory of a validator, but the harness collects no ISSUE24_METRICS records for them."
      interpretation: "The roots lock contention is a constant cost of the sustained phase, not the trigger of a failure. The reset fix can still move the latency tail below the gate if the lock is on the critical path."
      baseline_metric_auc: "Sustained phase, validators 1 to 3, mean of the three. AUC is the probability that a failing session has the higher value. Roots lock wait 0.62, roots lock calls 0.61, current-history lock wait 0.62, checkpoint roots lock wait mean 0.57, checkpoint time mean 0.65, root commit time 0.59, replay reset time 0.53, replay runtime lock wait 0.65, replay user deploys time 0.64, apply trie actions time 0.61, blocks replayed 0.62. Test side: inclusion p95 0.70, finalization p95 0.69, LFB rate 0.31."
    soak_decision_metrics:
      run: "37343966570. Compare the sustained phase with baseline run 37224478325. Medians are for passing and failing sessions, for each validator unless stated."
      metrics:
        - role: outcome
          measure: "test_load failure rate (sessions summary: 'N deploy(s) not finalized within 45s')"
          baseline: "22 of 98 sessions (22 percent)"
          expected_if_root_cause: "At most 5 failures in about 100 sessions"
          reasoning: "This is the gate of issue #24. At the baseline rate, 100 sessions give about 22 failures, so 5 or fewer is a real change and not chance."
        - role: outcome
          measure: "Sustained finalization p95 (log line 'Phase sustained: ... finalization p95')"
          baseline: "Median 46.9 s for passing and 58.7 s for failing sessions, gate 45 s"
          expected_if_root_cause: "The median of all sessions falls clearly below 45 s"
          reasoning: "The failures are the tail of this distribution. The gate is marginal, so the pass count alone can change by chance. The distribution shows a real shift."
        - role: outcome
          measure: "Sustained LFB rate in blocks per minute (same log line)"
          baseline: "Median 20.6 for passing and 17.9 for failing sessions"
          expected_if_root_cause: "Higher than the baseline median"
          reasoning: "The rate measures finalization throughput directly. Slow sessions finalize fewer blocks per minute."
        - role: mechanism
          measure: "history_repository_roots_repository_lock_wait_ns (aggregate, present in both runs)"
          baseline: "7.1 s for passing and 9.1 s for failing sessions, over about 2,900 calls"
          expected_if_root_cause: "Close to 0, below 0.1 s"
          reasoning: "This shows whether the fix removed the contention. The local probe reduced the checkpoint roots wait from 295 ms to 0.19 ms."
        - role: mechanism
          measure: "history_repository_roots_repository_reset_hold_ns divided by _reset_calls, and _checkpoint_wait_ns"
          baseline: "Not measured in the baseline. The local probe gave 4.5 ms of hold time for each reset before the fix."
          expected_if_root_cause: "A few microseconds of hold time for each reset, and a checkpoint wait close to 0"
          reasoning: "These call-site counters answer TASK-021-8 acceptance items 3 and 4. They show which call site held the lock."
        - role: mechanism
          measure: "history_roots_store_writes against _record_root_calls plus _checkpoint_calls"
          baseline: "Not measured. Before the fix, each reset also wrote current-root."
          expected_if_root_cause: "Writes equal record_root calls plus checkpoint calls, with no writes from reset"
          reasoning: "This proves that reset makes no durable write. The roots and history stores share one LMDB environment with a single writer."
        - role: next_candidate
          measure: "history_checkpoint_time mean"
          baseline: "79 ms for passing and 116 ms for failing sessions, AUC 0.65"
          expected_if_root_cause: "Lower, because reset no longer competes for the LMDB writer"
          reasoning: "This is the next suspect if the outcome does not change. It is the strongest node-side separator in the baseline."
        - role: next_candidate
          measure: "block_replay_runtime_lock_wait_time mean"
          baseline: "140 ms for passing and 215 ms for failing sessions, AUC 0.65"
          expected_if_root_cause: "Lower or unchanged"
          reasoning: "The runtime lock serializes replay. If this stays high while the roots wait falls, replay serialization is the next cause to examine."
        - role: control
          measure: "history_repository_current_history_lock_wait_ns (aggregate)"
          baseline: "12 ms for passing and 13 ms for failing sessions"
          expected_if_root_cause: "About the same"
          reasoning: "The fix does not change this lock. A large change points to a different effect or a different workload."
        - role: control
          measure: "Blocks replayed (block_replay_phase_reset_time samples) and roots lock calls"
          baseline: "233 and 238 blocks, about 2,900 calls"
          expected_if_root_cause: "Within 10 percent of the baseline"
          reasoning: "The comparison is valid only for the same workload. A lighter workload can pass without any fix."
      decision_rules:
        - "Root cause confirmed: the roots lock wait falls close to 0, the controls stay within 10 percent, and the failure rate and the sustained finalization p95 both fall as expected."
        - "Mechanism works but is not on the critical path: the roots lock wait falls close to 0, but the finalization p95 and the LFB rate stay inside the baseline spread. Examine the checkpoint time and the replay runtime lock wait next."
        - "Fix not effective: the roots lock wait does not fall. Use the call-site counters to find the call site that holds the lock."
      confounders:
        - "The soak runs dev at b5cbb51d1, not master 95be0d450. dev adds the rholang file I/O handlers of PRs #613 to #617, which deploys of test_load do not use."
        - "The soak includes the PR #622 log guardian. It runs on the host and adds a Docker probe every 15 seconds, but no node code."
        - "The harness collects no ISSUE24_METRICS records for the boot and readonly nodes, so their lag stays unexplained."
        - "PR #523 (issue-468) merged to dev at 6ae47b00c on 2026-10-05, after soak 37343966570 started. It prevents in-flight marker leaks in the block processor and evicts stale markers. A leaked marker can hold a block back from processing, so this change can affect finalization latency by itself. Soak 37343966570 tests b5cbb51d1 and does not include it. A soak of fix/issue-24-root-cause-fix at f66861983 or later includes it."
        - "PR #480 (issue-18) merged to dev at 8940ca90d on 2026-10-05 (23:51Z). It excludes silent bonded validators from the clique oracle finality weight and the synchrony weight (casper/src/rust/safety/clique_oracle.rs, synchrony_constraint_checker.rs). This changes the finality rule that test_load measures, so it can change the finalization latency and the failure rate by itself. Every dev soak from 1c787b752 includes it."
        - "Rule for the next soak: compare it with this soak only for the metrics that PR #523 and PR #480 cannot change. These are the roots and checkpoint lock counters and the checkpoint time. Read the failure rate and the finalization p95 as the combined effect of all changes in the tested SHA."
    origin: "In soak 37153082817, history_repository_roots_repository_lock_wait_ns reached 2 to 21 seconds for each validator in test_deploy_throughput_and_finalization, and no other test exceeded 1 second. The checkpoint's own roots lock wait stayed near zero. The metrics record wait times only, so they cannot show which call site holds the lock. The candidate cause is reset() in rspace++/src/rspace/history/history_repository_impl.rs, which holds the roots lock while it waits for the current-history lock."
    files:
      - rspace++/src/rspace/history/history_repository_impl.rs
      - rspace++/src/rspace/metrics_constants.rs
      - scripts/bench/extend-issue24-metrics.py
    acceptance:
      - "The roots-repository and current-history locks record hold time and wait time with a call-site label: checkpoint commit, reset, record_root, contains_root, and the history readers."
      - "The new metrics appear in the ISSUE24_METRICS records, and the metrics extension test covers them."
      - "A soak run or a local throughput run attributes the roots lock wait to the call sites that hold the lock, and the result is recorded on issue #24."
      - "The analysis confirms or rejects the nested-lock hypothesis in reset() before TASK-021-5 proposes a fix."
  - id: TASK-021-9
    title: "Gate master on a SHA-bound soak verdict check"
    status: pending
    claimed_by: null
    blocked_by: [TASK-021-5]
    origin: "On 2026-10-04 the masterProtect ruleset required deployments to casper-campaign, ephemeral-launch, and protected-branch-image-publish. A deployment proves that a job started, not that a verdict passed. casper-campaign is created by the campaign launch job and allows only formal/soak-casper-consensus, and ephemeral-launch is created only by the gated fork path, so no promotion PR could satisfy them. The user wants merges to master to accept only soaked and verified artifacts after the issue #24 root-cause fix lands."
    files:
      - .github/workflows/merge-recovery-soak.yml
      - docs/release-process.md
      - docs/claims/casper-campaign-execution.md
    acceptance:
      - "The soak workflow publishes a check run, for example 'Soak verdict (campaign-stability-60h)', on the tested SHA only after the full soak passes, including the issue #24 finalization claims and a clean disk guardian."
      - "masterProtect requires that check from the GitHub Actions integration, and requires Integration Tests (amd64) and (arm64)."
      - "The promotion PR runs the heavy pipeline, or the gate reads the dev push run of the same SHA, so a summary check that passed without running does not satisfy the gate."
      - "masterProtect keeps protected-branch-image-publish and drops casper-campaign and ephemeral-launch from required deployments."
      - "The release process documents that a promotion PR carries the exact soaked SHA, and that a later dev commit voids the verdict."
      - "The changed workflow and claim artifacts have a review package and maintainer acceptance under their claims."
  - id: TASK-021-10
    title: "Write the checkpoint nodes and root in one LMDB transaction (contention reduction)"
    status: in_progress
    review_requested_at: 2026-10-07
    review_type: human
    priority: p0
    claimed_by: null
    blocked_by: []
    branch: fix/issue-24-deepening-resolution
    pr: 653
    merged: "PR #653 merged to dev on 2026-10-07 (31b228604) and reached master through PR #632 (e6564599c). The merge did not wait for the soak comparison or for CLAIM-RSPACE-002."
    post_merge_obligations:
      - "Compare a soak of master e6564599c or later with the dev soak 37469364217. The soak must show lower root commit and roots lock times and a sustained finalization p95 that is not worse."
      - "TASK-021-11 registers and discharges CLAIM-RSPACE-002."
    pr_base_branch: dev
    discovered_in: docs/discoveries/architecture-review-2026-10-06T114619Z.md
    design: docs/casper/design/history-checkpoint-commit.md
    glossary_terms:
      - docs/Glossary.md#finalization-latency-p95
    dependency_category: local-substitutable
    tdd_plan: docs/tdd-plans/history-checkpoint-commit-2026-10-06.md
    decision: "On 2026-10-06 the user chose the one-transaction write (F2) over F1 as contention reduction, not as the issue #24 fix. Maintainer approval is pending. rspace-history and rspace-roots share the LMDB environment rspace/history, so each checkpoint takes the single writer lock twice and fsyncs twice. The root commit also holds the global roots mutex. F1 alone would move the wait to the LMDB writer lock. F2 writes the nodes and the root in one transaction, outside the roots mutex."
    plan:
      step_1: "Checkpoint writer for the most common caller: History::stage, RadixTreeImpl::take_pending_writes, CheckpointWriter with KvCheckpointWriter over batched_put, roots_store::root_record_kvs. do_checkpoint stages under the current-history mutex and writes after it releases the mutex. No trait signature changes for callers in casper or rspace."
      step_2: "Deferred until the soak of step 1 shows a measurable gain. One CheckpointCommit module (open, commit, contains_root) replaces RootRepository. The global roots mutex is deleted, and the collision check moves into the write transaction. A separate PR after step 1 has soak evidence."
    rejected:
      - "C2, an immutable History for issue #24: in production, checkpoints run on spawned repositories with their own mutex, so readers never wait for a checkpoint fsync. See the design record, section 3."
      - "The flexible StateCommit interface with sync policies: three variants have no caller, and group commit weakens the durability of finalized state."
    files:
      - rspace++/src/rspace/history/history_repository_impl.rs
      - rspace++/src/rspace/history/history.rs
      - rspace++/src/rspace/history/instances/radix_history.rs
      - rspace++/src/rspace/history/radix_tree.rs
      - rspace++/src/rspace/history/roots_store.rs
      - rspace++/src/rspace/history/root_repository.rs
      - rspace++/src/rspace/history/history_repository.rs
      - rspace++/tests/history/roots_lock_contention_tests.rs
    hygiene_note: "2026-10-16 hygiene: PR #653 merged. Open: the post-merge soak comparison and CLAIM-RSPACE-002 (TASK-021-11)."
    acceptance:
      - "A checkpoint advances the last_txn_id of the rspace/history LMDB environment by exactly 1, in a real-LMDB test through the history repository interface."
      - "A checkpoint with actions makes exactly one CheckpointWriter write, an empty checkpoint makes none, and the written root equals the root of the new history, in tests through the repository interface with a recording adapter."
      - "No CheckpointWriter write occurs while the roots mutex is held, asserted on one thread without timing."
      - "A failing CheckpointWriter leaves the history store and current-root unchanged."
      - "A key with a different stored value still fails with the collision error, and a key with an equal stored value is still skipped."
      - "A process call with cache_r bounded to one entry completes without a missing-node error, which confirms or rejects the eviction defect in the design record."
      - "Mocks sit only at the CheckpointWriter seam. No internal collaborator of the history repository is mocked."
      - "The ignored roots_lock_contention_probe and its helpers are deleted. The remaining LMDB shape tests use the last_txn_id difference."
      - "A soak of this branch, compared with a soak of dev after PR #622 and PR #620 merge, shows lower root commit and roots lock times and a sustained finalization p95 that is not worse."
  - id: TASK-021-11
    title: "Apply the CbC method to the checkpoint commit of TASK-021-10"
    status: pending
    priority: p0
    claimed_by: null
    blocked_by: []
    branch: fix/issue-24-deepening-resolution
    pr: 653
    origin: "On 2026-10-06 the user asked for a /cbc task for the checkpoint commit enhancements. The EPIC-021 cbc_policy requires a pending claim before any code change. The step-1 code of TASK-021-10 (74ab85dd2) was written without a claim. PR #653 merged on 2026-10-07 before the claim existed, so this task closes that gap after the merge."
    method: "/cbc identify, then /cbc verify, then /cbc discharge. Follow the pattern of CLAIM-FINALITY-001 (docs/claims/settled-effect-probe-equivalence.md): specification first, a mechanized model, and a property test against the previous code path as the oracle."
    files:
      - docs/claims/rspace-history-checkpoint-commit.md
      - rspace++/src/rspace/history/checkpoint_writer.rs
      - rspace++/src/rspace/history/history_repository_impl.rs
      - rspace++/src/rspace/history/instances/radix_history.rs
      - rspace++/src/rspace/history/radix_tree.rs
      - rspace++/src/rspace/history/roots_store.rs
      - shared/src/rust/store/lmdb_key_value_store.rs
    acceptance:
      - "/cbc identify classifies each step-1 artifact. Each one is cbc=mandatory, or a maintainer decision records why it stays untagged."
      - "docs/claims/rspace-history-checkpoint-commit.md registers CLAIM-RSPACE-002 with status pending before any further code change."
      - "The claim states four properties. Atomicity: a recorded root always has all of its nodes in the history store. State equivalence: for every action list, stage and write produce the same root and the same store contents as the previous process and record_root path. Collision: a stored node with a different value fails the checkpoint and records no root. Write shape: one checkpoint with actions makes one write transaction on the history environment."
      - "A bounded model checks atomicity over every crash point of the write sequence, both for one shared environment and for the fallback with separate stores. A negative control shows that root-before-nodes ordering violates atomicity."
      - "A property test checks state equivalence on random action batches, with the previous process and record_root path as the oracle. The state root is consensus data, so any difference fails the test."
      - "/cbc verify writes an evidence record for CLAIM-RSPACE-002, and /cbc discharge passes for the step-1 diff. The claims audit of CLAIM-CASPER-SOAK-001 to -008 still exits 0."
      - "The maintainer accepts the evidence. PR #653 is merged, so this acceptance is a post-merge obligation."
  - id: TASK-021-12
    title: "Release parked blocks without queue, scan, and stale-link delays (issue #24)"
    status: in_progress
    review_requested_at: 2026-10-07
    review_type: human
    priority: p0
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-07T00:40:00Z
    blocked_by: []
    branch: fix/issue-24-deepening-resolution
    pr: 653
    tdd_plan: docs/tdd-plans/issue-24-parked-block-release-2026-10-07.md
    merged: "PR #653 merged to dev on 2026-10-07 (31b228604) and reached master through PR #632 (e6564599c). All plan behaviors B1 to B11 are done."
    evidence:
      - "Soak 37579803394 on master e6564599c failed in the integration preflight: test_load had 7 deploys not finalized within 45s in the high phase, with inclusion p95 21.9 s. The sustained phase passed with 0 unfinalized. The 24-hour soak did not start."
      - "On the test_load shard, each node parked 0 to 5 of 271 to 364 processed blocks, and each park had one release. The 2026-09-25 breakdown measured 56% on a saturated local host, so the values do not compare directly."
      - "Issue #24 comment 6040401089 records the phase table, the park counts, and the attribution limits."
      - "Soak 37640235959 (daily-24h without the integration preflight, target 1381ecbe9, the node code of dev 31b228604): segment 1 failed with 6 test_load failures in 32 iterations (19%). Each failure was N deploy(s) not finalized within 45s. On 2026-10-07 at 21:50 UTC the final segment was running with 4 more failures. The rate did not change materially after PR #653: soak 37224478325 segment 2 had 19 failures in 91 iterations (21%), and dev 778cc6754 had 8 in 49 (16%)."
    open:
      - "A soak that passes the integration preflight. Soak 37640235959 gave the 24-hour test_load failure rate without the preflight."
      - "CLAIM-CASPER-BUFFER-001 discharge items 2 to 7, and maintainer acceptance of the soak and CbC evidence."
      - "Follow-up outside this task: deploy inclusion latency in the test_load high phase (TASK-021-13)."
    origin: "On 2026-10-07 the user chose to fix issue #24 on the #653 branch. Soak 37469364217 on dev 778cc6754 failed 8 of 49 iterations with test_load 'N deploy(s) not finalized within 45s'. The 2026-09-25 issue breakdown shows that 56% of blocks park on missing parents, 7.1 s median and 39.6 s p90. A code trace found three release-path causes."
    scope: "Release priority, the stale-link defect, and an incremental release scan, plus the round-length metrics. The recovery re-request for parents that the node already holds is out of scope."
    files:
      - docs/claims/casper-buffer-release.md
      - casper/src/rust/blocks/block_processor.rs
      - casper/src/rust/engine/multi_parent_casper/buffer_resolver.rs
      - casper/src/rust/engine/multi_parent_casper/block_admission.rs
      - casper/src/rust/engine/multi_parent_casper/dispatch.rs
      - casper/src/rust/engine/block_retriever.rs
      - casper/src/rust/casper.rs
      - casper/src/rust/metrics_constants.rs
      - node/src/rust/instances/block_processor_instance.rs
      - node/src/rust/instances/release_queue.rs
      - block-storage/src/rust/casperbuffer/casper_buffer_key_value_storage.rs
      - block-storage/src/rust/dag/buffer_dag_transition.rs
      - scripts/bench/extend-issue24-metrics.sh
    hygiene_note: "2026-10-16 hygiene: PR #653 merged. Open: a soak that passes the integration preflight, CLAIM-CASPER-BUFFER-001 items 2 to 7, and maintainer acceptance."
    acceptance:
      - "docs/claims/casper-buffer-release.md registers CLAIM-CASPER-BUFFER-001 as pending before any code change (EPIC-021 cbc_policy)."
      - "Each plan behavior has a test that fails before its change and passes after it. B5 reproduces the stale-link hold on the current code."
      - "The soak records park time, release queue wait, release scan duration, and recovery re-requests."
      - "A comparison soak against the scheduled dev soak on the same base reports sustained finalization p95, the test_load failure count, and the new metrics."
      - "The maintainer accepts the soak and CbC evidence. PR #653 is merged, so this acceptance is a post-merge obligation."
  - id: TASK-021-13
    title: "Find why test_load deploys are not finalized within 45 s in the high and sustained phases (issue #24)"
    status: pending
    priority: p0
    claimed_by: null
    blocked_by: []
    origin: "On 2026-10-07 two integration preflights on master e6564599c failed in the same test_load phase after PR #653 nearly stopped block parking. The user asked for a task that owns the deploy inclusion delay."
    problem: "test_load fails with deploys not finalized within 45 s in two phases. The two preflights of 2026-10-07 showed only the high phase. The 24-hour soak 37640235959 shows failures in the high and sustained phases, and the sustained phase fails more often. In failing iterations, the mean p95 inclusion latency rises most in the high phase, and the mean p95 finalization latency rises most in the sustained phase. These are aggregate values. They do not show if each unfinalized deploy was included, so the stage that holds a deploy is not known yet."
    evidence:
      - "Soak 37579803394, preflight: high phase inclusion p50 9.0 s and p95 21.9 s, finalization p95 33.2 s, 7 unfinalized. The other phases had inclusion p95 5.3 to 13.7 s. Sustained finalization p95 31.2 s, 0 unfinalized."
      - "Scheduled soak 37598606554, preflight: high phase inclusion p50 8.9 s and p95 21.7 s, finalization p95 41.2 s, 7 unfinalized."
      - "The 2026-09-16 issue #24 comment found every earlier failure in the sustained phase and none in the high phase. Correction of 2026-10-07: the failure did not move to the high phase after PR #653. The preflights sampled one iteration each. Soak 37640235959 shows both phases."
      - "Soak 37640235959 (daily-24h without the integration preflight, target 1381ecbe9, the node code of dev 31b228604): segment 1 failed with 6 test_load failures in 32 iterations (19%). Each failure was N deploy(s) not finalized within 45s. On 2026-10-07 at 21:50 UTC the final segment was running with 4 more failures."
      - "Soak 37640235959 by phase, 41 iterations: sustained phase failed 7 times (40, 45, 11, 12, 147, 11, and 43 unfinalized), high phase 4 times (13, 14, 15, 8), burst phase never."
      - "Soak 37640235959 latency, failing against passing iterations. High phase: inclusion p95 mean 21.6 s against 13.2 s, finalization p95 mean 38.5 s against 30.2 s. Sustained phase: inclusion p95 mean 18.0 s against 11.7 s, finalization p95 mean 60.7 s against 38.4 s."
      - "Fewer than 2% of the blocks parked on the failing test_load shard (issue #24 comment 6040401089), so parked blocks do not explain the delay."
      - "Issue #24 comment 6043103631 (2026-10-07) records the state of every optimization in the issue. Fixed: settled-signature probes (PR #362), prior_rejection_counts (PR #366), and parked blocks (PR #653). Open: the bonds query, the precharge and refund cost, the heartbeat wait, the deploy admission cap, and the suppression of empty heartbeat blocks."
    evidence_gap: "The soak cannot give the cause yet. Its ISSUE24_METRICS cover block replay, repeat-deploy validation, and merge selection only. No metric covers the deploy pool wait, the proposal trigger, block creation, propagation, admission cap hits, heartbeat waits, empty heartbeat blocks, the finalizer runs, or the API-driven LFB computation. More soak iterations improve the failure rate and the phase split, but not the cause. In soak 37640235959, segment 1 ran its full window to the 13:00 Pacific checkpoint and the final segment continued to the 24-hour end. Segments 2 to 5 were skipped for a reason that is not confirmed yet. A run with the new metrics must give data from at least two segments."
    hypothesis: "Two causes, not proven, from the aggregate latency split only. High phase: deploys wait for inclusion, because deploy selection or the proposer cadence holds them under the high-phase submit rate (10 deploys/s for 15 s). Sustained phase: included deploys wait for finalization, so the finalizer metrics and the API-driven LFB computation apply there first. The per-deploy timeline of the stage metrics confirms or rejects each part. The first step measures before any change."
    first_suspects:
      - "Deploy admission cap. block_creator.rs caps ordinary user deploys per block at 4, 8, or 16 in the non-leader fallback (NON_LEADER_FALLBACK_*_ORDINARY_DEPLOY_CAP). In the 2026-09-25 breakdown the cap held at 4 under sustained load, and about 484 of 1512 deploys were never included. At 10 deploys/s, a cap of 4 or 8 per block can hold deploys for several blocks."
      - "Heartbeat wait. The 2026-09-25 breakdown measured 5.6 s of each 7 s idle round as validators waiting for their next heartbeat tick before they propose (casper.heartbeat check-interval 5 s). Each wait adds directly to inclusion time."
      - "Empty heartbeat blocks. The proposer skips an empty proposal only outside the heartbeat lane (block_creator.rs). Heartbeat proposals use EmptyBlocks::HeartbeatLane (proposer.rs) and still emit empty blocks, which every peer must replay. The issue measured about 54% empty blocks in April. The current share is not measured. The counters block-creator.empty-block.built and heartbeat.proposals on feat/issue-24-stage-metrics measure it."
      - "API-driven LFB computation. MultiParentCasper::last_finalized_block (dispatch.rs) calls compute_last_finalized_block directly, outside the single-flight guard of run_queued_finalizer. The bond_status and exploratory_deploy API endpoints (casper/src/rust/api/block_api.rs) call it. A request during a background finalizer run starts a second, overlapping evaluation that can apply the finalization effect. record_directly_finalized tolerates concurrent callers (global write lock and a reconcile loop). Whether the effect closure (process_finalized: event publication and mergeable-channel GC) can run twice for one block is not verified."
    finalizer_facts:
      - "The background finalizer is single-flight (finalizer_task_in_progress). Triggers during a run set finalizer_task_queued and coalesce into one rerun (finalization_runner.rs)."
      - "Each run selects at most one new LFB through floor::floor_of_view. record_directly_finalized then finalizes the LFB and all its unfinalized ancestors in one batch."
      - "A run that exceeds 15 s is abandoned for that cycle with a warning."
      - "Decision D-05 (ratified 2026-09-16) keeps single-flight as the default. The bounded parallel evaluation of PR #216 is optional, and the casper-soak publication profile blocks it (parallel_policy_not_approved). That profile is qualified only on synthetic fixtures and does not model the API-driven path."
    not_suspects:
      - "Merger conflict detection: compute_relation_map is still O(N²), but the merger buckets measure about 45 ms per merge."
      - "Replay runtime spawn: about 3.8 ms per block in the soak."
      - "Block parking: below 2% after PR #653."
    measurement: "Branch feat/issue-24-stage-metrics (2026-10-07) adds 15 metrics under the pending claim CLAIM-CASPER-STAGE-METRICS-001 (docs/claims/casper-stage-metrics.md), all registered in ISSUE24_METRICS. Finalizer: finalizer.run.time, failures, timeouts, reruns, queued. API: finalizer.api-lfb.calls, overlaps, time. Block creator: block-creator.ordinary-deploys.deferred, ordinary-lane.disabled, empty-block.skipped, empty-block.built, and deploy.selection.age.time. Heartbeat: heartbeat.checks, heartbeat.proposals. The branch also tags finalization_runner.rs and proposer.rs cbc=mandatory. cargo test --release -p casper -p node passed with 1,896 tests. The next soak on a base that includes the branch gives the first stage data."
    scope: "Measurement first: the time from deploy submit to the first block that includes the deploy, split by stage (deploy pool wait, proposal trigger, block creation, block propagation). Add finalizer metrics to ISSUE24_METRICS: finalizer run duration, queued reruns, 15 s timeouts, and API-triggered LFB computations with their overlap with a background run. Check whether the system-integration test_load calls exploratory_deploy or bond_status during its load phases. A fix starts only after a measurement names the stage. The fix needs its own TDD plan and, under the EPIC-021 cbc_policy, a pending claim before any code change."
    acceptance:
      - "A per-deploy timeline for failing high-phase and sustained-phase iterations names the stage that holds the deploy, with evidence from two runs."
      - "A pending CbC claim exists before any code change to proposal or deploy selection."
      - "The soak record reports the finalizer metrics and the API-triggered LFB computations."
      - "Each fix behavior has a test that fails before its change and passes after it."
      - "Two consecutive integration preflights pass test_load with 0 unfinalized deploys in every phase."
      - "A 24-hour soak shows a test_load failure rate lower than soak 37640235959 on the same base."
    notes:
      - "2026-10-25: the empty-heartbeat candidate is PR #768 (F1, F2, and H1, TASK-021-28). H1 removed the failing high phases but failed its finalization p95 threshold (design section 5.2), so it needs a revision. Issue #24 measures this task's gate on dev first (issue #764)."
    candidate_fix_empty_heartbeat_blocks: "If the soak shows that the heartbeat lane builds many empty blocks in the failing phases, suppress empty heartbeat blocks while user deploys are pending or finality advances. This changes proposer behavior and the liveness mechanism that the discharged heartbeat proposal amplification bound claim covers, so it needs its own pending claim, a TDD plan, and evidence that finality still advances without deploys."
    candidate_fix_api_lfb: "If the measurement implicates the API path, bond_status and exploratory_deploy read the stored LFB (dag.last_finalized_block) instead of computing it. This changes cbc=mandatory casper code, so it needs a pending claim and a TDD cycle first, with a test that two overlapping LFB requests apply the finalization effect once for each block."
  - id: TASK-021-14
    title: "Run subprocess soak nodes on the jemalloc build of the image (allocator parity)"
    status: in_progress
    review_requested_at: 2026-10-13
    review_type: human
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-13T16:00:00Z
    branch: hotfix/subprocess-allocator-parity
    pr_base_branch: master
    blocked_by: []
    origin: "Soak 38300649650 segment 2 (master e5a0531a6): 28 of 86 iterations failed test_load, all on the subprocess provider (28 of 42), none on Docker (0 of 43). The subprocess checkpoint and trie-apply stages were 3 to 23 times slower. The Docker entrypoint preloads jemalloc, and the subprocess binary runs on glibc malloc (issue #24 comment 6148770562)."
    change: "The merge-recovery-soak workflow extracts the jemalloc library of the image with the binary and starts subprocess nodes through a wrapper that preloads it. The step fails when the wrapper does not run the node on jemalloc."
    hygiene_note: "2026-10-16 hygiene: PR #715 merged. Open: the soak values for the subprocess checkpoint times, the test_load gate on each provider, and the subprocess RSS."
    acceptance:
      - "The Extract subprocess binary step reports the jemalloc version of the image."
      - "In the sustained phase, the subprocess replay checkpoint and apply_trie_actions times are near the Docker values (about 270 ms and 13 ms)."
      - "The test_load failure rate meets the issue #24 gate (at most 5 in 100 sessions) on each provider."
      - "Subprocess node RSS stays inside the soak envelope."
  - id: TASK-021-15
    title: "Link jemalloc into the node binary as its global allocator"
    status: pending
    claimed_by: null
    pr_base_branch: dev
    blocked_by: [TASK-021-14]
    notes:
      - "Start only if TASK-021-14 shows that the allocator causes the subprocess slowdown."
    acceptance:
      - "The node uses jemalloc on every launch path, so the Docker entrypoint and the soak wrapper no longer need LD_PRELOAD."
      - "The arm64 build sets a page size that works on 64 KiB page hosts, and the Dockerfile cross-compile builds the allocator."
      - "cargo deny passes with the new dependency."
      - "The issue #244 memory ceiling (TASK-012-25) is measured before and after the change."
  - id: TASK-021-16
    title: "Record the pre-cost-accounting baseline soak"
    status: pending
    claimed_by: null
    pr_base_branch: null
    blocked_by: ["PR #741 on master", "PR #748 on master"]
    notes:
      - "Plan step 0 of 2026-10-16 (adaptive-execution.md section 10.4). The stall-loop design (https://github.com/F1R3FLY-io/publications/blob/main/cost-accounting/stall-loop-design.pdf) is a code reading without profiling, so the plan measures first."
      - "PR #748 removes the 8-hour merge exit, so a daily soak runs its full window."
    acceptance:
      - "A full-length soak on current dev with the node I/O sampler gives at least 100 test_load sessions on each provider."
      - "The issue #24 report records the failure rate, the phase of each failure, and the stage metrics as the baseline for TASK-021-23."
      - "The result answers Q8 of adaptive-execution.md."
  - id: TASK-021-17
    title: "Measure each stall-loop Track A item in the soak"
    status: in_progress
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-16T19:00:00Z
    branch: feat/issue-24-track-a-metrics
    pr_base_branch: dev
    blocked_by: []
    notes:
      - "Plan step 1. Issue #24 owns Track A (decision of 2026-10-16). TASK-027-2 reuses these metrics."
      - "Avoid the 38 files that stall-loop step B1 expects to conflict where possible."
    hygiene_note: "2026-10-16 hygiene: PR #751 merged the Track A metrics. Open: one soak that ranks the Track A items, and the issue #24 report of the rank."
    acceptance:
      - "ISSUE24_METRICS records the deploy-pool lock hold time and the signature checks for each proposal (A4), the proposer queue depth and the empty-block rate (A2), the floor distance (A3), the tokio worker saturation (A6), and the finalizer run time against its 15 s deadline (A1)."
      - "One soak ranks the Track A items by measured cost, and the issue #24 report records the rank."
  - id: TASK-021-18
    title: "Fix the buffer eviction order and the re-fetch cooldown (stall-loop A7)"
    status: in_progress
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-16T21:00:00Z
    branch: fix/issue-24-buffer-eviction-refetch
    pr_base_branch: dev
    blocked_by: []
    notes:
      - "Plan step 2. Both defects are independent of load. casper_buffer_key_value_storage.rs computes age as now - first_seen, sorts ascending, and removes the first entry, which is the youngest pendant (verified on dev 555a5e442)."
    acceptance:
      - "Eviction removes the oldest dependency-free entry. A unit test fails on the old order."
      - "A duplicate reply to a re-fetch keeps the cooldown and the retry counter. A unit test fails on the old behavior."
  - id: TASK-021-19
    title: "Keep finalizer progress at the run deadline (stall-loop A1)"
    status: pending
    claimed_by: null
    pr_base_branch: dev
    blocked_by: [TASK-021-17]
    notes:
      - "Plan step 4. finalization_runner.rs drops a run that exceeds 15 s, so a later run starts again over a larger cone."
    acceptance:
      - "A run that reaches its deadline adopts the highest candidate proven so far. One oracle run cache is shared across a frontier derivation."
      - "finalizer.run.timeouts stays 0 in a 60-hour soak, and the last finalized block never stalls."
  - id: TASK-021-20
    title: "Coalesce proposals and stop empty deploy-triggered blocks (stall-loop A2, issue #24 item 4)"
    status: pending
    claimed_by: null
    pr_base_branch: dev
    blocked_by: [TASK-021-17]
    notes:
      - "Plan step 4. A fixed rule first. adaptive-execution.md section 10.1 later puts it under the controller, with these values as tier bounds."
    acceptance:
      - "Deploy-triggered proposal requests coalesce into one pending proposal, and the proposer queue depth stays at most 1."
      - "A deploy-triggered proposal never builds an empty block, and the empty-block rate under load falls against TASK-021-16."
  - id: TASK-021-21
    title: "Pace proposals by floor distance and cap pool admission (stall-loop A3)"
    status: pending
    claimed_by: null
    pr_base_branch: dev
    blocked_by: [TASK-021-17]
    notes:
      - "Plan step 4. Fixed thresholds first, set from TASK-021-17 data. The controller later uses them as tier bounds."
    acceptance:
      - "Above a floor-distance threshold well below 256, proposals include no ordinary deploys and only advance finality."
      - "The deploy pool rejects new deploys above a size threshold with a typed, retryable busy error."
      - "Floor distance stays bounded under the burst phase of test_load."
  - id: TASK-021-22
    title: "Fix the remaining Track A items in measured order (stall-loop A4, A5, A6, A8, A9)"
    status: pending
    claimed_by: null
    pr_base_branch: dev
    blocked_by: [TASK-021-17]
    notes:
      - "Plan step 5. TASK-021-17 sets the order. A9 (merging_logic.rs) and the hot-channel representation touch files near the cost-accounting merge, so they come last and carry a note for the cost-accounting lane."
    acceptance:
      - "Each item meets the exit criterion of the stall-loop design, for example prepare time flat in pool size for A4."
      - "Each fix outside the 38 conflict files, or a recorded reason with a note to the cost-accounting lane."
  - id: TASK-021-23
    title: "Repeat the baseline soak after cost accounting lands in dev"
    status: pending
    claimed_by: null
    pr_base_branch: null
    blocked_by: [TASK-021-16, "cost accounting in dev (PR #216 or stall-loop B1)"]
    notes:
      - "Plan step 6. The scope that lands is not decided (2026-10-16). PR #216 as it stands costs legacy shards 15 to 23 percent more CPU on its own profiles. Stall-loop B1 keeps the legacy path byte-identical and within 3 percent."
    acceptance:
      - "The same soak profile as TASK-021-16 runs on dev with cost accounting."
      - "The issue #24 report compares both runs and records new baselines if legacy cost changed."
  - id: TASK-021-26
    title: "Attribute and remove the soak disk growth that stops weekend soaks after 16 to 18 hours"
    status: in_progress
    claimed_by: claude-session-dfac55a4
    claimed_at: 2026-10-19T17:45:00Z
    branch: fix/soak-disk-attribution
    pr_base_branch: dev
    pull_request: 782
    blocked_by: ["PR #774 in dev (accepted driver digest 4626f343)"]
    finding: "Soak 38995239992 stopped at 16.7 h (output directory 10.4 GB, Docker build cache 7.0 GB with 6.6 GB reclaimable, .subprocess-data 4.6 GB between iterations). Soak 39089710676 stopped at 18.2 h after the gzip fix. Its output directory was about 1.5 GB, but the space outside it was about 10 GB larger. It stopped on the benchmark admission path, which wrote no du snapshot."
    decision: "2026-10-19: the maintainer holds the H1 comparison soak of TASK-021-13 until this fix lands."
    notes:
      - "Blocks TASK-021-16 and the TASK-021-13 comparison: a long soak cannot reach 100 sessions on each provider before the disk floor stops it."
      - "Coordination: Claude Code (f1r3node-rust-71) owns the code, the fixture, the workflow, docs/claims/soak-disk-protection.md, and the ledger records. The Pi agent (pi-session-heartbeat-h1-cbc) owns the CbC review package casper-soak-disk-attribution-20261019-01 and the draft refresh of the workflow evidence record. The exchange is in the gitignored channel docs/handoffs/channel-soak-disk-attribution-2026-10-19.md."
      - "Step 1 (this PR): a per-component disk usage record (disk-usage.tsv), a du snapshot on the benchmark admission refusal, and a Docker build cache prune after the node image build. Step 2: a daily soak with the record names the growing component. Step 3: remove that growth."
    acceptance:
      - "disk-usage.tsv has rows for segment start, each iteration, each benchmark segment, and the soak end. scripts/bench/test-soak-disk-admission.sh covers them, including disk-record-degraded."
      - "A maintainer accepts the review package for the driver, the fixture, and the workflow under CLAIM-CASPER-SOAK-001."
      - "A soak with the record names the component that grows, with its growth rate."
      - "After the growth fix, a weekend soak runs past 24 hours without a disk floor stop."
  - id: TASK-021-27
    title: "Stop the subprocess nodes of a deadline-stopped soak session, and fail closed when a writer remains"
    status: in_progress
    claimed_by: claude-session-0f4d8053
    claimed_at: 2026-10-22T23:55:00Z
    branch: fix/soak-deadline-shard-stop
    pr_base_branch: dev
    pull_request: null
    blocked_by: []
    finding: "Daily soak 39711861154 on dev f9340ed61 (PR #811 merged) stopped at the disk floor after 18.3 h. The six nodes of session 58 (PIDs 2082849 to 2082858) ran after the segment 1 deadline until the end of the job, and the nodes of session 92 after the segment 2 deadline. .subprocess-data was 1 MB through session 57, then grew about 95 MB and later 195 MB for each session. The scheduled soak runs the driver of ci-control at github.workflow_sha (master 679e2b4c1), and master did not contain PR #811, so the owner stop of PR #811 did not run in that soak. The failure-evidence copy also copied the logs of these nodes (1.6 to 5.7 GB for each failure). Evidence: issue #24 comment 6354292291 and its correction."
    notes:
      - "Follows TASK-021-26. Its last acceptance item (a weekend soak past 24 hours without a disk floor stop) depends on this task."
      - "scripts/run-merge-recovery-soak.sh and scripts/casper-soak/src/host_control.rs are CbC-mandatory. The change needs a review package and a maintainer acceptance, as for PR #811."
      - "Plan: (1) host-control residual reports each process under a directory with its dumpable state, environment readability, and owner-marker match; (2) the end-of-segment stop kills every residual writer under .subprocess-data and fails the segment when one remains; (3) the failure-evidence copy takes only session directories created after the iteration started; (4) tests for each; (5) review package and acceptance."
      - "2026-10-22 implemented: host-control stop-under (arguments and working directory match with a path boundary, excludes itself and its ancestors), the end-of-segment residual stop with residual-writers.txt and the fail-closed rule, and the session-scoped evidence copy under .subprocess-data. Fixture RED before the fix (a node without the owner marker survived the segment), GREEN after it. host_control tests 13 passed as root and UID 65534. Review package runs/casper-soak-deadline-shard-stop-20261022-01, pending acceptance."
      - "Open: .subprocess-data keeps the data directory of each deadline-stopped session (about 1.7 GB in soak 39711861154). Removal after a confirmed stop is a possible follow-up."
      - "2026-10-23 correction: an earlier note on this task said that the owner stop of PR #811 missed the nodes. It did not run, because the scheduled soak uses the master driver. The residual stop is a second stop that does not depend on the owner marker."
      - "2026-10-23 review fix (Pi agent, P2 on 793ca6c13): a non-dumpable writer with no target path in its arguments was silently excluded. stop-under now records such a process as uninspected and fails when a file under the directory changes during a 2 s window after the stop. host_control tests 15 passed as root and UID 65534. Driver fixture passed."
      - "2026-10-23 second review fix (Pi agent, P2 on 621507755): a future-dated file hid writes from the newest-timestamp check. The write check now compares a per-entry snapshot of inode, size, modification time, and change time. host_control tests 17 passed as root and UID 65534."
      - "2026-10-23 hosted regression: run 39889530851 failed the stop-timeout scenario of test-soak-disk-admission.sh, because the residual stop delayed failure publication past the 5 s deadline. After a host protection breach the driver now passes --quiet-ms 0 and bounds the stop by DISK_STOP_SECONDS. host_control tests 18 passed."
      - "A scheduled soak exercises this change only after it is on master. A manual dispatch from dev (gh workflow run merge-recovery-soak.yml --ref dev) runs the dev driver."
    acceptance:
      - "scripts/bench/test-run-merge-recovery-soak.sh has a deadline-stop fixture with a node that the owner marker cannot match. No fixture process runs after the segment, and residual-writers.txt records the process."
      - "host_control.rs unit tests cover residual for a marked process, an unmarked process, and a process with an unreadable environment."
      - "An evidence-copy test with a stale session directory that is still written copies only the files of the failed session."
      - "A maintainer accepts the review package for both CbC-mandatory files."
      - "A daily soak after the merge has .subprocess-data near 1 MB after each segment, and residual-writers.txt names why the owner match missed."
  - id: TASK-021-28
    title: "Revise and verify the H1 heartbeat amplification claim"
    status: in_progress
    claimed_by: pi-session-heartbeat-h1-cbc
    claimed_at: 2026-10-18T21:32:01Z
    branch: fix/issue-24-deploy-heartbeat-wake
    pr_base_branch: dev
    blocked_by: []
    scope: "H1 implementation, claim revision, and source-bound verification. The runtime owner transferred H1 on 2026-10-18 after F1/F2 landed at ed9b3c996."
    design: docs/designs/deploy-heartbeat-wake.md
    stage: "H1 acceptance at 0a4acca7a is recorded from the maintainer handoff with its stated limits. Performance and separate display-projection acceptance remain open. External policy/read-back audit is requested."
    notes:
      - "H1 claim: 9a7294eafa86da423339f522ec6742c28b763bc3:docs/claims/heartbeat-proposal-amplification-bound.md. Verification record: 9a7294eafa86da423339f522ec6742c28b763bc3:docs/casper/validation/heartbeat-h1-verification-2026-10-19.md."
      - "Renumbered from TASK-021-26 on 2026-10-25. The ID collided with the soak disk task that dev merged first. The claim spec and the validation records of 2026-10-19 keep TASK-021-26, because evidence ledgers pin them."
      - "2026-10-21 comparison (issue #24 comment 6319658249, design section 5.2): H1 failed the finalization p95 threshold of design section 5.1. H1 had 26.8 s, and F1/F2 had 24.7 s. The slow share and the block rate passed."
      - "2026-10-23 standup plan (issue #764, design section 7): H1 goes into dev and, through ca-sync, into the release train. It merges only after it meets all three thresholds. The revision continues on this branch, or on a new fix/ branch that is promoted to master for a weekend soak."
      - "2026-11-26 plan (user): PR #768 stays in draft. F1 and F2 go forward separately on current dev. F1 wakes the heartbeat when a deploy arrives and autopropose is off. F2 rechecks at the end of the cooldown. Both keep the cooldown. H1 adds an exception to the cooldown and has not qualified yet."
      - "2026-11-26 evidence state: no paired H1 result is newer than the 2026-10-21 comparison. The cost-accounting changes on ca-canary and ca-release removed the quadratic active-set work from the PoS epoch close and rewrote withdrawal scheduling. A-LIN stops the accounting protocol from adopting a finalized block that does not extend the main chain of the previous finalized block. None of these changes shows the H1 latency on dev or master, which use legacy PoS."
      - "2026-11-26 CA port blocker: the accounting proposer can build a block that carries execution records and no new deploys. Block creation marks those records cited. The H1 rejection after the build can then discard the block, and later proposals skip the records. Keep H1 off on the accounting path until the deploy-only check runs before those updates. A test must show that the ordinary heartbeat still publishes record-only blocks."
      - "2026-11-26 step 1 (dev): run new CI and a timing comparison for F1 and F2 on current dev. Compare a revised H1 with that F1 and F2 baseline over at least 20 matched high phases. H1 must meet all three recorded thresholds. Renew the correctness evidence for the updated code. The proposer.rs record is older than the dev merge ce70d8ee1."
      - "2026-11-26 merge requirement: qualify the same F1/F2 change on dev and ca-canary before merging it into dev. Apply the same requirement to a future H1 candidate."
      - "2026-11-26 step 2 (master and ca-canary): after the change merges to dev, run Promote and Back-merge from master with operation=promote, then with operation=ca-sync. The sync takes the current dev tip. Mergify merges the sync after its review and CI. The sync needs no soak before the merge."
      - "2026-11-26 step 3 (ca-release): before a canary revision with H1 on is promoted, verify that order and execution both advance under load and that A-LIN records zero holds. The promoted ca-release commit needs its own successful 60-hour soak before the tag."
    acceptance:
      - "The revised claim is pending before H1 code begins, and the prior evidence remains unchanged in history."
      - "The implementation satisfies the routine-block bound, the request-credit bound, and the nonempty exemption under the configured cooldown."
      - "Tests cover mode expiry, re-entry, failed requests, actual block classification, and recovery timing after exempt blocks."
      - "Source-bound evidence covers heartbeat_proposer.rs and the proposer.rs nonempty-request enforcement. No historical discharge is reused for H1."
      - "Required verification and maintainer acceptance complete before this task is marked complete."
---
```

**Current state:** Created on 2026-10-03 after soak 37090117438 failed. Soak 37153082817 runs weekend-60h on master f93b72699 with the stage metrics. TASK-021-1 starts from the failed run, and TASK-021-4 waits for the new run.

---

### EPIC-019: Casper Node Observation Interface

```yaml
---
epic_id: EPIC-019
title: "Casper Node Observation Interface"
status: in_progress
priority: p0
user_story: US-006
blocked_by: []
created_at: 2026-09-21
updated_at: 2026-09-22
claimed_by: claude-session-7015f552
claimed_at: 2026-09-21T16:40:00Z
branch: feature/casper-node-observation
pull_request: 447
pr_base_branch: dev
consumer: "EPIC-017 TASK-017-12 on formal/soak-casper-consensus. PR #436 temporarily targets this branch."
plans:
  - docs/plans/casper-node-observation-batch-b.md
claims:
  - docs/claims/casper-node-observation.md
  - docs/claims/casper-node-authority-snapshot.md
execution_contract:
  base_branch: dev
  base_revision: 6940a5beb4aa806d3d75f6df3be9f238512fcc2f
  scope: "Deliver the node-side observation interfaces that the soak harness consumes: local capability interface, bounded detached DAG capture, observer evaluation, and publication controls. The node remains the system under test."
  batch_policy: "Each batch requires its own file-scope confirmation before implementation. Confirmation of one batch does not authorize the next."
  git_policy: "Do not merge, push, or create a PR without separate user authorization. Commits require /quick-commit consent."
  evidence_policy: "Every batch registers a pending claim before implementation, keeps compact records under docs/cbc-evidence/, and keeps bulk evidence outside Git."
  completion_policy: "Close after every batch claim is accepted, PR #447 merges to dev, and PR #436 returns to dev."
pending_record_refresh:
  recorded_by: claude-session-f3cbc961
  recorded_on: 2026-09-29
  decided_by: maintainer
  cause: "This branch received the two CI corrections of formal/soak-casper-consensus, from commits b96aebf84 and 38e576041. PR #447 failed Lint and Node observation binding tests without them."
  changed_artifacts:
    - .github/workflows/slashing-tests.yml
    - scripts/ci/check-node-observation-bindings.sh
  new_artifacts:
    - scripts/ci/test-check-node-observation-bindings.sh
  state: "The evidence records of the two changed artifacts hold the digests from before the corrections. Their recorded acceptance applies to those earlier bytes. No evidence record and no claim status changed."
  owner: "The owner of this epic refreshes the records in the next verification cycle."
branch_completion_plan:
  decided_by: user
  decided_on: 2026-09-30
  recorded_by: claude-session-f3cbc961
  decision: "Finish the work on this branch before the stack merge round continues above it. Branch 1 (fix/node-log-and-accept-backoff at d673a5cf2) is merged into this branch at 7cdfee6b7 and pushed. The merges into formal/soak-casper-consensus and above wait."
  order:
    - "TASK-019-9 (Batch D): tracker record, pending claim, file-scope confirmation, implementation, tests, evidence record."
    - "TASK-019-10 (Batch E): the same sequence, after TASK-019-9."
    - "pending_record_refresh: refresh the affected mandatory records against the final Batch D and Batch E sources. The final inventory determines the count."
    - "Proceed with upward stack preparation only with separate Git authorization."
    - "TASK-019-8: finish final cleanup on branch 4, fix/soak-finalization-attribution (PR #441), after it inherits the final stack sources."
    - "TASK-019-6 retains its scope review, cleanup dependency, accepted-claim gates, passing-check requirements, and separate merge authorization."
  cleanup_amendment_2026_09_30:
    decided_by: user
    recorded_by: pi-node-observation-agent-b
    approved_now: "Compact the CI report without changing its parsed JSON data. Shorten repeated work-log content. Keep the required files."
    final_cleanup_branch: fix/soak-finalization-attribution
    final_cleanup_pull_request: 441
    stack_order: [451, 447, 436, 441]
    deferral_scope: "Final file reduction and its inventory review move to branch 4. Task status, claim acceptance, retention rules, and Git authorization remain unchanged."
    reduction_log: docs/work-logs/node-observation-agent-b-20260930.md
  open_inputs:
    - "Owners on 2026-09-30: agent A (claude-session-f3cbc961) has TASK-019-9 and the TASK-019-8 removals. Agent B (the pi session, docs/work-logs/node-observation-agent-b-20260930.md) has the record refresh, the STE fix, the TASK-019-8 inventory, and TASK-019-10. claude-session-7015f552 keeps the epic claim."
    - "File-scope confirmation of Batch D, then of Batch E."
    - "One STE finding from branch 1 in docs/User-Flows.md: a paragraph with 7 sentences."
tasks:
  - id: TASK-019-1
    title: "Batch A: local capability interface and runtime shutdown correction"
    status: complete
    claimed_by: pi-casper-node-observation
    completed_at: 2026-09-19
    claims: [CLAIM-CASPER-NODE-OBSERVATION-001]
    revisions: [877cea722, d021a1d53, 799e2136a]
    evidence:
      - docs/cbc-evidence/runs/casper-node-observer-batch-a-877cea722-01/report.json
      - docs/cbc-evidence/runs/casper-node-observer-shutdown-d021a1d53-01/report.json
    work_log: docs/work-logs/casper-node-observer-shutdown-review.md
    notes:
      - "Opt-in local socket observer with session identity, bounded frames, peer credentials, and capability reporting. All five profile capabilities report unsupported."
      - "The shutdown correction returns the node-program result before observer cleanup. The regression checks source ordering, not an end-to-end node shutdown."
      - "Implementation is complete. The claim remains pending until source-bound verification and explicit acceptance under TASK-019-4."
  - id: TASK-019-2
    title: "Batch B1: bounded detached DAG capture"
    status: complete
    completed_on: "2026-09-23"
    claimed_by: claude-session-7015f552
    claimed_at: 2026-09-21T14:00:00Z
    claims: [CLAIM-CASPER-NODE-OBSERVATION-002]
    revisions: [a38d44185, 38d083bff, 619882128]
    evidence:
      - docs/cbc-evidence/runs/casper-node-snapshot-batch-b1-799e2136a-01/report.json
      - docs/cbc-evidence/runs/casper-node-snapshot-hardening-2ccc4ae0a-01/report.json
      - docs/cbc-evidence/runs/casper-node-snapshot-completion-619882128-01/report.json
    work_log: docs/work-logs/casper-node-observation-batch-b1.md
    blocked_by: []
    files:
      - shared/src/rust/store/soak_snapshot.rs
      - shared/src/rust/store/mod.rs
      - shared/tests/soak_snapshot.rs
      - block-storage/src/rust/dag/soak_snapshot.rs
      - block-storage/src/rust/dag/mod.rs
      - block-storage/src/rust/dag/block_dag_key_value_storage.rs
      - block-storage/src/rust/dag/block_metadata_store.rs
      - block-storage/src/rust/key_value_block_store.rs
      - block-storage/tests/soak_snapshot.rs
    notes:
      - "The user confirmed the nine-file scope, the pending claim, and four high-weight mandatory tags on 2026-09-21."
      - "Bounded LMDB reader, transaction identity checks, detached snapshot with canonical digest, scratch construction, and observer-only bounded block decoding landed in a38d44185."
      - "The continuation at 38d083bff corrected reader budget retention, key bounds, checked arithmetic, and short-decompression acceptance, with red tests retained."
      - "The completion review addresses all four source findings. It records 301 passing test executions and a negative compile check for mutable snapshot access."
    remaining_work: []
    acceptance_record: https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#pullrequestreview-5294038948
    acceptance:
      - "Every limit is checked before the allocation or store operation it bounds."
      - "Capture rejects any environment or generation change between open and validation, including restored values."
      - "Production store bytes are unchanged by successful and rejected captures."
      - "Two scratch views share no mutable store with each other or with production."
      - "The canonical identity covers every field that scratch construction and evaluation consume."
  - id: TASK-019-3
    title: "Batch B2: observer handle, detached evaluation, and reference comparison"
    status: complete
    completed_on: "2026-09-23"
    claimed_by: codex-batch-b2-20260923
    blocked_by: []
    plan: docs/plans/casper-node-observation-batch-b.md
    planning_status: "Steps 1 through 4 complete at cef1f4b721b8109019459f11c53d49df00eb68f9."
    planning_authorization: "The user authorized planning steps 1 through 4 on 2026-09-23, before TASK-019-4 acceptance."
    implementation_authorized: true
    implementation_authorization: "The user requested B2 completion on 2026-09-23. PR #447 review 5294038948 records predecessor acceptance at 4c0c0dbe7."
    claim: docs/claims/casper-node-authority-evaluation.md
    work_log: docs/work-logs/task-019-3-node-authority-evaluation.md
    implementation_status: complete
    verification_package: docs/cbc-evidence/runs/casper-node-authority-b2-d11acabcb-01/report.json
    verification_status: "976 focused tests and all commit checks pass. The full Casper run exceeded 30 minutes."
    completion_gate: "Complete. The named maintainer accepted claim 003 on 2026-09-23 at 237e43d72."
    accepted_by: jltatbeach
    acceptance_record: https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#pullrequestreview-5294038948
    acceptance_revision: 237e43d723b9867985cd47fdfe312fd8d06352e8
    acceptance_package: docs/cbc-evidence/runs/casper-node-authority-b2-d69e12151-02
    construction_cycle: batch-b2-construction-01
    construction_project: formal/rocq/node_authority
    construction_theorems: 15
    applicability_review: formal/tlaplus/node_observation/README.md#batch-b2-applicability-review
    tiers_reached:
      refutation: "Inherited from the accepted session and capture models only. B2 adds no bounded model."
      construction: "15 kernel-checked theorems with closed assumption sets; complete for C3 and C5, partial for C4, C9, and C12, inherited for C7 and C8, pending for C2, C6, C10, C11, C14, and C15."
      binding: "Every property maps to named tests in the bindings manifest; 14 casper observer tests, 20 node observer tests, and 28 capture tests pass."
    strict_cbc_result: "Exit 4 with 13 pending mandatory records."
    prerequisites:
      - "Both predecessor claims must pass source-bound verification and named maintainer acceptance before B2 acceptance."
      - "A final file list covering the runtime, engine cell, Casper constructor, dispatch, and the six test fixtures that need the observer field."
      - "A reference evaluation path that differs from the measured path. Repeating the production tips computation is not independent coverage."
      - "Separate fields for the exact oracle decision, the original fault-tolerance result, and the display projection, each naming its input snapshot."
      - "Counters that increment at actual traversal and clique-search operations, with missing counters reported as unavailable."
      - "A registered pending claim and ratified tags before implementation."
    acceptance:
      - "Attachment installs no observer state by default and never invokes the finalizer, the production snapshot, or validator identity."
      - "An instance rejects conflicting handle attachment. Coverage begins at successful attachment."
      - "Record overflow or observer failure never blocks consensus or invents a successful observation."
      - "A derivation, an attempted effect, and persisted finalization are distinct records."
    implementation_plan:
      - "Step 1. Fix the final file list in the batch plan: node runtime and setup, engine cell, Casper constructor, multi-parent types and dispatch, the six test fixtures that need the observer field, and a work-bound review of util/clique.rs and the traversal helpers."
      - "Step 2. Design the handle: an optional observer field on the Casper instance that defaults to none, attached once at engine installation, rejecting a second attachment, with coverage starting at successful attachment."
      - "Step 3. Design the evaluation: an authority-snapshot request that runs the B1 capture, then evaluates floor and oracle over the scratch view with scratch stores only. The reference path must not reuse the production tips computation."
      - "Step 4. Define the record schema: oracle decision, original fault-tolerance result, and display projection as separate fields, each naming the snapshot digest it used, plus traversal and clique counters that report unavailable when not incremented."
      - "Step 5. Register CLAIM-CASPER-NODE-OBSERVATION-003, propose mandatory tags for the new handle and evaluation files, and create pending records before any implementation."
      - "Step 6. Implement with tests: default startup installs nothing, conflicting attachment is rejected, record overflow never blocks consensus, and derivation, attempted effect, and persisted finalization are distinct."
      - "Step 7. Package evidence, rerun the gate, and obtain acceptance under the same rules as TASK-019-4."
  - id: TASK-019-4
    title: "Source-bound verification and acceptance of the Batch A and Batch B1 claims"
    status: complete
    completed_on: "2026-09-23"
    claimed_by: claude-session-7015f552
    claimed_at: 2026-09-23T17:10:00Z
    previous_claimed_by: pi-session-01a0afde-d35c-70a2-b8c9-39aa11cbdfca
    previous_claimed_at: 2026-09-22T14:15:47Z
    handoff_revision: 8789c1c3e
    blocked_by: []
    execution_revision: 6ea6bf029dc57caf1e5fb512a0eba88a846e959a
    correction_checkout_base: 4561e064a70b495fe07cbcf779bff375d636aaad
    correction_working_tree: true
    correction_source_manifest: docs/cbc-evidence/runs/casper-node-deadline-correction-4561e064a-01/sources.sha256
    work_log: docs/work-logs/task-019-4-node-claim-verification.md
    evidence:
      - docs/cbc-evidence/runs/casper-node-claim-gate-6ea6bf029-01/report.json
      - docs/cbc-evidence/runs/casper-node-deadline-correction-4561e064a-01/report.json
      - docs/cbc-evidence/runs/casper-node-challenge-freshness-3b1d2465a-01/report.json
      - docs/cbc-evidence/runs/casper-node-model-reconciliation-10e7b8452-01/report.json
      - docs/cbc-evidence/runs/casper-node-claim-gate-03d7f1b27-01/report.json
      - docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01/report.json
      - docs/cbc-evidence/runs/casper-node-claim-gate-00f91ca11-01/report.json
      - docs/cbc-evidence/runs/casper-node-claim-gate-38e576041-01/report.json
    verification_scope_confirmed: true
    verification_cycle: combined-b11-cycle-03
    merged_source_cycle_checkout_base: 38e576041
    merged_source_cycle_working_tree: true
    sibling_cycle_package: docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01/report.json
    sibling_cycle_branch: feature/casper-node-observation
    reconciliation_checkout_base: 10e7b8452824e12a1fe2743dca7989b79fce2133
    reconciliation_working_tree: true
    handoff_cycle_checkout_base: 8789c1c3e
    handoff_cycle_working_tree: true
    handoff_cycle_02_checkout_base: 78d696ea6
    handoff_cycle_02_working_tree: true
    tiers_reached:
      refutation: "The local bounded gate passes 16 configurations and 88 controls. Hosted run 35906410283 passes 31 configurations and the same controls."
      construction: "All 33 node theorem exports have closed assumption sets and pass kernel checking. B11 contributes eight byte-schema exports. Boundary assumptions require review."
      binding: "The hosted and ARM64 Linux drivers each pass 334 test executions, including two B11 export tests. Eight current Kani harnesses pass."
    applicability_review: formal/tlaplus/node_observation/README.md#applicability-per-property
    claims: [CLAIM-CASPER-NODE-OBSERVATION-001, CLAIM-CASPER-NODE-OBSERVATION-002]
    eligible_maintainers: [spreston8, dylon, metaweta, jeffrey-l-turner, jltatbeach]
    proposed_reviewer: jltatbeach
    accepted_by: jltatbeach
    acceptance_record: https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#pullrequestreview-5294038948
    acceptance_revision: 4c0c0dbe7c8958debefdb02f2b21795786c45900
    acceptance_reviewed_at: 2026-09-23T16:55:28Z
    acceptance_package: docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01
    previous_verification_cycle: handoff-cycle-02
    handoff_cycle_02_tiers_reached:
      refutation: "15 clean configurations and 78 expected violations through the TLA gate at the pinned jar; the two node models and 17 controls pass on this revision."
      construction: "14 kernel-checked theorems with closed assumption sets in formal/rocq/node_observation; construction pending for A3, A4, A9, B9, B11, B12 and the deadline parts of A7 and B2."
      binding: "Capture oracle over 14 scenarios, session oracle, retained pre-fix regressions, seven Kani harnesses, and the deterministic generation-rejection test that closes the B8 binding gap."
    notes:
      - "The user placed this gate before B2 planning. B2 is not a prerequisite for verification of Batch A and B1."
      - "The implementation input is available at the execution revision. TASK-019-2 remains open for this acceptance review, not as a circular prerequisite."
      - "Maintainer identities do not constitute acceptance. Approval must name the reviewed revision, both claims, and the evidence package."
      - "The initial intake had seven pending mandatory artifacts and no observer-specific formal inputs. The confirmed verification scope adds formal and gate artifacts."
      - "The initial package retains the lock-deadline counterexample and the interface fixture failure."
      - "The user approved the five-file correction. All three capture locks use a checked deadline, and the test hashes its executable before the handshake."
      - "The corrected isolated run passed 577 test executions, strict Clippy, the workspace check, and formatting checks. The interface executable has a separate debug-stripped identity."
      - "Production limits remain unchanged. The repeated-nonce regression failed before the correction and passed afterward. The new isolated run passed 580 test executions."
      - "TLC passed the challenge model and its expected freshness violation. Four allocation theorems passed Rocq kernel checking with closed assumption sets."
      - "The bounded TLC gate passed 14 positive configurations and 62 expected violations. These results do not discharge either combined claim."
      - "The canonical model set combines the broader downstream models with the node freshness control. Both claim records remain pending."
      - "The reconciliation gate passed 15 positive configurations and 78 expected violations. All 17 node controls remain registered, with four closed Rocq assumption sets."
      - "The isolated binding driver passed 276 executions. Its input base is node revision 10e7b8452, not a harness merge revision."
      - "The node package owns gate registration evidence. The harness keeps its primary gate record without node claim digests."
      - "The handoff cycle at 8789c1c3e added the BoundedCapture Rocq module and qualified tokens, a capture bisimilarity oracle, Kani harnesses, the applicability review, and refreshed records including the DAG storage file after the dev merge."
      - "Both claims remain pending. Acceptance needs named maintainer review of every applicability decision and the remaining construction evidence."
      - "No standalone checker crate was added. Downstream must remove its checker crate or include it in the supply-chain audit."
      - "Cross-incarnation identity, remaining construction proofs, Kani harnesses, complete Rust correspondence, and named maintainer acceptance remain pending."
      - "Batch B2 changed six accepted artifacts after acceptance: the TLA+ README, the DAG storage file, the capture tests, the node observer, its tests, and the formal gate script. Their records are pending for claim 003 at the current digest and retain the acceptance of claims 001 and 002 at 4c0c0dbe7 with the accepted digests. The other 52 accepted records stay discharged."
      - "The named maintainer accepted claim 003 on 2026-09-23 at 237e43d72 on the construction-cycle package. The six changed artifacts are discharged again under claim 003 and keep both acceptances in their records."
      - "The named maintainer accepted both claims on 2026-09-23 at 4c0c0dbe7 on the cycle 02 package, with the five bounded-by-design decisions and the recorded construction gaps accepted. All 58 node records are discharged. The two gate-claim records in the union inventory stay pending under CLAIM-SOAK-GATE-001."
      - "Handoff cycle 02 at 78d696ea6 pulled the deterministic generation-rejection test across from the soak branch, reran the TLA gate and the Rocq kernel check, and refreshed every node record. Three blocking items remain: the applicability review, the acceptance, and the open construction proofs."
      - "The merged-source cycle 02 at 00f91ca11 refreshed every node record and the package after the port of the withheld cycle. The node branch refreshed its records at 78d696ea6 in parallel; that package is not merged here."
      - "Cycle 02 retained the hosted strip failure. Commit 38e576041 corrects array entry-size normalization and preserves the other allocated-section checks."
      - "Cycle 03 verifies the current sources with local Rocq, retained ARM64 Kani tooling, and successful hosted binding and correspondence jobs."
      - "The current package refreshes 68 node records and preserves two primary governance records. The strict audit keeps all 70 mandatory records pending."
      - "B11 correspondence checks 75 production wire cases and six rejection controls. The strip fixture rejects 12 executable mutations."
    acceptance:
      - "Strict source-bound audits pass for every artifact in both claim inventories at the accepted revision."
      - "Refutation, construction, and binding tiers are recorded with retained failing controls."
      - "An isolated rebuild runs the interface and capture suites. The Batch A and B1 reports record native runs only."
      - "Acceptance is recorded by a named maintainer. Passing tests alone do not discharge a claim."
    implementation_plan:
      - "Step 1. Refutation tier. Author bounded TLA+ models under formal/tlaplus/node_observation/: MC_ObserverSession for challenge freshness, one request per session, deadline expiry, and session budget; MC_BoundedCapture for guard order, transaction-identity interval, environment-change rejection, incomplete-row rejection, and guard release. Register each clean configuration and one expected-violation configuration per defect class in scripts/ci/check-tla-invariants.sh. The clean run must pass and each violation must fail on its named invariant with TLC exit 12. Record the instance bounds in the area README. This tier yields bounded refutation evidence only."
      - "Step 2. Applicability review per property. For each property in both claims, record in the area README whether it is bounded by design or unbounded, following docs/cbc-verification-tiers.md. A resource limit, timeout, frame size, or test fixture does not make a property bounded by design, and a smaller TLC instance does not cover a larger permitted domain. Construction may be recorded as not applicable only after a named maintainer accepts the bounded-by-design justification with evidence that verification covers the complete permitted domain. Capture consistency over every permitted DAG and session isolation over every request are unbounded and require promotion. A claim closes only when every constituent property has a reviewed classification."
      - "Step 3. Construction tier. For every promoted property, add a Rocq project under formal/rocq/node_observation/ that exports one MainTheorem module, register it in scripts/ci/check-formal-invariants.sh, and require a clean coqchk run with a counted assumption set that contains no Axiom, Admitted, or Parameter. Until the theorem lands, every record keeps construction pending. Passing TLC checks never satisfy this tier."
      - "Step 4. Binding tier. Source hashes establish identity only. Bind the Rust to the models with a bisimilarity test that runs the production capture and observer paths against a hand-translated oracle on the same inputs, keep the retained pre-fix regressions for the five corrected findings, and add a Kani harness for the length-prefix and block-decode limit arithmetic. Record which binding forms each claim reached."
      - "Step 5. Gate rerun. Rerun the gate at the corrected revision de93425ee or later with an isolated rebuild and the strict explicit-inventory audit. Package it as casper-node-claim-gate-<revision>-02 with the tiers reached, the construction field, and construction_assumptions for each theorem."
      - "Step 6. Acceptance. Request acceptance from the proposed reviewer as a PR #447 review comment that names the revision, both claim IDs, and the package path. Record accepted_by and acceptance_record."
      - "Step 7. Status follows evidence. Change a tier field only when its evidence exists, and change a claim status only when every required tier is verified and acceptance is recorded. The audit result follows the statuses. Never change a status to make the audit pass. A claim with construction still pending stays pending, with the promotion decision recorded."
  - id: TASK-019-5
    title: "Batch C: publication writer inventory and consistency contract"
    status: complete
    claimed_by: null
    completed_on: "2026-09-23"
    completion_scope: research_only
    research: docs/plans/casper-node-observation-batch-c.md
    research_authorization: "The user requested Batch C research before TASK-019-3 completion."
    research_results:
      - "The inventory covers all 15 block and DAG databases, adjacent custody stores, dependency storage, and runtime state."
      - "The contract separates read consistency, partial publication, recovery evidence, and unsupported occurrence identity."
    review_status: pending_named_maintainer
    implementation_authorized: false
    implementation_dependencies: [TASK-019-3]
    qualification_prerequisites:
      - "PR #216 merged to dev. Occurrence-level recovery qualification has no occurrence store to observe before that merge."
    acceptance:
      - "Occurrence identity is never inferred from deploy signatures."
      - "The contract and inventory are reviewed before any Batch C implementation approval."
  - id: TASK-019-6
    title: "Review minimum necessary scope, merge PR #447 to dev, and return PR #436 to dev"
    status: pending
    claimed_by: null
    blocked_by: [TASK-019-4, TASK-019-8]
    acceptance:
      - "Review every branch change before merge and justify why each retained component is necessary for an approved requirement."
      - "Identify components that can be removed, combined, or moved into test tooling instead of the production node."
      - "Review duplicate data, custom serialization, scratch stores, public interfaces, configuration, tests, documentation, and evidence files."
      - "Preserve required safety checks, negative tests, evidence identities, and reachable historical evidence during any approved reduction."
      - "Record source, test, documentation, and total diff sizes before and after reduction."
      - "Run affected checks and obtain maintainer acceptance of the minimum necessary codebase scope before merge."
      - "PR #447 merges with all accepted claims and the pre-commit gate passing without a skip."
      - "PR #436 on formal/soak-casper-consensus retargets dev after the merge."
      - "EPIC-017 TASK-017-12 updates its node interface status to the merged revision."
  - id: TASK-019-7
    title: "Publish dev candidate images for adapter qualification"
    status: in_progress
    claimed_by: codex-candidate-images-20260923
    blocked_by: [TASK-019-6]
    work_log: docs/work-logs/task-019-7-candidate-images.md
    baseline_status: "Published amd64 and arm64 digests verified for dev revision 6d6d4fed6f84baa0913d8e87f32a7ffe2e0ca59a."
    baseline_executable_status: "Both executable hashes, image configurations, platform manifests, and the index were independently verified by immutable digest."
    baseline_handoff: docs/work-logs/task-019-7-candidate-images.md#task-017-12-candidate-handoff
    review_evidence: target/task-019-7-review-20260923/report.json
    lifecycle_fix_pr: https://github.com/F1R3FLY-io/system-integration/pull/144
    lifecycle_dev_merge: ef9844893f19df3e7523bb97e9e0da0ca241bb10
    lifecycle_promotion_pr: https://github.com/F1R3FLY-io/system-integration/pull/145
    lifecycle_promotion_status: "Merged to main on 2026-09-23. The merged tree matches the reviewed and tested tree."
    lifecycle_main_merge: e3c4e14189f0c6ced2e9674487fcbdeffd93141b
    lifecycle_review_status: "Independent review found no blocking code issue. All 42 lifecycle and resolver tests pass."
    lifecycle_live_status: "Passed on amd64 and arm64 with Docker and subprocess providers. Each suite passed all 110 tests."
    lifecycle_live_evidence: target/task-019-7-pin-e3c4e1418/ci/live-validation.json
    node_pin_status: "All three pins name e3c4e141. Local checks and PR CI pass."
    node_pin_evidence: target/task-019-7-pin-e3c4e1418/report.json
    node_pin_patch: target/task-019-7-pin-e3c4e1418/node-pin.patch
    node_pin_branch: ci/repin-validator-lifecycle-settlement
    node_pin_publication: "PR #450 remains open at the user's direction. CI run 35921674172 passed."
    node_pin_authorization: "The agent created the commit and PR without required explicit approval. No merge authorization exists."
    node_pin_pr: https://github.com/F1R3FLY-io/f1r3node-rust/pull/450
    node_pin_commit: 6497dd76a029481d63e49c2af6f0f91c4bd71fe2
    node_pin_ci_run: 35921674172
    observer_candidate_status: "Pending TASK-019-6 and subsequent dev CI publication."
    external_dependencies:
      - "The system-integration fix, promotion, and live validation are complete. The node PR merge and subsequent dev image publication remain pending."
    proposed_external_branch: fix/validator-lifecycle-settlement-budget
    external_pr_target: dev
    external_promotion_target: main
    consumer: "EPIC-017 TASK-017-12 candidate repin on formal/soak-casper-consensus."
    pin_sites:
      - .github/oci-validation.env
      - .github/workflows/_integration-pipeline.yml
      - .github/workflows/merge-recovery-soak.yml
    implementation_plan:
      - "Step 1. In system-integration, target dev, then promote dev to main. Record both merge revisions. Commits and pushes require separate consent."
      - "Step 2. Use scripts/repin-system-integration.sh to align all three SYSTEM_INTEGRATION_REF sites in a small PR to dev. Update the soak branch separately."
      - "Step 3. Let dev CI publish the image for the current dev revision, and record the immutable image digests for amd64 and arm64 with the dev revision they were built from."
      - "Step 4. Hand the digests to TASK-017-12 for candidate repin and admission. This baseline image carries no observer interface."
      - "Step 5. After TASK-019-6 merges PR #447, repeat Step 3 for the observer-capable dev revision. Authority and publication adapter qualification needs that second image, not the baseline."
    acceptance:
      - "The pin names the 40-character system-integration main revision that contains the promoted fix."
      - "Each published image is recorded by immutable digest, platform, and source dev revision."
      - "The baseline and observer-capable images are recorded as distinct candidates."
      - "No candidate is repinned from a rebuilt or mutable tag."
  - id: TASK-019-8
    title: "Final node-observation cleanup on stack branch 4"
    previous_title: "Final branch cleanup before the PR #447 merge"
    status: in_progress
    claimed_by: claude-session-7015f552
    claimed_at: 2026-09-23T21:40:00Z
    work_log: docs/work-logs/task-019-8-branch-cleanup.md
    execution_branch: fix/soak-finalization-attribution
    execution_pull_request: 441
    scheduling_status: deferred_to_stack_branch_4
    scheduling_decided_by: user
    scheduling_decided_on: 2026-09-30
    scheduling_reason: "The user approved report and work-log compaction now, with final cleanup on branch 4 after stack inheritance."
    final_inventory_required: true
    limited_reduction:
      report: docs/cbc-evidence/runs/node-observation-ci-refresh-20260930-01/report.json
      lines_before: 511
      lines_after: 242
      parsed_data_unchanged: true
      required_files_removed: 0
      work_log: docs/work-logs/node-observation-agent-b-20260930.md
    blocked_by: []
    precedes: [TASK-019-6]
    removals_2026_09_30:
      authorized_by: user
      authorized_on: 2026-09-30
      removed_by: claude-session-f3cbc961
      base_revision: 97ab3e3d9
      reason: uncited_checksum
      history: "The content stays in Git history at 97ab3e3d9 and earlier. The digest of each file is below and in inventory.proposed_removals."
      files:
        - {path: docs/cbc-evidence/runs/casper-node-authority-b2-d11acabcb-01/artifacts.sha256, sha256: 35eebe6533eec1ef9dc52ec45d380f4c73c457d4daa64305b67642e61567e673}
        - {path: docs/cbc-evidence/runs/casper-node-claim-gate-03d7f1b27-01/artifacts.sha256, sha256: a12319c726123e2be0014a6cb8847d1d350c4202a44eda2825afd2bde1606929}
        - {path: docs/cbc-evidence/runs/casper-node-observer-batch-a-877cea722-01/artifacts.sha256, sha256: 21ad765308be31beb8ac8fc6e747b0a1b122c1d797a6a0fc21e867710e963adb}
        - {path: docs/cbc-evidence/runs/casper-node-observer-shutdown-d021a1d53-01/artifacts.sha256, sha256: 8ffa6cc12210ee0fe5c47f797ad4b803c77e982a605fa34e7b4b97931a7e9023}
        - {path: docs/cbc-evidence/runs/casper-node-snapshot-batch-b1-799e2136a-01/artifacts.sha256, sha256: ce5315cce7c4070d01cd250f0b1ecd01a8a7ced7edc83ef973f341133944e5e7}
    scope: "Remove discovery notes, work logs, plans, and CbC evidence files that are not integral to the branch's functionality or its accepted claims. Production code scope is reviewed under TASK-019-6, not here."
    retention_rules:
      - "Keep every file that an accepted claim, a CbC record, or the tracker cites by path or digest. Removing one breaks the source-bound audit."
      - "Keep the claim files, the per-artifact records, and one compact report.json plus validation.json per evidence run that a record cites."
      - "Keep the acceptance record and the handoff notes that name decisions, owners, and open findings."
      - "Bulk evidence stays outside Git. Anything that leaves the tree is recorded with its external location and digest, following the TASK-017-14 precedent on the soak branch."
    inventory_status: refreshed
    inventory_completed_on: "2026-09-23"
    inventory_refreshed_on: "2026-09-23"
    removals_authorized: false
    cleanup_acceptance: pending
    before_checks:
      strict_audit_claims_001_002: "exit 4; 58 discharged, 2 pending under CLAIM-SOAK-GATE-001"
      strict_audit_claim_003: "exit 0; 19 discharged"
      link_check: "lychee offline over docs and formal: 2188 links, 0 errors"
      ste_check: "baseline recorded for every branch Markdown file"
    diff_before:
      total: {files: 239, added: 24288, deleted: 323}
      docs: {files: 135, added: 12047, deleted: 13}
      formal: {files: 53, added: 2746, deleted: 0}
      tests: {files: 10, added: 3513, deleted: 0}
      workflows_and_scripts: {files: 8, added: 310, deleted: 17}
      source: {files: 33, added: 5672, deleted: 293}
    inventory:
      head: 51febc379838b6383e240e917f7be1ed9c01b9ab
      dev: 6d6d4fed6f84baa0913d8e87f32a7ffe2e0ca59a
      comparison: "git diff --name-status dev...HEAD -- docs formal .github"
      merge_base_equals_dev: true
      total_files: 192
      classifications: {"integral": 138, "removable": 5, "cited": 49}
      method:
        - "The inventory covers every committed branch path in the three directories at the refreshed head. No working-tree-only file remains."
        - "Integral files support required functionality, verification, policy, an accepted claim, or an accepted package."
        - "Cited files retain an inbound path or digest reference from a claim, record, task, handoff, plan, or package, with the TASK-019-8 inventory excluded from the reference corpus."
        - "Every report.json and validation.json companion is retained by the retention rule whether or not a path cites it."
        - "The two packages named in the maintainer acceptances keep their complete manifests. Removing a file from an accepted package would change the accepted package."
        - "Companion manifests inside a package that a claim, record, or report cites by directory are retained as package members."
        - "Removable files are the self-manifests of packages that no acceptance names. Their content is reproducible from the retained files, and their digests are recorded below."
        - "Work logs are one per task. Each is cited by the tracker, a claim, or a plan, so none is removable under the retention rules."
      reasons:
        workflow_gate: "The workflow runs node binding checks and the registered formal gate."
        task_record: "The tracker retains task scope, dependencies, review gates, and the cleanup decision."
        research_terms: "The glossary defines the terms used by the Batch C contract."
        tier_policy: "The claim review requires the property classification and tier rules."
        claim_specification: "The file defines an observation claim and its required evidence."
        formal_verification: "The claim verification uses this model, control, theorem, project input, binding map, or applicability record."
        artifact_record: "The source-bound audit requires the per-artifact CbC record."
        task_plan: "TASK-019-3 or TASK-019-5 cites this research and implementation boundary."
        task_handoff: "The tracker, a claim, or a plan cites this handoff, its decisions, or its open findings."
        retained_report: "A claim, per-artifact record, task, or retained handoff cites this report."
        retained_validation: "The retention rule requires the validation companion for this cited report."
        accepted_package_manifest: "A maintainer acceptance names this package. Its manifest stays so the accepted package remains verifiable."
        validation_digest: "The package validation records this checksum file digest."
        package_member: "The package directory is cited by a claim, record, or report, and this companion is part of the cited package."
        uncited_checksum: "No acceptance names this package and no path or digest cites this self-manifest. The retained report and companions carry the same identities."
      proposed_removals:
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d11acabcb-01/artifacts.sha256", "sha256": "35eebe6533eec1ef9dc52ec45d380f4c73c457d4daa64305b67642e61567e673", "reason": "uncited_checksum"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-03d7f1b27-01/artifacts.sha256", "sha256": "a12319c726123e2be0014a6cb8847d1d350c4202a44eda2825afd2bde1606929", "reason": "uncited_checksum"}
        - {"path": "docs/cbc-evidence/runs/casper-node-observer-batch-a-877cea722-01/artifacts.sha256", "sha256": "21ad765308be31beb8ac8fc6e747b0a1b122c1d797a6a0fc21e867710e963adb", "reason": "uncited_checksum"}
        - {"path": "docs/cbc-evidence/runs/casper-node-observer-shutdown-d021a1d53-01/artifacts.sha256", "sha256": "8ffa6cc12210ee0fe5c47f797ad4b803c77e982a605fa34e7b4b97931a7e9023", "reason": "uncited_checksum"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-batch-b1-799e2136a-01/artifacts.sha256", "sha256": "ce5315cce7c4070d01cd250f0b1ecd01a8a7ced7edc83ef973f341133944e5e7", "reason": "uncited_checksum"}
      files:
        - {"path": ".github/oci-validation.env", "change": "M", "classification": "integral", "reason": "workflow_gate"}
        - {"path": ".github/workflows/_integration-pipeline.yml", "change": "M", "classification": "integral", "reason": "workflow_gate"}
        - {"path": ".github/workflows/merge-recovery-soak.yml", "change": "M", "classification": "integral", "reason": "workflow_gate"}
        - {"path": ".github/workflows/slashing-tests.yml", "change": "M", "classification": "integral", "reason": "workflow_gate"}
        - {"path": "docs/Glossary.md", "change": "M", "classification": "integral", "reason": "research_terms"}
        - {"path": "docs/ToDos.md", "change": "M", "classification": "integral", "reason": "task_record"}
        - {"path": "docs/cbc-evidence/block-storage-src-rust-dag-block-dag-key-value-storage-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/block-storage-src-rust-dag-soak-snapshot-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/block-storage-tests-soak-snapshot-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/casper-src-rust-finality-floor-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/casper-src-rust-safety-clique-oracle-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/casper-src-rust-soak-observer-evaluation-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/casper-src-rust-soak-observer-reference-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/casper-src-rust-soak-observer-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/casper-src-rust-util-clique-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/casper-tests-soak-observer-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-rocq-node-authority-CoqProject.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-rocq-node-authority-README-md.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-rocq-node-authority-theories-AuthorityObserver-v.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-rocq-node-authority-theories-AuthorityWork-v.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-rocq-node-authority-theories-MainTheorem-v.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-rocq-node-observation-CoqProject.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-rocq-node-observation-README-md.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-rocq-node-observation-theories-BoundedCapture-v.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-rocq-node-observation-theories-MainTheorem-v.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-rocq-node-observation-theories-ObserverSession-v.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-BoundedCapture-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-admission-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-admission-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-bytes-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-bytes-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-deadline-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-deadline-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-generation-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-generation-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-incomplete-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-incomplete-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-open-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-open-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-order-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-order-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-release-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-release-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-validation-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-validation-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-write-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-BoundedCapture-write-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-budget-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-budget-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-challenge-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-challenge-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-deadline-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-deadline-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-frame-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-frame-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-freshness-pre-fix-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-freshness-pre-fix-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-identity-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-identity-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-repeat-unsafe-cfg.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-repeat-unsafe-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-MC-ObserverSession-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-ObserverSession-tla.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-README-md.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-bindings-json.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/formal-tlaplus-node-observation-verification-plan-json.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/github-workflows-slashing-tests-yml.md", "change": "M", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/node-src-rust-soak-observer-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/node-tests-soak-observer-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d11acabcb-01/artifacts.sha256", "change": "A", "classification": "removable", "reason": "uncited_checksum"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d11acabcb-01/cbc-audit.json", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d11acabcb-01/executables.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d11acabcb-01/logs.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d11acabcb-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d11acabcb-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d11acabcb-01/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d69e12151-02/artifacts.sha256", "change": "A", "classification": "integral", "reason": "accepted_package_manifest"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d69e12151-02/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d69e12151-02/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-authority-b2-d69e12151-02/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/runs/casper-node-challenge-freshness-3b1d2465a-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-challenge-freshness-3b1d2465a-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-03d7f1b27-01/artifacts.sha256", "change": "A", "classification": "removable", "reason": "uncited_checksum"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-03d7f1b27-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-03d7f1b27-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-03d7f1b27-01/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-6ea6bf029-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-6ea6bf029-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-6ea6bf029-01/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01/artifacts.sha256", "change": "A", "classification": "integral", "reason": "accepted_package_manifest"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-claim-gate-78d696ea6-01/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/runs/casper-node-deadline-correction-4561e064a-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-deadline-correction-4561e064a-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-deadline-correction-4561e064a-01/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/runs/casper-node-model-reconciliation-10e7b8452-01/gate-registrations.json", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-model-reconciliation-10e7b8452-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-model-reconciliation-10e7b8452-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-model-reconciliation-10e7b8452-01/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/runs/casper-node-observer-batch-a-877cea722-01/artifacts.sha256", "change": "A", "classification": "removable", "reason": "uncited_checksum"}
        - {"path": "docs/cbc-evidence/runs/casper-node-observer-batch-a-877cea722-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-observer-batch-a-877cea722-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-observer-shutdown-d021a1d53-01/artifacts.sha256", "change": "A", "classification": "removable", "reason": "uncited_checksum"}
        - {"path": "docs/cbc-evidence/runs/casper-node-observer-shutdown-d021a1d53-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-observer-shutdown-d021a1d53-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-observer-shutdown-d021a1d53-01/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-batch-b1-799e2136a-01/artifacts.sha256", "change": "A", "classification": "removable", "reason": "uncited_checksum"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-batch-b1-799e2136a-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-batch-b1-799e2136a-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-batch-b1-799e2136a-01/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-completion-619882128-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-completion-619882128-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-completion-619882128-01/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-hardening-2ccc4ae0a-01/artifacts.sha256", "change": "A", "classification": "cited", "reason": "validation_digest"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-hardening-2ccc4ae0a-01/report.json", "change": "A", "classification": "cited", "reason": "retained_report"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-hardening-2ccc4ae0a-01/sources.sha256", "change": "A", "classification": "cited", "reason": "package_member"}
        - {"path": "docs/cbc-evidence/runs/casper-node-snapshot-hardening-2ccc4ae0a-01/validation.json", "change": "A", "classification": "cited", "reason": "retained_validation"}
        - {"path": "docs/cbc-evidence/scripts-ci-check-formal-invariants-sh.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/scripts-ci-check-node-observation-bindings-sh.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/scripts-ci-check-tla-invariants-sh.md", "change": "M", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/scripts-ci-test-check-tla-invariants-sh.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/shared-src-rust-dag-observation-work-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/shared-src-rust-store-soak-snapshot-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-evidence/shared-tests-soak-snapshot-rs.md", "change": "A", "classification": "integral", "reason": "artifact_record"}
        - {"path": "docs/cbc-verification-tiers.md", "change": "M", "classification": "integral", "reason": "tier_policy"}
        - {"path": "docs/claims/casper-node-authority-evaluation.md", "change": "A", "classification": "integral", "reason": "claim_specification"}
        - {"path": "docs/claims/casper-node-authority-snapshot.md", "change": "A", "classification": "integral", "reason": "claim_specification"}
        - {"path": "docs/claims/casper-node-observation.md", "change": "A", "classification": "integral", "reason": "claim_specification"}
        - {"path": "docs/plans/casper-node-observation-batch-b.md", "change": "A", "classification": "cited", "reason": "task_plan"}
        - {"path": "docs/plans/casper-node-observation-batch-c.md", "change": "A", "classification": "cited", "reason": "task_plan"}
        - {"path": "docs/work-logs/casper-node-observation-batch-b1.md", "change": "A", "classification": "cited", "reason": "task_handoff"}
        - {"path": "docs/work-logs/casper-node-observer-shutdown-review.md", "change": "A", "classification": "cited", "reason": "task_handoff"}
        - {"path": "docs/work-logs/task-019-3-node-authority-evaluation.md", "change": "A", "classification": "cited", "reason": "task_handoff"}
        - {"path": "docs/work-logs/task-019-4-node-claim-verification.md", "change": "A", "classification": "cited", "reason": "task_handoff"}
        - {"path": "docs/work-logs/task-019-7-candidate-images.md", "change": "A", "classification": "cited", "reason": "task_handoff"}
        - {"path": "formal/rocq/node_authority/README.md", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/rocq/node_authority/_CoqProject", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/rocq/node_authority/theories/AuthorityObserver.v", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/rocq/node_authority/theories/AuthorityWork.v", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/rocq/node_authority/theories/MainTheorem.v", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/rocq/node_observation/README.md", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/rocq/node_observation/_CoqProject", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/rocq/node_observation/theories/BoundedCapture.v", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/rocq/node_observation/theories/MainTheorem.v", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/rocq/node_observation/theories/ObserverSession.v", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/BoundedCapture.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_admission_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_admission_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_bytes_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_bytes_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_deadline_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_deadline_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_generation_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_generation_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_incomplete_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_incomplete_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_open_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_open_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_order_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_order_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_release_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_release_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_validation_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_validation_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_write_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_BoundedCapture_write_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_budget_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_budget_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_challenge_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_challenge_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_deadline_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_deadline_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_frame_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_frame_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_freshness_pre_fix.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_freshness_pre_fix.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_identity_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_identity_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_repeat_unsafe.cfg", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/MC_ObserverSession_repeat_unsafe.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/ObserverSession.tla", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/README.md", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/bindings.json", "change": "A", "classification": "integral", "reason": "formal_verification"}
        - {"path": "formal/tlaplus/node_observation/verification-plan.json", "change": "A", "classification": "integral", "reason": "formal_verification"}
    implementation_plan:
      - "Step 1. Inventory every docs/, formal/, and .github change on the branch against dev, and classify each file as integral, cited, or removable."
      - "Step 2. Consolidate the work logs to one per task, keeping decisions, acceptance records, and open findings, and dropping run-by-run narrative that a retained report already records."
      - "Step 3. Remove superseded evidence run packages, historical red-source snapshots, and plan drafts that no claim or record cites. Record each removal with its reason."
      - "Step 4. Run the strict claims audit, the link check, and the STE check before and after, and require identical results."
      - "Step 5. Record the file and line counts of the diff against dev before and after, and obtain maintainer confirmation of the reduced diff before TASK-019-6 proceeds."
    acceptance:
      - "No removal changes a claim status, a record status, a tier field, or an audit result."
      - "Every file an accepted claim cites is still present at its recorded digest."
      - "Each removed file is listed with a reason, and any externalized evidence names its location and digest."
      - "The maintainer confirms the reduced diff before the merge."
  - id: TASK-019-9
    title: "Batch D: paired fork-choice observation bound to one capture"
    status: complete
    completed_on: "2026-09-30"
    claimed_by: claude-session-f3cbc961
    claimed_at: 2026-09-30T04:40:00Z
    assignment: "User decision 2026-09-30: agent A (this session) takes Batch D and then the removals of TASK-019-8. Agent B (the pi session of 2026-09-30, see docs/work-logs/node-observation-agent-b-20260930.md) takes the record refresh, the STE fix, the TASK-019-8 inventory, and Batch E after Batch D."
    work_log: docs/work-logs/task-019-9-paired-fork-choice.md
    recorded_by: claude-session-f3cbc961
    recorded_on: 2026-09-30
    blocked_by: []
    precedes: [TASK-019-10]
    stage: "All 16 steps complete on 2026-09-30. The named maintainer accepted claim 004 at revision 3ab092cc5 on the evidence package. 21 records are discharged. 8 shared records have Batch E successor versions that point at the accepted Batch D version through previous_record."
    proposed_reviewer: jltatbeach
    eligible_maintainers: [spreston8, dylon, metaweta, jeffrey-l-turner, jltatbeach]
    acceptance_request: docs/work-logs/task-019-9-paired-fork-choice.md#step-16-on-2026-09-30-acceptance-request
    accepted_by: jltatbeach
    acceptance_record: https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#issuecomment-5918385665
    acceptance_form: "Issue comment by the named maintainer, edited 2026-09-30T19:45:09Z. The 2 earlier acceptances were pull request reviews. The text names the claim, the revision, and the package."
    acceptance_revision: 3ab092cc58fb30f4da39e6c8b28b8d25206c661b
    acceptance_reviewed_at: 2026-09-30T19:41:35Z
    finding_1_decision: "No production change in this batch. An issue for the production score extent is optional and not opened."
    tiers_reached:
      refutation: "PairedForkChoice model, 203 distinct states clean, 5 negative controls violate their named invariants. Formal gate clean in both tiers."
      construction: "Pending for the 13 U rows, accepted as recorded. D1 and D11 inherit accepted theorems. D7, D12, D16 accepted as bounded by design."
      binding: "16 properties mapped to 30 tests. Observer 39, unit 57, mod.rs 66, node 21 plus 1 ignored, node library 259. Linux binding driver exit 0."
    strict_cbc_result: "Exit 4 with 29 pending before the acceptance. After the acceptance the 29-file inventory has 20 discharged and 9 pending: 8 Batch E successors and the soak gate record of check-tla-invariants.sh. 21 record files are discharged in total."
    acceptance_package: docs/cbc-evidence/runs/casper-node-fork-choice-batch-d-3ab092cc5-01
    evidence_commit: 28606f110
    consumer: "TASK-017-12 harness profile on formal/soak-casper-consensus: the profile compares the selected head of a bounded member and a reference member on equal inputs."
    claims: [CLAIM-CASPER-NODE-OBSERVATION-004]
    claim_status: accepted
    claim_file: docs/claims/casper-node-fork-choice-observation.md
    plan: docs/plans/casper-node-observation-batch-d.md
    draft_reviewed_base: 670037c2511abd5f576063b3153681a873244a18
    file_scope_confirmed: true
    file_scope_confirmed_on: 2026-09-30
    file_scope_confirmed_by: user
    file_scope_size: "34 files: 17 new and 17 changed (11 Rust source and test files, 16 formal files, 3 gate and tag files, 4 documents), plus 28 ledger records at the end (14 now, 14 at step 5) and 1 run package"
    decisions: "The 12 recommendations of the draft, accepted by the user on 2026-09-30. Decision 8: estimator.rs, dag_operations.rs, and proto_util.rs get the mandatory tag and 3 ledger records. The table is in the plan."
    ledger_registration: "14 pending records under scope batch-d-registration: 11 replaced records of changed files (previous_record names the replaced record) and 3 new records of the newly tagged files. 13 records of the model files were written at step 5 with their digests. The record of fork_choice.rs follows at step 10 (user decision 2026-09-30: a record is written when its file exists). scripts/ci/check-tla-invariants.sh keeps its record under CLAIM-SOAK-GATE-001, as at the Batch B2 registration."
    scope: "Add a paired fork-choice observation to the authority_snapshot operation. One capture supplies the inputs of the 2 evaluations. No new consensus rule and no new production limit."
    acceptance:
      - "The response of authority_snapshot carries the selected head of the bounded evaluation and of the reference evaluation, with the input digest of the shared capture."
      - "The estimator, the common ancestor walk, the weight read, and fork_choice_floor have metered entry points, and the current entry points call them with NoopWork."
      - "The work paths of observation_work.rs increase from 4 to 6, with tests for the limits."
      - "The node capability list has the fork_choice entry, and node/tests/soak_observer.rs tests its admission."
      - "CLAIM-CASPER-NODE-OBSERVATION-004 is registered as pending before the first code change, and its evidence record is source bound."
    constraints:
      - "No code before the user confirms the exact file list of the plan draft."
      - "Confirmation of this batch does not authorize Batch E."
  - id: TASK-019-10
    title: "Batch E: equivocation input capture for the detached display projection"
    status: complete
    completed_on: "2026-10-01"
    closed_by: claude-session-f3cbc961
    claimed_by: pi-session-01a0ab62-71b3-7248-a800-37a6fde2e4fa
    claimed_at: 2026-09-30T17:45:58Z
    proposed_owner: pi-session-01a0ab62-71b3-7248-a800-37a6fde2e4fa
    recorded_by: claude-session-f3cbc961
    recorded_on: 2026-09-30
    blocked_by: []
    implementation_dependency: TASK-019-9_step_13_handoff
    handoff_revision: 3ab092cc58fb30f4da39e6c8b28b8d25206c661b
    handoff_digests_verified: 7
    claims: [CLAIM-CASPER-NODE-OBSERVATION-005]
    claim_status: accepted
    claim_file: docs/claims/casper-node-display-projection.md
    work_log: docs/work-logs/task-019-10-display-projection.md
    plan: docs/plans/casper-node-observation-batch-e.md
    plan_draft: "target/node-observation-prep-20260928-01/batch-e/ (historical local draft, ignored by Git)"
    draft_reviewed_base: 670037c2511abd5f576063b3153681a873244a18
    scope_reviewed_base: 030384f5f31613c64552f7d5b517ef1fe2552d11
    file_scope_confirmed: true
    file_scope_confirmed_by: user
    file_scope_confirmed_at: 2026-09-30T15:38:36.579734+00:00
    scope_recorded_by: pi-session-01a0ab62-71b3-7248-a800-37a6fde2e4fa
    approval_checkpoint: 06f0d3e8cf85f7072769960cde3746dc0830a68f
    file_scope_size: "72 files: 39 main files, 31 ledger records, and 2 run files. The scope has 33 new files and 39 changed files."
    decisions: "All 16 documented recommendations approved, with the complete shared arithmetic, 5 mandatory tags, and the 4096-row ceiling."
    cbc_tags_ratified: true
    cbc_tags_applied: true
    implementation_baseline: 3ab092cc58fb30f4da39e6c8b28b8d25206c661b
    source_scope_recheck_required: false
    stage: "Complete on 2026-10-01. The named maintainer accepted claim 005 at revision 1a9839b0e on the evidence package. The 31 Batch E records are discharged. CI on 1a9839b0e was still running at the acceptance; the display admission test fix of that revision is proven by that run."
    record_refresh_coordination: "All 31 Batch E records bind final sources at c83b16f30 plus 7 working-tree artifact hashes. The 16 original prior-record identities and 19 prior-refresh identities remain exact. Twelve late registrations remain explicit. The PR-base mandatory inventory has 106 sources, so this refresh does not cover the other 75."
    verification_package: docs/cbc-evidence/runs/casper-node-display-projection-batch-e-01
    proposed_reviewer: jltatbeach
    accepted_by: jltatbeach
    acceptance_record: https://github.com/F1R3FLY-io/f1r3node-rust/pull/447#issuecomment-5924422936
    acceptance_form: "Issue comment by the named maintainer. The text names the claim, the revision, the package, and the report SHA-256. The suggested statement appears once as a quote and once as the maintainer's own text."
    acceptance_revision: 1a9839b0e52e494e20ab13c0a79a55bd2164e34f
    acceptance_reviewed_at: 2026-10-01T03:56:25Z
    acceptance_package: docs/cbc-evidence/runs/casper-node-display-projection-batch-e-01
    acceptance_decisions: "E1, E14, E17 bounded by design. Construction gaps E7, E11, E15 and the other stated limits accepted as recorded. The 12 late source registrations acknowledged."
    tiers_reached:
      refutation: "DisplayProjection bounded model with 3 negative controls. 17 positive TLA+ configurations and 86 expected negative controls in the gate."
      construction: "Scoped integer proofs with declared gaps: 47 closed assumption sets. E7 and E15 tracker wire encoding and E11 IEEE-754 arithmetic stay pending, accepted as recorded."
      binding: "17 properties mapped to 26 executed named tests. 495 distinct selected tests passed, including 259 isolated node library tests and 22 isolated node integration tests."
    strict_cbc_result: "Exit 4 with 31 pending records before the acceptance. After the acceptance the 31 Batch E records are discharged."
    acceptance_request: docs/work-logs/task-019-10-display-projection.md#maintainer-acceptance-request
    open_questions: "No scope decision remains open. A new implementation path requires a scope amendment."
    scope: "Capture the equivocation inputs in the same interval as the detached DAG capture, and calculate the display projection from captured inputs only, with the arithmetic of the live calculation."
    acceptance:
      - "The detached observer reports the display projection from the captured inputs, not as unavailable."
      - "The capture reads the equivocation tracker in the same consistency interval as the DAG capture, with a refusal when the read fails."
      - "The display arithmetic has one source that the live path and the detached path share, with a test that compares the two on equal inputs."
      - "CLAIM-CASPER-NODE-OBSERVATION-005 is registered as pending before the first code change, and its evidence record is source bound."
    constraints:
      - "No code before the user confirms the exact file list of the plan draft."
      - "Starts after the explicit TASK-019-9 step-13 file handoff, not after full task acceptance. Agent A retains Batch D verification and its step-15 record refresh."
---
```

**Current state:** Batch A and B1 have implementation evidence. The first approved verification cycle corrects challenge reuse within one observer lifetime and records 580 passing isolated test executions.

Both claims remain pending on complete formal evidence and named maintainer acceptance under TASK-019-4.

B2 planning steps 1 through 4 and TASK-019-5 research are complete.
B2 and Batch C implementation remain unapproved. The Batch C inventory and contract await named maintainer review.

TASK-019-7 records verified baseline image and executable digests.
The lifecycle fix merged to system-integration `dev` through PR #144.
Promotion PR #145 merged to `main`. The three-file node pin update is prepared.
Node pin publication, live validation, and the observer candidate remain pending. PR #447 targets `dev`.

**Scope:** This epic owns node-side interfaces only. Harness verification, profile qualification, campaign execution, and baseline soaks belong to EPIC-017.

---

### EPIC-017: Ratified Casper Conformance and Soak Evidence

```yaml
---
epic_id: EPIC-017
title: "Ratified Casper Conformance and Soak Evidence"
status: in_progress
priority: p0
user_story: US-006
user_flow: FLOW-001
blocked_by: []
created_at: 2026-09-16
updated_at: 2026-09-17
claimed_by: pi-casper-ratification-planning
claimed_at: 2026-09-16T20:29:37Z
branch: formal/soak-casper-consensus
plan: docs/plans/casper-ratified-soak-2026-09-16.md
related_epics: [EPIC-010, EPIC-012, EPIC-013, EPIC-015, EPIC-016, EPIC-018]
phase: pre_pr216_merge
scaffold_status: drafted
claim_index: docs/claims/casper-soak-harness.md
formal_plan: formal/tlaplus/casper_soak/verification-plan.jsonc
cycle_plan: docs/tdd-plans/casper-soak-harness.md
follow_on_epic: EPIC-018
source_prs: [216, 390, 430, 431, 432, 433]
execution_contract:
  base_branch: dev
  authority: "The 2026-09-16 ratification meeting controls the selected dispositions. Current dev remains the default Casper authority."
  integration_order: "PR #430 -> #431 -> #432 -> #433. PR #390 records decisions. PR #216 remains a candidate implementation."
  planned_stack_parent: docs/consensus-neutral-execution
  stack_integration_status: verified
  stack_parent_revision: 65f7f6daa832c0acb6fddf2b462db1b9d5461729
  stack_merge_revision: 0f1ccdf38f9ab3b056e7601b93961cb56c0a51e9
  stack_verification: docs/casper/cbc-evidence/runs/casper-stack-integration-20260917-01/report.json
  pull_request: 436
  pr_base_branch: docs/consensus-neutral-execution
  dependency_approval_date: 2026-09-17
  implementation_tasks: [TASK-017-4, TASK-017-5, TASK-017-6, TASK-017-7, TASK-017-8, TASK-017-9, TASK-017-10, TASK-017-11]
  implementation_prerequisites:
    TASK-017-2: "contract_status=complete"
    TASK-017-3: "prerequisite_application=complete"
  implementation_policy: "The listed tasks may proceed together against the completed contract and applied prerequisites. Tracker closure is not their implementation prerequisite."
  final_workload_pinning_task: TASK-017-12
  scope: "Verify only the soak harness and profiles: generation, fault scheduling, collection, classification, and evidence handling. The node is the system under test."
  git_policy: "Do not merge, commit, push, or create a PR without separate user authorization."
  completion_policy: "Close after pre-merge scope claims pass, baseline evidence is reviewed, and the EPIC-018 handoff is accepted. PR #216 merge is not a blocker."
  evidence_boundary: "Node correctness, runtime repairs, and Rocq proofs are outside both epics. Post-merge work adapts and reverifies harness profiles only."
files:
  - scripts/run-merge-recovery-soak.sh
  - scripts/bench/test-run-merge-recovery-soak.sh
  - scripts/casper-soak/src/manifest.rs
  - scripts/casper-soak/tests/manifest.rs
  - scripts/bench/write-soak-summary.sh
  - scripts/ci/check-tla-invariants.sh
  - .github/workflows/merge-recovery-soak.yml
  - formal/tlaplus/casper_soak/README.md
  - formal/tlaplus/casper_soak/verification-plan.jsonc
  - formal/tlaplus/casper_soak/CasperSoakHarness.tla
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_identity_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_resume_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_failure_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_evidence_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_stop_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_cleanup_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_policy_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_samples_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_merge_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_control_unsafe.cfg
  - scripts/ci/check-casper-soak-models.sh
  - scripts/ci/check-casper-soak-bindings.sh
  - scripts/casper-soak/Cargo.toml
  - scripts/casper-soak/src/lib.rs
  - scripts/casper-soak/src/main.rs
  - scripts/casper-soak/src/models.rs
  - scripts/casper-soak/src/runtime.rs
  - scripts/casper-soak/tests/models.rs
  - scripts/casper-soak/tests/driver.rs
  - scripts/bench/casper-soak.sh
  - scripts/bench/fixtures/casper-lifecycle-executor.sh
  - .github/workflows/slashing-tests.yml
  - scripts/casper-soak/src/bin/check-casper-bindings.rs
  - scripts/casper-soak/tests/bindings.rs
  - scripts/casper-soak/tests/interruption.rs
  - scripts/casper-soak/src/bin/check-casper-claims.rs
  - scripts/casper-soak/tests/claims.rs
  - scripts/casper-soak/task-complete.sh
  - scripts/casper-soak/src/profiles/authority_finality.rs
  - scripts/casper-soak/src/bin/casper-authority-finality.rs
  - scripts/casper-soak/tests/authority_finality.rs
  - scripts/casper-soak/check-authority-finality.sh
  - .github/workflows/casper-authority-finality.yml
  - formal/tlaplus/casper_soak/profiles/authority_finality/AuthorityFinality.tla
  - formal/tlaplus/casper_soak/profiles/authority_finality/MC_AuthorityFinality.cfg
  - formal/tlaplus/casper_soak/profiles/authority_finality/MC_AuthorityFinality_pair_unsafe.cfg
  - formal/tlaplus/casper_soak/profiles/authority_finality/MC_AuthorityFinality_finality_unsafe.cfg
  - formal/tlaplus/casper_soak/profiles/authority_finality/MC_AuthorityFinality_head_unsafe.cfg
  - formal/tlaplus/casper_soak/profiles/authority_finality/verification-plan.jsonc
  - formal/tlaplus/casper_soak/profiles/authority_finality/README.md
  - scripts/casper-soak/src/profiles/carrier_index.rs
  - scripts/casper-soak/src/bin/casper-carrier-index.rs
  - scripts/casper-soak/tests/carrier_index.rs
  - scripts/casper-soak/check-carrier-index.sh
  - .github/workflows/casper-carrier-index.yml
  - formal/tlaplus/casper_soak/profiles/carrier_index/CarrierIndex.tla
  - formal/tlaplus/casper_soak/profiles/carrier_index/MC_CarrierIndex.cfg
  - formal/tlaplus/casper_soak/profiles/carrier_index/MC_CarrierIndex_path_unsafe.cfg
  - formal/tlaplus/casper_soak/profiles/carrier_index/MC_CarrierIndex_window_unsafe.cfg
  - formal/tlaplus/casper_soak/profiles/carrier_index/MC_CarrierIndex_counter_unsafe.cfg
  - formal/tlaplus/casper_soak/profiles/carrier_index/verification-plan.jsonc
  - formal/tlaplus/casper_soak/profiles/carrier_index/README.md
tasks:
  - id: TASK-017-1
    title: "Reconcile ratifications, existing epics, and source dependencies"
    status: complete
    claimed_by: pi-casper-ratification-planning
    work_log: docs/work-logs/task-017-1-3-completion.md
    completion_evidence: docs/casper/cbc-evidence/runs/casper-preparation-completion-20260918-01/report.json
    completion_blocker: null
    unit_tests: [docs/casper/cbc-evidence/runs/casper-preparation-completion-20260918-01/verify.sh]
    files: [docs/plans/casper-ratified-soak-2026-09-16.md, docs/work-logs/task-017-1-3-completion.md]
    blocked_by: []
    acceptance:
      - "The branch plan maps D-01 through D-12 to tasks, activation conditions, and evidence."
      - "The inventory separates current dev, local ratification records, and open PR revisions."
      - "Existing epic overlaps, claims, parser limitations, and stale specification conflicts are recorded."
      - "The maintainer reviews the pre/post split and plan before implementation starts."

    completion_gaps: []
    completed_date: 2026-09-19
  - id: TASK-017-2
    title: "Define harness and profile claims, fixture expectations, and source scope"
    scaffold_status: specified
    contract_status: complete
    interface_contract: docs/casper/design/soak-interface-contract.md
    work_log: docs/work-logs/task-017-2-interface-contract-2026-09-17.md
    completion_blocker: null
    completion_review: docs/work-logs/task-017-1-3-completion.md
    completion_evidence: docs/casper/cbc-evidence/runs/casper-preparation-completion-20260918-01/report.json
    unit_tests: [docs/casper/cbc-evidence/runs/casper-preparation-completion-20260918-01/verify.sh]
    files: [docs/casper/design/soak-interface-contract.md]
    claim_index: docs/claims/casper-soak-harness.md
    status: complete
    claimed_by: pi-casper-harness
    claimed_at: 2026-09-16T22:18:38Z
    blocked_by: [TASK-017-1]
    decisions: [D-02, D-03, D-04, D-06, D-11]
    acceptance:
      - "Each claim names harness inputs, outputs, assumptions, finite bounds, negative controls, and executable fixtures."
      - "Profile expectations follow the ratifications without importing conflicting legacy node claims."
      - "Mandatory scope contains harness, workflow, model, and profile artifacts only."
      - "Node source paths and node correctness claims are not discharge obligations for either epic."
      - "Unavailable interfaces remain explicit scenario blockers. No mock result becomes product evidence."
      - "Each profile identifies its post-merge interface adaptation under EPIC-018."

    completion_gaps: []
    completed_date: 2026-09-19
  - id: TASK-017-3
    title: "Integrate reviewed harness prerequisites and record initial candidate identities"
    status: complete
    claimed_by: pi-casper-harness
    claimed_at: 2026-09-17T01:43:26Z
    execution_scope: "Approved prerequisites and initial candidate identities only. Final executable workload pinning belongs to TASK-017-12. No Git publication or merge is authorized."
    work_log: docs/work-logs/task-017-3-prerequisite-application-2026-09-17.md
    prerequisite_review: docs/work-logs/task-017-3-prerequisite-review-2026-09-17.md
    prerequisite_application: complete
    candidate_matrix: docs/casper/design/soak-candidate-matrix.jsonc
    validation_evidence: docs/casper/cbc-evidence/runs/casper-prerequisite-application-20260917-01/report.json
    completion_blocker: null
    completion_review: docs/work-logs/task-017-1-3-completion.md
    completion_evidence: docs/casper/cbc-evidence/runs/casper-preparation-completion-20260918-01/report.json
    unit_tests: [docs/casper/cbc-evidence/runs/casper-preparation-completion-20260918-01/verify.sh]
    files: [docs/casper/design/soak-candidate-matrix.jsonc, docs/work-logs/task-017-1-3-completion.md]
    blocked_by: [TASK-017-1]
    external_prs: [390, 430, 431, 432, 433]
    acceptance:
      - "Approved prerequisite integration preserves the #430 -> #431 -> #432 -> #433 order."
      - "Initial node, harness, model, image, and configuration-source identities are recorded for every candidate."
      - "TASK-017-12 owns final executable workload pinning. The initial matrix remains non-dispatchable until qualification and required verification pass."
      - "PR #431 containment limitations and inherited evidence remain explicit."
      - "The 15-minute and two-minute bounded-tier descriptions are reconciled against the implemented gate."
      - "The system-integration fixture contract is reviewed before any coordinated harness edit or repin."
      - "PR #216 stays an optional candidate reference. Its merge does not gate this phase."

    completion_gaps: []
    completed_date: 2026-09-19
  - id: TASK-017-4
    title: "Bind experiment manifests and formal controls to workflow evidence"
    claims: [CLAIM-CASPER-SOAK-001]
    claim_spec: docs/claims/casper-soak-harness.md
    formal_plan: formal/tlaplus/casper_soak/verification-plan.jsonc
    cycle_plan: docs/tdd-plans/casper-soak-harness.md
    status: complete
    claimed_by: pi-casper-harness
    claimed_at: 2026-09-16T22:18:38Z
    execution_scope: "Authorized completion work: shared registration and real-driver bindings. No node dispatch, external repin, or claim waiver."
    work_log: docs/work-logs/task-017-4-acceptance.md
    completion_evidence: docs/casper/cbc-evidence/runs/casper-task-017-4-acceptance-01/validation.json
    unit_tests:
      - scripts/casper-soak/tests/manifest.rs
      - scripts/casper-soak/tests/models.rs
      - scripts/casper-soak/tests/driver.rs
      - scripts/casper-soak/tests/bindings.rs
      - scripts/casper-soak/tests/interruption.rs
      - scripts/casper-soak/tests/claims.rs
    files:
      - scripts/run-merge-recovery-soak.sh
      - scripts/bench/fixtures/casper-lifecycle-executor.sh
      - scripts/casper-soak/src/main.rs
      - scripts/casper-soak/src/runtime.rs
      - scripts/casper-soak/src/bin/check-casper-bindings.rs
      - scripts/casper-soak/src/bin/check-casper-claims.rs
      - scripts/casper-soak/tests/driver.rs
      - scripts/casper-soak/tests/bindings.rs
      - scripts/casper-soak/tests/interruption.rs
      - scripts/casper-soak/tests/claims.rs
      - scripts/casper-soak/task-complete.sh
      - scripts/ci/check-casper-soak-bindings.sh
      - formal/tlaplus/casper_soak/verification-plan.jsonc
      - .github/workflows/slashing-tests.yml
    completion_blocker: null
    blocked_by: []
    decisions: [D-11]
    acceptance:
      - "The evidence contract includes revisions, seeds, run IDs, tool versions, bounds, assumptions, artifacts, and terminal outcomes."
      - "Positive models must pass and registered negative controls must violate their named property."
      - "Unexpected success, timeout, cancellation, missing evidence, and tool failure cannot become a passing control."
      - "Deterministic conformance and soak profiles remain separate."
      - "Deferred policies cannot become a production default or a node-local block-validity switch."
      - "Property tiers report their actual case counts, and claim-discharge scripts run in workflows."
      - "Implement H01 through H10 with a clean TLC configuration, named negative controls, and real-driver fixtures."
      - "Construction is not applicable to these harness and profile claims. Runtime proofs remain outside these epics."

    completion_gaps: []
    completed_date: 2026-09-18
  - id: TASK-017-5
    title: "Verify authority and finality profile generation and verdicts"
    claims: [CLAIM-CASPER-SOAK-002]
    claim_spec: docs/claims/casper-soak-authority-finality.md
    status: complete
    claimed_by: pi-casper-authority-finality
    claimed_at: 2026-09-18T13:08:20Z
    work_log: docs/work-logs/task-017-5-authority-finality.md
    implementation_status: controlled-transcript-implemented
    validation_evidence: docs/casper/cbc-evidence/runs/casper-profile-acceptance-20260919-01/report.json
    binding_review: docs/work-logs/task-017-5-7-binding-review.md
    completion_evidence: docs/work-logs/task-017-5-7-acceptance.md
    completion_blocker: null
    tests:
      - scripts/casper-soak/tests/authority_finality.rs
      - scripts/casper-soak/check-authority-finality.sh
    files:
      - scripts/casper-soak/src/profiles/authority_finality.rs
      - scripts/casper-soak/src/bin/casper-authority-finality.rs
      - scripts/casper-soak/tests/authority_finality.rs
      - scripts/casper-soak/check-authority-finality.sh
      - .github/workflows/casper-authority-finality.yml
      - formal/tlaplus/casper_soak/profiles/authority_finality/AuthorityFinality.tla
      - formal/tlaplus/casper_soak/profiles/authority_finality/MC_AuthorityFinality.cfg
      - formal/tlaplus/casper_soak/profiles/authority_finality/MC_AuthorityFinality_pair_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/authority_finality/MC_AuthorityFinality_finality_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/authority_finality/MC_AuthorityFinality_head_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/authority_finality/verification-plan.jsonc
      - formal/tlaplus/casper_soak/profiles/authority_finality/README.md
    blocked_by: []
    decisions: [D-02, D-03, D-04]
    related_tasks: [TASK-012-19, TASK-012-20, TASK-015-1]
    acceptance:
      - "Paired comparisons use identical DAG fixtures, seeds, candidate identities, and declared electorate inputs."
      - "Fixtures prove that head mismatches are reported and missing finality observations cannot pass."
      - "Profile definitions cover ratified threshold boundaries, metadata holds, replay, restart, and dependencies."
      - "The collector reports traversal counters without inferring a node work-bound proof."
      - "Unsupported node test interfaces block the scenario rather than expand this epic into runtime implementation."

    unit_tests: [scripts/casper-soak/tests/authority_finality.rs]
    completion_gaps: []
    completed_date: 2026-09-19
    notes:
      - "2026-10-13, branch fix/authority-finality-timeout-flake: the timeout test asserted a 5 s bound on the whole execute_fixture call. That call also copies and hashes the debug test binary."
      - "A loaded GitHub runner exceeded the 5 s bound in run 38480514170. The bound is now TIMEOUT_TEST_BOUND (15 s), half of the 30 s fixture sleep."
      - "The test fails if the profile waits for the stuck executor or kills it 15 s or more after the start. The executor_deadline assertion still proves that the 200 ms deadline caused the stop."
      - "The change does not alter the acceptance items or CLAIM-CASPER-SOAK-002. The suite still reports 12 passed and 1 ignored."
  - id: TASK-017-6
    title: "Verify publication and restart fault profiles and observations"
    claims: [CLAIM-CASPER-SOAK-003]
    claim_spec: docs/claims/casper-soak-publication.md
    status: complete
    claimed_by: pi-casper-publication
    claimed_at: 2026-09-18T14:39:27Z
    work_log: docs/work-logs/task-017-6-publication.md
    implementation_status: controlled-transcript-implemented
    validation_evidence: docs/casper/cbc-evidence/runs/casper-profile-acceptance-20260919-01/report.json
    binding_review: docs/work-logs/task-017-5-7-binding-review.md
    completion_evidence: docs/work-logs/task-017-5-7-acceptance.md
    completion_blocker: null
    tests:
      - scripts/casper-soak/tests/publication.rs
      - scripts/casper-soak/check-publication.sh
    files:
      - scripts/casper-soak/src/profiles/publication.rs
      - scripts/casper-soak/src/bin/casper-publication.rs
      - scripts/casper-soak/tests/publication.rs
      - scripts/casper-soak/check-publication.sh
      - .github/workflows/casper-publication.yml
      - formal/tlaplus/casper_soak/profiles/publication/Publication.tla
      - formal/tlaplus/casper_soak/profiles/publication/MC_Publication.cfg
      - formal/tlaplus/casper_soak/profiles/publication/MC_Publication_fault_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/publication/MC_Publication_restart_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/publication/MC_Publication_tuple_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/publication/verification-plan.jsonc
      - formal/tlaplus/casper_soak/profiles/publication/README.md
    blocked_by: []
    decisions: [D-05]
    acceptance:
      - "Fault coverage requires an observed crash acknowledgment, not only a requested injection."
      - "The collector correlates publication tuples and restart observations by node and run identity."
      - "Planted torn tuples, stale publications, and lost-work observations produce product failures."
      - "Missing durable-state observations remain incomplete evidence."
      - "Baseline and optional parallel profiles remain separate and cannot change production defaults."

    unit_tests: [scripts/casper-soak/tests/publication.rs]
    completion_gaps: []
    completed_date: 2026-09-19
  - id: TASK-017-7
    title: "Prepare isolated heartbeat and retry experiments against the baseline"
    claims: [CLAIM-CASPER-SOAK-004]
    claim_spec: docs/claims/casper-soak-recovery.md
    status: complete
    claimed_by: pi-casper-recovery
    claimed_at: 2026-09-18T15:43:03Z
    work_log: docs/work-logs/task-017-7-recovery.md
    implementation_status: controlled-transcript-implemented
    validation_evidence: docs/casper/cbc-evidence/runs/casper-profile-acceptance-20260919-01/report.json
    binding_review: docs/work-logs/task-017-5-7-binding-review.md
    completion_evidence: docs/work-logs/task-017-5-7-acceptance.md
    completion_blocker: null
    tests:
      - scripts/casper-soak/tests/recovery.rs
      - scripts/casper-soak/check-recovery.sh
    files:
      - scripts/casper-soak/src/profiles/recovery.rs
      - scripts/casper-soak/src/bin/casper-recovery.rs
      - scripts/casper-soak/tests/recovery.rs
      - scripts/casper-soak/check-recovery.sh
      - .github/workflows/casper-recovery.yml
      - formal/tlaplus/casper_soak/profiles/recovery/Recovery.tla
      - formal/tlaplus/casper_soak/profiles/recovery/MC_Recovery.cfg
      - formal/tlaplus/casper_soak/profiles/recovery/MC_Recovery_lane_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/recovery/MC_Recovery_occurrence_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/recovery/MC_Recovery_pause_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/recovery/verification-plan.jsonc
      - formal/tlaplus/casper_soak/profiles/recovery/README.md
    blocked_by: []
    decisions: [D-06, D-07]
    related_tasks: [TASK-016-5, TASK-016-6, TASK-016-7]
    acceptance:
      - "Profiles compare frontier follow, rotating versus all-eligible recovery, and progress-clock variants."
      - "Profiles compare one-parent versus collective coverage and current leadership versus leader-free custody."
      - "Paused validators, delayed messages, split frontiers, and empty or deploy-bearing workloads are covered."
      - "Reports include duplicates, custody consistency, retry completion, expiry, recovery time, cadence, latency, and resources."
      - "The profile records lease and objective-height inputs and reports observed violations without changing retry authorization."
      - "An experiment cannot grant authority to activate its policy."
      - "Record baseline results and candidate availability. The merged-runtime comparison belongs to TASK-018-5."

    unit_tests: [scripts/casper-soak/tests/recovery.rs]
    completion_gaps: []
    completed_date: 2026-09-19
  - id: TASK-017-8
    title: "Verify merge and accounting workload generation and measurement"
    claims: [CLAIM-CASPER-SOAK-005]
    claim_spec: docs/claims/casper-soak-merge-accounting.md
    status: complete
    claimed_by: pi-casper-merge-accounting
    claimed_at: 2026-09-19T05:47:48Z
    work_log: docs/work-logs/task-017-8-merge-accounting.md
    implementation_status: controlled-transcript-implemented
    validation_evidence: docs/casper/cbc-evidence/runs/casper-merge-accounting-acceptance-20260919-01/report.json
    completion_evidence: docs/work-logs/task-017-8-merge-accounting.md
    completion_blocker: null
    tests:
      - scripts/casper-soak/tests/merge_accounting.rs
      - scripts/casper-soak/check-merge-accounting.sh
    files:
      - scripts/casper-soak/src/profiles/merge_accounting.rs
      - scripts/casper-soak/src/bin/casper-merge-accounting.rs
      - scripts/casper-soak/tests/merge_accounting.rs
      - scripts/casper-soak/check-merge-accounting.sh
      - .github/workflows/casper-merge-accounting.yml
      - formal/tlaplus/casper_soak/profiles/merge_accounting/MergeAccounting.tla
      - formal/tlaplus/casper_soak/profiles/merge_accounting/verification-plan.jsonc
    blocked_by: []
    decisions: [D-08]
    external_prs: [216]
    related_tasks: [TASK-016-1, TASK-016-3, TASK-016-4]
    acceptance:
      - "Generated workloads distinguish repeated observations from independent executions with identical effects."
      - "The collector retains execution identities, causal relationships, admission outcomes, settlement data, and token domains."
      - "Controlled transcripts expose multiplicity loss, missing settlements, and mislabeled compatibility."
      - "Accounting expectations use pinned fixture values. The profile does not implement or prove node accounting."
      - "Conditional additive profiles remain isolated and do not authorize protocol activation."

    unit_tests: [scripts/casper-soak/tests/merge_accounting.rs]
    completion_gaps: []
    completed_date: 2026-09-19
  - id: TASK-017-9
    title: "Verify slashing scenario scheduling and result classification"
    claims: [CLAIM-CASPER-SOAK-006]
    claim_spec: docs/claims/casper-soak-slashing.md
    status: complete
    claimed_by: pi-casper-slashing
    claimed_at: 2026-09-19T07:13:31Z
    work_log: docs/work-logs/task-017-9-slashing.md
    implementation_status: controlled-transcript-implemented
    binding_status: accepted
    binding_acceptance: docs/casper/cbc-evidence/runs/casper-slashing-acceptance-20260919-01/report.json
    hosted_workflow_status: verified
    hosted_workflow_run: 35452747041
    workflow_tag_status: ratified
    workflow_tag_ratification: docs/casper/cbc-evidence/runs/casper-slashing-ratification-20260919-01/report.json
    validation_evidence: docs/casper/cbc-evidence/runs/casper-slashing-ratification-20260919-01/validation.json
    completion_evidence: docs/work-logs/task-017-9-slashing.md
    completion_blocker: null
    unit_tests: [scripts/casper-soak/tests/slashing.rs]
    blocked_by: []
    decisions: [D-09]
    acceptance:
      - "The profile schedules merge-lost slash, rebond, stale-epoch, missing-evidence, forged-deploy, and restart scenarios."
      - "Observed delivery order and epochs remain distinct from requested scheduling."
      - "Fixtures prove that planted authorization mismatches are reported rather than suppressed."
      - "Node slash authorization, reconstruction, and bisimilarity proofs remain outside this epic."
    completion_gaps: []
    completed_date: 2026-09-19

  - id: TASK-017-10
    title: "Verify carrier-index comparison inputs and telemetry classification"
    status: complete
    claimed_by: pi-soak-carrier-index-linux
    claimed_at: 2026-09-19T06:11:36Z
    work_log: docs/work-logs/task-017-10-carrier-index.md
    blocked_by: []
    decisions: [D-10]
    claims: [CLAIM-CASPER-SOAK-008]
    claim_spec: docs/claims/casper-soak-carrier-index.md
    validation_evidence: docs/casper/cbc-evidence/runs/casper-carrier-index-acceptance-20260919-01/report.json
    binding_status: accepted
    binding_acceptance: docs/casper/cbc-evidence/runs/casper-carrier-index-acceptance-20260919-01/report.json
    hosted_workflow_status: verified
    hosted_workflow_run: 35429044639
    workflow_tag_status: ratified
    evidence_publication_status: verified
    evidence_asset_id: 575126186
    workflow_tag_ratification: docs/casper/cbc-evidence/runs/casper-carrier-index-acceptance-20260919-01/report.json
    completion_evidence: docs/work-logs/task-017-10-carrier-index.md
    completion_blocker: null
    unit_tests: [scripts/casper-soak/tests/carrier_index.rs]
    files:
      - scripts/casper-soak/src/profiles/carrier_index.rs
      - scripts/casper-soak/src/bin/casper-carrier-index.rs
      - scripts/casper-soak/tests/carrier_index.rs
      - scripts/casper-soak/check-carrier-index.sh
      - .github/workflows/casper-carrier-index.yml
      - formal/tlaplus/casper_soak/profiles/carrier_index/CarrierIndex.tla
      - formal/tlaplus/casper_soak/profiles/carrier_index/MC_CarrierIndex.cfg
      - formal/tlaplus/casper_soak/profiles/carrier_index/MC_CarrierIndex_path_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/carrier_index/MC_CarrierIndex_window_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/carrier_index/MC_CarrierIndex_counter_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/carrier_index/verification-plan.jsonc
      - formal/tlaplus/casper_soak/profiles/carrier_index/README.md
    acceptance:
      - "Paired index and reference runs use the same candidate, DAG, window, and availability fixture."
      - "The profile records valid, invalid, and approved carrier cases and supported failure injections."
      - "Fixtures reject unobserved path engagement, mismatched scan windows, and missing counters treated as zero."
      - "Unsupported identity-domain interfaces block those scenarios without authorizing runtime changes."
      - "CLAIM-FINALITY-002 remains an external node claim, not an obligation of this epic."

    completion_gaps: []
    completed_date: 2026-09-19
  - id: TASK-017-11
    title: "Verify protocol and Phlo profile inputs and captured outcomes"
    claims: [CLAIM-CASPER-SOAK-007]
    claim_spec: docs/claims/casper-soak-version-phlo.md
    status: complete
    claimed_by: pi-casper-slashing
    claimed_at: 2026-09-19T18:23:10Z
    previous_claimed_by: pi-soak-carrier-index-linux
    previous_claimed_at: 2026-09-19T15:57:08Z
    work_log: docs/work-logs/task-017-11-version-phlo.md
    implementation_status: controlled-transcript-implemented
    binding_status: passed
    hosted_workflow_status: verified
    hosted_workflow_run: 35459964874
    workflow_tag_status: ratified
    validation_evidence: docs/casper/cbc-evidence/runs/casper-version-phlo-acceptance-20260919-01/report.json
    completion_blocker: null
    unit_tests: [scripts/casper-soak/tests/version_phlo.rs]
    files:
      - scripts/casper-soak/src/profiles/version_phlo.rs
      - scripts/casper-soak/src/bin/casper-version-phlo.rs
      - scripts/casper-soak/tests/version_phlo.rs
      - scripts/casper-soak/check-version-phlo.sh
      - .github/workflows/casper-version-phlo.yml
      - formal/tlaplus/casper_soak/profiles/version_phlo/VersionPhlo.tla
      - formal/tlaplus/casper_soak/profiles/version_phlo/MC_VersionPhlo.cfg
      - formal/tlaplus/casper_soak/profiles/version_phlo/MC_VersionPhlo_versions_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/version_phlo/MC_VersionPhlo_fields_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/version_phlo/MC_VersionPhlo_refund_unsafe.cfg
      - formal/tlaplus/casper_soak/profiles/version_phlo/verification-plan.jsonc
      - formal/tlaplus/casper_soak/profiles/version_phlo/README.md
    blocked_by: []
    decisions: [D-01, D-12]
    external_prs: [216, 430]
    acceptance:
      - "The manifest distinguishes Casper protocol from accounting authority."
      - "Generated requests and captured observations retain both phloLimit and phloPrice."
      - "Fixtures expose omitted fields, conflated versions, and ignored settlement mismatches."
      - "Profiles report version rejection, minimum-price, prepayment, refund, and exhaustion outcomes against reviewed fixture expectations."
      - "The harness cannot authorize protocol activation or undefined funding policies."

    completion_gaps: []
    completed_date: 2026-09-19
  - id: TASK-017-12
    title: "Pin executable workloads, qualify candidates, and run the pre-merge baseline soak"
    candidate_review_note: "Current dev b465313a2 has no matching published candidate tag. CI run 35677113121 failed the amd64 subprocess validator lifecycle test and skipped image release. Verified candidate pins still cover 6940a5beb."
    readiness_evidence: docs/casper/cbc-evidence/runs/casper-campaign-readiness-20260922-01/report.json
    integration_fix_evidence: docs/casper/cbc-evidence/runs/casper-integration-timeout-fix-20260922-01/report.json
    integration_fix_status: "PR #450 merged to dev at 0b9ae5bcec94a2df8f6112bbbc6c950ad2e603b2. This checkout inherits the three suite pins. The candidate matrix now records the inherited suite revision and configuration digest."
    candidate_identity_evidence: docs/casper/cbc-evidence/runs/casper-candidate-repin-20260919-01/report.json
    live_admission_evidence: docs/casper/cbc-evidence/runs/casper-linux-admission-7509c831c-01/report.json
    manual_dispatch_evidence: docs/casper/cbc-evidence/runs/casper-campaign-dispatch-5e26ba4c5-01/report.json
    completion_review: docs/work-logs/task-017-12-preparation.md#completion-review-at-859cbc36c
    claim001_reconciliation: docs/work-logs/task-017-12-preparation.md#claim001-specification-digest-reconciliation
    node_interface_prerequisite: docs/plans/casper-node-interface-prerequisite.md
    node_interface_status: "This checkout includes Batch B2 and its recorded claim acceptances through merge 211a4e73a. Selected candidate qualification remains pending. Occurrence-dependent publication qualification belongs to EPIC-018."
    observer_client_claim: docs/claims/casper-authority-observer-client.md
    observer_client_evidence: docs/casper/cbc-evidence/runs/casper-authority-client-20260928-01/report.json
    observer_client_status: "The Linux observer client passes nine controlled tests. Eight mapping tests and ten process receipt tests also pass on Linux. Native client and synthetic profile regressions pass. Candidate qualification remains pending."
    authority_adapter_claim: docs/claims/casper-authority-adapter.md
    authority_adapter_evidence: docs/casper/cbc-evidence/runs/casper-authority-adapter-20260928-01/report.json
    authority_adapter_status: "The client retains exact numeric mappings, separate oracle and persisted observations, and raw work counters. The owned subprocess recorder verifies pause and restart evidence. Controlled verification passes. The live profile remains blocked."
    live_mapping_evidence: docs/casper/cbc-evidence/runs/casper-authority-mapping-20260928-01/report.json
    live_mapping_review: docs/work-logs/task-017-12-mac-continuation.md#authority-interface-mapping-correction-2026-09-28
    live_interface_gaps: "The source mapping is complete. The observer lacks paired fork-choice heads and captured equivocation inputs for display projection. These additions belong to EPIC-019. Existing providers support ordinary pause and restart. Their receipts belong to this task."
    executable_binding_evidence: docs/casper/cbc-evidence/runs/casper-authority-execution-20260928-01/report.json
    executable_binding_status: "All nine scenario kinds execute through the production generator, receipt binding, collector, and classifier with controlled providers. Claim002 requires renewed acceptance. Live qualification remains pending."
    live_executor_claim: docs/claims/casper-authority-live-executor.md
    live_executor_evidence: docs/casper/cbc-evidence/runs/casper-authority-live-20260928-01/report.json
    live_executor_guide: docs/casper/design/authority-live-executor.md
    live_executor_status: "The executor selects the captured head for the member evaluator. The isolated Linux run passes 13 executor, 13 mapper, and 9 observer tests. Candidate qualification and campaign admission remain pending."
    node_interface_mapping_evidence: docs/casper/cbc-evidence/runs/casper-node-interface-adapter-20261001-01/report.json
    node_interface_mapping_work_log: docs/work-logs/task-017-12-node-interface-20261001.md
    live_provider_evidence: docs/casper/cbc-evidence/runs/casper-authority-provider-20260928-01/report.json
    live_provider_guide: docs/casper/design/authority-provider-adaptation.md
    live_provider_status: "The Rust driver submits pinned blocks through the production TLS transport. Owned process receipts connect pause and restart to captures. Explicit successor enrollment supports random node incarnations. Candidate qualification remains pending."
    live_executor_security_review:
      status: assessed_false_positive_pending_maintainer_review
      review: "https://github.com/F1R3FLY-io/f1r3node-rust/pull/436#discussion_r4128609240"
      alert: "https://github.com/F1R3FLY-io/f1r3node-rust/security/code-scanning/41"
      finding: "CodeQL reports a hard-coded cryptographic value at authority_live.rs:769, where capture_attempt starts at zero."
      source_review: "The counter contributes to a request ID through the execution digest. The normal executor supplies fresh entropy in execution_nonce."
      remaining: "Obtain maintainer review of the full SARIF trace and supported correlation-identifier assessment. The remote alert remains open. Caller-supplied nonces have no global freshness guarantee."
      access_limit: "The earlier API query returned HTTP 403. The authenticated read on 2026-10-01 retrieved alert 41 and SARIF analysis 1871610769."
      work_log: docs/work-logs/task-017-12-node-interface-20261001.md#codeql-review
    live_mapping_remaining: "The mapper retains paired heads, separate display inputs, and named work paths. Prepare candidate block histories and captured input exports. Qualify exact traversal measurements and the live provider. Docker fault receipts remain unimplemented."
    candidate_inventory_evidence: docs/casper/cbc-evidence/runs/casper-campaign-inventory-20260928-01/report.json
    candidate_inventory_review: "All 225 model hashes and four configuration hashes match. The matrix and three suite pins select e3c4e14189f0c6ced2e9674487fcbdeffd93141b. Source-bound acceptance remains pending. No workload pin or qualification changed."
    stack_scope: "PR #436 temporarily targets the node branch. This dependency order does not include node implementation in the harness scope. Independent harness controls can proceed before node qualification."
    reservation_work_log: docs/work-logs/task-017-12-reservations.md
    reservation_status: "All sixteen reservation tests pass in an isolated Linux container on this Mac. The authoritative OCI protocol has controlled-provider tests. Its real object and access policy remain unprovisioned."
    execution_control_plan: docs/plans/casper-campaign-execution-controls.md
    execution_control_evidence: docs/casper/cbc-evidence/runs/casper-campaign-control-20260921-01/report.json
    hosted_control_evidence: docs/casper/cbc-evidence/runs/casper-campaign-hosted-58e952c6f-01/report.json
    control_renewal_evidence: docs/casper/cbc-evidence/runs/casper-campaign-renewal-20260928-01/report.json
    control_renewal_status: "Current-source verification passes 133 planner checks, 32 controller tests, three model-runner tests, and 16 isolated Linux reservation tests. The model and five negative controls pass. The workflow evidence digest is refreshed. Acceptance and live qualification remain pending."
    source_coverage_evidence: docs/casper/cbc-evidence/runs/casper-campaign-source-coverage-20260921-01/report.json
    stability_control_evidence: docs/casper/cbc-evidence/runs/casper-campaign-stability-20260922-01/report.json
    publication_gate: "Deferred to EPIC-018 after this branch merges and PR #216 integrates. This is not a PR #216 dependency for this branch."
    phase_boundary_status: "Implemented and locally verified. Pre-merge admission requires authority/finality. Publication and recovery remain explicitly pending for EPIC-018 and cannot count as passed."
    phase_boundary_evidence: docs/casper/cbc-evidence/runs/casper-campaign-phase-20260922-01/report.json
    deployment_proposal: docs/plans/casper-campaign-deployment.jsonc
    storage_deployment_preparation: docs/plans/casper-campaign-storage.md
    storage_preparation_status: "The bucket request and object-specific policy are prepared. The controller service user and inherited policies were reviewed. Workflow credential binding, supervisor identity, final configuration, deployment, and live qualification remain pending."
    continuation_work_log: docs/work-logs/task-017-12-mac-continuation.md
    execution_control_status: "Hosted run 35752941906 passes at 58e952c6f. The archive digest and all 51 source hashes match. It covers the stability and phase changes. Deployment, timing qualification, live execution, and acceptance remain pending."
    github_access_status: "Explicit GITHUB_PERSONAL_ACCESS_TOKEN selection verifies all six reviewer roles. Default GITHUB_TOKEN selection still returns HTTP 403 for role queries. The authorized campaign environment is configured and its branch restriction is verified."
    github_environment_evidence: docs/casper/cbc-evidence/runs/casper-campaign-environment-20260922-01/report.json
    compatibility_lookup_status: "The three campaign inventories have 37 unique pending artifact records and matching compatibility links. Claims001 and 002 now remain pending. Claim002 preserves its historical acceptance."
    execution_gate: "Four exact-candidate probes returned blocked before node launch. Their controlled inputs are not live qualification. The legacy workload is pinned but cannot replace required Casper profiles."
    drift_review: docs/work-logs/task-017-12-drift-review-2026-09-19.md
    claims: [CLAIM-CASPER-SOAK-001, CLAIM-CASPER-SOAK-002, CLAIM-CASPER-SOAK-004, CLAIM-CASPER-CAMPAIGN-001, CLAIM-CASPER-CAMPAIGN-002, CLAIM-CASPER-CAMPAIGN-003, CLAIM-CASPER-AUTHORITY-CLIENT-001, CLAIM-CASPER-AUTHORITY-ADAPTER-001, CLAIM-CASPER-AUTHORITY-LIVE-001]
    claim_index: docs/claims/casper-soak-harness.md
    campaign_claim_index: docs/claims/casper-soak-campaign.md
    reservation_claim_index: docs/claims/casper-campaign-reservation.md
    status: in_progress
    claimed_by: claude-session-f3cbc961
    claimed_at: 2026-10-01T06:00:00Z
    claim_chain: ["pi-soak-carrier-index-linux (to 2026-09-28)", "codex-task-017-12-20260928 (2026-09-28 to 2026-10-01)", "pi-session-01a0ab62-71b3-7248-a800-37a6fde2e4fa (2026-10-01, mapping slice 2bfd6d88d)", "claude-session-f3cbc961 (from 2026-10-01)"]
    claim_transfer: "The user transferred the task to the Batch E owner on 2026-10-01. The EPIC-019 prerequisites TASK-019-3 and TASK-019-4 are complete, and the merge c9ca12821 brings the paired fork-choice observation (claim 004) and the detached display projection (claim 005) to this branch."
    handoff_2026_10_01_from_agent_b:
      delivered: "Commit 2bfd6d88d: separate display and oracle digests, paired evaluator heads, named fork-choice work paths, captured display metadata, live snapshot head selection. 35 isolated Linux tests and 12 host profile tests passed. Report docs/casper/cbc-evidence/runs/casper-node-interface-adapter-20261001-01/report.json."
      codeql_alert_41: "Assessed as a false positive: the retry counter at authority_live.rs:769 feeds a request identifier, not a key or nonce. The remote alert stays open. Maintainer review pending."
      work_log: docs/work-logs/task-017-12-node-interface-20261001.md
    critical_path_2026_10_01:
      finding: "ci.yml publishes node images only on pushes to dev, master, or a v tag. No candidate image contains the observer (claims 004 and 005) until PR #451 and PR #447 merge to dev. The matrix pins node 6940a5beb, which predates the observer."
      order: "PR #451 to dev, PR #447 to dev (TASK-019-6), dev image publication (TASK-019-7), candidate repin and workload pin, controlled and live qualification, maintainer acceptance, preflight and baselines (user dispatch)."
      controlled_preparation: "A local image from node/Dockerfile on this branch supports the authority_finality workload pin, the captured input exports, the candidate block histories, and the exact traversal qualification in controlled mode. It is not an immutable candidate identity."
    controlled_preparation_2026_10_01:
      evidence: docs/casper/cbc-evidence/runs/casper-controlled-preparation-009262781-01/report.json
      evidence_sha256: 0fd60687d7dc5e1d2933e7099ad3dc0b75e61d2d5868d015213428ae043a8647
      status: controlled-pinned-unqualified
      result: "A release build of 009262781 ran in a Linux container. The owner launched a non-validator target node. The p2p driver delivered a 5-block single-validator history. Two manual captures and a 4-operation casper-authority-live run (4 receipts, 8 captures, zero errors) show the paired heads, the display projection, and the equivocation capture end to end. The executor status is incomplete because the p2p driver reports unknown and exports no observed inputs."
      adapter_findings: "C1 owner-only observer access, C3 non-validator target, C4 capture not synchronized with block processing, C5 applied path needs a driver with input exports, C9 clear the observer directory before each launch."
      qualifies_candidate: false
      work_log: docs/work-logs/task-017-12-node-interface-20261001.md#controlled-preparation-results-on-2026-10-01
    handoff_scope_2026_10_01:
      agent_now: "Map the Batch D fields (fork_choice bounded and reference heads, comparison, work paths 4 and 5) and the Batch E fields (display inputs, display projection, equivocation capture) in the harness profile. Prepare candidate block histories and captured input exports. Qualify the provider in controlled tests. Triage the CodeQL finding at authority_live.rs:769."
      user_decisions: "OCI runner dispatches (two 24-hour baselines, the 60-hour campaign), the authoritative OCI object and supervisor provisioning, and live admission stay with the user. No dispatch follows from this transfer."
      critical_path: "TASK-017-13 reviews this task's evidence. TASK-017-14 and TASK-017-15 chain behind it."
    previous_claimed_by: pi-soak-carrier-index-linux
    previous_claimed_at: 2026-09-19T19:20:00Z
    handoff_note: docs/handoffs/claude-session-9f19b46c--pi-soak-carrier-index-linux--20260919T192000Z.md
    execution_scope: "Qualify the pre-merge candidate capabilities under the corrected campaign phase boundary. This branch merges before PR #216 integrates. Occurrence-dependent publication and recovery qualification belong to EPIC-018. A passing preflight must precede both full baselines."
    repin_tool: scripts/ci/resolve-dev-candidate.sh
    dispatch_preconditions: "docs/work-logs/task-017-12-preparation.md#dispatch-preconditions"
    work_log: docs/work-logs/task-017-12-preparation.md
    blocked_by: [TASK-019-6, TASK-019-7]
    blockers_cleared: "TASK-019-3 and TASK-019-4 complete and accepted on 2026-09-23. The EPIC-019 observer additions landed on this branch in c9ca12821."
    remaining_prerequisites:
      - "The changed workflow and campaign artifacts have current pending records. Historical evidence remains unchanged. Claim001 and the three campaign claims still require source-bound acceptance."
      - "Qualify a live executor against the selected node with the implemented receipt binding. Client, adapter, and renewed Claim002 acceptance remain pending."
      - "Pin executable workloads and accept the refreshed campaign inventory. All 225 model hashes and four configuration hashes match after suite reconciliation."
      - "Qualify the required pre-merge adapters and node interfaces. The corrected admission requires authority/finality and retains pending occurrence profiles. Preserve the earlier blocked probe evidence."
      - "Hosted run 35752941906 covers the published stability and phase changes at 58e952c6f. The campaign workflow still requires qualification against deployed services."
      - "The campaign-baseline-24h input requests 86400 workload seconds. Execution must preserve that full duration without preflight subtraction. Existing scheduled behavior remains unchanged."
      - "Provision and qualify the authoritative OCI object and independent supervisor. The implementation does not establish deployed timing guarantees. Missing activation evidence blocks execution."
      - "The user authorized both architectures on 2026-09-22. Each stability runner has 64 GB and a 64-hour maximum lifetime. Both full baselines must pass first."
      - "The memory decision is resolved at 64 GB per runner. Preserve the approved limits and host controls."
    deferred_after_branch_merge:
      - "Integrate PR #216 after this branch merges. Qualify occurrence-dependent publication and recovery under EPIC-018 with actual occurrence records."
      - "Keep unavailable occurrence profiles pending. Do not report deferred qualification as a pass or infer occurrences from deploy signatures."
    related_epics: [EPIC-010, EPIC-013]
    resource_approval: "The user amended the approval on 2026-09-19. Separate preflight and baseline dispatches may use one 64 GB preflight runner for four hours and two 64 GB baseline runners for 26 hours each. Each candidate receives one full 24-hour baseline. The user also approved a 60-hour TASK-017-12 campaign after a passing baseline. On 2026-09-22, the user authorized one 64 GB stability runner per architecture, each with a 64-hour maximum lifetime. Both baselines must pass first. Additional repetitions remain unapproved."
    resource_approval_original: "A maintainer approved the resource proposal on 2026-09-19 at 2026-09-19T07:03:24Z. The approval covered two candidates, one preflight, and two runner virtual machines for 26 hours each. The later approval amends that machine count and authorizes the 60-hour campaign."
    resource_approval_memory: "The maintainer approved 64 GB per runner on 2026-09-19, which corrects the 48 GB figure in the original proposal. The soak workflow already sets RUNNER_MEM_GB_OVERRIDE to 64. The sizing invariant needs about 60,416 MB, from a 45,056 MB ceiling, about 7,168 MB of host overhead, and an 8,192 MB floor. A 48 GB machine overruns that by about 11 GB, and a ceiling small enough to fit falls below the measured 36,008 MB healthy peak. No workflow or runtime file changes."
    resource_approval_record: docs/work-logs/task-017-12-preparation.md
    first_dispatch_step: "After source acceptance, deployment qualification, and live admission pass, run campaign-preflight before either baseline. A non-passing preflight blocks both baseline dispatches."
    acceptance:
      - "The maintainer approves the resource budget, durations, repetitions, and candidate matrix before dispatch."
      - "A preflight-only dispatch on this branch passes before any baseline soak dispatch. Its run ID and outcome are recorded."
      - "Every dispatched candidate has qualified interfaces and immutable executable workload, node, harness, model, image, and configuration identities."
      - "Required pre-dispatch harness and profile verification must pass. Missing capabilities and null workload pins block dispatch."
      - "The disk-protected harness completes required pre-merge baseline profiles or reports an explicit non-passing outcome."
      - "Unavailable #216 candidate profiles remain pending for EPIC-018 and are not reported as passes."
      - "Every report retains exact revisions, seeds, run IDs, configuration, metrics, and artifact digests."
      - "Infrastructure termination does not erase prior product failures."
      - "Deferred policy findings return to the team for a separate decision."

  - id: TASK-017-13
    title: "Close pre-merge CbC scope and hand off post-merge obligations"
    claim_index: docs/claims/casper-soak-harness.md
    status: in_progress
    claimed_by: claude-session-f3cbc961
    claimed_at: 2026-09-28T20:30:00Z
    previous_claimed_by: pi-session-01a0afde-d35c-70a2-b8c9-39aa11cbdfca
    previous_claimed_at: 2026-09-21T14:31:52Z
    claim_transfer_note: "The maintainer assigned this task to claude-session-f3cbc961 on 2026-09-28 for work in parallel with TASK-017-12. The two tasks commit together."
    execution_scope: "Deliver the independent formal gate on dev and verify the approved protection change. Review TASK-017-12 evidence before final handoff acceptance."
    current_review: docs/casper/cbc-evidence/runs/casper-pre-merge-review-20260928-01/report.json
    current_review_status: "The review at 211a4e73a covers 181 changed mandatory artifacts. The default gate reports 50 gaps and the Casper-directory diagnostic reports 61. Both gates exit 4. Claim001 is pending and seven profile claims are discharged."
    gap_owners: "TASK-017-12 owns 38 gaps in campaign artifacts. EPIC-019 owns 10 node observation gaps, which need named maintainer acceptance of the cycle 03 package. This task owns 2 formal-gate gaps."
    handoff_acceptance_maintainer: "@jltatbeach"
    gate_candidate_status: "A gate-only candidate against dev at 0b9ae5bce passes its fixture suites in scratch files. The maintainer decided on 2026-09-28 that the gate branch is ci/soak-obligation-gate, which starts from fix/soak-finalization-attribution. That start point already has the formal gate. The formal gate thus reaches dev with the stack merge, and the candidate stays a record."
    campaign_60h_scope: "The maintainer decided on 2026-09-28 that the 60-hour phase is not a closure requirement for this branch or for PR #436. The phase cannot run before the branch is merged. TASK-018-7 owns the run and its record after the changes are in master."
    work_log: docs/work-logs/task-017-13-gate-handoff-2026-09-21.md
    preparation_log: docs/work-logs/task-017-13-preparation.md
    handoff_note: docs/handoffs/casper-pre-merge-to-post-merge-20260919.md
    handoff_preparation_status: "Prepared for review, not accepted. Baseline delivery and named recipients remain pending."
    handoff_preparation_review: docs/casper/cbc-evidence/runs/casper-handoff-preparation-20260919-02/report.json
    evidence_review: docs/casper/cbc-evidence/runs/casper-pre-merge-review-20260919-01/report.json
    canonical_record_review: docs/casper/cbc-evidence/runs/casper-formal-gate-documentation-20260919-01/report.json
    canonical_record_status: "The review at 2530b8385 reports Claim001 pending and seven profile claims discharged. All eight soak fields remain pending."
    compatibility_review: docs/casper/cbc-evidence/runs/casper-compatibility-routing-20260919-01/report.json
    compatibility_status: "The current default gate reports 29 gaps across 149 changed mandatory artifacts. The canonical diagnostic reports 28 gaps. Both gates exit 4."
    formal_gate_implementation: docs/work-logs/soak-formal-gate-implementation.md
    formal_gate_hosted_renewal: docs/work-logs/soak-formal-gate-hosted-renewal.md
    formal_gate_authorization: docs/work-logs/soak-formal-gate-authorization.md
    blocked_by: [TASK-017-12]
    remaining_prerequisites:
      - "Make the verified formal gate available on dev. Then apply the approved protection change, verify enforcement, and record evidence-backed acceptance."
      - "Complete CLAIM-SOAK-GATE-001 under docs/claims/soak-formal-gate.md. The approved finalized-floor scope remains local-only."
      - "Review current-source registration and discharge for all campaign controls owned by TASK-017-12, including CLAIM-CASPER-CAMPAIGN-001, CLAIM-CASPER-CAMPAIGN-002, and CLAIM-CASPER-CAMPAIGN-003."
      - "Review baseline results, scan benchmark evidence, and concurrency-gate evidence. The 60-hour phase is a post-merge obligation under TASK-018-7, per campaign_60h_scope."
      - "TASK-018 owners are confirmed as of 2026-09-22: @jeffrey-l-turner or @jltatbeach for each task. Obtain acceptance of the completed handoff. Stacked branch preparation does not satisfy post-merge discharge requirements."
    decisions: [D-11]
    acceptance:
      - "Every changed mandatory artifact has current pre-merge claim evidence or an explicitly approved waiver."
      - "Strict discharge passes for the actual pre-merge changed scope, not only for the planning documents."
      - "Check every required claim ID, source digest, phase, and tier. One legacy artifact status cannot discharge the claim bundle."
      - "The scan benchmark and concurrency-gate obligations have baseline evidence and named post-merge rerun tasks."
      - "The handoff lists model and artifact digests, seeds, assumptions, pending bindings, and TASK-018 owners."
      - "The review separates bounded harness models, executable profile fixtures, and observed product outcomes. Node proofs are outside scope."
      - "No required pre-merge claim is deferred merely to close this epic. Post-merge obligations stay pending, not waived."

  - id: TASK-017-14
    title: "Reduce the branch diff to the formal-verification deliverables"
    status: complete
    claimed_by: claude-session-aa467dea
    claimed_at: 2026-10-03T16:05:00Z
    completed_at: 2026-10-03T16:23:26Z
    completion_record: "Commits 90f94317d and 3bdd523cc moved 1,216 evidence files to the published release cbc-evidence-epic-017. The PR #436 diff against master fell from 2,048 files and 307,232 added lines to 889 files and 92,225 added lines. The maintainer jltatbeach confirmed the reduced diff at 3bdd523cc: https://github.com/F1R3FLY-io/f1r3node-rust/pull/436#issuecomment-5971043357"
    previous_claimed_by: claude-session-9f19b46c
    execution_scope: "Steps 0 through 7. The user transferred the task to this session on 2026-10-03 and lifted the TASK-017-13 block, because PR #436 is now the bottom of the stack (PR #451 and PR #447 merged) and its diff against master is 2,048 files and 307,232 added lines."
    work_log: docs/work-logs/task-017-14-preparation.md
    blocked_by: []
    previous_blocked_by: [TASK-017-13]
    created_at: 2026-09-17
    rationale: "At 6814682e4 the branch differed from origin/dev by 762 files and about 46,000 added lines. At 490d21093, PR #436 against docs/consensus-neutral-execution shows 1,243 files and about 179,500 added lines. Evidence run packages are 948 of those files and 158,820 of those lines. That diff is too large for the repository PR review standard."
    measured_at: 490d21093
    evidence_store: "Draft GitHub release cbc-evidence-epic-017 on this repository, created 2026-09-19 with 24 assets: one bundle per package, SHA256SUMS, and index.json. Publish it when the reduction commit lands."
    stack_review_baseline: docs/casper/cbc-evidence/runs/casper-stack-integration-20260917-01/report.json
    removal_targets:
      - "Evidence run packages under docs/casper/cbc-evidence/runs/: 23 packages, 948 files, 29 MB, of which 32 archives are 15 MB. Six packages are live because a canonical ledger record cites them. Seventeen are historical and only work logs or this tracker cite them."
      - "Files applied verbatim from PR #430 through PR #433. Resolved: the PR base now contains those merges, and only scripts/bench/test-soak-disk-admission.sh and its record remain in the diff as driver-repair deliverables."
      - "Compatibility symlinks in docs/cbc-evidence/: 80 links. Remove them when the CbC driver supports module routing. Otherwise keep the canonical record only."
      - "Historical hosted TLC transcripts recovered in the evidence audit. Keep the audit report and digests, not the transcript copies."
      - "Work logs: 21 files and about 2,300 lines. TASK-017-4 alone has four logs. Fold each task's logs into one log that keeps handoff and decision content."
    implementation_plan:
      - "Step 0. Apply the evidence retention rule in docs/plans/casper-ratified-soak-2026-09-16.md to every package created after 2026-09-19, so that no new package adds bulk while this task waits on TASK-017-13."
      - "Step 1. Choose the external evidence store and record its location format. Upload every archive, transcript set, candidate-ledger set, attempt, and upstream snapshot from the 23 existing packages. Record each upload as a path plus SHA-256."
      - "Step 2. Live packages (driver-rebind, driver-rebind-acceptance, driver-refresh-acceptance, profile-binding-review, profile-acceptance, manifest-resume, harness-controls): keep report.json, validation.json, and the digest lists in the tree. Replace each in-tree archive reference in the canonical ledger records, including previous_ledger references, with the external location and digest. The strict claims audit hashes the cited report.json and reads source digests from it, so those reports stay in the tree and the audit result does not change."
      - "Step 3. Historical packages (the other sixteen): keep report.json only, or remove the package and record its external location and digest in the work log or tracker entry that cites it."
      - "Step 4. Compatibility symlinks: identify every consumer of docs/cbc-evidence/. If the shared CbC gate accepts module paths, delete all 80 links. If it does not, add module routing to the gate in one change and then delete the links."
      - "Step 5. Work logs: consolidate per task. Keep the acceptance records, the human decision records, and handoff notes. Drop run-by-run narrative that a retained report already records."
      - "Step 6. Verify. Run the strict claims audit, the bindings inventory, the link check, and the STE check before and after. Record the before and after file and line counts against the PR base and against dev in this entry."
      - "Step 7. Land the reduction as one commit with the counts in its message. Ask the maintainer to confirm the reduced diff before PR #436 leaves draft."
    expected_result: "Measured in the 2026-09-19 rehearsal: evidence files 1,049 to 78 and evidence lines 185,612 to 19,777, with the strict audit unchanged. Projected PR diff about 375 files and about 41,000 added lines. The remainder is the crate, the models, the claims, the ledger records, and the retained reports, which are the deliverables."
    acceptance:
      - "The PR diff against its confirmed stack parent contains only Casper soak harness deliverables. The report also measures the cumulative diff against dev."
      - "Record the actual stack parent revision and PR base after integration. Planned stack membership alone cannot justify file deletion."
      - "Each removed file is either reproducible from a recorded digest and revision, or duplicated upstream on dev, or listed with an explicit reason."
      - "No removal changes a claim status, a ledger record status, or a discharge result. Pending claims stay pending."
      - "Evidence that a claim cites remains reachable. A record names the external location and digest of any artifact that leaves the tree."
      - "The task records the file and line counts of the diff before and after reduction."
      - "The link check, the STE check, and the strict CbC gate produce the same results after reduction as before it."
      - "The maintainer confirms the reduced diff meets the PR review standard before the PR opens."

  - id: TASK-017-17
    title: "Enforce the node log budgets in the soak guardian"
    status: complete
    completed_at: 2026-10-05
    reopened_at: 2026-10-05
    resolution: "See TASK-020-4. Accepted in PR #622 comment 5983133741, and the probe fix in comment 6005866151."
    claimed_by: claude-session-aa467dea
    claimed_at: 2026-10-04T14:36:28Z
    claim_history: "claude-session-f3cbc961 claimed the task on 2026-10-02 and committed the design (e7e376a69). The user transferred the claim on 2026-10-04 for implementation on chore/finish-TASK-020-4-log-growth."
    created_at: 2026-10-02
    mirror_of: TASK-020-4
    implementation_status: "See TASK-020-4. Implemented on chore/finish-TASK-020-4-log-growth on 2026-10-04 and accepted. The probe fix of 2026-10-05 was accepted in PR #622 comment 6005866151."
    branch: formal/soak-casper-consensus
    design: docs/casper/design/soak-log-budget-guardian.md
    placement_note: "Recorded before TASK-017-15 so that the TASK-017-16 record of branch 4 merges without a conflict."
    blocked_by: []
    scope: "The host guardian samples the container json-file log and the node log directory of each owned node container and stops the run when either exceeds its budget. A fixture covers the budgets, the probe failures, and descriptor exhaustion. CLAIM-SOAK-001 records the log caps as a checked invariant."
    files:
      - scripts/run-merge-recovery-soak.sh
      - scripts/bench/test-soak-log-budget.sh
      - .github/workflows/ci.yml
      - scripts/ci/check-casper-soak-bindings.sh
      - docs/claims/soak-disk-protection.md
    acceptance:
      - "The guardian samples the container log bytes and the node log directory bytes of each owned container every 15 seconds, with budgets SOAK_CONTAINER_LOG_BUDGET_MB (default 400) and SOAK_NODE_LOG_BUDGET_MB (default 2560). A value of 0 disables a probe."
      - "Three consecutive samples over a budget, or one sample at two times a budget, is a breach: breach record, writers stopped, health tag stamped, run refused. An unreadable probe refuses admission or records a breach during execution."
      - "scripts/bench/test-soak-log-budget.sh passes its 10 scenarios in CI, including descriptor-exhaustion."
      - "CLAIM-SOAK-001 names the log budgets as a checked invariant with the fixture as evidence. The disk floor, the memory floor, and the stop path are unchanged."
      - "The records of the driver and the fixture refresh in the TASK-017-13 ledger cycle."
  - id: TASK-017-15
    title: "Retrieve and publish the external evidence release"
    status: pending
    claimed_by: null
    claimed_at: null
    blocked_by: [TASK-017-13, TASK-017-14]
    created_at: 2026-09-19
    ordering: "Final task for this branch and for PR #436. Run step 2 after the reduction commit lands and before the PR leaves draft."
    evidence_store: "Draft GitHub release cbc-evidence-epic-017, release ID 391939637, target 09b0a60063815b750979864225a0a56387d6ed80, 24 assets as of 2026-09-19."
    execution_scope: "Step 1 needs no new authorization and unblocks evidence consumers today. Step 2 exposes evidence on a public surface and requires recorded maintainer authorization at the time of the action."
    rationale: "A draft release carries no Git tag. The endpoint repos/F1R3FLY-io/f1r3node-rust/releases/tags/cbc-evidence-epic-017 returns 404 for every credential. That result blocked carrier-index retrieval under TASK-017-10 on 2026-09-19. The numeric release ID resolves the same release and lists its 24 assets. A branch merge does not create the tag, because publication creates it."
    implementation_plan:
      - "Step 1. Address the release by its numeric ID while it stays a draft. List assets through repos/F1R3FLY-io/f1r3node-rust/releases/391939637. Download each asset by its asset ID with an octet-stream accept header. Record the retrieval check in the consuming task's evidence."
      - "Step 2. Publish the release after the reduction commit lands. Confirm or update the target revision first, because publication creates the tag at that commit. Publication makes the by-tag endpoint work and makes the assets publicly visible."
    acceptance:
      - "Every consumer of the external evidence store addresses the release by its ID while the release stays a draft."
      - "No task records a credential failure for a draft-release lookup. Each record names the absent tag as the cause."
      - "Publication happens only after the reduction commit lands and only with recorded maintainer authorization."
      - "The published release pins the revision that the reduction commit produced. The record names that revision."
      - "Asset digests after publication match the digests recorded at upload time."
      - "Publication does not change a claim status, a ledger record status, or a discharge result."
  - id: TASK-017-16
    title: "Stack cleanup on fix/soak-finalization-attribution before the stack merge"
    status: pending
    claimed_by: null
    created_at: 2026-09-30
    recorded_by: claude-session-f3cbc961
    recorded_on: 2026-09-30
    branch: fix/soak-finalization-attribution
    pull_request: 441
    blocked_by: [TASK-017-14, TASK-019-8]
    origin: "The maintainer decided on 2026-09-30 that the cleanup of the work logs, the evidence, and the file count occurs on this branch. EPIC-020, this branch, ci/soak-obligation-gate, and feature/randomized-exercise-soak had no cleanup task."
    scope: "Reduce the documents and the evidence of the stack to the deliverables and the records that they cite. Production code scope is not in this task."
    baseline:
      measured_at: 93b87d802
      diff_against_dev_files: 2225
      tree_files: 4651
      docs_casper_cbc_evidence: "1,468 files and 50.8 MiB"
      archives_in_docs: "52 archives and 26.5 MiB"
      files_larger_than_256_kib: "36 files and 43.0 MiB"
      work_logs: "60 files. TASK-017-4 has 10 logs."
      compatibility_links: 190
    rules:
      - "Keep each file that an accepted claim, an evidence record, a test, or the tracker cites by path or digest."
      - "Keep report.json, validation.json, and the digest lists of each evidence package that a record cites. Bulk evidence stays outside Git."
      - "Keep one work log for each task, with the decisions, the acceptance records, and the open findings."
      - "Record each removal with its reason, its external location, and its digest."
      - "Do not remove a file that a lower branch of the stack still changes. A removal of such a file causes a conflict in each merge round."
    stack_refresh: "Decision 2026-09-30: the next merge round starts at the bottom of the stack. dev merges into fix/node-log-and-accept-backoff first, then each branch merges into the branch above it. This task runs after that round reaches this branch."
    implementation_plan:
      - "Step 1. Wait for TASK-017-14 on formal/soak-casper-consensus and for TASK-019-8 on feature/casper-node-observation. Wait for the merge round that carries their results to this branch."
      - "Step 2. Make an inventory of each docs/, formal/, and .github/ file of the diff against dev. Classify each file as a deliverable, a cited record, or removable."
      - "Step 3. Remove the removable files of EPIC-020 and of this branch. Put the run narrative of each work log into its results table."
      - "Step 4. Do the same inventory and removal on ci/soak-obligation-gate and on feature/randomized-exercise-soak for the files that only those branches have."
      - "Step 5. Run the strict claim audit, the link check, and the STE Check before and after. Require equal results."
      - "Step 6. Record the file count, the line count, and the size of the diff against dev before and after."
    acceptance:
      - "No removal changes a claim status, a record status, a tier field, an audit result, a test, or a production file."
      - "The diff against dev has only the deliverables and the records that they cite."
      - "The tree has no archive and no file larger than 256 KiB in docs/, or the record gives the reason for each exception."
      - "The maintainer confirms the reduced diff before the stack merge."
---
```

**Current state:** TASK-017-1 through TASK-017-4 are complete. The repaired lifecycle binding is accepted. Three controlled-transcript profiles await acceptance. Four profiles remain unimplemented. Baseline soaks remain pending.

**Approved sequence:** TASK-017-4 and TASK-017-5 through TASK-017-11 may proceed together against the completed contract and applied prerequisites. TASK-017-12 requires final workload pins, qualification, verification, and dispatch approval.

**Verified stack:** Merge `0f1ccdf38` includes PR #433 at `65f7f6daa`. PR #436 targets `docs/consensus-neutral-execution`. CLAIM-CASPER-SOAK-001 passes strict discharge. The seven profile claims remain pending.

**Tracker compatibility:** The shared CLI still rejects TASK-* identifiers. The completion review invokes its unchanged task function for the three reviewed preparation tasks. The TASK-017-4 adapter remains unchanged.

The [interface contract](https://github.com/F1R3FLY-io/f1r3node-rust/blob/ba9758507194d6e34bc1494d416b87405facd550/docs/casper/design/soak-interface-contract.md) (local Git: `ba9758507194d6e34bc1494d416b87405facd550:docs/casper/design/soak-interface-contract.md`) records exact payloads, source boundaries, fixture expectations, and missing capabilities. The local model alone cannot discharge a harness claim. The accepted lifecycle records include executable bindings and source-specific review.

**Scope:** This epic covers the pre-#216 PR only. The [branch plan](https://github.com/F1R3FLY-io/f1r3node-rust/blob/ba9758507194d6e34bc1494d416b87405facd550/docs/plans/casper-ratified-soak-2026-09-16.md) (local Git: `ba9758507194d6e34bc1494d416b87405facd550:docs/plans/casper-ratified-soak-2026-09-16.md`) records both phases and their evidence boundary.

**Final task:** TASK-017-15 closes the branch and PR #436. TASK-017-16 reduces the documents and the evidence of the stack on `fix/soak-finalization-attribution` (PR #441) before the stack merge. Evidence consumers address the draft release by its ID until then. Release publication is the last action, and it follows the reduction commit.

---

### EPIC-018: Post-Merge Casper Soak Formal Verification

```yaml
---
epic_id: EPIC-018
title: "Post-Merge Casper Soak Formal Verification"
status: blocked
priority: p0
user_story: null
blocked_by: [EPIC-017]
created_at: 2026-09-16
updated_at: 2026-09-16
claimed_by: null
claimed_at: null
phase: post_pr216_merge
claim_index: docs/claims/casper-soak-harness.md
formal_plan: formal/tlaplus/casper_soak/verification-plan.jsonc
proposed_branch: formal/soak-casper-post-cost-accounting
plan: docs/plans/casper-ratified-soak-2026-09-16.md
related_epics: [EPIC-010, EPIC-013, EPIC-017]
post_merge_obligations:
  record: https://github.com/F1R3FLY-io/f1r3node-rust/issues/473
  label: post-merge-obligation
  decided_on: 2026-09-28
  rule: "One issue records all obligations that stay open when the stack merges into master. The issue closes only when each obligation has passing evidence or a recorded waiver."
  automation_plan:
    branch: ci/soak-obligation-gate
    base_branch: fix/soak-finalization-attribution
    status: in_progress
    created_on: 2026-09-28
    created_from: 566841b16
    stack_position: "Between fix/soak-finalization-attribution and feature/randomized-exercise-soak."
    location_history: "The first decision of 2026-09-28 put the branch on top of the stack, from feature/randomized-exercise-soak. The maintainer changed the position on the same day, before the branch creation."
    instructions:
      - "The maintainer created ci/soak-obligation-gate from fix/soak-finalization-attribution."
      - "Open its PR against fix/soak-finalization-attribution."
      - "Change the base of PR #189 to ci/soak-obligation-gate."
      - "Merge ci/soak-obligation-gate into feature/randomized-exercise-soak in each merge round of the stack."
      - "Use this branch to implement automatic result recording for all stack obligations in issue 473."
    implemented_by: claude-session-f3cbc961
    files:
      - .github/workflows/soak-obligation.yml
      - scripts/ci/check-soak-obligation.sh
      - scripts/ci/test-check-soak-obligation.sh
    work_log: docs/work-logs/task-017-13-gate-handoff-2026-09-21.md#obligation-gate-branch-on-2026-09-28
    implementation_status: "The check for obligation O1 and its controls are implemented. The controls pass locally. No hosted run and no real soak evidence exist."
    automated_obligations: [O1]
    evidence_gap: "The campaign result record has no seeds and no window times. The check marks obligation O1 only when the record has the fields seeds, started_epoch, and finished_epoch. These field names are a proposal to the owner of the campaign control."
    not_in_scope: "The release gate in release.yml needs the agreement of the maintainers. The check does not close issue 473."
  obligations:
    O1: TASK-018-7
    O2: TASK-018-1
    O3: TASK-018-2
    O4: [TASK-018-3, TASK-018-4]
    O5: TASK-018-5
    O6: TASK-018-6
    O7: CLAIM-SOAK-GATE-001
    O8: TASK-017-15
external_dependencies:
  - repo: F1R3FLY-io/f1r3node-rust
    pr: 216
    required_state: open_or_merged
    required_ancestor_of: origin/dev
    ancestor_required_by: "merge of the EPIC-018 follow-on pull request"
execution_contract:
  base_branch: dev
  scope: "A separate follow-on formal-methods PR for the soak harness, stacked on PR #216."
  start_gate: "EPIC-017 handoff accepted. The follow-on branch may start from the PR #216 head before that pull request merges."
  branch_policy: "Cut the follow-on branch from the PR #216 head and target that pull request. Retarget it to dev after PR #216 merges. Record the PR #216 head revision at branch creation, the actual merge revision, and the baseline revisions."
  amendment_2026_09_19: "The maintainer amended this contract on 2026-09-19 to allow stacking. The earlier contract required PR #216 to be merged and an ancestor of origin/dev before EPIC-018 started, and it stated that an open candidate head was insufficient. Stacking lets the follow-on work begin earlier. It also means the branch starts from a revision that can still change, so the owner rebases on each PR #216 update and records the revision it verified against. Discharge of a post-merge claim still requires the actual merge revision."
  completion_policy: "Require updated harness models, profile fixtures, completed soaks, and harness-only CbC discharge. No node proof is required."
  authority: "Merge does not authorize deferred policies, waive ratification conditions, or replace FIPS activation approval."
files:
  - scripts/run-merge-recovery-soak.sh
  - scripts/bench/test-run-merge-recovery-soak.sh
  - scripts/casper-soak/src/manifest.rs
  - scripts/casper-soak/tests/manifest.rs
  - scripts/bench/write-soak-summary.sh
  - scripts/ci/check-tla-invariants.sh
  - .github/workflows/merge-recovery-soak.yml
  - formal/tlaplus/casper_soak/README.md
  - formal/tlaplus/casper_soak/verification-plan.jsonc
  - formal/tlaplus/casper_soak/CasperSoakHarness.tla
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_identity_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_resume_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_failure_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_evidence_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_stop_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_cleanup_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_policy_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_samples_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_merge_unsafe.cfg
  - formal/tlaplus/casper_soak/MC_CasperSoakHarness_control_unsafe.cfg
  - scripts/ci/check-casper-soak-models.sh
  - scripts/ci/check-casper-soak-bindings.sh
  - scripts/casper-soak/Cargo.toml
  - scripts/casper-soak/src/lib.rs
  - scripts/casper-soak/src/main.rs
  - scripts/casper-soak/src/models.rs
  - scripts/casper-soak/src/runtime.rs
  - scripts/casper-soak/tests/models.rs
  - scripts/casper-soak/tests/driver.rs
  - scripts/bench/casper-soak.sh
  - scripts/bench/fixtures/casper-lifecycle-executor.sh
  - .github/workflows/slashing-tests.yml
  - scripts/casper-soak/src/bin/check-casper-bindings.rs
  - scripts/casper-soak/tests/bindings.rs
  - scripts/casper-soak/tests/interruption.rs
  - scripts/casper-soak/src/bin/check-casper-claims.rs
  - scripts/casper-soak/tests/claims.rs
  - scripts/casper-soak/task-complete.sh
tasks:
  - id: TASK-018-1
    title: "Verify the merge gate and establish the post-merge baseline"
    claims: [CLAIM-CASPER-SOAK-001]
    status: blocked
    claimed_by: null
    assigned_to: ["@jeffrey-l-turner", "@jltatbeach"]
    assigned_on: 2026-09-22
    assignment_note: "The maintainer confirmed on 2026-09-22 that either handle may own any EPIC-018 task. The implementer claims the task with claimed_by when work starts."
    blocked_by: [TASK-017-13]
    external_prs: [216]
    acceptance:
      - "PR #216 is merged and its merge commit is an ancestor of the selected updated dev baseline."
      - "The pre-merge evidence handoff is accepted and its exact revisions are available."
      - "The follow-on branch and PR are separate from formal/soak-casper-consensus."
      - "Record the actual merge SHA, node revision, harness revision, image digest, configuration, and protocol version."

  - id: TASK-018-2
    title: "Adapt harness and profile interfaces after the merge"
    claim_index: docs/claims/casper-soak-harness.md
    status: pending
    claimed_by: null
    assigned_to: ["@jeffrey-l-turner", "@jltatbeach"]
    assigned_on: 2026-09-22
    assignment_note: "The maintainer confirmed on 2026-09-22 that either handle may own any EPIC-018 task. The implementer claims the task with claimed_by when work starts."
    blocked_by: [TASK-018-1]
    decisions: [D-11]
    acceptance:
      - "Identify changed node interfaces consumed by the harness without claiming node correctness."
      - "Adapt profiles, collectors, and fixtures to the merged APIs, wire fields, and metrics."
      - "Rerun affected harness models and negative controls with current artifact digests."
      - "Do not copy pre-merge discharge statuses onto changed harness or profile artifacts."
      - "Report ratification mismatches as product findings. Do not silently relax profile expectations."

  - id: TASK-018-3
    title: "Reverify consensus-observation profiles against merged interfaces"
    claims: [CLAIM-CASPER-SOAK-002, CLAIM-CASPER-SOAK-003, CLAIM-CASPER-SOAK-004, CLAIM-CASPER-SOAK-006]
    status: pending
    claimed_by: null
    assigned_to: ["@jeffrey-l-turner", "@jltatbeach"]
    assigned_on: 2026-09-22
    assignment_note: "The maintainer confirmed on 2026-09-22 that either handle may own any EPIC-018 task. The implementer claims the task with claimed_by when work starts."
    blocked_by: [TASK-018-2]
    decisions: [D-02, D-03, D-04, D-05, D-06, D-07, D-09]
    acceptance:
      - "Rerun TASK-017-5, TASK-017-6, TASK-017-7, and TASK-017-9 profile models and executable fixtures."
      - "Demonstrate correct fault acknowledgments, observation correlation, and mismatch classification through supported merged interfaces."
      - "Missing interfaces block the affected scenario. Runtime fixes and node proofs belong to separate work."

  - id: TASK-018-4
    title: "Reverify accounting, identity, and Phlo observation profiles"
    claims: [CLAIM-CASPER-SOAK-005, CLAIM-CASPER-SOAK-007, CLAIM-CASPER-SOAK-008]
    status: pending
    claimed_by: null
    assigned_to: ["@jeffrey-l-turner", "@jltatbeach"]
    assigned_on: 2026-09-22
    assignment_note: "The maintainer confirmed on 2026-09-22 that either handle may own any EPIC-018 task. The implementer claims the task with claimed_by when work starts."
    blocked_by: [TASK-018-2]
    decisions: [D-01, D-08, D-10, D-12]
    acceptance:
      - "Adapt TASK-017-8, TASK-017-10, and TASK-017-11 generators and collectors to the merged test interfaces."
      - "Rerun profile controls for identity correlation, missing measurements, expected values, and verdict classification."
      - "Preserve both Phlo fields and separate authority labels in profile inputs and reports."
      - "Node conservation, carrier equivalence, and protocol proofs remain outside scope."

  - id: TASK-018-5
    title: "Run the post-merge comparative soak campaign"
    claims: [CLAIM-CASPER-SOAK-001, CLAIM-CASPER-SOAK-004]
    status: pending
    claimed_by: null
    assigned_to: ["@jeffrey-l-turner", "@jltatbeach"]
    assigned_on: 2026-09-22
    assignment_note: "The maintainer confirmed on 2026-09-22 that either handle may own any EPIC-018 task. The implementer claims the task with claimed_by when work starts."
    blocked_by: [TASK-018-3, TASK-018-4]
    decisions: [D-06, D-07, D-11]
    acceptance:
      - "The maintainer approves the post-merge matrix, resource budget, durations, and repetitions before dispatch."
      - "Run the merged baseline and isolated deferred-policy experiments with new run IDs and artifact digests."
      - "Compare against pre-merge evidence only when workload, environment, and metric definitions are compatible."
      - "Report recovery, retry expiry, duplicates, custody, finalization, work bounds, disk, and memory outcomes."
      - "Rerun the scan benchmark and concurrency gate. Preserve failures, timeouts, and incomplete outcomes."

  - id: TASK-018-6
    title: "Discharge post-merge claims and submit the formal harness PR evidence"
    claim_index: docs/claims/casper-soak-harness.md
    status: pending
    claimed_by: null
    assigned_to: ["@jeffrey-l-turner", "@jltatbeach"]
    assigned_on: 2026-09-22
    assignment_note: "The maintainer confirmed on 2026-09-22 that either handle may own any EPIC-018 task. The implementer claims the task with claimed_by when work starts."
    blocked_by: [TASK-018-5]
    decisions: [D-11]
    acceptance:
      - "Strict CbC discharge covers only the changed harness and profile artifacts and their required fixture bindings."
      - "The report separates harness model results, executable fixture results, and product observations. It makes no node-proof claim."
      - "No required pending or refuted claim is hidden by epic completion."
      - "The follow-on PR links the meeting, pre-merge handoff, actual #216 merge revision, and new evidence."
      - "Deferred-policy activation requires a separate team decision even when experimental evidence passes."

  - id: TASK-018-7
    title: "Run and record the 60-hour stability soak after the EPIC-017 changes are in master"
    claims: [CLAIM-CASPER-SOAK-001]
    status: blocked
    claimed_by: null
    assigned_to: ["@jeffrey-l-turner", "@jltatbeach"]
    assigned_on: 2026-09-28
    created_at: 2026-09-28
    origin: "The maintainer decided on 2026-09-28 that the approved 60-hour phase is a post-merge obligation. It is not a closure requirement for TASK-017-13 or for PR #436."
    blocked_by: [TASK-017-12, TASK-017-13]
    external_gate: "The merge commit of the EPIC-017 changes is an ancestor of origin/master."
    resource_approval: "The approval of 2026-09-22 applies: one 64 GB stability runner for each architecture, with a maximum lifetime of 64 hours. Both full 24-hour baselines must pass first. More repetitions are not approved."
    workflow_stage: campaign-stability-60h
    github_record: 473
    github_record_url: https://github.com/F1R3FLY-io/f1r3node-rust/issues/473
    github_record_label: post-merge-obligation
    github_record_obligation: O1
    github_record_note: "The maintainer requested issue 473 on 2026-09-28. It is the single record of all post-merge obligations of the stack, and this task is obligation O1. The automatic update is planned for the branch ci/soak-obligation-gate. The maintainer created that branch on 2026-09-28 from fix/soak-finalization-attribution, below feature/randomized-exercise-soak in the stack."
    stage_decision: "The maintainer confirmed the stage campaign-stability-60h on 2026-09-28."
    acceptance:
      - "The soaked revision is on master and contains the merge commit of the EPIC-017 changes."
      - "Each architecture completes the full 216,000-second workload window. A shortened window does not satisfy this task."
      - "The record names the run IDs, the revision, the seeds, the image digests, the terminal verdict, and the evidence digests."
      - "A failure, a timeout, or an infrastructure stop stays in the record. A later passing run does not remove it."
      - "The obligation record closes only on passing evidence for the two architectures."
---
```

**Start condition:** PR #216 must merge before this follow-on branch starts. TASK-018-1 enforces the external gate explicitly.

**Current state:** Blocked. No follow-on branch, PR, model run, or soak run has been created.

---

### EPIC-013: Release Process and Deployment Trains

```yaml
---
epic_id: EPIC-013
title: "Release Process and Deployment Trains"
status: in_progress
priority: p1
user_story: null
blocked_by: []
created_at: 2026-08-19
claimed_by: claude-session-838e6241
claimed_at: 2026-08-19T00:00:00Z
tasks:
  - id: TASK-013-1
    title: "Specify and ratify the release process (docs/release-process.md)"
    status: complete
    completed_at: 2026-08-19T00:00:00Z
    branch: feature/release-process-implementation
    notes:
      - "All 13 Section 19 items ratified 2026-08-19. Two amendments: the regression verdict is advisory with maintainer review plus an OCI Notifications alert, and one infra-failure restart is permitted when 60h coverage is preserved."
      - "Includes the soak terminology rename (60h stability soak, dev integration soak, Shard soak-in), the Section 17.1 trigger and duration table, and glossary entries."
  - id: TASK-013-2
    title: "Phase 1: evidence-only release automation"
    status: complete
    completed_at: 2026-08-19T00:00:00Z
    branch: feature/release-process-implementation
    notes:
      - "release-evidence.yml generates exact-run evidence; release.yml and soak-in.yml are held-state stubs; release-evidence.sh plus unit tests and the test-release-workflows.sh contract guard are in place."
  - id: TASK-013-3
    title: "Phase 2: canary publication (canary-publish.yml)"
    status: complete
    completed_at: 2026-10-16
    completion_evidence: "canary-publish.yml publishes canary prereleases from master runs, for example v0.4.46-canary.3730 on 2026-10-16."
    branch: feature/release-phase2-canary-publication
    blocked_by: []
    notes:
      - "Implemented as canary-publish.yml: workflow_run on CI completion publishes the immutable canary tag, prerelease, and Docker Hub images by digest from the run's own artifacts; ineligible runs skip cleanly. Evidence upgrades to publication_mode: canary via release-evidence.sh record-images. OCIR canary deferred to Phase 3 (registry location is secret material). Remains in_progress until the first live master run proves it."
    acceptance:
      - "canary-publish.yml publishes immutable canary tags, prereleases, and images from tested artifacts on release-eligible master runs"
  - id: TASK-013-4
    title: "Phase 3: artifact-based validation (candidate digest modes)"
    status: in_progress
    branch: feature/release-phase3-candidate-digest-validation
    blocked_by: [TASK-013-5]
    notes:
      - "2026-08-22: stacked on Phase 4 (feature/release-phase4-promotion-controller). Registry decision ratified by the maintainer: OCIR is canonical for candidate gates, Docker Hub stays as the dual-published public mirror, no sync service."
      - "canary-publish.yml pushes the same index to OCIR; evidence records images.ocir_index_digest, which the validator requires to equal the Docker Hub index digest. The OCIR repository path never enters evidence."
      - "oci-validation.yml gains candidate_tag (exact-candidate mode); reusable-oci-validation.yml pulls each architecture image from OCIR by digest instead of building. merge-recovery-soak.yml gains candidate_tag, pulls the amd64 image by digest, and carries the tag through an in-window restart."
      - "Both gate workflows publish Section 8.1 documents with release-gate-evidence.sh from a publish_candidate_evidence job under release-credentials, plus the release-candidate marker that resumes release.yml. test-release-gate-evidence.sh proves the writer against release-gates.sh."
      - "promote-release.sh and release.yml copy the stable tag and latest into OCIR as well as Docker Hub."
      - "The regress alert reuses the soak's existing ONS verdict email; promotion holds until maintainer-review.json is uploaded."
      - "2026-08-22 multi-agent review of PR #325: gate documents carry candidate_evidence_sha256 and are written from the evidence file the run kept as a same-run artifact, never a re-downloaded release asset; release-gates.sh requires that digest to equal the evidence under evaluation. A candidate soak restart must name restart_of_run_id and match the original run's soak-window artifact (candidate, attempt 0, weekend, end epoch); coverage_preserved is true only for a verified restart."
    hygiene_note: "2026-10-16 hygiene: PR #325 merged. Open: one exact-candidate OCI validation run and one candidate weekend soak with Section 8.1 documents."
    acceptance:
      - "merge-recovery-soak.yml and oci-validation.yml consume the candidate image digest without rebuilding"
      - "The canary publisher publishes the same index digest to OCIR and Docker Hub, and evidence records the OCIR digest"
      - "One exact-candidate OCI validation run and one candidate weekend soak publish Section 8.1 documents that release-gates.sh evaluates as pass"
      - "Optional hardening: a read-only OCIR pull token replaces OCIR_AUTH_TOKEN in the soak and OCI validation pull steps (the OCIR_* secrets are repository-scoped and already readable there, verified 2026-08-22)"
  - id: TASK-013-5
    title: "Phase 4: stable promotion controller"
    status: in_progress
    branch: feature/release-phase4-promotion-controller
    blocked_by: [TASK-013-3]
    notes:
      - "2026-08-22: release-gates.sh evaluates the eight Section 8 gates from JSON documents only (pass, hold, or fail; exit 0, 10, or 20) and promote-release.sh plans Section 11 steps 4 to 14 from observed stable state, verifies binaries, emits stable-release-evidence.json, and bumps the next version. release.yml replaces the held stub: a read-only gates job, then a promote job under release-credentials that copies the image by digest with imagetools create, creates the verified stable tag and release, moves latest, and opens the next-version pull request. test-release-gates.sh, test-promote-release.sh, and the updated test-release-workflows.sh contract guard run in CI."
      - "Section 8.1 defines the gate-evidence contract that Phase 3 must publish as candidate prerelease assets. Until Phase 3 lands, the OCI, soak, and verdict gates hold, so no candidate is promotable end to end."
      - "The regress-verdict OCI Notifications alert belongs to the soak workflow (Phase 3); the controller holds on regress until maintainer-review.json accepts it."
      - "2026-08-22 multi-agent review of PR #323: fail-closed gate evaluation (a malformed document fails its gate, the report always holds all eight gates), API-verified run identity for the OCI and soak documents, API-verified reviewer permission for maintainer-review.json, resume verifies existing release assets and refuses when a newer stable exists, latest is verified after the move, the next-version step is idempotent and keeps the token out of the remote URL, and the workflow_run resume is bound to a default-branch dispatch of a gate workflow whose marker names the evidence source. Concurrency was already serialized by the concurrency group; documented in Section 11.1."
    hygiene_note: "2026-10-16 hygiene: PR #323 merged. Open: one live promotion of a candidate to a stable tag. Only canary prereleases exist."
    acceptance:
      - "release.yml performs exact-candidate promotion via release-gates.sh and promote-release.sh"
      - "A regress verdict publishes an OCI Notifications alert to the soak-report list and holds promotion for documented maintainer review"
      - "The release-credentials environment exists with DOCKERHUB_USERNAME and DOCKERHUB_TOKEN and required reviewers"
      - "One live promotion of a Phase 3 candidate publishes a stable tag, release, and image whose digest equals the candidate index"
  - id: TASK-013-6
    title: "Phase 5: Deployment Trains"
    status: in_progress
    branch: feature/release-phase5-deployment-trains
    blocked_by: [TASK-013-4]
    notes:
      - "2026-08-22: release-train.sh validates schema 1 and 2 manifests, the member chain (bottom member targets integration_branch, each later member targets the preceding member), head ancestry from compare documents, merged-member merge-commit topology, the source version and publishing-only reservation, and picks or dispatches the ci.yml run for head_sha. deployment-train.yml runs Section 13.2 steps 1 to 9 from the default branch with actions:write only for the ci.yml dispatch and uploads the train-record artifact. test-release-train.sh covers 18 rejections; test-release-workflows.sh guards the workflow; ci.yml validates every manifest under .github/deployment-trains/."
      - ".github/deployment-trains/key-contention.yml is the non-publishing rehearsal for #299 -> #312 -> #319 -> #311 at the heads observed 2026-08-22. The live stack currently fails the ancestry check: #311's head 6c70d818a predates #319's last two commits (325bbb28b, 80f0a3b6a). The rehearsal will reject until #311 is re-based on #319 and the manifest head_sha is updated."
      - "Remaining for this task: train canary creation through canary-publish.yml (Section 4.2 tag format, train_id in evidence), train_gates evaluation in release-gates.sh from manifest required_gates, recorded-member-head reachability in promote-release.sh, and the Section 13.3 re-validation trigger after a member merge."
      - "2026-08-22: release-process.md Section 13.1.1 adds schema_version 2 stack manifests. A stack train binds the top-of-stack head as its one candidate; members merge bottom-up with true merge commits. Setup steps 4 to 6 (member chain, head ancestry, merged-member topology) and the validator depend on no earlier phase; canary, digest-bound gates, and promotion depend on Phases 2 to 4."
      - "2026-08-22 multi-agent review of PR #321: Section 13.2 is one numbered sequence; the member base rule points to the preceding member; merge method is re-validated after each member merge and every recorded member head is verified at promotion, which closes the force-push window; the CI filter text matches ci.yml."
      - "blocked_by encodes the stack merge order PR #322 -> #323 (Phase 4) -> #325 (Phase 3) -> #321 (Phase 5), which is also the code-dependency order: Phase 3 implements the Section 8.1 contract Phase 4 defines. Phase 4 becomes operational end to end only after Phase 3 publishes gate documents; that is a runtime dependency, not a merge dependency."
      - "ci.yml runs pull-request CI for bases dev, master, staging, trying, and feature/**. A member whose base is outside that set (fix/**, formal/**) gets no pull-request run; train setup requires one successful ci.yml run for head_sha from any event and dispatches one when none exists (Section 13.2 step 9)."
      - "Rehearsal candidate for the stack-train step: the key-contention stack PR #299 -> #312 -> #319 -> #311 (EPIC-016), non-publishing, no version reservation."
      - "2026-08-23 multi-agent review of PR #328: plan-ci also requires head_repository.full_name to match (the run list reports the base repository for every run); a merged member proves merge-commit reachability from integration_branch through a reach-<N>.json compare document; a member whose predecessor has merged may target integration_branch, because GitHub retargets the pull request when the merged branch is deleted; setup fails fast on a member head outside this repository. 23 rejection cases plus merged and retargeted acceptance paths."
    hygiene_note: "2026-10-16 hygiene: PRs #328 and #321 merged. Open: the single-train and stack-train rehearsals. deployment-train.yml has no run."
    acceptance:
      - "deployment-train.yml validates manifests under .github/deployment-trains/ and starts trains"
      - "The validator accepts schema_version 1 and 2, and rejects a stack member with a foreign base, broken head ancestry, or a squash or rebase merge"
      - "Setup dispatches ci.yml on head_sha when no successful run exists for that SHA and records the run identifier as CI evidence"
      - "One non-publishing single-train rehearsal completes"
      - "One non-publishing stack-train rehearsal completes on a stacked pull-request set"
      - "The cost-accounting train (PR #216) publishes first"
  - id: TASK-013-7
    title: "Phase 6: Shard soak-in scheduling"
    status: in_progress
    blocked_by: [EPIC-014]
    notes:
      - "The release trigger is implemented: soak-in.yml fires on stable release publication (prereleases gate out) while enrollment stays held until the EPIC-014 test net exists."
    acceptance:
      - "soak-in.yml gains a release trigger: one enrollment per stable release tag"
      - "The deferred parameters (soak-in period length, Anchor criteria, test net composition) are set and ratified"
  - id: TASK-013-8
    title: "Tag and publish CA and master images after successful 60-hour soaks"
    status: in_progress
    branch: ca/ci-tag-and-publish-ca-release-after-60h-soak
    claimed_by: codex-session-ca-release
    claimed_at: 2026-12-22T12:32:19Z
    acceptance:
      - "A successful 60-hour soak of the current ca-release head produces an annotated tag from the node version and soak run number."
      - "A failed, short or superseded run cannot authorize publication. A retry never moves a tag."
      - "Tag CI publishes the approved CA images to Docker Hub and OCIR. A ca-release push cannot publish before the soak."
      - "A passing [60h stability soak](Glossary.md#60h-stability-soak) of a master candidate publishes the recorded index to both registries under the RC tags. Stable promotion retains all gates."
---
```

**Context:** `docs/release-process.md` is the ratified specification. This PR (feature/release-process-implementation, PR #279) delivers TASK-013-1 and TASK-013-2; later phases follow the Section 18 migration plan on follow-on branches.

---

### EPIC-014: Test Net (Continuously Running Shards)

```yaml
---
epic_id: EPIC-014
title: "Test Net (Continuously Running Shards)"
status: pending
priority: p2
user_story: null
blocked_by: [EPIC-013]
created_at: 2026-08-19
tasks:
  - id: TASK-014-1
    title: "Design the test net (topology, lifecycle, upgrade path)"
    status: pending
  - id: TASK-014-2
    title: "Stand up the test net on OCI from existing fleet tooling"
    status: pending
  - id: TASK-014-3
    title: "Wire Shard soak-in enrollment and Anchor promotion into the test net"
    status: pending
  - id: TASK-014-4
    title: "Open selected test net shards to partners and customers"
    status: pending
---
```

**Context:** Unlike the soaks, which create a fresh shard per iteration, this epic delivers the test net: shards that run continuously. **Mechanism sketch (brief by intent — a follow-on branch/PR carries the design):** long-lived OCI instances run stable releases as test net members, reusing the existing fleet tooling (runner launch, monitoring, ONS alerts, soak dashboard) as the foundation. Each weekly stable release enrolls new nodes through the Shard soak-in (`docs/release-process.md` Section 12); nodes that complete the soak period gain the Anchor role. The test net is primarily internal release-validation infrastructure and also serves select partners and customers. This epic delivers the test net that release-process Phase 6 requires; the deferred Shard soak-in parameters are set here.

---

### EPIC-012: Open-Issue Remediation PR Queue

```yaml
---
epic_id: EPIC-012
title: "Open-Issue Remediation PR Queue"
status: pending
priority: p0
user_story: null
blocked_by: []
created_at: 2026-08-12
claimed_by: null
claimed_at: null
execution_contract:
  base_branch: dev
  task_unit: "one task = one branch = one pull request"
  merge_policy: "Start each unblocked branch from current origin/dev; after a dependency merges, start or rebase its dependent branch onto the updated origin/dev. Do not silently stack unrelated tasks."
  issue_policy: "Put Refs #N in every PR body. Because these PRs target dev rather than the default branch, close an issue only after the fix is promoted to master and its acceptance evidence is confirmed."
  completion_policy: "A task reaches review only when its acceptance checks and focused regression tests pass; it reaches complete only when the PR is merged."
tasks:
  - id: TASK-012-1
    title: "Contain AI system-contract failures without crashing the node"
    status: pending
    issues: [11]
    base_branch: dev
    branch: fix/ai-contract-failure-isolation
    proposed_pr_title: "fix(rholang): isolate AI system-contract failures"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "HTTP 5xx, timeout, and malformed responses from every external AI system contract become typed deploy failures rather than process panics"
      - "The node remains responsive and can process a subsequent valid deploy"
      - "Focused tests cover the failure path and successful recovery"

  - id: TASK-012-2
    title: "Align node readiness with Casper readiness"
    status: pending
    issues: [12]
    base_branch: dev
    branch: fix/casper-aware-readiness
    proposed_pr_title: "fix(node): report ready only after Casper initialization"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "The wait/readiness surface remains false until Casper can serve exploratory deploys"
      - "Observer startup cannot report ready during the Casper-unavailable window"
      - "Regression coverage reproduces the documented observer --wait sequence"

  - id: TASK-012-3
    title: "Reject stale-chain peers after a network-ID relaunch"
    status: in_progress
    issues: [13]
    base_branch: dev
    branch: fix/genesis-bound-peer-handshake
    proposed_pr_title: "fix(network): bind peer sessions to genesis identity"
    pull_request: 709
    claimed_by: null
    blocked_by: []
    decision: "2026-10-06: mixed-version operation is not supported. There is no production network, so all nodes of a network upgrade together and there is no compatibility setting. The third acceptance item is met by the rollout section in docs/comm/README.md, not by a mixed-version test."
    design: "docs/comm/README.md#chain-identity"
    acceptance:
      - "The peer handshake carries an immutable genesis/chain identity in addition to networkId"
      - "Peers from an old chain with the same networkId are rejected before dependency fetching or block processing"
      - "Compatibility and mixed-version rollout behavior are documented and tested"

  - id: TASK-012-4
    title: "Publish deb and rpm node packages from CI"
    status: pending
    issues: [14]
    base_branch: dev
    branch: feat/linux-package-artifacts
    proposed_pr_title: "feat(ci): publish deb and rpm node packages"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Release CI builds amd64 and arm64 deb/rpm artifacts with the node binary, service definition, and default configuration"
      - "Package installation, version reporting, and clean removal are smoke-tested"
      - "Artifact naming and supported-platform documentation are updated"

  - id: TASK-012-5
    title: "Replace HOCON with a maintained configuration format"
    status: pending
    issues: [15]
    base_branch: dev
    branch: feat/config-format-migration
    proposed_pr_title: "feat(config): migrate node configuration away from HOCON"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "A maintained parser and canonical configuration format replace the unmaintained HOCON dependency"
      - "Existing operator configuration has a documented compatibility or conversion path"
      - "Configuration precedence, defaults, malformed-input behavior, and representative production configs are tested"

  - id: TASK-012-6
    title: "Extend DeployData parameters to all supported Rholang values"
    status: pending
    issues: [17]
    base_branch: dev
    branch: feat/deploy-parameter-types
    proposed_pr_title: "feat(api): extend DeployData parameter value types"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "DeployData parameters support tuple, list, set, map, Nil, and URI values without lossy conversion"
      - "Protobuf/JSON compatibility and deterministic normalization are covered"
      - "Existing parameter clients remain compatible or receive a documented migration path"

  - id: TASK-012-7
    title: "Expose DeployData parameters through the observer Web API"
    status: pending
    issues: [16]
    base_branch: dev
    branch: feat/web-api-deploy-parameters
    proposed_pr_title: "feat(web-api): expose DeployData parameters"
    claimed_by: null
    blocked_by: [TASK-012-6]
    acceptance:
      - "Observer HTTP responses expose the complete parameter representation introduced by TASK-012-6"
      - "OpenAPI documentation and serialization tests cover every supported parameter type"
      - "Responses for deploys without parameters remain backward compatible"

  - id: TASK-012-8
    title: "Exclude persistently nonparticipating validators from finality weight safely"
    status: pending
    issues: [18]
    base_branch: dev
    branch: fix/participation-based-finality-committee
    proposed_pr_title: "fix(consensus): derive finality committee from finalized participation"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "A validator that bonds and activates but never produces cannot stall finalization indefinitely"
      - "Participation is derived from finalized evidence; young-DAG and minority-finalization safety are preserved"
      - "Tests cover never-started, temporarily offline, resumed, and newly activated validators"

  - id: TASK-012-9
    title: "Synchronize canonical Rholang resources after the parser upgrade"
    status: pending
    issues: [19]
    base_branch: dev
    branch: chore/sync-rholang-resources
    proposed_pr_title: "chore(rholang): sync canonical resource contracts"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "The listed system and test .rho files are reconciled with their canonical implementations"
      - "Multi-binding and @=* pattern syntax are covered by parser regressions"
      - "The full affected contract test suites pass and obsolete parser workarounds are removed"

  - id: TASK-012-10
    title: "Cache fault tolerance for finalized-block API queries"
    status: pending
    issues: [22]
    base_branch: dev
    branch: perf/cache-finalized-fault-tolerance
    proposed_pr_title: "perf(block-api): cache finalized-block fault tolerance"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Finalized block metadata stores the computed fault-tolerance value at finalization time"
      - "Block API queries use the cache only for finalized blocks and retain live computation for non-finalized blocks"
      - "Correctness and deep-history performance regressions are tested"

  - id: TASK-012-11
    title: "Remove the 129-term random-split overflow"
    status: pending
    issues: [34]
    base_branch: dev
    branch: fix/rholang-random-split-overflow
    proposed_pr_title: "fix(rholang): prevent random-split identifier overflow"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Par values at the 128/129/256 boundaries reduce without panic"
      - "The split identifier uses a range-compatible type or returns a structured error"
      - "Generated regression cases cover both CLI and interpreter paths"

  - id: TASK-012-12
    title: "Keep LFS-synced observers inside the imported DAG horizon"
    status: pending
    issues: [37]
    base_branch: dev
    branch: fix/lfs-observer-parent-horizon
    proposed_pr_title: "fix(observer): bound post-LFS parent validation to imported history"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Normal block validation after LFS sync never requires DAG hashes or roots below the imported horizon"
      - "A fresh observer catches up beyond approved-state height on a long-running shard"
      - "The regression is distinct from reporter replay coverage in PR #210"

  - id: TASK-012-13
    title: "Install RhoSpecContract as a genesis resource"
    status: pending
    issues: [41]
    base_branch: dev
    branch: feat/genesis-rhospec-contract
    proposed_pr_title: "feat(genesis): install the RhoSpec contract"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "RhoSpecContract is available from ordinary nodes without test-resource paths"
      - "Genesis registration is deterministic and its URI is documented"
      - "Existing RhoSpec tests consume the genesis-installed contract"

  - id: TASK-012-14
    title: "Resolve the PR #488 deferred review checklist"
    status: pending
    issues: [44]
    base_branch: dev
    branch: refactor/rejected-deploy-storage-followups
    proposed_pr_title: "refactor(casper): resolve rejected-deploy review follow-ups"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Every still-applicable item in issue #44 is implemented or dispositioned explicitly in the PR body"
      - "Duplicated deploy/rejected-deploy storage logic is consolidated without weakening encapsulation"
      - "Recovery-cycle, persistence, and storage regressions pass"

  - id: TASK-012-15
    title: "Resolve the PR #491 mergeable-channel review checklist"
    status: pending
    issues: [46]
    base_branch: dev
    branch: refactor/mergeable-channel-followups
    proposed_pr_title: "refactor(rspace): resolve mergeable-channel review follow-ups"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Every still-applicable item in issue #46 is implemented or dispositioned explicitly in the PR body"
      - "Tag identity derivation has one source of truth and hot-path avoidable allocations are removed"
      - "Mergeable-channel semantic and performance regressions pass"

  - id: TASK-012-16
    title: "Widen token vault arithmetic to BigInt"
    status: pending
    issues: [49]
    base_branch: dev
    branch: feat/bigint-token-vaults
    proposed_pr_title: "feat(rholang): support BigInt token vault balances"
    claimed_by: null
    blocked_by: [TASK-012-9]
    acceptance:
      - "NonNegativeNumber and MakeMint support balances and transfers above 2^63-1"
      - "New registry URIs provide an explicit protocol migration boundary"
      - "10^30 round-trip, negative-value rejection, bridge compatibility, and genesis determinism are tested"

  - id: TASK-012-17
    title: "Characterize and improve intra-deploy Par execution scaling"
    status: pending
    issues: [50]
    base_branch: dev
    branch: perf/rholang-par-scaling
    proposed_pr_title: "perf(rholang): address intra-deploy Par scaling"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "A reproducible benchmark separates reducer serialization, RSpace contention, replay overhead, and scheduler limits"
      - "The PR either implements a measurable bounded speedup or documents and enforces the intended sequential contract"
      - "Play/replay determinism and cost accounting remain unchanged"

  - id: TASK-012-18
    title: "Accept and print unsuffixed floating-point literals consistently"
    status: pending
    issues: [75]
    base_branch: dev
    branch: fix/rholang-float-literals
    proposed_pr_title: "fix(rholang): normalize floating-point literal syntax"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Unsuffixed and f64-suffixed literals parse to the same f64 value"
      - "Printing has one canonical round-trippable representation"
      - "Parser, normalizer, protobuf, and CLI round-trip boundaries are tested"

  - id: TASK-012-19
    title: "Instrument finality-frontier and long-running merge cost"
    status: pending
    issues: [45, 105]
    base_branch: dev
    branch: perf/instrument-finality-frontier
    proposed_pr_title: "perf(consensus): instrument frontier and merge-cost growth"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Metrics separate finalizer/oracle time, merge-scope construction, fallback rate, frontier width, and per-block storage cost"
      - "A bounded automated scenario reproduces the growth signature from both issues"
      - "The evidence identifies which subsequent fix owns each bottleneck rather than inferring causality from wall-clock latency"

  - id: TASK-012-20
    title: "Bound finality work as the unfinalized frontier grows"
    status: pending
    issues: [105]
    base_branch: dev
    branch: fix/bounded-finality-frontier
    proposed_pr_title: "fix(consensus): bound finality work over the DAG frontier"
    claimed_by: null
    blocked_by: [TASK-012-19]
    acceptance:
      - "Empty-block finalization latency no longer grows monotonically with frontier width"
      - "Any incremental cache or bound is invalidated deterministically on DAG/finality changes"
      - "Long-running empty-block and adversarial wide-frontier regressions pass without weakening finality safety"

  - id: TASK-012-21
    title: "Prevent long-running multi-parent merge-scope degradation"
    status: pending
    issues: [45]
    base_branch: dev
    branch: fix/bounded-merge-scope-growth
    proposed_pr_title: "fix(casper): bound long-running multi-parent merge scope"
    claimed_by: null
    blocked_by: [TASK-012-19, TASK-012-20]
    acceptance:
      - "Multi-parent merge remains the normal path after thousands of heartbeat blocks"
      - "merge_scope_too_large fallback does not grow to dominate steady-state operation"
      - "A multi-hour-equivalent accelerated regression preserves state and finalization progress"

  - id: TASK-012-22
    title: "Profile the exhaustive TLA+ configurations without guessed caps"
    status: pending
    issues: [206]
    base_branch: dev
    branch: ci/profile-exhaustive-tla
    proposed_pr_title: "ci(formal): profile exhaustive TLA configurations"
    claimed_by: null
    blocked_by: [EPIC-011]
    acceptance:
      - "All three exhaustive configurations run uncapped on a sufficiently large runner"
      - "Wall-clock, peak memory, state count, and completion/violation outcomes are recorded per configuration"
      - "The PR contains no blind timeout increase and proposes measured caps only for configurations that complete"

  - id: TASK-012-23
    title: "Schedule an expected-green exhaustive formal-verification tier"
    status: pending
    issues: [206]
    base_branch: dev
    branch: ci/schedule-exhaustive-tla
    proposed_pr_title: "ci(formal): schedule measured exhaustive TLA coverage"
    claimed_by: null
    blocked_by: [TASK-012-22]
    acceptance:
      - "Completable exhaustive configurations run on a nightly or weekly schedule with evidence-derived caps"
      - "MC_EquivocationDetector receives an explicit retire/manual-reference/alternative-engine disposition"
      - "Timeout, violation, infrastructure failure, and success remain distinct outcomes"

  - id: TASK-012-24
    title: "Measure cgroup-accounted memory during high-cap load"
    status: pending
    issues: [244]
    base_branch: dev
    branch: perf/cgroup-memory-observability
    proposed_pr_title: "perf(soak): report cgroup-accounted node memory"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Load reports capture cgroup memory.current/usageBytes alongside workingSetBytes and container restart reason"
      - "Fast LMDB mmap or allocator spikes are visible before an OOM kill"
      - "A cap 60-75 sweep records the actual memory ceiling and distinguishes budget pressure from a leak"

  - id: TASK-012-25
    title: "Remove the post-jemalloc high-load OOM ceiling"
    status: pending
    issues: [244]
    base_branch: dev
    branch: fix/jemalloc-high-load-memory
    proposed_pr_title: "fix(node): bound allocator memory under concurrent load"
    claimed_by: null
    blocked_by: [TASK-012-24]
    acceptance:
      - "The fix follows measured evidence: tune jemalloc, reduce allocation-heavy hot paths, or change the supported resource envelope explicitly"
      - "The affected profile completes the agreed cap sweep without OOM restart"
      - "The #146 throughput/lock-contention improvement is retained"

  - id: TASK-012-26
    title: "Deduplicate protocol and runtime constants"
    status: pending
    issues: [245]
    base_branch: dev
    branch: refactor/shared-node-constants
    proposed_pr_title: "refactor(node): consolidate duplicated protocol constants"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Shared LFS backoff, retry, API threshold, keepalive, cache, and page-size values have one named source or an explicit documented distinction"
      - "Requester/responder agreement values cannot drift across sibling modules"
      - "Behavior remains unchanged and focused tests assert the shared values"

  - id: TASK-012-27
    title: "Move operator-tunable constants into configuration"
    status: pending
    issues: [245]
    base_branch: dev
    branch: feat/configurable-runtime-limits
    proposed_pr_title: "feat(config): expose runtime cache and retry limits"
    claimed_by: null
    blocked_by: [TASK-012-26, TASK-012-5]
    acceptance:
      - "Runtime-manager caches, block-retriever timings/caps, startup deadlines, and network timeouts are configurable with safe defaults"
      - "Configuration names, units, bounds, and disabled-value semantics are documented"
      - "Default behavior matches the pre-change constants and invalid values fail closed"

  - id: TASK-012-28
    title: "Finish safe legacy-name migration with compatibility fallbacks"
    status: pending
    issues: [246]
    base_branch: dev
    branch: chore/f1r3fly-name-cleanup
    proposed_pr_title: "chore(node): finish the F1R3FLY naming migration"
    claimed_by: null
    blocked_by: []
    acceptance:
      - "Key/config/data paths, binary naming, metrics service tag, user-facing token text, tests, and scripts use F1R3FLY names"
      - "Existing rnode.conf, key, and data paths have a warning-backed compatibility fallback for one release"
      - "rho:rchain alias behavior is decided, implemented consistently, and documented"

  - id: TASK-012-29
    title: "Introduce a compatible successor to the rnode peer URI scheme"
    status: pending
    issues: [246]
    base_branch: dev
    branch: feat/f1r3fly-peer-uri-scheme
    proposed_pr_title: "feat(network): introduce the f1r3fly peer URI scheme"
    claimed_by: null
    blocked_by: [TASK-012-28]
    acceptance:
      - "Nodes parse both legacy rnode:// and new f1r3fly:// addresses during a documented transition window"
      - "Nodes emit the new scheme only when compatibility permits"
      - "Mixed-version discovery, bootstrap configuration, CLI parsing, and eventual legacy-removal criteria are tested and documented"
  - id: TASK-012-30
    title: "Bind ephemeral CI runners to the run that launched them"
    status: pending
    issues: []
    base_branch: dev
    branch: fix/ci-ephemeral-runner-run-binding
    proposed_pr_title: "fix(ci): bind ephemeral runners to their launching run"
    claimed_by: null
    blocked_by: []
    notes:
      - "2026-08-23: three Heavy Pipelines overlapped (#316 re-run, #328, #329). Launch Ephemeral Runners starts exactly two amd64 and two arm64 VMs per run, but GitHub assigns queued jobs to runners by label only, so the pool is shared. PR #328's amd64-docker job took PR #329's second amd64 VM (ci-eph-...-042856-6d1807) five minutes before #329's integration jobs queued; #329's amd64-subprocess then waited with no runner until the run was cancelled and re-run in full. Same symptom as the re-run-failed-jobs trap, different cause."
      - "The per-run label is the minimal fix: launch-runner.sh registers each VM with an extra label run-<GITHUB_RUN_ID>, and the ephemeral jobs add that label to runs-on. Idle VMs from another run then never match."
    acceptance:
      - "Each ephemeral runner registers with a label that names the run that launched it, and every ephemeral job in _integration-pipeline.yml requires that label"
      - "Two Heavy Pipelines started within one minute of each other both complete without a job waiting on a runner that another run consumed"
      - "An idle ephemeral VM that its run no longer needs still self-terminates on the idle timeout"

  - id: TASK-012-31
    title: "Plan deploy pool read reuse for issue #711"
    status: complete
    issues: [711]
    pr_base_branch: dev
    branch: perf/711-deploy-pool-snapshot
    claimed_by: null
    claimed_at: null
    completed_at: 2026-10-19
    blocked_by: []
    notes:
      - "The user requested investigation and a plan before implementation."
      - "The plan belongs in docs/plans/issue-711-deploy-pool-snapshot.md."
      - "The plan records snapshot behavior, S1 through S8, stage metrics, regression tests, and the independent PR #730."
    acceptance:
      - "The plan identifies the four reads, the shared snapshot boundary, and the relevant claim requirements."
      - "The plan defines regression tests, measurement criteria, and the pull request target dev."
      - "The investigation changes no Rust code and creates no commit or pull request."

  - id: TASK-012-32
    title: "Reuse the deploy pool snapshot during block creation"
    status: review
    issues: [711]
    pr: "https://github.com/F1R3FLY-io/f1r3node-rust/pull/771"
    pr_base_branch: dev
    branch: perf/711-deploy-pool-snapshot
    claimed_by: null
    claimed_at: null
    blocked_by: []
    notes:
      - "Implement docs/plans/issue-711-deploy-pool-snapshot.md."
      - "Preserve admission statements S1 through S8 and the existing stage metric definitions."
    progress: "All 72 focused unit tests and 15 focused integration tests pass. Formatting and workspace clippy pass. The full release suite remains in progress."
    acceptance:
      - "Normal proposal preparation performs one full deploy pool read, and RecoveryEmpty performs none."
      - "Both statistics functions and selection use the same captured deploy set."
      - "Scope checks stop at the first matching deploy through any."
      - "Snapshot, admission, quarantine, retry, and metric regression tests pass."
      - "The pull request targets dev and records the test results and claim evidence."
  - id: TASK-012-34
    title: "Report the chain quarantine length in the epoch API"
    status: in_progress
    issues: [1111]
    pr_base_branch: dev
    branch: fix/1111-chain-quarantine-length
    claimed_by: human-Nama21yo@users.noreply.github.com
    claimed_at: 2026-12-01
    notes: "AI-assisted implementation and review. The follow-up adds TLA+ refutation, Rocq construction, source digests, and a decoder regression for parallel Rholang terms. The consensus getter now returns all six parameters in one query; genesis must be regenerated. Results are in docs/cbc-evidence/runs/chain-quarantine-1212-single-query/report.json. CLAIM-CHAIN-QUARANTINE-LENGTH-001 remains pending independent acceptance; the older Casper buffer claim is not discharged."
    acceptance:
      - "Startup reads the quarantine length from the approved chain state and adopts it over local configuration."
      - "The epoch API reports the adopted quarantine length for finalized and explicitly selected blocks."
      - "The consensus getter returns quarantine length as its sixth field in one query; genesis must be regenerated."
      - "Regression tests cover divergent local settings, zero, malformed results, and integer bounds."
      - "Focused tests, formatting, compilation, and Clippy pass."
  - id: TASK-012-35
    title: "Publish soak checkpoints after the first 24 hours"
    status: in_progress
    issues: [1380]
    pr_base_branch: dev
    branch: fix/soak-checkpoint-token-expiry
    claimed_by: codex-soak-checkpoint-token-expiry
    claimed_at: 2026-12-14
    notes: "Issue #1380, defect 1. Keep the scheduler App key in OCI Vault."
    acceptance:
      - "The checkpoint dispatcher uses fresh credentials after hour 24."
      - "The dispatcher rejects an unrelated run or artifact. A dispatch failure lets the soak continue."
      - "The dashboard shows a checkpoint after hour 24 of a live weekend soak."
  - id: TASK-012-36
    title: "Isolate manual soaks from scheduled soaks"
    status: in_progress
    pr_base_branch: dev
    branch: fix/soak-manual-dispatch-isolation
    claimed_by: codex-soak-manual-dispatch-isolation
    claimed_at: 2026-12-15
    pull_request: 1395
    review_requested_at: 2026-12-15
    review_type: multi-provider
    notes: "Manual run 49570053263 cancelled scheduled run 49455660565 during iteration 49. See [soak routing](ci.md#soak-routing)."
    acceptance:
      - "Manual runs use separate concurrency groups and runner labels. They keep their artifacts without updating the scheduled dashboards."
      - "Retries keep the original routing. Release train gates keep their dedicated groups."
      - "Reports distinguish an interrupted iteration from a failed test. An interrupted run cannot pass."
  - id: TASK-012-37
    title: "Prevent cancelled CI runs from reporting gate failures"
    status: in_progress
    pr_base_branch: dev
    branch: fix/ci-cancelled-job-gate-handling
    claimed_by: codex-session-ci-gates
    claimed_at: 2026-12-16T00:44:22Z
    notes: "Runs 49675548626 and 49675322612 reported gate failures after cancellation. See [workflow cancellation](ci.md#workflow-cancellation)."
    acceptance:
      - "The workflow tests check that cancellation stops the coverage, Casper, and integration gates, including the integration gates for forks."
      - "On active runs, missing required coverage and failed test results still fail their checks."
  - id: TASK-012-38
    title: "Preserve capacity failures in soak reports and checkpoints"
    status: in_progress
    pr_base_branch: dev
    branch: fix/issue-1187-regression
    pull_request: 1422
    claimed_by: codex-session-soak-1187
    claimed_at: 2026-12-18T04:08:25Z
    notes: "PR #1422 fixes reporting for issue #1187. Cleanup admission accepted all 25 signed artifacts with zero gaps. The cause of the memory increase remains open."
    acceptance:
      - "The [soak harness](Glossary.md#soak-harness) reports passive p50 and p95 from current phase logs and compares eligible runs in the same series."
      - "A failed or cancelled capacity check remains visible in checkpoints, including a recovered checkpoint, and fails the final verdict."
      - "The maintainer signs the updated [cleanup evidence](designs/soak-cleanup-verification.md#operator-procedure). The cleanup admission check reports zero gaps."
  - id: TASK-012-39
    title: "Make the Casper horizon requester test deterministic and handle HTTP 502 in CI"
    status: in_progress
    pr_base_branch: dev
    branch: fix/1434-make-lfs-fixture-deterministic-harden-502-lychee
    claimed_by: codex-session-lfs-1434
    claimed_at: 2026-12-18T16:23:14Z
    notes:
      - "Issue #1434 tracks the intermittent truncation assertion in the test from PR #1334."
      - "On macOS, the test passed 25 consecutive runs. Casper shard 1 of 2 passed all 1,113 tests twice."
      - "PR #1433 also failed the [Markdown Link Check](ci.md#markdown-link-check) when GitHub returned HTTP 502 twice for PR #940."
    acceptance:
      - "The byte limit forces the exporter to omit a requested value. The requester uses the last path of that page to retrieve it."
      - "The test verifies all imported values and passes repeatedly in isolation and in the Casper test shard."
      - "The workflow test verifies that both link checks accept HTTP 502 and reject HTTP 404 and 500."
  - id: TASK-012-40
    title: "Recover an abandoned soak after the runner finishes cleanup"
    status: in_progress
    pr_base_branch: dev
    branch: fix/soak-abandoned-run-recovery
    claimed_by: codex-session-soak-recovery
    claimed_at: 2026-12-19T04:23:15Z
    notes: "Run 49963938731 lost contact with the runner during iteration 224. Cleanup finished, but the workflow skipped recovery."
    acceptance:
      - "The routing tests cover one [automatic restart](soak-benchmarks.md#automatic) and diagnostic capture for an abandoned soak with an incomplete verdict."
      - "The tests exclude cancellations, recorded failures, completed verdicts, and second retries."
      - "The cleanup verification passes and the maintainer signs the updated evidence."
  - id: TASK-012-41
    title: "Recover completed soak reports after dashboard publication fails"
    status: in_progress
    pr_base_branch: dev
    branch: fix/soak-dashboard-publication-recovery
    claimed_by: pi-soak-dashboard-recovery
    claimed_at: 2026-12-19T20:27:23Z
    finding: "Issue #1218. The [60h stability soak](Glossary.md#60h-stability-soak) in run 49222361212 completed, but the dashboard job failed. The repair script required an existing history entry."
    acceptance:
      - "A maintainer can restore a missing report once without deleting another run or replacing a newer checkpoint."
      - "Tests reject incomplete reports and reports from a different series or attempt."
      - "The dashboard distinguishes unavailable history from an empty list of published reports."
      - "Soak and promotion inputs identify master as the workflow branch. Only an explicit manual soak test can use the dev workflow."
      - "The workflow branch does not select the soak target. Tests on dev cannot publish a dashboard series or release evidence."
  - id: TASK-012-42
    title: "Use Casper fork choice for the main chain API"
    status: in_progress
    pr_base_branch: dev
    branch: fix/1462-main-chain-tip
    pull_request: 1463
    claimed_by: codex-session-1462
    claimed_at: 2026-12-21T10:12:00Z
    finding: "Issue #1462. The API selected the first [latest message](casper/GLOSSARY.md#latest-message) from an unordered set."
    notes: "The [main chain tests](casper/theory/fork-choice/fork-choice-verification.md#55-main-chain-api) cover head selection and both listening queries. Before the fix, the API methods selected different blocks at the same height."
    acceptance:
      - "The API selects the descendant on a single chain and the heavier branch at a fork."
      - "Equal weights give the same head in both insertion orders on each [test node](Glossary.md#test-node)."
      - "An empty set of eligible messages gives the approved block."
      - "The data and continuation queries use the same head as show_main_chain, including after a new block changes the winning branch."
---
```

**Context:** An audit on 2026-08-12 compared all 43 open issues with all 28 open PRs. Nineteen issues had substantive open-PR coverage, including partial or stacked fixes. The 24 issues represented here had no open PR that addressed their remaining scope. Mere GitHub cross-references were not treated as coverage: PR #224 explicitly excludes the underlying #105 frontier behavior, PR #210 explicitly excludes #37's normal block-processing path, and #18's own analysis says its participation-based core fix remains outstanding.

**PR/branch workflow:**

1. Select the first unblocked `pending` task by priority and dependency order.
2. Fetch `origin/dev`, create exactly the task's proposed branch from that tip, and set `status: in_progress`, `claimed_by`, and `claimed_at`.
3. Keep the branch scoped to the listed issue(s). If investigation proves multiple independently reviewable fixes are required, add new TASK-012 entries before opening extra PRs rather than expanding the branch silently.
4. Open one PR to `dev` using `proposed_pr_title`; include `Refs #N`, acceptance evidence, and explicit non-goals.
5. Set the task to `review` and record `pr`, validation evidence, and any replacement dependency.
6. After merge, set `status: complete`. Start dependent branches from the new `origin/dev`, not from the merged feature branch.
7. When the fix reaches `master`, confirm production/default-branch acceptance evidence and close the referenced issue manually if GitHub did not.

**Merge waves:**

- **Wave A — independent and bounded:** TASK-012-1 through TASK-012-6, TASK-012-8 through TASK-012-19, TASK-012-24, TASK-012-26, and TASK-012-28 may proceed independently from fresh `origin/dev` branches.
- **Wave B — evidence or API dependent:** TASK-012-7, TASK-012-20, TASK-012-22, TASK-012-25, TASK-012-27, and TASK-012-29 start only after their declared blockers merge.
- **Wave C — cumulative behavior:** TASK-012-21 and TASK-012-23 start last in their respective chains and must validate the merged behavior, not a stacked approximation.

**Scope:**

- Included: branch/PR-sized implementation work for open issues lacking an addressing PR as of the audit.
- Excluded: the 19 issues already addressed by open PRs; issue closure before promotion to `master`; unrelated cleanup discovered while implementing a task.

---

### EPIC-003: Merge Critical PRs into f1r3node

```yaml
---
epic_id: EPIC-003
title: "Merge Critical PRs into f1r3node"
status: pending
priority: p0
user_story: US-002
blocked_by: []
created_at: 2026-04-09
claimed_by: null
claimed_at: null
external: true
external_repo: F1R3FLY-io/f1r3node
coordination_note: "This epic is executed by the agent in f1r3node. Track progress via /tmp/migrationPlan.md phase_1_critical_prs status."
tasks:
  - id: TASK-003-1
    title: "Verify new_parser branch status"
    status: pending
    acceptance:
      - "new_parser branch is merged into rust/dev OR confirmed as base for Reified RSpaces chain"
      - "rholang-rs#83 dependency is resolved"

  - id: TASK-003-2
    title: "Merge Reified RSpaces chain (#328-#338)"
    status: pending
    blocked_by: [TASK-003-1]
    acceptance:
      - "All 11 PRs (#328 through #338) merged sequentially into rust/dev"
      - "CI passes after each merge"

  - id: TASK-003-3
    title: "Merge Tier 2 PRs if ready"
    status: pending
    acceptance:
      - "#466 (Embers) reviewed — merged or deferred"
      - "#186 (eval cost) reviewed — merged or deferred"
      - "#281 (LMDB fixes) reviewed — merged or deferred"

  - id: TASK-003-4
    title: "Tag final f1r3node release"
    status: pending
    blocked_by: [TASK-003-2, TASK-003-3]
    acceptance:
      - "Tag rust-v0.4.12 (or appropriate version) created on f1r3node rust/dev"
      - "phase_1_critical_prs.status set to 'complete' in /tmp/migrationPlan.md"
      - "phase_1_critical_prs.final_tag populated"
---
```

**Context:** The Reified RSpaces chain (#328-#338) is a major architectural change that must land before code sync. This phase is owned by the agent working in the f1r3node repository. Completion is signaled via the shared migration plan file.

**Scope:**

- Included: Merging blocking and ready PRs into f1r3node rust/dev
- Excluded: Any work in f1r3node-rust (that starts in EPIC-004)

**Notes:**

- The 11-PR Reified RSpaces chain has a sequential dependency — each PR targets the previous one
- Chain base (#328) depends on `new_parser` branch which depends on `rholang-rs#83`
- Monitor `/tmp/migrationPlan.md` for `phase_1_critical_prs.status` to know when to start EPIC-004

---

### EPIC-004: Code Sync to f1r3node-rust

```yaml
---
epic_id: EPIC-004
title: "Code Sync to f1r3node-rust"
status: in_progress
priority: p0
user_story: US-002
blocked_by: [EPIC-003]
created_at: 2026-04-09
claimed_by: claude-session-epic004
claimed_at: 2026-04-17T19:19:55Z
source_branch: rust/staging
source_head: fb59611fbf2be202a6d6450850de1435c9dec7a4
tasks:
  - id: TASK-004-1
    title: "Sync Rust workspace crates from f1r3node rust/staging"
    status: in_progress
    review_requested_at: 2026-04-17
    review_type: human
    claimed_by: claude-session-epic004
    claimed_at: 2026-04-17T19:19:55Z
    completed_at: 2026-04-29T18:50:45Z
    notes:
      - "Initial sync: 11 crates + root workspace files from f1r3node rust/staging @ 6ee5c390 (2026-04-17)"
      - "Re-sync: refreshed to f1r3node rust/staging @ fb59611f (2026-04-29) — 39 upstream commits, 539 files modified, 1 deleted, 5 new"
      - "Re-sync preserves local heed 0.22 upgrade (315b23b, 111e318): rspace++/Cargo.toml, shared/Cargo.toml pinned to heed = \"0.22.1\"; lmdb_*.rs files unchanged from HEAD"
      - "Per-crate Cargo.lock files added to .gitignore (only workspace /Cargo.lock is authoritative)"
      - "cargo build --workspace passes (49s)"
      - "./scripts/run_rust_tests.sh passes: 68 test runs, 0 failed"
      - "Full sync reports: docs/work-logs/task-004-1-2026-04-17T19-19-55Z.md (initial), docs/work-logs/task-004-1-resync-fb59611f-2026-04-29T18-50-45Z.md (current)"
      - "Not committed yet; user to invoke /quick-commit after review"
    acceptance:
      - "All 11 workspace crates updated from f1r3node rust/staging HEAD (fb59611f)"
      - "Cargo.toml workspace dependencies match source"
      - "cargo build --workspace succeeds"
      - "./scripts/run_rust_tests.sh passes per-crate"

  - id: TASK-004-2
    title: "Port CI/CD workflows"
    status: pending
    blocked_by: [TASK-004-1]
    acceptance:
      - "build-test-and-deploy.yml ported (Docker build, multi-arch, artifact publishing)"
      - "release.yml ported (automated versioning, changelog, tagging)"
      - "cliff.toml ported (changelog generation)"
      - ".github/apt-dependencies.txt ported"
      - "Docker image name set to f1r3fly-rust in CI"

  - id: TASK-004-3
    title: "Port Docker configuration"
    status: pending
    blocked_by: [TASK-004-1]
    acceptance:
      - "node/Dockerfile updated with correct image labels"
      - "docker/standalone.yml, shard.yml, observer.yml, validator4.yml ported"
      - "docker/monitoring/ (Prometheus, Grafana) ported"
      - "docker/conf/ (node config templates) ported"
      - "docker/genesis/ (bonds, wallets) ported"
      - "docker/.env.example ported"
      - "All compose files reference f1r3fly-rust image name"

  - id: TASK-004-4
    title: "Port scripts and local dev configuration"
    status: pending
    blocked_by: [TASK-004-1]
    acceptance:
      - "scripts/version.sh ported"
      - "scripts/clean_rust_libraries.sh ported"
      - "scripts/delete_data.sh ported"
      - "scripts/run_rust_tests.sh ported"
      - "run-local/ configuration ported"

  - id: TASK-004-5
    title: "Set version and create initial tag"
    status: pending
    blocked_by: [TASK-004-1, TASK-004-2]
    acceptance:
      - "node/Cargo.toml version continues from f1r3node's last release"
      - "Tag v0.4.12 (or matching version) created on f1r3node-rust"
      - "phase_2_code_sync.status set to 'complete' in /tmp/migrationPlan.md"
      - "phase_2_code_sync.synced_from_commit populated"
---
```

**Context:** Brings f1r3node-rust to full parity with post-merge f1r3node rust/dev. This is the core migration step — after this, f1r3node-rust becomes the canonical source of truth.

**Scope:**

- Included: All Rust crates, CI/CD, Docker, scripts, local dev config, version tagging
- Excluded: Issue migration (EPIC-005), external repo updates (EPIC-006)

**Notes:**

- The code delta is ~4 releases (v0.4.9-v0.4.11) plus the critical PRs from EPIC-003
- Docker image renamed from `f1r3fly-rust-node` to `f1r3fly-rust`
- Version drops the `rust-` tag prefix (no longer needed in a Rust-only repo)
- Run tests per-crate to avoid LMDB lock contention (see commit f2b4b5f)

---

### EPIC-006: External Repo Updates

```yaml
---
epic_id: EPIC-006
title: "External Repo Updates"
status: pending
priority: p1
user_story: US-002
blocked_by: [EPIC-004]
created_at: 2026-04-09
claimed_by: null
claimed_at: null
tasks:
  - id: TASK-006-1
    title: "Update system-integration repo"
    status: pending
    acceptance:
      - "Docker image references updated from f1r3fly-rust-node to f1r3fly-rust"
      - "CI triggers updated to reference f1r3node-rust repo"
      - "Integration tests pass against new image"

  - id: TASK-006-2
    title: "Update pyf1r3fly repo"
    status: pending
    acceptance:
      - "Repo references in docs and CI updated"
      - "PR #4 cross-reference updated (references f1r3node #407)"

  - id: TASK-006-3
    title: "Verify rholang-rs compatibility"
    status: pending
    acceptance:
      - "rholang-rs git rev reference in Cargo.toml confirmed working"
      - "No changes needed (already independent)"
      - "phase_4_external.status set to 'complete' in /tmp/migrationPlan.md"
---
```

**Context:** Downstream consumers need to point at the new repo and Docker image name. system-integration and pyf1r3fly are the primary consumers. rholang-rs is already independent.

**Scope:**

- Included: system-integration, pyf1r3fly, rholang-rs verification
- Excluded: Any other F1R3FLY-io repos not listed

---

### EPIC-007: PR Cleanup & Redirect

```yaml
---
epic_id: EPIC-007
title: "PR Cleanup & Redirect"
status: pending
priority: p1
user_story: US-002
blocked_by: [EPIC-004]
created_at: 2026-04-09
claimed_by: null
claimed_at: null
tasks:
  - id: TASK-007-1
    title: "Redirect Tier 3 PRs to f1r3node-rust"
    status: pending
    acceptance:
      - "PRs #457, #426, #424, #407, #405 receive redirect comment"
      - "Comment includes rebase instructions for f1r3node-rust"
      - "PRs closed on f1r3node"

  - id: TASK-007-2
    title: "Close Tier 4 (Scala) PRs"
    status: pending
    acceptance:
      - "PRs #470, #314, #185 receive deprecation comment"
      - "PRs closed on f1r3node"
      - "phase_5_pr_cleanup.status set to 'complete' in /tmp/migrationPlan.md"
---
```

**Context:** All open PRs on f1r3node must be resolved. Tier 3 PRs (viable Rust work) get redirect instructions. Tier 4 PRs (Scala) are closed with deprecation notice.

**Scope:**

- Included: Commenting and closing PRs on f1r3node
- Excluded: Tier 1/2 PRs (handled in EPIC-003)

---

### EPIC-008: Deprecation & Archive

```yaml
---
epic_id: EPIC-008
title: "Deprecation & Archive"
status: pending
priority: p2
user_story: US-002
blocked_by: [EPIC-005, EPIC-006, EPIC-007]
created_at: 2026-04-09
claimed_by: null
claimed_at: null
tasks:
  - id: TASK-008-1
    title: "Update f1r3node README with deprecation notice"
    status: pending
    acceptance:
      - "README.md updated on rust/dev, main, and default branch"
      - "Notice points to F1R3FLY-io/f1r3node-rust"
      - "Last Rust release version documented"

  - id: TASK-008-2
    title: "Update GitHub repo metadata"
    status: pending
    acceptance:
      - "Repository description set to 'DEPRECATED - See F1R3FLY-io/f1r3node-rust'"

  - id: TASK-008-3
    title: "Disable CI and close remaining items"
    status: pending
    blocked_by: [TASK-008-1]
    acceptance:
      - "All GitHub Actions workflows disabled on f1r3node"
      - "Any remaining open issues closed with redirect comment"

  - id: TASK-008-4
    title: "Archive f1r3node repository"
    status: pending
    blocked_by: [TASK-008-1, TASK-008-2, TASK-008-3]
    acceptance:
      - "Repository archived (read-only) on GitHub"
      - "phase_6_deprecation.status set to 'complete' in /tmp/migrationPlan.md"
      - "phase_6_deprecation.archived set to true"
---
```

**Context:** Final step — makes f1r3node read-only and redirects all traffic to f1r3node-rust. This must not happen until all issues, PRs, and external repos are handled.

**Scope:**

- Included: README update, repo metadata, CI disable, archive
- Excluded: Any further development in f1r3node

**Notes:**

- Do NOT archive until Phases 5-7 are confirmed complete
- The other agent in f1r3node should NOT start this until signaled

---

### EPIC-009: Distributed OCI Testbed for Latency Benchmarking

```yaml
---
epic_id: EPIC-009
title: "Distributed OCI Testbed for Latency Benchmarking"
status: in_progress
priority: p2
user_story: US-003
blocked_by: []
created_at: 2026-04-13
claimed_by: claude-session-epic009
claimed_at: 2026-04-13T19:00:00Z
tasks:
  - id: TASK-009-1
    title: "OCI VPS provisioning scripts"
    status: in_progress
    review_requested_at: 2026-04-13
    review_type: human
    claimed_by: claude-session-epic009
    completed_at: 2026-04-13T19:05:00Z
    acceptance:
      - "scripts/remote/oci-provision.sh creates a dedicated f1r3node-rust-testbed-vcn in us-sanjose-1"
      - "Creates 2x VM.Standard.A1.Flex (arm64 Ampere) instances in f1r3fly-devops compartment"
      - "Security list opens TCP 40400-40405 and UDP 40404 to 0.0.0.0/0 (public testbed)"
      - "SSH access provisioned via a dedicated testbed keypair"
      - "Teardown script (oci-destroy.sh) removes VMs, VCN, and security rules cleanly"
    notes:
      - "Code complete (commit be7ad3f); dry-run validated end-to-end"
      - "Real --apply validation deferred to TASK-009-4+ integration"
      - "Security list range (40400-40405) may need widening in TASK-009-3 to accommodate 3 nodes on VPS-2"

  - id: TASK-009-2
    title: "Image distribution via docker save + scp + load"
    status: in_progress
    review_requested_at: 2026-04-13
    review_type: human
    claimed_by: claude-session-epic009
    blocked_by: [TASK-009-1]
    completed_at: 2026-04-13T19:10:00Z
    acceptance:
      - "scripts/remote/image-transfer.sh: local docker save | scp | remote docker load"
      - "Works against both VPSes in a single invocation (parallel transfer)"
      - "Image tag matches what distributed compose files reference"
      - "Migration note captured: once OCIR first-publish lands, switch to docker pull on VPS"
    notes:
      - "Code complete (commit 6e045c0); dry-run validated with fabricated state"
      - "Real --apply pending live VPSes"

  - id: TASK-009-3
    title: "Distributed compose file split"
    status: in_progress
    review_requested_at: 2026-04-13
    review_type: human
    claimed_by: claude-session-epic009
    claimed_at: 2026-04-13T19:15:00Z
    completed_at: 2026-04-13T19:30:00Z
    blocked_by: [TASK-009-1]
    acceptance:
      - "docker/shard.vps1.yml runs bootstrap only; parameterized by BOOTSTRAP_HOST env"
      - "docker/shard.vps2.yml runs 2 validators + observer; connects to BOOTSTRAP_HOST:40400"
      - "No reliance on Docker internal DNS for inter-host communication"
      - "Both files read from a shared .env.remote template"
    notes:
      - "VPS-2 runs 3 rnode processes sharing one public IP; each needs a distinct port-band to avoid protocol-port collision"
      - "Added 3 per-node conf files (validator1-remote.conf, validator2-remote.conf, readonly-remote.conf) that HOCON-include default.conf and override protocol-server.port / peers-discovery.port / api-server.port-*"
      - "Widened oci-provision.sh security list from 40400-40405/tcp+40404/udp to 40400-40455/tcp+40400-40455/udp to cover all 3 port-bands (supersedes TASK-009-1 AC wording)"
      - "Revisit: if node binary exposes --protocol-port / --discovery-port CLI flags, the per-node conf files could be replaced with inline compose args (would drop ~45 lines)"

  - id: TASK-009-4
    title: "Justfile recipes for end-to-end orchestration"
    status: in_progress
    review_requested_at: 2026-04-13
    review_type: human
    claimed_by: claude-session-epic009
    claimed_at: 2026-04-13T19:40:00Z
    completed_at: 2026-04-13T19:58:00Z
    blocked_by: [TASK-009-1, TASK-009-2, TASK-009-3]
    acceptance:
      - "just vps-up: provisions 2 VPSes and returns their public IPs"
      - "just vps-deploy: scp config + images, start bootstrap (VPS-1), then validators/observer (VPS-2)"
      - "just vps-status [target]: shows shard health via HTTP API and metrics endpoint"
      - "just vps-down: tears down all OCI resources created by vps-up"
    notes:
      - "Justfile prefix renamed oci- -> vps- per user direction to stay cloud-agnostic; BACKLOG-FI-002 captures the AWS/GCP generalization plan"
      - "Added scripts/remote/deploy.sh (renders .env.remote from template, parallel scp, bootstrap-then-followers startup, HTTP /api/status readiness poll)"
      - "Added scripts/remote/status.sh (per-node /api/status + /metrics check, non-zero exit on unhealthy)"
      - "Added scripts/remote/teardown.sh (docker compose down -v on both VPSes, separate from OCI termination)"
      - "Plus convenience recipe vps-image-push wrapping image-transfer.sh"
      - "Dry-run validated end-to-end; full apply-run deferred pending live VPS decision"

  - id: TASK-009-5
    title: "Port latency benchmark (Scala -> native grpcurl/curl)"
    status: in_progress
    review_requested_at: 2026-04-13
    review_type: human
    claimed_by: claude-session-epic009
    claimed_at: 2026-04-13T21:19:00Z
    completed_at: 2026-04-13T21:25:00Z
    blocked_by: [TASK-009-4]
    acceptance:
      - "scripts/bench/latency-benchmark.sh: drops rust-client external dependency, uses grpcurl + HTTP /api"
      - "Parameterized for arbitrary validator count (not hardcoded to 3)"
      - "Emits load-summary.txt and p50/p95 latency report"
      - "just bench-latency HOST DURATION wraps the script"
      - "scripts/bench/profile-casper-latency.sh ported for Rust node log format"
    notes:
      - "Implementation uses `node deploy` (via docker exec / ssh) for deploy signing rather than raw grpcurl — grpcurl can't produce secp256k1 signatures without a pre-signer binary. The AC intent (drop rust-client external dep) is met; interpretation documented in the script header."
      - "Uses curl for /api/status preflight and node CLI (show-blocks, last-finalized-block) for block/deploy matching. No external-repo dependencies."
      - "Parameterized via --duration, --rate, --host, --container, --http-port, --out-dir flags plus PHLO_LIMIT/PHLO_PRICE/DEPLOYER_KEY env"
      - "Default deployer key is bootstrap's (funded locally and in wallets.txt via commit 993c239 for distributed)"
      - "Justfile recipe: just vps-bench-latency host=<ip> duration=60 rate=2"
      - "profile-casper-latency.sh parses Rust JSON logs (targets f1r3fly.propose.timing + f1r3fly.casper) for per-validator propose_core_ms / block_replay_ms / finalizer_cycle_ms p50/p95"
      - "Real-apply validation against a live shard deferred (same as TASK-009-1..4)"
---
```

**Context:** Stands up a realistic multi-host deployment (single shard distributed across 2 VPSes) to measure network-latency-bound consensus performance. This is distinct from in-process or single-host Docker tests — it exercises the P2P transport, Kademlia discovery, and Casper finalization under real inter-host latency.

**Scope:**

- Included: OCI provisioning, image distribution, distributed compose, deploy/teardown automation, latency benchmark port
- Excluded: Inter-shard consensus (Option B, ~1,500+ LOC of consensus work — see BACKLOG-FI-001)
- Excluded: Non-OCI providers (Tata cloud, etc.)
- Excluded: Throughput, chaos, or whiteblock-plan benchmarks (future epics)
- Excluded: Production-grade secrets management (using `scp` for TLS keys for now)

**Notes:**

- Uses arm64 (VM.Standard.A1.Flex) for free-tier eligibility and production representativeness
- Image distribution intentionally uses `docker save/load` rather than registry pull, to keep this epic self-contained until the OCIR CI switch lands
- TLS keys for bootstrap are shipped via `scp` (acceptable for a throwaway testbed)

---

### EPIC-010: Soak Benchmark Metrics & Reporting

```yaml
---
epic_id: EPIC-010
title: "Soak Benchmark Metrics & Reporting"
status: in_progress
priority: p2
user_story: US-004
blocked_by: []
created_at: 2026-07-15
claimed_by: claude-session-810424d7
claimed_at: 2026-07-15T21:35:00Z
tasks:
  - id: TASK-010-1
    title: "Per-iteration metrics emission in run-merge-recovery-soak.sh"
    status: in_progress
    acceptance:
      - "Each iteration writes metrics.json to its ITERATION_DIR: wall-clock duration, pytest pass/fail/error counts (parsed from pytest.log), provider, exit code"
      - "Run-level summary.json aggregates: iterations, failure rate, iterations/hour throughput, per-provider split, target ref/sha, started/finished timestamps"
      - "summary.json uploaded as a workflow artifact by merge-recovery-soak.yml"

  - id: TASK-010-2
    title: "Node resource + finalization sampling during soak iterations"
    status: in_progress
    blocked_by: [TASK-010-1]
    acceptance:
      - "Peak node RSS per iteration captured (docker stats for docker provider; harness resource_monitor output for subprocess provider) into metrics.json"
      - "Deploy-to-finalized latency samples (p50/p95) extracted per iteration from test_load.py timings or node JSON logs (f1r3fly.propose.timing targets)"
      - "Both metrics roll up into summary.json"

  - id: TASK-010-3
    title: "Week-over-week compare step with release-gate verdict"
    status: in_progress
    blocked_by: [TASK-010-1, TASK-010-2]
    acceptance:
      - "Compare job fetches previous week's summary.json (from the Pages data history) and computes deltas for: failure rate, throughput, peak RSS, finalization latency"
      - "Regression thresholds are configurable in one place; PROPOSED DEFAULTS (need maintainer sign-off, see work log): failure rate +5 percentage points, RSS +20%, finalization p95 +20%, throughput -20%"
      - "Verdict (pass/regress + per-metric deltas) written to verdict.json artifact; a regression marks the soak workflow run failed"
      - "Release workflow refuses to promote unless the latest completed soak verdict is pass (explicit maintainer override documented)"

  - id: TASK-010-4
    title: "GitHub Pages trend dashboard"
    status: in_progress
    blocked_by: [TASK-010-1]
    acceptance:
      - "Pages enabled on the repo (source: GitHub Actions); site at f1r3fly-io.github.io/f1r3node-rust"
      - "Soak workflow appends each summary.json to a data history and redeploys the dashboard"
      - "Dashboard charts all four metrics across weeks with per-provider split and links to per-run artifacts"

  - id: TASK-010-5
    title: "OCI Notifications (ONS) Monday summary email"
    status: in_progress
    blocked_by: [TASK-010-3]
    acceptance:
      - "ONS topic (e.g. soak-benchmark-reports) exists; creation scripted (CLI or Terraform) OR documented as manually provisioned — OPEN QUESTION: who administers the topic (see work log)"
      - "Soak workflow publishes a plain-text Monday summary via instance-principal auth from the OCI runners (no new GitHub secrets): four metrics with week-over-week deltas, gate verdict, dashboard link"
      - "Subscription/unsubscription flow documented for contributors (ONS confirmation + unsubscribe links)"

  - id: TASK-010-6
    title: "Close the two failure modes that hid the soak breaking for days"
    status: pending
    acceptance:
      - "merge-recovery-soak.yml's SYSTEM_INTEGRATION_REF is covered by build_base's pin-drift check, alongside .github/oci-validation.env and _integration-pipeline.yml. It is a THIRD pin site that nobody knew existed: CI's pin advanced to 06f2020c while the soak's sat at a50eeb19, which predated system-integration 81284fc (adding integration-tests/certs/validator4). compose.py bind-mounts that path, so Docker created a directory and every node died on 'Failed to read the X.509 certificate: IO error: Is a directory (os error 21)'. Fixed for now by 4879a1f6; the guard is what stops it recurring."
      - "A schedule-gate no-op is distinguishable from a real pass without opening the run. Two cron slots fire nightly; the 19:30 Pacific slot runs the real soak and the 20:30 slot no-ops and reports success. From 2026-07-27 the real soak failed at bring-up every night while the workflow showed green, because the no-op is the later run. The job already prints a ::notice saying no soak was attempted — that is not enough, since the signal people read is the check mark."
      - "Regression coverage: the soak runs integration-tests/test/tests/custom/test_load.py, which the CI integration matrix explicitly --deselects. Any test only the soak runs needs either CI coverage or an explicit note that the soak is its sole gate, otherwise CI stays green through soak-only breakage."

  - id: TASK-010-7
    title: "Make system-integration's compartment reaper soak-aware (cross-repo)"
    status: pending
    external: true
    external_repo: F1R3FLY-io/system-integration
    coordination_note: "Executed by the agent working in ../system-integration. Coordinate via that repo's docs/ToDos.md — NOT docs/discoveries/, whose *.md contents are gitignored here (.gitignore:123) and so do not survive as a durable trace."
    acceptance:
      - "ci/oci-runners/reap-stale-runners.sh no longer terminates live soak runners. As of pin 9ebdde01 its OCI query filters ONLY on lifecycle-state == RUNNING and time-created < now - MAX_AGE_HOURS (default 6) — no display-name filter and no freeform-tag check — so it is blind to the soak-deadline-epoch exemption added by f1r3node-rust PR #169 and would kill a 22h/60h soak at hour 6. LATENT, NOT ACTIVE: no workflow schedules it at that SHA (.github/workflows contains only smoke-test.yml), so the hazard is a manual invocation. Fix mirrors ci-runner-reaper.yml: restrict to the ephemeral name prefixes and honour soak-deadline-epoch before terminating."
      - "Same script must also stop terminating long-lived golden images (ci-runner-golden-*), which the unfiltered age query sweeps up too; this is the reaper gap the system-integration agent previously supplied a diff for."
      - "Soak runners carry their own name prefix. launch-runner.sh builds RUNNER_NAME=ci-eph-$REPO_SLUG-$ARCH-$TS-$RAND, so a soak VM is indistinguishable from a 45-minute CI runner by name alone and any future age-based rule matches it by accident."
      - "cloud-init-runner.yml.tmpl schedules an on-instance self-destruct sized to a per-run dollar budget (~$12 daily / ~$33 weekend at VM.Standard.E6.Flex 16 OCPU / 32GB per state.env) — the last line of defence when both GitHub and the reaper fail."
      - "Soak VMs carry a cost-tracking freeform tag, with a monthly OCI budget and 80/100% alerts scoped to it. Note the enforcement is the VM lifetime, not the budget: OCI budgets are monthly and alert-only and cannot stop a running resource."
      - "launch-runner.sh tags the instance atomically at creation (oci compute instance launch --freeform-tags) rather than leaving it to a follow-up update. Validation run 30584775602 proved why: the launcher returns as soon as OCI accepts the launch call, but the instance keeps transitioning through PROVISIONING, and `instance update` against it is refused with HTTP 409 'currently being modified, try again later' — 3s after launch, which failed the whole launch job. f1r3node-rust now retries for ~3min (commit ea566d8a), which works but is a workaround: tagging at creation removes the race entirely and is the only way a tag can be guaranteed present from the instance's first instant, closing the window in which a reaper could see an untagged soak VM. Applies equally to the cost-tracking tags requested above."
      - "conftest.py's --rss-ceiling-mb default (5000, conftest.py:94) is raised to a host-relative value. This is a defect, not a tuning preference, and our SOAK_RSS_CEILING_MB override is a workaround that leaves it armed for every other caller. test_load.py fixes its shard at 6 nodes (test_load.py:220, '4 genesis validators (6 nodes total with boot + readonly)', include_readonly=True at :232), and that shard peaks ~9.9-10.8GB on ANY host — so the default sits at roughly half the working set of the harness's own primary load test, and kills it identically on a 64GB workstation. It is correct only on genuinely small hosts (<~12GB), where the test cannot run anyway, which is what makes the flat value look defensible. Why it went unnoticed: _integration-pipeline.yml:482 --deselects test_load.py, so CI never runs it and the soak was its only automated caller — and the soak never got past bring-up until 2026-07-30. Suggested shape: max(floor, MemTotal - headroom), keeping 5000 as the small-host case. Sequence after a clean soak: it is a shared default touching every caller. Also note --host-free-floor-mb (conftest.py:105, default 2000, subprocess-only) is a second always-on guard the ceiling override does not touch."

  - id: TASK-010-8
    title: "De-duplicate the CI runner compartment OCID without weakening the reaper"
    status: in_progress
    review_requested_at: 2026-07-30
    review_type: human
    claimed_by: claude-session-9f68c6fa
    completed_at: 2026-07-30T22:20:00Z
    branch: chore/reaper-compartment-invariant
    notes:
      - "Resolved by asserting equality rather than de-duplicating: check-workflow-invariants.sh gained invariant 5, which fails CI when the two literals diverge or when neither file pins one any more. Both sites now carry cross-referencing comments naming the other and the enforcing check."
      - "The de-duplication framing in the first acceptance line was the wrong shape and is superseded by the second: a repo variable is admin-mutable, and the reaper's blast-radius guarantee depends on the value being immutable in-repo. Equality-under-CI keeps both properties."
      - "Mutation-tested: a divergent OCID fails, and removing both literals fails with a message naming the cause. That testing caught a real defect in the guard itself — under set -e a no-match grep inside a command substitution killed the script before it could print why, making the 'nobody pins it any more' branch unreachable. Fixed with `|| true` on both greps; a guard that cannot explain itself is the failure mode this file exists to prevent."
      - "OPEN — cross-repo blind spot, raised by claude-session-02f66bb7. There is a THIRD site holding this OCID that the invariant cannot see: system-integration's ci/oci-runners/state.env COMP, which launch-runner.sh uses to CREATE instances and reap-stale-runners.sh uses to scan them. Verified byte-identical today. Not guarded here because the check would need a network fetch of the pinned SYSTEM_INTEGRATION_REF inside the Lint job, and because divergence there fails CLOSED rather than silently: the launcher would create the instance in one compartment while our tagging step lists the other, find no instance, and fail the launch. Loud and immediate, unlike the same-repo divergence this invariant guards, which would be silent until a soak died at 2h. Revisit if a cheap deterministic check appears — the ref is pinned, so a fetch would be reproducible."
    acceptance:
      - "CI_RUNNER_COMPARTMENT_OCID stops being hardcoded in two places — .github/workflows/ci-runner-reaper.yml and the 'Exempt runner from the CI reaper' step in .github/workflows/merge-recovery-soak.yml. A compartment migration currently needs coordinated edits, and changing only one side silently leaves soak runners either untagged (reaped mid-run) or un-reapable."
      - "The chosen mechanism does not weaken the reaper's blast-radius guarantee. A repo-level Actions variable is mutable by anyone with repo admin, whereas the present hardcoding is precisely why the reaper 'can never touch other compartments' (its own comment, which is load-bearing). Preferred option: keep both literals pinned in-repo and add an assertion to .github/scripts/check-workflow-invariants.sh that they match, so drift fails CI while the value stays immutable."
      - "Raised by xai in the PR #169 multi-review and deliberately deferred from that PR: it touches the reaper's security posture and should not ride a same-day hotfix."
---
```

**Context:** Implements US-004 plus the delivery/reporting design agreed 2026-07-15: the 72h soak concludes Mondays (weekly cadence); metrics are published to a GitHub Pages trend dashboard (pull) and a plain-text ONS email (push); regressions gate releases. Full design rationale, alternatives considered (email-only, Discussions, bot-committed reports), and open questions are in `docs/work-logs/task-EPIC-010-2026-07-15T20-57Z.md`.

**Scope:**

- Included: metrics emission, resource sampling, compare+gate, Pages dashboard, ONS email
- Excluded: PR #72 residual par-serialization benchmarking (separate concern)
- Excluded: HTML email formatting (ONS is plain-text; detail lives on the dashboard)

---

### EPIC-015: Casper Test Infrastructure Congruence

```yaml
---
epic_id: EPIC-015
title: "Casper Test Infrastructure Congruence"
status: pending
priority: p2
user_story: US-005
blocked_by: []
created_at: 2026-08-11
claimed_by: null
claimed_at: null
tasks:
  - id: TASK-015-1
    title: "Deepen the Casper test node"
    status: pending
    priority: p2
    discovered_in: docs/work-logs/casper-test-node-congruence-baseline-2026-08-19.md
    notes:
      - "Baseline 2026-08-19: the duplicate casper/tests helper tree and the canonical casper/src/rust/test_utils tree diverged by roughly 1,000 lines; the duplicate tree holds create_network_with_deploy_lifespan and the MultiParentCasper-typed accessor, which the canonical tree lacks. The first consolidation attempt (976b7a252, PR #230) is superseded. See the discovered_in work log for the full baseline and provenance."
    glossary_terms:
      - docs/Glossary.md#test-node
      - docs/Glossary.md#block-proposal
      - docs/Glossary.md#block-validation
    dependency_category: local-substitutable
    accepted_design: common-caller
    tdd_plan: docs/tdd-plans/casper-test-node-2026-08-11T02-59-57Z.md
    acceptance:
      - "Standalone and network scenarios exercise production-shaped behavior through the test node interface documented at docs/Glossary.md#test-node"
      - "The common caller can create a standalone test node or a configured test network without learning storage, runtime, transport, or consensus-construction details"
      - "The test network interface exercises block proposal, publication, propagation, synchronization, and block validation while preserving existing observable outcomes"
      - "Empty-block behavior, bootstrap selection, parent limits, synchrony settings, and read-only nodes remain expressible as explicit configuration with behavior tests"
      - "Focused inspection required by tests crosses named test node accessors; tests do not initialize or copy fields of the consensus implementation"
      - "Local storage, runtime, and transport stand-ins remain at internal seams; tests do not mock internal collaborators"
      - "Features that exist only in the duplicate tree (at minimum create_network_with_deploy_lifespan and the MultiParentCasper-typed accessor) are ported to the canonical fixtures before the duplicate tree collapses to re-exports"
      - "Old duplicate fixture tests are replaced rather than layered, and removing the duplicate helper tree does not move construction complexity into callers"
      - "Each TDD cycle covers one behavior at a time, and test names cite docs/Glossary.md#test-node plus any applicable block-proposal or block-validation anchor"
---
```

**Context:** Candidate C1 from the Casper architecture regression diagnosis was accepted with the common-caller design. Two independently evolving helper trees currently expose overlapping test-node behavior, while integration tests retain direct access to consensus implementation fields.

**Scope:**

- Included: one canonical test-node module, standalone and configured-network entry points, network scenario operations, focused inspection accessors, caller migration, and duplicate-tree removal
- Excluded: changing consensus semantics, reopening settled slashing decisions, introducing remote ports, or implementing deploy-admission and block-validation candidates C2 and C3

---

### EPIC-016: Key-Contention Starvation Close-Out

```yaml
---
epic_id: EPIC-016
title: "Key-Contention Starvation Close-Out"
status: pending
priority: p1
user_story: null
issues: [294, 317, 104]
blocked_by: []
created_at: 2026-08-22
updated_at: 2026-08-22
claimed_by: null
claimed_at: null
execution_contract:
  base_branch: feat/key-contention-phase2
  branch: fix/key-contention-base-bias
  stack: "PR #299 (phase 1) -> PR #312 (phase 2) -> this branch -> PR #311 (formal, merges last). PR #311 merges this branch's production changes without history rewriting and discharges the dag_merger.rs claim against the final head."
  issue_policy: "Put Refs #294, #317, and #104 in the PR body. Close #294 only after every valid proposer schedule has deterministic termination and the fix is promoted to master."
  ratified_2026_08_22:
    - "The protected-cell cardinality invariant is enforced at block validation (REPLAY). This is a validation-rule change."
    - "A protected single-value cell is authenticated by mergeable tag metadata only. Untagged integer datums are ordinary Rholang."
    - "Typed rejection reasons travel on the wire in RejectedDeploy. Node-local deferral (BlockNotHeld) is never a wire reason."
    - "The 2026-08-22 CI failure is not C1 soak evidence. It had no frontier-lease escape and no rival contention."
tasks:
  - id: TASK-016-1
    title: "Authenticated single-value-cell classification"
    status: in_progress
    priority: p1
    issues: [104]
    discovered_in: docs/work-logs/shared-shard-single-number-cell-starvation-2026-08-22.md
    branch: fix/single-value-cell-classification
    pull_request: 931
    claimed_by: null
    blocked_by: []
    decision:
      - "2026-11-08: the recorded mergeable tag (number_channels_data) is the classifier. No separate classifier function is added, and rholang_merging_logic.rs gets no cbc=mandatory because the guard it would cover is removed."
      - "2026-11-08: a second produce onto a tagged number cell is folded by its merge type, not rejected. An untagged write to a folded channel is rejected (split_untagged_writes_to_folded_channels)."
    notes:
      - "Two classifiers exist today: binary_data_is_single_number in dag_merger.rs and check_single_value_cell_not_overfilled in rholang_merging_logic.rs. Both classify by datum shape, which is guessable from content."
      - "The Rocq section Overfill in formal/rocq/merge_algebra/theories/ConflictSoundness.v proves guard detection at merge time only. Its header must state that boundary. That edit belongs to PR #311."
    acceptance:
      - "One classifier in rholang/src/rust/interpreter/merging/rholang_merging_logic.rs decides protection from authenticated mergeable tag metadata, never from datum shape"
      - "rholang_merging_logic.rs carries cbc=mandatory in .gitattributes"
      - "A unit test shows two integer datums on an untagged channel merge without rejection, and a second produce onto a tagged number cell is rejected"
      - "The shared-shard reproduction recipe in the discovered_in work log no longer rejects"

  - id: TASK-016-2
    title: "Use a fresh channel per shared-shard deploy in system-integration"
    status: pending
    priority: p1
    issues: [294]
    discovered_in: docs/work-logs/shared-shard-single-number-cell-starvation-2026-08-22.md
    claimed_by: null
    blocked_by: []
    repo: system-integration
    notes:
      - "_deploy_and_wait in test_web_api.py deploys @{2000+i}!(i) from one key in 16 tests. Only the second write to each channel is hazardous, so the failing test moves with xdist ordering."
      - "Cross-repo change. Commit in a system-integration session, then bump SYSTEM_INTEGRATION_REF at all three sites here."
      - "Handed off 2026-08-22 as SI-TASK-016-2 in system-integration docs/ToDos.md: branch fix/shared-shard-fresh-deploy-channels off dev, PR title fix(shared): deploy onto a fresh channel per _deploy_and_wait call. The system-integration agent owns branch, commit, and PR; it posts the merged SHA back in that entry."
      - "2026-08-22: system-integration PR #127 merged to dev (5e6dbfbb) and promoted to main via PR #128. SYSTEM_INTEGRATION_REF repinned at all three sites (.github/oci-validation.env, _integration-pipeline.yml, merge-recovery-soak.yml) from 56884ab to main 3e5b5eb89, which also carries the PR #129 shard-port reservation fixes. Three-run gate not yet run."
      - "This fixture fix hides the trigger. It does not repair the lineage-dependent semantics; TASK-016-1 and TASK-016-3 do."
    acceptance:
      - "Each _deploy_and_wait call produces onto a channel no other test in the shared shard writes"
      - "Three consecutive green runs of the four integration matrices on dev after the repin"

  - id: TASK-016-3
    title: "Enforce protected-cell cardinality at block validation"
    status: pending
    priority: p1
    issues: [104, 294]
    claimed_by: null
    blocked_by: [TASK-016-1]
    notes:
      - "Composed invariant (PR #311): for every accepted block and every authenticated protected number cell, the block post-state holds at most one datum, regardless of block partition, parent order, main-parent identity, carrier lineage, retry count, proposer identity, or PLAY versus REPLAY."
      - "A produce-only write that lands through the main-parent lineage never reaches the merge guard. Validation of the block's own deploy effects against its pre-state closes that path."
      - "This is a consensus-visible validation-rule change. It needs upgrade coordination and a decision-record row. It supersedes the C1 acceptance line that forbids validation changes for this one rule."
    acceptance:
      - "A block whose own deploys push a protected cell past one datum is invalid at REPLAY on every validator"
      - "The same admissibility decision results for two produces in one carrier block and for each produce in a separate block"
      - "The negative control from PR #311 (merge-only guard, main-parent admission off, second produce through lineage) fails validation on the repaired head"
      - "The enforcement file carries cbc=mandatory"
      - "Decision-record row in docs/casper/CONSENSUS_PHILOSOPHY.md names the validation change and its coordination cost"

  - id: TASK-016-4
    title: "Typed rejection reasons and retry eligibility"
    status: pending
    priority: p1
    issues: [294, 317]
    claimed_by: null
    blocked_by: [TASK-016-1]
    notes:
      - "RejectedDeploy carries only sig, duplicate, and carrier. Recovery and loss priority cannot tell a retryable loss from a terminal one, so a permanently unsafe deploy gains unbounded priority."
      - "Reason table (PR #311): CollateralChainDrop retryable; MergeConflict retryable; DuplicateOccurrence not retryable; SafetyInvariantViolation terminal. Missing consensus history is deferral, never a rejection reason."
      - "The reason field changes block-body encoding. Every validator must derive the same reason from authenticated inputs or InvalidRejectedDeploy disagrees."
    acceptance:
      - "RejectedDeploy in CasperMessage.proto carries a reason enum with the four wire reasons"
      - "Each merge rejection site assigns one deterministic reason, and block validation recomputes the same reason"
      - "prior_rejections counts retryable losses only"
      - "Recovery does not re-package a deploy whose latest rejection is terminal, and the deploy lifecycle reports the terminal state"
      - "The encoding change is named as a hard fork in the PR body"

  - id: TASK-016-5
    title: "Implement the C1 base-bias remedy over the admissible parent set"
    status: pending
    priority: p1
    issues: [294, 317]
    claimed_by: null
    blocked_by: [TASK-016-3, TASK-016-4]
    notes:
      - "Option C1 from the remedy ladder: a proposer whose parent set holds a sibling carrying a chain with strictly more retryable prior rejections declares that sibling as parents[0]."
      - "GuardBridge.v proves promotion is deterministic but not that the promoted parent is state-safe. A parent is promotable only when its post-state passes the TASK-016-3 validation."
      - "PR #312 Limits: no proof of termination under fixed-proposer main-parent base bias. The ignored fixed-proposer test in casper/tests/batch2/loss_priority_spec.rs is the expected-RED sentinel."
    acceptance:
      - "C1 selects from the admissible parent set only and considers retryable rejections only"
      - "The fixed-proposer sentinel test is no longer ignored and passes"
      - "Fork choice stays deploy-content-blind (Principle P4); parent promotion is proposer policy computed from authenticated data"
      - "Decision-record row in docs/casper/CONSENSUS_PHILOSOPHY.md marks C1 ratified"

  - id: TASK-016-6
    title: "Enable User Contract Concurrency and fail on contention expiry"
    status: pending
    priority: p2
    issues: [294]
    claimed_by: null
    blocked_by: [TASK-016-5]
    notes:
      - "User Contract Concurrency was waived as a merge gate for PR #299 and PR #312. The waiver requires this follow-up."
    acceptance:
      - "The ucc integration matrix runs by default instead of skipping"
      - "A contention expiry fails the run"
      - "Three consecutive green runs"

  - id: TASK-016-7
    title: "Run three consecutive 60-minute contention soaks"
    status: pending
    priority: p2
    issues: [294, 317]
    claimed_by: null
    blocked_by: [TASK-016-5, TASK-016-6]
    notes:
      - "Ratified in PR #312: each soak uses both supported providers. Start C2 only if one soak expires a valid deploy after retry_frontier_escape."
      - "The 2026-08-22 shared-shard CI failure is not soak evidence for or against C1."
    acceptance:
      - "Three consecutive soaks on the final phase-2 head with no expired valid deploy"
      - "Soak run IDs and head SHA recorded in this task"
---
```

**Context:** PR #299 removed content-deterministic adjudication and PR #312 added merged-frontier retry packaging with a three-block lease. Neither proves termination under fixed-proposer main-parent base bias. The 2026-08-22 CI analysis found a third facet: the single-value-cell guard is a local merge lemma whose production bridge is incomplete. A produce-only second write lands through the main-parent lineage without reaching the guard, the cell then holds two datums, and loss priority cannot reorder a chain that has no rival. The repair is an authenticated classifier, validation-time enforcement, and typed rejection reasons so that C1 promotes only state-safe carriers of retryable losses.

**Scope:**

- Included: the authenticated classifier, REPLAY enforcement, wire rejection reasons with retry eligibility, C1 over the admissible parent set, the sentinel flip, UCC enablement, the soak evidence, and the system-integration fixture handoff
- Excluded: C2 and C3 (C3 stays rejected: fork choice must remain deploy-content-blind), the formal composition proofs and cardinality-aware state models (PR #311), and the Rocq section Overfill header edit (PR #311)

---

### EPIC-032: Protocol 7 Replay-Pressure Soak Profile (Issue #24 Comparison)

```yaml
epic_id: EPIC-032
title: "Protocol 7 Replay-Pressure Soak Profile (Issue #24 Comparison)"
status: pending
priority: p2
user_story: US-016
issues: [24, 1213]
owner: jeffrey-l-turner
reviewer: dylon
branch: ca/feature-protocol-7-replay-pressure-soak
pr_base_branch: ca-canary
pull_request: 1201
design: docs/designs/replay-pressure-soak.md
ratified: "2026-12-01, https://github.com/F1R3FLY-io/f1r3node-rust/pull/1201#pullrequestreview-6133298759"
blocked_by:
  - "PR #1118 merges into ca-canary, then the back-merge and ca-sync."
tasks:
  - id: TASK-032-1
    title: "Register the A-LIN counters at zero and add the linearizer.advance timer"
    status: complete
    completed_at: 2026-12-10
    commit: 98234aa61e
    branch: ca/feature-alin-zero-counters-linearizer-timer
    pr_base_branch: ca-canary
    pull_request: 1234
    notes:
      - "2026-12-11: the maintainer renamed the two series to v7.linearizer.alin-holds and v7.linearizer.advance.time (Amendment 4 of the design). The acceptance lines below keep the names of that time."
      - "2026-12-10: PR #1234 merged into ca-canary as 98234aa61e."
      - "2026-12-09: review fixes in 2a3a3b86a0. The timer starts after the step holds the engine locks, immediately before Linearizer::advance. A step that fails after an emit logs the emitted blocks with partial=true and records no sample."
      - "2026-12-09: 0c5f41b958 adds V6Engine::catch_up. While its guard is held, emitting steps record no sample and log catch_up=true. The restore loop of PR #1307 (restore_approved) calls tick() and must hold this guard, or its catch-up steps enter the timer."
    acceptance:
      - "A clean node exports v6.linearizer.alin-holds and finalizer.commit.alin-violations with the value 0 from node start."
      - "The candidate records the time of each linearization step that emits blocks (v6.linearizer.advance.time), with the n of that step: the user deploys of the emitted blocks."
      - "Tests show the zero series on a clean node and an increase after an A-LIN event."
  - id: TASK-032-2
    title: "Implement the replay_pressure campaign profile and its run adapter"
    status: complete
    completed_at: 2026-12-09
    commit: a26b74e9e5
    claimed_by: claude-session-d376e13c
    claimed_at: 2026-12-09T16:30:00Z
    decision: "2026-12-09: the user chose the design scope with a check script: no TLA+ model and no workflow file. The work stays on this branch."
    notes:
      - "Files: scripts/casper-soak/src/profiles/replay_pressure.rs, scripts/casper-soak/src/bin/casper-replay-pressure.rs, scripts/casper-soak/tests/replay_pressure.rs, and scripts/casper-soak/check-replay-pressure.sh."
      - "The required nodes are the four validators and the readonly node. Identity capture covers all six nodes."
      - "A ramp step is valid when the submitter stays at its target rate. A valid step without pressure is sustained."
      - "The plan must match the ratified pins: suite 54f89b68, rates 1 to 8 with 600-second steps, the 10/60/10-minute fixed phases, 900-second scaling steps, and the topology. Other values are invalid input."
      - "The adapter writes a complete conf/rust.conf. The candidate file changes only casper.genesis-block-data.protocol-version from 1 to 7. The suite reads conf/rust.conf from its checkout, so each role needs its own suite checkout."
    acceptance:
      - "scripts/casper-soak/src/profiles/replay_pressure.rs implements identity, prepare, generate, collect, and classify."
      - "The run adapter supplies the candidate protocol-version = 7 overlay and the binary paths to the pinned suite."
      - "Tests cover the identity, coverage, rate-ramp, and verdict rules, including the scaling verdict."
      - "The report includes R², residuals, and the leave-one-sample-out and leave-one-step-out slopes in the fit range after the fixed-cost rule. Tests cover constant log(time), an omission that changes whether the slope meets its limit, and a flagged better verdict that waits for ci-maintainer review."
      - "A missing sample is unknown and never a zero or a passing value."
  - id: TASK-032-3
    title: "Add the profile claim and its CbC evidence"
    status: complete
    completed_at: 2026-12-09
    claimed_by: claude-session-d376e13c
    claimed_at: 2026-12-09T18:00:00Z
    decision: "2026-12-09: the user chose a standalone claim. CLAIM-CASPER-SOAK-009 is not registered in verification-plan.jsonc, so CLAIM-CASPER-SOAK-001 stays unchanged."
    notes:
      - "Claim: docs/claims/casper-soak-replay-pressure.md. Review report: docs/casper/cbc-evidence/runs/casper-replay-pressure-20261209-01/report.json."
      - "The refutation tier is controlled-fixtures-pass. The claim has no TLA+ model."
      - "Review package casper-replay-pressure-20261209-01 at 49ef335c69. jltatbeach accepted it in PR #1201 review 6265291926. The acceptance package casper-replay-pressure-acceptance-20261209-01 and the four discharged ledgers carry the new claim digest."
    acceptance:
      - "A new claim under docs/claims/ uses the existing harness contract."
      - "The profile source is cbc=mandatory and has current verification records."
  - id: TASK-032-5
    title: "Log one baseline sample for each merge computation"
    status: complete
    completed_at: 2026-12-02
    notes:
      - "PR #1236 merged into dev as 97bd8eb454 on 2026-12-02. The commit is on master and ca-canary. This status was recorded on 2026-12-09."
      - "The line logs the stage times in seconds (branches_seconds, conflicts_map_seconds, rejection_options_seconds) and the block count as scope_blocks. The TASK-032-4 record producer converts the times to the nanosecond fields of the profile and maps scope_blocks to block_count."
    branch: feat/merge-sample-line
    pr_base_branch: dev
    pull_request: 1236
    acceptance:
      - "Each resolver pass of a merge computation writes one f1r3fly.merge.sample line with n (user deploys in the resolver merge set, without the dependents of late chains), the branches, conflicts_map, and rejection_options times, the scope anchor hash, and the number of merged blocks."
      - "Tests show one line for each resolver pass, also for a retried merge, and n equal to the user deploys of the merge set."
      - "The change reaches master through promotion before TASK-032-4 runs."
  - id: TASK-032-4
    title: "Run the issue #1213 comparison and post the scaling verdict"
    status: pending
    blocked_by: [TASK-032-1, TASK-032-2, TASK-032-5]
    notes:
      - "2026-12-09: the runner needs the system-integration CAPACITY_EVIDENCE_DIR hook (INBOX request in system-integration docs/ToDos.md), then a suite repin."
      - "2026-12-09: proposed design Amendment 3 runs each stage on its own shard. The profile checks ceremony, identity, and smoke for each session. The amendment needs ratification on PR #1201, and CLAIM-CASPER-SOAK-009 needs a new review package and acceptance."
      - "2026-12-09: the evidence hook is on system-integration main as 407bf1ed (PR #239, promoted in PR #240). Commit 902cd654e5 on ca/feature-protocol-7-replay-pressure-soak repins the profile and the design. That branch has no open pull request because PR #1201 merged. PR #1328 repins CI on dev. The ca/* branches get that pin after promotion and ca-sync."
      - "2026-12-09: the collector reads timer samples only from the measured window, and skips log lines with catch_up=true or partial=true."
      - "2026-12-09: review package casper-replay-pressure-20261209-02 is out of date after the repin. Build one new package after the runner exists."
    acceptance:
      - "The candidate pin contains PRs #1118 and #1234 on ca-canary. The stock master baseline pin contains PR #1236 after promotion."
      - "The run plan pins the candidate, the master baseline, the shared rate, and the durations before the paired runs."
      - "Docker and subprocess verdicts are reported separately."
      - "The slope verdict for each provider is posted on issue #1213."
  - id: TASK-032-6
    title: "Add the envelope and seal-attribution series for the seal-interning soak"
    status: complete
    claimed_by: claude-session-d376e13c
    claimed_at: 2026-12-10T21:00:00Z
    completed_at: 2026-12-10
    commit: c57a3feb51
    branch: ca/feature-throughput-scaling-suite
    pr_base_branch: ca/perf-seal-interning
    pull_request: 1327
    notes:
      - "2026-12-10: the maintainer approved docs/designs/seal-interning-throughput-soak.md. Amendment 1 uses v6.envelope.time, because Protocol 7 replay does not record block.replay.phase.user-deploys.*."
      - "The timer adds four regions: dispatch, handle_result, eval_cost_signed_term, and seal::admits_comm. The accumulator is in MembraneMeter, so no new task-local grows spawned futures."
      - "reduce.rs is cbc=mandatory. The reduce.rs waiver covers this change: ba8fb77522 extended it to the seal-attribution spans, together with the PR #1322 seal-entry memo."
      - "2026-12-11: the maintainer renamed the envelope series to v7.envelope.time (Amendment 2 of the design). The series measures Protocol 7 envelopes. Earlier notes and the reduce.rs waiver reason keep the old name."
      - "2026-12-11: the same change renamed v7.void-blocks, v7.conservation.audit.failures, and v7.conservation.audit.runs from the v6 prefix."
      - "2026-12-11: scripts/bench/extend-issue24-metrics.sh adds the envelope and seal-attribution series to the telemetry that each soak records. The harness adds the play and replay phases together."
    acceptance:
      - "Each play and replay envelope records v6.envelope.time, accounting.seal-attribution.time, and accounting.seal-attribution.spans with a phase label."
      - "A test plays and replays a block with a COMM and checks the samples."
      - "Each block replay writes one 'replayed block envelopes' log line with the block sums (added with TASK-032-7)."
  - id: TASK-032-7
    title: "Add the same-protocol seal-interning mode to the replay-pressure profile"
    status: complete
    completed_at: 2026-12-11
    claimed_by: claude-session-d376e13c
    claimed_at: 2026-12-10T22:00:00Z
    branch: ca/feature-throughput-scaling-suite
    pull_request: 1327
    notes:
      - "2026-12-10: the mode, 10 new fixture tests (34 in total), the claim text, and the check script are done. check-replay-pressure.sh passes."
      - "2026-12-10: review package casper-replay-pressure-20261210-01 at ba8fb77522. The check script exits 0, the 34 tests pass, and the sources do not change during the check. The four ledgers are pending against the new report."
      - "2026-12-11: jltatbeach accepted the binding in PR #1327 comment 7619265061 at f8d0faea03 and signed the acceptance payload in the cbc-acceptance namespace. The acceptance package casper-replay-pressure-acceptance-20261210-01 and the four discharged ledgers carry the new claim digest."
      - "2026-12-11: the review of PR #1327 found that the first payload copied an incorrect limit: no CI workflow runs the replay-pressure fixtures. jltatbeach signed a corrected payload. Package casper-replay-pressure-acceptance-20261210-02 supersedes -01, and the four ledgers point to it."
      - "2026-12-11: the profile reads v7.linearizer.alin-holds after the rename in 3dd58ad32e. Review package casper-replay-pressure-20261211-01 at 3dd58ad32e: the check script exits 0, the 34 tests pass, and the sources do not change during the check. The four ledgers are pending against the new report. Remaining: a new maintainer acceptance of CLAIM-CASPER-SOAK-009."
      - "2026-12-12 (UTC): jltatbeach accepted the binding in PR #1351 comment 7644300892 at 7ac21f8c87 and signed the acceptance payload in the cbc-acceptance namespace. The acceptance package casper-replay-pressure-acceptance-20261211-01 records the signature. The four ledgers are discharged."
    acceptance:
      - "The mode checks the revert, the cross-build observer, coverage, and the gain verdict of the design."
      - "The replay-pressure claim gets the new statements, and its CbC evidence is verified and accepted again."
  - id: TASK-032-8
    title: "Add the seal deploy kind to the system-integration capacity harness and repin"
    status: pending
    notes:
      - "Cross-repository: the change is in system-integration. Record the request in its docs/ToDos.md INBOX."
  - id: TASK-032-9
    title: "Build the baseline revert, the cross-build observer adapter, and the L1 sweep for both roles"
    status: pending
    blocked_by: [TASK-032-6, TASK-032-7, TASK-032-8]
    notes:
      - "The baseline is the candidate head with 9482dc11c7, e5e178df76, and c1f93b1f3a reverted. The revert conflicts in dispatch.rs, reduce.rs, and seal.rs must keep the four timer regions."
      - "The adapter must write the overlay for the baseline in the seal-interning mode, start the readonly node with the other binary, and make replay_block observations from the 'replayed block envelopes' log lines in the measured window."
```

**Context:** Issue #24 closes when this profile shows that the Protocol 7 A-LIN path scales as O(n) and the regular-train merge scales as O(n²). The design records the decisions of 2026-11-29 and 2026-12-01.

---

### EPIC-034: BountyMesh Primary CI Runners with OCI Fallback

```yaml
epic_id: EPIC-034
title: "BountyMesh Primary CI Runners with OCI Fallback"
status: pending
priority: p2
user_story: US-018
branch: ci/depin-runner-provider
pr_base_branch: dev
created_at: 2026-10-27
updated_at: 2026-12-04
claimed_by: null
claimed_at: null
blocked_by:
  - "BountyMesh provisioningdeployment conventions are a draft. The CI runner tags dgx-spark and dgx-spark-cluster are proposals."
  - "BountyMesh CPU runners on Docker are planned. Their repository is not yet in the workspace."
decision: "2026-10-27: the user chose BountyMesh as the DePIN provider, DePIN as the primary provider with automatic OCI fallback, and OCI for the merge recovery soaks."
tasks:
  - id: TASK-031-8
    title: "Profile and benchmark the BountyMesh host against the OCI runners"
    status: in_progress
    priority: p2
    claimed_by: claude-session-5dae053b
    claimed_at: 2026-10-28T04:45:00Z
    blocked_by: []
    decision: "2026-10-28: the user chose to emulate the OCI amd64 shape on the BountyMesh host, to measure only the heavy Integration Pipeline jobs and the Docker image builds, and to use the dev head. cargo build and cargo test stay on the GitHub-hosted runners."
    notes:
      - "2026-10-27: the user asked to profile and benchmark the current BountyMesh host before the routing and fallback work, because this host will run the jobs that the OCI runners run now."
      - "The first host is x86_64 bare metal: AMD Threadripper PRO 5995WX, 128 threads, 995 GB RAM, 915 GB ext4. It is not DGX Spark. The results can change the architecture routing of TASK-031-2."
      - "launch-runner.sh in the system-integration repository sets the OCI shapes. This repository does not set them."
      - "Only amd64 is compared now. arm64 is compared when a BountyMesh arm64 host is available."
      - "system-integration ci/oci-runners/state.env sets the OCI shapes: amd64 VM.Standard.E6.Flex with 16 OCPUs (32 threads) and 48 GB, arm64 VM.Standard.A1.Flex with 16 OCPUs and 32 GB."
      - "The Docker image builds do not run on OCI. They run on the persistent f1r3fly-rust-ci runners."
      - "Each emulated job runs in a privileged Docker-in-Docker container with a 32 CPU and 48 GB limit, so the node containers of the docker provider also get the limit. A plain cgroup limit does not cover containers that dockerd starts."
    acceptance:
      - "A hardware profile of the BountyMesh host and of each OCI runner shape (amd64 and arm64) records the CPU model, threads, RAM, disk type, and network throughput to GitHub and to the container registry"
      - "The dev head runs on the BountyMesh host in the emulated OCI amd64 shape and without a limit: the Docker image build and each amd64 heavy Integration Pipeline job, with three runs for each measurement. Recent OCI runs of the same jobs give the OCI times."
      - "A table in docs/discoveries/ gives the wall-clock time of each measurement on each provider, with the median and the spread, and the run IDs and the head SHA"
      - "The table records the job startup time on each provider, from queue to first step"
      - "The discovery states how many concurrent heavy runs the host supports before the median job time is more than the OCI median, and TASK-031-5 uses this value as its concurrency limit"

  - id: TASK-031-1
    title: "Runner provider variable, ci-DePIN label, and one shared resolver"
    status: pending
    priority: p2
    claimed_by: null
    blocked_by: []
    notes:
      - "2026-10-27: the user asked for a per-pull-request label, so BountyMesh can be tested on one pull request at a time."
    acceptance:
      - "A repository variable selects bountymesh or oci. An unset variable selects bountymesh."
      - "A ci-DePIN label on a pull request of this repository selects bountymesh for that pull request, whatever the variable says"
      - "The resolver reads the current labels of the pull request, as Resolve Target reads ci-heavy, so a rerun applies a label change"
      - "Adding or removing ci-DePIN reruns CI through the CI Heavy Label workflow, with no push"
      - "One resolver step gives the runner labels to every workflow that launches ephemeral runners, except merge-recovery-soak.yml"
      - "A script test covers the unset, bountymesh, oci, and invalid values, and a pull request with and without ci-DePIN. An invalid value fails the run with an error annotation."

  - id: TASK-031-2
    title: "Architecture routing for BountyMesh runners"
    status: pending
    priority: p2
    claimed_by: null
    blocked_by: ["TASK-031-8"]
    notes:
      - "BountyMesh GPU compute is NVIDIA DGX Spark (GB10), which is an aarch64 platform. The amd64 jobs of the heavy Integration Pipeline cannot run on it."
      - "2026-10-27: the user reported that BountyMesh will soon support CPU runners on Docker. Their repository is not yet in the workspace. The routing must use these runners when they declare the job architecture."
    acceptance:
      - "The resolver routes each job by its architecture to a BountyMesh runner label that declares that architecture, and to OCI when no BountyMesh label declares it"
      - "Until BountyMesh CPU runners are available, arm64 jobs use the DGX Spark labels and amd64 jobs use OCI"
      - "The run summary names the provider of each runner job"

  - id: TASK-031-3
    title: "BountyMesh runner registration and job isolation"
    status: pending
    priority: p2
    claimed_by: null
    blocked_by: ["BountyMesh provisioningdeployment conventions"]
    notes:
      - "DGX Spark units are persistent hosts, not single-use VMs. Isolation must come from the runner mode, not from host deletion."
      - "The planned BountyMesh CPU runners on Docker need the same registration and isolation controls."
    acceptance:
      - "Each BountyMesh runner takes one job and then deregisters (GitHub ephemeral runner mode), and the next job starts with a clean workspace and no containers or volumes of the previous job"
      - "Runner registration uses a short-lived token from a GitHub App. No long-lived registration token is stored on a unit."
      - "A dispatched heavy run on BountyMesh labels completes, and the run summary shows the unit hostname and the provider"

  - id: TASK-031-4
    title: "Automatic BountyMesh fallback when the OCI quota is exceeded"
    status: pending
    priority: p2
    claimed_by: null
    blocked_by: []
    decision: "2026-12-04: the user chose one trigger for the fallback: an OCI launch that fails with LimitExceeded. The run does not track or estimate the remaining quota. A GitHub App is not necessary, because the launch job in _integration-pipeline.yml makes the decision."
    notes:
      - "2026-12-04: run 47441473967 of pull request #1253 failed at Launch Ephemeral Runners with OCI LimitExceeded. The integration jobs then stayed in the queue for run-<id> runners that did not start."
      - "This task replaces the earlier trigger (no BountyMesh runner online, or a start timeout) with LimitExceeded. Each run tries OCI first. After a LimitExceeded failure, the run uses BountyMesh. Thus no state is kept between runs."
      - "launch-runner.sh is in the system-integration repository. A distinct exit code for LimitExceeded is a change in that repository. Until that change is pinned, the launch step finds LimitExceeded in the launcher output."
      - "Jobs get their runs-on labels when they start. The integration matrices therefore read the labels from an output of the launch job."
      - "The fallback has an effect only for an architecture that has a registered BountyMesh runner (TASK-031-3). At this time that is arm64 on DGX Spark. The amd64 jobs need the planned BountyMesh CPU runners."
      - "The concurrency limit of TASK-031-5 must apply before the fallback sends jobs to shared BountyMesh units."
    acceptance:
      - "The launch step identifies an OCI launch that fails with LimitExceeded, separately from other launch failures"
      - "After a LimitExceeded failure, the launch job does not fail. It gives the BountyMesh runner labels for each affected architecture as a job output."
      - "Each other launch failure fails the run, as before"
      - "The integration matrices read their runs-on labels from the output of the launch job"
      - "The existing tag step and end-of-run cleanup terminate the OCI VMs that OCI accepted before the LimitExceeded failure"
      - "The run summary records the provider of each architecture and the reason for the fallback"
      - "A script test covers a launch with no failure, a LimitExceeded failure, a partial launch with a LimitExceeded failure, and a different launch failure"
      - "When TASK-031-3 is complete, a dispatched run with a LimitExceeded failure completes its arm64 jobs on BountyMesh runners. The run ID and head SHA are recorded in this task."

  - id: TASK-031-5
    title: "Cleanup and cost limits for BountyMesh runners"
    status: pending
    priority: p2
    claimed_by: null
    blocked_by: ["TASK-031-3"]
    acceptance:
      - "A scheduled check removes offline or stale BountyMesh runner registrations, as the OCI reaper does for OCI instances"
      - "A limit on concurrent BountyMesh jobs keeps units available for OTLaaS tenancy, and a job above the limit falls back to OCI"

  - id: TASK-031-6
    title: "Check and evidence parity"
    status: pending
    priority: p2
    claimed_by: null
    blocked_by: ["TASK-031-3", "TASK-031-4"]
    acceptance:
      - "A heavy Integration Pipeline run with BountyMesh as the primary provider publishes the same required checks and artifacts as an OCI run of the same commit"
      - "The run IDs of both runs and the head SHA are recorded in this task"

  - id: TASK-031-7
    title: "Document the runner provider"
    status: pending
    priority: p2
    claimed_by: null
    blocked_by: []
    acceptance:
      - "docs/ci.md describes the variable, its values, the architecture routing, the fallback, and the credentials and tailnet access that each provider needs"
      - "docs/ci.md states that the merge recovery soaks always use OCI"
```

**Context:** The heavy Integration Pipeline depends on one cloud provider and its daily instance quota. BountyMesh units become the primary CI runners, and OCI stays the fallback and the soak platform. BountyMesh compute is persistent DGX Spark hardware on a Tailscale tailnet, so job isolation, registration credentials, and capacity for OTLaaS tenancy need explicit controls. DGX Spark is aarch64, so amd64 jobs stay on OCI until the planned BountyMesh CPU runners on Docker are available.

**Scope:**

- Included: the provider variable and resolver, architecture routing, BountyMesh runner registration, the OCI fallback, cleanup and capacity limits, parity evidence, and the documentation
- Excluded: the merge recovery soaks, which stay on OCI, and the BountyMesh provisioning conventions, which the provisioningdeployment repository owns

```yaml cross-reference
reference:
  purpose: current
  repository: https://gitlab.com/smart-assets.io/BountyForge/bountymesh/provisioningdeployment
  checkout: ../../../SA/BountyForge/BountyMesh/provisioningdeployment
  revision: dev
  path: README.md
  url: https://gitlab.com/smart-assets.io/BountyForge/bountymesh/provisioningdeployment/-/blob/dev/README.md
```

---

### EPIC-035: RSpace Concurrency Roadmap

```yaml
epic_id: EPIC-035
title: "RSpace Concurrency Roadmap"
status: pending
priority: p3
user_story: US-019
branch: ca/docs-rspace-concurrency-roadmap
pr_base_branch: ca-canary
created_at: 2026-12-11
updated_at: 2026-12-11
claimed_by: null
claimed_at: null
blocked_by:
  - "The design is a proposal. The maintainer has not ratified it or answered decisions D1 to D5."
decision: "2026-12-11: the user asked for an aspirational roadmap document on a branch from ca-canary, with a machine-neutral contract, a code reading only, and proposals for new or extended benchmarks."
tasks:
  - id: TASK-035-1
    title: "RSpace benchmark with a trivial matcher and no interpreter (B1)"
    status: pending
    priority: p3
    claimed_by: null
    blocked_by: []
    acceptance:
      - "The benchmark runs produce and consume on byte types with a matcher that compares bytes"
      - "The report gives throughput for each core count on the dev and ca-canary revisions"

  - id: TASK-035-2
    title: "Probes on the channel locks, the checkpoint mutex, and the hot store shards (B4)"
    status: pending
    priority: p3
    claimed_by: null
    blocked_by: []
    acceptance:
      - "The lock probe reports acquisitions, contended acquisitions, and wait time for each new site"
      - "The probes compile to plain locks when the scaling-probes feature is off"

  - id: TASK-035-3
    title: "Stripe collision report (B5)"
    status: pending
    priority: p3
    claimed_by: null
    blocked_by: []
    acceptance:
      - "The report gives the stripes held for each operation and the collision rate for each workload"

  - id: TASK-035-4
    title: "Lock share report and a ranked plan for opportunities O1 to O8"
    status: pending
    priority: p3
    claimed_by: null
    blocked_by:
      - TASK-035-1
      - TASK-035-2
      - TASK-035-3
    acceptance:
      - "The design document records the lock share of each site and marks each opportunity as supported or not supported"
```

The design is the [RSpace Concurrency Roadmap](designs/rspace-concurrency-roadmap.md).
The tasks cover its first phase only. Later phases get tasks after TASK-035-4.

---

## Epic Dependency Graph

```text
PR #390 meeting record + PR #216 candidate ─> EPIC-017 pre-merge plan and baseline
PR #430 ─> PR #431 ─> PR #432 ─> PR #433 ─> EPIC-017 harness prerequisites
EPIC-010 / EPIC-012 / EPIC-015 / EPIC-016 ─> EPIC-017 shared evidence and fixtures
EPIC-017 handoff + PR #216 merged into dev ─> EPIC-018 post-merge formal harness PR
EPIC-020 (node log and accept-path limits, complete 2026-10-06) ─> merged to dev before PR #447
EPIC-017 harness + PR #441 stage metrics ─> EPIC-021 (issue #24 root cause, fix/issue-24 -> dev)
EPIC-021 evidence + EPIC-025 boundary (PR #651) ─> EPIC-027 (issue #24 close-out, perf/issue-24-adaptive-execution -> dev)
PR #1118 + PR #1201 ratification ─> EPIC-032 (issue #24 comparison, ca/feature-protocol-7-replay-pressure-soak -> ca-canary)
PR #1327 scaling harness ─> EPIC-035 (RSpace concurrency roadmap, ca/docs-rspace-concurrency-roadmap -> ca-canary)
EPIC-019 (node observation, PR #447 -> dev) ─> EPIC-017 TASK-017-12 node prerequisite (soak branch)
EPIC-011 (TLA exhaustive baseline, complete) ─> EPIC-012 / TASK-012-22
EPIC-012 (open-issue PR queue)              (all other lanes start independently)
PR #299 ─> PR #312 ─> EPIC-016 (key-contention close-out) ─> PR #311 (formal, merges last)

EPIC-001 (system-integration alignment)    EPIC-003 (f1r3node: merge critical PRs)
EPIC-002 (monitoring separation)               |
                                                 v
                                            EPIC-004 (f1r3node-rust: code sync)
                                                 |
                                            +----+----+----+
                                            |    |    |    |
                                            v    v    v    v
                                          005  006  007
                                        (issues)(repos)(PRs)
                                            |    |    |
                                            +----+----+
                                                 |
                                                 v
                                            EPIC-008
                                         (deprecation/archive)
```

---

## Task States

| Status | Meaning | Next Action |
|--------|---------|-------------|
| `pending` | Not started | Available to claim |
| `in_progress` | Being worked on | Continue or handoff |
| `blocked` | Waiting on dependency | Check `blocked_by` |
| `review` | Ready for review | Review and approve |
| `complete` | Done | Move to CompletedTasks.md |

---

## Workflow

1. **Find next task**: Use `/nextTask` to identify the highest priority unclaimed task
2. **Claim task**: Use the [Implementer Identification](https://gitlab.com/smart-assets.io/gitlab-profile/-/blob/master/docs/common/stigmergic-collaboration.md#implementer-identification) format for `claimed_by`. Set `status: in_progress`
3. **Implement**: Use `/implement` to execute with full context
4. **Complete**: Mark `status: complete` when acceptance criteria met
5. **Move epic**: When all tasks complete, move epic to `docs/CompletedTasks.md`

---

## References

- **Shared Migration Plan:** `/tmp/migrationPlan.md`
- **User Stories:** `docs/UserStories.md`
- **Completed Work:** `docs/CompletedTasks.md`
- **Backlog:** `docs/Backlog.md`
- **System-Integration Migration Plan:** `../system-integration/docs/migration-to-rust-node.md`
