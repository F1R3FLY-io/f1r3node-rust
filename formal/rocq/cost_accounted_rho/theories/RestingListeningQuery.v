From Stdlib Require Import List Bool PeanoNat.
From CostAccountedRho Require Import RestingCommObserver EpochBoundHistoryIndex.
Import ListNotations.

Module RestingListeningQuery.
Module R := RestingCommObserver.RestingCommObserver.

Definition selected (query consume ordered_producers : list nat) : bool :=
  if list_eq_dec Nat.eq_dec consume query then true
  else match query with
       | [channel] => existsb (Nat.eqb channel) ordered_producers
       | _ => false
       end.

Theorem selection_is_exact : forall query consume ordered_producers,
  selected query consume ordered_producers = true <->
  consume = query \/
  exists channel, query = [channel] /\ In channel ordered_producers.
Proof.
  intros query consume ordered_producers. unfold selected.
  destruct (list_eq_dec Nat.eq_dec consume query) as [same|different].
  - split; auto.
  - destruct query as [|channel [|next rest]]; simpl.
    + split; [discriminate|]. intros [same|[key [same _]]]; congruence.
    + rewrite existsb_exists. split.
      * intros [key [present equal]]. apply Nat.eqb_eq in equal.
        subst key. right. exists channel. auto.
      * intros [same|[key [same present]]]; [contradiction|].
        inversion same; subst key. exists channel. split; auto.
        apply Nat.eqb_refl.
    + split; [discriminate|]. intros [same|[key [same _]]]; congruence.
Qed.

Theorem selected_singleton_producer_is_visible : forall channel consume producers,
  In channel producers -> selected [channel] consume producers = true.
Proof.
  intros. apply selection_is_exact. right. exists channel. auto.
Qed.

Theorem nonsingleton_uses_exact_consume_group : forall query consume producers,
  (forall channel, query <> [channel]) ->
  (selected query consume producers = true <-> consume = query).
Proof.
  intros query consume producers nonsingleton. rewrite selection_is_exact.
  split; [intros [same|[channel [same _]]]; auto|auto].
  exfalso. exact (nonsingleton channel same).
Qed.

Inductive QueryError (E : Type) :=
| EpochRefused
| ChannelError (error : E).

Arguments EpochRefused {E}.
Arguments ChannelError {E} error.

Definition observe {E} (version : epoch) (event : R.RestingEvent)
    (consume ordered_producers : list nat) (routed : E + list nat)
    : QueryError E + (R.RestingEvent * bool) :=
  match version with
  | Legacy | CostV1 => inl EpochRefused
  | CostV2 =>
      match routed with
      | inl error => inl (ChannelError error)
      | inr query => inr (event, selected query consume ordered_producers)
      end
  end.

Theorem old_epoch_refuses_before_selection : forall E event consume producers
    (routed : E + list nat),
  observe Legacy event consume producers routed = inl EpochRefused /\
  observe CostV1 event consume producers routed = inl EpochRefused.
Proof. intros; split; reflexivity. Qed.

Theorem channel_error_is_preserved : forall E event consume producers (error : E),
  observe CostV2 event consume producers (inl error) =
    inl (ChannelError error).
Proof. reflexivity. Qed.

Theorem successful_query_preserves_event_and_selection :
  forall E version event consume producers (routed : E + list nat) result,
  observe version event consume producers routed = inr result ->
  exists query, version = CostV2 /\ routed = inr query /\
    result = (event, selected query consume producers).
Proof.
  intros E version event consume producers routed result success.
  destruct version; try discriminate.
  destruct routed as [error|query]; try discriminate.
  inversion success; subst. exists query. auto.
Qed.

End RestingListeningQuery.

Print Assumptions RestingListeningQuery.selection_is_exact.
Print Assumptions RestingListeningQuery.selected_singleton_producer_is_visible.
Print Assumptions RestingListeningQuery.nonsingleton_uses_exact_consume_group.
Print Assumptions RestingListeningQuery.old_epoch_refuses_before_selection.
Print Assumptions RestingListeningQuery.channel_error_is_preserved.
Print Assumptions RestingListeningQuery.successful_query_preserves_event_and_selection.
