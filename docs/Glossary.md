# Glossary

> This glossary is **load-bearing**: documentation, design decisions
> (`docs/casper/theory/slashing/design/15-decision-records.md`), TDD plans
> (`docs/tdd-plans/`), and code review notes cite its anchors directly.
> Adding, renaming, or removing a term here is a documentation change,
> not a stylistic one.

This file keeps the repository's terminology consistent. It distinguishes the
canonical name for each concept from the near-synonyms that the codebase has
accumulated, and pins each name to a **Preferred usage** statement that
describes when the term applies and what to use instead in adjacent contexts.

The slashing subsystem's formal symbol table, acronym list, LTS labels, and
theorem-naming conventions live in
[docs/casper/casper/theory/slashing/design/02-glossary-and-notation.md](casper/theory/slashing/design/02-glossary-and-notation.md),
which remains authoritative for mathematical notation. Unifying that document
into this one is planned once the current EPIC-011 tasks complete (see
`docs/Backlog.md`).

Run `/review-codebase --glossary-only` to audit anchor integrity and the
minimum-term floor.

## Domain

**protocol** — this repository implements a BFT consensus protocol node
(CBC Casper consensus, slashing enforcement, Rholang execution). Protocol
correctness — proved, model-checked, and tested — is the organizing concern.

## Canonical Terms

### Execution attempt

An execution attempt is one runtime evaluation of a deploy against a selected state and execution budget.

**Preferred usage.** Use this term for the bounded evaluation scope, not all future activity of an installed contract.
Distinguish an execution attempt from block validation and finalization.
See [Execution and Resource Authorization](execution-and-resource-authorization.md#units-of-work).

### Evaluation completion

Evaluation completion occurs when the evaluation returns after its active reduction work finishes, or reports an execution error.
Unmatched receives can remain in RSpace after a successful evaluation.

**Preferred usage.** Use this term instead of an unqualified run-to-completion claim.
Distinguish evaluation completion from application completion and finalization.
See the [completion boundaries](execution-and-resource-authorization.md#completion-boundaries).

### Application completion

Application completion occurs when an application reaches its explicitly defined result or acknowledgment.

**Preferred usage.** State the result or acknowledgment that establishes completion.
Do not infer application completion from evaluation return or block finalization alone.
See the [completion boundaries](execution-and-resource-authorization.md#completion-boundaries).

### Atomic COMM

An atomic COMM is a tuple-space communication that matches sends and receives and enables a continuation.

**Preferred usage.** Use this term for the communication event, not a block, deploy, CPU instruction, or fixed elapsed-time unit.
See the [accounting distinction](execution-and-resource-authorization.md#accounting-versus-resource-protection).

### Resource authorization

Resource authorization determines which authenticated authority can fund an operation under the applicable accounting rules.

**Preferred usage.** Use this term for funding authority, not CPU scheduling or physical resource protection.
See [Execution and Resource Authorization](execution-and-resource-authorization.md#accounting-versus-resource-protection).

### Cost accounting

Cost accounting records charges and settlement under the applicable accounting rules.

**Preferred usage.** State the accounting authority and cost units when comparing accounting models.
Distinguish economic bounds from CPU-time, memory, and elapsed-time bounds.
See the [existing contract and recorded proposal](execution-and-resource-authorization.md#accounting-versus-resource-protection).
### Build identity

A build identity is the source identifier that the node binary stores and reports in its version output.
The build identity comes from an explicit build input, Git, or the fallback value `unknown`.

**Preferred usage.** Use this term for the value of `F1R3NODE_BUILD_ID`.
Keep the build identity separate from the package version and image tag.

### Deploy parameter

A deploy parameter is a named, typed Rholang value included in the signed deploy data.
Rholang code accesses the value through `rho:deploy:param:<name>`.

**Preferred usage.** Use this term for values in `DeployData.parameters`.

### Soak harness

The soak harness is the driver, profile adapters, collectors, and classifier that run [soak profiles](#soak-profile) against a [soak candidate](#soak-candidate) and retain evidence.

**Preferred usage.** Use this term for the harness implementation and its evidence pipeline. The driver is `scripts/run-merge-recovery-soak.sh`. *Distinguish from* the node under test, which the harness observes and never proves. *Avoid*: soak driver for the whole harness, because the driver is one component.

### Control checkout

The control checkout contains the trusted workflow, soak driver, host controls, and their verification records.
Its revision can differ from the soak candidate revision.

**Preferred usage.** Use this term for the ci-control checkout that supplies soak execution code.

### Cleanup admission

Cleanup admission checks current cleanup evidence and signed maintainer acceptance before a scheduled soak or segment starts.

**Preferred usage.** Use this term for the focused CLAIM-SOAK-CLEANUP-001 gate.
The gate reports other claim gaps separately.

### Runtime lockfile

A runtime lockfile records the immutable revision and source hashes of the shared CbC tool dependency.
The launcher uses those hashes to validate the external runtime before execution.

### Soak candidate

A soak candidate is the pinned node build that a soak run observes. Its identity is the node revision, binary digest, image digest, and configuration digest in the run manifest.

**Preferred usage.** Use this term, or candidate node, in harness contracts and profile claims. *Distinguish from* [Release candidate](#release-candidate): a soak candidate can be an open pull-request head, which satisfies neither a release gate nor the post-merge gate. *Avoid*: bare candidate where the release sense is possible.

### Soak profile

A soak profile specifies workload inputs, requested faults, required observations, expected outcomes, and evidence rules for a [soak candidate](#soak-candidate).

**Preferred usage.** Use this term for the [Casper harness contracts](casper/design/soak-interface-contract.md). Distinguish profile verification from node correctness and observed product outcomes.

### Fault acknowledgment

A fault acknowledgment records the observed application of a requested fault to an identified node or process incarnation.

**Preferred usage.** Use this term only with supporting observation evidence. A requested fault or successful control-command return is not sufficient acknowledgment. *Distinguish from* [Receipt](#receipt): a fault acknowledgment is the receipt class for requested faults.

### Receipt

A receipt is a retained raw artifact that proves the harness observed one requested event on an identified node or process incarnation. Examples are delivery, cut-point, restart, and path-engagement receipts.

**Preferred usage.** Use this term with the event it proves, such as delivery receipt. A command return code is not a receipt. *Distinguish from* [Fault acknowledgment](#fault-acknowledgment), which is the receipt class for requested faults. *Avoid*: log line, because a receipt must carry identity, producer sequence, and a digest.

### Negative control

A negative control is a model configuration or driver fixture that enables one [defect knob](#defect-knob). It must fail with its one named property violation and a retained trace.

**Preferred usage.** Use this term for expected-violation checks that a separate registry lists apart from the clean configuration. Unexpected success, timeout, and tool error are failures of the control. *Distinguish from* [Violation](casper/GLOSSARY.md#violation): a violation is the TLC outcome, and a negative control is the check that requires it. *Avoid*: unsafe configuration in prose, because `_unsafe` is a machine suffix.

### Defect knob

A defect knob is a named model constant or fixture switch that enables one specified defect in an otherwise correct model or driver. Each knob names the one property it must break.

**Preferred usage.** Use this term for the switch a [negative control](#negative-control) turns on. *Distinguish from* a model bound, which sizes the state space and introduces no defect. *Avoid*: flag without qualification.

### Scenario verdict

A scenario verdict is the classifier result for one profile scenario: `passed`, `product_failure`, `incomplete`, `blocked`, or `invalid_input`. A product failure survives later cancellation, resource termination, and missing observations.

**Preferred usage.** Use this term for per-scenario classification in the [interface contract](casper/design/soak-interface-contract.md). *Distinguish from* harness verification, which grades the harness evidence, and from termination, which records why a run stopped. *Avoid*: pass or fail without the scenario qualifier, because a run verdict aggregates scenario verdicts.

### Refutation

Refutation is the claim evidence tier that seeks counterexamples with bounded model checking, [negative controls](#negative-control), and executable fixtures. A passing refutation slice shows bounded safety and never discharges an unbounded claim.

**Preferred usage.** Use this term for the `refutation` field of a [claim](#claim) specification. *Distinguish from* [Construction](#construction), the proof tier, which the harness claims mark not applicable. *Distinguish from* [Verification tier](casper/GLOSSARY.md#verification-tier), which is a CI budget class. *Avoid*: verification without a tier qualifier.

### Claim

A claim is a stated correctness property with its evidence tiers, artifact inventory, and phase. Its specification records the status, the tier results, and the accepted source digests.

**Preferred usage.** Use this term for a specification under `docs/claims/`. *Distinguish from* [Scenario verdict](#scenario-verdict): a claim covers a property, and a verdict grades one scenario run. *Avoid*: requirement, because a claim carries evidence obligations and a status.

### Construction

Construction is the claim evidence tier that proves correctness from the structure of the implementation. The Casper soak harness claims record this tier as not applicable.

**Preferred usage.** Use this term for the `construction` field of a [claim](#claim) specification. *Distinguish from* [Correct by Construction](#correct-by-construction), which names the whole process rather than one tier. *Avoid*: proof without a tier qualifier.

### Binding

Binding is the claim evidence tier that connects a formal property to the executable path that realizes it. A binding review maps each property to its fixture and states the bounds.

**Preferred usage.** Use this term for the `binding` field of a [claim](#claim) specification. *Distinguish from* [Refutation](#refutation): refutation searches for counterexamples, and binding connects a checked property to code. *Avoid*: mapping without qualification.

### Binding acceptance

Binding acceptance is the recorded human decision that a binding review holds for named source bytes. A later change to an accepted artifact returns the claim to pending.

**Preferred usage.** Use this term for the decision that an acceptance record names, with its date and scope. *Distinguish from* [Refutation](#refutation): a passing model result is evidence, not acceptance. *Avoid*: approval without the binding qualifier.

### Discharge

A discharge is the claim status that records accepted evidence for one stated scope and phase. A discharged claim names its bounds and does not extend past them.

**Preferred usage.** Use this term for the `status` value of a [claim](#claim) and its [ledger records](#ledger-record). *Distinguish from* a passing test, which supplies evidence without changing claim status. *Avoid*: proved, because a bounded discharge is not an unbounded proof.

### Ledger record

A ledger record is the per-artifact CbC evidence entry that pins one file by SHA-256 to its claim and accepted evidence. Canonical Casper records live under `docs/casper/cbc-evidence/`.

**Preferred usage.** Use this term for a record file and its embedded JSON block. *Distinguish from* the [decision ledger](casper/design/decision-ledger/README.md), which records ratified design decisions. *Avoid*: evidence file, because a record pins an artifact and carries a status.

### Evidence package

An evidence package is the retained run output that a [ledger record](#ledger-record) cites. It keeps the report, the validation result, and the digest lists in the repository.

**Preferred usage.** Use this term for a directory under `docs/casper/cbc-evidence/runs/`. *Distinguish from* [Release evidence](#release-evidence): one binds a claim, and the other binds gate results to one source SHA. *Avoid*: run artifacts.

### Controlled transcript

A controlled transcript is a synthetic record set that a profile generates and classifies without a running node. It establishes harness behavior and never establishes node behavior.

**Preferred usage.** Use this term for a profile in the `controlled-transcript-implemented` state. *Distinguish from* [Receipt](#receipt), which proves an observed event on an identified node incarnation. *Avoid*: simulation.

### Release candidate

A release candidate is one immutable source commit with its tested artifacts and [release evidence](#release-evidence). Standard release gates evaluate this identity.

**Preferred usage.** Use this term for the source, artifact, and evidence set. *Distinguish from* [Canary release](#canary-release): candidate identity versus candidate publication. *Distinguish from* [Soak candidate](#soak-candidate): release identity under release gates versus any pinned build that a soak run observes.

### Canary release

A canary release is the prerelease publication of a [release candidate](#release-candidate). Its Git tag, binaries, and versioned image tags are immutable.

**Preferred usage.** Use this term for the published prerelease. *Distinguish from* a mutable channel alias and a [stable release](#stable-release).

### Stable release

A stable release is a [release candidate](#release-candidate) that passed all mandatory gates. It uses a final Semantic Versioning tag.

**Preferred usage.** Use this term only after successful artifact promotion. *Distinguish from* [Canary release](#canary-release): final publication versus prerelease publication.

### Release evidence

Release evidence is the machine-readable record that binds gate results and artifact digests to one source SHA.

**Preferred usage.** Use this term for commit-specific release records. *Distinguish from* a dashboard latest verdict, which does not identify one candidate.

### Artifact promotion

Artifact promotion copies verified candidate bytes and image digests to stable release names. Artifact promotion does not rebuild the source.

**Preferred usage.** Use this term for canary-to-stable publication. *Avoid*: release build, when automation reuses candidate artifacts.

### Deployment Train

A Deployment Train is an independent release path that starts from a reviewed pull-request head SHA. A reviewed manifest controls each train.

**Preferred usage.** Use this term for the complete independent release path. *Distinguish from* a CI job, workflow run, or branch.

### 60h stability soak

The 60h stability soak is the fixed 60-hour pre-promotion soak of one release candidate on a multi-validator shard. A passing run is a mandatory gate for [stable release](#stable-release) promotion.

**Preferred usage.** Use this term for the pre-promotion release gate. *Avoid*: weekend soak. Machine identifiers keep the legacy values `weekend` and `weekend-60h` until a separate identifier migration. *Distinguish from* the [Dev integration soak](#dev-integration-soak): release gate versus integration monitoring.

### Dev integration soak

The dev integration soak is the scheduled variable-length soak of the `dev` integration branch. It publishes regression data and does not gate a release.

**Preferred usage.** Use this term for the scheduled integration-branch soak. *Avoid*: daily soak. The machine series key keeps the legacy value `daily` until a separate identifier migration. *Distinguish from* the [60h stability soak](#60h-stability-soak): integration monitoring versus a release gate.

### Committed outcome

A committed outcome is an iteration control result that the soak driver records through `.soak-state` replacement. The record contains the iteration counter, failure counter, and iteration state.

This term does not establish power-loss durability, artifact upload, or a committed blockchain transaction.

### Test net

The test net is the continuously running network of shards that hosts [Shard soak-ins](#shard-soak-in) and serves select partners and customers. Its shards run stable releases; nodes that complete a soak-in period hold the [Anchor](#anchor) role. Unlike the per-iteration soak shards, the test net does not restart between runs.

**Preferred usage.** Use this term for the standing shard network. *Avoid*: long-running quorum of shards, standing quorum, and continuously running shard quorum. *Distinguish from* the casper test-network fixture, which is an in-process test helper, not infrastructure.

### Shard soak-in

A Shard soak-in is the post-promotion period in which a weekly [stable release](#stable-release) runs in the [test net](#test-net). The Shard soak-in measures node behavior with the current test net members, catches compatibility issues, and confirms that the new nodes stay up. Enrollment is scheduled for each stable release tag. The trigger is a stable release publication, which has passed the [60h stability soak](#60h-stability-soak) gate.

**Preferred usage.** Use this term for post-promotion test net trials. *Avoid*: Soak-in, without the Shard qualifier, in new prose. *Distinguish from* the [60h stability soak](#60h-stability-soak), which is a pre-promotion release gate on one candidate.

### Soak-in

Deprecated name for the [Shard soak-in](#shard-soak-in).

### Anchor

An Anchor is a node that completed its [Shard soak-in](#shard-soak-in) period and holds full membership in the [test net](#test-net).

**Preferred usage.** Use this term only after a completed Shard soak-in. *Distinguish from* a soaking node, which runs inside or adjacent to the test net without the Anchor role.

### Peak node RSS

Peak node resident set size (RSS) is the maximum combined memory use of all
shard nodes at one sampling time. The passive series reports the largest
iteration value in megabytes. The active series reports the median of
successful benchmark-segment peaks.

**Preferred usage.** Use this term for concurrent shard-node memory use.
*Distinguish from* [Peak node CPU](#peak-node-cpu): memory use versus processor
use. *Avoid*: host memory and separate per-node memory peaks.

### Peak node CPU

Peak node central processing unit (CPU) use is the maximum combined processor
use of all shard nodes at one sampling time. One hundred percent equals one
fully used processor core. Thus, multiple active cores can produce a value
above 100 percent. Each soak run reports the largest iteration value.

**Preferred usage.** Use this term for concurrent shard-node processor use.
*Distinguish from* [Peak node RSS](#peak-node-rss): processor use versus memory
use. *Avoid*: a single-node peak or a host-wide CPU peak.

### Finalization latency p95

Finalization latency p95 is the per-run median of 95th-percentile latency
values. The passive series uses `f1r3fly.propose.timing` `total_ms`
proposal-processing samples. The active series uses submit-to-finalize samples
from each controlled-load segment.

**Preferred usage.** Specify the passive series or the active series.
*Distinguish from* the other series because the two series use different
measurement boundaries. *Avoid*: using the two p95 metrics as synonyms.

### Too-far-ahead errors

Too-far-ahead errors are logged proposal rejections that occur when a proposal
is too far ahead of the last finalized block. Each soak run reports the sum of
these log events across its iterations.

**Preferred usage.** Use this term for the proposal-rejection count.
*Distinguish from* [Finalization latency p95](#finalization-latency-p95):
rejection count versus processing duration. *Avoid*: all proposal errors.

### LFB convergence spread

Last finalized block (LFB) convergence spread is the difference between the
largest and smallest LFB numbers across shard nodes in one sample. The
dashboard reports p95 and maximum run aggregates in blocks.

**Preferred usage.** Use this term to describe shard agreement on finalized
state. *Distinguish from* finalization distance from the block graph tip.
*Avoid*: block height and finalization latency.

### Correct by Construction

Correct by Construction (CbC) is the development process that connects a correctness claim to implementation behavior, formal verification, and retained evidence.

**Preferred usage.** Use CbC for this verification process. *Distinguish from* CBC Casper, which names the consensus protocol. *Distinguish from* [Construction](#construction), which names one evidence tier inside this process.

### Work bound

A work bound limits counted operations as a function of input size and explicit operating assumptions. A work bound does not directly establish elapsed time.

**Preferred usage.** Name the counted operation, input dimensions, and assumptions. Distinguish a work bound from a finalization deadline.

### Disk hygiene

Disk hygiene removes eligible inactive files and caches between soak iterations. Disk hygiene must preserve active node state and required evidence.

**Preferred usage.** Use this term for preventive cleanup. Distinguish disk hygiene from emergency writer termination by the disk guardian.

### Byte budget

A byte budget limits logical file bytes. The node file sink has separate budgets for each log file and its log directory.

The directory budget includes active logs, rotated logs, and unrelated regular files. It excludes filesystem metadata, allocation overhead, and externally held deleted files.

**Preferred usage.** State whether the budget applies to one file or the directory. Do not equate a byte budget with free-space admission.

### Managed log

A managed log uses the reserved `node.log` name or a supported node rotation suffix. The file sink can remove managed logs during retention.

**Preferred usage.** Distinguish managed logs from unrelated files, which the file sink counts but does not remove.

### Disk admission

Disk admission decides whether a soak iteration can start from the latest free-space sample. With protection enabled, the post-hygiene sample must reach floor plus band.

**Preferred usage.** Use this term for the iteration-boundary decision. Distinguish it from mid-iteration protection and full-duration disk safety.

### Disk probe

A disk probe reads free space for the soak output filesystem. A missing sample does not establish available space.

**Preferred usage.** Use this term for the measurement operation, not the admission decision or a disk guardian.

### Disk guardian

The disk guardian monitors free disk during a soak iteration. The disk guardian triggers protection when the configured disk conditions require a stop.

**Preferred usage.** Use this term for the concurrent protection process. A guardian event does not establish that every writer stopped or that the runner survived.

### Verification tier

This term moved to the [Casper glossary](casper/GLOSSARY.md#verification-tier).

### Implementation tier

This term moved to the [Casper glossary](casper/GLOSSARY.md#implementation-tier).

### Model

This term moved to the [Casper glossary](casper/GLOSSARY.md#model).

### Configuration

This term moved to the [Casper glossary](casper/GLOSSARY.md#configuration).

### Cap timeout

This term moved to the [Casper glossary](casper/GLOSSARY.md#cap-timeout).

### Violation

This term moved to the [Casper glossary](casper/GLOSSARY.md#violation).

### Safety configuration

This term moved to the [Casper glossary](casper/GLOSSARY.md#safety-configuration).

### Liveness configuration

This term moved to the [Casper glossary](casper/GLOSSARY.md#liveness-configuration).

### Equivocation

This term moved to the [Casper glossary](casper/GLOSSARY.md#equivocation).

### Equivocation detector

This term moved to the [Casper glossary](casper/GLOSSARY.md#equivocation-detector).

### Slash closure

This term moved to the [Casper glossary](casper/GLOSSARY.md#slash-closure).

### Neglect graph

This term moved to the [Casper glossary](casper/GLOSSARY.md#neglect-graph).

### Block proposal

This term moved to the [Casper glossary](casper/GLOSSARY.md#block-proposal).

### Block creator

This term moved to the [Casper glossary](casper/GLOSSARY.md#block-creator).

### Deploy admission

This term moved to the [Casper glossary](casper/GLOSSARY.md#deploy-admission).

### Block validation

This term moved to the [Casper glossary](casper/GLOSSARY.md#block-validation).

### Consensus snapshot

This term moved to the [Casper glossary](casper/GLOSSARY.md#consensus-snapshot).

### Test node

This term moved to the [Casper glossary](casper/GLOSSARY.md#test-node).

### Rejected deploy buffer

This term moved to the [Casper glossary](casper/GLOSSARY.md#rejected-deploy-buffer).

### Merge scope

This term moved to the [Casper glossary](casper/GLOSSARY.md#merge-scope).

### Content ordering

This term moved to the [Casper glossary](casper/GLOSSARY.md#content-ordering).

### Prior-rejection count

This term moved to the [Casper glossary](casper/GLOSSARY.md#prior-rejection-count).

### Loss-aware adjudication

This term moved to the [Casper glossary](casper/GLOSSARY.md#loss-aware-adjudication).

### Kept rejection record

This term moved to the [Casper glossary](casper/GLOSSARY.md#kept-rejection-record).

### Carrier

This term moved to the [Casper glossary](casper/GLOSSARY.md#carrier).

### Retry gate

This term moved to the [Casper glossary](casper/GLOSSARY.md#retry-gate).

### Main-parent base bias

This term moved to the [Casper glossary](casper/GLOSSARY.md#main-parent-base-bias).

### Remedy ladder

This term moved to the [Casper glossary](casper/GLOSSARY.md#remedy-ladder).

### Merged-frontier retry packaging

This term moved to the [Casper glossary](casper/GLOSSARY.md#merged-frontier-retry-packaging).

### Content ordering

Content ordering is the deterministic comparison of conflicting deploy chains
by content alone: total cost, then maximum single-deploy cost, then
lexicographic signature. The content of a deploy never changes, so content
ordering alone produces the same loser in every merge.

**Preferred usage.** Use for the content-deterministic comparison inside
conflict adjudication.
*Distinguish from* [Loss-aware adjudication](#loss-aware-adjudication):
content ordering is the tie-break that loss-aware adjudication subordinates.
*Avoid*: "cost ordering", because cost is only the first comparison key.

### Prior-rejection count

The prior-rejection count is the number of
[kept rejection records](#kept-rejection-record) for a deploy signature that a
merge can see in its view: the [merge scope](#merge-scope) plus the
base-lineage window. The count is on-chain data, so every validator derives
the same value for the same merge.

**Preferred usage.** Use for the consensus-visible priority input to
[loss-aware adjudication](#loss-aware-adjudication).
*Distinguish from* the lifecycle `rejection_count`, which is a node-local
observability value that includes duplicate records.
*Avoid*: "loss count" without qualification.

### Loss-aware adjudication

Loss-aware adjudication is the conflict-adjudication policy that ranks a
higher [prior-rejection count](#prior-rejection-count) above
[content ordering](#content-ordering). Every loss raises the priority of the
loser, so starvation stays bounded. The policy applies at all three
adjudication sites (issue #294, phase 1).

**Preferred usage.** Use for the phase-1 remediation policy of issue #294.
*Distinguish from* [Content ordering](#content-ordering): the fallback that
decides when prior-rejection counts are equal.
*Avoid*: "retry priority", which suggests a
[deploy admission](#deploy-admission) ordering change that did not occur.

### Kept rejection record

A kept rejection record is a rejection record without the duplicate flag. It
disputes a standing win of its deploy signature. It is the only record class
that counts toward the [prior-rejection count](#prior-rejection-count) and
that drives the retry disposition.

**Preferred usage.** Use when record provenance matters, such as priority
counting or [retry gate](#retry-gate) disposition.
*Distinguish from* a duplicate-flagged record, which testifies that the
effect of the signature is already present and disputes nothing.
*Avoid*: "valid record", because duplicate records are also valid consensus
content.

### Carrier

The carrier is the block that carried the rejected deploy copy that a merge
adjudicated. Each rejection record names its carrier. Recovery custody is
owner-scoped: only the sender of the carrier buffers the retry of that copy.

**Preferred usage.** Use for the block a rejection record names.
*Distinguish from* the recording block, which is the merge block whose body
holds the rejection record.
*Avoid*: "source block" without qualification.

### Retry gate

The retry gate is the rule that makes a retry legal only after the latest
[kept rejection record](#kept-rejection-record) of the signature settles
inside the frozen floor closure. The gate is a pure function of the block, so
every validator computes the same verdict (`PrematureDeployRetry`).

**Preferred usage.** Use for the floor-paced legality rule on re-proposal.
*Distinguish from* [Deploy admission](#deploy-admission) ordering: the gate is
a lower bound on when a retry may appear, not a selection policy.
*Avoid*: "retry timer" and "cooldown", because the gate keys on floor
settlement, not on wall-clock time.

### Main-parent base bias

Main-parent base bias is the starvation facet in which a merge bases on a
main parent that already commits the effect of a contender. The chain of the
retried deploy is then stale against the base, and the merge rejects it
correctly. A proposer that always bases on the contender side therefore
starves the retry structurally.

**Preferred usage.** Use for the phase-2 facet of issue #294
(`docs/casper/CONSENSUS_PHILOSOPHY.md` Section 2).
*Distinguish from* the content-ordering facet, which
[loss-aware adjudication](#loss-aware-adjudication) removed.
*Avoid*: "merge bias" without qualification.

### Remedy ladder

The remedy ladder is the ordered set of remedies for
[main-parent base bias](#main-parent-base-bias) in
`docs/casper/CONSENSUS_PHILOSOPHY.md` Section 5. The ladder orders options by
guarantee strength and risk, and escalation follows evidence (Principle P5).

**Preferred usage.** Use for the documented option set and its escalation
policy.
*Distinguish from* the decision record, which tracks what shipped and what
stays pending.
*Avoid*: "options list".

### Merged-frontier retry packaging

Merged-frontier retry packaging is [remedy ladder](#remedy-ladder) option B1:
the owner packages a gated retry only when its own tip already merges every
same-key contender the owner can see. The retry then executes fresh on top of
the settled contention instead of racing as a sibling. **Status: proposed** —
the phase-2 decision on issue #294 is pending, tracked as TDD plan behavior
B6.

**Preferred usage.** Use for ladder option B1, and state the proposal status
until the decision lands.
*Distinguish from* the [retry gate](#retry-gate): the gate is a consensus
legality rule; this packaging policy is node-local discretion on top of it.
*Avoid*: "retry deferral" without qualification.

### Value stream

A value stream is the end-to-end sequence of activities that delivers a discrete unit of value. Each user story names its value stream, and an epic inherits it through the story.

**Preferred usage.** Use this term for the `**Value Stream:**` line of a story in `docs/UserStories.md`. The [task tracking guide](task-tracking.md#value-streams) lists the current value streams. *Distinguish from* an epic, which is the implementation scope for one story. *Avoid*: workstream or track for this concept.

### Task claim

A task claim records who works on a task in `docs/ToDos.md`. It sets the `claimed_by` and `claimed_at` fields of the task.

**Preferred usage.** Use task claim, or claim a task, for this coordination record. *Distinguish from* [Claim](#claim), which is a correctness property under `docs/claims/`. *Avoid*: bare claim where the CbC sense is possible.

### Replication medium

A replication medium is the state machine replication (SMR) mechanism of a
shard. It orders commits, decides conflicts, finalizes commits, and keeps the
[membership view](#membership-view). The `ReplicationMedium` trait in the
[replication boundary design](designs/replication-boundary.md) is its
interface.

**Preferred usage.** Use "replication medium" or "medium" for the mechanism
behind the boundary. The four planned media are CBC Casper, the
[RGB peer clique](peer-clique/GLOSSARY.md), [Casanova](casanova/GLOSSARY.md),
and [Cordial Miners](cordial-miners/GLOSSARY.md).
*Distinguish from* the execution machine (Rholang and RSpace++), which every
medium shares.
*Avoid*: "consensus engine" for the boundary, because the RGB peer clique and
anchoring are not only consensus.

### Mechanism identifier

A mechanism identifier names the replication medium of a shard. It is the
`consensus.protocol` value and the `ProtocolDescriptor.id`: `cbc-casper`,
`cordial-miners`, `peer-clique`, `casanova`, or `stub` for tests.

**Preferred usage.** Use in configuration and in the
[shard replication binding](#shard-replication-binding). Configuration and
code say "protocol" for the same value.

### Consensus runtime

The consensus runtime is the lifecycle layer between the node process host
and one [consensus adapter](#consensus-adapter). It admits commands through
bounded queues, applies command deadlines, reports readiness, supervises
tasks, and runs drain and cleanup at shutdown. The `consensus/runtime` crate
of PR #651 implements it.

**Preferred usage.** Use for lifecycle and supervision.
*Distinguish from* the [replication medium](#replication-medium), which
states order, finality, and membership.

### Consensus adapter

A consensus adapter is the per-protocol component that the
[consensus runtime](#consensus-runtime) runs. It owns native startup,
recovery, workers, storage checks, and protocol API routes. It supplies the
`ReplicationMedium` contract to the node services.

**Preferred usage.** Use "CBC Casper adapter" or "Cordial Miners adapter"
for a concrete adapter.

### Shard replication binding

The shard replication binding is the mechanism identifier that a shard
records in the manifest of its data directory when it starts. The binding never changes for the life of the shard.
A node refuses to start a shard when its configured mechanism differs from
the binding.

**Preferred usage.** Use for the fixed mechanism of a shard.
*Avoid*: "consensus switching" for a running shard. Switching does not exist.
The RGB term "shard consensus selection" means the choice at shard start.

### Commit

A commit is the unit that a replication medium orders and finalizes. It has a
pre-state, a set of deploys, a post-state, and evidence that only its medium
can check. A CBC Casper block, a peer-clique per-transaction commit, a
Casanova block, and a Cordial Miners block are commits.

**Preferred usage.** Use "commit" at the boundary and the medium term inside
one medium.
*Distinguish from* a Git commit. Write "Git commit" when both appear.

### Finality event

A finality event states that a commit is irrevocable under the fault
assumptions of its medium. It carries the post-state hash and the mechanism
evidence. Examples of evidence are a clique oracle result, a quorum
certificate, an FTM-observed set, and a final leader block.

**Preferred usage.** Use at the boundary.
*Distinguish from* an [anchor port](#anchor-port) result. An anchor
commitment always follows a finality event.

### Mechanism evidence

Mechanism evidence is the opaque data that proves the order or the finality
of a commit. Only the medium that produced it decodes it. Justifications and
bonds, quorum certificates, FTM-observed sets, and blocklace positions are
mechanism evidence.

**Preferred usage.** Use when node code passes medium data without reading
it.

### Execution port

The execution port is the only path from a replication medium to Rholang and
RSpace++. It plays deploys, replays commits, and merges parent post-states for
media with a DAG.

**Preferred usage.** Use for the medium-to-execution interface.
*Distinguish from* the replication medium, which never executes deploys
itself.

### Anchor port

The anchor port publishes an anchor commitment for a finality event to Bitcoin
layer 1 or to a Lightning channel, and reports its status. Every medium can
use it. The RGB peer clique requires it.

**Preferred usage.** Use for the anchoring interface.
*Distinguish from* [Anchor](#anchor), which is a test-net node role.

### Membership view

The membership view is the set of members of a shard that a replication
medium reports at one epoch. It has the members, optional weights, a fault
bound, and an optional [coalition structure](#coalition-structure).

**Preferred usage.** Use for the `MembershipView` type and its contents.
*Avoid*: direct references to bonds or active validators in node code. Those
are CBC Casper terms.

### Coalition structure

A coalition structure states which sets of members of a shard can act
together. Formally, it is a
[semitopology](semitopology/GLOSSARY.md#semitopology) on the members of the
[membership view](#membership-view). Each medium derives it from its own rule.

**Preferred usage.** Use for the `CoalitionStructure` type that section 16
of the [replication boundary design](designs/replication-boundary.md)
proposes. The type uses the
[witness function](semitopology/GLOSSARY.md#witness-function) form.
*Distinguish from* the fault bound `f`, which is one number and cannot state
an engaged subset or stake weights.

### Actionable coalition

An actionable coalition is a set of members that can decide together under
the rule of its medium. It is an open set of the
[coalition structure](#coalition-structure).

**Preferred usage.** Use at the boundary for the medium-neutral concept.
Inside one medium, use the medium term: a CBC clique above the threshold, a
quorum certificate signer set, an FTM-observed set, or a supermajority.
*Avoid*: "quorum" at the boundary. See the
[semitopology glossary](semitopology/GLOSSARY.md#actionable-coalition).

### Intertwined coalition structure

A coalition structure is intertwined when any two of its nonempty actionable
coalitions intersect. Then the whole member set is a
[topen](semitopology/GLOSSARY.md#topen), and continuous decisions agree.

**Preferred usage.** Use for the agreement condition that a medium must keep
inside one shard.
*Distinguish from* Byzantine fault tolerance. Intersection is necessary for
safety, but a medium must also show that intersections contain a correct
member. Semitopology does not model Byzantine faults.

### Consensus neutrality

Consensus neutrality is the property that node services, the APIs, the
transport, and Rholang execution work with any
[replication medium](#replication-medium). Only the medium decides order,
conflicts, finality, and membership. The
[replication boundary design](designs/replication-boundary.md) states the
boundary, and the
[consensus-neutral note](artifacts/f1r3fly-consensus-neutral-sm.md) states
the claim behind it.

**Preferred usage.** Use "consensus-neutral" for a node service or a
document that names no medium.
*Distinguish from* runtime switching. A neutral node binds one medium for
the life of a shard.
*Avoid*: "consensus-agnostic" for the same property.

### Shard parameter

A shard parameter is a value that all validators of one shard must apply in
the same way. Examples are the deploy lifespan, the minimum phlo price, and
the CBC fault-tolerance threshold.

**Preferred usage.** Use for the value. Name the
[parameter class](#parameter-class) when the change rules matter.
*Distinguish from* a node-local setting, which each operator can set.
*Avoid*: "config value" for a value that the chain holds.

### Validation-critical setting

A validation-critical setting is a shard parameter or a configuration
setting that a validity rule, the finality decision, or a system contract
reads. Two validators with different values can reach different verdicts
for one message. The
[governance design](designs/shard-parameter-governance.md) section 5 holds
the register.

**Preferred usage.** Use for every row of the register, whatever its
source.
*Distinguish from* a proposer setting, which changes what a validator
proposes but not how it judges a message.

### Parameter class

A parameter class tells where a validation-critical setting comes from and
how it can change. The four classes are:

- **Bound.** Part of the identity of the shard. It never changes.
- **Governed.** An on-chain value that every node adopts. A
  [parameter change](#parameter-change) replaces it.
- **Aligned.** A node-local value that a validity rule reads. Every operator
  must set the same value.
- **Node-local.** Local policy that no validity rule reads.

**Preferred usage.** Use the class names in lowercase in prose: "a governed
parameter".
*Avoid*: "genesis-locked" for the governed class, because the goal is a
change without a new genesis.

### Parameter alignment

Parameter alignment is the property that all validators of a shard apply
the same value of each validation-critical setting at each point. An
aligned-class setting depends on operators for this property. A governed
setting gets it from the chain.

**Preferred usage.** Use for the property, and "alignment gap" for a
validity rule that reads a node-local value.

### Parameter change

A parameter change is an authorized replacement of the value of a governed
parameter on a running shard. It has a
[governance authorization](#governance-authorization) and an
[activation point](#activation-point).

**Preferred usage.** Use for one change of one or more governed values.
*Distinguish from* a protocol version change, which changes rules, and from
a new genesis, which makes a new shard.
*Avoid*: "upgrade" for a value change.

### Governance authorization

A governance authorization is the evidence that an
[actionable coalition](#actionable-coalition) of the shard approved one
parameter change. The evidence can be a set of signatures or one threshold
signature.

**Preferred usage.** Use for the evidence. Use
[multi-signature authorization](#multi-signature-authorization) for the
form with one signature for each signer.
*Distinguish from* a deploy signature, which identifies one deployer.

### Multi-signature authorization

A multi-signature authorization carries one signature for each approving
signer. A checker adds the weight of the valid signers and compares the sum
with the coalition rule. `MultiSigSystemVault.rho` uses the same pattern
with a fixed quorum of keys.

**Preferred usage.** Use "multi-signature" in prose and "multisig" only in
code names.
*Distinguish from* a threshold signature, which is one aggregated signature
for a quorum of signers.

### Off-chain governance

Off-chain governance is a change process in which validators agree outside
the shard and apply the change through a
[coordinated restart](#coordinated-restart). The chain holds no record of
the authorization.

**Preferred usage.** Use for agreement through meetings, message boards, or
operator procedure.
*Distinguish from* [on-chain governance](#on-chain-governance).

### On-chain governance

On-chain governance is a change process in which the shard checks the
governance authorization and applies the change. The node can check the
signatures before Rholang runs, or a contract can check them in Rholang.

**Preferred usage.** Name the checker: "on-chain governance with node
checks" or "on-chain governance with Rholang checks".
*Distinguish from* [off-chain governance](#off-chain-governance).

### Coordinated restart

In a coordinated restart, all validators stop at an agreed point. They
change their values or software, and then they start again from that point.

**Preferred usage.** Use for the off-chain procedure.
*Avoid*: "soft fork". A soft fork is a backward-compatible rule change that
old nodes still accept. A coordinated restart changes values that old nodes
reject.

### Activation point

An activation point is the position in the order of a shard at which a
parameter change starts to apply. A medium states it as a commit position,
for example a block height or a finalized commit plus a fixed delay.

**Preferred usage.** Use for the position, not for the time of the vote.
*Distinguish from* the authorizing commit, which can come earlier.

### Visibility rule

Under the visibility rule, a validator is accountable for a parameter change
only after the authorization is in the causal past of its message. A message is judged with the values that apply in its causal past.
A validator that has not seen the change is not slashed for the old value.

**Preferred usage.** Use when a slash, neglect, or validity verdict depends
on a governed value.
*Distinguish from* finality of the change. A validator can see a change
before it is final.

## Architecture Stack Mapping

- **Formal-verification stack** = Rocq mechanization (`formal/rocq/`), TLA+
  [models](#model) (`formal/tlaplus/`), and Sage adversarial models
  (`formal/sage/`); artifacts that prove or model-check consensus properties.
- **Consensus** = the `casper` crate: detection pipeline
  ([equivocation detector](#equivocation-detector)), slashing, block
  validation, finalization.
- **Execution** = the `rholang` interpreter and `rspace++` tuple-space
  storage; deploys run here.
- **Transport** = the `comm` crate: P2P networking, Kademlia discovery,
  TLS 1.3.
- **Node surface** = the `node` crate: gRPC external/internal APIs, HTTP
  REST, CLI, REPL.
- **Replication boundary** = the line between the neutral node services and
  the [replication medium](#replication-medium) of a shard. CBC Casper is the
  only medium today. The
  [replication boundary design](designs/replication-boundary.md) states the
  contract, and its section 17 places each
  [shard parameter](#shard-parameter) on one side.

Two orthogonal tier taxonomies overlay this stack and must never be
conflated: [implementation tiers](#implementation-tier)
(Production/Oracle/Harness — code artifacts in the consensus stack entry) and
[verification tiers](#verification-tier) (PR-gate/nightly/exhaustive — CI
budget classes in the formal-verification stack entry).

## Usage Notes

- Canonical terms are case-sensitive; the **Preferred usage** statement is
  the source of truth.
- When a recommendation in a design document or discovery file uses a term
  not listed here, either add the term (looping `/review-codebase`
  Checkpoints G4–G7) or rephrase using an existing term.
- Generic engineering words (component, service, boundary, layer, API,
  module) are not banned in user prose but should not appear in
  architectural recommendations when a canonical term is available.
- Mathematical symbols, acronyms, LTS labels, and theorem names resolve in
  [02-glossary-and-notation.md](casper/theory/slashing/design/02-glossary-and-notation.md)
  until the planned unification lands.

## Docker owner label

The **Docker owner label** associates a container with the driver instance that creates it through the workload Docker wrapper.
The label key is `io.f1r3fly.soak.owner`.

**Preferred usage:** Use this term for creation metadata that the shared Docker stop helper checks before selecting a container.
Do not use a name prefix or fixture label as a substitute.
The label is not authorization against an actor who can control Docker or forge metadata.

### Process identity

A **process identity** is a numeric process identifier paired with the start time that the proc filesystem reports for it.
A reused identifier carries a later start time, so a check against the recorded identity does not pass for a replacement process.
The soak driver and its fixtures use it in bash in place of a kernel process handle (`pidfd`), which bash cannot open.

**Preferred usage:** Use this term when the stop helper, the crash monitor, or a fixture signals a process or confirms that it is gone.
Do not treat a process name or numeric identifier alone as equivalent ownership evidence.
A signal after an identity check is a check-then-act, not a handle operation, and the driver records that limit.

### Crash monitor

A **crash monitor** is an independent process that waits for the soak driver to exit.
It requests an ownership-checked writer stop when the driver has no valid exit-handling acknowledgment.

**Preferred usage:** Use this term for the process-crash response, not the periodic host guardian.
An exit-handling acknowledgment does not confirm writer termination.

### Controller loss

**Controller loss** means that both the soak driver and crash monitor exit during active work.
Controller loss does not establish workload termination.

**Preferred usage:** Use this term for the combined failure tested by B44.
State which independent supervisor must survive when a containment design depends on that supervisor.

### Run domain

A **run domain** is the proposed, exclusively owned containment boundary for one soak run and its workload launch services.
The run domain includes native writers, Docker writers, and the services that can create those writers.

**Preferred usage:** Use this term for the complete containment boundary, not a process group or an ownership label.
A configured run domain does not establish confirmed termination.

### Run-domain record

A **run-domain record** is a root-owned file that names the unit, cgroup, and uid the trusted launcher placed the soak driver in.
The driver compares the record with its own kernel cgroup view and uid before it admits work.

**Preferred usage:** Use this term for the launcher-written placement record, not for an environment variable or a caller-supplied marker.
A matching record establishes placement, not exclusive run-domain ownership or confirmed termination.

### Creation fence

A **creation fence** prevents further workload execution after closure, including execution from requests accepted before closure.

**Preferred usage:** Identify the mechanism that enforces the creation fence.
A rejected client request, an empty process list, or a single kill operation does not establish a creation fence.

### Launch reservation

A **launch reservation** permanently consumes one campaign launch slot before the controller submits a launch request.

**Preferred usage:** Name the budget and store that enforce the launch reservation. A launch reservation does not establish approval, a successful launch, or completed cleanup.

### Reservation store

A **reservation store** retains campaign bindings and consumed launch slots across controller invocations.

**Preferred usage:** State whether the reservation store serves one local controller or all campaign controllers. Local filesystem records alone do not establish global launch accounting.

### Publication tuple

A **publication tuple** is the set of observed storage rows and runtime state references used to evaluate one publication sequence.
The tuple records database coverage, capture completeness, and writer context.

**Preferred usage:** Use this term for the Batch C observation contract.
A complete tuple does not establish atomic publication.

### Publication attempt

A **publication attempt** is one execution of a specified production publication path within one node incarnation.
An external request label does not establish a durable production identity for that attempt.

**Preferred usage:** Identify the writer path and the available production identity when this term appears in fault evidence.

### Reached receipt

A **reached receipt** records that execution reached a specified source boundary during one armed publication attempt.
The receipt identifies the request, node incarnation, source revision, boundary, and attempt.

**Preferred usage:** Use this term for boundary evidence that the external controller retains before process termination.
An arm acknowledgment is not a reached receipt.

## Reified RSpaces

The [campaign glossary](rspace/reified-rspaces/glossary.md) defines every term of Reified RSpaces.
The four entries below are the terms that other documents of the repository use.

### Reified RSpace

A **Reified RSpace** is a tuple space that a Rholang program creates with a factory and uses as a value.
Its state is ordinary consensus state in the one RSpace of the node, so checkpoints, replay and merges cover it.

**Preferred usage.** Use "space" inside the Reified documents and "Reified RSpace" elsewhere.
*Distinguish from* the RSpace of the node, which every program uses without Reified syntax.
See the [campaign glossary](rspace/reified-rspaces/glossary.md#reified-rspace).

### Space agent

A **space agent** serves the operations of one space.
A native space agent runs in the node, and a user agent is Rholang code that a program writes and uses as a space.

**Preferred usage.** Use this term for the party that decides how the sends and the receives of a space meet.
*Distinguish from* an agent of the Agents FIPS in general, which need not serve a space.
See the [campaign glossary](rspace/reified-rspaces/glossary.md#space-agent).

### Space family

A **space family** pairs one outer store with one inner collection, for example `hashmap:queue`.
The factory of the family has the URN `rho:space:` followed by the two names.

**Preferred usage.** Use this term for the kind of a native space, not for one space.
See the [campaign glossary](rspace/reified-rspaces/glossary.md#space-family).

### Qualifier

A **qualifier** sets the lifetime and the concurrency of a space: `"default"`, `"temp"` or `"seq"`.

**Preferred usage.** Use this term only for the first argument of a factory call.
*Distinguish from* the Seq rules, which apply only to a space with the qualifier `"seq"`.
See the [campaign glossary](rspace/reified-rspaces/glossary.md#qualifier).

## Maintenance

- Update this file before merging code or documentation that introduces a
  new domain term.
- Removing a term requires removing or rewriting every anchor that links to
  it; the `/review-codebase --glossary-only` audit flags unresolved anchors.
- Renaming a term: add the new entry, mark the old entry deprecated with a
  pointer to the new anchor, and migrate references over time.
