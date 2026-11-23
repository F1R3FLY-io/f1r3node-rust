From Stdlib Require Import List Bool.
Import ListNotations.

Module MergerEmptyConsume.
Section Guard.
Context {Key Error Value : Type}.
Variable empty_error : Error.

Definition empty_group (group : list Key) : bool :=
  match group with [] => true | _ :: _ => false end.

Definition guarded (groups : list (list Key))
    (worker : list (list Key) -> Error + Value) : Error + Value :=
  if existsb empty_group groups then inl empty_error else worker groups.

Theorem has_empty_exact : forall groups,
  existsb empty_group groups = true <-> In [] groups.
Proof.
  intros groups. rewrite existsb_exists. split.
  - intros [group [member empty]]. destruct group; [exact member|discriminate].
  - intro member. exists []. split; auto.
Qed.

Theorem empty_group_refuses_without_worker : forall groups worker,
  In [] groups -> guarded groups worker = inl empty_error.
Proof.
  intros groups worker member. unfold guarded.
  apply has_empty_exact in member. rewrite member. reflexivity.
Qed.

Theorem nonempty_groups_preserve_worker : forall groups worker,
  ~ In [] groups -> guarded groups worker = worker groups.
Proof.
  intros groups worker valid. unfold guarded.
  destruct (existsb empty_group groups) eqn:found; auto.
  apply has_empty_exact in found. contradiction.
Qed.

Theorem successful_guard_has_no_empty_group : forall groups worker value,
  guarded groups worker = inr value ->
  ~ In [] groups /\ worker groups = inr value.
Proof.
  intros groups worker value success.
  destruct (existsb empty_group groups) eqn:found.
  - unfold guarded in success. rewrite found in success. discriminate.
  - split.
    + intro member. apply has_empty_exact in member. congruence.
    + unfold guarded in success. rewrite found in success. exact success.
Qed.
End Guard.
End MergerEmptyConsume.

Print Assumptions MergerEmptyConsume.has_empty_exact.
Print Assumptions MergerEmptyConsume.empty_group_refuses_without_worker.
Print Assumptions MergerEmptyConsume.nonempty_groups_preserve_worker.
Print Assumptions MergerEmptyConsume.successful_guard_has_no_empty_group.
