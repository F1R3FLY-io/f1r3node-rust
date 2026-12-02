----------------------------- MODULE FiringLimit -----------------------------
(***************************************************************************)
(* Model M7 of the ca-canary merge of 2026-11-25 (DR-139): the declared   *)
(* limit of a firing of stored code (f1r3lang-cost-accounting.tex,        *)
(* section "Stored code and firings").                                     *)
(*                                                                         *)
(* A seal {P}[s ; n] bounds each firing of P by n phlo. A seal without a  *)
(* declared limit takes the signed phloLimit of the deployment that wrote *)
(* it, never the limit of a seal around it (F:365). The innermost seal    *)
(* bounds a firing; a continuation without a seal of its own is bounded   *)
(* by the seal around it (F:366). A stored receive fires only if the      *)
(* share of its owner's wallet covers its bound, and the bound is held    *)
(* against that wallet until the run ends (F:367-368). The owner pays     *)
(* what the firing used (F:369). A firing that exhausts its bound keeps   *)
(* the bound as its charge, and the whole run fails (F:383).              *)
(*                                                                         *)
(* The model runs one deployment (Runner) that fires NF stored            *)
(* continuations in order. Each continuation has an outer seal and,       *)
(* optionally, a seal of its own (the inner seal). Each seal names the    *)
(* deployment that wrote it and, optionally, a declared limit. The signed *)
(* phloLimit of each deployment is part of the scenario.                  *)
(*                                                                         *)
(* Step-6 extension (risk K9 of the step-5 design; Decisions 126, 129 and *)
(* 132; r28:573; FX-19 sections 000 and 2). It adds no rule; it widens    *)
(* the scenario of each firing:                                           *)
(*   holders     the wallets that hold the bound: the continuation's      *)
(*               owner, the payer, and the owners that the body names     *)
(*               (F:368, r28:573). Funded tests every holder, and the     *)
(*               firing holds its bound on each holder.                   *)
(*   sealOwner   the owner of the continuation's own seal. The payer of   *)
(*               an exhausted bound is that owner when the continuation   *)
(*               has an own seal, else the continuation's owner (FX-19    *)
(*               section 000).                                            *)
(*   chargeTo    the wallet of the seal under which the firing's work     *)
(*               runs. A seal that resolves at run time can name a wallet *)
(*               that the firing does not hold (FX-19 known issue 2).     *)
(*   price       the price that this seal's region records. The holders   *)
(*               hold the bound at the plan's price, PlanPrice.           *)
(* A firing exhausts its bound when its work passes the bound (F:383),    *)
(* when it charges a wallet that it does not hold (Decision 129; FX-19    *)
(* section 2), or when the REV of a holder passes its hold (the step-5    *)
(* design, section 5 item 8). Each holder's hold is bound * PlanPrice.    *)
(* The scenario of a firing is chosen when the firing comes up, which is  *)
(* equivalent to choosing it at the start: a firing reads only its own    *)
(* scenario and the state of the run. A firing that is not funded records *)
(* nothing of its scenario.                                               *)
(*                                                                         *)
(* Extension for a seal over several regions (rule B1 of lane S6 of this  *)
(* merge; rholang accounting/firing.rs, seal_firing_limit). It adds no    *)
(* rule but B1; it widens the seal around a continuation. A seal is the   *)
(* sequence of its regions in the canonical order of its authority. That  *)
(* order is the order of the region identities, so it is unrelated to the *)
(* limits. Each region names the deployment that wrote it, and has its    *)
(* own declared limit or none. An owner region has an owner. A Unit       *)
(* region has no owner. The limit of a region is its declared limit, or   *)
(* else the signed phloLimit of its writer (F:365). An undeclared Unit    *)
(* region carries that limit too, because the fill of its writer gives it *)
(* (firing.rs fill_firing_limits). The limit of a seal is the lowest      *)
(* limit of its owner regions, so a seal that joins several regions is    *)
(* bounded by each of them. FX-21 decision 2                              *)
(* (docs/rev-stacks/decisions/FX-21.md:21 at MERGE_HEAD) reads: "A        *)
(* compound made from a nested region carries the smaller of the two      *)
(* limits." A Unit region does not count. A seal of one region has the    *)
(* limit of that region, as before.                                       *)
(*                                                                         *)
(* The seal around a continuation has one to MaxRegions regions, and at   *)
(* least one of them is an owner region. Its owner regions carry the      *)
(* continuation's owner: the owner of a seal is its signer, which is the  *)
(* compound of the signatures of its regions when they differ             *)
(* (owner_funding.rs seal_signer), and the limit of a region does not     *)
(* depend on its signer. The own seal of a continuation is one signed     *)
(* term with one limit (firing.rs own_seal), so it is one owner region,   *)
(* of the owner of the own seal.                                          *)
(*                                                                         *)
(* Extension for received work (added by the ca-canary merge of           *)
(* 2026-12-01, lane K5, part 1; F:256, F:305, F:366; the ARB3 verdict of  *)
(* 2026-12-01, Q5; amended for RT3, Q7). It adds no rule. The body of a   *)
(* firing can run a value that it received, as the contract               *)
(* run(x) = { *x } of test C does (docs/rev-stacks/decisions/FX-19.md,    *)
(* section 5; casper/tests/v6/region_spec.rs). The value runs under the   *)
(* membrane of the continuation (F:305), so its work, up to its next      *)
(* reduction, is paid from the firing's seal and bounded by the firing's  *)
(* limit (F:256, F:366): it is part of the work of the firing (use), at   *)
(* every price that the region records, 0 included. The scenario of a     *)
(* firing chooses the part of that work that received values use          *)
(* (ReceivedParts). The model does not record that part: under the rule   *)
(* it does not change the run. Under the defect ClientLaneHeldEscapes,    *)
(* and under the defect PriceZeroReceivedUncounted at price 0, it is      *)
(* use - charged. ReceivedTermChangesBound covers only the fill of a      *)
(* limit; ReceivedWorkCountsInFiring covers the received work itself.     *)
(* Price 0 (DR-135 item 13): the owner region of an owner at price 0      *)
(* records the price 0. Its work costs no REV, and it counts toward the   *)
(* firing all the same. That work also counts against the bound of the    *)
(* caller (kappa): "Owner work at price 0 still counts against the        *)
(* caller's bound". This model has no caller's bound. CommRowAttribution  *)
(* (R-21) claims it: kappa holds the client's regions and the owner       *)
(* regions at price 0 (KappaRegions), MeteredIdentity with the control    *)
(* PriceZeroTwice checks the split, and ClientRowExcludesOwners with the  *)
(* control PriceZeroToClientRow keeps those regions out of the client's   *)
(* REV row.                                                               *)
(*                                                                         *)
(* Extension for the holds of received seals (added by the ca-canary       *)
(* merge of 2026-12-01, lane K5, part 2; F:368: "A firing's bound is held  *)
(* against its seal owner's wallet, and against any owner its body names   *)
(* directly, until the run ends."). It adds no rule. The hold walk of a    *)
(* firing (firing.rs:494-508) holds the bound against each owner that a    *)
(* seal in the stored body names. A body that received a sealed value and  *)
(* then stored a receive that uses it put that seal in the stored body. By *)
(* F:305 the firing runs such a received seal under the membrane of the    *)
(* continuation, so the owner check (check_region_signature) can refuse    *)
(* it later, and then no work of the firing runs under it. The scenario    *)
(* covers that hold: the holders of a firing may include wallets that its  *)
(* work is not charged to (chargeTo). Such a hold charges nothing          *)
(* (HoldChargesNothing). It ends with the run: the model holds the bounds  *)
(* of one run (held starts at 0 and only grows), as the node holds them    *)
(* until the run ends (FiringHolds, firing.rs:520-525) and bills nothing   *)
(* for a hold (OwnerCharge::holds, owner_funding.rs:1469-1474); F:369      *)
(* releases the rest of the bound.                                         *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   InnermostBound         a firing is bounded by its innermost seal.    *)
(*   LimitFromWriterOnly    the bound is the limit of a region of that    *)
(*                          seal: its declared limit, or the signed limit *)
(*                          of its writer.                                *)
(*   BoundHeldAgainstOwner  the bounds that the run holds on a wallet     *)
(*                          never exceed the run's share of it.           *)
(*   FailedFiringPaysBound  a firing that exhausts its bound pays the     *)
(*                          bound, the run fails, and no later            *)
(*                          continuation fires.                           *)
(*   ChargesOnlyToHolders   a firing charges only wallets that hold its   *)
(*                          bound.                                        *)
(*   BoundPaidByPayer       the bound of an exhausted firing is charged   *)
(*                          to its payer, and to no other wallet.         *)
(*   HolderRevWithinHold    the REV that a firing charges to each holder  *)
(*                          is at most the holder's hold, at mixed        *)
(*                          prices too.                                   *)
(*   BoundWithinEveryRegion the phlo that a firing is charged is at most  *)
(*                          the limit that each owner region of its       *)
(*                          bounding seal carries.                        *)
(*   BoundIsLowestRegionLimit                                             *)
(*                          the bound of a firing is the lowest limit     *)
(*                          that the owner regions of its bounding seal   *)
(*                          carry.                                        *)
(*   ReceivedWorkCountsInFiring                                           *)
(*                          the work of a received value that the body    *)
(*                          runs counts toward the firing, at every       *)
(*                          price, 0 included: a firing whose work passes *)
(*                          its bound exhausts it, and a firing that does *)
(*                          not exhaust its bound is charged its whole    *)
(*                          work (F:256, F:366; DR-135 item 13).          *)
(*   HoldChargesNothing     a wallet that holds the bound of a firing, and *)
(*                          is neither the wallet that the firing's work   *)
(*                          is charged to nor the payer of its exhausted   *)
(*                          bound, pays nothing (F:368, F:369).            *)
(* The bounding seal of a firing is the seal whose limit the node used    *)
(* (source), and the limit that a region carries is its limit after the   *)
(* fill. So the last two invariants check only how a seal combines the    *)
(* limits of its regions (B1). The choice of the seal stays the concern   *)
(* of InnermostBound, and the fill stays the concern of                   *)
(* LimitFromWriterOnly. With no defect, the bounding seal is the          *)
(* innermost seal, and each region carries its own limit.                 *)
(*                                                                         *)
(* Failing configurations (constant Defect), at least one for each        *)
(* invariant:                                                             *)
(*   OuterLimit                the bound comes from the outer seal.       *)
(*   ReceivedTermChangesBound  an undeclared limit comes from the running *)
(*                             deployment, not from the writer.           *)
(*   NoHold                    the funding test ignores the bounds that   *)
(*                             the run already holds.                     *)
(*   RefundOnExhaustion        an exhausted firing is refunded, and the   *)
(*                             run carries on.                            *)
(*   ChargeUnheldWallet        a charge to a wallet that the firing does  *)
(*                             not hold is made, and the firing goes on.  *)
(*   OuterOwnerPaysBound       the exhausted bound is charged to the      *)
(*                             continuation's owner, not to the owner of  *)
(*                             its own seal (FX-19 section 000, before    *)
(*                             the fix).                                  *)
(*   NoRevCheck                the firing compares only its phlo with the *)
(*                             bound, not each holder's REV with its hold *)
(*                             (ca-canary 3c5d4fe4c, membrane.rs           *)
(*                             Firing::charge).                           *)
(*   HighestRegionLimit        the bound is the highest limit of the      *)
(*                             owner regions of the seal.                 *)
(*   FirstRegionLimit          the bound is the limit of the first owner  *)
(*                             region in the order of the seal.           *)
(*   UnitRegionCounts          the limit of a Unit region counts in the   *)
(*                             lowest limit.                              *)
(*   ClientLaneHeldEscapes     today's code (Rule H, DR-135 item 9, with  *)
(*                             DR-140 item 5): the received value runs in *)
(*                             held_reducer of its holder, the running    *)
(*                             deployment, which is a client lane. So its *)
(*                             work goes to the client's meter at once,   *)
(*                             and does not count toward the firing (test *)
(*                             C: the firing is charged 0, and the heavy  *)
(*                             term completes at a client limit of        *)
(*                             900,000).                                  *)
(*   PriceZeroReceivedUncounted                                           *)
(*                             the received work of a firing whose region *)
(*                             records the price 0 costs no REV, and the  *)
(*                             meter drops it from the firing (added by   *)
(*                             the ca-canary merge of 2026-12-01, lane    *)
(*                             K5, for RT3, Q7; DR-135 item 13).          *)
(*   HoldCharged               a firing charges its work to each wallet    *)
(*                             that holds its bound, not only to the       *)
(*                             wallet that its work runs under (added by   *)
(*                             the ca-canary merge of 2026-12-01, lane K5, *)
(*                             part 2; F:368).                             *)
(* The charge of a firing is at most its bound, so a charge above the     *)
(* limit of an owner region needs a bound above the lowest limit:         *)
(* HighestRegionLimit refutes BoundWithinEveryRegion and                  *)
(* BoundIsLowestRegionLimit, and its configuration names the first.       *)
(* FirstRegionLimit only raises the bound. Its configuration has one      *)
(* owner and MaxUse = 1, so no firing is charged above the lowest limit   *)
(* there, and it refutes BoundIsLowestRegionLimit only. UnitRegionCounts  *)
(* can only lower the bound, so it refutes BoundIsLowestRegionLimit only. *)
(*                                                                         *)
(* Scope (the ca-canary merge of 2026-11-30, R-17, arbitration verdict    *)
(* B'', change 3): a holder of this model is one wallet. A holder whose   *)
(* seal is a compound of several leaves has one atom for each leaf; each  *)
(* atom holds the whole bound at the plan price and pays the full charge, *)
(* and the firing counts its work once against its bound (F:296, F:365,   *)
(* F:368). Part E of the Rocq version (theories/FiringLimit.v) proves     *)
(* these for every number of leaves, with three negative controls.        *)
(*                                                                        *)
(* Bound to: the branch meter in the protocol-6 executor (step 6 of the   *)
(* merge plan), casper/tests/v6/region_spec.rs (the limit tests) and      *)
(* rholang accounting/firing/tests.rs                                     *)
(* (a_seal_is_bounded_by_the_lowest_limit_of_its_owner_regions).          *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, Sequences

CONSTANTS
    NF,           \* the number of stored continuations that the run fires
    Owners,       \* a set of model values: the wallets of the seal owners
    Writers,      \* a set of model values: the deployments that wrote seals
    Runner,       \* the deployment whose run fires the stored code
    SignedLimits, \* the signed phloLimits that a deployment may carry
    Limits,       \* the declared limits that a seal may carry
    MaxUse,       \* each firing uses 0..MaxUse phlo
    MaxFree,      \* the free REV of each owner wallet at the pre-state
    NRuns,        \* the number of runs admitted to the block
    Prices,       \* the prices that the region of a firing's work may record
    Defect        \* "None", "OuterLimit", "ReceivedTermChangesBound", "NoHold",
                  \* "RefundOnExhaustion", "ChargeUnheldWallet",
                  \* "OuterOwnerPaysBound", "NoRevCheck", "HighestRegionLimit",
                  \* "FirstRegionLimit", "UnitRegionCounts", "ClientLaneHeldEscapes",
                  \* "PriceZeroReceivedUncounted" or "HoldCharged"

NoLimit == 0
PlanPrice == 1
MaxRegions == 2   \* the most regions of the seal around a continuation
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, rule B1 of lane S6): MaxRegions and the
\* defects HighestRegionLimit, FirstRegionLimit and UnitRegionCounts are added. It was:
\* ASSUME /\ NF \in Nat \ {0}
\*        /\ NoLimit \notin Limits
\*        /\ Limits \subseteq Nat \ {0}
\*        /\ Runner \notin Writers
\*        /\ SignedLimits \subseteq Nat \ {0} /\ SignedLimits # {}
\*        /\ MaxUse \in Nat /\ MaxFree \in Nat /\ NRuns \in Nat \ {0}
\*        /\ Prices \subseteq Nat \ {0} /\ PlanPrice \in Prices
\*        /\ Defect \in {"None", "OuterLimit", "ReceivedTermChangesBound", "NoHold",
\*                       "RefundOnExhaustion", "ChargeUnheldWallet",
\*                       "OuterOwnerPaysBound", "NoRevCheck"}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:256, F:366): the defect
\* ClientLaneHeldEscapes is added. It was:
\*        /\ Defect \in {"None", "OuterLimit", "ReceivedTermChangesBound", "NoHold",
\*                       "RefundOnExhaustion", "ChargeUnheldWallet",
\*                       "OuterOwnerPaysBound", "NoRevCheck", "HighestRegionLimit",
\*                       "FirstRegionLimit", "UnitRegionCounts"}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1, for RT3, Q7; DR-135 item 13):
\* a price may be 0, and the defect PriceZeroReceivedUncounted is added. It was:
\*        /\ Prices \subseteq Nat \ {0} /\ PlanPrice \in Prices
\*        /\ MaxRegions \in Nat \ {0}
\*        /\ Defect \in {"None", "OuterLimit", "ReceivedTermChangesBound", "NoHold",
\*                       "RefundOnExhaustion", "ChargeUnheldWallet",
\*                       "OuterOwnerPaysBound", "NoRevCheck", "HighestRegionLimit",
\*                       "FirstRegionLimit", "UnitRegionCounts", "ClientLaneHeldEscapes"}
\* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:368): the defect HoldCharged is
\* added. It was:
\*        /\ Defect \in {"None", "OuterLimit", "ReceivedTermChangesBound", "NoHold",
\*                       "RefundOnExhaustion", "ChargeUnheldWallet",
\*                       "OuterOwnerPaysBound", "NoRevCheck", "HighestRegionLimit",
\*                       "FirstRegionLimit", "UnitRegionCounts", "ClientLaneHeldEscapes",
\*                       "PriceZeroReceivedUncounted"}
ASSUME /\ NF \in Nat \ {0}
       /\ NoLimit \notin Limits
       /\ Limits \subseteq Nat \ {0}
       /\ Runner \notin Writers
       /\ SignedLimits \subseteq Nat \ {0} /\ SignedLimits # {}
       /\ MaxUse \in Nat /\ MaxFree \in Nat /\ NRuns \in Nat \ {0}
       /\ Prices \subseteq Nat /\ PlanPrice \in Prices
       /\ MaxRegions \in Nat \ {0}
       /\ Defect \in {"None", "OuterLimit", "ReceivedTermChangesBound", "NoHold",
                      "RefundOnExhaustion", "ChargeUnheldWallet",
                      "OuterOwnerPaysBound", "NoRevCheck", "HighestRegionLimit",
                      "FirstRegionLimit", "UnitRegionCounts", "ClientLaneHeldEscapes",
                      "PriceZeroReceivedUncounted", "HoldCharged"}

Firings == 1..NF
NoOwner == "none"

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, rule B1 of lane S6): a seal is the
\* sequence of its regions, and NoSeal is the empty sequence. It was:
\* Seals == [declared : Limits \cup {NoLimit}, writer : Writers]
\* NoSeal == [declared |-> NoLimit, writer |-> "none"]
(* Extension: the seals of a continuation. An owner region of the wallet  *)
(* w has the owner w. A Unit region has no owner. Each region declares a  *)
(* limit or none.                                                         *)
OwnerRegions(w) == [owner : {w}, declared : Limits \cup {NoLimit}, writer : Writers]
UnitRegions == [owner : {NoOwner}, declared : Limits \cup {NoLimit}, writer : Writers]
IsOwnerRegion(r) == r.owner # NoOwner

(* The seals around a continuation of the owner w: one to MaxRegions      *)
(* distinct regions in the order of the authority, at least one of them   *)
(* an owner region of w. The own seals of the owner w: one owner region   *)
(* of w.                                                                  *)
SealsOf(w) ==
    UNION {{s \in [1..n -> OwnerRegions(w) \cup UnitRegions] :
               /\ \A i, j \in 1..n : i # j => s[i] # s[j]
               /\ \E i \in 1..n : IsOwnerRegion(s[i])} : n \in 1..MaxRegions}
OwnSealsOf(w) == {<<r>> : r \in OwnerRegions(w)}
NoSeal == <<>>

VARIABLES
    free,       \* the free REV of each owner wallet at the pre-state
    signed,     \* the signed phloLimit of each deployment
    owner,      \* the owner wallet of each continuation
    outer,      \* the outer seal of each continuation
    inner,      \* the seal of each continuation itself, or NoSeal
    use,        \* the phlo that each firing uses
    sealOwner,  \* the owner of each continuation's own seal
    holders,    \* the wallets that hold the bound of each firing
    chargeTo,   \* the wallet of the seal under which each firing's work runs
    price,      \* the price that this seal's region records
    next,       \* the next continuation to fire
    held,       \* the bounds that the run holds on each wallet
    fired,      \* whether each continuation fired
    bound,      \* the bound of each firing
    source,     \* the seal whose limit bounded each firing
    charged,    \* the charge of each firing
    rev,        \* the REV that each firing charges to each wallet
    failed,     \* whether the run failed
    exhausted   \* the firing that exhausted its bound, or 0

scenario == <<free, signed>>
recorded == <<owner, outer, inner, use, sealOwner, holders, chargeTo, price>>
vars == <<scenario, recorded, next, held, fired, bound, source, charged, rev,
          failed, exhausted>>

(* The innermost seal of a continuation with the outer seal out and the   *)
(* own seal inn (F:366).                                                   *)
InnermostOf(out, inn) == IF inn # NoSeal THEN inn ELSE out
InnermostKindOf(inn) == IF inn # NoSeal THEN "inner" ELSE "outer"

HasInner(f) == inner[f] # NoSeal
Innermost(f) == InnermostOf(outer[f], inner[f])
InnermostKind(f) == InnermostKindOf(inner[f])

(* The seal whose limit bounded the firing f, as the node chose it        *)
(* (source).                                                              *)
BoundingSeal(f) == IF source[f] = "inner" THEN inner[f] ELSE outer[f]

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, rule B1 of lane S6): the limit of a
\* region, as a seal of one region had it. It was:
\* WriterLimit(seal) ==
\*     IF seal.declared # NoLimit THEN seal.declared ELSE signed[seal.writer]
(* The limit of a region: its declared limit, or the signed limit of its  *)
(* writer (F:365).                                                        *)
WriterLimit(r) ==
    IF r.declared # NoLimit THEN r.declared ELSE signed[r.writer]

Min(S) == CHOOSE m \in S : \A x \in S : m <= x
Max(S) == CHOOSE m \in S : \A x \in S : m >= x
OwnerIndices(s) == {i \in DOMAIN s : IsOwnerRegion(s[i])}

(* The limit that a region carries after the fill (firing.rs              *)
(* fill_firing_limits): the limit of the region. The defect               *)
(* ReceivedTermChangesBound fills in the signed limit of the running      *)
(* deployment instead.                                                    *)
NodeRegionLimit(r) ==
    IF Defect = "ReceivedTermChangesBound" /\ r.declared = NoLimit
    THEN signed[Runner]
    ELSE WriterLimit(r)

(* B1: the limit of a seal is the lowest limit that its owner regions     *)
(* carry (firing.rs seal_firing_limit).                                   *)
LowestRegionLimit(s) == Min({NodeRegionLimit(s[i]) : i \in OwnerIndices(s)})

(* The seal and the limit that the node uses, with the defects.           *)
ChosenKindOf(inn) == IF Defect = "OuterLimit" THEN "outer" ELSE InnermostKindOf(inn)
ChosenOf(out, inn) == IF ChosenKindOf(inn) = "inner" THEN inn ELSE out
CountedIndices(s) ==
    IF Defect = "UnitRegionCounts" THEN DOMAIN s ELSE OwnerIndices(s)
ChosenSealLimit(s) ==
    CASE Defect = "HighestRegionLimit" ->
             Max({NodeRegionLimit(s[i]) : i \in OwnerIndices(s)})
      [] Defect = "FirstRegionLimit" ->
             NodeRegionLimit(s[Min(OwnerIndices(s))])
      [] OTHER ->
             Min({NodeRegionLimit(s[i]) : i \in CountedIndices(s)})
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, rule B1 of lane S6): the limit of the
\* chosen seal combines the limits that its regions carry. It was:
\* ChosenLimitOf(out, inn) ==
\*     IF Defect = "ReceivedTermChangesBound" /\ ChosenOf(out, inn).declared = NoLimit
\*     THEN signed[Runner]
\*     ELSE WriterLimit(ChosenOf(out, inn))
ChosenLimitOf(out, inn) == ChosenSealLimit(ChosenOf(out, inn))

(* The run's share of a wallet: free(W)/n at the pre-state (F:368).       *)
Share(w) == free[w] \div NRuns

(* Every holder of the firing covers the bound (F:367-368; Decision 129). *)
Funded(hs, b) ==
    IF Defect = "NoHold" THEN \A w \in hs : b <= Share(w)
    ELSE \A w \in hs : held[w] + b <= Share(w)

(* The payer of an exhausted bound: the owner of the continuation's own   *)
(* seal, else the continuation's owner (FX-19 section 000).               *)
PayerOf(o, inn, so) == IF inn # NoSeal THEN so ELSE o
Payer(f) == PayerOf(owner[f], inner[f], sealOwner[f])

(* The three ways in which a firing exhausts its bound.                   *)
OverBound(u, b) == u > b
UnheldCharge(u, c, hs) == u > 0 /\ c \notin hs /\ Defect # "ChargeUnheldWallet"
OverHold(u, c, hs, p, b) ==
    c \in hs /\ u * p > b * PlanPrice /\ Defect # "NoRevCheck"
Exhausts(u, c, hs, p, b) ==
    OverBound(u, b) \/ UnheldCharge(u, c, hs) \/ OverHold(u, c, hs, p, b)

Init ==
    /\ free \in [Owners -> 0..MaxFree]
    /\ signed \in [Writers \cup {Runner} -> SignedLimits]
    /\ owner = [f \in Firings |-> NoOwner]
    /\ outer = [f \in Firings |-> NoSeal]
    /\ inner = [f \in Firings |-> NoSeal]
    /\ use = [f \in Firings |-> 0]
    /\ sealOwner = [f \in Firings |-> NoOwner]
    /\ holders = [f \in Firings |-> {}]
    /\ chargeTo = [f \in Firings |-> NoOwner]
    /\ price = [f \in Firings |-> PlanPrice]
    /\ next = 1
    /\ held = [w \in Owners |-> 0]
    /\ fired = [f \in Firings |-> FALSE]
    /\ bound = [f \in Firings |-> 0]
    /\ source = [f \in Firings |-> "none"]
    /\ charged = [f \in Firings |-> 0]
    /\ rev = [f \in Firings |-> [w \in Owners |-> 0]]
    /\ failed = FALSE
    /\ exhausted = 0

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1, for RT3, Q7): the parts of the
\* work u that received values may use. Under the rule a part does not change the run, so the
\* scenario takes all of u, and the defects that read the part take every part. Every part gives
\* the same states under the rule: on FiringLimit.cfg with the prices {1, 2}, a part over 0..u
\* reached the 2,270,924 distinct states of the model without a part, from 2.8 times the
\* generated states (lane K5, 2026-12-01).
ReceivedParts(u) ==
    IF Defect \in {"ClientLaneHeldEscapes", "PriceZeroReceivedUncounted"} THEN 0..u ELSE {u}

(* The scenario of a firing: its owner o, outer seal out, own seal inn,   *)
(* use u, own seal owner so, holders hs, charged wallet c and price p.    *)
(* The owner regions of out carry o, and the region of inn carries so. A  *)
(* continuation without an own seal has so = o. The holders contain the   *)
(* owner and the payer. A firing that uses nothing charges its owner at   *)
(* the plan's price.                                                      *)
Fire ==
    /\ next \in Firings
    /\ ~failed
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139, rule B1 of lane S6): the outer
    \* seal is a seal of the owner o, and the own seal is one owner region of so. It was:
    \* /\ \E o \in Owners, out \in Seals, inn \in Seals \cup {NoSeal}, u \in 0..MaxUse,
    \*       so \in Owners, hs \in SUBSET Owners, c \in Owners, p \in Prices :
    \* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:256, F:305, F:366): the
    \* scenario also chooses the part r of the work u that received values use (ReceivedParts).
    \* It was:
    \*    \E out \in SealsOf(o), inn \in OwnSealsOf(so) \cup {NoSeal} :
    /\ \E o \in Owners, so \in Owners, u \in 0..MaxUse, hs \in SUBSET Owners,
          c \in Owners, p \in Prices :
       \E r \in ReceivedParts(u), out \in SealsOf(o), inn \in OwnSealsOf(so) \cup {NoSeal} :
         /\ inn = NoSeal => so = o
         /\ {o, PayerOf(o, inn, so)} \subseteq hs
         /\ u = 0 => (c = o /\ p = PlanPrice)
         /\ LET f == next
                b == ChosenLimitOf(out, inn)
                payer == IF Defect = "OuterOwnerPaysBound" THEN o ELSE PayerOf(o, inn, so)
                \* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1): the work
                \* that counts toward the firing. It is all of u, at every price (F:256,
                \* F:366; DR-135 item 13). The defect ClientLaneHeldEscapes counts u - r:
                \* the received work leaves the firing for the client's meter. The defect
                \* PriceZeroReceivedUncounted counts u - r at price 0.
                counted == IF \/ Defect = "ClientLaneHeldEscapes"
                              \/ Defect = "PriceZeroReceivedUncounted" /\ p = 0
                           THEN u - r
                           ELSE u
            IN IF ~Funded(hs, b)
               THEN /\ next' = next + 1
                    /\ UNCHANGED <<scenario, recorded, held, fired, bound, source,
                                   charged, rev, failed, exhausted>>
               ELSE /\ owner' = [owner EXCEPT ![f] = o]
                    /\ outer' = [outer EXCEPT ![f] = out]
                    /\ inner' = [inner EXCEPT ![f] = inn]
                    /\ use' = [use EXCEPT ![f] = u]
                    /\ sealOwner' = [sealOwner EXCEPT ![f] = so]
                    /\ holders' = [holders EXCEPT ![f] = hs]
                    /\ chargeTo' = [chargeTo EXCEPT ![f] = c]
                    /\ price' = [price EXCEPT ![f] = p]
                    /\ held' = [w \in Owners |-> IF w \in hs THEN held[w] + b ELSE held[w]]
                    /\ fired' = [fired EXCEPT ![f] = TRUE]
                    /\ bound' = [bound EXCEPT ![f] = b]
                    /\ source' = [source EXCEPT ![f] = ChosenKindOf(inn)]
                    \* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 1): the
                    \* counted work exhausts the bound, and is charged. It was (the lines
                    \* that change):
                    \* /\ IF Exhausts(u, c, hs, p, b)
                    \*    ELSE /\ charged' = [charged EXCEPT ![f] = u]
                    \*         /\ rev' = [rev EXCEPT ![f] =
                    \*                      [w \in Owners |-> IF w = c THEN u * p ELSE 0]]
                    /\ IF Exhausts(counted, c, hs, p, b)
                       THEN /\ exhausted' = f
                            /\ IF Defect = "RefundOnExhaustion"
                               THEN /\ charged' = [charged EXCEPT ![f] = 0]
                                    /\ rev' = [rev EXCEPT ![f] = [w \in Owners |-> 0]]
                                    /\ failed' = FALSE
                               ELSE /\ charged' = [charged EXCEPT ![f] = b]
                                    /\ rev' = [rev EXCEPT ![f] =
                                                 [w \in Owners |->
                                                    IF w = payer THEN b * PlanPrice ELSE 0]]
                                    /\ failed' = TRUE
                       \* Changed by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:368):
                       \* the defect HoldCharged also charges the work to each holder. It was:
                       \*      /\ rev' = [rev EXCEPT ![f] =
                       \*                   [w \in Owners |-> IF w = c THEN counted * p ELSE 0]]
                       ELSE /\ charged' = [charged EXCEPT ![f] = counted]
                            /\ rev' = [rev EXCEPT ![f] =
                                         [w \in Owners |->
                                            IF w = c \/ (Defect = "HoldCharged" /\ w \in hs)
                                            THEN counted * p
                                            ELSE 0]]
                            /\ UNCHANGED <<failed, exhausted>>
                    /\ next' = next + 1
                    /\ UNCHANGED scenario

Next == Fire

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ next \in 1..(NF + 1)
    /\ held \in [Owners -> Nat]
    /\ holders \in [Firings -> SUBSET Owners]
    /\ rev \in [Firings -> [Owners -> Nat]]
    /\ failed \in BOOLEAN
    /\ exhausted \in 0..NF

InnermostBound ==
    \A f \in Firings : fired[f] => source[f] = InnermostKind(f)

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, rule B1 of lane S6): the bound is the
\* limit of a region of the innermost seal. It was:
\* LimitFromWriterOnly ==
\*     \A f \in Firings : fired[f] => bound[f] = WriterLimit(Innermost(f))
LimitFromWriterOnly ==
    \A f \in Firings : fired[f] =>
        bound[f] \in {WriterLimit(Innermost(f)[i]) : i \in DOMAIN Innermost(f)}

BoundHeldAgainstOwner ==
    \A w \in Owners : held[w] <= Share(w)

FailedFiringPaysBound ==
    exhausted # 0 =>
        /\ charged[exhausted] = bound[exhausted]
        /\ failed
        /\ \A g \in Firings : g > exhausted => ~fired[g]

ChargesOnlyToHolders ==
    \A f \in Firings : \A w \in Owners : rev[f][w] > 0 => w \in holders[f]

BoundPaidByPayer ==
    exhausted # 0 =>
        rev[exhausted] = [w \in Owners |->
                            IF w = Payer(exhausted) THEN bound[exhausted] * PlanPrice ELSE 0]

HolderRevWithinHold ==
    \A f \in Firings : \A w \in holders[f] : rev[f][w] <= bound[f] * PlanPrice

BoundWithinEveryRegion ==
    \A f \in Firings : fired[f] =>
        \A i \in OwnerIndices(BoundingSeal(f)) :
            charged[f] <= NodeRegionLimit(BoundingSeal(f)[i])

BoundIsLowestRegionLimit ==
    \A f \in Firings : fired[f] => bound[f] = LowestRegionLimit(BoundingSeal(f))

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 1; F:256, F:305, F:366; the ARB3
\* verdict of 2026-12-01, Q5): a received value runs under the membrane of the continuation,
\* so its work, up to its next reduction, is paid from the firing's seal and bounded by the
\* firing's limit. It counts toward the firing: a firing whose work, received work included,
\* passes its bound exhausts it, and a firing that does not exhaust its bound is charged its
\* whole work. The defect ClientLaneHeldEscapes violates it (test C). It holds at every price,
\* 0 included (DR-135 item 13; for RT3, Q7), and the defect PriceZeroReceivedUncounted violates
\* it at price 0.
ReceivedWorkCountsInFiring ==
    \A f \in Firings : fired[f] =>
        /\ use[f] > bound[f] => exhausted = f
        /\ exhausted # f => charged[f] = use[f]

\* Added by the ca-canary merge of 2026-12-01 (lane K5, part 2; F:368, F:369): a hold charges
\* nothing. A firing holds its bound against each of its holders (Funded, held), among them the
\* owners that its body names (F:368), and a received seal there may be refused later by the
\* owner check (F:305, F:307). A holder that is neither the wallet that the firing's work runs
\* under (chargeTo) nor the payer of the firing's exhausted bound pays nothing. The hold ends
\* with the run (the header gives the reason). The defect HoldCharged violates it.
HoldChargesNothing ==
    \A f \in Firings : \A w \in holders[f] :
        w # chargeTo[f] /\ ~(exhausted = f /\ w = Payer(f)) => rev[f][w] = 0

=============================================================================
