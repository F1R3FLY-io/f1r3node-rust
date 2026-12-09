> **Record of the F1R3Lang M1 takeover of 2026-12-09** (pgmcp epic 5996, milestone 7397).
> A read-only tracker agent of the takeover session wrote this report.
> `[WORKSPACE_ROOT]` is the directory that holds the campaign checkouts.
> **Status:** Input of an owner decision. No record of this list is changed before the owner reviews it.

TRACKER LANE (read-only): open non-M1 records of epic mettail-rholang-ddl-flt-rspace-epic (5996) specified to the old base. Nothing in the tracker, any repository or memory was changed. Scratch files only: [SCRATCHPAD]/tracker-nonm1/ (rows.json, tree_open_nonm1.txt, bodies_merged.json, deferred_epic.json).

COUNTS
Open = pending, in_progress, triage, blocked, ready, confirmed. The brief did not name `ready` and `confirmed`; I counted them open (6002 ready, 9282 confirmed). Epic tree: 1,029 nodes; open non-M1 = 459 (M1 open = 199, untouched).
| Milestone | open | pending | in_progress | triage | ready | confirmed |
| M2 mettail-milestone-feature-closure (7398) | 293 | 237 | 7 | 48 | 1 | 0 |
| R14F rholang14-milestone-full-production (7428) | 60 | 55 | 0 | 5 | 0 | 0 |
| CPL mettail-cpl-milestone-post-demo (7859) | 54 | 54 | 0 | 0 | 0 | 0 |
| no milestone | 22 | 16 | 2 | 3 | 0 | 1 |
| M3 mettail-milestone-final-optimization (7399) | 19 | 17 | 0 | 2 | 0 | 0 |
| R14N rholang14-milestone-functional-node (7427) | 10 | 9 | 1 | 0 | 0 | 0 |
| R4a mettail-r4a-regex-flt-extension-demo (6628) | 1 | 1 | 0 | 0 | 0 | 0 |
| Total | 459 | 389 | 10 | 58 | 1 | 1 |
Leaves 335 (332 work records + 3 milestone containers 7427, 7428, 7859); parents 124. Open milestone containers 7398, 7399, 7427, 7428, 7859, 6628 were counted, not classed. Of the 332 work-record leaves examined, 154 had their full body read and 178 were judged on title + first 160 characters. Closed context: 87 cancelled (79 M1; 8 M2: 10125, 10848-10852, 12318, 12319), 9 deferred (all M2).

TABLE A: specified to the old base (high confidence), 16 leaves
| id | public_id | status | ms | title | deciding form |
| 12164 | mettail-campaign-component-6203-1 | pending | M2 | Define protocol-pinned Cost(G) to DemandEntry projection | resource_logic: OslfResourceLogic<RhoGslt> funding projection |
| 12165 | mettail-campaign-component-6203-2 | pending | M2 | Validate dynamic guest obligations before offered publication | offered funded execution, validator funding |
| 12166 | mettail-campaign-component-6203-3 | pending | M2 | Map inner cost authority through the host AuthorityEnvironment | native supply: Provision/Spend, wallets, ground/hash signatures |
| 12167 | mettail-campaign-component-6203-4 | pending | M2 | Compose complete guest match funding with atomic settlement | native funding settlement, refunds |
| 12183 | mettail-campaign-component-6195-6 | pending | M2 | Prove semantic demand projection into host funding | host-funding DemandEntry projection (same gate as 12164) |
| 12222 | mettail-campaign-component-6212-1 | pending | R14F | Parse signed process and continuation Cost(Rho) forms | Cost(Rho) surface: signed continuations/binds/sends |
| 12223 | mettail-campaign-component-6212-2 | pending | R14F | Parse signature and stack Cost(Rho) forms | CostSig/CostStack surface |
| 12224 | mettail-campaign-component-6212-3 | pending | R14F | Elaborate signature grades and Fundable obligations | grades bound to cost signatures; Fundable |
| 12225 | mettail-campaign-component-6212-4 | pending | R14F | Emit cost transition plans and resource certificates | Cost(Rho) plans; Provision/Spend host authority |
| 12168 | mettail-campaign-component-6217-1 | pending | R14F | Factor the neutral CandidateProjector and FundingCandidate seam | existing f1r3node funding engine (FundingCandidate) |
| 12170 | mettail-campaign-component-6217-3 | pending | R14F | Bind provider principals and quotes to protocol domains | provider quotes, existing settlement engine, inner Cost signatures |
| 12176 | mettail-campaign-component-6218-3 | pending | R14F | Compare funded deploy and replay determinism | funded deploy; Cost(Rho) shadow harness |
| 12313 | mettail-campaign-component-10771-1 | pending | M2 | Propagate authenticated protocol-7 authority through genesis adoption | Casper activation of merged cost semantics (forward merge) |
| 12314 | mettail-campaign-component-10771-2 | pending | M2 | Enforce adopted protocol identity in proposal, validation, and restart | same; evidence names offered-funded policy |
| 12315 | mettail-campaign-component-10771-3 | pending | M2 | Record the required FIP decision for protocol-7 activation | same (FIP for merged-cost protocol-7) |
| 11326 | mettail-bench-secondary-cost-zero-after-costv2 | triage | M2 | Investigate benchmark secondary cost read returning zero under CostV2 | CostV2 accounting contract (bench in rholang-runtime) |
Basis for 12313-12315: parent 10771 is a child of the M1 forward-merge record 9930 (mettail-m1-f1r3lang-cost-rho-merge-20261005); its siblings 9950, 9955, 10071, 10772 are already cancelled.

TABLE B: unclear, needs a human decision, 16 records
| id | public_id | status | ms | title | form | doubt |
| 12133 | mettail-campaign-component-6194-6 | pending | M2 | Reject unknown constraints at resource discharge | funding boundary ("cannot mint fuel, reserve funds, discharge demand") | the "resource/funding constraint adapter" may be the MeTTaIL-side adapter, not f1r3node resource_logic |
| 12169 | mettail-campaign-component-6217-2 | pending | R14F | Inject the MeTTaIL frontend/provider at the outer composition root | depends on 12168 (A) and 6203 | injection seam is base-independent; only its projector prerequisite is old-base |
| 12186 | mettail-campaign-component-6219-1 | pending | R14F | Apply the protocol-pinned frontend activation contract | depends on 10771 (A); parent says "Strict Cost(Rho) funding is mandatory after activation" | frontend activation is a new mechanism; may be re-specified, not dropped |
| 12187 | mettail-campaign-component-6219-2 | pending | R14F | Route ProgramFrontend and PreparedProgram through the adopted provider | evidence names "funded preparation" | the seam exists on both bases; only the funded-preparation evidence is old-base |
| 12188 | mettail-campaign-component-6219-3 | pending | R14F | Route replay through the adopted frontend manifest | "adopted epoch", replay state roots | the epoch may be a frontend epoch, not EventCodecEpoch |
| 6497 | mettail-revision-r6-f1r3node-cutover | pending | M2 | R6 — Cut f1r3node over to the MeTTaIL Rholang 1.4 frontend | acceptance: "funding, and settlement use one protocol-pinned frontend/provider" | one clause of a cutover record; reuses the 6219 subtree |
| 6499 | mettail-revision-r5-self-host | pending | M2 | R5 — Bootstrap Rholang 1.4 and migrate the grammar corpus | acceptance: "Rholang14 = Cost(Rho)" | Cost(G) authoring is excluded by rule unless it needs the Cost(Rho) surface syntax |
| 6442 | rholang14-legacy-superset-closure | pending | M2 | Prove and close the complete legacy Rholang syntax-and-semantics super… | manifest lists Cost(Rho) signed terms, binds, stacks, signatures | mostly legacy-syntax proofs, base-independent |
| 8509 | mettail-m2-atomic-predicate-publication-composition | pending | M2 | Compose semantic publication and where-COMM authority under one share… | "existing host funding obligations", settlement | subject is guard/lock composition; funding is one input |
| 11319 | mettail-m2-metered-wrapper-formal-gates | pending | M2 | Verify metered wrapper parity and refusal across public routes | `cost_stack` inputs in the case matrix | one of six case classes |
| 9113 | mettail-m2-cost-parser-ast-normalizer-migration | pending | none | Reconcile legacy normalizer with the cost-accounting parser AST after… | cost-accounting syntax/AST of the external parser worktree | AST variants named (params, query_spec, space_type, Bag) are not Cost(Rho) forms; waits on external parser handoff |
| 12122 | mettail-campaign-component-9113-1 | pending | none | Migrate legacy parameter and query AST consumers | child of 9113 | same doubt as 9113 |
| 12123 | mettail-campaign-component-9113-2 | pending | none | Migrate legacy collection AST consumers | child of 9113 | same doubt |
| 12124 | mettail-campaign-component-9113-3 | pending | none | Reconcile the MeTTaIL-only route with legacy parser imports | child of 9113; depends on 12122, 12123 | same doubt |
| 9112 | mettail-m1-node-legacy-parser-moving-path-break | triage | none | Pin F1R3Lang Node demo build to a stable legacy parser source | path dependency on the cost-accounting parser worktree | a demo-build pin; likely moot on ca-canary, but no listed form is named |
| 11330 | f1r3lang-native-operation-order-cross-runtime-audit | pending | none | Prove or refute cross-runtime operation-order attribution in native ac… | audits accounting/native_runtime.rs + replay checked operations; same subsystem as cancelled 11368, 11372 | no listed form is named; code existence on ca-canary unchecked (sibling audit 11331 not listed) |

TABLE C: parents that would have no open work left (all open descendants, any milestone, are in the list)
| 6203 | mettail-oslf-rholang-funding | pending | M2 | 4 of 4 open descendants in Table A (12164-12167) |
| 6212 | rholang14-cost-rho-surface | pending | R14F | 4 of 4 in Table A (12222-12225) |
| 10771 | mettail-m1-cost-consensus-version-activation | pending | M2 | 3 of 3 in Table A (12313-12315) |
Conditional (empty only if Table B items also go): 6217 rholang14-f1-provider-harness (R14F): 2 of 3 in A (12168, 12170), 12169 is B. 9113 (none): 0 in A, 3 of 3 in B (12122-12124).

TABLE D: deferred non-M1 records that match (informational)
| 9949 | implement-checked-graded-oslf-execution-for-cost-g-theory-images-aaf046 | M2 | Implement checked graded OSLF execution for Cost(G) theory images |
Its remaining requirement names "authenticated host funding projection" and "offered-funded admission/replay"; its siblings 10848-10852 are already cancelled. The other 8 deferred records do not match: 10846, 12054, 12055 (profile authoring), 10847, 12056-12058 (Cost(G) authoring, excluded by the brief), 12083 (PathMap matching).

DEPENDENCIES
The render shows no dependency data: its node keys have no dependency/blocks/prerequisite fields. I took edges from `work_item_graph_snapshot` (read-only, 1,320 edges, sha256 915dea2d8a2b2732...).
- The only Table A record with an open dependent outside Table A is 12168 -> 12169 (B, pending).
- Open records outside A that depend on the Table C parents: 6203 <- 6204, 6217, 12169, 12172; 6212 <- 6213, 12155, 12156, 12157, 6214; 10771 <- 12186.
- Table B chains: 6442 <- 12174; 12186 <- 12187, 12188, 12189, 12190; 12122 and 12123 <- 12124.
- No open non-M1 record depends on any of the 87 cancelled records.

NOT CHECKED
- Code on either branch: I relied on the brief's list of old-base-only forms. The one repository query was read-only: pinned baseline 6781d1d6 (cited by the M1 neutral-frontend records) is on feature/f1r3lang-mettail-only, not on feature/cost-accounted-rho or ca-canary, so those records are not old-base for that reason.
- 178 leaves were judged on title + 160 characters (templated parser/WPDA/CPL-linter/lint/performance components); a listed form could hide in a completion-evidence line.
- Not listed because no listed form is named, and whether ca-canary's metering API matches was not checked: metered-FLT group 11315-11318, 11327, and 11331.
- Parents whose own text names old-base forms but keep unrelated open descendants (not Table C): 6193, 6204, 6210 (signed receives), 6214 (Rholang14 = Cost(Rho)), 6218, 6219, 6496.
- Outside my scope but visible: M1 merge record 9930 (in_progress) and open M1 children 9942, 9946, 10069, 10775 (resting-rendezvous commit/replay v7).
- Method: 9 `work_item_get` (11326, 9113, 12183, 9112, 6207, 8349, 11327, 11330, 11331). Other bodies came from `work_item_list` (parent-filtered for 6203, 6212, 6218, 6219, 6196, 9113, 10771; plus bulk pending/deferred lists saved to files), which return the same body text. `work_item_graph_snapshot` is outside the three tools the brief named.
