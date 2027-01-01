# D-09 Slashing Authorization, Evidence Identity, and Neglect

**Status.** Ratified with modifications 2026-09-16 by jeffrey-l-turner, with dylon and spreston8. Proof: [ratification meeting record](https://github.com/F1R3FLY-io/f1r3node-rust/pull/390#pullrequestreview-5227717933).

**Superseded in part.** Verified defects led to these changes after ratification. Honest validators that saw an equivocation in opposite orders rejected each other's slashes, and a late fork escaped slashing.

- The rejected-slash recovery loop is removed.
- Activation-epoch protection is removed. An equivocation is slashable while its sender holds stake, bonded or in withdrawal quarantine.
- The pair-evidence wire form is adopted now. A slash carries both blocks' commitments, ordered by hash and bound to the shard and chain.
- Authorization reads only that evidence and the stake a slash can take at the block's floor, never the receiver's invalid flags.

The neglect policy and inactive economic neglect slashing stand. [Consensus Protocol](../../CONSENSUS_PROTOCOL.md) section 9 describes the current rules. This entry needs re-ratification.

**Kind.** Protocol.

**Sources.**

- dev [Consensus Protocol](../../CONSENSUS_PROTOCOL.md) section 9, [slashing specification](../../theory/slashing/slashing-specification.md) sections 4, 8, and 9, [`formal/rocq/slashing/`](../../../../formal/rocq/slashing), [`formal/tlaplus/slashing/`](../../../../formal/tlaplus/slashing).
- PR #216 DR-3, DR-7, DR-8, DR-18, `slashing-specification.md` sections 8, 9, and 15, `slashing_authorization.rs`, rules R-ADMISSION-CLOSURE, R-EVIDENCE-TRAVERSAL, R-EVIDENCE-CANONICAL, models `ObjectiveEquivocation.tla`, `ObjectiveEvidenceAuthorization.tla`, `CertifiedRejectionDependency.tla`, `TwoLevelSlashing.tla`, `SlashFlowProofs.tla`.

## Decision (2026-09-16)

**Ratified position.** The current `dev` slashing truth table, the rejected-slash recovery loop, activation-epoch protection, and the neglect policy are preserved. Canonical evidence reconstruction stays supplementary until its equivalence with the recovery loop is proved. Economic neglect slashing stays inactive. The Rust-to-Scala bisimilarity anchor is retained.

**Effect on this entry.**

- Option B is adopted in part. Option A is not adopted.
- Sub-decision 9.1 is not adopted as authority. The rejected-slash loop stays the rule. The canonical scan is supplementary evidence until the equivalence in open question 1 is proved.
- Sub-decision 9.2 is preserved as the `dev` activation-epoch rule. The `(key, bond generation)` lifetime identity and the pair-evidence wire form wait for protocol 7.
- Sub-decision 9.3 is ratified. Level 2 stays inactive. The PR #216 protocol text still needs its correction.
- Sub-decision 9.4 is decided under D-11.8. The bisimilarity theorems stay in the gated assumption check. DR-8 is not adopted. `MC_SlashFlow` stays in the gate under D-11.3.
- Open question 1 is the required equivalence proof. Open question 2 waits for protocol 7.

**Edits that follow.** No `dev` specification edit. On `feature/cost-accounted-rho`, `Bisimulation.v` and the two-theorem assumption check return, and the protocol document neglect sentence is corrected.

## Decision (2026-11-30): conformance forgery of block-state offences

**Status.** Ratified 2026-12-01 by jeffrey-l-turner. Proof: [approving review comment](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1227#pullrequestreview-6132797956).

- Amendment 1 (2026-12-01, after review): the rule for `InvalidTransaction` applies only to a forged block that passes the block-summary checks. Ratified 2026-12-01 by jeffrey-l-turner. Proof: [approving review comment](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1227#pullrequestreview-6133844812).
- Amendment 2 (2026-12-01, after review): a fixture with copied or invented state hashes must expect `InvalidTransaction` only when validation reaches the state-hash comparison. Other checks can give their own verdict first. Ratified 2026-12-01 by jeffrey-l-turner. Proof: [approving review comment](https://github.com/F1R3FLY-io/f1r3node-rust/pull/1227#pullrequestreview-6137288145).

**Context.** On `dev` (`d7b4feb0f`), `validation_dispatcher.rs` validates a received block in this order:

1. The block summary (`Validate::block_summary`).
2. The checkpoint (`validate_block_checkpoint`). The node computes the pre-state from the parents and compares it with the block's pre-state hash. If the two are different, the node does not replay the deploys and rejects the block as `InvalidTransaction`. Next, the node compares the rejected deploys of the merge with the block's rejected deploys. A difference gives `InvalidRejectedDeploy`, before any replay.

   A replay that fails, or that does not give the block's post-state, gives `InvalidTransaction`. A replay can fail for reasons other than state hashes, for example a cost mismatch.
3. The bonds cache (`Validate::bonds_cache_from_floor`). A mismatch gives `InvalidBondsCache`.

The bonds check runs only when the checkpoint passes.

**Evidence.** The fixture is the test case `test_rejected_offences_do_not_punish[bonds-and-not-an-equivocation]` in `integration-tests/test/tests/custom/test_slash.py` at system-integration commit `bad449715b44af32de5b5746448116cdac391005`. Its `_next_block` function built a block whose bonds field halves the sender's stake. The function copied the parent's pre-state and post-state hashes into the block and added a new deploy. In a local run with the subprocess provider, a node at `dev` `d7b4feb0f` rejected the block as `InvalidTransaction` after a pre-state mismatch, not as `InvalidBondsCache`.

The description of system-integration PR #210 records this result. System-integration commit `9c9ed4bb1b7cd8901019b921145bd422030ae27d` replaced the fixture.

The block hash was correct. In the local runs against `dev` `d7b4feb0f`, 409 of 409 received blocks matched the hash that the SDK computed. The Verification section of pyf1r3fly PR #17 records this count. The test reached the checkpoint, not the bonds check.

**Ratified position.**

- The node validation order (block summary, checkpoint, bonds cache) does not change. This decision does not require a node change.
- Some conformance tests expect a verdict from a check after the checkpoint, for example `InvalidBondsCache`. Such a test must forge its block from a real block with correct state hashes. The test changes only the field under test, then calculates the block hash again and signs the block again.
- A forged block can have copied or invented state hashes. A test of such a block tests the checkpoint, not the intended check. Such a test must expect `InvalidTransaction` when validation reaches the state-hash comparison: the pre-state comparison, or the post-state comparison after replay. Otherwise it must be removed. This rule covers fixtures that test a state-hash mismatch. It does not describe every cause of `InvalidTransaction`.
- A forged block that fails an earlier check gets the verdict of that check. For example, a wrong sequence number fails in the block-summary checks, and a different set of rejected deploys gives `InvalidRejectedDeploy` in the checkpoint.
- The method in system-integration: the offending validator proposes a real block while all its peers are paused. The test gets the block over P2P, changes only the bonds field, and signs the block again. The offending validator stays paused, so no node receives the real block. A node that received both blocks would see an equivocation at that sequence number. The other honest nodes judge the forged block.
- Scope: protocol 1, which system-integration sets in its node configuration (system-integration commit `fc433ccd`). On protocol 7, offences become v6 evidence. Protocol 7 variants are a separate follow-up.

**Effect on this entry.** No D-09 sub-decision changes. This section records a conformance rule for slashing and offence tests, and the node behavior that the rule depends on.

## Proposed amendment (2026-12-11): recovery lines and false recovery commitments

**Status.** Proposed. Not ratified.

**Context.** A validator that loses its volume and its signing record recovers from the commitments of its peers (`recovery.rs`). Its recovery block can have the same sequence number as a block that it signed before the crash. A committer that commits to a block lower than a block it already had breaks the recovery protocol.

**Proposed position.**

- **Recovery lines.** Two blocks of one sender part where they name one previous block. They are on different lines of the sender, and they are no equivocation, when they carry different recoveries: one block carries a recovery and the other carries none, or the two recoveries have different recovery ids. The DAG and slash authorization apply this rule to the same two blocks. A slash shows the statements of each block in its evidence (`EvidenceLink`), so authorization still reads only the evidence.
- **False recovery commitment.** A slash can carry a second kind of evidence: a block whose new recovery commitment names a block of its target below a later block on the target's chain, which the committer had. The committer's previous block cited the later block, or the floor of the committing block finalized it. The evidence contains the committing block and its previous block with their statements, the cited entry or the parent path from the floor, and the target's chains down to where they meet. Each link is a hash that a signed block commits. Authorization reads only the evidence (`liar_proven_by`).
- A restated commitment is not evidence. An honest committer restates its commitment after the floor moves past it.
- Authorization is not wider than validity. A block whose commitment the evidence shows false is invalid on every node.
- The slash takes the stake of the committer through the same PoS method as an equivocation. A block slashes each offender at most one time.

**Requirement.** FIP 24, `@metaweta`: a node that finalized the later block and attested that the latest block was earlier must be slashed.

## 1. Question

What authorizes a slash deploy, what identifies the offender, and does a validator that neglects known equivocation lose stake?

## 2. Position on dev

- Honest validators emit a `SlashDeploy` from their `invalid_latest_messages`. Only bonded validators with non-zero stake can be slashed.
- **Rejected-slash recovery.** A slash issued in one parent can lose the merge. The proposer runs `compute_parents_post_state`, deduplicates rejected slashes by invalid block hash, and re-issues each survivor under its own identity. PoS idempotency makes the re-issue safe.
- The slash RNG seed is `(validator, sequence, invalid_block_hash)`.
- **Two-level slashing.** Level 1 loses the entire stake. Level 2, the neglect case, rejects the block. The stake penalty is inactive. The neglect verdict is view-relative, so it is demoted from evidence minting until shown admission-order-free. This is the slashing-specification amendment of 2026-08-24.
- The headline correctness claim is a Rust to Scala bisimilarity theorem. `main_bisimilarity_theorem` and `main_bisimilarity_strong` are in the CI assumption check. `MC_SlashFlow` is in the TLA+ gate.

## 3. Position on PR #216

- **Canonical reconstruction.** Before assembly the proposer computes the canonical pre-state from its parents. `prepare_slashing_deploys` scans durable objective sibling pairs first, then the unary invalid-block evidence index, and authorizes candidates against the bond map of that pre-state. At most one candidate per `(offender, activation epoch)`. A merge-rejection record is diagnostic evidence, never authorization.
- **Objective evidence.** An objective sibling pair is two distinct blocks with one sender and sequence number in one validator lifetime. It is independent of local invalid flags. Both hashes are dependencies. The pair seed sorts both hashes so arrival order cannot change it.
- **Validator lifetime.** A validator incarnation is `(key, bond generation)`. Generation changes only after a completed withdrawal and a fresh bond. Evidence for one generation cannot slash another. Evidence outside the current activation epoch cannot be relabeled current.
- **R-ADMISSION-CLOSURE.** A block waits until metadata exists for every evidence hash in its causal closure. A mutable receiver-local tracker cannot satisfy a dependency.
- **Neglect.** Section 8 of the slashing specification becomes a counterfactual analysis. The current protocol rejects a neglecting block and mints no economic evidence. `TwoLevelSlashing.tla` keeps an `EconomicNeglectSlashing` constant set to FALSE in the normative configuration. The PR #216 protocol document nonetheless says a neglecting validator also loses stake.
- **DR-8.** The Rust to Scala bisimilarity theorems are removed. `Bisimulation.v` is deleted. The assumption check names `main_slashing_algorithm_correct`. `MC_SlashFlow` moves to an exhaustive tier. `MC_SlashFlowRedeem` and TLAPS proofs gate instead.
- **DR-3, DR-7, DR-18.** Two-effect slashing with quarantine and redemption, redemption authority by PoS multisig, and Burned as a terminal state. These are economic layer decisions and stay out of this ledger's scope.

## 4. Divergence

| Aspect | dev | PR #216 |
|---|---|---|
| Authorization source | Own invalid latest messages plus merge-rejected slash hints | Canonical evidence scan against the merged pre-state |
| Merge-rejected slash | Re-issued as new authority | Diagnostic only. Persisted evidence reconstructs the candidate. |
| Offender identity | Validator key | `(key, bond generation)` plus activation epoch |
| Evidence shape | Unary invalid block hash | Objective sibling pair first, unary fallback |
| Level-2 penalty | Inactive, demoted pending re-promotion | Inactive by constant. Protocol document text contradicts this. |
| Correctness anchor | Bisimilarity with Scala | `main_slashing_algorithm_correct` |
| Gate | `MC_SlashFlow` | `MC_SlashFlowRedeem` plus TLAPS |

## 5. Options

- **A. Adopt canonical reconstruction, lifetime identity, and objective evidence. Keep level 2 inactive. Accept the new correctness anchor.**
- **B. Adopt canonical reconstruction and keep the bisimilarity anchor until a replacement statement is accepted.**
- **C. Keep dev.**

## 6. Unification proposal

Adopt option A for authorization, identity, and neglect. Treat the correctness anchor as a governance sub-decision under entry D-11.

**9.1, authorization from canonical evidence.** Ratify. A merge-rejection record is not consensus authority. Deriving the slash from persisted evidence and the merged pre-state follows principle P2 and removes the dependence on a proposer's own tracker.

**9.2, validator lifetime.** Ratify the identity principle. Binding evidence to a bond generation prevents stale evidence from slashing a rebond. The wire form of pair evidence depends on D-01.

**9.3, neglect penalty.** Ratify that level 2 stays inactive. Both branches agree in substance. The PR #216 protocol document must be corrected before the row flips.

**9.4, correctness anchor.** Deferred to D-11. Removing a gated proof needs a named replacement and a maintainer decision on whether the Scala reference remains the specification anchor.

## 7. Ratification checklist

- 9.1: `ObjectiveEvidenceAuthorization.tla` and `CertifiedRejectionDependency.tla` in the gate list. A regression where a parent slash loses the merge and the canonical scan reconstructs it.
- 9.2: the epoch and generation filtering examples from the slashing specification section 15.
- 9.3: the corrected protocol document text on PR #216.
- After ratification, replace the protocol section 9 flow and recovery text, and the slashing specification sections 3 and 8.

## 8. Open questions

1. Does the canonical scan reproduce every slash that the rejected-slash loop reproduces today? The sources claim equivalence in intent, not by test.
2. Does the pair evidence change the `SlashDeploy` wire shape, and does that change wait for protocol 6?
