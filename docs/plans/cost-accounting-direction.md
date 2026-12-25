# Cost-Accounting Direction and Reference Plan

**Status.** Source reconciliation and documentation plan. This plan ratifies no protocol or accounting decision.

**Recorded.** 2026-10-14. **Source record refreshed.** 2026-12-02.

**Tracking.** [EPIC-028](../ToDos.md#epic-028-cost-accounting-direction-and-reference-authority) and [US-017](../UserStories.md#us-017-traceable-cost-accounting-direction).

## Source record

Each source has one authority state. A later state does not silently replace an earlier ratified decision.

| Authority state | Source | Scope |
|---|---|---|
| Ratified | [D-01](../casper/design/decision-ledger/01-protocol-version-authority.md), 2026-09-16 | Protocol 7 identifies the cost-accounted Casper protocol. [Accounting authority version 8](../casper/GLOSSARY.md#accounting-authority-version-8) identifies the reusable node-level accounting module. Protocol 7 activates only through a fresh genesis after FIP approval. |
| Ratified | [D-12](../casper/design/decision-ledger/12-deploy-cost-limits.md#decision-2026-09-16), 2026-09-16 | The signed `phloLimit` and `phloPrice` fields and their protections stay. |
| Ratified | [D-09](../casper/design/decision-ledger/09-slashing-authorization.md), 2026-09-16, with the decision of 2026-11-30 and its amendments 1 and 2, ratified 2026-12-01 | Slashing authorization and evidence identity. The 2026-11-30 decision is a protocol 1 conformance rule. |
| FIP under review | Casper Protocol 7 FIP (record [R1](#cross-repository-records)), merged into `under-review` by FIPS PR #23 on 2026-11-25 | Production activation of protocol 7 still requires FIP approval and a fresh genesis under D-01. |
| Current design reference | f1r3lang Cost Accounting, version 1.0 (record [R2](#cross-repository-records)), dated 2026-11-06, publications `003fd75d885e152915735110a5787dfd643f920c` | Normative design of the cost calculus, settlement, stored code, blocks, and finality. Its numbered decisions are design decisions. A Casper rule from it still needs a ledger disposition. |
| Implemented on `dev` | Protocol 1 play, replay, and charges | See [Release-train state](#release-train-state). |
| Implemented on `ca-canary` | PR #1032, merged 2026-11-14 at `4c0274917791ebbbe81f185ec849f5e472c8c609`, and later syncs | The cost-accounted executor, sealed cost accounting, and design decisions 119 to 136. |
| Open pull request | PR #1118 into `ca-canary` | Reports both versions in the node status API. The [Casper binding](../casper/execution-and-resource-authorization.md#scope-and-authority) names the fields. Sets protocol 7 as the new-genesis default for development and test shards. |
| Draft evidence | PR #216, branch `feature/cost-accounted-rho` at `1b5a92f13ca7e23605150aa66fd795a36a7ae8f1` (2026-10-27) | Decision records DR-1 to DR-135 of the draft branch. DR-133 to DR-135 postdate the earlier pin. |
| Historical evidence | Stall-loop design, revision 2, and its finalizer response (records [R3 and R4](#cross-repository-records)) | The outcome of the Zoom discussion of 2026-10-16. f1r3lang version 1.0 supersedes the stall-loop note as the design reference. |

Design decision numbers in this plan, such as D52, refer to the "Decisions in force" appendix of f1r3lang version 1.0. Ledger decisions use the form D-01.

### Draft-branch evidence since the earlier pin

The plan pinned PR #216 at `039c787fa` on 2026-10-19. The head is now `1b5a92f13`. Three records postdate that pin:

- **DR-133** (2026-10-16) returns differences from `dev` that cost accounting does not need.
- **DR-134** (2026-10-17) accepts only offered deploys, gives every evaluation a native scope, and deletes the legacy meter.
- **DR-135** (G3) makes owners fund their stored processes at their own signed price. It permits several owners, multi-signature authority, and ownership transfer.

These records are evidence from a draft branch. They are not ledger decisions.

## Answers to the seven questions

The first table gives the sourced design answer to each question. The second table gives the state on each release train and the disposition that remains.

| Question | Design answer (f1r3lang 1.0) |
|---|---|
| Q1: Does accounting authorize resources while the runtime finishes enabled reductions? | Yes. Admitted deployments run concurrently from the block pre-state, and any nested error fails the entire enclosing run (D132). |
| Q2: Can an execution attempt stop and resume across blocks? | No. A stored continuation can fire in a later run, inside another deployment (see [Stored code](#stored-code)). |
| Q3: What does funding attach to? | Each COMM costs one phlo for each surface seal, paid to the proposer (D14, D76). Other work follows the cost schedule and goes to the compute wallet (D15, D16). The gate commits the smaller of `phloLimit` and a static estimate for each wallet (D122). |
| Q4: Which signatures authorize which actions? | A seal names the paying authority, and the run-time owner check refuses a foreign seal (D47, D112). Cosigners sign the whole envelope (D41, D53, D63). |
| Q5: Can one party hold several roles? | Each component of a compound seal pays in full (D24). A joint wallet keyed by the compound signature pays once (D25). |
| Q6: Who funds a stored continuation that a later deploy enables? | Its seal owner, at the owner's price, within a per-firing bound (D49, D120, D127). An unfunded stored receive is not a match candidate (D79). DR-135 on PR #216 agrees. |
| Q7: How do economic bounds relate to physical work bounds? | Each of the two charges has a named counterparty. The close is recorded, not charged (D119). File I/O and matching are uncharged (D18). |

| Question | Release-train state | Remaining disposition |
|---|---|---|
| Q1 | `dev` runs protocol 1 deploys in sequence. `ca-canary` runs admitted envelopes concurrently (PR #1032). | Ledger mapping of D132 and of concurrent runs in one block. |
| Q2 | No run state survives to the next block on either train. | None for active runs. Q6 covers stored code. |
| Q3 | `dev` has one phlo budget for each deploy. `ca-canary` has per-wallet commitments and settlement, with a loose estimate (D128). | Mapping of the funding unit to D-12. The multi-wallet mapping stays open. |
| Q4 | `ca-canary` has seals and the owner check (PR #1032). `dev` has the deployer signature only. | Ledger mapping of signature roles, including the proposer and validator. |
| Q5 | `ca-canary` has two-signer payer attribution (PR #1032). | Role separation when one key is deployer, payer, owner, and validator. |
| Q6 | `ca-canary` has seal limits and owner charges. On `dev`, the deploy that fires the continuation pays. | Owner funding and the free-share rule (D125). |
| Q7 | `dev` adds the bounds in the [cost model](../rholang/13-cost-model.md#execution-bounds-and-size-dependent-charges). `ca-canary` exempts envelopes and the close from search charges (FX-20 D5 and D6). | Search charges for protocol 7 (step B6). Physical bounds stay separate from funding. |

### Stored code

An active run does not resume in a later block. Stored code is different: a receive or contract left in RSpace can fire later, inside another deployment's run.

- The owner of the stored code's seal pays for each firing, within the declared bound (D120, D127, D133).
- Sealed code can run in an envelope that its sealer did not sign. The reducer alone records its origin (D52).
- A firing's bound is held against its seal owner and the owners its body names until the run ends (D126, D129).

A stored receive that waits for a later message is not paused active execution.

### Bonds, delegation, and rewards

Delegation is a bond and rewards role. It has its own authority and implementation evidence.

| Item | Source | State |
|---|---|---|
| Bonds | Bonds live on a native bond channel for each validator. Slashing moves a bond to the compute wallet (D40). Release and slashing need a name that only the proof-of-stake contract holds (D54). | Design. |
| Rewards | Rewards and staking shares replace a no-op REV hook. The proof-of-stake multi-signature authority named at genesis controls the hook (D2, D7, D31). | Design. |
| Delegation on `ca-canary` | PR #1041, merged 2026-11-18. | Implemented. The pull request has no description, so its authority and evidence need a record. |
| Delegation on `dev` | PR #54, draft. | Not merged. |

The delegation disposition must name who may delegate, who receives rewards, who can slash delegated stake, and which hook authority applies.

### D-12 and the signed cost fields

f1r3lang version 1.0 keeps `phloLimit` and `phloPrice`. One price covers both charges (D14). This agrees with the D-12 Decision section.

D-12 requires a separate normative mapping for multi-wallet funding. Compound seals, joint wallets, and owner funding are such a mapping. It stays open for an explicit disposition.

## Release-train state

| Train | Execution and accounting | Finality | Slashing |
|---|---|---|---|
| `dev` and `master` | Protocol 1. The proposer plays deploys in sequence, and validators replay them. Phlo charges and limits of the [cost model](../rholang/13-cost-model.md). | Casper finalization of the last finalized block. | D-09, with the equivocation changes of PR #936, PR #963, and PR #1028. |
| `ca-canary` | The cost-accounted executor of PR #1032 orders, gates, runs, merges, and settles envelopes for each block. | An order floor, and a state floor that needs an attested post-state. The A-LIN check halts the finalizer on a violation. | Void records for blocks found invalid at execution. |
| PR #1118, open | Uses protocol 7 for the cost-accounted shard and version 8 for the node accounting module. Sets protocol 7 as the new-genesis default for development and test shards. | No change. | No change. |

The [Casper binding](../casper/execution-and-resource-authorization.md) describes the protocol 1 and protocol 7 paths.

## Evidence from current-shard issues

The issues below are dated evidence about protocol 1 shards. All are closed. They remain inputs to questions 2 and 7.

| Issue | Evidence at the time | Later state |
|---|---|---|
| #541 (closed 2026-11-22) | A deploy could play longer than one proposal, because the play budget was checked only between deploys. A bridge-lock deploy played for 25 to 75 s. | PR #1081 caps the declared phlo limit with the genesis parameter `max-phlo-limit`. PR #1091, PR #1092, PR #1094, and PR #1173 charge or bound work that phlo did not price. |
| #746 (closed 2026-10-27) | Six concurrent PoS calls fired the guard for an order-dependent survivor pair (Finding A of D-08) on every node. No divergence occurred. | The cost-accounted executor merges in block order and rolls back a conflicting run, which keeps its charge. |
| #534 (closed 2026-10-21) | A BitmaskOr merge channel silently discarded cleared bits. PR #662 fails such a deploy at execution. | PR #662 changes a replay result, so all nodes need the same version. |

## Reference locations and ownership

| Reference | Location | Role and status |
|---|---|---|
| Platform execution reference | [docs/execution-and-resource-authorization.md](../execution-and-resource-authorization.md) | Mechanism-neutral terms and execution boundaries. It ratifies no accounting policy. |
| Casper binding | [docs/casper/execution-and-resource-authorization.md](../casper/execution-and-resource-authorization.md) | Protocol 1 and protocol 7 block, replay, and finalization context. |
| Existing cost model | [docs/rholang/13-cost-model.md](../rholang/13-cost-model.md) | The protocol 1 phlogiston contract on `dev`. |
| Ledger decisions | [Casper decision ledger](../casper/design/decision-ledger/README.md) | The only record of ratified Casper decisions. |
| Boundary terms | [Platform glossary](../Glossary.md#commit) | PR #1114 merged the terms commit, execution port, finality event, and shard parameter. |
| Governance options | [Shard parameter governance design](../designs/shard-parameter-governance.md) | Proposed. PR #1114 merged the design. The maintainers still select its options. |
| Design reference | f1r3lang Cost Accounting, version 1.0 (see [Source record](#source-record)) | External design. Its decisions need ledger mappings before they govern Casper rules. |
| Executor decision logs | `docs/rev-stacks/decisions/` on `ca-canary` at `1b72244ea1f3fcd92b2a4e7aa23eb23c445e3cea` | Implementation decisions of PR #1032 and later work, for example FX-20. |
| Protocol 7 comparison | PR #1201 (design, ratified 2026-12-01) and issue #1213 (results) | Replay-pressure soak of the protocol 7 candidate against the regular train. |
| Draft branch | PR #216 at `1b5a92f13ca7e23605150aa66fd795a36a7ae8f1` | Evidence only. Future comparisons must pin its head. |
| Historical comparison | [Cost-accounting reconciliation](../casper/design/cost-accounting-cbc-fv-reconciliation.md) | Review evidence at named revisions, not current authority. |
| Approved proposals | [FIPS](https://github.com/F1R3FLY-io/FIPS) | The protocol 7 FIP is under review. |
| Work tracking | [EPIC-028](../ToDos.md#epic-028-cost-accounting-direction-and-reference-authority) | Tasks, acceptance criteria, and open approvals. |

Branch-only references name the repository, full revision, and path. An external proposal reference names its identifier, revision, approval record, and applicability.

## Task sequence

```mermaid
flowchart LR
    A[TASK-028-1 Sources and reference ownership] --> B[TASK-028-2 Three-position comparison]
    B --> C[TASK-028-3 Funding and signature contract]
    B --> D[TASK-028-4 Completion and work bounds]
    C --> E[TASK-028-5 Maintainer disposition]
    D --> E
    E --> F[TASK-028-6 Canonical documentation]
```

The task acceptance criteria live in EPIC-028. The source record above is input to TASK-028-1 and TASK-028-2. It does not complete them.

## Proposed D-12 extension

[D-12 section 10](../casper/design/decision-ledger/12-deploy-cost-limits.md#10-provisional-direction-follow-up) records the follow-up scope.

The rejected cost-field removal remains the recorded decision. This plan does not approve shared funding, compound-seal payment, or owner funding as Casper rules.

A future extension or separate decision needs the ledger's required approvals. The approved protocol 7 FIP, when it exists, needs an explicit mapping to each affected Casper rule.

The disposition must keep economic authorization, execution completion, signature authority, replay correctness, and physical work bounds separate. Unresolved items keep named owners and blockers.

## Language integration decisions

Use the [qualification plan](f1r3lang-integration.md) to compare implementations.
D24 assigns the full charge to each component. D25 assigns a single payment to a joint wallet funded at block start.
Record the starting balances, signatures, insufficient-funds outcome and settlement for both cases.
The Casper mapping remains subject to the D-12 disposition. EPIC-028 records that decision separately from build results.

## Completion gates

- The source record identifies exact sources, owners, authority scope, and revision status.
- The comparison covers the design reference, the ledger decisions, the implemented release-train state, and the pinned draft branch.
- The funding and signature contract states the signed object, authorized action, payer, settlement, and replay obligations, including multi-wallet funding.
- The execution contract separates stored continuations from active runs, and the order floor from state finality.
- The evidence plan covers failures, exhaustion, shared funding, later continuation firing, voided blocks, and repeated settlement or replay.
- Maintainers record an approval, rejection, or deferral for each proposed change under the applicable decision process.
- Canonical references and glossary links match those dispositions without silently replacing historical decisions.

Documentation completion is not implementation acceptance or protocol activation.

## Cross-repository records

R1, the Casper Protocol 7 FIP under review:

```yaml cross-reference
reference:
  purpose: evidence
  repository: https://github.com/F1R3FLY-io/FIPS
  checkout: ../../../FIPS
  revision: 87e93b3b41a960bdb98c882dde7dd2e4235eb5b8
  path: under-review/2026-11-25-Casper-Protocol-7/2026-11-25-Casper-Protocol-7.md
  url: https://github.com/F1R3FLY-io/FIPS/blob/87e93b3b41a960bdb98c882dde7dd2e4235eb5b8/under-review/2026-11-25-Casper-Protocol-7/2026-11-25-Casper-Protocol-7.md
```

R2, f1r3lang Cost Accounting, version 1.0:

```yaml cross-reference
reference:
  purpose: evidence
  repository: https://github.com/F1R3FLY-io/publications
  checkout: ../../../publications
  revision: 003fd75d885e152915735110a5787dfd643f920c
  path: cost-accounting/f1r3lang-cost-accounting.pdf
  url: https://github.com/F1R3FLY-io/publications/blob/003fd75d885e152915735110a5787dfd643f920c/cost-accounting/f1r3lang-cost-accounting.pdf
```

R3, the stall-loop design, revision 2:

```yaml cross-reference
reference:
  purpose: evidence
  repository: https://github.com/F1R3FLY-io/publications
  checkout: ../../../publications
  revision: 0b3255fc83be09c6210e9902dbfc495366b72115
  path: cost-accounting/stall-loop-design.pdf
  url: https://github.com/F1R3FLY-io/publications/blob/0b3255fc83be09c6210e9902dbfc495366b72115/cost-accounting/stall-loop-design.pdf
```

R4, the finalizer response to stall-loop section 5.10.1:

```yaml cross-reference
reference:
  purpose: evidence
  repository: https://github.com/F1R3FLY-io/publications
  checkout: ../../../publications
  revision: 0b3255fc83be09c6210e9902dbfc495366b72115
  path: cost-accounting/stall-loop-design-5-10-1-response.pdf
  url: https://github.com/F1R3FLY-io/publications/blob/0b3255fc83be09c6210e9902dbfc495366b72115/cost-accounting/stall-loop-design-5-10-1-response.pdf
```
