# Reified RSpaces design

This document describes how the campaign builds Reified RSpaces in the node.
Each phase of the campaign added a part, and the [README](README.md#campaign-phases) lists the phases.
Phase P1 wrote the [substrate](#substrate) section, which describes the storage layer of spaces in `rspace++`.
Phase P4 wrote the first parts of the section [Native spaces](#native-spaces), for the family `hashmap:queue`.
Phases P5 to P9 added the parts N11 to N19, and part N20 describes the persistence and the recovery of space state.
Part N21 describes the seams of a [space kind](glossary.md#space-kind), which decisions [138](decision-register.md#decision-138) to [148](decision-register.md#decision-148) fixed after the phases.

The section [The `ca-canary` base](#the-ca-canary-base) describes the move of the base to `ca-canary` and what it adds ([decision 153](decision-register.md#decision-153)).

Read the [glossary](glossary.md) first, because this document uses its terms and links to its entries.
The [decision register](decision-register.md) is normative, and this document follows it.

## Substrate

The substrate is the part of `rspace++` through which a [space agent](glossary.md#space-agent) reads and changes the state of a [space](glossary.md#space).
It consists of three new source files and four one-line edits of existing `rspace++` files ([decision 19](decision-register.md#decision-19)).
This section describes the substrate as phase P1 delivers it, after three fix rounds that followed an independent review.

The fix rounds introduced the fix rules FR-1 to FR-10.
The second round amended four of them, as FR-1', FR-5', FR-7', and FR-9'.
The comments of the code and the model maps cite the rules by these names, and Table S0 lists them.

| Rule | Subject | Section |
|---|---|---|
| FR-1, FR-1' | One canonical order for each channel group. FR-1' allows a repeated channel ([decision 28](decision-register.md#decision-28)). | [S5.5](#s55-canonical-order-fr-1) |
| FR-2 | Every map and set of the substrate uses the store identity of a channel. | [S2](#s2-defined-terms) |
| FR-3 | Replay pairs a fire only under its trigger key. | [S5.3](#s53-verify-fr-3) |
| FR-4 | A transaction holds the lock stripe of every channel that it touches. | [S5.6](#s56-lock-coverage-fr-4) |
| FR-5, FR-5' | At most one transaction commits under each parent order in one evaluation scope. | [S5.7](#s57-parent-tracking-fr-5) |
| FR-6 | The counter arithmetic is checked. | [S4](#s4-counter-timing) |
| FR-7, FR-7' | The commit checks run in every build profile, and their cost grows only with the changed entries. | [S5.2](#s52-commit), [S10](#s10-limits) |
| FR-8 | The sweep counts what it removes and keeps the replay bookkeeping. | [S5.4](#s54-sweep) |
| FR-9, FR-9' | A nested transaction or sweep in one task fails closed. | [S7](#s7-locking-and-ordering) |
| FR-10 | A peek fire does not store the sent value, and the agent re-offers it ([decision 30](decision-register.md#decision-30)). Since [decision 45](decision-register.md#decision-45), a peek fire also removes its stored records as the host does, and the agent stores them again. | [S5.8](#s58-peek-re-offer-fr-10) |

### S1. Purpose and the rule of no new ISpace surface

A space is a tuple space in the sense of Linda [[Gel85](#ref-gel85)], which a Rholang program creates and uses through sends and receives [[MR05](#ref-mr05)].
It persists as ordinary data and continuations at [storage channels](glossary.md#storage-channel) in the one [RSpace](glossary.md#rspace) of the node ([decision M-2](decision-register.md#m-2)).
So each space operation must act as a [host operation](glossary.md#host-operation) of an equivalent Rholang program.
It must make the same charges, log the same events, and make the same store changes, in the same order.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a space operation makes the charges of the host operation of `ca-canary` ([CA4](#ca4-cost-mapping)). Before, it made the same accounting observer calls as the host operation.*
Then the existing checkpoint, replay, merge, and charging machinery covers spaces, and the consensus code does not change ([decision 18](decision-register.md#decision-18), [M-3](decision-register.md#m-3)).

The substrate gives a space agent this equivalence.
The agent reads a [staged view](glossary.md#staged-view), decides the [outcome](glossary.md#outcome) of each operation, and stages whole operations in a [space transaction](glossary.md#space-transaction).
The substrate validates each operation when the agent stages it.
At commit, it applies the operations with the calls of the host operations, in the host order ([S3](#s3-host-equivalence)).
It owns these call sequences, so an agent cannot break the equivalence with a raw write or a raw log call ([decision 19](decision-register.md#decision-19), D2).

The public surface has three parts, all in [space_store_handle.rs](../../../rspace++/src/rspace/space_store_handle.rs):

- `SpaceTxnHost<C, P, A, K>` is a trait that each concrete host implements. `RSpace` implements it for play (`rspace++/src/rspace/rspace/space_play.rs:269`). `ReplayRSpace` implements it for rigged replay, and `ReportingRspace` for reporting (`rspace++/src/rspace/replay_rspace/space_replay.rs:1039`, `1080`). Its methods are `mode`, `matcher`, `begin`, `begin_phase_a`, `root_leaf_record_count`, `sweep_volatile`, and `park` (`rspace++/src/rspace/space_store_handle.rs:702-771`).
  *Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the replay hosts implement the trait again, with `park` ([CA2](#ca2-rigged-replay-order)). Before, `NativeSpaceHost` implemented it for native replay, the replay hosts did not implement it, and the method `wait_changed` took the place of `park`.*
- `SpaceStoreHandle<C, P, A, K>` is a struct over a shared host. From P4, the runtime keeps one handle for each host. Every transaction and every sweep starts through the handle, which refuses nested use and records the committed parent orders.
- `SpaceTxn<C, P, A, K>` is a trait for one open transaction. It offers the reads of the staged view, the lookups of replay, the staging methods `produce` and `consume`, and `commit`.

The type parameters are the channel `C`, the pattern `P`, the datum `A`, and the continuation `K` of the host.
The traits stay generic, because `rspace++` cannot name the `Par` type of the `models` crate (decision 19, D2).
Rholang uses the instance over `Par`, `BindPattern`, `ListParWithRandom`, and `TaggedContinuation`.
The test `reified_space_txn_host_bounds_hold_for_par_hosts` builds a handle over each host of this instance and commits an empty transaction.

**No new `ISpace` surface.** Spaces are not `ISpace` implementors ([I-1](decision-register.md#i-1)).
The substrate adds no method to `ISpace`, and it changes no `ISpace` implementor.
`RSpace` implements `SpaceTxnHost` in the child module `space_play`, and `ReplayRSpace` and `ReportingRspace` implement it in the child module `space_replay` (`rspace++/src/rspace/replay_rspace.rs:47`).
A child module can use the private items of its parent module, so no host item changes its visibility ([M-4](decision-register.md#m-4)).
The one exception is the field `replay_rspace` of `ReportingRspace`, which became `pub(crate)` (`rspace++/src/rspace/reporting_rspace.rs:145`), so that the reporting host can delegate to its inner replay space.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the module `space_replay` compiles again, and it holds the rigged replay host. Before, since [decision 90](decision-register.md#decision-90), its module line was a comment, so the implementations for the replay hosts did not compile. No compiled code outside `reporting_rspace.rs` read the field.*

Table S1.1 lists every edit of an existing file that the substrate makes on `ca-canary`.
The base edit register gives the reason of each edit ([CA5](#ca5-base-edit-register)).

| File | Edit |
|---|---|
| `rspace++/src/rspace/mod.rs` | Adds `pub mod space_store_handle;`. |
| `rspace++/src/rspace/rspace.rs` | Adds `mod space_play;`. |
| `rspace++/src/rspace/replay_rspace.rs` | Adds `mod space_replay;` (line 47) and the field `order` with the order state of rigged replay (line 82). `rig` builds the order state again from each rigged log (lines 437-439), and `check_replay_data` reports each ticket that is left (lines 486-504). |
| `rspace++/src/rspace/reporting_rspace.rs` | Makes the field `replay_rspace` `pub(crate)`. |
| `scripts/audit/check-rocq-line-refs.sh` | None. The script of `ca-canary` does not list the Reified theories. |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): `replay_rspace.rs` also gets the order state, and the audit script has no edit. Before, the table listed the P1 edits of the old base. They added only the module line to `replay_rspace.rs`. They also replaced the validator tree of the audit script with the Reified theories ([decision 14](decision-register.md#decision-14)). The footprint policy `p1` checked these edits ([S8](#s8-what-is-unchanged)).*

Table S1.2 lists the new source files.

| File | Content |
|---|---|
| `rspace++/src/rspace/space_store_handle.rs` | The public API, the staged view `TxnView`, the staging core `TxnCore`, the commit loop, the event correlation, and the sweep. |
| `rspace++/src/rspace/rspace/space_play.rs` | The play backend `PlayBackend`, and `SpaceTxnHost` for `RSpace`. |
| `rspace++/src/rspace/replay_rspace/space_replay.rs` | The order state `OrderState` of rigged replay, the replay backend `ReplayBackend`, and `SpaceTxnHost` for `ReplayRSpace` and `ReportingRspace`. |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): `space_replay.rs` compiles, and it holds the order state of rigged replay. Before, since [decision 90](decision-register.md#decision-90), its module line was a comment, so none of it compiled.*

Figure S1 shows the components of Reified RSpaces.
It draws the substrate of P1 in detail, with its links to the host.
It draws the modules of the later phases at the level of their files.

![Components of Reified RSpaces in layers, from the top to the bottom. Callers: a deploy program, the code of a user agent (P8), Casper, which plays and replays each deploy and does not change, and the node setup, which installs the VectorDB services of a validator (P6). Frontend (P2, P3): the parser of the branch feature/reified-rspaces-ca-canary gives a syntax tree to the normalizer arms, which call the builders and the validators of the syntax layer models/src/rust/reified/ and give a normalized Par to the runtime constructors. Interpreter of ca-canary with hook lines: the runtime constructors of rho_runtime.rs bind a space runtime over the RSpace of each play, replay and reporting runtime, and they evaluate the term in the reducer (reduce.rs, util/mod.rs). The system processes embed and ann are non-deterministic processes. Reified runtime rholang/src/rust/interpreter/reified/: the reducer calls the hooks with the routing and the scope (reducer_hooks.rs, route.rs, scope.rs, execution.rs), and it calls the system processes (factories, HANDLE_OP, getSpaceAgent, assertEqual, rho:lang:vector). The hooks scan each send with the Seq send rule, and they give each space operation and each root evaluation to the runtime (runtime.rs). For an agent route, user_agent.rs translates the operation into gensym, produce and consume calls on the code of a user agent, which calls MATCHER_OP, SINK_OP and handles. The system processes submit factory and handle jobs, use the factory and the exact numbers, and call the VectorDB services for embed and ann. Spaces rholang/src/rust/interpreter/spaces/: the runtime runs each job on the space agent and its engine. The agent uses the disciplines, the outer stores with the PathMap modules, the records, ids and Seq claims, the theories, and the costs and charges, and it gives the receipt of each commit to the mirror capture. In play, the batch of each commit reaches the VectorDB services, which write to and query the ChromaDB service and the SBERT embedder, outside every state root. The disciplines use the exact numbers of tensor/. Substrate of P1: the agent begins a transaction on the SpaceStoreHandle and reads, stages and commits on the HostTxn, and the runtime calls begin_evaluation_scope and sweep_volatile on the handle. The SpaceStoreHandle holds the shared HandleState, which records the open contexts (FR-9) and the committed parent orders (FR-5'). Through the SpaceTxnHost trait the handle opens a HostTxn, which holds the TxnCore (the staged view TxnView keyed by the store identity Blake2b256 of the bincode of a channel, the counter view, the lock coverage, the installed guard, the cursor of rigged replay with the recorded row of each operation, the staged operations with their staged effects, and the charges of the host operations). The trait also runs sweep_volatile_channels, which removes the data rows of the volatile channels only. The trait methods are mode, matcher, begin, begin_phase_a, root_leaf_record_count, sweep_volatile and park. The commit, commit_staged, runs each operation through a mode backend with the issue and result charges of SpaceOpCharges, and operation i runs under parent ++ [(i, 2)] only when a test installs an order scope: PlayBackend for play, with the issue, search and result charges of each row, or ReplayBackend for rigged replay and reporting, with the order rule R0 to R7, the tickets of the jobs and the cut rule. The HostCharges of charges.rs charge through ChargingRSpace and the CostManager. RSpace, ReplayRSpace and ReportingRspace implement the trait, and ReportingRspace delegates to its inner replay space. Bottom: the host of ca-canary, which changes only by the base edits of CA5: RSpace with its logs and produce counters, ReplayRSpace with rig, the order state and check_replay_data, ChargingRSpace and the CostManager with check_nesting, the issue charge, search_charge, handle_result and left_in_space_match, the lock stripes, the event log and the replay table with its bindings, above the hot store with history read-through and the history trie. A note lists the unchanged code of ca-canary: ISpace, ispace_impl.rs, hot_store.rs, trace, serializers, history, merger and casper/src, and it refers to the base edit register (CA5) for each other edit.](diagrams/01-substrate-components.svg)

*Figure S1. Source: [diagrams/01-substrate-components.puml](diagrams/01-substrate-components.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

**Callers.** In P1, no production path calls the substrate, so ordinary execution does not change ([S8](#s8-what-is-unchanged)).
Phase P4 captures a handle in the runtime, and its space agents call the handle.
The reducer calls `begin_evaluation_scope` at the entry of each root evaluation (P4), and `sweep_volatile` at its end (P7).
Both calls go in `DebruijnInterpreter::inj` (`rholang/src/rust/interpreter/reduce.rs:649-681`), through `begin_root_evaluation` and `end_root_evaluation` (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:309-332`).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): the reducer of `ca-canary` has one entry, `inj`. Before, both calls went in `ReducerCore::inj_with_observation` and `ReducerCore::inj` (decision 19, D1).*

### S2. Defined terms

Table S2.1 gives the terms of this section in short form.
Each term links to its glossary entry, which gives the full definition.

| Term | Meaning in the substrate |
|---|---|
| [Host operation](glossary.md#host-operation) | A produce, a consume, or a COMM event that the host RSpace performs for ordinary Rholang. |
| [Outcome](glossary.md#outcome) | Store or Fire for a produce, and Park or Fire for a consume. The agent decides it, and the substrate checks it. |
| [Staged view](glossary.md#staged-view) | The hot store with the effects of the staged operations applied. Each map of the view uses the store identity as its key. |
| [COMM](glossary.md#comm-event) | The event of one synchronization: the consume identity, the sorted produce identities, the peeks, and the times-repeated map. |
| [Counter](glossary.md#produce-counter) $`\kappa`$ | The produce counter: the non-persistent produces of one identity since the node last took the event log. |
| [Times-repeated](glossary.md#times-repeated) | The map from each produce of a COMM to its counter value at the COMM. |
| [Operation order](glossary.md#operation-order) and [sub-order](glossary.md#sub-order) | The name of one recorded RSpace operation, and the key $`\mathit{parent} \mathbin{+\!\!+} [(i, 2)]`$ of operation $`i`$ of a transaction under a parent order ([S5.7](#s57-parent-tracking-fr-5)). |
| [Binding](glossary.md#binding) | An entry of the replay table that links an IO event of the play log to a COMM of that log. |
| [Pairing](glossary.md#pairing) | Superseded on `ca-canary` by the recorded rows of rigged replay ([decision 156](decision-register.md#decision-156)). In P1, the replay step that matched a fire with one free recorded occurrence of its COMM, under the trigger key. |
| [Retention](glossary.md#retention) | Superseded by [decision 45](decision-register.md#decision-45). A peek fire kept the stored records that it binds in place. |
| [Re-offer](glossary.md#re-offer) | The second produce of a datum that a peek fire did not store. |
| [Re-store](glossary.md#re-store) | The second store of a stored record that a peek fire removed, in the same transaction ([decision 45](decision-register.md#decision-45)). |
| [Volatile channel](glossary.md#volatile-channel) | A storage channel with a lowercase KIND, which lives for one deploy. |
| [Sweep](glossary.md#sweep) | The removal of the volatile channels of a deploy at its end. |
| [Canonical group](glossary.md#canonical-group) | A channel group whose store identities are non-decreasing. |
| [Store identity](glossary.md#store-identity) | The hash $`\mathrm{Blake2b256}(\mathrm{bincode}(c))`$ of a channel $`c`$, and the list of these hashes for a group. |
| [Lock coverage](glossary.md#lock-coverage) | The transaction holds the stripe of each touched channel in each phase that the host operation locks. |
| [Evaluation scope](glossary.md#evaluation-scope) | One root evaluation of a deploy. The tracker of committed parent orders resets at its start. |

Table S2.2 gives the related terms that this section also uses.

| Term | Meaning in the substrate |
|---|---|
| [Trigger event](glossary.md#trigger-event) | The IO event of the operation that fires. Its key in the replay table is the trigger key. |
| [Unpaired fire](glossary.md#unpaired-fire) | Superseded on `ca-canary` by the recorded rows of rigged replay ([decision 156](decision-register.md#decision-156)). In P1, a replay fire without a free recorded occurrence of its COMM. It staged with no error, and its commit failed after the observer calls of play. |
| [Prefix atomicity](glossary.md#prefix-atomicity) | A failure of operation $`i`$ at commit leaves the operations $`0`$ to $`i - 1`$ applied. |
| [Lock stripe](glossary.md#lock-stripe) | One of the 4096 mutexes of phase A or of phase B. |
| [Accounting observer](glossary.md#accounting-observer) | Absent on `ca-canary`, where a space operation makes the charges of its host operation ([decision 157](decision-register.md#decision-157)). On the old base, the charging interface: start, produce or consume, COMM, and finish. |
| Charges | The charges of a host operation of `ca-canary`: the issue charge before its event, the search charge, and the result charge after its effects ([CA4](#ca4-cost-mapping)). |
| Recorded row | The positions of the rigged log that one operation of play wrote: its IO event, and the COMM of a fire. A stored row names no COMM ([CA2](#ca2-rigged-replay-order)). |
| Cursor and slot | The cursor of a rigged replay transaction is the position after which it takes its next row, on its lock keys. The slot of a staged operation is the row that its cursor step took. |
| Ticket | The record of a rigged replay job that did not finish: parked, dormant, or cut. `check_replay_data` reports each ticket that is left as an `UnusedCommEvent`. |
| [Reporting](glossary.md#reporting) | A replay that records each event in a report. |

The section also uses two terms of its own.
A *staged effect* is one entry change that a staged operation makes in the staged view.
It is a stored or removed datum, a parked or removed continuation, or an added or removed join.
A *receipt* is the result of one committed operation: `Stored`, `Parked`, or `Fired` with the COMM, the continuation, and the results.

Table S2.3 defines the symbols of the formulas and of the pseudocode.

| Symbol | Meaning |
|---|---|
| $`p`$ | A produce identity, `Produce::create(channel, data, persist)`. |
| $`\mathit{src}`$, $`\mathit{persist}`$ | The identity and the persist flag of the produce that is staged or committed. |
| $`\mathit{side}`$ | The side of a fire: produce for a produce-side fire, and consume for a consume-side fire. |
| $`n(p)`$ | The number of non-persistent produces of $`p`$ that the deploy performed before the current operation, in commit order. |
| $`\kappa_{\mathrm{host}}(p)`$ | The produce counter of the host. |
| $`\delta(p)`$ | The number of non-persistent produces of $`p`$ that the open transaction staged before the current operation. |
| $`\kappa_v(p)`$ | The counter that the staged view shows, $`\kappa_{\mathrm{host}}(p) + \delta(p)`$. |
| $`\mathit{times}(p)`$ | The times-repeated entry of $`p`$ in a COMM. |
| $`[\varphi]`$ | The Iverson bracket: 1 when the condition $`\varphi`$ holds, and 0 otherwise. |
| $`b`$, $`m`$ | The number of bindings of a COMM under a key, and the binding multiplicity of that key for the COMM. |
| $`\mathit{parent}`$, $`i`$ | The operation order under which a transaction commits, and the index of an operation in the transaction. |

### S3. Host equivalence

The commit applies each staged operation through the backend of its mode.
The backend makes the steps of the equivalent host operation, in the host order.
Tables S3.1, S3.2, and S3.3 give each step for play, rigged replay, and reporting, with the host code that it mirrors.

Each citation names a line of the branch on `ca-canary`.
A path without a crate prefix is relative to `rspace++/src/rspace/`.
The host charges of a produce and of a consume are in `ChargingRSpace` (`rholang/src/rust/interpreter/storage/charging_rspace.rs:159-233`, `89-157`).
The substrate makes the same charges through `SpaceOpCharges` (`space_store_handle.rs:466-490`), in the order of [CA4](#ca4-cost-mapping).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): the citations name the host of `ca-canary`. Before, they named commit `c99568756`, and the bare line numbers of Table S3.2 named the baseline commit `e748426`.*

Every mode first runs the read-only commit checks of [S5.2](#s52-commit).
The host has no such step, because it matches under its own locks at the moment of the operation.
A failed check leaves the operation without any effect.

Table S3.1 gives the play steps of `PlayBackend` in `rspace/space_play.rs`, over the host `RSpace`.

| Step | Produce | Consume | Host code |
|---|---|---|---|
| 1 | The issue charge of the row, unless the job charged it before the transaction. | The same. | `check_nesting`, then `produce_issue` or `consume_issue` with `charge_reserving` (`rholang/src/rust/interpreter/storage/charging_rspace.rs:168-177`, `100-111`) |
| 2 | `log_produce`, which logs the event and steps the counter of a non-persistent produce. | `log_consume`. | `rspace/ops_produce.rs:49`, `rspace/ops_consume.rs:43`, `rspace/trace_log.rs:123-145` |
| 3 | The search charges of the walk works of the operation, when the transaction prices its searches (`search_charge::charge`). | The same. | `search_charge::charge` in the scope of `search_charge::charged` (`rspace/ops_produce.rs:274-282`, `rspace/ops_consume.rs:79`) |
| 4, Store or Park | `store_data`, which calls `put_datum`. | `store_waiting_continuation`: `put_continuation`, and then `put_join` for each channel. | `rspace/ops_produce.rs:207-210`, `rspace/ops_consume.rs:164-175` |
| 5, Fire | `log_comm` with `PRODUCE_COMM_LABEL`. The counter of the COMM counts the logged produce ([S4](#s4-counter-timing)). | `log_comm` with `CONSUME_COMM_LABEL`. | `rspace/ops_produce.rs:186-195`, `rspace/ops_consume.rs:118-126` |
| 6, Fire | Remove a non-persistent continuation at its live index. | None. | `rspace/ops_produce.rs:197-200` |
| 7, Fire | `remove_matched_datum_and_join`: remove each stored non-persistent record, the highest index first, and then the fired join of its channel. A peek fire does the same ([decision 45](decision-register.md#decision-45)). | `store_persistent_data`: remove each stored non-persistent record, the highest index first. A peek fire does the same. | `rspace/ops_produce.rs:212-232`, `rspace/ops_consume.rs:177-187` |
| 8, Fire | The receipt from `wrap_result`. Each result keeps the persist flag of the host ([S5.8](#s58-peek-re-offer-fr-10)). | The same. | `rspace/ops_consume.rs:189-214` |
| 9 | The result charge: `handle_result`, or `left_in_space_match` under the rule `LeftInSpace`. | The same. | `rholang/src/rust/interpreter/storage/charging_rspace.rs:223-233`, `186-194`, `145-155`, `123` |

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the charges of steps 1, 3 and 9 take the place of the observer calls. Before, play ran the callback `before_observe`, `start_accounting_operation`, `observe_produce` or `observe_consume`, `observe_comm`, and `observe_operation_finish`.*

The play store steps `store_data`, `remove_matched_datum_and_join`, `store_waiting_continuation`, and `store_persistent_data` are private to their sibling modules.
So `space_store_handle.rs` restates them statement for statement over the public `HotStore` API (decision 19, D7).
The two removal steps remove the highest index first, as the staged view does (`space_store_handle.rs:3630-3711`).
The host-parity tests compare the results with the host.

Table S3.2 gives the rigged replay steps of `ReplayBackend` in `replay_rspace/space_replay.rs`, over the host `ReplayRSpace`.
Rigged replay makes no search charge, because legacy replay prices the searches of play from the log of play (`replay_rspace.rs:447-485`).

| Step | Produce | Consume | Host code |
|---|---|---|---|
| 1 | The check of the slot: `check_outcome` and `check_row` ([S5.2](#s52-commit)). | The same. | None. Host replay decides the outcome from the log, at the moment of the operation. |
| 2 | The issue charge, as in Table S3.1. | The same. | `ChargingRSpace` over the replay space, as in Table S3.1 |
| 3 | `log_produce` to the logger, which steps the counter of a non-persistent produce. Then the walk notes of the produce. | `log_consume` to the logger, then the walk notes of the consume. | `replay_rspace.rs:947`, `1193-1204`, `740`, `1178-1191` |
| 4 | COMMIT-ROW of the IO position of the row. | The same. | None. The order state is new ([CA5](#ca5-base-edit-register)). |
| 5, Store or Park | `store_data`. | `store_waiting_continuation`, which also raises the estimate of waiting continuations. | `replay_rspace.rs:1271-1274`, `1258-1269` |
| 6, Fire | `log_comm` with the label `comm.produce`. | `log_comm` with the label `comm.consume`. | `replay_rspace.rs:1091`, `848`, `1148-1176` |
| 7, Fire | Remove a non-persistent continuation. In both cases, call `mark_replay_waiting_continuation_match`. | None. | `replay_rspace.rs:1100-1106` |
| 8, Fire | `remove_matched_datum_and_join`, also for a peek fire. | `store_persistent_data`, also for a peek fire. | `replay_rspace.rs:1108`, `1396-1416`, `859`, `1276-1286` |
| 9, Fire | `remove_bindings_for` the COMM. | The same. | `replay_rspace.rs:1109`, `860`, `1113-1146` |
| 10, Fire | COMMIT-ROW of the COMM position of the row. | The same. | None |
| 11, Fire | The receipt from `wrap_result`. Its produce is the copy that the recorded COMM holds. | The receipt from `wrap_result`. | `replay_rspace.rs:987-995`, `1369-1394` |
| 12 | The result charge, as in Table S3.1. | The same. | As in Table S3.1 |

Host replay decides the outcome of an operation from the log.
It fires only when the log holds a matching COMM, and otherwise it stores the datum or parks the continuation (`replay_rspace.rs:974-977`, `821-836`).
It also asserts that the COMM it computes is in the recorded list, and it panics otherwise (`replay_rspace.rs:850-857`, `1093-1098`).

In rigged replay, a space agent decides the outcome from the staged view, as in play.
The cursor step then checks the outcome against the recorded row, and a disagreement ends the record ([S5.1](#s51-staging)).
At commit, a fire whose COMM differs from its row fails with the typed error `ReplayDivergence`, not with a panic.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay follows the recorded rows of the log, and it charges as play does. Before, [decision 90](decision-register.md#decision-90) had retired the mode `Replay`, so none of Table S3.2 compiled. In the design of P1, an unpaired fire failed after the observer calls of play.*

Table S3.3 gives the reporting steps.

| Step | Reporting | Host code |
|---|---|---|
| Host | `ReportingRspace` implements `SpaceTxnHost` with the mode `Reporting`. It delegates `matcher`, `begin_phase_a`, `root_leaf_record_count`, `sweep_volatile`, and `park` to its inner replay space, the field `replay_rspace`. | `reporting_rspace.rs:145`, `replay_rspace/space_replay.rs:1080-1118` |
| Steps | `ReportingRspace` runs the steps of Table S3.2 through `ReplayBackend`. | `replay_rspace.rs`, as Table S3.2 cites it |
| Report | The inner replay space carries the `ReportingLogger`. So the calls `log_produce`, `log_consume`, and `log_comm` of steps 3 and 6 add the events `ReportingProduce`, `ReportingConsume`, and `ReportingComm` to the report, in commit order. | `reporting_rspace.rs:527-657` |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the mode `Reporting` exists again, and its implementation compiles. Before, decision 90 had retired the mode, and `SpaceMode` had only `Play` and `NativeReplay`.*

**Differences from the host.** The substrate differs from the host of `ca-canary` in the places below.

1. Directives. None on `ca-canary`. The host has no accounting observer, so no operation gets a replay directive ([decision 157](decision-register.md#decision-157)).
2. Divergence. Host replay panics when the COMM that it computes is not in the recorded list. Rigged replay ends the record at a row that disagrees ([S5.1](#s51-staging)). A fire whose COMM differs from its row fails with the typed error `ReplayDivergence`, and it stores and parks nothing.
3. Candidate choice. The agent chooses the continuation and the candidates, and the substrate validates any choice. The host takes the first match of its deterministic shuffle.
4. Row lookup. Rigged replay finds the recorded outcome of an operation by its row in the projection of the log (rule R3 of [CA2](#ca2-rigged-replay-order)). Host replay reads the replay table, and for a consume also an index of the COMM events ([S10](#s10-limits)).
5. Removal order. The host removes the bound records of a fire in ascending order of index, and the substrate removes the highest index first. With pairwise distinct channels, each data list loses at most one record, so both orders give the same store. `eval_receive` drops a join in which two channels resolve to the same name (`rholang/src/rust/interpreter/reduce.rs:1454-1459`).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the list describes the rigged replay of `ca-canary`. Before, a native replay directive of the observer failed the operation closed (decision 19, D4). An unpaired fire failed after the observer calls of play, and a consume-side fire paired only under its trigger key. The host removed the bound records in descending order of index, as the substrate does.*

[Retention](glossary.md#retention) was one more difference until [decision 45](decision-register.md#decision-45).
A peek fire kept its stored records in place, while the host removes them and the reducer produces them again.
Since decision 45, a peek fire removes them as the host does, and the agent stores each one again ([S5.8](#s58-peek-re-offer-fr-10)).

The peek results are not a difference.
Neither the host nor the substrate stores the incoming datum of a produce-side peek fire.
The host reducer produces it again, and the agent re-offers it.
Both remove the stored non-persistent records that a peek fire binds, and the reducer or the agent sends them again.

### S4. Counter timing

Replay must reproduce the times-repeated map of each COMM, so play and replay must count a fired produce at the same point.
The host of `ca-canary` does this with one rule in play and in replay.
`log_produce` steps the counter of a non-persistent produce before the host builds or matches the COMM (`rspace/ops_produce.rs:49`, `replay_rspace.rs:947`).
So the counters of a produce-side COMM already count the produce itself (`rspace/ops_produce.rs:186-195`, `replay_rspace.rs:1083-1089`).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): play also logs the produce before it builds the COMM. Before, the host used two rules. Play computed a produce-side COMM before `log_produce` stepped the counter, so its closure added one for the produce itself. Replay stepped the counter before it matched.*

With the symbols of Table S2.3, the rule gives this value:

```math
\mathit{times}(p) \;=\; n(p) + \bigl[\, \mathit{side} = \mathrm{produce} \;\wedge\; \neg\,\mathit{persist} \;\wedge\; p = \mathit{src} \,\bigr]
```

Inside an open transaction, the host counter does not yet count the staged produces.
The staged view adds them, so that the view counter equals $`n(p)`$ at each staged operation:

```math
\kappa_v(p) \;=\; \kappa_{\mathrm{host}}(p) + \delta(p) \;=\; n(p)
```

Staging computes $`\mathit{times}(p)`$ from $`\kappa_v(p)`$ by the first equation.
After a non-persistent produce, staging records the step $`\delta(\mathit{src}) \leftarrow \delta(\mathit{src}) + 1`$.
A consume steps no counter.
Each step uses checked arithmetic, and a counter above $`2^{31} - 1`$ fails with `CounterOverflow` before any effect (FR-6).

At commit, `live_comm` computes the COMM again from the live host counters, by the first equation, before the operation logs its event.
The operations $`0`$ to $`i - 1`$ are then applied, so the live counter equals $`n(p)`$ for operation $`i`$.
A different COMM fails the operation with `Inconsistent` before any effect ([S5.2](#s52-commit)).
Lock coverage keeps every other operation away from the counted channels until the commit ends ([S5.6](#s56-lock-coverage-fr-4)).

For example, the queue scenario of [S5.8](#s58-peek-re-offer-fr-10) sends one datum $`d`$ twice in one transaction, under one identity.
The peek fire records $`\mathit{times}(d) = 1`$, and the re-offer records $`\mathit{times}(d) = 2`$.

### S5. Algorithms

The algorithms below follow the literate form of Knuth [[Knu84](#ref-knu84)].
Each algorithm starts with its purpose and an outline.
The outline names its steps in angle brackets, and the text then defines each named step, with its explanation before its code.
The pseudocode follows the Rust code of `space_store_handle.rs` and of the two backends.

Table S5.0 gives the notation of the pseudocode.

| Notation | Meaning |
|---|---|
| `x ← e` | Assign the value of `e` to `x`. |
| `require c   ▷ E` | Fail with the error `E` when the condition `c` is false. The failure stops the algorithm. |
| `fail E` | Stop with the error `E`. |
| `▷ text` | A comment. After a check, it names the error of the check. |
| `[a] ++ l` | The list `l` with `a` at its head. |
| `\|l\|` | The length of the list `l`. |
| `⟨Name⟩` | A named step, which the text defines after the outline. |
| `κ_v`, `δ`, `src` | The symbols of Table S2.3. |

#### S5.1. Staging

Staging validates one operation and applies its effects to the staged view at once.
Later reads and operations of the same transaction then see these effects.
Nothing touches the host before commit.
Every check of a group runs before the first hot-store access under the key of that group.

In rigged replay, each stage call also takes the recorded row of its operation from the rigged log ([CA2](#ca2-rigged-replay-order)).
A row that agrees with the staged outcome becomes the slot of the operation, which the commit reads.
Any other row, or no row, ends the record: the call stages nothing and fails with `RecordEnded`.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): replay stages by the recorded rows of the log. Before, staging never failed for pairing ([decision 36](decision-register.md#decision-36)). A replay fire without a free recorded occurrence of its COMM staged as an [unpaired fire](glossary.md#unpaired-fire), and the commit decided its outcome.*

The outline of a produce has six named steps.
The flag `own` tells that the operation is the own operation of its job, so its source is unique to the job.

```text
STAGE-PRODUCE(channel, data, persist, outcome, own):
    require the transaction is open                              ▷ Finished
    ⟨Admit the produce channel⟩
    src ← Produce::create(channel, data, persist)
    if outcome is Fire(channels, wk, candidates):
        ⟨Admit the fired group and the candidates⟩
    ⟨Load the joins and touch the data of the produce channel⟩
    ⟨Take the cursor step⟩
    if outcome is Store:
        ⟨Stage a store⟩
    else:
        ⟨Stage a produce-side fire⟩
```

⟨Admit the produce channel⟩.
The produce channel needs its phase-A stripe ([S5.6](#s56-lock-coverage-fr-4)).
It must not belong to an installed system process.

```text
    key ← STORE-IDENTITY(channel)
    REQUIRE-COVERAGE(channel, Produced)                          ▷ UnlockedChannel
    require key ∉ installed                                      ▷ InstalledChannel
```

⟨Admit the fired group and the candidates⟩.
The fired group passes the group checks of [S5.5](#s55-canonical-order-fr-1) with phase-B coverage, and it must contain the produce channel.
The peeks of the waiting continuation must be empty, or they must cover every bind.
Candidate $`j`$ must bind channel $`j`$ of the group.
Exactly one candidate must have the index $`-1`$ and carry the produced record: its channel, its source, its data, and its persist flag.

```text
        group ← ADMIT-GROUP(channels, |wk.patterns|, Joined)     ▷ S5.5
        require key ∈ group                                      ▷ InvalidOperation
        CHECK-PEEKS(|channels|, wk.peeks)                         ▷ MixedArrowJoin
        require |candidates| = |group|, and candidate j binds group[j]    ▷ InvalidOperation
        require no index is below −1, and exactly one candidate has the index −1
            and carries (channel, src, data, persist)            ▷ InvalidOperation
```

⟨Load the joins and touch the data of the produce channel⟩.
A host produce reads the join groups of its channel, to lock them and to match.
The substrate loads them through the staged view, checks that each stored group is canonical, and requires the phase-B stripe of every joined channel.
It keeps the groups as `joins_at_start`, which the commit compares with the live groups.
Then it touches the data entry of the produce channel, and it reads no record of the store.

```text
    joins_at_start ← LOAD-JOINS(key)                             ▷ NonCanonicalChannelOrder
    for each group g in joins_at_start, and each channel c of g:
        REQUIRE-COVERAGE(c, Joined)                              ▷ UnlockedChannel
    TOUCH-DATA(key)                                              ▷ CA7.4
```

*Changed by [decision 163](decision-register.md#decision-163): the step touches the data entry (TOUCH-DATA of [CA7.4](#ca74-the-algorithms)). A produce-side fire loads the data of its group in LOAD-GROUP. The steps below change the list $`\alpha`$ of the entry ([CA7.3](#ca73-the-two-forms-of-an-entry)). Before, the step loaded the records of the channel with LOAD-DATA.*

⟨Take the cursor step⟩.
In play, the step does nothing.
In rigged replay, it takes the recorded row of the operation after the cursor of the transaction, on the lock keys (rule R3 of [CA2](#ca2-rigged-replay-order)).
A stored row agrees with a store, and a matched row agrees with a fire.
The step and its cursor states are in `cursor_step` (`rspace++/src/rspace/space_store_handle.rs:2711-2767`).

```text
    slot ← CURSOR-STEP(Produce(src), outcome is Fire)            ▷ RecordEnded

CURSOR-STEP(source, fires):
    if the mode is Play, or cursor = Free: return none
    require cursor ≠ Ended                                       ▷ RecordEnded
    row ← the recorded row of source after the cursor, on the lock keys
    if row is Stored and not fires, or row is Matched and fires:
        return row               ▷ the staged operation moves the cursor past row
    cursor ← Ended, and keep the IO position of row for the cut
    fail RecordEnded
```

⟨Stage a store⟩.
A store inserts the record at the head of the data list, as `put_datum` does.
A non-persistent produce also steps its staged counter ([S4](#s4-counter-timing)).

```text
        δ′ ← NEXT-DELTA(src, persist)                            ▷ CounterOverflow
        view.data[key] ← [Datum(data, persist, src)] ++ view.data[key]
        if δ′ ≠ none: δ(src) ← δ′
        append (the operation, own, effects = [PutDatum(src)], slot)
        return (index, Produce(src), no COMM)
```

⟨Stage a produce-side fire⟩.
A fire loads the data and the joins of every channel of the group, and the continuations of the group.
The waiting continuation must be in the view, and each stored candidate must bind the record at its index.
The substrate then computes the COMM by the rule of [S4](#s4-counter-timing).
In rigged replay, the slot of the fire holds the recorded COMM, and the commit compares the two ([S5.3](#s53-verify-fr-3)).

Last, staging applies the effects to the view in the host order.
The fire never stores the incoming datum ([S5.8](#s58-peek-re-offer-fr-10)).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the slot of the fire takes the place of the verification. Before, staging verified the COMM in replay, and only a paired fire added its COMM to the list `paired`.*

```text
        LOAD-GROUP(group)                                        ▷ NonCanonicalChannelOrder
        require a continuation of view.conts[group] is byte-equal to wk   ▷ NotInView
        CHECK-STORED-CANDIDATES(group, candidates)               ▷ NotInView
        positions ← CLAIM-POSITIONS(group, candidates)
        comm ← COMM::new(candidates, wk.source, wk.peeks, t)
            with t(p) = κ_v(p) + [¬persist ∧ p = src]            ▷ CounterOverflow
        δ′ ← NEXT-DELTA(src, persist)                            ▷ CounterOverflow
        removed ← REMOVED-RECORDS(candidates, positions)
        effects ← APPLY-FIRE-TO-VIEW(group, wk, candidates, removed)
        if δ′ ≠ none: δ(src) ← δ′
        append (the operation with its fire, own, effects, slot)
        return (index, Produce(src), comm)
```

The outline of a consume has three named steps.

```text
STAGE-CONSUME(channels, patterns, k, persist, peeks, outcome, own):
    require the transaction is open                              ▷ Finished
    group ← ADMIT-GROUP(channels, |patterns|, Consumed)          ▷ S5.5
    CHECK-PEEKS(|channels|, peeks)                               ▷ MixedArrowJoin
    src ← Consume::create(channels, patterns, k, persist)
    ⟨Take the cursor step⟩, with Consume(src)
    if outcome is Park:
        ⟨Stage a park⟩
    else:
        ⟨Stage a consume-side fire⟩
```

⟨Stage a park⟩.
A park touches the continuation entry of the group, and it loads the joins of every channel.
It inserts the continuation at the head of the list, also when the list holds an equal continuation.
Then it adds the group to the joins of each channel that lacks it.
These are the list rules of `put_continuation` and `put_join` (`hot_store.rs:508-536`, `699-722`).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): `put_continuation` of `ca-canary` keeps equal continuations, so the view keeps them too. Before, a park inserted the continuation unless the list held one with the same dedup identity.*

*Changed by [decision 163](decision-register.md#decision-163): a park touches the continuation entry of its group (TOUCH-CONTINUATIONS of [CA7.4](#ca74-the-algorithms)), and it reads no continuation of the store. The insertion below changes the list $`\alpha`$ of the entry. Before, a park loaded the continuations of the group with LOAD-CONTINUATIONS.*

```text
        TOUCH-CONTINUATIONS(group)                               ▷ CA7.4
        for each key ck of group: LOAD-JOINS(ck)                 ▷ NonCanonicalChannelOrder
        wk ← WaitingContinuation(patterns, k, persist, peeks, src)
        view.conts[group] ← [wk] ++ view.conts[group]
        effects ← [PutContinuation(group, src)]
        for each key ck of group:
            if group ∉ view.joins[ck]:
                view.joins[ck] ← [group] ++ view.joins[ck]
                effects ← effects ++ [PutJoin(ck, group)]
        append (the operation, own, effects, slot)
        return (index, Consume(src), no COMM)
```

⟨Stage a consume-side fire⟩.
A consume-side fire binds stored records only.
The COMM uses the plain view counters, because a consume steps no counter.
In rigged replay, its slot holds the recorded COMM, as for a produce-side fire.
A peek fire removes its stored non-persistent records too, as the host does ([decision 45](decision-register.md#decision-45)).

```text
        require |candidates| = |group|, and candidate j binds group[j]    ▷ InvalidOperation
        require every candidate has an index of 0 or more         ▷ InvalidOperation
        for each key ck of group: LOAD-DATA(ck)
        CHECK-STORED-CANDIDATES(group, candidates)               ▷ NotInView
        positions ← CLAIM-POSITIONS(group, candidates)
        comm ← COMM::new(candidates, src, peeks, κ_v)            ▷ CounterOverflow
        removed ← REMOVED-RECORDS(candidates, positions)
        effects ← REMOVE-RECORDS(group, candidates, removed)
        append (the operation with its fire, own, effects, slot)
        return (index, Consume(src), comm)
```

The helpers apply the list rules of the hot store.
`CHECK-STORED-CANDIDATES` requires that each stored candidate names the record at its index, byte for byte.
It lets a fire bind a non-persistent record at most once, also when the group repeats its channel, and a persistent record more than once.
`CLAIM-POSITIONS` finds, for each stored candidate, the first byte-equal record of its channel that no earlier non-persistent candidate claimed.
The staged view and the commit locate records with this one rule.

```text
NEXT-DELTA(src, persist):
    if persist: return none
    require κ_v(src) + 1 ≤ 2^31 − 1                              ▷ CounterOverflow
    return δ(src) + 1

REMOVED-RECORDS(candidates, positions):
    return [(j, positions[j]) for each stored non-persistent candidate j]

APPLY-FIRE-TO-VIEW(group, wk, candidates, removed):
    effects ← []
    if not wk.persist:
        remove the first continuation of view.conts[group] that is byte-equal to wk
        effects ← effects ++ [RemoveContinuation(group, wk.source)]
    effects ← effects ++ REMOVE-RECORDS(group, candidates, removed)
    for each key ck of group:
        if view.conts[group] = [] and group ∈ view.joins[ck]:
            remove group from view.joins[ck]
            effects ← effects ++ [RemoveJoin(ck, group)]
    return effects                       ▷ the incoming datum is never stored

REMOVE-RECORDS(group, candidates, removed):
    for each (j, q) in removed, the highest q first:
        remove the record at q from view.data[group[j]]
        add RemoveDatum(candidates[j].source) to the effects
    return the effects
```

A view change that fails after validation leaves the view unusable.
So the transaction closes at once and releases its locks, and the error names the failed step, for example `Inconsistent`.
Such a failure is a defect of the substrate.

The peeks rule admits a peek set. It decides nothing about the removal, because every fire removes its stored non-persistent records ([decision 45](decision-register.md#decision-45)):

```rust
/// Peeks rule of an operation with `binds` channels: no peeks, or
/// `{0..binds-1}` (every bind peeks). Any other set is `MixedArrowJoin`. A peek
/// fire removes the same records as any other fire, because the host COMM
/// removes every stored non-persistent candidate whatever its peeks (decision
/// 45, Rule E).
pub(crate) fn check_peeks(binds: usize, peeks: &BTreeSet<i32>) -> Result<(), SpaceTxnError> {
    let all_binds = || i32::try_from(binds).is_ok_and(|binds| peeks.iter().copied().eq(0..binds));
    match peeks.is_empty() {
        true => Ok(()),
        false if all_binds() => Ok(()),
        false => Err(SpaceTxnError::MixedArrowJoin {
            binds,
            peeks: peeks.clone(),
        }),
    }
}
```

#### S5.2. Commit

Commit is the single mutation point of a transaction.
It applies the staged operations in staging order, with the host calls of [S3](#s3-host-equivalence).
A commit under a parent order runs each operation under its own sub-order ([S5.7](#s57-parent-tracking-fr-5)).
It returns one receipt for each operation, and it releases the locks before it returns.
In every mode, an operation charges its issue before its events and its store effects, and its result after them ([CA4](#ca4-cost-mapping)).
In rigged replay, the commit applies the operations that have a slot, and the end rule of [CA2](#ca2-rigged-replay-order) decides the rest.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the charges of the host operation take the place of the observer calls. Before, an operation made its observer calls before its events and its store effects. So the commit of replay made the calls of play first, also for an unpaired fire ([decision 36](decision-register.md#decision-36)).*

```text
COMMIT():
    require the transaction is open                              ▷ Finished
    take the locks and the registration, and mark the transaction finished
    staged ← the staged operations
    clear δ                   ▷ the host counters decide from now on
    result ← COMMIT-STAGED(staged)
    release the locks, then the registration, and then run the wakers
    return result

COMMIT-STAGED(staged):
    require the captured store is the current store of the host  ▷ StoreSwapped
    end ← none                               ▷ play has no end
    in rigged replay: end ← the first operation without a slot,
        or |staged| when a stage call ended the record
    committed ← end, or |staged| when end = none
    ⟨Check the first operation⟩                                  ▷ InvalidOperation
    parent ← the current operation order, or none
    if parent ≠ none: ADMIT-PARENT(parent, store)                ▷ ParentOrderReused, S5.7
    for i ← 0 to committed − 1:
        if parent ≠ none:
            receipt[i] ← in the scope of sub_order(parent, i): COMMIT-OPERATION(i, staged[i])
        else:
            receipt[i] ← COMMIT-OPERATION(i, staged[i])
        on an error: return the error        ▷ operations 0 to i − 1 stay applied
    if end = none: return the receipts
    ⟨Apply the end rule⟩                                         ▷ RecordCut

COMMIT-OPERATION(i, op):
    events ← []
    receipt ← APPLY-OP(op, events)           ▷ the backend of the mode: Table S3.1 or S3.2
    ⟨Correlate the effects with the events⟩                      ▷ EventCoverage
    return receipt

APPLY-OP(op, events):
    ⟨Run the read-only commit checks⟩        ▷ Inconsistent, CounterOverflow
    if the mode is rigged: ⟨Check the slot⟩  ▷ ReplayDivergence, Inconsistent
    charge the issue of op                                       ▷ Host error
    result ← ⟨Run the charged body⟩          ▷ Host error
    charge the result of op                                      ▷ Host error
    return result
```

The commit is `commit_staged` (`rspace++/src/rspace/space_store_handle.rs:3794-3917`).
A commit without an operation context is not tracked, and it emits no sub-orders.
Since DR-132, every production commit is such a commit ([S5.7](#s57-parent-tracking-fr-5)).
A failure of operation $`i`$ leaves the operations $`0`$ to $`i - 1`$ applied, as the equivalent host program would ([prefix atomicity](glossary.md#prefix-atomicity)).
The deploy then fails, and the soft checkpoint of the deploy removes the applied operations.
A transaction that is dropped before commit has no effect: it makes no event, no charge, and no write.

⟨Check the first operation⟩.
A transaction with a footprint key commits only when its first operation is the own operation of its job.
That operation is the marked leading anchor, or the operation that the job declared (rule R0 of [CA2](#ca2-rigged-replay-order)).
A rigged replay transaction commits an operation only after its readiness check.

⟨Apply the end rule⟩.
The record of a job ends normally after a stored leading anchor that parked (rules R6 and R7).
In every other case, the commit charges the issue of the operation at which the record ended.
When the record ended at a COMM row, the IO row of that operation also commits, with no store and no fire.
Then the job keeps a cut ticket, and the commit returns `RecordCut`.
`check_replay_data` reports the ticket as an `UnusedCommEvent` ([CA2](#ca2-rigged-replay-order)).

⟨Run the read-only commit checks⟩.
Before any effect of the operation, the commit checks the live store at every entry that the operation changes (FR-7').
For a produce, the join groups of its channel must equal `joins_at_start`.
A non-persistent produce needs room in its host counter, because the host steps the counter without a check.
For a fire, `live_comm` computes the COMM again from the live counters, and the result must equal the staged COMM.
Then the commit finds the fired continuation and the bound records in the live store, and each removed entry must be at its staged position.

```text
    if op is a produce:
        require get_joins(op.channel) = op.joins_at_start, as bytes    ▷ Inconsistent
        if not op.persist: require κ_host(op.src) < 2^31 − 1           ▷ CounterOverflow
    if op fires:
        require live_comm(the live counters) = the staged COMM         ▷ Inconsistent
        find the continuation and the records with CLAIM-POSITIONS     ▷ Inconsistent
        require each removed entry at its staged position             ▷ Inconsistent
```

The checks read no binding and no row, so the log of replay never changes them.

⟨Check the slot⟩.
In rigged replay, the staged outcome must be the outcome of the slot.
A store or a park needs a stored row, and a fire needs a matched row.
The COMM of the fire must equal the COMM of its row, or the operation fails with `ReplayDivergence` (`check_outcome`, `rspace++/src/rspace/replay_rspace/space_replay.rs:688-699`).
The positions of the row must be unused, and its IO position must hold the event of the operation (`check_row`, `space_replay.rs:338-367`).
Each check runs before any effect of the operation.

⟨Run the charged body⟩.
The charged body makes the remaining steps of the host operation, in the order of Table S3.1 or Table S3.2.
The issue charge precedes the events and the store effects of the operation, so a failed issue charge leaves no event of the operation.
A charge that fails after the log keeps the event in the log, as in the host.
Play and replay make the same charges, so the same charge fails in both modes, after the same prefix ([CA4](#ca4-cost-mapping)).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the charges take the place of the observer calls, and replay has no directive query. Before, the observed body made the observer calls of the host operation. An unpaired fire of replay stopped with `ReplayDivergence` after the call that observed its COMM.*

```text
    log the IO event of op                    ▷ a non-persistent produce steps its counter
    in play: charge the search work of op                         ▷ Host error
    in rigged replay: note the event for the walk, and COMMIT-ROW of the IO position
    if op stores or parks:
        store the datum or park the continuation
        return Stored or Parked
    log the COMM event
    remove the fired continuation and the bound non-persistent records
    in rigged replay: remove the bindings of the COMM, and COMMIT-ROW of the COMM position
    return Fired
```

COMMIT-ROW marks a position of the rigged log as used.
A parked job whose last missing position this meets gives its waker to the commit, which runs it after the locks drop ([CA2](#ca2-rigged-replay-order)).

⟨Correlate the effects with the events⟩.
Each staged effect must have its event among the events of the operation.
A join change must have the continuation change of its group.
Last, each COMM must follow its trigger event in the list.
The cost is $`O(e \cdot v)`$ for $`e`$ staged effects and $`v`$ events of one operation, which are small numbers.

```text
    for each effect in op.effects:
        PutDatum(s):               require a Produce event of s     ▷ EventCoverage
        RemoveDatum(s):            require a COMM that lists s      ▷ EventCoverage
        PutContinuation(g, s):     require a Consume event of s     ▷ EventCoverage
        RemoveContinuation(g, s):  require a COMM of the consume s  ▷ EventCoverage
        PutJoin(k, g):             require a PutContinuation on g   ▷ EventCoverage
        RemoveJoin(k, g):          require a RemoveContinuation on g    ▷ EventCoverage
    for each COMM x in events:
        require an earlier event is the consume of x or a produce of x  ▷ EventCoverage
```

Figure S5.2 shows the commit as an activity diagram, with the steps of the backends and the place of each error.

![Commit of a space transaction as an activity. The commit refuses a finished transaction with Finished, takes the locks and the registration, marks the transaction finished, and clears the counter delta. It refuses a swapped hot store with StoreSwapped, with no effect. In rigged replay and reporting, the end of the record is the first operation without a slot, or the number of staged operations when a stage call ended the record, and the commit takes the operations before it. An operation that commits before CHECK-READY, or a first operation that is not the leading anchor or the declared own operation of the job (rule R0), fails with InvalidOperation. A reused parent order fails with ParentOrderReused. Then a loop runs each committed operation i in staging order, under sub_order(parent, i) only when a test installs an order scope: the read-only checks (joins unchanged, counter room, live COMM equal to the staged COMM, removed entries at their staged positions), which fail with Inconsistent or CounterOverflow. In rigged replay, the staged outcome must be the outcome of the slot, the COMM must be the COMM of its row, and the positions of the row must be unused, or the operation fails with ReplayDivergence or Inconsistent. The operation then charges its issue with check_nesting and the issue charge, logs its produce or consume event (a non-persistent produce steps its counter), and in play charges its search work, or in rigged replay notes the event for the walk and commits the row of its IO position. The outcome follows: Store puts the datum at the head of its list, Park puts the continuation and its joins, and Fire logs the COMM, removes the continuation and the bound non-persistent records, also for a peek fire (decision 45), and in rigged replay removes the bindings of the COMM and commits the row of its COMM position. The result charge, handle_result or left_in_space_match under LeftInSpace, and the event correlation (EventCoverage) end the operation. After the loop, a commit with no end, or with a record that ended normally after a stored leading anchor that parked, releases the locks, then the registration, then runs the wakers, and returns the receipts. Otherwise the commit charges the issue of the operation at which the record ended, also commits its IO row at a COMM row, keeps a cut ticket, and fails with RecordCut, which check_replay_data reports as UnusedCommEvent. A note states that a host error at a charge leaves the operations before it applied, that a failed issue charge leaves no event, and that play and rigged replay make the same charges.](diagrams/06-space-txn-commit.svg)

*Figure S5.2. Source: [diagrams/06-space-txn-commit.puml](diagrams/06-space-txn-commit.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

Figure S5.2a shows the lifecycle of a transaction as a state diagram.
It is the figure 06a of the diagram plan.

![Lifecycle of a space transaction as a state machine. A call of SpaceStoreHandle::begin first registers the current task, and a second open transaction or sweep of the same task fails with NestedTransaction and takes no lock. Empty lock keys fail with InvalidOperation. The transaction then acquires the phase-A stripes and then the phase-B stripes, captures the hot store and the installed set, and becomes Open. In the Open state the agent reads the staged view and stages operations, and in rigged replay each staging takes the recorded row of its operation. A rejected staging leaves the transaction open with no effect. A failed view change after validation closes it with Inconsistent and releases its locks. A drop releases the locks and the registration with no event, no charge and no write. A commit moves to Committing, which makes the read-only checks, the charges, the host calls and the event correlation of each operation. It ends in Committed with the receipts, or in Failed with no effect for StoreSwapped, InvalidOperation and ParentOrderReused, with the operations before the failing one applied, or with RecordCut when the record ended and the job keeps a cut ticket. Both ends release the locks, then the registration, and then run the wakers. Every later call on a closed transaction fails with Finished.](diagrams/06a-space-txn-lifecycle.svg)

*Figure S5.2a. Source: [diagrams/06a-space-txn-lifecycle.puml](diagrams/06a-space-txn-lifecycle.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### S5.3. Verify (FR-3)

In rigged replay, each operation follows its own recorded row of the rigged log, not a binding of the replay table ([CA2](#ca2-rigged-replay-order)).
The cursor step gives each staged operation its row at staging ([S5.1](#s51-staging)), and the commit checks the outcome and the COMM against the row ([S5.2](#s52-commit)).
So FR-3 holds in a stronger form.
A fire uses only the COMM of its own row, and the commit uses each row at most once.

The commit of a fire still removes the bindings of its COMM with `remove_bindings_for` (Table S3.2).
So host replay and `check_replay_data` see the space rows as host rows.
A binding or a ticket that no operation uses fails the deploy at `check_replay_data` with `UnusedCommEvent` (`rspace++/src/rspace/replay_rspace.rs:487-505`).

Two lookups let an agent follow the log before it stages:

- `recorded_comms(source)` returns the COMM of the recorded row of `source` at the cursor. A stored row, and the cursor state `Free`, give an empty list. It returns `None` in play, and when no row fits.
- `admits(comm, datum, incoming)` tells whether replay accepts `datum` for `comm` (rule R5). It is the host rule `matches` and `was_repeated_enough_times` (`rspace++/src/rspace/replay_rspace.rs:1054-1062`), evaluated over the staged counters. It returns `true` in play.

The admission rule follows, where the flag $`\mathit{inc}`$ holds for the incoming datum of the produce that the agent matches:

```math
\mathrm{admits}(\mathit{comm}, d, \mathit{inc}) \iff d.\mathit{source} \in \mathit{comm}.\mathit{produces} \;\wedge\; \bigl( d.\mathit{persist} \;\vee\; \mathit{times}(d.\mathit{source}) = \kappa_v(d.\mathit{source}) + [\mathit{inc}] \bigr)
```

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the recorded rows of rigged replay take the place of the native journal rows. Before, [decision 90](decision-register.md#decision-90) had retired the rigged replay modes `Replay` and `Reporting`. A space replayed through the native replay session, and each staged operation met its recorded journal row at commit.*

*The rest of this section is the pairing design of P1, before decision 90. It does not hold on `ca-canary`, because the recorded rows replace the pairing under the trigger key ([decision 156](decision-register.md#decision-156)). The functions `verify` and `binding_multiplicity` exist only on the old base.*

In replay and in reporting, staging verifies each fire against the recorded bindings before it applies the fire to the view.
Play has no recorded log, so it skips this step.
Verification never fails: it returns the recorded COMM that the fire pairs, or none for an [unpaired fire](glossary.md#unpaired-fire) ([decision 36](decision-register.md#decision-36)).
The lookup uses only the trigger key of the fire.
The trigger key is `Produce(src)` for a produce-side fire and `Consume(src)` for a consume-side fire.
Host replay reads the same key for a produce (`replay_rspace.rs:961-972`), and for a consume it also reads an index of all COMM events ([S10](#s10-limits)).

Before replay, `rig` binds one recorded occurrence of a COMM under each IO event of the COMM that the log holds (`replay_rspace.rs:383-443`).
A produce that occurs twice in the produce list of the COMM gives two bindings under its key.
So a key holds $`\lfloor b / m \rfloor`$ recorded occurrences of the COMM, where $`m`$ is the [binding multiplicity](glossary.md#binding) of the key.
An occurrence is free while the transaction has not paired it:

```math
\mathit{free}(\mathit{comm}, \mathit{key}) \;=\; \Bigl\lfloor \frac{b}{m} \Bigr\rfloor - \bigl\lvert \{\, c \in \mathit{paired} : c = \mathit{comm} \,\} \bigr\rvert
```

```text
VERIFY(comm, trigger):
    if mode = Play: return none
    (recorded, b) ← the binding of comm under trigger in the replay table, or return none when absent
    m ← BINDING-MULTIPLICITY(trigger, comm)
    available ← b div m, or 0 when m = 0
    if the copies of comm in paired < available: return recorded
    return none                              ▷ an unpaired fire
```

The multiplicity counts the occurrences of the key in the COMM:

```rust
/// Bindings that one recorded occurrence of `comm` adds under `key` in
/// `rig` (replay_rspace.rs), and that `remove_bindings_for` removes: one for
/// the consume, and one per occurrence of a produce in the produce list.
pub(crate) fn binding_multiplicity(key: &IOEvent, comm: &COMM) -> usize {
    match key {
        IOEvent::Consume(consume) => usize::from(*consume == comm.consume),
        IOEvent::Produce(produce) => comm
            .produces
            .iter()
            .filter(|listed| *listed == produce)
            .count(),
    }
}
```

The staging core applies the rule as follows:

```rust
    // Replay pairing under the trigger key only, as host replay looks it up:
    // `Produce(source)` for a produce-side fire and `Consume(source)` for a
    // consume-side fire. The key holds one binding per occurrence of the key
    // in the COMM (`binding_multiplicity`), so a recorded occurrence is
    // available while the paired copies use fewer bindings than it holds.
    // Returns the recorded copy, or `None` in play and for an unpaired fire.
    // An unpaired fire stages as in play, never pairs, and fails at commit
    // after the observer calls of play (decision 36), so replay staging
    // equals play staging for every log.
    fn verify<B: TxnBackend<C, P, A, K>>(
        &self,
        backend: &B,
        comm: &COMM,
        trigger: &IOEvent,
    ) -> Option<COMM> {
        match self.mode {
            SpaceMode::Play => None,
            SpaceMode::Replay | SpaceMode::Reporting => {
                let (recorded, count) = backend.recorded_binding(trigger, comm)?;
                let available = match binding_multiplicity(trigger, comm) {
                    0 => 0,
                    multiplicity => count / multiplicity,
                };
                let paired = self.paired.iter().filter(|paired| *paired == comm).count();
                (paired < available).then_some(recorded)
            }
        }
    }
```

The literal rule of the design pass compared $`b`$ with the paired copies, without the division.
For a COMM that lists one produce twice, that rule pairs one recorded occurrence two times.
The Rocq lemma `design_verify_overpairs` (`EventCorrelation.v:5274`) proves this over-pairing.

The commit removes all bindings of a paired COMM with `remove_bindings_for` (Table S3.2, step 11).
A binding that no operation pairs fails the deploy at `check_replay_data` with `UnusedCommEvent`, as in host replay (`replay_rspace.rs:487-505`).
So a park where the log recorded a fire is not an error at once, because the binding may belong to a later produce.

**Unpaired fires.** A fire that does not pair stages as play stages it ([decision 36](decision-register.md#decision-36)).
It changes the staged view, it adds no copy to `paired`, and its staged fire keeps `recorded = none`.
The commit reads this field right after the COMM call of the fire ([S5.2](#s52-commit)).
A call that the observer rejects fails the operation with the error of play, for example `OutOfPhlogistons`, and otherwise the commit fails with `ReplayDivergence`.
The fire then logs no event, removes no entry, keeps its bindings, and rolls its counter step back.

For an honest log, replay therefore ends as play ends.
Play logs the events of an operation only after the observer accepts its calls.
So a deploy that runs out of phlo at operation $`k`$ leaves no COMM of operation $`k`$ in the log.
When operation $`k`$ is a fire, replay stages it as an unpaired fire.
Replay makes the calls of play, and the same call rejects with the cost of play (headline H23, invariant T6).

For a log that omits a COMM, the fire fails closed after the charges of its introduction and its COMM.
These charges never exceed the charges of an honest run.
An agent cannot continue a transaction after an unpaired fire, because the commit always fails at it.
The two lookups below let an agent follow the log before it stages, and no P4 agent calls them.

Two lookups help an agent to choose the same outcome as play:

- `recorded_comms(source)` returns the free occurrences of the COMM events under the key of `source`, one entry for each occurrence, sorted by bincode bytes. It returns `None` in play.
- `admits(comm, datum, incoming)` tells whether replay accepts `datum` for `comm`. It is the host rule `matches` and `was_repeated_enough_times` (`replay_rspace.rs:1054-1062`), evaluated over the staged counters. It returns `true` in play.

The admission rule follows, where the flag $`\mathit{inc}`$ holds for the incoming datum of the produce that the agent matches:

```math
\mathrm{admits}(\mathit{comm}, d, \mathit{inc}) \iff d.\mathit{source} \in \mathit{comm}.\mathit{produces} \;\wedge\; \bigl( d.\mathit{persist} \;\vee\; \mathit{times}(d.\mathit{source}) = \kappa_v(d.\mathit{source}) + [\mathit{inc}] \bigr)
```

#### S5.4. Sweep

The sweep removes the data of the [volatile channels](glossary.md#volatile-channel) of a deploy at its end ([decision I-4](decision-register.md#i-4)).
It keeps their waiting continuations and their join entries, as the sweep of `ca-canary` does (`rspace++/src/rspace/rspace/ops_sweep.rs:14-71`).
The merger of `ca-canary` looks up the join record of each logged consume in the pre-state or the post-state.
It panics without that record (`rspace++/src/rspace/merger/state_change.rs:380-412`).
So the checkpoint writes the waiting continuations and the join entries of the volatile channels to the history trie.

*Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): the sweep removes data rows only. Before, it also removed the continuations and the join entries of the volatile channels. The host offered no such operation, so the substrate removed them itself.*

```text
SWEEP-VOLATILE(channels):                    ▷ SpaceStoreHandle::sweep_volatile
    register the current task                                    ▷ NestedTransaction
    S ← the distinct channels, keyed by store identity, the first value of a key kept
    acquire the stripes of S in phase A, and then in phase B, in ascending order
    T ← the history reader at the current root
    ⟨Validate the sweep⟩
    ⟨Remove the volatile data⟩
    ⟨Check for residue⟩
    return the report
```

⟨Validate the sweep⟩.
Validation is read-only, so a refused sweep has no effect.
The sweep groups are the single-channel keys of the swept channels, and the stored join groups of each swept channel.
Each sweep group must be canonical, and it must not name a channel that the sweep keeps.
No swept key may have a leaf at the history root.

```text
    require no key of S is installed                             ▷ InstalledChannel
    G ← {[c] : c ∈ S} ∪ {g : g ∈ joins(c), c ∈ S}
    require each g ∈ G is canonical                              ▷ NonCanonicalChannelOrder
    require each channel of each g ∈ G is in S                   ▷ SweepCrossesDurable
    require T has no data leaf and no join leaf for any c ∈ S    ▷ SweepTouchesPersisted
    require T has no continuation leaf for any g ∈ G             ▷ SweepTouchesPersisted
```

⟨Remove the volatile data⟩.
The sweep removes the records of each data list from the last index down to the first (`sweep_volatile_channels`, `rspace++/src/rspace/space_store_handle.rs:4513-4575`).
It emits no event and makes no charge.

```text
    for each c ∈ S: for i from |data(c)| − 1 down to 0:
        remove_datum(c, i)
        report.data ← report.data + 1
    report.channels ← |S|
```

⟨Check for residue⟩.
After the removals, every swept data list must be empty.

```text
    require data(c) = [] for each c ∈ S                          ▷ Inconsistent
```

*Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): the sweep removes and checks the data lists only. Before, the sweep removed the continuations of each group of G first, then the join entries of S, and then the data. The residue check required every swept list to be empty, and the report counted the removed continuations and joins.*

**Why the root does not change for the swept data.** The swept data keys end as empty lists in the hot store.
At the next checkpoint, `changes` emits a delete action for each of them (`hot_store.rs:785-838`).
None of these keys has a leaf in the trie, because validation refused any key with a leaf.
A radix delete of an absent key returns "not found" (`history/radix_tree.rs:1257-1281`), and `clearing_delete_actions` drops such actions (`history/radix_tree.rs:1319-1336`).
So the new root equals the root of the checkpoint without the swept data keys (headline H15).

The kept continuations and join entries of the volatile channels are part of that root.

*Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): the root keeps the volatile continuations and join entries. Before, the new root was the root of the durable changes alone.*

The replay sweep removes no continuation, so it leaves the estimate of waiting continuations unchanged.
A sweep matches nothing, so it counts no match.

*Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): the estimate does not change. Before, the replay sweep lowered the estimate once for each continuation that it removed, as host continuation removal does (FR-8).*

#### S5.5. Canonical order (FR-1')

The hot store keys a continuation list by its channel list in the order of the caller (`hot_store.rs:468-506`, `508-536`).
The history trie sorts the channel hashes instead (`hashing/stable_hash_provider.rs:24-37`).
So two orders of one channel set give two hot-store keys for one history key.
The checkpoint then refuses two actions on one key with "Cannot process duplicate actions on one key" (`history/instances/radix_history.rs:70-81`).
The substrate therefore admits exactly one order of each channel multiset: the order that sorts the store identities ([decision 28](decision-register.md#decision-28)).

```text
GROUP-KEY(group):
    require group ≠ []                                           ▷ InvalidOperation
    keys ← [STORE-IDENTITY(c) for each c in group]
    for each adjacent pair (a, b) in keys:
        require a ≤ b, compared as byte strings                  ▷ NonCanonicalChannelOrder
    return keys

ADMIT-GROUP(channels, patterns, use):
    require channels ≠ [] and |channels| = patterns              ▷ InvalidOperation
    keys ← GROUP-KEY(channels)                                   ▷ NonCanonicalChannelOrder
    for each channel c in channels: REQUIRE-COVERAGE(c, use)     ▷ UnlockedChannel
    for each key k in keys: require k ∉ installed                ▷ InstalledChannel
    return keys
```

The Rust check is one pass over adjacent pairs:

```rust
/// A group is canonical when its keys are sorted (non-decreasing), so a group
/// may repeat a channel. The sorted list is the only canonical member of the
/// permutations of a key multiset. Any other order fails with
/// `NonCanonicalChannelOrder`. One channel is always canonical.
pub(crate) fn require_canonical(keys: &[Blake2b256Hash]) -> Result<(), SpaceTxnError> {
    match keys.windows(2).all(|pair| pair[0] <= pair[1]) {
        true => Ok(()),
        false => Err(SpaceTxnError::NonCanonicalChannelOrder),
    }
}
```

The comparison of byte strings is a total order, and it is antisymmetric.
So each multiset of keys has exactly one non-decreasing arrangement: its sorted list.
The Rocq lemma `sorted_unique_canonical` (`EventCorrelation.v:7183`) proves this, also when the list repeats a key.
Headline H22 uses it to show that canonical cache keys have distinct history keys.

The check runs before the hot-store access of its group.
It covers the continuations read, each stored join group that a read or a staging loads, each staged group, and each sweep group.
So the hot store never caches an entry under a non-canonical key, and an aborted transaction stays inert (headlines H9 and H18).

A group of one channel is always canonical.
A sorted group can repeat a channel, and then $`k`$ occurrences of one channel bind $`k`$ distinct records.
In a produce-side fire, the incoming datum binds exactly once.

#### S5.6. Lock coverage (FR-4)

*Changed by [decision 94](decision-register.md#decision-94): the coverage holds the exact channel keys of phase B, not their stripes.
A collection transaction locks its own keys with `C(sid)` in phase A, and it reads the join scope under phase A.
Then it locks every key of the operation and of the scope in phase B, in one sorted call.
A channel that a staged operation touches is covered only when its key is one of the phase B keys.
The unit test `space_store_handle_lock_coverage_holds_the_exact_phase_b_keys` checks the exact coverage.
The rest of this section is the design before decision 94.*

A space transaction must not interleave with a host operation on a channel that it touches.
Otherwise the commit would apply its effects to a state that differs from the staged state.
The host keeps operations apart with [lock stripes](glossary.md#lock-stripe).
So the substrate requires that a transaction holds every stripe that the equivalent host operation would take, from `begin` to `commit`.

```text
BEGIN(lock_keys):                            ▷ SpaceTxnHost::begin, after the registration
    require lock_keys ≠ []                                       ▷ InvalidOperation
    H ← [channel_hash(k) for each k in lock_keys]
    held_A ← {h mod |stripes_A| : h ∈ H}
    held_B ← {h mod |stripes_B| : h ∈ H}
    acquire the stripes of H in phase A, ascending, and then in phase B, ascending
    capture the hot store and the set of installed channels

REQUIRE-COVERAGE(c, use):
    h ← channel_hash(c)
    if use = Produced: require (h mod |stripes_A|) ∈ held_A     ▷ UnlockedChannel
    if use = Joined:   require (h mod |stripes_B|) ∈ held_B     ▷ UnlockedChannel
    if use = Consumed: require both                             ▷ UnlockedChannel
```

Table S5.6 gives the use of each touched channel and the host lock that it mirrors.

| Touched channel | Use | Host lock at HEAD |
|---|---|---|
| The channel of a produce | `Produced`: phase A | `produce_lock`, phase A of the channel (`rspace/locks.rs:33-38`) |
| Each channel of each join group of a produce channel, and each channel of a fired group | `Joined`: phase B | `produce_lock`, phase B of the joined channels (`rspace/locks.rs:40-54`) |
| Each channel of a consume | `Consumed`: both phases | `consume_lock` (`rspace/ispace_impl.rs:202-206`, `striped_locks.rs:72-80`) |

The Rust check maps each use to the phases that it needs:

```rust
    fn require<C: Hash>(&self, channel: &C, lock_use: LockUse) -> Result<(), SpaceTxnError> {
        let hash = striped_locks::channel_hash(channel);
        let held = match lock_use {
            LockUse::Produced => self.phase_a.holds(hash),
            LockUse::Joined => self.phase_b.holds(hash),
            LockUse::Consumed => self.phase_a.holds(hash) && self.phase_b.holds(hash),
        };
        match held {
            true => Ok(()),
            false => Err(SpaceTxnError::UnlockedChannel),
        }
    }
```

Coverage depends on the stripes, not on the lock keys themselves.
A channel is covered when a lock key shares its stripe, as the unit test `space_store_handle_lock_coverage_matches_acquired_stripes` shows.
The sweep locks its own channels in both phases, so it needs no coverage check.

#### S5.7. Parent tracking (FR-5')

On `ca-canary`, no production path installs an operation order.
Outside test modules, only `commit_operation` in `space_store_handle.rs` calls `operation_context::scope` (`rspace++/src/rspace/space_store_handle.rs:3746-3749`).
So a production commit reads `operation_context::current()` as `None` in `commit_staged`, admits no parent order, and emits no sub-order (`space_store_handle.rs:3837-3840`).
`sub_order`, `admit_parent`, the tracker, and the `Some` arm of `commit_operation` are live code, and only tests reach them.
This section therefore describes only the arm of a commit under a parent order.

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): `ca-canary` has no native phlo recording. Before, since DR-132, native phlo recording named each row by its journal index. The calls of `named` and `sync_scope` wrapped each locked operation inside one row ([decision 90](decision-register.md#decision-90)).*

A commit under a parent order runs operation $`i`$ under `sub_order(parent, i)`, which appends the segment $`(i, 2)`$ to the path of the parent:

```rust
/// Path tag of a sub-order. `ReductionContext` uses 0 (operation) and 1
/// (split).
pub const SUB_OPERATION_TAG: u64 = 2;

/// Order of operation `index` of a transaction committed under `parent`:
/// `parent.path ++ [(index, SUB_OPERATION_TAG)]`.
pub fn sub_order(parent: &OperationOrder, index: usize) -> OperationOrder {
    let mut path = parent.path.clone();
    path.push_back((index as u64, SUB_OPERATION_TAG));
    OperationOrder {
        session: parent.session,
        path,
    }
}
```

Two transactions that commit under one parent would emit the same sub-orders.
So the handle admits at most one commit for each parent order in one [evaluation scope](glossary.md#evaluation-scope).

```text
state of a handle: tracker = (session, store, paths)

BEGIN-EVALUATION-SCOPE():
    tracker ← (none, none, ∅)

ADMIT-PARENT(parent, store):
    if tracker.store is not this store, or tracker.session ≠ parent.session:
        tracker ← (parent.session, store, ∅)
    require parent.path ∉ tracker.paths                          ▷ ParentOrderReused
    tracker.paths ← tracker.paths ∪ {parent.path}
```

The Rust method implements this rule:

```rust
    fn admit(
        &mut self,
        parent: &OperationOrder,
        store: StoreIdentity,
    ) -> Result<(), SpaceTxnError> {
        let same_store = self
            .store
            .as_ref()
            .is_some_and(|recorded| Weak::ptr_eq(recorded, &store));
        if !same_store || self.session != Some(parent.session) {
            self.session = Some(parent.session);
            self.store = Some(store);
            self.paths.clear();
        }
        match self.paths.insert(parent.path.clone()) {
            true => Ok(()),
            false => Err(SpaceTxnError::ParentOrderReused),
        }
    }
```

The tracker resets in three cases, and each one has a reason:

- At the start of each root evaluation, through `SpaceStoreHandle::begin_evaluation_scope`. The session id is the deploy id, so a deploy that runs again would otherwise fail with a false `ParentOrderReused`. A deploy runs again after a soft-checkpoint revert, or when a later block proposes it again.
- When the commit runs against another hot store than the recorded one. A reset or a revert replaces the hot store. The tracker records the store by a weak reference, which keeps the allocation, so a new store cannot reuse the address of a recorded one.
- When the session changes. This reset is defense in depth.

The tracker lives in the handle, which its clones share, so no host struct changes.
A commit without an operation context is not tracked, because it emits no sub-orders.

#### S5.8. Peek re-offer (FR-10)

A peek reads a value and leaves it available to other receives.
The host gets this effect in two steps: RSpace removes the peeked data, and the reducer produces each non-persistent result again (`produce_peeks`, `rholang/src/rust/interpreter/reduce.rs:1149-1169`).
[Decision 30](decision-register.md#decision-30) gives spaces the same behavior for the incoming datum.
[Decision 45](decision-register.md#decision-45) (Rule E) gives them the same behavior for the stored records that a peek binds.
It replaces the [retention](glossary.md#retention) of [decision 19](decision-register.md#decision-19), under which the substrate kept these records in place.

The substrate keeps four rules:

1. A produce-side fire never stores its incoming datum, in the staged view and at commit, in every mode.
2. Every fire removes the stored non-persistent records that it binds, as the host does. This holds for a peek fire too, on the consume side, and on the produce side for joins and repeated-channel groups.
3. The receipt keeps the persist flag of the host's `wrap_result` for every result. So the non-persistent results of a peek fire are the records that it removed and the incoming datum of a non-persistent send.
4. Staging accepts a second produce with the same identity in one transaction, and each non-persistent produce steps the counter by one.

The receipt rule of item 3 checks only that the results line up with the candidates:

```rust
/// Receipt of a fire from the host's `wrap_result`, whose result `i` belongs
/// to candidate `i` of the `candidates` candidates of the fire. Each result
/// keeps the flag of the host, so a non-persistent result tells the agent that
/// the fire removed or spent its datum (decision 45, Rule E).
pub(crate) fn fired_receipt<C, P, A, K>(
    comm: COMM,
    wrapped: MaybeConsumeResult<C, P, A, K>,
    candidates: usize,
    produce: Option<Produce>,
) -> Result<SpaceOpReceipt<C, P, A, K>, SpaceTxnError> {
```

**The re-offer.** When the send and the fired waiter are both non-persistent, the agent re-offers the datum as the next operation of the same transaction.
The re-offer is a `SpaceProduce` with the identity of `Produce::create` and the same datum bytes.
It steps the counter by one, and it makes the charges of a host produce ([CA4](#ca4-cost-mapping)).
These are the properties of the re-produce of the host reducer.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the re-offer makes the charges of a host produce. Before, it made the same observer sequence as the host, with the same authority.*
The P4 plan of a head-only queue does this in its produce loop:

```text
OFFER(d):                                    ▷ the produce plan of a head-only queue, P4
    if the queue holds a record: stage Store(d), and stop
    loop:
        W ← the head waiter, or stage Store(d) and stop
        if W does not match d: stage Store(d), and stop
        stage Fire(d, W)
        if d is not persistent and W does not peek: stop        ▷ the fire consumed d
        if W is persistent: offer d in a new transaction, and stop     ▷ decision 34, A10
        ▷ W left and d survives: offer d to the next waiter (the re-offer)
```

**The queue scenario.** A peek waiter $`W_1`$ parks, then a consuming waiter $`W_2`$ parks, and then a program sends $`d`$ once.
Table S5.8 shows the transaction of the send.
The hot store lists $`W_2`$ before $`W_1`$, because `put_continuation` inserts at the head, but the queue takes its head by `ord`.

| Step | Staged operation | COMM | $`\mathit{times}(d)`$ | Waiters after | Records after |
|---|---|---|---|---|---|
| Before | none | none | none | $`W_1`$, $`W_2`$ | none |
| 0 | `produce(d)`, Fire with $`W_1`$ | the consume of $`W_1`$, peeks $`\{0\}`$ | 1 | $`W_2`$ | none |
| 1 | `produce(d)` again, Fire with $`W_2`$: the re-offer | the consume of $`W_2`$, no peeks | 2 | none | none |

Under a parent order ([S5.7](#s57-parent-tracking-fr-5)), the commit runs operation 0 under `sub_order(parent, 0)` and operation 1 under `sub_order(parent, 1)`.
It logs the events Produce $`d`$, COMM of $`W_1`$, Produce $`d`$, and COMM of $`W_2`$.
These are the events of the host produce and of its re-produce, and the test `space_store_handle_peek_reoffer_equals_head_reproduce` compares them with HEAD.
Without $`W_2`$, operation 1 has the outcome Store, and the space holds one copy of $`d`$, as the host does after its re-produce.

Under the P1 rule before decision 30, operation 0 stored $`d`$, and $`W_2`$ then matched the stored $`d`$.
That pending match breaks the no-pending-match invariant of the queue.
The lemma `offer_p1_breaks_no_pending_match` (`EventCorrelation.v:4150`) shows the break.
The lemma `offer_keeps_no_pending_match` (`EventCorrelation.v:4112`) shows that the plan with the re-offer keeps the invariant.

The re-offer registers no authority, because `ca-canary` has no registry of introduction authorities.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): no authority registers. Before, the re-offer registered its introduction authority under the identity of the peek fire. The registry accepted an equal authority for an identity that it held (`96e0edbd7:rholang/src/rust/interpreter/accounting/mod.rs:736-743`). It refused another authority with an identity conflict, and the commit then failed at the re-offer.*

**The re-store.** A peek fire removes each stored non-persistent record that it binds, and the agent stores each one again in the same transaction ([re-store](glossary.md#re-store)).
The re-store is a `SpaceProduce` of the same record bytes, with the outcome Store and `persist = false`.
So it has the produce identity of the first send, and the record keeps its envelope and its order.
It charges as `produce_peeks` restores a datum, in the row class `Restore` (`rholang/src/rust/interpreter/reified/charges.rs:80-85`).
The re-store steps the produce counter by one, as the second send of the host does, and it bumps no collection counter.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the re-store charges as the restore of the host. Before, its `before_observe` callback registered the cost authority of the record, because `produce_peeks` sent each result with its own authority.*

The P4 plan of a head-only queue stages the re-store right after the fire of a peek receive (`Cx::restore`, `restore_peeked`):

```text
RECEIVE-ROUND(op, h):                          ▷ one round of the consume plan of a queue, P4
    stage Fire(op, h)                          ▷ the COMM removes h unless h is persistent
    if op peeks and h is not persistent:
        stage Store(h), with the record bytes of h     ▷ the re-store (decision 45)
```

The removal and the re-store must land together.
The hot store does not deduplicate data, because `put_datum` inserts every datum.
So a re-store over a substrate that kept the record would hold two copies, and a removal without a re-store would lose the record.

After each peek, the stores of the host and of the substrate are equal up to the order within each list.
The host removes a peeked record and its reducer sends it again, and the substrate removes it and the agent stores it again.
Both second sends have the same identity, the same counter step, and the same charges (headline H11).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the second sends make the same charges, and H11 states the continuation lists up to permutation. Before, both second sends had the same authority, and H11 stated equal continuation lists.*

### S6. Errors

Every failure of the substrate is a typed `SpaceTxnError`, and the substrate does not panic on any input.
Its only `expect` calls take mutexes, which fail only when another thread panicked while it held one.
`From<SpaceTxnError>` for `RSpaceError` maps `Host(e)` back to `e`, and every other variant to `InterpreterError` with its display text.
A charge error reaches the substrate as `Host(e)` (`host_error`, `rholang/src/rust/interpreter/reified/charges.rs:513`).
So the reducer keeps the classification of a charge error, for example `OutOfPhlogistons`.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the errors of the charges of [CA4](#ca4-cost-mapping) keep their class. Before, the reducer kept the classification of `OutOfPhlogistons` and `HostWorkRejected` of the observer calls.*

The column "Effect" of Table S6 uses three values.
"None" means no store change, no event, no charge, and no binding change.
"Prefix" means that the operations $`0`$ to $`i - 1`$ of the commit stay applied, and operation $`i`$ fails.
"Prefix with $`i`$" means that operation $`i`$ also stays applied.

| Variant | Raised in | Trigger | Effect |
|---|---|---|---|
| `Host(e)` | commit | A charge of operation $`i`$ fails, for example with `OutOfPhlogistons`. Play and rigged replay make the same charges, so the same charge fails in both modes ([CA4](#ca4-cost-mapping)). | Prefix. A failed issue charge leaves no event and no store change of operation $`i`$. A failed search charge keeps the logged event of operation $`i`$, and a failed result charge keeps its effects, as in the host. |
| `Host(e)` | count, sweep validation | The history reader fails. | None. |
| `InvalidOperation` | begin, stage | The lock keys are empty. A group is empty, or its length differs from the patterns. The candidates do not line up with the channels. The produce channel is not in the fired group. A produce fire has not exactly one incoming candidate, or it does not carry the produced record. A consume fire has an incoming candidate. | None. |
| `InvalidOperation` | any step | A channel or a record cannot be serialized with bincode. | None, or prefix when a commit check of operation $`i`$ raises it. |
| `MixedArrowJoin` | stage | The peeks are neither empty nor all binds $`\{0, \dots, n - 1\}`$. | None. |
| `NotInView` | stage | The waiting continuation of a produce fire is not in the view. A stored candidate does not name its record byte for byte. A fire binds a non-persistent record twice. | None. |
| `InstalledChannel` | read, stage, sweep | A touched channel belongs to an installed system process. | None. |
| `StoreSwapped` | commit | A reset or a revert replaced the hot store between `begin` and `commit`. | None. |
| `ReplayDivergence` | commit | In rigged replay or reporting, the COMM of a fire of operation $`i`$ differs from the COMM of its recorded row (`check_outcome`). | Prefix. Operation $`i`$ makes no charge, logs no event, and changes no store entry or binding. |
| `RowDivergence` | commit | In rigged replay or reporting, operation $`i`$ has no recorded row. The end rule commits only the operations with a row, so this is a defect. | Prefix. |
| `NotReady` | ready check | In rigged replay, the job is not ready: its predecessors are not used, or the log has no candidate row of the job ([CA2](#ca2-rigged-replay-order)). | None. The job parks its ticket. |
| `RecordEnded` | stage | In rigged replay, no row fits the operation, or the record ended before it ([S5.1](#s51-staging)). | None. The call stages nothing, and the staging ends. |
| `RecordCut` | commit | In rigged replay, the record of the job ended before its last operation. | Prefix, with the issue charge of the operation at which the record ended. The job keeps a cut ticket, which `check_replay_data` reports, and it ends without an error. |
| `Inconsistent` | stage | A view change fails after validation. This is a defect, and the transaction closes. | None. |
| `Inconsistent` | commit | A read-only check of operation $`i`$ fails: the joins changed, the COMM differs, or a removed entry is not at its staged position. In rigged replay, a row of operation $`i`$ is used, or it names another event. | Prefix. |
| `Inconsistent` | sweep | A removal fails, or the sweep leaves residue. This is a defect. | The removals before the failure stay. |
| `EventCoverage` | commit | A staged effect of operation $`i`$ has no event, or a COMM comes before its trigger event. This is a defect. | Prefix with $`i`$. |
| `SweepCrossesDurable` | sweep | A join of a swept channel also names a channel that the sweep keeps. | None. |
| `SweepTouchesPersisted` | sweep | A swept channel or group has a leaf at the history root. | None. |
| `Finished` | read, stage, commit | The transaction committed, or it closed after a failed view change. | None. |
| `NonCanonicalChannelOrder` | read, stage, sweep | A group, given or stored, is not non-decreasing by store identity. | None, and no cache entry under a non-canonical key. |
| `UnlockedChannel` | stage | The transaction does not hold the stripe of a touched channel in the phase that the host uses. | None. |
| `ParentOrderReused` | commit | A transaction already committed under the current parent order in this evaluation scope. | None. |
| `CounterOverflow` | stage | A counter would pass $`2^{31} - 1`$. | None. |
| `CounterOverflow` | commit | The host counter of a non-persistent produce has no room, or a live COMM counter overflows. | Prefix. |
| `NestedTransaction` | begin, sweep | The current task already holds an open transaction or a running sweep of the handle. | None, and no lock. |

A staging error other than a failed view change leaves the transaction open, so the agent can continue, commit, or drop it.
After `RecordEnded`, every later stage call fails with `RecordEnded`, and the commit applies the end rule ([S5.2](#s52-commit)).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay has four new errors, and `ReplayDivergence` changed its meaning. Before, `ReplayDivergence` named an [unpaired fire](glossary.md#unpaired-fire), after the observer calls of play. The variant `NativeReplayDirectiveUnsupported` refused a directive of the observer. No staging error came from pairing.*

### S7. Locking and ordering

A transaction takes its stripes in `begin`, through the host `consume_lock` (`rspace/locks.rs:24-29`, `replay_rspace.rs:123-125`).
It holds them until it commits, closes after a failed view change, or is dropped.
An agent must keep three rules while a transaction is open:

- Call no host `ISpace` operation. A tokio mutex is not re-entrant, so the call would wait for a stripe that the transaction holds.
- Open no second transaction of the same handle in the same task. The handle refuses it with `NestedTransaction` (FR-9), and it refuses a sweep in the same way (FR-9').
- Await no other work between `begin` and `commit` ([decision 34](decision-register.md#decision-34)).

The handle identifies a task by its tokio task id, and code without a task by its thread id.

**Proposition 1 (no deadlock).**
Let each holder of stripes take them as `acquire_locks` does, and let each task keep the three rules above.
Then no set of stripe holders can deadlock.

*Proof sketch.*
Order the stripes totally: every phase-A stripe comes before every phase-B stripe, and the stripes of one phase follow their index.
Write $`s \prec s'`$ when the stripe $`s`$ comes before the stripe $`s'`$ in this order.
Each holder takes its stripes in strictly ascending order of $`\prec`$.

`acquire_locks` sorts and deduplicates the indices of one phase (`striped_locks.rs:39-70`).
`consume_lock` takes phase A before phase B (`striped_locks.rs:72-80`), and `produce_lock` takes one phase-A stripe before its sorted phase-B stripes (`rspace/locks.rs:33-57`).
A transaction, a sweep, and a host operation each take their stripes this way.
The three rules forbid any other acquisition of a stripe while a transaction is open.

Assume a cycle of holders $`T_1, \dots, T_k`$, where $`T_j`$ waits for the stripe $`s_j`$ that $`T_{j+1}`$ holds, with $`T_{k+1} = T_1`$.
The holder $`T_{j+1}`$ holds $`s_j`$ while it waits for $`s_{j+1}`$, and it takes stripes in ascending order, so $`s_j \prec s_{j+1}`$.
Around the cycle, this gives $`s_1 \prec s_1`$, which contradicts the strict order.
So no circular wait exists, and without a circular wait no deadlock exists [[CES71](#ref-ces71)].

**Proposition 2 (sub-order contiguity).**
Let a transaction with $`n \geq 1`$ operations commit under the parent order $`P`$ with the path $`p`$, and let $`Q_i`$ be `sub_order(P, i)`.
Then $`P < Q_0 < Q_1 < \dots < Q_{n-1}`$.
Under the path-form hypothesis below, no other order of the same session lies between $`P`$ and $`Q_{n-1}`$, or equals some $`Q_i`$.

*Proof sketch.*
A causal path compares as its list of segments in lexicographic order, and an operation order compares its session first (`operation_context.rs:129-156`).
The path $`p`$ is a proper prefix of each $`Q_i`$, so $`P < Q_i`$, and $`Q_i < Q_j`$ exactly when $`(i, 2) < (j, 2)`$, which is when $`i < j`$.

Now let $`R`$ be another order of the session.
If $`R`$ lies strictly between $`P`$ and $`Q_{n-1}`$, then $`R`$ must extend $`p`$, because $`P`$ and $`Q_{n-1}`$ agree on every segment of $`p`$.

The hypothesis of the proof is the path form $`u \mathbin{+\!\!+} [(k, 0)]`$ for every order of the session that is not a sub-order.
This is the form that the deterministic scheduler of the old base emitted before DR-132 (`rholang/src/rust/interpreter/deterministic_reduction.rs` at commit `4d67b5ccc`, lines 84 to 135).
On `ca-canary`, no production path installs an operation order ([S5.7](#s57-parent-tracking-fr-5)), so only the tests of the substrate open such a scope.
Each segment of the prefix $`u`$ is a split segment $`(k', c + 1)`$ for the child $`c`$ of a split at the step $`k'`$.
This is the compacted split DR-84 of `feature/cost-accounted-rho`, which the campaign merged at `4d67b5ccc`.

No segment of $`u`$ is an operation segment, so a path of this form never continues after its final operation segment.
So no path of this form extends $`p`$.
A path of this form ends with $`(k, 0)`$, and a sub-order ends with $`(i, 2)`$, so no path of this form is a sub-order.
A split segment can have the second component 2, so this last argument uses the final segment, not the presence of the tag.

The parent of another transaction has this form too, because a commit starts no transaction inside a sub-order scope.
So its sub-orders extend its own parent path, which is not $`p`$ within one evaluation scope (FR-5'), and they cannot extend $`p`$ either.

Headline H8 (`sub_order_between`) proves this result in Rocq for paths of this form.

`ca-canary` has no ordered event log, so the orders do not arrange the log.
The host pushes each event to one event log at the moment of its operation (`rspace/trace_log.rs:111-145`).
A transaction holds the stripes of its lock keys until its commit ends.
So no other event of its lock-key channels comes between its events, and replay finds them in commit order ([CA2](#ca2-rigged-replay-order)).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the plain event log of `ca-canary` holds the commit order. Before, the ordered event log of the old base grouped the events by operation order. So the events of the transaction formed one block, after the events of $`P`$ and before the events of the next order of this form.*

**Proposition 3 (serializability).**
With lock coverage, every interleaving of space transactions and host operations has the effect of a serial order of the committed units.

*Proof sketch.*
A transaction is a two-phase-locking unit [[EGLT76](#ref-eglt76)].
It takes all its stripes in `begin`, before its first read, and it releases them only when it ends.
Lock coverage gives each staged operation every stripe that the equivalent host operation takes, in the same phase.
So a host operation that conflicts on a touched channel runs either before `begin` or after the commit.

The read-only checks at commit confirm that each changed entry still has its staged value.
The TLA+ model `TxnLockCoverage.tla` checks this result as the invariant T5 over every interleaving of its bounded configurations [[Lam94](#ref-lam94)].

Figure S7 shows a full cycle of play, checkpoint, replay, and sweep.

![Checkpoint, rigged replay and sweep as a sequence. Play on the proposer: the reducer starts the evaluation scope, the space agent opens a transaction through the handle, reads the staged view, stages operations and commits. The commit makes the play steps of each host operation: the issue charge, the log of its events, the search charge, the store or the fire in the hot store, and the result charge. At the end of the deploy the reducer sweeps the volatile channels, which removes their data rows only, with no event and no charge. The checkpoint turns the hot store changes into history actions. The deletes of the swept data keys find no leaf and change nothing, and the continuations and joins of the volatile channels reach the trie as dead entries. Rigged replay on the validator: rig binds each recorded COMM under its logged IO events and builds the order state again, and the scope starts. The job checks the readiness of its first row, or parks on a ticket. The agent stages the same operations as play, and each staging takes the recorded row of its operation (rules R0 to R7). The commit checks each slot and makes the replay steps with the charges of play. An operation whose outcome is the outcome of its slot writes the hot store, and a fire removes its bindings and commits the rows of its IO and COMM positions. An operation whose outcome or COMM differs from its row fails with ReplayDivergence or Inconsistent before any effect, and the operations before it stay applied. The data-only sweep runs at the same point as in play, check_replay_data finds no unused binding and no ticket left, and the checkpoint gives the root of play.](diagrams/07-checkpoint-replay-sweep.svg)

*Figure S7. Source: [diagrams/07-checkpoint-replay-sweep.puml](diagrams/07-checkpoint-replay-sweep.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

Figure S7a shows a restart in three processes, as the suite `reified_restart_rehydrate.rs` runs it.
The state of a space crosses a restart only through the history trie, because no Reified state outlives an evaluation.
So the first operation after a restart reads the config and the records through the store of its host.
A read charges nothing, so the operation pays what it pays on a warm runtime (design v3 RH-1 to RH-4, rule NE-2).

![Restart and lazy attach as a sequence over three processes, an LMDB store, the space agent and the store of its host. Process 1 plays block 1: it creates the spaces, stores records and waiters, certifies each play by rigged replay, and checkpoints the config, the counters, the records, the markers, the waiters and the handle into the store at root R1. Process 2 opens the store at R1 with an empty hot store. The first operation on a space reads the config from the history, and the read charges nothing. The agent reads the records and the waiters of the operation, stages and commits with the charges of each host operation, and process 2 checkpoints root R2 and writes the pre-state and post-state roots, the cost and the event log of each deploy. Process 3 opens the store at the pre-state root of each deploy, rigs its event log, and runs rigged replay, the replay data check and the checkpoint, which reach the post-state root and the cost of play. The parent certifies every record of blocks 1 and 2 from the empty root, in one process over an in-memory store, and each replay reaches the post-state root and the cost of its record and uses each COMM event of its log.](diagrams/07a-restart-lazy-attach.svg)

*Figure S7a. Source: [diagrams/07a-restart-lazy-attach.puml](diagrams/07a-restart-lazy-attach.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

### S8. What is unchanged

*This section records the checklist as P1 kept it on the old base. On `ca-canary`, item 11 does not hold, because no observer exists and a space operation charges as its host operation ([decision 157](decision-register.md#decision-157)). Item 21 does not hold either: the port edits `dispatch.rs` and `contract_call.rs`, and `ca-canary` has no native replay session ([decision 153](decision-register.md#decision-153)). The footprint policies `p1`, `d47` and `p8` pin files of the old base. Item 12 and the gates below describe `ca-canary`.*

P1 keeps every item of the consensus-preservation checklist of the plan that concerns ordinary execution.
No production path calls the substrate in P1, and the footprint policy `p1` pins every other source file at the baseline.
Table S8 maps the checklist items to the reason and to the gate that shows it.

| Item | Checklist item | Why P1 keeps it | Gate |
|---|---|---|---|
| 1 | The COMM produce sort is unchanged. | The substrate builds every COMM with `COMM::new`, and `trace/` is frozen. | R1, footprint `p1`, legacy golden corpus |
| 2 | The host never retains peeked or matched-persistent data. | The host code is unchanged. Since [decision 45](decision-register.md#decision-45), spaces do not retain peeked records either. | R2, the six HEAD peek tests |
| 3 | Joins stay greedy, and `Match` is unchanged. | The matcher modules are frozen. | R3, footprint `p1` |
| 4 | No production EventCoverage exists. | `casper/src` is frozen. The substrate correlates events only inside its own commit. | Footprint `p1` |
| 5 | Leaf, serializer, and event-struct formats are unchanged, and host structs too. | `internal.rs`, `serializers/`, and `trace/` are frozen. | R4, R5, footprint `p1` |
| 6 | The derived bincode of `Datum`, `WaitingContinuation`, and `Produce` is unchanged. | `internal.rs` and `trace/` are frozen. | Legacy golden corpus |
| 7 | Produce and consume identities are unchanged. | The substrate uses only `Produce::create` and `Consume::create`. | Legacy golden corpus |
| 8 | Event proto bytes are unchanged. | The protobuf files are frozen. | R5 |
| 9 | The merger is unchanged. | `merger/` and `casper/src` are frozen. | Footprint `p1` |
| 10 | Host replay acceptance is unchanged. | `replay_rspace.rs` gains one `mod` line only. | R9, `space_store_handle_host_replay_accepts_txn_play_log` |
| 11 | Cost and host-work accounting are unchanged in P1. | The accounting module is frozen, and the substrate drives the existing observer. | R6 |
| 12 | The continuation lists of the hot store are unchanged. | `hot_store.rs` is frozen. Like `put_continuation` of `ca-canary`, the view keeps equal continuations, the newest first. | `view_put_continuation_keeps_equal_continuations_newest_first` |
| 13 | The checkpoint root is unchanged in P1. | No ordinary path reaches the substrate. | `runtime_spec`, R8, legacy golden corpus |
| 14 | Scheduler footprints of host intents are unchanged. | `rholang/src` is unchanged in P1. | Footprint `p1` |
| 15 | System byte names are unchanged. | `rholang/src` is unchanged in P1. | Footprint `p1` |
| 16 | No schema shift happens. | The protobuf files are frozen, and ordinary terms keep their bytes. | R7, `runtime_spec` |
| 17 | `ISpace` implementors compile unchanged. | `rspace_interface.rs` and `ispace_impl.rs` are frozen. | Workspace build, footprint `p1` |
| 21 | `contract_call.rs`, `dispatch.rs`, `ispace_impl.rs`, and the cost-accounting module are byte-identical, with two approved exceptions. Decision 47 approves the accessor `space_store` of the native replay session. Decision 78 approved the v6 host-work limits of one native replay test, until decision 89 retired it. | The policy `campaign`, which `p1` extends, freezes them. From decision 47, the policy `d47` approves the accessor as the only production edit of the accounting module. From decision 78, the policy `p8` also approves one test edit. | Footprints `p1`, `d47` and `p8` |
| 22 | The parser is a conservative extension of HEAD parsing. | Every repository source normalizes to the bytes of HEAD. | `ordinary_source_normalization_unchanged` |

Items 18 to 20 concern the space machinery of P4 to P7, which P1 does not add.
The sweep already supports item 20.
It refuses keys with a leaf in the history trie, and joins that also name a channel that it keeps.

The gates are these tests and checks:

- **R1 to R9.** `rholang/tests/reified_ordinary_regression.rs` compares nine aspects of ordinary execution with a corpus captured on the branch at `4ae48140c` of `ca-canary` (`test-vectors/ordinary-execution-v2.json`). The aspects are the COMM sort, peeks, greedy joins, leaf bytes, event bytes, cost vectors, term bytes, a state dump, and play-replay equality. R6 measures each cost program on the play runtime of `ca-canary`.
- **Legacy golden corpus.** `rspace++/tests/legacy_golden_corpus.rs` checks channel hashes, event identities, the empty radix root, and a non-empty root with its event against `test-vectors/legacy-golden-corpus-v1.json`.
- **Source normalization.** The test `ordinary_source_normalization_unchanged` in `rholang/tests/reified_source_normalization.rs` parses and normalizes the repository sources. It compares the bytes with a corpus of the 211 sources that `ca-canary` tracks at `4ae48140c` (`test-vectors/ordinary-source-normalization-v2.json`).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): the two corpora were captured again on `ca-canary`. Before, both were captured from the merge of `702496775` with decision 112, and R6 ran the cost programs in native execution.*

- **Footprint policy `p1`.** The script `scripts/verify-reified/check-footprint.py` compares the pinned files with the SHA-256 digests of the base revision. It allows only the edits of Table S1.1. At the P1 milestone the base was `6f7a80da3` (`test-vectors/head-file-digests-6f7a80da3.json`). Since the merge of `feature/cost-accounted-rho` it is `4d67b5ccc` (`test-vectors/head-file-digests-4d67b5ccc.json`, [verification 8.8](verification.md#88-the-merge-of-featurecost-accounted-rho)). These digests name the old base, so the policy checks only the old branch `feature/reified-rspaces`.
- **`runtime_spec`.** The two casper tests `empty_state_hash_should_be_the_same_as_hard_coded_cached_value` and `state_hash_after_fixed_rholang_term_execution_should_be_hash_fixed_without_hard_fork` keep their constants.

To run the gates, do these steps from the repository root:

1. On the old branch only, run `python3 scripts/verify-reified/check-footprint.py --policy p1`.
2. Run `cargo test -p rholang --release --test reified_ordinary_regression --test reified_source_normalization`.
3. Run `cargo test -p rspace_plus_plus --release --test legacy_golden_corpus`.
4. Run `cargo test -p casper --release runtime_spec`.

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): step 1 applies to the old branch only. Before, step 1 checked the branch of the work against the digests of its base.*

### S9. Verification

The substrate has formal models in Rocq and TLA+, property-based tests for each headline and invariant, deterministic suites, and negative controls.
The [model map](../../../formal/reified-rspaces-model-map.json) links each Rust item to the models.
The [invariant map](../../../formal/reified-rspaces-invariant-map.json) links each headline and invariant to its property tests.

**Rocq headlines.** Table S9.1 lists the 24 headlines of the substrate: the 22 headlines of P1, and H28 and H29 of P9.
Each one closes under the global context, with no axiom, no parameter, and no admitted proof.

| Id | Headline | Citation | Statement | Property tests |
|---|---|---|---|---|
| H1 | `commit_trace_eq_host` | `EventCorrelation.v:5607` | A commit makes the observer calls, events, and status of the host run of the same operations. | `prop_space_txn_play_trace_equals_host`, `prop_space_txn_repeated_channel_groups_equal_host` |
| H2 | `commit_state_eq_host` | `EventCorrelation.v:5667` | A commit leaves the store of the host run, with data lists and continuation lists equal up to permutation. | `prop_space_txn_play_root_equals_host`, `prop_space_txn_repeated_channel_groups_equal_host` |
| H3 | `counter_timing_play_replay` | `EventCorrelation.v:6310` | The play closure and the replay rule give the same COMM counters. | `prop_counter_timing_play_equals_replay` |
| H4 | `verify_sound_complete` | `EventCorrelation.v:6400` | Verify pairs a COMM exactly when the log holds the trigger event and a free occurrence remains. `recorded_comms` reports the same copies. A replay fire without its trigger event stages unpaired, and an unpaired fire never commits: it emits no event or effect, and it keeps the bindings and the store (decision 36). | `prop_space_txn_replay_divergence_typed_at_commit`, `prop_space_txn_replay_requires_trigger_event` |
| H5 | `replay_pairs_each_comm_once` | `EventCorrelation.v:6604` | Replay pairs each recorded COMM occurrence at most once. | `prop_space_txn_repeated_channel_groups_equal_host`, `prop_space_txn_peek_restore` |
| H6 | `view_commit_coherent` | `EventCorrelation.v:5693` | The staged view equals the committed store. | `prop_space_txn_view_equals_committed_store` |
| H7 | `joins_lockstep_preserved` | `EventCorrelation.v:5716` | Join entries stay in lockstep with the waiting continuations. | `prop_space_txn_joins_lockstep` |
| H8 | `sub_order_between` | `EventCorrelation.v:8484` | Sub-orders follow the parent order, precede its successors, and are contiguous and unique. | `prop_sub_orders_contiguous_and_disjoint` |
| H9 | `abort_inert` | `EventCorrelation.v:7269` | A drop, an access error, and a commit after a store swap change no store, binding, observer call, or event. | `prop_space_txn_abort_inert`, `prop_space_txn_non_canonical_inputs_fail_closed` |
| H10 | `coverage_total` | `EventCorrelation.v:6196` | Every store change of a commit has its event. | `prop_event_coverage_holds_for_generated_commits` |
| H11 | `peek_reproduces_trace_eq_host` | `EventCorrelation.v:5947` | With the re-offer and the re-stores as the next operations, a commit makes the calls, events, status, and bindings of the host run, whose reducer sends the peeked data again. The stores are equal up to the order of each data list and each continuation list ([decision 45](decision-register.md#decision-45)). | `prop_space_txn_peek_restore` |
| H12 | `reporting_trace_is_replay_trace` | `EventCorrelation.v:7354` | Reporting stages and commits as replay does. | `prop_space_txn_reporting_equals_replay`, `prop_space_txn_peek_restore` |
| H13 | `sweep_exact` | `VolatileSweep.v:957` | The sweep removes exactly the data of the volatile channels, and it keeps every waiting continuation and join entry. Through the handle, a sweep in a task with an open transaction fails closed. | `prop_sweep_volatile_exact_and_root_neutral` |
| H14 | `delete_absent_identity` | `VolatileSweep.v:1035` | A history delete of an absent key changes nothing. | `prop_sweep_volatile_exact_and_root_neutral` |
| H15 | `sweep_root_neutral` | `VolatileSweep.v:1319` | The checkpoint after a sweep gives the trie of the store without the swept data keys. When each cached key is a swept data key, the root does not change. | `prop_sweep_volatile_exact_and_root_neutral` |
| H16 | `leaf_count_is_length` | `VolatileSweep.v:1371` | The root leaf record count is the length of the data list. | `prop_root_leaf_record_count_matches_history` |
| H17 | `non_canonical_fails_closed` | `EventCorrelation.v:7211` | A group that is not non-decreasing fails before any store or cache effect. The sorted list is the only canonical member of its permutation class. | `prop_space_txn_non_canonical_inputs_fail_closed`, `prop_space_txn_repeated_channel_groups_equal_host` |
| H18 | `canonical_reads_root_neutral` | `VolatileSweep.v:1486` | Reads of canonical keys leave the checkpoint root unchanged. | `prop_space_txn_reads_root_neutral` |
| H20 | `parent_order_single_txn` | `EventCorrelation.v:8757` | Sub-orders are unique in an evaluation scope, and each reset admits the same parent again. | `prop_space_txn_parent_order_single_commit` |
| H21 | `view_identity_is_store_identity` | `EventCorrelation.v:8878` | View lookups agree with store lookups by store identity. | `prop_space_txn_store_identity_ignores_ord_only_fields`, `prop_space_txn_par_identity_ignores_locally_free` |
| H22 | `checkpoint_rejects_duplicate_key_actions` | `VolatileSweep.v:1670` | The checkpoint refuses two actions on one history key, and canonical cache keys have distinct history keys. | `prop_space_txn_non_canonical_inputs_fail_closed` |
| H23 | `replay_reproduces_play_run` | `EventCorrelation.v:7894` | With the commit log of play, replay stages the operations of play, and its commit makes the observer calls, events, status, and store of play. So an operation that play rejects fails replay at the same call, after the same prefix (decision 36). | `prop_space_txn_replay_reproduces_play_rejection` |
| H28 | `coverage_commit` | `EventCorrelation.v:8131` | With the leaf-hash, decoded-row, and event-multiplicity premises, a Produce of the log of a commit names the channel of each changed data leaf, and a Consume names the group of each changed continuation leaf and join (P9, amendment A10). | `prop_event_coverage_holds_for_generated_commits` |
| H29 | `two_block_replay_preserves_roots` | `EventCorrelation.v:8270` | With a hash premise, a validator that resets to the root of play before each of two blocks and replays each block with the log of play gets the events, statuses, stores, and roots of play (P9, amendment A10). | `prop_space_txn_two_block_replay_preserves_roots`, `space_native_vectordb_replay_equal` |

The models are [EventCorrelation.v](../../../formal/rocq/reified_rspaces/theories/EventCorrelation.v), with H1 to H12, H17, H20, H21, H23, H28, and H29, and [VolatileSweep.v](../../../formal/rocq/reified_rspaces/theories/VolatileSweep.v), with H13 to H16, H18, and H22.
Since [decision 36](decision-register.md#decision-36), H1, H2, and H11 assume in replay that every staged fire paired, which a successful staging implied before.
H4 and H23 cover the unpaired fire.
H23 assumes that the observer ignores the stateless directive queries and gives no directive.
The lemma `replay_premises_satisfiable` (`EventCorrelation.v:8955`) shows that the observer of a phlo limit meets both premises.
The lemmas `coverage_commit_premises_satisfiable` (`EventCorrelation.v:8970`) and `two_block_hash_premise_satisfiable` (`EventCorrelation.v:8984`) show that the premises of H28 and H29 can hold, so neither headline is vacuous.

The replay of the model is the pairing of P1 and decision 36.
Rigged replay on `ca-canary` follows the recorded rows instead, and [CA3](#ca3-correctness-of-the-rigged-replay-order) proves its rules.
The model keeps the observer as an abstract parameter, and every headline holds for every observer.
`ca-canary` declares the trait `RSpaceAccountingObserver`, but no code installs an observer (`rspace++/src/rspace/rspace_interface.rs:39-73`, `97-109`).

So the branch is the instance whose observer accepts every call and gives no directive.
The premise of H1 holds on the branch.
A charge of the branch is not an observer call, so H23 gives the run of play only when no charge fails.
Lemma L9 of CA3 gives the agreement of play and replay when a charge fails.

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): H2 and H11 state each continuation list up to permutation, because `put_continuation` keeps equal continuations. Before, the continuation lists of the substrate and the host were equal.*

*Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): H13 and H15 state the data-only sweep. Before, the sweep also removed the continuations and the join entries, and the checkpoint gave the trie of the durable changes alone.*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the replay properties of the substrate run again, and H4, H12, H23 and H29 name them. Before, H4, H19 and H23 named the properties of native replay, `prop_native_space_replay_fails_closed` and `prop_native_space_replay_denial_keeps_prefix`.*

*Changed by the base change to `ca-canary` ([decision 160](decision-register.md#decision-160)): the substrate has no headline H19, because `ca-canary` has no replay directive. Before, H19 (`directive_fails_closed`) stated that a replay directive rejects the operation with no effect, and P1 had 23 headlines.*

**TLA+ invariants.** Table S9.2 lists the invariants of the two TLA+ modules [[Lam94](#ref-lam94)].
TLC explores the complete state space of each safe configuration.
Apalache checks the inductive forms `IndInv` and `LockIndInv` with a base step and an induction step.

| Id | Invariant | Module | Safe configurations | Negative controls |
|---|---|---|---|---|
| T1 | `ReplayPrefixEqual` | `CheckpointReplay.tla` | `MC_CheckpointReplay.cfg`, `MC_CheckpointReplay_TwoBlock.cfg`, and the two configurations of decision 45: `MC_CheckpointReplay_Peek.cfg`, `MC_CheckpointReplay_Peek_TwoBlock.cfg` | `UuidUnsafe.cfg`, `AcceptUnpairedUnsafe.cfg` |
| T2 | `SameRootIffSameState` | `CheckpointReplay.tla` | The same | `RootIgnoresVolatileUnsafe.cfg` |
| T3 | `PairedOnce` | `CheckpointReplay.tla` | The same, and Apalache through `IndInv` | `DoublePairUnsafe.cfg`, `DoublePairUnsafe_IndStep_Apalache.cfg` |
| T4 | `NoVolatileResidue` | `CheckpointReplay.tla` | The same, and Apalache through `IndInv` | `DataResidueUnsafe.cfg`, `DataResidueUnsafe_IndStep_Apalache.cfg` |
| T5 | `Serializable` | `TxnLockCoverage.tla` | `MC_TxnLockCoverage.cfg`, and Apalache through `LockIndInv` | `UncoveredChannelUnsafe.cfg`, `UnjoinedChannelUnsafe.cfg`, and their Apalache step forms |
| T6 | `ReplayOutcomeEqual` | `CheckpointReplay.tla` | The same as T1 | `StagingDivergenceUnsafe.cfg` |
| None | `MergeFindsJoins` | `CheckpointReplay.tla` | The four safe TLC configurations | `FullSweepUnsafe.cfg` |

The modules are [CheckpointReplay.tla](../../../formal/tlaplus/reified_rspaces/CheckpointReplay.tla) and [TxnLockCoverage.tla](../../../formal/tlaplus/reified_rspaces/TxnLockCoverage.tla).
Each configuration file starts with a line that states its bounds.
For example, `MC_TxnLockCoverage.cfg` covers two channels on two stripes, the groups that repeat a channel, two transactions, and two host operations.
Since decision 36, the deploy of each block in `CheckpointReplay.tla` has a phlo limit, and the proposer may omit the COMM of its last fire.
T6 states that an honest block is never rejected, and that its replayed deploy ends with the failure and the spending of play.

Since [decision 45](decision-register.md#decision-45), the module also models peeks under Rule E.
[Decision 90](decision-register.md#decision-90) retired its Legacy mode with the invariant U13 `LegacyChargesFollowHost` ([N10](#n10-legacy-charges)).

T4 states that no history trie holds a record of a volatile channel.
`MergeFindsJoins` states that the merge finds the join entry of each consume that a block affects.
The merger of `ca-canary` needs that entry, and it panics without it (`rspace++/src/rspace/merger/state_change.rs:380-412`).
`FullSweepUnsafe.cfg` also removes the continuations and the join entries, and it refutes exactly `MergeFindsJoins`.

*Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): T4 covers the data of the volatile channels only, and `MergeFindsJoins` is new. Before, T4 also covered their continuations and join entries, and its controls were `JoinResidueUnsafe.cfg` and `JoinResidueUnsafe_IndStep_Apalache.cfg`.*

`CheckpointReplay.tla` keeps the replay rule of decision 36.
The module `RiggedSpaceReplayOrder.tla` checks the rules of rigged replay with 11 configurations and 17 controls ([CA2](#ca2-rigged-replay-order)).

**Property tests.** The invariant map names 25 properties.
Twenty-four are in [reified_space_store_handle_props.rs](../../../rspace++/tests/reified_space_store_handle_props.rs), and `prop_space_txn_par_identity_ignores_locally_free` is in [reified_space_store_handle_par.rs](../../../rholang/tests/reified_space_store_handle_par.rs), over real `Par` channels.
Each property runs 64 cases with a fixed seed and without failure persistence, so a run is repeatable and writes nothing to the source tree.
Where a property allows it, the generators also make groups that are not canonical, which the substrate must reject with no effect.
They also make sorted groups that repeat a channel, which the substrate must accept.

**Deterministic suites.** Table S9.3 lists the other suites of the substrate.

| Suite | Tests | Subject |
|---|---|---|
| [reified_space_store_handle.rs](../../../rspace++/tests/reified_space_store_handle.rs), group A | 21 | Host parity of every operation shape, checked against a twin host. |
| Group B | 5 | Checkpoints, history read-through, and a round trip through an LMDB directory that is closed and opened again. |
| Group C | 10 | Replay parity with host replay in both directions, the typed divergence at commit, an unused COMM at `check_replay_data`, the admission rule R5, and the replay of a rejection of play. |
| Group D | 7 | The volatile sweep. |
| Group E | 3 | Reporting delegation. |
| Group F | 15 | The review regressions: canonical order, store identity, trigger-key pairing, lock coverage, one commit per parent order, nested begin, sweep bookkeeping, and peeks in replay. |
| Group G | 12 | The round-2 rules: repeated channels, parent tracking per scope, the cost of the commit checks, and the nested guard of the sweep. Also the priced walk of `ca-canary`, which refuses a persistent incoming record bound at two positions. |
| Group H | 8 | The round-3 rule and Rule E of [decision 45](decision-register.md#decision-45): the peek re-offer, the re-store, the queue scenario, host parity, replay, reporting, the receipt flags, and the control of a re-store without the removal. |
| Unit tests in `space_store_handle.rs` (18), `space_play.rs` (5), and `space_replay.rs` (11) | 34 | The order of sub-orders, the list rules of the view, the event correlation, the peeks rule, the store identity, canonical groups, lock coverage, the parent tracker, the registration, claimed positions, and receipt flags. Counter overflow and the footprint key in play. The order state, the end rule, the tickets, and the sweep in rigged replay. |
| `rholang/tests/reified_space_txn_host_bounds.rs` | 1 | The `Par` instance of `SpaceTxnHost` for the three hosts. |
| `rholang/tests/reified_space_store_handle_par.rs` | 3 | The dedup of `TaggedContinuation`, the store identity of `Par` channels that differ only in `locally_free`, and the property `prop_space_txn_par_identity_ignores_locally_free`. |

**Negative controls.** Each control shows that a check or a proof depends on the rule that it covers:

- The script [rocq-negative-controls.py](../../../scripts/verify-reified/rocq-negative-controls.py) runs 29 mutants of the P1 models. Eleven cover FR-1 and FR-1', six cover FR-5', and one covers FR-9'. Four cover FR-10, three cover decision 36, one covers decision 44, and three cover Rule E of [decision 45](decision-register.md#decision-45). Each mutant must fail to compile inside its expected lemma.
- The base change adds `ec-h2-claims-equal-continuations` for H2, and five mutants of the full sweep for [decision 159](decision-register.md#decision-159), for example `vs-sweep-keeps-data`.
- Nine unsafe TLC configurations each refute exactly their invariant, and four Apalache step controls each break their inductive invariant.
- The P4 test `space_queue_out_of_phlo_sweep_replays_equal` is the control of decision 36. On the code before the fix, 143 of its 232 deploys replayed to another outcome than play.
- The unit tests `correlation_rejects_datum_without_produce_event` and `correlation_rejects_comm_before_trigger` show that the event correlation rejects a defect.
- One control test pins host behavior that the substrate avoids: `space_store_handle_host_permuted_keys_break_checkpoint_control`.
  *Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): `ca-canary` has no `remove_all_continuations`, and the data-only sweep keeps every join entry (`space_store_handle_sweep_keeps_join_entries`). Before, the control `space_store_handle_remove_all_continuations_keeps_joins_control` pinned that this host operation kept the join entries.*
  *Changed by [decision 89](decision-register.md#decision-89) (DR-129 of the base): host replay now orders a repeated channel as host play does.
  So `space_store_handle_host_replay_follows_a_repeated_channel` replaces the third control, `space_store_handle_host_replay_repeated_channel_control`, and checks that host replay reaches the play root.*

To run the verification, do these steps from the repository root:

1. Run `scripts/check-reified-rspaces-proofs.sh` to build the Rocq models and run their negative controls.
2. Run `scripts/check-reified-rspaces-tla-invariants.sh` for the TLC, Apalache, and unsafe-configuration legs.
3. Run `python3 scripts/verify-reified/check-model-map.py` and `python3 scripts/verify-reified/check-invariant-map.py`.
4. Run `cargo test -p rspace_plus_plus --release` for the substrate suites and properties.
5. Run `cargo test -p rholang --release --test reified_space_store_handle_par --test reified_space_txn_host_bounds`.

The scripts write their logs under `target/verification/reified-rspaces/` and never under `/tmp`.

### S10. Limits

**The always-on checks cover changed entries only.** The commit checks of FR-7' run in every build profile, so debug and release builds commit identical results.
Each check reads only the entries that its operation changes.
Before the effect, it checks the removed records, the position of a removed continuation, and the join groups of the produce channel.
After the effect, it correlates the staged effects with the events of the operation.

The checks do not read inserted entries back.
The hot store returns whole lists, so a read-back would copy the whole list.
The port leaves `hot_store.rs` of `ca-canary` unchanged ([CA5](#ca5-base-edit-register)), so the substrate cannot add a cheaper accessor.
Headline H6 (`view_commit_coherent`) and the property `prop_space_txn_view_equals_committed_store` cover the inserted entries instead.

To apply a fire, the commit still reads the data list of each bound channel, because a host removal takes a list index (`committed_candidates`).
This read belongs to the operation, not to the checks, and the host operation reads the same lists for its own match.

The test `space_store_handle_commit_checks_cost_changed_entries` shows that the record copies of a staging and of a commit do not grow from 1 to 32 stored records.
The measured cost of the checks is +0.8% to +3.0% of the commit latency at 64 records.
The measurement used a release build on one pinned core, and the medians of three alternating rounds, for a one-channel shape and a distinct-channels shape.

The test `space_store_handle_fire_checks_cost_changed_entries` checks the same bound for a consume fire.
Its staging copies and its commit serializations do not grow from 1 to 32 stored records.
Its commit clones grow by exactly one read of the bound list.
A mutant check that serializes the whole list fails this test.

**A COMM belongs to the row of its trigger event.** Host replay finds the COMM of a consume also through `consume_replay_index` (`replay_rspace.rs:782-820`).
`rig` fills that index from every COMM of the log, also from a COMM whose Consume event the log lacks (`replay_rspace.rs:403-414`).

Rigged replay gives a COMM only to the row of its trigger event ([CA2](#ca2-rigged-replay-order)).
When the log lacks the Consume event of a consume-side fire, the trigger of the COMM moves to its Produce event.
The stored produce then finds the COMM in its row, so the staging ends the record, and the commit cuts the job with no effect.
The test `space_store_handle_replay_requires_consume_trigger_event` shows this, and host replay still pairs the COMM.
An honest log always holds this event, because a consume-side fire logs its consume in the same operation (Table S3.1, step 2).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the row of the trigger event holds the COMM, and a mismatch cuts the job. Before, the substrate paired a consume-side fire only under `Consume(src)`. The commit failed at the fire with `ReplayDivergence`, after the observer calls of play.*

**A log that omits a COMM.** A proposer can omit the COMM of a space fire from its log.
The row of the fire is then a stored row, so the staging ends the record, and the commit cuts the job ([S5.2](#s52-commit)).
`check_replay_data` reports the cut ticket as `UnusedCommEvent` (`replay_rspace.rs:487-505`).

Casper accepts that error only when the replayed evaluation failed (`casper/src/rust/rholang/replay_runtime.rs:958-996`).
It also compares the failed flag and the cost of each deploy (`casper/src/rust/rholang/replay_runtime.rs:622-635`), and the post-state hash of the block (`casper/src/rust/util/rholang/interpreter_util.rs:664`).
Host replay stores the datum or parks the continuation of an omitted host COMM instead (`replay_rspace.rs:974-977`).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the cut ticket fails the replay of a successful deploy. Before, replay failed the deploy with `ReplayDivergence`. Validators accepted such a block when the failed flag and the cost matched, both before and after [decision 36](decision-register.md#decision-36).*

On the old base, this observation was risk R1 of decision 36, and the campaign did not pursue it.
Section 7.2 of the [finding](findings/space-replay-out-of-phlo.md#72-a-log-that-omits-a-comm) records it, with the related defect of host replay for a rejected COMM charge (pgmcp finding 9921).

**HEAD findings.** The reviews of P1 found three defects of the baseline host.
They are recorded in the pgmcp tracker for the RSpace and Casper owners, and the campaign does not fix them ([decision 12](decision-register.md#decision-12)).
Table S10 lists them with their pgmcp ids.

| pgmcp id | Finding | Severity | Relation to the substrate |
|---|---|---|---|
| 9823, `rrs-finding-head-join-order-checkpoint-panic` | A join whose channels runtime aliasing names in two orders stores one channel set under two hot-store keys. The checkpoint then panics, and the history mutex stays poisoned. | critical | The substrate admits only canonical groups ([S5.5](#s55-canonical-order-fr-1)), so a space key never takes two orders. |
| 9824, `rrs-finding-head-guarded-join-replay-divergence` | A join with a `where` guard can fire from stored data alone after a produce. Play then drops the produced datum, but replay stores it, so the roots differ. | critical | The substrate requires exactly one incoming candidate in a produce-side fire, so it refuses this fire shape. P4 agents that call `check_commit` must keep this rule. |
| 9828, `rrs-finding-head-repeated-channel-replay-panic` | For a join that names one channel twice, host replay can compute another COMM than play, and its membership assertion panics. | high | On `ca-canary`, `eval_receive` drops a join in which two channels resolve to the same name (`rholang/src/rust/interpreter/reduce.rs:1454-1459`). So no Rholang program reaches this shape. The substrate follows the recorded row of each fire, and it keeps the canonical repeated order. |

**Other limits.**

- One handle for each host. The nested guard and the parent tracker live in the handle. Two separate handles over one host would not share them, so the runtime must keep one handle for each host (P4).
- Path depth. Only a commit under a parent order adds a path segment ([S5.7](#s57-parent-tracking-fr-5)). On `ca-canary`, no production commit has a parent order, so a transaction adds no path segment.
  *Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): `ca-canary` has no native recorder and no limit of path segments. Before, the recorder named each row of a production commit with one segment, so a transaction did not reach the native limit.*
- Record count. `root_leaf_record_count` counts the records in the outer frame of the leaf, through `get_data_proj_binary`, with no change of the history modules (decision 19, D5).
- Divergence at staging. A park where the row holds a COMM, or a fire where the row is stored, ends the record at staging ([S5.1](#s51-staging)). The commit cuts the job, and `check_replay_data` reports its ticket. A fire whose COMM differs from its row fails at commit with `ReplayDivergence`.
  *Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the cursor step finds a divergence at staging. Before, a park against a recorded fire surfaced only at `check_replay_data`, and a fire without a free COMM failed at commit.*

## Native spaces

Phase P4 builds the first working Reified RSpace: the [space family](glossary.md#space-family) `hashmap:queue`.
A Rholang program creates such a space with its [factory](glossary.md#factory), and it then sends and receives on the [collections](glossary.md#collection) of the space.
Each space operation runs as one [space transaction](glossary.md#space-transaction) of the [substrate](#substrate).
So the events, the charges, the replay, and the merge of a space operation are those of host operations ([decision 19](decision-register.md#decision-19)).

The [specification](specification.md) states the required behavior of the queue, of the HashMap outer store, and of the default qualifier.
The [agent API](agent-api.md) states the calls, the replies, and the errors that a program sees.
This section explains how the code meets them, in twenty-one parts.
The first fourteen parts follow the life of one space operation:

1. [N1](#n1-module-map-and-hook-lines): the new modules and the hook lines in the three hot files of the reducer.
2. [N2](#n2-namespace-and-records): the ids under the namespace tag, and the envelopes of the records ([decision M-2](decision-register.md#m-2)).
3. [N3](#n3-counters): the counters, which make cross-branch races visible to the merger ([decision M-1](decision-register.md#m-1), [decision 31](decision-register.md#decision-31)).
4. [N4](#n4-genericspace-and-the-queue-discipline): the generic space and its head-only queue ([decision 11](decision-register.md#decision-11)).
5. [N5](#n5-routing-and-scope): the routing of each channel, and the use context of the reducer.
6. [N6](#n6-scheduling): how a space job runs in racing evaluation ([decision 90](decision-register.md#decision-90)).
7. [N7](#n7-factories-and-handles): the factory, the handle, `HANDLE_OP`, `getSpaceAgent`, and `assertEqual`.
8. [N8](#n8-errors): the errors and their codes.
9. [N9](#n9-limits): the limits of native spaces.
10. [N10](#n10-legacy-charges): the legacy charges, which [decision 90](decision-register.md#decision-90) retired.
11. [N11](#n11-wave-w2-of-p5-the-drivers-the-stores-and-the-hooks): the drivers, the stores and the hooks of P5 wave W2.
12. [N12](#n12-wave-w3-of-p5-joins-of-one-space): the join engine of P5 wave W3 ([decision 29](decision-register.md#decision-29)).
13. [N13](#n13-wave-w3-of-p5-the-pathmap-engine): the PathMap engine of P5 wave W3 ([decision 51](decision-register.md#decision-51)).
14. [N14](#n14-decision-47-spaces-in-native-execution): decision 47 of the old base, which `ca-canary` replaces with rigged replay ([decision 156](decision-register.md#decision-156)).
15. [N15](#n15-phase-p6-the-vectordb-family): the VectorDB family of P6.
16. [N16](#n16-phase-p6-the-chromadb-search-backend): the ChromaDB search backend of P6.
17. [N17](#n17-phase-p7-temp-and-seq-spaces-hashset-spaces-theories-and-rehydration): the qualifiers, the HashSet store, the theories and the rehydration of P7.
18. [N18](#n18-phase-p8-user-agent-backed-spaces): the user agent-backed spaces of P8.
19. [N19](#n19-phase-p9-consensus-integration): the consensus integration of P9.
20. [N20](#n20-persistence-and-recovery): the persistence and the recovery of space state.
21. [N21](#n21-the-seams-of-a-space-kind): the seams of a space kind ([decision 146](decision-register.md#decision-146)).

The pseudocode of this section uses the notation of [Table S5.0](#s5-algorithms), in the literate form of Knuth [[Knu84](#ref-knu84)].

### N1. Module map and hook lines

P4 adds new files only, plus a few hook lines in the three hot files of the interpreter.
Table N1.1 lists the new modules.
[Figure S1](#s1-purpose-and-the-rule-of-no-new-ispace-surface) draws the modules of every phase, with the substrate and the host under them.
The paths of the rows are relative to `rholang/src/rust/interpreter/`, except the last row.

*Table N1.1. The new modules of P4.*

| Module | Files | Role |
|---|---|---|
| `spaces` | `namespace.rs` | The ids under the tag `0xE0`, their decoder, the collection key, and the random purposes. |
| `spaces` | `record.rs` | The record envelopes, their strict decoders, and the seals of the stored records. |
| `spaces` | `counter.rs` | The bump of a collection counter, and the opening of a collection on the space counter. |
| `spaces` | `matching.rs` | The calls of the injected matcher. |
| `spaces` | `generic.rs` | `GenericSpace<S, D>`, the traits `OuterStore` and `Discipline`, and the plans of a produce and of a consume. |
| `spaces` | `outer/hashmap.rs`, `disciplines/queue.rs` | The HashMap outer store and the queue discipline. |
| `spaces` | `agent.rs`, `errors.rs` | The interface between the agents and their callers, and the space errors with their codes. |
| `spaces` | `types/`, `factory/` | The config map, the space id, the qualifier, the constructor, the schemas, and the registered families. |
| `reified` | `reducer_hooks.rs` | The hooks of the reducer: USE, NEWSPACE, sends, receives, `new`, and the dispatch of fires. |
| `reified` | `route.rs`, `scope.rs` | The routing classes and rules, the space references, and the use context. |
| `reified` | `runtime.rs`, `costs.rs`, `charges.rs` | The runtime of a reducer, which runs each space job inline, the fire-round cap, and the charges of the rows of a job. |
| `reified` | `execution.rs` | `produce_reply`, the R7 routing of the replies of the system processes. |
| `reified` | `factory.rs`, `handle.rs`, `system_processes.rs`, `system_channels.rs` | The factory, `HANDLE_OP`, `getSpaceAgent`, `assertEqual`, and their op channels. |
| `reified` | `errors.rs` | The codes of the errors of the reducer hooks. |
| `models` | `models/src/rust/space_factory_urn.rs` | The 32 families, their URNs and aliases, and the parser of a constructor. |

*Table N1.2. The P4 hook lines in the hot files.*

| Hook | Lines | Effect |
|---|---|---|
| Fields of `ReducerCore` | `reduce.rs:394-395` | The use context `space_ctx` and the runtime `reified`. |
| Evaluation scope | `reduce.rs:649-681` | `inj` calls `begin_root_evaluation`, so a root evaluation calls `begin_evaluation_scope`. `end_root_evaluation` sweeps the volatile channels after the drain (P7, VR-3 and VR-4). |
| H2 | `reduce.rs:1266` | A use block in `Par.use_blocks` goes to `eval_use_block`. |
| H3 | `reduce.rs:1379` | `eval_send` calls `reified_produce`. |
| Receive | `reduce.rs:1470` | `eval_receive` calls `reified_consume`. |
| `new` | `reduce.rs:1775` | `eval_new` draws every name and calls `reified_new`. In the context of a native space, the hook moves the plain binders into the space (`plan_allocation`, `new_in_spaces`). In the context of a user agent, it runs the translation T_new (P8 step 4). |
| H4 | `reduce.rs:1783` | `unbundle_receive` calls `reject_query_source` before its bundle check. |
| Detached runtime | `reduce.rs:8357-8358` | `DebruijnInterpreter::new` starts without a use context and with a detached runtime. |
| Hook module | `reduce.rs:8889-8890` | `reified/reducer_hooks.rs` is the child module `reified_hooks`. |
| Scheduler module | None | Retired by [decision 90](decision-register.md#decision-90): `reified/schedule.rs` and the scheduler are gone, and a space job runs inline in the task of its caller. |
| Space intents | None | Retired by [decision 90](decision-register.md#decision-90), with the scheduler. |
| Footprint and execution | None | Retired by [decision 90](decision-register.md#decision-90). Rigged replay orders the jobs of a space by the rigged log ([CA2](#ca2-rigged-replay-order)). |
| Imports | `rho_runtime.rs:27`, `45` | `SpaceTxnHost` and the module `reified`. |
| Reducer setup | `rho_runtime.rs:1668`, `1726` | The runtime parameter and the runtime field. |
| Rule R7 | `contract_call.rs:64` | `ContractCall` sends each reply of a system process through `produce_reply`. |
| Host runtime | `rho_runtime.rs:2002`, `1898`, `1947` | `create_runtime` builds the runtime of the host space with the Reified definitions, for play and for replay. |
| Host bounds | `rho_runtime.rs:1995`, `2076`, `2119`, `2145`, `2151` | The bound `SpaceTxnHost` on the space of `create_runtime`, `create_rho_runtime`, and `create_replay_rho_runtime`, and on the parameters `T` and `R` of `_create_runtimes`. |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the replay runtime runs spaces, and a rigged replay space implements `SpaceTxnHost` again. Before, a native replay runtime failed closed (`96e0edbd7:rholang/src/rust/interpreter/rho_runtime.rs:2342-2343`). Since decision 90, only the two parameters that take a play space had the bound.*

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): `inj` calls the hooks of the root evaluation, and `ContractCall` calls `produce_reply`. A space job runs in the task of its caller. Before, `inj` ran through `inj_with_observation`, and `rho_runtime.rs` wrapped the dispatch space for rule R7. A space job ran in the counted task of its caller.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): `eval_new` draws every name, and `reified_new` plans the allocation jobs of the plain binders. Before, `reified_allocate` drew the names, or it ran the allocation jobs with the cost authority of the process.*

Every hook returns a future that adds little depth to the evaluation future of the reducer.
`reified_produce` and `reified_consume` return boxed futures.
`eval_use_block` returns a boxed future, and `reified_new` boxes only its Reified paths, so an ordinary `new` keeps the layout of its future (`reified/reducer_hooks.rs:901-949`).
The evaluation future of the reducer is part of every runtime future that casper awaits.
When it is deeper, the layout of `CasperLaunchImpl::launch` exceeds the query depth limit of rustc, and the release build of `node` fails.
`cargo check` computes no such layout, so only a build finds this error.

Each hook calls code of the new modules with the arguments of the baseline call.
For a channel without Reified meaning, each hook makes the baseline call with identical arguments.
So ordinary execution does not change.
On the old base, the footprint policy `p4` pinned every other line of the hot files ([verification](verification.md#11-phase-p4-the-hashmapqueue-slice)).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): no footprint policy pins the hot files of `ca-canary`. Before, the policy `p4` pinned every other line of the hot files.*

One space operation takes this path:

1. The reducer evaluates a send or a receive and removes the bundle of its channel.
2. A hook routes the channel ([N5](#n5-routing-and-scope)). A default route makes the baseline call.
3. A space route builds a `SpaceOp` and runs it as one space job ([N6](#n6-scheduling)).
4. The job opens one transaction, bumps the counter, plans head-only, and commits once ([N3](#n3-counters), [N4](#n4-genericspace-and-the-queue-discipline)).
5. The reducer dispatches the fired continuations, and it runs a [re-issue](glossary.md#re-issue) as a new space job.

### N2. Namespace and records

Every Reified name is a `GPrivate` whose id starts with the [namespace tag](glossary.md#namespace-tag) `0xE0` ([decision 7](decision-register.md#decision-7)).
A program cannot write a `GPrivate` id, so only the Reified machinery makes these names.
Table N2.1 lists the ids that P4 constructs in `spaces/namespace.rs:229-284`.
Here ‖ is byte concatenation, `sid` is the 32-byte [space id](glossary.md#space-id), and `k` is the [collection key](glossary.md#collection-key).
[Figure 02](diagrams/02-namespace-bytes.svg) shows every id layout of the namespace.

*Table N2.1. The ids that the P4 code constructs.*

| Id | Bytes | Constructor | Meaning |
|---|---|---|---|
| `E0‖op` | 2 | `op_channel` | an [op channel](glossary.md#op-channel) |
| `E0‖C‖sid` | 34 | `config_channel` | the config channel $`C(\mathit{sid})`$ |
| `E0‖S‖sid` | 34 | `space_counter` | the [space counter](glossary.md#space-counter) $`S(\mathit{sid})`$ |
| `E0‖S‖sid‖k` | more than 34 | `collection_counter` | the [collection counter](glossary.md#collection-counter) $`S(\mathit{sid}, k)`$ |
| `E0‖D‖sid‖k` | more than 34 | `data_channel` | the data channel $`D(\mathit{sid}, k)`$, with the records and the waiters of the collection |
| `E0‖H‖sid` | 34 | `handle_channel` | the channel `this`, $`H(\mathit{sid})`$ |
| `E0‖N‖sid‖tail` | 66 or 42 | `name_id` | a [space name](glossary.md#space-name) |

The decoder `decode_reified_id` (`spaces/namespace.rs:340-370`) is total, and it accepts only the image of a constructor:

- An id without the tag, or with fewer than 2 bytes, is not a Reified id.
- An id of exactly 2 bytes is an op.
- In a longer id, byte 1 must be a KIND letter or its lowercase form, and 32 bytes of space id must follow. The KINDs M and T have no lowercase form.
- The length must fit the KIND. It is 34 bytes for C, H, A, and B, and 66 or 42 bytes for N. It is more than 34 bytes for D, and at least 34 bytes for S, I, X, M, and T.

The Rocq headline `decode_encode_reified_id` (`Namespace.v:638`) proves that the decoder inverts each constructor and accepts only their images.

**Collection keys.** A HashMap space keeps one collection for each collection key.
The key is the bincode of the sorted channel, which is the preimage of the store identity ([decision 32](decision-register.md#decision-32), item A5):

```rust
/// `bincode(ParSortMatcher::sort_match(channel).term)`, the preimage of the store identity of
/// the channel (A5). Serde writes `locally_free` as empty bytes, so channels that are equal as
/// `Par` values have one key.
pub fn canonical_inner_channel_bytes(channel: &Par) -> Result<Vec<u8>, SpaceError> {
    bincode::serialize(&ParSortMatcher::sort_match(channel).term).map_err(|_| {
        SpaceError::Substrate(SpaceTxnError::InvalidOperation(
            "a channel is not serializable",
        ))
    })
}
```

The Protocol Buffers bytes of a `Par` hold its field `locally_free`, so two channels that are equal as `Par` values could have two prost keys.
The bincode bytes have one key for both, and the headline `canon_respects_par_eq` (`Namespace.v:1043`) states this property.

**Random purposes.** The machinery derives each random state that it needs from the random state $`r`$ of a call or of an operation, by two splits:

```math
r_{\mathit{purpose}} = \mathrm{split}_{\mathit{purpose}}\bigl(\mathrm{split}_{\mathtt{0xE0}}(r)\bigr)
```

*Table N2.2. The random purposes of `RandomPurpose` (`spaces/namespace.rs:427-455`).*

| Purpose | Byte | Use |
|---|---|---|
| `SpaceId` | `0x01` | the space id of a factory call ([decision I-19](decision-register.md#i-19)) |
| `Gensym` | `0x02` | the tail of a name that `gensym` makes |
| `Xlate` | `0x03` | the translation of a user agent-backed space (P8) |
| `PathMarker` | `0x04` | a path marker (P5) |
| `Config` | `0x05` | the config datum |
| `Handle` | `0x06` | the handle continuation |
| `SpaceCounter` | `0x07` | the space counter: split 0 for its continuation, split 1 for its datum |
| `Counter` | `0x08` | a collection counter: split 0 for its continuation, split 1 for its datum |

The machinery never splits the random state of a user datum for its record. So a record keeps the random state that the program gave it.

**Record envelopes.** A native space stores ordinary host records on its storage channels ([decision M-2](decision-register.md#m-2)).
Each record carries a [record envelope](glossary.md#record-envelope) inside its payload, so the host structs, the serializers, and the identities do not change.
Table N2.3 gives the four kinds of record of `spaces/record.rs`.
Each envelope starts with a tag `GByteArray([0xE0, 0x52, kind, 1])`, version 1 of the envelope of its kind (item A20).

*Table N2.3. The records of a native space.*

| Record | Content | Encoder | Decoder |
|---|---|---|---|
| datum | `pars = [EList[tag_D, GInt(ord), Nil, Nil], payload…]` | `wrap_datum` | `unwrap_datum` |
| parked continuation | `body = Par{exprs: [EList[tag_K, GInt(ord), Nil, body]]}` | `wrap_continuation` | `unwrap_continuation` |
| counter | `pars = [EList[tag_S], GInt(n)]` | `counter_record` | `counter_value` |
| config | `pars = [EList[tag_C], config map]` | `config_record` | `config_map` |

The `Nil` slots are the slots of later phases: the priority and the embedding of a datum, and the query policy of a continuation.
The first par of every record is a list, so the merger never reads a Reified datum as a number cell (item A11).
A datum record keeps the random state and the seal of the user datum.
A parked continuation keeps its random state, its guard, and its seal outside the envelope.

Every decoder is strict: it accepts exactly the image of its encoder, with the version 1 and a non-negative order.
Any other record is a `MalformedRecord`, and the operation fails with `Inconsistent`.
The headlines of `RecordEnvelope.v` prove the round trips, the injectivity, the soundness of the decoders, and the disjointness of the kinds.

**The config record.** The [config record](glossary.md#config-record) holds the canonical map of [decision I-17](decision-register.md#i-17), which `SpaceConfig::to_par` builds (`spaces/types/config.rs:92-118`).
For a queue space with the default qualifier, the map is `{"spaceId": GByteArray(sid), "outer": "hashmap", "inner": "queue", "qualifier": "default", "params": {}, "theory": Nil}`.
The decoder `SpaceConfig::from_par` accepts only the exact image of `to_par`, and in P4 the theory must be `Nil`.
*Since P7 step 4, the theory slot holds `Nil` or one `GByteArray` with the canonical bytes of the theory identity ([decision 74](decision-register.md#decision-74), [specification 5](specification.md#5-theories)).*
Each read of a config record also requires that its `spaceId` is the space id of the space, otherwise the operation fails with `Inconsistent`.

**Seals.** Each stored record carries a seal, the field `seal` of `ListParWithRandom` and of `TaggedContinuation`.
`ca-canary` reads the seal of a stored record for its payer (`spaces/record.rs:17-20`).
The reducer takes the seal of an operation from `stored_seal`, and the seal of a continuation from `continuation_seal` (`reduce.rs:1812-1841`).
Table N2.4 gives the seal of each record.

*Table N2.4. The seals of the records.*

| Record | Seal |
|---|---|
| user datum (a send) | the seal of the datum, which `eval_send` takes from `stored_seal` |
| parked continuation (a receive) | the seal of the continuation, from `continuation_seal` |
| a record that the job of an operation stores itself, for example a counter record | the stored seal of the operation |
| config datum, space counter, and handle continuation | the stored seal of the factory call |

So the payer of a record follows its seal, as for a host record ([CA4](#ca4-cost-mapping)).
A re-offer and a re-fire carry the seal of their record, and no registry checks a repeated identity.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): each record carries the seal of `ca-canary`. Before, a record kept a cost authority and a cost stack. Each operation built one `Introduction` and registered its introduction authority before the observer saw it.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): no registry of authorities exists. Before, another authority for a repeated identity failed the commit at that operation, and the operations before it stayed applied.*

### N3. Counters

A merge must reject two branches that use one ordered collection, because their merged state could have an order that no serial run gives.
P4 uses the existing merge check #1 for this purpose and changes no merge code ([decision M-1](decision-register.md#m-1)).
Each operation on a queue consumes the counter record of its collection and produces it again with the next value, in its own transaction.
So two branches that use one collection consume one counter produce, and check #1 sees a race.

**The bump.** `bump` (`spaces/counter.rs:153-214`) stages the counter steps before the plan of the operation.
It returns the order of the operation, which is the value of the collection counter before the bump.

```text
BUMP(txn, S_space, S_coll, ctx):               ▷ spaces/counter.rs, bump
    records ← txn.data(S_coll)
    if records = []:
        ⟨Open the collection⟩
        return (ord = 0, staged = [Take, Put, Put])
    if records = [c]:
        ⟨Step the collection counter⟩
        return (ord = v, staged = [Take, Put])
    fail Inconsistent                              ▷ two counter records
```

⟨Open the collection⟩.
The collection has no counter yet, so this operation is its first.
The operation consumes the space counter and produces it again, and it opens the collection counter with the value 1.

```text
        require txn.data(S_space) = [s]                        ▷ Inconsistent
        m ← COUNTER-VALUE(s)                                   ▷ Inconsistent
        require m < i64::MAX                                   ▷ CounterOverflow
        TAKE(S_space, s, m, SpaceCounter)                      ▷ events Consume, COMM
        PUT(S_space, m + 1, SpaceCounter)                      ▷ event Produce
        PUT(S_coll, 1, Counter)                                ▷ event Produce
```

⟨Step the collection counter⟩.
The operation consumes the counter record with the value $`v`$ and produces the value $`v + 1`$.

```text
        v ← COUNTER-VALUE(c)                                   ▷ Inconsistent
        require v < i64::MAX                                   ▷ CounterOverflow
        TAKE(S_coll, c, v, Counter)                            ▷ events Consume, COMM
        PUT(S_coll, v + 1, Counter)                            ▷ event Produce
```

The two steps stage ordinary operations of the substrate.
`TAKE` fires a single-channel consume against the stored counter record, and `PUT` stores the next counter record.

```text
TAKE(S, record, v, purpose):                   ▷ spaces/counter.rs, take
    require record is not persistent                           ▷ Inconsistent
    m ← BIND(COUNTER-PATTERN, record)                          ▷ Inconsistent when no match
    K ← ParBody(GInt(v)) with the random state split_0(r_purpose)
    stage consume([S], [COUNTER-PATTERN], K, persist = false, peeks = ∅, Fire([record bound at index 0]))

PUT(S, v, purpose):                            ▷ spaces/counter.rs, put
    stage produce(S, counter_record(v) with the random state split_1(r_purpose), persist = false, Store)
```

The body `GInt(v)` makes the consume identity new for each value, also when a re-issued operation has the same random state.
A persistent counter record would make check #1 ignore the race, so the bump refuses it.
The pattern `COUNTER-PATTERN` has two free variables, one for each par of a counter record.
A counter at `i64::MAX` fails with `CounterOverflow`, so every order is a natural number.

**Why check #1 sees the race.** A COMM without peeks files its produces as consumed, and a COMM with peeks files them as peeked (`rspace++/src/rspace/merger/event_log_index.rs:199-203`).
The counter COMM of a bump has no peeks, also when the operation is a peek.
Check #1 (`rspace++/src/rspace/merger/merging_logic.rs:315-422`) reports a race between two branches $`A`$ and $`B`$ under this condition:

```math
\mathrm{race}(A, B) \iff \exists\, p \in \mathit{consumed}(A) \cap \mathit{consumed}(B) : \neg\, \mathit{persist}(p) \,\land\, \neg\bigl(\mathit{mergeable}_A(p) \land \mathit{mergeable}_B(p)\bigr)
```

Here $`\mathit{consumed}(L)`$ is the set of produces that the COMMs without peeks of the log $`L`$ consume.
A Reified channel is never mergeable, because the detection of mergeable channels matches only tuples with a registered tag (consensus checklist item 19).
Let two branches start from a pre-state in which the collection counter holds the produce $`p_v`$.
The first operation on the collection in each branch consumes $`p_v`$, so $`p_v`$ is in both consumed sets, and check #1 reports a race.
Table N3.1 lists the cases.

*Table N3.1. The shared consumed produce of two branches.*

| Branch A | Branch B | Shared consumed produce |
|---|---|---|
| any operation on queue `q` | any operation on queue `q` | the counter produce of `q` in the pre-state |
| the first operation on queue `q1` | the first operation on queue `q2` of the same space | the space counter produce in the pre-state (item A25) |
| operations on `q1` and on `q2` | operations on `q2` and on `q1` | both counter produces |
| operations on `q1` only | operations on `q2` only, both queues open | none: the branches merge |

**Two deploys of one block form one chain.** The second deploy consumes the counter produce that the first deploy created.
So `depends` (`rspace++/src/rspace/merger/merging_logic.rs:103-174`) relates them, and the block index puts them in one chain.
A rejection then removes both deploys together, so no deploy keeps a record that refers to an order of the other one.

**Why reads also bump** ([decision 31](decision-register.md#decision-31)).
Without a bump on a peek, two branches can make a [write skew](glossary.md#write-skew) [[BBG95](#ref-bbg95)].
Let the head records be `h1` on queue `q1` and `h2` on queue `q2`.
Branch A peeks `q1` and then dequeues `q2`. Branch B peeks `q2` and then dequeues `q1`.
The two consumed sets do not overlap, but no serial order of the branches gives both peeks.

A second example uses persistent receives: each branch fires the persistent head waiter of one queue and stores a datum on the other queue.
With a bump on every operation, both examples race on the counters.

The headline `merge_without_race_is_serializable` (`CounterConflict.v:1491`) proves that a merge without a race gives the state of some serial run of whole deploys [[Pap79](#ref-pap79)].
The headline `counter_free_peek_admits_write_skew` (`CounterConflict.v:2487`) computes the write skew of the counter-free peek.

**Cost.** Each operation on a queue pays three extra events: the Consume and the COMM of the take, and the Produce of the put.
The first operation on a collection pays four extra events, because it also produces the space counter.

Figure N3 shows the merge flow of the counter conflict.

![Merge flow of the counter conflict, as an activity diagram. The pre-state holds the counter record S(sid,k) = v of a queue. In branch A a deploy enqueues: its bump consumes the counter produce p_v in a COMM without peeks and produces p_{v+1}. In branch B a deploy dequeues or peeks: its bump also consumes p_v. The merger builds an event log index for each branch, in which a COMM without peeks files its produces under produces_consumed. Check #1 intersects the consumed produces of both branches, finds p_v, which is not persistent and not mergeable, and reports a race, so the merge rejects one branch. A second lane shows two deploys d1 and d2 of one block: d2 consumes the counter produce p_{v+1} that d1 created, so depends(d2, d1) holds and the block index puts both deploys into one chain, which is one unit of rejection. A third lane shows branches that use two different queues of one opened space: they consume different counter produces, check #1 finds nothing, and the merge applies both changes, which equals a serial run.](diagrams/08-counter-conflict-merge.svg)

*Figure N3. Source: [diagrams/08-counter-conflict-merge.puml](diagrams/08-counter-conflict-merge.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

A removal must bump the counter too.
The M-1 arbitration found this with two [crossed stacks](glossary.md#crossed-stacks), and Figure N3b shows the case.
`CounterConflict.tla` runs the same merge for stacks, and its Unsafe control `RemovalCounterFreeUnsafe.cfg` drops the bump of a pop.
The headline `crossed_stacks_without_removal_counters_fabricate` (`CounterConflict.v:2580`) computes the counterexample.

![The crossed stacks, as an activity diagram. The pre-state holds the stack a with the record 10 and the stack b with the record 20, each with its counter record. Branch A pushes 1 onto a and pops b, and branch B pushes 2 onto b and pops a. In lane 1, the code, every operation bumps its counter, so both branches consume the pre-state counter produces of a and b, check 1 finds the shared produces, and the merge rejects one branch. In lane 2 a pop does not bump the counter: the branches consume different produces, checks 1, 2 and 3 find nothing, and the merge keeps both pops, A popped 20 and B popped 10. But the serial order A then B makes B pop 1, and the order B then A makes A pop 2, so no serial order gives the merged outcome.](diagrams/23-crossed-stacks-merge.svg)

*Figure N3b. Source: [diagrams/23-crossed-stacks-merge.puml](diagrams/23-crossed-stacks-merge.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

### N4. GenericSpace and the queue discipline

`GenericSpace<S, D>` (`spaces/generic.rs:863-866`) is the native space agent of the family whose outer store is `S` and whose inner collection is `D`.
The runtime installs the family agent `FamilyAgent`, and `native_agent` returns it (`reified/system_processes.rs:100`).
The family agent reads the config of a space once and runs the `GenericSpace` of the family that the config names (`spaces/families.rs:492-494`, `818-827`).
Two traits separate the parts of a family:

- `OuterStore` (`spaces/generic.rs:334-479`) maps a channel to its collection key, its data channel, and its counter channel. It also mints a space name for `gensym`. Its P5 hooks check a routed key, stage the records of a creation, and allocate index names. The defaults of the hooks do no work.
- `Discipline` (`spaces/generic.rs:560-803`) chooses the head of each side of a collection. It also states whether the discipline uses a counter, which send and query params it takes, and how many entries a side can hold. It holds the plans of the operations, and the default plans are the head driver of this section.

`HashMapOuter` keys a collection by the collection key, and it mints a space name with a 32-byte tail from the purpose `Gensym` (`spaces/outer/hashmap.rs:19-21`).
It keeps the default hooks.
`QueueDiscipline` uses a counter, takes no send or query params, and keeps every default plan (`spaces/disciplines/queue.rs:30-64`).
The family agent runs only the wired families, and a config that names another family fails with `FamilyUnavailable` (`spaces/generic.rs:3616-3621`).
[Decision 29](decision-register.md#decision-29) removes the P4 gate that ran only counter disciplines without joins, because joins into ordered collections arrive in P5c.
Until then, a collection that is part of a join fails with `Inconsistent`.

**A collection operation.** `begin_collection` (`spaces/generic.rs:3008-3026`) opens the transaction and reads the config once.
`run_with` (`spaces/generic.rs:3812-3879`) then stages the operation in that transaction.
The job commits the transaction exactly once (`spaces/agent.rs:648-673`).

```text
COLLECTION-OP(op):                             ▷ FamilyAgent, begin_collection, run_with, run_op
    ch ← CollectionChannels(op.space, op.key)          ▷ C(sid), S(sid), S(sid, k), D(sid, k)
    txn ← begin([C(sid), S(sid), S(sid, k), D(sid, k)])  ▷ every channel that the operation can touch
    ⟨Check the collection⟩
    ⟨Check the key, the params and the query⟩          ▷ before the bump: a failure leaves the counter
    bump ← BUMP(txn, S(sid), S(sid, k), ctx)            ▷ N3, only when D uses a counter
    ord ← OPERATION-ORD(op.reissued_ord, bump.ord)      ▷ decision 43, and 0 without a counter
    reissue ← D.offer(op, ord) for a produce, D.receive(op, ord) for a consume   ▷ defaults: OFFER, RECEIVE
    receipt ← txn.commit()                              ▷ exactly once, prefix-atomic
    return OUTCOME(receipt, reissue)
```

⟨Check the collection⟩.
The operation needs the config record of its space, and the collection must not be part of a join.
A missing config record fails with `DanglingName` when the channel is a space name, and with `DanglingHandle` otherwise.

```text
    config ← the only config record on C(sid)          ▷ DanglingName or DanglingHandle, Inconsistent
    require config names this space                    ▷ Inconsistent
    require config names the family S:D                 ▷ FamilyUnavailable
    require txn.joins(D(sid, k)) ∈ {[], [[D(sid, k)]]}  ▷ Inconsistent
```

⟨Check the key, the params and the query⟩.
The checks stage nothing, so a failed operation commits nothing and leaves the counter unchanged.
An operation without params and without a query does no work here.

```text
    S.check_key(config, op.channel, op.key)              ▷ NotAnIndexName for Array and Vector (P5d)
    require each send param key ∈ D.SEND_PARAMS          ▷ UnknownParam, with the closest key
    require no query, or D.QUERY_PARAMS ≠ []              ▷ QuerySpecUnsupported
    require each query param key ∈ D.QUERY_PARAMS        ▷ UnknownParam, with the closest key
    D.check_values(config, params, query)                ▷ InvalidParam
```

The lock keys hold the space counter too, because the first operation on a collection consumes it. The agent knows that only after a read (readiness review S2).
A produce and a consume stage at least a store, a park or a fire, so no commit is empty.

**The head of a side.** The head of a side of a queue is the entry with the least order. The bincode bytes decide between two entries with one order:

```math
\mathrm{head}(E) = \mathop{\mathrm{arg\,min}}_{e \in E} \bigl(\mathit{ord}(e),\ \mathrm{bincode}(e)\bigr)
```

The minimum is lexicographic, and it depends only on the set $`E`$, not on the list order of the hot store.
The hot store inserts at the front, and a restart can load a list in another order, so the list order cannot decide.
`QueueDiscipline` implements the rule (`spaces/disciplines/queue.rs:38-63`):

```rust
    /// The entry with the least `(ord, bincode bytes)`, on both sides.
    fn head<T: Serialize>(
        &self,
        _side: Side,
        entries: &[Ordered<'_, T>],
    ) -> Result<Option<usize>, SpaceError> {
        let mut head: Option<Best<'_, '_, T>> = None;
        for (index, entry) in entries.iter().enumerate() {
            head = Some(match head {
                None => Best {
                    index,
                    entry,
                    bytes: None,
                },
                Some(best) => best.challenge(index, entry)?,
            });
        }
        Ok(head.map(|best| best.index))
    }

    /// An incoming element joins the tail, so it is the head only of an empty side.
    fn reaches_head(&self, _side: Side, queued: usize) -> bool { queued == 0 }

    /// The least order interacts first, on both sides.
    fn precedes(&self, _side: Side, ord: i64, head: i64) -> Result<bool, SpaceError> {
        Ok(ord < head)
    }
```

**The order of an operation.** A fresh operation takes the value of its bump as its order.
A re-issued persistent operation keeps the order of its first round ([decision 43](decision-register.md#decision-43)).
`operation_ord` checks that a kept order lies below the bump value, because a bump value is never taken twice.
`at_head` then decides whether the element of the operation reaches the head of its side.

```text
OPERATION-ORD(kept, bumped):                   ▷ operation_ord
    if kept = none: return bumped
    require 0 ≤ kept < bumped                           ▷ Inconsistent
    return kept

AT-HEAD(side, kept, ord):                      ▷ Cx::at_head
    if kept = none: return the side holds no entry       ▷ a fresh element joins the tail
    h ← the order of the head of the side, or return true   ▷ head_ord: decodes, no copy
    require h ≠ ord                                     ▷ an element in flight is stored nowhere
    return PRECEDES(side, ord, h)                       ▷ a queue: ord < h
```

A fresh element joins the tail, so it reaches the head only of an empty side.
A re-issued persistent element re-enters at its place.
It meets the other side only when it precedes the head of its own side.
Otherwise it is stored or parked behind the head, and it fires nothing.

**The produce plan.** `offer_head` (`spaces/generic.rs:2610-2686`) is the plan of a send, as the default of `Discipline::offer`.
It is the OFFER of the substrate design ([S5.8](#s58-peek-re-offer-fr-10)), with the fire-round rule of A10 and of [I-21](decision-register.md#i-21).

```text
OFFER(op, ord):                                ▷ offer_head
    rec ← WRAP-DATUM(ord, op.data)
    if not AT-HEAD(Data, op.reissued_ord, ord): STORE(rec) and return no re-issue   ▷ its place
    src ← Produce::create(D, rec, op.persistent)
    rounds ← 0
    loop:
        W ← the head waiter, or STORE(rec) and return no re-issue
        require W has exactly one bind                          ▷ Inconsistent: a join group runs on the join engine (N12)
        m ← MATCH(W.pattern, op.data, W.continuation), or STORE(rec) and return no re-issue
        stage produce(D, rec, op.persistent, Fire([D], W, [INCOMING(D, src, rec, op.persistent, m)]))
        spent ← ¬op.persistent ∧ W.peeks = ∅
        stays ← W.persist
        case AFTER-FIRE(rounds, spent, stays) of
            Done:            return no re-issue
            Continue:        ▷ W left and the datum survives: the next round re-offers it
            Reissue(cause):  return Reissue(op with reissued_ord ← (ord if op.persistent), cause)
```

`MATCH` makes the spatial match of the pattern against the payload without its envelope, and then it checks the guard of the waiter (`spaces/matching.rs:73-84`).
A head waiter that does not match blocks every waiter behind it, and the datum is stored.
A peek waiter leaves the datum alive, so the next round re-offers the datum with the same produce identity ([decision 30](decision-register.md#decision-30)).
A persistent send `!!` fires the waiters one after another and stores the datum when no waiter matches.

**The consume plan.** `receive_head` (`spaces/generic.rs:2697-2786`) is the plan of a receive, as the default of `Discipline::receive`, and it mirrors OFFER.

```text
RECEIVE(op, ord):                              ▷ receive_head
    K ← WRAP-CONTINUATION(ord, op.body, op.guard, the seal of op)
    peeks ← {0} for a peek, ∅ otherwise
    if not AT-HEAD(Waiters, op.reissued_ord, ord): PARK(K, peeks) and return no re-issue
    rounds ← 0
    loop:
        (i, h) ← the head record and its view index, or PARK(K, peeks) and return no re-issue
        m ← MATCH(op.pattern, UNWRAP-DATUM(h).payload, K), or PARK(K, peeks) and return no re-issue
        stage consume([D], [op.pattern], K, op.persistent, peeks, Fire([BIND(D, h, m, i)]))
        if op.peek ∧ ¬h.persist: RE-STORE(h)      ▷ the COMM removed h (decision 45)
        spent ← ¬op.persistent
        stays ← h.persist ∨ op.peek
        case AFTER-FIRE(rounds, spent, stays) of
            Done:            return no re-issue
            Continue:        ▷ the head record left: a persistent receive meets the next head
            Reissue(cause):  return Reissue(op with reissued_ord ← (ord if op.persistent), cause)
```

A peek `<<-` keeps the head record by a [re-store](glossary.md#re-store) ([decision 45](decision-register.md#decision-45), Rule E).
Its COMM removes a non-persistent head record, as the host COMM does.
`RE-STORE` then stages a produce of the same record bytes with the outcome Store, right after the fire (`Cx::restore`).
So the record keeps its identity, its envelope and its order, and it stays the head.
The re-store keeps the seal of the record, and it bumps no counter.
Its row charges as `produce_peeks` restores a datum, under `membrane::settling` (`spaces/generic.rs:1856-1864`, `reified/charges.rs:80-85`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the re-store charges as the host restore of a peeked datum. Before, it registered the cost authority of the record (`Introduction::for_record`).*
A peek of a persistent record removes nothing, so it stages no re-store.

A persistent receive `<=` drains the head records one after another and parks when no head record matches.
This drain is the persistent drain of the queue.

**The fire rounds.** `FireRounds::after_fire` (`reified/costs.rs:60-71`) decides the next step after each fire:

```rust
    /// Records one fire and returns the next step (A10, readiness review S5).
    ///
    /// * `incoming_spent`: the fire used up the datum or the continuation of the operation. For
    ///   a produce, the datum is not persistent and the fired waiter does not peek. For a
    ///   consume, the continuation is not persistent.
    /// * `partner_stays`: the fired partner stays in the store. For a produce, the fired waiter
    ///   is persistent. For a consume, the fired record is persistent or the consume peeks.
    pub fn after_fire(&mut self, incoming_spent: bool, partner_stays: bool) -> FireStep {
        let Some(fired) = self.fired.checked_add(1) else {
            return FireStep::Reissue(ReissueCause::RoundCap);
        };
        self.fired = fired;
        match (incoming_spent, partner_stays) {
            (true, _) => FireStep::Done,
            (false, true) => FireStep::Reissue(ReissueCause::DivergentPair),
            (false, false) if fired >= FIRE_ROUND_CAP => FireStep::Reissue(ReissueCause::RoundCap),
            (false, false) => FireStep::Continue,
        }
    }
```

*Table N4.1. The step after a fire.*

| Incoming spent | Partner stays | Step | Example of a produce | Example of a consume |
|---|---|---|---|---|
| yes | any | `Done` | a send `!` fires a receive `<-` or `<=` | a receive `<-` or `<<-` fires with a record |
| no | yes | `Reissue(DivergentPair)` | a send `!!` fires a receive `<=` | a receive `<=` fires with a record of `!!` |
| no | no, fewer than 64 fires | `Continue` | a send `!` fires a peek `<<-`, or a send `!!` fires a receive `<-` | a receive `<=` fires with a record of `!` |
| no | no, 64 fires | `Reissue(RoundCap)` | the 64th round of a chain | the 64th round of a chain |

A divergent pair is a persistent send and a persistent receive that meet: neither side ever leaves.
The host reducer repeats such a pair forever with its re-produce. So the agent re-issues after one round, and each round is a new space job (item A10).
The pair then stops only when the phlo of the deploy runs out, as on the baseline host.

A re-issued persistent element keeps its record, so every round repeats its identity ([decision 43](decision-register.md#decision-43)).
Each own row of the element after its first fire charges as a host re-issue of a persistent record, under `membrane::settling` (`reified/charges.rs:74-79`).
A divergent pair repeats one COMM identity too, and the counter bump of each round charges as a host operation.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a re-issued row charges as the host re-issue. Before, the introduction of the element was charged once in each deploy, so each later round of a divergent pair paid only its counter bump.*

A chain without a divergent pair makes at most one more fire than the collection holds entries. The cap of [I-21](decision-register.md#i-21) also bounds one transaction at 64 fires.
So one operation makes at most $`2(\mathtt{FIRE\_ROUND\_CAP} + 1) = 130`$ matcher calls: two in each round, and one for the counter.

**The invariant.** Let $`R`$ be the records and $`W`$ the waiters of a collection at the end of a completed deploy.

```math
\mathrm{INV}(R, W) \iff R = \emptyset \;\lor\; W = \emptyset \;\lor\; \neg\, \mathrm{match}\bigl(\mathrm{head}(W),\ \mathrm{head}(R)\bigr)
```

A fresh OFFER meets a waiter only when $`R = \emptyset`$, and it stores the datum only when no head waiter matches.
A fresh RECEIVE meets a record only when $`W = \emptyset`$, and it parks only when no head record matches.
A re-issue stages neither the datum nor the continuation of the operation, so the element is in flight until it re-enters.
So a fresh operation keeps INV, which the headlines `queue_produce_preserves_inv` (`HeadOnlyDisciplines.v:932`) and `queue_consume_preserves_inv` (`HeadOnlyDisciplines.v:952`) prove.

Between two rounds, other operations can store younger entries on the side of an element in flight.
Then the two heads can match while the element is in flight.
Let $`F`$ be the persistent elements in flight, each with its kept order and its side $`X_f`$.
Every committed transaction keeps the shadow form of INV:

```math
\mathrm{SHADOW}(R, W, F) \iff \mathrm{INV}(R, W) \;\lor\; \exists f \in F.\ \mathit{ord}(f) < \mathit{ord}\bigl(\mathrm{head}(X_f)\bigr)
```

When $`f`$ re-enters, the space stores or parks it at the head of its side without a match.
Otherwise $`f`$ is in flight again, and it still precedes that head.
A completed deploy has no element in flight, so INV holds at the end of each deploy.

A datum that is not persistent keeps no order.
With a kept order, it could re-enter ahead of two matching heads, fire an older partner, and be spent.
Then the matching heads would stay with nothing in flight.

The headlines `queue_fifo` (`HeadOnlyDisciplines.v:1139`) and `queue_head_blocks` (`HeadOnlyDisciplines.v:1222`) prove the order of delivery and the blocking of a head.

**Outcome and dispatch.** `outcome` (`spaces/generic.rs:2886-2978`) turns the receipts into a `SpaceOutcome`.
It checks that each receipt has the kind of its staged operation, and it drops the counter fires.
It also drops a retirement and a lift, which P5 stages and never dispatches.
Each other fire gives its continuation without the envelope and the results of the substrate, in staging order.
A fire over `[D]` that binds one result keeps only the first result of its receipt (P5a, F3).

A replay of the same operation reads the same staged view, so it stages the same operations.
There, `verify` pairs each fire that play committed ([S5.3](#s53-verify-fr-3)).
A fire that play did not commit stays unpaired, and the replay commit stops at it with the error of play ([decision 36](decision-register.md#decision-36)).

*Table N4.2. The staged operations and their events. The bump is the operations 0 and 1.*

| Case | Staged operations after the bump | Events after the bump |
|---|---|---|
| a send stores | 2: Store the record | Produce |
| a send fires the head waiter | 2: Fire | Produce, COMM |
| a send fires a peek waiter, and the datum survives | 2: Fire, 3: Fire or Store (the re-offer) | Produce, COMM with peeks, then Produce with a COMM or alone |
| a send `!!` fires two waiters `<-` | 2: Fire, 3: Fire, 4: Store | Produce, COMM, Produce, COMM, Produce |
| a send `!!` fires a waiter `<=` | 2: Fire, then a re-issue | Produce, COMM, then a new space job |
| a receive fires with the head record | 2: Fire | Consume, COMM |
| a peek fires with the head record | 2: Fire, 3: Store (the re-store) | Consume, COMM with peeks, Produce |
| a peek fires with a persistent head record | 2: Fire, the record stays | Consume, COMM with peeks |
| a receive parks | 2: Park | Consume |
| a receive `<=` drains two records | 2: Fire, 3: Fire, 4: Park | Consume, COMM, Consume, COMM, Consume |

The first operation on a collection stages three counter operations instead of two. They are the take and the put of the space counter, and the put of the collection counter.
Figure N4 shows the states of one queue collection. A note of the figure gives the differences of the stack, the cell and the priority queue.

![State machine of one collection with head-only matching, drawn for the queue. The collection starts unopened; its first operation consumes the space counter S(sid), produces it again, opens S(sid,k) = 1 and takes the order 0. Every later operation bumps S(sid,k) from v to v + 1 and takes the order v, except that a re-issued persistent operation keeps the order of its first round and re-enters at its place. The open collection has four states: Empty, Records queued, Waiters queued, and Blocked, in which both sides hold entries but the head waiter does not match the head record. A send in a state with records joins the tail. A send without records meets the head waiter: on no match it is stored; on a match it fires; a peek waiter or a persistent send leaves the datum alive and the next round re-offers it to the next head waiter; a persistent send that fires a persistent receive re-issues as a new space job. A receive in a state with waiters joins the tail. A receive without waiters meets the head record: on no match it parks; on a match it fires; a peek removes a non-persistent head record in its COMM and stores the same record again in the same transaction (decision 45); a persistent receive drains the next head; a persistent receive that meets a persistent record re-issues. After 64 fires in one transaction the rest re-issues. A re-entry ahead of a head can fire in the Blocked state. The invariant INV holds at the end of every deploy: no pending match between the two heads. A second note gives the joins of P5 wave W3: a collection that a join waiter holds runs on the join engine, the join waiter fires only as the head waiter of each of its queue collections, m binds on one collection see its first m records, and the cascade fires a matching pair of heads that a fire exposes, in the same transaction. A third note gives the other head-only collections of P5 wave W2: the head of each side of a stack is its greatest (ord, bincode), and the stack settles before and after each plan and in a settle job, so records and waiters leave in LIFO order; a cell holds one record and one waiter, and a store or a park on a full side fails with CellOccupied; a priority queue keeps its records in levels and its waiters in lanes, each one FIFO and head-only, the unrestricted lane sees the heads of all levels in ascending level order, a send offers its datum to the older of two lane heads first, and the settle fires the oldest fireable lane head first.](diagrams/05-head-only-queue.svg)

*Figure N4. Source: [diagrams/05-head-only-queue.puml](diagrams/05-head-only-queue.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

### N5. Routing and scope

The reducer evaluates a channel, removes its bundle, and then routes it.
`classify_channel` (`reified/route.rs:125-159`) gives the channel one [routing class](glossary.md#routing-class), and `route` maps the class to a space:

```rust
/// Routes a channel (P4 design C.1).
///
/// | Rule | Class                                   | Route                                  |
/// |------|-----------------------------------------|----------------------------------------|
/// | R1   | `System`, `DefaultObject`, `Unforgeable` | `Default`                             |
/// | R2   | `Storage`                               | `Default`                              |
/// | R3   | `SpaceName`                             | its space and `key(c)`, for every context |
/// | R4   | `AgentTagged`                           | `Agent`                                |
/// | R5   | `Forged`                                | the context space and `key(c)`, or `Default` without a context |
///
/// The key is computed only for a space route, so a default route allocates nothing.
pub fn route(ctx: &SpaceCtx, channel: &Par) -> Result<Route, SpaceError> {
    match (classify_channel(channel), ctx) {
        (
            ChannelClass::System
            | ChannelClass::DefaultObject
            | ChannelClass::Unforgeable
            | ChannelClass::Storage,
            _,
        ) => Ok(Route::Default),
        (ChannelClass::SpaceName(space), _) => Ok(Route::Space {
            space,
            key: CollectionKey::of_channel(channel)?,
        }),
        (ChannelClass::AgentTagged, _) => Ok(Route::Agent),
        (ChannelClass::Forged, Some(target)) => Ok(Route::Space {
            space: target.native,
            key: CollectionKey::of_channel(channel)?,
        }),
        (ChannelClass::Forged, None) => Ok(Route::Default),
    }
}
```

Two more rules complete the routing:

- **R6.** A space operation builds its produce and consume identities on the data channel $`D(\mathit{sid}, k)`$. So the identities equal what reaches storage.
- **R7.** `produce_reply` (`reified/execution.rs:34-60`) routes the replies of the system processes, which bypass the reducer. `ContractCall` calls it in place of `produce` (`contract_call.rs:63-64`). It applies R1 to R4 with no use context, because a system process has no lexical context. A reply to a space name runs on its space, and its fires dispatch through the reducer.
- **R7A.** Since P8 step 2, the R7 routing also recognizes exactly one bundle with both flags around an agent-tagged tuple (`r7_route`, `reified/execution.rs:89-104`). The translation of `new` binds an agent-minted name to that bundle. So the reply of a system process to the name becomes the call on its agent. Every other bundle stays in the default space, as in the baseline. Headline `r7_agent_reply_bundle_exact` (`SpaceRefs.v:1010`) states the rule.

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): `ContractCall` calls `produce_reply`. Before, the backend `RoutingExecution` wrapped the dispatch space (`96e0edbd7:rholang/src/rust/interpreter/reified/execution.rs:168-186`).*

A channel of an ordinary program routes to the default space, and the hooks then make the baseline call with identical arguments.
The headline `ordinary_channels_route_default` (`SpaceRefs.v:1096`) and the regression suites of the [verification dossier](verification.md#8-regression-checks-for-ordinary-execution) check this property.
Mergeable-channel detection runs on the final routed channel, and it never classifies a Reified channel as mergeable (consensus checklist item 19).

Figure N5 shows the decision.

![Routing decision as an activity. The reducer removes the bundle of the channel and classifies it. A sole GPrivate with an id of 1 or 2 bytes is System. A decoded id of KIND C, H, X or B is DefaultObject. A decoded id of KIND D, I, A or S is Storage. A decoded id of KIND N is SpaceName with its native space. Any other sole unforgeable is Unforgeable. A tuple whose head is AGENT_TAG is AgentTagged. Every other channel is Forged. Rule R1 sends System, DefaultObject and Unforgeable to the default space, R2 sends Storage to the default space, R3 sends a space name to the collection key(c) of its own space in every context, R4 sends an agent-tagged name to the user agent: since P8 step 2 a send there becomes the call on the agent. Since P8 step 3 a receive whose binds all route to the agent, with no query, becomes T_recv: one persistent matcher receive for each bind, the body receive, and last the call A'!(sink, "consume", pairs, arrow, bundle+{b}) on the agent. A mix of targets fails with CrossSpaceJoin, and a query fails with QuerySpecUnsupportedOnAgentSpace. R5 sends a forged channel to the collection key(c) of the use context, or to the default space without one. The default route makes the baseline call with identical arguments, and a space route builds the identity on D(sid, k) (R6) and runs one space job. The R7 backend routes the replies of system processes with the same rules and no use context, and the bundle with both flags of an agent-minted name reaches its agent (R7A).](diagrams/12-routing-decision.svg)

*Figure N5. Source: [diagrams/12-routing-decision.puml](diagrams/12-routing-decision.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

**Space references.** `classify_space_ref` (`reified/scope.rs:134-173`) gives the value of `use s`, of `new x : s`, and of `getSpaceAgent!?(s)` one meaning, by the five rules of the [space reference](glossary.md#space-reference).
A native space needs a bare handle id or a writable bundle of one ([decision 34](decision-register.md#decision-34), item A22).
The reference of a user agent takes the write rule of `eval_send` ([decision 77](decision-register.md#decision-77), item AG-4).
From P8 step 4, a `use` block on a user agent enters the context of the agent.
An annotation of an agent makes an agent binder of a `new`.

**The use context.** `use s { P }` evaluates `P` with the [use context](glossary.md#use-context) of the space `s`: a native space, or a user agent from P8 step 4.

```text
EVAL-USE(space, body, env, rand):              ▷ reducer_hooks.rs, eval_use and space_ref
    s ← SUBSTITUTE(EVAL(space, env))
    case CLASSIFY-SPACE-REF(s) of
        Native(n): require LIVE(n)                               ▷ DG-1
                   child ← a copy of the reducer with space_ctx = (s, Native(n))
        Agent(_):  require CALL-CHANNEL(s)                       ▷ the write rule of AG-4: HandleNotWritable
                   child ← a copy of the reducer with space_ctx = (s, Agent)    ▷ no liveness check
        error e:   fail e                                        ▷ EmptySpaceRef, HandleNotWritable, NotASpaceRef
    child evaluates body with env and rand                       ▷ rand is not split
```

The field `space_ctx` is immutable, and each parallel branch evaluates on a clone of the reducer, which copies the field (`reduce.rs:593-601`).
A body that the reducer stores for later evaluation under a use context gets a use block of the context around it (`wrap_body` in `reified/scope.rs`).
So a parked receive body runs in its context when it fires, as a lexical closure does.

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): a parallel branch gets the field through the clone of the reducer. Before, `with_metering_child` copied it into each parallel branch.*

The use block is one term, so the reducer evaluates it with the random state of the body. So the wrapper changes no random state.
A data value that a program sends inside a `use` block gets no wrapper (item A24). A forged reply channel of a system process loses its use context (R7).

**NEWSPACE and new names in a context.** `new x : s in { P }` puts the name `x` into the space `s`.

```text
EVAL-NEWSPACE(annotations, new, env, rand):    ▷ reducer_hooks.rs, eval_new_space
    charge new_bindings_cost(new.bind_count)
    for each plain binder i:
        target_i ← SPACE-REF(annotation_i, env) when annotation_i ≠ [], else the use context or none
    if some target_i is a user agent: return T-NEW(new, env, rand, targets)    ▷ P8 step 4
    env′ ← allocate_new_bindings(new, env, rand)              ▷ the random draws of the baseline
    for each plain binder i with a native space space_i:
        the name GPrivate(r_i) at level env.level + i becomes GPrivate(0xE0 ‖ N ‖ sid_i ‖ r_i)
    evaluate new.p with env′ and the rest of rand
```

The annotations evaluate in the environment outside the `new`, as the [syntax contract](syntax-contract.md#scopes-and-binding-order) states.
Inside a use context, a plain `new` without annotations also stamps every plain binder with the space of the context (`reified/reducer_hooks.rs:913-938`).
Inside the context of a user agent, every plain binder is an agent binder, and `reified_new` runs T-NEW (`reified/reducer_hooks.rs:939-947`).
The stamp keeps the 32 random bytes of the baseline name as the tail, so the random draws do not change ([decision I-3](decision-register.md#i-3)).

**The send hook.** `reified_produce` (`reified/reducer_hooks.rs:555-571`) is hook H3, with the same signature as the baseline `produce`.

```text
REIFIED-PRODUCE(chan, data, persistent):       ▷ reducer_hooks.rs, reified_produce and route_send
    ctx ← space_ctx;  scanned ← false
    loop:
        params ← the field Send.params             ▷ checked by check_send_params (evaluated_send_params): Malformed
        route ← ROUTE(ctx, chan)
        if route = Default: CHECK-PERSISTENT-SEND(chan, persistent)   ▷ item A21
        CHECK-ROUTE-LIVE(chan, route)              ▷ DG-1
        if the book holds a seq space and not scanned: SEQ-SCAN(chan, data)  ▷ SQ-2, decision 83
        case route of
            Default:
                if chan is a factory op:   reject positional params, data ← PACK(data)
                else if chan is a handle:  reject positional params
                else if params ≠ none:     fail ParamsUnsupported
                return produce(chan, data, persistent)       ▷ the baseline call
            Space(n, k):
                require params = none                  ▷ PositionalParamsUnsupported, UnknownParam
                return SPACE-OP(Produce(n, k, chan, data, persistent))   ▷ data carries its seal
            Agent(A, raw):                             ▷ P8 step 2, TS-1 to TS-3
                if a seq space is live: SEQ-SCAN(chan, [raw])            ▷ item A5
                if persistent: fail PersistentSendOnAgentSpace
                if params ≠ none: fail ParamsUnsupportedOnAgentSpace
                chan ← CALL-CHANNEL(A)                 ▷ the bundle rule of eval_send: HandleNotWritable
                data ← ([sink, "produce", raw, [d₁, …, d_k]], Xlate(R).split_byte(1), the seal of data)
                persistent ← false;  ctx ← none;  scanned ← true    ▷ the call is an ordinary send (AG-4)
```

A send on a space that a user agent implements becomes the method call `A′!(sink, "produce", raw, [d₁, …, d_k])` of the Agents FIPS ([decision 77](decision-register.md#decision-77), item TS-1).
`A′` is the call channel of the agent reference, `sink` is the write-only bundle of `SINK_OP`, and the list holds the data in order.
The call datum keeps the seal of the send datum (`reified/user_agent.rs:486-487`).
Its random state is $`\mathrm{Xlate}(R).\mathrm{split\_byte}(1)`$, where $`R`$ is the random state of the send datum.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a send carries the seal of its datum. Before, the hook took the cost authority α of the send, and the call datum kept that authority.*

The loop routes the call as an ordinary send with no use context.
R1 sends it to the default space, and R4 sends it to an inner agent.
The tag of an inner agent is a strict subterm of the tag of its outer agent, so the loop ends.
A call round skips the Seq scan.
Its data hold only the sink, the method name, `raw` and the data that the first round scanned.

`PACK` turns the arguments of a factory call into `[ret, [ctor…]]`, so every factory has the fixed arity 2 ([decision I-18](decision-register.md#i-18)).
A handle call keeps its params as the last element of its message (`append_params`), and `HANDLE_OP` reads them.
The queue discipline takes no send params, so a named param on a queue fails with `UnknownParam` and no suggestion.

**The receive hook.** `reified_consume` (`reified/reducer_hooks.rs:735-810`) takes the parameters of the baseline `consume`.

```text
REIFIED-CONSUME(binds, body, persistent, peek, guard):
    if no use context and no bind channel is a space name or agent-tagged:
        consume(binds, body, …)                        ▷ the fast path: the baseline call
    seal ← continuation_seal(body);  stored ← stored_seal()   ▷ before the wrap, as consume_inner seals
    body ← WRAP-BODY(space_ctx, body)
    routes ← [ROUTE(space_ctx, c) for each bind (pattern, c)]
    if every route is Default: consume(binds, body, …)  ▷ the identity holds the wrapped body
    if there is exactly one bind:
        Space(n, k)   → SPACE-OP(Consume(n, k, c, pattern, body, persistent, peek, guard, seal, stored))
        Agent(A, raw) → T-RECV(A, [(pattern, raw)], body, persistent, peek, guard)
    if every route is Space(n, ·) of one space n:
        SPACE-OP(Join(n, the binds in bind order with their queries, body, persistent, peek, guard, seal, stored))
    if every route is Agent(A, ·) of one agent A:      ▷ TR-1: equal sorted references (AG-3)
        T-RECV(A, the binds (pattern_i, raw_i) in bind order, body, persistent, peek, guard)
    fail CrossSpaceJoin
```

A query on a route of a user agent fails with `QuerySpecUnsupportedOnAgentSpace` (item TR-2), before any translation.
A join whose binds all route to one native space runs on the join engine since P5 wave W3 ([decision 29](decision-register.md#decision-29), [N12](#n12-wave-w3-of-p5-joins-of-one-space)).
Until then it failed with `OrderedJoinUnsupported`.
Since P8 step 3, a join whose binds all route to one user agent is translated, and every other mixed join fails with `CrossSpaceJoin`.
Two routes name one agent when their references are equal as sorted `Par`s (`one_agent`).
The fast path classifies without an allocation, so an ordinary receive costs no extra work.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the hook takes two seals (`reified/reducer_hooks.rs:757-800`). They are the seal of the continuation and the stored seal of the receive. Before, the hook took the receive authority α and the introduction authority α_intro.*

**The translation of a receive.** `agent_consume` (`reified/reducer_hooks.rs:812-867`) runs T_recv of [decision 77](decision-register.md#decision-77), items TR-1 to TR-8.
`translate_receive` (`reified/user_agent.rs:1087-1206`) builds the terms, and $`\mathrm{base} = \mathrm{Xlate}(R)`$, where $`R`$ is the random state of the receive body.

```text
T-RECV(A, binds, body, persistent, peek, guard):   ▷ agent_consume, translate_receive
    if a seq space is live: SEQ-SCAN(A, [raw_i]) for each bind      ▷ item A5
    arrow ← "<=" if persistent, "<<-" if peek, else "<-"
    (off, total) ← OFFSETS(f_0, …, f_{n−1})                          ▷ TR-3: off_0 = 0, off_{i+1} = off_i + f_i
    owner ← PLACE-GUARD(GUARD-INDICES(guard), off)                   ▷ TR-4: AgentGuardSpansJoin
    tag ← base.split_byte(2).next()
    for each bind i in bind order:
        state_i ← (version, tag, i, off_i, total, n, pattern_i, guard if i = owner else Nil)
        if DECODE(prost(state_i)) = none: fail AgentPatternTooDeep  ▷ TR-5
        m_i ← GPrivate(E0 ‖ X ‖ prost(state_i))
        consume([([...@args], m_i)], MATCHER_OP!(m_i, args), persistent = true)
            ▷ random state base.split_byte(6).split_short(i), sealed by the host consume
    b ← GPrivate(E0 ‖ B ‖ base.split_byte(3).next())                 ▷ TR-6
    consume([([{"0": FreeVar(0), …, "total−1": FreeVar(total−1)}], b)], body, persistent = (arrow = "<="))
    call ← [sink, "consume", [(bundle+{m_0}, raw_0), …], arrow, bundle+{b}]
            ▷ random state base.split_byte(4), the stored seal of the receive; CALL-CHANNEL(A): HandleNotWritable
    return the send of call on CALL-CHANNEL(A), routed with no use context   ▷ TR-7: the call comes last
```

The receives come first, and the call comes last.
The receives are on fresh capability ids, so they fire nothing.
The call can fire, and a fire starts the body as a task of the dispatch scope ([N6](#n6-scheduling)).
The call routes as an ordinary send with no use context, as the call of a send does.
R1 sends it to the default space, and R4 sends it to an inner agent.
The host `consume` seals each matcher receive and the body receive (`reduce.rs:910-923`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the call carries the stored seal of the receive (`reified/user_agent.rs:1187-1199`). Before, the matcher receives had no continuation authority, and the call carried the introduction authority α_intro.*

The guard goes to the one bind that owns its binders.
`guard_indices` (`reified/user_agent.rs:582-599`) walks the guard and collects each free `BoundVar` index.
It reads no `locally_free` set.
An index $`k < \mathrm{total}`$ reads the binder at the position $`p = \mathrm{total} - 1 - k`$, which the bind $`i`$ with $`\mathrm{off}_i \le p < \mathrm{off}_{i+1}`$ owns.
An index from $`\mathrm{total}`$ on is outer and unbound, as in a native receive.

`place_guard` (`reified/user_agent.rs:987-1012`) gives the guard to the one owner, or to bind 0 when there is no owner.
Two or more owners fail with `AgentGuardSpansJoin`.

The body receive binds one map, whose key $`\texttt{"g"}`$ holds the value of the binder at the global position $`g`$.
So the values of the body bind in binder order, as the values of the native receive do (headline `body_equivalence`, `AgentTranslation.v`).
The matcher op replies this map when every pattern of its bind matches and the guard holds ([agent API](agent-api.md#2-system-processes)).
A native handle that receives the call runs the receive that the matchers describe (item HC-1).
So a wrapper agent can forward the call to a native space.

**The translation of `new`.** `agent_new` (`reified/reducer_hooks.rs:966-1023`) runs T_new of [decision 77](decision-register.md#decision-77), items TN-1 to TN-5.
`translate_new` (`reified/user_agent.rs:1285-1395`) builds the terms, and $`\mathrm{base} = \mathrm{Xlate}(R')`$, where $`R'`$ is the random state after the draws of HEAD.

```text
T-NEW(new, env, rand, targets):                    ▷ agent_new, translate_new
    env′ ← allocate_new_bindings(new, env, rand)          ▷ TN-1: every draw of HEAD
    run one allocation job for each native space of the binders
    P_closed ← WRAP-BODY(space_ctx, SUBSTITUTE(new.p, env.shift(bind_count)))   ▷ TN-3
    for each agent binder a, of rank i among the m agent binders:
        r_a ← GPrivate(base.split_byte(5).split_short(a).next())                ▷ TN-2
    for each binder j:
        T_j ← bundle{(AGENT_TAG, A_j, BoundVar(m − 1 − i))} for an agent binder of rank i,
              else the name that env′ holds for binder j
    resume ← for(@v_0 <- r_0) { … for(@v_{m−1} <- r_{m−1}) {
                 match (T_0, …, T_{k−1}) { (x_0, …, x_{k−1}) => P_closed } } }
    evaluate { resume | A′_0!(r_0, "gensym") | … } with no use context,
        the random state base.split_byte(7), and the current seal                 ▷ TN-4
```

A `new` with agent binders draws every name of HEAD first, so native and default names equal the names of HEAD (item TN-1).
The names that HEAD drew for agent binders stay unused.
Each agent binder gets one call `A′!(r, "gensym")`, and the agent replies a raw name on `r`.
The resume term waits for the replies in the order of the agent binders.
Its match binds every binder of the `new` in its order (headline `resume_binds_innermost`, `AgentTranslation.v`).

An agent binder gets the agent-minted name $`\mathtt{bundle}\{(\mathtt{AGENT\_TAG}, A, \mathit{raw})\}`$ of its reply.
A pattern cannot open this bundle, and R4 routes its tuple back to the agent with the raw name (headline `tag_untag_id`, `SpaceRefs.v`).
`P_closed` is `P` with its outer variables substituted, in the wrapper of the context of the `new`.
So `P` runs in that context when the resume fires.

Each call and the resume term are terms of one synthesized `Par`, so each gets its own random state and its own task (item TN-4).
So two calls on one agent have distinct random states, and an agent that mints names with `new` gives distinct names.
An agent that never replies leaves the resume term parked, charged and persisted, and replay reproduces it (item TN-5).
The term runs under the seal of the `new`, and each allocation job carries the stored seal of the `new` (`reified/reducer_hooks.rs:1039-1061`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the term runs under the seal of the `new`. Before, it ran with the cost authority α of the `new`.*

**The refresh of derived flags.** [Decision 112](decision-register.md#decision-112) retired the refresh of [decision I-20](decision-register.md#i-20), because no decoder reads a derived flag (`decode_ignores_flags`).
Hook H4 checks the field `ReceiveBind.query_spec` before a receive on the default space fails closed with `QuerySpecUnsupported`.

**Examples.** The first program puts a forged channel into a queue space with `use`.
The send and the receive on `@"jobs"` meet in the collection with the key of `@"jobs"`, by rule R5.

```rholang
new hmq(`rho:space:hashmap:queue`) in { for (space <- hmq!?("default")) { use space { @"jobs"!(1) | for (@x <- @"jobs") { Nil } } } }
```

The second program puts a new name into the space with an annotation.
The name `box` is a space name, so the send and the receive on `box` route to the space by rule R3, in every context.

```rholang
new hmq(`rho:space:hashmap:queue`) in { for (space <- hmq!?("default")) { new box : space in { box!(1) | for (@x <- box) { Nil } } } }
```

The test `space_queue_source_program` runs a longer program of this kind end to end ([source](../../../rholang/tests/reified_queue_source.rs#L35-L58)). That program has a handle call, a `use` block, and two receives in arrival order.

### N6. Scheduling

[Decision 90](decision-register.md#decision-90) retired the deterministic scheduler with `reified/schedule.rs`, because DR-132 of the base replaced it with racing evaluation.
A space operation now runs as one job, inline in the task of its caller, as a host operation does (`reified/runtime.rs`, `run_op`).
Every space transaction locks the config channel `C(sid)` of its space ([decision 94](decision-register.md#decision-94)), so the jobs of one space commit one at a time.

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): a job runs inline in the task of its caller. Before, it ran inline in the counted task of its caller, which DR-132 of the old base counted.*

```text
RUN-JOB(env, job):                             ▷ reified/runtime.rs, run_job
    r ← job(), in the scope of the search charger of env   ▷ a search charges as a host search
    case r of
        NotReady(ticket): return NotReady(ticket)   ▷ rigged replay only: the job applied nothing
        RecordCut:        return Cut                ▷ the record of the job ended early
        otherwise:        return r

SPACE-JOB(env, op, then):                      ▷ reified/reducer_hooks.rs, space_job
    case RUN-JOB(env, run_op(op)) of
        Done(outcome):    return DISPATCH-SPACE-OUTCOME(outcome, then)
        Cut:              return Skip               ▷ dispatches nothing
        NotReady(ticket): park the step SPACE-JOB(env, op, then) on ticket, return Skip
```

Rigged replay orders the jobs of a space by the rigged log ([CA2](#ca2-rigged-replay-order)).
A job that is not ready applies nothing, and its caller parks it on the ticket of the substrate (`reified/reducer_hooks.rs:1270-1299`).
The commit that the ticket waits for wakes the step as a task of the dispatch scope of `inj` (`reified/reducer_hooks.rs:1306-1335`).
The step runs the job again from step 1 with the same environment.
The job keeps the charge of its first row, so step 1 charges nothing the second time.
A job of play never parks, so it keeps no copy of its operation.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the rigged log orders the jobs. A job that is not ready parks on a ticket. Before, the journal of native replay fixed the order ([decision 92](decision-register.md#decision-92)). A job that was not ready waited as a counted waiter and ran again from the start.*

**One task for each job.** [Decision 90](decision-register.md#decision-90) retired the job task of the scheduler.
A job runs in the task of its caller, and the caller awaits the job, so a task runs one job at a time.
The base starts each parallel branch as its own task (`spawn_in_dispatch_scope`, `reduce.rs:243-257`), and the substrate admits one open transaction for each task (FR-9).
The test `host_runtime_runs_space_jobs_inline` runs the jobs of a runtime in the task of its caller.
A cancelled root evaluation aborts the tasks of its dispatch scope (`reduce.rs:196-237`).

Under a firing of the meter, the agent charges the first row of the operation at once (`reified/reducer_hooks.rs:1243-1263`).
The job then runs as a deferred operation of the firing, as a host produce or consume does ([CA4](#ca4-cost-mapping)).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): a job runs in the task of its caller, and the scope belongs to `inj`. Before, a job ran in the counted task of its caller, and the base started each parallel branch with `run_parallel_dispatches`.*

**One commit for each job.** A job opens at most one transaction and commits it exactly once.
A read, such as the config read of `getSpaceAgent`, stages nothing and drops its transaction without a commit (readiness review S3).
Under a parent order ([S5.7](#s57-parent-tracking-fr-5)), an empty commit would claim the order.
A later commit under that order would fail with `ParentOrderReused`.
The job awaits between its first lock and its commit only to take the stripes of phase B ([decision 94](decision-register.md#decision-94)), and matching is synchronous.

**The evaluation scope.** `inj` calls `begin_root_evaluation` before it opens its dispatch scope (`reduce.rs:649-653`).
A call inside no dispatch scope is a root evaluation, and it calls `begin_evaluation_scope` (`reified/reducer_hooks.rs:309-315`, `reified/runtime.rs:91-99`).
The interpreter entry `inj_attempt` reaches the reducer through `inj` (`interpreter.rs:227`).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): `inj` calls the hooks of the root evaluation. Before, `inj` ran through `inj_with_observation`, and the entries `inj_attempt` and `inj_attempt_with_native_phlo` reached the reducer through it.*

The test `host_runtime_begin_evaluation_scope_resets_the_committed_parents` checks the reset.
In the host mode, the call resets the tracker of committed parent orders ([S5.7](#s57-parent-tracking-fr-5)).
It makes no event, no charge, and no random draw.

**The sweep of a root evaluation (P7).** After the drain of a root evaluation, `inj` calls `end_root_evaluation`, which sweeps the volatile channels of its book (`reduce.rs:679-680`, `reified/reducer_hooks.rs:320-332`).
The sweep removes the data rows of those channels only ([decision 159](decision-register.md#decision-159)).
The rules are QF-8 and QF-9 of the [specification](specification.md#42-temp).

*Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): the sweep removes data rows only, and `end_root_evaluation` runs it. Before, the sweep removed every row of each volatile channel, the join records included, and `inj_with_observation` ran it ([decision 90](decision-register.md#decision-90)).*

**Search charges.** A space job runs in the scope of the search charger of its environment (`reified/runtime.rs:327-338`).
So each search of its transactions charges as a host search of `ChargingRSpace`, and each produce or consume row charges as one host operation ([CA4](#ca4-cost-mapping)).
[Decision 96](decision-register.md#decision-96) deleted the Rocq model `AgentReadCoverage.v` of the retired scan meter `ScanMeter`.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a search of a space job charges as a host search. Before, [decision 89](decision-register.md#decision-89) had retired the host-work meter `ScanMeter`, because the old base removed its host-work metering (DR-131). A space job metered only its COMMs and its stored bytes, through the observer calls of its host operation.*

**The runtime of a reducer.** `ReifiedRuntime` (`reified/runtime.rs:72-76`) has two modes (`reified/runtime.rs:44-50`). The host mode runs space jobs.

*Table N6.1. The modes of the runtime.*

| Mode | Made by | A space operation |
|---|---|---|
| `Host` | `for_host`, in `create_runtime` before `create_rho_env` | runs one space job over the handle of the play, replay, or reporting space of the runtime |
| `Detached` | `unavailable`, in `DebruijnInterpreter::new` | fails with `RuntimeUnavailable` |

Every space entry point checks the runtime first (`ensure_available` and `space_env`, `reified/runtime.rs:171-181`, `227-238`).
`run_op`, `create_space`, and `read_config` check it first, so a failing check charges nothing.
Play, rigged replay, and reporting run the same space entry over their own space, so replay reproduces play (headline `host_runtime_runs_spaces`, `SpaceRefs.v:1540`).
[Decision 46](decision-register.md#decision-46) made both modes reject a space deploy before any space work.
Decision 47 replaced that rule on the old base, and rigged replay replaces decision 47 ([decision 156](decision-register.md#decision-156)).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): the runtime has the modes `Host` and `Detached`. A host runtime runs spaces in play, rigged replay, and reporting. Before, a third mode ran one space job over the backend of a native replay session once bound. The host mode failed outside native execution, and the headline was `native_execution_runs_spaces`.*
The runtime holds no cache, so nothing in it survives a reset.
The host runtime holds one `SpaceStoreHandle` for the host, which the substrate requires ([S10](#s10-limits)).

**The dispatch of fires.** `dispatch_space_outcome` (`reified/reducer_hooks.rs:1352-1410`) runs the continuations that a space operation fired.

```text
DISPATCH-SPACE-OUTCOME(fires, reissue, then):  ▷ reducer_hooks.rs, dispatch_space_outcome
    if fires = [] and reissue = none:
        if then = none: return Skip
        return then()                             ▷ the work of the caller runs directly
    replay ← the host space is a replay space
    if fires = [f] and reissue = none and then = none:
        return DISPATCH(f.continuation, f.data, replay)
    branches ← [a metering child of index i dispatches fire i, for each fire i]
    if reissue = r: branches ← branches ++ [a metering child runs SPACE-OP(r.op, none)]
    if then ≠ none: branches ← branches ++ [then]  ▷ the last branch
    run the branches as tasks of the dispatch scope, and in index order without a scope
```

The data of a fire is the channel, the matched datum without its envelope, the removed record, and the persist flag of each result.
The substrate keeps a peeked record in place, so no dispatch produces a datum again.

**A dispatch runs as tasks of its scope.** In an evaluation, `dispatch_or_defer` and `dispatch_task` run a fired body as a task of the dispatch scope of `inj` (`reduce.rs:707-753`).
`join_comm_tasks` starts each branch as a task in that scope, and it awaits the branches in index order (`reduce.rs:306-331`).
Without a scope, a fired body runs inline (`reduce.rs:179-188`).
The drain of `inj` collects the errors of every task (`reduce.rs:671-679`).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): the dispatch scope belongs to `inj`, and `join_comm_tasks` runs the branches. Before, `eval_continuation` ran a fired body in the scope of `inj_with_observation`, and `run_parallel_dispatches` started each branch and returned at once.*

`then` is the work that the caller makes after the operation, for example the reply of a handle method.
`then` is the last branch of the outcome, so it runs in parallel with the fired bodies.
The test `reducer_space_routing_then_runs_as_the_last_branch` makes an operation in `then` after one fire and after two fires.

**The book between two frontiers ([decision 83](decision-register.md#decision-83)).** [Decision 90](decision-register.md#decision-90) retired the frontiers and the scheduling windows with the scheduler.
[Decision 91](decision-register.md#decision-91) replaced the windows of the seq rules with causal histories (`SeqHistory`, `reified/seq.rs`).
A verdict therefore depends only on the program and its recorded matches.
The creation job records an ephemeral space after its commit (`spaces/generic.rs:4165-4166, 4245-4248`).
`SpaceCoordination.tla` checks the histories with `HistIsCausalPast` and `NoFalseRefusal`, and decision 90 retired `ScanViewPerWindow` and its control `RecordInWindowUnsafe`.

### N7. Factories and handles

**The factory call.** A call `F!(ret, ctor)` on the factory of a family creates a native space (`reified/factory.rs:79-128`).
The send hook packs the arguments of the program after `ret` into the constructor list `ctor`.

```text
CREATE-SPACE(call, ret, ctor):                 ▷ reified/factory.rs, FactoryProcess::call
    r ← the random state of the call datum, σ ← its seal   ▷ each record of the creation carries σ
    c ← VALIDATE(family, ctor)                            ▷ the gates of Table N7.1
    sid ← next(split_SpaceId(split_0xE0(r)))              ▷ I-19
    run one space job:
        txn ← begin([C(sid), S(sid), H(sid)])
        require txn.data(C(sid)) = []                     ▷ SpaceAlreadyExists
        require the config of c names sid and the family  ▷ Inconsistent, FamilyUnavailable
        stage produce(C(sid), config record, persist = true, Store)
        stage produce(S(sid), counter record 0, persist = false, Store)
        stage consume([H(sid)], [[...@args]], the handle continuation, persist = true, Park)
        txn.commit()
    produce bundle+{H(sid)} on ret
```

The space id is a 32-byte draw of the random state of the call ([decision I-19](decision-register.md#i-19)):

```math
\mathit{sid} = \mathrm{next}\left(\mathrm{split}_{\mathtt{SPACE\_ID}}\left(\mathrm{split}_{\mathtt{0xE0}}\left(r_{\mathit{call}}\right)\right)\right)
```

The random state of a call message is unique, so the id is unique to the call, and play and replay derive the same id.
The config record, the space counter, and the handle continuation carry the seal $`\sigma`$ of the call (`reified/factory.rs:85-113`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the records of a creation carry the seal of the call. Before, the factory read the cost authority α of the call datum.*
A second creation of one id fails with `SpaceAlreadyExists` in play and in replay alike.
`FactoryConstructor::validate` (`spaces/factory/constructor.rs:74-124`) applies the gates of Table N7.1 in order, so the first failing gate gives the code.

*Table N7.1. The gates of a factory constructor in P4.*

| Gate | Condition | Code |
|---|---|---|
| 1 | The family has a schema in this phase. | `FamilyUnavailable` |
| 2 | The constructor is the canonical sequence `[qualifier?][FREE?][PARAMS?]`. | `BadConstructorArgument` |
| 3 | The family takes the qualifier: HashSet takes only `seq`. | `BadConstructorArgument` |
| 4 | The qualifier is `default`. `temp` and `seq` wait for P7. | `QualifierUnavailable` |
| 5 | The constructor names no theory. `free Th()` waits for P7. | `TheoryUnavailable` |
| 6 | The params are named. | `PositionalParamsUnsupported` |
| 7 | Each named param is in the schema of the family, in bytewise order of the keys. The schema of `hashmap:queue` is empty. | `UnknownParam`, with a suggestion |

*Since P7, gate 4 accepts `temp` and `seq`, and gate 5 accepts a builtin theory without arguments ([specification 5](specification.md#5-theories), rule TH-4).
Gate 5 then fails with `UnknownTheory` or `BadConstructorArgument`.
Since [decision 90](decision-register.md#decision-90) (C6, step D), gate 4 refuses nothing, and `QualifierUnavailable` is retired.*

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): spaces run in play, rigged replay, and reporting, and gate 4 refuses nothing in each. Before, spaces ran only in native execution, and gate 4 accepted `temp` and `seq` there.*

The Levenshtein distance of two words is the least number of insertions, deletions, and substitutions of one character that change one word into the other. A suggestion is the candidate at the least distance, when that distance is at most 2 (`spaces/factory/defaults.rs:216-225`). A tie goes to the bytewise least candidate.

**The handle.** The handle continuation is a persistent single-channel receive on `this` $`= H(\mathit{sid})`$ (`reified/factory.rs:133-173`).
Its pattern `[...@args]` binds the whole call as one list, and its body `[0xE0, 0x30]!(this, args)` forwards the call to `HANDLE_OP`.
It has no guard, and it carries the stored seal of the factory call (`reified/factory.rs:141-173`).
It is a single-channel receive, so it adds no pre-state join, and handle calls merge like contract calls (consensus checklist item 18, [decision I-16](decision-register.md#i-16)).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the handle continuation carries the stored seal of the factory call. Before, it had no cost authority, so each call was paid by its caller.*

**`HANDLE_OP`.** The internal operation `HANDLE_OP` on the op channel $`[\mathtt{0xE0}, \mathtt{0x30}]`$ runs each call (`reified/handle.rs:231-410`).

```text
HANDLE-OP(this, message):                      ▷ reified/handle.rs, HandleProcess::call and run
    if this is not a bare handle id of 34 bytes: drop the call   ▷ item A6, no reply, no further event
    config ← READ-CONFIG(sid) in a read-only space job           ▷ DanglingHandle aborts
    case PARSE(message) of
        Dropped:             drop the call                        ▷ no reply name or no method name
        Malformed(ret, m):   reply MalformedMessage on ret
        Message(ret, m, args, params):
            require params are named                             ▷ PositionalParamsUnsupported aborts
            require m names a method, else reply UnknownMethod with a suggestion
            require |args| = arity(m), else reply BadArgument("arguments")
            require each named param is in the schema of m, else reply UnknownParam
            if m = produce and its arguments pass:
                SPACE-OP(op, then = reply Nil on ret)               ▷ the reply is the last branch
            else: reply on ret with the result of the method m
```

A program holds only the write bundle of the handle, which it cannot open. So only the forwarding receive of the space passes the bare id (item A6).
The [agent API](agent-api.md#5-handle-methods) gives the methods, their replies, and every typed reply.

The method `produce` runs one collection operation with the random state and the seal of the call (item A16, `reified/handle.rs:464-475`).
Then it dispatches the fires of the operation, and it replies `Nil` on `ret` as the last branch of the outcome.
The reply is a branch of the outcome (see N6, the dispatch of fires).
The reply and the fired bodies are parallel processes, as in the equivalent Rholang program `ch!(msg) | ret!(Nil)` after the commit.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the datum of the operation carries the seal of the call. Before, the operation took the cost authority of the call.*

**Persistent sends.** The reducer never cancels the re-produce of a persistent send, so a call with `!!` could repeat forever.
So a persistent send to an op channel that takes calls, or to a handle, aborts the deploy before the call ([decision 32](decision-register.md#decision-32), item A21).
P8 adds the matcher and body capabilities of user agents to the rule (P8 design v2, item A13):

```rust
/// A persistent send (`!!`) aborts on every op that takes calls and on every handle (A21),
/// and on every matcher and body capability of a translated receive (P8, design v2 A13). The
/// runtime never cancels the re-produce of a persistent send, so a call could repeat forever.
/// `channel` is the channel after the unbundling of `eval_send`.
/// Changed by the base change to ca-canary (decision 161): rule A21 judges the recorded processes
/// again. ca-canary has no rule P2, so a persistent send to `embed`, to `ann` or to a recorded
/// kind process aborts here, before any service call, as it failed before the base change.
pub fn check_persistent_send(channel: &Par, persistent: bool) -> Result<(), ReifiedReduceError> {
    if !persistent {
        return Ok(());
    }
    match namespace::reified_id_of(channel) {
        Some(ReifiedId::Op(op)) if is_factory_op(op) => {
            Err(ReifiedReduceError::PersistentFactoryCall)
        }
        Some(ReifiedId::Op(op)) if is_call_op(op) => Err(ReifiedReduceError::PersistentOpCall),
        Some(ReifiedId::Handle(_)) => Err(ReifiedReduceError::PersistentHandleCall),
        Some(ReifiedId::Matcher(..) | ReifiedId::Body(..)) => {
            Err(ReifiedReduceError::PersistentCapabilityCall)
        }
        _ => Ok(()),
    }
}
```

The factory ops are `0x00` to `0x20`, and the other ops that take calls are `0x21` to `0x25` and `0x30` to `0x32` (`reified/system_channels.rs:109-115`, `121-126`).
The function is `check_persistent_send` (`reified/system_channels.rs:136-158`).
A persistent send to a recorded process aborts too: `embed` (`0x24`), `ann` (`0x25`), or a recorded process of a kind.
On `ca-canary`, the retry of a persistent send records no output of a non-deterministic process, so replay could not reproduce such a call ([decision 161](decision-register.md#decision-161)).

*Changed by the base change to `ca-canary` ([decision 161](decision-register.md#decision-161)): rule A21 judges the recorded processes again, because `ca-canary` has no rule P2 of DR-114. Before, A21 let a persistent send to `embed` or `ann` pass. Base rule P2 then failed it at its fire with `SystemProcessShapeError`, before any service call ([decision 106](decision-register.md#decision-106)).*

**`getSpaceAgent` and `assertEqual`.** `getSpaceAgent!(ret, s)` classifies `s` as a space reference (`reified/system_processes.rs:404-441`).
For a native space, it reads the config record in a read-only space job. It then replies with the capability of the factory of the family ([decision 9.4](decision-register.md#decision-9-4)).
That capability equals the value that the URN of the factory binds, so the FIPS check `getSpaceAgent(space_1) == HMB` holds.
`assertEqual!(ret, a, b)` replies `true` when the sorted values of `a` and `b` are equal, and `false` otherwise ([decision 33](decision-register.md#decision-33)).

Figure N7 shows the lifecycle of a native handle, from the factory call to a reply.

![Lifecycle of a native handle as a sequence. A deploy sends the factory call hmq!(*ret) with its constructor. The reducer routes the op channel [0xE0, 0x01] to the default space, checks the persistent flag, packs the constructor and produces on the op channel. The COMM with the installed factory runs FactoryProcess::call: it validates the constructor and derives sid from the random state of the call. One space job runs one creation transaction: begin on C(sid), S(sid) and H(sid), a check for SpaceAlreadyExists, the config record stored persistently on C(sid), the space counter S(sid) = 0, and the handle continuation parked persistently on H(sid); the commit logs the events. The factory replies bundle+{H(sid)} on ret. Later the deploy calls h!(*ack, "produce", "jobs", [1]): the reducer removes the write bundle, routes H(sid) to the default space and produces on it; the COMM with the persistent handle continuation runs its body, which produces (this, args) on HANDLE_OP. HANDLE_OP checks the bare handle id, reads C(sid) in a read-only space job that commits nothing, parses the message, and runs the method produce as a collection operation in its own space job: the counter bump and the head-only offer. It dispatches the fires and replies Nil on ack. A protocol error replies a typed error ("rho:space:error", code, detail) instead, and a missing config record aborts with DanglingHandle.](diagrams/03-native-handle-lifecycle.svg)

*Figure N7. Source: [diagrams/03-native-handle-lifecycle.puml](diagrams/03-native-handle-lifecycle.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

### N8. Errors

A Reified failure is either an abort of the deploy or a [typed reply](glossary.md#typed-reply).
An abort is the error `InterpreterError::ReduceError` with the text `reified:<Code>: <message>`, which the soft checkpoint of the deploy then reverts.
So the deploy pays as a host reduce error does ([CA4](#ca4-cost-mapping)).
The code `Inconsistent` is the exception: it aborts with `InterpreterError::BugFoundError`, the internal error class of the interpreter (`spaces/errors.rs:324-338`).
A host error keeps its own class: `SpaceError::Host` converts with `InterpreterError::from`, so `OutOfPhlogistonsError`, `NestingLimitExceeded`, and `FiringExhausted` stay what they are (`interpreter/errors.rs:391-406`).
The message text is not consensus state, but the code names the failure for tests and for users.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a user failure is a `ReduceError`, and `Inconsistent` is a `BugFoundError`. Before, a user failure aborted with `InterpreterError::SpaceUserError`, and every other code with `ReduceError`.*

The substrate errors map explicitly, never through the text of `RSpaceError` (readiness review S8, `spaces/errors.rs:307-318`):

- `SpaceTxnError::Host` becomes `SpaceError::Host`, which keeps the class of the host error.
- `SpaceTxnError::ReplayDivergence` becomes `SpaceError::ReplayDivergence`, which keeps its own code.
- Every other variant becomes `SpaceError::Substrate`, for example `UnlockedChannel`, `NestedTransaction`, `ParentOrderReused`, and the 32-bit `CounterOverflow` of the produce counter.

*Table N8.1. The abort codes of the reducer hooks (`reified/errors.rs:13-64`).*

| Code | Trigger |
|---|---|
| `Malformed` | A field of a construct is not the exact canonical image of its encoder. |
| `RuntimeUnavailable` | The P2 form of the code, for a use block or a space annotation without the runtime. P4 retired the variant, because no code builds it since item A19. A space operation in a detached runtime raises the space code `RuntimeUnavailable` of Table N8.2 instead. |
| `ParamsUnsupported` | A send with params to a channel that takes no params. |
| `QuerySpecUnsupported` | A receive whose bind holds the query field on the default space. |
| `PersistentFactoryCall` | A persistent send to a factory op, `0x00` to `0x20`. |
| `PersistentHandleCall` | A persistent send to a handle. |
| `PersistentOpCall` | A persistent send to another op that takes calls, a recorded process included. |
| `PersistentCapabilityCall` | A persistent send to a matcher capability `X` or a body capability `B` of a user agent (P8, item A13). |
| `AgentSpacesUnavailable` | Retired in P8 step 4, and the commit history holds the code. Until then, a space reference that names a user agent failed closed with it. Step 2 made a send on an agent-tagged name the call on the agent, step 3 made a receive the translation T_recv, and step 4 made `use` and `new` translate. |
| `PersistentSendOnAgentSpace` | A persistent send `!!` on a space that a user agent implements, in the reducer or as the reply of a system process (P8, items TS-3 and R7A-1). |
| `ParamsUnsupportedOnAgentSpace` | A send with params on a space that a user agent implements (P8, item TS-3). |
| `QuerySpecUnsupportedOnAgentSpace` | A receive whose bind holds the query field on a space that a user agent implements (P8, item TR-2). |
| `AgentGuardSpansJoin` | A receive on a space that a user agent implements whose guard reads the binders of two or more binds (P8, item TR-4). |
| `AgentPatternTooDeep` | A receive on a space that a user agent implements whose matcher state prost cannot decode, because it is nested deeper than the recursion limit of 100 (P8, item TR-5). |
| `CrossSpaceJoin` | A join whose binds route to more than one space, to a space and the default space, or to a user agent and another target. A join whose binds all route to one user agent is translated (P8, item TR-1). |
| `OrderedJoinUnsupported` | Retired in P5 wave W3 ([decision 29](decision-register.md#decision-29)). A join whose binds route to one native space runs on the join engine (N12), and the commit history holds the code. |
| `EmptySpaceRef`, `HandleNotWritable`, `NotASpaceRef` | A space reference of `use` or of `new x : s` that names no space. Since P8, `HandleNotWritable` also covers the reference of a user agent under a bundle without the write flag, which a call cannot reach (item AG-4). |

*Changed by the base change to `ca-canary` ([decision 161](decision-register.md#decision-161)): `PersistentOpCall` covers each recorded process. Before, it excepted `embed` and `ann`, and base rule P2 of DR-114 failed a persistent send to either at its fire with `SystemProcessShapeError` ([decision 106](decision-register.md#decision-106)).*

*Table N8.2. The abort codes of the space operations (`spaces/errors.rs:20-171`).*

| Code | Trigger |
|---|---|
| `SpaceAlreadyExists` | The creation finds a config record on $`C(\mathit{sid})`$. |
| `BadConstructorArgument` | The constructor is not canonical, or the family does not take the qualifier. |
| `UnknownParam` | A named param outside the schema: on a factory, on a send, or in the query of a receive. |
| `InvalidParam`, `MissingParam` | A param value that the schema does not accept, or a required param that is missing (from P5). |
| `QuerySpecUnsupported` | A receive with a query on a discipline that takes no query params. |
| `CellOccupied` | A store or a park on a side that already holds the capacity of its discipline (F15, from P5). |
| `OutOfNames`, `NotAnIndexName` | An allocation past the size of a fixed Array space, or a channel of an Array or Vector space that is not its own index name (P5d). |
| `UnsupportedPathElement`, `PathTooDeep` | A path element that holds a PathMap or a zipper, or a path of more than 64 elements (P5e). |
| `PositionalParamsUnsupported` | Positional params on a factory, on a handle call, or on a space channel. |
| `QualifierUnavailable` | Retired by [decision 90](decision-register.md#decision-90) (C6, step D), and the commit history holds the code. Until then, the `seq` qualifier in legacy execution (P7, design v3 QT-5), and before P7 also the `temp` and `seq` qualifiers. |
| `TheoryUnavailable` | A config whose theory identity names no checker of this build (P7, [specification 5](specification.md#5-theories), rule TH-3). Before P7, every theory. |
| `UnknownTheory` | A factory call whose theory name is not a builtin, with the nearest builtin within two edits (P7, rule TH-4). |
| `TheoryRefuted`, `TheoryUndetermined` | A value of a send that the theory of the space refutes or cannot decide, before any staging (P7, rule TH-5). |
| `NestedCommitGuard` | A transaction with two or more theory leases, before its commit (P7, rule TH-9). |
| `FamilyUnavailable` | A family that this phase does not register or run. |
| `RuntimeUnavailable` | A space operation or a factory call in a detached runtime. Decision 47 retired `SpacesUnsupportedInNativeExecution`, the code of [decision 46](decision-register.md#decision-46). |
| `DanglingHandle`, `DanglingName` | A space without its config record, reached through a handle or through a space name. From P7, also an id of a temp or seq space of an ended deploy. The message names the space id. |
| `SeqSent` | A send whose data holds a name of a seq space of the evaluation (P7, [specification 4.3](specification.md#43-seq), rule QF-14). |
| `SeqConcurrent` | A use of a channel of a seq space by an operation that does not descend from its last use (P7, rule QF-15). |
| `PayloadNotEmpty` | A send with a value to a collection of a HashSet space, before any staging (P7, [specification 2.7](specification.md#27-hashset), rule HS-2). |
| `PatternNotEmpty` | A bind with a pattern, a binder or a remainder on a collection of a HashSet space, before any staging (P7, rule HS-3). |
| `CounterOverflow` | An `ord` counter at `i64::MAX`. |
| `Inconsistent` | A malformed record, a second counter or config record, a persistent counter record, a collection in a join, a fire group that does not line up, or a receipt that differs from its staged operation. |
| `ReplayDivergence` | A fire without a free recorded occurrence of its COMM in replay. |
| `Substrate` | Every other failure of the substrate. |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): only a detached runtime raises `RuntimeUnavailable`. Before, a native replay runtime that its environment had not bound raised it too. Since decision 90, a host runtime outside native execution raised it as well.*

The typed replies are not aborts, and the [agent API](agent-api.md#7-typed-replies) lists their codes and their detail maps.

### N9. Limits

This part gives the current limits of native spaces.
Phase P4 had two more limits: it had only the family `hashmap:queue`, and it rejected the constructs of later phases with a code.
P5 to P8 removed both, and the [syntax contract](syntax-contract.md#constructs-that-fail-closed) records the phase of each construct.

- **Fail-closed constructs.** A construct in a position or on a target that does not take it fails closed with a deterministic code ([decision 34](decision-register.md#decision-34), item A9).
- **Conservative merges.** Two branches that only peek one ordered collection conflict (item A2). Two branches that open collections of one space conflict on the space counter (item A25).
- **Divergent pairs.** A persistent send and a persistent receive on one queue fire again in each new space job. They stop only when the phlo of the deploy runs out, as on the baseline host.
- **Phlo only.** A space job stops on the phlo of its deploy, as a host operation does ([CA4](#ca4-cost-mapping)). [Decision 89](decision-register.md#decision-89) retired the limits of the scan meter of the old base.

  *Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the item speaks of a space job only. Before, it stated that a deploy failed on its phlo budget only, because decision 89 retired the host-work limits.*

- **Matching under the stripes.** The agent matches while its transaction holds its lock stripes, as the host does under its own locks.
- **Closures.** A data value that a program sends inside a `use` block gets no wrapper (item A24). A forged reply channel of a system process loses its use context, so a reply channel should be a `new` name (R7).
- **Key size.** A data channel holds the collection key, so the id of a data channel grows with the size of the channel.

### N10. Legacy charges

[Decision 90](decision-register.md#decision-90) retired the legacy charges of Option P ([decision 45](decision-register.md#decision-45)) with `reified/legacy_charges.rs`, because DR-134 of the old base deleted the legacy meter.
Each produce or consume row of a space transaction now charges as one host operation of `ChargingRSpace`, in host order (`reified/charges.rs:1-28`, [CA4](#ca4-cost-mapping)).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): each row charges as a host operation. Before, native execution charged the COMMs and the stored bytes of a space operation through its observer calls ([decision 89](decision-register.md#decision-89)).*

### N11. Wave W2 of P5: the drivers, the stores and the hooks

Wave W2 adds the bag, the cell and the stack, and the Array and Vector stores with their allocator.
It also adds the pure PathMap layer, the P5 factory rows, and the hooks of receive queries and allocation jobs.
Every new family runs on the engine of S1. A discipline and an outer store plug into `GenericSpace`, and they stage only through `Cx`.

#### N11.1 Family dispatch and registration

`Family::WIRED` lists the 32 built-in families, and `FamilyAgent` runs the agent of the family that the config of the space names (`spaces/families.rs:395-428`, `spaces/families.rs:818-827`).
`Family::of_config` finds that family in the registry of [space kinds](glossary.md#space-kind) (`spaces/families.rs:492-494`).
The registry holds the built-in families in the order of `Family::WIRED`, and then the families of each registered kind (`spaces/families.rs:567-569`).
The order of `Family::WIRED` is `hashmap:queue` first, then ascending family index, then the PathMap families of P5e.
The VectorDB families of P6 and the HashSet families of P7 follow them.
Section [N21.2](#n212-the-registry-seams-of-a-kind) describes the registry and the rows that a kind writes.

At the end of P5, twenty-four families are wired.
They are the bag, queue, stack, set, cell and priority queue families of four stores: `hashmap`, `pathmap`, `array` and `vector`.
The PathMap families come last among them.

The registration reads the registry (`spaces/factory/urn.rs:206`).
A factory row is registered exactly when the registry holds its family.
So no manual step can register a family without an agent or forget a wired family.

`definitions` installs the four P4 processes, then the factory of each registered P5 family in family-index order, then the factory of each registered alias (`reified/system_processes.rs:119-219`).
The VectorDB factories and the processes of P6 come next, then the HashSet factories of P7 and the two processes of P8.
The factories of the registered kinds follow in op order, and then the factory of each alias of a kind family.
The kind processes come last, in op order ([decision 127](decision-register.md#decision-127), [decision 145](decision-register.md#decision-145)).
An alias has the channel, the arity, the body reference and the handler of its family. So the second install of a shared channel changes nothing.

`VALIDATE` reads two seams of the family ([decision 145](decision-register.md#decision-145)).
`RULE` gives the [param rule](glossary.md#param-rule) of a key: the rule of the discipline, or else the rule of the outer store (`spaces/families.rs:586-588`).
`CHECK-CREATION` is the [creation rule](glossary.md#creation-rule) of the discipline of the family, which is gate 9 of the constructor (`spaces/factory/constructor.rs:115-117`).

```text
VALIDATE(family, ctor):                          ▷ factory/constructor.rs, FactoryConstructor::validate
  schema, required ← SCHEMA(family)              ▷ none: FamilyUnavailable
  q, theory, params ← PARSE(ctor)                ▷ BadConstructorArgument
  check the qualifier                            ▷ the gates 3 and 4
  identity ← THEORY_GATE(theory)                 ▷ gate 5 (P7): UnknownTheory, BadConstructorArgument
  if params.positional ≠ []: PositionalParamsUnsupported
  for k in keys(params.named), bytewise: if k ∉ schema: UnknownParam(k, SUGGEST(k, schema))
  for k in required: if k ∉ keys(params.named): MissingParam(k)
  for (k, v) in params.named, bytewise: v′ ← RULE(family, k)(v), else InvalidParam(k)
  CHECK-CREATION(family, q, {k ↦ v′})            ▷ gate 9: the error of the creation rule
  return (family, q, identity, {k ↦ v′})
RULE(family, k):                                 ▷ families.rs, family_param_rule
  the rule of the discipline of the family for k, or else the rule of its outer store
SUGGEST(k, schema):                              ▷ factory/defaults.rs, suggestion
  the least (distance(k, c), c) over c ∈ schema with distance ≤ 2, else none
```

#### N11.2 The scan driver

The scan driver is the one implementation of the plans of the unordered disciplines (`spaces/disciplines/scan.rs:209-252`, `spaces/disciplines/scan.rs:265-356`).
The bag uses it now, and the set of wave W3 reuses all of it through `ScanDiscipline::class_key`.
Every plan stages only through `Cx`, so `Cx` gives each staged row the class by which it charges ([CA4](#ca4-cost-mapping)).
Every fire counts on the fire count of its transaction (section N11.5).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): `Cx` gives each row its charge class. Before, every staged operation registered its introduction.*

```text
OFFER-SCAN(x)                                   ▷ disciplines/scan.rs, offer_scan
  loop
    W, m ← first waiter in the pick order of x whose pattern binds x and whose guard admits m   ▷ decision 102
    if no W: store x, return Settled
    step ← cx.rounds.after_fire(spent = ¬x.persist ∧ W does not peek, stays = W.persist)
    stage Fire(x, W)
    if W does not peek and x has the class κ: RETIRE-CLASS(κ)            ▷ the set only
    Done: return Settled    Reissue(cause): return Reissue(cause)
    Continue: the next search                   ▷ a new pick order, scanned from its head

RECEIVE-SCAN(K)                                 ▷ disciplines/scan.rs, receive
  loop
    r ← first record in the pick order of K whose payload the pattern binds     ▷ decision 102
    if no r: park K, return
    C ← class_of(r)                             ▷ [r] for a bag or a peek, else the class of r in DR-75 order
    m ← the values that the pattern binds in c_1, the first member of C
    if the guard of K refuses m: park K, return                     ▷ the guard is checked once
    step ← cx.rounds.after_fire(spent = ¬K.persist, stays = K.peek ∨ ∃c ∈ C: c.persist)
    stage Fire(K, c_1) over [D]                 ▷ one bind (decision 101)
    if K does not peek and C has the class κ: RETIRE-CLASS(κ)       ▷ the set only
    if K peeks and r is not persistent: RESTORE-SCAN(r)             ▷ the fire counts first (I-21)
    Done: return    Reissue(cause): re-issue K with no order    Continue: the next search

RESTORE-SCAN(r)                                 ▷ disciplines/scan.rs, restore_scan
  if cx.rounds.fired ≥ FIRE_ROUND_CAP: re-issue the produce of the payload of r
  else OFFER-SCAN(record bytes of r, identity Produce(D, r, false), issuer Removed)   ▷ charges as a restore
```

Each search of a plan takes a new pick order and scans it from its head ([decision 102](decision-register.md#decision-102)).
So a plan has no resume position.
A waiter that failed the datum fails it again, and a fire that continues a plan removes its partner.
The receive counts its fire before its restore. So one transaction never exceeds `FIRE_ROUND_CAP` fires, and a second send that meets a full transaction re-issues before it fires.

![Activity diagram of RECEIVE-SCAN with RESTORE-SCAN. The plan opens with the settle before it, and a transaction that made FIRE_ROUND_CAP fires re-issues the receive and stages nothing. The driver visits the records in the pick order of the receive, with one decode for each record, and stops at the first record whose payload the pattern binds. When no record binds, or the guard refuses the record, the receive parks, so the guard is checked once. Otherwise the fire counts on the transaction and the plan stages Fire(K, [r]). When K peeks and r is not persistent, a full transaction re-issues the second send of r as a produce of its payload, and otherwise RESTORE-SCAN offers r with its own identity, charged as a restore.](diagrams/18-scan-driver.svg)

*Figure N11.2. Source: [diagrams/18-scan-driver.puml](diagrams/18-scan-driver.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N11.3 The cell

`CellDiscipline` keeps every default plan: the head driver and the plain restore (`spaces/disciplines/cell.rs:59-86`).
It sets four items:

- `CAPACITY = Some(1)` (F15).
- `head` calls the head rule of the queue, so one implementation of the least (ord, bincode bytes) rule serves both disciplines.
- `reaches_head = true`: the cell has no FIFO place to keep. An element that the other side takes needs no slot, and an element that must wait needs the free slot of its side.
- `precedes = true`: a re-entered element must behave as a fresh element, so an older entry on its side does not hold it back.

The restore stays plain. The peek fire removes the record, so the record slot is empty when the restore runs.
`cell_restore_never_occupied` proves that a capacity check at the restore would never fail.

#### N11.4 The settle loop and the stack

`StackDiscipline` is head-only on both sides with the greatest (ord, bincode bytes) as the head (`spaces/disciplines/stack.rs:69-135`).
A fresh element always reaches the top, and a re-issued persistent element precedes the top only when its first-round order is greater.
So a re-issued element re-enters at its LIFO place ([decision 43](decision-register.md#decision-43)).

A fire of a fresh element can expose an older pair below the tops.
So the stack settles before and after each plan, and in a settle job.
The settle loop fires the top pair that `StackView::next_fire` plans (`spaces/settle.rs:388-512`, `spaces/disciplines/stack.rs:148-234`).
It lifts a stored non-persistent record with a consume of `K_lift`, and it offers the record again with its own identity.
A record that a peek waiter did not spend stays in flight, and it lands at its order when the settle ends (Rule E).

The body of `K_lift` holds the counter value of the round and the step of the lift. The step is the fire count of the transaction at the lift.
Each lift comes right before its own fire, so no two lifts of a round share a step.
Each round bumps the counter, so no two lifts of a deploy share an identity.
At `FIRE_ROUND_CAP` or at a divergent pair, the settle before the plan re-issues the operation (`spaces/settle.rs:578-591`).
The settle after the plan and a settle job re-issue a settle job (`spaces/settle.rs:597-610`, `spaces/settle.rs:615-625`).

#### N11.5 One fire count for each transaction (I-21)

One space transaction makes at most `FIRE_ROUND_CAP` fires, its settles included ([decision I-21](decision-register.md#i-21), [decision 49](decision-register.md#decision-49)).
`Plan` holds one `FireRounds` for each transaction.
The settle before the plan, the plan and the settle after it count on it through `Cx::rounds` (`spaces/generic.rs:1247`).
The settles of a stack once started counts of their own, so one transaction could make $`3 \times \mathrm{FIRE\_ROUND\_CAP}`$ fires.

```text
OPEN-PLAN(D, op):                               ▷ generic.rs, open_plan
  if D.settle_before(cx, op) re-issues: return that re-issue
  if cx.rounds.fired ≥ FIRE_ROUND_CAP:          ▷ the settle filled the transaction
    return Reissue(reissued_operation(op), RoundCap)   ▷ decision 43 keeps the order
  return none                                   ▷ the plan runs below the cap
```

Every plan calls `open_plan` before it stages (`spaces/generic.rs:2587-2600`).
A plan then fires only below the cap, because `after_fire` continues an element only while the count stays below the cap.
The settle loop checks the cap before each fire, and RESTORE-SCAN checks it before the second send (section N11.2).
A queue, a bag and a cell have no settle, so their plans start at the count 0.
Their behavior and the queue parity golden do not change.

![Activity diagram of one space transaction. run_with bumps the counter, and the count of the transaction starts at 0. The settle before the plan adds 1 for each fire. When it reaches the cap with a fire left, the transaction commits its fires and re-issues the operation, which keeps its order by decision 43. When the count is FIRE_ROUND_CAP after the settle, open_plan commits the fires of the settle and re-issues the operation, and its plan stages nothing. Otherwise the plan fires while the count stays below the cap, and a plan that re-issues commits its staged fires. The settle after the plan continues the count, and at the cap the transaction commits and re-issues a settle job, a transaction of its own that starts from the count 0. A transaction commits at most 64 fires.](diagrams/21-transaction-fire-count.svg)

*Figure N11.5. Source: [diagrams/21-transaction-fire-count.puml](diagrams/21-transaction-fire-count.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N11.6 The allocator and the Array and Vector stores

An Array or a Vector space names its collections by index names, which only its allocator makes (P5d).
`ArrayOuter` and `VectorOuter` key and name their collections as `HashMapOuter` does (`spaces/outer/array.rs:118-198`, `spaces/outer/vector.rs:33-94`).
Their `check_key` accepts only the index names of the space, so a forged channel fails with `NotAnIndexName` (F8).

An allocation is one job over $`[C(\mathit{sid}), A(\mathit{sid})]`$: the family agent reads the config once, and the agent of the family runs `run_allocate`.
`AllocationRule::plan` gives the indices and the next value of the fixed Array, the cyclic Array and the Vector (`spaces/allocator.rs:89-133`).
`AllocCx` then takes $`A(\mathit{sid}) = n`$ and puts the next value (`spaces/generic.rs:3999-4041`).
An allocation that fails stages nothing.

The reducer runs one allocation job for each distinct space of the plain binders of a `new` inside `use s` (F11, `reified/reducer_hooks.rs:1046-1069`, `1125-1169`).
Each job carries the stored seal of the `new` (`reified/reducer_hooks.rs:231-241`), and the handle method `gensym` runs a job with the stored seal of its call.
Under a firing of the meter, the agent charges the first row of each job at once.
The jobs and the body then run as one deferred operation of the firing.
In rigged replay, a job that is not ready parks the rest of the `new` on its ticket (`reified/reducer_hooks.rs:1171-1198`).
A store without an allocator answers `Baseline`, and the binders keep the names that HEAD draws.

*Changed in P9 step 2 ([verification.md, section 34.3](verification.md#343-step-2-n1-n9-the-merge-across-blocks-and-the-event-coverage)): a job took the authority of the process as it was.*
*That authority is empty for a root term and for a fired body, so a second allocation made a COMM that is not billable.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): each job carries the stored seal of the `new`. Before, each job took the cost authority that the call `s!gensym()` of the process would carry, so each allocation was paid by its caller.*

![Sequence diagram of the allocation job of a new inside use s. eval_new draws the names of the new as HEAD does and charges new_bindings_cost, and it calls eval_new_space with the new, the environment, the bound names and the random state. plan_allocation groups the plain binders by space, checks that each space is live, and keeps the stored seal of the new. Under a firing, the family agent charges the first row of each job now, and the jobs and the body run as one deferred operation of the firing (decision D28). For each distinct space of the plain binders, in group order, the hooks call allocate with an AllocOp of the space, the count, the random state and the stored seal. The family agent reads the config once and finds the family, and the allocator plans the indices. OutOfNames aborts with nothing staged. Otherwise the allocator takes A(sid) = n and puts the next value through the SpaceTxn commit, and the indices return to the hooks. A withheld allocation or a cut record stops the new, and its body does not run (rule R7). In rigged replay, a job that is not ready parks the rest of the new on its ticket. Each binder gets the index name N(sid, u64_be(i)), and the body runs.](diagrams/22-allocation-job.svg)

*Figure N11.6. Source: [diagrams/22-allocation-job.puml](diagrams/22-allocation-job.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N11.7 The pure PathMap layer

The PathMap layer of P5e encodes paths and re-roots payloads. It has no state, and the PathMap store of wave W3 uses it.
`channel_path` gives the path of a channel, and `encode_path` writes the path key and the end of each prefix key in one buffer (`spaces/pathmap/path_codec.rs:263-267`, `spaces/pathmap/path_codec.rs:323-327`).
The segment codec is byte-identical to EPM1 for every element that both codecs accept.
So the swap to the EPM1 adapter at P12 changes no key (`spaces/pathmap/path_codec.rs:371-373`).

The structural arms cover the ground scalars, the ground lists and tuples, and `GPrivate`.
A list or a tuple takes its arm only when every element does.
Every other element takes the escape arm at the top level, as in EPM1.
The escape payload is the Protocol Buffers encoding of the sorted `Par`, and an element that holds an `EPathMap` or an `EZipper` fails with `UnsupportedPathElement`.

`reroot` delivers one argument under a suffix, and `HeadEPathMapAdapter` decodes and encodes the `EPathMap` of HEAD (`spaces/pathmap/reroot.rs:48-71`, `spaces/pathmap/adapter.rs:257-301`).
The EPM1 adapter replaces it after the merge of P12, and the swap touches only `adapter.rs`.
The layer meters nothing ([decision 89](decision-register.md#decision-89)).

![Object diagram of the keys of the path [0, 1, 2]. The channel @[0, 1, 2] gives the path p = [0, 1, 2] by channel_path. encode_path gives path_key(p), the segments 03 00, 03 02 and 03 04 followed by the terminator 00. EncodedPath gives the prefix keys of p: the empty key of the prefix epsilon, 03 00, 03 00 03 02, and 03 00 03 02 03 04. The path key names the data channel D(sid, path_key(p)) of the datum, and each prefix key names the index channel I(sid, prefix_key(q)) of the markers and the waiters of wave W3.](diagrams/19-pathmap-keys.svg)

*Figure N11.7a. Source: [diagrams/19-pathmap-keys.puml](diagrams/19-pathmap-keys.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

![Activity diagram of R(s, v), the delivery of one argument v of a datum on the path p to a receive on the prefix q. The suffix s is p without q. When s is empty, v is delivered as it is. When v is one EPathMap, the adapter decodes it with its paths in key order and one path for each key. An empty map delivers the unit {{| s |}}, and every other map delivers {{| s ++ elems(e) |}} for each entry e, and the adapter encodes the map in the canonical entry form. Every other value is delivered as the list [s_1, ..., s_k, v].](diagrams/20-pathmap-reroot.svg)

*Figure N11.7b. Source: [diagrams/20-pathmap-reroot.puml](diagrams/20-pathmap-reroot.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N11.8 Receive queries and allocation jobs in the hooks

Hook H4 fails only on a malformed query field, and a query routes the channel of its bind (`reject_query_source`, `route_receive`).
A query is a field of the bind, so it never becomes a channel of the host.

```text
REIFIED-PRODUCE: Space(n,k) → named ← SPACE-PARAMS(params)   ▷ params come from the field Send.params; positional: PositionalParamsUnsupported
                 SPACE-OP(Produce(n, k, chan, data, persistent, named))   ▷ data carries its seal
REIFIED-CONSUME: fast path only when no use context, no bind holds a query, and every channel routes to the default space
                 each bind: (c, q) ← (the channel of the bind, its field query_spec)   ▷ the channel takes the read rule
                            r ← ROUTE(space_ctx, c)
                 one bind: Default with q → QuerySpecUnsupported, Space → Consume with q,
                           Agent → T-RECV, or QuerySpecUnsupportedOnAgentSpace with q          ▷ since P8 step 3
                 a join: all Default → consume, or QuerySpecUnsupported when a bind has a query,
                         one native space → Join, one user agent → T-RECV, else CrossSpaceJoin
NEW-IN-SPACES(agent, new, env, rand, spaces):  ▷ reducer_hooks.rs, plan_allocation and run_allocation (F11)
    env′ ← allocate_new_bindings(new, env, rand)          ▷ HEAD's draws
    one group per distinct space of the plain binders, in the order of the first binder
    each group: ReifiedRuntime::allocate(AllocOp(s, |group|, rand.to_bytes(), the stored seal of new))
        ▷ DanglingHandle, and RuntimeUnavailable in a detached runtime
    Baseline → GPrivate(0xE0‖N‖sid‖r_i)    Indices(v) → GPrivate(0xE0‖N‖sid‖u64_be(v_j))
```

`eval_new` in a use block and NEWSPACE both call `new_in_spaces`, and each job carries the stored seal of the `new`.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the jobs carry the stored seal of the `new`. Before, both called `allocate_in_spaces` with the cost authority α of the evaluating process.*

A store without an allocator answers `Baseline`. Its job reads the config, makes no event and charges no phlo, and a `new` without plain binders in a space runs no job.

#### N11.9 The set

The set adds only its class key to the scan driver (`spaces/disciplines/set.rs:169-174`).
The class fire, RETIRE-CLASS and the membership test are the one implementation in `scan.rs` (rule R-2 of the P5 design).

```text
SET-KEY(p_1 … p_n):                          ▷ set.rs:189-222
  E ← a buffer with room for n encodings
  for each p_i:
    b_i ← bincode(sort(p_i))                  ▷ the host sorter, with no meter and no depth limit
    L ← L + 8 + |b_i|
  K ← a buffer of exactly L bytes
  return u64_be(n) ‖ u64_be(|b_1|) ‖ b_1 ‖ … ‖ u64_be(|b_n|) ‖ b_n   ▷ a length above u64::MAX gives Inconsistent
CLASS-KEY(payload) = Some(SET-KEY(payload))   ▷ a bag gives None and does no work
```

The driver computes class keys in three places (`spaces/disciplines/scan.rs:654-730`, `569-586`, `873-954`).
`class_of` keys each stored record, `retiring_of` keys the element that fires a waiter, and `retire_class` keys each stored member.
It compares two keys through `same_class`: their hashes first, and the full keys only when the hashes are equal (`spaces/disciplines/scan.rs:958-968`).
The membership test reads each candidate once, so the driver keeps no ordered map of classes.

A set stores every record ([decision 89](decision-register.md#decision-89)).
The set key sorts each element of the payload as the host sorts it, with no meter and no depth limit.
So each class operation computes the key of each member that it reaches (rule ST-10).

![The set, as an activity diagram. A receive takes the first record in its pick order whose payload its pattern binds, and it checks its guard once, on the first member of its class in the order of DR-75; a refusal parks the receive. A receive that peeks fires on the record alone, and RESTORE-SCAN then sends the record again. A receive that does not peek collects the record and every stored member with an equal key, fires one consume over the data channel with the first member of the class, dispatches its result, and retires the other non-persistent members. A send fires the first waiter in its pick order that binds and admits its datum, and after a fire of a waiter that does not peek, RETIRE-CLASS stages one single-channel K_retire COMM for each stored non-persistent member of the class of the datum. A send without a waiter stores its datum.](diagrams/24-set-class-fire.svg)

*Figure N11.9. Source: [diagrams/24-set-class-fire.puml](diagrams/24-set-class-fire.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N11.10 The priority queue

`PriorityQueueDiscipline` keeps its records in levels and its waiters in lanes ([decision 38](decision-register.md#decision-38), `spaces/disciplines/priority_queue.rs:169-299`).
A record holds its level in the priority slot of its envelope, and a continuation holds its lane in its policy slot (`spaces/record.rs:740-1095`).
So the queue keeps no storage for each level (I-10). `lane_heads` builds the map of the heads of the levels or of the lanes in one pass over a side (`spaces/disciplines/priority_queue.rs:307-346`).

```text
PQ-OFFER(op, ord):                                     ▷ priority_queue.rs:794-864
  if open_plan(op) re-issues: return it                ▷ settle before the plan, one fire count (decision 49)
  ℓ ← the level of op.params.priority, or the unprioritized level
  if op is not at the FIFO place of the head of level ℓ: STORE; settle after; return   ▷ decision 43
  loop
    W ← the older of the heads of the lanes Level(ℓ) and Any that is not refused,
        whose pattern binds the datum and whose guard admits it    ▷ a refusal moves on (decision 38)
    if W = none: STORE; settle after; return
    fire W; Continue → loop; Done → settle after; Reissue → re-issue op with its order
PQ-RECEIVE(op, ord):                                   ▷ priority_queue.rs:870-998
  if open_plan(op) re-issues: return it
  L ← Level(p) for priority = p, else Any
  if op is not at the head of its lane L: PARK; settle after; return
  loop
    h ← the first level head that L sees and whose payload the pattern binds
    if h = none, or the guard refuses h: PARK; settle after; return   ▷ the guard is checked once (decision 38)
    fire on h; a peek of a non-persistent h stores h again at its order (Rule E)
    Continue → loop; Done → settle after; Reissue → re-issue op with its order
```

A fire can expose a pair, so the queue settles before and after each plan and in a settle job (`spaces/disciplines/priority_queue.rs:261-287`).
The settle runs on the settle loop of the stack.
Strict confluence fails for a priority queue (readiness review S4).
So `PriorityQueueView::next_fire` plans the fireable lane head with the least order (`spaces/disciplines/priority_queue.rs:942-1037`).
When that fire binds a stored record while a record is in flight, the settle lands the record in flight first (`spaces/settle.rs:406-411`).

The fire outcome decodes a fired continuation with `into_continuation`, which accepts the PQ policy slot and is strict on `Nil` for every other discipline (`spaces/record.rs:512-545`).
The send param and the query param `priority` take a `GInt` of at least 0, below the bound `priorities` when the space sets it.
A positional query part fails with `PositionalParamsUnsupported`.

![The priority queue, as an activity diagram. Every plan opens with open_plan, which runs the settle before the plan on the one fire count of the transaction. A send takes the level of its priority, or the unprioritized level, which comes after every priority level. A send that is not at the FIFO place of the head of its level stores its record at that place. Otherwise it offers the record to the heads of the lane of its level and of the unrestricted lane, the older head first, fires the first head that binds and admits the datum, and stores the record when each head refuses. A receive takes the lane of its priority, or the unrestricted lane, and parks at its place when it is not the head of its lane. A head waiter binds the first level head that its lane sees and whose payload its pattern binds, and a missing head or a guard refusal parks it. A fire of a peek stores a non-persistent record again at its order. After the plan the settle fires the oldest fireable lane head first.](diagrams/25-priority-queue-lanes.svg)

*Figure N11.10. Source: [diagrams/25-priority-queue-lanes.puml](diagrams/25-priority-queue-lanes.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

### N12. Wave W3 of P5: joins of one space

Wave W3 lets a receive join the collections of one native space ([decision 29](decision-register.md#decision-29)).
The [specification](specification.md#38-joins) states the rules JN-1 to JN-15, and this section explains how the code meets them.
The new module `spaces/join.rs` holds the [join engine](glossary.md#join-engine).
The drivers of N4 and N11 stay byte-identical for every collection without a join group.
The join engine runs every operation that a join can reach.

#### N12.1 The agent interface

Table N12.1 lists the new items of the agent interface.
A program never issues a settle job, and the reducer issues a join only through the receive hook.

*Table N12.1. The agent interface of the joins.*

| Item | Content |
|---|---|
| `JoinBind` (`spaces/agent.rs:261-270`) | The collection key, the channel as the program names it, the pattern, and the query of one bind. |
| `JoinOp` (`spaces/agent.rs:275-298`) | The space, the binds in bind order, the body, the arrow flags, the guard, the two authorities, and the carried orders of a re-issued persistent join. |
| `SpaceOp::Join` (`spaces/agent.rs:390-395`) | The fourth operation of a space job. |
| `SettleOp::cascade` (`spaces/agent.rs:336-351`) | The rest of a cascade, or `None` for the settle of one stack or priority-queue collection. |
| `CascadeState` (`spaces/agent.rs:320-329`) | The collections that can still owe a fire, the owed second sends in run order, and the operation to resume. |
| `PendingProduce` (`spaces/agent.rs:304-316`) | One owed second send: its collection, its record with the envelope, and its persistence. |
| `SpaceAgent::prepare_join` (`spaces/agent.rs:600-604`) | Stages a join: the classification, the scope, and the engine. |

The receive hook routes a receive with two or more binds on one native space to `SpaceOp::Join` (`reified/reducer_hooks.rs:1511-1548`).
Since P8 step 3, a join whose binds all route to one user agent becomes the translation T_recv (`reified/reducer_hooks.rs:1550-1570`).
Any other mix of routes fails with `CrossSpaceJoin`.

#### N12.2 Classification and the scope

A collection operation opens one transaction over its own collections and reads the config once.
A join opens it with `begin_join`, over the distinct collections of its binds (`spaces/generic.rs:3578-3607`).
`prepare_collection_op` then lets `classify` decide the route (`spaces/generic.rs:3042-3067`, `spaces/join.rs:323-346`).

A discipline with the [engine route](glossary.md#engine-route) sends each of its operations to the join engine ([decision 142](decision-register.md#decision-142)).
Without the engine route, an operation that no join reaches keeps the driver of its collection.
The classification of such an operation reads only the join groups of the data channel.
So such an operation stages what it staged before the join engine, and the queue parity golden does not change.

```text
CLASSIFY(op):                                    ▷ join.rs, classify
  if the discipline sets ENGINE_ROUTE: return JOIN-SCOPE(op)   ▷ decision 142
  if op is a JoinOp or a settle job with a cascade: return JOIN-SCOPE(op)
  match the join groups of D(op.key):
    []                         → Single
    [g]                        → Single when g = [D(op.key)], else JOIN-SCOPE(op)
    two or more groups         → JOIN-SCOPE(op)
JOIN-SCOPE(op):                                  ▷ join.rs, join_scope
  VALIDATE(op)                                   ▷ the key and the query of each bind, before any staging
  own ← the distinct collections of op, in canonical group order
  todo ← own, with the seeds and the pending keys of a settle job
  while todo ≠ ∅:
    c ← the least key of todo; remove c from todo
    for each join group g of D(c), for each channel ch of g:
      require ch = D(sid, k) for a key k of this space, else Inconsistent
      add k to todo unless the closure holds it
    add c to the closure
  keys ← [C(sid), S(sid)] ++ [S(sid, k), D(sid, k) for each k of the closure, ascending]
  return the scope: the closure, own, the group order, and keys
```

`VALIDATE` checks the key of each bind with the outer store and the query of each bind with the discipline (`spaces/join.rs:354-404`).
A join with fewer than two binds, or a join that both persists and peeks, is `Inconsistent`, because the reducer never builds one.
`prepare_collection_op` then takes phase B over the keys of the operation and of the scope, in one sorted call ([decision 94](decision-register.md#decision-94)).

Four facts make this "plan, then lock" step sound:

1. **Coverage.** Every channel that the transaction stages on is a lock key. A fire, a lift, a retire and a second send act on collections of the closure, and each touch bumps a counter of the closure.
2. **Stability.** The phase A lock on `C(sid)` blocks every other transaction of the space between the scope read and the phase B lock ([decision 94](decision-register.md#decision-94)).
3. **Safety.** If the premise of fact 2 failed, a staging outside the lock keys would fail with `UnlockedChannel`, which is deterministic.
4. **One escalation.** The closure is complete, so the transaction takes phase B once.

The constant `Discipline::ENGINE_ROUTE` gives the engine route, and its default is `false` (`spaces/generic.rs:605`).
A discipline that sets it gets the route `Join` for each produce, each consume and each settle job.
The join engine then stages each operation, so such a kind writes the steps of its window and no plan of its own.
`classify` has no branch on the mode of the store, so play, rigged replay, and reporting take the same route.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay takes the route of play. Before, native replay took it.*

No built-in discipline sets the constant, so decision 142 changes no route of a built-in family.
Without the constant, a discipline runs a `Single` operation in its own driver and a `Join` operation in the join engine.
VectorDB has this form: it writes `offer` and `receive` for its driver, and the steps of its window for the engine.
The engine route removes this double work for a new kind with the [query window](glossary.md#query-window).

#### N12.3 Windows and searches

Each discipline declares the shape of its windows with `Discipline::JOIN_WINDOW`, one of the five variants of `JoinWindow` (`spaces/generic.rs:503-521`, `spaces/generic.rs:593`).
Table N12.3 gives the window of the $`m`$ positions of a waiter on one collection.

*Table N12.3. The windows of the disciplines.*

| Shape | Disciplines | Window of $`m`$ positions on a collection |
|---|---|---|
| `Head` | queue, stack, cell | The first $`m`$ entries of the head order of the records ([decision 11](decision-register.md#decision-11)). |
| `Lanes` | priority queue | For each level, the first $`m`$ records of the level that the lane of the position sees ([decision 38](decision-register.md#decision-38)). |
| `Scan` | bag | Every stored record, in the pick order of the operation when the group names the collection once and the discipline picks at random, and in the canonical order of DR-75 otherwise ([decision 102](decision-register.md#decision-102)). |
| `Classes` | set | Every record, as `Scan`. A position claims the whole class of the record that it binds. |
| `Query` | VectorDB | For each position, the records that the query of its bind makes eligible, in the selection order of the query. A position without a query sees every record, as `Scan` ([decision 138](decision-register.md#decision-138)). |

`JoinWindow` is a closed enum, so a new window needs an edit of the join engine ([decision 128](decision-register.md#decision-128), [decision 138](decision-register.md#decision-138)).
A [space kind](glossary.md#space-kind) selects one of the five windows.
Section [N21.1](#n211-the-query-window) describes the steps of the window `Query`, which a kind writes for its own records.

An element in flight takes its place in the window of its collection.
A fresh element takes the place of a new entry, and a re-issued element takes the place of its carried order ([decision 43](decision-register.md#decision-43)).
A claim keeps the positions of one fire apart: a record claim names a record, and a class claim names a set class ([decision 28](decision-register.md#decision-28)).

```text
GREEDY(W):                                       ▷ join.rs, search (decision 37: no backtracking)
  σ ← []
  for each position i of W, in group order:
    σ[i] ← the first unclaimed entry of the window of coll(i) that the lane of i sees
           and that the pattern of i binds; none → return none
    claim σ[i]
  return σ if the guard of W admits the values of σ in bind order, else none
SEARCH-PRODUCE(W, x):                            ▷ join.rs, search_produce (decision 28)
  require W is the head waiter of each head-only collection of its group
  for each position p on the collection of x, in group order, where x enters the window:
    if the pattern of p binds x:
      σ ← GREEDY(W) with σ[p] fixed to x and claimed
      if σ ≠ none: return (p, σ)
  return none
```

`admits_all` checks the guard once, over the bound values in bind order (`spaces/matching.rs:63-69`).
The produce-side search tries every position of the datum, so a send fires whenever greedy on the state with the datum stored would fire (`join_produce_search_agrees_with_head`).
`join_produce_search_agrees_with_head` is a theorem of the search before decision 118.
The GREEDY part of `prop_join_produce_search_agrees_with_head` runs for a non-persistent x only, and the allowed set checks a persistent x.
Neither search meters its reads ([decision 89](decision-register.md#decision-89)).

#### N12.4 The transaction

`run_join` runs the engine in one plan of the transaction (`spaces/join.rs:537-653`).
`Engine::run` follows RUN-JOIN (`spaces/join.rs:2574-2660`).
Figure N12.4 shows one transaction, from the classification to the commit.

```text
RUN-JOIN(op, scope):                             ▷ join.rs, Engine::run
  for each own collection c, in group order: TOUCH(c)        ▷ one bump each (decision 31)
  ords[c] ← the bump of c, or the carried order of c          ▷ decision 43; 0 for a bag or a set
  if op is a settle job:                         ▷ it has no plan: its drain is its settle before the plan
    work ← its pending second sends, the first one on top     ▷ before any fire, so a stop carries them again
    mark every collection of the scope dirty
    DRAIN-AND-CASCADE(); return COMMIT()
  if CASCADES: mark every collection dirty; DRAIN-AND-CASCADE()   ▷ the settle before the plan
  if stopped: return COMMIT()                    ▷ the operation re-issues as the program issued it
  mark every collection clean
  if fired ≥ FIRE_ROUND_CAP: stop; return COMMIT()   ▷ the plan opens below the cap (decision 49)
  match op:
    Produce        → OFFER(its datum)            ▷ join.rs, offer
    Consume, Join  → RECEIVE(its waiter)         ▷ join.rs, receive
  DRAIN-AND-CASCADE()
  return COMMIT()
CASCADES ≡ JOIN_WINDOW ∈ {Head, Lanes, Classes}   ▷ decision 50 adds the set
TOUCH(c):                                        ▷ join.rs, Engine::touch
  if the discipline has a counter and c is not bumped yet: bump S(sid, c) once, before its first staging
```

OFFER offers the element in flight to the waiters of its collection, in the order of the source (`spaces/join.rs:3753-3963`).
A head that refuses stores the element, and on the other shapes a refusal moves on to the next waiter.
RECEIVE parks the waiter at its places, unless it is the head of each head-only collection and its search and guard pass (`spaces/join.rs:4099-4345`).
A receive with one bind on a set keeps its class fire over $`[D]`$.
A join with two or more binds fires one consume over its group.
PARK checks the capacity of each cell collection before it stages anything (`spaces/join.rs:4518-4549`).

![Activity diagram of one transaction of the join engine. PREPARE begins over the own collections of the operation and reads the config once. CLASSIFY sends an operation that no join reaches to the driver of its collection. Otherwise JOIN-SCOPE checks each bind and closes the collections under their join groups, and the transaction takes phase B over the lock keys of the scope. RUN-JOIN bumps each own collection once and takes the orders, or the carried orders of decision 43. A settle job puts its pending second sends on the work stack and marks every collection dirty. Another operation runs the settle before the plan when its discipline cascades, which is the queue, the stack, the cell, the priority queue and the set, and not the bag. A stopped transaction or a full fire count commits and re-issues the operation. Otherwise the plan offers the datum or receives the waiter, with the windows, the greedy search and one guard check, and a peek fire pushes its second sends. DRAIN-AND-CASCADE then loops while a second send is owed or a waiter of a dirty collection can fire: a full count stops it and carries the rest, a second send is popped and offered in receipt order with its own identity, and otherwise NEXT-FIRE picks the head, the oldest lane head or the first set waiter of the least dirty collection, and LIFT-AND-REOFFER lifts the first non-persistent bound record with K_lift, keyed by the counter and the step or by the source hash on a set, offers it to the waiter, and retires the bound set classes. COMMIT re-issues one settle job with the pending sends, the dirty seeds and the resume when the transaction stopped with owed work, and otherwise re-issues the operation only when its element is still in flight.](diagrams/26-join-engine.svg)

*Figure N12.4. Source: [diagrams/26-join-engine.puml](diagrams/26-join-engine.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N12.5 Rule E in joins: the second sends

A peek fire removes each non-persistent stored record that it binds, as a host COMM does ([decision 45](decision-register.md#decision-45)).
The same transaction sends each such record again through OFFER, with its identity and its seal (`spaces/join.rs:3643-3686`).

```text
PUSH-SECOND-SENDS(σ, x at p?):                   ▷ join.rs, second_sends; the results in receipt order
  for i from n − 1 down to 0:
    if i = p:  if x is in flight: push (coll(i), x.record, x.persist, own = x.own)   ▷ decision 30
    else if σ[i] is not persistent: push (coll(i), the record of σ[i], false, own = false)
  ▷ the stack is LIFO, so the pops run in receipt order, the order of the host's produce_peeks
```

The element in flight is offered again also when it is persistent, as `offer_head` does ([decision 30](decision-register.md#decision-30)).
A persistent stored record that the cascade offers again without a lift is not in flight, so it stays stored and is not pushed.
A second send charges as the host restore of a peeked datum ([CA4](#ca4-cost-mapping)), and it bumps no counter again.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a second send keeps the seal of its record and charges as a host restore. Before, it registered the authority of its record (`Introduction::for_record`).*

#### N12.6 The cascade

A fire can make another waiter of the scope fireable ([decision 50](decision-register.md#decision-50)).
A head-only collection can get a new head, or a set class can move to a new place.
DRAIN-AND-CASCADE fires each such waiter in the same transaction (`spaces/join.rs:4641-4674`).

```text
DRAIN-AND-CASCADE():                             ▷ join.rs, drain_and_cascade
  loop
    if stopped: return
    if work ≠ []:
      if fired ≥ FIRE_ROUND_CAP: stop; return    ▷ carry the work, as RESTORE-SCAN does
      OFFER(pop(work)); continue
    if not CASCADES: return                      ▷ the bag: a removal exposes nothing
    F ← NEXT-FIRE(); if F = none: return
    if fired ≥ FIRE_ROUND_CAP: stop; return
    LIFT-AND-REOFFER(F)
NEXT-FIRE():                                     ▷ join.rs, next_fire
  for each dirty collection c, in ascending key order:
    for each waiter W in the cascade order of c:   ▷ the head, the lane heads oldest first, or the
                                                   ▷ DR-75 order of the union of the groups of c
      if W is at the head of each head-only collection of its group and GREEDY(W) = σ ≠ none:
        return (W, σ)
  return none
LIFT-AND-REOFFER(W, σ):                          ▷ join.rs, lift_and_reoffer
  v ← the least position with a non-persistent record in σ, else position 0
  TOUCH each collection of the group of W
  if σ[v] is not persistent:
    K ← lift_continuation(the bump of coll(v), fired)      when the discipline has a counter
        retire_continuation(the source hash of σ[v])       on a set (decision 50)
    stage the K_lift COMM that removes σ[v]       ▷ never dispatched; later indices of coll(v) shift down by one
  stage the produce-side fire of W with σ[v] in flight, with its identity and its seal
  if W peeks: PUSH-SECOND-SENDS(σ, σ[v] at v)     ▷ σ[v] is in flight only when it was lifted
  else: RETIRE-SET-BINDS(σ, σ[v])                 ▷ the re-offered record is the element (decision 50)
  if the fire count says Reissue(cause): stop with cause   ▷ a stored divergent pair (A10)
```

A collection with a counter keys `K_lift` by the counter value of the transaction and the step, as the settle of a stack does (`spaces/join.rs:4963-5005`).
A set has no counter, so its `K_lift` is keyed by the source hash of the lifted record, as `K_retire` is.
So every lift of a set has an identity of its own, also when a re-issue repeats the random state and the step.

The cascade ends, because every step lowers the measure

```math
\mu = \left(\, w_{np},\ r_{np} + q,\ q \,\right)
```

in lexicographic order, or stops the transaction.
Here $`w_{np}`$ counts the non-persistent waiters, $`r_{np}`$ counts the non-persistent records, and $`q`$ counts the owed second sends, the elements in flight included.

- A peek fire spends its waiter, because no receive both peeks and persists.
- A fire of a non-persistent waiter removes the waiter.
- A fire of a persistent waiter spends its non-persistent element. With a persistent element, the pair is divergent, and the transaction stops.
- A second send that is stored lowers $`q`$, and a `K_retire` lowers $`r_{np}`$.

For a queue, a stack, or a cell, two distinct fireable waiters have disjoint collection sets, because each is the head of all its collections.
So their fires commute (`cascade_order_independent`).
Strict confluence fails for a priority queue, which has two lanes for each collection, and for a set, which has many waiters for each collection.
So NEXT-FIRE fixes an order: the oldest lane head of a priority queue, and the DR-75 order of the union for a set.

RETIRE-SET-BINDS runs after every fire of a waiter that does not peek, on the consume side, on the produce side, and in the cascade (`spaces/join.rs:2170-2203`).
It retires the other non-persistent stored members of each bound set class with single-channel `K_retire` COMMs, in canonical order.
A peek retires nothing, and a bag has no classes, so the step does nothing there.

#### N12.7 Stop, re-issue and the settle job

`commit` decides the re-issue of the transaction (`spaces/join.rs:5007-5067`).
A divergent own element does not stop the transaction: the element stays in flight, and the drain fires the other owed pairs.
Only the fire cap and a stored divergent pair of the cascade stop a transaction.
A stored divergent pair then fires once in each settle job (A10).
The host also fires a persistent send and a persistent receive until the phlo runs out.

```text
COMMIT():                                        ▷ join.rs, commit
  for each work item r, in pop order:
    if r is the own element: the operation is in flight again
    else: pending ← pending ++ [r]
  owed ← pending ≠ [] or (CASCADES and some collection is dirty)
  resume ← the re-issue of op when its element is not settled, else none   ▷ decision 43 orders
  if not stopped, or not owed: re-issue resume                           ▷ none re-issues nothing
  else: re-issue Settle(key, channel, random state and stored seal of op,
                        cascade: {seeds: the dirty collections without key, pending, resume})
```

The settle job is an operation of its own, so its count starts at 0 ([decision 49](decision-register.md#decision-49)).
It loads its pending second sends before any fire, cascades over its scope, and re-issues `resume` when it completes.
A new stop in the job re-issues the next settle job, which carries the same `resume`.
One outcome holds one re-issue, so `resume` keeps the order: first the owed second sends, then the operation, which settles before its plan.

*Table N12.7. Decision 43 for the joins.*

| Element | Its order | Re-issue |
|---|---|---|
| A join waiter | One order for each distinct collection, from the bump of each collection in the first round, in the join slots | At the cap or at a divergent pair, `reissued_ords` gives one order for each bind, equal for repeated binds. Each round bumps every own counter again. |
| A produce or a consume on a joined collection | As in P4: `reissued_ord` | `reissued_operation` |
| An owed second send | The record keeps its envelope, so its order and its identity stay | Carried in `CascadeState::pending`, and it re-enters at its place |
| A bag or a set join | Every order is 0 | A persistent join carries the order 0 for each bind in `reissued_ords`, and the identity is stable |

#### N12.8 The record of a join waiter

A join waiter parks with version 2 of the continuation envelope, with one [join slot](glossary.md#join-slot) for each position of its group (`spaces/record.rs:1234-1239`).
A slot holds the order of the waiter in the collection of its position and the index of its bind.
It also holds the lane policy of a priority-queue bind.
The bind indices are a permutation of the binds.
So `restore_bind_order` puts the results of a fire, which follow the group order, back into the bind order of the receive (`spaces/record.rs:1382-1408`).

A waiter with one bind keeps the version 1 record, and the decoders of each version reject the other version.
After the commit, the outcome decodes the envelope of a fired join record once and moves its parts out of the record (`spaces/record.rs:1341-1376`, `spaces/generic.rs:2944-2960`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): no charge of the engine prepays the unwrap. Before, the text stated that the engine prepaid the unwrap of a fired join record at staging.*

![The space records as a component diagram, from left to right. The record tag is a GByteArray of four bytes: 0xE0, 0x52, the kind and the version, with the kinds D for a datum, K for a continuation, S for a counter and C for the config, version 1 for every record and version 2 for a join waiter. A datum record of version 1 on D(sid, k) holds the list of its tag, its order, its priority and its embedding as its first par, and then the payload of the send, while the random state and the seal stay outside the envelope, and a priority queue puts the level of the record in its priority slot. A counter on S(sid) or S(sid, k) holds the list of its tag and then the counter value, and the config on C(sid) holds the list of its tag and then the config map, so no space datum is a single number. A continuation of one bind of version 1 on [D(sid, k)] holds the list of its tag, its order, its policy and the body, with the policy Nil or the lane of a priority queue. A continuation of a join of version 2 on its canonical group holds the list of its tag, the list of its slots and the body, where the slot of the position i holds the order of the waiter in the collection of the position, the bind of the position in the receive, and the policy of the position, and the bind indices are a permutation. A fire of a join waiter gives its results in group order, and restore_bind_order puts the result of the position i at its bind, so the body binds its values in bind order. A note states that the decoders of each version compare the whole tag and are strict.](diagrams/11-record-envelope.svg)

*Figure N12.8. Source: [diagrams/11-record-envelope.puml](diagrams/11-record-envelope.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N12.9 Charges and reservations

[Decision 90](decision-register.md#decision-90) retired the legacy charges of Option P, and [decision 89](decision-register.md#decision-89) retired the reservations of the engine.
Each produce or consume row that the engine stages now charges as one host operation, and `FIRE_ROUND_CAP` bounds each transaction ([I-21](decision-register.md#i-21), [CA4](#ca4-cost-mapping)).
Table N12.9 gives the class of each staged row, which selects the host form of its charge (`RowClass`, `reified/charges.rs:65-86`).

*Table N12.9. The charge classes of the rows of the join engine.*

| Staged row | Class |
|---|---|
| The first own row of a program operation or of a settle job | `Host` |
| A `K_lift`, a `K_retire`, and a counter take or put of a touch | `Host` |
| A second send, a re-offer of a lifted record, and a land | `Restore` |
| A re-offer of a stored persistent record | `Reissue` |
| The first own row of a re-issued join, and each own row of a persistent element after its first fire | `Reissue` |
| The first own row of a re-issued non-persistent produce, and each own row of a non-persistent element after its first fire | `Restore` |

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): each row charges in the host form of its class. Before, each staged operation charged its COMMs and its stored bytes through the observer calls of its host operation. The table gave the authority that each staged operation registered.*

#### N12.10 Merges

Every join transaction bumps the counter of each own collection and of each collection that it stages on.
So two branches that change one ordered collection race on its counter under check #1, also when a cascade reaches the collection through a join.

A collection that a transaction only reads is read through a join entry. If that entry is in the pre-state, check #3 flags every produce on its channels.
A persisted join waiter makes every later produce on its channels conflict with every other branch under check #3, as a host join does.
Counter channels have no joins, so their produces are not flagged.
Bag and set joins have no counters, so check #2 and check #3 order them, exactly as host joins.

Only the join of a program parks a waiter on two or more channels.
`K_lift`, `K_retire` and the counter takes are single-channel consumes that always fire, and second sends, re-offers and counter puts are produces (I-16).
A fire removes the join entries of its group when no waiter of the group is left.

#### N12.11 The seam of a store

The engine reaches the discipline, the windows and the records of a store through the trait `JoinSource` (`spaces/join.rs:897-1202`).
`KeyedSource` implements it for the keyed stores HashMap, Array and Vector (`spaces/join.rs:1494-2162`).
Its cascade order for a set merges the canonical orders of the groups of a collection by source hash (`spaces/join.rs:1810-1877`).
Its offer order for a bag, a set or a VectorDB collection starts from the same merge.
A discipline that picks at random then takes the pick order of the produce ([decision 102](decision-register.md#decision-102)).

The keyed source holds the records and the waiters of a collection on one data channel.
The PathMap store keeps its waiters and markers on index channels and its records on data channels.
So the seam also covers each place where the engine touches the records of a store (joins plan section 9).
Table N12.11 lists these methods.
`KeyedSource` implements each method with the code that the engine ran at that place before the seam existed.

*Table N12.11. The record methods of `JoinSource`.*

| Method | What the engine asks | Keyed source |
|---|---|---|
| `stored_entry` | the payload, the persistence and the claim of a stored entry of a window | the record of the data channel |
| `members` | the stored entries that a single-bind class fire visits, in canonical order | the canonical order of DR-75 |
| `home` | the channel of the produce identity of an element | the data channel |
| `stored_element` | the element that the cascade lifts or offers again, and the record that the lift removes | the stored record |
| `second_send` | the second send of Rule E for a stored entry that a peek fire binds | the removed record, offered on its collection |
| `incoming_source`, `incoming_record` | the identity and the data of the incoming side of a fire | the element |
| `enters`, `incoming_payload` | the windows that an element enters, and its payload there | its own collection and payload |
| `held`, `land` | the count of the capacity check, and the store of an element | the records of the data channel, and one produce |
| `before_fire`, `retire_spent` | what a fire spends, and the retirement after a fire that does not peek | the class claims, and RETIRE-SET-BINDS |
| `refusal_blocks` | whether a refusal by a waiter of an offer stores the element | true for a head-only collection |
| `shares_counter`, `finish` | one counter for all collections, and the last staging before the commit | false, and nothing |

Work items, elements in flight and pending second sends carry `restore`, the depth of the PathMap marker that a peek COMM removed.
A keyed source always carries `None`.
Each window also receives the pending second sends, and a keyed source ignores them.
The outer store chooses the source: `OuterStore::classify` and `OuterStore::run_join` use the keyed functions unless a store overrides them (`spaces/generic.rs:335-352`).
[Decision 94](decision-register.md#decision-94) retired `ALWAYS_ESCALATES`, so phase B of every join covers the lock keys of its scope.
The PathMap source of Phase 2 implements the same methods with the plans of N13 ([decision 51](decision-register.md#decision-51)).

The seam leaves the keyed engine unchanged.
The unit test `space_record_waiter_policy_keeps_the_size_of_a_level` pins the sizes of the types `WaiterPolicy` and `JoinSlot`.
[Decision 125](decision-register.md#decision-125) retired the differential test of the seam, because its golden predates [decision 118](decision-register.md#decision-118).

### N13. Wave W3 of P5: the PathMap engine

The [PathMap delivery](pathmap-prefix-delivery.md) explains the PathMap store in full, and the [specification](specification.md#26-the-pathmap-store) states its rules PS-1 to PS-10.
Phase 1 of wave W3 adds three modules. Phase 2 runs their plans on the join engine of N12 and registers the PathMap families ([decision 51](decision-register.md#decision-51)).
Phase 2 adds the fourth module of Table N13, the [prefix source](glossary.md#prefix-source), and the joins over prefixes of wave W4.

*Table N13. The modules of the PathMap engine.*

| Module | Content |
|---|---|
| `spaces/outer/pathmap.rs` | `PathMapOuter`: the key check with the path rules, the data channel of a path, the index channel of a prefix, and the token. |
| `spaces/pathmap/markers.rs` | The marker record, its random state, the vehicle, and their strict decoders. |
| `spaces/pathmap/delivery.rs` | The pure plans over a staged view: CONSUME-CANDIDATES, PRODUCE-WAITERS, REROOT, STORE-MARKERS, RETIRE-PLAN, and the head and scan orders on prefixes. |
| `spaces/pathmap/join.rs` | `PrefixSource`, the store seam `JoinSource` of a PathMap space (Phase 2). PREFIX-SCOPE gives the own prefixes of an operation, the closure of their join groups and of the stored datums, and the lock keys. The windows, the vehicles, the second sends, RETIRE-PLAN at each fire site and FINISH run there. |

The PATHMAP-ENGINE batch took five design choices within the recorded decisions:

1. **D-1: the peek of Rule E.** A peek COMM removes only the marker of its prefix. The second send offers the datum most specific first, and it spends the datum or restores the marker.
2. **D-2: the order.** An ordered discipline takes the value of the token as its order. A bag or a set takes the order 0, as on a HashMap store.
3. **D-3: the marker record.** The marker holds the tag of the kind I and the source hash of its datum. It also holds the suffix of the path under its prefix (rule PS-3).
4. **D-4: the vehicle.** The vehicle is the marker followed by the payload, and no store keeps it (rule PS-4).
5. **D-5: the keys.** `PathMapOuter::key` gives the path key, and a new space stages no record of the store, because the generic creation stages the token.

The choice D-1 keeps the second send of a peek exactly as the host's second send ([decision 45](decision-register.md#decision-45)).
The other reading, a peek that retires the record and the markers itself, would mark records of the pre-state as consumed.
It would also change shared index channels without a bump of the token.

Phase 2 connects the plans to the join engine through the record seams of N12.11.
The hooks `classify` and `run_join` of `PathMapOuter` send every PathMap operation to the engine, also a single-bind one.
The scope key of a prefix $`q`$ is `[0x49] ‖ prefix_key(q)`, so no scope key of a PathMap space is equal to a keyed collection key.
A receive with two or more binds on prefixes of one space is a join over prefixes (wave W4).
Its group order is ascending by the hash of each index channel $`I(q_i)`$, then by bind index.
The [PathMap delivery](pathmap-prefix-delivery.md#510-the-prefix-source-on-the-join-engine) gives each method of the source with its pseudocode.

Phase 2 took three more design choices within the recorded decisions:

6. **D-6: the marker seal.** Every marker of a datum $`d`$ carries the seal of the record of $`d`$ on $`D(p)`$ (rule PS-3).
   One function, `marker_seal`, gives it to STORE-MARKERS and to the restore of a marker (`spaces/pathmap/markers.rs:110-117`).
   So a restored marker has the bytes and the produce identity of the removed marker.
   This holds also when the record carries no seal or an empty one.

   *Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a marker carries the seal of the record. Before, it carried the cost authority of the record, which `marker_authority` gave.*

7. **D-7: a fire cap that leaves a marker owed** (open item O-2 of the seam arbitration).
   FINISH stores again each marker that the capped transaction still owes, before its commit.
   The settle job carries only the offer of the datum, with its depth in `restore` (rule PS-8).
   When another job of the deploy spends the datum first, the offer meets no waiter and stores nothing.
   So no job sees a stored datum without one of its markers.
8. **D-8: the full closure.** When a prefix of the scope holds a marker, PREFIX-SCOPE reads the root $`I(\varepsilon)`$ and adds each prefix of each stored datum.
   So the work of an operation grows with the number of datums of the space.
   Every space transaction already locks `C(sid)`, so the jobs of one space run one at a time ([decision 94](decision-register.md#decision-94)).
   The wider scope removes no parallel work.

The choice D-7 keeps the marker invariant at every commit.
The other reading of O-2, a settle job that restores the marker, would leave the invariant broken between two commits.
Each other job of the deploy could then read a datum without one of its markers.

### N14. Decision 47: spaces in native execution

On `ca-canary`, spaces run in play, in rigged replay, and in reporting, and no mechanism of decision 47 exists ([decision 156](decision-register.md#decision-156)).
The rigged log of a block orders the space transactions in replay ([CA2](#ca2-rigged-replay-order)).
Lemmas L1 to L10 show that rigged replay reproduces play ([CA3](#ca3-correctness-of-the-rigged-replay-order)).
Section [N6](#n6-scheduling) describes how a job of rigged replay parks on a ticket and resumes.

*The rest of this section is history of the old base. It does not hold on `ca-canary`, because `ca-canary` has no native execution, no journal rows, and no native backend ([decision 156](decision-register.md#decision-156)).*

Protocol version 6 of `feature/cost-accounted-rho` runs user deploys in native execution ([specification, section 8](specification.md#8-play-and-rigged-replay)).
[Native play](glossary.md#native-play) records a [journal row](glossary.md#journal-row) for each RSpace operation, and [native replay](glossary.md#native-replay) checks each operation against its row.
[Decision 46](decision-register.md#decision-46) made a space deploy fail in both modes, and [decision 47](decision-register.md#decision-47) runs spaces in both modes.
This section records the retirement of the metered view, and it describes the [native backend](glossary.md#native-backend), the wiring, and the argument that native replay always ends.
The [dossier](verification.md#13-decision-47-spaces-in-native-execution) gives the proofs, the models, the tests and the measurements.

The change edits one file of the accounting module: the accessor `space_store`, which decision 47 approves as the only exception to [M-3](decision-register.md#m-3).
Everything else is in the campaign files, the one-line `mod space;` of `native_session.rs`, and the bind call of `rho_runtime.rs`.

#### N14.1 The metered view

[Decision 89](decision-register.md#decision-89) retired the metered view reads of [decision 47](decision-register.md#decision-47), because the base removed its host-work metering (DR-131).
A transaction now reads through the store of its host (`TxnStore`), and a read charges nothing (rule NE-2).

#### N14.2 The native backend

`NativeSpaceHost` (`96e0edbd7:rspace++/src/rspace/replay_rspace/native_session/space.rs:236-376`) implements `SpaceTxnHost` over a native replay session.
Its module is a child of `native_session.rs`, so it sees the private items of the session, as `space_replay.rs` sees those of `ReplayRSpace` ([M-4](decision-register.md#m-4)).
The host holds four parts: the owner of the session, a projection to the session, the authority resolver of the accessor, and the installed channels.
It reads the installed channels once, at creation, so the guard of installed channels holds in native replay as in play.

`begin_phase_a` (`native_session/space.rs`) takes the stripes of phase A with no charge, as play takes them ([decision 94](decision-register.md#decision-94)).
It then opens a `HostTxn` in the mode `NativeReplay`, so staging is the staging of play.
The difference is at commit: each staged operation meets its journal row through the [ticket](glossary.md#ticket) protocol of the session (`apply_op`, `96e0edbd7:rspace++/src/rspace/replay_rspace/native_session/space.rs:658-728`).

```text
NATIVE-APPLY-OP(store, op, observe, reads, events):  ▷ native_session/space.rs, apply_op
    require the session is open, and take its gate for reading   ▷ at a boundary: mismatch
    result ← NATIVE-OPERATION(op)
    return result

NATIVE-OPERATION(op):                        ▷ apply_produce and apply_consume
    op ← the commit checks of play on op     ▷ S5.2
    observe.before_observe(source)           ▷ registers the authority of the operation
    α ← the authority of source, from the resolver of the accessor
    ticket ← epoch.begin_operation(source)   ▷ a row that is not ready: mismatch
    ticket.authenticate_footprint(channels, joins)   ▷ a consume passes no joins
    o ← ticket.outcome()
    require o fits the staged kind           ▷ store or park: Stored or DeniedIntroduction
                                             ▷ fire: Matched, DeniedIntroduction or DeniedComm
    d ← the observe_produce or observe_consume call of play, with α
    if o = DeniedIntroduction: require d = Denied, and return PUBLISH-DENIAL(ticket, o)
    require d = Granted
    if op fires:
        d ← ticket.observe_comm(comm, continuation, candidates)   ▷ the base checks the COMM source first
        if o = DeniedComm: require d = Denied, and return PUBLISH-DENIAL(ticket, o)
        require d = Granted
    if op is a produce: prepare its produce counter
    completion ← ticket.prepare(Stored or Matched)
    under one publication guard:
        apply the effects of play            ▷ the store steps of operations.rs
        publish the counter of a produce, then publish the completion
    append the IO event and, for a fire, the COMM to events, in the order of play
    return the receipt of play

PUBLISH-DENIAL(ticket, o):                   ▷ publish_denial
    publish ticket.prepare(o) under a publication guard
    fail with OutOfPhlogistons               ▷ operations 0 to i - 1 stay applied (decision 19, D6)
```

Each `require` fails with a mismatch in the class of the mismatch of the session: `SpaceTxnError::Host` with an `InterpreterError`.
So a failed space operation fails the certification as a failed host operation does, and decision 47 adds no error variant.
The session logs no event, as for host operations, and the backend gives the events of play only to the event correlation of the commit.
A space operation meters only its COMMs and the bytes that it stores, through the observations of its ticket ([decision 89](decision-register.md#decision-89)).

`sweep_volatile` (`96e0edbd7:rspace++/src/rspace/replay_rspace/native_session/space.rs:480-545`) and `root_leaf_record_count` (`96e0edbd7:rspace++/src/rspace/replay_rspace/native_session/space.rs:466-472`) make the steps of the replay backend over the session store and the session history.
Phase P7 enables the temp and seq qualifiers, so P7 runs the sweep of native replay for the first time.

#### N14.3 The wiring

*Table N14.2. The wiring of decision 47.*

| Step | Code | Rule |
|---|---|---|
| W1, the accessor | `96e0edbd7:rholang/src/rust/interpreter/accounting/native_runtime/checked_operations/trace/replay/session/execution.rs:59-87` | `Session::space_store` returns a `ParSpaceStore` over `NativeSpaceHost`. Its resolver asks the budget for the introduction authority, as `NativeExecution` does for a host operation. |
| W2, the bound state | `96e0edbd7:rholang/src/rust/interpreter/reified/runtime.rs:63-68`, `96e0edbd7:rholang/src/rust/interpreter/reified/runtime.rs:243-260` | The mode `NativeReplay` holds a slot that the environment binds once, with the store and the budget. An unbound slot fails with `RuntimeUnavailable`. |
| W3, the bind call | `96e0edbd7:rholang/src/rust/interpreter/rho_runtime.rs:2342-2375` | `create_native_replay_env` binds the runtime right after it builds the session. |
| N1, native play | `96e0edbd7:rholang/src/rust/interpreter/reified/runtime.rs:181-192` | `ReifiedRuntime::host` no longer fails for a native budget. The commit history holds the guard of decision 46. |

[Table N6.1](#n6-scheduling) gives the three modes of the runtime.
`NativeReplayEnvironment::restore` keeps the same store across evaluations, so `begin_evaluation_scope` forwards to the bound store (FR-5').
The test `space_native_scope_reset_after_restore` checks the reset.
The observer path of a replay directive does not change ([decision 19](decision-register.md#decision-19), D4).
`replay_operation_directive` returns `Ok(None)` by default (`96e0edbd7:rspace++/src/rspace/rspace_interface.rs:72`), and no production observer overrides it.
If a directive appears, `reject_directive` in `space_replay.rs` fails closed with `NativeReplayDirectiveUnsupported`.

#### N14.4 Why native replay ends

Two facts end every native replay of a space deploy: the order of the space transactions, and the stall rule of the base ([decision 124](decision-register.md#decision-124)).

**An honest journal.** Assume that the journal is the journal of native play.

1. Every row of a space transaction names the counter channel `S(sid)` of its space in its footprint ([decision 92](decision-register.md#decision-92)). The predecessor rule of the base therefore replays the transactions of one space in play order.
2. Each predecessor of a space row is one of three rows:
   - an earlier operation of the same transaction, which `apply_op` published before the next operation began
   - a row of an earlier transaction of the same space
   - the first-round row of a retry link ([decision 43](decision-register.md#decision-43)), which also belongs to an earlier transaction of that space
3. Before its first operation, a transaction checks the readiness of its first row (`check_ready`). A transaction that is not ready commits nothing, releases its stripes, waits as a counted waiter, and stages again.
4. A later row that is not ready fails closed at its commit. A host operation waits for the readiness of its row before it takes stripes, and a space transaction waits only when it holds no stripe.

No operation therefore holds a stripe while it waits, so no cycle of waits can form [[CES71](#ref-ces71)].
[Decision 90](decision-register.md#decision-90) retired the scheduler keys of DR-78 and DR-79.

**A forged journal.** A forged journal can add a channel to the footprint of a space row.
The journal check derives the predecessors of each row from the footprints, so it accepts the forgery when the forger derives the predecessors again.
A later host row that touches the added channel then waits for the space row.
The space row fails closed at its footprint check (rule [NE-4](specification.md#8-play-and-rigged-replay)).
A failed operation that only drops its ticket returns the row to the available state, and the host row then waits forever.

The stall rule removes this case.
A failed operation ends with its own error, and a waiter of its row parks as a counted waiter of the base stall rule.
A forged record then ends the replay with `Incomplete` or `Stalled`.
Before [decision 124](decision-register.md#decision-124), the epoch closure ended the waiters.
Before the closure, the forged-journal probe found 64 hangs among 109 forgeries of a space row ([dossier 13.7](verification.md#137-the-forged-journal-probe-and-the-epoch-closure)).
The host path of native replay has the same lost wake-up, and [finding F-47-4](https://github.com/F1R3FLY-io/f1r3node-rust/blob/96e0edbd7940b090855b2c53f3cec428d1e4ab66/docs/rspace/reified-rspaces/findings/native-execution-cost-accounting.md#6-f-47-4-a-failed-host-operation-leaves-its-waiters-waiting) records it for its owner.

`NativeReplay.tla` checks only `OutcomeSpec` now ([dossier 13.3](verification.md#133-tla-model-nativereplaytla)).
[Decision 90](decision-register.md#decision-90) disabled `ScheduleSpec` with its invariants `NoBlockedReadiness` and `NoDeadlock` and their controls, because DR-132 removed the scheduler that it models.
The `txn` scenarios of `formal/tlaplus/cost_accounted_rho/NativeReplayStall.tla` check the readiness wait of space transactions under the stall rule.

#### N14.5 Shapes

Every shape of a space operation is a sequence of staged produces and consumes, so each staged operation has one ticket.
Table N14.3 gives the tickets of each shape.

*Table N14.3. The tickets of each shape.*

| Shape | Staged operations | Tickets |
|---|---|---|
| Store (bag, set, cell, queue, stack, PQ, Array, Vector) | a produce on D | one `Stored` |
| Park | a consume on the group | one `Stored` |
| Fire, produce side | a produce with a fire | one `Matched` |
| Fire, consume side (one bind or a join) | a consume with a fire | one `Matched` |
| Counter bump ([M-1](decision-register.md#m-1), decisions 31 and 49) | the consume of the counter, the produce of the new value | `Matched`, `Stored` |
| Rule E store again ([decision 45](decision-register.md#decision-45)) | a produce with the identity of the record | one `Stored`, or `Matched` if it fires |
| Set class retirement, `K_retire`, `K_lift` | a consume with a fire | one `Matched` |
| `K_retire` over `[D]` for each other non-persistent member | one consume over `[D]` | one `Matched` |
| PathMap delivery | a produce of the vehicle on I(q) with a fire | one `Matched` |
| PathMap store | a produce on D(p), then one produce for each marker | one `Stored` each |
| PathMap token bump ([decision 51](decision-register.md#decision-51)) | a counter bump on S(sid) | `Matched`, `Stored` |
| Factory | the config on C(sid) (persistent), S(sid) = 0, the handle park on H(sid) (persistent) | three `Stored` |
| `read_config` | none: the job drops its transaction | none |
| Array or Vector allocation | the take of A(sid) as a fire, the put of A(sid) as a store | `Matched`, `Stored` |
| First operation on a collection | the take and put of S(sid), then the put of S(sid, k) | `Matched`, `Stored`, `Stored` |
| Persistent element offered again in flight ([decision 30](decision-register.md#decision-30), DV-3) | a produce with the same identity | one ticket with a retry link |
| Handle call | a host produce on H(sid) | a host row whose predecessor is the park of the factory |
| Settle job, or a re-issue at the cap (decisions 43 and 49) | a new job with its own rows | its own tickets |
| PathMap escalation | retired by [decision 94](decision-register.md#decision-94): one transaction with its phase B | none |

The suite `rholang/tests/reified_native_spaces.rs` runs these shapes through the full certification pipeline at the v6 limits ([dossier 13.6](verification.md#136-the-native-certification-suite)).
[Decision 89](decision-register.md#decision-89) retired the host-work limits, so no limit on `VerificationBytes` bounds a certified deploy.
The [measurement M-47-1](https://github.com/F1R3FLY-io/f1r3node-rust/blob/96e0edbd7940b090855b2c53f3cec428d1e4ab66/docs/rspace/reified-rspaces/findings/native-execution-cost-accounting.md#7-m-47-1-verification-bytes-of-native-replay) records the bound before that decision.

### N15. Phase P6: the VectorDB family

Phase P6 adds the families `hashmap:vectordb` and `vector:vectordb`.
A record of such a space can carry a vector, and a receive selects records by a similarity query ([specification, section 3.9](specification.md#39-vectordb)).
This section describes the exact numeric core, the records and the selection, the driver, the join engine, the factory, `rho:lang:vector`, and play and rigged replay.
Section [N16](#n16-phase-p6-the-chromadb-search-backend) describes the ChromaDB search backend.
The [dossier](verification.md#14-phase-p6-step-2-the-exact-numeric-core) gives the proofs, the models, the tests and the measurements, from section 14 on.

The design record is design v3 of the P6 refresh, which [decision 66](decision-register.md#decision-66) approves.
Every consensus decision of the family compares exact numbers ([decision 54](decision-register.md#decision-54)).
A float enters with its exact value, and a delivered value is one rounding of an exact value.

#### N15.1 The number model

The module `rholang/src/rust/interpreter/tensor/` holds the exact numeric core.
It has no dependency on a linear-algebra crate, and it computes with big integers and reduced rationals.
Figure N15.1 shows the path of a number from the input to a delivered value.

*Table N15.1. The exact numeric core.*

| Part | Code | Rule |
|---|---|---|
| Ingress | `number_of`, `tensor/num.rs:224-263` | `GInt`, `GBigInt` and `GBool` are dyadic numbers $`m \cdot 2^{0}`$. A `GDouble` or a `GFloat32` enters with the exact value of the float, also a dyadic number. A `GBigRat` or a `GFixedPoint` is a reduced rational, and it is dyadic when its denominator is a power of two. |
| Vectors | `vector_of`, `tensor/num.rs:291-321` | A vector is dyadic when every element is dyadic, and rational otherwise. Its length must be the dimension of the space. |
| Kernels | `dot`, `distance2` and `manhattan`, `tensor/exact.rs:241-314` | A dyadic kernel sums integers at one common exponent. A rational kernel sums reduced rationals. No partial sum is rounded. |
| Scores | `score`, `tensor/exact.rs:386-416` | The score of a record keeps exact values: the dot product and the squared norm for `cosine`, the exact distance for `euclidean` (squared) and `manhattan`, and counts for `hamming` and `jaccard`. |
| Order | `better`, `tensor/exact.rs:426-465` | Two scores compare exactly. `cosine` compares squared forms after the signs. |
| Bounds | `within`, `tensor/exact.rs:469-513` | `threshold` and `radius` compare exactly with the score. |
| Delivery | `delivered`, `tensor/exact.rs:517-536` | A delivered value is $`\mathrm{RN}_{53}`$ of an exact value: the `f64` nearest to it, with ties to even. |
| Roots | `sqrt_to_f64`, `tensor/num.rs:441-466` | $`\mathrm{RN}_{53}(\sqrt{x})`$ from an exact integer square root of a scaled numerator, with no loop. |

The cosine order needs no square root.
For a query $`q`$ and two records $`e`$ and $`e'`$, let $`u = q \cdot e`$ and $`v = q \cdot e'`$.
When $`u`$ and $`v`$ have one sign, the order of the cosines is the order of these exact products, reversed for negative signs:

```math
\frac{u}{\lVert q \rVert \, \lVert e \rVert} \;\le\; \frac{v}{\lVert q \rVert \, \lVert e' \rVert}
\quad\Longleftrightarrow\quad
u^{2} \, \lVert e' \rVert^{2} \;\le\; v^{2} \, \lVert e \rVert^{2} \qquad (u, v \ge 0)
```

The Rocq theorem `cosine_order_squared_form` of `Similarity.v` proves this form.
A delivered cosine is the one rounding of the exact root, with the sign of $`u`$:

```math
\cos(q, e) \;=\; \operatorname{sign}(u) \, \sqrt{\frac{u^{2}}{\lVert q \rVert^{2} \, \lVert e \rVert^{2}}}
```

The number model meters nothing ([decision 89](decision-register.md#decision-89)).
A space operation charges only its COMMs and the bytes that it stores.

![Activity diagram of the number model. INGRESS turns a numeric Par with one expression and no connective into its exact value: GInt, GBigInt and GBool are dyadic numbers m times 2 to the 0; GDouble and GFloat32 enter with the exact value of the float as a dyadic number m times 2 to the e, NaN and the infinities fail with NonFiniteValue, and the zero -0 enters as 0; GBigRat and GFixedPoint are reduced rationals n over d, dyadic when d is a power of two, and a fixed-point scale above 4,096 fails with ValueOutOfRange. A vector is dyadic when every element is dyadic, else rational, and a wrong length fails with DimensionMismatch. KERNELS compute dot, the squared euclidean distance and manhattan exactly: dyadic vectors sum integers at one common exponent, rational vectors sum reduced rationals, and hamming and jaccard apply to binary vectors only. DECISIONS compare exact values: cosine by squared forms with the signs first, u squared times the squared norm of e prime against v squared times the squared norm of e; a lower distance is better; threshold and radius are exact bounds; equal scores keep the lower canonical rank. DELIVERY rounds once: RN 53 of x, the nearest f64 with ties to even, for dot, manhattan, hamming and jaccard; RN 53 of the square root of x for cosine and euclidean, from an exact integer square root of a scaled numerator, with the mantissa rounded by the square of the odd midpoint; a value beyond the finite range of f64 fails with ValueOutOfRange. rho:lang:vector replies add, scale and dot in the widest kind of the inputs: GInt or GBigInt for integers, GBigRat for a rational or a fixed point, GDouble with one rounding for a float; norm and distance reply a GDouble with the correctly rounded root.](diagrams/33-number-model.svg)

*Figure N15.1. Source: [diagrams/33-number-model.puml](diagrams/33-number-model.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N15.2 Records, queries and the selection

A datum of a VectorDB space keeps envelope version 1 and fills its embedding slot (`rholang/src/rust/interpreter/spaces/record.rs:1051-1058`).
The record is `[tag_D, 0, Nil, embedding]` followed by the payload, where the embedding is the vector of the record or `Nil`.
The order slot holds 0, because the family has no counter, and the priority slot holds `Nil`.

A parked waiter keeps the canonical map of its query in its policy slot.
The map holds the query vector under `q` and one entry for each named param.
For a VectorDB waiter, the decoder of the policy accepts only `Nil` or a non-empty map of the policy keys (`families::is_policy_key`).
The map must equal its own re-encoding.

`vdb_record` builds the record of a send (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:766-775`).
The vector is the param `embedding`, or the payload when the payload is one non-empty list of numbers, or none.
`parse_query` checks a query in a fixed order, so a query with several faults reports one code (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:576-676`).

The selection is a function of the records, the query and the pick order of the operation.
A list keeps the canonical order of DR-75.
Figure N15.2 shows it, and the reference algorithm follows it.

```text
SELECT(Q, records, flight):                       ▷ vectordb.rs, eligible and ranked
    order ← the pick order of records + flight    ▷ decision 102; a list and a repeated join collection keep DR-75
    E ← []
    for each record r in order:
        if Q.ids ≠ ⊥ and id(r) ∉ Q.ids: continue  ▷ id(r) = the hash of the source produce
        if Q.q ≠ ⊥:
            s ← SCORE(Q, vector(r))               ▷ ⊥: no vector, zero cosine norm, not binary
            if s = ⊥ or not WITHIN(s, Q.bound): continue
        append (r, s) to E
    if Q.q ≠ ⊥: STABLE-SORT E by BETTER on s      ▷ equal scores keep the pick order, and a list keeps DR-75
    return E

RECEIVE-SELECTION(W, E):                          ▷ receive_selection and list_selection
    if W is in list mode:
        L ← the first min(k, |E|) records of E, or all of E for results = "all"
        if L ≠ [] and W binds VALUES(L) and the guard of W admits:
            fire over [D] with the first member of L
            if W does not peek: K_retire each other non-persistent member of L
        else: park W with its query               ▷ LM-b
    else:
        r ← the first record of E whose payload W binds
        if r ≠ ⊥ and the guard admits r: fire over [D]   ▷ the guard is checked once
        else: park W with its query
```

![Activity diagram of the selection of a VectorDB query. ORDER: a single read takes the records of the channel and the element in flight of an offer in the pick order of the operation: play shuffles the order of DR-75, by the hash of the source produce and then by the full digest, once for each search, and replay puts first the records that the recorded row names. A list keeps the order of DR-75. FILTER: for each record in that order, a record whose id is not among the ids of the query is skipped; with a query vector, a record whose score is undefined is skipped, because it has no embedding, a zero norm for cosine, or a record that is not binary for hamming and jaccard; a record whose score fails the threshold or the radius is skipped; every other record is kept in E with its exact score. RANK: a query with a vector stably sorts E by the better exact score, with cosine by squared forms and distances ascending, and equal scores keep the pick order; without a vector, E keeps the pick order, and a list keeps the canonical order. SELECT: in list mode with k or results all, L is the first min of k and the size of E records of E, and the one bind binds the list of their values, a pair of score and value for each one with scores true; when L is not empty, the pattern binds L and the guard admits, which is checked once by decision 37, the receive fires in one COMM over D with the first member of the list, a receive that does not peek retires the other non-persistent members with K_retire, and otherwise it parks with the query as the policy under LM-b. In single mode, the first record of E whose payload the pattern binds fires in one COMM over D when the guard admits it, checked once, and otherwise the receive parks with the query as the policy.](diagrams/28-vectordb-selection.svg)

*Figure N15.2. Source: [diagrams/28-vectordb-selection.puml](diagrams/28-vectordb-selection.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N15.3 The driver

`VectorDbDiscipline` runs its own driver (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:240-506`).
The family has no head, so the head methods of the trait `Discipline` keep the queue answers, and only the head driver would ask them.
A receive runs RECEIVE-VDB, a send runs OFFER-VDB, and both end with the tail of the transaction.
One fire count runs through the transaction, the tail included ([decision 49](decision-register.md#decision-49)).

```text
RECEIVE-VDB(W):                                   ▷ vectordb.rs, receive_plan
    E ← SELECT(W.query, records, ⊥)
    fire or park W by RECEIVE-SELECTION(W, E)
    if the fire peeks and the first member is not persistent: owe it   ▷ Rule E
    FINISH-TAIL

OFFER-VDB(x):                                     ▷ vectordb.rs, offer_vdb
    for each parked waiter W in the pick order of the offer:
        if W takes x (single: eligible and binds; list: x ∈ L(W, R + x) and binds; plain: binds)
           and the guard of W admits:
            fire W over [D] with x
            if W does not peek: K_retire each other non-persistent member of its list
            step ← AFTER-FIRE(spent: x not persistent and W does not peek, stays: W persistent)
            Done → x settles; DivergentPair or RoundCap → x stops; Continue → next waiter
    no waiter took x: CHECK-CAPACITY; store x with its vector

TAIL:                                             ▷ vectordb.rs, run_tail
    loop:
        if a record is owed:
            if fired = FIRE_ROUND_CAP: owe it again; stop with a settle job
            OFFER-VDB(the last owed record)       ▷ a stop owes it again and stops
        else if no record left the collection: return
        else:
            W ← the first parked list waiter whose L(W, R) is not empty, binds, and passes
            if W = ⊥: return
            if fired = FIRE_ROUND_CAP: stop with a settle job
            LIFT-AND-REOFFER(W)                   ▷ K_lift the first member v, fire W with v
```

FINISH-TAIL runs the tail after a fire that settled the element and after a divergent pair (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:1809-1823`).
After a stop at the round cap, it stops at once only when a record is owed or a record left the collection.
`conclude` then re-issues one settle job with the owed records, or the operation when its element is still in flight ([decision 43](decision-register.md#decision-43)).
A settle job of a VectorDB collection runs in the join engine, which offers the owed records first and then always cascades.

LIST-CASCADE closes the gap of the counterexamples CE-1 and CE-2 of the arbitration.
In CE-1, a list waiter parks on an empty collection, and a later send makes its list complete.
In CE-2, a removal moves a parked list waiter onto a list that its pattern binds.
Each removal therefore makes the tail look for a parked list waiter that can fire.
The fire lifts one member of the list and offers it to the waiter.
The theorem `vdb_no_pending_match` (S22) proves that no parked waiter without a guard can fire when a transaction ends.

![Activity diagram of list fires and LIST-CASCADE of a VectorDB collection. OFFER-VDB of the element x of a send checks the parked waiters in the pick order of the offer: a single-mode waiter W takes x when x is eligible for its query, its pattern binds x and its guard admits; a list waiter takes x when x is in the list L of W over R plus x, its pattern binds that list and its guard admits. When no waiter takes x, CHECK-CAPACITY fails with CapacityExceeded on a full collection, and otherwise x is stored with its embedding and settles. A fire binds x over D; a waiter that does not peek retires each other non-persistent member of its list with one K_retire COMM each, and a peek takes no datum. Then x settles when it is spent, that is not persistent with a waiter that does not peek; x stops when W is persistent, a divergent pair, and the operation re-issues at the end by decision 43; x stops at the round cap; otherwise x is offered to the next waiter. FINISH-TAIL: when x stopped at the round cap, the transaction stops with one settle job that carries the owed second sends and the resume of x when a second send is owed or a record left, and otherwise the transaction ends and x re-issues. TAIL, the drain and cascade: an owed second send is owed again with a stop at the round cap, and otherwise the last owe is popped and offered by OFFER-VDB with its own identity under Rule E, where a stop owes it again; when no record left the collection, the tail ends; otherwise FIRST-CASCADE-TARGET finds the first parked list waiter in canonical order whose list over R is not empty, binds and passes the guard; with no such waiter the tail ends; at the round cap a settle job carries the cascade; otherwise LIFT-AND-REOFFER lifts the first member v with K_lift when v is not persistent and fires W with v, and a peek waiter owes v as a second send when it was lifted by decision 30, while a waiter that does not peek retires the other non-persistent members of the list.](diagrams/29-vectordb-list-cascade.svg)

*Figure N15.3. Source: [diagrams/29-vectordb-list-cascade.puml](diagrams/29-vectordb-list-cascade.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N15.4 The join engine

A VectorDB collection that a join reaches runs on the join engine ([N12](#n12-wave-w3-of-p5-joins-of-one-space)).
The discipline names the window shape `JoinWindow::Query`, so each bind of a join sees its own eligible records in its own order.
`Engine::query_bind` searches them for a single-mode bind, and a bind without a query reads the order of `Scan` (`rholang/src/rust/interpreter/spaces/join.rs:3444-3527`).
A receive with one bind on a joined collection takes the list paths of the engine in list mode.

The window `Query` is the [query window](glossary.md#query-window), and its steps name no vector ([decision 138](decision-register.md#decision-138)).
`VectorDbDiscipline` implements the steps in the trait `QueryWindow` (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:427-506`).
Its four types are the VectorDB config, the exact vector of a record, the checked query and the exact score.
Section [N21.1](#n211-the-query-window) describes the trait and the calls of the engine.

A multi-bind join with a bind in list mode fails with `ListModeInJoin`, because a list is one value of one bind (`rholang/src/rust/interpreter/spaces/join.rs:354-404`).
A removal never makes a single-mode join waiter without a guard fireable, because eligibility is a property of each record.
So single-mode joins need no cascade, and the theorem `vdb_join_removal_exposes_nothing` (S21) proves it.
The engine runs LIST-CASCADE for its list waiters, and a settle job of a VectorDB collection always cascades.

#### N15.5 The factory, the config and merges

The factory rows of both families take `capacity`, `dimensions`, `metric` and `mirror` (`rholang/src/rust/interpreter/spaces/factory/defaults.rs:65-112`).
Gate 9 of `FactoryConstructor::validate` is the [creation rule](glossary.md#creation-rule) of the family ([decision 145](decision-register.md#decision-145)).
The rule of `VectorDbDiscipline` refuses `mirror` unless the qualifier is the default one and the metric is `cosine`, `dot` or `euclidean` (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:207-238`, `406-411`).
`vdb_config` reads the params of each operation from the config record (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:512-526`).

The family has no counter (`USES_COUNTER = false`), so two branches that write one collection merge with no conflict ([M-1](decision-register.md#m-1)).
`check_capacity` compares the records of the view of the transaction with `capacity` before each store (`rholang/src/rust/interpreter/spaces/generic.rs:1640-1649`).
A merge can therefore exceed `capacity`, and every store then fails until removals bring the count below it ([decision 71](decision-register.md#decision-71)).
The test `space_collection_conflicts_vectordb_capacity_soft_bound` pins the soft bound, and `capped_writes_soft_bound` of `CounterConflict.v` proves it.

#### N15.6 `rho:lang:vector`

`rho:lang:vector` computes `add`, `scale`, `dot`, `norm` and `distance` with the same core (`rholang/src/rust/interpreter/tensor/ops.rs:221-259`).
`vector_operand` reads the widest kind of the elements of each vector, and `number_par` encodes an exact value in a kind (`rholang/src/rust/interpreter/tensor/ops.rs:311-322`, `366-387`).
The kind of a reply is the widest kind of the inputs: an integer, a rational, or a float ([decision 66](decision-register.md#decision-66)).
For the float kind, the reply is one rounding of the exact value, so `dot` rounds its exact sum once.
`VectorOps.v` proves this rule (`vector_replies_exact`, S27) and the midpoint test of the roots of `norm` and `distance` (`root_midpoint_nearest`, S28).

#### N15.7 Play and rigged replay

Every VectorDB plan stages only through the transaction context `Cx`.
So play and rigged replay stage the same operations, and the rigged log orders the transactions in replay ([CA2](#ca2-rigged-replay-order)).
The test `space_native_vectordb_replay_equal` plays every query shape of both VectorDB families and checks that rigged replay reproduces each play (`rholang/tests/reified_native_spaces.rs`).
[Decision 89](decision-register.md#decision-89) retired the limits of the scan meter that bounded the size of a collection.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay reproduces play. Before, native play and native replay staged the same operations and replayed the same journal rows ([decision 47](decision-register.md#decision-47)). The certification suite played and replayed every shape at the v6 limits ([dossier, section 16](verification.md#16-phase-p6-step-5-native-certification-of-the-vectordb-shapes)).*

### N16. Phase P6: the ChromaDB search backend

ChromaDB is the search backend of a VectorDB space, and never a space of its own ([decision 52](decision-register.md#decision-52)).
A VectorDB space has three layers.
The frontend is the factory, the sends with `embedding=` and the receives with queries.
RSpace is the store of the consensus records, with the state root, replay, merges and LFS.
ChromaDB holds an optional mirror for each node, and it answers advisory queries.

An answer of ChromaDB reaches consensus only as a recorded output of `ann`, and the exact engine checks it through the query param `ids=`.
So consensus never reads the mirror, and a stale or missing mirror can only give weaker advice ([decision 58](decision-register.md#decision-58)).
The mirror follows the oracle mode of File I/O: only a play writes it, and nothing repairs it ([decision 114](decision-register.md#decision-114)).
So the mirror of a node gets only the records of the deploys that the node plays.
Only a build with the feature `chromadb` registers `embed` and `ann`, but the VectorDB space type exists in every build ([decision 113](decision-register.md#decision-113)).

This section describes the services of a node, the mirror path, the recorded processes and the node setup.
The [specification](specification.md#10-the-chromadb-mirror) states the rules, and [`docs/rholang/chromadb.md`](../../rholang/chromadb.md) explains how to run a node with a mirror.

#### N16.1 The services of a node

`VectorDbServices` holds the embedder, the mirror backend and the writer of a node (`rholang/src/rust/interpreter/reified/vectordb_services.rs:345-351`).
The node installs its services once, and every process and every job reads them through `current` (`vectordb_services.rs:386-411`).
Without an install, `current` gives the unavailable services: an embedder and a mirror that refuse every call, and no writer.
A validator installs `node_services()`, and an observer installs the unavailable services ([decision 109](decision-register.md#decision-109)).
The base also gives an observer only its no-op Chroma service (`rholang/src/rust/interpreter/external_services.rs:43-54`).
An observer never plays, so it never publishes a batch ([decision 98](decision-register.md#decision-98)).

*Table N16.1. The services and their backends.*

| Part | Code | Rule |
|---|---|---|
| `Embedder` | `vectordb_services.rs:117-123` | One finite vector for each text, or a failure. |
| `MirrorBackend` | `vectordb_services.rs:136-174` | The calls of the mirror: query, ensure a collection, upsert, delete, collections and ids. Decision 114 retired the watermark and the registration of channels. |
| `node_services` | `vectordb_services.rs:441-462` | With the `chromadb` feature: the SBERT embedder, and the ChromaDB mirror of the environment of the node with a writer. Without a valid endpoint, the mirror is unavailable and has no writer. Without the feature: the unavailable services. |
| `SbertEmbedder`, `ChromaMirror` | `vectordb_services.rs:489-820` | The model `all-MiniLM-L6-v2` with 384 dimensions, and the REST client of the pinned server. |
| `MirrorWriter` | `vectordb_services.rs:267-341` | One task, a bounded queue of 1,024 batches and 3 attempts. A batch that the full queue refuses, or that fails 3 times, is dropped ([decision 114](decision-register.md#decision-114)). |

The processes and the writer never see a backend type, only the two traits.
So the tests run fake backends in the sandbox, and the live leg runs the real backends against a disposable server (`scripts/verify-reified/chroma-live.sh`).

#### N16.2 The mirror path

The mirror path has three steps, and Figure N16.2 shows them.
Each step runs outside the consensus transition: no step charges phlo, logs an event or fails a deploy.
A play publishes the net writes of each commit at the commit ([decision 98](decision-register.md#decision-98)).
The File I/O of `ca-canary` runs its external writes in the same way, in play only.
Its processes are non-deterministic, so replay produces the recorded replies (`rholang/src/rust/interpreter/system_processes.rs:615-672`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the text cites the non-deterministic processes of `ca-canary`. Before, it cited DR-114 of the old base, which recorded and replayed the replies of external services.*

The first two steps run through the [commit capture](glossary.md#commit-capture), a seam of shared code that names no mirror ([decision 138](decision-register.md#decision-138)).
A [space kind](glossary.md#space-kind) that derives a value from its commits gives a capture, and the mirror is the one built-in use.
Two traits make the seam (`spaces/agent.rs:443-470`).
`CommitCapture` is state of one transaction, and it notes each store that the plan stages.
`CommitEffect` is the value that leaves the agent after the commit, the [commit effect](glossary.md#commit-effect).
Table N16.2 lists the functions of the seam and their callers.

*Table N16.2. The functions of the commit capture and of the commit effect.*

| Function | Caller | What it does |
|---|---|---|
| `Discipline::commit_capture(config)` | `run_with` for the driver of a discipline, and `run_join_with` for the join engine (`spaces/generic.rs:3869`, `spaces/join.rs:604`) | It gives the capture of one plan over the space, or `None`. The default gives `None` (`spaces/generic.rs:756`). |
| `CommitCapture::store(index, channel, record, persistent)` | The store of a record by the plan (`spaces/generic.rs:1767-1781`) | It notes the store of a record at its staged index. |
| `CommitCapture::restart()` | `Plan::restart` (`spaces/generic.rs:1059-1075`) | It forgets the noted stores, because the plan stages its operation again. |
| `CommitCapture::effect(receipt)` | The finish of the transaction, after the commit (`spaces/generic.rs:3556-3558`) | It gives the effect of the committed transaction, or `None`. The receipt tells what each noted row did. |
| `CommitEffect::publish()` | `ReifiedRuntime::run_op`, in play only (`reified/runtime.rs:257-260`) | The kind applies the effect outside the host. |
| `CommitEffect::same(other)` | The equality of two outcomes (`spaces/agent.rs:474-476`) | It is true when `other` is an effect of the same type with an equal value. |

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): only the store of a record notes it. Before, a plan also noted the datum of a fire, because a fire whose row deviated could store its datum (decision 124).*

The seam has this form for three reasons.
No function of a capture returns an error, so a capture cannot change the outcome of its transaction.
The capture and the effect are two traits, because the capture stays in the plan and the effect leaves with the outcome (`spaces/agent.rs:481-488`).
The runtime calls `publish` and names no kind, so a new kind edits no shared layer ([decision 126](decision-register.md#decision-126)).

`VectorDbDiscipline::commit_capture` gives a `MirrorCapture` only for a space with a mirror (`rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:395-401`).
`MirrorCapture` implements `CommitCapture`, and its effect is the net writes of the transaction, a `MirrorWrites` value (`spaces/mirror.rs:383-403`).
`MirrorWrites` implements `CommitEffect`, and its `publish` hands one batch to the VectorDB services of the node (`spaces/mirror.rs:196-211`).
The [kind author guide, section 3.6](kind-author-guide.md#36-the-commit-capture) gives the contract for the author of a kind.

```text
CAPTURE(receipt):                                 ▷ spaces/mirror.rs, MirrorCapture::effect and MirrorCapture::writes
    for each record id in the receipt, by its first and its last event:
        (store, store)   → upsert, when the record has a vector finite as f32
        (remove, remove) → delete
        (store, remove), (remove, store) → nothing   ▷ a record that comes and goes, and Rule E
    return the writes as the effect of the commit, or none without a write

PUBLISH(effect, mode):                            ▷ reified/runtime.rs, ReifiedRuntime::run_op
    if mode = Play: effect.publish()              ▷ before the hold drops
        MirrorWrites::publish: try_send the batch of the writes to the queue
        a full queue drops the batch, and the commit never waits
    if mode = Replay or Reporting: publish nothing   ▷ the runtime drops the effect

APPLY(batch):                                     ▷ the task of the writer, in queue order
    up to 3 attempts: make the collection, upsert, delete
    a batch that still fails is dropped           ▷ nothing repairs the mirror
```

The publication comes before the commit releases its stripes, so two commits on one record id reach the queue in commit order.
The final result of the deploy does not change the publication.
So a failed deploy, a dry run and the play of a block that consensus does not keep leave their writes in the mirror.
The File I/O processes of `ca-canary` follow the same rule for their external writes: nothing undoes a write after a rejection or an orphaned block.
A mirror write gives no reply to the program, so nothing is recorded, as with a print.

Rigged replay and reporting derive the effect of each commit, and the runtime never publishes it (`reified/runtime.rs:257-260`).
An effect is a derived value outside consensus, and a replay repeats no external write of its play, as for the non-deterministic processes of `ca-canary`.
So the mirror of a node holds only the writes of the deploys that the node plays.
The test `a_commit_publishes_once_in_play_and_never_in_rigged_replay` checks both modes with a capture of a test kind (`rholang/tests/reified_query_kind_plugin.rs:1574`).

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay and reporting drop the effect. The text compares the mirror with the File I/O processes of `ca-canary`. Before, native replay derived the effect and dropped it, and the text cited the rule of DR-114: "Nothing external is undone on rejection or orphaning".*

![Activity diagram of the ChromaDB mirror of a VectorDB space. CAPTURE runs after each commit of a VectorDB transaction, only for a space with mirror chroma: the net writes take the first and the last event of each record id, so a record that is stored and stays is an upsert when it has an embedding, a non-persistent removed record is a delete, and a record that is stored and removed, or removed and stored again by Rule E, writes nothing. The capture has no meter, no error path and no await. PUBLISH, decision 98: when the store mode is Play, run_op hands the batch of the commit to the bounded queue of 1,024 batches with try_send before the hold of the commit drops, whatever the final result of the deploy. A full queue drops the batch, and the commit never waits. Rigged replay and reporting publish nothing. WRITER TASK: one batch at a time in publication order, APPLY makes the collection with the distance of the metric, upserts and deletes. When an attempt of three succeeds, with pauses of 100 ms and 200 ms, the mirror holds the writes, and otherwise the batch is dropped and a part of it can stay applied. Decision 114: nothing repairs the mirror, so the writes of failed deploys, dry runs and dropped blocks stay, and the records of other proposers never arrive.](diagrams/30-mirror-journal-reconciler.svg)

*Figure N16.2. Source: [diagrams/30-mirror-journal-reconciler.puml](diagrams/30-mirror-journal-reconciler.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N16.3 Recorded embeddings

`rho:vectordb:embed` turns texts into vectors with the embedder of the node (`rholang/src/rust/interpreter/reified/system_processes.rs:531-548`).
The model can differ between nodes, so the vector of a text is never a function of consensus state.
So play records the whole reply of each call on the produce event of the reply, a failure reply included.
Replay delivers the recorded reply and asks no embedder, and Figure N16.3 shows both runs.
A program then sends the vector with `embedding=`, and from then on the vector is consensus state.

`embed` and `ann` keep their own handlers ([decision 116](decision-register.md#decision-116)), and they follow the replay pattern of the base process `gpt4` (`reified/system_processes.rs:31-39`).
Both are non-deterministic processes of `ca-canary`, so the dispatcher records the reply of each call on its produce event (`rholang/src/rust/interpreter/system_processes.rs:663-664`).
In play, the process computes its reply and produces it, a failure reply included (`reified/system_processes.rs:531-548`).
In replay, it produces the recorded output on `ret` and makes no check ([decision 104](decision-register.md#decision-104)).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): `embed` and `ann` are non-deterministic processes, as `gpt4` is. Before, they took the contract of DR-114 from the base helpers `native_played_reply` and `native_replayed_reply`. Play recorded `EXT_FAILED` or `EXT_OUTPUT_TOO_LARGE` in place of a success that was not plain data or did not fit the record room. Replay rejected an empty record or a record that was not plain data with `BugFoundError`.*

A failure of `embed` replies `[false, code, message]` with a base code ([decision 105](decision-register.md#decision-105)).
A bad argument or a text over the quota gives `EXT_BAD_ARG`, and a failure of the embedder gives `EXT_FAILED`.

Rule A21 aborts a persistent send to `embed` or `ann` with `PersistentOpCall` at the send, before any service call (`reified/system_channels.rs:151`).

*Changed by the base change to `ca-canary` ([decision 161](decision-register.md#decision-161)): `ca-canary` has no rule P2 of DR-114, so rule A21 judges the two processes again. Before, `is_native_recorded_op` held the two processes, so A21 let a persistent send to either pass. Rule P2 then failed it at the fire with `SystemProcessShapeError` ([decision 106](decision-register.md#decision-106)).*

![Sequence diagram of rho:vectordb:embed in play and in replay. In play on the proposer, the program calls embed with the reply channel and a text or a list of texts. The process checks the shape, one text or a list of texts, and the quota of at most 64 texts and 64 KiB, else the reply false, EXT_BAD_ARG, vectordb_embed: invalid argument. It asks the embedder of the node, all-MiniLM-L6-v2 with 384 dimensions, for the texts, and the embedder returns one vector of f32 values for each text, else the reply false, EXT_FAILED, vectordb_embed: external service failed. The process produces the reply true, vector, model or true, list of vectors, model on the reply channel, and the dispatcher records the whole reply, a failure reply included, as for the base process gpt4. A persistent send to embed aborts at the send with PersistentOpCall, by rule A21. The program receives the reply and sends docs with the text and embedding equal to the vector, and OFFER-VDB offers the record with its embedding, so it fires a waiter or the space stores it, consensus state from now on. In replay on another node, the same call produces the recorded output on the reply channel and makes no check. Replay asks no embedder, so two nodes with other models compute the same state. The program receives the recorded reply and makes the same send with the same embedding.](diagrams/31-recorded-embeddings.svg)

*Figure N16.3. Source: [diagrams/31-recorded-embeddings.puml](diagrams/31-recorded-embeddings.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N16.4 The advisory query

`rho:vectordb:ann` asks the mirror of the node for the records of a channel that are nearest to a query (`rholang/src/rust/interpreter/reified/system_processes.rs:622-655`).
Play checks the call against consensus state, in this order (`ann_request`, `reified/system_processes.rs:690-728`):

1. The space is a native VectorDB space with the param `mirror`.
2. The query is a text, or a numeric vector of the dimensions of the space with values finite as `f32` values.
3. The options are a map with the one key `k`, an `Int` from 1 to the capacity of the space.

A failed check replies `EXT_BAD_ARG`, and a failure of the embedder or of the mirror replies `EXT_FAILED` ([decision 105](decision-register.md#decision-105)).
A success replies `[true, ids, distances]`, and the dispatcher records the reply, which has no watermark ([decision 114](decision-register.md#decision-114)).
Replay makes no check, and it produces the recorded output on `ret` ([decision 104](decision-register.md#decision-104)).
Decision 104 replaces decision 67, which also made the checks in replay.
The reason of decision 67, an equal amount of computation in play and in replay, lapsed with DR-131 of the old base.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the reply follows the replay pattern of `gpt4`. Before, play replied through `native_played_reply`, and replay delivered the record through `native_replayed_reply`.*

The ids of the reply are hints.
A program passes them to a receive with `ids=`, and the exact engine keeps only the stored records whose source hash is among them.
A stale id names no record, so it selects nothing, and the exact order decides among the other records.
Figure N16.4 shows a call in play and in replay.

![Sequence diagram of rho:vectordb:ann in play and in replay. In play on the proposer, the program calls ann with the reply channel, the space, the channel, the query and the options map with k equal to 5. The checks run in play only, decision 104: the process reads the config record of the space and gets the family, the params, the dimensions and the capacity. It checks a native VectorDB space with a mirror, a text or a numeric vector of the dimensions with finite f32 values, and a map of the one key k, an Int from 1 to the capacity. A failed check gives the reply false, EXT_BAD_ARG, vectordb_ann: invalid argument. When the query is a text, the embedder of the node embeds the text into one vector of the dimensions. The process asks the mirror for the collection, the channel digest, the vector and k, and gets the ids and distances of at most k neighbours. A failure of the embedder or of the mirror gives the reply false, EXT_FAILED, vectordb_ann: external service failed. The process produces the reply true, ids, distances on the reply channel, with no watermark, decision 114, and the dispatcher records it, as for the base process gpt4. The program receives the reply and runs a receive on docs with the query vector, ids equal to the ids and k equal to 1. The exact engine of the VectorDB space keeps only the stored records whose id is in ids, a stale id names no record and selects nothing, and the exact order decides among the others. The ids are hints: only the exact query param ids turns them into a decision, so a stale mirror gives weaker advice and never changes consensus state. In replay on another node, the same call makes no check and produces the recorded output on the reply channel. Replay asks no embedder and no mirror, and the program makes the same exact query with the same decision.](diagrams/32-advisory-query.svg)

*Figure N16.4. Source: [diagrams/32-advisory-query.puml](diagrams/32-advisory-query.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### N16.5 The node and the docker environment

The node installs the services of each space kind with one call in `setup.rs` (`node/src/rust/runtime/setup.rs:985`, [decision 109](decision-register.md#decision-109)), and the VectorDB kind installs its services (`vectordb_services.rs:464-473`).
A node with a validator key installs `node_services()`, and an observer installs the unavailable services (`node/src/rust/runtime/setup.rs:465`).
The base chooses its external services by the validator key in the same way (`ExternalServices::for_node_type`, `external_services.rs:69-81`).
The writer is the only task of the mirror, and `node_services()` spawns it when the environment names a valid endpoint.
Decision 114 retired the reconciler with its spawn, and the module line of `mirror_reconciler.rs` is commented out with its reason.
The commit history holds the hooks that the retirement removed.

`docker/shard.yml` pins the server image by its digest, under the Compose profile `chromadb`.
Each node with a validator key gets the endpoint `CHROMA_ENDPOINT` and a database of its own, `CHROMA_DATABASE`.
So no node writes the mirror of another node.
The observer `readonly` has no validator key, so it installs the unavailable services and gets no database.
A node built without the `chromadb` feature ignores these entries.

*Changed by the base change to `ca-canary` ([decision 162](decision-register.md#decision-162)): `docker/shard.yml` stays as on `ca-canary`. It pins no image, and it gives no node a Chroma environment. `scripts/verify-reified/chroma-image.sh` pins the image of the live scripts.*

### N17. Phase P7: temp and seq spaces, HashSet spaces, theories and rehydration

Phase P7 adds the qualifiers `temp` and `seq`, the HashSet store and the builtin theories ([decision 72](decision-register.md#decision-72) to [decision 74](decision-register.md#decision-74)).
It also shows that the first operation after a restart pays what a warm operation pays.
The [specification](specification.md#4-qualifiers) states the rules, and the [theory seam](theory-seam.md) explains the theories.
This section describes the code in seven parts.

#### N17.1 The book of a root evaluation

A temp or seq space lives for one deploy ([I-4](decision-register.md#i-4)).
Its ids use the lowercase KIND bytes.
Its space id comes from the message that created it, so no other deploy can make its ids.
The node keeps a [volatile registry](glossary.md#volatile-registry) for each root evaluation, `VolatileRegistry` (`spaces/ephemeral.rs:81`).
The registry is node bookkeeping, not consensus state, and Table N17.1 lists how its entries arrive.

*Table N17.1. The entries of the volatile registry.*

| Entry | Writer | Code |
|---|---|---|
| An ephemeral space and its qualifier | The creation job of the space, as the last step of the job, after its commit ([decision 83](decision-register.md#decision-83)) | `record_created` (`spaces/ephemeral.rs:127`), called at `spaces/generic.rs:4246` |
| A volatile channel | `SpaceEnv::begin_phase_a` and `SpaceEnv::lock_phase_b`, for each lock key with an ephemeral KIND | `record_locked` (`spaces/ephemeral.rs:105`) |
| The claim of a channel of a seq space | A program job, after its commit | `SeqClaims` (`spaces/ephemeral.rs:281`) |

A root evaluation is a call of the reducer that runs outside every dispatch scope (`begin_root_evaluation`, `reified/reducer_hooks.rs:309`).
`begin_evaluation_scope` (`reified/runtime.rs:91`) clears the registry at the start of each root evaluation.
A nested call neither clears the registry nor sweeps it.
[Decision 90](decision-register.md#decision-90) retired the scheduling windows, and a mutex guards the registry (`VolatileRegistry`).

#### N17.2 The sweep

The reducer sweeps the registry at the end of each root evaluation (`end_root_evaluation`, `reified/reducer_hooks.rs:320`).
`inj` calls it after the drain (`reduce.rs:679-680`).
So the sweep runs after every task of the evaluation, in play, in rigged replay, and in reporting.

`sweep_volatile` (`reified/runtime.rs:155`) takes the volatile channels of the registry.
It removes their data rows from the hot store through `SpaceTxnHost::sweep_volatile` ([S5.4](#s54-sweep)), as the sweep of `ca-canary` does ([decision 159](decision-register.md#decision-159)).
Their waiting continuations and join entries stay in the trie as dead entries, which no name reaches.
With no volatile channel, it does nothing, so ordinary execution does not change.
It makes no charge, so the send of a swept record keeps the charges that it paid.
A failed sweep breaks an invariant of P7, so the evaluation fails with `BugFoundError`.

*Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): the sweep removes data rows only, in each mode, and `inj` calls `end_root_evaluation`. Before, it removed the records, the waiting continuations and the join entries, in native play and native replay. `inj_with_observation` called `end_root_evaluation_observed`, and the sweep made no observer call.*

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a failed sweep gives a `BugFoundError` of `ca-canary`. Before, its failure summary got the class `Platform`.*

#### N17.3 Dangling ids

An id with an ephemeral KIND whose space is not in the registry belongs to a deploy that has ended.
The entry points check the registry before any job, so the check costs nothing beyond the evaluation that reaches it (Table N17.2).

*Table N17.2. The checks of dangling ids.*

| Entry point | Code | Error |
|---|---|---|
| A send or a receive on a channel of an ended space | `check_live` (`reified/runtime.rs:126`), called by `check_route_live` (`reified/reducer_hooks.rs:591`) | `DanglingName` for a name, and `DanglingHandle` for every other id |
| A `use` block on an ended space | `check_live_space` (`reified/runtime.rs:112`), called by `eval_use` (`reified/reducer_hooks.rs:388`) | `DanglingHandle` |
| A `new x : s` on an ended space | `check_live_space`, called by `allocate_in_spaces` (`reified/reducer_hooks.rs:1203`) before any job | `DanglingHandle` |
| `getSpaceAgent` on an ended space | `reified/system_processes.rs:423` | The typed reply `DanglingHandle` |

A durable space without a config record fails at its config read instead, with the same codes (rule SM-3).

#### N17.4 The rules of seq spaces

The rule `SeqSent` keeps the names of a seq space out of the data of every send ([specification 4.3](specification.md#43-seq), rule QF-14).
`check_send` (`reified/seq.rs:94`) scans the evaluated data of each send while the evaluation holds a seq space.

The scan keeps a work list, and it destructures every field of each `Par` and each expression, so no recursion depth limits it.
It exempts the channel argument of the own `produce` of a seq space and the forwarder hop of a handle call.
The scan runs in the task of the send, before any mutation.

The rule `SeqConcurrent` gives each channel of a seq space one chain of uses (rule QF-15, [decision 73](decision-register.md#decision-73)):

1. `SeqClaims::open` (`spaces/ephemeral.rs:313`) opens the claims of a program job on a seq space. An internal job, such as a re-issue or a settle job, opens none.
2. The staging primitives of the engine call `Cx::claim` (`spaces/generic.rs:1725`): `store_on` claims its data channel, and `park_on` and `fire_offer_on` claim each channel of their waiter group.
3. `SeqClaims::claim` (`spaces/ephemeral.rs:338`) admits a use when the channel has no claim or its last use is in the causal history of the job ([decision 91](decision-register.md#decision-91)). A refused claim aborts the deploy with `SeqConcurrent` before the commit.
4. `SeqClaims::store` (`spaces/ephemeral.rs:409`) stores the pending claims after the commit, so a failed job changes no claim.

The TLA+ module `SpaceCoordination.tla` models the claims, with the invariants `HistIsCausalPast` and `NoFalseRefusal`.

#### N17.5 The HashSet store

`HashSetOuter` (`spaces/outer/hashset.rs:36`) keeps the key and name rules of the HashMap store ([decision 73](decision-register.md#decision-73)).
It implements two hooks of the outer store, which every other store accepts with no check:

- `check_payload` (`spaces/outer/hashset.rs:58`) fails a send with data with `PayloadNotEmpty`.
- `check_patterns` (`spaces/outer/hashset.rs:67`) fails a bind with a pattern, a binder or a remainder with `PatternNotEmpty`.

The driver and the join engine call both hooks after the key check and before the params, so a failed check stages nothing.
The six families with the indices 26 to 31 have constructor schemas, agents and system channels.
Gate 3 of a factory gives them only the qualifier `"seq"`.

#### N17.6 Theories

The [theory seam](theory-seam.md) explains the theories, and Table N17.3 maps its parts to the code.

*Table N17.3. The theories in the code.*

| Part | Code |
|---|---|
| The trait of a theory, and its verdicts `Proven`, `Refuted` and `Undetermined` | `SpaceTheory` (`spaces/theory/mod.rs:102`), `TheoryVerdict` (`spaces/theory/mod.rs:64`) |
| The resolution of an identity to a checker of this build | `resolve` (`spaces/theory/mod.rs:124`) |
| The admission of each value of a send, before any staging | `admit_values` (`spaces/theory/mod.rs:141`), called at `spaces/generic.rs:3118` |
| The check of each stored datum of a match, after the `where` guard | `check_match`, called at `spaces/generic.rs:1588` |
| The builtin theories and the predicate `sole` | `BuiltinTheory` (`spaces/theory/builtin.rs:131`), `sole` (`spaces/theory/builtin.rs:84`) |
| The identity and its canonical bytes ([decision 74](decision-register.md#decision-74)) | `TheoryIdentity` (`spaces/theory/identity.rs:59`), `to_bytes` (`spaces/theory/identity.rs:128`), `from_bytes` (`spaces/theory/identity.rs:169`) |
| Gate 4 of a factory | `theory_gate` (`spaces/factory/constructor.rs:151`) |

#### N17.7 Rehydration and charging

The runtime keeps no cache of space state between two operations.
Each operation reads the config record and the records of its collections through the store of its host ([N14.1](#n141-the-metered-view)).
So a first operation after a restart reads the same keys and values as a warm operation, and it pays the same (rule NE-2).

[Decision 47](decision-register.md#decision-47) replaced the rule "count before decode" of the plan.
[Decision 89](decision-register.md#decision-89) retired the view charge of decision 47: a view load charges nothing (rule NE-2).
The test `space_attach_warm_cold_cost_equal` compares the cost vectors of a cold and a warm attach.
It compares them only when both plays log the same events in any order ([decision 93](decision-register.md#decision-93)).
The suite `reified_restart_rehydrate.rs` runs a restart in three processes, as Figure S7a of [S7](#s7-locking-and-ordering) shows.

*Changed by [decision 93](decision-register.md#decision-93): before, the test compared the cost vectors of every cold and warm attach.*

### N18. Phase P8: user agent-backed spaces

A program can use an agent that it writes as a space ([decision 77](decision-register.md#decision-77)).
The node translates each operation on such a space into a call on the agent.
The agent serves the call with its own Rholang code.
The [agent API](agent-api.md#12-user-agent-backed-spaces) states the calls, and [chapter 21](../../rholang/21-reified-spaces.md#writing-your-own-space) explains how to write an agent.
Figure 2 of the agent API shows the translation of a `new`, a send and a receive.

#### N18.1 Routes and contexts

The routes of an agent come from three functions:

- `route` (`reified/route.rs:172`) gives an agent-tagged name the route of rule R4: the agent `A` and the raw channel `raw`.
- `classify_space_ref` (`reified/scope.rs:134`) classifies a space reference that names no Reified id as a user agent. A `use` block of the agent routes each forged name of its body to the agent, with the name as the raw channel (rule R5).
- `r7_route` (`reified/execution.rs:89`) routes the reply of a system process. The bundle with both flags of an agent-minted name reaches its agent (rule R7A).

#### N18.2 Sends

`route_send_from` (`reified/reducer_hooks.rs:623`) makes the call of a send on an agent route.
`produce_call` (`reified/user_agent.rs:487`) builds the call `A!(sink, "produce", raw, [d…])`, which carries the seal of the send datum.
The send fails first with `PersistentSendOnAgentSpace` for `!!` and with `ParamsUnsupportedOnAgentSpace` for a params section.
The seq scan of N17.4 also runs first, so a name of a seq space never reaches an agent.
The sink (`reified/user_agent.rs:450`) is an internal process that absorbs any reply.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the call carries the seal of the send datum. Before, it carried the cost authority of the send.*

#### N18.3 Receives

`agent_consume` (`reified/reducer_hooks.rs:818`) translates a receive whose binds all route to one agent, with `translate_receive` (`reified/user_agent.rs:1105`):

1. A bind on another target fails with `CrossSpaceJoin`, and a query fails with `QuerySpecUnsupportedOnAgentSpace`.
2. `guard_indices` (`reified/user_agent.rs:582`) finds the binders that the guard reads. `place_guard` (`reified/user_agent.rs:992`) gives the guard to the one bind that owns them, and a guard over two binds fails with `AgentGuardSpansJoin`.
3. Each bind gets a matcher state, `MatcherState` (`reified/user_agent.rs:105`). Its encoding (`reified/user_agent.rs:219`) becomes the id of the matcher, and a state that prost cannot decode fails with `AgentPatternTooDeep`.
4. The translation puts one persistent matcher receive for each bind, then the body receive, and last the call `A!(sink, "consume", pairs, arrow, b)`.

`MatcherProcess::call` (`reified/user_agent.rs:340`) serves the call `m!(ret, msg)` of an agent.
It decodes the state from the id of `m`, and it runs the injected matcher of the host.
It replies `(true, env)` with the values of the binders, or `(false, Nil)`.

#### N18.4 New

`agent_new` (`reified/reducer_hooks.rs:966`) translates a `new` with agent binders, with `translate_new` (`reified/user_agent.rs:1285`).
The `new` draws every name of HEAD first, so native and default binders keep their names.
Each agent binder makes the call `A!(r, "gensym")` with a fresh reply name `r`.
A resume term of nested receives waits for the replies, binds each agent-minted name (`agent_minted_name`, `reified/user_agent.rs:1224`), and then runs the body.

#### N18.5 Native handles and wrapper agents

`consume_method` (`reified/handle.rs:498`) runs the receive that the matchers of one translation describe (items HC-1 to HC-3 of decision 77).
It checks the arrow, the pairs, each matcher and the set of matchers, and then it runs one consume or one join on its space.
So a wrapper agent can forward the calls of its translations to a native space, as the example `agent-wrapper-forwards-to-native` shows.

#### N18.6 The internal processes

`MATCHER_OP_PROCESS` (`reified/system_channels.rs:533`) and `SINK_OP_PROCESS` (`reified/system_channels.rs:541`) are bound to URNs, as `HANDLE_OP` is (decision 77, item U1).
Each one accepts only the capabilities that the node builds.
The matcher process decodes its state strictly, so a state that no translation built cannot reach a space (decision 77, point C).

### N19. Phase P9: consensus integration

Phase P9 checks spaces under the consensus parts of the node: replay across blocks, merges, restarts, LFS and Casper ([decision 80](decision-register.md#decision-80)).
It changes the production code twice:

1. An allocation job of a `new` takes the authority of a call (`call_authority`, `96e0edbd7:rholang/src/rust/interpreter/reified/reducer_hooks.rs:1099`, rule AL-8). Before the change, a job of a root term had an empty authority, so its second allocation made a COMM that is not billable.

   *Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): each allocation job carries the stored seal of the `new` ([N11.6](#n116-the-allocator-and-the-array-and-vector-stores)). Before, a job took the authority of a call.*

2. The creation job of a temp or seq space records the space inside the job, after its commit (`spaces/generic.rs:4246`, [decision 83](decision-register.md#decision-83)). Before the change, the factory recorded the space outside the job, so the charge of the seq scan of a parallel send depended on timing.

The rest of the phase is suites (Table N19.1).
The [dossier](verification.md#34-phase-p9-consensus-integration) gives their results.

*Table N19.1. The suites of P9.*

| Suite | File | What it checks |
|---|---|---|
| N1 | `rholang/tests/reified_n1_replay.rs` | Play and rigged replay of every family: the replay uses each COMM event of the log of play and gives its post-state root |
| N2 | `rholang/tests/reified_cross_process.rs` | The parent certifies the records of a child process on each racing runtime |
| N4 | `casper/tests/reified/n4.rs` | Spaces under the proposal, the validation and the merge of Casper, on two nodes |
| N4 under protocol 7 | `casper/tests/reified/n4_v6.rs` | Spaces under protocol 7: the play, the record and the replay of space blocks, the merge of two space deploys of one block, and the agreement of three validators |
| N7 | `rholang/tests/loom_reified.rs` | The loom models of four space protocols |
| N9 | `rholang/tests/reified_n1_replay.rs` | Each run certifies every deploy and reaches an allowed outcome, on each racing runtime |
| Merge and event coverage | `rholang/tests/reified_cross_block_merge.rs` | The merge of space state across blocks, and the coverage of each deploy (rule DT-6) |
| LFS | `rholang/tests/reified_lfs.rs` | The export and the import of the state of spaces (N20) |

*Changed by [decision 93](decision-register.md#decision-93) and [decision 111](decision-register.md#decision-111): before, N2 checked the same post-state roots in two processes. N9 checked that two fresh runtimes give the same canonical run.*

N4 runs protocol 1, the version of the test genesis (`casper/tests/reified/n4.rs`).
A validator replays each block that it receives with rigged replay.
It accepts the block only when its replay gives the failure status, the cost, and the post-state hash that the block records.
The concurrent row `n4_concurrent_space_blocks_agree` creates two spaces in sibling blocks, which two genesis vault keys pay, and a third node merges the siblings.

The protocol 7 rows of N4 run protocol 7, the default protocol of a `ca-canary` node (`casper/tests/reified/n4_v6.rs`).
A protocol 7 block holds its deploys unexecuted, and each validator executes the ordered blocks with the v6 executor (`casper/src/rust/v6/`).
A validator fixes the record of a block when a later block cites that record.
It replays a cited record that differs from its own record.
The rows play and replay the records of space blocks, merge two space deploys of one block, and run three validators ([CA6.1](#ca61-behaviors-of-ca-canary-that-the-design-adapts-to), item 8).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): N4 runs protocol 1 and protocol 7 of `ca-canary`, and its concurrent row runs. Before, N4 followed three facts of the offered funded deploy protocol ([decision 82](decision-register.md#decision-82)). Only the leader included offered deploys while a parent branch held unfinalized user deploys. A deploy that took a record of another payer had no feasible signed assignment. Two sibling offers of one payer conflicted on its cost cursor ([decision 84](decision-register.md#decision-84)), so the concurrent row stayed disabled.*

### N20. Persistence and recovery

Space state is ordinary consensus state in the one RSpace of the node.
So each transition of that state has the commit point, the failure result and the checks of a host transition.
Table N20.1 gives each transition, and section [CA2](#ca2-rigged-replay-order) gives the order of the space transactions in rigged replay.

*Changed by the base change to `ca-canary` ([decision 156](decision-register.md#decision-156)): rigged replay replays the transitions. Before, section N14 gave the native forms of the commit and the replay.*
A migration of space state between versions of the node stays out of scope ([decision 27](decision-register.md#decision-27)).

*Table N20.1. The transitions of space state.*

| Transition | Durable commit point | Result of a failure | Diagram | Checks |
|---|---|---|---|---|
| The space transaction | `SpaceTxn::commit` applies the staged writes and events to the hot store, and the next checkpoint makes them durable ([S5.2](#s52-commit)) | The commit is prefix-atomic: the operations before the failed one stay, the deploy fails, and its revert removes them (decision 19, item D6) | Figures S5.2 and S5.2a | `EventCorrelation.v` H1 and `coverage_commit`, and the event coverage of rule DT-6 |
| The checkpoint | `create_checkpoint` writes the hot store into the history trie and gives the root | A failure is a failure of the host checkpoint, with no Reified step | Figure S7 | `Checkpoint.v` C1, C2 and C8, and `CheckpointReplay.tla` |
| The restart and the lazy attach | None: the first operation reads the space from the trie | A missing config record fails with `DanglingHandle` or `DanglingName` (rule SM-3) | Figure S7a | `space_restart_rehydrate_three_processes`, `space_attach_warm_cold_cost_equal` |
| The sweep | The removals of the data rows run in the hot store before the checkpoint, so volatile data never reaches the trie. Waiting continuations and join entries stay as dead entries ([decision 159](decision-register.md#decision-159)). | `BugFoundError` of the class `Platform` (N17.2) | Figure S7 | `VolatileSweep.v` `sweep_complete`, `sweep_exact` and `sweep_root_neutral`, and `Checkpoint.v` C6 |
| The LFS export and import | The importer sets the root of the exported items, and the new store then holds the state of the root | A page that fails validation is not imported | Figure N20.1 | `space_lfs_export_import` |
| The revert of a failed deploy | None: the soft checkpoint of the deploy restores its pre-state | A failure is a failure of the host revert, with no Reified step | Figure S5.2a | `Checkpoint.v` C7 and `EventCorrelation.v` H23 |

*Changed by the base change to `ca-canary` ([decision 159](decision-register.md#decision-159)): the sweep removes data rows only. Before, it removed every row of each volatile channel, so no volatile state reached the trie.*

The exporter and the importer of the history repository carry the state of spaces with no Reified code.
The suite `reified_lfs.rs` exports a root that holds a durable space of each family.
The root also holds the stored families with records and waiters, VectorDB records and an agent space.
Each page validates, and a page with one changed data byte fails.
After the import, block 2 plays on both stores, and rigged replay certifies each deploy of both plays on the imported store (`rholang/tests/reified_lfs.rs:241-250`).
Figure N20.1 shows the export and the import.

![LFS export and import as a sequence over the source node, its store, the exporter of the history repository, the importer of the new node, the new store and the new node. The source node plays block 1: durable spaces of every family, records, waiters, VectorDB records and an agent space. The sweep of each deploy leaves no volatile record (QF-8), and the checkpoint gives the root R1. In a loop until a page holds fewer than 64 history items, the exporter calls get_history_and_data with the start path and 64 on the source store, sends one page of history items and data items to the importer, and the importer runs validate_state_items on the page and the start path. A note states that a page with one changed data byte fails there. The importer then calls set_history_items and set_data_items, and set_root(R1), on the new store, and every space channel of block 1 holds the records and the waiters of the source. Block 2 plays on the source store, and the new node resets to R1 and plays block 2, with a deploy record of the roots, the cost, the outputs and the event log of each deploy. Rigged replay certifies each deploy of block 2, from the plays of both stores, on the imported store. A legend gives the concept colors of the hosts, the exporter and the importer, and the stored state, and the arrows of calls, effects on the stored state, and reads or checks.](diagrams/07b-lfs-export-import.svg)

*Figure N20.1. Source: [diagrams/07b-lfs-export-import.puml](diagrams/07b-lfs-export-import.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

### N21. The seams of a space kind

A [space kind](glossary.md#space-kind) plugs into the node through its seams.
A seam is a place where a kind gives its own behavior: an item of a trait or a row of the registry ([decision 127](decision-register.md#decision-127)).
The [kind seams plan](decision-register.md#terms-used-in-this-register) reviewed the seams and refined them [[KSPLAN](decision-register.md#ref-ksplan)].
Decisions [138](decision-register.md#decision-138) to [148](decision-register.md#decision-148) record this work, and [decision 146](decision-register.md#decision-146) approves the kind seams plan.
This part gives the design of each seam: what it is, why it has its form, and which decision fixed it.

Each seam obeys two earlier decisions.
Behavior that varies by kind is behind a trait, and a shared layer names no kind ([decision 126](decision-register.md#decision-126)).
A new trait needs evidence that no present trait can carry the behavior ([decision 134](decision-register.md#decision-134)).
So a kind writes its own code and one registration, and it edits no shared file for a behavior that a seam covers.

Table N21 lists the seams with the sections that describe them.
Figure 1 of the kind author guide shows the seams and the shared layers that call them ([kind author guide, section 3.1](kind-author-guide.md#31-the-parts-and-the-calls)).
The guide gives the procedure for the author of a kind, with two worked examples.
Its [section 10.1](kind-author-guide.md#101-limits-of-the-seams) lists the limits of the seams.

*Table N21. The seams of a space kind.*

| Seam | Item of the code | Decisions | Section of this design | Section of the guide |
|---|---|---|---|---|
| [Outer store](glossary.md#outer-store) | The trait `OuterStore` (`spaces/generic.rs:334-479`) | [126](decision-register.md#decision-126), [128](decision-register.md#decision-128) | [N4](#n4-genericspace-and-the-queue-discipline), [N12.11](#n1211-the-seam-of-a-store) | [3.3](kind-author-guide.md#33-the-outer-store) |
| [Inner collection](glossary.md#inner-collection) | The trait `Discipline` (`spaces/generic.rs:560-793`) | [126](decision-register.md#decision-126), [128](decision-register.md#decision-128) | [N4](#n4-genericspace-and-the-queue-discipline), [N11](#n11-wave-w2-of-p5-the-drivers-the-stores-and-the-hooks) | [3.4](kind-author-guide.md#34-the-inner-collection) |
| [Query window](glossary.md#query-window) | The trait `QueryWindow` (`spaces/disciplines/query.rs:128-268`) | [138](decision-register.md#decision-138), [148](decision-register.md#decision-148) | [N21.1](#n211-the-query-window) | [3.5](kind-author-guide.md#35-the-windows-of-a-join), [6.5](kind-author-guide.md#65-the-query-window) |
| [Engine route](glossary.md#engine-route) | The constant `Discipline::ENGINE_ROUTE` (`spaces/generic.rs:605`) | [142](decision-register.md#decision-142) | [N12.2](#n122-classification-and-the-scope) | [3.5](kind-author-guide.md#35-the-windows-of-a-join) |
| [Commit capture](glossary.md#commit-capture) | The traits `CommitCapture` and `CommitEffect` (`spaces/agent.rs:443-470`) | [138](decision-register.md#decision-138) | [N16.2](#n162-the-mirror-path) | [3.6](kind-author-guide.md#36-the-commit-capture) |
| Registry | The type `SpaceKind` and the slice `SPACE_KINDS` (`spaces/families.rs:641-650`, `654-655`) | [127](decision-register.md#decision-127), [145](decision-register.md#decision-145) | [N11.1](#n111-family-dispatch-and-registration), [N21.2](#n212-the-registry-seams-of-a-kind) | [3.7](kind-author-guide.md#37-the-registry) to [3.10](kind-author-guide.md#310-the-kind-prelude) |
| [Kind kit](glossary.md#kind-kit) | The function `kind_kit::run` (`rholang/tests/support/kind_kit.rs:1368-1382`) | [146](decision-register.md#decision-146) | [N21.3](#n213-the-kind-kit-and-the-kind-profiles) | [8](kind-author-guide.md#8-the-kind-kit) |

#### N21.1 The query window

The [query window](glossary.md#query-window) is the window `Query` of Table N12.3 ([N12.3](#n123-windows-and-searches)).
The [join engine](glossary.md#join-engine) holds the complete plan of this window: the search, the fire, the list, the park and the cascade.
The plan asks the kind about its data, for example for the key of a record and for the records that a query accepts.
The trait `QueryWindow` holds these questions as its steps (`spaces/disciplines/query.rs:128-268`).
A discipline names its steps with the associated type `Discipline::Window` (`spaces/generic.rs:599`).

The trait has four associated types.
The engine holds values of these types, and it reads no field of them.

- `Config` is the params of a space of the window, and its bound is `Clone`.
- `Key` is the key of a record, by which a query selects the record. Its bound is `Clone + Send + Sync + 'static`, because a row search keeps the key of its element.
- `Query` is the checked query of a receive.
- `Rank` is the rank of an eligible record under a query.

The trait has 14 steps, and Table N21.1 lists them.
A kind writes the 12 steps without a default body, so the build of a kind that forgets a step fails.
The join engine calls the steps from functions of `spaces/join.rs`.
The [kind author guide, section 6.5](kind-author-guide.md#65-the-query-window) names the engine function of each call.

*Table N21.1. The steps of the trait `QueryWindow`.*

| Step | Default body | What the step gives |
|---|---|---|
| `config(config)` | No | The params of a space with the config `config` |
| `record(cfg, params, data)` | No | The record of a send, and its key |
| `record_key(record, cfg)` | No | The key of a stored record |
| `record_ord(record)` | No | The order of a stored record, from its envelope |
| `payload(record)` | No | The payload of a stored record |
| `is_list_query(query)` | No | True for a query in [list mode](glossary.md#list-mode) |
| `policy_of_query(query)` | Yes | The policy that a parked waiter keeps for the query of its receive |
| `policy_query(cfg, policy)` | No | The checked query of a policy, or the error of a refused value |
| `mode(query)` | No | The mode of a checked query: one record, or a list |
| `eligible(view, cfg, query, channel, flight, order)` | No | The eligible records of a query on a channel, in selection order |
| `flight_eligibility(query, flight)` | No | The eligibility of the element in flight, with its rank |
| `single_data(query, payload, rank)` | No | The data that a single-mode bind binds |
| `list_selection(view, cfg, query, k, pattern, channel, flight)` | No | The list that a list-mode bind binds, or none |
| `list_offer(view, cfg, query, k, pattern, channel, flight)` | Yes | The list that the element in flight completes for a list-mode waiter, or none |

`Engine::new` calls the step `config` for each operation (`spaces/join.rs:2457-2460`).
`own_datum` calls it once more for the record of a send (`spaces/join.rs:2725-2728`).
The engine reads the order and the payload of a record through steps too, so it names no envelope of a kind.

Two steps have a default body ([decision 148](decision-register.md#decision-148)).
The default of `policy_of_query` keeps the map of the named params, with the first positional value under the key `q`.
A kind with another policy format writes this step itself.
The default of `list_offer` takes the list of `list_selection` with the element in flight.
It keeps that list only when the list holds the element.
A test kind repeated these two bodies of VectorDB, so shared code holds one copy now.

The join engine reads the query of each bind before a waiter parks ([decision 148](decision-register.md#decision-148)).
`Engine::join_waiter` calls `policy_query` for each bind of a join, as the lanes window reads its lane there (`spaces/join.rs:2848-2859`).
A receive with one bind reads its query before the park too (`spaces/join.rs:4107-4109`).

This read makes `policy_query` the value check of a query.
A refused value fails the operation before any staging of its waiter.
Without the read, a join could park with a refused value when its kind had no value check of its own.
Each later send on the collections of the join then failed.
VectorDB checks each query in its `check_values`, so no built-in family had the fault.
The test `a_join_with_a_refused_query_value_parks_no_waiter` proves the read (`rholang/tests/reified_query_kind_plugin.rs:1094`).

Two shared parts test and retire the members of a fire in list mode.
`StoreView::admits_records` runs the guard of the waiter over the values of the list, and then the theory of the space on each stored member (`spaces/generic.rs:206-216`).
`retire_list_members` retires the stored members that are not persistent (`spaces/disciplines/query.rs:372-417`).
The join engine and the VectorDB driver call both, and neither is a step of the trait.
So a kind cannot weaken them ([decision 138](decision-register.md#decision-138)).

*Changed by the base change to `ca-canary` ([decision 153](decision-register.md#decision-153)): `admits_records` tests the members of a list. Before, the shared functions `list_pairs`, `members_admit`, and `member_failures` tested them (`96e0edbd7:rholang/src/rust/interpreter/spaces/disciplines/query.rs:381-498`).*

Three more shared functions build the data of a list ([decision 148](decision-register.md#decision-148)).
`payload_value` gives the value of one payload, and `list_of` builds a list with the bit sets of the normalizer (`spaces/disciplines/query.rs:421-456`).
`list_data` gives the data that a list-mode bind sees: one value, the list of the values of the members in delivery order (`spaces/disciplines/query.rs:474-501`).
It merges the random states of the members in delivery order, and the list carries no seal (`spaces/disciplines/query.rs:466-474`).

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): the list carries no seal. Before, the list owned no cost authority and no cost stack.*

So each kind builds the value of a list in the same way.

A discipline without the query window sets `type Window = NoQueryWindow` (`spaces/disciplines/query.rs:273-370`).
Each associated type of `NoQueryWindow` has no value, so such a discipline has no config and no query.
The steps `config`, `record_ord` and `payload` fail with the error `Inconsistent`, and a step that takes a config or a query cannot run.
The two other steps answer as for a receive without a query.
A discipline that names the window `Query` with `NoQueryWindow` builds, and each of its operations in the engine fails at the step `config`.
The test `a_query_window_without_steps_fails_closed` shows this (`rholang/tests/reified_query_kind_plugin.rs:1661`).

The window has this form for three reasons ([decision 138](decision-register.md#decision-138)).
The steps of the similarity window named the vector types, so a kind with another key or another rank could not use the window.
The four associated types remove these names, so the join engine names no kind ([decision 126](decision-register.md#decision-126)).
The trait `Discipline` cannot require a group of functions from one kind only, so the steps have a trait of their own ([decision 134](decision-register.md#decision-134)).
The set of windows stays closed, because a window from outside the engine can change the row order ([decision 138](decision-register.md#decision-138)).
The test kind `PlugRange` proves the seam with the key `i64` and the rank `u64` (`rholang/tests/reified_query_kind_plugin.rs:443-447`).

The window has limits, and the [kind author guide, section 10.1](kind-author-guide.md#101-limits-of-the-seams) lists each one with its reason.
A bind in list mode stands alone: `validate` refuses such a bind in a join with `ListModeInJoin` (`spaces/join.rs:354-404`).
A PathMap space has no query window, so its join source fails closed for such a discipline (`spaces/pathmap/join.rs:727-729`).
A kind keeps the plain record envelope, so a query kind computes the key of a record from its payload.

#### N21.2 The registry seams of a kind

A [space kind](glossary.md#space-kind) registers itself with one static of the type `SpaceKind` in the slice `SPACE_KINDS` (`spaces/families.rs:641-650`, `654-655`).
The value holds the families of the kind, its system processes and the installer of its services.
The built-in families stay out of the slice, and the registry holds them before the families of the kinds ([N11.1](#n111-family-dispatch-and-registration)).
[Decision 127](decision-register.md#decision-127) made the registry.
[Decision 145](decision-register.md#decision-145) lets a kind write each row of its registration in its own code.
Table N21.2 lists these rows.

*Table N21.2. The registry seams of a kind.*

| Seam | Item of the code | What the kind writes | What the shared code does |
|---|---|---|---|
| Factory channel | `Family::channel::<S, D>(op)` (`spaces/families.rs:478-484`) | The op byte | It derives the URN `rho:space:<S::NAME>:<D::NAME>` at compile time, with the arity 2. Names that do not fit a buffer of 64 bytes stop the build (`spaces/families.rs:592`). |
| Alias URNs | `Family::aliased(aliases)` (`spaces/families.rs:469-471`) | The alias texts | The registration gives each alias the factory of its family (`spaces/factory/urn.rs:247-261`). |
| [Kind handler](glossary.md#kind-handler) | `SpaceProcess` with `KindHandler` (`reified/system_processes.rs:230-260`) | The channel and a handler in one of two forms | It builds the definition, unapplies the call, checks the arity and produces the reply (`reified/system_processes.rs:392-401`, `848-864`, `871-901`). |
| [Param rule](glossary.md#param-rule) | `OuterStore::param_rule` and `Discipline::param_rule` (`spaces/generic.rs:389`, `577`) | The rule of each constructor param that the kind brings | Gate 8 of the constructor asks the discipline first, and then the store (`spaces/families.rs:586-588`). |
| [Creation rule](glossary.md#creation-rule) | `Discipline::check_creation` (`spaces/generic.rs:763-768`) | A check of the qualifier with the canonical params | Gate 9 calls it after each param passed its param rule (`spaces/factory/constructor.rs:115-117`). |
| Derived config entries | `Discipline::config_entries` (`spaces/generic.rs:775-777`) | The derived entries of the `config` reply of a space | The handle method `config` adds them to the entries of its reply, and the stored config record does not change (`reified/handle.rs:702-731`). |
| [Kind prelude](glossary.md#kind-prelude) | The module `spaces/kind.rs` (`spaces/kind.rs:38-64`) | One import | The module exports the names that the declaration of a kind uses. It names no built-in store and no built-in discipline. |

The node checks the registry once at its start, before it opens a store (`node/src/rust/runtime/setup.rs:350-352`).
`check_space_kinds` names each broken entry, and a broken registry stops the start (`spaces/families.rs:701`, `706-797`).
The check refuses six faults:

- A family has a factory with another URN than the URN of the family.
- A channel of a kind takes a reserved op byte.
- Two channels of the kinds share one op byte.
- Two system channels have one URN, and an alias counts as a URN.
- An alias does not start with the prefix of the space URNs.
- A key of a constructor schema has no param rule.

A kind takes each op byte from the ranges that `is_kind_op` allows (`reified/system_channels.rs:132-134`).
The ranges are `0x26` to `0x2F`, `0x33` to `0xCF` and `0xE0` to `0xFE`.

A kind process has one of two handler forms (`reified/system_processes.rs:253-260`).
A plain handler is deterministic, and play and replay both run it (`reified/system_processes.rs:848-864`).
A recorded handler is a service: play calls it and records its reply, and replay delivers the record and never calls it (`reified/system_processes.rs:871-901`).
`non_deterministic_ops` adds each recorded kind process to the non-deterministic processes of `ca-canary` (`rholang/src/rust/interpreter/system_processes.rs:666-670`).
A recorded service gets no cost manager, so it cannot charge phlo.
The shared code turns a failure of the service into a fixed failure reply, so a failure never carries the text of a provider.

The registry seams have this form for three reasons ([decision 145](decision-register.md#decision-145)).
The 32 built-in rows and the two FIPS aliases keep their text, so no built-in URN and no built-in op changes.
A kind writes each row in its own code.
So the constructor of a factory and the handle of a space name no kind ([decision 126](decision-register.md#decision-126)).
The shared code makes each step around a handler, so a kind cannot change the record contract of the non-deterministic processes of `ca-canary`.

*Changed by the base change to `ca-canary` ([decision 157](decision-register.md#decision-157)): a recorded kind process follows the replay pattern of `gpt4`. Before, it followed the record contract of DR-114 of the old base.*

The kind author guide gives the procedure of each row in its sections [3.7](kind-author-guide.md#37-the-registry) to [3.10](kind-author-guide.md#310-the-kind-prelude).

#### N21.3 The kind kit and the kind profiles

The [kind kit](glossary.md#kind-kit) holds the cross-cutting checks of a space family, each in one copy ([decision 146](decision-register.md#decision-146)).
A check reads the texts of a family from its [kind profile](glossary.md#kind-profile), and it reads the family and its qualifiers from the registry.
So the module of the kit names no built-in store and no built-in discipline.
The pinned tests of the suites call the checks for the built-in families.
A kind calls `kind_kit::run` with its rows and its families, and so it gets each check with one line (`rholang/tests/support/kind_kit.rs:1368-1382`).
Table N21.3 lists the six checks.

*Table N21.3. The six checks of the kind kit.*

| Check | Property |
|---|---|
| `check_registry` | The registry passes its check. Its URNs, ops and body refs are unique, and each registered family has a profile. |
| `check_play_replay` | The family program plays without error and delivers each part, and rigged replay reproduces the play. |
| `check_qualifiers` | The factory takes exactly the qualifiers that the registry gives the family, and a `temp` space leaves no channel. |
| `check_checkpoint_reset` | A reset and a restart restore the stored state, and block 2 has one outcome and one cost, warm and cold. |
| `check_merge` | The log of each deploy covers its writes. On a store with the routed layout, two branches merge or race as the counter of the discipline says. |
| `check_cost` | Replay gives the cost of play, each COMM has one record, and warm equals cold. |

A profile has two rows: the row of a store (`StoreProfile`) and the row of a discipline (`DisciplineProfile`).
`Profiles::built_in` holds five store rows and seven discipline rows (`rholang/tests/support/family_programs.rs:434-453`).
`Profiles::of` composes the profile of a family from the two rows that its URN names (`rholang/tests/support/family_programs.rs:469-486`).
So 12 rows give the profiles of the 32 built-in families.
A kind adds one row for each store and each discipline that it brings (`rholang/tests/support/family_programs.rs:457-465`).

Three tests show that the kit is complete and that a kind can use it.
`space_kind_profiles_cover_the_registry` checks that each registered family has a profile, and it pins the count of the families (`rholang/tests/reified_families.rs:904`).
`space_kind_kit_runs_over_each_registered_family` runs the kit over each registered family (`rholang/tests/reified_families.rs:926`).
`a_kind_registered_in_a_test_passes_the_kind_kit` runs the kit over the families of a kind that the test registers (`rholang/tests/reified_kind_plugin.rs:388`).

The kit has this form because a new kind owes the checks of each space family ([decision 146](decision-register.md#decision-146)).
One copy of a check cannot differ between two suites, and a new family gets each check without a new test body.
The rules of a space kind are KR-1 to KR-9, and the [register](decision-register.md#terms-used-in-this-register) defines these labels.
The [specification, section 12](specification.md#12-space-kinds) states the rules, and each check of the kit tests one or more of them.
The [kind author guide, section 8](kind-author-guide.md#8-the-kind-kit) gives the fields of a row and the one call.

## The `ca-canary` base

[Decision 153](decision-register.md#decision-153) moves the base of Reified RSpaces from `feature/cost-accounted-rho` to `ca-canary`.
The sections [Substrate](#substrate) and [Native spaces](#native-spaces) describe the design as the campaign built it on the old base.
The base change revised each passage of those sections that no longer holds.
An italic note "Changed by the base change to `ca-canary`" after such a passage says what holds now, and it links the decision that changed it.
This section describes what the base change adds, in seven parts:

1. [CA1](#ca1-scope-of-the-base-change): the scope of the base change, and the rules that bound it.
2. [CA2](#ca2-rigged-replay-order): the order in which rigged replay runs the space transactions ([decision 156](decision-register.md#decision-156)).
3. [CA3](#ca3-correctness-of-the-rigged-replay-order): the proofs that this order rule is correct.
4. [CA4](#ca4-cost-mapping): how a space operation meters on `ca-canary` ([decision 157](decision-register.md#decision-157)).
5. [CA5](#ca5-base-edit-register): each edit of a file of `ca-canary`, with its reason.
6. [CA6](#ca6-findings-and-limits): the behaviors of `ca-canary` that the design adapts to, and the limits of the design on `ca-canary`.
7. [CA7](#ca7-the-staged-view-on-ca-canary): the staged view, which reads a list of the store only when an operation searches it ([decision 163](decision-register.md#decision-163)).

The plan of the base change gives the phases of the work [[CAPLAN](decision-register.md#ref-caplan)].
The entry "Labels of decisions 153 to 166" of the [register terms](decision-register.md#terms-used-in-this-register) defines the labels of this section.
Examples are the rulings B1 to B20, the rules R0 to R7, the lemmas L1 to L10 and the cost rules C1.1 to C1.9.

### CA1. Scope of the base change

`ca-canary` replaces `feature/cost-accounted-rho` as the target branch of the cost accounting.
Reified RSpaces had their base on `feature/cost-accounted-rho`, at the merge base `702496775`.
That merge base holds 529 commits that `ca-canary` does not have.
So a merge of the Reified branch into `ca-canary` carries those commits.
A rebase of the 113 Reified commits meets the drift of the base at each commit, and a plain transplant does not build.

The base change ports the net change set `702496775..96e0edbd7`, and not its commits ([decision 153](decision-register.md#decision-153)).
The new branch `ca/feature-reified-rspaces` starts at `4ae48140c`, the head of `origin/ca-canary` when the work started.
A manifest gives each of the 905 files of the change set one class, and Figure CA1.1 shows where each class goes.
The table of [decision 153](decision-register.md#decision-153) gives the rule of each class.
The branch `feature/reified-rspaces` stays unchanged on origin, as the record of the work on the old base.
So a file of class E is not deleted: it stays on that branch, and the manifest gives its reason.

![A flow from left to right. The old merge base 702496775 on feature/cost-accounted-rho leads to the head 96e0edbd7 of feature/reified-rspaces, which stays unchanged on origin. The net change set 702496775..96e0edbd7 of 905 files goes into a manifest, which gives each file one of six classes: A, carry, 385 files; B, carry and edit, 249 files; C, merge, 80 files; D, re-home, 16 files move and 29 edits drop; E, do not move, 145 files; F, restore, the one file space_replay.rs. Classes A, B, C, D and F go to the layered commits of the new branch ca/feature-reified-rspaces. Class A is copied from 96e0edbd7, class B is copied and then revised, class C is merged three ways with the text of ca-canary, the rule of class D moves to its site on ca-canary, and class F is restored from 6bf10a721 with the new order rule. A dashed arrow shows that class E stays on the old branch. The new branch starts at 4ae48140c of origin/ca-canary. In rholang-rs, the parser commit 9b98463 on feature/reified-rspaces-ca-canary ports the Reified syntax 6548aec onto 00708d18, the parser pin of ca-canary, and Cargo.toml of the new branch pins 9b98463.](diagrams/65-base-change-port.svg)

*Figure CA1.1. Source: [diagrams/65-base-change-port.puml](diagrams/65-base-change-port.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### CA1.1 The rules that bound the base change

The user gave the rulings B1 to B20 during the base change.
Decisions [153](decision-register.md#decision-153) to [163](decision-register.md#decision-163) record each ruling that changes the design.
[Decision 165](decision-register.md#decision-165) records ruling B20, which changes the bench contract.
Decisions [164](decision-register.md#decision-164) and [166](decision-register.md#decision-166) record choices of the test harness that ruling B8 settles.
Five rules bound every part of this section:

1. Reified RSpaces adapt to `ca-canary`, and not the reverse (ruling B8).
2. The metering code of `ca-canary` does not change. A space operation meters as the host operation of `ca-canary` that it is ([decision 157](decision-register.md#decision-157)).
3. The consensus protocol changes only where Reified RSpaces cannot work without the change. The [base edit register](#ca5-base-edit-register) gives the reason for each edit of a file of `ca-canary`.
4. A deploy that names no Reified URN and uses no Reified syntax keeps its bytes, its cost, its verdict and its event log. Decisions [155](decision-register.md#decision-155), [157](decision-register.md#decision-157) and [161](decision-register.md#decision-161) give this rule.
5. Each change is a proper solution: no workaround, no extra feature and no added randomness (ruling B4).

When a behavior of `ca-canary` limits Reified RSpaces, rule 1 keeps the behavior, and the design adapts to it.
[CA6](#ca6-findings-and-limits) lists each such behavior with its effect and its evidence.

#### CA1.2 What changes from the old base

Table CA1.1 lists each area of the design that the base change changed.
The column "Part" names the part of this section that gives the design of the area.

*Table CA1.1. The areas of the design that the base change changed.*

| Area | On the old base | On `ca-canary` | Decision | Part |
|---|---|---|---|---|
| Execution of spaces | Native play and native replay, ordered by the operation journal ([decision 90](decision-register.md#decision-90), [decision 92](decision-register.md#decision-92)) | The play of `ca-canary`, and its rigged replay, ordered by the rigged log. A job whose staging fails commits what it staged, and then it raises the error | [156](decision-register.md#decision-156), [158](decision-register.md#decision-158) | [CA2](#ca2-rigged-replay-order), [CA3](#ca3-correctness-of-the-rigged-replay-order) |
| Metering | The accounting observer, the cost authority and the cost stack, with the budget type `RuntimeBudget` | The functions of `ChargingRSpace` and `RSpace` in the order of a host operation, with `CostManager` and the seal of each record | [157](decision-register.md#decision-157) | [CA4](#ca4-cost-mapping) |
| Volatile sweep | The sweep removes the data, the waiting continuations and the join records | The sweep removes the data rows only | [159](decision-register.md#decision-159) | [CA6](#ca6-findings-and-limits) |
| Parser | The commit `6548aec` of `rholang-rs`, through a local `[patch]` entry | The commit `9b98463` of the branch `feature/reified-rspaces-ca-canary`, pinned in `Cargo.toml` | [154](decision-register.md#decision-154) | None |
| Data model | Field numbers 44 and 45, and one change of every state root | Field numbers 47 and 48, flags for each new field, and the bytes of ordinary terms unchanged | [155](decision-register.md#decision-155) | None |
| Base files | Edits of 125 base files, 45 of which `ca-canary` does not have | Only the edits of `ca-canary` files that Reified RSpaces cannot work without, each with its reason | [153](decision-register.md#decision-153), [157](decision-register.md#decision-157) | [CA5](#ca5-base-edit-register) |
| Staged view | The first access of a channel copied each record of its list into the view | A list reads the store at its first search only, and it shares the records of the store | [163](decision-register.md#decision-163) | [CA7](#ca7-the-staged-view-on-ca-canary) |

Some mechanisms of the old base have no counterpart on `ca-canary`, so they stay on `feature/reified-rspaces` (class E).
Examples are the native replay host, the owner rows and the owner funding, and the refusal records of native replay ([decision 123](decision-register.md#decision-123), [decision 124](decision-register.md#decision-124)).
The TLA+ modules `NativeReplay.tla`, `SpaceReplayOrder.tla` and `SpaceOwnerRows.tla` also stay there.
The new module `RiggedSpaceReplayOrder.tla` checks the order rule of [CA2](#ca2-rigged-replay-order) in their place.

One helper of the old base moves into the branch.
`ca-canary` has no fallible heap sort, so the sort of `shared/src/rust/fallible_sort.rs` of the old base is now `rholang/src/rust/interpreter/spaces/fallible_sort.rs`.
The crate `shared` of `ca-canary` then stays unchanged.
The PathMap adapter, the PathMap delivery and the exact tensor core call the sort.

#### CA1.3 How to read the earlier sections

The earlier sections keep their structure, their part names and their anchors, so the links of other documents stay valid.
Their history also stays: a measurement of the old base stays as a measurement of the old base.
For example, part [N14](#n14-decision-47-spaces-in-native-execution) describes native play and native replay, which `ca-canary` does not have.
Its notes say what holds now: the play host `rspace++/src/rspace/rspace/space_play.rs` and the rigged-replay host `rspace++/src/rspace/replay_rspace/space_replay.rs` run each space job.
A citation that starts with a commit, for example `96e0edbd7:rspace++/src/rspace/space_matcher.rs:351-360`, names the file at that commit.
The earlier sections use this form only for code that the branch does not hold.

#### CA1.4 The working decisions of the port

In its phases M5 and M6 [[CAPLAN](decision-register.md#ref-caplan)], the port made choices about the code.
It gave these choices the working labels D9 to D31.
The comments of the Rust code cite 15 of these labels in 88 places, for example "decision D18".
Diagrams 18 and 22 and the model map `formal/reified-rspaces-model-map-ca.json` also cite some of them.
Each working decision applies a rule of this section or an entry of the register to the code.
Table CA1.2 states each working decision that a comment, a diagram or the model map cites.

The table also names the rule that each decision applies, the part of this document that gives the rule, and the entry of the register.
The other working labels have no citation, so the table does not hold them.
The items D1 to D7 of [decision 19](decision-register.md#decision-19) are another set, and the formal files cite them in the same form, for example "decision D3".
The working labels start at D9, so the two sets do not overlap.
The defects D1 to D13 of the [ledger labels](decision-register.md#terms-used-in-this-register) are a third set, and no comment cites them as decisions.

*Table CA1.2. The working decisions that the code, the diagrams and the model map cite.*

| Label | Statement | Rule and part | Entry |
|---|---|---|---|
| D9 | A plan declares its own first operation $`O(J)`$ from the operation and the config alone, before it reads more than the config (`Discipline::declared`). The bag, set and scan plans and the VectorDB receive declare it | R0, [CA2.3](#ca23-the-rules-r0-to-r7) | [156](decision-register.md#decision-156) |
| D11 | The staging starts with the anchor when the plan declares nothing, or when the record of rigged replay starts with the anchor (`run_plan`) | R0, [CA2.6](#ca26-the-steps-of-a-job) | [156](decision-register.md#decision-156) |
| D13 | A job that charged its first row and did not use that charge re-issues its operation as precharged (`JobCharges::first_unused`) | C1.1, step 1 of [CA2.6](#ca26-the-steps-of-a-job) | [157](decision-register.md#decision-157) |
| D15 | The seq claims of a program job open after CHECK-READY (`run_plan`) | Step 3 of [CA2.6](#ca26-the-steps-of-a-job) | [156](decision-register.md#decision-156) |
| D17 | The plan gives each row that it stages one class: host, re-issue or restore (`RowClass`). The class selects the host form of the charge of the row | C1.1, [CA4.3](#ca43-the-rules-c11-to-c19-as-built) | [157](decision-register.md#decision-157) |
| D18 | A fire site tests the exclusion (`Cx::excludes`) after each check that can refuse or fail the fire: the match, the guard and the theory. An excluded fire stores the datum or parks the continuation at its place, and the plan ends | R5 and R7, [CA2.3](#ca23-the-rules-r0-to-r7) | [156](decision-register.md#decision-156) |
| D20 | When the meter refuses the hold of the COMMs of an allocation, the job stores its anchor alone, and the result is `Allocated::Withheld`. The body of the `new` does not run, and `gensym` sends no reply | R7, [N11.6](#n116-the-allocator-and-the-array-and-vector-stores) | [156](decision-register.md#decision-156) |
| D21 | A creation never parks. On an honest log it has no predecessor, so a creation that is not ready in rigged replay fails with `RowDivergence` of its first operation | R1 and R2, [CA2.7](#ca27-parked-jobs-and-their-wake) | [156](decision-register.md#decision-156) |
| D24 | The job charges the nesting checks and the issue of its first row in `prepare_collection_op`, after the declaration and before the classification. So this charge comes before CHECK-READY | C1.1, step 1 of [CA2.6](#ca26-the-steps-of-a-job) | [156](decision-register.md#decision-156), [157](decision-register.md#decision-157) |
| D26 | At the end of a staging, the transaction commits at least its first row. Under the v6 meter, a refused hold excludes the last fire of the program, and the plan stages again. With no such fire left, the job stores the anchor alone (`hold_staging`) | R6 and R7, [CA2.6](#ca26-the-steps-of-a-job) | [156](decision-register.md#decision-156), [158](decision-register.md#decision-158) |
| D27 | A receipt of the stored anchor alone gives no effect, no fire and no re-issue (`finish_plan`) | R7, [CA2.6](#ca26-the-steps-of-a-job) | [156](decision-register.md#decision-156) |
| D28 | Under a firing, the agent charges the first row of a space operation at its deferral (`SpaceAgent::charge_first_row` and `SpaceAgent::charge_first_allocation_row`). When the job runs, it charges nothing more for that row | C1.4, [CA4.3](#ca43-the-rules-c11-to-c19-as-built) | [157](decision-register.md#decision-157) |
| D29 | The play commit computes the search works of a transaction only when the transaction prices its searches (`SpaceOpCharges::prices_searches`) | C1.5, [CA4.3](#ca43-the-rules-c11-to-c19-as-built) | [157](decision-register.md#decision-157) |
| D30 | The test oracle of the substrate suites removes the records of one fire as the host of `ca-canary` removes them, lowest index first (`remove_bound_records`) | Item 2 of [CA6.1](#ca61-behaviors-of-ca-canary-that-the-design-adapts-to) | None, because it is a choice of the tests |
| D31 | The search of a space tests a guard with `guard_holds` (base edit E8), and not through the matcher of the runtime. So a test matcher counts only the spatial matches of a space operation | C1.2, [CA4.3](#ca43-the-rules-c11-to-c19-as-built) | [157](decision-register.md#decision-157) |

### CA2. Rigged replay order

This section gives the order rule under which the rigged replay of `ca-canary` replays the space transactions of one deploy.
[Decision 156](decision-register.md#decision-156) states the rule, and [decision 158](decision-register.md#decision-158) revises its rule R6.
[CA3](#ca3-correctness-of-the-rigged-replay-order) proves the rule, and [CA4](#ca4-cost-mapping) gives the charges of each step.
The TLA+ module `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla` models the rule [[Lam94](#ref-lam94)].
[CA3.17](#ca317-the-model-and-its-controls) maps its invariants and its controls to the lemmas.

#### CA2.1 The problem

A space operation tests the state of its space.
Examples are an occupied cell, a full capacity and the membership of a set.
Other examples are the minimum of a priority queue, a vector search, a scan and a join.
So when two transactions of one space conflict, their commit order decides their outcomes.

The scenario `dup` of the TLA+ module gives an example.
Jobs $`J_1`$ and $`J_2`$ offer the same element $`e`$ to a set, and play commits $`J_1`$ first.
$`J_1`$ stores $`e`$.
$`J_2`$ finds $`e`$, stages nothing, and commits only its anchor (rule R0).
If replay commits $`J_2`$ first, then $`J_2`$ stores $`e`$, and the events of replay differ from the log.

- Ordinary Rholang has no test for absence, so its rigged replay is confluent.
  Rigged replay fixes the pairs of the COMMs, but it does not fix the order of the transactions.
- On the old base, the operation journal fixed that order ([decision 92](decision-register.md#decision-92)).
  `ca-canary` has no journal and no native execution of spaces ([decision 156](decision-register.md#decision-156)).
- The [rigged log](glossary.md#rigged-log) holds the order.
  Each space transaction locks its channels, and it appends its events inside its locked commit.
  So two transactions that share a channel appear in the log in their commit order (lemma L1 of [CA3.6](#ca36-lemma-l1-contiguity)).
- The design uses only ordinary events.
  It adds no record kind, no protobuf field and no change of Casper.

#### CA2.2 Terms and symbols

Positions count from 0, as in the code.
The terms below hold in CA2 and in CA3, and [CA3.2](#ca32-definitions) adds the terms of the proofs.

**Events and logs.**

- An IO event is a produce event or a consume event of the [event log](glossary.md#event-log).
  A [COMM event](glossary.md#comm-event), or COMM, records one fire: a consume and the produces that it took.
- The event hash of an IO event is the Blake2b-256 hash of its source.
  A channel hash is the hash of one channel that an event names.
- The [rigged log](glossary.md#rigged-log) $`\ell`$ is the event log of the [play](glossary.md#play) of one user deploy, as `rig` receives it in [replay](glossary.md#replay).
  An honest log is that log, unchanged.
- A position is an index of $`\ell`$.
  A position is used when a committed replay row of a space job consumed it.
  Host operations use no position.
- The replay data is the table `replay_data` of the base.
  `rig` binds each COMM of the log to its IO events, and a fire removes the bindings of its COMM (`rspace++/src/rspace/replay_rspace.rs:416-421` and `rspace++/src/rspace/replay_rspace.rs:1113-1146`).
  So the replay data holds the COMMs that replay has not fired yet.

**Phlo and meters.**

- [Phlo](glossary.md#phlo) measures the cost of a deploy.
  The phlo limit $`\Lambda`$ is the phlo that the deploy may spend.
- A deploy runs out of phlo when a charge of its cost manager fails with `OutOfPhlogistonsError` (fact F19 of [CA3.4](#ca34-facts)).
- The legacy meter charges the search work of each operation in play, inline.
  Legacy replay charges no search inline, and it prices the searches of play from the log after the evaluation.
- The v6 meter makes searches free, so it neither charges them nor walks them (`casper/src/rust/v6/executor.rs:259-270`).
- The search walk is that walk of legacy replay over the log of play (`search_work`, `rspace++/src/rspace/replay_rspace.rs:447-485`).
  The walk notes of an IO event are the values that the walk reads for it (`rspace++/src/rspace/search_charge.rs:183-205`).
  They are the channel and the data sizes of a produce, or the receive of a consume.
  Replay records the notes of an event when it uses the IO row of that event.

**Jobs, locks and states.**

- A space job is the task that runs one space operation.
  It commits at most one [space transaction](glossary.md#space-transaction) (`rholang/src/rust/interpreter/spaces/generic.rs:32-34`).
  So this section names a job and its transaction by one letter.
- A [lock stripe](glossary.md#lock-stripe) is one of 4096 mutexes, and a channel takes the stripe of its hash (`rspace++/src/rspace/striped_locks.rs:14-29`).
- Phase A locks the stripes of the own keys of a transaction.
  For a collection operation these are $`C(\mathit{sid})`$, $`S(\mathit{sid})`$, $`S(\mathit{sid},k)`$ and $`D(\mathit{sid},k)`$ (`rholang/src/rust/interpreter/spaces/generic.rs:9-19`).
- The join closure of a collection is the connected component of its data channel in the join graph.
  The [join scope](glossary.md#join-scope) of a transaction is the join closure that its classification reads under phase A.
- Phase B locks the stripes of the own keys and of the join scope, in one sorted call.
  The [lock-key set](glossary.md#lock-key-set) $`F(T)`$ of $`T`$ is the set of channels that phase B covers (`rspace++/src/rspace/space_store_handle.rs:4140-4157`).
- The readable state of a channel is its data, its waiting continuations and its join groups in the hot store.
- An attempt of a job is one run of the job up to the result of its CHECK-READY, and through its commit when CHECK-READY passes.

**Rows, records and tickets.**

- The [anchor](glossary.md#anchor) of $`J`$ is a consume of the persistent [config record](glossary.md#config-record) on $`C(\mathit{sid})`$ that does not peek.
  Its identity depends only on the [random state](glossary.md#random-state) and the stored [seal](glossary.md#seal) of $`J`$ (`rholang/src/rust/interpreter/spaces/anchor.rs:1-6`).
  Its COMM leaves the config record in place, so it changes no data of the space (`rholang/src/rust/interpreter/spaces/anchor.rs:21-22`).
- The [declared source](glossary.md#declared-source) of $`J`$ is the identity of the own first operation of its plan.
  The job declares it before it reads any state (`rspace++/src/rspace/space_store_handle.rs:4176-4193`).
- The first row of $`J`$ is its anchor or its declared operation.
  Both are known before the job reads the state.
- A row of an operation is its IO position, with the position of the COMM that the operation triggered.
  A stored row has no COMM, and a matched row has one (`RowOutcome` and `RecordedRow`, `rspace++/src/rspace/space_store_handle.rs:71-96`).
- The record of a job is the list of the positions of the events that its commit appended in play.
  The job of a position is the job whose play commit appended it.
- The cursor of a replay transaction tells where its next row is (`ReplayCursor`, `rspace++/src/rspace/space_store_handle.rs:2418-2440`).
- A [ticket](glossary.md#ticket) records a replay job that has not finished (`rspace++/src/rspace/replay_rspace/space_replay.rs:109-133`).
  A parked ticket waits for positions on its channels, and it holds the waker of its job.
  A woken ticket gave up its waker, and it stays until the first row of its job commits.
  A dormant ticket has no first row.
  A cut ticket belongs to a job whose record ended before its last operation.

Table CA2.1 gives the symbols of CA2 and CA3.

| Symbol | Meaning |
|---|---|
| $`\ell`$, $`L`$ | The rigged log of one user deploy, and its number of events |
| $`q`$, $`\ell[q]`$ | A position with $`0 \le q < L`$, and the event at $`q`$ |
| $`\mathit{ch}(q)`$ | The set of the channel hashes that $`\ell[q]`$ names. A produce names its channel, a consume its channels, and a COMM the channels of its consume and of its produces |
| $`\mathit{sid}`$, $`k`$ | The id of a space, and the key of one collection of that space |
| $`C(\mathit{sid})`$, $`S(\mathit{sid})`$, $`H(\mathit{sid})`$ | The config channel, the space counter and the handle channel of the space $`\mathit{sid}`$ |
| $`S(\mathit{sid},k)`$, $`D(\mathit{sid},k)`$ | The collection counter and the data channel of the collection $`k`$ |
| $`J`$, $`T`$, $`U`$, $`V`$, $`W`$ | Space jobs, or the transactions that they commit |
| $`F(T)`$ | The lock-key set of $`T`$ |
| $`A(J)`$, $`O(J)`$ | The event hash of the anchor of $`J`$, and of its declared source when its plan declares one |
| $`p(J)`$ | The first row position of $`J`$, which rule R1 locates |
| $`\mathit{Used}`$ | The set of used positions |
| $`\mathrm{NEED}(c, p)`$ | The number of positions below $`p`$ whose events name the channel $`c`$ |
| $`\mathit{prefix}[c]`$ | The number of used positions whose events name $`c`$ |
| $`\ell \vert_K`$ | The projection of $`\ell`$ on a set $`K`$ of channels: the positions $`q`$ with $`\mathit{ch}(q) \cap K \neq \emptyset`$, in log order |
| $`\Lambda`$ | The phlo limit of the deploy |
| $`n`$ | The number of space jobs that run CHECK-READY in one replay |
| $`f`$ | The size of the largest lock-key set |
| $`a`$ | The largest number of channels that one event names |
| $`g_J`$ | The number of channels that enter the lock-key sets of $`J`$ after its first attempt |

#### CA2.3 The rules R0 to R7

Each rule names the code that implements it.
Rules R0, R6 and R7 are the only changes of the events of play, and [CA2.8](#ca28-why-the-anchor-rule-changes-play-events) gives the reason for R0.

- **R0 Anchor.** A transaction stages its anchor first.
  A plan that declared its own first operation, and that stages exactly that operation first, stages no anchor.
  - The scan, bag and set plans and the VectorDB receive declare their first operation (`rholang/src/rust/interpreter/spaces/disciplines/scan.rs:174-204`, `rholang/src/rust/interpreter/spaces/disciplines/bag.rs:100-110`, `rholang/src/rust/interpreter/spaces/disciplines/set.rs:148-159`, `rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:381-391`).
    A settle, a join and a VectorDB send declare nothing.
  - These disciplines use no counter (`rholang/src/rust/interpreter/spaces/disciplines/bag.rs:40`, `rholang/src/rust/interpreter/spaces/disciplines/set.rs:83`, `rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:242`).
    The counter kinds, the settle jobs and the allocations stage their anchor first.
  - `prepare_collection_op` declares the source before the classification reads the joins (`rholang/src/rust/interpreter/spaces/generic.rs:3042-3067`).
    A plan without a declaration stages its anchor before the plan runs (`stage_from_start`, `rholang/src/rust/interpreter/spaces/generic.rs:3344-3358`).
  - In rigged replay, a declared plan also stages its anchor first when its record starts with the anchor (the flag `eager`, `rholang/src/rust/interpreter/spaces/generic.rs:3252-3257`).
  - `Cx::anchor_before` stages the anchor before a first operation that is not the declared one (`rholang/src/rust/interpreter/spaces/generic.rs:1668-1689`).
    A re-offer of a stored persistent record is never the job's own, so it comes after the anchor (`rholang/src/rust/interpreter/spaces/anchor.rs:115-130`).
  - The creation of a space declares its config produce (`rholang/src/rust/interpreter/spaces/generic.rs:4179`).
    The commit refuses a first operation that is not the job's own (`rspace++/src/rspace/space_store_handle.rs:3826-3836`).
- **R1 Locate.** The candidates of $`J`$ are $`A(J)`$, and $`O(J)`$ when the plan declares it.
  The first row $`p(J)`$ is the earliest unused position whose IO event has a candidate hash.
  Without such a position, $`J`$ keeps a dormant ticket that never wakes (`OrderState::locate`, `rspace++/src/rspace/replay_rspace/space_replay.rs:232-239`).
- **R2 Predecessors.** $`T`$ commits only when each position below $`p(T)`$ whose event names a channel of $`F(T)`$ is used (`OrderState::check_ready`, `rspace++/src/rspace/replay_rspace/space_replay.rs:266-293`).
- **R3 Exactness.** The staged rows of $`T`$ follow $`\ell \vert_{F(T)}`$ from $`p(T)`$ (`row_positions`, `rspace++/src/rspace/replay_rspace/space_replay.rs:295-332`).
  - A staged outcome that differs from its row fails with `ReplayDivergence` before any effect ([decision 36](decision-register.md#decision-36), `check_outcome`, `rspace++/src/rspace/replay_rspace/space_replay.rs:685-699`).
  - A stage call whose row does not fit its outcome, or that finds no row, ends the record (`cursor_step`, `rspace++/src/rspace/space_store_handle.rs:2697-2767`).
  - The record ends normally only after a stored leading anchor that parked (rules R6 and R7).
    Any other early end applies the cut rule of [CA2.6](#ca26-the-steps-of-a-job), and base edit E4 reports the cut ticket.
- **R4 Coverage.** By R0, the first event of a transaction is its anchor on $`C(\mathit{sid})`$ or its declared event on its data channel.
  Each transaction locks $`C(\mathit{sid})`$ and its data channel, and phase B adds the channels of its join closure.
  Lemma L2 ([CA3.7](#ca37-lemma-l2-coverage)) proves the order that this gives.
- **R5 Admission.** Rigged replay stages a fire only when the recorded row of its trigger holds that COMM (`Cx::excludes`, `rholang/src/rust/interpreter/spaces/generic.rs:1348-1373`).
  A plan whose fire is excluded stores or parks instead (`rholang/src/rust/interpreter/spaces/generic.rs:48-61`).
  Rigged replay never refuses a COMM for funding (`play_meter`, `rholang/src/rust/interpreter/reified/charges.rs:252-257`).
- **R6 Failure trace, as [decision 158](decision-register.md#decision-158) revises it.** A job whose staging raises an error after CHECK-READY commits the operations that it staged before the error, as play staged them.
  Then it raises the error.
  - A job that staged nothing stores its first row with no COMM: its declared operation, or else its anchor (`stage_first_stored`, `rholang/src/rust/interpreter/spaces/generic.rs:3501-3521`).
  - The transaction commits, and its finish raises the error (`stage_failure`, `rholang/src/rust/interpreter/spaces/generic.rs:3523-3535`).
  - A check that reads only the config and the input runs before CHECK-READY in both modes, so its failure needs no record.
- **R7 Refused transaction.** In play under the v6 meter, the job first holds the needs of the staged COMMs, also after a staging error of rule R6.
  A refused hold refuses the whole transaction (`hold_staging`, `rholang/src/rust/interpreter/spaces/generic.rs:3381-3443`).
  - When a fire of the program is left, the plan excludes the last such fire and stages again (`rholang/src/rust/interpreter/spaces/generic.rs:3422-3433`).
  - When no such fire is left, the job stores its anchor alone with no COMM (`rholang/src/rust/interpreter/spaces/generic.rs:3434-3440`).
    The job then raises the error of its last staging when that staging failed, and otherwise it ends.
    The body of a stored anchor has no effect when it fires (`rholang/src/rust/interpreter/spaces/anchor.rs:40-44`).
  - Rigged replay finds the stored row of the anchor, and the anchor parks on it (`rholang/src/rust/interpreter/spaces/anchor.rs:369-375`).
    The cursor becomes `Free`, and the record ends normally after that row (`mark_leading_anchor`, `rspace++/src/rspace/space_store_handle.rs:4302-4334`).
  - The cursor `Free` follows no row, so replay stages no fire after the anchor (`cursor_step`, `rspace++/src/rspace/space_store_handle.rs:2697-2767`).
    When the last staging of play failed, the staging of replay raises the same error, and `stage_failure` commits the stored anchor and raises the error.

#### CA2.4 The order state

One order state exists for each `rig` (base edit E3).
It lives in `ReplayRSpace` behind a `RwLock`, so CHECK-READY and the row lookups read it under shared access (base edit E2).
PARK, CUT and COMMIT-ROW take its write lock.
Table CA2.2 gives its fields (`OrderState`, `rspace++/src/rspace/replay_rspace/space_replay.rs:135-163`).

| Field | Content | Rule |
|---|---|---|
| `events` | The event at each position: a produce or a consume with its hash, or a COMM with its trigger | R3 |
| `channels` | The sorted channel hashes $`\mathit{ch}(q)`$ of each position | R2 |
| `by_event` | Each IO event hash to its ascending positions, with the index `first_unused` of the first unused one (`EventRun`) | R1 |
| `by_chan` | Each channel hash to the ascending positions whose events name it | R2, R3 |
| `used` | One bit for each position (`UsedPositions`) | R2, R3 |
| `prefix` | Each channel hash to its count of used positions | R2 |
| `waits` | Each channel hash to an ordered map from a needed count to the first rows of the parked tickets | PARK |
| `tickets` | The parked, woken and cut tickets, by first row, each with its waker (`HeldTicket`) | E4 |
| `dormant` | The dormant tickets, which have no first row | E4 |

The trigger of a COMM is the latest position before it of an IO event of one of its participants.
That is the rule of `walk.comm` in the search walk, so both readers of the log agree on it.
The order state indexes every position, also the positions of host events.
Host replay does not use the order state, so a host position stays unused.
No host event names a channel of a lock-key set, except a handle channel after the creation of its space (premise P11 of [CA3.3](#ca33-premises)).
So host positions never change the result of CHECK-READY.

#### CA2.5 The algorithms

The algorithms follow the literate form of Knuth [[Knu84](#ref-knu84)] and the notation of [Table S5.0](#s5-algorithms).
Each algorithm gives its purpose, then each of its steps with the reason for the step, and then its pseudocode.
The pseudocode names the Rust items in its comments.

##### BUILD

BUILD makes the order state of one rigged log, with no position used (`OrderState::build`, `rspace++/src/rspace/replay_rspace/space_replay.rs:166-230`).

1. BUILD preallocates the lists `events` and `channels` for $`L`$ positions, because it knows their final length.
2. BUILD reads the log once, in order. An IO event adds its position to the run of its hash, and it becomes the latest position of that hash.
3. A COMM takes as its trigger the largest latest position of its participants. A COMM names the channels of its consume and of its produces.
4. The names of each position are sorted without repeats. The position then joins the list `by_chan` of each name, so each list stays ascending.
5. The bit set `used` gets $`L`$ bits, and the other fields start empty.

```text
BUILD(ℓ):
    events, channels ← lists with room for L entries             ▷ step 1
    for q ← 0 to L − 1:
        if ℓ[q] is an IO event with hash h:                         ▷ step 2
            append q to by_event[h].positions;  latest[h] ← q
            names ← the channel hashes of ℓ[q]
        else:                                                       ▷ step 3: a COMM
            trigger ← max { latest[h] | h is the hash of a participant of ℓ[q] }
            names ← the consume channels and the produce channels of ℓ[q]
        sort names and drop repeats                                 ▷ step 4
        for c ∈ names: append q to by_chan[c]
        events[q], channels[q] ← the event, names
    used ← L zero bits;  prefix, waits, tickets, dormant ← empty     ▷ step 5
```

##### LOCATE and NEED

LOCATE gives the first row of a job by rule R1 (`OrderState::locate`, `rspace++/src/rspace/replay_rspace/space_replay.rs:232-239`).

1. The job key holds the anchor hash and the declared hash (`JobKey`, `rspace++/src/rspace/space_store_handle.rs:120-134`).
2. For each candidate hash, the run of the hash gives its first unused position in $`O(1)`$, through the index `first_unused`.
3. The smallest of these positions is the first row. No position gives a dormant ticket.

NEED counts the positions below a position that name a channel (`OrderState::need`, `rspace++/src/rspace/replay_rspace/space_replay.rs:241-247`).
It makes one binary search in the ascending list of the channel.

```text
LOCATE(job):                                                  ▷ OrderState::locate
    return min { by_event[h].positions[by_event[h].first_unused] | h ∈ {A(J), O(J)}, the entry exists }
                                                                    ▷ none when no entry exists

NEED(c, p):                                                   ▷ OrderState::need
    return the number of entries of by_chan[c] below p               ▷ partition_point
```

##### CHECK-READY

CHECK-READY decides whether a job may commit by rule R2 (`HostTxn::check_ready`, `rspace++/src/rspace/space_store_handle.rs:4195-4234`).
It runs after phase B, so the lock-key set is final, and before any staging (`rholang/src/rust/interpreter/spaces/generic.rs:3234-3236`).

1. In play, CHECK-READY does nothing, because play records its own log.
2. It refuses a transaction that does not hold phase B, because the key set is not final before phase B.
3. It builds the job key from the hash of the anchor and the declared hash. A job with neither fails with `InvalidOperation`.
4. Under the read lock of the order state, LOCATE gives the first row. Without one, the job gets a dormant ticket (`OrderState::check_ready`, `rspace++/src/rspace/replay_rspace/space_replay.rs:266-293`).
5. Each channel $`c`$ of $`F(T)`$ with $`\mathit{prefix}[c] < \mathrm{NEED}(c, p)`$ is missing. The ticket keeps each missing channel with its needed count, and the job fails with `NotReady`.
6. With no missing channel, the transaction keeps the job key and the first row as the base of its cursor.

A job that is not ready drops its transaction with its stripes, so it holds no stripe while it waits.
Lemma L4 ([CA3.9](#ca39-lemma-l4-in-order-use)) proves that the used positions of each channel form a prefix of its list.
So the test of step 5 holds exactly when every position below $`p`$ on $`c`$ is used.

```text
CHECK-READY(J, anchor):                                       ▷ HostTxn::check_ready
    if mode = Play: return Ready                                     ▷ step 1
    require phase B is held   ▷ InvalidOperation                     ▷ step 2
    job ← (hash(anchor), declared hash)                              ▷ step 3, JobKey
    require job names a candidate   ▷ InvalidOperation
    under the read lock of the order state:                          ▷ OrderState::check_ready
        p ← LOCATE(job)                                              ▷ step 4
        if p = none: fail NotReady(dormant ticket of job)
        missing ← [(c, NEED(c, p)) | c ∈ F(T), prefix[c] < NEED(c, p)]   ▷ step 5
        if missing ≠ []: fail NotReady(ticket(job, p, missing))
    ready ← (job, p)                                                 ▷ step 6: the cursor base
```

##### ROW and CURSOR-STEP

ROW gives the recorded row of one staged operation by rule R3 (`row_positions` and `recorded_row`, `rspace++/src/rspace/replay_rspace/space_replay.rs:295-332` and `rspace++/src/rspace/replay_rspace/space_replay.rs:576-615`).

1. The first operation takes its row at the first row $`p(J)`$. Each later operation takes the next position of $`\ell \vert_{F(T)}`$ after the last row.
2. The event there must be the unused IO event of the operation. Otherwise no row fits, and the record ends.
3. The row is matched when the next position of the projection is an unused COMM whose trigger is the row. Otherwise the row is stored.
4. The cursor step compares the row with the staged outcome (`cursor_step`, `rspace++/src/rspace/space_store_handle.rs:2697-2767`). A store or a park fits a stored row, and a fire fits a matched row.
5. A row that does not fit ends the record at its COMM row and keeps its IO position in `ended_io`. No row ends the record with no IO position.
6. Both ends answer `RecordEnded`, and the core keeps the first operation that ended the record (`keep_ended`, `rspace++/src/rspace/space_store_handle.rs:2775-2782`).

The cursor states are `Unread`, `Anchored`, `Following`, `Free` and `Ended` (`ReplayCursor`, `rspace++/src/rspace/space_store_handle.rs:2418-2440`).
`Free` follows a stored leading anchor, and it gives each later operation no row and no COMM (rule R5).
`Ended` fails each later stage call with `RecordEnded`.

```text
ROW(source, after, base, F):                                  ▷ OrderState::row_positions
    at ← base if after = none, else the next position of ℓ|F after after   ▷ step 1
    require ℓ[at] is the IO event of source and at ∉ Used   ▷ else: no row   ▷ step 2
    next ← the next position of ℓ|F after at
    if next ∉ Used and ℓ[next] is a COMM with trigger at: return (at, Matched(next))   ▷ step 3
    return (at, Stored)

CURSOR-STEP(source, fires):                                   ▷ TxnCore::cursor_step
    if cursor = Ended: fail RecordEnded
    if cursor = Free: return no row
    row ← ROW(source, the last row, p(J), F(T))
    if row is Stored and not fires, or row is Matched and fires: return row   ▷ step 4
    cursor ← Ended                                                   ▷ step 5
    if row exists: ended_io ← row.at                                 ▷ the record ended at the COMM row
    fail RecordEnded                                                 ▷ step 6: keep_ended
```

##### PARK

PARK keeps a ticket that waits, under the write lock of the order state (`OrderState::park`, `rspace++/src/rspace/replay_rspace/space_replay.rs:390-428`).

1. A dormant ticket has no first row. PARK keeps it and drops its waker, so it never wakes.
2. PARK forgets the earlier ticket of the same first row, with its wait entries (`OrderState::forget`, `rspace++/src/rspace/replay_rspace/space_replay.rs:369-388`).
3. It drops each missing channel whose needed count the prefix now meets. Commits can run between CHECK-READY and PARK, so this check makes the park atomic.
4. With no missing channel left, PARK returns the waker in `Retry`. The caller runs it at once.
5. Otherwise each missing channel gets one wait entry under its needed count, and the ticket keeps the waker.

```text
PARK(ticket, waker):                                          ▷ OrderState::park
    if ticket has no first row:                                      ▷ step 1
        append ticket to dormant;  drop waker;  return Parked
    p ← the first row of ticket
    FORGET(p)                                                        ▷ step 2
    missing ← [(c, need) ∈ ticket.missing | prefix[c] < need]        ▷ step 3
    if missing = []: return Retry(waker)                             ▷ step 4
    for (c, need) ∈ missing: append p to waits[c][need]              ▷ step 5
    tickets[p] ← (ticket with missing, waker)
    return Parked
```

##### COMMIT-ROW

COMMIT-ROW uses one position and wakes the tickets that the position completes (`OrderState::commit_row`, `rspace++/src/rspace/replay_rspace/space_replay.rs:448-508`).

1. A position out of range, or a position already used, fails with `Inconsistent`. So no position is used twice.
2. The position joins `used`. For an IO event, the run of its hash moves its index past each used position.
3. When the position is the first row of its job, the ticket of the job goes.
4. Each channel of the event counts one more used position.
5. Each wait entry of that channel whose need the new count meets goes. A ticket that loses its last entry gives its waker to the list `wakers` of the commit.

The caller makes the checks of the row and the log of the event first (`apply_produce` and `apply_consume`, `rspace++/src/rspace/replay_rspace/space_replay.rs:775-852` and `rspace++/src/rspace/replay_rspace/space_replay.rs:854-927`).
It records the walk notes of an IO event (`note_produce` and `note_consume`, `rspace++/src/rspace/replay_rspace/space_replay.rs:736-766`).
A fire also removes the bindings of its COMM from the replay data (`rspace++/src/rspace/replay_rspace/space_replay.rs:834` and `rspace++/src/rspace/replay_rspace/space_replay.rs:913`).

```text
COMMIT-ROW(q, first, wakers):                                 ▷ OrderState::commit_row
    require q < L and q ∉ Used   ▷ Inconsistent                      ▷ step 1
    Used ← Used ∪ {q}                                                ▷ step 2
    if ℓ[q] is an IO event with hash h:
        while by_event[h].positions[first_unused] ∈ Used: first_unused ← first_unused + 1
    if first: FORGET(q)                                              ▷ step 3
    for c ∈ ch(q):                                                   ▷ step 4
        prefix[c] ← prefix[c] + 1
        for each entry (need, firsts) of waits[c] with need ≤ prefix[c], lowest need first:
            remove the entry                                         ▷ step 5
            for t ∈ firsts with a ticket: drop (c, need) from its missing list
                if its missing list is empty: move its waker to wakers
```

##### CUT and COMMIT-IO-ROW

CUT keeps the ticket of a job whose record ended early (`OrderState::cut`, `rspace++/src/rspace/replay_rspace/space_replay.rs:430-446`).
It replaces the earlier ticket of the same first row, and it waits on no channel, so it never wakes.

COMMIT-IO-ROW uses the IO row of the operation at which the record ended (`commit_io_row`, `rspace++/src/rspace/replay_rspace/space_replay.rs:626-677`).

1. It checks that the IO position is unused and holds the event of the operation.
2. It logs the event and records its walk notes, as a host operation does.
3. It calls COMMIT-ROW on the IO position. It applies no store and no fire, and it charges nothing.

```text
CUT(ticket):                                                  ▷ OrderState::cut
    if ticket has a first row p: FORGET(p);  tickets[p] ← (ticket with no missing entry, no waker)
    else: append ticket to dormant

COMMIT-IO-ROW(op, q):                                         ▷ ReplayBackend::commit_io_row
    require ℓ[q] is the IO event of op and q ∉ Used   ▷ Inconsistent ▷ step 1
    log the event of op;  record its walk notes                      ▷ step 2
    COMMIT-ROW(q, op is operation 0, wakers)                         ▷ step 3
```

##### AFTER-COMMIT

AFTER-COMMIT runs the wakers that a commit collected, after the commit released its stripes.

1. The commit keeps its stripes and its registration in a `TxnHold`, with the wakers (`commit_holding`, `rspace++/src/rspace/space_store_handle.rs:4343-4368`).
2. When the hold drops, the stripes and the registration drop first. Then each waker runs (`rspace++/src/rspace/space_store_handle.rs:3952-3959`).
3. A failed commit drops its hold on its error path, so the wakers of its committed rows run too.
4. Each waker spawns the step of its job as a task of the deferred-dispatch scope of the deploy. It pushes the handle of that task (`park_space_step`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:1301-1335`).

```text
AFTER-COMMIT(hold):                                           ▷ impl Drop for TxnHold
    drop the stripes and the registration of hold                    ▷ step 2
    for waker ∈ hold.wakers:
        handle ← spawn(DEFERRED_DISPATCHES.scope(scope, step of the job))   ▷ step 4: the waker
        push handle into scope                                       ▷ the drain of inj awaits it
```

##### LEFTOVER

LEFTOVER gives the tickets that are left after the evaluation (`OrderState::leftover`, `rspace++/src/rspace/replay_rspace/space_replay.rs:510-519`).
It lists the tickets with a first row in log order, and then the dormant tickets.
Base edit E4 adds them to the check of `check_replay_data`, which reports them as `UnusedCommEvent` ([CA2.9](#ca29-base-edits-e1-to-e6)).

#### CA2.6 The steps of a job

A space job runs these seven steps in order (`space_job`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:1265-1299`).
Steps 3 and 4 run in rigged replay only.

1. The job declares its own first operation, when its plan has one. Then it runs the nesting checks of its first row and charges its issue (`prepare_collection_op`, `rholang/src/rust/interpreter/spaces/generic.rs:3042-3067`, and `charge_first_row`, `rholang/src/rust/interpreter/spaces/generic.rs:2487-2503`). The first row is known before the job reads the state, so both modes make this charge at the same point of the term.
2. The job runs the checks that read only the config and the input. A failure of such a check needs no record (R6).
3. In rigged replay, the job runs CHECK-READY (`rholang/src/rust/interpreter/spaces/generic.rs:3236`). A job that is not ready parks and holds no task ([CA2.7](#ca27-parked-jobs-and-their-wake)).
4. In rigged replay, the transaction keeps the cursor base $`p(J)`$ for its rows.
5. The plan stages the transaction, with rule R0 for its first operation. In rigged replay, each stage call takes its row (ROW).
6. Rules R6 and R7 decide what the transaction commits (`hold_staging`). In play under the v6 meter, the job holds the needs of the staged COMMs.
7. The commit applies the operations of the transaction in order (`commit_staged`, `rspace++/src/rspace/space_store_handle.rs:3794-3917`). An operation is a produce or a consume, with the COMM that it triggered. For each operation $`i`$:
   1. Step 7.1 runs its nesting checks and charges its issue. Operation 0 skips both, because step 1 made them (`HostCharges::issue`, `rholang/src/rust/interpreter/reified/charges.rs:205-221`).
   2. Step 7.2 logs its event. In rigged replay, it uses its IO row through COMMIT-ROW and records its walk notes.
   3. Step 7.3 charges its search work in play through the charger, when searches are not free ([CA4](#ca4-cost-mapping)).
   4. Step 7.4 applies its COMM or its store. In rigged replay, it uses its COMM row through COMMIT-ROW.
   5. Step 7.5 charges its result (`HostCharges::result`, `rholang/src/rust/interpreter/reified/charges.rs:223-237`).

Step 7 keeps the order of one host operation of `ca-canary`.
That order is the issue charge, the log of the event, the search charge, the effect and the result charge.
Play follows it in `apply_produce` and `apply_consume` (`rspace++/src/rspace/rspace/space_play.rs:148-182` and `rspace++/src/rspace/rspace/space_play.rs:218-265`).
Rigged replay follows it without the search charge (`rspace++/src/rspace/replay_rspace/space_replay.rs:775-852` and `rspace++/src/rspace/replay_rspace/space_replay.rs:854-927`).
The rigged modes give no search work to the commit, because legacy replay prices the searches of play from the log after the evaluation (`rspace++/src/rspace/space_store_handle.rs:2331-2343`).

A parked job wakes into its step, and the step runs the whole job again from step 1 (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1293`).
Step 1 charges nothing the second time, because `JobCharges::charge_first` keeps the first charge of the job (`rholang/src/rust/interpreter/reified/charges.rs:131-147`).
Step 2 repeats its checks, which read only the config and the input.
Rigged replay stages each job once, in its passing attempt.
No meter refuses a hold in replay, and the restage of R-A runs in play only (`rholang/src/rust/interpreter/spaces/generic.rs:1039-1051`).

**The end rule of step 7.**
In rigged replay, let $`k`$ be the index of the first staged operation without a row.
When a stage call ended the record, $`k`$ is the number of staged operations.
The commit then decides as follows (`rspace++/src/rspace/space_store_handle.rs:3813-3916`).

- Without $`k`$, the whole transaction commits.
- Otherwise operations $`0`$ to $`k - 1`$ commit by step 7.
- The record ends normally when $`k = 1`$, the first operation is the leading anchor, its row is stored, and it parked.
  This is the record of rule R7, and of rule R6 for a job without a declaration that staged nothing.
  After that row the cursor is `Free`.
- **The cut rule.** In every other case the commit charges the issue of operation $`k`$.
  When a stage call ended the record at the COMM row of operation $`k`$, COMMIT-IO-ROW uses the IO row of that operation.
  That row applies no store and no fire, and it charges no result.
  Then the job keeps a cut ticket, and the commit fails with `RecordCut`.
- The issue of operation $`k`$ is charged with the class of its row.
  A row past the classes of the plan is a host row (`rholang/src/rust/interpreter/reified/charges.rs:184-186`).
  For $`k = 0`$ the issue reuses the charge of step 1 and charges nothing more (`rholang/src/rust/interpreter/reified/charges.rs:188-201`).
- An issue charge that fails keeps its error, so the job fails with `OutOfPhlogistonsError` at that charge.
- A cut job dispatches nothing, and its job ends with no error (`rholang/src/rust/interpreter/reified/runtime.rs:318-338`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:1282-1285`).

Here is an example of a record that ends at a COMM row on an honest log.
Play logged the event of a counter take, and then it ran out of phlo at its search charge.
Rigged replay must fire the take, and the log holds no COMM for it.
The cut rule keeps that event used, so the search walk finds its notes ([decision 156](decision-register.md#decision-156)).
Table CA3.4 of [CA3.11](#ca311-lemma-l51-the-end-of-a-record) gives every way in which a record of play can end.

```text
JOB(J, op):                                                   ▷ space_job
    ⟨1⟩ declare O(J) when the plan has one;  charge the issue of the first row   ▷ OutOfPhlogistons
    ⟨2⟩ check the config and the input                               ▷ the error of the check
    ⟨3⟩ CHECK-READY(J, A(J))                                         ▷ rigged replay only
        on NotReady(ticket): PARK-STEP(ticket, JOB(J, op));  return Skip
    ⟨4⟩ base ← p(J);  cursor ← Unread                                ▷ rigged replay only
    ⟨5⟩ stage T, its anchor first unless its first operation is O(J) ▷ ROW in rigged replay
    ⟨6⟩ HOLD-STAGING                                                 ▷ R6, R7
    ⟨7⟩ COMMIT(T)

COMMIT(T):                                                    ▷ commit_staged
    k ← the first index without a row;  or |staged| when a stage call ended the record;  or none
    for i ← 0 to (k or |staged|) − 1:
        if i > 0: issue(i)                                           ▷ 7.1
        log the event of i;  in rigged replay COMMIT-ROW(IO row of i) ▷ 7.2
        in play: charge the search works of i                        ▷ 7.3
        apply the store or the COMM of i;  in rigged replay COMMIT-ROW(COMM row of i)   ▷ 7.4
        result(i)                                                    ▷ 7.5
    if k = none: return the receipts
    if k = 1 and the leading anchor is stored and parked: return the receipts   ▷ normal end
    issue(k)                                                         ▷ the cut rule
    if a stage call ended the record and ended_io = q: COMMIT-IO-ROW(operation k, q)
    CUT(ticket(J, p(J)))
    fail RecordCut
```

Figure CA2.1 shows the steps of a job in play and in rigged replay, with the park, the wake and the cut rule.

![Activity diagram of the seven steps of a space job. Step 1 charges the issue of the first row, and a failed charge ends the job with OutOfPhlogistonsError in both modes. Step 2 runs the checks that read only the config and the input. In rigged replay, step 3 runs CHECK-READY after phase B. Without a first row the job keeps a dormant ticket that never wakes. With a missing channel, PARK runs under the write lock and drops the entries that the prefix now meets. If an entry is left, the ticket keeps the waker and the job holds no task until COMMIT-ROW of another job meets the last entry and the waker runs after the stripes of that commit drop. If no entry is left, the waker runs at once. The waker spawns the step into the deferred-dispatch scope, and the step runs the job again from step 1, which charges nothing more. A ready job keeps the cursor base p(J) in step 4. Steps 5 and 6 stage the transaction with the anchor rule R0 and rules R6 and R7. Step 7 commits each operation with its issue charge, its log and COMMIT-ROW of its IO row, the search charge of play, its store or fire with COMMIT-ROW of its COMM row, and its result charge. In rigged replay the end rule then commits the whole transaction, ends the record normally after a stored and parked leading anchor, or applies the cut rule: the issue charge of operation k, COMMIT-IO-ROW when the record ended at a COMM row, a cut ticket and RecordCut.](diagrams/61-rigged-replay-job-steps.svg)

*Figure CA2.1. Source: [diagrams/61-rigged-replay-job-steps.puml](diagrams/61-rigged-replay-job-steps.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### CA2.7 Parked jobs and their wake

A parked job is not a task.
Its ticket holds a waker, and the waker holds the step that runs the job again.

- At step 3, `run_job` maps `NotReady` to `JobEnd::NotReady` (`rholang/src/rust/interpreter/reified/runtime.rs:318-338`).
  The hook then parks the step of the job (`park_space_step`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:1301-1335`).
- The step runs the whole job again with the same environment (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1293`).
  The job keeps the charge of its first row, so step 1 charges nothing more.
- The step is wrapped in `seal::inherit` and `seq::inherit` (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1321`).
  So it keeps the seal, the funding, the firing and the seq history of the caller.
- The waker spawns the step as a task of the deferred-dispatch scope of the caller, and it pushes the handle into that scope.
  A `Retry` of PARK runs the waker at once (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1322-1333`).
- The drain of `inj` pops the handles until none is left (`rholang/src/rust/interpreter/reduce.rs:671-677`).
  A waker runs before its committing task ends, so the drain never misses a woken step.
- When the drain finds no handle, no commit can follow.
  `check_replay_data` then reports each parked, woken, dormant or cut ticket as `UnusedCommEvent` (base edit E4).
  Casper accepts `UnusedCommEvent` only for a failed deploy (`casper/src/rust/rholang/replay_runtime.rs:958-996`).
- Without E4, a proposer could drop the whole record of a space operation from a successful deploy.
  Rigged replay would leave the job dormant and accept the block.
  A host operation cannot vanish that way, because host replay runs it whatever the log holds.
- The creation of a space never parks.
  On an honest log it has no predecessor, so its `NotReady` fails with `RowDivergence` (`rholang/src/rust/interpreter/spaces/generic.rs:4183-4188`).

Figure CA2.2 shows one log and two replay jobs out of the order of play.
It shows a park, the commit that wakes the parked job, and the final check.

![Sequence diagram of a park and a wake. In play, job J1 commits the positions 0 to 3 and then job J2 commits the positions 4 to 7 of one queue collection: the anchor consume and its COMM on the config channel, then the counter take and its COMM on the collection counter. Both jobs lock both channels, so their commits do not overlap. Casper rigs the log, and BUILD makes the order state. In replay J2 runs first: it charges its first row, CHECK-READY locates position 4 and finds both channels short of two used positions, and PARK keeps two wait entries and the waker, so J2 holds no task. Then J1 runs: CHECK-READY finds its first row at position 0 ready, and its commit uses positions 0 to 3. COMMIT-ROW of position 1 meets the first entry of J2, and COMMIT-ROW of position 3 meets its last entry, so the waker moves to the commit. The hold drops the stripes and then runs the waker, which spawns the step of J2 into the deferred-dispatch scope. The drain of inj awaits that task: J2 runs again, step 1 charges nothing more, CHECK-READY passes, and its commit uses positions 4 to 7, where the first row forgets its woken ticket. The drain then finds no handle, and check_replay_data finds no ticket and no unused COMM, so the deploy passes. A note shows that a ticket left at that point is reported as UnusedCommEvent, which Casper accepts only for a failed deploy.](diagrams/62-rigged-replay-park-wake.svg)

*Figure CA2.2. Source: [diagrams/62-rigged-replay-park-wake.puml](diagrams/62-rigged-replay-park-wake.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### CA2.8 Why the anchor rule changes play events

A job that is not ready must find its log position with no knowledge of the state.
The anchor gives each job such a position.

- The first event of a counter kind would be the counter take $`K(v)`$, whose identity holds the counter value $`v`$ (`rholang/src/rust/interpreter/spaces/counter.rs:256-260`).
  The record envelopes and the lifts also hold $`v`$.
  So such a job cannot find its row before its turn.
- If each commit woke each parked job instead, one collection of $`n`$ jobs would cost $`O(n^2)`$ attempts.
  A proposer can choose the play order that causes that worst case, which makes a denial of service of the validators.
- A counter identity without $`v`$ fails.
  The lifts, the allocator takes and the envelopes still hold $`v`$, and the merge index keys events by identity, so equal takes would collapse.
- An anchor for each kind would cost one more COMM for the bag, set and VectorDB plans too.
  The declaration avoids that cost.
- Anchors of two branches never conflict in a merge.
  The config record is persistent, and the merge leaves persistent produces out of its races.
- The anchor charges as the host consume and COMM that it is ([CA4](#ca4-cost-mapping)).

The TLA+ controls `NoDeclareUnsafe` and `CounterOwnFirstUnsafe` remove the declaration and the anchor of counter kinds.
Both refute `LinearWakes`, because a job then stages again after each commit ([CA3.17](#ca317-the-model-and-its-controls)).

#### CA2.9 Base edits E1 to E6

Six edits of `ca-canary` files carry the order state.
[CA5](#ca5-base-edit-register) lists them with the other base edits.

| Edit | Place | Change | Reason |
|---|---|---|---|
| E1 | `rspace++/src/rspace/replay_rspace.rs:47` | The module line of `space_replay` | The replay host of spaces compiles |
| E2 | `rspace++/src/rspace/replay_rspace.rs:82`, and the constructors at `rspace++/src/rspace/replay_rspace.rs:592` and `rspace++/src/rspace/replay_rspace.rs:626` | A field `order` that holds the order state behind a `RwLock` | The order state lives next to the rigged log, and `Clone` shares it |
| E3 | `rig`, `rspace++/src/rspace/replay_rspace.rs:437-440` | `rig` builds the order state again | A pooled runtime starts each deploy with a clean order state |
| E4 | `check_replay_data`, `rspace++/src/rspace/replay_rspace.rs:489-501` | The leftover tickets join the report of `UnusedCommEvent` | A proposer cannot drop the record of a space job from a successful deploy |
| E5 | `rspace++/src/rspace/reporting_rspace.rs:145` | The field `replay_rspace` becomes `pub(crate)` | The reporting host delegates to its replay space |
| E6 | `rspace++/src/rspace/rspace.rs:43` | The module line of `space_play` | The play host of spaces compiles |

The diff against `4ae48140c` is this, with three lines of context:

```diff
--- a/rspace++/src/rspace/replay_rspace.rs
+++ b/rspace++/src/rspace/replay_rspace.rs
@@ -44,6 +44,8 @@ use crate::rspace::hot_store::{HotStore, HotStoreInstances};
 use crate::rspace::internal::*;
 use crate::rspace::space_matcher::SpaceMatcher;
 
+mod space_replay;
+
 #[repr(C)]
 #[derive(Clone)]
 pub struct ReplayRSpace<C, P, A, K> {
@@ -77,6 +79,7 @@ pub struct ReplayRSpace<C, P, A, K> {
     channels: Arc<dashmap::DashMap<Blake2b256Hash, C>>,
     receives: Arc<dashmap::DashMap<Blake2b256Hash, ReceiveNote<C>>>,
     data_sizes: Arc<dashmap::DashMap<Blake2b256Hash, usize>>,
+    order: Arc<std::sync::RwLock<space_replay::OrderState>>,
     logger: Arc<Mutex<Box<dyn RSpaceLogger<C, P, A, K>>>>,
     replay_waiting_continuations_estimate: Arc<AtomicI64>,
     // Fixed-size striped locks — mirrors the RSpace fix in rspace.rs (PR #72).
@@ -431,6 +434,9 @@ where
         self.channels.clear();
         self.receives.clear();
         self.data_sizes.clear();
+        let order = space_replay::OrderState::build(&log);
+        let previous = std::mem::replace(&mut *self.order.write().expect("order state lock"), order);
+        drop(previous);
         *self.rigged_log.lock().expect("rigged log lock") = log;
         Ok(())
     }
@@ -479,17 +485,19 @@ where
 
     async fn check_replay_data(&self) -> Result<(), RSpaceError> {
         let replay_data = self.replay_data.lock().expect("replay data lock");
-        if replay_data.is_empty() {
+        let tickets = self.order.read().expect("order state lock").leftover();
+        if replay_data.is_empty() && tickets.is_empty() {
             Ok(())
         } else {
             let leftover: Vec<String> = replay_data
                 .map
                 .iter()
-                .take(8)
                 .map(|e| format!("{:?}", e.key()))
+                .chain(tickets.iter().cloned())
+                .take(8)
                 .collect();
             Err(RSpaceError::UnusedCommEvent {
-                leftover_count: replay_data.map.len(),
+                leftover_count: replay_data.map.len() + tickets.len(),
                 leftover,
             })
         }
@@ -580,6 +588,7 @@ where
             channels: Arc::new(dashmap::DashMap::new()),
             receives: Arc::new(dashmap::DashMap::new()),
             data_sizes: Arc::new(dashmap::DashMap::new()),
+            order: Arc::new(std::sync::RwLock::new(space_replay::OrderState::default())),
             logger: Arc::new(Mutex::new(Box::new(BasicLogger::new()))),
             replay_waiting_continuations_estimate: Arc::new(AtomicI64::new(0)),
             phase_a_locks: Self::new_striped_locks(),
@@ -613,6 +622,7 @@ where
             channels: Arc::new(dashmap::DashMap::new()),
             receives: Arc::new(dashmap::DashMap::new()),
             data_sizes: Arc::new(dashmap::DashMap::new()),
+            order: Arc::new(std::sync::RwLock::new(space_replay::OrderState::default())),
             logger: Arc::new(Mutex::new(logger)),
             replay_waiting_continuations_estimate: Arc::new(AtomicI64::new(0)),
             phase_a_locks: Self::new_striped_locks(),
--- a/rspace++/src/rspace/reporting_rspace.rs
+++ b/rspace++/src/rspace/reporting_rspace.rs
@@ -113,7 +113,7 @@ where
     A: Clone + Debug + Default + Serialize + 'static + Sync + Send,
     K: Clone + Debug + Default + Serialize + 'static + Sync + Send,
 {
-    replay_rspace: ReplayRSpace<C, P, A, K>,
+    pub(crate) replay_rspace: ReplayRSpace<C, P, A, K>,
     // Global lock order (hold this order in every path, and never acquire
     // an earlier lock while holding a later one): soft_report -> report ->
     // current_phase. `collect_report_locked` holds the `soft_report`
--- a/rspace++/src/rspace/rspace.rs
+++ b/rspace++/src/rspace/rspace.rs
@@ -40,6 +40,7 @@ mod ops_install;
 mod ops_produce;
 pub(crate) mod ops_sweep;
 mod setup;
+mod space_play;
 #[cfg(test)]
 mod tests;
 mod trace_log;
```

E4 moves `.take(8)` after the chain, so the report shows at most 8 entries of the replay data and the tickets together.
The two constructors of `ReplayRSpace` each get the line of the field `order`.
`rspace++/src/rspace/mod.rs:30` also declares `pub mod space_store_handle;`, which adds a new module and changes no base line.

#### CA2.10 Cost

The cost of the order state for one deploy is the sum of the costs below.
The symbols are those of Table CA2.1, and three more count the work of one replay.

- $`G = \sum_J g_J`$ is the number of channels that enter lock-key sets after the first attempts.
- $`R`$ is the number of row lookups.
  Each stage call makes one, and each query of a recorded row by a plan makes one (`recorded_comms`, `rspace++/src/rspace/space_store_handle.rs:4079-4094`).
- $`E`$ is the number of wait entries that the parks create.

The costs of the algorithms are these:

- BUILD costs $`O(L \cdot a \log a)`$: one pass over the log, and one sort of the names of each event.
- LOCATE makes at most two hash lookups, and NEED makes one binary search, so CHECK-READY costs $`O(f \log L)`$.
- A job makes at most $`2 + g_J`$ attempts on an honest log, by lemma L8 ([CA3.14](#ca314-lemma-l8-termination)).
  So CHECK-READY runs at most $`2n + G`$ times.
- A row lookup makes two searches of the next position of the projection, one binary search for each channel, so it costs $`O(f \log L)`$.
- A park creates at most $`f`$ entries, so $`E \le (2n + G) \cdot f`$.
  An entry enters a map once and leaves it once, at $`O(\log n)`$ each time, and it leaves the missing list of its ticket at $`O(f)`$.
- COMMIT-ROW at $`q`$ costs $`O(\vert \mathit{ch}(q) \vert)`$, plus the entries that it removes.
  Each index `first_unused` moves forward only, so its moves cost $`O(L)`$ in total.

So the total time is

```math
O\bigl(L \cdot a \log a \;+\; (2n + G + R) \cdot f \log L \;+\; E \cdot (f + \log n) \;+\; L \cdot a\bigr).
```

On an honest log of a successful play, each job has a distinct first row, so $`n \le L`$.
Assume that $`a`$ is bounded, that $`G = O(n)`$, that each transaction makes a bounded number of row lookups, and that $`f = O(\log L)`$.
Then $`R = O(n)`$, the term of $`E`$ is $`O(n \cdot f \log L)`$, and the total is the bound of the plan:

```math
O\bigl(L + n \cdot f \log L\bigr).
```

The size $`f`$ is four plus the join closure of the collection, so it is a constant for a space without joins.
The space is $`O(L \cdot a + n \cdot f)`$: the lists of the log, and the live tickets with at most $`f`$ entries each.
PARK, CUT and COMMIT-ROW forget the entries of a replaced or committed ticket, so no dead entry stays.

**Test evidence.**
The test `replay_reverse_queue_offers_stay_linear` replays 1000 queue offers in the reverse of the play order (`rholang/tests/reified_replay_adversarial.rs:53`).
It counts $`2n - 1`$ attempts and $`n - 1`$ parks and wakes, which meets the bound of $`2 + g_J`$ attempts with $`g_J = 0`$.
The timed test `replay_reverse_queue_offers_time_grows_linearly` doubles the offers from 1000 to 8000 (`rholang/tests/reified_replay_timed.rs:69`).
It requires that the time grows less than 2.5 times at each doubling.
That test is ignored by default, because it needs the release profile on an idle core, and this section did not run it.

### CA3. Correctness of the rigged replay order

This section proves the lemmas L1 to L10 of the replay design.
Each lemma names its premises and its facts, and each proof enumerates its cases.
Each lemma also names the TLA+ invariant that checks it and the controls that refute it without its rule.

#### CA3.1 Scope and method

The proofs are about one user deploy, its rigged log $`\ell`$, and any schedule of the tasks of its replay.
They read the code of `ca-canary` and of Reified RSpaces at the lines that the facts cite.
A fact holds by the code that it cites.
A premise is a property that this section does not prove, and [CA3.3](#ca33-premises) gives the evidence for each premise.
The TLA+ module checks the lemmas on small instances, so no proof depends on it.
Several statements of the plan outline need a condition or a correction, and [CA3.18](#ca318-corrected-statements-and-open-points) lists each one with its counterexample.

#### CA3.2 Definitions

- **Play order.** For transactions $`T \neq U`$ of play, $`T <_{\mathrm{play}} U`$ holds when the commit of $`T`$ ends before the commit of $`U`$ begins.
- **Events of a transaction.** $`E(T)`$ is the set of the log positions that the commit of $`T`$ appended.
  A position of some $`E(T)`$ is a space position, and every other position is a host position.
- **Touches.** $`U`$ touches a channel $`X`$ when an event of $`E(U)`$ names $`X`$.
- **Reads and writes.** $`R(T)`$ is the set of the channels whose readable state the staging of $`T`$ reads.
  Of $`C(\mathit{sid})`$, a staging reads only the config record (premise P4).
  A commit writes $`X`$ when it changes the part of the readable state of $`X`$ that a staging can read.
- **Lock-key sets.** $`F(T)`$ is the lock-key set of the play commit of $`T`$.
  $`K(T)`$ is the lock-key set of the attempt of $`T`$ that passed CHECK-READY in replay.
  CA2 writes $`F(T)`$ for the lock-key set of the transaction at hand, in either mode.
- **Direct predecessor.** $`V \rightsquigarrow W`$ holds when $`V <_{\mathrm{play}} W`$ and some position of $`E(V)`$ names a channel of $`F(W)`$.
  The relation $`\rightsquigarrow^{+}`$ is its transitive closure.
- **Replay commit order.** For one schedule of replay, $`T <_{\mathrm{rep}} U`$ holds when the commit of $`T`$ in replay ends before the commit of $`U`$ begins.
- **Faithful commit.** The replay commit of $`T`$ is faithful when it writes each channel exactly as the play commit of $`T`$ wrote it.
- **Logged-unapplied operation.** An operation whose IO event play logged, and whose store, park or COMM play did not apply, because its search charge failed at step 7.3.
- **First failing charge.** $`c^{*}`$ is the first charge of play that fails, in the order in which the charges take the lock of the cost manager.
- **Early and late jobs.** Under the legacy meter, when a charge of play fails, a job that play committed is late when its play commit began after $`c^{*}`$.
  Every other job that play committed is early.
  So under the v6 meter, and when no charge of play fails, every job that play committed is early.
- **Sums.** $`\Sigma^{+}_p`$ is the sum of the positive amounts that play deducted.
  $`N_p`$ is its part from the charges that are not search charges, and $`S_p`$ is its part from the search charges.
  $`\Sigma^{+}_r`$ is the sum of the positive amounts that replay deducted inline.
  $`S`$ is the amount that the search walk prices, and $`C_r`$ is the credit of replay, the sum of its refunds.
- **Out of phlo inline.** Replay runs out of phlo inline when a charge of its evaluation fails, before the search walk.
- **Verdict and cost.** The verdict of an evaluation is failed when its result holds an error, and successful otherwise.
  Its cost is the cost that its `EvaluateResult` reports.
  Casper compares both with the values of play (`casper/src/rust/rholang/replay_runtime.rs:622-635`).
- **Accepted.** Casper accepts the replay of a deploy when three conditions hold.
  Its walk raises no `SearchMismatch`.
  Its verdict and its cost equal those of play.
  The check `check_replay_data_with_fix` returns no failure (`casper/src/rust/rholang/replay_runtime.rs:958-996`).

#### CA3.3 Premises

The proofs rest on these premises.

| Premise | Statement | Evidence |
|---|---|---|
| P1 | Two different events have different event hashes. Two jobs share a random state only inside one re-issue chain, whose members run one after another | Collision resistance of Blake2b-256, and `rholang/src/rust/interpreter/spaces/anchor.rs:102-113` |
| P2 | Host replay reproduces the COMMs, the effects, the walk notes and the charges of play for each host operation that it reaches, when the space jobs that the operation depends on give the outcomes of play | The base replay of `ca-canary`, and [decision 157](decision-register.md#decision-157) |
| P3 | A replay staging of a job, on the readable state that its play staging read and with the rows of its play record, makes the choices of the play staging for each operation that play applied. The next operation has the source of the play operation at the same index | `rholang/src/rust/interpreter/spaces/generic.rs:88-93`, the pick order at `rholang/src/rust/interpreter/spaces/generic.rs:1290-1308`, and `Cx::excludes` at `rholang/src/rust/interpreter/spaces/generic.rs:1348-1373` |
| P4 | A staging reads only the readable state of the channels of its lock-key set. Of $`C(\mathit{sid})`$ it reads only the config record, which only the creation of the space writes | `rholang/src/rust/interpreter/spaces/generic.rs:9-19`. `read_data` checks no coverage, so this is a design property (`rspace++/src/rspace/space_store_handle.rs:2584-2589`) |
| P5 | The join scope that phase B locks is the join closure of the readable state at the commit. A data channel of a lock-key set brings its whole join closure into that set | [Decision 94](decision-register.md#decision-94), `JoinScopeLock.tla`, `rholang/src/rust/interpreter/spaces/generic.rs:14-19` and `rholang/src/rust/interpreter/spaces/generic.rs:3028-3035` |
| P6 | A join group enters the join graph only through a consume event that names each channel of the group. It leaves only through a COMM that names each channel of the group | The event correlation at `rspace++/src/rspace/space_store_handle.rs:2067-2077`, and the join index of the host store |
| P7 | A job outside a re-issue chain re-offers or restores a record with the source of that chain only after a member of the chain stored the record. A member that stores the record ends the chain | `rholang/src/rust/interpreter/spaces/anchor.rs:115-130`, and the head driver at `rholang/src/rust/interpreter/spaces/generic.rs:48-61` |
| P8 | Under the legacy meter, the search walk prices each IO event of the log with the amount of the search charge of play for that event, whether play deducted it or not | [CA4](#ca4-cost-mapping), [decision 157](decision-register.md#decision-157), and `rspace++/src/rspace/search_charge.rs:220-275` |
| P9 | The evaluation of one deploy runs finitely many jobs and reductions, and each attempt of a job ends | Each reduction and each first row charges phlo, the phlo limit is finite, and the fire rounds of a plan are capped (`rholang/src/rust/interpreter/spaces/generic.rs:70-71`) |
| P10 | Under the v6 meter, the cost of an evaluation, and whether it runs out of phlo, depend only on the multiset of its charges with their firings. More or larger positive charges never avoid running out of phlo, and the host row of an operation charges at least as much as a re-issued or restored row of it | The gated path of the cost manager (`rholang/src/rust/interpreter/accounting/mod.rs:140-157`), and the v6 membrane of the base |
| P11 | No host event names a channel of a lock-key set, except a handle channel $`H(\mathit{sid})`$ after the creation of its space commits | A program cannot forge a `GPrivate` id (`rholang/src/rust/interpreter/spaces/namespace.rs:3-4`). The program learns the handle from the outcome of the creation (`rholang/src/rust/interpreter/spaces/generic.rs:4128-4138`). The [storage channel](glossary.md#storage-channel) entry routes the KINDs H and C as default-space objects |
| P12 | When a charge of play fails: (a) ROW finds no row for an operation that a job stages after the end of its record. (b) Each late job whose record does not start with its anchor commits in replay once its CHECK-READY passes, and that commit uses exactly the positions of its record. (c) A late job $`U`$ that commits in replay before an early job $`T`$ with $`T \rightsquigarrow^{+} U`$ changes no readable state of a channel of $`F(T)`$ | Lemma L5.2 limits the record of a late job to stored rows. For a late job whose record starts with its anchor, the proof of L6.1 shows the claims of (b) and (c). The scenarios `oop` and `fail` of the TLA+ module meet (a). The model has no late job, so (b) and (c) have no case there. The tests of [CA3.15](#ca315-lemma-l9-verdict-agreement) meet P12. [CA3.18](#ca318-corrected-statements-and-open-points) gives the logs that could break it |
| P13 | A space job or a host operation starts only inside a send or a receive of the reducer, after that reduction charged phlo, or in the dispatch of a space job after its commit | `eval_send` and `eval_receive` charge first (`rholang/src/rust/interpreter/reduce.rs:1349` and `rholang/src/rust/interpreter/reduce.rs:1399`), and F26 |

#### CA3.4 Facts

Each fact holds by the code that it cites.

| Fact | Statement | Code |
|---|---|---|
| F1 | A space transaction appends its events only inside its commit, while it holds the stripes of phase A and phase B. The stripes drop after the commit, also after a failed commit | `rspace++/src/rspace/space_store_handle.rs:4343-4368`, `rspace++/src/rspace/space_store_handle.rs:3919-3959`, `rspace++/src/rspace/rspace/space_play.rs:148-182`, `rspace++/src/rspace/replay_rspace/space_replay.rs:775-852` |
| F2 | Phase B locks the stripes of every key of the lock-key set of the transaction in one sorted call, and the lock coverage of the transaction holds exactly these keys | `rspace++/src/rspace/space_store_handle.rs:4140-4157`, `rspace++/src/rspace/space_store_handle.rs:1281-1318` |
| F3 | A staged produce or consume on a channel outside the coverage fails before it stages, also when its stage call then ends the record. So each event that a commit appends or uses names only channels of its lock-key set: of $`F(T)`$ in play, and of $`K(T)`$ in replay | `rspace++/src/rspace/space_store_handle.rs:2566-2582`, `rspace++/src/rspace/space_store_handle.rs:2988-3015` |
| F4 | A stripe is a mutex chosen by the hash of a channel. A call takes its stripes sorted and without repeats | `rspace++/src/rspace/striped_locks.rs:14-29`, `rspace++/src/rspace/striped_locks.rs:39-47` |
| F5 | A collection transaction locks $`C(\mathit{sid})`$, $`S(\mathit{sid})`$, $`S(\mathit{sid},k)`$ and $`D(\mathit{sid},k)`$, and every job of a space locks $`C(\mathit{sid})`$. Only the creation locks $`H(\mathit{sid})`$. A join stays in one space, and the id of a storage channel holds the id of its space | `rholang/src/rust/interpreter/spaces/generic.rs:9-19`, `rholang/src/rust/interpreter/spaces/generic.rs:3028-3035`, `rholang/src/rust/interpreter/spaces/generic.rs:4128-4138`, `rholang/src/rust/interpreter/spaces/generic.rs:3573-3607`, `rholang/src/rust/interpreter/spaces/namespace.rs:6-19` |
| F6 | The bag, set and VectorDB disciplines use no counter, and the declared first operations of their plans name only the data channel | `rholang/src/rust/interpreter/spaces/disciplines/bag.rs:40`, `rholang/src/rust/interpreter/spaces/disciplines/set.rs:83`, `rholang/src/rust/interpreter/spaces/disciplines/vectordb.rs:242`, `rholang/src/rust/interpreter/spaces/disciplines/scan.rs:174-204` |
| F7 | The event log only grows: each event goes to its end | `rspace++/src/rspace/rspace/trace_log.rs:111-132` |
| F8 | Each change of the readable state that a commit applies is covered by an event of the same commit that names the changed channel | `rspace++/src/rspace/space_store_handle.rs:2018-2100` |
| F9 | BUILD indexes every position, and it gives each COMM the trigger of `walk.comm` | `rspace++/src/rspace/replay_rspace/space_replay.rs:166-230` |
| F10 | CHECK-READY runs after phase B, before any staging, over the keys of the coverage. A job that is not ready returns before it stages, and its transaction drops | `rspace++/src/rspace/space_store_handle.rs:4195-4234`, `rholang/src/rust/interpreter/spaces/generic.rs:3234-3236` |
| F11 | The rows of a replay transaction are consecutive unused positions of $`\ell \vert_{K(T)}`$ from $`p(T)`$. A row fits only a staged outcome of its kind. A row that does not fit, or no row, ends the record, and the first end is kept | `rspace++/src/rspace/replay_rspace/space_replay.rs:295-332`, `rspace++/src/rspace/space_store_handle.rs:2697-2782` |
| F12 | Replay checks the row and the outcome, charges the issue, logs the event, uses the IO row with its walk notes, applies the effect with its COMM row, and charges the result. A failed check stops before any effect | `rspace++/src/rspace/replay_rspace/space_replay.rs:775-852`, `rspace++/src/rspace/replay_rspace/space_replay.rs:854-927`, `rspace++/src/rspace/replay_rspace/space_replay.rs:685-699`, `rspace++/src/rspace/replay_rspace/space_replay.rs:334-367` |
| F13 | COMMIT-ROW uses a position at most once, counts it on each channel of its event, forgets the ticket of a first row, and collects the waker of each ticket that it completes | `rspace++/src/rspace/replay_rspace/space_replay.rs:448-508` |
| F14 | PARK and COMMIT-ROW run under the write lock of the order state. PARK drops the entries that the prefix meets, and with none left it returns `Retry` | `rspace++/src/rspace/replay_rspace/space_replay.rs:390-428`, `rspace++/src/rspace/replay_rspace/space_replay.rs:720-734`, `rspace++/src/rspace/replay_rspace/space_replay.rs:1025-1036` |
| F15 | The end rule commits the operations before $`k`$, ends normally only after a stored leading anchor that parked, and otherwise applies the cut rule | `rspace++/src/rspace/space_store_handle.rs:3794-3917` |
| F16 | The wakers run after the stripes drop, also after a failed commit. Each waker spawns its step into the deferred-dispatch scope and pushes its handle | `rspace++/src/rspace/space_store_handle.rs:3952-3959`, `rspace++/src/rspace/space_store_handle.rs:4343-4368`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:1301-1335` |
| F17 | `inj` awaits the handles of its scope until none is left. An error cancels no other task, and the result aggregates all errors | `rholang/src/rust/interpreter/reduce.rs:640-681` |
| F18 | The aggregation gives `UserAbortError` precedence over `OutOfPhlogistonsError`, and both precedence over the other errors | `rholang/src/rust/interpreter/reduce.rs:333-370` |
| F19 | Outside a gated record, a charge fails when the phlo left is below 0 before it or after its deduction. A negative amount goes to the credits. So the deducted charges are exactly the charges up to the first failing one | `rholang/src/rust/interpreter/accounting/mod.rs:88-131` |
| F20 | A successful evaluation reports its net cost: the sum of its deducted charges less its credits. The value is an `i64`, so `saturating_sub` gives no floor at 0. `handle_error` reports the parsing cost, the limit, or the net cost by the class of the error | `rholang/src/rust/interpreter/interpreter.rs:239-243`, `rholang/src/rust/interpreter/interpreter.rs:261-267`, `rholang/src/rust/interpreter/accounting/costs.rs:14-17`, `rholang/src/rust/interpreter/interpreter.rs:269-347`, `rholang/src/rust/interpreter/interpreter.rs:350-362` |
| F21 | Casper walks the log of play when `pays_for_search` holds and searches are not free. A missing note fails with `SearchMismatch`. `charge_search` clamps a sum above the limit to out of phlo at the limit | `casper/src/rust/rholang/replay_runtime.rs:563-638`, `rholang/src/rust/interpreter/interpreter.rs:33-68` |
| F22 | `check_replay_data_with_fix` accepts `UnusedCommEvent` only for a failed evaluation, and then it rigs an empty log | `casper/src/rust/rholang/replay_runtime.rs:958-996`, `rspace++/src/rspace/replay_rspace.rs:487-505` |
| F23 | Play charges the issue, logs the event, charges the search, applies the effect and charges the result, in that order | `rspace++/src/rspace/rspace/space_play.rs:148-182`, `rspace++/src/rspace/rspace/space_play.rs:218-265` |
| F24 | Step 1 charges the first row before CHECK-READY, once for each job. The commit uses that charge for the first row, and it charges the issue of each other operation with the class of its row | `rholang/src/rust/interpreter/spaces/generic.rs:3042-3067`, `rholang/src/rust/interpreter/spaces/generic.rs:2487-2503`, `rholang/src/rust/interpreter/reified/charges.rs:131-147`, `rholang/src/rust/interpreter/reified/charges.rs:184-221` |
| F25 | A failed charge of a space job surfaces as `OutOfPhlogistonsError`. Another space error surfaces as `ReduceError` or as `BugFoundError` | `rholang/src/rust/interpreter/spaces/errors.rs:310-338`, `rholang/src/rust/interpreter/errors.rs:391-418` |
| F26 | `RecordCut` ends a job with no error and no dispatch. A job dispatches its outcome only after a commit that returned its receipts, so a failed charge of the commit stops the dispatch. An error of the staging before the commit fails the job | `rholang/src/rust/interpreter/reified/runtime.rs:318-338`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:1265-1299` |
| F27 | Rigged replay stages each job once: no meter refuses a hold, and the restage of R-A runs in play only | `rholang/src/rust/interpreter/spaces/generic.rs:1039-1051`, `rholang/src/rust/interpreter/reified/charges.rs:252-257`, `rholang/src/rust/interpreter/spaces/generic.rs:3286-3302` |
| F28 | In rigged replay, a plan stages a fire only when the recorded row of its trigger holds that COMM, and an excluded fire becomes a store or a park. A counter take stages its fire without that test | `rholang/src/rust/interpreter/spaces/generic.rs:1348-1373`, `rholang/src/rust/interpreter/spaces/generic.rs:48-61`, `rholang/src/rust/interpreter/spaces/counter.rs:220-240` |
| F29 | In rigged replay, the anchor parks on a stored row and fires on a matched row. A stored leading anchor makes the cursor `Free`, and a record that starts with the anchor stages it first | `rholang/src/rust/interpreter/spaces/anchor.rs:340-395`, `rspace++/src/rspace/space_store_handle.rs:4302-4334`, `rholang/src/rust/interpreter/spaces/generic.rs:3252-3257` |
| F30 | A record end inside `hold_staging` is an error of the job before any commit, not a cut | `rholang/src/rust/interpreter/spaces/generic.rs:3407-3414`, `rholang/src/rust/interpreter/reified/runtime.rs:318-338` |
| F31 | The rigged modes give no search work to the commit, so replay makes no search charge inline | `rspace++/src/rspace/space_store_handle.rs:2331-2343` |

#### CA3.5 How the lemmas depend on each other

Table CA3.1 gives the premises, the facts and the lemmas that each proof uses, and the TLA+ check of each lemma.

| Lemma | Premises and facts | Lemmas | TLA+ check |
|---|---|---|---|
| L1 Contiguity | P11, F1 to F5, F7 | None | By construction of `Commit` |
| L2 Coverage | P4 to P6, P11, F3, F5, F6, F8 | L1 | `CoverageHolds` |
| L3 Unique location | P1, P7, F7, F26 | None | `Agreement`, first conjunct |
| L4 In-order use | F1 to F3, F10 to F13 | None | `InOrderUse` |
| L5 Agreement | P2 to P6, P11, P12, F3, F5, F8, F9, F11, F12 | L1 to L4 | `Agreement` |
| L5.1 End of a record | P12, F11, F12, F15, F19, F23, F24, F28, F29 | L5 | `RecordComplete`, `VerdictAgreement` |
| L5.2 Late jobs | F19, F23, F24 | None | None: the model has no late job |
| L6 No stall | P2, P4, P9 to P13, F5, F13 to F17, F19, F24, F26, F29 | L3 to L5.2, L8 | `NoStall`, `NoFailClosed`, `ExactRows` |
| L7 Schedule independence | As for L9 | L9 | `VerdictAgreement` |
| L8 Termination | P9, F10, F13, F14, F16, F17, F27 | L3 | `Termination`, `LinearWakes` |
| L9 Verdict agreement | P2, P8, P10, P12, P13, F17 to F25, F31 | L5 to L6 | `VerdictAgreement` |
| L10 Record completeness | P2, F12, F13, F15, F22, F29 | L6, L9 | `RecordComplete` |

The proofs of L3, L4, L5 and L5.1, and the properties of L6.1, are one induction over the commits of replay.
Each of them assumes its claim for the commits before the commit in question.
No proof uses a lemma that depends on it.

#### CA3.6 Lemma L1: contiguity

**Statement.**
Let $`T`$ be a space transaction of play, and let $`q_1 < q < q_2`$ with $`q_1, q_2 \in E(T)`$ and $`\mathit{ch}(q) \cap F(T) \neq \emptyset`$.
Then $`q \in E(T)`$.
So the positions of $`E(T)`$ are consecutive in $`\ell \vert_{F(T)}`$.

**Proof.**
Let $`c \in \mathit{ch}(q) \cap F(T)`$, and assume $`q \notin E(T)`$.
The log only grows (F7), so the event at $`q`$ went to the log after the event at $`q_1`$ and before the event at $`q_2`$.
The commit of $`T`$ appended both of these (F1), so the event at $`q`$ went to the log while that commit ran.
During its commit, $`T`$ held the stripe of $`c`$ (F1, F2).
Two cases cover the appender of $`q`$.

- Case 1: another space transaction $`U`$ appended $`q`$.
  By F3, $`c \in F(U)`$, so $`U`$ held the stripe of $`c`$ while it appended $`q`$ (F1, F2).
  The stripe of $`c`$ is one mutex (F4), so $`T`$ and $`U`$ cannot both hold it at that time.
  This contradicts the choice of $`q`$.
- Case 2: a host operation appended $`q`$.
  By P11, $`c = H(\mathit{sid})`$ for a space whose creation committed before that host event.
  Only the creation locks $`H(\mathit{sid})`$ (F5), so $`T`$ is that creation, and $`q > q_2`$.
  This contradicts $`q < q_2`$.

Each case gives a contradiction, so $`q \in E(T)`$.
Each position of $`E(T)`$ names a channel of $`F(T)`$ (F3), so it lies in $`\ell \vert_{F(T)}`$.
So no other position of the projection lies between two positions of $`E(T)`$. ∎

**Corollary L1.1.**
If $`T \neq U`$ share a channel of their lock-key sets, then their commits do not overlap, and $`<_{\mathrm{play}}`$ orders them.
If $`V <_{\mathrm{play}} W`$, then each position of $`E(V)`$ is below each position of $`E(W)`$.

**Proof.**
Both commits hold the stripe of the shared channel (F1, F2), and the stripe is one mutex (F4).
For the second claim, $`V`$ appended its events before the commit of $`W`$ began, and the log only grows (F7). ∎

**Model check.**
The model appends the events of a commit in one atomic action, so L1 holds in it by construction (`Commit`, `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:923-985`).
`InOrderUse` relies on it.

#### CA3.7 Lemma L2: coverage

**Statement.**
Let $`T \neq U`$ be space transactions of an honest log, let $`X \in R(T)`$, and let $`U`$ touch $`X`$.
If $`X = C(\mathit{sid})`$, let $`U`$ also write the config record.

- If $`U <_{\mathrm{play}} T`$, then $`U \rightsquigarrow T`$.
- If $`T <_{\mathrm{play}} U`$, then $`T \rightsquigarrow^{+} U`$.

A commit writes a channel only through an event that names it (F8).
So every writer of a channel of $`R(T)`$ touches that channel, and L2 covers it.
The plan outline said "through $`X`$ or through $`C(\mathit{sid})`$".
That holds when $`U`$ precedes $`T`$ and when $`T`$ is anchored, but case 3c below can need a chain of transactions.

**Proof.**
$`U`$ touches $`X`$, so $`X \in F(U)`$ by F3, and $`X \in F(T)`$ by P4.
The id of a storage channel holds the id of its space (F5), so $`T`$ and $`U`$ belong to one space $`\mathit{sid}`$.
Three cases cover the order and the first event of $`T`$.

Case 1, $`U <_{\mathrm{play}} T`$.
$`U`$ has a position that names $`X \in F(T)`$, so $`U \rightsquigarrow T`$ by the definition.

Case 2, $`T <_{\mathrm{play}} U`$, and the first event of $`T`$ is its anchor.
The anchor names $`C(\mathit{sid})`$, and $`C(\mathit{sid}) \in F(U)`$ by F5.
So $`T \rightsquigarrow U`$.

Case 3, $`T <_{\mathrm{play}} U`$, and the first event of $`T`$ is its declared event on $`D = D(\mathit{sid},k)`$.
A declared plan uses no counter (F6).
So by P4 and P5, $`R(T) \subseteq \{C(\mathit{sid})\} \cup K_0`$, where $`K_0`$ is the join closure of $`D`$ at the commit of $`T`$.

- Case 3a, $`X = C(\mathit{sid})`$.
  Then $`U`$ writes the config record, so $`U`$ is the creation of the space (P4).
  The creation commits before every other transaction of its space, so $`T <_{\mathrm{play}} U`$ is false.
- Case 3b, $`X = D`$.
  The declared event of $`T`$ names $`D`$, and $`D \in F(U)`$.
  So $`T \rightsquigarrow U`$.
- Case 3c, $`X \in K_0`$ and $`X \neq D`$.
  The rest of the proof treats this case.

Let $`M`$ hold $`T`$ and each $`V`$ with $`T \rightsquigarrow^{+} V`$.
An event of $`M`$ is an event of a member of $`M`$.
Let $`s`$ be a state of play after the commit of $`T`$.
Let $`\mathit{MC}(s)`$ be the set of the channels that the events of $`M`$ name, for the events committed before $`s`$.
Let $`\mathrm{cl}_s(Y)`$ be the connected component of $`Y`$ in the join graph of $`s`$.

Three observations prepare the proof.

- (O1) A group joins or leaves the join graph only through an event that names each channel of the group (P6).
  So a commit changes $`\mathrm{cl}_s(Y)`$ only through an event that names a channel of $`\mathrm{cl}_s(Y)`$.
- (O2) No host event names a data channel, because a data channel lies in a lock-key set and is no handle channel (P11, F5).
  A space event names only channels of one space (F3, F5).
  A group with more than one channel joins only data channels (`rholang/src/rust/interpreter/spaces/generic.rs:14-19`).
  So by induction over the groups that linked it, each channel of $`\mathrm{cl}_s(Y)`$ with $`Y \in K_0`$ is a data channel of the space $`\mathit{sid}`$.
- (O3) Let a commit remove groups from a component $`Z`$, and let $`Z_r`$ be a component of what is left of $`Z`$.
  Either $`Z_r = Z`$, or some group linked $`Z_r`$ to the rest of $`Z`$ before the removals, because $`Z`$ was connected.
  In the second case that group is gone, so the commit removed it, and $`Z_r`$ holds one of its channels.
  The COMM of that removal names that channel (P6).
  The groups that the commit adds only merge components, so $`Z_r`$ stays inside one component.

The claim (I) is this: for each such state $`s`$ and each $`Y \in K_0`$, $`\mathrm{cl}_s(Y) \cap \mathit{MC}(s) \neq \emptyset`$.
The set $`\mathit{MC}(s)`$ only grows as $`s`$ moves forward.
The proof of (I) is an induction over the commits of play after $`T`$.

1. Base: the state $`s_T`$ right after the commit of $`T`$.
   The declared event of $`T`$ names $`D`$, so $`D \in \mathit{MC}(s_T)`$.
   Before the commit, $`K_0`$ was the component of $`D`$.
   By (O3), after the commit the component of $`Y`$ holds all of $`K_0`$ or a channel that a COMM of $`T`$ names.
   Both cases give a channel of $`\mathit{MC}(s_T)`$, so (I) holds.
2. Step: a host operation commits after the state $`s`$.
   By (O2), it names no channel of $`\mathrm{cl}_s(Y)`$, so by (O1) it changes no such component, and (I) still holds.
3. Step: a space transaction $`V \notin M`$ commits after the state $`s`$.
   Assume that $`V`$ changes $`\mathrm{cl}_s(Y)`$.
   By (O1) and (O2), an event of $`V`$ names a data channel of $`\mathrm{cl}_s(Y)`$, so $`F(V) \supseteq \mathrm{cl}_s(Y)`$ by F3 and P5.
   By (I), a member $`W`$ of $`M`$ named some $`z \in \mathrm{cl}_s(Y)`$ before $`s`$, so $`W \rightsquigarrow V`$.
   Then $`V \in M`$, a contradiction.
   So $`V`$ changes no such component, and (I) still holds.
4. Step: a space transaction $`V \in M`$ commits after the state $`s`$.
   By (O3), after the commit the component of $`Y`$ holds all of $`\mathrm{cl}_s(Y)`$ or a channel that a COMM of $`V`$ names.
   The first meets $`\mathit{MC}(s)`$ by (I), and the second lies in $`\mathit{MC}`$ after the commit, because $`V \in M`$.
   So (I) still holds.

Now let $`s_U`$ be the state before the commit of $`U`$.
$`U`$ touches the data channel $`X`$, so by P5, $`F(U) \supseteq \mathrm{cl}_{s_U}(X)`$.
By (I), that component holds a channel $`z \in \mathit{MC}(s_U)`$, which a member $`W`$ of $`M`$ named.
Then $`W \rightsquigarrow U`$, and so $`T \rightsquigarrow^{+} U`$. ∎

**Model check.**
`CoverageHolds` checks at each commit that each earlier event on a channel that the staging read is used (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1122`, with `covered` at `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:983-984`).
The control `NoCoverageUnsafe` removes the anchor of an anchor-only transaction in the scenario `dup`, and it refutes `Agreement`.
The model has one join of two channels and no change of the join graph, so case 3c rests on the proof alone.

#### CA3.8 Lemma L3: unique location

**Statement.**
On an honest log, let $`J`$ run LOCATE in replay.
Assume that each earlier member of the re-issue chain of $`J`$ used every position of its record before $`J`$ started.
Assume also that the commit of its own job used each position that is used at that LOCATE.

- If $`E(J) \neq \emptyset`$, LOCATE returns $`\min E(J)`$.
- If $`E(J) = \emptyset`$, LOCATE returns no position, and $`J`$ keeps a dormant ticket.

**Proof.**
The candidates of $`J`$ are $`A(J)`$ and $`O(J)`$.
Both derive from the random state and the stored seal of $`J`$ before any read of the state (`rholang/src/rust/interpreter/spaces/anchor.rs:1-19`).
By P1, a position with a candidate hash belongs to one of four kinds.

1. Kind 1: a position of an earlier member of the re-issue chain of $`J`$.
   By the first assumption, it is used.
2. Kind 2: a position of $`J`$ itself.
   By R0 and the check of the own first operation, the first event of $`E(J)`$ is the first row of $`J`$ (`rspace++/src/rspace/space_store_handle.rs:3826-3836`).
   So $`\min E(J)`$ has a candidate hash, and by the second assumption no position of $`E(J)`$ is used before $`J`$ commits.
3. Kind 3: a position of a later member of the chain.
   That member starts after the commit of $`J`$ dispatches it, so its positions come after $`E(J)`$ (F7).
4. Kind 4: a re-offer or a restore by a job outside the chain.
   By P7, it comes after a member of the chain stored the record, and that member ended the chain.
   A member that ended the chain before $`J`$ would leave no $`J`$.
   So the storing member is $`J`$ or a later member, and the position comes after $`E(J)`$.

LOCATE takes the smallest unused position over both candidates.
Kind 1 positions are used, and kinds 3 and 4 come after kind 2.
So when $`E(J) \neq \emptyset`$, LOCATE returns $`\min E(J)`$.
When $`E(J) = \emptyset`$, no kind 2 position exists.
Then $`J`$ dispatched no later member in play and stored no record, so no kind 3 or kind 4 position exists, and LOCATE returns none. ∎

**Corollary L3.1.**
Under the assumptions of L3, each parked ticket of $`J`$ is kept at $`\min E(J)`$.
The commit of $`J`$ uses that position as the IO row of its first operation, so COMMIT-ROW forgets the ticket (F13).
If LOCATE ever returned the position of another job, a park there would leave a stale ticket, and E4 would reject a successful deploy.
So E4 is sound only because L3 holds.

**Model check.**
`Agreement` checks in its first conjunct that each used position belongs to the job that used it (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1116-1118`).
The scenario `chain` checks a re-issue chain that shares its anchor identity.

#### CA3.9 Lemma L4: in-order use

**Statement.**
Assume that each IO event of $`\ell`$ names the channels of the source whose hash it carries.
Then the following holds at each point of each schedule of replay.
The used positions of each channel $`c`$ are the first $`\mathit{prefix}[c]`$ entries of the list `by_chan`[$`c`$].
An honest log satisfies the assumption.

**Proof.**
COMMIT-ROW runs under the write lock (F14), so its calls form one sequence.
The proof is an induction over that sequence.
Before the first call, no position is used.
Assume the claim before a call at $`q`$ by the transaction $`T`$, and let $`c \in \mathit{ch}(q)`$.

First, $`c \in K(T)`$.
An IO row of $`T`$ holds the event with the hash of an operation that $`T`$ staged or kept (F12).
That operation names only channels of $`K(T)`$ (F3), so by the assumption the event does too.
A COMM row holds a COMM equal to the staged COMM of $`T`$ (`rspace++/src/rspace/replay_rspace/space_replay.rs:685-699`), so it also names only channels of $`K(T)`$.

Second, between the CHECK-READY of $`T`$ and the end of its commit, no other transaction uses a position on $`c`$.
Such a transaction would hold the stripe of $`c`$ in its commit, by the first point applied to it (F1, F2).
$`T`$ holds that stripe from phase B to the end of its commit (F10, F1).

Third, the rows of $`T`$ form one run of consecutive positions of $`\ell \vert_{K(T)}`$ from $`p(T)`$ (F11).
$`T`$ uses them in increasing order, and the IO row of a cut is the next position of that run.
CHECK-READY of $`T`$ passed, so $`\mathit{prefix}[c] \ge \mathrm{NEED}(c, p(T))`$ held then.
By the induction hypothesis, every position of $`c`$ below $`p(T)`$ was used then.
Let $`u_c`$ be the first position of $`c`$ at or above $`p(T)`$.
Two cases cover the count at CHECK-READY.

- Case A: $`\mathit{prefix}[c] = \mathrm{NEED}(c, p(T))`$ at CHECK-READY.
  Then $`u_c`$ was unused.
  Each position of $`c`$ in $`[p(T), q)`$ lies in the run of $`T`$, so $`T`$ used it before $`q`$.
  So $`q`$ is the first unused position of $`c`$, and the prefix form holds after the call.
- Case B: $`\mathit{prefix}[c] > \mathrm{NEED}(c, p(T))`$ at CHECK-READY.
  Then by the induction hypothesis $`u_c`$ was used at CHECK-READY.
  The position $`q`$ names $`c`$ and lies at or above $`p(T)`$, so $`p(T) \le u_c \le q`$.
  The run of $`T`$ holds $`p(T)`$ and $`q`$, and it holds each position of $`\ell \vert_{K(T)}`$ between them, so it holds $`u_c`$.
  ROW gives only positions that are unused at the lookup (F11), and a used position never becomes unused (F13).
  So $`u_c`$ is not in the run, a contradiction, and Case B never meets a call on $`c`$.

In each case the used positions of $`c`$ stay a prefix of its list. ∎

**Corollary L4.1.**
$`\mathit{prefix}[c] \ge \mathrm{NEED}(c, p)`$ holds exactly when every position below $`p`$ on $`c`$ is used.
So the count test of CHECK-READY is rule R2.

**Model check.**
`InOrderUse` checks the prefix form on honest logs (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1124-1126`).
The control `EarliestKeyUnsafe` waits for the next commit of a channel instead of its needed count, and it refutes `LinearWakes`.

#### CA3.10 Lemma L5: agreement

**Statement.**
For a job $`W`$, the hypothesis $`H(W)`$ is the pair of these claims:

- (H-a) Each transaction that committed in replay before $`W`$ used only positions of its own record, and it used every position of that record.
- (H-b) Each $`V <_{\mathrm{play}} W`$ that committed in replay before $`W`$ is faithful.

On an honest log, fix a schedule of replay, and let $`T`$ be an early job that commits in it.
Assume $`H(T)`$, and assume $`H(W)`$ for each early job $`W`$ that committed in replay before $`T`$.
Then the following holds.

1. $`K(T) = F(T)`$.
2. At the commit of $`T`$, the replay state of each channel of $`R(T)`$ equals its play state before the commit of $`T`$.
3. Each stage call of $`T`$ whose operation has a row in $`E(T)`$ finds that row, and it stages the choice of play.
   The only exception is the end of the record that L5.1 gives.
4. $`T`$ uses only positions of $`E(T)`$.

The proof is an induction over the replay commits.
Its hypothesis is that L5 holds for each early job that committed in replay before $`T`$.

**Claim A.**
Let $`c \in K(T) \cap F(T)`$, and let $`V \rightsquigarrow T`$ through a position on $`c`$.
Then $`V`$ committed in replay before $`T`$.

**Proof.**
The position of $`V`$ on $`c`$ lies below $`p(T)`$ by L1.1, and $`p(T) = \min E(T)`$ by L3.
The CHECK-READY of $`T`$ passed on $`c`$, so that position is used (L4.1).
By (H-a), the commit of $`V`$ used it, so $`V`$ committed before $`T`$. ∎

**Claim B.**
Let $`T \rightsquigarrow^{+} U`$ with $`U`$ early.
Then $`U`$ did not commit in replay before $`T`$.

**Proof.**
Let $`T = W_0 \rightsquigarrow W_1 \rightsquigarrow \dots \rightsquigarrow W_m = U`$.
Each $`W_j`$ with $`j < m`$ satisfies $`W_j <_{\mathrm{play}} U`$, so its play commit ended before the play commit of $`U`$ began.
If a charge of play fails under the legacy meter, the commit of $`U`$ began before $`c^{*}`$, and so did the commit of each $`W_j`$.
So each $`W_j`$ is early.

Assume that $`U`$ committed before $`T`$, and take the largest $`i`$ such that $`W_i`$ did not commit before $`W_{i+1}`$.
Then $`W_{i+1}`$ is an early job that committed before $`T`$, so by the hypothesis of the induction, $`K(W_{i+1}) = F(W_{i+1})`$.
$`W_i`$ has a position below $`p(W_{i+1})`$ on a channel of that set (L1.1), and CHECK-READY of $`W_{i+1}`$ needed it used (L4.1).
By (H-a), $`W_i`$ committed before $`W_{i+1}`$, against the choice of $`i`$.
So each $`W_j`$ committed before $`W_{j+1}`$, and $`T`$ committed before $`U`$, which contradicts the assumption. ∎

**Claim C.**
A late job $`U`$ that committed in replay before $`T`$ changed no readable state of a channel of $`R(T)`$.

**Proof.**
Assume that $`U`$ changed the readable state of $`Y \in R(T)`$.
Its replay commit changed it through an event of its own record that names $`Y`$ (F8, (H-a)), so $`U`$ touches $`Y`$.
So $`Y \in F(U)`$ by F3, and $`Y \in F(T)`$ by P4, so L1.1 orders $`T`$ and $`U`$ in play.

If $`U <_{\mathrm{play}} T`$, the commit of $`U`$ ended before the commit of $`T`$ began, so before $`c^{*}`$, and $`U`$ would be early.
So $`T <_{\mathrm{play}} U`$, and L2 gives $`T \rightsquigarrow^{+} U`$.
Then (c) of P12 contradicts the change. ∎

**Proof of part 1.**
The own keys of $`T`$ depend only on its operation, which is the same in both modes (F5, P2).
The join scope is the component of $`D`$ at the commit, in both modes (P5).
The proof shows by a search outward from $`D`$ that the components agree.
Let $`Y`$ be in both components, which holds for $`Y = D`$, and let $`G`$ be a group with the channel $`Y`$.
The classification of $`T`$ reads the join groups of $`Y`$, so $`Y \in R(T)`$.

- Each change of $`G`$ in play is an event that names $`Y`$ (P6).
- A change before $`T`$ comes from some $`V <_{\mathrm{play}} T`$ that touches $`Y \in K(T) \cap F(T)`$, so $`V \rightsquigarrow T`$.
  By Claim A, $`V`$ committed before $`T`$ in replay, and by (H-b) it applied the same change.
- A change by an early transaction $`U`$ with $`T <_{\mathrm{play}} U`$ needs $`T \rightsquigarrow^{+} U`$ (L2), so by Claim B it is not in replay before $`T`$.
- A late transaction changes no group of $`Y`$ before $`T`$ in replay (Claim C).
- A replay commit changes $`G`$ only through an event of its own record that names $`Y`$ (F8, (H-a)).
  So it is one of the transactions above.

So $`G`$ is present at the replay commit of $`T`$ exactly when it is present at its play commit.
Hence $`Y`$ has the same neighbours in both join graphs, and the search reaches the same component.
So $`K(T) = F(T)`$. ∎

**Proof of part 2.**
Let $`X \in R(T)`$.
A replay commit before $`T`$ that writes $`X`$ touches $`X`$ through an event of its own record (F8, (H-a)).
Host operations write no channel of $`F(T)`$ (P11).
A late writer writes nothing readable of $`X`$ before $`T`$ (Claim C).
Each early writer $`V`$ is ordered with $`T`$ in play (L1.1), so two cases remain.

- $`V <_{\mathrm{play}} T`$: then $`V \rightsquigarrow T`$ (L2), $`V`$ committed before $`T`$ in replay (Claim A, part 1), and it is faithful by (H-b).
- $`T <_{\mathrm{play}} V`$: then $`T \rightsquigarrow^{+} V`$ (L2), and by Claim B, $`V`$ did not commit before $`T`$.

So the writers of $`X`$ before $`T`$ in replay are exactly its writers before $`T`$ in play, and each writes as in play.
The writers of $`X`$ hold the stripe of $`X`$ in both modes, so they commit one at a time.
By L4 their positions on $`X`$ are used in log order, which is their play order (L1.1).
So the replay state of $`X`$ equals its play state before $`T`$. ∎

**Proof of part 3.**
The job of $`T`$ runs the same operation as in play (P2).
By part 2 its staging reads the play state, so by P3 it makes the choices of play for each operation with a fitting row.

The proof of the rows is an induction over the stage calls of $`T`$.
The first stage call takes its row at $`p(T) = \min E(T)`$ (L3).
Each later call takes the next position of $`\ell \vert_{K(T)}`$ after the last row (F11).
By part 1, $`K(T) = F(T)`$, so by L1 that is the next position of $`E(T)`$.

By L1, no event of another transaction on $`F(T)`$ lies between an IO event of $`T`$ and its COMM.
So BUILD gave that COMM the trigger of ROW (F9).
So each call meets the row of play, and the staged choice of play fits it, until the record ends. ∎

**Proof of part 4.**
By part 3, the rows of $`T`$ are positions of $`E(T)`$ until the record ends.
After a stored leading anchor, the cursor is `Free`, and it gives no row (F11, F29).

Otherwise a stage call after the end of the record occurs only in a row of Table CA3.4 with a failed charge of play.
There it finds no row (P12a).
The IO row of a cut is the row that ROW found, a position of $`E(T)`$.
So $`T`$ uses only positions of $`E(T)`$. ∎

**Model check.**
`Agreement` checks in its second conjunct the final state after a successful play (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1116-1118`).
The control `NoRowCheckUnsafe` stages without the record in the scenario `refuse`, and it refutes `Agreement`.

#### CA3.11 Lemma L5.1: the end of a record

**Statement.**
Let $`T`$ be an early job that meets the assumptions of L5.
Let its play commit end as the first column of Table CA3.4 says.
Then its replay commit ends as the third column says, and it uses every position of $`E(T)`$.
It is faithful in every row except the row U1.

| Where the play commit of $`T`$ ended | Record of $`T`$ | Replay commit of $`T`$ | Faithful |
|---|---|---|---|
| Every operation applied, also after R6 or R7 | Every row | Each stage call fits its row. The whole transaction commits, or the record of R7 ends normally after its stored anchor. A job of R6 then raises its error, and so does a job of R7 whose last staging failed | Yes |
| The charge of step 1 failed | None | $`T`$ keeps a dormant ticket at CHECK-READY (L3) | No commit |
| Step 7.1: the issue of operation $`m \ge 1`$ failed | The rows of operations $`0`$ to $`m - 1`$ | Operation $`m`$ finds no row (P12a). The cut rule charges the issue of $`m`$ | Yes |
| Step 7.3: the search of operation $`m`$ failed, and $`m`$ is a counter take | The rows before $`m`$, and the IO row of $`m`$ | The take fires on a stored row, so the record ends at its COMM row. The cut rule charges the issue of $`m`$ and uses its IO row | Yes |
| Step 7.3: the search of the leading anchor failed | The IO row of the anchor | The anchor parks on its stored row, the cursor becomes `Free`, and the record ends normally | Yes: the parked anchor is a continuation on $`C(\mathit{sid})`$, which no staging reads |
| U1. Step 7.3: the search of operation $`m`$ failed, and $`m`$ stores, parks, or fires through `Cx::excludes` | The rows before $`m`$, and the IO row of $`m`$ | Operation $`m`$ stores or parks on its stored row (F28). A later operation finds no row (P12a), and the cut rule charges its issue. Without a later operation the whole transaction commits | No |
| Step 7.5: the result of operation $`m`$ failed | The rows of operations $`0`$ to $`m`$ | Operations $`0`$ to $`m`$ commit. A later operation finds no row (P12a), and the cut rule charges its issue. Without one the whole transaction commits | Yes |

Step 7.2 and step 7.4 make no charge, so a play commit can stop only at the charges of the table.
A charge of $`T`$ that fails after another failing charge is a row of the same table by its step.

**Proof.**
Each row follows from the order of step 7 in play (F23), the rows of replay (F11, F12) and the end rule (F15).

1. Every operation applied.
   By L5 part 3, each stage call fits its row, so no stage call ends the record.
   - Under R7, the record starts with the anchor, so replay stages it first, and it parks on its stored row (F29).
     The cursor becomes `Free`, so the end rule finds $`k = 1`$ and ends the record normally.
     A job whose last staging failed in play raises that error after its stored anchor, in play and in replay.
   - Under R6, the staging of replay reads the state of play (L5 part 3), so it fails after the same staged operations.
     Then `stage_failure` commits those operations and raises the error of play.
     A job of R6 that staged nothing has one row, the stored first row of `stage_first_stored`, which it commits before it raises the error.
2. Step 1 failed.
   $`T`$ appended nothing, so $`E(T) = \emptyset`$, and LOCATE returns none (L3).
3. Step 7.1 of operation $`m \ge 1`$ failed.
   Play logged operations $`0`$ to $`m - 1`$ in full and nothing of $`m`$ (F23).
   By L5, operations $`0`$ to $`m - 1`$ fit their rows, and the stage call of $`m`$ finds no row (P12a).
   So $`k = m`$.
   Play applied operation 0, so an anchor in that place fired with its COMM, and the record does not end normally.
   The cut rule charges the issue of $`m`$ (F15).
4. Step 7.3 of a counter take $`m`$ failed.
   Play logged the IO event of $`m`$ and no COMM (F23), so its row is stored.
   The take stages its fire without the test of R5 (F28), so the row does not fit.
   The record then ends at the COMM row with `ended_io` set (F11).
   A counter kind stages its anchor first, so $`m \ge 1`$.
   The cut rule charges the issue of $`m`$, and COMMIT-IO-ROW uses the IO row (F15, F24).
5. Step 7.3 of the leading anchor failed.
   The row of the anchor is stored, the record starts with it, and the anchor parks on it (F29).
   The end rule finds $`k = 1`$ with a stored anchor that parked, so the record ends normally (F15).
6. Row U1.
   The row of $`m`$ is stored, so `Cx::excludes` refuses each fire of $`m`$, and the plan stores or parks (F28).
   That fits the stored row, so replay applies a store or a park that play did not apply.
   A later operation has no row in $`E(T)`$ and finds none (P12a), so the cut rule charges its issue.
7. Step 7.5 of operation $`m`$ failed.
   Play applied operation $`m`$ and logged its rows (F23), so by L5 it fits them, and replay applies it as play did.
   A later operation finds no row (P12a), and the cut rule charges its issue.

In each row, the commit uses every row of $`E(T)`$ through COMMIT-ROW or COMMIT-IO-ROW. ∎

**Lemma L5.2: late jobs.**
Under the legacy meter, let $`J`$ be a late job.
Then the following holds.

1. The play commit of $`J`$ deducted no charge.
2. $`E(J)`$ holds the IO event of the first operation of $`J`$, and no COMM.
3. Each operation of $`E(J)`$ except the last is a produce that stored, with no search work.
4. When the first operation of $`J`$ is a consume, $`E(J)`$ holds only its IO event.
   The anchor is a consume, and so is the declared operation of a receive.

**Proof.**

1. The charge $`c^{*}`$ took the lock of the cost manager before the commit of $`J`$ began.
   Each charge of the commit takes that lock later, finds the phlo left below 0, and fails with no deduction (F19).
2. Step 7.1 of operation 0 makes no check and no charge (F24), so its IO event goes to the log at step 7.2.
   A COMM of an operation goes to the log at step 7.4, after step 7.3 of that operation (F23).
   The search walk gives a consume one work, and a produce one work for each join group on its channel (`rspace++/src/rspace/search_charge.rs:390-459`).
   A fire of a produce takes a receive of such a group, so every fire comes with at least one search work.
   Step 7.3 charges each work (`rspace++/src/rspace/rspace/space_play.rs:140-146`), and by part 1 that charge fails.
   So the commit stops before the COMM.
3. An operation of $`E(J)`$ that is not the last passed its step 7.3, so it had no search work.
   So it is a produce, and it did not fire, so it stored at step 7.4.
4. By part 3, a consume is the last operation of $`E(J)`$, and by part 2 the first operation is in $`E(J)`$. ∎

**Model check.**
`RSteps` and `FailStaging` model the rows of Table CA3.4 (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:804-830`).
`Commit` commits the staged operations of a failing job, and then the job fails (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:927-936`).
The model applies a stored operation that is not a counter take, so it also has the row U1.

The controls `NoFailTraceUnsafe`, `FailFirstRowOnlyUnsafe`, `CutWithoutIssueUnsafe`, `CutDropsIoUnsafe` and `AnyFirstEndUnsafe` refute `VerdictAgreement`.
In that order, the first two remove rule R6 and the commit of the staged operations of R6.
The other three remove the issue of the cut, its IO row, and the anchor limit of the normal end.

The model plays one job at a time, and play stops at the first failing charge (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:684-701`).
So the model has no late job, and L5.2 rests on its proof alone.

#### CA3.12 Lemma L6: no stall

**Statement.**
On an honest log of a successful play, every space job of replay commits its whole record, and no ticket is left.

The plan outline said "every job of an honest log commits", without the successful play.
After a failed play, replay can run jobs that play never ran, and those jobs stay dormant ([CA3.18](#ca318-corrected-statements-and-open-points)).
Lemmas L6.1 and L6.2 give the parts of the proof that also hold after a failed play.

**Lemma L6.1.**
On an honest log, assume P12, and assume that replay does not run out of phlo inline.
Then every space position of $`\ell`$ is used when the drain of `inj` ends.

**Proof of L6.1.**
The proof first gives four properties by one induction over the replay commits, and then it uses them.

1. Each reduction whose charge play deducted, and each space job whose first-row charge play deducted, runs in replay.
   Each of them starts at the end of a chain of reductions and dispatches that begins at the deploy term (P13).
   Every charge of the chain before its end passed.
   - A dispatch of the chain came from a space job $`W`$ that dispatched after its commit, so every charge of that commit passed (F26).
     Under the legacy meter, the next charge of the chain came after that commit, and no later than $`c^{*}`$.
     So the commit of $`W`$ ended before $`c^{*}`$, $`W`$ is early under both meters, and its play commit applied every operation.
     By the induction, the replay commit of $`W`$ is faithful (property 2 and L5.1), so $`W`$ dispatches as in play.
   - Host replay follows the reductions of the chain (P2).
     Replay does not run out of phlo inline, and an error cancels no task (F17), so every task of the chain runs.
2. $`H(T)`$ holds for each early job $`T`$.
   - (H-a): an early commit before $`T`$ meets it by L5 part 4 and L5.1, and a late commit before $`T`$ meets it by property 4.
   - (H-b): let $`V <_{\mathrm{play}} T`$.
     Under the legacy meter with a failing charge, the commit of $`V`$ ended before the commit of $`T`$ began, so before $`c^{*}`$.
     So every charge of that commit passed.
     Otherwise no search charge of play fails, because no charge fails, or because play makes no search charge under the v6 meter.
     In each case $`V`$ is early, and its play commit is not in the row U1 of Table CA3.4.
     So its replay commit is faithful (L5.1).
3. LOCATE of a job $`J`$ with a record returns $`\min E(J)`$.
   The assumptions of L3 follow from property 4 and from (H-a) for the commits before that LOCATE.
4. The replay commit of each job uses exactly the positions of its record.
   - For an early job, L5 part 4 and L5.1 give it.
   - For a late job whose record does not start with its anchor, (b) of P12 gives it.
   - For a late job whose record starts with its anchor, the record is the IO row of the anchor (L5.2).
     The plan stages the anchor first, and the anchor parks on that stored row (F29).
     The cursor becomes `Free`, and the end rule ends the record normally (F15).
     So the commit uses exactly that row, and it applies only the park of the anchor on $`C(\mathit{sid})`$.
     No staging reads a continuation on $`C(\mathit{sid})`$ (P4), so this commit also meets the claim of (c) of P12.

Now assume that a space position stays unused when the drain ends.
Let $`q`$ be the smallest one, and let $`J`$ be its job.
By property 1, $`J`$ runs in replay, because its first-row charge passed in play.
By property 4, $`J`$ never commits, and only the commit of $`J`$ uses a position of $`E(J)`$.
So $`\min E(J)`$ is unused, and the choice of $`q`$ gives $`\min E(J) = q`$.

By property 3, LOCATE returns $`q`$ at each attempt of $`J`$.
$`J`$ reaches CHECK-READY, because its first-row charge does not run out of phlo.
Its step 2 passed in play, and it reads only the config and the input, which replay gives as play did.
A host position names no channel of a lock-key set, except a handle channel after its creation, which only the creation locks (P11, F5).
So each position below $`q`$ on a channel of the lock-key set of $`J`$ is a space position, and it is used.
So an attempt of $`J`$ whose CHECK-READY runs after the last of these positions became used passes it.

Consider the last attempt of $`J`$, which exists because $`J`$ makes finitely many attempts (L8).
It cannot be dormant, because LOCATE returns $`q`$.
Assume that it parked.
Each of its wait entries $`(c, \mathit{need})`$ has $`\mathit{need} = \mathrm{NEED}(c, q)`$, and the prefix of $`c`$ reaches that count before the drain ends.

PARK and COMMIT-ROW share the write lock (F14).
So PARK dropped each entry that was met before it, and a later COMMIT-ROW removed each other entry (F13).
So PARK returned `Retry`, or the COMMIT-ROW that removed the last entry moved the waker.
The waker runs after the stripes drop (F16), and the drain awaits its task (F17), so a further attempt follows.
That contradicts the choice of the last attempt, so the last attempt passes CHECK-READY.

Then $`J`$ stages and commits, by L5 and L5.1 for an early job and by property 4 for a late job.
So $`q`$ is used, a contradiction. ∎

**Lemma L6.2.**
On an honest log of a play in which no charge fails, replay does not run out of phlo inline.
Its charges are the charges of play without the search charges, and every replay commit is faithful.

**Proof of L6.2.**
No charge of play fails, so every job is early, no operation is logged-unapplied, and every record ends as the first row of Table CA3.4.
Assume that replay runs out of phlo inline, and let $`c_r`$ be the first charge of replay that fails.

Before $`c_r`$, the induction over the replay commits gives $`H`$ for each commit, as in property 2 of L6.1.
Each of these commits is faithful (L5, L5.1).
So up to $`c_r`$, replay runs jobs and reductions of play, with the outcomes of play (P2).
Each charge of replay up to $`c_r`$ is a charge of play that is not a search charge (L5, F24).
It has the class and the amount of that charge of play.
Distinct charges of replay match distinct charges of play.

- Under the legacy meter, the positive charges of replay up to $`c_r`$ sum to at most $`N_p \le \Sigma^{+}_p \le \Lambda`$.
  So $`c_r`$ leaves the phlo at 0 or more, and it does not fail (F19).
- Under the v6 meter, play makes no search charge.
  So the charges of replay up to $`c_r`$ form a part of the multiset of the charges of play.
  Play does not run out of phlo, so by P10 that part does not run out either.

Both cases contradict the choice of $`c_r`$.
So replay does not run out of phlo inline, and the same argument over the whole evaluation gives the other two claims. ∎

**Proof of L6.**
A successful play raises no error, so no charge of play fails.
By L6.2, replay does not run out of phlo inline, and by L6.1 every space position is used.

Every job of a successful play commits at least one operation, so it has a record (`rholang/src/rust/interpreter/spaces/generic.rs:32-34`).
Replay runs exactly the jobs of play (L6.2), so no job is dormant.
Each record ends as the first row of Table CA3.4, so no job is cut.
The first row of each job forgets its ticket (L3.1). ∎

**Model check.**
`NoStall` and `NoFailClosed` check L6, and `ExactRows` checks that every position is used (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1112-1120`).
The controls `NonAtomicParkUnsafe`, `SingleKeyUnsafe` and `NoPredecessorsUnsafe` refute them without the atomic park, the wait entries of each channel and rule R2.

#### CA3.13 Lemma L7: schedule independence

**Statement.**
On an honest log, under the premises and under condition A of [CA3.15](#ca315-lemma-l9-verdict-agreement), all schedules of replay reach the verdict and the cost of play.
So they reach the same verdict and the same cost.

**Proof.**
L9 holds for each schedule, and it gives the verdict and the cost of play. ∎

The plan outline stated L7 for every log.
This section proves it for honest logs only, and [CA3.18](#ca318-corrected-statements-and-open-points) lists the other logs as an open point.
The counterexample of condition A in [CA3.15](#ca315-lemma-l9-verdict-agreement) shows that schedules can disagree without the condition.

**Model check.**
`VerdictAgreement` holds in every final state, and the final states cover every interleaving of the jobs (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1139`).

#### CA3.14 Lemma L8: termination

**Statement.**
The replay of one deploy ends: the drain of `inj` ends, and `check_replay_data` runs.
A job makes at most $`1 + L`$ attempts.
On an honest log with $`H`$ for its commits, a job $`J`$ makes at most $`2 + g_J`$ attempts, and rigged replay stages it once.

**Proof.**

1. A parked job is not a task.
   Its ticket holds a waker, and the drain awaits only the handles of spawned tasks (F17).
2. Each attempt ends (P9).
   It ends in a commit, a cut, a dormant ticket, an error or a park, and only the park leads to another attempt.
3. A new attempt needs a `Retry` or a wake.
   A `Retry` needs a position that became used between the CHECK-READY of the attempt and its PARK (F14).
   A wake needs a COMMIT-ROW after the park (F13).
   So between two attempts of one job at least one position becomes used, and each position becomes used once (F13).
   So a job makes at most $`1 + L`$ attempts.
4. On an honest log with $`H`$, each attempt gets the same first row $`p = \min E(J)`$ from LOCATE (L3).
   So each needed count $`\mathrm{NEED}(c, p)`$ stays fixed.
   Let $`F_i`$ be the lock-key set of attempt $`i`$.
   Each channel of $`F_1 \cup \dots \cup F_i`$ is met at attempt $`i + 1`$, because its count was met then or at the wake, and counts only grow.
   So attempt $`i + 1`$ parks only on a channel outside that union, and each park after the first adds a channel to it.
   So $`J`$ parks at most $`1 + g_J`$ times and makes at most $`2 + g_J`$ attempts.
5. Only the passing attempt stages, because CHECK-READY runs before any staging (F10), and rigged replay does not stage again (F27).
6. P9 bounds the jobs, so the tasks are finite.
   When no task is left, no commit can follow, so no waker runs, and the drain finds no handle and ends.
   Casper then runs `check_replay_data` (`casper/src/rust/rholang/replay_runtime.rs:958-996`). ∎

**Model check.**
`Termination` holds by three checked facts and the fairness of `Spec`.
Each state without a successor is final, `Progress` lowers `Variant`, and the state space is finite (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:73-90` and `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1145-1179`).
`LinearWakes` bounds the stagings of the model by $`2 + g_J`$ and its wakes by the keys (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1128-1131`).
The model counts as a staging each commit and each park that read the join index after a growth.

In the code each attempt classifies and takes phase B instead.
So `LinearWakes` matches the bound of step 4 in shape, and the proof does not depend on it.
The test `replay_reverse_queue_offers_stay_linear` replays 1000 queue offers in reverse order (`rholang/tests/reified_replay_adversarial.rs:53`).
It finds $`2n - 1`$ attempts, $`n - 1`$ parks and wakes, no `Retry`, and one staging for each job.

#### CA3.15 Lemma L9: verdict agreement

**Statement.**
On an honest log, assume the premises P1 to P13 and condition A below.
Then for each schedule of replay, the walk raises no `SearchMismatch`, and the verdict and the cost of replay equal those of play.

**Condition A.**
If a charge of play fails, then neither play nor replay raises `UserAbortError`, `OperatorNotDefined` or `OperatorExpectedError`.
A deploy that never calls `rho:execution:abort` and never applies an operator to operands of a wrong type meets condition A.

**Lemma L9.1.**
On an honest log, assume P12, and assume that replay does not run out of phlo inline.
Then for each charge of play that is not a search charge and that play deducted, replay makes a distinct charge at least as large.
So $`\Sigma^{+}_r \ge N_p`$.

**Proof of L9.1.**
The cases follow the kinds of charge.

1. A host charge.
   Its reduction runs in replay (property 1 of the proof of L6.1), and host replay makes the charge (P2).
2. The first-row charge of a job.
   The job runs in replay (property 1 of the proof of L6.1).
   Step 1 charges the same first row, which both modes know before they read the state (F24).
3. The issue of operation $`i \ge 1`$ of an early job $`T`$.
   Play deducted it, so play logged operation $`i`$, or this charge is $`c^{*}`$ and play logged nothing of $`i`$ (F23).
   By L5.1, the replay commit of $`T`$ charges the issue of $`i`$, in step 7.1 or in the cut rule (F15).
   - The class of a staged row depends on its operation and on the fires of the earlier operations of the transaction (`rholang/src/rust/interpreter/reified/charges.rs:65-86`).
     Both agree with play (L5, P3), so a staged row charges with the class of play.
   - A row past the classes of the plan charges as a host row (`rholang/src/rust/interpreter/reified/charges.rs:184-186`).
     Under the legacy meter a host row charges at least the amount of each class (`rholang/src/rust/interpreter/reified/charges.rs:367-429`).
     A re-issued row skips its issue, and a restored row charges the same amount as a host row.
     Under the v6 meter, P10 gives the same comparison.
4. The result of operation $`i`$ of an early job $`T`$.
   Play deducted it, so play applied operation $`i`$ and logged its rows (F23).
   So replay applies it with the same receipt and charges the same result (L5.1, F12).
5. A charge of the commit of a late job.
   Play deducted none (L5.2).

The charges of replay in these cases differ by job, by operation and by kind, so they are distinct. ∎

**Proof of L9.**
The proof enumerates the outcomes of play.

Case 1: play succeeds.
No charge of play fails, so by L6.2 replay does not run out of phlo inline, and by L6 every job commits its whole record.
By L6.2, replay makes the charges of play without its searches, and its commits are faithful.
So it raises no error, as play raised none (L5, P2).

Under the legacy meter the walk runs (F21).
Each IO event has walk notes, so no `SearchMismatch` arises.
L6.1 covers the space events.
A host event comes from a host operation that runs in replay and records its notes (property 1 of the proof of L6.1, P2).
Play deducted the search charge of every logged event, so $`S = S_p`$ (P8).
`charge_search` computes the sum below, because `net_cost` subtracts the credits without a floor at 0 (F20):

```math
\Sigma^{+}_r - C_r + C_r + S \;=\; N_p + S_p \;=\; \Sigma^{+}_p \;\le\; \Lambda .
```

So the cost of replay is $`\Sigma^{+}_p - C_r`$, and replay has the refunds of play, so it equals the cost of play.
Under the v6 meter no walk runs, and the costs agree because the charges and the refunds agree (P10).

Case 2: a charge of play fails.
By condition A, play raised no `UserAbortError`, so its aggregate error is `OutOfPhlogistonsError` (F18).
Play reports failure at the limit $`\Lambda`$ (F20).
By F19, $`\Sigma^{+}_p = N_p + S_p > \Lambda`$, because the charge $`c^{*}`$ passed the limit when play deducted it.
Three subcases cover replay.

- Case 2.i: replay runs out of phlo inline.
  By condition A it raises no `UserAbortError`, so its aggregate error is `OutOfPhlogistonsError` (F18).
  Then `pays_for_search` is false, no walk runs, and replay reports failure at $`\Lambda`$ (F20, F21).
- Case 2.ii: replay does not run out inline, and it raises an error $`e`$.
  The error $`e`$ is neither a user abort nor an error of the work done.
  Then no walk runs.
  By condition A the error has no parsing cost, so `handle_error` reports failure at $`\Lambda`$ (F20).
- Case 2.iii: replay does not run out inline, and its errors are none or errors of the work done.
  Under the v6 meter this case cannot occur.
  By L9.1, replay makes charges at least as large as the charges of play, and P10 then makes it run out.
  Under the legacy meter the walk runs (F21).

In case 2.iii, two conditions give the verdict of play.

1. (α) The walk finds every note.
   By L6.1, every space position is used, so its IO event has notes (F12).
   A host event of the log comes from a host operation whose charges before its log passed.
   That operation runs in replay and records its notes (property 1 of the proof of L6.1, P2).
2. (β) The sum passes the limit.
   By L9.1, $`\Sigma^{+}_r \ge N_p`$.
   Play logged each event before its search charge (F23), and the walk prices each logged event (P8), so $`S \ge S_p`$.

So `charge_search` computes

```math
\Sigma^{+}_r + S \;\ge\; N_p + S_p \;=\; \Sigma^{+}_p \;>\; \Lambda ,
```

and it sets the cost to $`\Lambda`$ with `OutOfPhlogistonsError` (F21).
In each subcase, replay fails at $`\Lambda`$, as play did.

Case 3: no charge of play fails, and play raises an error.
By L6.2, replay does not run out of phlo inline, and every commit is faithful.
So replay raises the errors of play at the same places (L5, P2).
So the aggregate errors agree, and `handle_error` takes the same branch in both modes (F18, F20).

- A parsing-cost error and a limit-cost error give the same cost in both modes, and no walk runs.
- A user abort or an error of the work done gives the net cost.
  The walk runs under the legacy meter, finds every note (L6.1, P2), and adds $`S = S_p`$, so the costs agree as in case 1.

In every case replay agrees with play. ∎

**Replay past the failure point of play.**
The coordinator asked whether replay can run past the failure point of play, and whether the verdict then depends on the clamp of `charge_search`.
The answer has four parts.

1. Under the legacy meter, replay can run past $`c^{*}`$ for each kind of $`c^{*}`$: a first issue, a later issue, a search or a result.
   Its inline sum lacks the searches of play, so a charge that failed in play can pass in replay.
   Replay can then run jobs that play never ran, and those jobs stay dormant.
2. The verdict depends on the clamp exactly in case 2.iii.
   There the clamp gives the verdict of play, because of (α) and (β).
   (α) needs the IO row of the cut (control `CutDropsIoUnsafe`), the log before the search charge (control `SearchBeforeLogUnsafe`), and P12.
   (β) needs the issue charge of the cut (control `CutWithoutIssueUnsafe`) and the charge of step 1 before CHECK-READY (control `LateFirstChargeUnsafe`).
3. Under the v6 meter, case 2.iii cannot occur, so replay runs out inline, and the clamp never decides.
4. L9 holds under condition A and the premises P1 to P13.
   The counterexamples below show that condition A is needed.

**Counterexample 1 without condition A: a user abort.**
`pays_for_search` admits `UserAbortError`, and the aggregation gives it precedence over out of phlo (`rholang/src/rust/interpreter/interpreter.rs:38-42`, F18).
The run needs no space.

1. A deploy runs three branches: $`P_A`$ makes operations that play logs, $`P_B`$ spends phlo, and $`P_C`$ calls `rho:execution:abort`.
2. In play, $`P_A`$ runs first, logs its last event, and runs out of phlo at its search charge.
   $`P_B`$ and $`P_C`$ then fail at their first charges, and play reports failure at $`\Lambda`$.
3. In replay, $`P_C`$ runs first and aborts.
   $`P_B`$ then spends past $`\Lambda`$, so replay runs out of phlo inline.
   $`P_A`$ then fails at its first charge, so replay never notes its events.
4. The aggregate error is `UserAbortError`, so `pays_for_search` holds, and the walk fails with `SearchMismatch` at the first event of $`P_A`$.
   So Casper rejects the honest block.
5. A replay schedule that runs $`P_A`$ first, as play did, notes the events of $`P_A`$.
   Its walk then finds every note, and the clamp reports out of phlo at $`\Lambda`$, so that schedule accepts the block.

Under the v6 meter no walk runs, but the same race reports the net cost for `UserAbortError`, which differs from the limit of play.

**Counterexample 2 without condition A: an operator error.**
`handle_error` charges `OperatorNotDefined` at the parsing cost (`rholang/src/rust/interpreter/interpreter.rs:319-326`), and `pays_for_search` refuses it.

1. A deploy evaluates `@"x"!(true + 1)` in one branch, and it runs search-heavy work in another.
   Its charges without searches fit the limit, and its searches pass it.
2. In play, the search charges pass $`\Lambda`$, so play reports out of phlo at $`\Lambda`$ (F18).
3. In replay, no charge fails inline, and the only error is `OperatorNotDefined` (`rholang/src/rust/interpreter/reduce.rs:2892-2895`).
4. No walk runs, and replay reports failure at the parsing cost, so Casper raises `ReplayCostMismatch` for every schedule.

Both counterexamples come from base code of `ca-canary`, and ruling B8 keeps the metering of the base, so this design does not change them.
Neither counterexample was run.

**Model check.**
`VerdictAgreement` requires $`\neg\mathit{Rejected}`$, the verdict and the cost of play (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1133-1139`).
`Rejected` is the walk that meets an IO event without notes (`Unnoted`).
`PriceLog` adds the search work of the log, or it clamps to out of phlo (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1041-1061`).

`Start` charges step 1 before CHECK-READY, and `RCommit` charges the issue and the result (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:853-880`).
The cut charges its issue and uses its IO row (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:943-958`).
The scenario `oop` runs every phlo limit from 0 to 18 under the legacy meter, and from 0 to 12 under the v6 meter.
The scenario `fail` runs every limit from 0 to 15 and from 0 to 10.
So the two scenarios reach a failure at each kind of charge.
The model walks only an evaluation without error, so it has no abort and does not cover condition A.

**Test evidence.**

- `space_queue_out_of_phlo_at_each_charge_class_replays_equal` (`rholang/tests/reified_queue_replay.rs:890`) plays one send on a queue name, which charges the first issue, a later issue, a search and a result.
  For each class, the limit is the phlo before that charge, plus the charge, minus one.
  Each play fails with `OutOfPhlogistonsError` at the limit, and its cost log ends at the charge of its class.
  The rigged replay of each play gives the same codes and the same cost.
  It passes the data check of a failed deploy, and it reaches the root of the pre-state.
- `space_queue_out_of_phlo_sweep_replays_equal` (`rholang/tests/reified_queue_replay.rs:1118`) sweeps the limits.
  Before the cut rule used its IO row, it failed at the limit 2516 with `SearchMismatch` ([decision 156](decision-register.md#decision-156)).
- `out_of_phlo_play_with_a_dormant_replay_ticket_passes` (`rholang/tests/reified_replay_adversarial.rs:263`) is the case in which both jobs run out of phlo in play ([CA3.16](#ca316-lemma-l10-record-completeness)).
- No test calls `rho:execution:abort` or an operator error, so no test reaches a counterexample of condition A.

#### CA3.16 Lemma L10: record completeness

**Statement.**

1. Assume that Casper accepts the replay of a deploy whose play succeeded.
   Then every space job of replay committed at its first row with no cut, and replay fired every COMM of the replay data.
2. On an honest log of a successful play, Casper accepts the replay, every space position of $`\ell`$ is used, and the replay data is empty.
3. On an honest log of a failed play, under the conditions of L9, Casper accepts the replay.
   Then `rig` with an empty log clears every ticket.

**Proof of part 1.**
Casper accepts a successful evaluation only when `check_replay_data` returns no failure (F22).
By E4 that check fails when any ticket is left, and by the base it fails when any COMM is left in the replay data.
Each way in which a job ends that leaves no ticket is a commit at its first row with no cut.

- A whole commit, and a normal end after a stored anchor, use the first row, which forgets the ticket (F13).
- A cut keeps a cut ticket (F15).
- A job without a first row keeps a dormant ticket, and a parked job keeps its parked ticket (F14).
- A woken job keeps its woken ticket until its first row commits.
- A job that fails before CHECK-READY raises an error, so the evaluation is not successful.

A fire removes the bindings of its COMM from the replay data (`rspace++/src/rspace/replay_rspace/space_replay.rs:834` and `rspace++/src/rspace/replay_rspace/space_replay.rs:913`).
So an empty replay data means that replay fired every COMM. ∎

**Proof of part 2.**
L6 gives every space position used and no ticket left.
A COMM of the log is the fire of a space job or of a host operation of play.
A space COMM position is used by its fire, which removes the bindings of the COMM (F12).

Replay runs every host operation of play (L6.2), and host replay fires each host COMM of play and removes its bindings (P2, `rspace++/src/rspace/replay_rspace.rs:1113-1146`).
So the replay data is empty.
L9 gives the verdict and the cost of play, so Casper accepts the replay. ∎

**Proof of part 3.**
L9 gives the verdict and the cost of play, and no `SearchMismatch`.
`check_replay_data` can fail only with `UnusedCommEvent` (`rspace++/src/rspace/replay_rspace.rs:487-505`).
Casper accepts that failure for a failed evaluation, and it then rigs an empty log, so BUILD clears the order state (F22, E3). ∎

**The cases of an early end.**

- A job whose staging failed in play has its record by R6, and the deploy failed, so its tickets do not matter (F22).
- A job of play whose hold was refused with no fire left has the stored anchor by R7.
  Replay ends its record normally after that row (F15).
  The last staging of that job can fail in play.
  Replay then raises the same error after the stored anchor, and the deploy fails in both modes (F22).
- A job whose record a proposer dropped stays dormant, and E4 reports it, which is the control `NoTicketReportUnsafe`.
- E4 does not check unused IO events, and the base does not check them either.
  Under the legacy meter the walk fails on an IO event without notes, and under the v6 meter nothing reports it.

**Model check.**
`RecordComplete` checks both parts with `Reported` and `Accepted` (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1087-1093` and `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1141-1143`).
The controls `NoRefusalTraceUnsafe` and `NoTicketReportUnsafe` refute it without the stored anchor of R7 and without E4.

**Test evidence.**

- `replay_without_the_anchor_of_a_job_fails_its_data_check` (`rholang/tests/reified_replay_adversarial.rs:124`) removes the anchor consume of the second of three queue jobs from the log.
  The second job then has no first row, the third waits on its rows, and the data check fails.
- `out_of_phlo_play_with_a_dormant_replay_ticket_passes` (`rholang/tests/reified_replay_adversarial.rs:263`) checks part 3.
  Both jobs run out of phlo in play, so the log holds the receive of one job and no row of the other.
  In replay the second job waits on a dormant ticket.
  The result, built as `evaluate` builds it with the net cost and the search walk, is `OutOfPhlogistonsError` at the limit.
  Only the dormant ticket is left, Casper accepts it for the failed deploy, and `rig(Vec::new())` clears it.

#### CA3.17 The model and its controls

Table CA3.2 maps each lemma to the definitions of the module that check it.
All lines are lines of `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla`.

| Lemma | Invariant or property | Module definition |
|---|---|---|
| L1 | Built into the atomic `Commit`, and used by `InOrderUse` | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:923-985` |
| L2 | `CoverageHolds` | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1122` |
| L3 | `Agreement`, first conjunct | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1116-1117` |
| L4 | `InOrderUse` | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1124-1126` |
| L5 | `Agreement`, second conjunct | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1116-1118` |
| L5.1 | `RSteps`, `FailStaging`, the commit of the staged operations of R6 in `Commit`, and the end rule of `Commit` | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:804-830`, `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:927-936`, `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:943-958` |
| L5.2 | None: play runs one job at a time and stops at the first failing charge, so the model has no late job | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:684-701` |
| L6 | `NoStall`, `NoFailClosed` and `ExactRows` | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1112-1120` |
| L7 | `VerdictAgreement` over all interleavings | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1139` |
| L8 | `Termination` by `Variant` and `Progress`, and `LinearWakes` | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1128-1131`, `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1145-1179` |
| L9 | `VerdictAgreement` with `Rejected` | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1133-1139` |
| L10 | `RecordComplete` with `Reported` and `Accepted` | `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1087-1093`, `formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:1141-1143` |

The 11 configurations that pass are `MC_RiggedSpaceReplayOrder_Cap`, `_Chain`, `_Counter`, `_Dup`, `_Fail`, `_Fail_V6`, `_Join`, `_Oop`, `_Oop_V6`, `_Refuse` and `_Restore`.
Each of them sets `DropRecord` to true, so `Init` can drop the record of one job (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:721-745`).
So `RecordComplete` also covers a log with a dropped record, and the other invariants hold for the honest log.
The script `scripts/check-reified-rspaces-tla-invariants.sh` runs the configurations and the controls.

Table CA3.3 lists the 17 controls.
Each control sets one constant to false, and the model then breaks exactly the invariant in the last column.
Each control except `NoTicketReportUnsafe` also sets `DropRecord` to false.

| Control | Constant | Scenario and meter | Rule removed | Refuted invariant |
|---|---|---|---|---|
| `NoDeclareUnsafe` | `Declare` | `dup`, legacy | The declaration of R0 | `LinearWakes` |
| `CounterOwnFirstUnsafe` | `CounterAnchor` | `counter`, legacy | The anchor of counter kinds (R0) | `LinearWakes` |
| `NoPredecessorsUnsafe` | `Predecessors` | `counter`, legacy | R2 | `NoFailClosed` |
| `NoRowCheckUnsafe` | `RowCheck` | `refuse`, v6 | R3 and R5 | `Agreement` |
| `NoCoverageUnsafe` | `AnchorOnly` | `dup`, legacy | The anchor of an anchor-only transaction (R0) | `Agreement` |
| `NonAtomicParkUnsafe` | `AtomicPark` | `counter`, legacy | The check again inside PARK | `NoStall` |
| `EarliestKeyUnsafe` | `ExactNeed` | `counter`, legacy | The needed count of each entry | `LinearWakes` |
| `SingleKeyUnsafe` | `EveryKey` | `join`, legacy | An entry for each missing channel | `NoStall` |
| `NoFailTraceUnsafe` | `FailTrace` | `fail`, legacy | R6 | `VerdictAgreement` |
| `FailFirstRowOnlyUnsafe` | `FailPrefix` | `fail`, legacy | The commit of the staged operations of R6 ([decision 158](decision-register.md#decision-158)) | `VerdictAgreement` |
| `LateFirstChargeUnsafe` | `FirstCharge` | `oop`, legacy | Step 1 before CHECK-READY | `VerdictAgreement` |
| `NoRefusalTraceUnsafe` | `RefusalTrace` | `refuse`, v6 | The stored anchor of R7 | `RecordComplete` |
| `NoTicketReportUnsafe` | `TicketReport` | `dup`, legacy, with `DropRecord` | E4 | `RecordComplete` |
| `SearchBeforeLogUnsafe` | `LogBeforeSearch` | `oop`, legacy | The log before the search charge (step 7) | `VerdictAgreement` |
| `AnyFirstEndUnsafe` | `AnchorEnd` | `oop`, legacy | The normal end only after an anchor (R3) | `VerdictAgreement` |
| `CutWithoutIssueUnsafe` | `CutIssue` | `oop`, legacy | The issue charge of the cut rule | `VerdictAgreement` |
| `CutDropsIoUnsafe` | `CutIo` | `oop`, legacy | The IO row of the cut rule | `VerdictAgreement` |

The control `CutDropsIoUnsafe` shows why the IO row of the cut is needed for (α) of L9.
Play runs the jobs `p2`, `t1` and `at` with the limit 10.
It logs the counter take of `t1` at position 5, and it then runs out of phlo at its search charge.
Without the IO row of the cut, replay leaves position 5 unused, and the walk finds no notes for it.
So `Rejected` holds for the honest log.

The model abstracts the code in these ways (`formal/tlaplus/reified_rspaces/RiggedSpaceReplayOrder.tla:151-191`):

- One space, with the channels $`C`$, $`x`$, $`y`$ and $`k`$, and fixed lock keys except the phase B growth of a produce.
- One unit for each issue, search and result charge.
- No abort, no forged log other than a dropped record, and no change of the join graph.
- The notes of the walk belong to positions, and the code keys them by hash, so the model is the stricter of the two.
- The lease check of rule TH-9 runs after the whole staging (`check_leases`, `rholang/src/rust/interpreter/spaces/generic.rs:3161-3170`).
  The kind `ltake` stands for a staging whose fire holds a second theory lease, so its error depends on that fire (`LeaseErr`).
- Under the v6 meter, `Init` chooses the refusals of the holds of each job (`Refusals`).
  The model excludes only the fire of a take.
  So only a job whose user fire is a take gets a refusal of one user fire.

#### CA3.18 Corrected statements and open points

Table CA3.5 lists the lemmas whose statements differ from the outline of the plan.

| Lemma | Outline of the plan | Proven statement | Reason |
|---|---|---|---|
| L2 | Ordered "through $`X`$ or through $`C(\mathit{sid})`$" | Ordered by $`\rightsquigarrow`$ or $`\rightsquigarrow^{+}`$ | A declared transaction reads its join closure, and a later change of the join graph can carry the order through other transactions (case 3c) |
| L4 | For every log | For a log whose IO events name the channels of the sources whose hashes they carry | The order state reads the channel hashes of the log as they are, and a forged event can carry the hash of one source and name other channels |
| L5 | For each committed transaction | For each early job under $`H`$: the earlier commits use exactly their records, and the predecessors in play are faithful. Lemma L5.2 and P12 treat the late jobs | A logged-unapplied operation (row U1 of Table CA3.4) makes a replay commit unfaithful, and the jobs after it in play can then stage another way |
| L6 | Every job of an honest log commits | Every job commits on an honest log of a successful play. L6.1 holds when replay does not run out of phlo inline | After a failed play, replay can run jobs that play never ran, and they stay dormant |
| L7 | All schedules of one log | All schedules of an honest log, under condition A and the premises P1 to P13 | Counterexample 1 of [CA3.15](#ca315-lemma-l9-verdict-agreement) |
| L8 | At most two stagings and $`2 + g_J`$ attempts | One staging, at most $`2 + g_J`$ attempts on an honest log, and at most $`1 + L`$ in general | Rigged replay stages only the passing attempt (F27), and a forged log can move the first row |
| L9 | Replay makes every charge of play at the same point | Under condition A and the premises P1 to P13, the verdict and the cost agree | Under the legacy meter, replay runs past the failure point of play, and the clamp decides in case 2.iii |
| L10 | Every position of $`\ell`$ is used | Every space position is used after a successful play, and host positions are never used. After a failed play, the tickets are left and accepted | Host replay does not use the order state, and a failed play leaves dormant and cut tickets |

The open points of this section are these.

- Condition A excludes two base defects of `ca-canary`: a user abort and an operator error in a deploy that runs out of phlo.
  Ruling B8 keeps the metering of the base, so a fix belongs to the base.
- Premise P12 is not proven, and it matters only after a failed play under the legacy meter, except its part (a).
  Its part (a) fails if a job that stages past the end of its record meets an event of another job with the same source.
  That needs a shared re-offer of a persistent record at the next position of the projection, after a declared first row on another channel.
- Its parts (b) and (c) are proven for a late job whose record starts with its anchor (L6.1).
  For a late declared job, part (b) fails if a logged-unapplied store changes the first operation of that job.
  For example, a VectorDB receive could then re-offer a stored persistent lead first, so it would stage its anchor first.
  ROW would find no row, the cut would leave the IO row unused, and the walk would reject the honest failed block.
  A job that then stages nothing fails in `hold_staging` with `ReduceError` at the limit (F30), so that case is safe.
- Part (c) can fail only if a late declared job $`U`$ commits before an early job $`T`$ with $`T \rightsquigarrow^{+} U`$.
  That needs a late job on the chain whose lock-key set in replay lacks a channel of its join closure in play.
  Otherwise the argument of Claim B of L5 orders the chain, and $`U`$ commits after $`T`$.
  No such log is known, and no test or scenario reaches one.
- Schedule independence on a forged log is not proven, and the model covers only a dropped record.
- Premises P3 to P7, P11 and P13 come from the design of the plans, the join engine, the namespace and the reducer.
  This section does not prove them.
- Under the v6 meter, the order independence of the gated charges and the class of the cut issue under settling rest on P10.
- The seq claims of the volatile registry depend on the order, and the tests of R.10 cover them.
  These proofs cover the state of the channels only.
  The volatile sweep runs after the drain, so it races with no job (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:317-332`).

### CA4. Cost mapping

This part gives the charges of a space operation on `ca-canary` ([decision 157](decision-register.md#decision-157)).
Ruling B8 bounds each charge ([CA1.1](#ca11-the-rules-that-bound-the-base-change)).
So the metering code of `ca-canary` does not change, and a space operation meters as the host operations that make it up.
The plan of the base change names the cost rules C1.1 to C1.9, the list C2, the table C3 and the checks C5 [[CAPLAN](decision-register.md#ref-caplan)].
This part states each rule as the branch builds it, with the code of the branch and the functions of `ca-canary` that this code calls.
The base edits E7 to E14 of [CA5](#ca5-base-edit-register) are the edits of `ca-canary` files that these rules need.

#### CA4.1 Terms and symbols

Table CA4.1 defines the terms of CA4 and CA5.
The [glossary](glossary.md) defines the general terms, for example [phlo](glossary.md#phlo), [COMM event](glossary.md#comm-event), [seal](glossary.md#seal), [anchor](glossary.md#anchor), [re-issue](glossary.md#re-issue) and [rigged replay](glossary.md#rigged-replay).

*Table CA4.1. The terms of the cost mapping.*

| Term | Meaning |
|---|---|
| [Host operation](glossary.md#host-operation) | One produce or one consume of `ChargingRSpace` over the default space of `ca-canary`, with the COMM that it fires, if any |
| [Space transaction](glossary.md#space-transaction) | The staged operations of one space job that commit together under the locks of their channels |
| Space job | The work of one space operation: its first-row charge, its readiness check, its plan, its staging and its commit (`run_plan`, `rholang/src/rust/interpreter/spaces/generic.rs:3217`) |
| Row | One produce or one consume that a space transaction commits. A COMM row is the fire that a row triggers, and it charges as the result of that row |
| Row class | The host form in which a row charges (`RowClass`, `rholang/src/rust/interpreter/reified/charges.rs:68-86`). `Host` is a plain host operation. `Reissue` charges as `reissue_produce` or `reissue_consume`, and `Restore` charges as `produce_peeks` restores a datum |
| Schedule charge | A charge of the cost schedule for the evaluation of a term, for example `send_eval_cost` (`rholang/src/rust/interpreter/accounting/costs.rs:362`) |
| Issue charge | The storage charge of `produce_issue` or `consume_issue`, which a host operation makes with `charge_reserving` before it logs its event (`rholang/src/rust/interpreter/storage/charging_rspace.rs:538`, `545`) |
| Search charge | `search_cost` of the search work of an operation (`rholang/src/rust/interpreter/accounting/costs.rs:119`), charged in the scope of `search_charge::charged` (`rspace++/src/rspace/search_charge.rs:145`) |
| Result charge | The charges after the operation applied: `handle_result` in the legacy mode, and `left_in_space_match` or the `None` arms of the rule under `LeftInSpace` |
| `LeftInSpace` | The storage rule of `ca-canary` that books the payer of each record that a deploy leaves in the space (`rholang/src/rust/interpreter/accounting/storage_rule.rs:8`). The v6 executor turns it on for each deploy (`casper/src/rust/v6/executor.rs:265`) |
| Legacy mode | The storage rule of a cost manager without a `LeftInSpace` book. `handle_result` then refunds the storage of what a COMM removes |
| v6 meter | The `MembraneMeter` of the v6 executor. It holds the needs of each COMM against the limit of each wallet, and it never releases a hold (`rholang/src/rust/interpreter/accounting/membrane.rs:131-154`) |
| Firing | The bound of one fired body under the v6 meter (`membrane::firing`, `rholang/src/rust/interpreter/accounting/membrane.rs:268`). A produce or a consume inside a firing runs later, as a deferred operation of the firing (`Firing::defer`, `rholang/src/rust/interpreter/accounting/membrane.rs:239`) |
| Settling | The scope `membrane::settling` (`rholang/src/rust/interpreter/accounting/membrane.rs:294`). In it, a gated charge does not count as an unbounded charge, and its amount does not change (`rholang/src/rust/interpreter/accounting/mod.rs:149-151`) |
| Space syntax | A `use` block, a space annotation `new x : s`, the params of a send, the query of a receive bind, `EFree` or `EParams` ([decision 112](decision-register.md#decision-112)) |
| Ordinary deploy | A [deploy](glossary.md#deploy) that names no Reified URN and whose terms hold no space syntax ([decision 161](decision-register.md#decision-161)) |

Table CA4.2 defines the symbols of CA4.
A wallet is the payer of a seal, and the v6 meter keys each wallet by its canonical bytes.

*Table CA4.2. The symbols of the cost mapping.*

| Symbol | Meaning |
|---|---|
| $`t`$ | A send or a receive whose evaluation runs one space operation |
| $`o_t`$ | The space operation of $`t`$ |
| $`\Phi(t)`$ | The phlo that the evaluation of $`t`$ charges |
| $`\Phi_{\mathrm{sched}}(t)`$ | The schedule charges of $`t`$ |
| $`R(o)`$ | The produce and consume rows that the transactions of the operation $`o`$ commit |
| $`\iota(r)`$, $`\sigma(r)`$, $`\rho(r)`$ | The issue charge, the search charge and the result charge of the row $`r`$ |
| $`T`$ | A space transaction |
| $`C(T)`$ | The COMMs that $`T`$ staged, $`c_1`$ to $`c_k`$ in staging order |
| $`n_w(c)`$ | The need of the COMM $`c`$ from the wallet $`w`$, as `MembraneMeter::comm_needs` computes it. A need is not negative |
| $`N_w(T)`$ | The total need of $`T`$ from the wallet $`w`$ |
| $`h_w`$ | The amount that the meter holds for $`w`$ before the hold |
| $`\ell_w`$ | The limit of $`w`$, the value of `funding.limit` for its owner |

#### CA4.2 The charge order of one operation

The cost mapping has one target.
For a term $`t`$ that runs one space operation, the phlo of its evaluation is its schedule charges plus the host charges of each row:

```math
\Phi(t) \;=\; \Phi_{\mathrm{sched}}(t) \;+\; \sum_{r \in R(o_t)} \bigl(\iota(r) + \sigma(r) + \rho(r)\bigr)
```

Each summand is a charge that `ca-canary` makes for a host operation, through the same function.
So the phlo of a space operation equals the phlo of its rows as host operations, and the check C5.1 tests this equality.
The issue charge of the first row of a job counts once, although the job charges it before its commit.
Under the v6 executor, searches are free, so $`\sigma(r) = 0`$ for each row (`casper/src/rust/v6/executor.rs:267`).

A host send of `ca-canary` first charges its schedule charges in `eval_send` (`rholang/src/rust/interpreter/reduce.rs:1349`).
Its produce then charges in five steps.

`ChargingRSpace::produce` checks the nesting of the channel and of the datum (`rholang/src/rust/interpreter/storage/charging_rspace.rs:168-169`).
It then charges the issue with `charge_reserving`, unless a skip rule holds (`rholang/src/rust/interpreter/storage/charging_rspace.rs:170-178` and `211-215`).
It runs the produce of `RSpace` in the scope of its search charger (`rholang/src/rust/interpreter/storage/charging_rspace.rs:180`, `218`).
`RSpace::locked_produce` logs the event, charges the search work, and stores the datum or fires a waiter (`rspace++/src/rspace/rspace/ops_produce.rs:49`, `274`, `315` and `79`).
Last, `ChargingRSpace` charges the result (`rholang/src/rust/interpreter/storage/charging_rspace.rs:186`, `223`).

A consume takes the same steps (`rholang/src/rust/interpreter/storage/charging_rspace.rs:89-157`, `rspace++/src/rspace/rspace/ops_consume.rs:43`, `79` and `135`).
A space operation keeps these five steps for each of its rows, and it adds the steps of a job around them.
The procedures below give both orders.
HOST-PRODUCE is the host operation, and SPACE-OPERATION, RUN-JOB, CHARGE-FIRST, COMMIT, RESULT and ISSUE are the space operation.
The numbers 1 to 5 mark the same step in both.

```text
HOST-PRODUCE(channel, datum, persist)
    1  check_nesting(channel) and check_nesting(datum)
       if not take_precharged() and no skip rule holds:
           charge_reserving(produce_issue(channel, datum, persist))
       under LeftInSpace: announce the datum with the payer seal::current()
    in the scope search_charge::charged(charger):
       2  log_produce(event)
       3  search_charge::charge(work)
       4  store the datum, or fire a matched waiter
    5  if the storage rule is LeftInSpace:
           left_in_space_match(the COMM), or the None arm of the rule
       else:
           handle_result(the COMM, or none)

SPACE-OPERATION(t)
    charge the schedule charges of t, as for a host send or receive
    if t routes to the default space:
        run HOST-PRODUCE or HOST-CONSUME
        return
    if a firing f is open:
        CHARGE-FIRST(job of t)
        f.defer(seq::inherit(seal::within(seal::current(), RUN-JOB(job of t))))
        return
    RUN-JOB(job of t)

RUN-JOB(job)
    in the scope search_charge::charged(search_charger(cost)):
        CHARGE-FIRST(job)
        CHECK-READY(job)
        stage the plan, and test each guard with guard_holds only
        if play runs under the v6 meter:
            loop:
                if hold_comms(meter, the staged COMMs): leave the loop
                if the transaction stages a program fire:
                    exclude the last program fire, and stage again
                else:
                    discard the staging, stage the anchor alone, and leave the loop
        set_charges(HostCharges of the job)
        COMMIT(the transaction)

CHARGE-FIRST(job)
    if the job charged its first row: return
    in settling when the class of the first row is Reissue or Restore:
        1  check_nesting on the terms of the first row
           the issue charge of the first row, unless a skip rule of its class holds
    keep the issue state of the first row for the commit

COMMIT(transaction)
    if prices_searches:
        works := search_works(the store before the transaction, the staged rows)
    for each row r, in staging order:
        1  ISSUE(r), in settling when the class of r is Reissue or Restore
        2  log the event of r
        3  search_charge::charge(the work of r)
        4  store or park the record of r, or fire the waiter of r
        5  RESULT(r), in settling when the class of r is Reissue or Restore

RESULT(r)
    if the storage rule is LeftInSpace:
        left_in_space_match(the COMM of r), or the None arm of the rule
    else:
        handle_result(the COMM of r, or none)

ISSUE(r)
    if r is the first row of the job and no commit used its first charge:
        state := the issue state that CHARGE-FIRST kept
    else:
        check_nesting on the terms of r
        if no skip rule of the class of r holds:
            charge_reserving(the issue charge of r)
    under LeftInSpace, for a produce: announce the datum with the payer seal::current()
```

The code of each step is the following:

- **Routing.** The hooks of base edit E9 run after the schedule charges of the term (`rholang/src/rust/interpreter/reduce.rs:1349`, `1399`). A route to the default space reaches `produce` or `consume` of the base. Without a use-context, the hook passes the arguments of the base unchanged (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:583`, `749-756`).
- **Deferral.** `space_op_from` charges the first row and defers the job under a firing (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1243-1263`). `produce_inner` and `consume_inner` defer a host operation at the same point (`rholang/src/rust/interpreter/reduce.rs:792-815`, `910-942`).
- **Job.** `run_job` runs the job in the scope of the search charger (`rholang/src/rust/interpreter/reified/runtime.rs:327-338`). `charge_first_row` is CHARGE-FIRST, and `prepare_collection_op` calls it (`rholang/src/rust/interpreter/spaces/generic.rs:2487-2503`, `3055`).
- **Plan.** `run_plan` runs CHECK-READY, the readiness check of [CA2.6](#ca26-the-steps-of-a-job). Then it stages, holds and sets the charges (`rholang/src/rust/interpreter/spaces/generic.rs:3236`, `3287`, `3397-3443` and `3335`).
- **Commit.** The commit computes the search works only when `prices_searches` holds (`rspace++/src/rspace/space_store_handle.rs:3842-3857`). The play host runs steps 1 to 5 for each row (`rspace++/src/rspace/rspace/space_play.rs:151-182`, `222-265`).
- **Charges.** `HostCharges::issue` is ISSUE, and `HostCharges::result` is RESULT (`rholang/src/rust/interpreter/reified/charges.rs:205-237`). Both run in settling for the classes `Reissue` and `Restore` (`settle_if`, `rholang/src/rust/interpreter/reified/charges.rs:360-365`).

![A sequence diagram with seven participants: the reducer, ChargingRSpace, RSpace and the cost manager with the v6 meter, all host code of ca-canary, then the space job, the commit of a space transaction and HostCharges, which are Reified code. The first section shows the host produce of ca-canary: the reducer charges send_eval_cost and the substitution, ChargingRSpace runs step 1, the nesting check and the issue charge unless precharged, RSpace runs step 2, the log of the event, step 3, the search charge, and step 4, the store or the COMM, and ChargingRSpace runs step 5, handle_result or left_in_space_match. The second section shows one space operation: the same schedule charges, the routing to a space, a note that under a firing the hook charges the first row and defers the job, the first-row charge of the job, the readiness check and the staging with a guard-only search, the v6 hold of the sum of the needs of all COMMs of the transaction, and a group in which a refused hold excludes the last program fire and stages again or stores the anchor alone. The commit then runs inside the search charger, walks the store only when prices_searches holds, and charges each row with the same steps 1 to 5 through HostCharges. A note says that a row that issues a stored record again charges under settling. The third section shows replay: play_meter gives no meter, so no hold is refused, HostCharges and handle_result hold each recorded COMM, and legacy replay prices the search of each row from the log of play. A legend gives the colors of host code, Reified rholang code and the Reified substrate, and the arrows for a call or charge, an effect on the store or the log, a read or return, and a refused hold.](diagrams/63-space-operation-charges.svg)

*Figure CA4.1. Source: [diagrams/63-space-operation-charges.puml](diagrams/63-space-operation-charges.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

Under the v6 meter, a host search holds the needs of each COMM that it finds, with one host hold for each COMM (`seal::admits_comm`).
A space transaction holds the sum of the needs of its COMMs in one hold, the joint hold.
For each wallet $`w`$, the total need of $`T`$ is

```math
N_w(T) \;=\; \sum_{c \in C(T)} n_w(c).
```

The joint hold fits when all seal records and all wallets of the sum decode, and when for each such wallet

```math
h_w + N_w(T) \;\le\; \ell_w .
```

**Lemma CA4.1 (joint hold).**
Both forms start from the held amounts $`h_w`$, and the host holds run in the order $`c_1`$ to $`c_k`$.
Then the joint hold of $`T`$ fits if and only if each host hold of $`c_1`$ to $`c_k`$ fits.
When they fit, both forms end with the amount $`h_w + N_w(T)`$ held for each wallet $`w`$.

*Proof.*
Take an index $`j`$, and suppose that the host holds of $`c_1`$ to $`c_{j-1}`$ fit.
Then the meter holds $`h_w + \sum_{i<j} n_w(c_i)`$ for each wallet $`w`$.
The host hold of $`c_j`$ then needs three conditions (`rholang/src/rust/interpreter/accounting/rev_stack/seal.rs:283-304`, `rholang/src/rust/interpreter/accounting/membrane.rs:131-154`).
The seal records of $`c_j`$ decode, and each wallet of its needs decodes.
Each such wallet $`w`$ meets this bound:

```math
h_w + \sum_{i < j} n_w(c_i) + n_w(c_j) \;\le\; \ell_w .
```

*Decoding.*
A COMM whose seal records do not decode refuses its host hold and the joint hold (`rholang/src/rust/interpreter/reified/charges.rs:264-293`).
The joint hold tests the wallets of the needs of $`c_1`$ to $`c_k`$, and these are the wallets that the host holds test.
So a failure to decode refuses the joint hold if and only if it refuses a host hold.

*From left to right.*
Suppose that the joint hold fits, and that the host holds before $`c_j`$ fit.
The needs are amounts, so they are not negative.
So for each wallet $`w`$ of the needs of $`c_j`$, the left side of the bound is at most $`h_w + N_w(T)`$, which is at most $`\ell_w`$.
So the host hold of $`c_j`$ fits, and by induction on $`j`$ each host hold fits.

*From right to left.*
Suppose that each host hold fits.
Take a wallet $`w`$ of the joint hold and the last COMM $`c_j`$ with a need from $`w`$.
The later COMMs need nothing from $`w`$, so the bound of $`c_j`$ is $`h_w + N_w(T) \le \ell_w`$.
This holds for each wallet, so the joint hold fits.

*Amounts at the end.*
After the host holds of all $`k`$ COMMs, the meter holds $`h_w + N_w(T)`$ for each wallet $`w`$.
The joint hold adds the same sums.

*Overflow.*
The bounds above are bounds on integers, and the code computes each sum with `checked_add`.
A sum that overflows is larger than the largest amount, and $`\ell_w`$ is an amount.
So each check refuses exactly when its bound on integers fails, also when a sum overflows.
This proves the lemma. ∎

**Corollary CA4.2.**
When the joint hold is refused, a host hold in the sequence is refused too.
The host then keeps the holds of the COMMs before it, and the transaction keeps no hold.
Rule R7 of [decision 156](decision-register.md#decision-156) then excludes the last program fire and stages again, or it stores the anchor alone.
[CA6](#ca6-findings-and-limits) gives the effects of rule R7 on the deployers.

#### CA4.3 The rules C1.1 to C1.9 as built

Each rule below gives what the branch builds, the code of the branch and the functions of `ca-canary` that the code calls.
A function of `ca-canary` that a rule calls keeps its code, and base edits E7 and E8 only change the visibility of some of them.

##### C1.1 One charging code path

1. **Rule.** Each produce or consume row of a space transaction charges as one host operation. It calls the functions of `ChargingRSpace` for that operation, in their order. A COMM row is the result of the row that triggered it.
2. **Seam.** The commit of the substrate calls `issue` before a row logs its event, and `result` after the row applied (`SpaceOpCharges`, `rspace++/src/rspace/space_store_handle.rs:473-490`). `HostCharges` implements the two calls in `rholang` (`rholang/src/rust/interpreter/reified/charges.rs:205-237`). `ca-canary` has no seam to reuse, so the trait lives in a new module of the substrate.
3. **Issue.** `issue_charges` runs the nesting checks and the issue charge of the host operation (`rholang/src/rust/interpreter/reified/charges.rs:369-429`). It skips the issue where `ChargingRSpace` skips it (`rholang/src/rust/interpreter/storage/charging_rspace.rs:103-111`, `168-178` and `211-215`). These cases are a precharged operation, a datum that `LeftInSpace` restores, and a re-issue in the legacy mode. The row class `Reissue` takes the place of the test `is_reissue` of `ChargingRSpace`.
4. **Result.** `result_charges` calls `handle_result` in the legacy mode and `left_in_space_match` under `LeftInSpace` (`rholang/src/rust/interpreter/reified/charges.rs:433-510`). A row without a COMM takes the `None` arms of `ChargingRSpace`, with `with_rule` and `refund`. So the replay hold, the COMM ledger, the refunds, the copies and the storage of the events come from the code of a host row.
5. **Trigger identity.** A consume trigger takes its identity from `consume_id_bytes`, and a produce trigger takes the random state of its datum, as in `ChargingRSpace` (`rholang/src/rust/interpreter/storage/charging_rspace.rs:113`, `217`). Base edit E7 makes the six private items visible, and no code moves.
6. **Re-issue rows.** A row that issues a stored record again charges in the host form of that re-issue, in settling (`settle_if`, `rholang/src/rust/interpreter/reified/charges.rs:360-365`). `first_class` gives the class of the first own row of a job (`rholang/src/rust/interpreter/spaces/generic.rs:2470-2479`). A persistent produce, a consume or a join issued again charges as `reissue_produce` and `reissue_consume` charge (`rholang/src/rust/interpreter/reduce.rs:780-790`, `896-908`). A produce that is not persistent charges as `produce_peeks` restores a datum, in the settled scope of `restore_scope` (`rholang/src/rust/interpreter/reduce.rs:1149-1170`, `259-261`). Settling only skips a count of unbounded charges, so the amounts stay the amounts of the host.
7. **First row.** The first row of a job charges its issue before the readiness check (`charge_first_row`, `rholang/src/rust/interpreter/spaces/generic.rs:2487-2503`). The commit then skips the issue of that row once (`first_row`, `rholang/src/rust/interpreter/reified/charges.rs:191-201`). A job that parks keeps this charge, so it charges nothing more when it resumes. When no commit used the charge, the job issues its operation again under `membrane::precharged`, as a deferred host operation does (`rholang/src/rust/interpreter/reified/charges.rs:166-168`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:1398-1404`).
8. **Payers.** The payers follow `handle_result`. The trigger of a row pays under `seal::current()`, and each stored record pays under its own seal.
9. **Nesting.** `wrap_datum` pushes the envelope as a sibling `Par` before the payload, so the envelope adds no nesting depth (`rholang/src/rust/interpreter/spaces/record.rs:270-279`). So the nesting check of a space row reads the depth of the payload, as the check of a host send does (`rholang/src/rust/interpreter/nesting.rs:12`). The test `space_set_discipline_deep_term_is_a_member` stores a payload of `MAX_NESTING_DEPTH` levels, and a payload one level deeper fails with `NestingLimitExceeded` (`rholang/tests/reified_set.rs:2179`). The base test `a_value_passes_up_to_the_nesting_limit_and_not_beyond_it` checks the same limit for a host value (`rholang/tests/nesting_limit_spec.rs:154`). The plan stated that the envelope adds depth, and the code shows that it adds none.
10. **Schedule charges of the new terms.** The values of params and queries charge their substitution, as the data of a send does (`evaluated_value`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:494-497`). `EFree` and `EParams` charge `collection_eval_cost`, the entry of the collection terms (`rholang/src/rust/interpreter/reduce.rs:3452`, `3471-3473`). A `use` block takes no entry of its own (`eval_use`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:379-396`). Its space reference charges its substitution, as the channel of a send does (`space_ref`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:475-490`).

##### C1.2 Meter holds

1. **Rule.** In play under the v6 meter, the commit holds the needs of all COMMs of a transaction in one hold, all or nothing. A refused hold applies rule R7 of [decision 156](decision-register.md#decision-156).
2. **Search.** The search of a space tests only the guard, with `guard_holds` (`rholang/src/rust/interpreter/spaces/matching.rs:56`, `68`). `Matcher::check_commit` of `ca-canary` tests the guard and then calls `seal::admits_comm`, which holds the needs of the COMM in play (`rholang/src/rust/interpreter/matcher/match.rs:97-100`, `rholang/src/rust/interpreter/accounting/rev_stack/seal.rs:318-335`). No code releases a hold, and the planner can drop a fire and stage again. So a hold in the search could outlive its fire, and the space search takes no hold. Base edit E8 makes `guard_holds` visible.
3. **Needs.** `hold_comms` computes the needs of each staged COMM as `seal::holds_comm` computes them, with `comm_records`, `firing_owners` and `MembraneMeter::comm_needs` (`rholang/src/rust/interpreter/reified/charges.rs:264-293`, `rholang/src/rust/interpreter/accounting/rev_stack/seal.rs:283-304`). It sums the needs for each wallet, and one call of `MembraneMeter::hold` holds the sums (`rholang/src/rust/interpreter/accounting/membrane.rs:131-154`). A COMM whose seal records do not decode refuses the hold, and so does a sum that overflows. Base edit E8 makes `comm_records` visible.
4. **Owners.** A parked waiter holds the body of the program inside an envelope. So the owners come from the body, as the bound of the firing does (`rholang/src/rust/interpreter/reified/charges.rs:301-310`, `rholang/src/rust/interpreter/spaces/record.rs:1334-1339`).
5. **Sites.** The plan of a job holds after its staging and before `set_charges` (`hold_staging`, `rholang/src/rust/interpreter/spaces/generic.rs:3397-3443`). On a refused hold, the plan excludes the last program fire and stages again. With no program fire left, it stores the anchor alone (`rholang/src/rust/interpreter/spaces/generic.rs:3434-3440`). An allocation job holds at the same point, and on a refused hold it stores its anchor alone (`rholang/src/rust/interpreter/spaces/generic.rs:3955-3965`).
6. **Replay.** `play_meter` gives no meter in replay, so replay never refuses a hold (`rholang/src/rust/interpreter/reified/charges.rs:255-257`). `handle_result` and `left_in_space_match` hold each recorded COMM with `hold_replayed_comm`, as for a host COMM (`rholang/src/rust/interpreter/storage/charging_rspace.rs:455`, `617`). That function reads the owners of the envelope. So `hold_replayed_body` first holds the needs that only the body shows (`rholang/src/rust/interpreter/reified/charges.rs:316-348`), and replay holds what play held.
7. **Proof.** Lemma CA4.1 shows that a joint hold that fits holds what the host holds of each COMM hold.

##### C1.3 Envelopes

1. **Rule.** The record envelope carries the seal of `ca-canary` (`ListParWithRandom.seal`, `TaggedContinuation.seal`) in place of the cost authority of the old base.
2. **Datum.** A datum takes its seal from `stored_seal()` in `eval_send`, as on `ca-canary` (`rholang/src/rust/interpreter/reduce.rs:1384`, `1812`). `wrap_datum` keeps that seal (`rholang/src/rust/interpreter/spaces/record.rs:270-279`).
3. **Continuation.** A continuation takes its seal from `continuation_seal` (`rholang/src/rust/interpreter/reduce.rs:1820`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:757`).
4. **Records of the job.** A record that a job stores itself takes `stored_seal()` of the operation, which the hook reads (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:786`, `800`, `845` and `1094`). An example is the anchor of the job. So a record carries no seal where `ca-canary` records none.

##### C1.4 Routing

1. **Rule.** The hooks stay in `eval_send`, `eval_receive` and `eval_new`, where these functions call `produce`, `consume` and the evaluation of the body. They run after the schedule charges of the term.
2. **Send.** `eval_send` calls `reified_produce` in place of `produce` (`rholang/src/rust/interpreter/reduce.rs:1379`). A send that routes to the default space calls `produce` with the same arguments (`dispatch_send`, `rholang/src/rust/interpreter/reified/reducer_hooks.rs:583`).
3. **Receive.** `eval_receive` calls `reified_consume` (`rholang/src/rust/interpreter/reduce.rs:1470`). With no use-context, no query and only channels of the default space, it calls `consume` with the same arguments (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:749-756`).
4. **New.** `eval_new` calls `reified_new` after it draws the names (`rholang/src/rust/interpreter/reduce.rs:1775`). A `new` without space annotations and without a use-context evaluates its body as the base does (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:901-912`).
5. **Firing.** Under a firing, `space_op_from` charges the first row and then defers the job with `Firing::defer`, under `seal::within(seal::current(), …)` (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1243-1263`). `produce_inner` and `consume_inner` defer a host operation at the same point with the same functions (`rholang/src/rust/interpreter/reduce.rs:792-815`, `910-942`). Their charge at the deferral is the issue charge, and their code does not change.
6. **Allocator spaces.** Under a firing, a `new` with allocator spaces charges the first row of each allocation job (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1104-1119`). Then it defers the jobs and its body as one deferred operation, with no new firing (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1046-1069`). [CA6](#ca6-findings-and-limits) gives the effect of this deferral.
7. **Fires.** The fires of a space job go out through `dispatch_task` and `join_comm_tasks` of the base (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1352`, `1386` and `1408`, `rholang/src/rust/interpreter/reduce.rs:311`, `709`). So each body runs under the seal of its record, the bound of its firing and the scope of the deferred dispatches.
8. **Classes.** `classify_channel` sorts each channel into a routing class (`rholang/src/rust/interpreter/reified/route.rs:125-159`). `route` sends system channels, default objects, plain unforgeable names and storage channels to the default space (`rholang/src/rust/interpreter/reified/route.rs:172`). A forged name goes there too when no use-context holds it. `new` draws ids of 32 bytes, and a Reified id has 2 bytes or at least 34 bytes (`crypto/src/rust/hash/blake2b512_random.rs:169-178`, `rholang/src/rust/interpreter/spaces/namespace.rs:340`). So no name of an ordinary deploy routes to a space.

##### C1.5 Search charge

1. **Rule.** A space operation pays the search charge of its host operations (ruling B5 of [decision 157](decision-register.md#decision-157)). Legacy replay computes the search costs again from the log of play, and the space rows are in that log.
2. **Play.** When `prices_searches` holds, the commit computes the works with `search_charge::walk_work` over the store before the transaction (`rspace++/src/rspace/rspace/space_play.rs:91-111`, `rspace++/src/rspace/space_store_handle.rs:3842-3857`). `prices_searches` is true when searches are not free (`rholang/src/rust/interpreter/reified/charges.rs:241`).
3. **Charge.** The play host charges the work of each row after the row logs its event (`charge_searches`, `rspace++/src/rspace/rspace/space_play.rs:140-146`, called at `165` and `234`). It passes `search_charging_required` of `RSpace`, as `RSpace` does for a host row (`rspace++/src/rspace/rspace/ops_consume.rs:79`). So a search charge that runs out of phlo leaves its event in the log of play, and legacy replay prices that event too.
4. **Replay.** The rigged replay computes no work in its commit (`rspace++/src/rspace/space_store_handle.rs:2329-2343`). Legacy replay prices the searches from the log of play when the deploy pays for its search and searches are not free (`casper/src/rust/rholang/replay_runtime.rs:586-603`, `rholang/src/rust/interpreter/interpreter.rs:38-42`). The replay host records the walk notes of each event that it commits, as `ReplayRSpace` records them for a host row (`rspace++/src/rspace/replay_rspace/space_replay.rs:738`, `748`).
5. **Agreement.** The two walks agree on the channels of a transaction, because the transaction locks them and its events are contiguous on them ([lemma L1](#ca36-lemma-l1-contiguity)).
6. **v6.** Under the v6 executor, searches are free (`casper/src/rust/v6/executor.rs:267`, `340`). The charger then charges nothing, and the commit computes no work, as for host operations.

##### C1.6 Failures

1. **Rule.** Space errors map to the error classes of `ca-canary`, so `ca-canary` charges them as it charges those classes.
2. **Mapping.** A host error keeps its class, `Inconsistent` becomes a `BugFoundError`, and each other space error becomes a `ReduceError` with the text `reified:<code>` (`rholang/src/rust/interpreter/spaces/errors.rs:326-338`). A reduce error of the Reified reducer code becomes a `ReduceError` in the same form (`rholang/src/rust/interpreter/reified/errors.rs:92-96`).
3. **Cost.** `charged_for_work_done` accepts only `IfConditionTypeError`, `UnknownUrnError` and their aggregates (`rholang/src/rust/interpreter/interpreter.rs:353-362`). So a deploy that fails with a space error pays its full limit, as a deploy of `ca-canary` with a reduce error does.
4. **Phlo.** `OutOfPhlogistons` from a space charge is a host error, so it keeps its class.
5. **Edits.** No edit of `errors.rs` or `interpreter.rs` of `ca-canary` is necessary.

##### C1.7 Recorded processes

1. **Rule.** `embed` and `ann` are non-deterministic system processes, as the GPT-4 process `gpt4` is (`rholang/src/rust/interpreter/system_processes.rs:1660`). Play records their output, and replay produces it again.
2. **Registration.** `non_deterministic_ops` lists their body refs and the processes of each registered kind whose handler records its reply (`rholang/src/rust/interpreter/system_processes.rs:615-672`, `rholang/src/rust/interpreter/reified/system_processes.rs:242`). The dispatcher reads the set for each process call (`rholang/src/rust/interpreter/dispatch.rs:127`). This is base edit E11.
3. **Replay.** In replay, each process produces `previous_output` on its return channel (`rholang/src/rust/interpreter/reified/system_processes.rs:541-547`, `637`).
4. **Failures.** A failure of the service is an ordinary output in the form of `io::response::err` (`failure_reply`, `rholang/src/rust/interpreter/reified/system_processes.rs:520-522`). So play records it, and replay produces it again.
5. **Builds.** The two processes exist only in a build with the feature `chromadb` ([decision 113](decision-register.md#decision-113)).

##### C1.8 Estimate

1. **Rule.** The v6 executor uses the estimate `DeltaEstimate::of_source(…).bound()` for consensus (`casper/src/rust/v6/executor.rs:831`). So the estimate `delta_sigma` fails closed on the new terms, as it does on `cost_stacks`.
2. **Arms.** `par_bound` and the walker `par` return no bound for `use_blocks` (`rholang/src/rust/interpreter/accounting/delta_sigma.rs:50`, `256`). The same holds for `space_types` in `new_bound`, for `params` in `send_bound` and for `query_spec` in `receive_bound` (`rholang/src/rust/interpreter/accounting/delta_sigma.rs:101-103`, `113` and `124`). `is_private` is false for a channel with a use block (`rholang/src/rust/interpreter/accounting/delta_sigma.rs:143-144`). The wildcard arm of `expr` of `ca-canary` already returns no bound for `EFree` and `EParams` (`rholang/src/rust/interpreter/accounting/delta_sigma.rs:372`). This is base edit E12.
3. **Effect.** `BoundDemand` then reserves the full phlo limit of such a deploy (`casper/src/rust/v6/gate.rs:290-295`). The bound of an ordinary deploy does not change, because each arm tests a field that is empty in its terms.
4. **Tests.** `estimate_treats_reified_constructs_as_unmodeled_demand`, `estimate_treats_space_routes_as_non_fresh_channels` and `estimate_has_no_bound_for_params_and_queries` check the arms (`rholang/tests/reified_marker_recognition.rs:1620`, `1658` and `1712`).

##### C1.9 Runtime wiring

1. **Rule.** Each play, replay and reporting runtime gets a space runtime over its own space. The native gate of the old base does not move.
2. **Construction.** `create_runtime` builds the space runtime with `for_host(rspace.clone(), cost.clone())` (`rholang/src/rust/interpreter/rho_runtime.rs:2002`). Then `create_rho_env` wraps the space in `ChargingRSpace` (`rholang/src/rust/interpreter/rho_runtime.rs:1924`). `for_host` wraps the host in a store handle and an empty book, and it writes nothing (`rholang/src/rust/interpreter/reified/runtime.rs:342-351`).
3. **Reducer.** `create_rho_env` registers the Reified system processes, and `setup_reducer` gives the reducer the space runtime (`rholang/src/rust/interpreter/rho_runtime.rs:1898`, `1725-1726`). `DebruijnInterpreter::new` gives a reducer the detached runtime `unavailable()` (`rholang/src/rust/interpreter/reduce.rs:8357-8358`).
4. **Hosts.** `create_runtime` takes a space that implements `SpaceTxnHost` (`rholang/src/rust/interpreter/rho_runtime.rs:1995`). Play and replay call it, and reporting builds its runtime with the replay function (`rholang/src/rust/interpreter/rho_runtime.rs:2082`, `2125`, `casper/src/rust/reporting_casper.rs:782`). So `RSpace`, `ReplayRSpace` and `ReportingRspace` each implement `SpaceTxnHost` (`rspace++/src/rspace/rspace/space_play.rs:269`, `rspace++/src/rspace/replay_rspace/space_replay.rs:1039`, `1080`). Casper needs no change. This is base edit E10.

#### CA4.4 Items of the old base that do not move (C2)

Each item of Table CA4.3 serves only the old base, and the plan of the base change lists it in C2 [[CAPLAN](decision-register.md#ref-caplan)].
No code of the branch uses these items.
A search of the Rust sources of the branch finds their names in comments only.

*Table CA4.3. The items of the old base that do not move to `ca-canary`.*

| Item | Reason |
|---|---|
| The accounting observer `RhoCommObserver`, the observer calls of the play host, and the hooks that the old base added to `RSpaceAccountingObserver` | The seam of C1.1 replaces them. `RSpaceAccountingObserver` stays as on `ca-canary`, where only a default method that does nothing names it (`rspace++/src/rspace/rspace_interface.rs:47`, `105-109`) |
| `CostAuthority` in the operation structs, and `footprint_authority` | The payer at issue is `seal::current()`, and the payer of a continuation is its own seal |
| `cost_stack` in `wrap_datum` and `unwrap_datum` | A datum of `ca-canary` has no cost stack |
| `Introduction`, the residue seals, the region price and `owner_funded` | `ca-canary` has no residue seal, no region price and no owner funding |
| `register_introduction`, the measurement of introductions and the byte receipts | `ca-canary` measures storage at issue (`rholang/src/rust/interpreter/accounting/costs.rs:383`, `417`) |
| The admission and the owner rows of the play host | The old base had these rows for its owner funding. C1.2 replaces the admission of each COMM |
| The native recording of replies (`native_played_reply` and the related replies) | C1.7 replaces it |
| The methods of `RuntimeBudget` without a counterpart in `CostManager` | `get`, `remaining` and `total_cost` map to `CostManager::get`. The other methods have no subject on `ca-canary` |
| The book of refusals of a root evaluation, and the lists of refused pairs of journal rows ([decision 123](decision-register.md#decision-123), [decision 124](decision-register.md#decision-124)) | They let native replay repeat a refusal. Rigged replay follows the record ([decision 156](decision-register.md#decision-156)) |
| `MatchAdmission`, `RowItemRule` and the item rule of an owner | `ca-canary` has no owner funding. C1.2 uses the hold of `ca-canary` |

#### CA4.5 Protobuf numbers, scores and serde (C3)

[Decision 155](decision-register.md#decision-155) gives the field numbers, the scores and the flags of the new fields on `ca-canary`.
Base edit E13 implements them, and [CA5](#ca5-base-edit-register) lists its hunks.

#### CA4.6 The checks of the cost mapping (C5)

Table CA4.4 gives each check of the plan with the tests that implement it.
Each check is implemented.

*Table CA4.4. The checks C5 and their tests.*

| Check | What the check tests | Tests |
|---|---|---|
| C5.1 | The phlo of each space operation equals the phlo of its host program, in play and in replay, under `LeftInSpace` and in the legacy mode | `space_disciplines_bag_charges_equal_host_in_play_and_replay` (`rholang/tests/reified_bag.rs:2480`). Differentials in play: `space_set_discipline_charges_equal_host` (`rholang/tests/reified_set.rs:2885`), `space_disciplines_pq_charges_equal_host` (`rholang/tests/reified_priority_queue.rs:1869`), and the properties `prop_bag_charges_equal_host` and `prop_set_charges_equal_host` (`rholang/tests/reified_bag.rs:3097`, `rholang/tests/reified_set.rs:4117`) |
| C5.2 | Two racing tasks of one wallet: the hold at the commit and its restage | `racing_jobs_hold_one_wallet_once` (`rholang/tests/reified_refused_hold.rs:459`) |
| C5.3 | The charges of a Reified peek against a host peek, which removes the datum and stores it again | `space_disciplines_bag_charges_equal_host` (`rholang/tests/reified_bag.rs:2434`), `space_store_handle_peek_events_equal_host_and_restores` (`rspace++/tests/reified_space_store_handle.rs:564`), `prop_engine_peek_restore_equals_host_reproduce` (`rholang/tests/reified_engine_props.rs:1411`) |
| C5.4 | The legacy bytes of `par_serde`: one case for each new flag, and one for the top bit of the header of `New` | `a_send_without_params_keeps_the_legacy_bytes`, `send_params_round_trip_and_an_empty_params_flag_is_rejected`, `a_bind_query_round_trips_and_an_empty_query_flag_is_rejected`, `a_new_without_space_types_keeps_the_legacy_bytes`, `space_types_round_trip_and_an_empty_space_type_flag_is_rejected` and `use_blocks_round_trip_and_an_empty_use_block_flag_is_rejected` (`models/src/rust/par_serde.rs:1059`, `1082`, `1110`, `1164`, `1194` and `993`) |
| C5.5 | The schedule charges of a space send and receive against the host send and receive of the same term | `space_send_and_receive_charge_the_host_schedule` (`rholang/tests/reified_queue_replay.rs:981`) |
| C5.6 | The search charge of each space row in play against the walk of legacy replay | `space_disciplines_bag_search_charges_equal_the_replay_walk` (`rholang/tests/reified_bag.rs:2538`) |
| C5.7 | A test v6 meter refuses a hold with and without a program fire, and rule R7 holds in play and in replay | `refused_hold_with_a_program_fire_stores_the_send` and `refused_hold_without_a_program_fire_stores_the_anchor_alone` (`rholang/tests/reified_refused_hold.rs:300`, `393`) |
| C5.8 | Each space error has its class of `ca-canary` and its charged cost | `space_errors_have_their_class_and_cost` (`rholang/tests/reified_queue_replay.rs:1052`), and the unit tests `rholang/src/rust/interpreter/spaces/errors.rs:479`, `576`, `623` and `635` |
| C5.9 | A deploy that runs out of phlo at a charge of a space operation in the legacy mode, with its verdict and its cost in replay | `space_queue_out_of_phlo_at_each_charge_class_replays_equal` (`rholang/tests/reified_queue_replay.rs:890`), which covers the first issue, a later issue, the search and the result, and `space_queue_out_of_phlo_sweep_replays_equal` (`rholang/tests/reified_queue_replay.rs:1118`) |
| C5.10 | The charges of a settle lift and re-offer, a second send of Rule E and a re-issued round against their host forms | `space_stack_settle_charges_equal_host` (`rholang/tests/reified_stack.rs:1486`), `space_disciplines_pq_charges_equal_host` (`rholang/tests/reified_priority_queue.rs:1869`), `space_disciplines_bag_charges_equal_host` and `space_disciplines_bag_reissued_round_charges_equal_host` (`rholang/tests/reified_bag.rs:2434`, `2606`), `prop_queue_persistent_reissue_charged_once` (`rholang/tests/reified_p4_props.rs:4341`) |
| C5.11 | A payload at `MAX_NESTING_DEPTH` in a space, and `NestingLimitExceeded` one level deeper | `space_set_discipline_deep_term_is_a_member` (`rholang/tests/reified_set.rs:2179`) |

The check C5.1 runs play and replay on the bag discipline only.
The other differentials of C5.1 compare play charges.

The host differentials of the space suites run on two support modules of `rholang/tests/support/`.
`charged_host.rs` runs a host program on an in-memory `RSpace` under `ChargingRSpace`, which charges each call to the cost manager of the host.
Each call gives its row of the event log, its charges and its fire.
`row_charges.rs` reads the rows of a space job and the charges of its cost manager.

A job and its host program make the same charges in the same order, with two exceptions.
A transaction walks the join groups of a channel as a set, and a host walks them in the order of its store.
A transaction also keeps the join group of a consume that fired, and the search of that group charges zero phlo.
So `comparable_charges` removes the searches of zero phlo and sorts each run of searches by phlo.
The two modules take the place of `support/legacy.rs` and `support/observed.rs` of the old base, which compared the calls of a recording accounting observer ([CA4.4](#ca44-items-of-the-old-base-that-do-not-move-c2)).

### CA5. Base edit register

This register lists each edit of a file of `ca-canary` on the branch, with its reason under ruling B8 ([CA1.1](#ca11-the-rules-that-bound-the-base-change)).
Each production edit also has its argument that an ordinary deploy keeps its bytes, its cost, its verdict and its event log.
[Decision 157](decision-register.md#decision-157) and [decision 155](decision-register.md#decision-155) state the rules that the edits implement.
[CA5.8](#ca58-edits-with-a-ruling-or-more-evidence) gives the ruling or the evidence for the three edits whose argument under ruling B8 was not complete at first.

#### CA5.1 Method and notation

The register covers the 89 files of `git diff 3cf8b5eb4` on the branch `ca/feature-reified-rspaces`, without the files that the branch adds.
Before the merge of [decision 167](decision-register.md#decision-167), the base of the register was `4ae48140c`. The merge adds no base edit.
They are 65 production files, 12 test files, 2 test support files and 10 documents.
A new file is not a base edit, so the register does not list it.

The hunks come from `git diff -U0 3cf8b5eb4`, with the blank lines at the ends of each hunk removed.
The tables use these marks:

- A range of lines is a range of the file on the branch.
- A range in bold replaces lines of the base. Any other range adds lines only.
- "Deletion after N" marks a hunk that only removes lines of the base, after line N of the branch.
- A file whose edits have several kinds or ids has one row for each kind and id.
- The test names r5 to r9 stand for the tests `reified_ordinary_regression_r5_event_struct_and_proto_bytes`, `…_r6_cost_vectors`, `…_r7_term_prost_and_bincode_bytes`, `…_r8_state_dump` and `…_r9_play_replay_equality` (`rholang/tests/reified_ordinary_regression.rs:1644`, `1882`, `1913`, `1977` and `2066`).

The corpus of r5 to r9 was captured on the branch at phase M6 (`test-vectors/ordinary-execution-v2.json`).
So these tests detect a change of the branch after M6, and they do not compare the branch with `ca-canary` itself.
Two tests compare with values of `ca-canary`: the hash of the empty state, and the legacy bytes of `par_serde` (N1).

#### CA5.2 Edit kinds

Table CA5.1 gives the kinds of edit, with the color of each kind in Figure CA5.1.
A file with edits of two kinds takes the color of the kind that comes first in the table.

*Table CA5.1. The edit kinds, in the order of precedence of Figure CA5.1.*

| Kind | Meaning | Ids | Color |
|---|---|---|---|
| Hook or wiring | A call of Reified code from a function of the base, or the construction of a Reified runtime | E9, E10, E20, E21 | Process |
| Registration | An entry of the base table of recorded processes | E11 | Gate |
| Field or call of the order state | The order state of rigged replay in `ReplayRSpace` | E2, E3, E4 | Pool |
| Visibility | A wider visibility of a base item, with no change of its code | E5, E7, E8 | Control |
| Soundness arm | An arm of the estimate or of a predicate over the shape of a term that tests a new field or variant | E12, E16 | Delta |
| Data model or syntax | A field, an encoding, a score, a sorter case, a name of a variant, or a normalizer case of the new syntax | E13, E17 | Surface |
| Term arm | An arm of a function that walks, rebuilds or combines terms, for the new field or variant | E18, E23, E24 | Capability |
| Struct literal | A literal of a base struct that names the new fields as empty | E19 | Green note |
| Node service | A step of the node start | E22 | Red note |
| Declaration | A module line, a re-export, a manifest entry, a parser pin or a lock entry | E1, E6, E14 | Grey note |
| Test module | A `#[cfg(test)]` module inside a production file | The id of the edit | The color of the id |

#### CA5.3 Register ids

Table CA5.2 gives each id of the register.
The plan of the base change defines E1 to E14 [[CAPLAN](decision-register.md#ref-caplan)].
This register adds E16 to E25 for the edits that the plan did not list. It keeps E15 reserved, and [decision 162](decision-register.md#decision-162) drops E25.

*Table CA5.2. The ids of the base edit register.*

| Id | Kind | Edit | Reason |
|---|---|---|---|
| E1 | Declaration | `mod space_replay;` in `replay_rspace.rs` | The replay host of spaces updates the private replay state of `ReplayRSpace`, so `check_replay_data` and `walk_work` see space rows as host rows ([CA2](#ca2-rigged-replay-order)) |
| E2 | Field | The field `order` of `ReplayRSpace`, an `Arc` of a `std::sync::RwLock` of the order state | The order state lives next to the rigged log, and `Clone` shares it. The plan names a `Mutex`, and the branch uses a `RwLock` so that readers share it |
| E3 | Call | `rig` builds the order state again from the log | A pooled runtime starts each deploy with a clean order state |
| E4 | Call | `check_replay_data` reports each parked, dormant or cut ticket as `UnusedCommEvent` | Without it, replay accepts a successful deploy whose proposer dropped the record of a space job. Casper already accepts `UnusedCommEvent` for a failed deploy (`casper/src/rust/rholang/replay_runtime.rs:972-973`) |
| E5 | Visibility | `pub(crate)` on the field `replay_rspace` of `ReportingRspace` | The reporting host delegates to its replay space, so block reports replay space operations |
| E6 | Declaration | `mod space_play;` in `rspace.rs` | The play host applies rows with the store, the event log and the produce counter of `RSpace`, as a host operation does |
| E7 | Visibility | `pub(crate)` on six items of `charging_rspace.rs` | A row charges through the functions of a host operation, with no copy of the metering code (C1.1) |
| E8 | Visibility | `pub(crate)` on `guard_holds` and on `comm_records` | The search tests a guard without a hold, and the joint hold uses the records of `holds_comm` (C1.2) |
| E9 | Hook | The hooks of `eval_send`, `eval_receive` and `eval_new`, the evaluation of use blocks, and `EFree` and `EParams` | The syntax of spaces. Each hook runs after the schedule charges of its term (C1.1, C1.4) |
| E10 | Wiring | A space runtime for each play, replay and reporting runtime, and the registration of its system processes | C1.9 |
| E11 | Registration | `embed`, `ann` and the recorded processes of each registered kind in `non_deterministic_ops` | Their outputs come from an external service, so replay must use the recorded output (C1.7). The recorded kind processes follow [decision 138](decision-register.md#decision-138) and [decision 145](decision-register.md#decision-145) |
| E12 | Soundness arm | Arms of `delta_sigma` for `use_blocks`, `space_types`, `params` and `query_spec` | Without them, the bound of the v6 executor prices a space operation as a host operation and reserves too little (C1.8) |
| E13 | Data model | The fields, the encodings, the scores and the sorter cases of [decision 155](decision-register.md#decision-155), the manual `PartialEq` and `Hash`, and the arms of `discriminant_name` | The syntax of spaces. An empty field adds no byte, so a term without space syntax keeps its encoding |
| E14 | Declaration | Module lines, re-exports, the parser pin of [decision 154](decision-register.md#decision-154), dev dependencies, benches and lock entries | The new modules and the parser revision |
| E15 | Reserved | None | The id was kept for a base edit that would move the merger fix `798dc5772` of the old base. [Decision 159](decision-register.md#decision-159) declined that edit (ruling B10), so no edit has this id |
| E16 | Soundness arm | A predicate or an analysis over the shape of a term tests a new field or variant beside the fields of the syntax of `ca-canary` | [Decision 112](decision-register.md#decision-112) carries the new syntax in fields, as the base carries its own. A predicate that ignored a use block would treat a term with a process as a term without one |
| E17 | Syntax | The normalizer cases of the new forms of the parser | The syntax of spaces ([decision 154](decision-register.md#decision-154)) |
| E18 | Term arm | Substitution, free variables, matching, printing, rebuilds and concatenation of the new fields and variants | Without them, a term would lose its space syntax when the reducer substitutes, matches or combines it |
| E19 | Struct literal | A literal of a base struct names the new fields as empty | Rust needs each field in a struct literal |
| E20 | Wiring | The root evaluation opens and closes the book of ephemeral spaces, it runs under an empty causal history, and a fired body takes the history of its records ([decision 91](decision-register.md#decision-91)) | The volatile sweep of temp and seq spaces runs at the end of each root evaluation ([decision 159](decision-register.md#decision-159)), and the seq rule needs the causal history |
| E21 | Wiring | `ContractCall` produces a reply with `produce_reply` | A system process can reply on a space name, which the reply then reaches in its space |
| E22 | Node service | `check_space_kinds` and `install_space_services` at the start of the node | A broken registry of space kinds stops the node, and the services of each kind are installed once ([decision 109](decision-register.md#decision-109), [decision 127](decision-register.md#decision-127)) |
| E23 | Term arm | The web API shows `EFree` and `EParams` as tuples of their values | The web API, the application programming interface of the node over HTTP, must show each term that a deploy can hold |
| E24 | Term arm | The pure evaluator passes `EFree` and `EParams` through as values, keeps use blocks and names the new variants | The pure evaluator must accept each term of the data model |
| E25 | Dropped | None | The edit of the Docker shard. [Decision 162](decision-register.md#decision-162) drops it, so `docker/shard.yml` stays as on `ca-canary`, and the Reified scripts pin the Chroma image |

#### CA5.4 Arguments for an ordinary deploy

Table CA5.3 gives the arguments that the rows of the register use.
Each argument shows that an ordinary deploy keeps its bytes, its cost, its verdict and its event log.
A test is listed where one exists.

*Table CA5.3. The arguments for an ordinary deploy.*

| Id | Argument | Tests |
|---|---|---|
| N1 | **Empty field.** An ordinary term holds each new field empty. An empty field adds no `prost` byte and sets no bincode flag. The sorters add no score node for it, because each score of a new field joins its node as an empty list or as `None` (`models/src/rust/rholang/sorter/par_sort_matcher.rs:194`, `models/src/rust/rholang/sorter/send_sort_matcher.rs:28-31` and `55`, `models/src/rust/rholang/sorter/receive_sort_matcher.rs:44-47` and `63`, `models/src/rust/rholang/sorter/reified_sorter.rs:86`, `models/src/rust/rholang/sorter/new_sort_matcher.rs:66`). So the term keeps its bytes, its sort order and each state root | `a_par_without_cost_terms_encodes_as_before`, `a_receive_bind_without_a_signature_encodes_as_before`, `a_send_without_params_keeps_the_legacy_bytes` and `a_new_without_space_types_keeps_the_legacy_bytes` (`models/src/rust/par_serde.rs:913`, `924`, `1059` and `1164`). `empty_state_hash_should_be_the_same_as_hard_coded_cached_value` checks the hash of `ca-canary` (`casper/tests/util/rholang/runtime_spec.rs:18`). r5 and r7 |
| N2 | **Inert arm.** The arm reads a new field or a new variant only. An ordinary term holds the field empty and holds no such variant, so the function returns what the base returns. An empty list spends no step of the match budget, because only `match_function` spends steps (`rholang/src/rust/interpreter/matcher/list_match.rs:77-78`, `186`). The substitution charge reads the encoded length of the term, which N1 keeps (`rholang/src/rust/interpreter/substitute.rs:91-108`) | r6, r8 and r9 |
| N3 | **Default route.** Each channel of an ordinary deploy routes to the default space (C1.4). The checks of a send route read only Reified ids and the books of ephemeral and seq spaces, so they pass for an ordinary deploy (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:637-648`, `rholang/src/rust/interpreter/reified/system_channels.rs:143-158`, `rholang/src/rust/interpreter/reified/runtime.rs:126-139`). The hook then calls the host function of the base with the same arguments | `reducer_space_routing_ordinary_unchanged` (`rholang/tests/reified_routing.rs:700`), `reducer_space_routing_baseline_job_makes_no_event_and_charges_no_phlo` (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:4216`), r6 and r9 |
| N4 | **Visibility only.** The edit widens the visibility of an item, and the item keeps its code | No test is needed, because no code that runs changes |
| N5 | **Declaration only.** The edit declares a module, re-exports names, or adds a manifest entry that only Reified code or tests use. No base code reads it | No test is needed |
| N6 | **Empty literal.** The literal names each new field with its empty value. It builds the term of the base, so N1 applies | r7 |
| N7 | **Empty order state.** The log of an ordinary deploy holds no space job, so its order state holds no ticket. Then `rig` builds an empty state, and `check_replay_data` gives the result of the base: its condition, its first eight leftovers and their count are the values of the base | `replay_order_pooled_replay_starts_clean_after_rig` (`rspace++/tests/reified_space_replay_order.rs:517`), r9 |
| N8 | **Empty book.** The root evaluation of an ordinary deploy opens and closes an empty book of ephemeral spaces under an empty causal history. The calls reset memory only, the sweep returns at once, and no history wraps a body (`rholang/src/rust/interpreter/reified/runtime.rs:91-99`, `155-158`, `187-201` and `207-212`). They make no event, no charge and no random draw | r6, r8 and r9 |
| N9 | **Disjoint registration.** The new processes have body refs from 200 (`rholang/src/rust/interpreter/reified/system_channels.rs:32`, `35`). The body refs of `ca-canary` are at most 108 in production code and 109 in a test helper (`rholang/src/rust/interpreter/system_processes.rs:490`, `2527`, `2627`, `casper/tests/helper/rho_spec.rs:334`). So each process of the base keeps its entry, its dispatch and its record rule. G2 gives the one change of behavior | `empty_state_hash_should_be_the_same_as_hard_coded_cached_value` (`casper/tests/util/rholang/runtime_spec.rs:18`) shows that the installs of the new processes do not reach the state root |
| N10 | **Node start.** The edit runs once when the node starts. It reads the static registry of space kinds, or it installs the services that only space operations call. It writes no state, and a deploy without space syntax calls no such service | No test is needed |
| N11 | **Same parse.** The parser commit `9b98463` gives each program of `00708d18` the abstract syntax tree (AST) of `00708d18`. The designed limit of G3 affects only text that `00708d18` rejects ([decision 154](decision-register.md#decision-154)) | The measurement of decision 154: equal ASTs for 211 normalization programs. The four texts of G3 |
| N12 | **Memory hash only.** The `Hash` of a term with fixed keys feeds only the shard of the hot store and the stripe of a channel lock (`rspace++/src/rspace/hot_store.rs:59-64`, `rspace++/src/rspace/striped_locks.rs:24-29`). Neither choice reaches a byte, a cost, a verdict or an event. The trie groups its actions in a `BTreeMap` and refuses duplicates, so the root does not depend on their order (`rspace++/src/rspace/history/radix_tree.rs:1422-1439`, `rspace++/src/rspace/history/instances/radix_history.rs:76-81`) | r8 and r9 |
| N13 | **Test module only.** The hunk is inside a `#[cfg(test)]` module, which no build of the node compiles | No test is needed |

![A map of the edited base files in packages, colored by edit kind. The top row has the packages rspace++, workspace, models, node, rho-pure-eval, and base tests and documents. A blue column of new Reified modules stands at the right. In rspace++, replay_rspace.rs has E1 to E4 in the color of the order state, reporting_rspace.rs has E5 in the color of visibility, and rspace.rs with E6 and mod.rs with E14 have the grey of a declaration. In models, the protobuf file, build.rs, lib.rs and par_serde.rs have E13, and score_tree.rs and the five sort matchers have E13, both in the color of the data model. utils.rs and implicits.rs have E16, E18 and E19 in the color of a soundness arm, par_to_sexpr.rs has E19 in a test module only, in the green of a struct literal, and rust/mod.rs and sorter/mod.rs have E14 in grey. In node, web_api.rs has E16 and E23 in the color of a soundness arm, and setup.rs has E22 in the red of a node service. In workspace, Cargo.toml, Cargo.lock and fuzz/Cargo.lock have E14 and the mark G3 in grey. In rho-pure-eval, eval.rs has E16 and E24 in the color of a soundness arm. The package of base tests and documents holds a box for 12 test files and 2 test support modules and a box for 10 documents, both amber. The blue column names space_replay.rs, which needs E1 to E4, space_play.rs, which needs E6, charges.rs, which needs E7 and E8, reducer_hooks.rs, which needs E9, E20 and E21, runtime.rs, which needs E10, and reified/system_processes.rs, which needs E11 and has the mark G2. The bottom row shows the rholang crate in four packages. Storage and accounting holds charging_rspace.rs with E7 and seal.rs with E8 in the color of visibility, delta_sigma.rs with E12 and the four shape files kind.rs, process.rs, region.rs and garbage.rs with E16 in the color of a soundness arm, and storage_printer.rs with E19 in green. Reducer and runtime holds reduce.rs with E9, E10, E14, E16, E18 and E20, util/mod.rs with E9, rho_runtime.rs with E10 and the mark G2, dispatch.rs with E20 and contract_call.rs with E21, all in the color of a hook or wiring. It also holds system_processes.rs with E11 in the color of a registration, pretty_printer.rs with E16 and E18 in the color of a soundness arm, typechecker/mod.rs with E13 in the color of the data model, substitute.rs with E18 in the color of a term arm, registry_bootstrap.rs with E19 in green, and interpreter/mod.rs and rholang/Cargo.toml with E14 in grey. Matcher holds match.rs with E8 and E16 in the color of visibility, a box of spatial_matcher.rs, has_locally_free.rs and match_pars.rs with E18 and a box of sub_pars.rs with E18, both in the color of a term arm, and exports.rs with E14 in grey. Compiler holds recognize.rs with E16 in the color of a soundness arm, then normalize.rs with pattern_guard.rs, the normalizers p_input, p_new, p_send and p_send_sync, and receive_binds_sort_matcher.rs, all with E17 in the color of the data model. It also holds the p_contr and p_let normalizers with E19 and the p_if, p_match and p_var_ref normalizers with E19 in test modules only, both in green, and normalizer/processes/mod.rs with E14 in grey. A legend lists the ten edit kinds in their order of precedence with their colors and ids, the amber tests and documents, the blue new modules, and the marks G2 and G3, which name the edits with a ruling of the user or more evidence.](diagrams/64-base-edit-map.svg)

*Figure CA5.1. Source: [diagrams/64-base-edit-map.puml](diagrams/64-base-edit-map.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### CA5.5 Production files

Tables CA5.4 to CA5.12 list the 65 production files by crate.
The column "Argument" names the argument of Table CA5.3 and any test of the row.

*Table CA5.4. The production files of `rspace++`.*

| File | Hunks of the branch | Kind | Id | Reason | Argument |
|---|---|---|---|---|---|
| `rspace++/src/rspace/replay_rspace.rs` | 47 | Declaration | E1 | The replay host of spaces updates the private replay state of `ReplayRSpace` | N5 |
| `rspace++/src/rspace/replay_rspace.rs` | 82, 591, 625 | Field | E2 | The field `order` and its value in the two constructors | N7 |
| `rspace++/src/rspace/replay_rspace.rs` | 437-439 | Call | E3 | `rig` builds the order state again from the log | N7. `replay_order_pooled_replay_starts_clean_after_rig` |
| `rspace++/src/rspace/replay_rspace.rs` | **488-489**, deletion after 494, 496-497, **500** | Call | E4 | `check_replay_data` adds the leftover tickets to the condition, to the list of leftovers and to their count. The limit of eight leftovers moves after the tickets | N7. r9 |
| `rspace++/src/rspace/reporting_rspace.rs` | **145** | Visibility | E5 | `pub(crate)` on the field `replay_rspace` | N4 |
| `rspace++/src/rspace/rspace.rs` | 43 | Declaration | E6 | `mod space_play;`, the play host of spaces | N5 |
| `rspace++/src/rspace/mod.rs` | 30 | Declaration | E14 | `pub mod space_store_handle;`, the substrate of spaces | N5 |

*Table CA5.5. The production files of `models`.*

| File | Hunks of the branch | Kind | Id | Reason | Argument |
|---|---|---|---|---|---|
| `models/src/main/protobuf/RhoTypes.proto` | 50-55, 184-189, 198-203, 256-260, 370-371, 375-378 | Data model | E13 | The fields `Par.use_blocks`, `Send.params`, `ReceiveBind.query_spec`, `New.space_types`, `Expr.e_free_body` and `Expr.e_params_body`, and their messages | N1. r5 and r7 |
| `models/build.rs` | 107-108 | Data model | E13 | Drops the derived serde of `Send` and `New`, so the code of `par_serde.rs` encodes them | N1. `a_send_without_params_keeps_the_legacy_bytes`, `a_new_without_space_types_keeps_the_legacy_bytes` |
| `models/src/rust/par_serde.rs` | 1, **11-12**, 17-18, 21, 25, 54-55, 74, 96, 101, **110-114**, 130-132, **167**, 171, 178-184, **195**, 209-210, 222, **233-236**, 247-249, **267**, 283-291, 298, 313-414, **417-518** | Data model | E13 | The flags `USE_BLOCKS`, `PARAMS_PRESENT`, `QUERY_PRESENT` and `SPACE_TYPES_PRESENT`, and the serde of `Send` and `New`. The decoder rejects a set flag with an empty field | N1. The four legacy-bytes tests of N1 |
| `models/src/rust/par_serde.rs` | 928, 968, **984**, 988-1227 | Test module | E13 | Literals with `query_spec: None`, the unknown flag 8 in place of 4, which is now `USE_BLOCKS`, and the tests of each flag | N13 |
| `models/src/lib.rs` | 236, 254-265, 413, 423-436, 447, 458-471, 529, 539, 543-549, 659-660, 714-715, 1136-1145 | Data model | E13 | The manual `PartialEq` and `Hash` of `Par`, `Send`, `ReceiveBind`, `New` and `ExprInstance` cover the new fields and variants, and `SpaceAnnotation` and `EFree` get their own | N2 for `PartialEq`, because two empty fields are equal. N12 for `Hash` |
| `models/src/rust/mod.rs` | 24, 28 | Declaration | E14 | The new modules `reified` and `space_factory_urn` | N5 |
| `models/src/rust/par_to_sexpr.rs` | 441, 458, 485 | Test module | E19 | Test literals name the new fields as empty | N13 |
| `models/src/rust/rholang/implicits.rs` | 26 | Struct literal | E19 | `vector_par` names `use_blocks` as empty | N6 |
| `models/src/rust/rholang/implicits.rs` | 56, 75, 94 | Soundness arm | E16 | `single_expr`, `single_bundle` and `single_unforgeable` find no single term in a term with a use block | N2 |
| `models/src/rust/rholang/implicits.rs` | 117 | Term arm | E18 | `concatenate_pars` keeps the use blocks of both terms | N2 |
| `models/src/rust/rholang/sorter/expr_sort_matcher.rs` | 15, 943-945 | Data model | E13 | The sorter cases of `EFree` and `EParams` | N2 |
| `models/src/rust/rholang/sorter/mod.rs` | 11 | Declaration | E14 | The new module `reified_sorter` | N5 |
| `models/src/rust/rholang/sorter/new_sort_matcher.rs` | 4, 47, 56, 66 | Data model | E13 | The sorter case of `New.space_types` | N1 |
| `models/src/rust/rholang/sorter/par_sort_matcher.rs` | **10**, 20, 141-143, 157, 171, 194 | Data model | E13 | The sorter case of `Par.use_blocks` | N1 |
| `models/src/rust/rholang/sorter/receive_sort_matcher.rs` | 5, 44-47, 55, 63 | Data model | E13 | The sorter case of `ReceiveBind.query_spec` | N1 |
| `models/src/rust/rholang/sorter/score_tree.rs` | 254-255, 301-304 | Data model | E13 | The scores `EFREE`, `EPARAMS`, `USE_BLOCK`, `SEND_PARAMS`, `QUERY_SPEC` and `SPACE_ANNOTATION`, with the values of decision 155 | N1, because no score node of an ordinary term uses them |
| `models/src/rust/rholang/sorter/send_sort_matcher.rs` | 4, 28-31, 39, 55 | Data model | E13 | The sorter case of `Send.params` | N1 |
| `models/src/rust/utils.rs` | 62, 78 | Term arm | E18 | `clone_with_exprs` keeps the use blocks of the term | N2 |
| `models/src/rust/utils.rs` | 170, 182, 193, 209 | Soundness arm | E16 | `is_empty`, `is_nil`, `single_connective` and `single_bundle` treat a use block as a process | N2 |
| `models/src/rust/utils.rs` | 233 | Term arm | E18 | `append` keeps the use blocks of both terms | N2 |
| `models/src/rust/utils.rs` | 350, 369, 427 | Struct literal | E19 | `new_send`, `new_send_par` and `new_new_par` name the new fields as empty | N6 |

*Table CA5.6. The production files of `node`.*

| File | Hunks of the branch | Kind | Id | Reason | Argument |
|---|---|---|---|---|---|
| `node/src/rust/api/web_api.rs` | 2377 | Soundness arm | E16 | `expr_from_par_proto` finds no single expression in a term with a use block | N2 |
| `node/src/rust/api/web_api.rs` | 2460-2474 | Term arm | E23 | `expr_from_expr_proto` shows `EFree` and `EParams` as tuples of their values | N2. The web API reads data and writes no state |
| `node/src/rust/runtime/setup.rs` | 350-352 | Node service | E22 | `check_space_kinds` stops the start of the node when the registry of space kinds is broken | N10 |
| `node/src/rust/runtime/setup.rs` | 985 | Node service | E22 | `install_space_services` installs the services of each registered kind once. A validator installs the services of its build, and an observer installs the unavailable services | N10 |

*Table CA5.7. The production file of `rho-pure-eval`.*

| File | Hunks of the branch | Kind | Id | Reason | Argument |
|---|---|---|---|---|---|
| `rho-pure-eval/src/eval.rs` | 31, 57, 99-100, 461-462 | Term arm | E24 | `eval` and `concatenate` keep the use blocks, `EFree` and `EParams` pass through as values, and `type_name` names them | N2 |
| `rho-pure-eval/src/eval.rs` | 291, 354-359 | Soundness arm | E16 | `single_expr_instance` and `par_contains_nan_double` see the use blocks and the arguments of the new terms | N2 |

*Table CA5.8. The files of the workspace.*

| File | Hunks of the branch | Kind | Id | Reason | Argument |
|---|---|---|---|---|---|
| `Cargo.toml` | **86** | Declaration | E14 | The parser pin moves from `00708d18` to `9b98463`, which carries the Reified syntax onto `00708d18` (decision 154) | N11. G3 |
| `Cargo.lock` | 5363, 5376 | Declaration | E14 | The dev dependencies `criterion` and `loom` of `rholang` | N5, because no build of the node links a dev dependency |
| `Cargo.lock` | **5417**, **5432**, **5441** | Declaration | E14 | The lock of the parser pin | N11. G3 |
| `fuzz/Cargo.lock` | **3278**, **3293**, **3302** | Declaration | E14 | The lock of the parser pin in the fuzz workspace | N11. G3 |

*Table CA5.9. The production files of `rholang`: storage and accounting.*

| File | Hunks of the branch | Kind | Id | Reason | Argument |
|---|---|---|---|---|---|
| `rholang/src/rust/interpreter/storage/charging_rspace.rs` | **49**, **394**, **583**, **588**, **598**, **605** | Visibility | E7 | `pub(crate)` on `consume_id_bytes`, `handle_result`, `Trigger`, `with_rule`, `refund` and `left_in_space_match` | N4 |
| `rholang/src/rust/interpreter/accounting/rev_stack/seal.rs` | **270** | Visibility | E8 | `pub(crate)` on `comm_records` | N4 |
| `rholang/src/rust/interpreter/accounting/delta_sigma.rs` | **50**, 101-103, **113**, **124**, **143-144**, **256** | Soundness arm | E12 | The estimate gives no bound for the new fields (C1.8) | N2, because each arm tests a new field. `estimate_has_no_bound_for_params_and_queries` and the two other estimate tests of C1.8 |
| `rholang/src/rust/interpreter/accounting/rev_stack/kind.rs` | 45 | Soundness arm | E16 | `is_stack_body` is false for a body with a use block | N2 |
| `rholang/src/rust/interpreter/accounting/rev_stack/process.rs` | 99-101 | Soundness arm | E16 | `has_bare_stack` also walks the space and the body of each use block | N2 |
| `rholang/src/rust/interpreter/accounting/rev_stack/region.rs` | 299-305, 358-361 | Soundness arm | E16 | `visit_par` and `visit_expr` visit the use blocks and the arguments of `EFree` and `EParams` | N2 |
| `rholang/src/rust/interpreter/garbage.rs` | **49-50**, 153-162 | Soundness arm | E16 | `par_lf_is_unreliably_empty` and `check_par` see the use blocks of a term | N2 |
| `rholang/src/rust/interpreter/storage/storage_printer.rs` | 81, 113 | Struct literal | E19 | The printer of a stored state names the new fields as empty | N6. The printer writes no state |

*Table CA5.10. The production files of `rholang`: reducer and runtime.*

| File | Hunks of the branch | Kind | Id | Reason | Argument |
|---|---|---|---|---|---|
| `rholang/src/rust/interpreter/reduce.rs` | 536-539, 1266, 1373-1377, **1379**, 1387, **1422**, 1432-1436, **1439-1447**, **1450-1452**, **1470**, 1479, **1775**, 1783, 3451-3496 | Hook | E9 | The hooks of `eval_send`, `eval_receive` and `eval_new`, the use blocks in `eval_inner`, the check of the query of a bind in `unbundle_receive`, and `EFree` and `EParams` with `collection_eval_cost` | N3 for the hooks. N2 for the arms, the params and the queries. `reducer_space_routing_ordinary_unchanged`, r6 and r9 |
| `rholang/src/rust/interpreter/reduce.rs` | 394-395, 8357-8358 | Wiring | E10 | The fields `space_ctx` and `reified` of the reducer, and their values in `DebruijnInterpreter::new` | N8 |
| `rholang/src/rust/interpreter/reduce.rs` | 252, 653, **661-664**, **679-680** | Wiring | E20 | The root evaluation opens and closes the book of ephemeral spaces under an empty causal history, and a deferred dispatch inherits that history | N8 |
| `rholang/src/rust/interpreter/reduce.rs` | 8087, 8113, 8136, 8186, 8560-8565, 8756, 8777, **8825-8826** | Soundness arm | E16 | `eval_single_expr`, `eval_single_unforgeable`, `eval_to_i64`, `eval_to_bool`, `extract_bool`, `describe_par_type` and `solely_term` treat a use block as a process. `par_contains_nan_double` reads the arguments of `EFree` and `EParams` | N2 |
| `rholang/src/rust/interpreter/reduce.rs` | 8280-8288, 8409-8410 | Term arm | E18 | The free variables of a use block in `update_locally_free_par`, and the type names of `EFree` and `EParams` | N2 |
| `rholang/src/rust/interpreter/reduce.rs` | 8889-8890 | Declaration | E14 | The module `reified_hooks` from its file | N5 |
| `rholang/src/rust/interpreter/reduce.rs` | 9030-9088 | Test module | E16 | `each_reducer_predicate_treats_a_use_block_as_a_process` | N13 |
| `rholang/src/rust/interpreter/util/mod.rs` | **2**, 25 | Hook | E9 | The variant `GeneratedMessage::UseBlock` and its import | N2, because an ordinary term generates no such message |
| `rholang/src/rust/interpreter/rho_runtime.rs` | 27, 45, 1668, 1725-1726, 1875, 1947, 1995, 2002, 2014, 2076, 2119, 2145, 2151 | Wiring | E10 | Each play, replay and reporting runtime gets a space runtime over its own space (C1.9) | N8, because the space runtime starts empty and writes nothing |
| `rholang/src/rust/interpreter/rho_runtime.rs` | 1898 | Wiring | E10 | `create_rho_env` registers the Reified system processes | N9. G2 |
| `rholang/src/rust/interpreter/dispatch.rs` | 72-75, deletion after 77, 93-103 | Wiring | E20 | A fired body runs under the causal history of its continuation and its data. The call `reducer()` moves before `build_env`, which makes no charge and no draw | N8, because `fired_body_history` gives `None` without an item history |
| `rholang/src/rust/interpreter/contract_call.rs` | **64**, deletion after 70 | Wiring | E21 | The reply of a system process goes through `produce_reply` (`rholang/src/rust/interpreter/reified/execution.rs:34-60`) | N3, because a reply on a channel of the default space calls `produce` with `persist` false, as the base does (`rholang/src/rust/interpreter/reified/execution.rs:41-42`) |
| `rholang/src/rust/interpreter/system_processes.rs` | **616**, **663-671** | Registration | E11 | `embed`, `ann` and the recorded processes of each registered kind join `non_deterministic_ops` (C1.7) | N9 |
| `rholang/src/rust/interpreter/pretty_printer.rs` | 372-392, 1000-1021, 1180-1191 | Term arm | E18 | The printer writes `EFree`, `EParams` and use blocks | N2 |
| `rholang/src/rust/interpreter/pretty_printer.rs` | 1312 | Soundness arm | E16 | `is_empty_par` is false for a term with a use block | N2 |
| `rholang/src/rust/interpreter/pretty_printer.rs` | 2018, 2109, 2144 | Test module | E19 | Test literals name the new fields as empty | N13 |
| `rholang/src/rust/interpreter/typechecker/mod.rs` | 333-334 | Data model | E13 | `discriminant_name` names `EFree` and `EParams` | N2 |
| `rholang/src/rust/interpreter/substitute.rs` | **1**, **9-12**, 297-348, 566-570, 588, 607, 618-620, 648, 662-664, 712-723, 736, 1219-1246, 1648-1675 | Term arm | E18 | Substitution into use blocks, params, queries, space annotations, `EFree` and `EParams` | N2 |
| `rholang/src/rust/interpreter/substitute.rs` | 2061, 2086 | Test module | E19 | Test literals name the new fields as empty | N13 |
| `rholang/src/rust/interpreter/registry/registry_bootstrap.rs` | 43, 52, 72, 77 | Struct literal | E19 | The bootstrap term of the registry names the new fields as empty | N6. `empty_state_hash_should_be_the_same_as_hard_coded_cached_value` |
| `rholang/src/rust/interpreter/mod.rs` | 29, 33, 37 | Declaration | E14 | The new modules `reified`, `spaces` and `tensor` | N5 |
| `rholang/Cargo.toml` | 98-99, **110-118** | Declaration | E14 | The dev dependencies `criterion` and `loom`, and the benches `reified_spaces` and `reified_persistence`. Line 101 replaces a line that held only white space | N5 |

*Table CA5.11. The production files of `rholang`: matcher.*

| File | Hunks of the branch | Kind | Id | Reason | Argument |
|---|---|---|---|---|---|
| `rholang/src/rust/interpreter/matcher/match.rs` | **103** | Visibility | E8 | `pub(crate)` on `guard_holds` | N4 |
| `rholang/src/rust/interpreter/matcher/match.rs` | 144 | Soundness arm | E16 | `extract_bool` finds no Boolean in a term with a use block | N2 |
| `rholang/src/rust/interpreter/matcher/has_locally_free.rs` | 79-84, 137-147, 298-316 | Term arm | E18 | The connective test and the free variables of `EFree`, `EParams` and `UseBlock` | N2 |
| `rholang/src/rust/interpreter/matcher/has_locally_free.rs` | 654, 703, 717 | Test module | E19 | Test literals name the new fields as empty | N13 |
| `rholang/src/rust/interpreter/matcher/match_pars.rs` | 18, 38, 70, 83 | Term arm | E18 | The equality tests of the matcher compare the new fields | N2, because two empty fields are equal |
| `rholang/src/rust/interpreter/matcher/spatial_matcher.rs` | 31, 517-528, 551-555, **574-577**, **595**, 786-788, **822-824** | Term arm | E18 | The spatial matcher matches use blocks, space annotations, queries, `EFree` and `EParams` | N2 |
| `rholang/src/rust/interpreter/matcher/sub_pars.rs` | 251 | Term arm | E18 | The complement of a sub-par keeps the use blocks | N2 |
| `rholang/src/rust/interpreter/matcher/exports.rs` | **7-12**, **19-23** | Declaration | E14 | The export lists add `EFreeBody`, `EParamsBody`, `EFree`, `QuerySpec`, `SendParams` and `UseBlock` | N5 |

*Table CA5.12. The production files of `rholang`: compiler.*

| File | Hunks of the branch | Kind | Id | Reason | Argument |
|---|---|---|---|---|---|
| `rholang/src/rust/interpreter/compiler/normalize.rs` | 454, **457-465**, 472, **476-485**, 494-502 | Syntax | E17 | The send normalizers get the params, and the forms `UseBlock` and `FreeTheory` get their normalizers | N11 and N2, because an ordinary program has no such node |
| `rholang/src/rust/interpreter/compiler/normalizer/cost_accounting/pattern_guard.rs` | 28-53, 61-66 | Syntax | E17 | A pattern with Reified syntax fails | N2 |
| `rholang/src/rust/interpreter/compiler/normalizer/cost_accounting/recognize.rs` | 87 | Soundness arm | E16 | `solely_signed` finds no signed term in a term with a use block | N2 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/mod.rs` | 10, 26, 29 | Declaration | E14 | The new modules `p_free_theory_normalizer`, `p_use_block_normalizer` and `reified_syntax` | N5 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_input_normalizer.rs` | 23-25, **118-119**, **154-158**, **182-186**, 193, **203-207**, **221-222**, 225, **290**, 357, **363-367**, **379**, 394-401, 407-412, **430**, **507-508**, **519**, **527**, **530-535**, **537-538** | Syntax | E17 | The query of each bind, and the params of a send-receive source. The check for a repeated channel compares pairs of a channel and its query | N2, because each bind of an ordinary program has no query, so the pairs repeat exactly when the channels repeat |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_input_normalizer.rs` | 698, 726, 803, 831, 872, 891, 944, 958, 1028, 1046 | Test module | E19 | Test literals name `query_spec` as empty | N13 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_new_normalizer.rs` | 5, 16-18, **66**, **73-75**, 108-114, **121**, 135-140, **144**, **197**, **204-206**, 222-239, **277**, 338, 398, 430, 445-453, **457** | Syntax | E17 | The space annotations of the binders of a `new` | N2 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_new_normalizer.rs` | 495, 503, 511, 585, 612, 620, 628, 636, 644, 745, 789, 890, 898, 944 | Test module | E19 | Test literals name `space` and `space_types` as empty | N13 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_send_normalizer.rs` | **5**, 12, 20, 59-67, 85 | Syntax | E17 | The params of a send | N2 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_send_sync_normalizer.rs` | **4**, 9, 15, **49**, 66, 95 | Syntax | E17 | The params of a synchronous send. Without params, `alloc_desugared_send` builds the send of the base | N2 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_send_sync_normalizer.rs` | **149-158** | Test module | E17 | The test calls the normalizer with no params | N13 |
| `rholang/src/rust/interpreter/compiler/receive_binds_sort_matcher.rs` | **3**, 17, **23**, 30 | Syntax | E17 | `pre_sort_binds` carries the query of each bind into the sorted bind | N1 |
| `rholang/src/rust/interpreter/compiler/receive_binds_sort_matcher.rs` | 65, 73, 81, 89, 97, 109, 120, 131, 142 | Test module | E19 | Test literals name the query as empty | N13 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_contr_normalizer.rs` | 91 | Struct literal | E19 | The receive bind of a contract names `query_spec` as empty | N6 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_contr_normalizer.rs` | 193, 285 | Test module | E19 | Test literals name `query_spec` as empty | N13 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_let_normalizer.rs` | 122, 154, 209 | Struct literal | E19 | The terms of the desugared `let` name the new fields as empty | N6 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_if_normalizer.rs` | 135 | Test module | E19 | A test literal names a new field as empty | N13 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_match_normalizer.rs` | 352, 391, 477, 515 | Test module | E19 | Test literals name the new fields as empty | N13 |
| `rholang/src/rust/interpreter/compiler/normalizer/processes/p_var_ref_normalizer.rs` | 203, 233 | Test module | E19 | Test literals name the new fields as empty | N13 |

#### CA5.6 Test files

Table CA5.13 lists the 12 test files and Table CA5.14 the 2 test support modules.
No build of the node compiles a test file, so these edits cannot change an ordinary deploy.
The test support modules are compiled in each build, but only tests call them.

*Table CA5.13. The test files.*

| File | Hunks of the branch | Reason |
|---|---|---|
| `casper/tests/mod.rs` | 15 | Declares the new test module `reified`, the Casper tests of Reified RSpaces |
| `models/tests/par_sort_matcher_test.rs` | **12-13**, 16, 18-20, 499, 507, 515, 523, 537, 545, 553, 561, 586, 603, 620, 637, 654, 671, 694, 711, 728, 745, 762, 779, 947, 955, 963, 971, 979, 993, 1001, 1009, 1017, 1025, 1048, 1060, 1553-1742 | Literals name the new fields as empty, and new tests sort the new fields |
| `models/tests/sorted_par_map_test.rs` | 434, 442 | Literals name `params` as empty |
| `rho-pure-eval/src/tests.rs` | 310 | A literal names `params` as empty |
| `rholang/src/rust/interpreter/garbage/tests.rs` | 43, 114, 281, 320, 346, 354 | Literals name `query_spec` as empty |
| `rholang/tests/fs_native_urn_filter_spec.rs` | 31 | A literal names `space_types` as empty |
| `rholang/tests/locally_free_oracle_spec.rs` | 260-269 | The oracle gets the arms of `EFree` and `EParams` |
| `rholang/tests/matcher/match_test.rs` | 836, 847, 886, 897, 2051, 2084 | Literals name `query_spec` as empty |
| `rholang/tests/reduce_deep_spec.rs` | 388 | A literal names `params` as empty |
| `rholang/tests/reduce_spec.rs` | 99 hunks of one line each, from line 432 to line 5856 | Literals name `params`, `query_spec` and `space_types` as empty |
| `rholang/tests/sub_pars_spec.rs` | 178 | A literal names `params` as empty |
| `rholang/tests/substitute_test.rs` | 38 hunks of one line each, from line 176 to line 791 | Literals name `params` and `space_types` as empty |

*Table CA5.14. The test support modules.*

| File | Hunks of the branch | Reason |
|---|---|---|
| `models/src/rust/test_utils/test_utils.rs` | 63, 104, 124, 143, 184, 224, 242 | The term generators of the property tests name the new fields as empty |
| `rholang/src/rust/interpreter/test_utils/par_builder_util.rs` | **305-309**, 315, 461 | The builder of test terms names the space of each binder as empty |

#### CA5.7 Documents

Table CA5.15 lists the 10 documents of the repository outside the campaign directory that the branch edits.

*Table CA5.15. The documents.*

| File | Hunks of the branch | Reason |
|---|---|---|
| `docs/Glossary.md` | 1091-1128 | Adds the four Reified RSpaces terms that other documents of the repository use, with links to the campaign glossary |
| `docs/node/README.md` | **525** | The line "See also" links the performance document of Reified RSpaces |
| `docs/rholang/02-syntax-reference.md` | 253-268 | A section on the five syntax forms of Reified spaces, with links to chapter 21 and the syntax contract |
| `docs/rholang/06-collections.md` | 194-201 | A section that tells the collections of values from the collections of channels in a space |
| `docs/rholang/07-pathmaps-and-zippers.md` | 189-196 | A section that tells a PathMap value from a PathMap space |
| `docs/rholang/08-channels-and-concurrency.md` | 326-333 | A section on the channels of Reified spaces |
| `docs/rholang/10-system-channels.md` | 426-599, 632-638 | The system channels of Reified RSpaces: factories, space processes, vectors, the VectorDB services and the namespace tag |
| `docs/rholang/README.md` | 28, **31-35**, 66 | Chapter 21 joins the list of chapters, the later items take the next numbers, and a line links the examples |
| `docs/rholang/chromadb.md` | 169-308 | The Chroma mirror as the search backend of VectorDB spaces |
| `examples/README.md` | 13-17 | The examples of Reified RSpaces and their manifest |

#### CA5.8 Edits with a ruling or more evidence

The examination found three edits whose argument under ruling B8 was not complete at first.
Each item gives the edit, its effect on an ordinary deploy, and the ruling of the user or the evidence that completes the argument.

1. **G1: the Chroma environment of the Docker shard.**
   The edit E25 set `CHROMA_ENDPOINT` for each node of `docker/shard.yml`, and it gave each node its own `CHROMA_DATABASE`.
   The Chroma client of `ca-canary` reads its target from the same environment (`ChromaHttpClient::from_env`, `rholang/src/rust/interpreter/chromadb_service.rs:185`).
   So in that shard, the Chroma processes of `ca-canary` used the endpoint and the database of the edit, also in an ordinary deploy.
   The user dropped the edit ([decision 162](decision-register.md#decision-162)). `docker/shard.yml` stays as on `ca-canary`, and the Reified scripts pin the Chroma image.
2. **G2: the registration of the Reified URNs.**
   The edit E10 registers the Reified system processes for every runtime (`rholang/src/rust/interpreter/rho_runtime.rs:1898`, `rholang/src/rust/interpreter/reified/system_processes.rs:222`).
   On `ca-canary`, a deploy that names a Reified [URN](glossary.md#urn) fails with `UnknownUrnError`, and it pays for the work done (`rholang/src/rust/interpreter/reduce.rs:1748`, `rholang/src/rust/interpreter/interpreter.rs:353-362`).
   On the branch, the same deploy runs, as it ran before the base change, and the empty-state hash stays (N9).
   The user ruled that such a deploy runs as before ([decision 161](decision-register.md#decision-161)). So an ordinary deploy names no Reified URN ([CA4.1](#ca41-terms-and-symbols)).
3. **G3: the parser pin.**
   The edit E14 moves the parser of every deploy from `00708d18` to `9b98463`.
   [Decision 154](decision-register.md#decision-154) measured equal ASTs for 211 normalization programs, and the user did not object to the designed limit of the theory marker.
   Four texts at a case boundary show that the limit affects only text that `00708d18` rejects (pgmcp note 32653):
   - `match e { 1 => free W(a) => Nil }` gets the same tree from both parsers. The variable `free` ends a case, and the application `W(a)` starts the next case.
   - In `match e { 1 => free W (a) => Nil }`, the text `W (a)` is no application of `00708d18`, so `00708d18` rejects the program. The branch reads `free W (a)` as a theory reference, and it also rejects the program.
   - The limit text `match e { 1 => free Nat() | Nil }` is a parse error on both parsers.
   - `match e { 1 => free Nat() | Nil => Nil }` gets the same tree from both parsers.

Three further results of the examination need no ruling:

- E2 holds the order state behind a `RwLock`, where the plan names a `Mutex`. Readers then share the lock, which the concurrency rule of the user prefers.
- E11 also adds the recorded processes of each registered kind ([decision 138](decision-register.md#decision-138), [decision 145](decision-register.md#decision-145)). Their body refs are at least 200, so N9 applies.
- The play commit walks the prefix of the events of a transaction once for each operation (`rspace++/src/rspace/rspace/space_play.rs:91-111`). This affects the time of a commit only, and not its charges.

### CA6. Findings and limits

This part lists the behaviors of `ca-canary` that the design adapts to, and the limits of the design on `ca-canary`.
Ruling B8 keeps each behavior of `ca-canary` that this part names.
So no item below changes the metering code or the consensus code of `ca-canary`.
Each item gives its cause, its effect on Reified RSpaces, its evidence and its status.
The verification dossier records the measurements ([verification](verification.md)).

#### CA6.1 Behaviors of `ca-canary` that the design adapts to

1. **A join whose channels resolve to one name never matches.**
   `eval_receive` returns before the consume when two channels of a join are equal (`rholang/src/rust/interpreter/reduce.rs:1456-1459`).
   The commits `61a3438a7` and `e6421c086` of `ca-canary` added this rule, and the normalizer refuses a repeated channel in the source.
   So no Rholang program reaches a space join that names one collection twice.
   The join engine still supports such a join ([decision 103](decision-register.md#decision-103)), and only its unit tests reach that code.
   The property generators give each join distinct collections, and the agent tests of a repeated collection stay on the old branch (class E).
2. **The host removes the records of one COMM in ascending order of their index.**
   `ca-canary` sorts the candidates by ascending `datum_index` before it removes them (`rspace++/src/rspace/rspace/ops_consume.rs:179`, `rspace++/src/rspace/rspace/ops_produce.rs:218`, `rspace++/src/rspace/replay_rspace.rs:1278` and `1402`).
   When one COMM binds two non-persistent records of one channel, the first removal shifts the index of the second record.
   Only a join that names one channel twice binds two records of one channel, so item 1 makes this case unreachable from Rholang.
   The substrate removes the highest index first (`rspace++/src/rspace/space_store_handle.rs:3662` and `3705`), as the old base did after its commit `3107eef0d`.
   The test oracle of the substrate suites models the removal of the host for this case.
3. **The search walk takes a persistent trigger once for each position that names it.**
   The walk of legacy replay removes what each COMM consumed, and it takes the trigger record once for each position of the COMM (`rspace++/src/rspace/search_charge.rs:464-493`).
   So a COMM that binds one persistent incoming record at two positions fails with `SearchMismatch`.
   Priced play runs the same walk ([decision 157](decision-register.md#decision-157)), so it refuses such a fire.
   The test `space_store_handle_priced_walk_refuses_a_persistent_incoming_bound_twice` pins the refusal in play, and the failure of legacy replay on the host log of the same fire.
   Such a fire needs a join that names one channel twice, so item 1 also makes it unreachable from Rholang.
4. **The hot store keeps byte-identical waiting continuations.**
   The commit `c9a4c3245` of `ca-canary` dropped the deduplication of waiting continuations.
   So a park of a byte-identical continuation always adds a waiter, and a fire removes the first byte-equal copy.
   The Rocq theorem `park_always_adds` takes the place of `park_byte_identity_idempotent`.
5. **The sweep of trapped names removes data rows only.**
   The merger of `ca-canary` looks up the join record of each consume of a deploy, and it panics when the record is missing.
   So both the garbage collection of `ca-canary` and the volatile sweep of temp and seq spaces remove data rows only ([its design](../../rholang/garbage-collection.md#scope-data-only-sweep), [decision 159](decision-register.md#decision-159)).
   The waiting continuations and the join records of a swept space stay in the trie as dead entries, which no name reaches.
   They take space in the trie, and no code of `ca-canary` removes them.
   The document of `ca-canary` lists their removal as a future extension of its merger or of its trie.
6. **The cost of a play depends on the order in which its tasks run.**
   The search charge and the storage refunds depend on the store that each operation finds, and in racing evaluation that store depends on the schedule.
   Twenty-four plays of one program with no space syntax cost between 3,468 and 3,500 phlo.
   The replay of a block prices its searches from the log of its play, so the costs and the verdicts of play and replay agree.
   The tests compare the replay of the log of one play with that play, and not the costs of two plays.
   The bench contract holds no phlo of a deploy that races a send and a receive on one channel ([decision 165](decision-register.md#decision-165)).
7. **A COMM costs more when its continuation is in the history than in the hot store.**
   With a checkpoint between the park and the fire, the host charges 9 more phlo for each fired waiter, and a space charges 17 more.
   The proposer and the validators run each block over the same pre-state, so this difference does not affect consensus.
8. **Under protocol 7, two plays of one block can give two records.**
   The host takes matching candidates in a random order (`rspace++/src/rspace/rspace/ops_produce.rs:329-339`), and a space picks in that order ([decision 102](decision-register.md#decision-102)).
   A validator whose own record differs from the cited record replays the cited record (`next_action` of `casper/src/rust/v6/core.rs`).
   So the validators fix one record for each block, and a space pick costs a replay only when two validators picked differently.
   The protocol 7 rows of N4 replay the record of each space block, and three validators fix the same roots of sixteen space blocks (`casper/tests/reified/n4_v6.rs`).
9. **The order of the errors of a deploy depends on the schedule.**
   `inj` awaits the fired bodies in their order of registration (`rholang/src/rust/interpreter/reduce.rs:649-681`), but `spawn_deferred_dispatch` starts the task of a body before its registration (`rholang/src/rust/interpreter/reduce.rs:687-705`).
   So a body that a running body fires can register first, and its error then comes first.
   In 400 plays, a host deploy with no space syntax gave its two errors in both orders.
   Casper compares only the failure and the cost of a replayed deploy (`casper/src/rust/rholang/replay_runtime.rs:622-635`).
   So the test harness compares the error codes of play and replay as a multiset ([decision 164](decision-register.md#decision-164)).
10. **Replay refuses a recorded call that failed in play.**
    When a recorded process fails, play marks the produce of its call as failed (`rholang/src/rust/interpreter/reduce.rs:853-866`).
    Replay refuses that produce with `CanNotReplayFailedNonDeterministicProcess` (`rholang/src/rust/interpreter/reduce.rs:1004-1008`).
    So the error of replay differs from the error of play, and the cost and the root agree.
    The process `embed` fails as `gpt4` fails when the produce of its reply runs out of phlo (cost mapping C1.7).
    The test of that case expects the refusal in replay ([decision 166](decision-register.md#decision-166)).

#### CA6.2 Limits of the design on `ca-canary`

1. **Under the v6 meter, a counter record charges the wallet of the last job on its collection.**
   Each take and put of a counter carries the stored seal of its job (`rholang/src/rust/interpreter/spaces/counter.rs:340-366`).
   The meter takes the price of each gated record from the purse of its seal (`rholang/src/rust/interpreter/accounting/membrane.rs:119-127`).
   When the wallet of the last job cannot pay, the meter refuses the hold of an operation of another deployer, and rule R7 applies.
   The tests `refused_hold_with_a_program_fire_stores_the_send` and `racing_jobs_hold_one_wallet_once` pin this behavior (`rholang/tests/reified_refused_hold.rs`).
   Ruling B8 keeps it, because it follows the seal rule C1.3 and the meter of `ca-canary`.
2. **Under the v6 meter, an operation that its owner cannot fund has no effect besides its stored anchor.**
   A refused host operation of `ca-canary` stays stored, and it can fire later.
   A refused space transaction cannot stay staged, so rule R7 keeps only its anchor as its record ([decision 156](decision-register.md#decision-156)).
3. **A failed operation keeps the effects of what it staged until the rollback.**
   Under [decision 158](decision-register.md#decision-158), the counter of a counter kind moves on a failed operation, because the anchor and the bump commit before the error.
   The lease check of rule TH-9 runs after the whole staging (`rholang/src/rust/interpreter/spaces/generic.rs:3165-3170`).
   So a transaction that fails with `NestedCommitGuard` first commits each fire and each store that it staged.
   The deploy fails in play and in replay alike, and the rollback of `ca-canary` removes these rows.
4. **A deploy with space syntax reserves its full phlo limit under the v6 executor.**
   The estimate `delta_sigma` returns no bound for the new terms (base edit E12), so `BoundDemand` takes the phlo limit of the deploy (`casper/src/rust/v6/gate.rs:290-295`).
   The bound of a deploy without space syntax does not change.
5. **A user error of a space pays the full phlo limit.**
   `SpaceUserError` maps to `ReduceError`, and `charged_for_work_done` does not accept that class (`rholang/src/rust/interpreter/interpreter.rs:353-362`).
   So such a deploy pays its full limit, as a deploy of `ca-canary` with a reduce error does.
6. **A `new` with allocator spaces runs after the firing that reached it.**
   Under a v6 firing, the agent charges the first row of each allocation job at once.
   Then the jobs and the body of the `new` run as one deferred operation of the firing (`rholang/src/rust/interpreter/reified/reducer_hooks.rs:1046-1069`), as a host produce or consume runs.
   So the charges of the body fall outside the bound of the firing, and the size of the body bounds them.
7. **No test can count the guard checks of a space search.**
   The space search tests each guard with `guard_holds` (`rholang/src/rust/interpreter/matcher/match.rs:103`), and not through a matcher that a test can replace.
   So the tests check the outcome of each search, but not the number of its guard checks.
   The check `greedy_case` keeps its set of allowed outcomes, and it loses its count of backtracking steps on bag and set.
   A count needs an edit of `match.rs`, which ruling B8 does not allow.

#### CA6.3 Limits of the verification

1. **`NestedCommitGuard` has unit coverage only.**
   The error needs a theory that holds a commit lease, and the theory that leases is a test item of the crate.
   So no integration test can reach the error without a test hook in production code, and the design adds no such hook.
2. **`CheckpointReplay.tla` keeps the replay rule of decision 36.**
   In the model, an unpaired replay fire stops the commit with `ReplayDivergence`.
   Rigged replay on `ca-canary` follows the record (rules R3 and R5), and Casper compares the post-state hash, the status and the cost of each deploy.
   Both rules give the same result on an honest log, and the model checks that log.
   `RiggedSpaceReplayOrder.tla` checks a dropped space record with the invariant `RecordComplete` (base edit E4).
   The owner keeps this abstraction (ruling B13, [decision 160](decision-register.md#decision-160)).
3. **The charges of C1.1 have models in TLA+ and in the proofs of CA3 only.**
   `RiggedSpaceReplayOrder.tla` models the charges, and the proofs of section CA3 cover them.
   No Rocq module models them, and the owner rules that this coverage is enough (ruling B14, [decision 160](decision-register.md#decision-160)).
4. **The set over two distinct collections has a gate bound of four rounds.**
   The set configurations of `JoinCascade.tla` used only a group that names one collection twice, which Rholang does not reach (CA6.1, item 1).
   `MC_JoinCascade_SetDistinct.cfg` checks the set over the collections `c1` and `c2` with four rounds: 9,021,366 distinct states and no violation.
   Its control `NoSetCascadeDistinctUnsafe.cfg` refutes exactly `QuiescentNoPendingMatch`, so four rounds reach the hazard of the set cascade.
   With five rounds, as for the repeated group, TLC found no violation in 220,810,361 distinct states before a disk watchdog stopped it.
   The owner adds the distinct case to the gate (ruling B15, [decision 160](decision-register.md#decision-160)).
5. **Only a timed test checks the time bound of R.10.**
   The test `replay_reverse_queue_offers_stay_linear` checks the exact counts: a reverse replay of 1,000 queue offers takes 1,999 attempts, 999 parks and 999 wakes.
   The time can grow faster than the counts, because each read of a list copies one pointer for each record ([CA7.6](#ca76-cost-and-the-known-limits)).
   Also, the hot store of `ca-canary` puts each new record at the front of a vector (`rspace++/src/rspace/hot_store.rs:611-626`).

   *Changed by [decision 163](decision-register.md#decision-163): a transaction copies no record of the store. Before, the first operation of a transaction on a channel copied each record of the channel, and the timed test failed its bound ([CA7.1](#ca71-the-problem)).*

   The test `replay_reverse_queue_offers_time_grows_linearly` (`rholang/tests/reified_replay_timed.rs:69`) checks that the time grows less than 2.5 times for each doubling from 1,000 to 8,000 offers.
   It needs the release profile and an idle core, so it has a test target of its own, and the default test run skips it.
   The final verification runs it, and [CA7.7](#ca77-measurements) gives the runs.
6. **The protocol 7 network row of N4 shares one RSpace store between its validators.**
   On a genesis-rooted node, the ingest of `ca-canary` turns a missing state root into an error (`guard_deferral`, `casper/src/rust/blocks/ingest/validation_worker.rs:57-80`).
   With one store for each node, a validator rejected a block whose attested root was not in its own store.
   So the row runs on one store, as every network test of protocol 7 in `ca-canary` does (`TestNode::create_v6_network`).
   Each validator still has its own runtime manager and engine (`casper/tests/helper/test_node.rs:1135`).
   Its engine keeps its records in the DAG storage of its node (`casper/src/rust/v6/engine.rs:104-109`), so it executes or replays each block itself.

### CA7. The staged view on `ca-canary`

[Decision 163](decision-register.md#decision-163) changes how the [staged view](glossary.md#staged-view) reads the hot store (ruling B19).
A list of the view now reads the store only when an operation of the transaction searches it.
The view then shares the records of the store, and it copies no record.
This part gives the problem, the terms, the two forms of an entry, the algorithms, the proofs, the cost and the measurements.
The proofs show that the change keeps the staged operations, the events, the charges and the state of each transaction.

#### CA7.1 The problem

Before decision 163, the first operation of a transaction on a channel loaded the whole list of the channel into the view.
The load called `get_data` of the hot store, and `get_data` copies each record of the list (`rspace++/src/rspace/hot_store.rs:588`).
The function `owned` makes the copies (`rspace++/src/rspace/hot_store.rs:254`).
So an operation that only adds one record copied every record of its channel.

The timed test of R.10 replays $`n`$ queue offers on one collection in the reverse order of play (`rholang/tests/reified_replay_timed.rs:69`).
Each offer copied the records that the earlier offers stored, so a replay of $`n`$ offers copied $`O(n^2)`$ records.
On the tree of M10, the time grew by 4.00 times from 1,000 to 2,000 offers.
The bound of R.10 is 2.5 for each doubling.
At 8,000 offers, the reverse replay took 122.2 s ([CA7.7](#ca77-measurements)).

A profile showed that the copies were the main cost.
AMD uProf sampled a diagnostic test outside the repository on one pinned CPU.
The test played 2,000 queue offers and replayed them in the order of play.
Of its 8.33 s of CPU time, 16 functions that copy or drop values of `models::rhoapi` took 3.39 s (40.7 %).

#### CA7.2 Terms and symbols

Each term applies to the data list of one channel in one transaction.
The waiting continuations of a join group use the same terms, with a continuation in place of a record.

| Term or symbol | Meaning |
|---|---|
| List | The records of a channel in the order of the hot store, newest first. `put_datum` of the hot store puts each new record first (`rspace++/src/rspace/hot_store.rs:611-626`). |
| Shared record | A record that the view and the hot store hold through one pointer (`Arc`). `get_data_arc` returns a list as shared records (`rspace++/src/rspace/hot_store.rs:590-602`). |
| Access | A store or a search of the channel in the transaction. |
| Search | An operation that reads a list: a scan of a discipline, the candidates and the claimed positions of a fire, a canonical order, or the length of a side. |
| Store | An operation that adds one record to a list (`put_datum`), or one continuation (`put_continuation`). |
| Eager view | The view before decision 163. It read the list at the first access of the channel. |
| $`s`$ | The list of the channel in the hot store while the transaction holds the stripes of the channel (lemma V1). |
| $`a`$ | The records that the transaction stored on the channel before its first search of the channel, in staging order. |
| $`\ell`$ | The list of a read entry. |
| $`[d]`$, $`[\,]`$ | The list that holds only the record $`d`$, and the empty list. |
| $`x \mathbin{+\!\!+} y`$ | The list $`x`$ followed by the list $`y`$. |
| $`\mathrm{rev}(x)`$ | The list $`x`$ in reverse order. |
| $`\alpha(e)`$ | The list that the entry $`e`$ stands for ([CA7.3](#ca73-the-two-forms-of-an-entry)). |

#### CA7.3 The two forms of an entry

The view keeps one entry for each channel that the transaction accesses (`TxnView`, `rspace++/src/rspace/space_store_handle.rs:1503-1508`).
A data entry has one of two forms (`DataEntry`, `rspace++/src/rspace/space_store_handle.rs:1473-1476`):

- `Unread { added }` holds the records $`a`$ that the transaction stored, in staging order. It holds no record of the store.
- `Read { records }` holds a list $`\ell`$: the list of the host, with the effects of the transaction applied.

A continuation entry has the same two forms (`ContinuationEntry`, `rspace++/src/rspace/space_store_handle.rs:1479-1486`).
The abstraction $`\alpha`$ gives the list that each form stands for:

```math
\alpha(\mathrm{Unread}(a)) = \mathrm{rev}(a) \mathbin{+\!\!+} s, \qquad \alpha(\mathrm{Read}(\ell)) = \ell
```

An unread entry stands for its stored records, newest first, in front of the list of the store.
The hot store would hold them in this order, because each `put_datum` puts its record first.
Figure CA7.1 shows the two forms and the moves between them.

![A state diagram of one list of the staged view. From the start, the channel has no entry until the transaction names it. A store, through touch_data, moves it to Unread(a) with a set to the empty list. The first search, through load_data, moves it to Read with ell set to s. In the state Unread, the abstraction is rev(a) ++ s, and a store appends its record d to a and reads no record of the store. The first search of an unread entry moves it to Read with ell set to rev(a) ++ s. In the state Read, the abstraction is ell, a store puts d at the head of ell, and a fire removes the records at their claimed positions. A dashed arrow from the shared records of the store, s equal to get_data_arc of the channel, to Read says that the store is read once and shared: one pointer for each record and no copy of a record. A note says that a first search whose read of the store fails leaves the entry as it was, and the operation fails with the error of the read. A second note says that every search of the transaction reads alpha: the scans of a discipline, the candidates of a fire, the claimed positions and the canonical orders. It also says that a fire copies only the records that it binds, and that the continuation list of a join group has the same two forms. A legend gives the concept colors: no entry, an entry of the staged view, and the hot store of the host, which does not change.](diagrams/66-staged-view-overlay.svg)

*Figure CA7.1. Source: [diagrams/66-staged-view-overlay.puml](diagrams/66-staged-view-overlay.puml), rendered by [diagrams/render.sh](diagrams/render.sh).*

#### CA7.4 The algorithms

The view has four operations on a data entry.
TOUCH-DATA runs at a store, and LOAD-DATA runs at a search.
PUT-DATUM and REMOVE-RECORDS change the list.
Each operation below gives its steps and the reason for each step.

⟨Touch the entry of a store⟩.
A store needs an entry to change, and it needs no record of the store.
So TOUCH-DATA adds an unread entry with no records, and it reads nothing.
An entry that exists stays as it is.

```text
TOUCH-DATA(key):                         ▷ touch_data, space_store_handle.rs:1530-1535
    if view.data has no entry for key:
        view.data[key] ← Unread([ ])
```

⟨Load the entry of a search⟩.
A search needs the whole list, so LOAD-DATA reads the store one time.
The read comes before each change, so a failed read leaves the entry as it was.
The new list puts the stored records, newest first, in front of the shared records of the store.

```text
LOAD-DATA(key, channel):                 ▷ load_data, space_store_handle.rs:1548-1567
    if view.data[key] = Read(ℓ): return ℓ
    s ← get_data_arc(channel)            ▷ a failed read returns here, with no change
    a ← the records of Unread(a) at key, or [ ] when key has no entry
    view.data[key] ← Read(rev(a) ++ s)
    return rev(a) ++ s
```

⟨Put a record⟩.
PUT-DATUM keeps the list rule of `put_datum`: the new record comes first.
An unread entry appends the record to $`a`$, so $`\mathrm{rev}(a)`$ stays newest first.
So a store on an unread entry costs one append, and it reads no record of the store.

```text
PUT-DATUM(key, d):                       ▷ put_datum, space_store_handle.rs:1641-1657
    match view.data[key]:
        Unread(a): a ← a ++ [d]
        Read(ℓ):   ℓ ← [d] ++ ℓ
        no entry:  fail Inconsistent     ▷ TOUCH-DATA or LOAD-DATA runs first
```

⟨Remove the records of a fire⟩.
A fire knows the positions of its records only in the whole list.
So REMOVE-RECORDS requires a read entry.
It removes the highest position first, so that each lower position still holds its record.

```text
REMOVE-RECORDS(keys, candidates, removed):   ▷ remove_records, space_store_handle.rs:1714-1742
    for each (j, q) of removed, by descending q:
        require view.data[keys[j]] = Read(ℓ)                    ▷ Inconsistent
        require q < |ℓ|                                          ▷ Inconsistent
        remove position q of ℓ
```

The continuation operations take the same steps (`rspace++/src/rspace/space_store_handle.rs:1571-1614` and `1748-1788`).
TOUCH-CONTINUATIONS adds an unread entry for a park, and LOAD-CONTINUATIONS reads the waiting continuations of the group one time.
PUT-CONTINUATION appends to an unread entry, and REMOVE-CONTINUATION requires a read entry.
Table CA7.1 gives the step of the staging that calls each operation.

*Table CA7.1. The callers of the operations of the view.*

| Step of the staging | Operation of the view | Site in `space_store_handle.rs` |
|---|---|---|
| A produce, before its outcome ([S5.1](#s51-staging)) | TOUCH-DATA of the produce channel | `space_store_handle.rs:2861` |
| A produce-side fire | LOAD-DATA of each channel of the group, and LOAD-CONTINUATIONS of the group | `load_group`, `space_store_handle.rs:2786-2794`, called at `space_store_handle.rs:2919` |
| A consume-side fire | LOAD-DATA of each channel of the group | `ready_fire`, `space_store_handle.rs:1678-1708` |
| A park | TOUCH-CONTINUATIONS of the group | `space_store_handle.rs:3035` |
| A read of the agent (`SpaceTxn::data`, `SpaceTxn::continuations`) | LOAD-DATA or LOAD-CONTINUATIONS | `read_data` and `read_continuations`, `space_store_handle.rs:2584-2601` |

The join groups of a channel keep their eager load, because a produce reads them at once to lock them ([S5.1](#s51-staging)).

#### CA7.5 Correctness

This section proves that the view of decision 163 and the eager view stage the same operations, under one schedule.
A *schedule* fixes the order in which the operations of all tasks run, and the random choices of the host.
The proof has one premise, two facts and four lemmas.
The theorem V5 then follows from the lemmas.

**Premise P1 (lock coverage).**
From its first staged operation on a channel until its commit, a transaction holds the stripes that the equivalent host operation takes ([S5.6](#s56-lock-coverage-fr-4)).
So in that time, no host operation and no other transaction writes the list of the channel.

**Fact F1 (coverage of a store).**
A store requires the coverage of its channel: a produce at `rspace++/src/rspace/space_store_handle.rs:2825`, and a park through `admit_group` at `space_store_handle.rs:2568-2582`.
A transaction takes phase B one time, and it keeps phase B until it ends (`lock_phase_b`, `space_store_handle.rs:4142-4153`).

**Fact F2 (reads of the hot store).**
A read of the hot store cannot fail (`rspace++/src/rspace/space_store_handle.rs:1180-1206`).
A read can fill the cache of the hot store from the history (`rspace++/src/rspace/hot_store.rs:596-600`).
The fill inserts the list that the history holds, so it changes no list that a later read returns.

**Lemma V1 (one list).**
In one transaction under one schedule, the two views read the same list $`s`$ of a channel.

*Proof.*
Let $`t_E`$ be the time of the first access of the channel, when the eager view reads the store.
Let $`t_V`$ be the time of the first search, when the view of decision 163 reads the store.

- Case 1: the first access is a search. Then $`t_V = t_E`$, so both views read the store at one time.
- Case 2: the first access is a store, and the transaction searches the channel later. Then $`t_E < t_V`$. By F1, the transaction covers the channel from before $`t_E`$ until it ends. By P1, no writer changes the list of the channel between $`t_E`$ and $`t_V`$. By F2, a fill of the cache in that time changes no list that a read returns. So the read at $`t_V`$ returns the list of the read at $`t_E`$.
- Case 3: the first access is a store, and the transaction never searches the channel. Then the view of decision 163 never reads the store, and the lemma holds with no read to compare. ∎

**Lemma V2 (abstraction).**
After each operation of a transaction on a channel, the view of decision 163 holds an entry $`e`$ with $`\alpha(e) = L`$.
Here $`L`$ is the list of the eager view after the same operation.
Before the first access, neither view holds an entry.

*Proof.* By induction on the number $`k`$ of operations of the transaction on the channel.
For $`k = 0`$, neither view holds an entry.
Assume the claim after $`k`$ operations, with the entry $`e`$ and the eager list $`L = \alpha(e)`$ when an entry exists.
By F2, no read fails, so operation $`k + 1`$ is one of the cases below.
Cases 1 and 4 use lemma V1 for $`s`$.

1. A store of $`d`$ with no entry. TOUCH-DATA and PUT-DATUM give $`\mathrm{Unread}([d])`$, and $`\alpha = \mathrm{rev}([d]) \mathbin{+\!\!+} s = [d] \mathbin{+\!\!+} s`$. The eager view loads $`s`$ and puts $`d`$ first, which gives $`[d] \mathbin{+\!\!+} s`$.
2. A store of $`d`$ on $`\mathrm{Unread}(a)`$. The entry becomes $`\mathrm{Unread}(a \mathbin{+\!\!+} [d])`$. Then $`\alpha = \mathrm{rev}(a \mathbin{+\!\!+} [d]) \mathbin{+\!\!+} s = [d] \mathbin{+\!\!+} \mathrm{rev}(a) \mathbin{+\!\!+} s = [d] \mathbin{+\!\!+} L`$, which is the eager list after the store.
3. A store of $`d`$ on $`\mathrm{Read}(\ell)`$. The entry becomes $`\mathrm{Read}([d] \mathbin{+\!\!+} \ell)`$, and $`[d] \mathbin{+\!\!+} \ell = [d] \mathbin{+\!\!+} L`$.
4. A search with no entry. LOAD-DATA gives $`\mathrm{Read}(s)`$, and the eager view loads $`s`$.
5. A search on $`\mathrm{Unread}(a)`$. LOAD-DATA gives $`\mathrm{Read}(\mathrm{rev}(a) \mathbin{+\!\!+} s)`$, so $`\alpha`$ does not change. A search does not change the eager list.
6. A search on $`\mathrm{Read}(\ell)`$. Neither view changes.
7. A fire that removes the positions $`Q`$. By lemma V3 the entry is $`\mathrm{Read}(\ell)`$ with $`\ell = L`$. Both views remove the positions $`Q`$ from equal lists.

In each case, the claim holds after $`k + 1`$ operations.
The proof for a continuation entry is the same, with a park in place of a store.
REMOVE-CONTINUATION removes the first byte-equal continuation of equal lists in both views. ∎

**Lemma V3 (no partial read).**
Each function that reads a position or the length of a list runs on a read entry.

*Proof.* The functions `records` and `waiting` return nothing for an unread entry (`rspace++/src/rspace/space_store_handle.rs:1538-1543` and `1580-1588`).
Their callers run after a load of the same key in the same operation:

- `check_stored_candidates` and `claim_positions` run after `load_group` (`space_store_handle.rs:2919`) or after the loads of `ready_fire` (`space_store_handle.rs:1697-1699`).
- The produce-side fire reads `waiting` of its group after `load_group` (`space_store_handle.rs:2919-2925`).
- `remove_join` reads `waiting` of the fired group, which `load_group` loaded (`space_store_handle.rs:1817-1844`).
- `remove_records` and `remove_continuation` run in `apply_fire_to_view` after `load_group` (`space_store_handle.rs:1935-1964`), or in the consume-side fire after `ready_fire` (`space_store_handle.rs:3077-3086`).
- The agent reads a list only through `SpaceTxn::data` and `SpaceTxn::continuations`, which call LOAD-DATA and LOAD-CONTINUATIONS (`space_store_handle.rs:2584-2601`). `side_len` reads the length through `SpaceTxn::data` (`rholang/src/rust/interpreter/spaces/generic.rs:1600-1606`).

So no function reads a position or a length of an unread entry. ∎

**Lemma V4 (same keys).**
At each point of a transaction, the two views hold entries for the same keys.

*Proof.* Each access adds the entry of its key in both views.
The eager view adds it at its load, and the view of decision 163 adds it at TOUCH or LOAD.
Neither view removes an entry before the transaction ends. ∎

So `loaded_beyond` gives the same answer in both views (`rspace++/src/rspace/space_store_handle.rs:1848-1854`).
The declaration of rule R0 ([CA2.3](#ca23-the-rules-r0-to-r7)) then decides alike.

**Theorem V5.**
Under one schedule, a transaction stages the same operations, logs the same events, makes the same charges and commits the same state with either view.

*Proof.*

1. The agent decides each outcome from the lists that it reads, the staged counters and the random order of the host. By V3 it reads only read entries, so by V2 it reads equal lists. Decision 163 does not change the staged counters (`count_delta`). The schedule fixes the random order (`play_order`).
2. Staging checks each fire against the lists, and it computes the claimed positions. By V2 and V3, the checks and the positions are equal. By V4, rule R0 decides alike. So the staged operations and their effects are equal.
3. The events of a transaction are the events of its staged operations, so they are equal.
4. The charges are the issue, search and result charges of [C1.1](#c11-one-charging-code-path). The issue charge depends only on the operation. The walk of the search charge reads the hot store and not the view (`rspace++/src/rspace/rspace/space_play.rs:91-111`). By F2 it reads the same lists. The result charge depends only on the fire. So the charges are equal.
5. The commit applies the staged effects to the hot store, so the state is equal. ∎

The view of decision 163 runs faster than the eager view.
So in racing evaluation, two runs of one program can take two schedules, and the cost of a play can differ ([CA6.1](#ca61-behaviors-of-ca-canary-that-the-design-adapts-to), item 6).
Theorem V5 compares the two views under one schedule.

#### CA7.6 Cost and the known limits

Let $`n = |s|`$ be the length of the list in the store, and let $`r`$ be the mean size of a record.
The eager view copied each record at the first access of a channel, which costs $`\Theta(n \cdot r)`$ time and memory.
In the view of decision 163, a store on an unread entry costs one append.
The first search costs one call of `get_data_arc` and one copy of $`|a| + n`$ pointers.
A pointer copy costs one atomic increment, and it copies no field of the record.
A fire copies only the records that it binds.

Three costs of the order $`n`$ stay in each operation that reads or stores a list:

1. `side_len` reads the length of a side through `SpaceTxn::data`, which loads the list (`rholang/src/rust/interpreter/spaces/generic.rs:1600-1606`). A queue offer calls it from `at_head` and `check_capacity` (`generic.rs:1621` and `1644`). So each offer copies $`n`$ pointers, and a replay of $`n`$ offers copies $`O(n^2)`$ pointers. The hot store of `ca-canary` gives no length without the list, and ruling B8 does not allow an edit of `hot_store.rs` for one.
2. `get_data_arc` copies the vector of pointers of the hot store at each read (`rspace++/src/rspace/hot_store.rs:590-602`). The walk of the search charge reads the store in the same way (`rspace++/src/rspace/search_charge.rs:303`).
3. `put_datum` of the hot store puts each new record at the front of a vector, so each committed store moves $`n`$ pointers (`rspace++/src/rspace/hot_store.rs:611-626`).

These terms grow as $`n^2`$ over a replay of $`n`$ offers, but each step costs a few nanoseconds.
They explain why the measured ratios in Table CA7.2 are a little above 2.

#### CA7.7 Measurements

The timed test ran on one idle pinned CPU, as [CA6.3](#ca63-limits-of-the-verification), item 5, requires.
Table CA7.2 gives the run before decision 163 and two runs after it.

*Table CA7.2. The timed test of R.10, before and after decision 163. Each ratio compares a size with half that size.*

| Offers | Reverse order, before (s) | Reverse order, after, run 1 (s) | Reverse order, after, run 2 (s) | Play order, before (s) | Play order, after, run 1 (s) | Play order, after, run 2 (s) |
|---|---|---|---|---|---|---|
| 1,000 | 0.915 | 0.269 | 0.246 | 0.901 | 0.216 | 0.205 |
| 2,000 | 3.662 | 0.535 | 0.514 | 3.750 | 0.455 | 0.432 |
| 4,000 | 22.459 | 1.137 | 1.093 | 24.163 | 0.952 | 0.925 |
| 8,000 | 122.195 | 2.400 | 2.344 | 122.032 | 2.084 | 2.034 |
| Ratios of the reverse order | 4.00, 6.13, 5.44 | 1.99, 2.13, 2.11 | 2.09, 2.13, 2.15 | | | |

At 8,000 offers, the reverse replay is 51 to 52 times faster.
The replay in the order of play is 59 to 60 times faster.
Each ratio after decision 163 is below the bound 2.5, so the test passes.

Table CA7.3 compares the two uProf profiles of the diagnostic test of [CA7.1](#ca71-the-problem), with 2,000 offers in the order of play.

*Table CA7.3. The uProf profile of 2,000 offers on one pinned CPU, before and after decision 163.*

| Measure | Before | After |
|---|---|---|
| CPU time of the run | 8.33 s | 1.41 s |
| Copies and drops of `models::rhoapi` values | 3.39 s in 16 functions (40.7 %) | 0.09 s in 9 functions (6.4 %) |
| CPU time in the C library | 3.96 s (47.5 %) | 0.42 s (29.8 %) |
| Function with the most samples | the copy of an `Expr` slice (`to_vec`), 0.86 s | `Blake2bVarCore::compress`, 0.10 s |
| Play of the 2,000 offers | 4.231 s | 0.898 s |
| Replay of the 2,000 offers in the order of play | 4.073 s | 0.449 s |

After decision 163, the hash of the records takes the most samples, and the copies take few.

The bench contract holds the result, the phlo and the root of each bench case ([performance section 2.4](performance.md#24-the-contract)).
Its version 3 holds the values of the eager view.
In ten captures with the view of decision 163, 143 of the 154 cases gave the values of version 3 in every run.
The other 11 cases race a send and a receive on one channel, and only their phlo varied.
That phlo depends on the order of arrival, which the reducer of `ca-canary` leaves open ([CA6.1](#ca61-behaviors-of-ca-canary-that-the-design-adapts-to), item 6).
[Decision 165](decision-register.md#decision-165) removes the phlo of the 25 racing cases from the contract, and the other 129 entries keep their values byte for byte.

## References

<a id="ref-bbg95"></a>[BBG95] H. Berenson, P. Bernstein, J. Gray, J. Melton, E. O'Neil, and P. O'Neil, "A critique of ANSI SQL isolation levels," in *Proceedings of the 1995 ACM SIGMOD International Conference on Management of Data*, ACM, 1995, pp. 1–10. [doi:10.1145/223784.223785](https://doi.org/10.1145/223784.223785)

<a id="ref-ces71"></a>[CES71] E. G. Coffman, M. Elphick, and A. Shoshani, "System deadlocks," *ACM Computing Surveys*, vol. 3, no. 2, pp. 67–78, 1971. [doi:10.1145/356586.356588](https://doi.org/10.1145/356586.356588)

<a id="ref-eglt76"></a>[EGLT76] K. P. Eswaran, J. N. Gray, R. A. Lorie, and I. L. Traiger, "The notions of consistency and predicate locks in a database system," *Communications of the ACM*, vol. 19, no. 11, pp. 624–633, 1976. [doi:10.1145/360363.360369](https://doi.org/10.1145/360363.360369)

<a id="ref-gel85"></a>[Gel85] D. Gelernter, "Generative communication in Linda," *ACM Transactions on Programming Languages and Systems*, vol. 7, no. 1, pp. 80–112, 1985. [doi:10.1145/2363.2433](https://doi.org/10.1145/2363.2433)

<a id="ref-knu84"></a>[Knu84] D. E. Knuth, "Literate programming," *The Computer Journal*, vol. 27, no. 2, pp. 97–111, 1984. [doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97)

<a id="ref-lam94"></a>[Lam94] L. Lamport, "The temporal logic of actions," *ACM Transactions on Programming Languages and Systems*, vol. 16, no. 3, pp. 872–923, 1994. [doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726)

<a id="ref-mr05"></a>[MR05] L. G. Meredith and M. Radestock, "A reflective higher-order calculus," *Electronic Notes in Theoretical Computer Science*, vol. 141, no. 5, pp. 49–67, 2005. [doi:10.1016/j.entcs.2005.05.016](https://doi.org/10.1016/j.entcs.2005.05.016)

<a id="ref-pap79"></a>[Pap79] C. H. Papadimitriou, "The serializability of concurrent database updates," *Journal of the ACM*, vol. 26, no. 4, pp. 631–653, 1979. [doi:10.1145/322154.322158](https://doi.org/10.1145/322154.322158)
