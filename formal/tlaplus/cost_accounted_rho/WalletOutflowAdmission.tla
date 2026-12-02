----------------------- MODULE WalletOutflowAdmission -----------------------
(***************************************************************************)
(* The cumulative outflow admission of one wallet in one protocol-6 block  *)
(* (the ca-canary merge of 2026-11-25, DR-139; the red-team finding R10;   *)
(* Decision 49, stall-loop-design-r28.tex:650 and :1046).                  *)
(*                                                                         *)
(* Note of the ca-canary merge of 2026-11-30 (DR-139; ruling 6 of the      *)
(* coordinator's rulings of 2026-11-30): the code has had no close draws   *)
(* since DR-139 item 20. The close checks each owner charge alone against  *)
(* the close hold of its owner and draws nothing ("The close is recorded,  *)
(* not charged": F:448, decision 119). No apply_close_draws remains in     *)
(* casper or rholang (test                                                 *)
(* a_continuation_fired_in_the_close_charges_its_installer,                *)
(* casper/tests/v6/close_charge_spec.rs). This model keeps its claims as   *)
(* an over-approximation of the code. CloseDraw is optional, so the        *)
(* behaviors in which the close draws nothing (closeHeld stays 0) include  *)
(* the close of the code, whose moves read the close hold as CloseMove     *)
(* does (rholang rev_stack/close_hold.rs, kept). NoOverdraw and            *)
(* CloseNeverShort hold for these behaviors too. The close draws and       *)
(* apply_close_draws below describe the model only.                        *)
(*                                                                         *)
(* One wallet W, under the order-then-execute pipeline of ca-canary with   *)
(* the cost layer of the branch:                                           *)
(*   Gate (first-come; f1r3lang-cost-accounting.tex, "Acceptance by linear *)
(*   proof"; gate.rs decide): commit[i] is the part of the pre-state       *)
(*   Balance of W that the gate commits for the admitted run i, which W    *)
(*   pays as a client. The commitments fit Balance. Held is their sum and  *)
(*   Free == Balance - Held.                                               *)
(*   Runs (concurrent, from the pre-state):                                *)
(*     charge[i]     the client charge of run i on W, at most commit[i]    *)
(*                   (a failed run pays its commitment);                   *)
(*     move[i]       the journaled native moves of run i out of W; each    *)
(*                   move alone and the net of the run are at most Free    *)
(*                   (Decision 48);                                        *)
(*     draw[i]       the owner draws on W for the work of run i under the  *)
(*                   seals of W, at most Free \div N (Decisions 125, 126;  *)
(*                   surface.rs EnvelopeFunding::limit);                   *)
(*     conflicted[i] the merge drops run i for a footprint conflict.       *)
(*   Settlement (settle.rs): every admitted run pays its client charge and *)
(*   its owner draws, kept or not; journaled moves apply for kept runs     *)
(*   only; a draw that exceeds what remains fails the block.               *)
(*   Close (risk K10 of the step-5 design, S7b): after settlement, the run *)
(*   reservations are released (executor.rs release), and the close-block  *)
(*   system deploy fires stored code whose seal owner is W. W pays for it  *)
(*   (FX-19 sections 3 and 5; close_charge_spec).                          *)
(*     closeHeld     the close's owner draws on W. A draw is admitted only *)
(*                   while closeHeld stays within the close's room         *)
(*                   CloseRoom. It is held as a reservation on W until     *)
(*                   apply_close_draws applies it.                         *)
(*     closeMoved    the native moves out of W during the close. The       *)
(*                   journal is closed, so a move goes through             *)
(*                   transfer_keeping (rev_stack/native.rs move_rev). A    *)
(*                   refused move is a soft reply (false, message), so it  *)
(*                   does not fail the close.                              *)
(*     phase         "runs" before the close; "close" while the close      *)
(*                   runs; "applied" when apply_close_draws applies the    *)
(*                   held draws; "void" when the live balance of W is      *)
(*                   short of them, which voids the block (CloseFailed).   *)
(*   The close reads the runs only through four sums: the client charges   *)
(*   (charged), the owner draws (drawn), the kept moves (moved) and Free   *)
(*   (freeR). Settle keeps the four sums and resets the runs to Idle, so   *)
(*   the states of the close do not repeat for each combination of runs    *)
(*   with the same sums. Of the invariants, only NoConcurrentOutflows      *)
(*   reads the runs; TLC checks it on the runs in the phase "runs".        *)
(*                                                                         *)
(* The rules of the reference configuration (Defect = "None"):             *)
(*   Decision 49 replaces the one-payer rule. In block order, the moves of *)
(*   a run are kept while they fit Free less all owner draws less the      *)
(*   moves kept earlier. A run that does not fit is Overdrawn: it moves    *)
(*   nothing and still pays.                                               *)
(*   The close's room is Free less all owner draws less the kept moves     *)
(*   (CloseBudgets of the step-5 design, S7b).                             *)
(*   The upfront hold: when the close starts, W is held at its whole       *)
(*   CloseRoom. A move during the close is admitted only if its amount is  *)
(*   at most the live balance of W less the larger of closeHeld and        *)
(*   CloseRoom.                                                            *)
(*                                                                         *)
(* The wallet class (constant Escrow):                                     *)
(*   FALSE  a wallet that can own seals. Every user native reads the close *)
(*          hold: transfer, fund, refuse, returnGrant, and rho:rev:bond    *)
(*          bond on the journal-closed path.                               *)
(*   TRUE   a system escrow wallet: rho:rev:bondAdmin release and slash,   *)
(*          and later the delegation escrows of the PoSV6 port. An escrow  *)
(*          owns no seal, so the close draws nothing from it, and its      *)
(*          moves during the close read no close hold.                     *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   NoOverdraw       the client charges, the owner draws, the kept moves, *)
(*                    the close's draws and the close's moves on W never   *)
(*                    exceed its pre-state balance.                        *)
(*   CloseNeverShort  the close is never void: when apply_close_draws      *)
(*                    runs, the live balance of W covers the held close    *)
(*                    draws.                                               *)
(*                                                                         *)
(* Failing configurations (each refutes the invariant in parentheses):     *)
(*   "OnePayer"              (NoOverdraw) ca-canary 3c5d4fe4c: at most one *)
(*                           kept run moves from W (executor.rs merge,     *)
(*                           Decision 45); the owner draws of other runs   *)
(*                           are not counted against the kept moves.       *)
(*   "DrawsOnly"             (NoOverdraw) r28:650 read literally: the      *)
(*                           one-payer rule is removed and only the owner  *)
(*                           draws are admitted cumulatively.              *)
(*   "CloseIgnoresMoves"     (NoOverdraw) the close funding of ca-canary   *)
(*                           3c5d4fe4c as written: the close's room is     *)
(*                           Free less the runs' holds, saturating         *)
(*                           (surface.rs CloseFunding::limit and           *)
(*                           executor.rs close_gate), so it ignores the    *)
(*                           kept moves.                                   *)
(*   "CloseHoldsAsMade"      (CloseNeverShort) the rule of review round 1: *)
(*                           a move during the close is admitted up to the *)
(*                           live balance of W less closeHeld. A move      *)
(*                           before a close draw can spend the room of     *)
(*                           that draw.                                    *)
(*   "CloseMoveIgnoresHolds" (NoOverdraw) ca-canary 3c5d4fe4c as written:  *)
(*                           the run reservations are released and the     *)
(*                           close draws are not reserved, so a move       *)
(*                           during the close reads no hold. It can spend  *)
(*                           the funds that the close draws.               *)
(*   "EscrowCloseDraw"       (NoOverdraw; Escrow = TRUE) the escrow        *)
(*                           exemption without its premise: the close      *)
(*                           draws on an escrow wallet, whose moves read   *)
(*                           no close hold.                                *)
(*   "ChargeAboveCommit"     (NoOverdraw) the client charge of a run may   *)
(*                           exceed its commitment by 1, as with a gate    *)
(*                           that commits a repeated component once.       *)
(*                           Added by the ca-canary merge of 2026-11-25    *)
(*                           (DR-139, model-first for step 5, round 3;     *)
(*                           Plan agent A, F3 (4)). The reference          *)
(*                           configuration keeps charge[i] <= commit[i];   *)
(*                           the Rocq corollary                            *)
(*                           cumulative_no_overdraw_from_lanes derives it  *)
(*                           from the lane_payers rule.                    *)
(* Each failing configuration changes only the rule that it names.         *)
(*                                                                         *)
(* Reachability witnesses (each configuration must report a violation of   *)
(* its invariant):                                                         *)
(*   NoConcurrentOutflows      under Decision 49 two kept runs move from W *)
(*                             while a third run draws on W, which the     *)
(*                             one-payer rule cannot keep.                 *)
(*   NoCloseDrawAfterOutflows  under "None" the close draws on W after a   *)
(*                             kept run moved from W and a run drew on W,  *)
(*                             the draws are applied, and the outflow      *)
(*                             reaches the balance.                        *)
(*   NoCloseMoveAndDraw        under "None" the close moves from W and     *)
(*                             draws on W in one behavior, and the draws   *)
(*                             are applied.                                *)
(*                                                                         *)
(* Bound to: casper/src/rust/v6/gate.rs (decide), surface.rs               *)
(* (BlockPurses::free, EnvelopeFunding::limit, CloseFunding::limit),       *)
(* executor.rs (the merge of the runs, release, close_gate), settle.rs     *)
(* (charges, settle_block), rholang rev_stack/native.rs (move_rev) and     *)
(* rev_stack/reserve.rs (reservation).                                     *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS N, Balance, Escrow, Defect

ASSUME N \in Nat \ {0}
ASSUME Balance \in Nat
ASSUME Escrow \in BOOLEAN
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for
\* step 5, round 3): the defect ChargeAboveCommit is added. It was:
\* ASSUME Defect \in {"None", "OnePayer", "DrawsOnly", "CloseIgnoresMoves",
\*                    "CloseHoldsAsMade", "CloseMoveIgnoresHolds",
\*                    "EscrowCloseDraw"}
ASSUME Defect \in {"None", "OnePayer", "DrawsOnly", "CloseIgnoresMoves",
                   "CloseHoldsAsMade", "CloseMoveIgnoresHolds",
                   "EscrowCloseDraw", "ChargeAboveCommit"}

Runs == 1..N

VARIABLES commit, charge, move, draw, conflicted,
          charged, drawn, moved, freeR,
          closeHeld, closeMoved, phase

runVars == <<commit, charge, move, draw, conflicted>>
sums == <<charged, drawn, moved, freeR>>
vars == <<runVars, sums, closeHeld, closeMoved, phase>>

RECURSIVE SumOver(_, _)
SumOver(f, S) ==
  IF S = {} THEN 0
  ELSE LET i == CHOOSE x \in S : TRUE IN f[i] + SumOver(f, S \ {i})

(* Subtraction that stops at 0, as RevAmount::saturating_sub.             *)
Monus(a, b) == IF a > b THEN a - b ELSE 0

Max(a, b) == IF a >= b THEN a ELSE b

Held == SumOver(commit, Runs)
Free == Balance - Held
Draws == SumOver(draw, Runs)

Candidates == {i \in Runs : ~conflicted[i]}

RECURSIVE OnePayerKeep(_, _)
OnePayerKeep(i, debited) ==
  IF i > N THEN {}
  ELSE IF i \notin Candidates THEN OnePayerKeep(i + 1, debited)
  ELSE IF move[i] > 0 /\ debited THEN OnePayerKeep(i + 1, debited)
  ELSE {i} \cup OnePayerKeep(i + 1, debited \/ move[i] > 0)

RECURSIVE FitMoves(_, _)
FitMoves(i, room) ==
  IF i > N THEN {}
  ELSE IF i \notin Candidates THEN FitMoves(i + 1, room)
  ELSE IF move[i] <= room THEN {i} \cup FitMoves(i + 1, room - move[i])
  ELSE FitMoves(i + 1, room)

Kept ==
  CASE Defect = "OnePayer"  -> OnePayerKeep(1, FALSE)
    [] Defect = "DrawsOnly" -> Candidates
    [] OTHER                -> FitMoves(1, Free - Draws)

KeptMoves == SumOver([i \in Runs |-> IF i \in Kept THEN move[i] ELSE 0], Runs)

(* What W paid and moved at settlement.                                    *)
Spent == charged + drawn + moved

(* The close's room on W. "None": Free less all owner draws less the kept  *)
(* moves. "CloseIgnoresMoves": Free less the runs' holds (here the draws), *)
(* which is the rule of ca-canary 3c5d4fe4c.                               *)
CloseRoom ==
  IF Defect = "CloseIgnoresMoves" THEN Monus(freeR, drawn)
  ELSE Monus(freeR, drawn + moved)

(* The live balance of W during the close.                                 *)
Live == Balance - Spent - closeMoved

(* The close draws on W unless W is an escrow.                             *)
CloseDraws == ~Escrow \/ Defect = "EscrowCloseDraw"

(* The largest move out of W that the close admits.                        *)
MoveRoom ==
  IF Escrow THEN Live
  ELSE CASE Defect = "CloseHoldsAsMade"      -> Live - closeHeld
         [] Defect = "CloseMoveIgnoresHolds" -> Live
         [] OTHER                            -> Live - Max(closeHeld, CloseRoom)

Idle == [i \in Runs |-> 0]

Init ==
  /\ commit \in [Runs -> 0..Balance]
  /\ SumOver(commit, Runs) <= Balance
  /\ charge \in [Runs -> 0..Balance]
  \* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for
  \* step 5, round 3): under the defect ChargeAboveCommit the client charge
  \* of a run may exceed its commitment by 1. It was:
  \*   /\ \A i \in Runs : charge[i] <= commit[i]
  /\ \A i \in Runs :
       charge[i] <= commit[i] + (IF Defect = "ChargeAboveCommit" THEN 1 ELSE 0)
  /\ move \in [Runs -> 0..(Balance - SumOver(commit, Runs))]
  /\ draw \in [Runs -> 0..((Balance - SumOver(commit, Runs)) \div N)]
  /\ conflicted \in [Runs -> BOOLEAN]
  /\ charged = SumOver(charge, Runs)
  /\ drawn = Draws
  /\ moved = KeptMoves
  /\ freeR = Free
  /\ closeHeld = 0
  /\ closeMoved = 0
  /\ phase = "runs"

(* Settlement is done and the close starts. The run reservations are       *)
(* released. The close reads only the four sums.                           *)
Settle ==
  /\ phase = "runs"
  /\ phase' = "close"
  /\ commit' = Idle
  /\ charge' = Idle
  /\ move' = Idle
  /\ draw' = Idle
  /\ conflicted' = [i \in Runs |-> FALSE]
  /\ UNCHANGED <<sums, closeHeld, closeMoved>>

CloseDraw ==
  /\ phase = "close"
  /\ CloseDraws
  /\ \E d \in 1..Balance :
       /\ closeHeld + d <= CloseRoom
       /\ closeHeld' = closeHeld + d
  /\ UNCHANGED <<runVars, sums, closeMoved, phase>>

CloseMove ==
  /\ phase = "close"
  /\ \E m \in 1..Balance :
       /\ m <= MoveRoom
       /\ closeMoved' = closeMoved + m
  /\ UNCHANGED <<runVars, sums, closeHeld, phase>>

CloseApply ==
  /\ phase = "close"
  /\ phase' = IF Live >= closeHeld THEN "applied" ELSE "void"
  /\ UNCHANGED <<runVars, sums, closeHeld, closeMoved>>

Next == Settle \/ CloseDraw \/ CloseMove \/ CloseApply

Spec == Init /\ [][Next]_vars

Outflow == Spent + closeHeld + closeMoved

NoOverdraw == Outflow <= Balance

CloseNeverShort == phase # "void"

NoConcurrentOutflows ==
  ~(\E i, j, k \in Runs :
      /\ i # j /\ k \notin {i, j}
      /\ i \in Kept /\ j \in Kept
      /\ move[i] > 0 /\ move[j] > 0 /\ draw[k] > 0)

NoCloseDrawAfterOutflows ==
  ~(/\ phase = "applied"
    /\ closeHeld > 0
    /\ moved > 0
    /\ drawn > 0
    /\ Outflow = Balance)

NoCloseMoveAndDraw ==
  ~(/\ phase = "applied"
    /\ closeHeld > 0
    /\ closeMoved > 0)
=============================================================================
