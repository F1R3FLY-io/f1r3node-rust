---------------------------- MODULE CanonicalOrder ----------------------------
(***************************************************************************)
(* Model M4 of the ca-canary merge of 2026-11-25 (DR-139): the canonical  *)
(* order in which protocol 6 folds the gate over the blocks of the DAG.   *)
(*                                                                         *)
(* Order-then-execute fixes the order of the blocks before it runs them.  *)
(* As the order floor (the last finalized block) advances along the main  *)
(* chain, the linearizer emits, for each new main-chain block from the    *)
(* oldest to the newest, the ancestors of that block that it has not     *)
(* emitted yet. It emits them in a topological order that breaks ties by  *)
(* block number and then by hash (casper/src/rust/v6/linearizer.rs,       *)
(* epoch_order and Linearizer::advance). The executor runs the blocks in  *)
(* that order, and the gate of each block reads the state that the blocks *)
(* before it left (f1r3lang-cost-accounting.tex, F:325).                   *)
(*                                                                         *)
(* Two validators receive the blocks in different orders and see the      *)
(* order floor advance in different steps. Each emits the order and folds *)
(* the gate over it. Each block other than genesis holds one envelope     *)
(* that needs one unit of REV from the same wallet.                       *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   TopologicalOrder  a block follows its parents in the emitted order.  *)
(*   EachBlockOnce     no block is emitted twice.                          *)
(*   Complete          every ancestor of the final floor is emitted.       *)
(*   StepIndependence  both validators emit the same order.                *)
(*   ReplayAgreement   both validators reach the same gate verdicts.       *)
(*                                                                         *)
(* Failing configurations (constant Defect), one for each invariant:      *)
(*   SortByHash        an epoch is sorted by hash alone, so a block can   *)
(*                     come before its parent.                             *)
(*   ForgetFresh       a later epoch of one advance ignores the blocks    *)
(*                     that an earlier epoch of the same advance emitted.  *)
(*   MainChainOnly     only the main-chain blocks are emitted.             *)
(*   JumpEpoch         an advance emits one epoch for its new floor, so   *)
(*                     the order depends on the steps of the advance.     *)
(*   NonCanonicalFold  the gate folds in the order of arrival.             *)
(*                                                                         *)
(* All variables are fixed in the initial state, and TLC checks every     *)
(* scenario. Bound to: casper/src/rust/v6/linearizer.rs (epoch_order,     *)
(* Linearizer::advance) and                                                *)
(* casper/src/rust/engine/multi_parent_casper/finalization_runner.rs.     *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, Sequences

CONSTANTS
    NB,          \* blocks 1..NB; block 1 is genesis, which is emitted at the start
    MaxBalance,  \* the pre-state balance of the wallet ranges over 0..MaxBalance
    Defect       \* "None", "SortByHash", "ForgetFresh", "MainChainOnly", "JumpEpoch"
                 \* or "NonCanonicalFold"

ASSUME /\ NB \in Nat /\ NB >= 2
       /\ MaxBalance \in Nat
       /\ Defect \in {"None", "SortByHash", "ForgetFresh", "MainChainOnly", "JumpEpoch",
                      "NonCanonicalFold"}

Blocks == 1..NB
Genesis == 1
Tip == NB
NonGenesis == 2..NB
Validators == {"v1", "v2"}

VARIABLES
    mainParent,  \* the first parent of each block other than genesis
    extra,       \* the other parents of each block other than genesis
    hash,        \* the hash of each block, as a rank
    balance,     \* the pre-state balance of the wallet
    arrival,     \* the order in which each validator received the blocks
    steps        \* the floors that each validator saw, along the main chain

vars == <<mainParent, extra, hash, balance, arrival, steps>>

Range(s) == {s[i] : i \in DOMAIN s}
Max(S) == CHOOSE x \in S : \A y \in S : y <= x

Parents(b) == IF b = Genesis THEN {} ELSE {mainParent[b]} \cup extra[b]

RECURSIVE Number(_)
Number(b) == IF b = Genesis THEN 0 ELSE 1 + Max({Number(p) : p \in Parents(b)})

RECURSIVE Ancestors(_)
Ancestors(b) == {b} \cup UNION {Ancestors(p) : p \in Parents(b)}

(* The main chain from the oldest block after genesis to the tip.         *)
RECURSIVE ChainTo(_)
ChainTo(b) == IF b = Genesis THEN <<>> ELSE Append(ChainTo(mainParent[b]), b)
MainChain == ChainTo(Tip)

(* The order of the ready set: block number, then hash.                   *)
Before(b, c) == \/ Number(b) < Number(c)
                \/ Number(b) = Number(c) /\ hash[b] < hash[c]
FirstReady(S) == CHOOSE b \in S : \A c \in S \ {b} : Before(b, c)
FirstHash(S) == CHOOSE b \in S : \A c \in S \ {b} : hash[b] < hash[c]

(* epoch_order: Kahn's algorithm over the members of an epoch.            *)
RECURSIVE Kahn(_, _)
Kahn(rest, acc) ==
    IF rest = {} THEN acc
    ELSE LET ready == {b \in rest : Parents(b) \cap rest = {}}
             pick == IF Defect = "SortByHash" THEN FirstHash(rest) ELSE FirstReady(ready)
         IN Kahn(rest \ {pick}, Append(acc, pick))

EpochOrder(m, seen) ==
    IF Defect = "MainChainOnly"
    THEN IF m \in seen THEN <<>> ELSE <<m>>
    ELSE Kahn(Ancestors(m) \ seen, <<>>)

(* Linearizer::advance, applied at each floor that the validator saw.     *)
(* Within one advance, the blocks emitted by its earlier epochs (fresh)   *)
(* count as seen.                                                          *)
RECURSIVE EmitFrom(_, _, _, _, _)
EmitFrom(v, i, emitted, fresh, out) ==
    IF i > Len(MainChain) THEN out
    ELSE LET m == MainChain[i]
             ends == m \in steps[v]
         IN IF Defect = "JumpEpoch"
            THEN IF ends
                 THEN LET e == EpochOrder(m, emitted)
                      IN EmitFrom(v, i + 1, emitted \cup Range(e), {}, out \o e)
                 ELSE EmitFrom(v, i + 1, emitted, fresh, out)
            ELSE LET seen == IF Defect = "ForgetFresh" THEN emitted ELSE emitted \cup fresh
                     e == EpochOrder(m, seen)
                     now == fresh \cup Range(e)
                 IN IF ends
                    THEN EmitFrom(v, i + 1, emitted \cup now, {}, out \o e)
                    ELSE EmitFrom(v, i + 1, emitted, now, out \o e)

Emitted(v) == EmitFrom(v, 1, {Genesis}, {}, <<>>)

(* The gate folds over the emitted order, or over the arrival order with  *)
(* the defect. An envelope is admitted while the balance covers it.       *)
FoldOrder(v) ==
    IF Defect = "NonCanonicalFold"
    THEN SelectSeq(arrival[v], LAMBDA b : b \in Range(Emitted(v)))
    ELSE Emitted(v)

Position(s, b) == CHOOSE i \in DOMAIN s : s[i] = b

Verdicts(v) == [b \in Range(FoldOrder(v)) |-> Position(FoldOrder(v), b) <= balance]

(* The arrival orders: every block arrives after its parents.             *)
ArrivalOrders ==
    {s \in [1..(NB - 1) -> NonGenesis] :
        /\ Range(s) = NonGenesis
        /\ \A i, j \in DOMAIN s : s[j] \in Parents(s[i]) => j < i}

Init ==
    /\ mainParent \in {f \in [NonGenesis -> Blocks] : \A b \in NonGenesis : f[b] < b}
    /\ extra \in {f \in [NonGenesis -> SUBSET Blocks] :
                     \A b \in NonGenesis : f[b] \subseteq (1..(b - 1)) \ {mainParent[b]}}
    /\ hash \in {f \in [Blocks -> Blocks] :
                    /\ f[Genesis] = 1
                    /\ \A b, c \in Blocks : b # c => f[b] # f[c]}
    /\ balance \in 0..MaxBalance
    /\ arrival \in [Validators -> ArrivalOrders]
    /\ steps \in [Validators -> {S \in SUBSET Range(MainChain) : Tip \in S}]

Next == UNCHANGED vars

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ balance \in 0..MaxBalance
    /\ \A v \in Validators : Range(Emitted(v)) \subseteq NonGenesis

TopologicalOrder ==
    \A v \in Validators :
        LET s == Emitted(v)
        IN \A i, j \in DOMAIN s : s[j] \in Parents(s[i]) => j < i

EachBlockOnce ==
    \A v \in Validators :
        LET s == Emitted(v)
        IN \A i, j \in DOMAIN s : i # j => s[i] # s[j]

Complete ==
    \A v \in Validators : Range(Emitted(v)) = Ancestors(Tip) \ {Genesis}

StepIndependence == Emitted("v1") = Emitted("v2")

ReplayAgreement == Verdicts("v1") = Verdicts("v2")

=============================================================================
