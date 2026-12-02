# The native REV cells under the meter

**Status.** Implemented in step 5 of the `ca-canary` merge of 2026-11-25.
[DR-139](../cost-accounting-decision-records.md#dr-139--the-ca-canary-merge-of-2026-11-25-runs-gregs-protocol-6-pipeline-with-the-branchs-cost-accounting)
records the decision, items 18 and 24. Where this page and the record differ,
the record governs.

**Scope.** This page describes how a native REV move pays for the bytes that
it stores, and how replay runs the REV natives. The close applies one more
rule to these moves (rule A). That rule is the subject of
[Metered moves in the close](protocol-6-close.md#metered-moves-in-the-close-item-19).
The meter around the runs is the subject of
[The execution meter of protocol 6](protocol-6-execution-meter.md).

**Sources.** The decision records
[DR-101](../cost-accounting-decision-records.md#dr-101--system-residue-is-never-charged-to-an-earlier-deployment),
[DR-131](../cost-accounting-decision-records.md#dr-131--host-work-metering-is-removed-and-comms-are-the-only-metered-operation)
and
[DR-132](../cost-accounting-decision-records.md#dr-132--the-deterministic-scheduler-returns-to-devs-racing-evaluation-and-native-replay-finds-each-recorded-operation-by-its-source).

## Why the native cells pay for their bytes

On protocol 6, REV lives in native token cells, which the REV natives read and
write directly, with no COMM. These cells replace the vault state of the
Rholang vault. DR-101 item 2 metered that vault state as stored bytes. Round 1
of the step-5 review assumed that the native cells cost nothing, and that
premise was false (item 18).

The meter counts only COMMs and stored bytes (DR-131). So a native move pays for
the datums that it stores, as a produce pays for its datum. The move pays at
the call, before any write, to the region of the reply of the call.

Replay must follow the decisions that play recorded, because evaluation races
(DR-132). So in replay the natives read and write their cells through the
native session of the evaluation (item 24).

## Terms

| Term | Meaning |
| --- | --- |
| Native cell | A datum on a channel of the REV stacks, which a native reads or writes without a COMM. |
| Move | One call that changes native cells: a REV native, a bond native, a stack payment or a mint. |
| Journal | The entries in which a move records its effect while its run is open. Settlement applies them later. |
| Journal marker | The cell that shows that the journal of the run is open. |
| Journal-closed effect | The effect of a move that writes its cells at once, with no journal entry. The close runs every move this way. |
| Cell view | A read-only view of the native cells (`CellView`). |
| Overlay | An in-memory cell store over a cell view (`CellOverlay`). It keeps its writes and hides the journal marker. |
| Dry run | A run of a move on an overlay. It writes nothing outside the overlay and takes no turn. |
| Metered context | A context with a COMM accounting scope, outside the unmetered mode. |
| Payer | The cost authority that pays the produce introductions of a move. |
| Native session | The replay store of one evaluation (`NativeReplaySession`). It follows the recorded decisions. |
| Session boundary | A `checkpoint`, `restore`, `export` or `close` of the session, or one of its `completed_*` methods. |

## Symbols

| Symbol | Meaning |
| --- | --- |
| $`P`$ | The puts of a dry run, in order. Each put is a channel with a datum. |
| $`D`$ | The datums that the dry run removed, each with its channel, as a multiset. |
| $`\mathit{written}(\mathit{move})`$ | The puts of $`P`$, in order, less one put for each byte-identical member of $`D`$. |
| $`r`$ | The random state of the call: the random state of its message, or of the paying term. |
| $`j`$ | The index of a written datum, from 0. |
| $`\mathrm{BE}_{8}(j)`$ | The 8-byte big-endian encoding of $`j`$. |
| $`\Vert`$ | Concatenation of byte strings. |

## Overview

![Activity diagram of the stored-byte charge of a native REV move, which is free when the meter is off. With the meter on, the move runs dry on an overlay. The base of the overlay is the live cells, or the pre-state of the close for a journal-closed move. A dry run that succeeds gives the written datums, and the store meter charges one produce introduction for each datum to the payer. A payer that cannot pay refuses the move, which then writes nothing. In the close, a dry run that refuses ends the call with its own reply.](../diagrams/protocol-6-native-store-charge.svg)

*Figure 1. The stored-byte charge of a native REV move. Source:
[`../diagrams/protocol-6-native-store-charge.puml`](../diagrams/protocol-6-native-store-charge.puml).
Render it with `./render.sh protocol-6-native-store-charge.puml` in
`docs/casper/theory/diagrams/`.*

The charge has two parts. `move_charge` in
[`store_meter.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/store_meter.rs)
decides what the move owes. `SpaceStoreMeter::store_charge` pays it. Outside the
close, `charge_move` joins the two parts. In the close, the step driver
applies the charge at the first accepted write of the call. The pseudocode is
literate, after Knuth
([doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97)).

## The stored bytes of a move (item 18)

### The written datums

A dry run puts datums on its overlay and removes others. A move that removes a
datum and puts back a byte-identical one stores nothing new. So each removed
datum cancels one put of the same channel and the same bytes
(`CellOverlay::written`):

```text
⟨Compute written(move)⟩ ≡
function WRITTEN(P, D)
    left ← the count of each member of D             ▹ channel and datum bytes
    written ← an empty list, with room for |P| puts
    for each put p of P, in order
        if left[p] > 0: left[p] ← left[p] − 1        ▹ a re-put of a removed datum
        else append p to written
    return written
```

The overlay hides the journal marker, so the dry run takes the
journal-closed path of the move. Its puts are one datum for each kept
transfer, plus the funder records of `move_rev` and `fund`. Journal entries,
the marker and the reservations are not among them, so they pay nothing.

### The decision of a move

```text
⟨Decide the charge of a move⟩ ≡
function MOVE_CHARGE(cells, meter, run)
    if not meter.metered(): return Free                         ▹ N5
    if the journal of the run is open: base ← the live cells    ▹ LiveCells
    else base ← the pre-state of the close                      ▹ F9
    overlay ← a CellOverlay over base
    reply ← run(overlay), with no turn                          ▹ turn_free
    if reply = ⊥: BugFoundError                                 ▹ a metered move always replies
    if reply accepts the move: return Due(WRITTEN(overlay))
    return Refused(reply)
```

`metered` holds when the context has a COMM accounting scope and the
unmetered mode is off (`has_comm_accounting_scope`, `is_unmetered`). A journal-closed
move with no pre-state is a `BugFoundError`.

### The payment of the written datums

```text
⟨Pay the written datums⟩ ≡
function CHARGE(written)
    if written is empty or the context is not metered: return Paid
    a ← the payer of the meter
    for each written datum (channel, datum), with index j from 0
        source ← NATIVE_STORE_SOURCE(r, j, datum)
        register a produce introduction of Produce(channel, source) for a
        observe the native store of (channel, source, datum)    ▹ one journal row
        if the space refuses the introduction: return Refused   ▹ R8
    return Paid
```

`native_store_source` gives the source of the datum with index $`j`$. It has
the pars of the datum, the random state $`r \Vert \mathrm{BE}_{8}(j)`$, and no
cost authority or cost stack. So two calls never share an identity (N4),
because their random states differ.

The space reports each native write through `ISpace::observe_native_store`.
In play, the observation takes the produce lock of the channel and starts an
accounting operation with the produce source. It stores nothing, matches
nothing and logs no event. Its journal row completes `NativeStored`, or
`Rejected` when the introduction fails. The row format is in
[The recording format of a protocol-6 run](protocol-6-recording-format.md#the-operation-journal-version-4-item-23).

### Who pays

| Caller | Charged moves | Payer | Reply when the payer cannot pay |
| --- | --- | --- | --- |
| REV wallet natives (`native::handle_metered`) | `transfer`, `fundGrant`, `drawGrant`, `returnGrant`, `spendCompute`, `fund`, `refuse` | The region of the reply of the call (`SpaceStoreMeter::for_call`) | `refused_reply` |
| The hook native | `replaceHook`, in the close only (C2-5) | The region of the reply of the call | `refused_reply` |
| Bond natives (`bond::handle_metered`) | `bond`, `delegate` | The region of the reply of the call | `refused_reply` |
| Stack payments (`pay_stacks_from`) | Every payment (round 3, F8) | The region of the term (`SpaceStoreMeter::new`) | The payment fails, and it moves nothing. |
| Mints (`mint_stacks`) | Every mint of a token other than REV (C2-7) | The region of the term | The mint fails, and it mints nothing. |
| Admin natives of `rho:rev:bondAdmin` and genesis | None (C2-9) | none | none |
| Settlement | None: its deploys ran under Unit | none | none |

For a call, the payer is the authority of the reply of the call. The reducer
resolves it with `seal_introduction_authority`, from the seal and the random
state of the message, when the call first pays. A stack payment passes its
random state into `eval_cost_stack`. Outside the close, a dry run that refuses
pays nothing, and the live move gives its own reply. `replaceHook` pays only
in the close. Outside the close, a gated run refuses it before it writes.

Inside a firing scope, a store charge that the scope rejects fails a stack
payment or a mint with `FiringExhausted`, before it moves anything. The firing
scope is the subject of
[The declared limit of a firing](firing-declared-limit.md).

### The pre-state of a journal-closed move (F9)

With the journal open, the overlay reads the live cells of the run. With the
journal closed, as in the close, it reads the pre-state of the close, and the
overlay holds this move alone. In play the pre-state is the history of the hot
store at the root of its last reset (`HotStorePreState`). In replay it is the
history at the root of the session (`SessionPreState`, `history_data`).

Before this rule, the charge read the live cells. Two owners then swapped 135
and 136 bytes between play and replay, because the order of the moves
differed. Under F9, the charge of a move in the close does not depend on the
other moves of the close. The Rocq result `close_charge_is_order_free` in
[`NativeCellStorage.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeCellStorage.v)
proves that the charges are the same for every order of the moves.

## Replay of the native cells (item 24)

Native replay keeps the replay environment of the branch, which follows the
recorded decisions. A cell view of the store of the session serves every
caller inside an evaluation. The callers are the REV natives,
`pay_stacks_from` and `mint_stacks`. They reach the cells through
`ExecutionBackend::cells`. In play the default wraps the hot store
(`HotStoreCells`). In replay the backend gives `SessionCells`.

Greg's pooled replay runtime is not part of the merge. It executes the block
again, so it does not follow the recorded decisions under racing evaluation
(DR-132).

### One cell operation

`NativeReplaySession` in
[`cells.rs`](../../../../rspace++/src/rspace/replay_rspace/native_session/cells.rs)
gives the cell API: `cell_data`, `put_cell`, `remove_cell` and `changes`, and
`history_data` for the pre-state. The first three run through one function:

```text
⟨One cell operation of native replay⟩ ≡
function WITH_CELL(channel, operation)
    take the shared side of the session gate, with no wait
    if a session boundary holds the gate: fail       ▹ a boundary in progress
    fail unless the session is open
    entry ← the data entry of channel, warmed from history at its first read
    return operation(entry)
    on any error: make the session invalid
```

When two readers race on a first read, the first entry stays (V1). Every
error of the view makes the session invalid. `changes` takes the exclusive
side of the gate. It gives the entries that a write changed since the session
began, in digest order, for the merge of the replayed run.

### Errors inside a native

`SessionCells` in
[`execution.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/checked_operations/trace/replay/session/execution.rs)
adapts the session to the cell store of the natives. A read on an invalid
session gives no data, and a failed write leaves the session invalid. The
native acts on the empty read until its next session operation fails. That
failure is `Differs` (V2).

No task outlives its evaluation (V3). The evaluation drains its dispatch
scope until no task is left, which includes the tasks that start during the
drain (`drain_dispatch_scope` in
[`reduce.rs`](../../../../rholang/src/rust/interpreter/reduce.rs)). The
session boundaries run only outside an evaluation. So the view, which reads
the session gate with no wait, cannot fail on that read inside an evaluation.
The record names one exception, as an inference: a cancelled drain, because an
aborted task stops only at its next await.

## Differences from Greg's code

- Greg's executor meters surface cells and compute work, record tags 6, 18 and 19. The branch meters neither. It charges the stored bytes of the native cells as produce introductions (items 6 and 18).
- Greg replays a block with a pooled runtime that executes the block again. The branch replays through its native session (item 24).

## Consequences

- A move whose payer cannot pay its stored bytes writes nothing. A native call then replies `refused_reply`, and a stack payment or a mint fails.
- A move that puts back a byte-identical datum pays nothing for it.
- In the close, the charge of a move does not depend on the other moves of the close.

## Verification

The [Verification section of DR-139](../cost-accounting-decision-records.md#dr-139--the-ca-canary-merge-of-2026-11-25-runs-gregs-protocol-6-pipeline-with-the-branchs-cost-accounting)
lists every model, proof and test with its result. In short:

| Part | Model or proof | Tests |
| --- | --- | --- |
| Stored bytes (item 18) | [`NativeCellStorage.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeCellStorage.tla) and [`NativeCellStorage.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeCellStorage.v) | `a_stack_payment_charges_the_produce_introductions_of_its_written_cells`, `a_stack_payment_whose_stored_bytes_the_bound_refuses_writes_nothing`, `an_overdrawn_stack_payment_pays_no_stored_bytes`, `gbigint_cell_bytes_are_monotone_and_subadditive_in_the_amount` |
| Replay of the cells (item 24) | [`NativeCellView.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeCellView.tla) and [`NativeCellView.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeCellView.v) | `pay_stacks_from_replays_in_native_session`, `a_hold_in_the_session_cells_refuses_the_replayed_stack_payment` |

With the rule of S1a, `NativeCellStorage.tla` checks 10,121,592 distinct
states over seven invariants, and each of seven controls refutes its target.
With the rule of F9, it checks 2,971,448 distinct states. There
`ReadStateOverlay` refutes `ReplayMatchesPlay`, `NativeStoredWidthOne` refutes
`TraceCoverage` and `NativeStoreLogsEvent` refutes
`NativeStoreRowsLogNoEvent`. The test of the cell bytes binds the amount
lengths on which `StoredBytesPaid` rests. `NativeCellView.tla` checks 25,646
distinct states, and each of five controls refutes its target.

The TLA+ models rest on the temporal logic of actions
([doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726)). The
Rocq proofs are closed under the global context.

## Code map

| Part | File | Main functions |
| --- | --- | --- |
| Charge decision and payment | [`store_meter.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/store_meter.rs) | `move_charge`, `charge_move`, `CellOverlay`, `SpaceStoreMeter`, `native_store_source`, `refused_reply` |
| REV wallet natives | [`native.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/native.rs) | `handle_metered` |
| Bond natives | [`bond.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/bond.rs) | `handle_metered` |
| Stack payments and mints | [`reduce.rs`](../../../../rholang/src/rust/interpreter/reduce.rs) | `pay_stacks_from`, `mint_stacks`, `drain_dispatch_scope` |
| Cells and pre-state of a backend | [`execution_space.rs`](../../../../rholang/src/rust/interpreter/execution_space.rs) | `cells`, `observe_native_store`, `pre_state_cells` |
| Play observation | [`ispace_impl.rs`](../../../../rspace++/src/rspace/rspace/ispace_impl.rs) | `observe_native_store` |
| Session cell API | [`cells.rs`](../../../../rspace++/src/rspace/replay_rspace/native_session/cells.rs) | `with_cell`, `cell_data`, `history_data`, `put_cell`, `remove_cell`, `changes` |
| Session cells of replay | [`execution.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime/checked_operations/trace/replay/session/execution.rs) | `SessionCells`, `SessionPreState` |

## References

1. Knuth DE. Literate programming. *The Computer Journal* 27(2):97-111,
   1984. [doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97).
2. Lamport L. The temporal logic of actions. *ACM Transactions on
   Programming Languages and Systems* 16(3):872-923, 1994.
   [doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726).
