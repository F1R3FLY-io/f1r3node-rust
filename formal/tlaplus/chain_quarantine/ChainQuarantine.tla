------------------------- MODULE ChainQuarantine -------------------------
EXTENDS Integers, TLC

CONSTANTS UseLocal, SkipAdoption, AcceptInvalid, MutateState, UseWrongHash, NoValue
VARIABLES phase, local, chain, query, adopted, response, request, state, readHash

vars == <<phase, local, chain, query, adopted, response, request, state, readHash>>
Values == {-2147483647 - 1, -1, 0, 23, 2147483647}
Queries == {"valid", "missing", "duplicate", "noninteger", "overflow", "execution"}

Init ==
  /\ phase = "boot"
  /\ local \in {0, 10, 10000}
  /\ chain \in Values
  /\ query \in Queries
  /\ adopted = NoValue
  /\ response = NoValue
  /\ request = NoValue
  /\ state = "approved-state"
  /\ readHash = NoValue

Read ==
  /\ phase = "boot"
  /\ readHash' = IF UseWrongHash THEN "local-hash" ELSE "approved-hash"
  /\ state' = IF MutateState THEN "changed-state" ELSE state
  /\ IF query = "valid" \/ AcceptInvalid
        THEN /\ phase' = "running"
             /\ adopted' = IF SkipAdoption THEN local ELSE chain
        ELSE /\ phase' = "failed"
             /\ adopted' = NoValue
  /\ UNCHANGED <<local, chain, query, response, request>>

Respond ==
  /\ phase = "running"
  /\ request' \in {"finalized", "explicit"}
  /\ response' = IF UseLocal THEN local ELSE adopted
  /\ UNCHANGED <<phase, local, chain, query, adopted, state, readHash>>

Next == Read \/ Respond
Spec == Init /\ [][Next]_vars

Inv_ChainResponse == response = NoValue \/ response = chain
Inv_Adoption == phase # "running" \/ adopted = chain
Inv_FailClosed == phase # "running" \/ query = "valid"
Inv_StatePreserved == state = "approved-state"
Inv_ApprovedHash == phase = "boot" \/ readHash = "approved-hash"
=============================================================================
