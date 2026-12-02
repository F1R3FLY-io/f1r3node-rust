(** * DelegationEscrow: delegated validator stake held on native escrows

    The ca-canary merge of 2026-11-25 (DR-139 item 13). It is the Rocq
    version of formal/tlaplus/cost_accounted_rho/DelegationEscrow.tla.

    A delegator moves REV from its own wallet to the escrow of the pair
    (delegator, validator) in its own deployment, and the native answers
    with a receipt. PoS records the receipt as a pending registration. The
    close admits a registration only if the receipt is unspent, the escrow
    covers the pair's committed stake plus the amount, the validator has a
    positive bond and is not withdrawing, the maximum effective bond allows
    it, and the delegator cap allows it. The close records the receipt as
    spent whether it admits the registration or not, and it returns the
    escrow's unbacked REV to the delegator. An undelegation moves active
    stake to a pending entry that unlocks after the cooldown. Its
    completion queues a payment that the close makes to the delegator,
    never to the caller. Only PoS's admin name moves REV out of an escrow.
    A slash moves the validator's stake (its self bond and its withdrawn
    stake in quarantine) and the active and pending delegated stake to the
    compute wallet.

    Part A defines the accounts and the move of REV from one account to
    another. It proves that a move keeps the total of every list of
    distinct accounts that holds both accounts, that it lowers only its
    source, and the same facts for the slash's moves out of the escrows of
    one validator.

    Part B defines the PoS ledger and its steps in a section over the
    delegators, the validators, the delegator cap, the maximum effective
    bond, the minimum delegation and the cooldown. Natural-number
    subtraction stops at 0, so a result about a step that subtracts takes
    the premise that excludes the cut-off: [covers] for an escrow and
    [bond_holds_stake] for a bond. Part B proves:
    - conservation: each step that moves REV keeps the total of every list
      of distinct accounts that holds the accounts it moves between, and
      so the total of [all_accounts]; the other steps move no REV, and the
      deposit lowers no escrow;
    - cover: every step keeps each escrow at or above the pair's active,
      pending and queued stake;
    - payment: a completion waits for its unlock and queues a payment to
      the delegator; a payment raises only its payee and empties the
      entry, and a second payment moves nothing; the sweep leaves exactly
      the committed stake in the escrow;
    - slash: the slash leaves no bond and no active or pending stake of
      the validator, moves exactly that stake to the compute wallet, takes
      from each escrow of the validator only the pair's active and pending
      stake, and leaves the escrows of the other validators alone;
    - bond: every step keeps each bond equal to the self bond plus the
      quarantine;
    - receipts: an examined receipt is recorded as spent, a spent receipt
      credits nothing, and a receipt credits its pair at most once;
    - weight: every step keeps the delegated totals equal to the sum of
      the active stake, so the weight is the self bond plus the delegated
      stake while the self bond is positive; and the delegator cap holds.

    Part C states twelve negative controls on concrete states, one for
    each failing configuration of the TLA+ model: SlashToNowhere,
    SkipCover, ReleaseToCaller, EarlyRelease, SlashMissesPending,
    SkipWithdrawn, SlashWholeEscrow, OpenAdmin, NoSpentSet, PayTwice,
    PendingCounts and NoCap. Each control runs its defective step and
    states the property that the defect breaks; most also run the correct
    step on the same state. The results have no axiom. *)

From Stdlib Require Import Arith Bool Lia Lists.List.
Import ListNotations.

(** ** Part A: accounts and moves *)

(** A delegator's wallet, a validator's wallet, a validator's native bond
    channel, the escrow of a pair (delegator, validator), and the compute
    wallet. *)
Inductive account : Type :=
| Wallet (d : nat) | VWallet (v : nat) | Bond (v : nat)
| Escrow (d v : nat) | Compute.

Definition account_eq_dec (a b : account) : {a = b} + {a <> b}.
Proof. decide equality; apply Nat.eq_dec. Defined.

Definition balances := account -> nat.

(** A move of [x] from [src] to [dst]. A move from an account to itself
    moves nothing. *)
Definition move (b : balances) (src dst : account) (x : nat) : balances :=
  fun a => if account_eq_dec src dst then b a
           else if account_eq_dec a src then b a - x
           else if account_eq_dec a dst then b a + x else b a.

Arguments move : simpl never.

Fixpoint total (b : balances) (accts : list account) : nat :=
  match accts with [] => 0 | a :: rest => b a + total b rest end.

Definition holds_all (accts moved : list account) : Prop :=
  forall a, In a moved -> In a accts.

Lemma escrow_injective : forall d v d' v',
  Escrow d v = Escrow d' v' -> d = d' /\ v = v'.
Proof. intros d v d' v' Heq. injection Heq as Hd Hv. split; assumption. Qed.

Lemma move_at_source : forall b src dst x,
  src <> dst -> move b src dst x src = b src - x.
Proof.
  intros b src dst x Hne. unfold move.
  destruct (account_eq_dec src dst); [contradiction |].
  destruct (account_eq_dec src src); [reflexivity | congruence].
Qed.

Lemma move_at_destination : forall b src dst x,
  src <> dst -> move b src dst x dst = b dst + x.
Proof.
  intros b src dst x Hne. unfold move.
  destruct (account_eq_dec src dst); [contradiction |].
  destruct (account_eq_dec dst src); [congruence |].
  destruct (account_eq_dec dst dst); [reflexivity | congruence].
Qed.

Lemma move_elsewhere : forall b src dst x a,
  a <> src -> a <> dst -> move b src dst x a = b a.
Proof.
  intros b src dst x a Hsrc Hdst. unfold move.
  destruct (account_eq_dec src dst); [reflexivity |].
  destruct (account_eq_dec a src); [contradiction |].
  destruct (account_eq_dec a dst); [contradiction | reflexivity].
Qed.

Lemma move_zero : forall b src dst a, move b src dst 0 a = b a.
Proof.
  intros b src dst a. unfold move.
  destruct (account_eq_dec src dst); [reflexivity |].
  destruct (account_eq_dec a src); [lia |].
  destruct (account_eq_dec a dst); lia.
Qed.

Lemma move_lowers_only_its_source : forall b src dst x a,
  move b src dst x a < b a -> a = src.
Proof.
  intros b src dst x a Hlower. unfold move in Hlower.
  destruct (account_eq_dec src dst); [exfalso; lia |].
  destruct (account_eq_dec a src) as [Hsrc | _]; [exact Hsrc |].
  destruct (account_eq_dec a dst); exfalso; lia.
Qed.

Lemma move_raises_only_its_destination : forall b src dst x a,
  b a < move b src dst x a -> a = dst.
Proof.
  intros b src dst x a Hraise. unfold move in Hraise.
  destruct (account_eq_dec src dst); [exfalso; lia |].
  destruct (account_eq_dec a src); [exfalso; lia |].
  destruct (account_eq_dec a dst) as [Hdst | _]; [exact Hdst | exfalso; lia].
Qed.

Lemma move_never_lowers_another : forall b src dst x a,
  a <> src -> b a <= move b src dst x a.
Proof.
  intros b src dst x a Hsrc. unfold move.
  destruct (account_eq_dec src dst); [lia |].
  destruct (account_eq_dec a src); [contradiction |].
  destruct (account_eq_dec a dst); lia.
Qed.

Lemma total_ext : forall b b' accts,
  (forall a, In a accts -> b a = b' a) -> total b accts = total b' accts.
Proof.
  intros b b' accts. induction accts as [| a rest IH]; intros Hsame; simpl;
    [reflexivity |].
  rewrite (Hsame a (or_introl eq_refl)). f_equal.
  apply IH. intros a' Hin. apply Hsame. right. exact Hin.
Qed.

(** Each occurrence of [src] in the list loses [x] and each occurrence of
    [dst] gains [x]. *)
Lemma total_move_count : forall b src dst x accts,
  src <> dst -> x <= b src ->
  total (move b src dst x) accts + count_occ account_eq_dec accts src * x
  = total b accts + count_occ account_eq_dec accts dst * x.
Proof.
  intros b src dst x accts Hne Hle.
  induction accts as [| a rest IH]; simpl; [reflexivity |].
  destruct (account_eq_dec a src) as [-> | Hsrc].
  - destruct (account_eq_dec src dst); [contradiction |].
    rewrite move_at_source by exact Hne. simpl. lia.
  - destruct (account_eq_dec a dst) as [-> | Hdst].
    + rewrite move_at_destination by exact Hne. simpl. lia.
    + rewrite move_elsewhere by assumption. lia.
Qed.

Lemma move_preserves_total : forall b src dst x accts,
  NoDup accts -> In src accts -> In dst accts -> x <= b src ->
  total (move b src dst x) accts = total b accts.
Proof.
  intros b src dst x accts Hnodup Hsrc Hdst Hle.
  destruct (account_eq_dec src dst) as [<- | Hne].
  - apply total_ext. intros a _. unfold move.
    destruct (account_eq_dec src src); [reflexivity | congruence].
  - pose proof (total_move_count b src dst x accts Hne Hle) as Hcount.
    pose proof (proj1 (@NoDup_count_occ' account account_eq_dec accts) Hnodup)
      as Hone.
    rewrite (Hone src Hsrc), (Hone dst Hdst) in Hcount. lia.
Qed.

(** Sums over a list of delegators. *)
Fixpoint sum_over (g : nat -> nat) (l : list nat) : nat :=
  match l with [] => 0 | d :: rest => g d + sum_over g rest end.

Lemma fold_right_is_sum_over : forall (g : nat -> nat) l,
  fold_right (fun d acc => g d + acc) 0 l = sum_over g l.
Proof.
  intros g l. induction l as [| d rest IH]; simpl; [reflexivity |].
  rewrite IH. reflexivity.
Qed.

Lemma sum_over_ext : forall g g' l,
  (forall d, In d l -> g d = g' d) -> sum_over g l = sum_over g' l.
Proof.
  intros g g' l. induction l as [| d rest IH]; intros Hsame; simpl;
    [reflexivity |].
  rewrite (Hsame d (or_introl eq_refl)). f_equal.
  apply IH. intros d' Hin. apply Hsame. right. exact Hin.
Qed.

Lemma sum_over_zero : forall g l,
  (forall d, In d l -> g d = 0) -> sum_over g l = 0.
Proof.
  intros g l. induction l as [| d rest IH]; intros Hzero; simpl;
    [reflexivity |].
  rewrite (Hzero d (or_introl eq_refl)), IH; [reflexivity |].
  intros d' Hin. apply Hzero. right. exact Hin.
Qed.

(** Changing the summand at one delegator [d] of a list without
    duplicates changes the sum by the change at [d]. *)
Lemma sum_over_point : forall g g' l d,
  NoDup l -> In d l -> (forall d', d' <> d -> g' d' = g d') ->
  sum_over g' l + g d = sum_over g l + g' d.
Proof.
  intros g g' l d Hnodup.
  induction Hnodup as [| a rest Hnotin Hnodup IH]; intros Hin Hsame;
    [destruct Hin |].
  simpl. destruct Hin as [-> | Hin].
  - rewrite (sum_over_ext g' g rest); [lia |].
    intros d' Hd'. apply Hsame. intro Heq. subst. contradiction.
  - assert (a <> d) as Hne by (intro Heq; subst; contradiction).
    rewrite (Hsame a Hne). specialize (IH Hin Hsame). lia.
Qed.

(** The slash's moves: for each delegator [d] of [ds], [amount d] from the
    escrow of (d, v) to the compute wallet. *)
Fixpoint move_escrows (amount : nat -> nat) (v : nat) (b : balances)
    (ds : list nat) : balances :=
  match ds with
  | [] => b
  | d :: rest => move (move_escrows amount v b rest) (Escrow d v) Compute (amount d)
  end.

Lemma move_escrows_elsewhere : forall amount v b ds a,
  (forall d, In d ds -> a <> Escrow d v) -> a <> Compute ->
  move_escrows amount v b ds a = b a.
Proof.
  intros amount v b ds a. induction ds as [| d rest IH]; intros Hesc Hcomp;
    simpl; [reflexivity |].
  rewrite move_elsewhere.
  - apply IH; [| exact Hcomp]. intros d' Hin. apply Hesc. right. exact Hin.
  - apply Hesc. left. reflexivity.
  - exact Hcomp.
Qed.

Lemma move_escrows_at : forall amount v b ds d,
  NoDup ds -> In d ds -> amount d <= b (Escrow d v) ->
  move_escrows amount v b ds (Escrow d v) + amount d = b (Escrow d v).
Proof.
  intros amount v b ds d Hnodup.
  induction Hnodup as [| a rest Hnotin Hnodup IH]; intros Hin Hle;
    [destruct Hin |].
  simpl. destruct Hin as [-> | Hin].
  - rewrite move_at_source by discriminate.
    rewrite move_escrows_elsewhere; [lia | | discriminate].
    intros d' Hd' Heq. apply escrow_injective in Heq as [Hdd _]. subst.
    contradiction.
  - rewrite move_elsewhere; [apply IH; assumption | | discriminate].
    intro Heq. apply escrow_injective in Heq as [Hda _]. subst. contradiction.
Qed.

Lemma move_escrows_compute : forall amount v b ds,
  move_escrows amount v b ds Compute = b Compute + sum_over amount ds.
Proof.
  intros amount v b ds. induction ds as [| d rest IH]; simpl; [lia |].
  rewrite move_at_destination by discriminate. rewrite IH. lia.
Qed.

Lemma move_escrows_total : forall amount v b ds accts,
  NoDup ds -> NoDup accts -> In Compute accts ->
  (forall d, In d ds -> In (Escrow d v) accts) ->
  (forall d, In d ds -> amount d <= b (Escrow d v)) ->
  total (move_escrows amount v b ds) accts = total b accts.
Proof.
  intros amount v b ds accts Hds Haccts Hcomp.
  induction Hds as [| d rest Hnotin Hrest IH]; intros Hin Hle; simpl;
    [reflexivity |].
  rewrite move_preserves_total.
  - apply IH.
    + intros d' Hd'. apply Hin. right. exact Hd'.
    + intros d' Hd'. apply Hle. right. exact Hd'.
  - exact Haccts.
  - apply Hin. left. reflexivity.
  - exact Hcomp.
  - rewrite move_escrows_elsewhere.
    + apply Hle. left. reflexivity.
    + intros d' Hd' Heq. apply escrow_injective in Heq as [Hdd _]. subst.
      contradiction.
    + discriminate.
Qed.

(** ** Part B: the PoS ledger and its steps *)

(** A pending undelegation, a queued payment, and the state. [bal] holds
    the REV of every account. [self_bond] is PoS [allBonds], [quarantine]
    the withdrawn stake still in the bond channel ([releases]),
    [withdrawing] the withdrawing validators, [active d v] and [totals v]
    the ledger [delegations] and [delegatedTotals], [pend] and [queue] the
    pending undelegations and the completed ones that the close pays,
    [spent] the spent receipts, [credited r] the times receipt [r] was
    credited, and [blk] the current block. *)
Record entry := mkEntry { e_amt : nat; e_unlock : nat }.
Record queued := mkQueued { q_amt : nat; q_payee : nat; q_unlock : nat }.
Record state := mkState {
  bal : balances; self_bond : nat -> nat; quarantine : nat -> nat;
  withdrawing : list nat;
  active : nat -> nat -> nat; totals : nat -> nat;
  pend : nat -> nat -> entry; queue : nat -> nat -> queued;
  spent : list nat; credited : nat -> nat; blk : nat }.

Definition upd {X : Type} (f : nat -> X) (k : nat) (x : X) : nat -> X :=
  fun k' => if Nat.eqb k' k then x else f k'.

Definition upd2 {X : Type} (f : nat -> nat -> X) (d v : nat) (x : X)
    : nat -> nat -> X :=
  fun d' v' => if Nat.eqb d' d then if Nat.eqb v' v then x else f d' v'
               else f d' v'.

Arguments upd : simpl never.
Arguments upd2 : simpl never.

Lemma upd_same : forall (X : Type) (f : nat -> X) k x, upd f k x k = x.
Proof. intros X f k x. unfold upd. rewrite Nat.eqb_refl. reflexivity. Qed.

Lemma upd_other : forall (X : Type) (f : nat -> X) k x k',
  k' <> k -> upd f k x k' = f k'.
Proof.
  intros X f k x k' Hne. unfold upd.
  destruct (Nat.eqb_spec k' k); [contradiction | reflexivity].
Qed.

Lemma upd2_same : forall (X : Type) (f : nat -> nat -> X) d v x,
  upd2 f d v x d v = x.
Proof. intros X f d v x. unfold upd2. rewrite !Nat.eqb_refl. reflexivity. Qed.

Lemma upd2_other_delegator : forall (X : Type) (f : nat -> nat -> X) d v x d' v',
  d' <> d -> upd2 f d v x d' v' = f d' v'.
Proof.
  intros X f d v x d' v' Hne. unfold upd2.
  destruct (Nat.eqb_spec d' d); [contradiction | reflexivity].
Qed.

Lemma upd2_other_validator : forall (X : Type) (f : nat -> nat -> X) d v x d' v',
  v' <> v -> upd2 f d v x d' v' = f d' v'.
Proof.
  intros X f d v x d' v' Hne. unfold upd2.
  destruct (Nat.eqb_spec d' d); [| reflexivity].
  destruct (Nat.eqb_spec v' v); [contradiction | reflexivity].
Qed.

(** The column [v] of [upd2 f d v x] sums to the column of [f] with [f d v]
    replaced by [x]. *)
Lemma sum_upd2_column : forall (f : nat -> nat -> nat) l d v x,
  NoDup l -> In d l ->
  sum_over (fun d' => upd2 f d v x d' v) l + f d v
  = sum_over (fun d' => f d' v) l + x.
Proof.
  intros f l d v x Hnodup Hin.
  pose proof (sum_over_point (fun d' => f d' v) (fun d' => upd2 f d v x d' v)
                l d Hnodup Hin) as Hpoint.
  cbv beta in Hpoint. rewrite upd2_same in Hpoint. apply Hpoint.
  intros d' Hne. apply upd2_other_delegator. exact Hne.
Qed.

Lemma filter_point_length : forall (f g : nat -> bool) l d,
  NoDup l -> (forall x, x <> d -> f x = g x) ->
  length (filter f l) <= length (filter g l) + 1.
Proof.
  intros f g l d Hnodup Hsame.
  induction Hnodup as [| a rest Hnotin Hnodup IH]; simpl; [lia |].
  destruct (Nat.eq_dec a d) as [-> | Hne].
  - rewrite (filter_ext_in f g rest).
    + destruct (f d), (g d); simpl; lia.
    + intros x Hx. apply Hsame. intro Heq. subst. contradiction.
  - rewrite (Hsame a Hne). destruct (g a); simpl; lia.
Qed.

Lemma existsb_eqb_in : forall r l, In r l -> existsb (Nat.eqb r) l = true.
Proof.
  intros r l Hin. apply existsb_exists. exists r.
  split; [exact Hin | apply Nat.eqb_refl].
Qed.

Lemma existsb_eqb_false : forall r l, existsb (Nat.eqb r) l = false -> ~ In r l.
Proof.
  intros r l Hfalse Hin. rewrite (existsb_eqb_in r l Hin) in Hfalse.
  discriminate.
Qed.

(** The kind of an account, to tell the parts of [all_accounts] apart. *)
Definition kind (a : account) : nat :=
  match a with
  | Wallet _ => 0 | VWallet _ => 1 | Bond _ => 2 | Escrow _ _ => 3
  | Compute => 4
  end.

Lemma map_nodup : forall (f : nat -> account) l,
  (forall x y, f x = f y -> x = y) -> NoDup l -> NoDup (map f l).
Proof.
  intros f l Hinj Hnodup.
  induction Hnodup as [| x rest Hnotin Hnodup IH]; simpl.
  - constructor.
  - constructor; [| exact IH].
    intro Hin. apply in_map_iff in Hin as [y [Hyx Hy]].
    apply Hinj in Hyx. subst. contradiction.
Qed.

Lemma kind_in_escrows : forall ds vs a,
  In a (flat_map (fun d => map (Escrow d) vs) ds) -> kind a = 3.
Proof.
  intros ds vs a Hin. apply in_flat_map in Hin as [d [_ Hin]].
  apply in_map_iff in Hin as [v [<- _]]. reflexivity.
Qed.

Lemma escrows_nodup : forall ds vs, NoDup ds -> NoDup vs ->
  NoDup (flat_map (fun d => map (Escrow d) vs) ds).
Proof.
  intros ds vs Hds Hvs.
  induction Hds as [| d rest Hnotin Hds IH]; simpl; [constructor |].
  apply NoDup_app; [| exact IH |].
  - apply map_nodup; [| exact Hvs]. intros x y Heq. injection Heq. auto.
  - intros a Hin Hin'. apply in_map_iff in Hin as [v [<- _]].
    apply in_flat_map in Hin' as [d' [Hd' Hin']].
    apply in_map_iff in Hin' as [v' [Heq _]].
    injection Heq as Hdd Hvv. subst. contradiction.
Qed.

Lemma kind_after_wallets : forall ds vs a,
  In a (map VWallet vs ++ map Bond vs
        ++ flat_map (fun d => map (Escrow d) vs) ds ++ [Compute]) ->
  1 <= kind a.
Proof.
  intros ds vs a Hin. rewrite !in_app_iff in Hin.
  destruct Hin as [Hin | [Hin | [Hin | Hin]]].
  - apply in_map_iff in Hin as [x [<- _]]. simpl. lia.
  - apply in_map_iff in Hin as [x [<- _]]. simpl. lia.
  - apply kind_in_escrows in Hin. lia.
  - destruct Hin as [<- | []]. simpl. lia.
Qed.

Lemma kind_after_validator_wallets : forall ds vs a,
  In a (map Bond vs ++ flat_map (fun d => map (Escrow d) vs) ds ++ [Compute]) ->
  2 <= kind a.
Proof.
  intros ds vs a Hin. rewrite !in_app_iff in Hin.
  destruct Hin as [Hin | [Hin | Hin]].
  - apply in_map_iff in Hin as [x [<- _]]. simpl. lia.
  - apply kind_in_escrows in Hin. lia.
  - destruct Hin as [<- | []]. simpl. lia.
Qed.

Lemma kind_after_bonds : forall ds vs a,
  In a (flat_map (fun d => map (Escrow d) vs) ds ++ [Compute]) -> 3 <= kind a.
Proof.
  intros ds vs a Hin. rewrite in_app_iff in Hin.
  destruct Hin as [Hin | Hin].
  - apply kind_in_escrows in Hin. lia.
  - destruct Hin as [<- | []]. simpl. lia.
Qed.

Section Delegation.
Variables (delegators validators : list nat)
          (cap max_effective min_delegation epoch : nat).
Hypotheses (delegators_nodup : NoDup delegators)
           (validators_nodup : NoDup validators).

Definition all_accounts : list account :=
  map Wallet delegators ++ map VWallet validators ++ map Bond validators
  ++ flat_map (fun d => map (Escrow d) validators) delegators ++ [Compute].

Definition committed s d v :=
  active s d v + e_amt (pend s d v) + q_amt (queue s d v).
Definition covers s := forall d v, committed s d v <= bal s (Escrow d v).
Definition bond_holds_stake s v :=
  bal s (Bond v) = self_bond s v + quarantine s v.
Definition delegated s v :=
  fold_right (fun d acc => active s d v + acc) 0 delegators.
Definition delegated_exposure s v :=
  fold_right (fun d acc => active s d v + e_amt (pend s d v) + acc) 0 delegators.
Definition members s v := filter (fun d => 0 <? active s d v) delegators.
Definition weight s v :=
  if 0 <? self_bond s v then self_bond s v + totals s v else 0.
Definition admissible s r d v amt : bool :=
  negb (existsb (Nat.eqb r) (spent s)) && (min_delegation <=? amt)
  && (0 <? self_bond s v) && negb (existsb (Nat.eqb v) (withdrawing s))
  && (self_bond s v + totals s v + amt <=? max_effective)
  && ((0 <? active s d v) || (length (members s v) <? cap))
  && (committed s d v + amt <=? bal s (Escrow d v)).

(** rho:rev:bond "delegate": a journalled move from [Wallet d] to
    [Escrow d v] in the delegator's own run. *)
Definition deposit (s : state) (d v amt : nat) : option state :=
  if amt <=? bal s (Wallet d) then
    Some {| bal := move (bal s) (Wallet d) (Escrow d v) amt;
            self_bond := self_bond s; quarantine := quarantine s;
            withdrawing := withdrawing s; active := active s; totals := totals s;
            pend := pend s; queue := queue s; spent := spent s;
            credited := credited s; blk := blk s |}
  else None.

(** The two outcomes of one registration in the close's fold: both record
    the receipt as spent; only an admission credits the pair. *)
Definition credit_registration (s : state) (r d v amt : nat) : state :=
  {| bal := bal s; self_bond := self_bond s; quarantine := quarantine s;
     withdrawing := withdrawing s;
     active := upd2 (active s) d v (active s d v + amt);
     totals := upd (totals s) v (totals s v + amt);
     pend := pend s; queue := queue s; spent := r :: spent s;
     credited := upd (credited s) r (credited s r + 1); blk := blk s |}.

Definition refuse_registration (s : state) (r : nat) : state :=
  {| bal := bal s; self_bond := self_bond s; quarantine := quarantine s;
     withdrawing := withdrawing s; active := active s; totals := totals s;
     pend := pend s; queue := queue s; spent := r :: spent s;
     credited := credited s; blk := blk s |}.

Definition admit (s : state) (r d v amt : nat) : state :=
  if admissible s r d v amt then credit_registration s r d v amt
  else refuse_registration s r.

Definition undelegate (s : state) (d v amt : nat) : option state :=
  if (amt <=? active s d v) && (e_amt (pend s d v) =? 0) then
    Some {| bal := bal s; self_bond := self_bond s; quarantine := quarantine s;
            withdrawing := withdrawing s;
            active := upd2 (active s) d v (active s d v - amt);
            totals := upd (totals s) v (totals s v - amt);
            pend := upd2 (pend s) d v (mkEntry amt (blk s + epoch));
            queue := queue s; spent := spent s; credited := credited s;
            blk := blk s |}
  else None.

(** The pending entry of (d, v) joins the queue, to be paid to [payee]. *)
Definition queue_payment (s : state) (d v payee : nat) : state :=
  {| bal := bal s; self_bond := self_bond s; quarantine := quarantine s;
     withdrawing := withdrawing s; active := active s; totals := totals s;
     pend := upd2 (pend s) d v (mkEntry 0 0);
     queue := upd2 (queue s) d v
                (mkQueued (q_amt (queue s d v) + e_amt (pend s d v)) payee
                          (Nat.max (q_unlock (queue s d v)) (e_unlock (pend s d v))));
     spent := spent s; credited := credited s; blk := blk s |}.

(** Caller [c] presents the handle of [d]; the payee is [d]. *)
Definition complete (s : state) (c d v : nat) : option state :=
  if (0 <? e_amt (pend s d v)) && (e_unlock (pend s d v) <=? blk s)
  then Some (queue_payment s d v d) else None.

Definition pay (s : state) (d v : nat) : state :=
  {| bal := move (bal s) (Escrow d v) (Wallet (q_payee (queue s d v)))
                 (q_amt (queue s d v));
     self_bond := self_bond s; quarantine := quarantine s;
     withdrawing := withdrawing s; active := active s; totals := totals s;
     pend := pend s; queue := upd2 (queue s) d v (mkQueued 0 d 0);
     spent := spent s; credited := credited s; blk := blk s |}.

Definition sweep (s : state) (d v : nat) : state :=
  {| bal := move (bal s) (Escrow d v) (Wallet d)
                 (bal s (Escrow d v) - committed s d v);
     self_bond := self_bond s; quarantine := quarantine s;
     withdrawing := withdrawing s; active := active s; totals := totals s;
     pend := pend s; queue := queue s; spent := spent s;
     credited := credited s; blk := blk s |}.

Definition withdraw (s : state) (v : nat) : state :=
  {| bal := bal s; self_bond := self_bond s; quarantine := quarantine s;
     withdrawing := v :: withdrawing s;
     active := fun d' v' => if Nat.eqb v' v then 0 else active s d' v';
     totals := upd (totals s) v 0;
     pend := fun d' v' =>
               if Nat.eqb v' v then
                 if 0 <? active s d' v then
                   mkEntry (e_amt (pend s d' v) + active s d' v)
                           (Nat.max (e_unlock (pend s d' v)) (blk s + epoch))
                 else pend s d' v'
               else pend s d' v';
     queue := queue s; spent := spent s; credited := credited s;
     blk := blk s |}.

Definition epoch_move (s : state) (v : nat) : state :=
  {| bal := bal s; self_bond := upd (self_bond s) v 0;
     quarantine := upd (quarantine s) v (quarantine s v + self_bond s v);
     withdrawing := withdrawing s; active := active s; totals := totals s;
     pend := pend s; queue := queue s; spent := spent s;
     credited := credited s; blk := blk s |}.

Definition release_validator (s : state) (v : nat) : state :=
  {| bal := move (bal s) (Bond v) (VWallet v) (quarantine s v);
     self_bond := self_bond s; quarantine := upd (quarantine s) v 0;
     withdrawing := withdrawing s; active := active s; totals := totals s;
     pend := pend s; queue := queue s; spent := spent s;
     credited := credited s; blk := blk s |}.

Definition slash (s : state) (v : nat) : state :=
  {| bal := move_escrows (fun d => active s d v + e_amt (pend s d v)) v
              (move (bal s) (Bond v) Compute (self_bond s v + quarantine s v))
              delegators;
     self_bond := upd (self_bond s) v 0; quarantine := upd (quarantine s) v 0;
     withdrawing := withdrawing s;
     active := fun d' v' => if Nat.eqb v' v then 0 else active s d' v';
     totals := upd (totals s) v 0;
     pend := fun d' v' => if Nat.eqb v' v then mkEntry 0 0 else pend s d' v';
     queue := queue s; spent := spent s; credited := credited s;
     blk := blk s |}.

Lemma delegated_is_sum : forall s v,
  delegated s v = sum_over (fun d => active s d v) delegators.
Proof.
  intros s v. unfold delegated.
  exact (fold_right_is_sum_over (fun d => active s d v) delegators).
Qed.

Lemma delegated_exposure_is_sum : forall s v,
  delegated_exposure s v
  = sum_over (fun d => active s d v + e_amt (pend s d v)) delegators.
Proof.
  intros s v. unfold delegated_exposure.
  exact (fold_right_is_sum_over (fun d => active s d v + e_amt (pend s d v))
           delegators).
Qed.

Lemma all_accounts_nodup : NoDup all_accounts.
Proof.
  unfold all_accounts. apply NoDup_app.
  - apply map_nodup; [| exact delegators_nodup].
    intros x y Heq. injection Heq. auto.
  - apply NoDup_app.
    + apply map_nodup; [| exact validators_nodup].
      intros x y Heq. injection Heq. auto.
    + apply NoDup_app.
      * apply map_nodup; [| exact validators_nodup].
        intros x y Heq. injection Heq. auto.
      * apply NoDup_app.
        -- exact (escrows_nodup delegators validators delegators_nodup
                    validators_nodup).
        -- constructor; [intros [] | constructor].
        -- intros a Hin [<- | []]. apply kind_in_escrows in Hin.
           simpl in Hin. discriminate.
      * intros a Hin Hin'. apply in_map_iff in Hin as [x [<- _]].
        apply kind_after_bonds in Hin'. simpl in Hin'. lia.
    + intros a Hin Hin'. apply in_map_iff in Hin as [x [<- _]].
      apply kind_after_validator_wallets in Hin'. simpl in Hin'. lia.
  - intros a Hin Hin'. apply in_map_iff in Hin as [x [<- _]].
    apply kind_after_wallets in Hin'. simpl in Hin'. lia.
Qed.

(** Every account of a delegator of [delegators] and a validator of
    [validators] is in [all_accounts], so [holds_all all_accounts] holds
    for the accounts that each step moves between. *)
Lemma all_accounts_members : forall d v, In d delegators -> In v validators ->
  In (Wallet d) all_accounts /\ In (VWallet v) all_accounts
  /\ In (Bond v) all_accounts /\ In (Escrow d v) all_accounts
  /\ In Compute all_accounts.
Proof.
  intros d v Hd Hv. unfold all_accounts. rewrite !in_app_iff.
  split; [left; apply in_map; exact Hd |].
  split; [right; left; apply in_map; exact Hv |].
  split; [right; right; left; apply in_map; exact Hv |].
  split.
  - right; right; right; left. apply in_flat_map. exists d.
    split; [exact Hd | apply in_map; exact Hv].
  - right; right; right; right. left. reflexivity.
Qed.

(** *** Conservation *)

Theorem deposit_conserves : forall s s' d v amt accts,
  deposit s d v amt = Some s' -> NoDup accts ->
  holds_all accts [Wallet d; Escrow d v] ->
  total (bal s') accts = total (bal s) accts.
Proof.
  intros s s' d v amt accts Hstep Hnodup Hholds. unfold deposit in Hstep.
  destruct (amt <=? bal s (Wallet d)) eqn:Hle; [| discriminate].
  injection Hstep as <-. simpl. apply Nat.leb_le in Hle.
  apply move_preserves_total; [exact Hnodup | | | exact Hle];
    apply Hholds; simpl; auto.
Qed.

Theorem pay_conserves : forall s d v accts,
  covers s -> NoDup accts ->
  holds_all accts [Escrow d v; Wallet (q_payee (queue s d v))] ->
  total (bal (pay s d v)) accts = total (bal s) accts.
Proof.
  intros s d v accts Hcov Hnodup Hholds. specialize (Hcov d v).
  unfold committed in Hcov. unfold pay. simpl.
  apply move_preserves_total; [exact Hnodup | | | lia];
    apply Hholds; simpl; auto.
Qed.

Theorem sweep_conserves : forall s d v accts,
  covers s -> NoDup accts -> holds_all accts [Escrow d v; Wallet d] ->
  total (bal (sweep s d v)) accts = total (bal s) accts.
Proof.
  intros s d v accts _ Hnodup Hholds. unfold sweep. simpl.
  apply move_preserves_total; [exact Hnodup | | | lia];
    apply Hholds; simpl; auto.
Qed.

Theorem release_validator_conserves : forall s v accts,
  bond_holds_stake s v -> NoDup accts -> holds_all accts [Bond v; VWallet v] ->
  total (bal (release_validator s v)) accts = total (bal s) accts.
Proof.
  intros s v accts Hstake Hnodup Hholds. unfold bond_holds_stake in Hstake.
  unfold release_validator. simpl.
  apply move_preserves_total; [exact Hnodup | | | lia];
    apply Hholds; simpl; auto.
Qed.

Theorem slash_conserves : forall s v accts,
  covers s -> bond_holds_stake s v -> NoDup accts ->
  holds_all accts (Bond v :: Compute :: map (fun d => Escrow d v) delegators) ->
  total (bal (slash s v)) accts = total (bal s) accts.
Proof.
  intros s v accts Hcov Hstake Hnodup Hholds. unfold bond_holds_stake in Hstake.
  unfold slash. simpl. rewrite move_escrows_total.
  - apply move_preserves_total; [exact Hnodup | | | lia];
      apply Hholds; simpl; auto.
  - exact delegators_nodup.
  - exact Hnodup.
  - apply Hholds. simpl. auto.
  - intros d Hd. apply Hholds. simpl. right. right.
    apply in_map_iff. exists d. split; [reflexivity | exact Hd].
  - intros d _. cbv beta. rewrite move_elsewhere by discriminate.
    specialize (Hcov d v). unfold committed in Hcov. lia.
Qed.

Theorem admit_moves_no_rev : forall s r d v amt a,
  bal (admit s r d v amt) a = bal s a.
Proof.
  intros s r d v amt a. unfold admit;
  destruct (admissible s r d v amt); reflexivity.
Qed.

Theorem undelegate_moves_no_rev : forall s s' d v amt a,
  undelegate s d v amt = Some s' -> bal s' a = bal s a.
Proof.
  intros s s' d v amt a Hstep. unfold undelegate in Hstep.
  destruct ((amt <=? active s d v) && (e_amt (pend s d v) =? 0));
    [| discriminate].
  injection Hstep as <-. reflexivity.
Qed.

Theorem complete_moves_no_rev : forall s s' c d v a,
  complete s c d v = Some s' -> bal s' a = bal s a.
Proof.
  intros s s' c d v a Hstep. unfold complete in Hstep.
  destruct ((0 <? e_amt (pend s d v)) && (e_unlock (pend s d v) <=? blk s));
    [| discriminate].
  injection Hstep as <-. reflexivity.
Qed.

Theorem withdraw_moves_no_rev : forall s v a, bal (withdraw s v) a = bal s a.
Proof. intros s v a. reflexivity. Qed.

Theorem epoch_move_moves_no_rev : forall s v a, bal (epoch_move s v) a = bal s a.
Proof. intros s v a. reflexivity. Qed.

Theorem deposit_never_lowers_an_escrow : forall s s' d v amt d' v',
  deposit s d v amt = Some s' -> bal s (Escrow d' v') <= bal s' (Escrow d' v').
Proof.
  intros s s' d v amt d' v' Hstep. unfold deposit in Hstep.
  destruct (amt <=? bal s (Wallet d)); [| discriminate].
  injection Hstep as <-. simpl.
  apply move_never_lowers_another. discriminate.
Qed.

(** *** Cover *)

Theorem deposit_keeps_cover : forall s s' d v amt,
  covers s -> deposit s d v amt = Some s' -> covers s'.
Proof.
  intros s s' d v amt Hcov Hstep d' v'.
  pose proof (deposit_never_lowers_an_escrow s s' d v amt d' v' Hstep) as Hesc.
  specialize (Hcov d' v'). unfold deposit in Hstep.
  destruct (amt <=? bal s (Wallet d)); [| discriminate].
  injection Hstep as <-. unfold committed in *. simpl in *. lia.
Qed.

Theorem admit_keeps_cover : forall s r d v amt,
  covers s -> covers (admit s r d v amt).
Proof.
  intros s r d v amt Hcov d' v'. unfold admit;
  destruct (admissible s r d v amt) eqn:Hadm.
  - unfold admissible in Hadm. rewrite !andb_true_iff in Hadm.
    destruct Hadm as [_ Hroom]. apply Nat.leb_le in Hroom.
    pose proof (Hcov d v) as Hdv. specialize (Hcov d' v').
    unfold credit_registration, committed in *. simpl.
    destruct (Nat.eq_dec d' d) as [-> | Hd].
    + destruct (Nat.eq_dec v' v) as [-> | Hv].
      * rewrite upd2_same. lia.
      * rewrite upd2_other_validator by exact Hv. exact Hcov.
    + rewrite upd2_other_delegator by exact Hd. exact Hcov.
  - specialize (Hcov d' v'). exact Hcov.
Qed.

Theorem undelegate_keeps_cover : forall s s' d v amt,
  covers s -> undelegate s d v amt = Some s' -> covers s'.
Proof.
  intros s s' d v amt Hcov Hstep d' v'. pose proof (Hcov d v) as Hdv.
  specialize (Hcov d' v'). unfold undelegate in Hstep.
  destruct ((amt <=? active s d v) && (e_amt (pend s d v) =? 0)) eqn:Hok;
    [| discriminate].
  apply andb_true_iff in Hok as [Hle Hzero].
  apply Nat.leb_le in Hle. apply Nat.eqb_eq in Hzero.
  injection Hstep as <-. unfold committed in *. simpl.
  destruct (Nat.eq_dec d' d) as [-> | Hd].
  - destruct (Nat.eq_dec v' v) as [-> | Hv].
    + rewrite !upd2_same. simpl. lia.
    + rewrite !upd2_other_validator by exact Hv. exact Hcov.
  - rewrite !upd2_other_delegator by exact Hd. exact Hcov.
Qed.

Theorem complete_keeps_cover : forall s s' c d v,
  covers s -> complete s c d v = Some s' -> covers s'.
Proof.
  intros s s' c d v Hcov Hstep d' v'. pose proof (Hcov d v) as Hdv.
  specialize (Hcov d' v'). unfold complete in Hstep.
  destruct ((0 <? e_amt (pend s d v)) && (e_unlock (pend s d v) <=? blk s));
    [| discriminate].
  injection Hstep as <-. unfold queue_payment, committed in *. simpl.
  destruct (Nat.eq_dec d' d) as [-> | Hd].
  - destruct (Nat.eq_dec v' v) as [-> | Hv].
    + rewrite !upd2_same. simpl. lia.
    + rewrite !upd2_other_validator by exact Hv. exact Hcov.
  - rewrite !upd2_other_delegator by exact Hd. exact Hcov.
Qed.

Theorem pay_keeps_cover : forall s d v, covers s -> covers (pay s d v).
Proof.
  intros s d v Hcov d' v'. pose proof (Hcov d v) as Hdv.
  specialize (Hcov d' v'). unfold pay, committed in *. simpl.
  destruct (Nat.eq_dec d' d) as [-> | Hd].
  - destruct (Nat.eq_dec v' v) as [-> | Hv].
    + rewrite upd2_same. rewrite move_at_source by discriminate. simpl. lia.
    + rewrite upd2_other_validator by exact Hv.
      rewrite move_elsewhere by congruence. exact Hcov.
  - rewrite upd2_other_delegator by exact Hd.
    rewrite move_elsewhere by congruence. exact Hcov.
Qed.

Theorem sweep_keeps_cover : forall s d v, covers s -> covers (sweep s d v).
Proof.
  intros s d v Hcov d' v'. pose proof (Hcov d v) as Hdv.
  specialize (Hcov d' v'). unfold sweep, committed in *. simpl.
  destruct (account_eq_dec (Escrow d' v') (Escrow d v)) as [Heq | Hne].
  - apply escrow_injective in Heq as [-> ->]. rewrite move_at_source by discriminate. lia.
  - rewrite move_elsewhere by (try exact Hne; discriminate). exact Hcov.
Qed.

Theorem withdraw_keeps_cover : forall s v, covers s -> covers (withdraw s v).
Proof.
  intros s v Hcov d' v'. specialize (Hcov d' v').
  unfold withdraw, committed in *. simpl.
  destruct (Nat.eqb_spec v' v) as [-> | Hv]; [| exact Hcov].
  destruct (Nat.ltb_spec 0 (active s d' v)); simpl; lia.
Qed.

Theorem epoch_move_keeps_cover : forall s v, covers s -> covers (epoch_move s v).
Proof. intros s v Hcov d' v'. exact (Hcov d' v'). Qed.

Theorem release_validator_keeps_cover : forall s v,
  covers s -> covers (release_validator s v).
Proof.
  intros s v Hcov d' v'. specialize (Hcov d' v').
  unfold release_validator, committed in *. simpl.
  rewrite move_elsewhere by discriminate. exact Hcov.
Qed.

Theorem slash_keeps_cover : forall s v, covers s -> covers (slash s v).
Proof.
  intros s v Hcov d' v'. specialize (Hcov d' v').
  unfold slash, committed in *. simpl.
  destruct (Nat.eqb_spec v' v) as [-> | Hv]; simpl.
  - destruct (in_dec Nat.eq_dec d' delegators) as [Hin | Hout].
    + pose proof (move_escrows_at (fun d => active s d v + e_amt (pend s d v)) v
                    (move (bal s) (Bond v) Compute (self_bond s v + quarantine s v))
                    delegators d' delegators_nodup Hin) as Hat.
      rewrite move_elsewhere in Hat by discriminate. cbv beta in Hat.
      specialize (Hat ltac:(lia)). lia.
    + rewrite move_escrows_elsewhere.
      * rewrite move_elsewhere by discriminate. lia.
      * intros d Hd Heq. apply escrow_injective in Heq as [Hdd _]. subst. contradiction.
      * discriminate.
  - rewrite move_escrows_elsewhere.
    + rewrite move_elsewhere by discriminate. exact Hcov.
    + intros d _ Heq. apply escrow_injective in Heq as [_ Hvv]. contradiction.
    + discriminate.
Qed.

(** *** Payment *)

Theorem complete_waits_for_unlock : forall s s' c d v,
  complete s c d v = Some s' -> e_unlock (pend s d v) <= blk s.
Proof.
  intros s s' c d v Hstep. unfold complete in Hstep.
  destruct ((0 <? e_amt (pend s d v)) && (e_unlock (pend s d v) <=? blk s)) eqn:Hok;
    [| discriminate].
  apply andb_true_iff in Hok as [_ Hle]. apply Nat.leb_le. exact Hle.
Qed.

Theorem complete_pays_the_delegator : forall s s' c d v,
  complete s c d v = Some s' -> q_payee (queue s' d v) = d.
Proof.
  intros s s' c d v Hstep. unfold complete in Hstep.
  destruct ((0 <? e_amt (pend s d v)) && (e_unlock (pend s d v) <=? blk s));
    [| discriminate].
  injection Hstep as <-. unfold queue_payment. simpl.
  rewrite upd2_same. reflexivity.
Qed.

Theorem pay_raises_only_the_payee : forall s d v a,
  bal s a < bal (pay s d v) a -> a = Wallet (q_payee (queue s d v)).
Proof.
  intros s d v a Hraise. unfold pay in Hraise. simpl in Hraise.
  exact (move_raises_only_its_destination _ _ _ _ _ Hraise).
Qed.

Theorem pay_empties_the_queue : forall s d v,
  q_amt (queue (pay s d v) d v) = 0.
Proof. intros s d v. unfold pay. simpl. rewrite upd2_same. reflexivity. Qed.

Theorem pay_twice_moves_nothing_more : forall s d v a,
  bal (pay (pay s d v) d v) a = bal (pay s d v) a.
Proof.
  intros s d v a.
  change (bal (pay (pay s d v) d v) a) with
    (move (bal (pay s d v)) (Escrow d v)
          (Wallet (q_payee (queue (pay s d v) d v)))
          (q_amt (queue (pay s d v) d v)) a).
  rewrite pay_empties_the_queue. apply move_zero.
Qed.

Theorem sweep_leaves_the_committed_stake : forall s d v,
  covers s -> bal (sweep s d v) (Escrow d v) = committed s d v.
Proof.
  intros s d v Hcov. specialize (Hcov d v). unfold sweep. simpl.
  rewrite move_at_source by discriminate. unfold committed in *. lia.
Qed.

(** *** Slash *)

Theorem slash_clears_exposure : forall s v d,
  In d delegators -> bond_holds_stake s v ->
  active (slash s v) d v = 0 /\ e_amt (pend (slash s v) d v) = 0
  /\ bal (slash s v) (Bond v) = 0.
Proof.
  intros s v d _ Hstake. unfold bond_holds_stake in Hstake. unfold slash. simpl.
  rewrite Nat.eqb_refl. split; [reflexivity | split; [reflexivity |]].
  rewrite move_escrows_elsewhere.
  - rewrite move_at_source by discriminate. lia.
  - intros d' _. discriminate.
  - discriminate.
Qed.

Theorem slash_moves_exposure_to_compute : forall s v,
  covers s -> bond_holds_stake s v ->
  bal (slash s v) Compute
  = bal s Compute + self_bond s v + quarantine s v + delegated_exposure s v.
Proof.
  intros s v _ _. rewrite delegated_exposure_is_sum. unfold slash. simpl.
  rewrite move_escrows_compute. rewrite move_at_destination by discriminate.
  lia.
Qed.

Theorem slash_takes_only_exposure : forall s v d,
  covers s -> In d delegators ->
  bal (slash s v) (Escrow d v) + active s d v + e_amt (pend s d v)
  = bal s (Escrow d v).
Proof.
  intros s v d Hcov Hin. specialize (Hcov d v). unfold committed in Hcov.
  unfold slash. simpl.
  pose proof (move_escrows_at (fun d' => active s d' v + e_amt (pend s d' v)) v
                (move (bal s) (Bond v) Compute (self_bond s v + quarantine s v))
                delegators d delegators_nodup Hin) as Hat.
  rewrite move_elsewhere in Hat by discriminate. cbv beta in Hat.
  specialize (Hat ltac:(lia)). lia.
Qed.

Theorem slash_leaves_other_escrows : forall s v d v',
  v' <> v -> bal (slash s v) (Escrow d v') = bal s (Escrow d v').
Proof.
  intros s v d v' Hv. unfold slash. simpl.
  rewrite move_escrows_elsewhere.
  - apply move_elsewhere; discriminate.
  - intros d' _ Heq. apply escrow_injective in Heq as [_ Hvv]. contradiction.
  - discriminate.
Qed.

(** *** Bond *)

Theorem epoch_move_keeps_bond_stake : forall s v w,
  bond_holds_stake s w -> bond_holds_stake (epoch_move s v) w.
Proof.
  intros s v w Hstake. unfold bond_holds_stake in *. unfold epoch_move. simpl.
  destruct (Nat.eq_dec w v) as [-> | Hw].
  - rewrite !upd_same. lia.
  - rewrite !upd_other by exact Hw. exact Hstake.
Qed.

Theorem release_validator_keeps_bond_stake : forall s v w,
  bond_holds_stake s w -> bond_holds_stake (release_validator s v) w.
Proof.
  intros s v w Hstake. unfold bond_holds_stake in *. unfold release_validator.
  simpl. destruct (Nat.eq_dec w v) as [-> | Hw].
  - rewrite upd_same. rewrite move_at_source by discriminate. lia.
  - rewrite upd_other by exact Hw. rewrite move_elsewhere by congruence.
    exact Hstake.
Qed.

Theorem slash_keeps_bond_stake : forall s v w,
  bond_holds_stake s w -> bond_holds_stake (slash s v) w.
Proof.
  intros s v w Hstake. unfold bond_holds_stake in *. unfold slash. simpl.
  rewrite move_escrows_elsewhere; [| intros d _; discriminate | discriminate].
  destruct (Nat.eq_dec w v) as [-> | Hw].
  - rewrite !upd_same. rewrite move_at_source by discriminate. lia.
  - rewrite !upd_other by exact Hw. rewrite move_elsewhere by congruence.
    exact Hstake.
Qed.

Theorem deposit_keeps_bond_stake : forall s s' d v amt w,
  bond_holds_stake s w -> deposit s d v amt = Some s' -> bond_holds_stake s' w.
Proof.
  intros s s' d v amt w Hstake Hstep. unfold deposit in Hstep.
  destruct (amt <=? bal s (Wallet d)); [| discriminate].
  injection Hstep as <-. unfold bond_holds_stake in *. simpl.
  rewrite move_elsewhere by discriminate. exact Hstake.
Qed.

Theorem admit_keeps_bond_stake : forall s r d v amt w,
  bond_holds_stake s w -> bond_holds_stake (admit s r d v amt) w.
Proof.
  intros s r d v amt w Hstake. unfold admit;
  destruct (admissible s r d v amt); exact Hstake.
Qed.

Theorem undelegate_keeps_bond_stake : forall s s' d v amt w,
  bond_holds_stake s w -> undelegate s d v amt = Some s' -> bond_holds_stake s' w.
Proof.
  intros s s' d v amt w Hstake Hstep. unfold undelegate in Hstep.
  destruct ((amt <=? active s d v) && (e_amt (pend s d v) =? 0));
    [| discriminate].
  injection Hstep as <-. exact Hstake.
Qed.

Theorem complete_keeps_bond_stake : forall s s' c d v w,
  bond_holds_stake s w -> complete s c d v = Some s' -> bond_holds_stake s' w.
Proof.
  intros s s' c d v w Hstake Hstep. unfold complete in Hstep.
  destruct ((0 <? e_amt (pend s d v)) && (e_unlock (pend s d v) <=? blk s));
    [| discriminate].
  injection Hstep as <-. exact Hstake.
Qed.

Theorem pay_keeps_bond_stake : forall s d v w,
  bond_holds_stake s w -> bond_holds_stake (pay s d v) w.
Proof.
  intros s d v w Hstake. unfold bond_holds_stake in *. unfold pay. simpl.
  rewrite move_elsewhere by discriminate. exact Hstake.
Qed.

Theorem sweep_keeps_bond_stake : forall s d v w,
  bond_holds_stake s w -> bond_holds_stake (sweep s d v) w.
Proof.
  intros s d v w Hstake. unfold bond_holds_stake in *. unfold sweep. simpl.
  rewrite move_elsewhere by discriminate. exact Hstake.
Qed.

Theorem withdraw_keeps_bond_stake : forall s v w,
  bond_holds_stake s w -> bond_holds_stake (withdraw s v) w.
Proof. intros s v w Hstake. exact Hstake. Qed.

(** *** Receipts *)

Theorem admit_records_the_receipt : forall s r d v amt,
  In r (spent (admit s r d v amt)).
Proof.
  intros s r d v amt. unfold admit;
  destruct (admissible s r d v amt); simpl; left; reflexivity.
Qed.

Theorem a_spent_receipt_credits_nothing : forall s r d v amt,
  In r (spent s) -> credited (admit s r d v amt) r = credited s r.
Proof.
  intros s r d v amt Hspent. unfold admit;
  destruct (admissible s r d v amt) eqn:Hadm; [| reflexivity].
  exfalso. unfold admissible in Hadm.
  rewrite (existsb_eqb_in r (spent s) Hspent) in Hadm. simpl in Hadm.
  discriminate Hadm.
Qed.

Theorem receipt_credits_once : forall s r' d v amt,
  (forall r, 0 < credited s r -> In r (spent s)) ->
  (forall r, credited s r <= 1) ->
  forall r, credited (admit s r' d v amt) r <= 1.
Proof.
  intros s r' d v amt Hspent Hone r. unfold admit;
  destruct (admissible s r' d v amt) eqn:Hadm; [| apply Hone].
  unfold credit_registration. simpl.
  destruct (Nat.eq_dec r r') as [-> | Hne].
  - rewrite upd_same. unfold admissible in Hadm. rewrite !andb_true_iff in Hadm.
    destruct Hadm as [[[[[[Hfresh _] _] _] _] _] _].
    apply negb_true_iff in Hfresh. apply existsb_eqb_false in Hfresh.
    destruct (Nat.eq_dec (credited s r') 0) as [Hzero | Hpos]; [lia |].
    exfalso. apply Hfresh. apply Hspent. lia.
  - rewrite upd_other by exact Hne. apply Hone.
Qed.

Theorem admit_skips_a_withdrawing_validator : forall s r d v amt,
  In v (withdrawing s) -> active (admit s r d v amt) d v = active s d v.
Proof.
  intros s r d v amt Hwd. unfold admit;
  destruct (admissible s r d v amt) eqn:Hadm; [| reflexivity].
  exfalso. unfold admissible in Hadm.
  rewrite (existsb_eqb_in v (withdrawing s) Hwd) in Hadm.
  rewrite !andb_true_iff in Hadm.
  destruct Hadm as [[[[[[_ _] _] Hfree] _] _] _]. simpl in Hfree.
  discriminate Hfree.
Qed.

(** *** Weight *)

Theorem admit_keeps_totals : forall s r d v amt w,
  In d delegators -> totals s w = delegated s w ->
  totals (admit s r d v amt) w = delegated (admit s r d v amt) w.
Proof.
  intros s r d v amt w Hin Htot. unfold admit;
  destruct (admissible s r d v amt); [| exact Htot].
  rewrite delegated_is_sum in *. unfold credit_registration. simpl.
  destruct (Nat.eq_dec w v) as [-> | Hw].
  - rewrite upd_same.
    pose proof (sum_upd2_column (active s) delegators d v (active s d v + amt)
                  delegators_nodup Hin) as Hsum.
    lia.
  - rewrite upd_other by exact Hw. rewrite Htot. apply sum_over_ext.
    intros d' _. cbv beta. symmetry. apply upd2_other_validator. exact Hw.
Qed.

Theorem undelegate_keeps_totals : forall s s' d v amt w,
  In d delegators -> totals s w = delegated s w ->
  undelegate s d v amt = Some s' -> totals s' w = delegated s' w.
Proof.
  intros s s' d v amt w Hin Htot Hstep. unfold undelegate in Hstep.
  destruct ((amt <=? active s d v) && (e_amt (pend s d v) =? 0)) eqn:Hok;
    [| discriminate].
  apply andb_true_iff in Hok as [Hle _]. apply Nat.leb_le in Hle.
  injection Hstep as <-. rewrite delegated_is_sum in *. simpl.
  destruct (Nat.eq_dec w v) as [-> | Hw].
  - rewrite upd_same.
    pose proof (sum_upd2_column (active s) delegators d v (active s d v - amt)
                  delegators_nodup Hin) as Hsum.
    lia.
  - rewrite upd_other by exact Hw. rewrite Htot. apply sum_over_ext.
    intros d' _. cbv beta. symmetry. apply upd2_other_validator. exact Hw.
Qed.

Theorem withdraw_keeps_totals : forall s v w,
  totals s w = delegated s w ->
  totals (withdraw s v) w = delegated (withdraw s v) w.
Proof.
  intros s v w Htot. rewrite delegated_is_sum in *. unfold withdraw. simpl.
  destruct (Nat.eq_dec w v) as [-> | Hw].
  - rewrite upd_same. symmetry. apply sum_over_zero. intros d _. cbv beta.
    rewrite Nat.eqb_refl. reflexivity.
  - rewrite upd_other by exact Hw. rewrite Htot. apply sum_over_ext.
    intros d _. cbv beta.
    destruct (Nat.eqb_spec w v); [contradiction | reflexivity].
Qed.

Theorem slash_keeps_totals : forall s v w,
  totals s w = delegated s w ->
  totals (slash s v) w = delegated (slash s v) w.
Proof.
  intros s v w Htot. rewrite delegated_is_sum in *. unfold slash. simpl.
  destruct (Nat.eq_dec w v) as [-> | Hw].
  - rewrite upd_same. symmetry. apply sum_over_zero. intros d _. cbv beta.
    rewrite Nat.eqb_refl. reflexivity.
  - rewrite upd_other by exact Hw. rewrite Htot. apply sum_over_ext.
    intros d _. cbv beta.
    destruct (Nat.eqb_spec w v); [contradiction | reflexivity].
Qed.

Theorem deposit_keeps_totals : forall s s' d v amt w,
  totals s w = delegated s w -> deposit s d v amt = Some s' ->
  totals s' w = delegated s' w.
Proof.
  intros s s' d v amt w Htot Hstep. unfold deposit in Hstep.
  destruct (amt <=? bal s (Wallet d)); [| discriminate].
  injection Hstep as <-. exact Htot.
Qed.

Theorem complete_keeps_totals : forall s s' c d v w,
  totals s w = delegated s w -> complete s c d v = Some s' ->
  totals s' w = delegated s' w.
Proof.
  intros s s' c d v w Htot Hstep. unfold complete in Hstep.
  destruct ((0 <? e_amt (pend s d v)) && (e_unlock (pend s d v) <=? blk s));
    [| discriminate].
  injection Hstep as <-. exact Htot.
Qed.

Theorem pay_keeps_totals : forall s d v w,
  totals s w = delegated s w -> totals (pay s d v) w = delegated (pay s d v) w.
Proof. intros s d v w Htot. exact Htot. Qed.

Theorem sweep_keeps_totals : forall s d v w,
  totals s w = delegated s w -> totals (sweep s d v) w = delegated (sweep s d v) w.
Proof. intros s d v w Htot. exact Htot. Qed.

Theorem epoch_move_keeps_totals : forall s v w,
  totals s w = delegated s w ->
  totals (epoch_move s v) w = delegated (epoch_move s v) w.
Proof. intros s v w Htot. exact Htot. Qed.

Theorem release_validator_keeps_totals : forall s v w,
  totals s w = delegated s w ->
  totals (release_validator s v) w = delegated (release_validator s v) w.
Proof. intros s v w Htot. exact Htot. Qed.

Theorem weight_is_bond_plus_delegated : forall s v,
  totals s v = delegated s v ->
  weight s v = if 0 <? self_bond s v then self_bond s v + delegated s v else 0.
Proof. intros s v Htot. unfold weight. rewrite Htot. reflexivity. Qed.

Theorem cap_kept : forall s r d v' amt v,
  length (members s v) <= cap -> length (members (admit s r d v' amt) v) <= cap.
Proof.
  intros s r d v' amt v Hcap. unfold admit;
  destruct (admissible s r d v' amt) eqn:Hadm; [| exact Hcap].
  unfold admissible in Hadm. rewrite !andb_true_iff in Hadm.
  destruct Hadm as [[_ Hroom] _].
  unfold members in *. unfold credit_registration. simpl.
  destruct (Nat.eq_dec v v') as [<- | Hv].
  - apply orb_true_iff in Hroom as [Hpos | Hfree].
    + rewrite (filter_ext_in _ (fun d0 => 0 <? active s d0 v) delegators);
        [exact Hcap |].
      intros d0 _. cbv beta. destruct (Nat.eq_dec d0 d) as [-> | Hd].
      * rewrite upd2_same, Hpos. apply Nat.ltb_lt.
        apply Nat.ltb_lt in Hpos. lia.
      * rewrite upd2_other_delegator by exact Hd. reflexivity.
    + apply Nat.ltb_lt in Hfree.
      pose proof (filter_point_length
                    (fun d0 => 0 <? upd2 (active s) d v (active s d v + amt) d0 v)
                    (fun d0 => 0 <? active s d0 v) delegators d delegators_nodup)
        as Hlen.
      assert (length (filter (fun d0 => 0 <? upd2 (active s) d v (active s d v + amt) d0 v)
                        delegators)
              <= length (filter (fun d0 => 0 <? active s d0 v) delegators) + 1)
        as Hle.
      { apply Hlen. intros x Hx. cbv beta.
        rewrite upd2_other_delegator by exact Hx. reflexivity. }
      lia.
  - rewrite (filter_ext_in _ (fun d0 => 0 <? active s d0 v) delegators);
      [exact Hcap |].
    intros d0 _. cbv beta. rewrite upd2_other_validator by exact Hv.
    reflexivity.
Qed.

End Delegation.

(** ** Part C: negative controls

    The concrete states use delegators [0; 1] with 2 REV each, validator 0
    with a self bond of 1, a delegator cap of 1, a maximum effective bond
    of 3, a minimum delegation of 2 and a cooldown of 1 block, as the TLA+
    failing configurations do. [ce_no_spent_set_credits_twice] and
    [ce_no_cap_exceeds_cap] use a minimum delegation of 1, as the TLA+
    NoSpentSet and NoCap configurations do. Part B has no close step, so
    [at_block] sets the block that a close would reach. *)

Definition two_delegators : list nat := [0; 1].

Definition genesis : state :=
  {| bal := fun a => match a with
                     | Wallet d => if d <? 2 then 2 else 0
                     | Bond v => if Nat.eqb v 0 then 1 else 0
                     | _ => 0
                     end;
     self_bond := fun v => if Nat.eqb v 0 then 1 else 0;
     quarantine := fun _ => 0; withdrawing := [];
     active := fun _ _ => 0; totals := fun _ => 0;
     pend := fun _ _ => mkEntry 0 0; queue := fun _ _ => mkQueued 0 0 0;
     spent := []; credited := fun _ => 0; blk := 0 |}.

Definition step_or (o : option state) (s : state) : state :=
  match o with Some s' => s' | None => s end.

Definition succeeds (o : option state) : bool :=
  match o with Some _ => true | None => false end.

Definition at_block (s : state) (n : nat) : state :=
  {| bal := bal s; self_bond := self_bond s; quarantine := quarantine s;
     withdrawing := withdrawing s; active := active s; totals := totals s;
     pend := pend s; queue := queue s; spent := spent s;
     credited := credited s; blk := n |}.

Definition set_bal (s : state) (b : balances) : state :=
  {| bal := b; self_bond := self_bond s; quarantine := quarantine s;
     withdrawing := withdrawing s; active := active s; totals := totals s;
     pend := pend s; queue := queue s; spent := spent s;
     credited := credited s; blk := blk s |}.

(** Delegator 0 deposits [amt] into the escrow of (0, 0). *)
Definition deposited (amt : nat) : state :=
  step_or (deposit genesis 0 0 amt) genesis.

(** Receipt 1 registers 2 for (0, 0), and the close of block 0 admits it. *)
Definition admitted_two : state :=
  at_block (admit two_delegators 1 3 2 (deposited 2) 1 0 0 2) 1.

(** In block 1, delegator 0 undelegates 1; the entry unlocks at block 2. *)
Definition undelegated_one : state :=
  step_or (undelegate 1 admitted_two 0 0 1) admitted_two.

(** The close of block 1 reaches block 2, where the entry is unlocked. *)
Definition unlocked : state := at_block undelegated_one 2.

(** SlashToNowhere: the slash debits the bond and the escrows and credits
    nothing. *)
Definition slash_to_nowhere (ds : list nat) (s : state) (v : nat) : state :=
  set_bal (slash ds s v)
    (fun a => if account_eq_dec a Compute then bal s Compute
              else bal (slash ds s v) a).

Theorem ce_slash_to_nowhere_breaks_conservation :
  total (bal genesis) (all_accounts two_delegators [0]) = 5 /\
  total (bal (slash two_delegators genesis 0)) (all_accounts two_delegators [0]) = 5 /\
  total (bal (slash_to_nowhere two_delegators genesis 0))
        (all_accounts two_delegators [0]) = 4.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** SkipCover: the close admits a registration that the escrow does not
    cover. *)
Definition admissible_skipping_cover (ds : list nat)
    (cap max_effective min_delegation : nat) (s : state) (r d v amt : nat) : bool :=
  negb (existsb (Nat.eqb r) (spent s)) && (min_delegation <=? amt)
  && (0 <? self_bond s v) && negb (existsb (Nat.eqb v) (withdrawing s))
  && (self_bond s v + totals s v + amt <=? max_effective)
  && ((0 <? active s d v) || (length (members ds s v) <? cap)).

Definition admit_skipping_cover (ds : list nat)
    (cap max_effective min_delegation : nat) (s : state) (r d v amt : nat) : state :=
  if admissible_skipping_cover ds cap max_effective min_delegation s r d v amt
  then credit_registration s r d v amt else refuse_registration s r.

Theorem ce_skip_cover_overcommits :
  bal (deposited 1) (Escrow 0 0) = 1 /\
  committed (admit_skipping_cover two_delegators 1 3 2 (deposited 1) 1 0 0 2) 0 0 = 2 /\
  ~ covers (admit_skipping_cover two_delegators 1 3 2 (deposited 1) 1 0 0 2) /\
  committed (admit two_delegators 1 3 2 (deposited 1) 1 0 0 2) 0 0 = 0.
Proof.
  split; [vm_compute; reflexivity |].
  split; [vm_compute; reflexivity |].
  split; [| vm_compute; reflexivity].
  intro Hcov. specialize (Hcov 0 0). vm_compute in Hcov. lia.
Qed.

(** ReleaseToCaller: the completion records the caller as the payee, so a
    caller that holds the delegator's handle receives the payment. *)
Definition complete_to_caller (s : state) (c d v : nat) : option state :=
  if (0 <? e_amt (pend s d v)) && (e_unlock (pend s d v) <=? blk s)
  then Some (queue_payment s d v c) else None.

Theorem ce_release_to_caller_pays_another :
  succeeds (complete_to_caller unlocked 1 0 0) = true /\
  q_payee (queue (step_or (complete_to_caller unlocked 1 0 0) unlocked) 0 0) = 1 /\
  bal (pay (step_or (complete_to_caller unlocked 1 0 0) unlocked) 0 0) (Wallet 1)
    = bal unlocked (Wallet 1) + 1 /\
  bal (pay (step_or (complete_to_caller unlocked 1 0 0) unlocked) 0 0) (Wallet 0)
    = bal unlocked (Wallet 0) /\
  bal (pay (step_or (complete unlocked 1 0 0) unlocked) 0 0) (Wallet 0)
    = bal unlocked (Wallet 0) + 1.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** EarlyRelease: the completion skips the unlock check, and the close of
    the same block pays the entry before it unlocks. *)
Definition complete_early (s : state) (c d v : nat) : option state :=
  if 0 <? e_amt (pend s d v) then Some (queue_payment s d v d) else None.

Theorem ce_early_release_before_unlock :
  blk undelegated_one = 1 /\ e_unlock (pend undelegated_one 0 0) = 2 /\
  succeeds (complete_early undelegated_one 0 0 0) = true /\
  succeeds (complete undelegated_one 0 0 0) = false /\
  blk (step_or (complete_early undelegated_one 0 0 0) undelegated_one)
  < q_unlock (queue (step_or (complete_early undelegated_one 0 0 0)
                       undelegated_one) 0 0).
Proof. vm_compute. repeat split; (reflexivity || lia). Qed.

(** SlashMissesPending: the slash takes only the active stake and keeps
    the pending entries. *)
Definition slash_missing_pending (ds : list nat) (s : state) (v : nat) : state :=
  {| bal := move_escrows (fun d => active s d v) v
              (move (bal s) (Bond v) Compute (self_bond s v + quarantine s v)) ds;
     self_bond := upd (self_bond s) v 0; quarantine := upd (quarantine s) v 0;
     withdrawing := withdrawing s;
     active := fun d' v' => if Nat.eqb v' v then 0 else active s d' v';
     totals := upd (totals s) v 0; pend := pend s;
     queue := queue s; spent := spent s; credited := credited s;
     blk := blk s |}.

Theorem ce_slash_misses_pending_leaves_stake :
  e_amt (pend undelegated_one 0 0) = 1 /\
  e_amt (pend (slash_missing_pending two_delegators undelegated_one 0) 0 0) = 1 /\
  e_amt (pend (slash two_delegators undelegated_one 0) 0 0) = 0.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** SkipWithdrawn: the slash does nothing when the self bond is 0, as the
    PoSV6 guard of finding C6 does, and the stake in quarantine stays in
    the bond channel. *)
Definition slash_skipping_withdrawn (ds : list nat) (s : state) (v : nat) : state :=
  if Nat.eqb (self_bond s v) 0 then s else slash ds s v.

(** Validator 0 withdraws, and the epoch moves its self bond to
    quarantine. *)
Definition withdrawn : state := epoch_move (withdraw 1 genesis 0) 0.

Theorem ce_skip_withdrawn_leaves_quarantine :
  self_bond withdrawn 0 = 0 /\ quarantine withdrawn 0 = 1 /\
  bal (slash_skipping_withdrawn two_delegators withdrawn 0) (Bond 0) = 1 /\
  bal (slash two_delegators withdrawn 0) (Bond 0) = 0.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** SlashWholeEscrow: the slash takes the whole escrow of each pair, with
    its unbacked REV and its queued payments. *)
Definition slash_whole_escrow (ds : list nat) (s : state) (v : nat) : state :=
  set_bal (slash ds s v)
    (move_escrows (fun d => bal s (Escrow d v)) v
       (move (bal s) (Bond v) Compute (self_bond s v + quarantine s v)) ds).

Theorem ce_slash_whole_escrow_takes_unbacked_rev :
  bal (deposited 1) (Escrow 0 0) = 1 /\
  active (deposited 1) 0 0 + e_amt (pend (deposited 1) 0 0) = 0 /\
  bal (slash_whole_escrow two_delegators (deposited 1) 0) (Escrow 0 0) = 0 /\
  bal (slash two_delegators (deposited 1) 0) (Escrow 0 0) = 1.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** OpenAdmin: a user run reaches the admin release and moves REV out of
    an escrow. *)
Definition user_release (s : state) (c d v x : nat) : state :=
  set_bal s (move (bal s) (Escrow d v) (Wallet c) x).

Theorem ce_open_admin_drains_escrow :
  bal (deposited 1) (Escrow 0 0) = 1 /\
  bal (user_release (deposited 1) 0 0 0 1) (Escrow 0 0) = 0 /\
  bal (user_release (deposited 1) 0 0 0 1) (Escrow 0 0)
  < bal (deposited 1) (Escrow 0 0).
Proof. vm_compute. repeat split; (reflexivity || lia). Qed.

(** NoSpentSet: the close skips the spent check, so two registrations of
    one receipt are both credited. *)
Definition admissible_skipping_spent (ds : list nat)
    (cap max_effective min_delegation : nat) (s : state) (r d v amt : nat) : bool :=
  (min_delegation <=? amt)
  && (0 <? self_bond s v) && negb (existsb (Nat.eqb v) (withdrawing s))
  && (self_bond s v + totals s v + amt <=? max_effective)
  && ((0 <? active s d v) || (length (members ds s v) <? cap))
  && (committed s d v + amt <=? bal s (Escrow d v)).

Definition admit_skipping_spent (ds : list nat)
    (cap max_effective min_delegation : nat) (s : state) (r d v amt : nat) : state :=
  if admissible_skipping_spent ds cap max_effective min_delegation s r d v amt
  then credit_registration s r d v amt else refuse_registration s r.

Theorem ce_no_spent_set_credits_twice :
  credited (admit_skipping_spent two_delegators 1 3 1
              (admit_skipping_spent two_delegators 1 3 1 (deposited 2) 1 0 0 1)
              1 0 0 1) 1 = 2 /\
  credited (admit two_delegators 1 3 1
              (admit two_delegators 1 3 1 (deposited 2) 1 0 0 1)
              1 0 0 1) 1 = 1.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** PayTwice: the payment keeps the queue entry, as if a success were read
    as a failure, so the next payment pays it again. *)
Definition pay_keeping_queue (s : state) (d v : nat) : state :=
  set_bal s (move (bal s) (Escrow d v) (Wallet (q_payee (queue s d v)))
                  (q_amt (queue s d v))).

(** Delegator 0 completes its unlocked entry of 1 in block 2. *)
Definition queued_one : state := step_or (complete unlocked 0 0 0) unlocked.

Theorem ce_pay_twice_pays_more_than_completed :
  q_amt (queue queued_one 0 0) = 1 /\
  bal (pay_keeping_queue (pay_keeping_queue queued_one 0 0) 0 0) (Wallet 0)
    = bal queued_one (Wallet 0) + 2 /\
  bal (pay (pay queued_one 0 0) 0 0) (Wallet 0) = bal queued_one (Wallet 0) + 1.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** PendingCounts: the undelegation keeps the delegated totals, so the
    weight counts the pending stake. *)
Definition undelegate_keeping_totals (epoch : nat) (s : state) (d v amt : nat)
    : option state :=
  if (amt <=? active s d v) && (e_amt (pend s d v) =? 0) then
    Some {| bal := bal s; self_bond := self_bond s; quarantine := quarantine s;
            withdrawing := withdrawing s;
            active := upd2 (active s) d v (active s d v - amt);
            totals := totals s;
            pend := upd2 (pend s) d v (mkEntry amt (blk s + epoch));
            queue := queue s; spent := spent s; credited := credited s;
            blk := blk s |}
  else None.

Definition undelegated_keeping_totals : state :=
  step_or (undelegate_keeping_totals 1 admitted_two 0 0 1) admitted_two.

Theorem ce_pending_counts_overweights :
  weight undelegated_keeping_totals 0 = 3 /\
  self_bond undelegated_keeping_totals 0
  + delegated two_delegators undelegated_keeping_totals 0 = 2 /\
  weight undelegated_one 0 = 2 /\
  self_bond undelegated_one 0 + delegated two_delegators undelegated_one 0 = 2.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** NoCap: the close skips the delegator cap. *)
Definition admissible_skipping_cap (ds : list nat)
    (cap max_effective min_delegation : nat) (s : state) (r d v amt : nat) : bool :=
  negb (existsb (Nat.eqb r) (spent s)) && (min_delegation <=? amt)
  && (0 <? self_bond s v) && negb (existsb (Nat.eqb v) (withdrawing s))
  && (self_bond s v + totals s v + amt <=? max_effective)
  && (committed s d v + amt <=? bal s (Escrow d v)).

Definition admit_skipping_cap (ds : list nat)
    (cap max_effective min_delegation : nat) (s : state) (r d v amt : nat) : state :=
  if admissible_skipping_cap ds cap max_effective min_delegation s r d v amt
  then credit_registration s r d v amt else refuse_registration s r.

(** Delegators 0 and 1 each deposit 1 into their escrow with validator 0. *)
Definition both_deposited : state := step_or (deposit (deposited 1) 1 0 1) (deposited 1).

Theorem ce_no_cap_exceeds_cap :
  length (members two_delegators
            (admit_skipping_cap two_delegators 1 3 1
               (admit_skipping_cap two_delegators 1 3 1 both_deposited 1 0 0 1)
               2 1 0 1) 0) = 2 /\
  length (members two_delegators
            (admit two_delegators 1 3 1
               (admit two_delegators 1 3 1 both_deposited 1 0 0 1)
               2 1 0 1) 0) = 1.
Proof. vm_compute. repeat split; reflexivity. Qed.
