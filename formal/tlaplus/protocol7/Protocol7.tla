------------------------------ MODULE Protocol7 ------------------------------
EXTENDS Integers

CONSTANTS Fault

VARIABLES input, verdict, checked

Outcomes == {"Missing", "Unreadable", "Discarded", "Ahead", "Completed", "Incomplete"}
Inputs == [basisReady : BOOLEAN, outcome : Outcomes, comparison : -1..1, unlimited : BOOLEAN]

Past(i) == i.comparison = 1 /\ ~i.unlimited

Decide(i) ==
    IF ~i.basisReady THEN "Pending"
    ELSE CASE i.outcome = "Ahead" -> "Pending"
           [] i.outcome = "Completed" -> "Finalized"
           [] i.outcome = "Unreadable" ->
                IF Fault = "UnreadableAsAbsent" /\ Past(i) THEN "Expired" ELSE "Pending"
           [] i.outcome = "Incomplete" ->
                IF Past(i) \/ (Fault = "EarlyFailure" /\ i.comparison = 0)
                THEN "Failed" ELSE "Pending"
           [] OTHER -> IF Past(i) THEN "Expired" ELSE "Pending"

Init == /\ input \in Inputs
        /\ verdict = "Pending"
        /\ checked = FALSE

Next == /\ UNCHANGED input
        /\ verdict' = IF verdict = "Pending" THEN Decide(input) ELSE verdict
        /\ checked' = TRUE

Spec == Init /\ [][Next]_<<input, verdict, checked>>

ValidVerdict ==
    /\ (verdict = "Finalized" => input.basisReady /\ input.outcome = "Completed")
    /\ (verdict = "Failed" => input.basisReady /\ input.outcome = "Incomplete" /\ Past(input))
    /\ (verdict = "Expired" =>
        input.basisReady /\ input.outcome \in {"Missing", "Discarded"} /\ Past(input))

Read(v7, hasLog, usePre, pre, post) ==
    IF hasLog \/ (v7 /\ Fault /= "RequireDeployLog")
    THEN IF v7 /\ Fault /= "ReadPreField" THEN post
         ELSE IF usePre THEN pre ELSE post
    ELSE -1

StateReadExact == checked =>
    /\ \A root \in 0..1, pre \in 0..2, usePre, hasLog \in BOOLEAN :
        Read(TRUE, hasLog, usePre, pre, root) = root
    /\ \A pre, post \in 0..1, usePre, hasLog \in BOOLEAN :
        Read(FALSE, hasLog, usePre, pre, post) =
            IF hasLog THEN (IF usePre THEN pre ELSE post) ELSE -1

Adopt(version) ==
    CASE version = 7 -> "OrderThenExecute"
      [] version = 1 \/ Fault = "LegacyFallback" -> "Legacy"
      [] OTHER -> "Refuse"

AdoptionExact == checked =>
    \A version \in {0, 1, 6, 7, 8} :
        /\ (Adopt(version) = "Legacy") <=> (version = 1)
        /\ (Adopt(version) = "OrderThenExecute") <=> (version = 7)
        /\ (Adopt(version) = "Refuse") <=> (version \notin {1, 7})

=============================================================================
