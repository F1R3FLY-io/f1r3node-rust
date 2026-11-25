--------------- MODULE MC_ScopeTrappedGC_cost_form_pre_fix ---------------
EXTENDS ScopeTrappedGC

\* Added by the dev merge of 2026-11-18 (DR-138, P-GC).
\* Pre-fix control #3: the classifier before DR-138 P-GC skips the cost forms
\* (H1_SeesCostForms = FALSE). Expected violation: Inv_N_NeverInParkedData.
\* Shortest trace: Init with body Stack(XName), AllocFresh, Unfold, ParkOne.
============================================================================
