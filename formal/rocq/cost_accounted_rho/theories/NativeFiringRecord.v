(** * Step 6 of DR-140 and its record

    Added by the ca-canary merge of 2026-11-25 (DR-140; section 6.3 of
    revision 2 of the recording-format design, with the changes R3-4 and R3-8
    of its third review). The TLA+ model is NativeFiringRecord.tla. *)

From Stdlib Require Import Lists.List Bool.Bool Arith.PeanoNat Lia Sorting.Permutation.
Import ListNotations.

(** ** The scope of a firing

    [firing_step] is the step of FiringScope::owner_charge (firing.rs:611-649).
    Exhaustion is sticky. A charge that a non-holder pays exhausts the firing,
    and so does a usage above the bound or a draw above the hold. The model
    has one holder: [charge_holder] tells whether the holder pays the charge. *)

Record charge := {
  charge_holder : bool;
  charge_usage : nat;
  charge_draw : nat
}.

Record scope_state := {
  scope_exhausted : bool;
  scope_used : nat;
  scope_drawn : nat
}.

Definition scope_init := {| scope_exhausted := false; scope_used := 0; scope_drawn := 0 |}.

Definition firing_step (bound hold : nat) (state : scope_state) (c : charge) : scope_state :=
  if scope_exhausted state then state
  else if charge_holder c then
    {| scope_exhausted := (bound <? scope_used state + charge_usage c)
                          || (hold <? scope_drawn state + charge_draw c);
       scope_used := scope_used state + charge_usage c;
       scope_drawn := scope_drawn state + charge_draw c |}
  else {| scope_exhausted := true;
          scope_used := scope_used state;
          scope_drawn := scope_drawn state |}.

Definition scope_run bound hold state charges := fold_left (firing_step bound hold) charges state.

Fixpoint usage_sum (charges : list charge) : nat :=
  match charges with
  | [] => 0
  | c :: rest => charge_usage c + usage_sum rest
  end.

Fixpoint draw_sum (charges : list charge) : nat :=
  match charges with
  | [] => 0
  | c :: rest => charge_draw c + draw_sum rest
  end.

Fixpoint has_non_holder (charges : list charge) : bool :=
  match charges with
  | [] => false
  | c :: rest => negb (charge_holder c) || has_non_holder rest
  end.

Definition exceeds bound hold state charges :=
  has_non_holder charges = true
  \/ bound < scope_used state + usage_sum charges
  \/ hold < scope_drawn state + draw_sum charges.

Lemma scope_run_exhausted_stays : forall bound hold charges state,
  scope_exhausted state = true -> scope_run bound hold state charges = state.
Proof.
  intros bound hold charges. unfold scope_run.
  induction charges as [|c rest IH]; intros state exhausted; cbn [fold_left].
  - reflexivity.
  - assert (step : firing_step bound hold state c = state).
    { unfold firing_step. rewrite exhausted. reflexivity. }
    rewrite step. apply IH. exact exhausted.
Qed.

Lemma scope_run_exhausted_iff : forall bound hold charges state,
  scope_exhausted state = false ->
  scope_used state <= bound ->
  scope_drawn state <= hold ->
  (scope_exhausted (scope_run bound hold state charges) = true
   <-> exceeds bound hold state charges).
Proof.
  intros bound hold charges.
  induction charges as [|c rest IH]; intros state fresh used_le drawn_le.
  - unfold scope_run, exceeds. cbn [fold_left has_non_holder usage_sum draw_sum].
    rewrite fresh. split.
    + intros H. discriminate H.
    + intros [H | [H | H]]; [discriminate H | lia | lia].
  - destruct (charge_holder c) eqn:holder.
    + destruct ((bound <? scope_used state + charge_usage c)
                || (hold <? scope_drawn state + charge_draw c)) eqn:over.
      * assert (step_exhausted : scope_exhausted (firing_step bound hold state c) = true).
        { unfold firing_step. rewrite fresh, holder. exact over. }
        pose proof (scope_run_exhausted_stays bound hold rest _ step_exhausted) as stays.
        unfold scope_run in stays |- *. cbn [fold_left]. rewrite stays, step_exhausted.
        split; [intros _ | intros _; reflexivity].
        unfold exceeds. right.
        apply orb_true_iff in over. destruct over as [over | over];
          apply Nat.ltb_lt in over; cbn [usage_sum draw_sum]; lia.
      * apply orb_false_iff in over. destruct over as [over_used over_drawn].
        apply Nat.ltb_ge in over_used. apply Nat.ltb_ge in over_drawn.
        assert (step : firing_step bound hold state c
                       = {| scope_exhausted := false;
                            scope_used := scope_used state + charge_usage c;
                            scope_drawn := scope_drawn state + charge_draw c |}).
        { unfold firing_step. rewrite fresh, holder.
          replace (bound <? scope_used state + charge_usage c) with false
            by (symmetry; apply Nat.ltb_ge; lia).
          replace (hold <? scope_drawn state + charge_draw c) with false
            by (symmetry; apply Nat.ltb_ge; lia).
          reflexivity. }
        unfold scope_run in IH |- *. cbn [fold_left]. rewrite step.
        rewrite (IH {| scope_exhausted := false;
                       scope_used := scope_used state + charge_usage c;
                       scope_drawn := scope_drawn state + charge_draw c |}
                    eq_refl over_used over_drawn).
        unfold exceeds. cbn [has_non_holder usage_sum draw_sum scope_used scope_drawn].
        rewrite holder. cbn [negb orb].
        split; intros [H | [H | H]]; [left; exact H | right; left; lia | right; right; lia
                                      | left; exact H | right; left; lia | right; right; lia].
    + assert (step_exhausted : scope_exhausted (firing_step bound hold state c) = true).
      { unfold firing_step. rewrite fresh, holder. reflexivity. }
      pose proof (scope_run_exhausted_stays bound hold rest _ step_exhausted) as stays.
      unfold scope_run in stays |- *. cbn [fold_left]. rewrite stays, step_exhausted.
      split; [intros _ | intros _; reflexivity].
      unfold exceeds. left. cbn [has_non_holder]. rewrite holder. reflexivity.
Qed.

Lemma usage_sum_permutation : forall l l', Permutation l l' -> usage_sum l = usage_sum l'.
Proof. intros l l' P. induction P; cbn [usage_sum]; lia. Qed.

Lemma draw_sum_permutation : forall l l', Permutation l l' -> draw_sum l = draw_sum l'.
Proof. intros l l' P. induction P; cbn [draw_sum]; lia. Qed.

Lemma has_non_holder_permutation : forall l l',
  Permutation l l' -> has_non_holder l = has_non_holder l'.
Proof.
  intros l l' P. induction P; cbn [has_non_holder].
  - reflexivity.
  - rewrite IHP. reflexivity.
  - destruct (charge_holder x), (charge_holder y); reflexivity.
  - rewrite IHP1. exact IHP2.
Qed.

(** The verdict of a firing does not depend on the order of its charges
    (revision 1 Point 1 (b)). *)
Theorem firing_verdict_order_free : forall bound hold charges charges',
  Permutation charges charges' ->
  scope_exhausted (scope_run bound hold scope_init charges)
  = scope_exhausted (scope_run bound hold scope_init charges').
Proof.
  intros bound hold charges charges' P.
  apply Bool.eq_iff_eq_true.
  assert (fresh : scope_exhausted scope_init = false) by reflexivity.
  assert (used0 : scope_used scope_init <= bound) by (cbn; lia).
  assert (drawn0 : scope_drawn scope_init <= hold) by (cbn; lia).
  pose proof (scope_run_exhausted_iff bound hold charges scope_init fresh used0 drawn0) as left_iff.
  pose proof (scope_run_exhausted_iff bound hold charges' scope_init fresh used0 drawn0) as right_iff.
  unfold exceeds in left_iff, right_iff.
  rewrite (has_non_holder_permutation _ _ P), (usage_sum_permutation _ _ P),
    (draw_sum_permutation _ _ P) in left_iff.
  tauto.
Qed.

Lemma scope_run_within_totals : forall bound hold charges state,
  scope_exhausted (scope_run bound hold state charges) = false ->
  scope_used (scope_run bound hold state charges) = scope_used state + usage_sum charges
  /\ scope_drawn (scope_run bound hold state charges) = scope_drawn state + draw_sum charges.
Proof.
  intros bound hold charges.
  induction charges as [|c rest IH]; intros state within.
  - unfold scope_run in *. cbn [fold_left usage_sum draw_sum] in *. lia.
  - unfold scope_run in IH, within |- *. cbn [fold_left usage_sum draw_sum] in within |- *.
    destruct (IH _ within) as [used_eq drawn_eq]. rewrite used_eq, drawn_eq.
    destruct (scope_exhausted (firing_step bound hold state c)) eqn:step_exhausted.
    + pose proof (scope_run_exhausted_stays bound hold rest _ step_exhausted) as stays.
      unfold scope_run in stays. rewrite stays, step_exhausted in within. discriminate within.
    + clear within. revert step_exhausted. unfold firing_step.
      destruct (scope_exhausted state) eqn:exhausted.
      * intros step_exhausted. rewrite exhausted in step_exhausted. discriminate step_exhausted.
      * destruct (charge_holder c); cbn [scope_used scope_drawn scope_exhausted];
          intros step_exhausted.
        -- lia.
        -- discriminate step_exhausted.
Qed.

(** The settlement: Within bills the pending draws from the hold; Exhausted
    bills the payer the bound at price 1. *)
Definition settlement bound (final : scope_state) : nat :=
  if scope_exhausted final then bound else scope_drawn final.

Theorem firing_settlement_order_free : forall bound hold charges charges',
  Permutation charges charges' ->
  settlement bound (scope_run bound hold scope_init charges)
  = settlement bound (scope_run bound hold scope_init charges').
Proof.
  intros bound hold charges charges' P. unfold settlement.
  pose proof (firing_verdict_order_free bound hold charges charges' P) as same.
  rewrite same.
  destruct (scope_exhausted (scope_run bound hold scope_init charges')) eqn:verdict'.
  - reflexivity.
  - assert (verdict : scope_exhausted (scope_run bound hold scope_init charges) = false)
      by (rewrite same; first [reflexivity | exact verdict']).
    destruct (scope_run_within_totals bound hold charges scope_init verdict) as [_ drawn].
    destruct (scope_run_within_totals bound hold charges' scope_init verdict') as [_ drawn'].
    rewrite drawn, drawn'. rewrite (draw_sum_permutation _ _ P). reflexivity.
Qed.

(** ** Charges inside a scope: the flag routes the fold (Point 1, S2, R3-4)

    Play's recorder calls [scope.charge] after the push for a granted attempt
    that owner purses pay while [firing::current()] is Some. The fold runs
    [firing_step] for a granted owner-paid attempt with the flag. Every other
    attempt folds as an attempt with no flag. *)

Record scoped_attempt := {
  scoped_in_scope : bool;
  scoped_flag : bool;
  scoped_granted : bool;
  scoped_owner_paid : bool;
  scoped_charge : charge
}.

Definition play_charges_scope (a : scoped_attempt) : bool :=
  scoped_in_scope a && scoped_granted a && scoped_owner_paid a.

Definition fold_charges_scope (a : scoped_attempt) : bool :=
  scoped_flag a && scoped_granted a && scoped_owner_paid a.

Fixpoint scope_trace (bound hold : nat) (charges_scope : scoped_attempt -> bool)
    (state : scope_state) (attempts : list scoped_attempt) : list (option bool) * scope_state :=
  match attempts with
  | [] => ([], state)
  | a :: rest =>
      if charges_scope a then
        let next := firing_step bound hold state (scoped_charge a) in
        let '(verdicts, final) := scope_trace bound hold charges_scope next rest in
        (Some (negb (scope_exhausted next)) :: verdicts, final)
      else
        let '(verdicts, final) := scope_trace bound hold charges_scope state rest in
        (None :: verdicts, final)
  end.

(** With the honest flags, the fold gives play's verdict for each attempt and
    play's end state, so the FiringVerdict and the settlement agree. *)
Theorem scope_flag_fold_equals_play : forall bound hold attempts state,
  Forall (fun a => scoped_flag a = scoped_in_scope a) attempts ->
  scope_trace bound hold fold_charges_scope state attempts
  = scope_trace bound hold play_charges_scope state attempts.
Proof.
  intros bound hold attempts.
  induction attempts as [|a rest IH]; intros state flags; cbn [scope_trace].
  - reflexivity.
  - inversion flags as [|a' rest' flag flags_rest]; subst.
    assert (same : fold_charges_scope a = play_charges_scope a).
    { unfold fold_charges_scope, play_charges_scope. rewrite flag. reflexivity. }
    rewrite same.
    destruct (play_charges_scope a).
    + rewrite (IH _ flags_rest). reflexivity.
    + rewrite (IH _ flags_rest). reflexivity.
Qed.

(** ** Holds at candidacy (Point 5)

    A COMM needs its share plus the holds of its plan. A COMM whose need does
    not fit is refused and pushes no attempt. A COMM that fits pushes an
    attempt, which the bound can deny. A grant reserves the hold until the run
    ends. The attempt's firing field records the hold. *)

Record comm := {
  comm_share : nat;
  comm_hold : nat;
  comm_denied : bool
}.

Definition comm_need c := comm_share c + comm_hold c.

Record comm_attempt := {
  attempt_granted : bool;
  attempt_share : nat;
  attempt_field : nat
}.

Definition attempt_need a := attempt_share a + attempt_field a.

(** Play: the attempts and the ledger after each attempt. *)
Fixpoint play_ledger (remaining : nat) (comms : list comm) : list comm_attempt * list nat :=
  match comms with
  | [] => ([], [])
  | c :: rest =>
      if comm_need c <=? remaining then
        let next := if comm_denied c then remaining else remaining - comm_need c in
        let attempt := {| attempt_granted := negb (comm_denied c);
                          attempt_share := comm_share c;
                          attempt_field := comm_hold c |} in
        let '(attempts, ledger) := play_ledger next rest in
        (attempt :: attempts, next :: ledger)
      else play_ledger remaining rest
  end.

(** The fold's [remaining_at], rebuilt from the record only. *)
Fixpoint fold_remaining (remaining : nat) (attempts : list comm_attempt) : list nat :=
  match attempts with
  | [] => []
  | a :: rest =>
      let next := if attempt_granted a then remaining - attempt_need a else remaining in
      next :: fold_remaining next rest
  end.

Theorem fold_remaining_with_holds_equals_play : forall comms remaining,
  fold_remaining remaining (fst (play_ledger remaining comms))
  = snd (play_ledger remaining comms).
Proof.
  induction comms as [|c rest IH]; intros remaining; cbn [play_ledger].
  - reflexivity.
  - destruct (comm_need c <=? remaining); [|apply IH].
    destruct (comm_denied c) eqn:denied.
    + specialize (IH remaining).
      destruct (play_ledger remaining rest) as [attempts ledger].
      cbn in *. rewrite IH. reflexivity.
    + specialize (IH (remaining - comm_need c)).
      destruct (play_ledger (remaining - comm_need c) rest) as [attempts ledger].
      cbn in *. unfold comm_need, attempt_need in *. cbn in *. rewrite IH. reflexivity.
Qed.

(** ** Holds in the close fit in any order (Point 6) *)

Fixpoint granted_needs (remaining : nat) (comms : list comm) : list nat :=
  match comms with
  | [] => []
  | c :: rest =>
      if comm_need c <=? remaining then
        if comm_denied c then granted_needs remaining rest
        else comm_need c :: granted_needs (remaining - comm_need c) rest
      else granted_needs remaining rest
  end.

Fixpoint need_sum (needs : list nat) : nat :=
  match needs with
  | [] => 0
  | n :: rest => n + need_sum rest
  end.

Lemma granted_needs_fit : forall comms remaining,
  need_sum (granted_needs remaining comms) <= remaining.
Proof.
  induction comms as [|c rest IH]; intros remaining; cbn [granted_needs need_sum].
  - lia.
  - destruct (Nat.leb_spec (comm_need c) remaining) as [fits | fits].
    + destruct (comm_denied c).
      * apply IH.
      * cbn [need_sum]. specialize (IH (remaining - comm_need c)). lia.
    + apply IH.
Qed.

Fixpoint all_fit (remaining : nat) (needs : list nat) : bool :=
  match needs with
  | [] => true
  | n :: rest => (n <=? remaining) && all_fit (remaining - n) rest
  end.

Lemma all_fit_of_sum : forall needs remaining,
  need_sum needs <= remaining -> all_fit remaining needs = true.
Proof.
  induction needs as [|n rest IH]; intros remaining le; cbn [all_fit need_sum] in *.
  - reflexivity.
  - apply andb_true_intro. split.
    + apply Nat.leb_le. lia.
    + apply IH. lia.
Qed.

Lemma need_sum_permutation : forall l l', Permutation l l' -> need_sum l = need_sum l'.
Proof. intros l l' P. induction P; cbn [need_sum]; lia. Qed.

Theorem holds_fit_any_order : forall comms budget order,
  Permutation (granted_needs budget comms) order -> all_fit budget order = true.
Proof.
  intros comms budget order P. apply all_fit_of_sum.
  rewrite <- (need_sum_permutation _ _ P). apply granted_needs_fit.
Qed.

(** ** Introductions: a precharge is charged once (Point 2)

    An Attempt link charges its attempt's usage. A Retry link and a tag-3
    [Precharged{d}] link charge 0 (tr/replay.rs:816-819). *)

Inductive intro_link :=
| LinkAttempt (attempt : nat)
| LinkRetry (accepted_attempt : nat)
| LinkPrecharged (deferral_row : nat).

Definition link_usage (attempt_usage : nat -> nat) (link : intro_link) : nat :=
  match link with
  | LinkAttempt attempt => attempt_usage attempt
  | LinkRetry _ => 0
  | LinkPrecharged _ => 0
  end.

Fixpoint links_usage (attempt_usage : nat -> nat) (links : list intro_link) : nat :=
  match links with
  | [] => 0
  | link :: rest => link_usage attempt_usage link + links_usage attempt_usage rest
  end.

Definition reuses_a_charge (link : intro_link) : bool :=
  match link with
  | LinkAttempt _ => false
  | LinkRetry _ => true
  | LinkPrecharged _ => true
  end.

Lemma reused_links_cost_nothing : forall attempt_usage links,
  forallb reuses_a_charge links = true -> links_usage attempt_usage links = 0.
Proof.
  intros attempt_usage links.
  induction links as [|link rest IH]; cbn [forallb links_usage]; intros all.
  - reflexivity.
  - apply andb_prop in all. destruct all as [reuse rest_reuse].
    destruct link; cbn [reuses_a_charge link_usage] in reuse |- *.
    + discriminate reuse.
    + apply IH. exact rest_reuse.
    + apply IH. exact rest_reuse.
Qed.

(** The introductions of one identity: its precharge Attempt, then Retries
    and tag-3 links. *)
Theorem precharge_retry_charges_once : forall attempt_usage attempt later,
  forallb reuses_a_charge later = true ->
  links_usage attempt_usage (LinkAttempt attempt :: later) = attempt_usage attempt.
Proof.
  intros attempt_usage attempt later reuse. cbn [links_usage link_usage].
  rewrite (reused_links_cost_nothing attempt_usage later reuse). lia.
Qed.

Definition is_precharged (link : intro_link) : bool :=
  match link with
  | LinkPrecharged _ => true
  | _ => false
  end.

(** The run rows' tag-3 links add no usage to a record. *)
Theorem precharged_link_charges_once : forall attempt_usage rows,
  links_usage attempt_usage rows
  = links_usage attempt_usage (filter (fun link => negb (is_precharged link)) rows).
Proof.
  intros attempt_usage rows.
  induction rows as [|link rest IH]; cbn [links_usage filter].
  - reflexivity.
  - destruct link; cbn [is_precharged negb links_usage link_usage]; rewrite IH; reflexivity.
Qed.

(** ** Negative controls *)

(** Revision 1's rule ties a run row through the accepted attempt of its
    identity. When two firings defer one persistent identity (D1/R1 and
    D2/R2), three rows resolve to D1's attempt, and both run rows tie to D1.
    The tag-3 link ties each run row to its own deferral row (S4). *)

Inductive row_role := DeferralRow | RunRow.

Record journal_row := {
  row_role_of : row_role;
  row_link : intro_link
}.

Definition tie_by_precharged (row : journal_row) : option nat :=
  match row_link row with
  | LinkPrecharged deferral => Some deferral
  | _ => None
  end.

Definition link_attempt (link : intro_link) : option nat :=
  match link with
  | LinkAttempt attempt => Some attempt
  | LinkRetry attempt => Some attempt
  | LinkPrecharged _ => None
  end.

Fixpoint find_attempt_row (attempt : nat) (rows : list journal_row) (index : nat) : option nat :=
  match rows with
  | [] => None
  | row :: rest =>
      match row_role_of row, row_link row with
      | DeferralRow, LinkAttempt a =>
          if Nat.eqb a attempt then Some index else find_attempt_row attempt rest (S index)
      | _, _ => find_attempt_row attempt rest (S index)
      end
  end.

Definition tie_by_accepted_attempt (rows : list journal_row) (row : journal_row) : option nat :=
  match link_attempt (row_link row) with
  | Some attempt => find_attempt_row attempt rows 0
  | None => None
  end.

Definition resolves_by_retry (attempt : nat) (row : journal_row) : bool :=
  match row_link row with
  | LinkRetry a => Nat.eqb a attempt
  | _ => false
  end.

Definition d1 := {| row_role_of := DeferralRow; row_link := LinkAttempt 0 |}.
Definition d2 := {| row_role_of := DeferralRow; row_link := LinkRetry 0 |}.
Definition r1_revision1 := {| row_role_of := RunRow; row_link := LinkRetry 0 |}.
Definition r2_revision1 := {| row_role_of := RunRow; row_link := LinkRetry 0 |}.
Definition r1_revision2 := {| row_role_of := RunRow; row_link := LinkPrecharged 0 |}.
Definition r2_revision2 := {| row_role_of := RunRow; row_link := LinkPrecharged 2 |}.

Definition record_revision1 := [d1; r1_revision1; d2; r2_revision1].
Definition record_revision2 := [d1; r1_revision2; d2; r2_revision2].

Theorem nc_accepted_attempt_tie_ambiguous :
  length (filter (resolves_by_retry 0) record_revision1) = 3
  /\ tie_by_accepted_attempt record_revision1 r1_revision1 = Some 0
  /\ tie_by_accepted_attempt record_revision1 r2_revision1 = Some 0
  /\ tie_by_precharged r1_revision2 = Some 0
  /\ tie_by_precharged r2_revision2 = Some 2.
Proof. repeat split; reflexivity. Qed.

(** A replay that decides in its own order returns another verdict for an
    attempt than play (revision 1 Point 1 (b)). *)

Fixpoint scope_verdicts (bound hold : nat) (state : scope_state)
    (charges : list (nat * charge)) : list (nat * bool) :=
  match charges with
  | [] => []
  | (id, c) :: rest =>
      let next := firing_step bound hold state c in
      (id, negb (scope_exhausted next)) :: scope_verdicts bound hold next rest
  end.

Definition unit_charge := {| charge_holder := true; charge_usage := 1; charge_draw := 1 |}.

Theorem nc_live_scope_verdict_diverges :
  scope_verdicts 1 2 scope_init [(1, unit_charge); (2, unit_charge)] = [(1, true); (2, false)]
  /\ scope_verdicts 1 2 scope_init [(2, unit_charge); (1, unit_charge)] = [(2, true); (1, false)].
Proof. split; reflexivity. Qed.

(** Without the holds in the record, the fold's [remaining_at] differs from
    play's ledger. *)

Definition without_field (a : comm_attempt) : comm_attempt :=
  {| attempt_granted := attempt_granted a; attempt_share := attempt_share a; attempt_field := 0 |}.

Theorem nc_unrecorded_holds_misfold :
  exists remaining comms,
    fold_remaining remaining (map without_field (fst (play_ledger remaining comms)))
    <> snd (play_ledger remaining comms).
Proof.
  exists 3, [{| comm_share := 1; comm_hold := 1; comm_denied := false |}].
  cbn. discriminate.
Qed.

(** Play spawns the deferred operations in parallel, so an honest record can
    hold the run rows in another order than the deferral rows. A replay that
    runs them one at a time in deferral order waits for operation 1's row
    while the next row is operation 2's. *)

Fixpoint sequential_runs_replay (deferral_order run_rows : list nat) : bool :=
  match deferral_order, run_rows with
  | [], [] => true
  | operation :: later, row :: rows => Nat.eqb operation row && sequential_runs_replay later rows
  | _, _ => false
  end.

Theorem nc_sequential_deferred_runs_stall :
  Permutation [1; 2] [2; 1] /\ sequential_runs_replay [1; 2] [2; 1] = false.
Proof. split; [apply perm_swap | reflexivity]. Qed.

(** Revision 1's rule asks for exactly one run row for each accepted deferral
    of a Within firing, also under a limit. On the honest record "R recorded,
    then Start{s} refused" it rejects; S1's rule accepts. *)

Fixpoint run_row_count (operation : nat) (run_rows : list nat) : nat :=
  match run_rows with
  | [] => 0
  | row :: rows => (if Nat.eqb row operation then 1 else 0) + run_row_count operation rows
  end.

Definition run_rows_check_revision1 (accepted run_rows : list nat) : bool :=
  forallb (fun operation => Nat.eqb (run_row_count operation run_rows) 1) accepted.

Definition run_rows_check_s1 (limited : bool) (accepted run_rows : list nat) : bool :=
  forallb (fun operation =>
             if limited then run_row_count operation run_rows <=? 1
             else Nat.eqb (run_row_count operation run_rows) 1) accepted.

Theorem nc_none_otherwise_rejects_honest :
  run_rows_check_revision1 [1; 2] [1] = false /\ run_rows_check_s1 true [1; 2] [1] = true.
Proof. split; reflexivity. Qed.
