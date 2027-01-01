# Research Notes: Proof-Directed Consensus Extraction

- **Status:** draft for maintainer review. Created on 2026-12-30; revised the same day after reading the F1R3FLY publications more carefully. No story or epic assigned.
- **Extends:** the [replication boundary design](../replication-boundary.md) and the [CbC verification tiers](../../cbc-verification-tiers.md) document.
- **Companion documents:** [adapter interface](./01-adapter-interface.md), [extraction infrastructure](./02-extraction-infrastructure.md).
- **Vocabulary:** [docs/Glossary.md](../../Glossary.md), [semitopology glossary](../../semitopology/GLOSSARY.md), [Casanova glossary](../../casanova/GLOSSARY.md), [Cordial Miners glossary](../../cordial-miners/GLOSSARY.md), [Casper glossary](../../casper/GLOSSARY.md).

---

## 1. Purpose

This note captures the state of the research into a proof-directed extraction pipeline that would let the node run any state machine replication (SMR) mechanism for which a safety proof and an (almost-sure) liveness proof can be given. It records:

- The proposal that an outside correspondent drafted on 2026-12-29 for formalizing Casanova and ensemble delay against the F1R3FLY proof system.
- The F1R3FLY publications that the correspondent cites, read in full for this note.
- What the repository already contains that the proposal connects to.
- What the repository does not yet contain.
- The reference papers that would anchor the work.
- The open questions that a maintainer must resolve before the proposal becomes a plan.

It is a research note, not a decision. The [adapter interface](./01-adapter-interface.md) document records what any protocol would have to supply, and the [extraction infrastructure](./02-extraction-infrastructure.md) document records what toolchain would be needed to produce those supplies from proofs.

---

## 2. Objective of the parent program

The user stated the objective as follows:

> Pull out CBC Casper as the single consensus layer, and allow any consensus algorithm for which we can generate a proof of safety and (almost-sure) liveness. CBC Casper, Cordial Miners, Avalanche, and Casanova should all implement the necessary interface.

This objective overlaps the existing [replication boundary design](../replication-boundary.md) in three ways and extends it in three ways.

**Overlaps.**

1. Pulling CBC Casper behind a boundary is already EPIC-025 (TASK-025-1 through TASK-025-8). PR #651 moves CBC Casper behind `ConsensusAdapter`; TASK-025-3 adds the semantic `ReplicationMedium` trait.
2. Four mechanisms are already in scope: CBC Casper, the RGB peer clique, Casanova, and Cordial Miners (replication boundary design §4).
3. Section 16 of the replication boundary design proposes a `CoalitionStructure` type over [semitopology](../../semitopology/GLOSSARY.md#semitopology), parameterized on the medium.

**Extensions.**

1. **Avalanche is new to the mechanism list.** The replication boundary design lists four mechanisms. Avalanche is not one of them. The F1R3FLY research targets Snowman⋄, a partially synchronous Snowman variant; see [§3.7](#37-avalanche-snowman-via-the-graded-where-clause).
2. **Proof-carrying operation.** The existing boundary accepts [mechanism evidence](../../Glossary.md#mechanism-evidence) as opaque bytes. The parent program requires that each `FinalityEvent` carry a finite, independently checkable proof structure, and that the medium's safety theorem (and, where applicable, its almost-sure liveness theorem) be kernel-checked. The [extraction infrastructure](./02-extraction-infrastructure.md) document records what this would take.
3. **Deterministic versus probabilistic safety.** Snowman⋄ safety is probabilistic (a finite risk budget `ε`), not deterministic. CBC Casper, Casanova, and Cordial Miners safety is deterministic. A proof-carrying boundary must decide whether a shard admits a probabilistic safety proof as a finality witness at all. The F1R3FLY Case Studies paper says a deterministic host contract **must reject** a merely probabilistic safety proof.

---

## 3. The F1R3FLY proof architecture

The correspondent proposed a five-calculus architecture. The F1R3FLY publications record a four-calculus architecture in AX-CN01; the correspondent's P calculus is the correspondent's own proposed addition. This section restates the architecture against the actual AX-CN01 §1 table.

### 3.1 The four AX-CN01 calculi

AX-CN01 names four calculi (§1 "Architecture: four distinct kinds of proof"):

| Layer | Judgment | Meaning (AX-CN01 §1) |
| --- | --- | --- |
| Base L | `A; Γ ⊢ u : P` | Constructive propositions about finite data or a parameterized actual trace |
| Ground D | `D; Γ ⊢ d : T` | Actual finite evidence: paths, exact closure, validity, primitive approval |
| Spatial K | `h; Γ ⊢ d : W_i(s_k A)` | A finite signed truth witness in one exact context |
| Process R | `Γ; Δ ⊢ P : Proc` | A restricted typed rho-style macro using actual linear capabilities |

K is "the signed spatial proof calculus" (AX-CN01 §4 header). The object calculus is "the accepted Gabbay–Zanolini-style finite indexed spatial fragment, not full quorum logic or a strategic-ability logic" (AX-CN01 §1). The three-valued value order is `f < b < t`, and signed judgments `W_i(+_k A)` and `W_i(-_k A)` carry positive and negative witnesses respectively. `+_b` does not establish definite truth; `-_t` is failure of definite truth; `-_b` is definite falsehood.

**Repository vocabulary note.** The [semitopology glossary](../../semitopology/GLOSSARY.md#coalition-logic) forbids "coalition logic" as a framework name. AX-CN01 is explicit that K is not full quorum logic and not a strategic-ability logic; it is a signed spatial fragment. Prefer "AX-CN01 K calculus", "the signed spatial proof calculus of AX-CN01", or (when the semitopology-level statement is enough) [witness function](../../semitopology/GLOSSARY.md#witness-function) and [actionable coalition](../../Glossary.md#actionable-coalition). Do not import "coalition logic" as repository vocabulary.

### 3.2 Correspondent's proposed P calculus

The correspondent proposes a fifth layer:

| Calculus | Responsibility |
| --- | --- |
| P — probabilistic trace reasoning | Independent random choices and almost-sure liveness arguments |

This is new. It is patterned after the probabilistic refinement in the F1R3FLY Case Studies Avalanche treatment, which attaches probability to the measure on operational traces rather than to witness truth values. The Case Studies paper explicitly warns that "a correctly checked randomized certificate is still a proof certificate, but the proposition being certified is materially different" from a deterministic proof. The P calculus is where that difference lives.

### 3.3 Casanova ground evidence

The D calculus would carry the following judgments for Casanova. The round-boundary formula and the [Fault Tolerant Majority](../../casanova/GLOSSARY.md#fault-tolerant-majority) threshold are both from the Casanova paper (arXiv:1812.02232).

| Judgment | Meaning |
| --- | --- |
| `ValidBlock(b)` | Authenticated, structurally valid block |
| `Ancestor(c, b)` | `c` is in the causal history of `b` |
| `ExactClosure(b, D)` | `D` is exactly the causal closure of `b`, including `b` |
| `Fork(u, b, c)` | Two incomparable blocks authored by `u` ([Casanova equivocation](../../casanova/GLOSSARY.md#equivocation)) |
| `Height(b, h)` | Local author-chain height of `b` |
| `Round(b, i, r)` | Derived conflict round for `b` in conflict domain `i` |
| `RoundStart(b, i, r)` | `b` opens round `r` of conflict domain `i` |
| `Attests(b, i, x, r)` | Round-specific attestation or opening vote |
| `EligibleObserver(b, i, r)` | `b` may witness an observation in round `r` |

Rounds derive from the author-chain height. For local offset `d` from the first round-0 block of the [conflict domain](../../casanova/GLOSSARY.md#conflict-domain), the round `r` satisfies `H_r ≤ d < H_{r+1}` with `H_r = r(r+3)/2`.

Votes derive from the parent closure with one of two rules. The first picks the [highest earlier lock](../../casanova/GLOSSARY.md#lock) and votes for its value. The second, when no eligible lock exists, picks the alternative with the minimum hash. Both rules require a reconstructible author chain and that the conflict is not already decided in the relevant history. The "no earlier lock" judgment must be a positive proof about an exact finite DAG, not merely a timeout.

**The reconstruction theorem.** Two validators that hold the same block and the same parent closure derive identical round and vote information. The extracted reconstruction function is then the authoritative vote procedure; explicit transmitted votes are checked caches of its output.

### 3.4 Casanova decisions as nested actionable coalitions

The correspondent observed that a Casanova decision is a [supermajority](../../cordial-miners/GLOSSARY.md#supermajority)-of-[supermajorities](../../cordial-miners/GLOSSARY.md#supermajority) structure, with the same outer shape as Cordial Miners super-ratification ([Cordial Miners ratifies](../../cordial-miners/GLOSSARY.md#ratifies)). This matches AX-CN01's `Co A := ∃_o □_m A` definition and its proof type (AX-CN01 §4.3):

```
W_i(+_t Co A) ≅ Σ_{J ∈ Q} Π_{j ∈ J} W_{h,j,J}(+_t A)
W_i(-_b Co A) ≅ Π_{J ∈ Q} Σ_{j ∈ J} W_{h,j,J}(-_b A)
```

For a Casanova decision in conflict domain `i`, round `r`, value `x`, the construction specializes to:

```
Observed(D, u, i, x, r)
    ≅ ∃ b ∈ D.
        author(b) = u
      ∧ EligibleObserver(b, i, r)
      ∧ Lock(C(b), i, x, r)

Lock(D, i, x, r)
    ≅ W(+_t Co Voted(D, _, i, x, r))

Decision(D, i, x, r)
    ≅ W(+_t Co Observed(D, _, i, x, r))
```

The crucial feature is that the inner lock is proved in **the observer block's own closure** `C(b_u)`, not in the receiver's larger current DAG. Later knowledge of equivocation cannot retroactively manufacture an observation that an earlier validator could not have made. The quorum frame is therefore indexed by the DAG on which the inner lock is proved. AX-CN01 §1 notes that its K rules work for any admitted finite frame of nonempty opens, so each nested occurrence can carry its own frame index. A checked transport theorem in L moves evidence across DAG extensions.

### 3.5 Ensemble delay

Ensemble delay is proposed as an admission policy for Casanova, not a new voting algorithm. Each validator holds a staging DAG and a voting DAG with `V ⊆ S`. Before the local opening of round `r`, the validator takes an early snapshot at `T_{u,r} - 2 w_r`, a late snapshot at `T_{u,r} - w_r`, and at `T_{u,r}` draws one private fair bit to select between them. The admitted snapshot determines the opening block's parent closure, from which the ordinary Casanova vote is computed. The schedule uses `w_r = floor(sqrt(r)) δ` with `δ` the block-production interval; this choice makes the snapshot separation grow without bound while remaining small against the round length.

**The snapshot-stability obligation.** External admission is suspended between the snapshots and the opening block, but the validator continues issuing its own blocks. The opening block's parent closure is therefore `V^- ∪ S_j`, where `V^-` is the voting DAG immediately before the opening and `S_j` is the selected snapshot. The almost-sure liveness argument requires that the two possible vote values (one per snapshot) are fixed before any honest validator draws its coin. Snapshot immutability is not sufficient; a separate proof must show that adjoining the self-authored blocks does not change the highest eligible voting lock or the minimum-hash fallback associated with either recorded snapshot. The correspondent sketches a constructive proof for the ballot-based scoring in the existing Go reference implementation; this proof has not been kernel-checked.

### 3.6 The probability layer

The correspondent proposes attaching probability to the measure on operational traces rather than to witness truth values. The random-effect contract has four obligations:

1. Exactly one draw per eligible honest validator per conflict round.
2. Conditional fairness of each draw.
3. Independence from other fresh honest draws.
4. Independence from the information available to the nonanticipating adversary before the draw.

Rholang nondeterminism — the race between matching communications — does not satisfy obligation 2 by itself. The extracted process must obtain its bit from a primitive or service whose probability contract has been justified separately.

The correspondent's companion artifacts carry a finite counting theorem: with three honest validators, `L_n` continuations of length `n` without a unanimous opening vote starting from credit `c` satisfy `(n + 14) L_n ≤ (14 + c) 8^n`, so `Pr(F_n) → 0` as `n → ∞`. The theorem is stated for the three-validator profile in the correspondent's TLA+ artifact and would need a general version for `n`-validator shards.

### 3.7 Avalanche: Snowman⋄ via the graded where-clause

The F1R3FLY Case Studies paper (`F1R3FLY_Consensus_Case_Studies.pdf`, titled "Cordial Miners and Avalanche: Proof-Carrying Consensus Case Studies", revised 2026-12-19) treats Avalanche-family protocols. The treatment is based on Meredith's "Quorum as a Where-Clause" paper (`quorum-note.pdf` in the same repository).

**Verification target.** Snowman⋄ (Buchwald, Buttolph, Lewis-Pye, Sekniqi — [arXiv:2501.15904v1](https://arxiv.org/abs/2501.15904v1)), Algorithms 2–3 and sections 6–8. The binary Snowflake⋄ precursor is the first extraction target. Fixed parameters: uniform draws with replacement, static `f < n/5`, equal weights, authenticated messages, source clock model. The Case Studies paper is explicit: "The original Avalanche DAG, Snowball, Snowman and deployed AvalancheGo are not interchangeable. Strong liveness requires separate treatment, e.g. Frosty. We do not assert correctness of any deployed version."

**The observation frame is a semitopology of slots, not validators.** Let `d = (p, e, i, s)` identify a correct observer, epoch, consensus instance and poll. The certified sampler draws a vector `S_d: [k] → Π` from the validator population `Π`. The index set is `[k] = {1, …, k}` — **positions, not distinct validators**. Introduce a distinguished observer point `o_d ∉ [k]`. For each threshold `1 ≤ a ≤ k`, equip the fresh frame `N_d = [k] ⊎ {o_d}` with opens

```
O_{d,a} = {∅} ∪ { {o_d} ∪ J : J ⊆ [k], |J| ≥ a }.
```

This is a Gabbay-style semitopology. The frame is reconstructed for each poll. Two opens may overlap in positions without sharing an honest validator; a single validator may occupy several positions. **There is no deterministic global honest-intersection theorem for these local opens.** This is the structural difference from Cordial Miners, Casanova, and CBC Casper, all of which have validator-indexed opens.

**Graded coalition modality.** From the where-clause paper, Definition 9:

```
[⟨E⟩^N_V ψ](p) = ⊕_{O ∈ Open, p ∈ O} ⊗_{q ∈ O} [ψ](q)
```

This is a grading of `∃□` over a commutative resolution semiring `V = (|V|, ⊕, ⊗, 0, 1)`, not a new modality. Taking `V = 𝔹` with `⊕ = ∨` and `⊗ = ∧` recovers Gabbay's classical clause exactly.

**The order-statistic identity (Case Studies Lemma 5).** For the Viterbi algebra `V = ([0,1], max, min, 0, 1)`:

```
G_{d,a}(ψ) = max_{J ⊆ [k], |J| ≥ a} min_{j ∈ J} g_j = g_{(a)}
```

where `g_{(1)} ≥ … ≥ g_{(k)}` is the descending sort of the slot grades and `g_{(a)}` is the a-th order statistic. The top-a slots form an actionable open attaining `g_{(a)}`, and every open of size `≥ a` contains some slot with grade `≤ g_{(a)}`.

**Boolean cutoff (Case Studies CUT, Proposition 2 of the where-clause paper).** For a threshold `c ∈ (0, 1]`:

```
⌈G_{d,a}(ψ) ≥ c⌉ = 1   ⟺   |{j : g_j ≥ c}| ≥ a.
```

The graded clause's operational rule admits a datum on a nonzero guard and erases the guard on reduction. Thresholding must therefore be **explicit**: a bare nonzero `G` is not the test `G ≥ c`. For the Snowman⋄ embedding use `c = 1` with Boolean grades.

**Weighing versus selection (where-clause paper Remark 3).** The graded coalition modality is a K-monad user: it is a map `Cand(P, r) → V` that **weighs** the fibre of candidates, with the K-monad type `(X → R) → R`. A resolver is a section, an element of the J-monad `(X → R) → X`. The two operations have different types. The coalition modality does not select which validator acts; it reports how firmly a coalition has converged. The parent program must not confuse the two.

**Snowman⋄ consistency theorem (Case Studies Theorem 2).** For the paper's illustrative model with `f < n/5`, `k = 80`, `α_1 = 41`, `α_2 = 72`, `β = 12`, and `M` a bound on the total number of correct poll starts:

```
Pr[IncompatibleFinal] ≤ min(1, M · (u + θ^12))
```

with `u = T(80, 72, 0.40) ≈ 1.17 × 10⁻²⁰` the escape bound (Lemma 6) and `θ < 0.0131` the false-finality support bound (Lemma 7). The illustrative 10,000-process, 1,000-year budget uses `M < 1.6 × 10¹⁵` and obtains risk below `2 × 10⁻⁵`.

**The certificate shape (Case Studies `SnowCertified`).** The implementation target for a shard offering sampled finality is a term of the following dependent product:

```
SnowCertified(B, Env, H, ε) = Σ P : RhoProtocol(Env).
      Prf(GradedRefinement(P, B))
    × Prf(RandomTimedRealization(P, B, Env))
    × Prf(P : RiskSafe_{Env, H, ε}(Φ))
    × Prf(ConditionalProgress(P))
    × Prf(HostRefinement(P, B, H))
```

`Φ` is prefix compatibility across correct participants. The five components are: the graded refinement (grade/cut and latch lemmas plus the source transition simulation), the random-timed realization (trace measure and clock constraints), the quantified safety theorem with its arithmetic, the selected liveness theorem, and the host refinement that binds the Rust artifact, state persistence, and host effect policy. Erasing proof-only ghost state requires preservation of these judgments.

**Admission-policy question.** The Case Studies paper states: "the parent proposal's mandatory host contract is exact uniqueness under named environmental assumptions". A deterministic host contract must therefore reject a merely probabilistic safety proof. A shard that advertises Snowman⋄ must either (a) relax the host contract to admit a specified risk budget `ε`, or (b) carry an exact deterministic closure overlay on top of the probabilistic certificate.

### 3.8 Proposed deliverable sequence

The correspondent proposed eight deliverables. Their identifiers are the correspondent's and are not currently reserved in `docs/ToDos.md`.

| Deliverable | Contents |
| --- | --- |
| CAS-D01 | Inductive ground calculus for Casanova DAGs, rounds, votes, and scores |
| CAS-K01 | Signed spatial witness calculus instantiation for locks and observed sets |
| CAS-L01 | Deterministic safety derivation, including equivocation transport |
| CAS-R01 | Proof compiler producing rho-calculus terms for finite witnesses and vote selection |
| CAS-E01 | Ensemble-delay operational specification and snapshot-stability theorem |
| CAS-P01 | Refinement to the TLA+ coin-tree theorem |
| CAS-R02 | Extraction of the complete ensemble-delay protocol processes |
| CAS-N01 | Native Rholang lowering and operational refinement tests and proofs |

Snowman⋄ needs its own deliverable track, driven off the Case Studies paper. A plausible sequence (not proposed by any correspondent):

| Deliverable | Contents |
| --- | --- |
| SNOW-D01 | Ground calculus for Snowman⋄ polls, slots, locks, preferences, confidence counters |
| SNOW-K01 | Signed spatial witness instantiation on the slot semitopology, graded guards, CUT |
| SNOW-L01 | Lemmas 6 and 7 (escape and false-finality support) and Theorem 2 (conditional prefix consistency) |
| SNOW-R01 | Proof compiler producing rho-calculus where-clause terms with graded guards |
| SNOW-F01 | Separate liveness track (Frosty, [arXiv:2404.14250](https://arxiv.org/abs/2404.14250)) |
| SNOW-H01 | Host refinement: either relaxed probabilistic admission or an exact closure overlay |

The correspondent names five remaining mathematical obligations for the Casanova track:

- Nested-coalition evidence for Casanova decisions (adaptation of existing proof rules).
- Complete historical vote and equivocation semantics (protocol-specific).
- Deterministic safety of the extracted protocol (sketched, not kernel-checked).
- Ensemble-delay snapshot stability and refinement to a general liveness statement (new).
- Native Rholang refinement, random-bit, and service contracts (new).

The Snowman⋄ track adds:

- Slot-equivocation semantics (slot-level, not validator-level): what does an equivocating slot witness even mean?
- A certified sampler implementation (section 9 of the Case Studies paper's `RandomTimedRealization` requirement).
- An explicit host contract decision (probabilistic admission or closure overlay).

---

## 4. Repository state against the proposal

The repository already has the vocabulary and the architectural anchors for this work. It has none of the proof calculi or the extraction toolchain. The following table lists what exists.

| Area | Status | Source |
| --- | --- | --- |
| [ReplicationMedium](../../Glossary.md#replication-medium) semantic contract | Proposed, under maintainer review | [replication boundary §7](../replication-boundary.md#7-the-replicationmedium-trait) |
| [ConsensusRuntime / ConsensusAdapter](../../Glossary.md#consensus-runtime) lifecycle contract | Implemented behind `cbc-casper`, in review | PR #651 |
| [CoalitionStructure](../../Glossary.md#coalition-structure) with `Witness` and `Threshold` forms | Proposed, not implemented | [replication boundary §16](../replication-boundary.md#16-coalition-structure-of-a-medium) |
| [Semitopology](../../semitopology/GLOSSARY.md#semitopology) vocabulary | Load-bearing, documented | [semitopology glossary](../../semitopology/GLOSSARY.md) |
| [Casanova](../../casanova/GLOSSARY.md#casanova) vocabulary | Load-bearing, documented, tier `coming_soon` | [Casanova glossary](../../casanova/GLOSSARY.md) |
| [Cordial Miners](../../cordial-miners/GLOSSARY.md#cordial-miners) vocabulary | Load-bearing, documented, tier `coming_soon` | [Cordial Miners glossary](../../cordial-miners/GLOSSARY.md) |
| CBC Casper safety proof | Kernel-checked, nightly gate | `formal/rocq/slashing/`, `formal/tlaplus/slashing/`, [CbC tiers](../../cbc-verification-tiers.md#applicability-today) |
| Triple-bisimilarity test pattern (Production / Oracle / Harness) | Normative for slashing, template for other areas | [14a tier architecture](../../casper/theory/slashing/design/14a-tier-architecture.md) |
| `MechanismEvidence` as opaque bytes | Implemented | [replication boundary §6](../replication-boundary.md#6-core-types) |
| AX-CN01 L, D, K, R calculi | Not present in-tree; published as F1R3FLY research | `F1R3FLY-io/publications/consensus-types/For-Meredith_Re-AX-CN01-...pdf` |
| Where-clause graded modality | Not present in-tree; published as F1R3FLY research | `F1R3FLY-io/publications/consensus-types/quorum-note.pdf` |
| Proof-directed code extraction mechanism | Not present in-tree; published as F1R3FLY research prototype | `F1R3FLY-io/publications/consensus-types/F1R3FLY_Proof_Directed_Code_Extraction.pdf` |
| Random-bit service with a verified fairness contract | Not present | — |
| Certified sampler for Snowman⋄ (`RandomTimedRealization`) | Not present | — |
| Snapshot-stability theorem for ensemble delay | Not present | — |
| Avalanche (Snowman⋄) glossary and adapter | Not present | — |

### 4.1 Existing anchor: `CoalitionStructure`

Section 16.2 of the replication boundary design proposes the following, with `Witness` as the general form and `Threshold` as the compact form for threshold media:

```rust
pub enum CoalitionStructure {
    Threshold { weights: Vec<u64>, quorum_weight: u64 },
    Witness { witness_sets: Vec<(MemberId, Vec<Vec<MemberId>>)> },
}
```

The [Casanova glossary](../../casanova/GLOSSARY.md#coalition-structure-mapping) records the mapping: a Casanova actionable coalition is a validator set with weight of at least FTM, and the `CoalitionStructure` form is `Threshold` with `quorum_weight = FTM`. The [Cordial Miners glossary](../../cordial-miners/GLOSSARY.md#coalition-structure-mapping) records the same for supermajorities.

A proof-carrying extension would need to add, for each medium:

- A proof constructor whose range is a witness that a candidate set is actionable under the medium's rule.
- A proof of intertwinedness, so that the whole member set is a [topen](../../semitopology/GLOSSARY.md#topen) and [Theorem 3.2.2 of the semitopology source](../../semitopology/GLOSSARY.md) gives agreement for continuous value assignments.

Snowman⋄ breaks the `Witness` form in a subtle way: its opens are indexed by slot positions `[k]`, not by member identities. A slot-indexed `CoalitionStructure` variant is needed (see [adapter interface §6](./01-adapter-interface.md#6-coalition-proof)).

### 4.2 Existing anchor: the triple-bisim pattern

The [slashing tier architecture](../../casper/theory/slashing/design/14a-tier-architecture.md) document records the standing architecture for connecting Rust to proofs: three tiers (Production, Oracle, Harness), one `SlashingObserver` trait, and proptest-driven bisimilarity between them. The oracle is hand-translated from Rocq, not extracted. Section 4 of that document records three reasons for rejecting Coq extraction today:

1. OCaml runtime in the test build.
2. The project ethos of no auxiliary toolchains (cargo + system deps only).
3. Drift between Rocq and the hand-translated oracle is detected by the triple-bisim tests rather than prevented by construction.

[docs/cbc-verification-tiers.md](../../cbc-verification-tiers.md#binding-tier) raises this to a repository-level rule.

**The extraction paper changes the picture for reason 1.** `F1R3FLY_Proof_Directed_Code_Extraction.pdf` is explicit (p. 2 diagram, §1) that a constructive coalition proof yields two complementary computational products: **protocol extraction** to Rholang rho processes and **code extraction** to Rust for error-correction encoders and decoders. Both feed into a *Certified Rust shard* as the host runtime. Neither branch involves OCaml. The central F1R3FLY note on proofs as typed rho processes (cited as [1] in the extraction paper, most likely `generating-the-consensus-logic.pdf`) carries the detail of the protocol branch. The [extraction infrastructure](./02-extraction-infrastructure.md) document records this dual pipeline as Option D.

### 4.3 Existing anchor: ensemble-delay TLA+ work

The correspondent references `EnsembleRelay.tla`, `EnsembleRank.tla`, `EnsembleTree.tla`, and `EnsembleLiveness.tla` as already-written TLA+ artifacts. These files are **not present** in this repository tree at the time of writing (2026-12-30). They are mentioned as external artifacts in the correspondent's note. If they exist in a sibling repository or an archive, the parent program must either import them into `formal/tlaplus/` or record their canonical location in a structured reference.

### 4.4 Gaps against the proposal

| Gap | Resolution path |
| --- | --- |
| No L, D, K, or P calculus | New Rocq theories under `formal/rocq/` with `MainTheorem` modules per [CbC tiers §Composition](../../cbc-verification-tiers.md#composition-across-subsystems) |
| No R calculus term assignment to Rholang | New compiler; see [extraction infrastructure](./02-extraction-infrastructure.md) |
| No ensemble-delay TLA+ in-tree | Import the artifacts or restate them under `formal/tlaplus/ensemble_delay/` |
| No random-bit service with a fairness contract | New primitive or service; see [adapter interface §9](./01-adapter-interface.md#9-the-probability-contract-media-with-almost-sure-liveness) |
| No certified sampler for Snowman⋄ | New primitive or service; see [adapter interface §12.2](./01-adapter-interface.md#122-avalanche-snowman-via-the-slot-semitopology) |
| No Casanova or Cordial Miners adapter | TASK-025-7 (Cordial Miners) is proposed; Casanova is unscheduled |
| No Snowman⋄ glossary or adapter | New `docs/snowman-diamond/` tree and a new mechanism identifier |
| Standing anti-extraction rule | Policy decision; see [extraction infrastructure §2](./02-extraction-infrastructure.md#2-the-standing-anti-extraction-rule) |

---

## 5. Pipeline overview

```mermaid
flowchart TB
  subgraph Spec["Protocol specification"]
    S1[Paper and glossary]
    S2[D-calculus ground evidence types]
    S3[K-calculus signed spatial witness types]
    S4[L-calculus invariants and trace theorems]
    S5[P-calculus liveness theorem,<br/>for randomized media]
    S6[Where-clause graded guards,<br/>for Snowman⋄]
  end
  subgraph Kernel["Kernel-checked proofs"]
    K1[MainTheorem: safety<br/>deterministic or probabilistic]
    K2[MainTheorem: liveness<br/>deterministic or almost-sure]
    K3[MainTheorem: snapshot stability<br/>ensemble delay]
    K4[MainTheorem: intertwined coalition structure<br/>or probabilistic analogue]
  end
  subgraph Extract["Term assignment"]
    E1[Proof constructors<br/>→ rho terms]
    E2[Witness checkers<br/>→ Rust or Rholang]
    E3[Proof-carrying extraction<br/>→ Rust with embedded witnesses]
  end
  subgraph Adapter["Adapter"]
    A1[ReplicationMedium]
    A2[MechanismApi]
    A3[CoalitionStructure<br/>validator or slot]
    A4[AnchorPort]
    A5[Random-bit service<br/>or certified sampler]
  end
  S1 --> S2 --> S3 --> S4
  S4 --> S5
  S3 --> S6
  S3 --> K1 --> K2
  S4 --> K1
  S5 --> K2
  S5 --> K3
  S3 --> K4
  S6 --> K1
  K1 --> E1 --> A1
  K1 --> E2 --> A3
  K1 --> E3 --> A1
  K2 --> E1
  K3 --> A5
  K4 --> A3
```

Each `MainTheorem` has a named theorem, a closed assumption set, and a `coqchk`-clean build. The proof-to-term stage would be new. The [extraction infrastructure](./02-extraction-infrastructure.md) document lists what the new stage would need and the four policy options for how to sit it next to the existing triple-bisim architecture.

---

## 6. References

### 6.1 F1R3FLY research publications

The following are the F1R3FLY publications read for this note. The directory is `F1R3FLY-io/publications/consensus-types`.

| Reference | File | Relevance |
| --- | --- | --- |
| AX-CN01 Configuration-Parametric C-Specification (2026-12-27) | `For-Meredith_Re-AX-CN01-Configuration-Parametric-C-Specification_2026-12-27_0918.pdf` | Source for the four-calculus L / D / K / R architecture, signed spatial proof calculus, Co A ≅ Σ Π proof type |
| Meredith, Quorum as a Where-Clause | `quorum-note.pdf` | Source for the graded coalition modality, Definition 9, Definition 13 (Viterbi max-min), Remark 3 (K/J separation), Proposition 2 (nonzero-guard admission), where-clause as a rho construct `for(y ← x where ψ)` |
| F1R3FLY Proof-Carrying Consensus Proposal | `F1R3FLY_Proof_Carrying_Consensus_Proposal.pdf` | Umbrella proposal; parent of AX-CN01 and the Case Studies |
| F1R3FLY Consensus Case Studies (Cordial Miners and Avalanche) | `F1R3FLY_Consensus_Case_Studies.pdf` | Source for Cordial Miners nested ratification witnesses, Snowman⋄ graded-slot semitopology, Lemmas 5–7, Theorem 2, SnowCertified dependent package, admission-policy question |
| F1R3FLY Proof-Directed Code Extraction | `F1R3FLY_Proof_Directed_Code_Extraction.pdf` | Source for the dual extraction pipeline (p. 2 diagram): protocol extraction to Rholang rho processes and code extraction to Rust encoders/decoders; Theorems A/B/C (relational extraction, proof-directed synthesis, coded prefix consistency) for the code branch; per-holder extraction; CertifiedCodedConsensus type; Certified Rust shard as the ultimate host. The paper is explicit: "not an admitted Rust engine", "focused mechanization and prototype … not production adoption" |
| F1R3FLY Fault-Tolerant Realizations of Cut Proposal | `F1R3FLY_Fault_Tolerant_Realizations_of_Cut_Proposal.pdf` | The CUT theorem used in the Snowman⋄ Boolean cutoff |
| Generating the Consensus Logic (OSLF) | `generating-the-consensus-logic.pdf` | Operational interpretation of coalition propositions as formulas about a store of rho outputs |

Additional publications in the same directory worth noting but not yet read for this work: `F1R3FLY_Consensus_Logic_Evolution.pdf`, `F1R3FLY_Consensus_Position_Paper.pdf`, `F1R3FLY_Consensus_Substrate.pdf`, `F1R3FLY_Certified_Consensus_Development_Specification.pdf`, `Proofs_as_Channels_POPL_Draft.pdf`.

### 6.2 Open literature

| Reference | URL |
| --- | --- |
| Butt, Sorensen, Stay — "Casanova" | https://arxiv.org/abs/1812.02232 |
| Keidar, Naor, Poupko, Shapiro — "Cordial Miners" | https://arxiv.org/abs/2205.09174 |
| Gabbay — "Semitopology" (long) | https://arxiv.org/abs/2402.03253 |
| Gabbay and Losa (earlier) — chapters 2 to 6 of the above | https://arxiv.org/abs/2303.09287 |
| Buchwald, Buttolph, Lewis-Pye, Sekniqi — "Snowman for partial synchrony" (Snowman⋄) | https://arxiv.org/abs/2501.15904 |
| Buchwald, Buttolph, Lewis-Pye, O'Grady, Sekniqi — "Frosty" | https://arxiv.org/abs/2404.14250 |
| Amores-Sesar, Cachin, Schneider — "An Analysis of Avalanche Consensus" | https://arxiv.org/abs/2401.02811 |
| Rocket, Yin, Sekniqi, van Renesse, Sirer — original Avalanche (for historical context only) | https://arxiv.org/abs/1906.08936 |

### 6.3 In-repository anchors

| Reference | Path |
| --- | --- |
| Replication boundary design | [docs/designs/replication-boundary.md](../replication-boundary.md) |
| CbC verification tiers | [docs/cbc-verification-tiers.md](../../cbc-verification-tiers.md) |
| Triple-bisim tier architecture | [docs/casper/theory/slashing/design/14a-tier-architecture.md](../../casper/theory/slashing/design/14a-tier-architecture.md) |
| Consensus-neutral execution note | [docs/artifacts/f1r3fly-consensus-neutral-sm.md](../../artifacts/f1r3fly-consensus-neutral-sm.md) |
| Shared boundary vocabulary | [docs/Glossary.md](../../Glossary.md) |
| Semitopology vocabulary | [docs/semitopology/GLOSSARY.md](../../semitopology/GLOSSARY.md) |
| Casanova vocabulary | [docs/casanova/GLOSSARY.md](../../casanova/GLOSSARY.md) |
| Cordial Miners vocabulary | [docs/cordial-miners/GLOSSARY.md](../../cordial-miners/GLOSSARY.md) |

---

## 7. Open questions for maintainer review

1. **Pin the Snowman⋄ formulation.** The user named Avalanche as one of the four protocols. The F1R3FLY target is Snowman⋄ (arXiv:2501.15904v1), not the deployed AvalancheGo, and the first extraction target is binary Snowflake⋄. A maintainer must (a) decide whether to add a `docs/snowman-diamond/` tree with a Snowman⋄ glossary and a mechanism identifier (`snowman-diamond` seems natural), (b) confirm the frozen revision of the Case Studies paper as the F1R3FLY-side source, and (c) confirm the frozen revision of arXiv:2501.15904v1 as the external-side source.
2. **Probabilistic admission policy.** Snowman⋄ safety is probabilistic. The Case Studies paper states that a deterministic host contract must reject a merely probabilistic safety proof. A maintainer must decide whether F1R3FLY admits a probabilistic safety proof as a finality witness at all, and under what conditions. The two sub-options are (a) relax the host contract to admit a specified risk budget `ε`, or (b) require an exact deterministic closure overlay on top of the probabilistic certificate.
3. **Status of the ensemble-delay TLA+ artifacts.** The correspondent names four TLA+ files as already-checked. None are in this tree. A maintainer must decide whether to import them (into `formal/tlaplus/ensemble_delay/`) or to record a canonical external location.
4. **Vocabulary for the K calculus.** The semitopology glossary forbids "coalition logic" as a framework name. AX-CN01 uses "signed spatial proof calculus". The parent program should pin the on-tree term for referring to K: either "the AX-CN01 K calculus" (publication-indexed), "signed spatial proof calculus" (AX-CN01 header), or a new name. The term "witness function" is already taken by [semitopology Definition 8.2.2](../../semitopology/GLOSSARY.md#witness-function) and should not be repurposed.
5. **Policy on proof extraction.** The repository rejects proof extraction today ([CbC tiers](../../cbc-verification-tiers.md#binding-tier), [14a §4](../../casper/theory/slashing/design/14a-tier-architecture.md#4-why-not-coq-extraction)). The parent program depends on extraction to produce adapter implementations from proofs. The F1R3FLY research programme proposes a dual extraction pipeline (`F1R3FLY_Proof_Directed_Code_Extraction.pdf` p. 2): **protocol extraction to Rholang** (primary; detailed in the paper cited there as [1]) plus **code extraction to Rust** (secondary; detailed in that paper itself) for pure computational products. Both feed into a Certified Rust shard as the host runtime. This sidesteps the OCaml objection of 14a §4 reason 1 entirely. A maintainer must choose one of the four options in [extraction infrastructure §4](./02-extraction-infrastructure.md#4-four-policy-options).
6. **Scope of the first deliverable.** The correspondent proposes CAS-D01 (Casanova ground calculus) as the first deliverable. CBC Casper already has a Rocq ground calculus under `formal/rocq/slashing/` and `formal/rocq/finalized_floor/`. A maintainer must decide whether the parent program starts with Casanova (as the correspondent proposes), with Cordial Miners (the Case Studies paper's own recommendation — "Begin with the eventual-synchrony Cordial Miners protocol … It tests multiround Byzantine finality, causal joins, cross-view consistency and DAG ordering without requiring probabilistic safety in the trusted host contract"), with Snowman⋄ (because the where-clause framework is the newest and most-tested), with CBC Casper (as the mechanism that is already behind the boundary), or with a stub mechanism that proves only the extraction pipeline.
7. **Random-bit service and certified sampler.** The P calculus (for ensemble delay) needs a verified fair-bit primitive. Snowman⋄ needs a certified sampler drawing `S_d: [k] → Π`. These are two distinct contracts. A maintainer must decide whether they share an implementation or diverge. Rholang nondeterminism does not satisfy either ([§3.6](#36-the-probability-layer), where-clause paper Remark 3).
8. **Interaction with CBC Casper's current safety case.** The CBC Casper safety case uses TLC refutation and Rocq construction with hand-written binding. A maintainer must decide whether to retrofit CBC Casper to the proof-carrying `ReplicationMedium` extensions of [adapter interface §8](./01-adapter-interface.md#8-safety-and-liveness-witnesses) or whether CBC Casper keeps its current claim form and the extensions apply only to new media.

---

## 8. Maintenance

This note is pinned at its second draft (2026-12-30). Update it only when the research state changes materially: when a maintainer selects an answer to one of the open questions, when a referenced paper moves, when an in-repo anchor changes name or location, or when a new calculus is added or dropped from the proposal. Do not update it to reflect routine status changes in `docs/ToDos.md`; those travel with the deliverable records.
