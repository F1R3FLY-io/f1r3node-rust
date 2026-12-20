--------- MODULE MC_HistoryGC_no_cold_remark ---------
EXTENDS HistoryGC

\* Control for the cold sweep: it does NOT re-mark pins between its pages.
\* A writer that stages, pins and commits after the trie-node pages wrote
\* l4 and pinned h3, but the cold page never walks from h3, so l4 is outside
\* the mark and deleted. Expected: `Inv_NoMissingLiveLeaf` violated.

MCChildrenRel == [ h \in {"h1","h2","h3","h4"} |->
                     IF h = "h1" THEN {"h2"}
                     ELSE IF h = "h3" THEN {"h4","h2"}
                     ELSE {} ]

MCWriterPlans == { [root |-> "h3", subtree |-> {"h3","h4","h2"}] }

MCLeafOf == [ h \in {"h1","h2","h3","h4"} |->
                IF h = "h2" THEN {"l2"}
                ELSE IF h = "h4" THEN {"l4"}
                ELSE {} ]
======================================================
