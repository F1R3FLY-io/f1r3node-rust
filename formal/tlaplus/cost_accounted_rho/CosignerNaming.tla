---------------------------- MODULE CosignerNaming ----------------------------
(***************************************************************************)
(* Step-7 extension of model M1 (FirstComeGate) in the ca-canary merge of *)
(* 2026-11-25 (DR-139): the names by which a term names the signers of a  *)
(* v6.1 deployment, and the wallets that the gate charges for them.       *)
(*                                                                         *)
(* A v6.1 policy lists NM members. The presence bitmap selects the        *)
(* members that signed the deployment identity; a threshold policy needs  *)
(* at least K of them. An unselected member contributes no authority and  *)
(* no funding, and there is no privileged member zero                     *)
(* (deploy-envelope-v6-1.md, "Presence bitmap and witnesses" and "Rholang *)
(* authority projection"). `rho:system:deployerId` exists only for a      *)
(* singleton selected authority.                                           *)
(*                                                                         *)
(* The merge binds `rho:system:cosignerId:<i>` to policy member i, only   *)
(* when member i is selected (option C-2). A term that names an           *)
(* unselected member, or `deployerId` of a compound deployment, does not  *)
(* normalize: the gate refuses it with no charge. The gate charges the    *)
(* need on each wallet that the term names (F:296, F:325), or on each      *)
(* selected member when the term names none.                               *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   OnlySignersPay      every charged wallet belongs to a selected member.*)
(*   RefusedPaysNothing  a refused deployment pays nothing.                *)
(*   NamingIsStable      cosignerId:i names member i for every selected    *)
(*                       subset that contains i.                           *)
(*   CoveredCharges      every charge fits the balance of its wallet.     *)
(*                                                                         *)
(* Failing configurations (constant Defect):                               *)
(*   NoSelectionCheck      cosignerId:i binds an unselected member. It    *)
(*                         refutes OnlySignersPay.                         *)
(*   PrivilegedMemberZero  deployerId names member 1 for every deployment *)
(*                         (option C-3). It refutes OnlySignersPay.        *)
(*   IndexOverSelected     cosignerId:i names the i-th selected member    *)
(*                         (option C-1). It refutes NamingIsStable.        *)
(*   ChargeOnRefusal       a refused deployment pays the need on each     *)
(*                         selected member. It refutes RefusedPaysNothing. *)
(*                                                                         *)
(* All variables are fixed in the initial state, and TLC checks every     *)
(* scenario. Bound to: models/src/rust/normalizer_env.rs (the v6.1        *)
(* authority projection) and casper/src/rust/v6/gate.rs (from_envelope,   *)
(* paying_owners, decide).                                                 *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    NM,          \* the policy members 1..NM
    K,           \* the threshold: at least K members are selected
    MaxBalance,  \* each member wallet holds 0..MaxBalance
    MaxNeed,     \* the need ranges over 1..MaxNeed
    Defect       \* "None", "NoSelectionCheck", "PrivilegedMemberZero",
                 \* "IndexOverSelected" or "ChargeOnRefusal"

ASSUME /\ NM \in Nat \ {0}
       /\ K \in 1..NM
       /\ MaxBalance \in Nat
       /\ MaxNeed \in Nat \ {0}
       /\ Defect \in {"None", "NoSelectionCheck", "PrivilegedMemberZero",
                      "IndexOverSelected", "ChargeOnRefusal"}

Members == 1..NM
Unbound == 0
ValidSubsets == {S \in SUBSET Members : Cardinality(S) >= K}

VARIABLES
    selected,        \* the members that signed the deployment identity
    named,           \* the members that the term names as cosignerId:i
    usesDeployerId,  \* whether the term names deployerId
    balance,         \* the REV of each member wallet at the pre-state
    need             \* the need of the deployment (delta times price)

vars == <<selected, named, usesDeployerId, balance, need>>

(* The i-th smallest member of S.                                         *)
RECURSIVE Nth(_, _)
Nth(S, i) ==
    LET least == CHOOSE m \in S : \A n \in S : m <= n
    IN IF i = 1 THEN least ELSE Nth(S \ {least}, i - 1)

(* The member that cosignerId:i names when S signs, or Unbound.            *)
BindingFor(S, i) ==
    CASE Defect = "NoSelectionCheck" -> i
      [] Defect = "IndexOverSelected" -> IF i <= Cardinality(S) THEN Nth(S, i) ELSE Unbound
      [] OTHER -> IF i \in S THEN i ELSE Unbound

(* The member that deployerId names when S signs, or Unbound.              *)
DeployerFor(S) ==
    IF Defect = "PrivilegedMemberZero" THEN 1
    ELSE IF Cardinality(S) = 1 THEN CHOOSE m \in S : TRUE ELSE Unbound

Refused ==
    \/ \E i \in named : BindingFor(selected, i) = Unbound
    \/ usesDeployerId /\ DeployerFor(selected) = Unbound

Payers ==
    IF named = {} /\ ~usesDeployerId THEN selected
    ELSE {BindingFor(selected, i) : i \in named}
         \cup (IF usesDeployerId THEN {DeployerFor(selected)} ELSE {})

Admitted == ~Refused /\ \A m \in Payers : need <= balance[m]

(* The charge on each member wallet.                                       *)
Charged ==
    [m \in Members |->
        IF Admitted /\ m \in Payers THEN need
        ELSE IF Refused /\ Defect = "ChargeOnRefusal" /\ m \in selected THEN need
        ELSE 0]

Init ==
    /\ selected \in ValidSubsets
    /\ named \in SUBSET Members
    /\ usesDeployerId \in BOOLEAN
    /\ balance \in [Members -> 0..MaxBalance]
    /\ need \in 1..MaxNeed

Next == UNCHANGED vars

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ selected \in ValidSubsets
    /\ Charged \in [Members -> 0..MaxNeed]

OnlySignersPay == \A m \in Members : Charged[m] > 0 => m \in selected

RefusedPaysNothing == Refused => \A m \in Members : Charged[m] = 0

NamingIsStable ==
    \A i \in named : \A S \in ValidSubsets :
        (i \in selected /\ i \in S) => BindingFor(S, i) = BindingFor(selected, i)

CoveredCharges == Admitted => \A m \in Members : Charged[m] <= balance[m]

=============================================================================
