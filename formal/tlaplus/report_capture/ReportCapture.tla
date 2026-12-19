---------------------------- MODULE ReportCapture ----------------------------
EXTENDS Naturals, Sequences

CONSTANTS Channels, Data, MaxOps, MaxDeploys, MaxAttempts,
          LoggerFeedback, DrainTouchesCore, CaptureErrorAborts,
          SubmitWithoutCheck, CaptureSurvivesRetry

VARIABLES block, claimMatches, fail, captureFail,
          attempt, dep, pos, phase,
          off, on, errOff, errOn, leavesOff, leavesOn,
          buf, captured, capturing, submitted, verdictOff, verdictOn

vars == <<block, claimMatches, fail, captureFail, attempt, dep, pos, phase,
          off, on, errOff, errOn, leavesOff, leavesOn,
          buf, captured, capturing, submitted, verdictOff, verdictOn>>

None == "none"
NoFail == [dep |-> 0, pos |-> 0, kind |-> "none"]
NoReport == [post |-> "none", events |-> <<>>, log |-> <<>>, attempt |-> 0]
FirstData == CHOOSE x \in Data : TRUE

Ops == {[k |-> "produce", ch |-> c, d |-> x] : c \in Channels, x \in Data}
       \cup {[k |-> "consume", ch |-> c, d |-> None] : c \in Channels}
SeqsUpTo(S, n) == UNION {[1..m -> S] : m \in 0..n}
Deploys == SeqsUpTo(Ops, MaxOps)
Blocks == UNION {[1..m -> Deploys] : m \in 1..MaxDeploys}
Positions == [dep : 1..MaxDeploys, pos : 1..MaxOps, kind : {"transient", "persistent"}]

InitCore == [store |-> [p \in Channels \X Data |-> 0],
             waits |-> [c \in Channels |-> 0],
             log |-> <<>>]

HasData(st, c) == \E x \in Data : st.store[<<c, x>>] > 0
Take(st, c) == CHOOSE x \in Data : st.store[<<c, x>>] > 0

Apply(st, o) ==
    IF o.k = "produce" THEN
        IF st.waits[o.ch] > 0
        THEN [st EXCEPT !.waits[o.ch] = @ - 1,
                        !.log = Append(@, [e |-> "comm", ch |-> o.ch, d |-> o.d])]
        ELSE [st EXCEPT !.store[<<o.ch, o.d>>] = @ + 1,
                        !.log = Append(@, [e |-> "produce", ch |-> o.ch, d |-> o.d])]
    ELSE
        IF HasData(st, o.ch)
        THEN LET x == Take(st, o.ch)
             IN [st EXCEPT !.store[<<o.ch, x>>] = @ - 1,
                           !.log = Append(@, [e |-> "comm", ch |-> o.ch, d |-> x])]
        ELSE [st EXCEPT !.waits[o.ch] = @ + 1,
                        !.log = Append(@, [e |-> "consume", ch |-> o.ch, d |-> None])]

LoggedOp(o) == IF LoggerFeedback /\ o.k = "produce" THEN [o EXCEPT !.d = FirstData] ELSE o

Post(st) == <<st.store, st.waits>>
Mergeable(st) == {st.log[i].ch : i \in DOMAIN st.log}

Flatten(s) == LET F[i \in 0..Len(s)] == IF i = 0 THEN <<>> ELSE F[i - 1] \o s[i]
              IN F[Len(s)]

FailsHere == fail.dep = dep /\ fail.pos = pos
             /\ (fail.kind = "persistent" \/ attempt = 1)

CurrentDeploy == block[dep]

Init ==
    /\ block \in Blocks
    /\ claimMatches \in BOOLEAN
    /\ fail \in {NoFail} \cup Positions
    /\ captureFail \in 0..MaxDeploys
    /\ attempt = 1 /\ dep = 1 /\ pos = 1 /\ phase = "run"
    /\ off = InitCore /\ on = InitCore
    /\ errOff = FALSE /\ errOn = FALSE
    /\ leavesOff = <<>> /\ leavesOn = <<>>
    /\ buf = <<>> /\ captured = <<>> /\ capturing = TRUE
    /\ submitted = NoReport /\ verdictOff = None /\ verdictOn = None

StepOp ==
    /\ phase = "run"
    /\ pos <= Len(CurrentDeploy)
    /\ IF FailsHere
       THEN /\ errOff' = TRUE /\ errOn' = TRUE /\ phase' = "ended"
            /\ UNCHANGED <<off, on, buf, pos>>
       ELSE /\ off' = Apply(off, CurrentDeploy[pos])
            /\ on' = Apply(on, LoggedOp(CurrentDeploy[pos]))
            /\ buf' = IF capturing THEN Append(buf, Apply(on, LoggedOp(CurrentDeploy[pos])).log[Len(on.log) + 1]) ELSE buf
            /\ pos' = pos + 1
            /\ UNCHANGED <<errOff, errOn, phase>>
    /\ UNCHANGED <<block, claimMatches, fail, captureFail, attempt, dep,
                   leavesOff, leavesOn, captured, capturing, submitted, verdictOff, verdictOn>>

EndDeploy ==
    /\ phase = "run"
    /\ pos > Len(CurrentDeploy)
    /\ leavesOff' = Append(leavesOff, CurrentDeploy)
    /\ IF capturing /\ captureFail = dep
       THEN IF CaptureErrorAborts
            THEN /\ errOn' = TRUE /\ phase' = "ended"
                 /\ leavesOn' = leavesOn
                 /\ UNCHANGED <<capturing, captured, buf, dep, pos>>
            ELSE /\ capturing' = FALSE /\ captured' = <<>> /\ buf' = <<>>
                 /\ leavesOn' = Append(leavesOn, CurrentDeploy)
                 /\ dep' = dep + 1 /\ pos' = 1
                 /\ phase' = IF dep = Len(block) THEN "ended" ELSE "run"
                 /\ UNCHANGED errOn
       ELSE /\ captured' = IF capturing THEN Append(captured, buf) ELSE captured
            /\ buf' = <<>>
            /\ leavesOn' = Append(leavesOn, CurrentDeploy)
            /\ dep' = dep + 1 /\ pos' = 1
            /\ phase' = IF dep = Len(block) THEN "ended" ELSE "run"
            /\ UNCHANGED <<capturing, errOn>>
    /\ on' = IF DrainTouchesCore /\ capturing THEN [on EXCEPT !.log = <<>>] ELSE on
    /\ UNCHANGED <<block, claimMatches, fail, captureFail, attempt, off, errOff,
                   submitted, verdictOff, verdictOn>>

BlockPost == IF claimMatches THEN Post(off) ELSE "forged"

Restart ==
    /\ attempt' = attempt + 1 /\ dep' = 1 /\ pos' = 1 /\ phase' = "run"
    /\ off' = InitCore /\ on' = InitCore
    /\ errOff' = FALSE /\ errOn' = FALSE
    /\ leavesOff' = <<>> /\ leavesOn' = <<>>
    /\ buf' = <<>>
    /\ captured' = IF CaptureSurvivesRetry THEN captured ELSE <<>>
    /\ capturing' = IF CaptureSurvivesRetry THEN capturing ELSE TRUE
    /\ UNCHANGED <<submitted, verdictOff, verdictOn>>

Check ==
    /\ phase = "ended"
    /\ LET okOff == ~errOff /\ Post(off) = BlockPost
           okOn == ~errOn /\ Post(on) = BlockPost
           last == attempt >= MaxAttempts
       IN IF okOff /\ okOn
          THEN /\ verdictOff' = "valid" /\ verdictOn' = "valid"
               /\ submitted' = IF capturing
                               THEN [post |-> Post(on), events |-> Flatten(captured),
                                     log |-> on.log, attempt |-> attempt]
                               ELSE NoReport
               /\ phase' = "done"
               /\ UNCHANGED <<attempt, dep, pos, off, on, errOff, errOn,
                              leavesOff, leavesOn, buf, captured, capturing>>
          ELSE IF last \/ (okOff # okOn)
          THEN /\ verdictOff' = IF okOff THEN "valid" ELSE IF errOff THEN "failed" ELSE "mismatch"
               /\ verdictOn' = IF okOn THEN "valid" ELSE IF errOn THEN "failed" ELSE "mismatch"
               /\ submitted' = IF SubmitWithoutCheck /\ capturing /\ ~errOn
                               THEN [post |-> Post(on), events |-> Flatten(captured),
                                     log |-> on.log, attempt |-> attempt]
                               ELSE NoReport
               /\ phase' = "done"
               /\ UNCHANGED <<attempt, dep, pos, off, on, errOff, errOn,
                              leavesOff, leavesOn, buf, captured, capturing>>
          ELSE Restart
    /\ UNCHANGED <<block, claimMatches, fail, captureFail>>

Done == phase = "done" /\ UNCHANGED vars

Next == StepOp \/ EndDeploy \/ Check \/ Done

Spec == Init /\ [][Next]_vars

TypeOK ==
    /\ phase \in {"run", "ended", "done"}
    /\ attempt \in 1..MaxAttempts
    /\ errOff \in BOOLEAN /\ errOn \in BOOLEAN /\ capturing \in BOOLEAN

CoreEquivalent ==
    /\ Post(on) = Post(off)
    /\ on.log = off.log
    /\ Mergeable(on) = Mergeable(off)
    /\ leavesOn = leavesOff
    /\ errOn = errOff

VerdictEquivalent == verdictOn = verdictOff

UsedReportMatchesBlock ==
    submitted.attempt # 0 => submitted.post = BlockPost

ReportFromAcceptedRun ==
    submitted.attempt # 0 => submitted.events = submitted.log
=============================================================================
