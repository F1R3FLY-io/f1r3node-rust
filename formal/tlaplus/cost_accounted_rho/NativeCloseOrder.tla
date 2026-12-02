-------------------------- MODULE NativeCloseOrder --------------------------
(***************************************************************************)
(* Model 6.4 of the recording-format design of the ca-canary merge of      *)
(* 2026-11-25 (DR-139): the order of the journal-closed cell steps in the  *)
(* close (revision 2, section 7, design O2 with C1-C3 and refinements 1    *)
(* and 2; the third review, R3-1 and R3-7). Model 6.5 adds the stored      *)
(* bytes of the metered moves of the close: decisions C2-1 to C2-7 of the  *)
(* case 2 arbitration record of 2026-11-28 (Rule A, the close budget, the  *)
(* charge at the first accepted write, and the failed close of a refused   *)
(* mint or stack payment).                                                 *)
(*                                                                         *)
(* Fix F-1 of the ca-canary merge of 2026-11-30 (DR-139; the close-failure *)
(* check of lane DOC) adds the close's cost (kappa, tag 20 of the record)  *)
(* to the record and to the close step of replay. The runtime writes the   *)
(* measure of the close before eval_system_deploy checks the errors, so a  *)
(* failed close leaves its partial measure in the gate's cell. A record    *)
(* that claims a failed close carries kappa = 0. Replay takes kappa = 0    *)
(* for an accepted failed close (FX-20 D1). The close step of the block    *)
(* report (report_record_close) makes the same comparisons as the close    *)
(* step of replay_record, so the model binds both.                         *)
(*                                                                         *)
(* It extends the close of NativeCellStorage that found Q7 (lane K, open   *)
(* question 7) from moves to steps. A step is one critical section on one  *)
(* channel: a wallet step under RevStacks::lock (deposit, balance, or a    *)
(* spend with its remainder rewrite; rev_stack ops.rs), a funders step     *)
(* under the funders stripe (share, credit, refuse; funders.rs) or a hook  *)
(* step under the hook stripe (the write of replace_rev_hook, the read of  *)
(* rev_hook in seal_authorizes; hooks.rs). Each REV native of the close is *)
(* a task that one sequential driver runs in both roles (R3-1). Each step  *)
(* is a kind and a channel. The channel comes from the arguments. An       *)
(* amount can come from an earlier step: refuse reads funders::share and   *)
(* then transfers that share (native.rs, the "refuse" arm).                *)
(*                                                                         *)
(* Play. The tasks interleave freely. A step takes the next index from its *)
(* call context (CloseCall; R3-7) and appends the id <<task, index>> to    *)
(* its channel's list in CloseOrder inside its stripe. The id abstracts    *)
(* H(random_state, index); distinct tasks have distinct random states.     *)
(*                                                                         *)
(* Handle (R3-7). The call context carries a handle to CloseOrder (play)   *)
(* or CloseTurns (replay), and the handle marks the close. A stripe taken  *)
(* with a close handle and no step is an internal invariant violation; the *)
(* failing configurations CloseOrderDropped, SourceWalletOnly and          *)
(* MoveRevOnly take such stripes. Casper's own RevStacks users run with no *)
(* handle, outside the tasks of the close, and are not modeled. The call   *)
(* context wraps the whole stack branch, mint_stacks included, so the      *)
(* mint's deposit in the stackMint trace takes its turn.                   *)
(*                                                                         *)
(* Record. The record is honest (the lists of play) or forged: a phantom   *)
(* id at the front or at the end of a list, or, for the both-ways trace,   *)
(* the cyclic lists of C1 (a: [b2, a1], b: [a2, b1]). A forged record can  *)
(* also claim that the close failed (void reason (d)). The honest record   *)
(* claims a failed close exactly when the close of play failed, and it     *)
(* keeps the lists of play (a failed close keeps tag 23). The record       *)
(* carries the close's cost: 0 when it claims a failed close               *)
(* (with_failed_close; from_proto refuses a void record whose kappa is not *)
(* 0), and the measure of play's close otherwise (with_close_phlo).        *)
(*                                                                         *)
(* Replay. Each step needs a worker of a pool of Workers threads. Before a *)
(* step, its task awaits CloseTurns::wait: the step runs only when its     *)
(* channel's cursor names its id, and then advances the cursor. A task     *)
(* whose turn is not ready parks and releases its worker (C2). A step      *)
(* wakes the task whose turn it makes ready. The progress word (C1;        *)
(* trace/replay/progress.rs check_and_park): the park or the finish that   *)
(* leaves every live task parked declares the stall, and the close step of *)
(* replay_after reports it as a close-order mismatch, which is Differs     *)
(* (refinement 1). At the end, every list must be consumed. Then a claim   *)
(* of a failed close that replay repeats is the void block that            *)
(* close_failed accepts, when the record's kappa is 0, because replay      *)
(* takes kappa = 0 for that close (fix F-1). A claim that replay does not  *)
(* repeat, or a failure that the record does not claim, is Differs.        *)
(* Otherwise the outcomes, the charges and the measured kappa must equal   *)
(* those the record claims.                                                *)
(*                                                                         *)
(* Charges (S1a, F9, T8). The metered natives pay written(call): the puts  *)
(* of the call alone on the pre-state of the close (closePre), less each   *)
(* put identical to a datum that the call removed. They are the writing    *)
(* commands of native::metered_move (transfer, fund, refuse,               *)
(* spendCompute), replaceHook (C2-5), and the mints and stack payments     *)
(* (C2-7, F8). The dry run that computes the charge runs under the dry-run *)
(* marker and takes no turn (refinement 2; R3-7). The charge is applied    *)
(* inside the call's first write step that accepts, of any kind, before    *)
(* the write (C2-6, T8). Release stands for the calls whose meter is off   *)
(* (the unit contexts and the admin natives; C2-9): no dry run refuses it, *)
(* it pays nothing, and it keeps live acceptance (A3 is not adopted).      *)
(*                                                                         *)
(* Rule A (C2-1). A metered call whose dry run on closePre refuses is      *)
(* refused at its first action: its reply is the reply of the dry run      *)
(* ("no"), and it takes no step, no id, no write and no charge, in play    *)
(* and in replay. A metered call whose dry run accepts runs live through   *)
(* its driver, and a live refusal before its first accepted write leaves   *)
(* it uncharged.                                                           *)
(*                                                                         *)
(* Budget (C2-2, R8). The budget of the owner in the close is the constant *)
(* CloseBudget, and the amount of a charge is its bytes. Each charge is    *)
(* checked alone against CloseBudget, and nothing is drawn within the      *)
(* close (option alpha; F:448). CloseBudget = 0 is the close binding of    *)
(* today (D9: an empty owner table with room 0, so every priced charge is  *)
(* refused). A refused charge replies refused_reply() ("refusedCharge"),   *)
(* writes nothing, and its step takes its turn (close_steps.rs             *)
(* charged_spend; close_tests.rs                                           *)
(* a_refused_close_charge_writes_nothing_and_takes_its_turn). The two      *)
(* tasks of a trace have one owner.                                        *)
(*                                                                         *)
(* Failed close (C2-7). A refused mint or stack payment (by Rule A, by a   *)
(* live refusal or by a refused charge) is an error that fails the close,  *)
(* and the block is void (F:413). The other tasks run to their end: the    *)
(* drain of the evaluation awaits every task and collects the errors.      *)
(*                                                                         *)
(* Traces (constant Scenarios; two tasks t1 and t2 in each):               *)
(*   q7          b {1,1}; transfer b->a 1 and b->a 2 (the overdraw).       *)
(*   bothWays    a {1}, b {2}; transfer a->b 1 and b->a 1.                 *)
(*   posRelease  the bond wallet {1,1}; two due releases for one pk,       *)
(*               bond::release 1 and 2 (PoSV6.rhox collectDue and spawn).  *)
(*   stackMint   a mint of kind K deposits 1 to q; a stack payment of kind *)
(*               K from q pays r 1 (balance, spend, deposit). The stack    *)
(*               payment fits only after the mint, so under Rule A the     *)
(*               close fails in every order.                               *)
(*   hookWrite   compute {1}; replaceHook writes the rev hook P;           *)
(*               spendCompute with the seal of P reads the hook, then      *)
(*               spends 1 from compute to a. Under Rule A spendCompute is  *)
(*               refused, and replaceHook pays its hook datum.             *)
(*   refuseFund  a {1}, p {2}, the ledger of p {a: 1}; fund a->p 1; refuse *)
(*               of a's share in p (a funders read, then a spend of that   *)
(*               share, a deposit and funders::refuse).                    *)
(*   fundFund    a {1}, b {1}; fund a->p 1 and fund b->p 1 (N5).           *)
(*   depositThenSpend  a {2}, b {1}; transfer a->b 2 and b->c 3 (the       *)
(*                     second fits only after the first).                  *)
(*   fundThenRefuse  a {2}, p and its ledger empty; fund a->p 1; refuse of *)
(*                   a's share in p (the share exists only after the       *)
(*                   fund).                                                *)
(*   lenCross    a {2}, p {1}, the ledger of p {a: 1}; fund a->p 1; refuse *)
(*               of a's share in p. The payout of the refuse after the     *)
(*               fund and the remainder of the fund after the refuse are   *)
(*               2, longer than the 1 of closePre.                         *)
(*   purseRace   the rev hook Noop; a mint deposits 1 to q, and            *)
(*               replaceHook writes the rev hook: two charges of one owner *)
(*               on two channels. Each call has one step, so a verdict     *)
(*               that differs between the roles changes no turn.           *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   CloseOutcomesMatch     A replay of an honest record that completes    *)
(*                          has play's cells and replies and the record's  *)
(*                          kappa, and is accepted, as a void block when   *)
(*                          the close of play failed.                      *)
(*   ForgedOrderRejected    A forged record is never accepted, and its     *)
(*                          replay never stays with every live task parked *)
(*                          and no stall declared.                         *)
(*   StallIsDiffers         A stall ends as Differs, never as an accepted  *)
(*                          failed close.                                  *)
(*   CloseReplayNoDeadlock  A replay of an honest record never stalls,     *)
(*                          never has every live task parked, and never    *)
(*                          leaves a ready task without a worker while the *)
(*                          workers wait.                                  *)
(*   RefusedMoveUncharged   A call that wrote no cell paid nothing (T8).   *)
(*   FundersLedgerExact     The funders ledger equals the result of its    *)
(*                          operations applied atomically.                 *)
(*   ChargeOrderFree        Every paid charge is the F9 charge, and every  *)
(*                          id in the lists of play names a live step.     *)
(*   MeteredWriteIsPaid     A metered call that wrote has paid its charge. *)
(*   PreAcceptance          A metered call whose dry run on closePre       *)
(*                          refuses takes no step and no id, writes        *)
(*                          nothing, pays nothing, and replies the reply   *)
(*                          of its dry run.                                *)
(*   ChannelBytesPaid       At the end of a close of metered calls that    *)
(*                          does not fail, the bytes on each channel are   *)
(*                          at most its bytes on closePre plus the bytes   *)
(*                          that the paid charges hold on it (A4, C2-3).   *)
(*   CloseVerdictOrderFree  Each verdict on a charge is the verdict of     *)
(*                          option alpha on the F9 charge.                 *)
(*                                                                         *)
(* Failing configurations (constant Defect), each with its target:         *)
(*   CloseOrderDropped   No order is recorded or awaited. It refutes       *)
(*                       CloseOutcomesMatch (q7).                          *)
(*   SourceWalletOnly    Only the spend steps take turns (candidate O1).   *)
(*                       It refutes CloseOutcomesMatch (both ways).        *)
(*   MoveRevOnly         Only the steps of move_rev take turns (C3). It    *)
(*                       refutes CloseOutcomesMatch (the PoS double        *)
(*                       release).                                         *)
(*   UpfrontAmount       refuse reads its share before its turn (R3-1). It *)
(*                       refutes CloseOutcomesMatch (refuseFund).          *)
(*   OrderUnchecked      Replay does not check the ids: it skips an id of  *)
(*                       no pending step and does not require every list   *)
(*                       to be consumed. It refutes ForgedOrderRejected.   *)
(*   NoProgressWord      No stall is ever declared (C1). It refutes        *)
(*                       ForgedOrderRejected (the forged trace hangs).     *)
(*   StallAsCloseFailed  A stall surfaces as an evaluation error, which    *)
(*                       close_failed accepts when the record claims       *)
(*                       CloseFailed. It refutes StallIsDiffers.           *)
(*   UpfrontTurns        A task waits for all of its turns before its      *)
(*                       first step. It refutes CloseReplayNoDeadlock.     *)
(*   BlockingWait        A parked task keeps its worker (C2). It refutes   *)
(*                       CloseReplayNoDeadlock.                            *)
(*   ChargeOutsideStep   The charge is applied before the call's first     *)
(*                       step when the dry run succeeds on closePre, as    *)
(*                       charge_move does before the live call. It refutes *)
(*                       RefusedMoveUncharged.                             *)
(*   UnguardedFunders    A funders write is a read and a write in two      *)
(*                       critical sections, each with its turn. It refutes *)
(*                       FundersLedgerExact.                               *)
(*   LiveCellCharge      The charge is written(call) on the live cells     *)
(*                       (the rule before F9). It refutes ChargeOrderFree. *)
(*   DryRunTakesTurns    The dry run runs without its marker and takes a   *)
(*                       turn at each lock. It refutes ChargeOrderFree.    *)
(*   DryRunFailureLive   A metered call whose dry run on closePre refuses  *)
(*                       runs live and pays nothing (the rule before Rule  *)
(*                       A: move_charge returns Free). It refutes          *)
(*                       MeteredWriteIsPaid and, in a second               *)
(*                       configuration, ChannelBytesPaid                   *)
(*                       (depositThenSpend).                               *)
(*   ClosePurseRace      The budget is drawn within the close: a charge is *)
(*                       checked against CloseBudget less the charges that *)
(*                       the role paid before it. It refutes               *)
(*                       CloseOutcomesMatch (purseRace, CloseBudget =      *)
(*                       100).                                             *)
(*   FailedCloseCostMeasured                                               *)
(*                       Replay compares the measure of an accepted failed *)
(*                       close with the record's kappa = 0, as the merged  *)
(*                       tree did before fix F-1. It refutes               *)
(*                       CloseOutcomesMatch (stackMint, CloseBudget = 0).  *)
(*                                                                         *)
(* The configurations of DryRunFailureLive and of the thirteen defects of  *)
(* model 6.4 set CloseBudget = 1000, which refuses no charge of the        *)
(* traces, so that each isolates its rule. The configuration of            *)
(* FailedCloseCostMeasured sets CloseBudget = 0, the close binding of      *)
(* today. Under Rule A, the close of stackMint fails with each budget.     *)
(*                                                                         *)
(* Abstractions:                                                           *)
(* - The store is a bag of datums, as in NativeCellStorage: a cell is an   *)
(*   amount on its wallet's channel, a funders record is a share on the    *)
(*   ledger channel of p, and the rev hook is 0 (Noop) or 1 (the contract  *)
(*   P). A deposit adds a cell; a spend rewrites the wallet into one       *)
(*   remainder cell (ops.rs spend_keeping, rewrite). Lists compare as      *)
(*   bags. The bytes of a datum are those of NativeCellStorage             *)
(*   (produce_introduction_charge, with the binary length of the amount).  *)
(* - keep = 0 (kept reads only the reservation and the close hold, so it   *)
(*   takes no turn). The authority checks read the genesis authority, a    *)
(*   constant in the close (hooks.rs install_genesis_hooks is its only     *)
(*   writer): replaceHook's quorum check passes and spendCompute's fails,  *)
(*   so spendCompute reads the rev hook.                                   *)
(* - The amount of a charge is its bytes (one unit for each byte), and the *)
(*   tasks of a trace have one owner. Besides 0 and 1000, the positive     *)
(*   budget 100 is checked: it accepts a charge of one datum and refuses a *)
(*   charge of two.                                                        *)
(* - Stripes are per channel; two channels that share a stripe of          *)
(*   WALLET_LOCKS are only serialized more.                                *)
(* - The close's cost that a role measures is one row for each call of the *)
(*   close (MeasuredCloseCost). The close's PoS code makes COMMs under the *)
(*   Unit signature, rows with no owner region (PoSV6.rhox, closeBlock).   *)
(*   Two tests check a close cost above 0 for a close with a meter         *)
(*   (casper/tests/v6/close_charge_spec.rs):                               *)
(*   a_proposer_with_no_funds_closes_its_block_and_reason_a_stays_reserved *)
(*   and the_close_cost_is_recorded_and_nobody_is_charged_for_it. The      *)
(*   model needs only a measure above 0, which one row for each call       *)
(*   gives.                                                                *)
(*                                                                         *)
(* Bound to: rholang/src/rust/interpreter/accounting/rev_stack/ops.rs      *)
(* (deposit, balance, spend_keeping, transfer_keeping, lock), funders.rs   *)
(* (write, share, credit, refuse), hooks.rs (seal_authorizes, rev_hook,    *)
(* replace_rev_hook), native.rs (transfer, fund, refuse, spendCompute,     *)
(* replaceHook, handle_metered, handle_close, metered_move, move_rev),     *)
(* bond.rs (release, admin_handle), close_steps.rs (charged_spend, the     *)
(* refused charge), store_meter.rs (charge_move, move_charge,              *)
(* refused_reply), system_processes.rs (rev_wallet, rev_bond,              *)
(* rev_bond_admin), reduce.rs (eval_cost_stack, pay_stacks_from,           *)
(* mint_stacks, drain_dispatch_scope), PoSV6.rhox (collectDue, spawn,      *)
(* release), casper rholang/runtime.rs (eval_system_deploy: an evaluation  *)
(* error fails the close; evaluate_system_source: the close's cost,        *)
(* written before eval_system_deploy checks the errors), casper            *)
(* v6/meter.rs (close_binding, close_phlo), casper v6/block_record.rs      *)
(* (with_failed_close, with_close_phlo, from_proto), casper v6/executor.rs *)
(* (close_failed; the close steps of replay_record and of                  *)
(* report_record_close, each with the check of the close's cost) and       *)
(* interpreter execution_space.rs (EvaluationProgress).                    *)
(***************************************************************************)
EXTENDS Integers, Sequences, FiniteSets, Bags

CONSTANTS
    Scenarios,    \* the traces to explore, a subset of AllScenarios
    Forgeries,    \* the kinds of record to explore, a subset of AllForgeries
    Workers,      \* the threads of replay's worker pool
    Defect,       \* "None", or the name of one wrong rule (see the header)
    CloseBudget   \* the budget of the owner in the close, in bytes (C2-2)

\* Changed by the ca-canary merge of 2026-11-30 (DR-139; fix F-1): the defect
\* "FailedCloseCostMeasured" is added. It was:
\* Defects == {"None", "CloseOrderDropped", "SourceWalletOnly", "MoveRevOnly",
\*             "UpfrontAmount", "OrderUnchecked", "NoProgressWord",
\*             "StallAsCloseFailed", "UpfrontTurns", "BlockingWait",
\*             "ChargeOutsideStep", "UnguardedFunders", "LiveCellCharge",
\*             "DryRunTakesTurns", "DryRunFailureLive", "ClosePurseRace"}
Defects == {"None", "CloseOrderDropped", "SourceWalletOnly", "MoveRevOnly",
            "UpfrontAmount", "OrderUnchecked", "NoProgressWord",
            "StallAsCloseFailed", "UpfrontTurns", "BlockingWait",
            "ChargeOutsideStep", "UnguardedFunders", "LiveCellCharge",
            "DryRunTakesTurns", "DryRunFailureLive", "ClosePurseRace",
            "FailedCloseCostMeasured"}

AllScenarios == {"q7", "bothWays", "posRelease", "stackMint", "hookWrite",
                 "refuseFund", "fundFund", "depositThenSpend", "fundThenRefuse",
                 "lenCross", "purseRace"}
AllForgeries == {"honest", "phantomFront", "phantomEnd", "cyclic"}

ASSUME /\ Scenarios \subseteq AllScenarios /\ Scenarios # {}
       /\ Forgeries \subseteq AllForgeries /\ "honest" \in Forgeries
       /\ Workers \in Nat \ {0}
       /\ Defect \in Defects
       /\ CloseBudget \in Nat

Tasks == {"t1", "t2"}
Wallets == {"a", "b", "c", "p", "bond", "val", "q", "r", "compute"}
Channels == Wallets \cup {"ledger", "hook"}
ChanSeq == <<"a", "b", "c", "p", "bond", "val", "q", "r", "compute", "ledger", "hook">>
Funders == {"a", "b"}
Phantom == <<"t0", 0>>

Ok == 1
No == 0

(***************************************************************************)
(* Datums and the cell functions (copied from NativeCellStorage). The      *)
(* bytes of a datum are produce_introduction_charge: the bytes of the      *)
(* channel, the bytes of the datum and 2 * 32. The length of an amount is  *)
(* its number of binary digits: monotone and subadditive, with steps at 2  *)
(* and at 4 inside the amounts of the traces.                              *)
(***************************************************************************)
Cell(w, v) == [ch |-> w, f |-> "-", v |-> v]
Rec(f, v) == [ch |-> "ledger", f |-> f, v |-> v]
HookDatum(v) == [ch |-> "hook", f |-> "-", v |-> v]

Digits(v) == IF v <= 1 THEN 1 ELSE IF v <= 3 THEN 2 ELSE IF v <= 7 THEN 3 ELSE 4
Bytes(d) == 1 + (IF d.ch = "ledger" THEN 2 ELSE 1) + Digits(d.v) + 2 * 32

OnCh(B, ch) == [d \in {x \in DOMAIN B : x.ch = ch} |-> B[d]]
RecordsOf(B, f) == [d \in {x \in DOMAIN B : x.ch = "ledger" /\ x.f = f} |-> B[d]]

RECURSIVE CountOver(_, _), TotalOver(_, _), BytesOver(_, _)
CountOver(B, S) ==
    IF S = {} THEN 0
    ELSE LET d == CHOOSE x \in S : TRUE IN B[d] + CountOver(B, S \ {d})
TotalOver(B, S) ==
    IF S = {} THEN 0
    ELSE LET d == CHOOSE x \in S : TRUE IN B[d] * d.v + TotalOver(B, S \ {d})
BytesOver(B, S) ==
    IF S = {} THEN 0
    ELSE LET d == CHOOSE x \in S : TRUE IN B[d] * Bytes(d) + BytesOver(B, S \ {d})

Count(B) == CountOver(B, DOMAIN B)
Total(B) == TotalOver(B, DOMAIN B)
BagBytes(B) == BytesOver(B, DOMAIN B)
Shares(B) == [f \in Funders |-> Total(RecordsOf(B, f))]
HookValue(B) == Total(OnCh(B, "hook"))

LedgerBag(sh) == SetToBag({Rec(f, sh[f]) : f \in {g \in Funders : sh[g] > 0}})
Apply(B, e) == (B (-) e.rm) (+) e.put

(***************************************************************************)
(* The pre-state of the close and the calls of each trace.                 *)
(***************************************************************************)
Twice(d) == [x \in {d} |-> 2]

ClosePre(s) ==
    CASE s = "q7"               -> Twice(Cell("b", 1))
      [] s = "bothWays"         -> SetToBag({Cell("a", 1), Cell("b", 2)})
      [] s = "posRelease"       -> Twice(Cell("bond", 1))
      [] s = "stackMint"        -> EmptyBag
      [] s = "hookWrite"        -> SetToBag({HookDatum(0), Cell("compute", 1)})
      [] s = "refuseFund"       -> SetToBag({Cell("a", 1), Cell("p", 2), Rec("a", 1)})
      [] s = "fundFund"         -> SetToBag({Cell("a", 1), Cell("b", 1)})
      [] s = "depositThenSpend" -> SetToBag({Cell("a", 2), Cell("b", 1)})
      [] s = "fundThenRefuse"   -> SetToBag({Cell("a", 2)})
      [] s = "lenCross"         -> SetToBag({Cell("a", 2), Cell("p", 1), Rec("a", 1)})
      [] s = "purseRace"        -> SetToBag({HookDatum(0)})

Call(kind, from, to, amt, f) ==
    [kind |-> kind, from |-> from, to |-> to, amt |-> amt, f |-> f]

Pair(c1, c2) == [t \in Tasks |-> IF t = "t1" THEN c1 ELSE c2]

CallsOf(s) ==
    CASE s = "q7"               -> Pair(Call("transfer", "b", "a", 1, "-"),
                                        Call("transfer", "b", "a", 2, "-"))
      [] s = "bothWays"         -> Pair(Call("transfer", "a", "b", 1, "-"),
                                        Call("transfer", "b", "a", 1, "-"))
      [] s = "posRelease"       -> Pair(Call("release", "bond", "val", 1, "-"),
                                        Call("release", "bond", "val", 2, "-"))
      [] s = "stackMint"        -> Pair(Call("mint", "-", "q", 1, "-"),
                                        Call("stackpay", "q", "r", 1, "-"))
      [] s = "hookWrite"        -> Pair(Call("replaceHook", "-", "-", 1, "-"),
                                        Call("spendCompute", "compute", "a", 1, "-"))
      [] s = "refuseFund"       -> Pair(Call("fund", "a", "p", 1, "-"),
                                        Call("refuse", "p", "a", 0, "a"))
      [] s = "fundFund"         -> Pair(Call("fund", "a", "p", 1, "-"),
                                        Call("fund", "b", "p", 1, "-"))
      [] s = "depositThenSpend" -> Pair(Call("transfer", "a", "b", 2, "-"),
                                        Call("transfer", "b", "c", 3, "-"))
      [] s = "fundThenRefuse"   -> Pair(Call("fund", "a", "p", 1, "-"),
                                        Call("refuse", "p", "a", 0, "a"))
      [] s = "lenCross"         -> Pair(Call("fund", "a", "p", 1, "-"),
                                        Call("refuse", "p", "a", 0, "a"))
      [] s = "purseRace"        -> Pair(Call("mint", "-", "q", 1, "-"),
                                        Call("replaceHook", "-", "-", 1, "-"))

\* The calls whose meter is on: the writing commands of native::metered_move, replaceHook
\* (C2-5), and the mints and stack payments (C2-7). release stands for the calls whose meter
\* is off.
Metered(c) == c.kind \in {"transfer", "fund", "refuse", "spendCompute", "replaceHook",
                          "mint", "stackpay"}

\* A refusal of a mint or a stack payment fails the close (C2-7).
FailsClose(c) == c.kind \in {"mint", "stackpay"}

(***************************************************************************)
(* Steps and the driver of each native (R3-1). Prog gives the next step   *)
(* from the results of the earlier steps r, or End, or Refused (the driver *)
(* stops at the first refusal). up is the share that refuse read before   *)
(* its turn under UpfrontAmount, or -1.                                    *)
(***************************************************************************)
Step(op, ch, amt, f) == [op |-> op, ch |-> ch, amt |-> amt, f |-> f]
Spend(w, n) == Step("spend", w, n, "-")
Deposit(w, n) == Step("deposit", w, n, "-")
BalanceRead(w) == Step("balance", w, 0, "-")
ShareRead(f) == Step("share", "ledger", 0, f)
Credit(f, n) == Step("credit", "ledger", n, f)
LedgerRefuse(f, n) == Step("lrefuse", "ledger", n, f)
HookRead == Step("hookRead", "hook", 0, "-")
HookWrite(v) == Step("hookWrite", "hook", v, "-")
End == Step("end", "-", 0, "-")
Refused == Step("refused", "-", 0, "-")

Terminal(s) == s.op \in {"end", "refused"}
WriteOps == {"spend", "deposit", "credit", "lrefuse", "hookWrite"}
FundersWrites == {"credit", "lrefuse"}

Prog(c, r, up) ==
    LET k == Len(r) + 1
        ok(i) == r[i] = Ok
    IN CASE c.kind \in {"transfer", "release"} ->
              IF k = 1 THEN Spend(c.from, c.amt)
              ELSE IF ~ok(1) THEN Refused
              ELSE IF k = 2 THEN Deposit(c.to, c.amt)
              ELSE IF k = 3 /\ c.to = "p" THEN Credit(c.from, c.amt)
              ELSE IF k = 4 /\ c.to = "p" /\ ~ok(3) THEN Refused
              ELSE End
         [] c.kind = "fund" ->
              IF k = 1 THEN Spend(c.from, c.amt)
              ELSE IF ~ok(1) THEN Refused
              ELSE IF k = 2 THEN Deposit(c.to, c.amt)
              ELSE IF k = 3 THEN Credit(c.from, c.amt)
              ELSE IF ~ok(3) THEN Refused
              ELSE End
         [] c.kind = "refuse" ->
              LET s == IF up = -1 THEN r[1] ELSE up
              IN IF k = 1 THEN ShareRead(c.f)
                 ELSE IF s = 0 THEN Refused
                 ELSE IF k = 2 THEN Spend(c.from, s)
                 ELSE IF ~ok(2) THEN Refused
                 ELSE IF k = 3 THEN Deposit(c.to, s)
                 ELSE IF k = 4 THEN LedgerRefuse(c.f, s)
                 ELSE IF ~ok(4) THEN Refused
                 ELSE End
         [] c.kind = "mint" ->
              IF k = 1 THEN Deposit(c.to, c.amt) ELSE End
         [] c.kind = "stackpay" ->
              IF k = 1 THEN BalanceRead(c.from)
              ELSE IF r[1] < c.amt THEN Refused
              ELSE IF k = 2 THEN Spend(c.from, c.amt)
              ELSE IF ~ok(2) THEN Refused
              ELSE IF k = 3 THEN Deposit(c.to, c.amt)
              ELSE End
         [] c.kind = "replaceHook" ->
              IF k = 1 THEN HookWrite(c.amt) ELSE End
         [] c.kind = "spendCompute" ->
              IF k = 1 THEN HookRead
              ELSE IF r[1] # 1 THEN Refused
              ELSE IF k = 2 THEN Spend(c.from, c.amt)
              ELSE IF ~ok(2) THEN Refused
              ELSE IF k = 3 THEN Deposit(c.to, c.amt)
              ELSE End

NoEffect(res) == [res |-> res, rm |-> EmptyBag, put |-> EmptyBag]
LedgerWrite(B, sh) == [res |-> Ok, rm |-> OnCh(B, "ledger"), put |-> LedgerBag(sh)]

(* One step as one critical section on the store B. *)
Effect(B, s) ==
    CASE s.op = "spend" ->
           LET cells == OnCh(B, s.ch)
               total == Total(cells)
               rem == total - s.amt
           IN IF total < s.amt THEN NoEffect(No)
              ELSE IF Count(cells) > 1 \/ rem # total
              THEN [res |-> Ok, rm |-> cells,
                    put |-> IF rem > 0 THEN SetToBag({Cell(s.ch, rem)}) ELSE EmptyBag]
              ELSE NoEffect(Ok)
      [] s.op = "deposit" ->
           [res |-> Ok, rm |-> EmptyBag, put |-> SetToBag({Cell(s.ch, s.amt)})]
      [] s.op = "balance" -> NoEffect(Total(OnCh(B, s.ch)))
      [] s.op = "share" -> NoEffect(Shares(B)[s.f])
      [] s.op = "credit" -> LedgerWrite(B, [Shares(B) EXCEPT ![s.f] = @ + s.amt])
      [] s.op = "lrefuse" ->
           LET sh == Shares(B)
           IN IF sh[s.f] = 0 \/ sh[s.f] < s.amt THEN NoEffect(No)
              ELSE LedgerWrite(B, [sh EXCEPT ![s.f] = @ - s.amt])
      [] s.op = "hookRead" -> NoEffect(HookValue(B))
      [] s.op = "hookWrite" ->
           [res |-> Ok, rm |-> OnCh(B, "hook"), put |-> SetToBag({HookDatum(s.amt)})]

(* UnguardedFunders: the write half of a funders write, from the shares   *)
(* old that its read half read.                                           *)
StaleEffect(B, s, old) ==
    IF s.op = "credit" THEN LedgerWrite(B, [old EXCEPT ![s.f] = @ + s.amt])
    ELSE IF old[s.f] = 0 \/ old[s.f] < s.amt THEN NoEffect(No)
    ELSE LedgerWrite(B, [old EXCEPT ![s.f] = @ - s.amt])

(***************************************************************************)
(* The dry run of a call alone on a store (move_charge's run of handle on  *)
(* a CellOverlay), and its written datums: the puts less each put          *)
(* identical to a removed datum.                                           *)
(***************************************************************************)
RECURSIVE DryRun(_, _, _, _, _)
DryRun(c, B, r, puts, rms) ==
    LET s == Prog(c, r, -1)
    IN IF s.op = "end" THEN [ok |-> TRUE, written |-> puts (-) rms]
       ELSE IF s.op = "refused" THEN [ok |-> FALSE, written |-> EmptyBag]
       ELSE LET e == Effect(B, s)
            IN DryRun(c, Apply(B, e), Append(r, e.res), puts (+) e.put, rms (+) e.rm)

RECURSIVE DryChans(_, _, _, _)
DryChans(c, B, r, acc) ==
    LET s == Prog(c, r, -1)
    IN IF Terminal(s) THEN acc
       ELSE LET e == Effect(B, s)
            IN DryChans(c, Apply(B, e), Append(r, e.res), Append(acc, s.ch))

NoCharge == [paid |-> FALSE, b |-> EmptyBag]

ChargeOn(c, B) ==
    LET d == DryRun(c, B, <<>>, EmptyBag, EmptyBag)
    IN IF Metered(c) /\ d.ok THEN [paid |-> TRUE, b |-> d.written] ELSE NoCharge

NoRead == [f \in Funders |-> -1]

VARIABLES
    phase,    \* "play", "replay" or "done"
    scen,     \* the trace
    store,    \* the stored datums of the current role
    res,      \* the results of each task's steps
    up,       \* the share that refuse read before its turn, or -1
    dry,      \* the dry-run steps that took a turn (DryRunTakesTurns)
    fr,       \* the shares that a funders read half read, or NoRead
    cnt,      \* the step counter of each call context
    st,       \* "run", "parked" or "done"
    reply,    \* "pending", "ok", "no", "refusedCharge" or "fail"
    wrote,    \* the task's live run wrote a datum
    charged,  \* the charge of each task
    cv,       \* the verdict on the charge of each task: "none", "paid" or "refused"
    failed,   \* a refused mint or stack payment failed the close of this role
    ghost,    \* the ledger with each funders operation applied atomically
    order,    \* CloseOrder: the list of ids of each channel in play
    liveIds,  \* the ids that live steps took in play
    rec,      \* the record: its lists, forged or not, the CloseFailed claim
    playOut,  \* the outcomes of play that the record claims
    cursor,   \* CloseTurns: the cursor of each channel in replay
    worker,   \* the task holds a worker
    stalled,  \* the progress word declared the stall
    verdict   \* "none", "Accepted", "Differs" or "FailedCloseAccepted"

vars == <<phase, scen, store, res, up, dry, fr, cnt, st, reply, wrote, charged, cv,
          failed, ghost, order, liveIds, rec, playOut, cursor, worker, stalled, verdict>>

CallOf(t) == CallsOf(scen)[t]
F9Charge(t) == ChargeOn(CallOf(t), ClosePre(scen))

(* Rule A (C2-1): the dry run of the call alone on closePre, and the      *)
(* refusal of a metered call whose dry run refuses. DryRunFailureLive is   *)
(* the rule before it: the call runs live.                                 *)
DryOk(t) == DryRun(CallOf(t), ClosePre(scen), <<>>, EmptyBag, EmptyBag).ok
PreRefused(t) == Metered(CallOf(t)) /\ ~DryOk(t) /\ Defect # "DryRunFailureLive"

(***************************************************************************)
(* The next action of a task: a dry-run step (DryRunTakesTurns), the      *)
(* refusal of Rule A, the upfront read (UpfrontAmount), a read or write   *)
(* half (UnguardedFunders), or its next step.                             *)
(***************************************************************************)
DryPlan(t) ==
    IF Defect = "DryRunTakesTurns" /\ Metered(CallOf(t))
    THEN DryChans(CallOf(t), ClosePre(scen), <<>>, <<>>) ELSE <<>>

CurStep(t) == Prog(CallOf(t), res[t], up[t])

Action(t) ==
    IF dry[t] < Len(DryPlan(t))
    THEN [kind |-> "dry", ch |-> DryPlan(t)[dry[t] + 1]]
    ELSE IF PreRefused(t)
    THEN [kind |-> "prerefuse", ch |-> "-"]
    ELSE IF Defect = "UpfrontAmount" /\ CallOf(t).kind = "refuse" /\ up[t] = -1
    THEN [kind |-> "upfront", ch |-> "ledger"]
    ELSE IF Defect = "UnguardedFunders" /\ CurStep(t).op \in FundersWrites
    THEN [kind |-> IF fr[t] = NoRead THEN "fread" ELSE "fwrite", ch |-> "ledger"]
    ELSE [kind |-> "step", ch |-> CurStep(t).ch]

(* The steps that take a turn: every step in O2; only spends in O1; only  *)
(* the steps of move_rev under MoveRevOnly; none with the order dropped.  *)
Covered(c, s) ==
    CASE Defect = "CloseOrderDropped" -> FALSE
      [] Defect = "SourceWalletOnly" -> s.op = "spend"
      [] Defect = "MoveRevOnly" ->
           \/ c.kind = "transfer"
           \/ c.kind = "spendCompute" /\ s.op \in {"spend", "deposit"}
      [] OTHER -> TRUE

TakesTurn(t, a) ==
    CASE a.kind \in {"upfront", "prerefuse"} -> FALSE
      [] a.kind = "dry" -> TRUE
      [] OTHER -> Covered(CallOf(t), CurStep(t))

GhostAfter(s) ==
    IF s.op = "credit" THEN [ghost EXCEPT ![s.f] = @ + s.amt]
    ELSE IF s.op = "lrefuse" /\ ghost[s.f] > 0 /\ ghost[s.f] >= s.amt
    THEN [ghost EXCEPT ![s.f] = @ - s.amt]
    ELSE ghost

(* The charge of task t after a step s with effect e on the store B. *)
ChargeAfter(t, s, e, B) ==
    LET c == CallOf(t)
    IN IF ~Metered(c) THEN charged[t]
       ELSE IF Defect = "ChargeOutsideStep"
       THEN (IF res[t] = <<>> THEN F9Charge(t) ELSE charged[t])
       ELSE IF charged[t].paid \/ ~(s.op \in WriteOps /\ e.res = Ok) THEN charged[t]
       ELSE IF Defect = "LiveCellCharge" THEN ChargeOn(c, B)
       ELSE F9Charge(t)

(* The bytes that the paid charges of the tasks in S hold. *)
RECURSIVE DrawnOver(_)
DrawnOver(S) ==
    IF S = {} THEN 0
    ELSE LET t == CHOOSE x \in S : TRUE
         IN (IF charged[t].paid THEN BagBytes(charged[t].b) ELSE 0) + DrawnOver(S \ {t})

(* The verdict of the owner on a charge (R8). Option alpha (C2-2): the    *)
(* charge alone against CloseBudget, and nothing is drawn. Under          *)
(* ClosePurseRace, the budget less the charges that this role has paid.   *)
ChargeAccepted(ch) ==
    BagBytes(ch.b) <= (IF Defect = "ClosePurseRace" THEN CloseBudget - DrawnOver(Tasks)
                       ELSE CloseBudget)

(* The verdict of option alpha on the F9 charge of task t. *)
AlphaVerdict(t) == IF BagBytes(F9Charge(t).b) <= CloseBudget THEN "paid" ELSE "refused"

(* The effect of the action a of task t on the store B. A charge that the *)
(* owner refuses ends the task at its step: the step takes its turn and   *)
(* writes nothing (R8). A refused mint or stack payment fails the close.  *)
Do(t, a, B) ==
    LET c == CallOf(t)
        s == CurStep(t)
        e == IF a.kind = "fwrite" THEN StaleEffect(B, s, fr[t]) ELSE Effect(B, s)
        isStep == a.kind \in {"step", "fwrite"}
        ch1 == IF isStep THEN ChargeAfter(t, s, e, B) ELSE charged[t]
        due == ch1.paid /\ ~charged[t].paid
        refusedNow == due /\ ~ChargeAccepted(ch1)
        writes == isStep /\ ~refusedNow
        r1 == IF writes THEN Append(res[t], e.res) ELSE res[t]
        up1 == IF a.kind = "upfront" THEN Shares(B)[c.f] ELSE up[t]
        fin == \/ a.kind = "prerefuse"
               \/ refusedNow
               \/ writes /\ Terminal(Prog(c, r1, up1))
        rep == CASE a.kind = "prerefuse" -> IF FailsClose(c) THEN "fail" ELSE "no"
                 [] refusedNow -> IF FailsClose(c) THEN "fail" ELSE "refusedCharge"
                 [] Prog(c, r1, up1).op = "end" -> "ok"
                 [] OTHER -> IF FailsClose(c) THEN "fail" ELSE "no"
    IN [store |-> IF writes THEN Apply(B, e) ELSE B,
        res |-> r1,
        up |-> up1,
        dry |-> IF a.kind = "dry" THEN dry[t] + 1 ELSE dry[t],
        fr |-> CASE a.kind = "fread" -> Shares(B)
                 [] a.kind = "fwrite" -> NoRead
                 [] OTHER -> fr[t],
        ghost |-> IF writes /\ s.op \in FundersWrites THEN GhostAfter(s) ELSE ghost,
        wrote |-> wrote[t] \/ (writes /\ s.op \in WriteOps /\ e.res = Ok),
        charged |-> IF refusedNow THEN charged[t] ELSE ch1,
        cv |-> CASE refusedNow -> "refused"
                 [] due -> "paid"
                 [] OTHER -> cv[t],
        fin |-> fin,
        reply |-> rep]

Init ==
    /\ scen \in Scenarios
    /\ phase = "play"
    /\ store = ClosePre(scen)
    /\ res = [t \in Tasks |-> <<>>]
    /\ up = [t \in Tasks |-> -1]
    /\ dry = [t \in Tasks |-> 0]
    /\ fr = [t \in Tasks |-> NoRead]
    /\ cnt = [t \in Tasks |-> 0]
    /\ st = [t \in Tasks |-> "run"]
    /\ reply = [t \in Tasks |-> "pending"]
    /\ wrote = [t \in Tasks |-> FALSE]
    /\ charged = [t \in Tasks |-> NoCharge]
    /\ cv = [t \in Tasks |-> "none"]
    /\ failed = FALSE
    /\ ghost = Shares(ClosePre(scen))
    /\ order = [x \in Channels |-> <<>>]
    /\ liveIds = {}
    \* Changed by the ca-canary merge of 2026-11-30 (DR-139; fix F-1): the
    \* record carries the close's cost (kappa). It was:
    \* /\ rec = [lists |-> [x \in Channels |-> <<>>], forged |-> FALSE,
    \*           claimsFailed |-> FALSE, kind |-> "none"]
    /\ rec = [lists |-> [x \in Channels |-> <<>>], forged |-> FALSE,
              claimsFailed |-> FALSE, kind |-> "none", kappa |-> 0]
    /\ playOut = [store |-> EmptyBag, reply |-> [t \in Tasks |-> "pending"],
                  charged |-> [t \in Tasks |-> NoCharge], failed |-> FALSE]
    /\ cursor = [x \in Channels |-> 0]
    /\ worker = [t \in Tasks |-> FALSE]
    /\ stalled = FALSE
    /\ verdict = "none"

(***************************************************************************)
(* Play: no wait; a turn-taking action appends its id inside its stripe.  *)
(***************************************************************************)
PlayAct(t) ==
    /\ phase = "play"
    /\ st[t] = "run"
    /\ LET a == Action(t)
           n == Do(t, a, store)
           turn == TakesTurn(t, a)
           id == <<t, cnt[t]>>
       IN /\ store' = n.store
          /\ res' = [res EXCEPT ![t] = n.res]
          /\ up' = [up EXCEPT ![t] = n.up]
          /\ dry' = [dry EXCEPT ![t] = n.dry]
          /\ fr' = [fr EXCEPT ![t] = n.fr]
          /\ ghost' = n.ghost
          /\ wrote' = [wrote EXCEPT ![t] = n.wrote]
          /\ charged' = [charged EXCEPT ![t] = n.charged]
          /\ cv' = [cv EXCEPT ![t] = n.cv]
          /\ failed' = (failed \/ (n.fin /\ n.reply = "fail"))
          /\ cnt' = [cnt EXCEPT ![t] = IF turn THEN @ + 1 ELSE @]
          /\ order' = IF turn THEN [order EXCEPT ![a.ch] = Append(@, id)] ELSE order
          /\ liveIds' = IF turn /\ a.kind # "dry" THEN liveIds \cup {id} ELSE liveIds
          /\ st' = [st EXCEPT ![t] = IF n.fin THEN "done" ELSE "run"]
          /\ reply' = [reply EXCEPT ![t] = IF n.fin THEN n.reply ELSE @]
    /\ UNCHANGED <<phase, scen, rec, playOut, cursor, worker, stalled, verdict>>

(***************************************************************************)
(* The record: honest, or forged. The honest record claims a failed close *)
(* exactly when the close of play failed.                                 *)
(***************************************************************************)
NonEmpty == {i \in 1..Len(ChanSeq) : order[ChanSeq[i]] # <<>>}
Target == IF NonEmpty = {} THEN "a"
          ELSE ChanSeq[CHOOSE i \in NonEmpty : \A j \in NonEmpty : i <= j]

CyclicLists ==
    [x \in Channels |-> IF x = "a" THEN <<<<"t2", 1>>, <<"t1", 0>>>>
                        ELSE IF x = "b" THEN <<<<"t1", 1>>, <<"t2", 0>>>>
                        ELSE <<>>]

ListsFor(fk) ==
    CASE fk = "honest" -> order
      [] fk = "phantomFront" -> [order EXCEPT ![Target] = <<Phantom>> \o @]
      [] fk = "phantomEnd" -> [order EXCEPT ![Target] = Append(@, Phantom)]
      [] fk = "cyclic" -> CyclicLists

(* With the order dropped, the record holds no list to forge. *)
Kinds ==
    IF Defect = "CloseOrderDropped" THEN {"honest"}
    ELSE {fk \in Forgeries : fk = "cyclic" => scen = "bothWays"}

\* Added by the ca-canary merge of 2026-11-30 (DR-139; fix F-1): the close's
\* cost (kappa) that a role measures when its close ends (runtime.rs,
\* evaluate_system_source; native_runtime.rs, end_close_observation;
\* meter.rs, close_phlo): the weighted rows of the close's observation window
\* that no owner pays. The model counts one row for each call of the close.
\* The runtime writes the measure before eval_system_deploy checks the
\* errors, so a failed close has its measure too: the drain of the
\* evaluation awaits every task.
MeasuredCloseCost == Cardinality({t \in Tasks : st[t] = "done"})

StartReplay ==
    /\ phase = "play"
    /\ \A t \in Tasks : st[t] = "done"
    /\ \E fk \in Kinds, cf \in BOOLEAN :
          /\ fk = "honest" => cf = failed
          \* Changed by the ca-canary merge of 2026-11-30 (DR-139; fix F-1):
          \* the record carries play's close cost: 0 when it claims a failed
          \* close (with_failed_close, block_record.rs; from_proto refuses a
          \* void record whose kappa is not 0), and play's measure otherwise
          \* (with_close_phlo, executor.rs). It was:
          \* /\ rec' = [lists |-> ListsFor(fk), forged |-> fk # "honest",
          \*            claimsFailed |-> cf, kind |-> fk]
          /\ rec' = [lists |-> ListsFor(fk), forged |-> fk # "honest",
                     claimsFailed |-> cf, kind |-> fk,
                     kappa |-> IF cf THEN 0 ELSE MeasuredCloseCost]
    /\ playOut' = [store |-> store, reply |-> reply, charged |-> charged, failed |-> failed]
    /\ phase' = "replay"
    /\ store' = ClosePre(scen)
    /\ res' = [t \in Tasks |-> <<>>]
    /\ up' = [t \in Tasks |-> -1]
    /\ dry' = [t \in Tasks |-> 0]
    /\ fr' = [t \in Tasks |-> NoRead]
    /\ cnt' = [t \in Tasks |-> 0]
    /\ st' = [t \in Tasks |-> "run"]
    /\ reply' = [t \in Tasks |-> "pending"]
    /\ wrote' = [t \in Tasks |-> FALSE]
    /\ charged' = [t \in Tasks |-> NoCharge]
    /\ cv' = [t \in Tasks |-> "none"]
    /\ failed' = FALSE
    /\ ghost' = Shares(ClosePre(scen))
    /\ cursor' = [x \in Channels |-> 0]
    /\ worker' = [t \in Tasks |-> FALSE]
    /\ UNCHANGED <<scen, order, liveIds, stalled, verdict>>

(***************************************************************************)
(* Replay: waits, parks, wake-ups and the progress word.                   *)
(***************************************************************************)
Free == Workers - Cardinality({t \in Tasks : worker[t]})

(* OrderUnchecked: an id that names no pending step is skipped. *)
Pending(id, cn, stt) == id[1] \in Tasks /\ stt[id[1]] # "done" /\ id[2] >= cn[id[1]]

LenientReady(ch, id, cn, stt) ==
    LET L == rec.lists[ch]
        pos == {i \in 1..Len(L) : L[i] = id}
    IN \/ pos = {}
       \/ LET p == CHOOSE i \in pos : \A j \in pos : i <= j
          IN \A j \in 1..(p - 1) : ~Pending(L[j], cn, stt)

(* UpfrontTurns: before its first step a task waits until every one of    *)
(* its recorded ids has only its own ids or consumed ids before it.      *)
UpfrontReady(t, cur) ==
    \A x \in Channels : \A i \in 1..Len(rec.lists[x]) :
        rec.lists[x][i][1] = t =>
            \A j \in 1..(i - 1) : rec.lists[x][j][1] # t => j <= cur[x]

ReadyIn(t, a, cur, cn, stt) ==
    LET id == <<t, cn[t]>>
        L == rec.lists[a.ch]
    IN IF Defect = "OrderUnchecked" THEN LenientReady(a.ch, id, cn, stt)
       ELSE /\ (Defect = "UpfrontTurns" /\ cn[t] = 0) => UpfrontReady(t, cur)
            /\ cur[a.ch] < Len(L)
            /\ L[cur[a.ch] + 1] = id

AllParkedIn(stt) ==
    /\ \A u \in Tasks : stt[u] \in {"parked", "done"}
    /\ \E u \in Tasks : stt[u] = "parked"

StallVerdict ==
    IF Defect = "StallAsCloseFailed" /\ rec.claimsFailed
    THEN "FailedCloseAccepted" ELSE "Differs"

Park(t) ==
    LET st1 == [st EXCEPT ![t] = "parked"]
        stall == AllParkedIn(st1) /\ Defect # "NoProgressWord"
    IN /\ st' = st1
       /\ worker' = [worker EXCEPT ![t] = (Defect = "BlockingWait")]
       /\ stalled' = stall
       /\ verdict' = IF stall THEN StallVerdict ELSE verdict
       /\ phase' = IF stall THEN "done" ELSE phase
       /\ UNCHANGED <<scen, store, res, up, dry, fr, cnt, reply, wrote, charged, cv,
                      failed, ghost, order, liveIds, rec, playOut, cursor>>

Run(t, a, turn) ==
    LET n == Do(t, a, store)
        cur1 == IF turn THEN [cursor EXCEPT ![a.ch] = @ + 1] ELSE cursor
        cn1 == [cnt EXCEPT ![t] = IF turn THEN @ + 1 ELSE @]
        st0 == [st EXCEPT ![t] = IF n.fin THEN "done" ELSE "run"]
        st1 == [u \in Tasks |->
                  IF st0[u] = "parked" /\ ReadyIn(u, Action(u), cur1, cn1, st0)
                  THEN "run" ELSE st0[u]]
        stall == n.fin /\ AllParkedIn(st1) /\ Defect # "NoProgressWord"
    IN /\ store' = n.store
       /\ res' = [res EXCEPT ![t] = n.res]
       /\ up' = [up EXCEPT ![t] = n.up]
       /\ dry' = [dry EXCEPT ![t] = n.dry]
       /\ fr' = [fr EXCEPT ![t] = n.fr]
       /\ ghost' = n.ghost
       /\ wrote' = [wrote EXCEPT ![t] = n.wrote]
       /\ charged' = [charged EXCEPT ![t] = n.charged]
       /\ cv' = [cv EXCEPT ![t] = n.cv]
       /\ failed' = (failed \/ (n.fin /\ n.reply = "fail"))
       /\ cursor' = cur1
       /\ cnt' = cn1
       /\ st' = st1
       /\ reply' = [reply EXCEPT ![t] = IF n.fin THEN n.reply ELSE @]
       /\ worker' = [worker EXCEPT ![t] = FALSE]
       /\ stalled' = stall
       /\ verdict' = IF stall THEN StallVerdict ELSE verdict
       /\ phase' = IF stall THEN "done" ELSE phase
       /\ UNCHANGED <<scen, order, liveIds, rec, playOut>>

ReplayAct(t) ==
    /\ phase = "replay"
    /\ st[t] = "run"
    /\ worker[t] \/ Free > 0
    /\ LET a == Action(t)
           turn == TakesTurn(t, a)
       IN IF turn /\ ~ReadyIn(t, a, cursor, cnt, st) THEN Park(t) ELSE Run(t, a, turn)

Consumed == \A x \in Channels : cursor[x] = Len(rec.lists[x])

\* Added by the ca-canary merge of 2026-11-30 (DR-139; fix F-1): the close's
\* cost that replay compares with the record's (executor.rs, replay_record,
\* the check of "the close's cost"). An accepted failed close replays with
\* kappa = 0 (FX-20 D1: a (d) record carries kappa = 0, because the partial
\* cost of a failed close is not a stable value to check). The defect
\* FailedCloseCostMeasured compares the measure, as the merged tree did
\* before the fix.
ReplayedCloseCost ==
    IF rec.claimsFailed /\ failed /\ Defect # "FailedCloseCostMeasured"
    THEN 0 ELSE MeasuredCloseCost

(* The end of the close's replay: the close-order outcome is read first   *)
(* (refinement 1). Then a claim of a failed close that replay repeats is  *)
(* the void block that close_failed accepts; a claim that replay does not *)
(* repeat, and a failure that the record does not claim, are Differs.     *)
(* Then the outcomes and charges that the record claims.                  *)
ReplayEnd ==
    /\ phase = "replay"
    /\ \A t \in Tasks : st[t] = "done"
    \* Changed by the ca-canary merge of 2026-11-30 (DR-139; fix F-1): the void
    \* block and the outcomes are accepted only with the close's cost of the
    \* record. It was:
    \* /\ verdict' =
    \*       IF Defect # "OrderUnchecked" /\ ~Consumed THEN "Differs"
    \*       ELSE IF rec.claimsFailed THEN (IF failed THEN "FailedCloseAccepted" ELSE "Differs")
    \*       ELSE IF failed THEN "Differs"
    \*       ELSE IF store # playOut.store \/ reply # playOut.reply
    \*               \/ charged # playOut.charged THEN "Differs"
    \*       ELSE "Accepted"
    /\ verdict' =
          IF Defect # "OrderUnchecked" /\ ~Consumed THEN "Differs"
          ELSE IF rec.claimsFailed
               THEN (IF failed /\ ReplayedCloseCost = rec.kappa
                     THEN "FailedCloseAccepted" ELSE "Differs")
          ELSE IF failed THEN "Differs"
          ELSE IF store # playOut.store \/ reply # playOut.reply
                  \/ charged # playOut.charged
                  \/ ReplayedCloseCost # rec.kappa THEN "Differs"
          ELSE "Accepted"
    /\ phase' = "done"
    /\ UNCHANGED <<scen, store, res, up, dry, fr, cnt, st, reply, wrote, charged, cv,
                   failed, ghost, order, liveIds, rec, playOut, cursor, worker, stalled>>

Next ==
    \/ \E t \in Tasks : PlayAct(t)
    \/ StartReplay
    \/ \E t \in Tasks : ReplayAct(t)
    \/ ReplayEnd

Spec == Init /\ [][Next]_vars

(***************************************************************************)
(* Invariants                                                              *)
(***************************************************************************)
Datums == [ch : Channels, f : Funders \cup {"-"}, v : 0..4]
IsBag(B) == DOMAIN B \subseteq Datums /\ \A d \in DOMAIN B : B[d] \in Nat \ {0}
Ids == (Tasks \cup {"t0"}) \X (0..16)

TypeOK ==
    /\ phase \in {"play", "replay", "done"}
    /\ scen \in Scenarios
    /\ IsBag(store)
    /\ \A t \in Tasks : res[t] \in Seq(0..4)
    /\ up \in [Tasks -> -1..4]
    /\ dry \in [Tasks -> 0..8]
    /\ cnt \in [Tasks -> 0..16]
    /\ st \in [Tasks -> {"run", "parked", "done"}]
    /\ reply \in [Tasks -> {"pending", "ok", "no", "refusedCharge", "fail"}]
    /\ wrote \in [Tasks -> BOOLEAN]
    /\ \A t \in Tasks : charged[t].paid \in BOOLEAN /\ IsBag(charged[t].b)
    /\ cv \in [Tasks -> {"none", "paid", "refused"}]
    /\ failed \in BOOLEAN
    /\ ghost \in [Funders -> 0..4]
    /\ \A x \in Channels : order[x] \in Seq(Ids) /\ rec.lists[x] \in Seq(Ids)
    \* Added by the ca-canary merge of 2026-11-30 (DR-139; fix F-1).
    /\ rec.kappa \in 0..Cardinality(Tasks)
    /\ liveIds \subseteq Ids
    /\ cursor \in [Channels -> 0..16]
    /\ worker \in [Tasks -> BOOLEAN]
    /\ stalled \in BOOLEAN
    /\ verdict \in {"none", "Accepted", "Differs", "FailedCloseAccepted"}

AllParked == AllParkedIn(st)

Starved ==
    /\ phase = "replay"
    /\ \E t \in Tasks : st[t] = "run" /\ ~worker[t]
    /\ Free = 0
    /\ \A t \in Tasks : worker[t] => st[t] = "parked"

\* Changed by the ca-canary merge of 2026-11-30 (DR-139; fix F-1): replay also
\* repeats the close's cost of the record. It was:
\* CloseOutcomesMatch ==
\*     (phase = "done" /\ ~rec.forged /\ ~stalled) =>
\*         /\ store = playOut.store
\*         /\ reply = playOut.reply
\*         /\ verdict = IF playOut.failed THEN "FailedCloseAccepted" ELSE "Accepted"
CloseOutcomesMatch ==
    (phase = "done" /\ ~rec.forged /\ ~stalled) =>
        /\ store = playOut.store
        /\ reply = playOut.reply
        /\ ReplayedCloseCost = rec.kappa
        /\ verdict = IF playOut.failed THEN "FailedCloseAccepted" ELSE "Accepted"

ForgedOrderRejected ==
    (phase \in {"replay", "done"} /\ rec.forged) =>
        /\ verdict # "Accepted"
        /\ ~(phase = "replay" /\ AllParked)

StallIsDiffers == stalled => verdict = "Differs"

CloseReplayNoDeadlock ==
    (phase \in {"replay", "done"} /\ ~rec.forged) =>
        /\ ~stalled
        /\ ~(phase = "replay" /\ AllParked)
        /\ ~Starved

RefusedMoveUncharged ==
    \A t \in Tasks : (st[t] = "done" /\ ~wrote[t]) => ~charged[t].paid

FundersLedgerExact == Shares(store) = ghost

ChargeOrderFree ==
    /\ \A t \in Tasks : charged[t].paid => charged[t] = F9Charge(t)
    /\ \A x \in Channels : \A i \in 1..Len(order[x]) : order[x][i] \in liveIds

MeteredWriteIsPaid ==
    \A t \in Tasks : (Metered(CallOf(t)) /\ wrote[t]) => charged[t].paid

PreAcceptance ==
    \A t \in Tasks :
        (Metered(CallOf(t)) /\ ~DryOk(t)) =>
            /\ res[t] = <<>>
            /\ cnt[t] = 0
            /\ ~wrote[t]
            /\ ~charged[t].paid
            /\ (st[t] = "done") => (reply[t] = IF FailsClose(CallOf(t)) THEN "fail" ELSE "no")

(* The bytes that the paid charges of the tasks in S hold on channel ch. *)
RECURSIVE PaidOnOver(_, _)
PaidOnOver(ch, S) ==
    IF S = {} THEN 0
    ELSE LET t == CHOOSE x \in S : TRUE
         IN (IF charged[t].paid THEN BagBytes(OnCh(charged[t].b, ch)) ELSE 0)
            + PaidOnOver(ch, S \ {t})

ChannelBytesPaid ==
    ((\A t \in Tasks : st[t] = "done" /\ Metered(CallOf(t))) /\ ~failed) =>
        \A ch \in Channels :
            BagBytes(OnCh(store, ch))
                <= BagBytes(OnCh(ClosePre(scen), ch)) + PaidOnOver(ch, Tasks)

CloseVerdictOrderFree ==
    \A t \in Tasks : cv[t] # "none" => cv[t] = AlphaVerdict(t)
=============================================================================
