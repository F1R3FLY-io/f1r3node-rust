---------------------- MODULE ResidueRestoreRegistration ----------------------
(***************************************************************************)
(* R-1 (lane R1D, the ca-canary merge of 2026-11-28): a peek restores the  *)
(* datum that it read, and the restoration registers the introduction      *)
(* authority of that datum again. The introduction registry               *)
(* (accounting/mod.rs, register_introduction) accepts a second             *)
(* registration of one identity only with an equal canonical authority.    *)
(* Canonical equality compares the identity, the signer, the price, the    *)
(* caller and the firing limit of each region (authority.rs, RegionTerms). *)
(*                                                                         *)
(* SystemResidueAuthority.tla and SystemResidueSeal.v abstract a region to *)
(* its lane, so they cannot see a difference in the firing limit. This     *)
(* model keeps the region terms that the registry compares.                *)
(*                                                                         *)
(* One run of payer P with the signed phloLimit SignedLimit. A system      *)
(* body sends a datum of entropy e: the send registers the region that     *)
(* the run opens (owner_funding.rs, opened_region) and stores the residue  *)
(* of that region (residue.rs, system_residue_authority_with_caller). An   *)
(* older datum of an earlier deployment waits on the same channel. A peek  *)
(* reads one datum, in an order that the racing evaluation (DR-132)        *)
(* chooses, and restores it (reduce.rs, produce_peeks): the restoration    *)
(* registers the resolved seal (reduce.rs, seal_introduction_authority;    *)
(* residue.rs, resolve_system_residue).                                    *)
(*                                                                         *)
(* Mode selects the code:                                                  *)
(*   "Code"        the merge tree: the opened region carries the signed    *)
(*                 phloLimit (DR-140 item 4, F:365), and the resolution    *)
(*                 rebuilds the payer region without a limit               *)
(*                 (priced_cost_region). Refutes RestoreKeepsTheSendAuthority.*)
(*   "Fixed"       the proposal: the resolution gives the payer region the *)
(*                 signed phloLimit of the running deployment.             *)
(*   "PreDR140"    the branch before DR-140 item 4: no region carries a    *)
(*                 limit. The control shows that the join made the defect. *)
(*   "ReducerLimit" a wrong fix: the resolution takes the limit of the     *)
(*                 reducer that restores, which in an owner body is the    *)
(*                 owner's limit. Refutes RestoreKeepsTheSendAuthority.    *)
(*                                                                         *)
(* Registered by the ca-canary merge of 2026-11-28 (DR-139; lane K3, task  *)
(* 4). Lane R1D applied the fix to the live tree at 10:03 UTC. Mode        *)
(* "Fixed" is the live code. Mode "Code" is the code before R-1, which the *)
(* "It was:" lines keep (residue.rs:246 and reduce.rs:2360-2362).          *)
(*                                                                         *)
(* Bound to (the live tree at 2026-11-28 17:42 UTC;                        *)
(* rholang/src/rust/interpreter/):                                         *)
(*                                                                         *)
(* - accounting/authority/residue.rs: ResidueContext (:44-57; the field    *)
(*   firing_limit at :56), ResidueContext::with_firing_limit (:100-103),   *)
(*   system_residue_region (:133-161; a Unit region carries no limit),     *)
(*   system_residue_authority_with_caller (:184-209) and                   *)
(*   resolve_system_residue (:230-256; the resolved payer region takes the *)
(*   limit of the context at :248).                                        *)
(*                                                                         *)
(* - reduce.rs: seal_introduction_authority (:2347-2373; the residue       *)
(*   context takes the signed phloLimit of the budget at :2366) and        *)
(*   produce_peeks (:2375-2444).                                           *)
(*                                                                         *)
(* - accounting/mod.rs: register_introduction (:757-799; an equal record   *)
(*   is accepted at :783, and any other record is EventIdentityConflict at *)
(*   :787).                                                                *)
(*                                                                         *)
(* - accounting/owner_funding.rs: opened_region (:2760-2802; the region    *)
(*   takes the implicit limit at :2800) and implicit_firing_limit          *)
(*   (:2807-2812; in a system body, the signed phloLimit).                 *)
(*                                                                         *)
(* - accounting/authority.rs: RegionTerms (:720-727; the field             *)
(*   firing_limit at :726), the terms that two regions of one identity     *)
(*   must share.                                                           *)
(*                                                                         *)
(* - accounting/firing.rs: RuntimeBudget::signed_firing_limit              *)
(*   (:1163-1165).                                                         *)
(*                                                                         *)
(* Tests (accounting/native_runtime/tests/residue_restore.rs):             *)
(*                                                                         *)
(* a_peek_in_a_system_body_restores_a_datum_of_its_run_without_a_conflict  *)
(* (:141; RestoreKeepsTheSendAuthority under Mode "Fixed"), the controls   *)
(* a_receive_in_a_system_body_restores_nothing_and_has_no_conflict (:159)  *)
(* and a_peek_in_a_stored_deployment_body_restores_without_a_conflict      *)
(* (:177), and the_replay_of_a_peek_in_a_system_body_agrees_with_play      *)
(* (:197). accounting/authority/residue/tests.rs                           *)
(* residue_resolves_to_the_opened_region_with_the_signed_limit (:91) binds *)
(* InDeployResolutionIsTheOpenedRegion and OlderResidueNeverResolves.      *)
(*                                                                         *)
(* Site analysis (lane R1D, part 2, section 2): no other residue site      *)
(* reaches a reader of the missing limit, so the code there stays as it    *)
(* is, and this model is final. The code side of that analysis is two      *)
(* guard tests in residue_restore.rs, not an invariant of this model:      *)
(* resolved_payer_regions_of_comms_reach_no_firing_limit_reader (:496;     *)
(* sites S1 and S4) and                                                    *)
(* resolved_payer_regions_of_owner_comms_reach_no_firing_limit_reader      *)
(* (:503; sites S2 and S5).                                                *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS Mode, SignedLimit, OwnerLimit, NoLimit, NoRecord

ASSUME Mode \in {"Code", "Fixed", "PreDR140", "ReducerLimit"}
ASSUME SignedLimit # NoLimit /\ OwnerLimit # NoLimit /\ SignedLimit # OwnerLimit

Payer == "payer"
ThisDeploy == 2
OlderDeploy == 1
InRun == "inRun"
Older == "older"
Data == {InRun, Older}

(* A region: identity (payer and entropy, or residue), signer, limit. The *)
(* price and the caller are equal on every path of this model, so they    *)
(* are left out.                                                          *)
Region(id, signer, limit) == [id |-> id, signer |-> signer, limit |-> limit]
PayerId(entropy) == <<"payer", entropy>>
ResidueId(d, entropy) == <<"residue", d, entropy>>

(* opened_region in a system body: the payer of the run, the implicit     *)
(* limit of the run (owner_funding.rs, implicit_firing_limit; a system     *)
(* body has no owner).                                                     *)
Opened(entropy) ==
  Region(PayerId(entropy), Payer, IF Mode = "PreDR140" THEN NoLimit ELSE SignedLimit)

(* system_residue_region: a Unit region bound to the deployment and to the *)
(* payer region; it carries no limit (DR-140 item 1).                      *)
Residue(d, entropy) == Region(ResidueId(d, entropy), "unit", NoLimit)

(* The limit that the resolution gives the payer region, for a restore     *)
(* that runs in a body with owner limit ctxLimit (NoLimit outside an owner *)
(* body).                                                                  *)
ResolvedLimit(ctxLimit) ==
  CASE Mode = "Code" -> NoLimit
    [] Mode = "PreDR140" -> NoLimit
    [] Mode = "Fixed" -> SignedLimit
    [] Mode = "ReducerLimit" -> IF ctxLimit = NoLimit THEN SignedLimit ELSE ctxLimit

(* resolve_system_residue in deployment ThisDeploy of Payer. *)
Resolve(seal, entropy, ctxLimit) ==
  IF seal.id = ResidueId(ThisDeploy, entropy)
  THEN Region(PayerId(entropy), Payer, ResolvedLimit(ctxLimit))
  ELSE seal

(* The datum entropies: the in-run datum and the older datum. *)
Entropy(datum) == IF datum = InRun THEN 20 ELSE 10
StoredSeal(datum) ==
  IF datum = InRun THEN Residue(ThisDeploy, Entropy(datum)) ELSE Residue(OlderDeploy, Entropy(datum))

VARIABLES registry, sent, peeked, conflict

vars == <<registry, sent, peeked, conflict>>

(* NoRecord, NoLimit and the two limits are model values, so TLC compares *)
(* them with any value.                                                    *)
Identities == {Entropy(d) : d \in Data}

TypeOK ==
  /\ registry \in [Identities -> {NoRecord} \cup
                    {Region(PayerId(e), Payer, l) : e \in Identities,
                                                   l \in {NoLimit, SignedLimit, OwnerLimit}}
                    \cup {StoredSeal(d) : d \in Data}]
  /\ sent \in BOOLEAN
  /\ peeked \in BOOLEAN
  /\ conflict \in BOOLEAN

(* register_introduction: insert, accept an equal record, else conflict. *)
Register(identity, authority) ==
  IF registry[identity] = NoRecord
  THEN /\ registry' = [registry EXCEPT ![identity] = authority]
       /\ UNCHANGED conflict
  ELSE /\ UNCHANGED registry
       /\ conflict' = (conflict \/ registry[identity] # authority)

Init ==
  /\ registry = [i \in Identities |-> NoRecord]
  /\ sent = FALSE
  /\ peeked = FALSE
  /\ conflict = FALSE

(* The system body sends the in-run datum (reduce.rs, eval_send). *)
SystemSend ==
  /\ ~sent
  /\ sent' = TRUE
  /\ Register(Entropy(InRun), Opened(Entropy(InRun)))
  /\ UNCHANGED peeked

(* The peek reads a datum that waits and restores it. It runs in a system *)
(* body or in an owner body (ctxLimit = OwnerLimit).                      *)
PeekAndRestore(datum, ctxLimit) ==
  /\ ~peeked
  /\ datum = InRun => sent
  /\ peeked' = TRUE
  /\ Register(Entropy(datum), Resolve(StoredSeal(datum), Entropy(datum), ctxLimit))
  /\ UNCHANGED sent

Next ==
  \/ SystemSend
  \/ \E datum \in Data, ctxLimit \in {NoLimit, OwnerLimit} : PeekAndRestore(datum, ctxLimit)

Spec == Init /\ [][Next]_vars

(* A restoration registers the authority of the send of its datum, so an   *)
(* honest run never meets a registry conflict.                             *)
RestoreKeepsTheSendAuthority == ~conflict

(* The in-run residue resolves to the region that the run opened (the      *)
(* full-region form of SystemResidueSeal.in_deploy_resolution_returns_the_ *)
(* payer_region), in a system body and in an owner body.                   *)
InDeployResolutionIsTheOpenedRegion ==
  \A ctxLimit \in {NoLimit, OwnerLimit} :
    Resolve(Residue(ThisDeploy, Entropy(InRun)), Entropy(InRun), ctxLimit) = Opened(Entropy(InRun))

(* Residue of an earlier deployment never resolves (WriterIndependentCost). *)
OlderResidueNeverResolves ==
  \A ctxLimit \in {NoLimit, OwnerLimit} :
    Resolve(StoredSeal(Older), Entropy(Older), ctxLimit) = StoredSeal(Older)

(* Witness of the order dependence: a run whose peek reads the older datum *)
(* completes without a conflict. TLC reports this "invariant" violated,    *)
(* with the trace of such a run.                                           *)
NoCleanCompletedPeek == ~(peeked /\ sent /\ ~conflict)
================================================================================
