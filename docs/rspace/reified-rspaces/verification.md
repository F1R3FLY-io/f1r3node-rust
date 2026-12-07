# Reified RSpaces verification dossier

This dossier records the verification evidence of the Reified RSpaces campaign.
For each claim, it names the artifact that proves the claim, the command that runs the artifact, and the output of a failure.
Phase P1 writes this version, and each later phase adds the sections of its own models and suites.
Read the [glossary](glossary.md) first, because this dossier uses its terms and links its entries.
The [decision register](decision-register.md) is normative, and the [design](design.md) describes the code that this dossier verifies.

## Contents

1. [Purpose and scope](#1-purpose-and-scope)
2. [Acceptance categories](#2-acceptance-categories)
3. [Verification pipeline](#3-verification-pipeline)
4. [Rocq models](#4-rocq-models)
5. [TLA+ models](#5-tla-models)
6. [Negative controls](#6-negative-controls)
7. [Property-based tests and substrate suites](#7-property-based-tests-and-substrate-suites)
8. [Regression checks for ordinary execution](#8-regression-checks-for-ordinary-execution)
9. [Realignment closure checks](#9-realignment-closure-checks)
10. [Running the checks locally](#10-running-the-checks-locally)
11. [Phase P4: the hashmap:queue slice](#11-phase-p4-the-hashmapqueue-slice)
12. [Phase P5: the other disciplines and outer stores](#12-phase-p5-the-other-disciplines-and-outer-stores)
13. [Decision 47: spaces in native execution](#13-decision-47-spaces-in-native-execution)
14. [Phase P6, step 2: the exact numeric core](#14-phase-p6-step-2-the-exact-numeric-core)
15. [Phase P6, steps 3 and 4: the VectorDB driver and its join-engine paths](#15-phase-p6-steps-3-and-4-the-vectordb-driver-and-its-join-engine-paths)
16. [Phase P6, step 5: native certification of the VectorDB shapes](#16-phase-p6-step-5-native-certification-of-the-vectordb-shapes)
17. [Phase P6, step 6: `rho:lang:vector`](#17-phase-p6-step-6-rholangvector)
18. [Phase P6, step 7a: the recorded processes `embed` and `ann`](#18-phase-p6-step-7a-the-recorded-processes-embed-and-ann)
19. [Phase P6, step 7b: the mirror journal and its publication](#19-phase-p6-step-7b-the-mirror-journal-and-its-publication)
20. [Phase P6, step 7c: the mirror reconciler, the docker pin and the live leg](#20-phase-p6-step-7c-the-mirror-reconciler-the-docker-pin-and-the-live-leg)
21. [Phase P6, step 8a: the factory model, the VectorDB merges and the f64 mutant](#21-phase-p6-step-8a-the-factory-model-the-vectordb-merges-and-the-f64-mutant)
22. [Phase P6, step 8b: the model of the VectorDB discipline and its properties](#22-phase-p6-step-8b-the-model-of-the-vectordb-discipline-and-its-properties)
23. [Phase P6, step 8c: the TLA+ model of the VectorDB discipline](#23-phase-p6-step-8c-the-tla-model-of-the-vectordb-discipline)
24. [Phase P6, step 8d: the model of the mirror and the replies of `rho:lang:vector`](#24-phase-p6-step-8d-the-model-of-the-mirror-and-the-replies-of-rholangvector)
25. [Phase P6, step 8e: the documents of the VectorDB family](#25-phase-p6-step-8e-the-documents-of-the-vectordb-family)
26. [Phase P6, step 8f: the full gate set of the phase](#26-phase-p6-step-8f-the-full-gate-set-of-the-phase)
27. [Phase P7, step 1: `temp` spaces, the volatile sweep and dangling ids](#27-phase-p7-step-1-temp-spaces-the-volatile-sweep-and-dangling-ids)
28. [Phase P7, step 2: the Seq rules](#28-phase-p7-step-2-the-seq-rules)
29. [Phase P7, step 3: the HashSet store](#29-phase-p7-step-3-the-hashset-store)
30. [Phase P7, step 4: the theory seam](#30-phase-p7-step-4-the-theory-seam)
31. [Phase P7, step 5: rehydration and charging evidence](#31-phase-p7-step-5-rehydration-and-charging-evidence)
32. [Phase P7, step 6: the N3 rows, the mutant controls and the full gate set](#32-phase-p7-step-6-the-n3-rows-the-mutant-controls-and-the-full-gate-set)
33. [Phase P8: the spaces of user agents](#33-phase-p8-the-spaces-of-user-agents)
34. [Phase P9: consensus integration](#34-phase-p9-consensus-integration)
35. [Phase P10: the formal-verification closure, the documents, the examples and the benchmarks](#35-phase-p10-the-formal-verification-closure-the-documents-the-examples-and-the-benchmarks)
36. [The kind seams work: packages KP-1 to KP-5](#36-the-kind-seams-work-packages-kp-1-to-kp-5)
37. [References](#references)

## 1. Purpose and scope

### 1.1 What P1 proves

Phase P1 delivers the [storage substrate](design.md#substrate) of spaces in `rspace++`: `SpaceTxnHost`, `SpaceStoreHandle`, and `SpaceTxn`.
The substrate makes each space operation act as the equivalent [host operation](glossary.md#host-operation) ([decision 19](decision-register.md#decision-19)).
So the existing checkpoint, replay, and merge code covers spaces, and the consensus code does not change.
P1 proves three groups of claims:

- **The substrate is equivalent to the host.** Twenty-three Rocq [headlines](glossary.md#headline) and six TLA+ invariants state the equivalence (sections [4](#4-rocq-models) and [5](#5-tla-models)). Property-based tests, witness tests, and deterministic suites check the same claims on the Rust code (section [7](#7-property-based-tests-and-substrate-suites)). [Decision 36](decision-register.md#decision-36) adds the headline H23 and the invariant T6: replay reproduces play, also when a deploy runs out of phlo in a space transaction.
- **Ordinary execution is unchanged.** The 22 items of the [consensus-preservation checklist](glossary.md#consensus-preservation-checklist) hold at the end of P1. Regression tests compare ordinary execution with corpora that capture runs recorded from the code of HEAD (section [8](#8-regression-checks-for-ordinary-execution)).
- **The realignment is closed.** The realignment leaves of the tracker have their evidence: a footprint over the full tree and the closure checks (section [9](#9-realignment-closure-checks)).

### 1.2 How to read a claim

Each claim has three parts: the artifact that proves it, the command that runs the artifact, and the failure signature.
Table 1 gives the failure signature of each kind of artifact.
A [gate](glossary.md#gate) prints one line for each leg and then a summary line with the counts `PASS`, `FAIL`, and `SKIP`.
A gate passes only with `FAIL=0` and `SKIP=0`, because a missing tool counts as a failure, never as a skip.

*Table 1. The failure signature of each kind of artifact.*

| Artifact | Command | Failure signature |
|---|---|---|
| Rocq headline | `scripts/check-reified-rspaces-proofs.sh` | `FAIL standalone <module>` (a coqc error), `FAIL headlines <module>` (an assumption or a wrong count), or `FAIL rocqchk <module>` |
| Rocq mutant | `scripts/verify-reified/rocq-negative-controls.py` | `FAIL <id>: the mutant compiles`, or `FAIL <id>: rejected in <name> (line <n>), expected one of <names>` |
| TLA+ invariant | `scripts/check-reified-rspaces-tla-invariants.sh` | `FAIL safe <cfg>`: TLC reports that an invariant is violated, with a counterexample trace |
| Unsafe control | `scripts/verify-reified/tlc-expect-violation.sh` | `FAIL unsafe <cfg>`: TLC finds no violation, or it reports another invariant |
| Complement of an Unsafe control | `tlc-expect-violation.sh --complement` | `FAIL unsafe <cfg> without <invariant>`: another invariant fails on the full state space |
| Apalache check | `scripts/verify-reified/apalache-expect.sh` | `FAIL apalache <name>`: another outcome, or a violation outside the expected conjunct |
| Rust test | `cargo test -p <crate> --test <target>` | `test <name> ... FAILED` and `test result: FAILED`. A property also prints `minimal failing input` |
| Python checker | `python3 scripts/verify-reified/<checker>` | a `FAIL:` line or a finding line `<path>: <detail>`, and exit status 1 |
| Document | `python3 scripts/verify-reified/doc_lint.py` | `<path>:<line>: <rule>: <detail>`, and exit status 1 |
| Diagram | `docs/rspace/reified-rspaces/diagrams/render.sh --check` | `FAIL <file>: <reason>`, and exit status 1 |

### 1.3 Terms and notation

*Table 2. Terms and symbols of this dossier. The [glossary](glossary.md) defines the other terms.*

| Term | Meaning |
|---|---|
| Base revision, HEAD | The commit `4d67b5ccc`, the tip of `feature/cost-accounted-rho` that the campaign merged on 2026-10-05 (section [8.8](#88-the-merge-of-featurecost-accounted-rho)). In this campaign, HEAD names the node code at this revision. Before the merge, the base revision was `6f7a80da3`, whose ordinary code equals `e748426`. |
| H1 to H23 | The 23 Rocq headlines of P1 (section [4](#4-rocq-models)). Decision 36 added H23 on 2026-10-05. |
| T1 to T6 | The six TLA+ invariants of P1 (section [5](#5-tla-models)). Decision 36 added T6 on 2026-10-05. |
| O1 | The entry of the invariant map for item 10 of the consensus-preservation checklist (section [7.5](#75-the-ord-phase)). |
| FR-1 to FR-10 | The fix rules of P1. Table S0 of the [design](design.md#substrate) lists them. |
| R1 to R9 | The nine regression tests of ordinary execution in `rholang/tests/reified_ordinary_regression.rs`. |
| TLC | The explicit-state model checker of TLA+. It visits every reachable state of a finite configuration [[YML99](#ref-yml99)]. |
| Apalache | The symbolic model checker of TLA+. It checks a formula over all states that a type allows, with a constraint solver [[KKT19](#ref-kkt19)]. |
| BASE, STEP | The two Apalache checks of an [inductive invariant](glossary.md#inductive-invariant). The display below defines them. |
| Unsafe configuration | A TLA+ configuration that turns on one wrong rule. It must refute exactly one invariant. |
| Complement | The same Unsafe configuration without the refuted invariant. TLC must then find no violation of the other invariants. |
| Mutant | A copy of a Rocq module or of a test in which one rule changes. A mutant must fail [[DLS78](#ref-dls78)]. |
| Recipe, step key | A [verification recipe](glossary.md#verification-recipe) of pgmcp, and the key of one of its commands. |
| $`\kappa(p)`$ | The [produce counter](glossary.md#produce-counter) of the produce identity $`p`$. |

The BASE check and the STEP check of an inductive invariant $`\mathit{IndInv}`$ are these two implications:

```math
\mathrm{BASE}:\ \mathit{Init} \Rightarrow \mathit{IndInv}
\qquad\qquad
\mathrm{STEP}:\ \mathit{IndInv} \land \mathit{Next} \Rightarrow \mathit{IndInv}'
```

Here $`\mathit{IndInv}'`$ is the invariant over the next state.
When both checks pass, induction on the length of a behavior shows that $`\mathit{IndInv}`$ holds in every reachable state.
This conclusion holds at every depth, for the constants of the configuration.

### 1.4 Later phases

Each later phase adds one section for each new model or suite, and it adds its rows to the tables of sections 2 and 8.
Phase P4 keeps its rows of those tables in its own section [11](#11-phase-p4-the-hashmapqueue-slice).
The Rocq gate also checks the module `Encoding.v` of phase P2 and the six modules of phase P4.
It also checks `AgentReadCoverage.v` of decision 42 and `LegacyCharges.v` of decision 45.
So its total count of closed headlines was 115 over 11 modules at the close of phase P4, not 23.
The section of phase P2 documents the 12 headlines of P2 in `Encoding.v`, and section 11 documents the 3 headlines that P4 adds to it.

Changed by [decision 90](decision-register.md#decision-90): the merge of `702496775` removes `LegacyCharges.v` with Option P, because DR-134 of the base deletes the legacy meter. [Decision 96](decision-register.md#decision-96) removes `AgentReadCoverage.v`.

## 2. Acceptance categories

The user binds each criterion of a tracker leaf to one of six [acceptance categories](glossary.md#acceptance-category).
Table 3 gives the evidence of each category in P1, the local gate that runs it, and the recipe steps that bind it.
The pgmcp runs of the P1 leaves take place in the same freeze as the runs of P4.
The user decided this on 2026-10-04, as [decision 35](decision-register.md#decision-35).
So this dossier names the planned recipe ids and step keys, without recipe hashes.

Changed by [decision 137](decision-register.md#decision-137): pgmcp registers no recipe and runs no leaf.
The final gate set runs the commands of the recipe steps on a development host, and section 35 records the results.
Each leaf closes at the tracker status claimed_done ([pgmcp](glossary.md#pgmcp)).
The recipe ids and the step keys of this dossier name those commands.

*Table 3. The six acceptance categories in P1.*

| Category | Evidence in P1 | Local gate | Recipe: step keys |
|---|---|---|---|
| Formally modeled | `check-model-map.py` checks the 70 items of the [model map](glossary.md#model-map), 32 of them required. Each item exists in the code and cites Rocq definitions and TLA+ operators that exist. Each of the 29 headlines (H1 to H23, T1 to T6) names an existing theorem or operator, and each fix rule names its items and headlines. The checker also checks each Rust line citation of the formal files. `check-closure.py modeled` checks the model items of the realignment leaves. | `python3 scripts/verify-reified/check-model-map.py` and `check-closure.py modeled` | `rrs-p1-checks`: `p1-model-map`, `p1-closure-modeled` |
| Formal verification passes | The 23 Rocq headlines close under the global context, and `rocqchk` accepts each module. The 27 Rocq mutants of P1 fail in their expected declarations. TLC explores 6 safe configurations completely. Each of 11 Unsafe configurations refutes exactly one invariant, and its complement violates no other invariant. Apalache proves BASE and STEP of `IndInv` (also with the legacy charges of decision 45, and with peeks in a token deploy since decision 90) and `LockIndInv`, and 4 Error controls break them in the expected conjunct. | `scripts/check-reified-rspaces-proofs.sh`, `scripts/check-reified-rspaces-tla-invariants.sh` | `rrs-p1-rocq-ec`: `fresh-kernel`. `rrs-p1-rocq-vs`: `fresh-kernel`. `rrs-p1-rocq-negative`: `p1-rocq-negative`. `rrs-p1-tla-checkpoint`: its 29 steps (section [5.2](#52-checkpointreplaytla)). `rrs-p1-tla-lock`: its 9 steps (section [5.3](#53-txnlockcoveragetla)). |
| Every invariant extracted as a property-based test | The [invariant map](glossary.md#invariant-map) names at least one property test for each of the 29 P1 ids and for the checklist entry O1. The 25 P1 properties and `prop_ordinary_play_replay_equal` run 64 cases with a fixed seed. `check-closure.py invariants` checks the headlines of the realignment leaves. | `check-invariant-map.py --phase P1`, `check-invariant-map.py --phase ORD`, and the cargo targets of section [10.3](#103-rust-suites) | `rrs-p1-checks`: `p1-invariant-map`, `p1-invariant-map-ord`, `p1-closure-invariants`. `rrs-p1-rspace`: `p1-props`. `rrs-p1-regression`: `p1-regression-ordinary`. |
| Implementation complete | `check-complete.py --phase p1` finds the 11 entry points of P1 and no forbidden token in the 3 P1 sources. It also finds no ignored test and no `/tmp` path in the P1 tests, and each property file sets `failure_persistence: None`. `check-complete.py --production-scan` finds none of the 24 consensus tokens in production code. `check-footprint.py` passes the policies `p1` and `p1-realign`. `check-consensus-checklist.py --milestone p1` and `check-closure.py entry-points` pass. | `python3 scripts/verify-reified/check-complete.py` and the other checkers | `rrs-p1-checks`: `p1-complete`, `p1-production-scan`, `p1-footprint`, `p1-footprint-realign`, `p1-consensus-checklist`, `p1-closure-entry-points`. For the formal leaves: `rrs-p1-rocq-ec`: `fresh-kernel`, and `rrs-p1-tla-checkpoint`: `p1-tla-safe-mc-checkpointreplay-twoblock`. |
| Thoroughly tested | The substrate suites (18 library tests, 82 integration tests, 4 golden-corpus tests, 3 tests over `Par`, 1 host-bounds test), the whole `rspace++` suite, the regression suite of section [8](#8-regression-checks-for-ordinary-execution), the HEAD suites, the 273 checker self-tests, the audit harness, and the ledger-copy controls. | `cargo test` (section [10.3](#103-rust-suites)) and `python3 scripts/verify-reified/run-checker-tests.py` | `rrs-p1-rspace`: `p1-lib`, `p1-integration`, `p1-legacy-golden`. `rrs-p1-rspace-full`: `p1-full-rspace`. `rrs-p1-rholang`: `p1-rholang-par`, `p1-rholang-host-bounds`. `rrs-p1-regression`: its 10 steps (section [8.1](#81-consensus-preservation-checklist)). `rrs-p1-head-rspace`: `p1-head-storage`, `p1-head-replay`, `p1-head-observer`, `p1-head-history`, `p1-head-lib-history`. `rrs-p1-rholang-matcher`: `p1-head-rholang-matcher`. `rrs-p1-checks`: `p1-checker-tests`, `p1-audit-rocq`, `p1-audit-source`, `p1-ledger-copy`, `p1-ledger-copy-controls`. `rrs-p1-rocq-negative`: `p1-rocq-negative` (for `rrs-fv-event-correlation`). |
| Documented per the pgmcp guidelines | `doc_lint.py` passes every rule on every campaign document. `render.sh --check` finds each SVG byte-identical to a fresh render. The 83 unit tests of `doc_lint.py` pass. `check-closure.py docs` finds the headings, references, and anchors of the closure policy. | `python3 scripts/verify-reified/doc_lint.py`, `docs/rspace/reified-rspaces/diagrams/render.sh --check` | `rrs-p1-docs`: `p1-docs-lint`, `p1-docs-render`, `p1-docs-selftests`. `rrs-p1-checks`: `p1-doc-lint`, `p1-closure-docs`. |

Table 4 shows how the leaves that cite this dossier bind the six categories.
The realignment leaves `rrs-ra-03-04` and `rrs-ra-05-01` to `rrs-ra-05-06` also rely on the [design](design.md#substrate), whose headings the closure policy lists.

*Table 4. The recipe steps that bind each category of a leaf. A dash means that the category does not apply.*

| Leaf | Modeled | Formal verification | Invariant tests | Complete | Tested | Documented |
|---|---|---|---|---|---|---|
| `rrs-persistence-substrate-space-store-handle` | `p1-model-map` | `fresh-kernel` of both Rocq recipes, `p1-rocq-negative`, all steps of `rrs-p1-tla-checkpoint` and `rrs-p1-tla-lock` | `p1-invariant-map`, `p1-props` | `p1-complete`, `p1-production-scan`, `p1-footprint` | `p1-lib`, `p1-integration`, `p1-legacy-golden`, `p1-full-rspace`, `p1-rholang-par`, `p1-rholang-host-bounds` | `p1-docs-lint`, `p1-docs-render`, `p1-docs-selftests` |
| `rrs-fv-event-correlation` | `p1-model-map` | `fresh-kernel` of `rrs-p1-rocq-ec` | `p1-invariant-map`, `p1-props` | `fresh-kernel` of `rrs-p1-rocq-ec` | `p1-rocq-negative`, `p1-integration` | the three steps of `rrs-p1-docs`, `p1-closure-docs` |
| `rrs-fv-rocq-tla-two-block-replay-model` | `p1-model-map` | all steps of `rrs-p1-tla-checkpoint` | `p1-invariant-map`, `p1-props` | `p1-tla-safe-mc-checkpointreplay-twoblock` | `p1-integration` | the three steps of `rrs-p1-docs`, `p1-closure-docs` |
| `rrs-tests-verification-consensus-regression` | - | - | `p1-invariant-map-ord`, `p1-regression-ordinary` | `p1-consensus-checklist`, `p1-footprint`, `p1-complete`, `p1-production-scan` | the 10 steps of `rrs-p1-regression`, `p1-checker-tests` | the three steps of `rrs-p1-docs`, `p1-closure-docs` |
| `rrs-ra-03-04`, `rrs-ra-05-01` to `rrs-ra-05-06` | `p1-closure-modeled` | `fresh-kernel` of `rrs-p1-rocq-ec` (03-04 and 05-01 to 05-05) and of `rrs-p1-rocq-vs` (05-03 and 05-06), all steps of `rrs-p1-tla-lock-core` (05-04) and of `rrs-p1-tla-checkpoint` (05-06) | `p1-closure-invariants`, `p1-props` | `p1-closure-entry-points`, with `p1-complete` and `p1-footprint` (05-01 to 05-06) or `p1-footprint-realign` and `p1-production-scan` (03-04) | `p1-lib`, `p1-integration` | `p1-closure-docs`, `p1-doc-lint` |

## 3. Verification pipeline

Figure V1 shows how the sources of every phase reach the six acceptance categories.
Its counts are those of the gate sets of P9 and of P10.
Read it from the left to the right: sources, checks, local gates, recipe families, and categories.
The negative controls are checks that must fail, and their gates require the expected failure.
Each recipe runs the same command as its local gate.
Changed by [decision 137](decision-register.md#decision-137): the final gate set runs the recipe families on a development host, and pgmcp registers no recipe.

![Verification pipeline of all phases as five columns from the left to the right. Sources: the Rust code of P1 to P10 (the substrate of rspace++, the syntax layer of models, and reified and spaces of rholang, with their tests), the base code at 4d67b5ccc and its suites, the Rocq models with 308 headlines from EventCorrelation.v to Checkpoint.v, the TLA+ models with 128 configurations with BOUNDS headers, the three Z3 scripts and the Sage script with the numeric reference vectors, the maps and policies, the corpora with the 70 examples, and the documents with chapter 21 and the diagram sources. Checks: the Rocq kernel checks (hygiene, coqc alone, Print Assumptions closed for 308 headlines, rocqchk), TLC and Apalache with BASE and STEP, the Z3 and Sage checks, the property-based tests with one property for each invariant, the deterministic suites (the suites of each phase, N1 to N9, the examples harness, loom, the bench smoke, the base suites and the empty-state hashes), the 48 Python checker commands with the FIPS matrix and the P0 archive digests, the document checks, and the negative controls that must fail (456 Rocq negative checks and the axiom control, the Unsafe TLC configurations, the Apalache Error controls, the mutant harnesses and the checker self-tests). Each check reads its sources. Local gates: the proofs gate and the TLA gate run inside the aggregate gate scripts/check-reified-rspaces-ALL.sh with the legs proofs, tla, z3, sage, checkers, examples, loom and benches, and cargo test runs the suites G2 to G17 of each phase; the negative controls go to the gates that require their failure. Recipe families: the recipe families RF0 to RF12 of the final gate set, which runs them on a development host (decision 137), with RF12 for the aggregate gate. Each recipe step gives evidence of the six acceptance categories: formally modeled, formal verification passes, every invariant extracted as a property-based test, implementation complete, thoroughly tested, and documented per the pgmcp guidelines.](diagrams/13-verification-pipeline.svg)

*Figure V1. Source: [diagrams/13-verification-pipeline.puml](diagrams/13-verification-pipeline.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

## 4. Rocq models

### 4.1 Toolchain and kernel checks

The models use the Rocq Prover 9.1.1, compiled with OCaml 5.4.1, and its proof checker `rocqchk` 9.1.1 [[Roc25](#ref-roc25)].
Each module imports only the Rocq standard library, so a checker compiles it alone, with `coqc -q -noglob` and no `-Q` or `-R` option.
No module holds `Admitted`, `admit`, `Axiom`, `Parameter`, `Conjecture`, or `Abort`.
A section hypothesis is a parameter of each closed theorem, and a premise such as `key_injective` is a hypothesis of the statement, not an axiom.

The gate `scripts/check-reified-rspaces-proofs.sh` copies the tree into a scratch directory and runs seven legs there:

1. **Hygiene.** A scan of a copy without comments finds no axiom, admission, top-level hypothesis, checker bypass, or import outside `Stdlib`.
2. **Standalone.** `coqc -q -noglob` compiles each module in a fresh directory.
3. **Headlines.** Each `Print Assumptions` line prints `Closed under the global context`. The gate expected 17 for EventCorrelation.v and 6 for VolatileSweep.v at the close of phase P1, and it expects 23 and 8 today.
4. **Kernel check.** `rocqchk -o -R . '' <module>` checks the compiled `.vo` file and each of its dependencies again. The context summary must report `Axioms: <none>`, no constant that relies on type-in-type, no unsafe fixpoint, and no assumed positivity.
5. **Project.** `make -j1` builds the library `ReifiedRSpaces` from `_CoqProject`, and `rocqchk -o -Q theories ReifiedRSpaces` checks it.
6. **Total.** At the close of phase P4, the count of closed headlines was 115 over 11 modules, and the gate expects 293 today. P1 had 23 and `Encoding.v` had 15. The six P4 modules had 67 (sections [11.3](#113-rocq-models-of-p4), [11.11](#1111-native-execution-of-decisions-46-and-47), [11.12](#1112-re-entry-of-decision-43) and [11.13](#1113-peek-re-store-of-decision-45)). `AgentReadCoverage.v` had 8 (section [11.10](#1110-metering-of-decision-42)), and `LegacyCharges.v` had 2 (section [11.14](#1114-legacy-charges-of-decision-45)). `Encoding.v` had 12 headlines of P2 and 3 of I-20.
7. **Negative controls.** At the close of phase P4, the 75 mutants failed in their expected declarations. Sections [6.1](#61-rocq-mutants) and [11.5](#115-negative-controls-of-p4) hold 29 and 29 of them. Sections [11.10](#1110-metering-of-decision-42), [11.11](#1111-native-execution-of-decisions-46-and-47), [11.12](#1112-re-entry-of-decision-43), [11.13](#1113-peek-re-store-of-decision-45) and [11.14](#1114-legacy-charges-of-decision-45) hold 5, 1, 3, 3 and 5. Decision 47 later replaces the mutant of section [11.11](#1111-native-execution-of-decisions-46-and-47) with two (Table 47). The 11 pristine modules compile first.

Changed by [decision 90](decision-register.md#decision-90): the merge of `702496775` removes `LegacyCharges.v` with Option P. [Decision 96](decision-register.md#decision-96) removes `AgentReadCoverage.v`.
Its 2 headlines and the 5 mutants of section [11.14](#1114-legacy-charges-of-decision-45) go with it.
So the gate of that merge expects 306 headlines over 29 modules, the sum of `EXPECTED_PER_MODULE`.

The last host run printed `reified-rspaces proofs: PASS=53 FAIL=0 SKIP=0` (`target/verification/reified-rspaces/d45/option-p-gates/proofs.log`).
The `Print Assumptions` lines are [lines 9318 to 9344 of EventCorrelation.v](../../../formal/rocq/reified_rspaces/theories/EventCorrelation.v#L9318-L9344) and [lines 1857 to 1864 of VolatileSweep.v](../../../formal/rocq/reified_rspaces/theories/VolatileSweep.v#L1857-L1864).

In the pgmcp sandbox, the Rocq adapter compiles one standalone file with `coqc -q -noglob` in a fresh directory.
Then it runs `rocqchk -o` with an empty list of permitted assumptions.
The recipes `rrs-p1-rocq-ec` and `rrs-p1-rocq-vs` do this in their step `fresh-kernel`, for every theorem that a `Print Assumptions` line names.

### 4.2 Headlines of EventCorrelation.v

[EventCorrelation.v](../../../formal/rocq/reified_rspaces/theories/EventCorrelation.v) models a space transaction against the host [RSpace](glossary.md#rspace).
A space agent stages whole operations with an explicit outcome, and the commit runs the host call sequence of each operation.
Each headline in Table 5 has no assumption: `Print Assumptions` reports `Closed under the global context`.
The last column gives the property tests that the [invariant map](glossary.md#invariant-map) names for the headline.

*Table 5. The 17 headlines of EventCorrelation.v.*

| Id | Theorem | Statement | Assumptions | Property tests |
|---|---|---|---|---|
| H1 | `commit_trace_eq_host` (`EventCorrelation.v:5518`) | A commit of the staged operations makes exactly the observer calls, events, status, and replay bindings of the host run of the same operations. | None | `prop_space_txn_play_trace_equals_host`, `prop_space_txn_repeated_channel_groups_equal_host` |
| H2 | `commit_state_eq_host` (`EventCorrelation.v:5576`) | The committed store equals the host store: equal continuations, joins, and counters, and each data list a permutation of the host list. Since [decision 45](decision-register.md#decision-45), the statement has no premise on peeks. | None | `prop_space_txn_play_root_equals_host`, `prop_space_txn_repeated_channel_groups_equal_host` |
| H3 | `counter_timing_play_replay` (`EventCorrelation.v:6217`) | The play counter closure and the replay rule give the same COMM. A rejected replay fire rolls its increment back exactly, and the staged counter view advances as the host counter does. | None | `prop_counter_timing_play_equals_replay` |
| H4 | `verify_sound_complete` (`EventCorrelation.v:6307`) | `verify` pairs a COMM exactly when the log holds the trigger event and an unpaired recorded occurrence remains, and `recorded_comms` reports the same copies. A replay fire without its trigger event stages unpaired, with no pairing and no change of the bindings (conjunct 3, `stage_without_trigger_unpaired`). An unpaired fire never commits: it emits no event and no effect, and it keeps the bindings and the store (conjunct 6, `unpaired_fire_inert`). | None | `prop_native_space_replay_fails_closed` |
| H5 | `replay_pairs_each_comm_once` (`EventCorrelation.v:6511`) | `rig` sets up the binding invariant from the play log. A replay transaction never pairs a COMM more often than the log records it, and its commit removes exactly the committed pairings. | None | `prop_space_txn_repeated_channel_groups_equal_host`, `prop_space_txn_peek_restore` |
| H6 | `view_commit_coherent` (`EventCorrelation.v:5603`) | The staged view is the committed store. The commit stops at the first rejected operation, and the store then equals the view after the operations before it. | None | `prop_space_txn_view_equals_committed_store` |
| H7 | `joins_lockstep_preserved` (`EventCorrelation.v:5626`) | Staging and commit keep the join entries in lockstep with the waiting continuations. | None | `prop_space_txn_joins_lockstep` |
| H8 | `sub_order_between` (`EventCorrelation.v:8441`) | A sub-order sorts after its parent and before every later scheduler order. The sub-orders of one parent strictly increase, and no scheduler order equals a sub-order. | None | `prop_sub_orders_contiguous_and_disjoint` |
| H9 | `abort_inert` (`EventCorrelation.v:7176`) | A dropped transaction, also after access errors, and a commit after a store swap change no store, binding, observer call, event, or generation. The checkpoint then gives the same history map. | None | `prop_space_txn_abort_inert`, `prop_space_txn_non_canonical_inputs_fail_closed` |
| H10 | `coverage_total` (`EventCorrelation.v:6099`) | For every committed operation, an event of the same operation covers each store change, and every COMM follows its trigger event. | None | `prop_event_coverage_holds_for_generated_commits` |
| H11 | `peek_reproduces_trace_eq_host` (`EventCorrelation.v:5853`) | With the re-offer (FR-10) and the re-stores ([decision 45](decision-register.md#decision-45)) as the next operations, a commit makes the observer calls, events, status, and bindings of the host run, whose reducer sends the peeked data again, and the stores are equal. A fire never stores a datum, its receipt carries the stored persist flags, and the re-stores are exactly the sends of `produce_peeks`, each with the identity of its record. | None | `prop_space_txn_peek_restore` |
| H12 | `reporting_trace_is_replay_trace` (`EventCorrelation.v:7261`) | Reporting stages and commits exactly as replay does, and its host operations are those of replay. | None | `prop_space_txn_peek_restore` |
| H17 | `non_canonical_fails_closed` (`EventCorrelation.v:7118`) | A group that is not non-decreasing fails with `NonCanonicalChannelOrder` before any store or cache effect. A non-decreasing group passes, also when it repeats a channel, and the sorted list is the only canonical member of its permutation class. | None | `prop_space_txn_non_canonical_inputs_fail_closed`, `prop_space_txn_repeated_channel_groups_equal_host` |
| H19 | `directive_fails_closed` (`EventCorrelation.v:7301`) | In replay and reporting, a replay directive rejects the operation with no change of store, bindings, events, or effects, and the commit stops there. | None | `prop_native_space_replay_fails_closed` |
| H20 | `parent_order_single_txn` (`EventCorrelation.v:8714`) | `sub_order` is injective. A second commit under one parent in one evaluation scope fails before any effect, and a scope reset, a store swap, and a session change each reset the tracker. | None | `prop_space_txn_parent_order_single_commit` |
| H21 | `view_identity_is_store_identity` (`EventCorrelation.v:8835`) | View lookups and the installed guard respect the store identity, and the staged view agrees with the committed store. A view keyed by the Rust ordering disagrees for two channels with one store identity. | None | `prop_space_txn_store_identity_ignores_ord_only_fields`, `prop_space_txn_par_identity_ignores_locally_free` |
| H23 | `replay_reproduces_play_run` (`EventCorrelation.v:7851`) | Play and replay stage the same operations from the same view, and replay is rigged with the commit log of play. Then replay stages exactly the operations of play, and its commit makes the observer calls of play without the directive queries, the events of play, the status of play, and the store of play. So an operation that play rejects, for example for lack of phlo, fails replay at the same call, after the same prefix (decision 36). | None. The statement takes two premises: the observer ignores the directive queries, and it gives no directive. `replay_premises_satisfiable` shows the observer of a phlo limit that meets both. | `prop_native_space_replay_denial_keeps_prefix` |

Since [decision 36](decision-register.md#decision-36), H1, H2, and H11 assume in replay that every staged fire paired (the premise `fire_paired`).
A successful staging implied this premise before decision 36, and H4 and H23 now cover the unpaired fire.

### 4.3 Headlines of VolatileSweep.v

[VolatileSweep.v](../../../formal/rocq/reified_rspaces/theories/VolatileSweep.v) models the [sweep](glossary.md#sweep), the checkpoint of the hot store, root neutrality, and the leaf record count.
Each headline in Table 6 has no assumption: `Print Assumptions` reports `Closed under the global context`.

*Table 6. The 6 headlines of VolatileSweep.v.*

| Id | Theorem | Statement | Assumptions | Property tests |
|---|---|---|---|---|
| H13 | `sweep_exact` (`VolatileSweep.v:894`) | The sweep removes exactly the data, continuations, and joins of the volatile channels, and it leaves every other entry. Through the handle, a sweep in a task with an open transaction fails closed with `NestedTransaction` (FR-9'). | None | `prop_sweep_volatile_exact_and_root_neutral` |
| H14 | `delete_absent_identity` (`VolatileSweep.v:971`) | A history delete of an absent key finds nothing and changes nothing, in `make_actions` and in the checkpoint. | None | `prop_sweep_volatile_exact_and_root_neutral` |
| H15 | `sweep_root_neutral` (`VolatileSweep.v:1266`) | With canonical cache keys and collision-free history keys, the checkpoint after the sweep succeeds and gives the trie of the durable changes alone. A deploy that touched only volatile keys leaves the root unchanged. | None | `prop_sweep_volatile_exact_and_root_neutral` |
| H16 | `leaf_count_is_length` (`VolatileSweep.v:1329`) | After a successful checkpoint, `root_leaf_record_count` of a channel equals the number of records that the hot store held at that channel. | None | `prop_root_leaf_record_count_matches_history` |
| H18 | `canonical_reads_root_neutral` (`VolatileSweep.v:1444`) | A read of a non-canonical key fails before any access. Reads of canonical keys change no stored list and leave the checkpoint root unchanged. | None | `prop_space_txn_reads_root_neutral` |
| H22 | `checkpoint_rejects_duplicate_key_actions` (`VolatileSweep.v:1628`) | The checkpoint refuses two actions on one history key, so two cached permutations of one group make it fail. Under FR-1', the canonical cache keys have distinct history keys. | None | `prop_space_txn_non_canonical_inputs_fail_closed` |

## 5. TLA+ models

### 5.1 Tools and gate legs

The models use TLC 2.19 (revision `5a47802` of 8 August 2024) and Apalache 0.58.3 [[Lam94](#ref-lam94), [YML99](#ref-yml99), [KKT19](#ref-kkt19)].
The gate `scripts/check-reified-rspaces-tla-invariants.sh` copies the directory `formal/tlaplus/reified_rspaces` into a scratch directory and runs four legs:

1. **Bounds.** Each configuration starts with a `\* BOUNDS:` line, and exactly one leg checks each configuration.
2. **Safe.** TLC explores the complete state space of each safe configuration, breadth-first. The gate never uses `-simulate`, `-dfid`, or `-seed`, and it runs TLC through `scripts/lib/tlc-run.sh` with a heap of at most 4 GiB.
3. **Unsafe.** `tlc-expect-violation.sh` requires that each Unsafe configuration refutes exactly its invariant. Then `tlc-expect-violation.sh --complement` requires that the configuration without that invariant violates no other invariant on the full state space.
4. **Apalache.** `apalache-expect.sh` runs BASE with `--length=0` and STEP with `--length=1`. An Error control passes only when the violation holds its expected marker, so a break in another conjunct fails the control.

The gate lists its legs in three arrays: `SAFE_CONFIGS`, `UNSAFE_CONFIGS`, and `APALACHE_CHECKS`.
The recipe generator reads the same arrays, so the gate and the recipes check the same configurations.
The state counts and depths below come from the last host run, the run of Option P of decision 45, which printed `reified-rspaces tla: PASS=162 FAIL=0 SKIP=0` (`target/verification/reified-rspaces/d45/tla-lc/gate.log`).
That run also checked the P4 modules of section [11.4](#114-tla-models-of-p4).

Changed by [decision 90](decision-register.md#decision-90): the merge of `702496775` removes the Legacy mode of `CheckpointReplay.tla`.
The runs of that merge on 2026-10-27 give the counts of the new configurations of section [5.2](#52-checkpointreplaytla).
Every configuration of a token deploy keeps its count and depth of the run of decision 45.

### 5.2 CheckpointReplay.tla

[CheckpointReplay.tla](../../../formal/tlaplus/reified_rspaces/CheckpointReplay.tla) composes a proposer that plays with a validator that replays, for one or two blocks.
The proposer stages and commits transactions, sweeps the volatile channels at the end of each deploy, and checkpoints.
`Rig` binds the play log, and the validator resets to the root of the previous block and replays the same transactions.
Every operation is non-persistent and uses one channel, and play and replay decide each outcome with the same rule.

Since [decision 36](decision-register.md#decision-36), the deploy of each block has the phlo limit $`\mathit{Budget}`$, counted in charges.
A committed operation charges its introduction, and a fire also charges its COMM.
A charge above the limit fails the deploy, and the commit keeps the operations before it.
A replay fire with no free recorded occurrence stages unpaired, and the replay commit stops there when its charges pass.
With the constant `Forge`, the proposer may also publish a log without the COMM of its last fire.

Since [decision 45](decision-register.md#decision-45), the constant `Peeks` adds peeks under Rule E.
The COMM of a peek fire removes the record, and a re-store with the same identity stores it again.
The constant `Legacy` runs a legacy deploy with the charges of Option P, which section [11.14](#1114-legacy-charges-of-decision-45) describes.

Changed by [decision 90](decision-register.md#decision-90): DR-134 of `feature/cost-accounted-rho` deletes the legacy meter, so the merge of `702496775` removes Option P.
The module no longer has the constant `Legacy`, the chain of the legacy charges, or the ghost run of the host program.
So every deploy is a token deploy.
The invariant U13 goes with the Legacy mode, and so do the controls `LegacyPreAfterObserve`, `LegacyTailDropped`, and `RetainPeek`.
The new configurations check the scenarios of the retired legacy configurations with peeks in a token deploy.
Restore the Legacy mode with `git show 6bf10a721:formal/tlaplus/reified_rspaces/CheckpointReplay.tla`.

#### 5.2.1 Invariants of CheckpointReplay.tla

*Table 7. The invariants of CheckpointReplay.tla.*

| Id | Invariant | Meaning |
|---|---|---|
| T1 | `ReplayPrefixEqual` | The replay log is a prefix of the play log, and it equals the play log when the replay completes. |
| T2 | `SameRootIffSameState` | Two checkpoints have the same root exactly when they have the same hot-store state. |
| T3 | `PairedOnce` | Replay pairs each COMM at most as often as the play log records it. |
| T4 | `NoVolatileResidue` | No history trie, of play or of replay, holds data, continuations, or joins of a volatile channel. |
| T6 | `ReplayOutcomeEqual` | When the published log is the commit log of play, replay never diverges, and the replayed deploy ends with the failed flag and the spending of play. |
| U13 | `LegacyChargesFollowHost` | Removed by decision 90 with the Legacy mode. It said: In a legacy deploy, whenever play has no open transaction, play has the legacy state and the stop point of the host program. U13 is an id of the P4 map (section [11.14](#1114-legacy-charges-of-decision-45)). |
| Auxiliary | `TypeOK` | The type invariant of the module. It is not a property of the substrate. |
| Auxiliary | `IndInv` | The inductive strengthening of T3 and T4 for the Apalache checks. TLC also checks it on every reachable state of both safe configurations. |

The five invariants have these definitions. Here $`\mathit{Vol}`$ is the set of volatile channels, and $`\mathit{EmptyPBag}`$ and $`\mathit{EmptyCBag}`$ map every identity to the count 0.
T6 uses these variables of the model:

- $`\mathit{forged}`$ holds when the proposer published a log without the COMM of its last fire.
- $`\mathit{rOk}`$ holds while the replay has not diverged. A diverged replay rejects the block.
- $`\mathit{pFailed}`$ and $`\mathit{rFailed}`$ are the failed flags of the deploy in play and in replay.
- $`\mathit{pSpent}`$ and $`\mathit{rSpent}`$ are the charges that play and replay spend. A rejected charge counts, so a failed deploy spends $`\mathit{Budget}`$.

```math
\begin{aligned}
\mathit{ReplayPrefixEqual} &\triangleq \mathit{rLen} \le \mathit{pLen} \land \forall i \in \{1, \dots, \mathit{rLen}\} : \mathit{rLog}[i] = \mathit{pLog}[i] \land (\mathit{phase} = \text{replaySwept} \Rightarrow \mathit{rLen} = \mathit{pLen}) \\
\mathit{SameRootIffSameState} &\triangleq \forall x, y \in \mathit{cks} : (x.\mathit{root} = y.\mathit{root}) \Leftrightarrow (x.\mathit{state} = y.\mathit{state}) \\
\mathit{PairedOnce} &\triangleq \forall m \in \mathit{Comms} : \mathit{paired}[m] \le \mathit{rigCount}[m] \\
\mathit{NoVolatileResidue} &\triangleq \mathit{NoResidue}(\mathit{trie}) \land \mathit{NoResidue}(\mathit{rTrie}) \\
\mathit{ReplayOutcomeEqual} &\triangleq \neg\, \mathit{forged} \Rightarrow \bigl(\mathit{rOk} \land (\mathit{phase} = \text{replaySwept} \Rightarrow \mathit{rFailed} = \mathit{pFailed} \land \mathit{rSpent} = \mathit{pSpent})\bigr) \\
\mathit{NoResidue}(\mathit{st}) &\triangleq \forall c \in \mathit{Vol} : \mathit{st}.\mathit{data}[c] = \mathit{EmptyPBag} \land \mathit{st}.\mathit{conts}[c] = \mathit{EmptyCBag} \land \neg\, \mathit{st}.\mathit{joins}[c]
\end{aligned}
```

The inductive invariant is a conjunction of nine parts:

```math
\mathit{IndInv} \triangleq \mathit{TypeOK} \land \mathit{TxnShapeInv} \land \mathit{ProgressInv} \land \mathit{DataInv} \land \mathit{PairedOnce} \land \mathit{NoVolatileResidue} \land \mathit{BindingInv} \land \mathit{StagedInv} \land \mathit{SweptClean}
```

`BindingInv` says that the bindings hold the recorded occurrences that replay has not paired yet.
`StagedInv` says that the pairings of an open replay transaction stay within them.
`SweptClean` says that a swept store has no volatile residue, and the other parts make the bounds of `TypeOK` inductive.
Changed by [decision 90](decision-register.md#decision-90): `IndInv` had a tenth part, `LegacyInv`, which goes with the Legacy mode.
`LegacyInv` bounded the legacy logs, and it kept each remaining budget non-negative until its run failed (section [11.14](#1114-legacy-charges-of-decision-45)).

#### 5.2.2 Configurations and results of CheckpointReplay.tla

Every configuration sets `SpacesInBlockHash = TRUE`.
The constant `Budget` is the phlo limit of a deploy, in charges, and `Forge` lets the proposer omit the COMM of its last fire.
The flags `UseUuid`, `RootIgnoresVolatile`, `DoublePair`, `JoinResidue`, `StagingDivergence`, and `AcceptUnpaired` turn on the wrong rules of the Unsafe configurations.
Until [decision 90](decision-register.md#decision-90), the flags `LegacyPreAfterObserve`, `LegacyTailDropped`, and `RetainPeek` of decision 45 did the same, and `Peeks` and `Legacy` selected the mode.
The four older Unsafe configurations set `Budget=8`, which no run reaches, and `Forge=FALSE`.
The bounds column quotes the `\* BOUNDS:` line of each file exactly.

Changed by [decision 90](decision-register.md#decision-90): the module has no flag `Legacy` and no legacy flags.
So the bounds lines do not name `Legacy`, and `Peeks` alone selects the mode.
The seven legacy configurations are retired.
Every line of a retired file is a comment, and its row keeps the last bounds and results of the run of decision 45.
The gate lists each retired file in `RETIRED_CONFIGS`, and no leg checks it.

*Table 8. The configurations of CheckpointReplay.tla.*

| Configuration | Leg | Bounds | Distinct states | Depth | Result |
|---|---|---|---|---|---|
| `MC_CheckpointReplay.cfg` | safe | `Chans={"d1","d2","v1"}, Vol={"v1"}, Vals={"a","b"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=3, Forge=TRUE, Peeks=FALSE` | 145,255 | 22 | No invariant violated (T1 to T4, T6, `TypeOK`, `IndInv`) |
| `MC_CheckpointReplay_TwoBlock.cfg` | safe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=2, Budget=3, Forge=TRUE, Peeks=FALSE` | 94,049 | 41 | No invariant violated (T1 to T4, T6, `TypeOK`, `IndInv`) |
| `UuidUnsafe.cfg` | unsafe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=8, Forge=FALSE, Peeks=FALSE` | 1,904 | 10 | Refutes exactly `ReplayPrefixEqual` |
| `RootIgnoresVolatileUnsafe.cfg` | unsafe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=8, Forge=FALSE, Peeks=FALSE` | 329 | 6 | Refutes exactly `SameRootIffSameState` |
| `DoublePairUnsafe.cfg` | unsafe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=8, Forge=FALSE, Peeks=FALSE` | 2,765 | 12 | Refutes exactly `PairedOnce` |
| `JoinResidueUnsafe.cfg` | unsafe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=8, Forge=FALSE, Peeks=FALSE` | 329 | 6 | Refutes exactly `NoVolatileResidue` |
| `StagingDivergenceUnsafe.cfg` | unsafe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=3, Forge=FALSE, Peeks=FALSE` | 5,146 | 18 | Refutes exactly `ReplayOutcomeEqual` |
| `AcceptUnpairedUnsafe.cfg` | unsafe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=8, Forge=TRUE, Peeks=FALSE` | 2,988 | 12 | Refutes exactly `ReplayPrefixEqual` |
| `MC_CheckpointReplay_IndBase_Apalache.cfg` | Apalache BASE | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=2, Budget=3, Forge=TRUE, Peeks=FALSE` | - | 0 | `NoError` |
| `MC_CheckpointReplay_IndStep_Apalache.cfg` | Apalache STEP | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=2, Budget=3, Forge=TRUE, Peeks=FALSE` | - | 1 | `NoError` |
| `DoublePairUnsafe_IndStep_Apalache.cfg` | Apalache Error control | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=2, Budget=3, Forge=TRUE, Peeks=FALSE` | - | 1 | `Error` in `StagedInv`, marker `vStaged[` |
| `MC_CheckpointReplay_Peek.cfg` | safe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=4, Forge=TRUE, Peeks=TRUE` | 34,991 | 22 | No invariant violated (T1 to T4, T6, `TypeOK`, `IndInv`) |
| `MC_CheckpointReplay_Peek_TwoBlock.cfg` | safe | `Chans={"d1"}, Vol={}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=2, Budget=4, Forge=TRUE, Peeks=TRUE` | 33,410 | 43 | No invariant violated (T1 to T4, T6, `TypeOK`, `IndInv`). Added by decision 90: the scenario of `MC_CheckpointReplay_Legacy_TwoBlock.cfg` in a token deploy |
| `MC_CheckpointReplay_Peek_IndBase_Apalache.cfg` | Apalache BASE | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=1, MaxTxns=1, Blocks=2, Budget=3, Forge=TRUE, Peeks=TRUE` | - | 0 | `NoError`. Added by decision 90: BASE of `IndInv` with peeks in a token deploy |
| `MC_CheckpointReplay_Peek_IndStep_Apalache.cfg` | Apalache STEP | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=1, MaxTxns=1, Blocks=2, Budget=3, Forge=TRUE, Peeks=TRUE` | - | 1 | `NoError`. Added by decision 90: STEP of `IndInv` with peeks in a token deploy |
| `MC_CheckpointReplay_Legacy.cfg` | retired, was safe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=12, Forge=TRUE, Peeks=TRUE, Legacy=TRUE` | 34,351 | 22 | No invariant violated (T1 to T4, T6, U13, `TypeOK`, `IndInv`) in the run of decision 45. Retired by decision 90 |
| `MC_CheckpointReplay_Legacy_TwoBlock.cfg` | retired, was safe | `Chans={"d1"}, Vol={}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=2, Budget=12, Forge=TRUE, Peeks=TRUE, Legacy=TRUE` | 38,602 | 43 | No invariant violated (T1 to T4, T6, U13, `TypeOK`, `IndInv`) in the run of decision 45. Retired by decision 90 |
| `LegacyPreAfterObserveUnsafe.cfg` | retired, was unsafe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=12, Forge=TRUE, Peeks=TRUE, Legacy=TRUE` | 26,034 | 18 | Refutes exactly `ReplayOutcomeEqual` in the run of decision 45. Retired by decision 90 |
| `LegacyTailDroppedUnsafe.cfg` | retired, was unsafe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=12, Forge=TRUE, Peeks=TRUE, Legacy=TRUE` | 90 | 4 | Refutes exactly `LegacyChargesFollowHost` in the run of decision 45. Retired by decision 90 |
| `RetainPeekUnsafe.cfg` | retired, was unsafe | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=1, Budget=12, Forge=TRUE, Peeks=TRUE, Legacy=TRUE` | 326 | 5 | Refutes exactly `LegacyChargesFollowHost` in the run of decision 45. Retired by decision 90 |
| `MC_CheckpointReplay_Legacy_IndBase_Apalache.cfg` | retired, was Apalache BASE | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=1, MaxTxns=1, Blocks=2, Budget=12, Forge=TRUE, Peeks=TRUE, Legacy=TRUE` | - | 0 | `NoError` in the run of decision 45. Retired by decision 90 |
| `MC_CheckpointReplay_Legacy_IndStep_Apalache.cfg` | retired, was Apalache STEP | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=1, MaxTxns=1, Blocks=2, Budget=12, Forge=TRUE, Peeks=TRUE, Legacy=TRUE` | - | 1 | `NoError` in the run of decision 45. Retired by decision 90 |
| `JoinResidueUnsafe_IndStep_Apalache.cfg` | Apalache Error control | `Chans={"d1","v1"}, Vol={"v1"}, Vals={"a"}, Konts={"k"}, MaxTxnOps=2, MaxTxns=2, Blocks=2, Budget=3, Forge=TRUE, Peeks=FALSE` | - | 1 | `Error` in `SweptClean`, marker `Swept"` |

#### 5.2.3 Unsafe controls and complements of CheckpointReplay.tla

*Table 9. What each Unsafe counterexample shows, and the complement run.*

| Control | Flag | Refuted invariant | What the counterexample shows | Complement |
|---|---|---|---|---|
| `UuidUnsafe` | `UseUuid = TRUE` | T1 `ReplayPrefixEqual` | Each identity carries a nonce of its run, so the validator logs other identities than the proposer, and the replay log stops being a prefix of the play log. | 6,233 states, depth 22, no other violation |
| `RootIgnoresVolatileUnsafe` | `RootIgnoresVolatile = TRUE` | T2 `SameRootIffSameState` | No sweep runs, and the root skips the volatile channels. So two checkpoints share a root but differ in volatile state. | 6,813 states, depth 22, no other violation |
| `DoublePairUnsafe` | `DoublePair = TRUE` | T3 `PairedOnce` | `verify` does not stop after the first bound key, so one COMM pairs under its consume key and again under its produce key. | 6,811 states, depth 22, no other violation |
| `JoinResidueUnsafe` | `JoinResidue = TRUE` | T4 `NoVolatileResidue` | The sweep removes data and continuations only, as `remove_all_continuations` does, so a volatile join entry reaches the history trie. | 6,813 states, depth 22, no other violation |
| `StagingDivergenceUnsafe` | `StagingDivergence = TRUE` | T6 `ReplayOutcomeEqual` | An unpaired replay fire fails at staging, which is the rule of decision 19. Play runs out of phlo at a produce fire of its second transaction, so the log lacks that COMM. Replay drops the transaction and rejects an honest block, as in the [replay finding](findings/space-replay-out-of-phlo.md). | 6,561 states, depth 22, no other violation |
| `AcceptUnpairedUnsafe` | `AcceptUnpaired = TRUE` | T1 `ReplayPrefixEqual` | An unpaired replay fire commits as if it paired. When the proposer omits the COMM of its last fire, the validator commits and logs that fire, so its log stops being a prefix of the published log. | 8,357 states, depth 22, no other violation |
| `LegacyPreAfterObserveUnsafe` | `LegacyPreAfterObserve = TRUE` | T6 `ReplayOutcomeEqual` | The pre-charge of a fire comes after its observer calls. Play runs out of phlo at that pre-charge, so the log lacks the fire. Replay then reaches the pairing check first and diverges on an honest block. | 34,227 states, depth 22, no other violation in the run of decision 45. Retired by decision 90 with the Legacy mode |
| `LegacyTailDroppedUnsafe` | `LegacyTailDropped = TRUE` | U13 `LegacyChargesFollowHost` | The job charges no tail after the commit, so the legacy log of play misses the post-charges of the last operation. | 33,887 states, depth 22, no other violation in the run of decision 45. Retired by decision 90 with the Legacy mode |
| `RetainPeekUnsafe` | `RetainPeek = TRUE` | U13 `LegacyChargesFollowHost` | A peek fire keeps its record, as the retention before Rule E did. The space then makes one host step fewer than the host program, which removes the record and sends it again. | 35,243 states, depth 22, no other violation in the run of decision 45. Retired by decision 90 with the Legacy mode |

#### 5.2.4 Apalache checks of CheckpointReplay.tla

The gate runs six Apalache checks on this module, with the names `base`, `step`, `step-doublepair-unsafe`, `step-joinresidue-unsafe`, `legacy-base`, and `legacy-step`.
Changed by [decision 90](decision-register.md#decision-90): the checks `peek-base` and `peek-step` replace `legacy-base` and `legacy-step`, so the six names end with `peek-base` and `peek-step`.
BASE checks `Init` against `IndInv`, and STEP starts from `IndInit`, the set of every state that satisfies `IndInv`.
Both pass with `NoError`, so `PairedOnce` and `NoVolatileResidue` hold at every depth for the constants of the configuration.
With `DoublePair`, one replay stage step breaks `StagedInv`, and the violation holds the marker `vStaged[`.
With `JoinResidue`, one deploy-end step leaves a volatile join and breaks `SweptClean`, with the marker `Swept"`.

The budget, the forged logs, and the stops of decision 36 keep `IndInv` inductive, so both checks pass with `Budget=3` and `Forge=TRUE`.
The checks `legacy-base` and `legacy-step` prove `IndInv` with peeks and the legacy charges, with one operation in one transaction of each block.
The recipe steps are `p1-tla-apalache-base`, `p1-tla-apalache-step`, `p1-tla-apalache-step-doublepair-unsafe`, `p1-tla-apalache-step-joinresidue-unsafe`, `p1-tla-apalache-legacy-base`, and `p1-tla-apalache-legacy-step`.

Changed by [decision 90](decision-register.md#decision-90): the checks `peek-base` and `peek-step` prove `IndInv` with peeks in a token deploy.
Each block has one transaction with one operation.
Their limit is `Budget=3`, the largest spending of one peek fire and its re-store.
Both pass with `NoError` in the runs of 2026-10-27.
The recipe generator reads the names of `APALACHE_CHECKS`, so a recipe of this gate names `p1-tla-apalache-peek-base` and `p1-tla-apalache-peek-step`.

#### 5.2.5 The two-block replay model

The configuration `MC_CheckpointReplay_TwoBlock.cfg` is the two-block replay model of the leaf `rrs-fv-rocq-tla-two-block-replay-model`.
The validator of block 2 resets to the root of block 1, and TLC explores 94,049 distinct states to depth 41 with no violation.
Its Unsafe controls are the nine configurations of Table 9 with their complements, which use `Blocks=1`.
Its Apalache checks use `Blocks=2`.

Changed by [decision 90](decision-register.md#decision-90): three of the nine controls are retired with the Legacy mode, so six controls remain.
The configuration `MC_CheckpointReplay_Peek_TwoBlock.cfg` checks two blocks with peeks: 33,410 distinct states to depth 43, with no violation.

The invariant map names these property tests for T1 to T4 and T6:

- T1 `ReplayPrefixEqual`: `prop_native_space_replay_reproduces_play`, `prop_space_txn_cross_replay_with_host`, and `prop_space_txn_repeated_channel_groups_equal_host`.
- T2 `SameRootIffSameState`: `prop_space_txn_play_root_equals_host`.
- T3 `PairedOnce`: `prop_native_space_replay_reproduces_play`.
- T4 `NoVolatileResidue`: `prop_sweep_volatile_exact_and_root_neutral`.
- T6 `ReplayOutcomeEqual`: `prop_native_space_replay_denial_keeps_prefix`.

The integration suite checks the same replay on the Rust code (section [7.4](#74-deterministic-substrate-suites)).
Its group B tests the checkpoints, and its group C tests the replay.

The recipe `rrs-p1-tla-checkpoint` has 29 steps.
Its TLC steps are `p1-tla-safe-mc-checkpointreplay`, `p1-tla-safe-mc-checkpointreplay-twoblock`, `p1-tla-uuidunsafe`, `p1-tla-uuidunsafe-complement`, `p1-tla-rootignoresvolatileunsafe`, `p1-tla-rootignoresvolatileunsafe-complement`, `p1-tla-doublepairunsafe`, and `p1-tla-doublepairunsafe-complement`.
They also include `p1-tla-joinresidueunsafe`, `p1-tla-joinresidueunsafe-complement`, `p1-tla-stagingdivergenceunsafe`, `p1-tla-stagingdivergenceunsafe-complement`, `p1-tla-acceptunpairedunsafe`, and `p1-tla-acceptunpairedunsafe-complement`.
Decision 45 adds `p1-tla-safe-mc-checkpointreplay-peek`, `p1-tla-safe-mc-checkpointreplay-legacy`, and `p1-tla-safe-mc-checkpointreplay-legacy-twoblock`.
It also adds `p1-tla-legacypreafterobserveunsafe`, `p1-tla-legacytaildroppedunsafe`, and `p1-tla-retainpeekunsafe`, each with its step `-complement`.
Its other steps are the six Apalache steps above.

Changed by [decision 90](decision-register.md#decision-90): a recipe of the gate of the merge of `702496775` has 22 steps.
It drops `p1-tla-safe-mc-checkpointreplay-legacy`, `p1-tla-safe-mc-checkpointreplay-legacy-twoblock`, and the three legacy controls with their complements.
It adds `p1-tla-safe-mc-checkpointreplay-peek-twoblock`, and its two Apalache steps of peeks replace the two legacy steps.

### 5.3 TxnLockCoverage.tla

[TxnLockCoverage.tla](../../../formal/tlaplus/reified_rspaces/TxnLockCoverage.tla) models [lock coverage](glossary.md#lock-coverage) (FR-4).
Space transactions and host operations share one hot store.
A transaction takes the stripes of its lock keys at begin.
Each staging step checks coverage, also of the phase-B stripes of the join channels of a produce.
A host operation runs atomically under its own stripes, and TLC explores every interleaving of begins, stages, commits, and host operations.
The channels `a` and `b` have distinct stripes, and the groups include `<<"a","a">>` and `<<"b","b">>`, which repeat a channel (FR-1').

#### 5.3.1 Invariants of TxnLockCoverage.tla

*Table 10. The invariants of TxnLockCoverage.tla.*

| Id | Invariant | Meaning |
|---|---|---|
| T5 | `Serializable` | The committed history equals a serial order: some order of the committed units, one for each transaction and one for each host operation, gives every recorded outcome under the host rule and ends in the current store. |
| Auxiliary | `TypeOK` | The type invariant of the module. |
| Auxiliary | `LockIndInv` | The inductive strengthening of T5 for the Apalache checks. TLC checks it on every reachable state of `MC_TxnLockCoverage.cfg`. |
| Auxiliary | `CommitOrderWitness` | When the ghost variable `serialOk` holds, the commit order itself witnesses T5. TLC checks it on every reachable state of `MC_TxnLockCoverage.cfg`. |

```math
\begin{aligned}
\mathit{Serializable} &\triangleq \exists\, \pi \in \mathit{PermTable}[\mathrm{Len}(\mathit{hist})] : \mathit{SerialRunOK}(\mathit{Flatten}(\pi)) \\
\mathit{LockIndInv} &\triangleq \mathit{TypeOK} \land \mathit{serialOk} \land \mathit{ShapeInv} \land \mathit{LocksDisjoint} \land \mathit{BudgetInv} \land \forall t \in \mathit{Txns} : \mathit{tstate}[t] = \text{open} \Rightarrow \mathit{OpenInv}(t)
\end{aligned}
```

`OpenInv` says that the host rule allows each staged outcome of an open transaction, and that the transaction covers each one.
It also says that the staged view agrees with the store on every protected key.

#### 5.3.2 Configurations and results of TxnLockCoverage.tla

Every configuration of this module has the same bounds line: `Chans={"a","b"} (stripes 1, 2), Groups={<<"a">>,<<"b">>,<<"a","b">>,<<"a","a">>,<<"b","b">>} (FR-1'), Txns={"t1","t2"}, MaxTxnOps=2, MaxHostOps=2`.
The flags `CheckCoverage` and `CheckJoinCoverage` turn the two coverage checks on or off.

*Table 11. The configurations of TxnLockCoverage.tla.*

| Configuration | Leg | Distinct states | Depth | Result | Complement |
|---|---|---|---|---|---|
| `MC_TxnLockCoverage.cfg` | safe | 2,424,561 | 11 | No invariant violated (`Serializable`, `TypeOK`, `LockIndInv`, `CommitOrderWitness`) | - |
| `UncoveredChannelUnsafe.cfg` | unsafe | 1,428 | 5 | Refutes exactly `Serializable` | 7,423,409 states, depth 11, no other violation |
| `UnjoinedChannelUnsafe.cfg` | unsafe | 164,411 | 8 | Refutes exactly `Serializable` | 2,542,569 states, depth 11, no other violation |
| `MC_TxnLockCoverage_IndBase_Apalache.cfg` | Apalache BASE, `lock-base` | - | 0 | `NoError` | - |
| `MC_TxnLockCoverage_IndStep_Apalache.cfg` | Apalache STEP, `lock-step` | - | 1 | `NoError` | - |
| `UncoveredChannelUnsafe_IndStep_Apalache.cfg` | Apalache Error control, `lock-step-uncovered-unsafe` | - | 1 | `Error` in `OpenInv`, marker `stagedOne` | - |
| `UnjoinedChannelUnsafe_IndStep_Apalache.cfg` | Apalache Error control, `lock-step-unjoined-unsafe` | - | 1 | `Error` in `OpenInv`, marker `stagedOne` | - |

The two Unsafe controls show these counterexamples:

- `UncoveredChannelUnsafe` sets `CheckCoverage = FALSE`. A transaction stages an operation on a channel without its stripe (review finding F-LOCK-1). A host operation then changes that channel between the staging and the commit, and no serial order gives the recorded outcomes.
- `UnjoinedChannelUnsafe` sets `CheckJoinCoverage = FALSE`. A produce checks the stripe of its own channel but not the phase-B stripes of its join channels. Two transactions on disjoint stripes then each store one half of a waiting join, which no serial order allows.

The recipe `rrs-p1-tla-lock` has 9 steps: `p1-tla-safe-mc-txnlockcoverage`, `p1-tla-uncoveredchannelunsafe`, `p1-tla-uncoveredchannelunsafe-complement`, `p1-tla-unjoinedchannelunsafe`, `p1-tla-unjoinedchannelunsafe-complement`, `p1-tla-apalache-lock-base`, `p1-tla-apalache-lock-step`, `p1-tla-apalache-lock-step-uncovered-unsafe`, and `p1-tla-apalache-lock-step-unjoined-unsafe`.
The recipe `rrs-p1-tla-lock-core` has the same steps without the two complements, which saves about 18 minutes of a run.
The invariant map names `prop_space_txn_rejects_uncovered_channels` for T5.

## 6. Negative controls

A negative control is a check that must fail ([negative control](glossary.md#negative-control)).
It shows that a passing check depends on the rule that the control changes [[DLS78](#ref-dls78)].

### 6.1 Rocq mutants

At the close of phase P4, the script `scripts/verify-reified/rocq-negative-controls.py` held 75 mutants.
Table 12 holds 29 and Table 39 of section [11.5](#115-negative-controls-of-p4) holds 29.
Table 45 of section [11.10](#1110-metering-of-decision-42) holds 5, and Table 47 of section [11.11](#1111-native-execution-of-decisions-46-and-47) held 1, and holds 2 since decision 47.
Table 50 of section [11.12](#1112-re-entry-of-decision-43) and Table 55 of section [11.13](#1113-peek-re-store-of-decision-45) hold 3 each, and Table 59 of section [11.14](#1114-legacy-charges-of-decision-45) holds 5.
Each mutant replaces text that must occur exactly once in a scratch copy of its module, so a stale mutant fails.
The control passes only when the mutated copy fails to compile and the first error lies inside one of the expected declarations.

The pristine modules must compile first. The run after the merge of [decision 44](decision-register.md#decision-44) passed all 57 mutants of that time (`target/verification/reified-rspaces/merge-car/proofs-2.log`).
The run of [decision 42](decision-register.md#decision-42) passed all 62 mutants after the 10 pristine modules compiled (`target/verification/reified-rspaces/d42/proofs.log`).
The run of [decision 43](decision-register.md#decision-43) passed all 66 mutants after the 10 pristine modules compiled (`target/verification/reified-rspaces/d43/gates/proofs.log`).
The run of [decision 45](decision-register.md#decision-45) passed all 70 mutants after the 10 pristine modules compiled (`target/verification/reified-rspaces/d45/gates/proofs.log`).
The run of its Option P passed all 75 mutants after the 11 pristine modules compiled (`target/verification/reified-rspaces/d45/option-p-gates/proofs.log`).

*Table 12. The 29 Rocq mutants of the P1 modules. EC is EventCorrelation.v, and VS is VolatileSweep.v.*

| Id | Module | What the mutant changes | Must fail in | Rule it shows |
|---|---|---|---|---|
| `vs-strict-order` | VS | Adjacent channels of a group must differ (the FR-1 strictness). | `nondecreasing_sorted` | FR-1' |
| `vs-example-claims-fr1` | VS | The H22 example claims that `[x; x]` is not canonical. | `repeated_group_canonical_when_sorted` | FR-1' |
| `vs-unique-without-antisymmetry` | VS | The uniqueness lemma loses its antisymmetry premise. | `sorted_unique_canonical` | FR-1' |
| `vs-weak-antisymmetry` | VS | The antisymmetry premise concludes nothing. | `sorted_unique_canonical` | FR-1' |
| `vs-no-totality` | VS | The totality premise holds for every comparison. | `isort_canonical` | FR-1' |
| `vs-keys-ignore-order` | VS | Collision freedom says nothing about two continuation keys. | `sorted_keys_injective` | FR-1' |
| `vs-sweep-skips-canonical-check` | VS | The sweep does not validate the order of the stored join groups. | `validate_spec` | FR-1 |
| `vs-sweep-ignores-open-txn` | VS | The handle sweeps under an open transaction of the same task. | `sweep_exact` | FR-9' |
| `ec-check-rejects-repeats` | EC | The group check rejects a repeated channel again. | `canonical_nondecreasing` | FR-1' |
| `ec-h17-claims-fr1` | EC | H17 claims that a repeated channel fails. | `non_canonical_fails_closed` | FR-1' |
| `ec-unique-without-antisymmetry` | EC | The uniqueness lemma loses its antisymmetry premise. | `sorted_unique_canonical` | FR-1' |
| `ec-read-caches-rejected-key` | EC | A rejected continuations read caches its key. | `access_grows` | FR-1 |
| `ec-scope-does-not-reset` | EC | `begin_evaluation_scope` keeps the tracker. | `two_evaluations_commit` | FR-5' |
| `ec-store-swap-ignored` | EC | The tracker ignores the store identity. | `scope_parents_other` | FR-5' |
| `ec-session-change-ignored` | EC | The tracker ignores the session. | `scope_parents_other` | FR-5' |
| `ec-parent-reuse-admitted` | EC | A second commit under one parent in one scope is admitted. | `run_calls_scope` | FR-5' |
| `ec-two-evaluations-claim-fr5` | EC | The two-evaluation lemma claims that the second evaluation fails after a scope reset. | `two_evaluations_commit` | FR-5' |
| `ec-no-reset-claims-commit` | EC | The two-evaluation lemma claims that a commit without a reset reuses the parent. | `two_evaluations_commit` | FR-5' |
| `ec-fire-stores-incoming` | EC | A peek fire stores its non-persistent incoming datum again, in the view and in both commits. | `fire_stores_no_datum` | FR-10 |
| `ec-h11-claims-incoming-stored` | EC | H11 claims that a committed non-persistent produce-side peek fire stores its incoming datum. | `peek_reproduces_trace_eq_host` | FR-10 |
| `ec-peek-retains` | EC | A consume-side peek fire keeps its stored records, in the view and in both commits (the retention of FR-10). | `fire_view_removes` | Decision 45 |
| `ec-restore-skipped` | EC | The agent stages no re-store after a consume-side peek fire. | `restores_are_produce_peeks` | Decision 45 |
| `ec-restore-wrong-identity` | EC | The re-store sends the matched value instead of the stored record, so it takes another produce identity. | `restore_same_identity` | Decision 45 |
| `ec-plan-stores-incoming` | EC | The head-only plan stores the datum after a peek fire instead of the re-offer. | `offer_keeps_no_pending_match` | FR-10 |
| `ec-reoffer-due-without-a10` | EC | The re-offer is also due after a persistent waiter. | `offer_ops_reoffers` | FR-10 |
| `ec-replay-fire-fails-at-staging` | EC | An unpaired replay fire fails at staging, which is the rule of decision 19, so replay stages fewer operations than play. | `replay_stage_sim` | Decision 36 |
| `ec-unpaired-skips-observe-comm` | EC | An unpaired replay fire fails before its `observe_comm` call, so replay makes fewer calls than play. | `replay_produce_sim` | Decision 36 |
| `ec-unpaired-fire-commits` | EC | An unpaired replay fire commits: it logs, applies its effects, and unbinds a COMM that staging did not pair. | `unpaired_fire_inert` | Decision 36 |
| `ec-split-zero-child` | EC | A split appends the segment $`(s, i)`$ instead of the DR-84 segment $`(s, i + 1)`$, so a child segment can equal an operation segment. | `sched_part_nonzero` | Decision 44 |

Eleven mutants cover FR-1 and FR-1', six cover FR-5', and one covers FR-9'.
Four cover FR-10, three cover decision 36, one covers decision 44, and three cover decision 45.
[Decision 45](decision-register.md#decision-45) disabled the FR-10 controls `ec-kept-includes-incoming` and `ec-h11-claims-p1-deviation`, because Rule E removes the kept records that they mutate.
The script keeps both controls as comments with that reason.

### 6.2 TLA+ and Apalache controls

The TLA+ controls are the eight Unsafe configurations, with their complements, and the four Apalache Error controls.
Tables 8, 9, and 11 give each control, its refuted invariant, and what its counterexample shows.
The Error controls are `step-doublepair-unsafe` (marker `vStaged[`), `step-joinresidue-unsafe` (marker `Swept"`), `lock-step-uncovered-unsafe` (marker `stagedOne`), and `lock-step-unjoined-unsafe` (marker `stagedOne`).

### 6.3 Rust negative controls

The substrate suites hold four negative controls:

- `correlation_rejects_datum_without_produce_event` (`space_store_handle.rs:5433`) and `correlation_rejects_comm_before_trigger` (`space_store_handle.rs:5449`) show that the event correlation of the commit rejects a defect.
- `space_store_handle_remove_all_continuations_keeps_joins_control` (`reified_space_store_handle.rs:1596`) pins the HEAD behavior that `JoinResidueUnsafe` models.
- `space_store_handle_host_permuted_keys_break_checkpoint_control` (`reified_space_store_handle.rs:1822`) shows that the host refuses a checkpoint with one channel set under two orders.
- Changed by [decision 89](decision-register.md#decision-89) (DR-129): host replay of a repeated channel now follows the play log. So `space_store_handle_host_replay_follows_a_repeated_channel` (`reified_space_store_handle.rs:2654`) replaces the former fifth control.

The P4 suite `rholang/tests/reified_queue_replay.rs` holds the control of [decision 36](decision-register.md#decision-36), `space_queue_out_of_phlo_sweep_replays_equal` (`reified_queue_replay.rs:609`).
It plays a space deploy out of phlo at many limits, and it replays each play log as Casper does.
On the code before the fix, 143 of its 232 deploys replayed to another outcome than play (`target/verification/reified-rspaces/p4/fx-c/step1-sweep-before.log`).
After the fix, every deploy replays to the outcome of play (`step3-sweep-after.log` of the same directory).

The regression suite has its own controls (section [8.4](#84-negative-controls-of-the-regression-suite)).

### 6.4 Checker self-tests

The runner `scripts/verify-reified/run-checker-tests.py` runs the unit-test modules of the checkers in `scripts/verify-reified/tests/`.
A module passes only when it has at least one test and every test passes.
A skipped test, an expected failure, and an unexpected success make the module fail, because they give no evidence.
The runner sets `sys.dont_write_bytecode`, so a run writes no `__pycache__` directory into the snapshot.

*Table 13. The checker self-tests (last run: 278 tests, 0 failures).*

| Module | Tests | What the tests check |
|---|---|---|
| `test_checkers` | 108 | The consensus-checklist checker (21), the footprint checker (28), the completeness checker (11), the Rust citation rule (10) and module (4), the ORD phase of the invariant-map checker (8), the production scan (7), the model-map checker for a phase other than P1 (9), the P1 ids H23 and T6 of decision 36 in both map checkers (5), and the merge script of the queue parity golden (5). |
| `test_closure` | 87 | The policy loading (5), the modeled rules (11), the invariant rules (6), the entry-point rules (4), the document rules (10), the audit harness (22), the ledger-copy rules (11) and controls (7), and the runner itself (11). |
| `test_doc_lint` | 83 | Every rule of `doc_lint.py` on a passing fixture and a failing fixture, the command line, the render check, and a manifest row that names an example file. |

## 7. Property-based tests and substrate suites

### 7.1 Configuration

Each [property-based test](glossary.md#property-based-test) of P1 uses the library proptest 1.11.0 [[CH00](#ref-ch00), [PT](#ref-pt)].
Its configuration fixes `cases: 64`, `rng_seed: RngSeed::Fixed(SEED)` with `SEED = 0x0E0_5EED_2026_1004`, and `failure_persistence: None` (`reified_space_store_handle_props.rs:45-54`, `reified_space_store_handle_par.rs:356-362`).
The recipes also set `PROPTEST_CASES=64` and `PROPTEST_RNG_SEED=20261004` in their environment.
These variables feed only `ProptestConfig::default()`, and the explicit fields override them, so a run has the same cases with or without the variables.
Without failure persistence, a run writes nothing to the source tree.

The generators also make groups that are not canonical, with the probability 0.15, which the substrate must reject with no effect.
They make sorted groups that repeat a channel, with the probability 0.15, which the substrate must accept (FR-1').
Where a property allows peeks, a generated consume peeks with the probability 0.6.

### 7.2 The 23 P1 properties

*Table 14. The 23 properties of phase P1 in the invariant map.*

| # | Property | Location | Covers | What it checks |
|---|---|---|---|---|
| 1 | `prop_space_txn_play_trace_equals_host` | `reified_space_store_handle_props.rs:1981` | H1 | A commit of staged operations gives the observer calls and events of the host. |
| 2 | `prop_space_txn_play_root_equals_host` | `reified_space_store_handle_props.rs:1986` | H2, T2 | The committed state, and so the checkpoint root, equals the host state. |
| 3 | `prop_space_txn_cross_replay_with_host` | `reified_space_store_handle_props.rs:1992` | T1 | A transaction play log replays through the host, and both logs are equal. |
| 4 | `prop_space_txn_view_equals_committed_store` | `reified_space_store_handle_props.rs:1999` | H6 | The reads after staging equal the store after the commit, also with peek fires and their re-offers. |
| 5 | `prop_space_txn_joins_lockstep` | `reified_space_store_handle_props.rs:2004` | H7 | Join entries and continuations change in lockstep, in the view and in the committed store. |
| 6 | `prop_sweep_volatile_exact_and_root_neutral` | `reified_space_store_handle_props.rs:2009` | H13, H14, H15, T4 | The sweep removes exactly the volatile records, continuations, and joins, keeps the durable state, and does not move the root. |
| 7 | `prop_sub_orders_contiguous_and_disjoint` | `reified_space_store_handle_props.rs:2014` | H8 | Sub-orders sort between their parent and the next step, never equal a reduction order, and keep the events of a transaction together. |
| 8 | `prop_space_txn_abort_inert` | `reified_space_store_handle_props.rs:2030` | H9 | A transaction that drops without a commit leaves no event, observer call, write, or counter change, and it releases its locks. |
| 9 | `prop_event_coverage_holds_for_generated_commits` | `reified_space_store_handle_props.rs:2035` | H10 | Each committed store change has its event, and each COMM follows its trigger event. |
| 10 | `prop_space_txn_peek_restore` | `reified_space_store_handle_props.rs:2040` | H5, H11, H12 | A peek fire has the calls, events, and state of the HEAD peek path, with the re-offer and the re-stores as the next produces, and it replays and reports from the play log. |
| 11 | `prop_root_leaf_record_count_matches_history` | `reified_space_store_handle_props.rs:2046` | H16 | The root leaf record count is the number of records in the leaf. |
| 12 | `prop_counter_timing_play_equals_replay` | `reified_space_store_handle_props.rs:2051` | H3 | Play counts the fired produce. The COMMs of the receipts equal those of the log, which equal the COMMs of the host. |
| 13 | `prop_space_txn_non_canonical_inputs_fail_closed` | `reified_space_store_handle_props.rs:2058` | H9, H17, H22 | A group that is not canonical fails before any store or cache effect, and the checkpoint root equals the reference. |
| 14 | `prop_space_txn_reads_root_neutral` | `reified_space_store_handle_props.rs:2068` | H18 | Reads of canonical keys never change the checkpoint root. |
| 15 | `prop_space_txn_parent_order_single_commit` | `reified_space_store_handle_props.rs:2079` | H20 | At most one transaction commits under one parent order, and a second commit fails with `ParentOrderReused` and no effect. |
| 16 | `prop_space_txn_store_identity_ignores_ord_only_fields` | `reified_space_store_handle_props.rs:2084` | H21 | Channels that differ only in a field of the Rust ordering are one channel for every decision of the substrate. |
| 17 | `prop_space_txn_rejects_uncovered_channels` | `reified_space_store_handle_props.rs:2091` | T5 | An operation on a channel without its stripe fails with `UnlockedChannel` and no effect, and the final state equals a serial order. |
| 18 | `prop_space_txn_par_identity_ignores_locally_free` | `reified_space_store_handle_par.rs:365` | H21 | `Par` channels that differ only in `locally_free` stage, read, commit, and checkpoint as one channel. |
| 19 | `prop_space_txn_repeated_channel_groups_equal_host` | `reified_space_store_handle_props.rs:2096` | H1, H2, H5, H17, T1 | Sorted groups that repeat a channel give the calls, events, state, and root of the host, and they replay to the play root. |
| 20 | `prop_native_space_replay_fails_closed` | `native_session/space.rs:3699` | H4, H19 | An outcome that does not fit, another candidate, or a row that is not ready fails the commit closed. The failed operation has no effect, and the operations before it stay applied. |
| 21 | `prop_native_space_replay_denial_keeps_prefix` | `native_session/space.rs:3653` | H23, T6 | A recorded denial at one operation fails the commit with the denial error of the epoch. The operations before it stay applied, as play of the prefix applies them. |
| 22 | `prop_native_space_replay_reproduces_play` | `native_session/space.rs:3618` | T1, T3 | Native replay over the rows of play commits the receipts, the store and the produce counters of play. It consumes one row for each operation. |
| 23 | `space_native_vectordb_replay_equal` | `rholang/tests/reified_native_spaces.rs:1261` | H29 | The test plays deploys in order on one chain and certifies each through its own native replay from its parent root. |

### 7.3 The 18 witness tests

A [witness test](glossary.md#witness-test) is a deterministic test of one case of a headline or a rule.
The invariant map lists 18 witness tests for P1.
The test `space_store_handle_commit_checks_cost_changed_entries` covers no headline, because the models do not include cost.

*Table 15. The 18 witness tests of phase P1.*

| Test | Location | Rule | Covers | What it shows |
|---|---|---|---|---|
| `space_store_handle_repeated_group_consume_fire_binds_distinct_records` | `reified_space_store_handle.rs:2351` | FR-1' | H1, H2, H17 | A consume on a group that repeats a channel binds one record for each occurrence. |
| `space_store_handle_repeated_group_produce_fire_binds_incoming_once` | `reified_space_store_handle.rs:2431` | FR-1' | H1, H2, H9, H17 | A produce-side fire binds the incoming datum exactly once, and a fire that binds it twice fails closed. |
| `space_store_handle_unsorted_repeat_fails_closed` | `reified_space_store_handle.rs:2582` | FR-1' | H9, H17, H18 | A repeat out of sorted order fails before any access, and the checkpoint keeps the reference root. |
| `space_store_handle_evaluation_scope_resets_parent_orders` | `reified_space_store_handle.rs:2703` | FR-5' | H20 | After `begin_evaluation_scope`, a second evaluation of one deploy commits under the same parent order. |
| `space_store_handle_store_reset_resets_parent_orders` | `reified_space_store_handle.rs:2730` | FR-5' | H20 | A reset or a revert starts a new tracking scope. |
| `space_store_handle_sweep_in_open_transaction_fails_closed` | `reified_space_store_handle.rs:2753` | FR-9' | H13 | A sweep in an open transaction of the same task fails with `NestedTransaction` before it takes a lock. |
| `space_store_handle_commit_checks_cost_changed_entries` | `reified_space_store_handle.rs:2940` | FR-7' | none | The always-on checks copy as many records for 1 stored record as for 32. |
| `space_store_handle_produce_peek_join_removes_stored_and_leaves_incoming_unstored` | `reified_space_store_handle.rs:3194` | FR-10 | H5, H6, H11 | A produce-side peek join removes its stored non-persistent record and never stores its incoming datum, in the view or in the store ([decision 45](decision-register.md#decision-45)). |
| `space_store_handle_peek_reoffer_fires_next_waiter` | `reified_space_store_handle.rs:3278` | FR-10 | H3, H6, H11 | The re-offer fires the next waiter, and the counter steps once for each produce. |
| `space_store_handle_peek_reoffer_stores_without_waiter` | `reified_space_store_handle.rs:3377` | FR-10 | H1, H3, H11 | With no second waiter, the re-offer stores the datum, as the HEAD re-produce does. |
| `space_store_handle_peek_reoffer_equals_head_reproduce` | `reified_space_store_handle.rs:3444` | FR-10 | H1, H11 | The re-offer has the calls, events, contents, and root of the HEAD re-produce. |
| `space_store_handle_peek_reoffer_authority_conflict_fails_at_reoffer` | `reified_space_store_handle.rs:3542` | FR-10 | H1, H6, H11 | A conflicting authority fails the commit at the re-offer, and the peek fire stays applied. |
| `space_store_handle_peek_reoffer_replay_and_report` | `reified_space_store_handle.rs:3580` | FR-10 | H1, H11, T1 | A peek fire and its re-offer play the log and the root of the HEAD operations, and host replay of that log with the HEAD operations reaches the same root. |
| `space_store_handle_peek_fire_receipt_flags` | `reified_space_store_handle.rs:3660` | FR-10 | H1, H11 | Every result of a peek fire keeps the persist flag of the host, and the re-store and the re-offer report Stored with the identities of their records. |
| `space_store_handle_peek_restore_equals_head_reproduce` | `reified_space_store_handle.rs:3809` | FR-10 | H1, H2, H11, H12 | A peek and its re-stores have the events, observer calls, state, and root of the HEAD program, whose reducer sends the peeked data again, in play, replay, and reporting. |
| `space_store_handle_restore_without_removal_duplicates_record` | `reified_space_store_handle.rs:3890` | FR-10 | H2, H11 | Control: the removal and the re-store leave one copy of the record. A re-store without the removal leaves two copies, and a removal without the re-store loses the record. |
| `space_store_handle_receipt_keeps_the_host_flags` | `space_store_handle.rs:5792` | FR-10 | H11 | The receipt keeps the flag of the host for every result, and results that do not line up with the candidates fail closed. |
| `space_queue_out_of_phlo_sweep_replays_equal` | `reified_queue_replay.rs:609` | Decision 36 | H23, T6 | A queue deploy that runs out of phlo at each limit of a sweep replays to the error codes and the cost of play, which Casper compares. A divergent pair at the limit 100000 does too. |

### 7.4 Deterministic substrate suites

*Table 16. The deterministic suites of the substrate and their recipe steps.*

| Suite | Tests | Subject | Recipe: step |
|---|---|---|---|
| `rspace++/tests/reified_space_store_handle.rs`, group A | 22 | Host parity of every operation shape against a twin host. | `rrs-p1-rspace`: `p1-integration` |
| Group B | 5 | Checkpoints, history read-through, and the LMDB round trip `space_store_handle_lmdb_checkpoint_round_trip` (`reified_space_store_handle.rs:1343`). | The same step |
| Group C | 11 | Replay lookup parity with host replay, the typed divergence at commit, and the replay of a rejection of play ([decision 36](decision-register.md#decision-36)). | The same step |
| Group D | 7 | The volatile sweep. | The same step |
| Group E | 3 | Reporting delegation. | The same step |
| Group F | 15 | The review regressions: canonical order, store identity, trigger-key pairing, lock coverage, parent orders, nested begin, sweep bookkeeping, and peeks in replay. | The same step |
| Group G | 10 | The round-2 rules FR-1', FR-5', FR-7', and FR-9'. | The same step |
| Group H | 9 | The round-3 rule FR-10 and Rule E of [decision 45](decision-register.md#decision-45): the peek re-offer, the re-store, and the receipt flags. | The same step |
| Library tests of `space_store_handle.rs` (16), `space_play.rs` (1), and `space_replay.rs` (1) | 18 | Sub-orders, view rules, event correlation, store identity, canonical groups, lock stripes, the parent tracker, receipts, counter overflow, and the replay estimate of the sweep. | `rrs-p1-rspace`: `p1-lib` |
| `rspace++/tests/legacy_golden_corpus.rs` | 4 | Channel hashes, event identities, the empty radix root, and a non-empty root with its event. | `rrs-p1-rspace`: `p1-legacy-golden` |
| `rholang/tests/reified_space_store_handle_par.rs` | 3 | Property 23 and two tests of `Par` identity and continuation dedup. | `rrs-p1-rholang`: `p1-rholang-par` |
| `rholang/tests/reified_space_txn_host_bounds.rs` | 1 | `reified_space_txn_host_bounds_hold_for_par_hosts`: each host is a `SpaceTxnHost` over `Par`. | `rrs-p1-rholang`: `p1-rholang-host-bounds` |
| The whole `rspace++` suite, without the four timing tests that HEAD ignores | at least 795 | Every `rspace++` test. The count 795 comes from a run before the LMDB test existed. | `rrs-p1-rspace-full`: `p1-full-rspace` |

The test `space_store_handle_lmdb_checkpoint_round_trip` is the only substrate test that writes to a disk directory, which it makes under `TMPDIR`.
It commits a datum and a parked two-channel join, checkpoints to an LMDB directory, and drops every handle.
Then it reopens the directory, resets to the root, and compares data, continuations, joins, the root, and the leaf record counts.
Every other substrate test uses an in-memory store.

### 7.5 The ORD phase

The phase ORD of the invariant map has one entry, `O1`, of the kind `checklist`.
It binds item 10 of the consensus-preservation checklist (`host-replay-acceptance`) to the property `prop_ordinary_play_replay_equal`.
The witness tests of ORD are `reified_ordinary_regression_r9_play_replay_equality` (rule R9, covers O1) and `ordinary_play_replay_negative_control_detects_mutants` (a negative control, which covers nothing).
`check-invariant-map.py --phase ORD` checks that the checklist item names the property, and that both tests exist.
Section [8.3](#83-the-ordinary-playreplay-property) describes the property.

## 8. Regression checks for ordinary execution

### 8.1 Consensus-preservation checklist

The map `scripts/verify-reified/consensus-checklist.json` restates the 22 items of the checklist of the plan, with the checks that prove each item.
The checker `scripts/verify-reified/check-consensus-checklist.py` confirms each active check at one milestone (section [8.5](#85-milestone-rule-of-the-checklist-checker)).
At the milestone `p1`, it printed `ITEMS=22 CHECKS=116 PASS=109 FAIL=0 SCHEDULED=7 RETIRED=0`.

Table 17 gives each check with its recipe step and the category that it feeds.
Each step `p1-regression-*` belongs to the recipe `rrs-p1-regression`, and the steps `p1-footprint`, `p1-complete`, and `p1-production-scan` belong to `rrs-p1-checks`.
The letters give the category: (T) thoroughly tested, (P) every invariant extracted as a property-based test, and (C) implementation complete.
The step `p1-regression-ordinary` binds the category (P) through the property `prop_ordinary_play_replay_equal`.

A footprint check names its policy and mode.
Mode `byte_identical` needs a match in the key `unchanged`, and mode `approved_edits` also accepts an entry of the key `edits`.
At the milestone `p1`, the policy of every footprint check is `p1`.
The prefix `rs/` stands for `rspace++/src/rspace/`, and `ri/` stands for `rholang/src/rust/interpreter/`.

*Table 17. The 22 items of the consensus-preservation checklist and their checks at the milestone p1.*

| # | Item | Checks: test or checker, step, category | Assertion |
|---|---|---|---|
| 1 | COMM produce sort | `reified_ordinary_regression_r1_comm_produce_sort` (`reified_ordinary_regression.rs:1123`), `p1-regression-ordinary` (T)<br>`reified_ordinary_regression_r5_event_struct_and_proto_bytes` (`reified_ordinary_regression.rs:1625`), `p1-regression-ordinary` (T)<br>`prop_space_txn_play_trace_equals_host` (`reified_space_store_handle_props.rs:1981`), `p1-regression-substrate-props` (T)<br>Footprint `byte_identical`: `rs/trace/**`, `rs/rspace/ops_produce.rs`, `rs/rspace/ops_consume.rs`, `rs/replay_rspace/**`, `p1-footprint` (C)<br>Footprint `approved_edits`: `rs/replay_rspace.rs`, `p1-footprint` (C) | Join COMMs list their produces in the order of `COMM::new`, as at HEAD, and the substrate logs the same event bytes as the host. |
| 2 | No retention of peeked or matched-persistent data | `reified_ordinary_regression_r2_peek_removes_and_reproduces` (`reified_ordinary_regression.rs:1276`), `p1-regression-ordinary` (T)<br>`reified_ordinary_regression_r8_state_dump` (`reified_ordinary_regression.rs:2023`), `p1-regression-ordinary` (T)<br>`producing_then_consuming_on_same_channel_with_peek_should_return_continuation_and_data_and_remove_peeked_data` (`storage_actions_test.rs:323`), `p1-regression-head-storage` (T)<br>`consuming_then_producing_on_same_channel_with_peek_should_return_continuation_and_data_and_remove_peeked_data` (`storage_actions_test.rs:370`), `p1-regression-head-storage` (T)<br>`consuming_then_producing_on_same_channel_with_persistent_flag_should_return_continuation_and_data_and_not_insert_persistent_data` (`storage_actions_test.rs:414`), `p1-regression-head-storage` (T)<br>`peek_removal_does_not_refund_or_recharge_an_introduction` (`comm_observer_tests.rs:446`), `p1-regression-head-observer` (T)<br>`creating_a_comm_event_with_peek_consume_first_should_replay_correctly` (`replay_rspace_tests.rs:472`), `p1-regression-head-replay` (T)<br>`creating_a_comm_event_with_peek_produce_first_should_replay_correctly` (`replay_rspace_tests.rs:545`), `p1-regression-head-replay` (T)<br>`creating_comm_events_on_many_channels_with_peek_should_replay_correctly` (`replay_rspace_tests.rs:607`), `p1-regression-head-replay` (T)<br>Footprint `byte_identical`: `rspace++/tests/storage_actions_test.rs`, `rspace++/tests/replay_rspace_tests.rs`, `rspace++/tests/comm_observer_tests.rs`, `rspace++/tests/comm_observer_tests/**`, `rs/rspace/ops_consume.rs`, `rs/rspace/ops_produce.rs`, `p1-footprint` (C)<br>Footprint `approved_edits`: `ri/reduce.rs`, `p1-footprint` (C) | A peek removes the datum and the reducer produces it again with the same identity, and the six HEAD peek tests of decision 19 pass unchanged. |
| 3 | Greedy joins | `reified_ordinary_regression_r3_greedy_join_first_match` (`reified_ordinary_regression.rs:1465`), `p1-regression-ordinary` (T)<br>`joined_consume_with_same_channel_given_twice_followed_by_produce_should_not_error` (`storage_actions_test.rs:914`), `p1-regression-head-storage` (T)<br>Production scan, key `production_scan.patterns`: `datum_index_key`, `search_data_candidates`, `p1-production-scan` (C)<br>Phase scan of `p1`, key `forbidden_anywhere`: the same tokens, `p1-complete` (C)<br>Footprint `byte_identical`: `rs/match.rs`, `rs/space_matcher.rs`, `ri/matcher/**`, `p1-footprint` (C) | The greedy matcher leaves a join unmatched where a backtracking search would match it, and no arity index or backtracking search exists. |
| 4 | No production EventCoverage | Footprint `byte_identical`: `casper/src/rust/merging/block_index.rs`, `casper/src/rust/merging/mod.rs`, key `no_new_files`: `casper/src/**`, `p1-footprint` (C)<br>Production scan: `event_coverage`, `p1-production-scan` (C)<br>Phase scan of `p1`: `event_coverage`, `p1-complete` (C) | Both merging files equal HEAD, `casper/src` gains no file, and no source holds the token. |
| 5 | Leaf, serializer, and event-struct formats | `reified_ordinary_regression_r4_leaf_bytes` (`reified_ordinary_regression.rs:1541`), `p1-regression-ordinary` (T)<br>`reified_ordinary_regression_r5_event_struct_and_proto_bytes` (`reified_ordinary_regression.rs:1625`), `p1-regression-ordinary` (T)<br>`legacy_golden_corpus_nonempty_root_and_event` (`legacy_golden_corpus.rs:75`), `p1-regression-legacy-golden` (T)<br>Footprint `byte_identical`: `rs/internal.rs`, `rs/trace/**`, `rs/serializers/**`, `rs/history/**`, key `no_new_files`: `rs/trace/**`, `rs/serializers/**`, `rs/history/**`, `p1-footprint` (C) | Leaf bytes and event bytes equal the corpora, and a new field of a host struct fails to compile in R5. |
| 6 | Derived bincode and candidate ranking | `reified_ordinary_regression_r5_event_struct_and_proto_bytes` (`reified_ordinary_regression.rs:1625`), `p1-regression-ordinary` (T)<br>`deterministic_candidates_hash_unchanged` (`reified_ordinary_regression.rs:2320`), `p1-regression-ordinary` (T)<br>Footprint `byte_identical`: `rs/internal.rs`, `rs/trace/**`, `rs/space_matcher.rs`, `rs/rspace/ops_produce.rs`, `rs/rspace/ops_consume.rs`, `models/src/main/protobuf/**`, `models/build.rs`, `models/src/rust/serde_helpers.rs`, `p1-footprint` (C) | Consumes and produces take candidates in ascending order of the hash of their bincode, and the hashes equal the corpus. |
| 7 | Produce and Consume identities | `reified_ordinary_regression_r5_event_struct_and_proto_bytes` (`reified_ordinary_regression.rs:1625`), `p1-regression-ordinary` (T)<br>`legacy_golden_corpus_event_identities` (`legacy_golden_corpus.rs:42`), `p1-regression-legacy-golden` (T)<br>`legacy_golden_corpus_channel_hashes` (`legacy_golden_corpus.rs:28`), `p1-regression-legacy-golden` (T)<br>Footprint `byte_identical`: `rs/trace/**`, `rs/hashing/**`, `models/src/main/protobuf/**`, `models/build.rs`, `models/src/rust/serde_helpers.rs`, `p1-footprint` (C) | Event identities and channel hashes equal the corpora. |
| 8 | Event proto bytes | `reified_ordinary_regression_r5_event_struct_and_proto_bytes` (`reified_ordinary_regression.rs:1625`), `p1-regression-ordinary` (T)<br>Production scan: `write_exclusive`, `writeExclusive`, `p1-production-scan` (C)<br>Footprint `byte_identical`: `models/src/main/protobuf/**`, `models/build.rs`, `casper/src/**`, key `no_new_files`: `models/src/main/protobuf/**`, `p1-footprint` (C) | The prost bytes of the events equal the corpus, and no protobuf or Rust source holds the field of M-1. |
| 9 | Merger unchanged | Footprint `byte_identical`: `rs/merger/**`, `casper/src/rust/merging/**`, key `no_new_files`: `rs/merger/**`, `casper/src/**`, `p1-footprint` (C) | Both merger trees equal HEAD byte for byte and gain no file. |
| 10 | Host replay acceptance | `reified_ordinary_regression_r9_play_replay_equality` (`reified_ordinary_regression.rs:2112`), `p1-regression-ordinary` (T)<br>`prop_ordinary_play_replay_equal` (`reified_ordinary_regression.rs:3313`), `p1-regression-ordinary` (T, P)<br>`ordinary_play_replay_negative_control_detects_mutants` (`reified_ordinary_regression.rs:3324`), `p1-regression-ordinary` (T)<br>`ordinary_program_generator_covers_every_construct` (`reified_ordinary_regression.rs:3512`), `p1-regression-ordinary` (T)<br>Footprint `approved_edits`: `rs/replay_rspace.rs`, `p1-footprint` (C)<br>Footprint `byte_identical`: `rs/replay_rspace/**`, `casper/src/rust/rholang/replay_runtime.rs`, `p1-footprint` (C) | Replay of a fixed program and of 64 generated programs reaches the play roots with the play costs, and the property rejects both replay mutants. |
| 11 | Cost and host-work accounting | `reified_ordinary_regression_r6_cost_vectors` (`reified_ordinary_regression.rs:1932`), `p1-regression-ordinary` (T)<br>`reified_ordinary_regression_r9_play_replay_equality` (`reified_ordinary_regression.rs:2112`), `p1-regression-ordinary` (T)<br>`prop_ordinary_play_replay_equal` (`reified_ordinary_regression.rs:3313`), `p1-regression-ordinary` (T, P)<br>Footprint `byte_identical`: `ri/accounting/**`, `ri/host_work.rs`, `models/src/rust/host_work.rs`, `rs/rspace/accounting.rs`, key `no_new_files`: `ri/accounting/**`, `p1-footprint` (C) | The cost and host-work vectors equal the corpus, and play and replay charge the same cost. |
| 12 | Hot-store dedup identity | `space_store_handle_parity_continuation_dedup` (`reified_space_store_handle.rs:472`), `p1-regression-substrate-integration` (T)<br>Footprint `byte_identical`: `rs/hot_store.rs`, `rs/hot_store/**`, `rs/internal.rs`, `models/src/main/protobuf/**`, `models/build.rs`, key `no_new_files`: `rs/hot_store/**`, `p1-footprint` (C) | The host keeps one of two identical continuations, and the code of that identity equals HEAD. |
| 13 | Checkpoint root | `reified_ordinary_regression_r4_leaf_bytes` (`reified_ordinary_regression.rs:1541`), `p1-regression-ordinary` (T)<br>`reified_ordinary_regression_r9_play_replay_equality` (`reified_ordinary_regression.rs:2112`), `p1-regression-ordinary` (T)<br>`empty_state_hash_should_be_the_same_as_hard_coded_cached_value` (`casper/tests/util/rholang/runtime_spec.rs:18`), `p1-regression-casper-fixture` (T)<br>`state_hash_after_fixed_rholang_term_execution_should_be_hash_fixed_without_hard_fork` (`casper/tests/util/rholang/runtime_spec.rs:43`), `p1-regression-casper-fixture` (T)<br>`legacy_golden_corpus_nonempty_root_and_event` (`legacy_golden_corpus.rs:75`), `p1-regression-legacy-golden` (T)<br>`legacy_golden_corpus_empty_radix_root` (`legacy_golden_corpus.rs:59`), `p1-regression-legacy-golden` (T)<br>Footprint `byte_identical`: `rs/history/**`, `rs/hashing/**`, `rs/hot_store.rs`, `rs/hot_store_action.rs`, `rs/hot_store_trie_action.rs`, `rs/rspace/ispace_impl.rs`, `casper/tests/util/rholang/runtime_spec.rs`, `casper/src/rust/util/rholang/runtime_manager.rs`, `p1-footprint` (C) | The empty-state root, the fixed-term root, and the checkpoint roots equal their HEAD constants and corpora. |
| 14 | Scheduler footprints | Footprint `byte_identical`: `models/src/main/protobuf/**`, `models/build.rs`, `p1-footprint` (C) | The prost encoding of channel keys matches HEAD. |
| 15 | System byte names | Footprint `byte_identical`: `ri/system_processes.rs`, `p1-footprint` (C) | The byte names and the fixed channels of the system processes equal HEAD. |
| 16 | No schema shift | `reified_ordinary_regression_r7_term_prost_and_bincode_bytes` (`reified_ordinary_regression.rs:1959`), `p1-regression-ordinary` (T)<br>`ordinary_source_normalization_unchanged` (`reified_source_normalization.rs:284`), `p1-regression-source` (T)<br>`empty_state_hash_should_be_the_same_as_hard_coded_cached_value` (`casper/tests/util/rholang/runtime_spec.rs:18`), `p1-regression-casper-fixture` (T)<br>`state_hash_after_fixed_rholang_term_execution_should_be_hash_fixed_without_hard_fork` (`casper/tests/util/rholang/runtime_spec.rs:43`), `p1-regression-casper-fixture` (T)<br>Footprint `byte_identical`: `*.proto`, `comm/src/main/protobuf/**`, `comm/src/scalapb/**`, `models/build.rs`, `models/src/rust/serde_helpers.rs`, `casper/tests/util/rholang/runtime_spec.rs`, `casper/src/rust/util/rholang/runtime_manager.rs`, key `no_new_files`: `models/src/main/protobuf/**`, `comm/src/main/protobuf/**`, `p1-footprint` (C)<br>Scheduled from p2 (owner P2): `protobuf_schema_unchanged_vs_head`, `ordinary_prost_unchanged`, and `ordinary_bincode_grows_by_the_formula` in `models/tests/reified_encoding.rs`, step `encoding` | Twenty ordinary terms and every repository source keep their bytes, every protobuf file equals HEAD, and both HEAD constants hold. |
| 17 | `ISpace` implementors | `reified_space_txn_host_bounds_hold_for_par_hosts` (`reified_space_txn_host_bounds.rs:39`), `p1-regression-host-bounds` (T)<br>Production scan: `suffix_key`, `p1-production-scan` (C)<br>Footprint `byte_identical`: `rs/rspace_interface.rs`, `rs/replay_rspace_interface.rs`, `rs/tuplespace_interface.rs`, `rs/rspace/ispace_impl.rs`, `p1-footprint` (C)<br>Footprint `approved_edits`: `rs/replay_rspace.rs`, `rs/reporting_rspace.rs`, `p1-footprint` (C) | The `rspace++` implementors compile and serve as `Par` hosts, and the traits equal HEAD. |
| 18 | No synthesized multi-channel join | Footprint `byte_identical` until p1: `ri/reduce.rs`, key `no_new_files`: `rholang/src/**`, `p1-footprint` (C)<br>Scheduled from p4 (owner P4): `reified_handle_cross_block_merge_no_conflict` and its control `reified_handle_cross_block_merge_join_handle_conflicts` in `rholang/tests/reified_merge.rs`, step `reified-merge` | P1 adds no file under `rholang/src` and leaves `reduce.rs` unchanged, so no synthesized machinery exists. |
| 19 | Namespaced channels never mergeable | Footprint `byte_identical` until p1: `ri/reduce.rs`, key `no_new_files`: `rholang/src/**`, `p1-footprint` (C)<br>Scheduled from p4 (owner P4): `reified_namespaced_channels_never_mergeable` in `rholang/tests/reified_queue.rs`, step `reified-queue` | P1 has no routing, and the detection of mergeable channels still matches only tagged tuples. |
| 20 | Volatile sweep scope | `prop_sweep_volatile_exact_and_root_neutral` (`reified_space_store_handle_props.rs:2009`), `p1-regression-substrate-props` (T)<br>`space_store_handle_sweep_in_open_transaction_fails_closed` (`reified_space_store_handle.rs:2753`), `p1-regression-substrate-integration` (T)<br>Footprint `byte_identical` until p1: `ri/reduce.rs`, `p1-footprint` (C)<br>Scheduled from p7 (owner P7): `reified_volatile_sweep_skips_ordinary_channels` in `rholang/tests/reified_volatile_sweep.rs`, step `reified-volatile-sweep` | The sweep removes exactly the listed volatile channels, and no production code calls it in P1. |
| 21 | Protected runtime files | Footprint `byte_identical`: `ri/contract_call.rs`, `ri/dispatch.rs`, `rs/rspace/ispace_impl.rs`, `ri/accounting/**`, key `no_new_files`: `ri/accounting/**`, `p1-footprint` (C) | The four protected paths equal HEAD byte for byte. |
| 22 | Parser conservative extension | `ordinary_source_normalization_unchanged` (`reified_source_normalization.rs:284`), `p1-regression-source` (T)<br>`ordinary_float_forms_unchanged` (`reified_source_normalization.rs:517`), `p1-regression-source` (T)<br>`reified_ordinary_regression_r7_term_prost_and_bincode_bytes` (`reified_ordinary_regression.rs:1959`), `p1-regression-ordinary` (T)<br>Footprint `approved_edits`: `ri/compiler/**`, `p1-footprint` (C) | Every source and every float form that HEAD accepts keeps its bytes. |

Changed by [decision 90](decision-register.md#decision-90): the base `702496775` deleted `ri/deterministic_reduction.rs` (DR-132, base commit `97d020154`).
So items 14 and 17 no longer check that file, and item 14 checks only the prost encoding of channel keys.

*Table 18. The 10 steps of the recipe `rrs-p1-regression` and their exact counts.*

| Step | Command arguments | Tests |
|---|---|---|
| `p1-regression-ordinary` | `-p rholang --test reified_ordinary_regression` | 13 |
| `p1-regression-source` | `-p rholang --test reified_source_normalization` | 2 |
| `p1-regression-casper-fixture` | `-p casper --test mod -- util::rholang::runtime_spec::` | 2 |
| `p1-regression-head-storage` | `-p rspace_plus_plus --test storage_actions_test` | 41 |
| `p1-regression-head-replay` | `-p rspace_plus_plus --test replay_rspace_tests` | 29 |
| `p1-regression-head-observer` | `-p rspace_plus_plus --test comm_observer_tests` | 27 |
| `p1-regression-legacy-golden` | `-p rspace_plus_plus --test legacy_golden_corpus` | 4 |
| `p1-regression-substrate-props` | `-p rspace_plus_plus --test reified_space_store_handle_props` | 24 |
| `p1-regression-substrate-integration` | `-p rspace_plus_plus --test reified_space_store_handle` | 82 |
| `p1-regression-host-bounds` | `-p rholang --test reified_space_txn_host_bounds` | 1 |

The HEAD suites `storage_actions_test`, `replay_rspace_tests`, and `comm_observer_tests` hold the six HEAD peek tests of [decision 19](decision-register.md#decision-19).
The casper module `runtime_spec` holds the two HEAD empty-state hash tests, whose constants must not change.
The recipes `rrs-p1-head-rspace` and `rrs-p1-rholang-matcher` run the other HEAD suites of the realignment leaves.
They are the HEAD history tests (`--test mod -- history::`, 24 tests, and `--lib -- rspace::history::`, 39 tests) and the 52 HEAD matcher tests of `rholang/tests/matcher/match_test.rs` (`--test mod -- matcher::match_test::`).

### 8.2 Corpora and provenance

A [regression corpus](glossary.md#regression-corpus) holds the expected outputs of a capture run.
A capture run writes into a capture directory, and the captures of ordinary execution and of float forms require that directory under `target/` (`reified_ordinary_regression.rs:339-361`, `reified_source_normalization.rs:385-439`).
A separate merge or copy then puts the result into `test-vectors/`, so a normal test run never writes to the source tree.

*Table 19. The corpora of P1, with their provenance and capture commands.*

| Corpus | Content | Provenance | Capture command |
|---|---|---|---|
| `test-vectors/ordinary-execution-v2.json` | The sections `r1_comm_produce_sort` to `r9_play_replay_equality` and `deterministic_candidates`. | Captured from the merge of `702496775` with decision 112. `models/tests/reified_encoding.rs` keeps reading `ordinary-execution-v1.json` for the prost role. Toolchain: `rustc 1.95.0-nightly (6efa357bf 2026-02-08)`. | The corpus records `R1 ten runs, release binary, RUST_TEST_THREADS=4`. Each run of `reified_ordinary_regression` sets `RRS_CAPTURE_ORDINARY_OUT` under `target`. Then `python3 scripts/verify-reified/merge-ordinary-capture.py --capture-dir <fragments> --output test-vectors/ordinary-execution-v2.json --capture-command '<the command>' --revision 'merge of 702496775 with decision 112' --code-identical-to '<the text of the corpus>'` joins the fragments `r1` to `r9` and `dc`. Its option `--check` compares the result with the corpus. |
| `test-vectors/ordinary-source-normalization-v2.json` | One entry for each of 209 `.rho` and `.rhox` files: 139 `ok`, 68 `error`, and 2 `panic`. | Captured from the merge of `702496775` with decision 112. The corpus holds the 209 keys of v1. The placeholder `resourcePolicyGetter` takes the value of the default genesis, the empty text. Rule: each `ok` entry normalizes to identical prost and stable hashes. | `RRS_CAPTURE_SOURCES_OUT=<absolute directory under target> RRS_CAPTURE_REVISION='merge of 702496775 with decision 112' cargo test --offline -p rholang --test reified_source_normalization -- --exact ordinary_source_normalization_unchanged`. Then `jq` keeps the 209 keys of v1. The corpus records no command, and this one comes from the capture code (`reified_source_normalization.rs:176-223`, `reified_source_normalization.rs:284-290`). |
| `test-vectors/ordinary-float-forms-v2.json` | 15 float forms: 13 `ok`, and 2 `error` (`sync_dot` and `sync_dot_new`). | Captured from the merge of `702496775` with decision 112, with the parser revision `6548aec3a5736f35055e546a5ae92e6a4c3a8f39`, a path dependency through a `[patch]`. Rule: an accepted form keeps its hashes, and a rejected form can become accepted. | The corpus records `R1 binary of decision 112 (step5-build-3)`. The capture sets `RRS_CAPTURE_FLOATS_OUT`, `RRS_CAPTURE_REVISION` and `RRS_CAPTURE_COMMAND`, and it runs the test `ordinary_float_forms_unchanged`. For a path dependency, `capture_parser_source` also needs `RRS_CAPTURE_PARSER_SOURCE` and `RRS_CAPTURE_PARSER_REVISION`. |
| `test-vectors/legacy-golden-corpus-v1.json` | Channel hashes, event identities and bytes, the protobuf bytes of `Par`, and state roots. | Captured from three revisions: the legacy branch `rust/dev` at `95be4feb`, the legacy Reified branch at `ff479042`, and the current code at `e748426`. The file is byte-identical to its backup copy. | The corpus records seven commands of the earlier campaign, for example `python3 scripts/capture-legacy-golden-corpus.py`. Those capture scripts exist only in the backup, so the corpus is frozen evidence that this repository cannot capture again. |
| `test-vectors/head-file-digests-4d67b5ccc.json` | The SHA-256 digest of each of the 4,470 files that `4d67b5ccc` tracks (`roots: ["."]`). | Pinned on the host from the git objects of the base revision, on 2026-10-05. The file `test-vectors/head-file-digests-6f7a80da3.json` keeps the 4,300 digests of the base before the merge, which the milestone policies `p1`, `p1-realign` and `p2` used. | `python3 scripts/verify-reified/check-footprint.py --pin`. It needs git and the objects of the base revision, so it runs only on the host. |

### 8.3 The ordinary play/replay property

The property `prop_ordinary_play_replay_equal` (`reified_ordinary_regression.rs:3309-3321`) generates ordinary Rholang programs of one or two deploys.
It plays each program and replays it under the replay rules of Casper, and it requires that replay accepts what play did.
It is the property of the checklist entry O1, and its witness tests are R9 and the negative control of section [8.4](#84-negative-controls-of-the-regression-suite).

#### 8.3.1 Protocols D and B

The function `play_replay_equal` (`reified_ordinary_regression.rs:3299-3307`) runs two protocols on fresh runtimes, and both must pass:

- **Protocol D** (`reified_ordinary_regression.rs:3153-3218`). Play creates a checkpoint after each deploy. Replay resets to the start root once. For each deploy, replay rigs the log of the deploy, evaluates it, passes `check_replay_data`, and creates a checkpoint. Then it discards its event log, as Casper does after each deploy.
- **Protocol B** (`reified_ordinary_regression.rs:3224-3296`), the block protocol of Casper. Play takes the event log after each deploy (`casper/src/rust/rholang/runtime.rs:609`) and creates one checkpoint for the block. Replay resets once, rigs and evaluates each deploy, and discards its event log after each deploy (`casper/src/rust/rholang/replay_runtime.rs:162-163`, `casper/src/rust/rholang/replay_runtime.rs:536`). Then it creates one checkpoint for the block.

The pseudocode below gives both protocols in the order of the code.

```text
play_replay_equal(sources, label, mutation):
    protocol D:
        play, replay := fresh runtimes;  start := play.root
        for each deploy i:  play i with phlo 10,000,000;  require no error
                            (root_i, log_i) := play.create_checkpoint;  cost_i := play cost
        replay.reset(start)
        for each deploy i:  replay.rig(log_i);  replay i (the mutation changes the seed or the source)
                            require replay errors = play errors;  require check_replay_data passes
                            require replay.create_checkpoint.root = root_i;  replay.take_event_log
                            require replay cost = cost_i
    protocol B:
        play, replay := fresh runtimes;  start := play.root
        for each deploy i:  play i;  require no error;  log_i := play.take_event_log;  cost_i := play cost
        block := play.create_checkpoint;  require block.log is empty
        replay.reset(start)
        for each deploy i:  replay.rig(log_i);  replay i;  require replay errors = play errors
                            replay.take_event_log;  require check_replay_data passes;  require replay cost = cost_i
        require replay.create_checkpoint.root = block.root
```

#### 8.3.2 Finding: the replay checkpoint keeps the produce counter

The property found a latent asymmetry of HEAD that Casper never reaches.
The tracker records it as the finding `rrs-finding-head-replay-checkpoint-produce-counter`.
The campaign records it and does not change HEAD ([decision 12](decision-register.md#decision-12)).

- `RSpace::create_checkpoint` takes the event log and resets the [produce counter](glossary.md#produce-counter) (`rspace++/src/rspace/rspace/ispace_impl.rs:75-76`).
- `ReplayRSpace::create_checkpoint` checks the replay data, writes the history, and makes a new hot store, but it keeps the event log and the produce counter (`rspace++/src/rspace/replay_rspace.rs:172-187`).
- `ReplayRSpace::take_event_log` clears both (`rspace++/src/rspace/replay_rspace.rs:328-332`), and so does `ReplayRSpace::reset` (`rspace++/src/rspace/replay_rspace.rs:189-194`).

The first run of the property used protocol D without the discard of the replay event log.
In that run, deploy 0 stored the datum `@"rrs-prop-c01"!(0)`, and deploy 1 received it.
After its checkpoint, play counts the produce again from zero, but replay keeps the count of deploy 0.
So the [times-repeated](glossary.md#times-repeated) value of the COMM in replay differs from the recorded value, and replay does not pair the recorded COMM.
`check_replay_data` then failed with `UnusedCommEvent` in deploy 1 (`target/verification/reified-rspaces/p1-closeout/rt/ro-property-1.log`).

Casper never checkpoints a replay between two deploys without a discard of the event log.
So protocol D now discards it, as the comment at `reified_ordinary_regression.rs:3201` records.

#### 8.3.3 Generator bounds

*Table 20. The bounds of the generator of ordinary programs.*

| Bound | Value | Code |
|---|---|---|
| Deploys for each case | 1 or 2 | `ordinary_case` |
| Top-level terms for each deploy | 1 to 4, and the seed pair in deploy 0 | `ordinary_case`, `resolve_case` |
| Public channels | 3 levels (0, 1, 2), 2 channels on each level, `@"rrs-prop-c{l}{i}"` | `PUBLIC_LEVELS`, `PUBLIC_PER_LEVEL` |
| Sink channels | 2 channels on level 3, `@"rrs-prop-out{i}"`, never received | `SINK_COUNT`, `SINK_LEVEL` |
| Fresh channels | The name of the innermost `new`, on the level of its context | `gen_new`, `chan_level` |
| Join width | 1 to 3 distinct channels | `MAX_JOIN_WIDTH` |
| Aliased join | 2 binds on one public channel, at the top level only, weight 1 against 8 | `gen_aliased`, `gen_top_term` |
| Arity of sends and binds | 1 (weight 4) or 2 (weight 1) | `gen_arity` |
| Terms in a body, terms in a `new` | 1 or 2 | `gen_body`, `gen_new` |
| Nesting depth | At most 3, and a body on level 3 holds sink sends only | `MAX_DEPTH`, `gen_body` |
| Phlo for each deploy | 10,000,000, in play and in replay | `PROPERTY_PHLO` |

The generator excludes repeated channels in the source text, which HEAD rejects at normalization, and mixed arrows in one join.
It also excludes `contract`, `match`, `if`, guards, signed binds, URNs, and arithmetic on variables.
Each exclusion keeps every case free of errors and keeps the termination proof simple.

#### 8.3.4 Rules S1 to S3

The generator and the renderer enforce three rules by construction:

- **S1 (strata).** A receive body uses only channels whose level is above the highest level of the channels of the receive. The generator draws the body with `gen_body(top + 1, depth + 1)` (`reified_ordinary_regression.rs:2536-2557`).
- **S2 (no persistent pair).** No channel carries both `!!` and `<=` in one case, across deploys too. The renderer collects each channel that carries a persistent receive, and it prints `!!` only on other channels (`reified_ordinary_regression.rs:2894-2944`).
- **S3 (static channels).** A received variable never appears in channel position. The only exception is the aliased join, whose two variables carry one fixed public channel name. The resolver maps each channel to a static channel or to a `new` binder (`reified_ordinary_regression.rs:2858-2890`).

#### 8.3.5 Termination: Lemmas A and B

The proof below shows that every generated case terminates, so the property never depends on the phlo ceiling.
It uses these definitions:

- A **linear item** is a non-persistent datum or a non-persistent continuation, stored or in flight. A send with `!` makes a linear datum, and a receive with `<-` or `<<-` makes a linear continuation.
- The **level** of a public channel `@"rrs-prop-c{l}{i}"` is $`l`$. A sink has level 3, and a fresh name has the level of its context. The private channel `@"rrs-prop-alias{n}"` of an aliased join has level $`-1`$.
- The level of a continuation is the highest level of its channels, and the level of a COMM is the level of its continuation.

**Lemma B.** The body of a continuation of level $`m`$ issues operations only on channels of level greater than $`m`$.

*Proof.* Let a receive bind channels of the levels $`\ell_1, \dots, \ell_w`$, and let $`\mathit{top} = \max_j \ell_j`$.
The generator draws its body with `gen_body(top + 1, depth + 1)`.

`gen_body(lo, d)` draws only sink sends when $`\mathit{lo} \ge 3`$ or $`d \ge 3`$, and the sinks have level $`3 > \mathit{top}`$.
Otherwise it draws terms of `gen_term(lo, d, false)`.
These terms use public channels of the levels $`\mathit{lo}`$ to 2, the sinks, and the names of their own `new` terms.
Such a name has the level $`\mathit{lo}`$ of its context, and the parameter `false` keeps every enclosing fresh name out of the body.

By induction on the depth of the term, every channel of the body has a level of at least $`\mathit{lo} = \mathit{top} + 1`$.
By S3, no received variable of the body becomes a channel, so no other channel can occur.
The two special receives satisfy the lemma too.
The alias receive has level $`-1`$, and its body is the inner join on a public channel of level $`\ell \ge 0`$.
The inner join has the body `gen_body(level + 1, 1)`, with levels above $`\ell`$, and the seed receive on level 0 has a sink send as its body. ∎

**Lemma A.** Every COMM removes at least one linear item, and no re-produce or re-consume restores that item.

*Proof.* Let $`k`$ be the continuation of the COMM. There are two cases.

- *Case 1: $`k`$ is non-persistent* (`<-` or `<<-`). Then $`k`$ is a linear item. When $`k`$ is stored, the produce that fires it removes it, in play (`rspace++/src/rspace/rspace/ops_produce.rs:330-332`) and in replay (`rspace++/src/rspace/replay_rspace.rs:1311-1317`). When $`k`$ is the arriving consume, the host fires it and does not store it, in play (`rspace++/src/rspace/rspace/ops_consume.rs:150-181`) and in replay (`rspace++/src/rspace/replay_rspace.rs:945-948`).

  The reducer consumes again only for a persistent continuation (`rholang/src/rust/interpreter/reduce.rs:1458-1527`). Its re-produce paths issue only sends (`rholang/src/rust/interpreter/reduce.rs:1295-1381` and `rholang/src/rust/interpreter/reduce.rs:1629-1632`). So no step restores $`k`$.
- *Case 2: $`k`$ is persistent* (`<=`). By S2, no channel of $`k`$ carries `!!`, so each matched datum is non-persistent, which makes it a linear item. The host removes each non-persistent matched datum. On the produce side, `remove_matched_datum_and_join` removes the stored data (`rspace++/src/rspace/rspace/ops_produce.rs:562-586`, and `rspace++/src/rspace/replay_rspace.rs:1704-1724` in replay), and the arriving datum is never stored (`rspace++/src/rspace/rspace/ops_produce.rs:237-335`). On the consume side, `store_persistent_data` removes them (`rspace++/src/rspace/rspace/ops_consume.rs:308-324`, and `rspace++/src/rspace/replay_rspace.rs:1592-1602` in replay).

  The persistent re-produce (`rholang/src/rust/interpreter/reduce.rs:1295-1381`) needs a persistent arriving send, which S2 excludes. The peek re-produce (`rholang/src/rust/interpreter/reduce.rs:1629-1632`) needs a peek continuation, and $`k`$ has the single arrow `<=`. So nothing restores the matched data.

A join has at least one channel, so in both cases the COMM removes at least one linear item that nothing restores. ∎

**Theorem (termination).** Each deploy of a generated case performs finitely many COMMs, so its evaluation ends.

*Proof.* Let $`C_m`$ be the set of COMMs of level $`m`$, for $`m \in \{-1, 0, 1, 2\}`$.
No receive binds a sink, so no COMM has level 3.
We show by induction on $`m`$ that $`C_{-1}, \dots, C_m`$ are finite.
Assume that every $`C_{m'}`$ with $`m' < m`$ is finite, which holds trivially for $`m = -1`$.

1. $`K_m`$ is the set of continuations of level $`m`$ that are not re-consumes. By Lemma B, each of them comes from a static term or from the body of a COMM of a level below $`m`$. The static terms are finite, each body is finite, and the COMMs below $`m`$ are finite, so $`K_m`$ is finite.
2. The reducer consumes again only for a persistent continuation, so each non-persistent continuation of level $`m`$ is in $`K_m`$. By Case 1 of Lemma A, it fires at most once. So at most $`|K_m|`$ COMMs of $`C_m`$ fire a non-persistent continuation.
3. $`D_m`$ is the number of non-persistent data, stored or in flight, on the channels of the levels up to $`m`$. By Lemma B, only static terms and bodies of COMMs below $`m`$ increase $`D_m`$ with new sends, and their number is finite. A peek re-produce sends again exactly the non-persistent data that its own COMM removed, so a peek COMM never increases $`D_m`$. By Case 2 of Lemma A, each COMM of $`C_m`$ with a persistent continuation decreases $`D_m`$ by at least one, and $`D_m \ge 0`$. So these COMMs are at most the initial value of $`D_m`$ plus the finite number of new sends.

Steps 2 and 3 make $`C_m`$ finite, which completes the induction.
Each COMM runs one finite body and issues at most four re-produces or re-consumes, and an operation that does not fire stores one item.
So each deploy performs finitely many operations. ∎

The regression design estimates the extreme case of these bounds at about 800 COMMs and 2,000 terms, which costs about 2.6 million phlo.
The estimate uses the costs of R6: 697 phlo for a send and 4,421 phlo for a join program.
A typical case costs 5,000 to 50,000 phlo.

#### 8.3.6 Phlo ceiling and configuration

Each deploy gets `PROPERTY_PHLO` = 10,000,000 phlo, in play and in replay, which is about four times the extreme case.
The same limit applies to both, so it never changes the result of the property.
If a defect of the generator makes a program loop, the deploy ends after about 7,000 COMMs with `OutOfPhlogistonsError`.
The vector `out_of_phlo` of R6 shows that HEAD reports this error deterministically, and the conjunct on errors then fails.
R9 uses `EVALUATION_PHLO` = 100,000,000, so a loop under that limit would take minutes.

The configuration is `property_config` (`reified_ordinary_regression.rs:2355-2362`): 64 cases, the fixed seed `0x0E0_5EED_2026_1004`, and no failure persistence.
Each case builds its own multi-thread runtime with 2 workers, as R9 does.
The file `.cargo/config.toml` sets `RUST_MIN_STACK` to 8 MiB for the test threads.
In a debug build on the host, the property took 8.7 s, and the whole target of 13 tests took 10.6 s.

#### 8.3.7 The four conjuncts

For each deploy, in both protocols, the property requires four conjuncts:

1. Play reports no error, and replay reports the same errors as play.
2. `check_replay_data` passes, so replay used every recorded COMM.
3. The replay root equals the play root: after each deploy in protocol D, and for the block in protocol B.
4. The replay cost equals the play cost.

The property also requires that each case fires at least one COMM, so no case passes without content.
The seed pair of deploy 0 guarantees this COMM.

### 8.4 Negative controls of the regression suite

- **The named control.** `ordinary_play_replay_negative_control_detects_mutants` (`reified_ordinary_regression.rs:3324`) replays the programs of R9 and R8 as two deploys. The unmutated replay must pass, which shows that each failure below comes from its mutation alone. The mutants `ReplaySeed` (another seed in replay) and `ExtraSend` (one more send in replay) must fail. In the last run, each mutant failed `check_replay_data` in deploy 0 of protocol D with `UnusedCommEvent` and 16 leftover entries (`target/verification/reified-rspaces/p1-closeout/rt/negative-control-protocols-nocapture.log`).
- **The property mutant.** A one-off run set `ReplaySeed` in the property itself. The property failed on its first case and shrank it to the one-deploy program `@"rrs-prop-c00"!(0) | for (@x0 <- @"rrs-prop-c00") { @"rrs-prop-out0"!(x0) } | @"rrs-prop-c00"!(0)`. Its replay failed in protocol D with `UnusedCommEvent` (`target/verification/reified-rspaces/p1-closeout/regression-mutant-replay-seed.log`).
- **The cost mutant.** A one-off run changed a cost constant in a scratch copy of the worktree (`target/verification/reified-rspaces/p1-capture/mutant-65-r6.log`). R6 then failed on seven host-work vectors, for example `VerificationBytes` of the join program, 9,623,240 for the expected 9,623,236. The plan names this kind of drift, a constant changed from 65 to 66, as a reason for R6.
- **The checker unit tests.** The module `test_checkers` holds the negative controls of the regression checkers. They test the consensus-checklist checker (20 tests), the production scan (7), and the footprint checker (14). They also test the completeness checker (11) and the ORD phase of the invariant map (8).

### 8.5 Milestone rule of the checklist checker

The checker runs with `--milestone pN`, where the milestones are `p1` to `p12`, in this order.
A check is active from its milestone `from` to its milestone `until`.
A check without `from` is active from `p1`, and a check without `until` stays active to `p12`.
The value `@milestone` in a policy or a scope names the milestone of the run.
The checker prints `SCHEDULED` for a check before `from` and `RETIRED` for a check after `until`, and it does not look for their tests.
Each item needs at least one active check, or the checker prints `FAIL: item N has no active check at <milestone>`.

*Table 21. The scheduled checks and their owners.*

| Item | Check | Active from | Owner |
|---|---|---|---|
| 16 | `protobuf_schema_unchanged_vs_head`, `ordinary_prost_unchanged`, `ordinary_bincode_grows_by_the_formula` | p2 | P2 |
| 18 | `reified_handle_cross_block_merge_no_conflict`, `reified_handle_cross_block_merge_join_handle_conflicts` | p4 | P4 |
| 19 | `reified_namespaced_channels_never_mergeable` | p4 | P4 |
| 20 | `reified_volatile_sweep_skips_ordinary_channels` | p7 | P7 |

The footprint checks of items 18, 19, and 20 are active until `p1` only.
At `p2`, items 18 and 19 therefore have no active check, and the run fails by design (`FAIL: item 18 has no active check at p2`).
**P2 must add active checks for items 18 and 19.**
The run at `p2` also fails until P2 adds its footprint policy `p2` and its completeness phase `p2`.

### 8.6 Grep gates

The production scan is the grep gate of the plan: `python3 scripts/verify-reified/check-complete.py --production-scan`.
It reads the roots `casper/src`, `comm/src`, `models/build.rs`, `models/src`, `node/src`, `rho-pure-eval/src`, `rholang/src`, and `rspace++/src`.
In a directory root, it reads each file with the suffix `.rs` or `.proto`, and it always reads a file root.
A line with a listed token, or a missing root, is a finding, and the last run printed `complete production scan: 783 files, 0 findings`.

The list `base_text` of the section pins a line of the base by its file, its token, and its whole text.
Each pin accepts one such line, and a pin that accepts no line is a finding.
The one pin accepts the doc comment of `rspace++/src/rspace/serializers/cold_store_decode.rs` that names `ParBag`.
The base commit `2538d1f82` (DR-131 P2a) added that comment, and the campaign footprint keeps the file equal to the base.

*Table 22. The 24 tokens of the production scan and their reasons.*

| Token | Reason |
|---|---|
| `datum_index_key` | Item 3: no arity index. |
| `pattern_index_prefix` | Item 3: no arity index. |
| `select_indexed_candidates` | Item 3: no indexed selection of candidates. |
| `search_data_candidates` | Item 3: no backtracking search. |
| `changed_history_keys` | Item 4: no production trie diff for event coverage. |
| `changed_leaf_keys` | Item 4: no production trie diff for event coverage. |
| `checkpoint_unpublished` | Item 13: the checkpoint publication is unchanged. |
| `decode_checked` | Items 5 and 13: the decoding of the history trie is unchanged. |
| `UnsupportedPriorityMetadata` | Item 8 and I-5: no event message gets a priority field. |
| `write_exclusive` | Item 8 and M-1. |
| `writeExclusive` | Item 8 and M-1. |
| `query_specs` | Item 5 and M-2: host structs get no query field. |
| `querySpecs` | Item 8 and I-5: no event message gets a query field. |
| `TypedQuerySpec` | Item 17 and I-1: the host gets no typed query. |
| `consume_with_query_specs` | Item 17 and I-1: `ISpace` gets no query consume. |
| `suffix_key` | Item 17 and I-1. |
| `SpacePathKey` | Decision 7: Reified channels use the namespace tag `0xE0`, not a path key. |
| `space_channel_codec` | Decision 7: no path-key channel codec. |
| `par_wire_` | Decision 1: stack-safe `Par` codecs belong to the Bag campaign. |
| `ParBag` | Decision 1: `ParBag` belongs to the Bag campaign. |
| `BagReservation` | Decision 1: the Bag work belongs to the Bag campaign. |
| `use_blocks` | Item 16 and decision 18: no K15 protobuf field. |
| `e_free_body` | Item 16 and decision 18: no K15 protobuf field. |
| `event_coverage` | Item 4: no production EventCoverage. |

*Changed by [decision 112](decision-register.md#decision-112): the Reified syntax now uses the protobuf fields `use_blocks` and `e_free_body`. So the production scan of `complete-policies.json` drops their two tokens and holds 22.*

**The `0xF3` rule.** The key `forbidden_anywhere` of `complete-policies.json` lists `0xF3` and `0xf3`, because the Reified [namespace tag](glossary.md#namespace-tag) is `0xE0` ([decision 7](decision-register.md#decision-7)).
`check-complete.py --phase p1` applies these tokens to the three P1 sources, and it printed `complete phase p1: 91803 checks, 0 findings`.
The production scan does not list `0xF3`, because the MeTTaIL tag band `0xF0` to `0xF9` enters production code with the F1r3lang merge in P12.

### 8.7 Formal model and formal verification

The categories "formally modeled" and "formal verification passes" do not apply to the leaf `rrs-tests-verification-consensus-regression`.
The leaf adds tests, corpora, and checkers, and no behavior that a model could state.
Its claims are about HEAD code that P1 does not change.
The footprint pins that code, and the regression tests compare its outputs with the corpora.

### 8.8 The merge of feature/cost-accounted-rho

On 2026-10-05 the campaign merged `feature/cost-accounted-rho` at `4d67b5ccc` into `feature/reified-rspaces` (user: "yes, merge it carefully").
The merge base is `e748426`.
Since the merge, HEAD names the node code at `4d67b5ccc`, and every baseline of this section compares the campaign tree with that code.

*Table 19a. The baselines that moved to `4d67b5ccc`.*

| Baseline | Before the merge | After the merge | Evidence |
|---|---|---|---|
| Footprint digests | `test-vectors/head-file-digests-6f7a80da3.json` (4,300 files) | `test-vectors/head-file-digests-4d67b5ccc.json` (4,470 files) | `check-footprint.py --policy p4` and `--policy campaign` report 0 violations. So every file outside the approved Reified edits equals `4d67b5ccc`. |
| Protobuf schema | `test-vectors/protobuf-schema-head-6f7a80da3.json` | `test-vectors/protobuf-schema-head-4d67b5ccc.json` | The 18 pinned files equal `4d67b5ccc`. The branch changed `CasperMessage.proto` and `RhoTypes.proto` (`g_float32 = 39`), and the campaign changed none. |
| Ordinary execution | Captured in the campaign tree at `11c39d77d` | Captured in a clean export of `4d67b5ccc` | Sections R1, R2, R4, R5, R7, R8 and R9 are byte-identical to the earlier capture. Section DC, section R3 and section R6 changed, as Table 19b gives. |
| Source normalization | Captured at `6f7a80da3` | Captured in a clean export of `4d67b5ccc` | The same 192 files: 127 `ok`, 63 `error`, and 2 `panic`. Three contracts changed on the branch. |
| Float forms | Captured at `11c39d77d` | Captured in a clean export of `4d67b5ccc` | Only the form `suffixed` (`1.5f32`) changed its hashes, because the branch normalizes it to `g_float32`. |

**The capture method.** The command `git archive 4d67b5ccc` exports the tree into `target/scratch/base-4d67b5ccc`, which is not a worktree.
The two harness files `reified_ordinary_regression.rs` and `reified_source_normalization.rs` are copied into the export, and the capture runs there with `cargo test --offline`.
The export holds no Reified code and no parser `[patch]`, so each capture records the behavior of the branch alone.

The campaign tree then runs the same harness in verify mode, and it reproduces every corpus.
All 13 regression tests and both normalization tests pass.
A capture in the campaign tree itself would compare the hooks with their own output, so it would prove less.

*Table 19b. The changed sections of the ordinary-execution corpus, and their causes on the branch.*

| Section | Cause | Change of the harness |
|---|---|---|
| DC, deterministic candidates | DR-75: the host orders candidates by the hash of their source produce or consume, and it compares digests only between equal source hashes (`rspace++/src/rspace/candidate_order.rs`). | The oracle `canonical_rank` replaces `bincode_rank`. It sorts by (source hash, digest, index). |
| R3, greedy join | The same order. The data `[1, 5]` and `[1, 6]` no longer make the greedy matcher fail. | The witness data are now `[1, 1]` and `[1, 6]`. A search at `4d67b5ccc` gave `[1, 1]` and `[1, 2]` as witnesses, and seven other values as non-witnesses. |
| R6, cost vectors | DR-88 to DR-92 change the host-work reservations of native execution. Native funded execution now refuses the external call of the program `system_process`. | None. The legacy phlo of every program is unchanged. |

**The v2 corpora.** [Decision 112](decision-register.md#decision-112) captures new corpora, and the comparison with v1 found only these classes of change.

- **Order.** `canonical_rank` sorts the deterministic candidates by source hash, and `COMM::new` sorts the produces by channel hash in section r5.
- **X-1.** The aliased join `r3_greedy_join_first_match.control` permutes its data order, assignment and matrix, and `comm_count` stays 1.
- **Field.** Every changed row of the syntax corpus and of the source capture holds a Reified form.
- **M-7.** The id of a data channel or a collection counter holds the canonical bincode of the inner channel. Each `Par` of the inner channel adds 8 bytes to the id, and the channel bytes pay for them at the byte rate.

The masked comparison passes the key `source` only when its value is a string.

**The template value of the source corpus.** At `4d67b5ccc`, `TokenMetadata.rhox` has the placeholder `$$resourcePolicyGetter$$`.
The harness gave every unknown placeholder the value `0`, so the text `0rs!(` did not parse.
The harness now gives it the empty value, which is the value of the default genesis without a resource policy (`standard_deploys.rs`, `token_metadata_with_policy`).

**The citations.** A host file that the branch changed moves the line numbers of the citations into it.
A script maps each cited range from the pre-merge commit `294c95632` to the merged tree with the offsets of `git diff -U0`.
It moved 263 ranges and 54 continuation ranges of formal comments.
It reported 25 ranges whose cited lines changed, and each of those was checked by hand against the claim of its citation.
The script excludes the design ledger, whose bytes are pinned, and the closure policies, which pin the output of another audit.

**The changes of models and tests.** Two of the 25 checks found a changed claim, and one found a defect of the merge:

1. DR-84 changed the split of the scheduler: child $`i`$ of a split at step $`s`$ then appended the one segment $`(s, i + 1)`$. `EventCorrelation.v` models this split in `sched_part`. The lemma `sched_part_nonzero` replaces the parity lemma in the proof of `sched_op_no_extension`, and H8 `sub_order_between` keeps its statement. The property `prop_sub_orders_contiguous_and_disjoint` generates paths of the new shape. Changed by [decision 90](decision-register.md#decision-90) (DR-132): H8 now states the result for the path form of the base scheduler before DR-132 ([design S5.7](design.md#s57-parent-tracking-fr-5)).
2. The dispatcher evaluated a fired body with `eval_continuation`, which detached the evaluation in a reduction. A dispatch then ended the participant that made it. The handle method `produce` sent its reply after its fires in that participant.
So a deploy that fired a waiter through a handle aborted the process. The merge made the reply the last branch of the outcome ([design N6](design.md#n6-scheduling)), and `prop_use_wrapper_restores_ctx` found the defect. Changed by [decision 90](decision-register.md#decision-90) (DR-132): racing evaluation has no participants, but the reply stays the last branch of the outcome, and `reducer_space_routing_then_runs_as_the_last_branch` covers it.
3. DR-75 changed the waiter order of the host, so the test helper `peek_tried_first` of `reified_space_store_handle.rs` now orders waiters by the hash of their source consume.
4. The root entry `inj_with_host_work` of the reducer did not begin an evaluation scope. The merge made it begin one, as `inj` and `inj_with_observation` did (FR-5').
   No production path reached it, because the interpreter entered the reducer through `inj_with_observation`.
   The test `reducer_space_routing_inj_with_host_work_begins_an_evaluation_scope` created a space and then sent to it twice through that entry.
   With the hook line commented out, the test failed in its first run with `ParentOrderReused` (`target/verification/reified-rspaces/merge-car/mutant-scope.log`).
   Changed by [decision 89](decision-register.md#decision-89): the base removed this root entry, and the test is gone.

**The results on the merged tree.** The gate run of 2026-10-05 passed all 46 steps (`target/verification/reified-rspaces/merge-car/gates/summary.txt`).
The library run of `rholang` printed `test result: ok. 2157 passed; 0 failed; 3 ignored`.
The Rocq gate printed `reified-rspaces proofs: PASS=45 FAIL=0 SKIP=0`, with 93 closed headlines and 66 negative checks (`target/verification/reified-rspaces/merge-car/proofs-2.log`).
The workspace build of all targets has no warnings.

## 9. Realignment closure checks

The realignment leaves get their evidence from two checks.

**The footprint policy `p1-realign`.** The digest file pins the full tree of the base revision: all 4,300 tracked files (`pinned_roots: ["."]`).
The policy extends `p1` and adds `unchanged: ["**"]`, so each pinned file must equal its digest, except the approved P1 edits.
Each file of the tree that the base revision does not pin must be in the exact list `allowed_new_files`, and each listed file must exist.
The file list comes from `git ls-files --cached --others --exclude-standard`, or from a walk of the tree when `.git` is absent, as in the pgmcp snapshot.
The list has 181 paths: the files that commit `11c39d77d` added and the files of the P1 close-out.

<details>
<summary>The 181 paths of <code>allowed_new_files</code></summary>

```text
docs/rspace/reified-rspaces/README.md
docs/rspace/reified-rspaces/decision-register.md
docs/rspace/reified-rspaces/design.md
docs/rspace/reified-rspaces/diagrams/01-substrate-components.puml
docs/rspace/reified-rspaces/diagrams/01-substrate-components.svg
docs/rspace/reified-rspaces/diagrams/02-namespace-bytes.puml
docs/rspace/reified-rspaces/diagrams/02-namespace-bytes.svg
docs/rspace/reified-rspaces/diagrams/06-space-txn-commit.puml
docs/rspace/reified-rspaces/diagrams/06-space-txn-commit.svg
docs/rspace/reified-rspaces/diagrams/06a-space-txn-lifecycle.puml
docs/rspace/reified-rspaces/diagrams/06a-space-txn-lifecycle.svg
docs/rspace/reified-rspaces/diagrams/07-checkpoint-replay-sweep.puml
docs/rspace/reified-rspaces/diagrams/07-checkpoint-replay-sweep.svg
docs/rspace/reified-rspaces/diagrams/13-verification-pipeline.puml
docs/rspace/reified-rspaces/diagrams/13-verification-pipeline.svg
docs/rspace/reified-rspaces/diagrams/concept-colors.iuml
docs/rspace/reified-rspaces/diagrams/fonts.lock
docs/rspace/reified-rspaces/diagrams/render.sh
docs/rspace/reified-rspaces/glossary.md
docs/rspace/reified-rspaces/verification.md
formal/reified-rspaces-invariant-map.json
formal/reified-rspaces-model-map.json
formal/rocq/reified_rspaces/Makefile
formal/rocq/reified_rspaces/_CoqProject
formal/rocq/reified_rspaces/theories/Encoding.v
formal/rocq/reified_rspaces/theories/EventCorrelation.v
formal/rocq/reified_rspaces/theories/VolatileSweep.v
formal/tlaplus/reified_rspaces/CheckpointReplay.tla
formal/tlaplus/reified_rspaces/DoublePairUnsafe.cfg
formal/tlaplus/reified_rspaces/DoublePairUnsafe_IndStep_Apalache.cfg
formal/tlaplus/reified_rspaces/JoinResidueUnsafe.cfg
formal/tlaplus/reified_rspaces/JoinResidueUnsafe_IndStep_Apalache.cfg
formal/tlaplus/reified_rspaces/MC_CheckpointReplay.cfg
formal/tlaplus/reified_rspaces/MC_CheckpointReplay_IndBase_Apalache.cfg
formal/tlaplus/reified_rspaces/MC_CheckpointReplay_IndStep_Apalache.cfg
formal/tlaplus/reified_rspaces/MC_CheckpointReplay_TwoBlock.cfg
formal/tlaplus/reified_rspaces/MC_TxnLockCoverage.cfg
formal/tlaplus/reified_rspaces/MC_TxnLockCoverage_IndBase_Apalache.cfg
formal/tlaplus/reified_rspaces/MC_TxnLockCoverage_IndStep_Apalache.cfg
formal/tlaplus/reified_rspaces/RootIgnoresVolatileUnsafe.cfg
formal/tlaplus/reified_rspaces/TxnLockCoverage.tla
formal/tlaplus/reified_rspaces/UncoveredChannelUnsafe.cfg
formal/tlaplus/reified_rspaces/UncoveredChannelUnsafe_IndStep_Apalache.cfg
formal/tlaplus/reified_rspaces/UnjoinedChannelUnsafe.cfg
formal/tlaplus/reified_rspaces/UnjoinedChannelUnsafe_IndStep_Apalache.cfg
formal/tlaplus/reified_rspaces/UuidUnsafe.cfg
rholang/tests/reified_ordinary_regression.rs
rholang/tests/reified_source_normalization.rs
rholang/tests/reified_space_store_handle_par.rs
rholang/tests/reified_space_txn_host_bounds.rs
rspace++/src/rspace/replay_rspace/space_replay.rs
rspace++/src/rspace/rspace/space_play.rs
rspace++/src/rspace/space_store_handle.rs
rspace++/tests/legacy_golden_corpus.rs
rspace++/tests/reified_space_store_handle.rs
rspace++/tests/reified_space_store_handle/support.rs
rspace++/tests/reified_space_store_handle_props.rs
scripts/check-reified-rspaces-proofs.sh
scripts/check-reified-rspaces-tla-invariants.sh
scripts/verify-reified/apalache-expect.sh
scripts/verify-reified/check-closure.py
scripts/verify-reified/check-complete.py
scripts/verify-reified/check-consensus-checklist.py
scripts/verify-reified/check-footprint.py
scripts/verify-reified/check-invariant-map.py
scripts/verify-reified/check-model-map.py
scripts/verify-reified/closure-policies.json
scripts/verify-reified/complete-policies.json
scripts/verify-reified/consensus-checklist.json
scripts/verify-reified/doc_lint.py
scripts/verify-reified/footprint-policies.json
scripts/verify-reified/merge-ordinary-capture.py
scripts/verify-reified/rocq-negative-controls.py
scripts/verify-reified/run-checker-tests.py
scripts/verify-reified/rust_citations.py
scripts/verify-reified/tests/fixtures/doc_lint/citation-doi/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/citation-doi/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/citation-key/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/citation-key/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/diagram-orphan/fail/diagrams/01-sample.puml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-orphan/fail/diagrams/01-sample.svg
scripts/verify-reified/tests/fixtures/doc_lint/diagram-orphan/fail/diagrams/02-unused.puml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-orphan/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/diagram-orphan/fail/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-orphan/pass/diagrams/01-sample.puml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-orphan/pass/diagrams/01-sample.svg
scripts/verify-reified/tests/fixtures/doc_lint/diagram-orphan/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/diagram-orphan/pass/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-palette/fail/diagrams/01-sample.puml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-palette/fail/diagrams/01-sample.svg
scripts/verify-reified/tests/fixtures/doc_lint/diagram-palette/fail/diagrams/02-uncolored.puml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-palette/fail/diagrams/02-uncolored.svg
scripts/verify-reified/tests/fixtures/doc_lint/diagram-palette/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/diagram-palette/fail/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-palette/pass/diagrams/01-sample.puml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-palette/pass/diagrams/01-sample.svg
scripts/verify-reified/tests/fixtures/doc_lint/diagram-palette/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/diagram-palette/pass/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-render/fail-latex/diagrams/01-sample.puml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-render/fail-latex/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/diagram-render/fail-latex/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-render/fail/diagrams/01-sample.puml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-render/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/diagram-render/fail/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-render/pass/diagrams/01-sample.puml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-render/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/diagram-render/pass/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-source/fail/diagrams/01-sample.svg
scripts/verify-reified/tests/fixtures/doc_lint/diagram-source/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/diagram-source/fail/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-source/pass/diagrams/01-sample.puml
scripts/verify-reified/tests/fixtures/doc_lint/diagram-source/pass/diagrams/01-sample.svg
scripts/verify-reified/tests/fixtures/doc_lint/diagram-source/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/diagram-source/pass/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/glossary-anchor/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/glossary-anchor/fail/glossary.md
scripts/verify-reified/tests/fixtures/doc_lint/glossary-anchor/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/glossary-anchor/pass/glossary.md
scripts/verify-reified/tests/fixtures/doc_lint/link/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/link/fail/target.md
scripts/verify-reified/tests/fixtures/doc_lint/link/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/link/pass/target.md
scripts/verify-reified/tests/fixtures/doc_lint/markdown-fence/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/markdown-fence/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/math-abut/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/math-abut/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/math-delimiter/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/math-delimiter/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/math-undelimited/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/math-undelimited/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/mermaid/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/mermaid/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/placement/fail/docroot/Bad_Name.md
scripts/verify-reified/tests/fixtures/doc_lint/placement/fail/docroot/README.md
scripts/verify-reified/tests/fixtures/doc_lint/placement/fail/docroot/diagrams/06A-upper-letter.puml
scripts/verify-reified/tests/fixtures/doc_lint/placement/fail/docroot/diagrams/06A-upper-letter.svg
scripts/verify-reified/tests/fixtures/doc_lint/placement/fail/docroot/diagrams/Sample.puml
scripts/verify-reified/tests/fixtures/doc_lint/placement/fail/docroot/diagrams/Sample.svg
scripts/verify-reified/tests/fixtures/doc_lint/placement/fail/docroot/diagrams/notes.txt
scripts/verify-reified/tests/fixtures/doc_lint/placement/fail/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/placement/pass/docroot/README.md
scripts/verify-reified/tests/fixtures/doc_lint/placement/pass/docroot/diagrams/06a-sub-figure.puml
scripts/verify-reified/tests/fixtures/doc_lint/placement/pass/docroot/diagrams/06a-sub-figure.svg
scripts/verify-reified/tests/fixtures/doc_lint/placement/pass/docroot/diagrams/fonts.lock
scripts/verify-reified/tests/fixtures/doc_lint/placement/pass/docroot/guide.md
scripts/verify-reified/tests/fixtures/doc_lint/placement/pass/palette.iuml
scripts/verify-reified/tests/fixtures/doc_lint/rocq-cite/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/rocq-cite/fail/theories/Sample.v
scripts/verify-reified/tests/fixtures/doc_lint/rocq-cite/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/rocq-cite/pass/theories/Sample.v
scripts/verify-reified/tests/fixtures/doc_lint/rust-cite/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/rust-cite/fail/src/rust_cite_fixture.rs
scripts/verify-reified/tests/fixtures/doc_lint/rust-cite/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/rust-cite/pass/src/rust_cite_fixture.rs
scripts/verify-reified/tests/fixtures/doc_lint/snippet-corpus/fail-missing-corpus/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/snippet-corpus/fail-missing-corpus/test-vectors/reified-syntax-corpus-v1.json
scripts/verify-reified/tests/fixtures/doc_lint/snippet-corpus/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/snippet-corpus/fail/examples/reified_rspaces/MANIFEST.toml
scripts/verify-reified/tests/fixtures/doc_lint/snippet-corpus/fail/test-vectors/reified-syntax-corpus-v1.json
scripts/verify-reified/tests/fixtures/doc_lint/snippet-corpus/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/snippet-corpus/pass/examples/reified_rspaces/MANIFEST.toml
scripts/verify-reified/tests/fixtures/doc_lint/snippet-corpus/pass/test-vectors/reified-syntax-corpus-v1.json
scripts/verify-reified/tests/fixtures/doc_lint/ste-contraction/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/ste-contraction/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/ste-paragraph-length/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/ste-paragraph-length/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/ste-procedure-length/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/ste-procedure-length/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/ste-semicolon/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/ste-semicolon/pass/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/ste-sentence-length/fail/doc.md.txt
scripts/verify-reified/tests/fixtures/doc_lint/ste-sentence-length/pass/doc.md.txt
scripts/verify-reified/tests/test_checkers.py
scripts/verify-reified/tests/test_closure.py
scripts/verify-reified/tests/test_doc_lint.py
scripts/verify-reified/tlc-expect-violation.sh
test-vectors/head-file-digests-6f7a80da3.json
test-vectors/legacy-golden-corpus-v1.json
test-vectors/ordinary-execution-v1.json
test-vectors/ordinary-float-forms-v1.json
test-vectors/ordinary-source-normalization-v1.json
```

</details>

**The closure checker.** `scripts/verify-reified/check-closure.py` reads `scripts/verify-reified/closure-policies.json`.
That policy binds 11 realignment leaves to their evidence: model items, optional model items, headlines, unmodeled items, entry points, document headings, document references, and anchors.
Each subcommand prints one `PASS` or `FAIL` line for each rule instance, and a subcommand that finds no rule instance fails.

- `modeled` checks that each model item of a leaf is in the model map, with an overlap of its covers and the leaf headlines.
- `invariants` checks that each leaf headline has a P1 property, and that the file of the property defines the test.
- `entry-points` checks that each entry-point pattern matches a line of its file.
- `docs` checks that each heading line occurs exactly once, that each reference text occurs, and that each anchor section holds its keywords.
- `audit --script PATH` runs an audit script in the harness below.
- `ledger-copy` and `ledger-copy-controls` check the copy of the design ledger.

**The audit harness.** The audit scripts find the repository with git, and the pgmcp snapshot has no `.git` directory.
So the harness builds a minimal repository in a fresh directory, copies `scripts/audit/`, and links the other roots.
It checks that the script names no path in the system temporary directory and uses `mktemp` only in its default directory.
Then it runs `bash -n` and the script, in a cleared environment with empty `HOME` and `TMPDIR` directories.

The harness compares the exit code, the citation total, and the set of mismatch lines with the policy.
It also requires that `HOME` and `TMPDIR` stay empty.
`check-rocq-line-refs.sh` exits with 1 after 126 citations and 16 mismatches (finding `rrs-finding-preexisting-rocq-citation-drift`), and `check-source-line-refs.sh` exits with 1 after 590 citations and 67 mismatches.
Both audits read only `docs/casper/theory`, so they do not check this dossier.

*Changed on 2026-11-11: the counts follow the final checkers run of 2026-11-10.*
Merge 2 took `docs/casper/theory` from the base `702496775`, and 40 of its files changed.
The text before gave 125 citations with 7 mismatches, and 132 citations with 35 mismatches.
In each run, the mismatch lines equal the set of the closure policy.

**The ledger copy by inverse redaction.** The repository holds a redacted copy of the design ledger in `design-record/`.
The copy has the SHA-256 digest `5f42c87067eddf859bd6aff837f2b67127061d621e5266330e96a979cae0e8ed`, 1,585 lines, one `[HOME]` token, and no home path.
The check replaces the token with the value of `RRS_REDACTION_HOME` and requires the digest of the original ledger, `ca3d290986ec599805fb8bb14fe51b89619fd126f431abb09d33be7744f6ba6d`.
The recipe sets that variable, so the user name never enters the repository.
`ledger-copy-controls` changes one byte of the copy and one digest in the README, and each change must fail the rules.

The last host runs passed every subcommand: `modeled` (164 rows), `invariants` (36), `entry-points` (62), `docs` (37), each audit (13), `ledger-copy` (11), and `ledger-copy-controls` (3).
The policy has no entry for the leaves that cite this dossier yet, so `docs` does not check this file in this version.

## 10. Running the checks locally

Table 23 lists the checkers of `scripts/verify-reified/` with the data that each one reads.
Each checker uses the Python 3 standard library only, and none of them needs git, except the pin of the footprint digests.

*Table 23. The checkers, their data, and their recipe steps.*

| Checker | Reads | Checks | Recipe steps |
|---|---|---|---|
| `check-model-map.py` | `formal/reified-rspaces-model-map.json`, the Rocq and TLA+ files, and the Rust sources | Each item exists in its Rust file, each item and fix rule names existing definitions and headlines, and each Rust line citation of a formal file resolves. | `p1-model-map` |
| `check-invariant-map.py` | `formal/reified-rspaces-invariant-map.json`, `consensus-checklist.json`, and the TLA+ configurations | Each id names tests that exist, each invariant of a configuration is mapped or auxiliary, and each `prop_` function of a test file is mapped. | `p1-invariant-map`, `p1-invariant-map-ord` |
| `check-footprint.py` | `footprint-policies.json` and `test-vectors/head-file-digests-4d67b5ccc.json` (the milestone policies `p1`, `p1-realign` and `p2` ran against `test-vectors/head-file-digests-6f7a80da3.json`) | The policy `campaign` freezes the files that no phase may change (items 2, 4, 5, 8, 9, 13, 16, 17, and 21, and decision 18). The policy `p1` extends it with the four one-line `rspace++` edits and the decision-14 audit edit. The policy `p1-realign` is section [9](#9-realignment-closure-checks). | `p1-footprint`, `p1-footprint-realign` |
| `check-complete.py` | `complete-policies.json`: the phase `p1` and the section `production_scan` | The entry points, the forbidden tokens, the hygiene of the tests, and the production scan of section [8.6](#86-grep-gates). | `p1-complete`, `p1-production-scan` |
| `check-consensus-checklist.py` | `consensus-checklist.json`, `footprint-policies.json`, and `complete-policies.json` | Each active check of each item at one milestone (sections [8.1](#81-consensus-preservation-checklist) and [8.5](#85-milestone-rule-of-the-checklist-checker)). | `p1-consensus-checklist` |
| `check-closure.py` | `closure-policies.json` and both maps | The seven subcommands of section [9](#9-realignment-closure-checks). | `p1-closure-modeled`, `p1-closure-invariants`, `p1-closure-entry-points`, `p1-closure-docs`, `p1-audit-rocq`, `p1-audit-source`, `p1-ledger-copy`, `p1-ledger-copy-controls` |
| `rust_citations.py` | The Rust sources | The rules of a Rust line citation: the path names one source, and each range lies in the file and starts and ends on code. `check-model-map.py` and `doc_lint.py` share it. | Part of the steps above |
| `doc_lint.py` | The campaign documents, the snippet corpora, the Rocq theories, the shared palette, and `render.sh` | Its 22 rules, which `--list-rules` prints. | `p1-docs-lint`, `p1-doc-lint` |
| `run-checker-tests.py` | The modules of `scripts/verify-reified/tests/` | The unit tests of the checkers (section [6.4](#64-checker-self-tests)). | `p1-checker-tests`, `p1-docs-selftests` |
| `docs/rspace/reified-rspaces/diagrams/render.sh` | The diagram sources and `fonts.lock` | Each SVG equals a fresh render by PlantUML 1.2026.8 with the seven pinned fonts, a private fontconfig, and a fixed locale. | `p1-docs-render` |

### 10.1 Preparation

1. Open a shell in the root of the repository.
2. Set `TMPDIR` to `$PWD/target/tmp`, because `/tmp` is RAM-backed on the development hosts.
3. Make sure that `systemd-run --user --scope` works, because the gates bound their heavy legs with it.
4. Inside a verifier scope, set `RRS_SANDBOX=1` instead, so the gates do not start a nested scope.

Each gate writes its logs under `target/verification/reified-rspaces/` and never under `/tmp`.

### 10.2 Formal gates

1. Run `scripts/check-reified-rspaces-proofs.sh` for the Rocq legs and the 75 mutants.
2. Confirm the last line `reified-rspaces proofs: PASS=53 FAIL=0 SKIP=0`.
3. Run `scripts/check-reified-rspaces-tla-invariants.sh` for the TLC, Unsafe, complement, and Apalache legs.
4. Confirm the last line `reified-rspaces tla: PASS=162 FAIL=0 SKIP=0`.
5. To run one mutant, run `python3 scripts/verify-reified/rocq-negative-controls.py --only <id>`.
6. To run one Unsafe control, run `scripts/verify-reified/tlc-expect-violation.sh <cfg> <invariant> <module>`.
7. To run its complement, add the option `--complement` before the configuration.

The TLA+ gate takes the longest time: `MC_TxnLockCoverage.cfg` takes about 6.5 minutes, and the complement of `UncoveredChannelUnsafe.cfg` about 10 minutes.

### 10.3 Rust suites

1. Run `cargo test -p rspace_plus_plus --lib space_store_handle` for the 27 library tests.
2. Run `cargo test -p rspace_plus_plus --test reified_space_store_handle` for the 85 integration tests.
3. Run `cargo test -p rspace_plus_plus --test reified_space_store_handle_props` for the 18 properties.
4. Run `cargo test -p rspace_plus_plus --test legacy_golden_corpus` for the 4 golden-corpus tests.
5. Run `cargo test -p rholang --test reified_space_store_handle_par --test reified_space_txn_host_bounds` for 3 and 1 tests.
6. Run `cargo test -p rholang --test reified_ordinary_regression` for R1 to R9 and the 4 tests of the close-out.
7. Run `cargo test -p rholang --test reified_source_normalization` for the 2 normalization tests.
8. Run `cargo test -p casper --test mod -- util::rholang::runtime_spec::` for the 2 empty-state hash tests.
9. Run `cargo test -p rspace_plus_plus --test storage_actions_test --test replay_rspace_tests --test comm_observer_tests` for the 41, 29, and 27 HEAD tests.
10. Run `cargo test -p rspace_plus_plus --test mod -- history::` and `cargo test -p rspace_plus_plus --lib -- rspace::history::`.
11. Run `cargo test -p rholang --test mod -- matcher::match_test::` for the 52 HEAD matcher tests.

Each run must report `0 failed` and `0 ignored`.
To repeat one property, run its target with `-- --exact <name>`, and the fixed seed gives the same cases.

### 10.4 Python checkers

1. Run `python3 scripts/verify-reified/check-model-map.py`.
2. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P1` and then with `--phase ORD`.
3. Run `python3 scripts/verify-reified/check-footprint.py --policy p1` and then with `--policy p1-realign`.
4. Run `python3 scripts/verify-reified/check-complete.py --phase p1`.
5. Run `python3 scripts/verify-reified/check-complete.py --production-scan`.
6. Run `python3 scripts/verify-reified/check-consensus-checklist.py --milestone p1`.
7. Run `python3 scripts/verify-reified/check-closure.py <subcommand>` for each subcommand of section [9](#9-realignment-closure-checks).
8. Before the ledger-copy subcommands, set `RRS_REDACTION_HOME` to the home directory of the original ledger.
9. Run `python3 scripts/verify-reified/run-checker-tests.py test_checkers test_closure test_doc_lint`.

Each checker exits with 0 only when every rule holds.
At the P1 close-out, `check-invariant-map.py` without `--phase` exits with 3, because the planned P2 tests do not exist yet.

### 10.5 Documents

1. Run `python3 scripts/verify-reified/doc_lint.py` to lint every campaign document.
2. After a change to a diagram source, run `docs/rspace/reified-rspaces/diagrams/render.sh`.
3. Run `docs/rspace/reified-rspaces/diagrams/render.sh --check` to confirm that each SVG is current.

## 11. Phase P4: the hashmap:queue slice

Phase P4 delivers the first working Reified RSpace: the space family `hashmap:queue`, from the factory call to the cross-branch race.
This section records the evidence of P4 in the form of the P1 sections above.
It also holds the P4 rows of the tables of sections 2 and 8, so the P1 tables stay as P1 left them.
The [design](design.md#native-spaces) describes the code, the [specification](specification.md) states the rules, and the [agent API](agent-api.md) states the calls.

### 11.1 What P4 proves

P4 proves eleven groups of claims, with 80 Rocq headlines (Q1 to Q80) and 13 TLA+ invariants (U1 to U13):

- **Ids and records.** The Reified ids are injective, disjoint from every other name, and total to decode. The record envelopes round-trip, and their decoders accept only the image of their encoders (Q1 to Q19).
- **Counters and merges.** Two branches that use one queue race on its counter in merge check 1, and two deploys of one block form one chain. A merge without a race is a serial run (Q20 to Q28, U4).
- **The queue.** The queue is head-only on both sides, first in, first out, and bounded. It keeps the invariant INV after each operation (Q29 to Q37, U1 to U3).
- **Routing and references.** The classification of channels and of space references is total and deterministic. The use context acts as a lexical closure (Q38 to Q47).
- **Factories and handles.** The family indices, the constructors, the space ids, and the creation are deterministic. A persistent call aborts, and handle calls merge like contract calls (Q48 to Q55, U5 to U8).
- **The refresh of I-20.** [Decision 112](decision-register.md#decision-112) retired the refresh, because no decoder reads a derived flag (`decode_ignores_flags`).
- **Metering.** Retired by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so no operation reserves a read (former Q59 to Q66, section [11.10](#1110-metering-of-decision-42)).
- **Native execution.** Native play and a bound native replay runtime run a space deploy. A native replay runtime that is not bound yet fails closed (Q67 as decision 47 amends it, section [11.11](#1111-native-execution-of-decisions-46-and-47)).
- **Re-entry.** A re-issued persistent operation keeps the order of its first round and re-enters at its place (Q68 to Q77, U9 to U12, section [11.12](#1112-re-entry-of-decision-43)).
- **Peek re-store.** A peek fire removes what the host removes, and the agent stores the record again (Q78, section [11.13](#1113-peek-re-store-of-decision-45)).
- **Legacy charges.** A space job makes the legacy charges and the stop of its host program (Q79, Q80, U13, section [11.14](#1114-legacy-charges-of-decision-45)).

The [invariant map](glossary.md#invariant-map) phase `P4` names at least one property test for each id.
The [model map](glossary.md#model-map) of P4 ties each id to its Rust items.

### 11.2 Acceptance categories in P4

Table 24 gives the evidence of each [acceptance category](glossary.md#acceptance-category) in P4 and its local gate.
The pgmcp runs of the P4 leaves take place in the freeze of [decision 35](decision-register.md#decision-35), so this table names only the local gates.
Changed by [decision 137](decision-register.md#decision-137): pgmcp runs no leaf, and the final gate set runs these local gates on a development host.

*Table 24. The six acceptance categories in P4.*

| Category | Evidence in P4 | Local gate |
|---|---|---|
| Formally modeled | `check-model-map.py --map formal/reified-rspaces-model-map-p4.json` checks the 200 items of the P4 model map, all of them required, and its 93 headlines. Each item exists in the code and cites Rocq definitions and TLA+ operators that exist. | `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p4.json` |
| Formal verification passes | The 115 Rocq headlines of eleven modules close under the global context, and `rocqchk` accepts each module. The 75 Rocq mutants fail in their expected declarations. TLC explores 4 P4 safe configurations completely, 7 P4 Unsafe configurations each refute exactly one invariant, and Apalache proves BASE and STEP of `HeadIndInv` (with and without re-issues) and of `HandleIndInv`. For U13, TLC explores the 2 legacy configurations of `CheckpointReplay.tla`, 2 Unsafe controls refute it, and Apalache proves BASE and STEP of `IndInv` (section [11.14](#1114-legacy-charges-of-decision-45)). | `scripts/check-reified-rspaces-proofs.sh`, `scripts/check-reified-rspaces-tla-invariants.sh` |
| Every invariant extracted as a property-based test | The invariant map names a property for each of Q1 to Q80 and U1 to U13: 78 properties in `reified_p4_props.rs`, 3 in `reified_legacy_charges.rs`, 3 properties of `Encoding.v`, and the 3 tests of `reified_native_fail_closed.rs`. It also names 27 witness tests. | `python3 scripts/verify-reified/check-invariant-map.py --phase P4`, and `cargo test -p rholang --test reified_p4_props` and `--test reified_legacy_charges` |
| Implementation complete | `check-complete.py --phase p4` finds the 76 entry points in the 35 P4 sources, and no forbidden token. `check-footprint.py --policy p4` checks the P4 edits of the base files. `check-consensus-checklist.py --milestone p4` confirms the active checks of the 22 items. | `python3 scripts/verify-reified/check-complete.py --phase p4` and the other checkers |
| Thoroughly tested | The 13 P4 suites of section [11.7](#117-integration-suites) with 175 tests, the 198 unit tests of the P4 modules, and the suites of ordinary execution. | `cargo test` (section [11.9](#119-running-the-p4-checks)) |
| Documented per the pgmcp guidelines | `doc_lint.py` passes every rule on every campaign document, and `render.sh --check` finds each SVG byte-identical to a fresh render. | `python3 scripts/verify-reified/doc_lint.py`, `docs/rspace/reified-rspaces/diagrams/render.sh --check` |

### 11.3 Rocq models of P4

#### 11.3.1 The gate in P4

The proofs gate of section [4.1](#41-toolchain-and-kernel-checks) now checks eleven modules, with the expected count of each module.
Table 25 gives the counts of all eleven modules at the close of phase P4, and the total was 115 closed headlines.
The run at the P4 milestone printed `reified-rspaces proofs: PASS=45 FAIL=0 SKIP=0` (`target/verification/reified-rspaces/p4/pc/gate-proofs.log`).
Its last leg ran 65 negative checks: the 9 pristine modules and the 56 mutants of that milestone.

The run after the merge of [decision 44](decision-register.md#decision-44) printed the same line (`target/verification/reified-rspaces/merge-car/proofs-2.log`).
Its last leg ran 66 negative checks with the 57 mutants of section [11.5](#115-negative-controls-of-p4).
The run of [decision 42](decision-register.md#decision-42) checked ten modules and printed `reified-rspaces proofs: PASS=49 FAIL=0 SKIP=0` (`target/verification/reified-rspaces/d42/proofs.log`).
Its last leg ran 72 negative checks: the 10 pristine modules and 62 mutants.
The run of Option P of decision 45 checked eleven modules and printed `reified-rspaces proofs: PASS=53 FAIL=0 SKIP=0` (`target/verification/reified-rspaces/d45/option-p-gates/proofs.log`).
Its last leg ran 86 negative checks: the 11 pristine modules and 75 mutants.

*Table 25. The modules of the proofs gate and their closed headlines.*

| Module | Headlines | Phase |
|---|---|---|
| [EventCorrelation.v](../../../formal/rocq/reified_rspaces/theories/EventCorrelation.v) | 17 | P1 (16) and decision 36 (1) |
| [VolatileSweep.v](../../../formal/rocq/reified_rspaces/theories/VolatileSweep.v) | 6 | P1 |
| [Encoding.v](../../../formal/rocq/reified_rspaces/theories/Encoding.v) | 15 | P2 (12) and I-20 (3) |
| [Namespace.v](../../../formal/rocq/reified_rspaces/theories/Namespace.v) | 11 | P4 |
| [RecordEnvelope.v](../../../formal/rocq/reified_rspaces/theories/RecordEnvelope.v) | 8 | P4 |
| [CounterConflict.v](../../../formal/rocq/reified_rspaces/theories/CounterConflict.v) | 9 | P4 |
| [HeadOnlyDisciplines.v](../../../formal/rocq/reified_rspaces/theories/HeadOnlyDisciplines.v) | 20 | P4 (9), decision 43 (10), and decision 45 (1) |
| [SpaceRefs.v](../../../formal/rocq/reified_rspaces/theories/SpaceRefs.v) | 11 | P4 (10) and decision 46 (1) |
| [SpaceFactory.v](../../../formal/rocq/reified_rspaces/theories/SpaceFactory.v) | 8 | P4 |
| `AgentReadCoverage.v`, removed by [decision 96](decision-register.md#decision-96) | 8 | Decision 42 |
| `LegacyCharges.v`, removed by decision 90 | 2 | Decision 45, Option P |
| Total | 115 | |

Changed by [decision 90](decision-register.md#decision-90): the merge of `702496775` removes `LegacyCharges.v` and its 2 headlines with Option P.
Restore the module with `git show 6bf10a721:formal/rocq/reified_rspaces/theories/LegacyCharges.v`.

Each headline of the tables below has no assumption: `Print Assumptions` reports `Closed under the global context`.
The last column gives the property tests that the invariant map names for the headline.

#### 11.3.2 Headlines of Namespace.v

Namespace.v models the ids under the namespace tag `0xE0` and the collection key of a channel.

*Table 26. The 11 headlines of Namespace.v.*

| Id | Theorem | Statement | Property tests |
|---|---|---|---|
| Q1 | `kind_byte_injective` (`Namespace.v:669`) | The KIND byte names its kind and its durability. | `prop_kind_byte_injective` |
| Q2 | `storage_id_injective` (`Namespace.v:732`) | The storage ids are injective in their space, kind, and key. | `prop_storage_id_injective` |
| Q3 | `handle_id_injective` (`Namespace.v:757`) | A handle id names exactly one native space. | `prop_handle_id_injective` |
| Q4 | `ephemeral_durable_disjoint` (`Namespace.v:867`) | No ephemeral id equals a durable id. | `prop_ephemeral_durable_disjoint` |
| Q5 | `reified_ids_disjoint_from_new_ids` (`Namespace.v:900`) | No Reified id equals the 32-byte id of a name that `new` makes. | `prop_reified_ids_disjoint_from_new_ids` |
| Q6 | `reified_ids_disjoint_from_byte_names_and_mettail` (`Namespace.v:915`) | No Reified id equals a 1-byte system name or a MeTTaTron id. | `prop_reified_ids_disjoint_from_byte_names_and_mettail` |
| Q7 | `op_ids_pairwise_distinct` (`Namespace.v:974`) | The op ids of the factories, the system processes, and the markers are pairwise distinct. | `prop_op_ids_pairwise_distinct` |
| Q8 | `decode_encode_reified_id` (`Namespace.v:638`) | The decoder inverts every constructor, and it accepts only their images. | `prop_decode_reified_id_roundtrip_and_sound` |
| Q9 | `space_and_collection_counters_distinct` (`Namespace.v:789`) | The space counter differs from every collection counter. | `prop_space_and_collection_counters_distinct` |
| Q10 | `name_id_routes_to_sid` (`Namespace.v:1003`) | A name id decodes to its space. | `prop_name_id_routes_to_sid` |
| Q11 | `canon_respects_par_eq` (`Namespace.v:1043`) | Channels that are equal as `Par` values have one collection key. | `prop_canonical_inner_bytes_respects_par_eq` |

#### 11.3.3 Headlines of RecordEnvelope.v

RecordEnvelope.v models the record envelopes of [decision M-2](decision-register.md#m-2): the datum, the continuation, the counter, and the config record.

*Table 27. The 8 headlines of RecordEnvelope.v.*

| Id | Theorem | Statement | Property tests |
|---|---|---|---|
| Q12 | `datum_unwrap_wrap` (`RecordEnvelope.v:672`) | Unwrapping a wrapped datum gives the order and the payload back. | `prop_datum_envelope_roundtrip` |
| Q13 | `datum_wrap_injective` (`RecordEnvelope.v:680`) | The datum envelope is injective in the order and the payload. | `prop_datum_envelope_injective` |
| Q14 | `datum_unwrap_sound` (`RecordEnvelope.v:691`) | The datum decoder accepts only the image of the encoder. | `prop_datum_envelope_decoder_sound` |
| Q15 | `continuation_unwrap_wrap` (`RecordEnvelope.v:713`) | Unwrapping a wrapped continuation gives the order and the body back. | `prop_continuation_envelope_roundtrip` |
| Q16 | `counter_and_config_roundtrip` (`RecordEnvelope.v:1075`) | The counter and config records round-trip, the config as its canonical map. | `prop_counter_and_config_records_roundtrip` |
| Q17 | `envelope_kinds_disjoint` (`RecordEnvelope.v:1118`) | The tags of the four record kinds are pairwise distinct. | `prop_envelope_kinds_disjoint` |
| Q18 | `no_reified_datum_is_single_number` (`RecordEnvelope.v:1242`) | No Reified datum is a single number, so the merger never treats it as a number channel. | `prop_no_reified_datum_is_single_number` |
| Q19 | `unknown_version_rejected` (`RecordEnvelope.v:1184`) | A tag with another version or kind byte is rejected. | `prop_envelope_unknown_version_rejected` |

#### 11.3.4 Headlines of CounterConflict.v

CounterConflict.v restates merge check 1 of the baseline, and it proves the races and the serializability of the counter rule ([decision 31](decision-register.md#decision-31)).

*Table 28. The P4 headlines of CounterConflict.v.*

| Id | Theorem | Statement | Property tests |
|---|---|---|---|
| Q20 | `check1_race_iff` (`CounterConflict.v:495`) | Check 1 reports a race exactly for a shared non-persistent event that is not mergeable in both logs. | `prop_check1_restatement_matches_merger` |
| Q21 | `ordered_writes_race_on_counter` (`CounterConflict.v:910`) | Two branches that write one queue race on its counter. | `prop_queue_writes_race_on_counter` |
| Q22 | `ordered_reads_race_on_counter` (`CounterConflict.v:924`) | A peek bumps the counter too, so two branches that read one queue race. | `prop_queue_reads_race_on_counter` |
| Q23 | `first_ops_race_on_space_counter` (`CounterConflict.v:939`) | Two branches whose first operations open collections of one space race on the space counter. | `prop_first_ops_race_on_space_counter` |
| Q24 | `crossed_collections_race` (`CounterConflict.v:953`) | Branches that use two queues in crossed orders race on both counters. | `prop_crossed_collections_race` |
| Q25 | `same_block_ops_chain` (`CounterConflict.v:1113`) | Two deploys of one block that use one queue form one chain. | `prop_same_block_queue_ops_chain` |
| Q26 | `unordered_writes_commute` (`CounterConflict.v:1651`) | Writes to a collection without a counter never race, and the merge holds both serial orders. | `prop_counter_free_writes_commute` |
| Q27 | `merge_without_race_is_serializable` (`CounterConflict.v:1489`) | Without a race, the merged state and the observations are those of a serial run. | `prop_nonracing_queue_branches_serializable` |
| Q28 | `counter_free_peek_admits_write_skew` (`CounterConflict.v:2485`) | A peek without the counter admits the write skew of a peek and a dequeue, as a computed counterexample. | `prop_counter_free_peek_admits_write_skew` |

P5 adds two headlines to the module, and section [12.11](#1211-the-merge-of-the-p5-families) describes them.

#### 11.3.5 Headlines of HeadOnlyDisciplines.v

HeadOnlyDisciplines.v models the plans of the queue for every matcher, with persistent entries, peeks, and the fire rounds.

*Table 29. The 9 headlines of HeadOnlyDisciplines.v.*

| Id | Theorem | Statement | Property tests |
|---|---|---|---|
| Q29 | `queue_head_is_min_ord` (`HeadOnlyDisciplines.v:530`) | The head of each side has the least order and bytes. | `prop_queue_candidates_head_only` |
| Q30 | `queue_produce_preserves_inv` (`HeadOnlyDisciplines.v:932`) | A produce keeps INV: no pending match between the heads. | `prop_queue_produce_preserves_invariant` |
| Q31 | `queue_consume_preserves_inv` (`HeadOnlyDisciplines.v:952`) | A consume keeps INV. | `prop_queue_consume_preserves_invariant` |
| Q32 | `queue_fifo` (`HeadOnlyDisciplines.v:1139`) | Records leave in arrival order. | `prop_queue_fifo` |
| Q33 | `queue_head_blocks` (`HeadOnlyDisciplines.v:1222`) | A head that does not match blocks the entries behind it. | `prop_queue_head_blocks` |
| Q34 | `queue_loop_bounded_or_reissues` (`HeadOnlyDisciplines.v:1384`) | A plan stages at most `FIRE_ROUND_CAP` fires, and at most one more fire than the queue holds, or it re-issues. | `prop_queue_loop_bounded` |
| Q35 | `queue_ord_fresh` (`HeadOnlyDisciplines.v:1050`) | The order of an operation is new in its collection. | `prop_queue_ord_fresh` |
| Q36 | `queue_plan_permutation_invariant` (`HeadOnlyDisciplines.v:1556`) | The plan ignores the list order of the staged view. | `prop_queue_plan_permutation_invariant` |
| Q37 | `legacy_scan_violates_head_blocks` (`HeadOnlyDisciplines.v:3461`) | The legacy waiter scan breaks head-only matching, as a computed example. | `prop_legacy_scan_breaks_head_blocks` |

#### 11.3.6 Headlines of SpaceRefs.v

SpaceRefs.v models the classification of space references, the routing rules R1 to R7, the use context, and the dispatch of `HANDLE_OP`.

*Table 30. The 10 headlines of SpaceRefs.v.*

| Id | Theorem | Statement | Property tests |
|---|---|---|---|
| Q38 | `classify_space_ref_total_deterministic` (`SpaceRefs.v:624`) | Every space reference meets exactly one of the five rules of `classify_space_ref`. | `prop_classify_space_ref_total` |
| Q39 | `handle_requires_write_flag` (`SpaceRefs.v:655`) | A reference names a native space only as a bare handle or as a writable bundle of one. | `prop_handle_requires_write_flag` |
| Q40 | `reified_non_handle_not_a_space_ref` (`SpaceRefs.v:686`) | A Reified id that is not a handle is `NotASpaceRef`, never an agent. | `prop_reified_non_handle_not_a_space_ref` |
| Q41 | `route_total_deterministic` (`SpaceRefs.v:829`) | A route fails only on the key, and it depends on the context only through its native space. | `prop_route_total` |
| Q42 | `route_rules` (`SpaceRefs.v:864`) | The routing rules R1 to R5. | `prop_route_rules` |
| Q43 | `space_name_route_ignores_ctx` (`SpaceRefs.v:892`) | A space name routes to its own space under every context. | `prop_space_name_route_ignores_ctx` |
| Q44 | `r7_route_ignores_ctx` (`SpaceRefs.v:973`) | The R7 backend agrees with the reducer on every channel that is not forged. | `prop_r7_route_ignores_ctx` |
| Q45 | `ordinary_channels_route_default` (`SpaceRefs.v:1085`) | The channels of an ordinary program route to the default space, and the fast path is exact. | `prop_ordinary_channels_route_default` |
| Q46 | `use_wrapper_restores_ctx` (`SpaceRefs.v:1254`) | A body that the reducer stores under a context runs in that context when it fires. | `prop_use_wrapper_restores_ctx` |
| Q47 | `handle_dispatch_total` (`SpaceRefs.v:1454`) | The handle process drops a call on a non-handle, aborts on a dangling handle, and replies only on a reply name. | `prop_handle_dispatch_total` |

#### 11.3.7 Headlines of SpaceFactory.v

SpaceFactory.v models the families, the constructor, the derivation of the space id, the persistent sends, and the creation.

*Table 31. The 8 headlines of SpaceFactory.v.*

| Id | Theorem | Statement | Property tests |
|---|---|---|---|
| Q48 | `family_index_bijective` (`SpaceFactory.v:265`) | The 32 families have the indices 0 to 31, one each. | `prop_family_index_bijective`, `prop_get_space_agent_returns_family_capability` |
| Q49 | `aliases_map_to_family` (`SpaceFactory.v:347`) | The URNs and the FIPS aliases parse to their families, and a config names its family. | `prop_aliases_map_to_family`, `prop_get_space_agent_returns_family_capability` |
| Q50 | `qualifier_matrix` (`SpaceFactory.v:438`) | The HashSet store takes only `seq`, and P4 creates only default spaces. From P7 step 1, gate 3 also accepts `temp` (section [27.4](#274-formal-models)). | `prop_qualifier_matrix`, `prop_qualifier_parse_roundtrip` |
| Q51 | `constructor_parse_canonical` (`SpaceFactory.v:562`) | Every canonical constructor parses back from its elements. | `prop_constructor_parse_canonical`, `prop_qualifier_parse_roundtrip` |
| Q52 | `constructor_parse_sound` (`SpaceFactory.v:586`) | The parser accepts only the canonical sequence of a qualifier, a theory, and params. The statement has no premise on the `locally_free` bits, because the parser rejects a qualifier element with bits as `NonCanonical`. | `prop_constructor_parse_sound` |
| Q53 | `sid_derivation_deterministic` (`SpaceFactory.v:716`) | The space id is the 32-byte draw of the random state of the call. | `prop_sid_derivation_deterministic` |
| Q54 | `persistent_op_call_aborts` (`SpaceFactory.v:840`) | A persistent send to an op that takes calls, or to a handle, aborts before the call. | `prop_persistent_op_call_aborts` |
| Q55 | `space_already_exists_is_deterministic_abort` (`SpaceFactory.v:938`) | A creation over an existing config record aborts in play and in replay alike, and a commit applies all three operations or none. | `prop_space_already_exists_is_deterministic_abort`, `prop_prepare_commit_atomic` |

#### 11.3.8 Encoding.v and the refresh of I-20

P4 refines [Encoding.v](../../../formal/rocq/reified_rspaces/theories/Encoding.v) of phase P2 in four ways for [decision I-20](decision-register.md#i-20).
The first three refinements are new headlines, which Table 32 lists.
Changed by [decision 112](decision-register.md#decision-112): the three headlines retired with the refresh, and the headline `decode_ignores_flags` of `SyntaxFields.v` replaces them.

*Table 32. The 3 headlines that I-20 added, and their successor since decision 112.*

| Id | Theorem | Statement | Property tests |
|---|---|---|---|
| Q56 | `decode_ignores_flags` (`SyntaxFields.v:1212`) | No decoder reads a derived flag of a holder, so a stale flag never rejects a legal construct. | `former_marker_tuple_is_ordinary` |
| Q57 | `decode_ignores_flags` (`SyntaxFields.v:1212`) | A construct whose holder has a stale flag decodes to the construct with that flag. | `reified_encoding_roundtrip` |
| Q58 | `decode_ignores_flags` (`SyntaxFields.v:1212`) | The flags of a holder do not change a decode. `fields_commute_with_subst` proves the commutation with substitution. | `reified_decode_commutes_with_substitution` |

The fourth refinement corrects two notes of the module:

- **The note on the abstraction α.** The function α maps a `GPrivate` with the flag `connective_used` false to the model term of a private name. A `GPrivate` with the flag true maps to the term of other values, because the marker decoder rejects such a head. The function α forgets the flags of every expression and of its `Par`.
- **The note on the substitution.** The premises of `decode_commutes_with_subst` hold up to the flags, because the baseline keeps the flags of a substituted tuple, list, or map. Q58 proves the statement with the flags.
- **The consistency of the premises.** The corollaries `decode_commutes_with_concrete_subst` (`Encoding.v:2154`) and `refreshed_decode_commutes_with_concrete_subst` (`Encoding.v:2165`) discharge every premise with a concrete substitution. So the premises are consistent.

### 11.4 TLA+ models of P4

The gate of section [5.1](#51-tools-and-gate-legs) checks three P4 modules with the legs Bounds, Safe, Unsafe, and Apalache.
The last host run, the run of Option P of decision 45, printed `reified-rspaces tla: PASS=162 FAIL=0 SKIP=0` (`target/verification/reified-rspaces/d45/tla-lc/gate.log`).
The counts of that run include the P1 legs of section 5.

#### 11.4.1 HeadOnlyDiscipline.tla

[HeadOnlyDiscipline.tla](../../../formal/tlaplus/reified_rspaces/HeadOnlyDiscipline.tla) explores every schedule of produces, consumes, and re-entries on one queue collection, with every value and every pattern.
With `Reissues = FALSE`, every entry is non-persistent and no waiter peeks, so a fire spends both partners.
With `Reissues = TRUE`, the model adds persistent sends, persistent receives, peek receives, and the elements in flight of [decision 43](decision-register.md#decision-43).
A round fires at most once (`Cap = 1`), because Apalache does not accept the recursive fire loop.
A round of the code with k fires is k rounds of the model with no operation between them.
HeadOnlyDisciplines.v covers every fire-round cap and every matcher.

*Table 33. The invariants of HeadOnlyDiscipline.tla.*

| Id | Invariant | Meaning | Property tests |
|---|---|---|---|
| U1 | `QuiescentNoPendingMatch` | With no element in flight, the head record and the head waiter never match (INV). | `prop_queue_no_pending_match_any_schedule`, `prop_queue_shadow_invariant_with_inflight` |
| U2 | `HeadBlocks` | Every fire involves the head of the other side, so a head that does not match blocks the entries behind it. | `prop_queue_head_blocks_any_schedule`, `prop_queue_reentry_head_blocks` |
| U3 | `FifoOrder` | An element fires only when no entry of its own side precedes it, also after a re-entry (QD-7, QD-9). | `prop_queue_head_blocks_any_schedule`, `prop_queue_reentry_head_blocks` |
| U9 | `ShadowedNoPendingMatch` | While an element is in flight, a matching pair of heads needs an element in flight that precedes the head of its side (SHADOW). | `prop_queue_shadow_invariant_with_inflight` |
| U10 | `ReissueKeepsOrd` | Every persistent element in flight carries the order of its first round. | `prop_queue_reissue_keeps_first_round_ord`, `prop_queue_loop_bounded` |
| U11 | `IntroducedOnce` | Each persistent element takes a fresh order exactly once. | `prop_queue_persistent_reissue_charged_once`, `prop_queue_reissue_keeps_first_round_ord` |
| U12 | `LeaveOrder` | The records that are not persistent leave in increasing order, each older than every such record that stays. | `prop_queue_fifo_any_schedule`, `prop_queue_fifo_with_reentries` |

U1 and U9 together state SHADOW in every state.
U1 replaces `HeadOnlyNoPendingMatch` of P4, which is U1 when nothing can be in flight.
U3 now states the fire order of each side, and U12 states the leave order that U3 stated before decision 43.
The inductive invariant `HeadIndInv` holds the seven invariants and the facts that make them inductive.
The orders and the carried orders are below the counter and unique, and the carried orders differ from the stored orders.
The elements in flight have their shapes, and history flags record that every fire so far kept U2, U3, and U12.

#### 11.4.2 CounterConflict.tla

[CounterConflict.tla](../../../formal/tlaplus/reified_rspaces/CounterConflict.tla) runs two branches of one block from one pre-state with the queues `q1` and `q2`.
Each branch runs one deploy of one or two operations: an enqueue, a dequeue, or a peek.
The merge then runs check 1 of the baseline, and without a race it applies the changes of both branches.

*Table 34. The invariants of CounterConflict.tla.*

| Id | Invariant | Meaning | Property tests |
|---|---|---|---|
| U4 | `NoMergedOrderFabrication` | When check 1 finds no race, the merged queues and the observations of both deploys are those of a serial run. | `prop_merged_queue_state_is_serial` |
| None | `SharedQueueRaces` | Two branches that use one queue race. This invariant is auxiliary, and Q21 and Q22 state it in Rocq. | None |
| None | `FirstOpsRace` | Two branches that open queues of one space race on the space counter. This invariant is auxiliary, and Q23 states it in Rocq. | None |

#### 11.4.3 NativeHandles.tla

[NativeHandles.tla](../../../formal/tlaplus/reified_rspaces/NativeHandles.tla) models factory calls, handle calls on live and fabricated spaces, restarts, and the merge of handle calls across blocks.

*Table 35. The invariants of NativeHandles.tla.*

| Id | Invariant | Meaning | Property tests |
|---|---|---|---|
| U5 | `HandleUnique` | One config record and one handle continuation for each created space id, and none for the others. | `prop_handle_unique` |
| U6 | `DanglingIsDeterministicError` | A call aborts with `DanglingHandle` exactly when its space has no config record. | `prop_dangling_deterministic_error` |
| U7 | `DurableSurvivesRestart` | Every space that existed at a restart still has its config record and its handle. | `prop_handle_survives_checkpoint_reset` |
| U8 | `HandleCallsMergeLikeContracts` | Two calls on disjoint collections of live spaces never conflict, and two calls on one opened collection race on its counter. | `prop_handle_calls_merge_like_contracts` |

The inductive invariant `HandleIndInv` holds the four invariants and the facts that make them inductive.
Live spaces are durable, and only live spaces have collection counters.
No counter or log grows faster than the steps.

#### 11.4.4 Configurations and results

*Table 36. The safe configurations of P4 and their results in the last host run.*

| Configuration | Bounds | Distinct states | Depth |
|---|---|---|---|
| `MC_HeadOnlyDiscipline.cfg` | `Vals={"a","b"}`, `Pats={"a","b","any"}`, `MaxOps=6`, `Reissues=FALSE` | 9059 | 7 |
| `MC_HeadOnlyDiscipline_Reissue.cfg` | `Vals={"a","b"}`, `Pats={"a","b","any"}`, `MaxOps=6`, `Reissues=TRUE` | 3473357 | 7 |
| `MC_CounterConflict.cfg` | `Qs={"q1","q2"}`, `Vals={"x","y"}`, pre-state queues unopened, `[x]`, or `[y]`, 1 or 2 operations in each branch, `WriteCounters=TRUE`, `ReadCounters=TRUE` | 46656 | 1 |
| `MC_NativeHandles.cfg` | `Rands={"r1","r2"}`, `Sids={"s1","s2","s3"}` with `s3` fabricated, `Colls={"k1","k2"}`, `MaxSteps=5`, `SingleChannelHandle=TRUE` | 2617 | 6 |

CounterConflict.tla checks the merge of each pair of branches once, so every state is an initial state, and TLC reports the depth 1.

*Table 37. The Unsafe controls of P4 and their complements.*

| Configuration | Wrong rule | Refutes exactly | Counterexample | Complement |
|---|---|---|---|---|
| `HeadOnlyScanUnsafe.cfg` | `ScanWaiters=TRUE`: a datum fires the first waiter that matches, as the legacy scan does | `HeadBlocks` | 71 states, depth 4 | 7899 states, depth 7, no other violation |
| `ReissueFreshOrdUnsafe.cfg` | `ReissueFreshOrd=TRUE`: each round of a re-issued element takes a fresh order (C0) | `IntroducedOnce` | 243 states, depth 4 | 3524808 states, depth 7, no other violation |
| `ReentryAtHeadUnsafe.cfg` | `ReentryAtHead=TRUE`, `MaxOps=7`: a re-entry is at the head whatever the order of the head, when the other side holds at most one entry | `FifoOrder` | 340728 states, depth 7 | 44207717 states, depth 8, no other violation |
| `NonPersistentFirstOrdUnsafe.cfg` | `NonPersistentFirstOrd=TRUE`: a re-issued element that is not persistent keeps its first order (C1); the configuration does not check `LeaveOrder` | `QuiescentNoPendingMatch` | 2857991 states, depth 7 | 3486737 states, depth 7, no other violation |
| `CounterDroppedUnsafe.cfg` | No operation uses a counter, and an enqueue takes the greatest order of the queue plus 1 | `NoMergedOrderFabrication` | An initial state: TLC prints `?` for the counts | 46656 states, depth 1, no other violation |
| `PeekCounterFreeUnsafe.cfg` | A peek does not bump the counter, which is the design before decision 31 | `NoMergedOrderFabrication` | An initial state: TLC prints `?` for the counts | 46656 states, depth 1, no other violation |
| `JoinDescriptorUnsafe.cfg` | The handle continuation joins $`H(\mathit{sid})`$ with a descriptor channel | `HandleCallsMergeLikeContracts` | 52 states, depth 4 | 2617 states, depth 6, no other violation |

The control `NonPersistentFirstOrdUnsafe.cfg` refutes exactly one invariant at its bound.
A scratch search with five operation kinds found a run of 10 rounds that also breaks `ShadowedNoPendingMatch`.
The complements at 6 and 7 rounds find no other violation (3,486,737 and 44,442,255 states).
A restriction that removed the longer run would have to stop other elements from entering flight, so the control stays unrestricted at its bound.

*Table 38. The Apalache checks of P4.*

| Check | Configuration | Length | Expected outcome |
|---|---|---|---|
| `head-base` | `MC_HeadOnlyDiscipline_IndBase_Apalache.cfg`, `MaxOps=3` | 0 | `NoError`: $`\mathit{Init} \Rightarrow \mathit{HeadIndInv}`$ |
| `head-step` | `MC_HeadOnlyDiscipline_IndStep_Apalache.cfg`, `MaxOps=3` | 1 | `NoError`: $`\mathit{HeadIndInv} \land \mathit{Next} \Rightarrow \mathit{HeadIndInv}'`$ |
| `head-step-scan-unsafe` | `HeadOnlyScanUnsafe_IndStep_Apalache.cfg` | 1 | An error in the conjunct `~partnersAtHead` |
| `head-reissue-base` | `MC_HeadOnlyDiscipline_Reissue_IndBase_Apalache.cfg`, `MaxOps=7` | 0 | `NoError`: $`\mathit{Init} \Rightarrow \mathit{HeadIndInv}`$ |
| `head-reissue-step` | `MC_HeadOnlyDiscipline_Reissue_IndStep_Apalache.cfg`, `MaxOps=7` | 1 | `NoError`: $`\mathit{HeadIndInv} \land \mathit{Next} \Rightarrow \mathit{HeadIndInv}'`$ |
| `handle-base` | `MC_NativeHandles_IndBase_Apalache.cfg`, `MaxSteps=4` | 0 | `NoError`: $`\mathit{Init} \Rightarrow \mathit{HandleIndInv}`$ |
| `handle-step` | `MC_NativeHandles_IndStep_Apalache.cfg`, `MaxSteps=4` | 1 | `NoError`: $`\mathit{HandleIndInv} \land \mathit{Next} \Rightarrow \mathit{HandleIndInv}'`$ |
| `handle-step-joindescriptor-unsafe` | `JoinDescriptorUnsafe_IndStep_Apalache.cfg` | 1 | An error in the conjunct with the marker `"user"` |

### 11.5 Negative controls of P4

At the close of phase P4, the script `scripts/verify-reified/rocq-negative-controls.py` held 75 mutants. Tables 12, 39, 45, 47, 50, 55 and 59 hold 29, 29, 5, 1, 3, 3 and 5 of them.

The run after the merge of [decision 44](decision-register.md#decision-44) passed all 57 mutants, after the 9 pristine modules compiled (`target/verification/reified-rspaces/merge-car/proofs-2.log`).
The run of [decision 42](decision-register.md#decision-42) passed all 62 mutants, after the 10 pristine modules compiled (`target/verification/reified-rspaces/d42/proofs.log`).
The run of [decision 43](decision-register.md#decision-43) passed all 66 mutants, after the 10 pristine modules compiled (`target/verification/reified-rspaces/d43/gates/proofs.log`).
The run of [decision 45](decision-register.md#decision-45) passed all 70 mutants, after the 10 pristine modules compiled (`target/verification/reified-rspaces/d45/gates/proofs.log`).
The run of its Option P passed all 75 mutants, after the 11 pristine modules compiled (`target/verification/reified-rspaces/d45/option-p-gates/proofs.log`).

*Table 39. The 29 Rocq mutants of P4.*

| Id | Module | What the mutant changes | Must fail in |
|---|---|---|---|
| `ns-ephemeral-bit-dropped` | Namespace.v | An ephemeral id has the durable KIND byte. | `scoped_kind_byte_spec` |
| `ns-op-ids-collide` | Namespace.v | `getSpaceAgent` takes the op of the engine factory. | `op_ids_pairwise_distinct` |
| `ns-short-sid-accepted` | Namespace.v | The decoder accepts a payload shorter than a space id. | `decode_tag_cons` |
| `re-tag-flag-ignored` | RecordEnvelope.v | The tag test accepts a tag with the flag true. | `is_tag_iff` |
| `re-list-flags-unchecked` | RecordEnvelope.v | The list decoder does not check the derived flag of the holder `Par`. | `list_elements_sound` |
| `re-datum-kind-unchecked` | RecordEnvelope.v | The order of a datum does not check the kind of the tag. | `datum_unwrap_sound` |
| `re-negative-order` | RecordEnvelope.v | The order decoder accepts a negative order. | `natural_of_sound` |
| `cc-counter-comm-peeks` | CounterConflict.v | The counter COMM of an operation has peeks, so check 1 does not see it. | `counter_consumed` |
| `cc-first-op-skips-space-counter` | CounterConflict.v | The first operation opens the collection counter without the COMM on the space counter. | `space_counter_consumed` |
| `cc-reified-mergeable` | CounterConflict.v | Reified channels are mergeable, so check 1 drops their races. | `no_mergeable_produces` |
| `cc-pre-state-any-creator` | CounterConflict.v | Every counter produce counts as a pre-state produce, so the chain disappears. | `same_block_ops_chain` |
| `ho-head-greatest-ord` | HeadOnlyDisciplines.v | The head is the entry with the greatest order. | `precedes_false_le` |
| `ho-datum-skips-tail` | HeadOnlyDisciplines.v | A datum skips the queued records and meets the head waiter. | `queue_produce_preserves_inv` |
| `ho-no-divergent-reissue` | HeadOnlyDisciplines.v | A fire whose partner stays continues instead of the re-issue. | `after_fire_continue` |
| `ho-counter-not-bumped` | HeadOnlyDisciplines.v | An operation does not bump the counter, so two operations share an order. | `bump_ord_next` |
| `sr-handle-ignores-write-flag` | SpaceRefs.v | A handle under a bundle without the write flag is a native space. | `classify_space_ref_total_deterministic` |
| `sr-forged-ignores-context` | SpaceRefs.v | A forged channel routes to the default space inside a `use` block. | `route_total_deterministic` |
| `sr-space-name-takes-context` | SpaceRefs.v | A space name routes to the space of the use context. | `route_total_deterministic` |
| `sr-wrapper-drops-context` | SpaceRefs.v | A stored body is not wrapped, so it runs without its context. | `use_wrapper_restores_ctx` |
| `sr-any-reply-name` | SpaceRefs.v | The handle replies on a value that is not a reply name. | `parse_message_ret` |
| `sf-hashset-takes-default` | SpaceFactory.v | The HashSet store takes every qualifier. | `qualifier_matrix` |
| `sf-family-index-collision` | SpaceFactory.v | The PathMap families start at the index 6, so two families share an index. | `from_family_index_of` |
| `sf-ann-not-a-call-op` | SpaceFactory.v | The op `ann` takes no calls, so a persistent send to it does not abort. P6 step 7 replaced `sf-vector-not-a-call-op`, because the call ops now end at `ann`. | `persistent_op_call_aborts` |
| `sf-recreate-allowed` | SpaceFactory.v | A creation over an existing config record stages a second space. | `space_already_exists_is_deterministic_abort` |
| `sf-theory-before-qualifier` | SpaceFactory.v | The encoder puts the theory before the qualifier. | `constructor_parse_canonical` |
| `sf-qualifier-bits-unchecked` | SpaceFactory.v | `qualifier_of` does not check the `locally_free` bits, so a qualifier element with bits parses. | `constructor_parse_sound` |
| `enc-refresh-keeps-stale-flags` | Encoding.v | The hooks decode without the refresh. | `refresh_strict_decode_erase` |
| `enc-use-flag-ignores-body` | Encoding.v | The derived flag of a USE tuple ignores the flag of the body. | `connective_marker_tuple_recognized` |
| `enc-strict-check-dropped` | Encoding.v | The strict decoder ignores the flags. | `refresh_strict_decode_erase` |

Changed by [decision 112](decision-register.md#decision-112): `Encoding.v` leaves the gate, so the three `enc-` mutants of this table are commented out in `scripts/verify-reified/rocq-negative-controls.py`.

Changed by [decision 106](decision-register.md#decision-106): `sf-recorded-op-aborts` replaces `sf-ann-not-a-call-op` in `scripts/verify-reified/rocq-negative-controls.py`.
A persistent send to `ann` now passes A21 in either case, so the old mutant keeps every conjunct of `persistent_op_call_aborts` true.
The new mutant makes `is_recorded_op` false for every op, so `!!` on `embed` and `ann` aborts at A21, and `persistent_op_call_aborts` fails.

The TLA+ controls of P4 are the four Unsafe configurations of Table 37 and the two Apalache Error controls of Table 38.

### 11.6 Property-based tests

The 76 properties of `rholang/tests/reified_p4_props.rs` run the real code of P4.
A pure property and a property over the in-memory agent run 64 cases.
A property that evaluates deploys on a Rholang runtime runs 16 cases.
Every configuration fixes the seed `0x0E0D_2026_1005_4E71` and sets `failure_persistence: None`, and the runtime configuration limits the shrink to 64 iterations (`reified_p4_props.rs:165-190`).
So a run has the same cases on every host, and it writes nothing to the source tree.
Retired by [decision 90](decision-register.md#decision-90): the commit history holds the 3 properties of `rholang/tests/reified_legacy_charges.rs` (section [11.14](#1114-legacy-charges-of-decision-45)), and the file has no test now.

*Table 40. The 81 properties of phase P4 in the invariant map.*

| Group | Properties | Location | Covers |
|---|---|---|---|
| Namespace | `prop_kind_byte_injective` to `prop_canonical_inner_bytes_respects_par_eq` (11) | `reified_p4_props.rs:604-1037` | Q1 to Q11 |
| Record envelopes | `prop_datum_envelope_roundtrip` to `prop_envelope_unknown_version_rejected` (8) | `reified_p4_props.rs:1489-1896` | Q12 to Q19 |
| Counters | `prop_check1_restatement_matches_merger` (`reified_p4_props.rs:2157`) and `prop_queue_writes_race_on_counter` to `prop_counter_free_peek_admits_write_skew` (8) | `reified_p4_props.rs:5444-5886` | Q20 to Q28 |
| Queue | `prop_queue_candidates_head_only` to `prop_legacy_scan_breaks_head_blocks` (9) | `reified_p4_props.rs:3042-3493` | Q29 to Q37, and U10 for `prop_queue_loop_bounded` |
| References and routing | `prop_classify_space_ref_total` to `prop_use_wrapper_restores_ctx` (9) | `reified_p4_props.rs:6251-6554` | Q38 to Q46 |
| Factories | `prop_family_index_bijective` to `prop_space_already_exists_is_deterministic_abort` (8) | `reified_p4_props.rs:6778-7189` | Q48 to Q55 |
| TLA+ invariants | `prop_queue_no_pending_match_any_schedule` to `prop_handle_calls_merge_like_contracts` (8) | `reified_p4_props.rs:7447-8060` | U1 to U8, and U12 |
| Leaf extras | `prop_handle_dispatch_total`, `prop_get_space_agent_returns_family_capability`, `prop_qualifier_parse_roundtrip`, `prop_prepare_commit_atomic` (4) | `reified_p4_props.rs:8495-8784` | Q47 to Q51, Q55 |
| Re-entry (decision 43) | `prop_queue_reissue_keeps_first_round_ord` to `prop_queue_persistent_reissue_charged_once` (8) | `reified_p4_props.rs:3799-4390` | Q68 to Q77, U1 to U3, and U9 to U12 |
| Peek re-store (decision 45) | `prop_queue_restore_realizes_plan` (1) | `reified_p4_props.rs:4626` | Q78 |
| Native execution | `reified_native_play_runs_a_space_deploy`, `reified_native_replay_reproduces_a_space_deploy`, `reified_native_host_program_plays_and_replays_unchanged` (3) | `reified_native_fail_closed.rs:298-344` | Q67 |
| I-20 | `former_marker_tuple_is_ordinary` (`reified_marker_recognition.rs:776`), `reified_encoding_roundtrip` (`reified_encoding.rs:138`), `reified_decode_commutes_with_substitution` (`reified_marker_recognition.rs:1243`) (3) | Two test files of P2 | Q56 to Q58 |

*Table 41. The 11 witness tests of phase P4.*

| Test | Location | Covers |
|---|---|---|
| `space_already_exists_aborts` | `reified/factory.rs:199` | Q55 |
| `persistent_sends_abort_on_every_call_op_and_every_handle` | `reified/system_channels.rs:878` | Q54 |
| `forged_channels_route_to_the_context_space` | `reified/route.rs:336` | Q42 |
| `agent_tagged_names_route_to_the_agent` | `reified/route.rs:365` | Q42 |
| `space_names_route_intrinsically` | `reified/route.rs:322` | Q43 |
| `ordinary_unforgeable_names_route_to_the_default_space` | `reified/route.rs:455` | Q45 |
| `handle_under_a_bundle_without_write_flag_is_not_writable` | `reified/scope.rs:241` | Q39 |
| `other_reified_ids_are_not_space_refs_and_other_values_are_agents` | `reified/scope.rs:255` | Q40 |
| `wrap_body_restores_the_context_as_a_use_tuple` | `reified/scope.rs:300` | Q46 |
| `space_queue_peek_restores_the_head_record` | `spaces/generic.rs:6333` | Q78 |
| `space_queue_peek_of_a_persistent_record_restores_nothing` | `spaces/generic.rs:6406` | Q78 |

After [decision 46](decision-register.md#decision-46), the invariant-map checker printed `invariant-map: PASS=213 FAIL=0 MISSING=0 PENDING=0` for the phase `P4`, and `PASS=333` for all phases (`target/verification/reified-rspaces/d46/invariant-map-p4.log`, `invariant-map-all.log`).
The P4 entries of the map have the test status `required`, because every P4 test exists and passes.
The model-map checker printed `model-map: PASS=187 FAIL=0 PENDING=0` for the P1 map and `model-map: PASS=442 FAIL=0 PENDING=0` for the P4 map (`model-map-p1.log`, `model-map-p4.log` of the same directory).

### 11.7 Integration suites

Table 42 gives the P4 suites, with the exact counts of the last host run.
Each run printed `test result: ok` with 0 failures (`target/verification/reified-rspaces/d45/option-p-gates/`).

*Table 42. The integration suites of P4.*

| Suite | Tests | Subject |
|---|---|---|
| `models/tests/space_factory_urn.rs` | 6 | URN forms, aliases, the constructor, the qualifier matrix, and the family indices |
| `rholang/tests/reified_factory.rs` | 14 | Private channels, the creation records, the factory gates, `assertEqual`, `getSpaceAgent`, fixed arities, and persistent sends |
| `rholang/tests/reified_handle.rs` | 12 | The five methods, typed replies, the drop rule, the bare-handle rule, dangling handles, and persistent sends |
| `rholang/tests/reified_queue.rs` | 22 | Head-only delivery, the counters, the order envelope, re-issues and re-entries, divergent pairs, observer parity, the rejected joins, queries, and params, dangling names, the meta channels, and item 19 |
| `rholang/tests/reified_queue_replay.rs` | 7 of P4 | Play and replay equality with handle calls, peeks, and parked waiters, a typed divergence, reporting, and the two legacy tests of section [11.14](#1114-legacy-charges-of-decision-45) |
| `rholang/tests/reified_queue_restart.rs` | 2 | Orders and handles across a restart and a replay |
| `rholang/tests/reified_routing.rs` | 15 | The routing classes and rules, the use closure, R7, a reset, the agent gate, ordinary programs, and the unwrap of handles |
| `rholang/tests/reified_merge.rs` | 11 | Nine counter races and chains, and the two checks of item 18 |
| `rholang/tests/reified_queue_source.rs` | 1 | A source program end to end |
| `rholang/tests/reified_p4_props.rs` | 78 | The properties of section [11.6](#116-property-based-tests) and of decisions 43 and 45 |
| `rholang/tests/reified_p4_smoke.rs` | 1 | A smoke test of play and replay |
| `rholang/tests/reified_native_fail_closed.rs` | 3 | Native play and native replay of a space deploy and of a host program (section [11.11](#1111-native-execution-of-decisions-46-and-47)) |
| `rholang/tests/reified_legacy_charges.rs` | 3 | The legacy charges of Option P against `ChargingRSpace` and in replay (section [11.14](#1114-legacy-charges-of-decision-45)) |

The suite `reified_queue_replay.rs` also holds `space_queue_out_of_phlo_sweep_replays_equal`, the regression test of the [replay finding](findings/space-replay-out-of-phlo.md), so its last run printed 8 tests.

At the P4 milestone, the P4 modules held 198 unit tests: 191 in `rholang/src/rust/interpreter/reified/` and `spaces/`, and 7 in `models/src/rust/space_factory_urn.rs`.
Two of them came with the merge of [decision 44](decision-register.md#decision-44) (section [8.8](#88-the-merge-of-featurecost-accounted-rho)).
[Decision 42](decision-register.md#decision-42) replaced four unit tests that pinned the old meter and added eight (section [11.10](#1110-metering-of-decision-42)).
[Decision 43](decision-register.md#decision-43) added eight unit tests of the re-entry (section [11.12](#1112-re-entry-of-decision-43)), and decision 45 added ten.
At the P4 milestone, the library run of `rholang` printed `test result: ok. 1660 passed; 0 failed; 3 ignored`, with the 166 P4 tests of that time (`gate-rholang-lib.log` of the same directory).
The suites of ordinary execution of section 8 also passed in the same run.

### 11.8 Checklist items, footprint, and completeness

**Items 18 and 19.** At the milestone `p4`, the scheduled checks of Table 21 are active, and the footprint checks of P1 and the P2 recognition tests are retired.

*Table 43. The checks of items 18 and 19 at the milestone p4.*

| # | Item | Check | Assertion |
|---|---|---|---|
| 18 | No synthesized multi-channel join | `reified_handle_cross_block_merge_no_conflict` (`reified_merge.rs:491`) and its control `reified_handle_cross_block_merge_join_handle_conflicts` (`reified_merge.rs:547`), step `reified-merge` | Handle calls on disjoint collections merge like contract calls. A join of the handle with a descriptor channel makes every pair of calls conflict. |
| 19 | Namespaced channels never mergeable | `reified_namespaced_channels_never_mergeable` (`reified_queue.rs:1511`), step `reified-queue` | A tuple channel with a mergeable tag routes to the space inside a `use` block, and only the control channel outside is mergeable. No channel with the tag `0xE0` is mergeable. |

The checklist checker printed `consensus-checklist (milestone p4): ITEMS=22 CHECKS=118 PASS=112 FAIL=0 SCHEDULED=1 RETIRED=5` (`target/verification/reified-rspaces/p4/fx-c/gate-consensus-checklist-p4.log`).
The scheduled check is the P7 sweep test of item 20.

**The footprint policy `p4`.** The policy extends the policy `campaign`, so every other base file stays unchanged.
It holds one cumulative edit for each base file that P1, P2, and P4 change, such as the hook lines of `reduce.rs` and `rho_runtime.rs`.
Each new file must be an exact path of its list `allowed_new_files`.
The check passes with `footprint policy p4: checked <n> files, 0 violations`.

**The completeness phase `p4`.** The phase lists the 35 P4 sources, 76 entry points, 13 test files, and 2 property files.
`check-complete.py --phase p4` finds each entry point and no forbidden token, and it printed `complete phase p4: 242401 checks, 0 findings` (`target/verification/reified-rspaces/p4/pc/gate-complete-p4.log`).
The production scan printed `complete production scan: 826 files, 0 findings`.

### 11.9 Running the P4 checks

To run the P4 checks, do these steps from the repository root, after the preparation of section [10.1](#101-preparation):

1. Run `scripts/check-reified-rspaces-proofs.sh` and `scripts/check-reified-rspaces-tla-invariants.sh`.
2. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P4`.
3. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p4.json`.
4. Run `python3 scripts/verify-reified/check-complete.py --phase p4` and `check-complete.py --production-scan`.
5. Run `python3 scripts/verify-reified/check-footprint.py --policy p4`.
6. Run `python3 scripts/verify-reified/check-consensus-checklist.py --milestone p4`.
7. Run `cargo test -p rholang --test <suite>` for each `rholang` suite of Table 42.
8. Run `cargo test -p models --test space_factory_urn` and `cargo test -p rholang --lib`.
9. Run `python3 scripts/verify-reified/doc_lint.py` and `docs/rspace/reified-rspaces/diagrams/render.sh --check`.

Run each cargo command under the resource limits of section [10.3](#103-rust-suites), and write its log under `target/`.

### 11.10 Metering of decision 42

Retired by [decision 89](decision-register.md#decision-89) and [decision 96](decision-register.md#decision-96): DR-131 of the base removed host work, and merge 2 deleted `AgentReadCoverage.v`.
This section, with Tables 44, 45 and 46, records the last state before that removal.

[Decision 42](decision-register.md#decision-42) aligned the host work of the queue agent with DR-88 of `feature/cost-accounted-rho`.
The agent reserved each of its own reads and copies on the meter of the job before it made them.
It prepaid the work of the outcome at staging.
The module `formal/rocq/reified_rspaces/theories/AgentReadCoverage.v` restated the metering rule of that branch.
The rule was prefix coverage: every prefix of a run read at most the units that the same prefix had reserved.

```math
\forall\, p, s.\; t = p \mathbin{+\!\!+} s \;\Longrightarrow\; \sum_{e \in p} \mathrm{read}(e) \;\le\; \sum_{e \in p} \mathrm{reserved}(e)
```

Here $`t`$ is the event list of one operation, $`p`$ is a prefix of $`t`$, and $`\mathrm{read}`$ and $`\mathrm{reserved}`$ give the units of one event.
The module proved the 8 headlines of Table 44, with no axiom.
The gate run printed `PASS headlines AgentReadCoverage: 8 x 'Closed under the global context'`, and `rocqchk` reported `Axioms <none>` (`target/verification/reified-rspaces/d42/proofs.log`).

*Table 44. The headlines of AgentReadCoverage.v.*

| Id | Headline | Claim |
|---|---|---|
| Q59 | `operation_trace_covered` | Every collection operation satisfies prefix coverage, and the reads of the outcome after the commit are prepaid. |
| Q60 | `reservations_precede_commit` | The work after the commit reserves nothing. |
| Q61 | `cut_rejects_before_commit` | A staged reservation exceeds every budget below the reservations of the operation, so the operation fails before the commit. |
| Q62 | `scan_charge_permutation_invariant` | The charge of a head scan does not depend on the list order of its side. |
| Q63 | `operation_charge_permutation_invariant` | The charge of an operation does not depend on the list order of the staged view. |
| Q64 | `scan_charge_independent_of_unread_payloads` | The payloads that a scan does not copy do not change its charge. |
| Q65 | `p4_scan_covered_only_if_free` | Negative control: the P4 scan satisfies the rule only when its own work is zero. |
| Q66 | `unprepaid_trace_uncovered` | Negative control: without the prepaid reservations, the outcome after the commit breaks the rule. |

Table 45 gives the five mutants of the module.
Each mutant reverted one part of the rule, and the gate required that it failed in the expected declaration.

*Table 45. The Rocq mutants of decision 42.*

| Id | What the mutant changes | Must fail in |
|---|---|---|
| `arc-read-before-reserve` | A step reads before it reserves, as the P4 code copied first. | `step_covered` |
| `arc-unwrap-not-prepaid` | A fired round reserves nothing for the decode of its continuation. | `round_staged_totals` |
| `arc-outcome-not-prepaid` | The operation does not prepay the buffer of the outcome. | `staged_totals` |
| `arc-outcome-reserves-after-commit` | The outcome reserves its buffer after the commit. | `operation_trace_covered` |
| `arc-scan-copies-every-entry` | A scan copies every entry instead of the head only. | `scan_reserved` |

Table 46 gives the tests of decision 42.
The properties ran 64 cases each with the seed of section [11.6](#116-property-based-tests).

*Table 46. The tests of decision 42.*

| Test | Location | What it checks |
|---|---|---|
| `prop_agent_reservation_cut_rejects_without_effect` | line 4589 of `reified_p4_props.rs` in commit `71c10078c` | The exact usage of an operation commits. One unit less in any charged dimension fails with `HostWorkRejected`, logs no event, and leaves the collection unchanged (Q59 to Q61, Q66). |
| `prop_agent_charge_independent_of_unread_payloads` | line 4640 of `reified_p4_props.rs` in commit `71c10078c` | Padding of up to 4 KiB on the entries that an operation does not meet leaves its usage unchanged (Q64). |
| `prop_agent_reserves_its_own_work_beyond_the_matcher` | line 4705 of `reified_p4_props.rs` in commit `71c10078c` | A forwarding meter records the reservations of the matcher, and the agent reserves more in each charged dimension (Q65). |
| `prop_queue_plan_permutation_invariant` | `reified_p4_props.rs:3441` | Two list orders of one collection give equal usage in every dimension (Q62, Q63). |
| `prop_queue_candidates_head_only` | `reified_p4_props.rs:3042` | A counting matcher bounds the matcher calls, because no charge counts them now, and the usage of `SearchCandidates` is zero. |
| `scan_meter_maps_amounts_to_the_branch_dimensions` | line 358 of `reified/costs.rs` in commit `71c10078c` | A reservation charges VerificationOperations, VerificationBytes, and SearchStateBytes, and no other dimension. |
| `scan_meter_accepts_exact_credit_and_rejects_each_smaller_dimension` | line 432 of `reified/costs.rs` in commit `71c10078c` | The exact credit suffices, and one unit less in any dimension rejects. |
| `scan_meter_copy_equals_clone_backing_copy_and_cleanup` | line 461 of `reified/costs.rs` in commit `71c10078c` | A reserved copy charges the triple of the copy walk of the branch (Q59). |
| `scan_meter_skips_walks_without_a_budget` | line 495 of `reified/costs.rs` in commit `71c10078c` | Without a budget, every reservation passes, and a metered encode gives the bytes of bincode. |
| `metered_matching_reserves_on_the_branch_dimensions` | line 517 of `reified/costs.rs` in commit `71c10078c` | The metered matcher charges the three dimensions and no `SearchCandidates`. |
| `space_matching_reserves_only_what_the_matcher_reads` | line 251 of `spaces/matching.rs` in commit `71c10078c` | `bind` adds nothing to the reservations of the matcher, and an unguarded `admits` charges one operation, whatever the size of the body (Q59). |
| `legacy_mapping_dropped_operations_and_backing` | line 302 of `spaces/matching.rs` in commit `71c10078c` | Negative control: the old mapping of the meter kept only the scanned bytes of the matcher. |
| `space_counter_bump_reserves_its_work_on_the_branch_dimensions` | line 721 of `spaces/counter.rs` in commit `71c10078c` | A bump charges the three dimensions and no `SearchCandidates`, and a zero budget rejects it. |
| `space_counter_bump_cut_budget_rejects_without_effect` | line 745 of `spaces/counter.rs` in commit `71c10078c` | A cut budget rejects a bump before its commit, with no event and no change of the counters (Q61). |

Merge 1 of [decision 89](decision-register.md#decision-89) removed the tests whose rows cite commit `71c10078c`.

Decision 42 changed no state, no event, and no outcome of an operation.
So the models of sections [11.3](#113-rocq-models-of-p4) and [11.4](#114-tla-models-of-p4) did not change.
The suites of Table 42 passed with their earlier assertions.

### 11.11 Native execution of decisions 46 and 47

[Decision 46](decision-register.md#decision-46) made spaces fail closed in native execution: native play and native replay rejected the first space operation of a deploy with `SpacesUnsupportedInNativeExecution`.
[Decision 47](decision-register.md#decision-47) replaces that rule, and native play and native replay now run spaces.
Native play stages and commits a space operation with the metered reads of the substrate.
Native replay runs each staged operation against its journal row through the native backend of the native replay session.
Section [13](#13-decision-47-spaces-in-native-execution) verifies the native backend, the view charges, and the scheduling.

The headline Q67, `native_execution_runs_spaces` of `SpaceRefs.v`, states the availability rule of decision 47.
Native play runs a space entry as legacy execution runs it, and a bound native replay runtime runs it as native play.
A native replay runtime that is not bound yet, and a detached runtime, stage nothing and fail with `RuntimeUnavailable`.
The headline `native_execution_fails_closed` of decision 46 stays in `SpaceRefs.v` as a comment.

*Table 47. The Rocq mutants of decision 47.*

| Id | What the mutant changes | Must fail in |
|---|---|---|
| `sr-native-play-rejects-spaces` | A host runtime rejects space jobs in native play, as decision 46 did. | `native_execution_runs_spaces` |
| `sr-unbound-native-replay-runs` | A native replay runtime runs space jobs before its environment binds it. | `native_execution_runs_spaces` |

The mutant of decision 46, `sr-native-play-runs-spaces`, is retired with its headline, because it states the rule of decision 47.

*Table 48. The tests of native execution.*

| Test | Location | What it checks |
|---|---|---|
| `reified_native_play_runs_a_space_deploy` | `reified_native_fail_closed.rs:298` | A native play of a factory call runs without an error and stores the records of the config and of the space counter (Q67). |
| `reified_native_replay_reproduces_a_space_deploy` | `reified_native_fail_closed.rs:316` | The native replay environment replays the play journal: no error, a complete journal, the phlo usage of play, equal authority events and byte observations, and the post-state root of play (Q67). |
| `reified_native_host_program_plays_and_replays_unchanged` | `reified_native_fail_closed.rs:344` | A program without spaces plays and replays natively without an error, with a complete journal, equal usage and the post-state root of play (Q67). |
| `native_replay_runtime_fails_closed` | `reified/runtime.rs:707` | A native replay runtime that is not bound yet fails every space entry with `RuntimeUnavailable`. |
| `native_replay_runtime_binds_once_and_resets_its_scope` | `reified/runtime.rs:725` | The environment binds a native replay runtime once, and its evaluation scope resets the committed parents of its store. |
| `host_runtime_is_available_outside_native_execution` | `reified/runtime.rs` | A host runtime runs space jobs when its budget runs no native deploy. Retired by [decision 90](decision-register.md#decision-90) (C6), and the two tests below restate it. |
| `host_runtime_fails_closed_outside_native_execution` | `reified/runtime.rs:767` | A host runtime whose budget runs no native deploy fails every space entry with `RuntimeUnavailable`. Added by decision 90 (C6). |
| `host_runtime_is_available_in_native_execution` | `reified/runtime.rs:783` | A host runtime runs space jobs when its budget runs a native deploy. Added by decision 90 (C6). |

**The hazard of decision 46.** A run of the suite with the guard of `ReifiedRuntime::host` removed and without a native backend (`target/verification/reified-rspaces/d46/mutant-no-native-guard.log`) shows why decision 46 failed closed.
Native play then ran the space operation without an error, and native replay failed with `native replay has incomplete operations`.
Decision 47 removes the guard and adds the native backend in one change, so native replay replays every journal row of native play.

### 11.12 Re-entry of decision 43

[Decision 43](decision-register.md#decision-43) makes a re-issued persistent operation keep the order of its first round.
The element re-enters at its place.
It is at the head of its side when that side is empty or its order precedes the head.
Otherwise it rests behind the head and fires nothing.
`operation_ord` (`spaces/generic.rs:3637-3654`) checks the kept order against the counter.
`Cx::at_head` (`spaces/generic.rs:2127-2146`) places the element, and `QueueDiscipline::precedes` (`spaces/disciplines/queue.rs:61-63`) compares two orders.

`HeadOnlyDisciplines.v` adds the 10 headlines of Table 49, with no axiom.
The module defines the elements in flight $`F`$ and the re-entry plans.
It also defines the well-formedness $`\mathrm{wf}'`$ of a collection with its elements in flight, and the shadow form of INV:

```math
\mathrm{SHADOW}(R, W, F) \iff \mathrm{INV}(R, W) \;\lor\; \exists f \in F.\ \mathit{ord}(f) < \mathit{ord}\bigl(\mathrm{head}(X_f)\bigr)
```

Here $`X_f`$ is the side of the element $`f`$.
The module compiles in 6 s, prints `Closed under the global context` for all 19 headlines, and `rocqchk` reports `Axioms <none>`.

*Table 49. The headlines of decision 43 in HeadOnlyDisciplines.v.*

| Id | Headline | Claim |
|---|---|---|
| Q68 | `persistent_reentry_never_spent` (`HeadOnlyDisciplines.v:2346`) | A re-entry never spends a persistent element. It re-issues again, or it ends stored or parked at its place. |
| Q69 | `queue_reissue_keeps_ord` (`HeadOnlyDisciplines.v:2377`) | A re-issued persistent element keeps the order of its first round, and its round bumps the counter by one and keeps $`\mathrm{wf}'`$. |
| Q70 | `queue_reentry_preserves_shadow_inv` (`HeadOnlyDisciplines.v:2716`) | Every fresh operation and every re-entry keeps $`\mathrm{wf}'`$ and SHADOW. |
| Q71 | `queue_quiescent_inv` (`HeadOnlyDisciplines.v:2785`) | SHADOW with no element in flight is INV, and every run of rounds keeps SHADOW and has INV whenever no element is in flight. |
| Q72 | `queue_fifo_with_reentries` (`HeadOnlyDisciplines.v:2950`) | Over runs with re-entries, the records that are not persistent leave in increasing order, each older than every such record that stays. |
| Q73 | `queue_head_blocks_reentry` (`HeadOnlyDisciplines.v:3025`) | A re-entry behind an older head rests at its place and fires nothing, and a fire meets the head of the other side. |
| Q74 | `queue_reentry_loop_bounded_or_reissues` (`HeadOnlyDisciplines.v:3093`) | A re-entry stages at most `FIRE_ROUND_CAP` fires, and a re-issue carries the first order exactly for a persistent element. |
| Q75 | `queue_reentry_permutation_invariant` (`HeadOnlyDisciplines.v:3153`) | A re-entry depends on the entries of the collection, not on their list order. |
| Q76 | `fresh_ord_reissue_loses_first_round_place` (`HeadOnlyDisciplines.v:3507`) | Negative control C0: with a fresh order, a re-issued persistent element rests behind a younger record. |
| Q77 | `nonpersistent_first_ord_reentry_breaks_quiescent_inv` (`HeadOnlyDisciplines.v:3560`) | Negative control C1: an element that is not persistent and keeps its order leaves a pending match with nothing in flight. |

Two proof strategies failed, and the module header records them.
An `injection` or `inversion` on an equation of `Some (offer_loop ...)` ran out of memory, so the proofs use the lemmas `some_injective` and `triple_injective` instead.
A lemma that unfolds SHADOW over the concrete loop never finished its `Qed`, so the lemmas `offer_end_shadow` and `receive_end_shadow` take the outcome as a variable.

*Table 50. The Rocq mutants of decision 43.*

| Id | What the mutant changes | Must fail in |
|---|---|---|
| `ho-reentry-fresh-ord` | A re-issued persistent operation takes the order of its bump. | `queue_reissue_keeps_ord` |
| `ho-reentry-ignores-head` | A re-entered element is at the head whatever the order of the head. | `reenter_offer_shadow`, `queue_reentry_preserves_shadow_inv` |
| `ho-nonpersistent-keeps-ord` | A re-issued element that is not persistent keeps its first order. | `queue_quiescent_inv` |

`HeadOnlyDiscipline.tla` models the re-entry with `Reissues = TRUE`, and Table 33 lists its invariants.
The gate run of decision 43 printed `reified-rspaces tla: PASS=135 FAIL=0 SKIP=0` (`target/verification/reified-rspaces/d43/tla-gate.log`).

*Table 51. The TLA+ checks of decision 43.*

| Check | Configuration | Result |
|---|---|---|
| Safe | `MC_HeadOnlyDiscipline_Reissue.cfg`, `MaxOps=6` | 3,473,357 states, depth 7, no violation of the eight invariants or of `HeadIndInv` |
| Unsafe C0 | `ReissueFreshOrdUnsafe.cfg` | Refutes exactly `IntroducedOnce`, and the complement explores 3,524,808 states |
| Unsafe re-entry | `ReentryAtHeadUnsafe.cfg`, `MaxOps=7` | Refutes exactly `FifoOrder`, and the complement explores 44,207,717 states |
| Unsafe C1 | `NonPersistentFirstOrdUnsafe.cfg` | Refutes exactly `QuiescentNoPendingMatch`, and the complement explores 3,486,737 states |
| Apalache BASE | `MC_HeadOnlyDiscipline_Reissue_IndBase_Apalache.cfg`, `MaxOps=7` | `NoError` |
| Apalache STEP | `MC_HeadOnlyDiscipline_Reissue_IndStep_Apalache.cfg`, `MaxOps=7` | `NoError` |

Four claims of the design changed in the model, and the header of the module records each reason.
`ShadowedNoPendingMatch` holds only while an element is in flight, so it does not repeat `QuiescentNoPendingMatch`.
`ReissueKeepsOrd` states the carried order and `IntroducedOnce` states the rounds, so one control cannot break both.
`FifoOrder` states the fire order of each side, and `LeaveOrder` keeps the leave order.
The control of the re-entry fires out of order only when the other side holds at most one entry, so it breaks no other invariant.

Table 52 gives the tests of decision 43.
The properties run 64 cases each with the seed of section [11.6](#116-property-based-tests), and `prop_queue_persistent_reissue_charged_once` runs 16 cases on a runtime.

*Table 52. The tests of decision 43.*

| Test | Location | What it checks |
|---|---|---|
| `space_queue_divergent_pairs_reissue_after_one_round` | `spaces/generic.rs:6492` | A divergent pair re-issues with the order of its first round in every round, on both sides, and each round bumps the counter. |
| `space_queue_round_cap_reissues_the_rest` | `spaces/generic.rs:6549` | A capped send and a capped receive re-issue with the order of their first round, and the rest rests at that order. |
| `space_queue_reissue_keeps_the_first_round_ord_and_identity` | `spaces/generic.rs:6664` | Every round of a capped persistent send stages the same record, so every produce event on the data channel is equal (Q69). |
| `space_queue_reissue_reenters_ahead_of_younger_records` | `spaces/generic.rs:6705` | A younger datum stored between two rounds stays behind the re-entry, which fires the head waiter. |
| `space_queue_reissue_stores_behind_an_older_reentry` | `spaces/generic.rs:6736` | A re-entry that finds an older entry at the head of its side rests at its place and fires nothing (Q73). |
| `space_queue_shadowed_pair_resolves_at_reentry` | `spaces/generic.rs:6776` | Between two rounds the heads match while the send in flight precedes the head record, and the next round resolves the pair (Q70). |
| `space_queue_nonpersistent_reissue_takes_a_fresh_ord` | `spaces/generic.rs:6821` | A datum that is not persistent re-issues with no order and joins the tail at its new order (Q77). |
| `space_queue_reissued_receive_keeps_its_first_round_ord` | `spaces/generic.rs:6856` | A capped persistent receive re-enters ahead of a younger waiter and parks at its first order. |
| `space_queue_reentry_rejects_an_inconsistent_order` | `spaces/generic.rs:6890` | A kept order outside the orders of the counter, or equal to the order of a stored entry, fails with `Inconsistent` and changes nothing. |
| `space_native_persistent_retry_rows` | `rholang/tests/reified_native_spaces.rs:320` | Play records the re-offer of a persistent element as a retry, a staged space produce links to the retry, and native replay reproduces the play. |
| `space_queue_reissue_persistent_send` | `reified_queue.rs:683` | In a deploy, a capped persistent send rests at its first order, and its produce events on the data channel are equal. |
| `space_queue_reissue_reenters_ahead_of_younger_records` | `reified_queue.rs:754` | In a deploy, a body of the first round sends a younger datum, and the second round re-enters ahead of it and fires the head waiter. |
| `space_queue_reissue_keeps_one_produce_identity` | `reified_queue.rs:821` | A capped persistent send has one introduction row for its one identity, and every observed event has its row. |
| `space_queue_divergent_pair_exhausts_phlo` | `reified_queue.rs:928` | A divergent pair repeats one produce identity and one COMM, and the counter bumps of its rounds spend the phlo. |
| `prop_queue_loop_bounded` | `reified_p4_props.rs:3325` | A re-issue carries the first order exactly when the operation is persistent (Q74). |
| `prop_queue_reissue_keeps_first_round_ord` | `reified_p4_props.rs:3799` | In runs with re-entries between other operations, every re-issue keeps the first order of a persistent element, every step bumps the counter once, and $`\mathrm{wf}'`$ holds (Q68, Q69). |
| `prop_queue_shadow_invariant_with_inflight` | `reified_p4_props.rs:3848` | After every step of a run with re-entries SHADOW holds, and a step with no persistent element in flight leaves no pending match (Q70, Q71). |
| `prop_queue_fifo_with_reentries` | `reified_p4_props.rs:3890` | In runs with re-entries, the records that are not persistent leave in increasing order, each older than every such record that stays (Q72). |
| `prop_queue_nonpersistent_reissue_fresh_ord` | `reified_p4_props.rs:3950` | A send that fires 64 or more peek waiters re-issues unchanged, and its re-entry stores at most its record at the order of its new bump (Q77). |
| `prop_queue_reentry_head_blocks` | `reified_p4_props.rs:4113` | A re-entry behind an older head of its side fires nothing and rests at its kept order, and a fire meets the head of the other side (Q73, Q74). |
| `prop_queue_reentry_permutation_invariant` | `reified_p4_props.rs:4196` | Two list orders of one collection give the same re-entry: outcomes, events and entries (Q75). Changed by [decision 89](decision-register.md#decision-89): before, the property also compared the host work. |
| `prop_fresh_ord_reissue_loses_first_round_place` | `reified_p4_props.rs:4288` | The kept order re-enters ahead of a younger datum and fires the persistent waiter again, and a fresh order rests behind it and fires nothing (Q76). |
| `prop_queue_persistent_reissue_charged_once` | `reified_p4_props.rs:4374` | On a runtime, a persistent send or receive that re-issues has one data-channel identity and one introduction row, and it rests at its first order (Q69). |

Each property must fail when the rule that it checks is broken.
The script `.reified-rspaces-work/d43/run_mutants.py` applies five mutants to `spaces/generic.rs`, runs the unit tests of the agent and the P4 properties, and restores the file.
Each mutant made at least one of its expected tests fail (`target/verification/reified-rspaces/d43/mutants-2.log` and `mutants-3.log`).

*Table 53. The Rust mutants of decision 43.*

| Mutant | What it breaks | Tests that fail |
|---|---|---|
| `fresh-ord-reissue` | A persistent re-issue carries no order (C0). | `prop_queue_reissue_keeps_first_round_ord`, `prop_queue_loop_bounded`, `prop_queue_persistent_reissue_charged_once`, `prop_fresh_ord_reissue_loses_first_round_place`, and 8 unit tests |
| `reentry-joins-the-tail` | A re-entry ignores its kept order and joins the tail. | `prop_queue_shadow_invariant_with_inflight`, `prop_fresh_ord_reissue_loses_first_round_place`, and 5 unit tests |
| `reentry-ignores-head` | A re-entry fires from the head even behind an older head. | `prop_queue_reentry_head_blocks`, `space_queue_reissue_stores_behind_an_older_reentry` |
| `reentry-head-by-list-position` | A re-entry compares its order with the first entry of the list. | `prop_queue_reentry_permutation_invariant` |
| `nonpersistent-keeps-ord` | A re-issue that is not persistent keeps its order (C1). | `prop_queue_nonpersistent_reissue_fresh_ord`, `space_queue_nonpersistent_reissue_takes_a_fresh_ord` |

**Charges.** A re-issued persistent element stages one record in every round.
So the accounting registers its introduction once in each deploy, as the host does for a persistent produce that it produces again.
Each round pays its counter bump.
A divergent pair also repeats one COMM identity, so each later round pays only its bump.
The pair still ends when the phlo runs out.

### 11.13 Peek re-store of decision 45

[Decision 45](decision-register.md#decision-45) (Rule E) makes a peek fire on a space remove what the host removes.
The substrate keeps no record for a peek, also not the stored candidates of a produce-side peek join.
`check_peeks` (`rspace++/src/rspace/space_store_handle.rs:1583-1598`) only admits the peek set, and `removed_records` (`rspace++/src/rspace/space_store_handle.rs:1642-1658`) returns every stored non-persistent candidate of a fire.
`fired_receipt` (`rspace++/src/rspace/space_store_handle.rs:4105-4131`) keeps the persist flags of the host's `wrap_result`.
The play and replay backends always call `remove_matched_datum_and_join` or `store_persistent_data`.

The agent then makes a [re-store](glossary.md#re-store).
`receive_head` copies a peeked head record that is not persistent (`rholang/src/rust/interpreter/spaces/generic.rs:3533-3538`).
Right after the fire, `Discipline::restore` and its default `Cx::restore` (`rholang/src/rust/interpreter/spaces/generic.rs:1010-1017`, `2400-2414`) stage a produce of the same record bytes with the outcome Store and `persist = false`.
`Introduction::for_record` (`rholang/src/rust/interpreter/spaces/record.rs:1515-1538`) gives the re-store the cost authority of the record, as `produce_peeks` does.
The re-store bumps no counter, and the record keeps its envelope, its order, and its place at the head.

The substrate change and the re-store land in one commit.
The hot store does not deduplicate data, so a re-store over the old substrate would store a second copy.
A removal without the re-store would lose the record.

The P4 queue has no joins.
A peek receive fires only when no waiter is queued, so the plain Store of the re-store is exact.
The substrate tests found that a re-store in a produce-side peek join can fire another waiter, in 2 of 24 generated runs.
So P5 must offer such a re-store through the produce plan.

*Table 54. The Rocq results of decision 45.*

| Id | Headline | Claim |
|---|---|---|
| H2 | `commit_state_eq_host` (`EventCorrelation.v:5576`) | The committed store equals the host store, with no premise on peeks. |
| H11 | `peek_reproduces_trace_eq_host` (`EventCorrelation.v:5853`) | A transaction with the re-stores right after a peek fire commits with the calls, events, status, bindings, and store of the host program, whose reducer sends the peeked data again. A fire never stores a datum, and the re-stores are exactly the sends of `produce_peeks`. |
| Q78 | `queue_restore_realizes_plan` (`HeadOnlyDisciplines.v:3406`) | For a consume, a produce, and a re-entry, the staged operations of the code, with the re-store, give the records of the logical plan under the substrate effects of Rule E, up to list order. |

`HeadOnlyDisciplines.v` also proves two computed counterexamples with no assumption.
In `restore_over_retention_duplicates` (`HeadOnlyDisciplines.v:3598`), the re-store over the old retention duplicates the peeked record.
In `removal_without_restore_loses_record` (`HeadOnlyDisciplines.v:3628`), the removal without the re-store loses it.
`EventCorrelation.v` keeps its 17 headlines, and `HeadOnlyDisciplines.v` now has 20.

*Table 55. The Rocq mutants of decision 45 in HeadOnlyDisciplines.v.*

| Id | What the mutant changes | Must fail in |
|---|---|---|
| `ho-restore-skipped` | The code stages no re-store after a peek fire of a record that is not persistent. | `restore_fire_step`, `queue_restore_realizes_plan` |
| `ho-peek-retains` | A peek fire keeps the records that it binds, as the retention before decision 45 did. | `restore_fire_step`, `queue_restore_realizes_plan` |
| `ho-restore-persistent` | The code also re-stores a peeked persistent record, which the fire keeps. | `restore_fire_step`, `queue_restore_realizes_plan` |

The three mutants of decision 45 in `EventCorrelation.v` are in Table 12: `ec-peek-retains`, `ec-restore-skipped`, and `ec-restore-wrong-identity`.

*Table 56. The tests of decision 45.*

| Test | Location | What it checks |
|---|---|---|
| `space_store_handle_peek_events_equal_host_and_restores` | `reified_space_store_handle.rs:671` | A peek and its re-store have the events, calls, contents, and root of the host, also with a produce-side peek and its re-offer. |
| `space_store_handle_peek_fires_replay_and_report` | `reified_space_store_handle.rs:2184` | A peek fire and its re-store replay and report from their play log, and the play log and root equal the HEAD program. |
| `space_store_handle_produce_peek_join_removes_stored_and_leaves_incoming_unstored` | `reified_space_store_handle.rs:3194` | A produce-side peek join removes its stored record and never stores its incoming datum. |
| `space_store_handle_peek_fire_receipt_flags` | `reified_space_store_handle.rs:3660` | Every result of a peek fire keeps the persist flag of the host. |
| `space_store_handle_peek_restore_equals_head_reproduce` | `reified_space_store_handle.rs:3809` | A peek and its re-stores equal the HEAD program in play, replay, and reporting: events, calls, counters, state, and root. |
| `space_store_handle_restore_without_removal_duplicates_record` | `reified_space_store_handle.rs:3890` | Control: Rule E leaves one copy, a re-store without the removal leaves two, and a removal without the re-store leaves none. |
| `prop_space_txn_peek_restore` | `reified_space_store_handle_props.rs:2040` | Generated peek runs with re-offers and re-stores equal the HEAD peek path exactly, and they replay and report (H5, H11, H12). |
| `space_store_handle_receipt_keeps_the_host_flags` | `space_store_handle.rs:5792` | The receipt keeps the flag of the host, and results that do not line up fail closed. |
| `space_queue_peek_restores_the_head_record` | `spaces/generic.rs:6333` | A queue peek logs the consume, the COMM, and the re-store, and the re-store has the identity of the first produce. |
| `space_queue_peek_restore_registers_the_record_authority` | `spaces/generic.rs:6366` | The re-store registers the authority of the record, and the peek registers its own. |
| `space_queue_peek_of_a_persistent_record_restores_nothing` | `spaces/generic.rs:6406` | A peek of a persistent record removes nothing and stores nothing again. |
| `space_queue_observer_parity` | `reified_queue.rs:1010` | In deploys, the space events of each queue step equal the host events of the same program, the re-store after a peek included. |
| `prop_queue_restore_realizes_plan` | `reified_p4_props.rs:4626` | Over runs that peek often, a peek keeps the records, its receipt keeps the persist flag, and the re-store follows the COMM with the identity of the record (Q78). |

The script `.reified-rspaces-work/d45/run_mutants.py` applies three mutants to `spaces/generic.rs`, runs the unit tests of the agent and the property `prop_queue_restore_realizes_plan`, and restores the file.
Each mutant made at least one of its expected tests fail (`target/verification/reified-rspaces/d45/mutants.log`).

*Table 57. The Rust mutants of decision 45.*

| Mutant | What it breaks | Tests that fail |
|---|---|---|
| `restore-skipped` | A peek fire of a record that is not persistent stages no re-store. | `prop_queue_restore_realizes_plan`, `space_queue_peek_restores_the_head_record`, `space_queue_peek_restore_registers_the_record_authority` |
| `restore-persistent-too` | A peek of a persistent record also stores the record again. | `prop_queue_restore_realizes_plan`, `space_queue_peek_of_a_persistent_record_restores_nothing` |
| `restore-with-peek-authority` | The re-store registers the authority of the peek, not of the record. | `space_queue_peek_restore_registers_the_record_authority` |

**Gate.** The gate of decision 45 built the workspace with no warning, and `cargo clippy -p rholang -p rspace_plus_plus --all-targets -- -D warnings` passes.
`cargo fmt --all -- --check` passes after three earlier test files of the campaign were formatted and 29 clippy findings in campaign tests were fixed.
The substrate suites, the agent and queue suites, the P4 properties, the ordinary regression, and both empty-state-hash tests of Casper pass.
The Rocq gate printed `reified-rspaces proofs: PASS=49 FAIL=0 SKIP=0`, with 113 closed headlines and 80 negative checks (`target/verification/reified-rspaces/d45/gates/proofs.log`).
The map checkers, the closure checks, the completeness phases, the document lint, and the render check pass (`target/verification/reified-rspaces/d45/gates/summary.txt`).

The audit `scripts/audit/check-rocq-line-refs.sh` reports 7 mismatches, all in Casper documents outside the campaign, and it reported the same 7 at the commit of decision 43.

**Charges.** A consume-side peek of a record that is not persistent now makes one more produce, as the host program does.
The accounting observer charges it as a new introduction of the record, with the record's own authority.
The legacy storage charges of `ChargingRSpace` follow in Option P of decision 45 (section [11.14](#1114-legacy-charges-of-decision-45)).

### 11.14 Legacy charges of decision 45

Retired by [decision 90](decision-register.md#decision-90): DR-134 of the base deleted the legacy meter, so the merge of `702496775` removed Option P, `LegacyCharges.v` and `reified/legacy_charges.rs`.
This section records the last state of Option P.

[Decision 45](decision-register.md#decision-45) (Option P) made each staged space operation of a legacy deploy pay the [legacy charges](glossary.md#legacy-charge) of its host call.
The [finding](findings/space-legacy-storage-charges.md) records the gap that Option P closed.
Section [N10 of the design](design.md#n10-legacy-charges) records the retirement, and [Rule SM-8a](specification.md#13-entries-and-operations) stated the rule.
This section gives the evidence: the Rocq module `LegacyCharges.v`, the TLA+ invariant `LegacyChargesFollowHost`, the tests, and the negative controls.

**The code.** `produce_charges` (`reified/legacy_charges.rs`) and `consume_charges` (`reified/legacy_charges.rs`) restate the pre-charge of `ChargingRSpace`.
They also restate the post-charges of its `handle_result`, and `fire_post` (`reified/legacy_charges.rs`) gives the post-charges of a fire in that order.

**The chain.** `LegacyChain::attach` (`reified/legacy_charges.rs`) puts three steps into the callback `before_observe` of operation $`i`$.
The steps are the carried post-charges of operation $`i-1`$, the registration of operation $`i`$, and the pre-charge of operation $`i`$.
`LegacyChain::finish` (`reified/legacy_charges.rs`) charges the post-charges of the last operation after the commit.
Every staging site of `spaces/generic.rs` and `spaces/counter.rs` stages through the chain, and each prepared job calls `finish` before its outcome.
Outside test code, only `LegacyChain` calls `txn.produce` and `txn.consume` in the P4 sources.

**The Rocq model.** `LegacyCharges.v` models one committed transaction of a legacy deploy with a metered budget.
The charges `pre` and `post` of an operation are section variables, so the theorems hold for all charges of all operations.
The model also leaves the cost values, the debit, and the acceptance of each registration and observer call abstract.
The status of a stop names its point: a registration, a pre-charge, an observer call, or a post-charge.
The property `prop_legacy_charges_equal_charging_rspace` ties the abstract charges to the code, because it compares them with the real `ChargingRSpace`.

*Table 58. The Rocq results of decision 45, Option P.*

| Id | Headline | Claim |
|---|---|---|
| Q79 | `legacy_rebracket_eq_host` | For every list of operations, budget, initial log, and call history, the space run makes the legacy log, remaining budget, status, calls, and applied operations of the host program. A stop at the pre-charge of operation $`i`$ applies the first $`i`$ operations, and a stop at a post-charge of operation $`i`$ applies the first $`i+1`$ operations. |
| Q80 | `legacy_replay_stops_with_play` | Replay stages the operations of play and pairs each operation whose body play applied. Then replay makes the legacy log, remaining budget, status, calls, and applied operations of play, and it never diverges. |

The lemma `commit_finish_rebracket` is the core of both proofs.
By induction on the operations, the commit loop and the tail equal the carry and then the flat host run.
The proof only re-associates binds, so it holds for every charge rule, call acceptance, and replay pairing.
Q79 applies the lemma to the empty chain, and `host_ops_stops` gives the applied operations at each stop point.
Q80 rewrites both runs to the flat form, and `host_op_pairing` shows that a pairing check matters only after play applied the body.
The two premises of Q80 restate H23 of `EventCorrelation.v`, because the modules do not import each other.

The module also proves two counterexamples with no assumption.
In `legacy_tail_dropped_breaks_eq`, a run without the tail misses the post-charges of its last operation.
In `legacy_pre_after_observe_breaks_prefix`, a late pre-charge stops at the point of the host, but with one more operation applied.
`legacy_negative_controls_computed` computes both counterexamples on a concrete instance.
The module compiles alone, prints `Closed under the global context` for both headlines, and `rocqchk` reports `Axioms <none>`.

*Table 59. The Rocq mutants of decision 45, Option P, in LegacyCharges.v.*

| Id | What the mutant changes | Must fail in |
|---|---|---|
| `lc-tail-dropped` | The job never runs the tail, so the post-charges of the last operation are lost. | `commit_finish_rebracket` |
| `lc-carry-dropped` | A callback does not charge the carry, so the post-charges of each operation before the last are lost. | `commit_finish_rebracket` |
| `lc-pre-after-body` | The pre-charge comes after the body of its operation, at two sites of the model. | `commit_finish_rebracket` |
| `lc-replay-unpaired` | Q80 loses the premise that replay pairs each operation whose body play applied. | `legacy_replay_stops_with_play` |
| `lc-unpaired-skips-observe` | An unpaired replay body diverges before its observer calls, as before decision 36. | `host_op_pairing` |

**The TLA+ model.** `CheckpointReplay.tla` gains the mode constants `Peeks` and `Legacy` and three Unsafe flags.
`Legacy` runs a legacy deploy, and a ghost host program `HostOp` makes the same host steps with the charges of `ChargingRSpace`.
The agent stages each step through `PlayApply` or `ReplayApply`, whose callbacks charge the carry and the pre-charge, and `ChainTail` charges the tail after the commit.
The charge values are abstract, one for each label of `ChargingRSpace`.
The invariant U13 compares play and replay with the ghost program:

```math
\begin{aligned}
\mathit{LegacyChargesFollowHost} \triangleq\; \mathit{Legacy} \Rightarrow\; &\bigl(\neg(\mathit{phase} = \text{play} \land \mathit{pos} \ge 1) \Rightarrow \mathit{pLeg} = \mathit{hLeg} \land \mathit{pOps} = \mathit{hOps} \land \mathit{pFailed} = \mathit{hFailed}\bigr) \\
&\land\; (\mathit{phase} = \text{replaySwept} \Rightarrow \mathit{rLeg} = \mathit{hLeg})
\end{aligned}
```

The symbols have these meanings:

- $`\mathit{pLeg}`$, $`\mathit{rLeg}`$, and $`\mathit{hLeg}`$ are the legacy states of play, of replay, and of the host program. Each holds the log, its length, and the remaining budget.
- $`\mathit{pOps}`$ and $`\mathit{hOps}`$ count the host steps that play and the host program applied, so they mark the stop point.
- $`\mathit{pFailed}`$ and $`\mathit{hFailed}`$ hold when the deploy and the program failed.
- $`\mathit{phase} = \text{play} \land \mathit{pos} \ge 1`$ holds while play has an open transaction.

*Table 60. The TLA+ checks of decision 45, Option P.*

| Check | Configuration | Result |
|---|---|---|
| Safe, legacy | `MC_CheckpointReplay_Legacy.cfg`, `Budget=12`, `Peeks=TRUE`, `Legacy=TRUE` | 34,351 states, depth 22, no violation of T1 to T4, T6, U13, `TypeOK`, or `IndInv` |
| Safe, legacy, two blocks | `MC_CheckpointReplay_Legacy_TwoBlock.cfg` | 38,602 states, depth 43, no violation |
| Safe, peeks in token mode | `MC_CheckpointReplay_Peek.cfg`, `Budget=4`, `Peeks=TRUE`, `Legacy=FALSE` | 34,991 states, depth 22, no violation |
| Unsafe, late pre-charge | `LegacyPreAfterObserveUnsafe.cfg` | Refutes exactly T6 `ReplayOutcomeEqual`, and the complement explores 34,227 states |
| Unsafe, no tail | `LegacyTailDroppedUnsafe.cfg` | Refutes exactly U13, and the complement explores 33,887 states |
| Unsafe, retained peek | `RetainPeekUnsafe.cfg` | Refutes exactly U13, and the complement explores 35,243 states |
| Apalache BASE | `MC_CheckpointReplay_Legacy_IndBase_Apalache.cfg`, `MaxTxnOps=1`, `MaxTxns=1`, `Blocks=2` | `NoError` |
| Apalache STEP | `MC_CheckpointReplay_Legacy_IndStep_Apalache.cfg`, the same bounds | `NoError` |

The two configurations of section [5.2](#52-checkpointreplaytla) keep their counts of 145,255 and 94,049 states.
`LegacyPreAfterObserve` refutes T6 and not U13, because observers charge no phlo in a legacy deploy and the charges of play keep their order.
The divergence shows in replay, where the late pre-charge lets an unpaired fire reach the pairing check first.
A STEP with `MaxTxnOps=2` also returned `NoError`, but it took 20 minutes, so the gate keeps the bound 1.

**Limits of the model.** The model covers single-channel operations that are not persistent.
The registration of an authority costs no phlo, so the model omits it.
The abstract charges keep the net charge of each host step positive, so a negative deploy cost is out of its scope.
The deviations D.7 of the design report and the order of the evaluation charges of the reducer are not modeled.
The host program uses the staging order of the space.

*Table 61. The tests of decision 45, Option P.*

| Test | Location | What it checks |
|---|---|---|
| `prop_legacy_charges_equal_charging_rspace` | line 173 of `reified_legacy_charges.rs` in commit `6bf10a721` | Generated host programs run on the real `ChargingRSpace`. For each call, the charges of the equivalent staged operation equal the new log entries, value and label. All 8 shapes of call occur (Q79). |
| `prop_legacy_chain_log_is_host_order` | line 669 of `reified_legacy_charges.rs` in commit `6bf10a721` | Generated transactions with generated budgets make the legacy log and the stop of the host program. All 6 kinds of transaction occur, the stops in the commit and in the tail included (Q79). |
| `prop_legacy_replay_stops_with_play` | line 779 of `reified_legacy_charges.rs` in commit `6bf10a721` | Replay with the log of play makes the legacy log, the stop, and the store of play (Q80). |
| `legacy_charges_of_a_store_and_a_park` | line 414 of `reified/legacy_charges.rs` in commit `6bf10a721` | A store pays the storage of its record and the event fee of one channel. A park pays the storage of its continuation and the event fee of its channels. |
| `legacy_charges_of_a_produce_fire_follow_handle_result` | line 440 of `reified/legacy_charges.rs` in commit `6bf10a721` | A produce-side fire pays the refunds, the event fee, and the COMM fee in the order of `handle_result`. |
| `legacy_charges_of_a_consume_fire_refund_the_consume` | line 502 of `reified/legacy_charges.rs` in commit `6bf10a721` | A consume-side fire always refunds the storage of its consume. |
| `legacy_charges_of_a_continuation_without_a_body_fail_closed` | line 544 of `reified/legacy_charges.rs` in commit `6bf10a721` | A continuation without a body fails closed, where `ChargingRSpace` panics. |
| `legacy_chain_is_active_only_in_a_metered_legacy_deploy` | line 565 of `reified/legacy_charges.rs` in commit `6bf10a721` | The chain charges only a legacy deploy with a metered budget. |
| `legacy_chain_charges_in_host_order` | line 630 of `reified/legacy_charges.rs` in commit `6bf10a721` | The callbacks and the tail make the log of the host program. |
| `legacy_chain_pre_charge_stops_before_its_operation` | line 659 of `reified/legacy_charges.rs` in commit `6bf10a721` | A pre-charge that runs out of phlo stops the commit before its operation, and the operations before it stay applied. |
| `legacy_chain_tail_fails_after_the_commit` | line 706 of `reified/legacy_charges.rs` in commit `6bf10a721` | A tail that runs out of phlo fails after the full commit. |
| `space_queue_legacy_replay_equal` | line 1001 of `reified_queue_replay.rs` in commit `6bf10a721` | Legacy deploys on queues replay with the cost, the storage charges in order, every charge as a multiset, and the root of play. |
| `space_queue_legacy_out_of_phlo_sweep_replays_equal` | line 862 of `reified_queue_replay.rs` in commit `6bf10a721` | The out-of-phlo sweep of decision 36 in a legacy deploy: every limit replays to the outcome of play. |

The order test compares the storage charges in order and every charge as a multiset.
In a legacy deploy the reducer charges its own evaluation steps as its parallel branches run, so their order depends on the schedule.
This is also true for host programs, and section 6 of the [finding](findings/space-legacy-storage-charges.md#6-limits-that-stay) records it.

The script `.reified-rspaces-work/d45/run_mutants_option_p.py` applied six mutants to `reified/legacy_charges.rs` and ran the expected tests.
Each mutant made at least one of its expected tests fail (`target/verification/reified-rspaces/d45/option-p-mutants.log`), and the script restored the file.

*Table 62. The Rust mutants of decision 45, Option P.*

| Mutant | What it breaks | Tests that fail |
|---|---|---|
| `tail-dropped` | `finish` charges nothing, so the post-charges of the last operation are lost. | `legacy_chain_charges_in_host_order`, `legacy_chain_tail_fails_after_the_commit`, `space_queue_legacy_replay_equal` |
| `pre-before-carry` | A callback charges its pre-charge before the carried post-charges. | `legacy_chain_charges_in_host_order` |
| `store-without-event-fee` | A store pays no event fee. | `prop_legacy_charges_equal_charging_rspace`, `legacy_charges_of_a_store_and_a_park` |
| `refund-ignores-persist` | A fire refunds the storage of every bound record, also of a persistent one. | `prop_legacy_charges_equal_charging_rspace`, `legacy_charges_of_a_produce_fire_follow_handle_result`, `legacy_charges_of_a_consume_fire_refund_the_consume` |
| `consume-refund-ignores-id` | A persistent continuation is never refunded, also when the trigger has its id. | `prop_legacy_charges_equal_charging_rspace`, `legacy_charges_of_a_produce_fire_follow_handle_result`, `legacy_charges_of_a_consume_fire_refund_the_consume` |
| `active-outside-legacy` | The chain is active in every deploy. | `legacy_chain_is_active_only_in_a_metered_legacy_deploy` (line 565 of `reified/legacy_charges.rs` in commit `6bf10a721`) |

**Gate.** The gate of Option P checked the workspace with no warning, and `cargo clippy -p rholang -p rspace_plus_plus --all-targets -- -D warnings` passes.
Its 35 Rust legs passed (`target/verification/reified-rspaces/d45/option-p-gates/summary-rust.txt`).
They include the substrate suites, the 3 properties of Option P, the P4 suites, the ordinary regression, and both empty-state-hash tests of Casper.
The 26 unit tests of `reduce::reified_hooks` and `deterministic_reduction::reified_schedule`, which the module filters of the gate miss, also passed.

The Rocq gate printed `reified-rspaces proofs: PASS=53 FAIL=0 SKIP=0`, with 115 closed headlines and 86 negative checks (`target/verification/reified-rspaces/d45/option-p-gates/proofs.log`).
The TLA+ gate printed `reified-rspaces tla: PASS=162 FAIL=0 SKIP=0` (`target/verification/reified-rspaces/d45/tla-lc/gate.log`).
The map checkers, the closure checks, the completeness phases, the footprint check, and the 273 checker self-tests pass (`target/verification/reified-rspaces/d45/option-p-gates/summary-checkers.txt`).
The audit `scripts/audit/check-rocq-line-refs.sh` reports the same 7 mismatches as at the commit of Rule E, all in Casper documents outside the campaign.
The Option P edits of `spaces/generic.rs` and `spaces/counter.rs` moved lines, so 93 older citations of the documents and the models moved with them.

## 12. Phase P5: the other disciplines and outer stores

Phase P5 adds the disciplines bag, set, cell, stack, and priority queue, the outer stores Array, Vector, and PathMap, and same-space joins.
[Decision 48](decision-register.md#decision-48) sets the order of the work.
Its first step, W0, freezes a baseline of the queue before the engine changes.

### 12.1 The queue parity golden

The suite `rholang/tests/reified_queue_parity.rs` pins what the queue agent does on a fixed set of deploys.
The golden file `test-vectors/reified-queue-parity-v2.json` was captured from the merge of `702496775` with decision 112.
Every later step of P5 must leave the golden unchanged.

*Table 63. The scenarios of the queue parity golden.*

| Scenario | Deploys | What it pins |
|---|---|---|
| `fifo_and_peek_restore` | 5 | FIFO enqueue and dequeue, and two consume-side peeks with their re-stores (Rule E of decision 45) |
| `produce_side_peek_reoffer` | 5 | A peek waiter with the re-offer to the next waiter (decision 30), and the store after a peek with no waiter behind it |
| `capped_persistent_send` | 2 | A persistent send to 66 waiters, past `FIRE_ROUND_CAP`, with the re-issue that keeps the order of its first round (I-21, decision 43) |
| `reentry` | 3 | The re-entry of decision 43 ahead of a younger datum |
| `divergent_pair` | 1 | A persistent receive and a persistent send that re-issue until the phlo runs out (A10) |
| `persistent_operations` | 3 | A persistent send with two waiters, and a persistent receive that drains a queue |

Each record of a deploy holds these values:

- The events of the deploy, in order. Each event has every field of its identity: the hashes, the channels, the peeks, and `times_repeated`.
- The phlo cost, the error codes, and the root after the deploy.

The id of a data channel or a collection counter holds the canonical bincode of the inner channel ([decision 112](decision-register.md#decision-112)).
Each `Par` of the inner channel adds 8 bytes to the id.
The channel bytes of a produce or a consume pay for the id at the byte rate.

The deploys name the space only through injected names, so no host operation interleaves with the space jobs.
Each scenario runs `RACING_RUNS` times on a runtime with each worker count of `RACING_WORKERS`, and every run must give the records of the first run.
The counts of waiters are literals, so the deploys of the golden do not change with `FIRE_ROUND_CAP`.

**Determinism.** Two captures on the same host gave byte-identical fragments.
The second capture assembles to the same golden file (`merge-queue-parity-capture.py --check`).

**Negative controls.** The script `.reified-rspaces-work/p5/run_parity_mutants.py` applies four mutants and restores each file (`target/verification/reified-rspaces/p5/parity-mutants.log`).
Each mutant makes its expected scenarios fail, in the expected fields of their records.

*Table 64. The mutants of the queue parity golden.*

| Mutant | What it changes | What fails |
|---|---|---|
| `fire-round-cap-63` | `FIRE_ROUND_CAP` is 63. | All six token scenarios, in their events, roots, and host work |
| `store-without-event-fee` | A store pays no event fee in a legacy deploy. | `legacy_budget`, in its charges and its cost |
| `compare-charges-two-operations` | Each metered comparison reserves two operations. | All six token scenarios, in their host work only |
| `dispatch-extra-comparison` | The dispatch of the family agent reserves one more comparison (S1). | All six token scenarios, in their host work only |

**Capture.** A new capture replaces the baseline, so only a recorded decision that changes the queue can justify it.
To capture, do these steps from the repository root:

1. Set `RRS_CAPTURE_QUEUE_PARITY_OUT` to an absolute directory under `target/`.
2. Run `cargo test -p rholang --test reified_queue_parity`. Each scenario writes one fragment.
3. Run `python3 scripts/verify-reified/merge-queue-parity-capture.py --capture-dir <directory> --output test-vectors/reified-queue-parity-v2.json --capture-command <command>`.

The merge script fails on a missing fragment, on a fragment of another scenario, and on an unknown fragment.
Five checker self-tests cover these rules and the check mode (Table 13).

### 12.2 The engine spine (S1)

Step S1 of P5 turns the agent of P4 into an engine that every family reuses ([design N4](design.md#n4-genericspace-and-the-queue-discipline)).
It wires no new family. The family agent has one arm, `hashmap:queue`, and the batches of the next wave add the other families.

S1 makes these changes:

- `FamilyAgent` (`spaces/families.rs:812-903`) reads the config once and runs the agent of the family that the config names. The runtime installs it.
- `Discipline` holds the plans of the operations. The default plans are the head driver `offer_head` and `receive_head`, the P4 plans as free functions over the discipline.
- `Cx` (`spaces/generic.rs:684-687`) is the only path from a plan to the transaction. It adds group fires over `[D]`, retirements and lifts.
  `Cx` and `AllocCx` expose no raw transaction, and the legacy chain of a plan is private to `generic.rs`. So the types keep the design rule that only `generic.rs` and `counter.rs` stage operations.
- `run_with` (`spaces/generic.rs:4912-5126`) checks the key, the params and the query before the bump, and bumps the counter only for a discipline that uses one.
- The outer-store hooks check a routed key, stage the records of a creation, and allocate index names. A store without an allocator answers with `Baseline` and no work.
- The substrate gives the canonical order of DR-75 over borrowed views (`space_store_handle.rs:834-842`, `881-893`).

**Acceptance.** The queue parity golden of 12.1 is unchanged, with its host-work usage.
Every P4 suite passes unchanged, apart from the helper literals that the new fields need.
A mutant that adds one comparison to the family dispatch makes all six token scenarios fail, in their host work only (Table 64).
So the golden pins the one comparison of the family check.

*Table 65. The tests of the engine spine.*

| Test | Location | What it checks |
|---|---|---|
| `space_engine_staged_kinds_stay_one_byte` | removed by merge 1 | A staged kind is one byte, so the reserved staged list of a head-only plan keeps its size. Retired by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so merge 1 removed this test. |
| `space_engine_checks_params_and_queries_before_the_bump` | `generic.rs:8225` | An unknown key, a query that the discipline does not take, and a rejected value fail before the bump. The counter and the log stay unchanged. |
| `space_engine_plans_see_the_round_counter_and_the_operation` | `generic.rs:8311` | A plan sees the counter value of its round (`Cx::bumped`), and each settle hook sees its operation (`OpView`). |
| `space_engine_capacity_abort_stages_nothing` | `generic.rs` | A store or a park on a full side fails with `CellOccupied`, and the transaction applies nothing. Disabled by [decision 92](decision-register.md#decision-92): a failure at a position of the state commits the anchor of its job. `space_engine_positional_failure_commits_the_anchor_only` (`generic.rs:8365`) checks the new rule. |
| `space_engine_group_fire_lines_up_and_dispatches_its_prefix` | `generic.rs:8402` | A fire over `[D; 3]` that binds one result removes three records and dispatches one result. A group that does not line up stages nothing. |
| `space_engine_retire_and_lift_fire_without_dispatch` | `generic.rs:8592` | A retirement and a lift remove their records and dispatch nothing. |
| `space_engine_outcome_dispatches_the_prefix_of_a_group_fire` | `generic.rs:8726` | The outcome keeps the prefix of a prefix fire and rejects a missing or extra count. |
| `space_engine_staged_list_growth_is_reserved_before_it_grows` | removed by merge 1 | A list at its capacity reserves the doubled buffer before it grows. A budget that is one operation short rejects the growth and leaves the list unchanged. Retired by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so merge 1 removed this test. |
| `space_engine_operation_ord_without_a_counter_is_zero` | `generic.rs:9461` | Without a counter every order is 0, and a re-issued order other than 0 is `Inconsistent`. |
| `space_engine_allocation_without_an_allocator_is_baseline` | `generic.rs:9481` | An allocation in a HashMap space is `Baseline` and logs nothing, and a missing config is `DanglingHandle`. |
| `space_engine_allocator_store_creates_and_allocates_its_names` | `generic.rs:9507` | A store with an allocator stages its creation record and allocates names through the take and the put of the allocator. |
| `space_engine_family_agent_runs_a_queue_as_its_own_agent_does` | `generic.rs:9551` | The family agent gives the fires, events, records and waiters of the queue agent. Changed by [decision 89](decision-register.md#decision-89): before, it also gave the host work of the queue agent. |
| `space_engine_family_agent_rejects_a_family_that_is_not_wired` | `generic.rs:9728` | An operation, an allocation and a creation of a family that is not wired fail with `FamilyUnavailable` and log nothing. |
| `space_families_wire_exactly_the_listed_families` | `families.rs:1001` | Only the wired families have an agent and param schemas, and each family takes the schemas of its discipline. |
| `space_families_dispatch_by_config` | `families.rs:1194` | Each wired pair of names dispatches to its family, and each pair that is not wired dispatches to no family. Changed by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so the dispatch reserves no comparison. |
| `space_order_primitives_reserve_the_restated_formula` | removed by merge 1 | Each primitive of the space order reserves what `MeteredOrder` of the branch reserves. Both orders run the one `canonical_order`. Retired by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so merge 1 removed this test. |
| `harness_session_runs_a_queue_space_under_the_family_agent` | `reified_p5_harness.rs:28` | The shared session creates a space and runs deploys under the family agent. |
| `harness_agent_env_runs_the_family_agent_in_fifo_order` | `reified_p5_harness.rs:65` | Over the shared agent environment, the family agent delivers in send order and bumps once for each operation (64 cases). |

**The shared harness.** The P5 suites include `rholang/tests/support/` with `#[path]`.
It holds the property runner, the agent environment and the runtime session of the P4 queue suite for any family.
It also holds the host side of the legacy-charges differential.
The differential moved there from `reified_legacy_charges.rs`, whose three properties pass unchanged.

**Refinements of the design sketch.** S1 implements the sketch of the P5 design (A.3.3) with these refinements, so that each change keeps the parity of the queue:

- A staged kind stays one byte. A group fire that dispatches a prefix keeps its count in a separate list. A count in the kind would grow the reserved staged list of every queue operation.
- `Discipline::restore` takes the record, not the stored datum. The record, its channel and `persist = false` fix the identity of the re-store, and the copy of the source would add host work.
- The key check is the hook `OuterStore::check_key(config, channel, key)`. `OuterStore::key(channel)` stays the routing rule, because routing computes the key before the config is read.
- `SpaceCreation` carries the family of its factory. The family agent sends a creation to that family, whose agent checks that the config names it. Thus the lock keys of the outer store are known at the start of the creation.
- An allocation locks the config channel and `A(sid)` from the start, because the family is known only after the config read.
- A settle bumps the counter, as every round of an operation does ([decision 31](decision-register.md#decision-31), [decision 43](decision-register.md#decision-43)).
- The settle hooks receive a view of their operation (`OpView`), and `Cx::bumped` gives the counter value of the round.
  A settle builds the `SettleOp` of a re-issue from its operation, and the body of a `K_lift` continuation holds the counter value of the round.

### 12.3 The engine models

Two Rocq modules and one TLA+ module model the two drivers of the engine: the head driver of S1 and the scan driver ([design N11.2](design.md#n112-the-scan-driver)).
An appendix of `AgentReadCoverage.v` modeled the metering of the S1 primitives, and [decision 96](decision-register.md#decision-96) removed it.
The models count the fire of a receive before its peek restore, as the code does.
A second send that meets a full transaction re-issues before it fires ([decision 49](decision-register.md#decision-49)).

*Table 66. The headlines of the engine models.*

| Headline | Location | Property test |
|---|---|---|
| `space_match_is_injected_match` | `Match.v:644` | `prop_engine_match_is_the_injected_matcher` |
| `guard_once_greedy_like_head` | `Match.v:687` | `prop_engine_guard_checked_once_as_the_host_checks_it` |
| `wildcard_matcher_degenerate` | `Match.v:878` | `prop_engine_wildcard_matcher_breaks_pattern_enforcement` |
| `consume_fires_only_matching` | `GenericRSpace.v:1107` | `prop_engine_consume_fires_only_matching` |
| `produce_fires_only_matching` | `GenericRSpace.v:1120` | `prop_engine_produce_fires_only_matching` |
| `unordered_no_pending_match` | `GenericRSpace.v:1135` | `prop_engine_no_guard_free_pending_match` |
| `peek_restore_equals_host_reproduce` | `GenericRSpace.v:1167` | `prop_engine_peek_restore_equals_host_reproduce` |
| `scan_reissue_identity_stable` | `GenericRSpace.v:1311` | `prop_engine_scan_reissue_keeps_identity` |

`GenericRSpace.tla` checks the bag, the set and the cell with the invariants V1 to V8.
It covers every schedule of five operations and every canonical order.
The safe runs find 5,750,278 states (bag), 5,721,998 states (set) and 127,901 states (cell), with no violation.
Table 67 lists the Unsafe controls. Each one refutes exactly its invariant, and its complement run, without that invariant, finds no violation.

*Table 67. The Unsafe controls of the engine model.*

| Control | What it changes | Refuted invariant |
|---|---|---|
| `WildcardUnsafe.cfg` | the legacy wildcard matcher fires every pattern | `PatternEnforcement` |
| `SetRetireOneUnsafe.cfg` | a set consume retires one member of the class | `SetClassRetired` |
| `SetNoProduceRetireUnsafe.cfg` | a set send that fires a waiter retires nothing | `SetClassRetired` |
| `CellNoCapacityUnsafe.cfg` | the cell has no capacity check | `CellCapacity` |
| `PeekNoRestoreUnsafe.cfg` | a peek fire removes the record and stores nothing | `Conservation` |
| `RestoreOpAuthorityUnsafe.cfg` | the re-store takes the authority of the operation | `PeekRestoresRecord` |
| `RestoreNoReofferUnsafe.cfg` | the re-store is a plain store with no re-offer | `PeekRestoresRecord` |

`rholang/tests/reified_engine_props.rs` holds one property for each headline and invariant: 15 properties, 2 witness tests and 2 oracle controls.
The properties run the real bag, queue and cell disciplines and a probe of the set.
Each property asserts a minimum count of the cases that reach its key behavior.
The 22 Rocq negative controls fail inside the lemma whose statement they make false (Table 68).

*Table 68. The negative controls of the engine models, by group.*

| Group | Controls | What they revert |
|---|---|---|
| `mt-*` | 9 | the injected matcher, the guard rule of the host, the wildcard instance (F17 to F19), and the theory check of a send and of a receive (design v3 TH-6) |
| `gr-*` | 13 | the fire rules, the restore of Rule E, and the re-issue identity (F20 to F22, decision 43) |
| `arc-*` | 0 | Disabled by [decision 96](decision-register.md#decision-96) (DR-131): `AgentReadCoverage.v` is gone, so its four controls of this group are comments. |

### 12.4 The bag and the scan driver

The bag runs on the scan driver ([design N11.2](design.md#n112-the-scan-driver)). Table 69 lists its headlines.

*Table 69. The headlines of the bag and of the waiter side.*

| Headline | Location | Property test |
|---|---|---|
| `bag_visit_order_canonical` | `DataCollection.v:251` | `prop_bag_visit_order_canonical` |
| `bag_consume_first_spatial_match` | `DataCollection.v:453` | `prop_bag_consume_first_spatial_match` |
| `bag_persistent_match_not_removed` | `DataCollection.v:544` | `prop_bag_persistent_match_not_removed` |
| `bag_multiplicity_preserved` | `DataCollection.v:567` | `prop_bag_multiplicity_preserved` |
| `bag_removal_keeps_equal_duplicate` | `DataCollection.v:586` | `prop_bag_removal_keeps_equal_duplicate` |
| `bag_peek_restore_is_host_second_send` | `DataCollection.v:733` | `prop_bag_observer_calls_equal_host`, `prop_bag_restore_registers_the_record_authority` |
| `waiter_removal_by_record_identity` | `ContinuationCollection.v:273` | `prop_bag_waiter_removal_by_record_identity` |
| `pattern_equality_removal_can_remove_another_waiter` | `ContinuationCollection.v:289` | `prop_bag_equal_pattern_waiters_stay_distinct` |
| `park_byte_identity_idempotent` | `ContinuationCollection.v:308` | `prop_bag_park_byte_identity_idempotent` |
| `waiter_visit_order_canonical` | `ContinuationCollection.v:338` | `prop_bag_waiter_visit_order_canonical` |
| `head_waiter_unique` | `ContinuationCollection.v:368` | `prop_head_waiter_unique` |

`rholang/tests/reified_bag.rs` holds 17 tests and 12 properties.
Its host differential checks that each operation of a generated program makes the observer calls of its host program.
The calls include the second send of each peek and its fires.
The differential also compares the fires and the stores.
The 14 Rocq negative controls fail inside their expected headlines.
Five single changes of `scan.rs` each make tests fail (Table 70), and an MD5 check shows that each run restored the file.

*Table 70. The Rust mutation checks of the scan driver.*

| Mutation | Failing tests |
|---|---|
| a peek re-store without the re-offer to the waiters | 7 |
| a re-store with the authority of the operation | 2 |
| the guard of a receive on every candidate | 9 |
| an offer that stops at the first guard refusal | 6 |
| the records in list order, not in canonical order | 11 |

### 12.5 The cell

*Table 71. The headlines of the cell.*

| Headline | Location | Property test |
|---|---|---|
| `cell_capacity_one` | `CellDiscipline.v:672` | `prop_cell_capacity_one` |
| `cell_restore_never_occupied` | `CellDiscipline.v:858` | `prop_cell_restore_never_occupied` |
| `cell_reentry_as_fresh` | `CellDiscipline.v:889` | `prop_cell_reentry_as_fresh` |

`rholang/tests/reified_cell.rs` holds 16 tests and 3 properties, and `cell.rs` holds 4 unit tests.
Seven Rocq negative controls fail inside their expected declarations: three on the capacity check, two on the re-store, and two on the re-entry rule.
Three Rust mutants of `cell.rs` make the expected tests fail, and each twin property has a control of its own in the run.

### 12.6 The Array and Vector stores and the allocator

*Table 72. The headlines of the Array and Vector stores and of the allocator.*

| Headline | Location | Property test |
|---|---|---|
| `fixed_array_allocates_at_most_size` | `OuterStorage.v:318` | `prop_fixed_array_allocates_at_most_size` |
| `fixed_array_out_of_names_exact` | `OuterStorage.v:335` | `prop_fixed_array_out_of_names_exact` |
| `cyclic_array_index_mod_size` | `OuterStorage.v:381` | `prop_cyclic_array_index_mod_size` |
| `allocation_batch_atomic` | `OuterStorage.v:407` | `prop_allocation_batch_atomic` |
| `fixed_array_indices_sequential` | `OuterStorage.v:350` | `prop_fixed_array_indices_sequential` |
| `allocator_indices_distinct` | `OuterStorage.v:455` | `prop_allocator_indices_distinct` |
| `allocator_identities_unique` | `OuterStorage.v:560` | `prop_allocator_identities_unique` |
| `vector_index_is_counter` | `VectorStore.v:184` | `prop_vector_index_is_counter` |
| `vector_gensym_distinct` | `VectorStore.v:204` | `prop_vector_gensym_distinct` |
| `vector_gensym_monotonic` | `VectorStore.v:219` | `prop_vector_gensym_monotonic` |
| `hashmap_iteration_permutation_invariant` | `HashMapStore.v:211` | `prop_hashmap_iteration_permutation_invariant` |
| `hashmap_get_put_other` | `HashMapStore.v:256` | `prop_hashmap_get_put_other` |

`rholang/tests/reified_array_vector.rs` holds 22 tests and 14 properties, and the allocator and the stores hold 18 unit tests.
The 22 Rocq negative controls of `OuterStorage.v`, `VectorStore.v` and `HashMapStore.v` fail inside their expected headlines.
`CounterConflict.tla` models the allocator: `MC_CounterConflict_Allocator.cfg` finds 326,700 states with no violation.
The Unsafe control `LazyAllocatorUnsafe.cfg` creates the allocator at the first allocation, and it refutes exactly `NoDuplicateIndex`.

Three tests run the Array and Vector families end to end.
`space_array_all_disciplines_supported` runs every wired discipline through the family agent on a fixed Array, a cyclic Array and a Vector space.
`space_array_new_in_use_allocates_indices` and `space_array_newspace_annotation_allocates` run Rholang deploys.
In them, `gensym`, a `new` inside a `use` block and an annotated `new` take index names in allocation order.
A forged channel inside the `use` block of an Array space fails with `NotAnIndexName`, and a `new` beyond the size fails with `OutOfNames`.

### 12.7 The PathMap layer

*Table 73. The headlines of the PathMap layer.*

| Headline | Location | Property test |
|---|---|---|
| `prefix_key_iff_prefix` | `PathMapPrefix.v:586` | `prop_prefix_key_iff_prefix`, `prop_segments_are_a_prefix_code`, `prop_path_keys_are_injective` |
| `reroot_ident` | `PathMapPrefix.v:845` | `prop_reroot_ident` |
| `reroot_compose` | `PathMapPrefix.v:852` | `prop_reroot_compose`, `prop_head_adapter_roundtrip`, `prop_prefixed_maps_keep_their_order` |
| `reroot_injective` | `PathMapPrefix.v:924` | `prop_reroot_injective` |
| `fips_example` | `PathMapPrefix.v:961` | `prop_unit_shift` |
| `candidate_order_total` | `PathMapPrefix.v:1016` | `prop_candidate_order_total` |

The layer (`path_codec.rs`, `reroot.rs` and `adapter.rs`) holds 29 unit tests, 10 of them properties, which run on the shared runner of `rholang/tests/support/props.rs`.
The 17 Rocq negative controls fail inside their expected lemmas. One control changes two places, the serializer of a tag and its parser.

### 12.8 The families

*Table 74. The P5 headlines of the factories.*

| Headline | Location | Property test |
|---|---|---|
| `registered_families_complete` | `SpaceFactory.v:1571` | `prop_registered_families_complete`, `prop_factory_config_names_its_family` |
| `aliases_bind_family_capability` | `SpaceFactory.v:1660` | `prop_aliases_bind_family_capability`, `prop_factory_config_names_its_family` |
| `constructor_params_validated` | `SpaceFactory.v:2065` | `prop_constructor_params_validated` |
| `priorities_validated` | `SpaceFactory.v:2202` | `prop_priorities_validated` |
| `array_size_validated` | `SpaceFactory.v:2315` | `prop_array_size_validated` |

`rholang/tests/reified_families.rs` holds 10 tests and 7 properties, and `families.rs` and the modules of `spaces/factory/` hold 25 unit tests.
Every check of the suite runs for each registered family, so a new arm extends the suite with no edit.
The 20 Rocq negative controls fail inside their expected lemmas, and the 6 controls of P4 still pass on the extended module.

### 12.9 The receive queries and the allocation jobs

`query_bind_routes_its_channel` (`SpaceRefs.v:1946`) states the route of a bind with a query.
`prop_query_bind_routes_inner_channel` (the hooks) and `prop_query_source_routes_inner_channel` (`rholang/tests/reified_hooks_p5.rs`) test it.
`rholang/tests/reified_hooks_p5.rs` holds 9 tests and 1 property, and the five Rocq negative controls fail inside the headline.
The test `reducer_space_routing_allocation_jobs_give_index_names` checks that each allocation job stamps the authority of the process that evaluates the `new` on the allocator record.
Since P9 step 2, a job of a process without an authority takes the cost region of the deploy signature, as `eval_send` does ([section 34.3](#343-step-2-n1-n9-the-merge-across-blocks-and-the-event-coverage)).

### 12.10 The stack and the fire count of a transaction

`StackDiscipline.v` models the head driver of the stack, the settle loop, and one fire count for each transaction ([decision 49](decision-register.md#decision-49)).
The model threads one count through the settle before the plan, the plan and the settle after it.
A plan opens only below the cap.

*Table 75. The headlines of the stack.*

| Headline | Location |
|---|---|
| `stack_head_is_max_ord` | `StackDiscipline.v:564` |
| `stack_produce_preserves_inv` | `StackDiscipline.v:1051` |
| `stack_consume_preserves_inv` | `StackDiscipline.v:1057` |
| `stack_lifo` | `StackDiscipline.v:1263` |
| `stack_head_blocks` | `StackDiscipline.v:1356` |
| `stack_peek_restore_needs_no_settle` | `StackDiscipline.v:1413` |
| `stack_reentry_at_lifo_place` | `StackDiscipline.v:1452` |
| `stack_reissue_keeps_ord` | `StackDiscipline.v:1584` |
| `stack_settle_terminates` | `StackDiscipline.v:1967` |
| `stack_settle_keeps_unspent_records` | `StackDiscipline.v:2159` |
| `stack_plan_permutation_invariant` | `StackDiscipline.v:2501` |
| `stack_without_settle_breaks_inv` | `StackDiscipline.v:2579` |

Four headlines take the premise $`0 < \mathit{cap}`$, because `open_plan` opens no plan at a cap of 0, and `FIRE_ROUND_CAP` is 64.
`stack_settle_terminates` bounds the whole transaction: a produce, a consume, a settle job and both re-entries each make at most `FIRE_ROUND_CAP` fires.

`StackDiscipline.tla` checks `LifoOrder` (V11), `StackNoPendingMatch` (V12), `NoRecordLost` (V13), `ReissueKeepsOrd` (V14) and `TxnFiresBounded` (V15).
The safe run finds 12,002,269 states at depth 34 with no violation.
It reaches 41 plan-open re-issues and 2,058 cap stops of a settle.

*Table 76. The Unsafe controls of the stack model.*

| Control | What it changes | Refuted invariant |
|---|---|---|
| `StackNoSettleUnsafe.cfg` | the stack never settles | `StackNoPendingMatch` |
| `StackReentryAtTopUnsafe.cfg` | a re-entry always reaches the top | `LifoOrder` |
| `StackPerPhaseCountUnsafe.cfg` | each phase of a transaction starts a count of its own | `TxnFiresBounded` |
| `StackPlanOpensAtCapUnsafe.cfg` | a plan opens at the cap with no check | `TxnFiresBounded` |

`rholang/tests/reified_stack.rs` holds 24 tests and 7 properties. The property `prop_stack_txn_fires_bounded_at_the_cap` reaches each cap stop.
It covers the settle job at the cap, the settle before a plan at the cap, and the plan that opens at the cap.
It checks every transaction against the bound.
The 18 Rocq negative controls fail inside their expected lemmas. Three of them change the count of a transaction, and each fails in `stack_settle_terminates`.

### 12.11 The merge of the P5 families

M-1 makes merges serializable for each collection, because every operation on a collection with a counter bumps the counter.
The second wave of W2 checks this rule for the bag, the cell, the stack, and the queues of Array and Vector spaces.

*Table 77. The merge headlines of the P5 families.*

| Headline | Location | Design name | Property test |
|---|---|---|---|
| `shared_collection_race` | `CounterConflict.v:889` | F23 `cell_ops_race_on_counter` | `prop_cell_ops_race_on_counter` |
| `crossed_stacks_without_removal_counters_fabricate` | `CounterConflict.v:2578` | the same name | `prop_crossed_stacks_without_removal_counters_fabricate` |
| `crossed_collections_race` (Q24 of P4) | `CounterConflict.v:953` | `crossed_stacks_race` | `prop_crossed_stacks_race` |
| `unordered_writes_commute` (Q26 of P4) | `CounterConflict.v:1651` | the bag row | `prop_bag_writes_commute` |
| `set_retirements_race` | `CounterConflict.v:1992` | F24, the same name | `prop_set_retirements_race` |
| `unordered_set_writes_commute` | `CounterConflict.v:2024` | F25, the same name | `prop_unordered_set_writes_commute` |
| `pathmap_token_race` | `CounterConflict.v:2205` | the same name ([decision 51](decision-register.md#decision-51)) | `prop_pathmap_token_race` |

The plan of the model is a section variable, so the race theorems of P4 also hold for the stack and the cell.
A cell operation that fails with `CellOccupied` fails its deploy before it stages anything.
The block index leaves a failed legacy deploy out of the merge (`casper/src/rust/merging/block_index.rs:36-42`, `176-180`).
Since DR-115 of the base, it indexes only the settlement suffix of a failed offered deploy, the events after its rolled-back user events (`casper/src/rust/merging/block_index.rs:64-74`).
So `shared_collection_race` covers every pair of cell operations that a merge can see.

`CounterConflict.tla` models stacks when a configuration replaces `Lifo` with `LifoOn`.
`MC_CounterConflict_Stacks.cfg` checks `NoMergedOrderFabrication`, `SharedQueueRaces` and `FirstOpsRace` for stacks, and TLC finds 46,656 states with no violation.
`RemovalCounterFreeUnsafe.cfg` refutes exactly `NoMergedOrderFabrication`: a pop that does not bump the counter admits a merge that no serial order gives.
Its first counterexample needs only one stack: a pop against a peek and a push.
The four new Rocq negative controls fail inside their expected declarations.

At the end of wave W2, `rholang/tests/reified_merge_p5.rs` held 8 tests and 5 properties.
The tests compute the merge as `dag_merger.rs` does, and each race test also strips the counter events, after which the branches merge.
Two `new` blocks inside `use` of one Array or Vector space race on the allocator `A(sid)` (`rholang/tests/reified_merge_p5.rs:770-831`).
The tests of items 18 and 19 of the consensus checklist are at `rholang/tests/reified_merge_p5.rs:1001-1157`.
The test of item 18 for the joins of P5c is at `rholang/tests/reified_merge_p5.rs:2006-2089`.

Wave W3 extends these checks to the set, the priority queue and the joins, and it adds 8 tests and 2 properties.
So `reified_merge_p5.rs` then held 16 tests and 7 properties.
A set has no counter, so its merges follow the HEAD checks of its records.
Writes to one set merge, and the merged view is the view of each serial order (F25, `rholang/tests/reified_merge_p5.rs:1714-1753`).
Two branches that each retire one stored member of a set race in check #1 on the produce of that member (F24, `rholang/tests/reified_merge_p5.rs:1755-1793`).

Two dequeues of one priority queue race on its counter and on the head record that both take (`rholang/tests/reified_merge_p5.rs:1797-1838`).
A peek of a priority queue races with a send and with a dequeue on the counter alone (`rholang/tests/reified_merge_p5.rs:1840-1869`).
The merge index counts no consume of a peek COMM, so without the counter events each of these pairs merges.
A join races on the counter of each of its collections, and it merges with operations on other collections (`rholang/tests/reified_merge_p5.rs:1881-1928`).
A bag join has no counter, and it meets a send on one of its collections as a potential COMM in check #2 (`rholang/tests/reified_merge_p5.rs:1930-1958`).
The properties `prop_set_retirements_race` and `prop_unordered_set_writes_commute` run 16 cases each (`rholang/tests/reified_merge_p5.rs:2093-2165`).

Phase 2 of the PathMap engine adds headline 15, `pathmap_token_race`, to `CounterConflict.v` (R129).
Two deploys from one pre-state that each run a PathMap step that bumps the token race in check #1 on $`S(\mathit{sid})`$.
A step bumps the token when its discipline is ordered, or when its transaction changed the state ([decision 51](decision-register.md#decision-51)).
The predicate `pstep_changes` of the model is the `changed` rule of the engine, with the class retire of a set added.
Its two new negative controls fail inside `exec_pmap_consumes_token` and `store_changes`.

The test `space_collection_conflicts_pathmap_token_race` checks that two writes to disjoint paths of one bag space race on the token (`rholang/tests/reified_merge_p5.rs:2229-2270`).
A bag branch that only peeks bumps no token, so it merges with a write, and a peek of a queue races with a write.
The property `prop_pathmap_token_race` generates pairs of sends and peeks on the bag and the queue (`rholang/tests/reified_merge_p5.rs:2311-2371`).
Two branches race exactly when both bump the token, and the same logs without the token events merge.
So `reified_merge_p5.rs` then held 17 tests and 8 properties.
Today it holds 19 tests and 10 properties.

### 12.12 Determinism and the pattern-enforcement matrix

These suites cover the six families that were wired when the second wave started.
They are the bag, queue, stack and cell of `hashmap`, and the queues of `array` and `vector`.
At the end of wave W2, `rholang/tests/reified_determinism.rs` held 6 tests and 3 properties, and `rholang/tests/reified_pattern_enforcement.rs` held 8 tests and 1 property.

**Canonical iteration.**
The hot store puts each new entry at the front of its list.
A checkpoint sorts each list by its encoded bytes (`rspace++/src/rspace/serializers/serializers.rs:18-26`), and the next reads load it in that order (`rspace++/src/rspace/rspace/ispace_impl.rs:53-88`).
The tests build one entry set in three list orders (`rholang/tests/reified_determinism.rs:518-549`, `644-698`).
The orders are the order of the agent operations, a reverse order through raw host operations, and the order of the history.

One probe script gives the same results, events, legacy charges and root in the three orders.
The racing runtimes are the three tokio runtimes of `RACING_WORKERS`: a current-thread runtime and two runtimes with 2 and 8 worker threads (`rholang/tests/support/props.rs:73-93`, [decision 111](decision-register.md#decision-111)).
Each test also runs one Rholang program in fresh runtimes, three runs on each racing runtime.
Each run certifies its deploys, pays phlo and reaches an allowed outcome (`rholang/tests/reified_determinism.rs:1261-1282`, [decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111)).

Changed by [decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111): racing evaluation orders the events of a run by arrival, so the test compares no two runs.
Before, each test ran the program in two fresh runtimes and compared the root, the event log and the cost.

**Host work and the list order.**
A head scan of a queue, a stack or a cell does the same work in every list order (`rholang/src/rust/interpreter/spaces/generic.rs:2049-2064`).
So the host work of these disciplines does not depend on the list order.

The DR-75 order of a bag charges each comparison of its heapsort (`rspace++/src/rspace/space_store_handle.rs:931-959`, `shared/src/rust/fallible_sort.rs:3-33`).
The number of comparisons depends on the list order, so the host work of a bag selection depends on it too.
The `MeteredOrder` of the cost-accounted-rho branch charges in the same way, so this follows [decision 40](decision-register.md#decision-40).
The list order is a function of the pre-state root and the event sequence, so play and replay charge the same.
The headlines Q62 and Q63 of section [11.10](#1110-metering-of-decision-42) state the permutation invariance of the head scans, not of the DR-75 order.

Retired by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so a selection charges no scan and no comparison now.
The two paragraphs above record wave W2.

**Serialization failure.**
An agent serializes candidates only to order a tie.
A bag uses the DR-75 tie digest (`rspace++/src/rspace/candidate_order.rs:132-193`, `rspace++/src/rspace/space_store_handle.rs:967-972`).
A queue, a stack or a cell uses the tie-break encode of two entries with one order (`rholang/src/rust/interpreter/spaces/disciplines/queue.rs:76-111`, `rholang/src/rust/interpreter/spaces/disciplines/stack.rs:276-311`).
The agent never stores two entries with one order, so the ordered tests store such entries with raw host operations.

The injection is a host-work cut ([decision 42](decision-register.md#decision-42)).
A budget that ends exactly at the first read of the step makes the selection fail with `HostWorkRejected` before it stages anything.
The rows, the legacy charges, the events and the root stay unchanged (`assert_cut_on_play`, `assert_cut_on_replay_and_reset`).
The tests check this on a play space, on a rigged replay space and after a checkpoint reset.

The search for the exact cut compares two runs that differ only in the payload length of the tie.
For a limit $`L`$, $`r_1(L)`$ and $`r_2(L)`$ are the rejections of the two runs.
$`u_1(L)`$ and $`u_2(L)`$ are their usages of the three agent dimensions.
The first limit at which the two runs differ is

```math
U^{*} = \min \{\, L \mid (r_1(L), u_1(L)) \neq (r_2(L), u_2(L)) \,\}
```

The cut is $`U^{*}`$ less the scanned bytes of the reservations from the first read of the step to the payload read (`find_cut`).
The rejection alone is not monotone in $`L`$, because a byte vector is encoded one byte at a time.
So the search compares the usages too.

Retired by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so no host-work cut can inject the failure.
Merge 1 removed the injection tests `assert_cut_on_play` and `assert_cut_on_replay_and_reset` and the search `find_cut`.
The tests `space_candidate_tie_bag`, `space_candidate_tie_ordered`, `space_candidate_tie_set` and `space_candidate_tie_priority` check the tie-break itself (`rholang/tests/reified_determinism.rs:1752-1819`).

**The pattern-enforcement matrix (N3).**
For each wired row, a pattern for 42 never receives 43 in either order (`rholang/tests/reified_pattern_enforcement.rs:342-390`).
A pattern for 42 receives 42 on a fresh name.
The unsupported pairs fail at every layer: the URN, the registration, the constructor, the agent and a Rholang deploy (`rholang/tests/reified_pattern_enforcement.rs:677-817`).
The qualifiers `temp` and `seq` give `QualifierUnavailable` until P7 (F17), and for an Array family this error comes before `MissingParam` (`rholang/tests/reified_pattern_enforcement.rs`, disabled by decision 90).

*Table 78. The pattern-enforcement matrix after the joins of wave W3.*

| Row | `default` | `temp` | `seq` |
|---|---|---|---|
| the 18 wired rows: the bag, set, cell, queue, stack and priority queue of `hashmap`, `array` and `vector` | runs: a pattern for 42 never receives 43 | `QualifierUnavailable` | `QualifierUnavailable` |
| the join rows: the queue, the bag and the set of `hashmap` | runs: a join for 42 never receives 43 | `QualifierUnavailable` | `QualifierUnavailable` |
| the 6 PathMap rows: the bag, queue, stack, set, cell and priority queue of `pathmap` | runs: a pattern for 42 never receives 43 | `QualifierUnavailable` | `QualifierUnavailable` |
| the HashSet families, `hashmap:vectordb`, `vector:vectordb` | no factory | no factory | no factory |
| `pathmap:vectordb`, `array:vectordb`, `hashset:vectordb` | `UnsupportedPair` | `UnsupportedPair` | `UnsupportedPair` |

Phase 2 of the PathMap engine (section [12.16](#1216-the-pathmap-engine)) wires the PathMap families and adds their six rows.
P6 wires `hashmap:vectordb` and `vector:vectordb`, and section [15.5](#155-tests) adds their rows.
Only the HashSet families then have no factory.

**Wave W3.**
The joins batch extends both suites to the 18 wired families and to the joins.
`reified_determinism.rs` adds 7 tests (`rholang/tests/reified_determinism.rs:1353-1358`, `1364-1367`, `1388-1391`, `1396-1399`, `1458-1531`).
They check the canonical iteration of set views, of the priority-queue order, of the Array and Vector rows and of join groups.
They also inject the serialization failure into the set and the priority queue, and `prop_candidate_serialize_failure_cut_is_exact` now covers both.

Changed by [decision 89](decision-register.md#decision-89): merge 1 removed the two injection tests and `prop_candidate_serialize_failure_cut_is_exact`.
The tests `space_candidate_tie_set` and `space_candidate_tie_priority` check the tie-break of the set and of the priority queue instead.

`reified_pattern_enforcement.rs` adds 12 rows (`rholang/tests/reified_pattern_enforcement.rs:420-492`).
They are the set and the priority queue of `hashmap`, and the bag, stack, set, cell and priority queue of `array` and `vector`.
Three join rows check that `for (@42 <- a & @y <- b)` never receives the record 43 of `a`, in both orders (`rholang/tests/reified_pattern_enforcement.rs:525-611`).
The rows use the queue, the bag and the set of `hashmap`, and the records and the join waiter stay.
A join for 42 on two fresh names receives 42.
At that step, `reified_determinism.rs` held 13 tests and 3 properties, and `reified_pattern_enforcement.rs` held 23 tests and 1 property.

**Phase 2 of the PathMap engine.**
`reified_pattern_enforcement.rs` adds the six rows `pattern_enforcement_pathmap_*` (`rholang/tests/reified_pattern_enforcement.rs:1015-1095`).
A name of a PathMap space is the path of one element, so its record stays on the data channel of that path.
The waiter for 42 stays on the index channel of the name, and no COMM touches these channels or the root index channel $`I(\varepsilon)`$.
The token orders every operation of the space, so the orders of a counted discipline run across the two names.
At that step, `reified_pattern_enforcement.rs` held 29 tests and 1 property.

Today `reified_pattern_enforcement.rs` holds 35 tests and 1 property, and `reified_determinism.rs` holds 13 tests and 2 properties.

### 12.13 The set

`SetDiscipline.v` proves the 7 headlines of Table 79 with no axiom, and its 15 negative controls fail inside their expected lemmas.

*Table 79. The headlines of the set.*

| Headline | Location | Property test |
|---|---|---|
| `set_key_injective` | `SetDiscipline.v:303` | `prop_set_key_injective` |
| `set_view_dedups_equal_pars` | `SetDiscipline.v:710` | `prop_set_view_dedups_equal_pars` |
| `set_consume_retires_class` | `SetDiscipline.v:798` | `prop_set_consume_retires_class` |
| `set_retire_comm_lines_up` | `SetDiscipline.v:878` | `prop_set_retire_comm_lines_up` |
| `set_produce_fire_retires_stored_class` | `SetDiscipline.v:1157` | `prop_set_produce_fire_retires_stored_class` |
| `set_peek_restores_representative_only` | `SetDiscipline.v:1211` | `prop_set_peek_restores_representative_only` |
| `set_membership_full_compare_on_equal_hash` | `SetDiscipline.v:1280` | `prop_set_membership_full_compare_on_equal_hash` |

`rholang/tests/reified_set.rs` holds 20 tests and 9 properties, and `set.rs` holds 5 unit tests.
The property `prop_set_class_retired_any_schedule` checks the TLA+ invariant `SetClassRetired` (V6), and `prop_set_observer_calls_equal_host` compares the observer calls with the host program.
V6 runs each program `CASE_RUNS` times, because play picks at random (rule CR-1 of [decision 102](decision-register.md#decision-102)).
The host program follows each pick of the agent, so every generated program compares with its host program.

The membership test of the driver compares each candidate key with the class key once, so the driver keeps no ordered map of classes.

### 12.14 The priority queue

`PriorityQueue.v` proves 19 headlines, and `RecordEnvelope.v` adds the 2 slot headlines of the priority queue (Table 80).
The 33 negative controls of `PriorityQueue.v` and the 5 new controls of `RecordEnvelope.v` fail inside their expected lemmas.

*Table 80. The headlines of the priority queue.*

| Headline | Location | Property test |
|---|---|---|
| `pq_level_order` | `PriorityQueue.v:868` | `prop_pq_level_order` |
| `pq_unprioritized_lowest` | `PriorityQueue.v:892` | `prop_pq_level_order` |
| `pq_produce_preserves_inv` | `PriorityQueue.v:1395` | `prop_pq_no_pending_match_any_schedule` |
| `pq_consume_preserves_inv` | `PriorityQueue.v:1409` | `prop_pq_no_pending_match_any_schedule` |
| `pq_settle_oldest_first` | `PriorityQueue.v:1904` | `prop_pq_oldest_first_any_schedule` |
| `pq_restricted_waiter_in_level_queue` | `PriorityQueue.v:1926` | `prop_pq_fifo_order_any_schedule` |
| `pq_unrestricted_first_matching_level` | `PriorityQueue.v:1948` | `prop_pq_fifo_order_any_schedule` |
| `pq_fifo_within_level` | `PriorityQueue.v:2156` | `prop_pq_fifo_order_any_schedule` |
| `pq_head_blocks_within_level` | `PriorityQueue.v:2329` | `prop_pq_fifo_order_any_schedule` |
| `pq_peek_restores_head` | `PriorityQueue.v:2491` | `prop_pq_no_pending_match_any_schedule` |
| `pq_reissue_takes_level_fifo_place` | `PriorityQueue.v:2678` | `prop_pq_reissue_keeps_ord_any_schedule` |
| `pq_reentered_waiter_keeps_seniority` | `PriorityQueue.v:2721` | `prop_pq_reissue_keeps_ord_any_schedule` |
| `pq_settle_keeps_unspent_records` | `PriorityQueue.v:2869` | `prop_pq_fifo_order_any_schedule` |
| `pq_settle_terminates` | `PriorityQueue.v:3186` | `prop_pq_settle_bounded_any_schedule` |
| `pq_plan_permutation_invariant` | `PriorityQueue.v:3660` | `prop_pq_plan_permutation_invariant` |
| `pq_priority_domain` | `PriorityQueue.v:3735` | `prop_pq_priority_domain` |
| `pq_no_level_storage` | `PriorityQueue.v:3908` | `prop_pq_no_level_storage` |
| `pq_without_settle_breaks_inv` | `PriorityQueue.v:4007` | `prop_pq_no_pending_match_any_schedule` |
| `pq_settle_order_matters` | `PriorityQueue.v:4086` | `prop_pq_oldest_first_any_schedule` |
| `datum_priority_slot_roundtrip` | `RecordEnvelope.v:1506` | `prop_pq_record_slots_roundtrip` |
| `continuation_policy_slot_roundtrip` | `RecordEnvelope.v:1542` | `prop_pq_record_slots_roundtrip` |

`PriorityQueue.tla` checks `PqLevelOrder` (V17), `PqOldestFirst` (V18), `PqNoPendingMatch` (V19), `NoRecordLost` (V20), `ReissueKeepsOrd` (V21) and `TxnFiresBounded` (V22).
`MC_PriorityQueue.cfg` finds 3,534,991 states at depth 23, and `MC_PriorityQueue_Deep.cfg` finds 16,580,900 states at depth 33, with no violation.

*Table 81. The Unsafe controls of the priority-queue model.*

| Control | What it changes | Refuted invariant |
|---|---|---|
| `PqNoSettleUnsafe.cfg` | the queue never settles | `PqNoPendingMatch` |
| `PqAnyOrderUnsafe.cfg` | the settle fires any fireable lane head | `PqOldestFirst` |
| `PqReentryAtHeadUnsafe.cfg` | a re-entry always reaches the head of its level | `PqLevelOrder` |
| `PqPerPhaseCountUnsafe.cfg` | each phase of a transaction starts a count of its own | `TxnFiresBounded` |
| `PqPlanOpensAtCapUnsafe.cfg` | a plan opens at the cap with no check | `TxnFiresBounded` |

`PqReentryAtHeadUnsafe.cfg` uses a narrow universe with 7 operations, because the shortest violating trace has 7 rounds.
Each complement run holds the other invariants.

`rholang/tests/reified_priority_queue.rs` holds 27 tests and 11 properties, and `priority_queue.rs` and `record.rs` hold 16 unit tests of the priority queue.
The property `prop_pq_txn_fires_bounded_at_the_cap` reaches 54 settle jobs at the cap and 96 transactions with `FIRE_ROUND_CAP` fires.

### 12.15 The joins of one space

`JoinCascade.v` proves 17 of the 19 headlines of Table 82 with no axiom, and its 27 negative controls fail inside their expected lemmas.
`RecordEnvelope.v` proves `continuation_v2_roundtrip`, and `CounterConflict.v` proves `join_ops_race_on_every_counter`.

*Table 82. The headlines of the joins.*

| Headline | Location | Property test |
|---|---|---|
| `join_search_is_head_greedy` | `JoinCascade.v:1662` | `prop_join_search_is_head_greedy` |
| `join_produce_search_agrees_with_head` | `JoinCascade.v:2065` | `prop_join_produce_search_agrees_with_head` |
| `join_incoming_binds_once` | `JoinCascade.v:1340` | `prop_join_incoming_held` |
| `join_fires_heads_only` | `JoinCascade.v:3404` | `prop_join_fires_heads_only` |
| `join_repeated_channel_distinct_records` | `JoinCascade.v:1438` | `prop_join_nonpersistent_record_binds_once` |
| `join_set_bind_retires_class` | `JoinCascade.v:3167` | `prop_join_set_bind_retires_class` |
| `cascade_terminates` | `JoinCascade.v:4691` | `prop_cascade_terminates_any_schedule` |
| `join_txn_fires_bounded` | `JoinCascade.v:4836` | `prop_join_txn_fires_bounded_at_the_cap` |
| `cascade_restores_inv` | `JoinCascade.v:7424` | `prop_cascade_restores_inv_any_schedule` |
| `cascade_order_independent` | `JoinCascade.v:3338` | `prop_cascade_order_independent` |
| `lift_reoffer_equals_direct_comm` | `JoinCascade.v:3770` | `prop_lift_reoffer_equals_direct_comm` |
| `cascade_bumps_touched_counters` | `JoinCascade.v:4250` | `prop_cascade_bumps_touched_counters` |
| `bind_permutation_restores_order` | `JoinCascade.v:2342` | `prop_bind_permutation_restores_order` |
| `plan_then_lock_stable` | `JoinCascade.v:5917` | `prop_plan_then_lock_covers_every_staged_channel` |
| `join_reissue_keeps_bind_ords` | `JoinCascade.v:4324` | `prop_join_reissue_keeps_bind_ords` |
| `peek_join_restores_stored_candidates` | `JoinCascade.v:5350` | `prop_peek_join_restores_stored_candidates` |
| `greedy_join_can_miss_assignment` | `JoinCascade.v:1539` | `prop_greedy_join_limit` |
| `continuation_v2_roundtrip` | `RecordEnvelope.v:1734` | `prop_continuation_v2_roundtrip` |
| `join_ops_race_on_every_counter` | `CounterConflict.v:1947` | `prop_join_ops_race_on_every_counter` |

`join_produce_search_agrees_with_head` is a theorem of the search before [decision 118](decision-register.md#decision-118).
The GREEDY part of `prop_join_produce_search_agrees_with_head` runs for a non-persistent x only, and the allowed set checks a persistent x.

The cascade invariant (CI) has one argument for every discipline that cascades: the head-only disciplines (decision 11) and the set (decision 50).
CI says that every fireable waiter has a dirty collection.
At the start, the settle before the plan makes the scope dirty.
Each waiter that is fireable at the start binds a collection of the scope (a premise of the headline).
When the settle ends without a stop, NEXT-FIRE finds nothing, so INV_head holds, and CI holds with no dirty collection when the plan opens.

Each step keeps CI.
A fire or a store makes dirty the collections that it changes, and a waiter away from those collections keeps its fireability.
A park adds a waiter that is not fireable, and TOUCH changes no record and no waiter.
A retirement of a set removes records of the bound collections only, and these collections are dirty.
When NEXT-FIRE finds nothing, CI gives INV_head: no waiter is fireable, guarded waiters included.

A bag needs no cascade.
A removal from a bag never makes greedy succeed (`ref_fill_mono`).
OFFER stores a record only when no waiter of its collection fires, and RECEIVE parks a waiter only when greedy finds no match for it.
So INV_scan holds at every end (the bag clause of `cascade_restores_inv`).

The monotonicity of plan 3.6 fails for a set (finding F-JF-1).
In the old search of the model, a class sits at the place of its first member.
The class moves when that member leaves while a persistent member stays.
In the code, a class has no place of its own, because the window of a set is every record ([decision 102](decision-register.md#decision-102)).
`set_join_class_shift_breaks_inv_scan` computes a transaction of the set without a cascade: it starts with INV_scan and ends without it (`~ INV_scan`).
Decision 50 makes joined set collections cascade, and the same lemma computes that RUN-JOIN then ends with INV_head.

The engine follows the alignment points of 2026-10-07.
A settle job has no plan, and it loads its pending second sends before any fire (DV-1).
The plan opens only below the fire cap (DV-2).
A peek fire sends the element in flight again, also when it is persistent (DV-3, decision 30).
A stop that owes nothing re-issues its resume only (DV-5).
The element of the operation never stays in the pending second sends of a settle job (A1).

`JoinCascade.tla` checks `QuiescentNoPendingMatch`, `JoinFiresHeadsOnly`, `NonPersistentBoundOnce`, `IncomingHeld`, `CascadeMeasureDecreases`, `TxnFiresBounded`, `NoRecordLost`, `ReissueKeepsBindOrds` and `TouchedCountersBumped` on the queue, the stack, the bag and the set (Table 83).

*Table 83. The safe configurations of the join model.*

| Configuration | Discipline and bounds | States | Depth |
|---|---|---|---|
| `MC_JoinCascade_Queue.cfg` | queue, c1 and c2, all four groups, patterns a and any, guard none, 4 rounds | 3,554,626 | 5 |
| `MC_JoinCascade_Stack.cfg` | stack, c1 and c2, all four groups, pattern any, guards none and onlyB, 4 rounds | 901,390 | 5 |
| `MC_JoinCascade_Bag.cfg` | bag, c1 and c2, groups <c2>, <c1,c2> and <c1,c1>, patterns a and any, guards none and onlyB, 4 rounds | 20,853,878 | 5 |
| `MC_JoinCascade_Set.cfg` | set, c1, groups <c1> and <c1,c1>, patterns a and any, guard none, 5 rounds (the class move) | 3,919,424 | 6 |

Every configuration uses the payloads a and b, a cap of 2 fires, and persistent and peek operations, and no configuration finds a violation.

*Table 84. The Unsafe controls of the join model.*

| Control | What it changes | Refuted invariant |
|---|---|---|
| `NoLiftUnsafe.cfg` | the drain has no cascade | `QuiescentNoPendingMatch` |
| `NoSetCascadeUnsafe.cfg` | the set has no cascade (decision 50 reverted) | `QuiescentNoPendingMatch` |
| `PlainRestoreUnsafe.cfg` | a second send is stored plainly | `QuiescentNoPendingMatch` |
| `StoredRecordTwiceUnsafe.cfg` | the search ignores its claims | `NonPersistentBoundOnce` |
| `IncomingTwiceUnsafe.cfg` | the incoming record binds at every matching position | `IncomingHeld` |
| `HeadOnIncomingOnlyUnsafe.cfg` | the produce side checks one head only | `JoinFiresHeadsOnly` |
| `JoinPerPhaseCountUnsafe.cfg` | each phase starts a fire count of its own | `TxnFiresBounded` |
| `RestoreDroppedUnsafe.cfg` | a peek fire sends nothing again | `NoRecordLost` |
| `JoinReissueFreshOrdsUnsafe.cfg` | a re-issued persistent receive carries no ords | `ReissueKeepsBindOrds` |
| `LazyTouchUnsafe.cfg` | TOUCH bumps the own collections only | `TouchedCountersBumped` |
| `PeekPersistUnsafe.cfg` | a receive peeks and persists | `CascadeMeasureDecreases` |

Each complement run holds the other invariants.
`NoSetCascadeUnsafe.cfg` uses 5 operations, because the class move needs three records, a parked join and a receive.

**The suites.**
`rholang/tests/reified_joins.rs` holds 37 tests of the join engine.
They cover the search of each discipline, the classes and the retirement of the set, the heads, the cascade and its round cap.
They also cover the aborts of cross-space joins, merge check 3 for a parked join, replay and restart.
`space_joins_queue_programs_run_as_joins` runs as joins the five programs of the P4 test `space_queue_join_rejected`, which decision 29 disabled (`rholang/tests/reified_joins.rs:2999-3093`).

`rholang/tests/reified_join_props.rs` holds 24 properties and the negative control `reference_model_reports_owed_pairs`.
The properties are the 19 of Table 82, one each for `NoRecordLost`, `QuiescentNoPendingMatch` and `CascadeMeasureDecreases`, `prop_join_engine_agrees_with_drivers_without_joins`, and `prop_racing_jobs_equal_a_serial_order`.
Each property runs 64 cases with the fixed P5 seed.

**The store seams.**
The record methods of `JoinSource` ([design N12.11](design.md#n1211-the-seam-of-a-store)) must leave the keyed engine unchanged, and the oracle properties of `rholang/tests/reified_join_props.rs` guard this.
[Decision 125](decision-register.md#decision-125) retired the differential `join_seams_keyed_differential`, because its golden `test-vectors/reified-join-seams-v1.json` and its stored logs predate decision 118.
Its replay half needed the legacy replay mode, which step D retired.

### 12.16 The PathMap engine

Phase 1 of wave W3 adds the PathMap store, its markers and its delivery plans ([design N13](design.md#n13-wave-w3-of-p5-the-pathmap-engine), [PathMap delivery](pathmap-prefix-delivery.md)).
`PathMapPrefix.v` proves the 10 headlines of Table 85 in addition to the 6 headlines of section [12.7](#127-the-pathmap-layer), with no axiom.
Its 35 new negative controls fail inside their expected lemmas, and the 17 controls of wave W2 still fail inside theirs.

*Table 85. The headlines of the PathMap engine (Phase 1).*

| Id | Headline | Location | Property test |
|---|---|---|---|
| R97 | `marker_record_roundtrip` | `PathMapPrefix.v:1356` | `prop_marker_record_roundtrip` |
| R98 | `vehicle_carries_payload` | `PathMapPrefix.v:1388` | `prop_vehicle_carries_payload` |
| R99 | `path_element_rules` | `PathMapPrefix.v:1461` | `prop_path_element_rules` |
| R100 | `delivery_vehicle_single_channel` | `PathMapPrefix.v:1917` | `prop_pathmap_delivery_is_single_channel` |
| R101 | `prefix_contact_anchored` | `PathMapPrefix.v:1954` | `prop_candidates_cover_the_prefix_in_key_order` |
| R102 | `peek_restores_delivered_marker` | `PathMapPrefix.v:2016` | `prop_marker_invariant_preserved`, `prop_waiter_prefixes_are_most_specific_first` |
| R103 | `no_match_remains` | `PathMapPrefix.v:2386` | `prop_candidates_cover_the_prefix_in_key_order`, `prop_waiter_prefixes_are_most_specific_first`, `prop_pathmap_no_match_remains_any_schedule` |
| R104 | `marker_invariant_preserved` | `PathMapPrefix.v:2566` | `prop_marker_invariant_preserved` |
| R105 | `heads_no_match` | `PathMapPrefix.v:3044` | `prop_pathmap_head_cascade_leaves_no_fireable_head` |
| R106 | `token_ord_reentry` | `PathMapPrefix.v:3132` | `prop_pathmap_token_orders_reenter_at_their_place` |

The integration suite `rholang/tests/reified_pathmap.rs` of Phase 2 holds the four properties of Table 85 that Phase 1 left pending, and `prop_pathmap_merge_detects_prefix_contact` of V25.
Deterministic witness tests cover these headlines too, for example `a_removal_retires_the_record_and_every_other_marker` and `head_orders_take_the_heads_of_a_path`.

`PathMapPrefix.tla` runs the bag discipline on prefixes, with the second send of Rule E and a fork into two branches that merge under check #2.
It checks `NoMatchRemains` (V23), `MarkerCount` (V24) and `MergeDetectsPrefixContact` (V25), and Table 86 lists its configurations.

*Table 86. The configurations of the PathMap engine model.*

| Configuration | Bounds | Distinct states | Result |
|---|---|---|---|
| `MC_PathMapPrefix.cfg` | four paths, all patterns, three operations | 341,931 at depth 4 | no violation |
| `MC_PathMapPrefix_Peek.cfg` | a chain of three paths, four operations | 51,074 at depth 5 | no violation |
| `MC_PathMapPrefix_Merge.cfg` | four paths, two operations, then a fork of two branches | 320,034 at depth 4 | no violation |

*Table 87. The Unsafe controls of the PathMap engine model.*

| Control | What it changes | Refuted invariant |
|---|---|---|
| `SpaceWideIndexUnsafe.cfg` | every marker on one space-wide index channel | `MergeDetectsPrefixContact` |
| `PathMapExactPathOnlyUnsafe.cfg` | a send meets the waiters of its exact path only | `NoMatchRemains` |
| `PathMapNoRetireUnsafe.cfg` | a delivery removes only the marker of its COMM | `MarkerCount` |
| `PathMapMarkerNotRestoredUnsafe.cfg` | the second send does not restore the marker of its COMM | `MarkerCount` |

Each complement run holds the other invariants.
A run with three operations and a fork after every receive passed 63 million states before it was stopped.
So the merge configuration forks after two operations.

The modules `markers.rs`, `delivery.rs` and `outer/pathmap.rs` hold 25 unit tests, 7 of them properties.
The test `pathmap_segment_codec_matches_epm1_vectors` checks the channel ids of the store against the EPM1 transcription vectors.

**Phase 2.** The prefix source `spaces/pathmap/join.rs` runs every PathMap operation on the join engine ([design N13](design.md#n13-wave-w3-of-p5-the-pathmap-engine)).
It also runs the joins over prefixes of wave W4, and five unit tests in the module check its keys and depths.

Phase 2 adds no headline to `PathMapPrefix.v`, whose 16 headlines keep their lines, and its 52 negative controls still fail inside their lemmas.
An addendum of the module traces each method of the prefix source to its definitions.
It also records the marker authority and the restore of FINISH.
`PathMapPrefix.tla` does not change, because it models no fire cap and the engine adds no modeled step.

`rholang/tests/reified_pathmap.rs` holds 37 tests and 5 properties.
Section [11.4](pathmap-prefix-delivery.md#114-integration-tests-and-properties) of the PathMap delivery describes the tests, and its Table 6a lists the properties.
The tests drive the six PathMap families through the agent and through Rholang programs.
They cover the FIPS example, the unit rule, the most specific waiter, the markers, the vehicle, the merge contact, replay, restart and the legacy charges.
Three cap tests check the restore of FINISH: the owed markers return before the commit, and a stale carried offer stores nothing.
The invariant map now has no pending property.

### 12.17 Running the P5 checks

To run the P5 checks, do these steps from the repository root, after the preparation of section [10.1](#101-preparation):

1. Run `cargo fmt --all -- --check`, `cargo clippy -p rholang --lib --tests -- -D warnings` and `cargo check --workspace --all-targets`.
2. Run `scripts/check-reified-rspaces-proofs.sh` and `scripts/check-reified-rspaces-tla-invariants.sh`.
3. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P5`.
4. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p5.json`.
5. Run `python3 scripts/verify-reified/check-complete.py --phase p5` and `check-complete.py --production-scan`.
6. Run `python3 scripts/verify-reified/check-footprint.py --policy p5`.
7. Run `python3 scripts/verify-reified/check-consensus-checklist.py --milestone p5`.
8. Run `cargo test -p rholang --test <suite>` for each suite of Table 88, and `cargo test -p rholang --lib`.
9. Run `python3 scripts/verify-reified/doc_lint.py` and `docs/rspace/reified-rspaces/diagrams/render.sh --check`.
10. Run `cargo build --release -p node`.

Run each cargo command under the resource limits of section [10.3](#103-rust-suites), and write its log under `target/`.
Step 10 is necessary because `cargo check` computes no layout of an async state machine ([design N1](design.md#n1-module-map-and-hook-lines)).

*Table 88. The P5 suites.*

| Suite | Tests | Section |
|---|---|---|
| `reified_queue_parity` | 6 | [12.1](#121-the-queue-parity-golden) |
| `reified_p5_harness` | 2 | [12.2](#122-the-engine-spine-s1) |
| `reified_engine_props` | 19 | [12.3](#123-the-engine-models) |
| `reified_bag` | 29 | [12.4](#124-the-bag-and-the-scan-driver) |
| `reified_cell` | 19 | [12.5](#125-the-cell) |
| `reified_array_vector` | 36 | [12.6](#126-the-array-and-vector-stores-and-the-allocator) |
| `reified_families` | 17 | [12.8](#128-the-families) |
| `reified_hooks_p5` | 10 | [12.9](#129-the-receive-queries-and-the-allocation-jobs) |
| `reified_stack` | 31 | [12.10](#1210-the-stack-and-the-fire-count-of-a-transaction) |
| `reified_merge_p5` | 29 | [12.11](#1211-the-merge-of-the-p5-families) |
| `reified_determinism` | 15 | [12.12](#1212-determinism-and-the-pattern-enforcement-matrix) |
| `reified_pattern_enforcement` | 36 | [12.12](#1212-determinism-and-the-pattern-enforcement-matrix) |
| `reified_set` | 29 | [12.13](#1213-the-set) |
| `reified_priority_queue` | 38 | [12.14](#1214-the-priority-queue) |
| `reified_joins` | 37 | [12.15](#1215-the-joins-of-one-space) |
| `reified_join_props` | 25 | [12.15](#1215-the-joins-of-one-space) |
| `reified_pathmap` | 42 | [12.16](#1216-the-pathmap-engine) |

The unit tests of the PathMap layer and of the PathMap engine (sections [12.7](#127-the-pathmap-layer) and [12.16](#1216-the-pathmap-engine)) run in `cargo test -p rholang --lib`.

## 13. Decision 47: spaces in native execution

[Decision 47](decision-register.md#decision-47) runs spaces in native execution, the default path of protocol version 6.
This section verifies the native replay backend of spaces, the metered view reads of the substrate, and the scheduling of space intents.
Section [11.11](#1111-native-execution-of-decisions-46-and-47) verifies the availability rule of the runtime, and the [findings](findings/native-execution-cost-accounting.md) record five items for the cost-accounting owner.

### 13.1 What decision 47 proves

[Native play](glossary.md#native-play) stages each space operation with [metered view reads](glossary.md#metered-view-read) and records a [journal row](glossary.md#journal-row) for it.
[Native replay](glossary.md#native-replay) replays each staged operation against its row through the [native backend](glossary.md#native-backend) of the session.
The checks of this section establish five properties:

1. Native replay over the journal of native play reproduces play: the observer calls, the effects, the status, and one row for each operation (H24, T8).
2. A recorded denial gives the failure of play, with the operations before it applied (H25).
3. A tampered or forged row fails closed with no effect (H26, T8). Disabled by [decision 90](decision-register.md#decision-90) (DR-132): `NoDeadlock`. The invariant `NoHang` of the `txn` scenarios of `NativeReplayStall.tla` checks that no wait stays undetected. When no task can act, replay holds a stall verdict or a pending declaration.
4. Disabled by [decision 89](decision-register.md#decision-89) (DR-131): H27, because no view load is metered.
5. Disabled by [decision 90](decision-register.md#decision-90) (DR-132): `NoBlockedReadiness`, because the scheduler and its conflict groups are gone. Under [decision 92](decision-register.md#decision-92), the rows of one space form one chain, so replay runs the transactions of that space in play order. `SpaceReplayOrder.tla` checks this order with `NoStall`, `NoFailClosed`, `Agreement` and `ExactRows`.

### 13.2 Rocq models

`EventCorrelation.v` models the protocol of `NativeBackend::apply_op` over abstract operations, a store, COMMs, footprints, and a budget decision function of the call history.
Native play and native replay share that function, because native replay runs the contract of play.
The section `NativeReplay` defines native play, the outcome fit, and native replay.
Native replay has six steps: the row, the footprint, the fit, the introduction, the candidate with the COMM, and then the effects of play.
Disabled by [decision 89](decision-register.md#decision-89) (DR-131): the section `ViewCharges` defined a view load over a cache and a history, with the meter `accept_all`. The section stays in `EventCorrelation.v` as a comment.

*Table 89. The Rocq headlines of decision 47.*

| Id | Headline | Statement |
|---|---|---|
| H24 | `native_replay_reproduces_play` (`EventCorrelation.v:9000`) | Over the rows of native play, native replay makes the calls, the effects and the status of play. Play records one row for each operation that it runs. |
| H25 | `native_replay_denial_keeps_prefix` (`EventCorrelation.v:9046`) | When play runs out of phlo at operation k, native replay ends with OutOfPhlogistons, the calls of play, and the store of the first k operations. |
| H26 | `native_replay_fails_closed` (`EventCorrelation.v:9091`) | No ready row, a forged footprint, an outcome that does not fit, and another candidate each end before any effect. Another candidate also leaves its COMM unobserved. |
| H27 | `view_charge_cache_independent` | Disabled by [decision 89](decision-register.md#decision-89) (DR-131): no view load is metered, so the headline is a comment in `EventCorrelation.v`. |

The lemma `native_denial_premise_satisfiable` (`EventCorrelation.v:9279`) shows a run that satisfies the premise of H25, so H25 is not vacuous.
`EventCorrelation.v` kept 21 closed headlines at that step, and the gate then expected 246 closed headlines in total.

### 13.3 TLA+ model NativeReplay.tla

The user placed the TLA+ models of decision 47 in a new module, `NativeReplay.tla`, so `CheckpointReplay.tla` and its 20 configurations stay unchanged.
The module holds two specifications, and each configuration picks one.
`OutcomeSpec` replays every transaction of up to three stores and fires at every phlo limit up to 6.
Its journal is honest, or it has one tampered well-formed row.
`ScheduleSpec` runs five intents of two spaces and two host operations, with stripes that collide and every footprint-consistent forgery of a space row.

*Table 90. The configurations of NativeReplay.tla.*

| Configuration | Specification | Invariants | Result |
|---|---|---|---|
| `MC_NativeReplay_Outcome.cfg` | `OutcomeSpec` | `NativeReplayOutcomeEqual` (T8) | Holds, 12,630 distinct states |
| `MC_NativeReplay_Schedule.cfg` | `ScheduleSpec` without the native key | `NoBlockedReadiness`, `NoDeadlock` | Disabled by decision 90 (DR-132). The last run held, 1,741 distinct states. |
| `MC_NativeReplay_Schedule_NativeKey.cfg` | `ScheduleSpec` with the native key | `NoBlockedReadiness`, `NoDeadlock` | Disabled by decision 90 (DR-132). The last run held, 283 distinct states. |
| `TamperedOutcomeUnsafe.cfg` | `OutcomeSpec` | `NativeReplayOutcomeEqual` | Refuted |
| `NoSpaceKeyUnsafe.cfg` | `ScheduleSpec` | `NoBlockedReadiness` | Disabled by decision 90 (DR-132). The last run refuted the invariant. |
| `WaitUnderLocksUnsafe.cfg` | `ScheduleSpec` | `NoDeadlock` | Disabled by decision 90 (DR-132). The last run refuted the invariant. |
| `NoInvalidateUnsafe.cfg` | `ScheduleSpec` | `NoDeadlock` | Disabled by decision 90 (DR-132). The last run refuted the invariant. |

Changed by [decision 90](decision-register.md#decision-90): DR-132 removed the deterministic scheduler that `ScheduleSpec` models, so its configurations and controls are commented out.
The rows of `ScheduleSpec` above record their last runs.
The gate now checks `OutcomeSpec`, and the `txn` scenarios of `formal/tlaplus/cost_accounted_rho/NativeReplayStall.tla` check the readiness wait of a space transaction.

Before [decision 90](decision-register.md#decision-90), the safe scheduling configuration had no native key, so `NoBlockedReadiness` rested on the key [2]||sid of [I-11](decision-register.md#i-11) alone.
The key [2, 0] of native execution was a second guarantee and not a premise, as design v2 stated.

### 13.4 Negative controls

*Table 91. The negative controls of decision 47.*

| Control | Kind | What it changes | Must fail in |
|---|---|---|---|
| `ec-native-searches-again` | Rocq mutant | The backend fires against any recorded candidate, as a search of the candidates again would. | `native_replay_fails_closed` |
| `ec-native-ignores-denial` | Rocq mutant | The backend applies an operation whose row records a denial. | `native_replay_reproduces_play` |
| `ec-native-effect-before-prepare` | Rocq mutant | The backend changes the store before it checks the candidate. | `native_replay_fails_closed` |
| `ec-view-charges-on-miss-only` | Rocq mutant | Disabled by [decision 89](decision-register.md#decision-89) (DR-131): no view load is metered. | None |
| `TamperedOutcomeUnsafe` | TLC | Replay skips the outcome and candidate checks. | `NativeReplayOutcomeEqual` |
| `NoSpaceKeyUnsafe` | TLC | Disabled by decision 90 (DR-132). Space intents lost [2]\|\|sid and [2, 0]. | None |
| `WaitUnderLocksUnsafe` | TLC | Disabled by decision 90 (DR-132). A space transaction waited for a row while it held its stripes. | None |
| `NoInvalidateUnsafe` | TLC | Disabled by decision 90 (DR-132). The epoch closure retired with [decision 124](decision-register.md#decision-124). | None |

The four Rocq mutants pass the gate, which now runs 361 negative checks.
Of the TLC controls of this table, `TamperedOutcomeUnsafe` still runs, and the `txn` scenarios of `NativeReplayStall.tla` have controls of their own.
The Rust control of the epoch closure retired with the closure. With the closure disabled, that control failed with "native replay hangs: space row 29, host row 54" (`target/verification/reified-rspaces/d47/step4/negative-control-no-invalidate.log`).

### 13.5 Property-based tests

The phase D47 of the [invariant map](glossary.md#invariant-map) maps each headline and invariant of decision 47 to a property.
The model map `formal/reified-rspaces-model-map-d47.json` maps the Rust items to them.
Each property runs 64 cases with the fixed seed `0x0D47_5EED_2026_1007` and keeps no failure file.
A plan is a list of transactions of one to three sends and receives over three channels, and the agent's rule decides each staged operation.

*Table 92. The properties of decision 47.*

| Property | Covers | What it checks |
|---|---|---|
| `prop_native_space_replay_reproduces_play` | H24, T8 | Native replay commits the receipts, the store and the produce counters of play, and uses one row for each operation. |
| `prop_native_space_replay_denial_keeps_prefix` | H25 | A recorded denial at one operation fails the commit with OutOfPhlogistons, and applies the operations before it. |
| `prop_native_space_replay_fails_closed` | H26, T8 | A misfit outcome, another candidate, or a row that is not ready fails the commit closed with the prefix applied. The failure leaves the epoch open, and a waiter of its row parks counted. |

The three properties are in `native_session/space.rs`.
The witness tests of the map are the deterministic tests of sections 13.6 and 13.7.

### 13.6 The native certification suite

The suite `reified_native_spaces` certifies space deploys as proposer self-certification and validator replay do, at the v6 limits of the offered funded protocol.
Its harness, `rholang/tests/support/native.rs`, restates the derivations of `production_limits.rs`, because a rholang test cannot depend on casper.
It encodes the budget recording and the journal into the evidence wire and decodes them.
It then runs the journal check, the trace binding, the native replay environment, its evaluation, the completeness check, the usage, and the exported root.

*Table 93. The tests of the native certification suite.*

| Test | Location | What it checks |
|---|---|---|
| `space_native_replay_equal_{hashmap,pathmap,array,vector}` | `reified_native_spaces.rs:116-125` | Each of the 24 families plays natively without error and delivers its results. Native replay reproduces the errors, a complete journal, the usage, the evidence and the root. |
| `space_native_journal_rows_per_operation` | `reified_native_spaces.rs:242` | One row for each produce and consume of the log and one COMM record for each COMM. Changed by [decision 92](decision-register.md#decision-92) (DR-132): a space row has no sub-order segment, and the rows of one space form one chain of predecessors in play order. |
| `space_native_handle_calls_after_factory` | `reified_native_spaces.rs:251` | The factory parks the handle first, and each handle call follows the previous operation on the handle. |
| `space_native_persistent_retry_rows` | `reified_native_spaces.rs:320` | A persistent element offered again in flight is a retry of a space row, and native replay consumes the retry. |
| `space_native_denial_replay` | `reified_native_spaces.rs:607-627` | Out of phlo at each charged attempt of the largest space transaction, found by bisection on the limit, play and native replay agree. |
| `space_native_scope_reset_after_restore` | `reified_native_spaces.rs:724` | A second evaluation after a restore reproduces play. |
| `space_native_forged_predecessor_fails_closed` | `reified_native_spaces.rs:760` | The journal check rejects a forged predecessor, and a matching forged footprint fails closed at the footprint check. |
| `space_native_forged_footprints_never_hang` | `reified_native_spaces.rs:876` | Every forgery of a space row on a later host row ends within 60 s and is rejected. |

The unit tests of the backend add `native_space_replay_rejects_another_valid_candidate` (`native_session/space.rs:3338`).
Disabled by [decision 90](decision-register.md#decision-90) (DR-132): the scheduler and its tests `space_native_single_conflict_group` and `space_native_space_key_groups` are gone.

**The random picks suite.**
Play picks at random among equal candidates ([decision 102](decision-register.md#decision-102)), and each pick reaches native replay as a recorded row.
The suite shows that play picks each candidate, that replay follows the record of its own run, and that a forged record fails closed.
Each test of `reified_native_random_picks.rs` plays Rholang deploys natively on the racing runtimes with 0, 2 and 8 workers ([decision 111](decision-register.md#decision-111)).

A pick test makes 200 runs on each runtime.
A candidate is missing from every run with a chance of at most $`3 \cdot (2/3)^{200}`$, about $`2 \cdot 10^{-35}`$.
An agreement, rollback or park test makes 64 runs on each runtime.
An outcome with a chance of $`1/2`$ is missing with a chance of $`2^{-64}`$.
The agreement property plays 512 cases over 13 families on each runtime.
It misses a pick of a two-candidate family with a chance of about $`4.7 \cdot 10^{-11}`$ on one runtime, and of about $`1.4 \cdot 10^{-10}`$ over the three runtimes.

*Table 93a. The tests of the random picks suite ([decision 102](decision-register.md#decision-102)).*

| Test | Location | What it checks |
|---|---|---|
| `space_bag_play_picks_each_of_three_records` | `reified_native_random_picks.rs:504` | A receive on a bag binds each of three equal records over the runs. |
| `space_bag_play_picks_each_of_three_waiters` | `reified_native_random_picks.rs:511` | A send on a bag fires each of three equal waiters over the runs. |
| `space_set_play_picks_each_of_three_classes` | `reified_native_random_picks.rs:518` | A receive on a set binds each of three classes over the runs. |
| `space_join_window_play_picks_each_of_three_records` | `reified_native_random_picks.rs:525` | A join binds each of the three equal records of its window over the runs. |
| `space_vectordb_play_picks_each_of_three_best_ties` | `reified_native_random_picks.rs:535` | A ranked receive on a VectorDB binds each of the three records with the best score. No run binds the record with a worse score. |
| `space_vectordb_plain_read_picks_each_of_three_records` | `reified_native_random_picks.rs:542` | A receive with no query on a VectorDB binds each of three records over the runs. |
| `space_bag_play_does_not_follow_the_canonical_order` | `reified_native_random_picks.rs:551` | At least one run binds a record that is not the first record of DR-75. |
| `space_join_on_one_collection_twice_replays_its_own_record` | `reified_native_random_picks.rs:571` | A join that names one collection twice binds the two first records of DR-75 in every run, and the third record stays. |
| `space_guarded_receive_park_replays_under_either_pick` | `reified_native_random_picks.rs:609` | A guard admits one of two records, so the receive fires or parks by its pick. Replay parks a `Stored` row without a search. |
| `prop_space_random_play_agrees_with_native_replay` | `reified_native_random_picks.rs:750` | Each case certifies through its own native replay. The phlo, the byte observations, the authority events and the root of play and replay are equal. A random family shows two or more outcomes, and every other family shows exactly one. |
| `space_vetoed_bag_join_on_a_repeated_collection_restores_every_datum` | `reified_native_random_picks.rs:770` | The guard of a join on one collection refuses every tuple. The send still fires another join with both records, so a refused tuple leaves every record visible. |
| `space_guarded_join_park_with_a_theory_replays` | `reified_native_random_picks.rs:804` | A theory counts as a veto for a join. The join fires or parks by its pick, and replay parks a `Stored` row without a search. |
| `set_cascade_fires_the_guarded_receive_that_a_vetoed_pick_parked` | `reified_native_random_picks.rs:838` | A pick that fails its guard parks a receive. A take by a second receive then fires the parked receive through the set cascade, in one transaction. The test adds a join that never fires, because the one-bind route has no cascade. |
| `racing_space_play_agrees_with_native_replay` | `native_runtime/tests/random_candidate_order.rs:873` | Each space family plays once and replays twice, with equal phlo, equal byte observations, an equal root and an idle progress word. |
| `forged_stored_row_on_an_unguarded_send_fails_closed` | `reified_native_owner_rows.rs:8224` | A forger edits the row of a firing send to `Stored` and removes its COMM records. The waiter has no guard and no theory, so replay fails closed. |
| `space_seq_concurrent_after_a_pick_restages_in_dr75_order` | `spaces/generic.rs:11119` | After a pick, `SeqConcurrent` restages its records in the order of DR-75. |
| `space_r_a_resets_the_pathmap_source_state` | `spaces/pathmap/join.rs:5010` | A restage after a failed staging clears the paths, the root flag, the owed second sends and the change flag of the PathMap source. |

Only the tests of the crate can read the progress word of native replay, so the racing property is in the crate.
The last two tests are unit tests, because no deterministic Rholang program reaches a restage in those stores.
Four claims of the suite had tests before it, and all four tests are in `reified_native_owner_rows.rs`:

- A forged space row outside the allowed set fails closed in `forged_ranked_name_outside_the_allowed_set_fails_closed` and `forged_matched_row_that_its_guard_refuses_fails_closed`.
- `cascade_r_a_canonical_restage_replays` covers the guarded VectorDB join at capacity.
- `stored_send_row_skips_a_vetoing_join_waiter` covers the guarded send to a waiter with two binds.
- `space_r_a_restages_the_anchor_first_of_a_stop_reissue` covers the re-issue after a Stop.

### 13.7 The forged-journal probe and the epoch closure

The journal check derives the predecessors of each row from the footprints, so a footprint-consistent forgery passes it.
A probe of 2026-10-07 forged the journal of a queue deploy of 37 rows.
Each forgery added a channel of a later host row to a space row.
Of 109 forgeries, 45 replays ended and were rejected, and 64 replays hung.
The forged space row failed closed, but its ticket only returned the row to the available state, so the later host operation waited forever.

Commit `c6cb371ba` adds the [epoch closure](glossary.md#epoch-closure): `NativeBackend::apply_op` closes the epoch when a staged operation fails, except after a published denial.
Every waiting operation then wakes and fails, and the certification fails closed.
The test `space_native_forged_footprints_never_hang` now ends every forgery.
The control `NoInvalidateUnsafe` of `NativeReplay.tla` showed the hang of the code before the fix, and [decision 90](decision-register.md#decision-90) disabled it.

*Retired by [decision 124](decision-register.md#decision-124): no failure closes the epoch now. A waiter of a failed row parks as a counted waiter of the base stall rule.*

The probe also forged host rows on later host rows: 66 of 111 replays ended and 45 hung, with no space row involved.
That lost wake-up is in the host path of native replay, outside this campaign, and the [findings](findings/native-execution-cost-accounting.md#6-f-47-4-a-failed-host-operation-leaves-its-waiters-waiting) record it as F-47-4.

### 13.8 Measured facts

- Native execution stamps the cost authority of the deploy into the data of each produce. So operation identities, the order of [decision 41](decision-register.md#decision-41) for bag and set candidates, and the root differ between native and legacy play. The suite therefore compares native play with native replay only.
- [Decision 89](decision-register.md#decision-89) removed host-work metering. Before it, native replay reserved about 1.2 MB of `VerificationBytes` for each budget attempt, after about 36 MB for the environment. The v6 limit bounded a certified deploy near 190 attempts ([M-47-1](findings/native-execution-cost-accounting.md#7-m-47-1-verification-bytes-of-native-replay)).
- Before that decision, a certification had one host-work budget, and a restore did not refund it. So `space_native_scope_reset_after_restore` keeps a smaller program, because two evaluations of a family program exceeded the limit.

### 13.9 Running the decision-47 checks

To run the decision-47 checks, do these steps from the repository root, after the preparation of section [10.1](#101-preparation):

1. Run `scripts/check-reified-rspaces-proofs.sh` and `scripts/check-reified-rspaces-tla-invariants.sh`.
2. Run `cargo test -p rspace_plus_plus --lib -- native_session::space` and `cargo test -p rholang --lib -- reified_schedule`.
3. Run `cargo test -p rholang --test reified_native_spaces` and `cargo test -p rholang --test reified_native_fail_closed`.
4. Run `python3 scripts/verify-reified/check-invariant-map.py --phase D47`.
5. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-d47.json`.
6. Run `python3 scripts/verify-reified/check-footprint.py --policy d47` and `check-complete.py --phase d47`.
7. Run `python3 scripts/verify-reified/check-consensus-checklist.py --milestone d47`.

## 14. Phase P6, step 2: the exact numeric core

[Decision 54](decision-register.md#decision-54) makes every consensus decision of a VectorDB space exact.
Step 2 of the P6 design adds the exact numeric core, `rholang/src/rust/interpreter/tensor/`, and the VectorDB driver of step 3 uses it.
This section records the formal model of the core, its cross-witnesses, its reference vectors and its tests.

### 14.1 What step 2 proves

The core decides each bound and each order of the six metrics with exact rationals, and it never takes a root.
For a query vector $`q`$ and a record vector $`e`$, let $`u = q \cdot e`$ and $`N = \lVert q \rVert^2 \lVert e \rVert^2`$.
The value $`\mathrm{RN}_{53}(x)`$ is the binary64 value nearest to $`x`$, with ties to even.
The checks of this section establish six properties:

1. The squared forms of cosine and euclidean decide the real comparisons (S1 to S3).
2. The bounds are monotone, and the kernels satisfy their metric laws (S4 to S8, S12).
3. A cosine lies in $`[-1, 1]`$ (S9).
4. The order of each metric is a total preorder, and the selection order is a strict total order (S10, S13).
5. Top-k and list mode are deterministic, and they need the tie-break by rank (S14 to S16).
6. Every delivered value is $`\mathrm{RN}_{53}`$ of the exact value (sections 14.4 and 14.6).

### 14.2 The Rocq model Similarity.v

The cosine of two rational vectors is usually irrational, because $`\lVert q \rVert \, \lVert e \rVert`$ is a square root.
So `Similarity.v` proves its decisions in every ordered commutative ring with a decidable order, and the real numbers are such a ring.
With $`s = \lVert q \rVert \, \lVert e \rVert > 0`$, the real comparison and the decision of `within` are:

```math
\cos(q, e) \ge t \iff t\,s \le u,
\qquad
\mathit{cosine\_within}(u, t, N) \iff
(u \ge 0 \land t < 0) \lor
(u \ge 0 \land t \ge 0 \land t^2 N \le u^2) \lor
(u < 0 \land t < 0 \land u^2 \le t^2 N).
```

Headline S1 states that the two sides agree when $`s^2 = N`$, so the decision needs no root.
Headline S11 shows that an embedding of ordered rings keeps the decisions, so the rational decision of the Rust code is the real decision.
Part 5 of the module discharges every hypothesis with the canonical rationals `Qc`, which model `num_rational::BigRational`, and with the embedding of `Z` into `Qc`.

*Table 94. The Rocq headlines of P6 step 2 (formal/rocq/reified_rspaces/theories/Similarity.v).*

| Id | Headline | Statement |
|---|---|---|
| S1 | `cosine_squared_form_iff` (`Similarity.v:412`) | For $`s > 0`$, $`t\,s \le u`$ holds exactly when $`\mathit{cosine\_within}(u, t, s^2)`$. |
| S2 | `cosine_order_squared_form` (`Similarity.v:471`) | With $`s_i^2 = \lVert q \rVert^2 n_i`$, the real order $`u_1 s_2 \le u_2 s_1`$ holds exactly when the order of `better` holds. |
| S3 | `euclidean_radius_squared_form` (`Similarity.v:545`) | For a distance $`d \ge 0`$, $`d \le r`$ holds exactly when $`r \ge 0`$ and $`d^2 \le r^2`$. |
| S4 | `threshold_monotone` (`Similarity.v:565`) | A lower threshold admits every record that a higher one admits (cosine, dot, jaccard). |
| S5 | `radius_monotone` (`Similarity.v:600`) | A larger radius admits every record that a smaller one admits (euclidean, manhattan, hamming). |
| S6 | `dot_laws` (`Similarity.v:658`) | The dot product is symmetric, and its exact sum does not depend on the order of the coordinates. |
| S7 | `distance_laws` (`Similarity.v:745`) | The squared euclidean distance is a squared metric, and manhattan is a metric. |
| S8 | `cauchy_schwarz` (`Similarity.v:812`) | $`(a \cdot b)^2 \le \lVert a \rVert^2 \lVert b \rVert^2`$ for vectors of one length. |
| S9 | `cosine_bounds` (`Similarity.v:830`) | Every record passes the threshold $`-1`$, and no record passes a threshold above 1. |
| S10 | `score_orders_total` (`Similarity.v:931`) | The order of each of the six metrics is a total preorder on its defined scores. |
| S11 | `squared_forms_embed` (`Similarity.v:1000`) | An embedding of ordered rings keeps the decisions of S1 to S3. |
| S12 | `binary_laws` (`Similarity.v:1042`) | Hamming is a metric, and the jaccard counts satisfy $`\lvert q \land e \rvert \le \lvert q \lor e \rvert`$. |
| S13 | `selection_total_order` (`Similarity.v:1169`) | The selection order is irreflexive, transitive, and total on distinct tie keys. |
| S14 | `topk_deterministic` (`Similarity.v:1199`) | Two sorted arrangements of one multiset of candidates are equal. |
| S15 | `list_selection_deterministic` (`Similarity.v:1278`) | The first k eligible candidates depend only on the multiset of records. |
| S16 | `kappa_dropped_not_unique` (`Similarity.v:1311`) | Negative result: by score alone, two equal-score records have two sorted arrangements. |
| S17 | `Qc_ordered_ring` (`Similarity.v:1384`) | `Qc` satisfies every hypothesis of the ordered ring. |
| S18 | `similarity_headlines_Qc` (`Similarity.v:1399`) | S1, S2, S3, S8 and S9 hold in `Qc`. |
| S19 | `squared_forms_embed_Z_Qc` (`Similarity.v:1454`) | S11 holds for the embedding of the integers into the rationals. |
| S20 | `selection_Qc` (`Similarity.v:1480`) | S13 and S14 hold for rational scores. |

The module has 20 closed headlines, and the gate then expected 266 closed headlines in total.
Rocq has no model of IEEE-754 binary64, so the rounding to $`\mathrm{RN}_{53}`$ is verified by the tests and the legs of sections 14.4 and 14.6.

### 14.3 The Z3 cross-witnesses

Z3 decides nonlinear real arithmetic completely, so its checks hold in the real numbers themselves.
Each script refutes the negation of each claim, and each negative control must have a counterexample.

*Table 95. The Z3 scripts of P6 step 2 (formal/z3/reified_rspaces).*

| Script | Claims (`unsat`) | Controls (`sat`) | Result |
|---|---|---|---|
| `squared_form_cosine.py` | S1, S2, S3, S4 for cosine, S5 for euclidean, Cauchy-Schwarz and the bounds of S9 in three dimensions, and a witness that the threshold 1 admits parallel vectors | squares only, swapped norms, an unsquared radius | 12 of 12 pass in 14 s |
| `topk_tiebreak_total_order.py` | the selection order is irreflexive, asymmetric, transitive and total on distinct keys, and the cross-multiplied order is transitive, total and equal to the order of the quotients | the order by score alone, and the cross-multiplied order without a positive union | 10 of 10 pass |
| `metric_algebra.py` | the laws of dot, dist2, manhattan, hamming and jaccard, and the polarization identity $`\lVert a - b \rVert^2 = \lVert a \rVert^2 - 2\,a \cdot b + \lVert b \rVert^2`$ | the triangle inequality of dist2, and the zero law of dot | 17 of 17 pass |

### 14.4 The reference vectors

The Sage leg `formal/sage/reified_rspaces/similarity_metrics.sage` generates `test-vectors/numeric-reference-v1.json` with a fixed seed.
The file holds 24 rounding cases, 15 square-root cases and 143 metric cases.
Sage decides each cosine and euclidean bound with real algebraic numbers, so it does not use the squared forms.
MPFR rounds the normal range, and the subnormal range rounds to multiples of $`2^{-1074}`$.
The leg also checks the metric laws on 200 random rational cases, and it fails when the regenerated file differs from the committed file.

The receipt `scripts/verify-reified/numeric_reference_receipt.py` recomputes every case with the Python standard library only.
It rounds with the correctly rounded integer division of CPython, and it takes square roots with 600 decimal digits.
The Rust test `tensor_numeric_reference_vectors_agree` reads the same file.
So three implementations agree on all 182 cases: the Rust core, the Sage leg and the receipt.

### 14.5 Negative controls

*Table 96. The negative controls of P6 step 2.*

| Control | Kind | What it changes | Must fail in |
|---|---|---|---|
| `sim-squares-without-signs` | Rocq mutant | Cosine compares the squares only. | `cosine_squared_form_iff` |
| `sim-order-swapped-norms` | Rocq mutant | The cosine order multiplies each square by its own norm. | `cosine_order_squared_form` |
| `sim-radius-unsquared` | Rocq mutant | Euclidean compares $`d^2`$ with $`r`$. | `euclidean_radius_squared_form` |
| `sim-total-without-distinct-keys` | Rocq mutant | The selection order claims totality without distinct tie keys. | `precedes_total` |
| `sim-unit-threshold-claimed` | Rocq mutant | The bound claims that no record passes the threshold 1. | `cosine_bounds` |
| `cosine-negative-case-reversed` | Rust mutant | `within` reverses the case of a negative cosine and a negative threshold. | 3 tests |
| `cosine-order-swapped-norms` | Rust mutant | `better` multiplies each square by its own norm. | 2 tests |
| `ties-round-up` | Rust mutant | The rounding breaks a tie upward. | 2 tests |
| `dyadic-sum-keeps-unit` | Rust mutant | DYADIC-SUM shifts its sum but keeps its old unit. | 6 tests (5 at step 2, and the step-6 test `vector_ops_are_exact_before_the_rounding`) |
| `euclidean-radius-unsquared` | Rust mutant | `within` compares $`d^2`$ with $`r`$. | 3 tests |

The five Rocq mutants pass the gate (`rocq-negative-controls.py`), and the Z3 controls are in Table 95.
Step 8a adds the Rust mutant `dot-f64-accumulation` (Table 124).
The harness `scripts/verify-reified/tensor-mutants.py` applies each Rust mutant in turn, runs the tensor tests, and restores the source files.
Each mutant fails the tests that the table counts, and the harness confirms that the restored files equal the originals.

### 14.6 Property-based tests

The phase P6 of the [invariant map](glossary.md#invariant-map) maps each headline to its properties, and the model map `formal/reified-rspaces-model-map-p6.json` maps the Rust items to the headlines.
Each property runs 64 cases with the fixed seed `0x0F6E_5EED_2026_1008` and keeps no failure file.

*Table 97. The properties of P6 step 2 (tensor/exact.rs).*

| Property | Covers | What it checks |
|---|---|---|
| `prop_cosine_threshold_matches_the_squared_form` | S1, S18 | `within` decides $`\cos \ge t`$ as the order of the signed squares. |
| `prop_cosine_order_matches_the_squared_form` | S2, S18 | `better` orders two cosine scores as their exact cosines. |
| `prop_euclidean_radius_matches_the_squared_form` | S3, S18 | A distance is within a radius exactly when $`d \le r`$. |
| `prop_thresholds_are_monotone` | S4 | Lower thresholds admit more records under cosine, dot and jaccard. |
| `prop_radii_are_monotone` | S5 | Larger radii admit more records under euclidean, manhattan and hamming. |
| `prop_exact_kernels_are_permutation_invariant` | S6 | The exact kernels do not depend on the order of the coordinates. |
| `prop_distance_laws_hold` | S7 | dist2 and manhattan satisfy their metric laws. |
| `prop_cauchy_schwarz_holds` | S8, S18 | Cauchy-Schwarz holds exactly. |
| `prop_cosine_bounds_hold` | S9, S18 | Every cosine passes $`-1`$, none passes a threshold above 1, and a delivered cosine lies in $`[-1, 1]`$. |
| `prop_score_orders_are_total_preorders` | S10 | `better` is reflexive, antisymmetric in its result and transitive for each metric. |
| `prop_dyadic_and_rational_kernels_agree` | S11, S19 | The dyadic path and the rational path give equal exact results. |
| `prop_binary_metric_laws_hold` | S12 | Hamming and the jaccard counts satisfy their laws. |
| `prop_selection_order_is_a_strict_total_order` | S13, S20 | The selection order is a strict total order on distinct ranks. |
| `prop_topk_is_deterministic` | S14, S16, S20 | Every input order ranks to one sorted arrangement. |
| `prop_list_selection_is_deterministic` | S15 | The first k eligible candidates do not depend on the input order. |
| `prop_rationals_form_an_ordered_ring` | S17 | `BigRational` satisfies the hypotheses that Part 5 discharges for `Qc`. |

The witness tests of the map are the deterministic tests of the module, the reference vectors and the kappa control `tensor_selection_without_ranks_is_not_unique` included.
Four oracle properties of `tensor/num.rs` check $`\mathrm{RN}_{53}`$ against IEEE operations, which round correctly.
They check the identity on binary64 values, the quotient of two integers up to $`2^{53}`$, the square root, and the widening of a binary32 value.

### 14.7 Running the step-2 checks

To run the step-2 checks, do these steps from the repository root, after the preparation of section [10.1](#101-preparation):

1. Run `scripts/check-reified-rspaces-proofs.sh`.
2. Run `cargo test -p rholang --lib -- tensor::`.
3. Run the three scripts of `formal/z3/reified_rspaces` with `python3`.
4. Copy `similarity_metrics.sage` to a directory under `target/`, and run it there with `RRS_REPO_ROOT` set to the repository root.
5. Run `python3 scripts/verify-reified/numeric_reference_receipt.py`.
6. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P6`.
7. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p6.json`.
8. Run `python3 scripts/verify-reified/check-footprint.py --policy p6` and `check-complete.py --phase p6`.
9. Run `python3 scripts/verify-reified/tensor-mutants.py`, which must report `FAIL=0`.

## 15. Phase P6, steps 3 and 4: the VectorDB driver and its join-engine paths

Steps 3 and 4 of the P6 design add the VectorDB discipline.
It has a driver for a collection without a join group, and paths in the join engine for the other collections.
They land in one commit, because a settle job that carries owed second sends always runs in the join engine.
This section records the rules of the code, the tests that check them and the mutation controls of the tests.
The decisions of plan decision 66 apply: LM-b, the payload as the default vector, `ListModeInJoin`, and the binary metrics on binary vectors only.

### 15.1 Selection

Let $`Q`$ be a query and $`R`$ the records of a collection.
The eligible set $`E(Q, R)`$ holds each record that has a score, passes the bound of $`Q`$, and has its id in `ids`.
The selection order $`\prec`$ sorts $`E(Q, R)`$ by the better score, then by the rank $`\kappa`$ in the canonical order of DR-75 ([decision 60](decision-register.md#decision-60)).
Single mode binds the first record of $`E(Q, R)`$ whose value the pattern binds.
List mode binds one value: the list of the payload values of the first $`m`$ records.

```math
L(Q, R) = (e_1, \dots, e_m), \qquad m = \min\bigl(k, \lvert E(Q, R) \rvert\bigr), \qquad e_1 \prec e_2 \prec \dots \prec e_m
```

`eligible` (`vectordb.rs:913-947`) computes $`E(Q, R)`$ with the exact scores of section 14.
`ranked` (`vectordb.rs:1115-1140`) sorts it with `tensor::exact::rank`, and `list_selection` (`vectordb.rs:1168-1185`) builds $`L(Q, R)`$.

### 15.2 LM-b: the offer to a list waiter and the list cascade

A list waiter $`W`$ parks with its query when its list is empty, or when its pattern or its guard refuses the list.
OFFER-VDB fires $`W`$ with an incoming record $`x`$ when $`x \in L(W, R \cup \{x\})`$, and the pattern and the guard admit that list.
The fire is one COMM over `[D]` with $`x`$ (the default body of the step `QueryWindow::list_offer`, `query.rs:255-272`).
Each other member of the list that is not persistent leaves through a `K_retire` COMM (`retire_list_members`, `query.rs:460-498`).
A removal can also make a parked list waiter fireable (CE-2 of the arbitration).
So after each removal, LIST-CASCADE lifts the first member of the list of the first such waiter and offers it again (`run_tail`, `vectordb.rs:2858-2899`).

Changed by [decision 138](decision-register.md#decision-138) and [decision 148](decision-register.md#decision-148): shared code of `query.rs` holds the offer and the retire of a list now.
Before, both were functions of `vectordb.rs`, with the names `list_offer` and `retire_members`.

A single-mode waiter needs no cascade.
The eligibility of a record does not depend on the other records, so a removal never exposes a single-mode waiter without a guard.

### 15.3 Rule E and the carries at the round cap

A peek fire removes each member that is not persistent, and the same transaction sends each one again in delivery order ([decision 45](decision-register.md#decision-45)).
The driver runs the owed second sends first and the cascade second, as the DRAIN-AND-CASCADE of the join engine does.
At the round cap, the transaction stops ([decision 49](decision-register.md#decision-49)).
It re-issues one `SettleOp` whose cascade state holds the owed second sends and the re-issue of the operation (`conclude`, `vectordb.rs:3073-3100`).
A settle with a cascade state always runs in the join engine, which applies the same rules.
A second send keeps its record bytes, so it keeps its embedding and its id.

### 15.4 The join engine

`JoinWindow::Query` is the window shape of the VectorDB discipline.
Each position on a VectorDB collection sees its own eligible records in its own selection order (`query_bind`, `join.rs:5025-5108`).
The engine has its own list paths: OFFER-LIST (`join.rs:5666-5700`), RECEIVE-LIST (`join.rs:6594-6770`) and the list cascade (`join.rs:7143-7190`, `7306-7457`).
A join with a list-mode bind fails with `ListModeInJoin` before any staging (`join.rs:418`).
A PathMap space has no VectorDB family, so the PathMap source fails closed on the [query window](glossary.md#query-window).

Changed by [decision 138](decision-register.md#decision-138): before, the window had the name `JoinWindow::Similarity`, and its search had the name `similarity_bind`.
The join engine now calls the steps of the trait `QueryWindow`, so it names no space kind (section [36](#36-the-kind-seams-work-packages-kp-1-to-kp-5)).

### 15.5 Tests

*Table 98. The example tests of P6 steps 3 and 4 (`rholang/tests/reified_vectordb.rs`).*

| Test | What it checks |
|---|---|
| `space_vectordb_single_mode_takes_the_best_record` | Single mode binds the record with the best score. |
| `space_vectordb_scores_are_the_correctly_rounded_exact_scores` | `scores` delivers $`\mathrm{RN}_{53}`$ of the exact score of cosine, dot, euclidean and manhattan. |
| `space_vectordb_bounds_select_the_eligible_records` | A threshold and a radius bound $`E`$, and a parked waiter decodes after its commit. |
| `space_vectordb_fixed_point_and_rational_thresholds` | A fixed-point threshold and a rational threshold are exact. |
| `space_vectordb_list_mode_delivers_one_list_in_selection_order` | A list is one value. One COMM over `[D]` binds the first member, and one `K_retire` COMM over `[D]` retires each other non-persistent member (rule CR-13). |
| `space_vectordb_lists_without_a_vector_keep_the_canonical_order` | Without a query vector, `k` lists the first records in the canonical order of DR-75. A plain receive binds one record whose payload its pattern binds. |
| `space_vectordb_payload_is_the_vector_by_default` | A send of one numeric list uses it as its embedding, and `embedding` overrides it. |
| `space_vectordb_ids_keep_only_the_listed_records` | `ids` keeps only the records with the listed source hashes. |
| `space_vectordb_binary_metrics_read_binary_vectors_only` | Hamming and jaccard read binary vectors only, and jaccard of two empty supports has no score. |
| `space_vectordb_errors_have_their_codes` | Each malformed send and query fails with its code, and nothing commits. |
| `space_vectordb_capacity_bounds_records_not_waiters` | `capacity` bounds the records and not the waiters. |
| `space_vectordb_peek_restores_records_with_their_embedding` | Rule E sends each peeked record again with its embedding. |
| `space_vectordb_list_peek_restores_carry_at_the_cap` | The second sends that the round cap leaves are carried by one settle job. |
| `space_vectordb_ce1_list_waiter_fires_with_the_incoming_datum` | CE-1, in the driver and in the engine. |
| `space_vectordb_ce2_removal_cascade_fires_the_list_waiter` | CE-2, in the driver and in the engine. |
| `space_vectordb_list_cascade_carries_at_the_cap` | LIST-CASCADE stops at the round cap, and its settle job finishes it. |
| `space_vectordb_guard_refusal_parks_until_a_worse_record_passes` | The asymmetry of [decision 37](decision-register.md#decision-37). |
| `space_vectordb_join_binds_each_position_by_its_query` | Each bind of a join sees the records of its own query. |
| `space_vectordb_join_waiter_fires_on_an_eligible_send` | A join waiter fires only on a send that its query makes eligible. |
| `space_vectordb_list_mode_in_a_join_fails` | A join with a list-mode bind fails with `ListModeInJoin`. |
| `space_native_vectordb_replay_equal` (in `rholang/tests/reified_native_spaces.rs`) | Native replay reproduces the play of each query shape, with the errors, the phlo and the root of play. |
| `space_vectordb_source_programs_select_by_similarity` | Rholang programs pass the whole stack: the factory params, `embedding`, a list with scores, a parked waiter, and the `config` reply. |
| `space_vectordb_source_errors_have_their_codes` | A program fails with the code of each send, query, join and factory error, and leaves no space data. |

Two P5 suites also cover the two new families.
The pattern-enforcement matrix N3 (`rholang/tests/reified_pattern_enforcement.rs`) has the rows `hashmap:vectordb` and `vector:vectordb`, and the join row `hashmap:vectordb`.
A receive without a query reads a VectorDB collection in the canonical order, so a literal pattern selects as on a bag.
The property of the matrix also draws these rows.
The family suite (`rholang/tests/reified_families.rs`) checks that the P6 rows come after the P5 rows and aliases.
It also checks the required params `capacity` and `dimensions`, the value rules of the four params, and gate 9.

*Table 99. The properties of P6 steps 3 and 4.*

| Property | Statement |
|---|---|
| `prop_vectordb_no_pending_match` | After each operation of a program without guards, a fresh receive with the pattern and the query of each parked waiter does not fire. |
| `prop_vectordb_list_is_ordered_and_complete` | A list holds $`\min(k, \lvert E \rvert)`$ values, and its delivered scores follow the selection order. |

Each property runs 64 cases with the fixed seed of the P5 runner and keeps no failure file.
Step 8b maps these properties to the headlines of `VectorDbDiscipline.v`, the Rocq model of the discipline (section [22](#22-phase-p6-step-8b-the-model-of-the-vectordb-discipline-and-its-properties)).

### 15.6 Negative controls

The harness `scripts/verify-reified/vectordb-mutants.py` applies each mutant in turn, runs the suite, and restores the source files.

*Table 100. The mutation controls of P6 steps 3 and 4.*

| Mutant | What it changes | Tests that fail |
|---|---|---|
| `driver-no-list-cascade` | The driver never searches the list cascade. | 6, both properties included |
| `engine-no-list-cascade` | The engine never finds a list waiter for its cascade. | 5, both properties included |
| `no-member-retire` | A list fire retires no other member. | 3, `prop_vectordb_list_fires_are_atomic` included |
| `selection-reversed` | The selection order is reversed. | 16 |
| `driver-rule-e-dropped` | A peek of the driver sends no record again. | 8, `prop_vectordb_records_are_conserved` included |
| `engine-bind-ignores-query` | A similarity bind of the engine reads the canonical order. | 3 |

The counts are those of the run of step 8c, with the properties and the witness test of steps 8b and 8c.
Sections [22.3](#223-negative-controls) and [23.4](#234-the-property-of-atomic-list-fires) describe them.

The first run of the harness refuted one hypothesis: the random programs did not reach the list cascade.
Only the example tests failed under the two cascade mutants.
So each program now starts with sends and list waiters whose pattern refuses a list of one or of three.
Both properties then fail under both mutants.

### 15.7 Running the step-3 checks

To run the checks of steps 3 and 4, do these steps from the repository root:

1. Run `cargo test -p rholang --test reified_vectordb --test reified_families --test reified_pattern_enforcement`.
2. Run `cargo test -p rholang --lib -- spaces:: reified::`.
3. Run `python3 scripts/verify-reified/vectordb-mutants.py`, which must report `FAIL=0`.
4. Run `python3 scripts/verify-reified/check-footprint.py --policy p6` and `check-complete.py --phase p6`.

## 16. Phase P6, step 5: native certification of the VectorDB shapes

Step 5 of the P6 design certifies the VectorDB shapes in native execution, as proposer self-certification and validator replay do ([decision 47](decision-register.md#decision-47)).
The tests extend the native certification suite of section [13.6](#136-the-native-certification-suite) and use its harness at the v6 limits of the offered funded protocol.
Each VectorDB plan stages only through `Cx`.
So native play and native replay make the same rows.
This section records the tests, the host work that they measured before [decision 89](decision-register.md#decision-89), and what the measurements meant for the family.

### 16.1 Tests

*Table 101. The native certification tests of P6 step 5 (`rholang/tests/reified_native_spaces.rs`).*

| Test | What it checks |
|---|---|
| `space_native_vectordb_replay_equal` | Every query shape of both VectorDB families plays natively at the v6 limits, on each runtime of `RACING_WORKERS`, and native replay reproduces each play. Two chains of deploys, the list chain and the LM-b chain, fix the orders that the claims on the shape of a fire need. |
| `space_native_vectordb_cascade_carries_at_the_cap` | The round-cap program runs as a chain of three deploys on each runtime of `RACING_WORKERS`. The receive stops at the round cap, its settle job carries the other fires, every document delivers, and native replay reproduces each deploy. |
| `space_native_vectordb_errors_reproduce` | `CapacityExceeded` and `DimensionMismatch` abort the deploy in native play, and native replay reproduces the failure. |
| `space_native_vectordb_denial_replay` | LM-b runs as a chain of three deploys. Out of phlo at each charged budget attempt of a space row of the removals, native play and native replay agree. |

A source program reaches a shape only within the syntax contract.
Only a linear bind takes a query (`syntax-contract.md`), so a peek and a persistent receive read the canonical order of their collection.
The list receive of two runs after the sends of its collection, so it fires in two COMMs over `[D]` ([decision 101](decision-register.md#decision-101)).
The two lists of LM-b fire through an offer, so no COMM of that program consumes one channel twice.
The harness plays with `native_play` and `NativeChain::play`, and it certifies with `certify`, which takes the phlo limit of replay.

### 16.2 Host work of the VectorDB shapes

Retired by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so `shared/src/rust/clone_backing.rs` is gone.
This section records the last measurements of host work.

The first run of the round-cap program failed: native play rejected it with `HostWorkRejected`.
A probe then played the program at several sizes with a host-work budget that has no limit, and it read the usage of each dimension.
The probe programs draw only the name `a` from the space.
`VerificationBytes` dominated. `SearchStateBytes` reached 0.49 of its limit at 32 waiters and 1.85 at 70, and every other dimension stayed below 0.10.

*Table 102. The `VerificationBytes` of native play of the round-cap program by its size, against the v6 limit of 268,435,456 bytes.*

| List waiters and documents | `VerificationBytes` | Fraction of the v6 limit |
|---|---|---|
| 4 | 67,613,061 | 0.25 |
| 8 | 144,768,768 | 0.54 |
| 16 | 370,762,628 | 1.38 |
| 32 | 1,111,771,123 | 4.14 |
| 64 | 3,757,681,570 | 14.00 |
| 70 | 4,431,927,764 | 16.51 |

The growth was quadratic in the size of the collection.
Each operation loaded all records or all waiters of its collection, and the number of operations grew with the collection.

A second probe sampled the stack of every 16th reservation of `VerificationBytes` for 16 parked list waiters over 17 records (Table 103).

*Table 103. The sources of the `VerificationBytes` that the space meter reserved for 16 parked list waiters over 17 records.*

| Source | Share |
|---|---|
| The decode of the space config in `begin_collection`, once for each operation | 26.2% |
| The load of the records of the collection in `eligible` and in the offer of a send | 30.4% |
| The load of the waiters of the collection when a receive parks | 20.1% |
| The decode of the vector of each record in `eligible` | 7.7% |
| The other reservations | 15.6% |

Each reservation followed the walk model of `shared/src/rust/clone_backing.rs`, which the campaign adopted from the cost-accounting branch ([decision 40](decision-register.md#decision-40)).
A walk charged every node of a value and every entry of its work list, so it charged much more than the encoded bytes.
One walk of the config map charged 175,565 bytes, and the bincode of the map had 2,003 bytes.
The decode of the config made five walks, because `SpaceConfig::from_par` read the map, copied its fields, encoded the config again and compared the two maps.
So one decode charged 1,228,955 bytes, once for each operation of a collection.

*Table 104. Native play and native replay of the step-5 programs, as fractions of the v6 limit of `VerificationBytes`.*

| Program | Budget attempts | Play | Replay |
|---|---|---|---|
| The `hashmap:queue` program of section 13.6 | 121 | 0.30 | 0.68 |
| All VectorDB shapes in one deploy | 110 | 0.44 | 1.07 |
| The two paths of LM-b | 74 | 0.27 | 0.68 |
| The round-cap program of the probe | 655 | 16.51 | 18.66 |

Native replay charged more than native play: 2.2 to 2.6 times for the three small programs, and 1.13 times for the round-cap program.
The replay environment reserved about 36 MB before its evaluation and about 1.2 MB for each budget attempt ([M-47-1](findings/native-execution-cost-accounting.md#7-m-47-1-verification-bytes-of-native-replay)).
So the suite ran the VectorDB shapes as two deploys, and each one fit the v6 limits in play and in replay.

### 16.3 Consequences

Retired by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so these consequences held only before that removal.

- At the v6 limits, a natively certified deploy held only a small VectorDB collection. In play, 8 records and 8 list waiters used 0.54 of the limit, and 16 of each exceeded it.
- The round-cap shape needed about 19 times the v6 limit of `VerificationBytes` in replay. The suite certified its carry with 32 times the v6 limits, and it certified the rejection at the v6 limits.
- A host-work rejection was a platform failure. Native play recorded no evidence, so the proposer refused the offer and no block included it.
- The walk model and the v6 limits belonged to the owner of cost accounting, and this campaign changed neither (M-3). The tracker added these measurements to M-47-1 for that owner.

### 16.4 Running the step-5 checks

To run the checks of step 5, do these steps from the repository root:

1. Run `cargo test -p rholang --test reified_native_spaces`.
2. Run `python3 scripts/verify-reified/check-footprint.py --policy p6` and `check-complete.py --phase p6`.

## 17. Phase P6, step 6: `rho:lang:vector`

Step 6 of the P6 design adds the system process `rho:lang:vector` on the channel `[0xE0, 0x23]`, with the body reference 235 (design v3 4.7).
It has five operations: `add`, `scale`, `dot`, `norm` and `distance`.
There is no `eval` ([decision 62](decision-register.md#decision-62)).
A program calls it as `vec!?(op, x…)`, and the process replies on the reply channel ([decision 57](decision-register.md#decision-57)).

### 17.1 Calls and replies

A call has one or two operands.
So the reducer packs the arguments after the reply channel into one list, as for a factory call (I-18).
The process therefore receives `[ret, [op, x…]]` and has the fixed arity 2.
A call with params aborts with `ParamsUnsupported`, and a persistent call aborts with `PersistentOpCall` (A21).

The reply is one datum: `[true, value]`, or `[false, code, detail]`, so `!?` and `try … catch` apply.
The detail is a fixed text and never repeats an operand.
A host-work rejection is not a reply: the deploy fails with `HostWorkRejected` ([decision 40](decision-register.md#decision-40)).

*Table 105. The operations of `rho:lang:vector` (`rholang/src/rust/interpreter/tensor/ops.rs`).*

| Operation | Operands | Value |
|---|---|---|
| `add` | two vectors of one length | the vector $`a + b`$, in the widest kind |
| `scale` | a vector $`v`$, then a number $`s`$ | the vector $`s \cdot v`$, in the widest kind |
| `dot` | two vectors of one length | the number $`a \cdot b`$, in the widest kind |
| `norm` | one vector $`v`$ | the `f64` $`\mathrm{RN}_{53}(\sqrt{v \cdot v})`$ |
| `distance` | two vectors of one length | the `f64` $`\mathrm{RN}_{53}(\sqrt{\lVert a - b \rVert^2})`$ |

The kinds are ordered: an integer (`GInt`, `GBigInt`, `GBool`), then a rational (`GBigRat`, `GFixedPoint`), then a float (`GDouble`, `GFloat32`).
The value has the widest kind of the inputs (plan decision 66).
An integer leaves as `GInt`, or as `GBigInt` beyond the range of `i64`.
A rational leaves as a reduced `GBigRat`, also when its value is an integer.
A float leaves as the `GDouble` of $`\mathrm{RN}_{53}`$ of the exact value, and a value beyond the finite range of `f64` replies `ValueOutOfRange`.

*Table 106. The reply codes of `rho:lang:vector`.*

| Code | When |
|---|---|
| `UnknownMethod` | The first element of the call is not the name of an operation. |
| `BadArgument` | The operation has another number of operands. |
| `NotAVector` | A vector operand is not one list of numbers. |
| `NotANumber` | An element or the factor of `scale` is not a number. |
| `NonFiniteValue` | A number is NaN or an infinity. |
| `MalformedNumber` | A big rational has a denominator that is not positive. |
| `DimensionMismatch` | The two vectors of a pair have different lengths. |
| `ValueOutOfRange` | A float value is beyond the range of `f64`, or a fixed-point scale is above 4096. |

### 17.2 Host work

Retired by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so the process reserves nothing, and `submit_space` and `reserve_integer_encode` are gone.
This section records the last state before that removal.

The process built its meter from the host-work budget of the deploy, which the reduction context held, as `submit_space` read it.
Each step reserved its work before it ran:

- the comparison of the method name and the kind test of each element
- the decodes and each exact operation
- each rounding, and the encode of each number and of each list.

The encode of an integer reserved $`\ell(x) + 1`$ operations, $`8\ell(x)`$ scanned bytes and $`8\ell(x) + 1`$ backing bytes (`reserve_integer_encode`).
The process touched no space, so it ran without an `Intent::Space`.
Its work was a pure function of its arguments, so native play and native replay reserved the same amounts.

### 17.3 Tests

*Table 107. The tests of step 6.*

| Test | Location | What it checks |
|---|---|---|
| `vector_ops_keep_the_widest_kind` and five more unit tests | `tensor/ops.rs` | The kinds, the widening to `GBigInt`, the exact sums, the correct roots, every reply code and the reply shape. |
| `p6_processes_have_the_table_values` | `reified/system_channels.rs` | The channel, the arity and the body reference, and the ops that pack their arguments: `0x00` to `0x20` and `0x23`. |
| `vector_ops_source_programs_compute_each_operation` | `rholang/tests/reified_vector_ops.rs` | Each operation replies its value to a Rholang program. |
| `vector_ops_keep_the_widest_kind_in_source` | the same | Big integers, big rationals, fixed points, booleans, floats and `f32` values give their widest kind. |
| `vector_ops_are_exact_before_the_rounding` | the same | $`[10^{16}, 1, -10^{16}] \cdot [1, 1, 1] = 1`$, where `f64` accumulation gives 0. |
| `vector_ops_failures_reply_their_codes` | the same | Each failure that a program can make replies its code, and the deploy goes on. |
| `vector_ops_try_catch_reads_the_reply` | the same | `try … catch` reads the value and the code of a reply. |
| `vector_ops_params_and_persistent_sends_abort` | the same | Params abort with `ParamsUnsupported`, and a persistent call with `PersistentOpCall`. |
| `vector_ops_native_replay_equal` | the same | Six calls play natively at the v6 limits, and native replay reproduces the play. |

*Table 108. The properties of step 6 (`rholang/tests/reified_vector_ops.rs`).*

| Property | Statement | Oracle |
|---|---|---|
| `prop_vector_ops_agree_with_an_exact_oracle` | `add`, `scale` and `dot` on integers, rationals and fixed points equal the exact values, in the widest kind. | `BigRational` arithmetic |
| `prop_vector_ops_float_inputs_give_floats` | With a float among the inputs, the values are floats, and they equal the exact values. | `f64` quotients of values with fewer than 34 significant bits |
| `prop_vector_ops_dot_laws` | $`a \cdot b = b \cdot a`$, and one permutation of both vectors keeps the value (S6 of `Similarity.v`). | the operation itself |
| `prop_vector_ops_distance_laws` | The distance is not negative and symmetric, it is 0 from a vector to itself, and the norm of $`v`$ is its distance to 0 (S7). | the operation itself |
| `prop_vector_ops_roots_are_correctly_rounded` | No `f64` is nearer to $`\sqrt{v \cdot v}`$ than the reply of `norm`. | the squares of the midpoints next to the reply, compared exactly |

The float oracle stays independent of the conversions of `num-rational`.
Its generator keeps every value of `add`, `scale` and `dot` exact in `f64`, so an IEEE quotient of two exact `f64` values is exact.
Design step 8 adds the properties to the invariant map with those of section 15.

### 17.4 Negative controls

The harness `scripts/verify-reified/vector-ops-mutants.py` applies each mutant, runs every test whose name holds `vector_ops`, and restores the source files.
It runs the library tests and the suite with `--no-fail-fast`.
The first run had no such flag.
A failure of the library tests then stopped cargo before the suite, so the counts hid the strength of the suite.

*Table 109. The mutation controls of step 6.*

| Mutant | What it changes | Tests that fail |
|---|---|---|
| `kind-narrowest` | The value of `add` has the narrowest kind. | 4, both oracle properties included |
| `rational-by-value` | An integral rational leaves as an integer. | 6 |
| `norm-without-root` | `norm` replies the square of the norm. | 4, the rounding property included |
| `distance-is-dot` | `distance` takes the root of the dot product. | 3, the distance laws included |
| `no-dimension-check` | Two vectors of different lengths pass. | 3 |
| `vector-not-packed` | The reducer does not pack a call, so it never meets the process. | 6 |
| `reply-without-ok` | The reply is the bare value. | 6 |
| `process-unmetered` | The process ignores the host-work budget of the deploy. Retired by [decision 89](decision-register.md#decision-89), because the process has no host-work budget now. | 1 (the process test) |

Native replay could not see `process-unmetered`, because play and replay then both reserved nothing and still agreed.
Only the process test, which read the budget of the reduction context, killed it.
*Changed by [decision 89](decision-register.md#decision-89): the harness keeps the entry of `process-unmetered` as a comment and runs 7 mutants.*
*Changed by [decision 127](decision-register.md#decision-127): `packs_arguments` is not `const` now, and the commit history holds its text from before decision 127. The old text of `vector-not-packed` matched only a comment that kept that text, so the mutant now names the new signature. Table 256 of [section 35.8](#358-the-mutation-controls-of-the-final-gates) gives the run of the 7 mutants in the final gates.*

### 17.5 Running the step-6 checks

To run the checks of step 6, do these steps from the repository root:

1. Run `cargo test -p rholang --lib --test reified_vector_ops -- vector_ops`.
2. Run `python3 scripts/verify-reified/vector-ops-mutants.py`, which must report `FAIL=0`.
3. Run `python3 scripts/verify-reified/check-footprint.py --policy p6` and `check-complete.py --phase p6`.

## 18. Phase P6, step 7a: the recorded processes `embed` and `ann`

Step 7a of the P6 design adds two system processes of the VectorDB family (design v3 4.9, [decision 57](decision-register.md#decision-57)).
`rho:vectordb:embed` is on the channel `[0xE0, 0x24]`, with the body reference 236 and the arity 2.
`rho:vectordb:ann` is on the channel `[0xE0, 0x25]`, with the body reference 237 and the arity 5.
Both are recorded processes: the dispatcher records the reply of a call on its produce event (`non_deterministic_ops()`).
Replay produces the recorded reply.

Both run in native execution, and native replay produces the recorded replies (plan decision 68).
The campaign targets only the latest execution model, so every test of this step runs native play and native replay certification (plan decision 69).
The `config` reply of a mirrored space also names its mirror.

Changed by [decision 113](decision-register.md#decision-113): only a build with the feature `chromadb` registers `embed` and `ann`, so their tests need that feature (`P6_PROCESSES`, `rholang/src/rust/interpreter/reified/system_channels.rs:476-481`).
The VectorDB space type and its `config` reply stay in every build.

### 18.1 Calls and replies

A program calls `embed!?(text)` or `embed!?([text…])`.
The reply is `[true, vector, model]` for one text, or `[true, [vector…], model]` for a list.
Each vector is a list of `GFloat32` values, the exact output of the model, and `model` names the model.

A program calls `ann!?(space, channel, query, options)`.
The mirror of the VectorDB space `space` answers the `k` records of the collection of `channel` that are nearest to `query`.
The reply is `[true, ids, distances, watermark]`.
`ids` is a list of 32-byte `GByteArray` values, the record ids that the exact query param `ids=` takes.
`distances` is a list of `GFloat32` values, nearest first, and `watermark` is an `Int`.
The ids are hints: only `ids=` turns them into a decision, and the order of the exact engine decides ([decision 58](decision-register.md#decision-58)).

Changed by [decision 114](decision-register.md#decision-114): the reply is `[true, ids, distances]`, with no watermark (`ann_answer`, `rholang/src/rust/interpreter/reified/system_processes.rs:798-835`).
Nothing repairs the mirror, so no value of the reply tells how current the mirror is.

A failure replies `[false, code, detail]`, with a fixed detail that never repeats an argument.
A call with params aborts with `ParamsUnsupported` (I-8), and a persistent call aborts with `PersistentOpCall` (A21), because `is_call_op` now covers `0x00` to `0x25`.

Changed by [decision 105](decision-register.md#decision-105): a failure replies `[false, code, message]` with a base code of DR-114 (`native_failure_reply`, `rholang/src/rust/interpreter/system_processes.rs:717-723`).
The message is `<process>: <text>`, where `<process>` is `vectordb_embed` or `vectordb_ann`.
The text is one of four fixed texts, so the message never repeats an argument:

- `invalid argument`
- `external service failed`
- `external output is not plain data`
- `external output exceeds the record room`

Changed by [decision 106](decision-register.md#decision-106): the send check lets a persistent send to `embed` or `ann` pass (`check_persistent_send`, `rholang/src/rust/interpreter/reified/system_channels.rs:142-160`).
In native execution, the call then fails at its fire with `SystemProcessShapeError`, by rule P2 of DR-114 (`rholang/src/rust/interpreter/reduce.rs:1295-1311`).
`is_call_op` still covers `0x00` to `0x25`, and A21 still aborts a persistent send to each other call op.

*Table 110. The reply codes of `embed` and `ann` (`reified/vectordb_services.rs`).*

| Code | Process | When |
|---|---|---|
| `BadArgument` | both | The argument of `embed` is not a text or a non-empty list of texts. The query of `ann` is not a text or a numeric vector whose elements are finite as `f32` values. |
| `EmbeddingUnavailable` | both | The node has no model, the model fails, or the model gives another number of vectors than texts. |
| `EmbeddingRateLimited` | `embed` | The call holds more than 64 texts or more than 64 KiB of text. |
| `NonFiniteEmbedding` | both | The model gives a NaN or an infinity. |
| `NotAVectorDbSpace` | `ann` | The space is not a native VectorDB space: a user agent, a dangling handle or another family. |
| `MirrorDisabled` | `ann` | The VectorDB space has no `mirror`. |
| `MirrorUnavailable` | `ann` | The node has no mirror, or the mirror does not answer. |
| `DimensionMismatch` | `ann` | The query vector, or the embedding of a text query, has other dimensions than the space. |
| `InvalidOption` | `ann` | The options are not a map with the one key `k`, an `Int` in $`[1, \mathit{capacity}]`$. |

Changed by [decision 105](decision-register.md#decision-105): the replies use the base codes of DR-114 (`rholang/src/rust/interpreter/system_processes.rs:673-678`), not the codes of Table 110.

- `EXT_BAD_ARG` replaces `BadArgument`, `EmbeddingRateLimited`, `NotAVectorDbSpace`, `MirrorDisabled` and `InvalidOption`. It also replaces `DimensionMismatch` for a query vector.
- `EXT_FAILED` replaces `EmbeddingUnavailable`, `NonFiniteEmbedding` and `MirrorUnavailable`. It also replaces `DimensionMismatch` for the embedding of a text query.
- `EXT_FAILED` is also the reply to a success that is not plain data (`native_played_reply`, `rholang/src/rust/interpreter/system_processes.rs:731-753`).
- `EXT_OUTPUT_TOO_LARGE` is new. A success that does not fit the record room of the deploy becomes this failure.

The quota of `embed` is local to the node, because the CPU time of the model has no price.
It refuses a larger call before the model runs, and the refusal is recorded like any other reply.

### 18.2 The services of a node

The processes ask two services of the node (`reified/vectordb_services.rs`).
The embedder turns texts into vectors, and the mirror answers advisory nearest-neighbour queries.
The services live in one registry of the node process: `install` sets them, and `current` reads them when a process runs.
They are not consensus state: a play output is recorded, and replay never asks a service.

*Table 111. The services of a node.*

| Build | Embedder | Mirror |
|---|---|---|
| without the `chromadb` feature | unavailable: `EmbeddingUnavailable` | unavailable: `MirrorUnavailable` |
| with the `chromadb` feature (`node_services`) | `SbertEmbedder`: the SBERT model `all-MiniLM-L6-v2` of 384 dimensions, loaded on its first call and run on a blocking thread | `ChromaMirror`: the ChromaDB server of `CHROMA_ENDPOINT`, `CHROMA_TENANT` and `CHROMA_DATABASE`, one database for each node |

Changed by [decision 113](decision-register.md#decision-113): a build without the feature `chromadb` registers no `embed` and no `ann`.
Its publications drop their batches, because the unavailable services have no writer (`VectorDbServices::unavailable`, `rholang/src/rust/interpreter/reified/vectordb_services.rs:353-360`).

Changed by [decision 109](decision-register.md#decision-109): a validator installs `node_services()`, and an observer installs the unavailable services (`node/src/rust/runtime/setup.rs:1017-1020`).
So on an observer of a `chromadb` build, a call of `embed` or `ann` that passes its checks replies `EXT_FAILED` ([decision 105](decision-register.md#decision-105)).
A node whose environment names no valid endpoint gets the unavailable mirror and no writer (`rholang/src/rust/interpreter/reified/vectordb_services.rs:440-461`).

The names of the mirror are pure functions of consensus values:

- The collection of a space is `rrs-` and the lowercase hex of the first 16 bytes of its space id (`collection_name`).
- The channel digest of a collection key is the lowercase hex of $`\mathrm{Blake2b256}`$ of its canonical inner channel bytes (`channel_digest`).
  These bytes also name the data channel $`D(\mathit{sid}, \mathit{key})`$.
- A mirror record carries its channel digest in the metadata key `channel`, and its id is the lowercase hex of the 32-byte record id.
- A collection carries its watermark in the metadata key `watermark`.

`ann` asks the mirror only for the records of its channel.
A collection that the server does not hold yet answers no neighbours and the watermark 0.
A neighbour whose id is not 32 bytes long cannot name a record, so the reply drops it.

Retired by [decision 114](decision-register.md#decision-114): nothing repairs the mirror, so a collection has no metadata key `watermark` (`rholang/src/rust/interpreter/reified/vectordb_services.rs`).
A collection that the server does not hold yet answers no neighbours, and the reply has no watermark.

The `config` reply of a space with a mirror holds one more entry, `"mirror"`.
Its value is the map `{"backend": b, "collection": "rrs-…"}`, where `b` is the value of the factory param `mirror`.
The stored config record does not change.

### 18.3 Recording and replay

The dispatcher records the whole reply of a call on its produce event, and replay hands the process the recorded output (`interpreter/dispatch.rs:108-154`).
Every failure is a reply, so it is recorded too.
An error of a recorded process would mark its produce failed, and replay could not reproduce it (`interpreter/reduce.rs:1142-1158`).

Changed by [decision 89](decision-register.md#decision-89) and [decision 90](decision-register.md#decision-90): native execution records the processes of its own set, which holds `embed` and `ann` by name (`is_native_recorded_op`, `rholang/src/rust/interpreter/system_processes.rs:632-652`).
In native execution, an error of a recorded process ends the evaluation, and no produce is marked failed (`rholang/src/rust/interpreter/dispatch.rs:126-140`).
A reply whose produce fails keeps its record, so replay meets the same denial (gap G-A of DR-114, `rholang/src/rust/interpreter/reduce.rs:1124-1140`).

`embed` reads no consensus state.
In play it checks the shape of its argument and the quota, and then asks the embedder.
In replay it produces the recorded reply at once.

Changed by [decision 116](decision-register.md#decision-116): replay delivers the record through the base helper `native_replayed_reply` (`rholang/src/rust/interpreter/system_processes.rs:758-776`).
The helper rejects an empty record, and a record that is not plain data, with `BugFoundError`.

`ann` reads consensus state before it asks a service (plan decision 67).
Play and replay both make its checks, in this order:

1. The space is a native VectorDB space, else `NotAVectorDbSpace`.
   A read-only space job reads its config record, as `getSpaceAgent` does.
2. The config has the param `mirror`, else `MirrorDisabled`.
3. The query is a text, or a numeric vector of the dimensions of the space, else `DimensionMismatch` or `BadArgument`.
4. The options are a map of `k`, an `Int` in $`[1, \mathit{capacity}]`$, else `InvalidOption`.

The config read is a journaled operation of native execution, and the reads reserve host work on the budget of the deploy.
So play and replay must both make the checks.
Replay then produces the recorded reply and never asks a service.
Only play asks the services: it embeds a text query, and it asks the mirror for the neighbours and the watermark.

Changed by [decision 104](decision-register.md#decision-104): only play makes the checks of `ann` (`rholang/src/rust/interpreter/reified/system_processes.rs:645-680`).
The reason for the checks in replay lapsed with [decision 89](decision-register.md#decision-89): nothing reserves host work, and the config read writes no journal row.
Replay makes no check, asks no service and delivers the record, so the certification stays complete (`prop_vectordb_services_replay_reproduces_the_recorded_outputs`).
A failed check replies `EXT_BAD_ARG` ([decision 105](decision-register.md#decision-105)), and the mirror answers no watermark ([decision 114](decision-register.md#decision-114)).

Design v3 had replay return the recorded output first.
With that rule, native replay of an `ann` call fails with "native replay has incomplete operations", because the journal of play holds the config read.
A budgeted evaluation outside native execution showed the host-work side: play reserved 1,815,346 `VerificationBytes` more than replay for one call.

In native execution at the v6 limits, one `ann` call reserves about 3.6 M `VerificationBytes` in play and about 16.6 M in native replay.
The factory call, the `gensym` and the evidence of a deploy add about 7.9 M in play and about 68 M in native replay.
So one deploy holds about a dozen `ann` calls before native replay exceeds the limit of 268,435,456, while play stays far below it.
This play and replay asymmetry belongs to the cost-accounting owner (measurement M-47-1).

Changed by [decision 89](decision-register.md#decision-89): DR-131 of the base removed the host-work meter, so no `ann` call reserves `VerificationBytes` now.
The measurements above and the limit 268,435,456 belong to the meter before the merge of `4c58a925f`.
The failure "native replay has incomplete operations" cannot occur now, because the config read writes no journal row.

A failure of the config job is not a reply: it fails the deploy, as for `getSpaceAgent`, and so does a host-work rejection.
When a deploy runs out of phlo, the produce of the reply fails.
The deploy then fails with `ProduceFailureWithOutput`, and the event log marks the produce of the call failed, as for the other recorded processes.

Native replay cannot yet certify such a play.
It refuses to dispatch a call whose recorded produce is marked failed (`interpreter/reduce.rs:1281-1283`), so the journaled reply attempt of play stays unconsumed.
The record-and-replay mechanism of external service calls, which the cost-accounting owner implements, covers this case (plan decision 68, task 10904).
When it merges, `embed` and `ann` move to it, and the out-of-phlo test certifies the rejection by native replay.

Changed by [decision 89](decision-register.md#decision-89): the mechanism merged as DR-114, and `embed` and `ann` use it.
When a deploy runs out of phlo, the deploy fails with `OutOfPhlogistonsError`, and no produce is marked failed.
The produce event of the call keeps its record, so native replay meets the same denial (gap G-A, `rholang/src/rust/interpreter/reduce.rs:1124-1140`).
`vectordb_embed_out_of_phlo_rejects_output` certifies the denial by native replay with another embedder.
A failure of the config read other than a dangling handle still fails the deploy, and no host-work rejection exists now.

### 18.4 The Rocq models

The two ops extend the op table and the range of the ops that take calls, so three models follow the code:

- `SpaceFactory.v` defines `embed_op = 36` and `ann_op = 37`, and `is_call_op` ends at `ann_op`.
  Headline 7, `persistent_op_call_aborts`, now states `PersistentOpCall` for the ops 33 to 37 and `SendOk` for the ops 38 to 47.
- `Encoding.v` lists the indices `0x00` to `0x25` in `reserved_system_indices`, so `markers_disjoint_reserved` covers the two new ids.
- `Namespace.v` adds the two ops to `named_ops`, so headline 7 of that module, `op_ids_pairwise_distinct`, states 47 distinct op indices.
  The property `prop_op_ids_pairwise_distinct` of `rholang/tests/reified_p4_props.rs` checks the same 47 ops of the code.
- The Rocq mutant `sf-ann-not-a-call-op` replaces `sf-vector-not-a-call-op` in Table 39.
  A change of `vector_op` no longer changes the range of the call ops, so the old mutant would survive.

The Rocq gate passes with `PASS=109 FAIL=0 SKIP=0`, 266 closed headlines and 367 negative checks.
The new mutant fails inside `persistent_op_call_aborts`, as expected.

Changed by [decision 106](decision-register.md#decision-106): `SpaceFactory.v` adds `is_recorded_op`, which holds for `embed_op` and `ann_op`, and the send check lets a recorded op pass.
Headline 7 now states `PersistentOpCall` for the ops 33 to 35 and 48 to 50, and `SendOk` for the recorded ops 36 and 37.
A new conjunct states that a persistent send to a call op that is not recorded never gives `SendOk`.
The mutant `sf-recorded-op-aborts` of Table 39 replaces `sf-ann-not-a-call-op`.

### 18.5 Tests

*Table 112. The tests of step 7a.*

| Test | Location | What it checks |
|---|---|---|
| `vectordb_services_names_are_pure_functions_of_consensus_values` | `reified/vectordb_services.rs` | The collection name reads the first 16 bytes of the space id, and the channel digest is the hex of $`\mathrm{Blake2b256}`$ of the key. |
| `vectordb_services_default_to_unavailable` | the same | The unavailable services refuse every call. |
| `p6_processes_have_the_table_values` | `reified/system_channels.rs` | The three processes of P6: channel, arity and body reference, and only `vector` packs its arguments. |
| `persistent_sends_abort_on_every_call_op_and_every_handle` | the same | `!!` aborts on `0x24` and `0x25` with `PersistentOpCall`. |
| `space_handle_methods_config_reports_the_mirror` | `reified/handle.rs` | The `config` reply of a mirrored space keeps the stored entries and adds the mirror, and the record does not change. |
| `vectordb_embed_replies_and_codes` | `rholang/tests/reified_vectordb_chroma.rs` | One text, a list, the boundaries of the quota (64 texts and 64 KiB pass), each reply code, that only checked calls reach the model, and native replay of each reply. |
| `vectordb_embed_replay_equal` | the same | Native replay with another embedder produces the replies of play and calls no embedder. |
| `vectordb_embed_out_of_phlo_rejects_output` | the same | One phlo below the usage of a call, the reply does not appear, the call is marked failed, and two plays agree. |
| `vectordb_ann_replies_and_codes` | the same | A numeric query, a text query, every reply code, the collection and the channel digest that the mirror receives, the drop of a malformed id, and native replay of each reply, in three deploys. |
| `vectordb_ann_replay_equal` | the same | Native replay with another mirror reproduces the advisory answers and a recorded outage, and asks no mirror and no embedder. |
| `vectordb_ann_ids_feed_the_exact_query` | the same | Across two deploys, the advisory ids, with a stale id among them, restrict an exact list query, and the exact order decides, not the order of the mirror. |
| `vectordb_embed_and_ann_reject_params_and_persistent_sends` | the same | Params abort with `ParamsUnsupported`, and `!!` with `PersistentOpCall`, before any service call. |
| `vectordb_config_reports_the_mirror` | the same | A program reads the mirror entry of a mirrored space, and an unmirrored space has none. Native replay certifies the deploy. |

Each certification has a time limit of 120 seconds.
A native replay that hangs then fails its test instead of blocking the suite.
Native replay hangs when a recorded process replies differently than in play, a liveness defect that belongs to the cost-accounting owner (F-47-4).
The test support plays a chain of native deploys on one runtime (`NativeChain`).
Each deploy certifies from the checkpoint root of the deploy before it.

The registration suites learn the two processes: `P6_PROCESS_PINS` of `rholang/tests/reified_factory.rs` pins their rows, and `rholang/tests/reified_families.rs` reads `P6_PROCESSES`.
The tests install a mock embedder and a fake mirror (`rholang/tests/support/backends.rs`).
A test holds the lock of the services from its start to its end.
So the tests of one binary never share a backend.
The backends of the `chromadb` feature compile with `cargo check -p rholang --features chromadb`.
The sandbox runs only the fake backends.

Merge 2 of `feature/cost-accounted-rho` (`702496775`) makes these changes to Table 112:

- Changed by [decision 105](decision-register.md#decision-105): the tests check the base codes `EXT_BAD_ARG` and `EXT_FAILED` and their messages.
- Changed by [decision 89](decision-register.md#decision-89): `vectordb_embed_out_of_phlo_rejects_output` checks that the deploy fails with `OutOfPhlogistonsError`, and that no produce is marked failed. Native replay with another embedder certifies the denial.
- Changed by [decision 106](decision-register.md#decision-106): `vectordb_embed_and_ann_reject_params_and_persistent_sends` checks that `!!` fails at its fire with `SystemProcessShapeError`. `persistent_sends_abort_on_every_call_op_and_every_handle` checks that `!!` on `0x24` and `0x25` passes the send check.
- Changed by [decision 113](decision-register.md#decision-113): `p6_processes_have_the_table_values` and `P6_PROCESS_PINS` have one form for each build. The tests of `embed` and `ann` compile only with `--features chromadb`.
- Added by [decision 89](decision-register.md#decision-89): `vectordb_record_room_bounds_embed_replies` and `vectordb_record_room_bounds_ann_replies` check `EXT_OUTPUT_TOO_LARGE`. `vectordb_replay_rejects_a_call_without_its_record` checks that native replay rejects a call without its record.
- Added by [decision 104](decision-register.md#decision-104) and [decision 116](decision-register.md#decision-116): the unit test `vectordb_replay_delivers_the_record_without_a_check` delivers a record with no check of the call. It rejects an empty record and each forged record of the base review with `BugFoundError`.

Changed by [decision 147](decision-register.md#decision-147): `vectordb_replay_rejects_a_call_without_its_record` accepts two verdicts of native replay.
The verdict is "native replay has incomplete operations" when play recorded the receive of the reply first.
It is "native replay stalled" when racing play recorded the reply first, and the stall rule of DR-132 ends the wait.
Each verdict rejects the block, and section [36.3](#363-a-gate-finding-the-two-verdicts-of-the-embed-replay-test) gives the measured runs.

### 18.6 Negative controls

The harness `scripts/verify-reified/vectordb-services-mutants.py` applies each mutant and restores the source files after it.
It runs the suite and the unit tests of the services and of the `config` reply.
A systemd time limit bounds each run, and a run that reaches it counts as a hang.

*Table 113. The mutation controls of step 7a.*

| Mutant | What it changes | Tests that fail |
|---|---|---|
| `embed-not-recorded` | `embed` leaves `non_deterministic_ops()`. | 3: native replay fails, and the produce of an out-of-phlo call is not marked failed |
| `ann-not-recorded` | `ann` leaves `non_deterministic_ops()`. | 3 |
| `embed-replay-recomputes` | Replay asks the embedder again. | 2 |
| `ann-replay-recomputes` | Replay asks the mirror again. | 3 |
| `ann-checks-only-in-play` | Replay returns first, as design v3 had it. | 3: native replay has incomplete operations |
| `quota-dropped` | `embed` has no quota. | 1 |
| `non-finite-accepted` | A NaN element is a reply value. | 1 |
| `mirror-check-dropped` | A space without a mirror is asked anyway. | 1 |
| `k-unbounded` | `k` is not bounded by the capacity. | 1 |
| `channel-digest-of-the-space` | The mirror receives the digest of the space, not of the channel. | 1 |
| `malformed-id-kept` | The reply keeps an id that is not 32 bytes long. | 1 |
| `config-entry-dropped` | The `config` reply has no mirror entry. | 2: the unit test and the native test |

All 12 mutants fail tests, and the harness restores the files.
No mutant hangs, because each certification of the suite has its own time limit.

Merge 2 makes these changes to the harness:

- Retired by [decision 104](decision-register.md#decision-104): `ann-checks-only-in-play` states the rule now, so it is a comment. Its replacement `ann-replay-checks` makes replay check the call again, so a replay without a host fails.
- Changed by [decision 104](decision-register.md#decision-104) and [decision 116](decision-register.md#decision-116): `embed-replay-recomputes` and `ann-replay-recomputes` make replay ask the service, although the record is present.
- Changed by [decision 90](decision-register.md#decision-90): `embed-not-recorded` and `ann-not-recorded` take the process out of `is_recorded_process`, the set that native execution reads.
- Changed by [decision 127](decision-register.md#decision-127): `is_recorded_process` puts each comparison on its own line, and the commit history holds the text from before decision 127. The old texts of `embed-not-recorded` and `ann-not-recorded` matched only a comment that kept that text, so both mutants survived in the final gates. Their texts now start at the signature of the function ([section 35.8.1](#3581-a-mutant-that-edits-a-comment)).
- Changed by [decision 113](decision-register.md#decision-113): the harness runs with `--features chromadb`, and it stops when `LIBTORCH` is not set.

Table 136a of section 24.5 gives the run of the 12 services mutants after the changes of decisions 90, 104, 113 and 116.
Table 256 of [section 35.8](#358-the-mutation-controls-of-the-final-gates) gives the run after the change of decision 127.

### 18.7 Running the step-7a checks

To run the checks of step 7a, do these steps from the repository root:

1. Run `cargo test -p rholang --lib --test reified_vectordb_chroma -- vectordb_ space_handle_methods_config`.
2. Run `python3 scripts/verify-reified/vectordb-services-mutants.py`, which must report `FAIL=0`.
3. Run `scripts/check-reified-rspaces-proofs.sh`, which must report `FAIL=0`.
4. Run `python3 scripts/verify-reified/check-footprint.py --policy p6` and `check-complete.py --phase p6`.

Changed by [decision 113](decision-register.md#decision-113): step 1 needs `--features chromadb`.
Since [decision 90](decision-register.md#decision-90), that feature builds rust-bert, which needs libtorch 2.4.0.
Before step 1, set `LIBTORCH` to the directory of libtorch, and set `BZIP2_NO_PKG_CONFIG` to `1`.
Then add `$LIBTORCH/lib` to `LD_LIBRARY_PATH`.
The harness of step 2 gives its runs the same environment.

## 19. Phase P6, step 7b: the mirror journal and its publication

Step 7b makes each node keep a ChromaDB mirror of each VectorDB space that has the factory param `mirror` (design v3 4.9, [decision 58](decision-register.md#decision-58)).
The mirror is a hint index for `ann`: it never decides a COMM, and nothing in consensus reads it.
A deploy publishes its writes to the mirror only when its final result has no errors (M1, plan decision 66).
Every test of this step runs native play and native replay certification (plan decision 69).

Changed by [decision 98](decision-register.md#decision-98): no journal collects the writes of a deploy now.
In play, each commit publishes the net writes of its transaction, whatever the final result of the deploy.

Changed by [decision 114](decision-register.md#decision-114): nothing repairs the mirror, so the reconciler of section 20 is retired.

### 19.1 The net writes of a transaction

Each plan of a mirrored space captures the stores that it stages on a data channel of the space (`MirrorCapture` in `spaces/mirror.rs`).
After the commit, the capture reads the receipt of the transaction in staging order.
A `Stored` receipt at a captured index stores its record under the id of its produce.
A `Fired` receipt removes each non-persistent produce of its COMM on a data channel of the space.
The incoming produce of a produce-triggered fire is never stored, so it removes nothing.

The first and the last event of a record id in one transaction decide its net write.

*Table 114. The net write of a record id in one transaction.*

| First event | Last event | Meaning | Write |
|---|---|---|---|
| remove | store | Rule E: a peek removes the record, and the transaction stores it again. | none |
| store | store | A new record. | upsert |
| remove | remove | A record leaves the collection. | delete |
| store | remove | A new record leaves in the same transaction. | none |

An upsert holds the record id, the embedding, the channel digest, the persistence and the document.
The record id is the 32-byte hash of the storage produce, the value that `ids=` takes.
Each element of the embedding is the exact value, rounded to `f64` and then to `f32`.
The document is the first element of the payload when that element is a string.
A record without an embedding is never eligible for a similarity query, so it is not mirrored.
A record with an element that is not finite as an `f32` value is also not mirrored.

The capture has no meter, no error path and no await.
So it never changes the outcome, the events or the charges of a transaction.

### 19.2 The journal and its publication

The Reified runtime of a reducer holds the mirror journal of the current evaluation (`reified/runtime.rs`).
The space job of each operation appends the net writes of its transaction to the journal.
So the scheduler orders the appends of one space as it orders the jobs of that space.
The journal keeps the last write of each record id of each collection.

Two lines in hot files settle the journal with the final result of a deploy.
A result `Ok` without errors publishes the journal as one batch for each collection, and every other result drops the journal.

*Table 115. The settle lines (approved by design v3 4.9 and plan decision 66).*

| File | Line | Paths that pass it |
|---|---|---|
| `rholang/src/rust/interpreter/interpreter.rs` | `reducer.reified.settle_mirror_journal(&evaluation_result);` at the end of `inj_attempt_inner` | native play, and the legacy play and replay paths until the legacy model leaves the tree |
| `rholang/src/rust/interpreter/rho_runtime.rs` | `self.reducer.reified.settle_mirror_journal(&result);` before `NativeReplayEnvironment::evaluate` returns its result | native replay certification |

Every root evaluation drops a journal that no result settled (`begin_evaluation_scope`, FR-5').
So an evaluation without a deploy result never publishes, and its writes never reach the next deploy.
Casper makes such evaluations for its exploratory deploys, through `RhoRuntime::inj`.
A native replay that the host-work check rejects returns before its settle line, so its journal is never published either.

Native replay publishes its own journal to the mirror of the node that replays.
So a validator keeps its mirror current from the blocks that it certifies.
A node that plays a deploy and then certifies the same deploy publishes its batch twice.
The writes are idempotent, so the mirror ends in the same state.
When other batches come between the two publications, the mirror can hold a removed record for a short time.
The ids of `ann` are only hints, and `ids=` selects no record that consensus state does not hold (Section 18.1).

Retired by [decision 98](decision-register.md#decision-98): the runtime holds no mirror journal.
The commit history holds the journal, the two settle lines of Table 115 and the journal clear of `begin_evaluation_scope`.
Native replay publishes nothing, so a node never publishes a batch twice.

Changed by [decision 98](decision-register.md#decision-98): `ReifiedRuntime::run_op` publishes the batch of a commit in play, before it releases the stripes (`rholang/src/rust/interpreter/reified/runtime.rs:286-310`).
So two commits on one record id publish in commit order.
A failed deploy, an exploratory deploy and the play of a block that consensus does not keep publish their commits too.
Replay, reporting and native replay publish nothing, and a mirror write gives no reply, so nothing is recorded (DR-114 T7).

### 19.3 The mirror writer

`MirrorWriter` in `reified/vectordb_services.rs` applies the batches of a node to its mirror.
A bounded queue of 1,024 batches feeds one task, and the task applies the batches in publication order.
For each batch, the task makes the collection if it does not exist, upserts the records and then deletes the ids.
A batch that fails is applied again from its start, with at most 3 attempts and pauses of 100 ms and 200 ms.

Publication never waits: it hands each batch to the queue with `try_send`.
A batch that finds the queue full, or that still fails after its attempts, marks its collection dirty.
The reconciler of step 7c repairs the dirty collections.
`flush` waits until the task has finished each batch that the queue took, for tests and for shutdown.
The unavailable services of a node have no writer, so their publication drops the batches.

Changed by [decision 114](decision-register.md#decision-114): a publication drops a batch that finds the queue full.
The writer drops a batch that still fails after its attempts.
The writer keeps no dirty marks, and nothing repairs a dropped batch (`MirrorWriter`, `rholang/src/rust/interpreter/reified/vectordb_services.rs:266-340`).
A batch that fails in an attempt can leave a part of its writes in the mirror.

The ChromaDB backend makes a collection only when the server does not hold it.
So an existing collection keeps its metadata, the watermark of the reconciler included.
A record carries the metadata keys `channel` and `persistent`.
A delete in a collection that the server does not hold succeeds, because that collection holds no record.
The sandbox compiles these calls with `cargo check -p rholang --features chromadb`, and the live leg of step 7c runs them against a ChromaDB server.

Changed by [decision 114](decision-register.md#decision-114): the metadata of a collection holds no watermark, and no batch registers channels (`rholang/src/rust/interpreter/reified/vectordb_services.rs:683-684`).
The live test `chroma_live_mirror_calls` runs the calls of the backend.

*Table 116. The distance of a mirror collection (`MirrorMetric`, the `hnsw:space` of ChromaDB).*

| Metric of the space | Distance of the collection |
|---|---|
| `cosine` (the default) | `cosine` |
| `dot` | `ip` |
| `euclidean` | `l2` |
| `manhattan`, `hamming`, `jaccard` | none: gate 9 of the factory refuses `mirror` |

Gate 9 also refuses `mirror` with the qualifiers `temp` and `seq`, so an ephemeral space never has a mirror.
Until P7 enables these qualifiers, gate 3 refuses them first with `QualifierUnavailable`.

### 19.4 Tests

*Table 117. The tests of step 7b.*

| Test | Location | What it checks |
|---|---|---|
| `mirror_capture_is_active_only_for_a_mirrored_vectordb_space` | `spaces/mirror.rs` | A space without `mirror`, a queue space and a metric that the mirror does not index capture nothing. |
| `mirror_capture_net_writes_follow_the_first_and_the_last_event` | the same | Each row of Table 114, a persistent record that a COMM matches, the incoming produce of a produce-triggered fire, a record without a vector, and a counter channel. |
| `mirror_capture_skips_a_non_data_channel_and_another_space` | the same | A public channel and a data channel of another space are not mirrored. |
| `mirror_record_rounds_its_embedding_and_keeps_a_string_document` | the same | The `f32` rounding of each element, a record whose element exceeds the `f32` range, the persistence, a list payload without a document, and the distance `l2`. |
| `mirror_metric_maps_the_metrics_that_chroma_indexes` | the same | Each row of Table 116. |
| `mirror_journal_keeps_the_last_write_of_each_record` | the same | The last write of a record id wins, each collection gives one batch in record-id order, and `take` and `clear` empty the journal. |
| `mirror_writer_applies_batches_in_publication_order` | `reified/vectordb_services.rs` | The order of the batches and of the calls of a batch, and a batch with deletes only. |
| `mirror_writer_makes_the_designed_attempts` | the same | The writer makes 3 attempts, the value of the design. The writer tests count with this literal, so a change of the constant fails them. |
| `mirror_writer_retries_a_failed_batch` | the same | A batch that succeeds at its last attempt leaves its collection clean. |
| `mirror_writer_marks_a_failed_batch_dirty` | the same | A batch that fails each attempt marks its collection dirty, the next batch is applied, and `take_dirty` empties the set. |
| `mirror_writer_marks_a_full_queue_dirty` | the same | With a stalled mirror and a queue of one batch, the batches that find the queue full mark their collections dirty at once. |
| `vectordb_services_default_to_unavailable` | the same | The unavailable mirror refuses each write, and the unavailable services have no writer. |
| `reified_factory_gate_9_needs_the_default_qualifier_and_an_indexed_metric` | `spaces/factory/constructor.rs` | Gate 9 for each qualifier and each metric, with and without `mirror`. |
| `mirror_publishes_a_successful_deploy` | `rholang/tests/reified_vectordb_chroma.rs` | A deploy publishes one upsert for each record with a vector, with its id, embedding, channel digest, persistence and document. A record without a vector and an unmirrored space are not mirrored. |
| `mirror_journal_drops_failed_deploy` | the same | A space error, an out-of-phlo deploy and a host-work rejection publish nothing, each one unit below the usage of a control deploy that publishes its upsert. |
| `mirror_rule_e_coalesces` | the same | A peek writes nothing, a consume of a non-persistent record deletes it, and a persistent record stays. |
| `mirror_temp_never_mirrored` | the same | The factory refuses `mirror` with `temp` and `seq`, and nothing reaches the mirror. |
| `mirror_never_blocks_deploy` | the same | With a stalled mirror and a full queue, three deploys succeed at once and the collection is dirty. With a mirror that refuses each write, the collection is dirty after 3 attempts. |
| `mirror_journal_keeps_the_last_write_of_a_deploy` | the same | A record that one transaction stores and a later transaction of the same deploy consumes leaves no record in the mirror. |
| `mirror_fired_send_is_never_mirrored` | the same | A send that fires a parked waiter never enters the collection, so nothing reaches the mirror. |
| `mirror_collection_distance_follows_the_metric` | the same | The collections of spaces with the metrics `cosine`, `dot` and `euclidean` have the distances `cosine`, `ip` and `l2`. |
| `mirror_exploratory_evaluation_publishes_nothing` | the same | An evaluation through `RhoRuntime::inj` publishes nothing, and the next deploy publishes only its own record. |
| `mirror_replay_publishes_its_own_journal` | the same | Native replay certification of two deploys gives the mirror of the replaying node the calls and the records of the mirror of play. |

In `mirror_journal_drops_failed_deploy`, each failing deploy stores a record and then peeks it.
The peek fires only after the store has committed, so the journal holds the upsert when the deploy fails.
At one unit of `VerificationBytes` below the usage of the control, the host-work check rejects the deploy after its last operation.
The evaluation then returns `Err(HostWorkRejected)`, and the test support plays it with `native_play_result`.

Changed by [decision 98](decision-register.md#decision-98) and [decision 114](decision-register.md#decision-114): seven tests of Table 117 checked the journal or the dirty marks, so new tests replace them.

- `mirror_batch_of_writes_keeps_the_record_id_order` replaces `mirror_journal_keeps_the_last_write_of_each_record`. It checks the batch of one commit.
- `mirror_publishes_the_commits_of_a_failed_deploy` replaces `mirror_journal_drops_failed_deploy`. A space error and an out-of-phlo deploy each publish the upsert of their committed store.
- `mirror_exploratory_evaluation_publishes_its_commits` replaces `mirror_exploratory_evaluation_publishes_nothing`. A dry run publishes the commit of its store, and the mirror keeps the record after the revert.
- `mirror_publishes_each_commit_of_a_deploy_in_order` replaces `mirror_journal_keeps_the_last_write_of_a_deploy`. The upsert of a record and the delete of a later transaction reach the mirror in commit order.
- `mirror_replay_publishes_nothing` replaces `mirror_replay_publishes_its_own_journal`.
- `mirror_writer_drops_a_failed_batch` and `mirror_writer_drops_a_batch_that_finds_the_queue_full` replace the two tests of the dirty marks.

`mirror_publishes_a_successful_deploy`, `mirror_never_blocks_deploy` and `mirror_writer_retries_a_failed_batch` stay, and they check no dirty mark.
[Decision 89](decision-register.md#decision-89) removed the host-work rejection, so no test makes it.

The fake mirror of the tests (`rholang/tests/support/backends.rs`) keeps the records of each collection and a log of the write calls.
A stalled fake mirror holds its writes until the test releases them, and a down fake mirror refuses them.

### 19.5 Negative controls

The harness `scripts/verify-reified/mirror-mutants.py` applies each mutant and restores the source files after it.
It runs the unit tests of the capture, of the journal, of the writer and of gate 9, and the native suite.
A systemd time limit bounds each run, and a run that reaches it counts as a hang.

*Table 118. The mutation controls of step 7b.*

| Mutant | What it changes | Tests that fail |
|---|---|---|
| `publish-with-errors` | A result with errors publishes its journal. | `mirror_journal_drops_failed_deploy` |
| `publish-on-err` | An evaluation that ends with an error publishes its journal. | `mirror_journal_drops_failed_deploy` |
| `no-play-settle` | The settle line of `interpreter.rs` is gone. | 8 |
| `no-replay-settle` | The settle line of `rho_runtime.rs` is gone. | `mirror_replay_publishes_its_own_journal` |
| `begin-scope-keeps-journal` | A root evaluation keeps a journal that no result settled. | `mirror_exploratory_evaluation_publishes_nothing` |
| `journal-not-appended` | The space job drops the writes of its transaction. | 8 |
| `rule-e-upserts` | A Rule E pair upserts its record. | `mirror_capture_net_writes_follow_the_first_and_the_last_event`, `mirror_rule_e_coalesces` |
| `new-then-removed-deletes` | A record that is new and leaves in the same transaction is deleted. | `mirror_capture_net_writes_follow_the_first_and_the_last_event` |
| `persistent-removed` | A COMM that matches a persistent record deletes it. | `mirror_capture_net_writes_follow_the_first_and_the_last_event`, `mirror_rule_e_coalesces` |
| `incoming-removed` | The incoming datum of a produce-triggered fire counts as a removal. | `mirror_capture_net_writes_follow_the_first_and_the_last_event`, `mirror_fired_send_is_never_mirrored` |
| `foreign-channel-removed` | A COMM on a channel that is not a data channel of the space removes a record. | `mirror_capture_skips_a_non_data_channel_and_another_space` |
| `non-finite-mirrored` | An embedding that is not finite as `f32` values is mirrored. | `mirror_record_rounds_its_embedding_and_keeps_a_string_document` |
| `document-dropped` | A mirror record never carries its document. | `mirror_capture_net_writes_follow_the_first_and_the_last_event`, `mirror_publishes_a_successful_deploy` |
| `persistence-dropped` | A mirror record never carries its persistence. | `mirror_record_rounds_its_embedding_and_keeps_a_string_document`, `mirror_publishes_a_successful_deploy` |
| `capture-without-mirror-param` | A VectorDB space without `mirror` is captured. | `mirror_capture_is_active_only_for_a_mirrored_vectordb_space`, `mirror_publishes_a_successful_deploy` |
| `journal-first-write-wins` | The journal keeps the first write of a record id. | `mirror_journal_keeps_the_last_write_of_each_record`, `mirror_journal_keeps_the_last_write_of_a_deploy` |
| `dot-as-cosine` | The metric `dot` gets the distance `cosine`. | `mirror_metric_maps_the_metrics_that_chroma_indexes`, `mirror_collection_distance_follows_the_metric` |
| `capture-index-shifted` | The captured stores shift by one staged index. | 6 |
| `writer-no-retry` | The writer makes one attempt only. | 4 |
| `failed-batch-not-dirty` | A batch that fails after its attempts leaves its collection clean. | `mirror_writer_marks_a_failed_batch_dirty`, `mirror_never_blocks_deploy` |
| `full-queue-not-dirty` | A batch that finds the queue full leaves its collection clean. | `mirror_writer_marks_a_full_queue_dirty`, `mirror_never_blocks_deploy` |
| `collection-not-ensured` | A batch writes to a collection that it never makes. | 12 |
| `deletes-skipped` | A batch never deletes. | 7 |

All 23 mutants fail tests, and the harness restores the files.
3 mutants fail only unit tests, because no program of the native suite reaches their case:

- `foreign-channel-removed`: a plan of a VectorDB space stages only on the data channels of its space.
  The family has no counter, and the allocator of index names runs outside the plans.
- `new-then-removed-deletes`: no transaction of the native suite stores a new record and removes it again.
- `non-finite-mirrored`: no record of the native suite has an element outside the `f32` range.

Retired by [decision 98](decision-register.md#decision-98): `publish-with-errors`, `publish-on-err`, `no-play-settle`, `no-replay-settle`, `begin-scope-keeps-journal`, `journal-not-appended` and `journal-first-write-wins`.
Each of them changes the journal or its settle, and the commit history holds both.
Retired by [decision 114](decision-register.md#decision-114): `failed-batch-not-dirty` and `full-queue-not-dirty`, because the writer keeps no dirty marks.
The harness keeps each retired mutant as a comment with its note.

Added by [decision 98](decision-register.md#decision-98): three mutants revert the new rules of the publication.

- `replay-publishes`: replay, reporting and native replay publish the commits of a play (W13).
- `commit-not-published`: a commit of a play publishes nothing (W14).
- `batch-drops-deletes`: the batch of a commit drops its deletes (W9).

Table 136a of section 24.5 gives the run of these three mutants with the other mirror mutants.

### 19.6 Running the step-7b checks

To run the checks of step 7b, do these steps from the repository root:

1. Run `cargo test -p rholang --lib --test reified_vectordb_chroma -- mirror_ vectordb_services gate_9`.
2. Run `python3 scripts/verify-reified/mirror-mutants.py`, which must report `FAIL=0`.
3. Run `cargo check -p rholang --features chromadb`.
4. Run `python3 scripts/verify-reified/check-footprint.py --policy p6` and `check-complete.py --phase p6`.


## 20. Phase P6, step 7c: the mirror reconciler, the docker pin and the live leg

Step 7c adds the reconciler of the mirror ([decision 58](decision-register.md#decision-58), [decision 61](decision-register.md#decision-61)).
On each finalized block, it repairs the channels that the journal of the node registered to the state of that block.
It reads Casper state only through read-only calls, and it writes only the ChromaDB mirror of the node (plan decision 70).
The step also pins the ChromaDB image, passes its environment to the nodes, and adds the live leg against a real server.

Retired by [decision 114](decision-register.md#decision-114): the mirror follows the oracle mode of File I/O, so nothing repairs it.
The commit history holds the channel registry, the watermark and the dirty marks.
The file `rholang/src/rust/interpreter/reified/mirror_reconciler.rs` stays, and its module line is a comment, so nothing of it compiles ([decision 120](decision-register.md#decision-120)).
The docker pin, the environment of the nodes and the live leg stay.

### 20.1 The channel registry

Each net write of a transaction knows its channel.
A store takes the channel of the captured store, and a removal takes the channel of the matched result of its COMM.
The journal keeps the channel digest and the key bytes of each channel that has a net write.
A batch carries them with the 32-byte space id.

The writer applies a batch in this order: it makes the collection, registers the channels, upserts the records and deletes the ids.
The registry lives in the metadata of the collection:

*Table 119. The metadata of a mirror collection.*

| Key | Value | Writer |
|---|---|---|
| `hnsw:space` | `cosine`, `ip` or `l2` | the writer, when it makes the collection |
| `space` | the lowercase hex of the 32-byte space id | the writer, at the first registration |
| `channel:<digest>` | the lowercase hex of the key bytes of the channel | the writer, once for each channel |
| `watermark` | the last finalized block that a pass applied | the reconciler |

ChromaDB `modify` replaces the whole metadata map.
So `ChromaMirror` holds one lock for each read-modify-write of metadata, and it caches the digests that it knows to be registered.
The writer and the reconciler of a node share one mirror, and the database of the node has no other writer.

A dirty collection keeps what its repair needs: the space, the distance and the channels of each batch that the writer did not apply.

### 20.2 A pass

The reconciler takes the newest finalized block of the node, and one pass runs at a time.
The pass below repairs a collection when its watermark is below the block, or when the writer marked it dirty.

```text
pass(L, R):                          -- L is the number of the block, R its post-state root
  D := take the dirty collections of the writer
  for each dirty collection c:       -- so a repair knows its channels
    make c with its distance, and register its channels
  for each collection c of the node:
    if watermark(c) >= L and c not in D: leave c
    else:
      for each registered channel (digest, key) of c:
        S := the records of the data channel of key at R, as mirror records
        M := the ids of the mirror records of the channel
        delete M - ids(S); upsert the records of S whose ids are not in M
      set watermark(c) := max(watermark(c), L)
  every dirty collection that the pass did not repair becomes dirty again
```

A failed call ends the repair of its collection without a new watermark, so the next pass repeats the collection.
The watermark never decreases, because a dirty collection can be repaired at an older block than a pass already applied.

Every pass reconciles every registered channel.
A pass sets the channels to the finalized view, so the optimistic writes of later blocks leave the mirror until those blocks are finalized.
`ann` reports the watermark, so a contract knows which finalized block the mirror reflects.

The registry also sets the limits of the repair:

- After an LFS bootstrap, the records of a channel that this node never journaled are absent until the channel changes.
- After a restart, the dirty state of the writer is lost. A failed batch is repaired only when its channels were registered before the failure, or when they change again.

### 20.3 The node and the docker environment

`setup.rs` gains one spawn call ([decision 61](decision-register.md#decision-61)).
The call passes two read-only closures to `mirror_reconciler::spawn`.
The first closure maps a block hash to the post-state root of the block from the block store.
The second closure gives a runtime at a root through `RuntimeManager::spawn_runtime` and `RhoRuntime::reset`.
`spawn` installs `node_services()`, and it starts the reconciler only when the services have a mirror writer.
A node without the `chromadb` feature, or without a ChromaDB endpoint, starts no task.

Retired by [decision 114](decision-register.md#decision-114): `setup.rs` has no spawn call, so no node starts a reconciler.
The commit history holds the call.

Changed by [decision 109](decision-register.md#decision-109): a validator installs `node_services()`, and an observer installs the unavailable services (`node/src/rust/runtime/setup.rs:1017-1020`).
So only a validator of a `chromadb` build with a ChromaDB endpoint has a mirror writer.

`docker/shard.yml` pins the server image by digest (server version 1.0.0).
Each node gets `CHROMA_ENDPOINT` (`http://chroma-db:8000`) and its own `CHROMA_DATABASE`, so nodes never write each other's mirror.
The environment of the node anchor became a map, because Compose merges the environment of a service with the anchor only in that form.
The resolved configuration differs from the base only by these entries and by the pinned image.
`ChromaMirror` creates the database of the node once, before its first call that reads or writes it.

Changed by [decision 109](decision-register.md#decision-109): the readonly node of `docker/shard.yml` has no `CHROMA_DATABASE`, because an observer has no mirror.
Its environment entries stay in the file as a comment.

### 20.4 Facts of the pinned server

A disposable container of the pinned image answered the calls of the backend as follows.

*Table 120. The behavior of the pinned ChromaDB server (REST API v2).*

| Call | Behavior |
|---|---|
| `modify` with `new_metadata` | It replaces the whole metadata map. |
| distance | It lives in the configuration of the collection, which `modify` never changes. |
| `get_or_create` on an existing collection | It keeps the stored metadata. |
| upsert | It accepts bool metadata and null documents. |
| `get` with `where` and an empty `include` | It returns the ids only. |
| delete of an absent id | It succeeds. |
| a missing collection | It answers 404. |

On this host, `docker run -p` fails, because iptables has no DNAT support in the running kernel.
The live leg therefore reaches the container on its bridge address, which needs no NAT rule.

### 20.5 Tests

*Table 121. The tests of step 7c.*

| Test | Location | What it checks |
|---|---|---|
| `mirror_reconciler_skips_a_collection_at_its_watermark` | `reified/mirror_reconciler.rs` | A collection at the watermark of the block makes no call. |
| `mirror_reconciler_sets_the_watermark_of_a_collection_without_channels` | the same | A collection without channels needs no runtime, and its watermark advances. |
| `mirror_reconciler_keeps_the_watermark_without_a_runtime` | the same | Without a runtime at the root, the repair stops before the watermark. |
| `mirror_reconciler_keeps_the_dirty_marks_of_a_refused_listing` | the same | A refused listing fails the pass, and every dirty collection stays dirty. |
| `mirror_reconciler_keeps_the_dirty_mark_of_a_collection_that_it_cannot_make` | the same | A dirty collection that the pass cannot make stays dirty, and the other collections are repaired. |
| `mirror_reconciler_repairs_a_dirty_collection_at_its_watermark` | the same | A dirty collection is repaired at its watermark, and the watermark never decreases. |
| `mirror_writer_registers_the_channels_of_a_batch` | `reified/vectordb_services.rs` | A batch registers its channels after it makes the collection and before its upserts. |
| `mirror_writer_keeps_what_a_repair_needs` | the same | A dirty collection keeps the space, the distance and the union of the channels of its failed batches. |
| `vectordb_services_registry_of_reads_the_metadata` | the same | The registry reads the space id, the channels and the watermark, ignores other keys, and refuses a malformed registry key. |
| `mirror_reconcile_removes_orphans` | `rholang/tests/reified_vectordb_chroma.rs` | A pass deletes an orphan, adds a missing record and sets the watermark. A pass at the watermark leaves the collection, and a failed pass keeps the watermark. |
| `mirror_restart_rescans_reports` | the same | After a restart, a pass repairs every channel that the metadata registry names. |
| `mirror_reconcile_repairs_a_dirty_collection` | the same | A failed batch leaves its collection dirty, and the next pass repairs it at its watermark. |
| `mirror_reconciler_follows_the_finalized_blocks` | the same | The reconciler maps the `BlockFinalised` events to post-state roots, and its passes reach the newest block that the node holds. |
| `chroma_live_mirror_calls` | `rholang/tests/reified_vectordb_chroma_live.rs` | Every call of `ChromaMirror` against the pinned server, the metadata read-modify-write and the database of the node included. |
| `chroma_live_publish_and_reconcile` | the same | A native deploy publishes its records to the server through the writer, and a pass repairs an orphan and a missing record. |
| `chroma_live_sbert_embedder` | the same | The SBERT model gives one finite vector of 384 values for each text. |

The native tests read the finalized state of a chain of native deploys (`ChainState` in `rholang/tests/support/native.rs`).
It spawns a runtime over the history of the chain and resets it to a root, as the runtime manager of a node does.
The live suite compiles only with the `chromadb` feature, and it fails when `CHROMA_ENDPOINT` is not set.
`scripts/verify-reified/chroma-live.sh` starts a disposable server of the pinned image, gives each run a new database, and keeps the model cache under `target/`.

Retired by [decision 114](decision-register.md#decision-114): the six tests of `mirror_reconciler.rs` do not compile, because its module line is a comment.
The commit history holds the three registry and dirty-mark tests of `vectordb_services.rs`.
It holds the four reconciler tests of the suite and `ChainState` of `rholang/tests/support/native.rs` too.
`chroma_live_publish` replaces `chroma_live_publish_and_reconcile`: a native deploy publishes its records to the server through the writer.
The live leg runs `chroma_live_mirror_calls`, `chroma_live_publish` and `chroma_live_sbert_embedder`.

### 20.6 Negative controls

The harness `scripts/verify-reified/mirror-mutants.py` now holds the mutants of steps 7b and 7c.
Six mutants of step 7b moved with the code of step 7c, because the removal loop, the record builder and the dirty marks changed.
The run after step 7c applies all 34 mutants.

*Table 122. The mutation controls of step 7c.*

| Mutant | What it changes | Tests that fail |
|---|---|---|
| `registry-not-written` | A batch never registers its channels. | 4 |
| `capture-channels-dropped` | The capture keeps no channel of its writes. | 5 |
| `orphans-kept` | A pass keeps the orphans. | `mirror_reconcile_removes_orphans`, `mirror_reconcile_repairs_a_dirty_collection` |
| `missing-not-added` | A pass never adds a missing record. | 4 |
| `watermark-not-advanced` | A pass never advances the watermark. | 4 |
| `watermark-decreases` | A pass can lower the watermark. | `mirror_reconciler_repairs_a_dirty_collection_at_its_watermark` |
| `current-collection-repaired` | A pass repairs a collection at its watermark again. | `mirror_reconciler_skips_a_collection_at_its_watermark`, `mirror_reconcile_removes_orphans` |
| `dirty-ignored` | A dirty collection at its watermark is not repaired. | `mirror_reconciler_repairs_a_dirty_collection_at_its_watermark`, `mirror_reconcile_repairs_a_dirty_collection` |
| `dirty-not-remarked` | A dirty collection that a pass did not repair loses its mark. | `mirror_reconciler_keeps_the_dirty_mark_of_a_collection_that_it_cannot_make`, `mirror_reconciler_keeps_the_dirty_marks_of_a_refused_listing` |
| `dirty-not-prepared` | A pass neither makes a dirty collection nor registers its channels. | `mirror_reconciler_keeps_the_dirty_mark_of_a_collection_that_it_cannot_make` |
| `events-ignored` | The event task maps no block to its post-state. | `mirror_reconciler_follows_the_finalized_blocks` |

All 34 mutants fail tests, the 23 mutants of step 7b among them, and the harness restores the files.
The ChromaDB backend runs only in the live leg, so no mutant of the harness changes it.
Table 136 of section 24.5 gives the run of step 8d, with the properties of that step.

Retired by [decision 114](decision-register.md#decision-114): the 11 mutants of Table 122 change the channel registry or the reconciler, and no compiled code holds either now.
The harness keeps them as comments with a note.
Table 136a of section 24.5 gives the run of the 17 mirror mutants that remain.

### 20.7 Running the step-7c checks

To run the checks of step 7c, do these steps from the repository root:

1. Run `cargo test -p rholang --lib --test reified_vectordb_chroma -- mirror_ vectordb_services gate_9`.
2. Run `python3 scripts/verify-reified/mirror-mutants.py`, which must report `FAIL=0`.
3. Run `bash scripts/verify-reified/chroma-live.sh` on a host with Docker.
4. Run `cargo check -p node --features rholang/chromadb`.
5. Run `python3 scripts/verify-reified/check-footprint.py --policy p6` and `check-complete.py --phase p6`.

Changed by [decision 114](decision-register.md#decision-114): step 1 runs no test of the reconciler, and step 3 runs the three live tests of section 20.5.
Since [decision 90](decision-register.md#decision-90), steps 3 and 4 need the libtorch environment of section 18.7.


## 21. Phase P6, step 8a: the factory model, the VectorDB merges and the f64 mutant

Step 8a closes three obligations of design v3, section 6, and of the factory model.
It extends the Rocq model of the factories to the tables of the code, and it adds the property of the VectorDB params.
It adds the merge cases of the VectorDB family in native execution, with the soft bound of `capacity` of plan decision 71.
It also adds the f64-accumulation mutant of the numeric core.

### 21.1 The factory model

`SpaceFactory.v` now models the tables of the code of P6.
The model of P5 wave W2 had no PathMap rows, no alias `rho:space:PathMapSpace` and no PathMap schema, although the code had them since wave W3.
The model now has the six PathMap rows (ops 7 to 12) and the alias row (op 7).
It also has the two VectorDB rows (ops 6 and 25).
The three processes of P6 follow them: `rho:lang:vector` (op 35), `rho:vectordb:embed` (op 36) and `rho:vectordb:ann` (op 37).
Headlines 9 and 10 range over these rows, and headline 9 names the three processes of P6 as the other definitions.

Headline 14 (`vectordb_params_validated`) states the params of a VectorDB family:

- Exactly `hashmap:vectordb` and `vector:vectordb` take `capacity`, `dimensions`, `metric` and `mirror`, and they require `capacity` and `dimensions`.
- Every other family refuses the four names as unknown keys.
- `capacity` accepts the `GInt` values from 1 to 1,000,000, and `dimensions` the `GInt` values from 1 to 4,096.
- `metric` accepts the six metric names, and `mirror` accepts the name `chroma`.
- A call without `capacity`, or with `capacity` and without `dimensions`, fails with `MissingParam` on the first missing key in bytewise order.
- Gate 9 runs on the canonical params. It accepts a mirror exactly with the default qualifier and a metric that ChromaDB indexes: `cosine` (also without the param), `dot` or `euclidean`.

The first compile of the extended model measured a slow kernel check.
With the 23 rows of P5, the `Qed` of `definitions_incl` and of headline 9 took about 33 seconds each.
Without the six PathMap rows, it took 0.5 seconds.
A conversion strategy that unfolds the row tables last brings each `Qed` to milliseconds.
A strategy changes only the order of the unfolding, never what the kernel accepts.
The module now compiles in about 3 seconds, and its comment records the hypotheses that the measurement refuted.

### 21.2 The VectorDB merges

A VectorDB collection uses no counter (design v3 4.3), so its stores merge as the stores on a host channel do (M-1).
The merge suite (`rholang/tests/reified_merge_p5.rs`) now runs its node in one of two models of execution.
The P5 cases keep the legacy model, and the VectorDB cases run in native execution at the v6 limits (plan decision 69).

A store checks `capacity` against the view of its own transaction.
So two branches that each add a record to a collection one record below its capacity merge without a conflict.
The merged collection then holds one record more than its capacity.
No serial order gives that state, because the second deploy of a serial order fails with `CapacityExceeded`.

Plan decision 71 keeps this soft bound: a merge can exceed the capacity by at most the stores of the branch with fewer stores.
After an overflow, every store fails until removals bring the count below the capacity.
Headline 16 of `CounterConflict.v` (`capped_writes_soft_bound`) states the bound, the serial outcome and the check of a store.

### 21.3 Tests

*Table 123. The tests of step 8a.*

| Test | Location | What it checks |
|---|---|---|
| `prop_vectordb_params_validated` | `rholang/tests/reified_families.rs` | Headline 14: for every combination of the four params, the validation of both VectorDB families equals the oracle of the design. |
| `prop_vectordb_writes_commute` | `rholang/tests/reified_merge_p5.rs` | Headline 7 of `CounterConflict.v` for the VectorDB family below its capacity: the stores touch no counter, the branches do not conflict, and the merge is the state of both serial orders. |
| `prop_vectordb_capacity_soft_bound` | the same | Headline 16: from $`n`$ records and stores $`a`$ and $`b`$ that each fit a capacity $`c`$, the merge holds $`n + a + b \le c + \min(a, b)`$ records, and the serial order passes exactly when $`n + a + b \le c`$. |
| `space_collection_conflicts_vectordb_writes_merge` | the same | Two branches of stores merge into the state of both serial orders, and two takes of one record race on the record. |
| `space_collection_conflicts_vectordb_capacity_soft_bound` | the same | With a capacity of two, the merge holds three records. Then a store fails until two takes bring the count below the capacity. |

The two properties run 16 cases each, as every property of the merge suite does.
`prop_vectordb_capacity_soft_bound` also checks that its cases reach both sides of the bound.

### 21.4 Negative controls

*Table 124. The negative controls of step 8a.*

| Control | Kind | What it changes | Must fail in |
|---|---|---|---|
| `sf-p5-pathmap-alias-other-op` | Rocq mutant | The alias `PathMapSpace` names the op 0. | `alias_rows_facts` |
| `sf-p6-register-unwired` | Rocq mutant | A P6 row is registered without its dispatch arm. | `registered_rows` |
| `sf-p6-define-unregistered` | Rocq mutant | The factory of every P6 row is defined. | `definitions_incl` |
| `sf-p6-row-wrong-op` | Rocq mutant | `vector:vectordb` takes the op 24. | `rows_facts` |
| `sf-p6-vectordb-on-pathmap` | Rocq mutant | `pathmap:vectordb` gets the VectorDB schema. | `vectordb_schema` |
| `sf-p6-metric-required` | Rocq mutant | The VectorDB families require `metric`. | `vectordb_schema` |
| `sf-p6-capacity-zero` | Rocq mutant | `capacity` accepts 0. | `canonical_capacity_rule` |
| `sf-p6-capacity-bound` | Rocq mutant | The bound of `capacity` is 1,000,001. | `vectordb_params_validated` |
| `sf-p6-dimensions-bound` | Rocq mutant | The bound of `dimensions` is 4,097. | `vectordb_params_validated` |
| `sf-p6-metric-any-string` | Rocq mutant | `metric` accepts every string. | `canonical_metric_rule` |
| `sf-p6-mirror-any-string` | Rocq mutant | `mirror` accepts every string. | `canonical_mirror_rule` |
| `sf-p6-gate9-any-metric` | Rocq mutant | Gate 9 accepts a mirror with every metric name. | `check_mirror_spec` |
| `sf-p6-gate9-any-qualifier` | Rocq mutant | Gate 9 accepts a mirror with every qualifier. | `check_mirror_spec` |
| `sf-p6-gate9-no-default-metric` | Rocq mutant | Without the `metric` param, gate 9 has no metric. | `mirror_metric_default` |
| `sf-p6-indexed-manhattan` | Rocq mutant | ChromaDB indexes `manhattan` too. | `vectordb_params_validated` |
| `cc-capped-store-at-cap` | Rocq mutant | A store passes on a collection that holds the capacity. | `capped_pass_iff` |
| `cc-capacity-hard-claimed` | Rocq mutant | The claim that a merge never exceeds the capacity. | `capped_writes_soft_bound` |
| `dot-f64-accumulation` | Rust mutant | The dot product of dyadic vectors sums its terms in f64, with one rounding after each term. | 6 tests |

Five controls of P5 now cite the moved texts of the tables and of the schema.
All 41 controls of `SpaceFactory.v` and all 15 controls of `CounterConflict.v` fail where they must.
The f64 mutant fails `tensor_exact_dot_differs_from_f64_accumulation`, the reference vectors, the correctly rounded values and three exact-kernel tests.

### 21.5 Running the step-8a checks

To run the checks of step 8a, do these steps from the repository root:

1. Run `bash scripts/check-reified-rspaces-proofs.sh`, which must report `FAIL=0`.
2. Run `cargo test -p rholang --test reified_families --test reified_merge_p5`.
3. Run `python3 scripts/verify-reified/tensor-mutants.py`, which must report `FAIL=0`.
4. Run `python3 scripts/verify-reified/check-invariant-map.py`.
5. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p5.json`.

## 22. Phase P6, step 8b: the model of the VectorDB discipline and its properties

Step 8b models the discipline of one VectorDB collection in Rocq, and it maps the properties of the VectorDB suite to that model.
The module `VectorDbDiscipline.v` models the driver: RECEIVE-VDB, OFFER-VDB, and the tail with LIST-CASCADE, as one transaction of a space job.
Two new properties test the bound of a transaction and the conservation of records.
Seven Rocq mutants and three new Rust mutants show that the proofs and the properties depend on their rules.

### 22.1 The model

The model has one collection: its records, and its parked waiters in DR-75 order.
A query is abstract: an eligibility and a selection order, with the three facts that `Similarity.v` proves for the order of `tensor/exact.rs`.
The order is a permutation of the eligible records, and it depends only on the multiset of the records.
An insertion keeps the order of the other records.
The corollary `vdb_parameters_valid` discharges these facts with an insertion sort by a total order, so the hypotheses are consistent.

A waiter binds in single mode or in list mode, and the claims are for waiters without a guard (decision 37).
Each loop of a plan has fuel, and headline S24 shows that no loop runs out of it.

Let $`R`$ be the records of the collection and $`W`$ its parked waiters.
Let $`c`$ be the round cap `FIRE_ROUND_CAP`, $`f`$ the fires of the transaction, and $`o`$ the number of owed second sends.
The plans compute the fuel of each loop from the state at its start:

```math
\mathit{fuel}_{\mathrm{receive}} = 1 + \lvert R \rvert, \qquad
\mathit{fuel}_{\mathrm{offer}} = 1 + \lvert W \rvert, \qquad
\mathit{fuel}_{\mathrm{tail}} = 1 + 2\,(c - f) + o .
```

Each step of the tail decreases $`2\,(c - f) + o`$.
An owed send uses up one second send.
A cascade fire adds one fire and at most one owed send, the lifted member of a peek.

*Table 125. The headlines of `VectorDbDiscipline.v`.*

| Id | Theorem | Statement |
|---|---|---|
| S21 | `vdb_join_removal_exposes_nothing` | A removal keeps the order of each query window. So a greedy search of single-mode binds that fails before a removal fails after it. The search of one bind is the selection of the driver (design v3 4.6). |
| S22 | `vdb_no_pending_match` | A transaction that ends leaves no parked waiter without a guard that can fire, in single mode and in list mode (LM-b, decision 66). |
| S23 | `vdb_list_needs_cascade` | A computed negative result: without LIST-CASCADE, a receive ends with a parked list waiter that can fire (CE-2 of the arbitration). With the tail, the same transaction leaves no pending match. |
| S24 | `vdb_txn_bounded` | For a cap above 0, a transaction makes at most $`c`$ fires, and no loop runs out of its fuel (I-21, decision 49). |
| S25 | `vdb_no_record_lost` | Rule E (decision 45): a record of the pre-state is in the post-state of a transaction that ends, or a fire of a waiter that does not peek spent it. |

The invariant map also maps the replay property of the suite to S26, the theorem `replay_reproduces_play_run` (H23) of `EventCorrelation.v`.
The VectorDB plans stage only through the substrate, so the replay of their transactions is an instance of H23.
The model map `formal/reified-rspaces-model-map-p6.json` maps 16 Rust items of the driver, the engine and the fire count to S21 to S26.

### 22.2 The properties

*Table 126. The properties of the VectorDB suite and their headlines.*

| Property | Headlines | What it checks |
|---|---|---|
| `prop_vectordb_no_pending_match` | S21, S22, S23 | After each operation of a program without guards, a fresh receive with the pattern and the query of each parked waiter does not fire. |
| `prop_vectordb_list_is_ordered_and_complete` | S15 | A list holds $`\min(k, \lvert E \rvert)`$ values, and its delivered scores follow the selection order. |
| `space_native_vectordb_replay_equal` | S26 | Native replay reproduces the play of each query shape, with the errors, the phlo and the root of play. |
| `prop_vectordb_transactions_are_bounded` | S24 | Each transaction fires at most $`c`$ times. A flood of $`n \le 150`$ records or waiters drains in $`n`$ fires and $`\lfloor n / c \rfloor`$ stops at the round cap. |
| `prop_vectordb_records_are_conserved` | S25 | The last COMM that names a record that left the collection has no peeks. No record leaves when every receive peeks. |

Each property runs 64 cases with the fixed seed of the P5 runner.
The properties of agreement, of no pending match, of the bound and of conservation run each case on the driver and on the join engine.
The list property and the replay property run on the driver.
The map also names witness tests: the counterexamples CE-1 and CE-2, the carries at the round cap, and Rule E with embeddings.
The three join tests, the replay test and the restore of a member that a peek cascade lifts are witnesses too.

*Changed by [decision 90](decision-register.md#decision-90) (C6, step D): the agreement property `prop_vectordb_driver_and_engine_agree` retires with the rigged replay modes ([decision 125](decision-register.md#decision-125)).*

`prop_vectordb_transactions_are_bounded` follows the operation of each transaction of a chain.
A transaction that runs an operation stops at the round cap only after exactly $`c`$ fires.
A settle job starts its own count (decision 49).
It stops at the cap after $`c`$ fires of its own, or it resumes the stopped operation with the cause of that stop.

The generated programs stay below the cap, so each case also floods a collection with up to 150 records or parked receives.
One persistent operation then drains the flood.

The first version of this property claimed that a re-issue with the cause `RoundCap` always follows exactly $`c`$ fires.
Proptest refuted it with a flood of 64 parked receives in the join engine.
The settle job of the cap re-issued the persistent send with the cause `RoundCap` after 0 fires.
The engine owes a cascade search after every fire, and the driver owes it only when a record left.
So at the cap the engine continues in a settle job, which resumes the send with the cause of its stop.
Both behaviors satisfy S24, and the property now states the rule of the resume.

`prop_vectordb_records_are_conserved` compares the records before and after each operation of a program.
It identifies a record by the hash of its source produce and by its payload, its embedding and its persistence.
For each record that left, the last COMM of the operation that names its source produce must have no peeks.
That COMM is a fire of a waiter that does not peek, or its `K_retire`.
A `K_lift` also has no peeks, but the fire of the lifted record follows it, with the peeks of its waiter.

Each program runs in three variants.
The first variant is the program as generated.
In the second variant, every receive peeks, and then no record may leave.
The third variant is a drain: every send is not persistent, and every list waiter peeks.
After the program, the drain runs one plain receive without a peek for each operation, and each receive takes one record.
So each parked list waiter whose list is too long fires in a cascade when two eligible records remain.

The property reached its form in three measured steps.
The first version compared the values that the fires deliver, and that check was wrong.
A fire delivers the bindings of its pattern, so the pattern `[a, b]` delivers two values and not the record.
The second version accepted any COMM without peeks that names the record.
The mutant `driver-lift-not-owed` survived it, because a `K_lift` has no peeks.

A count over the 64 generated programs, with every list waiter as a peek, then showed a second gap.
Only 3 programs fired a parked list waiter after its own receive, and no program lifted a member for a peek waiter.
In the drain variant, 57 programs fire a parked list waiter later, with 102 such fires in the chains of receives.
The drain variant also makes 49 lifts that the fire of a peek waiter follows.
With the rule of the last COMM and the drain, the property fails under the mutant.
The witness test `space_vectordb_cascade_peek_restores_the_lifted_member` fails under it too, in its run on the driver.

### 22.3 Negative controls

*Table 127. The negative controls of step 8b.*

| Control | Kind | What it changes | Must fail in |
|---|---|---|---|
| `vdb-no-cascade` | Rocq mutant | The tail runs no LIST-CASCADE. | `first_cascade_none` |
| `vdb-peek-not-owed` | Rocq mutant | A peek fire of RECEIVE-VDB owes no second sends. | `receive_nl` |
| `vdb-lift-not-owed` | Rocq mutant | A cascade fire of a peek owes no second send for its lifted member. | `tail_nl` |
| `vdb-retire-unlogged` | Rocq mutant | An offer fire does not log the members that it retires. | `offer_nl` |
| `vdb-window-top1` | Rocq mutant | The query window of a join bind holds only its best record. | `jfill_mono` |
| `vdb-cont-on-persistent` | Rocq mutant | A fire whose persistent partner stays continues the loop. | `after_fire_cont` |
| `vdb-offer-never-fires` | Rocq mutant | OFFER-VDB fires no parked waiter. | `first_offer_none` |
| `cap-allows-one-more` | Rust mutant | A transaction fires $`c + 1`$ times before it stops. | `prop_vectordb_transactions_are_bounded` and 1 example test |
| `driver-lift-not-owed` | Rust mutant | A cascade fire of a peek in the driver owes no second send for its lifted member. | `prop_vectordb_records_are_conserved` and the witness `space_vectordb_cascade_peek_restores_the_lifted_member` |
| `engine-rule-e-dropped` | Rust mutant | A peek fire of the engine sends no record again. | `prop_vectordb_records_are_conserved` and `prop_vectordb_driver_and_engine_agree` (retired by [decision 90](decision-register.md#decision-90)) |

The plan named a control that drops the claims of the join search.
Without claims, the search of one bind is `find`, and `find` fails on a filtered list when it fails on the list.
So every statement of the module stays true, and that control would test only the text of a proof.
`vdb-window-top1` replaces it, because a window of the best record makes the removal claim of S21 false.

The first run of `vdb-lift-not-owed` failed in `tail_inv`, whose statement stays true.
That proof restated the next transaction in full, so it depended on the text of the rule.
The lemma `TI_drop_set` now proves the invariant on the transaction of the goal, and the control fails in `tail_nl`.
The module records both lessons under "Failed strategies".

The final run of `vectordb-mutants.py` kills all nine Rust mutants, and it restores the source files.
Each new mutant fails the property of its headline: S24 for `cap-allows-one-more`, and S25 for the two Rule E mutants.
Table 100 gives the counts of the six older mutants in the same run.

### 22.4 Running the step-8b checks

To run the checks of step 8b, do these steps from the repository root:

1. Run `bash scripts/check-reified-rspaces-proofs.sh`, which must report `FAIL=0`.
2. Run `cargo test -p rholang --test reified_vectordb`.
3. Run `python3 scripts/verify-reified/vectordb-mutants.py`, which must report `FAIL=0`.
4. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P6`.
5. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p6.json`.

## 23. Phase P6, step 8c: the TLA+ model of the VectorDB discipline

Step 8c adds `VectorDb.tla`, a TLA+ model of one VectorDB collection.
TLC explores every schedule of a few operations, with the settle jobs and the re-issues at the round cap.
The Rocq model of step 8b ends a transaction at its first stop, so these continuations are new in this model.
Five Unsafe controls show that each invariant depends on its rule, and a new property tests atomic list fires in Rust.

### 23.1 The model

Each step of the model is one space transaction: a fresh send, a fresh receive, a re-issued operation, or a settle job.
No other transaction runs inside it, so the step computes the whole transaction, as in `JoinCascade.tla`.
The payload img scores above doc for every query.
The query all makes every record eligible, and the query img makes only the img records eligible, as a bound does.
The selection order is the better score first, then the lower id, as the DR-75 tie-break.
A plain receive reads every record in id order, the canonical order.

The plans follow the driver.
RECEIVE-VDB fires a receive on its selection or parks it, and a peek owes its removed members as second sends.
OFFER-VDB offers an element to the first parked waiter that it fires, and a list fire without a peek retires the other members.
The tail offers the owed second sends first and then runs LIST-CASCADE.
One fire count runs through the transaction, and `AfterFire` is `FireRounds::after_fire`.

A review of the first draft against the code found three differences, and the model now follows the code in each case:

1. When the element of the operation stops at a divergent pair, the tail still runs in the same transaction (`finish_tail`). Only a stop at the round cap with work owed stops the transaction at once.
2. The owed second sends form a stack: the last owe runs first, and one fire owes its members in delivery order (`Tail::owe_all`).
3. A settle job of the driver runs in the join engine (`classify`). It offers its pending second sends first and then always runs the cascade (`Engine::run`, joins plan section 4.10).

*Table 128. The invariants of `VectorDb.tla`.*

| Id | Invariant | Statement | Rocq | Property |
|---|---|---|---|---|
| W1 | `QuiescentNoPendingMatch` | With no job outstanding, no parked waiter can fire on the records (LM-b). | S22 | `prop_vectordb_no_pending_match` |
| W2 | `ListAtomic` | A list fire without a peek spends each member of its list that is not persistent, in the transaction of the fire. | none | `prop_vectordb_list_fires_are_atomic` |
| W3 | `PeekConservation` | Every record that was stored is stored, spent by a fire of a waiter that does not peek, or pending in a settle job (Rule E). | S25 | `prop_vectordb_records_are_conserved` |
| W4 | `CascadeTerminates` | Each step of each tail lowers $`2\,(c - f) + o`$ or stops the transaction, and no transaction runs out of its fuel. | S24 | `prop_vectordb_transactions_are_bounded` |

A transaction that runs out of its fuel commits nothing in the model.
It only records the failed check of W4, so no other invariant sees a partial transaction.

### 23.2 Configurations

*Table 129. The safe configurations of `VectorDb.tla`.*

| Configuration | What it covers | Distinct states | Depth |
|---|---|---|---|
| `MC_VectorDb_List` | Single and list waiters of the query all, with peeks and persistent sends. Five operations reach CE-1 and CE-2. | 64,597 | 8 |
| `MC_VectorDb_Persist` | Persistent receives and sends at $`c = 1`$: divergent pairs, re-issues and settle jobs. | 17,193 | 9 |
| `MC_VectorDb_Plain` | Plain receives and list waiters of the queries all and img, with the list lengths all, 1 and 3. | 1,677,464 | 8 |

A safe run passes only if it reaches the states that it claims to cover.
So temporary invariants that deny each state checked the persist configuration, and TLC violated each one within four steps.
The states are an outstanding settle job, an outstanding re-issued operation, and a settle job with a resume operation.
Two pending second sends, and a persistent waiter parked next to records, are states of the check too.

### 23.3 Negative controls

*Table 130. The Unsafe controls of `VectorDb.tla`.*

| Control | Rule it reverts | Refutes | Shortest trace |
|---|---|---|---|
| `VdbNoCascadeUnsafe` | The tail runs no LIST-CASCADE. | W1 | CE-2: 5 transactions |
| `VdbParkOnlyWhileEmptyUnsafe` | LM-a: a list waiter parks only while no record is eligible. | W1 | CE-1: 3 transactions |
| `VdbNoRetireUnsafe` | A list fire without a peek retires no other member. | W2 | 3 transactions |
| `VdbDropOwedUnsafe` | A peek fire owes no second sends. | W3 | 2 transactions |
| `VdbUncountedCascadeUnsafe` | A cascade fire does not count toward the fires. | W4 | 5 transactions |

Each control refutes exactly its invariant, and the complement run without that invariant finds no violation.
Design v3 names the first three controls.
The last two give W3 and W4 a control each, so that no invariant of the model is vacuous.

### 23.4 The property of atomic list fires

The first run of the step-8b harness showed a gap: only the example tests CE-1 and CE-2 killed the mutant `no-member-retire`.
`prop_vectordb_list_fires_are_atomic` now tests W2 on generated programs.
It gives each send a distinct payload, so the values that a list fire binds name the members of its list.
After each operation, a member of a list fire of a waiter that does not peek may stay stored only when it is persistent.
Each program also runs as a drain whose list waiters keep their peek flags, so cascade fires without a peek occur.
The property fails under `no-member-retire`, together with the two example tests.

The final run of `vectordb-mutants.py` with this property kills all nine Rust mutants and restores the source files.
Table 100 gives the counts of that run.

### 23.5 Running the step-8c checks

To run the checks of step 8c, do these steps from the repository root:

1. Run `bash scripts/check-reified-rspaces-tla-invariants.sh`, which must report `FAIL=0`.
2. Run `cargo test -p rholang --test reified_vectordb`.
3. Run `python3 scripts/verify-reified/vectordb-mutants.py`, which must report `FAIL=0`.
4. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P6`.
5. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p6.json`.


## 24. Phase P6, step 8d: the model of the mirror and the replies of `rho:lang:vector`

Step 8d adds two formal models and maps the properties of the mirror and of `rho:lang:vector` to them.
`ChromaMirror.tla` models the ChromaDB mirror of a VectorDB space on one node, and the replay of its deploys on another node.
`VectorOps.v` proves the kind and the rounding of the replies of `rho:lang:vector`.
Seven new properties test the capture, the journal, the writer, the reconciler and the recorded processes.

### 24.1 The model of the mirror

The records of a space are consensus state, and the mirror of a node is a copy of the records outside consensus.
Each step of the model is one action.
The actions are a deploy, an exploratory evaluation, a batch of the writer, a finalization, a reconciler pass and a replay.
A deploy maps the records of its pre-state to its post-state, and its block holds the post-state.
A deploy that calls `ann` asks the mirror and records the answer.
It then consumes the first stored record that the answer names, as the exact query `ids=` does.

The mirror path of the model follows the code in this order:

1. Each space job records the net writes of its transaction in the journal of the evaluation.
2. A final result with no errors publishes the journal, and any other result drops it (M1, decision 66).
3. The start of each root evaluation drops a journal that no result settled.
4. A publication never waits, and a full queue marks the collection dirty.
5. The writer applies each batch in order, and a batch that fails after its attempts marks the collection dirty.
6. A reconciler pass repairs each registered channel of a stale or dirty collection to the view of the newest finalized block.

Replay runs on another node, with a mirror in any state.
It uses the recorded answer of `ann`, and it makes the checks of `ann` as play does (decision 67).
The header of the module names the Rust code of each action, with 18 line ranges that `check-model-map.py` validates.

Merge 2 makes these changes to the model:

- Changed by [decision 98](decision-register.md#decision-98): a play publishes the batch of each commit, whatever the final result of its deploy, and no replay publishes. The journal, its settle and its clear are retired.
- Changed by [decision 98](decision-register.md#decision-98): an exploratory evaluation plays on the services of the node, as the dry run of the base does. So it publishes too.
- Changed by [decision 104](decision-register.md#decision-104): replay delivers the recorded answer of `ann`, and it makes no check against consensus state.
- Changed by [decision 114](decision-register.md#decision-114): a full queue drops the batch, and so does a batch that fails after its attempts. Finalization, the reconciler pass and the watermark are retired.
- The actions are now `Deploy`, `Explore`, `Apply` and `Replay`. The header names the code by function only, and the model map of P6 gives the lines of its 11 mirror items.

A deploy of the model is one transaction.
In the code, the journal keeps the last write of each record of a deploy.
So a record that one transaction stores and a later transaction removes leaves a delete.
That delete names an id that the mirror does not hold, and ChromaDB accepts it with no effect.

Changed by [decision 98](decision-register.md#decision-98): no journal joins the writes of two transactions now, because each commit publishes its own batch.
So one commit of the code is one deploy of the model, and the batches of a deploy keep the commit order.

*Table 131. The invariants of `ChromaMirror.tla`.*

| Id | Invariant | Statement |
|---|---|---|
| W5 | `ConsensusIndependentOfMirror` | The post-state of each deploy is a function of its pre-state and its recorded answer only. |
| W6 | `AdvisoryRecorded` | Replay uses the recorded answer of `ann` and never asks its own mirror. |
| W7 | `EqualHostWork` | Play and replay make the same checks of an `ann` call, so they reserve the same host work for them (decision 67). |
| W8 | `PublishOnlyOnSuccess` | Every published write comes from a deploy whose final result has no errors (M1). |
| W9 | `NetWritesExact` | A published batch upserts exactly the records that its deploy added and deletes exactly the records that it removed. A Rule E pair writes nothing. |
| W10 | `PublishNeverWaits` | A publication never waits for the writer. |
| W11 | `ReconciledEqualsFinalizedView` | After a reconciler pass that finishes, the mirror holds the finalized view on every registered channel. |
| W12 | `WatermarkHonest` | The watermark of a collection never passes the block of the last pass that finished. |

Retired by [decision 104](decision-register.md#decision-104): W7, because replay makes no check of `ann`.
Retired by [decision 98](decision-register.md#decision-98): W8, because a failed deploy publishes its commits.
Retired by [decision 114](decision-register.md#decision-114): W11 and W12, because nothing repairs the mirror.
Changed by [decision 98](decision-register.md#decision-98): W9 states the batch of one commit of a play.
Added by [decision 98](decision-register.md#decision-98): the two invariants of Table 131a.

*Table 131a. The invariants that merge 2 adds to `ChromaMirror.tla`.*

| Id | Invariant | Statement |
|---|---|---|
| W13 | `ReplayNeverPublishes` | Replay, reporting and native replay publish nothing, as no replay of the base calls a service (DR-114). |
| W14 | `OnePublicationPerCommit` | A commit of a play publishes its net writes at most once, at the commit, whatever the final result of its deploy. |

### 24.2 Configuration and negative controls

`MC_ChromaMirror` has two record ids on two channels, three deploys, eight steps and a queue of one batch.
TLC explores 1,722,212 distinct states to the depth 9, and no invariant fails.
A queue of one batch is full after one publication, so the configuration reaches the dirty path of the writer.

*Table 132. The Unsafe controls of `ChromaMirror.tla`.*

| Control | Rule it reverts | Refutes |
|---|---|---|
| `MirrorWriteInTxnUnsafe` | The deploy writes the mirror inside its transaction, and a failed write aborts the deploy. | W5 |
| `UnrecordedAdvisoryUnsafe` | Replay asks its own mirror. | W6 |
| `AnnChecksOnlyInPlayUnsafe` | Replay returns the recorded answer before the checks. | W7 |
| `PublishFailedDeployUnsafe` | A deploy whose result has errors publishes its journal. | W8 |
| `BeginScopeKeepsJournalUnsafe` | The start of a root evaluation keeps the journal of an exploratory evaluation. | W8 |
| `RuleEUpsertUnsafe` | A peek upserts the record that it stored again. | W9 |
| `BlockingPublishUnsafe` | A full queue makes the publication wait. | W10 |
| `OrphansKeptUnsafe` | A pass keeps the orphans of a registered channel. | W11 |
| `WatermarkAfterFailureUnsafe` | A failed pass sets the watermark. | W12 |

Each control refutes exactly its invariant, and the complement run without that invariant finds no violation.

Changed by [decision 98](decision-register.md#decision-98), [decision 104](decision-register.md#decision-104) and [decision 114](decision-register.md#decision-114): merge 2 changes the model, so TLC checked it again with the same bounds.
TLC 2.19 ran with 2 workers and a heap limit of 2 GB, with `Ids = {1, 2}`, `MaxDeploys = 3`, `MaxEvents = 8` and `QCap = 1`.
The safe configuration has 382,810 distinct states to the depth 9, and no invariant fails.
Before merge 2, the model of decision 98 alone had 4,492,438 distinct states.

*Table 132a. The Unsafe controls of `ChromaMirror.tla` after merge 2.*

| Control | Rule it reverts | Refutes | Violation | Complement run |
|---|---|---|---|---|
| `MirrorWriteInTxnUnsafe` | The deploy writes the mirror inside its transaction, and a failed write aborts the deploy. | W5 | 41 states, depth 3 | 488,176 states, no violation |
| `UnrecordedAdvisoryUnsafe` | Replay asks its own mirror. | W6 | 423 states, depth 4 | 488,954 states, no violation |
| `RuleEUpsertUnsafe` | A peek upserts the record that it stored again. | W9 | 411 states, depth 4 | 477,960 states, no violation |
| `BlockingPublishUnsafe` | A full queue makes the publication wait. | W10 | 24 states, depth 3 | 636,972 states, no violation |
| `ReplayPublishesUnsafe` | The retired settle of native replay publishes the writes of the replayed deploy. | W13 | 444 states, depth 4 | 515,050 states, no violation |
| `SettleAlsoPublishesUnsafe` | The retired settle of M1 publishes the writes of a deploy without errors a second time. | W14 | 21 states, depth 3 | 382,810 states, no violation |

Each complement run reaches the depth 9.
The complement run of `SettleAlsoPublishesUnsafe` has as many states as the safe run.
With a queue of one batch, the second publication finds the queue full and is dropped, so only the flag of W14 differs.
Merge 2 retires `AnnChecksOnlyInPlayUnsafe` (decision 104), `PublishFailedDeployUnsafe` and `BeginScopeKeepsJournalUnsafe` (decision 98), and `OrphansKeptUnsafe` and `WatermarkAfterFailureUnsafe` (decision 114).
Their configuration files stay, with every line a comment.

### 24.3 The replies of `rho:lang:vector`

`rho:lang:vector` computes `add`, `scale` and `dot` exactly, and it replies in the widest kind of its inputs (decision 66, design v3 section 4.7).
An integer input gives the integer kind, a rational or a fixed-point input gives the rational kind, and a float input gives the float kind.
`VectorOps.v` models a number as an integer, a rational, or a float with its exact value, in the rationals of the Rocq standard library.
The rounding to nearest is an abstract function $`\mathrm{rnd}`$, so the claims hold for every rounding.

*Table 133. The headlines of `VectorOps.v`.*

| Id | Theorem | Statement |
|---|---|---|
| S27 | `vector_replies_exact` | The reply of `add`, `scale` and `dot` has the widest kind of the inputs. It is the exact value for the integer and the rational kinds. For the float kind it is $`\mathrm{rnd}`$ of the exact value, so `dot` rounds its exact sum once (decision 54). |
| S28 | `root_midpoint_nearest` | Let $`r`$ be a representable reply with the neighbours $`l < r < h`$, and let $`s \ge 0`$ be the root of $`x`$. If the squares of the midpoints bound $`x`$, no representable value is nearer to $`s`$ than $`r`$. |

The bound of S28 is:

```math
\left(\frac{l + r}{2}\right)^{2} \le x \le \left(\frac{r + h}{2}\right)^{2},
```

where the lower bound applies only when $`(l + r)/2 > 0`$.
`prop_vector_ops_roots_are_correctly_rounded` checks these two bounds exactly for the reply of `norm`, with the adjacent `f64` values as $`l`$ and $`h`$.
So S28 turns the check of the property into the claim that the root is correctly rounded.

S27 also shows that one branch of `number_par` is unreachable.
That branch fails with `Inconsistent` when an integer reply has a value that is not an integer.
The invariant map adds `prop_vector_ops_dot_laws` to S6 and `prop_vector_ops_distance_laws` to S7 of `Similarity.v`.

### 24.4 The properties

*Table 134. The properties of step 8d.*

| Property | File | Covers | What it checks |
|---|---|---|---|
| `prop_vector_ops_agree_with_an_exact_oracle` | `reified_vector_ops.rs` | S27 | On integers, rationals and fixed-point decimals, `add`, `scale` and `dot` equal the exact values, in the widest kind of the inputs. |
| `prop_vector_ops_float_inputs_give_floats` | `reified_vector_ops.rs` | S27 | A float among the inputs gives float values. On dyadic inputs whose results are exact in `f64`, they equal the exact values. |
| `prop_vector_ops_dot_laws` | `reified_vector_ops.rs` | S6 | `dot` is symmetric, and one permutation of the coordinates of both vectors keeps its value. |
| `prop_vector_ops_distance_laws` | `reified_vector_ops.rs` | S7 | The distance is not negative, symmetric, and zero from a vector to itself. The norm of a vector is its distance from zero. |
| `prop_vector_ops_roots_are_correctly_rounded` | `reified_vector_ops.rs` | S28 | The reply of `norm` satisfies the midpoint bounds of S28. |
| `prop_mirror_capture_net_writes_are_the_change` | `spaces/mirror.rs` | W9 | The capture upserts each record with an embedding that a transaction added, and it deletes each record that the transaction removed. |
| `prop_mirror_journal_keeps_the_last_write` | `spaces/mirror.rs` | W9 | The journal keeps the last write of each record id, and it gives one batch for each collection. |
| `prop_mirror_writer_applies_the_accepted_batches` | `reified/vectordb_services.rs` | W10 | A full queue refuses a batch and never waits. The writer applies the batches that the queue took, in order, and it marks dirty each collection whose batch it did not apply. |
| `prop_mirror_reconciler_watermarks_follow_finished_repairs` | `reified/mirror_reconciler.rs` | W12 | A watermark changes only through a repair that finishes, to the larger of the block and the old watermark. A dirty collection that a pass does not finish stays dirty. |
| `prop_mirror_tracks_the_published_deploys` | `reified_vectordb_chroma.rs` | W8, W9 | After each step of a generated chain, the mirror holds the records that the state changes of the successful deploys give. |
| `prop_mirror_reconcile_repairs_the_finalized_view` | `reified_vectordb_chroma.rs` | W11 | A pass that fails keeps the mirror and the watermark, and a pass that finishes holds exactly the records of the finalized state. |
| `prop_vectordb_services_replay_reproduces_the_recorded_outputs` | `reified_vectordb_chroma.rs` | W5, W6, W7 | Native replay with other services reproduces play with a complete journal, and it asks no mirror and no embedder. |

The properties of `reified_vector_ops.rs` run 64 cases, and the suite properties run 16 cases, both with the fixed seed of the P5 runner.
The suite properties run in the latest execution model: native play and native replay certification (decision 69).
The four in-module properties run 64 cases with a fixed seed of their own.
The invariant map also names seven example tests of the suite as witnesses of W5, W6 and W8 to W12.

Merge 2 retires four properties of Table 134, and it adds one property:

- Retired by [decision 98](decision-register.md#decision-98): `prop_mirror_journal_keeps_the_last_write`, because no journal exists. `prop_mirror_tracks_the_writes_of_every_play` replaces `prop_mirror_tracks_the_published_deploys`, and it covers W9, W13 and W14.
- Retired by [decision 114](decision-register.md#decision-114): `prop_mirror_reconciler_watermarks_follow_finished_repairs` and `prop_mirror_reconcile_repairs_the_finalized_view`, because nothing repairs the mirror.
- Changed by [decision 114](decision-register.md#decision-114): `prop_mirror_writer_applies_the_accepted_batches` checks that the writer drops each batch that the queue refuses, and each batch that fails after its attempts.
- Changed by [decision 104](decision-register.md#decision-104): `prop_vectordb_services_replay_reproduces_the_recorded_outputs` covers W5 and W6, and replay makes no check of an `ann` call.

The invariant map now names seven witness tests of the suite for W5, W6, W9, W10, W13 and W14.
They are `mirror_never_blocks_deploy`, `vectordb_ann_replay_equal`, `mirror_publishes_the_commits_of_a_failed_deploy`, `mirror_exploratory_evaluation_publishes_its_commits`, `mirror_rule_e_coalesces`, `mirror_publishes_each_commit_of_a_deploy_in_order` and `mirror_replay_publishes_nothing`.

Four hypotheses of the first versions failed, and each one is recorded here with its cause.

1. The capture of a removed record without an embedding was expected to write nothing. It writes a delete, because the capture does not read the removed datum. The mirror never holds such a record, so the delete has no effect. The property now applies the rule of embeddings to upserts only.
2. An exploratory evaluation was expected to succeed. It can fail with `CapacityExceeded` on a full collection, and it then publishes nothing. The property accepts that failure.
3. The test chain plays a failed deploy without a revert, unlike the deploys of a block. So the property follows the state changes of the successful deploys only, and not the state of the chain.
4. Play and replay were expected to reserve the same total host work. Native replay certification also verifies the committed evidence, so it reserves more. For one `embed` call, replay reserved 77,826,946 verification bytes, and play reserved 8,869,621.

The fourth result does not contradict decision 67.
The checks of an `ann` call are journaled native operations, so replay must make each check of play, or the certification finds an incomplete journal.
`prop_vectordb_services_replay_reproduces_the_recorded_outputs` checks that completeness, and it does not compare the totals.

Changed by [decision 98](decision-register.md#decision-98): the property of hypotheses 2 and 3 is retired.
Its replacement, `prop_mirror_tracks_the_writes_of_every_play`, follows the commits of every play, the failed and the exploratory deploys included.
Changed by [decision 89](decision-register.md#decision-89): hypothesis 4 measured the host-work meter, which DR-131 of the base removed.
Changed by [decision 104](decision-register.md#decision-104): replay makes no check of an `ann` call, because the config read writes no journal row.

### 24.5 Negative controls

*Table 135. The Rocq controls of step 8d.*

| Control | What it changes | Must fail in |
|---|---|---|
| `vo-kjoin-narrower` | The join of two kinds takes the narrower kind. | `kjoin_rank` |
| `vo-dot-rounds-each-term` | `dot` rounds each product before the sum. | `vector_replies_exact` |
| `vo-faithful-root-bound` | The check bounds $`x`$ by $`h^{2}`$ instead of the square of the midpoint, which allows a faithful rounding. | `root_midpoint_nearest` |

*Table 136. The run of the mirror and services mutants in step 8d.*

| Harness | Mutant | Tests that fail | New properties that fail |
|---|---|---|---|
| mirror | `publish-with-errors` | 2 | `prop_mirror_tracks_the_published_deploys` |
| mirror | `publish-on-err` | 2 | `prop_mirror_tracks_the_published_deploys` |
| mirror | `no-play-settle` | 14 | `prop_mirror_reconcile_repairs_the_finalized_view`, `prop_mirror_tracks_the_published_deploys` |
| mirror | `no-replay-settle` | 1 | none |
| mirror | `begin-scope-keeps-journal` | 2 | `prop_mirror_tracks_the_published_deploys` |
| mirror | `journal-not-appended` | 14 | `prop_mirror_reconcile_repairs_the_finalized_view`, `prop_mirror_tracks_the_published_deploys` |
| mirror | `rule-e-upserts` | 3 | `prop_mirror_capture_net_writes_are_the_change` |
| mirror | `new-then-removed-deletes` | 2 | `prop_mirror_capture_net_writes_are_the_change` |
| mirror | `persistent-removed` | 3 | `prop_mirror_capture_net_writes_are_the_change` |
| mirror | `incoming-removed` | 3 | `prop_mirror_capture_net_writes_are_the_change` |
| mirror | `foreign-channel-removed` | 2 | `prop_mirror_capture_net_writes_are_the_change` |
| mirror | `non-finite-mirrored` | 1 | none |
| mirror | `document-dropped` | 2 | none |
| mirror | `persistence-dropped` | 2 | none |
| mirror | `capture-without-mirror-param` | 2 | none |
| mirror | `journal-first-write-wins` | 3 | `prop_mirror_journal_keeps_the_last_write` |
| mirror | `dot-as-cosine` | 2 | none |
| mirror | `capture-index-shifted` | 11 | `prop_mirror_reconcile_repairs_the_finalized_view`, `prop_mirror_tracks_the_published_deploys` |
| mirror | `writer-no-retry` | 4 | none |
| mirror | `failed-batch-not-dirty` | 5 | `prop_mirror_writer_applies_the_accepted_batches` |
| mirror | `full-queue-not-dirty` | 3 | `prop_mirror_writer_applies_the_accepted_batches` |
| mirror | `collection-not-ensured` | 19 | `prop_mirror_writer_applies_the_accepted_batches`, `prop_mirror_reconcile_repairs_the_finalized_view`, `prop_mirror_tracks_the_published_deploys` |
| mirror | `deletes-skipped` | 10 | `prop_mirror_writer_applies_the_accepted_batches`, `prop_mirror_tracks_the_published_deploys` |
| mirror | `registry-not-written` | 5 | `prop_mirror_reconcile_repairs_the_finalized_view` |
| mirror | `capture-channels-dropped` | 6 | `prop_mirror_reconcile_repairs_the_finalized_view` |
| mirror | `orphans-kept` | 3 | `prop_mirror_reconcile_repairs_the_finalized_view` |
| mirror | `missing-not-added` | 5 | `prop_mirror_reconcile_repairs_the_finalized_view` |
| mirror | `watermark-not-advanced` | 6 | `prop_mirror_reconciler_watermarks_follow_finished_repairs`, `prop_mirror_reconcile_repairs_the_finalized_view` |
| mirror | `watermark-decreases` | 2 | `prop_mirror_reconciler_watermarks_follow_finished_repairs` |
| mirror | `current-collection-repaired` | 2 | none |
| mirror | `dirty-ignored` | 3 | `prop_mirror_reconciler_watermarks_follow_finished_repairs` |
| mirror | `dirty-not-remarked` | 3 | `prop_mirror_reconciler_watermarks_follow_finished_repairs` |
| mirror | `dirty-not-prepared` | 2 | `prop_mirror_reconciler_watermarks_follow_finished_repairs` |
| mirror | `events-ignored` | 1 | none |
| services | `embed-not-recorded` | 4 | `prop_vectordb_services_replay_reproduces_the_recorded_outputs` |
| services | `ann-not-recorded` | 4 | `prop_vectordb_services_replay_reproduces_the_recorded_outputs` |
| services | `embed-replay-recomputes` | 3 | `prop_vectordb_services_replay_reproduces_the_recorded_outputs` |
| services | `ann-replay-recomputes` | 4 | `prop_vectordb_services_replay_reproduces_the_recorded_outputs` |
| services | `ann-checks-only-in-play` | 4 | `prop_vectordb_services_replay_reproduces_the_recorded_outputs` |
| services | `quota-dropped` | 1 | none |
| services | `non-finite-accepted` | 1 | none |
| services | `mirror-check-dropped` | 1 | none |
| services | `k-unbounded` | 1 | none |
| services | `channel-digest-of-the-space` | 1 | none |
| services | `malformed-id-kept` | 1 | none |
| services | `config-entry-dropped` | 2 | none |

All 34 mirror mutants and all 12 services mutants fail tests, and both harnesses restore the files.
In 30 runs, a new property of step 8d is among the failing tests.
Tables 118 and 122 record the runs of steps 7b and 7c, before these properties existed.

Added by the merge of `feature/cost-accounted-rho` at `702496775`: Table 136a gives the run of 2026-10-28, after [decisions 98](decision-register.md#decision-98) and 104 to 116.
The run used steps 4 and 5 of section 24.6, with the libtorch environment of section 18.7.

*Table 136a. The run of the mirror and services mutants after the decisions of the oracle mode (decisions 98 and 104 to 116).*

| Harness | Mutant | Tests that fail | Properties that fail |
|---|---|---|---|
| mirror | `replay-publishes` | 2 | `prop_mirror_tracks_the_writes_of_every_play` |
| mirror | `commit-not-published` | 9 | `prop_mirror_tracks_the_writes_of_every_play` |
| mirror | `batch-drops-deletes` | 5 | `prop_mirror_tracks_the_writes_of_every_play` |
| mirror | `rule-e-upserts` | 7 | `prop_mirror_capture_net_writes_are_the_change`, `prop_mirror_tracks_the_writes_of_every_play` |
| mirror | `new-then-removed-deletes` | 2 | `prop_mirror_capture_net_writes_are_the_change` |
| mirror | `persistent-removed` | 3 | `prop_mirror_capture_net_writes_are_the_change` |
| mirror | `incoming-removed` | 3 | `prop_mirror_capture_net_writes_are_the_change` |
| mirror | `foreign-channel-removed` | 2 | `prop_mirror_capture_net_writes_are_the_change` |
| mirror | `non-finite-mirrored` | 1 | none |
| mirror | `document-dropped` | 2 | none |
| mirror | `persistence-dropped` | 2 | none |
| mirror | `capture-without-mirror-param` | 2 | none |
| mirror | `dot-as-cosine` | 2 | none |
| mirror | `capture-index-shifted` | 8 | `prop_mirror_tracks_the_writes_of_every_play` |
| mirror | `writer-no-retry` | 4 | none |
| mirror | `collection-not-ensured` | 13 | `prop_mirror_writer_applies_the_accepted_batches`, `prop_mirror_tracks_the_writes_of_every_play` |
| mirror | `deletes-skipped` | 9 | `prop_mirror_writer_applies_the_accepted_batches`, `prop_mirror_tracks_the_writes_of_every_play` |
| services | `embed-not-recorded` | 7 | `prop_vectordb_services_replay_reproduces_the_recorded_outputs` |
| services | `ann-not-recorded` | 6 | `prop_vectordb_services_replay_reproduces_the_recorded_outputs` |
| services | `embed-replay-recomputes` | 6 | `prop_vectordb_services_replay_reproduces_the_recorded_outputs` |
| services | `ann-replay-recomputes` | 6 | `prop_vectordb_services_replay_reproduces_the_recorded_outputs` |
| services | `ann-replay-checks` | 1 | none |
| services | `quota-dropped` | 1 | none |
| services | `non-finite-accepted` | 1 | none |
| services | `mirror-check-dropped` | 1 | none |
| services | `k-unbounded` | 1 | none |
| services | `channel-digest-of-the-space` | 1 | none |
| services | `malformed-id-kept` | 1 | none |
| services | `config-entry-dropped` | 2 | none |

All 17 mirror mutants and all 12 services mutants fail tests, and both harnesses restore the files.
The checksums of the seven mutated source files equal the checksums of a copy that was taken before the run.
In 15 runs, a property test is among the failing tests.

The mutant set changed from Table 136 in these ways:

- Retired by [decision 98](decision-register.md#decision-98): the seven mutants of the journal and its settle. They are `publish-with-errors`, `publish-on-err`, `no-play-settle`, `no-replay-settle`, `begin-scope-keeps-journal`, `journal-not-appended` and `journal-first-write-wins`.
- Retired by [decision 114](decision-register.md#decision-114): the 13 mutants of the dirty marks, the channel registry and the reconciler. They are `failed-batch-not-dirty`, `full-queue-not-dirty`, `registry-not-written`, `capture-channels-dropped`, `orphans-kept`, `missing-not-added`, `watermark-not-advanced`, `watermark-decreases`, `current-collection-repaired`, `dirty-ignored`, `dirty-not-remarked`, `dirty-not-prepared` and `events-ignored`.
- Added by [decision 98](decision-register.md#decision-98): three mutants revert the new rules of the publication. `replay-publishes` lets a replay publish (W13). `commit-not-published` drops the batch of a commit (W14). `batch-drops-deletes` drops the deletes of a batch (W9).
- Retired by [decision 104](decision-register.md#decision-104): `ann-checks-only-in-play`. Its replacement `ann-replay-checks` makes replay check the call again (section 18.6).
- The harnesses keep each retired mutant as a comment with a note.

### 24.6 Running the step-8d checks

To run the checks of step 8d, do these steps from the repository root:

1. Run `bash scripts/check-reified-rspaces-proofs.sh`, which must report `FAIL=0`.
2. Run `bash scripts/check-reified-rspaces-tla-invariants.sh`, which must report `FAIL=0`.
3. Run `cargo test -p rholang --lib --test reified_vectordb_chroma --test reified_vector_ops`.
4. Run `python3 scripts/verify-reified/mirror-mutants.py`, which must report `FAIL=0`.
5. Run `python3 scripts/verify-reified/vectordb-services-mutants.py`, which must report `FAIL=0`.
6. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P6`.
7. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p6.json`.

Changed by [decision 113](decision-register.md#decision-113): step 3 needs `--features chromadb`, else it compiles no test of `embed` and `ann`.
That feature needs the libtorch environment of section 18.7, and the harness of step 5 sets the same environment.

## 25. Phase P6, step 8e: the documents of the VectorDB family

Step 8e writes the documents of phase P6 (design v3 section 7, tracker leaf `rrs-doc-vectordb-tensor-chroma`).
Each document states what the code of steps 1 to 8d does, and the citations name its lines.

*Table 137. The documents of step 8e.*

| Document | Part | Content |
|---|---|---|
| [specification.md](specification.md) | [3.9](specification.md#39-vectordb), [9](specification.md#9-system-processes-of-the-vectordb-family) and [10](specification.md#10-the-chromadb-mirror) | The rules VD-1 to VD-14 of the VectorDB discipline, SP-1 to SP-6 of the system processes, and MR-1 to MR-7 of the mirror. Table 9 gives the evidence of each rule. |
| [design.md](design.md) | [N15](design.md#n15-phase-p6-the-vectordb-family) and [N16](design.md#n16-phase-p6-the-chromadb-search-backend) | The number model, the records and the selection, the driver, the join engine, the factory, `rho:lang:vector`, native execution, the services of a node, the mirror path, and the recorded processes. |
| [syntax-contract.md](syntax-contract.md) | Params and queries at run time | The factory params of the family, the send param `embedding`, and the checks of a query with their codes. |
| [decision-register.md](decision-register.md) | Decisions 66 to 71 | The entries of the decisions of P6, and the amendments of decisions 56 and 57. |
| [glossary.md](glossary.md) | Part 2 | 20 terms, from the exact value to the advisory query. |
| [`../../rholang/21-reified-spaces.md`](../../rholang/21-reified-spaces.md) | VectorDB spaces | The language section on VectorDB spaces. Step S5 of P10 completed the chapter ([section 35.4](#354-step-s5-the-documents)). |
| [`../../rholang/chromadb.md`](../../rholang/chromadb.md) and [`10-system-channels.md`](../../rholang/10-system-channels.md) | The search backend, the processes | The mirror, `embed` and `ann`, the example of an advisory query, and how to run a node with the mirror. |

Six new diagrams show the selection (28), list fires and LIST-CASCADE (29), and the mirror (30).
They also show recorded embeddings (31), the advisory query (32), and the number model (33).
Each diagram restates the code that its header names, and the image text gives the whole figure.
The node services outside consensus get the color alias `$rrs_service`, so that no two concepts share a color.

The examples of chapter 21 and of `chromadb.md` are rows of the syntax corpus, as the documentation rows of P4.
The model check of the corpus test now also visits the cases of a `match`.
So the query in a case of the `ann` example has a model.

The lint reports no violation over the campaign documents and chapter 21, and the render check reproduces each SVG byte for byte.
The corpus test passes its four tests with 44 rows, and the first 40 rows keep their bytes.
The three examples of chapter 10 hold no Reified syntax, so they are no corpus rows.
Each of them parses with no error node in the tree-sitter grammar of the parser branch.
The footprint policy `p6` approves the two edits outside the campaign directory as replaced blocks.
They are the new section of `chromadb.md`, and the section and the three summary rows of chapter 10.

### 25.1 Running the step-8e checks

To run the checks of step 8e, do these steps from the repository root:

1. Run `python3 scripts/verify-reified/doc_lint.py`, which must report no violation.
2. Run `bash docs/rspace/reified-rspaces/diagrams/render.sh --check`.
3. Run `cargo test -p rholang --test reified_syntax_corpus`.

## 26. Phase P6, step 8f: the full gate set of the phase

Step 8f runs the one full gate set of phase P6 (decision 48, design v3 section 8, item 8).
The gate set takes the legs G1 to G17 of the full gate set of P5 and adds the legs of P6.
The legs of P6 are the five mutant harnesses, the Z3 and Sage legs, the live leg, and the release builds of `node`.
The gate ran on commit `fd0341afa` with the local parser patch of decision 4.
The step also found that P6 had not built the tests that its tracker leaves name, and it adds them (section [26.4](#264-the-tests-that-the-p6-leaves-name)).

### 26.1 The legs

*Table 138. The legs of the full gate set of P6.*

| Leg | Check | Result |
|---|---|---|
| Format and lint | `cargo fmt --all -- --check`. `cargo clippy` with `-D warnings` of `rspace_plus_plus`, `rholang` and `models` (library and tests), of `rholang` with the feature `chromadb` (the live suite included), and of `node` with `rholang/chromadb`. | pass |
| G1 | `cargo check --workspace --all-targets`, and `cargo check -p node --all-targets --features rholang/chromadb` | 0 warnings |
| G2 to G6 | The `rholang` library and the 42 suites `rholang/tests/reified_*.rs`. They hold the parity suite and the ordinary regression suites. | 3,215 passed, 0 failed, 3 ignored |
| G2 to G6 | Every `rspace_plus_plus` test. They hold `legacy_golden_corpus` and the HEAD peek, join and replay suites. | 853 passed, 0 failed, 7 ignored |
| G2 to G6 | The `models` suites `reified_encoding` and `space_factory_urn` | 17 passed, 0 failed |
| G7 | I-14: the two empty-state-hash tests of `casper` | 2 passed |
| G8 | `scripts/check-reified-rspaces-proofs.sh` | `PASS=117 FAIL=0 SKIP=0`, 275 closed headlines, 396 negative checks |
| G9 | `scripts/check-reified-rspaces-tla-invariants.sh` with 4 TLC workers | `PASS=432 FAIL=0 SKIP=0`. `MC_VectorDb_Plain` explores 1,677,464 states and `MC_ChromaMirror` 1,722,212. |
| G10 to G15 | The 30 checkers of the phase. `doc_lint.py` includes the render check and the Rust citations. | 30 of 30 pass before and after the mutant harnesses. |
| G16 | The protected paths against the base `4d67b5ccc` | Only the accessor of decision 47 differs. No file is untracked under the protected paths, and Reified code holds no `0xF3`. |
| G17 | The release tests of each crate, as `scripts/run_rust_tests.sh` runs them | Table 139 |
| Release builds | `cargo build --release -p node`, without and with `rholang/chromadb` | Both succeed, in 127 s and 263 s. |
| Z3 | The three scripts of `formal/z3/reified_rspaces` | 12, 10 and 17 checks pass. |
| Sage and receipt | `similarity_metrics.sage` and `numeric_reference_receipt.py` | 182 of 182 cases agree, and 200 random cases satisfy the metric laws. |
| Mutants | The five Rust mutant harnesses of P6 | 68 of 69 mutants fail tests, and every file is restored. One stale control is fixed (Table 140) |
| Live leg | `scripts/verify-reified/chroma-live.sh` with the pinned server | 3 passed |

The 3 ignored `rholang` tests and the 7 ignored `rspace_plus_plus` tests are tests of the base that carry `#[ignore]`.
G17 and the release builds ran in an export of the tree under `target/`, with their own target directory.
A sha256 manifest showed that each of the 4,995 tracked files of the export equals its file in the worktree.
The mutant harnesses change sources in place, so the export kept them away from the release builds.
Only a release build finds the layout-depth error of P5 W5, because `cargo check` computes no layout of an async state machine.

### 26.2 The release regression

*Table 139. The release tests of each crate (G17).*

| Crate | Passed | Failed | Ignored | Seconds |
|---|---|---|---|---|
| `rspace++` | 853 | 0 | 7 | 140 |
| `rholang` | 4,098 | 0 | 6 | 1,066 |
| `casper` | 1,505 | 3 | 14 | 1,339 |
| `models` | 466 | 0 | 0 | 51 |
| `crypto` | 121 | 0 | 0 | 19 |
| `shared` | 142 | 0 | 0 | 20 |
| `graphz` | 48 | 0 | 0 | 5 |
| `block-storage` | 165 | 0 | 0 | 20 |
| `comm` | 401 | 0 | 0 | 61 |
| `node` | 260 | 0 | 0 | 246 |
| Total | 8,059 | 3 | 27 | |

The three failures of `casper` are the failures of the base `4d67b5ccc`, which holds no Reified code.
They have the tests, the panic sites and the values of the run of the base in P5 W5 (`target/verification/reified-rspaces/p5/w5-dry/base-casper3.log`):

- `offered_gateway_call_draws_funded_private_purses_across_validators` fails at `casper/tests/api/offered_gateway_slot_api_test.rs:148` with `NoNewDeploys`.
- `replay_should_match_in_case_of_user_execution_error` fails at `casper/tests/util/rholang/interpreter_util_test.rs:2014`, with 236,560 of 300,000 phlo.
- `compute_state_should_capture_rholang_parsing_errors_and_charge_for_parsing` fails at `casper/tests/util/rholang/runtime_manager_test.rs:780`.

They belong to the cost-accounting work, and the campaign does not change them ([decision 70](decision-register.md#decision-70)).
The 27 ignored tests are the tests of the base that carry `#[ignore]` ([decision 13](decision-register.md#decision-13)).

### 26.3 The mutant harnesses

*Table 140. The run of the five mutant harnesses of P6 in step 8f.*

| Harness | Mutants | Fail tests | Stale | Seconds |
|---|---|---|---|---|
| `tensor-mutants.py` | 6 | 6 | 0 | 472 |
| `vectordb-mutants.py` | 9 | 9 | 0 | 1,012 |
| `vector-ops-mutants.py` | 8 | 7 | 1 | 485 |
| `vectordb-services-mutants.py` | 12 | 12 | 0 | 1,724 |
| `mirror-mutants.py` | 34 | 34 | 0 | 3,118 |

The control `process-unmetered` of `vector-ops-mutants.py` was stale.
Its text occurs twice since step 7a, which opens the checks of an `ann` request with the same metered line.
The harness refuses a stale control, so this control has been unverified since step 7a.
Its anchor now holds the lines above the meter of `vector`, so it changes the same line as before.
The fixed harness ran on the tree of the step: 8 of 8 mutants fail tests, and `process-unmetered` fails `space_system_ops_vector_ops_reserve_on_the_deploy_budget`.
A check of every control of the five harnesses against the sources finds no other stale control.

Each harness applies one mutant at a time, runs its tests, and restores the sources.
After each harness, the gate required `restored=True` and an unchanged worktree.
The `rholang` leg of Table 138 is the baseline of the harnesses, because it holds every test that a harness selects.

### 26.4 The tests that the P6 leaves name

The P6 row of the phase plan names the tests `space_native_vectors`, `space_similarity_topk`, `rspace_list_random_state`, `matrix_equals_fallback_bitwise` and `vector_ops_`.
Before step 8f, only `vector_ops_` existed.
The leaves of P6 also name `space_vector_discipline`, `normalizer_native_vector`, `reducer_query_costs` and `space_hash_collision_tie`.
P4 and P5 built the named tests of their rows, so step 8f audited each P6 leaf against the tests of P6.

Table 141 gives the result.
A test of another name covers a requirement, a recorded decision supersedes it, or a new test of this step covers it.
The freeze of [decision 35](decision-register.md#decision-35) binds each criterion to its evidence and amends the names that the leaves use.
Changed by [decision 137](decision-register.md#decision-137): no freeze takes place, and the closure of each leaf reads the leaf with the evidence of Table 141.

*Table 141. The evidence of each P6 leaf. "New" marks a test of step 8f.*

| Leaf | The leaf names | Evidence |
|---|---|---|
| `rrs-spaces-port-vectordb` | `space_similarity_topk`, `matrix_equals_fallback_bitwise`, the VectorDB and similarity suites | New: `space_similarity_topk_reference_cases_through_the_space`. The suite `reified_vectordb`, the tests of `tensor/`, and `prop_topk_is_deterministic`. P6 builds no derived matrix. The design that decision 52 approves states that the claim of `matrix_equals_fallback_bitwise` holds by construction, because an exact kernel does not depend on the order of its terms: `prop_exact_kernels_are_permutation_invariant` and `prop_dyadic_and_rational_kernels_agree`. |
| `rrs-spaces-port-core-vector-discipline` | Native values, top-k ties, peek, rebuild and restart | New: `space_vector_discipline_restart_keeps_values_ties_and_order`. |
| `rrs-spaces-determinism-native-vectors` | Parse, store, query and protobuf round trip of valid and invalid vectors | New: `space_native_vectors_every_kind_enters_exactly`. The invalid vectors: `space_vectordb_errors_have_their_codes`. |
| `rrs-spaces-determinism-similarity-topk` | Results against the reference math, stable in every process | New: `space_similarity_topk_reference_cases_through_the_space`. Also `tensor_numeric_reference_vectors_agree`. |
| `rrs-spaces-determinism-collision-ties` | A forced hash collision, orders, duplicates, restart and replay | New: `space_hash_collision_tie_duplicates_are_interchangeable` and `space_hash_collision_tie_forced_equal_source_hashes_select_one_value`. Also `canonical_data_order_is_the_canonical_candidate_order`. |
| `rrs-rspace-interface-list-random-state` | Zero, one and two members, and replay | New: `rspace_list_random_state_zero_one_and_two_members`. |
| `rrs-normalizers-native-vector` | `normalizer_native_vector` | New: the three tests `normalizer_native_vector_*`. |
| `rrs-reducer-query-costs` | Boundary and overflow tests of the charges | Retired by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work, so `tensor/costs.rs` and the tests of this leaf are gone. |
| `rrs-vdb-exact-numeric-core` | `prop_squared_form_matches_reference`, `prop_tl_permutation_invariant` | The properties of Table 97, the NaN tests, and the mutant `dot-f64-accumulation` (Table 124). |
| `rrs-tl-correct-rounding` | `tensor/cr.rs` and the suite `tl_cr_` | P6 needs only the square root: `sqrt_to_f64`, S28 and the 15 square-root cases. The other functions follow tensor logic to P12 (decision 65). |
| `rrs-system-processes-vector-ops` | `vector_ops_` and N8 | The 14 tests `vector_ops_*` and the reference vectors. |
| `rrs-fv-similarity`, `rrs-fv-cross-sage-numeric` | `Similarity.v`, Z3, Sage and a script `check.sh` | Tables 95 and 97 and section 14.4. The Sage leg runs `similarity_metrics.sage` directly (section [14.7](#147-running-the-step-2-checks)). |
| `rrs-tests-verification-n8` | The suite `rrs_n8`: permutation invariance, matrix and fallback, NaN ingress | `prop_exact_kernels_are_permutation_invariant`, `prop_dyadic_and_rational_kernels_agree` and the NaN tests. |
| `rrs-chroma-mirror` | Six tests `mirror_*` | The six tests exist with these names. |
| `rrs-chroma-recorded-embeddings`, `rrs-chroma-advisory-queries` | `recorded_embedding_*`, `ann_*` and `native_execution_forbids_embed_and_ann` | `vectordb_embed_replay_equal`, `vectordb_embed_out_of_phlo_rejects_output`, `vectordb_ann_replay_equal` and `vectordb_ann_ids_feed_the_exact_query`. Decision 68 replaces the ban in native execution. |
| `rrs-chroma-live-tests`, `rrs-doc-vectordb-tensor-chroma` | The live leg and the documents | Sections 20.7 and 25. |

*Table 142. The tests of step 8f.*

| Test | File | What it checks |
|---|---|---|
| `space_native_vectors_every_kind_enters_exactly` | `reified_vectordb.rs` | Five kinds of the values 3 and 4 tie with bitwise equal scores in the canonical order. Each payload keeps the kind and the order of its elements, `-0` scores as `+0`, a string is no vector, and each record round-trips through its prost bytes. |
| `space_similarity_topk_reference_cases_through_the_space` | `reified_vectordb.rs` | The 143 metric cases of the reference vectors through a space: 136 delivered scores bit for bit, 5 undefined scores, `ZeroQueryVector`, `ValueOutOfRange`, 118 bounds in range (43 select, 75 do not), and 24 bounds out of range with `InvalidParam`. |
| `space_vector_discipline_restart_keeps_values_ties_and_order` | `reified_vectordb.rs` | After a peek, two rigs select from their hot stores in two orders of the sends, and a third rig selects after a checkpoint and a reset. All three select the same records, ties included, and reach the same root. The history keeps each value and embedding. |
| `space_hash_collision_tie_duplicates_are_interchangeable` | `reified_vectordb.rs` | Two byte-identical sends and a tied record, in three orders. Play picks among the tied records at random (rule CR-1 of [decision 102](decision-register.md#decision-102)). A selected value gives one fire, one COMM and one root, in every order of the sends and in both views, and over the runs the take selects each tied value. |
| `space_hash_collision_tie_forced_equal_source_hashes_select_one_value` | `reified_vectordb.rs` | Records with one forced source hash: every order of the view selects one value through the canonical order and the ranks. |
| `rspace_list_random_state_zero_one_and_two_members` | `reified_vectordb.rs` | No member parks with no datum. One member keeps its random state. Two members merge in delivery order, also when a send completes a parked list. |
| `normalizer_native_vector_keeps_the_kind_and_order_of_each_element`, `normalizer_native_vector_in_params_and_queries_keeps_its_elements`, `normalizer_native_vector_parses_no_string_and_rejects_malformed_floats` | `reified_syntax_normalize.rs` | A source vector of eight numeric literals keeps the arm and the order of each element in a send, in the param `embedding` and in a query. A string stays a string, and `f128`, `f256` and an `f32` out of range fail in the normalizer. |

Until [decision 89](decision-register.md#decision-89) removed host work, the duplicates test compared the host work of the history views only.
The history keeps the records of a channel in the order of their bytes (`rspace++/src/rspace/serializers/serializers.rs:18-26`).
So every order of the sends gives one view of the history.

On the hot store, the sort of DR-75 reserved each comparison that it made.
So the work of a query could depend on the order of the view.
Play and replay of one state saw one view, so their work was equal.
So the equal costs that the leaf asks for hold on the history, and [decision 40](decision-register.md#decision-40) settles the charge on the hot store.

*Table 143. The negative controls of the tests of step 8f.*

| Control | What it changes | Tests that fail |
|---|---|---|
| `list-single-derived` | A list of one member delivers a random state derived from its own. | `rspace_list_random_state_zero_one_and_two_members` |
| `list-merge-reversed` | A longer list merges the random states of its members in reverse delivery order. | `rspace_list_random_state_zero_one_and_two_members` |
| `cosine-threshold-strict` | A non-negative cosine passes a non-negative threshold only when it is greater. | `space_similarity_topk_reference_cases_through_the_space`, `space_vectordb_capacity_bounds_records_not_waiters` |
| `fixed-point-scale-off-by-one` | A fixed-point number divides by one more power of ten than its scale. | `space_native_vectors_every_kind_enters_exactly`, `space_vectordb_fixed_point_and_rational_thresholds` |
| `canonical-order-is-the-view-order` | The canonical order of DR-75 is the order of the view. | `space_hash_collision_tie_duplicates_are_interchangeable`, `space_hash_collision_tie_forced_equal_source_hashes_select_one_value`, `space_native_vectors_every_kind_enters_exactly`, `space_vector_discipline_restart_keeps_values_ties_and_order`, `space_vectordb_list_peek_restores_carry_at_the_cap`, `space_vectordb_lists_without_a_vector_keep_the_canonical_order` (the test was `space_vectordb_reads_without_a_vector_follow_the_canonical_order` before [decision 102](decision-register.md#decision-102)) |

The five controls are mutants of `scripts/verify-reified/vectordb-mutants.py`, which now holds 14 mutants.
On the tree of the step, 14 of 14 mutants fail tests, and the harness restores the files.
A merge of one random state panics in `Blake2b512Random::merge`.
So the control of one member derives a random state, and the test finds it by its value.

The first versions of the restart test and of the duplicates test selected only after a checkpoint.
The history sorts the records of a channel by their bytes, so the control `canonical-order-is-the-view-order` did not fail them.
Each test now also selects from a hot store, in two orders of the sends, and the control fails both.

The step also corrects two doc comments of `rholang/src/rust/interpreter/spaces/factory/constructor.rs`.
`FactoryConstructor::validate` now names the gates 1 to 9, and the paragraph of gate 8 moves from `check_mirror` to `canonical_params`.
The change touches no code, and the citations of `check_mirror` move by three lines.

*Table 144. The legs on the tree of the step.*

| Leg | Result |
|---|---|
| `cargo fmt --all -- --check`, and the clippy commands of Table 138 without `node` | pass |
| `cargo check --workspace --all-targets` | 0 warnings |
| The `rholang` library and the 42 suites `rholang/tests/reified_*.rs` | 3,229 passed, 0 failed, 3 ignored |
| I-14 | 2 passed |
| `scripts/check-reified-rspaces-proofs.sh` | `PASS=117 FAIL=0 SKIP=0` |
| `vectordb-mutants.py` and the fixed `vector-ops-mutants.py` | 14 of 14 and 8 of 8 |
| The 30 checkers and G16 | 30 of 30 pass, and G16 holds |

The formal gate and the two harnesses ran in a copy of the tree under `target/`.
The harnesses of Table 140 changed the worktree at that time.
A sha256 manifest showed that the copy equals the worktree file for file.

### 26.5 Acceptance categories in P6

Table 145 gives the evidence of each [acceptance category](glossary.md#acceptance-category) in P6 and its local gate, as Table 24 does for P4.
The pgmcp runs of the P6 leaves take place in the freeze of [decision 35](decision-register.md#decision-35), so the table names only the local gates.
Changed by [decision 137](decision-register.md#decision-137): pgmcp runs no leaf, and the final gate set runs these local gates on a development host.

*Table 145. The six acceptance categories in P6.*

| Category | Evidence in P6 | Local gate |
|---|---|---|
| Formally modeled | `check-model-map.py --map formal/reified-rspaces-model-map-p6.json` checks the 68 items of the P6 model map and its 40 headlines. S1 to S20 are in `Similarity.v`, S21 to S25 in `VectorDbDiscipline.v`, S26 in `EventCorrelation.v`, and S27 and S28 in `VectorOps.v`. W1 to W4 are in `VectorDb.tla`, and W5 to W12 in `ChromaMirror.tla`. | `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p6.json` |
| Formal verification passes | The proofs gate closes 275 headlines, the P6 headlines included, and runs 396 negative checks. TLC explores the 4 safe P6 configurations completely, and each of the 14 P6 Unsafe configurations refutes exactly its invariant, with a clean complement. The Z3 scripts pass 39 checks, and the Sage leg and the receipt agree on 182 cases. | `scripts/check-reified-rspaces-proofs.sh`, `scripts/check-reified-rspaces-tla-invariants.sh`, and the steps of section [14.7](#147-running-the-step-2-checks) |
| Every invariant extracted as a property-based test | The phase P6 of the [invariant map](glossary.md#invariant-map) names a property for each of the 40 ids: 35 properties in 7 files, and 24 witness tests. | `python3 scripts/verify-reified/check-invariant-map.py --phase P6` |
| Implementation complete | `check-complete.py --phase p6` finds every entry point of P6 and no forbidden token, and the production scan finds no consensus token. `check-footprint.py --policy p6` approves every edit outside the campaign files, and `check-consensus-checklist.py --milestone p6` confirms the 22 items. | The checkers of section [10.4](#104-python-checkers) |
| Thoroughly tested | The P6 suites and unit tests in the `rholang` leg of Table 138, the tests of Table 142 and their controls in Table 143, the 69 mutants of Table 140, the live leg, and the release regression of Table 139. | The legs of Table 138 |
| Documented per the pgmcp guidelines | `doc_lint.py` passes every rule on every campaign document and on chapter 21, and `render.sh --check` reproduces each SVG byte for byte. Sections 14 to 26 record the evidence of P6. | `python3 scripts/verify-reified/doc_lint.py` |

### 26.6 Running the step-8f checks

To run the full gate set of P6, do these steps from the repository root, after the preparation of section [10.1](#101-preparation):

1. Run `cargo fmt --all -- --check` and the three `cargo clippy` commands of Table 138.
2. Run `cargo check --workspace --all-targets`, which must report no warning.
3. Run `cargo test -p rspace_plus_plus`, and the two `models` suites of Table 138.
4. Run `cargo test -p rholang --lib` with `--test` for each file `rholang/tests/reified_*.rs`.
5. Run the I-14 tests: `cargo test -p casper --test mod -- util::rholang::runtime_spec`.
6. Run `scripts/check-reified-rspaces-proofs.sh` and `scripts/check-reified-rspaces-tla-invariants.sh`.
7. Run the Z3, Sage and receipt steps of section [14.7](#147-running-the-step-2-checks).
8. Run the five mutant harnesses of Table 140 one after the other, and build nothing else meanwhile.
9. Run `bash scripts/verify-reified/chroma-live.sh`.
10. Run the checkers of section [10.4](#104-python-checkers) for the milestone, policy and phase `p6`, and `doc_lint.py`.
11. In a copy of the tree with its own target directory, run `scripts/run_rust_tests.sh`.
12. In the same copy, run `cargo build --release -p node`, also with `--features rholang/chromadb`.

## 27. Phase P7, step 1: `temp` spaces, the volatile sweep and dangling ids

Step 1 implements the parts W1 and W2 of the P7 design v3, which [decision 73](decision-register.md#decision-73) approved.
A space with the qualifier `temp` lives for one deploy, and the [sweep](glossary.md#sweep) at the end of each root evaluation removes its state.
An id of a space that an ended deploy created fails with `DanglingHandle` or `DanglingName`, and the error names the space id.
The qualifier `seq` keeps `QualifierUnavailable` until step 2 adds the Seq rules.

### 27.1 The qualifier gates

Gate 3 of the factory constructor accepts `default` and `temp` on every family with a schema (QT-1).
It refused `seq` with `QualifierUnavailable` until step 2, which section [28](#28-phase-p7-step-2-the-seq-rules) describes.
Gate 9 does not change: `mirror` needs `default`, so `temp` with `mirror` fails with `InvalidParam`.
A `temp` space is ephemeral, so each id of the space uses a lowercase KIND (QT-2).
Its operations emit the events and the observer calls of a durable space, so they pay phlo (QT-3).
The sweep makes no observer call and charges nothing.

### 27.2 The volatile registry and the sweep

`ReifiedRuntime` holds one `VolatileRegistry` (`rholang/src/rust/interpreter/spaces/ephemeral.rs`), which is node memory and not consensus state (VR-1).
The registry holds the ephemeral spaces that the current root evaluation created and the volatile channels that its transactions locked.
`SpaceEnv::begin` records each lock key with an ephemeral KIND before the transaction opens (VR-2).
The factory job records a new `temp` space after its commit and before its reply, so each holder of the handle comes after the record.

`ReducerCore::begin_root_evaluation` starts a root evaluation only when no dispatch scope of an evaluation runs (VR-3, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:200-206`).
A root call clears the registry and the parent tracker.
A nested call clears nothing and sweeps nothing.
`inj_with_observation` calls `end_root_evaluation_observed` after the drain of the evaluation, on the `Ok` and the `Err` path (VR-4, VR-8).
`inj` runs through `inj_with_observation`, so both root entries sweep (`rholang/src/rust/interpreter/reduce.rs:909-911, 921-1000`).

Changed by [decision 90](decision-register.md#decision-90): `begin_root_evaluation` reads the dispatch scope of the base, which `inj_with_observation` opens after the call.
Before, it read the reduction context of the deterministic scheduler, and the three root entries called `end_root_evaluation`.
The commit `75de2dc39` of the base removed the third root entry, `inj_with_host_work`, with the host-work meter ([decision 89](decision-register.md#decision-89)).
Changed by [decision 98](decision-register.md#decision-98): the runtime holds no mirror journal, so a root call clears none (`begin_evaluation_scope`, `rholang/src/rust/interpreter/reified/runtime.rs:94-107`).

`ReifiedRuntime::sweep_volatile` returns at once when the registry holds no channel, so ordinary execution does not change (VR-5).
Otherwise it calls `SpaceTxnHost::sweep_volatile` on the locked channels (VR-6).
The code is at `rholang/src/rust/interpreter/reified/runtime.rs:163-177`.

Changed by [decision 90](decision-register.md#decision-90): the sweep takes no boundary guard, because the scheduler and its reduction coordinator are gone (DR-132).
The drain of `inj_with_observation` gives the same exclusion.
A sweep failure becomes `BugFoundError` with the failure class `Platform` (VR-8).
Volatile ids are unique to one deploy (I-19), so the pre-state and the post-state of a deploy hold none (VR-10).
A swept key becomes a delete of an absent key, which leaves the root unchanged (headline H15).

Reporting replay evaluates each deploy through `inj_with_observation` (`rholang/src/rust/interpreter/interpreter.rs:201`).
Casper reports a genesis block on the reporting runtime, and it reports each user run of an offered block through native replay (`casper/src/rust/reporting_casper.rs:184-232`, `400-542`).
The test `reified_sweep_runs_at_each_entry_point_native` (`rholang/tests/reified_temp_seq.rs:393`) checks that native play, native replay and the exploratory dry run sweep a `temp` space.

### 27.3 Dangling ids

The live check runs before any job at each entry point of Table 146 (DG-1).
It costs nothing beyond the evaluation that reaches it (DG-4).
An id of a durable space keeps the config read of each operation (DG-2).
That read fails with `DanglingHandle` or `DanglingName`, by the routed kind.

*Table 146. The entry points of the live check (design v3 DG-1).*

| Entry point | Error |
|---|---|
| A send to the handle `h(sid)` | `DanglingHandle` |
| A send or a receive on a name `n(sid…)`, and each bind of a join | `DanglingName` |
| A send or a receive on another ephemeral id | `DanglingHandle` |
| `use h { P }` and `new x : h in P` | `DanglingHandle` |
| `getSpaceAgent!?(h)` | The typed reply `DanglingHandle` with the detail `spaceId` |
| A parked continuation that fires into a dead space later | As above, at its operations |

The error variants carry the space id (DG-3): `DanglingHandle { space: SpaceId }` and `DanglingName { space: SpaceId }`.
The message names the id in lowercase hexadecimal, for example `reified:DanglingHandle: the space 5a…5a of this handle does not exist`.

### 27.4 Formal models

*Table 147. The theorems of step 1.*

| Id | Theorem | Statement | Property test |
|---|---|---|---|
| P7-1 | `sweep_complete` (`VolatileSweep.v:1714`) | The lock keys of each transaction of a root evaluation hold the channels that it stages. Then the book holds each staged volatile channel, and the sweep of the book leaves no record, join entry or waiting continuation on them. | `prop_sweep_complete` |
| P7-2 | `dead_ephemeral_dangling` (`VolatileSweep.v:1759`) | The spaces of two deploys are disjoint (I-19). So a space of another deploy is never live, and the live check passes exactly the spaces that the evaluation created. | `prop_dead_ephemeral_dangling` |
| Q50 | `qualifier_matrix` (`SpaceFactory.v:438`) | Gate 3 accepts `default` and `temp`, and it refuses `seq` until step 2. HashSet takes only `seq`. | `reducer_qualifier_matrix` |

The lemma `book_holds_staged` (`VolatileSweep.v:1700`) carries the coverage premise of readiness review S2 to the book.
The two new theorems close under the global context, and `rocqchk` reports no axiom.

### 27.5 Tests

*Table 148. The tests of step 1.*

| Test | Location | What it checks |
|---|---|---|
| `space_temp_replay_equal_{hashmap,pathmap,array,vector}` | `rholang/tests/reified_temp_seq.rs` | Each of the 24 families plays its program with `temp` and delivers each part. No volatile channel remains, and native replay reproduces the play. |
| `space_temp_swept_at_deploy_end` | The same | With `default`, the program of each family leaves durable space channels before the checkpoint. With `temp`, it leaves no space channel. |
| `space_temp_join_swept` | The same | The sweep removes a parked join of a `temp` space and its join entries. |
| `space_temp_failed_deploy_reverts` | The same | A `temp` deploy that fails with `CellOccupied` is swept on the `Err` path, and native replay reproduces the failure. |
| `space_temp_many_volatile_keys_export` | The same | A deploy with forty volatile collections certifies, and the native export meters the swept keys (VR-10). |
| `reified_ephemeral_dangling_next_deploy` | The same | A handle and a name of an ended `temp` space fail at each entry point of DG-1 in a later deploy. Each error names the space id. |
| `reified_ephemeral_dangling_charge_is_fixed` | The same | The failing deploy costs the same phlo, whatever the dead space held (DG-4). |
| `reified_ephemeral_cost_charged` | The same | On each racing runtime, a `temp` program and the same program with `default` each certify, pay phlo and deliver an allowed label set. In each play, the log has as many COMM events as the journal has COMM records. So `temp` operations emit and pay as durable operations do (QT-3, [decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111)). |
| `reified_sweep_runs_at_each_entry_point_native` | The same | Native play, native replay and the exploratory dry run sweep. |
| `reducer_qualifier_matrix` | The same | The factories accept `default` and `temp` on each family with a schema. They refuse `seq`, and `temp` with `mirror`. |
| `reified_handle_qualifier_method_temp_seq` | The same | The handle method `qualifier` of a `temp` space replies `"temp"`. Step 2 extends the test to `seq` and renames it from `reified_handle_qualifier_method_temp`. |
| `reified_fips_example_temp_pathmap` | The same | The example code of the FIPS with a `temp` PathMap space runs and certifies. The agents equal the FIPS aliases, and the handles name the same spaces inside and outside the `new` block. |
| `prop_sweep_complete` | The same | P7-1: generated `temp` programs of each family with extra records and waiters leave no volatile channel, and native replay reproduces them. |
| `reified_volatile_sweep_skips_ordinary_channels` | `rholang/tests/reified_volatile_sweep.rs` | Checklist item 20: a deploy with a `temp` space reaches the root of the same deploy without the space. The `default` control reaches another root. |
| `reified_sweep_runs_at_each_entry_point_of_the_reducer` | `rholang/src/rust/interpreter/reified/reducer_hooks.rs` | `inj` and `inj_with_observation` sweep on the `Ok` and the `Err` path. |
| `reified_sweep_root_predicate_excludes_nested_calls` | The same | A call inside a reduction is not a root, so it neither clears nor sweeps (VR-3). |
| `prop_dead_ephemeral_dangling` | `rholang/src/rust/interpreter/reified/runtime.rs` | P7-2: a space that this evaluation did not create fails with its space id, and a created space passes. |
| `mirror_temp_never_mirrored` | `rholang/tests/reified_vectordb_chroma.rs` | The obligation of P6: `temp` with `mirror` fails with `InvalidParam`. |

Changed by [decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111): racing evaluation varies the event counts of two plays, so each play of `reified_ephemeral_cost_charged` certifies on its own.
Before, a `temp` program emitted as many produce, consume and COMM events as the same program with `default`.

Seven earlier suites changed with the rules.
The P4, P5 and P6 tests of a dangling id now expect the space id in the error and in the reply of `getSpaceAgent` (DG-3).
The qualifier tests of P5 expect `QualifierUnavailable` only for `seq`.
The generator of the family programs moved from `reified_native_spaces.rs` to `rholang/tests/support/family_programs.rs`, with a qualifier argument.

### 27.6 Negative controls

*Table 149. The negative controls of step 1.*

| Control | Kind | What it changes | Must fail in |
|---|---|---|---|
| `vs-book-forgets-locks` | Rocq mutant | The book records no lock key. | `book_holds_staged` |
| `vs-covers-vacuous` | Rocq mutant | The lock keys need not hold the staged channels. | `book_holds_staged` |
| `vs-live-check-ignores-book` | Rocq mutant | The live check passes every space. | `dead_ephemeral_dangling` |
| `sf-temp-unavailable` | Rocq mutant | Gate 3 refuses `temp`, as in P4. | `qualifier_matrix` |
| `sf-seq-available-early` | Rocq mutant | Gate 3 accepts `seq` before its rules exist. | `qualifier_matrix` |

The `default` controls of `space_temp_swept_at_deploy_end` and `reified_volatile_sweep_skips_ordinary_channels` show that their residue checks and root checks can fail.
The Rust mutant harness of design v3, section 11 (`scripts/verify-reified/p7-mutants.py`), comes with the full gate set of step 6.

### 27.7 Measurements and test corrections

`prop_sweep_complete` first failed for PathMap programs with extra records and waiters.
Native replay rejected these deploys on the host-work budget, but play accepted them.
A probe measured the host work of play and of certification for the same programs with `temp` and with `default`.
Table 150 gives the `VerificationBytes` usage for `pathmap:set` with two records and one waiter.

*Table 150. The `VerificationBytes` usage of one PathMap program. The v6 limit is $`2^{28} = 268{,}435{,}456`$.*

| Qualifier | Play | Certification |
|---|---|---|
| `temp` | 165,848,860 | 281,191,770 |
| `default` | 166,267,181 | 284,583,181 |

The rejection does not come from the sweep, because the program with `default` exceeds the limit too.
Certification also pays the journal check, the trace binding and the export from the same budget ([decision 47](decision-register.md#decision-47)).
So the property runs with $`2^{40}`$ units in each dimension, and the other tests of the suite keep the v6 limits.

`space_temp_swept_at_deploy_end` first read the space channels after the checkpoint of the play, which empties the hot store.
The play record now keeps the residues of the hot store before the checkpoint (`Played::residue` and `Played::durable`).
The completeness policy of P4 now finds the call `self.reified.begin_evaluation_scope()` in `reified/reducer_hooks.rs`, because step 1 moved it into `begin_root_evaluation`.

### 27.8 Results

*Table 151. The results of step 1.*

| Check | Result |
|---|---|
| `cargo test -p rholang --lib` | 2,479 passed, 0 failed, 3 ignored (tests of the base that carry `#[ignore]`) |
| The 44 integration targets `rholang/tests/reified_*.rs` | 773 passed, 0 failed. A second run of `reified_temp_seq` with the FIPS example passed 16 of 16. |
| `bash scripts/check-reified-rspaces-proofs.sh` | `PASS=117 FAIL=0 SKIP=0`, with 277 closed headlines and 401 negative checks |
| The 34 checker runs of the P6 close-out, with the P7 milestone added | Each run exits with status 0 |
| `cargo test -p casper --test mod -- empty_state_hash` (I-14) | 2 passed, 0 failed |
| `check-footprint.py --policy p7` | 0 violations in 5,000 files |

### 27.9 Running the step-1 checks

To run the checks of step 1, do these steps from the repository root:

1. Run `bash scripts/check-reified-rspaces-proofs.sh`, which must report `FAIL=0`.
2. Run `cargo test -p rholang --lib`.
3. Run `cargo test -p rholang --test reified_temp_seq --test reified_volatile_sweep`.
4. Run `cargo test -p casper --test mod -- empty_state_hash`.
5. Run `python3 scripts/verify-reified/check-footprint.py --policy p7`.
6. Run `python3 scripts/verify-reified/check-complete.py --phase p7`.
7. Run `python3 scripts/verify-reified/check-consensus-checklist.py --milestone p7`.
8. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P7`.
9. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p7.json`.

## 28. Phase P7, step 2: the Seq rules

Step 2 implements the part W3 of the P7 design v3, with the per-channel claims of [decision 73](decision-register.md#decision-73).
A seq space is a temp space whose names are never sent and whose channels are used by one sequential process each.
Legacy execution refuses the qualifier `seq`, because the rules need the job order of native execution.

### 28.1 The qualifier gate

`FactoryConstructor::validate_in` runs the gates of a factory call in an execution model (`rholang/src/rust/interpreter/spaces/factory/constructor.rs:74-124`).
Gate 3 accepts every qualifier in native execution and refuses `seq` in legacy execution with `QualifierUnavailable` (QT-5).
The factory process takes the model from the budget of its runtime (`ReifiedRuntime::execution`).
`FactoryConstructor::validate` is the native form, which every new deploy uses ([decision 69](decision-register.md#decision-69)).

Changed by [decision 90](decision-register.md#decision-90) (C6, step D): spaces run only in native execution, so gate 3 reads no execution model.
`FactoryConstructor::validate` runs the gates (`rholang/src/rust/interpreter/spaces/factory/constructor.rs:74-124`), and the commit history holds `validate_in`, `Execution`, `ReifiedRuntime::execution` and `QualifierUnavailable`.
The factory process calls `ReifiedRuntime::ensure_available` before the gates, so a call outside native execution fails with `RuntimeUnavailable` (`rholang/src/rust/interpreter/reified/factory.rs:76-117`).

### 28.2 The send rule

`check_send` scans the data of a send for seq names (`rholang/src/rust/interpreter/reified/seq.rs:94-113`).
`route_send` calls it after the checks of A21 and DG-1, before any mutation, and only while the evaluation holds a seq space (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:570-575`).
The scan walks a work list and destructures every field of every type of the `Par` tree, the cost signatures included.
So a new field of the protobuf schema is a compile error until the scan handles it.

Two sends are exempt (SQ-2).
The forwarder hop of a handle continuation is a send to `HANDLE_OP` whose first data element is a bare handle id.
In a send to the handle of a seq space, the channel argument of the method `produce` may hold names of that space.
A name of another seq space in that argument is still sent, and so is the message of the call.

### 28.3 The claims

`SeqClaims` holds the claims of one program job on one seq space (`rholang/src/rust/interpreter/spaces/ephemeral.rs:211-359`).
The book of the root evaluation stores one claim for each used channel: the participant path of its last use.
A job claims a channel when the channel has no claim or its claim is a prefix of the participant path of the job.
Otherwise the deploy aborts with `SeqConcurrent`, and the error names the space id.

A job claims its own channels when its plan opens, and each staging primitive of `Cx` claims the channels that it uses.
A send claims the data channel of its datum, also when the datum fires a waiter and is never stored.
A receive or a join claims the channels of its own collections.
Such a channel is a data channel of a keyed store, or the prefix channel of a PathMap receive.

The staging primitives claim in this way.
A store claims its data channel, and a park and a fire claim the channels of the waiter group.
A fire or a retirement also claims the data channels of its records.
A PathMap marker on a prefix channel is bookkeeping, so its store and its removal claim nothing.

The job stores its claims in the finish step of its transaction, after the commit succeeded (SQ-4).
A job that fails, and a transaction that the node drops, change no claim.
A re-issue runs with the origin `OpOrigin::Internal`, and a settle job is internal by its variant, so neither claims a channel (A3).
The methods `gensym`, `config` and `qualifier`, and the allocations of `new x : S`, use no channel ([decision 73](decision-register.md#decision-73)).
So the item "the step-2 read as a use" of the test list of design v3, section 10, is checked as a read that is no use.

### 28.4 Formal models

*Table 152. The models of step 2.*

| Id | Model | Statement | Property test |
|---|---|---|---|
| V3 | `seq_name_iff` (`Namespace.v:1150`) | A name is a seq name exactly when its space is a live ephemeral space that is not exempt. A handle and a name of a durable space are never seq names. | `prop_seq_scan_finds_every_seq_name` |
| V4 | `SeqCausalChain` (`SpaceCoordination.tla`) | For each channel of a seq space, each admitted use happened before the next one ([decision 91](decision-register.md#decision-91)). | `prop_seq_claim_causal_chain` |
| V5 | `SeqNotSent` (`SpaceCoordination.tla`) | No delivered message holds a seq name. | `prop_seq_scan_finds_every_seq_name` |
| V6 | `QualifierSupport` (`SpaceCoordination.tla`) | The factory creates a HashSet space only with `seq`, and a seq space only in native execution. Changed by decision 90 (C6, step D): the runtime check refuses every factory call outside native execution before gate 1. | `prop_seq_qualifier_support` |
| V7 | `UseBalance` (`SpaceCoordination.tla`) | The use context of each participant is its lexical context. | `prop_use_context_is_lexical` |
| V8 | `ClaimTracksLastUse` (`SpaceCoordination.tla`) | The claim of a channel is its last admitted use. | `prop_seq_claim_causal_chain` |
| Q50 | `qualifier_matrix` (`SpaceFactory.v:438`) | Restated with the execution model: native execution accepts every supported qualifier, and legacy execution refuses `seq`. Changed by decision 90 (C6, step D): restated without the execution model. Gate 3 accepts exactly the qualifiers that the store takes. | `prop_qualifier_matrix` |

`SpaceCoordination.tla` models participants that split, and one seq space with the channels `x` and `y`.
It also models the check and the commit of each use, sends with the scan, factory calls and use blocks.
Its safe configuration explores 13,527 distinct states to the depth 6 with no violation.
Each of its four Unsafe configurations refutes exactly one invariant, and without that invariant the others hold on the full state space (Table 154).

### 28.5 Tests

*Table 153. The tests of step 2.*

| Test | Location | What it checks |
|---|---|---|
| `reducer_seq_payload` | `rholang/tests/reified_seq.rs` | A seq name in data, in a quoted process, in a bundle, in a list, in a map, in the message of a handle call or as a return name aborts with `SeqSent`. The rejected send produces nothing. A handle may be sent, and a sync `produce` runs. |
| `reducer_seq_atomic_guard` | The same | Concurrent uses of one channel abort with `SeqConcurrent` on a queue, a bag, a PathMap queue and a forged channel of `use S`. A chain of sync uses, parallel uses of two channels, parallel reads and allocations, and a join of two chained channels run. A re-issue at the round cap is no use. |
| `prop_seq_claim_causal_chain` | The same | V4 and V8 through `SeqClaims`, for generated uses, causal histories and failures. |
| `prop_seq_scan_finds_every_seq_name` | The same | V3 and V5 through `check_send`, for generated data trees. |
| `prop_seq_qualifier_support` | The same | V6 through `FactoryConstructor::validate`, for every family and qualifier. Changed by decision 90 (C6, step D): the property draws no execution model. |
| `prop_use_context_is_lexical` | The same | V7 end to end: each forged send lands in the space of its innermost `use` block, in native execution. |
| `reducer_qualifier_matrix` | `rholang/tests/reified_temp_seq.rs` | The factories accept `seq` on every family with a schema. Changed by decision 90 (C6, step D): the legacy refusal of `seq` is retired. |
| `reified_handle_qualifier_method_temp_seq` | The same | The handle method `qualifier` replies `"temp"` and `"seq"`. Step 2 renamed it from `reified_handle_qualifier_method_temp`. |
| `seq_claims_*` (3 tests) | `rholang/src/rust/interpreter/spaces/ephemeral.rs` | The claims open only for program jobs on seq spaces, admit exactly the descendants of the last use, store nothing for a failed job, and claim only user channels of their space. |
| `reified_seq_scan_*` (3 tests) | `rholang/src/rust/interpreter/reified/seq.rs` | The scan finds a seq name at every place, passes other ids, and exempts exactly the two shapes. |

The legacy suites keep their refusal of `seq`, with the new message "the seq qualifier needs native execution".
`mirror_temp_never_mirrored` now expects `InvalidParam` for `seq` with `mirror`, as for `temp` (gate 9).
Changed by [decision 90](decision-register.md#decision-90) (C6, step D): every suite runs native deploys, so no suite refuses `seq`.

### 28.6 Negative controls

*Table 154. The negative controls of step 2.*

| Control | Kind | What it changes | Must fail in |
|---|---|---|---|
| `ns-seq-name-any-durability` | Rocq mutant | A name of a durable space counts as a seq name. | `seq_name_iff` |
| `ns-seq-name-no-exemption` | Rocq mutant | The channel argument of the own `produce` is scanned too. | `seq_name_iff` |
| `sf-temp-unavailable-qt5` | Rocq mutant | Gate 3 still refuses `temp`. Retired by decision 90 (C6, step D). | `qualifier_matrix` |
| `sf-seq-legacy-available` | Rocq mutant | Gate 3 accepts `seq` in legacy execution. Retired by decision 90 (C6, step D). | `qualifier_matrix` |
| `sf-seq-native-unavailable` | Rocq mutant | Gate 3 refuses `seq` in native execution too. Retired by decision 90 (C6, step D). | `qualifier_matrix` |
| `sf-temp-refused-c6` | Rocq mutant | Gate 3 refuses `temp` on a store that takes it. Added by decision 90 (C6, step D). | `qualifier_matrix` |
| `sf-seq-refused-c6` | Rocq mutant | Gate 3 refuses `seq` on a store that takes it. Added by decision 90 (C6, step D). | `qualifier_matrix` |
| `SeqGuardToctouUnsafe.cfg` | TLA+ Unsafe | Two jobs check one claim before either commits. | `SeqExclusive` (7,863 states, complement 15,269) |
| `SeqScanSkippedUnsafe.cfg` | TLA+ Unsafe | `route_send` does not scan. | `SeqNotSent` (20 states, complement 21,457) |
| `QualifierSupportUnsafe.cfg` | TLA+ Unsafe | A factory creates a seq space outside native execution. | `QualifierSupport` (26 states, complement 20,730) |
| `UseBalanceUnsafe.cfg` | TLA+ Unsafe | The use context leaks into the rest of the process. | `UseBalance` (5 states, complement 13,541) |
| A re-issue counted as a use | Rust mutant | The re-issue branch runs with `OpOrigin::Program`. | `reducer_seq_atomic_guard` |
| A scanned forwarder hop | Rust mutant | The forwarder hop is scanned. | `reducer_seq_payload` |

*Changed by [decision 91](decision-register.md#decision-91): the admitted uses of a channel form a causal chain, so `SeqGuardToctouUnsafe.cfg` now refutes `SeqCausalChain` of `SpaceCoordination.tla`. The state counts of its row are those of `SeqExclusive`.*

The two Rocq mutants of step 1 on gate 3 are commented out, because their anchors no longer exist.
The three controls of gate 3 restate them.
Changed by [decision 90](decision-register.md#decision-90) (C6, step D): the three controls of gate 3 are commented out, because gate 3 reads no execution model.
`sf-temp-refused-c6` and `sf-seq-refused-c6` restate them, and `sf-p7-theory-after-params` takes a new anchor.
The two Rust mutants ran by hand.
The mutant harness of design v3, section 11, comes with the full gate set of step 6.

### 28.7 Measurements

*[Decision 89](decision-register.md#decision-89) removed host-work metering. The `VerificationBytes` figures of this section are historical.*

The trace of the round cap stores 65 records on one queue and then fires a persistent receive 65 times.
Table 155 gives its `VerificationBytes` usage in play, which exceeds the v6 limit of $`2^{28} = 268{,}435{,}456`$ with every qualifier.

*Table 155. The `VerificationBytes` usage of the trace of the round cap in play.*

| Qualifier | `VerificationBytes` |
|---|---|
| `seq` | 1,026,708,249 |
| `temp` | 1,024,973,702 |
| `default` | 1,024,976,585 |

The claims of the seq space cost about 0.17 percent of the work of the trace.
The queue work of the 65 records and fires causes the rest.
So the trace ran with a host-work budget of $`2^{40}`$ units in each dimension.
A chain of 65 nested sync calls also overflows the stack of the parser, so the trace makes its calls in a loop contract.

### 28.8 Results

*Table 156. The results of step 2.*

| Check | Result |
|---|---|
| `cargo test -p rholang --lib` | 2,487 passed, 0 failed, 3 ignored (tests of the base that carry `#[ignore]`) |
| The 45 integration targets `rholang/tests/reified_*.rs` | 778 passed, 0 failed. After the last edits, `reified_seq`, `reified_joins` and `reified_pathmap` passed 6, 34 and 39 tests. |
| `bash scripts/check-reified-rspaces-proofs.sh` | `PASS=117 FAIL=0 SKIP=0`, with 278 closed headlines and 404 negative checks |
| The TLA+ legs of `SpaceCoordination.tla` | 1 safe configuration and 4 Unsafe controls with their complements pass |
| The 34 checker runs of step 1 | Each run exits with status 0 |
| `cargo test -p casper --test mod -- empty_state_hash` (I-14) | 2 passed, 0 failed |
| `check-footprint.py --policy p7` | 0 violations in 5,008 files |

### 28.9 Running the step-2 checks

To run the checks of step 2, do these steps from the repository root:

1. Run `bash scripts/check-reified-rspaces-proofs.sh`, which must report `FAIL=0`.
2. Run `bash scripts/check-reified-rspaces-tla-invariants.sh`, or only the legs of `SpaceCoordination.tla`.
3. Run `cargo test -p rholang --lib` and `cargo test -p rholang --test reified_seq --test reified_temp_seq`.
4. Run `cargo test -p casper --test mod -- empty_state_hash`.
5. Run `python3 scripts/verify-reified/check-footprint.py --policy p7`.
6. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P7`.
7. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p7.json`.

## 29. Phase P7, step 3: the HashSet store

Step 3 implements the part W4 of the P7 design v3, with the bag semantics on units of [decision 73](decision-register.md#decision-73).
A HashSet space is the default space restricted to empty messages, and every HashSet space is a seq space ([specification 2.7](specification.md#27-hashset)).

### 29.1 The store and its hooks

`HashSetOuter` takes the key, the data and counter channels and the names of `gensym` from the HashMap store (`rholang/src/rust/interpreter/spaces/outer/hashset.rs:38-78`).
So it keeps the rules HM-1 to HM-4, and it adds two checks before any staging.
`check_payload` accepts exactly the empty payload (HS-2), and `check_patterns` accepts exactly the empty pattern list with no binder and no remainder (HS-3).
*Changed by [decision 89](decision-register.md#decision-89): each check reserved one operation on the meter of the job before it read. The meter is gone.*

The checks are two hooks of `OuterStore` with defaults that accept everything (`rholang/src/rust/interpreter/spaces/generic.rs:742-760`).
The driver calls them after the key check and before the params (`rholang/src/rust/interpreter/spaces/generic.rs:4923-4928`).
The join engine calls them for a send, for a receive and for each bind of a join (`rholang/src/rust/interpreter/spaces/join.rs:375-425`).
The PathMap engine calls the same hooks, which accept everything in a PathMap store, so its checks stay the checks of the keyed engine.

### 29.2 The families

The six HashSet families come last in `Family::WIRED`, so the dispatch of every earlier family keeps its reserved comparisons (`rholang/src/rust/interpreter/spaces/families.rs:394-427`).
Each family has the constructor schema of its discipline, a factory row and a system channel $`[\mathtt{0xE0}, 26 + i]`$ with the body reference $`226 + i`$.
The runtime installs the six factories after the processes of P6, so every earlier definition keeps its place (`rholang/src/rust/interpreter/reified/system_processes.rs:124-224`).

Gate 3 refuses `default` and `temp` on a HashSet factory with `BadConstructorArgument`, and legacy execution refuses `seq` with `QualifierUnavailable`.
So the suites that run in legacy execution create no HashSet space.
In `reified_families.rs`, each HashSet factory of a legacy deploy fails closed with `QualifierUnavailable`, and the constructor checks give a HashSet family the qualifier `seq`.
`reified_pattern_enforcement.rs` restates its unsupported pairs: the HashSet families are registered, and they refuse only their other qualifiers.
Changed by [decision 90](decision-register.md#decision-90) (C6, step D): the suites run native deploys, where a HashSet factory creates a seq space.
`reified_families.rs` skips the HashSet families, because its deploys name `default`, and `reified_hashset.rs` creates their spaces.

### 29.3 Formal models

*Table 157. The models of step 3.*

| Id | Model | Statement | Property test |
|---|---|---|---|
| V9 | `hashset_unit_rules` (`HashMapStore.v:378`) | The payload check accepts exactly the empty payload, and the pattern check accepts exactly the empty pattern list with no binder and no remainder. An empty pattern list matches exactly the empty payload. A rejected send or receive stages nothing, so every record of a HashSet store is a unit. | `prop_hashset_unit_rules` |
| R18 | `registered_families_complete` (`SpaceFactory.v:1571`) | Restated with the six rows of P7: a family is registered exactly when it has a row and a dispatch arm, and the definitions end with the HashSet factories. | `prop_registered_families_complete` |

The model of the HashSet store is a section of `HashMapStore.v`, because the store shares the keys and the channels of the HashMap store.
A record is its payload, and the match of one pattern and the absorption of a remainder are section variables, as the spatial matcher is.
`SpaceFactory.v` gives the HashSet families the schemas of their disciplines, and its registration proofs now take four parts of rows and seven parts of definitions.

### 29.4 Tests

*Table 158. The tests of step 3.*

| Test | Location | What it checks |
|---|---|---|
| `reified_hashset_unit_sends` | `rholang/tests/reified_hashset.rs` | On the six families, a unit that the handle adds is taken by an empty receive, a routed unit and a persistent unit are stored, a peek leaves the unit, and a persistent receive takes it. |
| `reified_hashset_payload_not_empty` | The same | A routed send, a persistent send or a handle `produce` with a payload, `Nil` included, aborts with `PayloadNotEmpty` on every family. |
| `reified_hashset_pattern_not_empty` | The same | A binder, a wildcard, a literal, a remainder, a persistent or peeking bind with a binder, and a join with one binder abort with `PatternNotEmpty`. |
| `reified_hashset_guards` | The same | The `where` guard of an empty bind names only outer variables: a guard that holds takes the unit, and a guard that refuses parks the receive. |
| `reified_hashset_joins` | The same | A join of two empty binds on two collections of one space fires on every family. |
| `reified_hashset_disciplines` | The same | After two adds and one take, the set waits for its second take, the bag and the ordered collections take a second unit, and the cell aborts with `CellOccupied`. |
| `reified_hashset_head_order` | The same | The COMM of a take names the oldest unit of a queue, the newest unit of a stack, and the unit of the lowest or the named level of a priority queue. |
| `reified_hashset_seq_only` | The same | Each HashSet factory refuses `default`, no qualifier and `temp` with `BadConstructorArgument`. |
| `reified_hashset_factory_params` | The same | An unknown param fails with `UnknownParam` and a suggestion, `priorities` below 1 with `InvalidParam`, and a valid bound is stored in the config. |
| `reified_hashset_absent_unit_waits` | The same | A receive of an absent unit waits for the rest of the deploy, so a process never observes that a unit is absent. |
| `prop_hashset_unit_rules` | The same | V9 end to end, for generated families, numbers of adds and last operations. |
| `space_engine_hashset_families_take_units_only` | `rholang/src/rust/interpreter/spaces/generic.rs` | A rejected send or receive logs no event and stores nothing, and the queue, the stack, the bag, the set and the cell order identical units by the `ord` of their envelopes. |
| `space_hashset_*` (3 tests) | `rholang/src/rust/interpreter/spaces/outer/hashset.rs` | The store shares the keys, channels and names of the HashMap store, and each check accepts exactly its unit form. |
| `reified_factory_hashset_takes_only_seq_in_native_execution` | `rholang/src/rust/interpreter/spaces/factory/constructor.rs` | Gate 3 for the six families, and the params of their disciplines. Changed by decision 90 (C6, step D): before, gate 3 in both execution models. |
| `p7_system_channels_have_the_table_values` | `rholang/src/rust/interpreter/reified/system_channels.rs` | The six factory channels, their body references and their order. |

The families, factory, qualifier and N3 suites of earlier phases now see the six HashSet families, and section 29.2 gives their adaptations.

### 29.5 Negative controls

*Table 159. The negative controls of step 3.*

| Control | Kind | What it changes | Must fail in |
|---|---|---|---|
| `hs-payload-check-off` | Rocq mutant | The HashSet store accepts every payload. | `hs_run_units` |
| `hs-pattern-remainder-ignored` | Rocq mutant | The pattern check accepts a bind with a remainder. | `hashset_unit_rules` |
| `hs-empty-bind-absorbs` | Rocq mutant | An empty pattern list without a remainder absorbs surplus values. | `hashset_unit_rules` |
| `sf-p7-hashset-no-schema` | Rocq mutant | The HashSet families keep no constructor schema. | `rows_facts` |
| `sf-p7-register-unwired` | Rocq mutant | A P7 row is registered without its dispatch arm. | `registered_rows` |

The arms of `schema_of` now name HashSet, so the anchors of four earlier controls moved.
`sf-p5-priorities-on-queue`, `sf-p5-priorities-required`, `sf-p5-vector-takes-size` and `sf-p6-register-unwired` are restated on the new text, and their old entries stay as comments.

### 29.6 Measurements

The six new factories made the certification of the P6 test `vectordb_embed_replies_and_codes` exceed the v6 limit of $`2^{28} = 268{,}435{,}456`$ `VerificationBytes`.
A measurement with and without the six registrations located the cause (Table 160).

*Table 160. The `VerificationBytes` of the certification of the P6 embed deploy, cumulative by stage.*

| Stage | Without the HashSet rows | With the HashSet rows | Difference |
|---|---|---|---|
| Play | 17,386,817 | 17,386,817 | 0 |
| Build of the replay environment | 43,061,864 | 50,727,744 | 7,665,880 |
| Evaluation in replay | 252,404,259 | 260,070,139 | 7,665,880 |
| Export of the post-state | 260,960,438 | 268,679,464 | 7,719,026 |

The evaluation costs 209,342,395 units in both runs.
The difference comes from the build of the native replay environment, which charges about $`1.28 \times 10^{6}`$ units for each installed system process.
That charge belongs to the native replay session, not to the HashSet store.
The test now runs the calls within the quota and the refused calls as two deploys.
Each deploy certifies at the v6 limits, and the test keeps every assertion.

### 29.7 Citations

rustfmt formatted the hunks of this step, which moved the lines of `generic.rs`, `families.rs` and `urn.rs`.
A remap moved every citation of these files, the continuation lines of multi-line citations included.
The remap also found two continuation citations in TLA+ comment boxes that were wrong before this step, because no checker reads them.
They are corrected: `run_with` in `CounterConflict.tla` and `Cx::canonical_waiter_order` in `GenericRSpace.tla`.

### 29.8 Results

*Table 161. The results of step 3.*

| Check | Result |
|---|---|
| `cargo test -p rholang --lib` | 2,494 passed, 0 failed, 3 ignored (tests of the base that carry `#[ignore]`) |
| The 46 integration targets `rholang/tests/reified_*.rs` | 790 passed, 0 failed. The HashSet suite then gained `reified_hashset_guards` and passed 11 tests. |
| `bash scripts/check-reified-rspaces-proofs.sh` | `PASS=117 FAIL=0 SKIP=0`, with 279 closed headlines and 409 negative checks |
| The Rocq negative controls of `HashMapStore.v` and `SpaceFactory.v` | 3 and 46 controls rejected where they must fail |
| The 34 checker runs of step 1 | Each run exits with status 0 |
| `cargo test -p casper --test mod -- empty_state_hash` (I-14) | 2 passed, 0 failed, on the tree with the six HashSet factories |
| `check-footprint.py --policy p7` | 0 violations in 5,010 files |

### 29.9 Running the step-3 checks

To run the checks of step 3, do these steps from the repository root:

1. Run `bash scripts/check-reified-rspaces-proofs.sh`, which must report `FAIL=0`.
2. Run `python3 scripts/verify-reified/rocq-negative-controls.py`.
3. Run `cargo test -p rholang --lib` and `cargo test -p rholang --test reified_hashset`.
4. Run `cargo test -p rholang --test reified_families --test reified_pattern_enforcement --test reified_temp_seq`.
5. Run `cargo test -p casper --test mod -- empty_state_hash`.
6. Run `python3 scripts/verify-reified/check-footprint.py --policy p7`.
7. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P7`.

## 30. Phase P7, step 4: the theory seam

Step 4 implements the part W5 of the P7 design v3: the theory seam with the builtin theories, rules TH-1 to TH-10 of the [specification](specification.md#5-theories).
[Decision 74](decision-register.md#decision-74) amends TH-2: the config holds the identity of a theory as one `GByteArray` of its canonical bytes.
The [theory seam](theory-seam.md) explains the design, and [F1r3lang integration](f1r3lang-integration.md) states the path of phase P12.

### 30.1 The seam and its sites

The module `spaces/theory` holds the verdicts, the trait `SpaceTheory`, the resolution and the admission of a send (`rholang/src/rust/interpreter/spaces/theory/mod.rs:101-163`).
The builtins decide by shape, for one work unit of the limit profile of the theory (`rholang/src/rust/interpreter/spaces/theory/builtin.rs:160-215`).
Gate 4 of the factory accepts a builtin name without arguments (`rholang/src/rust/interpreter/spaces/factory/constructor.rs:151-162`).

`Admission::of` resolves the theory of the config and admits the values of a send, after the gates of the send and before any staging (`rholang/src/rust/interpreter/spaces/generic.rs:3936-3950`).
The driver and the join engine call it, and both check the leases before the commit with `check_leases`.
After the guard, `Cx::theory_admits` checks each stored datum of a match (`rholang/src/rust/interpreter/spaces/generic.rs:2030-2032`).
Every user-match site names its stored data: the head driver, the scan, the stack, the priority queue, VectorDB, and the join engine through `JoinSource::stored_payload`.
A check takes no lease. The fire of a match takes one lease for each stored datum that the check proved (`Cx::lease_stored`).

### 30.2 The identity bytes

The first native run of the suite measured the cost of the map of design v3 in the config.
Every operation reads the config, and the map made each read 169 % more expensive.
Many family programs with `free Nat()` then exceeded the replay limit of $`2^{28}`$ `VerificationBytes`.

*Table 162. The host work of one metered config read of a bag space.*

| Theory slot | Bincode bytes of the map | `VerificationBytes` of the read |
|---|---|---|
| `Nil` | 1,536 | 927,045 |
| The identity map of design v3 | 3,941 | 2,495,724 |
| One `GByteArray` of 64 bytes | 1,613 | 974,645 |
| One `GString` of 48 characters | 1,598 | 974,435 |

A send cost exactly one read more with a theory, and a send with a receive cost two reads more.
So the cost of the read explained the whole difference, and the checks themselves reserved one operation and no bytes, before [decision 89](decision-register.md#decision-89).
The user chose one `GByteArray` of the canonical bytes ([decision 74](decision-register.md#decision-74)).
The test `theory_config_slot_is_one_compact_par` pins the form of the slot and bounds the read to a tenth more than without a theory.

### 30.3 Formal models

*Table 163. The models of step 4.*

| Id | Model | Statement | Property test |
|---|---|---|---|
| V10 | `builtin_decidable_structural` (`TheoryAdmission.v:254`) | Each builtin decides every shape as TH-1 states, never `Undetermined` with the structural limits, with the usage $`\{1, 0\}`$ and one reserved unit. A starved check gives `Undetermined` and reserves nothing. | `prop_theory_builtin_decidable` |
| V11 | `fail_closed` (`TheoryAdmission.v:398`) | A send is admitted exactly when every value is `Proven`. Otherwise it aborts at its first other value, with the kind of that verdict. A commit with two or more leases is refused. | `prop_theory_fail_closed` |
| V12 | `usage_cache_transparent` (`TheoryAdmission.v:475`) | A consistent cache gives the result of the check on a hit and a miss, stays consistent, and gives every result of a sequence. | `prop_theory_usage_cache_transparent` |
| V13 | `resolve_identity_deterministic` (`TheoryAdmission.v:587`) | Exactly the structural builtins resolve, with any limit profile, and every identity of the factory resolves to its kind. | `prop_resolve_identity_deterministic` |
| V14 | `replay_preserves_theory_admission` (`TheoryAdmission.v:851`) | Replay of the persisted bytes admits or refuses each send as play does, at the same index and with the same units. | `prop_replay_preserves_theory_admission` |
| V15 | `identity_bytes_roundtrip` (`TheoryAdmission.v:822`) | The decoder of the identity bytes inverts the encoder and accepts only its image, and the encoder is injective. | `prop_theory_identity_bytes_roundtrip` |
| V16 | `theory_refusal_is_guard_refusal` (`Match.v:797`) | A theory refusal at a match is a guard refusal, a refused first match parks, a theory that proves every datum changes nothing, and a datum in flight is never checked. | `prop_theory_refusal_is_guard_refusal` |
| V17 | `theory_gate_validated` (`SpaceFactory.v:2727`) | Gate 4 passes the builtins without arguments and refuses the rest, after gate 3 and before the params gates. | `prop_theory_gate` |

`TheoryAdmission.v` is standalone and axiom-free.
Its codec takes the fixed-width big-endian codecs and the decoder of an argument as section variables with their round trips.
So its headlines hold for every such codec, and `codec_instance` with `identity_bytes_roundtrip_instance` shows that the premises can hold.
The example `nat_identity_roundtrip` computes the bytes of the identity of `Nat` and decodes them.

### 30.4 Tests

*Table 164. The tests of step 4.*

| Test | Location | What it checks |
|---|---|---|
| `space_theory_admission` | `rholang/tests/reified_theory.rs` | On each racing runtime and on the 24 family programs of the native suites, the plays with `free Nat()` and with no theory certify and deliver an allowed label set. `free String()` refuses the first send with `TheoryRefuted`. |
| `space_theory_admission_vectordb` | The same | On each racing runtime and on the two VectorDB families, the plays with `free Any()` and with no theory certify and deliver one list and one near vector. `free Nat()` refuses a vector. |
| `theory_nat_accepts_bigint_nonneg` | The same | `Nat` admits `GInt` values of at least 0 and non-negative `GBigInt` values through routed sends and handle calls, and `Int` admits the negative ones too. |
| `theory_nat_rejects_minus1_string_par` | The same | `Nat` refuses ten other shapes through a routed send, a persistent send and the handle `produce`, at the index of the first refused value. |
| `theory_identity_persisted_no_handle` | The same | The `config` reply shows the identity map, two spaces with one theory show equal identities, and the identity holds no name. |
| `theory_unknown_name_suggestion`, `theory_builtin_args_rejected` | The same | Gate 4: `UnknownTheory` with the nearest builtin, and `BadConstructorArgument` for a builtin with arguments. |
| `space_guard_match` | The same | A guard that admits fires on each collection, a join and a prefix receive, and the same receive with a refusing guard parks. |
| `prop_theory_*`, `prop_resolve_identity_deterministic`, `prop_replay_preserves_theory_admission` | The same | V10 to V15 and V17. |
| `theory_undetermined_budget0_aborts`, `theory_refuted_value_aborts_before_staging`, `theory_nested_commit_guard`, `space_guard_match_refusal_is_a_guard_refusal`, `theory_unavailable_fails_each_config_read`, `theory_config_slot_is_one_compact_par` | `rholang/src/rust/interpreter/spaces/theory/tests.rs` | The test checkers of TH-10 through whole space operations: a starved profile, a refused value, two leases, a refusal at a match, an identity without a checker, and the slot form. |
| `theory_admission_checks_each_value_in_order`, `theory_match_checks_each_stored_datum`, `theory_admission_precedes_any_staging`, `prop_theory_refusal_is_guard_refusal` | `rholang/src/rust/interpreter/spaces/generic.rs` | The order of the checks of TH-5, the check of each stored datum of TH-6, the place of the admission before any staging, and V16. |
| `reified_factory_theory_gate` | `rholang/src/rust/interpreter/spaces/factory/constructor.rs` | Gate 4 on every builtin, with arguments and with other names. |
| `theory_identity_bytes_roundtrip_and_reject_every_other_input` | `rholang/src/rust/interpreter/spaces/theory/identity.rs` | The byte codec on every builtin, with arguments, with extreme limits, and against every cut, a trailing byte, a string that is not UTF-8, a count beyond the input, and an argument in another prost form. |

Changed by [decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111): the deliveries of a family program race, so each admission play certifies on its own.
Before, `free Nat()` and `free Any()` delivered exactly what the space without a theory delivered.

The P4 suites that pinned the old gate now expect the rules of P7.
`reified_factory.rs` restates the gate rows, and `reified_p4_props.rs` tests the config codec with a theory slot.
The commit history holds the old rows.

### 30.5 Negative controls

*Table 165. The negative controls of step 4.*

| Control | Kind | What it changes | Must fail in |
|---|---|---|---|
| `ta-nat-admits-negative` | Rocq mutant | `Nat` admits a negative `GInt`. | `contains_table` |
| `ta-starved-check-reserves` | Rocq mutant | A starved check reserves one unit. | `builtin_decidable_structural` |
| `ta-undetermined-admitted` | Rocq mutant | An `Undetermined` verdict lets the admission go on. | `admitted_inv` |
| `ta-two-leases-commit` | Rocq mutant | A transaction with two leases commits. | `fail_closed` |
| `ta-cache-any-entry` | Rocq mutant | The cache answers with the entry of another value. | `lookup_in` |
| `ta-resolve-ignores-abi` | Rocq mutant | The resolution ignores the checker ABI. | `structural_spec` |
| `ta-string-without-length` | Rocq mutant | A string of the identity bytes has no length prefix. | `read_str_enc` |
| `ta-decoder-not-strict` | Rocq mutant | The decoder skips the comparison of the re-encoded bytes. | `from_bytes_strict` |
| `ta-replay-fixed-limit` | Rocq mutant | Replay checks with a fixed limit. | `replay_preserves_theory_admission` |
| `mt-theory-checks-in-flight` | Rocq mutant | The theory checks the datum in flight of a send. | `scan_offer_loop_th_plain` |
| `mt-theory-skipped-at-receive` | Rocq mutant | A receive fires a stored record without the check. | `theory_refusal_is_guard_refusal` |
| `sf-p7-theory-args-accepted`, `sf-p7-theory-any-name`, `sf-p7-theory-after-params` | Rocq mutants | Gate 4 accepts arguments, accepts every name, or runs after the params gates. | `theory_gate_validated` |
| Admission after the bump | Rust dry run (P7 controls of section 11 of design v3) | `Admission::of` moves after the counter bump. | `theory_admission_precedes_any_staging`, alone |
| `check_match` in `bind` | Rust dry run | The theory checks in `Cx::bind`. | Three tests: `theory_match_reserves_one_unit_per_stored_datum`, `space_guard_match_refusal_is_a_guard_refusal`, `theory_nested_commit_guard` |

Step 6 adds the two Rust dry runs to `scripts/verify-reified/p7-mutants.py`.
*Changed by [decision 89](decision-register.md#decision-89): the merge renamed `theory_match_reserves_one_unit_per_stored_datum` to `theory_match_checks_each_stored_datum`, and the mutant of the first dry run is retired (Table 173).*

### 30.6 Measurements of the native suite

*[Decision 89](decision-register.md#decision-89) removed host-work metering. The figures of this section are historical.*

The replay of a deploy builds a native replay environment, so replay cost more host work than play.
Take a bag program with six sequential handle calls and no theory.
Its replay used 229,758,726 of the 268,435,456 `VerificationBytes` of the v6 limit.
So `theory_nat_accepts_bigint_nonneg` runs its handle variant in deploys of three calls, and each deploy certifies at the v6 limits.

### 30.7 Citations

rustfmt formatted the hunks of this step.
A remap then moved 327 lines of Rust citations and 29 continuation ranges from the lines of the base to the current lines.
The citations that this step wrote already name the current lines, so the remap left them unchanged.
Six continuation citations in TLA+ comment boxes were wrong before this step, because no checker reads them: in `SpaceCoordination.tla`, `CounterConflict.tla`, `PriorityQueue.tla`, `GenericRSpace.tla`, `JoinCascade.tla` and `CheckpointReplay.tla`.
They now name the current spans of their functions.

### 30.8 Results

*Table 166. The results of step 4.*

| Check | Result |
|---|---|
| `cargo test -p rholang --lib` | 2,512 passed, 0 failed, 3 ignored (tests of the base that carry `#[ignore]`) |
| The 47 integration targets `rholang/tests/reified_*.rs` | 806 passed, 0 failed, with the 15 tests of `reified_theory.rs` |
| `cargo test -p rholang --doc` | 2 passed, 0 failed, 1 ignored (a doctest of the base) |
| `bash scripts/check-reified-rspaces-proofs.sh` | `PASS=121 FAIL=0 SKIP=0`, with 287 closed headlines and 424 negative checks |
| The Rocq negative controls of step 4 | 14 controls rejected where they must fail |
| The 34 checker runs of step 1 | Each run exits with status 0 |
| `cargo test -p casper --test mod -- empty_state_hash` (I-14) | 2 passed, 0 failed |
| `check-footprint.py --policy p7` | 0 violations in 5,020 files |
| `check-complete.py --phase p7` | 0 findings, with the theory sources and the 16 entry points of step 4 |

### 30.9 Running the step-4 checks

To run the checks of step 4, do these steps from the repository root:

1. Run `bash scripts/check-reified-rspaces-proofs.sh`, which must report `FAIL=0`.
2. Run `python3 scripts/verify-reified/rocq-negative-controls.py`.
3. Run `cargo test -p rholang --lib` and `cargo test -p rholang --test reified_theory`.
4. Run `cargo test -p rholang --test reified_factory --test reified_p4_props`.
5. Run `cargo test -p casper --test mod -- empty_state_hash`.
6. Run `python3 scripts/verify-reified/check-footprint.py --policy p7` and `python3 scripts/verify-reified/check-complete.py --phase p7`.
7. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P7`.

## 31. Phase P7, step 5: rehydration and charging evidence

Step 5 implements the part W6 of the P7 design v3: the evidence of the rules RH-1 to RH-4 of rehydration and charging.
It also tests every row of the dangling ids of W2.
Step 5 adds no production code.
The rules hold by the design of the earlier phases, and step 5 tests them across restarts, resets, runtimes and processes.
[Diagram 07a](diagrams/07a-restart-lazy-attach.svg) shows the restart, and Figure S7a of the [design](design.md) explains it.

### 31.1 The rules

*Table 167. The rules of rehydration and charging (design v3 section 8).*

| Rule | Statement | Tests |
|---|---|---|
| RH-1 | No Reified state outlives an evaluation, so each operation reads `C(sid)` and its records through the metered view. The first touch after a restart reads the keys and values of a warm touch and pays the same. | `space_lazy_attach`, `space_attach_warm_cold_cost_equal`, `prop_attach_warm_cold_cost_equal`, `space_restart_rehydrate_three_processes` |
| RH-2 | No derived state exists to fork or to clear, and the [volatile registry](glossary.md#volatile-registry) lives for one evaluation. A reset restores the state of its root. | `space_checkpoint_reset` |
| RH-3 | Retired by [decision 89](decision-register.md#decision-89): no view load is metered. | None |
| RH-4 | A cold and a warm attach have equal cost vectors, and the tests pin two of them. | `space_attach_cost`, `reducer_attach_costs` |

Rule QF-2 of the [specification](specification.md#41-default) now states the result for a restart.
The invariant map lists the property test `prop_attach_warm_cold_cost_equal` as a witness of phase P7 with no model.
[Decision 89](decision-register.md#decision-89) and [decision 96](decision-register.md#decision-96) retired the headline H27 of the cost of a view load, and no successor headline binds the test.
The test still checks rehydration on the running node (RH-1 and RH-4).

A cost vector is the set of values that the tests compare for one play.
It holds the phlo usage of native play and its budget recording: the usage, the budget attempts and the number of journal rows (`CostVector`).
A warm play and a cold play compare the phlo usage, the budget usage and the attempts.
The two plays compare the attempts in any order, because racing evaluation orders them by arrival ([decision 93](decision-register.md#decision-93)).
Two plays log the same events in any order when they log the same distinct events.
Each COMM also occurs the same number of times in both logs (`unordered_log`, `rholang/tests/support/native.rs:761-772`).

Changed by [decision 93](decision-register.md#decision-93) and [decision 89](decision-register.md#decision-89): a cost vector also held the journal rows, the authority events and the byte observations.
It also held the host work of the play in each of the 16 dimensions.
Racing evaluation orders these three parts by arrival, so a warm play and a cold play do not compare them.
The certification of each play still checks them against its replay (`rholang/tests/support/native.rs:953-997`).
DR-131 of the base removed the host work ([decision 89](decision-register.md#decision-89)).

### 31.2 The harness

The support module `support::native` gains these parts:

- The injected ids of a play (`Played::injections`), which native replay normalizes again (`finish_injected`).
- A play with a host-work budget that the caller keeps (`NativeChain::play_with`), so a test reads the host work of the play.
- A restarted chain (`NativeChain::restarted`): a spawned space over the same history with an empty hot store, and a new runtime reset to the root.
- A chain over an LMDB store (`NativeChain::open`), and `reset`, `history`, `waiters` and `space_channels` of a chain.
- The evidence as bytes (`evidence_bytes`, `decode_evidence`), the certification from the parts of a play (`replay_environment_from`), and the event log as bytes (`encode_log`, `decode_log`).

The support module `support::family_programs` gains the stored families (`StoredFamily`, `STORED_FAMILIES`).
Block 1 of a family leaves records on `a` and a waiter on `b`.
It stores the handle and both names on a public channel.
Block 2 calls `config`, takes a record, fires the stored waiter, and stores a record.
The families are a queue, a set, a priority queue, a VectorDB space and a PathMap space.

Changed by [decision 146](decision-register.md#decision-146): the module holds no table `STORED_FAMILIES` now.
A [kind profile](glossary.md#kind-profile) composes the texts of a family from the row of its store and the row of its discipline.
`Profiles::stored` gives the same five stored families from the rows (`family_programs.rs:594-626`), and `KindProfile::program` gives the family program of a profile.
Section [36.4](#364-the-kind-kit) describes the profiles and the checks that read them.

### 31.3 The residue check reads every map of the hot store

The residue check of step 1 read the rows of `get_hot_changes`.
`HotStore::to_map` makes a row only for a channel that holds data (`rspace++/src/rspace/hot_store.rs:920-949`).
So a volatile channel with waiting continuations alone, or with join entries alone, never reached the check.
The test `reified_factory_ephemeral_staging` showed the gap: the channel `H(sid)` of a default space holds only the handle continuation, and the check did not see it.

The check now reads every map of a hot-store snapshot (`hot_store_residue`).
The snapshot is the soft checkpoint of a play, or the shared store of a chain.
The commit history holds the old readers.
After the change, the default row sees `H(sid)`, and every P7 suite with the check passes again (Table 168).
So the sweep also leaves no waiter and no join entry, which the old check could not show.

*Table 168. The suites with the residue check, after the change.*

| Suite | Result |
|---|---|
| `reified_temp_seq.rs` | 16 passed, 0 failed |
| `reified_seq.rs` | 6 passed, 0 failed |
| `reified_hashset.rs` | 11 passed, 0 failed |
| `reified_volatile_sweep.rs` | 1 passed, 0 failed |
| `reified_theory.rs` | 15 passed, 0 failed |
| `reified_native_spaces.rs` | 15 passed, 0 failed |
| `reified_vectordb_chroma.rs` | 25 passed, 0 failed |

### 31.4 Tests

*Table 169. The tests of step 5.*

| Test | Location | What it checks |
|---|---|---|
| `space_lazy_attach` | `rholang/tests/reified_rehydrate.rs` | On each racing runtime, a restarted runtime holds no space channel before its first operation. Block 2 of each stored family certifies on it and delivers `config`, `take` and `fired`. When the warm and the cold play log the same events in any order, they have the same outcome and cost vector. |
| `space_checkpoint_reset` | The same | On each racing runtime and for each stored family, a reset to the root of block 1 restores the records, waiters and counters of the channels of block 2, and a restarted runtime reads the state of block 1. Block 2 certifies again after the reset. When both plays of block 2 log the same events in any order, they have the same outcome and cost vector. |
| `space_attach_cost` | The same | A handle call `config` and a send on a stored queue have the pinned phlo usage of Table 170, warm and cold. The accounting observer receives the cost of each COMM. |
| `space_attach_warm_cold_cost_equal` | The same | On each racing runtime, block 2 of each of the 24 families delivers the same labels warm and cold. When both plays log the same events in any order, they have the same outcome and cost vector. |
| `prop_attach_warm_cold_cost_equal` | The same | The same conditional equality for generated families, stored records and block-2 operations, on each racing runtime (16 cases). |
| `reducer_attach_costs` | The same | Each DG-2 entry of a missing durable space has one cost vector for two space ids, on a fresh runtime and on a runtime with other spaces. The handle calls `config` and `gensym` through a stored handle cost the same, warm and cold. |
| `reified_handle_persisted_restart_replay` | The same | A stored handle serves three calls on a restarted runtime through the stored handle continuation, and native replay reproduces the play. |
| `reducer_dangling_handle` | The same | Every row of DG-1 and DG-2 fails with its code and names the space id. `getSpaceAgent` replies `DanglingHandle` with the space id, and `ann` replies `NotAVectorDbSpace`. |
| `reducer_space_costs` | The same | Three runs on each racing runtime. Each native play of parallel space work on two spaces certifies and delivers an allowed outcome. Two plays with the same events in any order have the same outcome and cost vector. |
| `reified_factory_ephemeral_staging` | The same | The factory stages the config, the space counter and the handle under the KIND of the qualifier. Only a default space leaves channels after its deploy. |
| `reified_factory_theory_argument` | The same | After a restart, the first operation resolves the stored theory: a `Nat` value is admitted, a string fails with `TheoryRefuted`, and `config` shows the identity. A `temp` space stages its theory too. |
| `space_restart_rehydrate_three_processes` | `rholang/tests/reified_restart_rehydrate.rs` | The harness of three processes. On each racing runtime, the parent certifies every record of the three children from the empty root. |

Changed by [decision 105](decision-register.md#decision-105) and [decision 113](decision-register.md#decision-113): in `reducer_dangling_handle`, `ann` replies `EXT_BAD_ARG` with the message `vectordb_ann: invalid argument`.
Only a `chromadb` build runs the two `ann` calls of the test.

Changed by [decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111): racing evaluation orders the events of a play by arrival.
So the tests compare two plays only when both log the same events in any order.
Before, each warm and cold pair gave equal outcomes and cost vectors, and so did the two runtimes of `reducer_space_costs`.
The parent compared the records of the children with its own warm run.

`space_lazy_attach`, `space_checkpoint_reset` and `space_attach_warm_cold_cost_equal` assert that at least one family compares on each racing runtime (`rholang/tests/reified_rehydrate.rs:110-121`, `126-137`, `227-235`).
`prop_attach_warm_cold_cost_equal` asserts that at least one case compares (`rholang/tests/reified_rehydrate.rs:338-370`).
`reducer_space_costs` and the restart harness check each run on its own.

Changed by [decision 89](decision-register.md#decision-89): `space_attach_cost` pins the phlo usage alone, because DR-131 of the base removed host work.

The P4 test `reified_handle_persisted_restart_replay` of `reified_queue_restart.rs` stays as it is, because it runs in legacy execution ([decision 69](decision-register.md#decision-69)).
The test of the same name in `reified_rehydrate.rs` runs in native execution.

**The harness of three processes.** The test binary starts itself again with `current_exe()` and a role variable, and each child runs one role over one LMDB store.
The store is in a run directory under `RRS_SCRATCH`, and never under `/tmp`.
The parent keeps the standard output of each child, so no test-harness line of a child reaches the output of the parent.

The child `create` plays block 1 and checkpoints to R1.
The child `touch` opens the store at R1, so each space attaches lazily from the trie, and it plays block 2 to R2.
The child `replay` certifies each deploy of block 2 from its pre-state through the evidence bytes and the event log, as a validator does.
The role of a child names its step and its racing runtime, for example `touch-8` ([decision 111](decision-register.md#decision-111)).
On each racing runtime, the parent then certifies every record of the three children from the empty root, in its own process ([decision 93](decision-register.md#decision-93)).

### 31.5 Measurements

*Table 170. The pinned phlo usage of `space_attach_cost` (a stored queue without a theory), warm and cold.*

| Value | Handle call `config` | Send `a!(4)` |
|---|---|---|
| Phlo usage | 13,628 | 6,703 |

Changed by [decision 90](decision-register.md#decision-90) (step E): the merge with `feature/cost-accounted-rho` at `702496775` changes the phlo of both programs.
The build measures 13,628 and 7,929 phlo, warm and cold, in eight of eight runs.
Before, the programs used 13,594 and 7,909 phlo.

Changed by [decision 124](decision-register.md#decision-124) and [decision 112](decision-register.md#decision-112): the send `a!(4)` uses 6,703 phlo, warm and cold.
The records of the counter bump of `a` carry the residue seal of DR-101, which is a region without a price.
So the send pays 1,250 phlo less.
The send makes three operations on channels whose id holds the key of `a`.
Under the class M-7, each of these operations pays 8 phlo more.

Retired by [decision 89](decision-register.md#decision-89): the table also pinned the host work of both programs in the 16 dimensions, from `StructuralItems` to `VerificationBytes`.
DR-131 of the base removed host work, so the test pins the phlo usage alone.

A system process can reply to a name of a missing space through the routing of R7.
That reply reports the space error inside the RSpace error of its routed produce, for example `RSpaceError(InterpreterError("Reduce error: reified:DanglingName: …"))`.
The code and the space id are the same as on the other paths.
So the tests read the code from the first `reified:<Code>:` of the error.

### 31.6 Results

*Table 171. The results of step 5.*

| Check | Result |
|---|---|
| `cargo test -p rholang --test reified_rehydrate` | 11 passed, 0 failed |
| `cargo test -p rholang --test reified_restart_rehydrate` | 1 passed, 0 failed, with three child processes |
| The seven suites of Table 168 | 89 passed, 0 failed |
| `cargo clippy -p rholang` on the nine suites that use the native harness | No warning |
| `cargo test -p casper --test mod -- empty_state_hash` (I-14) | 2 passed, 0 failed |
| `check-invariant-map.py --phase P7` | `PASS=261 FAIL=0`, with V18 and 16 properties |
| The 34 checker runs of step 1 | Each run exits with status 0 |
| `check-footprint.py --policy p7` | 0 violations in 5,024 files |
| `check-complete.py --phase p7` | 0 findings |
| `doc_lint.py` | 0 violations, with the render check of diagram 07a |

### 31.7 Running the step-5 checks

To run the checks of step 5, do these steps from the repository root:

1. Run `cargo test -p rholang --test reified_rehydrate --test reified_restart_rehydrate`.
2. Run `cargo test -p rholang --test reified_temp_seq --test reified_seq --test reified_hashset --test reified_volatile_sweep`.
3. Run `cargo test -p rholang --test reified_theory --test reified_native_spaces --test reified_vectordb_chroma`.
4. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P7`.
5. Run `python3 scripts/verify-reified/check-footprint.py --policy p7` and `python3 scripts/verify-reified/check-complete.py --phase p7`.
6. Run `docs/rspace/reified-rspaces/diagrams/render.sh --check`.

## 32. Phase P7, step 6: the N3 rows, the mutant controls and the full gate set

Step 6 implements the parts W7 and W8 of the P7 design v3. These parts are:

- the rows of the matrix N3 for `temp`, `seq` and HashSet spaces,
- the mutant controls of section 11 of the design,
- the last documents of the phase,
- the one full gate set of the phase ([decision 48](decision-register.md#decision-48)).

Step 6 adds no production code.

### 32.1 The native rows of N3

A `temp` or a `seq` space lives for one deploy.
So each new row of the matrix runs in one native deploy (design v3 amendment A7).
A row reads its result from the event log and from the values of the deploy, and it certifies the deploy through its committed evidence.
The rows of `seq` call the handle method `produce` before each receive, so each channel has one causal chain of uses (rule QF-15).

*Table 172. The native rows of N3 in `rholang/tests/reified_pattern_enforcement.rs`.*

| Test | Rows | What it checks |
|---|---|---|
| `pattern_enforcement_temp_rows` | The 26 wired families with `temp` | A pattern for 42 never receives 43, in both source orders. The log shows the record and the waiter on the channels of their name with no COMM. A pattern for 42 receives 42. |
| `pattern_enforcement_seq_rows` | The 26 wired families with `seq` | The same with a handle `produce` before each receive. The names of a seq space are never sent, so the row reads the channels of its space from the journal. |
| `pattern_enforcement_hashset_rows` | The six HashSet families | A unit is taken by an empty receive, a send of 43 fails with `PayloadNotEmpty`, and a receive for 42 fails with `PatternNotEmpty`. |
| `pattern_enforcement_native_unsupported_pairs_reject` | 16 pairs | A HashSet family with `default` or `temp` fails with `BadConstructorArgument`. A VectorDB family with `temp` or `seq` and a mirror fails with `InvalidParam`. No space channel stays. |

One fire on a PathMap space makes three COMMs (F4 of [decision 39](decision-register.md#decision-39)).
They are the delivery through the marker and the retire COMMs of the record and of the root marker.
So a `seq` row compares its COMMs with the same row without its negative part, and it does not fix their number.
The negative part adds no COMM, and it adds the produce of 43 and the consume of the waiter for 42.

### 32.2 Two test corrections

The residue helper of the unit tests of the reducer hooks had the defect of section [31.3](#313-the-residue-check-reads-every-map-of-the-hot-store).
It read `to_map`, so it could not see a volatile channel with waiting continuations alone or with join entries alone.
It now reads every map of the hot-store snapshot of a soft checkpoint, and the three sweep tests of the reducer pass with it.

The test `reified_sweep_root_predicate_excludes_nested_calls` checked only the result of the root predicate.
So a nested call that reset the volatile registry passed it.
The test now records a `temp` space in the registry and checks that the space stays live across a nested call (rule VR-3).

### 32.3 The mutant controls

The harness `scripts/verify-reified/p7-mutants.py` applies one mutant at a time, runs the tests that the mutant names, and restores the sources.
A mutant may change several places, when its rule has several places in the code.

*Table 173. The mutants of P7 (design v3 section 11).*

| Mutant | Rule | What it changes | Tests that fail |
|---|---|---|---|
| `sweep-skipped-at-one-entry` | VR-4 | `inj_with_observation` does not sweep. Changed by [decision 89](decision-register.md#decision-89): the removal of host work removed the entry `inj_with_host_work`, the place of this mutant before. | `reified_sweep_runs_at_each_entry_point_of_the_reducer` |
| `sweep-skipped-on-err` | VR-8 | A root evaluation that fails does not sweep. | `reified_sweep_runs_at_each_entry_point_of_the_reducer`, `space_temp_failed_deploy_reverts` |
| `reset-not-guarded` | VR-3 | A nested call also resets the volatile registry. | `reified_sweep_root_predicate_excludes_nested_calls` |
| `dangling-check-removed` | DG-1 | The registry check passes every ephemeral id, in two places. | `reified_ephemeral_dangling_next_deploy`, `reducer_dangling_handle` |
| `forwarder-hop-scanned` | SQ-2 (A1) | The scan of seq names reads the forwarder hop to `HANDLE_OP`. | `reified_seq_scan_exempts_the_forwarder_hop_and_the_own_channel_argument`, `reducer_seq_payload` |
| `reissue-counted-as-use` | SQ-3 (A3) | An internal job claims channels. | `seq_claims_apply_only_to_program_jobs_on_seq_spaces`, `reducer_seq_atomic_guard` |
| `claim-before-success` | SQ-4 | A claim holds as soon as the job makes it. Changed by [decision 91](decision-register.md#decision-91): the causal property replaces the path property `prop_seq_claim_chain`. | `prop_seq_claim_causal_chain` |
| `check-match-in-bind` | TH-6 | The theory checks a datum in the spatial match, before the guard, and not after it, in two places. | `space_guard_match_refusal_is_a_guard_refusal` |
| `admission-after-the-bump` | TH-5 | The refusal of a send surfaces after the counter bump, in two places. Retired by [decision 89](decision-register.md#decision-89), because an aborted transaction discards its staged work and no host-work bound remains, so the mutant has no observable effect. | `theory_admission_precedes_any_staging` |
| `hashset-payload-check-off` | HS-2 | A HashSet collection takes a send with a payload. | `reified_hashset_payload_not_empty`, `pattern_enforcement_hashset_rows` |
| `seq-allowed-in-legacy` | QT-5 | Legacy execution accepts the qualifier `seq`. Retired by decision 90 (C6, step D), because no execution model refuses `seq`. | Four tests of the factory gates, and `reducer_qualifier_matrix` |
| `runtime-check-after-the-gates` | QF-11 | The factory process checks the runtime after the gates of the constructor. Added by decision 90 (C6, step D). | `reified_factory_rejects_bad_constructor_before_any_effect` |

The harness reports `PASS=11 FAIL=0 restored=True`: each mutant fails at least one of its tests, and every source file is restored.
Step 4 ran the two theory mutants as dry runs and did not keep their texts.
The harness rebuilds `check-match-in-bind` from the code. Its version fails one test, and the dry run of step 4 failed three.

Changed by [decision 90](decision-register.md#decision-90) (C6, step D): `seq-allowed-in-legacy` is retired, and `runtime-check-after-the-gates` is added.
The count `PASS=11` above is the result of P7, before this change.
[Decision 89](decision-register.md#decision-89) retires `admission-after-the-bump`, so the harness now runs 10 mutants.

### 32.4 The documents

The glossary defines the [volatile registry](glossary.md#volatile-registry), the book of one root evaluation.
The syntax contract gives the meaning of the qualifiers at run time ([qualifiers at run time](syntax-contract.md#qualifiers-at-run-time)).
The conformance table of the specification names the tests of Table 172, and the invariant map names them as witness tests of phase P7.

### 32.5 The full gate set

The gate set ran on the candidate `097faf179`.
The formal legs started on `c12075761`.
The later commits change no `.v` file, no `.tla` file and no model, so the formal results hold for the candidate.
The commit `39d8ffed2` changes one test file, and `097faf179` changes only this dossier.

*Table 174. The legs of the full gate set of P7.*

| Leg | Check | Result |
|---|---|---|
| Format and lint | `cargo fmt --all -- --check`, and `cargo clippy` with `-D warnings` in the three configurations of Table 138 | pass |
| G1 | `cargo check --workspace --all-targets`, and `cargo check -p node --all-targets --features rholang/chromadb` | 0 warnings |
| G2 to G6 | The `rholang` library and the 49 suites `rholang/tests/reified_*.rs` | 3,334 passed, 0 failed, 3 ignored |
| G2 to G6 | Every `rspace_plus_plus` test | 853 passed, 0 failed, 7 ignored |
| G2 to G6 | The `models` suites `reified_encoding` and `space_factory_urn` | 17 passed, 0 failed |
| G7 | I-14: the two empty-state-hash tests of `casper` | 2 passed |
| G8 | `scripts/check-reified-rspaces-proofs.sh` | `PASS=121 FAIL=0 SKIP=0`, 287 closed headlines, 396 negative checks |
| G9 | `scripts/check-reified-rspaces-tla-invariants.sh` with 4 TLC workers | `PASS=451 FAIL=0 SKIP=0`. The largest model check explores 44,207,717 distinct states. |
| G10 to G15 | The 34 checkers of the phase | 34 of 34 pass before and after the mutant harnesses. |
| G16 | The protected paths against the base `4d67b5ccc` | Only the accessor of decision 47 differs. No file is untracked under the protected paths, and Reified code holds no `0xF3`. |
| G17 | The release tests of each crate | Table 175 |
| Release builds | `cargo build --release -p node`, without and with `rholang/chromadb` | Both succeed, in 125 s and 264 s. |
| Z3 | The three scripts of `formal/z3/reified_rspaces` | 12, 10 and 17 checks pass. |
| Sage and receipt | `similarity_metrics.sage` and `numeric_reference_receipt.py` | 182 of 182 cases agree, 200 random cases satisfy the metric laws, and the reference vectors are unchanged. |
| Mutants | The five harnesses of P6 and `p7-mutants.py` | Table 176 |
| Live leg | `scripts/verify-reified/chroma-live.sh` with the pinned server | 3 passed |

G17 and the release builds ran in an export of the tree under `target/`, with their own target directory.
A sha256 manifest showed that each of the 5,025 tracked files of the export equals its file in the worktree.

*Table 175. The release tests of each crate (G17).*

| Crate | Passed | Failed | Ignored | Seconds |
|---|---|---|---|---|
| `rspace++` | 853 | 0 | 7 | 153 |
| `rholang` | 4,217 | 0 | 6 | 1,268 |
| `casper` | 1,505 | 3 | 14 | 1,293 |
| `models` | 466 | 0 | 0 | 49 |
| `crypto` | 121 | 0 | 0 | 18 |
| `shared` | 142 | 0 | 0 | 17 |
| `graphz` | 48 | 0 | 0 | 6 |
| `block-storage` | 165 | 0 | 0 | 19 |
| `comm` | 401 | 0 | 0 | 57 |
| `node` | 260 | 0 | 0 | 259 |
| Total | 8,178 | 3 | 27 | |

The three failures of `casper` are the three failures of the base `4d67b5ccc` that section [26.2](#262-the-release-regression) lists, with the same panic sites and values.
The `rholang` crate has 119 more release tests than in P6, and every one of them passes.

*Table 176. The mutant harnesses in the gate set.*

| Harness | Mutants | Fail tests | Stale | Seconds |
|---|---|---|---|---|
| `tensor-mutants.py` | 6 | 6 | 0 | 462 |
| `vectordb-mutants.py` | 14 | 14 | 0 | 1,652 |
| `vector-ops-mutants.py` | 8 | 8 | 0 | 593 |
| `vectordb-services-mutants.py` | 12 | 12 | 0 | 1,639 |
| `mirror-mutants.py` | 34 | 34 | 0 | 3,411 |
| `p7-mutants.py`, in the gate | 11 | 9 | 2 | 725 |
| `p7-mutants.py`, after the anchor fix | 11 | 11 | 0 | 777 |

### 32.6 Three gate findings

The gate found three defects of the step-6 commits. Each fix is a new commit, and each one keeps the replaced text in a comment where the code has one.

1. Clippy with `-D warnings` rejected a loop over one element (`single_element_loop`) in `pattern_enforcement_qualifiers_fail_closed`. Step 1 left that loop when `temp` left the list of qualifiers. The commit `39d8ffed2` binds the qualifier in a block, and the first worktree run restarted on that commit.
2. Six citations of `reified_pattern_enforcement.rs` in this dossier kept their line numbers from before step 6. The remap of `c12075761` started from `225acc8d4`, and the citation rule checks only the line ranges that exist in the file. The commit `097faf179` maps the citations directly from the base of each line. A check of every modified Rust file from `96445e07b` finds no other stale citation.
3. Two mutants of `p7-mutants.py` were stale: `sweep-skipped-on-err` and `dangling-check-removed`. The formatting of `c12075761` split the lines that their anchors name. The harness refuses a stale mutant, so it reported `FAIL=2`. The anchors now name the formatted lines, each anchor occurs once in its file, and the re-run reports `PASS=11 FAIL=0 restored=True`.

### 32.7 Running the step-6 checks

To run the checks of step 6, do these steps from the repository root:

1. Run `cargo test -p rholang --test reified_pattern_enforcement`.
2. Run `cargo test -p rholang --lib reified_sweep`.
3. Run `python3 scripts/verify-reified/p7-mutants.py`, which must report `FAIL=0` and `restored=True`.
4. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P7`.
5. Run the gate scripts of section 32.5.

## 33. Phase P8: the spaces of user agents

Phase P8 implements user agent-backed spaces ([decision 77](decision-register.md#decision-77), design v2).
A program names a user agent in a `use` block or in an annotation `new x : a`.
The node then translates the names, sends and receives of the space into calls on the agent.
The phase has six steps:

1. Step 1 (W1, W5): the routes and use-contexts of user agents, and the write rule of an agent reference. It also adds the matcher state codec, `MATCHER_OP` and the sink.
2. Step 2 (W2, W7): the call of a send, and the R7 replies to agent-minted names.
3. Step 3 (W3, W6): the translation of a receive, and the native `consume` of a handle.
4. Step 4 (W4): the translation of `new`.
5. Step 5 (W8): the reference agent and the conformance kit.
6. Step 6 (W9): the model `AgentSpaces.tla`, the maps and the documents.

### 33.1 The headlines

*Table 177. The headlines of phase P8 and their property tests.*

| Id | Headline | Statement | Property tests |
|---|---|---|---|
| A1 | `agent_ref_requires_write_flag` (`SpaceRefs.v:1286`) | A use block enters the context of an agent only when the reference has a call channel under the bundle rule of `eval_send` (AG-4). | `prop_agent_ref_requires_write_flag` |
| A2 | `r7_agent_reply_bundle_exact` (`SpaceRefs.v:999`) | The R7 backend calls the agent for exactly the bundle with both flags around an agent-tagged tuple (R7A-1). | `prop_r7_agent_reply_bundle_exact` |
| A3 | `offsets_partition` (`AgentTranslation.v:226`) | The binder ranges of the binds partition the binder positions of the receive (TR-3). | `prop_offsets_partition` |
| A4 | `env_keys_disjoint_union` (`AgentTranslation.v:324`) | The env keys of the binds are disjoint, and their union is the key set of the body pattern (MO-3, TR-6). | `prop_env_keys_disjoint_union` |
| A5 | `body_equivalence` (`AgentTranslation.v:401`) | The body receive binds the values that the native receive binds, in binder order (TR-6). | `prop_body_equivalence` |
| A6 | `guard_fold_sound` (`AgentTranslation.v:596`) | A guard over one bind goes to that matcher, and the join fires exactly when the native guarded join fires (TR-4). | `prop_guard_placement`, `prop_guard_fold_sound` |
| A7 | `matcher_sound_complete` (`AgentTranslation.v:650`) | A matcher replies exactly on a spatial match with a passing guard (MO-3). | `prop_matcher_sound_complete` |
| A8 | `matcher_state_roundtrip` (`AgentTranslation.v:783`) | The codec of a matcher state is exact (TR-5, MO-2). | `prop_matcher_state_roundtrip` |
| A9 | `tag_untag_id` (`SpaceRefs.v:1055`) | An agent-minted name unbundles to its tuple, which routes to its agent with its raw channel under every context (TN-3). | `prop_tag_untag_id` |
| A10 | `resume_binds_innermost` (`AgentTranslation.v:914`) | The resume term of a translated `new` binds every binder in its order (TN-3). | `prop_resume_binds_innermost` |
| A11 | `RoutingIsolation` (`AgentSpaces.tla`) | Under every context, the names of a space route to that space, and no call of an agent carries a name of another space. | `prop_routes_follow_the_owner_of_the_channel` |
| A12 | `SystemChannelsDefault` (`AgentSpaces.tla`) | Under every context, system channels, default objects and unforgeable names route to the default space. | `prop_routes_follow_the_owner_of_the_channel` |
| A13 | `JoinSameSpace` (`AgentSpaces.tla`) | A receive aborts with `CrossSpaceJoin` exactly when its binds route to two spaces. | `prop_receive_joins_one_space` |
| A14 | `HandleUnwrapExact` (`AgentSpaces.tla`) | A reference names a space exactly when it is bare or under one bundle with the write flag. | `prop_space_ref_unwraps_one_bundle` |
| A15 | `ReplayEquivalence` (`AgentSpaces.tla`) | The replay of the call log gives the state of the agent, its sends and the runs of each body. | `prop_agent_space_replay_reproduces_play` |
| A16 | `BodyAtMostOnceLinear` (`AgentSpaces.tla`) | The body of a linear receive runs at most once, also when the agent sends to it again. | `prop_linear_body_runs_at_most_once` |
| A17 | `NoMatchRemains` (`AgentSpaces.tla`) | The reference agent keeps no stored consume whose matchers accept distinct stored messages (ASO-1). | `prop_reference_agent_keeps_no_pending_match` |

The invariant map `formal/reified-rspaces-invariant-map.json` maps the 17 headlines to 17 properties.
The model map `formal/reified-rspaces-model-map-p8.json` maps the Rust items of the phase to the headlines.
The Rocq gate counts 297 closed headlines, with the three of `SpaceRefs.v` and the seven of `AgentTranslation.v` of this phase.

### 33.2 The model of agent spaces

`AgentSpaces.tla` models routing under agent contexts, joins, space references, the reference agent, the body receives and replay.
Its dynamic part runs the operations that route to the agent A1.
They are sends, receives with one or two binds, and repeated sends of a misbehaving agent to a body.
The agent runs the algorithm of the reference agent, in the operators `Offer`, `Drain` and `Find`.
Each consume call opens a body receive, which is linear for `"<-"` and `"<<-"` and persistent for `"<="`.
Replay folds the operator `Apply` over the call log, from the initial state of the agent.

*Table 178. The configurations of `AgentSpaces.tla`.*

| Configuration | Constants | Result |
|---|---|---|
| `MC_AgentSpaces.cfg` | `SystemRoutesDefault = TRUE`, `AgentTriesStored = TRUE`, `MaxSteps = 3` | The seven invariants hold on 277,945 distinct states, at the depth 4. |
| `SystemRouteUnsafe.cfg` | `SystemRoutesDefault = FALSE` | It refutes exactly `SystemChannelsDefault`. Without that invariant, the others hold on 2,367,673 distinct states. |
| `FaultyAgentUnsafe.cfg` | `AgentTriesStored = FALSE` | It refutes exactly `NoMatchRemains`, at the depth 3. Without that invariant, `ReplayEquivalence` and the others hold on 277,945 distinct states. |

The faulty agent stores each consume without a try on the stored messages.
So it breaks the semantics of its space, while replay still gives the state of play.
The model has no Apalache configuration, because this dossier claims no inductive invariant for it.

### 33.3 The negative controls

*Table 179. The Rocq negative controls of phase P8 (`scripts/verify-reified/rocq-negative-controls.py`).*

| Control | Module | Mutation | Expected failures |
|---|---|---|---|
| `sr-agent-route-drops-parts` | `SpaceRefs.v` | An agent-tagged channel routes to an agent without the parts of its tag (R4). | `route_total_deterministic`, `route_rules` |
| `sr-forged-ignores-agent-context` | `SpaceRefs.v` | A forged channel inside the use block of an agent routes to the default space (R5, AG-1). | `route_total_deterministic`, `route_rules` |
| `sr-agent-ignores-write-flag` | `SpaceRefs.v` | A use block enters the context of an agent whose reference has no call channel (AG-4). | `use_wrapper_restores_ctx`, `agent_ref_requires_write_flag` |
| `sr-call-channel-ignores-write-flag` | `SpaceRefs.v` | The call channel of a bundle without the write flag is its body (AG-4). | `use_wrapper_restores_ctx`, `agent_ref_requires_write_flag` |
| `sr-r7a-ignores-read-flag` | `SpaceRefs.v` | The R7 backend calls the agent of a write-only bundle (R7A-1). | `r7_agent_reply_bundle_exact` |
| `sr-r7a-skips-agent-check` | `SpaceRefs.v` | The R7 backend calls an agent for a bundle whose body has no agent tag (R7A-1). | `r7_agent_reply_bundle_exact` |
| `sr-r7a-dropped` | `SpaceRefs.v` | The R7 backend sends the bundle of an agent-minted name to the default space (R7A-1). | `r7_route_ignores_ctx`, `r7_agent_reply_bundle_exact` |
| `at-offsets-skip-count` | `AgentTranslation.v` | The offset of a bind does not add the free count of the bind before it (TR-3). | `offsets_from_nth`, `offsets_partition` |
| `at-env-key-off-by-one` | `AgentTranslation.v` | The env of a bind starts one key after the offset of the bind (MO-3). | `env_of_keys` and five later lemmas, up to `body_equivalence` |
| `at-guard-wrong-bind` | `AgentTranslation.v` | A guard with one owner bind goes to bind 0 (TR-4). | `place_guard_owner`, `guard_fold_sound` |
| `at-matcher-skips-guard` | `AgentTranslation.v` | The matcher replies the env without the guard check (MO-3). | `matcher_sound_complete` |
| `at-decoder-not-strict` | `AgentTranslation.v` | The decoder of a matcher state accepts bytes that are not the encoding of the state (MO-2). | `matcher_state_roundtrip` |
| `at-body-binds-wrong-key` | `AgentTranslation.v` | The body binds the binder g to the value at the key g + 1 (TR-6). | `body_equivalence` |
| `sr-query-agent-drops-query` | `SpaceRefs.v` | A receive with a query on a user agent is translated and drops the query (TR-2). | `query_bind_routes_its_channel` |
| `at-resume-order-reversed` | `AgentTranslation.v` | The agent binder of rank i reads `BoundVar(i)` instead of `BoundVar(m - 1 - i)` (TN-3). | `targets_from_eval`, `resume_binds_innermost` |
| `sr-minted-name-write-only` | `SpaceRefs.v` | An agent-minted name is a bundle without the read flag (TN-3). | `tag_untag_id` |

The two Unsafe configurations of Table 178 are the controls of the model.
The conformance kit has its own control: a faulty agent that the kit rejects at the exact step (section [33.5](#335-the-reference-agent-and-the-conformance-kit)).

### 33.4 The native suites

*Table 180. The tests of phase P8.*

| File | Tests | Content |
|---|---|---|
| `rholang/tests/reified_p8_props.rs` | 10 properties | The pure properties of A1 to A4, A6, A8 to A12 and A14. |
| `rholang/tests/reified_user_agents.rs` | 26 tests, 6 of them properties | The translation of each operation in native play with native replay certification, the error codes, the decode limit of TR-5, and the properties of A5 to A7, A13, A15 and A16. |
| `rholang/tests/reified_agent_conformance.rs` | 11 tests, 1 of them a property | The conformance kit, its negative control, the run of the example, and the property of A17. |
| The library tests of `reified/user_agent.rs` | 13 | The matcher state codec, the matcher process and its metering, the sink, and the call of a send. |
| The P8 library tests of `reified/reducer_hooks.rs` | 12 | The calls of a send, a receive and a `new`, the joins and mixes, the guard placement, the arrows, and the fail-closed cases. |

Every native test plays at the offered funded v6 limits and certifies through its committed evidence, as proposer self-certification and validator replay do.

### 33.5 The reference agent and the conformance kit

The reference agent `examples/reified_rspaces/agent_hashmap_bag.rho` is an agent of the Agents FIPS.
[Chapter 21](../../rholang/21-reified-spaces.md#writing-your-own-space) explains its code, and section 12 of the [agent API](agent-api.md#12-user-agent-backed-spaces) states its protocol.
The conformance kit runs eight cases against the reference agent and against a wrapper over a native handle.
Each case is a sequence of deploys, and the kit compares all outputs after each deploy.
So a match that stays pending after a step fails the case (ASO-1).

The negative control is a faulty agent whose `consume` stores each receive without a try.
The kit fails at the step that leaves its match pending.

### 33.6 The FIPS clauses of user agents

Table 181 gives the rows of the clauses of user agents for the FIPS matrix of P10 ([FIPS-RRS](#ref-fips-rrs)).
The FIPS writes a matcher reply as `None` or `Some(env)`. The node writes it as `(false, Nil)` or `(true, env)`, the Rholang form of an optional value.

*Table 181. The FIPS clauses of user agent-backed spaces, with the lines of `Reifying RSpaces.md`.*

| Clause | Lines | Code | Formal evidence | Tests | Documents |
|---|---|---|---|---|---|
| After `produce` or `consume` completes, no data matches a waiting continuation, in any generalization. | 98 to 108 | The reference agent | The TLA+ invariant `NoMatchRemains` (A17) | `prop_reference_agent_keeps_no_pending_match`, the conformance kit | [Agent API 12.3](agent-api.md#123-the-obligations-of-the-agent) (ASO-1) |
| Any agent that implements the correct behavioral type can be used as an RSpace. | 111 | The agent hooks of `reified/reducer_hooks.rs` and the translations of `reified/user_agent.rs` | A3 to A17 | `rholang/tests/reified_user_agents.rs`, the conformance kit | [Agent API 12](agent-api.md#12-user-agent-backed-spaces) |
| Any RSpace can be reified into an agent. | 111 | The handle methods of `reified/handle.rs`, with `consume` of W6 | `matcher_state_roundtrip` (A8) | `agent_wrapper_forwards_to_native`, the native wrapper of the kit | [Agent API 5](agent-api.md#5-handle-methods) |
| The constructor of an agent takes a qualifier, a theory and more arguments, and it may abort. | 116 to 122 | User code: the node translates no constructor. The reference agent takes the qualifier `"default"` and no theory. | None | `reference_agent_example_runs` | [Chapter 21](../../rholang/21-reified-spaces.md#writing-your-own-space) |
| `gensym` returns a name. | 124 to 126 | `translate_new` | `tag_untag_id` (A9), `resume_binds_innermost` (A10) | `user_agent_new_binding_order_matches_native`, `agent_gensym_calls_have_distinct_states` | Agent API 12.1 |
| `produce(channel, process)` implements a send. | 128 to 131 | `produce_call` | The TLA+ invariant `RoutingIsolation` (A11) | `user_agent_send_calls_the_agent`, `produce_call_builds_the_call_of_a_send` | Agent API 12.1 |
| `consume(listMatcherChannel, arrowType, body)` implements a receive on a join, with matchers that return `None` or `Some(env)`. | 132 to 143 | `translate_receive`, `MatcherProcess` | A3 to A8, the TLA+ invariants `JoinSameSpace` (A13) and `BodyAtMostOnceLinear` (A16) | `user_agent_produce_consume_roundtrip`, `prop_matcher_sound_complete`, `prop_body_equivalence` | Agent API 2 and 12.2 |
| Developers can also write their own spaces. | 151 | `examples/reified_rspaces/agent_hashmap_bag.rho` | None | The conformance kit | [Chapter 21](../../rholang/21-reified-spaces.md#writing-your-own-space) |

### 33.7 Measurements

**The decode limit of a matcher state.** The state of a matcher holds the pattern of its bind, and prost decodes at most 100 levels of nesting.
A pattern of 30 nested lists aborts with `AgentPatternTooDeep`, and a pattern of 29 nested lists translates (`user_agent_errors_pattern_too_deep`).
In the debug profile, a tokio worker overflows its stack at 36 nested lists for a native receive.
For an agent receive, it overflows at 40. This limit is older than P8.

**The replay cost of an agent.** Before [decision 89](decision-register.md#decision-89) removed host-work metering, native replay charged much more host work than native play for programs with stored contracts ([decision 79](decision-register.md#decision-79)).
One call of a small stored contract cost 1.0 M VerificationBytes in play and 62.6 M in replay, and the v6 limit was 268.4 M.
The reference agent makes few calls for each operation, so every step of the kit certifies at the v6 limits.

A persistent consume that drains two stored messages in one deploy needs 282.1 M in replay.
So the kit fires such a consume on one stored message in each deploy.
The property of A17 generates only scenarios in which each step fires at most once, for the same reason.

### 33.8 Running the checks

To run the checks of phase P8, do these steps from the repository root:

1. Run `cargo test -p rholang --test reified_p8_props --test reified_user_agents --test reified_agent_conformance`.
2. Run `cargo test -p rholang --lib reified`.
3. Run `python3 scripts/verify-reified/check-invariant-map.py --phase P8`.
4. Run `python3 scripts/verify-reified/check-model-map.py --map formal/reified-rspaces-model-map-p8.json`.
5. Run `scripts/check-reified-rspaces-proofs.sh` and `scripts/check-reified-rspaces-tla-invariants.sh`.

### 33.9 The full gate set

The gate set ran on the candidate `17fb2ad05`, the commit of step 6.
Every leg ran on that commit, so the formal results and the test results hold for one tree.

*Table 182. The legs of the full gate set of P8.*

| Leg | Check | Result |
|---|---|---|
| Format and lint | `cargo fmt --all -- --check`, and `cargo clippy` with `-D warnings` in the three configurations of Table 138 | pass |
| G1 | `cargo check --workspace --all-targets`, and `cargo check -p node --all-targets --features rholang/chromadb` | 0 warnings |
| G2 to G6 | The `rholang` library and the 52 suites `rholang/tests/reified_*.rs` | 3,406 passed, 0 failed, 3 ignored |
| G2 to G6 | Every `rspace_plus_plus` test | 853 passed, 0 failed, 7 ignored |
| G2 to G6 | The `models` suites `reified_encoding` and `space_factory_urn` | 17 passed, 0 failed |
| G7 | I-14: the two empty-state-hash tests of `casper` | 2 passed |
| G8 | `scripts/check-reified-rspaces-proofs.sh` | `PASS=125 FAIL=0 SKIP=0`, 297 closed headlines, 441 negative checks |
| G9 | `scripts/check-reified-rspaces-tla-invariants.sh` with 4 TLC workers | `PASS=462 FAIL=0 SKIP=0`. The largest model check explores 44,207,717 distinct states. |
| G10 to G15 | The 38 checkers of the phase | 38 of 38 pass before and after the mutant harnesses. |
| G16 | The protected paths against the base `4d67b5ccc` | Only the accessor of [decision 47](decision-register.md#decision-47) and the test edit of [decision 78](decision-register.md#decision-78) differ. No file is untracked under the protected paths, and Reified code holds no `0xF3`. |
| G17 | The release tests of each crate | Table 183 |
| Release builds | `cargo build --release -p node`, without and with `rholang/chromadb` | Both succeed, in 177 s and 412 s. |
| Z3 | The three scripts of `formal/z3/reified_rspaces` | 12, 10 and 17 checks pass. |
| Sage and receipt | `similarity_metrics.sage` and `numeric_reference_receipt.py` | 182 of 182 cases agree, 200 random cases satisfy the metric laws, and the reference vectors are unchanged. |
| Mutants | The five harnesses of P6 and `p7-mutants.py` | Table 184 |
| Live leg | `scripts/verify-reified/chroma-live.sh` with the pinned server | 3 passed |

G17 and the release builds ran in an export of the tree under `target/`, with their own target directory.
A sha256 manifest showed that each of the 5,039 tracked files of the export equals its file in the worktree.

*Table 183. The release tests of each crate (G17).*

| Crate | Passed | Failed | Ignored | Seconds |
|---|---|---|---|---|
| `rspace++`, in the gate | 657 | 1 | 7 | 137 |
| `rspace++`, first full re-run | 852 | 1 | 7 | 159 |
| `rspace++`, second full re-run | 853 | 0 | 7 | 21 |
| `rholang` | 4,289 | 0 | 6 | 1,307 |
| `casper` | 1,505 | 3 | 14 | 1,394 |
| `models` | 466 | 0 | 0 | 49 |
| `crypto` | 121 | 0 | 0 | 17 |
| `shared` | 142 | 0 | 0 | 20 |
| `graphz` | 48 | 0 | 0 | 6 |
| `block-storage` | 165 | 0 | 0 | 19 |
| `comm` | 401 | 0 | 0 | 64 |
| `node` | 260 | 0 | 0 | 274 |
| Total, with the second full re-run of `rspace++` | 8,250 | 3 | 27 | |

The three failures of `casper` are the three failures of the base `4d67b5ccc` that section [26.2](#262-the-release-regression) lists, with the same panic sites and values.
The `rholang` crate has 72 more release tests than in P7, and every one of them passes.
Section 33.10 explains the failure of `rspace++` and the two re-runs.

*Table 184. The mutant harnesses in the gate set.*

| Harness | Mutants | Fail tests | Stale | Seconds |
|---|---|---|---|---|
| `tensor-mutants.py` | 6 | 6 | 0 | 483 |
| `vectordb-mutants.py` | 14 | 14 | 0 | 1,632 |
| `vector-ops-mutants.py` | 8 | 8 | 0 | 616 |
| `vectordb-services-mutants.py` | 12 | 12 | 0 | 1,653 |
| `mirror-mutants.py` | 34 | 34 | 0 | 3,459 |
| `p7-mutants.py` | 11 | 11 | 0 | 885 |

Each harness restored its sources.
After the gate set, the worktree held only the uncommitted `Cargo.toml` and `Cargo.lock`.

### 33.10 A gate finding: a wall-clock bound of the base

In the gate, one release test of `rspace++` failed.
The test `soft_checkpoint_cost_does_not_scale_with_accumulated_store_size` measures the mean time of a soft checkpoint with 100 and with 10,000 stored records (`rspace++/tests/concurrent_rspace_test.rs:377-432`).
It requires that the ratio of the two times is less than 8.
In the binary of `rspace++/tests/mod.rs`, the gate measured 69.7 µs and 682.6 µs, which is a ratio of 9.8.
In the same run and on the same build, the test passed in its own binary, `rspace++/tests/concurrent_rspace_test.rs`.
`cargo test` stops at the first binary that fails, so the 195 tests of 8 later binaries did not run in the gate.

The test and the code that it measures are the same as in the base `4d67b5ccc` and in P7.
P8 changes no file of `rspace++`, and the build inputs of `rspace++` have the same hashes as in the export of P7.
Since the base, the campaign adds only new files and one-line `mod` declarations to `rspace++`.
The files `hot_store.rs`, `tests/mod.rs` and `tests/concurrent_rspace_test.rs` are unchanged.
The release leg of `rspace++` passed in P7 (Table 175).

The first hypothesis was that the load on the host slowed one measurement, and that the checkpoint did not become slower.
During the re-runs, the tests of another session in another worktree kept the load average between 12 and 28 on the 64 cores.
The second hypothesis was that a compile in the same `systemd-run` scope just before the tests causes the slow measurement.
Table 185 gives the 22 runs of the test that print their times, all on the build of the gate.
Arms A and B of the table refute the second hypothesis: both arms pass, and one run of arm B has a ratio of 4.2.

*Table 185. The runs of the wall-clock test on the build of the gate.*

| Run | Runs | Failed | Ratio | Time with 10,000 records |
|---|---|---|---|---|
| The gate: `cargo test --release` after the compile | 1 | 1 | 9.8 | 682.6 µs |
| The test alone, as a direct call of the binary | 10 | 0 | 0.3 to 1.0 | 68.3 µs to 70.2 µs |
| The binary of `tests/mod.rs`, as a direct call | 3 | 0 | 1.0 to 1.3 | 70.1 µs to 88.4 µs |
| The first full re-run: `cargo test --release --no-fail-fast` after a compile | 1 | 1 | 8.3 | 580.5 µs |
| `cargo test --release --test mod` with no compile | 3 | 0 | 1.0 | 69.5 µs to 74.3 µs |
| Arm A: compile and test in one scope | 2 | 0 | 0.9 to 1.0 | 69.0 µs to 79.2 µs |
| Arm B: compile in one scope, and test in another scope | 2 | 0 | 1.0 to 4.2 | 71.0 µs to 282.4 µs |

The second full re-run had no compile before it, and it passed all 853 tests in 21 s.
The test harness captures the output of a test that passes, so that run shows no times.

On one build, the ratio goes from 0.3 to 9.8, and a single slow measurement of either store size causes the spread.
In run 4 of the direct calls, the store with 100 records took 252.6 µs, so the ratio fell to 0.3.
So the bound of 8 depends on the load of the host, not on the code of the candidate.
The test belongs to the base, and the campaign does not change it ([decision 70](decision-register.md#decision-70)).
Table 183 counts the second full re-run, and it also gives the two runs that failed.

## 34. Phase P9: consensus integration

Phase P9 tests spaces where consensus meets them ([decision 80](decision-register.md#decision-80), design v2).
Its subjects are the replay and the merge of spaces across blocks, the event coverage of space writes, and Casper's proposal, validation and merge.
The phase adds no Reified feature.
Its suites found two defects of Reified code, and the phase fixes them.
They are the authority of an allocation job (section 34.3.1) and the charge of the SQ-2 check (section 34.4.1).
It has nine steps:

1. Step 0: the backport of the DR-119 fix of bug 11004 ([decision 81](decision-register.md#decision-81)). [Decision 84](decision-register.md#decision-84) reverts it (section 34.10).
2. Step 1: the probes of N4, the inventory of the legacy tests, and the shared test support.
3. Step 2: N1, N9, the merge of spaces across blocks, and the event coverage.
4. Step 3: N2 and the replay of spaces across blocks.
5. Step 4: the export and the import of space state.
6. Step 5: N4, the suite of Casper's proposal, validation and merge.
7. Step 6: N7, the loom models.
8. Step 7: the ledger of the legacy tests.
9. Step 8: the formal models, the maps, the documents and the full gate set.

### 34.1 Step 0: the DR-119 backport

*Reverted by [decision 84](decision-register.md#decision-84) (section 34.10).* This section records the backport as it was made.

Before the backport, `SystemVault.rho` took one global lock for every settlement that moves a cost cursor.
A paid offered deploy always moves a cursor, so two sibling blocks with paid offered deploys always conflicted in the vault.
The fix of feature/cost-accounted-rho, commit `7ab849b56` (DR-119 of that branch), takes one creation lock for each bucket of a cursor scope.
An existing cursor takes no lock, so settlements on different scopes compose in a merge.
N4 needs this fix to merge two sibling blocks with spaces at the Casper level.

*Table 186. The files of the backport.*

| Group | Files | Treatment |
|---|---|---|
| The fix | `casper/src/main/resources/SystemVault.rho` | Byte-identical to `7ab849b56` |
| Tests | `policy_snapshot/tests.rs`, `cost_vault_settlement_test.rs` | Byte-identical. They add one test each. |
| Formal models | `CostCursorBuckets.v`, and the 15 TLA files of `FeeCursorBranchMerge` and `FeeCursorCells` | Byte-identical |
| Design note | `cost-accounting-impl/rotating-monetary-allocation.md` | Byte-identical |
| Gate scripts | `check-cost-accounted-rho-proofs.sh`, `check-cost-accounted-rho-tla-invariants.sh`, `check-tlc-source-binding.sh` | Adapted: the module in the `Require` line, its 10 headline queries, the 4 refuted controls, and the identity check of the 13 cursor configurations |
| Documents | `_CoqProject`, `PROOF_ARTIFACTS.md`, the 8 scale claims of `cost-accounted-rho-verification.md`, the row E2E-037, and the record DR-119 | Adapted. The scale claims are 262 modules, 95,821 lines and 5,028 proof terms. |
| Not ported | Two `batch2` specs, and `offered_funded_api_test.rs` | The `batch2` changes undo a workaround that this tree never received. The offered API tests depend on test code of DR-115 and DR-120. |

The 20 byte-identical files equal their versions at `7ab849b56` by a byte comparison.
They had no change between the base `4d67b5ccc` and the parent of `7ab849b56`.
No later commit of that branch amends DR-119.

*Table 187. The gates of step 0.*

| Gate | Result |
|---|---|
| `cargo test -p casper --lib policy_snapshot` | 9 passed, 0 failed |
| `COST_ACCOUNTING_ONLY=1 scripts/check-cost-accounted-rho-proofs.sh` | Passed: 262 modules, 2,900 closed assumption queries |
| `scripts/check-cost-accounted-rho-tla-invariants.sh --filter FeeCursor` | 25 passed, 0 failed, and 20 expected refutations |
| `cargo test --release -p casper --no-fail-fast` | 1,507 passed, 3 failed, 14 ignored |
| The footprint policy `p9`, the completeness phase `p9`, and the consensus checklist at the milestones `p8` and `p9` | 0 violations, 0 findings and 0 failures |

The three failures of `casper` are the failures of the base that section [26.2](#262-the-release-regression) lists.
The release suite holds the two new tests, and both I-14 tests pass with their unchanged constants.
The 256-case property of the settlement tests ran in the release suite, because its debug run was too slow.

The step has three findings:

1. The script `check-tlc-source-binding.sh` fails in this tree before the new block, because `formal/tlaplus/uptime` is absent since the base `4d67b5ccc`. The new cursor block, run alone, finds 13 configurations with 13 distinct identities. The rest of the script belongs to its owner ([decision 70](decision-register.md#decision-70)).
2. The record DR-119 cited `interpreter_util.rs:1950-1961`, the lines of the branch. In this tree the same lines are `interpreter_util.rs:1934-1945`, and the record now cites them.
3. The audit `check-source-line-refs.sh` now checks 134 cited lines, not 132. The two new citations are in the record DR-119, and both match their source. The closure policy expects 134.

*Correction (P9 step 2).* The gate set of step 0 did not run the rholang suite.
A gate of that suite, `ordinary_source_normalization_unchanged` (item 22 of the consensus checklist), pins the base text of each ordinary source.
So it failed on the backported `SystemVault.rho`.
The repair captured the entry of that file again, in a clean export of `4d67b5ccc` with the backported file and the parser `02cef80`.
The other 191 entries of that capture equal the committed corpus, and the gate passes with the new entry.

### 34.2 Step 1: the probes, the legacy inventory and the shared support

Step 1 measures the facts that the designs of N4 and of the native suites need.
The probes are temporary test files, and the step does not commit them.
The step also moves the merge functions of the merge suites into the shared support, and it lists the tests of the legacy stack.

#### 34.2.1 The host work of one family in one deploy

The first part of probe R1 runs at the runtime level.
It plays each of the 24 family programs natively, at the phlo limit 8,000,000, and it certifies each play by native replay.
Each play and each replay has its own budget at the v6 host-work limits.
The fraction in Table 188 is the largest ratio of usage to limit over the 16 dimensions of host work.
In every row, that dimension is `VerificationBytes`.

*Table 188. The host work of one family program in one deploy, at the v6 limits.*

| Program | Play fraction | Replay fraction | Certified |
|---|---|---|---|
| The 6 `hashmap` families | 0.219 to 0.337 | 0.672 to 0.815 | All |
| The 6 `pathmap` families | 0.336 to 0.487 | 0.766 to 0.975 | All |
| The 6 `array` families | 0.309 to 0.443 | 0.790 to 0.950 | All |
| The 6 `vector` families | 0.287 to 0.421 | 0.762 to 0.921 | All |
| Two families in one deploy (`hashmap:bag` and `hashmap:queue`) | 0.546 | The replay reaches the limit | No |
| Four families in one deploy | Native play fails before a budget recording | None | No |

So a block deploy holds one family program at most.
Replay charges 2 to 3 times the host work of play, as [decision 79](decision-register.md#decision-79) records.
N4 therefore puts one family program, or a lighter program, in each deploy.
For the reference agent, the measurement of decision 79 applies.
Every step of the conformance kit fits the v6 limits, except a persistent consume that drains two stored messages in one deploy.

#### 34.2.2 The probes at the Casper level

The Casper probes run on the offered v6 genesis of the N4 support (`casper/tests/reified/support.rs`).
Each offer has the phlo limit 2,000,000, the exposure 5,000,000 and a time stamp from the clock.
The queue creation program creates a `hashmap:queue` space, stores three records and parks one waiter.
It keeps the handle and two names of the space on a public channel.
The touch program peeks at that channel and reads the config of the space.
Then it takes one record, sends a new record and fires the waiter.

*Table 189. The Casper probes of step 1.*

| Probe | Flow | Result |
|---|---|---|
| R1, second part | Node 0 proposes block A with the queue creation of payer 0. Node 1 accepts A. Node 1 and then node 0 try a touch deploy of payer 0. | Node 1 proposes nothing (`NoNewDeploys`). Node 0 proposes block B on A, and node 1 accepts B. |
| R2 | Node 0 proposes A. Node 1 proposes an empty block from genesis. Node 2 merges both, and node 0 then proposes a touch block. | The main parent of the merge block is the empty block. The merge rejects no deploy, and every node accepts the merge block and the touch block. |
| R6 | A space row of the journal of A gains a channel of a later host row. The predecessors are derived again, and the block is signed again. | Node 1 rejects the block in about 2 seconds, with "native replay has incomplete operations" or "native replay stalled". Both nodes then accept the original block. |
| R7 | After A, payer 2 offers four deploys to node 0. | A deploy that uses only its own records, and a send beside the stored record of payer 0, each get a block. A peek or a take of a record of payer 0 is quarantined. |
| R8a | Two payers with distinct cursor buckets each create a space in sibling blocks from genesis. Node 2 merges the siblings. | The merge rejects no deploy, and every node accepts the merge block. |
| R8b | As R8a, with one payer for both siblings. | The merge rejects one sibling. Node 0 then rejects the merge block. |

The probes show three facts of Casper.
[Decision 82](decision-register.md#decision-82) adapts N4 to them, and no Casper file changes.

1. The leader rule. While a parent branch holds unfinalized user deploys, only the sender of the newest such block includes offered deploys (`block_creator.rs:2759-2804, 3368-3417, 3913-3918`). Another proposer takes a fallback that counts only legacy deploys (`block_creator.rs:2941-3023`). So node 1 proposes nothing in R1.
2. The funding rule. A deploy that peeks or takes a record that another payer funded has no feasible signed assignment (`family_selection.rs:343`). The proposer quarantines it, as R7 shows.
3. Gap G6. The siblings of one payer conflict on its cost cursor, and the merge rejects one of them. The node that owns the rejected copy's block then fails with "offered-funded recovery requires an envelope buffer" (`interpreter_util.rs:2156`). DR-116 of feature/cost-accounted-rho closes this gap after the base.

#### 34.2.3 The shared support

The merge functions of `reified_merge_p5.rs` moved to `rholang/tests/support/merge.rs`, so that the P9 suites use the same code.
They are the merge index, the merged root, the readers of records and joins, and the two log filters.
The suite `reified_merge_p5` passes 29 tests before and after the move.

The step adds two parts that step 2 uses first:

- `support/coverage.rs` checks the merge-level event coverage of one deploy (design v2, amendment A4).
- `support/native.rs` gives each native play its pre-state root and the hashed keys of its hot-store snapshot. It held the helper `run_twice_assert_canonical_equal` of N9, which [decision 93](decision-register.md#decision-93) retires. It now holds `unordered_log`, the events of a log without their arrival order.

#### 34.2.4 The inventory of the legacy tests

The script `scripts/verify-reified/legacy-test-inventory.py` reads the legacy checkout.
It lists each test function that the commit range `5c0363d9..ff479042` adds.
A test is identified by its file, its module path in the file and its name.
The output is `test-vectors/legacy-test-inventory-ff479042.json`, with 1,181 tests in 73 files.
Of these tests, 891 are `#[test]` functions, 8 are `#[tokio::test]` functions and 282 are property tests.
The ledger of step 7 maps each of these tests to a port, a retarget or a drop with a named successor.

*Table 190. The gates of step 1.*

| Gate | Result |
|---|---|
| `cargo test --release -p rholang --test reified_merge_p5` | 29 passed, 0 failed |
| `cargo clippy -p rholang --test reified_merge_p5 -- -D warnings` | No warning |
| `rustfmt --check` of the changed test files | No difference |
| The 40 checkers of the campaign: the footprint policy `p9`, the consensus checklist, the completeness phases, the maps and the document lint | 40 passed |
| I-14: the two empty-state-hash tests of `runtime_spec.rs` in release | 2 passed, 0 failed |

### 34.3 Step 2: N1, N9, the merge across blocks and the event coverage

#### 34.3.1 The defect of the second allocation

The cross-block suite of step 2 found a defect of Reified code.
A second `new` inside a `use` block of an Array or a Vector space failed in native play with an incomplete budget recording.
The defect needs no branch.
Two such deploys on one chain fail at the second one, and one deploy with two nested `new`s fails at once.
A `gensym` call before or after such a `new` passes.

*Table 191. The experiments of the defect.*

| Hypothesis | Experiment | Result |
|---|---|---|
| A second allocation in a later deploy fails | Three serial deploys on one chain | Confirmed |
| Runtime state of the first deploy leaks | Each deploy on a restarted runtime at its root | Refuted: the second deploy still fails |
| The host-work budget rejects the deploy | Each deploy with 64 times the v6 limits | Refuted: the first deploy uses 1.76 % of `VerificationBytes`, and the second still fails |
| The trigger is the provenance of the allocator record | Eight sequences of `new`, `gensym`, peeks and nested `new`s, on Array and Vector spaces | A `new` fails exactly when it consumes an allocator record that a `new` produced |
| The recording check hides the root error | The same sequences in the legacy model | Confirmed: `a billable communication has no cost-authority wrapper` |

The mechanism has three parts:

1. `eval_send` stamps an empty process authority with the cost region of the deploy signature (`rholang/src/rust/interpreter/reduce.rs:2004-2005, 2021-2029`).
2. A root term and the body of a fired continuation evaluate with an empty authority (`reduce.rs:634`). So the authority of a process at its `new` is usually empty.
3. The job of a `new` took that authority as it was. So its consume and its new allocator record had no cost authority. A second job then made a COMM with an empty merged authority, which is not billable (`accounting/observation_construction.rs:56-58`).

The handle method `gensym` was correct, because it takes the authority of its call, which `eval_send` stamped.
The fix is in Reified code only: `ReducerCore::call_authority` derives the authority of a job as `eval_send` derives the authority of a send (`reified/reducer_hooks.rs:1099-1113`).
Rule AL-8 of the specification states the rule.
The regression test `space_native_allocations_keep_an_authority` runs on an Array and a Vector space.
It plays two deploys with one `new` each, and one deploy with two nested `new`s.
Native replay certifies each deploy, and each allocator record carries a cost authority.

#### 34.3.2 N1 and N9

Native replay keeps no event log, so N1 checks events through the trace binding (design v2, amendment A1).
The trace binding requires that the log of play is exactly the events of the journal rows, in preorder.
Replay authenticates each operation, and the completeness check requires every row.
So `assert_reproduces` is the event check of N1, and two negative controls show that the binding refuses a log in another order.
Each program forwards each delivery to the public channel `rrs-native-out`, so the post-state root witnesses the order of the deliveries.

*Table 192. The tests of `rholang/tests/reified_n1_replay.rs`.*

| Test | Property | Result |
|---|---|---|
| `n1_parked_wake_across_deploys_replay_equal` | Deploy 1 parks a waiter on a native bag space and a stored consume on the reference agent. Deploy 2 sends a value that matches neither, and deploy 3 wakes both. Each deploy certifies from its own pre-state. | Pass |
| `n1_failed_deploy_reverts_replay_equal` | A deploy commits a queue write through the handle, and then aborts with `CellOccupied`. Native replay reproduces the failure and the root of play. The block continues from the pre-state, as Casper settles a user failure (`settlement_root`), and the next deploy sees the pre-state. | Pass |
| `n1_k_comm_replay_equal` | A same-space join logs a COMM with more than one produce. A set retirement and a VectorDB list delivery over $`[D]`$ each log two COMMs with one produce each. Native replay reproduces each play. | Pass |
| `n1_trace_binding_rejects_swapped_events` | Negative control: the log of the join program with two adjacent distinct events swapped fails the trace binding. The log of play passes it. | Pass |
| `n1_trace_binding_rejects_permuted_comm` | Negative control: the log of the join program with the produce list of its COMM reversed fails the trace binding. | Pass |
| `n9_run_twice_assert_canonical_equal` | The test makes three runs on each racing runtime. Each run plays the 24 family programs on one chain and the six deploys of the conformance kit of the reference agent on another. Each deploy logs events and certifies from its own pre-state. Each family program delivers an allowed label set, and the kit delivers its outputs in order ([decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111)). | Pass |

Changed by [decision 93](decision-register.md#decision-93): racing evaluation gives each run its own logs, roots and costs, so N9 certifies each run and compares no two runs.
Before, two fresh native runtimes gave the same roots, outputs, event logs, evidence bytes, phlo and host work.
N9 compared host work only play against play ([decision 79](decision-register.md#decision-79)).

*Table 193. The other rows of N1 and their existing tests.*

| Row | Existing test |
|---|---|
| The space operations of the 24 families | `space_native_replay_equal_hashmap`, `_pathmap`, `_array` and `_vector` (`rholang/tests/reified_native_spaces.rs`) |
| The factory and the handle calls | `space_native_handle_calls_after_factory` (`reified_native_spaces.rs`) |
| The similarity queries of VectorDB | `space_native_vectordb_replay_equal` (`reified_native_spaces.rs`) |
| `temp` spaces | The native suites of P7 (`rholang/tests/reified_temp_seq.rs`) |
| `seq` spaces | The HashSet suite of P7 (`rholang/tests/reified_hashset.rs`) |

#### 34.3.3 The merge across blocks

The suite `rholang/tests/reified_cross_block_merge.rs` runs in native execution (design v2, amendment A6).
Block 1 creates a space and draws four names from it.
It stores a record, parks a persistent and a linear waiter, and writes and takes one record on the fourth name.
Two branches then play one deploy each on the root of block 1, as two sibling blocks do.
The rig builds the merge index of each branch as Casper does, and it computes the conflict-free merged state with the shared merge functions.
It does not reproduce Casper's rejection choice, dedup or edges between the deploys of one block (amendment A7).

*Table 194. The rows of the merge across blocks.*

| Test | Families | Result |
|---|---|---|
| `space_cross_block_merge_unordered_writes` | Bag, set and VectorDB | No conflict. The merged root equals the root of both serial orders. Block 3 takes the records of both branches, and the set holds one class. |
| `space_cross_block_merge_ordered_operations_race_on_the_counter` | Queue, stack, cell and priority queue | The branches race on the collection counter only (M-1), also when one branch takes its own record. Without the counter events they merge. |
| `space_cross_block_merge_persistent_waiter_fired_on_both_branches` | All seven | The ordered families race on the counter ([decision 31](decision-register.md#decision-31)). The unordered families merge, and block 3 fires the waiter again. |
| `space_cross_block_merge_linear_waiter_fired_on_both_branches` | All seven | Every family races on the waiter in merge check #1. The ordered families also race on the counter. |
| `space_cross_block_merge_new_in_use_races_on_the_allocator` | Array and Vector queues | The branches race on the allocator. Each branch makes the index name 4. Without the allocator events they merge. |
| `space_cross_block_merge_pathmap_writes_race_on_the_token` | PathMap bag | The branches race on the space token. Without the token events they merge. |
| `space_cross_block_merge_distinct_spaces` | Two queue spaces of block 1 | No conflict, and each branch touches only the counter of its own space. |
| `space_cross_block_merge_own_spaces` | A queue space of each branch | No conflict. The two spaces have distinct ids. |
| `space_cross_block_merge_agent_calls_race_on_its_state` | The reference agent | The branches race in merge check #1 on ordinary channels only, as two calls of a contract with a state cell do. |

In every row, each branch succeeds and delivers its values.
Its log touches the counter, the token or the allocator of its row, or no counter for an unordered family.
Its merge index holds its space events, and no mergeable channel of a deploy is a Reified channel (item 19 of the consensus checklist).

For a conflict-free row, block 3 runs on the merged root in a restarted runtime, and native replay reproduces it.
Block 3 on the root of a serial order certifies and delivers the same labels.
It gives the same root and phlo when it logs the events of block 3 on the merged root, in any order ([decision 93](decision-register.md#decision-93)).
For a conflict row, block 3 runs on the root of the left branch, and native replay reproduces it.

Changed by [decision 93](decision-register.md#decision-93) and [decision 89](decision-register.md#decision-89): block 3 races on both roots.
Before, block 3 on the root of a serial order gave the same root, phlo and host work.

Two test errors of the first run were corrected without a code change.
A persistent waiter takes no query in source text, so the VectorDB seed parks its persistent waiter without a query ([specification VD-3](specification.md#39-vectordb)).
Block 1 now makes the collection of the fourth name, so the ordered rows race on its collection counter.
Before, the first operation of each branch created that counter from the space counter.
So the branches raced on the space counter, as first operations do (M-1).

#### 34.3.4 Event coverage

Design v2 asks for the measurement R3 before the merge rows.
The check of amendment A4 merges the log of a deploy over its pre-state, and it requires the post-state root of the deploy ([event coverage](glossary.md#event-coverage)).
The test `space_event_coverage_debug_assert` runs it for these deploys:

- The 24 family programs with the qualifier `default`, and again with `temp`.
- The six HashSet families with `seq`.
- The five stored families of P7, with a creation deploy and a touch deploy each, on one chain.
- The six deploys of the conformance kit of the reference agent.

Every deploy of every row of section 34.3.3 also passes the check.
The check held for every deploy on its first run.
Its negative control, `space_event_coverage_names_dropped_channels`, drops the counter events of a queue branch and the token events of a PathMap branch.
The reproduction then fails, and the diagnostic names the dropped channel.
The check runs in every build profile, and the test name keeps the word of the plan.

#### 34.3.5 The gates of step 2

*Table 195. The gates of step 2.*

| Gate | Result |
|---|---|
| `cargo test --release -p rholang --no-fail-fast`, after the fix of section 34.3.1 | 4,306 passed, 1 failed and 6 ignored, in 91 test binaries. The one failure was the corpus gate of step 0 (section 34.1), which the repair of that section closes. |
| `cargo test --release -p rholang --test reified_source_normalization`, after the repair | 2 passed |
| `cargo test --release -p rholang --test reified_cross_block_merge` | 11 passed. The filter `space_cross_block_merge` of the tracker selects the 9 rows. |
| `cargo test --release -p rholang --test reified_n1_replay` | 6 passed |
| `cargo test --release -p rholang --test reified_native_spaces` | 16 passed, with the regression test of section 34.3.1 |
| `cargo clippy -p rholang --lib --tests -- -D warnings` | No warning |
| `rustfmt --check` of the changed and the new test files | No difference |
| The 40 checkers of the campaign, and the document lint | 40 passed |
| I-14: the two empty-state-hash tests of `runtime_spec.rs` in release | 2 passed |

### 34.4 Step 3: N2 and the replay across blocks

The suites of step 3 found one defect of Reified code: the charge of the SQ-2 check depended on the schedule.
Its fix landed first, in a commit of its own ([decision 83](decision-register.md#decision-83)).

#### 34.4.1 The schedule-dependent charge of the SQ-2 check

The parent of the replay suite compared the records of two plays of one deploy, and only the host work differed.
The deploy touched a stored `hashmap:bag` space and created a seq space in parallel.
Over 24 runs, play gave two host-work vectors, with 19 and 5 runs.
The second vector had 96 more `SearchStateBytes` and 6 more `VerificationOperations`.
The event logs, the evidence bytes, the phlo and the roots were equal.

*Table 196. The experiments of the defect.*

| Hypothesis | Experiment | Result |
|---|---|---|
| Concurrent tests in one process share caches | The test alone | Refuted: the vectors still differ |
| The variance needs a specific combination | The touch, a temp space and a seq space, alone and in pairs | Only a touch with a seq space varies |
| The seq claims (SQ-3) cause it | A touch with only the creation of a seq space | Refuted: the creation alone is enough |
| The SQ-2 check reads the book while the factory writes it | The touch inside the continuation of the creation | Confirmed: 24 of 24 runs give one vector, against 19 and 5 in parallel |

The mechanism has three parts:

1. The SQ-2 check of a send read the seq spaces of the book (`rholang/src/rust/interpreter/reified/runtime.rs:232-237`). It charged host work only when the set was not empty (`reified/seq.rs:94-113`).
2. Before the fix, the factory recorded a new seq space in its reduction participant, after the creation job.
3. Other participants of the same scheduling window read the book at the same time ([design N6](design.md#n6-scheduling)). So a send of that window was checked or not by timing.

The `SeqSent` verdict never varied, because a holder of a seq name follows the reply of the factory, and the reply follows the record.
P7 design v3 (VR-2) already put the record in the creation job, and the fix restores that place.
The finish closure of `GenericSpace::prepare_create` records an ephemeral space as the last step of the job (`spaces/generic.rs:5378-5379, 5475-5478`).
The scheduler ran no participant during a job, and each read of the book happened in a registered participant before its first dispatch.
So all reads of one scheduling window saw one book, in native play and in native replay, which ran under the same scheduler.
The factory keeps its reply after the job, so VR-2 still holds.

Changed by [decision 90](decision-register.md#decision-90) (DR-132): racing evaluation has no scheduling windows.
A send whose data can hold a seq name follows the creation of its space, because the name comes from the reply of the creation.

*Table 197. The tests of the fix.*

| Test | Property | Before the fix | After the fix |
|---|---|---|---|
| `prepare_create_records_ephemeral_spaces_after_commit` (`spaces/generic.rs`) | The book holds a seq or a temp space after the commit of its creation job, and not before. A durable space, a second creation and a config that names another space record nothing. | Fails: no record after the commit | Pass |
| `prop_seq_gate_constant_per_window` (`reified/runtime.rs`, 32 cases) | Two to four participants share one frontier with the creation job of a seq space, with generated sleeps. Every read before the frontier sees no seq space, and every read after it sees the new space. | Fails at the first case | Pass |
| `seq_scan_charge_is_schedule_independent` (`rholang/tests/reified_seq.rs`) | The touch of the probe beside a seq creation, and beside a seq creation with one `gensym`, 24 runs each on a fresh chain. Native replay certifies each run. Play gives one host-work vector for each shape. | Fails: 19, 4 and 1 runs, and 19 and 5 runs | Pass, and in five more runs of the test |

*Changed by [decision 89](decision-register.md#decision-89): DR-131 of the base removed host work. The test is now `seq_scan_is_schedule_independent`, and native replay certifies each run.*

*Table 198. The calibration of the test, before the fix (24 runs of each shape).*

| Shape | Play vectors | Replay vectors |
|---|---|---|
| A relay of sends beside a seq creation | 1 | 10 |
| A relay of temp names beside a second seq creation | 1 | 10 |
| A touch beside a seq creation, with a waiter body that sends nothing | 1 | 16 |
| The same touch beside two seq creations, with temp names in its data | 1 | 15 |
| A plain relay with no space | 1 | 11 |
| The touch of the probe beside a seq creation | 3 | not compared |
| The touch of the probe beside a seq creation and one `gensym` | 2 | not compared |

The first four shapes did not show the race in play at a measurable rate, so the test uses the two shapes of the probe.
Native replay gave many vectors for every shape, also for a plain relay with no space, in steps of 2 `VerificationOperations` and 130 `VerificationBytes`.
That variance is outside the campaign: it is the class of the cost-accounting record 9914 in pgmcp.
So the test compares play only, as N9 does (section 34.3.2), and it still certifies each play.
The logs are in `target/verification/reified-rspaces/p9/sq2/`.

The model `SpaceCoordination.tla` gains the invariant `ScanViewPerWindow`: two sends of one scheduling window read one book.
A job step ends a window, and a send records the book that it reads.
With the record in the creation job, TLC checks the safe configuration completely: 11,945 distinct states and no violation.

The new Unsafe control `RecordInWindowUnsafe` records the seq space in a window step after the job, as the code did before the fix.
TLC refutes exactly `ScanViewPerWindow` (2,358 distinct states, depth 5: a creation, a send, the record and a send).
Without that invariant, the control violates no other invariant (10,123 distinct states).
The four older controls still refute exactly their own invariants, and each passes its complement.
Retired by [decision 90](decision-register.md#decision-90) (DR-132): `ScanViewPerWindow`, with the scheduling windows, and no entry of the invariant map replaces it.
The test `prepare_create_records_ephemeral_spaces_after_commit` still checks that the creation job records an ephemeral space after its commit.

The second half of the first direction of decision 83 would run the check inside the ordered execution of each produce.
It adds no determinism to the fix, and the user kept it as the pgmcp follow-up `rrs-fu-sq2-scan-in-ordered-produce`.

*Table 199. The gates of the fix.*

| Gate | Result |
|---|---|
| `cargo test --release -p rholang --no-fail-fast` | 4,312 passed, 0 failed and 6 ignored, in 92 test binaries. The run includes the uncommitted suites of step 3, and `space_cross_block_replay` passes for the first time. |
| The three tests of Table 197, before the fix | Each fails, as Table 197 states |
| `seq_scan_charge_is_schedule_independent`, five more runs after the fix | 5 passed |
| TLC, `MC_SpaceCoordination.cfg` | 11,945 distinct states, no violation |
| `tlc-expect-violation.sh` on the five Unsafe controls of `SpaceCoordination.tla`, with and without `--complement` | 10 passed |
| `scripts/check-reified-rspaces-proofs.sh` (the comments of `VolatileSweep.v` and `SpaceFactory.v` changed) | PASS=125, FAIL=0, SKIP=0, and 441 negative checks |
| `cargo clippy -p rholang --lib --tests -- -D warnings` | No warning |
| `rustfmt --check` of the changed Rust files | No difference |
| The 40 checkers of the campaign, and the document lint | 40 passed |
| I-14: the two empty-state-hash tests of `runtime_spec.rs` in release | 2 passed |

#### 34.4.2 N2: another process certifies each record

N2 checks that another process accepts the result of each deploy (design v2, amendment A14).
The test `n2_cross_process_post_state_equal` (`rholang/tests/reified_cross_process.rs`) starts its own binary once for each racing runtime, as the children `n2-0`, `n2-2` and `n2-8` ([decision 111](decision-register.md#decision-111)).
Each child plays the deploy set in a fresh process over an in-memory store, and it writes one record for each deploy.

A record holds the roots of the pre-state and the post-state, the outputs and the event log.
It also holds the evidence bytes and the phlo of play.
The parent certifies each record from the empty root in its own process ([decision 93](decision-register.md#decision-93)).

Changed by [decision 93](decision-register.md#decision-93), [decision 111](decision-register.md#decision-111) and [decision 89](decision-register.md#decision-89): racing evaluation gives two runs other records, so the parent certifies the records of each child.
Before, the children `n2-a` and `n2-b` and two runs of the parent gave equal records for each deploy.
A record also held the host work of play, which DR-131 of the base removed.

*Table 200. The deploy set of N2.*

| Part | Deploys |
|---|---|
| The 24 family programs with the qualifier `default` | 24 |
| The same programs with `temp` | 24 |
| A VectorDB program on `hashmap` and on `vector`, with a list query and a waiter with a threshold | 2 |
| The six HashSet families with `seq` | 6 |
| The conformance kit of the reference agent | 6 |
| Total | 62 |

The role of a child names its racing runtime, so each racing runtime has its own child ([decision 111](decision-register.md#decision-111)).
The parent keeps the standard output of each child, so no test-harness line of a child reaches the output of the parent (`rholang/tests/support/process.rs`).

Changed by [decision 111](decision-register.md#decision-111) and [decision 89](decision-register.md#decision-89): before, the children ran the test function of the parent, with its tokio worker count.
The old text gave finding F-47-2 as the reason, but that finding concerns the thread count of the machine, not the tokio workers.
DR-131 of the base removed the session charge of F-47-2 with the other host work.

#### 34.4.3 The replay of spaces across blocks

The test `space_cross_block_replay` plays three blocks in a child `propose` over one LMDB store.
A second child `validate` opens the store in another process, and it certifies each deploy once from its pre-state (amendment A16).
The certification runs the journal check, the trace binding, native replay, the completeness check and the export.
It must reach the post-state root of play with the phlo of play.
On each racing runtime, the parent certifies every record of the child `propose` from the empty root in its own process.
It also checks the deliveries of each family and of the agent.

Changed by [decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111): before, the parent played the blocks in its own process.
It compared every record of the child `propose` with its own.

*Table 201. The blocks of the replay across blocks.*

| Block | Deploys | Content |
|---|---|---|
| 1 | 30 | Each of the 26 families (the 24 families and the two VectorDB families) creates a durable space and draws four names. It stores records on `a`, parks a waiter on `b`, and puts the handle and the names on a public channel. The reference agent gets a space, its names, a stored message and a parked waiter. |
| 2 | 28 | Each family takes a record of `a` and stores a new one, fires the waiter of block 1 on `b`, and creates and ends a `temp` space and a `seq` space. The waiter of the agent wakes, and a take runs. |
| 3 | 28 | Each family runs a join of `c` and `d`, and each PathMap family makes a prefix delivery. The agent gets one call and one take. |

Two rules of the suite come from native replay, which charges more host work than play ([decision 79](decision-register.md#decision-79)).

1. Each family forwards its deliveries to a channel of its own. With one shared channel, the validation failed at the 48th deploy, `block 2 array:priorityqueue`: replay returned `HostWorkRejected`, and play had passed.
2. Each deploy of the agent makes one call, as each step of the conformance kit does. Two calls of the reference agent in one deploy need more than the v6 limits in replay.

A probe measured the first rule (`target/verification/reified-rspaces/p9/step3/probe-r4-growth.log`).
It certified one deploy of block 2 at 64 times the v6 limits, after earlier deploys had put values on the shared channel.

*Table 202. The replay host work of one deploy of block 2, as fractions of the v6 limits.*

| Values on the shared channel | `SearchStateBytes` | `VerificationBytes` |
|---|---|---|
| 0 | 0.296 | 0.552 |
| 20 | 0.420 | 0.644 |
| 60 | 0.691 | 0.853 |
| 120 | 1.083 | 1.151 |

Play of the same deploy does not grow with the channel, and replay reaches the root of play in each case.
This growth belongs to the replay costs that the cost-accounting work repairs (decision 79), and the pgmcp record M-47-1 holds the measurement.

#### 34.4.4 R4: the debug wall time

The recipes of the family RF9 run the cross-process suites in the debug profile, with a limit of 7,200 seconds and 24 GiB.
R4 measures each test alone in that profile, with one test thread.

*Table 203. The debug wall time and the peak memory of the cross-process suites.*

| Test | Deploys | Wall time | Peak resident memory |
|---|---|---|---|
| `n2_cross_process_post_state_equal` | 62 in each of 4 runs | 102.9 s | 136,400 KB |
| `space_cross_block_replay` | 86 played twice, and certified once | 51.8 s | 87,640 KB |

Changed by [decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111): Table 203 gives the measurements of step 3, before the tests ran on the racing runtimes.

The memory column is the peak resident set that `/usr/bin/time -v` reports for the test process.
Both tests use less than 2 % of the time limit of RF9, so the suites keep the deploy counts of design v2.
In the release profile, the two tests take 6.9 seconds together.
The logs are `target/verification/reified-rspaces/p9/step3/r4-debug-*.log`.

#### 34.4.5 The gates of step 3

*Table 204. The gates of step 3.*

| Gate | Result |
|---|---|
| `cargo test --release -p rholang --no-fail-fast`, with the fix of section 34.4.1 | 4,312 passed, 0 failed and 6 ignored, in 92 test binaries (Table 199) |
| `cargo test --release -p rholang --test reified_cross_process` | 2 passed, in 6.9 seconds |
| The two tests of Table 203 in the debug profile | 2 passed |
| `cargo clippy -p rholang --lib --tests -- -D warnings` | No warning |
| `rustfmt --check` of the changed and the new test files | No difference |
| The 40 checkers of the campaign, and the document lint | 40 passed |
| I-14: the two empty-state-hash tests of `runtime_spec.rs` in release | 2 passed |

### 34.5 Step 4: the LFS export and import of space state

A node that joins a network loads the state of the last finalized block (LFS) from a peer.
The peer exports the history items and the data items of one root in pages, and the new node validates each page and imports it.
Spaces are consensus state in the one RSpace, so the exporter and the importer of the history repository carry them with no Reified code.
The campaign changes neither (design v2, amendment A19).

The test `space_lfs_export_import` (`rholang/tests/reified_lfs.rs`) plays block 1 over one LMDB store.
Block 1 is the first block of section 34.4.3, with the creations of the five stored families of P7.
Its root R1 holds a durable space of each of the 26 families and the stored spaces with records and waiters.
It also holds VectorDB records and an agent space.
`temp`, `seq` and HashSet spaces never reach a root, because each deploy sweeps them (QF-8).

*Table 205. The steps of the LFS test.*

| Step | Check |
|---|---|
| Export | The exporter of the source pages R1 in pages of 64 history items, and the importer of the source validates each page, as a node validates the pages of a peer. |
| Negative control | The whole export validates as one page. The same page with one changed byte in a data item fails the validation. |
| Import | The importer of a fresh LMDB store takes the history items, the data items and the root R1, and the store resets to R1. |
| State | Each space channel that block 1 touched holds the same records and the same waiting continuations on both stores. |
| Block 2 | Block 2 of section 34.4.3 and the touches of the stored families play on both stores, from R1, on each racing runtime. |
| Replay | Native replay certifies each deploy of block 2 of both stores from its pre-state on the imported store. |

Changed by [decision 93](decision-register.md#decision-93), [decision 111](decision-register.md#decision-111) and [decision 89](decision-register.md#decision-89): the imported store certifies the records of both stores, because racing evaluation gives them other records.
Before, each deploy of block 2 gave the same record on both stores, with the host work of play.

The shared blocks of the P9 suites moved from `reified_cross_process.rs` to `rholang/tests/support/blocks.rs`, so the replay across blocks and the LFS test use the same deploys.

R7 measures the export.
R1 needs 2 pages of 64 history items: 75 history items and 385 data items, with 584,505 bytes of values.
The LMDB stores of the test have a map of 256 MiB (`support/native.rs`), so the export uses less than 1 % of it.
The test compares 215 space channels.

The test reads the imported state through the history reader, and it does not export again from the imported store.
In this tree, the importer writes a data item under the raw bytes of its hash (`rspace++/src/rspace/state/instances/rspace_importer_store.rs`).
The exporter reads a data item only under the bincode bytes of its hash (`rspace_exporter_store.rs`).
The history reader tries both keys (`rspace_history_reader_impl.rs`), so the imported state serves reads, but an exporter over an imported store finds no data item.
The code of the exporter and the importer predates the campaign ([decision 70](decision-register.md#decision-70)).

*Table 206. The gates of step 4.*

| Gate | Result |
|---|---|
| `cargo test --release -p rholang --test reified_lfs --test reified_cross_process --test reified_cross_block_merge --test reified_n1_replay` | 1, 2, 11 and 6 passed |
| `cargo clippy -p rholang --lib --tests -- -D warnings` | No warning |
| `rustfmt --check` of the changed and the new test files | No difference |
| The 40 checkers of the campaign, and the document lint | 40 passed |
| I-14: the two empty-state-hash tests of `runtime_spec.rs` in release | 2 passed |

### 34.6 Step 5: N4, spaces under Casper's proposal, validation and merge

N4 runs native spaces through the two-node and three-node harness of Casper (design v2, section 8).
A v6 block holds one offered user deploy, so each row is a chain of single-deploy blocks.
One durable family fits the v6 replay limits in one deploy (Table 188), so each deploy creates or touches the space of one family.
The suite adds the files `casper/tests/reified/` and one line `mod reified;` in `casper/tests/mod.rs`, and it changes no Casper source.

The rows follow the three facts of Casper of [decision 82](decision-register.md#decision-82):

1. The leader rule: node 0 proposes every space block of a chain.
2. The funding rule: each payer touches only its own spaces.
3. The cost cursor: two sibling offers of one payer conflict on its cost cursor, and the merge rejects one of them.

Step 5 measured one more case of the third fact.
A merge also rejects the second of two sequential offers of one payer in one branch.
A probe merged such a branch with an empty sibling.
With two plain deploys without spaces, the merge rejected the second deploy, and with two space deploys it did the same.
So the merge rows use one payer for each space block: two searched payers whose cost-cursor buckets are disjoint (DR-119).

*Table 207. The tests of `casper/tests/reified/n4.rs`.*

| Test | Property | Result |
|---|---|---|
| `n4_space_chain_propose_validate` | Node 0 proposes sixteen blocks: the creations of a queue, a set, a priority queue, a VectorDB space, a PathMap space, a bag, a stack and a cell, each with records and a waiter, and then a touch of each space. Node 1 validates each block, and the two nodes hold equal settlement receipts. At the last block, both nodes read the same deliveries of each family: the config of the handle, a take and a fired waiter. | Pass |
| `n4_space_merge_with_empty_sibling` | Node 0 proposes eight space blocks, one creation of each family, and the two payers alternate. Node 1 proposes an empty block from genesis. Node 2 merges them. The empty block is the main parent of the merge block, the merge rejects no deploy, and every node validates every block. Node 0 then touches each space of its branch on the merge, one block for each family, and every node validates each touch. At the last touch, every node reads the deliveries of each family: the config, a take and a fired waiter. | Pass |
| `n4_concurrent_space_blocks_agree` | The two payers create their own spaces in sibling blocks over genesis. Every node validates both siblings and the merge block, and the merge rejects no deploy. | Pass |
| `n4_tampered_space_block_rejected` | A space block with a changed post-state hash, and the same block with a channel added to the footprint of a space row of its operation journal, are each signed again. Node 1 rejects the first with "offered block replay post-state differs from commitment" and the second with "native replay has incomplete operations" or "native replay stalled". Its DAG does not hold either block, and its DAG heads do not change. Both nodes then accept the untampered block. | Pass |

*Amended by [decision 84](decision-register.md#decision-84) (section 34.10).* The revert of DR-119 disables `n4_concurrent_space_blocks_agree`.
The merge row takes two labeled payers, and no bucket search chooses them.

*Changed on 2026-11-11 for the N4 condition of `rrs-consensus-merge`: a merge across blocks that contain every collection kind.*
Before this change, the families held no bag on the HashMap store, no stack and no cell.
The merge row merged the queue and the set only.
Now the eight families hold the seven [inner collections](glossary.md#inner-collection) on the HashMap store and the bag on the PathMap store.
The chain row proposes sixteen blocks, and Table 207 gives the rows as they are now.

The merge row merges a branch with one creation block of each family, and the two labeled payers alternate.
On the merged base, a merge keeps the sequential offers of one payer in one branch.
Probe R10 of [decision 108](decision-register.md#decision-108) measured this fact, and `casper/tests/reified/support.rs` records it.
A cell holds at most one record and one waiter (rule CL-1), so the cell family stores one record.
Section 35.9 gives the gates of the change, and the suite now takes 129.4 seconds in the release profile.

N4 has no Casper-level counter row (decision 82).
The rholang merge suites (section 34.3.3) and the models `CounterConflict.v` and `CounterConflict.tla` cover the guard of M-1.
Spaces enter the block hash through the post-state root, so the validation of a space block needs no Casper change.
The suite takes 89.6 seconds in the release profile.

*Table 208. The gates of step 5.*

| Gate | Result |
|---|---|
| `cargo test --release -p casper --test mod -- reified::n4` | 4 passed |
| `cargo clippy -p casper --tests -- -D warnings` | No warning |
| `rustfmt --check` of the files of `casper/tests/reified/` | No difference |
| The footprint policy `p9`: the line `mod reified;` is an approved edit of `casper/tests/mod.rs` | 0 violations |
| The 40 checkers of the campaign, and the document lint | 40 passed |
| I-14: the two empty-state-hash tests of `runtime_spec.rs` in release | 2 passed |

### 34.7 Step 6: N7, the loom models

loom [[LOOM](#ref-loom)] is a model checker for concurrent Rust code.
It runs a test once for each interleaving of the operations of its threads on the `loom::sync` types.
Its partial-order reduction [[FG05](#ref-fg05)] skips the interleavings that only reorder independent operations.
A preemption bound limits the number of forced thread switches in each execution, and most concurrency defects need few of them [[MQ07](#ref-mq07)].

N7 is four loom models in `rholang/tests/loom_reified.rs` (design v2, section 10, amendment A11).
The production types use `tokio::sync` and `std::sync`, so each test is a shadow model, as in the other loom tests of the crate.
A shadow model restates one protocol with loom types, and it keeps each step that orders a shared write.

The models claim no race in native execution.
Before [decision 90](decision-register.md#decision-90) (DR-132) removed the scheduler, every intent carried the footprint key `[2, 0]`.
So all intents of a frontier fell into one conflict component, and the component ran them one at a time, in order.
The models assumed less: the footprint `[2]‖sid` of a space job, under which the jobs of two spaces ran at the same time.
The routing, ord and dispatch models also let the operations on one space run at the same time.

*Table 209. The loom models of N7.*

| Test | Protocol | Properties |
|---|---|---|
| `loom_space_routing` | Two jobs of one space, a job of a second space and a host produce take the stripes of their channels. A job takes its stripes in phase A and then in phase B, each set sorted and deduplicated (`striped_locks.rs:41-82`). A host produce takes the stripe of its channel in phase A and the stripes of its joins in phase B (`rspace/locks.rs:33-66`). | No deadlock. No two jobs update one space at the same time. Each space holds the updates of its own jobs only. |
| `loom_seq_guard` | The jobs of a `seq` space check their claim on a channel under the stripe of the space (`ephemeral.rs:392-409`). The model keeps the check and the store together with the footprint of the space. *Changed by [decision 90](decision-register.md#decision-90): before, the commit released the stripe, and then the job stored its claim. The store now runs in the finish of the job, under the stripes of the commit (`generic.rs:4666-4669`).* | Each stored claim descends from the claim that it replaces. One of two sibling lineages uses the channel. A job of another space always commits. |
| `loom_ord_assignment` | Two enqueues and a dequeue of one queue each read the counter, write the next value and commit in one transaction under the stripes of the collection (`counter.rs:150-211`). | Each operation gets a different `ord`. The records stay in commit order, and the dequeue takes the first committed record. |
| `loom_handle_dispatch` | Calls are sends on the handle channel `H(sid)`, which a persistent receive serves. A fire on a stored call removes the call in its COMM, and then the body and the re-issued receive run at the same time (`ops_consume.rs:150-181`, `reduce.rs:1458-1527`). | Each call has one reply, on its own return channel. The receive waits at the end, and no call stays stored. |

Each property has a negative control: the same model with one protocol step changed.
Loom finds an interleaving that fails with the named message, and the control expects that message (`#[should_panic]`).

*Table 210. The negative controls of N7.*

| Control | Changed step | Failure message |
|---|---|---|
| `loom_space_routing_unsorted_acquisition_deadlocks` | Two jobs of two spaces take their stripes in key order. | "two jobs can each hold a stripe that the other one needs" |
| `loom_space_routing_one_phase_escalation_deadlocks` | The host produce takes the stripes of its joins in phase A. | "two jobs can each hold a stripe that the other one needs" |
| `loom_seq_guard_without_footprint_breaks_descent` | The jobs do not hold the footprint of their space. | "a stored claim does not descend from the claim that it replaces" |
| `loom_ord_assignment_bump_without_stripe_duplicates_an_ord` | The operations bump the counter before they take the stripe. | "two operations of one collection share an ord" |
| `loom_handle_dispatch_removal_outside_the_comm_dispatches_twice` | The body removes the stored call, not the COMM. | "a call is dispatched twice" |

The seq model shows why the jobs of a `seq` space need their footprint.
A job checks its claims under the stripes of its space, and its commit releases the stripes (`space_store_handle.rs:1354-1355`).
The job stores its claims only after the commit, in the finish closure.
So the stripes alone do not keep the check and the store together.
The footprint `[2]‖sid` keeps them together, because a conflict component runs each job to completion before the next one starts.
Without the footprint, two sibling jobs both pass the check, and the second store replaces a claim that is not its prefix.

The two routing controls detect a lock cycle and do not block on it.
When loom reports a deadlock, the threads that hold loom guards drop them after the end of the execution, and the test process aborts.
So the controls use the detector `hold_and_wait`.
Each job takes its first stripe, probes each later stripe once, and raises a flag when a probe fails.
A job that sees the flag of the other job proves that each job holds a stripe that the other one needs.

The routing test runs the same detector on the stripe orders of the protocol, and the detector finds no cycle there.
So each routing control fails only because of its changed step.

The detector uses atomic flags as stripes, not mutexes.
In loom 0.7.2, the release of a mutex is not a scheduling point, and the partial-order reduction records no access for it.
So its partial-order reduction never runs the probe of one job between the failed probe of the other job and its release.
A first version of the detector used `try_lock` probes.
Over all its executions, the probe of each job failed in 35 executions, but no execution had two failed probes.

R8 measures the state space of each model at 3 preemptions and 1,000 branches.
The tests use these bounds by default, and `LOOM_MAX_PREEMPTIONS` and `LOOM_MAX_BRANCHES` set other bounds.

*Table 211. R8: the executions that loom explored at 3 preemptions and 1,000 branches.*

| Model | Executions |
|---|---|
| `loom_space_routing`: the four jobs with blocking stripes | 336,838 |
| `loom_space_routing`: the detector on the two protocol orders | 2,724 |
| `loom_seq_guard` | 7,792 |
| `loom_ord_assignment` | 2,628 |
| `loom_handle_dispatch` | 774 |

The nine tests take 24.2 to 27.1 seconds over two runs, in the release profile with four test threads.
That is well inside the limits of the loom recipe family RF8 (3,600 seconds and 12 GiB).
Without a preemption bound, the seq, ord and dispatch models also passed.
Loom then explored 1,093,603, 14,139 and 4,785 executions of them, in that order.
The model of the four routing jobs did not finish in 11 minutes without a bound.

*Table 212. The gates of step 6.*

| Gate | Result |
|---|---|
| `cargo test --release -p rholang --test loom_reified` | 9 passed |
| `cargo clippy -p rholang --lib --tests -- -D warnings` | No warning |
| `rustfmt --check rholang/tests/loom_reified.rs` | No difference |
| The footprint policy `p9`: `rholang/tests/loom_reified.rs` is an allowed new file | 0 violations |
| The 40 checkers of the campaign, and the document lint | 40 passed |
| I-14: the two empty-state-hash tests of `runtime_spec.rs` in release | 2 passed |

### 34.8 Step 7: the ledger of the legacy tests

The legacy stack `5c0363d9..ff479042` added 1,181 tests (section 34.2.4).
The plan gives each of them one row in a ledger, with a disposition and named successors (plan section "Tests", design v2 section 12).
The ledger is `docs/rspace/reified-rspaces/verification/test-port-ledger.json`.
`scripts/verify-reified/generate-test-port-ledger.py` writes it from a rule table, and its option `--check` compares the committed ledger with the generated ledger.
`scripts/verify-reified/check-test-port-ledger.py` checks the ledger against the inventory.

A rule names a legacy file, a pattern of test names, and the fields of the rows that it gives.
The first rule that matches a test gives its row.
The generator fails when a test matches no rule, or when a rule matches no test.
No row needs a per-test override.

*Table 213. The dispositions of the ledger.*

| Disposition | Meaning | Rows |
|---|---|---|
| port | The behavior stays, and each successor tests it. | 557 |
| retarget | A recorded decision changed the mechanism of the behavior, and each successor tests the new mechanism. | 259 |
| drop | A recorded decision removed the behavior, and each successor tests what replaces it. The row names the decision or the plan section. | 365 |

Each row names its behavior, from its area and its test name, and at least one successor by file and exact test name.
The checker finds each successor as a function of that name in its file.
72 rows are positive matcher tests of the legacy branch, in which a receive fired under the wildcard matcher.
Each of them also names a non-match counterpart, a test in which a pattern that does not match does not fire (plan section "Tests").
The rows name 297 distinct successors.
The two successors that serve the most rows are the similarity reference cases (90 rows) and the observer parity of the queue (72 rows).

*Changed on 2026-11-11: the counts of this section follow the ledger of merge 2 (`30dbcea11`).*
Merge 2 changed 49 rows of the ledger, but it did not change the counts of this section.
The row `test_rig_with_event_log` moved from port to retarget, because native replay replaced the replay rig ([decision 125](decision-register.md#decision-125)).
The other changed rows name renamed or replaced successors, and 13 of them now name the observer parity of the queue.
The text before gave 558 port rows, 258 retarget rows, 301 distinct successors and 59 rows of the observer parity.

*Table 214. The rows of each legacy area.*

| Area | Rows | Port | Retarget | Drop |
|---|---|---|---|---|
| Adapter | 17 | 9 | 5 | 3 |
| Charging agent | 33 | 0 | 24 | 9 |
| Checkpoints | 22 | 14 | 4 | 4 |
| Collections | 101 | 69 | 16 | 16 |
| End to end | 23 | 16 | 4 | 3 |
| Errors | 2 | 0 | 0 | 2 |
| Factory | 71 | 11 | 49 | 11 |
| Generic space | 26 | 19 | 1 | 6 |
| getSpaceAgent | 19 | 8 | 5 | 6 |
| History | 40 | 0 | 0 | 40 |
| Invariants | 25 | 25 | 0 | 0 |
| Matcher | 56 | 27 | 21 | 8 |
| Multiple spaces | 16 | 14 | 2 | 0 |
| Normalizers | 5 | 2 | 2 | 1 |
| Outer stores | 44 | 29 | 14 | 1 |
| PathMap | 26 | 23 | 0 | 3 |
| Phlogiston | 28 | 0 | 0 | 28 |
| Registry | 77 | 0 | 51 | 26 |
| Seq channels | 8 | 7 | 1 | 0 |
| Similarity | 82 | 60 | 15 | 7 |
| Suffix key | 4 | 0 | 0 | 4 |
| Tensor operations | 28 | 0 | 6 | 22 |
| Test helpers | 5 | 0 | 0 | 5 |
| Theories | 35 | 34 | 0 | 1 |
| Types | 134 | 68 | 17 | 49 |
| VectorDB | 254 | 122 | 22 | 110 |
| Total | 1,181 | 557 | 259 | 365 |

*Table 215. The drops by class of reason.*

| Class of reason | Rows |
|---|---|
| The one RSpace, the accounting observer and derived maps replace the module: history, phlogiston, the charging agent and the registry. | 100 |
| The exact engine, the factory params and the query params replace the internals of the legacy VectorDB: handlers, index caches, bit packing, embedding types and slots. | 109 |
| The detail is not part of the contract: display text, trait details, builders, the in-memory collection API and the legacy test helpers. | 78 |
| Tensor logic waits for the F1r3lang merge at P12 ([decision 65](decision-register.md#decision-65)). | 32 |
| The legacy configuration, URN and theory forms are gone: the raw config, the legacy URN strings and the theories that F1r3lang installs. | 31 |
| Re-rooting replaces the suffix forms (I-1, decision 9.3). | 15 |
| Total | 365 |

R5 counts the behaviors in the FIPS scope that have no successor after this pass.
The count is 0.
Every row has a successor that exists, and each drop names the decision or the plan section that removes the behavior or replaces its mechanism.
The review checked two FIPS passages that the legacy tests touch.

1. The quantale paragraph of the FIPS (lines 187 to 189) states that union and intersection act on sets of paths, and that multiplication concatenates them.
   The legacy tests combined two whole PathMap stores.
   The ledger retargets them to the algebra of PathMap values of the host (`rholang/tests/reduce_deep_spec.rs`, `pathmap_union_intersection_restriction_drophead_run`) and to the composition of re-rooting.
   The open unification question of that paragraph is the follow-up `rrs-fu-quantale-unification`.
2. The FIPS names `clear` in its description of the host interface (line 29) and in its proposed trait hierarchy (lines 371, 394, 440 and 540).
   The Rholang surface of a space has no clear method (plan section "Handle methods"), so the tests of `clear` are drops.

One drop records a limit of a formal model.
`Similarity.v` (headline 7) proves the triangle inequality of the manhattan distance and the laws of the squared distance.
It does not prove the triangle inequality of the rounded euclidean distance.
No FIPS rule needs that inequality, so no successor restates the legacy property test `euclidean_triangle_inequality`.

*Table 216. The gates of step 7.*

| Gate | Result |
|---|---|
| `python3 scripts/verify-reified/check-test-port-ledger.py` | 1,181 inventory entries, 1,181 rows, pass |
| `python3 scripts/verify-reified/generate-test-port-ledger.py --check` | The committed ledger is the generated ledger |
| `python3 scripts/verify-reified/run-checker-tests.py test_checkers`, with 18 tests of the ledger checker and the generator | 126 passed |
| The footprint policy `p9`: the generator and the ledger are allowed new files | 0 violations |
| The 42 checkers of the campaign, and the document lint | 42 passed |

### 34.9 Step 8: the formal models, the maps and the documents

Step 8 proves the two formal leaves of amendment A10 in `EventCorrelation.v`.
Leaf 9079 (`rrs-fv-rocq-tla-replay-event-coverage`) asks for the channel form of event coverage.
Leaf 9080 (`rrs-fv-rocq-tla-replay-replay`) asks for the replay of two blocks, with a reset between the blocks.
The step maps the new headlines to their properties, draws figures V2 and V3, and runs the gates of the step.
The full gate set of P9 then runs on the commit of this step.

#### 34.9.1 Channel coverage: H28

H10, `coverage_total` (`EventCorrelation.v:6099`), is a coverage of records: each effect of a commit has the event of its own record.
A merge needs a coverage of channels.
`StateChange::new` reads only the leaves of the channels that the events of a deploy name (`rspace++/src/rspace/merger/state_change.rs:150-299`).
These are the data leaf of the channel of each affected Produce, and the continuation and join leaves of the channels of each affected Consume.
H28, `coverage_commit`, states this channel fact for each commit of the substrate model.

The model names a channel through two functions.
$`\pi(p)`$ is the channel of a Produce identity $`p`$, and $`\kappa(k)`$ is the group of channels of a Consume identity $`k`$.
An event names the channel $`c`$ when it is a Produce $`p`$ with $`\pi(p) = c`$, or a COMM with a produce $`p`$ such that $`\pi(p) = c`$.
An event names the group $`g`$ when it is a Consume $`k`$ with $`\kappa(k) = g`$, or a COMM whose consume $`k`$ has $`\kappa(k) = g`$.
A list of events $`E`$ covers the effects $`F`$ of a commit (`channel_covered`) when these three conditions hold:

```math
\begin{aligned}
&\forall c, d.\; \mathrm{PutDatum}(c, d) \in F \lor \mathrm{RemoveDatum}(c, d) \in F \;\Rightarrow\; \exists e \in E.\; e \text{ names } c \\
&\forall g, w.\; \mathrm{PutCont}(g, w) \in F \lor \mathrm{RemoveCont}(g, w) \in F \;\Rightarrow\; \exists e \in E.\; e \text{ names } g \\
&\forall c, g.\; \mathrm{PutJoin}(c, g) \in F \lor \mathrm{RemoveJoin}(c, g) \in F \;\Rightarrow\; c \in g \,\land\, \exists e \in E.\; e \text{ names } g
\end{aligned}
```

H28 has the three premises of Table 217.
Each premise states a fact of production that the model does not derive.

*Table 217. The premises of H28.*

| Premise | Statement | Fact of production |
|---|---|---|
| Leaf hash (`leaf_hash`) | $`\pi(\mathrm{produce}(c, v, b)) = c`$, and $`\kappa(\mathrm{consume}(cs, ps, k, b)) = cs`$ | `Produce::create` and `Consume::create` hash the channels of their operation (`rspace++/src/rspace/trace/event.rs`). |
| Decoded rows (`decoded_rows`) | Each datum in the data leaf of $`c`$ has a source $`p`$ with $`\pi(p) = c`$, and each continuation in the leaf of $`g`$ has a source $`k`$ with $`\kappa(k) = g`$. | A datum keeps the Produce that stored it, and a continuation keeps the Consume that parked it. |
| Event multiplicity (`index_keeps_events`) | The index $`\mathrm{idx}`$ of the merger keeps each event of a log at least once. | The index is a set of identities (`rspace++/src/rspace/merger/event_log_index.rs`), so it can drop a repeated event, but no event. |

Let a staging of the operation $`op`$ take the transaction $`T`$ to $`T'`$.
Let the view of $`T`$ equal the store $`S`$, and let $`S`$ satisfy the decoded rows.
Then H28 states that the staging appends one staged operation $`sg`$, and that the commit $`r`$ of $`sg`$ over $`S`$ satisfies this condition:

```math
\mathrm{covered}\bigl(\mathrm{idx}(\mathrm{events}(r)),\; \mathrm{effects}(r)\bigr)
```

The proof takes the four cases of a staged operation: a stored produce, a fired produce, a parked consume and a fired consume.
In each case, the lemmas of H10 give the events and the effects of the commit.
The decoded rows then map each removed record to the channel of its source.
Three new lemmas show that a fire removes only records that its store holds (`space_pf_loop_removed`, `space_cf_loop_removed`), and only joins of the fired group (`space_pf_loop_join_chan`).

H28 is a necessary condition of a correct merge, not a sufficient condition.
The merger reads only the affected events of a log (`produces_affected` and `consumes_affected`, `rspace++/src/rspace/merger/merging_logic.rs:562-673`).
The merge-level check of amendment A4 tests the rest (section 34.3.4).
It merges the log of each deploy over the pre-state of the deploy, and it requires the post-state root of the deploy.

Leaf 9079 asks for separate theorems of record coverage and channel coverage, and for the agreement of joins with their continuation groups.
H10 is the record coverage: each changed datum row has the event of its source Produce.
Each changed continuation row has the event of its source Consume.
H28 is the channel coverage, with its premises stated, and H7 (`joins_lockstep_preserved`) keeps each join entry in step with a nonempty continuation group.
Two negative controls show that a missing event and a mismatched event each break the record coverage that H10 and H28 use (section 34.9.3).

#### 34.9.2 Two blocks of replay: H29 and H30

H23 (`replay_reproduces_play_run`) and H24 (`native_replay_reproduces_play`) each cover one block.
Leaf 9080 asks for two blocks, with a reset of the validator to a root between the blocks.
H29 states the trace for the substrate, and H30 states it for native replay.
Figure V2 shows the suite `space_cross_block_replay`, which runs the same trace with three blocks in two processes.

In H29, play commits block 1 from the store $`S_0`$ and block 2 from the store $`S_1`$ that block 1 leaves.
A validator resets to $`\mathrm{root}(S_0)`$ and replays block 1 with the log of play.
It then resets to the root of the store of its own replay of block 1, and it replays block 2.
H29 states that the validator logs the events of play and gets the statuses of play.
After each block, its store and its root equal the store and the root of play.

The hash premise of H29 has two parts:

```math
\forall S_1, S_2.\; S_1 \equiv S_2 \Rightarrow \mathrm{root}(S_1) \approx \mathrm{root}(S_2)
\qquad\qquad
\forall S.\; \mathrm{reset}(\mathrm{root}(S)) \equiv S
```

Here $`\equiv`$ is `store_eq`, the equality of two stores up to the order of each data list.
$`\approx`$ is an equivalence of roots, which is equality for the Blake2b256 roots of production.
The proof applies `replay_sim_gen` (`EventCorrelation.v:7713`), the general form of H23, once for each block.
The second application starts from the reset of the root of the replayed store $`S_1'`$.
By the first application and the second part of the premise, $`\mathrm{reset}(\mathrm{root}(S_1')) \equiv S_1`$.

H30 states the same trace for native play and native replay, and each block has its own history of observer calls.
Its premise is $`\forall s.\; \mathrm{reset}(\mathrm{root}(s)) = s`$, and its proof applies H24 once for each block.
Three lemmas show that the premises of H28 to H30 can hold, so no headline is vacuous.
They are `coverage_commit_premises_satisfiable` (`EventCorrelation.v:9290`), `two_block_hash_premise_satisfiable` (`EventCorrelation.v:9304`) and `two_block_native_hash_premise_satisfiable` (`EventCorrelation.v:9319`).

*Table 218. The Rocq headlines of step 8.*

| Id | Headline | Statement |
|---|---|---|
| H28 | `coverage_commit` (`EventCorrelation.v:8088`) | With the premises of Table 217, the index of the log of each commit covers the effects of the commit. |
| H29 | `two_block_replay_preserves_roots` (`EventCorrelation.v:8227`) | With the hash premise, two blocks of reset and replay give the events, the statuses, the stores and the roots of play. |
| H30 | `two_block_native_replay_preserves_roots` (`EventCorrelation.v:9129`) | With the reset premise, two blocks of native replay give the calls, the stores, the roots and the statuses of native play. |

`EventCorrelation.v` then had 24 closed headlines, and the gate expected 300 closed headlines in total.
The new text moved 57 line citations of `EventCorrelation.v` in four documents, and each citation moved with the line that it cites.

#### 34.9.3 Negative controls

*Table 219. The negative controls of step 8.*

| Control | Kind | What it changes | Must fail in |
|---|---|---|---|
| `ec-store-drops-produce-event` | Rocq mutant | The commit of a stored produce, in play and in replay, logs no Produce event. A counter write is such a produce, so this is the lost event of a meta write. | `coh_produce_store` (`EventCorrelation.v:4200`), the store case of H10 and H28 |
| `ec-store-logs-mismatched-produce-event` | Rocq mutant | The commit of a stored produce logs the Produce of another record of the same channel, with the other persistence flag. | `coh_produce_store` |
| `ec-coverage-without-continuation-rows` | Rocq mutant | H28 loses the decoded-row premise of continuations. | `coverage_commit` |
| `ec-two-block-stale-reset` | Rocq mutant | The validator replays block 2 from the root before block 1. | `two_block_replay_preserves_roots` |
| `ec-native-two-block-stale-reset` | Rocq mutant | The same change for native replay | `two_block_native_replay_preserves_roots` |
| The stale reset of the property | Rust | The property rigs block 2 at the start root. | `prop_space_txn_two_block_replay_preserves_roots` |

Each mutant fails first in its expected declaration (`target/verification/reified-rspaces/p9/step8-negctl.log`).
The log of the mismatched control is `target/verification/reified-rspaces/p9/step8-negctl-mismatched.log`.
By the leaf-hash premise, the mismatched event names the channel of the stored record.
So the mismatched control meets the channel condition of H28 and breaks only the record coverage.
The proof thus does not reduce record coverage to a claim about channels.

With the stale reset, the property fails at the root check of block 2 (`target/verification/reified-rspaces/p9/step8-twoblock-stale.log`).
Proptest shrinks the failure to two blocks of one send each, on one channel.

#### 34.9.4 The maps and the property of H29

The test `space_native_vectordb_replay_equal` plays deploys in order on one chain and certifies each through its own native replay from its parent root.

The first version of `prop_space_txn_two_block_replay_preserves_roots` planned both blocks in one run, and the replay of block 2 failed with `NotInView`.
A checkpoint resets the hot store to the history, and that can change the order of the records of a channel.
So a planned candidate position of block 2 named another record.
The plans of block 2 then came from scratch spaces that also checkpointed after block 1.
*Retired by [decision 90](decision-register.md#decision-90) (C6, step D): the property `prop_space_txn_two_block_replay_preserves_roots` drove the rigged replay mode, which retires ([decision 125](decision-register.md#decision-125)). The test `space_native_vectordb_replay_equal` certifies deploys in order through native replay.*

The property of H10, `prop_event_coverage_holds_for_generated_commits`, now also checks the conclusion of H28 on each commit.
For each changed data leaf, a Produce of the log or of a COMM has the hash of the channel of the leaf.
For each changed continuation leaf and each changed join, a Consume of the log or of a COMM has the channel hashes of the group.
A changed join also has its channel in its group.

H30 maps to the property of H24, `prop_native_space_replay_reproduces_play`, because the proof of H30 is H24 applied twice.
The witness of its two-block trace is `space_cross_block_replay` (section 34.4.3), which certifies three blocks of native play in another process.

*Table 220. The changes of the maps and of the gate.*

| File | Change |
|---|---|
| `formal/reified-rspaces-invariant-map.json`, phase P1 | H28 joins property 11, `prop_event_coverage_holds_for_generated_commits`, which now covers H10 and H28. The witness of H28 is `space_event_coverage_debug_assert`. H29 has the new property 26. |
| `formal/reified-rspaces-invariant-map.json`, phase D47 | H30 is the entry N8. Property 1, `prop_native_space_replay_reproduces_play`, now covers N1, N5 and N8, and the witness of N8 is `space_cross_block_replay`. |
| `scripts/verify-reified/check-invariant-map.py` | The required ids of P1 include H28 and H29. |
| `formal/reified-rspaces-model-map.json` | H28 covers the six Rust items of H10, and H29 covers the twelve Rust items of H23. |
| `formal/reified-rspaces-model-map-d47.json` | N8 covers the four Rust items of N1. |
| `scripts/verify-reified/check-model-map.py` | The headline ids of P1 include H28 and H29. Its tests gain a case that fails a P1 map without them. |
| `scripts/check-reified-rspaces-proofs.sh` | `EventCorrelation.v` has 24 headlines, and the total is 300. |
| `scripts/verify-reified/rocq-negative-controls.py` | The five mutants of Table 219 |

The documents name the new headlines where they list the headlines of their subject.
The design (section S9) lists H28 and H29 with the substrate, and the specification lists H30 with rules NE-1 and NE-3.
The glossary entry [event coverage](glossary.md#event-coverage) cites H28.

#### 34.9.5 Figures

Figure V2 shows the two process harnesses of P9.
Figure V3 shows the blocks of the N4 merge with an empty sibling (section 34.6).

![Sequence diagram of the process harnesses of P9. N2: on each racing runtime, the parent process starts the test binary again with a role variable, as the child n2-0, n2-2 or n2-8. The child plays the 62 deploys of N2 natively over an in-memory store at the v6 limits and writes one record for each deploy. The parent reads the records of the child and certifies each record from the empty root in its own process. The replay across blocks, on each racing runtime: the parent starts the child propose, which opens the LMDB store, plays blocks 1, 2 and 3 natively with 30, 28 and 28 deploys at the v6 limits, writes the post-state of each deploy to the store and writes one record for each deploy. The parent starts the child validate, which reads the records of propose and opens the store at the pre-state root of the first deploy. For each of the 86 deploys, once, it decodes the evidence, checks the journal, binds the trace to the event log, runs native replay from the pre-state with the completeness check and the export, and reaches the post-state root and the phlo of play. The parent reads the records of propose, checks that each deploy starts at the post-state root of the deploy before it, certifies each record from the empty root in its own process, and checks the deliveries of each family and of the agent. A record holds the pre-state and post-state roots, the outputs, the event log, the evidence bytes and the phlo of play. A child prints no test output to the parent.](diagrams/34-p9-process-harnesses.svg)

*Figure V2. Source: [diagrams/34-p9-process-harnesses.puml](diagrams/34-p9-process-harnesses.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

![Diagram of the blocks of the N4 merge with an empty sibling. Genesis is an offered v6 genesis with three validators and two labeled payers. Node 0, the leader, proposes the blocks C1 to C8 in a chain on genesis. Each block creates the space of one family. The families are a queue, a set, a priority queue, a VectorDB space, a PathMap space, a bag, a stack and a cell. Payer 0 offers C1, C3, C5 and C7, and payer 1 offers C2, C4, C6 and C8. On the merged base, a merge keeps the sequential offers of one payer in one branch. Node 1 proposes the empty block E on genesis. Node 2 proposes the merge block M with the parents E and C8, and E is the main parent. The chains of the main parent never enter a merge, so the merge applies the deploys of C1 to C8 to the post-state of E. So the merge of the space branch is not vacuous, and the merge rejects no deploy. Node 0 then proposes the blocks T1 to T8 in a chain on M. In each block, a payer touches a space that it created. Every node validates M and each touch block. At T8, every node reads the config, a take and a fired waiter of each family.](diagrams/34a-n4-merge-dag.svg)

*Figure V3. Source: [diagrams/34a-n4-merge-dag.puml](diagrams/34a-n4-merge-dag.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### 34.9.6 The gates of step 8

*Table 221. The gates of step 8.*

| Gate | Result |
|---|---|
| `scripts/check-reified-rspaces-proofs.sh` | `PASS=125 FAIL=0 SKIP=0`, 300 closed headlines, 445 negative checks |
| `rocq-negative-controls.py --only ec-store-logs-mismatched-produce-event` | `PASS=1 FAIL=0`. The gate read its list of controls before this control existed, so it ran alone. |
| `cargo test --release -p rspace_plus_plus --test reified_space_store_handle_props` | 25 passed |
| The stale reset of `prop_space_txn_two_block_replay_preserves_roots` | Fails, as Table 219 requires |
| `check-invariant-map.py`, all phases and phase D47 | `PASS=1552` and `PASS=178`, 0 failures |
| `check-model-map.py`, the maps of P1 and D47 | `PASS=187` and `PASS=34`, 0 failures |
| `render.sh` of diagrams 34 and 34a, and the check mode of every diagram | 2 rendered with no message, and the check passes |
| `rustfmt --check` of the property file, and `cargo clippy -p rspace_plus_plus --lib --tests -- -D warnings` | No difference and no warning |
| The 42 checkers of the campaign: the footprint policy `p9` (5,066 files), the maps, the document lint and 214 checker tests | 42 passed |
| I-14: the two empty-state-hash tests of `runtime_spec.rs` in release | 2 passed |

### 34.10 The revert of the DR-119 backport

[Decision 84](decision-register.md#decision-84) reverts step 0.
The backport changed `SystemVault.rho`, which is a genesis contract (`standard_deploys.rs:206`), and Reified RSpaces do not need it.
The backport was the main session's recommendation, and the recommendation did not state the change of genesis.
The revert is one new commit, and no commit is rewritten.

*Table 222. The files of the revert.*

| Group | Files | Result |
|---|---|---|
| Restored from the parent of step 0 | The 23 files of step 0 outside the Reified documents and policies: `SystemVault.rho`, its two tests, four cost-accounting documents, `PROOF_ARTIFACTS.md`, `_CoqProject`, the 11 changed TLA files of the cost cursors, and three cost-accounting scripts | Each file equals the base `4d67b5ccc` byte for byte |
| Removed | `CostCursorBuckets.v` and the four new Unsafe configurations of the cost-cursor TLA models | They stay in the history and on feature/cost-accounted-rho |
| Reified policies | `closure-policies.json`, `complete-policies.json` and `consensus-checklist.json` | Equal to their state before step 0, with one exception. The completeness phase `p9` held only the files of the backport. It now holds the Reified changes of P9: the two fixes of production code and the P9 suites. |
| Footprint policy `p9` | 23 approved edits and 5 new files of the backport | Removed. The line `mod reified;` of N4 stays. |
| Corpus | The entry of `SystemVault.rho` in `ordinary-source-normalization-v1.json` | Equal to its capture of 2026-10-05 |
| N4 | `n4.rs` and `support.rs` | The concurrent row is disabled. The merge row takes two labeled payers. |
| Documents | The decision register, items 4 and 9 of table S8 of the design, this dossier and figure V3 | Updated |

The revert keeps the N4 rows that need no Casper change.
The measurement of Table 223 decides which rows those are.
It runs the N4 suite in the release profile, with one test thread.

*Table 223. The N4 suite without the fix.*

| Hypothesis | Experiment | Result |
|---|---|---|
| The chain row, the merge row and the tamper row need no fix of the vault. | The N4 suite after the revert, before any change of N4 | Confirmed: 3 passed. The merge row merges the two space blocks of two payers with no rejected deploy. |
| The concurrent row needs the fix. | The same run | Confirmed: the row fails at its check "the merge rejects no deploy", because the merge rejects one of the two paid siblings. |
| The concurrent row passes in the form of design v2, which checks only the agreement of the nodes. | The row with the expectation of one rejected deploy, and the merge block accepted by every node | Refuted: the sender of the rejected sibling fails the merge block with "offered-funded recovery requires an envelope buffer" (gap G6, `interpreter_util.rs:2156`). |

So in this tree, Casper cannot merge two concurrent paid blocks, with or without spaces.
Two Casper defects cause this: the global lock of the vault (bug 11004) and gap G6.
Both are outside the campaign ([decision 70](decision-register.md#decision-70)), and feature/cost-accounted-rho fixes them with DR-119 and DR-116.
The concurrent row is disabled, and its reason is at the test, so it can return with the merge of that branch.
The merge of concurrent space branches stays covered by the native merge rig of section 34.3.3, which runs the merge functions of Casper.

The N4 acceptance needs equal blocks, roots, event logs and costs on two nodes.
It also needs a merge across blocks, and invalid traces that fail without a panic.
The three remaining rows meet it, and the merge row covers the same two families as the disabled row.
The probes of section 34.2.2 ran with the fix in place, and R8a measured the merge of two sibling payers with it.

*Table 224. The gates of the revert.*

| Gate | Result |
|---|---|
| `git diff 4d67b5ccc` of `casper/src`, `casper/tests/util`, `docs/casper`, the two cost-accounting formal trees and the three scripts | Empty |
| The corpus file against its capture of 2026-10-05 | Equal |
| `cargo test --release -p casper --test mod -- reified::n4` | 3 passed, 0 failed, in 87.7 seconds |
| `cargo test --release -p casper --lib policy_snapshot` | 8 passed, the count of the base |
| `cargo test --release -p rholang --test reified_source_normalization` | 2 passed |
| `cargo clippy -p casper --tests -- -D warnings`, and `rustfmt --check` of `n4.rs` and `support.rs` | No warning and no difference |
| `render.sh` of diagram 34a | Rendered with no message |
| The 42 checkers of the campaign: the footprint policy `p9` (5,061 files), the completeness phase `p9`, the checklist at `p9`, the closure audits and the document lint | 42 passed |
| I-14: the two empty-state-hash tests of `runtime_spec.rs` in release | 2 passed |

The full gate set of P9 then runs on the commit of the revert.

### 34.11 The full gate set

The gate set ran on the candidate `8ac895ba3`, the commit of the revert of section 34.10.
Every leg ran on that commit, so the formal results and the test results hold for one tree.

The run stopped once, for a restart of the host that the user asked for.
At the stop, the harness `vectordb-services-mutants.py` had a mutant in its source file.
An interrupt let the harness restore the file, and the worktree then held only the uncommitted `Cargo.toml` and `Cargo.lock`.
After the restart, a resume script ran the remaining legs with the commands of the first run, in the same order.
It runs each mutant harness under a wrapper that turns SIGTERM into an interrupt, so a shutdown also restores the sources.

*Table 225. The legs of the full gate set of P9.*

| Leg | Check | Result |
|---|---|---|
| Format and lint | `cargo fmt --all -- --check`, and `cargo clippy` with `-D warnings` in the three configurations of Table 138 | pass |
| G1 | `cargo check --workspace --all-targets`, and `cargo check -p node --all-targets --features rholang/chromadb` | 0 warnings |
| G2 to G6 | The `rholang` library and the 56 suites `rholang/tests/reified_*.rs` | 3,430 passed, 0 failed, 3 ignored |
| G2 to G6 | Every `rspace_plus_plus` test | 854 passed, 0 failed, 7 ignored |
| G2 to G6 | The `models` suites `reified_encoding` and `space_factory_urn` | 17 passed, 0 failed |
| G7 | I-14: the two empty-state-hash tests of `casper` | 2 passed |
| G8 | `scripts/check-reified-rspaces-proofs.sh` | `PASS=125 FAIL=0 SKIP=0`, 300 closed headlines, 446 negative checks |
| G9 | `scripts/check-reified-rspaces-tla-invariants.sh` with 4 TLC workers | `PASS=466 FAIL=0 SKIP=0`. The largest model check explores 44,207,717 distinct states. |
| G10 to G15 | The 42 checkers of the phase | 42 of 42 pass before and after the mutant harnesses. |
| G16 | The protected paths against the base `4d67b5ccc` | Only the accessor of [decision 47](decision-register.md#decision-47), the test edit of [decision 78](decision-register.md#decision-78) and the four N4 files differ. No file is untracked under the protected paths, and Reified code holds no `0xF3`. |
| G17 | The release tests of each crate | Table 226 |
| Release builds | `cargo build --release -p node`, without and with `rholang/chromadb` | Both succeed, in 136 s and 303 s. |
| Z3 | The three scripts of `formal/z3/reified_rspaces` | 12, 10 and 17 checks pass. |
| Sage and receipt | `similarity_metrics.sage` and `numeric_reference_receipt.py` | 182 of 182 cases agree, 200 random cases satisfy the metric laws, and the reference vectors are unchanged. |
| Mutants | The five harnesses of P6 and `p7-mutants.py` | Table 227 |
| Live leg | `scripts/verify-reified/chroma-live.sh` with the pinned server | 3 passed |

G17 and the release builds ran in an export of the tree under `target/`, with their own target directory.
A sha256 manifest showed that each of the 5,061 tracked files of the export equals its file in the worktree.

*Table 226. The release tests of each crate (G17).*

| Crate | Passed | Failed | Ignored | Seconds |
|---|---|---|---|---|
| `rspace++` | 854 | 0 | 7 | 155 |
| `rholang` | 4,322 | 0 | 6 | 1,311 |
| `casper` | 1,508 | 3 | 14 | 2,078 |
| `models` | 466 | 0 | 0 | 78 |
| `crypto` | 121 | 0 | 0 | 30 |
| `shared` | 142 | 0 | 0 | 32 |
| `graphz` | 48 | 0 | 0 | 9 |
| `block-storage` | 165 | 0 | 0 | 26 |
| `comm` | 401 | 0 | 0 | 87 |
| `node` | 260 | 0 | 0 | 355 |
| Total | 8,287 | 3 | 27 | |

The three failures of `casper` are the three failures of the base `4d67b5ccc` that section [26.2](#262-the-release-regression) lists, with the same panic sites and values.
The `casper` crate has the three rows of N4 more than in P8, and they pass.
The `rholang` crate has 33 more release tests than in P8, and every one of them passes.
Each crate ran once, and `rspace++` passed in full.
Another session ran a `casper` suite on the host at the same time, so the `casper` leg took longer than in P8.

*Table 227. The mutant harnesses in the gate set.*

| Harness | Mutants | Fail tests | Stale | Seconds |
|---|---|---|---|---|
| `tensor-mutants.py` | 6 | 6 | 0 | 472 |
| `vectordb-mutants.py` | 14 | 14 | 0 | 1,824 |
| `vector-ops-mutants.py` | 8 | 8 | 0 | 769 |
| `vectordb-services-mutants.py` | 12 | 12 | 0 | 1,701 |
| `mirror-mutants.py` | 34 | 34 | 0 | 3,826 |
| `p7-mutants.py` | 11 | 11 | 0 | 814 |

Each harness restored its sources.
After the worktree legs, the worktree held only the uncommitted `Cargo.toml` and `Cargo.lock`.
G17 took its export from `8ac895ba3` before any later commit.
While G17 ran, the commit `3cadea5f9` added the TensorLogic design documents of P12.
That commit holds documents and figures only, so it changes no tested file.

## 35. Phase P10: the formal-verification closure, the documents, the examples and the benchmarks

Phase P10 closes the formal verification of the campaign, completes the documents, adds the examples and the benchmarks, and writes the FIPS clause matrix.
The design is design v2 of the phase ([decision 85](decision-register.md#decision-85)), with the answers of [decisions 86 to 88](decision-register.md#decision-86).
The phase has eleven steps, and this section records each step when it lands:

1. S1: the aggregate gate and the policies of the phase.
2. S7: the model `Checkpoint.v`, the dispositions of the legacy models and the axiom control.
3. S2: the examples, their harness and the invalid rows of the syntax corpus.
4. S3: the gate of the examples through the node command line, after the repair of that command line ([decision 86](decision-register.md#decision-86)). Changed by [decision 136](decision-register.md#decision-136): section 35.7 records the gate.
5. S5 and S6: the documents and the diagrams.
6. S4: the FIPS clause matrix and its checker.
7. S8: the benchmarks and `performance.md`.
8. S9 to S11: the claims gate, the tracker notes and the full gate set. Changed by decision 131: the final verification of the epic runs the full gate set. The leaf `rrs-final-claims-audit` is the claims gate, and pgmcp holds the tracker notes. Changed by [decision 137](decision-register.md#decision-137): the full gate set runs on a development host, and the leaves close at claimed_done. Section 35.9 records the full gate set, and section 35.10 records the map of the legacy defects D1 to D13.

### 35.1 Step S1: the aggregate gate

`scripts/check-reified-rspaces-ALL.sh` is the aggregate gate of recipe family RF12.
It prints one line `reified-rspaces ALL: PASS=n FAIL=m SKIP=0`, and it exits with 0 only when every leg passes.
A missing tool is a failure, never a skip.

*Table 228. The legs of the aggregate gate.*

| Leg | Command | What it checks |
|---|---|---|
| `proofs` | `scripts/check-reified-rspaces-proofs.sh` | Hygiene, the standalone compiles, the headlines, `rocqchk`, the project build, the negative controls and the axiom control |
| `tla` | `scripts/check-reified-rspaces-tla-invariants.sh` | TLC, the Unsafe controls and Apalache |
| `z3` | The three scripts of `formal/z3/reified_rspaces` | The squared forms, the selection order and the metric algebra of the VectorDB family |
| `sage` | `similarity_metrics.sage` in a scratch copy, then `numeric_reference_receipt.py` | The reference vectors, byte for byte, and the receipt of the Rust tests |
| `checkers` | Each command of `scripts/verify-reified/checker-commands.txt` | The checker tests, the closure, the checklist, the completeness phases, the footprint, the maps, the ledger, the patch gate and `doc_lint.py` |
| `examples` | `cargo test --release -p rholang --test reified_examples_execute` | Every example of `examples/reified_rspaces/` (step S2) |
| `loom` | `cargo test --release -p rholang --test loom_reified` | The N7 models, with the explored executions in the log |
| `benches` | `cargo bench -p rholang --bench B -- --test`, with `RRS_BENCH_MAX_SIZE=1000` | One run of each benchmark (step S8) |

The per-phase suites G2 to G17 are not legs.
With `RRS_SANDBOX=1`, the gate runs no nested `systemd-run`, and it writes only under `$RRS_SCRATCH`, as the verifier of pgmcp requires.
The Sage script compares the regenerated reference vectors with the committed file, so the gate needs no `git`.

The list of checker commands is now a tracked file.
The list of P9 was a scratch file under `target/`, which the verifier snapshot does not hold (review amendment A1).
The tracked list adds the checker tests of `doc_lint.py`, the milestone `p10` of the checklist, the completeness phase `p10` and the footprint policy `p10`.

The footprint policy `p10` restates the edits and the new files of `p9`, and each later step adds its own.
The completeness phase `p10` started empty, because S1 adds no Rust code.
The `checkers` leg passed with 44 of 44 commands at the commit of S1.
The legs `examples` and `benches` fail until steps S2 and S8 add their targets.

### 35.2 Step S7: `Checkpoint.v` and the closure of the legacy models

#### 35.2.1 The model `Checkpoint.v`

`Checkpoint.v` models the checkpoint, the reset, the soft checkpoint and the replay of the host RSpace.
It is the successor of the legacy `Checkpoint.v` of the legacy branch, as the plan and the leaf `rrs-fv-port-checkpoint` require.
The legacy module declared `apply_operation` and the hash as a `Parameter` and stated two `Axiom`s.
The new module defines the store, the operations, the checkpoint, the history, the reset, the soft checkpoint and the rig as concrete functions.
It also absorbs the codex module `ReplayDeterminism.v`.

*Table 229. The headlines of `Checkpoint.v`.*

| Id | Theorem | Statement | Property test |
|---|---|---|---|
| C1 | `checkpoint_reset_restores_store` | A reset at the root of a checkpoint gives back each record of the checkpointed store, with an empty cache that reads through to the new trie | `prop_checkpoint_reset_restores_every_root` |
| C2 | `checkpoint_restore_preserves_persist` | A persistent datum keeps its flag across the checkpoint and the reset, and a later COMM keeps it | `prop_checkpoint_keeps_persistent_data` |
| C3 | `replay_from_equal_parent_states` | Two stores whose record lists are permutations of each other stay so under the same operations, and their checkpoints are equal | `prop_permuted_parents_share_roots` |
| C4 | `checkpoint_root_order_independent` | The checkpoint does not depend on the order of the records of a key | `prop_permuted_parents_share_roots` |
| C5 | `rig_and_reset_replays_the_log` | A replay rigged with the log of play accepts exactly that log, completes and reaches the store of play | `prop_rig_accepts_the_log_of_play` |
| C6 | `reset_after_sweep_drops_volatile` | After the sweep and the checkpoint, a reset holds no record of a swept channel or group | `prop_sweep_then_reset_holds_no_volatile_record` |
| C7 | `soft_revert_after_prefix_failure` | Every prefix of a deploy keeps the read-through to the base, and a revert restores the store of the snapshot | `prop_soft_revert_restores_the_parent` |
| C8 | `chain_checkpoints_retrievable` | Every root of the history resets to a store that reads as its trie | `prop_checkpoint_reset_restores_every_root` |

The theorems take four premises as hypotheses.
Each decoder inverts its encoder, the key function is injective, the byte order is total, and two tries with one root read alike.
The last premise is the collision resistance of the root.
The lemma `checkpoint_premises_satisfiable` proves all four premises for one concrete instance, so no premise is vacuous.
The property tests are in `rspace++/tests/reified_checkpoint_props.rs`, and they run on the host RSpace.
A mutated copy of the tests, with four inverted assertions, failed in all four properties, so the tests check real cases.

*Table 230. The negative controls of `Checkpoint.v`.*

| Control | Mutation | First failure |
|---|---|---|
| `ck-reset-wrong-root` | A reset takes the next trie of the history | `checkpoint_reset_restores_store` |
| `ck-checkpoint-strips-persist` | The checkpoint writes each datum without its persistent flag, the legacy defect D11 | `checkpoint_reset_restores_store` |
| `ck-comm-removes-persistent` | A COMM removes a persistent datum | `take_datum_keeps_persistent` |
| `ck-waiter-removed-by-position` | A COMM removes the first waiter, not the matched one | `equiv_apply` |
| `ck-weak-byte-antisymmetry` | The antisymmetry of the byte order concludes nothing | `ssorted_perm_eq` |
| `ck-rig-skips-check` | The rig accepts an operation without the log | `replay_ops_spec` |
| `ck-sweep-keeps-joins` | The sweep keeps the joins of a swept channel | `clear_channel_self` |
| `ck-revert-forgets-base` | A revert reads an uncached key as empty | `soft_revert_after_prefix_failure` |
| `ck-root-collisions-allowed` | The root premise allows two tries with one root to read differently | `chain_checkpoints_retrievable` |

#### 35.2.2 The axiom control

The proofs gate has a new leg, the axiom control.
The fixture `formal/rocq/reified_rspaces/controls/AxiomControl.v` states one `Axiom` on purpose.
It lies outside `theories/` and outside `_CoqProject`, so the library never holds it.
The leg passes only when the hygiene check reports an axiom declaration and `rocqchk` lists `AxiomControl.control_axiom`.
So the gate shows that the two checks that keep the theories free of axioms can fail, as the plan requires.

#### 35.2.3 The dispositions of the legacy models

The legacy branch had 19 Rocq modules, 3 TLA specifications and 14 documents of formal verification.
Codex added further modules, which the realignment kept only in the backup of P0.
Tables 231 to 234 give the disposition of each.

*Table 231. The legacy Rocq modules.*

| Legacy module | Disposition |
|---|---|
| `Checkpoint.v` | Rewritten as `Checkpoint.v` (section 35.2.1) |
| `GenericRSpace.v` | Rewritten as `GenericRSpace.v`, with the capstone `consume_fires_only_matching` |
| `Match.v` | Rewritten as `Match.v`: the wildcard matcher is the degenerate instance `wildcard_matcher_degenerate` |
| `OuterStorage.v` | Rewritten as `OuterStorage.v` |
| `SpaceFactory.v` | Rewritten as `SpaceFactory.v` |
| `ChannelStore/HashMapStore.v` | Rewritten as `HashMapStore.v` |
| `ChannelStore/VectorStore.v` | Rewritten as `VectorStore.v` |
| `ChannelStore/PathMapStore.v` | Superseded by `PathMapPrefix.v` |
| `PathMapQuantale.v` | Superseded by `PathMapPrefix.v`. Its axioms made `False` derivable for infinite support. |
| `Collections/DataCollection.v` | Rewritten as `DataCollection.v`. Its two `Abort`s are the proved negative results `bag_persistent_match_not_removed` and `bag_removal_keeps_equal_duplicate`. |
| `Collections/ContinuationCollection.v` | Rewritten as `ContinuationCollection.v` |
| `Collections/PriorityQueue.v` | Rewritten as `PriorityQueue.v` |
| `Collections/VectorDB.v` | Superseded by `VectorDbDiscipline.v` and `Similarity.v` |
| `Routing/Routing.v` | Superseded by `SpaceRefs.v` |
| `Safety/Properties.v` | Superseded by `Namespace.v` `seq_name_iff` and the invariant `SeqNotSent` of `SpaceCoordination.tla` |
| `Prelude.v` | Its list facts are restated in each module, because each module is standalone |
| `Substitution.v` | Superseded by the marker encoding of [decision 18](decision-register.md#decision-18) and `Encoding.v`. *Changed by [decision 112](decision-register.md#decision-112): `SyntaxFields.v` replaces `Encoding.v` in the gate, and `Encoding.v` stays on disk as the frozen evidence of the marker encoding.* |
| `Phlogiston.v` | Retargeted (Table 234) |
| `Registry/Invariants.v` | Retargeted (Table 234) |

*Table 232. The legacy documents and TLA specifications.*

| Legacy file | Disposition |
|---|---|
| `docs/formal-verification/README.md` and `rocq/00-introduction.md` | Absorbed by sections 1 to 4 of this dossier |
| `rocq/01-foundations.md` | Absorbed by the sections of `Namespace.v`, `Encoding.v` and `RecordEnvelope.v` |
| `rocq/02-pattern-matching.md` | Absorbed by the sections of `Match.v` and the bag and set drivers (section 12.4) |
| `rocq/03-generic-rspace.md` | Absorbed by section 12 |
| `rocq/04-checkpoint-replay.md` | Absorbed by section 4 (`EventCorrelation.v`) and section 35.2.1 |
| `rocq/05-phlogiston.md` | Retired with `Phlogiston.v` (Table 234) |
| `rocq/06-substitution.md` | Retired: substitution needs no Reified change ([decision 18](decision-register.md#decision-18)) |
| `rocq/07-outer-storage.md` | Absorbed by section 12 and the PathMap sections 12.7 and 12.16 |
| `rocq/08-space-factory.md` | Absorbed by section 21.1 |
| `tla/00-introduction.md` | Absorbed by section 5 |
| `tla/01-generic-rspace-spec.md` and `GenericRSpace.tla` | Rewritten as `GenericRSpace.tla` (section 12) |
| `tla/02-checkpoint-replay-spec.md` and `CheckpointReplay.tla` | Rewritten as `CheckpointReplay.tla` (section 5.2) |
| `tla/03-space-coordination-spec.md` and `SpaceCoordination.tla` | Rewritten as `SpaceCoordination.tla` (sections 27 and 28) |

*Table 233. The codex modules.*

| Codex module | Disposition ([decision 85](decision-register.md#decision-85), D-A) |
|---|---|
| `Occurrence.v` | Succeeded by `JoinCascade.v` `join_repeated_channel_distinct_records` and `bind_permutation_restores_order` |
| `DirectionalMatch.v` | Succeeded by `Match.v` `space_match_is_injected_match` and `GenericRSpace.v` `consume_fires_only_matching` |
| `EventCoverage.v` | Succeeded by `EventCorrelation.v` `coverage_commit` and the merge-level reproduction of section 34.3 |
| `SavedQueryPolicy.tla` | Succeeded by `RecordEnvelope.v` `continuation_policy_slot_roundtrip`, `CheckpointReplay.tla` and `Checkpoint.v` |
| `ReplayDeterminism.v` | Absorbed by `Checkpoint.v` C3 |
| `SpacePathKey.v`, `ByteFrame.v` | Dropped: they proved the text key of codex, which [decision 7](decision-register.md#decision-7) replaced |
| `ExclusiveWrite.v` | Superseded by `CounterConflict.v` (M-1) |
| `Bag.v`, `ParComponentPath.v` | Kept in the backup for the owner of PathMap Bags ([decision 1](decision-register.md#decision-1)) |

*Table 234. The retargeted legacy laws of `Phlogiston.v` and `Registry/Invariants.v`.*

| Legacy laws | Successor |
|---|---|
| `Phlogiston.v`: the laws of the second budget (charges succeed and fail, decrease the budget, log, accumulate, refund, and keep the budget non-negative, 21 laws) | Retired with the second gas system (defect D12). One charging path remains (M-3). A space transaction makes the observer calls of the equivalent host program: `EventCorrelation.v` H1 `commit_trace_eq_host`. [Decision 90](decision-register.md#decision-90) removed `LegacyCharges.v`, and [decision 89](decision-register.md#decision-89) disabled H27 |
| `Phlogiston.v`: `produce_cost_bounded`, `consume_cost_bounded`, `install_cost_bounded` | Retired by [decision 96](decision-register.md#decision-96) (decision 89): no read is reserved, and `AgentReadCoverage.v` is gone |
| `Registry/Invariants.v`: one owner for each channel, the registration and the removal of a space, the owner of a new channel, the default space (8 laws) | Retired with the registry (defect D12). An id names its space: `Namespace.v` `handle_id_injective`, `storage_id_injective` and `name_id_routes_to_sid`, and `SpaceRefs.v` `route_total_deterministic`, `route_rules` and `ordinary_channels_route_default` |
| `Registry/Invariants.v`: the push and the pop of a use block | `SpaceRefs.v` `use_wrapper_restores_ctx`: the use context is lexical |
| `Registry/Invariants.v`: `cross_space_join_forbidden` | The invariant `JoinSameSpace` of `AgentSpaces.tla` |

The leaf `rrs-fv-matching-reservation` states two laws.
The first law says that a record is reserved at most once, and `JoinCascade.v` `join_repeated_channel_distinct_records` proves it.
The second law says that a failed commit leaves the state unchanged.
The prefix-atomic commit of [decision 19](decision-register.md#decision-19) (D6) supersedes it: the prefix stays applied, and the revert of the deploy removes it.
`EventCorrelation.v` H23 `replay_reproduces_play_run` and `Checkpoint.v` C7 state that rule.

#### 35.2.4 The proof manifest and the model inventory

The proofs gate then expected 308 closed headlines: the 300 of P9 and the 8 of `Checkpoint.v`.
Today it expects 293.
Every headline is in the sections of its module, and Table 229 lists the new ones.
The TLA gate checks 128 configurations.
Four of them had no row in this dossier, and Table 235 adds them, with the results of the gate set of P9.

*Table 235. Four configurations of the TLA gate.*

| Configuration | Bounds | Result |
|---|---|---|
| `MC_GenericRSpace_Bag.cfg` | The bag discipline, `Vals={"a","b"}`, `Pats={"a","b","any"}`, two guards, `MaxOps=5`, `Cap=2` | 5,750,278 distinct states, depth 6, no violation |
| `MC_GenericRSpace_Set.cfg` | The set discipline, with the bounds of the bag | 5,721,998 distinct states, depth 6, no violation |
| `MC_GenericRSpace_Cell.cfg` | The cell discipline, with the bounds of the bag | 127,901 distinct states, depth 6, no violation |
| `MC_StackDiscipline.cfg` | `Vals={"a","b"}`, `Pats={"a","b","any"}`, `MaxOps=6`, `Cap=2`, re-issues | 12,002,269 distinct states, depth 34, no violation |

The model map `formal/reified-rspaces-model-map-p10.json` maps each host item that `Checkpoint.v` models to its definitions and headlines.
The phase `P10` of the invariant map binds each headline to its property test.

#### 35.2.5 The gates of S7

*Table 236. The gates of step S7.*

| Gate | Result |
|---|---|
| `scripts/check-reified-rspaces-proofs.sh` | `PASS=131 FAIL=0 SKIP=0`: 308 closed headlines, 456 negative checks, and both checks of the axiom control |
| `cargo test --release -p rspace_plus_plus --test reified_checkpoint_props` | 6 passed, 0 failed |
| The model map of P10 and the phase `P10` of the invariant map | `PASS=49 FAIL=0` and `PASS=143 FAIL=0`. The whole invariant map gives `PASS=1567 FAIL=0`. |
| The checkers of `checker-commands.txt` | 46 of 46 pass |
| `rustfmt --check`, and `cargo clippy -p rspace_plus_plus --tests` with `-D warnings` | No difference and no warning |

### 35.3 Step S2: the examples

Step S2 adds the example programs of `examples/reified_rspaces/`, the harness that runs them, and the invalid rows of the syntax corpus (design v2, section 2.3).
It also adds the manifest rule of `doc_lint.py`.
The node command line cannot run these examples yet ([decision 86](decision-register.md#decision-86)), so step S3 adds that gate after the repair.
Changed by [decision 136](decision-register.md#decision-136): step S3 runs these examples through the node command line (section 35.7).

#### 35.3.1 The harness

An example is an ordered list of one or more files, and each file is one deploy.
`examples/reified_rspaces/MANIFEST.toml` is the index of the examples.
Each entry has a `name`, a `file` or a `files` list in deploy order, a `description` and a `test`.
The harness `rholang/tests/reified_examples_execute.rs` holds the expected outcome of each example as Rust data ([decision 85](decision-register.md#decision-85), deviation D-B).

The harness runs the deploys of each example in order on one native chain:

1. Each deploy plays natively at the v6 limits ([decision 79](decision-register.md#decision-79)).
2. Native replay certifies the play, and the harness checks that the replay reproduces the play.
3. A value example then compares the values on each result channel with its expected values.
4. An error example ends with one abort, and the harness checks only the error code of its last deploy (review item A4(c)).

The harness compiles each expected value from a Rholang literal, so the comparison is between canonical pars.
Each example prints one record line with its files, its expected and actual outcome, the phlo of each deploy and the post-state root.
The harness records the costs and the roots, but it does not assert them.
A pinned cost would fail at each legitimate change of the cost model ([decision 79](decision-register.md#decision-79)).
Section 35.3.7 summarizes the record lines.

Two controls guard the harness.
`examples_cover_the_directory` checks that the examples name each `.rho` file of the directory exactly once.
`examples_reject_a_changed_expectation` changes one expected value and checks that the comparison fails (leaf 9760).
One macro makes the test functions and the list of the examples, so no example of the list can lack its test function.

#### 35.3.2 The legacy examples

The legacy branch had 18 examples.
A legacy example that shows an abort is split into a valid example and one error example for each abort (review item A4(c)).
Table 237 gives the disposition of each legacy example and the examples that replace it.

*Table 237. The dispositions of the legacy examples.*

| Legacy example | Disposition | Examples |
|---|---|---|
| `queue_fifo` | Ported | `queue-fifo` |
| `stack_lifo` | Ported | `stack-lifo` |
| `set_idempotent` | Ported | `set-idempotent` |
| `priority_queue` | Ported, with the send param `priority` | `priority-queue` |
| `cell_exactly_once` | Ported. Its second write is an error example. | `cell-exactly-once`, `cell-occupied` |
| `array_indexed_space` | Ported, with the required param `size`. Its exhausted array is an error example. | `array-indexed-space`, `array-out-of-names` |
| `vector_indexed_space` | Ported. Its header "PLANNED" is gone, because the family exists. | `vector-indexed-space` |
| `pathmap_prefix_aggregation` | Ported: the FIPS example of the PathMap delivery | `pathmap-prefix-aggregation` |
| `pathmap_hierarchical_spaces` | Ported | `pathmap-hierarchical-spaces` |
| `space_qualifiers` | One example for each qualifier, the temp sweep as two deploys, and the seq error | `space-qualifier-default`, `space-qualifier-temp`, `space-qualifier-seq`, `temp-space-ends-with-its-deploy`, `space-qualifiers-seq-sent` |
| `hashset_dedup_spaces` | Rewritten for units ([decision 73](decision-register.md#decision-73)) | `hashset-dedup-spaces` |
| `theory_validated_space` | Ported to `free Nat()`. Its refused value is an error example. | `theory-validated-space`, `theory-refuses-a-value` |
| `multi_space_isolation` | Ported. Its join across two spaces is an error example. | `multi-space-isolation`, `cross-space-join` |
| `speculative_execution` | Ported to the current factory form | `speculative-execution` |
| `vectordb_queries` | Ported to numeric vectors, `capacity`, `dimensions` and the query params `metric`, `threshold` and `k` | `vectordb-queries` |
| `vectordb_multi_topic` | Rewritten with one query for each space, because a join in list mode fails with `ListModeInJoin` | `vectordb-multi-topic` |
| `vector_ops` | The five operations of `rho:lang:vector` are ported. The other legacy operations arrive with TensorLogic at P12 ([decision 88](decision-register.md#decision-88)). | `vector-ops` |
| `nondeterminism_demo` | Rewritten as the determinism demo: native replay gives the same values and the same root | `determinism-demo` |

#### 35.3.3 The new valid examples

Table 238 lists the valid examples that have no legacy source.
Each one shows an item of the list of new examples in design v2, section 2.3.

*Table 238. The new valid examples.*

| Example | What the example shows |
|---|---|
| `fips-example` | The example code of the FIPS (lines 295 to 330) with concrete names: `new x : s` in a `use` block, a forged name, a join in each of two spaces, `getSpaceAgent` and `assertEqual` |
| `get-space-agent` | `getSpaceAgent` gives the factory of a space, and the FIPS alias and the URN name one factory |
| `space-annotations` | `new x : s` outside every `use` block, and a join of two names of one space |
| `handle-methods` | The methods `gensym`, `produce`, `qualifier` and `config` with the method-call sugar of the Agents FIPS (review item A4(f)) |
| `agent-wrapper-forwards-to-native` | A user agent that forwards `gensym`, `produce` and `consume` to the handle of a native space with the method-call sugar |
| `bag-basics` | The valid example of the bag discipline |
| `vectordb-list-scores` | A list query with `k`, `radius` and `scores` on records whose vector is the send param `embedding` |
| `vectordb-mirror` | The ChromaDB mirror of `chromadb.md` in two deploys, with the fake service backends of the test support |
| `agent-hashmap-bag` | The reference user agent of P8 |

A native handle accepts only the matchers that the node builds for a receive.
So a program can call `consume` on a native handle only through a user agent, and `agent-wrapper-forwards-to-native` shows that call.

#### 35.3.4 The error examples

Design v2 asks for a valid example and an error example for each discipline.
It also asks for one error example for each abort of [agent-api Table 10](agent-api.md#10-aborts) that a source program can reach.
Table 239 gives the examples of the disciplines and of the outer stores with their own rules.
Table 240 gives the example of each code of the agent API, or the reason that a source program cannot reach the code.

*Table 239. The valid and the error examples of each discipline and outer store.*

| Discipline or outer store | Valid examples | Error examples | Error codes |
|---|---|---|---|
| Bag | `bag-basics` | `bag-rejects-a-query` | `QuerySpecUnsupported` |
| Set | `set-idempotent` | `set-rejects-a-send-param` | `UnknownParam` |
| Cell | `cell-exactly-once` | `cell-occupied` | `CellOccupied` |
| Queue | `queue-fifo` | `queue-rejects-a-send-param` | `UnknownParam` |
| Priority queue | `priority-queue` | `priority-queue-rejects-a-level` | `InvalidParam` |
| Stack | `stack-lifo` | `stack-rejects-a-query` | `QuerySpecUnsupported` |
| VectorDB | `vectordb-queries`, `vectordb-list-scores`, `vectordb-multi-topic`, `vectordb-mirror` | `vectordb-dimension-mismatch`, `vectordb-capacity-exceeded` | `DimensionMismatch`, `CapacityExceeded` |
| Array | `array-indexed-space` | `array-out-of-names` | `OutOfNames` |
| HashSet | `hashset-dedup-spaces` | `hashset-rejects-a-payload`, `hashset-rejects-a-pattern` | `PayloadNotEmpty`, `PatternNotEmpty` |

*Table 240. The aborts of the agent API and their examples.*

| Code | Example, or the reason that no example exists |
|---|---|
| `PersistentFactoryCall` | `factory-rejects-a-persistent-call` |
| `PersistentOpCall` | `system-op-rejects-a-persistent-call` |
| `PersistentHandleCall` | `handle-rejects-a-persistent-call` |
| `PersistentCapabilityCall` | `agent-capability-rejects-a-persistent-call` |
| `PersistentSendOnAgentSpace` | `agent-space-rejects-a-persistent-send` |
| `ParamsUnsupportedOnAgentSpace` | `agent-space-rejects-params` |
| `ParamsUnsupported` | `system-op-rejects-params` |
| `Malformed` | None as an example. The test `reified_hook_errors_are_typed` builds the term by hand. |
| `PositionalParamsUnsupported` | `factory-rejects-a-positional-param` |
| `FamilyUnavailable` | None. Each factory URN that a program can name runs a wired family, and a URN without a family has no binding. |
| `BadConstructorArgument` | `factory-rejects-a-bad-argument` |
| `QualifierUnavailable` | None. Retired by [decision 90](decision-register.md#decision-90) (C6, step D) with its code. Before, only legacy execution reached the code ([decision 73](decision-register.md#decision-73)). |
| `UnknownTheory` | `factory-rejects-an-unknown-theory` |
| `UnknownParam` | `factory-rejects-an-unknown-param`, and on sends `queue-rejects-a-send-param` and `set-rejects-a-send-param` |
| `TheoryUnavailable` | None. The factory accepts only the theories that this build checks, so only a hand-built config reaches the code. |
| `TheoryRefuted` | `theory-refuses-a-value` |
| `TheoryUndetermined` | None. The builtin theories always decide. Only a limit profile without budget reaches the code, and a program cannot set a limit profile. |
| `NestedCommitGuard` | None. The builtin theories take no lease, so before P12 no transaction holds two leases. |
| `SpaceAlreadyExists` | None. The id of a space comes from the random state of its call, so only a test with a repeated random state reaches the code. |
| `DanglingHandle` | `temp-space-ends-with-its-deploy` |
| `SeqSent` | `space-qualifiers-seq-sent` |
| `SeqConcurrent` | `seq-rejects-concurrent-uses` |
| `PayloadNotEmpty` | `hashset-rejects-a-payload` |
| `PatternNotEmpty` | `hashset-rejects-a-pattern` |
| `QuerySpecUnsupportedOnAgentSpace` | `agent-space-rejects-a-query` |
| `AgentGuardSpansJoin` | `agent-space-rejects-a-spanning-guard` |
| `AgentPatternTooDeep` | `agent-space-rejects-a-deep-pattern` |
| `CrossSpaceJoin` | `cross-space-join` |
| `Inconsistent` | None. Only a record that is not well formed reaches the code, and a program cannot write a record of a space. |
| `CounterOverflow` | None. A counter reaches its greatest value only after about $`2^{63}`$ operations on one collection. |

[Decision 112](decision-register.md#decision-112) makes a params section a field, so a program cannot build a forged form, and only a hand-built term reaches `Malformed`.
The example `factory-rejects-a-forged-params-tuple` now shows that a former marker tuple grants nothing.
Step S5 names, in `agent-api.md`, the test that reaches each code without an example.

#### 35.3.5 The invalid rows of the syntax corpus

The leaf `rrs-doc-syntax` asks for a failing invalid example of each syntax form (review item A5).
`test-vectors/reified-syntax-invalid-v1.json` holds 19 invalid rows, and each row has a form, a source text and an expected error.
The test `reified_syntax_invalid_rows_fail` compiles each row with the compiler of the node.
The test checks that the compile fails and that the debug form of the error contains the expected error.
It also checks that each of the six forms of the syntax contract has a row.
The valid corpus `reified-syntax-corpus-v1.json` does not change.

An expected error is the variant or the reason of a parser error, or the message of a normalizer error.
The expected error `ParserError` marks a text that the grammar does not accept.
The test prints the actual error of each row, and each such row fails at its Reified construct.
The debug form of an error escapes the quotes of a message, so the corpus file stores the escaped form.

*Table 241. The invalid rows of the syntax corpus.*

| Form | Source | Expected error |
|---|---|---|
| use block | `use @"space" @"x"!(1)` | `ParserError` |
| space annotation | `new x : in { Nil }` | `ParserError` |
| space annotation | `` new s, x : s(`rho:io:stdout`) in { Nil } `` | `ParserError` |
| theory reference | `new f in { f!(free 3()) }` | `ParserError` |
| params | `@"x"!(1; a=1, a=2)` | `DuplicateParamKey` |
| params | `@"x"!(1; a=1, 2)` | `PositionalAfterNamed` |
| params | `@"x"!(1; 1 = 2)` | `NonIdentifierParamKey` |
| params | `@"x"!(1; priority=-1)` | `the value of "priority" is not` |
| query | `for (@y <- @"x" ~ ([1]; 2)) { Nil }` | `positional parameter in a receive query` |
| query | `for (@y <- @"x" ~ (;)) { Nil }` | `empty receive query group` |
| query | `for (@y <- @"x"!?(1) ~ 2) { Nil }` | `receive query on a non-simple source` |
| query | `for (@y <= @"x" ~ 1) { Nil }` | `ParserError` |
| query | `for (@y <- @"x" ~ ([1]; k=1, k=2)) { Nil }` | `DuplicateParamKey` |
| query | `for (@y <- @"x" ~ ([1]; k=1, results="all")) { Nil }` | `` a query takes `k` or `results`, not both `` |
| query | `for (@y <- @"x" ~ ([1]; k=0)) { Nil }` | `the value of "k" is not` |
| query | `for (@y <- @"x" ~ ([1]; results="some")) { Nil }` | `the value of "results" is not` |
| query | `for (@y <- @"x" ~ ([1]; threshold=2.0)) { Nil }` | `the value of "threshold" is not` |
| query | `for (@y <- @"x" ~ ([1]; metric="cosine2")) { Nil }` | `the value of "metric" is not` |
| bare float | `@"x"!(1.2.3)` | `ParserError` |

#### 35.3.6 The manifest rule of doc_lint

`doc_lint.py` reads `MANIFEST.toml` as a corpus file, and the rule `snippet-corpus` now also checks the manifest (design v2, section 2.1, item 3):

- Each `.rho` file of the directory of the manifest belongs to exactly one example.
- Each example names its test, and the test file exists.
- The test file names each file of the example and holds the inline source of the example, if the example has one.
- A file that an example names exists.

Six tests of `test_doc_lint.py` check the rule, and one test makes each kind of finding.
The fixtures of the rule `snippet-corpus` gain the test file `runner.txt`, because their manifests hold an inline source row.
The invalid corpus joins the default corpora, so `syntax-contract.md` can show an invalid form in step S5.

#### 35.3.7 The record lines

Table 242 summarizes the record lines of the gate run.
A deploy that aborts before its first RSpace operation records the phlo 0, because consensus phlo comes only from the observed RSpace operations (M-3).
Two runs of the harness gave identical record lines.

Changed by [decision 90](decision-register.md#decision-90) and [decision 93](decision-register.md#decision-93): the merge with `feature/cost-accounted-rho` at `702496775` changes the phlo and the roots of the record lines.
Racing evaluation can also give two runs other record lines.
Each run certifies its deploys and reaches the expected values of each example.
Tables 242 and 243 keep the values of the gate run of step S2.

*Table 242. The record lines of the examples.*

| Example | Deploys | Outcome | Phlo of each deploy | Root (first 12 hex digits) |
|---|---|---|---|---|
| `queue-fifo` | 1 | values | 55973 | `36cf8734055e` |
| `queue-rejects-a-send-param` | 1 | `UnknownParam` | 6490 | `95845d914ed1` |
| `stack-lifo` | 1 | values | 56073 | `ce1d752ef57b` |
| `stack-rejects-a-query` | 1 | `QuerySpecUnsupported` | 10923 | `3d82b7c1026c` |
| `set-idempotent` | 1 | values | 41184 | `51450f9b32ed` |
| `set-rejects-a-send-param` | 1 | `UnknownParam` | 6488 | `ea17f836af73` |
| `cell-exactly-once` | 1 | values | 50380 | `dde78243a596` |
| `cell-occupied` | 1 | `CellOccupied` | 20352 | `e5ebffdfdfd4` |
| `bag-basics` | 1 | values | 22272 | `5f5d41d2ab1a` |
| `bag-rejects-a-query` | 1 | `QuerySpecUnsupported` | 6520 | `24b23237f1a5` |
| `priority-queue` | 1 | values | 75038 | `6d9e89686ea3` |
| `priority-queue-rejects-a-level` | 1 | `InvalidParam` | 6636 | `20afa3e03b2f` |
| `pathmap-prefix-aggregation` | 1 | values | 96443 | `a59f8c7037f7` |
| `pathmap-hierarchical-spaces` | 1 | values | 85848 | `938232e8f410` |
| `array-indexed-space` | 1 | values | 20266 | `bedb83690842` |
| `array-out-of-names` | 1 | `OutOfNames` | 7253 | `c1cd994af866` |
| `vector-indexed-space` | 1 | values | 39865 | `7e0bde9e69ec` |
| `hashset-dedup-spaces` | 1 | values | 72148 | `bb826515d349` |
| `hashset-rejects-a-payload` | 1 | `PayloadNotEmpty` | 6422 | `0e5751c026e5` |
| `hashset-rejects-a-pattern` | 1 | `PatternNotEmpty` | 6437 | `0e5751c026e5` |
| `space-qualifier-default` | 2 | values | 8157, 13901 | `939d32f5271c` |
| `space-qualifier-temp` | 1 | values | 19179 | `52500c3711ff` |
| `space-qualifier-seq` | 1 | values | 31487 | `be7fde98a0d4` |
| `space-qualifiers-seq-sent` | 1 | `SeqSent` | 12183 | `0e5751c026e5` |
| `seq-rejects-concurrent-uses` | 1 | `SeqConcurrent` | 16733 | `0e5751c026e5` |
| `theory-validated-space` | 1 | values | 16282 | `8272b0049e14` |
| `theory-refuses-a-value` | 1 | `TheoryRefuted` | 6569 | `f6d08ccb5f87` |
| `get-space-agent` | 1 | values | 23082 | `ee805c4ee060` |
| `vectordb-queries` | 1 | values | 53922 | `8c5f33fd58a6` |
| `vectordb-list-scores` | 1 | values | 28809 | `1a7ee5a1f46b` |
| `vectordb-multi-topic` | 1 | values | 57179 | `7fe74ce4750c` |
| `vectordb-dimension-mismatch` | 1 | `DimensionMismatch` | 6658 | `78349be8b26a` |
| `vectordb-capacity-exceeded` | 1 | `CapacityExceeded` | 17184 | `47beaf2a294a` |
| `vector-ops` | 1 | values | 26934 | `98aa875792cb` |
| `determinism-demo` | 1 | values | 32708 | `0d32c0960894` |
| `multi-space-isolation` | 1 | values | 26214 | `96662a815bc1` |
| `cross-space-join` | 1 | `CrossSpaceJoin` | 15197 | `5ab1e549b675` |
| `space-annotations` | 1 | values | 30085 | `1010ab8f8280` |
| `handle-methods` | 1 | values | 39470 | `b485a296c590` |
| `factory-rejects-a-bad-argument` | 1 | `BadConstructorArgument` | 2067 | `838ebe188bac` |
| `factory-rejects-an-unknown-theory` | 1 | `UnknownTheory` | 2155 | `52827ba4791d` |
| `factory-rejects-an-unknown-param` | 1 | `UnknownParam` | 2187 | `c820cc99fe10` |
| `factory-rejects-a-positional-param` | 1 | `PositionalParamsUnsupported` | 711 | `dc1b0eb83b36` |
| `factory-rejects-a-forged-params-tuple` | 1 | `("no marker tuple")` on `rrs.example.forged-params` | 3700 | `979dfa7c32fe` |
| `factory-rejects-a-persistent-call` | 1 | `PersistentFactoryCall` | 0 | `0e5751c026e5` |
| `system-op-rejects-a-persistent-call` | 1 | `PersistentOpCall` | 0 | `0e5751c026e5` |
| `system-op-rejects-params` | 1 | `ParamsUnsupported` | 0 | `0e5751c026e5` |
| `handle-rejects-a-persistent-call` | 1 | `PersistentHandleCall` | 6460 | `a5f406590106` |
| `temp-space-ends-with-its-deploy` | 2 | `DanglingHandle` | 13759, 2791 | `d86c5e3ad195` |
| `fips-example` | 1 | values | 69624 | `4939a683539d` |
| `speculative-execution` | 1 | values | 68893 | `6b48020213c5` |
| `vectordb-mirror` | 2 | values | 17277, 20091 | `b16a3499902f` |
| `agent-hashmap-bag` | 1 | values | 68284 | `ce866f23a568` |
| `agent-wrapper-forwards-to-native` | 1 | values | 48617 | `f0b64b3711b4` |
| `agent-space-rejects-a-persistent-send` | 1 | `PersistentSendOnAgentSpace` | 0 | `0e5751c026e5` |
| `agent-space-rejects-params` | 1 | `ParamsUnsupportedOnAgentSpace` | 0 | `0e5751c026e5` |
| `agent-space-rejects-a-query` | 1 | `QuerySpecUnsupportedOnAgentSpace` | 0 | `0e5751c026e5` |
| `agent-space-rejects-a-spanning-guard` | 1 | `AgentGuardSpansJoin` | 0 | `0e5751c026e5` |
| `agent-space-rejects-a-deep-pattern` | 1 | `AgentPatternTooDeep` | 0 | `0e5751c026e5` |
| `agent-capability-rejects-a-persistent-call` | 1 | `PersistentCapabilityCall` | 5109 | `1349d1ca39f4` |

#### 35.3.8 The gates of S2

S2 changes no production code.

*Table 243. The gates of step S2.*

| Gate | Result |
|---|---|
| `cargo test --release -p rholang --test reified_examples_execute` | 62 passed, 0 failed: the 60 examples and the two controls. Two runs gave identical record lines. |
| `cargo test --release -p rholang --test reified_syntax_corpus` | 5 passed, 0 failed, with `reified_syntax_invalid_rows_fail` |
| The tests of `doc_lint.py` | 88 passed, 0 failed |
| The checkers of `checker-commands.txt` | 46 of 46 pass |
| `doc_lint.py` | No finding |
| `rustfmt --check`, and `cargo clippy` of the two test targets with `-D warnings` | No difference and no warning |
| The footprint policy `p10` and the completeness phase `p10` | 0 violations in 5,182 files, and 0 findings in 5 checks |

### 35.4 Step S5: the documents

Step S5 completes the documents of the campaign (design v2, section 2.5).
It lands in parts, and this section records each part.

#### 35.4.1 The scope rules of doc_lint

Two rules of `doc_lint.py` complete the extensions of design v2, section 2.1:

- **Section scope.** In chapters 02, 06, 07, 08 and 10 and in `chromadb.md`, doc_lint lints only the Reified sections. A Reified section starts at a heading with an anchor id that starts with `reified-`. The next heading of the same or a higher level ends it.
- **Executed only.** In `agent-api.md`, chapter 21 and the Reified sections, each `rholang` or `rho` block must be the text of an example file. A row of the syntax corpus does not satisfy the rule there.

Three tests of `test_doc_lint.py` check the two rules, and the 91 tests of the file pass.
A heading keeps its GitHub anchor when it gets an anchor id.
The reason is that doc_lint and GitHub remove the HTML tags of a heading before they make its anchor.

#### 35.4.2 The language chapters

Chapter 21 is rewritten as the language chapter of Reified spaces.
It covers the terms, the 32 families, the factories, `use` blocks, space annotations, the routing, the inner collections and the outer stores.
It also covers the qualifiers, the handle methods, `getSpaceAgent`, `assertEqual`, theories, receive queries, joins, VectorDB spaces, determinism, the aborts and own spaces.
Its 36 code blocks are example files, so the examples harness runs every block, and it embeds the diagrams 12, 20 and 04.
Its last section lists every example of the manifest.

The other chapters get these changes:

- Chapters 02, 06, 07 and 08 each get a short Reified section that links to chapter 21.
- Chapter 10 gets a Reified section on the space factories and processes, and its channel summary lists them. Its VectorDB section gets an anchor, and its three blocks become example files.
  *Changed on 2026-11-11: chapter 10 also gets a [Reified section](../../rholang/10-system-channels.md#reified-namespace) on the names of the tag `0xE0` ([decision 7](decision-register.md#decision-7)). Its Table 2 lists the ops of the op channels, and its Table 3 lists the KINDs. The item `rrs-perf-docs-final` asks for this namespace note.*
- `chromadb.md` gets the anchor of its Reified section, whose two blocks were already the files of the example `vectordb-mirror`.
- `docs/rholang/README.md` lists chapter 21, and `examples/README.md` lists the Reified examples.

Part 1 adds three examples, and the harness gets the service mode `Services::Embedder`, which installs the fake embedder.

*Table 244. The examples of part 1.*

| Example | Outcome | Phlo | Root (first 12 hex digits) |
|---|---|---|---|
| `factory-rejects-a-missing-param` | `MissingParam` | 2081 | `394a6ca01a14` |
| `factory-rejects-an-invalid-param` | `InvalidParam` | 2179 | `0b0fbb2f6d7b` |
| `vectordb-embed` | `[true, [12.5f32, 13.5f32], "rrs-examples"]` | 4897 | `2ab5a4326a82` |

The first two examples give gates 7 and 8 of the factory their own examples.
The third one is the `embed` block of chapter 10, and its reply comes from the fake model of the harness.

#### 35.4.3 The agent API

`agent-api.md` loses its statements of phase P4, and it gets the examples of design v2, section 2.5:

- The introduction states that the document covers every family. Table 2a lists every factory, and the new Table 2c lists the processes of the VectorDB family.
- Table 3 lists the nine gates of a factory in the numbering of rule FA-6 of the specification. The P4 table listed seven gates. It gave the two checks of the qualifier two numbers, and it had no gates for `MissingParam`, `InvalidParam` and `mirror`.
- Sections 5 and 8 show the examples of the methods, the wrapper agent of `consume`, `getSpaceAgent` and `assertEqual`.
- Table 10 gives each code its own row. Each row names the example that reaches the code, or the test that reaches it and the reason that no example can.
- Section 10.1 shows the 24 examples of the aborts, and section 11 states the current limits instead of the limits of P4.

#### 35.4.4 The gates of parts 1 and 2

*Table 245. The gates of parts 1 and 2 of step S5.*

| Gate | Result |
|---|---|
| `cargo test --release -p rholang --test reified_examples_execute` | 65 passed, 0 failed: the 63 examples and the two controls |
| The tests of `doc_lint.py` | 91 passed, 0 failed |
| `doc_lint.py` over every campaign document and every Reified section | No finding |
| The checkers of `checker-commands.txt` | 46 of 46 pass |
| `rustfmt --check` of the harness | No difference |

#### 35.4.5 The specification and the syntax contract

Part 3 states the final scope of the specification and adds its section 11, "Determinism":

- The scope section lists every part of this version. Table 1 gives the phase that wrote each section, instead of the sections that later phases would add.
- The header of the config table names a `hashmap:queue` space instead of phase P4. Section 6 states the rule of the constructs that fail closed without a phase.
- Section 11 collects the rules DT-1 to DT-8 of determinism. They cover the canonical order, the orders and ids, the operation order and the costs. They also cover the roots, the event coverage, rehydration and the execution context, and Table 9 maps each rule to its evidence.
- Section 11.1 gives the replay trace of the example `queue-fifo`, and section 11.2 gives the merge trace of a bag space with two branches.

Two new tests pin the roots of the traces (Table 246).
A change of a root fails the test, and the specification must then record the new root.

*Table 246. The tests of the traces.*

| Test | File | Pinned roots |
|---|---|---|
| `determinism_replay_trace_root_is_pinned` | `rholang/tests/reified_examples_execute.rs` | The post-state root `22da5dff…` of `queue-fifo`, which the record line of the example also shows |
| `space_determinism_merge_trace_roots_are_pinned` | `rholang/tests/reified_cross_block_merge.rs` | R1, the roots of the two branches, and the merged root, which equals the root of both serial orders |

Changed by [decision 90](decision-register.md#decision-90) (step E): the merge with `feature/cost-accounted-rho` at `702496775` changes the pinned roots of both tests.
Tables 13 and 14 of the [specification](specification.md) record the new roots.
Before, the post-state root of `queue-fifo` was `36cf8734…`.

`syntax-contract.md` states its final scope, and each of its six grammar forms shows one row of the invalid corpus with its error.
Its section on the meaning at run time no longer names the phase of each construct.
The stale row of Table 137 in section 25 now states that step S5 completed chapter 21.

*Table 247. The gates of part 3 of step S5.*

| Gate | Result |
|---|---|
| `cargo test --release -p rholang --test reified_examples_execute` | 66 passed, 0 failed: the 63 examples, the two controls and the replay trace |
| `cargo test --release -p rholang --test reified_cross_block_merge` | 12 passed, 0 failed, with the merge trace |
| `doc_lint.py` over every campaign document and every Reified section | No finding |
| `rustfmt --check`, and `cargo clippy` of the two test targets with `-D warnings` | No difference and no warning |

#### 35.4.6 The design

Part 4 completes `design.md`:

- The introduction and the list of the native-spaces section name all twenty parts, and part N9 gives the current limits of native spaces.
- Part N9 corrected one stale limit. Native execution then carried the host-work budget of protocol version 6 in play and in replay, so each charge bound there. [Decision 89](decision-register.md#decision-89) removed that budget later.
- Parts N17 to N19 describe the code of P7, P8 and P9, with a citation of each function that they name.
- Part N20 gives the commit point, the result of a failure, the diagram and the checks of each transition of space state.

The new diagram 07b shows the LFS export and import (step S6), and part N20 embeds it.

#### 35.4.7 The security document

Part 5 adds `security.md`, the threat model of Reified RSpaces.
It names five assets, four adversaries and four trust boundaries.
Its tables give the 22 controls SC-1 to SC-22, each with the input that it rejects and its evidence.
Its failure section states the prefix-atomic commit with the deploy revert (decision 19, item D6), which replaces the item "failure atomicity" of its first outline.
Its last section states six residual risks.
The new diagram 55 shows the trust boundaries with their controls.

#### 35.4.8 The README and the glossaries

Part 6 updates the indexes:

- The campaign README gives the current status of each document and lists `security.md` and the ledger of the legacy tests.
- The status block of P4 becomes a status table of the phases P0 to P9. The table gives the commit that closed each phase and its section of this dossier.
- `docs/Glossary.md` gets the entries Reified RSpace, space agent, space family and qualifier, and each entry links the campaign glossary.
- `theory-seam.md` and `f1r3lang-integration.md` pass the lint. Their rows "Planned in P12" are current, because P12 waits for the readiness signal.

The link from `docs/node/README.md` to `performance.md` waits for step S8, which writes `performance.md`.
*Changed on 2026-11-11: step S8 wrote `performance.md`, and the line "See also" of [`docs/node/README.md`](../../node/README.md) now links it.*

#### 35.4.9 The rules of each inner collection

Part 7 adds Table 9a to section 3 of the specification for the leaf `rrs-doc-spaces`.
For each of the seven inner collections, the table gives the rules of six aspects.
The aspects are the order, equal records, peeks, persistence, errors and limits, and the factory.
Each cell names rules of section 3, and Table 9 of the specification maps each rule to its theorems and its named tests.
A script checked that each rule id of the table is the id of a rule of section 3.

#### 35.4.10 The examples of each aspect

Part 8 adds one example for each inner collection, for the criterion of the leaf `rrs-doc-spaces`.
Now each collection has an executed example of each aspect of Table 9a.
Each new example shows the equal records, a peek and persistence of its collection.
Table 9b of the specification names the examples of each aspect, and Table 250 lists the new examples.
The expected values are the values that the rules of section 3 of the specification give, and each run gave them.

*Table 250. The examples of part 8.*

| Example | Values | Phlo | Root (first 12 hex digits) |
|---|---|---|---|
| `queue-peeks-and-persistence` | `["peeked", "A"]`, `["taken", "A"]`, `["drained", "A"]`, `["drained", "B"]` | 59543 | `85a8d13c0ba5` |
| `stack-peeks-and-persistence` | `["peeked", "B"]`, `["taken", "B"]`, `["drained", "B"]`, `["drained", "A"]` | 59645 | `8cbdb38065be` |
| `set-peeks-and-persistence` | `["peeked", "a"]`, `["taken", "a"]`, `["left", "p"]`, `["again", "p"]` | 51969 | varies |
| `cell-peeks-and-persistence` | `["peeked", 1]`, `["taken", 1]`, `["persistent", 2]`, `["again", 2]` | 58991 | varies |
| `bag-peeks-and-persistence` | `["peeked", 5]`, `["first", 5]`, `["second", 5]`, `["persistent", 7]`, `["again", 7]` | 55614 | varies |
| `priority-queue-peeks-and-persistence` | `["peeked", "urgent"]`, `["taken", "urgent"]`, and `["drained", "x"]` twice | 60208 | `651f5b40afa5` |
| `vectordb-peeks-and-persistence` | `["peeked", [1, 0]]`, `["first", [1, 0]]`, `["second", [1, 0]]`, `["persistent", [0, 1]]`, `["again", [0, 1]]` | 58552 | varies |

*The phlo and root columns come from one run of the example harness on the merged tree.
They replace the values of commit `d13e13d89`.
Since [decision 111](decision-register.md#decision-111), the harness runs each example once on each racing runtime.
A root of `varies` means that the racing runtimes gave different roots for that example.
The phlo of each example was equal on all racing runtimes.
Table 251 records the gates of part 8, which ran on one runtime.*

The first drafts of two examples put a query on a peek and on a persistent receive, and the parser refused both.
The grammar and the syntax contract allow a query only on a linear bind.
So the peek of the VectorDB example selects its record with a pattern, and the persistent receive of the priority queue has no query.
Chapter 21 shows each new example in the subsection of its collection, and it gets a subsection for the queue.
Diagram 13 and Figure V1 now count 70 examples.

*Table 251. The gates of part 8.*

| Gate | Result |
|---|---|
| `cargo test --release -p rholang --test reified_examples_execute` | 73 passed, 0 failed: the 70 examples, the two controls and the replay trace, whose pinned root did not change |
| Two runs of the seven new examples | Equal phlo and equal roots |
| `rustfmt --check` and `cargo clippy` of the harness with `-D warnings` | No difference and no warning |
| `doc_lint.py` over every campaign document and every Reified section | No finding |
| The checkers of `checker-commands.txt` | 46 of 46 pass, with the seven example files in the footprint policy `p10` |

### 35.5 Step S6: the diagrams

Step S6 draws the diagrams of design v2, section 2.6.
Each diagram renders with an empty stderr, and each document that embeds a diagram gives it alt text.
Table 248 lists the diagrams of the step.

*Table 248. The diagrams of step S6.*

| Diagram | Change | Embedded in |
|---|---|---|
| 01, Components | Extended from the substrate of P1 to the modules of every phase: the callers, the frontend, the interpreter with its hook lines, the Reified runtime, the spaces, the substrate with the native backend of decision 47, the host, and the services of the VectorDB mirror | Figure S1 of `design.md`, which part N1 cites |
| 05, Head-only collections | A third note gives the stack (SK-1 to SK-7), the cell (CL-1 to CL-5) and the priority queue (PQ-1 to PQ-10) | Figure 1 of `specification.md` and Figure N4 of `design.md` |
| 07b, LFS export and import | New in part 4 of step S5 | Figure N20.1 of `design.md` |
| 13, Verification pipeline | Extended from the checks of P1 to the sources, the checks and the gates of every phase, with the aggregate gate and its eight legs, and the recipe families RF0 to RF12 | Figure V1 of this dossier, section 3 |
| 14, Phase Gantt chart | New: the days of each phase from P0 to P10, from the first commit of the phase to its closing commit, and a note on P10, P11 and P12 | Figure 1 of the campaign README |
| 55, Trust boundaries | New in part 5 of step S5 | Figure 1 of `security.md` |

The counts of diagram 13 come from the gate logs of step S7.
They are 308 closed headlines, 456 negative checks, 128 TLA+ configurations with a BOUNDS header, three Z3 scripts and 46 checker commands.
The dates of diagram 14 are the author dates of the commits of the branch.
P10 step S11 added the closing commit of P10 and the bar of P11 to diagram 14.
The README row of P0 now names the commit `6f7a80da3`, which recorded the design ledger after the restore, as diagram 14 does.

*Table 249. The gates of step S6.*

| Gate | Result |
|---|---|
| `render.sh --check` over the diagram directory | 59 of 59 diagrams are current, with an empty stderr |
| `doc_lint.py` over every campaign document and every Reified section | No finding |
| The tests of `doc_lint.py` | 91 passed, 0 failed |
| The checkers of `checker-commands.txt` | 46 of 46 pass, the footprint policy `p10` with the two files of diagram 14 included |

### 35.6 Step S4: the FIPS clause matrix

Step S4 writes the [FIPS conformance matrix](fips-conformance-matrix.md) of design v2, section 2.7, for the leaf `rrs-fips-clause-matrix`.
Its source is `fips-conformance-matrix.json`, and the checker `scripts/verify-reified/check-fips-matrix.py` renders the Markdown from it.
So the two files cannot drift.

The JSON pins two FIPS files by their SHA-256 digests.
They are the Reifying RSpaces FIPS and the Agents FIPS, whose agent section is lines 8 to 57.
Every non-blank line of these ranges belongs to a row, and Table 252 counts the rows by status.

*Table 252. The rows of the matrix by status.*

| FIPS | `implemented` | `deviation` | `future` | `out-of-scope` | `informative` | Rows |
|---|---|---|---|---|---|---|
| Reifying RSpaces | 34 | 4 | 4 | 0 | 8 | 50 |
| Agents | 6 | 0 | 0 | 1 | 0 | 7 |

The evidence of a row comes from the rules of the specification that state its clause.
The code cells are the Rust citations of those rules and the items of the modules that implement them.
The formal cells and the tests are the entries of Table 9 of the specification, with the examples of the clause.
A row that no model covers states its reason and links it.

The checker makes six checks:

1. The schema of the file, the FIPS entries, the spec holes and the rows.
2. The digest of each FIPS file under the FIPS root, by default the repository `FIPS` beside this one.
3. The coverage of every normative line by a row.
4. The cells that each status requires.
5. The resolution of each cell. The checker uses the citation rules of `doc_lint.py`, the test scan of `check-consensus-checklist.py` and the anchors of the decision register.
6. The equality of the Markdown file with the rendering of the JSON.

The FIPS root is an input of the checker, so the recipe of P11 mounts the FIPS repository and passes `--fips-root`.
The pinned files are those of commit `7a8a093` of that repository.
The leaf names the script `scripts/audit/check-reified-rspaces-citations.py`, which never existed.
The matrix checker and the citation rules of `doc_lint.py` make its checks, and the freeze of P11 binds the criterion to them.
Changed by [decision 137](decision-register.md#decision-137): no recipe mounts the FIPS repository.
The checkers leg of the final gate set runs the matrix checker on a development host, with the default FIPS root.

The matrix also holds the four spec holes of the design ledger and their resolutions.
They are the syntax of queries and params, the theory documents, the unification question of the quantale section, and tensor logic with the nonlinear operations.

*Table 253. The gates of step S4.*

| Gate | Result |
|---|---|
| `check-fips-matrix.py` | 57 rows, 1065 checks, no failure |
| The 27 tests of `test_fips_matrix.py`, 24 of them negative controls | 27 passed, 0 failed |
| `doc_lint.py` over every campaign document and every Reified section, the matrix included | No finding |
| The checkers of `checker-commands.txt` | 47 of 47 pass, the matrix checker included, and the checker self-tests are 332 |
| `render.sh --check` over the diagram directory | 59 of 59 diagrams are current, diagram 13 with 47 checker commands |

### 35.7 Step S3: the examples through the node command line

Step S3 runs every example of `examples/reified_rspaces/` on a standalone node, through the node command line ([decision 136](decision-register.md#decision-136)).
It is the gate of recipe family RF10 and of the leaf `rrs-examples-node-cli`.
The script is `scripts/verify-reified/node-cli-examples.sh`, and the step changes no file of `node/src` ([decision 86](decision-register.md#decision-86)).
The harness of step S2 stays the gate of play and native replay at the phlo limits.
Step S3 adds the same examples on a real node, which makes a real block for each file.

#### 35.7.1 Why the gate does not use `node eval`

`node eval` sends a program to the REPL service of the node, and that service calls `evaluate` of the runtime (`node/src/rust/api/repl_grpc_service.rs`).
`evaluate` runs on the legacy path, as decision 86 records, so it never starts native execution.
Outside native execution, each entry point of a host space returns `RuntimeUnavailable`, and the factory gives the error `reified:RuntimeUnavailable`.
The test `host_runtime_fails_closed_outside_native_execution` of `reified/runtime.rs` covers this rule.
So `node eval` fails each example file that names a `rho:space:` URN, and 59 of the 73 files do.
The REPL service also makes no block.

#### 35.7.2 One example on the node

An example is an ordered list of files, and each file is one deploy, as in the harness of step S2.
The script runs the examples in the order of the manifest, and each file becomes one block.
For each file, the script runs three commands of the node command line on the internal gRPC port of the node:

1. `node deploy` signs the file as an owner-direct offer and sends it to the node.
2. `node propose` makes a block, and it prints the hash of the block.
3. `node show-block` prints the block. The script reads the signature, the flag `errored`, the phlo cost and the number of the block.

The block must hold exactly one deploy, and its signature must equal the deploy id that `node deploy` printed.
Each file before the last file of its example must not error.
A deploy expires 50 blocks after its valid-after block number (`deploy-lifespan`), and the node of phase A makes 70 blocks.
So the script gives each deploy the number of the last block as its valid-after block number.

The gate follows this algorithm.
The plan joins the manifest with the table of the harness, so the two cannot drift.
The check by kind is the check of Table 254.

```text
gate(manifest, table):
    plan := join(manifest, table)           -- the names, the files and their order must agree
    require: each result channel is named only by the files of its own example
    for phase in [A, B]:
        build the node of the phase         -- B: with the feature rholang/chromadb
        start a fresh standalone node       -- B: and a disposable ChromaDB server
        after := 0
        for each example e of the phase, in the order of the manifest:
            for each file f of e:
                id    := node deploy f, valid after block `after`
                hash  := node propose
                block := node show-block hash      -- one deploy, whose signature is id
                after := the number of block
                require block.errored = false, unless f is the last file of e
            verdict(e) := check(e, hash)           -- by the kind of e (Table 254)
        stop the node and the ChromaDB server
    control := read one passing values example with one more expected datum
    PASS iff each example passes and the comparison of the control fails
```

#### 35.7.3 The reads

The node command line has no command that reads the data at a name, and a new command would change `node/src`.
So the script reads with the gRPC method `exploratoryDeploy` of `casper.v1.DeployService`, through `grpcurl` and the server reflection of the node.
The method is a dry run on the native path at the state of a block, and it reverts its changes.
It returns the data at the first unforgeable name of its term.
A standalone node serves it, because `run-local/conf/standalone.conf` sets `dev-mode = true`.

The read term of an example makes a fresh name, `rf10Result`, as its first unforgeable name.
For each result channel and each arity, a persistent receive reads each datum of that arity on the channel.
It sends a record with the tag `a` to `rf10Result`, with the number of the channel, the arity and the value.
The term also sends one record with the tag `e` for each expected datum of the harness table.
The arity runs from 1 to the largest expected arity, and at least to 4.

```text
read_term(the result channels c_1 .. c_n, the expected datums E):
    K := max(4, the largest arity in E)
    new rf10Result:
        for i in 1 .. n, for k in 1 .. K:
            persistent receive of k values x_1 .. x_k on c_i:
                send ["a", i, k, v] on rf10Result   -- v = x_1 when k = 1, else [x_1, .., x_k]
        for each expected datum (i, k, v) in E:
            send ["e", i, k, v] on rf10Result
```

The script then compares the multiset of the records with the tag `a` and the multiset of the records with the tag `e`.
It compares each value as canonical JSON without the field `locallyFree`.
The equality of `Par` and `EList` in `models/src/lib.rs` also ignores that field, so the comparison agrees with the harness.

#### 35.7.4 The error examples

A block stores only the flag `errored` of a deploy, not its error.
So the script takes the code from a second dry run, of the last file of the example at the pre-state of its block.
The dry run returns the first error of the evaluation, and the script reads the code from the text `reified:<Code>` of that error.
An error example passes when its last block holds `errored: true` and the code equals the expected code of the harness table.

#### 35.7.5 The two phases

Phase A uses the default build of the node, and it runs the 68 examples that need no service.
Phase B uses a build with the feature `rholang/chromadb`, because only that build registers `rho:vectordb:embed` and `rho:vectordb:ann` ([decision 113](decision-register.md#decision-113)).
Phase B runs the two examples `vectordb-embed` and `vectordb-mirror`.
It starts a disposable ChromaDB server of the image that `docker/shard.yml` pins, with a new database, as `chroma-live.sh` does.
A server that does not start fails both examples of the phase, as [decision 59](decision-register.md#decision-59) requires.

The node embeds with its SBERT model, and the harness of step S2 uses a fake embedder.
So the gate checks only the shape of the reply of `vectordb-embed` ([decision 136](decision-register.md#decision-136)).
The reply must be one datum `[true, v, "all-MiniLM-L6-v2"]`, where `v` holds 384 values of type `Float32`.
The script reads the model and the dimension from `vectordb_services.rs`, so the check follows the code.

The first file of `vectordb-mirror` stores three records in a VectorDB space with a ChromaDB mirror.
The mirror writes the records after the commit of the block, through an asynchronous writer.
So before the second file, the script waits until the mirror holds a stable count of records that is not zero.
The wait stops after 60 s, and the comparison of the values stays the check.

#### 35.7.6 The limits of the gate

1. A node validates its own block without a replay, because play already computed the state (`validate_self_created`). So step S3 does not certify replay. The harness of step S2 certifies the native replay of each example.
2. The dry run returns only the first error of the evaluation. The harness of step S2 also checks that an error example gives exactly one error.
3. A persistent receive reads only the arities that the term names. The harness of step S2 compares all the data of each result channel, so it fails on a datum of another arity.
4. A dry run has at most 5,000,000 phlo and 15 s (`defaults.conf`). The reads and the error files of the examples use much less.

#### 35.7.7 The control and the result

The script runs one negative control, as the test `examples_reject_a_changed_expectation` of the harness does.
It reads the first passing values example of phase A again, with one more expected datum.
The comparison of that read must fail.
For each example, `records.txt` gets one line with the files, the block hashes, the `errored` flags, the phlo and the outcome.
Its last line is `node-cli examples: PASS=p FAIL=f (manifest n); control: <verdict>`.
The script exits with 0 only when each example of the manifest passes and the control passes.

*Table 254. The checks of step S3 by kind of example.*

| Kind | Examples | Check |
|---|---|---|
| Values | 35 in phase A, and `vectordb-mirror` in phase B | Each block holds `errored: false`. The records with the tag `a` and the records with the tag `e` are equal multisets. |
| Error | 32 in phase A | Each earlier block holds `errored: false`, and the last block holds `errored: true`. The dry run at the pre-state of the last block gives the expected `reified:<Code>`. |
| One of | `determinism-demo` in phase A | The block holds `errored: false`. The read gives exactly one datum, and it equals one of the three choices of the table. |
| Embedder | `vectordb-embed` in phase B | The block holds `errored: false`. The read gives one datum `[true, v, "all-MiniLM-L6-v2"]`, with 384 values of type `Float32` in `v`. |

*Table 255. The gates of step S3.*

| Gate | Result |
|---|---|
| `node-cli-examples.sh --plan-only` | 70 examples, 73 files, 68 examples in phase A and 2 in phase B. 38 result channels, each named only by its own example |
| `node-cli-examples.sh`, run 1 | 70 of 70 examples pass, 68 in phase A and 2 in phase B. The run took 489 s, and the two builds of the node took 366 s of it. |
| The negative control | The comparison of `queue-fifo` with one more expected datum fails, as required. |
| `shellcheck` of the script | No finding |
| `doc_lint.py` over every campaign document and every Reified section | No finding |
| The checkers of `checker-commands.txt` | The checkers leg gives `reified-rspaces ALL: PASS=50 FAIL=0 SKIP=0` in 94 s. The FIPS matrix checker passes 1,065 checks over 57 rows. |

### 35.8 The mutation controls of the final gates

Mutation analysis measures a test suite by the small changes of the code that the suite detects ([DLS78](#ref-dls78)).
Each such change is a mutant.
A harness applies one mutant at a time, runs the tests that the mutant names, and restores the source files.
A mutant fails tests when at least one of those tests fails, and otherwise it survives.
The final gates run the six harnesses of Table 227 on the Rust code of commit `cf4bcb410`.
Table 256 gives the result: each mutant of each harness fails tests, and each harness restores its sources.

*Table 256. The mutant harnesses in the final gates.*

| Harness | Mutants | Fail tests | Stale | Seconds |
|---|---|---|---|---|
| `mirror-mutants.py` | 17 | 17 | 0 | 2,005 |
| `vectordb-services-mutants.py` | 12 | 12 | 0 | 1,452 |
| `vector-ops-mutants.py` | 7 | 7 | 0 | 726 |
| `p7-mutants.py` | 10 | 10 | 0 | 820 |
| `tensor-mutants.py` | 6 | 6 | 0 | 602 |
| `vectordb-mutants.py` | 14 | 14 | 0 | 1,521 |

The mutant sets changed from Table 227 in these ways:

- `mirror-mutants.py` runs 17 mutants, not 34. Decisions 98 and 114 retired 20 mutants, and decision 98 added 3 (section 24.5).
- `vector-ops-mutants.py` runs 7 mutants, not 8, because decision 89 retired `process-unmetered` (section 17.4).
- `p7-mutants.py` runs 10 mutants, not 11. Decisions 89 and 90 retired one mutant each, and decision 90 added one (section 32.3).
- `vectordb-services-mutants.py` still runs 12 mutants. Decision 104 replaced `ann-checks-only-in-play` with `ann-replay-checks` (section 18.6).

Two jobs ran the harnesses.
The first job ran the legs of the aggregate gate, then `mirror-mutants.py` and the first run of `vectordb-services-mutants.py`.
The second job ran the other five rows of Table 256 in the order of the table, after the fixes of sections 35.8.1 and 35.8.2.

#### 35.8.1 A mutant that edits a comment

In the first job, 10 of the 12 mutants of `vectordb-services-mutants.py` failed tests, in 1,397 s.
`embed-not-recorded` and `ann-not-recorded` survived, although 7 and 6 tests failed on them in the run of Table 136a.
The hypothesis was that the old text of each mutant occurs only in a comment, so the mutant changes no code.
[Decision 127](decision-register.md#decision-127) changed `is_recorded_process` of `reified/system_channels.rs`, and a comment kept the text from before the change at that time.
The old text of both mutants occurred once in the file, inside that comment, so the hypothesis holds.

A mutant of this kind always survives, because its harness applies the edit and the code does not change.
So it can give a false survivor, but never a false kill.
The fix makes both mutants start at the signature `pub fn is_recorded_process(body: BodyRef) -> bool {` and span the two comparison lines after it.
`embed-not-recorded` removes the comparison with `EMBED_BODY_REF`, and `ann-not-recorded` removes the comparison with `ANN_BODY_REF`.
The function also accepts the recorded processes of the registered kinds through `kind_processes()`, and both mutants keep that line.

The library registers one kind, `VECTORDB_KIND`, with no process, and only the test kinds of `rholang/tests/reified_kind_plugin.rs` and `rholang/tests/reified_query_kind_plugin.rs` register processes.
So each mutant removes a process from the set that native execution reads.
It is not an equivalent mutant, which changes the code but not its behavior, so that no test can detect it.
In the second job, `embed-not-recorded` fails 7 tests and `ann-not-recorded` fails 6 tests, the same tests as in Table 136a.

#### 35.8.2 The static check of the mutant texts

A static check finds each mutant of this kind before a run.
It reads the edits of the six harnesses: 66 mutants with 68 edits.
For each edit, it counts the occurrences of the old text in the file of the edit.
The check is a script of the development host, outside the repository, so this algorithm defines it.

```text
check(the harnesses):
    for each mutant m of the harnesses:
        for each edit e of m:
            at   := the offsets of the old text of e in the file of e
            span := the text from the start of the line of at[0] to the end of the match
            state(e) := MISSING     when at is empty
                        AMBIGUOUS   when at has more than one offset
                        COMMENT     when each line of span starts with // after its blanks,
                                    or each line of span is blank
                        LIVE        otherwise
        verdict(m) := LIVE when state(e) = LIVE for each edit e of m, else STALE
    print each verdict, and the counts of LIVE and STALE
```

The first check found 65 live mutants and 1 stale mutant, `vector-not-packed` of `vector-ops-mutants.py`.
Decision 127 made `packs_arguments` a function that is not `const`.
The old text of the mutant matched only the comment that kept the text from before.
The fix names the new signature (section 17.4), and the second check found 66 live mutants and no stale mutant.

#### 35.8.3 The guard of the tree

A harness edits the source files in place, so a failed restore would change the tree that the later gates check.
So each job records three values before and after each harness: the commit of `HEAD`, the SHA-256 of `git status --porcelain` and the SHA-256 of `git diff HEAD`.
A difference stops the job, and the job keeps the status and the diff of the changed tree.
In both jobs, the three values after each harness equal the values before it, and each harness reports `restored=True`.

No test failed because of a time limit.
Each of the 54 test logs of the second job holds the line `finished in` of its suite.
The slowest suite took 78.6 s, in `vectordb-mutants.py`.

### 35.9 Step S11: the full gate set

Step S11 runs the full gate set of the campaign once, on a development host ([decision 137](decision-register.md#decision-137)).
The gate set checks the frozen candidate, which is the Rust code of commit `cf4bcb410`.
The later commits change only documents and the script of step S3, so their Rust code equals the frozen candidate.
Phase P11 holds the same gates: the full gates, the pin of the parser revision and the gate of the unchanged fixtures.
A leaf of the campaign closes at the tracker status claimed_done when each of its requirements and checks has passed.
The closure report in the tracker repeats the results of this section.

The commit of the A12 batch changes documents, the test `casper/tests/reified/n4.rs` and the comments of six Rust files, and it gives the candidate F'.
The job A12 checks F' with the gates of that change, and Tables 257, 258 and 260 give the job.

The gate set runs in this order:

1. The legs of the aggregate gate, the release tests of each crate, step S3, the mutant harnesses and the FIPS matrix.
2. The pin of the parser revision and `cargo deny`.
3. Phase P12, only after the user signals that F1r3lang is ready ([decision 65](decision-register.md#decision-65)). The user has not given that signal, so P12 does not run.
4. The terminal verification: the two tests of [I-14](decision-register.md#i-14) and an empty `git diff HEAD -- casper/src`.
5. The check of each result against the frozen candidate (section 35.9.1), the roll-up of the leaves, the cleanup and the closure report.

Ten jobs ran the gate set, and Table 257 names them.
Regression 1 ran before the fix batch of commit `cf4bcb410`.
Regression 2 ran eight crates again after the batch, so only the three other crates count from regression 1.

*Table 257. The jobs of the full gate set.*

| Job | Start | Tree at the start | What the job ran |
|---|---|---|---|
| Regression 1 | 2026-11-09 17:10 | `30dbcea11` with uncommitted changes | The release tests and the doc tests of each crate |
| Regression 2 | 2026-11-09 19:34 | `30dbcea11` with the fix batch | The release tests and the doc tests of eight crates, clippy, and three runs of the `reified_*` suites |
| Repin | 2026-11-09 22:05 | The tree of regression 2 with two test fixes | The pin of the parser revision and `cargo deny` |
| Fix check | 2026-11-09 22:48 | The tree of `cf4bcb410` before its commit | `cargo fmt`, clippy, the two fixed tests, 200 more runs of one test, and three runs of the `reified_*` suites |
| Gate job | 2026-11-09 23:10 | `cf4bcb410` with no change | The legs of the aggregate gate without `checkers`, two mutant harnesses and the live ChromaDB tests |
| Chain | 2026-11-10 09:43 | `cf4bcb410` with two changed documents | Five mutant harnesses, then step S3 |
| Checkers | 2026-11-10 11:35 | The documents of section 35.8 | The `checkers` leg |
| Benchmarks | 2026-11-10 11:38 | `dde077f81` with no change | The timed run of both benches |
| Terminal | 2026-11-10 12:20 | `dde077f81` with no change | The two tests of I-14, the diff of `casper/src` and `cargo deny` |
| A12 | 2026-11-11 16:41 | `085704154` with the A12 batch | `cargo fmt`, the check of the Rust diff, clippy, `cargo doc -p models`, the N4 suite and the `checkers` leg |

*Table 258. The gates of step S11.*

| Gate | Job | Result |
|---|---|---|
| The legs of the aggregate gate without `checkers` (Table 228) | Gate job | `reified-rspaces ALL: PASS=19 FAIL=0 SKIP=0` in 20,133 s. The 19 checks are 6 tools and 13 legs. `proofs` gives `PASS=122`, `tla` gives `PASS=806`, and the numeric receipt gives `PASS=182`. The three Z3 scripts, Sage and both benches pass. The examples pass 71 tests, loom 9 tests, and the `chromadb` build 121 and 17 tests. |
| The `checkers` leg | Checkers | `reified-rspaces ALL: PASS=50 FAIL=0 SKIP=0` in 94 s (Table 255). The closure report gives one more run on the final documents. |
| The live ChromaDB tests of `chroma-live.sh` | Gate job | 3 passed, 0 failed |
| The release tests of each crate | Regressions 1 and 2 | Table 259 |
| The doc tests of each crate | Regressions 1 and 2 | 3 passed, 0 failed, 2 ignored |
| `cargo fmt --all -- --check` | Fix check | No finding |
| `cargo clippy` with `-D warnings` on `rholang`, on `rspace_plus_plus` and on the workspace | Fix check | No finding |
| The `reified_*` suites, three runs | Fix check | Each run: 60 test binaries, 1,025 passed, 0 failed, 1 ignored |
| Step S3 through the node command line | Chain | 70 of 70 examples pass, and the control fails as required (Table 255) |
| The mutant harnesses | Gate job and chain | Each of the 66 mutants fails tests (Table 256) |
| The FIPS matrix checker | Checkers | 57 rows and 1,065 checks, no failure |
| The pin of the parser revision | Repin | `Cargo.toml` names revision `6548aec` of `rholang-rs`, and the `[patch]` section is gone. The lock changes only the sources of three parser packages. The checkout of the revision equals the tested parser in 661 of 661 files. |
| `cargo deny check bans licenses sources` | Terminal | `bans ok, licenses ok, sources ok` |
| `cargo deny check advisories` | Terminal | 15 errors in six packages: `crypto-bigint` 0.5.5, `pulldown-cmark` 0.13.4, `zip` 0.6.6 and 3.0.0, `zstd-safe` 5.0.2 and `zstd-sys` 2.0.16. The base lock `702496775` holds each package at the same version. The campaign does not fix the faults of other owners ([decision 70](decision-register.md#decision-70)), so this result is a record. |
| The two tests of I-14 | Terminal | 2 passed, 0 failed. The two constants at `HEAD` are those of merge 2 ([decision 112](decision-register.md#decision-112)). |
| `git diff HEAD -- casper/src` | Terminal | Empty |
| The timed run of the benchmarks of step S8 | Benchmarks | The run timed 155 cases with 10 samples each. Each of the 154 contract cases fits, and its phlo equals contract v2. [performance.md](performance.md) gives the results. |
| The Rust diff of F' against `085704154` | A12 | The changed Rust files are `n4.rs` and six files whose changed lines are all comments. No Cargo file changes. |
| `cargo fmt --all -- --check` on F' | A12 | No finding |
| `cargo clippy --workspace --all-targets -- -D warnings` on F' | A12 | No finding |
| `cargo doc -p models --no-deps` on F' | A12 | Five warnings, each on a line of the base `702496775`. No warning names a line of the campaign. |
| The N4 suite on F' (Table 208) | A12 | 4 passed and 0 failed in 129.4 s |
| The `checkers` leg on F' | A12 | `reified-rspaces ALL: PASS=49 FAIL=1 SKIP=0` in 91 s. Checker 26, `check-footprint.py --policy d112`, failed with 7 violations. The policy did not yet approve the changes of the batch to five files of the base, or the new file `verification/ignored-tests.json`. |
| `check-footprint.py --policy d112` on F', after the update of `footprint-policies.json` | A12 | 0 violations in 6,621 files. The check undoes each approved edit and compares the result with the digest of the base `702496775`. So each change of the batch to a file of the base is an approved edit. Checker 1 and checkers 10 to 16, which read the same policy, pass again. |
| Phase P12 | None | Not run, because the user has not signalled that F1r3lang is ready |

The release tests run under `cargo nextest` in release mode.
The nextest profile of the repository filters no test, so a skipped test is a test with the attribute `#[ignore]`.
Table 259 gives the counts of each crate, and the two notes under it explain the two failed tests.

*Table 259. The release tests of each crate.*

| Crate | Job | Run | Passed | Failed | Skipped |
|---|---|---|---|---|---|
| `rholang` | Regression 2 | 5,410 | 5,409 | 1 (note 1) | 79 |
| `casper` | Regression 2 | 2,200 | 2,199 | 1 (note 2) | 11 |
| `rspace_plus_plus` | Regression 2 | 838 | 838 | 0 | 7 |
| `models` | Regression 2 | 550 | 550 | 0 | 1 |
| `node` | Regression 2 | 455 | 455 | 0 | 1 |
| `comm` | Regression 2 | 410 | 410 | 0 | 0 |
| `block-storage` | Regression 2 | 242 | 242 | 0 | 0 |
| `rho-pure-eval` | Regression 2 | 40 | 40 | 0 | 0 |
| `shared` | Regression 1 | 161 | 161 | 0 | 0 |
| `crypto` | Regression 1 | 134 | 134 | 0 | 0 |
| `graphz` | Regression 1 | 48 | 48 | 0 | 0 |

1. `reified_rehydrate::reified_factory_theory_argument` expected the record 1 at the head of a queue. The creation of the queue runs `a!(1)` and `a!(2)` as parallel tasks, and racing sends take their places in arrival order ([decision 93](decision-register.md#decision-93)). So the head is 1 or 2, and 200 runs before the fix gave only these two values. The test now accepts either value, and the old assertion stays as a comment. The fix check ran the test once, then 100 runs pinned to one CPU and 100 runs without a pin, with no failure.
2. `genesis::contracts::block_data_contract_spec` failed because its genesis build took more than its limit of 30 s. The build took 50.6 s under the load of the full suite. Alone, the test passed three times out of three, in 8.1 s, 7.9 s and 8.3 s. The test and its limit are equal to the base `702496775`, so the campaign does not change them ([decision 70](decision-register.md#decision-70)).

The release tests ran on the frozen candidate. In the Rust code, F' changes the N4 tests and comments only, so the other counts of Table 259 hold for F'.
The job A12 ran the N4 suite again (Table 258).

#### 35.9.1 The check of each result against the frozen candidate

A result holds for the frozen candidate when the job ran on the Rust code of `cf4bcb410`.
A changed document does not change a result of the Rust code.
So the check compares the Rust code, the Cargo files and the inputs of each gate.
Most jobs record their tree at the start: the commit of `HEAD`, the SHA-256 of `git status --porcelain` and the SHA-256 of `git diff HEAD`.
The guard of section 35.8.3 records the same three values.

The check follows this algorithm:

```text
check(job):
    if diff(job) is empty and HEAD(job) is cf4bcb410 or dde077f81:
        EQUAL                                  -- dde077f81 changes no Rust file
    else if HEAD(job) is cf4bcb410:
        T := cf4bcb410 with the saved copies of the files that changed before the job
        require sha256(git diff cf4bcb410 T) = the recorded sha256 of diff(job)
        EQUAL when T changes no Rust file, no Cargo file and no input of a gate
    else:                                      -- an older HEAD, or no record
        L := the tracked files whose modification time is after the start of the job
        EQUAL for the inputs of the job that are not in L
        each file of L needs its own reason    -- a later fix, the pin, or a restore of a harness
```

The last branch assumes that no tool changed a tracked file and kept its old modification time.
The tracked tree at `dde077f81` has no change, so a file that is not in L held its current content during the job.
A file that left the index after the start of a job has no modification time to check.
Only four Python scripts left the index after merge 2, they stay on the disk, and no Rust test reads them.
Table 260 gives the result of each job.

*Table 260. The tree of each job and the frozen candidate.*

| Job | Tree record | Relation to the frozen candidate |
|---|---|---|
| Regression 1 | `30dbcea11` with a changed tree | No file of `crypto`, `shared`, `graphz` or the root Cargo files changed after the start. `crypto` depends only on `shared`, and `shared` and `graphz` depend on no crate of the workspace. So their results hold. |
| Regression 2 | `30dbcea11` with a changed tree | After the start, two test files changed, for note 1 and for one lint fix. The pin changed the Cargo files. The fix check covers both test files, and the repin covers the pin. The other later changes are documents and formal files, and no Rust test of these crates reads them. |
| Repin | The diff of the lock | Three source lines change, and the parser files are equal. |
| Fix check | None | No tracked file changed between its start and the commit of `cf4bcb410` at 23:09. From the commit to the first harness of the gate job, only the script of step S3 changed, and it was not tracked then. That harness saw `cf4bcb410` with no change, so the fix check ran on the frozen candidate. |
| Gate job | `cf4bcb410` with no change | Equal |
| Chain | `cf4bcb410` with a changed tree | A tree built from `cf4bcb410` and the saved copies of `decision-register.md` and `verification.md` gives the recorded SHA-256 of the diff. So only these two documents had changed. |
| Checkers | None | Its documents changed after the job. The final run of the closure report checks the final documents. |
| Benchmarks | `dde077f81` with no change | Equal |
| Terminal | `dde077f81` with no change | Equal |
| A12 | `085704154` with the A12 batch | F' differs from the frozen candidate in `n4.rs` and in the comments of six Rust files, and the job checks this. Comments change no compiled code. So each result of the frozen candidate holds for F', and the job ran the N4 suite again. |

#### 35.9.2 The skipped tests

[Decision 13](decision-register.md#decision-13) asks the workspace regression gate to skip the tests with the attribute `#[ignore]` by exact name and to record their reasons.
The record [`verification/ignored-tests.json`](verification/ignored-tests.json) names each test that the release tests of Table 259 skip.
Each row gives the crate, the file, the line, the name of the test, its test binaries, its origin and its reason.
The record holds 91 tests, and the release tests skip 99 runs.
Three files also compile into the target `tests/mod.rs` of their crate, so their eight tests run in two binaries.
For each crate, the runs of the record equal the skipped count of Table 259.

The base `702496775` has 90 of the tests, each with the same attribute in the same file.
The campaign adds one test, `reified_ordinary_regression_r3_measure_witnesses`, which measures the witnesses of the aliased join of `R3_GREEDY_DATA` and runs only with `--ignored`.
The attribute text gives the reason of 87 tests, and the comment above the test gives the reason of two tests.
The code of the other two tests states their reason, and the record cites it.
The nextest profile filters no test, so the skipped set is the set of the attribute, and the record names each member of that set.

*Table 261. The skipped tests of each file.*

| File | Tests | Runs | Origin | Reason |
|---|---|---|---|---|
| `rholang/tests/tests/fs_wal/observation.rs` | 31 | 31 | Base | A triage of a gap in the replay harness of a leader and a follower |
| `rholang/tests/tests/fs_wal/mutation.rs` | 29 | 29 | Base | The same triage |
| `rholang/tests/fs_wal_spec.rs` | 4 | 4 | Base | The same triage |
| `rholang/tests/fileio_replay_spec.rs` | 4 | 8 | Base | The same triage |
| `rholang/tests/replay_memory_profile_spec.rs` | 1 | 2 | Base | A manual memory profile |
| `rholang/tests/reified_ordinary_regression.rs` | 1 | 1 | Campaign | A measurement of the witnesses of an aliased join |
| `rholang/src/rust/interpreter/io/nss.rs` | 2 | 2 | Base | Smoke tests that need a `root` account with uid 0 |
| `rholang/src/rust/interpreter/io/verify.rs` | 1 | 1 | Base | A helper that regenerates the 11 pins of `stable_hash` |
| `rholang/src/rust/interpreter/accounting/monetary_allocation/funding_family_optimizer_tests.rs` | 1 | 1 | Base | A measurement that can take hours (DR-131, ruling D-K) |
| `casper/tests/merging/conflict_detection_perf_spec.rs` | 3 | 3 | Base | Performance benchmarks |
| `casper/tests/block_creator_memory_profile_spec.rs` | 2 | 2 | Base | A manual memory profile |
| `casper/tests/batch2/clique_oracle_test.rs` | 1 | 1 | Base | A diagnostic of the growth of the clique oracle |
| `casper/tests/batch2/floor_of_view_test.rs` | 1 | 1 | Base | A diagnostic of the growth of the floor of view |
| `casper/tests/batch2/loss_priority_spec.rs` | 1 | 1 | Base | An expected failure that marks a bias of the base (issue 294) |
| `casper/tests/batch2/map_cell_convergence_spec.rs` | 1 | 1 | Base | A soak of more than 400 blocks |
| `casper/tests/batch2/rholang_build_test.rs` | 1 | 1 | Base | A genesis with 1,000 vaults |
| `casper/tests/genesis/contracts/fileio_examples_spec.rs` | 1 | 1 | Base | A triage: the test does not reach its assertion |
| `rspace++/tests/concurrent_rspace_test.rs` | 3 | 6 | Base | Timing-sensitive tests that must run alone |
| `rspace++/src/rspace/merger/channel_change.rs` | 1 | 1 | Base | A pin of finding A, the non-associative max-union combine |
| `models/tests/record_decoder_malformed.rs` | 1 | 1 | Base | A child process of the gate of malformed input |
| `node/tests/soak_observer.rs` | 1 | 1 | Base | A child process of a soak test of the same file |
| Total | 91 | 99 | | |

The campaign changes the attribute of no test of the base.
Each file of the base has the same number of `#[ignore]` attributes at `702496775` and at the candidate.

### 35.10 Step S9: the legacy defects D1 to D13

The [design ledger](design-record/2026-08-15-design-ledger.md) of the campaign lists 13 defects of the legacy branch, D1 to D13, in its defect register.
The ledger requires that the migration resolves each of them, and it plans a map of their resolutions for this dossier.
Design v2 of the phase asks for that map in step S9, and Table 262 gives it.

The branch builds the spaces again on the one host RSpace, which owns checkpoint, replay and reset ([I-1](decision-register.md#i-1)).
The legacy modules, for example `generic_rspace.rs` and `registry.rs`, do not exist on the branch.
So a deletion closes some defects, and a new design closes the others.
A gate keeps each defect closed: it fails when its defect comes back.

A gate is a test, a Rocq theorem, a TLA+ invariant, or a checker of `checker-commands.txt`, for example a rule of `doc_lint.py`.
A token is a pattern of the key `forbidden_non_test` of `complete-policies.json`.
`check-complete.py` fails when a phase source holds a token outside its test region.
An Unsafe control is a TLC configuration that restores the legacy behavior.
The TLA+ gate passes only when the control refutes exactly the invariant that the row names.
A bare `.v` file is in `formal/rocq/reified_rspaces/theories`, and a bare `.tla` file is in `formal/tlaplus/reified_rspaces`.

The table gives D13 eight rows, D13a to D13h, because the ledger groups eight smaller defects under it.
The ledger also maps each defect to a fix of its early plan.
Where a later decision differs from that map, the later decision is in force, and the table follows it.
For example, [decision 102](decision-register.md#decision-102) replaces the canonical tie order of D5 with a random pick in play, which replay follows.
A later round of the ledger also replaces the lazy channel of `rank("all")` with the query param `results = "all"`, so D2 has no mechanism left.

*Table 262. The legacy defects and their resolutions.*

| Defect | Legacy behavior | Resolution | Gate |
|---|---|---|---|
| D1 | A random UUID as the id of a new space, so a replay derived another id | [I-19](decision-register.md#i-19): the factory derives the space id from the random state of the call, under the namespace tag of [decision 7](decision-register.md#decision-7) (rules SM-1 and DT-2). `derive_space_id` (`rholang/src/rust/interpreter/spaces/types/id.rs:13`) computes it. | `space_id_is_the_space_id_purpose_draw_of_the_call` (`rholang/src/rust/interpreter/spaces/types/id.rs:33`)<br>`n1_parked_wake_across_deploys_replay_equal` (`rholang/tests/reified_n1_replay.rs:164`)<br>The token `Uuid`<br>`UuidUnsafe.cfg` refutes exactly `ReplayPrefixEqual` (`CheckpointReplay.tla:1011`) |
| D2 | A UUID name and an empty random state for each lazy result channel | Deleted: no lazy result channel exists. A list query binds one value, the list of its records (rule VD-6). The shared function `list_data` (`rholang/src/rust/interpreter/spaces/disciplines/query.rs:555`) keeps the random state of one member and merges the random states of more members in delivery order. The VectorDB discipline calls it (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:890`). | `rspace_list_random_state_zero_one_and_two_members` (`rholang/tests/reified_vectordb.rs:3514`)<br>`n1_k_comm_replay_equal` (`rholang/tests/reified_n1_replay.rs:264`)<br>`space_native_vectordb_replay_equal` (`rholang/tests/reified_native_spaces.rs:1261`)<br>The token `Uuid` |
| D3 | `Produce::default()` events on three produce-match paths, and space state outside the block hash | The spaces keep their records in the host RSpace ([I-1](decision-register.md#i-1), [decision 19](decision-register.md#decision-19)), so the block hash covers the space state. A space transaction makes the observer calls and the events of the equivalent host program ([M-3](decision-register.md#m-3), rule DT-6). Every produce identity comes from `Produce::create`. | `commit_trace_eq_host` (`EventCorrelation.v:5518`)<br>`coverage_commit` (`EventCorrelation.v:8088`)<br>`two_block_replay_preserves_roots` (`EventCorrelation.v:8227`)<br>`space_event_coverage_debug_assert` (`rholang/tests/reified_cross_block_merge.rs:456`)<br>`space_determinism_merge_trace_roots_are_pinned` (`rholang/tests/reified_cross_block_merge.rs:423`)<br>The token `Produce::default()` |
| D4 | A VectorDB clone that stored its records again in HashMap order and did not reset `next_id` | Deleted: the VectorDB records live in the host RSpace, with their metadata in the envelope of [M-2](decision-register.md#m-2). A record id is the hash of its source produce (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:40`), and no `next_id` exists. A soft revert gives back the hot store of the soft checkpoint. | `soft_revert_after_prefix_failure` (`Checkpoint.v:1297`)<br>`prop_soft_revert_restores_the_parent` (`rspace++/tests/reified_checkpoint_props.rs:406`)<br>`space_vector_discipline_restart_keeps_values_ties_and_order` (`rholang/tests/reified_vectordb.rs:3229`) |
| D5 | Unordered iteration in the PathMap candidates, the checkpoint hash, the visits of `find_and_remove` and the NaN ties of `max_by` | Rule DT-1 names the order of every choice. A head-only collection orders its entries by their order and their bytes, and a PathMap receive visits the paths in key order (rule PS-5). A bag, a set and a VectorDB pick at random in play, and replay follows the recorded pick ([decision 102](decision-register.md#decision-102), [decision 124](decision-register.md#decision-124)). The trait member `Discipline::RANDOM_PICKS` (`rholang/src/rust/interpreter/spaces/generic.rs:945`) marks these kinds. The checkpoint root does not depend on the order of the records, and a VectorDB space refuses a NaN with `NonFiniteValue`. | `checkpoint_root_order_independent` (`Checkpoint.v:1116`)<br>`prop_permuted_parents_share_roots` (`rspace++/tests/reified_checkpoint_props.rs:398`)<br>`candidate_order_total` (`PathMapPrefix.v:1016`)<br>`prop_candidates_cover_the_prefix_in_key_order` (`rholang/src/rust/interpreter/spaces/pathmap/delivery.rs:1036`)<br>`space_pick_helpers_put_the_named_candidates_first_in_replay` (`rholang/src/rust/interpreter/spaces/generic.rs:10535`)<br>`selection_total_order` (`Similarity.v:1169`)<br>`space_vectordb_errors_have_their_codes` (`rholang/tests/reified_vectordb.rs:910`) |
| D6 | `WildcardMatch` in every factory space, so a receive took any datum | P4 design B.5: a space matches with the injected matcher of its host, which host play and replay also use. `SpaceMatcher::new` (`rholang/src/rust/interpreter/spaces/matching.rs:30`) takes it from the store. | `pattern_enforcement_hashmap_bag` (`rholang/tests/reified_pattern_enforcement.rs:396`)<br>`prop_pattern_enforcement_any_wired_family` (`rholang/tests/reified_pattern_enforcement.rs:913`)<br>`space_matching_binds_with_the_injected_matcher` (`rholang/src/rust/interpreter/spaces/matching.rs:166`)<br>The token `WildcardMatch`<br>`WildcardUnsafe.cfg` refutes exactly `PatternEnforcement` (`GenericRSpace.tla:583`) |
| D7 | `use_blocks`, hyperparams and pattern modifiers that the sorters cloned but did not score or sort | [Decision 112](decision-register.md#decision-112) carries the syntax in protobuf fields instead of the marker tuples of [decision 18](decision-register.md#decision-18). The sorter scores and sorts each field with `USE_BLOCK`, `SEND_PARAMS`, `QUERY_SPEC` and `SPACE_ANNOTATION` (`models/src/rust/rholang/sorter/score_tree.rs:352-358`). The named params have one canonical order. | `sorter_canonical_forms_match_the_golden_fixture` (`models/tests/sorter_canonical_golden.rs:825`), with the rows `send/params`, `bind/query-spec`, `new/space-types` and `par/use-blocks`<br>`canon_map_permutation_invariant` (`SyntaxFields.v:826`)<br>`named_params_canonical` (`SyntaxFields.v:1089`) |
| D8 | A seq guard that checked a claim and then inserted it, and a racy `fetch_add` and `store` at the wrap of a cyclic array | Seq: each channel of a seq space has one claim ([decision 73](decision-register.md#decision-73)). An operation may use the channel only when the last use is in its causal history (rule QF-15, [decision 91](decision-register.md#decision-91)). It stores its claims only after its commit (rule QF-17). `SeqClaims` (`rholang/src/rust/interpreter/spaces/ephemeral.rs:313`) holds the claims. Array: the allocator record holds the next index, and one allocation is one job over its lock keys (rules AL-1 and AL-2). Two branches that allocate from one space consume one produce of the record, so a merge never gives one index to both (rule AL-5). The trait member `OuterStore::allocate` (`rholang/src/rust/interpreter/spaces/generic.rs:789`) stages each allocation. | `SeqGuardToctouUnsafe.cfg` refutes exactly `SeqCausalChain` (`SpaceCoordination.tla:450`)<br>`prop_seq_claim_causal_chain` (`rholang/tests/reified_seq.rs:541`)<br>`loom_seq_guard` (`rholang/tests/loom_reified.rs:598`)<br>`LazyAllocatorUnsafe.cfg` refutes exactly `NoDuplicateIndex` (`CounterConflict.tla:343`)<br>`space_array_cyclic_allocator_identities_unique` (`rholang/tests/reified_array_vector.rs:569`)<br>`space_allocator_cyclic_array_wraps_modulo_its_size` (`rholang/src/rust/interpreter/spaces/allocator.rs:327`) |
| D9 | `try_lock().unwrap()` on the space mutexes, which panicked under contention | A space transaction waits for its locks in two phases, and it takes each phase in one sorted call ([decision 94](decision-register.md#decision-94)). It never tries a lock, so contention makes it wait. No `try_lock` remains in `reduce.rs`, the Reified sources or the substrate. | `NoDeadlock` (`JoinScopeLock.tla:486`), which `PhaseBSplitUnsafe.cfg` and `PhaseAAfterPhaseBUnsafe.cfg` refute<br>`loom_space_routing` (`rholang/tests/loom_reified.rs:343`)<br>The token `.unwrap()`, with the key `allowed_expect`, which allows only a lock `expect` |
| D10 | A matrix path that fired the first continuation and not the matched one, removed a waiter by pattern equality, and scored by cosine only | [I-9](decision-register.md#i-9): no matrix path exists, and the kernels are sequential. The driver and the join engine run the same functions `eligible` and `list_selection` of the VectorDB discipline. The join engine calls them through the steps `QueryWindow::eligible` and `QueryWindow::list_selection` (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:481`, `507`). An offer fires the first waiter in pick order whose own query admits the datum and whose pattern binds it (`first_offer_target`, `rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:1527`). A fire removes the byte-equal waiter (`remove_continuation`, `rspace++/src/rspace/space_store_handle.rs:1917`). | `waiter_removal_by_record_identity` (`ContinuationCollection.v:273`)<br>`pattern_equality_removal_can_remove_another_waiter` (`ContinuationCollection.v:289`), the counterexample of the legacy removal<br>`vdb_no_pending_match` (`VectorDbDiscipline.v:662`)<br>`prop_bag_waiter_removal_by_record_identity` (`rholang/tests/reified_bag.rs:2965`)<br>`prop_vectordb_no_pending_match` (`rholang/tests/reified_vectordb.rs:2327`), on the driver and on the join engine<br>`space_similarity_topk_reference_cases_through_the_space` (`rholang/tests/reified_vectordb.rs:3082`) |
| D11 | A checkpoint that dropped the persist flags (`(a, false)`), the installs and the log | The spaces keep their records in the host RSpace, and the host checkpoints do not change ([I-1](decision-register.md#i-1), [I-4](decision-register.md#i-4)). A reset gives back every record of the checkpoint with its persist flag. The rig accepts exactly the log of play and reproduces play. | `checkpoint_restore_preserves_persist` (`Checkpoint.v:998`), whose headline note says that D11 cannot occur<br>`checkpoint_reset_restores_store` (`Checkpoint.v:926`)<br>`rig_and_reset_replays_the_log` (`Checkpoint.v:1187`)<br>`prop_checkpoint_keeps_persistent_data` (`rspace++/tests/reified_checkpoint_props.rs:391`) |
| D12 | A dead parallel `SpaceRegistry` that read `SystemTime::now`, a charging agent and a phlogiston meter beside the interpreter costs, and an always-on VectorDB feature flag | Registry: not ported. The test-port ledger retargets or drops every row of the registry, the charging agent and the phlogiston meter. Gas: the phlo of a space operation comes only from the observer calls of its staged produces, consumes and COMMs ([M-3](decision-register.md#m-3), rule DT-4). [Decision 89](decision-register.md#decision-89) removed the host-work metering of the spaces, and [decision 90](decision-register.md#decision-90) deleted the legacy charges of Option P. Flag: the VectorDB space type exists in every build, and only `embed` and `ann` need the feature `chromadb` ([decision 113](decision-register.md#decision-113)). | `prop_bag_observer_calls_equal_host` (`rholang/tests/reified_bag.rs:2831`)<br>`queue_parity_fifo_and_peek_restore` (`rholang/tests/reified_queue_parity.rs:567`)<br>`p6_processes_have_the_table_values` (`rholang/src/rust/interpreter/reified/system_channels.rs:786`)<br>`check-test-port-ledger.py` |
| D13a | Stale comments and documents | The tokens `TODO`, `FIXME`, `todo!` and `unimplemented!` fail in a phase source. The rules `link`, `rocq-cite` and `rust-cite` of `doc_lint.py` fail on a stale link or citation in the campaign documents. The leaf `rrs-final-claims-audit` audited the claims once (decision 131). | The four tokens<br>`link` (`scripts/verify-reified/doc_lint.py:171`), `rocq-cite` (`scripts/verify-reified/doc_lint.py:186`) and `rust-cite` (`scripts/verify-reified/doc_lint.py:187`)<br>No rule checks a claim in prose |
| D13b | A `ttl` send param that the documents advertised and the code did not implement | No `ttl` exists in the code. The trait member `Discipline::SEND_PARAMS` (`rholang/src/rust/interpreter/spaces/generic.rs:902`) closes the send keys of each discipline. `check_params` (`rholang/src/rust/interpreter/spaces/generic.rs:4815`) refuses an unknown key with `UnknownParam` before any staging. The follow-up `rrs-fu-send-ttl` tracks the feature. | `space_engine_checks_params_and_queries_before_the_bump` (`rholang/src/rust/interpreter/spaces/generic.rs:8225`)<br>`space_factory_kwargs_unknown_param_with_suggestion` (`rholang/tests/reified_families.rs:939`)<br>`space_factory_schemas_cover_the_wired_families` (`rholang/src/rust/interpreter/spaces/factory/defaults.rs:289`) |
| D13c | `rank("all")` in the documents only | The query param `results = "all"` implements the request with no lazy channel. A list receive binds one value, the list of all eligible records in selection order (rule VD-6). | `prop_vectordb_list_is_ordered_and_complete` (`rholang/tests/reified_vectordb.rs:2419`)<br>`space_vectordb_bounds_select_the_eligible_records` (`rholang/tests/reified_vectordb.rs:583`) |
| D13d | `sim("boost")` in the documents only | No `boost` query form exists in the code, and no document outside the ledger names it. The trait member `Discipline::QUERY_PARAMS` (`rholang/src/rust/interpreter/spaces/generic.rs:906`) closes the query keys of each discipline. `check_params` (`rholang/src/rust/interpreter/spaces/generic.rs:4815`) refuses an unknown query key with `UnknownParam` before any staging. | `space_engine_checks_params_and_queries_before_the_bump` (`rholang/src/rust/interpreter/spaces/generic.rs:8225`) |
| D13e | A `priorityqueue(N)` URN param that the code ignored, with three levels and growth on demand | [I-10](decision-register.md#i-10): the constructor param `priorities` is an optional upper bound, and no storage exists for each level. The URN has no param slot, because `SpaceInner::parse` (`models/src/rust/space_factory_urn.rs:138`) matches an inner name exactly. | `pq_no_level_storage` (`PriorityQueue.v:3908`)<br>`prop_pq_no_level_storage` (`rholang/tests/reified_priority_queue.rs:3219`)<br>`space_disciplines_pq_priorities_bound_rejects` (`rholang/tests/reified_priority_queue.rs:769`)<br>`space_urn_factory_rejects_invalid_forms_and_pairs` (`models/tests/space_factory_urn.rs:169`)<br>The token `ensure_capacity` |
| D13f | A 4-byte little-endian framing of the modifiers | [Decision 112](decision-register.md#decision-112): the protobuf messages `SendParams` and `QuerySpec` carry the params and the query in the fields `Send.params` and `ReceiveBind.query_spec` (`models/src/main/protobuf/RhoTypes.proto:191`, `207`). Each decoder inverts its encoder and refuses a field that is not canonical. | `field_encode_injective` (`SyntaxFields.v:973`)<br>`field_decode_encode` (`SyntaxFields.v:1017`)<br>`reified_encoding_roundtrip` (`models/tests/reified_encoding.rs:138`)<br>`decoders_reject_each_noncanonical_field` (`models/tests/reified_encoding.rs:634`) |
| D13g | A `TypeId` pointer cast for theory validation | The config of a space holds the content identity of its theory, never a handle (rules TH-2 and TH-2a, [decision 74](decision-register.md#decision-74)). Each config read resolves the identity to a checker by a function of the identity alone (rule TH-3). The trait `SpaceTheory` (`rholang/src/rust/interpreter/spaces/theory/mod.rs:101`) and `resolve` (`rholang/src/rust/interpreter/spaces/theory/mod.rs:123`) replace the cast, and no `TypeId` remains in `rholang/src`. | `resolve_identity_deterministic` (`TheoryAdmission.v:587`)<br>`identity_bytes_roundtrip` (`TheoryAdmission.v:822`)<br>`prop_resolve_identity_deterministic` (`rholang/tests/reified_theory.rs:992`)<br>`theory_identity_persisted_no_handle` (`rholang/tests/reified_theory.rs:627`)<br>`theory_builtins_resolve_only_the_structural_identities` (`rholang/src/rust/interpreter/spaces/theory/builtin.rs:344`) |
| D13h | HNSW and SQ8 configs that the code parsed and search never used | [Decision 52](decision-register.md#decision-52): the exact engine decides every match, and ChromaDB is the optional search backend of the space, so no index config exists. The test-port ledger drops the legacy HNSW and SQ8 tests for this reason. The only HNSW text in the code is the ChromaDB metadata key `hnsw:space` (`rholang/src/rust/interpreter/reified/vectordb_services.rs:438`). The follow-up `rrs-fu-hnsw-ann` tracks HNSW and SQ8 indexing. | `space_factory_schemas_cover_the_wired_families` (`rholang/src/rust/interpreter/spaces/factory/defaults.rs:289`), which pins the VectorDB keys `capacity`, `dimensions`, `metric` and `mirror`<br>`check-test-port-ledger.py`, which finds the successor `vectordb_ann_ids_feed_the_exact_query` (`rholang/tests/reified_vectordb_chroma.rs:983`) |

Only D13a has document rules as its gate, and no test or proof.
The `doc_lint.py` rules `link`, `rocq-cite` and `rust-cite` fail on a stale link or citation, and four tokens fail on a marker in code.
No rule finds a stale claim in prose, so a stale claim can come back with no failure.
Design v2 planned the rule `stale-claim` for this purpose, but the claims gate is the leaf `rrs-final-claims-audit` (decision 131), which audited the claims once.
The registry part of D12 also rests on a document checker, `check-test-port-ledger.py`.
D13b, D13c and D13d have code gates only, so no rule stops a document that advertises `ttl`, `rank("all")` or `sim("boost")` again.

## 36. The kind seams work: packages KP-1 to KP-5

The kind seams work lets a new [space kind](glossary.md#space-kind) plug into the node without an edit of a shared layer.
A seam is a place where a space kind gives its own behavior: a trait item or a row of the registry.
The work follows the kind seams plan [[KSPLAN](decision-register.md#ref-ksplan)], and [decisions 138 to 152](decision-register.md#decision-138) record the answers of the user.
The register entry [Labels of decisions 138 to 152](decision-register.md#terms-used-in-this-register) defines the labels KP and KR of this section.

This section holds the evidence of the packages KP-1 to KP-5, and of the two commits of decisions 149 and 152.
Three documents describe the result, and this section links them and does not repeat them:

- The [specification](specification.md#12-space-kinds) states the rules of a space kind in its section 12. Table 9 of its [section 7](specification.md#7-conformance) maps each rule to its tests.
- The [design](design.md#n21-the-seams-of-a-space-kind) describes the seams in its section N21.
- The [kind author guide](kind-author-guide.md) builds two kinds that a test registers, and it explains each seam with their code.

No formal model states a rule of a space kind ([decision 144](decision-register.md#decision-144)).
So this section has no [headline](glossary.md#headline) and no model run.
Its evidence is a parse-tree proof, the gates of the code packages, and the new tests.
Each measured count comes from a note of the [pgmcp](glossary.md#pgmcp) tracker or from the message of a commit, and each sub-section names its sources.
Package KP-6 writes the documents, and package KP-7 updates the pins and runs the final verification one time ([decision 146](decision-register.md#decision-146)).
This section holds no result of package KP-7.

Table 263 lists the packages with their commits.
Each commit is on the branch `feature/reified-rspaces`, after the commit `df25662c3` of the closed campaign ([decision 139](decision-register.md#decision-139)).
The table has the order of the commits, so package KP-4 comes before package KP-3.

*Table 263. The packages of the kind seams work and their commits.*

| Package | Content | Decisions | Commit | Changed files |
|---|---|---|---|---|
| KP-1a | The removal of the retired comment text of the Rust files | [141](decision-register.md#decision-141), [143](decision-register.md#decision-143) | `7cd704a65` | 167 |
| KP-1b | The shift of the Rust line citations in the documents and in the formal files, and the correction of 11 sentences | [141](decision-register.md#decision-141), [144](decision-register.md#decision-144) | `bd1fa7f33` | 48 |
| KP-2 | The [commit capture](glossary.md#commit-capture) and the [commit effect](glossary.md#commit-effect), in place of the mirror fields of shared code | [138](decision-register.md#decision-138) | `284405983` | 10 |
| KP-4 | The registry seams of a kind: the derived URN, the alias, the [kind handler](glossary.md#kind-handler), the [param rule](glossary.md#param-rule), the [creation rule](glossary.md#creation-rule), the config entries and the [kind prelude](glossary.md#kind-prelude) | [145](decision-register.md#decision-145) | `d4cdbcb3a` | 15 |
| KP-3 | The trait `QueryWindow` of the [query window](glossary.md#query-window), and the [engine route](glossary.md#engine-route) | [138](decision-register.md#decision-138), [142](decision-register.md#decision-142) | `a9d05378b` | 20 |
| KP-5a | The [kind kit](glossary.md#kind-kit) and the [kind profiles](glossary.md#kind-profile) | [146](decision-register.md#decision-146) | `27f389cd1` | 17 |
| A test change | The embed replay test accepts both fail-closed verdicts of native replay | [147](decision-register.md#decision-147) | `e468cada4` | 1 |
| KP-5b | The proof kind, a test kind that selects records by a query of its own | [138](decision-register.md#decision-138) | `8c0b4ec0e` | 2 |
| KP-5c | The engine read of each query of a join, the shared list value, and two default steps of the query window | [148](decision-register.md#decision-148) | `cdca703d2` | 5 |
| A comment line | The commented module line `mod space_replay;` of `rspace++/src/rspace/replay_rspace.rs`, which the removal of package KP-1a took | [141](decision-register.md#decision-141) | `966811367` | 1 |
| Doc comments | The four doc comments of `spaces/join.rs` and `spaces/disciplines/query.rs` that did not agree with the code | [149](decision-register.md#decision-149) | `c1fad2499` | 2 |
| Tests | The tests of five fail-closed facts of the kind seams | [152](decision-register.md#decision-152) | `4db76675f` | 4 |

Figure V4 shows the work as one flow, in the order of the commits of Table 263.
It gives the edits of each package, the evidence of each edit, the gates and the commits.
A split of the flow shows edits or checks that do not depend on each other.

![Activity diagram from the top to the bottom, in the order of the commits. Package KP-1a removes the retired comment text of 167 Rust files in five steps. A parse-tree check after each step, the format check and a cargo check are its evidence, and the commit 7cd704a65 holds it. Package KP-1b shifts the Rust line citations of 15 documents, 1 JSON file, 20 Rocq files and 12 TLA+ modules. Its evidence is that 32 formal files equal their earlier text outside their comments and that 48 checker commands exit with 0. The commit bd1fa7f33 holds it. Gate A serves the packages KP-2 and KP-4, which do not depend on each other. The gate runs the format check, 597 library tests, 6 test binaries, the tests of models and the chromadb leg. The commits 284405983 and d4cdbcb3a follow. Gate B serves package KP-3 with the format check, 582 library tests, 7 test binaries with 151 tests and the chromadb leg. It finds that the embed replay test has two valid verdicts, and the commit a9d05378b follows. Gate C serves package KP-5a, the test change of decision 147 and package KP-5b. The evidence of package KP-5a is a text equality test with 3,234 comparisons and a scratch run over the 32 built-in families. In the scratch run 17 of 290 checks fail, three fixes follow, and the permanent test then passes each of its runs. Package KP-5b adds the proof kind with 18 tests, and 20 repeated runs of the two plug-in binaries pass their 23 tests. After the test change, the embed replay test alone passes 100 of 100 runs, also on one CPU core. Gate C runs the format check, 18 test binaries with 327 tests and the chromadb leg. The commits 27f389cd1, e468cada4 and 8c0b4ec0e follow. Package KP-5c has a red run on the engine of the commit 8c0b4ec0e, where 2 tests fail. A green run on the changed engine passes both tests. Its gate runs the format check, 582 library tests, 28 test binaries with 684 tests and the chromadb leg, and the commit cdca703d2 follows. The commit 966811367 puts one commented module line back, and the tree hash of its file equals the hash at the parent commit. The commit c1fad2499 corrects four doc comments, and the parse trees differ only in the text of 15 doc comment lines. The commit 4db76675f adds seven tests of five fail-closed facts in four files. The format check and 491 library tests pass. The two plug-in binaries pass 6 and 21 tests, also in 20 repeated runs and in 10 runs on one CPU core. The packages KP-6 and KP-7 follow, and the figure holds no result of them.](diagrams/60-kind-seams-evidence.svg)

*Figure V4. Source: [diagrams/60-kind-seams-evidence.puml](diagrams/60-kind-seams-evidence.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

### 36.1 Package KP-1: the parse-tree proof of the removal

Package KP-1a removes the retired text of the Rust files ([decision 141](decision-register.md#decision-141), [decision 143](decision-register.md#decision-143)).
Retired text is a comment that holds earlier text: the text before a change, or an item that the campaign removed or turned off.
The commit `7cd704a65` deletes 34,007 lines in 167 Rust files and inserts 119 lines.
A removal of this size must change no code, and a build that passes does not prove that.
A build also passes when a removed line was live code that no other code needs.
So the proof compares the parse tree of each file before and after the removal.

A parse tree is the tree that the Rust parser builds from the text of one file.
The command `rustc -Zunpretty=ast-tree` prints the tree, with the source position of each node.
The printed tree holds each item, each expression, each literal and each doc comment of the file.
A doc comment starts with `///` or `//!`, and the parser keeps it as an attribute.
The printed tree holds no plain comment.
So a change of plain comments alone leaves the printed tree equal, when the check removes the source positions.

Let $`T(f, c)`$ be the printed tree of the file $`f`$ at the state $`c`$ of the repository, without its source positions.
Let $`H`$ be the hash function SHA-256.
The file $`f`$ keeps its code from the parent commit $`p`$ to the state $`s`$ when this equation holds:

```math
H(T(f, s)) = H(T(f, p))
```

Equal hashes show equal trees, because a collision of SHA-256 is not a practical risk.
A file with unequal hashes does not fail at once: the check then reads the difference of its two trees.

A local tool of the development host computes the hashes, and the repository does not hold the tool.
So the algorithm below defines the check.
It has the literate form of Knuth [[Knu84](#ref-knu84)]: an outline names its steps in angle brackets, and the text then defines each step.

```text
PARSE-TREE-CHECK(files, s, p):            ▷ s is a state of the tree, p is the parent commit
    for each Rust file f of files:
        if ⟨The tree hash of f at the state s⟩ = ⟨The tree hash of f at the state p⟩:
            verdict(f) ← EQUAL
        else:
            verdict(f) ← ⟨Read the difference of the two trees of f⟩
    pass when no file has the verdict CODE
```

⟨The tree hash of f at the state c⟩.
The parser reads one file alone, so the step needs no build of the workspace.
The toolchain is the pinned toolchain of the repository, `nightly-2026-02-09`.

```text
    text ← the text of f at the state c
    tree ← the output of rustc -Zunpretty=ast-tree --edition 2021 --crate-type lib for text
    tree ← tree without the source position of each node
    return SHA-256(tree)
```

⟨Read the difference of the two trees of f⟩.
A reader compares the two printed trees line by line.
Only two classes of difference are not a change of code.

```text
    d ← the lines that differ between T(f, s) and T(f, p)
    if each line of d is a doc string that the step rewrote on purpose:
        return DOC-STRING
    if each line of d is a layout form of rustfmt:
        return LAYOUT
    return CODE
```

The check ran after each step of the removal, with the parent commit `df25662c3` as $`p`$.
Table 264 lists the steps and the result of each check.

*Table 264. The steps of the removal and the results of the parse-tree check.*

| Step | Change | Result |
|---|---|---|
| 1 | The removal tool takes the planned comment lines out of 167 files. | Each file equals its text at the parent commit without the planned lines, byte for byte. Each of the 167 tree hashes equals the hash at the parent commit. |
| 2 | Hand edits correct the kept comments that pointed at removed text, in 15 files: 39 lines out and 22 lines in. They remove 8 inline quotes of earlier text, remove or rewrite 12 stale sentences, and take the clause "The text before:" out of 3 doc comments. | 166 files keep their hash. `rholang/src/rust/interpreter/reified/system_channels.rs` differs in exactly 3 doc strings, each by the removed clause. |
| 3 | `cargo fmt --all` formats the result. Before this run, the format check listed 328 hunks in 87 files: 309 remove a blank line, and 19 fold code that a removed comment had kept on several lines. | 6 files get another tree shape. Each difference is a layout form of rustfmt, which the text after this table describes. |
| 4 | Two more doc sentences that pointed at removed text change, in `rholang/tests/reified_legacy_charges.rs` and in `casper/tests/reified/n4.rs`. | Each of the two files differs from the parent commit in one doc string. `casper/tests/reified/n4.rs` also has a layout form of step 3. |
| 5 | The commit keeps the commented line `pub mod mirror_reconciler;` of `rholang/src/rust/interpreter/reified/mod.rs` with its reason, because its file stays. | The tree hash of the file equals the hash at the parent commit. |

Step 3 needs the reading step of the algorithm.
The token stream of a macro call holds a spacing flag for each token: `Alone`, `Joint` or `JointHidden`.
The flag tells how the next token follows, so a layout change can change it.
With the flags made equal, the tree differences of the 6 files hold only two forms.
The first form is a pair of braces around a closure body of one expression.
The second form is the last comma of an argument list or of an array.

Both forms are rules of rustfmt, and neither changes the meaning of the code.
The formatter removed the braces one time in `casper/tests/reified/n4.rs` and three times in `rholang/src/rust/interpreter/spaces/generic.rs`.
It added them one time in `rholang/tests/reified_marker_recognition.rs`.
The comma form is in `rholang/src/rust/interpreter/reified/reducer_hooks.rs`, `rholang/tests/reified_routing.rs` and `rspace++/tests/reified_space_store_handle.rs`, and in two files of the first form.

The commit holds the result of the five steps.
It removed 33,461 planned comment lines: 2,683 blocks with a marker, and 745 old lines without a marker ([decision 143](decision-register.md#decision-143)).
A marker is the head of a change note, such as "Changed by", "Retired by" or "Disabled by".
A block is a paragraph that starts with a marker, with the earlier text that follows it.

So the parse tree of each file equals the tree of the parent commit, with two classes of exception.
The first class is 5 doc strings: 3 of `system_channels.rs`, 1 of `reified_legacy_charges.rs` and 1 of `n4.rs`.
The second class is the rustfmt layout of 6 files.
On the committed tree, `cargo fmt --all -- --check` exits with 0.
The command `cargo check --workspace --all-targets` exits with 0 and gives no warning.

The parse-tree proof shows that the removal changed no code.
It does not show that the removal took each retired line and kept each note.
A classifier of the removal tool decides whether a paragraph with a marker holds earlier text.
A note is such a paragraph without earlier text, and a note stays, because it explains the present code.
Four more checks read the tree again without the classifier:

- `residue` reads each comment line of the branch that can be a line of code. Such a line has a code sign, or three words or fewer, or its last comma as its only sign. The check read 693 lines.
- `notes` reads each marker paragraph that stays, with the lines after it. The check read 271 paragraphs.
- `phrases` reads each stale phrase in a plain comment or in a doc comment, also across a line break. The check read 160 matches.
- `edges` looks for a blank comment line that the removal left at an edge of a comment run. The check found none.

The four checks found 6 blocks that the classifier had read as notes, and the removal took them too.
So 265 marker paragraphs without earlier text stay on purpose, and each doc comment stays.

The four checks read the comments that stay, so they cannot find a line that the removal took in error.
The removal took one such line: the commented module line `mod space_replay;` of `rspace++/src/rspace/replay_rspace.rs`, with its note.
The file `rspace++/src/rspace/replay_rspace/space_replay.rs` stays in the tree, so the line must stay with its reason, as the line of step 5 does.
The commit `966811367` puts the line back in five comment lines ([decision 141](decision-register.md#decision-141)).
The tree hash of the file at this commit equals the hash at its parent commit `cdca703d2`.
The evidence is in pgmcp notes 31575, 31582, 31583 and 32199, and in the messages of the two commits.

Package KP-1b follows the removal with the commit `bd1fa7f33`.
It shifts each Rust line citation whose cited lines moved without a change of their text.
It repairs by meaning the citations that need a person: 153 ranges through a table of decisions, and 22 places by hand.
Such a citation names lines that the removal trimmed or took, wraps over two lines, or has old numbers that a checker rejects.
A repair by meaning cites the item that the citing text names.
The commit changes 15 documents, the JSON file of the FIPS matrix, 20 Rocq files and 12 TLA+ modules.

Each other citation that was out of date before the removal keeps its numbers, and package KP-7 repairs it by the name of its item.
A measurement by name marks a citation as suspect when its text names an item that its lines do not hold.
A hand sample of 31 suspect citations found 25 wrong citations.
From the sample, about 250 of the 992 citations that name an item cited other lines at that commit.
A shifted citation names the same text as before the removal, so the shift adds no such error.

Two checks are the evidence of the commit `bd1fa7f33`.
The 32 formal files equal their text at the commit `df25662c3` outside their comments, so the commit changes no model.
The check removes each comment, also a nested comment, and compares the rest.
The 48 commands of `scripts/verify-reified/checker-commands.txt` exit with 0 on the tree of the commit.
The Rocq build and the TLA+ check of the changed files run one time in package KP-7 ([decision 144](decision-register.md#decision-144)).
The evidence is in pgmcp notes 31580, 31581, 31585 and 31586, and in the message of the commit.

### 36.2 The gates of the code packages

Each code package ends with a [gate](glossary.md#gate) on a development host.
The gate of a package builds the changed tree, and it runs the format check and the tests that read the changed code.
One gate serves a batch of packages, so the packages of a batch share its builds.
Table 265 lists the four gates, and Table 266 lists the test binaries of each gate.

In both tables, a number after a test target is the count of the passed tests of one run.
No counted run had a failed test, except run 1 of the `chromadb` leg of gate B.
The notes of the gates A, C and KP-5c also report no ignored test.

*Table 265. The gates of the code packages.*

| Gate | Packages | Tree | Legs and results | pgmcp notes |
|---|---|---|---|---|
| A | KP-2, KP-4 | The commit `bd1fa7f33` with the edits of both packages | `cargo fmt --all -- --check`: exit 0<br>`cargo test --release -p rholang --lib -- spaces:: reified:: recorded_calls`: 597<br>Six test binaries of `rholang` (Table 266)<br>`cargo test --release -p models --lib -- space_factory_urn`: 7<br>`cargo test --release -p models --test space_factory_urn`: 6<br>The library tests with `--features chromadb`: 598<br>With `--features chromadb`: `reified_factory` 14, `reified_kind_plugin` 3, `reified_vectordb_chroma` 23<br>No log holds a warning. | 31640, 31641 |
| B | KP-3 | The commit `d4cdbcb3a` with the edits of the package | `cargo fmt --all -- --check`: exit 0<br>`cargo test --release -p rholang --lib -- spaces:: reified::`: 582<br>Seven test binaries (Table 266): 151<br>`reified_vectordb_chroma` with `--features chromadb`: 22 passed and 1 failed in run 1 (exit 101), and 23 passed in run 2 (section 36.3) | 31680, 31687, 31705 |
| C | KP-5a, the test change of decision 147, KP-5b | The tree of the three commits `27f389cd1`, `e468cada4` and `8c0b4ec0e` together | `cargo fmt --all -- --check`: exit 0<br>18 test binaries (Table 266): 327<br>`reified_vectordb_chroma` with `--features chromadb`: 23 | 32082 |
| KP-5c | KP-5c | The text of the commit `cdca703d2` | The format check passes.<br>The library tests of `spaces::` and `reified::`: 582<br>28 test binaries (Table 266): 684<br>`reified_vectordb_chroma` with `--features chromadb`: 23<br>The three build logs hold no compiler warning. | 32138 |

*Table 266. The passed tests of each test binary of `rholang/tests` in each gate.*

| Test binary | A | B | C | KP-5c |
|---|---|---|---|---|
| `reified_cell` | — | 19 | — | 19 |
| `reified_cross_block_merge` | — | — | 12 | 12 |
| `reified_cross_process` | — | — | 2 | 2 |
| `reified_engine_props` | — | — | — | 19 |
| `reified_examples_execute` | — | — | — | 71 |
| `reified_factory` | 14 | — | — | 14 |
| `reified_families` | 17 | 17 | 19 | 19 |
| `reified_hashset` | — | — | 11 | 11 |
| `reified_join_props` | — | 25 | — | 25 |
| `reified_joins` | — | 37 | 37 | 37 |
| `reified_kind_plugin` | 3 | 3 | 5 | 5 |
| `reified_lfs` | — | — | 1 | 1 |
| `reified_merge_p5` | — | — | — | 29 |
| `reified_n1_replay` | — | 6 | 6 | 6 |
| `reified_native_owner_rows` | 59 | — | 59 | 59 |
| `reified_native_random_picks` | — | — | 13 | 13 |
| `reified_native_spaces` | — | — | 22 | 22 |
| `reified_p4_props` | 76 | — | — | 76 |
| `reified_pathmap` | — | — | 42 | 42 |
| `reified_pattern_enforcement` | — | — | 36 | 36 |
| `reified_priority_queue` | — | — | — | 38 |
| `reified_query_kind_plugin` | — | — | 18 | 19 |
| `reified_queue` | — | — | — | 21 |
| `reified_rehydrate` | — | — | 11 | 11 |
| `reified_restart_rehydrate` | — | — | 1 | 1 |
| `reified_temp_seq` | — | — | 16 | 16 |
| `reified_theory` | — | — | 16 | 16 |
| `reified_vectordb` | 44 | 44 | — | 44 |
| Number of binaries | 6 | 7 | 18 | 28 |

A dash means that the gate did not run the binary.
The count of `reified_families` grows from 17 to 19 with the two tests of section 36.5.
The count of `reified_kind_plugin` grows from 3 to 5 with two tests of the same section.
The count of `reified_query_kind_plugin` grows from 18 to 19 with the test of section 36.7.

A gate does not run each suite of the campaign.
It runs the binaries that read the changed code, and the final verification is the work of package KP-7.
Each gate ran one time on one host, and only the `chromadb` leg of gate B ran two times.
Gate A tested package KP-2 only with package KP-4 on top.
A build compiled the tree of package KP-2 alone, but no test ran on that tree.

### 36.3 A gate finding: the two verdicts of the embed replay test

Run 1 of the `chromadb` leg of gate B failed one test, `vectordb_replay_rejects_a_call_without_its_record` (`rholang/tests/reified_vectordb_chroma.rs:722`).
The test plays a program with one call of `rho:vectordb:embed` and one receive of its reply.
It then removes the record of the call from the log, and [native replay](glossary.md#native-replay) must reject the block.
The assertion of the test accepted one verdict text, "native replay has incomplete operations".

The hypothesis was that the verdict depends only on the order of two rows of play, so package KP-3 has no part.
Racing play is play under racing evaluation, which sets no order of the operations of a deploy ([decision 90](decision-register.md#decision-90)).
So play can record the receive of the reply and the reply itself in either order.

In replay, the handler of the call stops, because its record is missing, so replay never produces the reply.
When play recorded the receive first, the operations of play stay incomplete, and the verdict is the accepted text.
When racing play recorded the reply first, the receive waits for it, and the stall rule of DR-132 ends the wait.
The verdict is then "native replay stalled".

Table 267 gives the runs that test the hypothesis.
The runs of the test alone use the same commands before and after the change of the assertion.

*Table 267. The runs of the embed replay test.*

| Setup | Passed runs before the change | Passed runs after the change |
|---|---|---|
| The test alone, without a CPU pin | 37 of 40, and 97 of 100 | 100 of 100 |
| The test alone, on one CPU core (`taskset -c 2`) | 0 of 100 | 100 of 100 |
| The whole binary of 23 tests, without a CPU pin | 30 of 30 | 1 of 1 in gate C, and 1 of 1 in the gate of KP-5c |

Each of the 106 failed runs of Table 267 has the same failure text.
The program of the test creates no space and runs no space operation.
The commit of package KP-3 changes 17 files under `rholang/src/rust/interpreter/spaces/` and 3 test files.
The test file of this test is not one of them.

The history of the test agrees with the hypothesis.
The assertion with one text dates from the commit `b60e2e558`.
The merge `30dbcea11` brought racing play and the stall rule.
It gave both texts to `n4_tampered_space_block_rejected` of `casper/tests/reified/n4.rs` ([decision 124](decision-register.md#decision-124)), but not to this test.

Gate A ran the test one time on the tree before package KP-3, in the whole binary, and the test passed (Table 265).
No series of runs of the test alone exists on that tree.
So the program and the history are the evidence that package KP-3 has no part.

Each verdict rejects the block, so each is a correct result of the test.
The user approved an assertion that accepts both texts ([decision 147](decision-register.md#decision-147)), and the commit `e468cada4` holds it (`rholang/tests/reified_vectordb_chroma.rs:753-757`).
The commit changes this one test file and no production code.
The evidence is in pgmcp notes 31684, 31685, 31687 and 31724, and in the message of the commit.

### 36.4 The kind kit

The [kind kit](glossary.md#kind-kit) holds one copy of each check that applies to every [space family](glossary.md#space-family) ([decision 146](decision-register.md#decision-146)).
Before package KP-5a, each suite held its own loop over a closed list of families.
So a new kind got no check without an edit of each suite.
The kit is the file `rholang/tests/support/kind_kit.rs`, and section 8 of the [kind author guide](kind-author-guide.md#8-the-kind-kit) explains its use.
This section gives the assertions of each check, the proof that the suites kept their programs, and the run over each built-in family.

#### 36.4.1 The six checks

The one call `kind_kit::run` runs the registry check one time, and then five checks for each family of its argument (`kind_kit.rs:1445-1459`).
Table 268 gives the assertions of each check, and what a check does not assert.
Tables 53 and 54 of the [guide](kind-author-guide.md#85-the-one-call) tell what a pass shows and which parts a family can miss.

The table uses these terms of the kit.
The family program of a profile holds the part of the discipline, a join of two names, and the part of the store.
A played qualifier is a [qualifier](glossary.md#qualifier) with which the family program plays.
A durable family keeps values in a space with the `default` qualifier.
The stored family of a profile has two blocks: block 1 leaves records and a waiter, and block 2 changes them.
A warm runtime is the runtime that created the space, and a cold runtime is a restarted runtime that reads the space from the store.

A store has the routed layout when each of its [collections](glossary.md#collection) has one data channel and one counter channel.

*Table 268. The assertions of the six checks of the kind kit.*

| Check | Assertions | Not asserted |
|---|---|---|
| `check_registry` (`kind_kit.rs:67-91`) | `check_space_kinds()` gives `Ok`. Each URN, each op and each body ref of the factories and of the kind processes is unique. Each factory has the URN of its family. Each key of a [constructor schema](glossary.md#constructor-schema) has a [param rule](glossary.md#param-rule). Each [registered family](glossary.md#registered-family) has a profile. | The check reads the registry of one test binary. It does not compare the op bytes and the names of two releases. |
| `check_play_replay` (`kind_kit.rs:195-229`) | For each played qualifier: the play has no error, and it delivers the take and the peek of the discipline, the join, and the result of the store. [Native replay](glossary.md#native-replay) reproduces the play. The journal of a `default` play holds at least 10 [journal rows](glossary.md#journal-row) of space operations. A `temp` play or a `seq` play leaves no [volatile channel](glossary.md#volatile-channel). | The selection rule of the kind. The check compares replay with play, and not play with a model of the kind. |
| `check_qualifiers` (`kind_kit.rs:337-342`) | `FactoryConstructor::validate` takes each qualifier that the registry gives the family. It refuses each other qualifier with `BadConstructorArgument` and the name of the store (`check_qualifier_matrix`, `kind_kit.rs:282-303`). When the program plays with `default` and with `temp`: the `default` play leaves records or waiters on durable space channels, and the `temp` play leaves none (`check_sweep`, `kind_kit.rs:309-332`). | The [sweep](glossary.md#sweep) part, for a family that does not play with both qualifiers |
| `check_checkpoint_reset` (`kind_kit.rs:661-670`) | For a family with a stored family: a reset to the root of block 1 restores the state, and a restarted runtime reads it (`checkpoint_reset_run`, `kind_kit.rs:584-631`). Each play of block 2 certifies, warm and cold, and the cold play delivers `config`, `take` and `fired` (`lazy_attach_run`, `kind_kit.rs:551-578`). The handle calls `config` and `gensym` cost the same on the warm runtime and on a restarted runtime (`check_restored_handles`, `kind_kit.rs:636-655`). | Each assertion, for a family without a stored family: the check returns at once. |
| `check_merge` (`kind_kit.rs:1424-1435`) | For each played qualifier: the deploy succeeds, the sweep leaves no volatile channel, no mergeable channel is a Reified channel, and the merge of the log over the pre-state gives the post-state (`check_event_coverage`, `kind_kit.rs:1403-1414`, with `check_deploy`, `kind_kit.rs:899-917`). For a durable family on a store with the routed layout: two branches that write one empty slot merge when the discipline uses no counter (`check_merge_unordered_writes`, `kind_kit.rs:1262-1299`). They race on the counter when the discipline uses one (`check_merge_ordered_race`, `kind_kit.rs:1305-1350`). Two fires of one persistent waiter merge or race in the same way (`check_merge_persistent_waiter`, `kind_kit.rs:1356-1398`). | The merge rows, for a store with a layout of its own and for a family that is not durable |
| `check_cost` (`kind_kit.rs:810-815`) | For each played qualifier: the play certifies, pays [phlo](glossary.md#phlo) and delivers an allowed label set, and its journal holds one COMM record for each COMM of its log (`check_cost_charged`, `kind_kit.rs:690-724`). For a durable family: block 2 delivers the same labels on a warm runtime and on a cold runtime (`check_warm_cold`, `kind_kit.rs:772-795`). | The work of a step that a kind writes (rule KR-4). The cost comparison of a discipline with a host program, which stays in the suite of the discipline. |

Racing play can log the events of block 2 in more than one way.
So the kit compares two plays of block 2 only when both log the same events in any order.
The comparison covers the outcome and the cost of the two plays (`assert_same_play`, `kind_kit.rs:382-405`).
The functions `checkpoint_reset_run` and `lazy_attach_run` return the number of the compared families, and `check_warm_cold` returns whether it compared.
Three pinned tests require at least one comparison over the built-in families:

- `space_lazy_attach` (`rholang/tests/reified_rehydrate.rs:110`)
- `space_checkpoint_reset` (`rholang/tests/reified_rehydrate.rs:126`)
- `space_attach_warm_cold_cost_equal` (`rholang/tests/reified_rehydrate.rs:227`)

The one call `kind_kit::run` reads no such result.
So a kit run of a new kind can pass without one comparison of two plays of block 2.
The handle calls of a stored family have no such condition: the kit always compares their warm play with their cold play (`check_restored_handles`, `kind_kit.rs:636-655`).

#### 36.4.2 The profiles, and the proof that the suites kept their programs

A [kind profile](glossary.md#kind-profile) gives the kit the Rholang texts of one family.
It composes the row of the store of the family with the row of its discipline (`StoreProfile`, `family_programs.rs:64-89`, and `DisciplineProfile`, `family_programs.rs:94-122`).
The function `Profiles::built_in` holds five store rows and seven discipline rows (`family_programs.rs:434-453`).
The rows replace the closed enums and lists that the suites read before.

Package KP-5a moved each loop into the kit and each text into a row.
So the proof must show that each suite still runs the programs that it ran before.
A temporary test compared each text that the profiles give with the text of the suite before the change.
The old texts were byte copies from the tree of the commit `a9d05378b`.
The texts are the programs, the labels, the phlo limits and the constructors of each family.
The test made 3,234 comparisons and found no difference, in each of two runs.

Table 269 gives the comparisons of each section of the test.
The second run followed the last edit of the profiles.

*Table 269. The comparisons of the text equality test.*

| Section of the test | Comparisons |
|---|---|
| The rows and the family programs of the 24 plain families, with the three qualifiers | 1,306 |
| The families of units | 99 |
| The stored families | 52 |
| The block families and the 86 deploys of the three blocks, with their labels, terms and limits | 500 |
| The generators of the kit | 97 |
| The merge rows | 113 |
| The sweep property, with its 16 generated cases | 234 |
| The attach property, with its 16 generated cases | 114 |
| The theory programs | 193 |
| The 62 deploys of N2 | 189 |
| The VectorDB row | 13 |
| The registry cover and the constructor of the qualifier matrix | 291 |
| The registry check and the qualifier matrix of the kit, for the 32 families | 33 |
| Total | 3,234 |

One test input changed on purpose.
The VectorDB rows of `reducer_qualifier_matrix` take `capacity=16` of the VectorDB row in place of `capacity=4` (`rholang/tests/reified_temp_seq.rs:442`).
The assertions of that test did not change.
The temporary test is not in the repository.
So the notes and the message of the commit `27f389cd1` are the record of this proof.

#### 36.4.3 The run over the 32 built-in families

The registry of the test binary `reified_families` holds the 32 built-in families (`Family::WIRED`, `families.rs:394-427`).
A scratch test ran each check of `kind_kit::run` alone for each of these families, each in its own runtime of two workers.
It recorded a pass, or the message of the failed assertion.
The tree was the commit `a9d05378b` with the edits of package KP-5a.
The first run made 290 checks: 273 passed and 17 failed.
Table 270 lists the failed checks in three groups.

*Table 270. The 17 failed checks of the first run over the built-in families.*

| Families | Failed check | Number | Message or cause | Fix |
|---|---|---|---|---|
| `hashset:queue`, `hashset:set`, `hashset:priorityqueue` | `check_checkpoint_reset` | 3 | The message "the hashset outer store does not take the default qualifier". The stored family plays with `default`, and the `hashset` store takes `seq` only. | `KindProfile::durable` tells whether a family keeps values in a `default` space (`family_programs.rs:684-692`). A family that is not durable has no stored family (`KindProfile::stored`, `family_programs.rs:807-828`). |
| `hashmap:vectordb`, `vector:vectordb` | The warm and cold part of `check_cost` | 2 | The error `OperatorNotDefined { op: "+", other_type: "list" }`. Block 2 ran the text `a!(x + 10)` on a value that is a list. | The row field `DisciplineProfile.again` holds the block 2 text of each discipline (`family_programs.rs:104-106`). |
| The six `pathmap` families | The write row of `check_merge` | 6 | The merge rows read the data channel and the counter of a slot in the routed layout. The `pathmap` store has a layout of its own. | The row field `StoreProfile.routed` (`family_programs.rs:74-78`). The merge rows run only on a store with the routed layout. |
| The six `pathmap` families | The persistent waiter row of `check_merge` | 6 | The same cause | The same fix |

The two VectorDB families failed no other check.
A VectorDB space stores a record without a vector, and a take without a query takes it.
Each fix is a field of a row or a function over the rows.
So the kit still names no built-in store and no built-in discipline ([decision 126](decision-register.md#decision-126)).
With the fixes, the permanent test `space_kind_kit_runs_over_each_registered_family` replaces the scratch test.
A run of `cargo test --release -p rholang --test reified_families space_kind` then gave 2 passed tests and 0 failed tests.

Table 271 gives the parts of the kit that run for each built-in family.
The table follows from the rows of `Profiles::built_in`, from the qualifiers of the registry, and from the conditions of Table 54 of the guide.
Each family runs the constructor check of each qualifier.
Each family also runs the play check, the [event coverage](glossary.md#event-coverage) check and the charge check with each played qualifier.

*Table 271. The parts of the kind kit that run for each built-in family.*

| Families | Number | Played qualifiers | Sweep | Checkpoint and reset | Merge rows | Warm and cold |
|---|---|---|---|---|---|---|
| `hashmap`, `array` and `vector`, each with `queue`, `set` and `priorityqueue` | 9 | `default`, `temp` | Yes | Yes, with the state of the discipline row | Yes | Yes |
| `hashmap`, `array` and `vector`, each with `bag`, `stack` and `cell` | 9 | `default`, `temp` | Yes | No. Neither row has a stored state. | Yes | Yes |
| `hashmap:vectordb`, `vector:vectordb` | 2 | `default`, `temp` | Yes | Yes, with the state of the discipline row | Yes | Yes |
| `pathmap`, with each of `bag`, `queue`, `stack`, `set`, `cell` and `priorityqueue` | 6 | `default`, `temp` | Yes | Yes, with the state of the store row | No. The store has a layout of its own. | Yes |
| `hashset`, with each of `bag`, `queue`, `stack`, `set`, `cell` and `priorityqueue` | 6 | `seq` | No | No. The family is not durable. | No | No |

So 17 of the 32 families run the checkpoint and reset check, and 20 run the merge rows.
The 26 families that play with `default` and `temp` run the sweep and the warm and cold part.
The write row of the merge is the ordered race for `queue`, `stack`, `cell` and `priorityqueue`.
It is the unordered write for `bag`, `set` and `vectordb`.
A part that does not run proves nothing for its family.
The `pathmap` store pins its merge row in its own suite (`space_cross_block_merge_pathmap_writes_race_on_the_token`, `rholang/tests/reified_cross_block_merge.rs:228`).

The permanent test passed 20 of 20 runs without a CPU pin, and one run took 12.08 s to 12.63 s.
It passed 10 of 10 runs on one CPU core (`taskset -c 2`), and one run took 11.00 s to 11.13 s.
Other processes loaded the host during the runs without a CPU pin.
The evidence is in pgmcp notes 31702, 31720, 31721 and 31726.

### 36.5 The registry tests and the tests of the plug-in kind

Two tests of `rholang/tests/reified_families.rs` run the kit over the built-in families.
Six tests of `rholang/tests/reified_kind_plugin.rs` run the plug-in kind, a kind that the test binary registers.
Section 5 of the [kind author guide](kind-author-guide.md#5-worked-example-1-an-order-discipline) builds this kind.
It has a store `PlugMap` with the `default` qualifier only, and a discipline `PlugQueue` with the constructor param `depth`.
It registers three families, the alias `rho:space:plugged`, the [recorded process](glossary.md#recorded-process) `rho:plug:echo` and an installer of services.
Table 272 lists the eight tests.

*Table 272. The registry tests and the tests of the plug-in kind.*

| Test | What it proves |
|---|---|
| `space_kind_profiles_cover_the_registry` (`rholang/tests/reified_families.rs:907`) | The registry check of the kit passes for the built-in rows. The rows give 32 registered families, 24 plain families, 6 families of units, 5 stored families and 26 block families. So no loop of a suite passes over fewer families. |
| `space_kind_kit_runs_over_each_registered_family` (`rholang/tests/reified_families.rs:929`) | The one call `kind_kit::run` passes for each registered family of the binary, in the parts of Table 271. |
| `a_kind_registered_in_a_test_plugs_into_the_registry` (`reified_kind_plugin.rs:206`) | The registry holds 2 kinds, and the registry check passes with the rows of the kind. The registry holds 35 families with 35 URNs and 35 ops, and 36 body refs with the process. `Family::of_urn` finds each family of the kind, and `Family::channel` derives the URN `rho:space:plugmap:plugqueue`. Each factory op of the kind is a factory op and a call op, and a persistent send to a factory fails with `PersistentFactoryCall`. The process `rho:plug:echo` is a recorded process, and a persistent send to it passes the send check. The definitions end with the three factories, the alias and the process, in this order. |
| `an_alias_of_a_kind_family_names_the_factory_of_its_family` (`reified_kind_plugin.rs:317`) | The alias has the channel and the body ref of the factory of its family. A program sees one capability under both URNs. A space that the alias creates has the agent of the family, and its config names the family and not the alias. The discipline gives no [commit capture](glossary.md#commit-capture). |
| `a_kind_registered_in_a_test_passes_the_kind_kit` (`reified_kind_plugin.rs:386`) | The one call `kind_kit::run` passes for the three families of the kind, with one store row and one discipline row. |
| `a_kind_registered_in_a_test_runs_its_spaces` (`reified_kind_plugin.rs:392`) | The echo process replies its argument. A space of `plugmap:queue` and a space of `hashmap:plugqueue` each deliver a record, and the agent check of each space is true. A `temp` constructor of `plugmap:queue` fails with `BadConstructorArgument`, and `depth=0` fails with `InvalidParam`. |
| `a_kind_registered_in_a_test_installs_its_services` (`reified_kind_plugin.rs:436`) | `install_space_services` runs the installer of the kind. An observer install gives no mirror writer and an embedder that replies `EmbedFailure::Unavailable`. |
| `a_call_with_a_wrong_argument_count_gets_no_reply` (`reified_kind_plugin.rs:462`) | Two calls of the echo process with a wrong argument count get no reply, and their data stay on the op channel. The call with the arity gets its reply ([decision 152](decision-register.md#decision-152)). |

The plug-in kind dates from the kind registry of [decision 127](decision-register.md#decision-127).
Package KP-4 made its echo process a recorded [kind handler](glossary.md#kind-handler).
Package KP-5a added the two registry tests and the kit test of the kind.
Package KP-5b added the third family with its alias, and the alias test.
The commit `4db76675f` added the test of the argument count (section 36.8).
Each of the four gates of Table 265 ran the binary (Table 266), and the gate of section 36.8 ran its six tests.

### 36.6 The proof kind

The proof kind is the test kind `PlugRange` of `rholang/tests/reified_query_kind_plugin.rs` ([decision 138](decision-register.md#decision-138)).
It proves that a kind with a query of its own needs no edit of a shared file.
A record of the kind holds one integer key.
A receive selects records by a range `lo..=hi` of keys, and by the distance of a key to a point.
Section 6 of the [kind author guide](kind-author-guide.md#6-worked-example-2-a-query-selected-kind) builds the kind line by line.

The declaration of the kind is `rholang/tests/reified_query_kind_plugin.rs:84-721`.
It registers the kind `PLUGRANGE_KIND` with one family, `hashmap:plugrange`, on the built-in `hashmap` store.
The family has the alias `rho:space:plugrange`, and the kind has a plain process `rho:plugrange:rank` and a [recorded process](glossary.md#recorded-process) `rho:plugrange:published`.
The discipline sets the [engine route](glossary.md#engine-route), so the [join engine](glossary.md#join-engine) runs each operation of the kind.
The kind writes the steps of its [query window](glossary.md#query-window) and no planner function.

A second kind of the file, `NO_WINDOW_KIND`, registers the family `hashmap:plugnowindow` for scenario 7.
A third kind, `FAIL_CHECK_KIND`, registers the recorded process `rho:plugfail:check` and no family, for a test of section 36.8.

Table 273 lists the 21 tests of the binary.
The first four tests check the seams of the declaration.
The next 15 tests run the seven scenarios of [Table 42 of the guide](kind-author-guide.md#612-the-scenarios-and-the-list-of-the-chunks).
The last two tests check fail-closed rules of a kind process (section 36.8).
Table 9 of the [specification](specification.md#7-conformance) maps the rules of its section 12 to these tests.

In the table, a point is the one positional value of a query.
A list query is a query in [list mode](glossary.md#list-mode), and a list waiter is a waiter of such a query.

*Table 273. The tests of the proof kind.*

| Test | Scenario | What it proves |
|---|---|---|
| `the_proof_kind_passes_the_kind_kit` (`reified_query_kind_plugin.rs:776`) | — | The one call `kind_kit::run` passes for the family `hashmap:plugrange`, with one discipline row of the kind and the built-in store row. |
| `the_alias_creates_a_space_of_the_family_with_its_derived_config_entry` (`reified_query_kind_plugin.rs:829`) | — | `Family::channel` derives the URN `rho:space:hashmap:plugrange`. A space that the alias creates has the family of the kind, and its `config` reply holds the derived entry `domain` with the value "0..=99 points". |
| `the_param_rules_and_the_creation_rule_check_a_constructor` (`reified_query_kind_plugin.rs:858`) | — | A value that its param rule refuses fails with `InvalidParam` of its key, for `ceiling`, `unit` and `publish`. A `floor` above the `ceiling` passes both param rules and fails the [creation rule](glossary.md#creation-rule) with `InvalidParam` of `ceiling`. A missing `floor` fails with `MissingParam`. |
| `the_plain_process_runs_in_play_and_in_native_replay` (`reified_query_kind_plugin.rs:908`) | — | The call `rank!?(8, 5)` replies 3. The handler runs one time in play and one time in native replay, so the count of its calls is 2. |
| `a_single_query_takes_the_nearest_record_of_its_range` (`reified_query_kind_plugin.rs:957`) | 1 | Over the records 3, 5 and 8, the point 6 takes 5, the range 7 to 9 takes 8, and the point 9 with the range 0 to 4 takes 3. No [collection](glossary.md#collection) has a join, so the engine route alone sends each operation to the join engine. |
| `a_single_query_selects_the_same_records_beside_a_waiting_join` (`reified_query_kind_plugin.rs:966`) | 1 | The same queries select the same records while a join over `a` and `b` waits. The join still waits after them, and two later sends fire it. |
| `a_query_selects_no_record_without_a_key` (`reified_query_kind_plugin.rs:992`) | 1 | The space stores a record without a key, and no query selects it, in the store or in flight. A receive without a query takes it. |
| `a_query_with_a_refused_value_fails_before_any_staging` (`reified_query_kind_plugin.rs:1036`) | 1 | A point or a bound that is no integer fails with `InvalidParam` of its key, also in a bind of a join. Two points fail with `PositionalParamsUnsupported`. |
| `a_join_with_a_refused_query_value_parks_no_waiter` (`reified_query_kind_plugin.rs:1095`) | 1 | A bad bound in the first bind or in the second bind of a join fails with `InvalidParam` of its key. A later send on each collection of the join stores its record. |
| `a_list_query_retires_its_members` (`reified_query_kind_plugin.rs:1154`) | 2 | A list of two takes the two nearest records in rank order, in two COMMs over the data channel. A list of all records empties the collection. A parked list waiter fires with the element in flight, and a persistent member stays. |
| `a_send_that_completes_the_list_fires_a_parked_list_query` (`reified_query_kind_plugin.rs:1235`) | 2 | A list waiter that wants two records parks, and the space stores the record of the first send. A second send completes the list, the waiter fires with the element in flight, and the retire takes the stored member. |
| `a_take_that_changes_the_list_fires_a_parked_list_query` (`reified_query_kind_plugin.rs:1263`) | 2 | A list waiter that wants the list `[7]` parks over the list `[4]`. A point query takes the record 4, and the engine fires the waiter in the same deploy. |
| `a_parked_query_keeps_its_policy_and_a_later_send_fires_it` (`reified_query_kind_plugin.rs:1296`) | 3 | A query without an eligible record parks, and its [waiter](glossary.md#waiter) keeps the policy of the query. A send outside the range stores its record. A send inside the range fires the waiter, and the space never stores its record. |
| `a_join_takes_one_query_bind` (`reified_query_kind_plugin.rs:1339`) | 4 | A join with one query bind takes the record of `a` nearest to its point and the record of `b`. A second join parks, because no record of `a` lies in its range, and a later send inside the range fires it. |
| `a_list_bind_in_a_join_is_refused` (`reified_query_kind_plugin.rs:1381`) | 4 | A list bind in a join fails with `ListModeInJoin`, for a list of `k` records and for a list of all records. |
| `the_block_join_binds_a_query_over_the_stored_state` (`reified_query_kind_plugin.rs:1410`) | 4 | Block 3 of the kit row joins `d` with the record of `a` nearest to 2, over the state that block 1 stored. The delivery is `["join", 5, 2]`, and each block certifies through native replay. |
| `play_and_native_replay_give_equal_rows` (`reified_query_kind_plugin.rs:1504`) | 5 | A program with each query shape delivers the labels `join`, `list`, `parked` and `single`. The journal of play holds one row for each produce and each consume of the log, and one COMM record for each COMM. At least 4 of its COMMs are space COMMs, and native replay reproduces the play. |
| `a_commit_publishes_once_in_play_and_never_in_native_replay` (`reified_query_kind_plugin.rs:1574`) | 6 | The counts of derived effects, published commits and service calls are (0, 0, 1) after a play without a capture. They are (4, 4, 2) after a play with a capture, and (8, 4, 2) after its native replay. So play publishes one [commit effect](glossary.md#commit-effect) for each commit, and native replay publishes none and calls no service. |
| `a_query_window_without_steps_fails_closed` (`reified_query_kind_plugin.rs:1703`) | 7 | A send, a receive and a join of the family `hashmap:plugnowindow` each fail with `Inconsistent` and the text of `NO_QUERY_WINDOW`. The space stores no record and parks no waiter. |
| `a_persistent_send_to_the_plain_process_aborts_the_deploy` (`reified_query_kind_plugin.rs:1752`) | — | A persistent send to the plain process `rho:plugrange:rank` aborts the deploy with `PersistentOpCall`. The event log of the deploy holds no event on the op channel. |
| `a_recorded_process_replies_and_replays_a_failure` (`reified_query_kind_plugin.rs:1842`) | — | The recorded process `rho:plugfail:check` gives one reply and two failure replies in play. Native replay delivers the three records and never calls the service. |

Gate C ran 18 of these tests, and the gate of KP-5c ran the 19 tests of its tree (Table 266).
The gate of section 36.8 ran all 21 tests.
Before gate C, 20 repeated runs of the two plug-in binaries passed each of their 23 tests.
Five edits of comments followed these 20 runs, and gate C ran on the final text.
A note of package KP-5b reports that the kit run of the kind passed on its first execution.
It also reports that no text of the row of the kind changed after a failed check.

Table 274 gives the size of the declaration.
A code line is a line that is not blank and not a comment line.
Package KP-5c removed 73 code lines, because the shared code now holds the list value and two default steps ([decision 148](decision-register.md#decision-148)).

*Table 274. The code lines of the declaration of the proof kind.*

| Part of the declaration | At the commit `8c0b4ec0e` | At the commit `cdca703d2` |
|---|---|---|
| The block `impl Discipline` | 65 | 61 |
| The block `impl QueryWindow` | 174, with 14 steps | 149, with 12 steps |
| The registry part | 74 | 74 |
| The config, the query type and the capture | 211, with the list value code | 167 |
| Total | 524 | 451 |

The commit `8c0b4ec0e` changes only the two test files of the plug-in kinds, so the declaration edits no shared file.
The trait `Discipline` requires the functions `head`, `reaches_head` and `precedes`.
They do not run for a kind with the query window and the engine route.
The proof kind makes `head` and `precedes` fail closed (`rholang/tests/reified_query_kind_plugin.rs:305-320`).
A trial of package KP-5b replaced the three bodies by panics, and each of the 14 tests of that state passed.
The trial ran one time on an earlier text of the file, and the repository does not hold its code.

No test of the proof kind reaches one branch of the default step `list_offer` (`query.rs:268-270`).
The branch gives no fire when the list does not hold the element in flight.
The note of this finding says that a program of single deploys cannot reach the branch.
The evidence is in pgmcp notes 31727 to 31730, 32069 to 32076, 32079, 32086 and 32138, and in the messages of the two commits.

### 36.7 The red run and the green run of the engine read

The engine read is the read of the query of each bind of a join, before the waiter of the join parks ([decision 148](decision-register.md#decision-148)).
The function `Engine::join_waiter` makes the read in its arm for the window `Query` (`join.rs:4404-4415`).
The arm gives the policy of the bind to the step `QueryWindow::policy_query`, and a refused value ends the operation with its error.
So the step `policy_query` is the value check of a query, and a [waiter](glossary.md#waiter) with a refused value never parks.

Before the change, the search of the [join engine](glossary.md#join-engine) read the query of a group position only when it reached that position.
A group position is the place of one bind in the [canonical group](glossary.md#canonical-group) of the join.
The search always reads the query of position 0, and it stops there when that [collection](glossary.md#collection) has no eligible record.
So a join with a refused value at a later position parked, when its kind had no value check of its own.
Each later send on a collection of the join then failed with `InvalidParam`.
The VectorDB discipline checks each query in its `check_values`, so no built-in family had the fault.

A red run and a green run prove that a new test detects the fault.
The red run executes the test on the code before the change, where the test must fail.
The green run executes the same command on the code after the change, where the test must pass.
The red run is a [negative control](glossary.md#negative-control) of the test [[DLS78](#ref-dls78)].
Table 275 gives both runs of the two tests of the engine read.

*Table 275. The red run and the green run of the engine read.*

| Run | Code under test | Result |
|---|---|---|
| Red | The engine of the commit `8c0b4ec0e`, with the test file of package KP-5c | Exit 101, with "0 passed; 2 failed; 0 ignored; 0 measured; 17 filtered out" |
| Green | The engine of package KP-5c, with the same test file and the same command | Exit 0, with "2 passed; 0 failed; 0 ignored; 0 measured; 17 filtered out" |

The two tests are `a_join_with_a_refused_query_value_parks_no_waiter` and `a_query_with_a_refused_value_fails_before_any_staging`.
In the red run, both failed at the assertion of the error codes in `Session::fail_with` (`rholang/tests/support/session.rs:338`).
The deploy gave no error code where the test expects `InvalidParam`: the left side was `[]`, and the right side was `["InvalidParam"]`.
The failed cases have the labels "rrs-range-join-refused first bind" and "rrs-range-refused join bind".
In the second test, the cases of a point, of a bound and of two points passed before the case of a join bind failed.

The test file of both runs holds the reduced `check_values` of the proof kind (`rholang/tests/reified_query_kind_plugin.rs:326-339`).
That function checks only the count of the points of a query.
The `check_values` of package KP-5b checked each value of a query itself, so the 18 tests of that package could not show the gap.

The evidence of the two runs has these limits:

- A test stops at its first failed case. So the red run gives no evidence for the case of the second bind of the new test.
- A failed deploy reverts the session to its soft checkpoint (`rholang/tests/support/session.rs:208-214`). So the reads of the waiters pass after each failed deploy, and the error code is the assertion that detects the gap.
- Package KP-5c also moved code of the VectorDB discipline into `query.rs`. A reader compared each moved body with its old body, and no tool compared them.
- The engine read adds one parse of the query for each query bind of a join. No measurement of this section gives the cost of that parse.

The evidence is in pgmcp notes 32128, 32129, 32133, 32135 and 32138, and in the message of the commit `cdca703d2`.

### 36.8 The comment corrections and the fail-closed tests

Two commits follow the packages KP-1 to KP-5c, and each one follows an answer of the user of 2026-12-05.
The commit `c1fad2499` corrects four doc comments ([decision 149](decision-register.md#decision-149)).
The commit `4db76675f` adds seven tests of five fail-closed facts ([decision 152](decision-register.md#decision-152)).

The four doc comments are in `rholang/src/rust/interpreter/spaces/join.rs` and in `rholang/src/rust/interpreter/spaces/disciplines/query.rs`.
Each corrected block keeps its line count, so no line citation moves.
The format check passes on the tree of the commit.

A changed doc comment changes the hash of section 36.1, so the proof compares the two parse trees of each file line by line.
The diff of the trees holds 15 changed string literals, 10 of `join.rs` and 5 of `query.rs`.
Each changed literal is the text of one doc comment line.
The evidence is in pgmcp note 32254 and in the message of the commit.

The seven tests check five fail-closed facts that no earlier test checked.
Table 276 lists the tests with the rule of the [specification](specification.md#12-space-kinds) that each test checks.
Each test follows the last line of its test module or of its test file, so no cited line moves.
The commit changes no production code.

*Table 276. The tests of the fail-closed facts.*

| Test | Rule | What it proves |
|---|---|---|
| `space_kind_check_names_a_factory_with_another_urn` (`rholang/src/rust/interpreter/spaces/families.rs:1567`) | RG-1, fault 1 | A family whose factory channel has another URN fails the registry check, with the text that names both URNs. |
| `space_kind_check_names_a_reserved_op` (`rholang/src/rust/interpreter/spaces/families.rs:1604`) | RG-1, fault 2 | A factory channel on the op `0x25`, `0x30`, `0xD0` or `0xFF` fails the registry check. The four ops are in four different reserved parts of the op space. Each op is next to a bound of the three ranges of rule RG-2. |
| `space_kind_check_names_two_channels_with_one_op` (`rholang/src/rust/interpreter/spaces/families.rs:1642`) | RG-1, fault 3 | Two families on the op `0x40` fail the registry check, with the text that names their two URNs. |
| `pathmap_source_refuses_the_query_window` (`rholang/src/rust/interpreter/spaces/pathmap/join.rs:5083`) | QW-1 | The join source of the PathMap store refuses a test discipline with the window `Query` with `Inconsistent`. With the same scope and operation, it takes the bag discipline. |
| `a_call_with_a_wrong_argument_count_gets_no_reply` (`rholang/tests/reified_kind_plugin.rs:462`) | KH-1 | Calls of `rho:plug:echo` with one argument too few and one argument too many get no reply, and their two data stay on the op channel. The call with the arity gets its reply. |
| `a_persistent_send_to_the_plain_process_aborts_the_deploy` (`rholang/tests/reified_query_kind_plugin.rs:1752`) | KH-2 | A persistent send to `rho:plugrange:rank` aborts the deploy with `PersistentOpCall`. The event log of the deploy holds no event on the op channel. |
| `a_recorded_process_replies_and_replays_a_failure` (`rholang/tests/reified_query_kind_plugin.rs:1842`) | KH-3 | The service of `rho:plugfail:check` replies 1 to the first call. It fails with `ServiceFailure::BadArgument` and then with `ServiceFailure::Failed`. The failure replies carry `EXT_BAD_ARG` and `EXT_FAILED` with the fixed texts of rule KH-3. The service runs 3 times in play and never in native replay. |

The test kind `FAIL_CHECK_KIND` of `rholang/tests/reified_query_kind_plugin.rs` brings the recorded process of the last test.
It registers no family, so it needs no [kind profile](glossary.md#kind-profile), and the kit tests of the binary run over the same families as before.
The test of rule KH-2 also asserts that the op channel holds no datum after the deploy.
The session reverts each failed deploy, so the event log of the deploy is the evidence that no send reached the op channel.

Table 277 gives the gate of the commit `4db76675f`.
The worker of the tests ran each leg. The lead ran the first three legs again on the same tree, and each run gave the result of the table.

*Table 277. The gate of the fail-closed tests.*

| Leg | Result |
|---|---|
| `cargo fmt --all -- --check` | exit 0 |
| `cargo test --release -p rholang --lib -- spaces::` | 491 passed and 0 failed. The four unit tests of Table 276 are among them. |
| `cargo test --release -p rholang --test reified_kind_plugin --test reified_query_kind_plugin` | 6 and 21 passed, and 0 failed |
| The two binaries, 20 runs without a CPU pin | 20 of 20 runs pass |
| The two binaries, 10 runs on one CPU core (`taskset -c 3`) | 10 of 10 runs pass |

No log of the gate holds a compiler warning.
The evidence is in pgmcp note 32271 and in the message of the commit.

### 36.9 The limits of the evidence

This section states where the evidence of the kind seams work ends.
Section 10 of the [kind author guide](kind-author-guide.md#10-limits) lists the limits of the seams themselves.

- **No model.** No formal model states a rule of section 12 of the specification ([decision 144](decision-register.md#decision-144)). So each rule of a kind rests on tests and on review.
- **Rules without a test.** The rows of Table 9 of the [specification](specification.md#7-conformance) tell the limits of the rules CC-4 and KR-4 to KR-8. A persistent send to a recorded process fails at its fire. A test of `embed` and `ann` checks this failure for the two recorded processes of VectorDB (row SP-1 of Table 9). No test checks it for a recorded process of a kind.
- **One run on one host.** Each gate of Table 265, the red run and the green run ran one time. Only the `chromadb` leg of gate B ran two times. The counts of Table 270 come from one run of the scratch test. Each run of this section was on one development host, and no note reports a run on a second machine.
- **Partial gates.** A gate runs the binaries that read the changed code (Table 266). Gate A tested package KP-2 only with package KP-4 on top.
- **Tools outside the repository.** The repository does not hold the scripts of the four gates. It also does not hold the removal tool, the scratch test of section 36.4.3, the text equality test and the panic trial. Table 265, the algorithm of section 36.1 and the notes are their record.
- **A read difference.** For the 6 files with a rustfmt layout and for the 5 doc strings, the proof is a tree difference that a reader read. It is not an equal hash.
- **Removed comments.** No check reads a comment that the removal took. So no check finds a removed comment that had to stay, as the module line of the commit `966811367` shows (section 36.1).
- **Parts of the kit that do not run.** A part of the kit proves nothing for a family that does not run it (Table 271). The one call does not read the number of the compared plays of block 2 (section 36.4.1).
- **The selection rule of a kind.** The kit does not check it. The scenarios of section 36.6 check it for the proof kind only.
- **The red run.** It gives no evidence for the case of the second bind (section 36.7).
- **No negative run of the fail-closed tests.** No run shows that an assertion of Table 276 fails when its rule breaks. Each assertion compares an exact error, an exact text or an exact reply.
- **Load.** Other processes loaded the host during the stability runs without a CPU pin.
- **The final verification.** Package KP-7 runs it, and this section holds no result of it.

### 36.10 Running the checks

To run the tests of the kind seams work, do these steps from the repository root:

1. Run `cargo test --release -p rholang --lib -- spaces:: reified::`.
2. Run `cargo test --release -p rholang --test reified_families space_kind`.
3. Run `cargo test --release -p rholang --test reified_kind_plugin`.
4. Run `cargo test --release -p rholang --test reified_query_kind_plugin`.
5. Run `cargo test --release -p rholang --features chromadb --test reified_vectordb_chroma`.

Step 1 runs the library tests of `spaces::` and `reified::`, which the gates B and KP-5c ran (Table 265).
Steps 1, 3 and 4 also run the tests of Table 276.
Step 5 needs libtorch, as section [18.7](#187-running-the-step-7a-checks) tells.

This command prints the parse-tree hash of one file at one commit:

```bash
git show 7cd704a65:rholang/src/rust/interpreter/reified/mod.rs \
  | rustc -Zunpretty=ast-tree --edition 2021 --crate-type lib - \
  | sed -E 's/<anon>:[0-9]+:[0-9]+: [0-9]+:[0-9]+ \(#[0-9]+\)//g' \
  | sha256sum
```

The same command with the parent commit `df25662c3` prints the same hash for this file, as step 5 of Table 264 tells.

## References

<a id="ref-ch00"></a>[CH00] K. Claessen and J. Hughes, "QuickCheck: a lightweight tool for random testing of Haskell programs," in *Proceedings of the Fifth ACM SIGPLAN International Conference on Functional Programming (ICFP 2000)*, ACM, 2000, pp. 268–279. [doi:10.1145/351240.351266](https://doi.org/10.1145/351240.351266)

<a id="ref-ch88"></a>[CH88] T. Coquand and G. Huet, "The calculus of constructions," *Information and Computation*, vol. 76, no. 2–3, pp. 95–120, 1988. [doi:10.1016/0890-5401(88)90005-3](https://doi.org/10.1016/0890-5401(88)90005-3)

<a id="ref-dls78"></a>[DLS78] R. A. DeMillo, R. J. Lipton, and F. G. Sayward, "Hints on test data selection: help for the practicing programmer," *Computer*, vol. 11, no. 4, pp. 34–41, 1978. [doi:10.1109/C-M.1978.218136](https://doi.org/10.1109/C-M.1978.218136)

<a id="ref-fg05"></a>[FG05] C. Flanagan and P. Godefroid, "Dynamic partial-order reduction for model checking software," in *Proceedings of the 32nd ACM SIGPLAN-SIGACT Symposium on Principles of Programming Languages (POPL 2005)*, ACM, 2005, pp. 110–121. [doi:10.1145/1040305.1040315](https://doi.org/10.1145/1040305.1040315)

<a id="ref-fips-rrs"></a>[FIPS-RRS] M. Stay and L. G. Meredith, "Reifying RSpaces," F1r3fly Improvement Proposal, 2025-09-26. [FIPS repository, approved/2025-09-26-Reifying-RSpaces](https://github.com/F1R3FLY-io/FIPS/blob/main/approved/2025-09-26-Reifying-RSpaces/Reifying%20RSpaces.md)

<a id="ref-kkt19"></a>[KKT19] I. Konnov, J. Kukovec, and T.-H. Tran, "TLA+ model checking made symbolic," *Proceedings of the ACM on Programming Languages*, vol. 3, no. OOPSLA, pp. 1–30, 2019. [doi:10.1145/3360549](https://doi.org/10.1145/3360549)

<a id="ref-knu84"></a>[Knu84] D. E. Knuth, "Literate programming," *The Computer Journal*, vol. 27, no. 2, pp. 97–111, 1984. [doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97)

<a id="ref-lam94"></a>[Lam94] L. Lamport, "The temporal logic of actions," *ACM Transactions on Programming Languages and Systems*, vol. 16, no. 3, pp. 872–923, 1994. [doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726)

<a id="ref-loom"></a>[LOOM] The Tokio authors, "loom," version 0.7.2, a model checker for concurrent Rust code. [docs.rs/loom/0.7.2](https://docs.rs/loom/0.7.2/loom/)

<a id="ref-mq07"></a>[MQ07] M. Musuvathi and S. Qadeer, "Iterative context bounding for systematic testing of multithreaded programs," in *Proceedings of the 28th ACM SIGPLAN Conference on Programming Language Design and Implementation (PLDI 2007)*, ACM, 2007, pp. 446–455. [doi:10.1145/1250734.1250785](https://doi.org/10.1145/1250734.1250785)

<a id="ref-pt"></a>[PT] The proptest authors, "Proptest," version 1.11.0, a property-testing framework for Rust. [proptest-rs.github.io/proptest](https://proptest-rs.github.io/proptest/)

<a id="ref-roc25"></a>[Roc25] The Rocq Development Team, "The Rocq Prover," Zenodo, 2025. The DOI names every archived release, and the newest archived release is 9.1.0. [doi:10.5281/zenodo.15149628](https://doi.org/10.5281/zenodo.15149628)

<a id="ref-yml99"></a>[YML99] Y. Yu, P. Manolios, and L. Lamport, "Model checking TLA+ specifications," in *Correct Hardware Design and Verification Methods (CHARME 1999)*, Lecture Notes in Computer Science, vol. 1703, Springer, 1999, pp. 54–66. [doi:10.1007/3-540-48153-2_6](https://doi.org/10.1007/3-540-48153-2_6)
