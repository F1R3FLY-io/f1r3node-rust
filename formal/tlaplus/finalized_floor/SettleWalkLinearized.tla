------------------------- MODULE SettleWalkLinearized -------------------------
(***************************************************************************)
(* The settle of the deploy register on protocol 6 (D2), with the          *)
(* linearizer's advance. Added by the ca-canary merge of 2026-11-30 (D2,   *)
(* model first). Lane K3 drafted it from the design of lane DEL            *)
(* (design-d2.md, section (c), K3-2). The coordinator changed it to the    *)
(* arbitration verdict of 2026-11-30 (change 1: the register reads the     *)
(* persisted statuses; the shape "lag" has a floor that lags the LFB). The *)
(* Rocq counterpart is SettledStateWalk.v. The model is illustrative: it   *)
(* checks three fixed shapes, and the Rocq theorems hold for every DAG.    *)
(*                                                                         *)
(* Two steps interleave. Order advances the order floor one main-chain     *)
(* block: the linearizer emits the epoch of the block, its closure minus   *)
(* the blocks already emitted (epoch_order, v6/linearizer.rs), and the     *)
(* engine fixes their records and writes the first status of the deploy   *)
(* (fix_marked keeps the first status). Finalize advances the LFB one      *)
(* main-chain block, never past the order floor, and the register settles  *)
(* the open row at the new LFB (finalization_runner.rs; the cycle waits    *)
(* for the settle, so the model takes the two as one step). The basis is   *)
(* Floor(LFB), an ancestor of the LFB (floor_of_block).                    *)
(*                                                                         *)
(* A position is modelled by the index of the epoch that emitted the       *)
(* block. Each main-chain block is the last block of its epoch, so a       *)
(* status lies at or below the LFB's position exactly when its epoch index *)
(* is at most the LFB's. Each shape has one carrier, so the order of the   *)
(* blocks inside an epoch does not change the first status.                *)
(*                                                                         *)
(* Rules (a terminal verdict is write-once, put_terminal_if_absent; no     *)
(* Included event is failed on protocol 6, so there is no Failed verdict): *)
(*   "status"      change 1: Finalized when the first status is Included   *)
(*                 at or below the LFB; Pending while it is Included above *)
(*                 the LFB; otherwise Expired when the basis is above the  *)
(*                 bound DecideAt, and Pending before it.                  *)
(*   "closure"     the state walk of design C2 from the basis, through all *)
(*                 parents (rejected by the verdict; the control of shape  *)
(*                 "lag").                                                 *)
(*   "mainparent"  the walk of the code before change 1: the recorded      *)
(*                 merge_base chain, which is the main-parent chain on     *)
(*                 protocol 6 (walk_lineage, lineage_next; the D2 control).*)
(* Both walks read and expand only blocks at or above ValidAfter.          *)
(*                                                                         *)
(* Shapes:                                                                 *)
(*   "d2"    the shape of section (a) of the design: G (0) <- base (1) <-  *)
(*           S (2) and B (3) <- M (4) <- T (5), where M has the parents    *)
(*           [S, B] and the deploy ran in B. The floor is the LFB.         *)
(*   "late"  a late side chain: the main chain G (0) <- c1 (1) <- c2 (2)   *)
(*           <- c3 (3) <- W (6), the side carrier Y (4, height 1, parent   *)
(*           G) and the side block Z (5, height 3, parent Y), where W has  *)
(*           the parents [c3, Z] and the deploy ran in Y. It breaks        *)
(*           premise P-late. The floor is the LFB.                         *)
(*   "lag"   a floor that lags the LFB: the main chain G (0) <- c1 (1) <-  *)
(*           c2 (3) <- c3 (5) <- c4 (7) <- M (8), the side chain Y (2,     *)
(*           height 1, parent G, the carrier) <- Z1 (4) <- Z2 (6), where M *)
(*           has the parents [c4, Z2]. Floor(M) = c3, so at the LFB M the  *)
(*           basis is above DecideAt and does not hold Y. P-late holds.    *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   Inv_EmittedIsClosure          the emitted set is the closure of the   *)
(*                                 order floor (design F4)                 *)
(*   Inv_PositionsFollowEmission   a block's position is at or below the   *)
(*                                 LFB's exactly when the block lies in    *)
(*                                 the closure of the LFB                  *)
(*   Inv_FinalizedIffExecuted      Finalized exactly when a block of the   *)
(*                                 closure of the LFB, at or above         *)
(*                                 ValidAfter, ran the deploy              *)
(*   Inv_NeverExpiredWhenExecuted  an Expired verdict never names a deploy *)
(*                                 that an emitted block ran               *)
(*                                                                         *)
(* Configurations:                                                         *)
(*   SettleWalkLinearized.cfg                   "d2", "status": all hold   *)
(*   SettleWalkLinearizedFloorLag.cfg           "lag", "status": all hold  *)
(*   SettleWalkLinearizedMainParentUnsafe.cfg   "d2", "mainparent":        *)
(*                                 violates Inv_FinalizedIffExecuted (D2)  *)
(*   SettleWalkLinearizedLateSideChainUnsafe.cfg  "late", "status":        *)
(*                                 violates Inv_NeverExpiredWhenExecuted   *)
(*                                 (the residual without P-late)           *)
(*   SettleWalkLinearizedFloorLagClosureUnsafe.cfg  "lag", "closure":      *)
(*                                 violates Inv_NeverExpiredWhenExecuted   *)
(*                                 (a walk from the basis misses a carrier *)
(*                                 that the LFB holds)                     *)
(***************************************************************************)
EXTENDS Naturals, Sequences

CONSTANTS Shape, Rule

ASSUME Shape \in {"d2", "late", "lag"}
ASSUME Rule \in {"status", "closure", "mainparent"}

Sig == 0

\* Shape "d2": G (0) <- base (1) <- S (2), base (1) <- B (3), M (4) has the
\* parents [S, B], T (5) has the parent M.
D2Parents(b) ==
  CASE b = 1 -> <<0>> [] b = 2 -> <<1>> [] b = 3 -> <<1>> [] b = 4 -> <<2, 3>>
    [] b = 5 -> <<4>> [] OTHER -> << >>

D2Height(b) ==
  CASE b = 1 -> 1 [] b = 2 -> 2 [] b = 3 -> 2 [] b = 4 -> 3 [] b = 5 -> 4 [] OTHER -> 0

\* Shape "late": the main chain G (0) <- c1 (1) <- c2 (2) <- c3 (3), the side
\* carrier Y (4) on G, the side block Z (5) on Y, and W (6) with the parents
\* [c3, Z].
LateParents(b) ==
  CASE b = 1 -> <<0>> [] b = 2 -> <<1>> [] b = 3 -> <<2>> [] b = 4 -> <<0>>
    [] b = 5 -> <<4>> [] b = 6 -> <<3, 5>> [] OTHER -> << >>

LateHeight(b) ==
  CASE b = 1 -> 1 [] b = 2 -> 2 [] b = 3 -> 3 [] b = 4 -> 1 [] b = 5 -> 3
    [] b = 6 -> 4 [] OTHER -> 0

\* Shape "lag": the main chain G (0) <- c1 (1) <- c2 (3) <- c3 (5) <- c4 (7),
\* the side chain G (0) <- Y (2) <- Z1 (4) <- Z2 (6), and M (8) with the
\* parents [c4, Z2].
LagParents(b) ==
  CASE b = 1 -> <<0>> [] b = 2 -> <<0>> [] b = 3 -> <<1>> [] b = 4 -> <<2>>
    [] b = 5 -> <<3>> [] b = 6 -> <<4>> [] b = 7 -> <<5>> [] b = 8 -> <<7, 6>>
    [] OTHER -> << >>

LagHeight(b) ==
  CASE b = 1 -> 1 [] b = 2 -> 1 [] b = 3 -> 2 [] b = 4 -> 2 [] b = 5 -> 3
    [] b = 6 -> 3 [] b = 7 -> 4 [] b = 8 -> 5 [] OTHER -> 0

\* floor_of_block in shape "lag": an ancestor of the block on the main chain.
LagFloor(b) ==
  CASE b = 1 -> 0 [] b = 3 -> 1 [] b = 5 -> 3 [] b = 7 -> 3 [] b = 8 -> 5 [] OTHER -> 0

Blocks ==
  CASE Shape = "d2" -> 0..5 [] Shape = "late" -> 0..6 [] Shape = "lag" -> 0..8

ParentSeq(b) ==
  CASE Shape = "d2" -> D2Parents(b) [] Shape = "late" -> LateParents(b)
    [] Shape = "lag" -> LagParents(b)

Height(b) ==
  CASE Shape = "d2" -> D2Height(b) [] Shape = "late" -> LateHeight(b)
    [] Shape = "lag" -> LagHeight(b)

Carrier == CASE Shape = "d2" -> 3 [] Shape = "late" -> 4 [] Shape = "lag" -> 2

Ran(b) == IF b = Carrier THEN {Sig} ELSE {}

MainChain ==
  CASE Shape = "d2" -> <<0, 1, 2, 4, 5>>
    [] Shape = "late" -> <<0, 1, 2, 3, 6>>
    [] Shape = "lag" -> <<0, 1, 3, 5, 7, 8>>

\* The basis of a settle: the floor of the LFB. Only shape "lag" lags.
Floor(b) == IF Shape = "lag" THEN LagFloor(b) ELSE b

ValidAfter == 0

DecideAt == CASE Shape = "d2" -> 3 [] Shape = "late" -> 2 [] Shape = "lag" -> 2

Range(s) == {s[i] : i \in 1..Len(s)}

RECURSIVE Closure(_)
Closure(b) == {b} \cup UNION {Closure(p) : p \in Range(ParentSeq(b))}

Step(b) ==
  IF Rule = "closure" THEN Range(ParentSeq(b))
  ELSE IF Len(ParentSeq(b)) > 0 THEN {ParentSeq(b)[1]} ELSE {}

RECURSIVE Reach(_)
Reach(b) == IF Height(b) < ValidAfter THEN {} ELSE {b} \cup UNION {Reach(p) : p \in Step(b)}

VARIABLES orderIndex, lfbIndex, emitted, epochOf, firstStatus, verdict

vars == <<orderIndex, lfbIndex, emitted, epochOf, firstStatus, verdict>>

Lfb == MainChain[lfbIndex]

\* The settle of the open row at the LFB with index i. firstStatus is the
\* epoch index of the first record that ran the deploy, or 0 for none.
Settle(i, old) ==
  LET basis == Floor(MainChain[i]) IN
  IF old # "Pending" THEN old
  ELSE IF Rule = "status"
       THEN IF firstStatus # 0 /\ firstStatus <= i THEN "Finalized"
            ELSE IF firstStatus # 0 THEN "Pending"
            ELSE IF Height(basis) > DecideAt THEN "Expired"
            ELSE "Pending"
       ELSE IF \E x \in Reach(basis) : Sig \in Ran(x) THEN "Finalized"
            ELSE IF Height(basis) > DecideAt THEN "Expired"
            ELSE "Pending"

Init ==
  /\ orderIndex = 1
  /\ lfbIndex = 1
  /\ emitted = Closure(MainChain[1])
  /\ epochOf = [b \in Closure(MainChain[1]) |-> 1]
  /\ firstStatus = 0
  /\ verdict = "Pending"

Order ==
  /\ orderIndex < Len(MainChain)
  /\ LET next == orderIndex + 1
         epoch == Closure(MainChain[next]) \ emitted
     IN /\ orderIndex' = next
        /\ emitted' = emitted \cup epoch
        /\ epochOf' = [b \in emitted \cup epoch |-> IF b \in epoch THEN next ELSE epochOf[b]]
        /\ firstStatus' = IF firstStatus = 0 /\ \E x \in epoch : Sig \in Ran(x)
                          THEN next ELSE firstStatus
  /\ UNCHANGED <<lfbIndex, verdict>>

Finalize ==
  /\ lfbIndex < orderIndex
  /\ lfbIndex' = lfbIndex + 1
  /\ verdict' = Settle(lfbIndex + 1, verdict)
  /\ UNCHANGED <<orderIndex, emitted, epochOf, firstStatus>>

Next == Order \/ Finalize

Spec == Init /\ [][Next]_vars

ExecutedUpToLfb == \E x \in Closure(Lfb) : Sig \in Ran(x) /\ Height(x) >= ValidAfter

TypeOK ==
  /\ orderIndex \in 1..Len(MainChain)
  /\ lfbIndex \in 1..orderIndex
  /\ emitted \subseteq Blocks
  /\ DOMAIN epochOf = emitted
  /\ \A b \in emitted : epochOf[b] \in 1..orderIndex
  /\ firstStatus \in 0..orderIndex
  /\ verdict \in {"Pending", "Finalized", "Expired"}

Inv_EmittedIsClosure == emitted = Closure(MainChain[orderIndex])

Inv_PositionsFollowEmission ==
  \A b \in emitted : (epochOf[b] <= lfbIndex) <=> (b \in Closure(Lfb))

Inv_FinalizedIffExecuted == (verdict = "Finalized") <=> ExecutedUpToLfb

Inv_NeverExpiredWhenExecuted ==
  (verdict = "Expired") => ~(\E x \in emitted : Sig \in Ran(x))
===============================================================================
