-------------------------- MODULE DelegationEscrow --------------------------
(***************************************************************************)
(* DelegationEscrow, ca-canary merge of 2026-11-25 (DR-139 item 13): the *)
(* delegation of validator stake on PoSV6, with each delegation held on a *)
(* native escrow account of the pair (delegator, validator).              *)
(*                                                                         *)
(* A delegator moves REV from its own wallet to the escrow of a pair at    *)
(* the top level of its own deployment (D70, r28:1067), and the native    *)
(* answers with a receipt (D72, D84). PoS records the receipt as a        *)
(* pending registration. The close admits a registration only if the    *)
(* receipt is unspent, the escrow covers the pair's committed stake plus *)
(* the amount, the validator has a positive bond and is not withdrawing,  *)
(* the maximum effective bond allows it, and the delegator cap allows it. *)
(* The close then returns the escrow's unbacked REV to the delegator     *)
(* (FX-11 decision 6). An undelegation moves stake to a pending entry    *)
(* that unlocks after the cooldown. Its completion queues a payment that *)
(* the close makes to the delegator, never to the caller (D73, D87).     *)
(* Only PoS's admin name moves REV out of an escrow (D54, D72; F:308).   *)
(* A slash moves the bond (with a withdrawn stake in quarantine) and the  *)
(* active and pending delegated stake to the compute wallet (F:435).     *)
(*                                                                         *)
(* One step is one deployment's run or one close (r28:774-781). The      *)
(* cost of the close is measured (close_bound_spec.rs), not modelled.    *)
(*                                                                         *)
(* Invariants and action properties: see section 2.4 of the lane J         *)
(* design. Defect selects one negative control; one failing configuration  *)
(* refutes each invariant and action property, except TypeOK and           *)
(* BondHoldsStake.                                                         *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, Sequences, TLC

CONSTANTS Delegators, Validators, InitWallet, SelfBond, MinDelegation,
          MaxEffective, Cap, Epoch, MaxBlock, MaxReceipts, MaxRegs, Defect

Defects == {"None", "SlashToNowhere", "SkipCover", "ReleaseToCaller",
            "EarlyRelease", "SlashMissesPending", "SkipWithdrawn",
            "SlashWholeEscrow", "OpenAdmin", "NoSpentSet", "PayTwice",
            "PendingCounts", "NoCap"}
ASSUME Defect \in Defects /\ InitWallet > 0 /\ SelfBond > 0
       /\ MinDelegation > 0 /\ Cap > 0 /\ Epoch > 0

Pairs    == Delegators \X Validators
Receipts == 1..MaxReceipts
Amounts  == 1..InitWallet
NoPair   == <<"none", "none">>
NoEntry  == [amt |-> 0, unlock |-> 0]
NoQueue  == [amt |-> 0, payee |-> "none", unlock |-> 0]
Symmetry == Permutations(Delegators) \cup Permutations(Validators)

VARIABLES wallet, vwallet, bond, selfBond, quarantined, withdrawing,
          evidenced, escrow, compute, active, totals, pending, queued,
          minted, nextReceipt, spent, credited, regs, block, paid,
          paidOut, completed

vars == <<wallet, vwallet, bond, selfBond, quarantined, withdrawing,
          evidenced, escrow, compute, active, totals, pending, queued,
          minted, nextReceipt, spent, credited, regs, block, paid,
          paidOut, completed>>
ledgerVars == <<active, totals, pending, queued, spent, credited, regs>>
nativeVars == <<wallet, vwallet, bond, escrow, compute, minted, nextReceipt>>
posVars    == <<selfBond, quarantined, withdrawing, evidenced, block>>
ghostVars  == <<paidOut, completed>>

RECURSIVE SumSet(_, _)
SumSet(f, S) == IF S = {} THEN 0
                ELSE LET x == CHOOSE y \in S : TRUE IN f[x] + SumSet(f, S \ {x})
Max(a, b) == IF a >= b THEN a ELSE b

Total   == SumSet(wallet, Delegators) + SumSet(vwallet, Validators)
           + SumSet(bond, Validators) + SumSet(escrow, Pairs) + compute
Genesis == Cardinality(Delegators) * InitWallet
           + Cardinality(Validators) * SelfBond
Committed(p) == active[p] + pending[p].amt + queued[p].amt
Delegated(v) == SumSet([d \in Delegators |-> active[<<d, v>>]], Delegators)
Members(v)   == {d \in Delegators : active[<<d, v>>] > 0}
Weight(v)    == IF selfBond[v] > 0 THEN selfBond[v] + totals[v] ELSE 0

NoPayment == paid' = {}

Init ==
  /\ wallet = [d \in Delegators |-> InitWallet]
  /\ vwallet = [v \in Validators |-> 0]
  /\ bond = [v \in Validators |-> SelfBond]
  /\ selfBond = [v \in Validators |-> SelfBond]
  /\ quarantined = [v \in Validators |-> 0]
  /\ withdrawing = {} /\ evidenced = {}
  /\ escrow = [p \in Pairs |-> 0] /\ compute = 0
  /\ active = [p \in Pairs |-> 0] /\ totals = [v \in Validators |-> 0]
  /\ pending = [p \in Pairs |-> NoEntry]
  /\ queued = [p \in Pairs |-> NoQueue]
  /\ minted = [r \in Receipts |-> NoPair] /\ nextReceipt = 1
  /\ spent = {} /\ credited = [r \in Receipts |-> 0] /\ regs = <<>>
  /\ block = 0 /\ paid = {}
  /\ paidOut = [p \in Pairs |-> 0] /\ completed = [p \in Pairs |-> 0]

\* rho:rev:bond "delegate": a journalled move in the delegator's own run.
Deposit(d, v, a) ==
  /\ nextReceipt <= MaxReceipts /\ a <= wallet[d]
  /\ wallet' = [wallet EXCEPT ![d] = @ - a]
  /\ escrow' = [escrow EXCEPT ![<<d, v>>] = @ + a]
  /\ minted' = [minted EXCEPT ![nextReceipt] = <<d, v>>]
  /\ nextReceipt' = nextReceipt + 1
  /\ NoPayment
  /\ UNCHANGED <<vwallet, bond, compute>> /\ UNCHANGED ledgerVars
  /\ UNCHANGED posVars /\ UNCHANGED ghostVars

\* PoS "delegate": any holder of a receipt can present it, any number of times.
Register(r, a) ==
  /\ minted[r] # NoPair /\ Len(regs) < MaxRegs
  /\ regs' = Append(regs, [r |-> r, p |-> minted[r], amt |-> a])
  /\ NoPayment
  /\ UNCHANGED nativeVars /\ UNCHANGED posVars /\ UNCHANGED ghostVars
  /\ UNCHANGED <<active, totals, pending, queued, spent, credited>>

Undelegate(p, a) ==
  /\ a <= active[p] /\ pending[p].amt = 0
  /\ active' = [active EXCEPT ![p] = @ - a]
  /\ totals' = IF Defect = "PendingCounts" THEN totals
               ELSE [totals EXCEPT ![p[2]] = @ - a]
  /\ pending' = [pending EXCEPT ![p] = [amt |-> a, unlock |-> block + Epoch]]
  /\ NoPayment
  /\ UNCHANGED nativeVars /\ UNCHANGED posVars /\ UNCHANGED ghostVars
  /\ UNCHANGED <<queued, spent, credited, regs>>

\* c presents the handle of p[1]; a handle is a name and can be shared.
CompleteUndelegate(c, p) ==
  /\ pending[p].amt > 0
  /\ Defect = "EarlyRelease" \/ block >= pending[p].unlock
  /\ queued' = [queued EXCEPT ![p] =
        [amt |-> @.amt + pending[p].amt,
         payee |-> IF Defect = "ReleaseToCaller" THEN c ELSE p[1],
         unlock |-> Max(@.unlock, pending[p].unlock)]]
  /\ pending' = [pending EXCEPT ![p] = NoEntry]
  /\ completed' = [completed EXCEPT ![p] = @ + pending[p].amt]
  /\ NoPayment /\ UNCHANGED paidOut
  /\ UNCHANGED nativeVars /\ UNCHANGED posVars
  /\ UNCHANGED <<active, totals, spent, credited, regs>>

Withdraw(v) ==
  /\ v \notin withdrawing /\ selfBond[v] > 0
  /\ withdrawing' = withdrawing \cup {v}
  /\ pending' = [p \in Pairs |->
        IF p[2] = v /\ active[p] > 0
        THEN [amt |-> pending[p].amt + active[p],
              unlock |-> Max(pending[p].unlock, block + Epoch)]
        ELSE pending[p]]
  /\ active' = [p \in Pairs |-> IF p[2] = v THEN 0 ELSE active[p]]
  /\ totals' = [totals EXCEPT ![v] = 0]
  /\ NoPayment
  /\ UNCHANGED nativeVars /\ UNCHANGED ghostVars
  /\ UNCHANGED <<selfBond, quarantined, evidenced, block>>
  /\ UNCHANGED <<queued, spent, credited, regs>>

UserRelease(c, p, a) ==               \* only under OpenAdmin
  /\ Defect = "OpenAdmin" /\ a \in 1..escrow[p]
  /\ escrow' = [escrow EXCEPT ![p] = @ - a]
  /\ wallet' = [wallet EXCEPT ![c] = @ + a]
  /\ paid' = {[p |-> p, payee |-> c, unlock |-> 0, at |-> block]}
  /\ UNCHANGED <<vwallet, bond, compute, minted, nextReceipt>>
  /\ UNCHANGED ledgerVars /\ UNCHANGED posVars /\ UNCHANGED ghostVars

\* One step of the close's fold over the registrations (in queue order).
RECURSIVE Settle(_, _, _)
Settle(s, q, esc) ==
  IF q = <<>> THEN s ELSE
  LET g == Head(q)  p == g.p  v == p[2]
      fresh   == Defect = "NoSpentSet" \/ g.r \notin s.spent
      covered == Defect = "SkipCover"
                 \/ s.active[p] + pending[p].amt + g.amt <= esc[p]
      capOk   == Defect = "NoCap" \/ s.active[p] > 0
                 \/ Cardinality({d \in Delegators : s.active[<<d, v>>] > 0}) < Cap
      admit   == /\ fresh /\ covered /\ capOk /\ g.amt >= MinDelegation
                 /\ selfBond[v] > 0 /\ v \notin withdrawing
                 /\ selfBond[v] + s.totals[v] + g.amt <= MaxEffective
      s1 == [s EXCEPT
               !.spent    = IF Defect = "NoSpentSet" THEN @ ELSE @ \cup {g.r},
               !.active   = IF admit THEN [@ EXCEPT ![p] = @ + g.amt] ELSE @,
               !.totals   = IF admit THEN [@ EXCEPT ![v] = @ + g.amt] ELSE @,
               !.credited = IF admit THEN [@ EXCEPT ![g.r] = @ + 1] ELSE @]
  IN Settle(s1, Tail(q), esc)

Close ==
  /\ block < MaxBlock
  /\ LET due  == {p \in Pairs : queued[p].amt > 0}
         esc1 == [p \in Pairs |-> escrow[p] - queued[p].amt]
         toD(d) == SumSet([p \in Pairs |->
                     IF queued[p].payee = d THEN queued[p].amt ELSE 0], Pairs)
         s == Settle([active |-> active, totals |-> totals,
                      spent |-> spent, credited |-> credited], regs, esc1)
         touched == {regs[i].p : i \in 1..Len(regs)}
         excess(p) == IF p \in touched /\ esc1[p] > s.active[p] + pending[p].amt
                      THEN esc1[p] - s.active[p] - pending[p].amt ELSE 0
         swept(d) == SumSet([p \in Pairs |-> IF p[1] = d THEN excess(p) ELSE 0], Pairs)
     IN /\ escrow' = [p \in Pairs |-> esc1[p] - excess(p)]
        /\ wallet' = [d \in Delegators |-> wallet[d] + toD(d) + swept(d)]
        /\ active' = s.active /\ totals' = s.totals
        /\ spent' = s.spent /\ credited' = s.credited
        /\ queued' = IF Defect = "PayTwice" THEN queued
                     ELSE [p \in Pairs |-> NoQueue]
        /\ regs' = <<>>
        /\ paid' = {[p |-> p, payee |-> queued[p].payee,
                     unlock |-> queued[p].unlock, at |-> block] : p \in due}
                   \cup {[p |-> p, payee |-> p[1], unlock |-> 0, at |-> block]
                         : p \in {q \in touched : excess(q) > 0}}
        /\ paidOut' = [p \in Pairs |-> paidOut[p] + queued[p].amt]
        /\ block' = block + 1
  /\ UNCHANGED <<vwallet, bond, compute, minted, nextReceipt, pending>>
  /\ UNCHANGED <<selfBond, quarantined, withdrawing, evidenced, completed>>

EpochMove(v) ==
  /\ v \in withdrawing /\ selfBond[v] > 0
  /\ quarantined' = [quarantined EXCEPT ![v] = @ + selfBond[v]]
  /\ selfBond' = [selfBond EXCEPT ![v] = 0]
  /\ NoPayment
  /\ UNCHANGED nativeVars /\ UNCHANGED ledgerVars /\ UNCHANGED ghostVars
  /\ UNCHANGED <<withdrawing, evidenced, block>>

ReleaseValidator(v) ==
  /\ quarantined[v] > 0 /\ quarantined[v] <= bond[v]
  /\ bond' = [bond EXCEPT ![v] = @ - quarantined[v]]
  /\ vwallet' = [vwallet EXCEPT ![v] = @ + quarantined[v]]
  /\ quarantined' = [quarantined EXCEPT ![v] = 0]
  /\ NoPayment
  /\ UNCHANGED <<wallet, escrow, compute, minted, nextReceipt>>
  /\ UNCHANGED ledgerVars /\ UNCHANGED ghostVars
  /\ UNCHANGED <<selfBond, withdrawing, evidenced, block>>

Slash(v) ==
  /\ v \notin evidenced
  /\ LET taken(p) == IF p[2] # v THEN 0
                     ELSE IF Defect = "SlashWholeEscrow" THEN escrow[p]
                     ELSE active[p] + (IF Defect = "SlashMissesPending"
                                       THEN 0 ELSE pending[p].amt)
         stake == selfBond[v] + quarantined[v]
         delegatedAtRisk == SumSet([p \in Pairs |-> taken(p)], Pairs)
         noop == IF Defect = "SkipWithdrawn" THEN selfBond[v] = 0
                 ELSE stake + delegatedAtRisk = 0
     IN IF noop
        THEN /\ evidenced' = evidenced \cup {v} /\ NoPayment
             /\ UNCHANGED nativeVars /\ UNCHANGED ledgerVars
             /\ UNCHANGED <<selfBond, quarantined, withdrawing, block>>
             /\ UNCHANGED ghostVars
        ELSE /\ escrow' = [p \in Pairs |-> escrow[p] - taken(p)]
             /\ compute' = IF Defect = "SlashToNowhere" THEN compute
                           ELSE compute + stake + delegatedAtRisk
             /\ bond' = [bond EXCEPT ![v] = @ - stake]
             /\ selfBond' = [selfBond EXCEPT ![v] = 0]
             /\ quarantined' = [quarantined EXCEPT ![v] = 0]
             /\ active' = [p \in Pairs |-> IF p[2] = v THEN 0 ELSE active[p]]
             /\ pending' = [p \in Pairs |->
                  IF p[2] = v /\ Defect # "SlashMissesPending"
                  THEN NoEntry ELSE pending[p]]
             /\ totals' = [totals EXCEPT ![v] = 0]
             /\ evidenced' = evidenced \cup {v}
             /\ NoPayment
             /\ UNCHANGED <<wallet, vwallet, minted, nextReceipt>>
             /\ UNCHANGED <<queued, spent, credited, regs, withdrawing, block>>
             /\ UNCHANGED ghostVars

Next ==
  \/ \E d \in Delegators, v \in Validators, a \in Amounts : Deposit(d, v, a)
  \/ \E r \in Receipts, a \in Amounts : Register(r, a)
  \/ \E p \in Pairs, a \in Amounts : Undelegate(p, a)
  \/ \E c \in Delegators, p \in Pairs : CompleteUndelegate(c, p)
  \/ \E v \in Validators : Withdraw(v) \/ EpochMove(v)
                           \/ ReleaseValidator(v) \/ Slash(v)
  \/ \E c \in Delegators, p \in Pairs, a \in Amounts : UserRelease(c, p, a)
  \/ Close

Spec == Init /\ [][Next]_vars

TypeOK ==
  /\ wallet \in [Delegators -> Nat] /\ vwallet \in [Validators -> Nat]
  /\ bond \in [Validators -> Nat] /\ selfBond \in [Validators -> Nat]
  /\ quarantined \in [Validators -> Nat]
  /\ withdrawing \subseteq Validators /\ evidenced \subseteq Validators
  /\ escrow \in [Pairs -> Nat] /\ compute \in Nat
  /\ active \in [Pairs -> Nat] /\ totals \in [Validators -> Nat]
  /\ pending \in [Pairs -> [amt : Nat, unlock : Nat]]
  /\ queued \in [Pairs -> [amt : Nat, payee : Delegators \cup {"none"},
                           unlock : Nat]]
  /\ minted \in [Receipts -> Pairs \cup {NoPair}]
  /\ nextReceipt \in 1..(MaxReceipts + 1)
  /\ spent \subseteq Receipts /\ credited \in [Receipts -> Nat]
  /\ regs \in Seq([r : Receipts, p : Pairs, amt : Amounts])
  /\ Len(regs) <= MaxRegs
  /\ block \in 0..MaxBlock
  /\ paid \subseteq [p : Pairs, payee : Delegators, unlock : Nat,
                     at : 0..MaxBlock]
  /\ paidOut \in [Pairs -> Nat] /\ completed \in [Pairs -> Nat]

Conservation        == Total = Genesis
EscrowCovers        == \A p \in Pairs : escrow[p] >= Committed(p)
ReleaseToOwner      == \A e \in paid : e.payee = e.p[1]
ReleaseAfterUnlock  == \A e \in paid : e.at >= e.unlock
SlashTakesExposure  == \A v \in evidenced :
                         /\ bond[v] = 0
                         /\ \A d \in Delegators : active[<<d, v>>] = 0
                                                  /\ pending[<<d, v>>].amt = 0
ReceiptOnce         == \A r \in Receipts : credited[r] <= 1
PaidWithinCompleted == \A p \in Pairs : paidOut[p] <= completed[p]
EffectiveWeight     == \A v \in Validators :
                         Weight(v) = IF selfBond[v] > 0
                                     THEN selfBond[v] + Delegated(v) ELSE 0
DelegatorCap        == \A v \in Validators : Cardinality(Members(v)) <= Cap
BondHoldsStake      == \A v \in Validators :
                         bond[v] = selfBond[v] + quarantined[v]

AdminStep ==
  \/ Close
  \/ \E v \in Validators : EpochMove(v) \/ ReleaseValidator(v) \/ Slash(v)

OnlyAdminMoves ==
  [][\A p \in Pairs : escrow'[p] < escrow[p] => AdminStep]_vars

SlashTakesOnlyExposure ==
  [][evidenced' # evidenced =>
       \A p \in Pairs : escrow'[p] + active[p] + pending[p].amt >= escrow[p]]_vars
=============================================================================
