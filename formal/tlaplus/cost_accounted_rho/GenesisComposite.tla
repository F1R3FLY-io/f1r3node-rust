--------------------------- MODULE GenesisComposite ---------------------------
(***************************************************************************)
(* Model M6 of the ca-canary merge of 2026-11-25 (DR-139 items 3 and 7):  *)
(* what the genesis of a protocol-6 shard creates.                         *)
(*                                                                         *)
(* The configuration gives the protocol version, the shard resource       *)
(* policy (present or absent), the lines of wallets.txt and the stakes of *)
(* bonds.txt. Genesis is refused unless the version is 6 and the policy   *)
(* is present (DR-139 item 7), or when the total allocation exceeds the   *)
(* cap of dev (DR-138). Otherwise genesis creates one located stack for   *)
(* each wallet, the sum of its lines; a native bond channel for each      *)
(* bonded validator; an empty compute wallet; and the supply record, the  *)
(* sum of the lines and the stakes. It installs PoSV6 and SystemVaultV6,  *)
(* the hook authority and a REV hook that does nothing                    *)
(* (f1r3lang-cost-accounting.tex, F:433-438; Greg's decisions 2, 7, 31).   *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   OnlyProtocolSix        an admitted genesis is protocol 6 with a      *)
(*                          policy.                                        *)
(*   SupplyMatchesConfig    the wallets, the bonds and the compute wallet *)
(*                          hold the supply record, and the record is the *)
(*                          sum of the lines and the stakes.               *)
(*   WalletsAggregateLines  each wallet holds the sum of its lines.       *)
(*   WithinCap              the supply is within the cap.                  *)
(*   PoSSelection           genesis installs PoSV6 and SystemVaultV6.     *)
(*   NoOpHookAtGenesis      the REV hook does nothing (F:437).             *)
(*                                                                         *)
(* Failing configurations (constant Defect):                               *)
(*   AcceptLegacy         genesis ignores the version. It refutes          *)
(*                        OnlyProtocolSix.                                 *)
(*   DoubleMintBonds      a stake is minted into the wallet of its        *)
(*                        validator as well. It refutes                    *)
(*                        SupplyMatchesConfig.                             *)
(*   LastLineWins         a later line of a wallet replaces the earlier   *)
(*                        ones. It refutes WalletsAggregateLines.          *)
(*   NoCap                genesis ignores the cap. It refutes WithinCap.  *)
(*   WrongPoS             genesis installs the PoS contract of dev. It    *)
(*                        refutes PoSSelection.                            *)
(*   RewardHookAtGenesis  genesis installs a reward contract as the REV   *)
(*                        hook. It refutes NoOpHookAtGenesis.              *)
(*                                                                         *)
(* All variables are fixed in the initial state, and TLC checks every     *)
(* scenario. Bound to: casper/src/rust/genesis/genesis.rs (the protocol-6 *)
(* policy gate and the selection of SystemVaultV6 and PoSV6),             *)
(* casper/src/rust/v6/genesis_wallets.rs (genesis_lines),                 *)
(* rholang/src/rust/interpreter/accounting/rev_stack/genesis.rs (mint,    *)
(* mint_bonds) and rholang/src/rust/interpreter/accounting/rev_stack/     *)
(* hooks.rs (install_genesis_hooks).                                       *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, Sequences

CONSTANTS
    Owners,      \* the wallet owners that wallets.txt may name
    Validators,  \* the validators that bonds.txt may bond
    NL,          \* wallets.txt has 0..NL lines
    MaxAmount,   \* a line holds 0..MaxAmount (a line of 0 is skipped)
    MaxStake,    \* a stake is 1..MaxStake
    Cap,         \* the total allocation cap of dev
    Defect       \* "None", "AcceptLegacy", "DoubleMintBonds", "LastLineWins", "NoCap",
                 \* "WrongPoS" or "RewardHookAtGenesis"

ASSUME /\ Owners # {} /\ Validators # {}
       /\ Validators \subseteq Owners
       /\ NL \in Nat /\ MaxAmount \in Nat /\ MaxStake \in Nat \ {0} /\ Cap \in Nat
       /\ Defect \in {"None", "AcceptLegacy", "DoubleMintBonds", "LastLineWins", "NoCap",
                      "WrongPoS", "RewardHookAtGenesis"}

VARIABLES
    version,  \* the protocol version of the genesis
    policy,   \* whether the shard resource policy is present
    lines,    \* the lines of wallets.txt: a sequence of [owner, amount]
    stakes    \* the stake of each bonded validator in bonds.txt

vars == <<version, policy, lines, stakes>>

RECURSIVE SumSeq(_)
SumSeq(s) == IF s = <<>> THEN 0 ELSE Head(s) + SumSeq(Tail(s))

RECURSIVE SumFn(_, _)
SumFn(f, S) == IF S = {} THEN 0
               ELSE LET x == CHOOSE y \in S : TRUE IN f[x] + SumFn(f, S \ {x})

Amounts(w) == [i \in 1..Len(lines) |-> IF lines[i].owner = w THEN lines[i].amount ELSE 0]

LineTotal == SumSeq([i \in 1..Len(lines) |-> lines[i].amount])
StakeTotal == SumFn(stakes, DOMAIN stakes)

Refused ==
    \/ ~policy
    \/ version # 6 /\ Defect # "AcceptLegacy"
    \/ LineTotal + StakeTotal > Cap /\ Defect # "NoCap"

(* The last nonzero line of w, or 0.                                       *)
LastLine(w) ==
    LET idx == {i \in 1..Len(lines) : lines[i].owner = w /\ lines[i].amount > 0}
    IN IF idx = {} THEN 0
       ELSE lines[CHOOSE i \in idx : \A j \in idx : j <= i].amount

Balance ==
    [w \in Owners |->
        (IF Defect = "LastLineWins" THEN LastLine(w) ELSE SumSeq(Amounts(w)))
        + (IF Defect = "DoubleMintBonds" /\ w \in DOMAIN stakes THEN stakes[w] ELSE 0)]

Bond == [v \in DOMAIN stakes |-> stakes[v]]
Compute == 0
SupplyRecord == LineTotal + StakeTotal

InstalledPoS == IF Defect = "WrongPoS" THEN "PoS" ELSE "PoSV6"
InstalledVault == IF Defect = "WrongPoS" THEN "SystemVault" ELSE "SystemVaultV6"
InstalledHook == IF Defect = "RewardHookAtGenesis" THEN "RewardContract" ELSE "Noop"

Lines == {[owner |-> w, amount |-> a] : w \in Owners, a \in 0..MaxAmount}

Init ==
    /\ version \in {1, 6}
    /\ policy \in BOOLEAN
    /\ lines \in UNION {[1..n -> Lines] : n \in 0..NL}
    /\ stakes \in UNION {[B -> 1..MaxStake] : B \in SUBSET Validators}

Next == UNCHANGED vars

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ version \in {1, 6}
    /\ policy \in BOOLEAN
    /\ Balance \in [Owners -> Nat]

OnlyProtocolSix == ~Refused => version = 6 /\ policy

SupplyMatchesConfig ==
    ~Refused =>
        /\ SumFn(Balance, Owners) + SumFn(Bond, DOMAIN Bond) + Compute = SupplyRecord
        /\ SupplyRecord = LineTotal + StakeTotal

WalletsAggregateLines == ~Refused => \A w \in Owners : Balance[w] = SumSeq(Amounts(w))

WithinCap == ~Refused => SupplyRecord <= Cap

PoSSelection == ~Refused => InstalledPoS = "PoSV6" /\ InstalledVault = "SystemVaultV6"

NoOpHookAtGenesis == ~Refused => InstalledHook = "Noop"

=============================================================================
