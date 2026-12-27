# Reified RSpaces decision register

This register is the normative record of the decisions that govern the Reified RSpaces campaign.
It restates the decisions of the realignment plan, which the user approved on 2026-10-04 [[PLAN](#ref-plan)].
It adds no decision of its own.
The [glossary](glossary.md) defines the terms, and the [README](README.md) lists the campaign documents and phases.

The [design record](design-record/README.md) keeps the design ledger of 2026-08-15 as history.
Where this register and the ledger differ, this register applies.

## How to use the register

- Cite an entry by its anchor, for example `decision-register.md#decision-18`, `#m-1`, or `#i-19`.
- Read the table of an entry for its date, its status, and its supersession links.
- Read the statement for the decision itself, and the reason for its rationale.

The plan quotes the words of the user for some decisions, and the entries keep these words in double quotes.
Decisions 19 to 65 override the earlier plan sections where they conflict.
The minimal-footprint revision (M-1 to M-5) overrides the target architecture of the plan where they conflict.

## Terms used in this register

- **Plan:** the realignment and completion plan [[PLAN](#ref-plan)].
- **Ledger:** the design ledger of 2026-08-15 in the [design record](design-record/2026-08-15-design-ledger.md). It is history, not a specification.
- **Baseline:** the node code without the campaign changes. The plan calls it HEAD. It was the commit `e748426` until the merge of [decision 44](#decision-44), and the commit `4d67b5ccc` from that merge to merge 1. Merge 1 moved it to `4c58a925f` ([decision 89](#decision-89)), and merge 2 moves it to `702496775` ([decision 90](#decision-90)).
- **Codex:** the earlier agent session that ran the campaign from 2026-10-01 to 2026-10-03 and diverged from the design.
- **Phase:** one of the plan steps P0 to P12. The [README](README.md#campaign-phases) lists them.
- **pgmcp:** the service that indexes the workspace and holds the tracker of the campaign.
- **Epic and leaf:** items of the pgmcp tracker. The epic is `reified-rspaces-mettatron-migration` (pgmcp id 5582).
- **Relay:** a user approval that the tracker records word for word: VPI-1 (verification policy), AAI-1 (acceptance amendment), TRI-1 (tracker dispositions), and SIG-F (F1r3lang readiness signal).
- **Arbitration:** an independent design review that the plan cites by item, for example H10.
- **Design pass labels:** in decision 19, D1 to D7 are items of the P1 design pass. C1 to C10 are items of the P2 pass, and UD-1 to UD-9 are items of the P3 pass.
- **P4 items:** A1 to A25 are the items of the P4 design pass and its arbitration. Section F of the P4 design report lists them. The report is outside the repository.
- **P5 labels:** P5a to P5e are the sub-phases of P5. F1 to F21 are the design choices that the P5 design report asks the user to approve. S1 to S7 and E1 to E5 are the corrections of the P5 readiness review. Both reports are outside the repository.
- **`K_retire`:** a single-channel continuation that the P5 agents synthesize to retire one stored record with a consume.
- **Fix rules:** FR-1 to FR-10 are the rules of the P1 fix passes, and FR-1', FR-5', FR-7', and FR-9' are their round-2 forms. The [substrate section of the design](design.md#substrate) lists them.
- **Ledger labels:** DELTA A is the ledger rule that spaces persist in the one RSpace, which owns checkpoint, replay, and reset. D1 to D13 name defects of the legacy branch.
- **Audit labels:** K1 to K17 name the change clusters of codex. For example, K5 is the removal of the COMM produce sort.
- **Contract item:** `rrs-reducer (6)` means item 6 of the original task contract `rrs-reducer`.
- **Crates:** `casper` is the consensus crate, `rspace++` holds RSpace, `models` holds the Par types, and `rholang` holds the interpreter.
- **EPathMap and EPM1:** EPathMap is the PathMap value of Rholang, written `{|…|}`. EPM1 is its trie-based representation on the feature/mettail branch.
- **FLT:** a Foreign Language Term, which is a scoped term of an installed guest language in F1r3lang.
- **GSLT:** a graph-structured lambda theory: the form in which F1r3lang defines a language, with its sorts, term constructors, equations and rewrites.
- **URI binder:** a `new` binder with a URN, such as ``new x(`rho:io:stdout`)``.
- **Base:** the branch `feature/cost-accounted-rho`, which this branch merges. Merge 1 took it at `4c58a925f` ([decision 89](#decision-89)), and merge 2 takes it at `702496775` ([decision 90](#decision-90)).
- **DR file:** the decision records of the base, `docs/casper/theory/cost-accounting-decision-records.md`. A cite such as "DR file, lines 12959-12961" names lines of this file, which merge 2 takes unchanged from `702496775`.
- **Labels of the base:** DR-75 to DR-135 are decision records in the DR file. A label such as DR-114 T7, DR-129 E1 or DR-135 R4 names an item of a record. The rule P2 of DR-114 and the test F7 of DR-129 are such items. P-1 and P-6 are properties of DR-132.
- **C4 labels:** C4 is the work item of merge 2 for owner refusals inside a space transaction. Its design report asks the questions Q1 and Q2. Its arbitration gives the findings F1 to F13 and the classification B1, by which the machinery continuations are system work.
- **Labels of decisions 117 to 121:** one design covers decisions 102 and 103 and the item C4. Its open points are Q-102-1 to Q-102-3, Q-103-1 to Q-103-4 and Q-C4-1. G1 to G10 name the defects and the gaps of its arbitration, and S1 to S6 name the reductions. R-A and R-B are the options of question Q-102-3. O-1 to O-5 are the open points of decision 112, and B-1 is an item of its plan. R0 and R1 are the captures of decision 120.
- **Machinery continuation:** a continuation that the Reified agent synthesizes to keep the protocol state of a space. `K(v)` takes the counter record (`spaces/counter.rs`), and `K_anchor` consumes the config record (`spaces/anchor.rs`, [decision 92](#decision-92)). `K_lift` lifts a stored record for a settle (`spaces/settle.rs`), and `K_retire` retires one stored record (`spaces/disciplines/scan.rs`).
- **Positional failure:** an error of a staging that depends on the state of the space at the place of its transaction. A later state can remove it. The errors are `CellOccupied`, `CapacityExceeded` and `NestedCommitGuard` (`spaces/errors.rs:261-265`). Such a transaction commits only its anchor ([decision 92](#decision-92)).
- **Oracle mode:** the mode of the File I/O FIPS in which each node owns its external store. Play calls the service once for each call and records the reply, and replay delivers the record. Nothing undoes an external write (DR-114).
- **Kind seams plan:** the plan "Reified RSpaces: review of reuse and extension, and a refinement plan" [[KSPLAN](#ref-ksplan)], which the user approved on 2026-12-01. A seam is a place where a [space kind](glossary.md#space-kind) gives its own behavior: a trait item or a row of the registry ([decision 127](#decision-127)). The kind seams plan reviews how a new space kind plugs into the node, and it refines the seams. The kind seams work is the work of this plan, and its epic in the pgmcp tracker is `reified-rspaces-kind-seams` (pgmcp id 14747).
- **Labels of decisions 138 to 152:** the labels of the kind seams plan collide with earlier labels, so each document adds a prefix. KP-0 to KP-7 are its packages P0 to P7, with the parts KP-1a, KP-1b, KP-5a, KP-5b, KP-5c, KP-7a and KP-7b. KF-1 to KF-22 are its findings F1 to F22, and KR-1 to KR-9 are its rules K1 to K9 for a space kind. KM-1 to KM-13 are the needs M1 to M13 of a MeTTaTron space. A code comment names a finding without the prefix, for example "finding F11" beside its decision number. The kind seams plan and the pgmcp notes also write the labels without the prefix.
- **`ca-canary` and the base change:** `ca-canary` is the branch that replaces `feature/cost-accounted-rho` as the target branch of the cost accounting. The base change moves Reified RSpaces onto it ([decision 153](#decision-153)), by the plan of the base change [[CAPLAN](#ref-caplan)]. Its epic in the pgmcp tracker is `reified-rspaces-ca-canary` (pgmcp id 14811). In decisions 153 to 166, the old base is `feature/cost-accounted-rho` at `702496775`.
- **Labels of decisions 153 to 166:** B1 to B20 are the rulings of the user, and M0 to M11 are the phases of [[CAPLAN](#ref-caplan)]. A to F are the classes of its manifest, and E1 to E25 are the edits of the [base edit register](design.md#ca5-base-edit-register) of the design. R0 to R7 are the rules of its replay design, and L1 to L10 are its lemmas. C1.1 to C1.9 are its cost rules, C3 is its table of numbers, and C5 is its list of cost checks. Earlier entries use some of these labels for other items, for example C4 and B-1. Decisions 153 to 166 use the meanings of this entry.
- **Working decisions of the base change:** the port names its choices of phases M5 and M6 of [[CAPLAN](#ref-caplan)] with working labels. A comment cites a working decision in the form "decision D18", and the labels go from D9 to D31. [Part CA1.4 of the design](design.md#ca14-the-working-decisions-of-the-port) states each working decision that the code cites, with its rule and its entry. These labels are not the items D1 to D7 of [decision 19](#decision-19) or the defects D1 to D13 of the ledger labels.
- **Code citations of the old base:** a citation that starts with a commit, for example `96e0edbd7:rspace++/src/rspace/space_matcher.rs:351-360`, names the file at that commit. The earlier entries use this form for code that the branch `ca/feature-reified-rspaces` does not hold. The commit `96e0edbd7` is the head of `feature/reified-rspaces`, which stays unchanged on origin ([decision 153](#decision-153)).
- **Acronyms:** API is application programming interface, ABI is application binary interface, AST is abstract syntax tree, and CLI is command-line interface. TLA+ is the specification language of the TLA model checks.

## Index

| Entry | Title | Date | Status |
|---|---|---|---|
| [Decision 1](#decision-1) | Scope rule | 2026-10-03 | In force |
| [Decision 2](#decision-2) | MeTTaTron space held | 2026-10-03 | In force |
| [Decision 3](#decision-3) | F1r3lang ownership | 2026-10-03 | In force |
| [Decision 4](#decision-4) | Parser isolation | 2026-10-03 | In force. On `ca-canary`, [decision 154](#decision-154) replaces item 4: the node pins the parser revision, with no `[patch]` |
| [Decision 5](#decision-5) | Realignment method | 2026-10-03 | In force |
| [Decision 6](#decision-6) | Milestone commits | 2026-10-03 | Fixture part superseded by decision 18. [Decision 112](#decision-112) needs the fixture commit again |
| [Decision 7](#decision-7) | Namespace tag 0xE0 | 2026-10-03 | In force |
| [Decision 8](#decision-8) | Agent-shaped API | 2026-10-03 | In force |
| [Decision 9](#decision-9) | Approved design proposals | 2026-10-03 | In force. Item 1 (the theory seam) implemented in P7 step 4, with the slot of decision 74 |
| [Decision 10](#decision-10) | Parser branch name | 2026-10-03 | In force. On `ca-canary`, the parser branch is `feature/reified-rspaces-ca-canary` ([decision 154](#decision-154)) |
| [Decision 11](#decision-11) | Head-only matching | 2026-10-04 | In force |
| [Decision 12](#decision-12) | Lane rule | 2026-10-04 | In force |
| [Decision 13](#decision-13) | Verification command defaults | 2026-10-04 | In force. Amended by [decision 137](#decision-137) |
| [Decision 14](#decision-14) | Rocq line-reference audit | 2026-10-04 | In force |
| [Decision 15](#decision-15) | Empty-state hash fixture | 2026-10-04 | Fixture commit superseded by decision 18. [Decision 112](#decision-112) changes the hash once. On `ca-canary`, the hash does not change ([decision 155](#decision-155)) |
| [Decision 16](#decision-16) | Tracker dispositions | 2026-10-04 | In force |
| [Decision 17](#decision-17) | Runtime space registration postponed | 2026-10-04 | In force |
| [Decision 18](#decision-18) | Marker-tagged tuples | 2026-10-04 | Superseded by [decision 112](#decision-112) on 2026-10-27. Merge 2 implemented decision 112. [Decision 81](#decision-81) approved one `casper/src` exception, and [decision 84](#decision-84) reverted it |
| [Decision 19](#decision-19) | P1 substrate | 2026-10-04 | In force, amended by decisions 30 and 36 |
| [Decision 20](#decision-20) | Tracker leftovers of TRI-1 | 2026-10-04 | In force |
| [Decision 21](#decision-21) | Corrected encoding table | 2026-10-04 | In force. [Decision 112](#decision-112) replaces its marker tuples with protobuf fields |
| [Decision 22](#decision-22) | P2 hooks | 2026-10-04 | In force. [Decision 112](#decision-112) amends its hooks |
| [Decision 23](#decision-23) | P3 parser design | 2026-10-04 | In force |
| [Decision 24](#decision-24) | Keywords by lookahead | 2026-10-04 | In force |
| [Decision 25](#decision-25) | Parser-branch commits (UD-9) | 2026-10-04 | In force |
| [Decision 26](#decision-26) | Completion goal | 2026-10-04 | In force |
| [Decision 27](#decision-27) | Activation and rollout out of scope | 2026-10-04 | In force |
| [Decision 28](#decision-28) | Repeated channels in a group | 2026-10-04 | In force. [Decision 103](#decision-103) replaces two clauses, and [decision 118](#decision-118) amends decision 103 |
| [Decision 29](#decision-29) | Joins into ordered collections in P5 | 2026-10-04 | In force. Implemented in P5 wave W3 |
| [Decision 30](#decision-30) | Peek fires re-offer the sent value | 2026-10-04 | In force |
| [Decision 31](#decision-31) | Every operation on an ordered collection bumps its counter | 2026-10-04 | In force |
| [Decision 32](#decision-32) | P4 plan-text changes | 2026-10-04 | In force. Its open P8 item is settled by decision 77. [Decision 106](#decision-106) replaces item A21 for `embed` and `ann`. On `ca-canary`, [decision 161](#decision-161) restores item A21 for them |
| [Decision 33](#decision-33) | assertEqual has arity 3 | 2026-10-04 | In force |
| [Decision 34](#decision-34) | P4 detail items | 2026-10-04 | In force. Item A15 amended by [decision 137](#decision-137) |
| [Decision 35](#decision-35) | P1 close-out scope: lean, verify at P4 | 2026-10-04 | In force. Its shared freeze moved to P11 by decision 75, and [decision 137](#decision-137) replaces the freeze with the host verification |
| [Decision 36](#decision-36) | Space replay reproduces play when a deploy runs out of phlo | 2026-10-05 | In force |
| [Decision 37](#decision-37) | Receive selection follows the F1r3lang rule from the F1r3lang merge on | 2026-10-05 | In force. Implemented in P12 |
| [Decision 38](#decision-38) | Priority-queue waiters wait in one queue per level | 2026-10-05 | In force |
| [Decision 39](#decision-39) | P5 design choices F1 to F17 and F20, without F21 | 2026-10-05 | In force, vetoable value of F9 |
| [Decision 40](#decision-40) | Space charging follows the cost-accounted-rho policy | 2026-10-05 | Retired by [decision 89](#decision-89). It was applied in P5 |
| [Decision 41](#decision-41) | Bag and set spaces order candidates by source hash | 2026-10-05 | Superseded by [decision 102](#decision-102) on 2026-10-27. It was applied in P5a |
| [Decision 42](#decision-42) | The queue agent's metering is aligned now | 2026-10-05 | Retired by [decision 89](#decision-89). It was implemented |
| [Decision 43](#decision-43) | A re-issued persistent operation keeps its first-round identity | 2026-10-05 | In force. Implemented |
| [Decision 44](#decision-44) | Merge of feature/cost-accounted-rho at 4d67b5ccc | 2026-10-05 | In force |
| [Decision 45](#decision-45) | Space operations pay the legacy storage charges of the host | 2026-10-06 | In force for Rule E, which is implemented. [Decision 90](#decision-90) removes Option P, as [decision 69](#decision-69) planned |
| [Decision 46](#decision-46) | Spaces fail closed in native execution | 2026-10-06 | Superseded by decision 47 on 2026-10-07 |
| [Decision 47](#decision-47) | Full native support for spaces is its own phase | 2026-10-06 | In force. Implemented on 2026-10-07. [Decision 89](#decision-89) retires its metered view reads |
| [Decision 48](#decision-48) | The work order after decision 43 | 2026-10-06 | In force |
| [Decision 49](#decision-49) | One fire count for each space transaction | 2026-10-06 | In force. Implemented in P5 wave W2 |
| [Decision 50](#decision-50) | Joined set collections cascade | 2026-10-07 | In force. Implemented in P5 wave W3 |
| [Decision 51](#decision-51) | A PathMap bag or set peek bumps the token when its second send changes state | 2026-10-07 | In force. Implemented in P5 wave W3 (Phase 2 of the PathMap engine) |
| [Decision 52](#decision-52) | Tensor logic and the ChromaDB backend join the VectorDB phase P6 | 2026-10-07 | In force. Tensor logic moved to P12 by decision 65 |
| [Decision 53](#decision-53) | The tensor-logic fragment TL_V | 2026-10-07 | Moved to P12 by decision 65 |
| [Decision 54](#decision-54) | The number model of tensor logic | 2026-10-07 | In force for P6 decisions. TL-only functions moved to P12 by decision 65 |
| [Decision 55](#decision-55) | The tensor-logic syntax | 2026-10-07 | Superseded by decision 62 on 2026-10-07 |
| [Decision 56](#decision-56) | The VectorDB vocabulary | 2026-10-07 | In force, amended by decisions 62 and 66 |
| [Decision 57](#decision-57) | The recorded processes `embed` and `ann` | 2026-10-07 | In force. Implemented in P6. Native clause superseded by decision 68. Decisions [105](#decision-105), [113](#decision-113) and [114](#decision-114) amend its replies and its builds |
| [Decision 58](#decision-58) | The ChromaDB mirror is a hint index | 2026-10-07 | In force. Implementation in P6. Decisions [98](#decision-98), [105](#decision-105) and [114](#decision-114) replace its publication, its failure code and its reconciler |
| [Decision 59](#decision-59) | The test policy for live services | 2026-10-07 | In force. Implementation in P6 |
| [Decision 60](#decision-60) | The VectorDB tie-break follows decision 41 | 2026-10-07 | Superseded by [decision 102](#decision-102) on 2026-10-27 |
| [Decision 61](#decision-61) | Footprint exceptions for the ChromaDB mirror | 2026-10-07 | In force. Implementation in P6. [Decision 114](#decision-114) retires its reconciler spawn, and [decision 109](#decision-109) amends the environment of the nodes. [Decision 141](#decision-141) removes the commented spawn. On `ca-canary`, `docker/shard.yml` stays as on `ca-canary`, and the Reified scripts pin the image ([decision 162](#decision-162)) |
| [Decision 62](#decision-62) | Tensor-logic equations are FLT terms of a TensorLogic GSLT | 2026-10-07 | In force. Implementation at P12, after SIG-F |
| [Decision 63](#decision-63) | The TensorLogic GSLT has an index-notation core and familiar sugar | 2026-10-07 | In force. Implementation at P12 |
| [Decision 64](#decision-64) | The TensorLogic surface is paper-first, functional and Rholang-flavored | 2026-10-07 | In force. Implementation at P12 |
| [Decision 65](#decision-65) | The TensorLogic language waits for F1r3lang and does not block VectorDB | 2026-10-07 | In force |
| [Decision 66](#decision-66) | The answers of the P6 design refresh | 2026-10-08 | In force. Native answer superseded by decision 68. [Decision 98](#decision-98) replaces the answer M1, and [decision 114](#decision-114) retires the reconciler answer |
| [Decision 67](#decision-67) | The checks of an `ann` call run in play and in replay | 2026-10-08 | Superseded by [decision 104](#decision-104) on 2026-10-27 |
| [Decision 68](#decision-68) | `embed` and `ann` leave the native ban | 2026-10-08 | In force. [Decision 89](#decision-89) does its last clause |
| [Decision 69](#decision-69) | Only the latest execution model | 2026-10-08 | In force. On `ca-canary`, spaces run in play and in rigged replay ([decision 156](#decision-156)) |
| [Decision 70](#decision-70) | Reified RSpaces only | 2026-10-08 | In force. [Decision 114](#decision-114) retires the reconciler of its example |
| [Decision 71](#decision-71) | `capacity` is a soft bound under merges | 2026-10-08 | In force |
| [Decision 72](#decision-72) | The P7 design process | 2026-10-09 | In force |
| [Decision 73](#decision-73) | P7 design v2, Seq claims per channel, HashSet on units | 2026-10-09 | In force. Implemented in P7 steps 2 (the Seq claims) and 3 (the HashSet store). [Decision 91](#decision-91) amends the basis of its Seq claims |
| [Decision 74](#decision-74) | The config persists the theory identity as compact bytes | 2026-10-09 | In force. Implemented in P7 step 4 |
| [Decision 75](#decision-75) | One pgmcp freeze at P11 | 2026-10-09 | Superseded by [decision 137](#decision-137) on 2026-11-10 |
| [Decision 76](#decision-76) | The P8 design process | 2026-10-09 | In force |
| [Decision 77](#decision-77) | P8 design v2, the URNs of the internal ops, the space-view clause | 2026-10-10 | In force |
| [Decision 78](#decision-78) | One native replay test runs at the v6 host-work limits | 2026-10-10 | Retired by [decision 89](#decision-89). It was implemented in P8 step 1 |
| [Decision 79](#decision-79) | The conformance kit keeps the v6 host-work limits | 2026-10-10 | Retired by [decision 89](#decision-89). It was implemented in P8 step 5 |
| [Decision 80](#decision-80) | The P9 design process | 2026-10-11 | In force |
| [Decision 81](#decision-81) | Backport the DR-119 fix of bug 11004 | 2026-10-11 | Reverted by [decision 84](#decision-84). It was implemented in P9 step 0 |
| [Decision 82](#decision-82) | N4 fits three facts of Casper | 2026-10-11 | In force. [Decision 84](#decision-84) disabled its concurrent row, and [decision 108](#decision-108) restores it |
| [Decision 83](#decision-83) | The creation job records a seq space | 2026-10-12 | In force. Its second half is a recorded follow-up |
| [Decision 84](#decision-84) | Revert the DR-119 backport | 2026-10-12 | In force. [Decision 108](#decision-108) restores its concurrent row |
| [Decision 85](#decision-85) | P10 design v2 | 2026-10-12 | In force |
| [Decision 86](#decision-86) | The gate of the node command line waits for its repair | 2026-10-12 | In force. Amended by [decision 89](#decision-89) and [decision 136](#decision-136) |
| [Decision 87](#decision-87) | No new capacity param | 2026-10-12 | In force. Amended by [decision 89](#decision-89) |
| [Decision 88](#decision-88) | The legacy vector operations come with tensor logic | 2026-10-12 | In force |
| [Decision 89](#decision-89) | The base removed host-work metering, so Reified RSpaces removes its own | 2026-10-16 | In force. Decisions [96](#decision-96), [102](#decision-102), [105](#decision-105) and [107](#decision-107) amend it. On `ca-canary`, [decision 157](#decision-157) replaces its statement that nothing else is metered, and its answer on user failures |
| [Decision 90](#decision-90) | The merge 2 plan for `feature/cost-accounted-rho` at `702496775` | 2026-10-25 | In force. [Decision 95](#decision-95) replaces its item on the test attributes of `session.rs`, and [decision 98](#decision-98) changes its mirror item. On `ca-canary`, spaces have no native execution, and the rigged-replay host comes back ([decision 153](#decision-153), [decision 156](#decision-156)) |
| [Decision 91](#decision-91) | The seq rule uses causal histories | 2026-10-25 | In force |
| [Decision 92](#decision-92) | The replay order of space transactions uses ordinary events | 2026-10-26 | In force. [Decision 94](#decision-94) replaces its escalation re-check, and [decision 99](#decision-99) replaces its anchor payer. On `ca-canary`, [decision 156](#decision-156) takes its role, and the rigged log orders the transactions |
| [Decision 93](#decision-93) | Racing tests stay multi-thread | 2026-10-26 | In force. [Decision 111](#decision-111) adds the current-thread runtime |
| [Decision 94](#decision-94) | Escalation to a join scope takes a two-phase lock | 2026-10-26 | In force |
| [Decision 95](#decision-95) | The space readiness check reaches the replay journal through the native epoch trait | 2026-10-26 | In force. [Decision 99](#decision-99) replaces its related correction |
| [Decision 96](#decision-96) | `AgentReadCoverage.v` is deleted, as the base deleted its host-work theories | 2026-10-27 | In force |
| [Decision 97](#decision-97) | The base branch decides the design, also for the earlier decisions | 2026-10-27 | In force |
| [Decision 98](#decision-98) | The mirror follows the oracle mode of the base (DR-114) | 2026-10-27 | In force. [Decision 141](#decision-141) removes the commented calls |
| [Decision 99](#decision-99) | The machinery of a space runs as system work, and the firing deployment pays | 2026-10-27 | In force |
| [Decision 100](#decision-100) | A refused lift or retire parks inert | 2026-10-27 | In force |
| [Decision 101](#decision-101) | A receive with several members runs the item test of each member during the search, as the base does | 2026-10-27 | In force |
| [Decision 102](#decision-102) | Play picks among candidates at random, and replay follows the recorded pick (DR-129) | 2026-10-27 | In force |
| [Decision 103](#decision-103) | A join that names one channel more than once assigns data as the base does (DR-129 E1) | 2026-10-27 | In force. [Decision 118](#decision-118) amends it |
| [Decision 104](#decision-104) | `embed` and `ann` replay their records as the base driver does (DR-114) | 2026-10-27 | In force. [Decision 116](#decision-116) amends its mechanism clause |
| [Decision 105](#decision-105) | The failure replies of `embed` and `ann` use the base codes, and every reply must be plain data | 2026-10-27 | In force |
| [Decision 106](#decision-106) | A persistent send to `embed` or `ann` fails at the fire, as rule P2 of the base does | 2026-10-27 | In force. On `ca-canary`, which has no rule P2, [decision 161](#decision-161) aborts the send at the send again |
| [Decision 107](#decision-107) | The seal of a re-stored record resolves with the region price (DR-135 R4) | 2026-10-27 | In force |
| [Decision 108](#decision-108) | The N4 row `n4_concurrent_space_blocks_agree` returns | 2026-10-27 | In force |
| [Decision 109](#decision-109) | Observers get no VectorDB services, as observers of the base get the no-op Chroma service | 2026-10-27 | In force. On `ca-canary`, `docker/shard.yml` gives no node a Chroma environment ([decision 162](#decision-162)) |
| [Decision 110](#decision-110) | Bare floats keep the forms of the base | 2026-10-27 | In force |
| [Decision 111](#decision-111) | The racing tests also run on a current-thread runtime, as the base does | 2026-10-27 | In force |
| [Decision 112](#decision-112) | The Reified syntax uses protobuf fields, as the base carries its new syntax | 2026-10-27 | In force. Merge 2 implemented it. On `ca-canary`, [decision 155](#decision-155) moves two field numbers and six scores, and no root of an ordinary program changes |
| [Decision 113](#decision-113) | `embed` and `ann` exist only in a `chromadb` build, and the VectorDB space type exists in every build | 2026-10-27 | In force |
| [Decision 114](#decision-114) | The mirror is an oracle store with no repair, as the oracle mode of File I/O | 2026-10-27 | In force |
| [Decision 115](#decision-115) | The reply channel of `embed` and `ann` stays first, as the File I/O sugar requires | 2026-10-27 | In force |
| [Decision 116](#decision-116) | `embed` and `ann` keep their own handlers and take the DR-114 contract from one helper of the base | 2026-10-27 | In force |
| [Decision 117](#decision-117) | A positional failure after a random pick stages the operation again in DR-75 order (R-A) | 2026-10-28 | In force |
| [Decision 118](#decision-118) | The throughput rule of decision 117 also decides the join rules of decision 103 | 2026-10-28 | In force |
| [Decision 119](#decision-119) | The design of decisions 102, 103 and C4 takes the changes of the arbiter | 2026-10-28 | In force |
| [Decision 120](#decision-120) | The open points of decision 112 follow the base | 2026-10-28 | In force |
| [Decision 121](#decision-121) | Decision 112 also changes two Casper source files beyond the constant | 2026-10-28 | In force. [Decision 141](#decision-141) removes the old text of its edits |
| [Decision 122](#decision-122) | The open points U1, U4 and U5 of C4 follow the base and dev | 2026-10-29 | In force |
| [Decision 123](#decision-123) | Consensus behavior that Reified needs comes from dev and base code behind traits | 2026-10-29 | In force. On `ca-canary`, the native replay that it names does not exist ([decision 156](#decision-156)) |
| [Decision 124](#decision-124) | The determinism rules state record and replay, as the base does | 2026-10-29 | In force. On `ca-canary`, the rigged log of the deploy takes the place of the journal in its rules ([decision 156](#decision-156)) |
| [Decision 125](#decision-125) | A legacy replay test that fails is restated at the step where it fails | 2026-11-01 | In force. [Decision 141](#decision-141) removes the commented test |
| [Decision 126](#decision-126) | Behavior that varies by space kind goes through trait interfaces | 2026-11-01 | In force |
| [Decision 127](#decision-127) | The registry of space kinds and the VectorDB services generalize to arbitrary Reified RSpaces | 2026-11-01 | In force. [Decision 145](#decision-145) adds three checks to the registry check |
| [Decision 128](#decision-128) | The shared engine reaches kind-specific behavior through the existing traits | 2026-11-01 | In force. [Decision 138](#decision-138) amends the steps and the types of the similarity window |
| [Decision 129](#decision-129) | The finish after a deviating row follows the rule of the base for a refused tuple | 2026-11-03 | In force |
| [Decision 132](#decision-132) | Plan item C7.12 is withdrawn, so decision 43 stays in every kind | 2026-11-04 | In force |
| [Decision 133](#decision-133) | The unit loop commits the finish rows of a cut row, and native replay follows them | 2026-11-04 | In force |
| [Decision 134](#decision-134) | The end of a refused lift varies through the trait `RowEnd` | 2026-11-04 | In force |
| [Decision 135](#decision-135) | Three divergent SCAN chain cases leave the run | 2026-11-08 | In force |
| [Decision 136](#decision-136) | The node command line runs the examples, and an exploratory deploy reads their results | 2026-11-10 | In force |
| [Decision 137](#decision-137) | The campaign closes at claimed_done on the host verification, with no pgmcp run | 2026-11-10 | In force |
| [Decision 138](#decision-138) | The join engine opens its query window to any space kind, and the set of join windows stays closed | 2026-12-01 | In force. [Decision 148](#decision-148) amends its steps |
| [Decision 139](#decision-139) | The commits of the kind seams work go on `feature/reified-rspaces` | 2026-12-01 | In force |
| [Decision 140](#decision-140) | The kind seams work gets one kind author guide and updates of the present documents | 2026-12-01 | In force |
| [Decision 141](#decision-141) | Retired text leaves the Rust files, and the commit history keeps it | 2026-12-01 | In force. [Decision 143](#decision-143) sets its classes |
| [Decision 142](#decision-142) | The join engine runs every operation of a discipline that opts in | 2026-12-01 | In force |
| [Decision 143](#decision-143) | The removal takes all three classes of retired text | 2026-12-01 | In force |
| [Decision 144](#decision-144) | The formal models change in names and citations only | 2026-12-01 | In force |
| [Decision 145](#decision-145) | The built-in family table stays, and a kind writes its registry rows in its own code | 2026-12-01 | In force |
| [Decision 146](#decision-146) | The user approves the kind seams plan | 2026-12-01 | In force |
| [Decision 147](#decision-147) | The embed replay test accepts both fail-closed verdicts of native replay | 2026-12-02 | In force |
| [Decision 148](#decision-148) | The join engine reads each query of a join, and the query window shares its list value and two default steps | 2026-12-05 | In force |
| [Decision 149](#decision-149) | Four doc comments of the join engine and of the query window state the present code | 2026-12-05 | In force |
| [Decision 150](#decision-150) | The user guide explains the operator `!?` at its first use | 2026-12-05 | In force |
| [Decision 151](#decision-151) | The principle of decision 126 judges where code names a space kind, and no count does | 2026-12-05 | In force |
| [Decision 152](#decision-152) | Each fail-closed fact of the kind seams gets a test | 2026-12-05 | In force |
| [Decision 153](#decision-153) | The base of Reified RSpaces is `ca-canary`, and a layered port moves the work | 2026-12-07 | In force |
| [Decision 154](#decision-154) | A parser branch from `00708d18` carries the Reified syntax, and a theory marker keeps the programs of `00708d18` | 2026-12-08 | In force |
| [Decision 155](#decision-155) | On `ca-canary`, the new fields keep the bytes of ordinary terms | 2026-12-07 | In force |
| [Decision 156](#decision-156) | Rigged replay orders the space transactions by the rigged log | 2026-12-07 | In force. [Decision 158](#decision-158) revises its rule R6 |
| [Decision 157](#decision-157) | A space operation meters as the host operation of `ca-canary` | 2026-12-07 | In force |
| [Decision 158](#decision-158) | A job whose staging fails after its readiness check commits what it staged | 2026-12-08 | In force |
| [Decision 159](#decision-159) | The volatile sweep removes data rows only | 2026-12-09 | In force |
| [Decision 160](#decision-160) | The checkers and the formal models keep the evidence that holds on `ca-canary` | 2026-12-09 | In force |
| [Decision 161](#decision-161) | A persistent send to a recorded process aborts at the send again | 2026-12-09 | In force |
| [Decision 162](#decision-162) | The Reified scripts pin the Chroma image, and `docker/shard.yml` stays as on `ca-canary` | 2026-12-09 | In force |
| [Decision 163](#decision-163) | The staged view reads a list of the store only when an operation searches it | 2026-12-10 | In force |
| [Decision 164](#decision-164) | Replay reproduces the error codes of play as a multiset | 2026-12-10 | In force, amended by decision 166 for a failed recorded call |
| [Decision 165](#decision-165) | The bench contract holds no phlo of a deploy that races a send and a receive | 2026-12-10 | In force |
| [Decision 166](#decision-166) | Replay refuses a recorded call that failed in play | 2026-12-10 | In force |
| [Decision 167](#decision-167) | The merge of `ca-canary` at `3cf8b5eb4`, and one seal table for each space job | 2026-12-26 | In force |
| [M-1](#m-1) | Counter meta-channels and merge check #1 | 2026-10-04 | In force, scope widened by decision 31 |
| [M-2](#m-2) | Space-owned record envelope | 2026-10-04 | In force |
| [M-3](#m-3) | Charging through the accounting observer | 2026-10-04 | In force, revised 2026-10-04. [Decision 89](#decision-89) retires its host-work clauses, and [decision 90](#decision-90) retires its legacy charges. On `ca-canary`, a space operation charges through the functions of `ChargingRSpace` in place of the observer ([decision 157](#decision-157)) |
| [M-4](#m-4) | Replay consult through child modules | 2026-10-04 | Retired by [decision 90](#decision-90). The rigged replay modes retire, and `replay_rspace.rs` no longer declares `space_replay`. On `ca-canary`, [decision 156](#decision-156) restores the consult, and `replay_rspace.rs` declares `space_replay` again |
| [M-5](#m-5) | Runtime-level cross-process harnesses | 2026-10-04 | In force |
| [I-1](#i-1) | Spaces are not ISpace implementors | 2026-10-04 | In force |
| [I-2](#i-2) | Single-channel handle forwarder | 2026-10-04 | In force, revised 2026-10-04, forwarder argument changed by decision 32 |
| [I-3](#i-3) | Self-describing space names | 2026-10-04 | In force |
| [I-4](#i-4) | Deploy-scoped temp and seq spaces | 2026-10-04 | In force, revised 2026-10-04 |
| [I-5](#i-5) | Metadata in the envelope | 2026-10-04 | In force |
| [I-6](#i-6) | Canonical COMM produce sort | 2026-10-04 | In force |
| [I-7](#i-7) | Bare floats in the parser | 2026-10-04 | Superseded by [decision 110](#decision-110) on 2026-10-27 |
| [I-8](#i-8) | Params only on factories and handles | 2026-10-04 | In force. [Decision 112](#decision-112) changes the carrier of the params |
| [I-9](#i-9) | Sequential kernels without ndarray | 2026-10-04 | In force |
| [I-10](#i-10) | Optional priority bound | 2026-10-04 | In force |
| [I-11](#i-11) | Per-space scheduler footprint | 2026-10-04 | Retired by [decision 90](#decision-90). It was the basis of decision 47. [Decision 92](#decision-92) takes its role in native replay |
| [I-12](#i-12) | Charging rules | 2026-10-04 | In force, revised 2026-10-04, noted 2026-10-07 by decision 47. [Decision 89](#decision-89) retires its host-work clauses, and [decision 90](#decision-90) removes its legacy clause. On `ca-canary`, [decision 157](#decision-157) states its phlo clause through the charging functions of `ca-canary` |
| [I-13](#i-13) | Native replay fails closed for spaces | 2026-10-04 | Superseded by decision 47 on 2026-10-07 |
| [I-14](#i-14) | Unchanged empty-state hash | 2026-10-04 | In force, revised 2026-10-04. [Decision 112](#decision-112) changes the hash once. On `ca-canary`, the hash does not change ([decision 155](#decision-155)) |
| [I-15](#i-15) | Self-describing matchers | 2026-10-04 | In force |
| [I-16](#i-16) | No multi-channel join in synthesized machinery | 2026-10-04 | In force |
| [I-17](#i-17) | Config as a canonical Par record | 2026-10-04 | In force |
| [I-18](#i-18) | Fixed-arity system processes | 2026-10-04 | In force, revised 2026-10-04 |
| [I-19](#i-19) | Space id derivation | 2026-10-04 | In force, reason corrected by decision 32 |
| [I-20](#i-20) | Derived flags refreshed before the strict decode | 2026-10-05 | Retired by [decision 112](#decision-112) |
| [I-21](#i-21) | Fire-round cap of a space transaction | 2026-10-05 | In force, vetoable value |

Decisions 130 and 131 set the order of the work and change no design, so the register has no entry for them.

## User decisions 1 to 18

The plan records decisions 1 to 10 on 2026-10-03.
Its tracker restructuring dates decisions 11 to 18 on 2026-10-04.

### <a id="decision-1"></a>Decision 1: Scope rule

| Field | Value |
|---|---|
| Date | 2026-10-03 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 2](#decision-2), [outer store](glossary.md#outer-store), [inner collection](glossary.md#inner-collection) |

**Statement.**

- The campaign implements the Reifying RSpaces FIPS [[FIPS-RRS](#ref-fips-rrs)].
- It includes every outer store of the FIPS: HashMap, PathMap with prefix-send semantics, Array (fixed and cyclic), Vector, and HashSet (seq).
- It includes every inner collection: bag, set, cell, queue, priority queue, stack, and bag with VectorDB.
- It also includes the qualifiers, `use` blocks, the space agent, factories, `getSpaceAgent`, and theories.
- All other Bag-related or PathMap-related work belongs to the agent on its own feature branch.
  This work includes ParBag (`PathMap<Multiplicity>`), PathMap-backed RSpace datum storage, AC (associative-commutative) matching, stack-safe Par codecs, and the `rrs-native-bag` Rholang Bag values.
  These items are not in the FIPS.

**User's words.** The plan quotes no words for this decision.

**Reason.** The FIPS defines the scope of the campaign. The excluded items are not in the FIPS, and the agent of the PathMap campaign owns them.

### <a id="decision-2"></a>Decision 2: MeTTaTron space held

| Field | Value |
|---|---|
| Date | 2026-10-03 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 16](#decision-16), [decision 26](#decision-26) |

**Statement.**

- The MeTTaTron Reified RSpace is held.
- The hold covers all `mc-*` and `rrs-metta-*` items, `fn-bridge-deletion`, the N-M suites, and the MeTTa rows inside other tasks.

**User's words.** The plan quotes no words for this decision.

**Reason.** The plan records the hold as a user decision and states no separate reason. Only the user lifts the hold.

### <a id="decision-3"></a>Decision 3: F1r3lang ownership

| Field | Value |
|---|---|
| Date | 2026-10-03 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 9](#decision-9), [decision 17](#decision-17), [F1r3lang](glossary.md#f1r3lang) |

**Statement.**

- The campaign does not own the F1r3lang implementation, which is the pgmcp epic `mettail-rholang-ddl-flt-rspace-epic` (id 5996).
- The campaign owns the Reified components that depend on F1r3lang, after the user says that F1r3lang is ready.
- Nobody merges the F1r3lang branch before that signal.

**User's words.** The plan quotes no words for this decision.

**Reason.** Another agent owns F1r3lang. The readiness signal SIG-F gates phase P12, which merges F1r3lang into the campaign branch.

### <a id="decision-4"></a>Decision 4: Parser isolation

| Field | Value |
|---|---|
| Date | 2026-10-03 |
| Status | In force. On `ca-canary`, [decision 154](#decision-154) replaces item 4: the node pins the parser revision, with no `[patch]` |
| Supersedes | None |
| Related | [Decision 10](#decision-10), [decision 25](#decision-25) |

**Statement.**

1. Save the 104-path parser diff of codex as a patch.
   All 104 paths changed on 2026-10-01 between 15:46 and 20:54, inside the session of codex.
   The branch had no commits after 2026-08-08.
2. Create the worktree `../rholang-rs-reified-rspaces` on the new branch `feature/reified-rspaces-v3` from `02cef80`.
   Apply the patch there.
   The existing rholang-rs branches `feature/reified-rspaces` (`a2073f7`, the work of the user from December 2025) and `feature/reified-rspaces-v2` stay untouched.
3. Restore those 104 paths in the shared worktree `../rholang-rs-cost-accounting-transpiler` to HEAD.
   Eight workspaces consume that worktree by path, and the F1r3lang baseline reads it through `F1R3LANG_LEGACY_PARSER_ROOT`.
4. The node worktree uses an uncommitted local `[patch]` to the new parser worktree.
   Nobody commits the `[patch]`.

**User's words.** The plan quotes no words for this decision.

**Reason.** The shared parser worktree serves eight workspaces and the F1r3lang baseline. Edits there reach every consumer, so the Reified parser work moves to its own branch and worktree.

### <a id="decision-5"></a>Decision 5: Realignment method

| Field | Value |
|---|---|
| Date | 2026-10-03 |
| Status | In force |
| Supersedes | None |
| Related | [Design record](design-record/README.md) |

**Statement.**

- Back up first, and then rebuild cluster by cluster.
- The backup is a full binary patch plus a tarball of the untracked files, stored outside `/tmp`.
- Restore the contaminated files to HEAD.
  Then re-apply only the conforming clusters, and verify each cluster with tests.

**User's words.** The plan quotes no words for this decision.

**Reason.** A verified backup must exist before any destructive restore. Phase P0 of the plan therefore runs a restore drill before the restore.

### <a id="decision-6"></a>Decision 6: Milestone commits

| Field | Value |
|---|---|
| Date | 2026-10-03 |
| Status | In force. The fixture commit that this decision gated was not needed under [decision 18](#decision-18). [Decision 112](#decision-112) needs it again, and the user approved it. |
| Supersedes | None |
| Superseded by | Fixture part: [decision 18](#decision-18) |
| Related | [Decision 25](#decision-25), [I-14](#i-14) |

**Statement.**

- Create `[agent]`-prefixed commits at verified green milestones on `feature/reified-rspaces` (node) and `feature/reified-rspaces-v3` (parser).
- Do not push and do not merge.
- Do not commit the `[patch]`.
- Do not add Co-Authored-By lines, as the project `CLAUDE.md` requires.

**User's words.** The plan quotes no words for this decision.

**Reason.** The plan states no separate reason.

### <a id="decision-7"></a>Decision 7: Namespace tag 0xE0

| Field | Value |
|---|---|
| Date | 2026-10-03 |
| Status | In force |
| Supersedes | The ledger tag `0xF3` |
| Related | [Namespace tag](glossary.md#namespace-tag), [KIND](glossary.md#kind), [I-19](#i-19) |

**Statement.**

- The namespace tag `0xE0` replaces `0xF3`.
- Storage channels have the layout $`\mathtt{0xE0} \mathbin{\Vert} \mathit{KIND} \mathbin{\Vert} \mathit{space\_id}_{32} \; [\mathbin{\Vert} \text{canonical inner bytes}]`$.
- The KIND values are D `0x44` (data), C `0x43` (config), I `0x49` (path index), and A `0x41` (allocator).
  The KIND H is `0x48` (handle), and M is `0x4D` (reserved, because MeTTa is held).
- The design pass added the KINDs S, N, X, and B and the lowercase ephemeral forms. The [KIND table](glossary.md#kind) and the figure below give the full set.
- Factory and system-operation channels have the form $`[\mathtt{0xE0}, \mathit{idx}]`$.

![Namespace bytes: an id that starts with 0xE0 is either a two-byte id [0xE0, idx] or a three-part id 0xE0 ‖ KIND ‖ body. The left table lists every KIND with its byte, layout, persistence and writer. The right table lists the factory ids, the reserved id 0x20, the system ids 0x21 to 0x23, the internal operations 0x30 to 0x32, the syntax markers 0xD0 to 0xD4, and AGENT_TAG 0xFF.](diagrams/02-namespace-bytes.svg)

*Source: [diagrams/02-namespace-bytes.puml](diagrams/02-namespace-bytes.puml).*

**User's words.** The plan quotes no words for this decision.

**Reason.** `0xF3` collides with the MeTTaIL tag `MTL_NATIVE_SHIFT_CHANNEL_TAG`, and MeTTaIL claims the band `0xF0` to `0xF9`. A survey of the node, F1r3lang, feature/mettail, and MeTTaIL found no other user of `0xE0`.

### <a id="decision-8"></a>Decision 8: Agent-shaped API

| Field | Value |
|---|---|
| Date | 2026-10-03 |
| Status | In force |
| Supersedes | None |
| Related | [I-2](#i-2), [I-15](#i-15), [handle](glossary.md#handle), [user agent-backed space](glossary.md#user-agent-backed-space) |

**Statement.** The API follows the Agents FIPS of 2025-08-20 [[FIPS-AGENTS](#ref-fips-agents)], which the parser already implements as syntactic sugar. The decision has two parts.

Part (a): native spaces are agents.

- Factories are agent constructors. The FIPS form `for (s <- HMB!?("default", free Th()))` already has this shape.
- Each space gets `this = GPrivate(0xE0‖H‖space_id)` and a single-channel persistent receive on `this` in the default space.
- That receive forwards each call to the installed handle-op process ([I-2](#i-2)). It is consensus state, it survives restarts, and it replays through ordinary COMM events.
- The factory returns `bundle+{*this}`.
- Handles answer `space!gensym()`, `space!produce(ch, p)`, and `space!consume(matchers, arrow, body)`, plus introspection.

Part (b): user agent-backed spaces. The FIPS states that "any agent implementing the correct behavioral type can be used as an RSpace".

- The target is a `use` block or a `new x : agent` annotation whose value is not a native handle.
- The reducer turns `new` into `gensym`, a send into `produce`, and a receive into `consume`.
- Matchers are capabilities that forward to the installed matcher operation, and bodies are pure-`Par` receives ([I-15](#i-15)).

**User's words.** The plan quotes no words for this decision. The quotation above comes from the FIPS.

**Reason.** The FIPS lets any agent with the correct behavioral type act as an RSpace, and it reifies any RSpace into an agent [[FIPS-RRS](#ref-fips-rrs)].

### <a id="decision-9"></a>Decision 9: Approved design proposals

| Field | Value |
|---|---|
| Date | 2026-10-03 |
| Status | In force |
| Supersedes | None |
| Related | [M-3](#m-3), [I-1](#i-1), [theory](glossary.md#theory), [re-rooting](glossary.md#re-rooting) |

Each proposal gets a dated entry in the decision record and an update of the syntax contract.
The four proposals follow the words and the reason.

**User's words.** The plan quotes no words for this decision.

**Reason.** F1r3lang keeps installed handles, theorem-channel tokens, and epochs in process memory, and its admission certificates are not serializable. So the seam persists content identities and checks again on replay. The syntax layer prepares the frontend change of decision 9.2. The delivery rule follows the PathMap example of the FIPS [[FIPS-RRS](#ref-fips-rrs)].

#### <a id="decision-9-1"></a>Decision 9.1: F1r3lang-shaped theory seam

- Admission returns `Proven`, `Refuted`, or `Undetermined`, and `Undetermined` fails closed.
- Checks are budgeted, and they run at produce and at COMM. Their charges follow the revised [M-3](#m-3).
- Builtin theories are structural.
- The persisted theory reference is its content identity: language fingerprint, category, theorem id, checker ABI, and limit profile. It is never a process-local handle.
- On attach and on replay, the node checks again deterministically. It stores no certificates.

#### <a id="decision-9-2"></a>Decision 9.2: Frontend-neutral syntax layer

- The layer has parser-free Reified Par builders, a dual-frontend conformance corpus, and runtime tests that start from Par fixtures.
- The MeTTaIL Rholang 1.4 frontend replaces Tree-Sitter after the F1r3lang merge.

#### <a id="decision-9-3"></a>Decision 9.3: FIPS-exact PathMap prefix delivery

- Re-root EPathMap payloads under the suffix, for example `{|[2,"hi"]|}`.
- Deliver other payloads as `[suffix…, payload]`.
- An EPathMap adapter is in front of the delivery. The adapter is forward-compatible with the EPM1 representation of feature/mettail (EPathMap `serialized_paths = 8`, `trie_snapshot = 9`).
- PathMap semantics are defined logically. The path-element encoding aligns with EPM1 where EPM1 is stable.

#### <a id="decision-9-4"></a>Decision 9.4: getSpaceAgent

- `getSpaceAgent!?(space)` returns the factory capability Par.

### <a id="decision-10"></a>Decision 10: Parser branch name

| Field | Value |
|---|---|
| Date | 2026-10-03 |
| Status | In force. On `ca-canary`, the parser branch is `feature/reified-rspaces-ca-canary` ([decision 154](#decision-154)) |
| Supersedes | None |
| Related | [Decision 4](#decision-4) |

**Statement.** The parser branch is `feature/reified-rspaces-v3`.

**User's words.** The plan quotes no words for this decision.

**Reason.** The new name keeps the existing branches `feature/reified-rspaces` and `feature/reified-rspaces-v2` untouched ([decision 4](#decision-4)).

### <a id="decision-11"></a>Decision 11: Head-only matching

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | The ledger wording "queue oldest-matching" |
| Related | [Head-only matching](glossary.md#head-only-matching), [M-1](#m-1) |

**Statement.**

- Only the head datum and the head continuation interact. The head of a queue has the minimum `ord`, and the head of a stack has the maximum `ord`.
- A non-matching head blocks later items.
- A priority queue checks its per-priority queues in ascending priority order, head-only within each level, as the legacy code does.
- The ledger wording "queue oldest-matching" is superseded.

**User's words.** The plan quotes no words for this decision.

**Reason.** The FIPS describes queues by their heads: "The tops of each queue have the potential to interact with each other" [[FIPS-RRS](#ref-fips-rrs)].

### <a id="decision-12"></a>Decision 12: Lane rule

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 4](#decision-4) |

**Statement.**

- All code edits go in f1r3node-rust, the node worktree of the campaign.
- The only other edit location is the Reified grammar in the approved `rholang-rs-reified-rspaces` worktree.
- Nobody edits pgmcp, neither its code nor its configuration. Its `cpu_percent` setting stays as configured, and only the user changes it.
- The campaign uses pgmcp only through its tracker and verification tools, as the epic requires.
- The worktrees of other agents (F1r3lang, mettail, MeTTa-Compiler, and PathMap) are read-only.

**User's words.** "You are supposed to be editing f1r3node-rust"

**Reason.** The words of the user fix the edit location of the campaign.

### <a id="decision-13"></a>Decision 13: Verification command defaults

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force. Amended by [decision 137](#decision-137). |
| Supersedes | None |
| Related | [Decision 22](#decision-22) |

**Statement.**

- Allow a hash-pinned cache of third-party crates. Workspace crates always rebuild from the exact candidate.
- The exact-arithmetic receipt is a pure-Python `fractions.Fraction` reference. SageMath stays as an extra local gate leg.
- The node CLI verifies the examples, as the contract requires.
- The workspace regression gate skips the 27 pre-existing `#[ignore]` tests by exact name and records their reasons.
- The user still sees the exact recipe command list for the VPI-1 relay before registration.
  *Changed by [decision 137](#decision-137): pgmcp registers no recipe, so the VPI-1 relay is not asked.*

**User's words.** The plan records these defaults as "user-approved".

**Reason.** The plan states no separate reason.

### <a id="decision-14"></a>Decision 14: Rocq line-reference audit

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | The earlier disposition that appended the Reified directory and removed no directory |
| Related | [Decision 12](#decision-12) |

**Statement.**

- In `scripts/audit/check-rocq-line-refs.sh`, remove the dead `formal/rocq/validator/theories` entry.
- Append `formal/rocq/reified_rspaces/theories` to the same list.
- Leave `check-cost-accounted-rho-proofs.sh` untouched for its owners.

**User's words.** The plan quotes no words for this decision.

**Reason.** The validator entry is dead since commit `1d325b996`. The appended entry brings the Reified theories under the line-reference audit.

### <a id="decision-15"></a>Decision 15: Empty-state hash fixture

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | The fixture commit is superseded by decision 18. The regression rule below is in force. [Decision 112](#decision-112) changes the hash once. On `ca-canary`, the hash does not change ([decision 155](#decision-155)). |
| Superseded by | [Decision 18](#decision-18) |
| Related | [I-14](#i-14) |

**Statement.**

- `empty_state_hash_fixed` is not expected to change.
- The baseline test `empty_state_hash_should_be_the_same_as_hard_coded_cached_value` must stay green at every milestone.
- The second hard-coded hash in `runtime_spec.rs` must stay green too.
- If either test fails, the work stops and the user gets a report. Nobody edits the constants.

*Amended by [decision 112](#decision-112): the protobuf fields change every state root once, so merge 2 edits both constants once. The base did the same in commit `d367bc11a` (DR-135 item 12). After that edit, the rule applies again.*

**User's words.** The plan quotes no words for this decision.

**Reason.** Decision 18 leaves every ordinary hash unchanged, so the fixture commit of the earlier plan is not needed.

### <a id="decision-16"></a>Decision 16: Tracker dispositions

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 2](#decision-2), [decision 20](#decision-20) |

**Statement.**

- The tracker resolves the superseded leaves of codex with `work_item_resolve` (`resolution: superseded`, with the `replacement_public_ids` of the successors). The TRI-1 relay of the user approval authorizes this step.
- Duplicates resolve with `resolution: duplicate`.
- `work_item_defer` defers held items. This excludes them from the completion roll-up of the epic, and `work_item_reinstate` restores them when the user lifts the hold.
- Prefer amending existing leaves.
- Create new leaves only for outputs that no leaf covers.
  These outputs are the port details and the features approved on 2026-10-03 and 2026-10-04.
- Another concurrent session wrote two feedback notes, "Review = gap-fill" and "No general Casper edits", for its cost-accounting work. The user stated on 2026-10-04 that they do not apply to this campaign.

**User's words.** The plan quotes no words for this decision.

**Reason.** The plan states no separate reason.

### <a id="decision-17"></a>Decision 17: Runtime space registration postponed

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 3](#decision-3), [decision 9](#decision-9), [theory identity](glossary.md#theory-identity) |

**Statement.**

- Runtime registration and loading of custom Reified RSpaces is postponed. The epic has no such task today.
- The held MeTTaTron design of the ledger stays as it is.
- The tracker records the follow-up `rrs-fu-runtime-space-registration`, gated on the F1r3lang readiness signal (SIG-F).
- The design direction for the follow-up has five parts:
  - Syntax comes from installed MeTTaIL languages (parser images and foreign-language terms). See `mettail-rust/rholang-runtime/src/language_install.rs`.
  - Registration uses the Versioned Registry `rho:lib:…` namespace. See `f1r3node-rust-f1r3lang/rholang/src/rust/interpreter/registry/`.
  - Semantics come from a declarative space specification: outer store, discipline, matching relations, and admission theory. A generic, metered space agent interprets the specification.
  - Native engines such as MeTTaTron enter only as allow-listed host capabilities by URN (MeTTaIL-in-Rholang FIPS, Part V).
  - The open prerequisites are the purity and cross-language fuel obligations of the same FIPS, Part V.5.
- This campaign adds no hooks for registration. The theory seam already persists content identities, and the config record has a version tag.

**User's words.** "custom reified rspaces might require custom syntax which will not be a trivial change, so let's postpone it to later." For the design direction, the user asked to use "theories/modules from f1r3lang to define custom syntax and semantics for dynamically loaded reified rspaces".

**Reason.** Custom spaces can need custom syntax, which is not a small change.

### <a id="decision-18"></a>Decision 18: Marker-tagged tuples

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | Superseded by [decision 112](#decision-112) on 2026-10-27. Merge 2 implemented decision 112. Before, [decision 81](#decision-81) approved one `casper/src` exception, the backport of the DR-119 fix of bug 11004, and [decision 84](#decision-84) reverted it |
| Supersedes | The ledger K15 protobuf fields `Par.use_blocks = 15`, `New.space_types = 6`, `Send.params = 8`, `ReceiveBind.query_spec = 6`, and `Expr.e_free_body = 38` |
| Changes | The fixture parts of [decision 6](#decision-6), [decision 15](#decision-15), and [I-14](#i-14) |
| Related | [Decision 21](#decision-21), [marker tuple](glossary.md#marker-tuple), [recognized position](glossary.md#recognized-position) |

**Statement.**

- The Reified syntax is encoded as marker-tagged tuples, not as new protobuf fields.
- Precedents are the mergeable-tag channels `(tag, x)` of `reduce.rs::is_mergeable_channel` and the FLT head tags of F1r3lang, `GPrivate("mettail.term." ‖ F ‖ "." ‖ L)`.
- The result has no `.proto` change, unchanged hashes for ordinary terms, and an unchanged `empty_state_hash_fixed`.
- The baseline fixture test becomes a regression gate, and `casper/src` does not change at all.
- Decisions 6 and 15 and I-14 lose their fixture parts.
- [Decision 21](#decision-21) gives the corrected encoding table.

*Superseded by [decision 112](#decision-112) on 2026-10-27: the Reified syntax takes protobuf fields, as the base carries its new syntax. Every state root then changes once.*

**User's words.** The user chose "Marker tuples".

**Reason.** This is arbitration item H10. `Par` derives serde over all fields, and `stable_hash_provider::hash = Blake2b256(bincode(Par))`. A new field would change every channel, produce, and state hash. That change forks existing networks and forces a casper fixture change.

## User decisions 19 to 27

The P1, P2, and P3 design passes found places where the wording of the plan did not fit the code.
The user approved each recommended option on 2026-10-04, in the second and third rounds of decisions.
These decisions override the earlier plan sections where they conflict.

### <a id="decision-19"></a>Decision 19: P1 substrate

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | The substrate description of the plan where it conflicts, for example raw `put`, `remove`, and `log` methods and a `replay()` method |
| Amended by | [Decision 30](#decision-30), which supersedes the storing of the incoming datum of a produce-side peek fire in the P1 design. [Decision 36](#decision-36), which moves the failure of an unpaired replay fire from staging to commit, so that D6 also covers `ReplayDivergence`. [Decision 45](#decision-45), whose Rule E retires the retention of peeked stored records (FR-10): every fire removes what the host removes, and the agent stores a peeked record again |
| Related | [M-4](#m-4), [space transaction](glossary.md#space-transaction), [sub-order](glossary.md#sub-order), [sweep](glossary.md#sweep), [substrate design](design.md#substrate) |

**Statement.**

- D1: The volatile sweep runs at the end of `ReducerCore::inj_with_observation` and `ReducerCore::inj` (`reduce.rs`), in P7. Every play, replay, reporting, and native-replay path passes there, under the evaluation guard.
- D2: `SpaceStoreHandle` is a struct over `Arc<dyn SpaceTxnHost<C, P, A, K>>`. `SpaceTxn` takes whole operations with an explicit outcome (`ProduceOutcome::{Store, Fire}`, `ConsumeOutcome::{Park, Fire}`) and `commit`.
  `SpaceTxn` has no raw `put`, `remove`, or `log` methods and no `replay()`. The traits are generic over `C, P, A, K`, because rspace++ cannot name `Par`.
- D3: Each operation of a transaction runs under its own sub-order $`\mathit{parent} \mathbin{+\!\!+} [(i, 2)]`$, where 2 is `SUB_OPERATION_TAG`. Native phlo recording rejects two operations under one order (`96e0edbd7:accounting/native_runtime/operations.rs:214`).
- D4: A native replay directive fails the space operation closed (`NativeReplayDirectiveUnsupported`).
- D5: `root_leaf_record_count` counts the records in the outer frame of the leaf (`get_data_proj_binary`). No history module changes.
- D6: Commit is prefix-atomic. If the observer rejects operation $`i`$, the operations before $`i`$ stay applied, as in the equivalent host program. The deploy fails, and the soft-checkpoint revert removes them.
- D7: `matches`, `was_repeated_enough_times`, and `get_comm_or_candidate` are re-stated over the staged view. All other M-4 helpers are reused.
  In play, the store steps `store_data`, `remove_matched_datum_and_join`, `store_waiting_continuation`, and `store_persistent_data` are private to sibling modules. So `space_play` re-states them over the public `HotStore` API.
- Correction: codex inverted six baseline peek tests, not five. They are `storage_actions_test.rs:327` and `374`, `96e0edbd7:comm_observer_tests.rs:446`, and `replay_rspace_tests.rs:212`, `285` and `347`.

**User's words.** "Approve (Recommended)", for the API, the rules, and the placement.

**Reason.** The P1 design pass found that the substrate wording of the plan did not fit the code.

### <a id="decision-20"></a>Decision 20: Tracker leftovers of TRI-1

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 16](#decision-16), [decision 23](#decision-23) |

**Statement.**

- Unlink `rrs-persistence-substrate → rrs-pathmap-rspace-core`.
- Unlink `rrs-tests-verification-full-gates → rrs-tests-verification-recovery-migration`.
- Re-point the 19 edges that target canceled items to their successors.
- Amend the stale text about PathMap core, exclusive writes, and document paths.
- Apply the P3 parser-leaf changes:
  - Remove the Bag amendments.
  - Defer the bag-literal leaves.
  - Reduce `floats-bag-literals` to floats.
  - Supersede `rrs-ra-10-06` by `rrs-syntax-marker-encoding`.
  - Point `rrs-ra-10-09` at the builders.
  - Move the publish, version, and npm items to P11.

**User's words.** "Fix all (Recommended)"

**Reason.** The TRI-1 dispositions left these stale links and texts behind.

### <a id="decision-21"></a>Decision 21: Corrected encoding table

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force. [Decision 112](#decision-112) replaces its marker tuples with protobuf fields |
| Supersedes | The encoding table under "Frontend-neutral syntax layer" in the plan |
| Related | [Decision 18](#decision-18), [decision 27](#decision-27) (identifier rule), [canonical form](glossary.md#canonical-form) |

**Statement.**

- `x!(d…; p…, k=v…)` becomes the trailing data element `(PARAMS, [p…], {k: v…})`. The element is omitted when there are no params.
- Positional params keep source order, and named keys are sorted bytewise (`String::cmp`).
- `for (y <- ch ~ (q…; k=v…))` and a bare `~ e` (payload `[e]`) become the source `(QUERY, ch, [q…], {k: v…})`. Payload and params are never both empty.
- `new x_1[: s_1], … in P` with at least one annotation becomes `(NEWSPACE, [a_1…a_k], Par{news: [New]})`.
- Each annotation entry is `[]` (no annotation) or `[s_i]`, with one entry per plain binder, so $`k = \mathit{bind\_count} - \lvert \mathit{uri} \rvert`$.
- An annotation on a URI binder is rejected (`SpaceTypeOnUriBinding`).
- Empty sections are erased: `x!(a;)` encodes as `x!(a)`, and `~ (e;)` as `~ e`.
- Decoders reject every non-canonical form (`EmptyCanonicalForm`, `NonCanonical`).

The full encoding table after this decision:

| Source form | Encoding | Marker | Recognized position |
|---|---|---|---|
| `use s { P }` | `(USE, s, P)` in `Par.exprs` | USE = `[0xE0, 0xD0]` | process position |
| `new x_1[: s_1], … in P` with at least one annotation | `(NEWSPACE, [a_1…a_k], Par{news: [New{…}]})` in `Par.exprs` | NEWSPACE = `[0xE0, 0xD1]` | process position |
| `x!(d…; p…, k=v…)` | trailing data element `(PARAMS, [p…], {k: v…})`, omitted without params | PARAMS = `[0xE0, 0xD2]` | `eval_send` (last evaluated data element) |
| `for (y <- ch ~ (q…; k=v…)) P`, bare `~ e` as `[e]` | receive source `(QUERY, ch, [q…], {k: v…})` | QUERY = `[0xE0, 0xD3]` | `unbundle_receive` (evaluated bind source) |
| `free Th(args)` | the value `(FREE, "Th", [args…])` | FREE = `[0xE0, 0xD4]` | factories (inert data elsewhere) |

*Amended by [decision 112](#decision-112): the Reified syntax leaves these marker tuples and takes protobuf fields. The canonical rules of this entry stay, and [decision 120](#decision-120) settles the open points of the new encoding.*

**User's words.** "Approve corrected (Recommended)"

**Reason.** The P2 design pass (items C1 to C3) found that the earlier table did not fit the code.

### <a id="decision-22"></a>Decision 22: P2 hooks

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force. [Decision 112](#decision-112) amends its hooks |
| Supersedes | None |
| Related | [Decision 18](#decision-18), [recognized position](glossary.md#recognized-position) |

**Statement.**

- P2 lands all four recognition hooks: the process filter, the `generated_message_eval` arm, the `eval_send` hook, and the `unbundle_receive` hook.
- Until P4 enables them, the hooks fail closed with `RuntimeUnavailable`, `ParamsUnsupported`, and `QuerySpecUnsupported`.
- One shared predicate, `is_evaluated_process_expr`, replaces both filter copies in `util/mod.rs`.
- `accounting/` stays byte-identical. So the funding resolver `accounting/lexical.rs` fails closed (`BugFoundError`) on Reified terms. It has no production caller.
  *Changed by [decision 89](#decision-89) and [decision 90](#decision-90): `accounting/` is no longer byte-identical. The merges add the marker support of the funding resolver and of the estimate.*
- Two findings go to the cost-accounting owner: the filter twin in `lexical.rs` (H-1), and the demand analyses that do not see marker bodies (H-2).
- The plan applies the wording corrections C6 and C10 under "Frontend-neutral syntax layer".
- Fact C7: `space_factory_urn.rs` exists only in the backup.
- Fact C8: `models` has `doctest = false`, so the encoding examples live in tests.
- Fact C9: gates build in `RRS_SCRATCH`, never in the source tree or in `/tmp`.

*Amended by [decision 112](#decision-112): the Reified syntax leaves the marker tuples, so the four hooks read the protobuf fields of decision 112.*

**User's words.** "Approve (Recommended)"

**Reason.** The P2 design pass (items C4 and C5) found that the hook wording of the plan did not fit the code.

### <a id="decision-23"></a>Decision 23: P3 parser design

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 24](#decision-24), [conservative extension](glossary.md#conservative-extension) |

**Statement.**

- UD-1: Keep the additive send grammar of codex, and rename `send_params_inputs` to `hyper_inputs`. The syntax trees of ordinary sends and the 57 existing tree-sitter corpus cases do not change.
- UD-3: The AST uses `Hyperparam` and `HyperparamList`.
- UD-4: `MalformedQuerySpec` covers a positional query param, the empty group `~ (;)`, and a query on a non-simple source (`!?`, `?!`, `!m`).
- UD-5: The parser checks syntax only. Value checks go to the shared validators in `models/src/rust/reified/` and to the node normalizers.
- UD-6: The parser reports errors by variant and span, with no `Display` text.
- UD-7: The crate stays at `0.1.x` until the P11 user gate.
- The new gate `ordinary_source_normalization_unchanged` checks every repository `.rho` and `.rhox` file. Each file parses and normalizes to identical bytes at the baseline and with the v3 parser (consensus checklist item 22).

**User's words.** "Approve (Recommended)"

**Reason.** The P3 design pass found that the parser wording of the plan did not fit the code.

### <a id="decision-24"></a>Decision 24: Keywords by lookahead

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 23](#decision-23), [conservative extension](glossary.md#conservative-extension) |

**Statement.**

- This is item UD-2 of the P3 design pass.
- A tree-sitter external scanner (`rholang-tree-sitter/src/scanner.c`) emits the `use` keyword only when separators follow, then a space name, then `{`. A space name is an identifier outside the USE exclusion table, `_`, or `@` with a simple quoted process.
- The scanner emits the `free` keyword only when separators follow, then an identifier outside the FREE exclusion table, then `(`.
- The exclusion tables (USE 11 words, FREE 11 words, QUOTE 5 words) come mechanically from the baseline `grammar.json` (parser commit `6548aec`).
- These sequences are never valid at the baseline, so every program that parses today parses unchanged.

**User's words.** "Lookahead (Recommended)"

**Reason.** Contextual keywords keep the parser a conservative extension of the baseline parser.

### <a id="decision-25"></a>Decision 25: Parser-branch commits (UD-9)

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 6](#decision-6), [decision 27](#decision-27) |

**Statement.**

- The `CLAUDE.md` of rholang-rs forbids `git add` and `git commit`, and decision 6 asks for milestone commits on `feature/reified-rspaces-v3`.
- The user resolved this conflict: `[agent]` milestone commits on the parser branch are approved.
- These commits use explicit pathspecs, with no push, no merge, and no publish.

**User's words.** The user chose "Commit per decision 6".

**Reason.** Decision 6 and the repository rule of rholang-rs conflicted, and only the user can resolve such a conflict.

### <a id="decision-26"></a>Decision 26: Completion goal

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 2](#decision-2), [decision 3](#decision-3) |

**Statement.**

- The campaign completes all tasks end to end.
- It allows no deferrals, stubs, hacks, workarounds, fixmes, todos, pragmatic decisions, technical debt, or other forms of incompletion.
- An explicit request of the user overrides these constraints.
- When the campaign asks the user a question, it waits for the explicit answer of the user before it continues.
- The explicit holds stay in force: P12 waits for SIG-F, the MeTTaTron space stays held, and the PathMap Bag work stays with its owner.

**User's words.** "complete all tasks, end-to-end, with no deferrals, stubs, hacks, workarounds, fixmes, todos, pragmatic decisions, technical debt, or other forms of incompletion; anything I explicitly request overrides these constraints; if you ask me a question, await my explicit response before proceeding"

**Reason.** The words of the user set the completion criterion of the campaign.

### <a id="decision-27"></a>Decision 27: Activation and rollout out of scope

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | None |
| Related | [Decision 21](#decision-21), [decision 25](#decision-25), [LFS](glossary.md#lfs) |

**Statement.**

- Activation and rollout are out of scope.
- The campaign adds no activation height, no scan script, no rollout procedure, and no rollout documentation.
- Staging the rollout is an operations task after the implementation is complete.

The plan keeps this technical background for the operations owners:

- Replay executes each deploy again from its source text.
- A pre-upgrade deploy that names a new URN passes admission, because the normalizer does not check URNs. It fails at run time (`96e0edbd7:util/mod.rs:244`), so an upgraded node would compute a different post-state for it.
- New nodes replay only above the LFS horizon (`initializing.rs:1146-1183`).
- The `header.version` of a block must equal the genesis version (`96e0edbd7:block_processor.rs:399`).

The plan also records two items under this decision:

- UD-9 resolved: the same resolution as [decision 25](#decision-25).
- Identifier rule: it implements the rule of [decision 21](#decision-21) that decoders reject every non-canonical form.
  - A param key or a theory name that a decoder accepts must be one that the frontend can produce.
  - `models/src/rust/reified/validation.rs` holds two constant word lists: the 26 words that a param key rejects (`REJECTED_PARAM_KEYS`), and the 18 words that a theory name rejects (`REJECTED_THEORY_NAMES`).
  - A P3b test checks every word-shaped string token of `grammar.js` against the parser.
  - `x!(d; w=1)` must parse as key `w` exactly when the validators accept `w`.
  - `free w()` must parse as a theory call exactly when the validators accept `w` as a theory name.
  - `Encoding.v` models the same two predicates.
  - The builtin theories `Nat`, `Int`, `String`, `Bool`, and `Any` must be accepted.

**User's words.** First "New networks only", and then "the better solution is to stage rollout once the implementation is complete, which is an ops problem unrelated to the current campaign".

**Reason.** The user classifies the rollout as an operations problem that is not part of this campaign.

## User decisions 28 to 51

The P4 design pass and its arbitration found more places where the plan did not fit the code.
The user approved each recommended option on 2026-10-04, as decisions 28 to 35.
On 2026-10-05, a P4 test, the P5 design pass, and its readiness review led to decisions 36 to 39.
These decisions override the earlier plan sections where they conflict, as decisions 19 to 27 do.

### <a id="decision-28"></a>Decision 28: Repeated channels in a group

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force. [Decision 103](#decision-103) replaces two clauses, and [decision 118](#decision-118) amends decision 103 |
| Supersedes | The rule of fix rule FR-1 that rejected a repeated channel (`DuplicateChannelInGroup`) |
| Related | [Decision 19](#decision-19), [canonical group](glossary.md#canonical-group), [store identity](glossary.md#store-identity) |

**Statement.**

- This is item A4 of the P4 arbitration.
- A channel group may name one channel more than once.
- Every group with two or more channels is non-decreasing by `stable_hash_provider::hash`, so a channel multiset has exactly one canonical order (fix rule FR-1').
- A group that names a channel $`k`$ times binds $`k`$ distinct records on it.
  *Replaced by [decision 103](#decision-103): a persistent record can bind several positions, as in the base ([decision 118](#decision-118)).*
- In a produce-side fire, the incoming datum binds exactly once.
  *Replaced by [decision 103](#decision-103): the data of a repeated channel bind as in the base, so a persistent incoming datum can bind several positions. [Decision 118](#decision-118) keeps the retry of the incoming datum at each of its positions (rule JN-9).*

**User's words.** "Allow, canonical order (Recommended)"

**Reason.** Runtime aliasing can create a join that names one channel twice.
The FIPS gives each pair of a matcher and a channel its own message, so the repeated channel binds distinct records.
*[Decision 103](#decision-103) found that the consume clause of the FIPS does not say this (`Reifying RSpaces.md:131-143`).*
A sorted list is the only non-decreasing arrangement of its elements, so the hot store never holds one channel multiset under two keys.
Two keys for one multiset would make the checkpoint refuse two actions on one history key.

### <a id="decision-29"></a>Decision 29: Joins into ordered collections in P5

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force. Implemented in P5 wave W3 by the [join engine](design.md#n12-wave-w3-of-p5-joins-of-one-space) |
| Supersedes | None |
| Related | [Decision 11](#decision-11), [decision 50](#decision-50), [head-only matching](glossary.md#head-only-matching), [counter meta-channel](glossary.md#counter-meta-channel) |

**Statement.**

- This is item A3 of the P4 arbitration.
- Queue, stack, and priority-queue spaces support joins across channels of one space (FIPS line 309).
- The design uses a continuation envelope with several `ord` values and a cascade that ends: it lifts a waiter and offers its data again.
- P5 implements these joins after its own design pass and its proofs of invariant preservation, cascade termination, and order independence.
- The P4 single-channel slice rejects such joins with `OrderedJoinUnsupported`, but only until P5 lands.
- P5 wave W3 implements the joins of one space for every discipline, and it retires `OrderedJoinUnsupported`.

**User's words.** "Implement in P5 (Recommended)"

**Reason.** The FIPS allows these joins.
A join into an ordered collection needs an envelope with several `ord` values and a cascade, and both need their own design and proofs.

### <a id="decision-30"></a>Decision 30: Peek fires re-offer the sent value

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force, consume-side clause amended 2026-10-06 by [decision 45](#decision-45) |
| Supersedes | The storing of the incoming datum of a produce-side peek fire in the P1 design (decision 19, P1 design §6) |
| Related | [Decision 19](#decision-19), [retention](glossary.md#retention), [re-offer](glossary.md#re-offer), [substrate design](design.md#s58-peek-re-offer-fr-10) |

**Statement.**

- This is item A1 of the P4 arbitration. Fix rule FR-10 implements it.
- When a send fires a peek waiter, the substrate does not store the incoming datum.
- The agent keeps the datum in flight, and it offers the datum to the next waiter as the next sub-operation.
- The re-offer has the produce identity (`Produce::create`), the observer sequence, the counter step, and the authority of the re-produce of the baseline.
- If no waiter matches, the re-offer stores the datum.
- A consume-side peek still leaves the stored record in place. [Decision 45](#decision-45) amends this clause: the COMM removes the record, and the same transaction stores it again, as the second send of the baseline does.
- The fire receipt does not mark the incoming datum as retained.

**User's words.** "Offer to next waiter (Recommended)"

**Reason.** With a peek waiter at the head of a queue, a stored copy of the datum can match the next waiter.
That pending match breaks the no-pending-match invariant of the space.
The re-offer equals the re-produce of the baseline reducer (`96e0edbd7:reduce.rs:1616-1678`), so the events and the observer calls stay equal to those of the host.

### <a id="decision-31"></a>Decision 31: Every operation on an ordered collection bumps its counter

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | The "state-changing" scope of [M-1](#m-1) and its sentence "A peek changes no state and does not touch the counter" |
| Related | [M-1](#m-1), [counter meta-channel](glossary.md#counter-meta-channel), [merge](glossary.md#merge) |

**Statement.**

- This is item A2 of the P4 arbitration.
- Every operation on an ordered collection consumes the counter of the collection and produces it again.
- This rule also covers a peek and a fire that changes no state.
- Merges are then serializable for each collection.
- Two branches that only peek one queue also conflict.
- Each peek pays the three counter events: a Consume, a COMM, and a Produce.

**User's words.** "Bump every operation (Recommended)"

**Reason.** The P4 design gives two counterexamples that pass merge checks #1 to #3 when reads and fires that change no state skip the counter.
In the first, each branch peeks one queue and then dequeues the head of the other queue.
In the second, each branch fires a persistent waiter on one queue and stores a datum on the other queue.
No serial order of the two branches gives the merged state.
With a counter step on every operation, both cases race on the counters, and merge check #1 reports the race.

### <a id="decision-32"></a>Decision 32: P4 plan-text changes

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force. Its open P8 item is settled by [decision 77](#decision-77). [Decision 106](#decision-106) replaces item A21 for `embed` and `ann`. On `ca-canary`, [decision 161](#decision-161) restores item A21 for them |
| Supersedes | The forwarder argument `GByteArray(sid)` of [I-2](#i-2), and the claim of [I-19](#i-19) that `SpaceAlreadyExists` stops the `Factory!!(…)` re-produce loop |
| Related | [Decision 18](#decision-18), [decision 22](#decision-22), [internal operation](glossary.md#internal-operation), [handle](glossary.md#handle) |

**Statement.** The user approved four changes of the plan text, items A5, A6, A7, and A21 of the P4 design.

- A5: `canonical_inner_channel_bytes` is the bincode of the sorted Par, which is the preimage of the store identity. Protocol Buffers encodes `locally_free`, so prost bytes would split one store channel into two keys.
- A6: `HANDLE_OP` is bound to the URN `rho:reified:internal:handleOp`. The baseline binds every system definition to a URN (`rho_runtime.rs:1761-1767`), and `registry_lookup` serves any key.
- A6, continued: the operation accepts a call only with the unforgeable `this`. It must be a `GPrivate` of exactly 34 bytes with KIND H or h, and its config record `C(sid)` must exist.
- A6, continued: this replaces the `GByteArray(sid)` forwarder of I-2, which would leak the capability through `config` and `toByteArray`.
- A7: P2 implements the send hook as the same-signature swap of `self.produce(` for `self.reified_produce(`. The function `reified_produce` splits the trailing params first, and it fails closed as decision 22 says.
- A7, continued: the H2 arm is one line without a guard, of at most 100 columns, for example `eval_marker`. The reason is that H1 admits only marker tuples into process position.
- A21: a persistent send (`!!`) to a two-byte `0xE0` operation channel, or to an H or h handle, aborts the deploy. The two-byte channels are the factories, `getSpaceAgent`, `assertEqual`, `vector`, and the internal operations.
  *Changed by [decision 106](#decision-106): a persistent send to `embed` or `ann` passes the send. It fails at its fire with `SystemProcessShapeError`, by rule P2 of DR-114. The abort at the send stays for the other operations.*
- A21, continued: the baseline never cancels the re-produce sibling of a persistent send (`96e0edbd7:reduce.rs:1295-1381`, `1680-1730`). So the claim of I-19 that `SpaceAlreadyExists` stops the loop was wrong.

**User's words.** "Approve all four (Recommended)"

**Reason.** The P4 design pass found that the plan text did not fit the code in these four places.

### <a id="decision-33"></a>Decision 33: assertEqual has arity 3

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | The two-argument call of the FIPS example, which is pseudo-code |
| Related | [I-18](#i-18), [getSpaceAgent](glossary.md#getspaceagent) |

**Statement.**

- This is item A12 of the P4 design.
- `rho:assert:assertEqual` has arity 3.
- The call `assertEqual!(ret, a, b)` replies on `ret` with a `GBool`, which is true when the sorted Par values of `a` and `b` are equal.

**User's words.** "Arity 3 with reply (Recommended)"

**Reason.** Every Reified system process has a fixed arity ([I-18](#i-18)), and a call needs a reply channel to return its result.
The two-argument call of the FIPS is pseudo-code.

### <a id="decision-34"></a>Decision 34: P4 detail items

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force. Item A15 amended by [decision 137](#decision-137). |
| Supersedes | None |
| Related | [Decision 32](#decision-32), [decision 33](#decision-33), [lock coverage](glossary.md#lock-coverage), [evaluation scope](glossary.md#evaluation-scope) |

**Statement.** The user approved the P4 detail items A8 to A11, A13 to A20, and A22 to A25. Section F of the P4 design report lists them.

- A8: no hunk for the peek result flag. Space fires never pass through the peek path of the reducer.
- A9: gates that fail closed in P4. Temp and seq spaces and `FREE` wait for P7, and user agents and matcher consumes wait for P8.
- A9, continued: P4 registers only the family `hashmap:queue`. P5 and P6 add the other families, and P5 adds the aliases.
- A10: a bounded chain of fires offers the datum again inside the transaction. A divergent pair, a persistent waiter and a datum that survives, starts one new intent for each round.
- A11: a record may have one par, with an empty payload. The plan said two or more.
- A13: a new Rocq module `SpaceFactory.v`, which the tracker leaves cite.
- A14: checker extensions, and a cumulative footprint policy `p4` that extends the policy `campaign`.
- A15: amendments of tracker leaves under the AAI-1 relay. The next items list them.
  *Amended by [decision 137](#decision-137): the AAI-1 relay is not asked. The tracker leaves keep their texts, and their closure reads them with these amendments.*
  - Real events: the canonical COMM sort (I-6), events of temp spaces (I-4), no activation boundary (decision 27), and filters through the module wrappers.
  - Replay consult: the case with several results moves to P6.
  - Private channels: bound to a URN.
  - Queue discipline: as A2 says, which is decision 31.
  - Space routing: the wording "derived maps".
  - Leaves `ra-04-01` to `ra-04-06`: the paths, the tag `0xF3`, the module `spaces/namespace.rs`, and the model `Namespace.v`.
  - Collection conflicts: crossed stacks in P5.
  - The TLA+ model of the handle unwrap: P8.
  - Head-only matching of stacks and priority queues: P5.
  - The alias of `getSpaceAgent`: P5.
- A16: the record of a handle produce uses the random state of the call.
- A17: the runtime captures the host at the start of `create_rho_env`.
- A18: R7 lands in P4, and it never packs arguments.
- A19: the code names are `RuntimeUnavailable` and `SpacesUnsupportedInNativeReplay`. [Decision 46](#decision-46) replaces the second name with `SpacesUnsupportedInNativeExecution`.
- A20: the record tags and the shape of the config record.
- A22: the errors of `getSpaceAgent` are typed replies.
- A23: the format of typed replies, and the rule "is a name".
- A24: data processes that a program sends inside `use` are not wrapped in a closure.
- A25: two branches that each create a new collection in one space conflict through the space counter `S(sid)`. This rule is conservative.

The P4 design also applies four compliance fixes without a new decision, because they follow recorded decisions:

- P4 locks every channel that an operation touches ([lock coverage](glossary.md#lock-coverage), fix rule FR-4).
- Agents use the metered matcher APIs, with a scan cap for each operation (I-12, M-3, arbitration item H8).
- P5 enables `QUERY`, because the receive of a priority queue needs it.
- Agents call `begin_evaluation_scope` at each root evaluation (fix rule FR-5'), and they never await between `begin` and `commit`.

**User's words.** "Approve (Recommended)"

**Reason.** The P4 design pass found these details while it designed the vertical slice of a queue space.
They follow the recorded decisions, or they fill details that the plan left open.

### <a id="decision-35"></a>Decision 35: P1 close-out scope

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force. Its shared freeze moved to P11 by [decision 75](#decision-75), and [decision 137](#decision-137) replaces the freeze with the host verification |
| Supersedes | The A5 realignment ledgers of the P1 close-out design |
| Related | [Decision 5](#decision-5), [decision 16](#decision-16), [verification.md](verification.md) |

**Statement.** The P1 close-out stays lean, and the pgmcp verification of P1 runs together with P4.

- The close-out finishes only the work that was in flight: the regression tests, the regression-side checkers, the closure checker and [verification.md](verification.md). P2 starts after the P1 commit.
- No realignment ledger is built. The seven ledger leaves close with existing evidence: the P0 backup manifest, the footprint pin of policy `p1-realign`, and the TRI-1 ledger in pgmcp.
- The six realignment leaves of the `SpaceStoreHandle` group are duplicates of the substrate leaf, which carries the same tests.
- The pgmcp verification runs of the P1 leaves happen in the same freeze as those of P4.
  *Changed by [decision 137](#decision-137): no freeze takes place. The final gate set runs the checks of the P1 and P4 leaves on a development host, and the leaves close at claimed_done.*

**User's words.** "Lean, verify at P4 (Recommended)", after "just make sure you remain focused and don't get lost in the woods" and "don't get stuck in perpetual support changes and never get around to the reified rspaces!"

**Reason.** The remaining P1 work was bookkeeping, not spaces. One shared freeze also saves a second freeze of the worktree.

### <a id="decision-36"></a>Decision 36: Space replay reproduces play when a deploy runs out of phlo

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | In force |
| Amends | [Decision 19](#decision-19): an unpaired replay fire fails at commit, after the observer calls of play, and no longer at staging. Rule D6 then also covers `ReplayDivergence`. |
| Related | [Unpaired fire](glossary.md#unpaired-fire), [pairing](glossary.md#pairing), [prefix atomicity](glossary.md#prefix-atomicity), [substrate design](design.md#s53-verify-fr-3), [the finding](findings/space-replay-out-of-phlo.md) |

**Statement.**

- The P4 test `space_queue_replay_equal` exposed the defect. Replay checked the COMM of each fire at staging, and it dropped the whole transaction at a missing COMM. So replay skipped charges that play made, and Casper rejected the honest block.
- In replay, a fire whose COMM the log does not hold is staged as unpaired, with no error at staging.
- At commit, the unpaired fire makes the observer calls of play in the same order. A rejected call returns the error and the cost of play.
- If every call accepts, the commit fails with `ReplayDivergence`, and the prefix stays applied (D6).
- The code changes only `rspace++/src/rspace/space_store_handle.rs` and `rspace++/src/rspace/replay_rspace/space_replay.rs`. Casper, the host, and the P4 agents do not change.
- Proofs and models: `EventCorrelation.v` restates conjunct 3 of H4 and adds the headline H23 `replay_reproduces_play_run`. `CheckpointReplay.tla` adds a phlo budget, the invariant T6 `ReplayOutcomeEqual`, and two Unsafe controls.
- The fix design of 2026-10-05 is outside the repository. The [finding](findings/space-replay-out-of-phlo.md) records the defect, its mechanism, and the fix.
- The related defect of host replay (pgmcp finding 9921) and the observation on a forged omission stay recorded for their owners. This campaign does not pursue them.

**User's words.** "Approve the fix (Recommended)". This decision amends decision 19. For the context, the user also said: "keep this campaign focused on Reified RSpaces!"

**Reason.** Casper compares the failed flag and then the cost of each replayed deploy.
Before the fix, a deploy that ran out of phlo inside a space transaction replayed to `ReplayDivergence` at a lower cost than play.
So any user could make validators reject an honest block with a phlo limit that runs out inside a space transaction.

With the fix, replay stages exactly the operations of play, and its commit makes the same calls on the same budget.
So the same call rejects, after the same prefix, and the cost is the same.
An unpaired fire never logs, removes, or unbinds anything, so each recorded COMM still pairs at most once, and a divergence still fails closed.

### <a id="decision-37"></a>Decision 37: Receive selection follows the F1r3lang rule from the F1r3lang merge on

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | In force. The rule takes effect in P12, after F1r3lang becomes the frontend of the node. |
| Supersedes | Correction S3 of the P5 readiness review |
| Related | [Decision 3](#decision-3), [decision 11](#decision-11), [decision 26](#decision-26), [F1r3lang](glossary.md#f1r3lang), [head-only matching](glossary.md#head-only-matching) |

**Statement.**

- **Timing.** The rule below is the target semantics of spaces. The register records it now, and the pgmcp leaf `rrs-f1r3lang-space-where-semantics` holds the notes. The campaign implements it only after F1r3lang is finalized and becomes the frontend of F1r3node, in P12, which waits for SIG-F.
- **Until then**, space receives use the current guard rule of this tree, as the host does. A consume takes the first spatial match of each bind and checks the guard once, and a refusal parks the waiter (`ops_consume.rs:112-141`). On the produce side, a guard refusal moves to the next waiter (`96e0edbd7:space_matcher.rs:351-360`). Head-only disciplines test only the head, so both rules agree for the queue, the stack, and the priority queue.
- **The set discipline under the current rule** (readiness review S3, option (a)). A guarded waiter can park while a stored member passes its guard. A later send of an equal member then fires the waiter with the incoming member. The agent then retires the stored members of that class with single-channel `K_retire` COMMs, so the class leaves the set. Only a `where` guard reaches this case. Under the rule of F1r3lang it cannot arise, because the consume selects the passing member.
- **The target rule (notes for P12).** F1r3lang records the guard rule of the host as its defect D1, and it fixes the rule. In the fixed rule, a `where` guard takes part in candidate selection, and a guard failure counts as a pattern non-match. A receive fires with the lexicographically least selection whose data match spatially and pass the guard, over the canonical candidate order. The repository `f1r3node-rust-f1r3lang` implements this search in lines 380 to 470 of `rspace++/src/rspace/space_matcher.rs`.
- At P12, spaces adopt the rule in their own agents, with no host change. Single-bind receives take the first candidate, in discipline order, that matches and passes the guard. Head-only disciplines test only the head, so a head that fails the guard blocks ([decision 11](#decision-11)). Joins use the complete search of F1r3lang, with its second repair. In that repair, a spatial dead end at a later bind backtracks to the next datum of an earlier bind. The `K_retire` step of the set then becomes unreachable for single-bind receives.
- Until P12, the join search of P5c is the algorithm of the baseline. It takes the first spatial match for each bind, and it checks the guard once. The plan section on PathMap delivery states the same rule.
- **Scope.** This campaign does not implement the where-clauses of F1r3lang: not the syntax, not the guard decider, and not the D1 fix of the host matcher. Those belong to F1r3lang ([decision 3](#decision-3)). Space agents only order their own candidate search, and they call the existing guard check of the injected matcher (`SpaceMatcher::admits`, `check_commit_metered`). No host, matcher, or normalizer code changes.

**User's words.** "F1r3lang rule, full (Recommended)", after "Review the where semantics in `[WORKSPACE_ROOT]/f1r3node-rust-f1r3lang/` and refine your question accordingly". Then "Take notes how the where-clause semantics should apply to the new Reified RSpaces but the semantics won't be implemented until F1r3lang is finalized and becomes the frontend of F1r3node." For the scope: "You are not responsible for implementing F1r3lang's where-clauses -- just so we're clear!" The register writes the workspace root of the path as `[WORKSPACE_ROOT]`.

**Reason.** F1r3lang treats the guard rule of the host as a defect.
Under that rule, a guard does not take part in candidate selection, so a guarded receive can park while a stored datum passes its guard.
Spaces adopt the corrected rule so that they agree with F1r3lang when F1r3lang becomes the frontend.
F1r3lang is not final yet, and another agent owns it, so the implementation waits for P12.

### <a id="decision-38"></a>Decision 38: Priority-queue waiters wait in one queue per level

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | In force |
| Supersedes | Correction S4 of the P5 readiness review |
| Related | [Decision 11](#decision-11), [decision 29](#decision-29), [I-10](#i-10), [head-only matching](glossary.md#head-only-matching), [waiter](glossary.md#waiter) |

**Statement.**

- The legacy branch keeps one data queue for each level, and it keeps its waiters in one bag. Level 0 is the highest level, and the default level is the lowest. Each level is first in, first out, and head-only.
- The legacy code is `PriorityQueueDataCollection` with `BagContinuationCollection`, in lines 1719 to 1725 of `system_processes.rs` on the legacy branch. This decision refines the waiter side.
- A receive with `priority=p` waits in the waiter queue of level `p`. A receive with no priority waits in an unrestricted waiter queue. It takes the first matching level head in ascending level order, as the legacy receive does.
- When one datum could fire waiters of both kinds, the older waiter fires, which is the waiter with the lower `ord`.
- The P5b design specifies the details, and it argues confluence again (readiness review S4).

**User's words.** "One per level, that's how they were implemented in the legacy feature branch which you may review for inspiration. This branch should be a revival and refinement of the legacy branch.", then "As proposed (Recommended)".

**Reason.** This branch revives and refines the legacy branch, which keeps one queue for each level.
The P5 readiness review found that the confluence argument of the cascade needs one head waiter for each head-only collection.
A waiter queue for each level gives each queue one head, and the order rule decides between the two kinds of waiters.

### <a id="decision-39"></a>Decision 39: P5 design choices F1 to F17 and F20, without F21

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | In force. The value of F9 is vetoable, as the cap of [I-21](#i-21) is. |
| Supersedes | None |
| Related | [Decision 28](#decision-28), [decision 29](#decision-29), [decision 37](#decision-37), [decision 38](#decision-38), [I-16](#i-16), [I-21](#i-21) |

**Statement.** The user approved the P5 design choices F1 to F17 and F20, and the user dropped F21. The P5 design report lists the choices, and the corrections S1 to S7 and E1 to E5 of its readiness review apply.

- F1: HashSet moves to P7.
- F2: the stack and the priority queue settle with lift-and-re-offer, the cascade of [decision 29](#decision-29).
- F3: set retirement is one consume over `[D;n]`, a group that names the data channel `D` of the collection `n` times ([decision 28](#decision-28)).
- F4: PathMap delivers through the prefix marker and single-channel retire COMMs.
- F5: the set key is the bincode of the sorted `Par`.
- F6: an unprioritized send goes to its own lowest level.
- F7: the `size` of an array is required, and `cyclic` is `false` by default.
- F8: a forged channel in an Array or Vector space aborts with `NotAnIndexName`.
- F9: the PathMap depth cap is 64, with the abort `PathTooDeep`. The value is vetoable.
- F10: at the round cap, the original operation is re-issued, as in P4.
- F11: a `new` inside `use` of an Array or Vector space runs one allocation job. The hot line `96e0edbd7:reduce.rs:2588` gains `.await`.
- F12: the tracker leaf `rrs-spaces-determinism-collision-ties` completes in P6.
- F13: the legacy Rocq modules get the dispositions that the P5 design report lists, with the changes of its readiness review. The port drops the axiom `FunctionalExtensionality`.
- F14: two set waiters are equal only when they are byte-identical.
- F15: a cell holds one record and one waiter.
- F16: PathMap bag and set peeks do not bump the token, which is the space counter that orders a PathMap space. [Decision 51](#decision-51) amends F16 for a peek whose second send changes state.
- F17: the `temp` and `seq` rows of the pattern-enforcement matrix complete in P7.
- F20: the `[D;n]` consume never parks, so [I-16](#i-16) holds.
- F21 is dropped: no `MixedArrowJoin` error code, because a program cannot reach it.

**User's words.** "Approve all (Recommended)", after the items were elaborated.

**Reason.** The P5 design pass found these choices where the plan and the FIPS leave details open, or where the plan does not fit the code.
The readiness review corrected the design, and it recommended each approved choice, some of them with changes.
A receive has one peek flag for all its binds, so no program can make mixed peeks, and F21 is not needed (readiness review S5).

### <a id="decision-40"></a>Decision 40: Space charging follows the cost-accounted-rho policy

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | Retired by [decision 89](#decision-89). P5 applied it. |
| Supersedes | The phrase "per-operation candidate-scan caps" of the plan sections "Bounded work" and I-12, and the matching words of [decision 34](#decision-34) |
| Related | [Decision 41](#decision-41), [decision 42](#decision-42), [I-12](#i-12), [I-21](#i-21), [M-3](#m-3) |

**Statement.**

- **Scans: no structural candidate-scan cap.** As in DR-88 of `feature/cost-accounted-rho`, an agent reserves every read and copy before it makes it. It reserves on the host-work budget of the deploy.
- It reserves through the metered matcher (`get_metered`, `check_commit_metered`) and the reservation helpers of `shared/src/rust/clone_backing.rs`.
- The dimensions map as on that branch: operations to VerificationOperations, scanned bytes to VerificationBytes, and backing bytes to SearchStateBytes.
- Nothing is inspected up front. A budget that runs out gives the deterministic error `HostWorkRejected`.
- `FIRE_ROUND_CAP` of [I-21](#i-21) stays, because it bounds the size of a transaction, not a scan.
- **PathMap delivery: the vehicle carries the payload.** The delivery record that is never stored is `[envelope(MARKER, src(d)), EList(p∖q), payload…]`, so its introduction bytes cover the payload, as the equivalent host produce does. Stored markers stay short.
- The campaign does not edit the accounting module ([M-3](#m-3)). In this tree the host-work budget is `None` in `inj_attempt`. So these charges bound nothing in production until the cost-accounting work activates the budget, as for host operations.

**User's words.** On the scan cap: "Use the policy of the latest feature/cost-accounted-rho branch changes (see: ~/Workspace/f1r3fly.io/f1r3node-rust/)". On the cost of a PathMap delivery: "Use the policy of the latest feature/cost-accounted-rho branch changes".

**Reason.** One charging policy for host operations and space operations keeps the cost of a space operation equal to the cost of its equivalent host program.
DR-47 of that branch charges a send its introduction whether the send is delivered or stored, so no charge depends on the arrival order.

### <a id="decision-41"></a>Decision 41: Bag and set spaces order candidates by source hash

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | Superseded by [decision 102](#decision-102) on 2026-10-27. P5a applied it, and [decision 89](#decision-89) amended its reason. |
| Supersedes | "Ascending record bytes" for the bag, and the key order of set classes, in the disciplines table of the plan |
| Related | [Decision 40](#decision-40), [decision 44](#decision-44) |

**Statement.** As in DR-75 of `feature/cost-accounted-rho`, the bag and set agents order their candidates by the hash of their source produce or consume.
They compare full digests only between equal source hashes, and the store index decides last.
The rule is the canonical order of `rspace++/src/rspace/candidate_order.rs`, which the host uses since the merge of [decision 44](#decision-44).

**User's words.** "Source-hash order (Recommended)".

**Reason.** The order reads only precomputed hashes for distinct sources, so its work does not grow with the payloads.
The host and the spaces use one order, so a space operation and its equivalent host program choose the same candidate.
*Amended by [decision 89](#decision-89): since DR-129, host play picks at random among the candidates, and replay keeps the canonical order as its own order.*
*The spaces keep the canonical order, because each choice of a space must be a function of its entries (DT-1 of the specification).*
*The tests that compare a space with its host program pin host play to the canonical choice.*

*Superseded by [decision 102](#decision-102) on 2026-10-27: the spaces also pick at random in play, as the host does since DR-129. Replay follows the recorded pick. The design of decision 102 restates the rule DT-1.*

### <a id="decision-42"></a>Decision 42: The queue agent's metering is aligned now

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | Retired by [decision 89](#decision-89). It was implemented with the model `AgentReadCoverage.v`. |
| Supersedes | The one-dimension `ScanMeter` of P4, which charged `SearchCandidates` for each matcher call |
| Related | [Decision 40](#decision-40), [I-12](#i-12), [M-3](#m-3) |

**Statement.** The P4 queue agent follows [decision 40](#decision-40) now.
`ScanMeter` takes the dimension mapping of `feature/cost-accounted-rho`.
The agent reserves its own envelope decodes, payload copies, clones, and tie-breaks before each one.
The change touches the committed P4 code (`reified/costs.rs` and `spaces/*`) and the tests that pin the old mapping.

**User's words.** "Align now (Recommended)".

**Note of decision 45.** The legacy charges of [decision 45](#decision-45) walk the encoded lengths of the staged operations and reserve no host work, as `ChargingRSpace` does.
A legacy deploy has no host-work budget, so such a reservation would have no effect.

**Reason.** After the merge of [decision 44](#decision-44), the matcher reserves its own reads with that mapping.
The old `ScanMeter` would drop the operations and the backing bytes that the matcher reserves, so its charges would differ from those of the host.

**The policy of the branch.** The rules come from the code of `feature/cost-accounted-rho` at `4d67b5ccc`:

- The mapping of `reserve_native_observation_work` sends operations to VerificationOperations, scanned bytes to VerificationBytes, and allocated bytes to SearchStateBytes.
- The metered matcher reserves each read that it makes, and its caller adds no charge for a call (DR-88).
- A caller copies only what it selects, and it reserves each copy first (DR-81, DR-82).
- A move out of a container reserves one read of the moved slot (DR-91).
- The branch reserves the encode of a random state. It does not charge a split or a decode of a random state.

**Implementation.** `ScanMeter` (`reified/costs.rs`) reserves with that mapping, and it skips every walk without a budget.
The record builders and decoders have metered forms (`spaces/record.rs`).
A builder reserves a copy of a template of its envelope, because every envelope of a kind has the shape of its template.
A head scan decodes each envelope, reserves each comparison, and copies only the head (`spaces/generic.rs`, `spaces/disciplines/queue.rs`).
The bump copies only its counter record and moves the copy into the fire (`spaces/counter.rs`).

The outcome after the commit only moves values out of its receipt, and the agent prepays that work at staging.

**Verification.** `AgentReadCoverage.v` proves that every operation reserves each read before it makes it, and that no reservation follows the commit.
It also proves that the charges do not depend on the list order of the store or on unread payloads.
Five mutants of the model and the properties `prop_agent_*` of `rholang/tests/reified_p4_props.rs` check these claims ([verification](verification.md#1110-metering-of-decision-42)).

### <a id="decision-43"></a>Decision 43: A re-issued persistent operation keeps its first-round identity

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | In force. Implemented in commit `bc7783417`. |
| Amends | [Decision 31](#decision-31) for re-issued operations: the counter still bumps in every round |
| Related | [I-21](#i-21), [decision 29](#decision-29) |

**Statement.** On `feature/cost-accounted-rho`, a persistent produce keeps one identity across its re-produces, and its introduction is charged once for each identity in each deploy.
So a persistent space operation keeps the `ord` of its first round when it is re-issued at a divergent pair or at `FIRE_ROUND_CAP`.
Thus it also keeps its record and its identity.
The counter still bumps in every round ([decision 31](#decision-31)).
A design pass decides where a re-issued element takes its FIFO place before the code changes.

**User's words.** On the cost of re-issued persistent operations: "refer to the feature/cost-accounted-rho branch".

**Reason.** The same identity in every round makes the introduction charge independent of the number of rounds, as on the host.

### <a id="decision-44"></a>Decision 44: Merge of feature/cost-accounted-rho at 4d67b5ccc

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | In force |
| Amends | The base revision of every regression baseline: HEAD names the node code at `4d67b5ccc` |
| Related | [Decision 40](#decision-40), [decision 41](#decision-41), [decision 42](#decision-42), [decision 43](#decision-43), [verification 8.8](verification.md#88-the-merge-of-featurecost-accounted-rho) |

**Statement.**

- The campaign merged `feature/cost-accounted-rho` at `4d67b5ccc` into `feature/reified-rspaces`. The merge base is `e748426`.
- The footprint digests, the protobuf schema pins, and the three ordinary corpora moved to `4d67b5ccc` ([verification 8.8](verification.md#88-the-merge-of-featurecost-accounted-rho)). The corpora were captured in a clean export of that commit.
- The merge adapts the Reified code to the branch in four places:
  - `matching.rs` passes the matched data by reference to `check_commit_metered`.
  - `schedule.rs` registers each space job task in the session registry of detached tasks.
  - The reply of a handle `produce` is the last branch of the outcome, because a dispatch now ends the participant that makes it.
  - The model of the scheduler paths in `EventCorrelation.v` follows the compacted split DR-84.
- Casper does not change, and the footprint confirms that every file outside the approved Reified edits equals `4d67b5ccc`.

**User's words.** "in fact, do you want to go ahead and merge its latest changes into this branch?", then "yes, merge it carefully".

**Reason.** Decisions 40 to 43 take their rules from that branch, and the branch changes the host that the spaces must match.
With the merge, the spaces and the host share one candidate order, one dispatcher, and one charging policy.
The tests compare them on one base.

### <a id="decision-45"></a>Decision 45: Space operations pay the legacy storage charges of the host

| Field | Value |
|---|---|
| Date | 2026-10-06 |
| Status | In force for Rule E, which is implemented. [Decision 90](#decision-90) removes Option P, as [decision 69](#decision-69) planned. |
| Amends | [Decision 30](#decision-30), its consume-side clause, and the retention rule FR-10 of [decision 19](#decision-19) |
| Related | [Decision 40](#decision-40), [M-3](#m-3) |

**Statement.** In a legacy deploy, each staged space operation pays the storage and event charges that `ChargingRSpace` makes for the equivalent host call.
The agent makes the pre-charge of an operation in its `before_observe` callback.
It carries the post-charges of the operation to the callback of the next operation.
It makes the post-charges of the last operation after the commit.

A peek is charged as the branch charges a peek on a channel.
A study of the branch at `393d6791a` found the rule of the host.
The COMM of a host peek removes the record, and the reducer sends the record again (`produce_peeks`).
The branch charges that second send in full, and never as a free retry (DR-47).
In legacy mode it is one more event fee, and in native mode it is a new introduction.

So a consume-side peek on a space removes the record in its COMM (Rule E).
The same transaction then stores the record again, with its envelope and its order.
The events and the charges then equal those of the branch in both modes.
This amends the consume-side clause of [decision 30](#decision-30) and the retention rule FR-10 of the substrate.

**User's words.** On peeks: "Charge how the feature/cost-accounted-rho branch charges peeks on bags/channels". On the study's rule: "Re-store as the host (Recommended)".

**Reason.** [Decision 40](#decision-40) makes space charging follow the policy of `feature/cost-accounted-rho`.
For a legacy deploy, that policy is the charges of `ChargingRSpace`, and the substrate of the spaces bypasses it today.

**Scope of Rule E.** The user decided the scope on 2026-10-06: "Apply everywhere (Recommended)".
The substrate keeps no record for any peek, also not the stored candidates of a produce-side peek join.
Every fire removes what the host removes.
The agent stores each removed non-persistent record of a peek again, in the same transaction.

**Implementation of Rule E.**

- Substrate: `check_peeks` replaces `peek_retention`, and it decides nothing about the removal. `removed_records` returns every stored non-persistent candidate of a fire.
- The play and the replay backends always call `remove_matched_datum_and_join` or `store_persistent_data`. `fired_receipt` keeps the persist flags of `wrap_result`.
- Agent: after the fire of a peek receive, `Plan::restore` stages a produce of the same record bytes, with the outcome Store and `persist = false`.
- The callback of the re-store registers the cost authority of the record (`Introduction::for_record`), and the re-store bumps no counter.
- One commit: the substrate change and the re-store land together, because `put_datum` does not deduplicate data. A re-store alone would store a second copy, and a removal alone would lose the record.

**Implementation of Option P.**

*Removed by [decision 90](#decision-90): DR-134 of the base deletes the legacy meter.*
*So the merge of `702496775` removes Option P with its chain, its model and its tests, as [decision 69](#decision-69) planned.*
*The list below describes Option P before that merge. Rule E stays in force.*

- `reified/legacy_charges.rs` computes the [legacy charges](glossary.md#legacy-charge) of each staged operation: `produce_charges` and `consume_charges` restate `ChargingRSpace` and its `handle_result`.
- `LegacyChain` stages every operation of a space job. The callback of an operation charges the carried post-charges of the operation before it, then registers the introduction, then charges the pre-charge.
- `LegacyChain::finish` charges the post-charges of the last operation after the commit, in the finish step of the prepared job.
- The chain is active only in a legacy deploy with a metered budget. The counter bump, the plans of the queue, the re-store, and the creation of a space all stage through it.
- The design is section [N10](design.md#n10-legacy-charges) of the design, with Figure N10.
  *Changed by [decision 90](#decision-90): section N10 now states the retirement of these charges, and the design has no Figure N10. The file [diagrams/17-legacy-charge-chain.puml](diagrams/17-legacy-charge-chain.puml) keeps the figure.*
- The evidence is section [11.14](verification.md#1114-legacy-charges-of-decision-45) of the verification dossier. It holds `LegacyCharges.v` (Q79 and Q80), the invariant `LegacyChargesFollowHost` of `CheckpointReplay.tla` (U13), the tests, and the controls.

### <a id="decision-46"></a>Decision 46: Spaces fail closed in native execution

| Field | Value |
|---|---|
| Date | 2026-10-06 |
| Status | Superseded by [decision 47](#decision-47) on 2026-10-07 |
| Amends | [I-13](#i-13), and the code names of item A19 of [decision 34](#decision-34) |
| Related | [Decision 44](#decision-44), [decision 47](#decision-47) |

**Statement.** Native play and native replay both reject the first space operation of a deploy, before any space work.
The error code is `SpacesUnsupportedInNativeExecution`, and it replaces `SpacesUnsupportedInNativeReplay`.
The change touches campaign files only, and it makes no edit in Casper.

**User's words.** "Land Stage 1 now (Recommended)".

**Reason.** Since the merge of [decision 44](#decision-44), proposer self-certification and validator replay run every offered deploy in the native replay environment.
That environment rejects every space operation, while native play ran it.
So the proposer did the play work of a space deploy and then quarantined the deploy.
One rule for play and replay makes the deploy fail in play, and native replay reproduces that failure.

### <a id="decision-47"></a>Decision 47: Full native support for spaces is its own phase

| Field | Value |
|---|---|
| Date | 2026-10-06 |
| Status | In force. Implemented on 2026-10-07. [Decision 48](#decision-48) moved the phase after P5. [Decision 78](#decision-78) adds one test edit to the accounting module. [Decision 89](#decision-89) retires the metered view reads. |
| Amends | [M-3](#m-3), for one accessor. It supersedes [decision 46](#decision-46) and [I-13](#i-13). |
| Related | [Decision 46](#decision-46), [decision 48](#decision-48), [I-11](#i-11), [I-12](#i-12) |

**Statement.** Spaces get full support on the native path in their own phase, after [decision 43](#decision-43).
The phase starts with a design pass, and then it delivers code, formal models, and tests.
It adds one accessor of about 20 lines to `accounting/native_runtime/checked_operations/trace/replay/session/execution.rs`.
That accessor is the only exception to [M-3](#m-3).

**User's words.** "Plan it after decision 43 (Recommended)".

**Reason.** The native path is the default of protocol version 6.
A space backend over the tickets of the native replay session needs the space store of the session, and the session keeps its store private.

**Process.** The user chose "Me + review agent (Recommended)" on 2026-10-07.
The main session refreshed the design, one read-only agent arbitrated it, and the main session checked the findings in code.
The user then approved design v2 ("Approve v2 (Recommended)").

**Implementation (2026-10-07).** Six steps implement design v2:

1. The substrate meters the space view in native execution (commit `9ddcaa127`).
   *Retired by [decision 89](#decision-89): the merge of `4c58a925f` removes the metered view reads, with the H27 headline and the RH-3 tests.*
2. The native replay backend of spaces replays each staged operation against its journal row (commit `9d9f31b7d`).
3. The accessor `space_store`, the bound state of the runtime and the bind call run spaces in native execution (commit `9390408c4`).
4. The integration suite certifies space deploys at the v6 limits (commit `bbe6d03d2`).
5. The formal models add H24 to H27 to `EventCorrelation.v` and the new module `NativeReplay.tla`.
6. The documents record the design, the specification, the verification, and the findings for the cost-accounting owner.

**TLA+ placement.** The user chose "New NativeReplay.tla (Recommended)" on 2026-10-07.
The models of design v2 section 5 are in a new module, so `CheckpointReplay.tla` and its 20 configurations stay unchanged.

**Epoch closure.** A probe of step 4 showed that a forged journal could hang native replay of a space deploy: 64 of 109 forgeries hung.
Commit `c6cb371ba` closes the epoch when a native space operation fails, except after a published denial.
*Retired by [decision 124](#decision-124): no failure closes the epoch now. A waiter of a failed row parks as a counted waiter of the base stall rule.*
The [findings](https://github.com/F1R3FLY-io/f1r3node-rust/blob/96e0edbd7940b090855b2c53f3cec428d1e4ab66/docs/rspace/reified-rspaces/findings/native-execution-cost-accounting.md) record the same lost wake-up in the host path as F-47-4, with F-47-1 to F-47-3 and the measurement M-47-1.

### <a id="decision-48"></a>Decision 48: The work order after decision 43

| Field | Value |
|---|---|
| Date | 2026-10-06 |
| Status | In force |
| Amends | [Decision 47](#decision-47), its timing |
| Related | [Decision 43](#decision-43), [decision 45](#decision-45) |

**Statement.** The work continues in this order:

1. Commit [decision 43](#decision-43).
2. Implement and commit [decision 45](#decision-45), Rule E and Option P, in the shared agent and substrate.
3. Run P5 with parallel agents on separate files. Each discipline and each outer store gets its own batch, and one owner edits `generic.rs` and the family dispatch.
4. Run [decision 47](#decision-47), the native support, after P5. Until then, spaces fail closed in native execution ([decision 46](#decision-46)).

Each phase runs one full gate set, not each decision.
Before its commit, each decision runs its targeted tests, the formal legs that it changes, the checkers, and the document lint.
It also runs the empty-state-hash regression tests of I-14.

**User's words.** The user asked why one space took so much time, and then chose "Speed up as proposed (Recommended)".

**Reason.** About 184 production lines are specific to `hashmap:queue`: 131 in `queue.rs` and 53 in `hashmap.rs`.
About 12,550 lines are the shared framework that every family reuses.
The framework holds the substrate, the encoding, the agent framework, the factory, the handle, the routing, and the runtime.
So the other families can reuse the framework in parallel batches.

### <a id="decision-49"></a>Decision 49: One fire count for each space transaction

| Field | Value |
|---|---|
| Date | 2026-10-06 |
| Status | In force. Implemented in P5 wave W2 |
| Amends | [I-21](#i-21), its scope: the settles of an operation count on the fire count of its transaction |
| Related | [Decision 43](#decision-43), [decision 45](#decision-45), [decision 48](#decision-48) |

**Statement.**

- One space transaction makes at most `FIRE_ROUND_CAP` fires. The settle before the plan, the plan, the settle after the plan and a peek re-store count on one count.
- `Plan` holds the count, and `Cx::rounds` gives it to every driver (`rholang/src/rust/interpreter/spaces/generic.rs`).
- `open_plan` runs the settle before the plan. When that settle fills the transaction, the operation re-issues before its plan stages anything, with the order rule of [decision 43](#decision-43).
- A second send of a peek that meets a full transaction re-issues before it fires.
- A settle job is a transaction of its own, so it starts at the count 0.
- The step of a `K_lift` is the fire count of the transaction at the lift.

**User's words.** The STACK batch found that the settle before a stack plan, the plan and the settle after it each started a count of their own.
So one transaction could make $`3 \times \mathrm{FIRE\_ROUND\_CAP}`$ fires. Asked how to resolve this against I-21, the user answered "Go with the most principled solution".

**Reason.**

- I-21 bounds the fires of one transaction. Counts of their own gave a bound of three times the cap, which no rule states.
- One count states the bound of I-21 exactly. The shape of each transaction stays deterministic, so play and replay agree.
- A queue, a bag and a cell have no settle, so their transactions and the queue parity golden do not change.

**Evidence.** The test `space_stack_plan_after_a_full_settle_reissues_the_operation` shows the re-issue of a full transaction.
The property `prop_stack_settle_bounded_any_schedule` checks the bound on every schedule. The stack models `StackDiscipline.v` and `StackDiscipline.tla` and the restore check of `GenericRSpace.v` model the count.

### <a id="decision-50"></a>Decision 50: Joined set collections cascade

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force. Implemented in P5 wave W3 |
| Amends | The joins plan of [decision 29](#decision-29): its claim that a removal exposes no fire on a collection without a head |
| Related | [Decision 37](#decision-37), [decision 41](#decision-41), [decision 49](#decision-49), [join engine](design.md#n12-wave-w3-of-p5-joins-of-one-space) |

**Statement.**

- The [join engine](glossary.md#join-engine) runs its [cascade](glossary.md#cascade) for a set collection as for a collection of a queue, a stack, a cell or a priority queue.
- The cascade of a set has the parts of every other cascade: the lift and the re-offer, and the retirement of the bound classes.
- It also has the one fire count, the settle before the plan, and the carry at the cap.
- A bag keeps no cascade.
- The driver of one set collection does not change, and [decision 37](#decision-37) and [decision 41](#decision-41) do not change.

**User's words.** The JOINS-FORMAL batch found that a set class can move when a fire removes its first member.
Asked how to resolve this, the user answered "Cascade for sets (Recommended)".

**Reason.**

- A set class sits at the place of its first member in the canonical order of DR-75 ([decision 41](#decision-41)).
- A fire can remove a non-persistent first member while a persistent member of the class stays. The class then takes the place of the persistent member.
- A waiter can bind one set collection two or more times. Such a parked waiter without a guard can then have a match under the greedy search of [decision 37](#decision-37).
- Without a cascade, nothing fires that waiter, and the space keeps a pending match.
- A bag has no classes, and a removal only makes the pool of each bind smaller. So a removal never gives a bag waiter a match that it did not have.

**Evidence.** `set_join_class_shift_breaks_inv_scan` in `JoinCascade.v` proves the pending match of the set without a cascade, and `ref_fill_mono` proves the monotonicity of the bag.
The unit test `space_join_engine_set_cascade_fires_a_waiter_that_a_class_move_exposes` in `rholang/src/rust/interpreter/spaces/join.rs` shows the fire of the exposed waiter.
A set has no counter, so the engine keys each `K_lift` on a set by the source hash of the lifted record.
So each lift of a set has an identity of its own.

### <a id="decision-51"></a>Decision 51: A PathMap bag or set peek bumps the token when its second send changes state

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force. Implemented in P5 wave W3 (Phase 2 of the PathMap engine) |
| Amends | F16 of [decision 39](#decision-39) |
| Related | [Decision 45](#decision-45), [decision 31](#decision-31), [M-1](#m-1) |

**Statement.**

- A peek on a PathMap bag or set space bumps the token $`S(\mathit{sid})`$ exactly when its transaction changes state.
- Under Rule E, the peek COMM removes the delivered path marker.
- The second send of the datum is then offered to the waiters of its path and of each prefix of the path.
- When the second send fires a waiter that does not peek, it spends the datum and retires its record and its markers. That transaction bumps the token.
- When no such waiter fires, the second send restores the marker with its identity. That transaction changes no state, and it does not bump the token.

**User's words.** The PATHMAP-ENGINE batch asked how F16 applies under Rule E, and the user answered "Bump on change (Recommended)".

**Reason.**

- F16 predates Rule E, so it assumed that a peek leaves the datum and its markers in place.
- Under Rule E, the second send of a peek can spend the datum and retire markers under prefixes that other operations share.
- The token keeps two deploys of one block that write under one shared index channel in one chain ([M-1](#m-1)). A rejected chain then leaves no orphan marker and no missing marker.
- A peek whose marker returns changes no state, so it needs no bump.
- So concurrent pure reads of a bag or a set stay free of conflicts.

## User decisions 52 to 65

Decisions 53 to 61 come from the P6 design pass of decision 52. The report is the design record of these entries.
Its main terms are these:

- **TL_V** is the fragment of tensor logic that VectorDB spaces implement.
- **TEL** is the tensor equation language, the index notation of the paper, written as text.
- A **correctly rounded** value of a function is the exact real value, rounded to the nearest number with a declared precision.

### <a id="decision-52"></a>Decision 52: Tensor logic and the ChromaDB backend join the VectorDB phase P6

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force. Implementation in P6, after [decision 47](#decision-47). [Decision 65](#decision-65) moves the tensor-logic part to P12 |
| Amends | The deferred follow-ups `rrs-fu-tensor-ops` and `rrs-fu-external-backends` (ChromaDB part) of the design ledger |
| Related | [Decision 40](#decision-40), [decision 41](#decision-41), [decision 48](#decision-48), decisions 53 to 61 |

**Statement.**

- P6 implements tensor logic for VectorDB spaces, with a syntax and semantics that the user approved for intuition and familiarity.
- P6 also integrates ChromaDB, the third-party vector database of the node (`rho:chroma:*`).
- ChromaDB mirrors the records of a VectorDB space and answers advisory queries. The native engine decides every match.
- Text embeddings are computed once by the proposer and recorded with the datum. Replay reuses the recorded values.
- The legacy tensor support of the old feature branch is rewritten, not ported.

**User's words.**

- "for the vectordb reified rspace, there is the built-in vectordb and there's integration with a 3rd-party vectordb in f1r3node -- let's include support for the third-party vectordb (I don't recall the name) in the vectordb reified rspace support and tests including syntax and such."
- "I wasn't happy with the legacy support for tensor logic in the old feature branch."
- "if applicable, keep f1r3lang/gslt/oslf integration in mind."
- The user chose "Design pass now (Recommended)", "Mirror + recorded embeddings (Recommended)" and, for the design, "Approve all (Recommended)".

**Reason.**

- The FIPS asks to look into tensor logic for a vector database, and the paper is "Tensor Logic: The Language of AI" (Domingos, arXiv 2510.12269).
- A similarity match inside a COMM changes consensus state, so it must be deterministic. ChromaDB search is approximate and differs between nodes.
- So ChromaDB can only mirror records and give advisory answers, which replay reuses as recorded outputs.

### <a id="decision-53"></a>Decision 53: The tensor-logic fragment TL_V

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | Moved to P12 by [decision 65](#decision-65), after the F1r3lang readiness signal |
| Amends | none |
| Related | [Decision 52](#decision-52), [decision 37](#decision-37), [decision 29](#decision-29) |

**Statement.**

- TL-0: one tensor equation scores each record of one VectorDB collection. A selection projection (top-k, threshold or radius) picks the records of the COMM.
- TL-1: pure tensor programs run through `rho:lang:vector` (`eval`). They have no space effect.
- TL-2: a Boolean rule runs as a join within one space, or as a set-at-a-time program over an atomic snapshot of its relations.
- TL-3: embedding-space reasoning (superposition, embedded relations, similarity and a temperature) is built from TL-0 and TL-1.
- The inner collection picks the semiring of a rule: a set gives the step function, and a bag counts derivations.
- Excluded: learning and gradients, Tucker decomposition and GPU scaling, sampling, virtual indices, file tensors, and recursion inside one COMM.

**Reason.**

- A COMM must be atomic, bounded and deterministic. One non-recursive equation for each receive is all three.
- Each exclusion needs state between COMMs, randomness, input and output, or unbounded work, or it is a performance technique.
- A join rule is complete only under the F1r3lang guard rule of [decision 37](#decision-37), so TL-2 joins are complete at P12.

### <a id="decision-54"></a>Decision 54: The number model of tensor logic

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force for the exact decisions of P6. The functions that only tensor logic uses move to P12 ([decision 65](#decision-65)) |
| Amends | The wording of ledger item D-5 (exact mode) |
| Related | [I-9](#i-9), [decision 40](#decision-40) |

**Statement.**

- Every consensus decision of a VectorDB space uses exact rational arithmetic.
- Every supported number enters exactly. A float becomes its exact dyadic value, and NaN or an infinity fails with `NonFiniteValue`.
- A dot product of floats uses an exact long accumulator, and a cosine comparison uses exact squared forms.
- `exp`, `log`, `sqrt`, `tanh`, `cos`, `dist`, `sig` and `softmax` are correctly rounded at a declared precision (default 64 bits, from 8 to 256).
- A metered Ziv loop computes these values. A working width above $`4p+128`$ bits fails with `PrecisionExhausted`.
- Exact substitutes (`hardsig`, `relu`, `step` and others) stay available.
- Kernels are sequential slice kernels, with no ndarray ([I-9](#i-9)).

**Reason.**

- Exact arithmetic gives the same decision on every node.
- A correctly rounded value is deterministic by definition and monotone, and its implementation can change without a fork.
- The loop terminates, because these functions give irrational values at rational inputs other than the exact cases.

### <a id="decision-55"></a>Decision 55: The tensor-logic syntax

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | Superseded by [decision 62](#decision-62) on 2026-10-07 |
| Amends | none |
| Related | [Decision 18](#decision-18), [decision 21](#decision-21), [decision 24](#decision-24), [decision 17](#decision-17) |

**Statement.**

- A score query writes its equation in TEL, as the `score` param of the existing query form `~ (payload; params)`.
- `tensors` binds other names in an equation to values.
- Pure programs use the same language through `rho:lang:vector`, for example `vec!eval("B[i] maj= V[n, i]", {"V": vs})`.
- The Rholang grammar does not change, and no new marker tuple is needed.
- A literal equation is checked at normalization, with the offset of each error. A computed equation is checked at run time.
- At P12, TEL becomes an installed F1r3lang language with a typed form that lowers to the same syntax tree.

**Reason.**

- The approved query form keeps atomic and deterministic selection in the space agent.
- One language serves queries and programs. It follows the paper, and it contains einsum.
- An unchanged parser keeps decisions 23 and 24 and the dual-frontend corpus intact.
- The other options were index notation in the grammar, einsum signatures, Datalog strings, and capability methods only. The design report compares them on seven use cases.

### <a id="decision-56"></a>Decision 56: The VectorDB vocabulary

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force, amended by [decision 62](#decision-62): no `score` and no `tensors`, and by [decision 66](#decision-66): no `precision` in P6 |
| Amends | The query-param table of the [syntax contract](syntax-contract.md) |
| Related | [Decision 21](#decision-21), [decision 55](#decision-55) |

**Statement.**

- Query keys: `score`, `tensors`, `radius`, `scores`, `ids` and `precision`.
- Send key: `embedding`.
- Factory keys: `dimensions` (required, 1 to 4,096), `capacity` (required, 1 to 1,000,000), `precision` and `mirror`.
- Exclusive pairs: `metric` with `score`, and `threshold` with `radius`. They join the pair of `k` and `results`.
- `threshold` keeps its range from 0 to 1, except when the query has `score`. `threshold` also accepts fixed-point literals.

**Reason.** Each key serves one use case of the design, and each bound limits state or expression size, not a scan ([decision 40](#decision-40)).

### <a id="decision-57"></a>Decision 57: The recorded processes `embed` and `ann`

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force. Implemented in P6. The clause "both fail in native execution" is superseded by [decision 68](#decision-68) on 2026-10-08. Decisions [105](#decision-105), [113](#decision-113) and [114](#decision-114) amend its replies and its builds on 2026-10-27 |
| Amends | The op table of the namespace (two new ops) |
| Related | [Decision 52](#decision-52), [decision 46](#decision-46) |

**Statement.**

- `rho:vectordb:embed` uses the op `[0xE0, 0x24]` and the body reference 236. It replies `[true, vector, model]` or `[false, code, detail]`.
  *Changed by [decision 105](#decision-105): a failure reply is `[false, code, message]`, with a code and a fixed message of DR-114.*
- `rho:vectordb:ann` uses the op `[0xE0, 0x25]` and the body reference 237. It replies `[true, ids, distances, watermark]` or `[false, code, detail]`.
  *Changed by [decision 114](#decision-114) and [decision 105](#decision-105): the reply is `[true, ids, distances]`, with no watermark, and a failure reply uses a code of DR-114.*
- Both processes are in `non_deterministic_ops()`, so replay reuses their recorded outputs.
- Both exist in every build, and both fail in native execution.
  *Replaced by [decision 113](#decision-113): both exist only in a `chromadb` build. [Decision 68](#decision-68) superseded the native clause.*
- Every new reply has the reply channel first and the shape `[ok, ...]`, so `!?` and `try` apply.
- The marker range `0xD5` to `0xDF` is reserved for future syntax markers.

**Reason.**

- A recorded output gives replay the proposer's answer. A process that exists in every build lets every validator replay that answer.
  *[Decision 113](#decision-113) replaces the clause on every build, because the base registers its Chroma processes only with their feature.*
- `ann` returns ids, never payloads. Only the exact query param `ids=` can turn them into a decision, and the exact order still decides.

### <a id="decision-58"></a>Decision 58: The ChromaDB mirror is a hint index

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force. Implementation in P6. Decisions [98](#decision-98), [105](#decision-105) and [114](#decision-114) replace its publication, its failure code and its reconciler |
| Amends | none |
| Related | [Decision 52](#decision-52), [decision 45](#decision-45) |

**Statement.**

- The mirror of a VectorDB space is node-local and is never consensus state.
- The factory param `mirror="chroma"` turns it on. Temp and seq spaces cannot have a mirror.
- At the end of a successful deploy, the node publishes the writes of the deploy to the mirror. A failed deploy publishes nothing.
  *Replaced by [decision 98](#decision-98): a play publishes the writes of each commit at the commit, whatever the result of the deploy. Replay never publishes.*
- A peek re-store of Rule E writes nothing to the mirror.
- A reconciler reads the finalized state and repairs the mirror. It removes orphan records and adds missing ones.
  *Retired by [decision 114](#decision-114): nothing repairs the mirror, as in the oracle mode of File I/O.*
- When ChromaDB is unavailable, writes wait in a bounded buffer, and a deploy never waits. `ann` then replies `MirrorUnavailable`, and replay reuses that reply.
  *Changed by [decision 105](#decision-105): `ann` replies `EXT_FAILED` in place of `MirrorUnavailable`, and replay delivers that record. [Decision 114](#decision-114) drops a batch that finds the queue full.*

**Reason.** The native engine decides every match, so a stale mirror can only give weaker advice. It can never change consensus state.

### <a id="decision-59"></a>Decision 59: The test policy for live services

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force. Implementation in P6 |
| Amends | none |
| Related | [Decision 58](#decision-58) |

**Statement.**

- Sandbox tests use a fake ChromaDB backend with programmed faults, and a fake embedding model.
- A host-side live leg runs against a pinned ChromaDB image.
- When `RRS_LIVE_CHROMA=1` is set, an unreachable server fails the live leg. It never skips silently.

**Reason.** The verification sandbox has no network and no Docker. A silent skip would hide a broken integration, as the existing ChromaDB tests can.

### <a id="decision-60"></a>Decision 60: The VectorDB tie-break follows decision 41

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | Superseded by [decision 102](#decision-102) on 2026-10-27 |
| Amends | The VectorDB row of the discipline table ("Blake2b256(record), then full bytes") |
| Related | [Decision 41](#decision-41) |

**Statement.** Two VectorDB records with equal scores are ordered by the hash of their source produce, then by their full digest.

*Superseded by [decision 102](#decision-102) on 2026-10-27: play picks at random among records with equal scores, and replay follows the recorded pick.*

**Reason.** Bag and set spaces already use this order ([decision 41](#decision-41)), so one order serves every unordered discipline.

### <a id="decision-61"></a>Decision 61: Footprint exceptions for the ChromaDB mirror

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force. Implementation in P6. [Decision 114](#decision-114) retires its reconciler spawn, and [decision 109](#decision-109) amends the environment of the nodes. [Decision 141](#decision-141) removes the commented spawn. On `ca-canary`, `docker/shard.yml` stays as on `ca-canary`, and the Reified scripts pin the image ([decision 162](#decision-162)) |
| Amends | The plan statement "node: no change expected" |
| Related | [Decision 58](#decision-58) |

**Statement.**

- `node/src/rust/runtime/setup.rs` gains one task spawn for the mirror reconciler.
  *Retired by [decision 114](#decision-114): nothing repairs the mirror, so the spawn stays as a comment with a restore note.*
- `docker/shard.yml` pins the ChromaDB image by digest and passes its environment to the nodes.
  *Amended by [decision 109](#decision-109): the read-only node keeps no mirror database, because an observer installs the unavailable services.*

**Reason.** The reconciler runs on finalized blocks, and the node starts the existing tasks of that kind. A pinned image makes the live leg reproducible.

**Findings for other owners.** The design found ten defects in the existing `rho:chroma:*` integration (C-1 to C-10 of the design report).
The campaign records them as findings for their owner.

### <a id="decision-62"></a>Decision 62: Tensor-logic equations are FLT terms of a TensorLogic GSLT

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force. Implementation at P12, after the F1r3lang readiness signal |
| Amends | [Decision 55](#decision-55), the keys `score` and `tensors` of [decision 56](#decision-56), and the syntax choice of [decision 52](#decision-52) |
| Related | [Decision 17](#decision-17), [decision 18](#decision-18), decisions 63 to 65 |

**Statement.**

- A tensor-logic equation is a foreign-language term (FLT) of a TensorLogic GSLT of F1r3lang.
- P6 has no string syntax for equations: no `score` or `tensors` string params, and no string `eval` of `rho:lang:vector`.
- The GSLT gives the syntax and the typing. An allow-listed host capability evaluates the reflected term natively ([decision 17](#decision-17)).
- The FLT surface `tl:Category` lands at P12, after the readiness signal SIG-F, and it lowers to one frontend-neutral syntax tree.

**User's words.**

- "For the tensor logic syntax, wouldn't it be cleaner to go with a foreign language terms of a TensorLogic GSLT from F1r3lang? Would that be feasible or infeasible? The string expression syntax is going to be problematic."
- The user chose "FLT only, gated on SIG-F (Recommended)".

**Reason.**

- A string syntax needs its own lexer, its own error offsets and its own escapes, and P12 would then have to migrate it.
- The FLT lexer modes, the language installation and the reflection ABI exist only in F1r3lang. In the repository `mettail-rust`, they are lines 647 to 669 of `languages/src/rholang.rs` and the file `rholang-codegen/src/rho_net_lower.rs`. So the FLT form waits for the F1r3lang merge.
- The installed-theory intrinsics of F1r3lang have no rational or tensor arithmetic, so evaluation stays native.
- Rejected alternatives: an interim FLT bridge in the tree-sitter grammar, the string syntax of decision 55, and the F1r3lang merge first.

### <a id="decision-63"></a>Decision 63: The TensorLogic GSLT has an index-notation core and familiar sugar

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force. Implementation at P12 |
| Amends | none |
| Related | [Decision 62](#decision-62), [decision 64](#decision-64) |

**Statement.**

- The core is the index notation of the paper, a superset of einsum. Named indices are the arguments of a relation, so a product is a join and a sum is a projection.
- A specified numpy-like subset is sugar:
  - `@`, and elementwise arithmetic with the broadcasting rules of numpy
  - `.T`, `transpose(axes)`, `sum` and `max` with `axis=`, and `einsum`
  - `exp`, `sigmoid`, `relu` and `softmax(axis=)`
  - slices with constant bounds
- The GSLT defines each sugar form as a derived constructor with a rewrite into the core. Rocq proves that each rewrite keeps the denotation, so equal computations normalize to one core term.
- The documented differences from numpy are exact arithmetic, transcendental functions at a declared precision, no in-place change, and no shape that depends on data.

**User's words.**

- "Would it be good to support a numpy-like syntax for the TensorLogic GSLT?"
- The user chose "Index core + numpy sugar (Recommended)".

**Reason.**

- The index notation keeps the logic reading of an equation, and the sugar makes common programs familiar.
- One normal form keeps the reflected `Par` and the content identity of a theory canonical.
- Static shapes keep the static demand bound and the metering of [decision 40](#decision-40).

### <a id="decision-64"></a>Decision 64: The TensorLogic surface is paper-first, functional and Rholang-flavored

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force. Implementation at P12. The full grammar needs the approval of the user before code |
| Amends | The sugar of [decision 63](#decision-63) (refined) |
| Related | [Decision 62](#decision-62), [decision 65](#decision-65) |

**Statement.**

- The core follows section 3.1 of the paper:
  - equations such as `Y[i] = step(W[i] X[i])`, with joins by juxtaposition
  - the projections `max=` and `avg=`, element lists, slices and index arithmetic
  - the normalized index `p'.`, the Datalog forms, and the query `Y?`
- Primes are ASCII single quotes (`n'`, `M''`). The Unicode primes in user names normalize to them.
- `let` defines pure, non-recursive functions that the GSLT inlines. Recursion stays in equations over indices.
- `|` is the parallel composition of Rholang: `E1 | E2` means that both equations hold, and equations with one left side accumulate, as the paper states.
- Built-in operators, symbols, functions and methods are pure ASCII. User functions and operators may have Unicode names under UAX #31 and NFC, with the confusable checks of UTS #39.

**Correction (verified on 2026-10-07).** A construction hole of F1r3lang must be bound by an enclosing FLT pattern: lines 4720 to 4745 of `rholang-runtime/src/rholang_ast.rs` in the repository `mettail-rust`.
So tensor data reaches a term through the space: the agent binds reserved names, and user weights come from a named-tensor map param.

**User's words.**

- "For built-in operators, symbols, and methods we should use pure ASCII, but we should allow users to define unicode symbols and such for custom functions and things."
- "maybe something more functionally inspired and more aligned with Rholang and TensorLogic than numpy, but still with familiar syntax?"
- "I don't mean backticks, I mean single quotes for prime like you suggested"
- The user chose "Record it (Recommended)".

**Reason.** The paper is the authority for the semantics, and a functional, Rholang-flavored surface fits the host language. Pure functions and static shapes keep evaluation bounded.

### <a id="decision-65"></a>Decision 65: The TensorLogic language waits for F1r3lang and does not block VectorDB

| Field | Value |
|---|---|
| Date | 2026-10-07 |
| Status | In force |
| Amends | The P6 scope of [decision 52](#decision-52) and [decision 53](#decision-53) |
| Related | [Decision 62](#decision-62), [decision 17](#decision-17) |

**Statement.**

- The TensorLogic GSLT, its FLT surface, and the parts that serve only the language move to P12. P12 starts after the readiness signal SIG-F, with the OSLF-related work.
- These parts are the TL evaluator, its frontend-neutral syntax tree, `TensorLogic.v`, `TensorGSLT.v`, and the TL legs of Sage and Z3.
- P6 is the VectorDB space and the ChromaDB integration:
  - the built-in metrics with `k`, `threshold` and `radius`, and exact arithmetic
  - the vocabulary without the TL keys
  - `embed` and `ann`, the mirror, and the test policy
- The tracker moves the TL leaves of decision 52 to P12 before any P6 code.

**User's words.**

- "Also, the TensorLogic syntax will need to wait for the F1r3lang merge into this branch just like the OSLF-related Reified RSpace"
- "It should not block the VectorDB Reified RSpace work"

**Reason.**

- Code with no syntax to reach it would be dead until P12.
- The FIPS VectorDB requirement needs no tensor logic (`Reifying RSpaces.md:255-257`). The FIPS tensor-logic item is exploratory (`:259`), and the GSLT with FLT integration delivers it at P12.
- A query param is a `Par` ([decision 21](#decision-21)), and an FLT term reflects to a `Par`. So the P12 key for an equation is an additive change.

## User decisions 66 to 71

Decisions 66 to 71 come from phase P6 after the design refresh of decision 65.
The design record of decision 66 is design v3 (`.reified-rspaces-work/p6/design-v3.md`), with its arbitration.
Decisions 67 to 71 come from the implementation steps of P6.
Their main terms are these:

- **List mode** is the mode of a receive with the query param `k` or `results = "all"`. Its one bind binds the list of the first eligible records.
- **LIST-CASCADE** is the step that checks the parked list waiters again after a record leaves a collection, and fires the first one that can fire.
- The **mirror** of a VectorDB space is a copy of its records in ChromaDB. It is local to one node and never enters a state root.
- A **recorded process** is a system process whose reply the dispatcher records on the produce event of the reply, so replay produces the recorded reply.

### <a id="decision-66"></a>Decision 66: The answers of the P6 design refresh

| Field | Value |
|---|---|
| Date | 2026-10-08 |
| Status | In force. The native-execution answer is superseded by decision 68 on 2026-10-08. The reconciler sentence is corrected by decision 70 on 2026-10-08. [Decision 98](#decision-98) replaces the answer M1, and [decision 114](#decision-114) retires the reconciler answer, on 2026-10-27. |
| Amends | [Decision 56](#decision-56) (`precision` leaves P6), [decision 58](#decision-58) (the publication point) |
| Related | [Decision 37](#decision-37), [decision 45](#decision-45), [decision 49](#decision-49), [decision 50](#decision-50), [decision 57](#decision-57) |

**Statement.**

- **List mode parks and cascades (LM-b).**
  - A receive in list mode that does not fire parks on `[D]`, with its query in the policy slot of its envelope.
  - A later send that the list of the waiter takes fires the waiter over `[D]`, with the incoming datum.
  - When the waiter does not peek, the other non-persistent members of the list leave through `K_retire` COMMs in the same transaction.
  - After each removal, LIST-CASCADE checks the parked list waiters again, in the driver and in the join engine. It counts its fires with the fire count of [decision 49](#decision-49), and settle jobs carry the rest at the round cap.
- **The payload is the vector by default.**
  - A send without `embedding=` whose payload is one numeric vector uses that vector as its embedding.
  - A numeric list of the wrong length fails with `DimensionMismatch`.
  - Any other payload has no embedding, so no query with a vector selects it. `embedding=` overrides the payload.
- **`precision` leaves P6.** Delivered values are `f64` values, the rounding to nearest of the exact value. `precision` returns with tensor logic in P12.
- **`threshold` keeps its range.** The range is $`[0, 1]`$ for every similarity metric, `dot` included.
- **M1: the mirror journal settles with the final result.**
  - A deploy publishes its mirror journal only when its final evaluation result has no errors.
  - The two settle points are the result of `interpreter.rs`, after the host-work check, and the native path of `rho_runtime.rs`.
  - The `p6` footprint policy records these hot-file lines.
  - *Replaced by [decision 98](#decision-98): a play publishes the net writes of each commit at the commit. So the journal and its two settle points are retired.*
- **The reconciler repairs the journaled channels.**
  - The reconciler repairs the channels that the journal of the node touched. The collection metadata keeps them.
  - It repairs them to the view of the last finalized block.
  - After an LFS bootstrap, the mirror lacks the records that are older than the bootstrap, until they change again.
  - *Retired by [decision 114](#decision-114): nothing repairs the mirror. After an LFS bootstrap, the mirror holds no record of the imported state.*
- **`embed` and `ann` in native execution.** This answer kept the native ban of [decision 57](#decision-57), with a finding for the cost-accounting owner. [Decision 68](#decision-68) supersedes it.

**User's words.**

- "LM-b: park + cascade (Recommended)"
- "Payload is the vector (Recommended)"
- "Drop from P6 (Recommended)"
- "M1: final result (Recommended)"
- "Journaled channels (Recommended)"
- "Keep + file finding (Recommended)"

**Reason.**

- The rules LM-a and LM-c leave a waiter without a guard that could fire, and no step fires it. The counterexamples CE-1 and CE-2 of the arbitration show this.
- The rule LM-d never parks: a list receive with no list fails with a typed error, and list mode rejects `<=`. That rule changes the approved semantics of a receive.
- The FIPS sends a vector to the space, and a `for` consumes one vector (`Reifying RSpaces.md:255-257`). The design ledger desugars the default embedding as the payload.
- Without tensor logic, no value of the P6 vocabulary needs a declared precision.
- M1 makes the rule of [decision 58](#decision-58) hold as written: a failed deploy publishes nothing.
- The node knows the channels that its own journal touched, so a pass reads only those channels.

### <a id="decision-67"></a>Decision 67: The checks of an `ann` call run in play and in replay

| Field | Value |
|---|---|
| Date | 2026-10-08 |
| Status | Superseded by [decision 104](#decision-104) on 2026-10-27 |
| Amends | Design v3 section 4.9 ("replay returns the recorded output first") and arbitration amendment A8 with its note G9 |
| Related | [Decision 57](#decision-57), [decision 69](#decision-69) |

**Statement.**

- Play and replay both make the checks of an `ann` call against consensus state, in this order:
  1. The space is a native VectorDB space (`NotAVectorDbSpace`), with a mirror (`MirrorDisabled`).
  2. The query is a text, or a numeric vector of the dimensions of the space whose elements are finite as `f32` values (`DimensionMismatch`, `BadArgument`).
  3. The options are a map of the one key `k`, an `Int` in $`[1, \mathit{capacity}]`$ (`InvalidOption`).
- The config read and the decode of a numeric query reserve host work on the budget of the deploy, in both modes.
- Only the answers of the services are recorded: the embedding of a text query, the neighbours, and the watermark. Replay never asks a service.
- `embed` reads no consensus state, so it has no such checks.
- In native execution, each check is a journaled native operation. A native replay that skips a check fails its certification with an incomplete journal. The native replay tests of the suite therefore cover this rule ([decision 69](#decision-69)).

*Superseded by [decision 104](#decision-104) on 2026-10-27: play makes the checks of the call. Replay delivers the record with no check of the call, as the base driver does (DR-114). The reason of this decision, equal host work, lapsed with DR-131 ([decision 89](#decision-89)).*

**User's words.** "Checks in both modes (Recommended)"

**Reason.** Play read the config through a read-only space job, which reserves host work. Replay returned the recorded output first. So one call made play reserve 1,815,346 VerificationBytes, 11,909 VerificationOperations and 59,288 SearchStateBytes more than replay. That gap is a divergence of play and replay as soon as a deploy carries a budget.

### <a id="decision-68"></a>Decision 68: `embed` and `ann` leave the native ban

| Field | Value |
|---|---|
| Date | 2026-10-08 |
| Status | In force. [Decision 89](#decision-89) does its last clause. |
| Amends | [Decision 57](#decision-57) (the clause "both fail in native execution"), the native answer of [decision 66](#decision-66) |
| Related | [Decision 69](#decision-69) |

**Statement.**

- The body references 236 (`embed`) and 237 (`ann`) stay in `non_deterministic_ops()` and leave the `forbidden` list of `to_dispatch_table`.
- Both processes run in native execution as recorded processes. The hot-file edit of `interpreter/system_processes.rs` is two lines.
- The cost-accounting owner removes the whole `forbidden` list.
- When the record-and-replay mechanism for external services reaches this branch, both processes move to it. The campaign does not implement that mechanism.
  *Done by [decision 89](#decision-89): DR-114 reached the branch with the merge of `4c58a925f`, and both processes moved to it.*

**User's words.**

- "I am having the responsible agent remove the forbidden list altogether, it was added by the implementing agent to cut corners and will cause some real problems"
- "remove embed and ann from it as the list will be going away"
- "External service calls will use a record-and-replay mechanism akin to the File I/O FIPS as their replay mechanism, that is being implemented by the responsible agent now."

**Reason.** Native replay already reproduces a recorded reply. A ban would make the VectorDB backend unusable in the execution model that the campaign targets.

### <a id="decision-69"></a>Decision 69: Only the latest execution model

| Field | Value |
|---|---|
| Date | 2026-10-08 |
| Status | In force. On `ca-canary`, spaces run in play and in rigged replay ([decision 156](#decision-156)) |
| Amends | [Decision 45](#decision-45) (Option P becomes transitional), and the test parts of [decision 47](#decision-47), [decision 67](#decision-67) and [decision 68](#decision-68) that name legacy execution |
| Related | Follow-up `rrs-fu-retire-legacy-model` (pgmcp 10934) |

**Statement.**

- All new and changed P6 code, tests and documents target only native funded execution (protocol v6), with native play and native replay certification.
- The legacy-only parts of the campaign stay until the merge of the latest feature/cost-accounted-rho removes the legacy model from this tree. These parts are Option P of [decision 45](#decision-45), `LegacyCharges.v` and the legacy-mode suites. That merge removes them.

**User's words.**

- "I'm not a fan of supporting both a legacy and nouveau model of execution, the latest changes to feature/cost-accounted-rho enforce just the latest model"
- "Latest model from now (Recommended)"

**Reason.** Two execution models double the tests and the proofs of each behavior, and the platform retires the legacy model.

### <a id="decision-70"></a>Decision 70: Reified RSpaces only

| Field | Value |
|---|---|
| Date | 2026-10-08 |
| Status | In force. [Decision 114](#decision-114) retires the reconciler of its example |
| Amends | The reconciler sentence of [decision 66](#decision-66), the N4 leaf of the tracker |
| Related | [Decision 12](#decision-12), [decision 18](#decision-18) |

**Statement.**

- No design plans a Casper change that is not directly Reified work.
- The campaign opens no question of finality, fork choice or the block lifecycle.
- It uses Casper state only through read-only interfaces where an approved design needs it. For example, the reconciler reads the finalized state through `RuntimeManager`.
  *Changed by [decision 114](#decision-114): the reconciler is retired, so this example no longer applies.*
- The campaign does not hunt, analyze, file or fix latent defects of other owners, unless they block the Reified work. The findings that it filed before stay as records.

**User's words.**

- "This does not seem directly related to Reified RSpaces, it is a Casper decision. I have emphasized before and I will do so again, stay in your own lane!"
- "This is not a Casper refinement campaign, this is a Reified RSpaces campaign"
- "This is also not a general purpose bug hunting safari"

**Reason.** The scope of the campaign is the Reifying RSpaces FIPS. Other owners maintain Casper and the other subsystems.

### <a id="decision-71"></a>Decision 71: `capacity` is a soft bound under merges

| Field | Value |
|---|---|
| Date | 2026-10-08 |
| Status | In force |
| Amends | none |
| Related | [M-1](#m-1), [decision 40](#decision-40) |

**Statement.**

- A VectorDB collection has no counter, and a store checks `capacity` against the view of its own transaction.
- A merge of concurrent branches can exceed `capacity` by at most the stores of the merged branches.
- On such a merged state, every store fails with `CapacityExceeded` until removals bring the count below `capacity`.
- Consensus stays deterministic, and the work of each scan stays metered ([decision 40](#decision-40)).

**User's words.** "Soft bound, documented (Recommended)"

**Reason.**

- In native execution, with `capacity = 2` and one stored record, two concurrent branches that each add a record merge with no conflict. The merged collection holds 3 records.
- An exact bound needs a counter bump on each store, and then all VectorDB writes into one collection serialize across branches. The plan keeps full merge concurrency for bag, set and VectorDB spaces.

## User decisions 72 to 84

### <a id="decision-72"></a>Decision 72: The P7 design process

| Field | Value |
|---|---|
| Date | 2026-10-09 |
| Status | In force |
| Amends | none |
| Related | [Decision 47](#decision-47), [decision 65](#decision-65) |

**Statement.**

- The main session drafts the P7 design against the current code, as for decisions 47 and 65.
- One fresh read-only Plan agent arbitrates the draft.
- The main session verifies the findings in code and presents the result to the user before any P7 code.

**User's words.** "Me + review agent (Recommended)"

**Reason.** P7 changes consensus-visible behavior (deploy-scoped spaces, Seq rules, theory admission), so an independent arbitration precedes the code.

### <a id="decision-73"></a>Decision 73: P7 design v2, Seq claims per channel, HashSet on units

| Field | Value |
|---|---|
| Date | 2026-10-09 |
| Status | In force. Implemented in P7 steps 2 (the Seq claims) and 3 (the HashSet store). [Decision 91](#decision-91) amends the basis of its Seq claims, and [decision 90](#decision-90) retires its clause on legacy execution |
| Amends | The plan sentence "the atomic Seq guard enforces exclusive use" (exclusive use holds for each channel) |
| Related | [I-4](#i-4), [decision 39](#decision-39) (F1, F17), [decision 47](#decision-47), [decision 69](#decision-69) |

**Statement.**

- The user approves P7 design v2, which applies the 26 amendments of the arbitration.
- Each channel of a seq space has its own causal-lineage claim. A use of a channel must descend from the previous use of that channel, else the deploy aborts with `SeqConcurrent`.
  *Amended by [decision 91](#decision-91): the causal history of the use decides the descent. A use descends from the previous use when that use is in its history (`SeqHistory`).*
- Operations that touch no channel of the space (`gensym`, `config`, `qualifier`, allocations) and internal jobs (re-issues, settle jobs) are not checked.
- The seq qualifier, and so every HashSet family, runs only in native execution. Legacy execution keeps `QualifierUnavailable` for it.
  *Amended by [decision 90](#decision-90) (C6, step D): spaces run only in native execution, so a factory call outside it fails with `RuntimeUnavailable` before every gate. Gate 3 reads no execution model, and `QualifierUnavailable` is retired.*
- The HashSet store is the default space restricted to empty messages. A send with data aborts with `PayloadNotEmpty`, and a receive with a binder aborts with `PatternNotEmpty`.

**User's words.**

- The design: "Approve v2 (Recommended)".
- The Seq rule, after the request "Elaborate on each of these options, what they imply, their pros and cons, their consistency with the FIPS, and their consistency with the existing behavior of the default bag-based RSpace. Then ask this question again.": "Per-channel claim (Recommended)".
- The HashSet store, after the request "Elaborate on the context and background of the question. Most likely, we should model this behavior after the existing behavior of the default bag-based RSpace. Ask the question again after giving me enough information to make an educated decision.": "Bag semantics on units (Recommended)".

**Reason.**

- The FIPS restricts each seq channel ("you cannot use it in a concurrent process"), and the channels of the default space are independent.
- Legacy host operations bypass the scheduler, so a causal-lineage claim is deterministic only in native execution.
  *Amended by [decision 91](#decision-91): DR-132 of the base removes the scheduler and its participant paths. A causal history depends only on the program and its recorded matches, so the claim is deterministic under racing evaluation.*
- An empty pattern already matches exactly an empty message in the default space, so the HashSet store needs no change to matching.

**Implementation.** P7 step 3 records the two codes of HS-8 exactly as design v3 states them ([specification 2.7](specification.md#27-hashset)):

- `PayloadNotEmpty`: a send with any value to a HashSet collection, `x!(Nil)` included (HS-2).
- `PatternNotEmpty`: a bind on a HashSet collection with a pattern, a binder or a remainder (HS-3). A wildcard or a literal pattern is a pattern too, because the FIPS allows only the empty pattern.

Both checks run before any staging, in the driver and in the join engine.

### <a id="decision-74"></a>Decision 74: The config persists the theory identity as compact bytes

| Field | Value |
|---|---|
| Date | 2026-10-09 |
| Status | In force. Implemented in P7 step 4 |
| Amends | TH-2 of P7 design v3 ("The config slot `"theory"` holds `Nil` or this map") |
| Related | [Decision 9](#decision-9) (item 1), [decision 40](#decision-40), [decision 47](#decision-47), [I-17](#i-17), [theory identity](glossary.md#theory-identity) |

**Statement.**

- The config slot `"theory"` holds `Nil` or one `GByteArray` with the canonical bytes of the identity of the theory.
- The bytes hold the eight fields of the identity in their order of declaration. A number is big endian, and a string or an arg comes after its length as a `u32`.
- The decoder accepts exactly the image of the encoder. A decoded identity encodes to its input bytes.
- The `config` reply of a handle expands the bytes to the identity map of TH-2, so a program sees the same map as before.
- The identity stays content only, in the one config record, with no new record kind.

**User's words.** "Compact bytes (Recommended)".

**Reason.**

- Every space operation reads the config through the strict metered decoder.
- The clone-backing cost model charges about 600 `VerificationBytes` for each bincode byte of that read.
- The TH-2 map has eight string keys and a nested limits map, which is about 22 `Par` nodes. One config read of a space with a builtin theory cost 2,495,724 `VerificationBytes` instead of 927,045: 169 % more on every operation.
- With that cost, many family programs with `free Nat()` exceeded the v6 replay limit of $`2^{28}`$ `VerificationBytes`.
- A slot of one `Par` costs about 47,600 `VerificationBytes` more for each read, which is 5 %.

**Evidence.** `theory_config_slot_is_one_compact_par` pins the slot form and bounds the cost of the read to a tenth more. `identity_bytes_roundtrip` (`TheoryAdmission.v`) proves the codec, and `prop_theory_identity_bytes_roundtrip` tests it.

### <a id="decision-75"></a>Decision 75: One pgmcp freeze at P11

| Field | Value |
|---|---|
| Date | 2026-10-09 |
| Status | Superseded by [decision 137](#decision-137) on 2026-11-10 |
| Amends | [Decision 35](#decision-35) (the shared freeze of P1 and P4), and the per-leaf verification of the plan's execution protocol |
| Related | [Decision 13](#decision-13), [decision 48](#decision-48), [verification.md](verification.md) |

**Statement.**

- No recipe registration, VPI-1 relay, AAI-1 amendment or verification run happens before phase P11.
- The campaign continues with P8 at once.
- At P11 one freeze registers the recipes and shows the user the exact recipe command list (VPI-1).
- The same freeze amends the acceptance criteria (AAI-1) and runs the verifier for every active leaf, together with the final gates.
- Until then, each phase records its evidence in pgmcp progress notes and in the dossier.

*Superseded by [decision 137](#decision-137): no freeze registers the recipes, and pgmcp runs no leaf. The final gate set runs on a development host, and the leaves close at claimed_done.*

**User's words.** "One freeze at P11 (Recommended)", after P7 step 6.

**Reason.**

- The recipes pin exact test names and pass counts.
- P8 to P10 add tests and change those counts, so an earlier freeze needs new amendments after each phase.
- Decision 35 moved the verification of P1 to a later freeze for the same reason.

### <a id="decision-76"></a>Decision 76: The P8 design process

| Field | Value |
|---|---|
| Date | 2026-10-09 |
| Status | In force |
| Related | [Decision 47](#decision-47), [decision 65](#decision-65), [decision 72](#decision-72), [I-15](#i-15), [I-16](#i-16), [decision 32](#decision-32) |

**Statement.**

- The main session drafts the design of P8 against the current code.
- P8 covers the spaces that user agents implement. Its parts are the translation of `new`, of a send and of a receive into calls of the agent, and agent-tagged names.
- Its other parts are `OP_MATCHER`, the body capability, `OP_SINK`, the reference agent and the conformance kit.
- The design also settles the open P8 item of decision 32: the URN binding of `MATCHER_OP` and `SINK_OP`.
- One fresh read-only Plan agent arbitrates the draft.
- The main session verifies its findings in code and presents the result to the user before any P8 code.

**User's words.** "Me + review agent (Recommended)".

**Reason.** The same process produced the approved designs of decision 47, P6 and P7.

### <a id="decision-77"></a>Decision 77: P8 design v2, the URNs of the internal ops, and the space-view clause

| Field | Value |
|---|---|
| Date | 2026-10-10 |
| Status | In force |
| Amends | [Decision 32](#decision-32) (its open P8 item), the plan sentence that the internal ops are "installed but never bound to a URN", and divergence 5 of the [design ledger](design-record/2026-08-15-design-ledger.md) |
| Related | [Decision 76](#decision-76), [I-15](#i-15), [I-16](#i-16), [glossary: internal operation](glossary.md#internal-operation) |

**Statement.**

- The P8 design v2 is approved: design v1 with the 16 amendments of the review and one change of the main session.
- `MATCHER_OP` and `SINK_OP` are bound to the URNs `rho:reified:internal:matcherOp` and `rho:reified:internal:sinkOp`, as `HANDLE_OP` is.
- The FIPS clause on "modified" and "unmodified" spaces is the scoping of a typing context.
- `new x : s` adds the channel `x` to `s`, typed by the theory of `s`, and the theory stays immutable.
- `getSpaceAgent` of a user agent replies `NotANativeSpace`, and a native handle accepts only the matchers that a translation built.

**User's words.**

- On the design: "So long as this aligns completely with the FIPS then it is okay with me".
- On the URNs: "You can go with your recommendations, but I don't remember these being mentioned in the FIPS. Where did they come from?"
- On the clause: "Reading 1 (Recommended)", after the user explained that the FIPS example concerns GSLT typing in F1r3lang.
- On the narrower points: "Keep and document (Recommended)".

**Reason.**

- The FIPS defines what a matcher does and that a method call has a return channel. It does not define how the node builds them.
- The semantics design pass of the plan (2026-10-04) introduced the two ops. A synthesized `match` would be unmetered, and `rho:io:devNull` takes one argument only.
- A node binds every installed definition to a URN. The ops reject every forged call, so a URN grants no capability.
- F1r3lang theories are immutable, and a change gives a new handle. A name from `new` is unforgeable and lexically scoped, so the reference semantics of a space gives the behavior of the typing reading.
- F1r3lang's theorem-channel kernel does not let a caller supply capture values. So a native space runs only the matchers whose pattern it can check.

### <a id="decision-78"></a>Decision 78: One native replay test runs at the v6 host-work limits

| Field | Value |
|---|---|
| Date | 2026-10-10 |
| Status | Retired by [decision 89](#decision-89). It was implemented in P8 step 1 |
| Amends | [Decision 47](#decision-47) (its sentence "That accessor is the only exception to M-3"), [M-3](#m-3), and item 21 of the consensus-preservation checklist, for one test edit |
| Related | [Decision 77](#decision-77), [I-12](#i-12), [host work](glossary.md#host-work) |

**Statement.**

- The accounting test `native_replay_authority_charge_is_schedule_independent` runs its native replay at the v6 host-work limits (`offered_funded_v6_host_work_limits`).
- The old budget of 100,000,000 units in each dimension stays in the test file as a comment.
- This edit and the accessor of decision 47 are the only changes to the accounting module. Production code does not change.

**User's words.** "v6 limits in the test (Recommended)".

**Reason.**

- Native replay installs every system process on the host-work budget of the deploy, so each install reserves host work.
- At P7, the replay of this test used 99,944,586 VerificationBytes of its budget of 100,000,000.
- The `MATCHER_OP` and `SINK_OP` installs of decision 77 reserve 515,355 VerificationBytes together. They crossed that limit, and the replay failed with `HostWorkRejected`. Either install alone crossed it.
- The installs of P4 to P7 had used the headroom. The cost-accounting branch has the same test and the same budget, without the Reified installs.
- The test checks that replay charges do not depend on the schedule. The v6 limits are the limits of certification in production, so the test keeps its purpose.

**Rejected alternatives.**

- Remove the two installs. This changes design v2 and decision 77, adds events to each agent call, and leaves only 55,414 units of headroom.
- Let the cost-accounting owner change the test. The step 1 commit then waits for a merge.

**Evidence.** With the edit, the test passes, so no v6 dimension binds.
A temporary print measured the VerificationBytes of the replay before its evaluation: 52,547,059 without the two installs and 53,062,414 with them.
The evaluation adds 47,397,527 in both cases.
The two installs take about 0.19 % of the v6 limit of 268,435,456 VerificationBytes.
The footprint policy `p8` approves the edit, and checklist items 11 and 21 name it from the milestone `p8`.

### <a id="decision-79"></a>Decision 79: The conformance kit keeps the v6 host-work limits

| Field | Value |
|---|---|
| Date | 2026-10-10 |
| Status | Retired by [decision 89](#decision-89). It was implemented in P8 step 5 |
| Amends | None |
| Related | [Decision 77](#decision-77), [Decision 78](#decision-78), [host work](glossary.md#host-work), [conformance kit](glossary.md#conformance-kit) |

**Statement.**

- Every deploy of the conformance kit plays natively and certifies by native replay at the v6 host-work limits.
- The persistent case of the kit drains one stored message at the consume, and then fires on one later send in each deploy.
- Chapter 21 states the structural cost of an agent space, and not the replay costs of this tree.

**User's words.** "Keep the limits for now, I am repairing the replay costs but it isn't complete yet".

**Reason.**

- Native replay charges much more host work than native play for programs with stored contracts.
- One call of a small stored contract costs 1.0 M VerificationBytes in play and 62.6 M in replay. The limit is 268.4 M.
- Play charges nothing for the size of a stored continuation. Replay charges a first load and an amount for each call that grow with it.
- The reference agent makes few calls for each operation, so every step of the kit certifies at the v6 limits.
- One case does not: a persistent consume that drains two stored messages in one deploy needs 282.1 M in replay, and 20.7 M in play.

**Rejected alternatives.**

- Certify the reference agent at a larger test budget. Production certifies at the v6 limits, so the kit would pass at a budget that production does not have.
- Merge the newer commits of the cost-accounting branch first. Their effect on these costs is not known, and the merge is a large step before P8 completes.

**Evidence.** The measurement is a progress note of the finding M-47-1 (pgmcp 10816).

### <a id="decision-80"></a>Decision 80: The P9 design process

| Field | Value |
|---|---|
| Date | 2026-10-11 |
| Status | In force |
| Related | [Decision 47](#decision-47), [decision 65](#decision-65), [decision 72](#decision-72), [decision 76](#decision-76), [M-5](#m-5) |

**Statement.**

- The main session drafts the design of P9 against the current code.
- P9 is the consensus integration: the replay and the merge of spaces across blocks, and the event coverage of space writes.
- P9 also adds the suites N1, N2, N4, N7 and N9.
- Its other parts are the export and the import of space state, and the ledger of the legacy tests.
- One fresh read-only Plan agent arbitrates the draft.
- The main session verifies its findings in code and presents the result to the user before any P9 code.

**User's words.** "Me + review agent (Recommended)".

**Reason.** The same process produced the approved designs of decision 47, P6, P7 and P8.

### <a id="decision-81"></a>Decision 81: Backport the DR-119 fix of bug 11004

| Field | Value |
|---|---|
| Date | 2026-10-11 |
| Status | Reverted by [decision 84](#decision-84) (2026-10-12). It was implemented in P9 step 0, and [decision 82](#decision-82) amended its effect on N4 |
| Amends | [Decision 18](#decision-18): one approved exception to "no `casper/src` change" |
| Related | [Decision 70](#decision-70), [decision 80](#decision-80), [M-1](#m-1) |

**Statement.**

- The branch carries the fix of bug 11004 from feature/cost-accounted-rho, commit `7ab849b56` (DR-119 of that branch).
- `SystemVault.rho` takes one creation lock for each bucket of a cursor scope, and an existing cost cursor takes no lock.
- Settlements on different cursor scopes then compose in a merge. Before the fix, every two paid offered settlements conflicted on one global lock.
- The files of that commit that this tree holds unchanged since the base `4d67b5ccc` are ported byte for byte.
- These files are `SystemVault.rho`, the policy snapshot and settlement tests, a design note, the Rocq module `CostCursorBuckets.v` and the TLA models of the cost cursors.
- The drifted files are adapted: `_CoqProject`, `PROOF_ARTIFACTS.md`, the three gate scripts, the scale claims, the conformance matrix and the decision records.
- The commit's changes to two `batch2` specs and to the offered API tests are not ported. They depend on test code that this tree does not hold.
- The footprint policy `p9`, the completeness phase `p9` and item 8 of the consensus checklist allow exactly these changes.

**User's words.** "Can you backport the fixes to Bug 11004 from feature/cost-accounted-rho?", and then "Backport DR-119 (Recommended)".

*Correction ([decision 84](#decision-84), 2026-10-12).* The backport was the main session's recommendation, and the user asked only whether a backport was possible.
The recommendation did not state that `SystemVault.rho` is a genesis contract (`standard_deploys.rs:212`), so the backport changed the genesis state of new networks.
The user: "I did not ask you to change Genesis, you asked me to change genesis."

**Reason.**

- Without the fix, two sibling blocks with paid offered deploys always conflict in the vault, whatever their spaces do.
- The N4 suite of P9 can then test the merge of two sibling blocks with spaces at the Casper level, with different payers.
- That is the only Casper-level check of [M-1](#m-1). The ported files are identical to the branch, so the next merge of that branch keeps them.
  *Amended by [decision 82](#decision-82) (2026-10-11): two payers cannot share the records of one space, so N4 tests two payers that each use their own spaces. N4 has no Casper-level check of M-1.*

**Rejected alternatives.**

- Keep N4 without the fix. The merge rows of spaces would stay only in the runtime rig.
- Merge all of feature/cost-accounted-rho first. That merge holds 541 commits, among them replay-cost work that its owner calls not complete.

**Evidence.** The policy snapshot and settlement tests, the cost-accounting Rocq and TLA legs of the new artifacts, the full `casper` suite and I-14 (verification.md, section 34).

### <a id="decision-82"></a>Decision 82: N4 fits three facts of Casper

| Field | Value |
|---|---|
| Date | 2026-10-11 |
| Status | In force. [Decision 84](#decision-84) disabled its concurrent row, and [decision 108](#decision-108) restores it |
| Amends | Section 8 of the P9 design v2 (alternating proposers), and the effect of [decision 81](#decision-81) on N4 (two payers on one space) |
| Related | [Decision 70](#decision-70), [decision 80](#decision-80), [M-1](#m-1) |

**Statement.**

- Node 0 proposes every block of the space chain of `n4_space_chain_propose_validate`. The other nodes validate each block.
- `n4_concurrent_space_blocks_agree` forks two sibling blocks from genesis. Two payers with distinct cursor buckets each create and use their own spaces.
- In that test, every node validates the merge block, and the merge rejects no deploy.
- N4 has no Casper-level row in which two siblings race on one space counter.
- The rholang merge suites and the models `CounterConflict.v` and `CounterConflict.tla` cover the guard of [M-1](#m-1).
- The campaign changes no Casper file for these facts.

*Amended by [decision 84](#decision-84) (2026-10-12).* This tree has no DR-119 fix again.
So the merge of two paid siblings rejects one of them, and the sender of the rejected sibling fails the merge block (gap G6).
`n4_concurrent_space_blocks_agree` is disabled, and the merge row takes two labeled payers.

*Amended by [decision 108](#decision-108) (2026-10-27).* The merged base changes the facts that disabled the row, so `n4_concurrent_space_blocks_agree` runs again.
The rows keep the form of this decision.

**User's words.** "Adjust N4 (Recommended)".

**Reason.** The probes of P9 step 1 found three facts of Casper (verification.md, section 34.2).

1. The leader rule. While a parent branch holds unfinalized user deploys, only the sender of the newest such block includes offered deploys. Another proposer takes a fallback that counts only legacy deploys, so it proposes nothing.
2. The funding rule. A deploy that peeks or takes a record that another payer funded has no feasible signed assignment. The proposer quarantines it.
3. Gap G6. Two sibling offers of one payer conflict on its cost cursor, and the merge rejects one. The node that owns the rejected copy's block then fails to validate the merge block.

So proposers cannot alternate, and two payers cannot share the records of one space.
The siblings of one payer conflict in the vault and break validation in this tree.
DR-116 of feature/cost-accounted-rho closes gap G6 after the base `4d67b5ccc`.

**Rejected alternatives.**

- Backport DR-116 and add a counter row with one payer. The cost cursor of that payer also conflicts, so the row cannot show that the space counter alone causes the rejection. The backport is a second Casper exception.
- Merge the latest feature/cost-accounted-rho first. The merge brings DR-116 and every other change since the base, and the counter row keeps the same confound.
- Finalize each space block before another node proposes. N4 then depends on Casper's finality, which the campaign does not test ([decision 70](#decision-70)).

**Evidence.** The probes R1, R2, R6, R7 and R8 of P9 step 1 (verification.md, section 34.2).

### <a id="decision-83"></a>Decision 83: The creation job records a seq space

| Field | Value |
|---|---|
| Date | 2026-10-12 |
| Status | In force. The second half of the first direction is recorded as a follow-up |
| Amends | The place of the record of VR-2 in the code. P7 design v3 VR-2 already put the record in the creation job |
| Related | [Decision 73](#decision-73), [decision 80](#decision-80), [I-4](#i-4) |

**Statement.**

- The creation job of a temp or seq space records the space in the book of the root evaluation after its commit, inside the job. A durable space and a failed creation record nothing.
- The factory no longer records the space. It replies after the job, as before.
- The SQ-2 check of a send stays in the reduction participant that evaluates the send. Every check reads the book before its participant dispatches.
- The scheduler runs no reduction participant while a job runs. So the book changes only between the steps of the participants.
- The checks that run between two jobs read one book. So the charge of each check is a function of the deploy, in native play and in native replay.

**User's words.** "Design pass, then fix (Recommended)", then "Drop second half (Recommended)", then "Make note of the second half in case we want to pursue it later".

**Reason.** P9 step 3 measured one deploy that created a seq space in parallel with other sends. Over 24 runs, play gave two host-work vectors (19 and 5 runs) with equal events, roots and phlo.

The factory recorded the space in its participant after the creation job.
Other participants of the same scheduling window read the book at the same time.
So a send of that window was checked or not by timing, and the charge of the check varied.
The `SeqSent` verdict did not vary, because a holder of a seq name follows the record.

Native replay runs under the same scheduler as play, so the fix makes both deterministic.

**Rejected alternatives.**

- Also run the SQ-2 check inside the ordered execution of each produce (the second half of the first direction). It adds no determinism today. It needs these changes:
  - an edit outside the Reified files, in the execution of `Intent::Produce` (`deterministic_reduction.rs`)
  - host-work plumbing in jobs
  - job-side copies of the two scan sites of user agents
  - `SeqSent` through `RSpaceError`

  It would guard against a future write of the book outside a job. The user asked to keep it as a follow-up: pgmcp item `rrs-fu-sq2-scan-in-ordered-produce`.
- Compare operation orders. The lexicographic order of participant paths does not follow causality, so a holder of a seq name could skip the check.
- Carry a causal lineage of seq spaces with each process. It is exact, but it needs a participant field, a carrier for stored bodies and a hook at the dispatch of a COMM.
- Check every send. The host work of every ordinary deploy would change.

**Evidence.** The ledger of the defect and the tests `prepare_create_records_ephemeral_spaces_after_commit`, `prop_seq_gate_constant_per_window` and `seq_scan_charge_is_schedule_independent` (verification.md, section 34.4.1). The invariant `ScanViewPerWindow` of `SpaceCoordination.tla` and its Unsafe control `RecordInWindowUnsafe`.

### <a id="decision-84"></a>Decision 84: Revert the DR-119 backport

| Field | Value |
|---|---|
| Date | 2026-10-12 |
| Status | In force. [Decision 108](#decision-108) restores its concurrent row |
| Reverts | [Decision 81](#decision-81) |
| Amends | [Decision 18](#decision-18) (its `casper/src` exception ends), and [decision 82](#decision-82) (its concurrent row) |
| Related | [Decision 70](#decision-70), [decision 80](#decision-80) |

**Statement.**

- One commit reverts P9 step 0 (`e46123f6e`). `SystemVault.rho`, its two tests, the cost-accounting documents, the formal artifacts and the three cost-accounting scripts equal the base `4d67b5ccc` again.
- The five files that the backport added are removed. They stay in the history and on feature/cost-accounted-rho.
- The entry of `SystemVault.rho` in the corpus of ordinary sources returns to its capture of 2026-10-05.
- The footprint policy `p9`, item 8 of the consensus checklist and the closure total return to their state before the backport.
- The completeness phase `p9` held only the files of the backport. It now holds the Reified changes of P9, because the checklist checks a phase for each milestone.
- `casper/src` matches the base again. The only Casper changes of the campaign are the N4 test files and their one `mod` line.
- `n4_concurrent_space_blocks_agree` is disabled, with its reason at the test. The merge row takes two labeled payers, and no bucket search chooses them.
  *Amended by [decision 108](#decision-108): the merged base changes the facts that disabled the row, so the row runs again.*

**User's words.** "I did not ask you to change Genesis, you asked me to change genesis.", then "Revert it if it does not directly relate to Reified RSpaces and is not a technical blocker. This campaign is only focused on completing support for Reified RSpaces, nothing else should be investigated, changed, or implemented unless it is a technical blocker.", and "If a change to casper is necessary for the correct implementation of Reified RSpaces, then that is okay, but do not randomize on unrelated work!"

**Reason.**

- DR-119 fixes a defect of the vault (bug 11004), not a defect of Reified RSpaces. Reified code never touches the vault.
- `SystemVault.rho` is a genesis contract (`standard_deploys.rs:212`), so the backport changed the genesis state of new networks.
- The backport was the main session's recommendation, and the recommendation did not state this effect.
- The fix is not a technical blocker of Reified RSpaces. The N4 acceptance needs equal blocks, roots, event logs and costs on two nodes.
  It also needs a merge across blocks, and invalid traces that fail without a panic.
- The chain row, the merge row with an empty main parent and the tamper row meet that acceptance without the fix (verification.md, section 34.10).
- Only the row of two concurrent paid siblings needs the fix. Without it, the vault conflict rejects one sibling, and its sender then fails the merge block (gap G6). That row tests Casper's merge of paid blocks, not spaces.
- The next merge of feature/cost-accounted-rho brings DR-119 and DR-116 through their owner. The reverted files equal the base, so that merge takes them with no conflict.

**Rejected alternatives.**

- Keep the backport. It is a change of genesis that Reified RSpaces do not need.
- Keep the concurrent row in the form of design v2, which checks agreement on the rejected sibling. Measured: the sender of the rejected sibling fails the merge block with "offered-funded recovery requires an envelope buffer" (gap G6).

**Evidence.** The N4 runs without the fix, before and after the adaptation, and the byte comparison of the reverted files with the base (verification.md, section 34.10).

## User decisions 85 to 95

### <a id="decision-85"></a>Decision 85: P10 design v2

| Field | Value |
|---|---|
| Date | 2026-10-12 |
| Status | In force |
| Related | [Decision 72](#decision-72), [decision 76](#decision-76), [decision 80](#decision-80) |

**Statement.**

- Phase P10 follows design v2 (`.reified-rspaces-work/p10/design-v2.md`). The main session drafted design v1, one read-only review agent arbitrated it, and the main session checked each fact of the review in code.
- `Checkpoint.v` is written as the plan and the leaf `rrs-fv-port-checkpoint` state it. It has a concrete store and a concrete `apply_operation`, and its premises hold for one concrete instance.
- The benchmarks keep the comparison before and after of the parent task: P10 restores the P0 archives from the backup.
- The Determinism section goes in `specification.md`, and P10 drafts the body of PR-C in pgmcp.
- Deviation D-A: the codex modules `Occurrence.v`, `DirectionalMatch.v`, `EventCoverage.v` and `SavedQueryPolicy.tla` are recorded with their successors, and each of their laws is checked against a successor.
- Deviation D-B: `MANIFEST.toml` stays the index of the examples, and the expected values are Rust data in the harness. The reason: rholang has no TOML parser, and campaign commits never change `Cargo.lock`.
  *Changed on 2026-11-11: two commits change `Cargo.lock`. The merge of [decision 90](#decision-90) brings the lock of the base, and commit `cf4bcb410` moves the three packages of `rholang-rs` to the parser pin `6548aec`. Deviation D-B stays.*
- This host has a Zen 3 CPU with no LBR, so the benchmarks record call graphs with `perf record --call-graph dwarf`.

**User's words.** "Approve v2 (Recommended)". The recommendation was the main session's.

**Reason.** The plan requires a design pass with one review agent for each phase (decisions 72, 76 and 80). The two deviations keep the plan's intent with no new dependency and no duplicate proofs.

### <a id="decision-86"></a>Decision 86: The gate of the node command line waits for its repair

| Field | Value |
|---|---|
| Date | 2026-10-12 |
| Status | In force. Amended by [decision 89](#decision-89) and [decision 136](#decision-136). |
| Amends | [Decision 13](#decision-13) (the timing of the gate of the node command line) |
| Related | [Decision 69](#decision-69) |

**Statement.**

- With offered funding active, the node refuses legacy deploys and rejects a block that holds one (`96e0edbd7:casper/src/rust/api/block_api.rs:712-716`, `96e0edbd7:validation_dispatcher.rs:124-130`).
  *Changed by DR-134 of the base, which merge 2 takes: the node refuses legacy deploys on every shard.*
- On this branch and on feature/cost-accounted-rho, `node deploy` builds a legacy deploy and `node eval` evaluates on the legacy path. Only the HTTP route `/deploy/offered` and the gRPC deploy service take offered deploys.
  *Changed by DR-134 of the base, which merge 2 takes: `node deploy` signs an owner-direct offer. `node eval` still evaluates on the legacy path ([decision 136](#decision-136)).*
- P10 verifies every example in the native harness, with native play and native-replay certification at the v6 limits.
  *Amended by [decision 89](#decision-89): the v6 limits have no host-work limits, so the harness certifies at the phlo limits only.*
- The gate of decision 13 is written against the repaired command line and runs every example after the repair reaches this branch. The campaign changes no file of `node/src` for it.
  *Amended by [decision 136](#decision-136): the gate runs each example with `node deploy`, `node propose` and `node show-block`, and an exploratory deploy reads the results.*

**User's words.** "I am repairing the node CLI with the cost-accounting agent"

**Reason.** The repair belongs to the owner of the offered protocol, and the user leads it.

### <a id="decision-87"></a>Decision 87: No new capacity param

| Field | Value |
|---|---|
| Date | 2026-10-12 |
| Status | In force. Amended by [decision 89](#decision-89). |
| Related | [Decision 39](#decision-39) (F7, the `size` of an Array), [decision 71](#decision-71) |

**Statement.**

- The legacy branch had `size` and `cyclic` on Array spaces and `capacity` on VectorDB collections. Both exist here, so the campaign adds no new param.
- The features of the legacy branch must exist here, but the API does not have to match the legacy API.
- The FIPS matrix records four passages with these dispositions. They are the main session's recommendation, and the user's answers leave them in place.
- Vector out of memory (FIPS line 209) is a deviation. The deploy fails deterministically when it exceeds its phlo or host-work budget, because memory exhaustion cannot be a consensus outcome.
  *Amended by [decision 89](#decision-89): there is no host-work budget, so the deploy fails on its phlo budget only.*
- The quantale semantics (lines 187 to 193, and 269) is informative. The FIPS states it as an open question, and the follow-up `rrs-fu-quantale-unification` routes it to the FIPS authors.
- Majority and the elementwise sigmoid (line 261) come at P12 with tensor logic (decisions 62 to 65, and decision 88).
- "Others" (lines 263 to 265) is informative. Its fixed-size versions exist where the legacy branch had them: the `size` of an Array and the `capacity` of a VectorDB collection.

**User's words.** "Your question is confusing if the legacy `size` parameter already exists, then why are you asking me about adding the redundant `capacity` parameter?", and "you don't have to mirror the API and interface from the legacy branch, but those specific features had been implemented"

**Reason.** The legacy features exist, so a new param would be redundant.

### <a id="decision-88"></a>Decision 88: The legacy vector operations come with tensor logic

| Field | Value |
|---|---|
| Date | 2026-10-12 |
| Status | In force |
| Related | [Decision 52](#decision-52), [decisions 62 to 65](#decision-62) |

**Statement.**

- The legacy `rho:lang:vector` had 18 operations. The current process has `add`, `scale`, `dot`, `norm` and `distance`.
- The other 16 legacy operations come with tensor logic in phase P12, after the readiness signal of F1r3lang.
- They are `cosine_similarity`, `sigmoid`, `temperature_sigmoid`, `softmax`, `heaviside`, `l2_normalize`, `majority`, `gram_matrix`, `top_k_similar`, `bind`, `unbind`, `bundle`, `permute`, `unpermute`, `hamming_similarity` and `resonance`.
- The example `vector_ops` ports the five current operations, and its disposition cites this decision.

**User's words.** "Keep them for P12", then "I didn't say they needed to exist before their dependencies were ready ...". The main session had recommended adding them in P10.

**Reason.** The legacy operations depend on the work of tensor logic, which depends on F1r3lang. A legacy feature must exist when its dependencies are ready.

### <a id="decision-89"></a>Decision 89: The base removed host-work metering, so Reified RSpaces removes its own

| Field | Value |
|---|---|
| Date | 2026-10-16 |
| Status | In force. Decisions [96](#decision-96), [102](#decision-102), [105](#decision-105) and [107](#decision-107) amend it. On `ca-canary`, [decision 157](#decision-157) replaces its statement that nothing else is metered, and its answer on user failures |
| Retires | [Decision 40](#decision-40), [decision 42](#decision-42), the metered view reads of [decision 47](#decision-47), [decision 78](#decision-78) and [decision 79](#decision-79), and the host-work clauses of [I-12](#i-12) |
| Amends | The reason of [decision 41](#decision-41), the last clause of [decision 68](#decision-68), [decision 86](#decision-86) (the harness certifies without host-work limits) and [decision 87](#decision-87) (a deploy fails on its phlo only) |
| Related | DR-131 of `feature/cost-accounted-rho` (commit `75de2dc39`, its records in `4c58a925f`), and DR-101, DR-114, DR-121, DR-128 and DR-129 of that branch |

**Statement.**

- A space operation meters only what the equivalent host operation meters: its COMMs (compute) and the bytes that it stores (storage). It uses the same observer calls (the phlo clause of [I-12](#i-12)).
- Nothing else is metered: no read, copy, decode, sort, scan, match, guard or similarity work.
- The merge of `feature/cost-accounted-rho` at `4c58a925f` deletes the host-work metering of the space substrate and of the rholang space code in one merge commit. The commit message gives the command that restores it.
  *Amended by [decision 96](#decision-96): merge 2 also deletes the host-work model `AgentReadCoverage.v`, and six host-work headlines of other modules become comments.*
- These parts stay:
  - the phlo clause of I-12
  - the fire-round cap of [I-21](#i-21), which is a liveness bound
  - the canonical order of [decision 41](#decision-41), which is semantics
    - *Replaced by [decision 102](#decision-102): the spaces pick at random in play, as the host does since DR-129.*
  - the protocol size limits
  - the native replay backend of spaces, with its accessor and bind call ([decision 47](#decision-47))
  - the bench harness of P10 step S8.
- [Decision 74](#decision-74) keeps its compact config bytes, because they are a state format. Only its reason lapses.

**User's words.** "The host work metering has been removed from feature/cost-accounted-rho, you should git-commit any outstanding changes and then git-merge from feature/cost-accounted-rho and revise your plan accordingly. There are two classes of metering in cost-accounted rholang/f1r3lang: compute and storage. Compute metering is done purely over COMMs and storage metering is computed over the required bytes. That is it, there is not supposed to be any other forms of metering."

**Reason.** The base has no host-work budget after DR-131, so a space reservation has no meter. One metering model keeps the phlo of a space operation equal to the phlo of its host program.

**The merge adaptations.** The merge also brings five rules of the base, and the Reified code follows each of them.

- The stack-safe funding resolver of the base (`accounting/lexical.rs`) counts a USE or NEWSPACE marker tuple as a term, as the reducer does (hook H1). So it fails closed on a marker at a resolving position (finding H-1). Since DR-121, a receive body is not a resolving position, so a marker there resolves.
- DR-128: the read rule of a space channel (`readable_channel`) raises `BundlePermissionError`, which the failure classifier maps to a user failure.
- DR-101: the re-store of a peeked record (`Introduction::for_record`) resolves the residue seal of the record in its deployment, as `produce_peeks` does. A seal that does not resolve is `Inconsistent`.
  *Amended by [decision 107](#decision-107): the seal also resolves with the region price of the budget, as `produce_peeks` does (DR-135 R4).*
- DR-114: `embed` and `ann` move to the record-and-replay mechanism of native execution ([decision 68](#decision-68)). A reply takes record room, a reply that does not fit becomes `OutputTooLarge`, and a replayed call without its record is a bug.
  *Changed by [decision 105](#decision-105): a reply that does not fit becomes `EXT_OUTPUT_TOO_LARGE`, the code of the base.*
- DR-129: host play picks at random again, and the spaces keep the canonical order of decision 41. A test that compares a space with a host program pins host play to the canonical choice. A test that replays a host log draws a fresh host replay.
  *Replaced by [decision 102](#decision-102): the spaces also pick at random in play, and replay follows the recorded pick (DR-129).*

**The answers of 2026-10-25.** The user answered the open questions of the merge on 2026-10-25.

- User failures (task 14): "Classify them as user failures (Recommended)".
  A deterministic space error that the program causes becomes the interpreter error `SpaceUserError` (`interpreter/errors.rs`).
  The failure classifier maps it to a user failure, as DR-128 does for `BundlePermissionError` (`accounting/economic_failure.rs`).
  `Inconsistent` stays a platform failure.
- The funding resolver: "Why would you recommend fail-closed and keep reified rspaces broken? What needs to be done in the base branch to support these properly?"
  The answer is the marker support of [decision 90](#decision-90) (R-1, R-2 and E-1).
  The base gets no Reified knowledge, only the shared predicate at two more sites and one arm of the estimate.
- The footprint data and the Python checkers: "do not commit them to the main repo", then "Untrack, keep local (Recommended)".
  Commit `6bf10a721` untracks the 23 Python scripts with their tests and fixtures, `footprint-policies.json` and the two head-file-digest files.
  The local copies stay, and `.git/info/exclude` hides them.
- The merge order: "Commit merge 1, then merge (Recommended)".
  Merge 1 is commit `b60e2e558`, and [decision 90](#decision-90) plans merge 2.

### <a id="decision-90"></a>Decision 90: The merge 2 plan for `feature/cost-accounted-rho` at `702496775`

| Field | Value |
|---|---|
| Date | 2026-10-25 |
| Status | In force. [Decision 95](#decision-95) replaces its item on the test attributes of `session.rs`. [Decision 98](#decision-98) changes its mirror item. On `ca-canary`, spaces have no native execution, and the rigged-replay host comes back ([decision 153](#decision-153), [decision 156](#decision-156)). |
| Retires | [I-11](#i-11), Option P of [decision 45](#decision-45) (as [decision 69](#decision-69) planned), and the legacy clause of [I-12](#i-12) |
| Amends | Item D3 of [decision 19](#decision-19) (the sub-order) and fix rule FR-5' of [decision 34](#decision-34). Both are unreachable after DR-132, and the merge comments them out. |
| Correction | *The merge kept both as live code, and only tests reach them ([design S5.7](design.md#s57-parent-tracking-fr-5)).* |
| Related | DR-132 to DR-135 of `feature/cost-accounted-rho`, [decision 73](#decision-73), [decisions 91 to 95](#decision-91), design v2 of merge 2 (pgmcp artifact 1086) |

**Statement.** The user approves design v2 of merge 2.
The merge takes the base at `702496775`, which has 781 commits after `4c58a925f`.
Four decision records of the base change Reified RSpaces:

- DR-132: racing evaluation replaces the deterministic scheduler, and each journal row takes an operation name.
- DR-133: the dev-parity trim.
- DR-134: the node takes only offered deploys, and the legacy meter is deleted.
- DR-135: owners fund their processes with held prices.

**Overlap with the base.** Since `4c58a925f`, 18 files changed on both sides, and no file has two fixes of one defect.
The merge reuses the base mechanisms that now do Reified work:

- the drain of `inj_with_observation`, which replaces `enter_boundary` for the volatile sweep
- the counted readiness wait of native replay, which now also covers space transactions
- `run_parallel_dispatches`, which `dispatch_space_outcome` calls for every dispatch
- the owner hooks of DR-135, which give the owner checks of space rows
- the I5 guard `native_evaluation_spawns_only_counted_tasks`, which now also scans the Reified directories.

The stack-safe sorter of `702496775` reaches the Reified code through `ParSortMatcher`, and this branch has no copy of the sorter.

**Base edits.** The user approves these edits of base files, which are the minimum that Reified RSpaces needs:

1. The conflict resolutions keep the base text of `reduce.rs` and `rho_runtime.rs` and add only the Reified fields, hooks and calls.
2. `session.rs` loses three `#[cfg(test)]` attributes of the replay accessor. [Decision 95](#decision-95) replaces this item.
3. `session/execution.rs` gets one `mod` line for the Reified readiness check.
4. `lexical.rs` uses the shared marker predicate at two more sites (R-1).
5. `estimate.rs` gets one arm and one new reason (E-1).
6. The test `racing_evaluation.rs` adds the Reified directories to the I5 guard.
7. With [decision 91](#decision-91), the spawn helper and the fired-body dispatch carry causal histories.

**Required changes.** These changes follow from the base, with no choice:

- Space jobs run inline in the counted task, so `reified/schedule.rs` goes with its five callers.
- The space backends adopt the operation names of DR-132. The observed body and the finish run inside `named`.
- Option P goes ([decision 69](#decision-69)): `reified/legacy_charges.rs`, the legacy chain, `LegacyCharges.v`, the Legacy mode of `CheckpointReplay.tla`, the legacy-mode tests and the `legacy_budget` scenario.
- The test literals of `CostRegion` take `price` and `caller`, and three child walks match `held_price: _`.
- The funding resolver and the estimate support the markers:
  - R-1: the shared predicate also counts the markers in the schedule of `visit` and in its test oracle.
  - R-2: a marker body is never walked, so the resolver claims no name inside it. R-2 needs no code.
  - E-1: the estimate treats a marker as unmodeled demand with the new reason `SpaceConstruct`, so the gate holds the signed limit.
- User failures map to `SpaceUserError` (the answers of 2026-10-25 in [decision 89](#decision-89)).
- The volatile sweep runs once after the drain, and `enter_boundary` has no successor.
- The mirror journal records the writes of a VectorDB space inside the commit, so the publication order is the commit order.
  *Changed by [decision 98](#decision-98): the commit itself publishes its writes in play, so the journal is retired. The publication order stays the commit order.*
- The live ChromaDB script uses the cache variable of rust-bert, because the dev-parity trim of the base returns to the embedder of dev.
- DR-135 moves the Reified pins of bytes, costs and roots: 9 bytes for each region and 1 byte for each signed term. Each moved pin is classified before it changes.

**Decided by existing rules.**

- The replay order of space transactions: no option that only Reified RSpaces has is correct. The readiness wait extends the counted park of the base, and [decision 92](#decision-92) gives the order rule.
- Owner funding: each staged row runs the owner checks of the base inside its own row. A refusal gives the host outcome, so a produce stores and a consume parks (SM-8, and item D6 of [decision 19](#decision-19)).
- One execution model ([decision 69](#decision-69)): the legacy-mode suites move to native play with native replay certification. Outside native execution, every space entry point fails closed, as the grant issuance of the base does.
- FR-5' and the sub-order are unreachable after DR-132, and the merge comments them out with a reason.
  *Correction: the merge kept both as live code, and only tests reach them ([design S5.7](design.md#s57-parent-tracking-fr-5)).*

**Order of work.** The conflicts and the compile come first.
Then come the models, each with negative controls: `NativeReplay.tla`, `SpaceCoordination.tla` and the owner rows.
The code transcribes the models.
Then come the resolver and the estimate, the user failures, the tests, the documents and all suites.
The merge commit waits for the consent of the user.

**User's words.** "Approve the plan (Recommended)". The directives of the user on the same day are these:

- "restrict any changes to concensus to the absolute minimum necessary for reified rspaces, you are not tasked with fixing concensus bugs or making improvements to casper"
- "If the base branch fixes any of the same bugs as this branch, take the base branch's versions and amend them as needed for reified rspaces"
- "pgmcp may be freely used as a memory server and for effectively infinite context"

**Reason.** After DR-132 to DR-135, the base has mechanisms for most of the Reified work. Their reuse keeps the edits of base files to the minimum that the directives ask for.

### <a id="decision-91"></a>Decision 91: The seq rule uses causal histories

| Field | Value |
|---|---|
| Date | 2026-10-25 |
| Status | In force |
| Amends | The basis of the Seq claims of [decision 73](#decision-73): causal histories replace the participant paths of the scheduler |
| Related | DR-132 of `feature/cost-accounted-rho`, [decision 90](#decision-90), [I-4](#i-4) |

**Statement.**

- [Decision 73](#decision-73) based QF-15 ("each channel has one chain of uses") on the participant paths of the scheduler. DR-132 removes these paths.
- Each task, stored record and waiter now carries the uses that happened before it, as a clock for each seq channel (`SeqHistory` in `reified/seq.rs`).
- A use is admitted when the last use of its channel is in its history (`SeqHistory::knows`).
- A fired body takes the union of the histories of its participants.
- So the verdict depends only on the program and the recorded matches, and play and replay agree under racing evaluation.
- The rule of decision 73 and the FIPS sentence "it is not used in a concurrent process" stay.
- The spawn helper and the fired-body dispatch of the base carry the histories (base edit 7 of [decision 90](#decision-90)).

**Model.** `SpaceCoordination.tla` checks two invariants together.
`HistIsCausalPast` says that each kept history is the causal past of its participant.
`NoFalseRefusal` says that the history of a refused use misses the last use of its channel.
With both invariants, a refused use is concurrent with the last use of its channel, so no refusal is false.

The control `NoMergeUnsafe` (a fired body does not take the union) refutes `HistIsCausalPast`.
The control `NoInheritUnsafe` (a new task does not keep the history of its parent) also refutes `HistIsCausalPast`.
The control `ClaimsNeedContextUnsafe` (the first use of a channel is refused) refutes `NoFalseRefusal`.

**User's words.** "Causal histories (Recommended)".
One other option was a refusal of seq in protocol 6, which removes every HashSet family.
The last option was a rule without QF-15, which allows concurrent uses against the FIPS.

**Reason.** A causal history is a function of the program and of its recorded matches, not of the thread schedule.
So each play and its replay give the same verdict.
The hypothesis to test is that the existing seq tests keep their verdicts.

### <a id="decision-92"></a>Decision 92: The replay order of space transactions uses ordinary events

| Field | Value |
|---|---|
| Date | 2026-10-26 |
| Status | In force. [Decision 94](#decision-94) replaces its escalation re-check. [Decision 99](#decision-99) replaces its anchor payer. On `ca-canary`, [decision 156](#decision-156) takes its role, and the rigged log orders the transactions. |
| Replaces | The role of [I-11](#i-11) in native replay |
| Related | [Decision 31](#decision-31), [decision 47](#decision-47), [decision 90](#decision-90), [M-1](#m-1), DR-114 and DR-132 of `feature/cost-accounted-rho` |

**Question and answer.** The user asked "what is the most Casper-faithful mechanism? I do not want to turn Casper into a new protocol, how does it handle similar replay semantics on dev and feature/cost-accounted-rho?".
The answer was this:

- Dev rigs the replay space with the event log of the block, so a COMM fires only as recorded (`replay_rspace.rs:383-504`).
- Every order-dependent choice of a Rholang program is a COMM, and every read of shared state is a consume or a peek.
- The base adds the operation journal of DR-132, with rows by source and predecessors by channel.
- The base also adds native records for choices that are not RSpace events: G3 refusals, DR-114 calls and DR-113 grants.

**Statement.**

- Each row of a space transaction names the counter channel `S(sid)` of its space in its footprint, as one more join group.
  The predecessor rule of the base then replays the transactions of one space in play order.
  The recorder takes the footprint from the caller (`accounting/native_runtime/operations.rs`).
- The first row of a transaction must be unique to its job (finding CE1).
  A transaction records its read with an anchor before its other rows when it has no such first row:
  - a stage-time failure that depends on the state of the space
  - a step that changes nothing
  - a settle with no row of its own
  - a first row that another job can also stage.
- An anchor is one consume without a peek on the persistent config record `C(sid)` of the space. Its COMM changes no state.
- Merge check 1 ignores persistent produces, so anchors cause no merge conflicts.
- A positional failure (`CellOccupied`, `CapacityExceeded` or `NestedCommitGuard`) discards its staged operations. The transaction then commits the anchor alone and returns the error.
- Native replay checks the readiness of the first row of a space transaction only.
  A missing first row makes the transaction park and stage again. A missing or unfit later row fails the commit closed at that row.
- Rejected: a new journal record, which needs a new record kind in wire version 4 and a replay concept that dev does not have.
- Accepted cost: an anchored transaction pays one consume introduction and one COMM, as the counter events of [decision 31](#decision-31) do.
  The estimate covers anchors, because every space route makes the estimate incomplete. So the gate holds the signed limit.

**Design details.** The implementation design (pgmcp artifact 1106) fixes these points:

- Allocations and config reads also lock `S(sid)`, so their rows name it too.
- An anchor pays with the authority of its operation, as the counter events of decision 31 do (`spaces/counter.rs`). [Decision 95](#decision-95) records this correction.
  *Replaced by [decision 99](#decision-99): an anchor carries the residue seal of DR-101, so the running deployment pays for it.*
- The identity of an anchor derives from the random state of its job (`RandomPurpose::Anchor`).
- The anchors live in the new module `spaces/anchor.rs`.
- The model `cost_accounted_rho/NativeReplayStall.tla` gets the anchor rows in its section for space transactions.

**Arbitration.** An independent review (agent `ae11054e91fb3310e`, "approve with amendments") adds these items:

- CE1: the first row of each transaction is unique to its job.
- A failure discards its staged operations and stages the anchor in the same transaction.
- The escalation re-check compares exact channel sets. [Decision 94](#decision-94) replaces this item.
- `NestedCommitGuard` gets an anchor.
- CE2: an owner refusal inside a space commit stalls replay, because `outcome_fits` has no case for `SkippedIntroduction`. The owner checks of space rows fix it ([decision 90](#decision-90)).

**Model.** `SpaceReplayOrder.tla` checks four invariants on every play order: `NoStall`, `NoFailClosed`, `Agreement` and `ExactRows`.
The controls `NoFootprintKeyUnsafe` and `NoAnchorRowlessUnsafe` refute `NoStall`.
The controls `AnchorAppendedUnsafe` and `UnknownSourceFailsUnsafe` refute `NoFailClosed`.
The racing tests `space_racing_replay_*` of `rholang/tests/reified_native_spaces.rs` check the four invariants on the code.

**User's words.** "Ordinary events (Recommended)".

**Reason.** Dev and the base replay every order-dependent choice through ordinary events.
An anchor is such an event, so the replay of spaces adds no concept to the protocol.

### <a id="decision-93"></a>Decision 93: Racing tests stay multi-thread

| Field | Value |
|---|---|
| Date | 2026-10-26 |
| Status | In force. [Decision 111](#decision-111) adds the current-thread runtime |
| Amends | The rules DT-3 and DT-5 and the row N9 of the [specification](specification.md), for racing evaluation |
| Related | DR-132 of `feature/cost-accounted-rho` (commit `97d020154`), [decision 90](#decision-90), [decision 92](#decision-92) |

**Statement.**

- No test uses a single-thread runtime to fix an interleaving.
  *Amended by [decision 111](#decision-111): the racing tests also run on a current-thread runtime, as the base does. No test depends on that runtime to pass.*
- The rule of the base applies (DR-132, commit `97d020154`): "racing evaluation gives arrival-order logs, so no test compares whole logs across runs".
- Each run replays its own record instead, and its outcome must be an allowed outcome.
- The goldens of ordinary execution keep every field that every interleaving gives: roots, leaf bytes, state dumps, costs and the COMM structure.
- Three multi-thread runs of the clean base vary only in four fields, which become checks of each run:
  - the arrival order of three parallel sends (R1)
  - the order of the event kinds (R4, R8 and R9)
  - the length of the log (R9)
  - the operation count of the persistent-send and persistent-receive programs (R6).
- The equality tests of two runs become replay checks of each run with allowed outcomes. These are N9, the determinism suite, the rehydrate tests, the examples and the serial properties of P4.
- The specification restates the rules DT-3 and DT-5 and the row N9 for racing evaluation.

**Implementation.** The racing tests of [decision 92](#decision-92) run on runtimes with 2 and 8 workers, three runs each, and each run certifies its own play.
The tests follow the form of the base property P-1 (`racing_native_play_agrees_with_native_replay`), without its current-thread runtime.
*Changed by [decision 111](#decision-111): the racing tests run on the runtimes `[0, 2, 8]`, where 0 is the current-thread runtime.*

**User's words.** "Whoah, whoah, whoah, whoah! Why are you mentioning single-threading?!? Rholand and F1r3node are inherently concurrent!"
The main session had proposed to check goldens on a single-thread runtime.

**Reason.** Rholang and F1r3node are concurrent.
A single-thread runtime shows one interleaving only, but consensus must hold for every interleaving.

### <a id="decision-94"></a>Decision 94: Escalation to a join scope takes a two-phase lock

| Field | Value |
|---|---|
| Date | 2026-10-26 |
| Status | In force |
| Replaces | The escalation re-check of [decision 92](#decision-92), which dropped the transaction, began again over the union and classified again |
| Related | `produce_lock` of dev and of `feature/cost-accounted-rho` (`rspace++/src/rspace/locks.rs`, with F1 of DR-132 in the base), [lock coverage](glossary.md#lock-coverage) |

**Statement.**

- Phase A: a collection transaction locks its own keys, with `C(sid)`. It classifies the operation and reads the join scope under phase A.
- Phase B: the transaction then locks every key of the operation and of the scope in one sorted call. This is the form of `produce_lock` in dev and in the base.
- The scope stays valid, because every space transaction locks `C(sid)`. So the phase A lock on `C(sid)` blocks every other transaction of the space between the scope read and the phase B lock.
- No deadlock, by the argument of dev: every transaction takes phase A before phase B. It never waits for phase A while it holds phase B, and it takes each phase in one sorted call.
- Lock coverage stays exact on keys, so no outcome depends on lock stripes.
- Scope: the begin API of the Reified substrate (`space_store_handle.rs`, `space_play.rs`, `space_replay.rs` and `native_session/space.rs`) and `prepare_collection_op`. No base file changes.

**Model.** `JoinScopeLock.tla` checks `NoStaleScope`, `NoFalseRefusal` and `NoDeadlock` for two transactions of one space and one host produce, under every stripe map.
`EscalationRebeginUnsafe` (the code before this decision) and `PhaseAWithoutConfigUnsafe` refute `NoStaleScope`.
`PhaseBSplitUnsafe` and `PhaseAAfterPhaseBUnsafe` refute `NoDeadlock`, and `CoverageByHostUseUnsafe` refutes `NoFalseRefusal`.

**User's words.** "Two-phase lock, as dev (Recommended)". The recommendation was the main session's.
The user had asked "What were the results of your design and whether it needs to be amended to more closely align with dev and feature/cost-accounted-rho?"

**Reason.** The host produce already locks in two phases.
The same form keeps the scope of an escalation valid without a retry loop, and the argument of dev shows that it cannot deadlock.

### <a id="decision-95"></a>Decision 95: The space readiness check reaches the replay journal through the native epoch trait

| Field | Value |
|---|---|
| Date | 2026-10-26 |
| Status | In force. [Decision 99](#decision-99) replaces its related correction |
| Replaces | The item of [decision 90](#decision-90) that removes three `#[cfg(test)]` attributes of `session.rs` |
| Related | [Decision 31](#decision-31), [decision 92](#decision-92), DR-132 and DR-135 of `feature/cost-accounted-rho` |

**Statement.**

- The base trait `NativeOperationEpoch` (`rspace++/src/rspace/replay_rspace/native_epoch.rs`) gets two methods with default bodies that fail closed: `space_transaction_ready` and `wait_space_change`.
- `SessionEpoch` implements them through its replay (`session/operations.rs`).
- The space session calls them through `session.epoch`, as `native_session/space.rs` does for the other epoch calls.
- The three `#[cfg(test)]` attributes of the `replay` accessor of `session.rs` stay, so the accessor is test-only, as in the base.
- The base files that change are `native_epoch.rs` and `session/operations.rs`.

**Related correction.** The rules decide this point without a question.
An anchor of [decision 92](#decision-92) pays with the authority of its operation, as the counter events of [decision 31](#decision-31) do (`spaces/counter.rs`).
Owners pay for their processes (DR-135). The suggestion of the design agent that the running deployment pays is not adopted.

*Replaced by [decision 99](#decision-99) on 2026-10-27: the machinery continuations, the anchor included, carry the residue seal of DR-101. So the running deployment pays for them, as DR-101 item 2 says.*

**User's words.** "Epoch trait, as base (Recommended)". The recommendation was the main session's.

**Reason.** The space session already reaches the replay through the epoch trait for its other calls.
Two defaulted methods keep the replay accessor test-only and change no behavior of the base.

## User decisions 96 to 137

The merge 2 review of 2026-10-27 aligned the earlier decisions with the [base](#terms-used-in-this-register) at `702496775` ([decision 97](#decision-97)).
Decisions 96 to 121 record its results and the answers of the user on 2026-10-27 and 2026-10-28.
Decisions 122 to 124 record the results of 2026-10-29.
Decisions 125 to 129 and 132 to 137 record the answers of the user from 2026-11-01 to 2026-11-10.
These decisions override the earlier decisions where they conflict.
Each entry names the decisions and the clauses that it replaces, and the old entries keep their text with a note.

### <a id="decision-96"></a>Decision 96: `AgentReadCoverage.v` is deleted, as the base deleted its host-work theories

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Amends | [Decision 89](#decision-89): step M2 of its plan retired the headline H27, but no other host-work theory |
| Related | [Decision 42](#decision-42), [decision 97](#decision-97), DR-88 and DR-131 of the base (commit `75de2dc39`) |

**Statement.**

- Decision 89 retired the queue metering of decision 42, and `AgentReadCoverage.v` is its Rocq model.
- All 9 headlines of the module are laws of host-work reservations, and no module imports it.
- DR-131 of the base deleted its host-work theories, among them `CandidateReadCoverage.v` of DR-88, which `AgentReadCoverage.v` restates.
- Merge 2 deletes the file. The command `git show 6bf10a721:formal/rocq/reified_rspaces/theories/AgentReadCoverage.v` restores it.
- `_CoqProject`, the gate count and the negative controls keep the module as comments with a restore note.

**The same rule for six more headlines.** Six headlines of other modules restate the rule of `AgentReadCoverage.v` for their own traces.
They are `settle_trace_covered`, `alloc_trace_covered`, `set_key_trace_covered`, `scan_trace_covered`, `level_scan_trace_covered` and `prefix_scan_trace_covered`.
The base deleted every theory of its host-work meter, so these headlines go too, as H27 went ([decision 97](#decision-97)).
With H27 and the 9 headlines of the module, the gate then expects $`306 - 9 - 1 - 6 = 290`$ headlines.

Each module keeps the section as a comment that starts with a note of decision 96.
To restore a section, remove that note and the closing marker of its comment.
The negative controls of the six headlines go with the headlines.

**User's words.** "Delete it, as base did (Recommended)". The recommendation was the main session's, from the rule of [decision 97](#decision-97).

**Reason.** The module and the six headlines prove laws of a meter that no longer exists.
The base deleted the same kind of theory, so a kept theory would only check rules that no code follows.

### <a id="decision-97"></a>Decision 97: The base branch decides the design, also for the earlier decisions

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Amends | Every earlier decision that the base models in another way. Decisions 98 to 121 name each change |
| Related | [Decision 70](#decision-70), [decision 90](#decision-90) |

**Statement.**

- For each design point, the campaign finds the mechanism of the base and adopts it. The sources are the decision records of the base and its code at `702496775`.
- The record of each decision names the rule of the base with its file and line.
- When the base models a recorded decision in another way, the base decides the point again, with no question. The new decision names what it replaces.
- A question goes to the user when the base has no mechanism for the point.
- A question also goes to the user when the mechanism of the base conflicts with explicit words of the user or with another standing directive.

**Review.** Four read-only agents compared decisions 1 to 96, the I-rows and the M-rows with the base.
The main session checked each reported divergence against `702496775` before it recorded decisions 98 to 121 (pgmcp note 25218 and the later notes).

**User's words.**

- "Align with the base branch as closely as possible -- let that be your guide while making design decisions and ask me if the base branch truly does not model the issue"
- "that goes for all previously answered questions that are better answered by aligning with the base feature/cost-accounted-rho branch"

**Reason.** Reified RSpaces builds on the base.
A mechanism of the base needs no second design, and one rule on both sides keeps the differences from the base small.

### <a id="decision-98"></a>Decision 98: The mirror follows the oracle mode of the base (DR-114)

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force. [Decision 141](#decision-141) removes the commented calls |
| Replaces | The M1 answer of [decision 66](#decision-66), the publication sentence of [decision 58](#decision-58), the mirror item of the required changes of [decision 90](#decision-90), and the former rules MR-2 (the journal) and MR-3 (the settle, and the publication of native replay) of the [specification](specification.md#10-the-chromadb-mirror) |
| Related | [Decision 97](#decision-97), [decision 114](#decision-114), DR-114 of the base |

**Base facts.**

- A play runtime calls the services of the node once for each recorded call, and every replay keeps the no-op services (`96e0edbd7:runtime_manager.rs:939-951`).
- The batch pass gives the play services to the play role and the no-op services to the replay role (`96e0edbd7:offered_batch.rs:420-429`).
- The dry run of an exploratory deploy spawns the play runtime (`96e0edbd7:dry_run.rs:185`).
- The reporting runtime gets the no-op services (`node/src/rust/runtime/setup.rs:583`).
- An oracular file operation echoes its recorded reply in replay (`io/mod.rs:42-46`, `fs_handler.rs:8-10, 55-58`).
- DR-114 says: "Nothing external is undone on rejection or orphaning" (DR file, lines 12959-12961).

**Statement.**

- A play publishes the net writes of each commit of a mirrored space at the commit, before the commit releases its stripes. It publishes whatever the final result of its deploy.
- Only the store mode `Play` publishes. The modes `Replay`, `Reporting` and `NativeReplay` never publish.
- A mirror write gives no reply to the program, so nothing is recorded, as for a print (DR-114 T7).
- `embed` and `ann` stay recorded processes (rule SP-5), and replay produces their recorded replies.
- A failed deploy, a dry run and the play of a block that consensus does not keep leave their writes in the mirror. The mirror of a node gets only the writes of the deploys that the node plays. [Decision 114](#decision-114) decides that nothing repairs these effects.

**Code.** `ReifiedRuntime::run_op` publishes the batch of a commit in play, before it drops the hold of the commit (`reified/runtime.rs:248-267`).
The journal, `settle_mirror_journal`, the clear of `begin_evaluation_scope` and the two settle calls of `interpreter.rs` and `rho_runtime.rs` stay as comments with their restore notes.

**Model.** `ChromaMirror.tla` retires `PublishOnlyOnSuccess` with its controls `PublishFailedDeployUnsafe` and `BeginScopeKeepsJournalUnsafe`.
It adds `ReplayNeverPublishes`, which the control `ReplayPublishesUnsafe` refutes.
It also adds `OnePublicationPerCommit`, which the control `SettleAlsoPublishesUnsafe` refutes (pgmcp notes 25208 and 25218).

**User's words.** "For external dependencies like Chroma DB, shouldn't they be written to immediately (during play, I guess?) and then recorded so replay merely replays their recordings? Isn't that how the File I/O API works? What are your thoughts?"

**Reason.** The base calls an external service only in play, and it never undoes the call.
The mirror is such a service, so the same rule applies, and no replay writes the mirror.

### <a id="decision-99"></a>Decision 99: The machinery of a space runs as system work, and the firing deployment pays

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Replaces | The related correction of [decision 95](#decision-95), by which an anchor pays with the authority of its operation, and the anchor payer of [decision 92](#decision-92) |
| Related | [Decision 31](#decision-31), [decision 100](#decision-100), DR-101 item 2 and DR-135 R1 of the base |

**Base facts.**

- A continuation whose seal has only Unit regions runs a system body (`96e0edbd7:rholang/src/rust/interpreter/dispatch.rs:52-56`, `96e0edbd7:residue.rs:38`).
- A system body has no owner (`96e0edbd7:owner_funding.rs:1211-1218`). So the payer of the running deployment pays at the budget price (`96e0edbd7:owner_funding.rs:1546-1569`).
- DR-101 item 2 says: "The deployment that fires the body pays for the work of the body". DR-135 R1 keeps this residue mode for system bodies.

**Statement.** The [machinery continuations](#terms-used-in-this-register) `K(v)`, `K_anchor`, `K_lift` and `K_retire` carry the residue seal of DR-101.
So the running deployment pays for their introductions and their shares of a COMM, also inside the body of an owner.
An owner still pays for its own records, continuations and fired bodies, at its own price.
This is classification B1 of the C4 arbitration, for its finding F2.

**User's words.** "Align with the base feature/cost-accounted-rho branch as closely as possible"

**Reason.** The machinery keeps shared protocol state and never runs a body, as the registry bodies of DR-101 do.
The base runs such work as system work, so the same rule needs no new payer.
Decision 31 predates the owner funding of DR-135, so it did not decide this point.

### <a id="decision-100"></a>Decision 100: A refused lift or retire parks inert

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Related | [Decision 39](#decision-39) (the settle and the retires of the P5 design), [decision 99](#decision-99), [lift](glossary.md#lift), [settle](glossary.md#settle) |

**Statement.**

- Under [decision 99](#decision-99), an owner can refuse only a `K_lift` or a `K_retire`, through the owner share of the user record that it consumes.
- A refused lift or retire parks its continuation inert on the channel of the collection.
- Every reader of the waiters of a collection skips the two machinery shapes. It still fails on any other waiter that it cannot decode.
- A refused lift books the settle pair of the record and its waiter (finding F5). So the settle does not propose that pair again in the same run.
- A run without refusals changes no bytes.

**User's words.** "Park it inert (Recommended)". The recommendation was the main session's, option A of question Q1 of the C4 design report, narrowed by B1.

**Reason.** Option A keeps the rule of DR-135 that the run continues after a refusal, and it changes no consensus bytes when nothing is refused.
A failed deploy (option C) would let the shortfall of one owner fail the deploy of another party.
Ground patterns (option B) would change every machinery event and still need the reader filter.

### <a id="decision-101"></a>Decision 101: A receive with several members runs the item test of each member during the search, as the base does

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Related | [Decision 50](#decision-50), [decision 66](#decision-66) (list mode), DR-135 R5 and R6 of the base |

**Base facts.**

- The item test of an owner runs right after the pattern test of each datum (`96e0edbd7:space_matcher.rs:444-449`).
- A refused tuple rolls back, and the search tries the next candidate (`96e0edbd7:space_matcher.rs:351-360`, `96e0edbd7:ops_consume.rs:127-139, 161-174`).

**Statement.** A set class receive and a VectorDB list receive run the item test of each member during the search.
A refused tuple keeps all its members stored, and the receive waits, as on a miss.
This is option A of question Q2 of the C4 design report, which the arbitration recommends (finding F3).

**User's words.** "Align with the base feature/cost-accounted-rho branch as closely as possible."

**Reason.** The base tests each datum during the search, so a refusal acts as a miss and the search goes on.
The same rule keeps every park of a collection at one bind, so the join groups of the collection never change.

### <a id="decision-102"></a>Decision 102: Play picks among candidates at random, and replay follows the recorded pick (DR-129)

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Replaces | [Decision 41](#decision-41), [decision 60](#decision-60), and the clause of [decision 89](#decision-89) that keeps the canonical order |
| Related | [Decision 11](#decision-11), [decision 117](#decision-117), [decision 119](#decision-119), DR-75, DR-129 and DR-132 of the base |

**Base facts.**

- Play shuffles the candidates with `rand::rng()` (`96e0edbd7:ops_produce.rs:401-585`, `96e0edbd7:ops_consume.rs:203-215`).
- Replay keeps the order of DR-75 as its internal order (`96e0edbd7:candidate_order.rs:132`, `96e0edbd7:native_candidate.rs:69, 127`).
- DR-129 says: "Every replay role follows the recorded pick" (DR file, lines 16143-16145).
- DR-132 says: "The record decides every order-dependent choice" (DR file, lines 16833-16834).

**Statement.**

- A bag space, a set space, a join window and a tie of two equal VectorDB scores pick at random in play.
- Replay finds the recorded pick, and it does not compute a canonical one.
- The ordered disciplines (queue, stack and priority queue) keep their order, because their head is the only candidate ([decision 11](#decision-11)). The base has no ordered collections.

**Requirement check.** Row RR-22 of the FIPS asks for the multiset semantics of the default space: "Bags have the default multiset semantics" (`Reifying RSpaces.md:229-231`).
No row of the FIPS requires a canonical pick.

**Design.** A Plan agent designs decisions 102 and 103 together with C4, model first.
The design covers the rules DT-1, BG-1, ST-3, VD-4 and JN-6, the proofs `selection_total_order` and `topk_deterministic`, the set cascade and the pin tests.
[Decision 119](#decision-119) records the changes of the arbiter.

**Basis.** [Decision 97](#decision-97), with the user decision of 2026-10-12 that DR-129 records: "restored dev's randomized candidate order".
The user words of decision 89 concern metering only (the statement of [decision 89](#decision-89)).

**Reason.** The reason of decision 41 was one order for the host and the spaces.
Since DR-129 the host picks at random, so the same reason now asks for random picks in the spaces.

### <a id="decision-103"></a>Decision 103: A join that names one channel more than once assigns data as the base does (DR-129 E1)

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force. [Decision 118](#decision-118) amends it |
| Replaces | The clauses of [decision 28](#decision-28) "binds $`k`$ distinct records" and "the incoming datum binds exactly once", with the rules JN-3 and JN-9 |
| Related | [Decision 102](#decision-102), [decision 119](#decision-119), DR-129 E1 and DR-135 R6 of the base |

**Base facts.**

- One greedy pass in pattern order runs over a list that puts the incoming datum first and then orders by source hash (`96e0edbd7:space_matcher.rs:25-64, 489-541`).
- A persistent datum stays in the list, so it can bind several positions (`96e0edbd7:space_matcher.rs:452-460`).
- The pass never retries the incoming datum at a later position.
- Under owner funding, the tuple must hold the incoming datum (R6, `96e0edbd7:space_matcher.rs:355-360`).

**Statement.** A join that names one channel more than once assigns its data as the base does.
The rest of decision 28 stays: a group may repeat a channel, and the canonical group order (FR-1') holds.

**Requirement check.** The reason of decision 28 reads the FIPS as one message for each pair of a matcher and a channel.
The consume clause of the FIPS does not say this (`Reifying RSpaces.md:131-143`), and the bag clause asks for the default semantics (lines 229-231).

**Basis.** [Decision 97](#decision-97).

**Reason.** The base already assigns the data of a repeated channel, and its replay finds the same assignment from the record.

### <a id="decision-104"></a>Decision 104: `embed` and `ann` replay their records as the base driver does (DR-114)

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force. [Decision 116](#decision-116) amends its mechanism clause |
| Replaces | [Decision 67](#decision-67) |
| Related | [Decision 57](#decision-57), [decision 105](#decision-105), [recorded process](glossary.md#recorded-process), DR-114 and DR-135 item 10 of the base |

**Base facts.** `native_recorded_call` checks the arity (`96e0edbd7:interpreter/system_processes.rs:1351-1416`).
Replay then rejects an empty record with `BugFoundError`, and a reply that is not plain data (DR-135 item 10), and it delivers the record.
Replay makes no check against consensus state.

**Statement.** Play makes the checks of the call, and replay delivers the record with no check of the call.
The mechanism clause planned the base form of `is_native_external_process`. [Decision 116](#decision-116) replaces it with one shared helper of the base.

**Model.** `ChromaMirror.tla` retires `EqualHostWork` with its control `AnnChecksOnlyInPlayUnsafe`.

**Basis.** [Decision 97](#decision-97).

**Reason.** The reason of decision 67 was equal host work in play and in replay, and that reason lapsed with DR-131 ([decision 89](#decision-89)).
The base replays a recorded reply with no check, so two nodes with other services compute the same state.

### <a id="decision-105"></a>Decision 105: The failure replies of `embed` and `ann` use the base codes, and every reply must be plain data

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Replaces | The failure codes of the former rules SP-3 and SP-4 of the [specification](specification.md), the failure reply `[false, code, detail]` of [decision 57](#decision-57), `MirrorUnavailable` of [decision 58](#decision-58), and `OutputTooLarge` of the DR-114 adaptation of [decision 89](#decision-89) |
| Related | [Decision 104](#decision-104), [decision 116](#decision-116), DR-114 item 4 and DR-135 item 10 of the base |

**Base facts.**

- DR-114 item 4 gives the codes `EXT_BAD_ARG`, `EXT_FAILED` and `EXT_OUTPUT_TOO_LARGE` (DR file, lines 12840-12852, `96e0edbd7:interpreter/system_processes.rs:673-678`).
- Their messages are fixed: "<process>: invalid argument", "<process>: external service failed" and "<process>: external output exceeds the record room" (`96e0edbd7:interpreter/system_processes.rs:717-723`).
- DR-135 item 10 applies always (DR file, lines 17706-17715). Play replaces a reply that is not plain data with the paid `EXT_FAILED` reply (`native_played_reply`, `96e0edbd7:interpreter/system_processes.rs:731-753`).

**Statement.**

- A failed check of the arguments or of consensus state gives `EXT_BAD_ARG`.
- A service that fails or gives a bad answer gives `EXT_FAILED`.
- A reply past the record room gives `EXT_OUTPUT_TOO_LARGE`.
- `rho:lang:vector` keeps its codes, because it calls no service (rule SP-2).

**Basis.** [Decision 97](#decision-97).

**Reason.** One failure vocabulary serves every external service of the node.
A fixed message never carries the text of the provider, because "provider errors can echo masked keys" (`96e0edbd7:interpreter/system_processes.rs:670-672`).

### <a id="decision-106"></a>Decision 106: A persistent send to `embed` or `ann` fails at the fire, as rule P2 of the base does

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force. On `ca-canary`, which has no rule P2, [decision 161](#decision-161) aborts the send at the send again |
| Replaces | The clause A21 of [decision 32](#decision-32) and of rule SP-1 for the body references 236 and 237 |
| Related | [Decision 104](#decision-104), DR-114 and DR-132 of the base |

**Base facts.** Rule P2 raises `SystemProcessShapeError` for a persistent send to a recorded process (`96e0edbd7:interpreter/reduce.rs:1295-1311`, DR file, line 12892).
It runs at the fire in native execution, before any service call.
`is_native_recorded_op` already holds the body references 236 and 237 (`96e0edbd7:interpreter/system_processes.rs:632-652`).

**Statement.**

- Rule A21 no longer judges `embed` and `ann`, so `check_persistent_send` lets a persistent send to them pass (`96e0edbd7:interpreter/reified/system_channels.rs:142-160`).
- Rule A21 keeps its abort at the send for the other Reified operations. The base has no rule for a persistent send to a process that is not recorded.
- DR-132 calls that loop a defect, and it leaves the loop as it is (DR file, lines 17156-17165).

**Basis.** [Decision 97](#decision-97).

**Reason.** The base already fails a persistent send to every recorded process, before any service call.
A second rule for the same send would give two errors for one fault.

### <a id="decision-107"></a>Decision 107: The seal of a re-stored record resolves with the region price (DR-135 R4)

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Amends | The re-store of a peeked record in the DR-101 adaptation of [decision 89](#decision-89) |
| Related | [Decision 45](#decision-45), DR-101 and DR-135 R4 of the base |

**Base facts.** `produce_peeks` resolves the residue seal with `.with_price(budget.region_price())` (`96e0edbd7:interpreter/reduce.rs:1641-1659`, DR file, lines 17648-17655).

**Statement.** `Introduction::for_record` adds the same price (`96e0edbd7:spaces/record.rs:1535-1549`).
Its doc comment claims parity with `produce_peeks`, and the price makes the claim true.

**Basis.** [Decision 97](#decision-97), with the words of decision 45: "Re-store as the host (Recommended)" and "Apply everywhere (Recommended)".

**Reason.** The resolved region must equal the region that the deployment opened, and a second registration of one identity must carry the same authority.
So without the price, a re-store of such a record in the same deployment can fail with `EventIdentityConflict`.
This is finding F10 of the C4 arbitration, and it is an inference.

### <a id="decision-108"></a>Decision 108: The N4 row `n4_concurrent_space_blocks_agree` returns

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Amends | [Decision 84](#decision-84), which disabled the row |
| Related | [Decision 82](#decision-82), DR-116, DR-119, DR-134 and DR-135 of the base |

**Base facts.** The facts of Casper that [decision 82](#decision-82) fitted changed:

- DR-116 item 8 counts offered envelopes in the fallback (DR file, lines 13323-13325, `96e0edbd7:block_creator.rs:2863-2867`).
- DR-134 item 9 puts several offers in one block (DR file, line 17418).
- DR-135 lets owners fund their stored processes (DR file, line 17562).
- DR-116 removed the error of the envelope buffer (`96e0edbd7:interpreter_util.rs:2254-2262`).

**Statement.** The row runs again in `casper/tests/reified/n4.rs`, and it probes these facts on the merged tree.
Decision 108 changes no Casper source file.

**Basis.** [Decision 97](#decision-97). The record of decision 84 says that the row "can return with the merge of that branch" ([verification 34.10](verification.md#3410-the-revert-of-the-dr-119-backport)).

**Reason.** The defects that disabled the row are fixed in the base, so the row can check the agreement of concurrent space blocks again.

### <a id="decision-109"></a>Decision 109: Observers get no VectorDB services, as observers of the base get the no-op Chroma service

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force. On `ca-canary`, `docker/shard.yml` gives no node a Chroma environment ([decision 162](#decision-162)) |
| Amends | The environment of the nodes in [decision 61](#decision-61) |
| Related | [Decision 98](#decision-98), [decision 113](#decision-113), [decision 114](#decision-114) |

**Base facts.** `for_observer` disables the services of an observer "for security", and it gives the observer the no-op Chroma service (`external_services.rs:43-53`).
`for_node_type` chooses by the validator key (`external_services.rs:69-81`, `node/src/rust/runtime/setup.rs:465, 487`).

**Statement.** Only a validator installs `node_services()`.
An observer installs the unavailable services, so it has no embedder, no mirror and no writer (`96e0edbd7:node/src/rust/runtime/setup.rs:1017-1020`).
An observer never plays, so it never publishes ([decision 98](#decision-98)).
The read-only node of `docker/shard.yml` keeps no mirror database.

**Basis.** [Decision 97](#decision-97).

**Reason.** The base disables the external services of an observer "for security".
An observer never plays, so it has no use for an embedder or a mirror.

### <a id="decision-110"></a>Decision 110: Bare floats keep the forms of the base

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Replaces | [I-7](#i-7), and the sentence "A bare float needs a digit after its dot" of the [syntax contract](syntax-contract.md) |
| Related | [Decision 23](#decision-23) |

**Base facts.** `preprocess_floats` accepts `5.`, `5.e3` and `.5` (`compiler/compiler.rs:18-51, 99`).
The vector `test-vectors/ordinary-float-forms-v1.json` was captured at `702496775`, and it records these forms as `ok`.

**Statement.** The node keeps `preprocess_floats`, so every float form of the base stays valid.
The planned retirement of I-7 at the final parser pin is dropped.

**Basis.** [Decision 97](#decision-97).

**Reason.** The base accepts these forms, and a deploy that is valid on the base must stay valid here.

### <a id="decision-111"></a>Decision 111: The racing tests also run on a current-thread runtime, as the base does

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Amends | [Decision 93](#decision-93) (`RACING_WORKERS`, `rholang/tests/reified_native_spaces.rs:690`), and the restatements of the rules DT-3 and DT-5 and the row N9 |
| Related | DR-132 of the base |

**Base facts.** The properties P-1 and P-6 run on a current-thread runtime and on runtimes with 2 and 8 workers.
The sources are the DR file (lines 17145-17156), `96e0edbd7:random_candidate_order.rs:690-699` and `96e0edbd7:owner_replay.rs:516`.

**Statement.**

- Each racing test runs on the runtimes `[0, 2, 8]`, where 0 is the current-thread runtime.
- Every run replays its own record.
- No test depends on the current-thread runtime to pass.

**User's words.** "Add it, as base (Recommended)". The recommendation was the main session's.

**Reason.** The current-thread runtime adds one more schedule to the runs.
No test depends on it, so the reason of decision 93 still holds: consensus must hold for every interleaving.

### <a id="decision-112"></a>Decision 112: The Reified syntax uses protobuf fields, as the base carries its new syntax

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force. Merge 2 implemented it ([decision 120](#decision-120)). On `ca-canary`, [decision 155](#decision-155) moves two field numbers and six scores, and no root of an ordinary program changes |
| Replaces | [Decision 18](#decision-18) |
| Amends | [Decision 6](#decision-6) (its fixture commit), [decision 15](#decision-15), [decision 21](#decision-21), [decision 22](#decision-22), [I-8](#i-8) and [I-14](#i-14) |
| Retires | [I-20](#i-20), in merge 2 |
| Related | [Decision 121](#decision-121), DR-135 item 12 of the base |

**Base facts.** The base adds protobuf fields for its syntax (`RhoTypes.proto:48-49, 73`, commit `d367bc11a`).
Every state root then changes once (DR-135 item 12).
That commit changed `empty_state_hash_fixed` and called the change "a coordinated state-format upgrade".

**Statement.** The Reified syntax leaves the marker tuples and takes protobuf fields.
The question named the `casper/src` change of `empty_state_hash_fixed`, so the answer approves that edit.
A Plan agent designs the change, and [decision 120](#decision-120) settles its open points.

**User's words.** "Protobuf fields, as base".

**Reason.** The base carries its new syntax in protobuf fields and accepts one change of every state root.
The same form gives the Reified syntax the encoding rule of every other syntax of the node.

### <a id="decision-113"></a>Decision 113: `embed` and `ann` exist only in a `chromadb` build, and the VectorDB space type exists in every build

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Replaces | The clause "Both exist in every build" of [decision 57](#decision-57), and the former rule MR-7 of the [specification](specification.md#10-the-chromadb-mirror) |
| Related | [Decision 52](#decision-52), [decision 109](#decision-109) |

**Facts.**

- The only embedder of `embed` is SBERT from `rust-bert`, and the only index of `ann` is the Chroma mirror.
- Both crates come only with the feature `chromadb` (`rholang/Cargo.toml:100`).
- The base registers its Chroma processes only with the feature (`interpreter/rho_runtime.rs:1345-1346, 1436-1437`).

**Answer to "why not".** The main session had two reasons for every build: a replay never calls a service, and the mock suite ran by default.
These reasons do not justify a divergence from the base.

**Statement.**

- The registration of `embed` and `ann` and their channel rows depend on the feature (`P6_PROCESSES`, `reified/system_channels.rs:458-463`).
- The VectorDB factory, its exact queries, the query param `ids=` and its config stay in every build.
- The tests of `embed` and `ann` need `--features chromadb`.

**User's words.** "I don't quite follow. If embed and ann are chroma-specific then shouldn't they be gated behind its feature flag? If not, why not? Also, the VectorDB Reified RSpace type is not coupled with ChromaDB and it, itself, should not be gated by the chroma feature flag."

**Reason.** The two processes need the crates of the feature, as the Chroma processes of the base do.
The VectorDB space type needs neither crate, so it stays in every build.

### <a id="decision-114"></a>Decision 114: The mirror is an oracle store with no repair, as the oracle mode of File I/O

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Replaces | The reconciler sentence of [decision 58](#decision-58), the watermark of the reply of `ann` in [decision 57](#decision-57), the reconciler spawn of [decision 61](#decision-61), the reconciler answer of [decision 66](#decision-66), and the reconciler example of [decision 70](#decision-70) |
| Retires | The reconciler, the watermark, the dirty marks of the writer and the channel registration of the former rules MR-4 to MR-6 |
| Related | [Decision 98](#decision-98), [decision 109](#decision-109), [decision 115](#decision-115), DR-114 of the base |

**Facts.**

- The oracle mode of the File I/O FIPS lets a node own its store. The other nodes check the processing, not the accuracy (`2026-02-06-File-IO.md:35-37`).
- The FIPS defers the sync mode (`2026-02-06-File-IO.md:39-44`).
- The File I/O code of the base undoes no file content after a failure or an orphan, in either mode. Only the descriptor table rolls back (`io/handle_table.rs:915-919, 1041-1054`).
- DR-114 runs the Chroma writes in play only, and "Nothing external is undone on rejection or orphaning" (DR file, lines 12801 and 12959-12961).
- The prediction-markets paper asks for a non-repudiable commitment, not replicated determinism (`prediction_markets_cost_accounted_rho_20260629.tex:354-389`).

**Statement.**

- Only a play writes the mirror ([decision 98](#decision-98)), and nothing repairs it.
- The writes of failed deploys, dry runs and dropped blocks stay, and the records of other proposers never arrive.
- Retired: the [reconciler](glossary.md#reconciler) (former rule MR-5, `mirror_reconciler.rs` and its spawn in `node/src/rust/runtime/setup.rs`).
- Retired: the [watermark](glossary.md#watermark) (former rule MR-6, and the last field of the reply of `ann`).
- Retired: the [dirty marks](glossary.md#dirty-collection) of the writer, and the channel registration that only the reconciler read (former rule MR-4).
- A batch that finds the queue full, or that fails after its attempts, is dropped.
- Kept: the bounded queue of the writer, its attempts, and the rule of decision 58 that a publication never waits (rule MR-4).

**Code.** The line `pub mod mirror_reconciler;` stays as a comment with a restore note, and the file stays ([decision 120](#decision-120)).

**Model.** `ChromaMirror.tla` retires `ReconciledEqualsFinalizedView` and `WatermarkHonest` with their controls `OrphansKeptUnsafe` and `WatermarkAfterFailureUnsafe`.

**User's words.**

- "Model external service integration like Chroma DB after Mike's File I/O FIPS and implementation and any related publications (../publications/). If the desired behavior is not clear from the File I/O API, then ask again."
- "Oracle, no repair (Recommended)". The recommendation was the main session's.

**Reason.** The File I/O FIPS and DR-114 give one rule for an external store: play writes it, and nothing undoes the write.
The mirror is such a store, and only the query param `ids=` turns its advice into a decision, so consensus needs no repair.

### <a id="decision-115"></a>Decision 115: The reply channel of `embed` and `ann` stays first, as the File I/O sugar requires

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Amends | None. It confirms rule SP-1 of the [specification](specification.md) |
| Related | [Decision 57](#decision-57), [decision 114](#decision-114), [decision 116](#decision-116) |

**Base facts.**

- The user call form of File I/O puts the reply channel first.
- The desugaring of a send-receive puts the temporary name first: "x <- name!(args) becomes new temp in { name!(temp, args) | x <- temp }" (`p_input_normalizer.rs:187`).
- A method send puts the temporary name first and the method literal second (the `SourceDesc::SM` form of the parser).
- The native File I/O layer takes its acknowledgement last (`io/handler_trait/dispatch.rs`, `File.rho` and the signature table of DR-114).
- Only genesis uses that layer, because `eval_new` filters the `rho:io:fs:native:` names from user deploys (`io/mod.rs:94-108`, `interpreter/reduce.rs:1651-1674`).

**Statement.** `embed` and `ann` are user processes, so rule SP-1 stays: the reply channel comes first.
The reply shapes `[true, ...values]` and `[false, code, msg]` of the base stay (`io/response.rs:1-6`).
The evidence is in pgmcp note 25265 (items 1 and 2), and the plan of the mirror cluster confirms it.

**User's words.** "Settle design decisions about external services like chroma db with the file i/o api everywhere possible"

**Reason.** A user program calls `embed` and `ann` with the same call forms as the user calls of File I/O.
Those forms put the reply channel first.

### <a id="decision-116"></a>Decision 116: `embed` and `ann` keep their own handlers and take the DR-114 contract from one helper of the base

| Field | Value |
|---|---|
| Date | 2026-10-27 |
| Status | In force |
| Amends | The mechanism clause of [decision 104](#decision-104). The behavior of decision 104 stays |
| Related | [Decision 105](#decision-105), [decision 115](#decision-115), DR-114 of the base |

**Base facts.**

- The File I/O handlers keep state (`FsProcesses`), their own closures and their own dispatcher (`fs_handlers_to_definitions`, `interpreter/rho_runtime.rs:1469-1475`).
- They are not in `is_native_external_process`.
- `embed` and `ann` keep state in the same way.
- The checks of `ann` in play need the Reified runtime and its agent, and `SystemProcesses` has no Reified runtime (`interpreter/system_processes.rs:955-969`).
- So the driver `native_recorded_call` of the base cannot serve them.

**Statement.** The two processes keep their closures and take the contract of DR-114:

- the check of the arity
- in replay, `BugFoundError` for an empty record and for a reply that is not plain data
- in replay, the delivery of any other record, with no check of consensus state
- in play, the checks, the service call, `native_played_reply` and the codes of [decision 105](#decision-105).

**Mechanism (option A1).** A new helper of the base, `native_replayed_reply`, holds the two checks of replay (`96e0edbd7:interpreter/system_processes.rs:758-776`).
`native_recorded_call` and the two Reified handlers call it.
The codes `EXT_BAD_ARG` and `EXT_FAILED` and the helper `native_failure_reply` become `pub(crate)`.
`is_native_external_process` keeps its Reified exclusion, with a new reason (`96e0edbd7:interpreter/system_processes.rs:656-668`).

**User's words.** The directive of [decision 115](#decision-115), with [decision 97](#decision-97).

**Reason.** The File I/O processes show the form of the base for processes with state: their own handlers.
One shared helper gives the two Reified handlers the exact replay checks of the base.

### <a id="decision-117"></a>Decision 117: A positional failure after a random pick stages the operation again in DR-75 order (R-A)

| Field | Value |
|---|---|
| Date | 2026-10-28 |
| Status | In force |
| Related | [Decision 37](#decision-37), [decision 92](#decision-92), [decision 94](#decision-94), [decision 102](#decision-102), [decision 118](#decision-118) |

**User's words.** The user answered question Q-102-3 three times:

1. "Why is it that the base branch does not model similar behavior? Is it that the behavior does not need to be modeled? Answer me and ask the question again."
2. "If it is a guarded join, why not take the elements of the join as they arrive to maximize throughput?"
3. "Go with your recommendation so-long as it maximizes parallelism/concurrency, throughput, and minimizes blocking time. Otherwise, go with the option that does. F1r3node is inherently concurrent and maximizing parallelism/concurrency and throughput and minimizing blocking time and ultimately time-to-completion are first-class design and architectural concerns. Never serialize or oversimplify a solution for convenience, but keep solutions minimalistic while achieving their goals. These are not paradoxical as Occam's Razor states solutions should be kept as simple as possible but no simpler!"

**Base facts.**

- An operation of the base pays its introduction before the search (`RejectedIntroduction`, `96e0edbd7:rspace++/src/rspace/replay_rspace/native_directive.rs:168, 262`).
- A refused guard tries the next continuation (`96e0edbd7:space_matcher.rs:357-360`).
- A store of the base has no bound and no later charge, so it cannot fail. Replay checks `Stored` with E3-a (`96e0edbd7:native_candidate.rs:60-63`).
- So the base has no positional failure.

**Reified facts.**

- Bounded collections (the VectorDB capacity and the cell) and theory leases (TH-9) can fail a staging.
- [Decision 92](#decision-92) then commits only the anchor (`prepare_failure`, `96e0edbd7:spaces/generic.rs:4437-4462`).
- In production, only a guarded join in a bounded VectorDB space can fail in this way, after a pick among tied scores.

**Statement.**

- A [positional failure](#terms-used-in-this-register) is `CellOccupied`, `CapacityExceeded` or `NestedCommitGuard` (`spaces/errors.rs:261-265`).
- When a staging after a random pick fails with a positional failure, play stages the operation again in DR-75 order.
- That staging commits, or it fails with its own error through `prepare_failure`.
- The replay already stages an operation without a recorded pick in DR-75 order. So the retry needs no new rule in replay (S5 of [decision 119](#decision-119)).

**Comparison by the criteria of the user.**

- R-B (DR-75 order for the score ties of guarded joins) fixes the order of ties. Concurrent guarded joins then pick the same record and conflict at merge.
- The guard search of [decision 37](#decision-37) grows with the product of the candidate counts, and it has no phlo charge (DR-131).
- That search runs under the space token `C(sid)` in play and in replay ([decision 94](#decision-94)). So it adds blocking time to every deploy of the space.
- R-A keeps the random picks, adds one staging only after a positional failure, and adds no work to replay.

**Kept.** The guard rule of decision 37 stays at P12 (pgmcp note 25365).

**Reason.** R-A meets the criteria of the user best: it keeps concurrent picks apart, and it adds work only on a rare failure path.

### <a id="decision-118"></a>Decision 118: The throughput rule of decision 117 also decides the join rules of decision 103

| Field | Value |
|---|---|
| Date | 2026-10-28 |
| Status | In force |
| Amends | [Decision 103](#decision-103): the fact of the base "the pass never retries the incoming datum at a later position" is not a Reified rule |
| Replaces | Option A of the arbiter for question Q-103-3, and the comment-out of the set cascade by the arbiter (question Q-103-4) |
| Related | [Decision 50](#decision-50), [decision 117](#decision-117), [decision 119](#decision-119) |

**Statement.**

- Kept: the retry of the incoming datum at each of its positions (rule JN-9), rule JN-14 and invariant V26 as a whole.
- Kept: the set cascade (rule JN-10).
- Each kept mechanism removes a pending match that would block a waiter.
- Adopted from the base: a persistent entry is never claimed, so it can bind several positions (`96e0edbd7:space_matcher.rs:452-460`). This rule adds fires.
- Replay: the repeated collections of a join replay with the same deterministic lists of E1.

**User's words.** Words 3 of [decision 117](#decision-117).

**Reason.** Each kept mechanism fires a match that would otherwise wait, so it adds throughput and removes blocking time.
The base rule for persistent entries also adds fires.

### <a id="decision-119"></a>Decision 119: The design of decisions 102, 103 and C4 takes the changes of the arbiter

| Field | Value |
|---|---|
| Date | 2026-10-28 |
| Status | In force |
| Related | [Decisions 99 to 103](#decision-99), [decision 111](#decision-111), [decision 117](#decision-117), [decision 118](#decision-118) |

**Fix of the blocking defect G1.**

- `class_candidates` puts the representative first (`join.rs`), and a fire of width 1 dispatches only the first result (`96e0edbd7:spaces/generic.rs:2524-2597`).
- A COMM names its produces as a sorted set (`event.rs:56-61`), so replay cannot find a random representative.
- Rule: every member, the representative included, takes its place in DR-75 order, and the fire dispatches the first.
- The rule goes into `join.rs`, so the PathMap store gets it too. Rule ST-5 is restated.

**Reductions.**

- S1: `recorded_comms` and `admits` also serve native replay, with one query for the end of the record.
- S2: one method of a base trait, with a default body, returns an `Option`. The record holds no identities of refusals.
- S3: the E3-a check of the base, word for word. The risk K6 of the design plan, the proof `stored_check_sound` and the invariant `StoredIsHonest` are dropped.
- S4: one shuffle for each pick with `rand::rng()`, with no seed and no rank.
- S5: the replay half of R-A needs no new rule.
- S6: the model M1 of the design plan is dropped.
- G7: `select_slot` maps `Unavailable` to `None`.

**Gaps to close.**

- G2: [decision 118](#decision-118) restates it. V26 stays whole, and its bounds count the persistent records at several positions.
- G3: the lane window takes the incoming datum first.
- G4: a test of a persistent loop.
- G5: peeks under Rule E with two waiters.
- G6: a scenario of `SpaceReplayOrder.tla` for the risk K8 of the design plan.
- G8: the cost.
- G9: a theory as a veto in joins.
- G10: the case of the cell, which is empty.

**Open points that the base decides.**

- Q-102-1: DR-75 order for the members of a list and for ties.
- Q-102-2: random picks.
- Q-C4-1: the anchor first for a deviation job, and the scenario for K8.
- Q-103-1: the incoming datum first, then the head order.
- Q-103-2: rule R6 in every mode.

**Tests.**

- the runtimes `[0, 2, 8]` of [decision 111](#decision-111)
- the analog of the test F7 of DR-129: a vetoed bag join on `[c, c]` restores every datum, in 64 runs
- the analog of the racing test of DR-132
- the analog of the test F6 of DR-129, with a check that it is not vacuous
- in that test, each random family shows at least 2 picks, and each head-only family shows exactly 1
- a negative test with a forged `Stored`
- equal charges, and run counts with bounds on the misses.

**Basis.** [Decision 97](#decision-97). The main session checked each load-bearing claim of the arbiter on the tree (pgmcp note 25284).

**Reason.** The defect G1 blocks the replay of a random set member, so its fix is required.
The reductions remove parts of the design that the base already provides.

### <a id="decision-120"></a>Decision 120: The open points of decision 112 follow the base

| Field | Value |
|---|---|
| Date | 2026-10-28 |
| Status | In force |
| Related | [Decision 112](#decision-112), [decision 114](#decision-114), [decision 121](#decision-121) |

**Statement.**

- O-1, the transport of params: an `Expr` arm `e_params_body = 45` of the type `SendParams`. Only the reducer writes it, for factories and handles. An internal PARAMS tuple would keep marker code live.
- O-2, Reified forms in patterns: the normalizer rejects them, as the base rejects its cost syntax in a pattern (`pattern_guard.rs:1-78`). No source of the 44 rows of the corpus has such a form in a pattern.
- The forms of O-2 are a use block, a free theory, params on a send, a bind with a query and an annotated name declaration.
- O-3, the estimate: params take the size rule of the datum (`96e0edbd7:estimate.rs:1707-1730`), and a query takes the rule of its bind (`96e0edbd7:estimate.rs:1847-1878`). The escape check runs on their names, and the present classes stay.
- O-4: `Send` gets no `reserved 4;`. The statement changes no byte, and no rule asks for it.
- O-5, the branch of `new`: `eval_new` runs the fs-native filter of the base on every `new`. Then it branches to `eval_new_space` for an annotated `new`.
- The base filters every `new` "so user code cannot bypass Fs.rho's sandbox" (`interpreter/reduce.rs:1651-1674`). Today `eval_new_space` resolves URIs through `allocate_new_bindings` without the filter (`96e0edbd7:reducer_hooks.rs:1046-1055`). A test proves that an annotated `new` with an fs-native URN fails.

**Captures.** R0 is the merged working tree right before the edits of decision 112, and R1 is the same tree after them.
No other edit comes between the two captures.
The precedent is `reified-queue-parity-v1.json`, which records `"captured_at_revision": "merge of 702496775"`. So the merge commit does not have to come first.

**The retirement of the mirror reconciler.** The line `pub mod mirror_reconciler;` stays as a comment with a restore note, and the file stays (option R2).
This follows the user rule "Never "disable" code by deleting it!".

**Order of work.** The protobuf change comes after the other merge decisions, as one block.
Then R0 holds every other change, and the masked comparison of the v1 and v2 vectors shows only the effects of decision 112.
Before that block, a change that alters a vector captures it again in place, as the merge did.
[Decision 121](#decision-121) decides item B-1 of the plan.

**Basis.** [Decision 97](#decision-97).

**Reason.** The base already answers each open point with a mechanism of its own, so the protobuf change needs no new rule.

### <a id="decision-121"></a>Decision 121: Decision 112 also changes two Casper source files beyond the constant

| Field | Value |
|---|---|
| Date | 2026-10-28 |
| Status | In force. [Decision 141](#decision-141) removes the old text of its edits |
| Amends | [Decision 112](#decision-112), which approved only the change of `empty_state_hash_fixed` in `casper/src` |
| Related | [Decision 70](#decision-70), [decision 120](#decision-120) |

**Statement.**

- `casper/src/rust/util/rholang/costacc/vault_payer.rs`: `single_private_name` adds `&& par.use_blocks.is_empty()`.
- The test of the base lists every field of `Par`, its own new fields included (`cost_signed_terms`, `cost_stacks` and `conditionals`). Without the line, a `Par` with one private name and a use block would become a valid payer.
- `casper/src/rust/util/rholang/costacc/direct_wallet_funding/execution/gate/tests.rs`: the literals of `Send` (line 910), `ReceiveBind` (lines 922-930) and `New` (lines 939-947 and 1094-1102) name the new empty fields. Then the Casper tests compile.
- No other file of `casper/src` changes, except for `empty_state_hash_fixed` ([decision 112](#decision-112)).
- Each edit keeps the old text as a comment with a "Changed by decision 112" note.

**User's words.** "Approve both edits (Recommended)". The recommendation was the main session's.

**Reason.** The test of the base asks for every field of `Par`, so a new field needs its line.
The literals of the test name every field, so the tests compile only with the new fields.

### <a id="decision-122"></a>Decision 122: The open points U1, U4 and U5 of C4 follow the base and dev

| Field | Value |
|---|---|
| Date | 2026-10-29 |
| Status | In force |
| Related | [Decision 90](#decision-90), [decision 91](#decision-91), [decision 92](#decision-92), [decision 100](#decision-100), [decision 117](#decision-117), [decision 119](#decision-119), [decision 123](#decision-123) |

**Base facts** at `702496775`. The snapshot S_r of a row r is the owner ledger at the budget start of r.

- B1: a row tests its candidates in the random order of play. An item failure at S_r is a miss. A refused tuple is recorded, and the search tries the next continuation (`NativeOwnerRefusal.tla:46-62`, `96e0edbd7:rspace/accounting.rs:243-272` and `96e0edbd7:native_runtime/operations.rs:364-365`).
- B2: a refused consume waits (`96e0edbd7:ops_consume.rs:168-170`).
- B3: a COMM removes its matched data in the same locked operation (`96e0edbd7:ops_produce.rs:330-333`).
- B4: replay is a function of the record. It follows the recorded pick (`96e0edbd7:ops_produce.rs:402`, DR-129), and it reads no live ledger (`NativeOwnerRefusal.tla:85`). Its Stored check skips the continuations that can veto (E3-a, `96e0edbd7:rspace/match.rs:26-33`).

**Statement.**

- U1 is option K of the arbiter, by B3. The retire group of the actual fire commits in the transaction of the fire, right after the fire row. A refused retire parks inert ([decision 100](#decision-100)).
- U4 is option (B) of the arbiter, the finish with no mark, by B4. After a deviating row, play finishes with the same function of the actual receipt that replay computes.
  - Where the plan stages nothing more after the actual outcome, play ends with the return of the plan.
  - Where the plan would stage more, play stops. It builds the re-issue as replay builds it at the stage call that answers `RecordEnded`.
- CE1 of [decision 92](#decision-92) decides every anchor. Rule CR-19 applies to a re-issue that a stop creates, because the first row of that re-issue is not unique to its job.
- U5 is yes, by the replay half of [decision 117](#decision-117) and by [decision 91](#decision-91). R-A also applies to `SeqConcurrent` after a random pick. The abort of a seq space stays.
- U2 stays option (a) ([decision 90](#decision-90)). U3 stays option (i), as in the base (`96e0edbd7:space_matcher.rs:452-460`).
- The base rules reject three options:
  - re-planned rows in the same transaction after the deviating row, because they need a resumption of the plan, and the plan code is straight-line
  - end anchors, because they add one COMM to each transaction
  - a replay probe, because it is unsound when the job commits nothing.

**Process.** A Plan agent writes the plan of C4. An independent arbiter checks each version of the plan before the implementation starts.

**User's words.** For U1: "What is the closest behavior on dev or feature/cost-accounted-rho? If there is similar behavior, align with it!" For U4: "… align with dev and feature/cost-accounted-rho, all the edge cases should already be modeled!" For U5: "… align with dev and feature/cost-accounted-rho!" Then: "Align everything related to casper/consensus as closely as possible with dev and feature/cost-accounted-rho, there should be no need to reinvent the wheel!"

**Basis.** [Decision 97](#decision-97). The evidence is pgmcp note 25521.

**Reason.** The base already models each case. B3 decides U1, B4 decides U4, and decisions 117 and 91 decide U5. So C4 needs no new mechanism for these points.

### <a id="decision-123"></a>Decision 123: Consensus behavior that Reified needs comes from dev and base code behind traits

| Field | Value |
|---|---|
| Date | 2026-10-29 |
| Status | In force. On `ca-canary`, the native replay that it names does not exist ([decision 156](#decision-156)) |
| Related | [Decision 108](#decision-108), [decision 112](#decision-112), [decision 121](#decision-121), [decision 122](#decision-122) |

**Statement.**

- The owner checks, the refusal records, the candidate order, and the Stored and refusal checks of native replay come from base functions behind traits.
- Native RSpace and the Reified disciplines then run the same code. Native behavior stays identical, and the existing base tests and models show it.
- The targets are these base functions:
  - the produce and consume searches with their admissions (`ops_produce.rs`, `ops_consume.rs` and `MatchAdmission`)
  - the commit steps (`process_match_found`)
  - the replay selection (`native_candidate.rs` and `native_candidate/selection.rs`).
- The comments of the Reified copies in `space_play.rs` and `native_session/space.rs` say that they mirror these functions. These copies call the generalized code instead.
- A Reified-only mechanism stays only where no base trait can carry it, with its reason. The finish after a deviating row ([decision 122](#decision-122)) is the expected case.
- No consensus source file changes beyond [decision 112](#decision-112) and [decision 121](#decision-121). No consensus test changes unless Reified needs the change. The offer to restore the alternating proposers of the N4 chain row ([decision 108](#decision-108)) is withdrawn.

**User's words.** "you seem really invested in casper / consensus for some reason, even though it has very little to do with reified rspaces; if you are insistent on doing things with casper / consensus, then you should work on generalizing the dev / feature/cost-accounted-rho behavior with traits and reusability patterns!"

**Basis.** [Decision 97](#decision-97).

**Reason.** One code path for native and Reified rows keeps their behavior equal by construction. The base tests and models then check the shared code, and no Reified copy can drift from it.

### <a id="decision-124"></a>Decision 124: The determinism rules state record and replay, as the base does

| Field | Value |
|---|---|
| Date | 2026-10-29 |
| Status | In force. On `ca-canary`, the rigged log of the deploy takes the place of the journal in its rules ([decision 156](#decision-156)) |
| Amends | The rules DT-1, DT-4 and DT-7 of the [specification](specification.md) and the control SC-18 of the [security document](security.md), for racing evaluation |
| Related | [Decision 89](#decision-89), [decision 92](#decision-92), [decision 93](#decision-93), [decision 111](#decision-111), DR-132 of `feature/cost-accounted-rho` (commit `97d020154`) |

**Base facts** at `702496775`.

- The consensus proposal: "Under the random pick, two honest executors can reach different roots. Since 2026-10-13, §7 therefore records and replays (§7.1)." (`docs/casper/theory/cost-accounting-consensus-proposal.md:706`)
- DR-132: "The record decides every order-dependent choice: the DR-113 grants, the DR-114 room race and the DR-129 pick." (`docs/casper/theory/cost-accounting-decision-records.md:16833-16834`)
- Theorem 4 of DR-132: "All replay schedules of one journal and one term reach the same verdict." (`docs/casper/theory/cost-accounting-decision-records.md:16975-16976`)

**Statement.**

- Racing play decides which entries each operation sees. The journal of the deploy records that interleaving ([decision 92](#decision-92)), and native replay makes each choice of play again.
- Rule DT-1 holds for the entries that an operation sees. No such choice depends on the order of a list in memory, on the order of a hash map, or on the timing of threads.
- Rule DT-4: the cost of a deploy is a function of the deploy, its pre-state and its journal. Replay of the journal reproduces that cost (rule NE-3).
- Rule DT-7: for one journal, a restarted node pays what a node without a restart pays, and both reach the same root.
- Control SC-18: every choice of a space depends only on the entries that it sees and on the deploy. Replay makes each choice of play, whatever its timing. The test `space_racing_replay_agrees_with_play` joins the evidence of the control.
- No failure closes the epoch of a replay session. A failed operation ends with its own error, and a waiter of its row parks as a counted waiter of the base stall rule. A forged record ends the replay with `Incomplete` or `Stalled`.
- [Decision 93](#decision-93) restates the rules DT-3 and DT-5 for racing evaluation. [Decision 89](#decision-89) retires the host-work sentences of the rules DT-4, DT-5, DT-7 and NE-2, and the host-work row of Table 12.

**Measured.** Two plays of one deploy from one pre-state can reach different roots in this branch too.
Block 2 of the stored PathMap family runs a take on the prefix `a` and a store on the path `[b, 3]`.
These operations are two transactions of one space.

In 20 diagnostic runs of `space_lazy_attach`, the warm play and the cold play reached different roots in some runs.
The roots differed exactly in the runs where the two plays did not log the same events in any order.
The deliveries were the same in every run, and every play certified.
The evidence is in pgmcp notes 25608, 25618 and 25622.

**Basis.** [Decision 97](#decision-97).

**Reason.** The base already models racing determinism by record and replay. So the determinism rules state the same model, and Reified adds no mechanism for it.

### <a id="decision-125"></a>Decision 125: A legacy replay test that fails is restated at the step where it fails

| Field | Value |
|---|---|
| Date | 2026-11-01 |
| Status | In force. [Decision 141](#decision-141) removes the commented test |
| Amends | None. It sets when a legacy test moves to native replay under [decision 90](#decision-90) |
| Related | [Decision 69](#decision-69), [decision 90](#decision-90), [decision 118](#decision-118) |

**Statement.**

- Merge 2 restates a test of the legacy replay modes at the step where the test fails.
- That step moves the test to native replay through the harness of `rholang/tests/support/native.rs`, or it retires the test.
- The harness has the functions `native_play`, `certify` and `assert_reproduces`.
- The modes `SpaceMode::Replay` and `SpaceMode::Reporting` stayed unchanged until [decision 90](#decision-90) (C6, step D) retired them.
- The test `pathmap_replay_equal` of `rholang/tests/reified_pathmap.rs` now certifies each PathMap case through native replay.
- The test `join_seams_keyed_differential` of `rholang/tests/reified_join_props.rs` stays as a comment, under a label that names this decision.

**User's words.** "Restate when they fail (Recommended)". The option read: a legacy replay test that fails is restated at the step where it fails (native replay, or retired).

**Reason.** Merge 2 retires the legacy modes anyway, so a test that fails there takes its planned restatement at once.
The legacy modes then need no repair.
The golden vector and the stored logs of `join_seams_keyed_differential` predate [decision 118](#decision-118), and its replay half needs a mode that merge 2 retires.

### <a id="decision-126"></a>Decision 126: Behavior that varies by space kind goes through trait interfaces

| Field | Value |
|---|---|
| Date | 2026-11-01 |
| Status | In force |
| Amends | None |
| Related | [Decision 123](#decision-123), [decision 127](#decision-127), [decision 128](#decision-128), [decision 134](#decision-134) |

**Statement.**

- Behavior that varies by space kind goes behind a method of an existing trait.
- The method has a default for the common case and an override for each kind that differs.
- A new trait comes only when no existing trait can carry the variation. `RowEnd` of [decision 134](#decision-134) is such a trait.
- New code in a shared layer names no space kind and adds no branch on a kind.
- The shared layers are `rspace++/src`, `casper/src`, the native runtime under `rholang/src/rust/interpreter/accounting/` and the shared engine in `spaces/generic.rs`, `spaces/join.rs`, `spaces/record.rs`, `spaces/counter.rs` and `spaces/settle.rs`.
- The existing traits are these:
  - `OuterStore` and `Discipline` in `spaces/generic.rs`
  - `JoinSource` in `spaces/join.rs`, `ScanDiscipline` in `spaces/disciplines/scan.rs` and `SpaceTheory` in `spaces/theory/mod.rs`
  - `SpaceTxn`, `SpaceTxnHost`, `TxnStore`, `TxnBackend`, `RowSearch` and `RowItemRule` in `rspace++/src/rspace/space_store_handle.rs`.

**User's words.** "You are generalizing the code you absolutely must amend for reified rspaces to use abstraction and good engineering / design / architectural patterns that will scale to new reified rspaces, right? Things like traits and such are being used as interfaces, right?" and "Are the refactors you've made outside of the reified rspace implementations, themselves, already generalized to arbitrary reified rspaces including those that have not been implemented yet?"

**Reason.** A kind that does not exist yet then needs no edit of a shared layer.
[Decision 127](#decision-127) applies the rule to the registry of kinds, and [decision 128](#decision-128) applies it to the shared engine.

### <a id="decision-127"></a>Decision 127: The registry of space kinds and the VectorDB services generalize to arbitrary Reified RSpaces

| Field | Value |
|---|---|
| Date | 2026-11-01 |
| Status | In force. [Decision 145](#decision-145) adds three checks to the registry check |
| Amends | None |
| Related | [Decision 109](#decision-109), [decision 126](#decision-126), [decision 128](#decision-128) |

**Statement.**

- A new Reified space kind plugs in with trait implementations and one registration. It edits no shared layer unless it brings a new join window or bound type ([decision 128](#decision-128)).
- The registration is one `#[distributed_slice(SPACE_KINDS)]` static of the type `SpaceKind` in `spaces/families.rs`, as an FS handler registers in `FS_HANDLERS`.
- `SpaceKind` names the families of the kind, its system processes and the installer of its external services.
- The installer takes `is_validator`, so an observer installs the unavailable services ([decision 109](#decision-109)).
- The closed enums are gone: `SpaceOuter` and `SpaceInner` of `models/src/rust/space_factory_urn.rs` are name newtypes, and `Family::new` builds a `Family` struct.
- The built-in families stay in the const `Family::WIRED`, and `Family::registered` chains them with the families of the registered kinds.
- In production the slice holds one entry, `VECTORDB_KIND` of `reified/vectordb_services.rs`, the installer of the VectorDB services.
- The library test `space_kind_registry_holds_the_wired_families` pins this state: without a plug-in, the registry is the wired families in order.
- `check_space_kinds` checks the registry in the form of the base check of `CONSENSUS_FOLD`: unique URNs, unique free ops and the factory of each family.
- `setup_node_program` runs that check at node start, before any store opens, and a broken registry stops the start.
- The test `rholang/tests/reified_kind_plugin.rs` registers a kind with a new outer store, a new discipline, a recorded system process and an installer of services.

**User's words.** "they need to be generalized -- use a plan agent to generalize them and stick to the minimalism I have enforced: only change what is necessary for the completion of the reified rspaces including their generalized integration into all of f1r3node, but only change what is absolutely necessary and keep the behavior aligned with dev and feature/cost-accounted-rho (change as little as possible while completing my requirements)".

**Reason.** The closed enums of the kinds and the VectorDB runtime services named specific kinds, so a new kind needed edits of shared code.
The base and dev register their FS handlers through a distributed slice (`FS_HANDLERS`), so the registry takes the same form.

### <a id="decision-128"></a>Decision 128: The shared engine reaches kind-specific behavior through the existing traits

| Field | Value |
|---|---|
| Date | 2026-11-01 |
| Status | In force. [Decision 138](#decision-138) amends the steps and the types of the similarity window |
| Amends | None |
| Related | [Decision 126](#decision-126), [decision 127](#decision-127), [decision 134](#decision-134) |

**Statement.**

- The engine spots that named a kind go behind defaulted methods of the existing traits `Discipline` and `OuterStore`, with the same behavior.
- `OuterStore` gives the routed layout and the random-tail names as defaults, so `HashMapOuter` of `spaces/outer/hashmap.rs` declares only its name.
- `Discipline` gives the steps of the lanes window and of the similarity window. The defaults fail closed for a discipline without the window.
- The modules `spaces/disciplines/lanes.rs` and `spaces/disciplines/similarity.rs` own the window types, and the kind modules re-export them under their old names.
- The associated type `JoinSource::Discipline` names the discipline of a source, and the engine calls the steps of the window through it.
- `families::is_policy_key` gives the query keys of a parked waiter in place of the constant `VDB_QUERY_KEYS`.
- A new join window or a new side bound needs an edit of the engine, because it is new engine semantics. `JoinWindow` and `SideBound` of `spaces/generic.rs` are these types.

**User's words.** "Route via traits (Recommended)".

**Reason.** The verification of [decision 127](#decision-127) found engine spots that still named a kind.
The existing traits carry these spots, so the engine no longer names a kind, and the step adds no new trait and no new mechanism.

### <a id="decision-129"></a>Decision 129: The finish after a deviating row follows the rule of the base for a refused tuple

| Field | Value |
|---|---|
| Date | 2026-11-03 |
| Status | In force |
| Amends | None. It keeps U4 of [decision 122](#decision-122) |
| Related | [Decision 122](#decision-122), [decision 123](#decision-123), [decision 133](#decision-133) |

**Statement.**

- A row deviates when its commit gives an outcome other than the staged one, for example after an owner refusal.
- The base decides the follow-up of a refused tuple inside the same locked operation (rule B1 of [decision 122](#decision-122)).
- The finish after a deviating row follows that rule.
- The parts of the finish that read the store run read-only at the commit of the row, under the same commit hold.
- These parts are the settle of the stack and of the priority queue, the cascade of a join and the list tail of VectorDB.
- Each part answers through `RowSearch::tail_read`, and its default answers `TailRead::Ends`.
- The receipt carries the answer in the field `tail_read` of `RowDeviation`, beside the field `vetoing`.
- The parts that read nothing stay pure functions of the receipt: `after_fire` with the fire count, and the restore rule of a scan.

**User's words.** "dev and feature/cost-accounted-rho might not have this specific case, but I would be surprised if they don't have a similar case for the default bag-based rnode; review again and ask again only if it is not solved by dev or feature/cost-accounted-rho; dev is mirrored to `the mirror of dev`".

**Reason.** The base decides this follow-up under the lock of the operation, so merge 2 needs no new rule.
The question did not return to the user.
A form that stops after the deviating row is unsound, because play would record a job that replay never runs.

### <a id="decision-132"></a>Decision 132: Plan item C7.12 is withdrawn, so decision 43 stays in every kind

| Field | Value |
|---|---|
| Date | 2026-11-04 |
| Status | In force |
| Amends | None. It keeps [decision 43](#decision-43) |
| Related | [Decision 43](#decision-43), [I-21](#i-21) |

**Statement.**

- C7.12 was an item of the plan of merge 2. It made a re-issued offer keep its `ord` when the element was not persistent and the fire did not spend it.
- The user withdrew the item, so a re-issued element that is not persistent takes a fresh `ord` in every kind.
- `offer_head` of `spaces/generic.rs` and `offer_pq` of `spaces/disciplines/priority_queue.rs` keep `reissued_ord: op.persistent.then_some(ord)`.
- `resume` of `spaces/join.rs` keeps `reissued_ord: produce.persistent.then_some(ord)`.
- The three tests of the item stay as comments under the label "Disabled by decision 132". They are `reissue_keeps_the_ord_of_an_unspent_element`, `priority_queue_reissue_keeps_the_ord_of_an_unspent_element` and `join_reissue_keeps_the_ord_of_an_unspent_element`.
- The test `space_queue_nonpersistent_reissue_takes_a_fresh_ord` of `spaces/generic.rs` and the property `prop_queue_nonpersistent_reissue_fresh_ord` of `rholang/tests/reified_p4_props.rs` pin the rule of [decision 43](#decision-43).

**User's words.** "Withdraw C7.12 (Recommended)".

**Reason.** The plan item changed every run, also a run without owner funding.
The theorem `nonpersistent_first_ord_reentry_breaks_quiescent_inv` of `HeadOnlyDisciplines.v` proves the fault: a non-persistent element that keeps its first `ord` breaks the quiescent invariant at a deploy boundary.

### <a id="decision-133"></a>Decision 133: The unit loop commits the finish rows of a cut row, and native replay follows them

| Field | Value |
|---|---|
| Date | 2026-11-04 |
| Status | In force |
| Amends | None |
| Related | [Decision 122](#decision-122), [decision 123](#decision-123), [decision 124](#decision-124), [decision 129](#decision-129), [decision 134](#decision-134) |

**Statement.**

- The commit of a space transaction can stop at a row, for example after an owner refusal. That row is the cut row.
- The row search of a cut row builds its finish rows at the commit (`RowSearch::finish_rows` and `FinishRow`).
- The default of `finish_rows` answers that the row owes no finish.
- The unit loop of `rspace++/src/rspace/space_store_handle.rs` stages each finish row and commits it after the group of the cut row.
- A PathMap join gives these rows: the restore of each owed marker, then the bump of the token when one is due (`PrefixSource::finish_rows`).
- In native replay, the unit of a cut row also holds the later staged rows whose sources follow its finish rows (`follows_finish`).
- After a record end, the last row with a search can be the cut row when its later rows follow its finish rows (`tail_candidate`).
- A run without owner funding has no row search, so it does no new work.

**User's words.** "Extend the unit loop (Recommended)".

**Reason.** A cut PathMap row owes the restores of its markers and the bump of its token.
Without these rows, a later read of a datum whose marker was not restored fails with `Inconsistent` (`locate_marker`).
The change adds one defaulted method of `RowSearch`, one arm of the unit loop and one rule of native replay.

### <a id="decision-134"></a>Decision 134: The end of a refused lift varies through the trait `RowEnd`

| Field | Value |
|---|---|
| Date | 2026-11-04 |
| Status | In force |
| Amends | None |
| Related | [Decision 123](#decision-123), [decision 126](#decision-126), [decision 128](#decision-128), [decision 129](#decision-129), [decision 133](#decision-133) |

**Statement.**

- A join can see its cascade lift row refused at the commit. The row then ends with the stop of the engine at the lift.
- `StagedRowSearch<D: Discipline, E = ()>` of `spaces/generic.rs` takes an end `E: RowEnd`.
- The trait `RowEnd` has the methods `tail_read`, `tail_reissue` and `finish_rows`.
- The impl for `()` gives the base answers: `TailRead::Ends`, no re-issue and no finish rows.
- Each join kind writes only its end: `KeyedLiftEnd` in `spaces/join.rs` and `PrefixLiftEnd` in `spaces/pathmap/join.rs`.
- `JoinSource::lift_search` has no default, so the build of a new join kind fails until the kind gives its own end.
- No production type forwards the methods of `RowSearch` or wraps the search.

**User's words.** "Go with the most principled and generalized solution, use a plan agent if needed".

**Reason.** The row search already varies its tail read through the type parameter `D`.
A second parameter with a default varies the end in the same way.
`RowEnd` is one new trait, because no existing trait can carry the end: `RowSearch` would need forwards or a second box.

### <a id="decision-135"></a>Decision 135: Three divergent SCAN chain cases leave the run

| Field | Value |
|---|---|
| Date | 2026-11-08 |
| Status | In force |
| Amends | None |
| Related | [Decision 43](#decision-43), [decision 102](#decision-102), [decision 124](#decision-124) |

**Statement.**

- The chain cases `T-C4-21 SCAN set S1` and `T-C4-21 SCAN bag B1` and the set re-pick Return case (`send_repick_return_case`) leave the run of `rholang/tests/reified_native_owner_rows.rs`.
- The three cases stay in that file as comments, under a label that names this decision.
- The cases S2, S3, B2 and B3 stay in the run.
- The production code does not change.
- The unit tests of the re-issue with the cause `ReissueCause::DivergentPair` in `spaces/disciplines/scan.rs` and `spaces/generic.rs` keep the rule covered.

**User's words.** "Retire the 3 cases (Recommended)".

**Reason.** Each retired case runs a persistent send against a persistent receive on a kind without a counter.
The recorder of the base treats each round of that pair as a free retry (`try_record_retry` in `accounting/native_runtime/recording.rs`), so phlo cannot end the run.

### <a id="decision-136"></a>Decision 136: The node command line runs the examples, and an exploratory deploy reads their results

| Field | Value |
|---|---|
| Date | 2026-11-10 |
| Status | In force |
| Amends | [Decision 86](#decision-86) (the method of the gate of the node command line) |
| Related | [Decision 13](#decision-13), [decision 59](#decision-59), [decision 113](#decision-113) |

**Statement.**

- `node eval` cannot run the examples. The REPL service of the node evaluates on the legacy path, and that path never starts native execution. So each entry point of a host space returns `RuntimeUnavailable`.

  *Changed by [decision 153](#decision-153): `ca-canary` has no native execution, and every runtime of `create_runtime` has a space host, the runtime of the REPL service too. The gate keeps the deploy path, because the REPL service makes no block.*
- The script `scripts/verify-reified/node-cli-examples.sh` runs the examples on a standalone node. Each file of an example is one deploy and one block, in the order of the manifest.
- For each file, the script runs `node deploy`, `node propose` and `node show-block`. The block must hold one deploy, with the signature that `node deploy` printed.

  *Changed by [decision 153](#decision-153): the node of `ca-canary` runs protocol 7, whose blocks hold their deploys unexecuted. After `node show-block`, the script proposes blocks until the receipt `GET /api/deploy/offered/<id>/receipt` has the status `executed`. It reads the outcome and the phlo from that receipt.*
- The node command line has no command that reads the data at a name. So the gRPC method `exploratoryDeploy`, a dry run at the state of a block, reads the results. The campaign changes no file of `node/src`.

  *Changed by [decision 153](#decision-153): the state of a protocol 7 block is the root of the last fixed record when the node made the block. So the script reads at a block that it proposes after the receipt of the last file of the example.*
- A block stores only the flag `errored` of a deploy. So the code of an error example comes from a dry run of its last file at the pre-state of its block.

  *Changed by [decision 153](#decision-153): the receipt gives the outcome of a deploy, not its error. `UserFailure` and `Exhausted` are the outcomes of a failed deploy. The code still comes from the dry run at the pre-state of the block of the last file.*
- Phase A runs the 68 examples that need no service on the default build of the node. Phase B runs `vectordb-embed` and `vectordb-mirror` on a build with the feature `rholang/chromadb` and a disposable ChromaDB server.
- The node embeds with its SBERT model, and the harness of the examples uses a fake embedder. So the gate checks the shape of the reply of `vectordb-embed`: `[true, v, "all-MiniLM-L6-v2"]`, where `v` holds 384 values of type `Float32`.

**User's words.** "Shape check on the chromadb node (Recommended)".
The question stated the method of this entry, with the second build and the live ChromaDB server.

**Reason.** The deploy path is the path of a user of the node, and each file becomes a block of the node.
The exploratory deploy reads on the native path without a change to the node.
The vector of the real embedder depends on the model, so only its shape is a stable expectation.

*Changed by [decision 153](#decision-153): `ca-canary` has no native path. The exploratory deploy reads at the state of a block without a change to the node.*

### <a id="decision-137"></a>Decision 137: The campaign closes at claimed_done on the host verification, with no pgmcp run

| Field | Value |
|---|---|
| Date | 2026-11-10 |
| Status | In force |
| Supersedes | [Decision 75](#decision-75) (the one pgmcp freeze at P11) |
| Amends | [Decision 13](#decision-13) (the VPI-1 relay), [decision 34](#decision-34) (item A15) and [decision 35](#decision-35) (the shared freeze) |
| Related | [Decision 136](#decision-136), [verification.md](verification.md), [pgmcp](glossary.md#pgmcp) |

**Statement.**

- pgmcp registers no recipe, and its verifier runs no leaf of the campaign. So the relays VPI-1 and AAI-1 are not asked.
- The final gate set runs each check of the campaign once, on a development host, on the frozen candidate. Section 35 of [verification.md](verification.md) records the results.
- A leaf closes at the tracker status claimed_done when each requirement and each verification step of the leaf has passed. No leaf moves to the status verified.
- The requirements of a leaf are its tracker text with the changes of the register decisions. No acceptance amendment writes these changes into the tracker.
- The closure report in the tracker gives the host result of each gate, and it checks each result against the frozen candidate.
- A tracker change that needs the authority of the user (TRI-1) is asked only when an approved disposition cannot close a leaf.
- This rule completes decision 131 of the plan, of 2026-11-03. That decision runs the full verification once, when each item of the campaign is claimed_done.

**User's words.** "Host gates, stay claimed_done".
On the verifier of pgmcp: "Verify everything yourself, there's no need to re-run the same verification within pgmcp; claimed_done, so long as you completed all the requirements and verification steps, is sufficient for me."

**Reason.** pgmcp sets an item to verified only from the runs of its own verifier, and it refuses imported results.
The verifier builds in a RAM-backed `/tmp`.
Its snapshot holds no git-ignored file, so the checkers that stay on the development host cannot run in it.
The route through the verifier needed about 245 runs and the relays VPI-1 and AAI-1.
The host gates run the same commands once, on the same candidate.

## User decisions 138 to 152

Decisions 138 to 152 record the answers of the user of 2026-12-01, 2026-12-02 and 2026-12-05 for the kind seams work.
The kind seams work follows the kind seams plan [[KSPLAN](#ref-ksplan)], and its epic in the pgmcp tracker is `reified-rspaces-kind-seams` (pgmcp id 14747).
The entry "Labels of decisions 138 to 152" of the [terms](#terms-used-in-this-register) defines the labels KP, KF, KR and KM of these entries.
These decisions override the earlier decisions where they conflict.
Each entry names the decisions and the clauses that it amends, and the earlier entries keep their text.
The other answers order the work or consent to a commit and change no design, so the register has no entry for them.

### <a id="decision-138"></a>Decision 138: The join engine opens its query window to any space kind, and the set of join windows stays closed

| Field | Value |
|---|---|
| Date | 2026-12-01 |
| Status | In force. [Decision 148](#decision-148) amends its steps |
| Amends | [Decision 128](#decision-128) (the steps and the types of the similarity window) |
| Related | [Decision 2](#decision-2), [decision 57](#decision-57), [decision 98](#decision-98), [decision 126](#decision-126), [decision 127](#decision-127), [decision 134](#decision-134), [decision 142](#decision-142), [decision 146](#decision-146), [query window](glossary.md#query-window), [commit capture](glossary.md#commit-capture), [commit effect](glossary.md#commit-effect) |

**Statement.**

- The window of a join bind that selects records by a query is the [query window](glossary.md#query-window). The variant `JoinWindow::Similarity` has the name `JoinWindow::Query` now.
- The trait `QueryWindow` of `spaces/disciplines/query.rs` holds the 14 steps of the query window. `Discipline` no longer holds the steps of the similarity window.
- A [space kind](glossary.md#space-kind) gives its config, its key, its query and its rank as the associated types `Config`, `Key`, `Query` and `Rank`. So the join engine names no space kind ([decision 126](#decision-126)).
- `Discipline::Window` names the query window of a discipline. A discipline without the window sets `NoQueryWindow`, whose steps fail closed.
- The module `query.rs` owns the types of the window that name no vector: `Mode`, `Flight`, `Eligible`, `EligibleOrder` and `ListFire`. The module `similarity.rs` keeps the types `SimilarityConfig` and `SimilarityQuery` of VectorDB.
- The four guards of a list fire are shared functions of `query.rs`: `list_pairs`, `members_admit`, `member_failures` and `retire_list_members`. They are not steps, so a kind cannot weaken a guard.
- `JoinWindow` stays a closed enum with the 5 variants `Head`, `Lanes`, `Scan`, `Classes` and `Query`. A new join window still needs an edit of the engine ([decision 128](#decision-128)).
- A neutral [commit capture](glossary.md#commit-capture) replaces the mirror fields of shared code. The traits `CommitCapture` and `CommitEffect` of `spaces/agent.rs` carry it, and `Discipline::commit_capture` gives the capture of a kind.
- The field `effect` of `SpaceOutcome` holds the [commit effect](glossary.md#commit-effect) of a transaction. `ReifiedRuntime::run_op` calls `CommitEffect::publish` in play only, before the hold of the commit drops ([decision 98](#decision-98)).
- `MirrorCapture` and `MirrorWrites` of `spaces/mirror.rs` implement the two traits for the mirror of VectorDB.
- `non_deterministic_ops` also holds each recorded process of a registered kind (`SpaceProcess::is_recorded`). Without a plug-in, no registered kind has a process, so the set does not change ([decision 57](#decision-57)).
- The MeTTaTron space stays held ([decision 2](#decision-2)). The test kind `PlugRange` of `rholang/tests/reified_query_kind_plugin.rs` proves the seams with the key `i64` and the rank `u64`.
- The commits `284405983` and `a9d05378b` hold the change. They change files of `rholang` only.

**User's words.** "Open query window (Recommended)".
The question asked how far to open the join engine.

**Reason.** The steps of the similarity window named the vector types, so a kind with another key or another rank could not use the window.
`Discipline` cannot require a group of methods from one kind only, so the steps have a trait of their own (decisions [126](#decision-126) and [134](#decision-134)).
The capture is state of one transaction, and the effect is a value that leaves the agent, so each has one trait.
The kind seams plan keeps the enum closed, because a window from outside the engine can change the row order.

### <a id="decision-139"></a>Decision 139: The commits of the kind seams work go on `feature/reified-rspaces`

| Field | Value |
|---|---|
| Date | 2026-12-01 |
| Status | In force |
| Amends | None. It keeps [decision 6](#decision-6) |
| Related | [Decision 6](#decision-6), [decision 146](#decision-146) |

**Statement.**

- The commits of the kind seams work go on the branch `feature/reified-rspaces`, after the commit `df25662c3` of the closed campaign.
- Each commit has the prefix `[agent]`, and it needs the consent of the user for that commit.
- No package pushes a commit, and no package merges ([decision 6](#decision-6)).

**User's words.** "Same branch".
The question asked where the refactor lands.

**Reason.** The kind seams plan states no separate reason.

### <a id="decision-140"></a>Decision 140: The kind seams work gets one kind author guide and updates of the present documents

| Field | Value |
|---|---|
| Date | 2026-12-01 |
| Status | In force |
| Amends | None |
| Related | [Decision 146](#decision-146), [README](README.md), [space kind](glossary.md#space-kind) |

**Statement.**

- The kind seams work writes one new document, the [kind author guide](kind-author-guide.md) of this directory. The guide tells the author of a [space kind](glossary.md#space-kind) how to add the kind.
- The work updates [design.md](design.md), [specification.md](specification.md), the [FIPS conformance matrix](fips-conformance-matrix.md) and `docs/rholang/21-reified-spaces.md`.
- The kind seams plan adds the glossary, this register, [verification.md](verification.md), the README and each document that names a renamed item.
- The pgmcp documentation guidelines are the rules of pgmcp for the documents of a project. Each document of the work follows them, as the [README](README.md) states for the campaign documents.

**User's words.** "Go with (1.), and align with the pgmcp documentation guidelines."
The question asked which documentation the work writes.
Option 1 was one kind author guide and updates of `design.md`, `specification.md`, the FIPS conformance matrix and `docs/rholang/21-reified-spaces.md`.

**Reason.** The kind seams plan states no separate reason.
The guide is the one new file that the user requested.

### <a id="decision-141"></a>Decision 141: Retired text leaves the Rust files, and the commit history keeps it

| Field | Value |
|---|---|
| Date | 2026-12-01 |
| Status | In force. [Decision 143](#decision-143) sets its classes |
| Amends | The clauses of [decision 61](#decision-61), [decision 98](#decision-98), [decision 121](#decision-121) and [decision 125](#decision-125) that keep retired text as a comment |
| Related | [Decision 114](#decision-114), [decision 120](#decision-120), [decision 143](#decision-143), [decision 146](#decision-146), [M-4](#m-4) |

**Statement.**

- Retired text is a comment that holds earlier text: the text before a change, or an item that the campaign removed or turned off.
- One mechanical commit, `7cd704a65`, removed the retired text of the Rust files before the code packages started.
- Each doc comment stays, and each comment that explains the present code stays.
- The commit changed no code. It rewrote 5 doc strings and 20 plain comment sentences that pointed at removed text, and it applied rustfmt.
- A later package replaces a line and adds no comment with the text before. The commit history holds the earlier text.
- No package turns code off. If a package must, it comments the code out and gives the reason.
- The removal took the commented spawn of the reconciler ([decision 61](#decision-61)) and the commented journal and settle calls of the mirror ([decision 98](#decision-98)).
- It took the old text of the Casper edit of `vault_payer.rs` ([decision 121](#decision-121)) and the commented test `join_seams_keyed_differential` ([decision 125](#decision-125)).
- The commented line `pub mod mirror_reconciler;` of `reified/mod.rs` stays with its reason, because its file stays ([decision 114](#decision-114), [decision 120](#decision-120)).
- The commented line `mod space_replay;` of `replay_rspace.rs` stays with its reason, because the file `space_replay.rs` stays ([M-4](#m-4)). The removal took this line, and the commit `966811367` put it back.
- The documents no longer say that retired Rust code stays in the source as a comment. The commit `bd1fa7f33` corrected 11 such sentences of `design.md` and `verification.md`, and each names the commit history now.
- The text of an earlier decision in this register is history, so it keeps its clause.

**User's words.** "Remove retired text (Recommended)".
The question asked what to do with retired text.

The user gave two more answers on 2026-12-02.
On the place to correct the 11 sentences: "In commit 1b (Recommended)". Commit 1b is `bd1fa7f33`.
On the retired file `reified/mirror_reconciler.rs`, whose commented module line the removal took: "Put the module line back (Recommended)".

The user gave one more answer on 2026-12-05.
On the retired file `replay_rspace/space_replay.rs`, whose commented module line the removal took: "Put the line back, one commit (Recommended)".

**Measured.** The parse tree of each file equals the tree of the parent commit, except 5 doc strings and the rustfmt layout of 6 files.
`rustc -Zunpretty=ast-tree` prints the tree, and the check compares the trees without their source positions.
The evidence is in pgmcp notes 31575 and 31583.
The commit `966811367` adds five comment lines to `replay_rspace.rs`.
The parse tree of this file also equals the tree of the parent commit (pgmcp note 32199).

**Reason.** The retired text hid the code (finding KF-22).
The commit history holds each earlier text, so the removal loses no information.

### <a id="decision-142"></a>Decision 142: The join engine runs every operation of a discipline that opts in

| Field | Value |
|---|---|
| Date | 2026-12-01 |
| Status | In force |
| Amends | None. It keeps the route of each built-in discipline |
| Related | [Decision 29](#decision-29), [decision 128](#decision-128), [decision 138](#decision-138), [decision 146](#decision-146), [engine route](glossary.md#engine-route), [join engine](glossary.md#join-engine) |

**Statement.**

- `Discipline` gains the constant `ENGINE_ROUTE`, whose default is false. A discipline that sets it has the [engine route](glossary.md#engine-route).
- `classify` of `spaces/join.rs` sends every operation of such a discipline to the [join engine](glossary.md#join-engine).
- Without the constant, the engine runs each receive with two or more binds and each [settle](glossary.md#settle) job of a [cascade](glossary.md#cascade). It runs another operation only when the collection has a join group of other channels. Otherwise the discipline stages the operation with its own functions, such as `offer` and `receive`.
- A kind with the [query window](glossary.md#query-window) and the engine route writes the steps of its window, and it writes no `offer` and no `receive`.
- No built-in discipline sets the constant, so no present route changes.
- `classify` has no branch on the mode of the store, so play and native replay take the same route.
- The PathMap store has its own `classify` in `spaces/pathmap/join.rs`. It already sends every operation of its families to the join engine.

**User's words.** "Engine runs opt-in kinds (Recommended)".
The question asked whether the engine runs every operation of a new query kind.

**Reason.** Before, a kind with the query window needed its own `offer` and `receive` for each operation that the engine did not run.
VectorDB writes such functions.
With the engine route, a new kind writes the steps of its window and no such function.

### <a id="decision-143"></a>Decision 143: The removal takes all three classes of retired text

| Field | Value |
|---|---|
| Date | 2026-12-01 |
| Status | In force |
| Amends | None. It sets the classes of [decision 141](#decision-141) |
| Related | [Decision 141](#decision-141), [decision 146](#decision-146) |

**Statement.**

- The removal of [decision 141](#decision-141) takes three classes of blocks that this branch added. A block is a marker paragraph and the earlier text that follows it.
- The marker "Changed by" starts the earlier text of a changed line.
- The marker "Retired by" starts an item that the campaign removed.
- The marker "Disabled by" starts an item that the campaign turned off and replaced.
- The removal also takes the old lines that the branch commented out with no marker of their own.
- A paragraph that starts with a marker but holds no earlier text is a note. A note explains the present code, so it stays.
- The scope is the plain comment lines that this branch added after the merge base `702496775`. The comment blocks of the base stay.
- The commit `7cd704a65` removed 33,461 comment lines in 167 Rust files. They are 2,683 blocks with a marker and 745 old lines without a marker.

**User's words.** "All three classes (Recommended)".
The question asked which classes of retired text go.
The question "Should the same commit remove them?" named 843 commented-out old lines with no marker of their own: "Remove them too (Recommended)".
The question "Which rule applies to these paragraphs?" named 268 comment paragraphs that start with a marker but hold no earlier text: "Keep the notes (Recommended)".

**Measured.** The kind seams plan counted 2,776 blocks with 32,570 lines, each from its marker to the end of its comment run.
The 843 lines of the question are the 745 lines of the commit and 98 lines of earlier text above a marker.
The evidence is in pgmcp notes 31573 to 31575 and 31583.

**Reason.** The commit history holds the text of each class, so no class needs a copy in the source.
A note holds no earlier text, so the rule for a comment that explains the present code keeps it.

### <a id="decision-144"></a>Decision 144: The formal models change in names and citations only

| Field | Value |
|---|---|
| Date | 2026-12-01 |
| Status | In force |
| Amends | None. It keeps the formal scope of the closed campaign |
| Related | [Decision 137](#decision-137), [decision 146](#decision-146), [verification.md](verification.md) |

**Statement.**

- The kind seams work adds no formal record of the obligations of a [space kind](glossary.md#space-kind).
- The formal files keep the scope of the closed campaign.
- A formal file changes only where a code package made a name or a citation of that file stale.
- The commit `bd1fa7f33` is such a change. It shifted the Rust line citations of 20 Rocq files and 12 TLA+ modules after the removal of [decision 141](#decision-141).
- Package KP-7a updates the names and the citations that the later code packages made stale.
- That package rebuilds each changed Rocq file, and it checks each changed TLA+ module again with its present configurations.

**User's words.** "Update models only (Recommended)".
The question asked whether to add a formal record of the obligations of a kind.

**Reason.** The kind seams plan keeps the behavior of each built-in family equal, so each model states the behavior that it stated before.

### <a id="decision-145"></a>Decision 145: The built-in family table stays, and a kind writes its registry rows in its own code

| Field | Value |
|---|---|
| Date | 2026-12-01 |
| Status | In force |
| Amends | [Decision 127](#decision-127) (the checks of `check_space_kinds`, which gain three) |
| Related | [Decision 126](#decision-126), [decision 138](#decision-138), [decision 146](#decision-146), [kind handler](glossary.md#kind-handler), [creation rule](glossary.md#creation-rule), [kind prelude](glossary.md#kind-prelude) |

**Statement.**

- The table of the 32 built-in families, `Family::WIRED`, keeps its rows. The kind seams work does not rewrite it.
- `Family::channel` derives the factory channel of a kind family from the names of its store and its discipline. A [space kind](glossary.md#space-kind) that calls it writes no URN literal.
- `Family::aliased` gives a kind family its alias URNs. An alias has the factory of its family.
- A process of a kind is a `SpaceProcess` with a channel and a [kind handler](glossary.md#kind-handler). The handler is `KindHandler::Plain` or `KindHandler::Recorded`, so its form tells whether the process is recorded.
- Shared code makes each step around the handler. For a recorded process, play records the reply of the service of the kind, and replay delivers the record.
- The service of a recorded process gets no `RuntimeBudget`, so it cannot charge phlo.
- Each param rule of a constructor param is in `param_rule` of its store or of its discipline. The constructor asks the family for the rule and reads no built-in table, and a built-in rule calls the rule table `ParamRule`.
- `Discipline::check_creation` is the [creation rule](glossary.md#creation-rule) of a discipline. `Discipline::config_entries` gives the derived entries of the `config` reply.
- So the constructor of a factory and the handle of a space name no space kind ([decision 126](#decision-126)).
- `check_space_kinds` gains three checks. The alias URNs are among the unique URNs, each alias starts with `rho:space:`, and each key of a constructor schema has a param rule.
- The [kind prelude](glossary.md#kind-prelude) `spaces/kind.rs` exports the names that the declaration of a kind uses. It names no built-in store and no built-in discipline.
- The commit `d4cdbcb3a` holds the change. It changes files of `rholang` only.

**User's words.** "Leave the table (Recommended)".
The question asked whether to rewrite the built-in family table.

**Reason.** The 32 built-in rows and the two FIPS aliases keep their text.
Before, shared files held the creation rule and the config entry of VectorDB.
A kind also wrote its factory URN and the definition of its process by hand.
Now a kind writes each such row in its own code.

### <a id="decision-146"></a>Decision 146: The user approves the kind seams plan

| Field | Value |
|---|---|
| Date | 2026-12-01 |
| Status | In force |
| Amends | None |
| Related | [Decision 2](#decision-2), [decision 126](#decision-126), [decision 134](#decision-134), [decision 137](#decision-137), decisions [138](#decision-138) to [145](#decision-145), [kind kit](glossary.md#kind-kit), [kind profile](glossary.md#kind-profile) |

**Statement.**

- The user approved the kind seams plan as a whole [[KSPLAN](#ref-ksplan)]. Its packages are KP-0 to KP-7.
- KP-0 tracks the work, KP-1 removes the retired text, and KP-2 adds the commit capture.
- KP-3 opens the query window and adds the engine route. KP-4 adds the registry seams of a kind.
- KP-5 adds the kind kit and the proof kind, and KP-6 writes the documents.
- KP-7 updates the pins and runs the final verification one time, as decision 131 of the realignment plan orders.
- The kind seams plan holds what no single answer holds. The [kind kit](glossary.md#kind-kit) of finding KF-11 gives a kind the checks of every space family from one call, `kind_kit::run`.
- The kit is the file `rholang/tests/support/kind_kit.rs`. It reads the texts of a family from its [kind profile](glossary.md#kind-profile), and it reads the family from the registry of space kinds.
- The kind seams plan also holds the upkeep of the pins. A pin is a line citation, a name or a policy value that a checker compares with the code.
- The kind seams plan changes no record, no protobuf message, no event and no Casper code.
- Each step of the kind seams plan obeys decisions [126](#decision-126) and [134](#decision-134) and the minimal scope. The MeTTaTron space stays held ([decision 2](#decision-2)).

**User's words.** The user approved the kind seams plan in the plan dialog and typed no words.

**Reason.** Decisions 138 to 145 record the eight answers that decide single points of the kind seams plan.
The approval covers each other part of that plan, so the register records it as one decision.

### <a id="decision-147"></a>Decision 147: The embed replay test accepts both fail-closed verdicts of native replay

| Field | Value |
|---|---|
| Date | 2026-12-02 |
| Status | In force |
| Amends | None. It is an approved exception to acceptance line 2 of the kind seams plan |
| Related | [Decision 68](#decision-68), [decision 113](#decision-113), [decision 116](#decision-116), [decision 124](#decision-124), [decision 146](#decision-146) |

**Statement.**

- The test `vectordb_replay_rejects_a_call_without_its_record` of `rholang/tests/reified_vectordb_chroma.rs` replays a block that holds a call of `embed` without its record.
- Native replay never produces the reply, so it rejects the block with one of two verdicts.
- When play recorded the receive of the reply first, the operations of play stay incomplete. The verdict text is "native replay has incomplete operations".
- When racing play recorded the reply first, the receive waits for it, and the stall rule of DR-132 ends the wait. The verdict text is "native replay stalled".
- The assertion of the test accepts both texts, and the doc comment of the test names both verdicts.
- The test `n4_tampered_space_block_rejected` of `casper/tests/reified/n4.rs` accepts the same two texts for a forged space row ([decision 124](#decision-124)).
- Acceptance line 2 of the kind seams plan says that no VectorDB test changes its assertions. This change is an approved exception.
- The commit `e468cada4` holds the change. It changes this one test file and no production code.

**User's words.** "Accept both texts (Recommended)". The user also typed: "I approve the second proposal as well".
The question asked what to do with the test, which failed in some interleavings.
The second proposal was the proposed change of this test.
The report of the gate of package KP-3 named it after the commit of that package.

**Measured.** Before the change, the test alone passed 0 of 100 runs on one CPU core and 134 of 140 runs without a CPU pin.
After the change, it passed 100 of 100 runs in each of the two setups.
The evidence is in pgmcp note 31724 and in the message of the commit.

**Reason.** Each verdict rejects the block, so each is a correct result of the test.
The earlier assertion accepted the first text only, so the test failed when play recorded the reply first.

### <a id="decision-148"></a>Decision 148: The join engine reads each query of a join, and the query window shares its list value and two default steps

| Field | Value |
|---|---|
| Date | 2026-12-05 |
| Status | In force |
| Amends | [Decision 138](#decision-138) (the steps that a kind writes) |
| Related | [Decision 126](#decision-126), [decision 142](#decision-142), [decision 146](#decision-146), [query window](glossary.md#query-window) |

**Statement.**

- The proof kind of package KP-5b showed three refinements, and the user approved each one. They are package KP-5c.
- The join engine reads the query of each bind of a join before the waiter of the join parks. `Engine::join_waiter` of `spaces/join.rs` calls `QueryWindow::policy_query` for it, as the lanes window reads its lane there.
- So `policy_query` is the value check of a query. A refused value fails the operation before any staging of its waiter.
- Without the read, a join with a refused query value could park when its kind had no value check of its own. Each later send on the collections of the join then failed.
- VectorDB checks each query in its `check_values` before any staging, so no built-in family had the fault.
- The functions of the data of a list are shared functions of `spaces/disciplines/query.rs`: `payload_value`, `list_of` and `list_data`. The VectorDB discipline calls them.
- A list-mode bind sees one value, the list of the values of its members. The shared `list_data` merges the random states of the members in delivery order.
- The steps `policy_of_query` and `list_offer` of `QueryWindow` have default bodies. So a kind writes 12 of the 14 steps.
- The test `a_join_with_a_refused_query_value_parks_no_waiter` of `rholang/tests/reified_query_kind_plugin.rs` proves the read of the engine.
- The commit `cdca703d2` holds the change. It changes five files of `rholang` and no file of another crate.

**User's words.** "Engine reads join queries (Recommended), Share the list value (Recommended), Default two window steps (Recommended)".
The question was a multiple choice of the three refinements of this entry, and the user selected each one.

**Reason.** The engine read closes a gap that only a kind without its own value check could reach.
The proof kind repeated the list value code and the two step bodies of VectorDB, so shared code holds one copy now.

### <a id="decision-149"></a>Decision 149: Four doc comments of the join engine and of the query window state the present code

| Field | Value |
|---|---|
| Date | 2026-12-05 |
| Status | In force |
| Amends | None |
| Related | [Decision 94](#decision-94), [decision 138](#decision-138), [decision 142](#decision-142), [decision 148](#decision-148), [query window](glossary.md#query-window), [engine route](glossary.md#engine-route) |

**Statement.**

- The review of the documents of package KP-6 found four doc comments of the Rust code that did not agree with the code. The user approved the correction of each one.
- The doc comment of `QueryWindow::Config` in `spaces/disciplines/query.rs` says that the engine reads the config when it starts, and again for the record of a send. Before, it said "once".
- The doc comment of `NoQueryWindow` in that file says that the steps `is_list_query` and `policy_of_query` find no query. Before, it said that each such step fails with `NO_QUERY_WINDOW`.
- The module comment of `spaces/join.rs` now names the engine route. An operation on a collection without a join group keeps its driver, unless its discipline sets `Discipline::ENGINE_ROUTE` ([decision 142](#decision-142)).
- The pseudocode of that module comment and the paragraph after it state the two-phase lock of [decision 94](#decision-94). Before, they showed the escalation that decision 94 replaced.
- Each comment block keeps its line count, so no line citation moves.
- The commit `c1fad2499` holds the change. It changes comment lines of these two files and no code.

**User's words.** "Correct all four (Recommended)".
The question asked whether to correct the four comments in one commit of comment lines only.

**Measured.** The parse tree of each file differs from its tree at the parent commit only in the text of doc comment lines.
These lines are 10 lines of `spaces/join.rs` and 5 lines of `spaces/disciplines/query.rs`.
The format check passes on the tree of the commit.
The evidence is in pgmcp note 32254 and in the message of the commit.

**Reason.** A doc comment is the first description of the code that a kind author reads.
The kind seams work wrote three of the comments or made them false.
The fourth comment was out of date since decision 94.

### <a id="decision-150"></a>Decision 150: The user guide explains the operator `!?` at its first use

| Field | Value |
|---|---|
| Date | 2026-12-05 |
| Status | In force |
| Amends | None |
| Related | [Decision 140](#decision-140), [decision 146](#decision-146) |

**Statement.**

- Chapter 21 of the Rholang guide, `docs/rholang/21-reified-spaces.md`, uses the operator `!?` from its first example. Before, the chapter explained the reply name of the operator only in its section on the handle.
- The chapter gains one paragraph after its first example. The paragraph says that `!?` is the synchronous send of Rholang.
- The send adds a fresh reply name as its first argument, and it waits for one reply on that name.
- In `for (queue <- factory!?("default"))`, the receive binds the reply.
- In `queue!?("produce", "jobs", ["A"]); P`, the process `P` starts after the reply, and no name binds the value of the reply.
- The string `"produce"` is the name of a method of the handle. The process `queue!produce("jobs", ["A"]); P` is the same process in the method-call form.
- A handle replies an error value to a wrong call. So a program that must read the reply uses the receive form.
- The kind seams plan lists only the limit text of the section "Kinds and join windows" for this file, so the paragraph needed this answer.
- The paragraph is in the commit of the documents of package KP-6.

**User's words.** "Add the paragraph (Recommended)".
The question asked whether to add one paragraph that explains the operator.
On 2026-11-24 the user had asked whether `!?` in this chapter is the send-and-receive operator.

**Reason.** A reader meets the operator in the first example of the chapter, so the explanation belongs there.
The tests of `rholang/tests/sugar_regression.rs` show that the method-call form and the form with `!?` compile to the same process.

### <a id="decision-151"></a>Decision 151: The principle of decision 126 judges where code names a space kind, and no count does

| Field | Value |
|---|---|
| Date | 2026-12-05 |
| Status | In force |
| Amends | None. It replaces the class list of acceptance line 4 of the kind seams plan as the measure |
| Related | [Decision 126](#decision-126), [decision 127](#decision-127), [decision 134](#decision-134), [decision 145](#decision-145), [decision 146](#decision-146) |

**Statement.**

- Acceptance line 4 of the kind seams plan lists three classes of shared code that name VectorDB. A search found code lines that name VectorDB outside these classes.
- The user never imposed a number of such references. So neither a count of references nor a list of classes is the measure.
- The measure is the principle of [decision 126](#decision-126). New code in a shared layer names no space kind and adds no branch on a kind.
- The reason of that decision is the test of the principle. A kind that does not exist yet needs no edit of a shared layer.
- A built-in kind keeps its declarations and its table rows. They are its registry rows, its module lines, its op bytes, its param names with their rules, and its error variants.
- No shared code branches on such a row, and a new kind edits none of them ([decision 127](#decision-127), [decision 145](#decision-145)).
- Three places keep code of VectorDB in a shared file, each with a reason of the kind seams plan. They are the process handlers `embed` and `ann` with their body refs, and the record codecs of `spaces/record.rs`.
- No code moves for this decision.
- The final verification of package KP-7 checks the principle on the final tree. It searches the shared layers for the names of VectorDB, and it gives the reason of each place that it finds.

**User's words.** "I never imposed a specific number of references, that's a little absurd! Go with the most principled approach."
The question asked how the final verification counts 26 code lines that name VectorDB outside the three classes.

**Measured.** A search at the commit `c1fad2499` read the 565 Rust files of the shared layers that decision 126 lists.
Outside test code, only `spaces/record.rs` names the VectorDB kind, in its record codecs, which are older than decision 126.
One match arm of the accounting names `ChromaDBError`, an error variant that the base branch already had.

The search also read eight more shared files.
They are the PathMap join engine, the agent, the kind prelude, the query window, the constructor, the handle, the runtime and the reducer hooks.
These eight files name VectorDB in no code line outside their tests.
The commits of the kind seams work added no code line that names VectorDB to a file of the two lists.
The evidence is in pgmcp note 32261.

**Reason.** A count measures how often a name occurs, and the principle asks where a new kind must edit.
The two test kinds of the kind seams work edit no present file, so the principle holds where it matters.
A move of the rows of one built-in kind would split the built-in tables, against [decision 145](#decision-145) and the minimal scope of [decision 127](#decision-127).

### <a id="decision-152"></a>Decision 152: Each fail-closed fact of the kind seams gets a test

| Field | Value |
|---|---|
| Date | 2026-12-05 |
| Status | In force |
| Amends | None |
| Related | [Decision 127](#decision-127), [decision 138](#decision-138), [decision 145](#decision-145), [decision 146](#decision-146), [kind handler](glossary.md#kind-handler), [recorded process](glossary.md#recorded-process) |

**Statement.**

- The review of the documents of package KP-6 found five fail-closed facts of the kind seams that no test checked. The user approved a test for each fact.
- Fact 1 is the registry check of rule RG-1. Three unit tests of `spaces/families.rs` show that it refuses a factory with another URN, a reserved op byte, and two channels with one op byte.
- Fact 2 is the refusal of rule QW-1. The unit test `pathmap_source_refuses_the_query_window` of `spaces/pathmap/join.rs` shows that the PathMap source refuses a discipline with the window `Query`.
- Fact 3 is the argument count of rule KH-1. The test `a_call_with_a_wrong_argument_count_gets_no_reply` shows that such a call gets no reply, and that its datum stays on the op channel.
- Fact 4 is the persistent send of rule KH-2. The test `a_persistent_send_to_the_plain_process_aborts_the_deploy` shows the abort with `PersistentOpCall`.
- Fact 5 is the failure reply of rule KH-3. The test `a_recorded_process_replies_and_replays_a_failure` shows both failure replies in play, and native replay delivers them without a call of the service.
- A new test kind of `rholang/tests/reified_query_kind_plugin.rs` brings the recorded process of fact 5. The kind registers no family.
- Each addition is at the end of its test module or of its test file, so no cited line moves. No production code changes.
- The commit `4db76675f` holds the tests. It adds 378 lines to four files of `rholang`.

**User's words.** "Add all the tests (Recommended)".
The question asked whether to add tests for these five facts.

**Measured.** The gate of the commit ran the format check, the library tests of `spaces::` and the two plug-in test binaries.
491 library tests passed, and the two binaries passed 6 and 21 tests.
Twenty repeated runs of the two binaries passed, and ten runs on one CPU core passed.
The evidence is in pgmcp note 32271 and in the message of the commit.

**Reason.** A fail-closed rule without a test can break, and no gate then fails.
The facts 1 and 2 are code from before the kind seams work, and the facts 3 to 5 are code of this work.

## User decisions 153 to 166

Decisions 153 to 166 record the rulings of the user of 2026-12-07 to 2026-12-10 for the base change to `ca-canary`.
Decisions 164 and 166 record choices that ruling B8 settles, and no question went to the user for them.
The base change follows the plan of the base change [[CAPLAN](#ref-caplan)], and its epic in the pgmcp tracker is `reified-rspaces-ca-canary` (pgmcp id 14811).
The entry "Labels of decisions 153 to 166" of the [terms](#terms-used-in-this-register) defines the labels of these entries.
On the branch `ca/feature-reified-rspaces`, these decisions override the earlier decisions where they conflict.
Each entry names the decisions and the clauses that it amends, and the earlier entries keep their text.

The other rulings order the work, or consent to a branch or a commit. They change no design, so the register has no entry for them.

### <a id="decision-153"></a>Decision 153: The base of Reified RSpaces is `ca-canary`, and a layered port moves the work

| Field | Value |
|---|---|
| Date | 2026-12-07 |
| Status | In force |
| Amends | The base of [decision 89](#decision-89) and [decision 90](#decision-90). The branch `ca/feature-reified-rspaces` holds no merge of `feature/cost-accounted-rho` |
| Related | [Decision 154](#decision-154) to [decision 162](#decision-162), the [base change in the design](design.md#the-ca-canary-base) |

**Statement.**

- The base of Reified RSpaces is `ca-canary`, which replaces `feature/cost-accounted-rho` as the target branch of the cost accounting.
- The work starts from `origin/ca-canary` at `4ae48140c`, on the new branch `ca/feature-reified-rspaces`. The name follows the branch rule of `CONTRIBUTING.md` on `ca-canary`.
- The port moves the net change set `702496775..96e0edbd7`, and not its commits. So the branch holds no commit of `feature/cost-accounted-rho` that `ca-canary` does not have.
- The branch `feature/reified-rspaces` stays unchanged on origin, as the record of the work on the old base.
- A manifest gives each file of the change set one class (the table below). The user approved the list of class E.
- The branch carries the code, tests, documents, models and vectors that describe Reified RSpaces on `ca-canary`, revised for the new base.
- A file of class E is not deleted. It stays on `feature/reified-rspaces`, and the manifest gives its reason.
- The commits come in dependency order, and each commit builds. Each commit needs the consent of the user for that commit, and the user pushes the branch.
- Decisions 154 to 159 give the parser, the data model, the replay order and the metering on the new base. They also give the failed staging and the volatile sweep.
- Decisions 160 to 162 give the formal models, the persistent sends to recorded processes and the pin of the Chroma image.

| Class | Rule | Files |
|---|---|---|
| A. Carry | A new file that names no module of the old base | 385 |
| B. Carry and edit | A new file that uses a module of the old base, or that describes its behavior | 249 |
| C. Merge | A base file that both branches edit. A three-way merge keeps the text of `ca-canary` and adds the Reified fields, hooks and calls | 80 |
| D. Re-home | An edit of a file that only the old base has. The rule moves to its site on `ca-canary` (16 files), or the edit drops with its reason (29 files) | 45 |
| E. Do not move | A file that only serves the old base, for example the native replay host and its tests | 145 |
| F. Restore | Retired code that `ca-canary` needs: the rigged-replay host `rspace++/src/rspace/replay_rspace/space_replay.rs` | 1 |

**User's words.** The request of the base change was this:
"I want to replace the base branch for Reified RSpaces from `feature/cost-accounted-rho` to `ca-canary` from the remote origin, plan the migration. I don't merely want to merge it in, I want to replace the base branch so the Reified RSpaces can be merged into `ca-canary` instead of `feature/cost-accounted-rho` without bringing in cruft from `feature/cost-accounted-rho`. `ca-canary` has replaced `feature/cost-accounted-rho` as the target branch for cost-accounting."
The rulings were these:

- B1, how the work moves onto `ca-canary`: "Layered port (Recommended)".
- B3, what moves: "Revised dossier (Recommended)".
- The list of class E: "Approve as listed (Recommended)".
- The new branch: "Yes, create and switch (Recommended)".

**Measured.** At `4ae48140c`, the old merge base `702496775` holds 529 commits that `ca-canary` does not have.
The change set has 905 files: 780 new files and 125 edited base files.
Of the edited base files, 15 are byte-identical on `ca-canary`, 65 changed on `ca-canary` too, and 45 do not exist there.
The manifest is in pgmcp notes 32435 to 32437.

**Reason.** A merge of the Reified branch into `ca-canary` carries the 529 commits of the old base.
A rebase of the 113 Reified commits meets the drift of the base at each commit.
A plain transplant does not build, because the Reified code uses subsystems that only the old base has.
A port of the net change set moves only the Reified work, and each layer of the port builds.

### <a id="decision-154"></a>Decision 154: A parser branch from `00708d18` carries the Reified syntax, and a theory marker keeps the programs of `00708d18`

| Field | Value |
|---|---|
| Date | 2026-12-08 |
| Status | In force |
| Amends | On `ca-canary`: item 4 of [decision 4](#decision-4) (the uncommitted local `[patch]`), and [decision 10](#decision-10) (the parser branch) |
| Related | [Decision 112](#decision-112), [decision 153](#decision-153), the [syntax contract](syntax-contract.md#keyword-rule) |

**Statement.**

- `ca-canary` pins `rholang-parser` at `00708d18`. Neither the parser commit `6548aec` of the old branch nor `00708d18` contains the other.
- So the new `rholang-rs` branch `feature/reified-rspaces-ca-canary` starts from `00708d18`. Its commit `9b98463` ports the Reified syntax of `6548aec` onto `00708d18`, and the user publishes the branch.
- The node pins `rholang-parser` at `9b98463` in `Cargo.toml`, as `ca-canary` pins its parser. No `[patch]` entry is necessary.
- The grammar `00708d18` adds the application `W(…)`. So the text `free W(` can continue a program of `00708d18`. That occurs when `free` ends the body of a match case and `W(…)` starts the next case pattern.
- The scanner decides `free` in two steps. It emits the keyword token, and then a theory marker with no text, unless a case-boundary check refuses the marker.
- Where `free` can end a case pattern, guard or body, `free Th(…)` that a continuation token follows keeps `free` as a variable. A space before `(`, or parentheses around the reference, give a theory reference.
- The FREE table adds `FixedPoint` and `foreach`, so it holds 13 words. The validator lists of param keys and theory names hold 39 and 20 words.
- The [syntax contract](syntax-contract.md#when-free-is-a-keyword) gives the conditions of the scanner and its tables.

**User's words.**

- B2, whether the agent may change `rholang-rs`: "Yes, branch from 00708d18 (Recommended)".
- The parser branch: "Yes, as proposed (Recommended)".
- The commit of the parser: "You may commit it once". The question described the designed limit of the theory marker, and the user did not object.

**Measured.**

- Two other rules failed on scratch inputs:
  - A dynamic precedence of the GLR parser cannot keep the parse of `00708d18`. The precedence of a lambda grows with each lambda and each parameter.
  - A check only at the end of a case fails, because a stack version that reads `(x) =>` as a lambda takes the marker.
- The parser gate of the commit ran 46 scratch inputs and the 203 tests of the tree-sitter corpus. It also ran the checks of the derivation script with their self-tests, and a drift check with 7 negative controls.
- For each of the 211 programs of the normalization vectors, the normalizer gives the same AST from `00708d18` and from `9b98463`. Only the three new fields differ, and they are empty. The 15 float forms are also the same.
- The identifier tests pass with the lists of 39 and 20 words. Two captures of the syntax corpus (44 rows) are identical.

**Reason.** The node of `ca-canary` must accept each program of `00708d18` with its parse, by the keyword rule.
The text alone cannot decide `free`, so the theory marker leaves the decision to the parse state.

### <a id="decision-155"></a>Decision 155: On `ca-canary`, the new fields keep the bytes of ordinary terms

| Field | Value |
|---|---|
| Date | 2026-12-07 |
| Status | In force |
| Amends | On `ca-canary`: the field numbers and the scores of [decision 112](#decision-112), its statement that every state root changes once, and the hash change of [decision 15](#decision-15) and [I-14](#i-14) |
| Related | [Decision 153](#decision-153), [decision 154](#decision-154), the [syntax contract](syntax-contract.md#overview) |

**Statement.**

- The Reified syntax keeps the protobuf fields of decision 112. `ca-canary` already uses two of its field numbers and four of its scores, so these values move:

| Item | `feature/reified-rspaces` | `ca-canary` |
|---|---|---|
| `Expr.e_free_body`, `Expr.e_params_body` | 44, 45 | 47, 48. The numbers 44 and 45 are `e_lambda_body` and `e_app_body` |
| Scores `EFREE`, `EPARAMS` | 123, 124 | 126, 127 |
| Scores `USE_BLOCK`, `SEND_PARAMS`, `QUERY_SPEC`, `SPACE_ANNOTATION` | 318 to 321 | 319 to 322. The score 318 is `COST_SIG_SIGNER` |

- `ca-canary` writes the bincode of `Par`, `ReceiveBind`, `TaggedContinuation` and `ListParWithRandom` by hand, in `models/src/rust/par_serde.rs`. The branch adds code of the same kind for `Send` and `New`, and `models/build.rs` drops their derived serde.
- Each new field gets a flag, and the code sets the flag only when the field holds a value:
  - `Par.use_blocks` (field 15): the flag `USE_BLOCKS = 4`.
  - `Send.params` (field 8): the byte of `connective_used` becomes a flags byte. Bit 0 is `connective_used`, and the flag `PARAMS_PRESENT = 2` marks the params.
  - `ReceiveBind.query_spec` (field 6): the flag `QUERY_PRESENT = 4`.
  - `New.space_types` (field 6): the top bit of the length header of `locally_free` (`SPACE_TYPES_PRESENT = 1 << 63`).
- The decoder rejects a set flag with an empty field, and an unknown flag. So each term has exactly one encoding.
- An ordinary term keeps its prost bytes, because an empty field adds no byte. It also keeps its bincode bytes, because the code sets no flag.
- So the empty-state hash and each state root of an ordinary program stay as on `ca-canary`. `empty_state_hash_fixed` and the hash of `runtime_spec.rs` do not change.

**User's words.** The plan of the base change holds this mapping in its table C3. The user approved the plan on 2026-12-07.

**Measured.**

- The tests of `par_serde.rs` show that a `Par`, a `Send`, a `ReceiveBind` and a `New` without the new fields keep their bytes. They also show the round trip of each new field and the rejection of each empty flag.
- The test `empty_state_hash_should_be_the_same_as_hard_coded_cached_value` of `casper` passes with the hash of `ca-canary`.

**Reason.** On the old base, decision 112 changed every root once, because the serde code added bytes for each new field.
On `ca-canary`, the flags let an empty field add no byte. So ordinary programs keep their state, and the base change adds no consensus change for them.

### <a id="decision-156"></a>Decision 156: Rigged replay orders the space transactions by the rigged log

| Field | Value |
|---|---|
| Date | 2026-12-07 |
| Status | In force |
| Amends | On `ca-canary`: [decision 69](#decision-69) and the native execution of spaces of [decision 90](#decision-90). It restores the replay consult of [M-4](#m-4), and it takes the role of [decision 92](#decision-92). The refusal records of native replay ([decision 123](#decision-123), [decision 124](#decision-124)) do not move |
| Related | [Decision 36](#decision-36), [decision 102](#decision-102), [decision 153](#decision-153), [decision 157](#decision-157), [decision 158](#decision-158), the [rigged replay order](design.md#ca2-rigged-replay-order) |

**Statement.**

- `ca-canary` validates a block with rigged replay only. It has no native execution and no operation journal.
- So spaces run in the play and in the rigged replay of `ca-canary`. The rigged-replay host of spaces comes back (class F of [decision 153](#decision-153)).
- Rigged replay fixes the pairs of the COMMs, but not the order of the transactions. The outcome of a space operation can depend on that order, for example at a full cell.
- The rigged log holds that order. Each transaction locks its channels, and `ca-canary` logs each event inside the locked operation. So two transactions that share a channel appear in the log in commit order.
- The design uses only ordinary events. It adds no record kind, no protobuf field and no change of Casper.
- The rules:
  - R0, anchor: a transaction stages its anchor first, a consume of its config record. A plan that declares its own first operation, and stages it first, needs no anchor. The bag, set and scan plans and the VectorDB receive declare it. A settle, a join and a VectorDB send declare nothing.
  - R1, locate: replay finds a job at the earliest unused log position of its anchor or of its declared operation. A job with no such position becomes a dormant ticket.
  - R2, predecessors: a transaction commits only when each earlier log position on each of its lock-key channels is used.
  - R3, exactness: the staged rows follow the log on the lock keys of the transaction. An event that differs fails with `ReplayDivergence`. A record that ends early leaves a cut ticket, unless it ends after a stored leading anchor that parked (R6 and R7).
  - R4, coverage: by R0, two transactions that conflict share a channel that both of them lock.
  - R5, admission: replay fires only the recorded COMMs of a transaction, and it never refuses for funding.
  - R6, failure trace: [decision 158](#decision-158) gives the record of a job whose staging fails.
  - R7, refused transaction: under the v6 meter, a refused hold excludes the last user fire, and the job stages again. With no user fire left, the job stores its anchor with no COMM, and ends.
- `check_replay_data` reports each parked, dormant or cut ticket as `UnusedCommEvent` (base edit E4). Casper accepts `UnusedCommEvent` only for a failed deploy. So a proposer cannot drop the record of a space operation from a successful deploy.
- A job commits each operation in the order of a host operation. The steps are the issue charge, the log of the event and the search charge in play. The COMM or the store and the result charge follow.
- When the record of an operation ends at its COMM row, replay charges the issue of that operation. It commits the event of the operation with its walk notes, with no store and no fire, and the job keeps a cut ticket.
- On an honest log, play logged that event and then ran out of phlo at its search charge. Legacy replay prices that search from the walk notes, so replay fails at the same limit.

**User's words.**

- B4, whether the replay design stops for approval: "include the plan in this design for my review and then implement it without a stop once I approve the design; change consensus as little as possible while ensuring reified rspaces work correctly (proper solutions only, no workarounds but no embellishment or randomization either)".
- B7, how rigged replay treats a play refusal: "Is this a blocker for reified rspaces? If so, why? If not, don't touch the consensus protocol."
  The answer of the plan was that play refusals block nothing. `ca-canary` refuses a COMM only in play under the v6 meter, and replay never refuses. So the consensus protocol does not change.
- The user approved the plan with this design on 2026-12-07.

**Measured.**

- The TLA+ model `RiggedSpaceReplayOrder.tla` checks the rules. Its 11 configurations pass with 273 to 28,092 states. Each of its 16 controls refutes exactly the invariant of its header, and each complement passes.
- The test files `reified_space_replay_order.rs` (10 tests) and `reified_queue_replay.rs` (11 tests) pass, and so do the 11 unit tests of `space_replay.rs`.
- Before the rule for a record that ends at a COMM row, the test `space_queue_out_of_phlo_sweep_replays_equal` failed at the limit 2516. Play logged the counter take of the second job and then ran out at its search charge, and replay ended with `SearchMismatch`.
- With the rule, play and replay both end with `OutOfPhlogistonsError` at the cost 2516. A negative control without the commit of the event fails the two unit tests of the rule with `SearchMismatch`.
- The TLA+ control `CutDropsIoUnsafe` removes the commit of the event from the model. It refutes `VerdictAgreement`, because replay leaves the logged event unused and rejects the honest block.

**Reason.** Ordinary Rholang has no test for absence, so its rigged replay is confluent. Space operations test the state.
The rigged log already holds the commit order of each pair of transactions that share a channel.

The anchor gives each job a log position that replay can find before its turn. The first event of a counter kind holds the counter value, so that event cannot serve.
The rule for a record that ends at a COMM row keeps the event of play in replay, as a host operation does. So both modes price the same searches.

### <a id="decision-157"></a>Decision 157: A space operation meters as the host operation of `ca-canary`

| Field | Value |
|---|---|
| Date | 2026-12-07 |
| Status | In force |
| Amends | On `ca-canary`: the statement of [decision 89](#decision-89) that nothing else is metered, its answer on user failures of 2026-10-25, and the observer calls of [M-3](#m-3). The phlo clause of [I-12](#i-12) stays in force |
| Related | [Decision 153](#decision-153), [decision 156](#decision-156), [I-21](#i-21), the [cost mapping](design.md#ca4-cost-mapping) and the [base edit register](design.md#ca5-base-edit-register) |

**Statement.**

- A space operation meters exactly as the default rspace of `ca-canary` meters the same host operation. That includes the cost schedule, the COMM ledger, the stored bytes, the holds and the search charge.
- The metering code of `ca-canary` does not change. Reified RSpaces adapt to `ca-canary`.
- The consensus protocol changes only where Reified RSpaces cannot work without the change. A deploy that names no Reified URN and uses no Reified syntax keeps its bytes, its cost, its verdict and its log.
- Each produce or consume row of a space transaction is one host operation. A COMM row is the result of the row that triggered it.
- Each operation charges through the functions with which `ChargingRSpace` and `RSpace` charge a host operation, in their order:
  1. the nesting check and the issue charge
  2. the log of the event
  3. the search charge, in the charging scope of `search_charge`
  4. the result charge of `handle_result`, or of `left_in_space_match` under the rule `LeftInSpace`.
- A row that issues a stored record again charges as the host form of that re-issue, under `membrane::settling`.
- A datum or a continuation that a space job stores takes the seal of the operation, as a host datum does. The record envelope carries the seal of `ca-canary` in place of the cost authority of the old base.
- Under the v6 meter, the commit holds the needs of all COMMs of the transaction in one hold, as `seal::holds_comm` computes them. A refused hold applies rule R7 of [decision 156](#decision-156).
- The search of a space tests only the guard. So no hold outlives its fire when the planner drops a fire and stages again.
- The play commit computes the search work only when the cost model prices searches. Legacy replay prices the search of each space row again from the log of play, as it prices a host row.
- Space errors map to the error classes of `ca-canary`. `SpaceUserError` becomes a `ReduceError`, and `Inconsistent` becomes a `BugFoundError`.
- `embed` and `ann` are non-deterministic system processes, as the GPT-4 process is. Play records their output, and replay produces it again.
- The estimate of the v6 executor (`delta_sigma`) fails closed on the new terms. So a deploy with space syntax reserves its full phlo limit, and the bound of other deploys does not change.
- The new terms keep the schedule charges of the Reified reducer code. Each charge uses the function of `ca-canary` for the same entry.

**User's words.**

- B5, whether space operations pay the search charge of the legacy path: "I asked you to rebase on ca-canary, that goes for how it meters operations too. Don't change how ca-canary meters operations, meter operations like ca-canary (COMMs, bytes, cost schedule -- the whole shebang)".
- B6, how the anchor is charged: "Align with ca-canary, make metering behave for reified rspaces like it does the default rspace in ca-canary. Use ca-canary's logic as much as possible. Change only what truly blocks reified rspaces, not what you feel should change."
- B8, the standing rule over the whole design: "My standing rule on metering that I included in my answers to your questions should stand over the design as a whole -- do not change how metering works with ca-canary since it has been refined over how metering was done for feature/cost-accounted-rho. Instead, make reified rspaces meter operations like ca-canary meters the default rspace, including using the cost schedule in addition to metering COMMs and bytes. Also, do not touch the consensus protocol unless it is absolutely necessary for reified rspaces; use ca-canary's logic as much as possible and do not change it unless absolutely necessary; adapt reified rspaces to ca-canary rather than the other way around; if we change the consensus protocol without extremely good reasons I will get in a lot of trouble since I am not in charge of it."

**Measured.**

- The metering edits of `ca-canary` files change visibility only: six items of `charging_rspace.rs`, `guard_holds` of `match.rs` and `comm_records` of `seal.rs`. The other base edits of the metering register `embed` and `ann` in `system_processes.rs` and add the arms of `delta_sigma.rs`.
- The search walk of `ca-canary` takes a persistent trigger once for each position of its waiter. So priced play refuses a fire that binds one persistent incoming record at two positions. Legacy replay of the host log of the same fire fails too.
  The test `space_store_handle_priced_walk_refuses_a_persistent_incoming_bound_twice` pins both facts. This limit comes from `ca-canary`, and ruling B8 keeps it.

**Reason.** The metering of `ca-canary` refines the metering of the old base, and the user is not in charge of its consensus protocol (ruling B8).
One charging path for host and space operations keeps the phlo of a space operation equal to the phlo of its rows as host operations. This holds in play and in replay.

### <a id="decision-158"></a>Decision 158: A job whose staging fails after its readiness check commits what it staged

| Field | Value |
|---|---|
| Date | 2026-12-08 |
| Status | In force |
| Amends | Rule R6 of [decision 156](#decision-156) |
| Related | [Decision 156](#decision-156), [decision 157](#decision-157), the lease rule TH-9 of the [specification](specification.md) |

**Statement.**

- A job whose staging raises an error after `CHECK-READY` commits the operations that it staged before the error, as play staged them. Then it raises the error.
- When the job staged nothing, it logs its first event as a stored operation with no COMM, and raises the error.
- Under the v6 meter, the commit takes the hold of the staged COMMs. A refused hold applies rule R7: the job excludes the last user fire and stages again.
- With no user fire left, the job logs its stored anchor. Then it raises the error when the last staging failed.
- Replay follows the rows (rule R5) and reaches the same state. It raises the same error at the same place.
- Each error after `CHECK-READY` gets a record. A check that reads only the config and the input runs before `CHECK-READY` in both modes, and its failure needs no record.
- The deploy fails in play and in replay, so the rollback of `ca-canary` removes the rows of the failed job.
- `spaces/generic.rs` implements the rule in `hold_staging`, `stage_first_stored` and `stage_failure`.

**User's words.** "Log failing staging (Recommended)". The question showed this text as the preview of that answer:

> R6 (revised). A job whose staging raises an error after CHECK-READY commits the operations that it staged before the error, as play staged them. Then it raises the error. - Nothing staged: it logs its first event as stored (the approved text). - Under v6 the commit takes the hold of those COMMs. A refused hold applies R7: exclude the last user fire and stage again. - R7 with no user fire left: log the stored anchor. Then raise the error if the last staging failed. Replay follows the rows (R5) and reaches the same state. It raises the same error at the same place. Every error after CHECK-READY gets a record, because R6 says "an error". ca-canary also keeps the COMMs and holds of a deploy that fails later.

**Measured.** Two effects of the rule showed in the unit tests of the families:

- The counter of a counter kind moves on a failed operation, because the anchor and the bump commit before the error.
- The lease check of rule TH-9 (`check_leases`) runs after the whole staging. So a transaction that fails with `NestedCommitGuard` first commits each fire and each store that it staged.

In both cases the deploy fails in play and in replay alike, and the rollback of `ca-canary` removes the rows.

The TLA+ model `RiggedSpaceReplayOrder.tla` checks the revised rule with the flag `FailPrefix` ([verification 5.4](verification.md#54-riggedspacereplayordertla)):

- The scenario `fail` holds a cell put, a take that fails the lease check of TH-9 after its fire, and a declared put.
- The 11 configurations pass with 273 to 36,009 states, and the complement of each of the 17 controls passes.
- The new control `FailFirstRowOnlyUnsafe` stages only the first operation of a failing job in replay, as rule R6 of [decision 156](#decision-156) did. It refutes exactly `VerdictAgreement`.

**Reason.** Replay must reach the same error at the same place, so it needs the rows that play committed before the error.
`ca-canary` also keeps the COMMs and the holds of a deploy that fails later.

### <a id="decision-159"></a>Decision 159: The volatile sweep removes data rows only

| Field | Value |
|---|---|
| Date | 2026-12-09 |
| Status | In force |
| Amends | Rule QF-8 of the [specification](specification.md#42-temp): the sweep keeps the root only in the case below |
| Related | [Decision 153](#decision-153), [I-4](#i-4) |

**Statement.**

- At the end of a root evaluation, the volatile sweep of temp and seq spaces removes their data rows only. The sweep of `ca-canary` in `ops_sweep.rs` does the same.
- The waiting continuations and the join records of those spaces stay in the trie as dead entries. No name reaches them after the sweep.
- The merger of `ca-canary` (`state_change.rs`) does not change. The fix `798dc5772` of the old base does not move.
- So the sweep keeps the root of the deploy only when each change of the deploy is a data row of a swept channel.

**User's words.** "Data-only sweep (Recommended)".
The question asked whether the sweep removes data rows only. The other option moved the fix `798dc5772` of the old base to `ca-canary` as a base edit.

**Measured.**

- Before the change, the full sweep removed the join records of 52 consumes in 30 family programs. The merger of `ca-canary` panics on such a consume with "Tuple space inconsistency found".
- The Rocq model `VolatileSweep.v` proves the new statements `sweep_exact`, `sweep_complete` and `sweep_root_neutral` with no axiom of the repository. Each of its five new negative controls fails, as it must.
- The TLA+ model `CheckpointReplay.tla` checks the data-only sweep with the new controls `DataResidueUnsafe` and `FullSweepUnsafe`.

**Reason.** The merger of `ca-canary` looks up the join record of each consume that a deploy affects, and it panics when the record is missing.
The full sweep of the old base removed that record, and only the fix `798dc5772` of the old base lets the merger accept it.
A data-only sweep needs no base edit, as ruling B8 asks, and `ca-canary` sweeps data rows only for the same reason.

### <a id="decision-160"></a>Decision 160: The checkers and the formal models keep the evidence that holds on `ca-canary`

| Field | Value |
|---|---|
| Date | 2026-12-09 |
| Status | In force |
| Amends | The class E list of the base change ([decision 153](#decision-153)) for the test inventory of the legacy branch. Headline H19 and the premise `WF Sc` of the Rocq theory `EventCorrelation.v`. The set configurations of the TLA+ gate |
| Related | [Decision 36](#decision-36), [decision 50](#decision-50), [decision 118](#decision-118), [decision 156](#decision-156), [decision 157](#decision-157) |

**Statement.**

- **Ruling B12.** The test inventory `test-vectors/legacy-test-inventory-ff479042.json` moves to the branch.
  The checkers `check-test-port-ledger.py` and `generate-test-port-ledger.py` compare the test-port ledger with it.
- **Ruling B13.** `CheckpointReplay.tla` keeps the replay rule of [decision 36](#decision-36): an unpaired replay fire stops with `ReplayDivergence`.
  Its header names the rigged replay of `ca-canary` and the comparisons of Casper ([design section CA6.3](design.md#ca63-limits-of-the-verification)).
- **Ruling B14.** The charges of a space operation keep their present models: `RiggedSpaceReplayOrder.tla` and the proofs of [design section CA3](design.md#ca3-correctness-of-the-rigged-replay-order).
  No Rocq theory models them.
- **Ruling B15.** The TLA+ gate checks the set over the two distinct collections `c1` and `c2`.
  The safe configuration `MC_JoinCascade_SetDistinct.cfg` checks four rounds, and the control `NoSetCascadeDistinctUnsafe.cfg` must refute exactly `QuiescentNoPendingMatch`.
- **Ruling B16.** `EventCorrelation.v` loses headline H19 (`directive_fails_closed`) and the definitions `sg_src` and `sg_start`, which only H19 used.
  The proofs gate expects 288 closed headlines, 18 of them in `EventCorrelation.v`.
- **Ruling B17.** `op_sim` and the run theorems that only passed the premise `WF Sc` on lose that premise.
  These are `run_sim_gen`, `run_sim_fresh`, `peek_restores_sim`, and the headlines H1, H2, H10 and part 1 of H11.
  The lemmas that prove `WF` keep it.

**User's words.** The owner answered six questions in two dialogs.

| Ruling | Question | Answer |
|---|---|---|
| B12 | "Legs 43 and 44 of the 48 checker commands check the test-port ledger (docs/rspace/reified-rspaces/verification/test-port-ledger.json) against test-vectors/legacy-test-inventory-ff479042.json. The approved M1 class E list put that inventory in class E with the reason 'No reader', but those two local checkers read it, and its content (the tests of the legacy branch ff479042) does not depend on the base. What should happen to it?" | "Carry the inventory (Recommended)" |
| B13 | "CheckpointReplay.tla still models the replay rule of decision 36: an unpaired replay fire stops with ReplayDivergence. On ca-canary, rigged replay follows the record instead (rules R3 and R5), and Casper rejects a forged log by comparing the post-state hash, the status and the cost. Both rules agree on honest logs, and the model checks that case. No model checks that Casper's comparisons also reject every forged log that decision 36 rejects. How should CheckpointReplay be handled?" | "Keep with notes (Recommended)" |
| B14 | "Only RiggedSpaceReplayOrder.tla (VerdictAgreement and the charge-order controls) and the proofs of design section CA3 model the charges of a space operation (issue, search and result, cost mapping C1.1). No Rocq theory models them, and the retired Legacy mode of CheckpointReplay (Option P, invariant U13) stays retired. Is that enough?" | "Enough as is (Recommended)" |
| B15 | "Every set configuration of JoinCascade.tla uses one collection with a repeated group. ca-canary drops a join that names one channel twice, so the only set join that Rholang reaches is over two distinct collections. One run over distinct collections (851,144 states, no guards, MaxOps 4) found no violation, but no gate configuration checks that case. Add such configurations to the TLA+ gate?" | "Add to the gate (Recommended)" |
| B16 | "Rocq headline H19, directive_fails_closed in EventCorrelation.v, is vacuous on ca-canary, because ca-canary has no replay directive. The theorem still holds for the abstract observer of the theory. Keep it?" | "Remove it" |
| B17 | "The premise 'WF Sc' of op_sim and of the run theorems of EventCorrelation.v is now unused on ca-canary. Keep it, so that the headline statements keep their form, or remove it now?" | "Remove it now" |

**Measured.**

- With four rounds, `MC_JoinCascade_SetDistinct.cfg` has 9,021,366 distinct states and depth 5, and TLC finds no violation.
- `NoSetCascadeDistinctUnsafe.cfg` refutes exactly `QuiescentNoPendingMatch` at 21,210 distinct states.
  Its complement holds the other invariants on 9,022,038 distinct states.
- With five rounds, TLC found no violation in 220,810,361 distinct states, and 204,181,442 states were still on its queue.
  A disk watchdog stopped that run when the free disk fell to 14 GiB.
  The growth of the set configurations from four to five rounds gives an estimate of 300 to 345 million states.
- Variants of `FreeClassUnclaimedUnsafe.cfg` and `FreeClassTwiceReachable.cfg` over the distinct collections find no violation and no witness in 851,144 distinct states.
  Their hazards need the repeated group `<c1,c1>`, so the gate keeps those two configurations over that group only.
- The proofs gate passes with 288 closed headlines and 444 negative checks.
  `rocqchk` reports no axiom for `EventCorrelation.v` and `SpaceFactory.v`.

**Reason.**

- B12: the inventory lists the tests of one commit of the legacy branch, so its content holds on every base.
  Two checkers read it, so the class E reason "No reader" did not hold.
- B13: on an honest log, both the rule of decision 36 and rigged replay give the result of play, which the model checks (T6).
  `RiggedSpaceReplayOrder.tla` checks a dropped space record with the invariant `RecordComplete` (base edit E4).
- B14: the charges follow the order of a host operation, and `VerdictAgreement` and the charge-order controls of `RiggedSpaceReplayOrder.tla` check that order.
- B15: `ca-canary` drops a join that names one channel twice, so the set joins that Rholang reaches name two distinct collections.
  The control refutes `QuiescentNoPendingMatch` with four rounds, so four rounds reach the hazard of the set cascade ([decision 50](#decision-50)).
  Five rounds need more disk than the development host has.
- B16: `ca-canary` has no replay directive, so H19 was vacuous on the branch.
- B17: on `ca-canary`, `put_continuation` always inserts, and `store_rel` compares lists of continuations up to permutation.
  So no step of `op_sim` uses `WF`.

### <a id="decision-161"></a>Decision 161: A persistent send to a recorded process aborts at the send again

| Field | Value |
|---|---|
| Date | 2026-12-09 |
| Status | In force |
| Amends | On `ca-canary`: [decision 106](#decision-106), and its change of item A21 of [decision 32](#decision-32). That pass also covered the recorded kind processes of [decision 127](#decision-127) |
| Related | [Decision 152](#decision-152), [decision 153](#decision-153), [decision 157](#decision-157), the rules KH-2 and KH-3 of the [specification](specification.md) |

**Base facts.**

- `ca-canary` has no rule P2 of DR-114. So no rule fails a persistent send to a recorded process at its fire.
- After each call, the persistent datum produces again, so the send calls the process again until the deploy runs out of phlo.
- On that retry branch, `join_comm_tasks` drops the output of the recorded process (`rholang/src/rust/interpreter/reduce.rs:311-330`). So play records no output, and rigged replay cannot reproduce the calls.
- The base process `gpt4` has the same defect. Ruling B8 keeps the code of `ca-canary`, so the branch does not fix it.

**Statement.**

- Rule A21 judges the recorded processes again, as before [decision 106](#decision-106).
- `check_persistent_send` aborts a persistent send to `embed`, to `ann` or to a recorded kind process with `PersistentOpCall` (`rholang/src/rust/interpreter/reified/system_channels.rs:143-158`).
- The abort comes at the send, before any service call. So the event log of the deploy holds no event on the op channel.
- The function `is_recorded_process` of the old head is gone, because nothing reads it.
- A deploy that names a Reified URN runs as it ran before the base change.

**User's words.** The first question said that a persistent send to `embed` or `ann` repeats until the deploy runs out of phlo.
It said that rigged replay of such a deploy fails, and that decision 106 relied on rule P2, which `ca-canary` does not have.
The user answered: "How is this handled with the default rspace? Why can't we handle it the same way for `rho:vectordb:embed`?"
The measurement below answers that question: the default rspace has the same defect for `gpt4`.
A second question asked whether the Reified URNs count as space syntax in ruling B8.
The user answered: "I don't understand, are you saying a deploy that tries to use a reified rspace by URN should fail? Explain and ask again."

Then the user wrote: "Why all the questions about consensus and deployment changes? We are not designing new protocols, here! Just ensuring they work for the reified rspaces, as was already done before the rebase against ca-canary! What is confusing you about the intended behavior, why are you trying to change it?"
So the branch keeps the behavior of the old head, with changes on the Reified side only.
Before the base change, a persistent send to a recorded process failed the deploy before any service call. Rule A21 now gives that result at the send.

**Measured.**

- A diagnostic test outside the repository played the base process `gpt4`. One plain send cost 509 phlo, and rigged replay reproduced it.
- A persistent send with the phlo limit 2036 ran out of phlo at the cost 2036, after 20 log events. Rigged replay of its log failed with `SearchMismatch`.
- Before this decision, the test of `embed` and `ann` with a persistent send failed the same way, with `SearchMismatch` in rigged replay.
- After this decision, four tests pass: `persistent_sends_abort_on_every_call_op_and_every_handle`, `a_kind_registered_in_a_test_plugs_into_the_registry`, `vectordb_embed_and_ann_reject_params_and_persistent_sends` and `prop_persistent_op_call_aborts`.
- The property `prop_persistent_op_call_aborts` now draws `embed` and `ann` among its op channels. The evidence is in pgmcp note 32652.

**Reason.** Decision 106 let the send pass only because the old base failed it at the fire.
On `ca-canary`, the pass gives a loop that replay cannot reproduce, so a block with such a deploy fails validation.
The abort at the send keeps the result of the old head with no base edit, as ruling B8 asks.

### <a id="decision-162"></a>Decision 162: The Reified scripts pin the Chroma image, and `docker/shard.yml` stays as on `ca-canary`

| Field | Value |
|---|---|
| Date | 2026-12-09 |
| Status | In force |
| Amends | On `ca-canary`: the item of [decision 61](#decision-61) on `docker/shard.yml`, and its amendment by [decision 109](#decision-109). It drops the base edit E25 of the [base edit register](design.md#ca5-base-edit-register) |
| Related | [Decision 113](#decision-113), [decision 153](#decision-153), [decision 157](#decision-157) |

**Statement.**

- `docker/shard.yml` stays as on `ca-canary`, and the branch does not edit it.
- So the Docker shard gives no node `CHROMA_ENDPOINT` or `CHROMA_DATABASE`. A node without a valid endpoint installs the unavailable mirror (`rholang/src/rust/interpreter/reified/vectordb_services.rs:446-456`).
- The Bash file `scripts/verify-reified/chroma-image.sh` pins the ChromaDB image by its digest in the variable `CHROMA_IMAGE`. No other file holds the pin.
- The live scripts `chroma-live.sh` and `node-cli-examples.sh` read the pin from that file. Each live run starts its own Chroma server from the pinned image.

**User's words.** "Drop E25, pin in scripts (Recommended)".
The question said that E25 pins the image by its digest, and that it gives each node `CHROMA_ENDPOINT` and its own `CHROMA_DATABASE`.
It also said that Reified RSpaces work without E25, and that only the two live scripts read the digest from `docker/shard.yml`.
The answer restores the file of `ca-canary`, so no base file changes for Chroma.

**Measured.** The diff of `docker/` against `4ae48140c` is empty.
The two live scripts take the same digest as before, so the live runs start the same server.

**Reason.** Ruling B8 allows a base edit only where Reified RSpaces cannot work without it.
The mirror is optional, and the live legs start their own server. So E25 is not necessary.

### <a id="decision-163"></a>Decision 163: The staged view reads a list of the store only when an operation searches it

| Field | Value |
|---|---|
| Date | 2026-12-10 |
| Status | In force |
| Amends | On `ca-canary`: the read of the [staged view](glossary.md#staged-view). Before, the first operation of a transaction on a channel copied each record of the channel into the view |
| Related | [Decision 153](#decision-153), [decision 156](#decision-156), [decision 157](#decision-157), [decision 164](#decision-164), the [staged view on `ca-canary`](design.md#ca7-the-staged-view-on-ca-canary) in the design |

**Problem.**

- On the tree of M10, the timed test of R.10 failed its bound. From 1,000 to 2,000 queue offers, the reverse replay took 4.00 times as long, and the bound is 2.5 for each doubling.
- At 8,000 offers, the reverse replay took 122.2 s.
- A uProf profile of 2,000 offers took 8.33 s of CPU time. Of that time, 3.39 s (40.7 %) went to 16 functions that copy or drop values of `models::rhoapi`.
- The first operation of a transaction on a channel loaded the whole list of the channel through `TxnStore::data`.
- That read called `get_data` of the hot store, which copies each record (`rspace++/src/rspace/hot_store.rs:588`, with `owned` at `hot_store.rs:254`).
- So each offer copied the records of its collection, and a replay of $`n`$ offers copied $`O(n^2)`$ records.

**User's words.** The user asked: "Which offers are you referring to? Is this something specific to reified rspaces? Why weren't the costs associated with deep copying taken into consideration in the design and implementation? What is the most principled solution? Why wasn't it chosen for the implementation? Answer me and then ask again."
After the answer, ruling B19 was "Copy-on-write view (Recommended)". The text of that option was this:
"O1 on ca-canary: the staged view keeps its own effects as an overlay, loads a channel only when an operation must search it, and shares records through the existing `get_data_arc`. No base edit. Events, charges and state must not change, and the bench contract staying byte-identical checks that. The 2.5x bound of R.10 stays. Then the rspace++ and rholang crate tests, N4, the timed test, the benches, the mutants, clippy and fmt run again."

**Statement.**

- A data entry of the view has two forms (`DataEntry`, `rspace++/src/rspace/space_store_handle.rs:1473-1476`):
  - `Unread { added }` holds the records that the transaction stored, in staging order. It holds no record of the store.
  - `Read { records }` holds the list of the host, with the effects of the transaction applied.
- A store on a channel adds an unread entry (`touch_data`, `space_store_handle.rs:1530-1535`). Each store on an unread entry appends its record to `added`, and it reads no record of the store (`put_datum`, `space_store_handle.rs:1641-1657`).
- The first search of a channel reads the list of the store one time (`load_data`, `space_store_handle.rs:1548-1567`). It takes the records $`s`$ of `get_data_arc` (`rspace++/src/rspace/hot_store.rs:590-602`), which shares each record through one pointer.
- The read entry is then $`\mathrm{rev}(a) \mathbin{+\!\!+} s`$, where $`a`$ is the list `added` of the unread entry.
- A read entry takes each later store at its head. A fire removes the records at their claimed positions, as before (`remove_records`, `space_store_handle.rs:1714-1742`).
- The continuation list of a join group has the same two forms (`ContinuationEntry`, `space_store_handle.rs:1479-1486`). A park on an unread group appends its continuation (`touch_continuations`, `load_continuations` and `put_continuation`, `space_store_handle.rs:1571-1614` and `1748-1764`).
- A read of the store that fails changes no entry, and the operation fails with the error of the read.
- The view adds the same keys as before, so rule R0 of the replay design reads the same keys (`loaded_beyond`, `space_store_handle.rs:1848-1854`).
- The searches read the records through the shared pointers, and a fire copies only the records that it binds.
- No base file changes.

**Measured.**

- The timed test ran two times, each on one idle pinned CPU. The reverse ratios of the three doublings were 1.99, 2.13 and 2.11, and then 2.09, 2.13 and 2.15.
- At 8,000 offers, the reverse replay took 2.40 s and 2.34 s, against 122.2 s before this decision.
- The uProf profile of 2,000 offers took 1.41 s of CPU time, against 8.33 s. The copies and drops of `models::rhoapi` values took 0.09 s (6.4 %), against 3.39 s (40.7 %).
- Ten captures of the 154 bench cases ran with this view. In 143 cases, each run gave the values of the contract v3 byte for byte. The contract v3 holds the values of the eager view.
- The other 11 cases race a send and a receive on one channel, and only their phlo varied. That phlo depends on the order of arrival, which the reducer of `ca-canary` leaves open. So [decision 165](#decision-165) removes it from the contract.
- [Section CA7.7 of the design](design.md#ca77-measurements) gives each measurement, and [section 37.9.1 of the verification dossier](verification.md#3791-the-timed-replay) gives the runs.

**Reason.** The eager read copied each record of a list for an operation that searched only the head of the list, or that added one record.
In each form, the list that a search reads is the list of the eager view ([section CA7.5 of the design](design.md#ca75-correctness)).
So the events, the charges and the state do not change.
The shared records of `get_data_arc` remove the copies with no base edit.

**Correction.** An earlier answer to the user said that a queue offer reads no records. That is not exact.
A fresh queue offer reads the length of its side (`side_len`, `rholang/src/rust/interpreter/spaces/generic.rs:1600-1606`), and that read loads the list.
So the offer copies one pointer for each record of the list, and no record. [Section CA7.6 of the design](design.md#ca76-cost-and-the-known-limits) gives this limit.

### <a id="decision-164"></a>Decision 164: Replay reproduces the error codes of play as a multiset

| Field | Value |
|---|---|
| Date | 2026-12-10 |
| Status | In force |
| Amends | The replay certification of the test harness of M6 ([decision 156](#decision-156)). Before, replay had to give the error codes of play in the order of play |
| Related | [Decision 153](#decision-153), [decision 163](#decision-163), ruling B8 of [decision 157](#decision-157) |

**Base facts.**

- `inj` awaits the fired bodies of a deploy in the order in which they register in its dispatch scope (`rholang/src/rust/interpreter/reduce.rs:649-681`, `pop` at `reduce.rs:221`).
- `spawn_deferred_dispatch` starts the task of a body before it registers the handle of that task (`rholang/src/rust/interpreter/reduce.rs:687-705`).
- So a body that a running body fires can register before the body that fired it. Then its error comes first in the error list of the deploy.
- These functions are byte-identical to `ca-canary` at `4ae48140c`.
- Casper compares only the failure flag and the cost of a replayed user deploy (`casper/src/rust/rholang/replay_runtime.rs:622-635`).

**Statement.**

- Replay must give the error codes of play as a multiset. `error_code_multiset` sorts the codes of an error list (`rholang/tests/support/session.rs:118-122`).
- `verdict` and `assert_block_certified` compare the multisets of play and replay (`rholang/tests/support/certify.rs:828-831` and `1021-1025`).
- The other comparisons of the suites do not change. Each of them compares at most one code, or it requires that replay has no error.
- No base file changes.

**User's words.** No question went to the user, because ruling B8 settles the choice: "adapt reified rspaces to ca-canary rather than the other way around".

**Measured.**

- On the tree of [decision 163](#decision-163), the property `prop_mirror_tracks_the_writes_of_every_play` failed in 11 of 20 runs with the same inputs. Play and replay gave `CapacityExceeded` and `DimensionMismatch` in two orders.
- A diagnostic test outside the repository played the host deploy `for (_ <<- @"host-names") { @"host-z"!(1 / 0) | for (_ <<- @"host-w") { @"host-y"!("a" + 1) } }` 400 times. It uses no space syntax.
- Play gave the two codes in one order 249 times and in the other order 151 times. The order of replay differed from the order of play in 170 runs.
- After this decision, the property passed 20 of 20 runs. The evidence is in pgmcp note 32856.

**Reason.**

- The order of the errors of a deploy is not a property of the deploy. Two plays of one deploy can give two orders, so no replay can reproduce the order.
- Casper does not compare the errors. So the multiset is the strongest check of the errors that the base defines.
- A fixed order needs a change of `spawn_deferred_dispatch`. Reified RSpaces work without that change, so ruling B8 does not allow it.
- Decision 163 made the staging faster. That can change which task registers first, and the two earlier runs of the property on `ca-canary` passed.

*Changed by [decision 166](#decision-166): when play marks a recorded call as failed, replay gives `CanNotReplayFailedNonDeterministicProcess` in the place of the error of that call. Before, this entry required the error codes of play in each replay.*

### <a id="decision-165"></a>Decision 165: The bench contract holds no phlo of a deploy that races a send and a receive

| Field | Value |
|---|---|
| Date | 2026-12-10 |
| Status | In force |
| Amends | The contract of the benches ([performance section 2.4](performance.md#24-the-contract)) and the check of ruling B19 in [decision 163](#decision-163). Before, every class of `compare_of` held the phlo of its cases |
| Related | [Decision 153](#decision-153), ruling B8 of [decision 157](#decision-157), [decision 163](#decision-163), item 6 of [design CA6.1](design.md#ca61-behaviors-of-ca-canary-that-the-design-adapts-to) |

**Problem.**

- Ruling B19 of decision 163 used the contract v3 as a check. A capture with the view of decision 163 must equal v3 byte for byte. The capture of v3 ran on `ca-canary` with the eager view.
- Ten captures of the 154 cases ran on [tree C of the final verification](verification.md#371-the-tree-and-the-jobs), which holds decisions 163 and 164. They ran in two lanes of two CPUs each. In 143 cases, each run gave the value of v3 byte for byte.
- The other 11 cases are `send_receive` cases with 10 or 100 pairs, the host program included. Each gave 3 to 10 values of phlo, and their result and root equal v3 in every run.
- Twenty more runs on one CPU and on four CPUs gave `send_receive/priorityqueue/100` from 199,292 to 260,274 phlo, and v3 holds 238,300.
- In the same runs, `send_receive/host/100` gave from 44,940 to 80,092 phlo, and v3 holds 79,944. That program runs no space code.
- The reducer of `ca-canary` runs each term of a par as a task of its own (`rholang/src/rust/interpreter/reduce.rs:611-615`). The search charge prices the store that each operation finds (`rholang/src/rust/interpreter/accounting/costs.rs:115-126`).
- So the phlo of a send and a receive that race on one channel depends on the order of arrival, which the reducer leaves open. The check of a bench plays the deploy and does not replay it (`Chain::evaluate`, `rholang/tests/support/certify.rs:627-637`).

**User's words.** The user asked: "what about the benchmark needs to be byte identical? this is against a different base branch so some things about the benchmark may certainly differ".
The answer was that ruling B19 compared the two views on one base, and not the two bases. The contracts v2 and v3 already differ ([section 37.8.1 of the verification dossier](verification.md#3781-the-contract-of-the-benches)).
Then ruling B20 was "Stop comparing it (Recommended)". The text of that option was this:
"The 25 cases compare only their result and root, and their phlo in the contract becomes null. compare_of already states this rule for any field that depends on arrival order. The other 129 cases keep comparing all their fields, with their current values."

**Statement.**

- `Compare` gets two classes (`rholang/benches/common/mod.rs`). `NoPhlo` compares the result and the root, and `ResultOnly` compares the result. The contract holds `null` for a phlo that the class does not compare.
- The 25 cases whose measured deploy starts a send and a receive of one channel together take these classes:
  - `send_receive` of the bag, the set, the VectorDB and the host program, and `concurrency/mixed_one_channel`, take `NoPhlo`. Before, they had the class `All`.
  - `send_receive` of the queue, the stack and the priority queue, and `queue_ordering/send_and_drain`, take `ResultOnly`. Before, they had the class `NoRoot`.
- In the contract v3, only the phlo of the 25 entries changes, to `null`. The other 129 entries keep each byte.
- The reply of a method call (`!?`) and the forwarder on `out` of `with_space` also race. Only a chain of COMMs enables their send, so their cases keep their classes.
- No base file changes.

**Measured.**

- A capture with the new classes checked the 129 other entries against v3, and all of them passed. It changed 50 lines of the file: the 25 phlo values to `null`.
- The check of the new contract passed in 18 of 18 bench runs, in three lanes of one, two and three CPUs.
- [Section 37.8.2 of the verification dossier](verification.md#3782-the-racing-cases) gives each run.

**Reason.**

- The rule of `compare_of` already says that the contract holds no field that depends on the order of arrival in a `par`.
- On `ca-canary`, the phlo of a racing deploy has no stable value, and ruling B8 keeps the meter of `ca-canary`.
- The tests check the cost of a racing program against the replay of one play (item 6 of design CA6.1). The 129 other entries keep the check of the charges, the events and the state.

### <a id="decision-166"></a>Decision 166: Replay refuses a recorded call that failed in play

| Field | Value |
|---|---|
| Date | 2026-12-10 |
| Status | In force |
| Amends | The test `vectordb_embed_out_of_phlo_rejects_output` of M6, and [decision 164](#decision-164) for a recorded call that failed in play. Before, the test required the error of play in replay |
| Related | [Decision 68](#decision-68), [decision 113](#decision-113), [decision 156](#decision-156), ruling B8 of [decision 157](#decision-157), [cost rule C1.7](design.md#c17-recorded-processes) of the design, item 10 of [design CA6.1](design.md#ca61-behaviors-of-ca-canary-that-the-design-adapts-to) |

**Base facts.**

- When a recorded process fails, play marks the produce of its call as failed, and it keeps the error (`rholang/src/rust/interpreter/reduce.rs:853-866`).
- Replay refuses a produce that the log marks as failed, with `CanNotReplayFailedNonDeterministicProcess` (`rholang/src/rust/interpreter/reduce.rs:1004-1008`).
- The base process `gpt4` fails in this way when the produce of its reply fails (`ProduceFailureWithOutput`, `rholang/src/rust/interpreter/system_processes.rs:1697-1703`).
- These lines are the same as on `ca-canary` at `4ae48140c`. Casper compares only the failure flag and the cost of a replayed user deploy (`casper/src/rust/rholang/replay_runtime.rs:622-635`).

**Statement.**

- The process `embed` fails as `gpt4` fails (cost rule C1.7). `produce_recorded` keeps the output in `ProduceFailureWithOutput` (`rholang/src/rust/interpreter/reified/system_processes.rs:817-829`).
- The test requires that replay gives exactly `CanNotReplayFailedNonDeterministicProcess`, with the cost and the root of play. Replay must not ask the embedder.
- `assert_certified` checks each other field, as `verdict` does for any other test (`rholang/tests/support/certify.rs:865-874`).
- No other test and no base file changes.

**User's words.** No question went to the user, because ruling B8 settles the choice: "adapt reified rspaces to ca-canary rather than the other way around".

**Measured.**

- The chromadb leg of the final verification failed on this test. Five more runs failed in the same way.
- Play gave `ProduceFailureWithOutput` with the cause `OutOfPhlogistonsError`, and replay gave `CanNotReplayFailedNonDeterministicProcess`. The cost and the root agreed.
- No earlier run of the chromadb leg on the `ca-canary` tree is on record.
- After the change, the test passed in 5 of 5 runs.

**Reason.**

- The refusal is the behavior of `ca-canary` for each recorded process. Play and replay both fail with one cost, so Casper accepts the block.
- On the old base, native recording kept the output of the failed call, and replay gave the error of play. That mechanism does not move (cost rule C1.7).
- The test keeps the strict check of decision 164 for each other field.

### <a id="decision-167"></a>Decision 167: The merge of `ca-canary` at `3cf8b5eb4`, and one seal table for each space job

| Field | Value |
|---|---|
| Date | 2026-12-26 |
| Status | In force |
| Amends | The base revision of [decision 153](#decision-153). Before, it was `4ae48140c` |
| Related | [Decision 157](#decision-157) with ruling B8, [decision 156](#decision-156), [the base edit register](design.md#ca5-base-edit-register) |

**Statement.**

- The branch merges `origin/ca-canary` at `3cf8b5eb4`. The merge adds no base edit.
- A space job runs with its own seal table (`run_job`, `rholang/src/rust/interpreter/reified/runtime.rs`). The body that fires after the job uses the table of the run.
- `hold_comms` computes the owners of a body only for a gated receive, and it runs in an attribution span, as `seal::admits_comm` does.
- The hold of a space COMM reads the owners of the body of the program, and not those of its envelope. Play uses them in `hold_comms`. Replay holds the rest of these needs in `hold_replayed_body`, before `hold_replayed_comm` of `ca-canary`.

**Base facts.**

- `ca-canary` now keeps the owners of a continuation body in a table for each run. The key is the random state of the body, and an entry serves one seal record (`seal::body_facts`).
- A parked waiter of a space holds the body inside an envelope, with the random state and the seal of the body. So the envelope and the body have the same entry.
- An envelope has no seal of its own. With one shared table, the body would lose its own seal owner, and the firing would have the wrong bound.
- The owner scan of `ca-canary` reads the elements of a list, so an envelope shows each signer that its body names. It does not show a signer that the seal of the body gives by index.
- An amount of REV is now a 256-bit number.
- With report capture, a validator now replays a block on `ReportingRspace`. So the mode `SpaceMode::Reporting` takes part in validation.

**Measured.**

- Without the table of the job, the test `a_job_does_not_leave_the_facts_of_a_parked_envelope_to_its_body` finds no owner in the place of the signer.
- The test `a_parked_waiter_holds_what_the_same_host_receive_holds` compares the hold of a space COMM with `seal::holds_comm` for the same receive on a host channel. It covers three envelopes, a signer by index and by name, play and replay, and an empty wallet. Without the part of play or the part of replay, the signer by index is not in the hold, and the test fails.
- The test `n4_report_capture_replays_space_blocks` replays space blocks with report capture and without it.
- `ca-canary` changed three captured sources: `Dir.rho`, `Fs.rho` and `PoSV6.rhox`. An export of `ca-canary` with its own parser gives the new entries, and the 208 other entries are equal.
- `ca-canary` added two fields to `CasperMessage.proto` for the paging of the state sync. The schema pin takes the digest of that file.

**Reason.** Ruling B8 keeps the metering of `ca-canary`. The table of the job and the owners of the hold are in Reified code only. Each firing keeps the bound that it had before the merge. The hold covers each wallet of that bound, as on `ca-canary`.

## Minimal-footprint revision: M-1 to M-5

On 2026-10-04 the user asked to "only modify what is required for reified rspaces and certainly not touch casper unless it is absolutely required … that was the purpose of the realignment".
The revision overrides the architecture details of the plan wherever they conflict.

### <a id="m-1"></a>M-1: Counter meta-channels and merge check #1

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force, scope widened by [decision 31](#decision-31) |
| Supersedes | The ledger decisions "write_exclusive + check #4" and "ord = max+1, no separate counter" (with M-2) |
| Replaces | `Produce.write_exclusive`, `ProduceEventProto.writeExclusive = 8`, merge check #4, the `EventLogIndex` changes, the event converter mapping, and the replay flag verification |
| Footprint | Zero changes in `casper/src`, the rspace++ merger, the event structs, and the protobuf events |
| Related | [Counter meta-channel](glossary.md#counter-meta-channel), [merge](glossary.md#merge), [decision 11](#decision-11) |

**Statement.**

- Cross-branch conflicts for ordered collections come from sequence-counter meta-channels and the existing merge check #1 (`rspace++/src/rspace/merger/merging_logic.rs::conflicts`).
- Each ordered collection gets one version counter $`S(\mathit{sid}, \mathrm{key}(c))`$. The collection is one queue, stack, or cell channel $`c`$, or one whole priority queue.
- The counter datum is wrapped in an envelope, never a bare number.
- Every state-changing operation touches the counter: each write, each removal (also a delivery to a persistent waiter), and each waiter park or removal.
  *Widened by [decision 31](#decision-31) to every operation on an ordered collection, also a peek and a fire that changes no state.*
- Each such operation consumes the counter datum and produces it again incremented, through a synthesized Consume, COMM (with empty `peeks`), and Produce.
- A write stores the counter value as the `ord` of its record ([M-2](#m-2)).
- A peek changes no state and does not touch the counter.
  *Superseded by [decision 31](#decision-31): every operation on an ordered collection touches the counter, also a peek and a fire that changes no state.*
- One counter covers a whole priority queue, because a dequeue reads that the higher levels are empty.
- The first operation on a collection creates its counter by consuming the space counter $`S(\mathit{sid})`$. The factory creates $`S(\mathit{sid})`$ in the creation block of the space.
- Bag, set, and VectorDB use no counters, so they commute exactly as ordinary host channels do.
- Each state-changing operation on an ordered collection emits three extra events: the counter Consume, COMM, and Produce.
  *Since [decision 31](#decision-31), every operation on an ordered collection emits these three events.*
- Formal verification: a `CounterConflict` TLA model and a standalone Rocq module replace the `ExclusiveWrite` and check-#4 artifacts.
- The Rocq module is `formal/rocq/reified_rspaces/theories/CounterConflict.v`.
- The Rocq module restates check #1 and proves `ordered_writes_race_on_counter` and `unordered_writes_commute`. The `merge_algebra` theories and `check-merge-algebra-ALL.sh` do not change.

**User's words.** The section quotation above.

**Reason.** The plan gives three arguments.

*Order fabrication.* Without a counter, branch A could enqueue $`d_1`$ and then $`d_3`$ in one deploy while branch B enqueues $`d_2`$.
A tie-broken merge could then yield $`d_1, d_2, d_3`$, which no serialization of whole deploys produces.

*Crossed stacks.* Removals must touch the counter too.
Branch A pushes $`X`$ onto stack $`s_1`$ and pops $`U`$ from $`s_2`$.
Branch B pushes $`Y`$ onto $`s_2`$ and pops $`T`$ from $`s_1`$.
Let $`c_1`$ and $`c_2`$ be the counter data of $`s_1`$ and $`s_2`$.

Without counters on removals, the destroyed sets $`\{c_1, U\}`$ and $`\{c_2, T\}`$ are disjoint, and checks #1 to #3 stay silent.
But A then B makes B pop $`X`$, and B then A makes A pop $`Y`$.
Neither order yields the merged state.

*Within-block chains.* Inside one block, `block_index.rs` groups deploys into chains only through `merging_logic::depends`.
With the counter, the second deploy on a collection consumes the counter that the first deploy produced, so both deploys join one chain.
For ordinary channels, the within-block case is a latent baseline defect.
It goes to the casper owners as a finding and is not fixed here.

The independent arbitration pass of 2026-10-04 confirmed M-1 for writes. It refuted the earlier claim that removals need no counter, and the plan folds that correction into M-1.

### <a id="m-2"></a>M-2: Space-owned record envelope

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Supersedes | The ledger decision "ord = max+1, no separate counter" (with M-1) |
| Replaces | The `Datum` and `WaitingContinuation` fields `ord` and `meta`, the record trailer codec, the serializer and native-mirror changes, the hot-store identity extension, and `hash_consume_with_meta` |
| Footprint | Zero host struct or serializer changes. Leaf bytes keep the existing format. |
| Related | [Record envelope](glossary.md#record-envelope), [I-5](#i-5) |

**Statement.**

- Space records carry their metadata in a space-owned envelope inside the record payload.
- The `ListParWithRandom.pars` of a datum holds the envelope `(ord, priority, embedding)` plus the payload.
- The body of a parked continuation holds the envelope `(ord, query policy)` plus the original body.
- Only space agents read these records. Ordinary Rholang cannot reach the namespaced `0xE0` channels.
- Agents unwrap the envelope before matching, delivery, and dispatch.
- Consume identity already differs for each receive, because the random state of the continuation enters `hash_consume`.

**User's words.** The section quotation above.

**Reason.** The envelope keeps every host data structure, serializer, and identity unchanged.

### <a id="m-3"></a>M-3: Charging through the accounting observer

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force, revised 2026-10-04. [Decision 45](#decision-45) adds the legacy charges of a legacy deploy. [Decision 47](#decision-47) adds one accessor, and [decision 78](#decision-78) adds one test edit. [Decision 89](#decision-89) retires the host-work clauses and decision 78, and [decision 90](#decision-90) retires the legacy charges of Option P. On `ca-canary`, a space operation charges through the functions of `ChargingRSpace` in place of the observer ([decision 157](#decision-157)). |
| Replaces | `observe_space_work` on the accounting observer, edits to `accounting/costs.rs`, and the earlier `reserve_primitive` plan |
| Footprint | Zero edits to the cost-accounting module and the observer trait |
| Related | [I-12](#i-12), [phlo](glossary.md#phlo), [host work](glossary.md#host-work) |

**Statement.**

- Phlo comes from the existing RSpace accounting-observer protocol.
- `SpaceTxn` drives the protocol for every staged produce, consume, and COMM, exactly as the host RSpace does, in play and replay.
- At the baseline, only `Comm`, `RSpaceProduce`, and `RSpaceConsume` carry consensus cost (`accounting/mod.rs::consensus_cost_unit`).
- `MeteredMachine::reserve_primitive` is diagnostic only, with cost 0, so it cannot charge anything.
- Matching, attach, and rehydration work use the existing host-work (liveness) budget. The tools are the metered methods of the injected matcher (`get_metered`, `check_commit_metered`) and `reserve_host_work`.
  *Retired by [decision 89](#decision-89): the base removed host-work metering, so a space operation meters only its COMMs and the bytes that it stores.*
- The node charges host work before the work, independent of cache state.
  *Retired by [decision 89](#decision-89).*
- The Reified host-work cost functions live in a new `reified/costs.rs`.
  *Retired by [decision 89](#decision-89).*
- In a legacy deploy, each staged operation also pays the [legacy charges](glossary.md#legacy-charge) of its equivalent host operation ([decision 45](#decision-45), Option P).
  *Retired by [decision 90](#decision-90): the merge of `702496775` removes Option P.*

**User's words.** The section quotation above.

**Reason.** The observer protocol already charges every RSpace operation, so the campaign needs no edit of the cost-accounting module.

### <a id="m-4"></a>M-4: Replay consult through child modules

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | Retired by [decision 90](#decision-90) (C6, step D). The rigged replay modes of the spaces retire, so `ReplayRSpace` no longer implements `SpaceTxnHost`. `replay_rspace.rs` comments out `mod space_replay;`, and the file stays on disk. On `ca-canary`, [decision 156](#decision-156) restores the consult, and `replay_rspace.rs` declares `space_replay` again. |
| Replaces | The new `replay_consult.rs` refactor |
| Footprint | A one-line `replay_rspace.rs` hunk |
| Related | [Decision 19](#decision-19), [pairing](glossary.md#pairing) |

**Statement.**

- Replay consult reuses the existing private `ReplayRSpace` helpers: `matches`, `was_repeated_enough_times`, `get_comm_or_candidate`, `remove_bindings_for`, the produce counters, and the accounting helpers.
- The `SpaceTxn` implementation reaches the helpers from a child module that one line in `replay_rspace.rs` declares.
- The change needs no visibility change and no extraction refactor.

**User's words.** The section quotation above.

**Reason.** A child module can use the private items of its parent module, so no shared code moves.

### <a id="m-5"></a>M-5: Runtime-level cross-process harnesses

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Replaces | `casper/tests/reified/n2_cross_process.rs` and `restart_rehydrate.rs` |
| Footprint | Fewer casper test files |
| Related | [M-1](#m-1) |

**Statement.**

- The cross-process harness (N2) and the restart and rehydrate harness run at the rholang runtime level, from the runtime root after a checkpoint.
- They do not run through the `RuntimeManager` of casper.

**User's words.** The section quotation above.

**Reason.** The runtime level is enough for these harnesses, so casper gains fewer test files.

## Internal design decisions: I-1 to I-21

The plan marks these decisions as vetoable.
Plan approval on 2026-10-04 adopted I-1 to I-19, and the decision record dates each one.
The plan adds I-20 and I-21 on 2026-10-05, after the P2 and P4 work found the need for them.
The column "Amends" of the plan names the contract text that each decision changes.

### <a id="i-1"></a>I-1: Spaces are not ISpace implementors

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Amends | `rrs-rspace-interface (1)` to `(4)` |
| Related | [Space agent](glossary.md#space-agent), [space transaction](glossary.md#space-transaction) |

**Statement.** Space agents are not `ISpace` implementors. They use `SpaceStoreHandle` and `SpaceTxn`. The proposed `ISpace` changes (`suffix_key`, `priority`, `consume_with_query_specs`) are dropped.

**Reason.** One substrate owns checkpoint, replay, and reset (DELTA A). The required `produce_guarded` of F1r3lang then needs no new implementors on the Reified side. The `ISpace` surface stays smaller for the merge.

### <a id="i-2"></a>I-2: Single-channel handle forwarder

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force, revised 2026-10-04. [Decision 32](#decision-32) changes the forwarder argument. |
| Supersedes | The earlier join handle `[this, descriptor]` |
| Amends | None (new API) |
| Related | [Handle](glossary.md#handle), [I-16](#i-16), [merge](glossary.md#merge) |

**Statement.** A handle is a single-channel persistent receive on $`\mathit{this} = H(\mathit{sid})`$. Its body is an ordinary `ParBody` forwarder `OPS!(GByteArray(sid), args)` to the installed handle-op process. The `cost_authority` of the continuation is `None`.

*Changed by [decision 32](#decision-32), item A6: the forwarder passes the unforgeable channel `this`, as `OPS!(this, args)`, and not `GByteArray(sid)`. The method `config` reveals the space id, so a forwarder argument that holds only the space id could be forged.*

**Reason.**

- ScalaBodyRef handlers receive no channel (`dispatch.rs`), so the instance state must reach the handler another way.
- The earlier join `[this, descriptor]` is rejected. Merge check #3 (`block_index.rs::produce_touches_pre_state_join`) marks every produce on a channel with a pre-state join of length greater than 1.
- Such a produce conflicts with every concurrent branch, so every cross-block call would conflict.
- A forwarder costs one extra COMM per call. It gives the merge profile of an ordinary contract and needs no dispatcher change.
- The alternative was a dispatcher hook that passes channels to native bodies. It was rejected for its footprint.

### <a id="i-3"></a>I-3: Self-describing space names

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Amends | `rrs-spaces-port-core`, the item "channels stamped" |
| Related | [KIND](glossary.md#kind) |

**Statement.** Names created in a space are self-describing: they have the KIND N.

**Reason.** In-memory stamps are lost on reset, and DELTA A requires cross-block use.

### <a id="i-4"></a>I-4: Deploy-scoped temp and seq spaces

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force, revised 2026-10-04 |
| Supersedes | The earlier checkpoint filter |
| Amends | `rrs-spaces-port-core` and `rrs-consensus-replay (5)` |
| Related | [Volatile channel](glossary.md#volatile-channel), [sweep](glossary.md#sweep), [decision 19](#decision-19) |

**Statement.** Temp and seq spaces use the lowercase ephemeral KINDs and live for one deploy. Their operations emit ordinary events and accounting observations. At the end of the deploy, the runtime sweeps their data, continuations, and join entries through `SpaceTxnHost::sweep_volatile`.

**Reason.**

- The checkpoints of `ispace_impl.rs` and `replay_rspace.rs` do not change. The earlier checkpoint filter is dropped, and the arbitration showed that it would have missed replay.
- Suppressed events would make ephemeral operations phlo-free, because phlo comes only from observed RSpace operations.
- The FIPS rule "never written to disk" holds, because events carry only hashes and the state never reaches a checkpoint.
- Deploy scope does not depend on block packing.

### <a id="i-5"></a>I-5: Metadata in the envelope

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Amends | `rrs-persistence-substrate (1)` |
| Related | [M-2](#m-2) |

**Statement.** The priority of a priority queue, the embeddings, and the parked query policy live in the space-owned envelope ([M-2](#m-2)). There is no `ProduceEventProto.priority` and no `ConsumeEventProto.querySpecs`.

**Reason.** Host structs, serializers, and identities stay unchanged.

### <a id="i-6"></a>I-6: Canonical COMM produce sort

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Amends | `rrs-rspace-interface (5)` |
| Related | [COMM event](glossary.md#comm-event) |

**Statement.** Every COMM keeps the canonical produce sort. Deterministic ranking derives the delivery order of k results again.

**Reason.** The removal of the sort by codex (K5) broke the replay of legacy blocks.

### <a id="i-7"></a>I-7: Bare floats in the parser

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | Superseded by [decision 110](#decision-110) on 2026-10-27 |
| Amends | Keeps `rrs-parser-grammar (5)` |
| Related | [Decision 23](#decision-23) |

**Statement.** The tree-sitter parser implements bare floats as the contract says, which is a small change. `preprocess_floats` retires at the final pin.

*Superseded by [decision 110](#decision-110) on 2026-10-27: the node keeps `preprocess_floats`, so every float form of the base stays valid. The retirement at the final pin is dropped.*

**Reason.** The design agent suggested a deferral. The plan overrides that suggestion to avoid a known workaround.

### <a id="i-8"></a>I-8: Params only on factories and handles

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force. [Decision 112](#decision-112) changes the carrier of the params |
| Amends | `rrs-reducer (6)` |
| Related | [Decision 18](#decision-18), [inert](glossary.md#inert) |

**Statement.** Params are allowed on system channels only for factory and handle channels. The `PARAMS` tuple of [decision 18](#decision-18) carries them.

*Amended by [decision 112](#decision-112): the field `Send.params` carries the params in place of the `PARAMS` tuple. The reducer forwards them in a new `Expr` arm (O-1 of [decision 120](#decision-120)). The rule of this entry stays.*

**Reason.** Constructor keyword arguments need params. Every other system channel rejects params.

### <a id="i-9"></a>I-9: Sequential kernels without ndarray

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Amends | `rrs-spaces-port-core (7)` |
| Related | [Inner collection](glossary.md#inner-collection) |

**Statement.** The ndarray dependency is dropped. Kernels are sequential slice kernels.

**Reason.** Sequential kernels satisfy the no-threaded-accumulation gate trivially.

### <a id="i-10"></a>I-10: Optional priority bound

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Amends | The ledger note on D13 |
| Related | [Head-only matching](glossary.md#head-only-matching) |

**Statement.** The `priorities` parameter of a priority queue is an optional upper bound. There is no storage for each level.

**Reason.** The bound removes the legacy unbounded `ensure_capacity` denial-of-service issue.

### <a id="i-11"></a>I-11: Per-space scheduler footprint

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | Retired by [decision 90](#decision-90). [Decision 92](#decision-92) takes its role in native replay. |
| Amends | `rrs-reducer (2)` |
| Related | [Space transaction](glossary.md#space-transaction) |

**Statement.** The scheduler footprint of a space operation is a per-space key.

**Reason.** A per-space key is safe with joins and prefixes. A later benchmark decides any refinement.

**Note of decision 47 (2026-10-07).** The no-deadlock argument of native replay rests on this key (design v2, section 4.5).
The key keeps the transactions of one space in one conflict group, in operation order.
So every predecessor of a space row is complete when the row begins.
`NativeReplay.tla` checks `NoBlockedReadiness` with this key alone, without the native key [2, 0].

**Retirement (decision 90, 2026-10-25).** DR-132 of the base replaces the deterministic scheduler with racing evaluation, so no scheduler footprint exists.
Native replay of space transactions loses the ordering premise of this key, and the note of decision 47 lapses with it.
`NativeReplay.tla` no longer checks `ScheduleSpec`, which stays in the model as a comment.

[Decision 92](#decision-92) takes the role of the key in native replay. Each row of a space transaction names the counter channel `S(sid)` of its space.
The predecessor rule of the base then orders the transactions of one space, and `SpaceReplayOrder.tla` checks that replay does not stall.

### <a id="i-12"></a>I-12: Charging rules

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force, revised 2026-10-04. [Decision 89](#decision-89) retires its host-work clauses, and [decision 90](#decision-90) removes its legacy clause. On `ca-canary`, [decision 157](#decision-157) states its phlo clause through the charging functions of `ca-canary`. |
| Amends | `rrs-reducer (7)` |
| Related | [M-3](#m-3), [phlo](glossary.md#phlo), [host work](glossary.md#host-work) |

**Statement.** Charging follows the revised [M-3](#m-3):

- Phlo: the node observes every space produce, consume, and COMM, durable or ephemeral, exactly as a host RSpace operation.
- Liveness: attach and rehydration charge host work before decoding. The node reads the record count first, through `root_leaf_record_count`.
- Matching and candidate work use the host-work budget of the existing metered matcher.
- The node charges similarity and guard costs per candidate before it materializes the candidate.
- Charges never depend on cache state.
- The Reified host-work cost functions live in the new `reified/costs.rs`.
- Legacy deploys: each staged space operation pays the legacy charges of `ChargingRSpace` for its equivalent host call ([decision 45](#decision-45), Option P).

*Retired by [decision 89](#decision-89): DR-131 of the base removes host-work metering.*
*So the clauses on liveness, matching, similarity and guard costs, and the host-work cost functions lapse.*
*The phlo clause stays: a space operation meters its COMMs and the bytes that it stores. Its charges still never depend on cache state.*
*`reified/costs.rs` now holds only the fire-round cap of [I-21](#i-21), which is a liveness bound.*
*Removed by [decision 90](#decision-90): DR-134 of the base deletes the legacy meter, so the clause on legacy deploys lapses with Option P.*

**Reason.** The rule needs no edit of the cost-accounting module. `reserve_primitive` is diagnostic only at the baseline, so it is not a charging path.

**Note of decision 47 (2026-10-07).** In native execution, a space transaction reads its view through [metered view reads](glossary.md#metered-view-read).
Each first view load charges its key and its value only (P5 of design v2, headline H27).
The charge is the same on a cache hit and on a miss.
A cold load reads the history through the native reader with a meter that accepts every reservation, so the reader adds no charge.

### <a id="i-13"></a>I-13: Native replay fails closed for spaces

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | Superseded by [decision 47](#decision-47) on 2026-10-07. It was amended on 2026-10-06 by [decision 46](#decision-46). |
| Amends | None |
| Related | [Decision 19](#decision-19), [decision 47](#decision-47) |

**Statement.** Spaces fail closed in native execution.
Native play and native replay reject the first space operation of a deploy before any space work, with `SpacesUnsupportedInNativeExecution`.
The 2026-10-04 text covered native replay only, with the code `SpacesUnsupportedInNativeReplay`.

**Reason.** The 2026-10-04 reason was that only tests use `create_native_replay_env`.
That premise is false since the merge of [decision 44](#decision-44): proposer self-certification and validator replay run every offered deploy there.
One rule for play and replay makes a native space deploy fail in play, and native replay reproduces the failure.
[Decision 47](#decision-47) plans the full native support.

### <a id="i-14"></a>I-14: Unchanged empty-state hash

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force, revised 2026-10-04 by [decision 18](#decision-18). [Decision 112](#decision-112) changes the hash once. On `ca-canary`, the hash does not change ([decision 155](#decision-155)) |
| Amends | None |
| Related | [Decision 6](#decision-6), [decision 15](#decision-15) |

**Statement.** `empty_state_hash_fixed` does not change ([decision 18](#decision-18)), and its baseline test is a regression gate at every milestone. Milestone commits exclude only `Cargo.toml` (the `[patch]`) and `Cargo.lock`.

*Amended by [decision 112](#decision-112): `empty_state_hash_fixed` changes once, at the commit of decision 112, as in commit `d367bc11a` of the base. After that commit, its test is a regression gate again.*

**Reason.** Marker tuples leave every ordinary hash unchanged.

### <a id="i-15"></a>I-15: Self-describing matchers

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Amends | The user-agent API |
| Related | [Decision 8](#decision-8), [user agent-backed space](glossary.md#user-agent-backed-space) |

**Statement.**

- User-agent matchers are self-describing X ids. The single-channel persistent receive of a matcher forwards to the installed `OP_MATCHER`.
- The operation runs the metered matching of the injected `Match` implementation on the original `BindPattern`.
- Bodies are pure-`Par` receives with `EMap` patterns that hold the original continuation.

**Reason.**

- Matching semantics and host-work metering equal those of a native receive.
- A pure-`Par` `match` was rejected, because `eval_match` is unmetered.
- Forwarders need no dispatcher change.
- A wrapper agent can pass its matchers to a native handle, which decodes them from the id.

**Amendment (2026-10-10, P8 design v2 MO-1, [decision 77](#decision-77)).** The forwarder of a matcher calls `MATCHER_OP!(m, args)` with `args = [ret, proc]`, so the op has the arity 2, as `HANDLE_OP` takes `(this, args)`. The plan wrote the call as `OP_MATCHER!(m, ret, proc)`.

### <a id="i-16"></a>I-16: No multi-channel join in synthesized machinery

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Amends | None |
| Related | [I-2](#i-2), [join](glossary.md#join), [merge](glossary.md#merge) |

**Statement.** Synthesized machinery never uses a multi-channel join. Handles, matchers, bodies, and the `new` resume term use single-channel or nested receives.

**Reason.** Merge check #3 would make every later produce on such channels conflict with all concurrent branches. User-written joins keep the baseline join semantics.

### <a id="i-17"></a>I-17: Config as a canonical Par record

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force |
| Amends | None |
| Related | [KIND](glossary.md#kind), [decision 18](#decision-18) |

**Statement.** The space config is a canonical `Par` record on $`C(\mathit{sid})`$, not a new protobuf message.

**Reason.** The decision needs no new `.proto` file and no `models/build.rs` change. The record is self-describing and has a version tag.

### <a id="i-18"></a>I-18: Fixed-arity system processes

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force, revised 2026-10-04 |
| Amends | None |
| Related | [Factory](glossary.md#factory) |

**Statement.** Every Reified system process has a fixed arity. The reducer hook packs variadic factory arguments into one list.

**Reason.** `system_process_install` drops remainder bindings (`free_count = arity`). Packing avoids any change to that shared function.

### <a id="i-19"></a>I-19: Space id derivation

| Field | Value |
|---|---|
| Date | 2026-10-04 |
| Status | In force. [Decision 32](#decision-32) corrects the reason. |
| Amends | None |
| Related | [Space id](glossary.md#space-id), [decision 7](#decision-7) |

**Statement.** The space id is derived from the random state of the creating call:

```math
\mathit{sid} = \mathrm{next}\left(\mathrm{split}_{\mathtt{SPACE\_ID}}\left(\mathrm{split}_{\mathtt{0xE0}}\left(r_{\mathit{call}}\right)\right)\right)
```

A second creation of the same `sid` aborts with `SpaceAlreadyExists`.

**Reason.** The `sid` is unique for each creating message, so storage channels never cross branches. The abort stops the `Factory!!(…)` re-produce loop deterministically.

*Corrected by [decision 32](#decision-32), item A21: the abort alone does not stop the loop. The baseline never cancels the re-produce sibling of a persistent send. A persistent send to a factory or to a handle aborts the deploy instead.*

### <a id="i-20"></a>I-20: Derived flags refreshed before the strict decode

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | Retired by [decision 112](#decision-112) |
| Amends | [Decision 21](#decision-21), the rule "decoders reject every non-canonical form" |
| Related | [Decision 18](#decision-18), [decision 22](#decision-22), [canonical form](glossary.md#canonical-form), [marker tuple](glossary.md#marker-tuple) |

**Statement.**

- Before the strict decode, the reducer hooks compute again every `connective_used` flag that the encoder derives.
- The derived flags belong to the marker tuple, to its `EList` and `EMap` containers, and to the holder `Par` values.
- The containers are the lists and maps of PARAMS and QUERY, the annotation list of NEWSPACE, and its entries `[]` and `[s]`.
- The holders are the `Par` values of PARAMS and QUERY, and the `Par{news: [New]}` of NEWSPACE.
- Each derived flag is the disjunction of the flags of its children. The refresh never changes a value.
- Hook H4 applies the same refresh before it fails closed with `QuerySpecUnsupported`.
- The decoder still accepts only the exact canonical image of its encoder ([decision 21](#decision-21)).
- P4 batch 4C implements the rule. Batch 4E-F refines `Encoding.v`: its note on the abstraction function and the premises of substitution.

*Retired by [decision 112](#decision-112): the new protobuf messages have no derived flags, and no decoder reads a derived flag. So the refresh has nothing to refresh.*

**Reason.**

- A P2 finding: the evaluation and the substitution of the baseline keep the flag `connective_used` of a tuple, a list, or a map. They keep it also when the children of the container change.
- The evaluation keeps the flags at `rholang/src/rust/interpreter/reduce.rs:3402-3425`, `3427-3449`, and `4137-4157`.
- The substitution keeps them at `rholang/src/rust/interpreter/substitute.rs:1481-1499`, `1501-1517`, and `1515-1538`.
- Ordinary data can use connectives, as in `x!(Int)`. Without the refresh, a legal `use` body could fail closed as `NonCanonical`.
- Only the top level of a marker tuple can hold a stale flag, so the refresh costs time linear in the width of the tuple.
- To ignore the flags instead would weaken the contract of the decoder.

### <a id="i-21"></a>I-21: Fire-round cap of a space transaction

| Field | Value |
|---|---|
| Date | 2026-10-05 |
| Status | In force. The value is vetoable: the user may choose another cap. |
| Amends | Item A10 of the P4 design ("a bounded chain of fires"), arbitration item H8, and [I-12](#i-12) (work bounds for each operation) |
| Related | [Decision 34](#decision-34), [decision 43](#decision-43), [I-12](#i-12), [re-issue](glossary.md#re-issue), [space intent](glossary.md#space-intent) |
| Amended by | [Decision 49](#decision-49): the settles of an operation count on the fire count of its transaction |

**Statement.**

- One space transaction runs at most `FIRE_ROUND_CAP = 64` fire rounds (`rholang/src/rust/interpreter/reified/costs.rs:15`).
- At the cap, the agent commits the staged prefix and re-issues the rest of the operation as a new `Intent::Space`. This is the re-issue path of A10.
- A re-issued persistent operation keeps the `ord` of its first round, and it re-enters at its place ([decision 43](#decision-43)).

**Reason.**

- A10 and H8 require a bound on the fires of one operation, but they give no value.
- The bound is deterministic, so play and replay agree.
- The bound changes the output only for a chain of more than 64 fires. There it sets the transaction boundaries and the counter bumps.

## References

<a id="ref-caplan"></a>[CAPLAN] "Reified RSpaces: move the base from `feature/cost-accounted-rho` to `ca-canary`," approved by the user on 2026-12-07. Session plan file `vectorized-imagining-dragonfly.md` in `[HOME]/.claude/plans/`, outside the repository. The epic `reified-rspaces-ca-canary` (pgmcp id 14811) tracks its phases M0 to M11.

<a id="ref-fips-agents"></a>[FIPS-AGENTS] M. Stay, "Agents," F1r3fly Improvement Proposal, 2025-08-20. [FIPS repository, approved/2025-08-20-Agents/Agents.md](https://github.com/F1R3FLY-io/FIPS/blob/main/approved/2025-08-20-Agents/Agents.md)

<a id="ref-fips-rrs"></a>[FIPS-RRS] M. Stay and L. G. Meredith, "Reifying RSpaces," F1r3fly Improvement Proposal, 2025-09-26. [FIPS repository, approved/2025-09-26-Reifying-RSpaces](https://github.com/F1R3FLY-io/FIPS/blob/main/approved/2025-09-26-Reifying-RSpaces/Reifying%20RSpaces.md)

<a id="ref-ksplan"></a>[KSPLAN] "Reified RSpaces: review of reuse and extension, and a refinement plan," approved by the user on 2026-12-01. Session plan file `vectorized-imagining-dragonfly.md` in `[HOME]/.claude/plans/`, outside the repository. The epic `reified-rspaces-kind-seams` (pgmcp id 14747) tracks its packages. Since 2026-12-07, the same file holds the plan of the base change [[CAPLAN](#ref-caplan)].

<a id="ref-plan"></a>[PLAN] "Reified RSpaces: realignment and completion plan (takeover from codex)," approved by the user on 2026-10-04. Session plan file `review-pgmcp-epic-rrs-realignment-twinkly-wind.md` in `[HOME]/.claude/plans/`, outside the repository. The epic `reified-rspaces-mettatron-migration` (pgmcp id 5582) cites it in each leaf.
