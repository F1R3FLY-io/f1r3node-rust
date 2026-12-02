From Stdlib Require Import Lists.List Lists.ListDec Bool.Bool Arith.PeanoNat Lia Sorting.Permutation.
Import ListNotations.

Record native_attempt := {
  attempt_occurrence : nat;
  attempt_source : nat;
  attempt_cost : nat;
  attempt_granted : bool
}.

Definition attempt_debit row := if attempt_granted row then attempt_cost row else 0.

Fixpoint accepted_usage rows :=
  match rows with
  | [] => 0
  | row :: rest => attempt_debit row + accepted_usage rest
  end.

Fixpoint check_attempt_prefix bound used rows :=
  match rows with
  | [] => Nat.leb used bound
  | row :: rest =>
      Bool.eqb (attempt_granted row) (Nat.leb (used + attempt_cost row) bound) &&
      check_attempt_prefix bound (used + attempt_debit row) rest
  end.

Inductive valid_attempt_prefix (bound : nat) : nat -> list native_attempt -> Prop :=
| ValidAttemptEnd : forall used, used <= bound -> valid_attempt_prefix bound used []
| ValidAttemptStep : forall used row rest,
    attempt_granted row = Nat.leb (used + attempt_cost row) bound ->
    valid_attempt_prefix bound (used + attempt_debit row) rest ->
    valid_attempt_prefix bound used (row :: rest).

Theorem check_attempt_prefix_exact : forall bound used rows,
  check_attempt_prefix bound used rows = true <-> valid_attempt_prefix bound used rows.
Proof.
  intros bound used rows. revert used.
  induction rows as [|row rest IH]; intros used; simpl.
  - rewrite Nat.leb_le. split; [constructor; assumption|]. intros H. inversion H. assumption.
  - rewrite andb_true_iff, Bool.eqb_true_iff, IH. split.
    + intros [decision valid]. now constructor.
    + intros H. inversion H. auto.
Qed.

Theorem checked_attempt_usage_bounded : forall bound used rows,
  check_attempt_prefix bound used rows = true -> used + accepted_usage rows <= bound.
Proof.
  intros bound used rows. revert used.
  induction rows as [|row rest IH]; intros used valid; simpl in *.
  - apply Nat.leb_le in valid. lia.
  - apply andb_true_iff in valid. destruct valid as [_ valid].
    apply IH in valid. lia.
Qed.

Theorem checked_attempt_decision_exact : forall bound used row rest,
  check_attempt_prefix bound used (row :: rest) = true ->
  (attempt_granted row = true <-> used + attempt_cost row <= bound).
Proof.
  intros bound used row rest checked.
  apply check_attempt_prefix_exact in checked. inversion checked as [|u r rs decision valid]; subst.
  rewrite decision. apply Nat.leb_le.
Qed.

Theorem checked_denial_is_unaffordable : forall bound used row rest,
  check_attempt_prefix bound used (row :: rest) = true ->
  attempt_granted row = false -> bound < used + attempt_cost row.
Proof.
  intros bound used row rest checked denied.
  apply check_attempt_prefix_exact in checked. inversion checked as [|u r rs decision valid]; subst.
  rewrite denied in decision. symmetry in decision. now apply Nat.leb_gt in decision.
Qed.

Theorem checked_zero_cost_cannot_be_denied : forall bound used row rest,
  check_attempt_prefix bound used (row :: rest) = true ->
  attempt_cost row = 0 -> attempt_granted row = true.
Proof.
  intros bound used row rest checked zero.
  pose proof (checked_attempt_usage_bounded bound used (row :: rest) checked) as ceiling.
  apply (proj2 (checked_attempt_decision_exact bound used row rest checked)). lia.
Qed.

Theorem accepted_usage_permutation : forall left right,
  Permutation left right -> accepted_usage left = accepted_usage right.
Proof.
  intros left right permutation. induction permutation; simpl; lia.
Qed.

Theorem checked_replay_permutation_bounded : forall bound used original replay,
  check_attempt_prefix bound used original = true ->
  Permutation original replay -> used + accepted_usage replay <= bound.
Proof.
  intros bound used original replay checked permutation.
  rewrite <- (accepted_usage_permutation original replay permutation).
  now apply checked_attempt_usage_bounded.
Qed.

Theorem checked_replay_every_prefix_bounded : forall bound used original prefix suffix,
  check_attempt_prefix bound used original = true ->
  Permutation original (prefix ++ suffix) -> used + accepted_usage prefix <= bound.
Proof.
  assert (append_usage : forall left right,
    accepted_usage (left ++ right) = accepted_usage left + accepted_usage right).
  { intros left right. induction left; simpl; lia. }
  intros bound used original prefix suffix checked permutation.
  pose proof (checked_replay_permutation_bounded bound used original (prefix ++ suffix)
    checked permutation) as ceiling.
  rewrite append_usage in ceiling. lia.
Qed.

Definition check_attempt_measurements (measure : nat -> nat) rows :=
  forallb (fun row => Nat.eqb (attempt_cost row) (measure (attempt_source row))) rows.

Theorem checked_measurements_exact : forall measure rows,
  check_attempt_measurements measure rows = true <->
  forall row, In row rows -> attempt_cost row = measure (attempt_source row).
Proof.
  intros measure rows. unfold check_attempt_measurements.
  rewrite forallb_forall. split; intros H row included; specialize (H row included).
  - now apply Nat.eqb_eq in H.
  - now apply Nat.eqb_eq.
Qed.

Definition check_attempt_occurrences rows :=
  if NoDup_dec Nat.eq_dec (map attempt_occurrence rows) then true else false.

Theorem checked_occurrences_unique : forall rows,
  check_attempt_occurrences rows = true <-> NoDup (map attempt_occurrence rows).
Proof.
  intros rows. unfold check_attempt_occurrences.
  destruct (NoDup_dec Nat.eq_dec (map attempt_occurrence rows)); split; auto; discriminate || contradiction.
Qed.

Theorem replay_keeps_occurrence_multiplicity : forall original replay,
  Permutation original replay ->
  forall occurrence,
    count_occ Nat.eq_dec (map attempt_occurrence original) occurrence =
    count_occ Nat.eq_dec (map attempt_occurrence replay) occurrence.
Proof.
  intros original replay permutation occurrence.
  apply (proj1 (Permutation_count_occ Nat.eq_dec _ _)).
  now apply Permutation_map.
Qed.

Theorem forged_affordable_denial_rejected : forall bound used row rest,
  attempt_granted row = false -> used + attempt_cost row <= bound ->
  check_attempt_prefix bound used (row :: rest) = false.
Proof.
  intros bound used row rest denied affordable.
  destruct (check_attempt_prefix bound used (row :: rest)) eqn:checked; [|reflexivity].
  pose proof (checked_denial_is_unaffordable bound used row rest checked denied). lia.
Qed.

Theorem oversized_charge_cannot_be_accepted : forall word_max bound used row rest,
  bound <= word_max -> word_max < attempt_cost row ->
  check_attempt_prefix bound used (row :: rest) = true -> attempt_granted row = false.
Proof.
  intros word_max bound used row rest bound_fits oversized checked.
  destruct (attempt_granted row) eqn:granted; [|reflexivity].
  apply (proj1 (checked_attempt_decision_exact bound used row rest checked)) in granted. lia.
Qed.

(** ** Evidence limits are recorded outcomes

    Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for
    step 5, round 3; Plan agent A, F2 (4); the step-5 design, S5a). It is
    the Rocq version of the S5a part of NativeAttemptReplay.tla.

    Play admits each recording event while the record fits it: the count
    stays within [cap] and the bytes stay within [room]. [cap] stands for
    the count limits of the evidence and [room] for its existing
    field-byte limit. The user ruled out a record room per entry (F5) in
    this merge. Play names the first event that does not fit, and the
    refusal is sticky: nothing after it is recorded. [admit_prefix]
    returns the recorded count, the recorded bytes and the size of the
    named event.

    Replay ([limit_check]) requires that the record is within the limits
    and that a named event does not fit the record. The module proves
    that play keeps the record within the limits
    ([admitted_prefix_within_caps]), that a named event does not fit
    ([named_refusal_is_justified]), that replay accepts every record of
    play ([limit_check_accepts_every_play]), and that replay rejects a
    named event that fits ([limit_check_rejects_a_fitting_name]). Two
    proved negative controls refute a replay that does not check the
    limit and a play that tests the limit after it appends the event. *)

From Stdlib Require Import ZArith.
Local Open Scope Z_scope.

Definition event_fits (cap room count bytes size : Z) : bool :=
  (count + 1 <=? cap) && (bytes + size <=? room).

Fixpoint admit_prefix (cap room count bytes : Z) (sizes : list Z) : Z * Z * option Z :=
  match sizes with
  | [] => (count, bytes, None)
  | size :: rest =>
      if event_fits cap room count bytes size
      then admit_prefix cap room (count + 1) (bytes + size) rest
      else (count, bytes, Some size)
  end.

Definition limit_check (cap room : Z) (record : Z * Z * option Z) : bool :=
  match record with
  | (count, bytes, named) =>
      (count <=? cap) && (bytes <=? room) &&
      match named with
      | None => true
      | Some size => negb (event_fits cap room count bytes size)
      end
  end.

Lemma event_fits_true : forall cap room count bytes size,
  event_fits cap room count bytes size = true <->
  count + 1 <= cap /\ bytes + size <= room.
Proof.
  intros cap room count bytes size. unfold event_fits.
  rewrite andb_true_iff, Z.leb_le, Z.leb_le. reflexivity.
Qed.

Lemma event_fits_false : forall cap room count bytes size,
  event_fits cap room count bytes size = false <->
  cap < count + 1 \/ room < bytes + size.
Proof.
  intros cap room count bytes size. unfold event_fits.
  rewrite andb_false_iff, Z.leb_gt, Z.leb_gt. reflexivity.
Qed.

Theorem admitted_prefix_within_caps : forall cap room sizes count bytes count' bytes' named,
  count <= cap -> bytes <= room ->
  admit_prefix cap room count bytes sizes = (count', bytes', named) ->
  count' <= cap /\ bytes' <= room.
Proof.
  intros cap room sizes.
  induction sizes as [|size rest IH];
    intros count bytes count' bytes' named within_cap within_room admitted;
    simpl in admitted.
  - inversion admitted; subst. split; assumption.
  - destruct (event_fits cap room count bytes size) eqn:fits.
    + apply event_fits_true in fits. destruct fits as [fits_cap fits_room].
      exact (IH (count + 1) (bytes + size) count' bytes' named fits_cap fits_room admitted).
    + inversion admitted; subst. split; assumption.
Qed.

Theorem named_refusal_is_justified : forall cap room sizes count bytes count' bytes' size,
  admit_prefix cap room count bytes sizes = (count', bytes', Some size) ->
  cap < count' + 1 \/ room < bytes' + size.
Proof.
  intros cap room sizes.
  induction sizes as [|first rest IH]; intros count bytes count' bytes' size admitted;
    simpl in admitted.
  - discriminate admitted.
  - destruct (event_fits cap room count bytes first) eqn:fits.
    + exact (IH (count + 1) (bytes + first) count' bytes' size admitted).
    + inversion admitted; subst. apply event_fits_false. exact fits.
Qed.

Theorem limit_check_accepts_every_play : forall cap room sizes count bytes,
  count <= cap -> bytes <= room ->
  limit_check cap room (admit_prefix cap room count bytes sizes) = true.
Proof.
  intros cap room sizes count bytes within_cap within_room.
  destruct (admit_prefix cap room count bytes sizes) as [[count' bytes'] named] eqn:played.
  destruct (admitted_prefix_within_caps cap room sizes count bytes count' bytes' named
              within_cap within_room played) as [cap' room'].
  simpl. apply Z.leb_le in cap'. apply Z.leb_le in room'. rewrite cap', room'. simpl.
  destruct named as [size|]; [|reflexivity].
  pose proof (named_refusal_is_justified cap room sizes count bytes count' bytes' size played)
    as refused.
  apply event_fits_false in refused. rewrite refused. reflexivity.
Qed.

Theorem limit_check_rejects_a_fitting_name : forall cap room count bytes size,
  count + 1 <= cap -> bytes + size <= room ->
  limit_check cap room (count, bytes, Some size) = false.
Proof.
  intros cap room count bytes size fits_cap fits_room. simpl.
  assert (event_fits cap room count bytes size = true) as fits
    by (apply event_fits_true; split; assumption).
  rewrite fits. simpl. rewrite andb_false_r. reflexivity.
Qed.

(** *** Negative controls *)

(** A replay that does not check the limit: it accepts any record within
    the limits. *)
Definition unchecked_limit_check (cap room : Z) (record : Z * Z * option Z) : bool :=
  match record with
  | (count, bytes, _) => (count <=? cap) && (bytes <=? room)
  end.

(** With cap 3 and room 10, a proposer records one event of size 1 and
    names the next event, of size 1. The unchecked replay accepts this
    truncation. The replay of S5a rejects it, and play records both
    events. *)
Theorem nc_unchecked_limit_accepts_a_truncation :
  unchecked_limit_check 3 10 (1, 1, Some 1) = true /\
  limit_check 3 10 (1, 1, Some 1) = false /\
  admit_prefix 3 10 0 0 [1; 1] = (2, 2, None).
Proof. vm_compute. repeat split; reflexivity. Qed.

(** A play that appends an event and then tests the limit. *)
Fixpoint check_after_add (cap room count bytes : Z) (sizes : list Z) : Z * Z * option Z :=
  match sizes with
  | [] => (count, bytes, None)
  | size :: rest =>
      if event_fits cap room count bytes size
      then check_after_add cap room (count + 1) (bytes + size) rest
      else (count + 1, bytes + size, Some size)
  end.

(** With room 1 and one event of size 2, the record of [check_after_add]
    holds 2 bytes, over the room, and replay rejects it. [admit_prefix]
    records nothing and names the event. *)
Theorem nc_check_after_add_exceeds_the_room :
  check_after_add 3 1 0 0 [2] = (1, 2, Some 2) /\
  1 < snd (fst (check_after_add 3 1 0 0 [2])) /\
  limit_check 3 1 (check_after_add 3 1 0 0 [2]) = false /\
  admit_prefix 3 1 0 0 [2] = (0, 0, Some 2).
Proof. vm_compute. repeat split; reflexivity. Qed.

(** ** Journal V4: the COMM stage after the pick, and rows that a refusal truncated

    Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.1 of revision 2 of the
    recording-format design, which closes M1, M4, M5, M6, M7 and N2 of its first review,
    with the decisions G, H1 and L1 of its second review). It is the Rocq part of the
    section "Journal V4" of NativeAttemptReplay.tla. The limits are Start, Attempt, Refusal
    and CommSource: G withdraws the OwnerTable limit.

    An evidence use is a list of components (for example entries, bytes, regions and
    authority bytes), and [limits] has one entry per component. A V4 event has three costs:
    the cost that play tests ([v4_bound]: the bound B(k) for a CommSource, O_max for a
    Refusal, the actual cost otherwise), the cost that the rule R_act tests ([v4_actual]),
    and the amount that the event adds when it is admitted ([v4_add], its actual cost; 0 for
    an attempt test that ends in an owner refusal, M1). An unpreparable event has no cost
    ([v4_bound] is [None]) and never fits (F5; H1 for the steps from the CommSource to the
    attempt).

    Scope (added by the ca-canary merge of 2026-11-28; DR-129 E3-a applied
    to the existence check of a named CommSource, the coordinator's ruling
    of 2026-11-28): the check counts a continuation whose commit can veto
    (commit_may_veto) as a candidate by its spatial and item match, without
    evaluating its guard. Residual R1 of DR-129 now also includes a
    CommSource limit event named on a guarded continuation whose guard
    vetoes every tuple. This part has no guards.

    Lemmas: [comm_source_bound_ge_candidate] (N2, with repeated channels),
    [admit_prefix_picked], [admitted_prefix_within_caps_picked],
    [limit_check_picked_accepts_every_play], [limit_check_picked_rejects_a_fitting_name],
    [unpreparable_never_fits], [deferred_start_cost_equals_play] (with the lock order as a
    premise), [refusal_takes_over_source] (M1), [margin_only_difference] (M5),
    [unpreparable_after_ticket_publishes] (H1) and [consume_truncations_carry_no_refusals]
    (L1).

    Negative controls: [nc_canonical_pick_rejects_an_honest_limit],
    [nc_unrecorded_pick_unverifiable], [nc_v3_cannot_encode_a_truncated_row],
    [nc_start_cost_at_meet_differs], [nc_source_counted_twice_rejects_an_honest_limit],
    [nc_footprint_bound_under_repeats], [nc_prepare_error_before_ticket_halts],
    [nc_consume_rejected_refusals_widen_forgery] and, added by the ca-canary merge of
    2026-12-01 (DR-139 item 15; ARB4, Q4), [nc_omission_as_failure_accepts_a_left_out_row]
    (the failing configuration OmissionAsFailure of NativeAttemptReplay.tla). *)

(** *** Evidence uses with several components *)

Fixpoint vadd (used cost : list Z) : list Z :=
  match used, cost with
  | u :: us, c :: cs => (u + c) :: vadd us cs
  | _, _ => []
  end.

Fixpoint vle (a b : list Z) : bool :=
  match a, b with
  | [], [] => true
  | x :: xs, y :: ys => (x <=? y) && vle xs ys
  | _, _ => false
  end.

(** The event of cost [cost] fits: [used + cost <= limits] in every component. *)
Definition vfits (limits used cost : list Z) : bool := vle (vadd used cost) limits.

(** Some component of [used + cost] exceeds its limit. *)
Fixpoint vexceeds (limits used cost : list Z) : bool :=
  match limits, used, cost with
  | l :: ls, u :: us, c :: cs => (l <? u + c) || vexceeds ls us cs
  | _, _, _ => false
  end.

Fixpoint vnonneg (used : list Z) : bool :=
  match used with
  | [] => true
  | u :: us => (0 <=? u) && vnonneg us
  end.

Definition vzero (limits : list Z) : list Z := map (fun _ => 0) limits.

Lemma vadd_length : forall used cost,
  length used = length cost -> length (vadd used cost) = length used.
Proof.
  induction used as [|u us IH]; intros cost same; destruct cost as [|c cs]; simpl in *;
    try discriminate; try reflexivity.
  injection same as same. rewrite (IH cs same). reflexivity.
Qed.

Lemma vle_vadd_monotone : forall used a b limits,
  vle a b = true -> vle (vadd used b) limits = true -> vle (vadd used a) limits = true.
Proof.
  induction used as [|u us IH]; intros a b limits le_ab fits_b.
  - exact fits_b.
  - destruct a as [|x xs]; destruct b as [|y ys].
    + exact fits_b.
    + discriminate le_ab.
    + discriminate le_ab.
    + destruct limits as [|l ls]; [discriminate fits_b|].
      simpl in le_ab, fits_b |- *.
      apply andb_true_iff in le_ab as [xy rest_ab].
      apply andb_true_iff in fits_b as [uyl rest_b].
      apply Z.leb_le in xy. apply Z.leb_le in uyl.
      apply andb_true_iff. split.
      * apply Z.leb_le. lia.
      * exact (IH xs ys ls rest_ab rest_b).
Qed.

Lemma vfits_monotone : forall limits used a b,
  vle a b = true -> vfits limits used b = true -> vfits limits used a = true.
Proof.
  intros limits used a b le_ab fits_b. unfold vfits in *.
  exact (vle_vadd_monotone used a b limits le_ab fits_b).
Qed.

Lemma vle_trans : forall a b c, vle a b = true -> vle b c = true -> vle a c = true.
Proof.
  induction a as [|x xs IH]; intros [|y ys] [|z zs] ab bc; simpl in *;
    try discriminate; try reflexivity.
  apply andb_true_iff in ab as [xy rest_ab].
  apply andb_true_iff in bc as [yz rest_bc].
  apply Z.leb_le in xy. apply Z.leb_le in yz.
  apply andb_true_iff. split; [apply Z.leb_le; lia|].
  exact (IH ys zs rest_ab rest_bc).
Qed.

Lemma forall_cons_parts : forall (A : Type) (P : A -> Prop) x xs,
  Forall P (x :: xs) -> P x /\ Forall P xs.
Proof. intros A P x xs all. inversion all. split; assumption. Qed.

Lemma vfits_false_exceeds : forall limits used cost,
  length used = length limits -> length cost = length limits ->
  vfits limits used cost = false <-> vexceeds limits used cost = true.
Proof.
  unfold vfits.
  induction limits as [|l ls IH]; intros used cost len_used len_cost;
    destruct used as [|u us]; destruct cost as [|c cs]; simpl in *; try discriminate.
  - split; intro absurd; discriminate absurd.
  - injection len_used as len_us. injection len_cost as len_cs.
    rewrite andb_false_iff, orb_true_iff, Z.leb_gt, Z.ltb_lt.
    rewrite (IH us cs len_us len_cs). reflexivity.
Qed.

Lemma vexceeds_from_zero : forall limits used cost,
  length used = length limits -> vnonneg used = true ->
  vexceeds limits (vzero limits) cost = true -> vexceeds limits used cost = true.
Proof.
  induction limits as [|l ls IH]; intros used cost len_used nonneg exceeds;
    destruct used as [|u us]; destruct cost as [|c cs]; simpl in *; try discriminate.
  injection len_used as len_us.
  apply andb_true_iff in nonneg as [u_nonneg us_nonneg]. apply Z.leb_le in u_nonneg.
  apply orb_true_iff in exceeds as [here|later]; apply orb_true_iff.
  - left. apply Z.ltb_lt in here. apply Z.ltb_lt. lia.
  - right. exact (IH us cs len_us us_nonneg later).
Qed.

(** *** The COMM source bound (N2)

    A COMM source is written as one entry and four lists: the consume's channels, its
    peeks, the produces and the repetitions (wire.rs [write_comm_source]). Each list has at
    most one item per bind, and a join that repeats a channel has one bind for each
    repetition. [source_distinct] is the count of distinct channels, which
    [locked_footprint] gives. Each list carries a varint length, the fixed part has [fixed]
    bytes, and an item of list i has at most [wi] bytes. B(k) has 1 + 4k entries and
    4 v(k) + fixed + (w1 + w2 + w3 + w4) k bytes; the design uses fixed = 34 and a sum of
    177. *)

Definition varint_len (n : Z) : Z :=
  if n <? 128 then 1
  else if n <? 16384 then 2
  else if n <? 2097152 then 3
  else if n <? 268435456 then 4
  else if n <? 34359738368 then 5
  else if n <? 4398046511104 then 6
  else if n <? 562949953421312 then 7
  else if n <? 72057594037927936 then 8
  else if n <? 9223372036854775808 then 9
  else 10.

Lemma varint_len_monotone : forall a b, a <= b -> varint_len a <= varint_len b.
Proof.
  intros a b ab. unfold varint_len.
  repeat (match goal with
          | |- context [if ?x <? ?y then _ else _] => destruct (Z.ltb_spec x y)
          end; cbn beta iota); lia.
Qed.

Record comm_source := {
  source_binds : Z;
  source_distinct : Z;
  source_channels : Z;
  source_peeks : Z;
  source_produces : Z;
  source_repetitions : Z
}.

Definition source_well_formed (s : comm_source) : Prop :=
  1 <= source_distinct s <= source_binds s /\
  0 <= source_channels s <= source_binds s /\
  0 <= source_peeks s <= source_binds s /\
  0 <= source_produces s <= source_binds s /\
  0 <= source_repetitions s <= source_binds s.

Definition source_entries (s : comm_source) : Z :=
  1 + source_channels s + source_peeks s + source_produces s + source_repetitions s.

Definition source_bytes (w1 w2 w3 w4 fixed : Z) (s : comm_source) : Z :=
  varint_len (source_channels s) + varint_len (source_peeks s)
  + varint_len (source_produces s) + varint_len (source_repetitions s) + fixed
  + w1 * source_channels s + w2 * source_peeks s + w3 * source_produces s
  + w4 * source_repetitions s.

Definition bound_entries (k : Z) : Z := 1 + 4 * k.

Definition bound_bytes (w1 w2 w3 w4 fixed k : Z) : Z :=
  4 * varint_len k + fixed + (w1 + w2 + w3 + w4) * k.

Theorem comm_source_bound_ge_candidate : forall w1 w2 w3 w4 fixed k s,
  0 <= w1 -> 0 <= w2 -> 0 <= w3 -> 0 <= w4 ->
  source_well_formed s -> source_binds s <= k ->
  source_entries s <= bound_entries k /\
  source_bytes w1 w2 w3 w4 fixed s <= bound_bytes w1 w2 w3 w4 fixed k.
Proof.
  intros w1 w2 w3 w4 fixed k s w1_nonneg w2_nonneg w3_nonneg w4_nonneg
    [_ [channels [peeks [produces repetitions]]]] binds_k.
  unfold source_entries, source_bytes, bound_entries, bound_bytes. split; [lia|].
  pose proof (varint_len_monotone (source_channels s) k ltac:(lia)).
  pose proof (varint_len_monotone (source_peeks s) k ltac:(lia)).
  pose proof (varint_len_monotone (source_produces s) k ltac:(lia)).
  pose proof (varint_len_monotone (source_repetitions s) k ltac:(lia)).
  assert (w1 * source_channels s <= w1 * k) by (apply Z.mul_le_mono_nonneg_l; lia).
  assert (w2 * source_peeks s <= w2 * k) by (apply Z.mul_le_mono_nonneg_l; lia).
  assert (w3 * source_produces s <= w3 * k) by (apply Z.mul_le_mono_nonneg_l; lia).
  assert (w4 * source_repetitions s <= w4 * k) by (apply Z.mul_le_mono_nonneg_l; lia).
  lia.
Qed.

(** *** Admission after the pick *)

Record v4_event := {
  v4_bound : option (list Z);
  v4_actual : list Z;
  v4_add : list Z;
  v4_margin : bool
}.

(** An event is well formed when its costs have one entry per component, it adds at most
    its actual cost, its actual cost is at most its bound, and an event that is not a
    CommSource or Refusal test is tested at its actual cost. *)
Definition v4_event_ok (n : nat) (event : v4_event) : Prop :=
  length (v4_actual event) = n /\ length (v4_add event) = n /\
  vle (v4_add event) (v4_actual event) = true /\
  match v4_bound event with
  | Some bound =>
      length bound = n /\ vle (v4_actual event) bound = true /\
      (v4_margin event = false -> bound = v4_actual event)
  | None => True
  end.

(** The test of play (R_bnd) and the test of R_act. *)
Definition v4_fits (limits used : list Z) (event : v4_event) : bool :=
  match v4_bound event with
  | Some bound => vfits limits used bound
  | None => false
  end.

Definition v4_fits_actual (limits used : list Z) (event : v4_event) : bool :=
  match v4_bound event with
  | Some _ => vfits limits used (v4_actual event)
  | None => false
  end.

(** Play admits each event while it fits, adds its actual cost, and names the first event
    that does not fit. The refusal is sticky. The pick of a COMM is recorded before its
    candidate-dependent costs are tested, so each event and its costs are known. *)
Fixpoint admit_picked (limits used : list Z) (events : list v4_event)
  : list Z * option v4_event :=
  match events with
  | [] => (used, None)
  | event :: rest =>
      if v4_fits limits used event
      then admit_picked limits (vadd used (v4_add event)) rest
      else (used, Some event)
  end.

Fixpoint admit_actual (limits used : list Z) (events : list v4_event)
  : list Z * option v4_event :=
  match events with
  | [] => (used, None)
  | event :: rest =>
      if v4_fits_actual limits used event
      then admit_actual limits (vadd used (v4_add event)) rest
      else (used, Some event)
  end.

Inductive admits_all (limits : list Z) : list Z -> list v4_event -> list Z -> Prop :=
| AdmitsNothing : forall used, admits_all limits used [] used
| AdmitsEvent : forall used event rest final,
    v4_fits limits used event = true ->
    admits_all limits (vadd used (v4_add event)) rest final ->
    admits_all limits used (event :: rest) final.

Theorem admit_prefix_picked : forall limits events used final named,
  admit_picked limits used events = (final, named) ->
  exists admitted,
    admits_all limits used admitted final /\
    match named with
    | None => events = admitted
    | Some event =>
        exists rest, events = admitted ++ event :: rest /\ v4_fits limits final event = false
    end.
Proof.
  intros limits events.
  induction events as [|event rest IH]; intros used final named played; simpl in played.
  - inversion played; subst. exists []. split; [constructor | reflexivity].
  - revert played. destruct (v4_fits limits used event) eqn:fits; intros played.
    + destruct (IH _ _ _ played) as [admitted [all tail]].
      exists (event :: admitted). split; [econstructor; eassumption|].
      destruct named as [named_event|].
      * destruct tail as [post [split_events refused]].
        exists post. split; [rewrite split_events; reflexivity | exact refused].
      * rewrite tail. reflexivity.
    + inversion played; subst. exists []. split; [constructor|].
      exists rest. split; [reflexivity | exact fits].
Qed.

Theorem admitted_prefix_within_caps_picked : forall limits events used final named,
  vle used limits = true ->
  Forall (v4_event_ok (length limits)) events ->
  admit_picked limits used events = (final, named) ->
  vle final limits = true.
Proof.
  intros limits events.
  induction events as [|event rest IH]; intros used final named within ok played;
    simpl in played.
  - inversion played; subst. exact within.
  - destruct (forall_cons_parts _ _ _ _ ok) as [event_ok rest_ok].
    revert played. destruct (v4_fits limits used event) eqn:fits; intros played.
    + apply (IH (vadd used (v4_add event)) final named); [|exact rest_ok|exact played].
      destruct event as [bnd act add mrg].
      destruct event_ok as [_ [_ [add_actual bound_ok]]].
      unfold v4_fits in fits. simpl in fits, add_actual, bound_ok |- *.
      destruct bnd as [bound|]; [|discriminate fits].
      destruct bound_ok as [_ [actual_bound _]].
      exact (vfits_monotone limits used add bound
               (vle_trans add act bound add_actual actual_bound) fits).
    + inversion played; subst. exact within.
Qed.

(** Replay recomputes used from the record. With the forced pick it meets the same named
    event, and it requires that the event does not fit. *)
Definition limit_check_picked (limits : list Z) (record : list Z * option v4_event) : bool :=
  match record with
  | (used, named) =>
      vle used limits &&
      match named with
      | None => true
      | Some event => negb (v4_fits limits used event)
      end
  end.

Theorem limit_check_picked_accepts_every_play : forall limits events used,
  vle used limits = true ->
  Forall (v4_event_ok (length limits)) events ->
  limit_check_picked limits (admit_picked limits used events) = true.
Proof.
  intros limits events used within ok.
  destruct (admit_picked limits used events) as [final named] eqn:played.
  pose proof (admitted_prefix_within_caps_picked limits events used final named
                within ok played) as within_final.
  destruct named as [event|].
  - destruct (admit_prefix_picked limits events used final (Some event) played)
      as [admitted [_ [rest [_ refused]]]].
    change (vle final limits && negb (v4_fits limits final event) = true).
    rewrite within_final, refused. reflexivity.
  - change (vle final limits && true = true). rewrite within_final. reflexivity.
Qed.

Theorem limit_check_picked_rejects_a_fitting_name : forall limits used event,
  v4_fits limits used event = true ->
  limit_check_picked limits (used, Some event) = false.
Proof.
  intros limits used event fits.
  change (vle used limits && negb (v4_fits limits used event) = false).
  rewrite fits. apply andb_false_r.
Qed.

(** An unpreparable event never fits. A region or authority-byte limit error means that
    the observation alone exceeds a per-observation limit, which equals the summed limit
    (design :803-804); used is never negative. A shape error has no cost. *)
Theorem unpreparable_never_fits :
  (forall limits used cost,
     vnonneg used = true -> length used = length limits -> length cost = length limits ->
     vexceeds limits (vzero limits) cost = true ->
     vfits limits used cost = false) /\
  (forall limits used event, v4_bound event = None -> v4_fits limits used event = false).
Proof.
  split.
  - intros limits used cost nonneg len_used len_cost exceeds.
    apply vfits_false_exceeds; [exact len_used | exact len_cost|].
    exact (vexceeds_from_zero limits used cost len_used nonneg exceeds).
  - intros limits used event no_cost. unfold v4_fits. rewrite no_cost. reflexivity.
Qed.

(** *** M1: a Refusal takes over the source of its tuple

    The events of a tuple that the owner refuses are its CommSource (tested at B(k), adds
    the source), its attempt test (tested at A_t, adds nothing) and its Refusal (tested at
    O_max, adds O). Together they add the source once and the overhead: the cost of the
    recorded refusal, which carries the source. *)
Definition refused_tuple (bound source attempt omax overhead : list Z) : list v4_event :=
  [ {| v4_bound := Some bound; v4_actual := source; v4_add := source; v4_margin := true |};
    {| v4_bound := Some attempt; v4_actual := attempt; v4_add := vzero attempt;
       v4_margin := false |};
    {| v4_bound := Some omax; v4_actual := overhead; v4_add := overhead; v4_margin := true |} ].

Fixpoint added (used : list Z) (events : list v4_event) : list Z :=
  match events with
  | [] => used
  | event :: rest => added (vadd used (v4_add event)) rest
  end.

Lemma vadd_vzero : forall used zeros,
  length used = length zeros -> vadd used (vzero zeros) = used.
Proof.
  induction used as [|u us IH]; intros [|z zs] same; simpl in *; try discriminate;
    try reflexivity.
  injection same as same. rewrite Z.add_0_r, (IH zs same). reflexivity.
Qed.

Lemma vadd_assoc : forall a b c,
  vadd (vadd a b) c = vadd a (vadd b c).
Proof.
  induction a as [|x xs IH]; intros [|y ys] [|z zs]; simpl; try reflexivity.
  rewrite Z.add_assoc, IH. reflexivity.
Qed.

Theorem refusal_takes_over_source : forall used bound source attempt omax overhead,
  length used = length source -> length attempt = length source ->
  added used (refused_tuple bound source attempt omax overhead) =
  vadd used (vadd source overhead).
Proof.
  intros used bound source attempt omax overhead len_used len_attempt.
  cbn -[vadd vzero].
  rewrite vadd_vzero.
  - apply vadd_assoc.
  - rewrite vadd_length by exact len_used. lia.
Qed.

(** *** M5: the bound rule and the actual rule

    Both rules add the same amount for every admitted event, so they agree on used after
    every common prefix. The bound rule refuses whenever the actual rule refuses. So the
    two runs are the same, or they first differ at a CommSource or Refusal test where the
    actual cost fits in every component and the bound exceeds the limit in some component.
    *)
Theorem margin_only_difference : forall limits events used,
  length used = length limits ->
  Forall (v4_event_ok (length limits)) events ->
  admit_picked limits used events = admit_actual limits used events \/
  exists admitted event rest final bound,
    events = admitted ++ event :: rest /\
    admit_picked limits used admitted = (final, None) /\
    admit_actual limits used admitted = (final, None) /\
    v4_margin event = true /\
    v4_bound event = Some bound /\
    vfits limits final (v4_actual event) = true /\
    vexceeds limits final bound = true.
Proof.
  intros limits events.
  induction events as [|event rest IH]; intros used len_used ok.
  - left. reflexivity.
  - destruct (forall_cons_parts _ _ _ _ ok) as [event_ok rest_ok].
    destruct event as [bnd act add mrg].
    destruct event_ok as [len_actual [len_add [add_actual bound_ok]]].
    simpl in len_actual, len_add, add_actual, bound_ok.
    destruct bnd as [bound|]; [|left; reflexivity].
    destruct bound_ok as [len_bound [actual_bound exact_bound]].
    destruct (vfits limits used bound) eqn:fits_bound.
    + assert (vfits limits used act = true) as fits_act
        by exact (vfits_monotone limits used act bound actual_bound fits_bound).
      assert (length (vadd used add) = length limits) as len_next
        by (rewrite vadd_length; lia).
      destruct (IH (vadd used add) len_next rest_ok) as
        [same | [admitted [named [post [final [named_bound
          [split_events [picked [actual [margin [named_has [fits_actual exceeds]]]]]]]]]]]].
      * left.
        cbn [admit_picked admit_actual v4_fits v4_fits_actual v4_bound v4_actual v4_add].
        rewrite fits_bound, fits_act. exact same.
      * right.
        exists ({| v4_bound := Some bound; v4_actual := act; v4_add := add;
                   v4_margin := mrg |} :: admitted), named, post, final, named_bound.
        split; [rewrite split_events; reflexivity|].
        split.
        { cbn [admit_picked v4_fits v4_bound v4_add]. rewrite fits_bound. exact picked. }
        split.
        { cbn [admit_actual v4_fits_actual v4_bound v4_actual v4_add]. rewrite fits_act.
          exact actual. }
        split; [exact margin|]. split; [exact named_has|]. split; [exact fits_actual|].
        exact exceeds.
    + destruct (vfits limits used act) eqn:fits_act.
      * right.
        exists [], {| v4_bound := Some bound; v4_actual := act; v4_add := add;
                      v4_margin := mrg |}, rest, used, bound.
        split; [reflexivity|]. split; [reflexivity|]. split; [reflexivity|].
        split.
        { cbn [v4_margin]. destruct mrg; [reflexivity|].
          rewrite (exact_bound eq_refl) in fits_bound. rewrite fits_bound in fits_act.
          discriminate fits_act. }
        split; [reflexivity|]. split; [exact fits_act|].
        apply vfits_false_exceeds; [exact len_used | exact len_bound | exact fits_bound].
      * left.
        cbn [admit_picked admit_actual v4_fits v4_fits_actual v4_bound v4_actual v4_add].
        rewrite fits_bound, fits_act. reflexivity.
Qed.

(** *** The deferred check of a named Start

    A recorded row has its index, its channels and the join groups that it stores. The
    footprint of the named Start e is its channels and the channels of every join group
    that touches them; its predecessor edges are the last recorded row on each footprint
    channel. Play computes them when e starts, from the rows that finished before e. Replay
    computes them after its evaluation drains, from every recorded row. The lock-order
    premises: a row that was still in progress when e started stores no join group that
    touches e's channels, and uses no footprint channel. (A row that holds the lock of a
    channel of e finishes before e starts, and events after e record nothing.) *)
Record recorded_row := {
  row_index : nat;
  row_channels : list nat;
  row_joins : list (list nat)
}.

Definition touches (channels group : list nat) : bool :=
  existsb (fun channel => existsb (Nat.eqb channel) channels) group.

Definition joins_of (rows : list recorded_row) : list (list nat) :=
  concat (map row_joins rows).

Definition footprint (channels : list nat) (rows : list recorded_row) : list nat :=
  channels ++ concat (filter (touches channels) (joins_of rows)).

Fixpoint last_on (rows : list recorded_row) (channel : nat) : option nat :=
  match rows with
  | [] => None
  | row :: rest =>
      match last_on rest channel with
      | Some later => Some later
      | None =>
          if existsb (Nat.eqb channel) (row_channels row) then Some (row_index row) else None
      end
  end.

Definition start_edges (channels : list nat) (rows : list recorded_row) : list (option nat) :=
  map (last_on rows) (footprint channels rows).

Lemma last_on_none : forall rows channel,
  (forall row, In row rows -> ~ In channel (row_channels row)) -> last_on rows channel = None.
Proof.
  induction rows as [|row rest IH]; intros channel absent; [reflexivity|].
  simpl. rewrite IH by (intros other in_rest; apply absent; right; exact in_rest).
  destruct (existsb (Nat.eqb channel) (row_channels row)) eqn:found; [|reflexivity].
  apply existsb_exists in found as [other [in_row same]].
  apply Nat.eqb_eq in same. subst other.
  exfalso. exact (absent row (or_introl eq_refl) in_row).
Qed.

Lemma last_on_app_unused : forall finished in_progress channel,
  (forall row, In row in_progress -> ~ In channel (row_channels row)) ->
  last_on (finished ++ in_progress) channel = last_on finished channel.
Proof.
  induction finished as [|row rest IH]; intros in_progress channel unused.
  - exact (last_on_none in_progress channel unused).
  - simpl. rewrite (IH in_progress channel unused). reflexivity.
Qed.

Lemma joins_untouched : forall channels finished in_progress,
  (forall row, In row in_progress ->
     forall group, In group (row_joins row) -> touches channels group = false) ->
  filter (touches channels) (joins_of (finished ++ in_progress)) =
  filter (touches channels) (joins_of finished).
Proof.
  intros channels finished in_progress untouched. unfold joins_of.
  rewrite map_app, concat_app, filter_app.
  assert (forall groups, (forall group, In group groups -> touches channels group = false) ->
            filter (touches channels) groups = []) as filter_none.
  { induction groups as [|group groups IHg]; intros all_untouched; [reflexivity|].
    cbn [filter]. rewrite (all_untouched group (or_introl eq_refl)).
    apply IHg. intros other in_groups. apply all_untouched. right. exact in_groups. }
  assert (filter (touches channels) (concat (map row_joins in_progress)) = []) as none.
  { induction in_progress as [|row rest IH]; [reflexivity|].
    cbn [map concat]. rewrite filter_app.
    rewrite IH by (intros other in_rest; apply untouched; right; exact in_rest).
    rewrite app_nil_r.
    apply filter_none. intros group in_joins. apply (untouched row (or_introl eq_refl)).
    exact in_joins. }
  rewrite none, app_nil_r. reflexivity.
Qed.

Theorem deferred_start_cost_equals_play : forall channels finished in_progress,
  (forall row, In row in_progress ->
     forall group, In group (row_joins row) -> touches channels group = false) ->
  (forall row, In row in_progress ->
     forall channel, In channel (footprint channels finished) ->
       ~ In channel (row_channels row)) ->
  start_edges channels (finished ++ in_progress) = start_edges channels finished.
Proof.
  intros channels finished in_progress untouched unused.
  unfold start_edges.
  assert (footprint channels (finished ++ in_progress) = footprint channels finished)
    as same_footprint.
  { unfold footprint. rewrite joins_untouched by exact untouched. reflexivity. }
  rewrite same_footprint.
  apply map_ext_in. intros channel in_footprint.
  apply last_on_app_unused. intros row in_row. exact (unused row in_row channel in_footprint).
Qed.

(** *** Negative controls *)

Definition attempt_event (cost : Z) : v4_event :=
  {| v4_bound := Some [cost]; v4_actual := [cost]; v4_add := [cost]; v4_margin := false |}.

(** Two candidates: the attempt of c1 costs 1 and the attempt of c2 costs 2, with used 4
    and limit 5. Play's shuffle picks c2, which does not fit, and play names the attempt.
    With the recorded pick, replay accepts the record. A replay that picks in the fixed
    order meets c1, which fits, and rejects the honest record. *)
Theorem nc_canonical_pick_rejects_an_honest_limit :
  admit_picked [5] [4] [attempt_event 2] = ([4], Some (attempt_event 2)) /\
  limit_check_picked [5] ([4], Some (attempt_event 2)) = true /\
  limit_check_picked [5] ([4], Some (attempt_event 1)) = false.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** A record that does not hold the pick names only the refused stage. The honest record
    (play picked c2, which does not fit) and a forged record (the proposer picked c1, which
    fits, and named it) are the same record, so every check of the record gives both the
    same verdict: it rejects the honest one or accepts the forged one. *)
Definition unpicked_record (record : list Z * option v4_event) : list Z * bool :=
  match record with
  | (used, Some _) => (used, true)
  | (used, None) => (used, false)
  end.

Theorem nc_unrecorded_pick_unverifiable :
  unpicked_record (admit_picked [5] [4] [attempt_event 2]) =
    unpicked_record ([4], Some (attempt_event 1)) /\
  v4_fits [5] [4] (attempt_event 2) = false /\
  v4_fits [5] [4] (attempt_event 1) = true /\
  forall check : list Z * bool -> bool,
    check (unpicked_record (admit_picked [5] [4] [attempt_event 2])) =
    check (unpicked_record ([4], Some (attempt_event 1))).
Proof.
  assert (unpicked_record (admit_picked [5] [4] [attempt_event 2]) =
          unpicked_record ([4], Some (attempt_event 1))) as same by (vm_compute; reflexivity).
  split; [exact same|]. split; [vm_compute; reflexivity|]. split; [vm_compute; reflexivity|].
  intros check. rewrite same. reflexivity.
Qed.

(** Added by the ca-canary merge of 2026-12-01 (DR-139 item 15; arbitration ARB4, Q4; lane K6):
    the replay of a record that names no limit. Each live operation of replay takes the next
    row of the record. A row that is left after the last live operation fails the completion
    check (Incomplete). A live operation without a row fails with Source, Unavailable or
    Deferral. Under [MarkUnrecorded], the fix of ARB4 (C1), the error marks the replay, and the
    completion check fails. Under [OmissionAsFailure], the code before the fix, the error
    becomes a user failure of the run, and the session completes. *)
Inductive unrecorded_rule := MarkUnrecorded | OmissionAsFailure.

Fixpoint replay_rows (rule : unrecorded_rule) (rows live : list v4_event) {struct live}
  : bool :=
  match live, rows with
  | [], [] => true
  | [], _ :: _ => false
  | _ :: rest, [] =>
      match rule with
      | MarkUnrecorded => false
      | OmissionAsFailure => replay_rows rule [] rest
      end
  | _ :: rest, _ :: later => replay_rows rule later rest
  end.

(** Play of two attempts, of costs 1 and 2, with used 0 and limit 5, admits both and names no
    limit. A proposer leaves out the row of the second attempt. The record names nothing and
    fits the limits, so the limit check accepts it: it is the record of a play of the first
    attempt alone, and no play of the two attempts makes it. Under OmissionAsFailure, replay
    meets the second attempt without a row and accepts the record. The fix rejects it, and it
    accepts the honest record. *)
Theorem nc_omission_as_failure_accepts_a_left_out_row :
  admit_picked [5] [0] [attempt_event 1; attempt_event 2] = ([3], None) /\
  admit_picked [5] [0] [attempt_event 1] = ([1], None) /\
  limit_check_picked [5] ([1], None) = true /\
  replay_rows OmissionAsFailure [attempt_event 1] [attempt_event 1; attempt_event 2] = true /\
  replay_rows MarkUnrecorded [attempt_event 1] [attempt_event 1; attempt_event 2] = false /\
  replay_rows MarkUnrecorded [attempt_event 1; attempt_event 2]
    [attempt_event 1; attempt_event 2] = true.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** The shapes of a row and the acceptance rules of journals V3 and V4. *)
Inductive intro_tag := IntroGranted | IntroAbsent.
Inductive comm_tag := CommNone | CommLinked | CommSourceOnly.
Inductive row_completion := RowStored | RowMatched | RowRejected.
Inductive row_kind := ProduceRow | ConsumeRow.
(** The limit of a record: none, or the kind of the named event (G withdraws OwnerTable). *)
Inductive limit_kind := NoLimit | LimitStart | LimitAttempt | LimitRefusal | LimitCommSource.

Record row_shape := {
  shape_kind : row_kind;
  shape_intro : intro_tag;
  shape_comm : comm_tag;
  shape_refusals : bool;
  shape_completion : row_completion
}.

Definition refusals_allowed (s : row_shape) : bool :=
  negb (shape_refusals s) ||
  match shape_kind s, shape_completion s with
  | ProduceRow, RowStored | ProduceRow, RowMatched | ConsumeRow, RowStored => true
  | _, _ => false
  end.

(** V3 has no Absent introduction and no SourceOnly COMM, and every row here that is
    Rejected has a granted introduction and no denied COMM, so V3 rejects it. *)
Definition v3_accepts (s : row_shape) : bool :=
  match shape_intro s, shape_comm s, shape_completion s with
  | IntroGranted, CommLinked, RowMatched => refusals_allowed s
  | IntroGranted, CommNone, RowStored => refusals_allowed s
  | _, _, _ => false
  end.

Definition truncation_allowed (limit : limit_kind) : bool :=
  match limit with
  | NoLimit => false
  | _ => true
  end.

(** V4 also accepts the three truncated states when the limit is set; only a produce may
    carry refusals in them (L1). *)
Definition v4_accepts (limit : limit_kind) (s : row_shape) : bool :=
  match shape_completion s with
  | RowRejected =>
      truncation_allowed limit &&
      match shape_intro s, shape_comm s with
      | IntroAbsent, CommNone => negb (shape_refusals s)
      | IntroGranted, CommNone | IntroGranted, CommSourceOnly =>
          implb (shape_refusals s)
            (match shape_kind s with ProduceRow => true | ConsumeRow => false end)
      | _, _ => false
      end
  | _ => v3_accepts s
  end.

(** V3 cannot encode any truncated state of play, and V4 accepts each of them. *)
Theorem nc_v3_cannot_encode_a_truncated_row :
  forall s, In s [ {| shape_kind := ConsumeRow; shape_intro := IntroAbsent;
                      shape_comm := CommNone; shape_refusals := false;
                      shape_completion := RowRejected |};
                   {| shape_kind := ProduceRow; shape_intro := IntroGranted;
                      shape_comm := CommNone; shape_refusals := true;
                      shape_completion := RowRejected |};
                   {| shape_kind := ProduceRow; shape_intro := IntroGranted;
                      shape_comm := CommSourceOnly; shape_refusals := true;
                      shape_completion := RowRejected |} ] ->
  v3_accepts s = false /\ v4_accepts LimitCommSource s = true.
Proof.
  intros s in_shapes. simpl in in_shapes.
  repeat (destruct in_shapes as [is_shape|in_shapes]; [subst s; split; reflexivity|]).
  contradiction.
Qed.

(** A row r on channel 0 finished before the named Start e on channel 0 started, so e has
    one predecessor edge and costs 2. With used 4 and limit 5, play refuses e. A replay that
    computes e's cost when it meets e, before it has run r, finds no edge and a cost of 1,
    which fits, and rejects the honest record. After the drain, the edge is there. *)
Definition start_cost (channels : list nat) (rows : list recorded_row) : Z :=
  1 + Z.of_nat (length (filter (fun edge => match edge with Some _ => true | None => false end)
                                (start_edges channels rows))).

Theorem nc_start_cost_at_meet_differs :
  let r := {| row_index := 1; row_channels := [0%nat]; row_joins := [] |} in
  start_cost [0%nat] [r] = 2 /\ start_cost [0%nat] [] = 1 /\
  4 + start_cost [0%nat] [r] > 5 /\ 4 + start_cost [0%nat] [] <= 5.
Proof. vm_compute. repeat split; discriminate. Qed.

(** The review's M1 scenario: limit 1,000,000, bound 100,000, overhead 10 and used 750,000.
    If a Refusal counts its source again, play admits the first source (850,000) and the
    refusal (950,010), and names the next CommSource (1,050,010). Replay counts the refused
    source once (850,010), where the next CommSource fits (950,010), so it rejects the
    honest record. When the Refusal takes over its source, play admits the next CommSource.
    *)
Definition m1_source : v4_event :=
  {| v4_bound := Some [100000]; v4_actual := [100000]; v4_add := [100000]; v4_margin := true |}.
Definition m1_attempt_test : v4_event :=
  {| v4_bound := Some [1]; v4_actual := [1]; v4_add := [0]; v4_margin := false |}.
Definition m1_refusal_counted_twice : v4_event :=
  {| v4_bound := Some [100010]; v4_actual := [100010]; v4_add := [100010]; v4_margin := true |}.
Definition m1_refusal : v4_event :=
  {| v4_bound := Some [10]; v4_actual := [10]; v4_add := [10]; v4_margin := true |}.

Theorem nc_source_counted_twice_rejects_an_honest_limit :
  admit_picked [1000000] [750000]
    [m1_source; m1_attempt_test; m1_refusal_counted_twice; m1_source] =
    ([950010], Some m1_source) /\
  limit_check_picked [1000000] ([850010], Some m1_source) = false /\
  admit_picked [1000000] [750000] [m1_source; m1_attempt_test; m1_refusal; m1_source] =
    ([950010], None).
Proof. vm_compute. repeat split; reflexivity. Qed.

(** A join x & x has two binds on one channel. Its source can hold two items in each list:
    9 entries. The deduplicated footprint count is 1, and B(1) has 5 entries, so the bound
    does not cover the source. B(2), from the bind count, does. *)
Definition repeated_join_source : comm_source :=
  {| source_binds := 2; source_distinct := 1; source_channels := 2; source_peeks := 2;
     source_produces := 2; source_repetitions := 2 |}.

Theorem nc_footprint_bound_under_repeats :
  source_well_formed repeated_join_source /\
  bound_entries (source_distinct repeated_join_source) < source_entries repeated_join_source /\
  source_entries repeated_join_source <= bound_entries (source_binds repeated_join_source).
Proof.
  unfold source_well_formed, bound_entries, source_entries, repeated_join_source; simpl.
  lia.
Qed.

(** *** L1: the truncations of a consume carry no refusals

    The stages at which a row is in progress in play, with the count of the refusals that it
    recorded. After its introduction, a row tries tuples: for each tuple its CommSource, its
    attempt and, when the owner refuses the tuple, its Refusal. After a Refusal a produce
    tries its next tuple. A consume completes Stored (rsp/rspace/ops_consume.rs:185-191), so
    it is no longer in progress. The sticky refusal truncates each row in progress at its
    current stage (F7). *)
Inductive row_stage := StageIntro | StageSource | StageAttempt | StageRefusal.

Record row_progress := {
  progress_kind : row_kind;
  progress_stage : row_stage;
  progress_refusals : nat
}.

Inductive progress_reached : row_progress -> Prop :=
| ProgressIntro : forall kind,
    progress_reached {| progress_kind := kind; progress_stage := StageIntro;
                   progress_refusals := 0%nat |}
| ProgressFirstSource : forall kind,
    progress_reached {| progress_kind := kind; progress_stage := StageIntro;
                   progress_refusals := 0%nat |} ->
    progress_reached {| progress_kind := kind; progress_stage := StageSource;
                   progress_refusals := 0%nat |}
| ProgressAttempt : forall kind refusals,
    progress_reached {| progress_kind := kind; progress_stage := StageSource;
                   progress_refusals := refusals |} ->
    progress_reached {| progress_kind := kind; progress_stage := StageAttempt;
                   progress_refusals := refusals |}
| ProgressRefusal : forall kind refusals,
    progress_reached {| progress_kind := kind; progress_stage := StageAttempt;
                   progress_refusals := refusals |} ->
    progress_reached {| progress_kind := kind; progress_stage := StageRefusal;
                   progress_refusals := refusals |}
| ProgressNextSource : forall refusals,
    progress_reached {| progress_kind := ProduceRow; progress_stage := StageRefusal;
                   progress_refusals := refusals |} ->
    progress_reached {| progress_kind := ProduceRow; progress_stage := StageSource;
                   progress_refusals := S refusals |}.

(** The row that the sticky refusal leaves: no introduction at the introduction stage, no
    COMM at a CommSource stage, and a SourceOnly COMM at an attempt or Refusal stage, with
    the refusals that it recorded, completed Rejected. *)
Definition truncated_shape (p : row_progress) : row_shape :=
  {| shape_kind := progress_kind p;
     shape_intro := match progress_stage p with StageIntro => IntroAbsent | _ => IntroGranted end;
     shape_comm := match progress_stage p with
                   | StageIntro | StageSource => CommNone
                   | StageAttempt | StageRefusal => CommSourceOnly
                   end;
     shape_refusals := negb (Nat.eqb (progress_refusals p) 0%nat);
     shape_completion := RowRejected |}.

Lemma consume_progress_has_no_refusals : forall p,
  progress_reached p -> progress_kind p = ConsumeRow -> progress_refusals p = 0%nat.
Proof.
  intros p in_play. induction in_play as [kind|kind _ _|kind refusals _ IH|kind refusals _ IH|
                                          refusals _ _];
    simpl; intros is_consume.
  - reflexivity.
  - reflexivity.
  - exact (IH is_consume).
  - exact (IH is_consume).
  - discriminate is_consume.
Qed.

Theorem consume_truncations_carry_no_refusals : forall p,
  progress_reached p -> progress_kind p = ConsumeRow ->
  shape_refusals (truncated_shape p) = false.
Proof.
  intros p in_play is_consume. unfold truncated_shape. simpl.
  rewrite (consume_progress_has_no_refusals p in_play is_consume). reflexivity.
Qed.

(** The check with the arm that L1 leaves out: it accepts refusals in a Rejected row of
    either kind. *)
Definition v4_accepts_consume_arm (limit : limit_kind) (s : row_shape) : bool :=
  match shape_completion s with
  | RowRejected =>
      truncation_allowed limit &&
      match shape_intro s, shape_comm s with
      | IntroAbsent, CommNone => negb (shape_refusals s)
      | IntroGranted, CommNone | IntroGranted, CommSourceOnly => true
      | _, _ => false
      end
  | _ => v3_accepts s
  end.

Definition consume_rejected_with_refusals : row_shape :=
  {| shape_kind := ConsumeRow; shape_intro := IntroGranted; shape_comm := CommSourceOnly;
     shape_refusals := true; shape_completion := RowRejected |}.

(** The arm accepts a Rejected consume with refusals, which no play makes, so a forged record
    can claim it. The check of the design rejects it. *)
Theorem nc_consume_rejected_refusals_widen_forgery :
  v4_accepts_consume_arm LimitCommSource consume_rejected_with_refusals = true /\
  v4_accepts LimitCommSource consume_rejected_with_refusals = false /\
  forall p, progress_reached p -> truncated_shape p <> consume_rejected_with_refusals.
Proof.
  split; [reflexivity|]. split; [reflexivity|].
  intros p in_play same.
  assert (progress_kind p = ConsumeRow) as is_consume by exact (f_equal shape_kind same).
  pose proof (consume_truncations_carry_no_refusals p in_play is_consume) as no_refusals.
  rewrite same in no_refusals. cbn in no_refusals. discriminate no_refusals.
Qed.

(** *** H1: the ticket comes before M7 rows 2-6

    After the CommSource is recorded, the COMM path takes the preparation ticket, constructs
    the observation (M7 rows 2-6) and prepares its charge. The ticket counts the pending
    preparations, [NativePreparationTicket { invalid, pending, published }]
    (nr/recording.rs:113-149): a refusal publishes it, and a ticket that is dropped without
    publication invalidates the recording. A step that fails after the ticket makes the
    preparation unpreparable: the event is named [Attempt{row, Comm}], the ticket is
    published, and the row keeps its source as COMM tag 2 and completes Rejected. A step that
    fails before the ticket returns an error. Then no event is named, and finish_operation
    rejects the row, which has a source and no COMM (nr/operations.rs:430-437). *)
Record pending_row := {
  pending_kind : row_kind;
  pending_comm : comm_tag;
  pending_refusals : bool
}.

(** finish_operation for a row in progress: under a limit it completes the row Rejected with
    the stages that it recorded; with no named event it is an error. *)
Definition finish_in_progress (limit : limit_kind) (p : pending_row) : option row_shape :=
  match limit with
  | NoLimit => None
  | _ => Some {| shape_kind := pending_kind p; shape_intro := IntroGranted;
                 shape_comm := pending_comm p; shape_refusals := pending_refusals p;
                 shape_completion := RowRejected |}
  end.

Record preparation_ticket := {
  ticket_invalid : bool;
  ticket_pending : nat;
  ticket_published : nat
}.

Definition no_ticket : preparation_ticket :=
  {| ticket_invalid := false; ticket_pending := 0%nat; ticket_published := 0%nat |}.

Definition take_ticket (t : preparation_ticket) : preparation_ticket :=
  {| ticket_invalid := ticket_invalid t; ticket_pending := S (ticket_pending t);
     ticket_published := ticket_published t |}.

Definition publish_ticket (t : preparation_ticket) : preparation_ticket :=
  {| ticket_invalid := ticket_invalid t; ticket_pending := Nat.pred (ticket_pending t);
     ticket_published := S (ticket_published t) |}.

Definition recording_valid (t : preparation_ticket) : bool :=
  negb (ticket_invalid t) && Nat.eqb (ticket_pending t) 0%nat.

Inductive comm_path_step := StepTicket | StepConstruct | StepPrepare.

Definition comm_step_eqb (a b : comm_path_step) : bool :=
  match a, b with
  | StepTicket, StepTicket | StepConstruct, StepConstruct | StepPrepare, StepPrepare => true
  | _, _ => false
  end.

Inductive comm_path_result :=
| PathPrepared (ticket : preparation_ticket)
| PathUnpreparable (limit : limit_kind) (row : option row_shape) (ticket : preparation_ticket)
| PathHalted (row : pending_row) (ticket : preparation_ticket).

(** The COMM path runs its steps in order, and the step [failing] fails. *)
Fixpoint run_comm_path (steps : list comm_path_step) (failing : comm_path_step)
  (taken : bool) (ticket : preparation_ticket) (p : pending_row) : comm_path_result :=
  match steps with
  | [] => PathPrepared ticket
  | StepTicket :: rest => run_comm_path rest failing true (take_ticket ticket) p
  | step :: rest =>
      if comm_step_eqb step failing
      then if taken
           then PathUnpreparable LimitAttempt (finish_in_progress LimitAttempt p)
                  (publish_ticket ticket)
           else PathHalted p ticket
      else run_comm_path rest failing taken ticket p
  end.

(** H1 takes the ticket first. Today the construction runs before the ticket. *)
Definition h1_order : list comm_path_step := [StepTicket; StepConstruct; StepPrepare].
Definition today_order : list comm_path_step := [StepConstruct; StepTicket; StepPrepare].

Definition source_only_row (kind : row_kind) (refusals : bool) : row_shape :=
  {| shape_kind := kind; shape_intro := IntroGranted; shape_comm := CommSourceOnly;
     shape_refusals := refusals; shape_completion := RowRejected |}.

(** With the order of H1, a failure of the construction or of the preparation gives a named
    Attempt, a published ticket and a valid recording. The row keeps its source as COMM tag 2,
    and the check accepts it (only a produce has refusals in it, L1). *)
Theorem unpreparable_after_ticket_publishes : forall failing kind refusals,
  failing <> StepTicket ->
  (refusals = true -> kind = ProduceRow) ->
  exists ticket,
    run_comm_path h1_order failing false no_ticket
      {| pending_kind := kind; pending_comm := CommSourceOnly; pending_refusals := refusals |} =
      PathUnpreparable LimitAttempt (Some (source_only_row kind refusals)) ticket /\
    recording_valid ticket = true /\ ticket_published ticket = 1%nat /\
    v4_accepts LimitAttempt (source_only_row kind refusals) = true.
Proof.
  intros failing kind refusals not_ticket produce_only.
  assert (v4_accepts LimitAttempt (source_only_row kind refusals) = true) as accepted.
  { destruct refusals.
    - rewrite (produce_only eq_refl). reflexivity.
    - destruct kind; reflexivity. }
  exists (publish_ticket (take_ticket no_ticket)).
  split; [|split; [reflexivity|split; [reflexivity|exact accepted]]].
  destruct failing.
  - exfalso. apply not_ticket. reflexivity.
  - reflexivity.
  - reflexivity.
Qed.

(** Today the construction runs before the ticket. Its failure returns an error with no
    named event and no ticket, and finish_operation rejects the row, which has a source and
    no COMM, so play halts. *)
Theorem nc_prepare_error_before_ticket_halts : forall p,
  pending_comm p = CommSourceOnly ->
  run_comm_path today_order StepConstruct false no_ticket p = PathHalted p no_ticket /\
  finish_in_progress NoLimit p = None.
Proof. intros p has_source. split; reflexivity. Qed.
