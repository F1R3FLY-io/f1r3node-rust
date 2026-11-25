------------------------- MODULE V6MergeSerialization -------------------------
(***************************************************************************)
(* DR-120 (gap G9): the interim merge rule of an offered-funded v6 shard,  *)
(* as a bounded model (v4 section 6).                                      *)
(*                                                                         *)
(* A scenario is one merge scope: deploy chains grouped into branches, the *)
(* base value of one IntegerAdd number channel L, and whether the base     *)
(* holds one number on a single-value cell V. Every validator computes the *)
(* slow path and the fast path as deterministic operators of the scenario  *)
(* and of one arrival permutation of the branches. Init stores both        *)
(* results for every arrival permutation, and the invariants compare them. *)
(*                                                                         *)
(* The slow path is dev's settled and base partitions, the S3 pre-check    *)
(* and availability walk, the ordered pass (S5 in the order K, then the    *)
(* S6 repair loop) and compose. The fast path is the predicate F5 to F13   *)
(* and compose of every chain.                                             *)
(*                                                                         *)
(* Changed by DR-138 (M-SIB, B3-J): the slow path runs dev's retry and     *)
(* split closure around the ordered pass. Each round runs S1 to S4 on the  *)
(* chains that the retry has not forced out, then S5 and the final         *)
(* balances as one joint loop. The split walks again, rejects untagged     *)
(* writes to folded channels, and runs dev's sibling and lineage rules.    *)
(* The retry forces out what the split removes and runs the round again,   *)
(* until the split removes nothing. The S6 repair loop is SUPERSEDED.      *)
(*                                                                         *)
(* Added by DR-138 item 19 (ruling of 2026-11-23): the slow result also    *)
(* holds dev's result on the same scope (DevRetry), on scopes whose rounds *)
(* decide nothing in dev's resolution (DevQuiet). DevParity requires the   *)
(* two to agree there. RoundWalk gates S3's availability walk and          *)
(* UntaggedSplit gates the untagged step of dev's split.                   *)
(* WalkBranchFold gates the rule of dev's availability walk that rejects a *)
(* chain with a plain change on a channel that another chain of its branch *)
(* folds (dag_merger.rs:183-193). Fast-path F11 runs the same walk, so the *)
(* walk, not F12, keeps a plain writer that shares its folder's branch out *)
(* of the fast path.                                                       *)
(* Scope boundary: the caller's settled-rejection tripwire                 *)
(* (interpreter_util.rs:2621, called at :2270) is outside the model. Dev's *)
(* walk and untagged rules take no settled set, so they can remove a       *)
(* settled chain. The tripwire then fails the merge on both arms alike,    *)
(* and the model's results are those of the merge before the tripwire.     *)
(*                                                                         *)
(* Each boolean constant enables one check of the rule. The safe           *)
(* configuration enables all of them. Each Unsafe configuration disables   *)
(* one check and must violate the invariant that the check protects.       *)
(*                                                                         *)
(* Values are scaled: MAX = 1 and MIN = -1 stand for 2^256 - 1 and         *)
(* -(2^256 - 1), and every diff and base value lies in -1..1.              *)
(***************************************************************************)
EXTENDS Integers, Sequences, FiniteSets

CONSTANTS Scenarios,
          UseKOrder,              \* S5 walks in K, not in arrival order
          UseClaims,              \* S5 checks conflicts with kept candidates
          UseRecheck,             \* S6.2 re-checks conflicts after a shrink
                                  \* (DR-138: read only without UseRetry)
          UseMixingCheck,         \* S5 checks folded/plain mixing (C1)
          NormalizedOverfill,     \* the overfill dry run normalizes (LOW-3)
          ShapeGuard,             \* dev's retired datum-shape guard runs (DR-138)
          RawDuplicateCheck,      \* F5 reads the raw chain list (C2)
          SignSplitPrecheck,      \* S3 bounds sign splits, not net totals (C4)
          UserSystemSplit,        \* S3 bounds user and system parts (LOW-4)
          UsePrecheck,            \* S3 runs the pre-check at all
          AnyContributorFallback, \* S6.4 may drop any contributor (HIGH-1)
          MergeTypeCheck,         \* S5 rejects a second merge type (LOW-4)
          UseRepair,              \* S6.4 repairs the final balances
                                  \* (DR-138: inside the joint loop)
          UseBasePartition,       \* dev's base partition runs
          StampFastPath,          \* F4 stamps chains with prior losses (MEDIUM-2)
          ChainLevelP5,           \* F10 uses the chain-level map (LOW-5)
          FullLedgerFastPath,     \* F13 uses the full-set ledger (C3)
          PinnedFirst,            \* K puts settled candidates first (#341)
          \* Changed by DR-138 (M-SIB): four flags follow.
          \* LossesFirst             \* K puts prior losses next (#294)
          LossesFirst,            \* K puts prior losses next (#294)
          UseRetry,               \* dev's retry runs the round again (DR-138)
          JointBalance,           \* S5 walks again after a balance victim (DR-138)
          UseSiblingClosure,      \* dev's split runs the sibling rule (DR-138)
          \* Changed by DR-138 item 19 (ruling of 2026-11-23): three flags follow.
          \* SiblingDropSeeds        \* dropped chains seed the sibling rule (DR-138)
          SiblingDropSeeds,       \* dropped chains seed the sibling rule (DR-138)
          RoundWalk,              \* S3 walks each branch inside the round (DR-120)
          UntaggedSplit,          \* dev's split rejects untagged writers (DR-138)
          WalkBranchFold          \* dev's walk rejects a plain change on a
                                  \* channel that its branch folds (DR-138)

\* Changed by DR-138 (M-SIB): the tuple holds the four new flags.
\* Flags == <<UseKOrder, UseClaims, UseRecheck, UseMixingCheck, NormalizedOverfill,
\*            ShapeGuard,
\*            RawDuplicateCheck, SignSplitPrecheck, UserSystemSplit, UsePrecheck,
\*            AnyContributorFallback, MergeTypeCheck, UseRepair, UseBasePartition,
\*            StampFastPath, ChainLevelP5, FullLedgerFastPath, PinnedFirst, LossesFirst>>
\* Changed by DR-138 item 19 (ruling of 2026-11-23): the tuple holds the three
\* new flags.
\* Flags == <<UseKOrder, UseClaims, UseRecheck, UseMixingCheck, NormalizedOverfill,
\*            ShapeGuard,
\*            RawDuplicateCheck, SignSplitPrecheck, UserSystemSplit, UsePrecheck,
\*            AnyContributorFallback, MergeTypeCheck, UseRepair, UseBasePartition,
\*            StampFastPath, ChainLevelP5, FullLedgerFastPath, PinnedFirst, LossesFirst,
\*            UseRetry, JointBalance, UseSiblingClosure, SiblingDropSeeds>>
Flags == <<UseKOrder, UseClaims, UseRecheck, UseMixingCheck, NormalizedOverfill,
           ShapeGuard,
           RawDuplicateCheck, SignSplitPrecheck, UserSystemSplit, UsePrecheck,
           AnyContributorFallback, MergeTypeCheck, UseRepair, UseBasePartition,
           StampFastPath, ChainLevelP5, FullLedgerFastPath, PinnedFirst, LossesFirst,
           UseRetry, JointBalance, UseSiblingClosure, SiblingDropSeeds,
           RoundWalk, UntaggedSplit, WalkBranchFold>>
ASSUME \A i \in 1..Len(Flags) : Flags[i] \in BOOLEAN

MAX == 1
MIN == -1
NONE == 9

VARIABLES s, derived, slow, fast
vars == <<s, derived, slow, fast>>

(***************************************************************************)
(* Chains. A chain record has these fields:                                *)
(*   id        its rank in the DeployChainIndex order (distinct)          *)
(*   cand      its branch                                                 *)
(*   pinned    settled in the floor                                       *)
(*   loss      prior-loss count; height: source height                    *)
(*   deploy, cost   its user deploy id and cost (chain equality)          *)
(*   u, y      user and system diff on L, or NONE; mt: "add" or "or"      *)
(*   claim     "none", "folded" or "plain" on a claim channel (C1)         *)
(*   vadd, vrm datums it adds to and removes from cell V                  *)
(*   prod, cons     a produce and a consume on a channel P                *)
(*   ancs      ids of chains whose source block is a strict ancestor of   *)
(*             this chain's source block (transitively closed)           *)
(*   baseConf  conflicts with the base's own content                      *)
(* Added by DR-138 (M-SIB):                                                *)
(*   blk       its source block; chains of one block share ancs and       *)
(*             height                                                     *)
(*   sh        the channels on which it carries its block's diff (datum   *)
(*             or continuation changes), other than the folded number     *)
(*             channels (dev's unseparable channels,                      *)
(*             dag_merger.rs:339-351)                                     *)
(*   drop      "none", or how dev's scope filter dropped it before        *)
(*             resolution: "dedup" (a fresher copy, or settled in the     *)
(*             base) or "seed" (its name seed is held by the base)        *)
(* Dev's channel predicate is asymmetric: it ignores the channels that    *)
(* the kept chain folds. The model's [sh] holds only channels that no     *)
(* chain folds, so the relation is symmetric here. A channel that one     *)
(* chain folds and another writes plain is the claim relation (C1).       *)
(***************************************************************************)
HasU(c) == c.u # NONE
HasY(c) == c.y # NONE
HasL(c) == HasU(c) \/ HasY(c)
UVal(c) == IF HasU(c) THEN c.u ELSE 0
YVal(c) == IF HasY(c) THEN c.y ELSE 0
CVal(c) == UVal(c) + YVal(c)
Pos(x) == IF x > 0 THEN x ELSE 0
Neg(x) == IF x < 0 THEN x ELSE 0

Part(c, k) ==
    CASE k = "u+" -> Pos(UVal(c)) [] k = "u-" -> Neg(UVal(c))
      [] k = "y+" -> Pos(YVal(c)) [] k = "y-" -> Neg(YVal(c))
      [] k = "c+" -> Pos(CVal(c)) [] k = "c-" -> Neg(CVal(c))
      [] k = "u" -> UVal(c) [] k = "y" -> YVal(c) [] k = "c" -> CVal(c)
      [] k = "loss" -> c.loss

RECURSIVE Sum(_, _)
Sum(S, k) == IF S = {} THEN 0
             ELSE LET c == CHOOSE x \in S : TRUE IN Part(c, k) + Sum(S \ {c}, k)

Fits(p, n) == p <= MAX /\ n >= MIN

Max(S) == CHOOSE m \in S : \A x \in S : x <= m
Min(S) == CHOOSE m \in S : \A x \in S : m <= x

RECURSIVE SortNat(_)
SortNat(S) == IF S = {} THEN << >> ELSE LET m == Min(S) IN <<m>> \o SortNat(S \ {m})

SortedIds(A) == SortNat({c.id : c \in A})

RECURSIVE LexLess(_, _)
LexLess(a, b) ==
    IF a = << >> THEN b # << >>
    ELSE IF b = << >> THEN FALSE
    ELSE IF Head(a) < Head(b) THEN TRUE
    ELSE IF Head(a) > Head(b) THEN FALSE
    ELSE LexLess(Tail(a), Tail(b))

(* ----- conflicts ----- *)

\* A race on one IO event: a listed race, or two removals of one datum.
Race(a, b) == {a.id, b.id} \in s.races \/ (a.vrm \cap b.vrm # {})

\* dev's conflict test on two chains as units (merging_logic.rs:262-470).
ChainConflict(a, b) ==
    \/ Race(a, b)
    \/ (a.prod /\ ~a.cons /\ b.cons /\ ~b.prod)
    \/ (b.prod /\ ~b.cons /\ a.cons /\ ~a.prod)

\* A branch's own COMMs destroy its produce when it also consumes on P.
NetProd(A) == (\E a \in A : a.prod) /\ ~(\E a \in A : a.cons)
NetCons(A) == (\E a \in A : a.cons) /\ ~(\E a \in A : a.prod)

\* The event-log part of dev's branch conflict map.
EventConflict(A, B) ==
    \/ \E a \in A, b \in B : Race(a, b)
    \/ (NetProd(A) /\ NetCons(B))
    \/ (NetProd(B) /\ NetCons(A))

\* dev's branch conflict map with its same-user-deploy-id pass
\* (dag_merger.rs:1776-1810).
CandConflict(A, B) == EventConflict(A, B) \/ \E a \in A, b \in B : a.deploy = b.deploy

\* C1: folded and plain claims on one channel mix.
CrossMix(A, B) ==
    \E a \in A, b \in B : (a.claim = "folded" /\ b.claim = "plain")
                       \/ (a.claim = "plain" /\ b.claim = "folded")

(* ----- the number channel L ----- *)

AddChains(S) == {c \in S : HasL(c) /\ c.mt = "add"}
TypesAgree(S) == \A a, b \in {c \in S : HasL(c)} : a.mt = b.mt

UserFits(B) == Fits(Sum(AddChains(B), "u+"), Sum(AddChains(B), "u-"))
SystemFits(B) == Fits(Sum(AddChains(B), "y+"), Sum(AddChains(B), "y-"))
CombinedFits(B) == Fits(Sum(AddChains(B), "c+"), Sum(AddChains(B), "c-"))
SplitsFit(B) ==
    /\ UserFits(B) /\ SystemFits(B)
    /\ Fits(Sum(AddChains(B), "u+") + Sum(AddChains(B), "y+"),
            Sum(AddChains(B), "u-") + Sum(AddChains(B), "y-"))
TotalsFit(B) ==
    /\ MIN <= Sum(AddChains(B), "u") /\ Sum(AddChains(B), "u") <= MAX
    /\ MIN <= Sum(AddChains(B), "y") /\ Sum(AddChains(B), "y") <= MAX
    /\ MIN <= Sum(AddChains(B), "c") /\ Sum(AddChains(B), "c") <= MAX

\* S3: ledger::branch_valid and its controls.
Precheck(B) ==
    \/ ~UsePrecheck
    \/ /\ TypesAgree(B)
       /\ IF ~SignSplitPrecheck THEN TotalsFit(B)
          ELSE IF UserSystemSplit THEN SplitsFit(B) ELSE CombinedFits(B)

\* Every fold order of compute_branch_derived (user parts, system parts,
\* their two totals) and of the availability walk (combined parts) stays in
\* range exactly when these sign splits fit.
FoldsFit(B) ==
    /\ UserFits(B) /\ SystemFits(B) /\ CombinedFits(B)
    /\ MIN <= Sum(AddChains(B), "u") + Sum(AddChains(B), "y")
    /\ Sum(AddChains(B), "u") + Sum(AddChains(B), "y") <= MAX
FoldsAbort(B) == ~TypesAgree(B) \/ ~FoldsFit(B)

\* S5: PurseLedger::try_add on the kept chains and a candidate.
LedgerOK(S) ==
    /\ Fits(Sum(AddChains(S), "c+"), Sum(AddChains(S), "c-"))
    /\ MergeTypeCheck => TypesAgree(S)

\* HIGH-1: the final balance of L over its contributors.
Failure(S) ==
    LET A == AddChains(S)
        t == s.baseL + Sum(A, "c")
    IN IF A = {} THEN "none" ELSE IF t < 0 THEN "neg" ELSE IF t > MAX THEN "over" ELSE "none"

PurseOK(S) ==
    LET A == AddChains(S) IN
    A # {} => (0 <= s.baseL + Sum(A, "c") /\ s.baseL + Sum(A, "c") <= MAX)

(* ----- the single-value cell V ----- *)

BaseCell == IF s.baseCell THEN {"b"} ELSE {}

Prio(c, stamped) == IF stamped THEN c.loss ELSE 0

\* dependency_ordered_branch_items (dag_merger.rs:53-91) for chains with no
\* dependency between them: more prior losses first, then the chain order.
RECURSIVE WalkOrder(_, _)
WalkOrder(S, stamped) ==
    IF S = {} THEN << >>
    ELSE LET m == CHOOSE m \in S : \A x \in S \ {m} :
                     \/ Prio(m, stamped) > Prio(x, stamped)
                     \/ (Prio(m, stamped) = Prio(x, stamped) /\ m.id < x.id)
         IN <<m>> \o WalkOrder(S \ {m}, stamped)

\* SUPERSEDED (DR-138, OVERFILL): dev deleted the datum-shape guard (1edec8759).
\* The operator runs only when ShapeGuard holds, in historical controls.
\* numeric_cell_would_overfill (dag_merger.rs:62-80 at d94cec67f); every datum is a number.
WouldOverfill(cur, added) ==
    /\ added # {}
    /\ IF s.baseCell THEN Cardinality(cur) + Cardinality(added) > 1
       ELSE cur # {} /\ Cardinality(cur) + Cardinality(added) > 1

\* dev's availability walk on V (dag_merger.rs:136-301): the rejected chains.
\* Changed by DR-138 (OVERFILL): the shape check runs only under ShapeGuard.
RECURSIVE CellWalk(_, _)
CellWalk(seq, cur) ==
    IF seq = << >> THEN {}
    ELSE LET c == Head(seq) IN
         IF c.vrm \subseteq cur /\ ~(ShapeGuard /\ WouldOverfill(cur \ c.vrm, c.vadd))
         THEN CellWalk(Tail(seq), (cur \ c.vrm) \cup c.vadd)
         ELSE {c} \cup CellWalk(Tail(seq), cur)

\* SUPERSEDED (DR-138, OVERFILL): NoChange, CellFold, Multi and GuardFails model
\* the retired guard and its dry run. They run only when ShapeGuard holds.
NoChange == [has |-> FALSE, add |-> {}, rm |-> {}]

\* StateChange::combine on V (state_change.rs:455-500, channel_change.rs:17-71):
\* the first change is kept as it is; later changes join and, when [norm],
\* cancel the datums that one adds and another removes.
RECURSIVE CellFold(_, _, _)
CellFold(seq, acc, norm) ==
    IF seq = << >> THEN acc
    ELSE LET c == Head(seq)
             a == acc.add \cup c.vadd
             r == acc.rm \cup c.vrm
             nxt == IF c.vadd = {} /\ c.vrm = {} THEN acc
                    ELSE IF ~acc.has THEN [has |-> TRUE, add |-> c.vadd, rm |-> c.vrm]
                    ELSE IF norm THEN [has |-> TRUE, add |-> a \ r, rm |-> r \ a]
                    ELSE [has |-> TRUE, add |-> a, rm |-> r]
         IN CellFold(Tail(seq), nxt, norm)

\* More than one kept chain adds on V (dag_merger.rs:2028-2047 at d94cec67f; dev
\* removed it with the datum-shape guard in 1edec8759).
Multi(K) == Cardinality({c \in UNION K : c.vadd # {}}) > 1

\* check_single_value_cell_not_overfilled behind guarded_channel_action.
GuardFails(chg, multi) ==
    /\ chg.has /\ chg.add # {}
    /\ s.baseCell \/ multi
    /\ Cardinality(BaseCell \ chg.rm) + Cardinality(chg.add) > 1

\* Compose's canonical order: branches by compare_branches, then chains.
\* Sorts the candidates of a set of <<candidate, key>> pairs by key.
RECURSIVE SortKeyed(_)
SortKeyed(P) ==
    IF P = {} THEN << >>
    ELSE LET m == CHOOSE m \in P : \A x \in P \ {m} : LexLess(m[2], x[2])
         IN <<m[1]>> \o SortKeyed(P \ {m})

SortCB(K) == SortKeyed({<<A, <<Cardinality(A)>> \o SortedIds(A)>> : A \in K})
ChainSeq(A) == LET ids == SortedIds(A) IN [i \in 1..Len(ids) |-> CHOOSE c \in A : c.id = ids[i]]
RECURSIVE Flatten(_)
Flatten(seq) == IF seq = << >> THEN << >> ELSE ChainSeq(Head(seq)) \o Flatten(Tail(seq))
Canon(K) == Flatten(SortCB(K))

\* SUPERSEDED (DR-138, OVERFILL): the dry run and the guard of compose are gone.
\* LOW-3: the dry run (compose.rs first_overfill) and compose's guard.
DryRunOverfill(K) == GuardFails(CellFold(Canon(K), NoChange, NormalizedOverfill), Multi(K))
ComposeOverfill(K) == GuardFails(CellFold(Canon(K), NoChange, TRUE), Multi(K))

(* ----- compose ----- *)

\* compute_merged_state folds L with checked addition in canonical order
\* (conflict_set_merger.rs:547-579); NONE is an overflow.
RECURSIVE CheckedFold(_, _)
CheckedFold(seq, acc) ==
    IF seq = << >> \/ acc = NONE THEN acc
    ELSE LET c == Head(seq) IN
         IF ~HasL(c) THEN CheckedFold(Tail(seq), acc)
         ELSE IF acc + CVal(c) > MAX \/ acc + CVal(c) < MIN THEN NONE
         ELSE CheckedFold(Tail(seq), acc + CVal(c))

\* compose aborts on a merge-type mismatch, an overflowing fold, or a balance
\* outside [0, MAX] (rholang_merging_logic.rs:116-136). Changed by DR-138
\* (OVERFILL): an overfill aborts compose only under ShapeGuard.
ComposeAborts(K) ==
    LET ch == UNION K
        total == CheckedFold(Canon(K), 0)
    IN \/ ~TypesAgree(ch)
       \/ (AddChains(ch) # {} /\ (total = NONE \/ s.baseL + total < 0 \/ s.baseL + total > MAX))
       \/ (ShapeGuard /\ ComposeOverfill(K))

(* ----- the order K ----- *)

Pinned(A) == \E c \in A : c.pinned
LossMax(A) == Max({c.loss : c \in A})
MinHeight(A) == Min({c.height : c \in A})

KKey(A) ==
    << IF PinnedFirst THEN (IF Pinned(A) THEN 0 ELSE 1) ELSE 0,
       IF LossesFirst THEN -LossMax(A) ELSE 0,
       IF LossesFirst THEN -Sum(A, "loss") ELSE 0,
       MinHeight(A), Cardinality(A) >> \o SortedIds(A)
KLess(A, B) == LexLess(KKey(A), KKey(B))

\* sort_by_k; the keys are computed once per sort.
SortK(K) == SortKeyed({<<A, KKey(A)>> : A \in K})

\* last_by_k: the last index whose candidate is in [P], unpinned first.
LastByK(seq, P) ==
    LET un == {i \in 1..Len(seq) : seq[i] \in P /\ ~Pinned(seq[i])}
        pn == {i \in 1..Len(seq) : seq[i] \in P /\ Pinned(seq[i])}
    IN IF un # {} THEN Max(un) ELSE IF pn # {} THEN Max(pn) ELSE 0

(* ----- the slow path ----- *)

\* A HashSet of chains keeps one chain of each (deploy, cost) class.
Collapse(S) == {c \in S : ~\E d \in S : d.id < c.id /\ d.deploy = c.deploy /\ d.cost = c.cost}

Branches(S) == {{c \in S : c.cand = k} : k \in {c.cand : c \in S}}
\* Changed by DR-138 item 19 (ruling of 2026-11-23): dev's walk also rejects
\* a chain with a plain change on a channel that another chain of its branch
\* folds (dag_merger.rs:183-193; branch_mergeable_channels, :93-133). The
\* rule runs under WalkBranchFold. A rejected chain's changes are not
\* applied, so the cell walk runs over the other chains in the same order.
\* WalkRejected(B, stamped) == CellWalk(WalkOrder(B, stamped), BaseCell)
WalkRejected(B, stamped) ==
    LET unfit == IF WalkBranchFold /\ \E d \in B : d.claim = "folded"
                 THEN {c \in B : c.claim = "plain"} ELSE {}
    IN unfit \cup CellWalk(SelectSeq(WalkOrder(B, stamped), LAMBDA c : c \notin unfit),
                           BaseCell)

\* The part of the slow path that no arrival order changes, computed once
\* per scenario into [derived]: dev's settled partition (dag_merger.rs:1355-1376),
\* the base partition, and S3 (the pre-check, then the availability walk;
\* the survivors of each branch form one candidate). [pre] holds the ids of
\* the base- and settled-conflicting chains.
\* Added by DR-138 (M-SIB): S2 and S3 on the chains [actual] of one round:
\* the branches, the pre-check, then the availability walk. The survivors of
\* each branch form one candidate.
\* Changed by DR-138 item 19 (ruling of 2026-11-23): the walk runs only under
\* RoundWalk. Without it, each valid branch is one whole candidate, as in dev's
\* resolution (conflict_set_merger.rs:302-314), and dev's split walks the kept
\* candidates after the round.
\* S3(actual) ==
\*     LET brs == Branches(actual)
\*         walked == {<<B, WalkRejected(B, TRUE)>> : B \in {X \in brs : Precheck(X)}}
\*     IN [cands |-> {w[1] \ w[2] : w \in walked} \ {{}},
\*         s3rej |-> UNION {B \in brs : ~Precheck(B)} \cup UNION {w[2] : w \in walked}]
S3(actual) ==
    LET brs == Branches(actual)
        walked == {<<B, IF RoundWalk THEN WalkRejected(B, TRUE) ELSE {}>>
                   : B \in {X \in brs : Precheck(X)}}
    IN [cands |-> {w[1] \ w[2] : w \in walked} \ {{}},
        s3rej |-> UNION {B \in brs : ~Precheck(B)} \cup UNION {w[2] : w \in walked}]

\* Changed by DR-138 (M-SIB): dev's scope filter drops chains before it
\* resolves anything (dag_merger.rs:1096-1269), for both rules. [cands] and
\* [s3rej] are the first round's. [actual] holds the chains that dev's retry
\* starts from, [removed] the base- and settled-conflicting chains, [dropped]
\* the chains that the scope filter dropped, and [seedDropped] those that it
\* dropped for their name seed (dag_merger.rs:1880-1890).
\* Derive ==
\*     LET all == Collapse(s.chains)
\*         settled == {c \in all : c.pinned}
\*         sconf == {c \in all \ settled : \E q \in settled : ChainConflict(c, q)}
\*         bconf == IF UseBasePartition THEN {c \in all \ (settled \cup sconf) : c.baseConf} ELSE {}
\*         actual == all \ (sconf \cup bconf)
\*         brs == Branches(actual)
\*         walked == {<<B, WalkRejected(B, TRUE)>> : B \in {X \in brs : Precheck(X)}}
\*     IN [cands |-> {w[1] \ w[2] : w \in walked} \ {{}},
\*         s3rej |-> UNION {B \in brs : ~Precheck(B)} \cup UNION {w[2] : w \in walked},
\*         pre |-> {c.id : c \in sconf \cup bconf}]
Derive ==
    LET all == Collapse({c \in s.chains : c.drop = "none"})
        settled == {c \in all : c.pinned}
        sconf == {c \in all \ settled : \E q \in settled : ChainConflict(c, q)}
        bconf == IF UseBasePartition THEN {c \in all \ (settled \cup sconf) : c.baseConf} ELSE {}
        actual == all \ (sconf \cup bconf)
        first == S3(actual)
    IN [cands |-> first.cands,
        s3rej |-> first.s3rej,
        pre |-> {c.id : c \in sconf \cup bconf},
        actual |-> actual,
        removed |-> sconf \cup bconf,
        dropped |-> {c \in s.chains : c.drop # "none"},
        seedDropped |-> {c \in s.chains : c.drop = "seed"}]

\* The candidates in one arrival order.
RECURSIVE Arrive(_, _)
Arrive(p, K) ==
    IF p = << >> THEN << >>
    ELSE LET here == {x \in K : \E c \in x : c.cand = Head(p)}
         IN (IF here = {} THEN << >> ELSE <<CHOOSE x \in here : TRUE>>) \o Arrive(Tail(p), K)

\* S5: one walk with the three monotone checks. Changed by DR-138 (M-SIB):
\* it also returns the losing candidates, which ConflictLossesJustified
\* checks against the kept set.
\* RECURSIVE S5(_, _, _)
\* S5(order, kept, rej) ==
\*     IF order = << >> THEN [kept |-> kept, rej |-> rej]
\*     ELSE LET c == Head(order)
\*              keptChains == UNION {kept[i] : i \in 1..Len(kept)}
\*              bad == \/ (UseClaims /\ \E i \in 1..Len(kept) : CandConflict(c, kept[i]))
\*                     \/ (UseMixingCheck /\ \E i \in 1..Len(kept) : CrossMix(c, kept[i]))
\*                     \/ ~LedgerOK(keptChains \cup c)
\*          IN IF bad THEN S5(Tail(order), kept, rej \cup c)
\*             ELSE S5(Tail(order), Append(kept, c), rej)
RECURSIVE S5(_, _, _, _)
S5(order, kept, rej, losers) ==
    IF order = << >> THEN [kept |-> kept, rej |-> rej, losers |-> losers]
    ELSE LET c == Head(order)
             keptChains == UNION {kept[i] : i \in 1..Len(kept)}
             bad == \/ (UseClaims /\ \E i \in 1..Len(kept) : CandConflict(c, kept[i]))
                    \/ (UseMixingCheck /\ \E i \in 1..Len(kept) : CrossMix(c, kept[i]))
                    \/ ~LedgerOK(keptChains \cup c)
         IN IF bad THEN S5(Tail(order), kept, rej \cup c, losers \cup {c})
            ELSE S5(Tail(order), Append(kept, c), rej, losers)

\* Added by DR-138 (M-SIB): the losing candidate [L] of the last S5 walk lost
\* to the kept candidates [K]. It conflicts or mixes with one of them, or it
\* does not fit the ledger beside them.
LossJustified(L, K) ==
    \/ (UseClaims /\ \E A \in K : CandConflict(L, A))
    \/ (UseMixingCheck /\ \E A \in K : CrossMix(L, A))
    \/ ~LedgerOK(UNION K \cup L)

\* Added by DR-138 (M-SIB): every loser of the last walk over [order] lost to
\* the chains that the merge keeps from the candidates before it. The walk
\* checks a candidate only against the candidates kept before it, so a loss
\* to a later candidate does not justify it.
Justified(order, losers, keptChains) ==
    \A i \in 1..Len(order) :
        order[i] \in losers =>
            LossJustified(order[i], {order[j] \cap keptChains : j \in 1..(i - 1)} \ {{}})

(* ----- dev's retry around the ordered pass (DR-138, M-SIB, B3-J) ----- *)

\* Chain [c] depends on chain [d] of its candidate when it consumes on P what
\* [d] produces, or removes a datum on V that [d] adds.
DependsOn(c, d) ==
    /\ c.cand = d.cand /\ c.id # d.id
    /\ \/ (c.cons /\ d.prod)
       \/ c.vrm \cap d.vadd # {}

\* The candidates of [order] that the joint loop has not excluded.
Skip(order, excl) == SelectSeq(order, LAMBDA A : A \notin excl)

\* The S6.4 victim of the kept candidates [K] (ordered.rs:446-461): the last
\* by K among the candidates that drive the failing balance, or {} when no
\* candidate qualifies.
BalanceVictim(K) ==
    LET seq == SortK(K)
        f == Failure(UNION K)
        negs == {k \in K : \E c \in AddChains(k) : CVal(c) < 0}
        anys == {k \in K : AddChains(k) # {}}
        poss == {k \in K : \E c \in AddChains(k) : CVal(c) > 0}
        bv == IF f = "neg"
              THEN IF LastByK(seq, negs) # 0 THEN LastByK(seq, negs)
                   ELSE IF AnyContributorFallback THEN LastByK(seq, anys) ELSE 0
              ELSE LastByK(seq, poss)
    IN IF bv = 0 THEN {} ELSE {seq[bv]}

\* The final balances as removals only, after one walk: the NoJointBalance
\* control.
RECURSIVE PostBalance(_, _)
PostBalance(fuel, kept) ==
    IF fuel = 0 THEN [abort |-> TRUE, exhausted |-> TRUE, kept |-> {}, rej |-> {}]
    ELSE IF Failure(UNION kept) = "none"
    THEN [abort |-> FALSE, exhausted |-> FALSE, kept |-> kept, rej |-> {}]
    ELSE LET v == BalanceVictim(kept)
         IN IF v = {} THEN [abort |-> TRUE, exhausted |-> FALSE, kept |-> {}, rej |-> {}]
            ELSE LET r == PostBalance(fuel - 1, kept \ v)
                 IN [r EXCEPT !.rej = @ \cup UNION v]

\* S5 and S6.4 as one joint loop. A candidate that fails the final balances
\* is excluded for this round, and the S5 walk runs again without it, as
\* dev's fold_rejection decides balance victims inside each round
\* (conflict_set_merger.rs:1232-1340). [losers] are the losers of the last
\* walk. Without JointBalance the balances only remove candidates after one
\* walk; without UseRepair nothing checks them.
RECURSIVE JointS5(_, _, _)
JointS5(fuel, order, excl) ==
    IF fuel = 0
    THEN [abort |-> TRUE, exhausted |-> TRUE, kept |-> {}, rej |-> {}, losers |-> {}]
    ELSE LET w == S5(Skip(order, excl), << >>, {}, {})
             kept == {w.kept[i] : i \in 1..Len(w.kept)}
             v == BalanceVictim(kept)
         IN IF ~UseRepair \/ Failure(UNION kept) = "none"
            THEN [abort |-> FALSE, exhausted |-> FALSE, kept |-> kept,
                  rej |-> w.rej \cup UNION excl, losers |-> w.losers]
            ELSE IF v = {}
            THEN [abort |-> TRUE, exhausted |-> FALSE, kept |-> {}, rej |-> {}, losers |-> {}]
            ELSE IF JointBalance
            THEN JointS5(fuel - 1, order, excl \cup v)
            ELSE LET r == PostBalance(fuel - 1, kept \ v)
                 IN [abort |-> r.abort, exhausted |-> r.exhausted, kept |-> r.kept,
                     rej |-> r.rej \cup w.rej \cup UNION excl \cup UNION v,
                     losers |-> w.losers]

\* One round of the ordered pass (resolve_once) given the chains that dev's
\* retry forced out. A forced chain re-enters as late, and S1 rejects it with
\* the chains that depend on it. S2 to S4 run again on the rest, then the
\* joint loop. A fold that leaves the IntegerAdd range in a candidate aborts
\* the merge (compute_branch_derived).
Round(forced, p) ==
    LET late == {c \in derived.actual : c \in forced \/ \E d \in forced : DependsOn(c, d)}
        s3 == S3(derived.actual \ late)
        order == IF UseKOrder THEN SortK(s3.cands) ELSE Arrive(p, s3.cands)
        j == JointS5(Len(order) + 1, order, {})
    IN [order |-> order, losers |-> j.losers, kept |-> j.kept,
        rej |-> late \cup s3.s3rej \cup j.rej,
        abort |-> (\E B \in s3.cands : FoldsAbort(B)) \/ j.abort,
        exhausted |-> j.exhausted]

\* dev's sibling rule from [seeds] over the chains [cands]: a chain that is not
\* settled, and shares a channel with a removed chain of its own block, is
\* removed and seeds the rule in turn (dag_merger.rs:353-412).
RECURSIVE SibClose(_, _)
SibClose(cands, seeds) ==
    LET v == {c \in cands : ~c.pinned /\ \E r \in seeds : r.blk = c.blk /\ r.sh \cap c.sh # {}}
    IN IF v = {} THEN {} ELSE v \cup SibClose(cands \ v, seeds \cup v)

\* dev's split closure (dag_merger.rs:1892-1918) on a round's kept candidates
\* [kept] and rejected chains [rej], in dev's order: the availability walk
\* again (:303-337), the untagged writes to folded channels (:489-549), the
\* sibling rule seeded by the rejected, base- and settled-conflicting and
\* dropped chains (:1886-1890, :1911), and the lineage rule seeded by the
\* rejected, base- and settled-conflicting and seed-dropped chains
\* (:1880-1885, :1912-1913, :414-478). Each step also seeds from the chains
\* that the steps before it removed.
Split(kept, rej) ==
    LET k0 == UNION kept
        walk == UNION {WalkRejected(A, TRUE) : A \in kept}
        k1 == k0 \ walk
        \* Changed by DR-138 item 19 (ruling of 2026-11-23): the untagged step
        \* runs only under UntaggedSplit.
        \* useeds == IF \E c \in k1 : c.claim = "folded"
        \*           THEN {c \in k1 : c.claim = "plain"} ELSE {}
        useeds == IF UntaggedSplit /\ \E c \in k1 : c.claim = "folded"
                  THEN {c \in k1 : c.claim = "plain"} ELSE {}
        untagged == {c \in k1 : c \in useeds \/ \E r \in useeds : DependsOn(c, r)}
        k2 == k1 \ untagged
        sibSeeds == rej \cup walk \cup untagged \cup derived.removed
                    \cup (IF SiblingDropSeeds THEN derived.dropped ELSE {})
        siblings == IF UseSiblingClosure THEN SibClose(k2, sibSeeds) ELSE {}
        k3 == k2 \ siblings
        linSeeds == {c.id : c \in rej \cup walk \cup untagged \cup siblings
                                  \cup derived.removed \cup derived.seedDropped}
        lineage == {c \in k3 : ~c.pinned /\ c.ancs \cap linSeeds # {}}
    IN [walk |-> walk, untagged |-> untagged, siblings |-> siblings,
        lineage |-> lineage, all |-> walk \cup untagged \cup siblings \cup lineage]

\* dev's retry (dag_merger.rs:706-747): each round forces out what the split
\* removes, and the merge takes the first round whose split removes nothing.
\* [idle] records that the split's walk and untagged steps removed nothing in
\* any round.
RECURSIVE Retry(_, _, _, _)
Retry(fuel, forced, p, idle) ==
    IF fuel = 0
    THEN [abort |-> TRUE, exhausted |-> TRUE, kept |-> {}, rej |-> {},
          order |-> << >>, losers |-> {}, idle |-> idle]
    ELSE LET r == Round(forced, p)
             sp == Split(r.kept, r.rej)
             idle1 == idle /\ sp.walk = {} /\ sp.untagged = {}
         IN IF r.abort \/ sp.all = {}
            THEN [abort |-> r.abort, exhausted |-> r.exhausted, kept |-> r.kept,
                  rej |-> r.rej, order |-> r.order, losers |-> r.losers, idle |-> idle1]
            ELSE Retry(fuel - 1, forced \cup sp.all, p, idle1)

\* Without the retry (the NoRetry control): the split's removals, the conflict
\* re-check (S6.2) and the final balances only remove candidates from the
\* first round, until none of them changes the kept set.
RECURSIVE Closure(_, _, _, _, _)
Closure(fuel, recheck, kept, rej, idle) ==
    IF fuel = 0 THEN [abort |-> TRUE, exhausted |-> TRUE, kept |-> {}, rej |-> rej, idle |-> idle]
    ELSE LET sp == Split(kept, rej)
             kept1 == {k \ sp.all : k \in kept} \ {{}}
             rej1 == rej \cup sp.all
             idle1 == idle /\ sp.walk = {} /\ sp.untagged = {}
             seq == SortK(kept1)
             pairs == {pr \in (1..Len(seq)) \X (1..Len(seq)) :
                         pr[1] < pr[2] /\ CandConflict(seq[pr[1]], seq[pr[2]])}
             first == CHOOSE pr \in pairs : \A q \in pairs :
                         pr[1] < q[1] \/ (pr[1] = q[1] /\ pr[2] <= q[2])
             v == BalanceVictim(kept1)
         IN IF UseRecheck /\ (recheck \/ sp.all # {}) /\ pairs # {}
            THEN Closure(fuel - 1, TRUE, kept1 \ {seq[first[2]]}, rej1 \cup seq[first[2]], idle1)
            ELSE IF UseRepair /\ Failure(UNION kept1) # "none"
            THEN IF v = {} THEN [abort |-> TRUE, exhausted |-> FALSE, kept |-> {}, rej |-> rej1, idle |-> idle1]
                 ELSE Closure(fuel - 1, FALSE, kept1 \ v, rej1 \cup UNION v, idle1)
            ELSE [abort |-> FALSE, exhausted |-> FALSE, kept |-> kept1, rej |-> rej1, idle |-> idle1]

(* ----- dev's result on scopes that decide nothing (DR-138 item 19) ----- *)

\* Added by DR-138 item 19 (ruling of 2026-11-23): the candidates [K] of one
\* round of dev's resolution decide nothing. Every branch fits the strictest
\* pre-check (the sign splits of its user and system parts), no two
\* candidates conflict, the merge types agree, the sign splits of all the
\* chains fit, and every fold order of the final balance of L stays in
\* [0, MAX]. The differences of DR-138 item 19 that the ruling keeps then decide
\* nothing either: 1 (the ordered walk in K), 3 (the balance victim), 5 (the
\* InvalidBranch pre-check) and 6 (the ledger sign splits). Dev keeps every
\* candidate of such a round. The operator reads no flag, so a control does
\* not change its meaning.
DevQuiet(K) ==
    LET ch == UNION K
        A == AddChains(ch)
    IN /\ \A B \in K : SplitsFit(B)
       /\ \A X, Y \in K : X # Y => ~CandConflict(X, Y)
       /\ TypesAgree(ch)
       /\ Fits(Sum(A, "c+"), Sum(A, "c-"))
       /\ A # {} => (0 <= s.baseL + Sum(A, "c-") /\ s.baseL + Sum(A, "c+") <= MAX)

\* Added by DR-138 item 19 (ruling of 2026-11-23): dev's retry
\* (dag_merger.rs:706-747) on a scope whose rounds decide nothing. Each round
\* rejects the forced chains as late, with the chains that depend on them
\* (as Round does), and keeps every other chain. Dev's split closure (Split)
\* then removes chains, and the retry forces them out, until the split
\* removes nothing. [quiet] is FALSE when the candidates of some round are not
\* DevQuiet: dev's resolution then decides losers, and the kept differences
\* may decide them otherwise, so DevParity claims nothing for the scope.
RECURSIVE DevRetry(_, _)
DevRetry(fuel, forced) ==
    IF fuel = 0 THEN [quiet |-> FALSE, kept |-> {}]
    ELSE LET late == {c \in derived.actual : c \in forced \/ \E d \in forced : DependsOn(c, d)}
             K == Branches(derived.actual \ late)
             sp == Split(K, late)
         IN IF ~DevQuiet(K) THEN [quiet |-> FALSE, kept |-> {}]
            ELSE IF sp.all = {} THEN [quiet |-> TRUE, kept |-> {c.id : c \in UNION K}]
            ELSE DevRetry(fuel - 1, forced \cup sp.all)

\* SUPERSEDED (DR-138, M-SIB): the old S6 repair loop and the old slow result.
\* Dev's retry and split closure replace them (B3-J): the lineage rule runs in
\* the split, the conflict re-check is the next round's S4 and S5, the overfill
\* dry run left with the shape guard (OVERFILL), and the final balances run
\* jointly with S5 (JointS5). Closure keeps the removal-only form for the
\* NoRetry and NoRecheck controls.
\* \* S6: lineage closure, the conflict re-check, the overfill dry run and the
\* \* final balances, until none of them changes the kept set. [pre] holds the
\* \* ids of the base- and settled-conflicting chains.
\* RECURSIVE S6(_, _, _, _, _)
\* S6(fuel, recheck, kept, rej, pre) ==
\*     IF fuel = 0 THEN [abort |-> TRUE, kept |-> {}, rej |-> rej]
\*     ELSE LET R == {c.id : c \in rej} \cup pre
\*              staleCh == {c \in UNION kept : ~c.pinned /\ c.ancs \cap R # {}}
\*              kept1 == {k \ staleCh : k \in kept} \ {{}}
\*              rej1 == rej \cup staleCh
\*              seq == SortK(kept1)
\*              pairs == {pr \in (1..Len(seq)) \X (1..Len(seq)) :
\*                          pr[1] < pr[2] /\ CandConflict(seq[pr[1]], seq[pr[2]])}
\*              first == CHOOSE pr \in pairs : \A q \in pairs :
\*                          pr[1] < q[1] \/ (pr[1] = q[1] /\ pr[2] <= q[2])
\*              adders == {k \in kept1 : \E c \in k : c.vadd # {}}
\*              f == Failure(UNION kept1)
\*              negs == {k \in kept1 : \E c \in AddChains(k) : CVal(c) < 0}
\*              anys == {k \in kept1 : AddChains(k) # {}}
\*              poss == {k \in kept1 : \E c \in AddChains(k) : CVal(c) > 0}
\*              bv == IF f = "neg"
\*                    THEN IF LastByK(seq, negs) # 0 THEN LastByK(seq, negs)
\*                         ELSE IF AnyContributorFallback THEN LastByK(seq, anys) ELSE 0
\*                    ELSE LastByK(seq, poss)
\*          IN IF UseRecheck /\ (recheck \/ staleCh # {}) /\ pairs # {}
\*             THEN S6(fuel - 1, TRUE, kept1 \ {seq[first[2]]}, rej1 \cup seq[first[2]], pre)
\*             ELSE IF ShapeGuard /\ DryRunOverfill(kept1)
\*             THEN IF LastByK(seq, adders) = 0 THEN [abort |-> TRUE, kept |-> {}, rej |-> rej1]
\*                  ELSE S6(fuel - 1, FALSE, kept1 \ {seq[LastByK(seq, adders)]},
\*                          rej1 \cup seq[LastByK(seq, adders)], pre)
\*             ELSE IF UseRepair /\ f # "none"
\*             THEN IF bv = 0 THEN [abort |-> TRUE, kept |-> {}, rej |-> rej1]
\*                  ELSE S6(fuel - 1, FALSE, kept1 \ {seq[bv]}, rej1 \cup seq[bv], pre)
\*             ELSE [abort |-> FALSE, kept |-> kept1, rej |-> rej1]
\*
\* \* The slow result in one arrival order. It stores the chain ids that the
\* \* merge composes (none when it aborts) and the properties of the set that
\* \* the repair loop returns, before compose: an invalid set there is also an
\* \* abort in compose, and the invariants must see the set itself.
\* SlowResult(p) ==
\*     LET order == IF UseKOrder THEN SortK(derived.cands) ELSE Arrive(p, derived.cands)
\*         \* Changed by DR-138 (M-SIB): S5 also returns its losers.
\*         \* r5 == S5(order, << >>, {})
\*         r5 == S5(order, << >>, {}, {})
\*         kept5 == {r5.kept[i] : i \in 1..Len(r5.kept)}
\*         r6 == S6(Cardinality(s.chains) + 1, FALSE, kept5, derived.s3rej \cup r5.rej, derived.pre)
\*         abort == (\E B \in derived.cands : FoldsAbort(B)) \/ r6.abort \/ ComposeAborts(r6.kept)
\*         live == IF abort THEN {} ELSE r6.kept
\*     IN [abort |-> abort,
\*         kept |-> {c.id : c \in UNION live},
\*         conflictFree |-> \A A, B \in r6.kept : A # B => ~CandConflict(A, B),
\*         mixFree |-> \A A, B \in r6.kept : A # B => ~CrossMix(A, B),
\*         \* Changed by DR-138 (OVERFILL): a property of the retired guard.
\*         overfillFree |-> ~(ShapeGuard /\ ComposeOverfill(r6.kept)),
\*         purseOK |-> PurseOK(UNION r6.kept),
\*         \* Added by DR-138 (M-SIB).
\*         lossesJustified |-> abort \/ Justified(order, r5.losers, UNION r6.kept)]

\* Changed by DR-138 (M-SIB): the slow result runs dev's retry around the round
\* (B3-J) or, without UseRetry, the removal-only closure on the first round.
\* It stores the chain ids that the merge composes (none when it aborts) and
\* the properties of the set that the last round returns, before compose: an
\* invalid set there is also an abort in compose, and the invariants must see
\* the set itself.
SlowResult(p) ==
    LET fuel == Cardinality(s.chains) + 1
        first == Round({}, p)
        closed == IF first.abort
                  THEN [abort |-> TRUE, exhausted |-> first.exhausted, kept |-> first.kept,
                        rej |-> first.rej, idle |-> TRUE]
                  ELSE Closure(fuel, FALSE, first.kept, first.rej, TRUE)
        res == IF UseRetry
               THEN Retry(fuel, {}, p, TRUE)
               ELSE [abort |-> closed.abort,
                     exhausted |-> first.exhausted \/ closed.exhausted,
                     kept |-> closed.kept, rej |-> closed.rej, order |-> first.order,
                     losers |-> first.losers, idle |-> closed.idle]
        abort == res.abort \/ ComposeAborts(res.kept)
        live == IF abort THEN {} ELSE res.kept
        \* Added by DR-138 item 19 (ruling of 2026-11-23): dev's result on
        \* the same scope.
        dv == DevRetry(fuel, {})
    IN [abort |-> abort,
        exhausted |-> res.exhausted,
        idle |-> res.idle,
        kept |-> {c.id : c \in UNION live},
        conflictFree |-> \A A, B \in res.kept : A # B => ~CandConflict(A, B),
        mixFree |-> \A A, B \in res.kept : A # B => ~CrossMix(A, B),
        overfillFree |-> ~(ShapeGuard /\ ComposeOverfill(res.kept)),
        purseOK |-> PurseOK(UNION res.kept),
        \* Changed by DR-138 item 19 (ruling of 2026-11-23): the result also
        \* holds dev's result on the scope.
        \* lossesJustified |-> abort \/ Justified(res.order, res.losers, UNION res.kept)]
        lossesJustified |-> abort \/ Justified(res.order, res.losers, UNION res.kept),
        devQuiet |-> dv.quiet,
        devKept |-> dv.kept]

(* ----- the fast path ----- *)


\* F13 with a prefix fold in arrival order (the FastPathPrefix control).
RECURSIVE Prefix(_, _)
Prefix(seq, bal) ==
    IF seq = << >> THEN TRUE
    ELSE LET c == Head(seq) IN
         IF ~HasL(c) THEN Prefix(Tail(seq), bal)
         ELSE IF bal + CVal(c) < 0 \/ bal + CVal(c) > MAX THEN FALSE
         ELSE Prefix(Tail(seq), bal + CVal(c))

FastResult(p) ==
    LET all == s.chains
        brs == Branches(all)
        dup == IF RawDuplicateCheck
               THEN \E a, b \in all : a.id # b.id /\ a.deploy = b.deploy
               ELSE \E a, b \in Collapse(all) : a.id # b.id /\ a.deploy = b.deploy
        p5 == IF ChainLevelP5
              THEN \E a, b \in all : a.id # b.id /\ ChainConflict(a, b)
              ELSE \E A, B \in brs : A # B /\ EventConflict(A, B)
        walk == \E B \in brs : WalkRejected(B, StampFastPath) # {}
        mixing == \E A, B \in brs : A # B /\ CrossMix(A, B)
        ledger == IF FullLedgerFastPath
                  THEN LedgerOK(all) /\ TypesAgree(all) /\ Failure(all) = "none"
                  ELSE TypesAgree(all) /\ Prefix(Flatten(Arrive(p, brs)), s.baseL)
        P == /\ ~dup
             \* Added by DR-138 (M-SIB): F5 refuses a duplicate, and no
             \* v6 scope holds a seed drop (P-SEED), so the fast path never
             \* meets a dropped chain.
             /\ \A c \in all : c.drop = "none"
             /\ ~\E c \in all : c.baseConf
             /\ \A B \in brs : Precheck(B)
             /\ ~p5 /\ ~walk /\ ~mixing
             /\ ~(ShapeGuard /\ DryRunOverfill(brs))
             /\ ledger
        composeAborts == ComposeAborts(brs)
    IN [fires |-> P,
        abort |-> P /\ composeAborts,
        kept |-> IF P /\ ~composeAborts THEN {c.id : c \in all} ELSE {}]

(* ----- the specification ----- *)

PermsOf(S) == {f \in [1..Cardinality(S) -> S] : \A i, j \in 1..Cardinality(S) : i # j => f[i] # f[j]}
Arrivals == PermsOf({c.cand : c \in s.chains})

\* Changed by DR-138 (M-SIB): while TLC computes initial states, it caches the
\* value of a LET definition or of an operator argument only when the value
\* reads no variable (TLC's fix for its issue 113). While it computes next
\* states, it also caches values that read variables. Each round of the retry
\* reads its LET values many times, so in Init each read evaluated the round
\* again, and one slow result took more than a minute. The step after Init
\* computes the slow and fast results instead. The computed states are the
\* old initial states. Every invariant over the results quantifies over their
\* domains, so it holds vacuously in the pending state, whose results are empty.
\* Init == /\ s \in Scenarios
\*         /\ derived = Derive
\*         /\ IF UseKOrder
\*            THEN \E r \in {SlowResult(<< >>)} : slow = [p \in Arrivals |-> r]
\*            ELSE slow = [p \in Arrivals |-> SlowResult(p)]
\*         /\ IF FullLedgerFastPath
\*            THEN \E r \in {FastResult(<< >>)} : fast = [p \in Arrivals |-> r]
\*            ELSE fast = [p \in Arrivals |-> FastResult(p)]
\*
\* Next == UNCHANGED vars

Init == /\ s \in Scenarios
        /\ derived = Derive
        /\ slow = << >>
        /\ fast = << >>

\* With K, the slow path does not read the arrival order, and with the
\* full-set ledger neither does the fast path, so each result is computed
\* once per scenario.
Compute == /\ slow = << >>
           /\ IF UseKOrder
              THEN \E r \in {SlowResult(<< >>)} : slow' = [p \in Arrivals |-> r]
              ELSE slow' = [p \in Arrivals |-> SlowResult(p)]
           /\ IF FullLedgerFastPath
              THEN \E r \in {FastResult(<< >>)} : fast' = [p \in Arrivals |-> r]
              ELSE fast' = [p \in Arrivals |-> FastResult(p)]
           /\ UNCHANGED <<s, derived>>

Next == Compute \/ UNCHANGED vars

Spec == Init /\ [][Next]_vars

(* ----- invariants ----- *)

\* Changed by DR-138 (M-SIB): the pending state after Init has no results yet.
\* TypeOK == /\ DOMAIN slow = Arrivals /\ DOMAIN fast = Arrivals
TypeOK == \/ slow = << >> /\ fast = << >>
          \/ DOMAIN slow = Arrivals /\ DOMAIN fast = Arrivals

\* Every arrival order gives one result.
Agreement == \A p, q \in DOMAIN slow : slow[p] = slow[q]

NoConflictingSurvivors == \A p \in DOMAIN slow : slow[p].conflictFree

NoFoldedMixing == \A p \in DOMAIN slow : slow[p].mixFree

\* SUPERSEDED (DR-138, OVERFILL): dev keeps several writers of one cell, so the
\* property holds only when ShapeGuard runs the retired guard.
NoOverfill == \A p \in DOMAIN slow : slow[p].overfillFree

\* SUPERSEDED (DR-138, OVERFILL): a property of the retired operators, which only
\* the historical UnnormalizedOverfill control checks.
\* The dry run flags exactly the sets on which compose's guard fails.
OverfillMatchesGuard == \A K \in SUBSET derived.cands : DryRunOverfill(K) = ComposeOverfill(K)

\* Added by DR-138 (OVERFILL): dev keeps produce-only writers of a cell
\* (dag_merger.rs:2483-2510). A scope whose chains only add datums, with
\* distinct deploys and no race, keeps every chain, and the fast path fires.
\* Changed by DR-138 (M-SIB): no chain carries a sibling's block diff, and dev's
\* scope filter drops none.
ProduceOnly ==
    \A c \in s.chains :
        /\ c.vrm = {} /\ ~HasL(c) /\ c.claim = "none"
        /\ c.ancs = {} /\ ~c.baseConf /\ ~c.prod /\ ~c.cons
        /\ c.sh = {} /\ c.drop = "none"

ProduceOnlyKept ==
    ( /\ ProduceOnly
      /\ s.races = {}
      /\ \A a, b \in s.chains : a.id # b.id => a.deploy # b.deploy )
    => \A p \in DOMAIN slow : slow[p].kept = {c.id : c \in s.chains} /\ fast[p].fires

\* No fold of a candidate's parts leaves the IntegerAdd range, in any order.
ChainFoldNoOverflow == \A B \in derived.cands : FoldsFit(B)

PurseValid == \A p \in DOMAIN slow : slow[p].purseOK

\* A scope with conflicts only: no number, claim, cell, lineage or base
\* content. Changed by DR-138 (M-SIB): also no shared block diff and no
\* dropped chain, because dev's sibling rule rejects a sibling of a loser.
PureConflict ==
    \A c \in s.chains :
        /\ ~HasL(c) /\ c.claim = "none" /\ c.vadd = {} /\ c.vrm = {}
        /\ c.ancs = {} /\ ~c.baseConf /\ ~c.prod /\ ~c.cons
        /\ c.sh = {} /\ c.drop = "none"

\* #341: a settled chain that conflicts with no other settled chain is kept.
SettledKept ==
    PureConflict =>
        \A p \in DOMAIN slow : \A c \in s.chains :
            (c.pinned /\ \A d \in s.chains : (d.pinned /\ d.id # c.id) => ~ChainConflict(c, d))
            => c.id \in slow[p].kept

\* The base wins: no kept chain conflicts with the base's own content.
BaseWins ==
    \A p \in DOMAIN slow : \A c \in s.chains : (c.id \in slow[p].kept /\ c.baseConf) => c.pinned

\* Every deploy id is composed at most once, by either path.
ExactlyOncePerDeployId ==
    \A p \in DOMAIN slow :
        /\ \A a, b \in s.chains :
              (a.id \in slow[p].kept /\ b.id \in slow[p].kept /\ a.id # b.id) => a.deploy # b.deploy
        /\ \A a, b \in s.chains :
              (a.id \in fast[p].kept /\ b.id \in fast[p].kept /\ a.id # b.id) => a.deploy # b.deploy

\* L5: when the fast path fires, it equals the slow path.
FastEqualsSlow ==
    \A p \in DOMAIN fast : fast[p].fires => (fast[p].abort = slow[p].abort /\ fast[p].kept = slow[p].kept)

\* #294: the unpinned chain with the strictly highest loss is kept when it
\* conflicts with no settled chain.
HighestLossKeptQualified ==
    PureConflict =>
        \A p \in DOMAIN slow : \A c \in s.chains :
            ( /\ ~c.pinned
              /\ \A d \in s.chains : (d.id # c.id /\ ~d.pinned) => d.loss < c.loss
              /\ \A d \in s.chains : d.pinned => ~ChainConflict(c, d) )
            => c.id \in slow[p].kept

NoMergeAbort == \A p \in DOMAIN slow : ~slow[p].abort

\* Added by DR-138 (M-SIB): dev's sibling rule (dag_merger.rs:353-412). A kept
\* chain that is not settled never shares a channel with a chain of its own
\* block that the merge removes, rejects or drops: its block diff on that
\* channel holds the removed chain's change.
NoPartialBlockEffect ==
    \A p \in DOMAIN slow : \A c, r \in s.chains :
        ~( /\ c.id \in slow[p].kept /\ ~c.pinned
           /\ r.id \notin slow[p].kept
           /\ r.blk = c.blk /\ r.sh \cap c.sh # {} )

\* Added by DR-138 (M-SIB): dev re-admits a chain that lost only to a chain
\* that a later rule removed (rejected_sibling_chain_spec.rs:696-702). Every
\* loser of the last walk lost to a candidate that the merge keeps.
ConflictLossesJustified == \A p \in DOMAIN slow : slow[p].lossesJustified

\* Added by DR-138 (M-SIB): the retry, the joint loop and the closure end
\* within their fuel.
RetryBounded == \A p \in DOMAIN slow : ~slow[p].exhausted

\* Added by DR-138 (M-SIB): the split's walk and untagged steps remove nothing
\* in any round. S3 already walked every candidate, and S5's mixing check
\* already rejected every untagged writer, so the round decides these losers.
SplitWalkUntaggedIdle == \A p \in DOMAIN slow : slow[p].idle

\* Added by DR-138 item 19 (ruling of 2026-11-23: "align with `dev`
\* everywhere possible for consensus"): on a scope whose every round decides
\* nothing in dev's resolution, the slow path does not abort and keeps
\* exactly the chains that dev keeps.
DevParity ==
    \A p \in DOMAIN slow :
        slow[p].devQuiet => (~slow[p].abort /\ slow[p].kept = slow[p].devKept)
=============================================================================
