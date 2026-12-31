# Extraction Infrastructure for Proof-Carrying Consensus

- **Status:** draft for maintainer review. Created on 2026-12-30; revised the same day after reading `F1R3FLY_Proof_Directed_Code_Extraction.pdf`. No story or epic assigned. This document asks for a policy decision; it is not a build plan.
- **Extends:** section 4 of the [slashing tier architecture](../../casper/theory/slashing/design/14a-tier-architecture.md), the binding tier of [CbC verification tiers](../../cbc-verification-tiers.md#binding-tier), and sections 6, 7, and 10 of the [replication boundary design](../replication-boundary.md).
- **Companion documents:** [research notes](./00-research-notes.md), [adapter interface](./01-adapter-interface.md).
- **Vocabulary:** [docs/Glossary.md](../../Glossary.md), [Casper glossary](../../casper/GLOSSARY.md), [semitopology glossary](../../semitopology/GLOSSARY.md).

---

## 1. Purpose

This document records what infrastructure the repository would need to produce adapter implementations from proofs, so that a new [replication medium](../../Glossary.md#replication-medium) can satisfy the [adapter interface](./01-adapter-interface.md) by generation rather than by hand. It is structured as a policy document first and a toolchain document second, because the repository currently has a standing rule against proof extraction and no extraction program can proceed without engaging that rule.

The four contributions of this document:

1. State the standing rule, its sources, and the reasons that were recorded for it.
2. Separate the artifacts that the [adapter interface](./01-adapter-interface.md) requires into three groups by what extraction would buy for each.
3. Lay out four policy options for the parent program, with the infrastructure each would need, so that a maintainer can pick one. The fourth option is the F1R3FLY research programme's own answer (`F1R3FLY_Proof_Directed_Code_Extraction.pdf`); it did not appear in the first draft of this document.
4. Note the two distinct probability-service infrastructures that any option must build separately (a fair-bit service for Casanova under ensemble delay, and a certified sampler for Snowman⋄).

This document does not pick the option. It also does not estimate the cost of any option.

---

## 2. The standing anti-extraction rule

Two documents hold the current rule.

**[CbC tiers §Binding tier](../../cbc-verification-tiers.md#binding-tier):**

> This repository rejects proof extraction on purpose. The reasons are in the [tier architecture](../../casper/theory/slashing/design/14a-tier-architecture.md), section 4. The Rust stays idiomatic, the build stays cargo only, and drift is detected rather than prevented.

**[Slashing tier architecture §4 "Why Not Coq Extraction?"](../../casper/theory/slashing/design/14a-tier-architecture.md#4-why-not-coq-extraction):**

1. **OCaml runtime in the test build.** Coq's standard extraction target is OCaml. The extracted code is unidiomatic (booleans become a Coq inductive, polymorphism is lost), and linking the OCaml output into the Rust test build doubles the CI surface and adds an FFI layer.
2. **Project ethos.** `CLAUDE.md` states that the repo builds with cargo and system deps only; Coq extraction is in the rejected auxiliary-toolchain category.
3. **Drift mitigation works without it.** When `formal/rocq/slashing/theories/*.v` changes, `oracle.rs` must be updated in the same PR; CODEOWNERS enforces the review, and the triple-bisim tests detect any residual drift.

The standing architecture is three tiers — Production (Rust), Oracle (hand-translated from Rocq), Harness (in-memory state machine) — with [triple-bisimilarity property tests](../../casper/theory/slashing/design/14a-tier-architecture.md#3-the-triple-bisimilarity-test-pattern) as the closure of the harness-faithfulness gap.

**The F1R3FLY research programme has its own answer, and it is a dual-extraction pipeline.** `F1R3FLY_Proof_Directed_Code_Extraction.pdf` (p. 2 diagram, §1) is explicit that a constructive coalition proof yields **two complementary computational products**:

- **Protocol extraction** produces **Rholang** rho processes and joins. This is the primary output; the central F1R3FLY note on proofs as typed rho processes (cited as [1] in the extraction paper, most likely `generating-the-consensus-logic.pdf`) carries the detail.
- **Code extraction** produces **Rust** for specific pure computational products — error-correcting encoders and decoders, receipt-validated reconstruction artifacts, and witness checkers. This is the secondary output; the extraction paper itself addresses this branch in detail (Theorems A, B, C).

Both branches feed into a **Certified Rust shard** that supplies order, uniqueness, payload availability, and replay. The Rust shard itself is the host runtime; the extraction paper says "The result is a research proposal and a conditional theorem, not an admitted Rust engine", so the shard is a target but not primarily an extraction output.

This directly sidesteps the first two reasons of 14a §4. Rholang output is read by the existing `rholang` crate at runtime; it is data, not an auxiliary toolchain. Rust output for pure codes is committed source. **No OCaml is in the picture.** It changes the shape of the policy question from "do we accept an FFI to OCaml?" to "do we accept a dual proof-directed generator (rho terms + Rust code) and its trust base?" Section 4.4 of this document records this as Option D.

**The parent program's request is to revisit the rule.** A maintainer must decide whether to (a) keep the rule as stated and restrict the parent program to generation targets that fit inside it, (b) scope the rule to its original domain (slashing) and permit extraction for new media, (c) replace the rule outright, or (d) adopt the F1R3FLY dual-extraction programme as the shared mechanism. Section 4 of this document lists the four options.

---

## 3. What the adapter interface demands, and what extraction would supply

The [adapter interface](./01-adapter-interface.md) lists the artifacts each medium must provide. The following table groups them by the role extraction would play.

| Artifact | Role | Could be extracted? | Current closure |
| --- | --- | --- | --- |
| `MediumContract::safety_theorem` and `safety_assumptions` | Names a kernel-checked proof under `formal/rocq/` | No. The proof is the extraction source. | Nightly gate names the theorem and counts assumptions ([CbC tiers §Composition](../../cbc-verification-tiers.md#composition-across-subsystems)) |
| `MediumContract::liveness_theorem` and `liveness_assumptions` | Same | No | Same |
| `MediumContract::check_finality_witness` | Independently checks a witness in `FinalityEvent` | **Yes.** Extraction would make the checker the term assignment of the K-calculus decision rule. | Hand-written today (none in-repo for Casanova, Cordial Miners, or Snowman⋄) |
| `CoalitionProof::intertwined_theorem` or `graded_theorem` | Names a kernel-checked proof | No | Threshold arithmetic for CBC Casper is proved in `formal/rocq/slashing/`; Cordial Miners, Casanova, and Snowman⋄ have no in-tree proof |
| Finality witness serializer and deserializer | Encodes the witness produced by a proof of a decision | **Yes.** This is exactly the extraction target of the correspondent's [research notes §3.8 CAS-R01](./00-research-notes.md#38-proposed-deliverable-sequence). | Hand-written today |
| Vote reconstruction function | Derives a validator's vote from a parent closure | **Yes.** The [research notes §3.3 reconstruction theorem](./00-research-notes.md#33-casanova-ground-evidence) makes the extracted function authoritative. | Not present |
| Highest-lock selection function | Chooses a vote value from the parent closure | **Yes.** The constructive disjunction in the proof matches a Rust `match`. | Not present |
| Ensemble-delay admission controller | A state machine over staging / voting DAG with snapshots | **Yes.** The R calculus gives a per-service term assignment. | Not present |
| Snowman⋄ graded-guard checker and CUT counter | Pure finite computation over Boolean grade vectors | **Yes.** Case Studies Lemma 5 and CUT reduce the check to an order-statistic plus a count. | Not present |
| `FairBitContract::fair_bit` and `CertifiedSampler::draw` | Operational randomness sources | **No.** The proof names a requirement; the implementation is a runtime capability. | Not present |
| Oracle tier of a triple-bisim pattern | Fast, side-effect-free reference against which production is tested | **Yes.** This is the obvious use of extraction. | Hand-translated from Rocq today, for slashing only |
| Production tier (the real adapter) | Idiomatic Rust under `casper/`, `node/`, or a new adapter crate | **Possibly.** The standing rule rejects this. Option D (section 4.4) proposes a middle path. | Hand-written Rust |
| Harness tier (in-memory state machine for proptests) | Shrinkable state machine | **No, by design.** The harness's value is its proptest cost, not its faithfulness; [14a §5](../../casper/theory/slashing/design/14a-tier-architecture.md#5-why-not-harness-as-production) records this. | Hand-written Rust |

Four observations follow from the table.

First, the adapter interface contains a block of **witness checkers and finite derivations** that are the natural output of a term assignment from the K and D calculi. Everyone agrees these are candidates for extraction; the disagreement is about **where the extracted code lands**.

Second, the **Production tier** is the only artifact that the standing rule targets. The Oracle tier, by contrast, is already a hand-translation from Rocq, which the authors of 14a explicitly state should ideally be machine-generated (`§4` first sentence): "The academically pure way to eliminate oracle drift would be Coq Extraction". The authors reject it today for three practical reasons, not for a principled reason.

Third, the **ProbabilityContract implementations** (fair-bit service for Casanova, certified sampler for Snowman⋄) cannot be extracted from a proof of the P-calculus liveness theorem or the Snowman⋄ safety theorem. The theorem names the obligation on randomness; the implementation must be built and audited separately. This is not a policy choice. No extractor turns a probability specification into an entropy source. See section 5.5.

Fourth, the F1R3FLY Proof-Directed Code Extraction paper proposes a **proof-carrying extraction** mechanism that sits between Options A and C: it extracts per-term to Rust with embedded proof witnesses, and the Rust host verifies the witnesses at use. Section 4.4 records it.

---

## 4. Four policy options

The parent program has four options. The options differ in how much of the standing rule changes and in where extracted code lands.

### 4.1 Option A: production-code extraction (replace the rule)

Extraction produces the production adapter. The hand-written Rust under `casper/` becomes generated. The Oracle tier may or may not exist depending on whether a separate reference is still wanted. The Harness tier stays hand-written for proptest shrinking.

This option requires rewriting [CbC tiers §Binding tier](../../cbc-verification-tiers.md#binding-tier) and [14a §4](../../casper/theory/slashing/design/14a-tier-architecture.md#4-why-not-coq-extraction).

**Infrastructure required.**

| Component | Purpose |
| --- | --- |
| Proof compiler | Takes Rocq proofs (or a chosen theorem prover) and emits idiomatic Rust, including generics and lifetimes, inside the adapter crate layout |
| Term-assignment target for Rholang | For the R-calculus parts of a medium that run on Rholang (not every part does) |
| CI job that rebuilds extraction on proof change | Replaces the triple-bisim as the drift closure |
| A trust base record for the extractor | Every bug in the extractor is a soundness bug for every medium; the record states what the extractor is trusted to preserve |
| Ownership policy for extracted files | Who edits them, whether they are committed, how a code review of extracted code is performed |

**Risks (as recorded in 14a §4 and still applying).**

- Extracted Rust is not idiomatic. Rust's trait system, async runtime, and borrow checker do not have a Rocq counterpart. Any extractor must bridge this gap with hand-written glue; the glue itself is unverified.
- The build grows a dependency on the proof toolchain. Cargo must either call the extractor or consume its output through a submodule. Either option changes the developer loop.
- A single extractor bug invalidates every medium. The slashing area's existing three-tier structure contains drift to one tier at a time; extraction trades that containment for proof-source authority.

**What this option buys.** Production code is provably the term assignment of a kernel-checked proof. The binding tier becomes vacuous (there is nothing to bind to a reference, because there is no separate reference). The triple-bisim pattern becomes a drift check between extraction runs.

### 4.2 Option B: oracle-tier extraction (scope the rule)

Extraction produces the Oracle tier of the triple-bisim pattern. The Production tier stays hand-written Rust under `casper/` or the new adapter crate. The Harness tier stays hand-written. Triple-bisim property tests now compare three tiers one of which is **mechanically faithful to Rocq**, which closes the harness-faithfulness gap more tightly than today's hand-translation.

This option **preserves** `§4` reasons 2 and 3 for the Production tier, and it **relaxes** reason 1 for the Oracle tier: the extracted OCaml (or Rust, with an extraction plugin that targets Rust) is inside a test binary, not a production binary. The test binary can live in its own cargo workspace member with its own dependencies.

**Infrastructure required.**

| Component | Purpose |
| --- | --- |
| Rocq extraction configuration | Per-area `Extraction.v` under `formal/rocq/<area>/`, targeting either OCaml or Rust |
| Build integration for the Oracle tier | A cargo test target that calls the extractor and compiles the result for the triple-bisim test binary |
| Trust base record for the extractor | Same as Option A, but confined to the test binary |
| Oracle adapter per medium | Converts between the extracted types and the `SlashingObserver` trait of 14a (or its medium-neutral equivalent) |

**Risks.**

- Build-time extraction has to be a developer-visible step. If extraction is slow or requires OCaml tooling, the developer loop pays. The 14a authors cite this as the primary objection.
- Extraction target choice. OCaml is Coq's native target; MetaCoq and alectryon-adjacent projects have produced Rust-targeted extraction. The maturity of Rust extraction is the question a maintainer must weigh.
- A refactor of the extraction configuration is a Rocq task. Rust reviewers must trust the extraction setup rather than review it directly.

**What this option buys.** The Oracle tier is mechanically synchronized with Rocq. The triple-bisim test becomes a check between hand-written Production and machine-extracted Oracle, which is the architecture 14a §4 names as "the academically pure way" and declined on practical grounds. The policy change is narrow: extraction is permitted inside the test build, rejected inside the production build.

### 4.3 Option C: witness-checker extraction (preserve the rule)

Extraction produces only the finality witness checkers, the vote reconstruction function, the highest-lock selection function, the Snowman⋄ graded-guard/CUT checker, and any other finite, pure, side-effect-free terms whose correctness follows constructively from the K-calculus and D-calculus proofs. These functions live inside the adapter crate as ordinary Rust modules, imported by the production code and by the tests.

This option **preserves** the standing rule for the main production implementation and reads it as not applying to pure witness-checker functions that have no runtime or FFI footprint. The Rocq proof carries the derivation; the Rust function is the extraction target and lives as a committed source file. No build-time extraction; the file is regenerated when the proof changes and committed in the same PR.

This is the smallest policy change. The rule stays as written; the interpretation is that it applies to the stateful Rust (networking, storage, async runtime, consensus state) that the 14a §4 arguments are about, not to the finite, pure, side-effect-free witness checkers that the adapter interface requires.

**Infrastructure required.**

| Component | Purpose |
| --- | --- |
| Proof-compiler shim for pure terms | Reads the proof, emits a Rust source file, pretty-prints it, and writes it under `casper/src/witness/` (or the equivalent adapter location); it does not touch anything stateful |
| Convention file | States the format of generated modules, a header that names the proof revision, and a check that the Rust compiles; the generated file carries its proof-source digest |
| Code review policy for generated files | Rust reviewers accept the generated file on the strength of the proof review, not line by line |
| CI job | Rebuilds the generator from the proof, compares to the committed file, fails if they disagree |

**Risks.**

- The boundary of "pure witness checker" is a judgment call. The highest-lock selection function (constructive, finite, pure) is clearly inside. The ensemble-delay admission controller (stateful, time-dependent) is clearly outside. Intermediate cases exist.
- A hand-written adapter that does not use the generated checker is accepted. This is a feature (it preserves the standing rule for the main body) and a weakness (the main body is still unproved against the proof; the triple-bisim keeps that closure).

**What this option buys.** The proof-directed parts of the adapter interface — witness checkers, reconstruction, selection — are generated. The rest of the adapter stays hand-written and triple-bisim-tested. The standing rule and its reasons stay intact.

### 4.4 Option D: dual proof-carrying extraction (adopt the F1R3FLY programme)

The F1R3FLY research programme produces **two complementary computational products** from one constructive coalition proof. The protocol branch produces **Rholang**; the code branch produces **Rust**. Both are proof-carrying: the generated Rholang term is witnessed by a proof-relevant encoding relation, and the generated Rust code embeds proof witnesses that the host re-verifies at use.

```mermaid
flowchart TB
  P[Constructive coalition proof<br/>Consensus proposition + relational or storage refinement]
  PE[Protocol extraction<br/>produces Rholang rho processes and joins]
  CE[Code extraction<br/>produces Rust encoding and<br/>verified recovery]
  S[Certified Rust shard<br/>Order, uniqueness,<br/>payload availability, replay]
  P --> PE --> S
  P --> CE --> S
```

**Protocol extraction (primary output: Rholang).** The central F1R3FLY note cited as [1] in `F1R3FLY_Proof_Directed_Code_Extraction.pdf` — most likely `generating-the-consensus-logic.pdf` — carries the detail of extracting rho processes from coalition-proof witnesses. The abstract shape is a Curry–Howard term assignment that takes `All` and `One` proof constructors to joins (`for … <- …` combinators) and takes dependent-sum witnesses to tagged records. The output is a `.rho` file that the existing `rholang` crate executes without a new toolchain.

**Code extraction (secondary output: Rust).** `F1R3FLY_Proof_Directed_Code_Extraction.pdf` addresses this branch specifically. Its three meta-theorems are the trust base:

- **Theorem A (relational code extraction).** Given a proof of the separation predicate `Sep(π, F, E_er)`, a total decoder with a checkable fitting witness exists.
- **Theorem B (proof-directed code synthesis).** Given a receipt-refined coalition proof, the holder calculus derives a maximum universally reconstructible message dimension and constructs a Reed–Solomon code attaining it.
- **Theorem C (coded prefix consistency and conditional availability).** The Cordial Miners refinement supplies a payload-reconstruction and decoded-prefix consistency theorem under named availability premises.

The Rust side generates per-holder encoder/decoder pairs, witness constructors, and receipt-validated artifacts, materialized as values of a `CertifiedCodedConsensus` type. The host re-verifies the embedded witness before use.

**Certified Rust shard (host).** The abstract says: *"The result is a research proposal and a conditional theorem, not an admitted Rust engine."* The Rust shard is the ultimate host; it runs the extracted Rholang and embeds the extracted Rust codes. Hand-written Rust outside the extracted modules — networking, storage, async runtime, consensus state — stays hand-written.

The paper's own status (p. 23): *"focused mechanization and prototype of the receipt-refined extraction fragment, not production adoption."* Option D is a research-adoption programme, not a ready-to-ship policy.

**Infrastructure required.**

| Component | Purpose |
| --- | --- |
| Rholang proof compiler (protocol branch) | Reads a coalition-proof derivation, emits `.rho` source via the R-calculus term assignment of paper [1]; output is committed under the adapter crate's resources |
| Rust proof compiler (code branch) | Reads a proof of the Theorem-A/B/C fragments, emits Rust source with structured proof metadata; output is committed Rust source |
| `CertifiedCodedConsensus` Rust type and its boundary runtime | The emitted Rust code materializes as values of this type; the host runtime checks the embedded witnesses before use |
| Separation-extraction adapter | For each medium with error-correction needs, the R-calculus side of the proof is given a term assignment; the paper focuses on Cordial Miners receipts and Reed-Solomon codes |
| Trust base record for both extractors and the three meta-theorems | The meta-theorems are the proof obligations; a kernel-checked mechanization is the trust closure for the Rust branch, and paper [1]'s own meta-theorem is the trust closure for the Rholang branch |
| Build integration | Both extractors are build steps; their outputs are committed source (`.rho` files for protocol, `.rs` files for code); consistent with Option C's committed-file discipline |
| Boundary with the triple-bisim pattern | The emitted Rust can be the Production tier (Option D fits Option A's slot), the Oracle tier (Option D fits Option B's slot), or only the witness-checker modules (Option D fits Option C's slot); the choice is per-medium. The emitted Rholang runs on the shard and is verified by the Rholang interpreter's existing semantics |

**Risks.**

- The three meta-theorems (A, B, C) must be mechanized before the Rust branch is sound. The F1R3FLY paper gives abstract proofs; a kernel-checked mechanization is the next step.
- Paper [1]'s own meta-theorem (that the proof-to-rho term assignment preserves the intended semantics) must be mechanized before the Rholang branch is sound. The umbrella `F1R3FLY_Proof_Carrying_Consensus_Proposal.pdf` records the dependency.
- The paper restricts extraction to constructive, deterministic proofs (p. 11–13). Probabilistic proofs — that is, Snowman⋄'s safety proof — are **not** covered. Snowman⋄'s witness-checker still fits Option D (the CUT count is pure finite, extractable to Rust on the code branch; the per-poll admission logic extractable to Rholang on the protocol branch), but the safety theorem itself does not pass through either extractor; the certificate is shipped as data and checked at the boundary by a hand-written probabilistic kernel.
- The Rust branch names the output as a `CertifiedCodedConsensus` type with structured proof metadata. A production shard must either accept the proof metadata as part of the ABI of every certified function or erase the metadata and defer to the triple-bisim pattern.
- The code branch's receipts-refined form targets Cordial Miners specifically (Theorem B constructs a Reed-Solomon code for a given holder expression). Extending the mechanism to Casanova's vote reconstruction or Snowman⋄'s graded-Boolean coherence is a separate research step on the Rust branch; the Rholang branch is general.

**What this option buys.**

- **No OCaml anywhere.** The Rholang branch is read by the existing `rholang` crate at runtime, not compiled through a new toolchain. The Rust branch generates Rust source, compatible with the cargo-only ethos.
- **Shared mechanism with the F1R3FLY research programme.** The on-tree work and the publications programme reinforce each other.
- **Dual proof-carrying guarantee.** The Rholang term carries its derivation; the Rust code carries its embedded witness. Where Option C generates a function and trusts the proof review, Option D generates a function **plus a runtime witness** that any consumer can re-verify.
- **The Rust shard stays largely hand-written.** Only the pure computational products (codes, witness checkers, per-holder encoders/decoders) are generated. Networking, storage, async runtime, and consensus state are hand-written Rust, which matches the existing repository discipline.

### 4.5 Comparison

```mermaid
flowchart LR
  subgraph O_A["Option A: production extraction"]
    PA[Hand-written Harness] --> TA
    PBG[Generated Rust Production] --> TA
    TA[Drift check between<br/>extraction runs]
  end
  subgraph O_B["Option B: oracle extraction"]
    HPB[Hand-written Production] --> TB
    OGB[Generated Oracle] --> TB
    HHB[Hand-written Harness] --> TB
    TB[Triple-bisim]
  end
  subgraph O_C["Option C: witness-checker extraction"]
    HP[Hand-written Production,<br/>imports generated Rust checkers] --> TC
    OH[Hand-written Oracle] --> TC
    HH[Hand-written Harness] --> TC
    TC[Triple-bisim +<br/>regenerate-on-change gate]
  end
  subgraph O_D["Option D: dual proof-carrying extraction"]
    GRho[Generated Rholang processes] --> SH[Rust shard host<br/>runs Rholang,<br/>re-verifies witnesses]
    GRust[Generated Rust codes<br/>with embedded witnesses] --> SH
    HWH[Hand-written Harness] --> SH
    SH --> TD[Boundary re-verifies witnesses +<br/>optional triple-bisim]
  end
```

| Dimension | Option A | Option B | Option C | Option D |
| --- | --- | --- | --- | --- |
| Changes to [CbC tiers §Binding tier](../../cbc-verification-tiers.md#binding-tier) | Replace | Scope to production | Preserve | Add proof-carrying witnesses as a new binding form; Rholang output is already covered by the existing Rholang interpreter semantics |
| Changes to [14a §4](../../casper/theory/slashing/design/14a-tier-architecture.md#4-why-not-coq-extraction) | Rewrite | Scope to production | Preserve | Reason 1 (OCaml) fully resolved — no OCaml anywhere; reason 2 (ethos) resolved — Rholang is data read by the existing crate, Rust output is committed source; reason 3 (drift) becomes "witness re-verification" |
| Cargo-only build | No | Possibly (with Rust-target extraction) | Yes | Yes |
| What is generated | Production Rust | Oracle Rust / OCaml | Pure witness-checker Rust | Rholang rho processes (protocol branch) + Rust codes with embedded witnesses (code branch) |
| What extraction bugs can break | Any part of any adapter | The Oracle tier, i.e., the reference | The witness checkers, which the triple-bisim still covers | Protocol-branch bugs are caught by the Rholang interpreter's semantics; code-branch bugs are caught at use by the embedded witness check |
| Triple-bisim role | Drift between extraction runs | Production vs. extracted Oracle | Production vs. hand-written Oracle, generated checkers on both sides | Optional: boundary witness check subsumes most drift detection |
| Developer loop cost | High (extractor rebuild on each proof change) | Medium (test-only extractor) | Low (committed generated files) | Medium (both extractors rebuild on proof change, but output is committed `.rho` and `.rs` source) |
| Fits CBC Casper retrofit | Needs full rewrite | Needs only Oracle swap | Needs only witness-checker swap for new finality shapes | Needs the three Rust meta-theorems and the paper-[1] rho meta-theorem mechanized; retrofit is incremental |
| Fits Snowman⋄ | Yes, but no protection against probabilistic-safety bugs | Yes, if the Oracle encodes the probabilistic kernel | Yes for the CUT checker; the probabilistic kernel stays hand-written | Yes for the CUT checker (Rust) and the per-poll admission logic (Rholang); probabilistic safety needs a hand-written kernel |

A maintainer's pick depends on four judgments: whether cargo-only is a hard constraint (Options C and D are the full fits), whether the current Oracle hand-translation is a felt pain (Options B and D target this), whether proof-source authority over production code is worth the toolchain and review changes (Option A), and whether the F1R3FLY research programme's proof-carrying extraction mechanism is adopted as the shared infrastructure (Option D).

The four options are not mutually exclusive. A maintainer can select Option C for witness checkers today and Option D for the Cordial Miners receipts path when the three meta-theorems are mechanized.

---

## 5. Toolchain details, by option

### 5.1 Proof host

Three candidate hosts for the proofs:

| Host | Fit | Notes |
| --- | --- | --- |
| Rocq (Coq) | Current repository choice; existing proofs under `formal/rocq/` | Extraction targets OCaml by default; Rust extraction is a plugin, not a mainline feature |
| Lean 4 | Richer tactic language; native code generation to C | Would require a parallel on-tree proof base; migration from Rocq is a separate project |
| F* | Native Rust-like extraction (to F*-target languages, with Low* for low-level code) | Not used in this repo; would be a new toolchain |

The standing decision is Rocq. A policy choice to change the host is orthogonal to the four options above and is out of scope for this document.

The F1R3FLY Proof-Directed Code Extraction paper does not pin a host. Its three meta-theorems are stated at a kernel-neutral level; a Rocq mechanization is a natural first target because the rest of the repository's proofs are Rocq.

### 5.2 Extraction target

For Options A, B, and D the extraction target matters.

| Target | Fit | Notes |
| --- | --- | --- |
| OCaml (mainline) | Mature; the default Coq extraction target | Requires OCaml in the test or production build (14a §4 reason 1) |
| Haskell (mainline) | Mature | Same objection as OCaml |
| Scheme (mainline) | Mature; the smallest runtime | Same objection |
| Rust via `coq-of-rust` or `rocq-of-rust` | Maturing | No official mainline support; plugin quality varies; may be good enough for Option B's Oracle tier |
| Rhoᴸ: Rholang from a coalition-proof derivation (Option D protocol branch) | Research prototype | Output is a `.rho` file; executed by the existing `rholang` crate at runtime; no new toolchain needed |
| Rust with embedded proof witnesses (Option D code branch) | Research prototype | Output is a committed `.rs` file; the host re-verifies the embedded witness at use |
| Hand-shim through FFI | Any target | Adds an FFI layer; 14a §4 cites this as a problem |

For Option C the target is Rust, by construction: the generator is a separate program that reads proof artifacts and writes Rust source. It does not need to be a general-purpose extractor; it needs only to handle the finite, pure cases the adapter interface names.

For Option D the target is dual (Rholang + Rust); the two branches of §4.4 are independently configurable. A medium may take only one branch — a medium with no error-correction obligation needs only the protocol branch, and a medium whose protocol logic is small but whose storage layer is complex needs mostly the code branch.

### 5.3 Term-assignment bridge (the R calculus)

The [research notes §3.1](./00-research-notes.md#31-the-four-ax-cn01-calculi) names a typed rho calculus (R) that produces executable witness constructors in Rholang. **Under Option D, the protocol branch of extraction is exactly this term assignment.** The central F1R3FLY note on proofs as typed rho processes (paper [1] in the extraction paper's references, most likely `generating-the-consensus-logic.pdf`) carries the detail. The adapter interface does not force every medium to use Rholang, but the proof system itself maps naturally onto it.

The cases are:

- A medium whose consensus logic runs as Rholang deploys uses the protocol branch directly: the generated `.rho` file is loaded by the adapter and executed by the Rholang interpreter.
- A medium whose consensus logic runs as hand-written Rust uses the R calculus only as a specification device: the proof names what a correct process would do, and the hand-written Rust is held to that specification by the triple-bisim pattern. Option D still produces the generated Rholang as a reference oracle.
- A medium with error-correction storage uses the code branch: the generated `.rs` file is compiled into the adapter crate.

All three paths are compatible with Option D. The protocol-branch output is committed under the adapter crate's resources (for example, `casanova/src/rho/decide.rho`); the code-branch output is committed under `casanova/src/witness/` (for example, `casanova/src/witness/reed_solomon.rs`).

### 5.4 Trust base record

Every option adds a trust base. The [CbC tiers §Composition](../../cbc-verification-tiers.md#composition-across-subsystems) rule requires that assumption sets are counted. The extraction infrastructure has its own assumptions, and those must be counted separately.

| Option | New trust assumptions |
| --- | --- |
| A | The extractor; the generated-code review policy; the toolchain availability; the Rust-target plugin if any |
| B | The extractor (test-binary only); the toolchain availability |
| C | The generator for witness-checker terms; the committed-file policy; the regeneration CI job |
| D | For the protocol branch: paper [1]'s own meta-theorem that the proof-to-rho term assignment preserves the intended semantics; the committed `.rho` file policy. For the code branch: the three meta-theorems (A, B, C) of the F1R3FLY Proof-Directed Code Extraction paper; the `CertifiedCodedConsensus` runtime check; the committed `.rs` file policy |

The trust base record is a one-page document that lists each assumption, names the reviewer, and pins the generator revision. For Options A, B, and D, it belongs under `docs/formal-verification.md` as a new section; for Option C it belongs with the generator's README.

### 5.5 Probability service infrastructure (independent of option)

The [adapter interface §9](./01-adapter-interface.md#9-the-probability-contract-media-with-randomness) states two distinct contracts: a `FairBitContract` for Casanova under ensemble delay and a `CertifiedSampler` for Snowman⋄. No extraction option discharges either. The services must be built and audited separately.

Three implementation choices from §9.4 of the interface document imply three infrastructure programs for each contract.

**Fair-bit service (for Casanova under ensemble delay).**

| Service kind | Infrastructure needed |
| --- | --- |
| In-process RNG | An entropy-policy record under `docs/crypto/`; integration with the per-validator key store; a kernel-checked contract that the seed is secret from the adversary and uniform |
| `rho:system:fairBit` | A new system process (see [docs/rholang/](../../rholang/) system processes); a kernel-checked contract on its implementation; a permission policy that restricts callers |
| External beacon (drand or similar) | A transport service that pulls beacon rounds; a [consensus runtime](../../Glossary.md#consensus-runtime) consumer that binds the beacon round to a validator draw; a kernel-checked contract that the beacon's published guarantee satisfies the four fairness obligations |

**Certified sampler (for Snowman⋄).**

| Service kind | Infrastructure needed |
| --- | --- |
| In-process PRF | A per-validator certified PRF with a certified seed; the output is a `SampleVector`; a kernel-checked contract that the PRF is uniform, drawn before responses, and nonanticipating |
| `rho:system:certifiedSampler` | A new system process; a kernel-checked contract on its sampling implementation |
| External beacon | A transport service plus a sampling adapter that uses the beacon round as a seed; a kernel-checked contract that the beacon output seeds a uniform draw over `[k]` |

A production shard that advertises `LivenessKind::AlmostSureFromFairRandomness` must pin a `FairBitContract` implementation. A production shard that advertises Snowman⋄ must pin a `CertifiedSampler` implementation. A shard that advertises both (hypothetically a Snowman⋄ shard with Casanova-style randomized sub-protocols) must pin both.

---

## 6. CI, gates, and claims

Regardless of option, the parent program interacts with three existing CI surfaces.

### 6.1 Nightly formal gate

[`scripts/ci/check-formal-invariants.sh`](../../../scripts/ci/check-formal-invariants.sh) runs `coqchk` on named theorems and counts assumptions ([CbC tiers §Composition](../../cbc-verification-tiers.md#composition-across-subsystems)). Each medium adds a row:

```
# Name the MainTheorem and its expected assumption count.
# A mismatch is a verification failure.
CasanovaSafety:                              0
CasanovaAsLiveness:                          2    # NetworkModel and ProbabilityContract
SnowmanDiamondConditionalPrefixConsistency:  3    # NetworkModel, CertifiedSampler, HostRefinement
```

### 6.2 Binding-tier tests

The triple-bisim tests for slashing are the template ([14a §3](../../casper/theory/slashing/design/14a-tier-architecture.md#3-the-triple-bisimilarity-test-pattern)). Each medium adds its own. Under Option A the Harness-vs-Production pair becomes a drift check between the extractor and the proof source. Under Option B the Harness-vs-Oracle-vs-Production structure stays, with the Oracle extracted. Under Option C the structure stays unchanged for everything except the generated witness-checker modules. Under Option D the structure stays with an additional runtime witness check on every certified function call.

### 6.3 Claim records

Each medium adds a claim under [docs/claims/](../../claims/). The claim identifies the theorem artifacts by digest ([CbC tiers §Recording the tiers in evidence](../../cbc-verification-tiers.md#recording-the-tiers-in-evidence)). The `MediumContract` fields in `consensus.contract` (see [adapter interface §11](./01-adapter-interface.md#11-shard-binding-additions)) are the runtime side of the same record. A later change to any artifact returns the claim to pending.

Under each extraction option the claim has a different artifact list:

| Option | Artifacts the claim pins |
| --- | --- |
| A | The proof; the extractor revision; the generated production files |
| B | The proof; the extractor revision; the generated Oracle; the hand-written Production; the Harness |
| C | The proof; the generator revision; the generated witness-checker files; the hand-written Production; the hand-written Oracle; the Harness |
| D | The proof; the three meta-theorems' mechanization; the extractor revision; the generated Rust files with embedded witnesses; the hand-written Production (where applicable); the Harness |

---

## 7. What this document does not decide

- **Which option to adopt.** Section 4 lays out the four; section 8 lists what a maintainer must decide.
- **Which proof host.** Rocq is the standing choice. A change to the proof host is an orthogonal decision.
- **Which medium ships first.** [Research notes §7 question 6](./00-research-notes.md#7-open-questions-for-maintainer-review) records this; the F1R3FLY Case Studies paper recommends starting with Cordial Miners.
- **The fair-bit or certified-sampler implementation.** Section 5.5 lists the three families for each. The parent program must pick before shipping a randomized medium.
- **Host policy on probabilistic safety.** [Adapter interface §15 question 8](./01-adapter-interface.md#15-open-questions) records this decision. It gates Snowman⋄ adoption.

---

## 8. Decision points for maintainer review

A maintainer must resolve the following before infrastructure work begins.

1. **Option A, B, C, or D.** This is the central question. The answer sets the scope of every downstream task. Options C and D may compose (Option C for existing areas, Option D for the F1R3FLY Cordial Miners receipts path).
2. **If Option A: scope of the rewrite.** §4.1 lists the infrastructure. A maintainer must decide whether the rewrite applies to new media only, to new media plus the CBC Casper retrofit, or to every medium at once.
3. **If Option B: extraction target.** OCaml, Rust via plugin, or another target. The decision gates the build integration.
4. **If Option C: the "pure witness checker" boundary.** §4.3 records the judgment call. A maintainer must pin the rule, for example by naming a trait (`WitnessChecker`) and stating that only implementors of that trait are permitted to be generated.
5. **If Option D: trust-base mechanization timing.** The code branch needs the three meta-theorems (A, B, C) mechanized; the protocol branch needs paper [1]'s own meta-theorem mechanized. A maintainer must decide whether mechanization is a prerequisite of the first use, whether early use is permitted on a research-tier basis with a tracked debt, and whether the two branches share a mechanization milestone or ship independently.
6. **Fair-bit service and certified sampler.** §5.5 lists three implementations for each. The parent program must pick before Casanova or Snowman⋄ ships.
7. **Trust-base record location.** For Options A, B, and D, this is a new section of [`docs/formal-verification.md`](../../formal-verification.md); for Option C, it lives with the generator. A maintainer must confirm.
8. **Interaction with the slashing area.** The slashing area has the standing triple-bisim architecture. A maintainer must decide whether this document's option applies to slashing (changing the slashing closure) or leaves slashing on its current pattern (making the extraction pipeline a new-media-only program).
9. **Snowman⋄ probabilistic safety under Option D.** Option D does not extract probabilistic-safety proofs. The probabilistic kernel stays hand-written. A maintainer must decide whether this is acceptable or whether an Option-D extension for probabilistic kernels is on the research roadmap.

---

## 9. Maintenance

Update this document when a maintainer selects an option (section 4), when a trust-base record lands, or when the standing rule in [CbC tiers §Binding tier](../../cbc-verification-tiers.md#binding-tier) changes. Do not update it when a specific medium's adapter lands; that belongs with the medium's deliverable record.
