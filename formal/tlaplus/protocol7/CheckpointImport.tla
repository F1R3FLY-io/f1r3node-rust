-------------------------- MODULE CheckpointImport --------------------------
EXTENDS Integers, Sequences

CONSTANTS Fault, Last, Approved, Checkpoint, Lifespan

ASSUME /\ Checkpoint \in Nat \ {0}
       /\ Checkpoint < Approved
       /\ Approved < Last
       /\ Lifespan \in 1..Last

VARIABLES windowStart, prefix, oldFloor, answers, validAfter, first, repeat,
          order, roots, known, ran, floor, lastFloor, phase

vars == <<windowStart, prefix, oldFloor, answers, validAfter, first, repeat,
          order, roots, known, ran, floor, lastFloor, phase>>

given == <<windowStart, prefix, oldFloor, answers, validAfter, first, repeat>>

Blocks == 0..Last
None == -1
Unanswered == -2
NotExecuted == -3

Max(a, b) == IF a > b THEN a ELSE b

Held == (0..(prefix - 1)) \cup (windowStart..Last)
Honest(b) == IF b <= Checkpoint THEN b ELSE NotExecuted
HonestAnswers == [b \in windowStart..Last |-> Honest(b)]
RequestedFrom == Max(0, Approved + 2 - Lifespan)
RanBefore == first + Lifespan > repeat

Init ==
    /\ windowStart \in {b \in 0..Checkpoint : b <= RequestedFrom}
    /\ prefix \in 1..Checkpoint
    /\ oldFloor \in {None} \cup (0..(prefix - 1))
    /\ (oldFloor = None => prefix = 1)
    /\ first \in 1..(Last - 1)
    /\ repeat \in (first + 1)..Last
    /\ validAfter \in 0..(first - 1)
    /\ \E damaged \in {None} \cup (windowStart..Checkpoint), kind \in {"omitted", "forged"} :
         answers = [b \in windowStart..Last |->
             IF b /= damaged THEN Honest(b)
             ELSE IF kind = "omitted" THEN Unanswered ELSE Last + 1 + b]
    /\ order = [i \in 1..prefix |-> i - 1]
    /\ roots = [b \in Blocks |-> IF b < prefix THEN b ELSE None]
    /\ known = (first < prefix)
    /\ ran = None
    /\ floor = oldFloor
    /\ lastFloor = None
    /\ phase = "answered"

StatusReach ==
    IF repeat \in (Checkpoint + 1)..Approved
    THEN Max(validAfter, repeat - Lifespan) + 1
    ELSE Max(0, Approved + 2 - Lifespan)

AnswersSuffice == \A b \in windowStart..Last :
    answers[b] = Unanswered => b < StatusReach /\ b < Checkpoint
RootsMatch ==
    /\ answers[Checkpoint] = Checkpoint
    /\ \A b \in windowStart..Last : answers[b] >= 0 => answers[b] = b
    /\ \A b \in windowStart..Last :
         (roots[b] /= None /\ answers[b] >= 0) => roots[b] = answers[b]
WindowCovers == windowStart <= Max(1, StatusReach)

Accepts ==
    /\ AnswersSuffice \/ Fault = "AcceptMissingBlock"
    /\ RootsMatch \/ Fault = "AcceptWrongRoot"
    /\ WindowCovers \/ Fault = "AcceptShortWindow"

Claimed == {b \in windowStart..Last : answers[b] >= 0}

Refuse ==
    /\ phase = "answered"
    /\ ~Accepts
    /\ phase' = "refused"
    /\ UNCHANGED <<given, order, roots, known, ran, floor, lastFloor>>

Import ==
    /\ phase = "answered"
    /\ Accepts
    /\ roots' = [b \in Blocks |-> IF b \in Claimed THEN answers[b] ELSE roots[b]]
    /\ order' = order \o SelectSeq([i \in 1..(Last + 1) |-> i - 1],
                                  LAMBDA b : b \in Claimed /\ b >= prefix)
    /\ known' = (known \/ first \in Claimed)
    /\ floor' = IF floor = None \/ (floor < Approved /\ Fault /= "KeepOldOrderFloor")
                THEN Approved ELSE floor
    /\ phase' = "running"
    /\ UNCHANGED <<given, ran, lastFloor>>

Newest(limit) == CHOOSE b \in Blocks :
    /\ roots[b] /= None
    /\ b <= limit
    /\ \A other \in Blocks : (roots[other] /= None /\ other <= limit) => other <= b

Execute ==
    /\ phase = "running"
    /\ Newest(floor) < floor
    /\ LET b == Newest(floor) + 1 IN
         /\ b \in Held
         /\ order' = Append(order, b)
         /\ roots' = [roots EXCEPT ![b] = b]
         /\ known' = (known \/ b = first)
         /\ ran' = IF b = repeat THEN (IF known /\ RanBefore THEN 0 ELSE 1) ELSE ran
    /\ UNCHANGED <<given, floor, lastFloor, phase>>

FinishFloor ==
    /\ phase = "running"
    /\ Newest(floor) = floor
    /\ lastFloor /= floor
    /\ lastFloor' = floor
    /\ UNCHANGED <<given, order, roots, known, ran, floor, phase>>

Finalize ==
    /\ phase = "running"
    /\ lastFloor = floor
    /\ floor < Last
    /\ floor' = IF floor < Approved THEN Last ELSE floor + 1
    /\ phase' = IF Newest(floor') /= lastFloor THEN "held" ELSE "running"
    /\ UNCHANGED <<given, order, roots, known, ran, lastFloor>>

Next == Refuse \/ Import \/ Execute \/ FinishFloor \/ Finalize

Spec == Init /\ [][Next]_vars

CanonicalOrder == \A i, j \in DOMAIN order : i < j => order[i] < order[j]

ExactRoots == \A b \in Blocks : roots[b] /= None => roots[b] = b

RepeatExact == ran /= None => ran = (IF RanBefore THEN 0 ELSE 1)

LinearizerNotHeld == phase /= "held"

RefusalJustified == phase = "refused" =>
    answers /= HonestAnswers \/ windowStart > StatusReach

NetworkCaughtUp == (phase = "running" /\ ~ENABLED Next) =>
    floor = Last /\ (\A b \in Checkpoint..Last : roots[b] = b)

=============================================================================
