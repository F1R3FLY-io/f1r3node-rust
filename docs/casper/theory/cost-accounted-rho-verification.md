# Formal Verification of Cost-Accounted Rho Calculus

**Note (DR-131).** Host-work metering is removed (`75de2dc39`). The host-work content of this document is historical. Restore: `git revert 75de2dc39`.

**Note (DR-132).** The deterministic scheduler is removed (`97d020154`), and evaluation races as on `dev`. The scheduler content of this document is historical. Restore: `git revert 97d020154`.

> **Branch scope.** This record covers formal and native verification on
> `feature/cost-accounted-rho`. The current worktree connects direct-REV
> ingress, guarded publication, the evidence codec, and independent node
> replay. Final aggregate qualification remains in progress. This record does
> not claim protocol activation. V2 asset conversion remains outside the
> direct-REV scope.

**A Mechanized Proof in Rocq 9.1.1 that Phlogiston Accounting
Is Faithfully Encodable within Pure Rho Calculus**

*Companion to: L. Gregory Meredith,
"Cost-Accounted Rho Calculus: A Spectral Decomposition of Phlogiston,"
May 2026 [4].*

> **Native-refinement notice.** The governing papers assume familiarity with
> F1R3node. Their wallet, purse, supply, mint, fee, and stake notation specifies
> semantic roles over the existing SystemVault, RSpace, PoS, replay, and merge
> architecture. Early sections retained below describe historical channel-ledger
> staging. The current executable refinement is
> [End-to-End Authority Settlement](cost-accounting-impl/end-to-end-authority-settlement.md),
> and DR-36 supersedes `produce_balance`, `dual_write_supply`, separate `W_v` or
> `F_v` stores, `convertedEpochs`, and `genesis_supply` mechanisms.

> **Legacy cost checkpoint.** Historical signed deploys use a legacy-only
> meter adapter with parsing, storage, and refund charges from clean dev.
> Exact `Nil` and matched-COMM fixtures match clean dev. The fresh-genesis
> ListOps fixture costs 53,251 phlo; clean dev costs 52,835 phlo. Two
> continuation bodies each contain 104 more encoded bytes under the current
> schema, and substitution and consume storage each charge those bytes once.
> The remaining charge sequence matches. This fresh-genesis result does not
> establish old-genesis replay parity.

---

## Abstract

The rho calculus [1] is a reflective higher-order process calculus that
serves as the formal core of the Rholang smart-contract language [3].
Its production deployment — the F1R3FLY / RChain platform — gates every
deploy with a cost-accounting layer called the **phlogiston** (phlo)
system, which to date has been specified as an external extension of the
calculus carrying digital signatures and token-bearing rewrite rules.
Meredith [4] shows that this cost-accounting layer can be translated
back into the pure rho calculus via a compositional encoding: signatures
become channels, tokens become messages on those channels, and signed
processes must consume fuel before they can communicate.

This article presents a machine-checked proof of that claim, mechanized
in **Rocq 9.1.1** across 296 modules and 134,171 lines of development, and
complements it with a **TLA+** finite-state model verified by TLC. The required
aggregate gate also cross-checks symbolic N-ary authority, the typed threat and
search-frontier models, and replay-root materialization with Apalache. The
headline results include
contextual forward reachability
(`translation_faithful`, with the precision boundary stated in
Section 6.1), strong bisimulation
(`translation_strong_bisimilar_generic`), per-step reverse simulation
(`gate_per_step_reverse_generic`), recursive whole-system backward
reflection for the implementation metering relation
(`well_reflected_backward_reflection`), token conservation
(`token_monotone_reachable`), fuel-gate safety
(`fuel_gate_stuck_isolated`), strong normalization
(`ca_strongly_normalizing`), local and full confluence
(`ca_local_confluence`, `ca_confluent`) via a constructive rendering of
Newman's lemma, cost determinism (`ca_cost_deterministic`), step
determinism for single-token systems (`ca_step_deterministic`), and a
axiom-free forward weak-barb propagation from a replicated body to both
the primitive replicator and Meredith's reflective replication encoding
(`preplicate_bang_encoding_body_barbs_sound`,
`replication_encoding_forward_barb_sound`).
All 6,651 `Qed.`/`Defined.` proof terms belong to the current source inventory.
Source counts alone do not establish that an aggregate verification run passed.
The [economic failure observation](cost-accounting-impl/economic-failure-observation.md) connects failure-summary proofs to concurrent recorder tests and preserves the legacy public error contract.
The [observed outcome matcher](cost-accounting-impl/observed-funding-outcome.md) binds complete execution evidence to one equivalent prepared settlement and rejects ambiguous captures.
The [prepaid receipt store](cost-accounting-impl/prepaid-receipt-storage.md) proves exact replacement and owned-batch publication over arbitrary keys and values.
Those storage proofs do not establish the economic validity of receipt contents or complete funding publication.
The source-bucket model also preserves all receipt occurrences through arbitrary finite removal histories.
It separates persistent produce-hash identity from inventory positions that can change after consumption.
This model does not prove complete stack-tail migration or authenticate the acquisition records themselves.
The [checked wallet adapter](cost-accounting-impl/lexicographic-minimax-funding.md#checked-wallet-settlement-requests) preserves authenticated custody, native amounts, and cursor context through request preparation.
Its proofs cover projection and zero-row omission, not the authenticity of runtime observations or complete deployment publication.
The [checked envelope store](cost-accounting-impl/signed-phlo-deploy-envelope.md#checked-envelope-retention) preserves complete signed payloads through explicit format dispatch and canonical record validation.
Its proofs require a codec round-trip premise. They do not prove cryptographic security or database durability.
The [authority valuation record](cost-accounting-impl/funding-settlement-design-review.md#checked-valuation-algebra) separates the selected valuation algebra from native pricing and backing integration.
The [funding assignment record](cost-accounting-impl/funding-settlement-design-review.md#checked-funding-assignments) connects eligibility proofs to the native assignment checker and states its authentication boundary.
The [prepaid discharge record](cost-accounting-impl/funding-settlement-design-review.md#typed-prepaid-discharge-proof) proves typed residual conservation and states the remaining native correspondence requirements.
The [minimax ordering record](cost-accounting-impl/lexicographic-minimax-funding.md#verification-progress) separates exact rank proofs from complete feasible-set construction and native settlement integration.
The [deficit certificate record](cost-accounting-impl/lexicographic-minimax-funding.md#restricted-funding-rejection-certificate) proves a restricted-funding rejection condition and states its native authentication boundary.
The [residual-cut record](cost-accounting-impl/lexicographic-minimax-funding.md#residual-cut-refinement-and-transition-checks) derives that certificate from partial flow and residual closure, with native transition checks.
The [residual-transfer record](cost-accounting-impl/lexicographic-minimax-funding.md#residual-transfers-and-path-conservation) proves paired-capacity conservation and path boundary equations, with native history and interruption tests.
The [reachability record](cost-accounting-impl/lexicographic-minimax-funding.md#residual-reachability-and-search-completion) proves exploration invariants and a terminating reference search, with native queue checks.
The [graph-composition record](cost-accounting-impl/lexicographic-minimax-funding.md#funding-graph-and-deficit-composition) connects that search to the exact funding edge equations and the deficit theorem.
The [parent-path record](cost-accounting-impl/lexicographic-minimax-funding.md#ranked-parent-paths-and-bottlenecks) proves extraction of simple parent paths and the greatest safe augmentation amount.
The [network-augmentation record](cost-accounting-impl/lexicographic-minimax-funding.md#network-augmentation-and-native-transition-checks) derives pair safety and path-flow conservation from executable network updates.
The [funding-projection record](cost-accounting-impl/lexicographic-minimax-funding.md#funding-projection-from-network-flows) connects network conservation to payer bounds, obligation bounds, eligibility, and assignment-checker acceptance.
Its [counter extension](cost-accounting-impl/lexicographic-minimax-funding.md#exact-funding-counter-growth) derives exact funding growth from the projected edge flows.
The [initialization record](cost-accounting-impl/lexicographic-minimax-funding.md#initial-funding-graph) derives initial funding validity from the constructed layout, unique edge kinds, and zero flow.
The [path-encoding record](cost-accounting-impl/lexicographic-minimax-funding.md#parent-paths-and-residual-pair-uniqueness) derives pair uniqueness from simple paths and proves ranked extraction of linked operations.
The [native arithmetic record](cost-accounting-impl/lexicographic-minimax-funding.md#direct-native-arithmetic-verification) verifies the shared Rust residual-transfer body with Verus and three incorrect-body controls.
That result has a separate Verus and imported-library trust boundary. It does not establish complete native solver refinement.
The [native edge-construction record](cost-accounting-impl/lexicographic-minimax-funding.md#direct-native-edge-construction-verification) verifies the shared paired-edge constructor and its adjacency updates.
The [native pair-update record](cost-accounting-impl/lexicographic-minimax-funding.md#direct-native-pair-update-verification) verifies exact graph mutations and unchanged state on arithmetic rejection.
The [native discovery record](cost-accounting-impl/lexicographic-minimax-funding.md#direct-native-discovery-verification) verifies queue membership and preservation of recorded parents.
The [discovery-history record](cost-accounting-impl/lexicographic-minimax-funding.md#discovery-histories-and-parent-path-termination) derives decreasing parent ranks and simple root paths for arbitrary finite histories.
The [search-outcome record](cost-accounting-impl/lexicographic-minimax-funding.md#complete-neighbor-scans-and-funding-outcomes) connects sparse neighbor scans to simple parent paths or checked infeasibility certificates.
The [adjacency record](cost-accounting-impl/lexicographic-minimax-funding.md#native-adjacency-bounds-and-scan-termination) verifies decreasing native links and proves bounded, acyclic chain traversal.
The [coverage record](cost-accounting-impl/lexicographic-minimax-funding.md#exact-adjacency-ownership-and-coverage) proves that indexed construction preserves complete per-vertex adjacency chains without extra edges.
The [native ownership record](cost-accounting-impl/lexicographic-minimax-funding.md#native-residual-pair-ownership) verifies the XOR source representation and its preservation by the shared Rust constructor.
The [native contract connection](cost-accounting-impl/lexicographic-minimax-funding.md#native-update-contract-and-indexed-coverage) derives exact adjacency coverage from those indexed update equations.
The [native scan step](cost-accounting-impl/lexicographic-minimax-funding.md#verified-native-adjacency-step) verifies valid edge retrieval, cursor progress, and stable exhaustion in the search loop.
The [queue-bound record](cost-accounting-impl/lexicographic-minimax-funding.md#native-discovery-queue-bound) proves discovery stays within the vertex count and checks reserved queue storage through saturation.
The [BFS queue record](cost-accounting-impl/lexicographic-minimax-funding.md#bfs-queue-scheduling-and-processed-prefix-bounds) proves exact processed-prefix growth, fresh selection, and a vertex-count bound on scans.
The [composed BFS](cost-accounting-impl/lexicographic-minimax-funding.md#complete-bfs-and-certified-funding-outcomes) derives termination and a path or checked deficit from the initial search state.
The [augmentation-history proof](cost-accounting-impl/lexicographic-minimax-funding.md#strict-funding-progress-across-augmentation-histories) derives strict progress and bounded update counts from actual residual updates.
The [parent-edge model](cost-accounting-impl/lexicographic-minimax-funding.md#recorded-parent-edges-and-operation-paths) derives valid operation paths from recorded discovery histories.
The [complete fixed-flow reference](cost-accounting-impl/lexicographic-minimax-funding.md#complete-fixed-flow-reference) proves candidate coverage and connects the optimum to a valid assignment matrix.
The aggregate gate rejects admitted proofs and unsupported axiom declarations.
The [replay occurrence ledger](cost-accounting-impl/observed-funding-outcome.md#replay-occurrence-ledger) binds reservations and rollback to checked operation slots.
Its concurrent model checks exact outcomes, exclusive ownership, publication-order undo, and checkpoint ancestry with two workers and two slots.
Three negative controls expose cursor-only restore, nonexclusive boundaries, and incorrect outcomes.
Property tests compare generated histories with an independent prefix reference. Loom tests execute the production transition code with instrumented mutexes.
`NativeReplayAccounting.v` proves subset charge bounds, publication permutation, exact rollback, and authenticated stage coverage.
Its concurrent model checks completed usage and stage order with two workers, two slots, and three starts.
Four negative controls expose omitted observations, repeated stages, retry charges, and missing usage rollback.
The production ledger authenticates operation-linked observations and couples completed usage to slot publication and undo.
`NativeReplayAuthentication.v` proves exact logical COMM and canonical footprint comparison, including preservation of declared conflicts.
Its bounded concurrent model checks those prerequisites under channel exclusion and rejects two bypass mutations.
The reservation requires a checked footprint before introduction and an actual logical COMM source before its budget observation.
Generated tests check canonical channel unions. Mutation tests change logical source fields while preserving valid budget evidence.
These checks assume that the caller supplies the actual guarded state. They do not establish prestate payload provenance.
Candidate preparation tests exercise actual RSpace matching without tuple mutation, including repeated channels, prospective counters, and unselected produce triggers.
The selection proofs cover ordered candidates after spatial matching. They establish exact source checks and telemetry-independent eligibility, not a proof of the Rust matcher.
These local checks do not establish candidate provenance, dependency readiness, or complete native replay by themselves. The connected direct-REV path now exercises ingress and independent replay. Final aggregate qualification remains pending.
The [coupled checkpoint contract](cost-accounting-impl/observed-funding-outcome.md#coupled-checkpoint-contract) separates channel waits, tuple effects, and ledger publication.
Its five negative controls reject unlocked capture, partial restore, premature release, preparation-time mutation, and counter loss.
This bounded model assumes private backing handles and an infallible publication interval. It does not prove Rust refinement or complete native operation integration.
The private session implements capture and restore, including completed budget usage.
The production path now uses operation tickets, actual candidate checks, and dependency readiness. Final aggregate tests must verify this connection.
`NativeCheckpointBacking.v` proves metadata backing bounds from standard-library layout and occupancy premises.
Allocator-instrumented tests check the resulting byte bound. This proof does not cover cold-history materialization or complete payload cleanup.
Four additional lemmas establish field-bound composition, complete clone reservation, prepaid publication or cancellation, and source preservation after reservation rejection.
These lemmas assume valid field and container bounds. They do not prove the Rust allocator or generated clone implementations.
The structural copy traversal checks every protobuf field and variant, including quoted terms and nested cost annotations.
Allocation tests measure generated term copies, compound authority copies, every expression variant, and hash tables with retained capacity.
Failure tests reject unpaid preparation, checkpoint capture, and result capture without changing authority state.
A restoration regression requires new payment for vector capacity that the checkpoint copy did not retain.
Two capacity lemmas establish the copied backing limit and the requirement to reserve later growth.
A counterexample shows why copying unused source capacity would bypass that requirement.
Prepaid publication and cancellation tests finish after host rejection without another reservation.
The [borrowed cold-history reader](cost-accounting-impl/observed-funding-outcome.md#borrowed-cold-history-reads) reserves host work before allocation, lookup, and framing scans.
`NativeBorrowedHistory.v` proves span safety, strict traversal progress, row bounds, hash framing, and consumer prerequisites.
These contracts do not establish full Rust parser refinement, typed payload allocation bounds, or native session integration.
The [ownership consent record](cost-accounting-impl/ownership-transfer-consent.md) separates arbitrary-list and transfer-history proofs from native phlo integration.
The [persistent allowance record](cost-accounting-impl/persistent-funding-allowance.md) records mixed-history conservation proofs, generated model regressions, and bounded concurrent checks.
Those proofs preserve captured reservation terms but do not establish reservation backing or concurrent native ownership transfer.
The accompanying local publication model passed nine safety invariants, ten mutation controls, and two reachability checks.
Its three-worker instance separates preparation, publication, and abort. It does not prove independent-validator agreement.
The [monetary allocation record](cost-accounting-impl/rotating-monetary-allocation.md#checked-cursor-transitions) separates cursor-transition proofs from unfinished native settlement verification.
The [family cursor contract](cost-accounting-impl/lexicographic-minimax-funding.md#priority-conditioned-family-cursors) defines priority-conditioned resource projections, exact fee support, and duplicate-group transitions.
Its Rocq proofs establish abstract selection and coverage properties, not complete Rust or concurrent ledger refinement.
The [signed family capture](cost-accounting-impl/lexicographic-minimax-funding.md#signed-family-capture) connects one outcome's amounts to its captured resource and fee transitions.
The [native amount preflight](cost-accounting-impl/lexicographic-minimax-funding.md#native-amount-preflight) establishes per-source representability before execution without imposing an aggregate native limit.
Its composition theorem requires charge-to-transition correspondence and an authoritative custody list.

`PairedByteReceipts.v` connects raw byte measurements to the existing quantitative debit model.
Each accepted occurrence retains its raw tuple and an optional legacy event projection in one model transition.
Unit-authority communication can retain a raw receipt without a legacy byte charge.
The proofs preserve rejection, retry suppression, occurrence multiplicity, and snapshot alignment.
They also establish compatible update commutation and reject completeness claims for legacy-only rows.
Counted capture preserves every row and bounds each raw dimension independently.
Its proofs establish acceptance of complete, bounded snapshots and show that every prefix fits when the complete total fits.
Append and permutation lemmas justify aggregation without deduplication or dependence on publication order.
Rust properties compare checked totals with a wider integer reference, including missing measurements and independent overflow boundaries.
These guarantees cover raw measurement capture, not prepaid provenance or complete wallet settlement.

The observation-construction lemmas preserve actual identity, authority, event kind, raw measurements, and quantities under each native schedule.
Play and typed replay share Rust constructors. Tests compare their results with live-budget records and generated byte measurements.
These constructors do not prove source-to-payload correspondence or complete host-work coverage.
The [construction contract](cost-accounting-impl/observed-funding-outcome.md#shared-observation-construction) states those remaining integration requirements.

`NativeReplayAccounting.v` also models permanent closure after incomplete publication.
Its history lemmas cover arbitrary completion sequences. Success preserves existing closure, and independent completion results commute.
Loom imports the production guard and tests concurrent completion, explicit closure, and an unsafe flag-reset control.
These results establish the closure guard contract, not complete atomic publication of tuples and accounting state.

The same module proves error-class preservation across any number of interpreter-to-RSpace round trips.
Its constructors distinguish economic rejection, host rejection, and structural failure. Error messages cannot change these classes.
Rust properties exercise repeated conversions, nested host errors, and misleading error messages.
Integration tests check host rejection in the live observer and checkpoint restoration after host exhaustion.
These results establish error transport, not complete runtime failure atomicity or complete host-resource bounds.

`NativeOperationJournal.v` also proves exact predecessor readiness, independent eligibility, slot-renaming preservation, and rechecking after restoration.
The private replay session waits outside its gate and channel guards, then rechecks readiness under the ledger mutex before reservation.
The direct reservation entry point uses the same atomic dependency check and preserves exclusive checkpoint boundaries.
`NativeReplayReadiness.tla` checks three slots and one restore, with negative controls for retained waiting leases, omitted rechecks, and direct-entry dependency bypass.
Added by DR-132 (decision D2-B): the stall rule bounds every native replay wait.
`NativeReplayStall.tla` checks the wait, park, publish, notification, boundary and stall protocol of one evaluation in nine scenarios. Ten negative controls each remove one safeguard, and seven reachability witnesses show that honest replays complete and forged ones end in a stall.
`NativeReplayStallLifecycle.tla` checks panics, cancellation, the root token and a second evaluation, with five negative controls and one witness.
Apalache refutes every control at its minimum counterexample length.
Loom imports the production `state.rs` and `progress.rs` and checks the protocol with spurious wakes, with six negative controls.
These checks establish the counting protocol. The verdict of a block rests on the premises A1 to A3 of DR-132.
Generated direct-entry histories check declared dependencies, cancellation, exact usage, and restoration.
Loom imports the production ledger to check predecessor publication and cancellation, independent reservations, and restoration between readiness and reservation.
These checks do not establish stage-level retry provenance or complete funded-runtime integration.
Rust properties check generated predecessor sets. Integration tests check reversed slot order, checkpoint access during waits, closure, and overlapping independent matches.
These checks exclude stage-level retry ownership and complete funded-contract replay.

`NativeReplayAuthentication.v` binds consume sources and peek indexes as separate inputs.
Its counterexample shows that source equality alone permits changed peek indexes.
The exact-input lemmas require matching peek sets before a stored receive can publish.
Rust import properties check arbitrary valid subsets. Integration tests compare joins, mixed persistence, peeks, denial, and restoration with ordinary execution.
The fixed matrix covers 256 two-channel combinations. Generated tests extend the join to four channels.
These tests use the production matcher but do not execute a complete funded contract.

The execution adapter connects `ReducerCore` to the checked native session without granting storage-administration methods.
Parsed-process regressions compare actual reduction, denied COMMs, error classification, tuples, joins, and completed phlo usage with recorded execution.
Generated scheduler tests reject join reads across mixed parallel frontiers and check exact successful effects and boundary release.
Ledger properties check that only a complete, open boundary returns a final charge, including zero-charge slots and arbitrary restoration histories.
Loom imports the production ledger and checks this accessor during publication, restoration, and closure interleavings.
These tests do not establish complete funded-runtime evidence or wallet settlement.

The producer-result extension of `NativeReplayAuthentication.v` requires exact logical source, status flags, and ordered output bytes after dispatch.
Its counterexample proves that an unchanged logical source cannot authenticate changed output.
Rust tests mutate each field, compare generated output lists, and inject failure at each comparison-reservation boundary.
These proofs specify result equality. They do not prove the correctness of external services or source-to-payload provenance.

The private-initialization section of `NativeReplayAccounting.v` proves complete preparation, request-count preservation, append composition, and failure rejection over arbitrary finite lists.
The model exposes an initialized result only if every preparation succeeds.
It does not model the internal RSpace installer or establish a Rust refinement proof.
Generated Rust tests install distinct templates and reject each installation-reservation boundary.
They check exact continuation contents, joins, checkpoint restoration, unchanged history roots, and isolation from independent sessions.
Example tests reject invalid template shapes and matching prestate data without consuming stored data.

The native environment shares system-process setup with ordinary execution.
Callback regressions cover hashing, block context, deploy context, custom handlers, generated payloads, and denied COMMs.
They compare completed charges and tuple effects, and reject changed context before successful replay completion.
Initialization occurs before shared access. Existing concurrent session tests cover publication and restoration after construction.
These checks do not establish full allocation bounds, external-service correctness, or wallet settlement.

Replay-to-funding tests extend those fixtures through counted resource discharge, obligation projection, canonical allocation, and native settlement amounts.
An independent reference sums all four weighted resource dimensions over authority leaves.
The fixture uses that reference for both recorded usage and denial thresholds.
Nonzero-price cases compare complete obligation keys, quantities, assignments, and cursors before and after replay and restoration.
Generated cases vary one through nine owners. A separate example uses 33 owners.
These counts bound the tests, not the funding implementation.
The tests enforce the projection and conservation contracts in `NativeReplayAccounting.v`, `PrepaidResourceDischarge.v`, and `SignedPhloFunding.v`.
They supply funding eligibility and fresh resources. They do not establish signed consent, persistent wallet mutation, or complete funding-family production.

The separate native COMM integration fixture connects authorized wallet snapshots to original execution and independent native replay.
It covers one-owner and three-owner signed envelopes at a nonzero adopted price, with success and user-error cases.
The test compares four private settlement roots and every source balance, then rejects a repeated settlement without a state change.
It also rejects altered sessions, usage, trace coverage, and exhausted host budgets.
`NativeFundingSnapshot.v` proves the adapter's completion gate, failure-state selection, and evidence-preservation contract.
The prepaid variant consumes one of two rooted cells and checks exact receipt preservation for the remaining cell.
Both variants supply an explicit funding case. They do not prove complete family generation or production issuance of prepaid resources.
The root-binding section of `NativeFundingSnapshot.v` preserves the original funding root separately from the completed runtime root.
Its lemmas reject substitution of either binding and prohibit incomplete or unauthorized replay from supplying settlement roots.
`NativeSettlementRoots.tla` checks these bindings and independent settlement eligibility for two workers.
Negative controls expose original-root-only runtime checks and funding recapture after execution.
Separate controls expose missing checks for submitted funding and runtime roots.

The completion-evidence section of `NativeReplayAccounting.v` specifies the granted-row projection after complete replay.
Six lemmas establish the completeness requirement, exact projection, membership, append composition, capacity bound, and permutation preservation.
Rust properties check original order, repeated identifiers, denied rows, retry exclusion, shared payload identity, and failure before unpaid traversal or backing allocation.
The production adapter obtains the evidence while the exclusive session boundary remains held.
Loom checks that parallel publishers and restoration cannot change the completed ledger during that boundary.
Callback regressions compare the projected measurements with the original runtime measurements and reject new snapshots after restoration or closure.
These snapshots prove historical accounting completion only. They do not freeze state or independently authorize settlement.

The authority-projection section of `NativeReplayAccounting.v` specifies balances for an arbitrary purse type and finite event lists.
Ten lemmas cover publication, cancellation, permutation, capacity bounds, exact restoration, complete event coverage, and detection of missing debits.
The capacity theorem requires unique event ownership and a sufficient allocation for the complete event set.
These are authority-unit contracts. They do not select a monetary allocation or change price semantics.

`NativeSourceEncoding.v` proves byte preservation and bounded successful encoding for reserved output chunks.
It also proves rejection without a source result and preservation of identities computed from equal encodings.
Native source constructors reserve buffer growth, byte writes, sorting, and digest output before those operations.
Generated tests compare every source field with legacy constructors and exercise exact budgets and rejected writes.
Allocator instrumentation checks encoder allocation requests for nested Rholang values.
The typed input adapter uses the checkpoint field walker before encoding.
`NativeCheckpointBacking.v` proves that inspection preserves verification charges and removes only payload-copy backing from the modeled charge trace.
Every successful clone budget permits inspection, and every inspection prefix fits its complete trace budget.
Generated Rust tests check exact budgets, rejection below each required dimension, unchanged inputs, and prepaid worklist allocations.
Session regressions exercise a single source through authority resolution, operation execution, rejection, and checkpoint restoration.
These checks do not bound arbitrary custom serializer work before output or establish complete native execution resource bounds.

`NativeReplayAuthority.tla` checks concurrent authority reservations, publication, cancellation, capture, and restoration.
Its checked instance has two workers, two purses, two COMM events, one transfer event, one denied event, and four preparation attempts.
Overlapping demands exercise shared capacity. The purse count bounds this model-checking instance, not the implementation or the Rocq theorem.
Three negative controls omit a COMM debit, omit authority restoration, or exclude pending reservations from the capacity check.
They must violate `ExactAuthority`, `ExactAuthority`, and `NoOverdraw`, respectively.
The model assumes authenticated grants and unique event identities. It does not establish matching, retry provenance, or complete runtime integration.

`authority_replay_contract_tests.rs` checks production authority accounting against these algebraic contracts.
Generated histories mix COMM charges, repeated identities, transfer preparation, commit, cancellation, and transfer rollback across one through 32 purses.
Threaded cases make COMM charges compete with transfer reservations and check capacity preservation after cancellation.
These tests cover the shared budget behavior. The native replay adapter must additionally reproduce that behavior during execution and coupled restoration.

Native replay publication tests exercise the runtime budget's prepared authority effects, not only the mathematical projection.
Sparse-ledger properties compare arbitrary maps and operation sequences with the existing copying resource algebra, including full-width overflow and explicit zero entries.
Failed updates must preserve every original balance, including keys checked before the failing key.
Loom imports the production sparse update functions and checks shared-purse capacity, publication, cancellation, reentry, and failed concurrent updates.
This checks the imported transitions under instrumented mutexes, not the complete interpreter or allocator.
Generated cases prepare multiple effects, permute publication order, cancel selected effects, and compare each purse's realized and reserved demand.
Examples reject an unpublished retry owner, changed retry authority, duplicate fresh events, pending-stack overdraw, active checkpoints, and foreign generations.
Parsed-process regressions compare play and replay authority events, realized demand, rejected frontiers, and byte-observation multiplicity.
They restore tuple, replay-ledger, and authority state, then repeat execution to detect duplicate charges.
A cancellation fixture holds the deploy-context lock and interrupts evaluation. The interrupted environment rejects reuse and completed-evidence export.
These tests do not instrument the complete authority implementation with Loom or establish complete authority-copy allocation bounds.

Native evaluation uses the ordinary interpreter's result assembly and error handling with the checked replay snapshot.
The contracts in `EconomicFailureSummary.v` require platform failures to veto retained charges, regardless of concurrent user failures.
The replay accounting lemmas require complete operation coverage before evidence export.
These contracts are prerequisites for result assembly. They are not a proof of refinement for the complete Rust environment.

Parsed-process tests compare every accounting result field with recorded execution and checked replay evidence.
They cover empty processes, successful execution, denied introductions, denied COMMs, system callbacks, and both supported mergeable channel types.
Generated callback cases vary payloads and compare complete result evidence after checkpoint restoration.
Repeated evaluation without restoration must fail without changing the completed authority state.
An empty trace cannot supply completed evidence before evaluation.

Host-rejection regressions cover failure before evaluation, during checkpoint preparation, and after a published COMM.
Each result must carry a platform veto, zero cost, and no accounting recordings or authority receipts.
Mid-execution rejection must restore tuple and authority state.
These tests establish the tested evaluation boundary behavior. Wallet settlement requires separate integration evidence.

`NativeReplayExport.tla` separates concurrent operation preparation, tuple mutation, accounting publication, evidence capture, persistence, closure, and export.
Its instance uses two workers, every subset of granted operations, and one restoration.
The model checks complete evidence, consistent state capture, persistence before export, and one successful export per session.
Negative controls permit incomplete replay, release the boundary early, omit persistence, or permit reuse.
Each control must violate its named invariant before the safe configuration qualifies.
The model treats a root as an injective state identity and persistence as an acknowledged storage action.
It does not prove cryptographic collision resistance, backend crash recovery, or allocation bounds.

Native-session properties generate retained and discarded histories across five channels and reopen the exported root to compare exact data.
These boundary properties use a test epoch. They do not independently establish operation-journal completeness.
Examples check rejection before publication, concurrent exporters, shared backing stores, and a persistence panic that prevents further session access.
Parsed Rholang tests compare native and recorded state roots for empty processes, persistent sends, joins, mergeable channels, and denied charges.
They also compare the exported operation journal and accounting observations.

The replay-ledger Loom target imports production `ReplayState` and models export competing with restoration and an observer.
It requires stable evidence until persistence and closure. Its negative control publishes an export before the modeled storage acknowledgment.
The target does not execute the native history writer under Loom.
Full persistence resource bounds and funded settlement composition remain separate obligations.

`CheckpointLocalHandoff.v` specifies local-state preservation when a history reader fails after backend root publication.
The proof covers arbitrary finite failure prefixes, every local-state projection, the original retry trace, and independent local publications.
`CheckpointLocalHandoff.tla` checks two checkpoint workers with interleaved preparation, failure, retry, and publication.
Its negative controls publish local history or drain traces before reader preparation and must violate failure-state preservation.
Rust fault-injection properties compare retries with execution without injected failures, including repeated errors and independent concurrent instances.
These contracts require exclusive checkpoint ownership per instance. They do not prove backend crash atomicity or allocation bounds.
See [local checkpoint publication](cost-accounting-impl/observed-funding-outcome.md#local-checkpoint-publication) for the implementation sequence and model limits.

`NativeDatumRetirement.v` also proves exact retirement selection and requested result-array backing bounds over arbitrary finite lists.
Incoming and persistent tuples cannot enter the retirement selection. The selection length cannot exceed the candidate count.
The backing bound includes both result entries and retirement indexes. It composes across batches.
Rust properties check exact selection, original match order, backing requests, and checked overflow.
Reservation-failure tests reject each preparation boundary. A clone-rejection fixture checks that preparation moves channels and payloads.
The shared fallible heapsort has generated ordering and failure-permutation tests. These results do not establish full runtime allocation bounds or funded-contract integration.

The native region projection retains complete region evidence for each positive measured dimension.
Its theorems quantify over arbitrary region types and list sizes, rather than a fixed wallet count.
They establish exact source and quantity, completeness, multiplicity, append composition, and permutation preservation.
Rust properties check the full dimension-region product, and paired runtime tests compare complete demand through recorded replay.
These projection proofs do not authenticate custody, acquisition terms, or receipt backing.

The purse projection attaches canonical signature channels without replacing original region or authority evidence.
Its five lemmas preserve complete evidence, counts, aliased demands, permutations, and the original region-to-channel binding.
They assume a fixed channel function, not an injective function.
The native mapping rejects conflicting region identities and preserves distinct authorities that share a channel.
Independent channel-reference tests cover atom hashes, compound multiplicity, unit authority, limits, and repeated observations.
This model does not establish spending permission or complete native settlement.

The acquisition-demand projection binds complete located measurements to exact selected schedule bytes.
Eight lemmas preserve source evidence, typed fields, occurrence counts, permutations, append composition, quantities across term changes, weighted usage, and prefix bounds.
Rust properties use independent wider-integer charge calculations and compare complete ordered evidence under input permutation and changed acquisition prices.
Native tests check the adopted genesis policy and replay the same measured resource demands through the existing discharge and execution checkers.
These checks do not authorize current-price substitution for historical prepaid terms or establish complete funded admission.

Nine additional lemmas define exact native execution reservations and preserve the dimension-region valuation sum.
They establish rejection without a changed counter, zero-charge acceptance, composition, conditional commutation, and machine-bound refinement.
The [reservation contract](cost-accounting-impl/raw-byte-observations.md#native-execution-reservations) separates runtime enforcement from complete funded-deployment integration.
Its concurrent model includes prepared workers, competing identities, cancellation, and quiescent reset.
Mutation controls expose stale-counter acceptance and cross-generation workers.
Rust properties compare native reservations with typed acquisition usage, including arbitrary authority cohorts and full-width quantities.
The Loom test covers the actual prepared-charge and reservation types within a shared receipt-publication critical section, not the complete RSpace transaction.

Six acceptance lemmas preserve exact receipt-ledger usage, the execution ceiling, compatible retries, and distinct nonpersistent occurrences.
Runtime history properties compare these transitions after each generated operation.
Threaded tests exercise competing identities and arbitrary-size authority representations under the production accounting lock.
Native play and recorded replay compare complete measurements, unsigned usage, consumed replay events, and final RSpace roots.
These tests do not establish the complete authenticated funding and settlement path.

`PrepaidResourceDischarge.v` also models explicit-stack restoration of stored authority nodes.
Five reconstruction lemmas establish stack composition, exact round trips, and exact original encoding for every successful result.
The native decoder preserves the original resource location, class, acquisition terms, and full authority tree.
Independent parser properties cover incomplete trees, multiple trees, arbitrary authority bytes, and exact limits.
The rooted prepaid inventory uses that decoder and retains original acquisition evidence separately from current physical authority.
These representation proofs do not establish transfer authorization or authenticate backing by themselves.

The same theory models sequential binding of prepaid units to measured demand positions.
Ten lemmas establish matching positive sources, unchanged shapes, per-position residual bounds, exact consumption counts, weighted conservation, and sequence composition.
Exact counts remain necessary when resource valuation or price is zero.
The native implementation binds unique rooted prefixes and preserves original acquisition terms while constructing residual fresh demand.
Property tests check count conservation, operation order, composition, typed identity, original terms, host limits, and independently calculated charges.
The model abstracts resource shapes and weights. It does not prove physical capture, ownership transfer, canonical search completeness, or the complete funded lifecycle.

The receipt model's reset clears both occurrence rows and identity history.
An allocation update that clears rows but retains persistent retry metadata is not this reset.

Partial clearing marks history as lost if occurrence rows or retained persistent identities exist, or history was already incomplete.
Empty initialization preserves existing completeness. An unmeasured direct communication marks history as lost even without an occurrence row.
Snapshot completeness requires a measured context, intact history, and a raw tuple in every occurrence row.
Later appends cannot repair lost history. A full reset restores history but does not establish a measured context.

Retained retry metadata must reference immutable receipt data, not indices into cleared occurrence rows.

The full reset requires a quiescent evaluation boundary, where no earlier observer can still publish.
The model preserves previously owned snapshots across append and partial-clear operations.
These proofs do not establish that native code enforces quiescence or refines every lifecycle operation.

The [numeric merge record](cost-accounting-impl/numeric-merge-authority-preservation.md#concurrent-funding-correspondence-model) connects retained authority to independent funding, settlement, and replay checks.
Its bounded model passed nineteen safety invariants, thirteen fault controls, and one recovery-reachability check.
That model does not establish general liveness, cross-root merge correctness, or complete Casper refinement.
The declared trust base consists of the Rocq 9.1.1 kernel, the Rocq Stdlib, and one `hash_process` encoding parameter.
That parameter has three explicit section hypotheses (Section 12.1).
The consensus-critical results
(`token_monotone_*`, `ca_cost_deterministic`, `ca_step_deterministic`,
`fuel_events_consumed_perm`) are unconditional and report
`Closed under the global context` under `Print Assumptions`.

The catalog also includes twenty-two state-import refinement modules.
The retry module bounds definite compare-and-swap conflicts through fresh, mixed-time observations and exact-byte-preserving concurrent writes.
It includes the last conflict when a subsequent read fails and excludes duplicate physical guards through normalization.
It also proves disjoint raw and legacy key encodings for valid 32-byte identities.
The bound does not establish elapsed-time limits or recovery under permanent storage failure.
The checkpoint module derives readable new roots from contextual construction evidence and compatible physical writes.
Its physical theorem preserves the exact 32-byte root identity and previously captured readable roots.
This proof does not establish that the current native writers satisfy every premise.
The state-import record on the Casper completion branch lists the native gaps, regression results, and concurrent-model boundaries.
The history-observation module separates physical storage reads from repeated logical traversal lookups.
It derives checked-byte provenance and preserves successful lookup results as the attempt cache grows.
Received-key absence retains its own observation record and still requires a transaction-time comparison.
The read-tape module connects the exact callback sequence to strict accepted-page cursor execution.
Preparation precedes traversal at the actual physical-trace prefix, and accepted completion consumes every callback successfully.
The final checked overlay derives from that same trace, with unchanged skip, budget, and shared-occurrence semantics.
Complete-root publication and full native error correspondence remain separate connections.
The observation module connects per-location physical cold reads to current-state commit checks and authorized typed consumption.
It distinguishes unread locations, observed absence, present bytes, and read failure.
Its trace permits compatible concurrent writes and derives read-once cache behavior without assuming unique records.
The production adapter must still satisfy this cache contract.
The cold module proves payload framing and derives readable closure from completed consuming scans.
It preserves typed results across guarded writes and separate alias lookups.
The concrete nested decoders remain explicit native conformance obligations.
The encoded-cold module distinguishes absent aliases, malformed present bytes, and decoded leaves.
It preserves existing bytes and split-reader results across guarded commits.
Exact comparison of both observed aliases transfers preflight checks to the current commit state without losing unrelated concurrent writes.
Its extended proof composes arbitrary cold batches with guarded history insertions and preserves every previously consumable root.
Repeated keys, definite rollback, and commit-time observation checks refine the consuming scan's write-preservation contract.
The closure and storage modules quantify over hash functions without an injectivity assumption.
They establish conditional graph closure and exact storage-binding preservation.
The page module preserves selected leaf and history occurrences across arbitrary finite page sequences.
The codec module proves exact record acceptance and distinguishes raw-byte identity from canonical slot lookup.
The cursor module characterizes canonical wire cursors and their exact field widths.
The traversal module proves authenticated path resolution and correspondence between wire and closure-model history reads.
It also proves path preservation across compatible writes between successive node reads and after the final read.
The stack module reconstructs exact ancestor frames and preserves later siblings across shared-subtree visits.
The export module connects successful traversal to history budgets, skip counts, root anchors, and separate leaf/history projections.
It proves finite-prefix preservation across compatible interleaved writes and a decreasing measure for successful bounded traversal steps.
The execution module proves total slice evaluation over a mathematical reader, with exact success and read-failure results.
It also proves final-view correspondence for budgeted, anchored export with compatible writes before and between reads.
The wire module separates ordered traversal references from continuation metadata and deduplicated payload rows.
It proves exact residual-stack reconstruction and strict nonterminal cursor progress for anchored and interleaved export.
It binds captured root bytes to their hash and decoder, and requires exact unique-key payload coverage without a fixed row order.
Successful payload loading preserves exact rows and key coverage across compatible interleaved writes.
The occurrence module binds each emitted reference to its exact traversal step and original-root path.
Its annotated cursor relation covers Start anchors, Resume, skipped entries, and exact final-history selection.
The overlay module checks every received history row and proves successful preparation independent of row order.
It connects checked raw-history readers, exact occurrence annotations, and encoded response cursors.
The received-cold module checks every raw response row against all matching occurrence kinds before normalization.
It excludes durable fallback and preserves decoded maps under arbitrary row permutations, including keys absent from the response.
Its composition theorem connects the exact operational cursor witness to typed reads after guarded cold batches.
It checks compatible trailer handling and conflicting duplicate rejection without assuming hash injectivity.
These results do not establish real storage latency bounds, whole-transfer liveness, or publication validity.
They do not establish correctness of the current network importer.
The state-import record on the Casper completion branch states the implementation gaps and focused proof evidence.

**Claim boundary.** This document is the repo-local verification record.
It does not modify the external paper. Its implementation-facing claims
are aligned with the staged `f1r3node-rust` cost-accounting replacement.
Where a historical theorem name is broader than its statement, the
statement is authoritative: `translation_faithful` proves contextual
reachability of a pure-rho witness, not syntactic equality with the
translated target state; `translation_backward_soundness` proves a
source-level fuel bound, not full reflection of arbitrary translated
pure-rho reductions back to `ca_step` for the legacy compositional
`P_tr` image. Full backward reflection is instead proved for the
recursive metered implementation relation `well_reflected`.

---

## Table of Contents

1. [Introduction](#1-introduction)
2. [Glossary of Symbols and Key Terms](#2-glossary-of-symbols-and-key-terms)
3. [The Pure Rho Calculus](#3-the-pure-rho-calculus)
4. [The Cost-Accounted Extension](#4-the-cost-accounted-extension)
5. [The Compositional Translation](#5-the-compositional-translation)
6. [Headline Theorems](#6-headline-theorems)
7. [Proof Architecture](#7-proof-architecture)
8. [Deep Dive: Key Proof Techniques](#8-deep-dive-key-proof-techniques)
9. [Mathematical Proofs](#9-mathematical-proofs)
10. [TLA+ Correctness Model](#10-tla-correctness-model)
11. [Module Reference](#11-module-reference)
12. [Assumptions and Trust Base](#12-assumptions-and-trust-base)
13. [References](#13-references)

---

## 1. Introduction

### 1.1 Problem Statement and Context

The **rho calculus** (ρ-calculus) is a reflective higher-order process
calculus in which channels are the quoted codes of processes, and
processes may be recovered from channels by dequotation [1]. It is a
variant of Milner's π-calculus [2] distinguished by reflection — names
are quoted processes, and processes can be dereferenced from names —
and serves as the formal core of **Rholang**, the smart-contract
language of the RChain / F1R3FLY platform [3].

In production, every Rholang deploy is gated by a cost-accounting
mechanism called the **phlogiston** (phlo) system: deploys carry digital
**signatures**, each associated with a **token balance**, and execution
consumes phlo proportionally to the resources used. Historically, this
layer has lived *outside* the calculus — as a privileged runtime
extension of Rholang's evaluator that intercepts communication events
and debits a balance held in a mutable counter. The asymmetry between
the two evaluation orders supported by the runtime (produce-first vs.
consume-first) has been observed to introduce order-dependent cost
divergence, forcing either scheduling serialization or dual-cost
reconciliation at the validator layer.

Meredith [4] proposes a structural fix: the cost-accounting layer can be
**translated back** into the pure rho calculus via a compositional
encoding. Signatures become channels, tokens become messages on those
channels, and signed processes must consume *fuel* — a token output on
the signature channel — before they can communicate. The resulting
translation is compositional on systems, lives entirely within the
reflective syntax of [1], and offers the prospect of cost determinism as
a *theorem* about the calculus rather than an invariant the runtime
must engineer.

### 1.2 Contribution

This article proves that claim. Concretely, we contribute:

1. A complete **Rocq 9.1.1** mechanization of the cost-accounted rho
   calculus, its compositional translation back into pure rho, and the
   infrastructure (`Split`, `Join`, persistent mediators) required to
   discharge the paper's five reduction rules (Section 5). The
   development spans 296 modules and 134,171 lines, with 6,651 `Qed.` or
   `Defined.` proof obligations and zero `Admitted` / `admit` /
   `Axiom` declarations.

2. Machine-checked **contextual forward reachability**
   (`translation_faithful`, aliased as
   `translation_contextual_reachability`),
   **strong bisimulation** (`translation_strong_bisimilar_generic`),
   **per-step reverse simulation** (`gate_per_step_reverse_generic`),
   and **recursive whole-system backward reflection**
   (`well_reflected_backward_reflection`) theorems. The gate theorems
   are generic over atomic and compound signatures with arbitrary
   nesting; the whole-system theorem applies to the implementation
   metering relation that re-gates every continuation (Section 6).

3. A collection of **consensus-critical** unconditional theorems that
   go beyond the claims sketched in [4]: token conservation
   (`token_monotone_step`, `token_monotone_reachable`,
   `token_strictly_decreases`), strong normalization
   (`ca_strongly_normalizing`, `ca_max_steps_bound`), local and full
   confluence (`ca_local_confluence`, `newman`, `ca_confluent`,
   `ca_normal_form_unique`), cost determinism
   (`ca_cost_deterministic`), step determinism for single-token
   systems (`ca_step_deterministic`, `single_token_path_unique`), and
   fuel-event multiset determinism (`fuel_events_consumed_perm`).

4. Independent **TLA+** finite-state correctness models (Section 10),
   verified by TLC and cross-checked through Apalache for symbolic N-ary
   authority, the typed threat/search-frontier models, and bounded
   independent-validator replay-root materialization. The finite located OSLF
   model additionally checks spatial separation, exact modal post-state,
   conservative-evidence soundness, and five required counterexamples for
   contraction, weakening, surface aliasing, false modal evidence, and
   candidate-created supply. The suite also includes the
   validator behavioral contract proven deductively by TLAPS in
   `formal/tlaplus/validator/Validator.tla` (Section 10.7): the four core
   protocol/scheduling models up to 12,960 distinct states, plus
   runtime-budget replay, threat-model, search-frontier, and typed
   mergeable-channel models that check implementation-facing invariants —
   catching specification bugs that a universally-quantified proof could
   still miss.

5. Machine-checked **replication encoding support** for the persistent
   infrastructure used by the translation: Meredith's reflective
   encoding performs the expected one-step unfold
   (`bang_encoding_unfolds`), and every weak input/output barb of the
   body propagates to both `PReplicate body` and
   `bang_encoding x body` (`preplicate_bang_encoding_body_barbs_sound`,
   Section 6.5; summarized by `replication_encoding_forward_barb_sound`,
   Section 6.6). The development intentionally does not assume a
   bidirectional projection from wrapper behavior back to a single body
   copy, because that is stronger than the standard replication law and
   is not required by the cost-accounting correctness chain.

The paper [4, §6.4 Implementation Path] anticipates a Lean 4 mechanization of
the translation; the present development fulfils that role in Rocq and
extends it with the consensus-critical theorems of item (3) and the
replication-encoding support of item (5).

### 1.3 Related Work

The rho calculus was introduced by Meredith and Radestock [1] as a
reflective refinement of Milner's π-calculus [2]; this article uses [1]
as the canonical source for the operational semantics and for the
reflective encoding of replication (Sections 6.6 and 12.3). Sangiorgi
and Walker [5] provide the foundational theory of bisimulation used in
our strong-bisimilarity proofs, including the relationship between
strong bisimilarity and barbed congruence invoked in Section 12.3 and
the classical "!P is strongly bisimilar to P ∣ !P" theorem
([5, Theorem 2.2.8]) that gates the reverse direction of our weak
barbed equivalence (Section 6.6). The bisimulation-up-to-expansion
technique of [5, §2.4.3] is identified as the path for a future
direct mechanization of those results. The cost-accounted calculus
and its compositional translation come from Meredith [4]; this article
is the machine-checked companion to that paper.

### 1.4 Outline

Section 2 fixes notation and defines every symbol used in the remainder
of the document. Section 3 recalls the pure rho calculus — syntax,
substitution, structural equivalence, and operational semantics —
following [1]. Section 4 introduces the cost-accounted extension of [4],
its five rewrite rules, and the token-conservation lemma. Section 5
presents the compositional translation `N⟦·⟧`, `T⟦·⟧`, `P⟦·⟧`, `S⟦·⟧`
that maps cost-accounted systems back into the pure calculus, along
with the `Split` and `Join` mediator processes. Section 6 states the
headline theorems (contextual forward reachability, strong bisimulation, per-step
reverse, recursive whole-system reflection, and token conservation);
Section 7 describes the three-layer
proof architecture of the Rocq development; Section 8 dives into the
key proof techniques (coinductive bisimulation, heads-list permutation,
signature-size channel distinctness, stuck-process arguments). Section 9
gives end-to-end mathematical proofs of every claim. Section 10 presents
the complementary TLA+ model-checking results. Sections 11 and 12
document module traceability and the trust base. Section 13 lists
references.

### 1.5 Verified Properties (Detail)

Expanding on the contributions listed in Section 1.2:

| Property                                  | Headline Theorem                            | Meaning                                                                                                                                                    |
|-------------------------------------------|---------------------------------------------|------------------------------------------------------------------------------------------------------------------------------------------------------------|
| **Contextual forward reachability**       | `translation_faithful` / `translation_contextual_reachability` | Every cost-accounted step has a pure-rho witness reachable from the translated image plus any required closed Split context                                |
| **Strong bisimulation**                   | `translation_strong_bisimilar_generic`      | The translated fuel gate is operationally transparent: the gated process behaves identically to the original                                               |
| **Per-step reverse simulation**           | `gate_per_step_reverse_generic`             | The fuel gate's reduction is fully determined: any first step from the gated system reaches the canonical final state                                      |
| **Whole-system backward reflection**      | `well_reflected_backward_reflection`        | Every pure-rho step from the recursive metered implementation target reflects to a real `ca_step` and a recursively metered successor                     |
| **Token conservation**                    | `token_monotone_reachable`                  | Fuel is never created; every cost-accounted step strictly decreases total token count                                                                      |
| **Fuel-gate safety**                      | `FuelGateSafety` module                     | No signed process can communicate without first acquiring fuel from its signature channel                                                                  |
| **Strong normalization**                  | `ca_strongly_normalizing`                   | Every cost-accounted system is well-founded under `ca_step`; no infinite reduction sequence exists                                                         |
| **Local confluence**                      | `ca_local_confluence`                       | Any two one-step divergences from the same state can be joined in one step each (the diamond property)                                                     |
| **Full confluence**                       | `ca_confluent`                              | Every divergence can be joined, via Newman's lemma applied to well-founded `ca_step` (Coquand 1994, constructive)                                          |
| **Cost determinism**                      | `ca_cost_deterministic`                     | Two validators reaching any terminal state from the same source agree on the total fuel consumed, regardless of order                                      |
| **Step determinism (single-token)**       | `ca_step_deterministic`                     | When at most one `SToken` leaf is in flight, `ca_step` has a unique successor — justifies ordered fuel-event hashing                                       |
| **Forward barb propagation**              | `preplicate_bang_encoding_body_barbs_sound` / `replication_encoding_forward_barb_sound` | Every weak input/output barb of `body` lifts to both the primitive `PReplicate body` and the reflective `bang_encoding x body` wrappings, axiom-free |

The original gate-level headline properties (contextual forward
reachability, strong bisimulation, per-step reverse simulation) are
**fully generic** over the signature type: they cover the unit signature
`()`, hash signatures `hash(σ)`, and compound signatures `s₁ & s₂` with
arbitrary nesting. Whole-system backward reflection is stated over the
recursive metered implementation relation `well_reflected`, not over the
legacy raw `S_tr` image.

The results above fall into four pedigree classes:

(a) **Direct mechanizations of paper claims.** Contextual forward reachability,
strong bisimulation, per-step reverse simulation, and fuel-gate
safety mechanize the per-rule simulation arguments and the
capability-security observations sketched in [4, §4 and §5].

(b) **Formal verifications of properties of the paper's algorithm.**
The token-chain encoding `T⟦σ:T'⟧ = N⟦σ⟧!(T⟦T'⟧)` (paper [4, Appendix A]) is
*itself* the algorithm that guarantees sequential firing: at most one
token message sits on any signature channel at a time, and each
fuel-gate firing dequotes the next token into existence. Step
determinism (`ca_step_deterministic`) and single-token path
uniqueness (`single_token_path_unique`) — together with fuel-event
multiset determinism (`fuel_events_consumed_perm`) — *verify* this
property; they do not introduce the ordering, which is paper-original.

(c) **Proof-original extensions beyond the paper.** Strong
normalization, local confluence (the diamond), full confluence (via
Newman's lemma), normal-form uniqueness, cost determinism for arbitrary
parallel deploy compositions, and recursive whole-system backward
reflection are not stated or sketched in [4]; they are introduced and
proved in this development.

The cost-determinism chain rests on a single local-confluence diamond:

![Local-confluence diamond. A system S (amber) takes two divergent one-step `ca_step` reductions to S₁ and S₂ (blue), which rejoin in one green `ca_step` each at S′ — the diamond property (`ca_local_confluence`, `Confluence.v:269`). A side note records Newman's lemma (`Confluence.v:364`): strong normalization (`StrongNormalization.v`) plus local confluence lift to full confluence (`ca_confluent`), then to a unique normal form (`ca_normal_form_unique`), and hence to a schedule-independent total cost (`ca_cost_deterministic`, `Confluence.v:474`).](diagrams/confluence-diamond.svg)

(*Source: [`diagrams/confluence-diamond.dot`](diagrams/confluence-diamond.dot) — render with `tred docs/casper/theory/diagrams/confluence-diamond.dot | dot -Tsvg -o docs/casper/theory/diagrams/confluence-diamond.svg` (or `./render.sh confluence-diamond.dot`).*)

(d) **Replication-support results.** The one-step reflective unfold
(`bang_encoding_unfolds`) and body-to-wrapper weak-barb propagation
(`preplicate_bang_encoding_body_barbs_sound`,
`replication_encoding_forward_barb_sound`) justify the persistent
mediator design used by the translation without adding any axiom to
the proof context.

### 1.6 Scale

| Metric                                           | Value                                                      |
|--------------------------------------------------|------------------------------------------------------------|
| Rocq source files                                | 296 modules                                                |
| Total lines of Rocq                              | 134,171                                                    |
| Proven lemmas and theorems (`Qed.` / `Defined.`) | 6,651                                                      |
| `Admitted` / `admit`                             | **0**                                                      |
| Named `Axiom` declarations                       | **0**                                                      |
| Proof assistant                                  | Rocq (Coq) 9.1.1 (also typechecks under 9.1.0)             |
| Explicit assumptions                             | 1 encoding parameter + 3 section hypotheses (see [Section 12](#12-assumptions-and-trust-base)) |

The `hash_process` parameter and its three section hypotheses scope only the *translation-side* theorems
that reason about hash-derived signature channels (contextual forward reachability,
per-step reverse, atomic and compound bisimulation, fuel-gate safety
for hashed signatures). There are no theorem-level axioms in the
development. The *consensus-side* headline results —
`ca_strongly_normalizing`, `ca_local_confluence`, `ca_confluent`,
`ca_normal_form_unique`, `ca_cost_deterministic`, `ca_step_deterministic`,
`single_token_path_unique`, `token_monotone_step` /
`token_monotone_reachable` / `token_strictly_decreases`, and
`fuel_events_consumed_perm` — all report `Closed under the global context`
under `Print Assumptions` (verified live; see Section 12.1 for the
per-theorem dependency table). No consensus-critical result depends
on any axiom from Section 12.2.1.

### 1.7 Module Dependency Graph

The foundational 32-module subgraph of the 296-module formalization
(`formal/rocq/cost_accounted_rho/theories`) organizes into **seven dependency
tiers**. Figure 1.7 renders that foundational subgraph, transitively reduced
(`tred`) to its minimal skeleton: an edge `A → B` reads "module `B` imports
module `A`," so every arrow points from a dependency to its dependent and the
graph flows strictly downward across tiers (no upward references). A module's
tier is its depth in the import order; the tiers refine — and are colour-keyed
cool→warm to match — the proof-layer narrative of
[§7.1](#71-the-proof-layers).

![Dependency graph of the foundational cost-accounted-rho proof subgraph. The graph shows 32 foundational Rocq modules in seven dependency tiers. Two dashed modules outside the 32, AuthorityPresentation and RotatingMonetaryAllocation, are leaf modules that TokenConservation imports since DR-135. The current 296-module catalog also includes native syntax, GSLT interfaces, authority, settlement, admission, spatial and modal checks, and refinement modules. The repository's _CoqProject lists every module.](diagrams/module-dependency-graph.svg)

(*Source: [`diagrams/module-dependency-graph.dot`](diagrams/module-dependency-graph.dot) — render with `tred docs/casper/theory/diagrams/module-dependency-graph.dot | dot -Tsvg -o docs/casper/theory/diagrams/module-dependency-graph.svg` (or `./render.sh module-dependency-graph.dot`). Edges are extracted from the foundational modules' `Require Import` statements; `tred` removes transitively redundant edges. The authoritative full ordered catalog is `formal/rocq/cost_accounted_rho/_CoqProject`.*)

**Cost-determinism critical path.** The consensus-critical determinism result
threads Tier 3: `TokenConservation → StrongNormalization → Confluence →
StepDeterminism`, with `Confluence` discharging `ca_cost_deterministic`
(`Confluence.v:474`). Because this chain depends only on Tiers 1–3, it is
independent of the weak-barb / replication leaves (Tier 6) and the economic and
capstone tiers (Tiers 5 and 7).

**Critical paths:**

- **Consensus stack** (Layers 1–3 of §7.1):
  `RhoSyntax → RhoReduction → Translation → TranslationFaithfulness → Bisimulation`.
- **Replication-support stack** (Layers 4–5 of §7.1):
  `RhoReduction → WeakBarbedEquiv → Replication` and
  `Bisimulation → Replication` (Replication draws from both the main
  consensus stack and the new weak-barb framework).

**Leaf status.** `Replication` is a leaf of the DAG — no other module
imports it. Its replication-specific proof infrastructure therefore
cannot propagate into any consensus-critical result; this
non-propagation is an immediate consequence of the dependency-graph
shape.

---

## 2. Glossary of Symbols and Key Terms

### 2.1 Process-Algebraic Notation

| Symbol         | Name                  | Meaning                                                         |
|----------------|-----------------------|-----------------------------------------------------------------|
| `0`            | Nil / stopped process | Does nothing                                                    |
| `for(y ← x) P` | Input prefix          | Wait on channel *x*, bind received name to *y*, continue as *P* |
| `x!(Q)`        | Output                | Send the code of *Q* on channel *x*                             |
| `P ∣ Q`        | Parallel composition  | *P* and *Q* run concurrently                                    |
| `*x`           | Dequotation           | Recover the process whose code is channel *x*                   |
| `@P`           | Quotation             | Turn process *P* into a channel name                            |

### 2.2 Structural Equivalence

| Symbol         | Name                   | Definition                                                     |
|----------------|------------------------|----------------------------------------------------------------|
| `≡` (or `≡_S`) | Structural equivalence | Smallest congruence making `(proc, ∣, 0)` a commutative monoid |
| `≡_N`          | Name equivalence       | Induced on names: `@P ≡_N @Q` iff `P ≡ Q`                      |

The three axioms:

       P ∣ 0       ≡  P                        (identity)
       P ∣ Q       ≡  Q ∣ P                    (commutativity)
      (P ∣ Q) ∣ R  ≡  P ∣ (Q ∣ R)              (associativity)

### 2.3 Reduction

| Symbol | Name                | Definition                                                                                               |
|--------|---------------------|----------------------------------------------------------------------------------------------------------|
| `⇝`    | Single rho-step     | One application of COMM + contextual closure                                                             |
| `⇝*`   | Rho-reachable       | Reflexive-transitive closure of `⇝`                                                                      |
| `~~`   | Strong bisimilarity | Coinductive bidirectional step-matching (see [Section 8.1](#81-coinductive-bisimulation-via-cofixpoint)) |

### 2.4 Cost-Accounting Symbols

| Symbol    | Name                     | Definition                                              |
|-----------|--------------------------|---------------------------------------------------------|
| `s`       | Signature                | Digital identity: `()`, `hash(σ)`, or `s₁ & s₂`         |
| `T`       | Token                    | Fuel balance: empty `()` or gate `s:T`                  |
| `P^s`     | Signed process           | Process `P` annotated with signature `s`                |
| `S₁ ∥ S₂` | System parallel          | Parallel composition of cost-accounted systems          |
| `⤳`       | Cost-accounted step      | One fuel-consuming COMM                                 |
| `⤳*`      | Cost-accounted reachable | Reflexive-transitive closure of `⤳`                     |
| `‖S‖`     | Token count              | `system_token_count(S)`: total fuel units in system *S* |
| `Σ⟦s⟧`    | Supply pool              | Content-addressed fuel balance keyed by signature `s` (`from_sig(s)`); a ground signer's genesis-seeded wallet is `Σ⟦Ground(pk)⟧` (seeded from `wallets.txt` / `client_fuel_allocations`) |
| `Δ`, `Δ_s`| Demand                   | Fuel a deploy (lane `s`) requires to run — the `certified_upper_bound` of its source-token count |
| `Σ ≥ Δ`   | Funding obligation       | The acceptance-gate admission predicate (paper Definition 19): a deploy is admitted iff its supply covers its demand |
| `funding_sig` | Funding key          | The signer's ground-pubkey signature `Sig::Ground(pk)` (single) / `And`-fold over cosigners (multi); keys the wallet the gate proves `Σ ≥ Δ` against, so `Σ⟦signer⟧ == Σ⟦wallet⟧` (§D2.9). The wire-sig digest `Sig::Quote(…)` is then only the `deploy_id` |
| phlogiston | The one system token    | The single consumable: *phlogiston / token / REV* all name it (REV is a legacy name, not a separate token); `Pay(τ)` is a *type* on it, not a second token; stake is a locked-token role (DR-27, Greg 2026-06-15) |

### 2.5 Translation Symbols

| Symbol | Rocq Name | Domain → Codomain   | Purpose                                   |
|--------|-----------|---------------------|-------------------------------------------|
| `N⟦·⟧` | `N_tr`    | `sig → name`        | Signatures become channel names           |
| `K⟦·⟧` | `T_tr`    | `token → proc`      | Token-stack translation: tokens become messages (outputs). The repo's `T_tr` realizes the paper's `K⟦·⟧`; the paper reserves `T⟦·⟧` for the signed-term translation. |
| `P⟦·⟧` | `P_tr`    | `proc × sig → proc` | Signed processes become fuel-gated inputs |
| `S⟦·⟧` | `S_tr`    | `system → proc`     | Compositional system translation          |

### 2.6 Key Terms

| Term                  | Definition                                                                                                                                                                                     |
|-----------------------|------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| **Phlogiston** (phlo) | Rholang's gas/fuel accounting unit, analogous to Ethereum's gas                                                                                                                                |
| **Fuel gate**         | An input prefix on a signature channel that blocks execution until a token is consumed                                                                                                         |
| **Split**             | Mediator process: decomposes a combined token on channel `N⟦s₁ & s₂⟧` into separate atomic tokens on `N⟦s₁⟧` and `N⟦s₂⟧`                                                                       |
| **Join**              | Inverse of Split: combines two atomic tokens into a compound token                                                                                                                             |
| **Head**              | A top-level process constructor visible above all `PPar` nodes (i.e., a `PInput`, `POutput`, or `PDeref` at the parallel-composition surface)                                                  |
| **Head count**        | Number of heads in a process; preserved by structural equivalence                                                                                                                              |
| **Stuck process**     | A process with no top-level `PInput`/`POutput` heads, unable to participate in any COMM rule                                                                                                   |
| **De Bruijn index**   | A nameless representation of bound variables: each variable is a natural number counting the enclosing binders between it and its binding site [5]                                             |
| **Locally nameless**  | A binding representation that uses de Bruijn indices for bound variables and quoted processes for free names                                                                                   |
| **Lifting**           | The operation `lift_proc(d, c, P)` that increments all de Bruijn indices ≥ c by d, shifting variables past newly introduced binders                                                            |
| **Coinductive**       | A Rocq/Rocq-stdlib type constructor (`CoInductive`) whose inhabitants may be built from non-well-founded patterns, used here to express strong bisimilarity (§8.1)                             |
| **Cofixpoint**        | The term-level analogue of `Fixpoint` for coinductive types: a recursive term whose guardedness Rocq checks syntactically, used to construct an inhabitant of a coinductive proposition (§8.1) |
| **Guardedness**       | Rocq's syntactic criterion for productive cofixpoints: every recursive call must appear immediately under a constructor of the coinductive type (§8.1)                                         |

### 2.7 Replication and Observable Barbs

| Symbol / Term               | Name                             | Meaning                                                                                                                                                                                         |
|-----------------------------|----------------------------------|-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `!P`                        | Replication (Milner notation)    | Unbounded parallel self-composition; semantically `!P ≡ P ∣ !P`                                                                                                                                 |
| `PReplicate P`              | Rocq primitive replicator        | Inductive constructor in `RhoSyntax.v`; reduction rule `rs_replicate : PReplicate P ⇝ P ∣ PReplicate P`                                                                                         |
| `D_encoding x`              | Meredith–Radestock self-receiver | `for(y ← x){x⟨∣*y∣⟩ ∣ *y}` — input on *x* that re-posts the received name and its dereference                                                                                                   |
| `bang_encoding x P`         | Reflective replication encoding  | `x⟨∣D(x) ∣ P∣⟩ ∣ D(x)` — Meredith–Radestock's encoding of `!P` using only pure rho [1, §3]                                                                                                      |
| `P ↓ x`                     | Barb                             | *P* has a top-level input or output on channel *x* (§3.6); original conflated form in `RhoReduction.v`                                                                                          |
| `P ↓ᵢ x`                    | Input barb (receive observable)  | *P* has a top-level `PInput` on channel *x* (no output component; §3.6)                                                                                                                         |
| `P ↓ₒ x`                    | Output barb (send observable)    | *P* has a top-level `POutput` on channel *x* (no input component; §3.6)                                                                                                                         |
| `P ⇓ᵢ x`                    | Weak input barb                  | ∃ P'. `P ⇝* P' ∧ x ≡ₙ y ∧ P' ↓ᵢ y` — *P* can eventually exhibit an input barb on a channel name-equivalent to *x*                                                                               |
| `P ⇓ₒ x`                    | Weak output barb                 | Dual of weak input barb for outputs                                                                                                                                                             |
| `P ≈ₓ Q`                    | Weak barbed equivalence mod *x*  | For every *y* with `¬(x ≡ₙ y)`: `P ⇓ᵢ y ↔ Q ⇓ᵢ y` and `P ⇓ₒ y ↔ Q ⇓ₒ y`. Encodes "indistinguishable by observers restricted to non-*x* channels" (Section 6.6)                                  |
| **Visible channel**         |                                  | Any name *y* with `¬(x ≡ₙ y)` relative to a chosen hidden coordination channel *x*. Observables on visible channels count; observables on *x* are hidden                                        |
| **Hidden channel**          |                                  | The name-equivalence class of a designated coordination channel *x*; barbs on it do not count toward the equivalence relation `≈ₓ`                                                              |
| `only_replicate P B`        | Sole-replicate predicate         | Structural predicate stating that `PReplicate B` is the only nonzero-head constructor of *P*; every other head has `head_count = 0`. Analogue of `only_input`/`only_output`/`only_deref` (§8.6) |
| `name_not_free_in_proc x P` | Channel freshness                | *x* does not occur as the subject of any `PInput`, `POutput`, or `PDeref` anywhere in *P*, including under quotes. Required hypothesis for the encoding equivalence (Section 6.6)               |

> **Notation convention.** The subscripts `↓ᵢ` / `↓ₒ` and `⇓ᵢ` / `⇓ₒ` are used informally in running prose. The Rocq source instead names the four predicates `input_barb`, `output_barb`, `weak_barb_input`, `weak_barb_output`; the subscripted forms here read more naturally in mathematical exposition.

---

## 3. The Pure Rho Calculus

### 3.1 Syntax

Processes and names are mutually defined [1]:

        P, Q  ::=  0  ∣  for(y ← x) P  ∣  x!(Q)  ∣  P ∣ Q  ∣  *x
        x, y  ::=  @P

The rho calculus is distinguished from Milner's π-calculus [2] by
**reflection**: the quoting operator `@·` turns any process into a
channel name, and the dequoting operator `*·` recovers the process. This
eliminates the need for a separate namespace — channels *are* process
codes.

**Rocq encoding** (`theories/RhoSyntax.v:57`). The mechanization uses
mutually inductive types with **locally nameless** binding via de Bruijn
indices:

```
name  ::=  Quote(P)          ── @P: quotation of a process
         | NVar(n)           ── bound variable at de Bruijn index n

proc  ::=  PNil              ── 0: the stopped process
         | PInput(x, P)      ── for(y ← x) P  (y is NVar 0 in P)
         | POutput(x, Q)     ── x!(Q)
         | PPar(P, Q)        ── P | Q
         | PDeref(x)         ── *x: dequotation
```

The `PInput` constructor binds one name variable: inside the body *P*,
the received name is `NVar 0`. Any pre-existing variable `NVar k` in the
outer scope is shifted to `NVar (k+1)` via the **lifting** operation.

### 3.2 Substitution

Substitution replaces a de Bruijn variable with a name, adjusting
indices under binders:

    SUBSTITUTE(P, n, N):
        ── Replace every NVar(n) in P with name N.
        MATCH P WITH
        ∣ PNil           → PNil
        ∣ PInput(x, B)   → PInput(SUBST_NAME(x, n, N),
                                   SUBSTITUTE(B, n+1, N))
                             ── n+1 because PInput introduces a binder
        ∣ POutput(x, Q)  → POutput(SUBST_NAME(x, n, N),
                                    SUBSTITUTE(Q, n, N))
        ∣ PPar(P₁, P₂)   → PPar(SUBSTITUTE(P₁, n, N),
                                 SUBSTITUTE(P₂, n, N))
        ∣ PDeref(x)      → PDeref(SUBST_NAME(x, n, N))

The load-bearing property of the mechanization is:

> **Lemma** (`subst_lift_zero`).
>
>     ∀P, N. SUBSTITUTE(LIFT(P, 1, 0), 0, N) = P
>
> *Lifting by 1 at cutoff 0 and then substituting at index 0 are inverse
> operations.*

**Why this matters.** When a fuel gate fires via COMM, the body of the
input (which was lifted to cross the gate's binder) has its index-0
reference replaced by the received payload. The `subst_lift_zero` lemma
guarantees the original process *P* is recovered exactly. Every fuel-gate
firing proof in the formalization bottoms out at this lemma.

### 3.3 Structural Equivalence

Structural equivalence (`theories/RhoSyntax.v:719`) is the smallest
congruence containing the three commutative-monoid axioms and closing
under all process constructors. Two invariants are critical:

> **Theorem** (`head_count_se`).
>
>     P ≡ Q  ⟹  head_count(P) = head_count(Q)

> **Theorem** (`count_derefs_se`).
>
>     P ≡ Q  ⟹  count_derefs(P) = count_derefs(Q)

These allow deriving contradictions when candidate reduction partners
have incompatible head structures — the primary technique in the
per-step reverse simulation proofs.

### 3.4 Operational Semantics

The reduction relation (`theories/RhoReduction.v:68–93`) is defined by
four rules:

**COMM** — The fundamental communication step:

        for(y ← x) P  ∣  x!(Q)   ⇝   P{@Q/y}

An input and output on the **same** channel fire together. The input
receives @Q (the quoted code of Q), which is substituted for the bound
variable *y* in *P*.

**PAR** — Contextual closure:

               P ⇝ P'
           ──────────────
           P ∣ Q ⇝ P' ∣ Q

**STRUCT** — Closure under structural equivalence:

        P ≡ P'    P' ⇝ Q'    Q' ≡ Q
        ───────────────────────────
                   P ⇝ Q

**Reachability** (`theories/RhoReduction.v:106`) is the
reflexive-transitive closure:

        rr_refl:  P ⇝* P
        rr_step:  P ⇝ Q  ∧  Q ⇝* R  ⟹  P ⇝* R

### 3.5 Head Count and Stuck Processes

    HEAD_COUNT(P):
        MATCH P WITH
        ∣ PNil          → 0
        ∣ PInput(_, _)  → 1
        ∣ POutput(_, _) → 1
        ∣ PPar(P, Q)    → HEAD_COUNT(P) + HEAD_COUNT(Q)
        ∣ PDeref(_)     → 1

> **Theorem** (`rho_step_head_count_ge_two`).
>
>     P ⇝ P'  ⟹  head_count(P) ≥ 2

Every COMM requires at least one input head and one output head.
Processes with fewer than 2 heads are **stuck** — they cannot reduce.
Specific instances proven in the formalization include:

- `PNil_stuck`: 0 ⇝ P' is impossible
- `PInput_alone_stuck`: a lone for-comprehension cannot fire
- `POutput_alone_stuck`: a lone output cannot fire
- `PDeref_stuck`: a lone dequotation cannot fire

### 3.6 Observable Barbs — Conflated vs. Split

A **barb** is a top-level observable port: a process *P* barbs on a
channel *x* when *P* can, without further reduction, participate in a
COMM on *x* — either as the listener (an input barb) or as the speaker
(an output barb). Barbs are the basic atomic observations from which
behavioral equivalences (barbed bisimulation, weak barbed congruence)
are constructed; see [5, §2.4] for the classical treatment.

**Rocq encoding — original conflated form** (`theories/RhoReduction.v:206`).
The initial formalization treated input and output as a single predicate:

```coq
Inductive barb : proc → name → Prop :=
  | barb_input     : ∀ x P,   barb (PInput x P) x
  | barb_output    : ∀ x Q,   barb (POutput x Q) x
  | barb_par_l     : ∀ P Q x, barb P x → barb (PPar P Q) x
  | barb_par_r     : ∀ P Q x, barb P x → barb (PPar Q P) x
  | barb_replicate : ∀ P x,   barb P x → barb (PReplicate P) x.
```

A single `barb P x` cannot distinguish whether the witness is a
`PInput` or a `POutput` on *x*. For equivalences that must pair input-
observers only with inputs and output-observers only with outputs
(as required by the replication-encoding support theorem of Section 6.6),
this conflation is insufficient.

**Rocq encoding — split barbs** (`theories/RhoReduction.v:378`, added
for the replication-support work). The split form introduces two
separate inductive relations, one per direction:

```coq
Inductive input_barb : proc → name → Prop :=
  | input_barb_here      : ∀ x P,   input_barb (PInput x P) x
  | input_barb_par_l     : ∀ P Q x, input_barb P x → input_barb (PPar P Q) x
  | input_barb_par_r     : ∀ P Q x, input_barb P x → input_barb (PPar Q P) x
  | input_barb_replicate : ∀ P x,   input_barb P x → input_barb (PReplicate P) x.

Inductive output_barb : proc → name → Prop :=
  | output_barb_here      : ∀ x Q,   output_barb (POutput x Q) x
  | output_barb_par_l     : ∀ P Q x, output_barb P x → output_barb (PPar P Q) x
  | output_barb_par_r     : ∀ P Q x, output_barb P x → output_barb (PPar Q P) x
  | output_barb_replicate : ∀ P x,   output_barb P x → output_barb (PReplicate P) x.
```

Each has four constructors — the same three structural constructors as
the conflated `barb` plus one leaf on its side only. The original
`barb` predicate is kept as-is for backward compatibility; the two
forms are related by a decomposition lemma:

> **Lemma** (`barb_iff_input_or_output`, `theories/RhoReduction.v:391`).
>
>     barb P x  ⟺  input_barb P x  ∨  output_barb P x

**Correspondence table.** The three vocabularies line up as:

| Level           | Receive                         | Send                             |
|-----------------|---------------------------------|----------------------------------|
| Surface Rholang | `for(y ← x){ … }`               | `x!(Q)`                          |
| Paper notation  | `P ↓ᵢ x`                        | `P ↓ₒ x`                         |
| Rocq AST node   | `PInput x B` (`RhoSyntax.v:62`) | `POutput x Q` (`RhoSyntax.v:64`) |
| Rocq observable | `input_barb P x` (§3.6 above)   | `output_barb P x` (§3.6 above)   |

**Worked example.** Consider the Rholang process

        for(m ← ch_in){ out!(m) }  ∣  done!(42)

In terms of barbs:

- **Input barbs.** `input_barb` of this process on `ch_in` holds (via
  `input_barb_par_l` applied to `input_barb_here`). On `done` or
  `out`, the input-barb relation does *not* hold at the top level.
- **Output barbs.** `output_barb` on `done` holds (via
  `output_barb_par_r` applied to `output_barb_here`). On `ch_in` or
  `out`, it does not hold — the `out!(m)` is nested under the
  `PInput`-binder and is therefore not a top-level head.
- **Conflated.** `barb` holds on both `ch_in` (via the `PInput`) and
  `done` (via the `POutput`). The split form refines this by saying
  *which* direction each witness corresponds to.

**Structural equivalence transport.** Both split barbs are closed
under structural equivalence modulo name equivalence:

> **Lemma** (`input_barb_se_both`, `theories/Replication.v` Section 14.B).
>
>     P ≡ Q  ⟹  (input_barb P y  ⟹  ∃y'. y ≡ₙ y' ∧ input_barb Q y').
>
> *Symmetrically for output_barb.*

These transport lemmas are required by the weak-barb definitions
(Section 6.6), which close under both reachability and channel name
equivalence.

### 3.7 Representation Choice: §3.8 Sugar and the `system`/`proc` Layering

The Rocq syntax layers a pure-process `proc` (`RhoSyntax.v`:
`PInput`/`POutput`/`PPar`/`PDeref`) beneath a `system` sort
(`CostAccountedSyntax.v`: `SSigned`/`SToken`/`SPar`) that carries the
signing and token-stack metadata of §3.1. This is the "extension of pure
rho" modelling choice rather than the spec's native four-sort grammar in
which signed terms pervade the syntax. Under this layering, the spec's
§3.8 syntactic-sugar defining equations — uniform signing `{·}_s` and
the linear-transfer lollipop `⊸` — and the §3.2/§3.5 source-level
identities are discharged at the **source/translation level** (Option A,
proof-gated): each sugar form is given meaning by its Appendix-A image in
the pure calculus, and the desugared right-hand side is proven
structurally equivalent (`≡` on `proc`) to the sugar left-hand side
(`uniform_sugar_translation_equiv`, `lollipop_sugar_translation_equiv` in
`SyntacticSugar.v`; `sse_par_unit`, `token_decomp`, `sig_free_names` in
`SystemStructEquiv.v`). The lollipop desugars to a pair of nested
plain-signature fuel-gate layers, so it coexists with the compound-signature
authorization algebra without introducing a new signature constructor.
The native four-sort grammar — under which the §3.8 sugars become native
signed-term equalities — is available as a subsequent representation
migration that this development records but does not require. The
representation choice and both options are documented in detail in
**DR-17** (`cost-accounting-decision-records.md` §3.8 representation
choice).

---

## 4. The Cost-Accounted Extension

### 4.1 Extended Syntax (paper Section 3.1)

**Signatures** (`theories/CostAccountedSyntax.v:76`) — digital identities
under which processes are signed:

        s  ::=  ()               ── unit signature
              | hash(σ)          ── atomic signature from byte string σ
              | s₁ & s₂          ── compound (conjunction) of two signatures

**Tokens** (`theories/CostAccountedSyntax.v:96`) — fuel balances:

        T  ::=  ()               ── empty (no fuel remaining)
              | s:T              ── one unit of fuel on signature s,
                                    with remaining balance T

A token `s₁:(s₂:(s₃:()))` represents three fuel units, consumed
outermost-first. The **token size** counts the nesting depth: `‖()‖ = 0`
and `‖s:T‖ = 1 + ‖T‖`.

*Normalization vs. paper.* The paper's grammar [4, Def. 3.1] writes
`T ::= () | σ | σ:T`, permitting a bare-signature token without an
explicit continuation. The Rocq grammar uses only the two-clause
form above; a bare-`σ` token is interpreted as `σ:()` and folded into
the recursive case. The two presentations are denotationally
equivalent under `T⟦·⟧`: `T⟦σ⟧` and `T⟦σ:()⟧` both reduce to
`N⟦σ⟧!(0)`. The normalization simplifies the recursion principle
without affecting any rule or theorem.

**Systems** (`theories/CostAccountedSyntax.v:118`) — processes with
accounting metadata:

        S  ::=  P^s              ── process P signed under signature s
              | T                ── free token (fuel) in the system
              | S₁ ∥ S₂          ── parallel composition of systems

The **system token count** `‖S‖` is the sum of all token sizes in *S*:

    ‖P^s‖     = 0            ── signatures carry no fuel
    ‖T‖       = token_size(T)
    ‖S₁ ∥ S₂‖ = ‖S₁‖ + ‖S₂‖

### 4.2 Cost-Accounted Rewrite Rules (paper Section 3.6)

The rule numbers below follow the May-2026 spec §3.6 numbering; the April
draft labeled the two split-process rules (Rules 4/5) in the opposite
order — the rule set is identical. All five rules are variations on one
theme: a COMM is gated by consumption of a token whose signature matches
the communicating processes [4, §3.6]. They differ in whether the redex
is signed as a whole or split across signatures, and whether the token is
combined or split:

| Rule  | Redex shape                      | Token shape             | Fuel consumed |
|-------|----------------------------------|-------------------------|---------------|
| **1** | Whole redex, single sig s        | s:T                     | 1             |
| **2** | Whole redex, compound s₁ & s₂    | s₁:T₁ and s₂:T₂ (split) | 2             |
| **3** | Whole redex, compound s₁ & s₂    | (s₁ & s₂):T (combined)  | 1             |
| **5** | Split processes (P^{s₁}, Q^{s₂}) | (s₁ & s₂):T (combined)  | 1             |
| **4** | Split processes (P^{s₁}, Q^{s₂}) | s₁:T₁ and s₂:T₂ (split) | 2             |

The formal definitions (`theories/CostAccountedReduction.v:83`):

**Rule 1** *(single signature, whole redex)*:

    (for(y ← x) P ∣ x!(Q))^s ∣ s:T   ⤳   (P{@Q/y})^s ∣ T

**Rule 2** *(compound signature, whole redex, split tokens)*:

    (for(y ← x) P ∣ x!(Q))^{s₁ & s₂} ∣ s₁:T₁ ∣ s₂:T₂
        ⤳   (P{@Q/y})^{s₁ & s₂} ∣ T₁ ∣ T₂

**Rule 3** *(compound signature, whole redex, combined token)*:

    (for(y ← x) P ∣ x!(Q))^{s₁ & s₂} ∣ (s₁ & s₂):T
        ⤳   (P{@Q/y})^{s₁ & s₂} ∣ T

**Rule 5** *(split processes, combined token)*:

    (for(y ← x) P)^{s₁} ∣ (x!(Q))^{s₂} ∣ (s₁ & s₂):T
        ⤳   (P{@Q/y})^{s₁ & s₂} ∣ T

**Rule 4** *(split processes, split tokens)*:

    (for(y ← x) P)^{s₁} ∣ (x!(Q))^{s₂} ∣ s₁:T₁ ∣ s₂:T₂
        ⤳   (P{@Q/y})^{s₁ & s₂} ∣ T₁ ∣ T₂

Plus contextual closure under system parallel composition:

          S₁ ⤳ S₁'                  S₂ ⤳ S₂'
    ────────────────────       ────────────────────
    S₁ ∥ S₂  ⤳  S₁' ∥ S₂       S₁ ∥ S₂  ⤳  S₁ ∥ S₂'

#### 4.2.1 λ instance — R1 only (rigid contact, degenerate environment)

The five-rule family above is what the generic cost transform emits for rho's
associative-commutative contact `∣`. For a calculus whose contact K is **rigid**
(the interaction head sits in no equation and is not associative-commutative)
and whose environment-introduction is **degenerate**, the transform emits only
**Rule 1**: the compound-signature rules (2/3) and the split-process rules (4/5)
have no instance, because a rigid host has no associative-commutative operator
to conjoin signatures and no independent environment-introduction (output) sort
to sign separately. The untyped λ-calculus is the canonical such instance — its
contact is application / β-reduction.

This instance is mechanized standalone and axiom-free in
`theories/CAUntypedLambda.v` (host syntax `lterm`; fuel wrapper `lsys` reusing
`sig`/`token`; the single contact rule `lca_beta_r1`,
`{(App (Abs M) N)}_s ∣ s:T ⤳ {M[N/0]}_s ∣ T`, the exact analogue of `ca_rule1`):

| Calculus  | Contact K     | Rules emitted | Rocq witness |
|-----------|---------------|---------------|--------------|
| rho / π   | `∣` (AC)      | 1–5 (all)     | `CAReduction.ca_step` |
| untyped λ | `App` (rigid) | 1 only        | `CAUntypedLambda.lca_only_beta_r1` |

Key results (each `Closed under the global context`):

- **R1-only** — `lca_only_beta_r1`: every step is the β-R1 contact (or a
  parallel-context lift of one); `lca_contact_requires_token` /
  `lca_stack_inert`: a lone wrapper is stuck and a lone stack is inert;
  `lca_funded_nonredex_stuck`: even when funded, a non-redex does not fire (the
  rigid contact reduces only the β-redex shape).
- **Funded modulus** — `lca_step_decreases` (every step strictly drops the fuel
  measure) and `lca_funded_run_bounded` (a run is no longer than the initial
  token-stack height).
- **Funded strong normalization** — `lca_SN_funded`: every funded configuration
  is `Acc`-strongly-normalizing. Here SN is **unconditional** (a λ wrapper
  carries no fuel-bearing subterm, so the measure can never rise), in contrast
  to rho where SN holds on the linearly-funded fragment. The seam is exhibited
  by Ω = (λx.x x)(λx.x x): `omega_pure_diverges` shows pure-λ Ω β-reduces to
  itself, yet `lca_omega_funded_one_step` shows that, funded with one gate, the
  configuration takes exactly one metered step and then halts.
- **Erasure** — `lca_beta_r1_erasure`: the metered β-R1 step projects to a pure
  untyped-λ β-contraction (the gate is administrative; Cost decorates pure λ
  faithfully).
- **Abstract layer** — `CAUntypedLambdaCI.Lambda_ciGSLT_nonvacuous`: the metered
  λ calculus is a second object `Lambda_ciGSLT` of the ciGSLT category `CICat`
  under the cost endofunctor `CostCI`, beside `Rho_ciGSLT`. Cost's genericity is
  thus witnessed by two concrete contacts — AC (rho ⇒ five rules) and rigid
  (λ ⇒ R1 only). See DR-25.

### 4.3 Token Conservation

> **Theorem** (`token_monotone_step`,
> `theories/TokenConservation.v:56`).
>
>     S ⤳ S'  ⟹  ‖S'‖ ≤ ‖S‖

> **Theorem** (`token_monotone_reachable`,
> `theories/TokenConservation.v:98`).
>
>     S ⤳* S'  ⟹  ‖S'‖ ≤ ‖S‖

**Proof method.** By induction on the `ca_step` derivation. Each COMM
rule unfolds `‖·‖` on both sides into a closed arithmetic identity that
the `lia` tactic (linear integer arithmetic) discharges immediately. The
PAR cases are additive: the inductive hypothesis provides the per-side
inequality, and `‖S₁ ∥ S₂‖ = ‖S₁‖ + ‖S₂‖` turns it into a
sum-respecting bound. The multi-step theorem follows by induction on the
reflexive-transitive closure.

Per-rule exact decreases:

| Rule | `‖LHS‖ − ‖RHS‖` |
|------|-----------------|
| 1    | 1               |
| 2    | 2               |
| 3    | 1               |
| 4    | 1               |
| 5    | 2               |

### 4.4 Funding, Supply, and the Acceptance Gate

Token conservation (§4.3) governs *reduction*; **admission** governs which deploys a
validator runs at all. The papers assume the existing F1R3node custody and tuplespace
architecture. Their `Σ⟦s⟧` is therefore refined as the authority available to `s`:
reservable canonical SystemVault custody `V_s` plus authenticated prepaid located-stack
cells `L_s`. At block assembly the acceptance gate re-sorts all signed body deployments
into canonical order, validates a finite demand certificate bound to the protocol
version, canonical program hash, parent pre-state root, and reservation identifier,
then physically reserves the selected vault amount and pops the selected pre-state
stack cells. Native analysis rejects `Unprovable`; the generic GSLT evidence seam can
accept a future checked MeTTaIL certificate. `min_phlo_price` is ingress economics, not
proof evidence.

**§D2.9 — the funding key.** A deploy's vault cost is debited from its verified
signer's own SystemVault: `funding_sig = Sig::Ground(pk)` for a single signer and the
`And`-fold over non-placeholder cosigners for multi-signature authority. The per-deploy
wire-signature digest survives only as the stable `deploy_id`.
`WalletNaming.system_vault_name_injective` proves distinct signer addresses select
distinct canonical vaults. `MintingInjection` proves user cost-accounting steps cannot
mint; only the system-authorized protocol-mint transition may increase native custody.
Located funding is complementary rather than a second wallet: its unforgeable cell is
consumed from the authenticated RSpace pre-state and replay verifies the same pop.

**Cross-group cumulative demand (TM-CA-165).** Two distinct cosigner sets sharing a
component purse — `{A,s}` and `{B,s}` both drawing `Σ⟦Ground(s)⟧` — are admitted
against a live cross-group residual ledger drawn down in canonical `SigKey` order, so
their combined draw on the shared purse stays `≤ Σ⟦Ground(s)⟧` (linearity: no
contraction). `LinearLogicResources.cross_group_draw_le_supply` /
`cross_group_admission_sound` discharge the bound axiom-free; TLA+
`Inv_CrossGroupAdmissionBounded` and a 12,605-trace Sage sweep corroborate it.

**No-weakening (§D2.9-R2 / TM-CA-166).** A single component may not discharge its
demand by consuming a compound token `s₁∘s₂` — that would discard the `s₂` authority
(*weakening*, forbidden by the model and the paper). `CAJoinConservation.join_no_weakening`
proves `s₁∘s₂` carries strictly more atoms than `s₁`; the gate's effective supply
credits a single component only with its own pool, never the compound.

Replay reconstructs the identical certificate context and residual ledger and raises
`ReplayAdmissionMismatch` for malformed, context-mismatched, or over-admitted block
bodies. It verifies the realized authority witness satisfies `κ ≤ Δ^max` before the
cost-plus-fee debit, which is byte-identical on proposal and replay. Client,
validator-heartbeat, and validator-dummy deployments follow the same rule; absence is
zero supply and never an execution bypass. These funding-side additions are recorded in
[DR-28](cost-accounting-decision-records.md); their trust-base framing is §12(iv), and
the implementation contract is
[`cost-accounting-impl/wd-d2-acceptance-gate.md`](cost-accounting-impl/wd-d2-acceptance-gate.md)
and [`cost-accounting-impl/d2-9-funding-flow.md`](cost-accounting-impl/d2-9-funding-flow.md).

#### 4.4.1 Bounded custody arithmetic — conserved or deterministically rejected

Rust represents cost reservations, realized charges, fee allocations, and genesis
funding inputs as `U256` values in dev's token range $`[0, 2^{256}-1]`$. Before
DR-138 item 22 (the ruling of 2026-11-23) they were non-negative `i64` values
(§4.4.2). Canonical persistent balances reside in
SystemVault rather than a second signature-channel ledger. Every Rust fold that
constructs a vault reservation or settlement uses checked arithmetic before it
creates the authenticated system deploy. Genesis coalescing does the same. Invalid,
negative, underfunded, or overflowing inputs return deterministic errors; they never
wrap or panic.

The Rholang contract then validates the complete reservation and settlement shapes
before moving any purse. Failed multi-payer reservation rolls every preceding draw
back. Settlement accepts only a one-to-one address match whose burn plus fee does not
exceed the reserved purse. Play and replay derive identical inputs from the
certificate and retained causal witness, so malformed arithmetic cannot become a
node-local outcome.

`BoundedLedger.v` re-models the ledger quantity in `ℤ`, bounded to the non-negative
range $`[0, M]`$, where the section variable $`M`$ (`ledger_max`) is the bound of the
amount type. So **both** branches the runtime guards are representable and
proven, where the `nat` conservation of §4.3 and `MintingInjection` domain-*excludes*
them (`nat` cannot overflow). Before DR-138 item 22, $`M`$ was the `i64` maximum and the
theorem names carried `i64` (`checked_add_i64_*`). `U256Settlement.v` sets $`M`$ to
dev's token maximum $`2^{256}-1`$ (§4.4.2):

- `checked_add_bounded_conserved_or_rejected` and the fold headline
  `vault_credit_conserved_or_rejected` — a credit or fold of credits **either**
  preserves the exact mathematical addition
  (`checked_add_bounded_never_wraps`: the result is `old + amount`, never a modular wrap)
  **or** is deterministically rejected on overflow.
- `checked_sub_nonneg_conserved_or_rejected` and
  `bounded_settlement_conserved_or_rejected` — a debit **either** conserves
  (`post + Δ = pre`, non-negative) **or** is rejected, *discharging* the `Δ ≤ pre`
  premise that the `nat` `settlement_conserves` merely assumes.
- `checked_add_bounded_matches_nat` — the `nat` model is **exactly** the in-range
  restriction of the bounded model, so no existing conservation guarantee is
  weakened; the bounded layer strictly *adds* the adversarial branch.
- `bounded_fee_transfer_conserved_or_rejected` — an in-range payer-to-proposer
  transfer preserves the combined holding exactly; underfunding or recipient
  overflow is rejected without a partial mutation.

Rust tests exercise coalescing, non-positive allocations, malformed settlement
shapes, arithmetic overflow, rollback, exact-bound settlement, and replay. These
obligations are recorded in [DR-29](cost-accounting-decision-records.md) and
[DR-36](cost-accounting-decision-records.md).

#### 4.4.2 dev's uint256 token range — DR-138 item 22

On 2026-11-23 the user ruled that the cost settlement uses dev's token range:
"widen the settlement to align with `dev`! This is not a cost-accounting
decision, we must align with `dev`!" In dev's rule
([u256-token-amounts.md](../../designs/u256-token-amounts.md)), every token amount lies
in $`[0, T]`$ with $`T = 2^{256}-1`$, and a deploy is rejected when its price or its
maximum charge exceeds $`T`$. Phlo units (limits and weights) stay 64-bit.
`U256Settlement.v` states the settlement before the widening as counterexamples, and
then the widened settlement. Its definitions, all in `ℤ`:

| Name | Meaning |
|---|---|
| `token_max` | $`T = 2^{256}-1`$ |
| `token_amount_valid a`, `in_token a` | $`0 \le a \le T`$ (a boolean test and a proposition) |
| `supply_read b a` | the supply read with the bound $`b`$: `Some a` when $`0 \le a \le b`$, else `None` |
| `dev_validate_amounts ℓ p` | dev's amount check: $`p`$ and $`\ell \cdot p`$ are token amounts |
| `fixed_fee` | the fixed fee of an offered deploy, $`1`$ atomic REV |
| `offered_decode ℓ p c` | the offered decode: $`0 \le \ell`$, $`p`$ and $`c`$ are token amounts, $`p \le c`$, and $`\ell \cdot c + 1 \le T`$ |
| `checked_add_token`, `checked_sub_token`, `mul_u64_token`, `monus_token`, `sum_at_least_from` | the operations of the shared `U256` type: the checked sum, the checked difference, the checked product with a 64-bit factor, the difference that stops at zero, and the test whether a sum reaches a target |

Here $`\ell`$ is the phlo limit, $`p`$ the phlo price, and $`c`$ the signed price
ceiling.

**The counterexamples (model first).** Each counterexample has a Rust test in
`casper/tests/util/rholang/uint256_settlement_test.rs`. Each test failed before the
widening for exactly the reason that the theorem gives.

| Counterexample | Theorems | Rust test | Failure before the widening |
|---|---|---|---|
| CE-1: the supply read refuses a SystemVault balance of $`2^{63}`$, which dev holds | `ce1_current_read_refuses_a_dev_balance`, `ce1_nat_capture_refuses_at_i64_bound` | `the_supply_read_accepts_a_vault_balance_of_2_pow_63` **Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1, review F5).** The test read the balance through the supply reader of offered admission (`supply_reader.rs`), which the merge deletes. The protocol-6 wallets keep amounts of $`2^{63}`$ and above as U256 (`close_channel_bytes_are_paid_after_a_deposit_then_spend`). Restore: lines 47-75 of `git show 14b867d52:casper/tests/util/rholang/uint256_settlement_test.rs`. | "SystemVault balance exceeds the cost settlement range" |
| CE-2: the admission at the machine maximum `i64::MAX` refuses each limit and price whose charge ceiling exceeds it, and dev's amount check accepts them | `ce2_admission_refuses_every_dev_offer_above_machine_max`, `ce2_admission_refuses_a_dev_offer`, `ce2_at_the_current_machine_max`, `ce2_at_the_dry_run_of_the_test` | `a_dry_run_admits_a_charge_ceiling_above_i64_max` | "signed charge ceiling exceeds the machine maximum" |
| CE-3: the genesis read refuses the minimum phlo price $`2^{65}`$ of dev's test configuration | `ce3_current_genesis_minimum_refuses_a_dev_minimum` | `the_genesis_policy_reads_a_minimum_price_of_2_pow_65` | "genesis phlo minimum must be an offered phlo price" |

**The reads.** At the bound $`T`$, the supply read accepts every token amount
(`widened_read_accepts_every_dev_balance`) and refuses exactly the amounts outside
the range (`widened_read_refuses_exactly_out_of_range`). The snapshot capture with a
balance bound (`NativeFundingSnapshot.checked_native_capture`) refines the capture
(`checked_native_capture_refines_capture`), keeps every captured balance within the
bound (`checked_native_capture_wallets_within_bound`), and fails exactly when a cohort
member holds more than the bound (`checked_native_capture_refuses_exactly`). At
$`T`$ it fails exactly when a member holds more than $`T`$
(`widened_capture_refuses_exactly_out_of_range`). The proof stays symbolic, so no
unary numeral of $`T`$ is built. The genesis read accepts every token amount as the
minimum price (`widened_genesis_minimum_accepts_every_token_amount`). The instances
`ce1_widened_read_accepts_the_dev_balance`, `ce2_widened_machine_max_admits_the_dry_run_charge`
and `ce3_widened_read_accepts_the_dev_minimum` close the three counterexamples.

**The admission bound.** A decoded offer has a maximum charge within the range:
$`\ell \cdot p + 1 \le T`$ (`offered_decode_max_charge`). Every decoded offer passes
dev's amount check (`offered_admission_within_dev`), so the validation of an offered
deploy needs no second amount check. The difference from dev is exact
(`offered_gap_exact`): for $`0 \le \ell`$ and $`0 \le p \le c \le T`$,

```math
\bigl(\text{dev accepts} \wedge \text{the decode refuses}\bigr)
\iff
\bigl(\ell \cdot p \le T \wedge T < \ell \cdot c + 1\bigr).
```

The signed ceiling $`c`$ and the separate fixed fee are cost-accounting constructs, so
the decode refuses only the offers whose ceiling charge with the fee leaves the
range. The decode bound is the execution bound: the charge ceiling
$`\ell \cdot c + 1`$ of the signed controls is at most $`T`$ exactly when the decode
bound holds (`decode_bound_is_execution_bound`). The admission of the signed controls
implies that the maximum charge of the offer fits the machine maximum
(`SignedPhloControls.offered_charge_fits_machine_max`).

**No narrowing.** Each checked operation fails exactly outside the range and returns
the exact result inside it: `checked_add_token_none_iff_out_of_range`,
`checked_add_token_some_exact`, `checked_sub_token_none_iff_negative`,
`mul_u64_token_none_iff_out_of_range` and `mul_u64_token_some_exact`. A comparison of
a checked sum with a token amount equals the comparison of the exact sum, because an
overflowing sum exceeds every token amount (`checked_sum_comparison_matches_bigint`).
The early-exit test equals the comparison of the exact sum: for token amounts,
$`\texttt{sum\_at\_least\_from}\ a\ vs\ t = (t \le a + \textstyle\sum vs)`$
(`sum_at_least_exact`). The code therefore never converts an amount to a narrower
type to compare or sum it.

**Settlement.** The checked sum of the balances of distinct custodies never fails
(`checked_sum_distinct_custodies_never_fails`). Its premise, that the balances sum to
at most $`T`$, is the supply invariant: genesis allocates at most the supply, which is
a token amount, and no path mints (§4.4). The proposer credit of a fee that a payer
covers never overflows (`fee_credit_never_overflows`). A settlement of a reservation
into burn, fee and refund conserves the reservation, and the refund is a token amount
(`token_settlement_conserves`).

**Owner shares, unit amounts and the subtraction that stops at zero.** The share of
an owner, its price times the usage, is refused exactly when it exceeds $`T`$
(`owner_share_none_iff_above_token_max`). An amount that a unit divides splits into a
token amount of units with no remainder (`unit_amount_division_exact`). The
subtraction that stops at zero, $`\max(0, a - b)`$, stays in the range, equals
$`a - b`$ when $`b \le a`$, and is $`0`$ otherwise (`monus_spec`). The code uses it
only where it subtracted with saturation before the widening.

**The funding family bound.** No machine type is wider than the token range, so the
source bill bound of the funding family cannot use a wider accumulator.
`FundingFamilyOptimization.family_source_bill_bound_without_wide_accumulator` proves
that the bound equals a computation with a checked sum at the maximum, and
`family_token_maximum_plus_fee_clips` shows the clip at $`T`$. They replace the
example that summed a `u64` maximum and the fee in a `u128`.

**The hold total of a node of the family searches.** The feasibility search and the
optimizer of the funding families are branch-and-bound searches over boxes. A box
bounds the hold of each source from below and from above. A node of the search is a
box with the relaxed solution of the box: each outcome is solved alone within the
upper bounds, and the hold of a source is the largest draw on it. A node with the
lower bounds $`b_1, \dots, b_n`$ and the holds $`h_1, \dots, h_n`$ of its relaxed
solution has the padded total $`P`$ and the hold total $`H`$:

```math
P = \sum_{i=1}^{n} \max(b_i, h_i), \qquad H = \sum_{i=1}^{n} h_i .
```

Let $`E \le T`$ be the exposure limit. The search accepts the node when
$`P \le E`$, and otherwise splits the box. The optimizer first compares the node with
its incumbent, and prunes the node when it is not better. Until 2026-11-24 the relaxed
solution came with the checked hold total, so a node with $`H > T`$ stopped the whole
search with an overflow. The holds $`h = (T, T)`$ with $`b = (0, 0)`$ and $`E = T`$
show the failure: the checked $`H`$ fails, and exact arithmetic gives $`P = 2T > E`$
and rejects the node (`ce_hold_total_first_fails_where_exact_arithmetic_rejects_the_node`).
On 2026-11-24 the user selected the alternative of the design, because `dev` does
not have this behavior. Now the search computes $`H`$ only after the padded check
accepts the node. Each $`h_i \le \max(b_i, h_i)`$, so $`H \le P`$
(`zsum_holds_le_padded`), and an accepted node has $`H \le P \le E \le T`$. So the
step after the ruling equals the exact decision and never fails
(`hold_total_after_check_matches_exact`, `hold_total_after_check_never_fails`). When
$`H \le T`$, the step before the ruling also equals the exact decision
(`hold_total_first_matches_exact_within_token_max`). So the ruling changes the
decision only for a node with $`H > T`$.

All results in this subsection are closed under the global context.

---

## 5. The Compositional Translation

The central insight of [4] is that cost accounting is a
**fuel-acquisition protocol**: before a signed process can communicate, it
must consume a token (fuel) from the channel associated with its
signature. This protocol is expressible entirely within the pure rho
calculus.

![Compositional translation fan — the Cost-Accounted Calculus (signatures, tokens, systems) at the top fans into three sort lanes: Signatures (s ↦ name), Tokens (T ↦ proc), and Systems (S ↦ proc). Each lane is fed through its translation function — N⟦·⟧, T⟦·⟧ (the paper's K⟦·⟧), and S⟦·⟧ (via P⟦·⟧) — along a blue dashed 'translates' arrow, and all three converge into the Pure Rho Calculus (proc and name only) at the bottom. The figure shows that cost accounting adds no new runtime primitive: every signature, token and system is compiled away into ordinary pure-rho processes and names.](diagrams/translation-fan.svg)

(*Source: [`diagrams/translation-fan.d2`](diagrams/translation-fan.d2) — render with `d2 --layout elk docs/casper/theory/diagrams/translation-fan.d2 docs/casper/theory/diagrams/translation-fan.svg` (or `./render.sh translation-fan.d2`).*)

### 5.1 Signature Translation `N⟦·⟧`

(`theories/Translation.v:122`)

Signatures become **channel names** (quoted processes):

        N⟦()⟧           =  @0
        N⟦hash(σ)⟧      =  @H_σ
        N⟦s₁ & s₂⟧      =  @( *N⟦s₁⟧ ∣ *N⟦s₂⟧ )

where H_σ is a **canonical process** encoding byte string σ (the
`hash_process` parameter — see [Section 12](#12-assumptions-and-trust-base)).

**The compound case** exploits reflection. The name for `s₁ & s₂` is the
quotation of the parallel composition of the dequotations of the
component channels. This ensures injectivity: distinct compound
signatures produce structurally distinct channel names because their
dequoted components differ.

**Example.** For signatures `s₁ = ()` and `s₂ = hash(σ)`:

        N⟦() & hash(σ)⟧  =  @( *(@0) ∣ *(@H_σ) )

This is the quoted code of a process that dereferences both the unit
channel and the hash channel in parallel.

### 5.2 Token Translation `T⟦·⟧`

(`theories/Translation.v:143`)

Tokens become **messages** (output processes) on signature channels:

        T⟦()⟧      =  0
        T⟦s:T⟧     =  N⟦s⟧!(T⟦T⟧)

A token `s:T` becomes an output on channel N⟦s⟧ carrying the translation
of the remaining balance T. The empty token translates to the stopped
process.

**Worked example.** The token `s₁:(s₂:())` — two units of fuel — becomes:

        T⟦s₁:(s₂:())⟧  =  N⟦s₁⟧!( N⟦s₂⟧!(0) )

Two nested outputs: the outer on `N⟦s₁⟧` carrying the inner, the inner on
`N⟦s₂⟧` carrying nil. Each output will be consumed by one fuel-gate
firing.

### 5.3 Signed Process Translation `P⟦·⟧`

(`theories/Translation.v:191`)

The key idea: a signed process must **consume fuel** before it can act.
This is achieved by wrapping the process in an input prefix — a
**fuel gate** — that blocks until a matching token arrives.

**Atomic signatures** (s = `()` or `hash(σ)`):

        P⟦P^s⟧  =  for(t ← N⟦s⟧)( P↑¹ ∣ *t )

The process *P* is lifted by 1 de Bruijn level (`P↑¹`) to account for
the binder introduced by the fuel gate's `for`. The variable *t*
(de Bruijn index 0) receives the remaining-fuel payload; `*t` dequotes it,
releasing the continuation into parallel.

**Compound signatures** (s = s₁ & s₂):

        P⟦P^{s₁ & s₂}⟧  =  for(t₁ ← N⟦s₁⟧) for(t₂ ← N⟦s₂⟧)
                                ( P↑² ∣ *t₁ ∣ *t₂ )

The process acquires fuel from **both** component channels via nested
input prefixes. `P↑²` lifts by 2 to cross both binders. Variables *t₁*
(index 1) and *t₂* (index 0) receive the two payloads.

**Intuition.** The fuel gate is the *capability-security* mechanism: a
process literally cannot reduce until it holds a message on its signature
channel. No token, no communication — and the token is consumed in the
process.

### 5.4 System Translation `S⟦·⟧`

(`theories/Translation.v:220`)

The system translation is defined compositionally:

        S⟦P^s⟧        =  P⟦P^s⟧
        S⟦T⟧          =  T⟦T⟧
        S⟦S₁ ∥ S₂⟧    =  S⟦S₁⟧ ∣ S⟦S₂⟧

> **Theorem** (`S_tr_compositional`).
>
>     S⟦S₁ ∥ S₂⟧ = S⟦S₁⟧ ∣ S⟦S₂⟧

This holds by definition. It is the headline structural property of the
translation: system-level parallel composition maps directly to
process-level parallel composition.

### 5.5 Infrastructure Processes

(`theories/Translation.v:263`)

When the granularity of the token (combined vs. split) does not match the
granularity expected by the signed process, **mediator processes** bridge
the gap.

**Split** ([4, Appendix A], Split/Join infrastructure) — converts a
combined token into separate tokens:

        Split(s₁, s₂)  =  for(t ← N⟦s₁ & s₂⟧)( N⟦s₁⟧!(0) ∣ N⟦s₂⟧!(*t) )

Upon receiving a compound token, Split emits:
1. An empty signal (`0`) on channel `N⟦s₁⟧`.
2. The received payload (`*t`) on channel `N⟦s₂⟧`.

**Join** ([4, Appendix A], Split/Join infrastructure) — the inverse:

        Join(s₁, s₂)  =  for(t₁ ← N⟦s₁⟧) for(t₂ ← N⟦s₂⟧)
                             ( N⟦s₁ & s₂⟧!( *t₁ ∣ *t₂ ) )

Join collects one token from each atomic channel and emits a combined
token on the compound channel.

**Walkthrough: Split firing.** Consider a system with a combined token
`(s₁ & s₂):T` and a Split mediator:

    ── Initial state:
    Split(s₁, s₂)  ∣  N⟦s₁ & s₂⟧!(T⟦T⟧)

    ── COMM fires on channel N⟦s₁ & s₂⟧. The Split receives
    ── the payload T⟦T⟧. Variable t binds to @(T⟦T⟧).

    ── After substitution:
    N⟦s₁⟧!(0)  ∣  N⟦s₂⟧!( *(@(T⟦T⟧)) )

    ── The dequotation *(@(T⟦T⟧)) reduces (semantically) to T⟦T⟧.
    ── Result: two atomic tokens, one per component channel.
    N⟦s₁⟧!(0)  ∣  N⟦s₂⟧!(T⟦T⟧)

This is formalized as `Split_fires_closed` in `theories/Translation.v`.

The translation's compositionality (`S⟦S₁ ∥ S₂⟧ = S⟦S₁⟧ ∣ S⟦S₂⟧`) and
the operational behaviour of the mediator processes (`Split_fires_closed`
and its compound counterpart) are the two structural ingredients used
throughout Section 6's headline theorems. Section 6 states those
theorems informally, Section 7 records the three-layer proof
architecture, Section 8 dives into the key techniques, and Section 9
gives the end-to-end mathematical proofs.

---

## 6. Headline Theorems

### 6.1 Contextual Forward Reachability

> **Theorem** (`translation_faithful`,
> `theories/TranslationFaithfulness.v:2308`).
>
>     ∀S, S'. S ⤳ S'  ⟹  ∃Ctx, W.
>         closed_proc(Ctx) ∧ S⟦S⟧ ∣ Ctx  ⇝*  W

*For every cost-accounted step, the translation of the source — possibly
extended with a closed context of Split mediators — reaches some pure-rho
witness state.*

**Precision boundary.** The generic theorem intentionally leaves the
witness existential. It does not by itself prove `W = S⟦S'⟧` or `W ≡
S⟦S'⟧`, and it does not prove that every pure-rho reduction from a
translated image reflects back to a `ca_step`. Per-rule simulation
lemmas expose stronger witness shapes where required; full translated-
image reflection is a separate proof obligation, not claimed here.

**Proof strategy.** By induction on the `ca_step` derivation, dispatching
each of the five COMM rules to a per-rule simulation lemma:

| Rule | Simulation lemma           | Ctx                                     |
|------|----------------------------|-----------------------------------------|
| 1    | `rule1_simulation_generic` | `0` or `Split` (depending on sig shape) |
| 2    | `rule2_simulation`         | `0` (tokens already split)              |
| 3    | `rule3_simulation`         | `Split(s₁, s₂)`                         |
| 4    | `rule4_simulation_generic` | `0` or `Split` (depending on sig shape) |
| 5    | `rule5_simulation_generic` | `0` or `Split` (depending on sig shape) |

The Rule column above follows the Rocq constructor numbering
(`rule4_simulation_generic` proves the combined-token case;
`rule5_simulation_generic` proves the split-tokens case). The May-2026
spec §3.6 labels these in the opposite order (its Rule 5 is the
combined-token case, its Rule 4 the split-tokens case); the Rocq lemma
names are retained unchanged, and the rule set is identical.

The PAR contextual closure cases lift the per-rule reachability via
`rho_reachable_par_l` and `rho_reachable_par_r`.

**Per-rule pattern** (literate pseudocode):

    FORWARD_SIM(rule, sig_shape):
        ── Step 1: Unfold S⟦LHS⟧ using definitional equations
        ── of S_tr, P_tr, T_tr, N_tr.

        ── Step 2: If compound signature, rearrange via ≡ so that
        ── the Split mediator and combined token are adjacent.

        ── Step 3: Fire the fuel gate(s) via COMM.
        ──   Atomic: one COMM on N⟦s⟧.
        ──   Compound: Split fires first (1 COMM),
        ──     then outer gate (1 COMM), then inner gate (1 COMM).

        ── Step 4: Fire the inner COMM (the original communication
        ── P{@Q/y}).

        ── Step 5: Reassemble the result into the witness W.
        ── Per-rule lemmas record when W has a target-specific shape.

### 6.2 Strong Bisimulation

> **Theorem** (`translation_strong_bisimilar_generic`,
> `theories/Bisimulation.v:1246`).
>
>     ∀s, P. ∃Ctx, W.
>         closed_proc(Ctx)
>       ∧ S⟦P^s ∥ s:()⟧ ∣ Ctx  ⇝*  W
>       ∧ W ~~ P

*The translated system (a signed process with one unit of fuel) reaches a
state that is **strongly bisimilar** to the original process P.*

**Intuition.** The fuel gate is operationally transparent: after it fires
(consuming one fuel unit), the resulting process `P ∣ *(@0)` has the same
observable behavior as `P` alone. The stuck residue `*(@0)` has no barbs
and cannot participate in any COMM — it is inert ballast.

| Signature | Ctx             | Final state W                 | Residues         |
|-----------|-----------------|-------------------------------|------------------|
| `()`      | `0`             | `P ∣ *(@0)`                   | 1 stuck residue  |
| `hash(σ)` | `0`             | `P ∣ *(@0)`                   | 1 stuck residue  |
| `s₁ & s₂` | `Split(s₁, s₂)` | `P ∣ ( *(@0) ∣ *(@(*(@0))) )` | 2 stuck residues |

### 6.3 Per-Step Reverse Simulation

> **Theorem** (`gate_per_step_reverse_generic`,
> `theories/TranslationFaithfulness.v:3888`).
>
>     ∀s, P, Q.
>       gated_system(P, s) ⇝ Q  ⟹
>       ∃W. Q ⇝* W  ∧  W ≡ gate_final(P, s)

*Any single rho-step from the gated system reaches the canonical final
state (up to structural equivalence).*

Definitions:

        gated_system(P, s) =
          ∣ S⟦P^s ∥ s:()⟧                          if s is atomic
          ∣ S⟦P^s ∥ s:()⟧ ∣ Split(s₁, s₂)          if s = s₁ & s₂

        gate_final(P, s) =
          ∣ P ∣ *(@0)                              if s is atomic
          ∣ P ∣ ( *(@0) ∣ *(@(*(@0))) )            if s = s₁ & s₂

For atomic cases, `W = Q` and `Q ≡ gate_final` directly (zero additional
steps — the gate fires in exactly one COMM). For compound cases, two
additional rho-steps are needed (the outer and inner nested gates fire
after the Split has decomposed the token).

### 6.3.1 Phase-Based Gate Reflection

> **Theorem** (`backward_reflection_phased_gate`,
> `theories/TranslationFaithfulness.v:4022`).
>
>     translated_gate_phase(P, s, GateReady, R) ∧ R ⇝ Q
>       ⟹ ∃W.
>            Q ⇝* W
>          ∧ translated_gate_phase(P, s, GateSpent, W)
>          ∧ consumed(GateSpent) = S(consumed(GateReady))

This is the mechanically checked backward-reflection core for translated
fuel gates. A direct one-step theorem back to `ca_step` would be false:
compound signatures can first perform an administrative Split step, and
all signature shapes can produce inert post-gate residue. The phase
relation records the correct invariant instead: any target step out of a
well-formed translated gate reaches the unique spent phase and accounts
for exactly one billable source-token event. The theorem is generic over
`SUnit`, `SHash`, and arbitrarily nested `SAnd` signatures because it
dispatches through `gate_per_step_reverse_generic`.

The source-level billing companion is `billed_step` plus
`ca_step_billed`: every `ca_step S S'` has a positive token delta `k`
such that `system_token_count S = k + system_token_count S'`. Together,
these facts tie target-side gate reflection to source-token accounting
without counting raw Split/Join routing COMMs as billable cost.

### 6.3.2 Recursive Whole-System Backward Reflection

> **Theorem** (`well_reflected_backward_reflection`,
> `theories/TranslationFaithfulness.v:4147`).
>
>     well_reflected(S, R) ∧ R ⇝ R'
>       ⟹ ∃S' W.
>            S ⤳ S'
>          ∧ R' ⇝* W
>          ∧ well_reflected(S', W)

This is the full backward-reflection theorem for the implementation
target selected by the migration plan. The relation `well_reflected` is
an alias for `recursively_metered_image`: terminal source systems map to
`PNil`; every enabled source step `S ⤳ S'` is represented by a
continuation-keyed `recursive_metered_gate(K)`; and the continuation `K`
is itself a recursively metered image of `S'`.

The supporting lemmas are:

| Lemma | Meaning |
|-------|---------|
| `recursive_metered_gate_fires` | The continuation-keyed gate has a rho step to `K ∣ PNil`. |
| `recursive_metered_gate_per_step_reverse` | Every rho step out of that gate lands in a state structurally equivalent to `K`. |
| `recursively_metered_parallel_left_enabled`, `recursively_metered_parallel_right_enabled` | Any enabled source step in either side of `SPar` can be selected independently, preserving source parallelism through `ca_par_l` and `ca_par_r`. |

The proof is intentionally relation-based rather than a giant executable
translation function. That keeps verification memory bounded: Rocq only
inverts the local continuation-keyed gate and uses structural closure to
carry the recursive invariant forward. This theorem closes the
previously missing arbitrary-rho-step reflection case for the implementation
target. The legacy compositional image `S_tr` remains useful for local
translation facts, gate-shape lemmas, and paper traceability, but it is
not the object used to state the business-critical whole-system
reflection property. `Print Assumptions well_reflected_backward_reflection`
reports `Closed under the global context`.

### 6.4 Token Conservation

> **Theorem** (`token_monotone_reachable`,
> `theories/TokenConservation.v:98`).
>
>     S ⤳* S'  ⟹  ‖S'‖ ≤ ‖S‖

See [Section 4.3](#43-token-conservation) for the full development.

### 6.5 Forward Weak-Barb Propagation (Replication Encoding)

Meredith–Radestock [1, §3] encode the π-calculus replication operator
`!P` in the pure rho calculus *without* a dedicated `PReplicate`
constructor by exploiting reflection:

        D(x)         ≜  for(y ← x){ x⟨∣*y∣⟩ ∣ *y }
        bang(x, P)   ≜  x⟨∣D(x) ∣ P∣⟩ ∣ D(x)

The self-receiver `D(x)` listens on channel *x*; when a sender drops
its payload onto *x* as a quoted name, `D(x)` re-posts the payload
and dereferences it in parallel. The term `bang(x, P)` bootstraps
this machinery by sending `D(x) ∣ P` as the initial payload.

A single COMM step unfolds this into a new copy of the body plus a
regenerated encoding:

> **Theorem** (`bang_encoding_unfolds`,
> `theories/Replication.v:222`).
>
>     closed_name(x) ∧ closed_proc(P)
>        ⟹  bang_encoding(x, P)  ⇝  bang_encoding(x, P) ∣ P

**Process diagram** (one step from `bang_encoding x P`):

![One-step unfold of Meredith–Radestock's reflective replication encoding. The pre-COMM state `bang_encoding x P = x⟨∣ D(x) ∣ P ∣⟩ ∣ D(x)` = (send on x) ∣ (receive on x) reduces by a single green billable `rs_comm` on x to the post-COMM state `bang_encoding x P ∣ P`: the self-receiver `D(x)` consumes the payload `D(x) ∣ P`, re-posts it (the regenerated encoding) and dereferences it (a fresh copy of `P`). The encoding re-emerges intact, so `!P` is realised using pure-rho COMM only.](diagrams/bang-encoding-onestep.svg)

(*Source: [`diagrams/bang-encoding-onestep.puml`](diagrams/bang-encoding-onestep.puml) — render with `plantuml -tsvg docs/casper/theory/diagrams/bang-encoding-onestep.puml` (or `./render.sh bang-encoding-onestep.puml`).*)

The "regenerated encoding" re-emerges because the payload
`D(x) ∣ P` sent on *x* is received by `D(x)`, which then re-posts it
and dereferences it — the dereference of a quoted process
(`*(@Q) ≡ Q` via semantic substitution) unfolds `Q` into the
parallel context. This matches the one-step behavior of
`PReplicate` exactly: both produce "one more copy of *P* in
parallel, regenerating their former selves."

Since `bang_encoding x P` produces a fresh copy of *P* on every COMM
and `PReplicate P` does so on every `rs_replicate` step, whatever
*P* can eventually exhibit as an observable should be exhibitable by
either wrapper as well. The forward direction of this equivalence
is:

> **Theorem** (`preplicate_bang_encoding_body_barbs_sound`,
> `theories/Replication.v:1448`).
>
>     closed_name(x) ∧ closed_proc(P)
>        ⟹ ( P ⇓ᵢ y  ⟹  PReplicate P ⇓ᵢ y  ∧  bang_encoding(x, P) ⇓ᵢ y )
>        ∧ ( P ⇓ₒ y  ⟹  PReplicate P ⇓ₒ y  ∧  bang_encoding(x, P) ⇓ₒ y )

In prose: **every weak input/output barb of the body *P* is reflected
as a weak barb of both wrappers, on any channel *y*.**

**Proof sketch** (mechanized without axioms). Given `P ⇓ᵢ y`, unpack
to some `P ⇝* P'` with `input_barb P' y`. Then:

- For the primitive side: by `rs_replicate`, `PReplicate P ⇝
  P ∣ PReplicate P`. Continuing the reachability chain on the
  left arm gives `PReplicate P ⇝* P' ∣ PReplicate P`; the barb
  lifts by `input_barb_par_l`.
- For the encoded side: by `bang_encoding_unfolds`,
  `bang_encoding x P ⇝ bang_encoding x P ∣ P`. Continuing the
  reachability chain on the right arm gives
  `bang_encoding x P ⇝* bang_encoding x P ∣ P'`; the barb lifts
  by `input_barb_par_r`.

Output-barb case is dual. **No axiom is used.** See Section 9.8.2
for the full proof.

### 6.6 Replication Encoding Verification Boundary

The mechanized replication result is deliberately one-way:

> **Theorem** (`replication_encoding_forward_barb_sound`,
> `theories/Replication.v:2063`).
>
>     closed_name(x) ∧ closed_proc(P)
>     ⟹
>       (P ⇓ᵢ y ⟹ PReplicate P ⇓ᵢ y ∧ bang_encoding(x, P) ⇓ᵢ y)
>     ∧ (P ⇓ₒ y ⟹ PReplicate P ⇓ₒ y ∧ bang_encoding(x, P) ⇓ₒ y)

This is a direct summary of
`preplicate_bang_encoding_body_barbs_sound` (Section 6.5). It proves
that both replication views expose every weak input/output observable
already available from the body.

The development does **not** state a theorem projecting every weak barb
of `PReplicate P` or `bang_encoding x P` back to one copy of `P`. That
projection is stronger than the standard replication law
`!P ~ P | !P`; multiple unfolded copies of a nondeterministic body can
expose combined weak behavior that no single body copy exposes alone.
Removing that overclaim keeps `Replication.v` axiom-free and preserves
the exact proof boundary needed by the cost-accounting design.

The hidden-channel relation `weak_barbed_equiv_except x` remains defined
in `WeakBarbedEquiv.v` as specification infrastructure for observations
modulo a coordination channel. It is not used as an unproved assumption
in any headline theorem.

---

## 7. Proof Architecture

### 7.1 The Proof Layers

The development is organized as a monotone stack of seven layers. Each
layer depends only on earlier layers; no upward references exist.
Layers 1–3 are the original consensus-critical stack; Layers 4 and 5
add weak-observation infrastructure and replication-encoding support;
Layers 6 and 7 add runtime-budget refinement and use-case adequacy.
No layer introduces theorem-level axioms.

![Proof architecture as seven monotone UML-package layers, coloured cool to warm by depth, each package holding its principal modules with kernel-checked line and theorem counts. Layer 1 (lavender) Syntactic Foundation: RhoSyntax (855 lines, 31 thms), StructEquivInversion (253, 7), StructEquivHeads (1,470, 45), RhoReduction (442, 17). Layer 2 (blue) Cost-Accounting, Translation and Settlement: CostAccountedSyntax (231, 4), CostAccountedReduction (283, 5), Translation (580, 12), TokenConservation (234, 9), Settlement (140, 8), SlashingComposition (570, 30), MergeableChannelAccounting (347, 16). Layer 3 (amber) Faithfulness and Strong Bisimulation: TranslationFaithfulness (4,183, 84), FuelGateSafety (357, 6), Bisimulation (1,248, 36). Layer 4 (pink) Weak Barbed Observables: WeakBarbedEquiv (259, 17). Layer 5 (pink) Replication Encoding Support, a leaf: Replication (2,071, 56). Layer 6 (purple) Runtime Budget Refinement: RuntimeBudgetRefinement (2,084, 86). Layer 7 (purple) Use-Case Adequacy: UseCaseAdequacy (1,985, 88). Downward edges show the monotone dependency direction; a note records that Layers 4 and 5 are leaves that nothing in Layers 1 to 3 imports.](diagrams/proof-layers.svg)

(*Source: [`diagrams/proof-layers.puml`](diagrams/proof-layers.puml) — render with `plantuml -tsvg docs/casper/theory/diagrams/proof-layers.puml` (or `./render.sh proof-layers.puml`). Line/theorem counts are the kernel-checked (`Qed.`+`Defined.`) totals of [§11.1](#111-file-listing).*)

The principal modules of each layer, with kernel-checked counts (§11.1):

- **Layer 1 — Syntactic Foundation.**
  - `RhoSyntax` (855 lines, 31 thms) — types (incl. `PReplicate`), substitution, lifting, structural equivalence; key `subst_lift_zero`, `head_count_se`.
  - `StructEquivInversion` (253, 7) — `head_count`, `count_inputs`/`outputs`/`derefs`/`replicates`.
  - `StructEquivHeads` (1,470, 45) — heads lists, permutation characterization, `se_PInput`/`POutput`/`PReplicate_inj`, `only_replicate` (§8.7).
  - `RhoReduction` (442, 17) — `rho_step`, `rho_reachable`, conflated `barb` + split `input_barb`/`output_barb` (§3.6), stuck lemmas.
- **Layer 2 — Cost-Accounting, Translation & Settlement.**
  - `CostAccountedSyntax` (231, 4) — `sig`, `token`, `system`, size functions.
  - `CostAccountedReduction` (283, 5) — `ca_step` (five rules), `ca_reachable`.
  - `Translation` (580, 12) — `N⟦·⟧`, `T⟦·⟧`, `P⟦·⟧`, `S⟦·⟧`, Split, Join, closure properties.
  - `TokenConservation` (234, 9) — `token_monotone_step`/`_reachable`, per-rule exact decreases.
  - `Settlement` (140, 8) — post-evaluation escrow/refund arithmetic; no mid-evaluation refund fuel.
  - `SlashingComposition` (570, 30) — slash-system effects preserve user fuel, settlement inputs, and settlement arithmetic.
  - `MergeableChannelAccounting` (347, 16) — `IntegerAdd`/`BitmaskOr` round-trips, widened order-independent integer aggregation, selection/application agreement, order-independent OR folding, and cost-boundary isolation.
- **Layer 3 — Faithfulness & Strong Bisimulation.**
  - `TranslationFaithfulness` (4,183, 84) — per-rule simulation (all 5 × all signature shapes), per-step reverse, phased + recursive whole-system reflection, channel distinctness.
  - `FuelGateSafety` (357, 6) — `no_send_on` predicate, fuel-gate capability security.
  - `Bisimulation` (1,248, 36) — coinductive `bisim`, `post_gate_bisim`, `multi_stuck_residue_bisim`, generic dispatcher.
- **Layer 4 — Weak Barbed Observables.**
  - `WeakBarbedEquiv` (259, 17) — `weak_barb_input`/`weak_barb_output`, `weak_barbed_equiv_except x`, parallel-congruence + replication-ingress lemmas (§6.5–§6.6).
- **Layer 5 — Replication Encoding Support (leaf).**
  - `Replication` (2,071, 56) — Meredith's reflective `bang_encoding`/`D_encoding`, operational unfold, step-inversion (§8.7), forward barb propagation, closed `replication_encoding_forward_barb_sound` (§6.6).
- **Layer 6 — Runtime Budget Refinement.**
  - `RuntimeBudgetRefinement` (2,084, 86) — bounded-memory budget conservation (`consumed + remaining == initial`), weighted reservation, out-of-phlo boundary commitment, reset-from-token trace clearing, finalization-read cost traces, block/cache authentication, replay-payload sensitivity.
- **Layer 7 — Use-Case Adequacy.**
  - `UseCaseAdequacy` (1,985, 88) — proof-backed UC-CA semantic anchors over token conservation, unit-token expansion, settlement, slashing composition, typed mergeable channels, recursive reflection, runtime-budget refinement, and replay-payload equivalence.


**Dependency property.** Layers 4 and 5 depend on Layers 1–3 but are
*not* depended on by anything in Layers 1–3. In particular, the
consensus-critical theorems (`token_monotone_*`,
`ca_cost_deterministic`, `ca_step_deterministic`,
`fuel_events_consumed_perm`) are proven within Layers 1–3 and their
`Print Assumptions` output contains none of the Layer-5 hash assumptions.
The hash assumptions gate *only* the single headline theorem of
Section 6.6.

### 7.2 Per-Rule Reachability Strategy

Each of the five cost-accounted rules is simulated by a pure-rho
reduction sequence. The compound sub-cases (Rules 2–5 with SAnd

helper, which packages the two-step (outer gate + inner gate) reduction
into a single reachability lemma:

> **Lemma** (`compound_half_fires_two_step`,
> `theories/TranslationFaithfulness.v:1159`).
>
>     ∀R, u, v, M_u, M_v.
>       closed_proc(M_u) → closed_proc(M_v) →
>       ( (P⟦R^{u & v}⟧ ∣ N⟦u⟧!(M_u)) ∣ N⟦v⟧!(M_v) )
>         ⇝*
>       R ∣ ( *(@M_u) ∣ *(@M_v) )

The proof constructs two explicit `rr_step` applications:
1. The outer gate (listening on `N⟦u⟧`) fires via COMM with the
   s₁-output, leaving the inner gate exposed.
2. The inner gate (listening on `N⟦v⟧`) fires via COMM with the
   s₂-output, releasing the body `R`.

### 7.3 Bisimulation Strategy

The bisimulation proof has three components:

**Forward direction** (P-step implies post-gate-step). If `P ⇝ P'`, then
`(P ∣ *(@0)) ⇝ (P' ∣ *(@0))` via `rs_par_l`. The stuck residue is
untouched.

**Backward direction** (post-gate-step implies P-step). If
`(P ∣ *(@0)) ⇝ W`, then `W ≡ (P' ∣ *(@0))` for some `P'` with `P ⇝ P'`.
This is the `backward_sim_par_stuck` lemma. The key insight: `*(@0)` has
no input or output heads, so it cannot participate in any COMM. Any
reduction of `(P ∣ *(@0))` must happen entirely within P.

**Coinduction.** The two directions are combined into a `CoFixpoint` proof
of `bisim` (see [Section 8.1](#81-coinductive-bisimulation-via-cofixpoint)).

---

## 8. Deep Dive: Key Proof Techniques

### 8.1 Coinductive Bisimulation via CoFixpoint

The `bisim` relation (`theories/Bisimulation.v:433`) is a **coinductive
proposition**:

    P ~~ Q  iff
      (∀P'. P ⇝ P' ⟹ ∃Q'. Q ⇝ Q' ∧ P' ~~ Q')
    ∧ (∀Q'. Q ⇝ Q' ⟹ ∃P'. P ⇝ P' ∧ P' ~~ Q')

In Rocq, coinductive proofs must satisfy the **guardedness condition**:
every recursive occurrence of the coinductive hypothesis must appear
immediately under a constructor of the coinductive type. This prevents
"unproductive" infinite loops.

The proof of `post_gate_bisim` (`theories/Bisimulation.v:753`) is a
`CoFixpoint` — a term-level coinductive construction:

    COFIXPOINT post_gate_bisim_strong(P, W, H : W ≡ P ∣ *(@0)):
      RETURN bisim_intro(W, P,
        ── Forward (W ⇝ W' ⟹ ∃P'. P ⇝ P' ∧ P' ~~ Q'):
        λ(W', H_step) ↦
          LET (P', H_P_step, H_eq') :=
            backward_sim_par_stuck(W, W', H_step, P, H)
          IN (P', H_P_step,
              post_gate_bisim_strong(P', W', H_eq'))   ◁── guarded

        ── Backward (P ⇝ P' ⟹ ∃W'. W ⇝ W' ∧ P' ~~ W'):
        λ(P', H_step) ↦
          LET W' := P' ∣ *(@0)
          IN (W',
              rs_struct(W, P ∣ *(@0), W', H, rs_par_l(H_step)),
              post_gate_bisim_strong(P', W', refl))    ◁── guarded
      )

Both recursive calls to `post_gate_bisim_strong` appear directly under
`bisim_intro`, satisfying the guardedness condition. The structural
equivalence parameter `H : W ≡ P ∣ *(@0)` is threaded through to handle
the `STRUCT` rule's output, which may differ from the canonical form.

![Proof structure of `post_gate_bisim_strong` as a guarded CoFixpoint. From the `bisim_intro` coinductive constructor (inputs P, W, and the hypothesis H : W ≡ P ∣ *(@0)) the proof forks into two arms. The Forward arm matches a W-step (W ⇝ W', given) by a P-step: `backward_sim_par_stuck` yields P ⇝ P' with W' ≡ P' ∣ *(@0), then a guarded recursive call produces P' ~~ W'. The Backward arm matches a P-step (P ⇝ P', given) by a W-step: `rs_par_l` + `rs_struct` give W ⇝ W' with W' := P' ∣ *(@0), then a guarded recursive call produces P' ~~ W'. Both recursive calls sit immediately under the bisim constructor, so Rocq's guardedness condition is met and the CoFixpoint is productive.](diagrams/cofixpoint-bisim-flow.svg)

(*Source: [`diagrams/cofixpoint-bisim-flow.puml`](diagrams/cofixpoint-bisim-flow.puml) — render with `plantuml -tsvg docs/casper/theory/diagrams/cofixpoint-bisim-flow.puml` (or `./render.sh cofixpoint-bisim-flow.puml`). Converted from the former Mermaid source — PlantUML is preferred over Mermaid where their capabilities overlap.*)

### 8.2 Heads-List Permutation Characterization

Structural equivalence rearranges the top-level parallel components of a
process but cannot change their identity (up to ≡). The
`struct_equiv_heads_perm` theorem
(`theories/StructEquivHeads.v:218`) formalizes this:

> **Theorem.** *If P ≡ Q, then:*
>
>     ∃zs. list_equiv(heads(P), zs) ∧ Permutation(zs, heads(Q))

where `heads(P)` flattens P into its list of top-level components:

    HEADS(P):
        MATCH P WITH
        ∣ PNil          → []
        ∣ PInput(_, _)  → [P]
        ∣ POutput(_, _) → [P]
        ∣ PDeref(_)     → [P]
        ∣ PPar(P, Q)    → HEADS(P) ++ HEADS(Q)

The **perm_equiv** relation factors the comparison into two steps:
(1) pointwise structural equivalence (`list_equiv`) and (2) reordering
(`Permutation` from the Rocq Stdlib). This factoring enables the "zigzag
lemmas" (`list_equiv_Permutation_commute` and its dual) that commute
the two steps.

**Usage in the per-step reverse proofs.** When a process with 3 known
heads (e.g., `Gate`, `TokOut`, `Split`) is decomposed by `rs_par_l` into
`PPar A B`, the heads of `A` and `B` must be a partition of the 3 canonical
heads. The `fh_perm_3` lemma enumerates all 6 permutations of 3
elements; combined with `fh_list_equiv_3_inv` (pointwise inversion), this
yields 3 effective cases for which head ends up in `B`.

### 8.3 Head-Count Case Splitting

When a process S with head_count(S) = 3 takes a step via `rs_par_l`
producing `PPar A B`, the head counts satisfy:

        head_count(A) + head_count(B) = 3
        head_count(A) ≥ 2                 ── from rho_step_head_count_ge_two

This forces `head_count(B) ∈ {0, 1}`:

**Case B has 0 heads** (`B ≡ 0`): `A` carries all 3 heads. The inductive
hypothesis applies directly to `A`.

**Case B has 1 head**: The `fh_compound_heads_split` lemma
(`theories/TranslationFaithfulness.v:3510`) enumerates which of the 3
canonical heads ended up in `B` via a 6-way permutation analysis:

| B's head                             | A's heads         | Can A step?                       | Outcome                    |
|--------------------------------------|-------------------|-----------------------------------|----------------------------|
| `Gate` (`PInput` on `N⟦s₁⟧`)         | `{TokOut, Split}` | Yes (matching channels)           | `Split` fires; reach final |
| `TokOut` (`POutput` on `N⟦s₁ & s₂⟧`) | `{Gate, Split}`   | No (both `PInput`s, zero outputs) | Contradiction              |
| `Split` (`PInput` on `N⟦s₁ & s₂⟧`)   | `{Gate, TokOut}`  | No (channels mismatch)            | Contradiction              |

The second row is discharged by `no_outputs_irreducible`; the third by
`fh_gate_tok_2head_stuck` (which invokes `N_tr_signature_strict`).

### 8.4 Channel Distinctness via Signature Size

The compound per-step reverse must rule out the {Gate, TokOut} pairing:
the fuel gate (`PInput` on `N⟦s₁⟧`) and the combined token (`POutput` on
`N⟦s₁ & s₂⟧`) cannot form a COMM because their channels differ.

> **Lemma** (`N_tr_size_eq`,
> `theories/TranslationFaithfulness.v:2980`).
>
>     N⟦s₁⟧ ≡_N N⟦s₂⟧  ⟹  |s₁| = |s₂|

where `|s|` is defined as:

        |()| = 1,    |hash(σ)| = 1,    |s₁ & s₂| = 1 + |s₁| + |s₂|

**Proof.** By induction on `s₁` with nested case analysis on `s₂`.

- *Base cases* (`SUnit` × `SHash`, `SHash` × `SAnd`, etc.): The underlying
  processes of `N⟦s₁⟧` and `N⟦s₂⟧` have different head counts (0, 1, or 2
  respectively). Since `N⟦s⟧ = @(underlying process)`, the name equivalence
  `N⟦s₁⟧ ≡_N N⟦s₂⟧` implies structural equivalence of the underlying
  processes, which preserves head count — yielding a contradiction.

  The `SHash`-vs-`SAnd` case (1 head vs. 2 heads) relies on the
  `hash_process_head_count_one` hypothesis.

- *Inductive case* (`SAnd` × `SAnd`): Both sides have 2 `PDeref` heads.
  Apply `struct_equiv_heads_perm` and `fh_perm_2` to extract two pairings
  (identity or swap). In each pairing, apply the inductive hypothesis
  on the sub-components to derive `|s₁| = |s₂|` for each pair.

> **Corollary** (`N_tr_signature_strict`,
> `theories/TranslationFaithfulness.v:3064`).
>
>     ∀s₁, s₂.  ¬( N⟦s₁⟧ ≡_N N⟦s₁ & s₂⟧ )

**Proof.** If `N⟦s₁⟧ ≡_N N⟦s₁ & s₂⟧`, then `|s₁| = |s₁ & s₂| = 1 + |s₁| + |s₂|` by `N_tr_size_eq`. Since `|s₂| ≥ 1`, this gives `0 ≥ 2` — a
contradiction.

### 8.5 Stuck-Process Arguments

Two families of "stuck" lemmas rule out impossible reductions:

**No-outputs irreducibility** (`no_outputs_irreducible`,
`theories/TranslationFaithfulness.v:3080`):

>     count_outputs(R) = 0  ⟹  ¬(R ⇝ T)

A process with no output heads cannot reduce because COMM requires at
least one `POutput`. Proved by induction on `rho_step`: the `rs_comm`
case has `count_outputs ≥ 1` (contradiction); `rs_par_l`/`rs_par_r`
recurse; `rs_struct` preserves `count_outputs` via `count_outputs_se`.

Used to rule out the **{Gate, Split} pairing**: both are `PInput` heads
with zero combined outputs.

**Channel-mismatch irreducibility** (`fh_gate_tok_2head_stuck`,
`theories/TranslationFaithfulness.v:3328`):

>     S ≡ P⟦P^{s₁ & s₂}⟧ ∣ N⟦s₁ & s₂⟧!(0)  ⟹  ¬(S ⇝ T)

The gate (`PInput` on `N⟦s₁⟧`) and combined token (`POutput` on
`N⟦s₁ & s₂⟧`) cannot COMM because their channels are not
`≡_N`-equivalent (by `N_tr_signature_strict`). Proved by induction on
`rho_step`: the `rs_comm` case extracts both channel equivalences via
`se_PInput_inj` and `se_POutput_inj`, derives the forbidden
`N⟦s₁⟧ ≡_N N⟦s₁ & s₂⟧`, and contradicts.

### 8.6 Multi-Stuck Residue Bisimulation

The compound post-gate state has two stuck residues:

        P ∣ ( *(@0) ∣ *(@(*(@0))) )

Neither `*(@0)` nor `*(@(*(@0)))` has any input or output heads.

> **Lemma** (`multi_stuck_residue_bisim`,
> `theories/Bisimulation.v:1096`).
>
>     count_inputs(R) + count_outputs(R) = 0  ⟹  (P ∣ R) ~~ P

**Proof.** By structural induction on `R`:

- *R = `0`*: `P ∣ 0 ≡ P`; use `bisim_struct_equiv_l` + `bisim_refl`.
- *R = `PInput(_, _)`* or *`POutput(_, _)`*: `count_inputs` or
  `count_outputs` ≥ 1; contradicts the hypothesis.
- *R = `PPar(R₁, R₂)`*: Extract the zero-count constraints on `R₁` and
  `R₂`. Compose via `bisim_trans`:

        P ∣ (R₁ ∣ R₂)  ≡  (P ∣ R₁) ∣ R₂  ~~  P ∣ R₁  ~~  P

  where the first step uses `se_par_assoc`, the second uses the IH on
  `R₂`, and the third uses the IH on `R₁`.

- *R = `PDeref(n)`*: `count_inputs = count_outputs = 0`; apply
  `bisim_par_pderef_any`.

### 8.7 Heads-List Decomposition for PReplicate Preservation

The replication-encoding equivalence of Section 6.6 needs a
**structural factoring lemma** of the form

> *If `PPar P Q ≡ PPar (PReplicate body) R`, then the PReplicate head
> lives in exactly one arm of the LHS, and the other arm's heads
> match R's heads modulo permutation and ≡.*

This is *not* immediate from the constructors of `≡` alone — it
requires decoding the heads-list permutation machinery of §8.2. The
technique is to reconstruct the `only_*` predicate family (§8.2 uses
`only_input`, `only_output`, `only_deref`) with a new member for
`PReplicate`.

**The `only_replicate` predicate** (`StructEquivHeads.v` Section 13).
The new predicate pins down processes whose sole nonzero-head
contribution is a single `PReplicate`:

```coq
Inductive only_replicate : proc → proc → Prop :=
  | OR_base  : ∀ B, only_replicate (PReplicate B) B
  | OR_par_l : ∀ P Q B,
      only_replicate P B → head_count Q = 0 → only_replicate (PPar P Q) B
  | OR_par_r : ∀ P Q B,
      head_count P = 0 → only_replicate Q B → only_replicate (PPar P Q) B.
```

The companion `onlyreplicate_se_both` lemma transports witnesses
through `≡` in both directions, mirroring `onlyoutput_se_both`
(§8.2) case-for-case across all twelve constructors of `≡`. Each
transport leg recurses through a single IH and closes via two
`lia` applications on `head_count` arithmetic.

**Injectivity of `PReplicate` modulo `≡`.** A direct corollary is

> **Lemma** (`se_PReplicate_inj`, `StructEquivHeads.v` Section 13).
>
>     PReplicate X ≡ PReplicate Y  ⟹  X ≡ Y

which follows from `onlyreplicate_se_both` specialized at
`OR_base X` on the LHS: the transported witness has the form
`only_replicate (PReplicate Y) X'` with `X ≡ X'`, and inverting
this yields `X' = Y` syntactically — hence `X ≡ Y`.

**Locating the PReplicate head in a PPar.** The workhorse decomposition
lemma is:

> **Lemma** (`se_par_preplicate_locate`, `Replication.v` Section 14.A).
>
>     PPar P Q ≡ PPar (PReplicate body) R
>        ⟹
>        ( ∃ body' P_rest. body ≡ body' ∧ P ≡ PPar (PReplicate body') P_rest )
>      ∨ ( ∃ body' Q_rest. body ≡ body' ∧ Q ≡ PPar (PReplicate body') Q_rest )

The proof combines four pieces: `struct_equiv_heads_perm` (§8.2),
`heads_to_proc_heads_se` (round-trip reconstruction), the new
`list_equiv_app_inv` / `list_equiv_in_transport` helpers (split a
`list_equiv` across `++` and transport membership), and
`heads_PReplicate_inv` (packages an `In (PReplicate body) (heads P)`
observation into a structural equivalence `P ≡ PPar (PReplicate body)
P_rest`). Together they pinpoint the arm of the LHS `PPar` that
carries the PReplicate head witness.

**Step-inversion via indexed induction.** The culminating lemma of
Section 14.C is the key technique needed for the reverse direction's
shape preservation:

> **Lemma** (`step_PPar_PReplicate_inv_se`,
> `Replication.v` Section 14.C).
>
>     rho_step S R
>        ∧ S ≡ PPar (PReplicate body) P_rest
>        ⟹  ∃P_rest'. R ≡ PPar (PReplicate body) P_rest'

The proof is **indexed induction on `rho_step`** with the
`S ≡ PPar (PReplicate body) P_rest` hypothesis placed *inside* the
quantifier structure — not as a fixed parameter. This placement lets
the induction hypothesis respect `≡` automatically in every sub-case:

- `rs_comm`: `count_replicates (PPar (PInput _ _) (POutput _ _)) = 0`
  but `count_replicates (PPar (PReplicate body) P_rest) ≥ 1`, so
  `count_replicates_se` yields a contradiction.
- `rs_par_l` and `rs_par_r`: apply `se_par_preplicate_locate` above;
  recurse on the arm that contains the PReplicate (case (a)) or
  rebuild directly when the step is on the disjoint arm (case (b)).
- `rs_struct`: chain the two outer `≡` witnesses via `se_trans` and
  recurse on the inner step with the composed hypothesis — this is
  where placing `≡` inside the induction rather than outside is
  essential.
- `rs_replicate`: `head_count (PReplicate P) = 1`, which forces
  `head_count P_rest = 0` via `head_count_se`, hence
  `P_rest ≡ PNil` via `head_count_zero_se_nil`; then
  `se_PReplicate_inj` closes the case.

The broader narrative. This pattern — **indexed induction on step
derivation with `≡` in the conclusion** — is new to this project and
not used in Layers 1–3. It is a general-purpose technique for
reasoning about step behavior under `≡`-bound source states, and is
recorded here as a contribution of the replication-encoding work.

---

## 9. Mathematical Proofs

This section presents end-to-end mathematical proofs of each claim made
in [4]. Every theorem statement corresponds to a machine-checked Rocq
proof; every proof step corresponds to a tactic or term in the
mechanization. Supporting lemmas are proven before they are cited.

Throughout, we use the definitions and notation established in
Sections 2–5. The `hash_process` parameter and explicit section hypotheses (H1–H4) from
[Section 12](#12-assumptions-and-trust-base) are invoked where noted.

---

### 9.1 Token Conservation

> **Theorem 9.1** *(Token Monotonicity — Single Step).*
> *For all systems `S`, `S'`:*
>
>     S ⤳ S'  ⟹  ‖S'‖ ≤ ‖S‖

*Proof.* By induction on the derivation of `S ⤳ S'`.

**Case `ca_rule1`:** The step has the form
`(for(y ← x) P ∣ x!(Q))^s ∣ s:T  ⤳  (P{@Q/y})^s ∣ T`. Unfolding the
token count:

        ‖LHS‖ = ‖(for(y ← x) P ∣ x!(Q))^s‖ + ‖s:T‖ = 0 + (1 + ‖T‖) = 1 + ‖T‖
        ‖RHS‖ = ‖(P{@Q/y})^s‖ + ‖T‖ = 0 + ‖T‖ = ‖T‖

Since `‖T‖ ≤ 1 + ‖T‖`, the inequality holds. The net decrease is 1.

**Case `ca_rule2`:** The step consumes two gates:
`‖LHS‖ = (1 + ‖T₁‖) + (1 + ‖T₂‖)` and `‖RHS‖ = ‖T₁‖ + ‖T₂‖`. Net
decrease: 2.

**Case `ca_rule3`:** Same arithmetic shape as Rule 1 (one compound gate
consumed). Net decrease: 1.

**Case `ca_rule4`:** `‖LHS‖ = (0 + 0) + (1 + ‖T‖)` and
`‖RHS‖ = 0 + ‖T‖`. Net decrease: 1.

**Case `ca_rule5`:** Same shape as Rule 2. Net decrease: 2.

**Case `ca_par_l`:** The step has the form `S₁ ∥ S₂ ⤳ S₁' ∥ S₂` where
`S₁ ⤳ S₁'`. By the induction hypothesis, `‖S₁'‖ ≤ ‖S₁‖`. Since
`‖S₁ ∥ S₂‖ = ‖S₁‖ + ‖S₂‖` and `‖S₁' ∥ S₂‖ = ‖S₁'‖ + ‖S₂‖`, the
inequality `‖S₁'‖ + ‖S₂‖ ≤ ‖S₁‖ + ‖S₂‖` holds.

**Case `ca_par_r`:** The step has the form `S₁ ∥ S₂ ⤳ S₁ ∥ S₂'` where
`S₂ ⤳ S₂'`. The proof is symmetric to `ca_par_l`: the induction
hypothesis gives `‖S₂'‖ ≤ ‖S₂‖`, and since
`‖S₁ ∥ S₂'‖ = ‖S₁‖ + ‖S₂'‖ ≤ ‖S₁‖ + ‖S₂‖ = ‖S₁ ∥ S₂‖`, the
inequality holds.

This exhausts all constructors of `⤳`.  ∎

---

> **Theorem 9.2** *(Token Monotonicity — Multi-Step).*
> *For all systems `S`, `S'`:*
>
>     S ⤳* S'  ⟹  ‖S'‖ ≤ ‖S‖

*Proof.* By induction on the derivation of `S ⤳* S'`.

**Case `car_refl`:** `S' = S`, so `‖S'‖ = ‖S‖ ≤ ‖S‖`.

**Case `car_step`:** There exists an intermediate system `S₂` with
`S ⤳ S₂` and `S₂ ⤳* S'`. By Theorem 9.1, `‖S₂‖ ≤ ‖S‖`. By the
induction hypothesis, `‖S'‖ ≤ ‖S₂‖`. By transitivity of `≤`,
`‖S'‖ ≤ ‖S‖`.  ∎

---

### 9.2 Infrastructure Processes

> **Lemma 9.3** *(Split Fires).*
> *For all signatures `s₁`, `s₂` and closed process `M`:*
>
>     Split(s₁, s₂) ∣ N⟦s₁ & s₂⟧!(M)  ⇝  N⟦s₁⟧!(0) ∣ N⟦s₂⟧!(*(@M))

*Proof.* Recall that `Split(s₁, s₂) = for(t ← N⟦s₁ & s₂⟧)( N⟦s₁⟧!(0) ∣ N⟦s₂⟧!(*t) )`.
The term `Split(s₁, s₂) ∣ N⟦s₁ & s₂⟧!(M)` is a COMM redex on channel
`N⟦s₁ & s₂⟧`: the Split's input and the token's output share this
channel. By the COMM rule:

        Split(s₁, s₂) ∣ N⟦s₁ & s₂⟧!(M)
        ⇝  (N⟦s₁⟧!(0) ∣ N⟦s₂⟧!(*t)){@M/t}

Substitution distributes through `PPar` and the two outputs. Since
`N⟦s₁⟧` and `N⟦s₂⟧` are closed (by hypothesis H3 and the definition of
`N⟦·⟧`), substitution leaves them unchanged. The only variable reference
is `*t` (i.e., `PDeref(NVar 0)`), which becomes `*(@M)`:

        = N⟦s₁⟧!(0) ∣ N⟦s₂⟧!(*(@M))  ∎

---

> **Lemma 9.4** *(Compound Half Fires).*
> *For all processes `R`, signatures `u`, `v`, and closed processes
> `M_u`, `M_v`:*
>
>     (P⟦R^{u & v}⟧ ∣ N⟦u⟧!(M_u)) ∣ N⟦v⟧!(M_v)
>       ⇝*  R ∣ (*(@M_u) ∣ *(@M_v))
>
> *via exactly two `⇝`-steps.*

*Proof.* Recall that `P⟦R^{u & v}⟧ = for(t₁ ← N⟦u⟧) for(t₂ ← N⟦v⟧)( R↑² ∣ *t₁ ∣ *t₂ )`.

**Step 1** *(outer gate fires)*: The outer input on `N⟦u⟧` and the output
`N⟦u⟧!(M_u)` form a COMM redex. By the COMM rule, the outer
for-comprehension consumes `M_u`:

        (P⟦R^{u & v}⟧ ∣ N⟦u⟧!(M_u)) ∣ N⟦v⟧!(M_v)
        ⇝  (for(t₂ ← N⟦v⟧)( R↑¹ ∣ *(@M_u) ∣ *t₂ )) ∣ N⟦v⟧!(M_v)

The substitution replaces `t₁` (index 1 inside the inner body, index 0
at the outer level) with `@M_u`. Since `M_u` is closed, the
`subst_lift_zero` lemma reduces `R↑²` by one level to `R↑¹`. The
dereference `*t₁` becomes `*(@M_u)`.

**Step 2** *(inner gate fires)*: The inner input on `N⟦v⟧` and the output
`N⟦v⟧!(M_v)` form a COMM redex:

        ⇝  R ∣ *(@M_u) ∣ *(@M_v)

The substitution replaces `t₂` (index 0) with `@M_v`. By
`subst_lift_zero`, `R↑¹` reduces to `R`. The dereference `*t₂` becomes
`*(@M_v)`.

The total chain has exactly two `⇝`-steps.  ∎

---

### 9.3 Contextual Forward Reachability

We state a simulation lemma for each of the five cost-accounted rewrite
rules, then combine them into the generic contextual reachability theorem.
Each lemma is presented for the atomic-signature sub-case (the fully
worked representative); compound sub-signatures generalize via additional
Split firings and Lemma 9.4 applications, as noted at the end of each
proof.

---

> **Lemma 9.5.1** *(Rule 1 Simulation — Atomic).*
> *For all names `x`, processes `P`, `Q`, atomic signature `s` (i.e.,
> `s = ()` or `s = hash(σ)`), and token `T`:*
>
>     S⟦(for(y ← x) P ∣ x!(Q))^s ∥ s:T⟧
>       ⇝*  P{@Q/y} ∣ *(@(T⟦T⟧))
>
> *`Ctx = 0`. The reduction takes exactly two `⇝`-steps.*

*Proof.* Unfolding the system and process translations:

        S⟦LHS⟧ = P⟦(for(y ← x) P ∣ x!(Q))^s⟧ ∣ T⟦s:T⟧

Since `s` is atomic, `P⟦·⟧` uses a single fuel gate:

        = for(t ← N⟦s⟧)((for(y ← x) P ∣ x!(Q))↑¹ ∣ *t) ∣ N⟦s⟧!(T⟦T⟧)

**Step 1** *(fuel gate fires on `N⟦s⟧`)*: The fuel gate
`for(t ← N⟦s⟧)(...)` and the token output `N⟦s⟧!(T⟦T⟧)` share channel
`N⟦s⟧`, forming a COMM redex. By the COMM rule, the input consumes the
output and substitutes `@(T⟦T⟧)` for the bound variable `t` (de Bruijn
index 0) throughout the body:

        ⇝  SUBST((for(y ← x) P ∣ x!(Q))↑¹ ∣ *t, 0, @(T⟦T⟧))

Substitution distributes through `PPar`. On the left component: by
`subst_lift_zero`, substituting at index 0 into a process lifted by 1
recovers the original, so
`SUBST((for(y ← x) P ∣ x!(Q))↑¹, 0, @(T⟦T⟧)) = for(y ← x) P ∣ x!(Q)`.
On the right component: `SUBST(*t, 0, @(T⟦T⟧)) = *(@(T⟦T⟧))`. The state
after Step 1 is:

        (for(y ← x) P ∣ x!(Q)) ∣ *(@(T⟦T⟧))

**Step 2** *(inner COMM fires on `x`)*: The sub-processes `for(y ← x) P`
and `x!(Q)` share channel `x`, forming a COMM redex. By the PAR rule
applied to the left component of the parallel, this COMM fires under the
residue `*(@(T⟦T⟧))`:

        ⇝  P{@Q/y} ∣ *(@(T⟦T⟧))

The result is the substituted body in parallel with the dequotation of
the quoted token translation. The residue `*(@(T⟦T⟧))` is a `PDeref` of
a `Quote` — stuck (head count 1, no output partner).

**Compound sub-case.** When `s = s₁ & s₂`, the LHS is syntactically
identical to Rule 3's LHS: the signed process
`(for(y ← x) P ∣ x!(Q))^{s₁ & s₂}` is a whole redex under a compound
signature, and the token `(s₁ & s₂):T` is combined. This is exactly the
setting of Lemma 9.5.3. Set `Ctx = Split(s₁, s₂)`. By Lemma 9.5.3, the
translated LHS with Split context reaches the witness
`P{@Q/y} ∣ (*(@0) ∣ *(@(*(@(T⟦T⟧)))))` in four `⇝`-steps (Split fires,
outer gate fires, inner gate fires, inner COMM fires). The closedness of
`Ctx` follows from `Split_closed` using hypothesis H3. This dispatch is
`rule1_simulation_generic` (SAnd case) in the mechanization.  ∎

---

> **Lemma 9.5.2** *(Rule 2 Simulation — Compound Signature, Split Tokens).*
> *For all names `x`, processes `P`, `Q`, signatures `s₁`, `s₂`, and
> tokens `T₁`, `T₂`:*
>
>     S⟦(for(y ← x) P ∣ x!(Q))^{s₁ & s₂} ∥ s₁:T₁ ∥ s₂:T₂⟧
>       ⇝*  P{@Q/y} ∣ (*(@(T⟦T₁⟧)) ∣ *(@(T⟦T₂⟧)))
>
> *`Ctx = 0`. The reduction takes exactly three `⇝`-steps.*

*Proof.* Unfolding the translations:

        S⟦LHS⟧ = P⟦(for(y←x) P ∣ x!(Q))^{s₁ & s₂}⟧ ∣ N⟦s₁⟧!(T⟦T₁⟧) ∣ N⟦s₂⟧!(T⟦T₂⟧)

Since the signature is compound, `P⟦·⟧` uses nested fuel gates:

        = for(t₁ ← N⟦s₁⟧) for(t₂ ← N⟦s₂⟧)( (for(y←x) P ∣ x!(Q))↑² ∣ *t₁ ∣ *t₂ )
          ∣ N⟦s₁⟧!(T⟦T₁⟧) ∣ N⟦s₂⟧!(T⟦T₂⟧)

**Step 1** *(outer fuel gate fires on `N⟦s₁⟧`)*: The outer input
`for(t₁ ← N⟦s₁⟧)(...)` and the output `N⟦s₁⟧!(T⟦T₁⟧)` form a COMM
redex. By the COMM rule, `t₁` (de Bruijn index 1 inside the inner body,
index 0 at the outer level) is replaced by `@(T⟦T₁⟧)`. By the
substitution-lifting lemma for double lifts, substituting at index 1 in a
process lifted by 2 yields the process lifted by 1, so
`(for(y←x) P ∣ x!(Q))↑²` becomes `(for(y←x) P ∣ x!(Q))↑¹`. Since
`T⟦T₁⟧` is closed, lifting it is the identity. The dereference `*t₁`
(i.e., `PDeref(NVar 1)`) becomes `*(@(T⟦T₁⟧))`. The state after Step 1
is:

        for(t₂ ← N⟦s₂⟧)( (for(y←x) P ∣ x!(Q))↑¹ ∣ *(@(T⟦T₁⟧)) ∣ *t₂ )
          ∣ N⟦s₂⟧!(T⟦T₂⟧)

**Step 2** *(inner fuel gate fires on `N⟦s₂⟧`)*: The inner input
`for(t₂ ← N⟦s₂⟧)(...)` and the remaining output `N⟦s₂⟧!(T⟦T₂⟧)` form a
COMM redex. The substitution replaces `t₂` (index 0) with `@(T⟦T₂⟧)`.
By `subst_lift_zero`, `(for(y←x) P ∣ x!(Q))↑¹` reduces to the original
`for(y←x) P ∣ x!(Q)`. Since `T⟦T₁⟧` is closed, substitution leaves the
residue `*(@(T⟦T₁⟧))` unchanged. The dereference `*t₂` becomes
`*(@(T⟦T₂⟧))`. The state after Step 2 is:

        (for(y ← x) P ∣ x!(Q)) ∣ (*(@(T⟦T₁⟧)) ∣ *(@(T⟦T₂⟧)))

**Step 3** *(inner COMM fires on `x`)*: The sub-processes `for(y ← x) P`
and `x!(Q)` share channel `x`. By the PAR rule, the COMM fires under the
residues:

        ⇝  P{@Q/y} ∣ (*(@(T⟦T₁⟧)) ∣ *(@(T⟦T₂⟧)))  ∎

---

> **Lemma 9.5.3** *(Rule 3 Simulation — Compound Signature, Combined Token).*
> *For all names `x`, processes `P`, `Q`, signatures `s₁`, `s₂`, and
> token `T`, with `Ctx = Split(s₁, s₂)`:*
>
>     S⟦(for(y ← x) P ∣ x!(Q))^{s₁ & s₂} ∥ (s₁ & s₂):T⟧ ∣ Ctx
>       ⇝*  P{@Q/y} ∣ (*(@0) ∣ *(@(*(@(T⟦T⟧)))))
>
> *The reduction takes exactly four `⇝`-steps.*

*Proof.* Unfolding the translations, the LHS becomes:

        P⟦(for(y←x) P ∣ x!(Q))^{s₁ & s₂}⟧ ∣ N⟦s₁ & s₂⟧!(T⟦T⟧) ∣ Split(s₁, s₂)

The compound fuel gate unfolds to:

        for(t₁ ← N⟦s₁⟧) for(t₂ ← N⟦s₂⟧)( (for(y←x) P ∣ x!(Q))↑² ∣ *t₁ ∣ *t₂ )

**Step 1** *(Split fires on `N⟦s₁ & s₂⟧`)*: By Lemma 9.3, the Split
mediator and the compound token output form a COMM redex on channel
`N⟦s₁ & s₂⟧`. After firing:

        Split(s₁, s₂) ∣ N⟦s₁ & s₂⟧!(T⟦T⟧)  ⇝  N⟦s₁⟧!(0) ∣ N⟦s₂⟧!(*(@(T⟦T⟧)))

By associativity and commutativity of `∣` (`≡`), the full state
rearranges to:

        for(t₁ ← N⟦s₁⟧) for(t₂ ← N⟦s₂⟧)(...) ∣ N⟦s₁⟧!(0) ∣ N⟦s₂⟧!(*(@(T⟦T⟧)))

**Step 2** *(outer fuel gate fires on `N⟦s₁⟧`)*: The outer input
`for(t₁ ← N⟦s₁⟧)(...)` and the output `N⟦s₁⟧!(0)` form a COMM redex.
The substitution replaces `t₁` with `@0`. By the double-lift substitution
lemma, `(for(y←x) P ∣ x!(Q))↑²` reduces to `(for(y←x) P ∣ x!(Q))↑¹`.
Since `0` is closed, `lift_proc(1, 0, 0) = 0`. The dereference `*t₁`
becomes `*(@0)`. The state is:

        for(t₂ ← N⟦s₂⟧)( (for(y←x) P ∣ x!(Q))↑¹ ∣ *(@0) ∣ *t₂ )
          ∣ N⟦s₂⟧!(*(@(T⟦T⟧)))

**Step 3** *(inner fuel gate fires on `N⟦s₂⟧`)*: The inner input
`for(t₂ ← N⟦s₂⟧)(...)` and the output `N⟦s₂⟧!(*(@(T⟦T⟧)))` form a
COMM redex. The substitution replaces `t₂` (index 0) with
`@(*(@(T⟦T⟧)))`. By `subst_lift_zero`, the lifted redex recovers the
original `for(y←x) P ∣ x!(Q)`. The existing residue `*(@0)` is closed,
so substitution leaves it unchanged. The dereference `*t₂` becomes
`*(@(*(@(T⟦T⟧))))`. The state is:

        (for(y ← x) P ∣ x!(Q)) ∣ (*(@0) ∣ *(@(*(@(T⟦T⟧)))))

**Step 4** *(inner COMM fires on `x`)*: The sub-processes `for(y ← x) P`
and `x!(Q)` share channel `x`. By the PAR rule:

        ⇝  P{@Q/y} ∣ (*(@0) ∣ *(@(*(@(T⟦T⟧)))))  ∎

---

> **Lemma 9.5.4** *(May Rule 5 Simulation — Split Processes, Combined Token; April Rule 4).*
> *For all names `x`, processes `P`, `Q`, atomic signatures `s₁`, `s₂`,
> and token `T`, with `Ctx = Split(s₁, s₂)`:*
>
>     S⟦(for(y ← x) P)^{s₁} ∥ (x!(Q))^{s₂} ∥ (s₁ & s₂):T⟧ ∣ Ctx
>       ⇝*  P{@Q/y} ∣ (*(@0) ∣ *(@(*(@(T⟦T⟧)))))
>
> *The reduction takes exactly four `⇝`-steps (atomic sub-case).*

*Proof.* Unfolding the translations:

        S⟦LHS⟧ = P⟦(for(y ← x) P)^{s₁}⟧ ∣ P⟦(x!(Q))^{s₂}⟧ ∣ N⟦s₁ & s₂⟧!(T⟦T⟧)

Since `s₁` and `s₂` are atomic, each fuel gate is a single `PInput`:

        P⟦(for(y ← x) P)^{s₁}⟧ = for(t₁ ← N⟦s₁⟧)( (for(y ← x) P)↑¹ ∣ *t₁ )
        P⟦(x!(Q))^{s₂}⟧ = for(t₂ ← N⟦s₂⟧)( (x!(Q))↑¹ ∣ *t₂ )

Adding the Split mediator, the full starting state is:

        for(t₁ ← N⟦s₁⟧)(...) ∣ for(t₂ ← N⟦s₂⟧)(...) ∣ N⟦s₁ & s₂⟧!(T⟦T⟧) ∣ Split(s₁, s₂)

**Step 1** *(Split fires on `N⟦s₁ & s₂⟧`)*: By Lemma 9.3:

        Split(s₁, s₂) ∣ N⟦s₁ & s₂⟧!(T⟦T⟧)  ⇝  N⟦s₁⟧!(0) ∣ N⟦s₂⟧!(*(@(T⟦T⟧)))

By `≡` (associativity and commutativity of `∣`), the full state
rearranges to pair each fuel gate with its matching atomic token:

        (for(t₁ ← N⟦s₁⟧)(...) ∣ N⟦s₁⟧!(0))
          ∣ (for(t₂ ← N⟦s₂⟧)(...) ∣ N⟦s₂⟧!(*(@(T⟦T⟧))))

**Step 2** *(s₁-gate fires on `N⟦s₁⟧`)*: The fuel gate
`for(t₁ ← N⟦s₁⟧)((for(y←x) P)↑¹ ∣ *t₁)` and the output `N⟦s₁⟧!(0)`
form a COMM redex. By `subst_lift_zero`, the lifted input process
recovers the original. The dereference `*t₁` becomes `*(@0)`. The left
component becomes:

        for(y ← x) P ∣ *(@0)

**Step 3** *(s₂-gate fires on `N⟦s₂⟧`)*: The fuel gate
`for(t₂ ← N⟦s₂⟧)((x!(Q))↑¹ ∣ *t₂)` and the output
`N⟦s₂⟧!(*(@(T⟦T⟧)))` form a COMM redex. By `subst_lift_zero`, the
lifted output process recovers the original. The dereference `*t₂`
becomes `*(@(*(@(T⟦T⟧))))`. The right component becomes:

        x!(Q) ∣ *(@(*(@(T⟦T⟧))))

The full state is now:

        (for(y ← x) P ∣ *(@0)) ∣ (x!(Q) ∣ *(@(*(@(T⟦T⟧)))))

By `≡`, this rearranges to:

        (for(y ← x) P ∣ x!(Q)) ∣ (*(@0) ∣ *(@(*(@(T⟦T⟧)))))

**Step 4** *(inner COMM fires on `x`)*: The sub-processes `for(y ← x) P`
and `x!(Q)` share channel `x`. By the PAR rule:

        ⇝  P{@Q/y} ∣ (*(@0) ∣ *(@(*(@(T⟦T⟧)))))

**Compound sub-case** (`s₁ = u & v`, `s₂` atomic). The proof is
structurally analogous to the atomic case above — the same four-phase
pattern (Split, gate₁, gate₂, inner COMM) applies — but requires one
additional inner Split and the compound gate fires in two sub-steps
rather than one. Set `Ctx = Split(u & v, s₂) ∣ Split(u, v)`.

Unfolding: `P⟦(for(y ← x) P)^{u & v}⟧` is a nested two-layer fuel gate
(outer on `N⟦u⟧`, inner on `N⟦v⟧`), and `P⟦(x!(Q))^{s₂}⟧` is a single
fuel gate on `N⟦s₂⟧`. The combined token lives on `N⟦(u & v) & s₂⟧`.

**Step 1** *(outer Split fires on `N⟦(u & v) & s₂⟧`)*: By Lemma 9.3,
produces `N⟦u & v⟧!(0) ∣ N⟦s₂⟧!(*(@(T⟦T⟧)))`.

**Step 2** *(inner Split fires on `N⟦u & v⟧`)*: The inner Split
`Split(u, v)` and the output `N⟦u & v⟧!(0)` fire via Lemma 9.3,
producing `N⟦u⟧!(0) ∣ N⟦v⟧!(*(@0))`.

**Steps 3–4** *(compound gate for `s₁ = u & v` fires in two sub-steps)*:
By Lemma 9.4 with `M_u = 0` and `M_v = *(@0)`, the nested fuel gate
`P⟦(for(y ← x) P)^{u & v}⟧` consumes `N⟦u⟧!(0)` and `N⟦v⟧!(*(@0))`,
exposing `for(y ← x) P` with residues `*(@0) ∣ *(@(*(@0)))`.

**Step 5** *(atomic gate for `s₂` fires on `N⟦s₂⟧`)*: By
`subst_lift_zero`, the gate `P⟦(x!(Q))^{s₂}⟧` consumes
`N⟦s₂⟧!(*(@(T⟦T⟧)))`, exposing `x!(Q)` with residue
`*(@(*(@(T⟦T⟧))))`.

**Step 6** *(inner COMM fires on `x`)*: After structural rearrangement
(`≡`) to bring `for(y ← x) P` and `x!(Q)` adjacent, the COMM fires:

        ⇝  P{@Q/y} ∣ (*(@0) ∣ *(@(*(@0))) ∣ *(@(*(@(T⟦T⟧)))))

**Compound sub-case** (`s₁` atomic, `s₂ = u & v`). Set
`Ctx = Split(s₁ & (u & v), s₁) ∣ Split(u, v)` (note: the outer Split
decomposes the combined token; the inner Split atomizes the compound
sub-signature). Step 1: outer Split fires. Step 2: inner Split fires on
the `u & v` half. Step 3: `s₁`-gate fires (atomic, one step). Steps 4–5:
`s₂`-gate fires (compound, two steps via Lemma 9.4). Step 6: inner COMM
on `x`. Total: 6 `⇝`-steps.

**Compound sub-case** (both compound: `s₁ = u₁ & v₁`, `s₂ = u₂ & v₂`).
Set `Ctx = Split(u₁ & v₁, u₂ & v₂) ∣ Split(u₁, v₁) ∣ Split(u₂, v₂)`.
Step 1: outer Split fires on `N⟦(u₁ & v₁) & (u₂ & v₂)⟧`. Step 2: left
inner Split fires on `N⟦u₁ & v₁⟧`, producing `N⟦u₁⟧!(0) ∣ N⟦v₁⟧!(...)`.
Step 3: right inner Split fires on `N⟦u₂ & v₂⟧`, producing
`N⟦u₂⟧!(0) ∣ N⟦v₂⟧!(...)`. Steps 4–5: `s₁`-gate fires (compound, two
steps via Lemma 9.4). Steps 6–7: `s₂`-gate fires (compound, two steps
via Lemma 9.4). Step 8: inner COMM on `x`. Total: 8 `⇝`-steps.  ∎

---

> **Lemma 9.5.5** *(May Rule 4 Simulation — Split Processes, Split Tokens; April Rule 5).*
> *For all names `x`, processes `P`, `Q`, atomic signatures `s₁`, `s₂`,
> and tokens `T₁`, `T₂`:*
>
>     S⟦(for(y ← x) P)^{s₁} ∥ (x!(Q))^{s₂} ∥ s₁:T₁ ∥ s₂:T₂⟧
>       ⇝*  W
>
> *where `W ≡ P{@Q/y} ∣ (*(@(T⟦T₁⟧)) ∣ *(@(T⟦T₂⟧)))`.
> `Ctx = 0`. The reduction takes exactly three `⇝`-steps (atomic
> sub-case).*

*Proof.* Unfolding the translations:

        S⟦LHS⟧ = P⟦(for(y ← x) P)^{s₁}⟧ ∣ P⟦(x!(Q))^{s₂}⟧
                   ∣ N⟦s₁⟧!(T⟦T₁⟧) ∣ N⟦s₂⟧!(T⟦T₂⟧)

Since `s₁` and `s₂` are atomic, the fuel gates are single `PInput`s:

        = for(t₁ ← N⟦s₁⟧)((for(y←x) P)↑¹ ∣ *t₁)
            ∣ for(t₂ ← N⟦s₂⟧)((x!(Q))↑¹ ∣ *t₂)
            ∣ N⟦s₁⟧!(T⟦T₁⟧) ∣ N⟦s₂⟧!(T⟦T₂⟧)

No Split is needed because the tokens are already on the correct atomic
channels.

**Step 1** *(s₁-gate fires on `N⟦s₁⟧`)*: By `≡` (associativity and
commutativity of `∣`), rearrange the state to pair the s₁-gate with the
s₁-token:

        (for(t₁ ← N⟦s₁⟧)((for(y←x) P)↑¹ ∣ *t₁) ∣ N⟦s₁⟧!(T⟦T₁⟧))
          ∣ (for(t₂ ← N⟦s₂⟧)((x!(Q))↑¹ ∣ *t₂) ∣ N⟦s₂⟧!(T⟦T₂⟧))

The s₁-gate and the s₁-token form a COMM redex on `N⟦s₁⟧`. By
`subst_lift_zero`, the lifted input process recovers the original. The
dereference `*t₁` becomes `*(@(T⟦T₁⟧))`. The state after Step 1 is:

        (for(y ← x) P ∣ *(@(T⟦T₁⟧)))
          ∣ (for(t₂ ← N⟦s₂⟧)((x!(Q))↑¹ ∣ *t₂) ∣ N⟦s₂⟧!(T⟦T₂⟧))

**Step 2** *(s₂-gate fires on `N⟦s₂⟧`)*: The s₂-gate and the s₂-token
form a COMM redex on `N⟦s₂⟧`. By `subst_lift_zero`, the lifted output
process recovers the original. The dereference `*t₂` becomes
`*(@(T⟦T₂⟧))`. The state after Step 2 is:

        (for(y ← x) P ∣ *(@(T⟦T₁⟧)))  ∣  (x!(Q) ∣ *(@(T⟦T₂⟧)))

**Step 3** *(inner COMM fires on `x`)*: By `≡`, rearrange to bring the
COMM partners adjacent:

        (for(y ← x) P ∣ x!(Q))  ∣  (*(@(T⟦T₁⟧)) ∣ *(@(T⟦T₂⟧)))

The sub-processes `for(y ← x) P` and `x!(Q)` share channel `x`. By the
PAR rule:

        ⇝  P{@Q/y}  ∣  (*(@(T⟦T₁⟧)) ∣ *(@(T⟦T₂⟧)))

The structural rearrangement from Step 3's starting state to the
displayed form before COMM firing is justified by associativity and
commutativity of `∣`. The final witness `W` reached by the three
reduction steps satisfies
`W ≡ P{@Q/y} ∣ (*(@(T⟦T₁⟧)) ∣ *(@(T⟦T₂⟧)))`, with the `≡` arising
from a single application of associativity.

**Compound sub-case** (`s₁ = u & v`, `s₂` atomic). The proof is
structurally analogous to the atomic case — the same three-phase pattern
(gate₁, gate₂, inner COMM) applies — but the compound gate fires in two
sub-steps and requires a Split to atomize its token first. Set
`Ctx = Split(u, v)`.

The token `(u & v):T₁` lives on the compound channel `N⟦u & v⟧`, but the
nested fuel gate `P⟦(for(y ← x) P)^{u & v}⟧` listens on `N⟦u⟧` and
`N⟦v⟧`. The Split bridges this gap.

**Step 1** *(Split fires on `N⟦u & v⟧`)*: By Lemma 9.3,
`Split(u, v) ∣ N⟦u & v⟧!(T⟦T₁⟧) ⇝ N⟦u⟧!(0) ∣ N⟦v⟧!(*(@(T⟦T₁⟧)))`.

**Steps 2–3** *(compound gate for `s₁ = u & v` fires)*: By Lemma 9.4
with `M_u = 0` and `M_v = *(@(T⟦T₁⟧))`, the nested fuel gate consumes
the two atomic tokens in two `⇝`-steps, exposing `for(y ← x) P` with
residues `*(@0) ∣ *(@(*(@(T⟦T₁⟧))))`.

**Step 4** *(atomic gate for `s₂` fires on `N⟦s₂⟧`)*: By
`subst_lift_zero`, the gate `P⟦(x!(Q))^{s₂}⟧` consumes
`N⟦s₂⟧!(T⟦T₂⟧)`, exposing `x!(Q)` with residue `*(@(T⟦T₂⟧))`.

**Step 5** *(inner COMM fires on `x`)*: After structural rearrangement
(`≡`) to bring `for(y ← x) P` and `x!(Q)` adjacent, the COMM fires:

        ⇝  P{@Q/y} ∣ (*(@0) ∣ *(@(*(@(T⟦T₁⟧)))) ∣ *(@(T⟦T₂⟧)))

**Compound sub-case** (`s₁` atomic, `s₂ = u & v`). Set
`Ctx = Split(u, v)`. The token `(u & v):T₂` requires atomization. Step 1:
Split fires on `N⟦u & v⟧`, producing `N⟦u⟧!(0) ∣ N⟦v⟧!(*(@(T⟦T₂⟧)))`.
Step 2: `s₁`-gate fires (atomic, one step via `subst_lift_zero`).
Steps 3–4: `s₂`-gate fires (compound, two steps via Lemma 9.4).
Step 5: inner COMM on `x`. Total: 5 `⇝`-steps.

**Compound sub-case** (both compound: `s₁ = u₁ & v₁`,
`s₂ = u₂ & v₂`). Set `Ctx = Split(u₁, v₁) ∣ Split(u₂, v₂)`. Step 1:
left Split fires on `N⟦u₁ & v₁⟧`, atomizing `(u₁ & v₁):T₁`. Step 2:
right Split fires on `N⟦u₂ & v₂⟧`, atomizing `(u₂ & v₂):T₂`. Steps 3–4:
`s₁`-gate fires (compound, two steps via Lemma 9.4). Steps 5–6:
`s₂`-gate fires (compound, two steps via Lemma 9.4). Step 7: inner COMM
on `x`. Total: 7 `⇝`-steps.  ∎

---

> **Theorem 9.5** *(Contextual Forward Reachability — Generic).*
> *For all systems `S`, `S'`:*
>
>     S ⤳ S'  ⟹  ∃Ctx, W. closed(Ctx) ∧ S⟦S⟧ ∣ Ctx ⇝* W

*Proof.* By induction on the derivation of `S ⤳ S'`.

**Case `ca_rule1`:** Dispatched to `rule1_simulation_generic`, which
case-splits on the signature `s`. When `s` is atomic (`()` or
`hash(σ)`), the context is `Ctx = 0` and the simulation is Lemma 9.5.1
(2 steps, no mediator). When `s = s₁ & s₂`, the context is
`Ctx = Split(s₁, s₂)` and the simulation is Lemma 9.5.3 (4 steps).
Closedness: `closed(0)` is immediate; `closed(Split(s₁, s₂))` follows
from hypothesis H3 via `Split_closed`.

**Case `ca_rule2`:** Dispatched to Lemma 9.5.2. The context is `Ctx = 0`
(tokens already split). Closedness: `closed(0)`.

**Case `ca_rule3`:** Dispatched to Lemma 9.5.3. The context is
`Ctx = Split(s₁, s₂)`. Closedness: `Split_closed`.

**Case `ca_rule4`:** Dispatched to `rule4_simulation_generic`, which
case-splits on the atomicity of `s₁` and `s₂`. When both are atomic, the
simulation is Lemma 9.5.4 with `Ctx = Split(s₁, s₂)`. When one or both
are compound, additional inner `Split` mediators are composed in `Ctx`.
Closedness: `Split_closed` and `closed(P ∣ Q)` from `closed(P)` and
`closed(Q)`.

**Case `ca_rule5`:** Dispatched to `rule5_simulation_generic`, which
case-splits on the atomicity of `s₁` and `s₂`. When both are atomic, the
simulation is Lemma 9.5.5 with `Ctx = 0`. When one or both are compound,
`Ctx` includes `Split` mediators for the compound sides. Closedness:
`closed(0)` or `Split_closed`.

**Case `ca_par_l`:** The step has the form `S₁ ∥ S₂ ⤳ S₁' ∥ S₂` where
`S₁ ⤳ S₁'`. By the induction hypothesis, there exist `Ctx` and `W` with
`closed(Ctx)` and `S⟦S₁⟧ ∣ Ctx ⇝* W`. By compositionality
(`S⟦S₁ ∥ S₂⟧ = S⟦S₁⟧ ∣ S⟦S₂⟧`), the full source is
`S⟦S₁⟧ ∣ S⟦S₂⟧ ∣ Ctx`. Using `rho_reachable_par_l`, the
reachability `S⟦S₁⟧ ∣ Ctx ⇝* W` lifts to
`(S⟦S₁⟧ ∣ Ctx) ∣ S⟦S₂⟧ ⇝* W ∣ S⟦S₂⟧`. A structural rearrangement via
`≡` (associativity and commutativity of `∣`) aligns the source with the
LHS.

**Case `ca_par_r`:** The step has the form `S₁ ∥ S₂ ⤳ S₁ ∥ S₂'` where
`S₂ ⤳ S₂'`. The proof is symmetric to `ca_par_l`: by the induction
hypothesis, `S⟦S₂⟧ ∣ Ctx ⇝* W` for some closed `Ctx` and `W`. By
compositionality, the full source is `S⟦S₁⟧ ∣ S⟦S₂⟧ ∣ Ctx`. Using
`rho_reachable_par_r`, the reachability lifts to
`S⟦S₁⟧ ∣ (S⟦S₂⟧ ∣ Ctx) ⇝* S⟦S₁⟧ ∣ W`. A structural rearrangement via
`≡` aligns the source.  ∎

---

### 9.4 Bisimulation

> **Lemma 9.6** *(Backward Simulation of Stuck Parallel).*
> *For all processes `P` and `W`:*
>
>     W ≡ P ∣ *(@0)  ∧  W ⇝ W'
>     ⟹  ∃P'. P ⇝ P'  ∧  W' ≡ P' ∣ *(@0)

*Proof.* By induction on the derivation of `W ⇝ W'`.

**Case `rs_comm`:** The source is literally `for(y ← x) B ∣ x!(C)` for
some `x`, `B`, `C`. This has `head_count = 2`. But `W ≡ P ∣ *(@0)` has
`head_count = head_count(P) + 1`. By the heads-list permutation theorem
(Section 8.2), the two heads of the rs_comm source must be a permutation
of the heads of `P ∣ *(@0)`. Since `*(@0)` is a `PDeref` (not a
`PInput` or `POutput`), it cannot serve as either the input or output
partner of a COMM. By `count_inputs` / `count_outputs` preservation under
`≡`, the COMM's input and output must both come from the heads of `P`.
The inductive analysis on the heads-list yields `P'` with `P ⇝ P'` and
`W' ≡ P' ∣ *(@0)`.

**Case `rs_par_l`:** `W = A ∣ B` and `A ⇝ A'`, `W' = A' ∣ B`.
By `head_count_se` on `W ≡ P ∣ *(@0)`, we have
`head_count(A) + head_count(B) = head_count(P) + 1`. Since
`rho_step_head_count_ge_two` gives `head_count(A) ≥ 2`, we have
`head_count(B) ≤ head_count(P) - 1`. If `head_count(B) = 0`, then
`B ≡ 0` and `A ≡ P ∣ *(@0)`. Apply the induction hypothesis to `A` to
get `P'`. If `head_count(B) = 1`, then by the heads-list analysis, `B`
is equivalent to `*(@0)` (the unique `PDeref` head), and `A ≡ P`. Then
`A ⇝ A'` gives `P ⇝ A'` (after absorbing the `≡`), and
`W' = A' ∣ B ≡ A' ∣ *(@0)`. Take `P' = A'`.

**Case `rs_par_r`:** `W = B ∣ A`, `A ⇝ A'`, `W' = B ∣ A'`. The proof
is symmetric to `rs_par_l`: by `head_count_se` on `W ≡ P ∣ *(@0)`,
`head_count(A) + head_count(B) = head_count(P) + 1`, and
`head_count(A) ≥ 2`. If `head_count(B) = 0`, then `B ≡ 0` and
`A ≡ P ∣ *(@0)`; apply the induction hypothesis. If `head_count(B) = 1`,
then by the heads-list analysis, `B ≡ *(@0)` and `A ≡ P`, so `A ⇝ A'`
gives `P ⇝ A'`, and `W' = B ∣ A' ≡ *(@0) ∣ A' ≡ A' ∣ *(@0)` by
commutativity. Take `P' = A'`.

**Case `rs_struct`:** `W ≡ W₁`, `W₁ ⇝ W₁'`, `W₁' ≡ W'`. By
composing `W ≡ P ∣ *(@0)` with `W ≡ W₁`, we get
`W₁ ≡ P ∣ *(@0)`. Apply the induction hypothesis to `W₁ ⇝ W₁'` to get
`P'` with `P ⇝ P'` and `W₁' ≡ P' ∣ *(@0)`. Composing with
`W₁' ≡ W'` gives `W' ≡ P' ∣ *(@0)`.  ∎

---

> **Theorem 9.7** *(Post-Gate Bisimulation).*
> *For all processes `P`:*
>
>     (P ∣ *(@0)) ~~ P

*Proof.* We exhibit the relation `R = { (W, P) ∣ W ≡ P ∣ *(@0) }` and
show it is a bisimulation. By definition of `~~`, we must verify two
directions.

**Forward** (`W ⇝ W'` implies `∃P'. P ⇝ P' ∧ (W', P') ∈ R`):
Given `W ⇝ W'` and `W ≡ P ∣ *(@0)`, by Lemma 9.6 there exists `P'`
with `P ⇝ P'` and `W' ≡ P' ∣ *(@0)`. The pair `(W', P')` is in `R` by
definition.

**Backward** (`P ⇝ P'` implies `∃W'. W ⇝ W' ∧ (W', P') ∈ R`):
Take `W' = P' ∣ *(@0)`. Since `W ≡ P ∣ *(@0)`, we apply the STRUCT
rule: `W ≡ P ∣ *(@0)`, then `rs_par_l` on `P ⇝ P'` gives
`P ∣ *(@0) ⇝ P' ∣ *(@0) = W'`, so `W ⇝ W'` via STRUCT. The pair
`(W', P')` is in `R` by `W' ≡ P' ∣ *(@0)` (reflexivity of `≡`).

Since `R` is a bisimulation and `(P ∣ *(@0), P) ∈ R` (by reflexivity of
`≡`), we conclude `(P ∣ *(@0)) ~~ P`.

*Remark.* In the Rocq mechanization, this proof is constructed as a
`CoFixpoint` — a coinductive term that satisfies Rocq's guardedness
condition by placing each recursive invocation immediately under the
`bisim_intro` constructor. See Section 8.1 for details.  ∎

---

> **Lemma 9.8** *(Multi-Stuck Residue Bisimulation).*
> *For all processes `P` and `R` with
> `count_inputs(R) + count_outputs(R) + count_replicates(R) = 0`:*
>
>     (P ∣ R) ~~ P

*Proof.* By structural induction on `R`. The hypothesis
`count_inputs(R) + count_outputs(R) + count_replicates(R) = 0` (denoted
`head_count_inputs_outputs(R) = 0` in the mechanization) ensures `R` has
no input heads, no output heads, and no replicated sub-processes.

**Case `R = 0`:** `P ∣ 0 ≡ P` by the identity axiom. Since `≡`
preserves bisimilarity, `(P ∣ 0) ~~ P`.

**Case `R = for(y ← x) B`:** `count_inputs(R) = 1 ≥ 1`, contradicting
the hypothesis (sum = 0 requires each summand = 0).

**Case `R = x!(B)`:** `count_outputs(R) = 1 ≥ 1`, contradicting the
hypothesis.

**Case `R = R₁ ∣ R₂`:** From the hypothesis, all six individual counts
(`count_inputs(R₁)`, `count_outputs(R₁)`, `count_replicates(R₁)`, and
the same for `R₂`) are zero (since all are non-negative and their sum is
zero). By the induction hypothesis on `R₁`:
`(P ∣ R₁) ~~ P`. By the induction hypothesis on `R₂` (applied with
`P ∣ R₁` in place of `P`):
`((P ∣ R₁) ∣ R₂) ~~ (P ∣ R₁)`. Now:

        P ∣ (R₁ ∣ R₂)  ≡  (P ∣ R₁) ∣ R₂     (by associativity)
                          ~~  P ∣ R₁        (by IH on R₂)
                          ~~  P             (by IH on R₁)

Composing via transitivity of `~~` gives `(P ∣ (R₁ ∣ R₂)) ~~ P`.

**Case `R = *n`:** `count_inputs(*n) = 0`, `count_outputs(*n) = 0`, and
`count_replicates(*n) = 0`. The process `*n` is a `PDeref` — it has no
input or output barbs and cannot participate in any COMM. By Theorem 9.7
(generalized to arbitrary stuck `PDeref` residues via the same
coinductive argument), `(P ∣ *n) ~~ P`.

**Case `R = !R'`:** `count_replicates(!R') = 1 ≥ 1`, contradicting the
hypothesis (sum = 0 requires `count_replicates = 0`).  ∎

---

> **Theorem 9.9** *(Generic Bisimulation).*
> *For all signatures `s` and processes `P`:*
>
>     ∃Ctx, W. closed(Ctx)  ∧  S⟦P^s ∥ s:()⟧ ∣ Ctx ⇝* W  ∧  W ~~ P

*Proof.* By case analysis on `s`.

**Case `s = ()`:** Take `Ctx = 0` and
`W = P ∣ *(@0)`. Closedness: `closed(0)` is immediate.
Reachability: `S⟦P^{()} ∥ ():()⟧ ∣ 0 ≡ S⟦P^{()} ∥ ():()⟧`. The fuel
gate fires in one `⇝`-step (by the COMM rule on channel `N⟦()⟧ = @0`),
and by `subst_lift_zero` the result is `P ∣ *(@0)`.
Bisimilarity: by Theorem 9.7, `(P ∣ *(@0)) ~~ P`.

**Case `s = hash(σ)`:** Identical to the unit case with channel
`N⟦hash(σ)⟧ = @H_σ` instead of `@0`.

**Case `s = s₁ & s₂`:** Take `Ctx = Split(s₁, s₂)` and
`W = P ∣ (*(@0) ∣ *(@(*(@0))))`. Closedness: by `Split_closed` (using
hypothesis H3). Reachability:

1. The Split fires (Lemma 9.3), producing atomic tokens on `N⟦s₁⟧` and
   `N⟦s₂⟧`.
2. The compound gates fire (Lemma 9.4), producing `W`.

This gives `S⟦P^{s₁ & s₂} ∥ (s₁ & s₂):()⟧ ∣ Split(s₁, s₂) ⇝* W` in
three `⇝`-steps. Bisimilarity: the residue
`*(@0) ∣ *(@(*(@0)))` has `count_inputs = 0` and `count_outputs = 0`.
By Lemma 9.8, `(P ∣ (*(@0) ∣ *(@(*(@0))))) ~~ P`.  ∎

---

### 9.5 Per-Step Reverse Simulation

> **Lemma 9.10** *(Channel Size Preservation).*
> *For all signatures `s₁`, `s₂`:*
>
>     N⟦s₁⟧ ≡_N N⟦s₂⟧  ⟹  |s₁| = |s₂|
>
> *where `|s|` denotes `sig_size(s)`.*

*Proof.* By induction on `s₁` with nested case analysis on `s₂`.

Since `N⟦s⟧ = @(proc_of(s))` for all `s`, the hypothesis
`N⟦s₁⟧ ≡_N N⟦s₂⟧` implies `proc_of(s₁) ≡ proc_of(s₂)` (by inversion
on `≡_N` for quoted names). We use `head_count_se` throughout: if
`proc_of(s₁) ≡ proc_of(s₂)`, then
`head_count(proc_of(s₁)) = head_count(proc_of(s₂))`.

The head counts of the underlying processes are:
- `proc_of(()) = 0` → `head_count = 0`
- `proc_of(hash(σ)) = H_σ` → `head_count = 1` (by hypothesis H4)
- `proc_of(s₁ & s₂) = *N⟦s₁⟧ ∣ *N⟦s₂⟧` → `head_count = 2`

**Base cases** (cross-category pairs): The three head counts 0, 1, 2 are
pairwise distinct. Any cross-category pair (e.g., `SUnit` vs. `SHash`,
`SHash` vs. `SAnd`) yields a head-count contradiction. Therefore
`|s₁| = |s₂|` holds vacuously (the hypothesis is false).

**Inductive case** (`s₁ = t₁ & t₂`, `s₂ = u₁ & u₂`): Both sides have
head count 2. By the heads-list permutation theorem,
`[*N⟦t₁⟧, *N⟦t₂⟧]` is perm-equivalent to `[*N⟦u₁⟧, *N⟦u₂⟧]`.
By the two-element permutation lemma, there are two sub-cases:

- *Identity pairing:* `*N⟦t₁⟧ ≡ *N⟦u₁⟧` and `*N⟦t₂⟧ ≡ *N⟦u₂⟧`. By
  `PDeref` injectivity, `N⟦t₁⟧ ≡_N N⟦u₁⟧` and `N⟦t₂⟧ ≡_N N⟦u₂⟧`. By
  the induction hypothesis, `|t₁| = |u₁|` and `|t₂| = |u₂|`. Therefore
  `|s₁| = 1 + |t₁| + |t₂| = 1 + |u₁| + |u₂| = |s₂|`.

- *Swap pairing:* `*N⟦t₁⟧ ≡ *N⟦u₂⟧` and `*N⟦t₂⟧ ≡ *N⟦u₁⟧`. By the
  same reasoning, `|t₁| = |u₂|` and `|t₂| = |u₁|`, so
  `|s₁| = 1 + |t₁| + |t₂| = 1 + |u₂| + |u₁| = |s₂|`.

**Same-category atomic pairs** (`SUnit` vs. `SUnit`, `SHash` vs.
`SHash`): `|s₁| = 1 = |s₂|` immediately.  ∎

---

> **Corollary 9.11** *(Signature Strictness).*
> *For all signatures `s₁`, `s₂`:*
>
>     ¬( N⟦s₁⟧ ≡_N N⟦s₁ & s₂⟧ )

*Proof.* Suppose for contradiction that `N⟦s₁⟧ ≡_N N⟦s₁ & s₂⟧`. By
Lemma 9.10, `|s₁| = |s₁ & s₂| = 1 + |s₁| + |s₂|`. This gives
`0 = 1 + |s₂|`. Since `|s₂| ≥ 1` (every signature has size at least 1),
we have `0 ≥ 2`, a contradiction.  ∎

---

> **Lemma 9.12** *(No-Outputs Irreducibility).*
> *For all processes `R`:*
>
>     count_outputs(R) = 0  ∧  count_replicates(R) = 0  ⟹  ¬(R ⇝ T)  *for any T*

*Proof.* By induction on the derivation of `R ⇝ T`.

**Case `rs_comm`:** The source is `for(y ← x) B ∣ x!(C)`, which has
`count_outputs = 1` (the output `x!(C)`). This contradicts
`count_outputs(R) = 0`.

**Case `rs_par_l`:** `R = A ∣ B` and `A ⇝ A'`. Since
`count_outputs(R) = count_outputs(A) + count_outputs(B) = 0` and both
summands are non-negative, `count_outputs(A) = 0`. Similarly,
`count_replicates(A) = 0` (from `count_replicates(R) = 0`). By the
induction hypothesis, `A` cannot step — contradiction.

**Case `rs_par_r`:** `R = B ∣ A` and `A ⇝ A'`. Since
`count_outputs(R) = count_outputs(B) + count_outputs(A) = 0` and both
summands are non-negative, `count_outputs(A) = 0`. Similarly,
`count_replicates(A) = 0`. By the induction hypothesis, `A` cannot
step — contradiction.

**Case `rs_replicate`:** The source is `!P` for some `P`.
`count_replicates(!P) = 1 ≥ 1`, contradicting `count_replicates(R) = 0`.

**Case `rs_struct`:** `R ≡ R'`, `R' ⇝ T'`, `T' ≡ T`. Since `≡`
preserves both `count_outputs` and `count_replicates`,
`count_outputs(R') = 0` and `count_replicates(R') = 0`. By the induction
hypothesis, `R'` cannot step — contradiction.  ∎

---

> **Lemma 9.13** *(Compound Gate Step Helper).*
> *For all processes `S`, `T` with `S ⇝ T`, and for all processes `P`,
> signatures `s₁`, `s₂`:*
>
>     S ≡ (P⟦P^{s₁ & s₂}⟧ ∣ N⟦s₁ & s₂⟧!(0)) ∣ Split(s₁, s₂)
>     ⟹  T ≡ (P⟦P^{s₁ & s₂}⟧ ∣ N⟦s₁⟧!(0)) ∣ N⟦s₂⟧!(*(@0))

*That is, any single step from the canonical 3-head compound form lands
at the post-split state (up to `≡`).*

*Proof.* By induction on the derivation of `S ⇝ T`. Let
`Canonical = (Gate ∣ TokOut) ∣ SplitP` where:
- `Gate = P⟦P^{s₁ & s₂}⟧` — a `PInput` on channel `N⟦s₁⟧`
- `TokOut = N⟦s₁ & s₂⟧!(0)` — a `POutput` on channel `N⟦s₁ & s₂⟧`
- `SplitP = Split(s₁, s₂)` — a `PInput` on channel `N⟦s₁ & s₂⟧`

Note `head_count(Canonical) = 3`.

**Case `rs_comm`:** The source is `for(y ← x) B ∣ x!(C)` with
`head_count = 2`. But `S ≡ Canonical` implies
`head_count(S) = head_count(Canonical) = 3` (by `head_count_se`). Since
`2 ≠ 3`, this case is impossible.

**Case `rs_par_l`:** `S = A ∣ B`, `A ⇝ A'`, `T = A' ∣ B`. By
`head_count_se`, `head_count(A) + head_count(B) = 3`. By
`rho_step_head_count_ge_two`, `head_count(A) ≥ 2`. Therefore
`head_count(B) ∈ {0, 1}`.

- **Sub-case `head_count(B) = 0`:** Then `B ≡ 0` and `A ≡ Canonical`.
  By the induction hypothesis on `A ⇝ A'`, `A' ≡ PostSplit`. Therefore
  `T = A' ∣ B ≡ A' ∣ 0 ≡ A' ≡ PostSplit`.

- **Sub-case `head_count(B) = 1`:** `B` carries exactly one of the three
  canonical heads. By the heads-list permutation theorem and the
  three-element permutation analysis, there are three sub-sub-cases:

  **(a) `B ≡ Gate`, `A ≡ TokOut ∣ SplitP`:** The pair {`TokOut`,
  `SplitP`} has matching channels (`N⟦s₁ & s₂⟧` on both). By an argument
  parallel to Lemma 9.3 (a `POutput`-`PInput` COMM redex), `A ⇝ A'`
  with `A' ≡ N⟦s₁⟧!(0) ∣ N⟦s₂⟧!(*(@0))`. Then:

        T = A' ∣ B ≡ (N⟦s₁⟧!(0) ∣ N⟦s₂⟧!(*(@0))) ∣ Gate
        ≡ (Gate ∣ N⟦s₁⟧!(0)) ∣ N⟦s₂⟧!(*(@0))     (by commutativity + associativity)
        = PostSplit

  **(b) `B ≡ TokOut`, `A ≡ Gate ∣ SplitP`:** Both `Gate` and `SplitP`
  are `PInput` heads, so `count_outputs(A) = 0`. By Lemma 9.12, `A`
  cannot step — contradicting `A ⇝ A'`.

  **(c) `B ≡ SplitP`, `A ≡ Gate ∣ TokOut`:** `Gate` is a `PInput` on
  `N⟦s₁⟧` and `TokOut` is a `POutput` on `N⟦s₁ & s₂⟧`. For a COMM to
  fire, these channels must be `≡_N`-equivalent. But by Corollary 9.11,
  `¬(N⟦s₁⟧ ≡_N N⟦s₁ & s₂⟧)` — contradiction.

**Case `rs_par_r`:** `S = B ∣ A`, `A ⇝ A'`, `T = B ∣ A'`. The proof is
symmetric to `rs_par_l`. By `head_count_se`,
`head_count(B) + head_count(A) = 3` and `head_count(A) ≥ 2`. The same
case split on `head_count(B) ∈ {0, 1}` applies. When `head_count(B) = 0`,
`B ≡ 0` and `A ≡ Canonical`; the induction hypothesis gives
`A' ≡ PostSplit`, so `T = B ∣ A' ≡ 0 ∣ A' ≡ A' ≡ PostSplit`. When
`head_count(B) = 1`, the heads-split analysis (with `A` and `B` swapped
via commutativity: `PPar A B ≡ PPar B A ≡ Canonical`) yields the same
three sub-cases (a), (b), (c), resolved identically.

**Case `rs_struct`:** `S ≡ S₁`, `S₁ ⇝ T₁`, `T₁ ≡ T`. Composing
`S ≡ Canonical` with `S ≡ S₁` gives `S₁ ≡ Canonical`. By the induction
hypothesis, `T₁ ≡ PostSplit`. Composing with `T₁ ≡ T` gives
`T ≡ PostSplit`.  ∎

---

> **Theorem 9.14** *(Generic Per-Step Reverse).*
> *For all signatures `s`, processes `P`, `Q`:*
>
>     gated_system(P, s) ⇝ Q
>     ⟹  ∃W. Q ⇝* W  ∧  W ≡ gate_final(P, s)

*Proof.* By case analysis on `s`.

**Case `s = ()`:** `gated_system(P, ()) = S⟦P^{()} ∥ ():()⟧`. The fuel
gate is a single `PInput` on `@0` in parallel with `POutput` on `@0`.
By the atomic per-step reverse helper (an argument parallel to Lemma 9.13
but for 2-head canonical forms), any step `Q` from this source satisfies
`Q ≡ P ∣ *(@0) = gate_final(P, ())`. Take `W = Q`, with `Q ⇝* Q` by
reflexivity.

**Case `s = hash(σ)`:** Identical to the unit case with channel
`@H_σ`.

**Case `s = s₁ & s₂`:** `gated_system(P, s₁ & s₂)` includes the Split
mediator. By Lemma 9.13, `Q ≡ PostSplit`. The post-split state reaches
`gate_final(P, s₁ & s₂)` in two additional `⇝`-steps via Lemma 9.4
(the outer and inner compound gates fire). Specifically:

1. Apply `rs_struct` to absorb `Q ≡ PostSplit`, then fire the outer gate.
2. Fire the inner gate.

Take `W = gate_final(P, s₁ & s₂)`, with `Q ⇝* W` by the two-step chain
and `W ≡ W` by reflexivity.  ∎

---

### 9.6 Fuel-Gate Safety

> **Theorem 9.15** *(Fuel Gate Stuck in Isolation).*
> *For all processes `P`, signatures `s`, and processes `R`:*
>
>     ¬( P⟦P^s⟧ ⇝ R )
>
> *A fuel-gated process alone cannot reduce.*

*Proof.* By case analysis on `s`.

**Case `s = ()`:** `P⟦P^{()}⟧ = for(t ← @0)( P↑¹ ∣ *t )`. This is a
single `PInput` prefix. By `PInput_alone_stuck` (a process consisting
solely of a `PInput` has `head_count = 1 < 2` and therefore cannot
step), `P⟦P^{()}⟧` is stuck.

**Case `s = hash(σ)`:** `P⟦P^{hash(σ)}⟧ = for(t ← @H_σ)( P↑¹ ∣ *t )`.
Again a single `PInput` — stuck by the same lemma.

**Case `s = s₁ & s₂`:**
`P⟦P^{s₁ & s₂}⟧ = for(t₁ ← N⟦s₁⟧) for(t₂ ← N⟦s₂⟧)( P↑² ∣ *t₁ ∣ *t₂ )`.
The outermost constructor is `PInput` — stuck by the same lemma.

In all cases, the fuel-gated translation is a `PInput` prefix with no
parallel output partner. Since COMM requires both an input and an output
on the same channel, and a lone `PInput` provides only the input, no
reduction is possible.  ∎

---

### 9.7 Fuel Event Multiset Determinism

A **fuel event** is a pair `(s, t)` recording the signature `s` and token
`t` consumed by a single gate firing. The function `fuel_events(S)`
collects the multiset of all such events latent in a system `S`. The
following three theorems establish that every reduction path through the
cost-accounted calculus consumes a uniquely determined multiset of fuel
events, regardless of the order in which independent redexes fire.

> **Theorem 9.16** *(Fuel Events Step Decomposition).*
> *For all systems `S`, `S'`:*
>
>     S ⤳ S'  ⟹  ∃consumed. consumed ≠ [] ∧
>       Permutation(fuel_events(S), consumed ++ fuel_events(S'))

*Proof.* By induction on the derivation of `S ⤳ S'` (7 cases).

**Case `ca_rule1`:** The step fires a single gate with signature `s` and
token `t`, consuming exactly one fuel event. Set
`consumed = [(s, t)]`. The pre-step fuel events decompose as
`fuel_events(S) = [(s, t)] ++ fuel_events(S')` by definition. Since
`[(s, t)] ≠ []` and `Permutation` is reflexive on this decomposition,
the conclusion holds.

**Case `ca_rule3`:** Same structure as Rule 1 — one compound gate is
stripped, yielding `consumed = [(s, t)]`. The arithmetic is identical.

**Case `ca_rule4`:** Same structure as Rule 1 — one gate is consumed
from a different redex shape, again yielding `consumed = [(s, t)]`.

**Case `ca_rule2`:** The step fires two gates simultaneously, consuming
tokens `t₁` on signature `s₁` and `t₂` on signature `s₂`. Set
`consumed = [(s₁, t₁); (s₂, t₂)]`. The pre-step fuel events satisfy
`fuel_events(S) = [(s₁, t₁); (s₂, t₂)] ++ fuel_events(S')`, but the two
consumed events may not appear at the head of the list. Apply
`Permutation_middle` to rearrange `fuel_events(S)` so that the two
consumed events are grouped at the front. Since `[(s₁, t₁); (s₂, t₂)] ≠ []`,
the conclusion holds.

**Case `ca_rule5`:** Same structure as Rule 2 — two gates are stripped.
Set `consumed = [(s₁, t₁); (s₂, t₂)]` and apply `Permutation_middle`
as above.

**Case `ca_par_l`:** The step has the form `S₁ ∥ S₂ ⤳ S₁' ∥ S₂` where
`S₁ ⤳ S₁'`. By the induction hypothesis, there exists `consumed` with
`consumed ≠ []` and
`Permutation(fuel_events(S₁), consumed ++ fuel_events(S₁'))`. Since
`fuel_events(S₁ ∥ S₂) = fuel_events(S₁) ++ fuel_events(S₂)` and
`fuel_events(S₁' ∥ S₂) = fuel_events(S₁') ++ fuel_events(S₂)`, apply
`Permutation_app_tail` (appending `fuel_events(S₂)` to both sides) and
`app_assoc` to obtain
`Permutation(fuel_events(S₁ ∥ S₂), consumed ++ fuel_events(S₁' ∥ S₂))`.

**Case `ca_par_r`:** Symmetric to `ca_par_l`. The step has the form
`S₁ ∥ S₂ ⤳ S₁ ∥ S₂'` where `S₂ ⤳ S₂'`. By the induction hypothesis
on `S₂`, there exists `consumed` with `consumed ≠ []` and
`Permutation(fuel_events(S₂), consumed ++ fuel_events(S₂'))`. Apply
`Permutation_app_head` (prepending `fuel_events(S₁)` to both sides) and
`app_assoc` to obtain
`Permutation(fuel_events(S₁ ∥ S₂), consumed ++ fuel_events(S₁ ∥ S₂'))`.

This exhausts all constructors of `⤳`.  ∎

---

> **Theorem 9.17** *(Fuel Events Reachable).*
> *For all systems `S`, `S'`:*
>
>     S ⤳* S'  ⟹  ∃consumed.
>       Permutation(fuel_events(S), consumed ++ fuel_events(S'))

*Proof.* By induction on the derivation of `S ⤳* S'`.

**Case `car_refl`:** `S' = S`. Set `consumed = []`. Then
`consumed ++ fuel_events(S') = [] ++ fuel_events(S) = fuel_events(S)`,
and `Permutation` is reflexive.

**Case `car_step`:** There exists an intermediate system `S₂` with
`S ⤳ S₂` and `S₂ ⤳* S'`. By Theorem 9.16, there exists `c₁` with
`Permutation(fuel_events(S), c₁ ++ fuel_events(S₂))`. By the induction
hypothesis, there exists `c₂` with
`Permutation(fuel_events(S₂), c₂ ++ fuel_events(S'))`. Substituting
the second permutation into the first (via `Permutation_app_head` on
`c₁`) and rewriting with `app_assoc`:

        Permutation(fuel_events(S), c₁ ++ (c₂ ++ fuel_events(S')))
        = Permutation(fuel_events(S), (c₁ ++ c₂) ++ fuel_events(S'))

Set `consumed = c₁ ++ c₂`.  ∎

---

> **Theorem 9.18** *(Consumed Events Determined by Endpoints).*
> *For all systems `S`, and lists `consumed₁`, `consumed₂`, `r₁`, `r₂`:*
>
>     Permutation(fuel_events(S), consumed₁ ++ r₁) →
>     Permutation(fuel_events(S), consumed₂ ++ r₂) →
>     Permutation(r₁, r₂) →
>     Permutation(consumed₁, consumed₂)

*Proof.* Pure `Permutation` algebra, requiring no domain-specific
knowledge of the cost-accounted calculus.

From the first two hypotheses, by symmetry and transitivity of
`Permutation`:

        Permutation(consumed₁ ++ r₁, consumed₂ ++ r₂)        ... (*)

From the third hypothesis `Permutation(r₁, r₂)`, apply
`Permutation_app_head` (prepending `consumed₂` to both sides):

        Permutation(consumed₂ ++ r₁, consumed₂ ++ r₂)        ... (**)

Compose `(*)` with the symmetry of `(**)`:

        Permutation(consumed₁ ++ r₁, consumed₂ ++ r₁)

Apply `Permutation_app_inv_r` (cancelling the common suffix `r₁`):

        Permutation(consumed₁, consumed₂)

This is the desired conclusion.  ∎

---

### 9.8 Replication Encoding Support

The theorems of Sections 6.5 and 6.6 close out the proof support
needed for Meredith–Radestock's replication encoding: the reflective
encoding unfolds operationally like a replicator, and every weak
input/output barb of the body propagates to both wrappers. Both facts
are mechanically proven without axioms.

#### 9.8.1 Operational unfold

> **Theorem 9.19** *(`bang_encoding_unfolds`,
> `theories/Replication.v:222`).*
> *For all names `x` and processes `P`:*
>
>     closed_name(x) ∧ closed_proc(P)
>        ⟹  bang_encoding(x, P) ⇝ bang_encoding(x, P) ∣ P

*Proof.* Let `B := D_encoding(x) ∣ P`. By definition,
`bang_encoding(x, P) = x⟨∣B∣⟩ ∣ D_encoding(x)`. Using `se_par_comm`
to put the receiver on the left, we observe that

        D_encoding(x) ∣ x⟨∣B∣⟩
           = for(y ← x){ x⟨∣*y∣⟩ ∣ *y } ∣ x⟨∣B∣⟩

is a COMM redex on channel *x*. The `rs_comm` rule produces

        (x⟨∣*y∣⟩ ∣ *y){@B/y}
           = x⟨∣*(@B)∣⟩ ∣ *(@B)

(substitution distributes through `PPar`; the `x` channel is shifted
under the input-binder and substitution leaves it unchanged because
it is closed by hypothesis). The semantic-substitution rule
`subst_proc_deref_nvar_eq_quote` (R.1 in `RhoSyntax.v`) collapses
`*(@B)` to `B`:

        = x⟨∣B∣⟩ ∣ B
           = x⟨∣D_encoding(x) ∣ P∣⟩ ∣ (D_encoding(x) ∣ P)

Re-associating via `se_par_assoc` and reversing the initial
`se_par_comm`:

        ≡ x⟨∣D_encoding(x) ∣ P∣⟩ ∣ D_encoding(x) ∣ P
           = bang_encoding(x, P) ∣ P

The whole sequence — pre-swap, COMM, post-associate — is packaged as
a single `rs_struct` application around an `rs_comm`. ∎

#### 9.8.2 Forward direction (no axioms)

> **Theorem 9.20** *(`preplicate_bang_encoding_body_barbs_sound`,
> `theories/Replication.v:1448`).*
> *For all `x`, `P`, `y`:*
>
>     closed_name(x) ∧ closed_proc(P)
>     ⟹  ( P ⇓ᵢ y  ⟹  PReplicate P ⇓ᵢ y  ∧  bang_encoding(x, P) ⇓ᵢ y )
>     ∧  ( P ⇓ₒ y  ⟹  PReplicate P ⇓ₒ y  ∧  bang_encoding(x, P) ⇓ₒ y )

*Proof (input case; output case dual).* Unpack `P ⇓ᵢ y` to some `P'`
and `y'` with `P ⇝* P'`, `y ≡ₙ y'`, and `input_barb P' y'`.

**Primitive side.** By `rs_replicate`,
`PReplicate P ⇝ PPar P (PReplicate P)`. Extending the reachability
on the left arm via `rho_reachable_par_l`:

        PReplicate P  ⇝  PPar P (PReplicate P)  ⇝*  PPar P' (PReplicate P)

The barb lifts via `input_barb_par_l`:
`input_barb (PPar P' (PReplicate P)) y'`. Package as
`PReplicate P ⇓ᵢ y`.

**Encoded side.** By Theorem 9.19 (`bang_encoding_unfolds`),
`bang_encoding x P ⇝ PPar (bang_encoding x P) P`. Extending the
reachability on the *right* arm via `rho_reachable_par_r`:

        bang_encoding x P  ⇝  PPar (bang_encoding x P) P
                             ⇝*  PPar (bang_encoding x P) P'

The barb lifts via `input_barb_par_r`. Package as
`bang_encoding x P ⇓ᵢ y`.

Each reachability extension is a single application of
`rho_reachable_par_l` or `rho_reachable_par_r`
(`WeakBarbedEquiv.v:122`, `:132`). **No axiom is used.** ∎

#### 9.8.3 Step inversion preserving the `PReplicate` factor

The reverse direction needs a stability lemma characterizing how a
step interacts with a state that contains a `PReplicate body` factor.

> **Lemma 9.21** *(`step_PPar_PReplicate_inv_se`,
> `theories/Replication.v` Section 14.C).*
>
>     rho_step S R
>        ∧ S ≡ PPar (PReplicate body) P_rest
>     ⟹  ∃P_rest'. R ≡ PPar (PReplicate body) P_rest'

*Proof (indexed induction on `rho_step S R`).* See Section 8.7 for
the technique. The five cases discharge as follows:

- `rs_comm`: discharged by `count_replicates_se` contradiction
  (LHS has `count_replicates = 0`, RHS has `count_replicates ≥ 1`).
- `rs_par_l`: apply `se_par_preplicate_locate` (Section 8.7) to the
  premise; recurse on the arm holding the PReplicate (case (a));
  rebuild directly when the step is on the disjoint arm (case (b)).
- `rs_par_r`: symmetric.
- `rs_struct`: chain `≡`'s via `se_trans`, recurse on the inner step
  with the composed premise; chain the IH's output with the outer
  `≡` via `se_trans` again.
- `rs_replicate`: `head_count` arithmetic forces `P_rest ≡ PNil`;
  apply `se_PReplicate_inj` to collapse `body ≡ P`; rebuild R via
  `se_par_comm` + body-rewriting.

The iterated version:

> **Corollary 9.22** *(`reachable_PPar_PReplicate_inv_se`).*
>
>     rho_reachable S Q
>        ∧ S ≡ PPar (PReplicate body) P_rest
>     ⟹  ∃P_rest'. Q ≡ PPar (PReplicate body) P_rest'

follows by induction on `rho_reachable`, applying Lemma 9.21 at each
`rr_step`.

#### 9.8.4 Closed replication boundary

The replication appendix stops at the axiom-free forward theorem:

> **Theorem 9.23** *(`replication_encoding_forward_barb_sound`,
> `theories/Replication.v:2063`).*
>
>     closed_name(x) ∧ closed_proc(body)
>     ⟹
>       (body ⇓ᵢ y ⟹
>          PReplicate body ⇓ᵢ y ∧ bang_encoding(x, body) ⇓ᵢ y)
>     ∧ (body ⇓ₒ y ⟹
>          PReplicate body ⇓ₒ y ∧ bang_encoding(x, body) ⇓ₒ y)

*Proof.* Immediate from Theorem 9.20
(`preplicate_bang_encoding_body_barbs_sound`). ∎

This boundary is intentional. A projection theorem of the form
`PReplicate body ⇓ y -> body ⇓ y` is stronger than the standard
replication law `!P ~ P | !P`: weak behavior can arise after several
unfolded copies interact, and that behavior need not be attributable to
one isolated copy of `body`. Likewise, the reflective encoding exposes
coordination-channel barbs that are not body behavior. The verified
cost-accounting design needs the operational unfold and the
body-to-wrapper propagation theorem, not a bidirectional wrapper/body
projection.

Beyond the universally-quantified Rocq theorems of Section 9, a
finite-state TLA+ model (Section 10) exhaustively checks every
scheduling interleaving for concrete instances of the cost-accounted
protocol. This provides an independent line of evidence — complementing
the proof by searching the state space — that the definitions themselves
(not only the theorems derived from them) are free of specification
errors.

---

## 10. TLA+ Correctness Model

### 10.1 Overview

The TLA+ model provides finite-state verification of the key properties
that the Rocq mechanization proves for the general case. Rocq establishes
theorems for systems of arbitrary size via structural induction and
coinduction; TLA+ exhaustively checks every reachable state and every
scheduling interleaving for concrete, small instances of the same
protocol. The two approaches are complementary: Rocq yields universal
guarantees, while TLA+ can catch specification bugs that a proof might
miss — for example, errors in the formalization of the operational
semantics, off-by-one mistakes in accounting invariants, or unexpected
deadlocks in mediator interactions. A property that is proven in Rocq,
exhausted by TLC, and accepted by Apalache's independent type checker and
bounded checker is, in practice, very unlikely to have been stated
incorrectly.

The original core consists of the eight TLA+ specifications listed below. The
current directory contains 114 specifications spanning the subsequent native
authority, settlement, replay, merge, and OSLF refinements; its authoritative
safe/unsafe catalog is
[`formal/tlaplus/cost_accounted_rho/README.md`](../../../formal/tlaplus/cost_accounted_rho/README.md).

1. **`CostAccountedRho.tla`** — The atomic fuel-gate protocol:
   processes with atomic signatures acquire fuel tokens via COMM events
   on signature channels. Checks token conservation, cost determinism,
   fuel-gate safety, and liveness. *(79 distinct states, 3 processes,
   3 channels.)*

2. **`CompoundProtocol.tla`** — Extends the model to compound signatures
   (`s₁ & s₂`) with Split mediators, nested two-layer fuel gates, and
   recursive eval dispatch (COMM bodies that spawn child processes).
   Adds Split ordering and inner gate ordering to the invariants of
   `CostAccountedRho`. *(63 distinct states, 4 processes, 6 channels.)*

3. **`FullProtocol.tla`** — The fully generalized model covering shared
   channels (multiple processes competing for the same token), arbitrary
   signature nesting (depth 0, 1, and 2 tested), Join mediators
   (combining atomic tokens into compound tokens — the inverse of
   `Split`), and cascading Splits. Adds gate ordering across arbitrary
   depths, Join accounting, and shared-channel contention.
   *(12,960 distinct states, 7 processes, 12 channels.)*

4. **`EvalScheduling.tla`** — Models the eval-loop scheduling problem
   directly. Compares the internalized model (fixed cost per body) with
   the externalized model (order-dependent cost). Demonstrates that the
   internalized model produces deterministic total cost while the
   externalized model does not. *(16 distinct states, 3 bodies.)*

5. **`RuntimeBudgetReplay.tla`** — Models the bounded Rust
   `RuntimeBudget` admission/replay trace state machine, including OOP
   boundary commitment, canonical permit grants, no-unpaid-work ordering,
   invalid event rejection, trace caps, canonical digest-entry tagging over
   the Rust event descriptor tuple, duplicate event occurrence
   multiplicity, and finalization reads followed by deploy reset.
   *(72 distinct states / 203 generated states, 6 events.)*

6. **`CostAccountingThreats.tla`** — Models replay tampering,
   activation downgrade attempts, unauthorized settlement, cost-invalid
   evidence recording, settlement/fuel separation, complete canonical slash
   candidate scanning, current evidence epochs, parent-pre-state slash
   authorization, ambient-bond rejection, and zero-bond slash no-ops.
   *(7,696 distinct states / 1,056,225 generated states.)*

7. **`CostAccountingSearchFrontier.tla`** — Models the witness
   classification rule used by the search horizon: generated witnesses
   cannot motivate implementation changes until they reproduce on the production
   Rust path or violate a production-path invariant. The model also checks
   the v3 stateful-search metadata discipline: campaign witnesses must name
   operation steps, production-path differentials must name oracle and Rust
   path evidence, exploit cross-products must carry a threat family and
   expected invariant, and source-graph slashing witnesses must carry
   current-evidence and parent-pre-state metadata before terminal
   classification. *(34,167 distinct states / 266,015 generated states.)*

8. **`MergeableChannelAccounting.tla`** — Models the post-slashing-merge
   typed mergeable-channel surface. It checks that `BitmaskOr` diffs replay
   to `previous OR current`, that `IntegerAdd` retains additive round trips,
   that OR merge cannot drop set bits, that non-numeric tagged payloads stay
   outside numeric merge accounting, and that mergeable/slash system metadata
   updates preserve user cost and settlement cost evidence. *(2,656 distinct
   states / 8,992 generated states.)*

`BondIssuanceLifecycle.tla` refines validator funding across two interleaved
lifecycles. It separates genesis allocation, bond custody transfer, active-set
selection, epoch issuance, withdrawal, slash, redemption, and rebond.

The safe instance explores 3,555 distinct states and 12,917 generated states.
Nine unsafe controls reproduce each prohibited subsidy, eligibility, receipt,
generation, or replay behavior.

### 10.2 Module Structure

**`CostAccountedRho.tla`**

Constants:
- `Processes`: set of process identifiers (e.g., `{p1, p2, p3}`)
- `Channels`: set of channel identifiers (e.g., `{ch_a, ch_b, ch_c}`)
- `InitialTokens`: function from processes to natural numbers (initial
  fuel per process)
- `sigChannel`: injective function from processes to channels (each
  process has a unique signature channel)

Variables:
- `fuel`: function from processes to natural numbers (remaining fuel)
- `gateOpen`: function from processes to booleans (fuel gate has fired)
- `commDone`: function from processes to booleans (inner COMM completed)
- `totalConsumed`: natural number (running total of tokens consumed)
- `pendingTokens`: function from channels to natural numbers (token
  messages on channels)
- `schedule`: sequence of process IDs (order of COMM firings so far)

Actions:
- `FuelGateFires(p)`: process `p`'s fuel gate fires, consuming one token
  from `sigChannel[p]`, incrementing `fuel[p]` and `totalConsumed`,
  opening the gate.
- `InnerCommFires(p)`: process `p`'s inner COMM fires (requires gate
  open), marking `commDone[p]`.

**`EvalScheduling.tla`**

Constants:
- `Bodies`: set of body identifiers (e.g., `{b1, b2, b3}`)
- `CostPerToken`: natural number (cost of consuming one fuel token)
- `StorageCostA`: natural number (externalized cost when body stores
  first)
- `StorageCostB`: natural number (externalized cost when body stores
  second, `!= StorageCostA`)

Variables:
- `executed`: set of bodies that have completed execution
- `totalCost`: natural number (internalized-model running cost)
- `extCost`: natural number (externalized-model running cost)
- `orderSoFar`: sequence of bodies (execution-order trace)
- `channelTouches`: natural number (number of bodies that have touched
  the shared channel)

Actions:
- `ExecuteBody(b)`: execute body `b`. Internalized cost increases by
  `CostPerToken`. Externalized cost increases by `StorageCostA` if
  `channelTouches = 0`, else `StorageCostB`.

**`MC.tla`** (model-checking instance for `CostAccountedRho`):

Concrete values: 3 processes (`p1, p2, p3`), 3 channels
(`ch_a, ch_b, ch_c`), each process gets 1 initial token, each process
has a unique signature channel.

**`MCEval.tla`** (model-checking instance for `EvalScheduling`):

Concrete values: 3 bodies (`b1, b2, b3`), `CostPerToken = 1`,
`StorageCostA = 10`, `StorageCostB = 15`.

**`CompoundProtocol.tla`**

Constants:
- `Procs`: set of all process identifiers (atomic + compound + spawned)
- `Channels`: set of channel identifiers
- `AtomicProcs`, `CompoundProcs`: partition of `Procs` by signature type
- `TokensPerProc`: function from processes to natural numbers
- `PrimaryChan`: function from processes to channels (`s₁`-channel or
  only channel)
- `SecondaryChan`: function from compound processes to channels
  (`s₂`-channel)
- `CompoundChan`: function from compound processes to channels (combined
  `s₁ & s₂` channel)
- `SpawnedProcs`: function from processes to subsets of processes
  (models recursive eval)
- `CostPerGate`: natural number (cost per fuel-gate firing)

Variables:
- `tokens`: function from channels to natural numbers (pending token
  messages)
- `outerGateOpen`: function from processes to booleans
- `innerGateOpen`: function from compound processes to booleans
- `splitDone`: function from compound processes to booleans
- `commDone`: function from processes to booleans
- `spawned`: function from processes to booleans (activated by parent's
  COMM body)
- `totalCost`: natural number

Actions:
- `SplitFires(p)`: Split mediator for compound process `p` fires on
  `CompoundChan[p]`, consuming 1 combined token and producing 1 token
  each on `PrimaryChan[p]` and `SecondaryChan[p]`. Zero cost
  (infrastructure).
- `OuterGateFires(p)`: Outer (or only) fuel gate fires on
  `PrimaryChan[p]`. Costs `CostPerGate`. Requires Split done for
  compound processes.
- `InnerGateFires(p)`: Inner fuel gate for compound process `p` fires on
  `SecondaryChan[p]`. Costs `CostPerGate`. Requires outer gate open.
- `InnerCommFires(p)`: Inner COMM fires (requires all gates open).
  Spawns child processes. Zero additional cost.

**`MCCompound.tla`** (model-checking instance for `CompoundProtocol`):

Concrete values: 2 atomic processes (`a1`, `a2`), 1 compound process
(`c1`), 1 spawned child (`child1`). 6 channels. Each process gets 1
token. Process `c1` spawns `child1` on COMM completion (recursive eval).

**`FullProtocol.tla`**

Constants:
- `Procs`: set of all process identifiers (atomic + compound +
  doubly-compound + join sources + join mediator)
- `Channels`: set of channel identifiers (12 in the test instance)
- `NestingDepth`: function from processes to natural numbers
  (0 = atomic, 1 = compound, 2 = doubly-compound)
- `GateChans`: function from processes to sequences of channels (one per
  gate layer; length = `NestingDepth[p] + 1`)
- `SplitIn`, `SplitPrimOut`, `SplitSecOut`: functions defining the
  cascading Split wiring (input channel, primary output, secondary
  output for each Split level)
- `JoinProcs`, `JoinPrimIn`, `JoinSecIn`, `JoinOut`: sets/functions
  defining Join mediator wiring
- `ExpectedTerminalCost`: expected total cost at termination (accounts
  for shared-channel contention where not all processes can fire)
- `CostPerGate`: cost per fuel-gate firing

Variables:
- `tokens`: function from channels to natural numbers (pending token
  messages)
- `gateOpen`: function from processes to sequences of booleans (one per
  gate layer)
- `splitDone`: function from compound processes to sequences of booleans
  (one per Split level)
- `commDone`: function from processes to booleans
- `spawned`: function from processes to booleans
- `joinDone`: function from join mediators to booleans
- `totalCost`: natural number (running total)
- `totalJoinsFired`: natural number (for conservation accounting)

Actions:
- `SplitFires(p, i)`: Level-`i` Split for process `p` fires. Consumes 1
  token from `SplitIn[p][i]`, produces 1 each on `SplitPrimOut[p][i]`
  and `SplitSecOut[p][i]`. Cascading: level `i` requires level `i−1` to
  have fired first. Zero cost (infrastructure).
- `GateFires(p, j)`: Layer-`j` gate for process `p` fires on
  `GateChans[p][j]`. Costs `CostPerGate`. Requires all prerequisite
  Splits and prior gates to have fired.
- `InnerCommFires(p)`: Inner COMM for process `p`. Requires all gates
  open. Zero additional cost.
- `JoinFires(jm)`: Join mediator `jm` fires. Consumes 1 token each from
  `JoinPrimIn[jm]` and `JoinSecIn[jm]`, produces 1 on `JoinOut[jm]`.
  Zero cost (infrastructure, inverse of Split).

**`MCFull.tla`** (model-checking instance for `FullProtocol`):

Concrete values: 7 processes — 2 atomic sharing channel `ch_s`
(`a1`, `a2`), 1 compound depth-1 (`c1`), 1 doubly-compound depth-2
(`d1`), 2 join fuel sources (`js1`, `js2`), 1 join mediator (`jm`). 12
channels. The join mediator combines tokens from `js1` and `js2` into a
compound token that feeds another process's gate. Tests all features
simultaneously: shared channels, cascading Splits, Join mediators,
depth-0/1/2 nesting.

### 10.3 Key Invariants

The following invariants are checked by TLC across all reachable states:

**`CostAccountedRho.tla` invariants:**

| Invariant           | Definition                                                                                        | Meaning                                                                                                          |
|---------------------|---------------------------------------------------------------------------------------------------|------------------------------------------------------------------------------------------------------------------|
| `TypeOK`            | All variables have expected types                                                                 | Type safety                                                                                                      |
| `TokenConservation` | `TokensInSystem = InitialTotal` where `TokensInSystem = SUM(pendingTokens) + totalConsumed`       | Total tokens in system (pending + consumed) equals initial allocation. Tokens are neither created nor destroyed. |
| `NoNegativeFuel`    | `∀ ch ∈ Channels: pendingTokens[ch] ≥ 0`                                                          | No channel ever has negative pending tokens (structural invariant).                                              |
| `FuelGateSafety`    | `∀ p ∈ Processes: commDone[p] ⟹ gateOpen[p]`                                                      | A process can only fire its inner COMM if its fuel gate has opened. No computation without fuel.                 |
| `CostMonotone`      | `totalConsumed' ≥ totalConsumed`                                                                  | Cost never decreases.                                                                                            |
| `CostDeterminism`   | `IsTerminal ⟹ totalConsumed = ExpectedCost` where `ExpectedCost = SUM(min(1, InitialTokens[p]))` | At termination, the total cost is the expected value regardless of scheduling order.                            |

**`CostAccountedRho.tla` temporal properties:**

| Property      | Definition                                          | Meaning                                                            |
|---------------|-----------------------------------------------------|--------------------------------------------------------------------|
| `AllComplete` | `◇(∀ p: InitialTokens[p] > 0 ⟹ commDone[p])`        | Every process with available fuel eventually completes (liveness). |

**`FullProtocol.tla` invariants** (all properties from
`CompoundProtocol`, generalized):

| Invariant           | Definition                                                                           | Meaning                                                                                                                          |
|---------------------|--------------------------------------------------------------------------------------|----------------------------------------------------------------------------------------------------------------------------------|
| `TypeOK`            | All variables have expected types                                                    | Type safety                                                                                                                      |
| `TokenConservation` | `TotalPending + totalCost − TotalSplitsFired + totalJoinsFired = InitialTotal`       | Accounts for both Splits (+1 net token each) and Joins (−1 net token each). Tokens are conserved modulo mediator redistribution. |
| `NoNegativeTokens`  | `∀ ch ∈ Channels: tokens[ch] ≥ 0`                                                    | No channel ever has negative tokens.                                                                                             |
| `FuelGateSafety`    | `∀ p ∈ Procs: commDone[p] ⟹ ∀ j ∈ GateLayers(p): gateOpen[p][j]`                     | A process completes its inner COMM only if ALL of its gate layers have fired.                                                    |
| `GateOrdering`      | `∀ p, j: gateOpen[p][j] ⟹ (j = 1 ∨ gateOpen[p][j−1]) ∧ (∀ i ≤ j−1: splitDone[p][i])` | Gates fire in strict layer order and only after prerequisite Splits.                                                             |
| `SplitOrdering`     | `∀ p, i: splitDone[p][i] ⟹ (i = 1 ∨ splitDone[p][i−1])`                              | Cascading Splits fire in order (level 1 before level 2, etc.).                                                                   |
| `CostDeterminism`   | `IsTerminal ⟹ totalCost = ExpectedTerminalCost`                                      | In every terminal state, cost equals the expected value regardless of scheduling.                                                |

**`FullProtocol.tla` temporal properties:**

| Property      | Definition                                                        | Meaning                                               |
|---------------|-------------------------------------------------------------------|-------------------------------------------------------|
| `AllComplete` | `◇(∀ p ∈ Procs: spawned[p] ∧ TokensPerProc[p] > 0 ⟹ commDone[p])` | Every spawned process with fuel eventually completes. |

**`EvalScheduling.tla` invariants:**

| Invariant                       | Definition                                                  | Meaning                                                                 |
|---------------------------------|-------------------------------------------------------------|-------------------------------------------------------------------------|
| `TypeOK`                        | All variables have expected types                           | Type safety                                                             |
| `InternalizedCostDeterministic` | `AllDone ⟹ totalCost = Cardinality(Bodies) · CostPerToken`  | At termination, internalized cost is exactly `|Bodies| · CostPerToken`. |
| `InternalizedCostBounded`       | `totalCost ≤ Cardinality(Bodies) · CostPerToken`            | Internalized cost never exceeds the maximum.                            |

**`EvalScheduling.tla` temporal properties:**

| Property            | Definition              | Meaning                                    |
|---------------------|-------------------------|--------------------------------------------|
| `AllEventuallyDone` | `◇(executed = Bodies)`  | Every body eventually executes (liveness). |

**`BondIssuanceLifecycle.tla` invariants:**

| Invariant | Meaning |
|-----------|---------|
| `InitialIssuanceOccursOnlyAtGenesis` | Fresh bond and rebond cannot repeat the genesis allocation. |
| `EpochIssuanceRequiresBoundary` | Epoch credit cannot occur outside an epoch boundary. |
| `EpochIssuanceRequiresActiveMembership` | Only an active validator can receive epoch credit. |
| `HaltedValidatorsReceiveNoIssuance` | A halted validator cannot receive epoch credit. |
| `AtMostOneCreditPerValidatorEpoch` | One validator receives at most one configured credit per epoch. |
| `EveryEpochCreditHasReceipt` | Every epoch credit has its exact `(validator, epoch)` receipt. |
| `GenerationChangesOnlyOnSuccessfulBond` | Epoch and lifecycle actions cannot change bond generation. |
| `CustodyConservedModuloAuthorizedIssuance` | Liquid custody plus stake equals base funds plus authorized issuance. |
| `PlayReplayIssuanceAgree` | Play and replay compute identical initial and epoch credits. |

### 10.4 Model Checking Results

**`CostAccountedRho.tla` via `MC.tla`:**

| Metric                      | Value                                                                                |
|-----------------------------|--------------------------------------------------------------------------------------|
| Total states found          | 139                                                                                  |
| Distinct states             | 79                                                                                   |
| Invariants checked          | `TypeOK`, `TokenConservation`, `NoNegativeFuel`, `FuelGateSafety`, `CostDeterminism` |
| Temporal properties checked | `AllComplete`                                                                        |
| Violations found            | **0**                                                                                |
| Deadlocks found             | **0**                                                                                |

**`EvalScheduling.tla` via `MCEval.tla`:**

| Metric                      | Value                                                                |
|-----------------------------|----------------------------------------------------------------------|
| Total states found          | 16                                                                   |
| Distinct states             | 16                                                                   |
| Invariants checked          | `TypeOK`, `InternalizedCostDeterministic`, `InternalizedCostBounded` |
| Temporal properties checked | `AllEventuallyDone`                                                  |
| Violations found            | **0**                                                                |
| Deadlocks found             | **0**                                                                |

**`BondIssuanceLifecycle.tla` via `MC_BondIssuanceLifecycle.tla`:**

| Metric | Value |
|--------|-------|
| Total states generated | 12,917 |
| Distinct states | 3,555 |
| Search depth | 21 |
| Configuration | Two validators, three epochs, two generations, withdrawal, slash, redemption, and rebond |
| Invariants checked | Ten lifecycle, conservation, receipt, and replay invariants |
| Expected-refutation controls | Nine, each bound to one named invariant |
| Violations found in safe model | **0** |

**`CompoundProtocol.tla` via `MCCompound.tla`:**

| Metric                      | Value                                                                                                                                                    |
|-----------------------------|----------------------------------------------------------------------------------------------------------------------------------------------------------|
| Total states found          | 139                                                                                                                                                      |
| Distinct states             | 63                                                                                                                                                       |
| Search depth                | 11                                                                                                                                                       |
| Configuration               | 2 atomic + 1 compound process + 1 spawned child                                                                                                          |
| Features tested             | Split mediator, nested two-layer gates, recursive eval dispatch                                                                                          |
| Invariants checked          | `TypeOK`, `TokenConservation` (with Split redistribution), `NoNegativeTokens`, `FuelGateSafety`, `SplitOrdering`, `InnerGateOrdering`, `CostDeterminism` |
| Temporal properties checked | `AllSpawnedComplete`                                                                                                                                     |
| Violations found            | **0**                                                                                                                                                    |

This model covers the full compound-signature protocol: the Split
mediator fires on the combined channel (1 token in, 2 tokens out), the
outer gate fires on the `s₁`-channel, the inner gate fires on the
`s₂`-channel, and the inner COMM fires. It also models recursive eval:
process `c1`'s COMM body spawns child process `child1` (an atomic
process on its own channel), which then acquires its own fuel and fires
its own COMM. All interleavings of all actions across all 4 processes
are explored, and the terminal cost is verified to be scheduling-
independent.

**`FullProtocol.tla` via `MCFull.tla`:**

| Metric                      | Value                                                                                                                                                        |
|-----------------------------|--------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Total states generated      | 67,609                                                                                                                                                       |
| Distinct states             | 12,960                                                                                                                                                       |
| Search depth                | 22                                                                                                                                                           |
| Configuration               | 7 processes (2 atomic sharing 1 channel, 1 compound depth-1, 1 doubly-compound depth-2, 2 join sources, 1 join mediator), 12 channels                        |
| Features tested             | Shared channels, cascading Splits (depth 1 and 2), Join mediator, arbitrary gate nesting (0/1/2 layers), recursive token flow (Join output feeds gate input) |
| Invariants checked          | `TypeOK`, `TokenConservation` (with Split/Join accounting), `NoNegativeTokens`, `FuelGateSafety`, `GateOrdering`, `SplitOrdering`, `CostDeterminism`         |
| Temporal properties checked | `AllComplete`                                                                                                                                                |
| Violations found            | **0**                                                                                                                                                        |

This is the most comprehensive model. It tests every feature of the
cost-accounted rho calculus protocol simultaneously: shared-channel
contention (processes `a1` and `a2` compete for tokens on the same
channel `ch_s`), cascading Splits (process `d1` at depth 2 requires 2
Splits and 3 gate layers), Join mediators (process `jm` combines tokens
from `js1` and `js2`), and the token conservation invariant accounts for
both Split redistribution (+1 net) and Join recombination (−1 net). All
67,609 states across all possible interleavings satisfy every invariant.

The `EvalScheduling` model also tracks `extCost` (the externalized
model's cost) for observational comparison. In terminal states,
`extCost` varies depending on the execution-order trace `orderSoFar`,
confirming the order-dependence of the externalized model.
Specifically:

- When `b1` executes first: `extCost = StorageCostA + 2 · StorageCostB = 10 + 30 = 40`
- When `b2` executes first: `extCost = StorageCostA + 2 · StorageCostB = 10 + 30 = 40`
- The internalized `totalCost = 3 · 1 = 3` in all terminal states.

In this simplified model with a single shared channel, the externalized
cost happens to be the same in all terminal states because all bodies
interact with the same channel in the same pattern (first touch pays
`StorageCostA`, subsequent touches pay `StorageCostB`). The divergence
manifests in more complex multi-channel scenarios modeled in the Rocq
formalization, where produces and consumes arrive on different channels
with different data sizes.

### 10.5 Rocq ↔ TLA+ Correspondence

Every property checked by TLC has a universally-quantified counterpart
in the Rocq development. The correspondence is maintained by construction:
a TLA+ invariant names a Rocq theorem, and the two evolve together.

| Property                         | Rocq Theorem                             | TLA+ Invariant                  |
|----------------------------------|------------------------------------------|---------------------------------|
| Token conservation (single step) | `token_monotone_step`                    | `TokenConservation`             |
| Token conservation (multi-step)  | `token_monotone_reachable`               | `TokenConservation`             |
| Cost determinism                 | `ca_cost_deterministic`                  | `CostDeterminism`               |
| Full confluence                  | `ca_confluent`                           | (implied by exhaustive search)  |
| Strong normalization             | `ca_strongly_normalizing`                | (implied by finite state space) |
| Fuel-gate safety                 | `fuel_gate_stuck_isolated`               | `FuelGateSafety`                |
| Cost monotonicity                | `token_strictly_decreases`               | `CostMonotone`                  |
| No negative fuel                 | (structural: `token_size ≥ 0`)           | `NoNegativeFuel`                |
| Liveness                         | (not directly modeled)                   | `AllComplete`                   |
| Channel separation               | `fuel_gate_channel_subst_invariant`      | (not modeled)                   |
| Internalized cost deterministic  | (follows from conservation)              | `InternalizedCostDeterministic` |
| Fuel event multiset determinism  | `fuel_events_consumed_perm`              | (not directly modeled)          |
| Step determinism (single-token)  | `ca_step_deterministic`                  | (not modeled)                   |
| Single-token path uniqueness     | `single_token_path_unique`               | (not modeled)                   |
| Bitmask mergeable diff/merge     | `bitmask_diff_merge_round_trip`          | `BitmaskDiffMergeRoundTrip`     |
| IntegerAdd mergeable diff/merge  | `integer_add_diff_merge_round_trip`      | `IntegerAddDiffMergeRoundTrip`  |
| Mergeable cost-boundary isolation | `mergeable_channel_accounting_preserves_user_budget` | `MergeableAccountingPreservesUserCost` |

### 10.6 What TLA+ Proves and Does Not Prove

**What TLA+ proves** (by exhaustive state-space exploration):

For any finite configuration of processes with any mix of atomic
signatures, compound signatures (up to depth 2), shared channels, Split
mediators, Join mediators, and recursive eval — across *every possible
scheduling order* of COMM events — the total phlogiston cost at
termination is identical. Specifically:

- **Cost determinism**: The terminal `totalCost` is a function of the
  initial configuration alone. It does not depend on which process fires
  first, which Split fires before which gate, which of two competing
  processes wins a shared token, or in what order recursive children are
  spawned and fueled. TLC verified this across all 12,960 distinct
  states of the most complex model (7 processes, 12 channels, depth-2
  nesting, Join mediators).

- **Token conservation**: Fuel is never created. Every gate firing
  consumes exactly one token. Splits redistribute (1 → 2) and Joins
  recombine (2 → 1), but the accounting identity
  `pending + consumed − splits + joins = initial` holds in every
  reachable state.

- **Fuel-gate safety**: No process can execute its application-level
  COMM without first consuming fuel through all of its gate layers.
  This is the capability-security guarantee that makes cost accounting
  enforceable.

- **Liveness**: Every process with available fuel eventually completes
  (under fair scheduling). No deadlocks arise from the fuel-gate
  protocol.

**What TLA+ does NOT prove**:

- **Arbitrary system sizes**: TLC checks finite instances exhaustively
  (up to 7 processes, 12 channels, depth 2). It does not prove the
  properties for systems of arbitrary size or arbitrary nesting depth.
  The Rocq formalization provides this generality — Theorem 9.1
  (`token_monotone_step`) and Theorem 9.2 (`token_monotone_reachable`)
  are proven universally for all systems, all signatures, and all token
  allocations.

- **Liveness under unfair scheduling**: The liveness properties assume
  weak fairness (every continuously enabled action eventually fires).
  Under adversarial scheduling (e.g., a validator intentionally
  starving a process), liveness is not guaranteed — but cost determinism
  still holds.

- **Application-level semantics**: The TLA+ model abstracts COMM bodies
  as atomic "done" flags. It does not model the content of COMM bodies
  (the substituted Rholang program), data flow, or application-level
  correctness. These are covered by the contextual reachability and
  bisimulation theorems in the Rocq formalization (Sections 6.1–6.3,
  9.3–9.5).

The Rocq proofs and TLA+ models are complementary: Rocq proves the
properties universally (for all systems of any size), while TLA+
exhaustively checks every interleaving for concrete finite instances —
catching specification bugs that a proof might miss (e.g., off-by-one
errors in the conservation accounting, incorrect preconditions on
actions, or unexpected deadlocks in the Split/Join/gate interaction).

### 10.7 Validator Behavioral Contract (Multi-Prover)

The built-in validator is named by a **behavioral contract** (DR-12): the
obligation set a Cost-Accounted-Rho validator must satisfy, with each
obligation discharged in all three provers — TLA+, Rocq, and Lean. The
contract subtrees **re-export** already-proven, kernel-checked obligations
under contract handles; they do not re-prove. Of the arithmetic
obligations, the validator's funding/zeroing/order-independence clauses are
discharged **deductively by TLAPS** in `formal/tlaplus/validator/Validator.tla`
(five TLAPS-proven theorems), while the state-machine obligations stay
TLC-checked under `RuntimeBudgetReplay.tla` (§10.5).

The contract has four **spec** obligations (S1–S4) and three **platform**
obligations (P1–P3, labeled out-of-spec per DR-12). Each is proven in
Lean and Rocq, and named by a `validator_contract_*` clause in
`formal/rocq/validator/theories/Contract.v` /
`formal/lean/Validator/Contract.lean`:

| ID | Obligation                              | Spec / basis | Rocq obligation (re-exported)                                   | TLA+ / Lean |
|----|-----------------------------------------|--------------|-----------------------------------------------------------------|-------------|
| S1 | Token-presence syntactic validity       | §6.3         | `FuelGateSafety.fuel_gate_rejects_mismatched_token`             | TLA+ token-present rewrite; Lean E3 |
| S2 | Acceptance correctness (`Σ_s ≥ Δ_s`, pre-exec) | §7.6  | `LinearLogicResources.funding_decidable`                        | `admission_decision_schedule_independent`; Lean E2 |
| S3 | Linear no-double-spend / reject-both     | §7.7         | `LinearLogicResources.ll_no_double_spend_single_witness`        | committed-prefix; Lean E2 |
| S4 | For-comprehension = atomic funded txn    | §7.1         | `StepDeterminism.ca_step_deterministic`, `core_token_demand`    | single-COMM fire; Lean E3 |
| P1 | Slash-authorization soundness            | DR-12        | `MainTheorem.main_T9_12_stale_generation_evidence_not_authorized` | `AuthorizedSlashFlow`; Lean E4 |
| P2 | Finalization safety                      | DR-12        | `MainTheorem.main_T10_fork_choice_exclusion`                    | `EquivocationDetector`; Lean E6.5 |
| P3 | Determinism / replay-equivalence         | DR-12        | `StepDeterminism.ca_step_deterministic`                         | `ConsumedAndVerdictScheduleIndependent`; Lean E4 |

S1–S4 originate in the CostAccountedRho development; P1/P2 originate in the
Slashing development. The S2/S3 acceptance obligations (`Σ_s ≥ Δ_s`,
reject-both on the first under-funded deploy) are the proof side of the
per-signature linear-proof admission decided at block assembly (**DR-11**).
DR-31 supplies dependent state-bound evidence when resident continuations make
submitted structure insufficient, while retaining the same funding and
no-double-spend obligations. Every clause inherits "Closed under the global
context" from its single underlying term, so `Print Assumptions
validator_contract_X` reports exactly what the obligation reports
(axiom-free for all seven); the proof gate (§12) re-queries each clause's
assumptions. A custom validator re-discharges S1–S4 + P3 for its own
admission/decision functions and inherits P1/P2 from the fixed Rust
platform shell. The full obligation set, prover assignments, and
custom-validator seam are documented in
[`cost-accounting-impl/workstream-e-validator-contract.md`](cost-accounting-impl/workstream-e-validator-contract.md);
the worked reference artifacts are
`formal/rocq/validator/theories/Contract.v`,
`formal/lean/Validator/Contract.lean`, and
`formal/tlaplus/validator/Validator.tla`.

---

## 11. Module Reference

Sections 11 and 12 provide implementation-level traceability (files,
line-level anchors, paper-to-code correspondence) and the trust base
(hypotheses, kernel, stdlib usage) for the development. Section 13 lists
references.

### 11.1 File Listing

The table below preserves the detailed foundational-module inventory. The
authoritative complete catalog is `_CoqProject`, which currently lists 188
modules. The Scale table in Section 1.6 is computed across that complete list;
the subtotal at the bottom of this table applies only to the foundational
inventory shown here.

| Module                      | Lines      | Theorems | Purpose                                                                                                                                                                                                                                                                            |
|-----------------------------|------------|----------|------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `RhoSyntax.v`               | 855 | 41 | Syntax (incl. `PReplicate`), substitution, structural equivalence, lifting                                                                                                                                                                                                         |
| `StructEquivInversion.v`    | 253        | 7        | Head count, count_inputs, count_outputs, count_derefs, count_replicates                                                                                                                                                                                                            |
| `StructEquivHeads.v`        | 1,470 | 47 | Heads lists, permutation characterization, PInput/POutput/PReplicate injectivity (`only_input`/`only_output`/`only_replicate` family), `list_equiv_app_inv`, `list_equiv_in_transport`, `head_count_zero_se_nil` (Section 8.7)                                                       |
| `RhoReduction.v`            | 442 | 22 | Operational semantics (incl. `rs_replicate`), conflated `barb` + split `input_barb`/`output_barb`/`barb_iff_input_or_output` (§3.6), stuck lemmas                                                                                                                                   |
| `CostAccountedSyntax.v`     | 590 | 25 | Signatures, tokens, systems, size functions                                                                                                                                                                                                                                        |
| `CostAccountedReduction.v`  | 295 | 5 | Five cost-accounted rules, reachability                                                                                                                                                                                                                                            |
| `Translation.v`             | 630 | 26 | N⟦·⟧, T⟦·⟧, P⟦·⟧, S⟦·⟧, Split, Join, PersistentSplit, PersistentJoin                                                                                                                                                                                                              |
| `ChannelSeparation.v`       | 294 | 9 | Signature-channel invariance under subst/lift; `N_tr_is_Quote`                                                                                                                                                                                                                     |
| `TokenConservation.v`       | 1,530 | 45 | Fuel monotonicity (per-step and multi-step), and the G3 (DR-135) owner shares: the compound split of P1 Rules 2 and 3 (`owner_compound_share_exact`, restated for rule S3 by the `ca-canary` merge of 2026-11-25, DR-139: a funded joint wallet pays one part from the vault) and the owner price (`owner_debit_independent_of_client_price`); S3-U and A5 (DR-139): the funded bit from R alone for a listed or unlisted vault (`funded_never_rule_two`, `funded_transferee_needs_vault`, `replay_bit_from_r_matches_play`) |
| `Settlement.v`              | 139        | 8        | Component-wise RevVault reservation, exact debit/refund arithmetic, and no mid-evaluation refund fuel                                                                                                                                                                             |
| `SlashingComposition.v`     | Mechanically counted by the proof gate | Mechanically counted by the proof gate | Composition boundary with the slashing protocol: cost-invalid evidence is observational for user cost, canonical slash candidates require present current evidence and positive canonical pre-state bond, parent pre-state authorization gates slash effects, and slash system effects preserve deploy fuel, settlement inputs, and settlement arithmetic |
| `MergeableChannelAccounting.v` | 333 | 16 | Typed mergeable-channel accounting: `IntegerAdd` additive round trip and widened permutation-invariant total, selection/application agreement, `BitmaskOr` diff/merge round trip, set-like OR folding, merge-type preservation, non-numeric fallback classification, and cost-boundary isolation |
| `BlockHeapLifecycle.v`     | 140        | 8        | Overflow-free concurrent completion cadence, exact default reclamation, interval retained-heap bound, semantic noninterference, and a concrete missing-boundary counterexample |
| `RuntimeBudgetRefinement.v` | 4,334 | 189 | Bounded-memory runtime-budget refinement: consumed/remaining conservation, successful weighted reservation, batched reservations, out-of-phlo boundary commitment, reset-from-token trace clearing, finalization-read cost traces, post-activation trace evidence, zero-event commitments, block/cache authentication, canonical replay-trace equivalence, slash target activation epoch authentication, and replay-payload field sensitivity |
| `UseCaseAdequacy.v`         | 2,030 | 88 | Proof-backed UC-CA traceability theorems over token conservation, unit-token expansion, settlement, slashing composition, canonical slash-candidate authorization, typed mergeable channels, recursive reflection, runtime-budget refinement, finalization-read trace digests, replay payload equivalence, post-activation cost-trace requirements, block/cache authentication, zero-event commitments, and failed/control-path trace boundaries |
| `FuelEventDecomposition.v`  | 287 | 8 | Fuel event multiset determinism                                                                                                                                                                                                                                                    |
| `StrongNormalization.v`     | 130        | 5        | Well-foundedness of `ca_step`; `ca_strongly_normalizing`                                                                                                                                                                                                                           |
| `Confluence.v`              | 483        | 14       | Per-rule determinism, Newman's lemma, full confluence, cost determinism                                                                                                                                                                                                            |
| `StepDeterminism.v`         | 291 | 6 | Single-token determinism; unique reduction path length                                                                                                                                                                                                                             |
| `TranslationFaithfulness.v` | 4,379 | 93 | Contextual forward reachability, fuel-bound soundness, phase-based gate reflection, recursive whole-system backward reflection, per-step reverse, generic dispatcher                                                                                                                |
| `FuelGateSafety.v`          | 433 | 19 | Fuel-gate capability security                                                                                                                                                                                                                                                      |
| `Bisimulation.v`            | 1,308 | 39 | Coinductive bisim, multi-stuck bisim, generic bisim dispatcher                                                                                                                                                                                                                     |
| `WeakBarbedEquiv.v`         | 259        | 17       | Weak barb predicates (`weak_barb_input`, `weak_barb_output`), reachability/≡ₙ-closure, `weak_barbed_equiv_except` hidden-channel equivalence, parallel-congruence lemmas (§6.5, §6.6)                                                                                               |
| `Replication.v`             | 2,071 | 62 | Meredith's reflective encoding (`bang_encoding`, `D_encoding`); `bang_encoding_unfolds` (§6.5 Theorem 9.19); forward barb propagation `preplicate_bang_encoding_body_barbs_sound` (§6.5 Theorem 9.20); step inversion `step_PReplicate_inv_se`, `step_PPar_PReplicate_inv_se` (§8.7 Lemma 9.21); closed forward-boundary theorem `replication_encoding_forward_barb_sound` (§6.6 Theorem 9.23) |
| `MintingInjection.v`        | 571 | 25 | Authenticated protocol minting into canonical SystemVault custody, public-key address injectivity, epoch idempotence, direct fee backing, and exclusion of user-step minting |
| `MintingHalt.v`             | 182 | 8 | A halted (slashed) validator is never minted and never gains supply; redemption is the only path back to funding (`halted_validator_not_minted`, `halted_validator_supply_not_increased`) |
| `BondIssuanceLifecycle.v`   | 409 | 21 | Genesis-only initial allocation, unsubsidized fresh bond and rebond, guarded epoch issuance, generation discipline, custody conservation, duplicate suppression, and play/replay equality |
| `EpochMintAtomicity.v`      | Mechanically counted by the proof gate | Mechanically counted by the proof gate | Whole-close failure identity, exact eligible issuance, zero-amount completion, receipt idempotence, disjoint-validator commutation, deterministic retry, and play/replay equality |
| `MintedEpochRetention.v`    | Mechanically counted by the proof gate | Mechanically counted by the proof gate | Frontier bootstrap, monotonicity, contiguous advancement, gap rejection, exact rollback, restart preservation, lifecycle stability, sibling selection, bounded storage, and replay idempotence |
| `CanonicalRevRedemption.v`  | 149        | 8        | Canonical REV custody disposition for slash, vindication, strictly partial guilt, and burn; every authorized branch conserves the combined liquid, quarantined, bonded, cooperative, and burned ledger |
| `RedemptionCustodyAtomicity.v` | 350     | 11       | Generation-scoped redemption receipts, exact lifecycle restoration, strict partial-guilt rejection, retry idempotence, physical PoS-vault coverage, and pointwise commutation for distinct validators |
| `RedemptionMintResumption.v` | 145 | 11 | Redemption removes only the target's mint halt, never directly credits its SystemVault purse or rewrites the mint ledger, enables one fresh epoch credit, and makes replayed epoch minting idempotent |
| `Exchange.v`                | 280 | 12 | The blessed conserving 1:1 token Exchange (Stage D): per-channel and total token conservation of the swap, requires-both-inputs join, and Exchange-is-a-`ca_step`-not-a-mint |
| `SystemStructEquiv.v`       | 474        | 14       | System-level structural equivalence (`sys_equiv`): parallel-unit law `sse_par_unit`, Appendix-B token-stack decomposition `token_decomp`, and source-level free names `sig_free_names` (Def 3.3 axes; §3.5) |
| `SyntacticSugar.v`          | 196        | 6        | Section 3.8 syntactic sugar at the translation level: uniform-signing and linear-transfer (⊸) defining equations as `proc`-level structural equivalences of the translated images (Option A; ⊸ desugars to nested plain-signature gate layers) |
| `WalletNaming.v`            | 312 | 14 | Canonical SystemVault address injectivity in public-key ownership and domain separation from quarantine and unforgeable funding-slot identities |
| `MultiSignerRefinement.v`   | 530        | 31       | Phase 1.10 multi-signature deploy support: per-deployer Map-in-MVar PoS refinement, single-signer observable equivalence to the legacy contract, and canonical-order FIFO refund-drain conservation |
| `LinearLogicResources.v`    | 1,115 | 57 | Publication-derived linear-resource calculus: mixed unrestricted/linear resource boundary, anti-contraction / anti-weakening, no-double-spend, funding decidability, the runtime `sig_algebra` bridge, and the **cross-group cumulative-demand bound** (`cross_group_draw_le_supply`, `cross_group_admission_sound` — TM-CA-165, the live-ledger generalization of `competing_funding_at_most_one_succeeds`/`admitted_prefix_fits`) |
| `LLIdentities.v`            | 587        | 51       | Phase 2/3 ILLE algebraic identities: multiplicative (tensor/and), additive (plus/with), and exponential (bang/why-not) laws plus Phase 2 Threshold permutation invariance at the reflection layer |
| **Foundational-table subtotal** | **28,276** | **1,068** | |

Theorem counts are `Qed.` + `Defined.` occurrences (the proofs that
contribute kernel-checked terms). Earlier totals listed in this table
used a looser metric that also counted intermediate `Lemma` bodies
inside sections, which differs from the kernel-verified count by a few
per large module.

> **Linear-logic layer.** The compound-signature *authorization* algebra — the
> `sig_algebra` extension to `CostAccountedSyntax.v`, the DILL two-zone fragment
> in `LinearLogicResources.v`, and the channel-layer identities in `LLIdentities.v`
> (the multiplicative unit `1`; tensor/with/plus/bang/why-not/lollipop; and the
> no-double-spend / no-free-weakening guarantees) — is documented in its dedicated
> companion, [*The Linear Logic of Compound Signatures*](cost-accounting-linear-logic.md).

The [operator proof boundaries](cost-accounting-impl/operator-authority-proof-boundaries.md#logical-evidence-and-payable-resources) explain why logical derivations do not automatically establish execution debits.
The restricted payable projection preserves exact atoms and multiplicities without introducing executable additive or exponential funding operators.

### 11.2 Paper-to-Code Traceability

| Paper Section      | Paper Definition              | Rocq Definition                        | File:Line                        |
|--------------------|-------------------------------|----------------------------------------|----------------------------------|
| 2.1 Syntax         | `P`, `Q`, `x`, `y`            | `proc`, `name`                         | `RhoSyntax.v:58`                 |
| 2.3 Struct. equiv. | `≡_S`                         | `struct_equiv`                         | `RhoSyntax.v:719`                |
| 2.4 COMM rule      | `for(y←x)P ∣ x!(Q) ⇝ P{@Q/y}` | `rs_comm`                              | `RhoReduction.v:72`              |
| 2.4 PAR rule       | `P⇝P'` / `P∣Q⇝P'∣Q`           | `rs_par_l`, `rs_par_r`                 | `RhoReduction.v:78`, `RhoReduction.v:83` |
| 2.4 STRUCT rule    | `P≡P'  P'⇝Q'  Q'≡Q` / `P⇝Q`   | `rs_struct`                            | `RhoReduction.v:90`              |
| Def 3.3 Signatures | `s`                           | `sig`                                  | `CostAccountedSyntax.v:93`       |
| Def 3.2 Tokens     | `T`                           | `token`                                | `CostAccountedSyntax.v:114`       |
| 3.1 Systems        | `S`                           | `system`                               | `CostAccountedSyntax.v:136`      |
| 3.6 Five rules     | Rules 1–5                     | `ca_step`                              | `CostAccountedReduction.v:95`    |
| App. A `N⟦·⟧`      | Signatures to names           | `N_tr`                                 | `Translation.v:160`              |
| App. A `K⟦·⟧`      | Token-stack translation (repo `T_tr` = paper `K⟦·⟧`) | `T_tr`            | `Translation.v:182`              |
| App. A `P⟦·⟧`      | Signed processes              | `P_tr`                                 | `Translation.v:230`              |
| App. A `S⟦·⟧`      | System translation            | `S_tr`                                 | `Translation.v:262`              |
| App. A Split       | Splitter mediator (Split/Join infrastructure) | `Split`                | `Translation.v:305`              |
| App. A Join        | Joiner mediator (Split/Join infrastructure)   | `Join`                 | `Translation.v:314`              |
| §4–§5 Verification | Contextual forward reachability | `translation_faithful` / `translation_contextual_reachability` | `TranslationFaithfulness.v:2531` |
| §4–§5 Bisimulation | Behavioral equivalence        | `bisim`                                | `Bisimulation.v:436`             |
| —                  | Generic bisim                 | `translation_strong_bisimilar_generic` | `Bisimulation.v:1250`            |
| —                  | Generic per-step reverse      | `gate_per_step_reverse_generic`        | `TranslationFaithfulness.v:4126` |
| —                  | Phase-based gate reflection   | `backward_reflection_phased_gate`      | `TranslationFaithfulness.v:4217` |
| —                  | Recursive whole-system reflection | `well_reflected_backward_reflection` | `TranslationFaithfulness.v:4342` |
| —                  | Source billing witness        | `billed_step`, `ca_step_billed`        | `TranslationFaithfulness.v:2793` |
| —                  | Token conservation            | `token_monotone_reachable`             | `TokenConservation.v:101`         |
| —                  | Token strict decrease         | `token_strictly_decreases`             | `TokenConservation.v:229`        |
| —                  | Fuel event multiset det.      | `fuel_events_consumed_perm`            | `FuelEventDecomposition.v:199`   |
| —                  | Reduction-length bound        | `ca_max_steps_bound`                   | `StrongNormalization.v:111`      |
| —                  | Strong normalization          | `ca_strongly_normalizing`              | `StrongNormalization.v:95`       |
| —                  | Local confluence (diamond)    | `ca_local_confluence`                  | `Confluence.v:269`               |
| —                  | Newman's lemma (constructive) | `newman`                               | `Confluence.v:364`               |
| —                  | Full confluence of `ca_step`  | `ca_confluent`                         | `Confluence.v:432`               |
| —                  | Normal-form uniqueness        | `ca_normal_form_unique`                | `Confluence.v:449`               |
| —                  | Cost determinism              | `ca_cost_deterministic`                | `Confluence.v:474`               |
| —                  | Step determinism (single-tok) | `ca_step_deterministic`                | `StepDeterminism.v:156`          |
| —                  | Single-token path uniqueness  | `single_token_path_unique`             | `StepDeterminism.v:249`          |
| MR 2005 §3         | Reflective D-encoding         | `D_encoding`                           | `Replication.v:76`               |
| MR 2005 §3         | Reflective bang-encoding      | `bang_encoding`                        | `Replication.v:83`               |
| MR 2005 §3         | One-step operational unfold   | `bang_encoding_unfolds` (Thm 9.19)     | `Replication.v:232`              |
| §3.6 (this doc)    | Split input observable        | `input_barb`                           | `RhoReduction.v:378`             |
| §3.6 (this doc)    | Split output observable       | `output_barb`                          | `RhoReduction.v:384`             |
| §3.6 (this doc)    | Conflated ↔ split barbs       | `barb_iff_input_or_output`             | `RhoReduction.v:391`             |
| §6.5 (this doc)    | Weak input observable         | `weak_barb_input`                      | `WeakBarbedEquiv.v:51`           |
| §6.5 (this doc)    | Weak output observable        | `weak_barb_output`                     | `WeakBarbedEquiv.v:54`           |
| §6.6 (this doc)    | Weak barbed equiv. mod x      | `weak_barbed_equiv_except`             | `WeakBarbedEquiv.v:~165`         |
| §6.5 (this doc)    | Forward barb propagation      | `preplicate_bang_encoding_body_barbs_sound` (Thm 9.20) | `Replication.v:1443` |
| §8.7 (this doc)    | Sole-replicate predicate      | `only_replicate`                       | `StructEquivHeads.v:~1299`       |
| §8.7 (this doc)    | PReplicate injectivity mod ≡  | `se_PReplicate_inj`                    | `StructEquivHeads.v:~1426`       |
| §8.7 (this doc)    | PReplicate head locator       | `se_par_preplicate_locate`             | `Replication.v:~1659`            |
| §8.7 (this doc)    | Step inv. (bare PReplicate)   | `step_PReplicate_inv_se`               | `Replication.v` Section 13       |
| §8.7 (this doc)    | Step inv. (PReplicate + rest) | `step_PPar_PReplicate_inv_se` (Lem 9.21) | `Replication.v` Section 14.C   |
| §6.6 (this doc)    | Closed forward replication boundary | `replication_encoding_forward_barb_sound` (Thm 9.23) | `Replication.v:2059`   |
| post-merge implementation | `BitmaskOr` typed mergeable diff/merge | `bitmask_diff_merge_round_trip` | `MergeableChannelAccounting.v:173` |
| post-merge implementation | `BitmaskOr` fold order independence | `mergeable_channel_bitmask_fold_permutation` | `MergeableChannelAccounting.v:269` |
| post-merge implementation | `IntegerAdd` diff/merge round trip | `integer_add_diff_merge_round_trip` | `MergeableChannelAccounting.v:194` |
| post-merge implementation | `IntegerAdd` widened total is permutation invariant | `integer_diff_total_permutation`, `integer_total_result_permutation` | `MergeableChannelAccounting.v` |
| post-merge implementation | Numeric survivor selection and trie application agree | `integer_selection_application_agree` | `MergeableChannelAccounting.v` |
| post-merge implementation | Merge type and non-numeric fallback | `mergeable_channel_delta_preserves_type`, `non_numeric_channel_not_mergeable_payload_match` | `MergeableChannelAccounting.v:298` |

Rows tagged with "—" in the *Paper Section* column are not stated
in [4]. They split into two groups: the determinism/multiset rows
(`ca_step_deterministic`, `single_token_path_unique`,
`fuel_events_consumed_perm`) *verify* properties of the paper's
algorithm; the SN/confluence/cost-determinism rows
(`ca_strongly_normalizing`, `ca_max_steps_bound`,
`ca_local_confluence`, `newman`, `ca_confluent`,
`ca_normal_form_unique`, `ca_cost_deterministic`) are
proof-original extensions. See [Section 1.5](#15-verified-properties-detail)
for the (a)/(b)/(c)/(d) classification. Rows tagged "MR 2005"
(Meredith–Radestock) are the replication-encoding support additions:
the operational unfold, forward weak-barb propagation, and the
step-inversion infrastructure used to define the verification boundary.

### 11.3 Repo-Local Proof Coverage Matrix

This matrix is the implementation-facing status record for this branch.
It deliberately covers proof artifacts in this repository and records the
obligations the staged `f1r3node-rust` implementation must satisfy. The
external paper remains a read-only input for this phase.

> **Exhaustive property index.** This matrix is organized by *proof artifact*. For the
> spec-property-first view — every `CA-P-###` obligation of both governing `.tex` documents
> (plus related publications) with its assertion modality, covering artifact, and
> COVERED/PARTIAL/GAP/DEFERRED/SCOPE-BOUNDARY/EXCEEDS status — see the conformance catalog
> [`cost-accounting-conformance-properties.md`](./cost-accounting-conformance-properties.md).

**Reading §11.3 after TM-CA-151.** Rows that mechanize a cost-trace
digest / event-count / commitment describe a *digest-inclusive
diagnostic-refinement* level (`rb_full_replay_payload` etc.). Per
TM-CA-151 those quantities are diagnostic and were removed from
production consensus; the production consensus surface is `total_cost`
(clamped to `initial` on OOP) + status + post-state hash. The listed
theorems remain valid at the refinement level and are not claims that
the digest is consensus.

| Claim / design obligation | Repo-local artifact | Status |
|---------------------------|---------------------|--------|
| Rules 1-5 are the source cost semantics | `ca_step` in `CostAccountedReduction.v` | Mechanized |
| Every source step strictly consumes source tokens | `token_consumed_per_step`, `token_strictly_decreases` | Mechanized |
| Cost is independent of reduction order | `ca_confluent`, `ca_cost_deterministic` | Mechanized |
| Single-token systems have one successor path | `ca_step_deterministic`, `single_token_path_unique` | Mechanized |
| Translation has a pure-rho realization for every source step | `translation_faithful` / `translation_contextual_reachability` | Mechanized as contextual reachability |
| Generic witness equals the translated target state | Not the statement of `translation_faithful` | Not claimed; superseded by the `well_reflected` implementation target |
| Canonical translated gate steps reflect to a spent source-token phase | `backward_reflection_phased_gate` | Mechanized for one billable gate across all signature shapes |
| Arbitrary whole-system steps reflect to `ca_step` for the recursive metered implementation target | `well_reflected_backward_reflection` | Mechanized |
| Arbitrary whole-system steps reflect to `ca_step` for the legacy compositional `S_tr` image | Not the selected implementation invariant | Remains unclaimed because `P_tr` can spend an outer gate for an inert body |
| Fuel cannot be synthesized in source reductions | `translation_fuel_bound_soundness`, `no_phantom_fuel` | Mechanized for `ca_reachable` |
| Split/Join do not add source cost | Rules 3/5 consume one source token; Rules 2/4 consume two | Mechanized in source calculus; runtime must bill source-token events, not raw translated COMM count |
| Bounded-memory `TokenBudget` coalesces the nested token stack | `RuntimeBudgetRefinement.v`: `rb_total_remaining_conservation`, `rb_successful_weight_refines_unit_count`, `rb_reserve_oop_commits_limit`, `rb_reset_from_token_conservation` | Implemented as `RuntimeBudget` reset from `SignedProcess::metered(..., Token::Count ...)`; tested against finite unit-token expansion, OOP boundary commitment, reset semantics, and canonical event logs |
| Unmetered work preserves the next metered event identity | `rb_meter_identity_unmetered_reserve_many_preserves_state`, `rb_meter_identity_metered_reserve_uses_next_identity`, `rb_meter_identity_scoped_unmetered_work_preserves_next_metered_identity`, `rb_meter_identity_scoped_unmetered_children_preserve_next_metered_identity` | `MeteredMachine` returns before it allocates a local index or extends an unused source path; the unmetered reservation and child-context tests check the concrete boundary |
| Persistent causal paths refine canonical sequence order | `persistent_path_append_projection`, `persistent_child_path_projection`, `persistent_path_append_allocates_one_node`, `persistent_path_order_refines_sequence_order`, `equal_path_projections_preserve_all_comparisons` | `OperationOrder` uses an immutable causal tree with binary-lifted ancestor indexes; property tests compare equality, sorting, shared-prefix ordering, and append projection with `Vec`; the 32,768-step recursion regression detects the former quadratic retained-path growth and comparison cost |
| Weighted primitive/parser/substitution work is billed consistently | `rb_admitted_success_has_admissible_event`, `rb_zero_weight_admission_rejection_preserves_trace` | Implemented as deterministic positive bounded `BillableTokenEvent` reservations; zero-weight or malformed billable events are rejected before trace or fuel mutation |
| Canonical OOP boundary is schedule-independent | `fuel_events_consumed_perm`, `ca_cost_deterministic` | Mechanized multiset/cost basis; Rust records insufficient-fuel boundaries by canonical source-event descriptor |
| RevVault settlement charges authenticated cost without reintroducing runtime metering | `refund_le_reservation`, `debit_plus_refund_eq_reservation`, `post_evaluation_settlement_no_mint`, `byte_trace_settlement_conserves_rev` | Mechanized as component-wise post-evaluation arithmetic in `Settlement.v` and `VaultBackedByteAccounting.v`; protocol 4 reserves physical authority, canonical transfer bytes, and the fee before evaluation, then burns/transfers realized components and refunds the exact residual |
| Evaluation cannot receive Casper refund fuel mid-run | `evaluation_cannot_receive_refund_fuel`, `evaluation_step_cannot_mint_fuel` | Mechanized by importing token monotonicity into `Settlement.v`; runtime must not mutate deploy balance or copy a process with a larger remaining budget during evaluation |
| Cost-invalid block evidence does not change user deploy cost | `replay_cost_mismatch_sound_for_evidence`, `cost_invalid_block_evidence_does_not_change_user_cost`, `current_cost_evidence_epoch_sound`, `canonical_slash_candidate_requires_current_cost_evidence` | Mechanized in `SlashingComposition.v`; replay-cost mismatch and related present current cost-invalid evidence may feed canonical slashing authorization, but recording the evidence preserves the settlement boundary |
| Typed mergeable channels preserve strategy-specific semantics | `bitmask_diff_merge_round_trip`, `mergeable_channel_bitmask_fold_permutation`, `integer_add_diff_merge_round_trip`, `integer_total_result_permutation`, `integer_selection_application_agree`, `mergeable_channel_delta_preserves_type`, `non_numeric_channel_not_mergeable_payload_match`, `mergeable_channel_accounting_preserves_user_budget` | Mechanized in `MergeableChannelAccounting.v`; implemented by `MergeType::{IntegerAdd, BitmaskOr}`, one widened `aggregate_mergeable_contributions` operation shared by survivor selection and state application, `calculate_num_channel_diff`, `fold_bitmask_or` (with a strict single-value invariant for `IntegerAdd`), and non-numeric fallback to the conflict path |
| Replay-cache fingerprints include replay-relevant event traces | `rb_replay_payload_user_trace_change_detected`, `rb_replay_payload_system_trace_change_detected`, `rb_cost_trace_change_detected`, `rb_full_replay_payload_user_cost_trace_change_detected`, `rb_full_replay_payload_user_cost_trace_event_count_change_detected`, `rb_full_replay_payload_user_cost_trace_present_change_detected`, `rb_full_replay_payload_missing_cost_trace_change_detected`, `rb_replay_cache_key_payload_change_detected`, `rb_trace_entry_deploy_change_detected`, `rb_trace_entry_source_path_change_detected`, `rb_trace_entry_redex_change_detected`, `rb_trace_entry_local_index_change_detected`, `rb_trace_entry_billable_kind_change_detected`, `rb_trace_entry_primitive_descriptor_change_detected`, `rb_trace_entry_weight_change_detected` | Mechanized in `RuntimeBudgetRefinement.v`; implemented by hashing canonicalized user deploy logs, system deploy logs, cost, status, and system deploy data. (Per TM-CA-151 the per-op cost-trace digest/presence/event-count are diagnostic and are NOT hashed into the consensus replay fingerprint; the listed `rb_full_replay_payload_*` lemmas describe a digest-inclusive diagnostic-refinement level.) The abstract trace entry names the concrete Rust digest inputs for that diagnostic level: deploy id, source path, redex id, local index, billable kind, primitive descriptor when the kind is primitive, and weight. |
| Post-activation replay requires cost-trace evidence | `rb_post_activation_cost_trace_commitment_valid`, `rb_empty_cost_trace_commitment_can_be_valid`, `uc_ca_039_post_activation_cost_trace_required`, `uc_ca_046_zero_event_post_activation_trace_commitment` | Mechanized in `RuntimeBudgetRefinement.v` / `UseCaseAdequacy.v`; as a digest-inclusive diagnostic-refinement obligation. Per TM-CA-151 production replay does NOT reject on cost-trace digest presence (consensus = `total_cost` + status + post-state hash); the Rocq model retains "absent commitment ⇒ replay-invalid" and "present zero-event digest is valid" at the refinement level, with legacy non-cost-accounted replay quarantined |
| Block-auth refinement detects cost-trace changes (diagnostic — TM-CA-151) | `rb_block_auth_payload_replay_payload_change_detected`, `uc_ca_047_block_authenticates_cost_trace_payload` | Mechanized in `RuntimeBudgetRefinement.v` / `UseCaseAdequacy.v` at the digest-inclusive diagnostic-refinement level; per TM-CA-151 the per-op cost-trace digest/count are NOT in the signed block-hash preimage — production block authentication covers `total_cost` + status + post-state hash + signature |
| Slashing/refund/replay cross-products authenticate the composed production payload | `slash_system_effect_is_unmetered_for_user_budget`, `slash_after_evaluation_cannot_add_fuel`, `uc_ca_058_refund_cannot_replenish_runtime_fuel`, `post_evaluation_settlement_no_mint`, `rb_replay_cache_key_payload_change_detected`, `rb_full_replay_payload_slash_target_epoch_change_detected` | Mechanized by composing slashing, settlement, and replay-authentication lemmas; implemented by composed Rust hardening tests that mutate user cost trace fields, event logs, slash evidence, target activation epoch, genesis mode, and settlement cost projection in one production-shaped scenario |
| Failed and control-path execution preserve trace boundaries | `rb_oop_trace_survives_boundary`, `rb_oversized_weight_rejection_preserves_trace`, `rb_oversized_source_path_admission_rejection_preserves_trace`, `rb_oversized_primitive_descriptor_admission_rejection_preserves_trace`, `rb_nonbillable_frame_preserves_trace` | Mechanized in `RuntimeBudgetRefinement.v`; implemented by retaining OOP trace evidence across failed-deploy rollback, rejecting oversized weights, source paths, and primitive descriptors before trace mutation, and keeping non-billable control frames out of the (diagnostic) cost trace |
| Slash system deploys preserve user fuel and fee settlement | `slash_preserves_fee_settlement_inputs`, `slash_preserves_settled_amount`, `slash_system_effect_is_unmetered_for_user_budget`, `slash_after_evaluation_cannot_add_fuel`, `parent_pre_state_authorized_slash_preserves_cost_boundary`, `zero_bond_slash_noop_preserves_cost_boundary` | Mechanized in `SlashingComposition.v`; the slashing proof suite remains authoritative for core effect correctness, while this branch proves current-evidence authorization composition with token-cost settlement |
| Fuel channels are not de Bruijn application variables | `ChannelSeparation.v` | Mechanized syntactically |
| Runtime fuel channels are unforgeable and user-disjoint | `Sig`, `SignatureChannel`, `SignedProcess`, `RuntimeBudget` in `f1r3node-rust` | Implemented with `GPrivate` signature channels; tests cover deploy isolation and canonical compound signatures |
| Parallel scheduling preserves final cost | Rocq confluence plus TLA+ `EvalScheduling` | Mechanized/model-checked; Rust implementation must keep deterministic result aggregation |
| Parallel scheduling preserves trace commitments | `uc_ca_051_parallel_trace_and_cost_determinism`, `ca_cost_deterministic`, `rb_cost_trace_event_count_success_and_oop` | Mechanized cost/count basis; Rust tests check repeatable digest commitments (diagnostic stability) under multi-threaded interpreter execution |
| Deploy-envelope algebra cannot collapse capability policy into a scalar quorum | `admission_sig_algebra_valid`, `admission_sig_algebra_scalar_policy_sound`, `admission_sig_algebra_valid_sound`, `admission_sig_algebra_quorum_sound` | Mechanized admission subset; Rust `analyze_funding_algebra` accepts an all-required atom/tensor tree or one top-level atomic-member threshold, rejects capability connectives and all threshold composition, and ignores unused flat compatibility fields when `sig_algebra` is present |

The implementation-facing use-case map is maintained in
[*Cost-Accounted Rho Use-Case Coverage*](cost-accounting-use-cases.md).
It binds these proof obligations to property and integration tests in
`f1r3node-rust` without extending the proof trust base.

The Rust implementation names for the bounded-memory refinement are
`RuntimeBudget` and `MeteredMachine`. They are not additional calculus
constructors: `RuntimeBudget` coalesces the nested token stack into an
atomic consumed-token counter, while `MeteredMachine` supplies the
implementation's source-event descriptors and branch-local metering
context. The refinement obligation is therefore operational: every
successful `MeteredMachine` reservation must correspond to the finite
unit-token expansion covered by the token-count theorems, and every
failed reservation must expose the same canonical source-event
descriptor on every validator.

`MeteredMachine` checks unmetered mode before it allocates a local event
index or extends a source path. Thus, unmetered system work cannot create
a hidden gap in later metered descriptors or retain unused identity paths.

The deterministic reducer stores causal paths in an immutable causal tree.
Each node shares its prefix and stores binary-lifted ancestor indexes. Rocq
proves that persistent append and child construction project to the original
segment sequence. Rocq also proves that the representation keeps all
sequence-order comparisons. Rust property tests compare the concrete tree
equality, sorting, shared-prefix order, and append behavior with `Vec`.

The 32,768-step recursion fixture uses a scoped unmetered budget. It detects the
former quadratic retained-path growth and prefix-comparison cost. The separate
stack-safety branch owns pushdown-automata conversion. Dedicated metering tests
verify event identity, cost, and trace behavior.

`Settlement.v` is intentionally outside the reduction relation. It proves
that post-evaluation RevVault reservation settlement is deterministic and
conservative when realized physical and byte costs are bounded component-wise
by the certified reservation, and it
reuses `token_monotone_reachable` / `token_strictly_decreases` to rule
out any interpretation where Casper refunds or balance edits add fuel
back into an in-flight evaluation. `SlashingComposition.v` sits at the
same boundary. It adopts the slashing-side interface proven in
f1r3node-rust's `analysis/slashing` branch and proves only the
cost-accounting composition facts: current cost-invalid evidence is
observational for deploy cost; canonical candidate selection requires present
current evidence, a current target activation epoch, and positive canonical
pre-state bond; authorization preserves the cost boundary; and slash system
effects preserve user fuel,
fee settlement inputs, and settlement arithmetic. The authenticated trace
obligation is therefore protocol-level: the funding certificate binds the
pre-state, program, reservation identity, physical allocation, byte bound and
allocation, fee allocation and recipient, and byte-tariff schedule. The block
authentication payload binds the processed deploy cost, authority witness,
canonical byte events, replay payload hash, and slash target epoch that fed
settlement and slashing.

---

## 12. Assumptions and Trust Base

### 12.1 Explicit Assumptions (Section Hypotheses)

The formalization is parameterized over one abstract `hash_process`
encoding and three section hypotheses about that encoding. These are
**not axioms in the Rocq kernel** — they become universally quantified
parameters after section discharge, appearing transparently in
`Print Assumptions`.

| # | Parameter / Hypothesis        | Kind                       | Statement                        | Rationale                                                                                                                                                                                                                       |
|---|-------------------------------|----------------------------|----------------------------------|---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| 1 | `hash_process`                | Encoding parameter         | Variable: `list bool → proc`     | The canonical process encoding of a byte string σ. The proof leaves the construction abstract; any concrete instantiation must satisfy hypotheses 2–4 below.                                                                    |
| 2 | `hash_process_injective`      | Cryptographic              | ∀b₁, b₂. H(b₁) = H(b₂) → b₁ = b₂ | **Collision resistance**: distinct byte strings produce distinct processes. Inherited from the cryptographic strength of whatever hash function the encoding is built upon.                                                     |
| 3 | `hash_process_closed`         | Encoding constraint        | ∀bs. closed_proc(H(bs))          | **Closedness**: hash processes contain no free de Bruijn variables. A purely structural property of the encoding — easily satisfied by encoding bytes as ground processes.                                                      |
| 4 | `hash_process_head_count_one` | Encoding constraint        | ∀bs. head_count(H(bs)) = 1       | **Single-head encoding**: the encoded hash sits under exactly one top-level head (e.g., a single `PSend` or `PInput`). This is a structural property of the chosen encoding — *not* a cryptographic claim.                   |

**Per-theorem dependency table.** Below, "Hyp k" means the proof
references entry #k above, including the abstract encoding parameter in
row 1.  "—" means the proof is unconditional and `Print Assumptions`
reports `Closed under the global context`.

| Theorem family                                     | Hyp 1 | Hyp 2 | Hyp 3 | Hyp 4 |
|----------------------------------------------------|-------|-------|-------|-------|
| Contextual forward reachability (`translation_faithful`) | ✓     | ✓     | ✓     | —     |
| Atomic bisimulation                                 | ✓     | ✓     | ✓     | —     |
| Fuel-gate safety (`fuel_gate_stuck_isolated`)       | ✓     | ✓     | ✓     | —     |
| Atomic per-step reverse                             | ✓     | ✓     | ✓     | —     |
| Compound per-step reverse + compound bisim         | ✓     | ✓     | ✓     | ✓     |
| `ca_strongly_normalizing` / `ca_max_steps_bound`    | —     | —     | —     | —     |
| `ca_local_confluence` / `newman` / `ca_confluent`   | —     | —     | —     | —     |
| `ca_normal_form_unique` / `ca_cost_deterministic`   | —     | —     | —     | —     |
| `ca_step_deterministic` / `single_token_path_unique`| —     | —     | —     | —     |
| `token_monotone_step` / `_reachable` / `_strict`    | —     | —     | —     | —     |
| `fuel_events_consumed_perm`                         | —     | —     | —     | —     |
| `ChannelSeparation` results (`N_tr_is_Quote`, …)    | —     | —     | —     | —     |
| `Settlement` results (`debit_plus_refund_eq_reservation`, `post_evaluation_settlement_no_mint`) | — | — | — | — |
| `SlashingComposition` results (`slash_preserves_fee_settlement_inputs`, `slash_after_evaluation_cannot_add_fuel`) | — | — | — | — |

The consensus-critical row block (everything below the divider) is
unconditional: `Print Assumptions ca_cost_deterministic` and
`Print Assumptions ca_step_deterministic` literally print
`Closed under the global context`.

Hypotheses 3 and 4 are *encoding constraints* on the chosen
representation of `hash_process` and are therefore satisfied by
exhibiting any representative that meets them; hypothesis 2 is a
*cryptographic* assumption on the underlying hash. The proof is
agnostic to which representative or which hash function is selected,
so long as the parameter and three conditions hold of the choice. Discharge in any
particular implementation is outside the scope of this article.

### 12.2 Trusted Computing Base

- **Rocq 9.1.1** kernel (the type checker that verifies all proofs);
  the development also typechecks under **Rocq 9.1.0**. Per-rule
  determinism proofs in `Confluence.v` use
  `inversion H; subst; solve_no_substep` — the recursive tactic
  matches inner hypotheses by *shape* rather than by fragile numeric
  auto-names, so minor-version auto-naming shifts are tolerated.
- **Rocq Stdlib** (`Lia`, `Lists.List`, `Sorting.Permutation`)
- The `hash_process` parameter and three section hypotheses listed above (Section 12.1)
- **No** `Admitted`, `admit`, `Conjecture`, `Parameter`, or `Axiom`
  declaration in the theory files. Section-scoped hash assumptions are
  discharged as ordinary theorem parameters by Rocq.

**Trust-base hierarchy** (stronger → weaker):

```
┌─────────────────────────────────────────────────────────────┐
│ Tier 1 — Kernel                                             │
│   Rocq 9.1.1 type-checker; Rocq Stdlib.                     │
│   Universally trusted; any proof inhabits this layer.       │
└─────────────────────────────────────────────────────────────┘
                           │
                           ▼
┌─────────────────────────────────────────────────────────────┐
│ Tier 2 — Section parameters/hypotheses (Section 12.1)       │
│   H1–H4 entries for the `hash_process` encoding.            │
│   Discharged by any concrete hash instantiation that        │
│   satisfies the encoding parameter and three constraints.   │
│   Scope: translation-side theorems only.                    │
└─────────────────────────────────────────────────────────────┘
```

Consensus-critical theorems (the results on which blockchain safety
depends — token conservation, cost determinism, step determinism,
fuel-event multiset determinism, strong normalization, confluence,
fuel-gate safety) inhabit **Tier 1 alone**: they report
`Closed under the global context` under `Print Assumptions`.

### 12.2.1 Proof Hygiene Gate

The repository enforces an axiom-free formalization. The gate
`scripts/check-cost-accounted-rho-proofs.sh` fails if any theory file
contains:

```text
Admitted.
admit.
Conjecture ...
Parameter ...
Axiom ...
```

The same gate imports the headline theories in `rocq repl` and checks
that the implementation-facing theorem set is closed under the expected
context:

```coq
Check translation_faithful.
Check translation_strong_bisimilar_generic.
Check compound_gate_per_step_reverse.
Check backward_reflection_phased_gate.
Check well_reflected_backward_reflection.
Check recursively_metered_backward_reflection.
Check preplicate_bang_encoding_body_barbs_sound.
Check replication_encoding_forward_barb_sound.
Check admission_sig_algebra_valid_sound.
Check admission_sig_algebra_scalar_policy_sound.
Check admission_sig_algebra_quorum_sound.
```

The hash-process assumptions in Section 12.1 remain visible as ordinary
section hypotheses in the theorem statements that need them. They are
not kernel axioms and do not affect the unconditional consensus-critical
theorems.

### 12.3 Scope Boundaries and Design Decisions

The following items are deliberately outside the scope of the current
formalization. For each, we explain *why* it is excluded and *what
existing results already cover* the essential content.

**Executable refinement boundary.** The foundational theorems characterize
the cost-accounted rho calculus and its translation as mathematical objects:
`ca_step`, `S_tr`, and `bisim`. The extended development then proves the
production abstractions used at each executable boundary: normalization,
runtime budgets, signed RSpace events, located-purse admission, physical and
quantitative-byte settlement, atomic SystemVault updates, replay-root
materialization, merge evidence, validator-local publication, multi-shard
framing, and redemption custody. These are semantic refinement contracts, not
verified extraction of the Rust executable. Concrete correspondence is checked
by paired example and property tests, Loom schedules, play/replay differential
tests, and multi-node integration. Completion therefore requires both the
kernel-checked refinement theorems and the executable gates; neither is used as
a substitute for the other.

**Full abstraction.** The formalization proves **strong bisimilarity**
(`~~`) between the translated process and the original for all three
signature shapes (Theorems 9.7, 9.9). Strong bisimilarity is strictly
stronger than barbed bisimulation and, for image-finite processes,
implies barbed congruence [5, Theorem 2.4.36]. The cost-accounted rho
calculus operates over a finitely-branching syntax (no infinite-state
replication in the current model), so all translated processes are
image-finite. Therefore, **strong bisimilarity as proven already implies
full abstraction** for the image-finite fragment. The infinite-state
replication appendix is scoped to the operational unfold and axiom-free
body-to-wrapper weak-barb propagation theorem described in Section 6.6;
it does not claim full abstraction for arbitrary replicated wrappers.

**Persistent infrastructure.** The paper [4, Appendix A] (persistence
remark) notes that Split and Join should be replicated (persistent) in
practice, observing that
the standard rho-calculus encoding of replication via self-reference
through reflection [1] applies directly. This formalization adopts a
**two-lens design**, mechanizing both views:

1. `PReplicate : proc → proc` is retained as a primitive constructor
   with reduction rule `rs_replicate : PReplicate P ⇝ P ∣ PReplicate P`
   (`RhoReduction.v`), structural equivalence congruence
   `se_replicate_cong` (`RhoSyntax.v`), and the auxiliary counting
   function `count_replicates` with preservation lemma
   `count_replicates_se` (`StructEquivInversion.v`). This view matches
   Rholang's runtime semantics: the surface form `contract x(y) = { P }`
   compiles to a persistent-receive node (`Receive { persistent := true }`),
   corresponding directly to `PReplicate (PInput x P)`.

2. The reflective encoding from Meredith-Radestock 2005 §3 is mechanized
   in `theories/Replication.v`. The module defines Meredith's auxiliary
   `D_encoding x ≜ for(y <- x){x⟨|*y|⟩ ∣ *y}` and the bang encoding
   `bang_encoding x P ≜ x⟨|D(x) ∣ P|⟩ ∣ D(x)`, and proves the
   load-bearing operational fact:

   ```
   Theorem bang_encoding_unfolds : forall x P,
     closed_name x -> closed_proc P ->
     rho_step (bang_encoding x P) (PPar (bang_encoding x P) P).
   ```

   One `rs_comm` step of the encoding produces a fresh copy of `P` in
   parallel with the regenerated encoding — exactly the behavior of
   `rs_replicate` step-for-step. The trace relies on the semantic-
   substitution rule of [4, §3.4] (mechanized in R.1 as
   `subst_proc_deref_nvar_eq_quote`): under the substitution
   `{⌜D(x) ∣ P⌝ / y}` the sub-terms `*y` collapse to `D(x) ∣ P`,
   regenerating the sender--receiver pair.

   The `bang_encoding` form (lens 2) is provided to justify the
   paper's §5 Remark at the operational level via
   `bang_encoding_unfolds`, and to prove the body-to-wrapper weak-barb
   propagation theorem (Section 6.6,
   `replication_encoding_forward_barb_sound`). The stronger strong-
   bisimilarity claim `bisim (PReplicate P) (bang_encoding x P)` is
   not a faithful statement in rho calculus: `bang_encoding x P` has
   top-level barbs on the coordination channel *x* that
   `PReplicate P` lacks under the freshness hypothesis. Rho calculus,
   by design (Meredith–Radestock 2005), has no `ν`/`PNew`
   restriction binder — reflection subsumes name restriction as a
   theoretical primitive, eliminating the need for a separate hiding
   construct. Accordingly, the theoretically appropriate equivalence
   in this calculus can be specified as **weak barbed equivalence modulo
   hidden *x***, which formalizes hiding at the equivalence-relation
   level rather than via a syntactic binder. This relation is defined as
   infrastructure, but no headline theorem assumes the bidirectional
   equivalence. All consensus-critical results —
   contextual forward reachability, per-step reverse,
   bisimulation, cost determinism, token conservation, fuel-gate
   safety — continue to use the primitive `PReplicate` constructor
   (lens 1), which is what the Rholang runtime's persistent-receive
   compiles to (`contract x(y) = { P }` →
   `PReplicate (PInput x P)`). None of these results depend on any
   Section 12.2.1 axiom.

The persistent mediators `PersistentSplit` and `PersistentJoin` are
defined as `PReplicate (Split s₁ s₂)` and `PReplicate (Join s₁ s₂)`
respectively, with closedness proofs (`Translation.v`). The
`PReplicate` constructor is treated as an atomic head (like
`PInput`/`POutput`/`PDeref`) with `head_count(PReplicate P) = 1`, and
the `count_replicates` function is used in stuck-process arguments to
dismiss `rs_replicate` cases by contradiction (canonical forms in the
translation have `count_replicates = 0`).

The `Split` and `Join` definitions in `Translation.v` cover the
single-firing case formally (used by Theorems 9.7 and 9.9 to verify
Rules 3, 4, and 5). Persistent variants inherit one-step reduction
behaviour from `PReplicate`'s structural-equivalence congruence.
**No theorem targets a cost for replicated mediators — this is not a
gap but a consequence of the formal definitions.** The cost notion
(`ca_step`) is defined on the cost-accounted system grammar
`SSigned | SToken | SPar`, which contains no `Split` or `Join`
constructor; mediators live exclusively in the translation target
(pure rho calculus) and never appear in a cost-accounted system that
`ca_step` can reduce. They are infrastructure processes, not cost-
accounted primitives. The migration document (§5.8.4) deploys them
with zero phlogiston cost on this basis.

**Dequotation reduction.** The rule `*(@P) ⇝ P` is deliberately excluded
from the operational semantics for three mutually reinforcing reasons:

1. *As a reduction rule* (`rs_dequote`): It would falsify the stuck
   lemmas (`PDeref_stuck`, `deref_no_barb`) that are load-bearing in the
   fuel-gate safety proofs and the per-step reverse simulation. Every
   `PDeref (Quote P)` residue in the post-gate state would become
   reducible, requiring all 260+ inductive proofs to handle a new case
   that fundamentally changes the reduction landscape.

2. *As a structural equivalence axiom* (`se_dequote_quote`): Adding
   `PDeref (Quote P) ≡ P` breaks `head_count_se` (the theorem that head
   count is preserved under `≡`), because `head_count(PDeref (Quote P))`
   = 1 but `head_count(P)` can be any value. Since `head_count_se` is
   the foundation of the heads-list permutation machinery
   (`struct_equiv_heads_perm`, `fh_compound_heads_split`, etc.), this
   would invalidate the entire per-step reverse simulation.

3. *The observational content is already captured.* The post-gate residue
   `*(@0)` is proven to be observationally inert: it has no barbs
   (`deref_no_barb`), it cannot participate in any COMM
   (`backward_sim_par_stuck`), and the parallel composition
   `P ∣ *(@0)` is strongly bisimilar to `P` (`post_gate_bisim`).
   Adding dequotation as a rule would allow `*(@0) ⇝ 0`, but since
   `P ∣ 0 ≡ P` by the identity axiom, the end state is the same —
   the extra reduction step adds no observational information.

In the pure rho calculus of [1], dequotation is part of the substitution
mechanism (it fires during COMM, not as an independent step). The
formalization faithfully follows this design.

**Fuel event multiset determinism.** The commutativity of fuel event
consumption — i.e., the fact that the multiset of consumed fuel events is
determined solely by the start and end states of a reduction path,
independent of the order in which redexes fire — is now a proven property
of the formalization. Theorems 9.16–9.18
(`FuelEventDecomposition.v`) establish that every single step decomposes
the fuel event multiset into a non-empty consumed prefix and a remainder
(Theorem 9.16), that multi-step paths compose these decompositions
(Theorem 9.17), and that whenever two paths share a start state and reach
states with permutation-equivalent residual fuel events, the consumed
event multisets are themselves permutation-equivalent (Theorem 9.18).
Together, these results place fuel event accounting on the same
mechanically verified footing as the rest of the formalization.

**Proofs are modulo structural equivalence `≡`.** Every headline
theorem in this development is stated on terms up to the Rocq
structural equivalence relation `struct_equiv` (`RhoSyntax.v`,
notation `≡`). In particular `ca_cost_deterministic` guarantees that
two terminal states reached from the same start state have the same
`system_token_count` **when those terminal states are related by `≡`
modulo reordering of parallel compositions and identity/associativity
axioms** — it does *not* guarantee agreement on any other notion of
process equality. For the deployed system to inherit this guarantee,
the process canonicalizer used at runtime (RSpace's normalizer) must
respect `≡` equivalence classes:

```
normalize_preserves_struct_equiv :
  forall P Q, P ≡ Q -> normalize P = normalize Q.
```

RSpace is implemented in Rust and is outside the Rocq mechanization
boundary. The implementation boundary discharges this correspondence
behaviorally: structurally equivalent deploy shapes must produce the
same token cost, and compound signature channels are canonicalized
before they are used as runtime fuel channels. Divergence of
`normalize` from `≡` at runtime would break cost determinism in the
deployed system even though the Rocq proofs remain intact, so the Rust
test suite treats this as consensus-critical implementation behavior.

**Threat-model adequacy.** The implementation-aligned threat model is
recorded in
[`cost-accounting-threat-model.md`](cost-accounting-threat-model.md).
The Rocq proof anchors for its security and thread-safety vectors are the
UC-CA-053 through UC-CA-074 theorem families in
`UseCaseAdequacy.v`, with TLA+/Sage/Rust search-frontier models providing
bounded interleaving, objective-frontier, and production regression
coverage for UC-CA-069 through UC-CA-074. Together they cover
trace-domain separation and
multiplicity, post-activation rejection of absent commitments,
unauthorized settlement and budget mutation, low-price and stale
cost-invalid evidence, refund/fuel separation, descriptor sensitivity,
finalization-read trace retention with deploy-reset clearing,
system-mode restoration,
block-authenticated cost fields, threaded OOP boundary ownership, and
external nondeterminism reflected through replay evidence. The latest
hardening anchors distinguish a valid zero-event trace from an invalid
zero-weight billable event, prove invalid billable admission preserves
budget and trace state, bound retained trace slots before mutation, and
add a search-frontier discipline for generated threat witnesses,
producer-routing regression guards, trace-slot linearizability checks,
replay mutation search, multi-deploy settlement search, slashing
composition search, resource-exhaustion search, bounded generative
Rholang term-family search, semantic metamorphic replay, mocked
external-service replay, and RuntimeBudget event-sequence property
testing. The v9 differential corpus/security frontier adds executable
source-corpus semantic replay, grammar-mutation equivalence checks,
production play/replay and parser-error differential oracles, GPT/DALL-E/
TTS/gRPC external-service matrix replay, Casper authenticated-payload and
settlement/slashing security axes, runtime trace interleaving checks, and
a dedicated coverage-adequacy gate. The v10 hybrid fuzz/security frontier
adds fuzz-seed and Kani-bound promotion metadata, lifecycle trace replay,
replay-payload mutation matrices, Casper block-auth composition, mocked
external-service error replay, semantic Rholang corpus mutation, parallel
schedule stress, settlement/refund isolation, slashing isolation, legacy
downgrade quarantine, and a replay-target/promotion-gate adequacy check.
The v11 source-anchored frontier binds each generated witness to current
`f1r3node-rust` file/symbol/line/source-risk metadata, and the v12
production-oracle frontier requires those anchored witnesses to replay
through native RuntimeBudget, metering, parallel-evaluation, Casper replay,
settlement, slashing, and legacy-quarantine Rust oracles before promotion.
The v13 source-semantic frontier composes those anchors and native oracles
into cross-surface obligations for runtime-to-replay trace commitment,
runtime-to-settlement fuel isolation, metering-to-parallel digest stability,
replay-to-slashing authentication, and legacy-to-runtime quarantine.
These v8/v9/v10/v11/v12/v13 search artifacts are
empirical adequacy evidence; any normative counterexample they expose
must still be promoted into the Rocq/TLA+ proof layer before it changes
the formal specification.

**Native four-sort signed-term grammar.** The paper's §3.1 grammar is a
*four-sort mutually-inductive* syntax in which the `for`/`send` continuation
bodies are themselves **signed terms** ("signed terms pervade the syntax",
§1/§3.1; Remark 3.8 requires a received term retain its signature/cost
provenance). The mechanization instead uses a **proc-under-system**
representation (`SSigned : proc → sig → system`, with `PInput`/`POutput` carrying
bare-`proc` bodies; `CostAccountedSyntax.v`, `RhoSyntax.v`) and discharges the
§3.2/§3.5/§3.8 signed-term identities at the **source/translation level**
(Option A, `SyntacticSugar.v`, axiom-free). This is the representation choice
recorded in DR-17. One consequence is visible in the operational model: because a
continuation is a bare `proc` with no seal of its own, `ca_rule4`/`ca_rule5`
(`CostAccountedReduction.v`) re-seal the Rule-4/5 result under the compound
`SAnd s₁ s₂`, where the paper's Rule 4/5 RHS keeps the receiver's seal `s₁`
(uniform signing, §3.8). `Rule45ContinuationAdequacy.v` proves this re-seal is
**cost-benign** — a seal carries no fuel (`system_token_count (SSigned _ _) = 0`),
so the token count (the consensus-metered cost) is identical under either seal —
and the §5 s₀-limit bisimulation collapses the distinction entirely (at s₀ every
signature is equal). The faithful alternative — a native four-sort
mutually-inductive grammar in which continuations retain their own seal, which
dissolves the re-seal outright — is a **scoped representation migration**
(`RhoSyntax` + `CostAccountedSyntax` + `CostAccountedReduction` + every downstream
proof re-mechanized; DR-17 Option B). It is governed by an explicit trigger: it is
undertaken when, and only when, a required result must reason **natively** about a
multi-signature continuation's own seal (rather than its cost, which Option A and
the adequacy theorem already settle). Until that trigger is met, Option A
discharges the paper's defining equations and the adequacy theorem proves the
residual benign. (See DR-17, DR-20.)

**Update — the native grammar is now realized (DR-21).** The Option-B migration
above has been **executed**, triggered by the sibling paper
`continued-gslt-cost-v2.tex` (whose "wrapping by construction" IS this native
grammar). The cost-accounted source is now the four native sorts
(`CASyntax.v` — `caproc`/`caname`/`signed_term`, continuations are signed terms),
with the pure rho `proc` kept as the unchanged translation target (the carrier
split). Natively the Rule-4/5 continuation keeps its own seal, so the `SAnd`
re-seal is **absent** — GAP-2 is dissolved, not merely benign. The central claims
of `continued-gslt-cost-v2` are discharged axiom-free by
`continued_gslt_cost_capstone` (`ContinuedGSLTCapstone.v`): wrapping by
construction (subject reduction / no-leak, `WrappingSubjectReduction.v`), the
Cost monad laws (the two constituent monoids, `SignatureMonoid.v`), GAP-2
dissolution, cost determinism on the funded fragment (`CACostDeterminism.v`), and
the stack modulus (`CAModulus.v`). Native strong normalization is conditional on
the linearly-funded fragment — the consensus-relevant class, since only funded
deploys are admitted (`CAStrongNormalization.v`). The native re-statement of the
translation/bisimulation stack — and the graded-HML adequacy and two adjunctions
that rest on it — continues; the construct-by-construct map is in
[cost-accounting-as-monad-correspondence.md](cost-accounting-as-monad-correspondence.md).

**Implementation-delegated parameters.** Four constructs the paper uses but
deliberately leaves to the implementation. (i) **The hash function** for
crypto-quoting `#P` (§4.2): the paper specifies "a configurable hash function
(SHA-256, Blake2b, …)" and the mechanization parameterizes over it
(`hash_process`, §12.1; the three structural/cryptographic hypotheses on it are
the only non-trivial Section-hypotheses, §11.1; the G-parametric realization is
DR-16). (ii) **Name equality** `≡_N` (§3.4): used in the communication rules to
decide when a send and a receive share a channel, but never defined at its use
site; the implementation realizes it as structural equality of the normalized
quoted process — the runtime correspondence already recorded above
(`normalize_preserves_struct_equiv`). (iii) **The native authority
representation** (§4.6/§4.7): the paper fixes linear token behavior and signature
identity, while production refines persistent custody through SystemVault and
located authority through ordered RSpace stack cells. The mechanization proves
their conservation and domain separation without prescribing an extra in-memory
ledger. (iv) **The funding-key instantiation** (§D2.9). The paper's signature
parameter is abstract over backend `G`, but distinct principals must remain
distinct. `WalletNaming.v` proves canonical SystemVault address injectivity in
the public key, and `funding_sig` preserves the corresponding semantic authority
for located stacks. No formal artifact ties funding to a per-deploy wire
signature. The `deploy_id` continues to derive from the wire signature; it is
on-chain identity, not ownership or funding authority. The strict-compound effective-supply
check the §D2.9 replay recompute performs,
`effectiveΣ_{s₁∘s₂} = Σ_{s₁∘s₂} + min(Σ_{s₁}, Σ_{s₂})`, is the **already-proven
Split/Join algebra** (the `Split`/`Join` mediators + `CAJoinConservation`, App. §4.8.4)
applied at replay — no new proof obligation; the prior wire-sig keying was the
outlier the code corrected to match the model. See
`cost-accounting-impl/d2-9-funding-flow.md` and `wd-d2-acceptance-gate.md` §D2.9.

**§D2.9-R2 (TM-CA-166) — no-weakening closure correction (code-to-model, no model
change).** A red-team found `effective_supply_with` additionally credited a *single*
component with the compound pool (`effective[s₁] = Σ_{s₁} + Σ_{s₁∘s₂}`), but the
settlement's single-sig draw can only reach `Σ_{s₁}` — a static **weakening** credit
the model already forbids (`CAJoinConservation.join_no_weakening`, axiom-free:
`s₁∘s₂` carries strictly more signature atoms than `s₁`, so it cannot be discharged
as `s₁` alone). The over-credit was a *code-only outlier* present in no
`.v`/`.tla`/`.sage`/`.tex`; the code now drops it (a single component passes through
at its raw balance `effective[s₁] = Σ_{s₁}`), so `effective_supply_with` MATCHES the
model — again a code-to-model correction, **no model change**. Latent today (genesis
seeds only per-pubkey wallets ⇒ `Σ_compound = 0`).

**TM-CA-165 — cross-group cumulative-demand bound (FV ADDITIONS, no existing proof
invalidated).** The gate's admission decision + the replay re-verification now run a
LIVE cross-group residual ledger so two DISTINCT cosigner sets sharing a component
wallet cannot jointly over-draw it (linearity, no contraction). Verified full-stack
by ADDING (not changing): Rocq `cross_group_draw_le_supply` +
`cross_group_admission_sound` in `LinearLogicResources.v` (axiom-free, generalizing
`competing_funding_at_most_one_succeeds`/`admitted_prefix_fits`); TLA+
`Inv_CrossGroupAdmissionBounded` + `Inv_SecondGroupDrawMatchesDemand` in
`CompoundSettlement.tla` (its `AdmitGate` now threads the shared residual; TLC PASS);
a Sage cross-group admission sweep (12,605 traces, 0 sound + 0 necessity violations).
No EXISTING proof is invalidated — the additions strengthen the funding-soundness
layer. See `cost-accounting-impl/d2-9-funding-flow.md` §4, `wd-d2-acceptance-gate.md`
§D2.2, threat-model TM-CA-165/166, and DR-28. Each delegation is intentional in the
paper; the implementation's choice is consistent with every behavioral law the paper
does fix. (See DR-20.)

---

## 13. References

[1] L. G. Meredith and M. Radestock, "A reflective higher-order
    calculus," *Electronic Notes in Theoretical Computer Science*,
    vol. 141, no. 5, pp. 49–67, 2005.
    [doi:10.1016/j.entcs.2005.05.016](https://doi.org/10.1016/j.entcs.2005.05.016)

[2] R. Milner, *Communicating and Mobile Systems: the π-Calculus*,
    Cambridge University Press, 1999. ISBN 978-0-521-65869-0.

[3] L. G. Meredith *et al.*, "Rholang Specification," F1R3FLY.io /
    RChain Cooperative, 2017–2026.

[4] L. G. Meredith, "Cost-Accounted Rho Calculus: A Spectral Decomposition
    of Phlogiston," F1R3FLY.io, May 2026.

[5] D. Sangiorgi and D. Walker, *The π-Calculus: A Theory of Mobile
    Processes*, Cambridge University Press, 2001.
    [doi:10.1017/9781316134924](https://doi.org/10.1017/9781316134924)

[6] The Rocq Development Team, "The Rocq Prover Reference Manual,"
    Version 9.1.1, INRIA, 2025.
    [https://rocq-prover.org/doc/](https://rocq-prover.org/doc/)

---

## Appendix A — Atomic COMM accounting refinement

The calculus execution-cost unit is one successful atomic RSpace COMM. A send
or receive introduction that does not match consumes zero such execution units;
protocol 4 still charges its separate quantitative byte footprint. A binary
match costs one execution unit, and a join costs one regardless of join arity.
This is the direct runtime realization of the token-gated COMM transition in
the publication; reducer entry, task scheduling, and failed candidate probes
are not semantic reductions and therefore cannot be execution-cost units.

Transport residency accounting is a separate host-safety refinement. Its
global service semaphore bounds generated protobuf decoding before reservation;
checked startup arithmetic composes that decoder envelope with atomic
byte/item reservations for compressed wire buffers, decoded payloads, queues,
fanout, and cancellation. These bounds do not debit a RevVault purse or enter
a block's replay evidence. Economic quantitative-byte accounting begins
only at the authenticated, canonical RSpace operations described below and is
recomputed identically during replay. A transport rejection therefore delays
or prevents admission of a payload; it cannot partially charge a process or
create a validator-specific semantic cost. The complete host-memory boundary
and its handoff to byte-bounded Casper admission are specified in the
transport-resource contract on the Casper completion branch.

### A.1 Refinement boundary

RSpace calls the cost observer after it has selected and locked a complete
match, but before it writes the COMM event log or mutates tuplespace state. The
observer receives the complete consume and produce identities, repetition
metadata, and deterministic match structure. It derives one stable COMM
identity and reserves one unit from the deployment authority.

The transition has two outcomes:

- reservation succeeds, after which the one COMM is logged and applied;
- reservation fails, in which case the event log, tuplespace root, cost
  counter, and authority balance are unchanged.

The same observer contract is installed in play and replay. Runtime and replay
therefore observe the same semantic event rather than attempting to reconstruct
cost from reducer-local execution paths.

### A.2 Identity and concurrency contract

The stable COMM identity is derived from the matched consume and produce
hashes, their persistent flags, and canonical match metadata. It excludes
Tokio task order, reducer source paths, redex identifiers, probe order, and
local indices. Producer-triggered and consumer-triggered discovery of the same
match yield the same identity.

RSpace's match lock is the linearization point. Exactly one observer call can
authorize a particular state transition, and no post-hoc reconciliation is
needed to manufacture agreement from schedule-dependent attempts. Persistent
continuations may participate in more than one distinct COMM, but each
successful contraction has its own stable state transition and costs exactly
one.

Diagnostic `RuntimeBudget` events remain available for non-COMM primitives and
telemetry. Their scheduler-local fields are not consensus identity. Production
COMM accounting enters that budget only through the atomic RSpace observer.

### A.3 Structural proof, exact evidence, and settlement

`delta_sigma` counts potential communication introductions in the closed,
non-persistent submitted term. That count is a conservative finite upper bound,
not an event-for-event replay oracle. Persistent input/output and unresolved
dequotation make the structural result unprovable because authenticated RSpace
state can contribute additional matches.

Production admission therefore executes the canonical candidate sequence from
the authenticated merged root under finite authority-derived capacities. The
retained evidence binds the authority root, pre-state, post-state, complete
cosigned envelope, exact successful-COMM cost, status, causal event log, and
block context. Replay verifies that evidence from the same pre-state, and
settlement debits the exact realized cost plus the deterministic fee.

No user deployment runs with an effectively unbounded budget. Exhaustion is a
normal non-certifiable candidate outcome and cannot commit partial RSpace state.
Local inability to replay authenticated history is a local validation fault,
not slash evidence against a remote validator.

### A.4 Cross-layer proof obligations

| Layer | Artifact | Obligation |
| --- | --- | --- |
| TLA+ | `AtomicCommAccounting.tla` | unmatched introductions consume zero calculus execution units; binary and join COMMs each contribute one such unit; producer/consumer trigger order and validator schedule do not change that projection |
| TLA+ | `AtomicCommRejection.tla` | observer rejection preserves cost, event log, and state atomically |
| TLA+ | `MCAtomicCommAccountingIntroductionUnsafe.tla` | assigning a COMM execution unit to introductions violates the calculus projection; protocol-4 quantitative introduction bytes are modeled separately |
| TLA+ | `VaultBackedByteAccounting.tla` | canonical introduction and COMM byte tariffs, distinct execution and physical-authority quantities, fixed RevVault reservation, top-up isolation, settlement, and replay agree; eight unsafe controls exercise the excluded defects |
| TLA+ | `AccountingScopeLifetime.tla` | accounting remains active while any overlapping evaluation owns a scope; the unsafe boolean control demonstrates premature deactivation |
| TLA+ | `deterministic_parallel_reduction/DeterministicParallelReduction.tla` | complete-frontier commitment, canonical conflicting order, transitive channel/join/authority components, retained disjoint parallelism, causal terminal state, and quiescent checkpointing; five controls isolate arrival, order, checkpoint, global-serialization, and shared-purse defects |
| TLA+ | `deterministic_parallel_reduction/ReductionDriverLifecycle.tla` | each complete frontier has one driver; the driver releases ownership before result delivery starts a new frontier |
| TLA+ | `deterministic_parallel_reduction/SingleParticipantFastPath.tla` | direct execution starts only with one live participant and refines the scheduled singleton result |
| TLA+ | `deterministic_parallel_reduction/EvaluationBoundary.tla` | structured cancellation aborts child tasks before the evaluation permit allows a checkpoint |
| TLA+ | `ConcurrentEvaluationTransactionIsolation.tla` | independently scheduled parser, capture, reset, execution, checkpoint, validation, crash, restart, acceptance, and rejection transitions preserve transaction-local roots and evidence; eight unsafe controls isolate cross-transaction authority and rollback defects |
| TLA+ | `StateBoundAdmission.tla` | exact state-bound evidence, finite capacity, replay, and settlement agree |
| TLA+ | `StateBoundValidatorConvergence.tla` | independent validators agree across arrival and reducer schedules |
| TLA+ | `MultiShardResourceIsolation.tla` | concurrent top-up, charge, stale retry, crash, root publication, and shared-worker schedules preserve every foreign shard frame, per-shard conservation, root ownership, and unique bounded worker ownership |
| TLA+ | `ParallelValidatorConsensus.tla` | independent validator replay, support delivery, crash/restart, and floor promotion use explicit local roots, exact certificates, and atomic state publication |
| TLA+ / Apalache | `OslfLocatedTyping.tla` plus five unsafe configurations | separating surfaces, exact modal spend/post-state, local sufficiency, and authenticated funding hold; contraction, weakening, aliasing, upper-bound-as-exact, and candidate-credit alternatives each violate their named invariant |
| Rocq | `AtomicCommAccounting.v` | atomic COMM cost is trigger-symmetric, join-arity independent, and rejection preserving |
| Rocq | `RuntimeAuthorityScope.v` | Unit has zero demand, is neutral under nesting, and either overlapping-scope exit order retains the remaining owner |
| Rocq | `DeterministicParallelReduction.v` | disjoint operations commute, compound authority overlap is order-independent, canonical conflicting execution has one result, direct singleton execution refines scheduled execution, causal path segments are monotone, and structured cancellation preserves checkpoint exclusion |
| Rocq | `EvaluationTransactionIsolation.v` and `MultiShardConcurrency.v` | failure projections are transaction-atomic; arbitrary shard/action traces frame foreign state, conserve each shard, preserve exact semantic-ledger, recorded-root, and charge updates, and retain bounded unique workers |
| Rust production refinement | `casper/tests/util/rholang/multi_shard_runtime_isolation_test.rs` | independently stored `RuntimeManager` and SystemVault instances retain distinct roots and balances under concurrent mint, burn, underfunded rejection, and top-up even for the same public purse address |
| Rocq | `EndToEndAuthority.v` | authority, evidence, replay, and exact settlement compose without minting or double debit |
| Rocq | `ParallelValidatorConsensus.v` | sound local replay refines state-preserving eligibility; distinct validator promotions commute; every point update preserves global consistency; equal candidates publish equal roots and effects |
| Rocq | `CAOSLFSpatialModal.v` and `GSLTOSLFCapstone.v` | finite located formulas are decidable; exact use and post-state are sound; linearity forbids weakening/contraction; conservative sufficiency is sound; local proofs compose |
| Rust | `rspace++/tests/comm_observer_tests.rs` | observer placement, one-call behavior, stable identity, join charging, and rollback |
| Rust / Loom | `concurrent_rspace_architecture_repro_spec.rs`, RSpace ordered-log tests, and `loom_deterministic_reduction_frontier.rs` (retired by DR-132 with the scheduler) | exact roots and logs for competing sends/receives, joins, persistence, peek, guards, ACI permutations, play/replay, reversed log arrival, soft-checkpoint reversion, metadata updates, compound authorities, cancellation, and every bounded submit schedule |
| Rust | `accounting/oslf.rs` plus Rholang accounting suites | example and property tests connect generic formulas, native structural bounds, authenticated supply, exact runtime matches, and disjoint surface composition |

The safe models and proofs are promotion gates. The introduction-charging model
is retained as an expected-refutation control so the original validator-cost
divergence cannot be normalized into the specification.

Accounting-scope presence is not protocol activation, a feature switch, or an
A/B-testing artifact. It records whether the current reducer work belongs to a
deploy evaluation whose payer authority must be attached to future RSpace
participants. User play and replay always use that same path. Bootstrap and
direct reducer construction have no deploy payer; absent authority there is the
canonical erasure of `Unit`, whose demand and funding sets are empty. Explicit
signed regions remain consensus-visible in every execution context. The scope
lifetime is reference-counted because asynchronous evaluations may overlap;
the TLA+ boolean negative control proves that a single shared boolean is
incorrect when one owner exits before another.

### A.5 Failure cascade closed by this refinement

The earlier producer/consumer cost mismatch caused honest validators to reject
blocks after replay. Those rejections then produced missing merge entries,
unknown roots, false invalid-transaction classifications, unauthorized slash
deploys, negative fault tolerance, stalled finality, and eventually resource
ceiling failures. Atomic COMM accounting removes the primary mismatch. Local
replay faults remain explicitly non-slashable, so missing local history cannot
create a second consensus cascade.

## Appendix B — State-bound dependent admission refinement

### B.1 The missing refinement premise

The original end-to-end model represented `CostReservation` as an input that
already bounded every `ExecutionChoice`. That is a valid theorem premise, but
the Rust producer instantiated it with a structural count of the submitted
`Par`. Persistent RSpace continuations are authenticated state, not submitted
syntax. A registry send can therefore have structural count 9 and realized cost
123 without contradicting any theorem in the old abstraction: the
implementation had failed to establish the theorem's premise.

DR-31 closes the abstraction boundary by modeling proof production itself. Let
$`S_0`$ be the authenticated merged root, $`D_1,\ldots,D_n`$ the canonical
deployment sequence, $`C_i`$ the authority-derived finite capacity, and
$`S_i`$ the post-state after $`D_i`$. A state-bound certificate contains:

```math
E_i=(D_i,S_{i-1},S_i,\kappa_i),
\qquad 0\leq\kappa_i\leq C_i.
```

The verifier requires $`S_0`$ to equal the authority pre-state, adjacent roots
to agree, complete cosigned envelopes to match byte-for-byte, and every proof
evaluation to complete without capacity exhaustion. Funding then requires the
live residual ledger to cover $`\kappa_i+f_i`$. Removing a candidate changes
later states, so evidence is recomputed until the retained set is unchanged.

### B.2 Cross-tool proof obligations

The verification suite uses TLC, Apalache, Rocq, and SageMath as complementary tools.
TLC exhausts bounded interleavings;
Apalache independently type-checks and symbolically searches selected safe and
unsafe models; Rocq proves unbounded algebraic laws; SageMath cross-checks finite
arithmetic. Licensed Wolfram exploration is deliberately not a duplicate
settlement proof: it is reserved for symbolic parameter regions, recurrences,
graph enumeration, and eventually calibrated Pareto analysis over the exact
formulas and Rust measurements. Any correctness discovery must be promoted into
the authoritative layers and a production regression. The default gates never
acquire a Wolfram license. The proof obligations divide as follows:

| Layer | Artifact | Obligation |
| --- | --- | --- |
| Protocol concurrency | `StateBoundAdmission.tla` | Completed bounded play before admission; finite-capacity funding; single-play evidence commitment; constrained replay equality; schedule-invariant cost; exact settlement; eventual done-or-rejected |
| Independent-validator convergence | `StateBoundValidatorConvergence.tla` | Arrival-order normalization; certificate-constrained replay across reducer schedules; authenticated root/block-context binding; exact certificate reproduction; agreement of every accepted validator; eventual accept-or-reject |
| Required counterexamples | `StateBoundAdmission{Structural,Drift,Exhaustion}Unsafe.cfg` | Structural ambient undercount, duplicate unconstrained play, and exhausted admission each violate the intended invariant |
| Distributed required counterexamples | `StateBoundValidatorConvergence{Context,Order,Schedule}Unsafe.cfg` | Unbound certificate context, unchecked arrival order, and accepting a scheduler-local trace instead of the certified witness violate context integrity, canonical ordering, or exact reproduction |
| Unbounded arithmetic and lists | `EndToEndAuthority.v` | Capacity iff funding, exhaustion non-certifiability, certificate-funded commit, root-chain continuity, funded admitted lists, exact settlement conservation |
| Finite arithmetic cross-check | `settlement_model.sage` | Fixed-point termination in at most $`n+1`$ passes, admitted/rejected disjointness, capacity completion, exact cost-plus-fee funding |
| Licensed optimization exploration | `formal/wolfram/cost_accounted_rho/reservation_admission_regions.wl` | Correctness-constrained reservation-policy comparison, path-correlation headroom, priced resource envelopes, exact reserve minimization, and maximum capital-feasible parallel admission |
| Concrete refinement | Rust example, property, and integration tests | Resident-continuation cost, root/envelope substitution, exact boundary, commit/replay equality, registry/vault/bridge/slashing/merge behavior |

The TLA+ safe instance explores 162 distinct states. The three negative controls
must produce counterexamples; a clean exit without the named violation is a
failed regression check. Rocq proof output must report `Closed under the global
context` for every new headline theorem.

#### B.2.1 Licensed reservation and admission optimization

The Wolfram artifact consumes, rather than restates, the local-sufficiency and
settlement premises proved elsewhere. Its feasible region requires complete
pre-funding for every reachable branch, component-wise located-purse isolation,
nonnegative refund, and nonnegative physical/byte/fee tariffs. Optimization is
permitted only inside that region.

The finite exploration covers all 4,096 three-branch demand matrices with two
purses and every supply vector from zero through nine in each component. The
resulting 409,600 decisions per policy produced:

| Reservation policy | Unsafe acceptances | Safe rejections | Interpretation |
| --- | ---: | ---: | --- |
| first reachable branch | 61,680 | 0 | underfunds another reachable branch |
| pooled scalar maximum | 125,266 | 0 | hides a deficit in an isolated purse |
| sum of every path per purse | 0 | 110,352 | safe but needlessly locks capital and rejects funding |
| component-wise per-purse maximum | 0 | 0 | exact isolated-purse acceptance boundary |

Exhaustive enumeration found no reservation vector that covered all paths while
placing any component below the per-purse maximum. `Minimize` independently
returned the same minimum for a representative matrix. `Maximize` independently
matched the enumerated maximum admission set for a shared-purse workload.

The model also separates two kinds of headroom:

1. A scalar pooled maximum can be smaller than the sum of purse maxima when
   mutually exclusive branches peak at different purses. That difference cannot
   be spent across purses without violating lollipop ownership.
2. Pricing the complete path before taking its maximum can be smaller than
   pricing a component-wise resource envelope. Across 1,048,576 exact positive
   price/resource cases, the component envelope never underbounded a path, but
   770,880 cases had strict headroom. A tighter production certificate must bind
   the tariff version and preserve the authenticated path correlation.

The concurrency calculation enumerates 2,401 four-deploy workloads over three
unit-capacity purses. Purse-local admission allowed more than one simultaneous
reservation in 1,620 cases and reached three for disjoint-purse workloads. This
is a resource-feasibility result, not a claim about measured node throughput.
No numeric tariff or storage-rent policy is inferred without production
measurements and a paper-level rent specification.

The default verification suite does not discover a Wolfram kernel or acquire a
license. The explicitly selected tier is:

```bash
RUN_WOLFRAM=1 scripts/check-cost-accounted-rho-ALL.sh
```

If selected, model failure, a missing kernel, or a missing `SELF-TEST: PASS`
marker fails the tier. Release correctness remains independently established by
the unlicensed authoritative proof and executable layers.

### B.3 End-to-end invariants

1. An exhausted proof cannot issue an admission token.
2. An admission token is bound to the exact parent root, `BlockData`,
   invalid-block set, canonical envelopes, and evidence chain.
3. Every committed user execution and replay has finite authority-derived
   capacity.
4. The final bounded play is the committed witness; replayed cost, status,
   canonical event log, and post-state root equal that witness.
5. Exact settlement and fee debits are recomputed from authenticated execution;
   proposer maps carry no authority.
6. A nonterminal fixed-point iteration strictly shrinks the candidate set.
7. Structural certificates authorize only the fragment for which structure is
   an upper bound; ambient contract invocation uses dependent evidence.

These invariants subsume the reported timeout, unknown-root,
`UnauthorizedSlashDeploy`, negative-fault-tolerance, and resource-ceiling
cascades at their common admission boundary. They do not weaken multi-parent
consensus or serialize parent arrival.

## Appendix C — Deploy-envelope admission algebra and protocol-v6.1 identity

### C.1 Semantic boundary

This section describes the pre-v6 compatibility algebra. Protocol-v6.1 does
not accept `sig_algebra` or any other legacy authorization field; it uses the
explicit canonical policy, presence bitmap, and witnesses specified in
[Protocol-v6.1 deploy identity and authority](cost-accounting-impl/deploy-envelope-v6-1.md).

The broad `sig_algebra` models both funding and value/capability formulas. The
deploy wire cannot preserve every formula in that algebra because `Cosigned`
stores a canonical signer list and one scalar quorum. The executable admission
subset is therefore explicit:

- an atom contributes one candidate signer and requires one signature;
- a tensor combines its children and adds their required signer counts;
- `Threshold(k, members)` requires `1 ≤ k ≤ |members|` and every direct member
  to be one atomic candidate signer;
- `Plus`, `With`, `Bang`, `WhyNot`, and `Lolly` are rejected at deploy ingress.

The atomic-member restriction is semantic, not syntactic conservatism. A
scalar `k` over signer slots cannot represent `k` satisfied member formulas if
one member is itself a tensor or quorum. Flattening such a member changes the
authorization policy and can admit a signer combination the formula forbids.

### C.2 Formal and executable correspondence

`CostAccountedSyntax.v` defines `admission_sig_algebra_atom` and
`admission_sig_algebra_valid`. It proves:

1. `admission_sig_algebra_valid_sound`: every admitted term is valid in the
   broad algebra;
2. `admission_sig_algebra_scalar_policy_sound`: every admitted term is either
   an all-required atom/tensor tree or one top-level atomic-member threshold;
3. `admission_sig_algebra_quorum_sound`: every admitted term has
   $`1 \leq min\_required \leq atom\_count`$;
4. `admission_sig_algebra_atom_count`: an atomic threshold member contributes
   exactly one signer slot.

Rust realizes the same traversal in `DeployData::analyze_funding_algebra`. The
traversal collects atoms, calculates the minimum with checked arithmetic, and
determines all-required status in one pass. It then chooses N-of-N validation
or scalar-threshold validation. When `sig_algebra` is present,
`from_proto_cosigned` dispatches through this path before inspecting unused
flat compatibility fields, so only one representation controls admission.

### C.3 Verification matrix

| Layer | Obligation |
| --- | --- |
| Rocq | Admission-subset validity, atomic-member cardinality, and nonzero bounded quorum are axiom-free and kernel-rechecked |
| Rust examples | Atoms, all-required tensors, top-level thresholds, exact threshold bounds, malformed structures, every capability connective, and the policy-changing tensor-plus-threshold counterexample |
| Rust properties | Canonical signer order and threshold outcomes are invariant under input permutations; duplicates, empty signer lists, and invalid presented signatures reject |
| Wire boundary | Before protocol 6, algebra-bearing envelopes ignore all unused flat fields and algebra-free legacy envelopes retain their validation rules. Protocol-v6.1 rejects every legacy authorization field instead of applying this precedence rule. |
| Coverage | `check-cost-accounted-rho-coverage.sh` runs full release package tests with branch instrumentation, groups dense raw profiles by LLVM module signature, requires exact ELF build-identity matches, contains LLVM exporter failures, and reports exact-source line plus branch-outcome evidence. Generic async Casper engine mappings and RSpace mappings affected by the LLVM 22 branch-instantiation defect receive a separate full stable line-coverage pass. Declaration-only traits are compile-checked and explicitly identified rather than assigned executable lines. |

The coverage gate separates behavioral execution from reportability. Every
listed crate first executes its complete branch-instrumented release suite. A
report is accepted only when its profile build identity equals the executable
build identity and its source field equals the canonical repository path. An
LLVM crash therefore cannot be mistaken for a zero-hit record or be paired with
another test executable.

The exact-source set includes the native Casper balance check, close-block,
redemption, slashing, vault-cost, vault-payer, and system-deploy construction
modules. Their line and branch evidence is therefore generated from the same
full Casper package execution as admission, replay, settlement, and supply;
governance custody cannot pass only through a focused unit-test profile while
remaining absent from the release coverage artifact.

LLVM 22's branch-mapping implementation can fail while grouping generic Rust
instantiations before source filtering occurs. The failure affects reporting,
not the completed instrumented test process. For affected Casper engine and
RSpace sources, the gate reruns the relevant complete or focused suite with
stable line instrumentation and requires exact source records from that run.
`rspace_interface.rs` has no executable bodies; it is covered by compilation
and every implementation-level RSpace test, and the summary labels it
declaration-only. This classification preserves the distinction between an
unexercised executable line, an unavailable unstable branch map, and a source
file that cannot produce executable coverage.

Coverage scratch databases are placed in a unique owned directory under
`target/verification/cost-accounted-rho-coverage/` rather
than the RAM-backed system temporary directory and are removed on every exit.
The normal gate always executes all tests. `COVERAGE_REUSE_PROFILES=1` is only a
local reporting recovery mode after a complete run; it revalidates every raw
profile, object identity, and source record and cannot manufacture missing
evidence.

This admission refinement is orthogonal to GSLT integration. The GSLT traits
remain the abstraction seam for the future MeTTaIL implementation; no
MeTTaIL-specific assumption is needed for the envelope theorem.

### C.4 Protocol-v6.1 proof closure

Protocol-v6.1 closes the ambiguity left by a member list plus scalar quorum.
The exact selected-member bitmap is part of `DeployIdV6`, and only selected
valid witnesses project into Rholang authority or RevVault funding. Principal
identity includes the signature scheme, while reusable custody identity
includes the key family. Duplicate custody identity is rejected even when two
different schemes can verify with the same public key.

| Requirement | Deductive proof | Concurrent model | Executable conformance |
| --- | --- | --- | --- |
| Changing intent, policy, or selected subset changes the semantic commitment preimage | `ThresholdEnvelopeAuthority.v`: `commitment_preimage_binds_presence`, `commitment_preimage_binds_policy`, `different_presence_changes_commitment_preimage` | `ThresholdEnvelopeAuthority.tla`: `DeployIdentityBindsStateTransition` | Rust and cross-language golden-vector mutations |
| Unsigned policy members have no runtime authority and cannot fund settlement | `funding_is_exact_selected_projection`, `unsigned_policy_member_is_not_funded`, `runtime_authority_equals_funding_authority` | `UnsignedMembersHaveNoAuthority`, `UnsignedMembersAreNeverDebited` | Normalizer, admission, settlement, and replay examples/properties |
| Native and Ethereum secp256k1 schemes are distinct principals but one custody authority | `native_and_ethereum_principals_are_distinct`, `native_and_ethereum_schemes_share_ground_authority`, `policy_rejects_duplicate_ground_owner` | `PolicyGroundOwnersAreUnique`; dedicated ground-alias unsafe control | Strict key/scheme duplicate tests and wallet-key equality vectors |
| Witness indexes equal selected bitmap bits exactly | `witnesses_are_exactly_selected`, `every_witness_is_a_policy_member` | `WitnessesSelectExactlyTheFunders` | Bitmap length/padding/population/order and witness-set properties |
| Replay validates the complete authenticated ordered partition by typed identity | `verified_partition_covers_every_candidate`, `verified_partition_has_no_dual_disposition`, `processed_evidence_is_exactly_admitted`, count-only and primary-signature counterexamples | `ValidatedReplayUsesExactPartition`, `ValidatedReplayUsesAuthenticatedContext` | Casper replay partition, identity, and malformed-context regressions |
| Durable evidence is complete, local, immutable, and published before cache state | `absent_publication_inserts_complete_evidence`, `identical_publication_is_idempotent`, `conflicting_publication_preserves_existing_store`, `peer_bytes_leave_store_unchanged`, `durable_proof_precedes_cache_entry` | `PersistentEvidenceRequiresValidatedReplay`, `PersistentEvidenceIsExact`, `CacheFollowsDurablePublication`, `ConflictingWritesNeverOverwrite` | Transaction, restart, competing-writer, and cache-order tests |
| Validators converge under independent scheduling | proof-carrying `validated_replay_artifacts` admits only checked constructors | safe threshold and replay models schedule two validators independently | property tests, Loom linearization models, and multi-validator integration |

The safe threshold model explores 2,306 generated states, 512 distinct states,
and depth 10. Its six unsafe controls independently refute unbound selected
subsets, policy-wide authority, member-zero authority, policy-wide debit,
witness mismatch, and ground-authority aliasing.

The safe replay-publication model explores 1,035,710 generated states, 130,321
distinct states, and depth 37. Its fifteen unsafe controls independently refute
partition bypass, incomplete matching, malformed typed identities, unconsumed
evidence, invalid context, unauthenticated publication, conflicting overwrite,
and cache-before-store. TLC and Apalache require every named counterexample.

### C.5 Exact execution-result reuse

An execution result is the complete consensus evidence from one user-deploy
execution. It includes the deployment identity, roots, schedule, witness,
resource surface, grade, context, processed result, and mergeable evidence.

Each validator must independently authenticate the result. A validator does
not trust a result because the proposer supplied it. The validator recomputes
the state-bound user partition and compares every processed field. Authority
discovery can retry a candidate when new authenticated funding increases capacity.

After exact comparison, the validator retains the user post-state and
mergeable evidence. The validator starts system-deploy replay from that retained
post-state. The validator does not execute the user partition a second time.

The implementation follows this validation algorithm:

```text
validate_block(block, authenticated_pre_state):
    candidates := reconstruct every user candidate from block evidence
    retained := execute state_bound_admission(candidates, authenticated_pre_state)
    require retained.partition equals block.partition
    require retained.processed_results equals block.processed_results

    system_result := replay only block.system_deploys from retained.user_post_state
    require system_result.post_state equals block.declared_post_state

    durable_mergeable := retained.user_mergeable followed by system_result.mergeable
    publish durable_mergeable
    publish replay_cache_entry
    return block.declared_post_state
```

The cache publication follows durable validation. A cache entry cannot replace
missing mergeable evidence. Recovery repeats the same authenticated algorithm
when durable evidence is absent.

The metric `runtime.user-deploy.evaluation-attempts` counts user evaluator
invocations, including discovery retries and failed evaluations. Its origins
separate `proposal`, `validation`, `replay`, and `recovery`. Direct evaluator
callers without an assigned origin use `unattributed`.

The older `runtime.user-deploy.executions` metric counts processed results
returned to the runtime manager. It does not count all discovery attempts.
Do not use that counter to prove the absence of repeated evaluation.

The focused checkpoint regression uses the attempt counter. Its simple deploy
requires one proposal attempt and one validator attempt. The regression also
requires zero generic user-replay attempts during validator admission.

Persistent production uses two accounting identities. Listener installation is
infrastructure and receives one charge after successful reservation. Each
completed base-rewrite firing is a separate semantic occurrence and receives a
separate charge.

The following artifacts provide different levels of evidence:

| Layer | Evidence | Obligation |
| --- | --- | --- |
| Rocq | `ReplayAdmissionPublication.v` | Abstract certification rejects unequal results. Cache content equals certified content. The numeric policy preserves installation and firing counts. |
| TLA+ and TLC | `ExecutionResultReuse.tla` and `ExecutionResultReuse.cfg` | Two modeled validators preserve reuse, publication order, agreement, installation idempotence, and firing multiplicity across the finite state graph. |
| Apalache | `ExecutionResultReuseApalache.cfg` | The independent symbolic checker verifies every safety invariant through length eight. |
| Rust | Runtime properties, checkpoint replay, and RSpace properties | Production assertions check field mutation, differential replay, execution metrics, and persistent charging. |
| Loom | `loom_production_replay_cache.rs` | Shared production transitions check cache races and persistence-before-publication. The harness does not execute the interpreter or persistent store. |
| Loom | `loom_execution_result_reuse.rs` | Separate model types check persistent charging. These tests do not exercise production charging or cancellation. |

The Rocq lifecycle model permits multiple discovery attempts before retaining
one successful result. System replay and publication do not increase the
attempt count after retention. The inductive proof preserves these invariants
under arbitrary interleavings of independent workers. Cancellation of one
worker does not change another worker's state.

The lifecycle proof does not establish a discovery-time bound. The separate
frontier model supplies its finite-frontier premise and retry bound. Production
metrics provide separate evidence for the tested paths. Production refinement
must connect each modeled transition to its runtime operation.

The following map identifies the call-local correspondence for review:

| Modeled transition | Production boundary |
| --- | --- |
| `AttemptDiscovery` | The discovery loop calls the user evaluator. The attempt counter increments before evaluation. |
| `RetainDiscovery` | `state_bound_execution_internal` returns the processed evidence, post-state, and mergeable results. |
| `CheckSystems` | Ordinary replay passes an empty user list and starts system replay from the retained user state. |
| `PublishRetained` | Final-state equality succeeds before mergeable persistence and cache publication. |
| `CancelExecution` | Dropping a pending caller releases its owned future and guards without changing another caller's local result. |

Each modeled worker represents one candidate's call-local lifecycle. This map
does not prove shared-purse atomicity or extract Rust control flow into Rocq.
The separate settlement and concurrency obligations remain mandatory.

TLC exhausts 118,709 generated states and 28,224 distinct states to depth 19.
All thirteen unsafe controls must violate their named invariants. These controls
cover nine omitted result axes, cache-first publication, duplicate user replay,
persistent reinstallation charging, and collapsed firing multiplicity.

### C.6 Shared replay-cache context

Same-call retained execution and shared replay-cache reuse have different
trust boundaries. Retained admission owns its authenticated context. A later
cache lookup must establish that context again.

`replay_cache_state.rs` contains the production cache transitions. The Loom
harness imports that file and replaces only the enclosing mutex and fixture types.
Production keeps key normalization and retained-byte measurement at the cache boundary.

The shared `persist_before_publish` helper preserves fresh-result publication
order in proposal and replay. A persistence error prevents that invocation
from publishing. An independent successful invocation can still publish.

Cache publication remains optional. Capacity rejection does not roll back a
successful durable write. Genesis cache hits remain separate from fresh persistence.

There is no await between persistence and publication. Task cancellation cannot
interrupt that synchronous interval. A process crash is a separate failure class.
Proposal cancellation after publication can leave a complete cache entry.

The Loom publication test assumes metadata remains present. Production lookup
checks current metadata but does not reserve it against later deletion.
This test therefore does not establish indefinite durable retention.

The gate reports its preemption bound and rejects inherited early-success limits
or checkpoint resume. A passing bounded search is not unbounded production verification.

The shared key must include the original pre-state, sender, sequence number,
timestamp, height, invalid-block map, and replay payload. The payload includes
processed users, system deploys, and genesis status.

Timestamp and height reach contracts through `rho:block:data`. The invalid-block
map reaches contracts through `rho:casper:invalidBlocks`. A cache hit bypasses
these runtime reads. Omitting their inputs can return evidence for another
execution context.

Ordinary consensus validation disables this shared shortcut after admission.
Public full replay and genesis replay can use the shortcut. Therefore, the
context obligation applies even when ordinary block admission reuses only
its own result.

Preserve the persisted replay-payload fingerprint. The in-memory key adds
runtime context without changing the mergeable-store identity or wire format.
Normalize an absent invalid-block map to an empty map. Canonically sort map
entries before hashing their length-delimited keys and values.

`RuntimeBudgetRefinement.v` models the complete key. The context-substitution
theorem rejects every unequal modeled timestamp, height, or invalid-block map.
The digest refinement states its collision-separation premise explicitly.
It does not prove cryptographic hash injectivity.

`ReplayCacheContext.tla` models two concurrent callers and all eight combinations
of its two-valued context fields. Callers independently select bounded or
unbounded replay. The model includes rejection, cancellation, publication,
cache eviction, and mergeable-metadata removal.

| Invariant | Required production behavior |
| --- | --- |
| `ReplayUsesExactContext` | A reused result has the request's complete execution context. |
| `NoUnvalidatedPublication` | Failed or incomplete execution cannot publish a reusable result. |
| `BoundedWorkCannotHitCache` | A request with host-work limits cannot bypass those limits through an unbounded cache entry. |
| `HitHadMetadata` | A cache lookup requires the corresponding mergeable evidence at lookup. |

Six unsafe controls omit each context field, ignore host-work limits, ignore
mergeable metadata, or publish before validation. Each control must fail its
named invariant. TLC checks the finite state graph. Apalache checks through
length eight.

The model abstracts the common pre-state and payload. It does not replace their
existing identity tests. It also abstracts execution as an observable context
result. Production warm-cache and cold-cache tests must validate that connection.

A warm replay can read cache entries. A cold replay disables cache lookup.
`replay_cache_rejects_runtime_context_substitution` executes a contract that reads
block data and invalid blocks. Each substituted context must produce the same
rejection with and without the cache.

The regression reproduced a timestamp substitution before the repair. Warm
replay returned success, while cold replay rejected the quantitative byte witness.
The repaired path rejects timestamp, height, and invalid-block substitutions.

Cache properties vary all key inputs and verify map-order independence.
The checkpoint regression verifies that an identical-context hit avoids another
user execution. The final-state regression verifies that failed validation
publishes neither mergeable evidence nor a cache entry.

That regression also injects mergeable-store write failures through the actual
proposal and consensus replay routes. Each failure must propagate without cache
publication. A later replay with the original store must publish successfully.

The cache property test compares every result and eviction order against an
independent ordered-list implementation. It also checks exact retained-byte totals.

The evidence-field properties on the Casper completion branch
check all sixteen funding-certificate fields and all fourteen witness fields.
Each generated case checks every listed field, not one randomly selected field.
Exhaustive Rust field patterns make additions to these message types require test updates.
The same pattern covers all processed-deploy fields and deploy-intent fields.
Forged protocol-v6 envelope inputs must fail reconstruction before payload hashing.
Changes to reconstructed result evidence must change the payload hash.
System-result properties check all five encoded fields or require rejection of invalid encoding.
Separate properties check genesis mode, system-result presence, and user order and multiplicity.
The properties also check message presence, nested resource keys and amounts,
stack reservations, event fields, authority regions, and economic event order and multiplicity.

These properties exercise the production replay-payload hash through processed evidence.
They refine the equality obligation in `changed_execution_result_is_not_reusable`.
They check encoded identity, not the admission validity of each synthetic mutation.
The peer-replay regression separately checks rejection through actual state-bound admission.
The properties do not prove collision resistance or cover future message definitions.

`replay_cache_publication_obeys_exact_event_log_limits` checks empty logs, one
event, the exact event cap, and cap-plus-one rejection through production publication.
The context regression checks zero witness-work rejection with warm and cold caches.
That rejection must preserve the valid cached result for other callers.

Cancellation changes only the caller's lifecycle. It does not remove another
caller's result. The model permits independent computation after concurrent
cache misses. It does not require shared in-flight execution or a global
validator lock.

The context regression also polls two real replay calls while another caller
holds the replay permit. It drops one waiting future and releases the permit.
The surviving replay must return the expected state and release its permit.
Neither canceled waiting nor uncommitted replay may publish a cache entry.
This test covers queued cancellation, not every active-execution cancellation
boundary or process-crash boundary.

The replay lifecycle regressions on the Casper completion branch
check additional production boundaries. Each test must observe its specified event.
A timeout detects a stuck test. Elapsed time does not establish that an event occurred.

| Boundary | Required observation | Required result |
| --- | --- | --- |
| Active public replay | The future remains pending after evaluator entry and a reducer call. | Cancellation publishes no cache or mergeable evidence. Independent replay returns the expected root. |
| Active reducer child | A test-local native handler signals entry before cancellation. | The handler signals destruction. Its continuation cannot run. The checkpoint boundary becomes available. |
| Published proposal | The proposal remains pending after cache and mergeable publication. | Cancellation preserves complete evidence. Warm and cold replay return the same root. |
| Process termination | The child confirms the selected database or cache boundary through a pipe. | A fresh process verifies durable metadata, reads both roots, and independently replays the block. |

The active-replay test covers the public runtime-manager route. Its permit check
does not establish that every child task has terminated.
The controlled-handler test checks child release through the actual reducer.
It does not replace runtime-manager admission or settlement tests.

The controlled-handler test restores the private runtime to its original root
before reuse. It does not assume that dropping an evaluation performs asynchronous rollback.
Previously committed state and independent callers must remain unaffected.

The process test uses actual LMDB stores and production proposal publication.
The parent terminates its child before the target mergeable write, after that
write commits, or after cache publication. Each cut has a separate fresh-process check.
The parent copies only the initial RSpace stores into each isolated directory.
The child must produce the tested post-state itself.
The control message starts on its own line because the test runner can leave a partial output line.
A property test varies that prefix and checks the exact control message.

A before-write crash must leave the target metadata absent. Later cuts must
preserve the exact committed metadata. Every fresh process must start with an empty memory cache.
Independent consensus replay must restore the same evidence and post-state.
These checks establish process-crash behavior, not power-loss durability or
atomicity across separate databases.

`ReplayCacheContext` supplies the validation, cancellation, metadata, and reuse
obligations. `EvaluationBoundary` separately models child cancellation and checkpoint exclusion.
`ReplayAdmissionPublication.CrashRecoveryExposesAbsentOrCompleteRow` requires absent
or complete evidence after a modeled crash. Its durable-write transition assumes atomic persistence.
The process test checks that boundary against actual LMDB writes and reopening.
It does not prove atomicity inside LMDB or extend the model to arbitrary storage failures.

### C.7 Current replay input audit

The current implementation has two distinct reuse mechanisms. The following table
maps their inputs to production checks. This map does not approve a future protocol version.

The current authority-certificate version is eight. The byte-schedule version is one.
These version domains differ from the block-header version.

| Input or result | Same-call retained admission | Shared replay cache |
| --- | --- | --- |
| Block protocol and deploy identity | The block version selects legacy or protocol-v6 identity. Reconstruction and partition comparison precede retention. | Processed evidence contains the deploy envelope. Public replay is not a substitute for block-version admission. |
| Accounting protocol | Exact processed-evidence comparison includes certificate and witness versions. | The payload hash includes both version fields. |
| Original pre-state | Admission executes against the supplied root. | The key includes the original root. |
| Sender, sequence, timestamp, height, invalid blocks | Admission retains the complete context used for execution. | The key includes these inputs. Invalid-block hashing is canonical and length-delimited. |
| Activation and funding state | Admission reads the state bound to its root. | A different root has a different key. |
| Byte schedule | Admission recomputes certificate and witness evidence with the implementation's schedule. | The payload includes schedule versions, digests, bounds, and realized byte evidence. |
| Proof, authority, allocation, and settlement | Exact comparison includes complete funding certificates and witnesses. | The payload includes their encoded fields and nested evidence. |
| Economic events | Exact comparison preserves event order and multiplicity. | Witness event sequences remain ordered. Only RSpace replay logs receive the existing canonical sorting. |
| Host-work limits | Bounded execution must enforce its supplied limits. | Every request with explicit host-work limits bypasses shared cache lookup. |
| User post-state | Admission retains its computed root. System replay starts from that root with no user deploys. | The entry belongs to the keyed execution and its processed evidence. |
| Final post-state | Consensus replay compares the computed and declared roots before publication. | A fresh cache entry follows successful execution and durable mergeable publication. |
| Mergeable evidence | User and system results combine before durable publication. | Lookup requires the execution-specific metadata key to exist. This check is not a retention pin. |

The in-memory cache belongs to one runtime-manager configuration. Restart starts
with an empty cache. Future activation or schedule changes need new correspondence
checks when they add executable inputs.

The evidence audit found a coverage defect in the earlier property name.
`replay_payload_identity_binds_every_execution_result_field` selected only seventeen
mutations. Its name overstated its coverage. The renamed selected-field property
remains useful, but it cannot establish complete message coverage alone.

The additional properties use exhaustive field patterns for `ProcessedDeploy`,
`DeployData`, funding certificates, witnesses, and the audited nested record types.
Each generated case visits every declared mutation for its record.
Adding a field to an audited record without updating its mutation list prevents compilation.
This control addresses schema drift. It does not replace semantic review of a field's mutation.

The current task's evidence combines abstract proofs, bounded concurrency models,
production-linked Loom transitions, payload properties, and actual replay lifecycle tests.
Each layer retains the limits stated in C.5 and C.6.
Successful targeted tests are not evidence that full CI or the qualifying soak passed.

The campaign separately requires future phlo and arbitrary-payer correspondence,
persistent-charging correspondence, and live-root retention verification.
Those requirements remain assigned to their existing tasks.
Current replay evidence must not mark those requirements complete.

## Appendix D — Consensus-regression closure

### D.1 Root causes and semantic repairs

The integration failures exposed independent violations. Their common
symptom was stalled finalization, but they sit at different refinement
boundaries and therefore require separate repairs.

| Boundary | Violated invariant | Consequence | Repair |
| --- | --- | --- | --- |
| RSpace checkpoint | A soft checkpoint returns the current causal trace segment and leaves the active segment empty. | Cloning the event log made later deploy indices contain earlier deploy events. The merger then treated sequential effects as sibling concurrency, manufactured conflicts, rejected valid blocks, and starved finalization. | Both play and replay spaces drain the event log and produce counter at checkpoint creation. Reversion restores the drained checkpoint exactly. |
| Number-channel merge | Validity is a property of the simultaneous commutative total, and survivor selection equals state application. | An $`i64`$ prefix fold could overflow or become negative for one enumeration even when the final total was valid, making acceptance depend on container order. | `IntegerAdd` contributions are summed in $`i128`$ and range-checked only after the complete total is added to the base. `BitmaskOr` uses one complete $`u64`$ union. Both phases call the same aggregate operation. |
| Genesis replay | Blessed genesis execution and replay use the multiplicative unit authority. | Play recorded `Unit`-scoped COMM identities while replay reconstructed deploy-funder authority, leaving the recorded COMMs unused and invalidating an otherwise correct genesis block. | `evaluate_genesis` selects `DefaultCostAuthority::Unit`, and the genesis replay branch calls that same evaluator. Ordinary paid deploys continue to use their authenticated funding allocation. |
| Protocol-version lifecycle | Ceremony, approval, startup, proposal, and reception use one supported protocol version. | Genesis was approved as version 1 while proposers emitted configured version 2 and receivers compared against the version-1 approved header, so honest blocks were discarded before validation. | Genesis emits the configured version, approvers validate it, approved-block admission supports exactly version 4, startup adopts it, and both proposal and reception use the authoritative running version. Earlier and unknown versions fail closed before Casper starts. Version 4 binds vault-backed quantitative byte evidence in addition to the protocol-3 state-effect provenance. |
| Replay supply observation | Authority supply is observed from ordinary RSpace at each authenticated deployment pre-state; ReplayRSpace consumes only the committed causal trace. | Querying SystemVault from inside ReplayRSpace introduced communications absent from `ProcessedDeploy.deploy_log`, so replay failed before ordinary Casper, reporting, genesis, and merge tests could compare the committed transition. | Proposal and replay share the state-bound admission check. Replay then captures an immutable per-deployment purse snapshot through an ordinary runtime and passes it into trace replay. Missing, extra, or lane-mismatched snapshots fail closed; no live authority query enters ReplayRSpace. |
| Native reservation visibility | Abstract maximum reservation is proof-local; consensus state contains only durable native custody changes. | A singleton `reservationStore` was consumed and rewritten by every paid branch. Multi-parent merge therefore found a nonmergeable global race and dropped an otherwise valid sibling even though the payer balance deltas were mergeable and funded. | `SystemVault.applyCost` performs maximum split, exact burn and fee transfer, and refund in one lexical continuation. No reservation cell survives. The encompassing node checkpoint rolls back located-stack and vault effects together on failure. |
| Deploy normalizer environment | Certification, retained execution, and replay normalize with the same bindings derived from the verified deployment envelope. | State-bound certification used the empty-environment compiler entry point, while execution installed deployer/cosigner bindings. A funded SystemVault query using `rho:system:deployerId` was rejected during capacity derivation before it could produce a certificate. | `canonical_program_for_deploy` uses `source_to_adt_with_normalizer_env` and the same `normalizer_env_from_cosigned_deploy` construction as execution. The canonical program hash, authority plan, retained execution, and replay now share one authenticated environment. |
| Physical settlement proof search | A finite authority trace may increase proof-search work but cannot increase native call-stack depth or change canonical witness selection. | Recursive allocation descended through every realized event and exhausted the configured 8 MiB worker stack on a valid high-fanout deployment after more than 500 nested frames. | The same deterministic depth-first search uses a heap worklist, reverse candidate insertion, delayed failure markers, and a persistent draw chain. Final physical verification and serialized evidence are unchanged. |
| Quantitative RSpace accounting | Every stable semantic produce and consume identity has one canonical introduction charge, and every committed COMM has one canonical payload/trace charge independent of which side arrives first or how many persistent fixed-point retries occur. | Charging raw persistent invocations makes proposal and replay pay different amounts when only one side must retry after a match. Charging only an unmatched retained side chooses either the produce or consume footprint according to reducer scheduling. Omitting bytes entirely removes the finite resource ceiling; applying legacy negative refunds reintroduces trigger-side and persistence dependence. | Proposal and replay invoke the same observer before any RSpace mutation. Persistent identities are marked paid only after successful reservation; retries are idempotent and non-persistent occurrences retain multiplicity. The committed COMM charges every delivered payload and trace participant, and no removal or peek issues a byte credit. The schedule, exact bound, allocation, realized cost, and settlement are certificate-bound and paid from the same RevVault reservation as physical authority and fee. |
| Restore-horizon certified context | Full-history and restored nodes use the same exact validator slots, frozen stake, causal projection, vote projection, replay state, and cost state. | Deleting an unheld slot or treating every unheld hash as an abstention changes the certificate digest and can remove a live cost effect. Removing the slot's stake also changes the finality denominator. | The persisted canonical genesis hash identifies the only body-free genesis reference. Its slot and stake remain certified inputs, while projections exclude it identically on every node. Any noncanonical missing body remains a typed dependency error. Rocq proves projection and cost equality. TLC and Apalache check concurrent captures and required negative controls. |
| Certified-state promotion | Causal certification, state-preserving certification, and committed-state admissibility are distinct. A new floor or LFB needs the original causal certificate. It also needs an exact state-preserving certificate and current-LFB effect preservation. | A multi-parent merge validator causally supports every parent, even when deterministic merge rejects one parent effect. The original clique oracle can therefore certify a rejected parent. A main-descendant block can also replay from an old floor and omit a committed funding transition. A state parent without positive applied facts loses accepted sibling effects. Unioning every header-parent state can instead resurrect an omitted effect. Each defect can erase or reintroduce cost-accounting state if the candidate becomes a replay floor. | The original causal vote remains unchanged. Every committed transition has the identity `(source_block_hash, execution_index)`. This set includes verified settlement after failed user-body execution. Each block records its exact state parent, canonical applied-effect set, and canonical direct rejection evidence. Active effects equal the state parent's effects, applied ancestor effects, and own committed effects. A second hard-majority and maximum-clique decision filters support by this preservation relation. Current-LFB effect preservation remains a separate transition gate. Floor frontiers and LFB promotion use one frozen snapshot. Rejected-parent and stale-state candidates remain valid and causally certified. These candidates cannot become state floors. Their successors rebase from the floor and restore progress. This refinement composes the publication conservation obligations with Casper finality. The publications do not specify this LFB rule. |
| Post-finalization parent selection | Every valid latest message remains fork-choice and causal evidence. Direct-parent compaction may remove only a tip covered by another direct parent. If the valid set is empty, `L` is the sole parent. Replay starts from the certified floor state and applies deterministic above-floor deltas. | Finalizer admission rejected effect-dropping candidates, but a later proposal could still derive state from a parent root that omitted the finalized registry effect. The query then produced no COMM and zero cost, remained pending, and initiated unknown-root and unauthorized-slash cascades. The earlier model assumed every delivered tip preserved the source and therefore never explored this transition. | Snapshot construction retains valid latest messages for the estimator, compacts only reachability-covered direct parents, and falls back exactly to `L` only when no valid parent exists. Merge replay includes the certified floor as a protected state input; stale or effect-dropping tips remain causal evidence while their above-floor effects are accepted or rejected deterministically. Full justifications and sequence accounting remain unchanged. |
| Universal certified-floor discovery | Complete frozen causal evidence must expose a dual-certified state to every block's replay-floor derivation even when it is secondary to every parent. | Main-spine-only derivation can miss an already committed cost/resource state forever although the global finalizer certified it through complete DAG evidence. Later blocks replay below that state and can diverge in deploy placement, roots, and resource custody. | A deterministic all-parent causal traversal promotes only candidates covered by every declared parent, holding the unchanged causal and state-preserving certificates, and preserving every inherited floor. Missing or malformed evidence fails closed; majority, clique, weights, exact threshold, and strictness are unchanged. |
| Certificate-support optimization | A faster supporter query must be extensionally equal to pairwise DAG ancestry, and cached results may be reused only when no merge can change universality. | Pairwise storage walks made complete discovery expensive. An approximate coverage pass or broad same-snapshot reuse could instead change a clique input or miss a newly universal candidate, turning a performance optimization into consensus disagreement. | Validator identities propagate once from frozen latest messages to every parent in strict descending-height order. Rocq, TLA+, Apalache, and Rust establish exact supporter/weight/verdict equivalence. Reuse requires one-parent/one-predecessor linear history, equal snapshots and inherited floor, and latest messages older than the parent; multi-parent parents always rescan. |
| Snapshot provenance closure | Every parent, current LFB, and frozen latest message inspected by state-support selection has its recursive canonical finalized-floor provenance materialized before the query. | Parent-only materialization allowed an off-parent latest message with rejected-effect provenance to reach `state_input_blocks` before its floor cache entry existed. The result depended on finalizer timing, caused proposal failures and repeated dependency-free processing, and amplified replay memory. | Snapshot and finalizer materialization are monotone, idempotent union operations over canonical block closures. Selection starts only after the full frozen target closure completes; storage failures fail closed. Rocq proves completeness, idempotence, and interleaving commutation; TLC and Apalache prove the concurrent protocol and reproduce the parent-only counterexample. |
| Admission-record/effect alignment | Consensus-visible lifecycle records and locally reconstructed runtime effects are distinct ordered projections. | A terminal underfunding record never entered runtime, but raw block-body counting assigned it a merge-metadata slot. One rejection plus one executed `closeBlock` therefore expected two maps instead of one. Every validator failed parent indexing during successor proposal, stalling later finalization. | Project user records by `admissionStatus != Rejected` before metadata cardinality, state-witness adjacency, user/system splitting, and execution-index assignment. Ordinary runtime failures retain their positions. Rocq proves the unbounded sequence/cardinality refinement; TLC and Apalache prove three-validator proposal/finalization liveness and reproduce the raw-status-counting counterexample. |
| Failed-body settlement provenance | Program rollback and economic settlement are distinct projections of one attempted deployment. | A failed user body restored its program state, then committed a verified SystemVault charge. Failure-only filters in merge indexing and LFB containment could omit that charge. Lifecycle cleanup could then use causal or marker evidence and remove the recovery copy although adopted state lacked the settlement. | One committed-effect predicate includes successful bodies and failed bodies with complete funding and cost evidence. Admission rejection consumes no index. Metadata, merge indexing, state preservation, LFB containment, and lifecycle settlement use this projection. Lifecycle cleanup requires exact membership in the adopted LFB state. Marker and frozen-floor controls prove that weaker evidence is unsafe. |

The numeric algorithm is deliberately total-based. Let $`b`$ be the stored
balance and let $`D`$ be the multiset of surviving integer contributions. The
only acceptance question is:

```math
0 \leq b + \sum_{d \in D} d \leq 2^{63}-1.
```

The implementation follows this literate pseudocode:

```text
aggregate(contributions):
    for each channel contribution:
        reject if the channel's merge type disagrees with an earlier contribution
        if IntegerAdd, add the signed value to the channel's widened total
        if BitmaskOr, union its bits into the channel's unsigned total
    return the canonical channel-ordered totals

select(base, contributions):
    totals := aggregate(contributions)
    accept exactly when every base-plus-total lies in the stored domain

apply(survivors):
    totals := aggregate(the same causally deduplicated survivor effects)
    construct trie actions from those totals
```

No timeout, retry, relaxed log filter, altered fault-tolerance threshold, or
test-only consensus path is part of the repair.

### D.2 Regression and proof matrix

The atomic settlement evidence below proves conservation for supplied fee amounts, not correctness of fee selection.
The [multi-wallet audit](multi-wallet-funding-path-audit.md#checked-fee-obligation-boundary-control) records a native fee mismatch and a checked formal counterexample.
The new `FeeMatchesIndependentObligation` invariant rejects a per-signer fee map that passes the existing conservation and replay invariants.
This control does not establish that the production fee allocator is repaired.

| Invariant | Example-based Rust evidence | Property or exhaustive evidence | Required negative control |
| --- | --- | --- | --- |
| Every checkpoint owns exactly one trace segment | `soft_checkpoint_segments_the_committed_trace`; `create_soft_checkpoint_should_clear_the_event_log` | Rocq `consecutive_soft_checkpoints_are_disjoint` and `checkpoint_segments_reconstruct_execution_trace`; TLA+ `DeployTraceSegmentation.cfg` | `DeployTraceSegmentationRetentionUnsafe.cfg` must violate `CheckpointContainsOnlyItsDeploy` |
| Numeric merge is order independent and selection equals application | widened-cancellation, invalid-total, prefix-order, and selection/application parity examples in `conflict_set_merger` | 512-case proptest against direct $`i128`$ arithmetic; Rocq `integer_total_result_permutation` and `integer_selection_application_agree`; TLA+ `MergeAggregateAgreement.cfg` | `MergeAggregateAgreementPrefixUnsafe.cfg` must violate `AcceptanceIsPermutationInvariant` |
| Genesis play and replay use identical unit authority and canonical vault funding | genesis-vault construction and replay regressions assert `Sig::Unit` for blessed execution and reproduce the SystemVault-funded post-state through direct and consensus entry points | Rocq `genesis_unit_execution_replay_agrees`, `genesis_system_vault_replay_agrees`; the complete `EndToEndCostConsensus.cfg` state machine | genesis-authority and genesis-funding mismatch controls must violate their named invariants |
| Protocol 4 is authoritative from fresh genesis through peer reception | `approved_protocol_version_adoption_accepts_current`, `approved_block_rejects_noncurrent_protocol_versions`, `block_approver_protocol_should_reject_mismatched_protocol_version`, `peer_admission_uses_the_running_protocol_version`, and protocol-threshold regressions | arbitrary-`i64` proptest for the exact supported set; historical rejected-deploy and state-effect thresholds plus the protocol-4 byte-evidence boundary; Rocq `finalized_floor_protocol_lifecycle_correct`; the three safe `ProtocolVersionLifecycle` TLC configurations | ceremony, adoption, proposer, receiver, unsupported-admission, premature state-effect encoding, and missing byte-evidence controls must fail at their named lifecycle or encoding boundary |
| Concurrent exact-tombstone explanations converge | `rejection_reason_join_uses_direct_cause_precedence` and `merge_context_canonically_joins_concurrent_rejection_reasons` | commutative, associative, and idempotent Rust proptests; Rocq `finalized_floor_rejection_reason_confluence_correct`; `RejectionReasonConfluence` safe TLC configuration | last-writer unsafe configuration must violate `Inv_EqualObservationConverges` |
| Finalized deploy status equals committed exact occurrence state across all parents | `source_aware_rejection_in_secondary_parent_is_authoritative` and the complete deploy-finalization-status suite | Rocq `finalized_floor_occurrence_status_scope_correct`; TLC and Apalache `FinalizedOccurrenceStatus` safe configurations | main-chain-only TLC and Apalache configurations must violate `Inv_StatusMatchesCommittedState` |
| Restored lifecycle evaluation waits for exact adopted-floor provenance | `restore_preparation_materializes_the_adopted_floor_before_evaluation` | TLA⁺ `Inv_TerminalStatusRequiresFloorReady` and Loom `restored_lifecycle_waits_for_floor_materialization` | the unready-settlement configurations must violate `Inv_TerminalStatusRequiresFloorReady` |
| Replay supply is state-authenticated, locally materialized, and absent from the causal trace | independent-validator and isolated-reporting multi-deployment regressions; ordinary Casper, checkpoint, and genesis replay regressions | TLA+ `ReplaySupplySnapshot.cfg` and `ReplayRootMaterialization.cfg`; Apalache `ReplayRootMaterializationApalache.cfg` through the complete two-validator/two-deployment eight-step horizon; Rocq `ReplayRootMaterialization.v`; exact authority-lane and adjacent-root validation in `ReplayRuntimeOps`; lifecycle-trace subset regression **Retired by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6):** `ReplaySupplySnapshot` (TLA+) retired with its code. Restore the replaced line: line 5754 of `git show 14b867d52:docs/casper/theory/cost-accounted-rho-verification.md`. | live-query, eager-root, producer-history, and replay-query controls must violate their named trace, materialization, agreement, and runtime-separation invariants |
| Native reserve→settle refinement is atomic, merge-local, and complete across application transfer, physical settlement, byte settlement, and fee | SystemVault two-payer conservation/rollback example; same-key sibling merge regression; recovery fixture derives its two-fit/three-overdraw boundary from protocol-4 witnesses | 512-case complete-debit Rust property; 221,184 Sage component/order traces; Rocq `AtomicVaultSettlementRefinement.v`; TLA+ and Apalache `MCAtomicVaultSettlementRefinement.cfg` **Retired by the ca-canary merge of 2026-11-30 (DR-139, deletion group A6):** `AtomicVaultSettlementRefinement` (TLA+ and Rocq) retired with its code. Restore the replaced line: line 5755 of `git show 14b867d52:docs/casper/theory/cost-accounted-rho-verification.md`. | The global-cell control must violate `NoPersistentReservationState`; application-, physical-, byte-, and fee-omission controls must each violate `FinalizedAggregateIsFunded` |
| Vault-backed byte cost is complete, arrival-order independent, bounded, top-up isolated, and replay exact | canonical footprint/overflow examples; either-trigger, persistent fixed-point retry, peek, and pre-mutation rejection observer tests; matched/unmatched deployment isolation; state-bound settlement and replay equality | byte-footprint and budget proptests; Loom reservation/top-up and persistent-identity interleavings; Rocq `VaultBackedByteAccounting.v`; TLC and Apalache `VaultBackedByteAccounting` safe model | eight `VaultBackedByteAccounting*Unsafe.cfg` controls must respectively refute mutation-before-charge, trigger-side charging, join omission, persistent recharge, peek credit, replay omission, in-flight top-up expansion, or overflow wrapping |
| Logical authority aliases cannot duplicate physical SystemVault capacity | Native and protocol-6 principals retain separate witnesses but share one balance. Compute, byte, and fee settlement use the same physical residual. | The allocator property checks arbitrary alias draws. Rocq proves physical conservation and permutation independence. TLC and Apalache check concurrent play and replay. | The duplicate-lane-capacity control must violate `NoDoubleCapacity`. Malformed principals must not alias valid custody. |
| Stack introduction is failure-atomic across physical reservation, byte charging, RSpace, continuation execution, birth publication, enclosing-deployment rejection, and replay | candidate-created authority rejection; exactly funded and equal-parallel stack transfers; matched-produce causal extraction; later-deploy stack rollback with retained attempt cost; play/replay root equality | exact operation-abort and deployment-rollback runtime properties; Loom commit/reject/pre-mutation-cancellation/competition/deployment-rollback interleavings; Rocq `StackIntroductionAtomicity.v`; TLC and Apalache `StackIntroductionAtomicity` safe model | exposed-preparation, omitted-operation-abort, fallible-birth, omitted-deployment-rollback, omitted-nested-produce, and replay-omission controls must each violate their named invariant |
| Evaluation rejection is state-and-witness atomic from parsing through replay post-validation | parser-after-paid-deploy returns an empty witness; reducer operator failure retains current attempted work; later deployment failure removes linear custody; forged replay post-state witness rejects, restores the active pre-state root, and publishes no merge evidence | Rocq `EvaluationTransactionIsolation.v`; TLC and Apalache `EvaluationTransactionIsolation` safe model; direct interpreter and runtime-manager regressions | parser-reuse, reducer-attempt-erasure, play-no-rollback, replay-post-checkpoint-no-rollback, and early-evidence controls must each violate their named invariant |
| Parallel reducer commitment is independent of Tokio arrival while preserving disjoint work | exact root/log repetitions for competing sends and receives, overlapping joins, persistent send/receive, peek, guards, and textual ACI permutations; play/replay consumes the complete log and reaches the same root; RSpace reverses arrival order and still emits causal order | Rocq `DeterministicParallelReduction.v`; exhaustive TLC `DeterministicParallelReduction` and `EvaluationBoundary`; Loom frontier, compound-authority, checkpoint, and cancellation schedules; Rust conflict-partition proptest | incomplete-frontier, non-canonical-order, partial-checkpoint, global-serialization, omitted-authority, and cancelled-root permit-release controls must violate their named invariants |
| Concurrent evaluations and validators retain explicit local root authority | ordinary and replay RSpace spawns checkpoint or reset against different recorded roots concurrently and retain exact branch-local data; validator replay and promotion regressions bind candidate roots rather than repository current state | 32-case randomized concurrent reset schedules; Rocq `ParallelValidatorConsensus.v` proves replay-root recording, promotion retention, restart durability, and accountable-certificate composition; TLC `ConcurrentEvaluationTransactionIsolation` and baseline/crash-safe `ParallelValidatorConsensus` complete bounded state spaces; Apalache safe bounds; Loom publication and restart races | parser/reducer/play/replay isolation defects plus shared-root capture, shared-root publication, early support, missing local replay, non-atomic publication, stale-floor promotion, and crash-time root deletion must violate their named invariants |
| Concurrent shards preserve foreign frames, local conservation, and root ownership while sharing bounded workers | native located-settlement tests distinguish purse balances; the production multi-shard runtime test uses two independent persistent histories, the same vault address, concurrent unequal credits/debits, a failed overdraw, a foreign top-up, then drops and reopens both stores before rechecking roots and balances | Rocq `MultiShardConcurrency.v` quantifies over arbitrary shard/task types and proves distinct-shard pointwise commutation; non-crash and crash-enabled TLC configurations plus Apalache `MultiShardResourceIsolation` schedule top-up, debit, root publication, stale retry, crash, acquisition, and release; Loom checks the same root/ledger lifecycle | blind commit, foreign state write, cross-shard root publication, cross-shard debit, and worker/resource leakage must violate their named invariants; either runtime recognizing the other's derived root fails the production test |
| Mergeable evidence is complete-keyed, locally replay-derived, arrival-order independent, and retired by exact execution identity only after concrete full-DAG advancement evidence | generated key mutation, V14 source-graph authentication oracle, forged peer response, empty compatibility response, missing-entry reconstruction, rejected-final-state no-publication, exact-key deletion, exhaustive finalized-GC eligibility including empty-latest and diamond-DAG secondary-parent witnesses, and storage-backed collection regressions | Rocq `MergeableEvidenceAuthentication.v` plus replay-payload permutation, exact-deletion, complete-retirement-guard, every-parent-path, and main-spine-incompleteness theorems; TLC and Apalache `MergeableEvidenceAuthentication` safe model; Sage source-anchor adequacy; exhaustive Loom equivocation/peer/opposite-order/retirement schedules | legacy-key aliasing must violate opposite-order convergence; legacy-key retirement must violate distinct-execution preservation; peer publication must violate local derivation; vacuous latest-message retirement must violate the complete safety guard; main-spine-only retirement must violate secondary-parent completeness; schedule-only event permutations may share a key only through the proven replay-semantic multiset quotient |
| Completed block heaps are reclaimed without changing consensus semantics | default/invalid/explicit interval examples, arbitrary-counter property test, trim-attempt metric, and measured six-node RSS plateau | Rocq `BlockHeapLifecycle.v`; TLC/Apalache `BlockHeapLifecycle` through sequential and concurrent two-slot schedules; Loom compare-and-exchange completion races | missing-boundary reclamation must violate `ResidentWithinIntervalEnvelope` while preserving the same committed semantic history; disabling reclamation or using a non-glibc allocator requires a separate platform envelope |
| Terminal admission records remain observable without becoming runtime effects | concrete funding-rejection plus `closeBlock`, ordinary execution-failure, and projection-order examples | 256-case Rust property over status/failure/order/system counts; axiom-free finalized-floor Rocq `AdmissionEffectAlignment.v`; TLC and Apalache deploy-recovery `AdmissionEffectAlignment` safe model | raw status counting must violate `Inv_StatusOnlyRecordCannotBlock`; canonical multi-node lifecycle must finalize later deploys without merge-cardinality proposal failure |
| Explicit authority cannot fall back to the deployment payer | `explicit_region_authority_overrides_the_deploy_default` and `explicit_region_cannot_spend_an_unrelated_default_balance` prove region attribution, underfunding rejection despite abundant ambient custody, and matching-stack-only settlement | Rocq `explicit_regions_do_not_debit_ambient_purse`. For G3 (DR-135), Rocq `run_debits_within_initial_balance` shows that a run never draws a purse past its initial balance or owner budget. For G3 step S11, Rocq `caller_run_client_part_within_limit`, `caller_run_ignores_priced_owner_usage` and `caller_run_total_work_bounded` cover the signed limit. The limit counts only the client part, with the owner work at price 0. Since R-17 (the `ca-canary` merge of 2026-11-30), the limit counts each region once, and Rocq `caller_run_each_payer_within_limit` shows that each payer is charged within the limit; the control `nc_units_multiplied_count_refuses_a_run_within_every_commitment` refutes the per-leaf count. TLA+ `LocatedAuthoritySettlement.cfg` checks exact and located authority through execution and replay. TLA+ `LocatedAuthoritySettlementOwner.cfg` checks the owner budgets (`OwnerRealizedWithinBudget`, `RejectedEventDebitsNothing`). | `LocatedAuthoritySettlementAmbientPurseUnsafe.cfg` must violate `NoAmbientAuthority`. `LocatedAuthoritySettlementUngatedOwnerDrawUnsafe.cfg` must violate `OwnerRealizedWithinBudget`. `LocatedAuthoritySettlementOwnerDrawWithoutStoredSealUnsafe.cfg` must violate `NoAmbientAuthority` (DR-68: a trigger with no stored signature cannot draw an installer purse). Rocq `nc_ungated_run_overdraws`, `nc_counting_priced_owner_usage_refuses_a_fee_only_caller` and `nc_uncounted_zero_price_work_exceeds_the_bound` refute three wrong rules. |
| Native wallet funding composes with authenticated lollipop authority, exact component-wise settlement, and replay | `wallet_funded_lollipop_slot_settles_across_deploys_and_replays` derives distinct public outer and continuation purse addresses, atomically funds both from an authenticated sponsor wallet, retains the unforgeable draw capability, proves an unauthorized public trigger cannot activate or debit the continuation, admits the configured gateway through `rho:system:deployerId`, charges outer and continuation costs to their own purses, separates the gateway fee, and compares play/replay roots; `same_deploy_stack_transfer_is_vault_backed_consumed_and_replayed` proves that candidate-created authority requires prior certified custody | Rocq `WalletFundedLollipop.v` and `VaultBackedByteAccounting.candidate_created_stack_cannot_supply_prestate_byte_capacity`; TLA+ and Apalache `WalletFundedLollipop` safe configurations; component models for runtime-bound authority, located settlement, and atomic vault settlement | Eight `WalletFundedLollipop*Unsafe.cfg` controls must respectively violate conservation, address/capability separation, gateway authentication, canonical payer attribution, funding-before-activation, outer-authority staging, exact refund, or replay equality |
| Deterministic host work is bounded without becoming an economic charge | direct interpreter tests measure all execution dimensions; state-bound play rejects before publication and restores its checkpoint; replay applies the same limit schedule, reproduces the accepted root, rejects an insufficient witness-byte limit, and bypasses a populated replay cache | [Host-work specification](host-work-budget.md); Rocq `HostWorkBudget.v` and `HostWorkExecution.v`; exhaustive TLC `HostWorkBudget` safe model; Rust properties and Loom schedules | Ten required unsafe configurations must violate order, checked-reservation, rollback, replay, shard, economic-separation, or pre-allocation invariants |
| Funding-slot bootstrap is admissible, staged, and atomic before lollipop activation | native SystemVault contract tests prove exact dual credit and prove that underfunding, invalid targets, and duplicate targets preserve the source and do not create destination vaults; client tests require both public addresses and emit one batch operation; the live shard workflow finalizes install, dual funding, unauthorized trigger, dual top-up, and authorized activation in order | Rocq `FundingSlotBootstrap.v`. G3 (DR-135) adds the installer share (`installer_share_activation_is_exact_and_conserving`, `installer_share_never_overdraws`, `unpaid_installer_share_refuses_activation`, `refused_activation_keeps_state`). G3 step S11 adds the sponsored activation (`sponsored_activation_needs_only_caller_work`). TLC and Apalache `FundingSlotBootstrap` safe configuration, whose caller purse holds only its own hold (`SponsoredActivationNeedsOnlyCallerWork`, `CallerPaysOnlyItsOwnWork`). TLC and Apalache `FundingSlotBootstrapInstallerRefusal`, in which an installer that cannot pay its share refuses the activation with no charge. Loom funding/activation, competing-funding, and top-up races | eager install, candidate self-funding, slot-only funding, partial debit, rejected target creation, an activation that ignores the installer share (`ActivationChargesTheInstallerShare`, Rocq `nc_ignored_installer_share_runs_free`), a caller limit that also counts the priced owner work (`SponsoredActivationNeedsOnlyCallerWork`, Rocq `nc_whole_run_limit_refuses_a_fee_only_caller`), and a caller that also pays the priced owner work (`CallerPaysOnlyItsOwnWork`) must each violate its named invariant; no client step may claim the grant funded until the batch deploy and result are final |
| PoS stake-vault human control is bound to the authenticated blessed deployer and fails closed on incomplete source generation | `CompiledRholangTemplate` complete/incomplete examples and `pos_vault_human_control_uses_the_authenticated_genesis_deployer_and_replays` exercise the generated contract under unauthorized and authorized signatures, exact custody movement, and replay | Rocq `PoSVaultAuthority.v`; TLC and Apalache `PoSVaultAuthority` safe configuration | the literal-controller control must violate authenticated binding and the permissive unresolved-template control must violate compilation completeness |
| Validator redemption is generation-scoped, failure-atomic, conservative, lifecycle-exact, replay-idempotent, and independent across validator keys | `redemption_restores_exact_pending_and_withdrawing_lifecycle`, `completed_withdrawal_rebond_scopes_slash_and_redemption_to_generation`, `redeem_outcomes_and_multisig_gate`, and `redeem_outcomes_are_play_replay_deterministic`; production authorization properties mutate validator identity, bond generation, outcome tag, and penalty under a reused signature | Rocq `CanonicalRevRedemption.v`, `RedemptionCustodyAtomicity.v`, and `RedemptionMintResumption.v`; TLC and Apalache `ConcurrentRedemptionCustody`; Loom conflicting, stale, invalid, retry, abort, and distinct-validator schedules | no-target-lock, ignored-generation, full-guilty, wrong-phase restoration, partial stake/fuel publication, lost receipt, and conflicting-retry overwrite controls must violate their named invariants |
| Introduction sponsorship is deterministic without granting stored interaction authority | neutral-stack and peek-restoration regressions keep `cost_authority` absent while charging the active deploy; unmetered genesis/system communication emits no authority or byte trace | 256-case registry property test; Loom atomic fallback/explicit registration and same-/different-payer registration interleavings; Rocq registry, neutral-storage, lollipop-attribution, redirect-resistance, reset, and unmetered theorems; TLC and Apalache `IntroductionAuthorityRegistry` safe configuration | conflicting registration must reject without overwriting the first payer; `IntroductionAuthorityRegistrySplitFallbackUnsafe.cfg` must violate `ResolvedMatchesCommittedRegistry`; a candidate-created stack must not increase authenticated pre-state byte capacity |
| Certification and execution share authenticated system bindings | funded deployer-ID SystemVault checkpoint/replay regression | Rocq `certification_execution_replay_share_authenticated_environment`; TLA+ `NormalizerEnvironmentRefinement.cfg`; exact state-bound rejection diagnostics | `NormalizerEnvironmentRefinementEmptyUnsafe.cfg` must violate `CertificationExecutionReplayUseSameEnvironment` |
| Physical allocation is stack-safe and semantically identical | 4,096-event allocator regression and unchanged high-fanout play/replay stress test | mixed-event exact-debit/order proptest; Rocq `worklist_solutions_refine_recursive` and canonical-first theorem; TLA+ independent allocator interleavings | `PhysicalSettlementWorklistRecursiveUnsafe.cfg` must violate `NativeStackBound` |
| Same-configuration located authority exists before sibling reduction, but future continuation authority does not | paired multi-threaded RSpace-order regressions plus the one-core Casper same-deploy transfer reproducer | TLC checks safety and liveness; Apalache symbolically checks the complete eight-step play/replay horizon; Rocq proves phase conservation, causality guards, scheduler-preference independence, and replay equality | `ParallelStackMaterializationUnsafe.cfg` must schedule the sibling first and violate `CausallyFundedProgramIsAccepted` |
| Certified promotion preserves every committed state transition while distinguishing causal and state support | `finalizer_rejects_dag_descendant_without_state_lineage` proves a stale candidate passes both exact certificates before the current-LFB gate rejects it; `causal_merge_vote_cannot_certify_a_rejected_parent_state` and `finalizer_rejects_causal_certificate_without_state_support` prove a rejected parent passes the original causal certificate but fails the state certificate; exact metadata/wire tamper tests and the real conflicting-deploy replay regression prove the successor retains the finalized value | arbitrary positive recurrence, restoration, state-frontier, and state-support proptests; all six three-parent orders and repeated majority rounds; Rocq `finalized_floor_state_effect_provenance_correct`, `finalized_floor_state_lineage_correct`, and `finalized_floor_state_support_refines_causal_certificate`; complete TLC state spaces; Apalache safe checks through bound 8 | state-lineage controls must reproduce stale and rejected-parent promotion; the union-parent provenance controls must reproduce omitted-effect resurrection |
| Causal parent selection cannot build below its captured LFB state | `empty_valid_parent_set_falls_back_to_last_finalized_block`, `parent_selection_prunes_dag_covered_parents`, and the merge-rebase regressions | Rocq `finalized_floor_rebased_parent_selection_correct` plus `finalized_floor_node_local_product_lifting_correct`; TLC exhausts 17,169 generated / 808 distinct local asynchronous states to depth 10 while checking causal coverage, input retention, and liveness; Rocq lifts preservation, independent-action commutation, and enablement framing to arbitrary node schedules; the explicit three-validator model covers interacting races; the node-local Apalache projection checks every invariant through bound 10 | floor-unprotected TLC and Apalache configurations must violate `Inv_ProposalPreservesSnapshotFloor` after certificate-driven LFB advancement |
| A dual-certified state is discoverable even when secondary to every parent | exact-`FTT=0.1` promotion example, all six parent orders, state-rejection control, and unchanged complete 132-block finalizer regression | generated branch/post-merge depth and parent-order property; Rocq `finalized_floor_certified_promotion_correct`; TLC/Apalache `CertifiedFloorPromotion` safe model | main-spine-only TLC/Apalache configurations must violate complete-evidence promotion |
| Optimized latest-message coverage preserves the exact clique decision | malformed non-descending edge rejection and linear/multi-parent/changed-snapshot reuse examples | generated pairwise coverage, supporter, corresponding-weight, and clique-verdict equivalence; Rocq `finalized_floor_latest_message_coverage_correct` and `finalized_floor_linear_snapshot_reuse_correct`; TLC/Apalache `LatestMessageCoverage` | unordered worklist must violate `Inv_NoLateCoverage`; broad reuse across a multi-parent parent must remain disabled |
| Durable finalizer materialization agrees with the all-parent proposal floor | strict 8-of-16 rejection, state-rejected sibling exclusion, state-certified secondary-parent selection, split/reconverged tips, advancement from the selected floor, and the complete finalizer group | exhaustive pairwise candidate oracle; Rocq `FinalizerFloorMaterialization.v` and `finalized_floor_materialization_target_alignment_correct`; TLC/Apalache `FinalizerFloorMaterialization`; frozen-target/latest-message Loom interleaving | main-parent-only discovery must violate `Inv_FinalizerDiscoversCandidate`; causal-only target substitution must violate `Inv_SelectedTargetBindsRequestedCertificate` |
| Snapshot selection waits for complete state-provenance closure | off-parent latest-message floor materialization and state-preserving fork-choice examples with no cache pre-seeding | Rocq `finalized_floor_snapshot_materialization_correct`; complete TLC interleaving/liveness state space; Apalache safe check through bound 8 | parent-only TLC/Apalache configuration must violate `Inv_SelectedSnapshotHasCompleteProvenance` |
| Restore-horizon context capture preserves cost consensus | full-history/restored certified-context equality example, missing-live fail-closed example, identity/heldness property test, and storage-read regressions | Rocq `RestoreHorizonCertifiedContext.v`; TLC `RestoreHorizonCertifiedContext` complete state graph; Apalache safe bound 5 | slot deletion, stake deletion, heldness classification, and blanket missing-history abstention must violate their named invariants |
| Finite located OSLF checking preserves the evidence boundary | `accounting/oslf.rs` examples and disjoint-surface property test; generic `OslfResourceLogic<G>` conformance; native Rho candidate-supply regression | Rocq `CAOSLFSpatialModal.v` and extended `GSLTOSLFCapstone.v`; TLC safe model; Apalache safe check through both independent spends | five unsafe configurations must violate linear no-contraction, linear no-weakening, location isolation, modal-evidence soundness, or authenticated-funding-only respectively |
| Verification scratch has one aggregate owner and never consumes host tmpfs after the run | `check-cost-accounted-rho-scratch.sh` creates a leaked-LMDB-shaped child in a subprocess that exits with an error, changes working directory like a Cargo build script, and asserts the exit trap removes it | the helper canonicalizes the repository-backed parent before export; the deletion-target guard rejects the parent itself; every child gate inherits one absolute `TMPDIR` | retaining any `tmp.*` child, exporting a relative path, or accepting the parent as a cleanup target fails the gate |

The aggregate proof gate compiles every Rocq theory, runs `rocqchk`, prints the
assumptions of each headline theorem, and rejects admitted statements or
incompletion markers. The TLA+ runner requires both the safe models and the
named counterexamples; an unsafe configuration that unexpectedly passes is a
failed verification run.

### D.3 Verification scratch lifetime

The aggregate runner owns one verification scratch directory below
`target/verification/cost-accounted-rho/` and exports it as `TMPDIR` before it
starts any child gate. A **verification scratch directory** is disposable
storage used by compilers, model checkers, and test-only LMDB environments; it
is not a protocol artifact or retained proof result. The runner removes that
directory through its exit trap after success, failure, or an interrupt.
The helper resolves the parent to an absolute physical path before exporting
`TMPDIR`; Cargo build scripts and nested proof tools may change their working
directory without changing the scratch identity or escaping the cleanup guard.

This ownership boundary is required because Casper's integration-test support
shares one LMDB environment per test process. The environment path is retained
by a process-global value so every test in that process can reuse the same
named databases. Process-global Rust values are not destructed at process
termination, so relying on the `TempDir` destructor leaks one directory per
test binary. Without an aggregate owner, a complete verification campaign can
therefore retain gigabytes in the host's default temporary filesystem. On a
machine where `/tmp` is `tmpfs`, that retained data consumes RAM and can turn a
normally bounded finalizer regression into an apparent liveness failure.

The resource contract is consequently:

1. the aggregate runner creates the scratch root on repository-backed storage;
2. every child inherits the exact same `TMPDIR` unless it creates and cleans a
   stricter nested directory;
3. test processes may share LMDB state only within their own process lifetime;
4. the aggregate runner removes the complete scratch tree after all children
   terminate;
5. persistent logs and proof outputs remain under their named `target/`
   directories, outside the disposable tree.

The finalizer's causal clique calculation, state-preserving certificate, and
majority threshold are intentionally unchanged by this resource repair. The
complete-candidate regression must pass with the same selected block in a
fresh repository-backed scratch directory; no timeout, candidate cap, reduced
history, or relaxed certificate is an acceptable substitute.

### D.4 Completed block-heap lifetime

Rust destruction and semantic evidence collection do not imply that glibc has
returned free replay pages to the operating system. The node therefore closes
one allocator boundary after every completed incoming processing task by default
and after every local proposal attempt. The incoming boundary is owned only by
`BlockProcessorInstance`; the former duplicate call inside `BlockProcessor`
was removed so one completion cannot advance two conflicting counters.

The bounded counter resets at its configured interval rather than relying on a
wrapping total-completion count. Concurrent completions linearize through a
compare-and-exchange loop, and the production default interval is one. The
operation is Linux/glibc-specific and semantically inert: it cannot observe or
change the RSpace root, cost witness, SystemVault, merge vector, DAG, clique,
or finalized floor. The abstract retained-heap envelope, required unsafe
counterexample, platform limitation, metrics, and operator procedure are
specified in [Block-Heap Lifecycle and Reclamation](cost-accounting-impl/block-heap-lifecycle.md).

### D.5 Validator-redemption custody transaction

A slash quarantines the validator's current bond generation and records the
exact lifecycle phase from which custody was removed. Redemption is a
governance system deploy, not an ordinary wallet operation. The node verifies a
domain-separated secp256k1 multisignature over the validator key, target bond
generation, outcome tag, and penalty. The PoS contract additionally requires
the blessed system authority before it can coordinate the PoS lifecycle and
SystemVault custody transition.

Let $`b`$ and $`r`$ be quarantined bond and reward, $`f`$ be quarantined fuel,
and $`p`$ be the guilty penalty. A successful transaction has exactly one of
these dispositions:

| Outcome | Stake disposition | Fuel disposition | Lifecycle and minting |
| --- | --- | --- | --- |
| Vindicated | Preserve $`b+r`$ and restore it to its recorded custody path | Preserve $`f`$ | Restore exactly `Bonded`, `PendingWithdraw`, or `Withdrawing`; remove only this validator's mint halt |
| Guilty | Require $`0 \leq p < b`$; restore $`b-p+r`$ and move $`p`$ to cooperative stake custody | Move $`\min(p,f)`$ to cooperative fuel custody and restore the remainder | Restore the exact recorded phase; remove only this validator's mint halt |
| Burned | Move $`b+r`$ to the burned-stake ledger | Move $`f`$ to the burned-fuel ledger | Enter `Burned`; retain the mint halt |

The user's wallet balance is outside this adjudication and cannot be used as an
implicit source or sink. Each accepted branch preserves the corresponding
canonical totals:

```math
b+r+w+c_s+d_s = b'+r'+w'+c_s'+d_s'
```

```math
f+c_f+d_f = f'+c_f'+d_f'.
```

Here $`w`$ is liquid wallet custody, $`c_s,c_f`$ are cooperative custody, and
$`d_s,d_f`$ are burned ledgers. The physical PoS-vault balance continues to
cover the live bond-plus-reward claim. Redemption itself never mints REV or
fuel and never rewrites the epoch-mint receipt ledger. Vindication and partial
guilt merely remove the target's halt, allowing one later, fresh epoch mint;
replay of an already recorded epoch remains an identity operation.

The implementation follows this transaction boundary:

```text
resolve(request):
    verify blessed-system authority and multisignature quorum
    reject unless request.generation equals the quarantined generation
    if an identical receipt exists, return the committed result
    if a different receipt exists, reject without mutation
    acquire only the target validator's resolution ownership
    capture its version, quarantine origin, PoS custody, and fuel custody
    stage the selected stake, fuel, and lifecycle disposition
    reject a Guilty penalty that consumes the complete bond
    commit every staged component and the receipt at one checkpoint
    release target ownership
    on any failure, publish none of the staged state and release ownership
```

The ownership key is the validator incarnation `(public key, bond generation)`.
Ordinary epoch changes do not create a new incarnation. Only a completed
withdrawal followed by a fresh bond advances the generation, so delayed
evidence or redemption for an old incarnation is effect-free. Transactions for
the same key linearize at the receipt/version boundary, while transactions for
distinct validator keys commute and do not share a global lock.

`ConcurrentRedemptionCustody.tla` independently schedules slash, staged stake,
staged fuel, PoS restoration, commit, abort, retry, stale-generation requests,
and distinct-validator resolution. TLC exhausts the full staged graph;
Apalache checks the complete single-transaction/retry horizon and independently
reaches the two-commit missing-lock counterexample. Its unsafe controls demonstrate why the
target lock, generation check, strict partial-guilt bound, exact origin, atomic
stake/fuel publication, durable receipt, and conflict rejection are all
necessary. The Rocq refinements quantify conservation, failure atomicity,
physical custody coverage, exact restoration, idempotence, and distinct-key
commutation. Loom explores the corresponding Rust memory interleavings, while
the production Rholang tests compare play and replay roots and balances.

## Appendix E — Atomic epoch issuance refinement

### E.1 Transaction state

An epoch close starts from committed state $`C`$. Prepared state $`P`$
contains candidate rewards, withdrawals, active membership, and custody.

Let $`f`$ be the retained frontier. Let $`e`$ be the candidate epoch.

Let $`E(P)`$ contain validators that are active and not halted. Let $`m`$ be
the epoch issuance amount.

The committed transition is:

```math
\operatorname{close}(C,P,m)=
\begin{cases}
P[E(P)\mapsto +m, f\mapsto e],
& \text{when }e\text{ is new and every mint succeeds},\\
P[f\mapsto f],
& \text{when }e\leq f,\\
C,
& \text{when }e\text{ has a gap or one mint fails}.
\end{cases}
```

A new epoch satisfies $`f=-1 \land e\in\{0,1\}`$ or
$`f\geq 0 \land e=f+1`$. Later bootstrap values are invalid.

When $`m=0`$, the transition advances the frontier without calling the
positive-only mint primitive. Every balance remains unchanged.

Logical per-validator receipts remain proof variables. Production stores only
the frontier because canonical close publication is collective and atomic.

### E.2 Executable boundary

The implementation uses the existing close-block system-deploy checkpoint. It
does not add a SystemVault batch API or a consensus-wide lock.

```text
close_epoch(pre_state):
    prepare rewards, withdrawals, and active membership
    derive the candidate epoch and read mintedThroughEpoch
    if the epoch is complete, publish prepared non-mint effects
    if the epoch skips a required frontier, return failure
    for each eligible validator in canonical PoS order:
        if issuance is zero, continue
        otherwise call authenticated protocolMint
        if the call fails, stop and return failure
    set mintedThroughEpoch to the candidate epoch
    publish one final checkpoint
    on any failure, reset the runtime to pre_state
```

The proposer propagates the failed checkpoint result. Therefore, failed epoch
state cannot enter a block, DAG index, replay cache, or finalization input.

### E.3 Formal obligations

`EpochMintAtomicity.v` proves the unbounded arithmetic and transition laws. The
proof has no admitted theorem.

`EpochMintAtomicity.tla` explores all interleavings for three validators. TLC
and Apalache check positive and zero issuance.

`MintedEpochRetention.v` proves bootstrap, frontier monotonicity, contiguous
advancement, failure identity, restart preservation, and constant storage.

`MintedEpochFrontier.tla` schedules two validators across sibling close, bond,
slash, redemption, restart, duplicate, and gap transitions.

The safe TLC model contains 13,985 distinct states and reaches depth 15.

Apalache checks every epoch value from genesis through length four. A separate
inductive configuration checks every transition from every invariant state.

Together, the Apalache checks establish the base case and invariant closure.
Rocq removes the finite epoch-domain bound.

The epoch-close atomicity model has six unsafe variants:

| Unsafe variant | Required violation |
| --- | --- |
| Swallow one failed mint | Complete issuance before commit |
| Publish an early balance | No partial balance publication |
| Publish an early receipt | No partial receipt publication |
| Omit runtime rollback | Exact abort restoration |
| Replay only a mint prefix | Play and replay equality |
| Call strict mint with zero | Zero-issuance completion |

The bounded frontier model has eight unsafe variants:

| Unsafe variant | Required violation |
| --- | --- |
| Initialize at epoch zero | Production epoch-one bootstrap |
| Reject epoch-one bootstrap | Production epoch-one bootstrap |
| Accept a skipped epoch | Contiguous frontier advancement |
| Publish both sibling mints | One collective close effect |
| Drop both sibling mints | One collective close effect |
| Credit a late bond retroactively | Boundary membership isolation |
| Clear the frontier during redemption | Lifecycle frontier preservation |
| Mint a redeemed validator retroactively | No historical catch-up issuance |

Loom explores concurrent target completion, failed completion, duplicate
completion, retry, sibling publication, bootstrap, and gap rejection. One root
publication exposes only old or complete state.

Generated Rust cases compare the implementation-shaped fold with an atomic
specification and a full logical receipt history. The cases vary balances,
eligibility, order, failure, retry, replay, bootstrap, gaps, and lifecycle.

Native PoS tests force overflow at every validator position. They compare the
complete runtime root and every SystemVault balance before and after failure.

The tests then remove the overflow condition and retry. They require one exact
credit, deterministic replay, duplicate-close idempotence, gap rejection, and
consecutive frontier advancement.

The multi-parent regression creates two valid boundary siblings. Their merged
state must contain one exact validator credit on every node.

### E.4 Focused verification commands

```bash
coqc -Q theories CostAccountedRho theories/EpochMintAtomicity.v
coqc -Q theories CostAccountedRho theories/MintedEpochRetention.v
scripts/check-cost-accounted-rho-tla-invariants.sh --filter EpochMintAtomicity
scripts/check-cost-accounted-rho-tla-invariants.sh --filter MintedEpochFrontier
scripts/check-cost-accounted-rho-apalache.sh --filter epoch-mint
scripts/check-cost-accounted-rho-apalache.sh --filter minted-epoch-frontier
cargo test -p casper --test epoch_mint_atomicity_property_spec
cargo test -p casper --test bond_issuance_lifecycle_property_spec
cargo test --manifest-path formal/loom/cost_accounting/Cargo.toml --test loom_epoch_mint_atomicity
cargo test -p casper epoch_mint_frontier_
cargo test -p casper epoch_mint_failure_rolls_back_every_validator_and_retries_exactly_once
cargo test -p casper zero_epoch_mint_records_completion_without_balance_change
cargo test -p casper sibling_epoch_closes_publish_one_validator_mint
```

## Appendix F — Proposal checkpoint admission recertification

### F.1 State boundary

A proposal attempt owns one immutable candidate window. The window contains a
canonical raw-user prefix and every protocol-required dummy.

State-bound admission maps the complete window to admitted, rejected, and
deferred classes. The certificate binds each candidate identity and the
authenticated execution context.

Checkpoint failure invalidates that complete attempt. A smaller retry receives
a new generation, window, classification, certificate, and root chain.

Only one successful generation can supply block contents. That generation
also supplies terminal rejection evidence and storage removal decisions.

Deferred candidates remain in storage. Raw users outside the selected prefix
also remain in storage.

### F.2 Formal obligations

`CheckpointAdmissionRecertification.v` quantifies over arbitrary candidate
types, classifiers, candidate lists, and retry limits.

The classifier receives the complete window. This rule permits aggregate
authority and validator-fuel capacity to change classifications between attempts.

The canonicalizer processes the raw-user prefix and all dummy candidates
together. Therefore, the proof does not assume that dummy candidates sort last.

The Rocq development proves complete partitions, pairwise disjoint classes,
canonical subsequence order, exact root-chain length, and raw-prefix
selection.

It also proves single-generation publication, failed-attempt atomicity,
deferred retention, strict retry decrease, and well-founded retry termination.

`CheckpointAdmissionRecertification.tla` schedules two validators
independently. Each validator owns its generation, window, certificate,
storage, settlement, and publication state.

The safe model requires exact state-bound classification and peer
recomputation. It also requires strict progress without a global validator
lock.

Twelve negative controls isolate these defects:

| Defect | Required violation |
| --- | --- |
| Reuse an old certificate | Current certificate generation |
| Preserve old rejections | Complete certified partition |
| Drop final rejections | Complete published partition |
| Recertify admitted candidates only | Complete certified partition |
| Change authenticated context | Frozen certificate context |
| Shrink the earlier admitted set | Canonical raw-user prefix |
| Drain the original candidate set | Exact terminal user drain |
| Publish before checkpoint success | Failed-attempt publication exclusion |
| Convert deferred candidates to rejected | Peer recomputation equality |
| Use arrival order | Canonical raw-user prefix |
| Share mutable attempt state | Validator independence |
| Keep the same retry limit | Strict retry decrease |

The TLA+ model explores retry generations and validator interleavings.

The Loom model explores the production shared-storage boundary. It checks
atomic terminal drain, failed-attempt custody, invalid partitions, and
independent validator storage.

The Rust property varies every candidate disposition and class order. It
requires a complete, unique, canonical partition.

The forced integration retry places one rejected user inside the retained
prefix and another rejected user outside it. The test rejects stale terminal
evidence and verifies suffix retention, settlement, and peer replay.

### F.3 Focused verification commands

```bash
coqc -Q formal/rocq/cost_accounted_rho/theories CostAccountedRho formal/rocq/cost_accounted_rho/theories/CheckpointAdmissionRecertification.v
scripts/check-cost-accounted-rho-tla-invariants.sh --filter CheckpointAdmissionRecertification
scripts/check-cost-accounted-rho-apalache.sh --filter checkpoint-
cargo test --manifest-path formal/loom/cost_accounting/Cargo.toml --test loom_checkpoint_admission_recertification
cargo test -p casper state_bound_partitions_are_complete_disjoint_and_canonically_ordered
cargo test -p casper --test mod blocks::checkpoint_replay_spec::nonretryable_checkpoint_failure_returns_no_created_block -- --exact
cargo test -p casper --test mod blocks::checkpoint_replay_spec::forced_prefix_shrink_replays_the_canonical_retained_batch -- --exact
cargo test -p casper --test mod blocks::checkpoint_replay_spec::forced_shrink_publishes_only_final_window_rejections -- --exact
```

*E Pluribus Potentia*
