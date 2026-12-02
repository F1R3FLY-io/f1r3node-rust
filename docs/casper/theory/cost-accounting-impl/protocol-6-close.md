# The close of a protocol-6 block

**Status.** Implemented in step 5 of the `ca-canary` merge of 2026-11-25.
[DR-139](../cost-accounting-decision-records.md#dr-139--the-ca-canary-merge-of-2026-11-25-runs-gregs-protocol-6-pipeline-with-the-branchs-cost-accounting)
records the decision, items 15, 16, 17, 19, 20 and 26. Where this page and the
record differ, the record governs.

**Scope.** This page describes the close of a protocol-6 block as the code is
now. It covers the close holds, the close budgets, the metered moves of the
close, the close order, the close phlo and a failed close. The firings that
the close sets off are the subject of
[The declared limit of a firing](firing-declared-limit.md#firings-that-the-close-sets-off-item-10).
The stored-byte charge of a REV move is the subject of
[The native REV cells under the meter](protocol-6-native-rev-cells.md).

**Sources.** Lines 413 and 448 of the F1R3Lang cost-accounting paper (see
[References](#references)) and Greg's decision 119.
[The execution meter of protocol 6](protocol-6-execution-meter.md) describes
the runs and the settlement that come before the close.

## Why the close has its own rules

The close is the system deploy that runs after settlement. It runs
`closeBlock` of PoSV6: the pending bonds, then the delegation queue, then the
work of the epoch. Stored code that the close fires can call the REV natives.
Three problems follow:

1. Stored code can move REV out of a wallet during the close. The close holds keep the close budget of each wallet in place.
2. An owner pays for its stored code in the close too. The close budgets check each owner charge.
3. The steps of the close race, as all evaluation does. The close order lets replay follow play.

The paper states that the close is recorded, not charged (F:448, decision
119). So the close draws nothing from any wallet. It checks each owner charge
against a budget, and the block record keeps the firings of the close with
their charges. The record also keeps the phlo of the work of the close, and
nothing charges that phlo yet.

## Terms

| Term | Meaning |
| --- | --- |
| Close | The system deploy that closes a block (`CloseBlockDeploy`). It runs from the state after settlement. |
| Pre-state of the close | The state after settlement, which the close starts from. The record calls it closePre. |
| Reservation | The commitments of the block that a wallet holds. A move out of the wallet keeps them. |
| Close hold | The amount of a wallet that a move in the close must keep, besides the reservation. |
| Close budget | The amount against which the close checks each owner charge of one owner. |
| Journal-closed move | A move that writes its cells at once. Every move of the close is journal-closed. |
| Metered move | A move whose meter is on. It pays for the bytes that it stores. |
| Dry run | A run of a move on an overlay of the pre-state of the close. It writes nothing and takes no turn. |
| Close step | One critical section of a REV native on one channel of the close. |
| Close order | The order of the steps of each channel in play: block tag 23. |
| Close turns | The recorded order that replay follows. |
| Close phlo | The phlo of the work of the close that no owner pays: block tag 20. |

## Symbols

| Symbol | Meaning |
| --- | --- |
| $`R`$ | The pre-state root of the block. |
| $`W`$ | A wallet. |
| $`\mathit{free}_{R}(W)`$ | The balance of $`W`$ at $`R`$ less the commitments of the block, floored at 0. |
| $`\mathit{room}(W)`$ | The close room of $`W`$ from the merge: what stays of $`\mathit{free}_{R}(W)`$ after the owner draws and the kept moves. |
| $`\mathit{res}(W)`$ | The reservation that $`W`$ holds. |
| $`\mathit{hold}(W)`$ | The close hold of $`W`$. |
| $`\mathit{kept}(W)`$ | The amount that a move out of $`W`$ keeps. |
| $`r`$ | The random state of one call of a native. |
| $`\lvert r \rvert`$ | The length of $`r`$, in bytes. |
| $`i`$ | The index of a step within its call, from 0. |
| $`\Vert`$ | Concatenation of byte strings. |
| $`c_{1}, \dots, c_{m}`$ | The owner charges that the close makes, in the order of one evaluation. |
| $`\kappa`$ | The close phlo. |

## Overview

The close runs inside `execute_prior` in
[`executor.rs`](../../../../casper/src/rust/v6/executor.rs), after
settlement. The pseudocode is literate, after Knuth
([doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97)).

```text
⟨Close a block⟩ ≡
function CLOSE(R, executed, block)
    order ← a new CloseOrder
    policy ← METER_POLICY(R)                                ▹ close_gate
    if policy = ⊥: meter ← ⊥                                ▹ D7: the close runs unmetered
    else
        purses ← the purses of the block at R, with the commitment table of the gate
        budgets ← CloseBudgets(executed.close_room, purses) with CloseHandle::Play(order)
        meter ← CloseMeter(policy, budgets)
    run the close deploy from executed.settled_root
        ⟨Evaluate the close under its meter⟩
    an untraced error of the close stops the block on this node
    if order holds a violation: stop the block               ▹ a BugFoundError
    entries ← the lists of order; firings ← the firings that meter keeps
    if a system deploy of the close failed with a traced failure
        return the void record (d): post root R, no κ, the failed deploy, entries, firings
    return the record: post root, κ in tag 20, firings in tag 22, entries in tag 23

⟨Evaluate the close under its meter⟩ ≡
    the payer is Unit                                       ▹ set_system_payer
    config ← the owner-only config of meter, with no client lane
    evaluated ← EVALUATE(the close, config)                 ▹ evaluate_with_native_phlo
    keep the firings of the close in meter                  ▹ also when evaluated fails
    return the read error of the pre-state funding, if any  ▹ PreStateFundingRead
    return the error of evaluated, if any
    κ ← CLOSE_PHLO(the close observation)                   ▹ end_close_observation
```

The sections below describe the holds and the budgets, the moves, the order,
the phlo and a failed close, in that order.

## Close holds (item 17)

When the close starts, each wallet is held at its whole close budget
(`CloseBudgets`). The budget starts from $`\mathit{free}_{R}(W)`$, the free
balance of $`W`$ at the pre-state root. The draws of the runs and the kept
moves come off it. `close_hold` in
[`meter.rs`](../../../../casper/src/rust/v6/meter.rs) gives

```math
\mathit{hold}(W) = \begin{cases} \mathit{room}(W) & \text{when the close room lists } W, \\ \mathit{free}_{R}(W) & \text{otherwise.} \end{cases}
```

A user native moves REV out of $`W`$ only above the larger of the
reservation and the hold. `kept` in
[`close_hold.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/close_hold.rs)
gives

```math
\mathit{kept}(W) = \begin{cases} \max\bigl(\mathit{res}(W),\, \mathit{hold}(W)\bigr) & \text{in the close,} \\ \mathit{res}(W) & \text{outside the close.} \end{cases}
```

The hold is a source in the runtime configuration of the close, not a stored
cell, so it writes nothing. It reads the pre-state of the close without a turn
(`turn_free`). The escrow natives of the system do not read it. They are the
`release` and `slash` of `rho:rev:bondAdmin` and the delegation escrows. An
escrow owns no seal.

- The journal-closed path of the user bond native keeps the hold. Before step 5, it kept zero.
- `pay_stacks_from` keeps $`\mathit{kept}(W)`$ in the close (round 3, F2). Before, a stack payment passed the hold.
- The hold of a wallet does not change during the close. The close budget of its owner has the same value.

Round 1 designed the hold for draws of the close. It first held each draw as
it was made, and the model refuted that rule: a move before a draw left the
draw short. In the model `WalletOutflowAdmission`, `CloseHoldsAsMade` refutes
`CloseNeverShort`. The Rocq result `upfront_close_never_short` proves the
adopted rule, which holds each wallet at its whole budget from the start.
Since item 20, the close draws nothing. The hold now keeps in place the REV
against which the close checks the owner charges.

A read error of a hold is a fault of this node, never a reply to the caller
(C2-8). `CloseBudgets` notes the fault on the close binding and answers 0. The
runtime then checks the binding after the evaluation and fails the block with
`PreStateFundingRead`. The engine retries such a block. The test
`a_close_hold_read_error_is_a_fault_not_a_reply` checks this.

## Close budgets (item 20)

The close checks each owner charge alone against the close budget of its
owner. It draws nothing within the close (F:448). The budget is the close hold
(`CloseHolds::hold`), which stays constant over the close (R-11).

The close binding (`close_binding`) lists no owner purse. Its owner table is
empty with room 0, and it has no client lane. Its close budgets come from
`CloseHoldSource`, which answers the close hold of the owner of each purse.
The binding keeps the first budget that it reads for each custody
(`OwnerFundingBinding::close_budget`). `close_check` tests a charge against
these budgets with `allocate_parts`, with no room and no note.

A refused charge replies with `refused_reply`, writes nothing and takes its
turn. The rule needs no record field and adds no limit.

**Lemma 1 (close charges are free of order).** Assume that no read of a close
budget fails. Let one evaluation of the close make the owner charges
$`c_{1}, \dots, c_{m}`$. Then the verdict of the close on each charge
$`c_{j}`$ is the same in every order of the charges.

*Proof.*

1. The close budget of a purse is the close hold of its owner. The formula of $`\mathit{hold}`$ reads only the close room, $`R`$ and the commitment table.
2. The close changes none of these three inputs. So every read of a budget gives the same value, whenever the read occurs.
3. `close_check` draws nothing, and it changes no budget. So no charge changes the budgets that a later charge sees.
4. By steps 2 and 3, the verdict on $`c_{j}`$ depends only on $`c_{j}`$ and on fixed budgets. The charges before $`c_{j}`$ and their order do not enter it.

$`\blacksquare`$

A failed read is a fault of this node, and the block stops before it has a
record ([close holds](#close-holds-item-17)). So the assumption of Lemma 1
holds for every close that a record holds. For a charge of one owner, the
test compares the charge with the close budget of that owner.

The invariant `CloseVerdictOrderFree` of the TLA+ model `NativeCloseOrder`
checks the same rule in model 6.5, with close budgets 0, 100 and 1000. Until this rule, the close owner table was empty with room 0 (D9). So
the close refused every priced owner charge then. The tests
`the_close_budget_of_an_owner_is_its_close_hold` and
`continuations_of_one_owner_fired_in_the_close_fire_in_either_order_and_draw_nothing`
check the rule.

## Metered moves in the close (item 19)

A metered move of the close first runs dry on the pre-state of the close
(rule A). If the dry run refuses, the call replies with the reply of its dry
run. It takes no step, writes nothing and pays nothing. Otherwise its first
accepted write pays the stored bytes of the dry run, inside the step of that
write. The stored-byte charge itself is in
[The native REV cells under the meter](protocol-6-native-rev-cells.md#the-stored-bytes-of-a-move-item-18).

The metered moves are `transfer`, `fundGrant`, `drawGrant`, `returnGrant`,
`spendCompute`, `fund`, `refuse`, `bond` and `replaceHook`. `replaceHook`
writes a datum of any size, so it pays its stored bytes (C2-5).

```text
⟨Run one metered move in the close⟩ ≡
function METERED_CLOSE_MOVE(call, move)
    charge ← MOVE_CHARGE(move)          ▹ a dry run on the pre-state of the close, no turn
    if charge = Refused(reply): return reply          ▹ no step, no write, no charge
    pending ← the written datums when charge = Due(written), else ⊥ for Free
    for each step of the move, in the order of the native  ▹ CloseSteps
        id ← the next step id of call                   ▹ CloseCall::open
        wait for the turn of id                         ▹ the gate in play, the cursor in replay
        if the step writes, pending ≠ ⊥, and the write accepts on an overlay of the live cells
            charge pending to the payer, with no turn   ▹ checked alone against the close budget
            if the charge is refused: settle id; return refused_reply
            pending ← ⊥
        run the step; settle id                         ▹ append id, or advance the cursor
    if the call succeeded and pending ≠ ⊥: BugFoundError  ▹ paid: an unpaid write
```

The charge applies at the first accepted write of any kind, not only at a
spend. A write that refuses pays nothing and keeps the charge for the next
write. The end-of-call check `paid` makes an accepted write with a pending
charge a `BugFoundError` (C2-6). Inside its step, no other step of the close
changes the channel of the write. So the write accepts exactly when its probe
on the overlay accepts. The storage claim of the close is per channel (C2-3).

- A refused stack payment or mint fails the close, and the block is void (C2-7, F:413).
- The close runs path B, with the close handle (C2-4).
- A guard in `handle_metered` makes close holds with no close call a `BugFoundError`.
- A call whose meter is off keeps live acceptance. The merge does not adopt rule A3, so unit contexts keep live acceptance too.
- The close tests use a meter that refuses charges, so they exercise both refusals (C2-10).

Rule A closes a gap. Before rule A, some metered calls failed their dry run on
the pre-state of the close and succeeded in their live run. Such a call wrote
cells and paid no stored bytes. The negative control
`nc_live_only_acceptance_leaves_unpaid_bytes` shows that gap.

The arbitration did not adopt its options b1, b2 and c. It also did not adopt a void when the
dry run and the live run disagree. Last, it did not adopt a dry run that
includes the earlier moves of the close.

## The close order (item 26)

![Sequence diagram of the close order in play and in replay. In play, a native call of the close opens a step on a channel and takes the gate of the channel. At the end of the step, play appends the step id to the list of the channel, which block tag 23 records. A metered move first runs dry and takes no turn. In replay, each step waits until the cursor of its channel names its id. A replay in which every live task waits for a turn stalls, and a stall differs from the record.](../diagrams/protocol-6-close-order.svg)

*Figure 1. The close order of the REV natives. Source:
[`../diagrams/protocol-6-close-order.puml`](../diagrams/protocol-6-close-order.puml).
Render it with `./render.sh protocol-6-close-order.puml` in
`docs/casper/theory/diagrams/`.*

The journal-closed cell steps of the close run in one order, which the record
holds in tag 23. Replay follows that order with a sequential async step driver
(R3-1). The order covers every REV native, the funders stripe and the hook
channel. Before the close order, the outcomes of two journal-closed moves that
overdraw one wallet depended on their order (`CloseOutcomesMatch`).

### Steps and their ids

A `CloseCall` handle carries each call of a native in the close, with a marker
for the dry run (R3-7). It takes its random state $`r`$ from the evaluating
term or from the contract call (`CloseCall::for_close`). The id of the step
with index $`i`$ is

```math
\mathrm{step\_id}(r, i) = \mathrm{Blake2b256}\bigl(\texttt{f1r3node:close-step:v1} \,\Vert\, \mathrm{varint}(\lvert r \rvert) \,\Vert\, r \,\Vert\, \mathrm{varint}(i)\bigr).
```

Blake2b256 is BLAKE2b with a 256-bit output
([doi:10.17487/RFC7693](https://doi.org/10.17487/RFC7693)). The varint is the
protobuf varint, and the index has no bound (L4). A stack payment takes one
step plus two for each payee. So a payment to 150 payees takes 301 steps,
each with its own id (`step_index_beyond_255`).

### One step in play and in replay

`CloseOrder` in
[`close_order.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/close_order.rs)
keeps one list of step ids for each channel. It has 256 gates, and the gate
of a channel is its first byte modulo 256. A step holds the gate of its channel
for its whole length. So a charged write stays one step across the wait for
its charge.

```text
⟨Take one close step⟩ ≡
function TAKE(call, channel, operation)
    id ← STEP_ID(call.r, call.next); call.next ← call.next + 1   ▹ CloseCall::open
    if call runs in play
        lock the gate of channel                  ▹ gate number channel[0] mod 256
        value ← operation()
        append id to the list of channel          ▹ CloseCall::settle
        unlock the gate
    else                                          ▹ replay
        wait until the cursor of channel names id ▹ CloseTurns::wait
        value ← operation()
        advance the cursor of channel             ▹ a cursor that names another id: Violation
    return value
```

The pseudocode follows `CloseSteps::take` in
[`close_steps.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/close_steps.rs).
A step that opens while another step of its call is open is a violation.

The entries of tag 23 are the channels in strictly ascending order, each with
a non-empty list of 32-byte ids. A broken invariant of the order, such as a
stripe taken with a close handle and no step, is a violation. A violation is a
`BugFoundError`, and play fails the block. The dry run of a move and the reads
of the pre-state take no turn (`turn_free`).

### The turns of replay

`CloseTurns::from_entries` reads tag 23. It requires strictly ascending
channels, non-empty lists and 32-byte ids, and it sets no count bound. Each
step waits until the cursor of its channel names its id (`CloseTurns::wait`).
A waiting step parks and holds no worker.

The turns keep a progress word of 64 bits, after the protocol of native
replay. Let $`P`$ be the parked tasks, $`V`$ the live tasks, and $`S`$ and
$`Z`$ the flags of a stall and of a closed replay. Then

```math
\mathit{word} = P + 2^{31} V + 2^{62} S + 2^{63} Z, \qquad \mathit{stalls} \iff S = 0 \wedge Z = 0 \wedge V > 0 \wedge P = V .
```

When every live task of the close waits for a turn, the replay stalls with
`Stalled`. The check uses `armed_progress`, which arms the turns of the close
as the progress of the evaluation (R-8). A stalled close replay is a mismatch
of the close order. It never satisfies `close_failed`, so it cannot pass as a
failed close.

| Error of the close order | Raised by | Meaning |
| --- | --- | --- |
| `UnsortedChannels`, `EmptyList`, `IdLength` | `CloseTurns::from_entries` | Tag 23 does not decode. |
| `Stalled` | `CloseTurns::wait` | Every live task of the replay waits for a turn. |
| `Uncounted` | `CloseTurns::wait` | A step runs outside the counted tasks of the replay. |
| `Unconsumed` | `CloseTurns::outcome` | After the close, a list of tag 23 has steps that no step took. |
| `Violation` | Play and replay | A broken invariant, such as a step that takes a turn that the cursor of its channel does not name. |

Inside a call, `Violation` becomes a `BugFoundError`, and every other error
becomes a `ReduceError`. In play, a violation stops the block. In replay, an
error of the turns makes the record differ, unless the close itself failed
with an availability error. The engine then retries the block.

## The close meter and the close phlo (item 16)

The close runs its own work as Unit, with no client lane. `CloseMeter` gives
its configuration in the owner-only mode of the branch meter
(`close_config`). The runtime evaluates the close with
`evaluate_with_native_phlo`. It then keeps the firings of the close and checks
the pre-state funding. Last, it ends the observation window of the close
(`end_close_observation`).

The observation counts a row only when no region of the row has an owner,
whatever its price. This matches Greg's `cells[None]` and `work[None]`. Let
$`q_{d}`$ be the quantity of the dimension $`d`$ in the window and
$`\omega_{d}`$ the class weight of $`d`$ in the genesis schedule. `close_phlo`
gives

```math
\kappa = \sum_{d \,\in\, \{\mathrm{Compute},\, \mathrm{Introduction},\, \mathrm{Transfer},\, \mathrm{Trace}\}} \omega_{d} \cdot q_{d} .
```

The quantity of Compute is the COMM count. The other three are the
introduction, transfer and trace bytes. The sum saturates at the largest
`u64`. The record keeps $`\kappa`$ in tag 20, and nothing charges it yet
(F:448). A state with no genesis policy runs the close without a meter (D7).
The test `the_close_phlo_counts_the_closes_own_work_and_no_user_work` checks
the window.

The tests bound the close phlo with the helper `close_bound` of
[`close_bound_spec.rs`](../../../../casper/tests/v6/close_bound_spec.rs). The
record gives a fit of the close cost of $`N`$ delegation entries (D-JP-3):

```math
364358 + 47810\,N + 2726.86\,N^{2} \ \text{phlo},
```

with residuals of at most 16 phlo. The measured costs of 1, 10 and 40 entries
are 414,900, 1,115,136 and 6,639,725 phlo.

The calibration of 2026-11-30 sets the pins again from the measured costs:

- `close_bound(b)` is $`225014 + 13000\,b`$ for $`b`$ bonded validators
  (D-JP-2). The base is the measured 238,014 at one validator and an epoch
  length of 1, less 13,000. The rate stays, because every measured slope is
  below it. The pin at one validator and an epoch length of 1 has no slack,
  so any added close phlo fails it.
- `delegation_close_bound(N)` is $`364363 + 47810\,N + 2727\,N^{2}`$
  (D-JP-3). It is the fit above with the coefficients rounded up. Its
  constant is the smallest that puts none of the measurements for 1, 10,
  20, 30 and 40 entries above the bound. The delegation test uses
  `delegation_close_bound(1)`, which is 414,900.

## A failed close (items 15 and 26)

A close deploy that fails with a platform failure of a system deploy
(`SystemRuntimeError`) is traced. The runtime records it as a failed system
deploy whose message starts with `CLOSE_FAILED_PREFIX`. The runtime runs no
later system deploy. `traced_close_failure` finds such a deploy, and the block is void for
reason (d) (`CloseFailed`). The block is void, not rejected (F:413). The
record of (d) has these parts:

- The post root is the pre root, and the record has no close phlo.
- The record keeps the entries of the runs, the gate and the settlement.
- It holds the one failed system deploy, the close order and the firings of the close.

A refused stack payment or mint is such a failure (C2-7). Any other error of
the close is untraced, and it stops the block on this node (item 15). A read
error of a close hold is one of them: a fault, which the engine retries.

```text
⟨Replay the close⟩ ≡
function REPLAY_CLOSE(record, replayed)
    turns ← CloseTurns::from_entries(tag 23)            ▹ differ if it does not decode
    result ← the replay of the close from replayed.settled_root, with the
             recorded system deploys, under CloseHandle::Replay(turns)
    if result is not an availability error: differ if the turns hold an error
    if the record is void (d)
        if result is a failed close: post ← R           ▹ close_failed
        else if result is another error: return it
        else differ                                     ▹ the record is void, and the close runs
    else post ← the root of result, or its error
    differ unless post, κ (0 for a (d) record) and the close firings equal the record
```

A failed close of the record replays through `replay_failed_close` in
[`replay_runtime.rs`](../../../../casper/src/rust/rholang/replay_runtime.rs).
The replay of the close must fail too, with the same message, and it must
consume its recorded trace. A failed close is a failure of kind
`UnexpectedSystemErrors` or `ConsumeFailed` (`close_failed`). The caller
classifies a returned error: an availability error is a fault, and every other
error is a difference.

The tests `a_phantom_close_step_in_the_record_differs_without_a_hang`,
`a_cyclic_close_order_of_real_steps_differs_without_a_hang` and
`close_stall_with_a_claimed_close_failure_differs` check the replay. A user
run records no close order (`user_run_records_no_close_order`).

## Consequences

- The close refuses a move that fits only after another effect of the close. The reply of the move is its reply at the start of the close.
- Such a move can succeed in a later block. Runs already check each move against the balance before the run (F:354).
- An owner pays the stored bytes of its moves in the close, up to its close budget. The close draws nothing from it.
- The close never answers a delegation caller. PoSV6 records each outcome, and `getDelegationOutcome` reads it.

## Verification

The [Verification section of DR-139](../cost-accounting-decision-records.md#dr-139--the-ca-canary-merge-of-2026-11-25-runs-gregs-protocol-6-pipeline-with-the-branchs-cost-accounting)
lists every model, proof and test with its result. In short:

| Part | Model or proof | Tests |
| --- | --- | --- |
| Close holds (item 17) | [`WalletOutflowAdmission.tla`](../../../../formal/tlaplus/cost_accounted_rho/WalletOutflowAdmission.tla) and [`WalletOutflowAdmission.v`](../../../../formal/rocq/cost_accounted_rho/theories/WalletOutflowAdmission.v) | `a_close_hold_read_error_is_a_fault_not_a_reply` |
| Close budgets (item 20) | `CloseVerdictOrderFree` in [`NativeCloseOrder.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeCloseOrder.tla) | `the_close_budget_of_an_owner_is_its_close_hold` |
| Rule A (item 19) | `MeteredWriteIsPaid` and `ChannelBytesPaid` in [`NativeCloseOrder.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeCloseOrder.tla), `metered_write_is_paid` in [`NativeCloseOrder.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeCloseOrder.v), and `nc_live_only_acceptance_leaves_unpaid_bytes` in [`NativeCellStorage.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeCellStorage.v) | `a_refused_close_charge_writes_nothing_and_takes_its_turn`, `an_unmetered_close_move_keeps_live_acceptance` |
| Close order (item 26) | [`NativeCloseOrder.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeCloseOrder.tla) and [`NativeCloseOrder.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeCloseOrder.v) | `an_honest_close_order_replays_through_the_reducer`, `a_cyclic_close_order_stalls_through_the_reducer`, `step_index_beyond_255` |
| Close phlo (item 16) | `CloseOutcomesMatch` (the record's $`\kappa`$) in [`NativeCloseOrder.tla`](../../../../formal/tlaplus/cost_accounted_rho/NativeCloseOrder.tla) and `honest_close_record_replays` in [`NativeCloseOrder.v`](../../../../formal/rocq/cost_accounted_rho/theories/NativeCloseOrder.v) | `the_close_phlo_counts_the_closes_own_work_and_no_user_work` |

The 40 tests of
[`close_tests.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/close_tests.rs)
pass. Among them are `a_close_mint_pays_its_stored_bytes` and
`a_stack_payment_pays_its_stored_bytes_in_the_close`. The TLA+ models rest on
the temporal logic of actions
([doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726)). The
Rocq proofs are closed under the global context.

## Code map

| Part | File | Main functions |
| --- | --- | --- |
| Close gate and void (d) | [`executor.rs`](../../../../casper/src/rust/v6/executor.rs) | `execute_prior`, `close_gate`, `traced_close_failure`, `replay_record`, `close_failed` |
| Close budgets, holds and phlo | [`meter.rs`](../../../../casper/src/rust/v6/meter.rs) | `CloseBudgets`, `close_hold`, `CloseHoldSource`, `CloseMeter`, `close_binding`, `close_config`, `close_phlo` |
| Close budget check | [`owner_funding.rs`](../../../../rholang/src/rust/interpreter/accounting/owner_funding.rs) | `CloseOwnerBudgets`, `OwnerFundingBinding::close_budget`, `close_check` |
| Evaluation of the close and the traced failure | [`runtime.rs`](../../../../casper/src/rust/rholang/runtime.rs) | `evaluate_system_source`, `play_system_deploy`, `CLOSE_FAILED_PREFIX` |
| Replay of a failed close | [`replay_runtime.rs`](../../../../casper/src/rust/rholang/replay_runtime.rs) | `replay_block_system_deploy`, `replay_failed_close` |
| Hold of a move | [`close_hold.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/close_hold.rs) | `CloseHolds`, `kept` |
| Close order and turns | [`close_order.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/close_order.rs) | `step_id`, `CloseOrder`, `CloseTurns`, `CloseCall`, `turn_free` |
| Step driver and charged writes | [`close_steps.rs`](../../../../rholang/src/rust/interpreter/accounting/rev_stack/close_steps.rs) | `CloseSteps`, `paid`, `pay_stacks_in_close`, `mint_in_close` |
| Close observation | [`native_runtime.rs`](../../../../rholang/src/rust/interpreter/accounting/native_runtime.rs) | `CloseObservation`, `RuntimeBudget::end_close_observation` |
| Native phlo evaluation | [`rho_runtime.rs`](../../../../rholang/src/rust/interpreter/rho_runtime.rs) | `evaluate_with_native_phlo` |

## References

The F1R3Lang cost-accounting paper is in another repository:

| Field | Value |
| --- | --- |
| Repository | `F1R3FLY-io/publications` |
| Revision | `003fd75d8` (2026-11-06) |
| Path | `cost-accounting/f1r3lang-cost-accounting/f1r3lang-cost-accounting.tex` |
| URL | <https://github.com/F1R3FLY-io/publications/blob/main/cost-accounting/f1r3lang-cost-accounting/f1r3lang-cost-accounting.tex> |
| Lines that this page cites | 354, 413 and 448 |

1. Knuth DE. Literate programming. *The Computer Journal* 27(2):97-111,
   1984. [doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97).
2. Lamport L. The temporal logic of actions. *ACM Transactions on
   Programming Languages and Systems* 16(3):872-923, 1994.
   [doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726).
3. Saarinen M-J (editor), Aumasson J-P. The BLAKE2 cryptographic hash
   and message authentication code (MAC). RFC 7693, 2015.
   [doi:10.17487/RFC7693](https://doi.org/10.17487/RFC7693).
