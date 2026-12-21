# Execution and Resource Authorization: CbC Casper Binding

## Scope and authority

This document applies the [platform execution and resource authorization reference](../execution-and-resource-authorization.md) to F1r3fly CbC Casper. The platform reference defines execution attempts, completion boundaries, concurrency levels, and accounting for every replication mechanism. This document gives the CbC Casper form of each topic. It does not introduce protocol rules or activate a proposal.

The [decision ledger](./design/decision-ledger/README.md#22-ratification-record-of-2026-09-16) controls the recorded Casper decisions. Its Decision sections supersede historical comparison sections.

Casper has two protocol paths:

| Protocol | Release train | Authority state |
|---|---|---|
| Protocol 1 | `dev` and `master` | Current production protocol. |
| Protocol 7 | `ca-canary`, through the cost-accounted executor that PR #1032 integrated on 2026-11-14 | [D-01](./design/decision-ledger/01-protocol-version-authority.md) ratified the number and the activation rule. The protocol 7 FIP is under review (FIPS PR #23). Production activation needs FIP approval and a fresh genesis. |

Protocol 7 identifies the shard's Casper consensus protocol. Each block carries the protocol version that the shard adopted at genesis.
[Accounting authority version 8](./GLOSSARY.md#accounting-authority-version-8) identifies the reusable node-level accounting module, which records charges and settlement.
D-01 assigns these versions independently.

Before PR #1118, `ca-canary` calls the cost-accounted protocol `PROTOCOL_V6 = 6`.
[PR #1118](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1118) changes the protocol constant to `PROTOCOL_V7 = 7` and defines `ACCOUNTING_AUTHORITY_VERSION = 8`.
The status API reports the shard's adopted protocol as `casperProtocolVersion` and the node's accounting module version as `accountingAuthorityVersion`.
PR #1118 also makes protocol 7 the default for a new genesis on development and test shards.

The [cost-accounting plan](../plans/cost-accounting-direction.md#source-record) records the sources and authority states that this document cites. Design decision numbers, such as D101, refer to f1r3lang Cost Accounting 1.0.

## Units of work

| Term | CbC Casper meaning | Not equivalent to |
|---|---|---|
| Block | A signed consensus artifact with parents, justifications, deploy results, and state commitments. It is the CbC Casper form of a platform commit. | A CPU task or an application lifetime. |
| Validator workload | The proposal, replay, validation, merge, and finalization work that one validator performs. | An exclusive portion of execution assigned across validators. |

The [Casper glossary](./GLOSSARY.md#block) defines these terms. The [platform glossary](../Glossary.md#execution-attempt) defines deploys, execution attempts, and atomic COMMs.

### Protocol 1: execute, then order

A proposer executes selected deploys in sequence and records the results in a block. Receiving validators replay the block's deploys and check the state commitment.

Validators can propose different blocks concurrently. Their validation work overlaps because each validator checks received blocks, rather than trusting another validator's execution alone.

A multi-parent merge reconciles selected histories. It does not authorize unrelated execution orders or remove replay obligations.

### Protocol 7: order, then execute

The proposer orders signed deploy envelopes and does not execute them. Execution follows the certified order. For each block, the executor of PR #1032 takes four steps:

1. It gates every envelope at the block's pre-state, in block order, and records a commitment against each paying wallet.
2. It runs every admitted envelope concurrently from the pre-state.
3. It merges in block order. A conflicting run is rolled back and keeps its charge.
4. It settles in block order and checks conservation.

One validator's record of the execution is replayed by the others. A run does not continue into a later block. Stored code can fire in a later run, inside another deployment, and its seal owner pays for that firing (D120, D127).

## Completion boundaries

The [platform completion boundaries](../execution-and-resource-authorization.md#completion-boundaries) apply. CbC Casper gives them these forms:

| Platform boundary | Protocol 1 | Protocol 7 |
|---|---|---|
| Commit validation completion | Block validation completion: replay and the block validity checks return a classification. An invalid block is rejected. | The execution record returns a classification. A block found invalid at execution stays in the order as a void block. Its post-state is its pre-state, and its record carries the void reason (D99, D109). |
| Order finality | Not separate. | The order floor. The finalizer's order result is a floor that execution follows. |
| State finality | Finalization of the last finalized block under Casper's safety and state-containment rules. | The state floor. A block at or below the order floor becomes final with attestations from more than two thirds of the bonded stake. The attestations name the same post-state root at its position or later (D98, D99). |

Execution does not follow state finality. It follows the order floor, and state finality then waits for the known and attested post-state.

On `ca-canary`, a void record names one of three reasons: slash records, unreadable terms, or a failed close.

Evaluation completion and application completion have the same meaning as in the platform reference. Finalization of a block does not establish completion of every application represented in its state.

### A-LIN

The protocol 7 canonical order assumes A-LIN: each new last finalized block descends from the previous one on the main chain. A-LIN does not hold on every multi-parent protocol 1 shard.

On `ca-canary`, the finalizer checks A-LIN before each commit (`validate_commit` and `ALinPolicy` in `casper/src/rust/engine/multi_parent_casper/finalization_runner.rs`):

- For the cost-accounted protocol, a violation halts the commit (`ALinPolicy::Halt`).
- For other protocols, a violation is logged and counted (`ALinPolicy::Alarm`).
- Both increment the A-LIN violation counter.

The halt is implemented behavior. A proof of A-LIN for protocol 7 and its qualification under load remain open. PR #1201 (ratified design) and issue #1213 (results) cover the replay-pressure comparison, and PR #1234 registers the A-LIN counters at zero.

## Slashing

| Protocol | Rules | Sources |
|---|---|---|
| Protocol 1 | Slashing authorization, evidence identity, and neglect follow D-09. Equivocation evidence is self-contained and bound to the chain. A slash reaches stake in withdrawal quarantine, and a stored twin is judged before a block can cite it. | [D-09](./design/decision-ledger/09-slashing-authorization.md), with the decision of 2026-11-30 and its amendments 1 and 2. PR #936, PR #963, and PR #1028. |
| Protocol 7 (design) | Only invalidity visible from the proposer's own justifications is slashable. A void caused by state the proposer could not see is recorded, not slashed (D101). Slashing moves a bond to the compute wallet (D40). | f1r3lang Cost Accounting 1.0. A ledger mapping is open. |
| Liveness (draft) | Leaky-bucket ejection, paid rejoin, and slashing at the end of grace. | PR #1013, draft. |

The D-09 decision of 2026-11-30 is a protocol 1 conformance rule. PR #1227 pins an opt-in protocol 7 slashing suite in system-integration. Run results for that suite must be cited separately.

A deploy above `max-phlo-limit` makes its block invalid (`ExcessivePhloLimit`). That verdict is not slashable.

## Concurrency levels

| Level | Protocol 1 | Protocol 7 | Required distinction |
|---|---|---|---|
| Between validators | Validators can propose and validate concurrently. | The same. | Replicated validation is not exclusive workload partitioning. |
| Between local block replays | The runtime manager permits bounded overlapping replay work. | The same. | Separate replay runtimes do not imply parallel deploy execution within one runtime. |
| Between deploys in one block | Play and replay await user deploys in sequence. | Admitted envelopes run concurrently from the block pre-state. The merge and settlement follow block order. | Concurrent runs need the recorded merge and settlement order for replay. |
| Within one execution attempt | Rholang parallel composition can schedule concurrent branches and enabled continuations. | The same. Any nested error fails the entire enclosing run (D132). | `P \| Q` does not promise linear CPU scaling. |
| Between finalization evaluations | [D-05](./design/decision-ledger/05-finalization-publication.md) keeps single-flight as the default. Parallel evaluation remains conditional. | The same. | Evaluation overlap is distinct from publication order. |

On protocol 1, the play path can stop after an executed prefix when its proposal budget expires. It defers remaining deploys instead of publishing partially evaluated deploy bodies.

On protocol 1, the replay path checks the deploy sequence carried by the block. The recorded event log constrains communication choices, and replay checks the resulting state.

D-05 requires publication-order, restart, and equivalence tests before parallel finalization evaluation is used. It also requires atomic publication and stale-result refusal.

The optional ledger architecture must not expose a torn block, state root, and effect tuple. More workers do not relax that condition.

## Accounting versus resource protection

The [platform accounting rules](../execution-and-resource-authorization.md#accounting-versus-resource-protection) apply to CbC Casper. The decision ledger records the Casper decisions on them.

[D-12](./design/decision-ledger/12-deploy-cost-limits.md#decision-2026-09-16) rejects removal of `phloLimit` and `phloPrice`. Their signed fields, prepayment, refund, exhaustion, minimum-price validation, and APIs remain required by that decision.

| Topic | Protocol 1 | Protocol 7 |
|---|---|---|
| Cost fields | `phloLimit` and `phloPrice`, with prepayment and refund. | The same signed fields. One price covers both charges (D14). |
| Payer | The deployer. | The wallet at each seal. A deploy that names no payer is paid by its deployer (D43). |
| Stored code | The deploy that fires it pays. | Its seal owner pays, within the seal's per-firing bound (D120, D127). |
| Charges | The [cost model](../rholang/13-cost-model.md). | One phlo for each COMM surface to the proposer, and other work by the cost schedule to the compute wallet (D14 to D16). |
| Searches | Each send and receive pays for its search (PR #1173). | Envelopes and the close do not pay for RSpace searches. This is an interim selection (FX-20 D5 and D6), open until step B6. |
| The close | Not separately charged. | Recorded, not charged, in the first release (D119). |

Token accounting can add an FIP-approved validity layer. It cannot replace either cost field under D-12. Multi-wallet funding, including compound seals and owner funding, needs a separate normative mapping. That mapping remains open.

## Source map

| Subject | Source |
|---|---|
| Protocol 1 sequential play and proposal budget | [`RuntimeOps::play_deploys_for_state`](../../casper/src/rust/rholang/runtime.rs) |
| Protocol 1 sequential replay and checkpoint | [`ReplayRuntimeOps::replay_deploys`](../../casper/src/rust/rholang/replay_runtime.rs) |
| Parallel branches and evaluation completion | [`DebruijnInterpreter::eval_inner` and `inj`](../../rholang/src/rust/interpreter/reduce.rs) |
| Bounded local replay concurrency | [`ReplayLock` and its tests](../../casper/src/rust/util/rholang/runtime_manager.rs) |
| Protocol 7 executor | `casper/src/rust/v6/core.rs` on `ca-canary` (record [C1](#cross-branch-records)) |
| Void reasons | `casper/src/rust/v6/record.rs` on `ca-canary` (record [C2](#cross-branch-records)) |
| Order floor, state floor, and A-LIN check | `finalization_runner.rs` on `ca-canary` (record [C3](#cross-branch-records)) |
| Search exemption | FX-20 on `ca-canary` (record [C4](#cross-branch-records)) and the [decision record row of PR #1211](./CONSENSUS_PHILOSOPHY.md) |
| Proposal, validation, and finalization | [Consensus Protocol](./CONSENSUS_PROTOCOL.md) |
| Finalization concurrency conditions | [D-05](./design/decision-ledger/05-finalization-publication.md#decision-2026-09-16) |
| Cost fields and accounting conditions | [D-12](./design/decision-ledger/12-deploy-cost-limits.md#decision-2026-09-16) |
| Slashing | [D-09](./design/decision-ledger/09-slashing-authorization.md) |
| Historical PR #216 comparison | [CbC and formal-verification reconciliation](./design/cost-accounting-cbc-fv-reconciliation.md), at PR #216 `3980ed402` |

The [platform review requirements](../execution-and-resource-authorization.md#review-requirements) apply to a CbC Casper execution or accounting change.

## Cross-branch records

The records pin `ca-canary` at `1b72244ea1f3fcd92b2a4e7aa23eb23c445e3cea`, its head on 2026-11-30.

C1:

```yaml cross-reference
reference:
  purpose: evidence
  repository: https://github.com/F1R3FLY-io/f1r3node-rust
  revision: 1b72244ea1f3fcd92b2a4e7aa23eb23c445e3cea
  path: casper/src/rust/v6/core.rs
  url: https://github.com/F1R3FLY-io/f1r3node-rust/blob/1b72244ea1f3fcd92b2a4e7aa23eb23c445e3cea/casper/src/rust/v6/core.rs
```

C2:

```yaml cross-reference
reference:
  purpose: evidence
  repository: https://github.com/F1R3FLY-io/f1r3node-rust
  revision: 1b72244ea1f3fcd92b2a4e7aa23eb23c445e3cea
  path: casper/src/rust/v6/record.rs
  url: https://github.com/F1R3FLY-io/f1r3node-rust/blob/1b72244ea1f3fcd92b2a4e7aa23eb23c445e3cea/casper/src/rust/v6/record.rs
```

C3:

```yaml cross-reference
reference:
  purpose: evidence
  repository: https://github.com/F1R3FLY-io/f1r3node-rust
  revision: 1b72244ea1f3fcd92b2a4e7aa23eb23c445e3cea
  path: casper/src/rust/engine/multi_parent_casper/finalization_runner.rs
  url: https://github.com/F1R3FLY-io/f1r3node-rust/blob/1b72244ea1f3fcd92b2a4e7aa23eb23c445e3cea/casper/src/rust/engine/multi_parent_casper/finalization_runner.rs
```

C4:

```yaml cross-reference
reference:
  purpose: evidence
  repository: https://github.com/F1R3FLY-io/f1r3node-rust
  revision: 1b72244ea1f3fcd92b2a4e7aa23eb23c445e3cea
  path: docs/rev-stacks/decisions/FX-20.md
  url: https://github.com/F1R3FLY-io/f1r3node-rust/blob/1b72244ea1f3fcd92b2a4e7aa23eb23c445e3cea/docs/rev-stacks/decisions/FX-20.md
```

## Language integration evidence

The [qualification plan](../plans/f1r3lang-integration.md) proposes the following comparisons for [Protocol 7](GLOSSARY.md#protocol-7).
Record the authorizing identity, payer, charged work and any exemption for each user, close, slash, precharge and refund operation.
Compare play and replay for each operation.

| Observation | Question for the protocol review |
| --- | --- |
| Deploy cost and payer entries | Which components must agree independently of the sum? |
| Matching and guard work | Which arrival performs work, who pays, and when is the charge zero? |
| Settlement | Do starting balances, debits, refunds and final balances agree with the recorded authorization? |
| State | Do the event decision and resulting root agree with the applicable evaluation outcome? |

Document each decision in the [accounting plan](../plans/cost-accounting-direction.md#language-integration-decisions) before using it as a test expectation.
