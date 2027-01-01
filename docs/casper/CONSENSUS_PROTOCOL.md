# Casper CBC Consensus Protocol

> How blocks go from proposal to finalization, and why each step exists.

## Summary

F1r3fly uses **CBC Casper** (Correct-by-Construction Casper), a proof-of-stake consensus protocol based on [Ethereum's CBC Casper research](https://github.com/ethereum/research/blob/master/papers/CasperTFG/CasperTFG.pdf).

**Properties:**
- **Multi-parent DAG** — each block can reference multiple parents (one per validator). Forks are merged, not discarded.
- **Mathematical finality** — blocks are finalized when the clique oracle proves >2/3 of stake agrees and will never disagree. Deterministic, not probabilistic.
- **Execution concurrency** — Rholang branches can run concurrently within one execution attempt. The current play and replay paths evaluate separate user deploys sequentially.

**Pipeline:**
1. Deploy arrives → pool
2. Heartbeat or deploy signal triggers proposal
3. Snapshot: select parents via LMD GHOST fork choice, compute justifications and deploy scope
4. Create block: select deploys, execute in RSpace, compute state hash, sign
5. Self-validate, broadcast to peers
6. Receivers: check equivocations, replay deploys, verify state hash
7. Valid → insert into DAG → trigger finalization
8. Finalizer: clique oracle computes fault tolerance → if FT > threshold, block finalized

**Abstraction boundaries** — what is consensus-specific vs reusable:

| Consensus-specific | Consensus-agnostic (reusable) |
|---|---|
| Fork choice — LMD GHOST (`estimator.rs`) | DAG storage (`BlockDagKeyValueStorage`) |
| Safety oracle — Clique Oracle (`clique_oracle.rs`) | Block persistence (`KeyValueBlockStore`) |
| Finalization — FT threshold (`finalizer.rs`) | Deploy pool (`KeyValueDeployStorage`) |
| Synchrony constraint (`synchrony_constraint_checker.rs`) | Contract execution (`RhoRuntime` / `ReplayRSpace`) |
| Equivocation detection (`equivocation_detector.rs`) | P2P transport (`TransportLayer`) |
| Pre-proposal constraint checks | Engine trait (`Arc<dyn MultiParentCasper>`) |
| | Block creation/assembly, signing |
| | Validation steps 1-3, 8 (format, signature, deps, replay) |

---

## Contents

See [Execution and Resource Authorization](./execution-and-resource-authorization.md) for completion boundaries, validator workloads, concurrency levels, and PR #216 accounting conditions.

- [1. Node Startup & Genesis](#1-node-startup--genesis)
- [2. Block Proposal](#2-block-proposal)
- [3. Block Propagation](#3-block-propagation)
- [4. Block Validation](#4-block-validation)
- [5. Fork Choice (LMD GHOST)](#5-fork-choice-lmd-ghost)
- [6. State Merging (Multi-Parent)](#6-state-merging-multi-parent)
- [7. Finalization (Clique Oracle)](#7-finalization-clique-oracle)
- [8. Liveness (Heartbeat Proposer)](#8-liveness-heartbeat-proposer)
- [9. Equivocation & Slashing](#9-equivocation--slashing)
- [10. Configuration](#10-configuration)
- [11. Known Limitations](#11-known-limitations)
- [Source File Map](#source-file-map)

---

## 1. Node Startup & Genesis

### Engine State Machine

The consensus engine operates through a state machine defined in `engine.rs`:

```
GenesisCeremonyMaster ──┐
                        ├──→ Initializing ──→ Running
GenesisValidator ───────┘
```

| State | Role | Transitions to |
|-------|------|----------------|
| `GenesisCeremonyMaster` | One node coordinates genesis. Collects `required_signatures` block approvals from genesis validators. | Initializing (once approved) |
| `GenesisValidator` | Other validators. Send `UnapprovedBlock`, wait for `ApprovedBlock`. | Initializing (on receipt) |
| `Initializing` | Restores an approved block on its pinned chain, creates `MultiParentCasper` instance from storage. A genesis validator that missed the ceremony learns genesis from its own genesis inputs (see [joining a network](../node/joining-a-network.md)). | Running |
| `Running` | Active consensus. Handles blocks, requests, proposals. | Terminal |

### Genesis Ceremony

Genesis creates the first block containing:
- Initial validator bonds (from `bonds.txt`)
- Initial wallet balances (from `wallets.txt`)
- Shard parameters in the proof-of-stake contract (section 10 lists them)
- System contracts (PoS, vault, registry)

**Why this matters**: These shard parameters are on-chain values. Every node adopts them at startup, whatever its local configuration says. A joiner reads them from the genesis it pins before it judges a starting block. No method changes them on a running shard, so a change requires a new genesis (new network).

The synchrony constraint threshold is not one of them. It is a node-local proposer setting. The [shard parameter governance design](../designs/shard-parameter-governance.md) proposes a change path without a new genesis.

### Key Design Point

The engine uses `Arc<dyn MultiParentCasper>` for dynamic dispatch. The `Running` state holds a trait object, not a concrete type.

---

## 2. Block Proposal

Proposals are triggered by the [heartbeat proposer](#8-liveness-heartbeat-proposer) or by deploy arrival (when auto-propose is enabled).

### Step 1: Acquire Snapshot

`MultiParentCasperImpl::get_snapshot()` captures the consensus state at proposal time:

1. **Get latest messages** from all bonded validators (one block per validator)
2. **Filter out** slashed/invalid validators
3. **Select parents** via [fork choice](#5-fork-choice-lmd-ghost) (LMD GHOST)
   - One parent per validator, deduplicated
   - Limited by `max_number_of_parents` and `max_parent_depth`
4. **Compute LCA** (Lowest Common Ancestor) of selected parents — an input to [fork-choice scoring](#5-fork-choice-lmd-ghost); the [merge scope](#6-state-merging-multi-parent) is bounded by the finalized floor, not the LCA
5. **Build justifications**: Each bonded validator's latest message hash
   - A latest message that is a stored equivocation is not cited. The snapshot cites the sender's block at the same sequence number that is not an equivocation, which this node validated or holds as settled history. A stored equivocation's contents are unjudged, and a node that received an invalid one first refused it, so it can never add a block that cites it
6. **Compute deploy scope**: BFS traversal within `deploy_lifespan` window to find all deploys already included in ancestor blocks

**Why snapshot first?** The snapshot is immutable once created. This prevents race conditions — the proposal works against a consistent view of the DAG even as new blocks arrive concurrently.

### Step 2: Check Constraints

Before building a block, the proposer verifies:

| Constraint | What it checks | Why |
|------------|---------------|-----|
| Active validator | Sender is in bonded validator set with non-zero stake | Only bonded validators can propose |
| Readiness | One gate, `NotReadyReason`: history complete, not behind the network, the signing record's last block held, no recovery pending ([section 9](#validator-recovery)), and no block of this key that the record does not hold | A node signs only from a view in which it cannot repeat or contradict its own blocks |
| Signing record | The new block's sequence number is above the last block the record holds for this chain | The record survives a lost or rolled-back data directory, so a key never signs a sequence number twice |
| Synchrony constraint | Other validators have produced recent blocks (see [section 8](#8-liveness-heartbeat-proposer)); an ejected validator is not waited for | Prevents isolation attacks |
| Height constraint | Block height < LFB height + threshold | Prevents runaway chain growth |

### Step 3: Select Deploys

First the proposer admits to its own pool a request to eject one validator its leaky-bucket view offers ([Leaky-Bucket Liveness](#leaky-bucket-liveness)). Then `block_creator::prepare_user_deploys()`:

1. Read unfinalized deploys from `KeyValueDeployStorage`
2. **Pull recovered deploys** from the `KeyValueRejectedDeployBuffer` —
   sigs that a prior multi-parent merge conflict-rejected. Their
   effects never landed in canonical state and they are eligible for
   re-inclusion in a fresh proposer's body.
3. **Filter**: Not future (`valid_after_block_number`), not expired by height, not expired by time
4. **Exclude**: Deploys already in scope (prevents re-inclusion across
   branches), EXCEPT sigs in `casper_snapshot.rejected_in_scope` —
   those were conflict-rejected by a descendant merge and are the
   recovery candidates from step 2. The same exemption is applied
   when filtering against the proposer's own self-chain via
   `collect_self_chain_deploy_sigs`.
5. **Sort deterministically**: `(valid_after_block_number, timestamp, signature)` — every validator selects the same deploys in the same order
6. **Cap**: `max_user_deploys_per_block`
7. **Adaptive cap**: EMA-based controller targets 1-second block creation latency. When blocks take longer, cap decreases. Small batches bypass the cap entirely. A backlog floor prevents deploy starvation.
8. **Hold**: the proposer's own ejection requests wait while the block's committee does not seat the proposer, since the contract refuses them.

**Why deterministic ordering?** All validators must select identical deploys for identical parent sets, or state hashes diverge and blocks get rejected.

### Step 4: Execute Deploys

The current play path awaits each user deploy before it starts the next deploy. Parallel Rholang branches can overlap within that execution attempt.

Evaluation completion can leave unmatched receives in RSpace. It does not establish application completion or finalization.

The proposal budget can defer unexecuted deploys after an executed prefix. Replay checks the sequence that the block carries.

See the [completion boundaries](./execution-and-resource-authorization.md#completion-boundaries) and [concurrency levels](./execution-and-resource-authorization.md#concurrency-levels).

For each selected deploy:
1. Execute Rholang via `RhoRuntime` (play runtime)
2. RSpace produce/consume operations with phlogiston cost metering
3. `create_soft_checkpoint()` between deploys (isolates effects)

Then execute system deploys:
- `SlashDeploy`: Penalize known equivocators, false recovery commitments and dishonest nays
- `RecordVotesDeploy`: Record the block's leaky-bucket votes
- `ResolveClaimsDeploy`: Resolve the claims the block's floor decides, and apply the grace and claim deadlines it has passed
- `CloseBlockDeploy`: Finalize block state, update bonds

Finally: `create_checkpoint()` produces the post-state hash.

### Step 5: Assemble & Sign

- Header: version, timestamp, sender, block number (max parent + 1), sequence number
- Body: pre-state hash, post-state hash, processed deploys, rejected deploys, system deploys, and statements: the next epoch's committee handoff when the block's floor calls for one, the recovery commitments the sender owes or restates, its `Recovery` when it recovers ([section 9](#validator-recovery)), and the votes it owes ([Leaky-Bucket Liveness](#leaky-bucket-liveness))
- State: the finalized floor and frontier the block's parents and justifications derive (`F1r3flyState.floor`); validation recomputes and compares it
- Justifications: One per bonded validator, in strictly ascending validator order
- Bonds cache: Current validator set with stakes
- Hash the block with the Merkle block hash, scheme version 4 (`proto_util::hash_block`). The top hash combines a header leaf and a Merkle root of the processed and system deploys. The header leaf includes Merkle roots of the bonds, the justifications (in block order, which signing sorts by validator, with their count), the rejected deploys, the applied-from-scope signatures and the statements (a root per statement kind, combined in kind order), and the committed floor. Each variable-length field of the header leaf is preceded by its length, so bytes cannot move between adjacent fields. The hash covers every field except `blockHash` and `sig`.
- Sign the block hash with validator's Secp256k1 key, and record the block in the signing record before the node stores or serves it

**Timestamp hardening**: If current time < max parent timestamp (clock skew), the timestamp is clamped to the parent's timestamp. This prevents `InvalidTimestamp` validation errors.

### Step 6: Self-Validate

The proposer validates its own block before broadcasting. If pre/post-state hashes don't match expectations, the block is rejected as `BlockException` (not panicked).

### Block Hash Compatibility

The fix for issue #679 changed the block hash rule, and validator recovery changed it again (scheme 4: statements, committed floor, counted justifications). Each time the old rule and the new rule give different hashes for the same block, so builds before and after the change are not compatible:

- A node of the new build refuses blocks, approved blocks, and genesis blocks that an older build hashed.
- A node of an older build refuses blocks of the new build as `InvalidBlockHash`.
- A node of the new build does not start on a data directory that an older build created. It stops with an error that names the stored approved block.

There is no compatibility setting. To upgrade a network to the new build:

1. Stop all nodes.
2. Remove the data directory of each node.
3. Install the new build on all nodes.
4. Start a new network from a new genesis ceremony.

---

## 3. Block Propagation

1. Proposer broadcasts `BlockHashMessage` to all connected peers
2. Peers that don't have the block send `BlockRequest`
3. Proposer streams the full `BlockMessage` to requesting peer
4. Receiving peer enters the [validation pipeline](#4-block-validation)

[Block ingest](./BLOCK_INGEST.md) fetches missing dependencies. One owner keeps what the node needs and asks peers for it on a paced schedule.

---

## 4. Block Validation

[Block ingest](./BLOCK_INGEST.md) takes a received block through these steps.

Before a block enters ingest, the node recomputes the block hash and verifies the signature. If the hash or the signature does not match, the node drops the copy and changes nothing keyed by that block hash, so the original block can still arrive.

The node limits these checks. It runs at most 2 checks at a time, and one at a time for each peer. It keeps at most 512 blocks in this stage, and at most 16 blocks from one peer. If a limit is full, the node drops the block, and block ingest asks for it again if the node needs it. Copies of one block hash are checked one at a time. Once a copy passes, the others are skipped.

### Step 1: Interest Check
- Already in the DAG or held by block ingest? Skip.
- Shard ID and version match the approved block? Required.
- Block number >= approved block number? Required (no ancient blocks), unless the node asked for the block.

### Step 2: Format
- Check field validity: hash length, timestamp within ±15s of local time, required fields present
- Require justifications in strictly ascending validator order. This also refuses a duplicate validator.

### Step 3: Dependency Resolution
- All dependencies must be in the DAG before the block is validated
- If one is missing: block ingest holds the block, and the missing block becomes a need that it fetches from peers
- The insert of the last missing dependency releases the block for validation

### Step 4: Snapshot Computation
- Recompute `CasperSnapshot` with the block's actual parents as tips
- This ensures validation uses the same state the proposer had

### Step 5: Identity and Equivocation
- Shard ID and chain ID match? Otherwise `InvalidShardId` or `InvalidChainId`
- Main parent is the block the block justifies for its sender, or, for a sender the block does not justify, a block whose sender's chain leads back to the block one of its justified blocks cites, or a block at most `max_parent_depth` below a justified block that names no block of that sender? Otherwise `InvalidParents`. Judged from DAG metadata before any step reads the main parent's body, so a node whose block-store GC removed it reaches the same verdict as one that kept it
- Sender has stake in the main parent? Otherwise `InvalidSender`
- **Equivocation**: a different held block has the same sender and sequence number. The node stores the block invalid with its sibling and judges nothing else of it. See [Equivocation](#equivocation)

### Step 6: Phlo Limit
- Every user deploy declares a phlo limit at or below the chain's `max-phlo-limit`? Otherwise `ExcessivePhloLimit`
- This comes before every step that replays a deploy, so the cap bounds the replay that step 9 runs

### Step 7: Dependencies Held as Equivocations
- An equivocation is stored without a judgement of its contents. Before a block that builds on one or cites one is judged, the node judges that equivocation's contents with steps 6 to 11
- Invalid contents make the block `InvalidParents` for a parent and `InvalidJustifications` for a justification. An equivocation that the node cannot judge yet defers the block
- The node keeps a final verdict, so it judges an equivocation once for all blocks that depend on it

### Step 8: Block Summary
- Recompute the block hash again
- Structural consistency: block number progression, justification format

### Statements
- Judged from the block's finalized floor alone, before the replay (`validation_dispatcher::statement_fault`): a committee handoff must be the one the floor calls for, with its record proven against the committee before it; recovery commitments must restate the sender's live ones that are not kept and make new ones only for a bonded target, naming the target's block the block depends on, in its epoch, and the block must depend on no block of a target above the sequence number committed to ([Validator recovery](#validator-recovery)); a `Recovery` must hold a quorum of commitments; the votes must be exactly the ones the sender owes at the floor, up to the vote bound, a nay on an overflow claim carrying what the floor records of the claimant. Self-created blocks are judged too. Any fault is `InvalidStatement`
- The floor and frontier the block commits must be the ones its parents and justifications derive (`Validate::floor_packaging`, with the bonds check): otherwise `InvalidFloor`

### Step 9: Checkpoint Validation (Deploy Replay)
- **Replay every deploy** via `ReplayRSpace` (replay runtime, not play runtime)
- Verify computed post-state hash matches the block's claimed hash
- This is the most expensive step — it proves the proposer executed correctly
- Then check the claim resolution against the replayed pre-state (`resolution_fault`): the block must resolve exactly the claims its floor decides that the pre-state still holds open, less what its own slashes close, and expire exactly the graces and claim deadlines its floor has passed. Any difference is `InvalidStatement`

### Step 10: Neglected Equivocation
- The block's justifications include both blocks of a held pair, and the sender of the pair is bonded in the block's post-state: `NeglectedEquivocation`, block is invalid

### Step 11: Deploy & State Validation
- Deploys are within scope, not duplicated
  - The duplicate check scans parent-scope ancestors inside the `deploy_lifespan` window, without a validity qualifier: a signature carried only by an invalid ancestor is still a repeat
  - The scan starts at `min(tip_start, max(oldest_valid_after + 1, floor - deploy_lifespan + 2))`, where `tip_start` is `max_parent_height + 1 - deploy_lifespan` and `oldest_valid_after` is the lowest `valid_after_block_number` in the block. The expiry check reads the floor clock, so a live deploy can have a copy below the tip window. The retry exemption and the retry gate read the same start, and so does the proposer's retry gate
  - A rejected-in-scope signature is exempt when its retry gate is open (see the glossary); a closed gate returns `PrematureDeployRetry`
  - The repeat-deploy signature index (see the glossary) may skip the scan for a signature with no in-window carrier when the scan starts at or above the index watermark and the recorded prune cutoff; an index hit or read failure falls back to scope-verified scanning, so index-served and scan-served verdicts are equal
- At most one deploy per name seed (see the glossary): the block carries no two deploys with one seed, and no deploy whose seed a deploy with another signature in its ancestry already used. Either is `InvalidRepeatDeploy`
  - A carrier whose latest disposition in the block's parent scope is a merge rejection holds no seed (`FloorContext::rejected_sigs`, the set the repeat-deploy exemption reads; no floor, no exemption). The proposer applies the same set, so when one merge rejects every deploy of a seed, one of them can still land
  - Deploys share a seed only if they share a valid-after block, so the scan starts at `max(lowest_valid_after + 1, floor - deploy_lifespan + 2)`; a deploy below that start fails the expiry check
  - The seed carrier index (see the glossary) skips the scan for a seed no other signature carries, under the same watermark and prune-cutoff rule as the signature index
  - A merge keeps one deploy per seed: the deploy the merge base already holds, otherwise the smallest signature; a chain carrying another is rejected as collateral
  - Admission refuses a deploy whose seed another signature holds in this node's pool, rejected buffer, or seed carrier index (`SeedReuse`, HTTP 409 `seed_reuse`). This is node-local: two nodes can each admit one deploy of a seed, and the rules above decide
- Phlogiston price meets minimum
- Invalid block tracking applied

### On Success
- Block inserted into DAG
- Latest messages updated for block's sender
- Children index updated
- **Finalization triggered** asynchronously (single-flight guard)

---

## 5. Fork Choice (LMD GHOST)

**Latest Message Driven Greedy Heaviest Observed Subtree** — the algorithm that selects which blocks to build on.

### Algorithm (`estimator.rs`)

1. **Collect latest messages**: One block per bonded validator
2. **Filter**: Remove messages from slashed validators; ignore messages >1000 blocks old
3. **Compute LCA**: Lowest Common Ancestor of all latest messages (iterative LUCA-many algorithm)
4. **Score**: BFS from each latest message up to LCA. Each validator's stake weight flows down through the main-parent chain.
5. **Rank recursively**: Starting from LCA, greedily pick the highest-scored child. Repeat until no higher-scored descendants exist.
6. **Apply depth filter**: Main parent (rank 1) always included. The kept parents span at most `max_parent_depth` heights around the main parent; a parent outside that window is dropped, including the proposer's own tip.

### Why LMD GHOST?

- Selects by **weight** (stake), not longest chain — a validator with 51% stake immediately wins fork choice
- **History-independent** after the LCA — only recent messages matter
- Supports **multi-parent** selection — the ranked list becomes the parent set for the next block

---

## 6. State Merging (Multi-Parent)

When a block has multiple parents, their RSpace states must be merged before executing new deploys. This is the key difference from single-parent chains.

### Why Merge?

In a multi-parent DAG, different validators may have included different deploys in their blocks. Block B with parents P1 and P2 needs a combined state that includes effects from both P1 and P2 (minus conflicts).

### Algorithm (`dag_merger.rs` + `conflict_set_merger.rs`)

1. **Identify visible blocks**: `closure(parents) \ closure(floor)` — every block above the finalized floor that a parent can reach (exclusive of the floor closure, inclusive of parents). See [finalized-floor-specification.md](./theory/finalized-floor/finalized-floor-specification.md) R-SCOPE.
2. **Collect deploys**: Extract user deploys from all visible blocks
3. **Detect conflicts**: Branches conflict if they contain the **same user deploy ID** (not content — just the deploy signature)
4. **Resolve**: `ConflictSetMerger` selects the highest-value subset
   of non-conflicting deploys. Dependents of rejected deploys are
   also rejected. Rejected sigs land in the
   `KeyValueRejectedDeployBuffer` so a subsequent proposer can
   re-include them via `prepare_user_deploys` (see Block Creation
   step 3).
5. **Merge**: Replay selected deploys via RSpace merger to compute combined post-state

### Determinism Constraint

The merge scope is bounded by the finalized floor of the block. The floor is a pure function of the block's frozen justifications, so every node derives the same floor for the same block. Two validators with different local finalization views therefore compute the same merge result for identical parent sets. The node-local last finalized block (LFB) never bounds the scope — only the block-derived floor does.

### Performance Bounds

- Merge cost: O(visible_blocks^2 x deploys^2) for conflict resolution
- Floor scoping keeps visible_blocks bounded
- **Δ-backstop**: When the floor distance `Δ = num(maxParent) − num(floor)` exceeds the cap (`MAX_FLOOR_DISTANCE_BLOCKS` = 256), `compute_parents_post_state` refuses the merge with a deterministic error keyed on Δ alone. On validate an over-Δ block is deterministically invalid. On propose, a proposal that may be empty becomes a single-parent witness block: it declares only fork choice's main parent, cites every latest message, and carries no user deploys, so it builds no merge. A proposal that must carry deploys is held (`FloorDistanceHold`, HTTP 503 `floor_distance_hold`) until finality advances. The merge never substitutes a lossy single-parent post-state (R-BACKSTOP — the former fallback dropped co-parent writes, the ~400-block bug). A witness is not such a substitution: it declares one parent, so there is no co-parent write to drop.
- The visible-scope size (`MAX_PARENT_MERGE_SCOPE_BLOCKS` = 512) is an advisory metric only. Branch width is not node-deterministic, so scope size never gates admission.

### Validation progress evidence

Validation work can delay finality because a remote validator cannot support a block before replay and validation finish.

Each optimization must state an operation bound and compare its output with the unchanged reference path.

Carrier-index telemetry must distinguish gate engagement, absence, hit, read failure, fallback, and ancestor reads.

Merge telemetry must separate scope, relation, conflict, rejection, and state-application work.

Replay telemetry must separate runtime creation, user deploys, system deploys, checkpoint, and reset work.

These measurements are node-local evidence. They never control a consensus decision.

Issue #24 acceptance uses identical generated fixtures with the carrier path forced on and forced off. Both modes must return identical verdicts.

The soak gate uses the repository workload and finalization limit. A runner failure is separate from each earlier product-test failure.

### System Deploys

System deploys (`SlashDeploy`, `RecordVotesDeploy`, `ResolveClaimsDeploy`, `CloseBlockDeploy`) are deterministic, and replay rebuilds each from the block's own record. Their event logs are indexed and conflict-checked like a user deploy's.

### Leaky-Bucket Liveness

Component 0 of the [leaky-bucket specification](./theory/leaky-bucket/leaky-bucket-specification.md), as built; the [amendments](./theory/leaky-bucket/leaky-bucket-spec-amendments.md) record where the build departs from it.

- **View.** Each node keeps a bucket per committee member: every block it accepts drains each member's bucket, and refills the sender's by the block's reward. The view is node-local and reconciled at each finalized floor. `GET /api/validator-liveness` reports it.
- **Ejection.** A member whose bucket stays below the threshold for the observation window is offered for ejection. The proposer submits an ordinary `ejectValidator` deploy, paid from its own vault, one at a time, and withdraws it once its floor holds a claim against the target open. The claim's electorate is the committee of the block that opens it (`rho:block:committee`).
- **Votes.** A member owes a vote on each claim open at its block's floor that the floor records no vote from it on, and carries it as a statement until recorded. `RecordVotesDeploy` records them, one record per member per open claim.
- **Resolution.** A claim passes or fails when its votes at the floor decide it by finality's rule (`ft_decides_exact`). An ejected validator receives no epoch reward, is frozen in every view, and is not waited for by the synchrony constraint or chosen to lead lag recovery; it stays bonded and counts towards finality. It may rejoin with a topup within its grace of two epochs, after which its bond is slashed. Overflow claims are paid from held topups and undistributed fees.
- **Dishonest nays.** A nay on an overflow claim records what its floor holds of the claimant. A nay that the claimant blocks the voter's own blocks cite prove dishonest is slashed by `SlashEvidence::DishonestVote`, which every node judges from its own DAG.

### Epochs and Committee Handoffs

Each epoch boundary activates the committee picked at the boundary before it
and picks the next one, so a bond becomes active at the second boundary after
it. The current and next committees stay fixed between boundaries.

When the next committee differs, members of the current committee state a
`CommitteeHandoff` (the epoch and the new committee's bonds root) in the
blocks whose floor calls for it. Once a quorum of the current committee,
weighed as finality weighs the stake that has been heard from, has stated it,
a close-block deploy records the handoff record in PoS: the new committee, the
commitments of the blocks that stated it, and proofs of the members not heard
from. PoS keeps each changed committee until its handoff is recorded. A joiner
follows these records from genesis to its anchor (see
[joining a network](../node/joining-a-network.md)).

---

## 7. Finalization (Clique Oracle)

Finalization determines when a block is **mathematically irreversible**. Once finalized, the block's state is committed and deploy effects are permanent.

### Trigger

Finalization runs asynchronously after each valid block is added to the DAG. Every cycle runs on the casper instance's one finalizer task, one cycle at a time, so the LFB has one writer; reading the LFB never advances it. After every cycle, the same task writes the deploy verdicts the floor of the persisted LFB decides and releases the pool copy of every deploy with a verdict. The floor, not the LFB, is the verdict basis: two blocks at one height can both be finalized, and the merge above them can reject the deploys of the one it does not base on, so only the floor's state is settled. Snapshot creation does not wait for a cycle.

### Algorithm (`floor.rs::floor_of_view` + `finalization_runner.rs`)

There is ONE finality clock: the LFB is the floor of the live view — the same
derivation, candidate soundness, and exact `≥ θ` decision every block
operation uses.

1. **Scope**: derive the floor of the current latest-message frontier
2. **Candidate filtering**: Only blocks with >50% stake agreement (quick filter before expensive clique computation)
3. **Clique Oracle** for each candidate:
   - Build an agreement graph: edge between validators A and B if they "never eventually see disagreement" about the target block
   - Find the maximum weighted clique (largest fully-connected subgraph by stake)
   - Decide finalization with exact integer arithmetic (`2·q·den ⋛ S·(den+num)` — the integer form of `FT = (2·clique_weight − total_stake) / total_stake ≥ θ`)
4. **Containment gate**: the derived floor advances the LFB only when its state CONTAINS the state of the current LFB's floor — the read surface can never designate a state missing settled content. A restored node that does not hold that floor checks against the LFB itself
5. **LFB advancement**: Update last finalized block, clean up deploy storage, emit `BlockFinalised` event

### "Never Eventually See Disagreement"

Two validators A and B agree on block T if:
- A's latest message is in T's main-parent chain
- B's latest message is in T's main-parent chain
- Walking B's self-justification chain from B's latest back to A's view of B reveals no messages that disagree with T. Disagreement is two-sided by height: at or above T's height, a message whose spine excludes T disagrees (a rival estimate); below T's height, only a message off T's OWN spine disagrees (a rival prefix) — a block on T's own ancestry is history, not disagreement.

This is a **permanent** agreement — once two validators are in a clique for block T, no future messages can break it.

### Hold states (operator-visible)

A finalizer cycle that derives a higher floor but does not adopt it ends in
one of two holds:

- **ContainmentHold** — the derived floor's state is missing effects settled
  under the current LFB's floor. One refusal is routine (a rejected-then-recovered
  deploy legitimately fails containment until its re-homed carrier
  finalizes); a streak of refusals with RISING derived floors means the
  shard is finalizing without this node. The `DivergenceMonitor` detects
  exactly that pattern and escalates once: an ERROR log ("FINALITY
  DIVERGENCE") plus the `finality.divergence.detected` counter, cleared
  with an INFO if a containing floor is later adopted. Proposing is
  deliberately not halted.
- **AbsenceHold** — the floor walk needed a block this node does not hold
  (a restored node's descent crossed its retention edge). The cycle holds
  quietly at DEBUG; catch-up delivers the missing block and the next run
  derives cleanly.

### Work Budgets

The finalizer operates under time budgets to avoid blocking the proposer. Cooperative yield: every 8 iterations, yield 1ms to avoid starving other tasks.

### Fault Tolerance Values

| FT Value | Meaning | Finalized at FTT=0.0? | FTT=0.33? |
|----------|---------|----------------------|-----------|
| 1.0 | All stake agrees | Yes | Yes |
| 0.67 | 5/6 of stake | Yes | Yes |
| 0.33 | 2/3 of stake | Yes | No (strict >) |
| 0.0 | Exactly 50% | No | No |
| -1.0 | No majority | No | No |

### FT Caching

The FT value computed by the clique oracle at finalization time is a mathematical proof of irreversibility — it certifies the fraction of total stake that would need to be Byzantine to revert the block. This proof is permanent: once the clique is established, no future honest message can break it.

**Why caching is necessary:** The clique oracle's `normalized_fault_tolerance` function uses `latest_message_hash` to determine which validators agree on a block. This is a live DAG query — different nodes have different DAG states (due to propagation delays), so the same finalized block returns different FT values on different nodes. In a multi-parent DAG, the instability is worse because merge blocks can shift which branch is "main parent," causing validators to lose agreement through non-main parent paths.

**Implementation:**
1. `Finalizer::run` returns `(BlockHash, f32)` — the LFB hash and its computed FT
2. `record_directly_finalized` stores the FT in `BlockMetadata.fault_tolerance_value` for:
   - The **directly finalized block** — receives its own computed FT
   - **Indirectly finalized ancestors** — receive the descendant's FT as a conservative lower bound (CBC Casper guarantees ancestor FT >= descendant FT)
3. `propagate_ft_to_finalized_blocks` updates ALL previously-finalized blocks whose cached FT is lower than the new LFB's FT. This covers orphaned branches in the multi-parent DAG that are not reachable via the new LFB's ancestor chain.
4. `block_api.rs` returns the cached FT for finalized blocks, bypassing the clique oracle
5. Non-finalized blocks continue using the live oracle

**FT convergence:** Cached FT is monotonically non-decreasing. It only increases — never decreases. As later finalization rounds compute higher FT (more validators agree), the propagation pass updates all finalized blocks. With all validators active, FT converges toward 1.0 across all nodes.

**Data flow:**
```
Finalizer → compute FT via clique oracle
         → if FT > threshold:
              store (block_hash, ft_value) in BlockMetadata
              mark block + ancestors as finalized
              propagate ft_value to all finalized blocks with lower cached FT
         
Block API → is_finalized?
              yes → return BlockMetadata.fault_tolerance_value
              no  → compute via clique oracle (live DAG)
```

**Code locations:**
- `casper/src/rust/finality/finalizer.rs` — FT computed and returned alongside LFB hash
- `block-storage/src/rust/dag/block_dag_key_value_storage.rs` — `record_directly_finalized` stores FT and runs propagation
- `block-storage/src/rust/dag/block_metadata_store.rs` — `record_finalized(directly, indirectly, ft_value)` persists FT, `update_ft_if_higher` for propagation
- `casper/src/rust/api/block_api.rs` — `get_block_info_with_dag` reads cached FT for finalized blocks

---

## 8. Liveness (Heartbeat Proposer)

The heartbeat proposer (`node/src/rust/instances/heartbeat_proposer.rs`) ensures the chain makes progress even without user deploys.

### Trigger Logic

The heartbeat runs a loop that races between:
- **Timer**: `check_interval` (default: 5s)
- **Signal**: Deploy received (wakes immediately)

### Decision Tree

On each heartbeat tick:

1. **Pending deploys**: Unfinalized user deploys → propose (with a lag throttle and an interval-paced backstop so deploys never starve)
2. **Frontier follow**: New parents observed → propose to keep the frontier moving (lag-capped while ahead)
3. **Stale LFB recovery**: LFB older than `max_lfb_age` → EVERY bonded validator proposes, at most once per `stale-recovery-min-interval` (its own silence must also exceed the interval). Recovery is never leader-gated: certification needs mutual witnessing, and one proposer cannot rebuild it alone. A deterministic leader survives only for the one-shot multi-parent convergence proposal.
4. **Self-propose cooldown**: Gates every routine lane (1–2); never the stale-recovery lane, which paces on its own interval

### Why Heartbeat Matters

Without heartbeat, a shard with no user deploys would never advance finalization. The heartbeat produces empty blocks that allow validators to build justifications and the clique oracle to detect agreement. It also recovers from synchrony constraint deadlocks via the stale-LFB bypass.

### Synchrony Recovery

When the synchrony constraint blocks proposals:
1. Detect stall: no progress for the configured stall window
2. Allow bypass after cooldown
3. Limited bypass budget before requiring another stall window
4. Alternative: finalized-baseline mode uses LFB height instead of tip height

---

## 9. Equivocation & Slashing

### Equivocation

An equivocation is two distinct blocks signed by one sender at one sequence
number, on this shard and chain, on one line of the sender. Two blocks of one
sender are on different lines when the two blocks where their chains part
carry different recoveries: one carries a recovery and the other carries
none, or the two recoveries have different recovery ids
(`dag::recovery_lines`). A block on the line that a recovery left behind is
the stale history of its sender: it stays valid, and it is no evidence.
Validation judges a block in this order, before any other check that could
discard it:

1. A block of another shard or chain is refused as `InvalidShardId` or
   `InvalidChainId`.
2. A block whose sender and sequence number match a different held block on
   its line is an equivocation (`KeyValueDagRepresentation::twin_of`, a lookup
   in the DAG's `(sender, seq)` index).

The verdict is the same in any arrival order.

| Verdict | When | Action |
|---------|------|--------|
| `AdmissibleEquivocation` | The block was requested as a dependency of another block | Stored invalid in the DAG with its sibling |
| `IgnorableEquivocation` | The block arrived unsolicited | Stored invalid in the DAG with its sibling |
| `NeglectedEquivocation` | Both blocks of a pair are in the block's justifications and the block leaves their sender bonded | Block rejected, no stake penalty |

Only the two equivocation verdicts store their block. Every other invalid
block, a neglecting one included, is dropped. Those verdicts depend on the
receiver's own state, so two honest nodes can disagree on them. The one
exception to "no evidence" is a block whose new recovery commitment its
signer's own blocks prove false: the node keeps that proof, which every node
checks alike, and drops the block.

A node also records a pair when both blocks arrive without validation, by
restore or as settled history: the second block of a sender and sequence
number is stored with its sibling. So every node that holds both blocks
holds the pair, and judges neglect of it alike.

An equivocation is stored without a judgement of its contents, and without
a replay. A block built on one has that parent's contents judged first
(step 6 of [Block Validation](#4-block-validation)).

### Validator recovery

A validator keeps a signing record (`signing_record::SigningRecord`): for each
chain, the last block its key signed. One process holds the record at a time,
by a lock on a file beside it; a second open is refused. A restore that keeps
the record signs above that block. A restore past genesis whose record names
nothing of the chain cannot know which blocks the key signed. It records a
recovery (`RecoveryState`: a recovery id and the anchor) before the restored
chain is visible, and the proposer holds with `recovering`. The id is fresh,
unless the node restores again while it recovers: then it keeps the recorded
id, which its peers' commitments name. A restore of genesis starts none.

A restored backup can leave both the data and the record older than blocks the
key signed. So after each start, unless it already recovers, the validator asks
its peers for the last block of its they hold (`recovery::StartCheck`), by an
intent that names no anchor, and holds with `history_incomplete`. A bonded peer
answers with a signed `RecoveryAnswer` carrying that block's commitment, which
proves the validator signed it. It answers a validator that is not bonded too,
so one can ask before its bond takes effect, and block-store GC keeps each
validator's last block for this. The hold ends once those that answered form,
with the validator itself, the quorum finality needs, and the node holds each
block they name. A record that names no block of a key that has signed was lost,
so the validator recovers. A block above the record is refused as another
signer's (`foreign_signer`). A block too few peers received can stay unnamed,
and a validator whose own stake is a finality quorum waits for no answer.

The block of a validator that a block depends on is the one it cites as that
validator's latest or, when it cites none, its highest parent of that
validator (`recovery::depended_on`). A validator outside the committee of a
block's main parent is not cited, yet its block may be a parent. Commitments
are made, restated and judged by this block, by the block's creator and its
validators alike.

1. **Intent.** While it recovers, the node puts a signed `RecoveryIntent`
   (validator, recovery id, anchor) on its fork-choice tip requests. A peer
   keeps an intent only from a validator bonded at its last finalized block or
   in one of its latest messages, and refuses one for a recovery it already
   holds (`keep_recovery_intent`).
2. **Commitment.** A peer's next block answers a kept intent with a
   `RecoveryCommitment`: the target's block the peer's block depends on (hash
   and sequence number) and the epoch of the promise. It makes none for a
   recovery it holds: no commitment made then counts toward it, and no later
   block would keep it. The peer restates the commitment in each later block
   while it is live and not kept, and it lapses at the end of the epoch after
   that one (`recovery::owed_commitments`). The target's chain keeps the
   promise once it carries the recovery above where it meets the chain of the
   committed block; a recovery on another line keeps it too, since that line
   continues below the committed block (`recovery::fulfilled`). Until it is
   kept, the peer's blocks depend on no block of the target above the
   committed one.
3. **Recovery.** Once the committers hold a quorum of the committee without the
   recovering validator, weighed as finality weighs stake, by commitments live
   in the recovery block's epoch (a lapsed one binds its committer no longer,
   so it counts for nothing), the validator's next
   block carries a `Recovery` and continues above the highest block they
   committed to (`recovery::recovery_statement`). Committers that name two
   blocks at one sequence number of it admit no recovery. The node then clears
   its recovery state.
4. **Lines.** A recovery starts a new line of its validator. The blocks it left
   behind stay valid stale history and are no equivocation evidence (see
   above). A commitment that its committer's own blocks prove false, because it
   names a block of the target below one the committer had (cited by its
   previous block or finalized by its floor), is slashable.

A node judges the statements of each block it creates as its peers judge them,
before it sends the block.

Whether a commitment is kept, whether a block of its target is finalized
above it, and whether two blocks of a validator stand on one line, each walk
the validator's chain down. A node that does not hold a block of that walk, as
after a restore, defers the block it judges and fetches the missing one, so it
judges as a node that holds the whole chain does.

`GET /api/status` reports a node's recovery in `recovery`. Logs use the target
`f1r3fly.casper.validator_recovery`. Metrics: `validator-recovery.recovering`
and `validator-recovery.committed-stake` (gauges);
`validator-recovery.intents.sent`, `validator-recovery.intents.received` (label
`outcome`, kept or refused), `validator-recovery.commitments.made`,
`validator-recovery.completed`, `validator-recovery.separated-lines` and
`validator-recovery.lies-kept` (counters).

### Slashing Flow

1. The stored invalid block's metadata records its sibling (`BlockMetadata::equivocates`). A node that refuses a block whose new recovery commitment the committer's own blocks show false keeps that proof (`recovery::lie_evidence`).
2. A bonded proposer issues one `SlashDeploy` per offender whose pair or false commitment it holds and that still holds stake at the block's floor (`slashing_authorization::authorized_slash_candidates`, called from `prepare_slashing_deploys`). Stake in withdrawal quarantine counts. The proposer issues only evidence that its own receivers authorize.
3. The evidence is one of:
   - An equivocation: the commitments of the two blocks where the sender's chains part, ordered by block hash, each with the previous block it names and its recovery statements.
   - A false recovery commitment: the committing block and its previous block with their recovery statements, the previous block's entry or the parent path from the committing block's floor that shows a later block of the target, and the target's chains down to where they meet.
   - A dishonest nay: the vote block's commitment and the overflow claim ([Leaky-Bucket Liveness](#leaky-bucket-liveness)).

   The first two are self-contained: any node can check them without its own DAG. A dishonest nay is judged from the receiver's DAG, over the claimant blocks the voter's own blocks cite within `evidence_reach_blocks` below the higher of the vote's floor and the block's; the vote block is a dependency of the block, fetched before it is judged.
4. A receiver accepts the block's slashes only if each slash meets all of these conditions (`validate_received_slash_deploys`):
   - The block's sender issued it.
   - Its evidence proves the offence on this shard and chain (`equivocator_proven_by`, `liar_proven_by`, `dishonest_voter_proven_by`).
   - Its offender holds stake at the block's floor, bonded or in withdrawal quarantine.
   - No other slash in the block targets the same offender.

   A rejected slash makes the block `UnauthorizedSlashDeploy`.
5. `SlashDeploy` executes the PoS contract, which zeroes the equivocator's bond and any stake it has in quarantine. A slash of an already-slashed validator changes nothing. A withdrawal emptied by a slash is closed at the end of its quarantine without a payout.

An equivocation is slashable while its sender is bonded. There is no
evidence epoch. Nodes that saw the two blocks in different orders issue
byte-identical evidence and accept each other's slashes.

### Multi-Slash Blocks

A single block can carry one `SlashDeploy` per offender. The RNG of each
`SlashDeploy` is keyed on `(validator, seq_num, cited_block_hash)`. The
cited block is the lower-hash block of an equivocation, or the committing
block of a false commitment
(`util::rholang::system_deploy_util::generate_slash_deploy_random_seed`).
Without the cited block in the seed, two slashes of one proposer in one
block would alias the unforgeable channel names of the slash contract.

### Empty-Block Skip

Heartbeat-disabled proposers (`allow_empty_blocks = false`, the production
default) skip block creation when there is no work. Slashes count as work.
A proposer with no user deploys still proposes when it has an offender to
slash.

### Two-Level Slashing

- **Level 1**: Direct equivocator — loses entire stake.
- **Level 2**: A block that neglects an equivocation it can see is rejected.
  The block has both blocks of the pair in its justifications and leaves
  their sender bonded. The neglecting validator keeps its stake.

---

## 10. Configuration

All consensus parameters are defined in HOCON configuration files:

- **Built-in defaults**: [`node/src/main/resources/defaults.conf`](../../node/src/main/resources/defaults.conf) — every available option and its default value
- **Shard override**: [`docker/conf/default.conf`](../../docker/conf/default.conf) — minimal overrides for multi-validator shard
- **Standalone override**: [`docker/conf/standalone-dev.conf`](../../docker/conf/standalone-dev.conf) — standalone mode with instant finalization

Operator config files are minimal overrides — HOCON's fallback semantics merge them on top of the built-in defaults automatically.

**Genesis-locked parameters** (cannot change after network creation):
- `fault-tolerance-threshold`, `max-parent-depth`, `deploy-lifespan`, `min-phlo-price`, `epoch-length`, `max-phlo-limit`, `quarantine-length` and the `leaky-bucket-*` parameters — the chain parameters. Genesis writes them into the PoS contract, and its `getChainParameters` getter returns them as one map, the fault-tolerance threshold as an integer in parts per million. Validity rules fork on these: the finalized floor, parent spread, expiry, repeat-deploy, phlo floor, phlo cap, and the slash authorization and neglect epochs. Every node reads them at casper construction into `ChainParameters` and uses only those values. The node configuration does not hold them. Genesis refuses a value out of range, and so does a node that reads one. No method changes them on a running shard. `/api/epoch` reports the quarantine length. The standalone `getQuarantineLength` getter remains available.
- `native-token-name`, `native-token-symbol`, `native-token-decimals` — baked into the `TokenMetadata` Rholang contract at `rho:system:tokenMetadata` with nonce `i64::MAX`, making them immutable via the registry's `insertSigned` protocol
- `bond-minimum`, `bond-maximum`, `number-of-active-validators` — macro parameters of the PoS contract. The contract enforces them in state.

Changing any of these requires a new genesis (new network).
The `getChainParameters` contract also requires regenerated genesis.

**Node-local settings that validity reads.** Two settings are local but change block validity, so every validator must set the same value:
- `max-number-of-parents` — `Validate::parents` returns `InvalidParents` for a block with more parents.
- The standalone run mode — it sets `disable_validator_progress_check`, which skips the progress check.

The `synchrony-constraint-threshold`, the synchrony recovery settings, and the `height-constraint-threshold` are proposer gates. They are node-local, and validators can use different values. The [shard parameter governance design](../designs/shard-parameter-governance.md) section 5 classifies every validation-critical setting and proposes how a running shard changes a governed value.

**Native token metadata** is exposed via `/api/status` (`nativeTokenName`, `nativeTokenSymbol`, `nativeTokenDecimals`) and queryable on-chain by any Rholang contract. Joiners verify their config matches the on-chain values at startup; a mismatch causes the node to exit with a structured error event (`native_token_metadata_mismatch`).

See also: [Consensus Configuration Guide](https://github.com/F1R3FLY-io/system-integration/blob/main/docs/consensus-configuration.md) — FTT and synchrony threshold semantics, finalization formula, recommended values per validator set size.

---

## 11. Known Limitations

See [F1R3FLY-io/f1r3node issues](https://github.com/F1R3FLY-io/f1r3node/issues) for current open issues related to consensus.

---

## Source File Map

### Core Consensus
| File | Role |
|------|------|
| `casper/src/rust/casper.rs` | `Casper` and `MultiParentCasper` trait definitions |
| `casper/src/rust/engine/multi_parent_casper/mod.rs` | Main implementation: snapshot, propose, validate, finalize |
| `casper/src/rust/casper_conf.rs` | `CasperConf`, `HeartbeatConf` configuration structs |

### Engine
| File | Role |
|------|------|
| `casper/src/rust/engine/engine.rs` | State machine: GenesisValidator → Initializing → Running |
| `casper/src/rust/engine/running.rs` | Message handling in Running state |
| `casper/src/rust/engine/genesis_ceremony_master.rs` | Genesis ceremony coordination |
| `casper/src/rust/engine/genesis_validator.rs` | Genesis validator participation |
| `casper/src/rust/engine/approve_block_protocol.rs` | Genesis approval collection |

### Block Lifecycle
| File | Role |
|------|------|
| `casper/src/rust/blocks/proposer/proposer.rs` | Proposal orchestration, constraint checks |
| `casper/src/rust/blocks/proposer/block_creator.rs` | Deploy selection, block assembly |
| `casper/src/rust/blocks/ingest/` | Block ingest: intake, dependency tracking, fetching, validation dispatch |
| `casper/src/rust/validate.rs` | Individual validation rules |

### Fork Choice & Safety
| File | Role |
|------|------|
| `casper/src/rust/estimator.rs` | LMD GHOST fork choice |
| `casper/src/rust/safety/clique_oracle.rs` | Clique oracle, fault tolerance computation |
| `casper/src/rust/finality/finalizer.rs` | Finalization search with work budgets |
| `casper/src/rust/synchrony_constraint_checker.rs` | Synchrony constraint + recovery bypass |

### Merging
| File | Role |
|------|------|
| `casper/src/rust/merging/dag_merger.rs` | Multi-parent state merge |
| `casper/src/rust/merging/conflict_set_merger.rs` | Deploy conflict resolution |

### Slashing
| File | Role |
|------|------|
| `casper/src/rust/equivocation_detector.rs` | Equivocation verdict and neglect check |
| `casper/src/rust/slashing_authorization.rs` | Slash candidates and received-slash authorization |
| `casper/src/rust/util/rholang/system_deploy_util.rs` | System-deploy RNG seeds (slash seed keyed on the cited block) |
| `casper/src/rust/util/rholang/costacc/slash_deploy.rs` | `SlashDeploy` system-deploy definition |
| `casper/src/rust/blocks/proposer/block_creator.rs` | `prepare_slashing_deploys` |

### Validator Recovery and Committees
| File | Role |
|------|------|
| `casper/src/rust/signing_record.rs` | The last block each key signed, per chain |
| `casper/src/rust/recovery.rs` | Intents, commitments, the `Recovery` statement, recovery lines and false-commitment evidence |
| `casper/src/rust/committee_handoff.rs` | Committee handoffs, handoff records, the anchor proof a joiner checks |
| `casper/src/rust/engine/initializing.rs` | Restore: genesis pin and learning, the shard's rules from genesis, the recovery a restore starts |

### Liveness
| File | Role |
|------|------|
| `node/src/rust/instances/heartbeat_proposer.rs` | Heartbeat-driven proposals, stale recovery |

### Storage (consensus-agnostic)
| File | Role |
|------|------|
| `block-storage/src/rust/dag/block_dag_key_value_storage.rs` | DAG structure, latest messages, metadata |
| `block-storage/src/rust/key_value_block_store.rs` | Block persistence |
| `block-storage/src/rust/deploy/key_value_deploy_storage.rs` | Deploy pool |

### Configuration
| File | Role |
|------|------|
| `node/src/main/resources/defaults.conf` | HOCON defaults for all parameters |

---

**See also:** [Casper Module Overview](./README.md) | [Byzantine Fault Tolerance](./BYZANTINE_FAULT_TOLERANCE.md) | [Synchrony Constraint](./SYNC_CONSTRAINT.md) | [Data Flows](../data-flows/)

[← Back to docs index](../README.md)
