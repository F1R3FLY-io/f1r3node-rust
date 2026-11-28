From Stdlib Require Import Arith.PeanoNat Lists.List.
Import ListNotations.

Definition rows (A : Type) := nat -> option A.

Definition put {A} (db : rows A) (key : nat) (value : A) : rows A :=
  fun query => if Nat.eqb query key then Some value else db query.

Definition overlay {A} (db changes : rows A) : rows A :=
  fun key => match changes key with Some value => Some value | None => db key end.

Section Batch.
  Context {Item Row : Type}.
  Variable edit : nat -> Item -> option Row -> option Row.

  Definition reference_step (db : rows Row) (item : nat * Item) : rows Row :=
    let '(key, value) := item in
    match edit key value (db key) with
    | Some result => put db key result
    | None => db
    end.

  Definition stage_step (db changes : rows Row) (item : nat * Item) : rows Row :=
    let '(key, value) := item in
    match edit key value (overlay db changes key) with
    | Some result => put changes key result
    | None => changes
    end.

  Definition staged (db : rows Row) (items : list (nat * Item)) : rows Row :=
    fold_left (stage_step db) items (fun _ => None).

  Definition batch (db : rows Row) (items : list (nat * Item)) : rows Row :=
    overlay db (staged db items).

  Definition reference (db : rows Row) (items : list (nat * Item)) : rows Row :=
    fold_left reference_step items db.

  Lemma staging_agrees :
    forall items db changes sequential,
      (forall key, overlay db changes key = sequential key) ->
      forall key,
        overlay db (fold_left (stage_step db) items changes) key =
        reference sequential items key.
  Proof.
    unfold reference.
    induction items as [|[key value] items IH]; intros db changes sequential Heq query.
    - apply Heq.
    - cbn [fold_left]. apply IH. intros k.
      cbn [stage_step reference_step]. rewrite (Heq key).
      destruct (edit key value (sequential key)); [|apply Heq].
      unfold overlay, put. destruct (Nat.eqb k key); [reflexivity|apply Heq].
  Qed.

  Theorem batch_matches_reference :
    forall items db sequential,
      (forall key, db key = sequential key) ->
      forall key, batch db items key = reference sequential items key.
  Proof.
    intros. unfold batch, staged. now apply staging_agrees.
  Qed.

  Lemma untouched_stays_clean :
    forall items db changes key,
      ~ In key (map fst items) ->
      fold_left (stage_step db) items changes key = changes key.
  Proof.
    induction items as [|[target value] items IH]; intros db changes key Hnone.
    - reflexivity.
    - cbn [fold_left]. rewrite IH.
      + assert (Hneq : key <> target) by (intro H; apply Hnone; left; auto).
        cbn [stage_step]. destruct (edit target value (overlay db changes target));
          [unfold put; apply Nat.eqb_neq in Hneq; now rewrite Hneq|reflexivity].
      + intro H. apply Hnone. now right.
  Qed.

  Definition dirty_keys (db : rows Row) (items : list (nat * Item)) : list nat :=
    filter (fun key => match staged db items key with Some _ => true | None => false end)
      (nodup Nat.eq_dec (map fst items)).

  Theorem dirty_rows_once :
    forall db items,
      NoDup (dirty_keys db items) /\
      forall key, In key (dirty_keys db items) <-> exists row, staged db items key = Some row.
  Proof.
    intros db items. unfold dirty_keys. split.
    - apply NoDup_filter, NoDup_nodup.
    - intros key. rewrite filter_In, nodup_In. split.
      + intros [_ Hdirty]. destruct (staged db items key); eauto. discriminate.
      + intros [row Hrow]. rewrite Hrow. split; [|reflexivity].
        destruct (in_dec Nat.eq_dec key (map fst items)); [assumption|].
        unfold staged in Hrow. rewrite untouched_stays_clean in Hrow by assumption.
        discriminate.
  Qed.
End Batch.
