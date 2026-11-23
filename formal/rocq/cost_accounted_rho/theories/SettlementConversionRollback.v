From Stdlib Require Import Bool.Bool.

Module SettlementConversionRollback.

Section Composition.
  Context {State Value Error : Type}.

  Definition restore_on_error
      (after : State) (action : Value + Error)
      (restore : State -> State * (unit + Error))
      : State * (Value + Error) :=
    match action with
    | inl value => (after, inl value)
    | inr error =>
        let '(restored, result) := restore after in
        match result with
        | inl _ => (restored, inr error)
        | inr restore_error => (restored, inr restore_error)
        end
    end.

  Theorem successful_action_is_unchanged : forall after value restore,
    restore_on_error after (inl value) restore = (after, inl value).
  Proof. reflexivity. Qed.

  Theorem successful_action_is_independent_of_restore :
    forall after value first second,
      restore_on_error after (inl value) first =
      restore_on_error after (inl value) second.
  Proof. reflexivity. Qed.

  Theorem successful_restore_preserves_original_error :
    forall after baseline error restore,
      restore after = (baseline, inl tt) ->
      restore_on_error after (inr error) restore = (baseline, inr error).
  Proof. intros. unfold restore_on_error. now rewrite H. Qed.

  Theorem failed_restore_returns_its_error :
    forall after partial error restore_error restore,
      restore after = (partial, inr restore_error) ->
      restore_on_error after (inr error) restore = (partial, inr restore_error).
  Proof. intros. unfold restore_on_error. now rewrite H. Qed.

  Theorem failed_action_cannot_publish_success :
    forall after error restore final value,
      restore_on_error after (inr error) restore <> (final, inl value).
  Proof.
    intros. unfold restore_on_error.
    destruct (restore after) as [state [done|failure]]; discriminate.
  Qed.

  Theorem published_success_requires_same_successful_action :
    forall after action restore final value,
      restore_on_error after action restore = (final, inl value) ->
      action = inl value /\ final = after.
  Proof.
    intros after [accepted|error] restore final value H.
    - simpl in H. inversion H. auto.
    - exfalso. eapply failed_action_cannot_publish_success. exact H.
  Qed.

  Theorem restoration_preserves_observation_under_its_premise :
    forall (Observation : Type) (observe : State -> Observation)
      after restored error restore,
      restore after = (restored, inl tt) ->
      observe restored = observe after ->
      observe (fst (restore_on_error after (inr error) restore)) = observe after.
  Proof.
    intros. rewrite (successful_restore_preserves_original_error _ _ _ _ H).
    exact H0.
  Qed.

  Definition finish_soft_transaction
      (checkpoint after : State) (action : (Value * bool) + Error)
      : State * (Value + Error) :=
    match action with
    | inl (value, true) => (after, inl value)
    | inl (value, false) => (checkpoint, inl value)
    | inr error => (checkpoint, inr error)
    end.

  Theorem soft_success_preserves_action_state : forall checkpoint after value,
    finish_soft_transaction checkpoint after (inl (value, true)) =
    (after, inl value).
  Proof. reflexivity. Qed.

  Theorem soft_false_restores_checkpoint_and_returns_value :
    forall checkpoint after value,
      finish_soft_transaction checkpoint after (inl (value, false)) =
      (checkpoint, inl value).
  Proof. reflexivity. Qed.

  Theorem soft_error_restores_checkpoint_and_original_error :
    forall checkpoint after error,
      finish_soft_transaction checkpoint after (inr error) =
      (checkpoint, inr error).
  Proof. reflexivity. Qed.
End Composition.

Print Assumptions successful_action_is_unchanged.
Print Assumptions successful_action_is_independent_of_restore.
Print Assumptions successful_restore_preserves_original_error.
Print Assumptions failed_restore_returns_its_error.
Print Assumptions failed_action_cannot_publish_success.
Print Assumptions published_success_requires_same_successful_action.
Print Assumptions restoration_preserves_observation_under_its_premise.
Print Assumptions soft_success_preserves_action_state.
Print Assumptions soft_false_restores_checkpoint_and_returns_value.
Print Assumptions soft_error_restores_checkpoint_and_original_error.

End SettlementConversionRollback.
