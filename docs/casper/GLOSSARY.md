# Casper Glossary

> This glossary is **load-bearing**: the Casper documentation, design
> records, and TDD plans cite its anchors directly. It holds the
> casper-domain canonical terms. It was split from the repository
> glossary so the vocabulary travels with the Casper consensus on
> extraction.

Repository-wide terms (release, soak, and metrics vocabulary) stay in
[docs/Glossary.md](../Glossary.md), and every moved term keeps a pointer
stub there at its original anchor. The slashing notation glossary stays
authoritative for mathematical notation in
[theory/slashing/design/02-glossary-and-notation.md](theory/slashing/design/02-glossary-and-notation.md)
(unification is tracked as BACKLOG-DOC-001).

Each entry pins one canonical name to a **Preferred usage** statement.
Run `/review-codebase --glossary-only` to audit anchor integrity.

## Canonical Terms

### Verification tier

A verification tier is the CI budget class a formal check runs under: the
**PR-gate tier** (fast checks on every push and pull request), the **nightly
tier** (the fast TLC configurations that gate the scheduled
`slashing-tests` run), and the **exhaustive tier** (opt-in via
`RUN_EXHAUSTIVE_TLA=1`, dispatch-only, holding the configurations whose state
spaces exceed the per-config cap). Tier membership is defined in
`scripts/ci/check-tla-invariants.sh` and documented in
`docs/casper/theory/slashing/design/14-test-plan.md` §14.6.

**Preferred usage.** Use when describing *where and when* a check runs and
what time budget it gets.
*Distinguish from* [Implementation tier](#implementation-tier): verification
tiers are CI budget classes; implementation tiers are code artifacts. A test
exercising all three implementation tiers can run in any verification tier.
*Avoid*: bare "tier" in new documents (ambiguous), "profile", "level".

### Implementation tier

An implementation tier is one of the three lock-step realizations of the
slashing pipeline defined in
`docs/casper/theory/slashing/design/14a-tier-architecture.md`: **Tier 1 Production**
(the shipping Rust code), **Tier 2 Oracle** (the executable reference model),
and **Tier 3 Harness** (the synthetic test driver). The triple-bisimilarity
test pattern applies each event to all three and asserts agreement.

**Preferred usage.** Use when describing which realization of the pipeline a
piece of code or a test touches; qualify with the number and name ("Tier 2
Oracle") on first use in a document.
*Distinguish from* [Verification tier](#verification-tier): saying "the
exhaustive tier" never refers to Production/Oracle/Harness.
*Avoid*: "layer", "stage".

### Model

A model is a TLA+ specification of a slashing component: the base `.tla`
module together with its `MC_*.tla` instantiation module under
`formal/tlaplus/slashing/`. The detector model family is
`MC_EquivocationDetector*`; `MC_EquivocationDetectorEager_3v` is the only
three-validator detector model.

**Preferred usage.** Use for the mathematical object TLC explores. Say
"detector model" for members of the `MC_EquivocationDetector*` family.
*Distinguish from* [Configuration](#configuration): one model may be checked
under several configurations (safety, liveness, pre-fix regression).
*Avoid*: "spec"/"specification" for TLA+ artifacts — those words are reserved
for `docs/casper/theory/slashing/slashing-specification.md`.

### Configuration

A configuration is an `MC_*.cfg` file instantiating a
[model](#model) for one TLC run: constant assignments plus the `INVARIANTS`
and/or `PROPERTIES` it checks. The configuration is the unit
`scripts/ci/check-tla-invariants.sh` iterates over, the unit
[verification-tier](#verification-tier) membership is assigned to, and the
unit the per-config cap applies to.

**Preferred usage.** Use when discussing what CI actually runs, times, or
moves between tiers.
*Distinguish from* [Model](#model): moving a configuration to the exhaustive
tier does not change the model it checks.
*Avoid*: "config file" for the pair of `.tla`+`.cfg` (that pair is the
model's instantiation; the configuration is specifically the `.cfg`).

### Cap timeout

A cap timeout is a [configuration](#configuration) exceeding
`TLC_PER_CONFIG_TIMEOUT` (default 45 minutes) of wall clock, killed by the
harness and reported distinctly from property failures. A cap timeout is a
**resource outcome, not a verdict**: it says nothing about whether the
checked property holds.

**Preferred usage.** Use for any red result caused by the wall-clock cap.
Load-bearing for EPIC-011: the exhaustive tier's red baseline is
timeout-red, and green comes from restructuring configurations to complete —
never from raising the cap without per-component attribution.
*Distinguish from* [Violation](#violation): only a violation indicts the
modeled algorithm; a cap timeout indicts the check's budget or structure.
*Avoid*: "failure" unqualified, "TLC error".

### Violation

A violation is a TLC counterexample: an invariant breach or temporal-property
failure accompanied by an error trace. A violation is the only red result
that indicts the modeled algorithm (or the model's faithfulness to it).

**Preferred usage.** Use only when TLC produced a trace. If the exhaustive
liveness passes ever complete and report one, EPIC-011's contingency applies:
stop and investigate the algorithm/model, do not tune the model until green.
*Distinguish from* [Cap timeout](#cap-timeout): both make CI red; they mean
different things and the CI script labels them differently.
*Avoid*: "bug" (a violation may instead reveal model infidelity).

### Safety configuration

A safety configuration is a [configuration](#configuration) checking
`INVARIANTS` only (e.g. `MC_EquivocationDetector_safety.cfg`). State-space
exploration without liveness-graph construction; completes in bounded time
proportional to distinct states.

**Preferred usage.** Use for the invariants-only half of a liveness/safety
split.
*Distinguish from* [Liveness configuration](#liveness-configuration): the
same model, the cheap half of the check.
*Avoid*: "invariant config", "fast config" (fast describes a tier, not a
property class).

### Liveness configuration

A liveness configuration is a [configuration](#configuration) checking
temporal `PROPERTIES`, which requires strongly-connected-component analysis
over the full behavior graph — the superlinear pass responsible for the
exhaustive tier's [cap timeouts](#cap-timeout). The existing
`MC_EquivocationDetector_liveness.cfg` demonstrates the pattern: split from
its combined configuration, it completes in seconds. The **liveness/safety
split** is the act of separating a combined configuration into a
[safety configuration](#safety-configuration) and a liveness configuration
with constants bounded to complete under the cap.

**Preferred usage.** Use for the temporal-properties half of a split, and
"liveness/safety split" for the restructuring pattern itself.
*Distinguish from* [Safety configuration](#safety-configuration): the
expensive half; bounding its constants must not reduce validator count below
the property's needs (three, for detector models).
*Avoid*: "temporal config".

### Equivocation

Equivocation is a validator signing two distinct blocks at the same sequence
number on one [recovery line](#recovery-line) (Definition 4.1 of the slashing
specification; taxonomy in
`02-glossary-and-notation.md` §2.6). The equivocation-class `InvalidBlock`
variants are `AdmissibleEquivocation`, `NeglectedEquivocation`, and
(post-fix) `IgnorableEquivocation`.

**Preferred usage.** Use for the offence itself.
*Distinguish from* [Equivocation detector](#equivocation-detector): the
offence versus the component that detects it.
*Avoid*: "double-signing" (Ethereum vocabulary; correct informally but not
canonical here).

### Equivocation detector

The equivocation detector is the detection-pipeline component that returns an
`InvalidBlock` verdict for a (validator, sequence) pair — the `detect(v, s)`
label in the slashing LTS, realized in Rust as `equivocation_verdict` and
modeled by the detector [model](#model) family.

**Preferred usage.** Use for the component; use "detector model" for its
TLA+ models. Detection of [equivocation](#equivocation) is inherently
multi-validator — which is why parking the only three-validator detector
model in the exhaustive tier left a coverage gap.
*Distinguish from* [Model](#model): the detector is code under verification;
a detector model is one artifact verifying it.
*Avoid*: "tracker" (the former storage-side record keeper, now removed. An
equivocation is stored as the invalid block that names its sibling).

### Slash closure

The slash closure is the reverse-reachability fixed point over the
[neglect graph](#neglect-graph): `Closure₀ = DirectOffenders`;
`Closureᵢ₊₁ = Closureᵢ ∪ {v : NeglectEdges(v) ∩ Closureᵢ ≠ ∅}`. Its
properties are the T-11/T-12 theorem family
(`02-glossary-and-notation.md` §2.7.1).

**Preferred usage.** Use for the fixed-point operator and its result set.
*Distinguish from* [Neglect graph](#neglect-graph): the closure is computed
over the graph; they are not interchangeable.
*Avoid*: "slash set" (ambiguous with the LTS `Sl` state component).

### Neglect graph

The neglect graph is the directed evidence graph with validators as vertices
and an edge `neglecter → offender` wherever the neglecter cited an invalid
offender block without an accompanying slash
(`docs/casper/theory/slashing/design/08-two-level-and-collusion.md` §08.2).

**Preferred usage.** Use for the evidence structure that
[slash closure](#slash-closure) traverses.
*Distinguish from* [Slash closure](#slash-closure): graph versus the
fixed point computed over it.
*Avoid*: "evidence graph" unqualified (the report action mutates which
edges are *active*; the neglect graph is the specific active-edge structure).

### Block

A block is a signed consensus artifact with parents, justifications, deploy results, and state commitments.
It is the CbC Casper form of a commit, the unit that a replication mechanism orders and finalizes.

**Preferred usage.** Use this term for the artifact that [block proposal](#block-proposal) constructs and [block validation](#block-validation) checks.
Distinguish a block from a CPU task, an execution attempt, and an application lifetime.
See [Execution and Resource Authorization](./execution-and-resource-authorization.md#units-of-work).

### Validator workload

A validator workload is the proposal, replay, validation, merge, and finalization work that one validator performs.

**Preferred usage.** Name the specific work when discussing concurrency or performance.
Do not use this term for an exclusive portion of execution assigned across validators.
See the [concurrency levels](./execution-and-resource-authorization.md#concurrency-levels).

### Block proposal

Block proposal is the end-to-end process of selecting parents and deploys,
executing them, assembling and signing a candidate block, and self-validating
it before publication. The process consumes a [consensus snapshot](#consensus-snapshot),
applies [deploy admission](#deploy-admission), and finishes with
[block validation](#block-validation).

**Preferred usage.** Use for the end-to-end process of selecting parents and
deploys, executing them, assembling a block, and self-validating it; use
[Block creator](#block-creator) for the Rust module implementing that process.
*Distinguish from* [Block creator](#block-creator): the proposal is the process;
the creator is the Rust module implementing it.
*Avoid*: "proposer pipeline" and "create-block flow".

### Block creator

The block creator is the Rust module centered in
`casper/src/rust/blocks/proposer/block_creator.rs` that implements
[block proposal](#block-proposal), including [deploy admission](#deploy-admission),
state computation, assembly, and packaging.

**Preferred usage.** Use for the Rust module that implements
[Block proposal](#block-proposal); use "block proposal" for the process and
"validator" for the protocol participant.
*Distinguish from* [Block proposal](#block-proposal): the creator is a module;
the proposal is the process hidden behind its interface.
*Avoid*: "proposer" when referring specifically to the Rust module.

### Deploy admission

Deploy admission is the deterministic decision process that applies
eligibility, recovery, ordering, count limits, and byte limits before user
deploys enter a [block proposal](#block-proposal). It includes selection from
the [rejected deploy buffer](#rejected-deploy-buffer) but excludes Rholang
execution.

**Preferred usage.** Use for deterministic eligibility, recovery, ordering,
count limits, and byte limits applied before user deploys enter a proposed
block; use "execution" for running admitted deploys in Rholang.
*Distinguish from* [Block proposal](#block-proposal): admission decides which
user deploys may enter; proposal also selects parents, executes deploys,
assembles, signs, and self-validates.
*Distinguish from execution*: admission selects deploys; execution runs the
selected deploys and computes state effects.
*Distinguish from* API pool intake: the `casper.deploy-admission` settings
limit the records and bytes that the deploy pool accepts from the API. They do
not limit the deploys that enter a block. See
[deploy admission design](../designs/deploy-admission.md).
*Avoid*: "deploy filtering" when recovery, ordering, or capacity policy is
also involved.

### Block validation

Block validation is the ordered classification of a received or self-created
block through structural, cryptographic, state-replay, equivocation, and
deploy checks. It consumes a [consensus snapshot](#consensus-snapshot) and
returns a valid, invalid, or exceptional outcome.

**Preferred usage.** Use for the ordered rules that classify a received or
self-created block; name the specific rule when discussing signature checks,
checkpoint replay, equivocation, or deploy constraints.
*Distinguish from* [Block proposal](#block-proposal): validation classifies a
block; proposal constructs one and invokes self-validation as its final step.
*Avoid*: "validation pipeline" when referring to one rule rather than the
whole ordered classification.

### Consensus snapshot

A consensus snapshot is the captured view of DAG metadata, selected parents,
justifications, deploy visibility, validator state, and shard configuration
used by [block proposal](#block-proposal) and [block validation](#block-validation).
It is treated as stable for the duration of either process.

**Preferred usage.** Use for the captured DAG and on-chain state consumed by
[Block proposal](#block-proposal) and [Block validation](#block-validation);
use "DAG" or "on-chain state" only for those constituent views.
*Distinguish from DAG*: the snapshot includes a DAG view plus parents,
justifications, deploy visibility, validator state, and configuration.
*Avoid*: "state" unqualified when the full captured view is intended.

### Test node

A test node is the in-process fixture that composes production-shaped Casper,
storage, runtime, and transport modules to drive integration scenarios. It
exercises [block proposal](#block-proposal) and [block validation](#block-validation)
without launching the production node runtime.

**Preferred usage.** Use for the in-process node fixture that drives Casper
integration scenarios; use "node" for the production runtime and "test
adapter" for a narrower dependency substitute.
*Distinguish from node/test adapter*: a test node composes production-shaped
modules into an in-process fixture; a test adapter substitutes one dependency
at a seam.
*Avoid*: "mock node" because the fixture contains substantial production
implementations.

### Rejected deploy buffer

The rejected deploy buffer is the persistent storage module holding
merge-rejected deploys that remain eligible for later
[deploy admission](#deploy-admission). Its contents survive beyond the block
whose [merge scope](#merge-scope) produced a rejection.

**Preferred usage.** Use for persistent storage of merge-rejected deploys that
may be admitted again; use "rejected deploys" for entries recorded in a block
body rather than the storage module.
*Distinguish from rejected deploys*: the buffer persists retryable work across
blocks; rejected deploys are block-body records of a particular merge result.
*Avoid*: "rejection cache" because persistence and retry eligibility are
load-bearing properties.

### Latest message

A latest message is the most recent block a bonded validator has produced,
as recorded in a view or in a block's frozen justifications. Fork choice
scores from the latest messages, and the
[merged-frontier retry packaging](#merged-frontier-retry-packaging) gate
tests whether one selected parent covers all valid latest messages.

**Preferred usage.** Use for the per-validator tip a view or a
justification set records.
*Distinguish from* a justification: a justification is the recorded
reference to a latest message inside a block.
*Avoid*: "tip" unqualified, because the DAG has many tips and only one
latest message per validator.

### Finalized floor

The finalized floor of a block is the finalized ancestor that the block's
own frozen justifications witness. Both floor sources are block-structural
facts, so every node derives the same floor for the same block. The floor
bounds the [merge scope](#merge-scope), anchors the
[merge base](#merge-base) fallback, supplies the validation committee,
and paces the [retry gate](#retry-gate). The normative rules live in
[finalized-floor-specification.md](./theory/finalized-floor/finalized-floor-specification.md).

**Preferred usage.** Use for the block-derived finalization bound that
consensus rules read.
*Distinguish from* [Last finalized block (LFB)](#last-finalized-block-lfb):
the floor is a pure function of the block; the LFB is a node-local
observation.
*Avoid*: "floor" unqualified in a document that also discusses numeric
floors or limits.

### Last finalized block (LFB)

The last finalized block is the highest block a node's finalization
oracle has finalized in its own view. The LFB is node-local: two healthy
nodes can briefly hold different LFBs. No consensus rule may read the
LFB, because a node-local input would fork the network.

**Preferred usage.** Use for the node's own finalization progress marker,
such as metrics, pruning, and API output.
*Distinguish from* [Finalized floor](#finalized-floor): the merge scope
and the validation committee read the block-derived floor, never the LFB.
*Avoid*: "finalized block" unqualified when the node-local marker is
intended.

### Lowest common ancestor (LCA)

The lowest common ancestor is the deepest block that is an ancestor of
every latest message in a fork-choice computation. Fork choice scores
stake weight from each latest message down to the LCA and then ranks
greedily downward from it. The many-input variant is LUCA (lowest
universal common ancestor). The fork-choice dossier holds the algorithm
and the T-LCA obligation
([fork-choice-glossary.md](./theory/fork-choice/fork-choice-glossary.md)).

**Preferred usage.** Use only for the fork-choice scoring base.
*Distinguish from* [Merge scope](#merge-scope): the merge scope is
bounded by the [finalized floor](#finalized-floor) of the block, never
by the LCA. The
protocol overview carried this confusion before the finalized-floor
migration.
*Avoid*: "common ancestor" without the lowest qualifier, and any use of
LCA to describe a merge bound.

### Merge base

The merge base is the state a multi-parent merge starts from. The base is
the main parent's post-state when that state holds the
[settled content](#settled-content) of the
[finalized floor](#finalized-floor). Otherwise the base falls back to the
floor's post-state (`compute_parents_post_state`). Validators recompute
the choice from the block's recorded justifications, so the base is
node-identical.

**Preferred usage.** Use for the starting state of a merge and its
deterministic fallback rule.
*Distinguish from* [Merge scope](#merge-scope): the base is one state;
the scope is the set of blocks whose effects merge onto it.
*Avoid*: "parent state" unqualified, because only the main parent can
supply the base.

### Merge scope

Merge scope is the bounded ancestry whose state effects participate in
multi-parent merging for a [consensus snapshot](#consensus-snapshot),
bounded by the [finalized floor](#finalized-floor) of the block:
`closure(parents) \ closure(floor)`. A merge can place eligible work in
the [rejected deploy buffer](#rejected-deploy-buffer)
when competing effects cannot all be retained.

**Preferred usage.** Use for the bounded ancestry whose state effects
participate in multi-parent merging; use "ancestor set" only for an
unconstrained graph traversal.
*Distinguish from ancestor set*: merge scope is bounded and semantically
selected for state merging; an ancestor set may be an unconstrained graph
traversal.
*Avoid*: "merge window" unless referring specifically to a numeric depth or
time parameter.

### Floor distance (Δ)

The floor distance is `Δ = num(maxParent) − num(floor)`: the height span
between the highest parent and the [finalized floor](#finalized-floor).
Δ is a pure function of the block's frozen justifications, so every node
computes the same value. When Δ exceeds `MAX_FLOOR_DISTANCE_BLOCKS`
(256), the merge fails with a deterministic error keyed on Δ alone: the
proposer parks the round, and a validator rejects the block (R-BACKSTOP).
The visible-scope size (`MAX_PARENT_MERGE_SCOPE_BLOCKS` = 512) is an
advisory metric and never gates admission, because branch width is not
node-deterministic.

**Preferred usage.** Use for the deterministic merge-span bound and its
backstop.
*Distinguish from* the scope-size metric: Δ gates, scope size only warns.
*Avoid*: "merge depth", and any phrasing that revives the removed lossy
single-parent fallback.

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
merge can see. The view contains the [merge scope](#merge-scope) and the
base-lineage window. The count is on-chain data, so every validator derives
the same value for the same merge. A dependency chain uses the maximum count
among its member signatures.

**Preferred usage.** Use for the consensus-visible priority input to
[loss-aware adjudication](#loss-aware-adjudication).
*Distinguish from* the lifecycle `rejection_count`, which is a node-local
observability value that includes duplicate records. The
[repeat-deploy signature index](#repeat-deploy-signature-index) is the one
lifecycle-backed structure with a ratified consensus-reading role, and it
holds that role only under its completeness invariant.
*Avoid*: "loss count" without qualification.

### Loss-aware adjudication

Loss-aware adjudication is the conflict-adjudication policy that ranks a
higher [prior-rejection count](#prior-rejection-count) above
[content ordering](#content-ordering). Every loss raises the priority of the
loser in an adjudicable matchup. The policy applies at all three adjudication
sites for issue #294 phase 1.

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

### Deploy lifespan

The deploy lifespan is the validity window of a deploy, measured in
blocks. A deploy is eligible from its `valid_after_block_number` until
the window closes. An `Expired` verdict also requires the verdict basis
to pass the [contestability bound](../rev-stacks/decisions/FX-17.md#contestability-bounds).
The same window bounds the repeat-deploy ancestor scan
(`expiration_threshold`) and the record view of the
[prior-rejection count](#prior-rejection-count): records older than
`deploy_lifespan` do not count. The scan goes below the tip window only
for a block that carries a deploy older than that window, because the
expiry check reads the floor clock. The scan then stops at the lowest
height that a live copy of the deploy can occupy.

**Preferred usage.** Use for the block-height validity window and the
scan bounds derived from it.
*Distinguish from* the [retry frontier lease](#retry-frontier-lease),
which bounds proposer deferral, not deploy validity.
*Avoid*: "timeout" and "TTL", because the window uses block height, not
wall-clock time.

### Deploy lifecycle

The deploy lifecycle is the per-signature progression a node records for
each deploy: open event rows (inclusions and rejections projected from
block bodies) and a WRITE-ONCE terminal record (`Finalized`, `Expired`,
or `Failed`). Event rows are pruned at the terminal write, so the events
table holds open signatures only. The status API reads these tables as
lookups.

**Preferred usage.** Use for the recorded progression and its storage
tables (`deploy-lifecycle-events`, `deploy-lifecycle-terminal`).
*Distinguish from* finalization: a terminal record is a node's durable
verdict about one deploy; finalization is a property of blocks.
*Avoid*: "deploy status" for the storage internals — status is the API
view over the lifecycle tables.

### Settled content

Settled content is what the [finalized floor](#finalized-floor) closure
commits: effects and records contained in the state the floor stands
for. A state "holds the settled content of the floor" when everything
the floor commits is present in that state. The
[merge base](#merge-base) rule and the [retry gate](#retry-gate) both
key on settlement, so both stay pure functions of the block.

**Preferred usage.** Use for floor-committed effects and records that a
rule tests for containment.
*Distinguish from* finalized: settled is containment in the block-derived
floor closure; finalized is the oracle's property of a block.
*Avoid*: "confirmed", "committed" unqualified.

### Retry gate

The retry gate is the rule that makes a retry legal only after the latest
[kept rejection record](#kept-rejection-record) of the signature settles
inside the frozen [finalized floor](#finalized-floor) closure. The gate is a
pure function of the block, so
every validator computes the same verdict (`PrematureDeployRetry`).

**Preferred usage.** Use for the floor-paced legality rule on re-proposal.
*Distinguish from* [Deploy admission](#deploy-admission) ordering: the gate is
a lower bound on when a retry may appear, not a selection policy.
*Avoid*: "retry timer" and "cooldown", because the gate keys on floor
settlement, not on wall-clock time.

### Repeat-deploy signature index

The repeat-deploy signature index is the per-signature carrier record in
a dedicated store: for each body signature, the carrier blocks that hold
it. The index covers valid blocks, invalid blocks, and approved blocks,
because the repeat-deploy ancestor scan reads block bodies without a
validity qualifier. Every insert records a block's carriers before the
block becomes DAG-visible, and a persisted height watermark names the
height since which that has held on this database. For a scan window
that starts at or above the watermark and at or above the prune cutoff,
an index absence is a proof of no
prior inclusion, so validation skips the ancestor scan for that
signature. An index hit is not a verdict: the hit routes to window and
parent-scope verification, because a fork-only inclusion must not
invalidate a legal re-inclusion. An index read failure grants no proof,
and validation falls back to the unchanged ancestor scan. Entries below
the node's own expiration window are pruned on LFB advances. Each prune
records its cutoff before it removes an entry, and validation reads the
cutoff again after its probes.

The index is a deterministic cache of on-chain block bodies, not a new
consensus input. The predicate it serves is unchanged: the signature
appears in a parent-scope ancestor inside the expiration window. The
dedicated store is load-bearing: the index must never share a keyspace
with rows that unverified wire data can key.

**Preferred usage.** Use for the validation-side fast path of
`Validate::repeat_deploy`.
*Distinguish from* the [deploy lifecycle](#deploy-lifecycle) tables,
which are node-local observability with terminal pruning and never
decide a verdict.
*Avoid*: "deploy index" without qualification, because the removed
last-write-wins `lookup_by_deploy_id` index resolved display carriers,
not validity.

### Name seed

A deploy's name seed is the encoding of its deployer key, timestamp, and
valid-after block number (`models::deploy_seed`). Every unforgeable name
the deploy creates derives from it, so two deploys with one seed create the
same names. At most one deploy per seed takes effect: the proposer selects
one, validation rejects a block that carries a second or reuses one from its
ancestry that a merge did not reject (`InvalidRepeatDeploy`), and the merge
keeps one. Genesis deploys
have valid-after block 0, which the encoding omits, so their names are those
of the former (deployer, timestamp) seed.

**Preferred usage.** Use for the identity under which a deploy's private
names are unique.
*Distinguish from* the deploy signature, which identifies the deploy for
repeat-deploy validation; two deploys with different signatures can share a
seed.

### Seed carrier index

The seed carrier index is the per-seed carrier record, kept beside the
[repeat-deploy signature index](#repeat-deploy-signature-index) with its own
watermark: for each name seed, every carrier block and the signature of the
deploy it carries. An index with no carrier of another signature for a seed
proves that no ancestor reuses it, for a scan that starts at or above the
seed watermark and the prune cutoff, so validation and the merge skip the
ancestor scan for that seed.

**Preferred usage.** Use for the fast path of `Validate::deploy_seed_reuse`
and of the merge's seed check.

### Retry frontier lease

The retry frontier lease bounds proposer deferral when no selected parent
covers all valid latest messages. The lease starts at the latest kept rejection
height and permits normal packaging after three blocks.

**Preferred usage.** Use for the phase-2 proposer selection bound.
*Distinguish from* the [retry gate](#retry-gate), which controls block validity.
*Avoid*: "retry timeout", because the lease uses block height, not time.

### Fork-choice floor

The fork-choice floor is the lower bound below which neither the
[LCA](#lowest-common-ancestor-lca) walk nor fork-choice scoring descends.
Above a fault-tolerance threshold of zero it is the highest per-block
[finalized floor](#finalized-floor) among the latest messages. At or below
zero it is the approved block. A latest message whose floor does not derive
abstains, so the bound is node-relative: a node with less history derives a
lower floor on the same spine, which widens the scored band without moving
the head. Rule R-LCA in
[fork-choice-specification.md](./theory/fork-choice/fork-choice-specification.md)
states it. Ledger entry
[D-03](./design/decision-ledger/03-fork-choice-certified-context.md) ratified
it on 2026-09-16 as the repair for the unbounded LCA walk.

**Preferred usage.** Use for the traversal and scoring bound of the
estimator.
*Distinguish from* the [finalized floor](#finalized-floor) of one block,
which is a pure function of that block. The fork-choice floor is the highest
such floor across the latest messages, and abstention can lower it.
*Avoid*: "LCA bound" and "depth filter", which is the separate
`LATEST_MESSAGE_MAX_DEPTH` rule.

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

Merged-frontier retry packaging is [remedy ladder](#remedy-ladder) option B1.
The owner first packages a gated retry only when one selected parent covers
all valid latest messages. The [retry frontier lease](#retry-frontier-lease)
permits normal packaging after three blocks. **Status: implemented.**

**Preferred usage.** Use for the ratified phase-2 packaging policy.
*Distinguish from* the [retry gate](#retry-gate): the gate is a consensus
legality rule; this packaging policy is node-local discretion on top of it.
*Avoid*: "retry deferral" without qualification.

### UCC suite

The UCC (User Contract Concurrency) suite is the integration test file
`integration-tests/test/tests/custom/test_user_contract_concurrency.py` in
system-integration. It checks that the multi-parent merge gives one
deterministic result on every node when validators write the same user
contract state concurrently, without PoS involvement. Its cases go from
independent channels to same-key conflicts, guarded read-modify-writes,
mergeable counters, and an overdraft that keeps the higher-cost transfer
(see [Content ordering](#content-ordering)). Each case checks the value on
every node at a common finalized block.

**Preferred usage.** Use for the suite and for the CI jobs
`Integration Tests (<arch>-<provider>, ucc)`, which run it on one pytest worker.
*Distinguish from* the main integration suite, which deselects this file and
runs on 16 workers.
*Avoid*: "concurrency level", because the suite checks merge correctness and
does not set or measure a concurrency level.

[← Back to the Casper documentation map](./README.md)

### Protocol 7

Protocol 7 is the next Casper protocol version. It uses one version
authority chain from the genesis ceremony through block reception, and it
activates only through a fresh genesis after [FIP](#fip) approval. The
positions that the [decision ledger](./design/decision-ledger/README.md)
assigns to protocol 7 are the additive merge composition (D-08), the
domain-separated deploy lookup identity (D-10), and exact accounting effect
identity (D-04). The ledger entries name protocol 6, which was the PR #216
value at comparison time. The
[ratification meeting record](https://github.com/F1R3FLY-io/f1r3node-rust/pull/390#pullrequestreview-5227717933) of 2026-09-16 superseded it.

Protocol 7 is the cost-accounted protocol. Its activation row records the FIP
approval. The ca-* branches exercise protocol 7 as the default for a new
genesis before that approval, and each such genesis makes a test shard. On `ca-canary`, the code named it protocol 6 (`PROTOCOL_V6`) until
2026-11-20. The status API reports the protocol of the shard as
`casperProtocolVersion`.

**Preferred usage.** Use for the version boundary at which a ratified wire
or semantics change activates.
*Distinguish from* [accounting authority version 8](#accounting-authority-version-8),
which versions the accounting module and not the consensus protocol.
*Avoid*: "protocol 6" for any position ratified on 2026-09-16, and
"v7" without the word protocol.

### Accounting authority version 8

Accounting authority version 8 is the version of the reusable node-level
accounting module that the cost-accounting work introduces. It is
independent of the Casper protocol version. Ledger entry
[D-01](./design/decision-ledger/01-protocol-version-authority.md) records the
separation. The constant `ACCOUNTING_AUTHORITY_VERSION` holds the value, and
the status API reports it as `accountingAuthorityVersion`.

**Preferred usage.** Use for the accounting module version when a document
must name it beside the protocol version.
*Distinguish from* [protocol 7](#protocol-7): a Casper block carries the
protocol version, and the accounting module carries its own.
*Avoid*: "protocol 8", and any phrase that folds the two numbers into one
version.

### FIP

A FIP is a F1R3FLY Improvement Proposal, filed and approved in the
[FIPS repository](https://github.com/F1R3FLY-io/FIPS). FIP approval is the
gate for a [protocol 7](#protocol-7) activation, for a token validity layer
beside `phloLimit` and `phloPrice` (D-12), and for any rule that PR #216
supplies to Casper without a demonstrated defect or a required accounting
invariant. Ledger README section 2.2 states that rule.

**Preferred usage.** Use for the approved proposal and its process.
*Distinguish from* a ledger entry, which ratifies a Casper design decision
and can require a FIP as a condition.
*Avoid*: "FIPS approval" for one proposal, and "FIPS 204" or "FIPS 205",
which are NIST signature standards and not this process.

### Fault-tolerance threshold

The fault-tolerance threshold `t` is the minimum fault tolerance at which
the clique oracle finalizes a block. The proof-of-stake contract holds it as
an integer in parts per million, and `getFaultToleranceThresholdPpm` returns
it. The finality decision uses the exact ppm value. The `f32` value in
`CasperShardConf` is for display only.

**Preferred usage.** Use `t` in formulas and "fault-tolerance threshold" in
prose. It is a governed [shard parameter](../Glossary.md#shard-parameter).
*Distinguish from* the fault tolerance of one block, which the oracle
computes and compares with `t`.
*Avoid*: "FTT" without a first use of the full name.

### Maximum parent depth

The maximum parent depth is the largest height distance that a secondary
parent can have from the main parent of a block. A larger distance makes
the block `InvalidParents`. The same value bounds the citability horizon of
the deploy lifecycle. `getConsensusParameters` returns it.

**Preferred usage.** Use for the validity bound. It is a governed shard
parameter.
*Distinguish from* the maximum number of parents, which caps the parent
count and is a node-local setting today.

### Consensus parameter adoption

In consensus parameter adoption, a node replaces its local values of the
governed Casper parameters with the proof-of-stake contract values. `hash_set_casper` in `casper/src/rust/casper.rs`
does it once, on the post-state of the approved block. It covers the
[fault-tolerance threshold](#fault-tolerance-threshold), the
[maximum parent depth](#maximum-parent-depth), the
[deploy lifespan](#deploy-lifespan), the minimum phlo price, the epoch
length, and the quarantine length. A missing or out-of-range value stops the node.

**Preferred usage.** Use "adoption point" for `hash_set_casper`.
*Distinguish from* a [parameter change](../Glossary.md#parameter-change).
Adoption reads values once, and no change path exists yet.

### Signing record

A signing record is the file, kept apart from a node's data directory, that
holds for each chain the last block a validator key signed
(`signing_record::SigningRecord`). The node signs only above it.

**Preferred usage.** Use for the per-key file that `casper.signing-record-path`
names. *Distinguish from* the node's block store, which a restore can lose or
roll back. *Avoid*: "slashing protection database".

### Validator recovery

Validator recovery is how a validator restored without its signing record
rejoins its sequence: it holds its proposals, asks its peers to commit to its
last block, and signs a `Recovery` above the highest committed block once a
quorum has committed. See
[validator recovery](CONSENSUS_PROTOCOL.md#validator-recovery).

**Preferred usage.** Use for the peer protocol a lost signing record starts.
*Distinguish from* the question a validator asks its peers after every start,
to which no peer commits, and from deploy recovery (the rejected deploy
buffer).

### Recovery commitment

A recovery commitment is a block statement in which a peer promises a
recovering validator the block of it that the peer's block depends on: the one
it cites or, uncited, its highest parent of that validator. The peer restates it
while it is live and not kept by the validator's recovery, on that line or
another. A commitment that the committer's own blocks prove false is slashable.

**Preferred usage.** Use for the `RecoveryCommitment` statement.
*Distinguish from* the recovering validator's `RecoveryIntent`, which asks for
commitments and is not in any block.

### Recovery line

A recovery line is one of a validator's chains as its recoveries divide them:
two of its blocks are on different lines when the blocks where their chains
part carry different recoveries. Equivocation is judged within a line; a block
a recovery left behind is stale history.

**Preferred usage.** Use when the sender's chains part at a recovery.
*Distinguish from* a fork of the DAG.

### Block statement

A block statement is a claim a sender makes by signing a block, judged against
the block's finalized floor: a committee handoff, a recovery commitment or a
recovery.

**Preferred usage.** Use for the entries of `Body.statements`. *Distinguish
from* deploys, which change state; statements change none.

### Committee handoff record

A committee handoff record is what a close-block deploy records in PoS once a
quorum of the current committee has stated the next epoch's committee: the
committee, the blocks that stated it, and proofs of members not heard from.

**Preferred usage.** Use for the stored record a joiner follows.
*Distinguish from* the `CommitteeHandoff` statement each member makes.

### Anchor proof

An anchor proof is what a peer serves with a restore's starting block: the
pinned genesis, the epoch of the last handoff record up to the anchor, and
blocks of a quorum of the committee built on the anchor. A joiner checks it
before it downloads anything.

**Preferred usage.** Use for `ApprovedBlock.anchorProof`. *Distinguish from*
the soak-net [Anchor](../Glossary.md#anchor), a node role.

### Cooperative multi-signature vault

The cooperative multi-signature vault is the vault that genesis creates
from `pos-multi-sig-public-keys` and `pos-multi-sig-quorum`.
`MultiSigSystemVault.rho` checks the quorum for each transfer. The keys are
not validator keys, and the proof-of-stake contract has no control of the
vault.

**Preferred usage.** Use for this vault only.
*Distinguish from* a
[governance authorization](../Glossary.md#governance-authorization), which a
coalition of validators gives for a parameter change.
*Avoid*: "PoS multisig" for validator governance.

## Replication Boundary Mapping

CBC Casper is the `cbc-casper` [replication medium](../Glossary.md#replication-medium)
of the [replication boundary design](../designs/replication-boundary.md). The
table maps each boundary term to its Casper term. The Casper terms stay
canonical inside Casper documents.

| Boundary term | Casper term |
|---|---|
| [Commit](../Glossary.md#commit) | Block, with its parents and deploys |
| [Finality event](../Glossary.md#finality-event) | A new [last finalized block (LFB)](#last-finalized-block-lfb) from the clique oracle |
| [Mechanism evidence](../Glossary.md#mechanism-evidence) | Justifications, sequence number, bonds, and the fault tolerance value |
| [Membership view](../Glossary.md#membership-view) | Bonded validators and their stake |
| `DagMedium` capability | Parents, [merge scope](#merge-scope), and the [finalized floor](#finalized-floor) |
| `EquivocationEvidence` capability | Equivocation records of the [equivocation detector](#equivocation-detector) |
| Proposal timing (internal to the CBC Casper adapter) | Heartbeat proposal and [block proposal](#block-proposal) |
| [Shard parameter](../Glossary.md#shard-parameter), governed class | Values that [consensus parameter adoption](#consensus-parameter-adoption) reads, and the bond limits and active-validator count in the proof-of-stake contract |
| [Governance authorization](../Glossary.md#governance-authorization) | Proposed: signatures of validators whose stake forms an actionable coalition. No Casper path exists yet |
| [Activation point](../Glossary.md#activation-point) | Proposed: a block pre-state that holds the change, or a finalized block plus a fixed delay. Not selected |
| [Visibility rule](../Glossary.md#visibility-rule) | A block is judged with the values in its justifications. Proposed for slash and neglect verdicts |

## Coalition Structure Mapping

The [semitopology glossary](../semitopology/GLOSSARY.md) states the
coalition vocabulary of the boundary. Section 16 of the
[replication boundary design](../designs/replication-boundary.md) proposes
the `CoalitionStructure` type.

| Semitopology term | Casper term |
|---|---|
| Point | Bonded validator |
| [Actionable coalition](../Glossary.md#actionable-coalition) | A clique of agreeing validators with stake `w > S(1 + t) / 2`, where `S` is the total stake and `t` is the fault tolerance threshold |
| [Intertwined](../semitopology/GLOSSARY.md#intertwined) | Two such cliques share more than `tS` stake |
| `CoalitionStructure` form | `Threshold`, with the bonds as weights |
