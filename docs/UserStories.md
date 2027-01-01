---
doc_type: user_stories
version: "1.1"
last_updated: 2026-11-17
---

# User Stories

This document captures user stories that drive feature development. User stories are reverse-engineered from completed epics and updated as new features are planned.

**Document Structure**
- Active stories: This file (`docs/UserStories.md`)
- Implementation tracking: `docs/ToDos.md` (epics and tasks)
- Completed work: `docs/CompletedTasks.md`

**Format:** Each story follows the standard template:
> As a [persona], I want [capability] so that [benefit].

**User Stories Standard Reference** (canonical):
[user-stories-standard.md](https://gitlab.com/smart-assets.io/gitlab-profile/-/blob/master/docs/common/user-stories-standard.md)

---

## Active Stories

#### US-010: Refuse excess deploy intake and record expiry drops

As a deploy client, I want an explicit overload refusal so that I can retry or use another validator.
I want an expiry outcome for an accepted deploy that no block includes.

**Implemented in:** EPIC-012

**Value Stream:** Transaction Processing

**Status:** In progress

**Acceptance Criteria:**

- The deploy pool is bounded by record count and encoded bytes.
- A full pool and admission contention return stable, retryable API errors without saving the candidate.
- Concurrent requests cannot share the last free slot.
- Admission saves the lifecycle row before the pool insert.
- Lifecycle evaluation preserves consensus bounds and terminal records.

**Design:** [Deploy admission](designs/deploy-admission.md).
**Specification:** [Deploy admission](specs/deploy-admission.md).

---

#### US-014: Verified soak segment cleanup

> As a **release engineer**, I want **verified segment cleanup and source-bound launch checks** so that **a scheduled soak cannot use an unverified cleanup implementation**.

**Implemented in:** EPIC-030

**Value Stream:** Release Assurance

**Status:** In progress

**Acceptance Criteria:**

- [x] Two consecutive segments stop detached writers and preserve failure information.
- [x] Negative controls demonstrate that missing cleanup and ignored failures fail verification.
- [x] Launch checks bind the actual control checkout to current evidence and signed maintainer acceptance.
- [x] Git attributes route mandatory artifacts to their claim and verification records.
- [x] A pinned external CbC runtime supplies shared verification commands without copied runtime source.
- [x] Missing or modified runtime files prevent verification and launch.

- [ ] A maintainer independently accepts the verified cleanup sources before launch.

**Design:** [Soak cleanup verification](designs/soak-cleanup-verification.md).

---

#### US-013: Trusted daily back-merges

> As a **release engineer**, I want **verified daily back-merges** so that **the release train accepts only release code and verified base merges**.

**Implemented in:** EPIC-029

**Value Stream:** Release Assurance

**Status:** In progress

**Acceptance Criteria:**
- [ ] The validator accepts clean base merges without a new release source.
- [ ] Pull request code cannot change the trusted validator.
- [ ] The daily queue requires a successful status on the current head commit.

**Design:** [Daily back-merge provenance](plans/ca-daily-provenance.md).

---

#### US-015: Exact token amounts

> As a node operator, I want all token amount paths to support unsigned 256-bit values so that large balances, bonds, and fees remain exact.

**Implemented in:** EPIC-031

**Value Stream:** Node reliability

**Status:** In Progress

**Acceptance Criteria:**

- [ ] Genesis, transfers, bonds, fees, APIs, and persistence retain exact amounts.
- [ ] Consensus and replay agree for amounts above the 64-bit range.
- [ ] The default maximum bond is 2^256-1 and invalid amounts are rejected.
- [ ] The Integration gates pass with clients that send the new encoding.

---

## Completed Stories

---

#### US-004: 60-hour merge-recovery soak benchmark metrics

> As a **release engineer validating consensus changes**, I want **capture benchmark metrics from the 60-hour merge-recovery soak (per-iteration throughput, failure rate, and node resource/finalization measurements) with a machine-readable summary artifact** so that **sustained-load performance and stability are measurable and comparable across releases instead of pass/fail only**.

**Implemented in:** EPIC-010

**Value Stream:** Release Assurance

**Status:** Planned

**Acceptance Criteria:**
- [ ] Each soak iteration records wall-clock duration, pytest pass/fail counts, and provider (docker/subprocess) in a per-iteration metrics file
- [ ] Node resource metrics (peak RSS, finalization latency) are sampled during each iteration and included in the metrics file
- [ ] A run-level summary artifact (JSON) aggregates iterations, failure rate, and throughput, and is uploaded by the merge-recovery-soak workflow
- [ ] Two soak runs can be diffed to detect performance regressions between refs

---


#### US-006: Verify the Casper soak harness

> As a **release engineer**, I want **to verify source-bound Casper harness behavior** so that **I can reject incomplete or misleading experiment evidence**.

**Implemented in:** EPIC-017

**Value Stream:** Consensus Correctness

**User Flow:** FLOW-001

**Status:** In Progress

**Acceptance Criteria:**
- [ ] The harness preserves immutable identities and failure history.
- [ ] The workflow retains exact control verdicts and driver evidence.
- [ ] Claim verification remains separate from node observations.

---

## Planned Stories

#### US-019: A concurrency contract for execution on RSpace

> As a **virtual machine implementer**, I want **a stated concurrency contract for RSpace and measured scaling limits** so that **a machine other than the Rholang interpreter can use RSpace without a change to its correctness rules**.

**Implemented in:** [EPIC-035](ToDos.md#epic-035-rspace-concurrency-roadmap)

**Value Stream:** Ecosystem Integration

**Status:** Planned

**Design:** [RSpace Concurrency Roadmap](designs/rspace-concurrency-roadmap.md). This story is aspirational and has no schedule.

**Acceptance Criteria:**
- [ ] A benchmark measures RSpace with no interpreter, and a report gives the lock share of each serialization point on both lines.
- [ ] Each change that removes a serialization point has an equivalence check on charges and traces.
- [ ] A port between RSpace and a virtual machine exists, and the Rholang interpreter uses it with no behavior change.
- [ ] The maintainer has recorded the data model, cost unit, and mixed COMM decisions of the design.

---

#### US-018: DePIN as the primary CI runner infrastructure

> As a **CI maintainer**, I want **the ephemeral CI runners to use DePIN infrastructure first and OCI as the fallback, selected through a GitHub repository variable** so that **CI capacity does not depend on one cloud provider and its daily instance quota**.

**Implemented in:** EPIC-034

**Value Stream:** Release Assurance

**Status:** In Progress

**Acceptance Criteria:**
- [ ] A repository variable selects the primary runner provider for the CI workflows that launch ephemeral runners. DePIN is the primary provider when the variable is not set. The value for OCI makes these workflows use OCI only.
- [ ] With DePIN as the primary provider, the heavy Integration Pipeline runs on DePIN runners and publishes the same checks and evidence as on OCI.
- [ ] If DePIN provisioning fails, the run falls back to OCI runners automatically. The run summary records the fallback, the failed provider, and the reason.
- [ ] The merge recovery soaks continue to run on OCI runners. The variable does not change the soak provider.
- [ ] A change of the variable takes effect on the next run, with no workflow edit.
- [ ] A `ci-DePIN` label on a pull request selects DePIN runners for that pull request, whatever the variable says. When the label is removed, the next run uses the provider of the variable.
- [ ] Runner cleanup and cost limits apply to DePIN runners in the same way as to OCI runners.
- [ ] docs/ci.md describes the variable, its values, and the credentials that each provider needs.

---

#### US-017: Traceable cost-accounting direction

> As a **protocol reviewer**, I want **traceable accounting rules** so that **I can distinguish resource authorization from execution, validation, and finality**.

**Implemented in:** [EPIC-028](ToDos.md#epic-028-cost-accounting-direction-and-reference-authority).

**Status:** Planned

**Reference plan:** [Cost-Accounting Direction and Reference Plan](plans/cost-accounting-direction.md).

**Acceptance Criteria:**

- [ ] The reference registry identifies exact source versions, document owners, authority scope, and unresolved evidence.
- [ ] The comparison separates the original proposal, recorded requirements, and the pinned current candidate.
- [ ] The contract distinguishes funding units, signature roles, evaluation completion, and physical work bounds.
- [ ] D-12's extension or successor has recorded dispositions without silently replacing the existing decision.
- [ ] Canonical documentation and glossary links reflect accepted rules and explicit deferred questions.

---

#### US-011: Pluggable state machine replication per shard

> As a **platform architect**, I want **each shard to select its state machine replication mechanism (CBC Casper, Cordial Miners, Casanova, or the RGB peer-clique sidecar with Bitcoin anchoring) behind one replication boundary** so that **a new mechanism plugs in without changes to node wiring, APIs, transport, or Rholang execution**.

**Implemented in:** EPIC-025 (design PR #627, issue #624 with PR #651, and issue #625)

**Status:** In Progress

**Acceptance Criteria:**
- [ ] A design document extends docs/artifacts/f1r3fly-consensus-neutral-sm.md. It defines the boundary, maps the needs of all four mechanisms, and resolves the OrderingMedium question (section 12). Maintainers approve it before code.
- [ ] The boundary expresses ordering, validity, finality or settlement, and external anchoring. It has no DAG parent, justification, bond, or equivocation types, so a mechanism without a block DAG can implement it.
- [ ] Node services (startup wiring, gRPC and HTTP APIs, proposer loop, transport handlers) use only the boundary. Mechanism-specific API fields move to mechanism-scoped extensions. CBC wire compatibility stays.
- [ ] CBC Casper implements the boundary with no behavior change. The full test suite passes and a soak gives the same consensus results.
- [ ] Shard configuration selects the mechanism. A test-only second mechanism runs the node wiring tests without CBC code.

---

#### US-009: Bounded node behavior under resource faults

> As a **node operator**, I want **bounded retries and log storage** so that **resource faults do not fill deployment disks**.

**Implemented in:** EPIC-020

**Value Stream:** Node Operations

**User Flow:** FLOW-002

**Status:** Complete

**Acceptance Criteria:**
- [x] TASK-020-1 bounds accept-error retries and log output while preserving error delivery and connection recovery.
- [x] TASK-020-1 applies no error backoff after a successful accept and releases listener resources when the consumer closes.
- [x] TASK-020-2 enforces byte limits for each log file and the complete log directory.
- [x] TASK-020-3 uses one deployment sink and verifies container log caps, including the coordinated system-integration change.
- [x] TASK-020-4 stops the soak workload when node or container logs exceed their budgets.

**Verification Boundary:**

Hosted run 36651370411 passed all seven transport resource regressions and all 400 comm tests, with zero skipped tests.
The [evidence report](work-logs/evidence/task-020-1-hosted-20260930-01/report.json) records the tested source and assertion bounds.
These controlled tests do not verify complete deployment storage limits, the descriptor-exhaustion cause, or a live soak campaign.

TASK-020-2 adds 100 MiB per-file and 2 GiB directory limits for the file sink.
[Local verification](work-logs/archived/EPIC-020/task-020-2-byte-bounded-logging-20260930.md) passed 781 tests across shared, node, and comm, with zero skips.
TASK-020-3 now has [local deployment verification](work-logs/archived/EPIC-020/task-020-3-deployment-log-caps-20260930.md) for explicit single sinks and configured container caps.
The system-integration single-sink change merged into its `dev` branch through PR #146 at `ccd717195`.
The [external handoff](handoffs/task-020-3-system-integration-20260930.md) records the contract review and the sink contract for each deployment.
TASK-020-4 added guardian enforcement of the log budgets in PR #622, accepted on 2026-10-05. A live deployment exercise remains a separate obligation.
EPIC-020 was archived on 2026-10-06 with all four tasks complete.

---

#### US-005: Congruent Casper test infrastructure

> As a **consensus developer writing Casper specs**, I want **one canonical test-node and test-network fixture tree with a common-caller interface** so that **specs exercise production-shaped behavior without duplicated helpers that drift apart and silently lose capabilities**.

**Implemented in:** EPIC-015

**Value Stream:** Consensus Correctness

**Status:** Planned

**Acceptance Criteria:**
- [ ] A common caller creates a standalone test node or a configured test network without learning storage, runtime, transport, or consensus-construction details
- [ ] Features that exist only in the duplicate `casper/tests` helper tree are ported to the canonical fixtures before the duplicate tree collapses to re-exports
- [ ] The duplicate helper tree is removed and the two fixture trees can no longer diverge
- [ ] Behavioral variation (parent limits, synchrony, read-only nodes, bootstrap selection, empty blocks, deploy lifespan) is explicit configuration with behavior tests

---

#### US-001: System-Integration Compatibility

> As a **platform operator**, I want **f1r3node-rust's Docker configuration to be directly compatible with the system-integration orchestration tooling** so that **the migration from dual Scala/Rust support to Rust-only can proceed without manual fixups**.

**Implemented in:** EPIC-001, EPIC-002

**Value Stream:** Ecosystem Integration

**Acceptance Criteria:**
- [x] Genesis wallets.txt identical between repos (20 wallets, correct balances)
- [x] Docker image env var standardized to `F1R3FLY_IMAGE`
- [x] Shard network name standardized to `f1r3fly-shard`
- [ ] Monitoring separated into its own compose file (matches system-integration pattern)
- [ ] Shard verified to start with updated configuration
- [ ] system-integration's `services.yml` can point to this repo's `master` branch

**Completed:** Planned

---

#### US-002: Migrate to Standalone Rust Repository

> As a **F1R3FLY developer**, I want **the Rust blockchain node to live in a standalone repository (f1r3node-rust) with clean Cargo-only tooling** so that **we can iterate faster without Nix/SBT/Scala build complexity and contributors only need standard Rust tooling**.

**Implemented in:** EPIC-003 through EPIC-008

**Value Stream:** Ecosystem Integration

**Acceptance Criteria:**
- [ ] All critical PRs (Reified RSpaces #328-#338) merged in f1r3node before cutover
- [ ] f1r3node-rust at full parity with f1r3node rust/dev HEAD
- [ ] CI/CD pipeline produces Docker images from f1r3node-rust
- [ ] All 22 Rust-relevant issues migrated to f1r3node-rust
- [ ] External repos (system-integration, pyf1r3fly) point at f1r3node-rust
- [ ] f1r3node archived with deprecation notice
- [ ] Docker image published as `f1r3fly-rust` to Oracle Container Registry (`us-sanjose-1.ocir.io/axd0qezqa9z3/f1r3fly-rust`, public)
- [ ] Version continuity maintained (v0.4.x series)

**Completed:** Planned

---

#### US-003: Distributed OCI testbed for latency benchmarking

> As a **platform engineer**, I want **to deploy a single F1R3FLY shard across two isolated OCI VPSes and run repeatable latency benchmarks against it** so that **we can measure network-latency-bound consensus performance and detect regressions as the node evolves**.

**Implemented in:** EPIC-009

**Value Stream:** Release Assurance

**Status:** In Progress

**Acceptance Criteria:**
- [ ] Justfile recipes provision and deploy a 2-VPS OCI testbed in us-sanjose-1 f1r3fly-devops compartment
- [ ] VPS-1 runs the bootstrap node; VPS-2 runs 2 validators and 1 read-only observer (single shard)
- [ ] Nodes discover each other over public internet via Kademlia and bootstrap URL (no Docker internal DNS)
- [ ] Genesis ceremony completes and the shard finalizes blocks end-to-end
- [ ] Latency benchmark ported from f1r3node run-latency-benchmark.sh; emits load summary and p50/p95 reports
- [ ] `just oci-down` tears down the testbed and frees all OCI resources
- [ ] Option B (inter-shard consensus) captured separately in Backlog.md as BACKLOG-FI-001

**Completed:** Planned

---

## Relationship to Epics

User stories capture the **why** (user need and benefit). Epics capture the **what** (technical implementation tasks).

| Artifact | Purpose | Location |
|----------|---------|----------|
| Value Stream | End-to-end flow of one kind of value | `**Value Stream:**` line of each story |
| User Story | Business/user need | `docs/UserStories.md` |
| Epic | Implementation scope | `docs/ToDos.md` |
| Task | Technical work item | Nested in epic YAML |
| Acceptance Criteria | Business definition of done | In user story |
| Task acceptance | Measurable technical evidence | `acceptance` list of each task |

The [task tracking guide](task-tracking.md) lists the value streams and the claim rules.

**Workflow:**
1. Identify user need -> Create user story
2. Design solution -> Create epic with tasks
3. Implement -> Work through tasks via `/nextTask` and `/implement`
4. Complete -> Mark epic complete, update story status

---

## References

- **Task Tracking:** `docs/ToDos.md`
- **Completed Work:** `docs/CompletedTasks.md`
- **User Stories Standard** (canonical): [user-stories-standard.md](https://gitlab.com/smart-assets.io/gitlab-profile/-/blob/master/docs/common/user-stories-standard.md)

## Story Template

Use this template when adding new user stories:

```markdown
#### US-XXX: [Short Title]

> As a **[persona]**, I want **[capability]** so that **[benefit]**.

**Implemented in:** [EPIC-ID or "Planned"]

**Value Stream:** [Value stream name, see docs/task-tracking.md]

**Acceptance Criteria:**
- [ ] Criterion 1
- [ ] Criterion 2
- [ ] Criterion 3

**Completed:** [Date or "Planned"]
```

---

#### US-016: Protocol 7 replay-pressure comparison

> As a **release engineer**, I want **a soak profile that compares the Protocol 7 candidate with the regular release train under replay pressure** so that **issue #24 closes on measured scaling evidence**.

**Implemented in:** EPIC-032

**Value Stream:** Release Assurance

**Status:** Planned

**Acceptance Criteria:**

- [ ] The run pins the candidate and the baseline by commit and binary digest.
- [ ] A clean candidate reports explicit zero A-LIN counters.
- [ ] Both roles run a rate ramp, and the paired runs use the lower sustained rate.
- [ ] The scaling verdict fits log(time) against the measured log(n) for each provider.
- [ ] The verdict is posted on issue #1213.

**Design:** [Protocol 7 replay-pressure soak](designs/replay-pressure-soak.md).

