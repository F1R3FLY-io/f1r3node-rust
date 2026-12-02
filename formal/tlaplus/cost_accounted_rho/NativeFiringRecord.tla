-------------------------- MODULE NativeFiringRecord --------------------------
(***************************************************************************)
(* DR-140 step 6 and its record. The ca-canary merge of 2026-11-25 adds    *)
(* this module for section 6.3 of revision 2 of the recording-format       *)
(* design, with the changes R3-4 and R3-8 of its third review.             *)
(*                                                                         *)
(* The model is static. Init chooses a scenario, the order of play and the *)
(* order of replay. Play, the record, the fold and replay are functions of *)
(* the scenario, and the invariants hold in every initial state. An order  *)
(* is a permutation, so the enumeration covers each interleaving of the    *)
(* parallel tasks.                                                         *)
(*                                                                         *)
(* The constant Parts selects the parts:                                   *)
(*   "Ledger"   Point 5 and Point 4. Two COMMs with plans use the run      *)
(*              ledger of one purse. A COMM needs 1 plus its hold. A COMM  *)
(*              whose need does not fit is refused: it pushes no attempt,  *)
(*              and its refusal has the position |attempts|. A COMM that   *)
(*              fits pushes an attempt, which the bound can deny. A grant  *)
(*              reserves the hold until the run ends. The firing field of  *)
(*              each attempt records the hold. The fold rebuilds           *)
(*              remaining_at from the fields. Replay ties each field to    *)
(*              the live plan and checks each refusal with the hold of the *)
(*              refused tuple (check (b)).                                 *)
(*   "Close"    Point 6. The same COMMs in the close, which keeps no       *)
(*              journal. Replay grants the COMMs that play granted, in any *)
(*              order. A firing of the close has no recorded COMM attempt, *)
(*              so it has no scope id and records no flag (R3-8).          *)
(*   "Scope"    Point 1 and Point 3. One firing f with the holder P (hold  *)
(*              sHold) and the usage bound sBound. Three attempts run in   *)
(*              its scope: deferral precharges or inline stack payments.   *)
(*              Each has usage 1 and draws 1. P, the non-holder owner      *)
(*              purse Q or the client meter C pays it. The bound can deny  *)
(*              it. Each attempt records the scope flag f. firing_step     *)
(*              runs exactly for the flagged attempts that are granted and *)
(*              paid by owner purses (R3-4). Every other flagged attempt   *)
(*              folds as an attempt with no flag. The fold follows         *)
(*              firing_step in attempt order. Replay returns the fold's    *)
(*              verdicts, ties each flag to its live scope, and compares   *)
(*              the live verdict with the fold's at finish.                *)
(*   "Deferral" Point 2. Two deferral rows D1 and D2. A precharge is       *)
(*              granted, denied by the bound, or refused by S5a. With      *)
(*              dReuse, two firings defer one persistent identity: when    *)
(*              D1's precharge is granted and its scope accepts it, D2's   *)
(*              introduction is a Retry of it. After finish(Within) the    *)
(*              accepted operations run in parallel, and each run row has  *)
(*              the tag-3 introduction Precharged{d}. A run can fail, and  *)
(*              its error is drained.                                      *)
(*              The S5a limit refuses the event at the position dLimit of  *)
(*              play's events D1, D2, R(1), R(2), and every later event.   *)
(*                                                                         *)
(* Defect selects one negative control. Each control refutes one target:   *)
(*   HoldsNotRecorded        -> FoldRemainingIncludesHolds                 *)
(*   RefusalWithoutHolds     -> HoldRefusalCheckedFromRecord               *)
(*   LivePlanUnchecked       -> ForgedPlanRejected                         *)
(*   FinishOrderList         -> FiringsListOrderFree                       *)
(*   ReleasingHolds          -> HoldsFitOrderFree                          *)
(*   LiveScopeVerdict        -> ScopeVerdictsFollowed                      *)
(*   NonStickyExhaustion     -> FiringVerdictOrderFree                     *)
(*   ExhaustionFlagDropped   -> FiringExhaustedOutcome                     *)
(*   ScopeFlagMissing        -> InScopeChargesFoldToHolds (S2)             *)
(*   DeniedFlagCounted       -> InScopeChargesFoldToHolds (R3-4)           *)
(*   ScopeFlagUnchecked      -> ScopeTiedToLive                            *)
(*   RunAfterExhaustion      -> DeferredRunsMatchVerdict                   *)
(*   DoubleIntroduction      -> PrechargedOnce                             *)
(*   SequentialDeferredRuns  -> NoStallOnDeferredRuns                      *)
(*   NoneOtherwise           -> RunRowUnderLimitAccepted (S1)              *)
(*   Tag2WithCompletion4     -> DeferralPrechargeEncodable (S3)            *)
(*   DeniedPrechargeDeferred -> DeferralPrechargeEncodable (S3)            *)
(*   AcceptedAttemptTie      -> RunRowTiedToItsDeferral (S4)               *)
(*   CutAtFirstError         -> DeferredErrorsDrained (OQ16)               *)
(*   ScopeNeverCharged       -> FiringBoundsOwnerCharges                   *)
(*                              (ca-canary merge of 2026-11-28, R1D        *)
(*                              part 4, O-9 and R-14: no                   *)
(*                              charge reaches play's scope, the record    *)
(*                              has no flags, and the fold and replay's    *)
(*                              live scope get no charge: the code of the  *)
(*                              live tree of 2026-11-28 15:26 UTC; it also *)
(*                              refutes FiringVerdictOrderFree, whose left *)
(*                              side is the same firing_step)              *)
(*                                                                         *)
(* Outside the model:                                                      *)
(*   - more than one firing in the scope part, and nested scopes;          *)
(*   - more than one holder, and draws that differ from the usage;         *)
(*   - the bytes of the firing field (section 6.1 checks the limits);      *)
(*   - an adversary for the deferral rows;                                 *)
(*   - COMM retries. The model has introduction retries only, so the R3-8  *)
(*     invariant "a COMM recorded as a retry cannot open a scope" has no   *)
(*     state to check.                                                     *)
(***************************************************************************)
EXTENDS Integers, FiniteSets, Sequences

CONSTANTS Defect, Parts, Adversary

Defects == {
  "None",
  "HoldsNotRecorded",
  "RefusalWithoutHolds",
  "LivePlanUnchecked",
  "FinishOrderList",
  "ReleasingHolds",
  "LiveScopeVerdict",
  "NonStickyExhaustion",
  "ExhaustionFlagDropped",
  "ScopeFlagMissing",
  "DeniedFlagCounted",
  "ScopeFlagUnchecked",
  "RunAfterExhaustion",
  "DoubleIntroduction",
  "SequentialDeferredRuns",
  "NoneOtherwise",
  "Tag2WithCompletion4",
  "DeniedPrechargeDeferred",
  "AcceptedAttemptTie",
  "CutAtFirstError",
  \* Added by the ca-canary merge of 2026-11-28 (R1D part 4, O-9 and R-14).
  "ScopeNeverCharged"
}

ASSUME Defect \in Defects

ASSUME /\ Parts \subseteq {"Ledger", "Close", "Scope", "Deferral"}
       /\ Parts # {}
       /\ Adversary \in BOOLEAN

Perms2 == {<<1, 2>>, <<2, 1>>}

Perms3 == {<<1, 2, 3>>, <<1, 3, 2>>, <<2, 1, 3>>, <<2, 3, 1>>, <<3, 1, 2>>, <<3, 2, 1>>}

VARIABLES
  part,
  \* Ledger: the budget of the purse, the hold of each COMM (0: no plan), the
  \* bound's denial of each COMM, the attempt whose field the adversary flips
  \* (0: none), and the finish orders of the firings in play and in replay.
  lBudget, lHold, lDenied, lForge, lFinP, lFinR,
  \* Close: the budget, the holds, whether firing 1 finishes before COMM 2 in
  \* play, the order of the granted COMMs in replay, and whether the firing of
  \* replay's first COMM finishes before replay's second COMM.
  cBudget, cHold, cPlayFin, cRepOrd, cRepFin,
  \* Scope: P's hold, the usage bound, the payer, the denial and the kind of
  \* each attempt, the room of the run ledger for a charge that the fold
  \* routes there, the attempt order of play, the order in which replay's
  \* live scope gets the charges, and the attempt whose flag the adversary
  \* drops (0: none).
  sHold, sBound, sPurse, sDenied, sKind, sRunRem, sPlayOrd, sRepOrd, sForge,
  \* Deferral: identity reuse, the bound's denial of each precharge, the
  \* scope's verdict on each charged precharge, the exhaustion of each
  \* deferral's firing, the error of each run, the order of play's run rows,
  \* and the position of the S5a limit (0: none).
  dReuse, dDenied, dScopeOk, dExh, dErr, dRunOrd, dLimit

vars == <<part, lBudget, lHold, lDenied, lForge, lFinP, lFinR,
          cBudget, cHold, cPlayFin, cRepOrd, cRepFin,
          sHold, sBound, sPurse, sDenied, sKind, sRunRem, sPlayOrd, sRepOrd, sForge,
          dReuse, dDenied, dScopeOk, dExh, dErr, dRunOrd, dLimit>>

-----------------------------------------------------------------------------
(* Ledger: holds at candidacy (Point 5) and the firings list (Point 4).    *)

LNeed(c) == 1 + lHold[c]

LFits1 == LNeed(1) <= lBudget

LGranted1 == LFits1 /\ ~lDenied[1]

LRem1 == IF LGranted1 THEN lBudget - LNeed(1) ELSE lBudget

LFits2 == LNeed(2) <= LRem1

LFits(c) == IF c = 1 THEN LFits1 ELSE LFits2

LGranted(c) == LFits(c) /\ ~lDenied[c]

\* The attempts in attempt order: the COMMs whose need fits.
LAtt == SelectSeq(<<1, 2>>, LAMBDA c : LFits(c))

LN == Len(LAtt)

LRefused == {c \in 1..2 : ~LFits(c)}

\* The position of a refusal: the number of attempts before it.
LPos(c) == IF c = 1 THEN 0 ELSE (IF LFits1 THEN 1 ELSE 0)

\* The need that the k-th attempt takes from the ledger: its need if granted.
LTaken(k) == IF LGranted(LAtt[k]) THEN LNeed(LAtt[k]) ELSE 0

\* Play's ledger after the first k attempts. No hold is released.
PlayRem(k) ==
  lBudget - (IF k >= 1 THEN LTaken(1) ELSE 0) - (IF k >= 2 THEN LTaken(2) ELSE 0)

\* The recorded hold of the k-th attempt, or -1 when the record has no field.
LRec(k) ==
  IF Defect = "HoldsNotRecorded" THEN -1
  ELSE IF lForge = k THEN 1 - lHold[LAtt[k]]
  ELSE lHold[LAtt[k]]

LRecNeed(k) == 1 + (IF LRec(k) < 0 THEN 0 ELSE LRec(k))

LRecTaken(k) == IF LGranted(LAtt[k]) THEN LRecNeed(k) ELSE 0

\* The fold's remaining_at, rebuilt from the record only.
FoldRem(k) ==
  lBudget - (IF k >= 1 THEN LRecTaken(1) ELSE 0) - (IF k >= 2 THEN LRecTaken(2) ELSE 0)

\* Replay ties each field to the live plan (NativeReplayError::FiringPlan).
LTieOk ==
  \A k \in 1..LN :
    \/ LRec(k) < 0
    \/ Defect = "LivePlanUnchecked"
    \/ LRec(k) = lHold[LAtt[k]]

\* The fold allocates each attempt, granted or denied, with Strict.
LDecisionOk == \A k \in 1..LN : LRecNeed(k) <= FoldRem(k - 1)

\* Check (b) of a refusal: the need of the refused tuple, with the holds of
\* its plan, does not fit the fold's remaining_at at the refusal's position.
LCheckNeed(c) == 1 + (IF Defect = "RefusalWithoutHolds" THEN 0 ELSE lHold[c])

LRefusalOk(c) == LCheckNeed(c) > FoldRem(LPos(c))

LAccepted == LTieOk /\ LDecisionOk /\ \A c \in LRefused : LRefusalOk(c)

LHonest == lForge \notin 1..LN

\* The firings: the granted COMM attempts with a plan.
LFirings == {c \in 1..2 : LGranted(c) /\ lHold[c] = 1}

\* MeteredRun.firings, in attempt order. The control lists them in the order
\* in which they finish.
LList(fin) ==
  IF Defect = "FinishOrderList"
  THEN SelectSeq(fin, LAMBDA c : c \in LFirings)
  ELSE SelectSeq(<<1, 2>>, LAMBDA c : c \in LFirings)

-----------------------------------------------------------------------------
(* Close: the holds of the granted COMMs fit in any order (Point 6).       *)

CNeed(c) == 1 + cHold[c]

\* Control "ReleasingHolds": a firing that finishes releases its hold.
CRelease(c, fin) == IF Defect = "ReleasingHolds" /\ fin THEN cHold[c] ELSE 0

CGrant1 == CNeed(1) <= cBudget

CRem1 == IF CGrant1 THEN cBudget - CNeed(1) + CRelease(1, cPlayFin) ELSE cBudget

CGrant2 == CNeed(2) <= CRem1

CGranted == {c \in 1..2 : IF c = 1 THEN CGrant1 ELSE CGrant2}

\* Replay grants the COMMs that play granted, in the order cRepOrd.
CRepList == SelectSeq(cRepOrd, LAMBDA c : c \in CGranted)

CRepFits ==
  /\ Len(CRepList) >= 1 => CNeed(CRepList[1]) <= cBudget
  /\ Len(CRepList) >= 2 =>
       CNeed(CRepList[2])
         <= cBudget - CNeed(CRepList[1]) + CRelease(CRepList[1], cRepFin)

-----------------------------------------------------------------------------
(* Scope: charges inside a firing scope (Point 1, S2, R3-4, Point 3).      *)

SOwnerPaid(i) == sPurse[i] \in {"P", "Q"}

\* R3-4: firing_step runs for a flagged attempt that is granted and paid by
\* owner purses.
SSteps(i) == ~sDenied[i] /\ SOwnerPaid(i)

SInit == [exh |-> FALSE, use |-> 0, drw |-> 0]

\* A charge fits when the holder pays it, the usage stays within the bound,
\* and the draws stay within the hold.
SFits(st, i) == sPurse[i] = "P" /\ st.use + 1 <= sBound /\ st.drw + 1 <= sHold

\* Exhaustion is sticky. Control "NonStickyExhaustion": a charge that fits
\* clears it.
SBlocked(st) == st.exh /\ Defect # "NonStickyExhaustion"

SOk(st, i) == ~SBlocked(st) /\ SFits(st, i)

SStep(st, i) ==
  IF SOk(st, i)
  THEN [exh |-> FALSE, use |-> st.use + 1, drw |-> st.drw + 1]
  ELSE [st EXCEPT !.exh = TRUE]

\* firing_step over the charges seq in order: the verdict of each charge, the
\* end state and the pending draws.
SRun(seq) ==
  LET n == Len(seq)
      s1 == IF n >= 1 THEN SStep(SInit, seq[1]) ELSE SInit
      s2 == IF n >= 2 THEN SStep(s1, seq[2]) ELSE s1
      s3 == IF n >= 3 THEN SStep(s2, seq[3]) ELSE s2
  IN [ok |-> [i \in 1..3 |->
                \/ n >= 1 /\ seq[1] = i /\ SOk(SInit, i)
                \/ n >= 2 /\ seq[2] = i /\ SOk(s1, i)
                \/ n >= 3 /\ seq[3] = i /\ SOk(s2, i)],
      exh |-> s3.exh,
      drw |-> s3.drw]

\* The settlement: Within bills the pending draws from the hold; Exhausted
\* bills the payer the bound at price 1.
SSettle(r) == IF r.exh THEN sBound ELSE r.drw

\* Added by the ca-canary merge of 2026-11-28 (R1D part 4, O-9 and R-14): the paper's rule (F:362, F:365,
\* F:371-374): firing_step over every granted charge that owner purses pay in the
\* scope, in play's attempt order.
SPaper == SRun(SelectSeq(sPlayOrd, LAMBDA i : SSteps(i)))

\* Play's scope gets the charges in attempt order.
\* Changed by the ca-canary merge of 2026-11-28 (R1D part 4, O-9 and R-14): control "ScopeNeverCharged"
\* gives play's scope no charge. It was:
\* SPlay == SRun(SelectSeq(sPlayOrd, LAMBDA i : SSteps(i)))
SPlay == IF Defect = "ScopeNeverCharged" THEN SRun(<<>>) ELSE SPaper

\* The recorded flag: "f"; "none" when the adversary drops it; "absent" when
\* the record has no flags (control "ScopeFlagMissing").
\* Changed by the ca-canary merge of 2026-11-28 (R1D part 4, O-9 and R-14): the record of control
\* "ScopeNeverCharged" has no flags either. It was:
\*   IF Defect = "ScopeFlagMissing" THEN "absent"
SFlag(i) ==
  IF Defect \in {"ScopeFlagMissing", "ScopeNeverCharged"} THEN "absent"
  ELSE IF sForge = i THEN "none"
  ELSE "f"

\* The fold's route. With no flags, revision 1 routes a charge to the scope
\* through its deferral row, and a stack payment has none.
\* Changed by the ca-canary merge of 2026-11-28 (R1D part 4, O-9 and R-14): the fold of control
\* "ScopeNeverCharged" routes every charge to the run ledger, as play does. It
\* was:
\* SRoute(i) ==
\*   CASE SFlag(i) = "f" -> "scope"
\*     [] SFlag(i) = "absent" -> IF sKind[i] = "Defer" THEN "scope" ELSE "run"
\*     [] OTHER -> "run"
SRoute(i) ==
  IF Defect = "ScopeNeverCharged" THEN "run"
  ELSE CASE SFlag(i) = "f" -> "scope"
         [] SFlag(i) = "absent" -> IF sKind[i] = "Defer" THEN "scope" ELSE "run"
         [] OTHER -> "run"

\* The fold runs firing_step for a granted owner-paid attempt with the flag.
\* Control "DeniedFlagCounted" runs it for a denied one too.
SFoldSteps(i) ==
  /\ SRoute(i) = "scope"
  /\ SOwnerPaid(i)
  /\ (~sDenied[i] \/ Defect = "DeniedFlagCounted")

SFold == SRun(SelectSeq(sPlayOrd, LAMBDA i : SFoldSteps(i)))

\* A granted owner-paid charge that the fold routes to the run ledger is a
\* Decision there.
\* Changed by the ca-canary merge of 2026-11-28 (R1D part 4, O-9 and R-14): under control
\* "ScopeNeverCharged", play also draws every charge from the run ledger, so the
\* fold decides as play did. It was:
\* SFoldDecisionOk ==
\*   Cardinality({i \in 1..3 : SRoute(i) = "run" /\ SSteps(i)}) <= sRunRem
SFoldDecisionOk ==
  \/ Defect = "ScopeNeverCharged"
  \/ Cardinality({i \in 1..3 : SRoute(i) = "run" /\ SSteps(i)}) <= sRunRem

\* Replay's live scope gets the same charges in replay's order.
\* Changed by the ca-canary merge of 2026-11-28 (R1D part 4, O-9 and R-14): control "ScopeNeverCharged"
\* gives the live scope no charge. It was:
\* SLive == SRun(SelectSeq(sRepOrd, LAMBDA i : SSteps(i)))
SLive ==
  IF Defect = "ScopeNeverCharged" THEN SRun(<<>>)
  ELSE SRun(SelectSeq(sRepOrd, LAMBDA i : SSteps(i)))

\* The verdict that replay returns: the fold's. Control "LiveScopeVerdict":
\* its live scope's.
SReplayOk == IF Defect = "LiveScopeVerdict" THEN SLive.ok ELSE SFold.ok

\* Replay ties each flag to the live scope (NativeReplayError::Scope).
STieOk == Defect = "ScopeFlagUnchecked" \/ \A i \in 1..3 : SFlag(i) # "none"

SAccepted == STieOk /\ SFoldDecisionOk /\ SLive.exh = SFold.exh

SHonest == sForge = 0

\* measure_run passes fold.any_exhausted(). The control passes false
\* (meter.rs:1019).
SOutcome ==
  IF Defect = "ExhaustionFlagDropped" THEN "Ok"
  ELSE IF SFold.exh THEN "FiringExhausted" ELSE "Ok"

ScopeFoldDecisionsAgree ==
  /\ SFoldDecisionOk
  /\ \A i \in 1..3 : SSteps(i) => SFold.ok[i] = SPlay.ok[i]

ScopeFoldVerdictAgrees == SFold.exh = SPlay.exh

ScopeFoldSettlementAgrees == SSettle(SFold) = SSettle(SPlay)

-----------------------------------------------------------------------------
(* Deferral: buffered operations (Point 2, S1, S3, S4, OQ16).              *)

\* Play's events have the positions D1 = 1, D2 = 2, then the run rows 3 and 4.
DRecorded(i) == dLimit = 0 \/ i <= dLimit

DS5a(i) == dLimit = i

\* Under reuse, D2's introduction is a Retry when D1's introduction is
\* registered. reserve_introduction_identity inserts the persistent key only
\* after the charge returns Ok (acc/mod.rs:982-991), so D1's precharge must be
\* granted and accepted by its scope.
DRetry(i) == i = 2 /\ dReuse /\ ~dDenied[1] /\ dScopeOk[1]

DIntroGranted(i) == DRecorded(i) /\ ~DS5a(i) /\ (DRetry(i) \/ ~dDenied[i])

\* An accepted precharge: an Attempt by the scope's verdict, a Retry when its
\* firing is Within.
DAcceptedPre(i) == DIntroGranted(i) /\ IF DRetry(i) THEN ~dExh[i] ELSE dScopeOk[i]

\* An accepted precharge of a firing that ends Within.
DAW(i) == DAcceptedPre(i) /\ ~dExh[i]

\* Exhaustion drops the operation. The control runs it anyway.
DRuns(i) == DAcceptedPre(i) /\ (~dExh[i] \/ Defect = "RunAfterExhaustion")

\* Play's run rows in their order. The runs are spawned in parallel. Control
\* "CutAtFirstError" runs them one at a time in deferral order and stops
\* after the first error.
DPlayRuns ==
  IF Defect = "CutAtFirstError"
  THEN IF DRuns(1) /\ dErr[1] THEN <<1>> ELSE SelectSeq(<<1, 2>>, DRuns)
  ELSE SelectSeq(dRunOrd, DRuns)

\* The recorded run rows: the run at position 2 + k is recorded when it comes
\* before the limit.
DRecCount ==
  IF dLimit = 0 THEN Len(DPlayRuns)
  ELSE IF dLimit <= 3 THEN 0
  ELSE IF dLimit - 3 < Len(DPlayRuns) THEN dLimit - 3
  ELSE Len(DPlayRuns)

DRecRuns == SubSeq(DPlayRuns, 1, DRecCount)

DRowCount(i) == Cardinality({k \in 1..Len(DRecRuns) : DRecRuns[k] = i})

DIdent(i) == IF dReuse THEN 1 ELSE i

\* A charged precharge: a granted introduction Attempt.
DPrecharge(i) == DIntroGranted(i) /\ ~DRetry(i)

\* The precharge that introduces the identity: a charged precharge that its
\* scope accepts.
DIntroduces(i) == DPrecharge(i) /\ dScopeOk[i]

\* The usage of an identity's introduction: its introducing precharge, and
\* the run rows' introductions. A tag-3 introduction has usage 0. Control
\* "DoubleIntroduction" charges each run row's introduction again.
DCharged(id) ==
  Cardinality({i \in 1..2 : DIdent(i) = id /\ DIntroduces(i)})
    + (IF Defect = "DoubleIntroduction"
       THEN Cardinality({k \in 1..Len(DRecRuns) : DIdent(DRecRuns[k]) = id})
       ELSE 0)

DIntroTag(i) ==
  CASE DS5a(i) -> "Tag2"
    [] DRetry(i) -> "Retry"
    [] dDenied[i] -> "DeniedAttempt"
    [] OTHER -> "Attempt"

DCompletion(i) ==
  CASE DIntroGranted(i) -> "Deferred"
    [] DS5a(i) -> IF Defect = "Tag2WithCompletion4" THEN "Deferred" ELSE "Rejected"
    [] OTHER -> IF Defect = "DeniedPrechargeDeferred" THEN "Deferred" ELSE "Rejected"

\* The deferral rows that the journal codec can write. A truncated row has
\* the introduction tag 2, the COMM tag 0 and the completion Rejected.
DEncodable(t, c) ==
  <<t, c>> \in {<<"Attempt", "Deferred">>, <<"Retry", "Deferred">>,
                <<"Tag2", "Rejected">>, <<"DeniedAttempt", "Rejected">>,
                <<"DeniedAttempt", "Deferred">>}

\* Replay's tie of the run row of operation i: Precharged{d} names D_i.
\* Control "AcceptedAttemptTie" ties through the accepted attempt of the
\* identity, which is D1's attempt when D2's introduction is a Retry.
DTie(i) == IF Defect = "AcceptedAttemptTie" /\ DRetry(i) THEN 1 ELSE i

\* Replay runs the deferred operations in parallel. Control
\* "SequentialDeferredRuns" runs them one at a time in deferral order, so it
\* waits for a row while an earlier recorded row belongs to a later operation.
DStall ==
  /\ Defect = "SequentialDeferredRuns"
  /\ \E k \in 1..(Len(DRecRuns) - 1) : DRecRuns[k] > DRecRuns[k + 1]

\* The journal check of the run rows of operation i (S1): at most one, and
\* exactly one for an accepted precharge of a Within firing when the limit
\* is None. Control "NoneOtherwise" keeps revision 1's rule, which asks for
\* exactly one under a limit too.
DCountRuleOk(i) ==
  /\ DRowCount(i) <= 1
  /\ ((dLimit = 0 \/ Defect = "NoneOtherwise") /\ DAW(i)) => DRowCount(i) = 1

-----------------------------------------------------------------------------

LInit ==
  /\ lBudget \in 1..4
  /\ lHold \in [1..2 -> 0..1]
  /\ lDenied \in [1..2 -> BOOLEAN]
  /\ lForge \in IF Adversary THEN 0..2 ELSE {0}
  /\ lFinP \in Perms2
  /\ lFinR \in Perms2

LIdle ==
  /\ lBudget = 1
  /\ lHold = [c \in 1..2 |-> 0]
  /\ lDenied = [c \in 1..2 |-> FALSE]
  /\ lForge = 0
  /\ lFinP = <<1, 2>>
  /\ lFinR = <<1, 2>>

CInit ==
  /\ cBudget \in 1..4
  /\ cHold \in [1..2 -> 0..1]
  /\ cPlayFin \in BOOLEAN
  /\ cRepOrd \in Perms2
  /\ cRepFin \in BOOLEAN

CIdle ==
  /\ cBudget = 1
  /\ cHold = [c \in 1..2 |-> 0]
  /\ cPlayFin = FALSE
  /\ cRepOrd = <<1, 2>>
  /\ cRepFin = FALSE

SInitV ==
  /\ sHold \in 1..2
  /\ sBound \in 1..2
  /\ sPurse \in [1..3 -> {"P", "Q", "C"}]
  /\ sDenied \in [1..3 -> BOOLEAN]
  /\ sKind \in [1..3 -> {"Defer", "Stack"}]
  /\ sRunRem \in 0..1
  /\ sPlayOrd \in Perms3
  /\ sRepOrd \in Perms3
  /\ sForge \in IF Adversary THEN 0..3 ELSE {0}

SIdle ==
  /\ sHold = 1
  /\ sBound = 1
  /\ sPurse = [i \in 1..3 |-> "P"]
  /\ sDenied = [i \in 1..3 |-> FALSE]
  /\ sKind = [i \in 1..3 |-> "Defer"]
  /\ sRunRem = 0
  /\ sPlayOrd = <<1, 2, 3>>
  /\ sRepOrd = <<1, 2, 3>>
  /\ sForge = 0

DInit ==
  /\ dReuse \in BOOLEAN
  /\ dDenied \in [1..2 -> BOOLEAN]
  /\ dScopeOk \in [1..2 -> BOOLEAN]
  /\ dExh \in [1..2 -> BOOLEAN]
  /\ dErr \in [1..2 -> BOOLEAN]
  /\ dRunOrd \in Perms2
  /\ dLimit \in 0..5
  \* Without reuse, one firing defers both operations.
  /\ ~dReuse => dExh[1] = dExh[2]
  \* A Retry is not charged: the bound does not deny it, and the scope gets
  \* no charge for it.
  /\ \A i \in 1..2 : DRetry(i) => (~dDenied[i] /\ dScopeOk[i])
  \* The scope rejects a charge only by exhausting the firing.
  /\ \A i \in 1..2 : (DPrecharge(i) /\ ~dScopeOk[i]) => dExh[i]
  \* In one firing, exhaustion is sticky: after a rejected precharge, the
  \* scope rejects the later ones.
  /\ (~dReuse /\ DPrecharge(1) /\ ~dScopeOk[1] /\ DPrecharge(2)) => ~dScopeOk[2]

DIdle ==
  /\ dReuse = FALSE
  /\ dDenied = [i \in 1..2 |-> FALSE]
  /\ dScopeOk = [i \in 1..2 |-> TRUE]
  /\ dExh = [i \in 1..2 |-> FALSE]
  /\ dErr = [i \in 1..2 |-> FALSE]
  /\ dRunOrd = <<1, 2>>
  /\ dLimit = 0

Init ==
  /\ part \in Parts
  /\ IF part = "Ledger" THEN LInit ELSE LIdle
  /\ IF part = "Close" THEN CInit ELSE CIdle
  /\ IF part = "Scope" THEN SInitV ELSE SIdle
  /\ IF part = "Deferral" THEN DInit ELSE DIdle

Next == UNCHANGED vars

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
(* Invariants.                                                             *)

TypeOK ==
  /\ part \in {"Ledger", "Close", "Scope", "Deferral"}
  /\ lBudget \in 1..4 /\ lHold \in [1..2 -> 0..1] /\ lDenied \in [1..2 -> BOOLEAN]
  /\ lForge \in 0..2 /\ lFinP \in Perms2 /\ lFinR \in Perms2
  /\ cBudget \in 1..4 /\ cHold \in [1..2 -> 0..1] /\ cPlayFin \in BOOLEAN
  /\ cRepOrd \in Perms2 /\ cRepFin \in BOOLEAN
  /\ sHold \in 1..2 /\ sBound \in 1..2 /\ sPurse \in [1..3 -> {"P", "Q", "C"}]
  /\ sDenied \in [1..3 -> BOOLEAN] /\ sKind \in [1..3 -> {"Defer", "Stack"}]
  /\ sRunRem \in 0..1 /\ sPlayOrd \in Perms3 /\ sRepOrd \in Perms3 /\ sForge \in 0..3
  /\ dReuse \in BOOLEAN /\ dDenied \in [1..2 -> BOOLEAN] /\ dScopeOk \in [1..2 -> BOOLEAN]
  /\ dExh \in [1..2 -> BOOLEAN] /\ dErr \in [1..2 -> BOOLEAN] /\ dRunOrd \in Perms2
  /\ dLimit \in 0..5

\* With an honest record, the fold's remaining_at equals play's ledger after
\* each prefix of the attempts, holds included.
FoldRemainingIncludesHolds ==
  (part = "Ledger" /\ LHonest) => \A k \in 0..LN : FoldRem(k) = PlayRem(k)

\* Check (b) of each refusal decides from the record: it accepts exactly the
\* refusals whose need, with the holds of the refused tuple's plan, does not
\* fit the fold's remaining_at at the refusal's position.
HoldRefusalCheckedFromRecord ==
  part = "Ledger" =>
    \A c \in LRefused : LRefusalOk(c) <=> LNeed(c) > FoldRem(LPos(c))

\* Replay accepts a record only when each recorded field equals the plan of
\* the live tuple.
ForgedPlanRejected ==
  (part = "Ledger" /\ LAccepted) =>
    \A k \in 1..LN : LRec(k) < 0 \/ LRec(k) = lHold[LAtt[k]]

\* The firings list does not depend on the order in which the firings finish.
FiringsListOrderFree == part = "Ledger" => LList(lFinP) = LList(lFinR)

\* Replay of the close grants the COMMs that play granted, in any order.
HoldsFitOrderFree == part = "Close" => CRepFits

\* Replay returns the fold's verdict for each in-scope charge.
ScopeVerdictsFollowed ==
  (part = "Scope" /\ SHonest) =>
    \A i \in 1..3 : SSteps(i) => SReplayOk[i] = SFold.ok[i]

\* The firing's verdict is the same in every order of its charges.
FiringVerdictOrderFree ==
  part = "Scope" =>
    \A o \in Perms3 : SRun(SelectSeq(o, LAMBDA i : SSteps(i))).exh = SPlay.exh

\* The run fails with FiringExhausted exactly when the fold's firing is
\* exhausted. So the REV moves of the scope's stack payments stay only when
\* the firing ends Within.
FiringExhaustedOutcome == part = "Scope" => ((SOutcome = "FiringExhausted") <=> SFold.exh)

\* Added by the ca-canary merge of 2026-11-28 (R1D part 4, O-9 and R-14): with an honest record, the run
\* fails with FiringExhausted exactly when firing_step over the granted charges
\* that owner purses pay in the scope, in play's attempt order, exhausts. The
\* owner's charges in its firing count against the firing's bound and hold
\* (F:362, F:365, F:371-374).
FiringBoundsOwnerCharges ==
  (part = "Scope" /\ SHonest) => ((SOutcome = "FiringExhausted") <=> SPaper.exh)

\* S2 and R3-4: with an honest record, the fold routes the in-scope charges
\* to the scope, and it agrees with play on each Decision, each verdict, the
\* FiringVerdict and the settlement.
InScopeChargesFoldToHolds ==
  (part = "Scope" /\ SHonest) =>
    /\ ScopeFoldDecisionsAgree
    /\ ScopeFoldVerdictAgrees
    /\ ScopeFoldSettlementAgrees

\* Diagnostics: the Decision, FiringVerdict and settlement parts on their own.
InScopeDecisionsAgree == (part = "Scope" /\ SHonest) => ScopeFoldDecisionsAgree

InScopeFiringVerdictAgrees == (part = "Scope" /\ SHonest) => ScopeFoldVerdictAgrees

InScopeSettlementAgrees == (part = "Scope" /\ SHonest) => ScopeFoldSettlementAgrees

\* Replay accepts a record only when each flag names the live scope.
ScopeTiedToLive == (part = "Scope" /\ SAccepted) => \A i \in 1..3 : SFlag(i) # "none"

\* Run rows exist only for accepted precharges of a firing that ends Within.
DeferredRunsMatchVerdict ==
  part = "Deferral" => \A k \in 1..Len(DRecRuns) : DAW(DRecRuns[k])

\* The introduction of an identity is charged once.
PrechargedOnce ==
  part = "Deferral" =>
    \A id \in 1..2 :
      (\E i \in 1..2 : DIdent(i) = id /\ DIntroduces(i)) => DCharged(id) = 1

\* Replay does not stall on the deferred runs of an honest record.
NoStallOnDeferredRuns == part = "Deferral" => ~DStall

\* S1: under a limit, the journal check accepts the honest record.
RunRowUnderLimitAccepted ==
  (part = "Deferral" /\ dLimit > 0) => \A i \in 1..2 : DCountRuleOk(i)

\* S3: each recorded deferral row has an encoding, and it completes Deferred
\* exactly when its introduction is granted.
DeferralPrechargeEncodable ==
  part = "Deferral" =>
    \A i \in 1..2 :
      DRecorded(i) =>
        /\ DEncodable(DIntroTag(i), DCompletion(i))
        /\ (DCompletion(i) = "Deferred") <=> DIntroGranted(i)

\* S4: replay ties each run row to its own deferral row.
RunRowTiedToItsDeferral ==
  part = "Deferral" => \A k \in 1..Len(DRecRuns) : DTie(DRecRuns[k]) = DRecRuns[k]

\* OQ16: with no limit, the journal check accepts the honest record, whatever
\* errors the runs return.
DeferredErrorsDrained ==
  (part = "Deferral" /\ dLimit = 0) => \A i \in 1..2 : DCountRuleOk(i)

=============================================================================
