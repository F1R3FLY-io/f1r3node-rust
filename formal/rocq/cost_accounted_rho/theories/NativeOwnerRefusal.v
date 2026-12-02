(** * Owner refusals in the Stored check: option G with rule RC

    Added by the ca-canary merge of 2026-11-25 (DR-139; section 6.2 of
    revision 2 of the recording-format design, with the changes R3-2, R3-3,
    R3-5 and R3-6 of its third review and the repair RC of the model's
    refutation). The TLA+ model is the section "Option G" of
    NativeOwnerRefusal.tla. This theory models the item tests of the Stored
    check (site s4): the walks of play and replay over the data of a join,
    the collector C_U, the end check, the read log and the relisting.

    Repeated channels (added by the ca-canary merge of 2026-11-28; the
    coordinator's ruling of 2026-11-28 on the independent review of rule
    RC): R-c holds, except through a refusal or a named limit event on a
    join that names one channel more than once, where the check of a
    recorded refusal keeps only the named data (traces T-R, T-R' and T-R6
    in the scope notes of NativeOwnerRefusal.tla). No deploy reaches such
    a join: the normalizer rejects it (p_input_normalizer.rs:471-486), and
    eval_receive issues no consume for it (reduce.rs:2988-2993). dev's
    test a_join_with_two_channels_on_one_name_never_fires
    (rholang/tests/interpreter_spec.rs:259) binds this premise. This
    theory models no refusal and no tuple test. *)

From Stdlib Require Import Lists.List Bool.Bool Arith.PeanoNat Lia Sorting.Permutation.
Import ListNotations.

(** ** Data, owners and the item test

    A purse is a number. A datum has an owner purse, or none for a client
    datum, and a match result for each pattern. The item test of an owned
    datum passes when the budget of its owner is at least its share, 1. The
    item test runs only after the pattern matches (space_matcher.rs:92-106;
    selection.rs match_data :435-481). *)

Definition purse := nat.

Record datum := {
  datum_owner : option purse;
  datum_matches : nat -> bool
}.

Definition budget := purse -> nat.

Definition item_ok (b : budget) (o : option purse) : bool :=
  match o with
  | None => true
  | Some p => 1 <=? b p
  end.

Definition consult (d : datum) : list purse :=
  match datum_owner d with
  | None => []
  | Some p => [p]
  end.

Definition passes (b : budget) (i : nat) (d : datum) : bool :=
  datum_matches d i && item_ok b (datum_owner d).

Lemma item_ok_agree : forall b b' o,
  (forall p, o = Some p -> b p = b' p) -> item_ok b' o = item_ok b o.
Proof.
  intros b b' [p|] H; cbn [item_ok]; [rewrite (H p eq_refl)|]; reflexivity.
Qed.

Lemma consult_owner : forall d p, datum_owner d = Some p -> In p (consult d).
Proof.
  intros d p H. unfold consult. rewrite H. simpl. left. reflexivity.
Qed.

(** ** Play's walk

    For one pattern, play takes the first datum that matches and passes the
    item test (find_map, space_matcher.rs:92-106) and removes it from the
    channel's list. The walk consults the owner of each datum that matches,
    up to and including the pick. [pick_of], [seen_of] and [rem_of] give the
    pick, the consultations and the remaining list. *)

Fixpoint pick_of (b : budget) (i : nat) (ds : list datum) : option datum :=
  match ds with
  | [] => None
  | d :: rest => if passes b i d then Some d else pick_of b i rest
  end.

Fixpoint seen_of (b : budget) (i : nat) (ds : list datum) : list purse :=
  match ds with
  | [] => []
  | d :: rest =>
      if datum_matches d i
      then (if item_ok b (datum_owner d) then consult d else consult d ++ seen_of b i rest)
      else seen_of b i rest
  end.

Fixpoint rem_of (b : budget) (i : nat) (ds : list datum) : list datum :=
  match ds with
  | [] => []
  | d :: rest => if passes b i d then rest else d :: rem_of b i rest
  end.

(** The patterns that name one channel take its data in the join's order:
    each pattern walks the data that the earlier patterns left. *)

Fixpoint picks (b : budget) (pats : list nat) (ds : list datum) : list (option datum) :=
  match pats with
  | [] => []
  | i :: rest => pick_of b i ds :: picks b rest (rem_of b i ds)
  end.

Fixpoint seens (b : budget) (pats : list nat) (ds : list datum) : list (list purse) :=
  match pats with
  | [] => []
  | i :: rest => seen_of b i ds :: seens b rest (rem_of b i ds)
  end.

(** ** Replay's walk

    Replay keeps the channel's data in place and marks the data that an
    earlier pattern chose. A pattern skips a marked datum (selection.rs
    :427-429) and stops at the first datum that matches and passes
    admit_item (:435-481, break). *)

Definition entry := (datum * bool)%type.

Fixpoint rpick_of (b : budget) (i : nat) (ms : list entry) : option datum :=
  match ms with
  | [] => None
  | (d, true) :: rest => rpick_of b i rest
  | (d, false) :: rest => if passes b i d then Some d else rpick_of b i rest
  end.

Fixpoint rseen_of (b : budget) (i : nat) (ms : list entry) : list purse :=
  match ms with
  | [] => []
  | (d, true) :: rest => rseen_of b i rest
  | (d, false) :: rest =>
      if datum_matches d i
      then (if item_ok b (datum_owner d) then consult d else consult d ++ rseen_of b i rest)
      else rseen_of b i rest
  end.

Fixpoint rmark_of (b : budget) (i : nat) (ms : list entry) : list entry :=
  match ms with
  | [] => []
  | (d, true) :: rest => (d, true) :: rmark_of b i rest
  | (d, false) :: rest =>
      if passes b i d then (d, true) :: rest else (d, false) :: rmark_of b i rest
  end.

Fixpoint rpicks (b : budget) (pats : list nat) (ms : list entry) : list (option datum) :=
  match pats with
  | [] => []
  | i :: rest => rpick_of b i ms :: rpicks b rest (rmark_of b i ms)
  end.

Fixpoint rseens (b : budget) (pats : list nat) (ms : list entry) : list (list purse) :=
  match pats with
  | [] => []
  | i :: rest => rseen_of b i ms :: rseens b rest (rmark_of b i ms)
  end.

Definition available (ms : list entry) : list datum :=
  map fst (filter (fun m => negb (snd m)) ms).

Definition unmarked (ds : list datum) : list entry := map (fun d => (d, false)) ds.

Lemma available_marked : forall d rest, available ((d, true) :: rest) = available rest.
Proof. reflexivity. Qed.

Lemma available_unmarked : forall d rest, available ((d, false) :: rest) = d :: available rest.
Proof. reflexivity. Qed.

Lemma rwalk_available : forall b i ms,
  rpick_of b i ms = pick_of b i (available ms) /\
  rseen_of b i ms = seen_of b i (available ms) /\
  available (rmark_of b i ms) = rem_of b i (available ms).
Proof.
  intros b i ms. induction ms as [|[d c] rest IH].
  - repeat split.
  - destruct IH as [IH1 [IH2 IH3]]. destruct c.
    + cbn [rpick_of rseen_of rmark_of]. rewrite !available_marked.
      repeat split; assumption.
    + cbn [rpick_of rseen_of rmark_of]. rewrite available_unmarked.
      cbn [pick_of seen_of rem_of]. unfold passes.
      destruct (datum_matches d i); cbn [andb].
      * destruct (item_ok b (datum_owner d)).
        -- repeat split.
        -- rewrite IH1, IH2, <- IH3. repeat split.
      * rewrite IH1, IH2, <- IH3. repeat split.
Qed.

Lemma rassign_available : forall b pats ms,
  rpicks b pats ms = picks b pats (available ms) /\
  rseens b pats ms = seens b pats (available ms).
Proof.
  intros b pats. induction pats as [|i rest IH]; intros ms.
  - split; reflexivity.
  - destruct (rwalk_available b i ms) as [H1 [H2 H3]].
    destruct (IH (rmark_of b i ms)) as [F1 F2].
    cbn [rpicks rseens picks seens]. rewrite H1, H2, F1, F2, H3. split; reflexivity.
Qed.

Lemma available_unmarked_list : forall ds, available (unmarked ds) = ds.
Proof.
  induction ds as [|d ds IH]; [reflexivity|].
  unfold unmarked in *. cbn [map]. rewrite available_unmarked, IH. reflexivity.
Qed.

(** Binding: on the same list, replay's walk takes the picks of play's walk
    and consults the same purses (rule RC: replay walks a repeated channel
    in E1's order and stops at the first datum that passes, as play does). *)

Theorem replay_walk_matches_play_walk : forall b pats ds,
  rpicks b pats (unmarked ds) = picks b pats ds /\
  rseens b pats (unmarked ds) = seens b pats ds.
Proof.
  intros b pats ds. destruct (rassign_available b pats (unmarked ds)) as [H1 H2].
  rewrite available_unmarked_list in H1, H2. split; assumption.
Qed.

(** ** The walk reads only the budgets that it consults *)

Lemma walk_agree : forall b b' i ds,
  (forall p, In p (seen_of b i ds) -> b p = b' p) ->
  pick_of b' i ds = pick_of b i ds /\ seen_of b' i ds = seen_of b i ds /\
  rem_of b' i ds = rem_of b i ds.
Proof.
  intros b b' i ds. induction ds as [|d rest IH]; intros H.
  - repeat split.
  - cbn [pick_of seen_of rem_of] in H |- *. unfold passes.
    destruct (datum_matches d i) eqn:M; cbn [andb].
    + assert (Hok : item_ok b' (datum_owner d) = item_ok b (datum_owner d)).
      { apply item_ok_agree. intros p Hp. apply H. try rewrite M.
        destruct (item_ok b (datum_owner d)); [|apply in_or_app; left];
          apply consult_owner; exact Hp. }
      rewrite Hok.
      destruct (item_ok b (datum_owner d)) eqn:B.
      * repeat split.
      * assert (Hrest : forall q, In q (seen_of b i rest) -> b q = b' q).
        { intros q Hq. apply H. try rewrite M. try rewrite B.
          apply in_or_app. right. exact Hq. }
        destruct (IH Hrest) as [E1 [E2 E3]]. rewrite E1, E2, E3. repeat split.
    + assert (Hrest : forall q, In q (seen_of b i rest) -> b q = b' q).
      { intros q Hq. apply H. try rewrite M. exact Hq. }
      destruct (IH Hrest) as [E1 [E2 E3]]. rewrite E1, E2, E3. repeat split.
Qed.

Lemma assign_agree : forall b b' pats ds,
  (forall p, In p (concat (seens b pats ds)) -> b p = b' p) ->
  picks b' pats ds = picks b pats ds /\ seens b' pats ds = seens b pats ds.
Proof.
  intros b b' pats. induction pats as [|i rest IH]; intros ds H.
  - split; reflexivity.
  - cbn [picks seens concat] in H |- *.
    assert (H1 : forall p, In p (seen_of b i ds) -> b p = b' p).
    { intros p Hp. apply H. apply in_or_app. left. exact Hp. }
    destruct (walk_agree b b' i ds H1) as [E1 [E2 E3]].
    assert (H2 : forall p, In p (concat (seens b rest (rem_of b i ds))) -> b p = b' p).
    { intros p Hp. apply H. apply in_or_app. right. exact Hp. }
    destruct (IH (rem_of b i ds) H2) as [F1 F2].
    rewrite E1, E2, E3, F1, F2. split; reflexivity.
Qed.

(** ** The join and the collector

    A group is a channel of the join: the patterns that name it, in the
    join's order, and its data in E1's order. Distinct channels hold
    distinct data, so a join fires when each of its groups fires. *)

Definition group := (list nat * list datum)%type.

Definition found (r : option datum) : bool :=
  match r with
  | Some _ => true
  | None => false
  end.

Definition group_fires (b : budget) (g : group) : bool :=
  forallb found (picks b (fst g) (snd g)).

Definition group_seen (b : budget) (g : group) : list purse :=
  concat (seens b (fst g) (snd g)).

(** The collector of the Stored check. A channel that the join names once
    keeps its consultations when no datum passes there (the restricted
    collector, T1). A channel that the join names more than once keeps every
    consultation of each of its patterns up to and including the pattern's
    pick (rule RC). *)

Definition group_kept (b : budget) (g : group) : list purse :=
  match fst g with
  | [_] => if group_fires b g then [] else group_seen b g
  | _ => group_seen b g
  end.

(** Revision 2's restricted collector on every channel: a pattern position
    keeps its consultations only when it finds no datum. *)

Definition restricted_kept (b : budget) (g : group) : list purse :=
  concat (map (fun x => if found (fst x) then [] else snd x)
              (combine (picks b (fst g) (snd g)) (seens b (fst g) (snd g)))).

Definition join_fires (b : budget) (J : list group) : bool := forallb (group_fires b) J.

Definition join_kept (b : budget) (J : list group) : list purse := flat_map (group_kept b) J.

Definition join_seen (b : budget) (J : list group) : list purse := flat_map (group_seen b) J.

Lemma group_agree : forall b b' g,
  (forall p, In p (group_seen b g) -> b p = b' p) ->
  group_fires b' g = group_fires b g /\ group_seen b' g = group_seen b g /\
  group_kept b' g = group_kept b g.
Proof.
  intros b b' g H. destruct (assign_agree b b' (fst g) (snd g) H) as [E1 E2].
  unfold group_kept, group_fires, group_seen. rewrite E1, E2. repeat split.
Qed.

Lemma join_agree : forall b b' J,
  (forall p, In p (join_seen b J) -> b p = b' p) ->
  join_fires b' J = join_fires b J /\ join_kept b' J = join_kept b J /\
  join_seen b' J = join_seen b J.
Proof.
  intros b b' J. induction J as [|g J IH]; intros H.
  - repeat split.
  - unfold join_fires, join_kept, join_seen in *. cbn [forallb flat_map] in H |- *.
    assert (Hg : forall p, In p (group_seen b g) -> b p = b' p).
    { intros p Hp. apply H. apply in_or_app. left. exact Hp. }
    assert (HJ : forall p, In p (flat_map (group_seen b) J) -> b p = b' p).
    { intros p Hp. apply H. apply in_or_app. right. exact Hp. }
    destruct (group_agree b b' g Hg) as [G1 [G2 G3]].
    destruct (IH HJ) as [I1 [I2 I3]].
    rewrite G1, G2, G3, I1, I2, I3. repeat split.
Qed.

Lemma group_fires_single : forall b i ds,
  group_fires b ([i], ds) = found (pick_of b i ds).
Proof.
  intros b i ds. unfold group_fires. cbn [fst snd picks forallb]. apply andb_true_r.
Qed.

Lemma group_seen_single : forall b i ds, group_seen b ([i], ds) = seen_of b i ds.
Proof.
  intros b i ds. unfold group_seen. cbn [fst snd seens concat]. apply app_nil_r.
Qed.

Lemma group_kept_single : forall b i ds,
  group_kept b ([i], ds) = if group_fires b ([i], ds) then [] else group_seen b ([i], ds).
Proof. reflexivity. Qed.

Lemma group_kept_repeated : forall b pats ds,
  length pats <> 1 -> group_kept b (pats, ds) = group_seen b (pats, ds).
Proof.
  intros b [|i [|j rest]] ds H; [reflexivity | simpl in H; lia | reflexivity].
Qed.

Lemma group_kept_in_seen : forall b g p, In p (group_kept b g) -> In p (group_seen b g).
Proof.
  intros b [pats ds] p. destruct (Nat.eq_dec (length pats) 1) as [L | L].
  - destruct pats as [|i [|j rest]]; try (simpl in L; lia).
    rewrite group_kept_single. destruct (group_fires b ([i], ds)); [intros []|exact (fun H => H)].
  - rewrite group_kept_repeated by exact L. exact (fun H => H).
Qed.

(** ** Budgets of the owner table

    The table T lists some purses with budgets. Play and replay give an
    unlisted purse budget 0 (UnlistedRule::Play and Play-0). The true budget
    of an unlisted purse is its balance at R while the table has room. The
    tree's replay gives an unlisted purse the Lenient budget [big]. *)

Definition play0 (listed : purse -> bool) (bud : budget) : budget :=
  fun p => if listed p then bud p else 0.

Definition truth (listed : purse -> bool) (bud bal : budget) : budget :=
  fun p => if listed p then bud p else bal p.

Definition lenient (listed : purse -> bool) (bud : budget) (big : nat) : budget :=
  fun p => if listed p then bud p else big.

Definition unlisted_of (listed : purse -> bool) (s : list purse) : list purse :=
  filter (fun p => negb (listed p)) s.

(** C_U: the unlisted consultations that the collector keeps. *)

Definition collected (listed : purse -> bool) (bud : budget) (J : list group) : list purse :=
  unlisted_of listed (join_kept (play0 listed bud) J).

Lemma play0_le_truth : forall listed bud bal p, play0 listed bud p <= truth listed bud bal p.
Proof. intros listed bud bal p. unfold play0, truth. destruct (listed p); lia. Qed.

Lemma play0_le_lenient : forall listed bud big p, play0 listed bud p <= lenient listed bud big p.
Proof. intros listed bud big p. unfold play0, lenient. destruct (listed p); lia. Qed.

(** ** One pattern on a channel that the join names once *)

Lemma pick_monotone : forall b b' i ds,
  (forall p, b p <= b' p) ->
  found (pick_of b i ds) = true -> found (pick_of b' i ds) = true.
Proof.
  intros b b' i ds Hle. induction ds as [|d rest IH]; cbn [pick_of].
  - intros H. exact H.
  - unfold passes. destruct (datum_matches d i); cbn [andb]; [|exact IH].
    destruct (item_ok b' (datum_owner d)) eqn:O'; [intros _; reflexivity|].
    assert (O : item_ok b (datum_owner d) = false).
    { revert O'. destruct (datum_owner d) as [p|]; cbn [item_ok]; [|intros H; exact H].
      intros O'. apply Nat.leb_gt in O'. apply Nat.leb_gt. specialize (Hle p). lia. }
    rewrite O. exact IH.
Qed.

Lemma pick_found_iff : forall b i ds,
  found (pick_of b i ds) = true <-> exists d, In d ds /\ passes b i d = true.
Proof.
  intros b i ds. induction ds as [|d rest IH]; cbn [pick_of].
  - split; [intros H; discriminate H | intros [d [[] _]]].
  - destruct (passes b i d) eqn:P; cbn [andb].
    + split; [intros _; exists d; split; [left; reflexivity | exact P] | intros _; reflexivity].
    + rewrite IH. split.
      * intros [d' [Hin Hp]]. exists d'. split; [right; exact Hin | exact Hp].
      * intros [d' [[Heq | Hin] Hp]].
        -- subst d'. rewrite P in Hp. discriminate Hp.
        -- exists d'. split; assumption.
Qed.

Lemma pick_none_seen : forall b i ds,
  found (pick_of b i ds) = false ->
  forall p, In p (seen_of b i ds) <->
            exists d, In d ds /\ datum_matches d i = true /\ In p (consult d).
Proof.
  intros b i ds. induction ds as [|d rest IH]; cbn [pick_of seen_of]; intros Hnf p.
  - split; [intros [] | intros [d [[] _]]].
  - unfold passes in Hnf. revert Hnf.
    destruct (datum_matches d i) eqn:M; cbn [andb].
    + destruct (item_ok b (datum_owner d)) eqn:O; cbn [andb]; [intros H; discriminate H|].
      intros Hnf. rewrite in_app_iff, (IH Hnf p). split.
      * intros [Hc | [d' [Hin [Hm Hp]]]].
        -- exists d. split; [left; reflexivity | split; [exact M | exact Hc]].
        -- exists d'. split; [right; exact Hin | split; [exact Hm | exact Hp]].
      * intros [d' [[Heq | Hin] [Hm Hp]]].
        -- subst d'. left. exact Hp.
        -- right. exists d'. split; [exact Hin | split; [exact Hm | exact Hp]].
    + intros Hnf. rewrite (IH Hnf p). split.
      * intros [d' [Hin [Hm Hp]]]. exists d'. split; [right; exact Hin | split; [exact Hm | exact Hp]].
      * intros [d' [[Heq | Hin] [Hm Hp]]].
        -- subst d'. rewrite M in Hm. discriminate Hm.
        -- exists d'. split; [exact Hin | split; [exact Hm | exact Hp]].
Qed.

(** T1: where no datum passes, every order of the data finds none and
    consults the owners of all the data that match. *)

Lemma pick_permutation_none : forall b i ds ds',
  Permutation ds ds' ->
  found (pick_of b i ds) = false ->
  found (pick_of b i ds') = false /\
  (forall p, In p (seen_of b i ds) -> In p (seen_of b i ds')).
Proof.
  intros b i ds ds' HP Hnf.
  assert (Hnf' : found (pick_of b i ds') = false).
  { destruct (found (pick_of b i ds')) eqn:F; [|reflexivity].
    exfalso. apply pick_found_iff in F. destruct F as [d [Hin Hp]].
    assert (Hf : found (pick_of b i ds) = true).
    { apply pick_found_iff. exists d. split; [|exact Hp].
      apply (Permutation_in d (Permutation_sym HP)). exact Hin. }
    rewrite Hf in Hnf. discriminate Hnf. }
  split; [exact Hnf'|].
  intros p Hp. apply (pick_none_seen b i ds' Hnf' p).
  apply (pick_none_seen b i ds Hnf p) in Hp. destruct Hp as [d [Hin [Hm Hc]]].
  exists d. split; [apply (Permutation_in d HP); exact Hin | split; [exact Hm | exact Hc]].
Qed.

(** ** The collector keeps only what play consulted

    Play walks a channel that the join names once in a shuffled order of
    its data, and a repeated channel in E1's order, which is replay's order
    under rule RC. *)

Definition play_order_ok (g gp : group) : Prop :=
  fst gp = fst g /\
  (snd gp = snd g \/ (length (fst g) = 1 /\ Permutation (snd g) (snd gp))).

Lemma group_kept_subset : forall b g gp,
  play_order_ok g gp -> forall p, In p (group_kept b g) -> In p (group_seen b gp).
Proof.
  intros b [pats ds] [pats' ds'] [Hpats Hord] p Hp. cbn [fst snd] in Hpats, Hord. subst pats'.
  destruct Hord as [Hsame | [Hlen Hperm]].
  - subst ds'. apply group_kept_in_seen. exact Hp.
  - destruct pats as [|i [|j rest]]; try (simpl in Hlen; lia).
    revert Hp. rewrite group_kept_single, !group_seen_single.
    destruct (group_fires b ([i], ds)) eqn:F; [intros []|].
    rewrite group_fires_single in F. intros Hp.
    destruct (pick_permutation_none b i ds ds' Hperm F) as [_ Hsub]. apply Hsub. exact Hp.
Qed.

(** Revision 2's lemma T1, with repeated channels under rule RC. *)

Theorem restricted_s4_subset_of_play_walk : forall b J Jp,
  Forall2 play_order_ok J Jp ->
  forall p, In p (join_kept b J) -> In p (join_seen b Jp).
Proof.
  intros b J Jp HF. induction HF as [|g gp Jt Jpt Hg HFt IH]; intros p Hp.
  - exact Hp.
  - unfold join_kept, join_seen in *. cbn [flat_map] in Hp |- *.
    apply in_app_iff in Hp. apply in_app_iff.
    destruct Hp as [Hp | Hp].
    + left. exact (group_kept_subset b g gp Hg p Hp).
    + right. exact (IH p Hp).
Qed.

Lemma filter_none : forall (A : Type) (f : A -> bool) (l : list A),
  (forall x, In x l -> f x = false) -> filter f l = [].
Proof.
  intros A f l H. induction l as [|x l IH]; [reflexivity|].
  cbn [filter]. rewrite (H x (or_introl eq_refl)). cbn [filter].
  apply IH. intros y Hy. apply H. right. exact Hy.
Qed.

(** Rule RC, completeness: an honest final pass with room has no notes, so
    every purse that play consulted is listed, and replay collects nothing. *)

Theorem rc_honest_final_pass_collects_nothing : forall listed bud J Jp,
  Forall2 play_order_ok J Jp ->
  (forall p, In p (join_seen (play0 listed bud) Jp) -> listed p = true) ->
  collected listed bud J = [].
Proof.
  intros listed bud J Jp HF Hfix. unfold collected, unlisted_of. apply filter_none.
  intros p Hp.
  rewrite (Hfix p (restricted_s4_subset_of_play_walk _ J Jp HF p Hp)). reflexivity.
Qed.

(** ** The end check detects an omission *)

Lemma forallb_false_exists : forall (A : Type) (f : A -> bool) (l : list A),
  forallb f l = false -> exists x, In x l /\ f x = false.
Proof.
  intros A f l. induction l as [|x l IH]; cbn [forallb]; intros H.
  - discriminate H.
  - revert H. destruct (f x) eqn:E; cbn [andb]; intros H.
    + destruct (IH H) as [y [Hy Hf]]. exists y. split; [right; exact Hy | exact Hf].
    + exists x. split; [left; reflexivity | exact E].
Qed.

Lemma omission_consulted : forall listed bud bal g,
  group_fires (truth listed bud bal) g <> group_fires (play0 listed bud) g ->
  exists p, In p (group_seen (play0 listed bud) g) /\ listed p = false.
Proof.
  intros listed bud bal g Hdiff.
  destruct (forallb listed (group_seen (play0 listed bud) g)) eqn:A.
  - exfalso. apply Hdiff.
    assert (Hag : forall p, In p (group_seen (play0 listed bud) g) ->
                            play0 listed bud p = truth listed bud bal p).
    { intros p Hp. rewrite forallb_forall in A. specialize (A p Hp).
      unfold play0, truth. rewrite A. reflexivity. }
    destruct (group_agree _ _ g Hag) as [G1 _]. exact G1.
  - destruct (forallb_false_exists _ _ _ A) as [p [Hp Hl]]. exists p. split; assumption.
Qed.

Lemma group_omission_kept : forall listed bud bal g,
  group_fires (truth listed bud bal) g <> group_fires (play0 listed bud) g ->
  exists p, In p (group_kept (play0 listed bud) g) /\ listed p = false.
Proof.
  intros listed bud bal [pats ds] Hdiff.
  destruct (omission_consulted listed bud bal (pats, ds) Hdiff) as [p [Hp Hl]].
  destruct (Nat.eq_dec (length pats) 1) as [L1 | L1].
  - destruct pats as [|i [|j rest]]; try (simpl in L1; lia).
    rewrite group_kept_single.
    destruct (group_fires (play0 listed bud) ([i], ds)) eqn:F.
    + exfalso. apply Hdiff. try rewrite F.
      rewrite group_fires_single in F. rewrite group_fires_single.
      apply (pick_monotone (play0 listed bud)); [intros q; apply play0_le_truth | exact F].
    + exists p. split; assumption.
  - rewrite group_kept_repeated by exact L1. exists p. split; assumption.
Qed.

(** Revision 2's lemma: if the true budgets change the outcome of the Stored
    check, C_U is not empty, so the end check rejects the record while the
    table has room. *)

Theorem end_check_detects_omission : forall listed bud bal J,
  join_fires (truth listed bud bal) J <> join_fires (play0 listed bud) J ->
  collected listed bud J <> [].
Proof.
  intros listed bud bal J Hdiff.
  assert (Hex : exists p, In p (join_kept (play0 listed bud) J) /\ listed p = false).
  { induction J as [|g J IH].
    - exfalso. apply Hdiff. reflexivity.
    - unfold join_fires, join_kept in *. cbn [forallb flat_map] in Hdiff |- *.
      destruct (Bool.bool_dec (group_fires (truth listed bud bal) g)
                              (group_fires (play0 listed bud) g)) as [Eg | Eg].
      + rewrite Eg in Hdiff.
        assert (HJ : forallb (group_fires (truth listed bud bal)) J <>
                     forallb (group_fires (play0 listed bud)) J).
        { intros E. apply Hdiff. rewrite E. reflexivity. }
        destruct (IH HJ) as [p [Hp Hl]].
        exists p. split; [apply in_or_app; right; exact Hp | exact Hl].
      + destruct (group_omission_kept listed bud bal g Eg) as [p [Hp Hl]].
        exists p. split; [apply in_or_app; left; exact Hp | exact Hl]. }
  destruct Hex as [p [Hp Hl]]. unfold collected, unlisted_of. intros E.
  assert (Hin : In p (filter (fun q => negb (listed q)) (join_kept (play0 listed bud) J))).
  { apply filter_In. split; [exact Hp | rewrite Hl; reflexivity]. }
  rewrite E in Hin. exact Hin.
Qed.

(** Rule RC, soundness: on a channel that the join names more than once, an
    omitted purse whose listing changes the outcome is collected. *)

Definition list_purse (listed : purse -> bool) (x : purse) : purse -> bool :=
  fun p => if Nat.eqb p x then true else listed p.

Definition set_budget (bud : budget) (x : purse) (v : nat) : budget :=
  fun p => if Nat.eqb p x then v else bud p.

Theorem rc_outcome_changing_omission_collected : forall listed bud x v pats ds,
  listed x = false ->
  length pats <> 1 ->
  group_fires (play0 (list_purse listed x) (set_budget bud x v)) (pats, ds)
    <> group_fires (play0 listed bud) (pats, ds) ->
  In x (unlisted_of listed (group_kept (play0 listed bud) (pats, ds))).
Proof.
  intros listed bud x v pats ds Hx Hlen Hdiff.
  rewrite group_kept_repeated by exact Hlen.
  unfold unlisted_of. apply filter_In. split; [|rewrite Hx; reflexivity].
  destruct (In_dec Nat.eq_dec x (group_seen (play0 listed bud) (pats, ds))) as [Hin | Hout];
    [exact Hin|].
  exfalso. apply Hdiff.
  assert (Hag : forall p, In p (group_seen (play0 listed bud) (pats, ds)) ->
                 play0 listed bud p = play0 (list_purse listed x) (set_budget bud x v) p).
  { intros p Hp. unfold play0, list_purse, set_budget.
    destruct (Nat.eqb p x) eqn:E.
    - apply Nat.eqb_eq in E. subst p. contradiction.
    - reflexivity. }
  destruct (group_agree _ _ _ Hag) as [G1 _]. exact G1.
Qed.

(** ** The read log and the fixpoint *)

Definition read_log (listed : purse -> bool) (bud : budget) (J : list group) : list purse :=
  filter listed (join_seen (play0 listed bud) J).

(** Revision 2's lemma: the outcome and C_U depend only on the logged
    entries, which the post-drain verification checks against R. *)

Theorem read_log_covers_decisions : forall listed bud bud' J,
  (forall p, In p (read_log listed bud J) -> bud' p = bud p) ->
  join_fires (play0 listed bud') J = join_fires (play0 listed bud) J /\
  collected listed bud' J = collected listed bud J.
Proof.
  intros listed bud bud' J H.
  assert (Hag : forall p, In p (join_seen (play0 listed bud) J) ->
                          play0 listed bud p = play0 listed bud' p).
  { intros p Hp. unfold play0. destruct (listed p) eqn:L; [|reflexivity].
    symmetry. apply H. unfold read_log. apply filter_In. split; assumption. }
  destruct (join_agree _ _ J Hag) as [J1 [J2 _]].
  unfold collected. rewrite J2. split; [exact J1 | reflexivity].
Qed.

Lemma group_lenient_fires : forall listed bud big g gp,
  play_order_ok g gp ->
  (forall p, In p (group_seen (play0 listed bud) gp) -> listed p = true) ->
  group_fires (lenient listed bud big) g = group_fires (play0 listed bud) g.
Proof.
  intros listed bud big [pats ds] [pats' ds'] [Hpats Hord] Hfix.
  cbn [fst snd] in Hpats, Hord. subst pats'.
  destruct Hord as [Hsame | [Hlen Hperm]].
  - subst ds'.
    assert (Hag : forall p, In p (group_seen (play0 listed bud) (pats, ds)) ->
                            play0 listed bud p = lenient listed bud big p).
    { intros p Hp. specialize (Hfix p Hp). unfold play0, lenient. rewrite Hfix. reflexivity. }
    destruct (group_agree _ _ _ Hag) as [G1 _]. exact G1.
  - destruct pats as [|i [|j rest]]; try (simpl in Hlen; lia).
    rewrite !group_fires_single.
    destruct (found (pick_of (play0 listed bud) i ds)) eqn:F.
    + apply (pick_monotone (play0 listed bud)); [intros q; apply play0_le_lenient | exact F].
    + destruct (pick_permutation_none (play0 listed bud) i ds ds' Hperm F) as [_ Hsub].
      assert (Hag : forall p, In p (seen_of (play0 listed bud) i ds) ->
                              play0 listed bud p = lenient listed bud big p).
      { intros p Hp.
        assert (L : listed p = true).
        { apply Hfix. rewrite group_seen_single. apply Hsub. exact Hp. }
        unfold play0, lenient. rewrite L. reflexivity. }
      destruct (walk_agree _ _ i ds Hag) as [W1 _]. rewrite W1. exact F.
Qed.

(** Revision 2's lemma: on a fixpoint (an honest final pass with room), the
    Stored check with Play-0 has the outcome of the tree's Lenient replay. *)

Theorem play_zero_equals_lenient_on_fixpoint : forall listed bud big J Jp,
  Forall2 play_order_ok J Jp ->
  (forall p, In p (join_seen (play0 listed bud) Jp) -> listed p = true) ->
  join_fires (lenient listed bud big) J = join_fires (play0 listed bud) J.
Proof.
  intros listed bud big J Jp HF. induction HF as [|g gp Jt Jpt Hg HFt IH]; intros Hfix.
  - reflexivity.
  - unfold join_fires in *. cbn [forallb].
    assert (HJ : forall p, In p (join_seen (play0 listed bud) Jpt) -> listed p = true).
    { intros p Hp. apply Hfix. unfold join_seen in *. cbn [flat_map].
      apply in_or_app. right. exact Hp. }
    assert (Hgp : forall p, In p (group_seen (play0 listed bud) gp) -> listed p = true).
    { intros p Hp. apply Hfix. unfold join_seen. cbn [flat_map].
      apply in_or_app. left. exact Hp. }
    rewrite (IH HJ). f_equal. exact (group_lenient_fires listed bud big g gp Hg Hgp).
Qed.

(** ** Monotone relisting

    After a pass with notes and room, the table grows by the first
    room - |T| noted purses that it does not list. A pass with no new note
    or with a full table is final. The notes of each pass are arbitrary. *)

Definition member (p : purse) (T : list purse) : bool := existsb (Nat.eqb p) T.

Definition unlisted_notes (T notes : list purse) : list purse :=
  filter (fun p => negb (member p T)) notes.

Definition relist (room : nat) (T notes : list purse) : list purse :=
  T ++ firstn (room - length T) (unlisted_notes T notes).

Definition final_pass (room : nat) (T notes : list purse) : bool :=
  (room <=? length T) || match unlisted_notes T notes with [] => true | _ :: _ => false end.

Fixpoint reaches_final (room : nat) (notes : nat -> list purse) (k fuel : nat)
  (T : list purse) : bool :=
  match fuel with
  | 0 => false
  | S fuel' =>
      final_pass room T (notes k) ||
      reaches_final room notes (S k) fuel' (relist room T (notes k))
  end.

Lemma reaches_final_mono : forall room notes fuel fuel' k T,
  fuel <= fuel' ->
  reaches_final room notes k fuel T = true -> reaches_final room notes k fuel' T = true.
Proof.
  intros room notes fuel. induction fuel as [|fuel IH]; intros fuel' k T Hle H.
  - discriminate H.
  - destruct fuel' as [|fuel']; [lia|].
    cbn [reaches_final] in H |- *.
    apply orb_true_iff in H. apply orb_true_iff.
    destruct H as [H | H]; [left; exact H | right; apply (IH fuel'); [lia | exact H]].
Qed.

Lemma relist_reaches_final_within : forall room notes k T,
  length T <= room -> reaches_final room notes k (room - length T + 1) T = true.
Proof.
  intros room notes.
  assert (Main : forall m k T, room - length T <= m -> length T <= room ->
                   reaches_final room notes k (room - length T + 1) T = true).
  { induction m as [|m IH]; intros k T Hm Hle.
    - replace (room - length T + 1) with 1 by lia.
      cbn [reaches_final]. unfold final_pass.
      assert (E : (room <=? length T) = true) by (apply Nat.leb_le; lia).
      rewrite E. reflexivity.
    - replace (room - length T + 1) with (S (room - length T)) by lia.
      cbn [reaches_final].
      destruct (final_pass room T (notes k)) eqn:F; [reflexivity|]. cbn [orb].
      unfold final_pass in F. apply orb_false_iff in F. destruct F as [F1 F2].
      apply Nat.leb_gt in F1.
      revert F2. destruct (unlisted_notes T (notes k)) as [|f fs] eqn:Fr; [intros F2; discriminate F2|].
      intros _.
      assert (L : length (relist room T (notes k)) =
                  length T + Nat.min (room - length T) (S (length fs))).
      { unfold relist. rewrite length_app, length_firstn, Fr. reflexivity. }
      apply (reaches_final_mono room notes (room - length (relist room T (notes k)) + 1));
        [lia|].
      apply IH; lia. }
  intros k T Hle. apply (Main (room - length T)); [lia | exact Hle].
Qed.

(** Revision 2's lemma: discovery ends within room + 1 passes. *)

Theorem relist_monotone_terminates : forall room notes k T,
  length T <= room -> reaches_final room notes k (room + 1) T = true.
Proof.
  intros room notes k T Hle.
  apply (reaches_final_mono room notes (room - length T + 1)); [lia|].
  apply relist_reaches_final_within. exact Hle.
Qed.

(** ** Controls and the coupling counterexample *)

Definition purse_x : purse := 1.

Definition nobody : purse -> bool := fun _ => false.

Definition zero_budget : budget := fun _ => 0.

(** The coupling counterexample to revision 2's collector (the TLA+ model
    of section 6.2, 2026-11-26): in for (x <- c & y <- c), c holds d1
    (owner X, balance 1 at R) and d2 (a client datum); pattern 0 matches d1
    and d2, pattern 1 matches only d2; E1 puts d1 first. With T = {}, play
    with Play-0 skips d1 (X fails), picks d2 for pattern 0 and finds no
    datum for pattern 1, so the Stored check holds. The restricted collector
    keeps nothing, because pattern 0 found a datum. With X listed at its
    balance, pattern 0 picks d1 and pattern 1 picks d2, so the join fires.
    Rule RC collects X. *)

Definition coupling_d1 : datum :=
  {| datum_owner := Some purse_x; datum_matches := fun i => Nat.eqb i 0 |}.

Definition coupling_d2 : datum := {| datum_owner := None; datum_matches := fun _ => true |}.

Definition coupling_group : group := ([0; 1], [coupling_d1; coupling_d2]).

Definition coupling_balance : budget := fun p => if Nat.eqb p purse_x then 1 else 0.

Theorem nc_restricted_collector_misses_coupling :
  unlisted_of nobody (restricted_kept (play0 nobody zero_budget) coupling_group) = [] /\
  group_fires (play0 nobody zero_budget) coupling_group = false /\
  group_fires (truth nobody zero_budget coupling_balance) coupling_group = true /\
  unlisted_of nobody (group_kept (play0 nobody zero_budget) coupling_group) = [purse_x].
Proof. vm_compute. repeat split. Qed.

(** T1's trace: in for (x <- c1 & y <- c2), c1 holds d_a (owner X,
    unlisted) and d_b (a client datum), and nothing on c2 matches. Play
    visits d_b first and never notes X, so its pass is final. A collector
    that keeps every visit collects X in replay's order d_a, d_b and rejects
    the honest record; the restricted collector keeps nothing. *)

Definition t1_da : datum := {| datum_owner := Some purse_x; datum_matches := fun _ => true |}.

Definition t1_db : datum := {| datum_owner := None; datum_matches := fun _ => true |}.

Definition t1_dc : datum := {| datum_owner := None; datum_matches := fun _ => false |}.

Definition t1_replay : list group := [([0], [t1_da; t1_db]); ([1], [t1_dc])].

Definition t1_play : list group := [([0], [t1_db; t1_da]); ([1], [t1_dc])].

Theorem nc_unrestricted_s4_rejects_honest_pass :
  Forall2 play_order_ok t1_replay t1_play /\
  join_seen (play0 nobody zero_budget) t1_play = [] /\
  join_fires (play0 nobody zero_budget) t1_replay = false /\
  unlisted_of nobody (join_seen (play0 nobody zero_budget) t1_replay) = [purse_x] /\
  collected nobody zero_budget t1_replay = [].
Proof.
  split.
  - unfold t1_replay, t1_play. constructor.
    + unfold play_order_ok. split; [reflexivity|]. right. split; [reflexivity|].
      cbn [snd]. apply perm_swap.
    + constructor; [|constructor].
      unfold play_order_ok. split; [reflexivity | left; reflexivity].
  - vm_compute. repeat split.
Qed.

(** The named event e: its admissible-candidate search visits every datum.
    A sink that collected these visits would collect X, which play's honest
    final pass never consulted. G's sink only logs, so C_U stays empty. *)

Definition event_visits (J : list group) : list purse :=
  flat_map (fun g => flat_map consult (snd g)) J.

Definition ne_join : list group := [([0], [t1_db; t1_da])].

Theorem nc_named_event_collects :
  join_seen (play0 nobody zero_budget) ne_join = [] /\
  unlisted_of nobody (event_visits ne_join) = [purse_x] /\
  collected nobody zero_budget ne_join = [].
Proof. vm_compute. repeat split. Qed.

(** A read entry with a forged budget: T lists X with budget 1 while R has
    0. The entry is in the read log and decides the outcome, so a replay
    with no post-drain verification accepts the forged outcome. *)

Definition only_x : purse -> bool := fun p => Nat.eqb p purse_x.

Definition forged_budget : budget := fun p => if Nat.eqb p purse_x then 1 else 0.

Definition fv_join : list group := [([0], [t1_da])].

Theorem nc_unverified_read_accepts_forged_budget :
  read_log only_x forged_budget fv_join = [purse_x] /\
  forged_budget purse_x <> zero_budget purse_x /\
  join_fires (play0 only_x forged_budget) fv_join = true /\
  join_fires (play0 only_x zero_budget) fv_join = false /\
  collected only_x forged_budget fv_join = [].
Proof.
  split; [vm_compute; reflexivity|].
  split; [vm_compute; intros H; discriminate H|].
  vm_compute. repeat split.
Qed.
