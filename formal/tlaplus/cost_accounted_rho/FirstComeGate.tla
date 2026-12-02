---------------------------- MODULE FirstComeGate ----------------------------
(***************************************************************************)
(* Model M1 of the ca-canary merge of 2026-11-25 (DR-139): the first-come  *)
(* gate of protocol 6. It replaces the retired SameBlockFundingGroups.     *)
(*                                                                         *)
(* The gate decides the envelopes of a block in block order, before any    *)
(* run (f1r3lang-cost-accounting.tex, "Acceptance by linear proof"). For   *)
(* each wallet that an envelope draws on, the REV at that wallet in the    *)
(* block's pre-state, less what earlier envelopes of the block committed   *)
(* against it, must cover the envelope's share on that wallet. One proof   *)
(* is made per purse, independently. An admitted envelope commits its      *)
(* share on each of its paying wallets; a refused envelope commits         *)
(* nothing.                                                                *)
(*                                                                         *)
(* Paying wallets (rev_stack/region.rs paying_owners, gate.rs              *)
(* resolve_joint_wallets):                                                 *)
(*   - an envelope that names one signature pays from that wallet;         *)
(*   - an envelope that names the compound a (x) b pays from the joint     *)
(*     wallet ab once, when ab holds REV in the pre-state (Decisions 25,   *)
(*     43); otherwise each component pays the full need (Decision 24).     *)
(*                                                                         *)
(* Round 3 (added by the ca-canary merge of 2026-11-25, DR-139,            *)
(* model-first for step 5; Plan agent A, F3 (4)): one lane_payers rule     *)
(* with multiplicity. Mult(i, w) is the number of times that wallet w      *)
(* pays the lane of envelope i (r28:643, "With n components the work is    *)
(* paid n times"). Payers(i) are the wallets with Mult(i, w) > 0, and the  *)
(* share of w is Share(i, w) = Mult(i, w) * need[i].                       *)
(*   - The compound a (x) a (kind "aa") pays once from its joint wallet aa *)
(*     when aa holds REV in the pre-state (Rule 3); otherwise component a  *)
(*     pays twice (Rule 4).                                                *)
(*   - A self-sealed envelope (kind "P") is paid by its sealed owner p.    *)
(*     The deployer d is not a payer and holds no REV. The usage of its    *)
(*     funding lane (the residue work that it fires) is charged to p       *)
(*     (Rule 5; the coordinator decided it from F:523 D43, F:530 D81 and   *)
(*     Greg's client()). The share of p is need[i] + needF[i].             *)
(* A run charges each wallet Mult(i, w) times the usage of the lane, with  *)
(* a usage of at most need[i] (the per-lane check), plus the usage of the  *)
(* funding lane, at most needF[i], on p.                                   *)
(*                                                                         *)
(* Play may run an admitted envelope as soon as the gate admits it, and    *)
(* runs debit the live wallets. Replay gates the whole block from the      *)
(* pre-state before it runs anything (gate.rs check_recorded).             *)
(*                                                                         *)
(* Step 7 (added by the ca-canary merge of 2026-11-25, DR-139, model-first *)
(* for step 7; note 30673, Q6 and Q12): the funding-intent guards. Each    *)
(* envelope signs a set of sources (custody wallets) and, for its sources, *)
(* a hold cap and a debit cap. The gate admits an envelope only when its   *)
(* intent holds (B1, exact): the signed sources are its paying wallets,    *)
(* and the share of each paying wallet is at most both caps. The intent    *)
(* reads only signed data and the paying wallets of the pre-state, so the  *)
(* replay decides it alike. A refused envelope commits nothing, does not   *)
(* run and pays nothing, for each cause of refusal: a refusal charges zero *)
(* (B1 reuses Refusal::InvalidTerms).                                      *)
(*                                                                         *)
(* With Intents = "Exact", each envelope signs its paying wallets with     *)
(* both caps at 2 * MaxNeed, the largest share, so the guards admit what   *)
(* rounds 1 to 3 admit. With Intents = "Any", each envelope signs one of   *)
(* three source sets: the wallets that pay when the joint wallet holds     *)
(* REV, the wallets that pay when it does not, or the first set with the   *)
(* deployer d added (d never pays). Each cap ranges over 1..(2 * MaxNeed). *)
(*                                                                         *)
(* Not modeled: the other guards of step 7, which are fee_permitted false  *)
(* and no resources (B1), no grant use (B2, Q8), the conversion            *)
(* NoConversion (B3), and the refusal of a term that does not parse (Q12). *)
(* Each one reads only the signed data of its envelope and refuses the     *)
(* envelope before any commitment, with the same effect as every other     *)
(* refusal: no commitment and no charge. Each envelope can already sign a  *)
(* source set that is not its paying set, so these guards add no reachable *)
(* state of the gate. CosignerNaming.tla checks the refusal of a term that *)
(* does not normalize (RefusedPaysNothing).                                *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   NoOverdraft              the commitments on a wallet never exceed     *)
(*                            its pre-state balance.                       *)
(*   PerPurseIndependence     an envelope is admitted exactly when its     *)
(*                            intent holds and each of its paying wallets  *)
(*                            covers its share alone.                      *)
(*   CompoundFullCharge       an admitted compound commits its need once   *)
(*                            on a funded joint wallet, and otherwise its  *)
(*                            need on each component, once for each time   *)
(*                            that the component occurs.                   *)
(*   GateBeforeExecute        only an admitted envelope runs.              *)
(*   ReplayAgreement          the verdicts of play equal the verdicts of   *)
(*                            the replay from the pre-state.               *)
(*   ClientChargeWithinShare  the charge of a run on each wallet is at     *)
(*                            most its commitment on that wallet.          *)
(*   SourcesArePayers         the signed sources of an admitted envelope   *)
(*                            are its paying wallets (step 7).             *)
(*   NeedWithinSignedCaps     the commitment of an admitted envelope on    *)
(*                            each wallet is at most its hold cap and at   *)
(*                            most its debit cap (step 7).                 *)
(*   RefusalChargesNothing    a refused envelope that has not run has no   *)
(*                            commitment and no charge (step 7).           *)
(*                            GateBeforeExecute keeps a refused envelope   *)
(*                            from running.                                *)
(*                                                                         *)
(* Failing configurations (constant Defect):                               *)
(*   ForgetCommitments  each envelope sees the full pre-state balance. It  *)
(*                      refutes NoOverdraft (the IndependentCapacity       *)
(*                      control of the retired SameBlockFundingGroups).    *)
(*   PooledPurses       the gate checks the sum of the free amounts of the *)
(*                      paying wallets. It refutes PerPurseIndependence.   *)
(*   SplitCompound      the components of a compound share its need. It    *)
(*                      refutes CompoundFullCharge.                        *)
(*   JointUnfunded      a compound pays once even when its joint wallet    *)
(*                      holds no REV, from its first component. It refutes *)
(*                      CompoundFullCharge.                                *)
(*   LiveBalance        the gate reads the live balance, after the runs    *)
(*                      already played. It refutes ReplayAgreement.        *)
(*   RunBeforeGate      a run may start before the gate decides its        *)
(*                      envelope. It refutes GateBeforeExecute.            *)
(*   DedupComponents    the gate commits a repeated component once         *)
(*                      (region.rs paying_owners today), while the charge  *)
(*                      keeps the multiplicity. It refutes                 *)
(*                      ClientChargeWithinShare.                           *)
(*   ResidueToDeployer  the usage of the funding lane of a self-sealed     *)
(*                      envelope is charged to the deployer d, whose       *)
(*                      commitment is 0. It refutes                        *)
(*                      ClientChargeWithinShare.                           *)
(*   IgnoreSources      the gate admits an envelope without the source     *)
(*                      check (step 7). It refutes SourcesArePayers.       *)
(*   IgnoreCaps         the gate admits an envelope without the cap check  *)
(*                      (step 7). It refutes NeedWithinSignedCaps.         *)
(*   ChargeOnRefusal    a refused envelope pays its share on each of its   *)
(*                      paying wallets (step 7). It refutes                *)
(*                      RefusalChargesNothing.                             *)
(*                                                                         *)
(* Reading chosen: PerPurseIndependence has its own control, PooledPurses, *)
(* because the plan lists none for it and the stall-loop design asks for a *)
(* failing configuration for each safety property.                         *)
(*                                                                         *)
(* Bound to: casper/src/rust/v6/gate.rs (decide, gate_block,               *)
(* check_recorded, resolve_joint_wallets),                                 *)
(* rholang/src/rust/interpreter/accounting/rev_stack/region.rs             *)
(* (paying_owners), the lane_payers rule of Plan agent A's report, F3 (1)  *)
(* and F3 (4), and, for step 7, the source policy of the signed funding    *)
(* intent (models/src/rust/phlo_source.rs, PhloSourcePolicyV1: custody,    *)
(* hold_cap, debit_cap, fee_permitted, resources) with the rulings of note *)
(* 30673 (Q6, Q8, Q12).                                                    *)
(***************************************************************************)
EXTENDS Integers, FiniteSets

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 7): the constant
\* Intents is added. It was:
\* CONSTANTS
\*     N,           \* the number of envelopes in the block, in block order 1..N
\*     MaxBalance,  \* each component balance ranges over 0..MaxBalance
\*     MaxJoint,    \* the balance of the joint wallet ranges over 0..MaxJoint
\*     MaxNeed,     \* each need ranges over 1..MaxNeed
\*     Defect       \* "None" or the name of one failing configuration
CONSTANTS
    N,           \* the number of envelopes in the block, in block order 1..N
    MaxBalance,  \* each component balance ranges over 0..MaxBalance
    MaxJoint,    \* the balance of the joint wallet ranges over 0..MaxJoint
    MaxNeed,     \* each need ranges over 1..MaxNeed
    Intents,     \* "Exact" or "Any": the funding intents that the envelopes sign
    Defect       \* "None" or the name of one failing configuration

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): two failing
\* configurations are added. It was:
\* ASSUME /\ N \in Nat \ {0}
\*        /\ MaxBalance \in Nat
\*        /\ MaxJoint \in Nat
\*        /\ MaxNeed \in Nat \ {0}
\*        /\ Defect \in {"None", "ForgetCommitments", "PooledPurses", "SplitCompound",
\*                       "JointUnfunded", "LiveBalance", "RunBeforeGate"}
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 7): the constant
\* Intents and three failing configurations are added. It was:
\* ASSUME /\ N \in Nat \ {0}
\*        /\ MaxBalance \in Nat
\*        /\ MaxJoint \in Nat
\*        /\ MaxNeed \in Nat \ {0}
\*        /\ Defect \in {"None", "ForgetCommitments", "PooledPurses", "SplitCompound",
\*                       "JointUnfunded", "LiveBalance", "RunBeforeGate",
\*                       "DedupComponents", "ResidueToDeployer"}
ASSUME /\ N \in Nat \ {0}
       /\ MaxBalance \in Nat
       /\ MaxJoint \in Nat
       /\ MaxNeed \in Nat \ {0}
       /\ Intents \in {"Exact", "Any"}
       /\ Defect \in {"None", "ForgetCommitments", "PooledPurses", "SplitCompound",
                      "JointUnfunded", "LiveBalance", "RunBeforeGate",
                      "DedupComponents", "ResidueToDeployer",
                      "IgnoreSources", "IgnoreCaps", "ChargeOnRefusal"}

Envelopes == 1..N
Components == {"a", "b"}
Joint == "ab"
\* Added by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): the joint wallet of
\* a (x) a, the sealed owner p of a self-sealed envelope, and its deployer d.
JointAA == "aa"
Sealed == "p"
Deployer == "d"
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): the kinds "aa"
\* (the compound a (x) a) and "P" (a self-sealed envelope) and their wallets are added. It was:
\* Wallets == Components \cup {Joint}
\* Kinds == {"a", "b", "ab"}   \* "ab" names the compound a (x) b
Wallets == Components \cup {Joint, JointAA, Sealed, Deployer}
Kinds == {"a", "b", "ab", "aa", "P"}

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): needF and charge are
\* added. It was:
\* VARIABLES
\*     balance0,  \* the pre-state balance of each wallet
\*     kind,      \* the signature that each envelope names
\*     need,      \* the need of each envelope (delta times price)
\*     next,      \* the next envelope that the gate decides
\*     verdict,   \* "pending", "admitted" or "refused"
\*     commit,    \* the commitment of each envelope on each wallet
\*     executed,  \* whether the run of each envelope has started
\*     live       \* the live balance of each wallet in play
\*
\* vars == <<balance0, kind, need, next, verdict, commit, executed, live>>
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 7): the signed
\* sources and caps of each envelope are added. It was:
\* VARIABLES
\*     balance0,  \* the pre-state balance of each wallet
\*     kind,      \* the signature that each envelope names
\*     need,      \* the need of each envelope on its lane (layer bound times price)
\*     needF,     \* the need of the funding lane of a self-sealed envelope
\*     next,      \* the next envelope that the gate decides
\*     verdict,   \* "pending", "admitted" or "refused"
\*     commit,    \* the commitment of each envelope on each wallet
\*     executed,  \* whether the run of each envelope has started
\*     live,      \* the live balance of each wallet in play
\*     charge     \* the client charge of the run of each envelope on each wallet
\*
\* vars == <<balance0, kind, need, needF, next, verdict, commit, executed, live, charge>>
VARIABLES
    balance0,  \* the pre-state balance of each wallet
    kind,      \* the signature that each envelope names
    need,      \* the need of each envelope on its lane (layer bound times price)
    needF,     \* the need of the funding lane of a self-sealed envelope
    next,      \* the next envelope that the gate decides
    verdict,   \* "pending", "admitted" or "refused"
    commit,    \* the commitment of each envelope on each wallet
    executed,  \* whether the run of each envelope has started
    live,      \* the live balance of each wallet in play
    charge,    \* the client charge of the run of each envelope on each wallet
    sources,   \* the custody wallets of the sources that each envelope signs
    holdCap,   \* the hold cap that each envelope signs for its sources
    debitCap   \* the debit cap that each envelope signs for its sources

vars == <<balance0, kind, need, needF, next, verdict, commit, executed, live, charge,
          sources, holdCap, debitCap>>

RECURSIVE SumOver(_, _)
SumOver(f, S) ==
    IF S = {} THEN 0
    ELSE LET x == CHOOSE y \in S : TRUE IN f[x] + SumOver(f, S \ {x})

(* resolve_joint_wallets reads the joint wallet in the pre-state.          *)
JointFunded == balance0[Joint] > 0

\* Added by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3).
AAFunded == balance0[JointAA] > 0

\* Added by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): lane_payers. Mult(i, w)
\* is the number of times that wallet w pays the lane of envelope i: Rule 3 (a funded joint
\* wallet pays once), Rule 4 (each component pays once for each time that it occurs) and
\* Rule 5 (the sealed owner pays the lane of a self-sealed envelope).
Mult(i, w) ==
    CASE kind[i] = "a"  -> (IF w = "a" THEN 1 ELSE 0)
      [] kind[i] = "b"  -> (IF w = "b" THEN 1 ELSE 0)
      [] kind[i] = "ab" -> (IF JointFunded THEN (IF w = Joint THEN 1 ELSE 0)
                            ELSE (IF w \in Components THEN 1 ELSE 0))
      [] kind[i] = "aa" -> (IF AAFunded THEN (IF w = JointAA THEN 1 ELSE 0)
                            ELSE (IF w = "a" THEN 2 ELSE 0))
      [] kind[i] = "P"  -> (IF w = Sealed THEN 1 ELSE 0)

\* The need of the funding lane of a self-sealed envelope, on its sealed owner (Rule 5).
FundingNeed(i, w) == IF kind[i] = "P" /\ w = Sealed THEN needF[i] ELSE 0

\* The multiplicity that the gate commits: Mult, or the rule that a defect puts in its place.
GateMult(i, w) ==
    CASE Defect = "JointUnfunded" /\ kind[i] = "ab" /\ ~JointFunded ->
            (IF w = "a" THEN 1 ELSE 0)
      [] Defect = "DedupComponents" -> (IF Mult(i, w) > 0 THEN 1 ELSE 0)
      [] OTHER -> Mult(i, w)

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): the paying wallets
\* and the shares come from the multiplicity. It was:
\* Payers(i) ==
\*     CASE kind[i] = "a" -> {"a"}
\*       [] kind[i] = "b" -> {"b"}
\*       [] kind[i] = "ab" ->
\*             IF JointFunded THEN {Joint}
\*             ELSE IF Defect = "JointUnfunded" THEN {"a"}
\*             ELSE Components
\*
\* The commitment of envelope i on its paying wallet w.
\* Share(i, w) ==
\*     IF Defect = "SplitCompound" /\ kind[i] = "ab" /\ ~JointFunded
\*     THEN (need[i] + 1) \div 2
\*     ELSE need[i]
Payers(i) == {w \in Wallets : GateMult(i, w) > 0}

(* The commitment of envelope i on its paying wallet w.                    *)
Share(i, w) ==
    IF Defect = "SplitCompound" /\ kind[i] = "ab" /\ ~JointFunded
    THEN (need[i] + 1) \div 2
    ELSE GateMult(i, w) * need[i] + FundingNeed(i, w)

CommittedOn(w) == SumOver([j \in Envelopes |-> commit[j][w]], Envelopes)
CommittedBefore(i, w) == SumOver([j \in 1..(i - 1) |-> commit[j][w]], 1..(i - 1))

(* The balance that the gate reads.                                        *)
Read(w) == IF Defect = "LiveBalance" THEN live[w] ELSE balance0[w]

(* What wallet w still covers for the gate.                                *)
Have(w) == IF Defect = "ForgetCommitments" THEN Read(w) ELSE Read(w) - CommittedOn(w)

Covers(i) ==
    IF Defect = "PooledPurses"
    THEN SumOver([w \in Payers(i) |-> Have(w)], Payers(i))
           >= SumOver([w \in Payers(i) |-> Share(i, w)], Payers(i))
    ELSE \A w \in Payers(i) : Share(i, w) <= Have(w)

\* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 7; note
\* 30673, Q6): the funding intent. MaxShare is the largest share that an envelope commits on
\* one wallet. A client signs its intent before the block, so it signs one of the source sets
\* SignedSources(k) of the kind k of its envelope: JointForm(k) pays when the joint wallet
\* holds REV, ComponentForm(k) pays when it does not, and the deployer d never pays.
MaxShare == 2 * MaxNeed
Caps == 1..MaxShare
JointForm(k) ==
    CASE k = "a"  -> {"a"}
      [] k = "b"  -> {"b"}
      [] k = "ab" -> {Joint}
      [] k = "aa" -> {JointAA}
      [] k = "P"  -> {Sealed}
ComponentForm(k) ==
    CASE k = "ab" -> Components
      [] k = "aa" -> {"a"}
      [] OTHER    -> JointForm(k)
SignedSources(k) == {JointForm(k), ComponentForm(k), JointForm(k) \cup {Deployer}}
SourceSets == UNION {SignedSources(k) : k \in Kinds}

\* B1 (exact): the signed sources of envelope i are its paying wallets, and the share of
\* each paying wallet is at most both caps. A defect drops one of the two checks.
SourcesMatch(i) == Defect = "IgnoreSources" \/ sources[i] = Payers(i)
CapsCover(i) ==
    \/ Defect = "IgnoreCaps"
    \/ \A w \in Payers(i) : Share(i, w) <= holdCap[i] /\ Share(i, w) <= debitCap[i]
IntentHolds(i) == SourcesMatch(i) /\ CapsCover(i)

\* What a refused envelope pays under the defect ChargeOnRefusal: its share on each of its
\* paying wallets.
RefusalCharge(i) == [w \in Wallets |-> IF w \in Payers(i) THEN Share(i, w) ELSE 0]

(* The replay: the gate of the whole block from the pre-state, in block    *)
(* order, before any run. Its decision rule is the decision rule of play,  *)
(* with the pre-state as the balance.                                      *)
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 7): the replay
\* decides the intent as play does (gate.rs check_recorded). It was:
\* RECURSIVE ReplayFrom(_)
\* ReplayFrom(i) ==
\*     IF i = 0 THEN [verdicts |-> [j \in Envelopes |-> FALSE],
\*                    committed |-> [w \in Wallets |-> 0]]
\*     ELSE LET p == ReplayFrom(i - 1)
\*              have == [w \in Wallets |->
\*                         IF Defect = "ForgetCommitments" THEN balance0[w]
\*                         ELSE balance0[w] - p.committed[w]]
\*              covers ==
\*                 IF Defect = "PooledPurses"
\*                 THEN SumOver([w \in Payers(i) |-> have[w]], Payers(i))
\*                        >= SumOver([w \in Payers(i) |-> Share(i, w)], Payers(i))
\*                 ELSE \A w \in Payers(i) : Share(i, w) <= have[w]
\*          IN [verdicts |-> [p.verdicts EXCEPT ![i] = covers],
\*              committed |-> [w \in Wallets |->
\*                               p.committed[w] + (IF covers /\ w \in Payers(i)
\*                                                 THEN Share(i, w) ELSE 0)]]
RECURSIVE ReplayFrom(_)
ReplayFrom(i) ==
    IF i = 0 THEN [verdicts |-> [j \in Envelopes |-> FALSE],
                   committed |-> [w \in Wallets |-> 0]]
    ELSE LET p == ReplayFrom(i - 1)
             have == [w \in Wallets |->
                        IF Defect = "ForgetCommitments" THEN balance0[w]
                        ELSE balance0[w] - p.committed[w]]
             covers ==
                /\ IntentHolds(i)
                /\ IF Defect = "PooledPurses"
                   THEN SumOver([w \in Payers(i) |-> have[w]], Payers(i))
                          >= SumOver([w \in Payers(i) |-> Share(i, w)], Payers(i))
                   ELSE \A w \in Payers(i) : Share(i, w) <= have[w]
         IN [verdicts |-> [p.verdicts EXCEPT ![i] = covers],
             committed |-> [w \in Wallets |->
                              p.committed[w] + (IF covers /\ w \in Payers(i)
                                                THEN Share(i, w) ELSE 0)]]

ReplayVerdicts == ReplayFrom(N).verdicts

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): the joint wallet aa
\* and the sealed owner p get balances, the deployer d holds no REV, and needF and charge
\* start. It was:
\* Init ==
\*     /\ balance0 \in [Wallets -> 0..MaxBalance]
\*     /\ balance0[Joint] <= MaxJoint
\*     /\ kind \in [Envelopes -> Kinds]
\*     /\ need \in [Envelopes -> 1..MaxNeed]
\*     /\ next = 1
\*     /\ verdict = [i \in Envelopes |-> "pending"]
\*     /\ commit = [i \in Envelopes |-> [w \in Wallets |-> 0]]
\*     /\ executed = [i \in Envelopes |-> FALSE]
\*     /\ live = balance0
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 7): each
\* envelope signs its intent. It was:
\* Init ==
\*     /\ balance0 \in [Wallets -> 0..MaxBalance]
\*     /\ balance0[Joint] <= MaxJoint
\*     /\ balance0[JointAA] <= MaxJoint
\*     /\ balance0[Deployer] = 0
\*     /\ kind \in [Envelopes -> Kinds]
\*     /\ need \in [Envelopes -> 1..MaxNeed]
\*     /\ needF \in [Envelopes -> 0..MaxNeed]
\*     /\ \A i \in Envelopes : kind[i] # "P" => needF[i] = 0
\*     /\ next = 1
\*     /\ verdict = [i \in Envelopes |-> "pending"]
\*     /\ commit = [i \in Envelopes |-> [w \in Wallets |-> 0]]
\*     /\ executed = [i \in Envelopes |-> FALSE]
\*     /\ live = balance0
\*     /\ charge = [i \in Envelopes |-> [w \in Wallets |-> 0]]
Init ==
    /\ balance0 \in [Wallets -> 0..MaxBalance]
    /\ balance0[Joint] <= MaxJoint
    /\ balance0[JointAA] <= MaxJoint
    /\ balance0[Deployer] = 0
    /\ kind \in [Envelopes -> Kinds]
    /\ need \in [Envelopes -> 1..MaxNeed]
    /\ needF \in [Envelopes -> 0..MaxNeed]
    /\ \A i \in Envelopes : kind[i] # "P" => needF[i] = 0
    /\ IF Intents = "Exact"
       THEN /\ sources = [i \in Envelopes |-> Payers(i)]
            /\ holdCap = [i \in Envelopes |-> MaxShare]
            /\ debitCap = [i \in Envelopes |-> MaxShare]
       ELSE /\ sources \in [Envelopes -> SourceSets]
            /\ \A i \in Envelopes : sources[i] \in SignedSources(kind[i])
            /\ holdCap \in [Envelopes -> Caps]
            /\ debitCap \in [Envelopes -> Caps]
    /\ next = 1
    /\ verdict = [i \in Envelopes |-> "pending"]
    /\ commit = [i \in Envelopes |-> [w \in Wallets |-> 0]]
    /\ executed = [i \in Envelopes |-> FALSE]
    /\ live = balance0
    /\ charge = [i \in Envelopes |-> [w \in Wallets |-> 0]]

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): needF and charge
\* are unchanged by the gate. It was:
\*     /\ UNCHANGED <<balance0, kind, need, executed, live>>
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 7): the gate
\* admits an envelope only when its intent holds and its paying wallets cover it. A refusal
\* commits nothing and charges nothing; the defect ChargeOnRefusal charges RefusalCharge.
\* It was:
\* Gate ==
\*     /\ next <= N
\*     /\ IF Covers(next)
\*        THEN /\ verdict' = [verdict EXCEPT ![next] = "admitted"]
\*             /\ commit' = [commit EXCEPT ![next] =
\*                              [w \in Wallets |-> IF w \in Payers(next) THEN Share(next, w) ELSE 0]]
\*        ELSE /\ verdict' = [verdict EXCEPT ![next] = "refused"]
\*             /\ UNCHANGED commit
\*     /\ next' = next + 1
\*     /\ UNCHANGED <<balance0, kind, need, needF, executed, live, charge>>
Gate ==
    /\ next <= N
    /\ IF IntentHolds(next) /\ Covers(next)
       THEN /\ verdict' = [verdict EXCEPT ![next] = "admitted"]
            /\ commit' = [commit EXCEPT ![next] =
                             [w \in Wallets |-> IF w \in Payers(next) THEN Share(next, w) ELSE 0]]
            /\ UNCHANGED <<live, charge>>
       ELSE /\ verdict' = [verdict EXCEPT ![next] = "refused"]
            /\ UNCHANGED commit
            /\ IF Defect = "ChargeOnRefusal"
               THEN /\ charge' = [charge EXCEPT ![next] = RefusalCharge(next)]
                    /\ live' = [w \in Wallets |-> live[w] - RefusalCharge(next)[w]]
               ELSE UNCHANGED <<live, charge>>
    /\ next' = next + 1
    /\ UNCHANGED <<balance0, kind, need, needF, executed, sources, holdCap, debitCap>>

\* Added by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): the payer of the
\* funding lane of a self-sealed envelope (Rule 5), and the client charge of a run.
FundingPayer == IF Defect = "ResidueToDeployer" THEN Deployer ELSE Sealed

RunCharge(i, w, u, uf) ==
    Mult(i, w) * u + (IF kind[i] = "P" /\ w = FundingPayer THEN uf ELSE 0)

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): a run uses at most
\* the need of its lane and of its funding lane (the per-lane check), and it charges each
\* wallet Mult times the usage of the lane, plus the usage of the funding lane on its
\* payer. It was:
\* A run starts and debits its paying wallets by at most its commitments.
\* Run ==
\*     \E i \in Envelopes :
\*         /\ ~executed[i]
\*         /\ IF Defect = "RunBeforeGate" THEN verdict[i] # "refused" ELSE verdict[i] = "admitted"
\*         /\ executed' = [executed EXCEPT ![i] = TRUE]
\*         /\ \E paid \in [Wallets -> 0..MaxNeed] :
\*               /\ \A w \in Wallets : paid[w] <= commit[i][w] /\ paid[w] <= live[w]
\*               /\ live' = [w \in Wallets |-> live[w] - paid[w]]
\*         /\ UNCHANGED <<balance0, kind, need, next, verdict, commit>>
Run ==
    \E i \in Envelopes :
        /\ ~executed[i]
        /\ IF Defect = "RunBeforeGate" THEN verdict[i] # "refused" ELSE verdict[i] = "admitted"
        /\ executed' = [executed EXCEPT ![i] = TRUE]
        /\ \E u \in 0..need[i], uf \in 0..needF[i] :
              /\ charge' = [charge EXCEPT ![i] = [w \in Wallets |-> RunCharge(i, w, u, uf)]]
              /\ live' = [w \in Wallets |-> live[w] - RunCharge(i, w, u, uf)]
        \* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 7): a
        \* run leaves the signed intent unchanged. It was:
        \* /\ UNCHANGED <<balance0, kind, need, needF, next, verdict, commit>>
        /\ UNCHANGED <<balance0, kind, need, needF, next, verdict, commit,
                       sources, holdCap, debitCap>>

Next == Gate \/ Run

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ next \in 1..(N + 1)
    /\ verdict \in [Envelopes -> {"pending", "admitted", "refused"}]
    /\ executed \in [Envelopes -> BOOLEAN]

NoOverdraft == \A w \in Wallets : CommittedOn(w) <= balance0[w]

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): each paying wallet
\* covers its share, which counts the multiplicity. It was:
\*                 \A w \in Payers(i) : CommittedBefore(i, w) + need[i] <= balance0[w])
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 7): the gate
\* also refuses an envelope whose intent does not hold, so the purses decide only an envelope
\* whose intent holds. It was:
\* PerPurseIndependence ==
\*     \A i \in Envelopes :
\*         verdict[i] # "pending" =>
\*             ((verdict[i] = "admitted") <=>
\*                 \A w \in Payers(i) : CommittedBefore(i, w) + Share(i, w) <= balance0[w])
PerPurseIndependence ==
    \A i \in Envelopes :
        verdict[i] # "pending" =>
            ((verdict[i] = "admitted") <=>
                /\ IntentHolds(i)
                /\ \A w \in Payers(i) : CommittedBefore(i, w) + Share(i, w) <= balance0[w])

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3): restated with the
\* multiplicity, for a (x) b and a (x) a. It was:
\* CompoundFullCharge ==
\*     \A i \in Envelopes :
\*         (verdict[i] = "admitted" /\ kind[i] = "ab") =>
\*             IF JointFunded
\*             THEN commit[i] = [w \in Wallets |-> IF w = Joint THEN need[i] ELSE 0]
\*             ELSE commit[i] = [w \in Wallets |-> IF w \in Components THEN need[i] ELSE 0]
CompoundFullCharge ==
    \A i \in Envelopes :
        (verdict[i] = "admitted" /\ kind[i] \in {"ab", "aa"}) =>
            commit[i] = [w \in Wallets |-> Mult(i, w) * need[i]]

GateBeforeExecute == \A i \in Envelopes : executed[i] => verdict[i] = "admitted"

ReplayAgreement ==
    next = N + 1 => \A i \in Envelopes : (verdict[i] = "admitted") = ReplayVerdicts[i]

\* Added by the ca-canary merge of 2026-11-25 (DR-139, round 3; F3).
ClientChargeWithinShare ==
    \A i \in Envelopes :
        executed[i] => \A w \in Wallets : charge[i][w] <= commit[i][w]

\* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for step 7; note
\* 30673, Q6 and Q12).
SourcesArePayers ==
    \A i \in Envelopes : verdict[i] = "admitted" => sources[i] = Payers(i)

NeedWithinSignedCaps ==
    \A i \in Envelopes :
        verdict[i] = "admitted" =>
            \A w \in Wallets : commit[i][w] <= holdCap[i] /\ commit[i][w] <= debitCap[i]

RefusalChargesNothing ==
    \A i \in Envelopes :
        (verdict[i] = "refused" /\ ~executed[i]) =>
            /\ commit[i] = [w \in Wallets |-> 0]
            /\ charge[i] = [w \in Wallets |-> 0]

=============================================================================
