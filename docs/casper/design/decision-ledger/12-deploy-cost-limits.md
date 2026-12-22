# D-12 Deploy Cost Limits: Removal of phloLimit and phloPrice

**Status.** Rejected 2026-09-16 by jeffrey-l-turner, with dylon and spreston8. Proof: [ratification meeting record](https://github.com/F1R3FLY-io/f1r3node-rust/pull/390#pullrequestreview-5227717933).

**Kind.** Protocol and economics boundary. The removal changes a block-validity rule and the client deploy contract.

**Follow-up status.** Section 10 is a proposed documentation follow-up, recorded 2026-10-14. It does not amend the Decision section.

**Sources.**

- dev [Consensus Protocol](../../CONSENSUS_PROTOCOL.md) section 4 step 8, [cost model](../../../rholang/13-cost-model.md), [deployment workflow](../../../rholang/18-deployment-workflow.md), and `models/src/main/protobuf/CasperMessage.proto`.
- PR #216 decision records DR-5, DR-9, DR-11, DR-13, DR-27, DR-28, and DR-31.
- PR #216 `cost-accounting-impl/d3-replace-phlo-with-tokens.md`, `cost-accounting-impl/deploy-envelope-v6-1.md`, `cost-accounting-impl/wd-d2-acceptance-gate.md`, `cost-accounting-migration.md` sections 3.2 and 8.4, and `cost-accounting-linear-logic.md` section 3.3.

## Decision (2026-09-16)

**Decision.** The removal is rejected. Protocol 7 requires both `phloLimit` and `phloPrice`. Their signed consensus fields, prepayment, refund, exhaustion, minimum-price validation, protobuf tags, and APIs are preserved. Token accounting can add a FIP-approved validity layer. It cannot replace either field. Multi-wallet funding requires a separate normative mapping.

**Effect on this entry.**

- Option C is adopted. Options A and B are rejected.
- The `dev` deploy contract in section 2 stays the rule. Validation step 8 keeps the minimum-price rule. Wire tags 7, 8, and 15 stay assigned.
- Condition 1, multi-wallet funding, moves to the separate normative mapping. Condition 2, transfer of funding authority, stays unspecified and stays outside the deploy contract. Condition 3, client exposure, is answered. `phloLimit` bounds the loss.
- Sub-decision 12.4 is not ratified. Any apportionment rule belongs to the separate mapping.
- Open question 1 is answered by `phloLimit`. Open question 2 is moot. Open questions 3, 4, and 5 move to the separate mapping.
- The review finding in section 4 stands as history.

**Edits that follow.** No `dev` specification edit. On `feature/cost-accounted-rho`, the fields, the validation rule, and the client contract return before that branch merges into `dev`. The token validity layer needs its own FIP and its own row.

See [Execution and Resource Authorization](../../execution-and-resource-authorization.md#accounting-versus-resource-protection) for the distinction between funding authority, economic cost units, and physical work bounds.

## 1. Question

Why did PR #216 remove the per-deploy `phloLimit` and `phloPrice` fields, what replaces their functions, and which of those replacements has a specification?

This entry also answers a review question raised on this PR. The question states that the two fields were removed primarily because of a missing specification. The missing part is how the fields behave when several wallets fund one execution. It also covers the case where ownership of a process moves from one owner set to another.

## 2. Position on dev

A deploy carries `phloLimit` and `phloPrice`. The deployer prepays `phloLimit * phloPrice`. Unused phlogiston is refunded after execution. When execution exhausts the limit, the node rolls back the deploy and charges the full prepayment.

Block validation step 8 requires that the phlogiston price meets the shard minimum. The `Validate::phlo_price` rule enforces it. One deployer key signs and funds each deploy. Dev has no cosigner concept and no shared-wallet funding.

## 3. Position on PR #216

The branch removes both fields and reserves their wire tags. Three decision records give the reasons.

- **DR-9.** The cost-accounting paper replaces phlogiston with signature-indexed tokens. Cost is one token per atomic COMM. The acceptance gate is the only enforcing cost authority. The per-operation gas table stays as diagnostic telemetry. A bridging lemma between the two models was rejected because the paper does not bound per-COMM operation cost.
- **DR-5.** The precharge and refund machinery is unnecessary once acceptance commits resources by a linear proof.
- **D3, OD-4.** The multi-signer field `Cosigner.phlo_share` is deleted outright. The record states that no construct in the paper maps to it. Per-component spend is the effective-supply closure, not a share field.

The functions of the two fields move to three places.

| Old function | Replacement on PR #216 | Source |
|---|---|---|
| Finite execution bound chosen by the client | Capacity derived from authenticated supply after the fixed fee. DR-31 records that the first replacement, an unbounded budget, was wrong. | DR-31, D3 OD-1 |
| Price per unit | A fixed fee `F(a)` per selected payer lane. `min_phlo_price` stays as an ingress economic floor and no longer gates block validity. | D3 D.5, `wd-d2-acceptance-gate.md` |
| Prepayment and refund | Reservation at admission, settlement of realized cost, one atomic SystemVault transition. | DR-28, envelope section "RevVault funding and settlement" |

Multi-wallet funding has a specification on the branch. The funding authority is the composition of the selected members' ground authorities. Each selected lane `a` must satisfy `B_A(a) + B_Q(a) + F(a) <= Σ(a)`. One payer cannot rescue an underfunded lane. Two cosigner sets that share a wallet draw it down through one live residual ledger in canonical order. DR-28 added that ledger after a red-team finding of cross-group over-admission.

Apportionment across wallets has an implementation and a directive, but no normative rule. The branch defines a trait `ApportionmentPolicy` in `rholang/src/rust/interpreter/accounting/resource_logic.rs`. Its contract has three parts.

The policy is a pure function of the group shape and the demand. It settles exactly the demanded units when the pools can fund them. It never overdraws a pool. The trait comment names the settlement debit as consensus state that replay recomputes.

The built-in policy `DefaultApportionment` drains the jointly owned combined pool first. It then debits the two component wallets by the same amount for the remainder. The comment cites a directive of 2026-06-15 that cost is balanced across all wallets. The balance means each wallet pays an equal amount, not that the demand is halved. One unit of compound authority consumes one unit from every cosigner. A separate flat-fee policy draws the fee from the combined pool first and then from one component only.

The group shape is binary at the top level. A fold of three or more signatures presents as one compound with a left side and a right side. No policy today addresses more than two component wallets directly. The policy is a Rust value, not a wire field. Every validator uses the same default, and no envelope field selects a policy.

Transfer of funding authority has no specification on the branch. The linear-logic document describes the lollipop connective as a capability that delegates authorization. The migration document lists delegated metering as achievable in user space and not formalized. DR-27 finding F-A separates the capability connectives from the funding signature at ingress. The funding grammar is ground, quote, and composition only.

## 4. Review finding

The review question is partly supported and partly not.

- **Supported.** The scalar fields have no defined meaning once several wallets fund one deploy. The branch found no construct for a per-signer share and deleted it. The branch also found that a static per-group supply read admits combined demand above a shared wallet, and it repaired that with a live ledger. Both facts show that multi-wallet funding needed new semantics that the old fields could not carry.
- **Supported.** Transfer of funding authority between owner sets is not specified. The branch keeps it out of the funding path rather than specifying it.
- **Not supported as the primary cause.** The decision records give the primary cause as adoption of the paper's token model. DR-9 and DR-5 remove the fields because the enforcing cost authority moved to the acceptance gate. The specification gaps are consequences the branch met while implementing that decision, and it recorded them as such.

The protocol document on PR #216 keeps the sentence that the phlogiston price meets a minimum in validation step 8. D3 section D.5 says the block rule was removed and the floor stays at ingress only. The two statements disagree.

## 5. Divergence

| Aspect | dev | PR #216 |
|---|---|---|
| Client-declared execution bound | `phloLimit` | None. Capacity is supply minus fee. |
| Price | `phloPrice`, minimum enforced in block validation | Fixed fee per lane. Minimum enforced at ingress only. |
| Prepayment | `phloLimit * phloPrice`, refund of the unused part | Reservation at admission, settlement of realized cost |
| Funding parties | One deployer key | Selected members of a signed policy, one lane each |
| Shared wallet across deploys | Not possible | Live residual ledger in canonical order |
| Transfer of funding authority | Not possible | Not specified. Capability connectives are separated from funding. |
| Apportionment across wallets | One wallet | Combined pool first, then equal amounts from each component. A pluggable trait with no wire parameter. |
| Wire | Fields present | Tags 7, 8, and 15 reserved |

## 6. Options

- **A. Ratify the removal at the protocol-6 boundary with the three replacements.** The client bound, the fee, and the settlement rule become the normative deploy contract.
- **B. Ratify the removal but require a client-declared cap on top of supply.** The cap bounds the deployer's exposure to one deploy. It needs a multi-wallet split rule, which is the gap the branch found.
- **C. Keep the dev fields.** Reject the token model for deploy admission.

## 7. Unification proposal

Adopt option A at the protocol-6 boundary, with three specification items as conditions.

1. **Multi-wallet funding.** Write the per-lane bound, the no-rescue rule, and the live residual ledger as normative rules in the finalized-floor or deploy-occurrence specification. The branch implements them and models them. The protocol document does not state them.
2. **Transfer of funding authority.** State in the protocol document that funding authority does not transfer inside a deploy. Delegation is a user-space pattern over signature channels. If a later change formalizes it, that change needs its own row.
3. **Client exposure.** State what bounds a deployer's loss on one deploy. On the branch the bound is the selected purse balance after the fee. A maintainer must decide whether that bound is acceptable or whether option B is required.

**Sub-decision 12.4, apportionment policy as a future parameter.** Record the apportionment rule as a decision, and reserve room for a client-selected policy. Three candidates exist. The first is the current balanced draw. The second is a sequential draw that exhausts one wallet before the next, in a stated order. The third is a proportional draw by balance.

Each candidate must meet the trait contract: pure, conserving, and never overdrawing.

A client-selected policy changes the settlement debit. It must therefore be part of the signed intent that `DeployIdV6` commits. It must ratify with D-01 as a protocol-6 wire change. Until then the default is the only policy, and the specification must say so.

Correct the validation step 8 sentence on PR #216 so it matches D3 section D.5.

This entry follows principle P2. Admission derives from authenticated on-chain supply, not from a client-declared number that validators cannot check against custody.

## 8. Ratification checklist

- The three specification items above exist as normative text.
- The DR-28 cross-group regression and the envelope negative cases are in a gate.
- The `min_phlo_price` ingress floor is documented in the node API reference as an ingress rule, not a consensus rule.
- 12.4: the default apportionment rule is stated as normative text. The policy trait contract is stated as the admission rule for any future policy.
- After ratification, update the Consensus Protocol sections 2 step 4, 4 step 8, and 10, and the Rholang cost-model and deployment-workflow documents.

## 9. Open questions

1. Does any client-side control bound the cost of one deploy after `phloLimit` is gone? The sources name none.
2. The read-only API fields `phloPrice` and `phloLimit` still appear in the OpenAPI schema on PR #216. Are they removed, or reported as zero for legacy deploys?
3. Does the `min_phlo_price` floor apply to each selected lane or to the deploy as a whole?
4. How does the balanced policy apply to three or more selected wallets? The shape is then a nested fold. The sources define the draw for a left side and a right side only.
5. If a client selects a sequential policy, who states the wallet order, and does the order survive a change of the selected subset?

## 10. Provisional direction follow-up

**Status.** Proposed follow-up. No new accounting or execution rule is ratified here.

**Tracking.** [EPIC-028](../../../ToDos.md#epic-028-cost-accounting-direction-and-reference-authority).
The [direction plan](../../../plans/cost-accounting-direction.md) records reference locations, evidence gaps, owners to establish, and completion gates.

### 10.1 Provisional conclusion

The [direction plan](../../../plans/cost-accounting-direction.md#source-record) pins f1r3lang Cost Accounting 1.0 as the current design reference. The stall-loop design, revision 2, is historical evidence.

That design keeps `phloLimit` and `phloPrice`, with one price for both of its charges. It agrees with the Decision section above. Its answers to the questions in section 10.2 are design answers, not ledger decisions. The plan records the answer, the release-train state, and the open disposition for each question.

An active run ends within its block. Stored code can fire in a later run, and the design charges its seal owner for that firing. Payment or additional signatures do not establish correct execution, replay equivalence, termination, or finality.

The protocol 7 FIP is under review (FIPS PR #23), not approved. Multi-wallet funding, including compound seals and owner funding, still needs the separate normative mapping that the Decision section requires.

### 10.2 Questions for a future decision

| Topic | Required clarification | Task |
|---|---|---|
| Funding unit | Does funding attach to a deploy, COMM, execution fragment, or block? | TASK-028-3 |
| Signature scope | Which object and action do deployer, payer, cosigner, owner, proposer, and validator signatures authorize? | TASK-028-3 |
| Combined conditions | Are funding and signatures alternatives, combined conditions, or separate obligations? | TASK-028-3 |
| Continuation funding | Who pays when a later deploy enables a stored continuation? | TASK-028-3 |
| Shared settlement | How do reservations, failure, exhaustion, refunds, and repeated settlement affect each payer? | TASK-028-3 |
| Execution boundary | Does an evaluation finish enabled reductions, or can active work stop and resume across blocks? | TASK-028-4 |
| Replay and publication | What state, receipts, and deterministic rules govern any proposed execution fragment? | TASK-028-4 |
| Physical bounds | What bounds work within a COMM, native calls, storage, replay, and concurrent execution? | TASK-028-4 |

A stored receive awaiting a later message is not proof of paused active execution. A block that records settlement is not necessarily the payment unit.

### 10.3 Reference authority and disposition

The [reference registry](../../../plans/cost-accounting-direction.md#reference-locations-and-ownership) separates canonical explanations, historical comparisons, candidate documents, and external approval sources.

TASK-028-2 compares the original proposal, recorded requirements, and a pinned current candidate. TASK-028-5 obtains maintainer dispositions before TASK-028-6 publishes accepted rules.

The existing Decision section remains in force for this record. The follow-up does not approve cost-field removal, shared funding, or partial execution.

Any amendment needs linked approval under the [ledger's authority rules](./README.md#21-ratification-authority-and-proof). An applicable approved FIP needs an explicit mapping to affected rules.

Documentation completion does not establish implementation acceptance or protocol activation.
