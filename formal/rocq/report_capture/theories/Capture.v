From Stdlib Require Import List Bool.
Import ListNotations.

Section Capture.

Context {Core Op Ev Err Post : Type}.
Context (step : nat -> Core -> Op -> (Core * Ev) + Err).
Context (post : Core -> Post).
Context (post_eqb : Post -> Post -> bool).
Context (post_eqb_spec : forall a b, post_eqb a b = true <-> a = b).

Inductive outcome :=
| Succeeded (c : Core) (leaves : list (list Op))
| Failed (e : Err).

Fixpoint run_ops (a : nat) (c : Core) (ops : list Op) : Core + Err :=
  match ops with
  | [] => inl c
  | o :: rest =>
      match step a c o with
      | inl (c', _) => run_ops a c' rest
      | inr e => inr e
      end
  end.

Fixpoint run_plain (a : nat) (c : Core) (leaves : list (list Op))
    (ds : list (list Op)) : outcome :=
  match ds with
  | [] => Succeeded c leaves
  | d :: rest =>
      match run_ops a c d with
      | inl c' => run_plain a c' (leaves ++ [d]) rest
      | inr e => Failed e
      end
  end.

Record logger (Buf : Type) := {
  log : Ev -> Buf -> Buf;
  drain : nat -> Buf -> option (list Ev * Buf)
}.

Arguments log {Buf} _ _ _.
Arguments drain {Buf} _ _ _.

Fixpoint run_ops_logged {Buf} (L : logger Buf) (a : nat) (c : Core) (b : Buf)
    (ops : list Op) : (Core * Buf) + Err :=
  match ops with
  | [] => inl (c, b)
  | o :: rest =>
      match step a c o with
      | inl (c', e) => run_ops_logged L a c' (log L e b) rest
      | inr err => inr err
      end
  end.

Definition collect {Buf} (L : logger Buf) (i : nat) (b : Buf)
    (rep : option (list (list Ev))) : option (list (list Ev)) * Buf :=
  match rep with
  | None => (None, b)
  | Some r =>
      match drain L i b with
      | Some (evs, b') => (Some (r ++ [evs]), b')
      | None => (None, b)
      end
  end.

Fixpoint run_capture {Buf} (L : logger Buf) (a i : nat) (c : Core) (b : Buf)
    (rep : option (list (list Ev))) (leaves : list (list Op))
    (ds : list (list Op)) : outcome * option (list (list Ev)) :=
  match ds with
  | [] => (Succeeded c leaves, rep)
  | d :: rest =>
      match run_ops_logged L a c b d with
      | inr e => (Failed e, None)
      | inl (c', b') =>
          let (rep', b'') := collect L i b' rep in
          run_capture L a (S i) c' b'' rep' (leaves ++ [d]) rest
      end
  end.

Lemma run_ops_logged_core : forall Buf (L : logger Buf) a ops c b,
  match run_ops_logged L a c b ops with
  | inl (c', _) => run_ops a c ops = inl c'
  | inr e => run_ops a c ops = inr e
  end.
Proof.
  intros Buf L a ops. induction ops as [| o rest IH]; intros c b; simpl.
  - reflexivity.
  - destruct (step a c o) as [[c' e] | err].
    + apply IH.
    + reflexivity.
Qed.

Theorem capture_preserves_outcome : forall Buf (L : logger Buf) ds a i c b rep leaves,
  fst (run_capture L a i c b rep leaves ds) = run_plain a c leaves ds.
Proof.
  intros Buf L ds. induction ds as [| d rest IH]; intros a i c b rep leaves; simpl.
  - reflexivity.
  - pose proof (run_ops_logged_core Buf L a d c b) as H.
    destruct (run_ops_logged L a c b d) as [[c' b'] | e].
    + rewrite H. destruct (collect L i b' rep) as [rep' b'']. apply IH.
    + rewrite H. reflexivity.
Qed.

Fixpoint ops_trace (a : nat) (c : Core) (ops : list Op) : list Ev :=
  match ops with
  | [] => []
  | o :: rest =>
      match step a c o with
      | inl (c', e) => e :: ops_trace a c' rest
      | inr _ => []
      end
  end.

Fixpoint block_trace (a : nat) (c : Core) (ds : list (list Op)) : list (list Ev) :=
  match ds with
  | [] => []
  | d :: rest =>
      match run_ops a c d with
      | inl c' => ops_trace a c d :: block_trace a c' rest
      | inr _ => []
      end
  end.

Definition reporting (ok : nat -> bool) : logger (list Ev) := {|
  log := fun e b => b ++ [e];
  drain := fun i b => if ok i then Some (b, []) else None
|}.

Lemma reporting_ops_buffer : forall ok a ops c b c' b',
  run_ops_logged (reporting ok) a c b ops = inl (c', b') ->
  b' = b ++ ops_trace a c ops.
Proof.
  intros ok a ops. induction ops as [| o rest IH]; intros c b c' b' H; simpl in *.
  - inversion H. rewrite app_nil_r. reflexivity.
  - destruct (step a c o) as [[c1 e] | err].
    + apply IH in H. rewrite H. rewrite <- app_assoc. reflexivity.
    + discriminate H.
Qed.

Lemma capture_off_stays_off : forall Buf (L : logger Buf) ds a i c b leaves,
  snd (run_capture L a i c b None leaves ds) = None.
Proof.
  intros Buf L ds. induction ds as [| d rest IH]; intros a i c b leaves; simpl.
  - reflexivity.
  - destruct (run_ops_logged L a c b d) as [[c' b'] | e]; simpl.
    + apply IH.
    + reflexivity.
Qed.

Theorem captured_report_is_trace : forall ok ds a i c r leaves c' leaves' r',
  run_capture (reporting ok) a i c [] (Some r) leaves ds = (Succeeded c' leaves', Some r') ->
  r' = r ++ block_trace a c ds.
Proof.
  intros ok ds. induction ds as [| d rest IH]; intros a i c r leaves c' leaves' r' H; simpl in *.
  - inversion H. rewrite app_nil_r. reflexivity.
  - pose proof (run_ops_logged_core (list Ev) (reporting ok) a d c []) as Hcore.
    destruct (run_ops_logged (reporting ok) a c [] d) as [[c1 b1] | e] eqn:Hrun.
    + rewrite Hcore. apply reporting_ops_buffer in Hrun. simpl in Hrun. subst b1.
      unfold collect in H. simpl in H. destruct (ok i).
      * apply IH in H. rewrite H. rewrite <- app_assoc. reflexivity.
      * pose proof (capture_off_stays_off (list Ev) (reporting ok) rest a (S i) c1
          (ops_trace a c d) (leaves ++ [d])) as Hoff.
        rewrite H in Hoff. discriminate Hoff.
    + discriminate H.
Qed.

Definition accepted (claimed : Post) (o : outcome) : bool :=
  match o with
  | Succeeded c _ => post_eqb (post c) claimed
  | Failed _ => false
  end.

Definition submit (claimed : Post) (res : outcome * option (list (list Ev)))
    : option (Post * list (list Ev)) :=
  match res with
  | (Succeeded c _, Some r) => if post_eqb (post c) claimed then Some (post c, r) else None
  | _ => None
  end.

Theorem submitted_post_is_claimed : forall claimed res p r,
  submit claimed res = Some (p, r) -> p = claimed.
Proof.
  intros claimed [[c l | e] [r0 |]] p r H; simpl in H; try discriminate H.
  destruct (post_eqb (post c) claimed) eqn:Heq; try discriminate H.
  inversion H. subst. apply post_eqb_spec. exact Heq.
Qed.

Inductive verdict :=
| Valid (p : Post)
| Mismatch (p : Post)
| ReplayFailed (e : Err).

Definition final (o : outcome) : verdict :=
  match o with
  | Succeeded c _ => Mismatch (post c)
  | Failed e => ReplayFailed e
  end.

Fixpoint validate_plain (fuel a : nat) (claimed : Post) (c0 : Core)
    (ds : list (list Op)) : verdict :=
  let o := run_plain a c0 [] ds in
  if accepted claimed o then
    match o with Succeeded c _ => Valid (post c) | Failed e => ReplayFailed e end
  else
    match fuel with
    | 0 => final o
    | S f => validate_plain f (S a) claimed c0 ds
    end.

Fixpoint validate_capture {Buf} (Lf : nat -> logger Buf) (b0 : Buf) (fuel a : nat)
    (claimed : Post) (c0 : Core) (ds : list (list Op))
    : verdict * option (Post * list (list Ev)) :=
  let res := run_capture (Lf a) a 0 c0 b0 (Some []) [] ds in
  let o := fst res in
  if accepted claimed o then
    (match o with Succeeded c _ => Valid (post c) | Failed e => ReplayFailed e end,
     submit claimed res)
  else
    match fuel with
    | 0 => (final o, None)
    | S f => validate_capture Lf b0 f (S a) claimed c0 ds
    end.

Theorem capture_preserves_verdict : forall Buf (Lf : nat -> logger Buf) b0 fuel a claimed c0 ds,
  fst (validate_capture Lf b0 fuel a claimed c0 ds) = validate_plain fuel a claimed c0 ds.
Proof.
  intros Buf Lf b0 fuel. induction fuel as [| f IH]; intros a claimed c0 ds; simpl;
    rewrite capture_preserves_outcome.
  - destruct (accepted claimed (run_plain a c0 [] ds)); reflexivity.
  - destruct (accepted claimed (run_plain a c0 [] ds)).
    + reflexivity.
    + apply IH.
Qed.

Theorem report_from_accepted_attempt : forall (ok : nat -> nat -> bool) fuel a claimed c0 ds p r,
  snd (validate_capture (fun k => reporting (ok k)) [] fuel a claimed c0 ds) = Some (p, r) ->
  exists k c leaves,
    run_plain k c0 [] ds = Succeeded c leaves /\ post c = claimed /\ p = claimed
    /\ r = block_trace k c0 ds.
Proof.
  intros ok fuel. induction fuel as [| f IH]; intros a claimed c0 ds p r H; simpl in H.
  - pose proof (capture_preserves_outcome (list Ev) (reporting (ok a)) ds a 0 c0 [] (Some []) []) as Hout.
    destruct (run_capture (reporting (ok a)) a 0 c0 [] (Some []) [] ds) as [o rep] eqn:Hres.
    simpl in Hout, H. subst o.
    destruct (accepted claimed (run_plain a c0 [] ds)) eqn:Hacc; simpl in H; try discriminate H.
    destruct (run_plain a c0 [] ds) as [c l | e] eqn:Hp; simpl in H; try discriminate H.
    destruct rep as [r0 |]; try discriminate H.
    destruct (post_eqb (post c) claimed) eqn:Heq; try discriminate H.
    inversion H. subst p r.
    apply captured_report_is_trace in Hres.
    exists a, c, l. apply post_eqb_spec in Heq.
    repeat split; try assumption; rewrite Hres; reflexivity.
  - pose proof (capture_preserves_outcome (list Ev) (reporting (ok a)) ds a 0 c0 [] (Some []) []) as Hout.
    destruct (run_capture (reporting (ok a)) a 0 c0 [] (Some []) [] ds) as [o rep] eqn:Hres.
    simpl in Hout, H. subst o.
    destruct (accepted claimed (run_plain a c0 [] ds)) eqn:Hacc.
    + simpl in H.
      destruct (run_plain a c0 [] ds) as [c l | e] eqn:Hp; simpl in H; try discriminate H.
      destruct rep as [r0 |]; try discriminate H.
      destruct (post_eqb (post c) claimed) eqn:Heq; try discriminate H.
      inversion H. subst p r.
      apply captured_report_is_trace in Hres.
      exists a, c, l. apply post_eqb_spec in Heq.
      repeat split; try assumption; rewrite Hres; reflexivity.
    + eapply IH. exact H.
Qed.

End Capture.
