# Adapter Interface for Proof-Carrying Consensus

- **Status:** draft for maintainer review. Created on 2026-12-30; revised the same day after reading the F1R3FLY Case Studies paper (Snowman⋄ via the graded where-clause). No story or epic assigned.
- **Extends:** sections 6, 7, 8, 10, and 16 of the [replication boundary design](../replication-boundary.md). This document does not supersede them; it states the additions that make the boundary proof-carrying.
- **Companion documents:** [research notes](./00-research-notes.md), [extraction infrastructure](./02-extraction-infrastructure.md).
- **Vocabulary:** [docs/Glossary.md](../../Glossary.md), [semitopology glossary](../../semitopology/GLOSSARY.md), [Casanova glossary](../../casanova/GLOSSARY.md), [Cordial Miners glossary](../../cordial-miners/GLOSSARY.md), [Casper glossary](../../casper/GLOSSARY.md).

---

## 1. Purpose

This document states what any [replication medium](../../Glossary.md#replication-medium) must supply to plug into a proof-carrying consensus layer. "Proof-carrying" here means that

- every [finality event](../../Glossary.md#finality-event) carries a finite, independently checkable witness of safety for its commit under the medium's rule,
- the medium's safety theorem is kernel-checked under a closed assumption set,
- the medium's safety form is declared **deterministic** or **probabilistic**, and a host that requires deterministic safety refuses the latter,
- a medium whose liveness is deterministic carries a kernel-checked deterministic liveness theorem,
- a medium whose liveness is almost-sure (randomized) carries a kernel-checked almost-sure liveness theorem together with the operational contracts for the randomness it consumes, and
- the medium's [coalition structure](../../Glossary.md#coalition-structure) is the one whose intertwinedness (for validator-indexed media) or graded-guard semantics (for slot-indexed media) the safety proof uses.

The existing [`ReplicationMedium`](../replication-boundary.md#7-the-replicationmedium-trait) and [`ConsensusAdapter`](../replication-boundary.md#5-architecture) already carry the shape of a medium at runtime. This document names the additions. The [extraction infrastructure](./02-extraction-infrastructure.md) document states how the additions might be generated from proofs.

The four target protocols are CBC Casper, Cordial Miners, Snowman⋄ (the F1R3FLY Avalanche target, [research notes §3.7](./00-research-notes.md#37-avalanche-snowman-via-the-graded-where-clause)), and Casanova. Snowman⋄ is new to the mechanism list of the replication boundary design (section 4), which names CBC Casper, the RGB peer clique, Casanova, and Cordial Miners. This document now fills the Snowman⋄ row, driven off the F1R3FLY Case Studies paper and `quorum-note.pdf`.

---

## 2. What the existing boundary already states

The replication boundary design states the following, which the proof-carrying additions reuse without change.

| Existing surface | Statement |
| --- | --- |
| [Commit](../../Glossary.md#commit), [FinalityEvent](../../Glossary.md#finality-event), [MechanismEvidence](../../Glossary.md#mechanism-evidence), [MembershipView](../../Glossary.md#membership-view) | [Replication boundary §6](../replication-boundary.md#6-core-types) |
| [`ReplicationMedium`](../replication-boundary.md#7-the-replicationmedium-trait) semantic methods | `mechanism`, `commit`, `last_finalized`, `finality_events`, `membership`, `snapshot_source`, `capabilities` |
| [`ConsensusAdapter`](../replication-boundary.md#7-the-replicationmedium-trait) lifecycle | `run(AdapterContext)`, bounded ingress, command deadlines, readiness, supervised futures |
| [`ExecutionPort`](../../Glossary.md#execution-port) | Play, replay, merge; the only path to Rholang and RSpace++ |
| [`AnchorPort`](../../Glossary.md#anchor-port) | Bitcoin L1 and Lightning anchoring, available to every medium |
| [`DagMedium`](../replication-boundary.md#8-capability-traits), [`EquivocationEvidence`](../replication-boundary.md#8-capability-traits) | Capability traits for DAG media and for media that produce equivocation proofs |
| [`CoalitionStructure`](../../Glossary.md#coalition-structure) with `Witness` and `Threshold` forms | [Replication boundary §16.2](../replication-boundary.md#162-the-proposed-type) |
| Shard binding and the [shard replication binding](../../Glossary.md#shard-replication-binding) rule | [Replication boundary §12](../replication-boundary.md#12-shard-configuration-and-binding) |

The proof-carrying additions do not replace any of these. They add four families of obligations: a witness in each `FinalityEvent`, a verification contract for the whole medium, an operational contract for any randomness the medium consumes, and, for Snowman⋄, a slot-indexed `CoalitionStructure` variant.

---

## 3. The proof-carrying extensions in one picture

```mermaid
flowchart LR
  subgraph Add["Proof-carrying additions"]
    W[FinalityWitness<br/>per commit]
    MC[MediumContract<br/>safety + liveness theorem names,<br/>safety form]
    CS[CoalitionProof<br/>intertwined or graded<br/>coalition structure]
    PR[ProbabilityContract<br/>fair-bit or certified sampler]
  end
  subgraph Existing["Replication boundary §§6–16"]
    FE[FinalityEvent]
    RM[ReplicationMedium]
    CSE[CoalitionStructure]
    MV[MembershipView]
  end
  FE --> W
  RM --> MC
  CSE --> CS
  RM -. optional .-> PR
```

The additions state what a proof-generated implementation of the medium must produce. A hand-written adapter can claim them too, but the acceptance bar is then the ordinary `cbc=mandatory` tier gate: a `MainTheorem` for each named theorem, a `coqchk`-clean proof, a closed assumption set, and binding evidence against the Rust (see [CbC tiers](../../cbc-verification-tiers.md)).

---

## 4. Shared types

```rust
pub struct ProtocolVersion {
    pub mechanism: MechanismId,
    pub version: SemVer,
    pub spec_digest: Blake2b256,   // the frozen spec revision the medium realizes
}

pub struct TheoremName(&'static str);

pub struct AssumptionSet {
    pub closed: bool,              // true when every assumption is a stated axiom
    pub names: Vec<&'static str>,
}

pub enum SafetyForm {
    Deterministic,
    Probabilistic { risk_budget: RiskBudget },
}

pub struct RiskBudget {
    pub epsilon: Rational,         // the ε in the Snowman⋄ Pr[IncompatibleFinal] ≤ ε bound
    pub horizon: ExecutionHorizon, // the M bound on total correct poll starts
    pub parameters: Vec<(&'static str, Rational)>,
}

pub enum LivenessKind {
    Deterministic,
    AlmostSureFromFairRandomness,  // Casanova under ensemble delay
    SeparateProtocolRequired,      // Snowman⋄ liveness requires Frosty; see §8.4
}

pub struct FinalityWitness {
    pub mechanism: MechanismId,
    pub commit: CommitId,
    pub bytes: Vec<u8>,            // the serialized witness term
    pub shape: WitnessShape,       // the type the serializer and checker share
}

pub enum WitnessShape {
    FtmObservedSet,                   // nested actionable-coalition proof (Casanova)
    SuperRatifiedLeaderBlock,         // nested super-ratification (Cordial Miners)
    CliqueOracleCertificate,          // weighted clique over threshold (CBC Casper)
    GradedBooleanCoherenceCertificate,// Snowman⋄ per-poll cuts plus window plus risk bound
    Opaque,                           // legacy: accept as bytes only
}
```

The existing [`MechanismEvidence`](../../Glossary.md#mechanism-evidence) stays. `FinalityWitness` is the new field inside a `FinalityEvent` that proof-carrying consumers read. Legacy consumers that treat the evidence as opaque bytes continue to work; they read `WitnessShape::Opaque` for media that do not advertise a shape.

**Safety form is a first-class field.** The `SafetyForm` enum carries the deterministic/probabilistic distinction, and a probabilistic shard carries its own risk budget. A host that configures `safety_form_required: Deterministic` refuses a `Probabilistic` medium at shard start. This is the typed realization of the Case Studies paper's rule that a deterministic host contract must reject a merely probabilistic safety proof (see [research notes §3.7](./00-research-notes.md#37-avalanche-snowman-via-the-graded-where-clause)).

---

## 5. The medium contract

A medium that participates in a proof-carrying shard advertises a contract.

```rust
pub trait MediumContract: Send + Sync {
    fn protocol(&self) -> ProtocolVersion;

    fn safety_form(&self) -> SafetyForm;
    fn safety_theorem(&self) -> TheoremName;
    fn safety_assumptions(&self) -> AssumptionSet;

    fn liveness_kind(&self) -> LivenessKind;
    fn liveness_theorem(&self) -> Option<TheoremName>;
    fn liveness_assumptions(&self) -> AssumptionSet;

    fn coalition_proof(&self) -> CoalitionProof;

    fn finality_witness_shape(&self) -> WitnessShape;
    fn check_finality_witness(&self, event: &FinalityEvent) -> Result<(), WitnessError>;
}
```

- `safety_theorem` and `liveness_theorem` are the `MainTheorem` names that [CbC tiers §Composition](../../cbc-verification-tiers.md#composition-across-subsystems) counts in the nightly gate. They name proof artifacts, not Rust functions.
- `safety_assumptions` and `liveness_assumptions` must be `closed: true` for a medium to be eligible for a production shard. A medium with `closed: false` is restricted to the `demo` or `alpha` tier.
- `safety_form` declares `Deterministic` or `Probabilistic`. The shard binding (section 11) records the host's requirement, and the node refuses a mismatch.
- `liveness_theorem` is `Option` because Snowman⋄ delegates strong liveness to Frosty, which the F1R3FLY research treats as a separate deliverable (SNOW-F01 in [research notes §3.8](./00-research-notes.md#38-proposed-deliverable-sequence)).
- `check_finality_witness` runs on every `FinalityEvent` that a node produces or imports. Its correctness is the only runtime work that stands between received bytes and acceptance.

The node does not interpret the proof. It reads the theorem names into a record under [docs/claims/](../../claims/) and reads the witness into the shard log for later binding review. The proof checker itself is adapter code, the same way `commit` lookup and `last_finalized` are adapter code today.

---

## 6. Coalition proof

The existing [`CoalitionStructure`](../replication-boundary.md#162-the-proposed-type) states the actionable coalitions as a `Threshold` or a `Witness` value, indexed by member identity. The proof-carrying addition pairs that value with a proof that it is [intertwined](../../semitopology/GLOSSARY.md#intertwined), so that the whole membership is a [topen](../../semitopology/GLOSSARY.md#topen) and Theorem 3.2.2 of the semitopology source gives agreement for continuous value assignments.

Snowman⋄ breaks the member-indexed assumption. Its opens are indexed by slot positions `[k]`, not by validator identities. Two slot opens can share positions without sharing an honest validator. A new form is needed.

```rust
pub enum CoalitionStructure {
    Threshold { weights: Vec<u64>, quorum_weight: u64 },
    Witness { witness_sets: Vec<(MemberId, Vec<Vec<MemberId>>)> },
    SlotGraded {
        sample_size: usize,              // k, the number of slot positions
        cutoff: usize,                   // a, the slot count of the cut
        resolution: ResolutionAlgebra,   // Viterbi = (max, min); other algebras are future work
    },
}

pub enum ResolutionAlgebra {
    ViterbiMaxMin,                       // V = ([0,1], max, min, 0, 1)
    Tropical,                            // V = (ℝ ∪ {+∞}, min, +, +∞, 0)
}

pub struct CoalitionProof {
    pub structure: CoalitionStructure,
    pub intertwined_theorem: Option<TheoremName>,   // present for validator-indexed media
    pub graded_theorem: Option<TheoremName>,        // present for slot-indexed media
    pub witness: Option<Vec<u8>>,                   // runtime witness, when the structure needs one
}
```

The `SlotGraded` variant is for Snowman⋄. It carries the sample size `k`, the cut `a`, and the resolution algebra. The order-statistic identity (Case Studies Lemma 5) and the Boolean cutoff (Case Studies CUT) make this variant decidable at runtime without enumerating opens.

| Medium | `CoalitionStructure` form | Intertwinedness or graded form |
| --- | --- | --- |
| [CBC Casper](../../casper/GLOSSARY.md) | `Threshold`, stake-weighted, `quorum_weight > S(1 + t) / 2` | Threshold arithmetic: two cliques share more than `tS` stake. `intertwined_theorem` names the proof |
| [Casanova](../../casanova/GLOSSARY.md#fault-tolerant-majority) | `Threshold`, equal weights, `quorum_weight = FTM` | Threshold arithmetic: two FTMs share at least `f + 1` validators when `N >= 3f + 1`. `intertwined_theorem` names the proof |
| [Cordial Miners](../../cordial-miners/GLOSSARY.md#supermajority) | `Threshold`, equal weights, `quorum_weight > (n + f) / 2` | Threshold arithmetic: two supermajorities share more than `f` miners when `f < n/3`. `intertwined_theorem` names the proof |
| Snowman⋄ | `SlotGraded { sample_size: k, cutoff: a, resolution: ViterbiMaxMin }` | **Not intertwined in the classical sense.** Two slot opens may overlap in positions without sharing an honest validator. `graded_theorem` names the order-statistic identity and the CUT theorem (Case Studies Lemma 5 and CUT) |

The rule for [intertwined coalition structures](../../Glossary.md#intertwined-coalition-structure) applies to validator-indexed media: semitopology does not model Byzantine faults; an intertwined structure must still show that intersections contain a correct member. **For Snowman⋄ this rule does not apply.** The safety case is probabilistic (`SafetyForm::Probabilistic`), and the Case Studies Lemmas 6 and 7 play the role of the intertwinedness theorem. The parent program must not confuse the two kinds of safety case.

### 6.1 Equivocation-indexed thresholds

CBC Casper and Casanova both reduce their effective threshold as equivocations are proved. The [research notes §3.4](./00-research-notes.md#34-casanova-decisions-as-nested-actionable-coalitions) record the DAG-indexed quorum frame for Casanova. The adapter interface accommodates this with a typed observation:

```rust
pub trait CoalitionAtCommit: CoalitionProof {
    fn coalition_at(&self, commit: &CommitId) -> CoalitionStructure;
}
```

The node calls `coalition_at` when an inner witness must be checked against the historical coalition structure of an observer's own closure. A medium with no equivocation-indexed thresholds returns its base `structure` unchanged.

Snowman⋄ does **not** implement `CoalitionAtCommit`. Each poll builds its own fresh slot frame `N_d` (Case Studies §3.7), and the cutoff `a` is a protocol constant. There is no equivocation-indexed slot structure.

### 6.2 Graded admission rule

For the `SlotGraded` form, the admission rule is the graded coalition modality (`quorum-note.pdf` Definition 9) specialized by the Case Studies CUT theorem:

```
admit(poll_d, c) = ⌈G_{d,a}(ψ) ≥ c⌉
                 = ⌈|{j ∈ [k] : g_j ≥ c}| ≥ a⌉
```

The grade `g_j` of slot `j` is the authenticated, timely-observation grade. For the Snowman⋄ embedding, grades are Boolean (`c = 1`). The CUT operation is idempotent and preserves finite max and min; it is the only operation the runtime needs to compute.

---

## 7. Finality witness

A [finality event](../../Glossary.md#finality-event) must carry a `FinalityWitness` whose `shape` matches the medium contract. The witness is independently checkable from the public DAG or blocklace (for Cordial Miners, Casanova, CBC Casper) or from the retained poll record (for Snowman⋄) and the commit payload. "Independently checkable" means that a node that holds the commit and its mechanism-level dependencies can run `check_finality_witness` without further messages.

| Medium | Finality witness structure |
| --- | --- |
| CBC Casper | A [clique oracle](../../casper/GLOSSARY.md) certificate: the stake-weighted clique and the fault tolerance value `(2w - S) / S` with `w > S(1 + t) / 2` |
| Casanova | An FTM-observed set as nested actionable coalitions (see [research notes §3.4](./00-research-notes.md#34-casanova-decisions-as-nested-actionable-coalitions)): an outer actionable coalition of observer blocks, each paired with an inner actionable coalition of voting witnesses in the observer's own closure |
| Cordial Miners | A final leader block, with the super-ratification witness over the blocklace prefix up to the last round of its wave ([Cordial Miners final leader block](../../cordial-miners/GLOSSARY.md#final-leader-block)) |
| Snowman⋄ | A graded-Boolean coherence certificate: per-poll Boolean grade vectors with a CUT witness, a consecutive-poll window (length `β = 12` in the illustrative model), and an explicit risk-budget accounting over `M` correct poll starts |

The node applies `check_finality_witness` before it admits the `FinalityEvent` to any neutral consumer. A failure is recorded as the medium's finality error class and does not advance last-finalized.

### 7.1 Snowman⋄ witness shape in detail

The `GradedBooleanCoherenceCertificate` is a structured witness. The shape proposed here matches Lemmas 6 and 7 and Theorem 2 of the Case Studies paper and the `SnowCertified` dependent package (Case Studies §9).

```rust
pub struct GradedBooleanCoherenceCertificate {
    pub protocol_parameters: SnowmanDiamondParameters,  // k, α_1, α_2, β
    pub poll_window: Vec<PollWitness>,                  // β consecutive polls
    pub escape_bound: EscapeBound,                      // u from Lemma 6
    pub false_support_bound: FalseSupportBound,         // θ from Lemma 7
    pub horizon: ExecutionHorizon,                      // M
    pub risk_total: Rational,                           // M · (u + θ^β)
}

pub struct PollWitness {
    pub poll_id: PollId,
    pub sample: Vec<SlotObservation>,                   // k authenticated responses
    pub grade_vector: Vec<bool>,                        // g_j for j ∈ [k], under the predicate ψ
    pub cut_proof: CutProof,                            // ⌈|{j : g_j = 1}| ≥ a⌉
    pub timing: PollTiming,                             // 2Δ collection, 4Δ age-of-report
}
```

The checker runs (1) the signature check on every `SlotObservation`, (2) the CUT count, (3) the consecutive-window test over the `β` polls, and (4) the risk-total arithmetic against the host's declared risk budget. If any component fails, the witness is rejected.

### 7.2 Equivocation witness

Media that admit equivocation (every validator-indexed medium in scope) advertise `EquivocationEvidence`. The proof-carrying addition pins the equivocation type:

```rust
pub struct EquivocationWitness {
    pub mechanism: MechanismId,
    pub member: MemberId,
    pub shape: EquivocationShape,
    pub bytes: Vec<u8>,
}

pub enum EquivocationShape {
    TwoSignedMessagesSameHeight,     // CBC Casper
    CasanovaFork,                    // not a descendant of the author's prior block
    BlocklaceFork,                   // two p-blocks with neither observing the other
    SnowmanDiamondSlotEquivocation,  // see below
}
```

**Slot equivocation is different from validator equivocation.** In Snowman⋄, authentication verifies the identity and content of a reply, not the truth of a faulty validator's claims. A validator that signs two conflicting responses in the same poll is an equivocator; a validator that signs conflicting responses in different polls is not (polls are independent frames). The `SnowmanDiamondSlotEquivocation` shape records the poll identifier so the scope is unambiguous. This is also an open question — the Case Studies paper does not define a slot-equivocation witness; the `shape` is this document's proposal.

---

## 8. Safety and liveness witnesses

A medium contract names two or three theorems.

### 8.1 Deterministic safety

The deterministic safety theorem is:

```
For every pair of finality events (e1, e2) in a shard, where
  each witness checks under the medium's rule,
  the coalition structure is the one named in CoalitionProof, and
  the fault bound f holds,
the two finality events agree on the executed state at the smallest
commit position they share.
```

CBC Casper, Cordial Miners, and Casanova fit this shape.

### 8.2 Probabilistic safety

For a medium with `SafetyForm::Probabilistic { risk_budget: RiskBudget { epsilon, horizon, .. } }`, the safety theorem takes the form:

```
Under the medium's network, fault, and sampling assumptions,
and for every valid finality witness produced over at most
`horizon` correct poll starts,
Pr[two finality events are incompatible] ≤ epsilon.
```

Snowman⋄ fits this shape (Case Studies Theorem 2 with `epsilon = M · (u + θ^β)`). A host that declares `safety_form_required: Deterministic` refuses a `Probabilistic` medium at shard binding.

### 8.3 Deterministic liveness

A medium with `LivenessKind::Deterministic` names a theorem of the form:

```
Under the medium's network and fault assumptions, every submitted deploy
that survives the admission filter is contained in some commit that
reaches a finality event within finite work.
```

Cordial Miners under eventual synchrony and CBC Casper under their published partial-synchrony assumptions fit this shape.

### 8.4 Almost-sure liveness

A medium with `LivenessKind::AlmostSureFromFairRandomness` names a theorem of the form:

```
Under the medium's network and fault assumptions and the probability
contract, for every nonanticipating adversary, the probability that an
honest validator decides in finite work is one.
```

Casanova under ensemble delay (see [research notes §3.5](./00-research-notes.md#35-ensemble-delay)) fits this shape. Safety for Casanova is still deterministic. A medium cannot advertise `LivenessKind::AlmostSureFromFairRandomness` without a `ProbabilityContract` (section 9).

### 8.5 Separate liveness protocol

A medium with `LivenessKind::SeparateProtocolRequired` returns `None` from `liveness_theorem`. The host must bind a separate liveness protocol. Snowman⋄ fits this shape, with the Frosty protocol ([arXiv:2404.14250](https://arxiv.org/abs/2404.14250)) named as the F1R3FLY-identified choice. A shard must not advertise Snowman⋄ as production-ready without a bound liveness protocol; the shard binding records which one.

---

## 9. The probability contract (media with randomness)

Two distinct contracts exist. A randomized medium names which one it uses. Rholang's nondeterminism between matching communications does not satisfy either contract; it is not probabilistic (see [research notes §3.6](./00-research-notes.md#36-the-probability-layer), `quorum-note.pdf` Remark 3).

### 9.1 Fair-bit contract (Casanova under ensemble delay)

```rust
pub trait FairBitContract: Send + Sync {
    fn fair_bit(&self, scope: &DrawScope, capability: &RandomCapability)
        -> Result<Bit, ProbabilityError>;

    fn contract_theorem(&self) -> TheoremName;
    fn contract_assumptions(&self) -> AssumptionSet;
}

pub struct DrawScope {
    pub shard: ShardId,
    pub member: MemberId,
    pub purpose: RandomPurpose,   // conflict and round for Casanova + ensemble delay
    pub sequence: u64,
}
```

The theorem that `contract_theorem` names must state, under its assumption set, that:

1. Exactly one `fair_bit` draw happens per `DrawScope` per honest validator.
2. The result is fair conditional on the information available before the draw.
3. Draws by distinct honest validators are independent.
4. Draws are independent of the information the nonanticipating adversary holds before the draw.

### 9.2 Certified sampler contract (Snowman⋄)

Snowman⋄ does not need a fair bit. It needs a certified sampler drawing a vector `S_d: [k] → Π` from the validator population `Π`, with replacement, uniform (Case Studies §3.7).

```rust
pub trait CertifiedSampler: Send + Sync {
    fn draw(&self, scope: &PollScope, population: &Population)
        -> Result<SampleVector, ProbabilityError>;

    fn sampler_theorem(&self) -> TheoremName;
    fn sampler_assumptions(&self) -> AssumptionSet;
}

pub struct PollScope {
    pub shard: ShardId,
    pub epoch: EpochId,
    pub instance: InstanceId,
    pub poll: PollId,
}

pub struct SampleVector {
    pub positions: Vec<ValidatorId>,  // length k, uniform with replacement
    pub draw_time: Instant,
}
```

The theorem that `sampler_theorem` names must state that:

1. The sample is drawn **before** the responses are collected.
2. Positions are uniform over the validator population, drawn with replacement.
3. The sampler is nonanticipating with respect to responses in this poll.
4. Different polls use independent draws.

The Case Studies paper notes the critical property that "the eligible sets dominating these candidate events are fixed before the draw" (Lemma 7's proof). A sampler that permits postselection of favorable responses invalidates the risk bound.

### 9.3 Why Rholang nondeterminism is not enough

Rholang's `par` races at matching communications are nondeterministic, not probabilistic. The order in which two `for` continuations fire depends on the reducer's scheduling choices. No contract today bounds the long-run rate of either outcome. A fairness contract on `par` would require either a reducer-level random scheduler with a published distribution or a closed proof that the scheduling is independent of adversary input. The where-clause's graded guard (`quorum-note.pdf` Proposition 2) is an admission rule on a candidate, not a probabilistic choice over candidates.

### 9.4 Implementation choices

A production shard that advertises `LivenessKind::AlmostSureFromFairRandomness` (Casanova + ensemble delay) must pin a `FairBitContract` implementation. A production shard that advertises Snowman⋄ must pin a `CertifiedSampler` implementation. Three plausible implementations exist for each.

| Implementation | Fair-bit form | Certified-sampler form | Contract burden |
| --- | --- | --- | --- |
| In-process | Per-validator entropy source, seed under `rho:deploy:param:` | Per-validator PRF with a certified seed | Kernel-checked contract that the seed is secret and uniform; operator entropy policy |
| System process | `rho:system:fairBit` channel | `rho:system:certifiedSampler` channel | Kernel-checked contract on the implementation; a hand-written `rho:system:` process is an unusual trust element |
| External beacon | drand or VDF, pulled per draw | drand or VDF, seeded per poll | Kernel-checked reduction to the beacon's contract plus a transport witness |

The adapter interface is agnostic. The parent program picks and records the choice.

---

## 10. API surface changes

The neutral endpoints and the [`MechanismApi`](../replication-boundary.md#11-apis) namespace stay as they are. One addition:

| Neutral route | Addition |
| --- | --- |
| `GET /finality/last` | Carries the `FinalityWitness` with its `shape` tag |
| `GET /finality/stream` | Same |
| `GET /mechanism/contract` | New. Returns the medium contract: protocol identity, theorem names, assumption sets, coalition proof, safety form, liveness kind |

The `/mechanism/contract` endpoint lets a client decide whether to trust a shard without a trusted node. A light client that holds the medium's theorem artifacts can run `check_finality_witness` locally. For a Snowman⋄ shard, the response includes the risk budget, so a client can decide whether it accepts probabilistic finality for its workload.

Existing clients that read `FinalityEvent.evidence` as opaque bytes continue to work. Proof-carrying clients read `witness.shape` to pick the checker.

---

## 11. Shard binding additions

The existing [shard replication binding](../../Glossary.md#shard-replication-binding) stays. The manifest gains four fields:

```hocon
consensus {
  protocol = "casanova"
  contract {
    safety-form            = "deterministic"    # deterministic | probabilistic
    safety-theorem         = "CasanovaSafety"
    liveness-theorem       = "CasanovaAsLiveness"
    probability-source     = "system:fair-bit"   # when liveness-kind is almost-sure
    spec-digest            = "0x…"
  }
  host-requires {
    safety-form            = "deterministic"    # host refuses a probabilistic medium if this is set
  }
}
```

For a Snowman⋄ shard the fields look different:

```hocon
consensus {
  protocol = "snowman-diamond"
  contract {
    safety-form            = "probabilistic"
    safety-theorem         = "SnowmanDiamondConditionalPrefixConsistency"
    liveness-theorem       = ""                  # empty: separate protocol required
    liveness-protocol      = "frosty"
    probability-source     = "system:certified-sampler"
    risk-budget {
      epsilon              = "2e-5"
      horizon              = "1.6e15"
      k                    = 80
      alpha-1              = 41
      alpha-2              = 72
      beta                 = 12
    }
    spec-digest            = "0x…"
  }
  host-requires {
    safety-form            = "probabilistic"
    max-epsilon            = "1e-4"
  }
}
```

The node refuses to start a shard when the configured `contract` fields differ from the medium's own self-report at adapter bootstrap, or when the `contract.safety-form` is `probabilistic` and `host-requires.safety-form` is `deterministic`, or when `contract.risk-budget.epsilon > host-requires.max-epsilon`.

A proof-carrying shard records the `claim` entry under [docs/claims/](../../claims/) that binds the theorem artifact digests to the shard protocol version. A later change to any artifact returns the shard to pending (the same rule as every other claim).

---

## 12. Per-protocol obligations

The adapter interface is medium-neutral. Each medium must map its paper to the interface. The following table summarizes. The research notes carry the detail for Casanova, Cordial Miners, and Snowman⋄.

| Obligation | CBC Casper | Cordial Miners | Casanova | Snowman⋄ |
| --- | --- | --- | --- | --- |
| `MediumContract::protocol.spec_digest` | Frozen revision of the CBC Casper spec | Frozen revision of arXiv:2205.09174 | Frozen revision of arXiv:1812.02232 | Frozen revisions of arXiv:2501.15904v1 and the F1R3FLY Case Studies paper |
| `safety_form` | `Deterministic` | `Deterministic` | `Deterministic` | `Probabilistic { risk_budget: … }` |
| `safety_theorem` | `MultiParentCliqueSafety` (names existing Rocq) | `BlocklaceSuperRatificationSafety` (new) | `CasanovaSafety` (new; see [research notes §3.4](./00-research-notes.md#34-casanova-decisions-as-nested-actionable-coalitions)) | `SnowmanDiamondConditionalPrefixConsistency` (new; Case Studies Theorem 2) |
| `liveness_kind` | `Deterministic` under the published partial-synchrony assumptions | `Deterministic` under eventual synchrony | `AlmostSureFromFairRandomness` under ensemble delay | `SeparateProtocolRequired`; Frosty is the F1R3FLY-named choice |
| `liveness_theorem` | Existing | New | `CasanovaAsLiveness` (new) | `None`; Frosty carries its own |
| `coalition_proof.structure` | `Threshold`, stake-weighted | `Threshold`, equal weights | `Threshold`, equal weights, `quorum_weight = FTM` | `SlotGraded { sample_size: k, cutoff: α_2, resolution: ViterbiMaxMin }` |
| `coalition_proof.intertwined_theorem` | Required | Required | Required | `None` |
| `coalition_proof.graded_theorem` | `None` | `None` | `None` | Required; names Case Studies Lemma 5 and CUT |
| `finality_witness_shape` | `CliqueOracleCertificate` | `SuperRatifiedLeaderBlock` | `FtmObservedSet` | `GradedBooleanCoherenceCertificate` |
| `EquivocationShape` | `TwoSignedMessagesSameHeight` | `BlocklaceFork` | `CasanovaFork` | `SnowmanDiamondSlotEquivocation` (proposed; see §7.2) |
| Probability contract | None | None | `FairBitContract` required | `CertifiedSampler` required |
| `CoalitionAtCommit` | Required (stake changes across epochs) | Required (equivocation-indexed, when adopted) | Required (equivocation-indexed, per [research notes §3.4](./00-research-notes.md#34-casanova-decisions-as-nested-actionable-coalitions)) | Not applicable (each poll builds a fresh frame) |
| Reference implementation anchor | `casper` crate; `clique_oracle.rs`, `safety_oracle.rs` | None in-repo; proposed TASK-025-7 adapter crate | None in-repo; external Go reference exists | None in-repo; Case Studies paper is research-level |

### 12.1 CBC Casper retrofit question

CBC Casper is already behind the lifecycle boundary (PR #651) and has an existing Rocq safety case. Adding `MediumContract` to CBC Casper requires

- naming the existing theorems through `safety_theorem` and `liveness_theorem`,
- adding `check_finality_witness` that unpacks a clique oracle certificate from `MechanismEvidence`,
- publishing the `CoalitionStructure::Threshold` form with the stake weights of the current membership epoch,
- recording the assumption set of the existing Rocq proofs as a `closed` set,
- declaring `safety_form: Deterministic`.

The retrofit does not change CBC Casper behavior. It makes CBC Casper the first medium that advertises a proof-carrying contract. A maintainer can decline the retrofit; the adapter interface then applies only to Casanova, Cordial Miners, and Snowman⋄, and the `/mechanism/contract` endpoint returns `null` for CBC Casper shards.

### 12.2 Avalanche: Snowman⋄ via the slot semitopology

The Snowman⋄ row of section 12 is this document's proposal. It is driven by two sources:

- Buchwald, Buttolph, Lewis-Pye, Sekniqi, "Snowman for partial synchrony" ([arXiv:2501.15904v1](https://arxiv.org/abs/2501.15904v1)), Algorithms 2–3 and sections 6–8.
- The F1R3FLY Case Studies paper (`F1R3FLY_Consensus_Case_Studies.pdf`, revised 2026-12-19), which derives the graded-slot-semitopology formulation and the conditional probabilistic prefix consistency theorem.

The Case Studies paper is explicit that the target is Snowman⋄, **not** the original Avalanche DAG, Snowball, Snowman, or deployed AvalancheGo. The first extraction target is the binary Snowflake⋄ precursor. Fixed parameters for the formal treatment: uniform draws with replacement, `f < n/5`, equal weights, authenticated messages, source clock model.

A full Snowman⋄ adapter needs:

- A Snowman⋄ glossary under `docs/snowman-diamond/` (following the pattern of the Casanova and Cordial Miners glossaries), with `mechanism_identifier = "snowman-diamond"`.
- A `CertifiedSampler` implementation (section 9.2) that satisfies the four obligations.
- A host policy decision on probabilistic admission (section 2 of the research notes).
- A bound Frosty liveness protocol (section 8.5).

The Case Studies paper's own recommendation is: "Begin with the eventual-synchrony Cordial Miners protocol … It tests multiround Byzantine finality, causal joins, cross-view consistency and DAG ordering without requiring probabilistic safety in the trusted host contract." The parent program must decide whether to follow this ordering or to drive Snowman⋄ in parallel.

---

## 13. Non-goals of the interface

- Replacing [`ReplicationMedium`](../replication-boundary.md#7-the-replicationmedium-trait) or [`ConsensusAdapter`](../replication-boundary.md#5-architecture). The additions compose over the existing contracts.
- Requiring proof-directed extraction. A hand-written adapter that supplies all fields of `MediumContract` and whose theorems hold the ordinary `cbc=mandatory` gate is acceptable (see [extraction infrastructure](./02-extraction-infrastructure.md) for the policy options).
- Standardizing proof formats. The adapter interface records theorem names and assumption sets. The on-tree proof artifact under `formal/rocq/` is the authoritative form. Serialized witness bytes inside `FinalityEvent` have a per-shape layout; the layout is declared by the adapter, not by the boundary.
- Switching mechanisms at runtime ([replication boundary §15](../replication-boundary.md#15-non-goals) keeps this rule).
- Specifying the random-bit or certified-sampler implementation (section 9 lists the plausible shapes).
- Supporting the deployed AvalancheGo network. The Case Studies paper is explicit about this exclusion; the adapter interface inherits it.

---

## 14. Verification

- The medium contract is a documented set of fields. Each field maps to a verifiable artifact: a theorem under `formal/rocq/`, an assumption count, a witness-shape layout. [CbC tiers §Composition](../../cbc-verification-tiers.md#composition-across-subsystems) states the assumption counting rule.
- A stub medium under `MechanismId("stub")` advertises a trivial contract: its safety theorem is `StubSafety` (`∀ e. True`), its safety form is `Deterministic`, and its finality witness shape is `Opaque`. The stub proves the boundary itself ([replication boundary §14](../replication-boundary.md#14-verification)); it also proves the wiring of `MediumContract`.
- A `demo` or `alpha` medium may advertise a contract whose assumption set has `closed: false`. A production shard refuses to run such a medium.
- The nightly gate records theorem assumption counts per medium, exactly the rule in [CbC tiers §Recording the tiers in evidence](../../cbc-verification-tiers.md#recording-the-tiers-in-evidence).
- A host test asserts the safety-form negotiation: a `Deterministic`-required host refuses a `Probabilistic` medium, and the error is a typed shard-binding failure, not a runtime exception.

---

## 15. Open questions

1. **Snowman⋄ slot-equivocation witness.** §7.2 proposes `SnowmanDiamondSlotEquivocation` and notes that the Case Studies paper does not define it. A maintainer (and a research consultation with the F1R3FLY authors) must pin the witness shape.
2. **CBC Casper retrofit.** §12.1 lists the scope of the retrofit. A maintainer must decide whether to retrofit CBC Casper, and if so, in the same deliverable that lands the interface or in a later one.
3. **`/mechanism/contract` wire format.** The neutral endpoint of §10 needs a new protobuf message or an HTTP JSON schema. The parent program must decide (consistent with question 4 of [replication boundary §18](../replication-boundary.md#18-open-questions)).
4. **Fair-bit and certified-sampler implementations.** §9.4 lists three implementations for each. The parent program must pick before Casanova or Snowman⋄ ships.
5. **`check_finality_witness` placement.** The adapter owns the checker. A maintainer must decide whether the checker is an adapter-crate function (today's shape) or a deserialize-plus-call pattern through a shared `WitnessRegistry` service that the boundary owns. The second option reduces duplication when two adapters share a witness shape.
6. **Reference oracle per medium.** [14a tier architecture](../../casper/theory/slashing/design/14a-tier-architecture.md) requires an Oracle tier for CBC Casper. The parent program must state whether every new medium adopts the triple-bisim pattern (Production / Oracle / Harness) and whether the oracle is hand-written or proof-generated (see [extraction infrastructure](./02-extraction-infrastructure.md)).
7. **Equivocation and membership epochs.** The per-commit coalition structure of §6.1 interacts with membership epochs. A medium that changes membership across epochs must document whether `coalition_at(commit)` returns the structure at the commit's epoch or at the current epoch.
8. **Host policy on probabilistic safety.** A production shard must declare its host policy under `host-requires.safety-form`. The parent program must publish the default (likely `deterministic`) and the conditions under which an operator may select `probabilistic` with a bounded `max-epsilon`.
9. **Snowman⋄ liveness binding.** §8.5 and §12 both list Frosty as the separate liveness protocol. A maintainer must pin the Frosty revision and the binding mechanism, and decide whether the Frosty binding is itself a `MediumContract` adjunct or a separate `LivenessAdapter` trait.
10. **`SlotGraded` variant acceptance.** §6 proposes `CoalitionStructure::SlotGraded`. This changes the sum type that [replication boundary §16.2](../replication-boundary.md#162-the-proposed-type) proposes. A maintainer must accept the extension or propose an alternative encoding (for example, a separate `CoalitionStructure::Probabilistic` sibling).

---

## 16. Maintenance

Update this document when the adapter interface changes shape. Status changes of the Casanova, Cordial Miners, or Snowman⋄ adapters travel with their deliverable records, not with this document.
