From Stdlib Require Import List PeanoNat.
From CostAccountedRho Require Import EpochBoundHistoryIndex.
Import ListNotations.

Module MergerEpochJoinRows.
Section Rows.
Context {Raw Channels Error : Type}.
Variable decode : epoch -> Raw -> Error + Channels.
Variable route_keys : epoch -> Channels -> Error + list nat.

Fixpoint decode_rows (version : epoch) (rows : list Raw)
    : Error + list (Raw * Channels) :=
  match rows with
  | [] => inr []
  | raw :: rest =>
      match decode version raw with
      | inl error => inl error
      | inr channels =>
          match decode_rows version rest with
          | inl error => inl error
          | inr values => inr ((raw, channels) :: values)
          end
      end
  end.

Fixpoint select_row (version : epoch) (expected : list nat)
    (values : list (Raw * Channels)) : Error + option Raw :=
  match values with
  | [] => inr None
  | (raw, channels) :: rest =>
      match route_keys version channels with
      | inl error => inl error
      | inr keys =>
          if list_eq_dec Nat.eq_dec keys expected
          then inr (Some raw)
          else select_row version expected rest
      end
  end.

Definition lookup (version : epoch) (expected : list nat)
    (pre post : list Raw) : Error + option Raw :=
  match decode_rows version pre with
  | inl error => inl error
  | inr before =>
      match decode_rows version post with
      | inl error => inl error
      | inr after => select_row version expected (before ++ after)
      end
  end.

Definition nonmatch (version : epoch) (expected : list nat)
    (value : Raw * Channels) : Prop :=
  exists keys, route_keys version (snd value) = inr keys /\ keys <> expected.

Theorem decode_rows_preserve_exact_raw_order : forall version rows values,
  decode_rows version rows = inr values -> map fst values = rows.
Proof.
  intros version rows. induction rows as [|raw rest IH]; intros values success; simpl in success.
  - inversion success. reflexivity.
  - destruct (decode version raw) as [error|channels] eqn:decoded; try discriminate.
    destruct (decode_rows version rest) as [error|tail] eqn:remaining; try discriminate.
    inversion success; subst. simpl. f_equal. apply IH. reflexivity.
Qed.

Theorem decode_rows_retain_association : forall version rows values raw channels,
  decode_rows version rows = inr values -> In (raw, channels) values ->
  decode version raw = inr channels.
Proof.
  intros version rows. induction rows as [|head rest IH]; intros values raw channels success member; simpl in success.
  - inversion success; subst. contradiction.
  - destruct (decode version head) as [error|value] eqn:decoded; try discriminate.
    destruct (decode_rows version rest) as [error|tail] eqn:remaining; try discriminate.
    inversion success; subst. simpl in member. destruct member as [same|member].
    + inversion same; subst. exact decoded.
    + eapply IH; eauto.
Qed.

Theorem decode_error_after_valid_prefix : forall version prefix values raw suffix error,
  decode_rows version prefix = inr values -> decode version raw = inl error ->
  decode_rows version (prefix ++ raw :: suffix) = inl error.
Proof.
  intros version prefix. induction prefix as [|head rest IH]; intros values raw suffix error success failed.
  - simpl. rewrite failed. reflexivity.
  - simpl in success |- *.
    destruct (decode version head) as [problem|channels] eqn:decoded; try discriminate.
    destruct (decode_rows version rest) as [problem|tail] eqn:remaining; try discriminate.
    rewrite (IH tail raw suffix error eq_refl failed). reflexivity.
Qed.

Theorem selection_is_first_routed_match : forall version expected values raw,
  select_row version expected values = inr (Some raw) ->
  exists prefix channels suffix,
    values = prefix ++ (raw, channels) :: suffix /\
    Forall (nonmatch version expected) prefix /\
    route_keys version channels = inr expected.
Proof.
  intros version expected values. induction values as [|[head channels] rest IH]; intros raw success; simpl in success.
  - discriminate.
  - destruct (route_keys version channels) as [error|keys] eqn:routed; try discriminate.
    destruct (list_eq_dec Nat.eq_dec keys expected) as [same|different].
    + subst keys. inversion success; subst raw. exists [], channels, rest. repeat split; auto.
    + destruct (IH raw success) as [prefix [value [suffix [shape [earlier selected]]]]].
      exists ((head, channels) :: prefix), value, suffix. split.
      * simpl. rewrite shape. reflexivity.
      * split; auto. constructor; auto. exists keys. auto.
Qed.

Theorem selection_none_iff_no_match : forall version expected values,
  select_row version expected values = inr None <->
  Forall (nonmatch version expected) values.
Proof.
  intros version expected values. induction values as [|[raw channels] rest IH]; simpl.
  - split; auto.
  - destruct (route_keys version channels) as [error|keys] eqn:routed.
    + split; [discriminate|]. intro all. inversion all as [|head tail first later].
      destruct first as [actual [same _]]. simpl in same. rewrite routed in same. discriminate.
    + destruct (list_eq_dec Nat.eq_dec keys expected) as [same|different].
      * split; [discriminate|]. intro all. inversion all as [|head tail first later].
        destruct first as [actual [equal unequal]]. simpl in equal.
        rewrite routed in equal. inversion equal; subst actual. contradiction.
      * rewrite IH. split.
        -- intro later. constructor; auto. exists keys. auto.
        -- intro all. inversion all; auto.
Qed.

Theorem routing_error_after_nonmatches : forall version expected prefix raw channels suffix error,
  Forall (nonmatch version expected) prefix ->
  route_keys version channels = inl error ->
  select_row version expected (prefix ++ (raw, channels) :: suffix) = inl error.
Proof.
  intros version expected prefix. induction prefix as [|[head value] rest IH]; intros raw channels suffix error earlier failed.
  - simpl. rewrite failed. reflexivity.
  - inversion earlier as [|head' rest' first later]; subst.
    destruct first as [keys [routed different]]. simpl in routed. simpl.
    rewrite routed. destruct (list_eq_dec Nat.eq_dec keys expected); [contradiction|].
    apply IH; auto.
Qed.

Theorem eager_late_post_failure : forall version expected pre post values error,
  decode_rows version pre = inr values -> decode_rows version post = inl error ->
  lookup version expected pre post = inl error.
Proof. intros. unfold lookup. rewrite H, H0. reflexivity. Qed.

Theorem successful_lookup_retains_original_bytes_and_same_epoch :
  forall version expected pre post raw,
  lookup version expected pre post = inr (Some raw) ->
  exists channels, In raw (pre ++ post) /\ decode version raw = inr channels /\
    route_keys version channels = inr expected.
Proof.
  intros version expected pre post raw success. unfold lookup in success.
  destruct (decode_rows version pre) as [error|before] eqn:decoded_pre; try discriminate.
  destruct (decode_rows version post) as [error|after] eqn:decoded_post; try discriminate.
  destruct (selection_is_first_routed_match version expected (before ++ after) raw success)
    as [prefix [channels [suffix [shape [earlier routed]]]]].
  assert (member : In (raw, channels) (before ++ after)).
  { rewrite shape. apply in_or_app. right. left. reflexivity. }
  exists channels. split.
  - pose proof (decode_rows_preserve_exact_raw_order version pre before decoded_pre) as left_raw.
    pose proof (decode_rows_preserve_exact_raw_order version post after decoded_post) as right_raw.
    rewrite <- left_raw, <- right_raw, <- map_app. change (In (fst (raw, channels)) (map fst (before ++ after))).
    apply in_map. exact member.
  - split; auto. apply in_app_iff in member. destruct member as [left|right].
    + exact (decode_rows_retain_association version pre before raw channels decoded_pre left).
    + exact (decode_rows_retain_association version post after raw channels decoded_post right).
Qed.

End Rows.
End MergerEpochJoinRows.

Print Assumptions MergerEpochJoinRows.decode_rows_preserve_exact_raw_order.
Print Assumptions MergerEpochJoinRows.decode_rows_retain_association.
Print Assumptions MergerEpochJoinRows.decode_error_after_valid_prefix.
Print Assumptions MergerEpochJoinRows.selection_is_first_routed_match.
Print Assumptions MergerEpochJoinRows.selection_none_iff_no_match.
Print Assumptions MergerEpochJoinRows.routing_error_after_nonmatches.
Print Assumptions MergerEpochJoinRows.eager_late_post_failure.
Print Assumptions MergerEpochJoinRows.successful_lookup_retains_original_bytes_and_same_epoch.
