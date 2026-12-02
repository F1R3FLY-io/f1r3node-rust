--------------------------- MODULE SlashFlow ---------------------------
(****************************************************************************)
(* End-to-end slashing pipeline:                                            *)
(*   equivocation → record → propose-with-SlashDeploy →                     *)
(*   PoS bond zero-out → fork-choice exclusion                              *)
(*                                                                          *)
(* Models a small DAG of bonded validators where one of them equivocates    *)
(* and an honest proposer issues a SlashDeploy.  Verifies:                  *)
(*   - bonds[offender] = 0 after slash                                      *)
(*   - computeWalletBalance gains exactly the offender's pre-slash stake    *)
(*   - offender's latest message is filtered from fork-choice               *)
(*   - eventually slash fires given a fair proposer schedule                *)
(*                                                                          *)
(* Reference: docs/casper/theory/slashing/slashing-verification.md §6, §7.         *)
(* Code: PoSV6 slash (casper/src/main/resources/PoSV6.rhox:1050-1168)       *)
(*   with the bond-admin natives slashExposure (rholang/src/rust/           *)
(*   interpreter/accounting/rev_stack/delegation.rs:130) and slash          *)
(*   (rev_stack/bond.rs:77-88), which move the stake to the compute         *)
(*   wallet.                                                                *)
(****************************************************************************)
\* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): on protocol 6
\* the slashed stake goes to the compute wallet, and the slash also takes the stake of the
\* offender in quarantine, as dev does. The Code lines above are added. It was:
\*   - coopVaultBalance gains exactly the offender's pre-slash bond

EXTENDS Integers, Sequences, FiniteSets, TLC

CONSTANTS
    Validators,         \* Set of validator IDs
    InitialBonds,       \* [Validators -> Nat]: initial bond per validator
    MaxSeqNum

VARIABLES
    \* On-chain state (PoS Rholang contract):
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): bonds[v] is
    \* the slashable stake of v: allBonds[v] plus its stake in quarantine (the sum of
    \* releases[e][v] over the quarantine ends e). So the slash moves the quarantined stake
    \* too. The withdraw, the epoch move and the release are modelled in
    \* formal/tlaplus/cost_accounted_rho/DelegationEscrow.tla (Slash: stake ==
    \* selfBond[v] + quarantined[v]; negative control SkipWithdrawn). It was:
    \* bonds,              \* [Validators -> Nat]: current bond
    bonds,              \* [Validators -> Nat]: slashable stake (bond + quarantined stake)
    activeValidators,   \* SUBSET Validators: not-yet-slashed
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
    \* wallet. It was:
    \* coopVaultBalance,   \* Nat: forfeited stake destination
    computeWalletBalance, \* Nat: the compute wallet, the forfeited stake destination
    slashedSet,         \* SUBSET Validators

    \* DAG state:
    blocks,             \* [Validators -> [seq -> SUBSET BlockId]]
    invalidBlocks,      \* SUBSET BlockId
    equivocationRecords,\* SUBSET (Validators \X (0..MaxSeqNum))

    \* Pipeline state:
    pendingSlashDeploys,\* SUBSET BlockId: slash deploys queued by invalid hash
    rejectedSlashDeploys,
    recoveredSlashDeploys,
    noopSlashHashes,
    forkChoiceLatest    \* [Validators -> Nat]: latest seq considered by FC

\* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
\* wallet. It was:
\* vars == <<bonds, activeValidators, coopVaultBalance, slashedSet,
vars == <<bonds, activeValidators, computeWalletBalance, slashedSet,
          blocks, invalidBlocks, equivocationRecords,
          pendingSlashDeploys, rejectedSlashDeploys, recoveredSlashDeploys,
          noopSlashHashes,
          forkChoiceLatest>>

\* Block IDs are encoded as (validator, seqNum, blockNum) triples.
BlockId == Validators \X (1..MaxSeqNum) \X (1..2)

(****************************************************************************)
(* TypeOK                                                                   *)
(****************************************************************************)
TypeOK ==
    /\ bonds            \in [Validators -> Nat]
    /\ activeValidators \in SUBSET Validators
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
    \* wallet. It was:
    \* /\ coopVaultBalance \in Nat
    /\ computeWalletBalance \in Nat
    /\ slashedSet       \in SUBSET Validators
    /\ blocks           \in [Validators -> [1..MaxSeqNum -> SUBSET (1..2)]]
    /\ invalidBlocks    \in SUBSET BlockId
    /\ equivocationRecords \in SUBSET (Validators \X (0..MaxSeqNum))
    /\ pendingSlashDeploys \in SUBSET BlockId
    /\ rejectedSlashDeploys \in SUBSET BlockId
    /\ recoveredSlashDeploys \in SUBSET BlockId
    /\ noopSlashHashes \in SUBSET BlockId
    /\ forkChoiceLatest \in [Validators -> Nat]

(****************************************************************************)
(* Init                                                                     *)
(****************************************************************************)
Init ==
    /\ bonds            = InitialBonds
    /\ activeValidators = {v \in Validators : InitialBonds[v] > 0}
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
    \* wallet. It was:
    \* /\ coopVaultBalance = 0
    /\ computeWalletBalance = 0
    /\ slashedSet       = {}
    /\ blocks           = [v \in Validators |->
                              [s \in 1..MaxSeqNum |-> {}]]
    /\ invalidBlocks    = {}
    /\ equivocationRecords = {}
    /\ pendingSlashDeploys = {}
    /\ rejectedSlashDeploys = {}
    /\ recoveredSlashDeploys = {}
    /\ noopSlashHashes = {}
    /\ forkChoiceLatest = [v \in Validators |-> 0]

(****************************************************************************)
(* Action: validator v signs an honest block at seq s, num 1.               *)
(****************************************************************************)
SignHonest(v, s) ==
    /\ v \in activeValidators
    /\ s \in 1..MaxSeqNum
    /\ blocks[v][s] = {}
    /\ blocks' = [blocks EXCEPT ![v] = [@ EXCEPT ![s] = {1}]]
    /\ forkChoiceLatest' = [forkChoiceLatest EXCEPT ![v] = s]
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
    \* wallet. It was:
    \* /\ UNCHANGED <<bonds, activeValidators, coopVaultBalance, slashedSet,
    /\ UNCHANGED <<bonds, activeValidators, computeWalletBalance, slashedSet,
                    invalidBlocks, equivocationRecords, pendingSlashDeploys,
                    rejectedSlashDeploys, recoveredSlashDeploys, noopSlashHashes>>

(****************************************************************************)
(* Action: validator v equivocates by signing a SECOND block at seq s.      *)
(****************************************************************************)
SignEquivocating(v, s) ==
    /\ v \in activeValidators
    /\ s \in 1..MaxSeqNum
    /\ blocks[v][s] = {1}
    /\ blocks' = [blocks EXCEPT ![v] = [@ EXCEPT ![s] = {1, 2}]]
    /\ invalidBlocks' = invalidBlocks \cup {<<v, s, 2>>}
    /\ equivocationRecords' = equivocationRecords \cup {<<v, s - 1>>}
    /\ pendingSlashDeploys' = pendingSlashDeploys \cup {<<v, s, 2>>}
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
    \* wallet. It was:
    \* /\ UNCHANGED <<bonds, activeValidators, coopVaultBalance, slashedSet,
    /\ UNCHANGED <<bonds, activeValidators, computeWalletBalance, slashedSet,
                    rejectedSlashDeploys, recoveredSlashDeploys, noopSlashHashes, forkChoiceLatest>>

(****************************************************************************)
(* Action: a merge rejects a slash branch carrying invalid block h.         *)
(****************************************************************************)
ObserveRejectedSlash(h) ==
    /\ h \in invalidBlocks
    /\ h \notin rejectedSlashDeploys
    /\ rejectedSlashDeploys' = rejectedSlashDeploys \cup {h}
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
    \* wallet. It was:
    \* /\ UNCHANGED <<bonds, activeValidators, coopVaultBalance, slashedSet,
    /\ UNCHANGED <<bonds, activeValidators, computeWalletBalance, slashedSet,
                    blocks, invalidBlocks, equivocationRecords,
                    pendingSlashDeploys, recoveredSlashDeploys, noopSlashHashes, forkChoiceLatest>>

RecoverRejectedSlash(h) ==
    /\ h \in rejectedSlashDeploys
    /\ h \in invalidBlocks
    /\ h \notin recoveredSlashDeploys
    /\ recoveredSlashDeploys' = recoveredSlashDeploys \cup {h}
    /\ pendingSlashDeploys' =
        IF h \in pendingSlashDeploys \/ h[1] \in slashedSet
        THEN pendingSlashDeploys
        ELSE pendingSlashDeploys \cup {h}
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
    \* wallet. It was:
    \* /\ UNCHANGED <<bonds, activeValidators, coopVaultBalance, slashedSet,
    /\ UNCHANGED <<bonds, activeValidators, computeWalletBalance, slashedSet,
                    blocks, invalidBlocks, equivocationRecords,
                    rejectedSlashDeploys, noopSlashHashes, forkChoiceLatest>>

SlashSeedInput(proposer, seq, h) ==
    <<proposer, seq, h>>

(****************************************************************************)
(* Action: an honest proposer issues a SlashDeploy against invalid block h. *)
(* A duplicate slash against a zero-bond offender succeeds as a no-op.       *)
(****************************************************************************)
ExecuteSlash(h) ==
    /\ h \in pendingSlashDeploys
    /\ LET o == h[1]
       IN IF bonds[o] > 0
          THEN
            \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): valBond is
            \* the offender's self-bond plus its stake in quarantine (see bonds). It was:
            \* LET valBond == bonds[o]
            LET valBond == bonds[o]  \* self-bond + quarantined stake
            IN  /\ bonds' = [bonds EXCEPT ![o] = 0]
                /\ activeValidators' = activeValidators \ {o}
                \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
                \* wallet. It was:
                \* /\ coopVaultBalance' = coopVaultBalance + valBond
                /\ computeWalletBalance' = computeWalletBalance + valBond
                /\ slashedSet' = slashedSet \cup {o}
                /\ pendingSlashDeploys' =
                    {d \in pendingSlashDeploys : d[1] # o}
                /\ forkChoiceLatest' = [forkChoiceLatest EXCEPT ![o] = 0]
                /\ noopSlashHashes' = noopSlashHashes
          ELSE
            /\ bonds' = bonds
            /\ activeValidators' = activeValidators
            \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
            \* wallet. It was:
            \* /\ coopVaultBalance' = coopVaultBalance
            /\ computeWalletBalance' = computeWalletBalance
            /\ slashedSet' = slashedSet
            /\ pendingSlashDeploys' = pendingSlashDeploys \ {h}
            /\ forkChoiceLatest' = forkChoiceLatest
            /\ noopSlashHashes' = noopSlashHashes \cup {h}
    /\ UNCHANGED <<blocks, invalidBlocks, equivocationRecords,
                    rejectedSlashDeploys, recoveredSlashDeploys>>

(****************************************************************************)
(* Next                                                                     *)
(****************************************************************************)
Next ==
    \/ \E v \in Validators, s \in 1..MaxSeqNum : SignHonest(v, s)
    \/ \E v \in Validators, s \in 1..MaxSeqNum : SignEquivocating(v, s)
    \/ \E h \in BlockId                         : ObserveRejectedSlash(h)
    \/ \E h \in BlockId                         : RecoverRejectedSlash(h)
    \/ \E h \in BlockId                         : ExecuteSlash(h)

Spec == Init /\ [][Next]_vars /\ WF_vars(\E h \in BlockId : ExecuteSlash(h))

(****************************************************************************)
(* Invariants                                                               *)
(****************************************************************************)

\* T-7: After slash, bond is zero.
Inv_BondsZeroAfterSlash ==
    \A v \in slashedSet : bonds[v] = 0

\* Recursive sum operator over a set, weighted by InitialBonds.
RECURSIVE SumInitialBonds(_)
SumInitialBonds(S) ==
    IF S = {} THEN 0
    ELSE LET v == CHOOSE x \in S : TRUE
         IN  InitialBonds[v] + SumInitialBonds(S \ {v})

\* Recursive sum operator over a set, weighted by current bonds.
RECURSIVE SumBonds(_)
SumBonds(S) ==
    IF S = {} THEN 0
    ELSE LET v == CHOOSE x \in S : TRUE
         IN  bonds[v] + SumBonds(S \ {v})

\* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
\* wallet. It was:
\* \* T-8: Coop vault gains exactly the sum of pre-slash bonds of slashed validators.
\* T-8: compute wallet gains exactly the sum of pre-slash bonds of slashed validators.
\* (Equivalent to T-8 from the verification doc.)
\* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
\* wallet. It was:
\* Inv_ForfeitedToCoopVault ==
Inv_ForfeitedToComputeWallet ==
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
    \* wallet. It was:
    \* coopVaultBalance = SumInitialBonds(slashedSet)
    computeWalletBalance = SumInitialBonds(slashedSet)

\* T-10: Slashed validators are excluded from fork choice.
Inv_SlashedExcludedFromFC ==
    \A v \in slashedSet : forkChoiceLatest[v] = 0

\* Slashed implies removed from active.
Inv_SlashedRemoved ==
    \A v \in slashedSet : v \notin activeValidators

\* Bonds are non-negative.
Inv_BondsNonNegative ==
    \A v \in Validators : bonds[v] >= 0

\* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
\* wallet. It was:
\* \* Total stake conservation: bonds remaining + Coop vault = total initial stake.
\* Total stake conservation: bonds remaining + compute wallet = total initial stake.
Inv_StakeConservation ==
    \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
    \* wallet. It was:
    \* SumBonds(Validators) + coopVaultBalance = SumInitialBonds(Validators)
    SumBonds(Validators) + computeWalletBalance = SumInitialBonds(Validators)

Inv_PendingSlashHasEvidence ==
    pendingSlashDeploys \subseteq invalidBlocks

Inv_RecoveredSlashHasEvidence ==
    recoveredSlashDeploys \subseteq invalidBlocks

Inv_RecoveredSlashCovered ==
    \A h \in recoveredSlashDeploys :
        h \in pendingSlashDeploys \/ h[1] \in slashedSet

Inv_ZeroBondSlashNoTransfer ==
    \A h \in noopSlashHashes :
        /\ bonds[h[1]] = 0
        /\ h \notin pendingSlashDeploys
        \* Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the compute
        \* wallet. It was:
        \* /\ coopVaultBalance = SumInitialBonds(slashedSet)
        /\ computeWalletBalance = SumInitialBonds(slashedSet)

Inv_SlashSeedInputInjectiveByHash ==
    \A p \in Validators :
      \A s \in 1..MaxSeqNum :
        \A h1 \in BlockId :
          \A h2 \in BlockId :
            SlashSeedInput(p, s, h1) = SlashSeedInput(p, s, h2) => h1 = h2

(****************************************************************************)
(* Liveness: every detected equivocation eventually triggers slash.          *)
(****************************************************************************)
Live_SlashedEventually ==
    \A h \in BlockId :
        h \in pendingSlashDeploys ~> h[1] \in slashedSet

============================================================================
