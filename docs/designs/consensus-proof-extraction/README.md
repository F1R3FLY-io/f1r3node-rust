# Proof-Directed Consensus Extraction

Working directory for the proof-directed consensus extraction research. The work asks whether the repository can pull [CBC Casper](../../casper/GLOSSARY.md) out as the single consensus layer, allow any [replication medium](../../Glossary.md#replication-medium) that supplies a proof of safety and (almost-sure) liveness, and plug CBC Casper, Cordial Miners, Snowman⋄ (the F1R3FLY Avalanche target), and Casanova into the same interface.

## Status

Draft for maintainer review. Created on 2026-12-30; revised the same day after reading four F1R3FLY publications (`For-Meredith_Re-AX-CN01-Configuration-Parametric-C-Specification_2026-12-27_0918.pdf`, `quorum-note.pdf`, `F1R3FLY_Consensus_Case_Studies.pdf`, `F1R3FLY_Proof_Directed_Code_Extraction.pdf`). No story or epic assigned, and nothing in this directory is a decision. Each document ends with an "Open questions" section that lists what a maintainer must resolve.

Not referenced from [docs/README.md](../../README.md). Add a pointer only after the policy options in [02-extraction-infrastructure.md](./02-extraction-infrastructure.md) are decided.

## Documents

| File | Contents |
| --- | --- |
| [00-research-notes.md](./00-research-notes.md) | The 2026-12-29 correspondent proposal distilled against the actual F1R3FLY publications, the repository state, the reference papers, and the open questions it raises. Includes the Casanova / Cordial Miners / Snowman⋄ formalizations |
| [01-adapter-interface.md](./01-adapter-interface.md) | What any consensus algorithm must supply to plug into a proof-carrying `ReplicationMedium`: safety form (deterministic or probabilistic), safety and liveness theorem names, coalition proof (member-indexed or slot-indexed), finality witness checker, equivocation witness, fair-bit or certified-sampler contract. All four target protocols filled in |
| [02-extraction-infrastructure.md](./02-extraction-infrastructure.md) | The standing anti-extraction rule, four policy options for revisiting it (Option D is the F1R3FLY proof-carrying extraction programme), and the infrastructure each option would need. Includes the two distinct probability-service infrastructures |

## Reading order

Read `00-research-notes.md` first. It sets the context, names the four AX-CN01 calculi, maps the proposal onto repository anchors, and distinguishes the four target protocols (deterministic safety for CBC Casper, Cordial Miners, Casanova; probabilistic safety for Snowman⋄).

Read `01-adapter-interface.md` second. It extends the existing [replication boundary design](../replication-boundary.md) with the additions that proof-carrying operation requires. The Snowman⋄ row introduces a slot-indexed `CoalitionStructure::SlotGraded` variant, which is new to the boundary.

Read `02-extraction-infrastructure.md` third. **This document contains the central policy question.** The repository currently rejects proof extraction ([CbC tiers §Binding tier](../../cbc-verification-tiers.md#binding-tier), [slashing tier architecture §4](../../casper/theory/slashing/design/14a-tier-architecture.md#4-why-not-coq-extraction)). The parent program either preserves that rule (Option C), scopes it (Option B), replaces it (Option A), or adopts the F1R3FLY dual-extraction programme (Option D). The F1R3FLY programme is **dual**: protocol extraction produces Rholang rho processes, code extraction produces Rust for pure computational products, and both feed a Certified Rust shard. See `F1R3FLY_Proof_Directed_Code_Extraction.pdf` p. 2 diagram and §1 for the authoritative statement.

## What the parent program is not

- Not a change to the runtime behavior of CBC Casper. Any CBC Casper retrofit is optional and is laid out in [01-adapter-interface.md §12.1](./01-adapter-interface.md#121-cbc-casper-retrofit-question).
- Not a new boundary. The existing [replication boundary design](../replication-boundary.md) is the base; this work extends it.
- Not a revision of the semitopology vocabulary. The [semitopology glossary](../../semitopology/GLOSSARY.md) is the canonical source for `actionable coalition`, `intertwined`, `topen`, `witness function`. The glossary explicitly forbids "coalition logic" as a framework name; this directory follows that rule.
- Not an endorsement of the deployed AvalancheGo network. The F1R3FLY Case Studies paper is explicit: the target is Snowman⋄ (arXiv:2501.15904v1), not the original Avalanche DAG, Snowball, Snowman, or any deployed version. The parent program inherits that exclusion.
- Not a decision that probabilistic finality is admissible on an F1R3FLY shard. [Adapter interface §15 question 8](./01-adapter-interface.md#15-open-questions) records the host policy question; a maintainer must decide.

## How to update

- Edit a document in place when the state of the research changes. Do not spawn a new document per iteration.
- When a maintainer selects an option in `02-extraction-infrastructure.md §4`, record the selection in that document and in [docs/formal-verification.md](../../formal-verification.md).
- When a maintainer pins the Snowman⋄ formulation, record it in [01-adapter-interface.md §12.2](./01-adapter-interface.md#122-avalanche-snowman-via-the-slot-semitopology) and add a `docs/snowman-diamond/` tree with a glossary and a mechanism identifier (`snowman-diamond` is the natural choice).
- When a deliverable from either the Casanova sequence (CAS-D01 … CAS-N01) or the Snowman⋄ sequence (SNOW-D01 … SNOW-H01) lands ([research notes §3.8](./00-research-notes.md#38-proposed-deliverable-sequence)), record it in [docs/ToDos.md](../../ToDos.md) with the appropriate identifier, not in this directory.
