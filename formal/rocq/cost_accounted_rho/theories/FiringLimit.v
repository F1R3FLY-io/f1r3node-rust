(** * FiringLimit: the declared limit of a firing of stored code

    Model M7 of the ca-canary merge of 2026-11-25 (DR-139). It is the Rocq
    version of formal/tlaplus/cost_accounted_rho/FiringLimit.tla.

    A seal {P}[s ; n] bounds each firing of P by n phlo. A seal without a
    declared limit takes the signed phloLimit of the deployment that wrote
    it, never the limit of a seal around it (f1r3lang-cost-accounting.tex,
    F:365). The innermost seal bounds a firing (F:366). A stored receive
    fires only if the share of its owner's wallet covers its bound, and the
    bound is held against that wallet until the run ends (F:367-368). The
    owner pays what the firing used (F:369). A firing that exhausts its
    bound keeps the bound as its charge, and the whole run fails (F:383).

    One run fires its stored continuations in order. The ledger of the run
    holds, for each wallet, the bounds that the run holds on it and the
    phlo that the run charged to it.

    Part A proves:
    - the bound of a firing is the limit of its innermost seal; it does not
      depend on the outer seal, or on the signed limit of any deployment
      other than the writer of the innermost seal;
    - the bounds held on each wallet never exceed the run's share of it,
      and the charges on each wallet never exceed the bounds held on it;
    - each charge of a firing that completes is at most its bound;
    - a firing that exhausts its bound pays its bound, and no later
      continuation fires.

    Part B states four negative controls, one for each failing
    configuration of the TLA+ model: OuterLimit, ReceivedTermChangesBound,
    NoHold and RefundOnExhaustion.

    Part C extends the model for step 6 (risk K9 of the step-5 design;
    Decisions 126, 129 and 132; r28:573; FX-19 sections 000 and 2). It adds
    no rule. Each firing names the wallets that hold its bound (its
    holders: the continuation's owner, the payer, and the owners that the
    body names), the owner of its own seal, the wallet that its work
    charges, and the price that this wallet's region records. A firing is
    funded when every holder covers the bound, and it holds the bound on
    every holder. A firing exhausts its bound when its work passes the
    bound, when it charges a wallet that does not hold the bound, or when
    the REV that it charges passes the hold, which is the bound at the
    plan's price. An exhausted bound is charged to the payer: the owner of
    the own seal, else the continuation's owner. The results need only
    that the payer is a holder. Part C proves:
    - the held bounds on each wallet stay within the run's share, and the
      charges on each wallet stay within the held bounds;
    - a wallet that holds no bound of the run pays nothing;
    - a firing charges each wallet at most its hold, at every price;
    - an exhausted firing charges its bound to its payer and to no other
      wallet, and no later continuation fires;
    - a firing whose only holder is its owner, and which charges its
      owner at the plan's price, runs as in Part A.
    Part C also states three negative controls, one for each new failing
    configuration of the TLA+ model: ChargeUnheldWallet,
    OuterOwnerPaysBound and NoRevCheck.

    Part D extends the model for a seal over several regions (rule B1 of
    lane S6 of this merge; rholang accounting/firing.rs,
    seal_firing_limit). A region of a seal has an owner, or none for a Unit
    region, and, as a seal of Part A, its declared limit or none and its
    writer. The limit of a seal is the lowest limit of its owner regions,
    and a Unit region does not count. FX-21 decision 2
    (docs/rev-stacks/decisions/FX-21.md:21 at MERGE_HEAD) reads: "A
    compound made from a nested region carries the smaller of the two
    limits." B1 changes only the bound: a firing under a seal of several
    regions runs as the firing of Part C under one seal that declares the
    limit of the regions. The own seal of a continuation is one signed
    term with one limit (firing.rs own_seal), as in Part A. Part D proves:
    - the limit of a seal is the left fold of firing.rs over the limits of
      its owner regions; it is the lowest of these limits; a seal without
      an owner region has no limit; a seal of one region has the limit of
      that region;
    - the bound of a firing is the lowest limit of the owner regions of
      its innermost seal, and an own seal bounds a firing whatever the
      regions around it;
    - the phlo that each firing of a run is charged is at most the limit
      of every owner region of its innermost seal;
    - the bound reads only the signed limits of the writers of those
      regions;
    - the run invariants of Part C hold for firings under several regions;
    - a run of firings, each under one owner region, gives the ledger and
      the outcomes of Part C.
    Part D also states three negative controls, one for each new failing
    configuration of the TLA+ model: HighestRegionLimit, FirstRegionLimit
    and UnitRegionCounts.

    Part E is added by the ca-canary merge of 2026-11-30 (R-17, arbitration
    verdict B'', change 3). Parts A to D model a holder as one wallet.
    Part E models the atoms of a holder whose seal is a compound of several
    leaves. A compound seal does not split the charge: under
    {P}[s1 (x) s2] the wallets at s1 and at s2 each pay the full charge for
    the work of P (F:296). The seal bounds the work of each firing (F:365),
    and the bound is held against the wallet of its owner (F:368). So each
    atom holds the whole bound at the hold price (DR-140 item 7), the
    firing counts its work once against its bound, and each atom pays the
    full charge. Part E proves:
    - each atom takes the full charge of each unit of work from the share
      of a compound region, whatever the number of leaves;
    - a firing whose work, counted once, is within its bound completes, and
      each atom then pays at most its hold, when the charge price is at
      most the hold price;
    - with one leaf, the count once and the whole hold are the count and
      the hold of Part C.
    Part E also states three negative controls, the defects of the node
    before the change (rholang accounting/native_runtime/recording.rs gave
    firing_step the usage of each leaf; owner_funding.rs hold_shares split
    the hold over the atoms): the count of each leaf exhausts a firing that
    the hold of each atom covers; the split hold refuses an odd bound that
    each atom covers; and the count once with the split hold lets an atom
    pay more than the split hold, so the two changes go together. *)

From Stdlib Require Import Arith Lia Lists.List.
Import ListNotations.

(** ** Part A: the declared limit of a firing *)

Definition deployment := nat.
Definition wallet := nat.

(** A seal names the deployment that wrote it and, optionally, a declared
    limit. *)
Record seal := {
  declared : option nat;
  writer : deployment
}.

(** A stored continuation: the wallet of its owner, the seal around it, its
    own seal if it has one, and the phlo that its firing uses. *)
Record continuation := {
  owner : wallet;
  outer : seal;
  inner : option seal;
  phlo_used : nat
}.

(** The limit of a seal: its declared limit, or else the signed phloLimit of
    its writer (F:365). *)
Definition writer_limit (signed : deployment -> nat) (s : seal) : nat :=
  match declared s with
  | Some limit => limit
  | None => signed (writer s)
  end.

(** The innermost seal of a continuation (F:366). *)
Definition innermost (c : continuation) : seal :=
  match inner c with
  | Some own => own
  | None => outer c
  end.

Definition bound (signed : deployment -> nat) (c : continuation) : nat :=
  writer_limit signed (innermost c).

Theorem a_declared_limit_is_the_bound : forall signed c limit,
  declared (innermost c) = Some limit -> bound signed c = limit.
Proof.
  intros signed c limit declared_limit. unfold bound, writer_limit.
  rewrite declared_limit. reflexivity.
Qed.

Theorem the_inner_seal_bounds_the_firing : forall signed c own,
  inner c = Some own -> bound signed c = writer_limit signed own.
Proof.
  intros signed c own has_own. unfold bound, innermost.
  rewrite has_own. reflexivity.
Qed.

Theorem the_bound_ignores_the_outer_seal : forall signed c own around,
  inner c = Some own ->
  bound signed {| owner := owner c; outer := around; inner := inner c;
                  phlo_used := phlo_used c |} = bound signed c.
Proof.
  intros signed c own around has_own. unfold bound, innermost. simpl.
  rewrite has_own. reflexivity.
Qed.

Theorem the_bound_reads_only_the_writer : forall signed other c,
  signed (writer (innermost c)) = other (writer (innermost c)) ->
  bound signed c = bound other c.
Proof.
  intros signed other c same_writer_limit. unfold bound, writer_limit.
  destruct (declared (innermost c)); [reflexivity | exact same_writer_limit].
Qed.

(** The ledger of a run, and the update of one wallet. *)
Record ledger := {
  held : wallet -> nat;
  paid : wallet -> nat
}.

Definition update (f : wallet -> nat) (w : wallet) (v : nat) : wallet -> nat :=
  fun x => if Nat.eqb x w then v else f x.

Definition empty_ledger : ledger := {| held := fun _ => 0; paid := fun _ => 0 |}.

(** Funding a firing holds its bound on the owner's wallet and charges the
    owner what the firing used, up to the bound. *)
Definition fund (l : ledger) (w : wallet) (b used : nat) : ledger :=
  {| held := update (held l) w (held l w + b);
     paid := update (paid l) w (paid l w + Nat.min used b) |}.

(** The outcome of each continuation of a run. *)
Inductive outcome :=
| Skipped
| Fired (b charge : nat)
| Exhausted (b : nat)
| NotReached.

(** A run fires its continuations in order. A continuation whose bound the
    share of its owner's wallet does not cover is skipped. A firing that
    exhausts its bound ends the run. *)
Fixpoint run (signed : deployment -> nat) (share : wallet -> nat)
    (l : ledger) (cs : list continuation) : ledger * list outcome :=
  match cs with
  | [] => (l, [])
  | c :: rest =>
      if held l (owner c) + bound signed c <=? share (owner c) then
        if bound signed c <? phlo_used c then
          (fund l (owner c) (bound signed c) (phlo_used c),
           Exhausted (bound signed c) :: map (fun _ => NotReached) rest)
        else
          let (final, outcomes) :=
            run signed share (fund l (owner c) (bound signed c) (phlo_used c)) rest in
          (final, Fired (bound signed c) (phlo_used c) :: outcomes)
      else
        let (final, outcomes) := run signed share l rest in
        (final, Skipped :: outcomes)
  end.

Lemma run_cons : forall signed share l c rest,
  run signed share l (c :: rest) =
    if held l (owner c) + bound signed c <=? share (owner c) then
      if bound signed c <? phlo_used c then
        (fund l (owner c) (bound signed c) (phlo_used c),
         Exhausted (bound signed c) :: map (fun _ => NotReached) rest)
      else
        let (final, outcomes) :=
          run signed share (fund l (owner c) (bound signed c) (phlo_used c)) rest in
        (final, Fired (bound signed c) (phlo_used c) :: outcomes)
    else
      let (final, outcomes) := run signed share l rest in
      (final, Skipped :: outcomes).
Proof. reflexivity. Qed.

(** The ledger is within the share when, on every wallet, the charges are at
    most the held bounds and the held bounds are at most the share. *)
Definition ledger_within (share : wallet -> nat) (l : ledger) : Prop :=
  forall w, paid l w <= held l w /\ held l w <= share w.

Lemma empty_ledger_within : forall share, ledger_within share empty_ledger.
Proof. intros share w. simpl. lia. Qed.

Lemma fund_stays_within : forall share l w b used,
  ledger_within share l -> held l w + b <= share w ->
  ledger_within share (fund l w b used).
Proof.
  intros share l w b used within covered x. unfold fund, update. simpl.
  destruct (Nat.eqb x w) eqn:same.
  - apply Nat.eqb_eq in same. subst x.
    destruct (within w) as [paid_within held_within].
    pose proof (Nat.le_min_r used b). split; lia.
  - exact (within x).
Qed.

Theorem the_run_stays_within_the_share : forall signed share cs l,
  ledger_within share l -> ledger_within share (fst (run signed share l cs)).
Proof.
  intros signed share cs. induction cs as [|c rest IH]; intros l within.
  - exact within.
  - rewrite run_cons.
    destruct (held l (owner c) + bound signed c <=? share (owner c)) eqn:covered.
    + apply Nat.leb_le in covered.
      pose proof (fund_stays_within share l (owner c) (bound signed c) (phlo_used c)
                    within covered) as funded.
      destruct (bound signed c <? phlo_used c).
      * exact funded.
      * specialize (IH _ funded).
        destruct (run signed share (fund l (owner c) (bound signed c) (phlo_used c)) rest)
          as [final outcomes].
        exact IH.
    + specialize (IH l within).
      destruct (run signed share l rest) as [final outcomes].
      exact IH.
Qed.

Corollary the_owner_pays_at_most_its_share : forall signed share cs w,
  paid (fst (run signed share empty_ledger cs)) w <= share w.
Proof.
  intros signed share cs w.
  destruct (the_run_stays_within_the_share signed share cs empty_ledger
              (empty_ledger_within share) w).
  lia.
Qed.

Definition charge_within_bound (o : outcome) : Prop :=
  match o with
  | Fired b charge => charge <= b
  | _ => True
  end.

Theorem every_charge_is_within_its_bound : forall signed share cs l,
  Forall charge_within_bound (snd (run signed share l cs)).
Proof.
  intros signed share cs. induction cs as [|c rest IH]; intros l.
  - constructor.
  - rewrite run_cons.
    destruct (held l (owner c) + bound signed c <=? share (owner c)).
    + destruct (bound signed c <? phlo_used c) eqn:exhausted.
      * simpl. constructor; [exact I |].
        apply Forall_forall. intros o inside.
        apply in_map_iff in inside. destruct inside as [x [same _]].
        subst o. exact I.
      * apply Nat.ltb_ge in exhausted.
        specialize (IH (fund l (owner c) (bound signed c) (phlo_used c))).
        destruct (run signed share (fund l (owner c) (bound signed c) (phlo_used c)) rest)
          as [final outcomes].
        simpl. constructor; [exact exhausted | exact IH].
    + specialize (IH l).
      destruct (run signed share l rest) as [final outcomes].
      simpl. constructor; [exact I | exact IH].
Qed.

(** After an exhausted firing, no continuation is reached. *)
Fixpoint stops_after_exhaustion (os : list outcome) : Prop :=
  match os with
  | [] => True
  | Exhausted _ :: rest => Forall (fun o => o = NotReached) rest
  | _ :: rest => stops_after_exhaustion rest
  end.

Theorem the_run_stops_after_an_exhaustion : forall signed share cs l,
  stops_after_exhaustion (snd (run signed share l cs)).
Proof.
  intros signed share cs. induction cs as [|c rest IH]; intros l.
  - exact I.
  - rewrite run_cons.
    destruct (held l (owner c) + bound signed c <=? share (owner c)).
    + destruct (bound signed c <? phlo_used c).
      * simpl. apply Forall_forall. intros o inside.
        apply in_map_iff in inside. destruct inside as [x [same _]].
        symmetry. exact same.
      * specialize (IH (fund l (owner c) (bound signed c) (phlo_used c))).
        destruct (run signed share (fund l (owner c) (bound signed c) (phlo_used c)) rest)
          as [final outcomes].
        exact IH.
    + specialize (IH l).
      destruct (run signed share l rest) as [final outcomes].
      exact IH.
Qed.

Theorem an_exhausted_firing_pays_its_bound : forall signed share l c rest,
  held l (owner c) + bound signed c <= share (owner c) ->
  bound signed c < phlo_used c ->
  paid (fst (run signed share l (c :: rest))) (owner c) =
    paid l (owner c) + bound signed c /\
  snd (run signed share l (c :: rest)) =
    Exhausted (bound signed c) :: map (fun _ => NotReached) rest.
Proof.
  intros signed share l c rest covered exhausted.
  rewrite run_cons.
  rewrite (proj2 (Nat.leb_le _ _) covered), (proj2 (Nat.ltb_lt _ _) exhausted).
  split; [| reflexivity].
  unfold fund, update. simpl. rewrite Nat.eqb_refl.
  rewrite Nat.min_r by lia. reflexivity.
Qed.

(** ** Part B: negative controls *)

Definition undeclared_by (d : deployment) : seal := {| declared := None; writer := d |}.

(** OuterLimit: the bound comes from the seal around the continuation. *)
Definition bound_from_outer (signed : deployment -> nat) (c : continuation) : nat :=
  writer_limit signed (outer c).

Definition sealed_inside : continuation :=
  {| owner := 0; outer := undeclared_by 0;
     inner := Some {| declared := Some 2; writer := 0 |}; phlo_used := 0 |}.

Theorem ce_outer_limit_differs_from_the_innermost_bound :
  bound_from_outer (fun _ => 1) sealed_inside = 1 /\
  bound (fun _ => 1) sealed_inside = 2.
Proof. split; reflexivity. Qed.

(** ReceivedTermChangesBound: an undeclared limit comes from the running
    deployment, not from the writer. *)
Definition bound_from_runner (runner : deployment) (signed : deployment -> nat)
    (c : continuation) : nat :=
  match declared (innermost c) with
  | Some limit => limit
  | None => signed runner
  end.

Definition written_by_zero : continuation :=
  {| owner := 0; outer := undeclared_by 0; inner := None; phlo_used := 0 |}.

Definition writer_three_runner_one (d : deployment) : nat :=
  if Nat.eqb d 0 then 3 else 1.

(** With a share of 1, the runner's limit lets a firing fire that the
    writer's limit does not fund. *)
Theorem ce_received_term_changes_the_bound :
  bound_from_runner 1 writer_three_runner_one written_by_zero = 1 /\
  bound writer_three_runner_one written_by_zero = 3 /\
  (bound_from_runner 1 writer_three_runner_one written_by_zero <=? 1) = true /\
  (bound writer_three_runner_one written_by_zero <=? 1) = false.
Proof. repeat split; reflexivity. Qed.

(** NoHold: the funding test ignores the bounds that the run already holds. *)
Fixpoint run_without_hold (signed : deployment -> nat) (share : wallet -> nat)
    (l : ledger) (cs : list continuation) : ledger :=
  match cs with
  | [] => l
  | c :: rest =>
      if bound signed c <=? share (owner c) then
        run_without_hold signed share (fund l (owner c) (bound signed c) (phlo_used c)) rest
      else run_without_hold signed share l rest
  end.

Definition uses_one : continuation :=
  {| owner := 0; outer := undeclared_by 0; inner := None; phlo_used := 1 |}.

Theorem ce_no_hold_exceeds_the_share :
  held (run_without_hold (fun _ => 1) (fun _ => 1) empty_ledger [uses_one; uses_one]) 0 = 2 /\
  held (fst (run (fun _ => 1) (fun _ => 1) empty_ledger [uses_one; uses_one])) 0 = 1.
Proof. split; reflexivity. Qed.

(** RefundOnExhaustion: an exhausted firing is charged nothing, and the run
    carries on. *)
Fixpoint run_with_refund (signed : deployment -> nat) (share : wallet -> nat)
    (l : ledger) (cs : list continuation) : list outcome :=
  match cs with
  | [] => []
  | c :: rest =>
      if held l (owner c) + bound signed c <=? share (owner c) then
        let charge := if bound signed c <? phlo_used c then 0 else phlo_used c in
        Fired (bound signed c) charge
          :: run_with_refund signed share (fund l (owner c) (bound signed c) charge) rest
      else Skipped :: run_with_refund signed share l rest
  end.

Definition uses_two : continuation :=
  {| owner := 0; outer := undeclared_by 0; inner := None; phlo_used := 2 |}.

Theorem ce_refund_charges_nothing_and_carries_on :
  run_with_refund (fun _ => 1) (fun _ => 2) empty_ledger [uses_two; uses_one] =
    [Fired 1 0; Fired 1 1] /\
  snd (run (fun _ => 1) (fun _ => 2) empty_ledger [uses_two; uses_one]) =
    [Exhausted 1; NotReached].
Proof. split; reflexivity. Qed.

(** ** Part C: the holders of a firing (step 6, risk K9) *)

From Stdlib Require Import Bool.

(** A firing of stored code: the continuation, the owner of its own seal,
    the wallets that hold its bound, the wallet that its work charges, and
    the price that this wallet's region records. *)
Record firing := {
  cont : continuation;
  seal_owner : wallet;
  holders : list wallet;
  charge_to : wallet;
  charge_price : nat
}.

(** The holders hold the bound at the plan's price. *)
Definition plan_price : nat := 1.

(** The payer of an exhausted bound: the owner of the own seal, else the
    continuation's owner (FX-19 section 000). *)
Definition payer (x : firing) : wallet :=
  match inner (cont x) with
  | Some _ => seal_owner x
  | None => owner (cont x)
  end.

Definition member (w : wallet) (ws : list wallet) : bool := existsb (Nat.eqb w) ws.

Lemma member_true_iff : forall w ws, member w ws = true <-> In w ws.
Proof.
  intros w ws. unfold member. rewrite existsb_exists. split.
  - intros [y [inside same]]. apply Nat.eqb_eq in same. subst y. exact inside.
  - intros inside. exists w. split; [exact inside | apply Nat.eqb_refl].
Qed.

(** Every holder covers the bound (F:367-368; Decision 129). *)
Definition covered (share : wallet -> nat) (l : ledger) (ws : list wallet) (b : nat) : bool :=
  forallb (fun w => held l w + b <=? share w) ws.

(** The firing holds its bound on every holder. *)
Definition hold_all (l : ledger) (ws : list wallet) (b : nat) : ledger :=
  {| held := fun w => if member w ws then held l w + b else held l w;
     paid := paid l |}.

Definition charge_rev (l : ledger) (w : wallet) (amount : nat) : ledger :=
  {| held := held l; paid := update (paid l) w (paid l w + amount) |}.

(** A firing exhausts its bound when its work passes the bound (F:383),
    when it charges a wallet that does not hold the bound (Decision 129),
    or when the REV that it charges a holder passes the hold. *)
Definition exhausts (b : nat) (x : firing) : bool :=
  (b <? phlo_used (cont x))
  || ((0 <? phlo_used (cont x)) && negb (member (charge_to x) (holders x)))
  || (member (charge_to x) (holders x)
      && (b * plan_price <? phlo_used (cont x) * charge_price x)).

(** The wallet and the amount that a firing charges, under an exhaustion
    rule and a payer rule. *)
Definition charge_by (ex : nat -> firing -> bool) (pay : firing -> wallet) (b : nat)
    (x : firing) : wallet * nat :=
  if ex b x then (pay x, b * plan_price)
  else (charge_to x, phlo_used (cont x) * charge_price x).

Definition after_by (ex : nat -> firing -> bool) (pay : firing -> wallet) (b : nat)
    (l : ledger) (x : firing) : ledger :=
  match charge_by ex pay b x with
  | (w, amount) => charge_rev (hold_all l (holders x) b) w amount
  end.

Definition after_firing (signed : deployment -> nat) (l : ledger) (x : firing) : ledger :=
  after_by exhausts payer (bound signed (cont x)) l x.

(** A run fires its firings in order. A firing that a holder does not
    cover is skipped. A firing that exhausts its bound ends the run. *)
Fixpoint run_holders (signed : deployment -> nat) (share : wallet -> nat)
    (l : ledger) (xs : list firing) : ledger * list outcome :=
  match xs with
  | [] => (l, [])
  | x :: rest =>
      if covered share l (holders x) (bound signed (cont x)) then
        if exhausts (bound signed (cont x)) x then
          (after_firing signed l x,
           Exhausted (bound signed (cont x)) :: map (fun _ => NotReached) rest)
        else
          let (final, outcomes) := run_holders signed share (after_firing signed l x) rest in
          (final, Fired (bound signed (cont x)) (phlo_used (cont x)) :: outcomes)
      else
        let (final, outcomes) := run_holders signed share l rest in
        (final, Skipped :: outcomes)
  end.

Lemma run_holders_cons : forall signed share l x rest,
  run_holders signed share l (x :: rest) =
    if covered share l (holders x) (bound signed (cont x)) then
      if exhausts (bound signed (cont x)) x then
        (after_firing signed l x,
         Exhausted (bound signed (cont x)) :: map (fun _ => NotReached) rest)
      else
        let (final, outcomes) := run_holders signed share (after_firing signed l x) rest in
        (final, Fired (bound signed (cont x)) (phlo_used (cont x)) :: outcomes)
    else
      let (final, outcomes) := run_holders signed share l rest in
      (final, Skipped :: outcomes).
Proof. reflexivity. Qed.

Lemma covered_true : forall share l ws b,
  covered share l ws b = true -> forall w, In w ws -> held l w + b <= share w.
Proof.
  intros share l ws b cov w inside. unfold covered in cov.
  rewrite forallb_forall in cov. specialize (cov w inside). cbv beta in cov.
  apply Nat.leb_le in cov. exact cov.
Qed.

Lemma after_by_held : forall ex pay b l x w,
  held (after_by ex pay b l x) w = if member w (holders x) then held l w + b else held l w.
Proof.
  intros ex pay b l x w. unfold after_by.
  destruct (charge_by ex pay b x) as [v amount]. reflexivity.
Qed.

Lemma after_by_held_in : forall ex pay b l x w,
  In w (holders x) -> held (after_by ex pay b l x) w = held l w + b.
Proof.
  intros ex pay b l x w inside. rewrite after_by_held.
  apply member_true_iff in inside. rewrite inside. reflexivity.
Qed.

Lemma after_by_held_out : forall ex pay b l x w,
  ~ In w (holders x) -> held (after_by ex pay b l x) w = held l w.
Proof.
  intros ex pay b l x w outside. rewrite after_by_held.
  destruct (member w (holders x)) eqn:holds; [|reflexivity].
  apply member_true_iff in holds. contradiction.
Qed.

Lemma after_by_paid : forall ex pay b l x w,
  paid (after_by ex pay b l x) w =
    paid l w + (if Nat.eqb w (fst (charge_by ex pay b x)) then snd (charge_by ex pay b x)
                else 0).
Proof.
  intros ex pay b l x w. unfold after_by.
  destruct (charge_by ex pay b x) as [v amount]. simpl. unfold update.
  destruct (Nat.eqb w v) eqn:same.
  - apply Nat.eqb_eq in same. subst v. reflexivity.
  - simpl. lia.
Qed.

(** A firing that does not exhaust its bound charges a holder within the
    hold, or it charges nothing. *)
Lemma a_completed_firing_charges_a_holder_or_nothing : forall b x,
  exhausts b x = false ->
  (In (charge_to x) (holders x) /\ phlo_used (cont x) * charge_price x <= b * plan_price) \/
  phlo_used (cont x) = 0.
Proof.
  intros b x not_exhausted. unfold exhausts in not_exhausted.
  apply orb_false_iff in not_exhausted as [first over_hold].
  apply orb_false_iff in first as [_ unheld].
  destruct (member (charge_to x) (holders x)) eqn:held_by.
  - left. split; [apply member_true_iff; exact held_by |].
    rewrite andb_true_l in over_hold. apply Nat.ltb_ge in over_hold. exact over_hold.
  - right. change (negb false) with true in unheld. rewrite andb_true_r in unheld.
    apply Nat.ltb_ge in unheld. lia.
Qed.

(** ChargesOnlyToHolders: a firing leaves the charges of every wallet that
    does not hold its bound unchanged. *)
Lemma a_firing_charges_only_its_holders : forall b l x w,
  In (payer x) (holders x) -> ~ In w (holders x) ->
  paid (after_by exhausts payer b l x) w = paid l w.
Proof.
  intros b l x w payer_holds outside.
  rewrite after_by_paid. unfold charge_by.
  destruct (exhausts b x) eqn:exhausted; simpl.
  - destruct (Nat.eqb w (payer x)) eqn:same; simpl; [| lia].
    apply Nat.eqb_eq in same. subst w. contradiction.
  - destruct (Nat.eqb w (charge_to x)) eqn:same; simpl; [| lia].
    apply Nat.eqb_eq in same. subst w.
    destruct (a_completed_firing_charges_a_holder_or_nothing b x exhausted)
      as [[inside _] | nothing].
    + contradiction.
    + rewrite nothing. simpl. lia.
Qed.

(** HolderRevWithinHold: a firing charges each wallet at most its hold, at
    every price. *)
Lemma a_firing_charges_at_most_its_hold : forall b l x w,
  paid (after_by exhausts payer b l x) w <= paid l w + b * plan_price.
Proof.
  intros b l x w. rewrite after_by_paid. unfold charge_by.
  destruct (exhausts b x) eqn:exhausted; simpl.
  - destruct (Nat.eqb w (payer x)); simpl; lia.
  - destruct (Nat.eqb w (charge_to x)); simpl; [| lia].
    destruct (a_completed_firing_charges_a_holder_or_nothing b x exhausted)
      as [[_ within] | nothing].
    + lia.
    + rewrite nothing. simpl. lia.
Qed.

(** BoundPaidByPayer: an exhausted bound is charged to the payer, and to
    no other wallet. *)
Lemma an_exhausted_bound_goes_to_the_payer : forall ex pay b l x w,
  ex b x = true ->
  paid (after_by ex pay b l x) w =
    if Nat.eqb w (pay x) then paid l w + b * plan_price else paid l w.
Proof.
  intros ex pay b l x w exhausted.
  rewrite after_by_paid. unfold charge_by. rewrite exhausted. simpl.
  destruct (Nat.eqb w (pay x)); simpl; lia.
Qed.

Lemma a_funded_firing_stays_within : forall signed share l x,
  In (payer x) (holders x) -> ledger_within share l ->
  covered share l (holders x) (bound signed (cont x)) = true ->
  ledger_within share (after_firing signed l x).
Proof.
  intros signed share l x payer_holds within cov w.
  unfold after_firing.
  pose proof (a_firing_charges_at_most_its_hold (bound signed (cont x)) l x w) as at_most.
  unfold plan_price in at_most.
  destruct (within w) as [paid_within held_within].
  destruct (in_dec Nat.eq_dec w (holders x)) as [inside | outside].
  - rewrite (after_by_held_in exhausts payer (bound signed (cont x)) l x w inside).
    pose proof (covered_true share l (holders x) (bound signed (cont x)) cov w inside)
      as fits.
    split; lia.
  - rewrite (after_by_held_out exhausts payer (bound signed (cont x)) l x w outside).
    rewrite (a_firing_charges_only_its_holders (bound signed (cont x)) l x w
               payer_holds outside).
    split; lia.
Qed.

(** BoundHeldAgainstOwner for every holder: the held bounds on each wallet
    stay within the run's share, and the charges within the held bounds. *)
Theorem the_holders_stay_within_the_share : forall signed share xs l,
  (forall x, In x xs -> In (payer x) (holders x)) ->
  ledger_within share l -> ledger_within share (fst (run_holders signed share l xs)).
Proof.
  intros signed share xs. induction xs as [|x rest IH]; intros l payers within.
  - exact within.
  - rewrite run_holders_cons.
    assert (forall y, In y rest -> In (payer y) (holders y)) as later_payers
      by (intros y inside; apply payers; right; exact inside).
    destruct (covered share l (holders x) (bound signed (cont x))) eqn:cov.
    + pose proof (a_funded_firing_stays_within signed share l x
                    (payers x (or_introl eq_refl)) within cov) as stepped.
      destruct (exhausts (bound signed (cont x)) x).
      * exact stepped.
      * specialize (IH (after_firing signed l x) later_payers stepped).
        destruct (run_holders signed share (after_firing signed l x) rest)
          as [final outcomes].
        exact IH.
    + specialize (IH l later_payers within).
      destruct (run_holders signed share l rest) as [final outcomes].
      exact IH.
Qed.

(** ChargesOnlyToHolders over a run: a wallet that holds no bound of the
    run pays nothing. *)
Theorem a_wallet_that_holds_nothing_pays_nothing : forall signed share xs l w,
  (forall x, In x xs -> In (payer x) (holders x)) ->
  (forall x, In x xs -> ~ In w (holders x)) ->
  paid (fst (run_holders signed share l xs)) w = paid l w.
Proof.
  intros signed share xs. induction xs as [|x rest IH]; intros l w payers outside.
  - reflexivity.
  - rewrite run_holders_cons.
    assert (paid (after_firing signed l x) w = paid l w) as unchanged.
    { unfold after_firing. apply a_firing_charges_only_its_holders.
      - apply payers. left. reflexivity.
      - apply outside. left. reflexivity. }
    assert (forall y, In y rest -> In (payer y) (holders y)) as later_payers
      by (intros y inside; apply payers; right; exact inside).
    assert (forall y, In y rest -> ~ In w (holders y)) as later_outside
      by (intros y inside; apply outside; right; exact inside).
    destruct (covered share l (holders x) (bound signed (cont x))).
    + destruct (exhausts (bound signed (cont x)) x).
      * exact unchanged.
      * specialize (IH (after_firing signed l x) w later_payers later_outside).
        destruct (run_holders signed share (after_firing signed l x) rest)
          as [final outcomes].
        transitivity (paid (after_firing signed l x) w); [exact IH | exact unchanged].
    + specialize (IH l w later_payers later_outside).
      destruct (run_holders signed share l rest) as [final outcomes].
      exact IH.
Qed.

(** FailedFiringPaysBound and BoundPaidByPayer: a funded firing that
    exhausts its bound charges the bound to its payer only, and the run
    ends. *)
Theorem an_exhausted_firing_charges_its_payer : forall signed share l x rest w,
  covered share l (holders x) (bound signed (cont x)) = true ->
  exhausts (bound signed (cont x)) x = true ->
  paid (fst (run_holders signed share l (x :: rest))) w =
    (if Nat.eqb w (payer x) then paid l w + bound signed (cont x) * plan_price
     else paid l w) /\
  snd (run_holders signed share l (x :: rest)) =
    Exhausted (bound signed (cont x)) :: map (fun _ => NotReached) rest.
Proof.
  intros signed share l x rest w cov exhausted.
  rewrite run_holders_cons, cov, exhausted.
  split; [| reflexivity].
  exact (an_exhausted_bound_goes_to_the_payer exhausts payer (bound signed (cont x)) l x w
           exhausted).
Qed.

Theorem the_holders_run_stops_after_an_exhaustion : forall signed share xs l,
  stops_after_exhaustion (snd (run_holders signed share l xs)).
Proof.
  intros signed share xs. induction xs as [|x rest IH]; intros l.
  - exact I.
  - rewrite run_holders_cons.
    destruct (covered share l (holders x) (bound signed (cont x))).
    + destruct (exhausts (bound signed (cont x)) x).
      * simpl. apply Forall_forall. intros o inside.
        apply in_map_iff in inside. destruct inside as [y [same _]].
        symmetry. exact same.
      * specialize (IH (after_firing signed l x)).
        destruct (run_holders signed share (after_firing signed l x) rest)
          as [final outcomes].
        exact IH.
    + specialize (IH l).
      destruct (run_holders signed share l rest) as [final outcomes].
      exact IH.
Qed.

(** The extension adds no rule: a firing whose only holder is its owner,
    and which charges its owner at the plan's price, runs as in Part A. *)
Definition lift (c : continuation) : firing :=
  {| cont := c; seal_owner := owner c; holders := [owner c]; charge_to := owner c;
     charge_price := plan_price |}.

Definition ledger_eq (l1 l2 : ledger) : Prop :=
  forall w, held l1 w = held l2 w /\ paid l1 w = paid l2 w.

Lemma payer_of_lift : forall c, payer (lift c) = owner c.
Proof. intros c. unfold payer, lift. simpl. destruct (inner c); reflexivity. Qed.

Lemma exhausts_lift : forall b c, exhausts b (lift c) = (b <? phlo_used c).
Proof.
  intros b c.
  change (exhausts b (lift c)) with
    ((b <? phlo_used c)
     || ((0 <? phlo_used c) && negb (member (owner c) [owner c]))
     || (member (owner c) [owner c] && (b * plan_price <? phlo_used c * plan_price))).
  assert (member (owner c) [owner c] = true) as self
    by (apply member_true_iff; left; reflexivity).
  rewrite self. unfold plan_price. rewrite !Nat.mul_1_r.
  destruct (b <? phlo_used c), (0 <? phlo_used c); reflexivity.
Qed.

Lemma charge_by_lift : forall b c,
  charge_by exhausts payer b (lift c) = (owner c, Nat.min (phlo_used c) b).
Proof.
  intros b c. unfold charge_by. rewrite exhausts_lift, payer_of_lift.
  change (charge_to (lift c)) with (owner c).
  change (phlo_used (cont (lift c)) * charge_price (lift c)) with (phlo_used c * plan_price).
  unfold plan_price. rewrite !Nat.mul_1_r.
  destruct (b <? phlo_used c) eqn:exhausted.
  - apply Nat.ltb_lt in exhausted. rewrite Nat.min_r by lia. reflexivity.
  - apply Nat.ltb_ge in exhausted. rewrite Nat.min_l by lia. reflexivity.
Qed.

Lemma lift_paid : forall b l c w,
  paid (after_by exhausts payer b l (lift c)) w =
    if Nat.eqb w (owner c) then paid l w + Nat.min (phlo_used c) b else paid l w.
Proof.
  intros b l c w. rewrite after_by_paid, charge_by_lift. simpl.
  destruct (Nat.eqb w (owner c)); simpl; lia.
Qed.

Lemma fund_held : forall l o b u w,
  held (fund l o b u) w = if Nat.eqb w o then held l o + b else held l w.
Proof. reflexivity. Qed.

Lemma fund_paid : forall l o b u w,
  paid (fund l o b u) w = if Nat.eqb w o then paid l o + Nat.min u b else paid l w.
Proof. reflexivity. Qed.

Lemma lift_after_firing : forall signed l1 l2 c,
  ledger_eq l1 l2 ->
  ledger_eq (after_firing signed l1 (lift c))
            (fund l2 (owner c) (bound signed c) (phlo_used c)).
Proof.
  intros signed l1 l2 c same w.
  unfold after_firing.
  change (bound signed (cont (lift c))) with (bound signed c).
  rewrite after_by_held, lift_paid, fund_held, fund_paid.
  change (holders (lift c)) with [owner c].
  destruct (same w) as [held_same paid_same].
  destruct (Nat.eqb w (owner c)) eqn:is_owner.
  - apply Nat.eqb_eq in is_owner. subst w.
    assert (member (owner c) [owner c] = true) as self
      by (apply member_true_iff; left; reflexivity).
    rewrite self. cbv beta iota. split; lia.
  - assert (member w [owner c] = false) as other.
    { unfold member. simpl. rewrite is_owner. reflexivity. }
    rewrite other. cbv beta iota. split; lia.
Qed.

Lemma covered_single : forall share l w b,
  covered share l [w] b = (held l w + b <=? share w).
Proof.
  intros share l w b. unfold covered. simpl. rewrite andb_true_r. reflexivity.
Qed.

Theorem one_holder_runs_as_before : forall signed share cs l1 l2,
  ledger_eq l1 l2 ->
  ledger_eq (fst (run_holders signed share l1 (map lift cs))) (fst (run signed share l2 cs)) /\
  snd (run_holders signed share l1 (map lift cs)) = snd (run signed share l2 cs).
Proof.
  intros signed share cs. induction cs as [|c rest IH]; intros l1 l2 same.
  - split; [exact same | reflexivity].
  - change (map lift (c :: rest)) with (lift c :: map lift rest).
    rewrite run_holders_cons, run_cons.
    change (bound signed (cont (lift c))) with (bound signed c).
    change (holders (lift c)) with [owner c].
    rewrite covered_single, (proj1 (same (owner c))), exhausts_lift.
    pose proof (lift_after_firing signed l1 l2 c same) as stepped.
    destruct (held l2 (owner c) + bound signed c <=? share (owner c)).
    + destruct (bound signed c <? phlo_used c).
      * split; [exact stepped | rewrite map_map; reflexivity].
      * destruct (IH _ _ stepped) as [ledgers outcomes].
        destruct (run_holders signed share (after_firing signed l1 (lift c)) (map lift rest))
          as [final1 outcomes1].
        destruct (run signed share (fund l2 (owner c) (bound signed c) (phlo_used c)) rest)
          as [final2 outcomes2].
        simpl in outcomes. split; [exact ledgers | rewrite outcomes; reflexivity].
    + destruct (IH _ _ same) as [ledgers outcomes].
      destruct (run_holders signed share l1 (map lift rest)) as [final1 outcomes1].
      destruct (run signed share l2 rest) as [final2 outcomes2].
      simpl in outcomes. split; [exact ledgers | rewrite outcomes; reflexivity].
Qed.

(** ChargeUnheldWallet: a charge to a wallet that does not hold the bound
    does not exhaust the firing. *)
Definition exhausts_ignoring_unheld (b : nat) (x : firing) : bool :=
  (b <? phlo_used (cont x))
  || (member (charge_to x) (holders x)
      && (b * plan_price <? phlo_used (cont x) * charge_price x)).

Definition charges_wallet_one : firing :=
  {| cont := uses_one; seal_owner := 0; holders := [0]; charge_to := 1;
     charge_price := plan_price |}.

(** Wallet 1 holds nothing and pays 1. Under Part C the firing exhausts its
    bound, wallet 0 pays the bound of 1, and wallet 1 pays nothing. *)
Theorem ce_charge_unheld_wallet_charges_a_wallet_that_holds_nothing :
  held (after_by exhausts_ignoring_unheld payer 1 empty_ledger charges_wallet_one) 1 = 0 /\
  paid (after_by exhausts_ignoring_unheld payer 1 empty_ledger charges_wallet_one) 1 = 1 /\
  exhausts 1 charges_wallet_one = true /\
  paid (after_firing (fun _ => 1) empty_ledger charges_wallet_one) 1 = 0 /\
  paid (after_firing (fun _ => 1) empty_ledger charges_wallet_one) 0 = 1.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** OuterOwnerPaysBound: the bound of an exhausted firing is charged to the
    continuation's owner, not to the owner of its own seal. *)
Definition continuation_owner (x : firing) : wallet := owner (cont x).

Definition own_seal_of_wallet_one : firing :=
  {| cont := {| owner := 0; outer := undeclared_by 0;
                inner := Some {| declared := Some 1; writer := 0 |}; phlo_used := 2 |};
     seal_owner := 1; holders := [0; 1]; charge_to := 0; charge_price := plan_price |}.

(** The firing uses 2 of its bound of 1. The continuation's owner, wallet 0,
    pays the bound under the wrong rule. Under Part C the own seal's owner,
    wallet 1, pays it. *)
Theorem ce_outer_owner_pays_the_bound_of_an_own_seal :
  exhausts 1 own_seal_of_wallet_one = true /\
  payer own_seal_of_wallet_one = 1 /\
  paid (after_by exhausts continuation_owner 1 empty_ledger own_seal_of_wallet_one) 0 = 1 /\
  paid (after_by exhausts continuation_owner 1 empty_ledger own_seal_of_wallet_one) 1 = 0 /\
  paid (after_firing (fun _ => 1) empty_ledger own_seal_of_wallet_one) 1 = 1 /\
  paid (after_firing (fun _ => 1) empty_ledger own_seal_of_wallet_one) 0 = 0.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** NoRevCheck: the firing compares only its phlo with the bound, not the
    REV that it charges with the hold. *)
Definition exhausts_without_rev_check (b : nat) (x : firing) : bool :=
  (b <? phlo_used (cont x))
  || ((0 <? phlo_used (cont x)) && negb (member (charge_to x) (holders x))).

Definition priced_at_two : firing :=
  {| cont := uses_one; seal_owner := 0; holders := [0]; charge_to := 0;
     charge_price := 2 |}.

(** The firing uses 1 phlo of its bound of 1 at the price 2. Without the REV
    check, wallet 0 pays 2 on a hold of 1. Under Part C the firing exhausts
    its bound and wallet 0 pays 1. *)
Theorem ce_no_rev_check_exceeds_the_hold :
  held (after_by exhausts_without_rev_check payer 1 empty_ledger priced_at_two) 0 = 1 /\
  paid (after_by exhausts_without_rev_check payer 1 empty_ledger priced_at_two) 0 = 2 /\
  exhausts 1 priced_at_two = true /\
  paid (after_firing (fun _ => 1) empty_ledger priced_at_two) 0 = 1.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** ** Part D: a seal over several regions (rule B1 of lane S6) *)

(** A region of a seal: its owner, or [None] for a Unit region, and, as a
    seal of Part A, its declared limit or none and its writer. *)
Record region := {
  region_owner : option wallet;
  region_seal : seal
}.

(** The limit of a region: its declared limit, or else the signed phloLimit
    of its writer (F:365). An undeclared Unit region carries that limit too,
    because the fill of its writer gives it (firing.rs fill_firing_limits). *)
Definition region_limit (signed : deployment -> nat) (r : region) : nat :=
  writer_limit signed (region_seal r).

Definition is_owner_region (r : region) : bool :=
  match region_owner r with
  | Some _ => true
  | None => false
  end.

(** The lower of two limits; a missing limit bounds nothing (firing.rs
    lowest_firing_limit). *)
Definition lowest_firing_limit (x y : option nat) : option nat :=
  match x, y with
  | Some a, Some b => Some (Nat.min a b)
  | Some a, None => Some a
  | None, Some b => Some b
  | None, None => None
  end.

(** B1: the limit of a seal is the lowest limit of its owner regions, and a
    Unit region does not count (firing.rs seal_firing_limit). *)
Fixpoint seal_limit (signed : deployment -> nat) (rs : list region) : option nat :=
  match rs with
  | [] => None
  | r :: rest =>
      if is_owner_region r
      then lowest_firing_limit (Some (region_limit signed r)) (seal_limit signed rest)
      else seal_limit signed rest
  end.

Lemma seal_limit_cons : forall signed r rest,
  seal_limit signed (r :: rest) =
    if is_owner_region r
    then lowest_firing_limit (Some (region_limit signed r)) (seal_limit signed rest)
    else seal_limit signed rest.
Proof. reflexivity. Qed.

Lemma lowest_firing_limit_assoc : forall x y z,
  lowest_firing_limit x (lowest_firing_limit y z) =
    lowest_firing_limit (lowest_firing_limit x y) z.
Proof.
  intros [a|] [b|] [c|]; cbn [lowest_firing_limit]; try reflexivity.
  rewrite Nat.min_assoc. reflexivity.
Qed.

Lemma lowest_firing_limit_none_l : forall x, lowest_firing_limit None x = x.
Proof. intros [a|]; reflexivity. Qed.

Lemma lowest_firing_limit_none_r : forall x, lowest_firing_limit x None = x.
Proof. intros [a|]; reflexivity. Qed.

Lemma fold_left_lowest : forall xs acc,
  fold_left lowest_firing_limit xs acc =
    lowest_firing_limit acc (fold_right lowest_firing_limit None xs).
Proof.
  intros xs. induction xs as [|x rest IH]; intros acc.
  - symmetry. apply lowest_firing_limit_none_r.
  - cbn [fold_left fold_right]. rewrite IH. symmetry. apply lowest_firing_limit_assoc.
Qed.

(** The limit of a seal is what firing.rs computes: the left fold of
    lowest_firing_limit, from no limit, over the limits of the owner
    regions. *)
Theorem seal_limit_is_the_fold_of_the_node : forall signed rs,
  seal_limit signed rs =
    fold_left lowest_firing_limit
      (map (fun r => Some (region_limit signed r)) (filter is_owner_region rs)) None.
Proof.
  intros signed rs. rewrite fold_left_lowest, lowest_firing_limit_none_l.
  induction rs as [|r rest IH]; [reflexivity |].
  rewrite seal_limit_cons. cbn [filter].
  destruct (is_owner_region r); cbn [map fold_right]; rewrite IH; reflexivity.
Qed.

(** The limit of a seal is missing exactly when the seal has no owner
    region. Otherwise it is the limit of one of its owner regions, and at
    most the limit of each of them. *)
Lemma seal_limit_spec : forall signed rs,
  match seal_limit signed rs with
  | None => forall r, In r rs -> is_owner_region r = false
  | Some m =>
      (exists r, In r rs /\ is_owner_region r = true /\ region_limit signed r = m) /\
      (forall r, In r rs -> is_owner_region r = true -> m <= region_limit signed r)
  end.
Proof.
  intros signed rs. induction rs as [|r rest IH].
  - intros x inside. destruct inside.
  - rewrite seal_limit_cons. revert IH.
    destruct (is_owner_region r) eqn:owner_r;
      destruct (seal_limit signed rest) as [k|]; cbn [lowest_firing_limit]; intros IH.
    + destruct IH as [[r' [inside' [owner' limit']]] lower]. split.
      * destruct (Nat.le_ge_cases (region_limit signed r) k) as [le | ge].
        -- exists r. split; [left; reflexivity |]. split; [exact owner_r |].
           symmetry. apply Nat.min_l. exact le.
        -- exists r'. split; [right; exact inside' |]. split; [exact owner' |].
           rewrite limit'. symmetry. apply Nat.min_r. exact ge.
      * intros x [same | inside] owner_x.
        -- subst x. apply Nat.le_min_l.
        -- apply (Nat.le_trans _ k); [apply Nat.le_min_r | exact (lower x inside owner_x)].
    + split.
      * exists r. split; [left; reflexivity |]. split; [exact owner_r | reflexivity].
      * intros x [same | inside] owner_x.
        -- subst x. apply le_n.
        -- rewrite (IH x inside) in owner_x. discriminate.
    + destruct IH as [[r' [inside' [owner' limit']]] lower]. split.
      * exists r'. split; [right; exact inside' |]. split; [exact owner' | exact limit'].
      * intros x [same | inside] owner_x.
        -- subst x. rewrite owner_r in owner_x. discriminate.
        -- exact (lower x inside owner_x).
    + intros x [same | inside].
      * subst x. exact owner_r.
      * exact (IH x inside).
Qed.

Lemma seal_limit_some : forall signed rs m,
  seal_limit signed rs = Some m ->
  (exists r, In r rs /\ is_owner_region r = true /\ region_limit signed r = m) /\
  (forall r, In r rs -> is_owner_region r = true -> m <= region_limit signed r).
Proof.
  intros signed rs m limit. pose proof (seal_limit_spec signed rs) as spec.
  rewrite limit in spec. exact spec.
Qed.

Lemma seal_limit_none : forall signed rs,
  seal_limit signed rs = None -> forall r, In r rs -> is_owner_region r = false.
Proof.
  intros signed rs limit. pose proof (seal_limit_spec signed rs) as spec.
  rewrite limit in spec. exact spec.
Qed.

(** BoundIsLowestRegionLimit for a seal: a seal with an owner region has a
    limit. It is the limit of one of its owner regions, and at most the
    limit of each of them. *)
Theorem seal_limit_is_lowest : forall signed rs,
  (exists r, In r rs /\ is_owner_region r = true) ->
  exists m, seal_limit signed rs = Some m /\
    (exists r, In r rs /\ is_owner_region r = true /\ region_limit signed r = m) /\
    (forall r, In r rs -> is_owner_region r = true -> m <= region_limit signed r).
Proof.
  intros signed rs [r [inside owner_r]].
  destruct (seal_limit signed rs) as [m|] eqn:limit.
  - exists m. split; [reflexivity | exact (seal_limit_some signed rs m limit)].
  - rewrite (seal_limit_none signed rs limit r inside) in owner_r. discriminate.
Qed.

(** A seal without an owner region has no limit (firing/tests.rs:119-120). *)
Theorem a_seal_without_an_owner_region_has_no_limit : forall signed rs,
  (forall r, In r rs -> is_owner_region r = false) -> seal_limit signed rs = None.
Proof.
  intros signed rs. induction rs as [|r rest IH]; intros units; [reflexivity |].
  rewrite seal_limit_cons, (units r (or_introl eq_refl)). cbv iota.
  apply IH. intros x inside. apply units. right. exact inside.
Qed.

(** A seal of one owner region has the limit of that region, as before. *)
Theorem one_region_keeps_its_limit : forall signed w s,
  seal_limit signed [{| region_owner := Some w; region_seal := s |}] =
    Some (writer_limit signed s).
Proof. reflexivity. Qed.

Lemma seal_limit_reads_only_the_writers : forall signed other rs,
  (forall r, In r rs -> is_owner_region r = true ->
     signed (writer (region_seal r)) = other (writer (region_seal r))) ->
  seal_limit signed rs = seal_limit other rs.
Proof.
  intros signed other rs. induction rs as [|r rest IH]; intros same; [reflexivity |].
  rewrite !seal_limit_cons.
  assert (seal_limit signed rest = seal_limit other rest) as rest_same.
  { apply IH. intros x inside owner_x. apply same; [right; exact inside | exact owner_x]. }
  rewrite rest_same.
  destruct (is_owner_region r) eqn:owner_r; [| reflexivity].
  assert (region_limit signed r = region_limit other r) as here.
  { unfold region_limit, writer_limit. destruct (declared (region_seal r)); [reflexivity |].
    apply same; [left; reflexivity | exact owner_r]. }
  rewrite here. reflexivity.
Qed.

Definition owner_region (w : wallet) (s : seal) : region :=
  {| region_owner := Some w; region_seal := s |}.

Definition unit_region (s : seal) : region := {| region_owner := None; region_seal := s |}.

Definition declaring (n : nat) : seal := {| declared := Some n; writer := 0 |}.

(** The seal of the node test a_seal_is_bounded_by_the_lowest_limit_of_its_owner_regions
    (firing/tests.rs:110-121), without its region that has no limit: owner
    regions with the limits 9 and 4, and a Unit region with the limit 1. *)
Definition node_test_seal : list region :=
  [owner_region 1 (declaring 9); unit_region (declaring 1); owner_region 2 (declaring 4)].

Theorem seal_limit_matches_the_node_test :
  seal_limit (fun _ => 0) node_test_seal = Some 4 /\
  seal_limit (fun _ => 0) (firstn 2 node_test_seal) = Some 9 /\
  seal_limit (fun _ => 0) (skipn 1 (firstn 2 node_test_seal)) = None /\
  seal_limit (fun _ => 0) [] = None.
Proof. vm_compute. repeat split; reflexivity. Qed.

(** A firing under a seal of several regions: the firing of Part C, and the
    regions of the seal around its continuation, which stand for the outer
    seal of Part C. *)
Record region_firing := {
  firing_of : firing;
  regions : list region
}.

(** The firing of Part C with the outer seal s. *)
Definition with_outer (s : seal) (x : firing) : firing :=
  {| cont := {| owner := owner (cont x); outer := s; inner := inner (cont x);
               phlo_used := phlo_used (cont x) |};
     seal_owner := seal_owner x; holders := holders x; charge_to := charge_to x;
     charge_price := charge_price x |}.

(** B1 changes only the bound: firing.rs firing_plan reads the limit of the
    seal as the bound of the firing. So a firing under the regions runs as
    the firing of Part C under one seal that declares the limit of the
    regions. A seal without an owner region has no limit, and the node opens
    no firing for it; the results below hold for every bound that such a
    seal gets here. *)
Definition collapse_by (limit_of : list region -> option nat) (rx : region_firing) : firing :=
  with_outer {| declared := limit_of (regions rx); writer := 0 |} (firing_of rx).

Definition collapse (signed : deployment -> nat) (rx : region_firing) : firing :=
  collapse_by (seal_limit signed) rx.

Definition run_regions (signed : deployment -> nat) (share : wallet -> nat)
    (l : ledger) (rxs : list region_firing) : ledger * list outcome :=
  run_holders signed share l (map (collapse signed) rxs).

(** The limits of the owner regions of the innermost seal of a firing: the
    limit of its own seal, or else the limits of the owner regions of the
    seal around it (F:366). *)
Definition innermost_limits (signed : deployment -> nat) (rx : region_firing) : list nat :=
  match inner (cont (firing_of rx)) with
  | Some own => [writer_limit signed own]
  | None => map (region_limit signed) (filter is_owner_region (regions rx))
  end.

Lemma bound_of_collapse : forall signed rx,
  bound signed (cont (collapse signed rx)) =
    writer_limit signed
      (match inner (cont (firing_of rx)) with
       | Some own => own
       | None => {| declared := seal_limit signed (regions rx); writer := 0 |}
       end).
Proof. reflexivity. Qed.

(** InnermostBound: an own seal bounds a firing, whatever the regions of the
    seal around it. *)
Theorem the_own_seal_bounds_a_firing_under_regions : forall signed rx own,
  inner (cont (firing_of rx)) = Some own ->
  bound signed (cont (collapse signed rx)) = writer_limit signed own.
Proof.
  intros signed rx own has_own. rewrite bound_of_collapse, has_own. reflexivity.
Qed.

Lemma bound_of_collapse_regions : forall signed rx m,
  inner (cont (firing_of rx)) = None -> seal_limit signed (regions rx) = Some m ->
  bound signed (cont (collapse signed rx)) = m.
Proof.
  intros signed rx m no_own limit. rewrite bound_of_collapse, no_own.
  unfold writer_limit. cbn [declared]. rewrite limit. reflexivity.
Qed.

(** BoundIsLowestRegionLimit: the bound of a firing is the lowest limit of
    the owner regions of its innermost seal. *)
Theorem the_bound_is_the_lowest_region_limit : forall signed rx,
  innermost_limits signed rx <> [] ->
  In (bound signed (cont (collapse signed rx))) (innermost_limits signed rx) /\
  (forall limit, In limit (innermost_limits signed rx) ->
     bound signed (cont (collapse signed rx)) <= limit).
Proof.
  intros signed rx nonempty. unfold innermost_limits in *.
  destruct (inner (cont (firing_of rx))) as [own|] eqn:has_own;
    cbv iota in nonempty |- *.
  - rewrite (the_own_seal_bounds_a_firing_under_regions signed rx own has_own). split.
    + left. reflexivity.
    + intros limit [same | []]. rewrite same. apply le_n.
  - destruct (filter is_owner_region (regions rx)) as [|r rest] eqn:owners.
    + exfalso. apply nonempty. reflexivity.
    + assert (In r (regions rx) /\ is_owner_region r = true) as [inside owner_r].
      { apply filter_In. rewrite owners. left. reflexivity. }
      destruct (seal_limit_is_lowest signed (regions rx) (ex_intro _ r (conj inside owner_r)))
        as [m [limit [[r' [inside' [owner' limit']]] lower]]].
      rewrite (bound_of_collapse_regions signed rx m has_own limit). split.
      * rewrite <- owners. apply in_map_iff. exists r'. split; [exact limit' |].
        apply filter_In. split; [exact inside' | exact owner'].
      * intros k k_in. rewrite <- owners in k_in. apply in_map_iff in k_in.
        destruct k_in as [x [same x_in]]. apply filter_In in x_in as [x_in owner_x].
        rewrite <- same. exact (lower x x_in owner_x).
Qed.

Lemma the_bound_is_within_every_innermost_limit : forall signed rx limit,
  In limit (innermost_limits signed rx) -> bound signed (cont (collapse signed rx)) <= limit.
Proof.
  intros signed rx limit inside.
  assert (innermost_limits signed rx <> []) as nonempty.
  { intros empty. rewrite empty in inside. destruct inside. }
  exact (proj2 (the_bound_is_the_lowest_region_limit signed rx nonempty) limit inside).
Qed.

(** The phlo that an outcome charges: the use of a completed firing, the
    bound of an exhausted firing, and nothing for a firing that was skipped
    or not reached. *)
Definition charged (o : outcome) : nat :=
  match o with
  | Fired _ charge => charge
  | Exhausted b => b
  | Skipped => 0
  | NotReached => 0
  end.

Lemma not_reached_charges_nothing : forall signed xs,
  Forall2 (fun x o => charged o <= bound signed (cont x)) xs (map (fun _ => NotReached) xs).
Proof.
  intros signed xs. induction xs as [|x rest IH].
  - constructor.
  - constructor; [cbn [charged]; apply Nat.le_0_l | exact IH].
Qed.

Lemma every_outcome_is_within_its_bound : forall signed share l xs,
  Forall2 (fun x o => charged o <= bound signed (cont x)) xs
          (snd (run_holders signed share l xs)).
Proof.
  intros signed share l xs. revert l. induction xs as [|x rest IH]; intros l.
  - cbn [run_holders snd]. constructor.
  - rewrite run_holders_cons.
    destruct (covered share l (holders x) (bound signed (cont x))).
    + destruct (exhausts (bound signed (cont x)) x) eqn:exhausted.
      * cbn [snd]. constructor.
        -- cbn [charged]. apply le_n.
        -- apply not_reached_charges_nothing.
      * specialize (IH (after_firing signed l x)).
        destruct (run_holders signed share (after_firing signed l x) rest)
          as [final outcomes].
        cbn [snd] in *. constructor; [| exact IH].
        cbn [charged]. unfold exhausts in exhausted.
        apply orb_false_iff in exhausted as [first _].
        apply orb_false_iff in first as [within _].
        apply Nat.ltb_ge in within. exact within.
    + specialize (IH l).
      destruct (run_holders signed share l rest) as [final outcomes].
      cbn [snd] in *. constructor; [cbn [charged]; apply Nat.le_0_l | exact IH].
Qed.

Lemma forall2_map_l : forall (A B C : Type) (f : A -> B) (P : B -> C -> Prop) xs ys,
  Forall2 P (map f xs) ys -> Forall2 (fun x y => P (f x) y) xs ys.
Proof.
  intros A B C f P xs ys related.
  remember (map f xs) as mapped eqn:mapped_eq. revert xs mapped_eq.
  induction related as [| b c bs cs head tail IH]; intros xs mapped_eq.
  - destruct xs as [|x rest]; [constructor |].
    cbn [map] in mapped_eq. discriminate.
  - destruct xs as [|x rest]; cbn [map] in mapped_eq; [discriminate |].
    injection mapped_eq as same rest_eq. subst b.
    constructor; [exact head | exact (IH rest rest_eq)].
Qed.

Lemma forall2_weaken : forall (A B : Type) (P Q : A -> B -> Prop) xs ys,
  (forall x y, P x y -> Q x y) -> Forall2 P xs ys -> Forall2 Q xs ys.
Proof.
  intros A B P Q xs ys weaker related.
  induction related as [| x y xs' ys' head tail IH].
  - constructor.
  - constructor; [exact (weaker x y head) | exact IH].
Qed.

(** BoundWithinEveryRegion: the phlo that each firing of a run is charged is
    at most the limit of every owner region of its innermost seal. *)
Theorem bound_within_every_region : forall signed share l rxs,
  Forall2 (fun rx o => forall limit, In limit (innermost_limits signed rx) -> charged o <= limit)
          rxs (snd (run_regions signed share l rxs)).
Proof.
  intros signed share l rxs. unfold run_regions.
  apply (forall2_weaken _ _ (fun rx o => charged o <= bound signed (cont (collapse signed rx)))).
  - intros rx o within limit inside. cbv beta in within.
    pose proof (the_bound_is_within_every_innermost_limit signed rx limit inside) as below.
    exact (Nat.le_trans _ _ _ within below).
  - exact (forall2_map_l _ _ _ (collapse signed)
             (fun x o => charged o <= bound signed (cont x)) rxs _
             (every_outcome_is_within_its_bound signed share l (map (collapse signed) rxs))).
Qed.

(** LimitFromWriterOnly: the bound reads only the signed limits of the
    writers of the owner regions of the innermost seal. *)
Theorem the_bound_reads_only_the_writers_of_the_regions : forall signed other rx,
  (exists r, In r (regions rx) /\ is_owner_region r = true) ->
  (forall r, In r (regions rx) -> is_owner_region r = true ->
     signed (writer (region_seal r)) = other (writer (region_seal r))) ->
  (forall own, inner (cont (firing_of rx)) = Some own ->
     signed (writer own) = other (writer own)) ->
  bound signed (cont (collapse signed rx)) = bound other (cont (collapse other rx)).
Proof.
  intros signed other rx has_owner same_regions same_own.
  destruct (inner (cont (firing_of rx))) as [own|] eqn:has_own.
  - rewrite (the_own_seal_bounds_a_firing_under_regions signed rx own has_own),
      (the_own_seal_bounds_a_firing_under_regions other rx own has_own).
    unfold writer_limit. destruct (declared own); [reflexivity |].
    exact (same_own own eq_refl).
  - destruct (seal_limit_is_lowest signed (regions rx) has_owner) as [m [limit _]].
    assert (seal_limit other (regions rx) = Some m) as other_limit.
    { rewrite <- (seal_limit_reads_only_the_writers signed other (regions rx) same_regions).
      exact limit. }
    rewrite (bound_of_collapse_regions signed rx m has_own limit),
      (bound_of_collapse_regions other rx m has_own other_limit).
    reflexivity.
Qed.

(** The run invariants of Part C hold for firings under several regions:
    the held bounds stay within the share and the charges within the held
    bounds (BoundHeldAgainstOwner), no continuation fires after an
    exhaustion (FailedFiringPaysBound), and a wallet that holds no bound
    pays nothing (ChargesOnlyToHolders). *)
Theorem the_regions_run_keeps_the_earlier_invariants : forall signed share l rxs,
  (forall rx, In rx rxs -> In (payer (firing_of rx)) (holders (firing_of rx))) ->
  ledger_within share l ->
  ledger_within share (fst (run_regions signed share l rxs)) /\
  stops_after_exhaustion (snd (run_regions signed share l rxs)) /\
  (forall w, (forall rx, In rx rxs -> ~ In w (holders (firing_of rx))) ->
     paid (fst (run_regions signed share l rxs)) w = paid l w).
Proof.
  intros signed share l rxs payers within. unfold run_regions.
  assert (forall x, In x (map (collapse signed) rxs) -> In (payer x) (holders x)) as payers'.
  { intros x inside. apply in_map_iff in inside. destruct inside as [rx [same rx_in]].
    subst x. exact (payers rx rx_in). }
  split; [| split].
  - exact (the_holders_stay_within_the_share signed share _ l payers' within).
  - exact (the_holders_run_stops_after_an_exhaustion signed share _ l).
  - intros w outside. apply a_wallet_that_holds_nothing_pays_nothing; [exact payers' |].
    intros x inside. apply in_map_iff in inside. destruct inside as [rx [same rx_in]].
    subst x. exact (outside rx rx_in).
Qed.

(** The firing of Part C under its outer seal, as a firing under one owner
    region of its owner. *)
Definition one_region (x : firing) : region_firing :=
  {| firing_of := x;
     regions := [{| region_owner := Some (owner (cont x)); region_seal := outer (cont x) |}] |}.

Lemma bound_of_one_region : forall signed x,
  bound signed (cont (collapse signed (one_region x))) = bound signed (cont x).
Proof.
  intros signed x. rewrite bound_of_collapse. unfold bound, innermost.
  cbn [one_region firing_of regions]. destruct (inner (cont x)); reflexivity.
Qed.

Lemma after_firing_of_one_region : forall signed l x,
  after_firing signed l (collapse signed (one_region x)) = after_firing signed l x.
Proof.
  intros signed l x. unfold after_firing. rewrite bound_of_one_region. reflexivity.
Qed.

(** A seal of one region keeps the behavior of Part C: a run of firings,
    each under one owner region, gives the ledger and the outcomes of
    Part C. *)
Theorem one_region_runs_as_before : forall signed share xs l,
  run_regions signed share l (map one_region xs) = run_holders signed share l xs.
Proof.
  intros signed share xs. unfold run_regions.
  induction xs as [|x rest IH]; intros l; [reflexivity |].
  cbn [map]. rewrite !run_holders_cons.
  rewrite (after_firing_of_one_region signed l x), (bound_of_one_region signed x).
  rewrite (IH (after_firing signed l x)), (IH l), !map_map.
  reflexivity.
Qed.

(** HighestRegionLimit: the bound is the highest limit of the owner regions. *)
Fixpoint highest_region_limit (signed : deployment -> nat) (rs : list region) : option nat :=
  match rs with
  | [] => None
  | r :: rest =>
      if is_owner_region r
      then match highest_region_limit signed rest with
           | Some k => Some (Nat.max (region_limit signed r) k)
           | None => Some (region_limit signed r)
           end
      else highest_region_limit signed rest
  end.

(** Two owner regions with the limits 1 and 3 around a continuation that
    uses 2 phlo. *)
Definition under_limits_one_and_three : region_firing :=
  {| firing_of := lift uses_two;
     regions := [owner_region 0 (declaring 1); owner_region 0 (declaring 3)] |}.

(** With the highest limit the bound is 3: the firing completes and is
    charged 2 phlo, above the limit 1 of an owner region of its innermost
    seal. Under B1 the bound is 1, and the firing exhausts it and is charged
    1. *)
Theorem nc_highest_region_limit_overruns :
  innermost_limits (fun _ => 1) under_limits_one_and_three = [1; 3] /\
  snd (run_holders (fun _ => 1) (fun _ => 3) empty_ledger
         [collapse_by (highest_region_limit (fun _ => 1)) under_limits_one_and_three]) =
    [Fired 3 2] /\
  snd (run_regions (fun _ => 1) (fun _ => 3) empty_ledger [under_limits_one_and_three]) =
    [Exhausted 1].
Proof. vm_compute. repeat split; reflexivity. Qed.

(** FirstRegionLimit: the bound is the limit of the first owner region in
    the order of the seal. *)
Definition first_region_limit (signed : deployment -> nat) (rs : list region) : option nat :=
  match find is_owner_region rs with
  | Some r => Some (region_limit signed r)
  | None => None
  end.

(** Two owner regions with the limits 3 and 1, in this order, around a
    continuation that uses 1 phlo. *)
Definition under_limits_three_and_one : region_firing :=
  {| firing_of := lift uses_one;
     regions := [owner_region 0 (declaring 3); owner_region 0 (declaring 1)] |}.

(** With the first limit the bound is 3, not the lowest limit 1. *)
Theorem nc_first_region_limit_differs :
  first_region_limit (fun _ => 1) (regions under_limits_three_and_one) = Some 3 /\
  seal_limit (fun _ => 1) (regions under_limits_three_and_one) = Some 1 /\
  snd (run_holders (fun _ => 1) (fun _ => 3) empty_ledger
         [collapse_by (first_region_limit (fun _ => 1)) under_limits_three_and_one]) =
    [Fired 3 1] /\
  snd (run_regions (fun _ => 1) (fun _ => 3) empty_ledger [under_limits_three_and_one]) =
    [Fired 1 1].
Proof. vm_compute. repeat split; reflexivity. Qed.

(** UnitRegionCounts: the limit of a Unit region counts in the lowest
    limit. *)
Fixpoint limit_counting_unit (signed : deployment -> nat) (rs : list region) : option nat :=
  match rs with
  | [] => None
  | r :: rest => lowest_firing_limit (Some (region_limit signed r)) (limit_counting_unit signed rest)
  end.

(** An owner region with the limit 2 and an undeclared Unit region, whose
    writer signed the limit 1, around a continuation that uses 2 phlo. *)
Definition under_owner_and_unit : region_firing :=
  {| firing_of := lift uses_two;
     regions := [owner_region 0 (declaring 2); unit_region (undeclared_by 0)] |}.

(** With the Unit region counted, the bound falls to 1, and the firing
    exhausts it. Under B1 the bound is 2, the limit of the only owner
    region, and the firing completes. *)
Theorem nc_unit_region_limit_counts :
  limit_counting_unit (fun _ => 1) (regions under_owner_and_unit) = Some 1 /\
  seal_limit (fun _ => 1) (regions under_owner_and_unit) = Some 2 /\
  snd (run_holders (fun _ => 1) (fun _ => 2) empty_ledger
         [collapse_by (limit_counting_unit (fun _ => 1)) under_owner_and_unit]) =
    [Exhausted 1] /\
  snd (run_regions (fun _ => 1) (fun _ => 2) empty_ledger [under_owner_and_unit]) =
    [Fired 2 2].
Proof. vm_compute. repeat split; reflexivity. Qed.

(** ** Part E: a firing under a compound seal

    Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict
    B'', change 3). A holder whose seal is a compound of [units] leaves has
    one atom for each leaf (owner_funding.rs, OwnerPurseSet::Compound). The
    charges of a firing are the works of its charges, each counted once. *)

(** The work of the charges of a firing, each counted once. *)
Fixpoint work (charges : list nat) : nat :=
  match charges with
  | [] => 0
  | c :: rest => c + work rest
  end.

(** The rule of the node: the firing counts its work once against its
    bound. The rule reads no number of leaves. *)
Definition once_exhausts (bound : nat) (charges : list nat) : bool :=
  bound <? work charges.

(** The rule of the node before the change: the firing counted each
    charge once for each leaf of its seal. *)
Definition leaf_exhausts (units bound : nat) (charges : list nat) : bool :=
  bound <? units * work charges.

(** The part of one atom in the owner share of the work [c] under a seal
    of [units] leaves at [price]. The meter multiplies the usage of a
    region by its leaves, so the share is [price * (units * c)], and each
    atom takes the share divided by the leaves (owner_funding.rs
    exact_part). *)
Definition atom_part (units price c : nat) : nat := price * (units * c) / units.

(** The REV that the charges of a firing draw from one atom. *)
Fixpoint atom_rev (units price : nat) (charges : list nat) : nat :=
  match charges with
  | [] => 0
  | c :: rest => atom_part units price c + atom_rev units price rest
  end.

(** The hold of each atom after the change: the part of one atom in the
    hold share of the work [bound] at the hold price, which is the whole
    bound at that price (lemma [atom_hold_is_the_whole_hold]). *)
Definition atom_hold (units bound price : nat) : nat := atom_part units price bound.

(** The hold of each atom before the change: the hold share had the usage
    [bound], so each atom took [price * bound / units], and the share was
    refused when its parts did not divide (owner_funding.rs exact_part). *)
Definition split_hold (units bound price : nat) : option nat :=
  if Nat.eqb (bound mod units) 0 && Nat.eqb ((price * bound) mod units) 0
  then Some (price * bound / units)
  else None.

Lemma atom_part_is_the_full_charge : forall units price c,
  0 < units -> atom_part units price c = price * c.
Proof.
  intros units price c leaves. unfold atom_part.
  rewrite (Nat.mul_comm units c), Nat.mul_assoc.
  apply Nat.div_mul. lia.
Qed.

Lemma atom_hold_is_the_whole_hold : forall units bound price,
  0 < units -> atom_hold units bound price = price * bound.
Proof.
  intros units bound price leaves. unfold atom_hold.
  apply atom_part_is_the_full_charge. exact leaves.
Qed.

Lemma atom_rev_is_the_full_charge : forall units price charges,
  0 < units -> atom_rev units price charges = price * work charges.
Proof.
  intros units price charges leaves.
  induction charges as [|c rest IH]; cbn [atom_rev work].
  - rewrite Nat.mul_0_r. reflexivity.
  - rewrite IH, (atom_part_is_the_full_charge units price c leaves).
    rewrite Nat.mul_add_distr_l. reflexivity.
Qed.

(** A compound seal does not split the charge (F:296): the REV that each
    atom pays does not depend on the number of leaves. *)
Theorem each_atom_pays_the_full_charge : forall units1 units2 price charges,
  0 < units1 -> 0 < units2 ->
  atom_rev units1 price charges = atom_rev units2 price charges.
Proof.
  intros units1 units2 price charges leaves1 leaves2.
  rewrite (atom_rev_is_the_full_charge units1 price charges leaves1).
  rewrite (atom_rev_is_the_full_charge units2 price charges leaves2).
  reflexivity.
Qed.

(** The seal bounds the work of each firing (F:365): a firing whose work,
    counted once, is within its bound completes. *)
Theorem a_firing_within_its_bound_completes : forall bound charges,
  work charges <= bound -> once_exhausts bound charges = false.
Proof.
  intros bound charges within. unfold once_exhausts.
  apply Nat.ltb_ge. exact within.
Qed.

(** The bound is held against the wallet of each atom (F:368, DR-140 item
    7): a firing that completes charges each atom at most its hold, when
    the charge price is at most the hold price (DR-140 item 6: the hold
    price is the highest price that the plan records for the purse). *)
Theorem an_atom_pays_within_its_hold :
  forall units bound hold_price charge_price charges,
  0 < units -> charge_price <= hold_price -> once_exhausts bound charges = false ->
  atom_rev units charge_price charges <= atom_hold units bound hold_price.
Proof.
  intros units bound hold_price charge_price charges leaves price completes.
  unfold once_exhausts in completes. apply Nat.ltb_ge in completes.
  rewrite (atom_rev_is_the_full_charge units charge_price charges leaves).
  rewrite (atom_hold_is_the_whole_hold units bound hold_price leaves).
  apply Nat.mul_le_mono; [exact price | exact completes].
Qed.

(** With one leaf the change changes nothing: the count once is the count
    of each leaf, and the whole hold is the split hold. *)
Theorem one_leaf_runs_as_before : forall bound price charges,
  leaf_exhausts 1 bound charges = once_exhausts bound charges /\
  split_hold 1 bound price = Some (atom_hold 1 bound price).
Proof.
  intros bound price charges. split.
  - unfold leaf_exhausts, once_exhausts. rewrite Nat.mul_1_l. reflexivity.
  - unfold split_hold. rewrite !Nat.mod_1_r. cbn [Nat.eqb andb].
    rewrite (atom_hold_is_the_whole_hold 1 bound price) by lia.
    rewrite Nat.div_1_r. reflexivity.
Qed.

(** The probe of the node (native_runtime/tests/scope_flags.rs,
    a_two_leaf_firing_counts_its_work_once_against_its_bound): a firing of
    the bound 4 under a seal of two leaves does the work 3, at the charge
    price 3 and the hold price 5. The count of each leaf, 6, exhausts the
    bound, although the work 3 is within it and each atom pays 9 of its
    hold 20. *)
Theorem nc_leaf_count_exhausts_a_firing_within_every_atom_hold :
  leaf_exhausts 2 4 [3] = true /\ once_exhausts 4 [3] = false /\
  atom_rev 2 3 [3] = 9 /\ atom_hold 2 4 5 = 20 /\
  atom_rev 2 3 [3] <= atom_hold 2 4 5.
Proof. vm_compute. repeat split; first [reflexivity | lia]. Qed.

(** The probe of the owner allocation (owner_funding/tests/
    pre_state_funding.rs, each_purse_of_a_compound_holder_holds_the_whole_bound):
    the bound 5 at the price 3 does not split over two leaves, so the
    split hold is refused, although the whole hold 15 is within the budget
    100 of each atom. *)
Theorem nc_split_hold_refuses_an_odd_bound :
  split_hold 2 5 3 = None /\ atom_hold 2 5 3 = 15 /\ atom_hold 2 5 3 <= 100.
Proof. vm_compute. repeat split; first [reflexivity | lia]. Qed.

(** The count once with the split hold: the work 4 is within the bound 4,
    and each atom pays 20 at the price 5, more than its split hold 10. The
    whole hold, 20, covers it. So the count once needs the whole hold. *)
Theorem nc_once_count_with_split_hold_pays_past_the_hold :
  once_exhausts 4 [4] = false /\ split_hold 2 4 5 = Some 10 /\
  atom_rev 2 5 [4] = 20 /\ 10 < atom_rev 2 5 [4] /\ atom_hold 2 4 5 = 20.
Proof. vm_compute. repeat split; first [reflexivity | lia]. Qed.
