------------------------------ MODULE OwnerShare ------------------------------
(***************************************************************************)
(* Model M2 of the ca-canary merge of 2026-11-25 (DR-139): the owner share *)
(* of a wallet among the runs of one block. It adapts the owner budget of  *)
(* NativeOwnerRefusal (DR-135) to order-then-execute.                      *)
(*                                                                         *)
(* A firing of stored code draws on the wallet W of its seal owner. Its    *)
(* bound is held against W until its run ends; then W pays what the       *)
(* firing used and the rest is released (f1r3lang-cost-accounting.tex,     *)
(* "Stored code and firings"). The n admitted runs of a block run          *)
(* concurrently from the pre-state root R0. Each run may hold at most      *)
(* free(W)/n, where free(W) is the balance of W at R0 less the gate's      *)
(* commitments on W, so the runs together never overdraw W (Decisions     *)
(* 125, 126 and 129). A firing whose bound does not fit does not fire.     *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   OwnerNoOverdraft  the holds and the debits on W never exceed free(W)  *)
(*                     at R0.                                              *)
(*   ShareFixedAtR0    every hold test of every run uses the budget        *)
(*                     free(W)/n of R0, whatever the interleaving of the   *)
(*                     runs, so play and replay test alike.                *)
(*                                                                         *)
(* Failing configurations (constant Defect):                               *)
(*   SequentialCap  each run caps its holds at the free amount of W when   *)
(*                  it starts (DR-135's R_{i-1} cap). Concurrent runs that *)
(*                  start together each see all of free(W). It refutes     *)
(*                  OwnerNoOverdraft.                                      *)
(*   LiveFree       each hold test divides the live free amount of W by n. *)
(*                  It refutes ShareFixedAtR0.                             *)
(*                                                                         *)
(* Bound to: casper/src/rust/v6/surface.rs (BlockPurses::free,             *)
(* EnvelopeFunding::limit), executor.rs (admitted_runs, reservations) and  *)
(* the branch's rholang/src/rust/interpreter/accounting/owner_funding.rs.  *)
(***************************************************************************)
EXTENDS Integers, FiniteSets

CONSTANTS
    Runs,        \* n, the number of admitted runs of the block
    MaxFree,     \* free(W) at R0 ranges over 0..MaxFree
    MaxBound,    \* each firing bound ranges over 1..MaxBound
    MaxFirings,  \* each run attempts at most MaxFirings firings
    Defect       \* "None", "SequentialCap" or "LiveFree"

ASSUME /\ Runs \in Nat \ {0}
       /\ MaxFree \in Nat
       /\ MaxBound \in Nat \ {0}
       /\ MaxFirings \in Nat
       /\ Defect \in {"None", "SequentialCap", "LiveFree"}

RunIds == 1..Runs
NoTest == -1

VARIABLES
    free0,       \* free(W) at R0
    held,        \* the bounds that each run holds on W
    debited,     \* what each finished run paid from W
    firings,     \* the firings that each run attempted
    started,     \* whether each run has started
    finished,    \* whether each run has finished
    startFree,   \* the live free amount of W when each run started
    budgetSeen   \* the budget of the last hold test of each run

vars == <<free0, held, debited, firings, started, finished, startFree, budgetSeen>>

RECURSIVE SumOver(_, _)
SumOver(f, S) ==
    IF S = {} THEN 0
    ELSE LET x == CHOOSE y \in S : TRUE IN f[x] + SumOver(f, S \ {x})

Used == SumOver(held, RunIds) + SumOver(debited, RunIds)
LiveFree == free0 - Used

Budget(r) ==
    CASE Defect = "SequentialCap" -> startFree[r]
      [] Defect = "LiveFree" -> LiveFree \div Runs
      [] OTHER -> free0 \div Runs

Init ==
    /\ free0 \in 0..MaxFree
    /\ held = [r \in RunIds |-> 0]
    /\ debited = [r \in RunIds |-> 0]
    /\ firings = [r \in RunIds |-> 0]
    /\ started = [r \in RunIds |-> FALSE]
    /\ finished = [r \in RunIds |-> FALSE]
    /\ startFree = [r \in RunIds |-> 0]
    /\ budgetSeen = [r \in RunIds |-> NoTest]

Start(r) ==
    /\ ~started[r]
    /\ started' = [started EXCEPT ![r] = TRUE]
    /\ startFree' = [startFree EXCEPT ![r] = LiveFree]
    /\ UNCHANGED <<free0, held, debited, firings, finished, budgetSeen>>

(* A firing tests its bound against the run's budget and fires only when   *)
(* the bound fits.                                                         *)
Fire(r) ==
    /\ started[r] /\ ~finished[r]
    /\ firings[r] < MaxFirings
    /\ \E bound \in 1..MaxBound :
          /\ firings' = [firings EXCEPT ![r] = @ + 1]
          /\ budgetSeen' = [budgetSeen EXCEPT ![r] = Budget(r)]
          /\ IF held[r] + bound <= Budget(r)
             THEN held' = [held EXCEPT ![r] = @ + bound]
             ELSE UNCHANGED held
    /\ UNCHANGED <<free0, debited, started, finished, startFree>>

(* The run ends: W pays what its firings used, and the rest is released.  *)
Finish(r) ==
    /\ started[r] /\ ~finished[r]
    /\ \E used \in 0..held[r] :
          /\ debited' = [debited EXCEPT ![r] = used]
          /\ held' = [held EXCEPT ![r] = 0]
    /\ finished' = [finished EXCEPT ![r] = TRUE]
    /\ UNCHANGED <<free0, firings, started, startFree, budgetSeen>>

Next == \E r \in RunIds : Start(r) \/ Fire(r) \/ Finish(r)

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ free0 \in 0..MaxFree
    /\ held \in [RunIds -> Nat]
    /\ debited \in [RunIds -> Nat]
    /\ started \in [RunIds -> BOOLEAN]
    /\ finished \in [RunIds -> BOOLEAN]

OwnerNoOverdraft == Used <= free0

ShareFixedAtR0 == \A r \in RunIds : budgetSeen[r] \in {NoTest, free0 \div Runs}

=============================================================================
