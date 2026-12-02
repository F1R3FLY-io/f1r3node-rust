(** * The replay cell view of the REV natives

    Added by the ca-canary merge of 2026-11-25 (DR-139, step 5, recording
    format V4 and the cell view). This is the Rocq counterpart of
    [NativeCellView.tla]: section 9.8 of the recording-format design
    (lanes/I/recfmt-design.md, "REV natives in native replay") and finding
    V1 of its review (lanes/I/recfmt-review.md; decided in
    lanes/coordinator/recfmt-arbitration.md).

    A store maps each channel to an entry: [Some l] is cached data, and
    [None] is no entry, which reads as the history value at the pre-state.
    The HotStore of play (rspace++ hot_store.rs:620-697) and the view of
    the replay session (design 9.1(a); native_store.rs:304-336, :803-806,
    :911-920) both run on this representation.

    Results:
    - [view_put_is_cons]: the put of the view prepends, as the HotStore
      put does ([insert(0, d)], hot_store.rs:643-662).
    - [view_remove_is_remove_nth]: the remove of the view removes the
      datum at the index, after the bounds check of the HotStore
      (hot_store.rs:664-697).
    - [view_ops_match_hot_store]: every sequence of gets, puts and removes
      gives the same stores and the same results through the view and
      through the HotStore.
    - [restore_undoes_cells]: the view writes the data map of the session,
      which the checkpoint covers (nsess.rs:225-288), so a restore undoes
      the cell writes.
    - [idempotent_warm_keeps_the_present_entry] (V1): the warm step of the
      view keeps an entry that is present, returns it and leaves the store
      unchanged; two first reads of one channel read the same data.
    - Negative controls: [nc_strict_fill_fails_on_a_present_key] (today's
      cold fill, insert_new, native_index.rs:86-104, fails when a second
      first read finds the key), [nc_append_view_misremoves] (a view whose
      put appends removes another datum) and
      [nc_separate_store_misses_the_reservation] (a hold on a store other
      than the view leaves the natives of replay without the hold). *)

From Stdlib Require Import List Arith Lia Bool PeanoNat.
Import ListNotations.

Definition channel := nat.
Definition datum := nat.
Definition history := channel -> list datum.
Definition store := channel -> option (list datum).

Definition update (s : store) (c : channel) (v : option (list datum)) : store :=
  fun x => if Nat.eq_dec x c then v else s x.

(** The data that a store gives for a channel. *)
Definition eff (h : history) (s : store) (c : channel) : list datum :=
  match s c with
  | Some l => l
  | None => h c
  end.

Definition store_eq (s1 s2 : store) : Prop := forall c, s1 c = s2 c.

Lemma update_here : forall s c v, update s c v c = v.
Proof.
  intros s c v. unfold update. destruct (Nat.eq_dec c c) as [_ | Hne].
  - reflexivity.
  - exfalso. apply Hne. reflexivity.
Qed.

Lemma update_elsewhere : forall s c v x, x <> c -> update s c v x = s x.
Proof.
  intros s c v x Hx. unfold update. destruct (Nat.eq_dec x c) as [Heq | _].
  - exfalso. apply Hx. exact Heq.
  - reflexivity.
Qed.

(** [remove_datum] at the 0-based index [i]. *)
Fixpoint remove_nth (i : nat) (l : list datum) : list datum :=
  match i, l with
  | _, [] => []
  | 0, _ :: rest => rest
  | S k, x :: rest => x :: remove_nth k rest
  end.

(** ** The HotStore of play *)

(** A cold get inserts the history value (hot_store.rs:620-634). *)
Definition hot_get (h : history) (s : store) (c : channel)
  : store * list datum :=
  match s c with
  | Some l => (s, l)
  | None => (update s c (Some (h c)), h c)
  end.

(** put inserts at index 0 (hot_store.rs:643-662). *)
Definition hot_put (h : history) (s : store) (c : channel) (d : datum)
  : store :=
  match s c with
  | Some l => update s c (Some (d :: l))
  | None => update s c (Some (d :: h c))
  end.

(** remove_datum checks the bounds, then removes at the index. A cold
    entry is filled from the history in both cases (hot_store.rs:664-697). *)
Definition hot_remove (h : history) (s : store) (c : channel) (i : nat)
  : store * bool :=
  match s c with
  | Some l =>
      if i <? length l then (update s c (Some (remove_nth i l)), true)
      else (s, false)
  | None =>
      if i <? length (h c) then (update s c (Some (remove_nth i (h c))), true)
      else (update s c (Some (h c)), false)
  end.

(** ** The view of the replay session *)

(** The warm step under the write guard (the fix of V1): an entry that is
    present is kept; otherwise the history value is inserted. *)
Definition warm (h : history) (s : store) (c : channel) : store :=
  match s c with
  | Some _ => s
  | None => update s c (Some (h c))
  end.

Definition view_get (h : history) (s : store) (c : channel)
  : store * list datum :=
  (warm h s c, eff h (warm h s c) c).

Definition view_put (h : history) (s : store) (c : channel) (d : datum)
  : store :=
  update (warm h s c) c (Some (d :: eff h (warm h s c) c)).

Definition view_remove (h : history) (s : store) (c : channel) (i : nat)
  : store * bool :=
  if i <? length (eff h (warm h s c) c)
  then (update (warm h s c) c (Some (remove_nth i (eff h (warm h s c) c))), true)
  else (warm h s c, false).

(** Today's cold fill: [insert_new] returns BugFoundError (here [None])
    for a key that is present (native_index.rs:86-104). *)
Definition insert_new (s : store) (c : channel) (v : list datum)
  : option store :=
  match s c with
  | Some _ => None
  | None => Some (update s c (Some v))
  end.

Lemma eff_warm : forall h s c, eff h (warm h s c) c = eff h s c.
Proof.
  intros h s c. unfold warm, eff.
  destruct (s c) as [l |] eqn:Hs.
  - rewrite Hs. reflexivity.
  - rewrite update_here. reflexivity.
Qed.

Lemma warm_elsewhere : forall h s c x, x <> c -> warm h s c x = s x.
Proof.
  intros h s c x Hx. unfold warm.
  destruct (s c) as [l |].
  - reflexivity.
  - apply update_elsewhere. exact Hx.
Qed.

(** ** The view operations *)

Theorem view_put_is_cons :
  forall h s c d,
    eff h (view_put h s c d) c = d :: eff h s c /\
    (forall x, x <> c -> view_put h s c d x = s x).
Proof.
  intros h s c d. split.
  - unfold view_put, eff at 1. rewrite update_here. rewrite eff_warm.
    reflexivity.
  - intros x Hx. unfold view_put.
    rewrite update_elsewhere by exact Hx.
    apply warm_elsewhere. exact Hx.
Qed.

Theorem view_remove_is_remove_nth :
  forall h s c i,
    (i < length (eff h s c) ->
       exists s',
         view_remove h s c i = (s', true) /\
         eff h s' c = remove_nth i (eff h s c) /\
         (forall x, x <> c -> s' x = s x)) /\
    (length (eff h s c) <= i -> snd (view_remove h s c i) = false).
Proof.
  intros h s c i. split.
  - intros Hi.
    exists (update (warm h s c) c (Some (remove_nth i (eff h (warm h s c) c)))).
    unfold view_remove. rewrite eff_warm.
    assert (Hlt : (i <? length (eff h s c)) = true)
      by (apply Nat.ltb_lt; exact Hi).
    rewrite Hlt. split; [reflexivity |]. split.
    + unfold eff at 1. rewrite update_here. reflexivity.
    + intros x Hx. rewrite update_elsewhere by exact Hx.
      apply warm_elsewhere. exact Hx.
  - intros Hi. unfold view_remove. rewrite eff_warm.
    assert (Hge : (i <? length (eff h s c)) = false)
      by (apply Nat.ltb_ge; exact Hi).
    rewrite Hge. reflexivity.
Qed.

(** ** Sequences of operations *)

Inductive op : Type :=
  | Get (c : channel)
  | Put (c : channel) (d : datum)
  | Remove (c : channel) (i : nat).

Inductive result : Type :=
  | Read (l : list datum)
  | Done
  | Failed.

Definition hot_step (h : history) (s : store) (o : op) : store * result :=
  match o with
  | Get c => (fst (hot_get h s c), Read (snd (hot_get h s c)))
  | Put c d => (hot_put h s c d, Done)
  | Remove c i =>
      (fst (hot_remove h s c i),
       if snd (hot_remove h s c i) then Done else Failed)
  end.

Definition view_step (h : history) (s : store) (o : op) : store * result :=
  match o with
  | Get c => (fst (view_get h s c), Read (snd (view_get h s c)))
  | Put c d => (view_put h s c d, Done)
  | Remove c i =>
      (fst (view_remove h s c i),
       if snd (view_remove h s c i) then Done else Failed)
  end.

Fixpoint run (step : store -> op -> store * result) (s : store)
  (ops : list op) : store * list result :=
  match ops with
  | [] => (s, [])
  | o :: rest =>
      (fst (run step (fst (step s o)) rest),
       snd (step s o) :: snd (run step (fst (step s o)) rest))
  end.

Lemma update_congr :
  forall s1 s2 c v, store_eq s1 s2 -> store_eq (update s1 c v) (update s2 c v).
Proof.
  intros s1 s2 c v Heq x. unfold update.
  destruct (Nat.eq_dec x c); [reflexivity | apply Heq].
Qed.

Lemma update_shadow :
  forall s c v w, store_eq (update (update s c v) c w) (update s c w).
Proof.
  intros s c v w x. unfold update.
  destruct (Nat.eq_dec x c); reflexivity.
Qed.

Lemma store_eq_trans :
  forall s1 s2 s3, store_eq s1 s2 -> store_eq s2 s3 -> store_eq s1 s3.
Proof. intros s1 s2 s3 H12 H23 x. rewrite H12. apply H23. Qed.

Lemma store_eq_refl : forall s, store_eq s s.
Proof. intros s x. reflexivity. Qed.

Lemma eff_congr :
  forall h s1 s2 c, store_eq s1 s2 -> eff h s1 c = eff h s2 c.
Proof. intros h s1 s2 c Heq. unfold eff. rewrite Heq. reflexivity. Qed.

(** One step of the view equals one step of the HotStore. *)
Lemma view_step_matches_hot_step :
  forall h s1 s2 o,
    store_eq s1 s2 ->
    store_eq (fst (view_step h s1 o)) (fst (hot_step h s2 o)) /\
    snd (view_step h s1 o) = snd (hot_step h s2 o).
Proof.
  intros h s1 s2 o Heq.
  destruct o as [c | c d | c i]; cbn [view_step hot_step fst snd].
  - unfold view_get, hot_get, warm. cbn [fst snd].
    rewrite <- (Heq c).
    destruct (s1 c) as [l |] eqn:Hs.
    + split; [exact Heq |]. unfold eff. rewrite Hs. reflexivity.
    + split; [apply update_congr; exact Heq |].
      unfold eff. rewrite update_here. reflexivity.
  - split; [| reflexivity].
    unfold view_put, hot_put, warm.
    rewrite <- (Heq c).
    destruct (s1 c) as [l |] eqn:Hs.
    + unfold eff. rewrite Hs. apply update_congr. exact Heq.
    + unfold eff. rewrite update_here.
      eapply store_eq_trans; [apply update_shadow |].
      apply update_congr. exact Heq.
  - unfold view_remove, hot_remove, warm.
    rewrite <- (Heq c).
    destruct (s1 c) as [l |] eqn:Hs.
    + unfold eff. rewrite Hs.
      destruct (i <? length l); cbn [fst snd].
      * split; [apply update_congr; exact Heq | reflexivity].
      * split; [exact Heq | reflexivity].
    + unfold eff. rewrite update_here.
      destruct (i <? length (h c)); cbn [fst snd].
      * split; [| reflexivity].
        eapply store_eq_trans; [apply update_shadow |].
        apply update_congr. exact Heq.
      * split; [apply update_congr; exact Heq | reflexivity].
Qed.

Theorem view_ops_match_hot_store :
  forall h ops s1 s2,
    store_eq s1 s2 ->
    store_eq (fst (run (view_step h) s1 ops)) (fst (run (hot_step h) s2 ops)) /\
    snd (run (view_step h) s1 ops) = snd (run (hot_step h) s2 ops).
Proof.
  intros h ops. induction ops as [| o rest IH]; intros s1 s2 Heq.
  - cbn [run fst snd]. split; [exact Heq | reflexivity].
  - cbn [run fst snd].
    destruct (view_step_matches_hot_step h s1 s2 o Heq) as [Hs Hr].
    destruct (IH _ _ Hs) as [Hs' Hr'].
    split; [exact Hs' |]. rewrite Hr, Hr'. reflexivity.
Qed.

(** ** Restoration (design 9.3)

    The session holds the data map, which the view writes, and the other
    four maps of the store (continuations, installed continuations, joins
    and installed joins), which [others] stands for. A checkpoint copies
    both; a restore resets both (nsess.rs:225-288). *)

Record session : Type := {
  cells : store;
  others : list nat
}.

Definition checkpoint (x : session) : session := x.

Definition restore (snapshot current : session) : session :=
  {| cells := cells snapshot; others := others snapshot |}.

Definition run_view_session (h : history) (x : session) (ops : list op)
  : session :=
  {| cells := fst (run (view_step h) (cells x) ops); others := others x |}.

Theorem restore_undoes_cells :
  forall h x ops,
    restore (checkpoint x) (run_view_session h x ops) = x /\
    (forall c,
       eff h (cells (restore (checkpoint x) (run_view_session h x ops))) c
       = eff h (cells x) c).
Proof.
  intros h [s o] ops. split; reflexivity.
Qed.

(** ** Concurrent first reads (review finding V1) *)

(** The warm step keeps a present entry, returns it and leaves the store
    unchanged. Two first reads of one channel both miss the read guard;
    the first warm step inserts the history value; the second warm step
    finds that entry, keeps it and reads the same data. *)
Theorem idempotent_warm_keeps_the_present_entry :
  (forall h s c l,
     s c = Some l ->
     warm h s c = s /\ snd (view_get h s c) = l) /\
  (forall h s c,
     s c = None ->
     warm h (warm h s c) c = warm h s c /\
     snd (view_get h (warm h s c) c) = snd (view_get h s c) /\
     snd (view_get h s c) = h c).
Proof.
  split.
  - intros h s c l Hs. unfold view_get, warm. rewrite Hs. cbn [snd].
    split; [reflexivity |]. unfold eff. rewrite Hs. reflexivity.
  - intros h s c Hs.
    assert (Hw : warm h s c c = Some (h c))
      by (unfold warm; rewrite Hs; apply update_here).
    split; [unfold warm at 1; rewrite Hw; reflexivity |].
    split.
    + unfold view_get. cbn [snd].
      assert (Hww : warm h (warm h s c) c = warm h s c)
        by (unfold warm at 1; rewrite Hw; reflexivity).
      rewrite Hww. reflexivity.
    + unfold view_get. cbn [snd]. unfold eff. rewrite Hw. reflexivity.
Qed.

(** Negative control: today's cold fill. Both first reads miss; the first
    insert_new stores the history value; the second insert_new finds the
    key and fails, so the session becomes invalid and an honest block is
    Differs. *)
Theorem nc_strict_fill_fails_on_a_present_key :
  forall h s c,
    s c = None ->
    exists s1,
      insert_new s c (h c) = Some s1 /\
      insert_new s1 c (h c) = None.
Proof.
  intros h s c Hs. exists (update s c (Some (h c))). split.
  - unfold insert_new. rewrite Hs. reflexivity.
  - unfold insert_new. rewrite update_here. reflexivity.
Qed.

(** ** Negative control: a view whose put appends *)

Definition append_put (h : history) (s : store) (c : channel) (d : datum)
  : store :=
  update (warm h s c) c (Some (eff h (warm h s c) c ++ [d])).

Definition no_history : history := fun _ => [].
Definition no_entry : store := fun _ => None.

(** Two puts and a remove at index 0. The HotStore holds [2; 1] and
    removes 2; the appending view holds [1; 2] and removes 1. *)
Theorem nc_append_view_misremoves :
  eff no_history
      (fst (hot_remove no_history
              (hot_put no_history (hot_put no_history no_entry 0 1) 0 2) 0 0)) 0
    = [1] /\
  eff no_history
      (fst (view_remove no_history
              (append_put no_history (append_put no_history no_entry 0 1) 0 2)
              0 0)) 0
    = [2].
Proof. split; vm_compute; reflexivity. Qed.

(** ** Negative control: the hold on a store other than the view *)

(** Channel 0 is the reservation channel of wallet a; channel 1 is its
    wallet channel, which holds one cell of 2 at the pre-state. *)
Definition res_a : channel := 0.
Definition wallet_a : channel := 1.

Definition wallet_history : history :=
  fun c => if Nat.eq_dec c wallet_a then [2] else [].

(** set_reservation with no earlier reservation: the clear removes
    nothing, then the put stores the hold (reserve.rs:57-99). *)
Definition hold (s : store) (held : nat) : store :=
  view_put wallet_history s res_a held.

(** kept reads the reservation channel (close_hold.rs:23-33). *)
Definition kept (s : store) : nat :=
  match eff wallet_history s res_a with
  | [] => 0
  | x :: _ => x
  end.

Definition balance (s : store) : nat := list_sum (eff wallet_history s wallet_a).

(** journaled_transfer: the amount is at most the balance less the hold
    (journal.rs:326-356). *)
Definition spendable (s : store) (amount : nat) : bool :=
  amount <=? balance s - kept s.

(** Play holds 1 on wallet a and refuses a move of 2. The hold of replay
    goes to another store (the cells of the pooled runtime), so the
    natives of replay read no hold through the view and accept the move. *)
Theorem nc_separate_store_misses_the_reservation :
  kept (hold no_entry 1) = 1 /\
  spendable (hold no_entry 1) 2 = false /\
  kept no_entry = 0 /\
  spendable no_entry 2 = true.
Proof. repeat split; vm_compute; reflexivity. Qed.
