(* R-1 (lane R1D, the ca-canary merge of 2026-11-28): the full-region form of
   SystemResidueSeal.in_deploy_resolution_returns_the_payer_region, with the
   firing limit that DR-140 item 4 puts on the region that a deployment opens.

   SystemResidueSeal.v models a region as an identity and a signer. The
   introduction registry (accounting/mod.rs, register_introduction) compares
   canonical regions, and a canonical region also carries a price, a caller
   and a firing limit (authority.rs, RegionTerms). The send of a system body
   registers the region that the deployment opens, with the signed phloLimit
   of the deployment (owner_funding.rs, opened_region and
   implicit_firing_limit; a system body has no owner). A peek that restores
   the datum registers the resolved residue of that region (reduce.rs,
   produce_peeks and seal_introduction_authority; residue.rs,
   resolve_system_residue). The price and the caller are equal on both paths,
   so this model leaves them out.

   Results:
   - code_resolution_drops_every_limit: in the merge tree, the in-deploy
     residue of an opened region with a limit does not resolve to that region.
   - code_restore_conflicts: so the registry refuses the restoration.
   - fixed_resolution_returns_the_opened_region: with the signed limit of the
     deployment in the residue context, the round trip holds for every payer,
     deployment, entropy and limit.
   - fixed_restore_is_idempotent: so the registry accepts the restoration.
   - pre_dr140_round_trip: with no limits (the branch before DR-140 item 4)
     the round trip holds, so the join of the two changes made the defect.
   - the_fix_changes_no_lane and fixed_foreign_residue_never_resolves: the fix
     keeps the lane results of SystemResidueSeal.v.
   - reducer_limit_restore_conflicts: a wrong fix that takes the limit of the
     restoring reducer (the owner's limit in an owner body) conflicts.

   Registered by the ca-canary merge of 2026-11-28 (DR-139; lane K3, task 4).
   The TLA+ model is ResidueRestoreRegistration.tla. Lane R1D applied the fix
   to the live tree at 10:03 UTC: resolve_fixed is the live code, and
   resolve_code is the code before R-1 (the "It was:" lines at residue.rs:246
   and reduce.rs:2360-2362). Bound to (the live tree at 2026-11-28 17:42 UTC;
   rholang/src/rust/interpreter/): accounting/authority/residue.rs
   ResidueContext::with_firing_limit (:100-103), system_residue_region
   (:133-161) and resolve_system_residue (:230-256; the limit at :248);
   reduce.rs seal_introduction_authority (:2347-2373; the limit at :2366);
   accounting/mod.rs register_introduction (:757-799; an equal record at :783,
   EventIdentityConflict at :787); accounting/owner_funding.rs opened_region
   (:2760-2802; the limit at :2800) and implicit_firing_limit (:2807-2812);
   accounting/authority.rs RegionTerms (:720-727; the field firing_limit at
   :726). Tests: native_runtime/tests/residue_restore.rs (:141, :159, :177,
   :197) and authority/residue/tests.rs
   residue_resolves_to_the_opened_region_with_the_signed_limit (:91). Lane
   R1D's part 2 found no other residue site that reaches a reader of the
   missing limit; the guard tests
   resolved_payer_regions_of_comms_reach_no_firing_limit_reader (:496) and
   resolved_payer_regions_of_owner_comms_reach_no_firing_limit_reader (:503)
   are the code side of that analysis, not results of this theory.

   No axiom, parameter or admission is used. *)

From Stdlib Require Import Arith.PeanoNat.

Inductive sig := Unit | Ground (key : nat).

Inductive region_id :=
| PayerId (s : sig) (entropy : nat)
| ResidueId (deploy : nat) (payer : region_id).

(* A region with its firing limit; [None] is no limit. *)
Record region := { rid : region_id; rsig : sig; rlimit : option nat }.

Definition sig_eq_dec (a b : sig) : {a = b} + {a <> b}.
Proof. decide equality; apply Nat.eq_dec. Qed.

Definition region_id_eq_dec (a b : region_id) : {a = b} + {a <> b}.
Proof. decide equality; try apply Nat.eq_dec; apply sig_eq_dec. Qed.

Definition limit_eq_dec (a b : option nat) : {a = b} + {a <> b}.
Proof. decide equality; apply Nat.eq_dec. Qed.

Definition region_eq_dec (a b : region) : {a = b} + {a <> b}.
Proof.
  decide equality; first [apply limit_eq_dec | apply sig_eq_dec | apply region_id_eq_dec].
Qed.

(* opened_region in a system body: the payer region of entropy [e] with the
   implicit limit [l] of the run, the signed phloLimit of the deployment. *)
Definition opened (p : sig) (e : nat) (l : option nat) : region :=
  {| rid := PayerId p e; rsig := p; rlimit := l |}.

(* system_residue_region: a Unit payer keeps its region; any other region
   becomes a Unit region bound to the deployment, with no limit (DR-140
   item 1). *)
Definition residue (d : nat) (r : region) : region :=
  match rsig r with
  | Unit => r
  | Ground _ => {| rid := ResidueId d (rid r); rsig := Unit; rlimit := None |}
  end.

(* resolve_system_residue in the deployment [d] of payer [p], for an item of
   entropy [e], giving the payer region the limit [rl]. *)
Definition resolve_with (rl : option nat) (p : sig) (d e : nat) (r : region) : region :=
  match p, rsig r with
  | Ground _, Unit =>
      if region_id_eq_dec (rid r) (ResidueId d (PayerId p e))
      then {| rid := PayerId p e; rsig := p; rlimit := rl |}
      else r
  | _, _ => r
  end.

(* The merge tree: priced_cost_region gives the payer region no limit. *)
Definition resolve_code : sig -> nat -> nat -> region -> region := resolve_with None.

(* The proposal: the residue context carries the signed limit [l] of the
   running deployment. *)
Definition resolve_fixed (l : option nat) : sig -> nat -> nat -> region -> region :=
  resolve_with l.

(* register_introduction for one identity that holds [existing]. *)
Inductive outcome := Inserted | Idempotent | Conflict.

Definition register (existing : option region) (a : region) : outcome :=
  match existing with
  | None => Inserted
  | Some r => if region_eq_dec r a then Idempotent else Conflict
  end.

(* The send registers the opened region; the restoration then registers the
   resolution of the stored residue for the same identity. *)
Definition restore_outcome (resolve : sig -> nat -> nat -> region -> region)
    (p : sig) (d e : nat) (l : option nat) : outcome :=
  register (Some (opened p e l)) (resolve p d e (residue d (opened p e l))).

Lemma resolve_in_deploy :
  forall rl k d e l,
    resolve_with rl (Ground k) d e (residue d (opened (Ground k) e l))
    = {| rid := PayerId (Ground k) e; rsig := Ground k; rlimit := rl |}.
Proof.
  intros rl k d e l. unfold resolve_with, residue, opened; simpl.
  destruct (region_id_eq_dec _ _) as [_ | Hne].
  - reflexivity.
  - exfalso; apply Hne; reflexivity.
Qed.

Theorem code_resolution_drops_every_limit :
  forall k d e n,
    resolve_code (Ground k) d e (residue d (opened (Ground k) e (Some n)))
    <> opened (Ground k) e (Some n).
Proof.
  intros k d e n. unfold resolve_code. rewrite resolve_in_deploy.
  unfold opened. discriminate.
Qed.

Theorem code_restore_conflicts :
  forall k d e n, restore_outcome resolve_code (Ground k) d e (Some n) = Conflict.
Proof.
  intros k d e n. cbv beta iota delta [restore_outcome register].
  destruct (region_eq_dec _ _) as [Heq | _].
  - exfalso. apply (code_resolution_drops_every_limit k d e n). symmetry. exact Heq.
  - reflexivity.
Qed.

Theorem fixed_resolution_returns_the_opened_region :
  forall k d e l,
    resolve_fixed l (Ground k) d e (residue d (opened (Ground k) e l))
    = opened (Ground k) e l.
Proof.
  intros k d e l. unfold resolve_fixed. rewrite resolve_in_deploy. reflexivity.
Qed.

Theorem fixed_restore_is_idempotent :
  forall k d e l, restore_outcome (resolve_fixed l) (Ground k) d e l = Idempotent.
Proof.
  intros k d e l. cbv beta iota delta [restore_outcome register].
  rewrite fixed_resolution_returns_the_opened_region.
  destruct (region_eq_dec _ _) as [_ | Hne].
  - reflexivity.
  - exfalso; apply Hne; reflexivity.
Qed.

Theorem pre_dr140_round_trip :
  forall k d e,
    resolve_code (Ground k) d e (residue d (opened (Ground k) e None))
    = opened (Ground k) e None.
Proof. intros k d e. exact (fixed_resolution_returns_the_opened_region k d e None). Qed.

(* The lane that a region charges. A Unit region has no demand. *)
Definition lane (r : region) : option sig :=
  match rsig r with
  | Unit => None
  | Ground _ => Some (rsig r)
  end.

Theorem the_fix_changes_no_lane :
  forall l p d e r, lane (resolve_fixed l p d e r) = lane (resolve_code p d e r).
Proof.
  intros l p d e r. unfold resolve_fixed, resolve_code, resolve_with.
  destruct p as [| kp]; destruct (rsig r) as [| kr]; try reflexivity.
  destruct (region_id_eq_dec (rid r) (ResidueId d (PayerId (Ground kp) e))); reflexivity.
Qed.

Theorem fixed_foreign_residue_never_resolves :
  forall l k d e k0 d0 e0,
    d0 <> d \/ k0 <> k \/ e0 <> e ->
    resolve_fixed l (Ground k) d e (residue d0 (opened (Ground k0) e0 l))
    = residue d0 (opened (Ground k0) e0 l).
Proof.
  intros l k d e k0 d0 e0 Hdiff. unfold resolve_fixed, resolve_with, residue, opened; simpl.
  destruct (region_id_eq_dec (ResidueId d0 (PayerId (Ground k0) e0))
                             (ResidueId d (PayerId (Ground k) e))) as [Heq | _].
  - exfalso. destruct Hdiff as [H | [H | H]]; congruence.
  - reflexivity.
Qed.

Theorem reducer_limit_restore_conflicts :
  forall k d e n m,
    n <> m ->
    register (Some (opened (Ground k) e (Some n)))
             (resolve_with (Some m) (Ground k) d e
                (residue d (opened (Ground k) e (Some n))))
    = Conflict.
Proof.
  intros k d e n m Hnm. rewrite resolve_in_deploy. cbv beta iota delta [register opened].
  destruct (region_eq_dec _ _) as [Heq | _].
  - exfalso. apply Hnm. congruence.
  - reflexivity.
Qed.

Print Assumptions code_restore_conflicts.
Print Assumptions fixed_restore_is_idempotent.
Print Assumptions fixed_resolution_returns_the_opened_region.
Print Assumptions pre_dr140_round_trip.
Print Assumptions the_fix_changes_no_lane.
Print Assumptions fixed_foreign_residue_never_resolves.
Print Assumptions reducer_limit_restore_conflicts.
