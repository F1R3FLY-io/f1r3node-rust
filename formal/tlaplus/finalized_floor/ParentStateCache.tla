--------------------------- MODULE ParentStateCache ---------------------------
EXTENDS Naturals, TLC

CONSTANT KeepMain
VARIABLES cached, requested

Orders == Permutations(1..3)
Key(p) == IF KeepMain THEN <<p[1], {p[2], p[3]}>>
          ELSE <<{p[1], p[2], p[3]}>>
MergeBase(p) == IF p[1] = 1 THEN 0 ELSE p[1]

Init == /\ cached \in Orders
        /\ requested = cached
Next == /\ UNCHANGED cached
        /\ requested' \in Orders

Inv_CacheMatchesFresh ==
    Key(cached) = Key(requested) => MergeBase(cached) = MergeBase(requested)
=============================================================================
