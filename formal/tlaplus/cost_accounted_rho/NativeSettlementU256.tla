------------------------- MODULE NativeSettlementU256 -------------------------
(***************************************************************************)
(* Model M5 of the ca-canary merge of 2026-11-25 (DR-139): native REV     *)
(* settlement with 256-bit token amounts.                                  *)
(*                                                                         *)
(* REV lives in native wallet cells (REV stacks). Each admitted envelope  *)
(* pays its COMM phlo to the proposer and its stored-byte phlo to the     *)
(* compute wallet, at its signed price (f1r3lang-cost-accounting.tex,     *)
(* "settlement"). Nothing is burned. Token amounts are dev's TokenAmount  *)
(* range, [0, 2^256 - 1]; the model writes TokenMax for 2^256 - 1 and     *)
(* I64Max for 2^63 - 1, at a small scale.                                  *)
(*                                                                         *)
(* The gate computes the need of an envelope as delta times price with a  *)
(* checked product. A product above TokenMax refuses the envelope         *)
(* (Overflow). The gate admits an envelope whose need fits the balance of *)
(* its payer. Settlement debits the payer and credits the proposer and    *)
(* the compute wallet with checked arithmetic.                             *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   Conservation     wallets + proposer + compute wallet = supply.       *)
(*   NoBurn           the total never falls below the supply.             *)
(*   NoWrap           an admitted need is the exact product delta x price.*)
(*   AcceptsDevRange  an envelope whose exact need fits the token range   *)
(*                    and the balance of its payer is admitted.            *)
(*                                                                         *)
(* Failing configurations (constant Defect):                               *)
(*   Burn            settlement drops the compute credit. It refutes      *)
(*                   Conservation.                                         *)
(*   I64Cell         a wallet cell holds a signed 64-bit integer, so a    *)
(*                   balance above I64Max cannot be read. It refutes      *)
(*                   AcceptsDevRange.                                      *)
(*   UncheckedArith  the product wraps modulo TokenMax + 1. It refutes    *)
(*                   NoWrap.                                               *)
(*                                                                         *)
(* Bound to: casper/src/rust/v6/gate.rs (decide), settle.rs (charges,     *)
(* audit) and rholang/src/rust/interpreter/accounting/rev_stack (cells).   *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Wallets,   \* a set of model values
    TokenMax,  \* stands for 2^256 - 1
    I64Max,    \* stands for 2^63 - 1
    MaxDelta,  \* each delta ranges over 1..MaxDelta
    Defect     \* "None", "Burn", "I64Cell" or "UncheckedArith"

ASSUME /\ TokenMax \in Nat \ {0}
       /\ I64Max \in Nat /\ I64Max < TokenMax
       /\ MaxDelta \in Nat \ {0}
       /\ Defect \in {"None", "Burn", "I64Cell", "UncheckedArith"}

VARIABLES
    balance,       \* the REV of each wallet cell
    proposer,      \* the REV credited to the proposer
    compute,       \* the REV credited to the compute wallet
    supply,        \* the total REV at genesis
    lastExact,     \* delta x price of the last envelope, computed exactly
    lastNeed,      \* the need that the gate computed for it
    lastAdmitted,  \* whether the gate admitted it
    lastFundable   \* whether its exact need fits the range and the balance

vars == <<balance, proposer, compute, supply, lastExact, lastNeed, lastAdmitted, lastFundable>>

RECURSIVE SumOver(_, _)
SumOver(f, S) ==
    IF S = {} THEN 0
    ELSE LET x == CHOOSE y \in S : TRUE IN f[x] + SumOver(f, S \ {x})

Total == SumOver(balance, Wallets) + proposer + compute

(* The gate's product: checked, or wrapping with the defect.               *)
GateNeed(delta, price) ==
    IF Defect = "UncheckedArith" THEN (delta * price) % (TokenMax + 1)
    ELSE delta * price

(* A cell read: a signed 64-bit cell cannot hold a balance above I64Max.  *)
Readable(w) == Defect # "I64Cell" \/ balance[w] <= I64Max

Init ==
    /\ balance \in [Wallets -> 0..TokenMax]
    /\ SumOver(balance, Wallets) <= TokenMax
    /\ supply = SumOver(balance, Wallets)
    /\ proposer = 0
    /\ compute = 0
    /\ lastExact = 0
    /\ lastNeed = 0
    /\ lastAdmitted = FALSE
    /\ lastFundable = FALSE

(* One envelope: its payer, delta, price, and the phlo that its run used  *)
(* for COMMs and for stored bytes (together at most delta).                *)
Envelope ==
    \E w \in Wallets, delta \in 1..MaxDelta, price \in 0..TokenMax :
    \E commPhlo \in 0..delta :
    \E bytePhlo \in 0..(delta - commPhlo) :
        LET exact == delta * price
            need == GateNeed(delta, price)
            fits == exact <= TokenMax
            admitted == /\ (Defect = "UncheckedArith" \/ fits)
                        /\ Readable(w)
                        /\ need <= balance[w]
            commRev == GateNeed(commPhlo, price)
            byteRev == GateNeed(bytePhlo, price)
        IN /\ lastExact' = exact
           /\ lastNeed' = need
           /\ lastAdmitted' = admitted
           /\ lastFundable' = (fits /\ exact <= balance[w])
           /\ IF admitted /\ commRev + byteRev <= balance[w]
              THEN /\ balance' = [balance EXCEPT ![w] = @ - (commRev + byteRev)]
                   /\ proposer' = proposer + commRev
                   /\ compute' = IF Defect = "Burn" THEN compute ELSE compute + byteRev
              ELSE UNCHANGED <<balance, proposer, compute>>
           /\ UNCHANGED supply

Next == Envelope

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ balance \in [Wallets -> Nat]
    /\ proposer \in Nat
    /\ compute \in Nat
    /\ lastAdmitted \in BOOLEAN
    /\ lastFundable \in BOOLEAN

Conservation == Total = supply

NoBurn == Total >= supply

NoWrap == lastAdmitted => (lastExact <= TokenMax /\ lastNeed = lastExact)

AcceptsDevRange == lastFundable => lastAdmitted

(* The state space is finite only while the credits stay in the range.    *)
WithinRange == proposer <= TokenMax /\ compute <= TokenMax

=============================================================================
