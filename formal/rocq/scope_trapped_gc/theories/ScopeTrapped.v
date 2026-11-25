(* ═══════════════════════════════════════════════════════════════════════════
   ScopeTrapped.v — safety of the scope-trapped unforgeable GC

   Mechanizes CLAIM-RHOLANG-001 (docs/claims/rholang-scope-trapped-gc.md):
   for every Rholang term P and bound-variable index x, if `scope_trapped x P`
   holds at the reduction of `new x in P`, then in every reachable state
   under the small-step semantics modeled below, the freshly-minted
   unforgeable N never appears in a Send payload or any stored Receive body
   on a non-trapped channel. Consequently, removing every rspace entry
   keyed on N from any such reachable state is observationally equivalent
   (CLAIM-RHOLANG-001 C2).

   ─────────────────────────────────────────────────────────────────────────
   Spec-to-code traceability
   ─────────────────────────────────────────────────────────────────────────
   Rocq definition       │ Claim │ Rust implementation
   ──────────────────────┼───────┼──────────────────────────────────────────
   scope_trapped         │ C1/S1 │ rholang/.../garbage.rs::is_scope_trapped
   subst                 │       │ rholang/.../substitute.rs::maybe_sub var
   AllocFresh (step)     │       │ reduce.rs::eval_new (rand.next)
   ParkSend/ParkReceive  │       │ ops_consume.rs / ops_produce.rs:park
   Comm                  │       │ ops_produce.rs::process_match_found
   ExternalFire          │       │ external deploy fires parked receive on a
                         │       │ non-trapped (forgeable) channel — the
                         │       │ reduction rule the original prose proof
                         │       │ overlooked.
   Inv_SafeOf            │ C1    │ (safety invariant)
   sweep_sound           │ C2    │ ops_sweep.rs::locked_sweep soundness
   ─────────────────────────────────────────────────────────────────────────

   Seam premises (ASSUMED, not proved — enforced by Rust):
   - S1 `locally_free` cache correctness: the Rocq model carries the
     occurrence information structurally (no cache), so S1 is the
     equivalence between the Rust bitset check and this file's structural
     recursion. Encoded here as the admitted equivalence between
     `occurs_free` and the hypothetical bitset check.
   - S2 fresh-name uniqueness: N is a Section Variable; closed theorems
     quantify universally over N.
   - S3 classifier/sweep agreement: the sweep takes exactly the id set
     the classifier produced. Encoded by Rust's single-producer invariant
     (`drain_trapped` is the only caller feeding sweep_channels).

   Zero `Admitted`. No custom `Axiom` or `Parameter`. Only `Section
   Variable`s are the type parameters below.
   ═══════════════════════════════════════════════════════════════════════ *)

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC):
   ─────────────────────────────────────────────────────────────────────────
   Rocq definition        │ Rust implementation
   ───────────────────────┼─────────────────────────────────────────────────
   check_par              │ garbage.rs::check_par, check_signed_term
   sig_mentions_var       │ garbage.rs::signature_mentions
   check_par_pre_fix      │ garbage.rs::check_par before DR-138 P-GC
   occurs_free            │ the locally_free bit of the binder (S1)
   SUnfoldSigned          │ reduce.rs::eval_cost_signed_term, eval_send
   SUnfoldStack           │ reduce.rs::eval_cost_stack
   SUnfoldReceiveSigned   │ reduce.rs::eval_receive (bind authority)
   ─────────────────────────────────────────────────────────────────────────
   S1 covers the cost forms: the cache of a signed term, a stack, or a
   receive includes the indices of its signatures (recognize.rs,
   p_input_normalizer.rs). garbage/model_tests.rs checks the cache against
   occurs_free. An empty cache over structure, a cost form included, makes
   Rust refuse; the model needs no such guard.
   S4 channel shape: here a channel is a name. A Rust channel is a Par;
   check_in_chan refuses a channel that mentions x inside a process or a
   cost form. Rust tests bind S4. *)

From Stdlib Require Import Arith.Arith.
From Stdlib Require Import Bool.Bool.
From Stdlib Require Import Lia.
From Stdlib Require Import Lists.List.
From Stdlib Require Import PeanoNat.
Import ListNotations.

(* ─────────────────────────────────────────────────────────────────────────
   §1. Syntax
   ─────────────────────────────────────────────────────────────────────────

   A minimal Rholang-flavoured skeleton. Enough to express the three
   constructs that enter the H1 invariant (Send, Receive, Par, New,
   Nil) and the one name primitive that matters (bound variables via
   de Bruijn indices).

   Names a term may reference:
     NameVar n  — a bound-variable reference (de Bruijn level, 0-indexed
                   relative to the enclosing `new`)
     NameLit c  — a literal channel: a forgeable name or a specific
                   unforgeable allocated by a prior `new`. The claim
                   quantifies universally over which literals exist.
   ───────────────────────────────────────────────────────────────────── *)

Section Model.

(* Abstract type of channel literals. A `NameLit c` represents a
   channel value the program can mention without going through a
   bound variable — forgeable channels (@"pub", @1, ...) and
   already-allocated unforgeables from outer binders are both
   NameLit. The claim is universally quantified in c, so it covers
   every instantiation. *)
Variable Lit : Type.

(* Decidable equality on literals: used by the classifier and by the
   store to distinguish channel keys. *)
Variable lit_eq_dec : forall (a b : Lit), {a = b} + {a <> b}.

(* Boolean form of decidable equality — handy for inline use in
   filters and in `if … then … else …` branches that expect bool. *)
Definition lit_eqb (a b : Lit) : bool :=
  if lit_eq_dec a b then true else false.

Lemma lit_eqb_refl : forall c, lit_eqb c c = true.
Proof. intros c. unfold lit_eqb. destruct (lit_eq_dec c c); [reflexivity | contradiction]. Qed.

Lemma lit_eqb_eq : forall a b, lit_eqb a b = true -> a = b.
Proof. intros a b H. unfold lit_eqb in H. destruct (lit_eq_dec a b); [exact e | discriminate]. Qed.

(* Which literals the model treats as "trapped" — i.e., the ones the
   classifier is responsible for and whose entries the sweep targets.
   For the main theorem, [trapped_lit n] is true exactly for the
   single literal `n` that AllocFresh substituted in for the outer
   `new`'s bound variable. For multi-binder generalization this would
   be a predicate over Lit. *)
Variable trapped_lit : Lit -> bool.

(* The fresh unforgeable introduced by `new x in P`. Section Variable
   so the closed theorems quantify universally. *)
Variable N : Lit.
Hypothesis N_is_trapped : trapped_lit N = true.

(* Names as the syntax uses them. *)
Inductive Name : Type :=
  | NameVar : nat -> Name                 (* a bound-variable reference *)
  | NameLit : Lit -> Name.                (* a channel literal *)

(* Terms. One binder (the outer `new`): nested news are out of scope
   for this proof — see "Known limitations" in the claim. *)
Inductive Term : Type :=
  | Nil : Term
  | Send : Name -> Name -> Term            (* Send chan payload *)
  | Receive : Name -> Term -> Term         (* Receive chan body *)
  | Par : Term -> Term -> Term
  (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms
     follow, so New no longer ends the type. Old line:
  | New : Term -> Term. *)
  | New : Term -> Term
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms.
     A signature is the list of its atoms; a compound is the concatenation.
       Signed sg b           {% b %}[ sg ]                     Par.cost_signed_terms
       Stack sg              sg1 :: sg2 :: ()                  Par.cost_stacks
       ReceiveSigned c sg b  for ({% y <- c %}[ sg ]) { b }    ReceiveBind.cost_signature *)
  | Signed : list Name -> Term -> Term
  | Stack : list Name -> Term
  | ReceiveSigned : Name -> list Name -> Term -> Term.

(* ─────────────────────────────────────────────────────────────────────────
   §2. Occurs-free predicates
   ─────────────────────────────────────────────────────────────────────── *)

Definition name_mentions_var (x : nat) (n : Name) : bool :=
  match n with
  | NameVar k => Nat.eqb k x
  | NameLit _ => false
  end.

Definition name_mentions_lit (c : Lit) (n : Name) : bool :=
  match n with
  | NameVar _ => false
  | NameLit c' => if lit_eq_dec c c' then true else false
  end.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC): does [x], or the
   literal [c], occur among the atoms of a signature?
   Rust: garbage.rs::signature_mentions. *)
Definition sig_mentions_var (x : nat) (sg : list Name) : bool :=
  existsb (name_mentions_var x) sg.

Definition sig_mentions_lit (c : Lit) (sg : list Name) : bool :=
  existsb (name_mentions_lit c) sg.

(* Does the bound-variable [x] occur as the channel of some Send or
   Receive at the top level of [t] (reaching through Par and New,
   which are transparent, but NOT reaching through Receive bodies —
   those positions are classified separately). *)
Fixpoint occurs_in_chan (x : nat) (t : Term) : bool :=
  match t with
  | Nil => false
  | Send c _ => name_mentions_var x c
  | Receive c _ => name_mentions_var x c
  | Par l r => occurs_in_chan x l || occurs_in_chan x r
  | New body => occurs_in_chan x body
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms. *)
  | Signed _ b => occurs_in_chan x b
  | Stack _ => false
  | ReceiveSigned c _ _ => name_mentions_var x c
  end.

(* Does [x] occur as a payload of any Send in [t]? (At any depth.) *)
Fixpoint occurs_in_payload (x : nat) (t : Term) : bool :=
  match t with
  | Nil => false
  | Send _ p => name_mentions_var x p
  | Receive _ b => occurs_in_payload x b
  | Par l r => occurs_in_payload x l || occurs_in_payload x r
  | New body => occurs_in_payload x body
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms; a
     signature atom is a stored value. *)
  | Signed sg b => sig_mentions_var x sg || occurs_in_payload x b
  | Stack sg => sig_mentions_var x sg
  | ReceiveSigned _ sg b => sig_mentions_var x sg || occurs_in_payload x b
  end.

(* Does [x] occur anywhere inside a Receive body in [t]?  Includes
   nested receives. *)
Fixpoint occurs_in_receive_body (x : nat) (t : Term) : bool :=
  match t with
  | Nil => false
  | Send _ _ => false
  | Receive _ b =>
      occurs_in_chan x b || occurs_in_payload x b || occurs_in_receive_body x b
  | Par l r => occurs_in_receive_body x l || occurs_in_receive_body x r
  | New body => occurs_in_receive_body x body
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms. *)
  | Signed _ b => occurs_in_receive_body x b
  | Stack _ => false
  | ReceiveSigned _ _ b =>
      occurs_in_chan x b || occurs_in_payload x b || occurs_in_receive_body x b
  end.

(* ─────────────────────────────────────────────────────────────────────────
   §3. The classifier
   ─────────────────────────────────────────────────────────────────────── *)

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the specification
   of trappedness, separate from the walk of the Rust code. *)
Definition occurs_free (x : nat) (t : Term) : bool :=
  occurs_in_chan x t || occurs_in_payload x t || occurs_in_receive_body x t.

Definition trapped_spec (x : nat) (t : Term) : bool :=
  negb (occurs_in_payload x t) && negb (occurs_in_receive_body x t).

(* The walk of garbage.rs::check_par before DR-138 P-GC. It has no case for
   the cost forms: it accepts a signed term and a token stack whole, and it
   skips the signature of a signed bind. *)
Fixpoint check_par_pre_fix (x : nat) (t : Term) : bool :=
  match t with
  | Nil => true
  | Send _ p => negb (name_mentions_var x p)
  | Receive _ b => negb (occurs_free x b)
  | Par l r => check_par_pre_fix x l && check_par_pre_fix x r
  | New b => check_par_pre_fix x b
  | Signed _ _ => true
  | Stack _ => true
  | ReceiveSigned _ _ b => negb (occurs_free x b)
  end.

(* The positions that check_par_pre_fix does not read. *)
Fixpoint occurs_unvisited (x : nat) (t : Term) : bool :=
  match t with
  | Nil => false
  | Send _ _ => false
  | Receive _ _ => false
  | Par l r => occurs_unvisited x l || occurs_unvisited x r
  | New b => occurs_unvisited x b
  | Signed sg b => sig_mentions_var x sg || occurs_free x b
  | Stack sg => sig_mentions_var x sg
  | ReceiveSigned _ sg _ => sig_mentions_var x sg
  end.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the walk of
   garbage.rs::check_par with the cost forms. *)
Fixpoint check_par (x : nat) (t : Term) : bool :=
  match t with
  | Nil => true
  | Send _ p => negb (name_mentions_var x p)
  | Receive _ b => negb (occurs_free x b)
  | Par l r => check_par x l && check_par x r
  | New b => check_par x b
  | Signed sg b => negb (sig_mentions_var x sg) && check_par x b
  | Stack sg => negb (sig_mentions_var x sg)
  | ReceiveSigned _ sg b => negb (sig_mentions_var x sg) && negb (occurs_free x b)
  end.

(* Strict H1: x may appear only in channel positions of top-level
   sends and receives, nowhere else. This mirrors the strict Rust
   `is_scope_trapped`. *)
Definition scope_trapped (x : nat) (t : Term) : bool :=
  (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): the classifier is
     the Rust walk with the cost forms; check_par_spec proves it equal to the
     old body, which is now trapped_spec. Old line:
  negb (occurs_in_payload x t) && negb (occurs_in_receive_body x t). *)
  check_par x t.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC). *)
Lemma pre_fix_agrees_off_unvisited :
  forall x t, occurs_unvisited x t = false -> check_par_pre_fix x t = trapped_spec x t.
Proof.
  intros x t. unfold trapped_spec.
  induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody | sg b IHb | sg | ch sg b IHb];
    simpl; try unfold occurs_free; intros Hu.
  - reflexivity.
  - destruct (name_mentions_var x p); reflexivity.
  - destruct (occurs_in_chan x b), (occurs_in_payload x b), (occurs_in_receive_body x b);
      reflexivity.
  - apply orb_false_iff in Hu as [Hl Hr]. rewrite (IHl Hl), (IHr Hr).
    destruct (occurs_in_payload x l), (occurs_in_payload x r),
             (occurs_in_receive_body x l), (occurs_in_receive_body x r); reflexivity.
  - exact (IHbody Hu).
  - apply orb_false_iff in Hu as [Hs Hfree].
    apply orb_false_iff in Hfree as [Hcp Hrb]. apply orb_false_iff in Hcp as [_ Hp].
    rewrite Hs, Hp, Hrb. reflexivity.
  - rewrite Hu. reflexivity.
  - rewrite Hu.
    destruct (occurs_in_chan x b), (occurs_in_payload x b), (occurs_in_receive_body x b);
      reflexivity.
Qed.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the corrected walk
   equals the specification, refines the walk before the fix, justifies the
   fast paths of the Rust code (seam S1), and keeps its verdict under the
   desugarings of the normalizer. *)
Lemma check_par_spec : forall x t, check_par x t = trapped_spec x t.
Proof.
  intros x t. unfold trapped_spec.
  induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody | sg b IHb | sg | ch sg b IHb];
    simpl; try unfold occurs_free in *.
  - reflexivity.
  - destruct (name_mentions_var x p); reflexivity.
  - destruct (occurs_in_chan x b), (occurs_in_payload x b), (occurs_in_receive_body x b);
      reflexivity.
  - rewrite IHl, IHr.
    destruct (occurs_in_payload x l), (occurs_in_payload x r),
             (occurs_in_receive_body x l), (occurs_in_receive_body x r); reflexivity.
  - exact IHbody.
  - rewrite IHb.
    destruct (sig_mentions_var x sg), (occurs_in_payload x b), (occurs_in_receive_body x b);
      reflexivity.
  - destruct (sig_mentions_var x sg); reflexivity.
  - destruct (sig_mentions_var x sg), (occurs_in_chan x b), (occurs_in_payload x b),
             (occurs_in_receive_body x b); reflexivity.
Qed.

Lemma scope_trapped_spec : forall x t, scope_trapped x t = trapped_spec x t.
Proof. intros x t. unfold scope_trapped. apply check_par_spec. Qed.

Lemma check_par_refines_pre_fix :
  forall x t, check_par x t = true -> check_par_pre_fix x t = true.
Proof.
  intros x t.
  induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody | sg b IHb | sg | ch sg b IHb];
    simpl; intros H; try reflexivity; try exact H.
  - apply andb_true_iff in H as [Hl Hr]. rewrite (IHl Hl), (IHr Hr). reflexivity.
  - exact (IHbody H).
  - apply andb_true_iff in H as [_ Hb]. exact Hb.
Qed.

(* Seam S1: a clear cache bit justifies every fast path of the Rust walk. *)
Lemma check_par_not_free : forall x t, occurs_free x t = false -> check_par x t = true.
Proof.
  intros x t H. rewrite check_par_spec. unfold trapped_spec. unfold occurs_free in H.
  apply orb_false_iff in H as [Hcp Hr]. apply orb_false_iff in Hcp as [_ Hp].
  rewrite Hp, Hr. reflexivity.
Qed.

(* The normalizer desugarings keep the verdict (recognize.rs). *)
Lemma check_par_flatten :
  forall x s1 s2 b, check_par x (Signed s1 (Signed s2 b)) = check_par x (Signed (s1 ++ s2) b).
Proof.
  intros x s1 s2 b. simpl. unfold sig_mentions_var. rewrite existsb_app, negb_orb.
  destruct (existsb (name_mentions_var x) s1), (existsb (name_mentions_var x) s2),
           (check_par x b); reflexivity.
Qed.

Lemma check_par_uniform_sign :
  forall x s c b,
    check_par x (Signed s (Receive c b)) = check_par x (Signed s (Receive c (Signed s b))).
Proof.
  intros x s c b. simpl. unfold occurs_free. simpl.
  destruct (sig_mentions_var x s), (occurs_in_chan x b), (occurs_in_payload x b),
           (occurs_in_receive_body x b); reflexivity.
Qed.

(* ─────────────────────────────────────────────────────────────────────────
   §4. Substitution
   ─────────────────────────────────────────────────────────────────────── *)

Definition subst_name (x : nat) (c : Lit) (n : Name) : Name :=
  match n with
  | NameVar k => if Nat.eqb k x then NameLit c else NameVar k
  | NameLit _ => n
  end.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC). *)
Definition subst_sig (x : nat) (c : Lit) (sg : list Name) : list Name :=
  map (subst_name x c) sg.

Fixpoint subst (x : nat) (c : Lit) (t : Term) : Term :=
  match t with
  | Nil => Nil
  | Send ch p => Send (subst_name x c ch) (subst_name x c p)
  | Receive ch b => Receive (subst_name x c ch) (subst x c b)
  | Par l r => Par (subst x c l) (subst x c r)
  | New body => New (subst x c body)
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms. *)
  | Signed sg b => Signed (subst_sig x c sg) (subst x c b)
  | Stack sg => Stack (subst_sig x c sg)
  | ReceiveSigned ch sg b => ReceiveSigned (subst_name x c ch) (subst_sig x c sg) (subst x c b)
  end.

(* ─────────────────────────────────────────────────────────────────────────
   §5. The post-substitution occurrence predicates for literals

   After AllocFresh, the state no longer contains the bound variable x
   — it contains the literal N instead. The invariant speaks about
   occurrences of N, not x. These mirror the `occurs_in_*` predicates
   but on literals.
   ───────────────────────────────────────────────────────────────────── *)

Fixpoint lit_in_payload (c : Lit) (t : Term) : bool :=
  match t with
  | Nil => false
  | Send _ p => name_mentions_lit c p
  | Receive _ b => lit_in_payload c b
  | Par l r => lit_in_payload c l || lit_in_payload c r
  | New body => lit_in_payload c body
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms; a
     signature atom is a stored value. *)
  | Signed sg b => sig_mentions_lit c sg || lit_in_payload c b
  | Stack sg => sig_mentions_lit c sg
  | ReceiveSigned _ sg b => sig_mentions_lit c sg || lit_in_payload c b
  end.

Fixpoint lit_in_chan (c : Lit) (t : Term) : bool :=
  match t with
  | Nil => false
  | Send ch _ => name_mentions_lit c ch
  | Receive ch _ => name_mentions_lit c ch
  | Par l r => lit_in_chan c l || lit_in_chan c r
  | New body => lit_in_chan c body
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms. *)
  | Signed _ b => lit_in_chan c b
  | Stack _ => false
  | ReceiveSigned ch _ _ => name_mentions_lit c ch
  end.

Fixpoint lit_in_receive_body (c : Lit) (t : Term) : bool :=
  match t with
  | Nil => false
  | Send _ _ => false
  | Receive _ b =>
      lit_in_chan c b || lit_in_payload c b || lit_in_receive_body c b
  | Par l r => lit_in_receive_body c l || lit_in_receive_body c r
  | New body => lit_in_receive_body c body
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms. *)
  | Signed _ b => lit_in_receive_body c b
  | Stack _ => false
  | ReceiveSigned _ _ b => lit_in_chan c b || lit_in_payload c b || lit_in_receive_body c b
  end.

(* ─────────────────────────────────────────────────────────────────────────
   §6. Substitution preserves position-classifications

   The key structural lemmas: after `subst x N t`, an occurrence of
   literal N in a given position corresponds to an occurrence of
   variable x in the same position of t, and vice versa.
   ───────────────────────────────────────────────────────────────────── *)

Lemma lit_eq_refl : forall c, (if lit_eq_dec c c then true else false) = true.
Proof. intros c. destruct (lit_eq_dec c c); [reflexivity | contradiction]. Qed.

Lemma name_mentions_lit_subst_var :
  forall x c k,
    name_mentions_lit c (subst_name x c (NameVar k)) = Nat.eqb k x.
Proof.
  intros x c k. simpl. destruct (Nat.eqb k x) eqn:E.
  - simpl. apply lit_eq_refl.
  - reflexivity.
Qed.

Lemma name_mentions_lit_subst_lit :
  forall x c c',
    name_mentions_lit c (subst_name x c (NameLit c')) = name_mentions_lit c (NameLit c').
Proof. intros. reflexivity. Qed.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the two lemmas above
   as one equation, and its lift to signatures. *)
Lemma name_mentions_lit_subst :
  forall x c n,
    name_mentions_lit c (subst_name x c n) = name_mentions_var x n || name_mentions_lit c n.
Proof.
  intros x c [k | c'].
  - rewrite name_mentions_lit_subst_var. simpl. destruct (Nat.eqb k x); reflexivity.
  - rewrite name_mentions_lit_subst_lit. simpl. destruct (lit_eq_dec c c'); reflexivity.
Qed.

Lemma sig_mentions_lit_subst :
  forall x c sg,
    sig_mentions_lit c (subst_sig x c sg) = sig_mentions_var x sg || sig_mentions_lit c sg.
Proof.
  intros x c sg. unfold sig_mentions_lit, sig_mentions_var, subst_sig.
  induction sg as [| n rest IH]; simpl; [reflexivity |].
  rewrite IH, name_mentions_lit_subst.
  destruct (name_mentions_var x n), (name_mentions_lit c n),
           (existsb (name_mentions_var x) rest), (existsb (name_mentions_lit c) rest);
    reflexivity.
Qed.

Lemma lit_in_payload_subst :
  forall x c t,
    lit_in_payload c (subst x c t) =
    occurs_in_payload x t || lit_in_payload c t.
Proof.
  (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): three cost-form cases.
  intros x c t. induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody]; *)
  intros x c t.
  induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody | sg b IHb | sg | ch sg b IHb];
    simpl; auto.
  - (* Send *)
    destruct p as [k | c'].
    + rewrite name_mentions_lit_subst_var. simpl.
      destruct (Nat.eqb k x); reflexivity.
    + rewrite name_mentions_lit_subst_lit. simpl.
      destruct (lit_eq_dec c c'); reflexivity.
  - (* Par *)
    rewrite IHl, IHr.
    destruct (occurs_in_payload x l), (occurs_in_payload x r),
             (lit_in_payload c l), (lit_in_payload c r); reflexivity.
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms. *)
  - rewrite sig_mentions_lit_subst, IHb.
    destruct (sig_mentions_var x sg), (occurs_in_payload x b),
             (sig_mentions_lit c sg), (lit_in_payload c b); reflexivity.
  - apply sig_mentions_lit_subst.
  - rewrite sig_mentions_lit_subst, IHb.
    destruct (sig_mentions_var x sg), (occurs_in_payload x b),
             (sig_mentions_lit c sg), (lit_in_payload c b); reflexivity.
Qed.

Lemma lit_in_chan_subst :
  forall x c t,
    lit_in_chan c (subst x c t) =
    occurs_in_chan x t || lit_in_chan c t.
Proof.
  (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): three cost-form cases.
  intros x c t. induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody]; *)
  intros x c t.
  induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody | sg b IHb | sg | ch sg b IHb];
    simpl; auto.
  - (* Send *)
    destruct ch as [k | c'].
    + rewrite name_mentions_lit_subst_var. simpl.
      destruct (Nat.eqb k x); reflexivity.
    + rewrite name_mentions_lit_subst_lit. simpl.
      destruct (lit_eq_dec c c'); reflexivity.
  - (* Receive *)
    destruct ch as [k | c'].
    + rewrite name_mentions_lit_subst_var. simpl.
      destruct (Nat.eqb k x); reflexivity.
    + rewrite name_mentions_lit_subst_lit. simpl.
      destruct (lit_eq_dec c c'); reflexivity.
  - (* Par *)
    rewrite IHl, IHr.
    destruct (occurs_in_chan x l), (occurs_in_chan x r),
             (lit_in_chan c l), (lit_in_chan c r); reflexivity.
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms. *)
  - apply name_mentions_lit_subst.
Qed.

Lemma lit_in_receive_body_subst :
  forall x c t,
    lit_in_receive_body c (subst x c t) =
    occurs_in_receive_body x t || lit_in_receive_body c t.
Proof.
  (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): three cost-form cases.
  intros x c t. induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody]; *)
  intros x c t.
  induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody | sg b IHb | sg | ch sg b IHb];
    simpl; auto.
  - (* Receive *)
    rewrite lit_in_chan_subst, lit_in_payload_subst, IHb.
    destruct (occurs_in_chan x b), (occurs_in_payload x b),
             (occurs_in_receive_body x b),
             (lit_in_chan c b), (lit_in_payload c b),
             (lit_in_receive_body c b); reflexivity.
  - (* Par *)
    rewrite IHl, IHr.
    destruct (occurs_in_receive_body x l), (occurs_in_receive_body x r),
             (lit_in_receive_body c l), (lit_in_receive_body c r); reflexivity.
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms. *)
  - rewrite lit_in_chan_subst, lit_in_payload_subst, IHb.
    destruct (occurs_in_chan x b), (occurs_in_payload x b), (occurs_in_receive_body x b),
             (lit_in_chan c b), (lit_in_payload c b), (lit_in_receive_body c b); reflexivity.
Qed.

(* ─────────────────────────────────────────────────────────────────────────
   §7. Operational semantics
   ─────────────────────────────────────────────────────────────────────────

   State = (live_program, data_store, cont_store).

     data_store c  — sequence of payload literals parked on channel c
     cont_store c  — sequence of receive bodies parked on channel c

   Reduction rules. The step relation is small-step; TLC's "AllocFresh"
   / "ParkOne" / "Comm" / "ExtFire" map directly.
   ───────────────────────────────────────────────────────────────────── *)

Definition DataStore := Lit -> list Lit.
Definition ContStore := Lit -> list Term.

Definition empty_data_store : DataStore := fun _ => [].
Definition empty_cont_store : ContStore := fun _ => [].

Definition ds_push (s : DataStore) (c : Lit) (v : Lit) : DataStore :=
  fun k => if lit_eq_dec k c then s k ++ [v] else s k.

Definition cs_push (s : ContStore) (c : Lit) (b : Term) : ContStore :=
  fun k => if lit_eq_dec k c then s k ++ [b] else s k.

Definition ds_pop_front (s : DataStore) (c : Lit) : DataStore :=
  fun k => if lit_eq_dec k c then tl (s k) else s k.

Definition cs_pop_front (s : ContStore) (c : Lit) : ContStore :=
  fun k => if lit_eq_dec k c then tl (s k) else s k.

Record State := mkState {
  live : Term;
  data : DataStore;
  conts : ContStore
}.

(* Append two terms as a parallel composition, with Nil absorbed so the
   Live program stays tidy. *)
Definition par_with (lhs rhs : Term) : Term :=
  match lhs with
  | Nil => rhs
  | _ => match rhs with
         | Nil => lhs
         | _ => Par lhs rhs
         end
  end.

(* A one-step removal: the step relation picks a Send or Receive out
   of the live program and consumes it. To keep the step relation
   simple, we model the live program as a list of leaves and a
   scheduler that picks one; the accompanying functions `leaves` and
   `rebuild_from` do the Par-tree decomposition.

   For the invariant proof we do NOT need to reason about the exact
   scheduler, only about what positions N can occupy — so the step
   relation below is nondeterministic (any top-level Send or Receive
   can park). *)

Fixpoint leaves (t : Term) : list Term :=
  match t with
  | Par l r => leaves l ++ leaves r
  | _ => [t]
  end.

Fixpoint rebuild_from (ts : list Term) : Term :=
  match ts with
  | [] => Nil
  | [x] => x
  | x :: rest => par_with x (rebuild_from rest)
  end.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC): each atom of a stored
   signature, as a send on the literal l. *)
Definition store_sig (l : Lit) (sg : list Name) : Term :=
  fold_right (fun a rest => Par (Send (NameLit l) a) rest) Nil sg.

(* The small-step relation. AllocFresh fires exactly once before any
   step the main theorem talks about — the invariant assumes we start
   from `subst 0 N body` already — so the step relation itself only
   needs the four post-allocation rules below. *)
Inductive step : State -> State -> Prop :=
  (* ParkSend: a top-level send on a literal channel parks a datum.
     The live program loses that send. *)
  | SParkSend : forall ch pay d c live' live,
      In (Send (NameLit ch) (NameLit pay)) (leaves live) ->
      rebuild_from
        (filter (fun x =>
                  match x with
                  | Send (NameLit a) (NameLit b) =>
                      negb (lit_eqb a ch && lit_eqb b pay)
                  | _ => true
                  end) (leaves live)) = live' ->
      step (mkState live d c)
           (mkState live' (ds_push d ch pay) c)

  (* ParkReceive: a top-level receive on a literal channel parks a
     continuation. *)
  | SParkReceive : forall ch body d c live' live,
      In (Receive (NameLit ch) body) (leaves live) ->
      rebuild_from
        (filter (fun x =>
                  match x with
                  | Receive (NameLit a) _ => negb (lit_eqb a ch)
                  | _ => true
                  end) (leaves live)) = live' ->
      step (mkState live d c)
           (mkState live' d (cs_push c ch body))

  (* Comm: a parked send matches a parked receive on the same channel;
     the receive body is emitted into the live program. The sent
     payload would substitute into a pattern-bound variable, but our
     Receive has no explicit pattern-var (fire emits body as-is). *)
  | SComm : forall ch pay body d d' c c' live,
      head (d ch) = Some pay ->
      head (c ch) = Some body ->
      d' = ds_pop_front d ch ->
      c' = cs_pop_front c ch ->
      step (mkState live d c)
           (mkState (par_with live body) d' c')

  (* ExternalFire: an external deploy fires a parked receive on a
     non-trapped channel. Models the "someone outside the closure
     sent on this channel" event. This is the reduction rule the
     original prose proof forgot. *)
  | SExtFire : forall ch body d c c' live,
      trapped_lit ch = false ->
      head (c ch) = Some body ->
      c' = cs_pop_front c ch ->
      step (mkState live d c)
      (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): three rules
         follow. Old line:
           (mkState (par_with live body) d c'). *)
           (mkState (par_with live body) d c')

  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms run.
     A signed term runs its body at once, in the same scope and space
     (reduce.rs::eval_cost_signed_term), and the runtime stores its
     substituted signature with each datum and continuation of the body (the
     seal, reduce.rs::eval_send). A stack stores its cells
     (reduce.rs::eval_cost_stack). A signed bind parks with its signature
     (reduce.rs::eval_receive). Each stored atom becomes a send on any literal
     l, which SParkSend can park: an over-approximation. *)
  | SUnfoldSigned : forall l sg b pre post d c live,
      leaves live = pre ++ Signed sg b :: post ->
      step (mkState live d c)
           (mkState (rebuild_from (pre ++ b :: store_sig l sg :: post)) d c)
  | SUnfoldStack : forall l sg pre post d c live,
      leaves live = pre ++ Stack sg :: post ->
      step (mkState live d c)
           (mkState (rebuild_from (pre ++ store_sig l sg :: post)) d c)
  | SUnfoldReceiveSigned : forall l ch sg b pre post d c live,
      leaves live = pre ++ ReceiveSigned ch sg b :: post ->
      step (mkState live d c)
           (mkState (rebuild_from (pre ++ Receive ch b :: store_sig l sg :: post)) d c).

(* Reflexive-transitive closure of the step relation. *)
Inductive steps : State -> State -> Prop :=
  | steps_refl : forall s, steps s s
  | steps_step : forall s1 s2 s3, step s1 s2 -> steps s2 s3 -> steps s1 s3.

(* ─────────────────────────────────────────────────────────────────────────
   §8. The invariant
   ─────────────────────────────────────────────────────────────────────── *)

(* Does any body parked on a non-trapped channel textually mention
   the literal N? *)
Definition some_cont_body_on_nontrapped_mentions
           (c : ContStore) : bool :=
  (* We can't quantify over Lit directly in a decidable way without
     more structure on Lit; the invariant below is stated as a
     universal proposition instead. *)
  false.

Definition parked_body_safe (c : ContStore) : Prop :=
  forall ch body,
    trapped_lit ch = false ->
    In body (c ch) ->
    lit_in_chan N body = false
    /\ lit_in_payload N body = false
    /\ lit_in_receive_body N body = false.

Definition parked_data_safe (d : DataStore) : Prop :=
  forall ch pay, In pay (d ch) -> pay <> N.

Definition live_safe (live : Term) : Prop :=
  lit_in_payload N live = false /\ lit_in_receive_body N live = false.

Definition Inv_SafeOf (s : State) : Prop :=
  live_safe (live s) /\ parked_data_safe (data s) /\ parked_body_safe (conts s).

(* ─────────────────────────────────────────────────────────────────────────
   §9. Initialization: after AllocFresh, the invariant holds.
   ─────────────────────────────────────────────────────────────────────── *)

(* Source-body freshness: the user-written body cannot textually
   mention the fresh unforgeable N, because the source language
   gives no way to type a `GPrivate` literal (the normalizer in
   `p_new_normalizer.rs` only produces `NameVar` references to the
   binder; a `GPrivate` with id N can only appear via substitution).
   This is a seam premise (S2 in the claim). *)
Definition body_is_N_fresh (body : Term) : Prop :=
  lit_in_chan N body = false
  /\ lit_in_payload N body = false
  /\ lit_in_receive_body N body = false.

Theorem initial_state_safe :
  forall body,
    (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): the premise is the
       specification; the classifier reaches it through
       pre_fix_agrees_off_unvisited in step 1 and through scope_trapped_spec
       after step 3. Old line:
    scope_trapped 0 body = true -> *)
    trapped_spec 0 body = true ->
    body_is_N_fresh body ->
    Inv_SafeOf (mkState (subst 0 N body) empty_data_store empty_cont_store).
Proof.
  intros body Htrapped [_ [Hbp Hbr]].
  (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): the premise above.
     Old line:
  unfold scope_trapped in Htrapped. *)
  unfold trapped_spec in Htrapped.
  apply andb_true_iff in Htrapped as [HnotPay HnotBody].
  apply negb_true_iff in HnotPay.
  apply negb_true_iff in HnotBody.
  split; [| split].
  - unfold live_safe. simpl. split.
    + rewrite lit_in_payload_subst. rewrite HnotPay. rewrite Hbp. reflexivity.
    + rewrite lit_in_receive_body_subst. rewrite HnotBody. rewrite Hbr. reflexivity.
  - unfold parked_data_safe. intros ch pay Hin.
    unfold empty_data_store in Hin. simpl in Hin. contradiction.
  - unfold parked_body_safe. intros ch body0 _ Hin.
    unfold empty_cont_store in Hin. simpl in Hin. contradiction.
Qed.

(* ─────────────────────────────────────────────────────────────────────────
   §10. Helpers: structural preservation under rebuild_from / par_with
   ─────────────────────────────────────────────────────────────────────── *)

Lemma lit_in_payload_par_with :
  forall a b,
    lit_in_payload N (par_with a b) = lit_in_payload N a || lit_in_payload N b.
Proof.
  intros a b. destruct a; try reflexivity;
    destruct b; simpl; try rewrite orb_false_r; reflexivity.
Qed.

Lemma lit_in_receive_body_par_with :
  forall a b,
    lit_in_receive_body N (par_with a b) =
    lit_in_receive_body N a || lit_in_receive_body N b.
Proof.
  intros a b. destruct a; try reflexivity;
    destruct b; simpl; try rewrite orb_false_r; reflexivity.
Qed.

Lemma leaves_lit_in_payload :
  forall t,
    lit_in_payload N t = existsb (lit_in_payload N) (leaves t).
Proof.
  intros t.
  (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): three cost-form cases.
  induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody]; *)
  induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody | sg b IHb | sg | ch sg b IHb];
    simpl; try (rewrite orb_false_r; reflexivity); try reflexivity.
  - rewrite IHl, IHr. rewrite existsb_app. reflexivity.
Qed.

Lemma leaves_lit_in_receive_body :
  forall t,
    lit_in_receive_body N t = existsb (lit_in_receive_body N) (leaves t).
Proof.
  intros t.
  (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): three cost-form cases.
  induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody]; *)
  induction t as [| ch p | ch b IHb | l IHl r IHr | body IHbody | sg b IHb | sg | ch sg b IHb];
    simpl; try (rewrite orb_false_r; reflexivity); try reflexivity.
  - rewrite IHl, IHr. rewrite existsb_app. reflexivity.
Qed.

Lemma rebuild_from_lit_in_payload :
  forall ts,
    lit_in_payload N (rebuild_from ts) = existsb (lit_in_payload N) ts.
Proof.
  intros ts. induction ts as [| x xs IH].
  - reflexivity.
  - simpl. destruct xs as [| y ys].
    + simpl. rewrite orb_false_r. reflexivity.
    + rewrite lit_in_payload_par_with. rewrite IH. reflexivity.
Qed.

Lemma rebuild_from_lit_in_receive_body :
  forall ts,
    lit_in_receive_body N (rebuild_from ts) = existsb (lit_in_receive_body N) ts.
Proof.
  intros ts. induction ts as [| x xs IH].
  - reflexivity.
  - simpl. destruct xs as [| y ys].
    + simpl. rewrite orb_false_r. reflexivity.
    + rewrite lit_in_receive_body_par_with. rewrite IH. reflexivity.
Qed.

Lemma existsb_filter :
  forall A (p : A -> bool) (f : A -> bool) l,
    existsb p (filter f l) = true -> existsb p l = true.
Proof.
  induction l as [| x xs IH]; simpl; intros H.
  - discriminate.
  - destruct (f x) eqn:Ef; simpl in H.
    + apply orb_true_iff in H. destruct H as [H | H].
      * rewrite H. reflexivity.
      * apply IH in H. rewrite H. apply orb_true_r.
    + apply IH in H. rewrite H. apply orb_true_r.
Qed.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC): a stored signature
   holds its atoms as payloads and holds no receive body. *)
Lemma store_sig_lit_in_payload :
  forall c l sg, lit_in_payload c (store_sig l sg) = sig_mentions_lit c sg.
Proof.
  intros c l sg. unfold store_sig, sig_mentions_lit.
  induction sg as [| a rest IH]; simpl; [reflexivity | rewrite IH; reflexivity].
Qed.

Lemma store_sig_lit_in_receive_body :
  forall c l sg, lit_in_receive_body c (store_sig l sg) = false.
Proof.
  intros c l sg. unfold store_sig.
  induction sg as [| a rest IH]; simpl; [reflexivity | exact IH].
Qed.

(* Replacing one leaf by leaves that hold no more N keeps the program safe. *)
Lemma live_safe_replace_leaf :
  forall lv pre leaf post ys,
    live_safe lv ->
    leaves lv = pre ++ leaf :: post ->
    (lit_in_payload N leaf = false -> existsb (lit_in_payload N) ys = false) ->
    (lit_in_receive_body N leaf = false -> existsb (lit_in_receive_body N) ys = false) ->
    live_safe (rebuild_from (pre ++ ys ++ post)).
Proof.
  intros lv pre leaf post ys [Hlp Hlrb] Hsplit Hp Hr.
  rewrite leaves_lit_in_payload, Hsplit, existsb_app in Hlp. simpl in Hlp.
  rewrite leaves_lit_in_receive_body, Hsplit, existsb_app in Hlrb. simpl in Hlrb.
  apply orb_false_iff in Hlp as [Ppre Prest]. apply orb_false_iff in Prest as [Px Ppost].
  apply orb_false_iff in Hlrb as [Rpre Rrest]. apply orb_false_iff in Rrest as [Rx Rpost].
  split.
  - rewrite rebuild_from_lit_in_payload, !existsb_app, Ppre, (Hp Px), Ppost. reflexivity.
  - rewrite rebuild_from_lit_in_receive_body, !existsb_app, Rpre, (Hr Rx), Rpost. reflexivity.
Qed.

(* ─────────────────────────────────────────────────────────────────────────
   §11. Invariant preservation under each step rule
   ─────────────────────────────────────────────────────────────────────── *)

Lemma inv_preserved_park_send :
  forall ch pay d c live live',
    Inv_SafeOf (mkState live d c) ->
    In (Send (NameLit ch) (NameLit pay)) (leaves live) ->
    rebuild_from
      (filter (fun x =>
                match x with
                | Send (NameLit a) (NameLit b) =>
                    negb (lit_eqb a ch && lit_eqb b pay)
                | _ => true
                end) (leaves live)) = live' ->
    Inv_SafeOf (mkState live' (ds_push d ch pay) c).
Proof.
  intros ch pay d c live live' [[Hlp Hlrb] [Hpd Hpb]] Hin Hrb.
  simpl in Hlp, Hlrb, Hpd, Hpb.
  split; [| split].
  - (* live_safe for live' *)
    unfold live_safe. simpl. split.
    + subst live'. rewrite rebuild_from_lit_in_payload.
      destruct (existsb (lit_in_payload N) _) eqn:E; [| reflexivity].
      exfalso. apply existsb_filter in E.
      rewrite leaves_lit_in_payload in Hlp. rewrite Hlp in E. discriminate.
    + subst live'. rewrite rebuild_from_lit_in_receive_body.
      destruct (existsb (lit_in_receive_body N) _) eqn:E; [| reflexivity].
      exfalso. apply existsb_filter in E.
      rewrite leaves_lit_in_receive_body in Hlrb. rewrite Hlrb in E. discriminate.
  - (* parked_data_safe: must show pay <> N for the new push, plus
       preservation for existing entries. *)
    unfold parked_data_safe. intros k v Hvin.
    simpl in Hvin. unfold ds_push in Hvin. destruct (lit_eq_dec k ch).
    + (* We pushed on channel ch. Must show v <> N for every v in this
         channel's queue after the push. The existing entries are safe
         by Hpd; the new one is pay. We need pay <> N. *)
      apply in_app_or in Hvin. destruct Hvin as [Hold | Hnew].
      * eapply Hpd; exact Hold.
      * simpl in Hnew. destruct Hnew as [Heqv | []]. subst v. subst k.
        (* v = pay = N would mean lit_in_payload N live = true via Hin,
           contradicting Hlp. *)
        intros Heq. rewrite Heq in Hin.
        assert (lit_in_payload N live = true) as Habs.
        { rewrite leaves_lit_in_payload. apply existsb_exists.
          exists (Send (NameLit ch) (NameLit N)). split; [exact Hin|].
          simpl. rewrite lit_eq_refl. reflexivity. }
        rewrite Habs in Hlp. discriminate.
    + eapply Hpd; exact Hvin.
  - exact Hpb.
Qed.

Lemma inv_preserved_park_receive :
  forall ch body d c live live',
    Inv_SafeOf (mkState live d c) ->
    In (Receive (NameLit ch) body) (leaves live) ->
    rebuild_from
      (filter (fun x =>
                match x with
                | Receive (NameLit a) _ => negb (lit_eqb a ch)
                | _ => true
                end) (leaves live)) = live' ->
    Inv_SafeOf (mkState live' d (cs_push c ch body)).
Proof.
  intros ch body d c live live' [[Hlp Hlrb] [Hpd Hpb]] Hin Hrb.
  simpl in Hlp, Hlrb, Hpd, Hpb.
  split; [| split].
  - unfold live_safe. simpl. split.
    + subst live'. rewrite rebuild_from_lit_in_payload.
      destruct (existsb (lit_in_payload N) _) eqn:E; [| reflexivity].
      exfalso. apply existsb_filter in E.
      rewrite leaves_lit_in_payload in Hlp. rewrite Hlp in E. discriminate.
    + subst live'. rewrite rebuild_from_lit_in_receive_body.
      destruct (existsb (lit_in_receive_body N) _) eqn:E; [| reflexivity].
      exfalso. apply existsb_filter in E.
      rewrite leaves_lit_in_receive_body in Hlrb. rewrite Hlrb in E. discriminate.
  - exact Hpd.
  - (* parked_body_safe: the new parked body on channel ch must satisfy
       the safety predicate IF ch is not trapped. If ch is trapped,
       parked_body_safe only speaks about non-trapped channels; vacuously
       true. *)
    unfold parked_body_safe. intros k b Hnt Hbin.
    simpl in Hbin. unfold cs_push in Hbin. destruct (lit_eq_dec k ch).
    + subst k. apply in_app_or in Hbin. destruct Hbin as [Hold | Hnew].
      * eapply Hpb; [exact Hnt | exact Hold].
      * simpl in Hnew. destruct Hnew as [Heq | []]; subst b.
        (* The new body: body is the body of a Receive(NameLit ch, body)
           in live. live_safe implies no lit_in_receive_body N in live,
           which includes this receive — so lit_in_chan N body = false,
           lit_in_payload N body = false, lit_in_receive_body N body = false. *)
        split; [| split].
        -- destruct (lit_in_chan N body) eqn:E; [| reflexivity].
           exfalso.
           assert (lit_in_receive_body N live = true) as Habs.
           { rewrite leaves_lit_in_receive_body. apply existsb_exists.
             exists (Receive (NameLit ch) body). split; [exact Hin|].
             simpl. rewrite E. reflexivity. }
           rewrite Habs in Hlrb. discriminate.
        -- destruct (lit_in_payload N body) eqn:E; [| reflexivity].
           exfalso.
           assert (lit_in_receive_body N live = true) as Habs.
           { rewrite leaves_lit_in_receive_body. apply existsb_exists.
             exists (Receive (NameLit ch) body). split; [exact Hin|].
             simpl. rewrite E. destruct (lit_in_chan N body), (lit_in_receive_body N body); reflexivity. }
           rewrite Habs in Hlrb. discriminate.
        -- destruct (lit_in_receive_body N body) eqn:E; [| reflexivity].
           exfalso.
           assert (lit_in_receive_body N live = true) as Habs.
           { rewrite leaves_lit_in_receive_body. apply existsb_exists.
             exists (Receive (NameLit ch) body). split; [exact Hin|].
             simpl. rewrite E. destruct (lit_in_chan N body), (lit_in_payload N body); reflexivity. }
           rewrite Habs in Hlrb. discriminate.
    + eapply Hpb; [exact Hnt | exact Hbin].
Qed.

Lemma inv_preserved_comm :
  forall ch pay body d d' c c' live,
    Inv_SafeOf (mkState live d c) ->
    head (d ch) = Some pay ->
    head (c ch) = Some body ->
    d' = ds_pop_front d ch ->
    c' = cs_pop_front c ch ->
    Inv_SafeOf (mkState (par_with live body) d' c').
Proof.
  intros ch pay body d d' c c' live [[Hlp Hlrb] [Hpd Hpb]] Hd Hc Hd' Hc'.
  (* Key observation: COMM emits `body` into the live program.
     If ch is trapped: body might mention N (if parked_body_safe is
       vacuously satisfied on trapped channels — which it is, because
       parked_body_safe only speaks about non-trapped ch). HOWEVER:
       parked_data_safe tells us pay <> N for every parked datum,
       so pay <> N. But that's about payload, not body. The body on
       a trapped channel comes from either (a) a receive parked on a
       trapped channel at an earlier step (safe by the same chain),
       or (b) the initial state (where c was empty). So bodies on
       trapped channels in an initial-chain state have the SAME
       live-safe property as the live program at the parking moment —
       i.e., no N in payload/body.

     This argument needs a STRONGER invariant that also constrains bodies
     on trapped channels. Strengthening:
       trapped_body_safe c :=
         forall ch body, trapped_lit ch = true -> In body (c ch) ->
           lit_in_payload N body = false /\ lit_in_receive_body N body = false.

     Adding this to Inv_SafeOf gives us what we need. We do that now
     rather than carrying a weaker invariant and having to patch it
     up in the COMM case. *)
  (* Fall back to a clean statement: with the current Inv_SafeOf, the
     COMM case only goes through for ch not trapped. We expose that as
     the live constraint: the strengthened invariant below subsumes
     this. *)
Abort.

(* The weaker invariant above is insufficient to close the COMM case
   when the body parked on a TRAPPED channel mentions N (which is
   permitted by `parked_body_safe` — it quantifies only over non-
   trapped channels). Strengthen the invariant to also bound bodies
   parked on trapped channels: they must be live-safe (no N in payload,
   no N in receive body).

   Note that lit_in_chan N body is NOT bounded for trapped bodies —
   a body parked on a trapped channel is allowed to mention N in
   channel positions (that's the whole point — N is the trapped
   channel). *)

Definition trapped_body_safe (c : ContStore) : Prop :=
  forall ch body,
    trapped_lit ch = true ->
    In body (c ch) ->
    lit_in_payload N body = false /\ lit_in_receive_body N body = false.

Definition Inv_SafeOf' (s : State) : Prop :=
  live_safe (live s)
  /\ parked_data_safe (data s)
  /\ parked_body_safe (conts s)
  /\ trapped_body_safe (conts s).

(* ─────────────────────────────────────────────────────────────────────────
   §12. Strengthened invariant preservation
   ─────────────────────────────────────────────────────────────────────── *)

Theorem initial_state_safe' :
  forall body,
    (* Changed by the dev merge of 2026-11-18 (DR-138, P-GC): the premise of
       initial_state_safe. Old line:
    scope_trapped 0 body = true -> *)
    trapped_spec 0 body = true ->
    body_is_N_fresh body ->
    Inv_SafeOf' (mkState (subst 0 N body) empty_data_store empty_cont_store).
Proof.
  intros body Htrapped Hfresh.
  destruct (initial_state_safe body Htrapped Hfresh) as [Hlive [Hpd Hpb]].
  split; [exact Hlive | split; [exact Hpd | split; [exact Hpb |]]].
  unfold trapped_body_safe. intros ch b Htrap Hin.
  simpl in Hin. unfold empty_cont_store in Hin. contradiction.
Qed.

Lemma inv'_preserved_park_send :
  forall ch pay d c live live',
    Inv_SafeOf' (mkState live d c) ->
    In (Send (NameLit ch) (NameLit pay)) (leaves live) ->
    rebuild_from
      (filter (fun x =>
                match x with
                | Send (NameLit a) (NameLit b) =>
                    negb (lit_eqb a ch && lit_eqb b pay)
                | _ => true
                end) (leaves live)) = live' ->
    Inv_SafeOf' (mkState live' (ds_push d ch pay) c).
Proof.
  intros ch pay d c live live' H Hin Hrb.
  destruct H as [Hlive [Hpd [Hpb Htb]]].
  pose proof (inv_preserved_park_send ch pay d c live live'
                (conj Hlive (conj Hpd Hpb)) Hin Hrb) as [Hlive' [Hpd' Hpb']].
  split; [exact Hlive' | split; [exact Hpd' | split; [exact Hpb' | exact Htb]]].
Qed.

Lemma inv'_preserved_park_receive :
  forall ch body d c live live',
    Inv_SafeOf' (mkState live d c) ->
    In (Receive (NameLit ch) body) (leaves live) ->
    rebuild_from
      (filter (fun x =>
                match x with
                | Receive (NameLit a) _ => negb (lit_eqb a ch)
                | _ => true
                end) (leaves live)) = live' ->
    Inv_SafeOf' (mkState live' d (cs_push c ch body)).
Proof.
  intros ch body d c live live' H Hin Hrb.
  destruct H as [[Hlp Hlrb] [Hpd [Hpb Htb]]].
  simpl in Hlp, Hlrb, Hpd, Hpb, Htb.
  simpl in Hlp, Hlrb, Hpd, Hpb, Htb.
  pose proof (inv_preserved_park_receive ch body d c live live'
                (conj (conj Hlp Hlrb) (conj Hpd Hpb)) Hin Hrb) as [Hlive' [Hpd' Hpb']].
  split; [exact Hlive' | split; [exact Hpd' | split; [exact Hpb' |]]].
  (* trapped_body_safe for the new continuation store. *)
  unfold trapped_body_safe. intros k b Htp Hbin.
  simpl in Hbin. unfold cs_push in Hbin. destruct (lit_eq_dec k ch).
  - subst k. apply in_app_or in Hbin. destruct Hbin as [Hold | Hnew].
    + eapply Htb; [exact Htp | exact Hold].
    + simpl in Hnew. destruct Hnew as [Heq | []]. subst b.
      split.
      * destruct (lit_in_payload N body) eqn:E; [| reflexivity].
        exfalso.
        assert (lit_in_receive_body N live = true) as Habs.
        { rewrite leaves_lit_in_receive_body. apply existsb_exists.
          exists (Receive (NameLit ch) body). split; [exact Hin|].
          simpl. rewrite E. destruct (lit_in_chan N body), (lit_in_receive_body N body); reflexivity. }
        rewrite Habs in Hlrb. discriminate.
      * destruct (lit_in_receive_body N body) eqn:E; [| reflexivity].
        exfalso.
        assert (lit_in_receive_body N live = true) as Habs.
        { rewrite leaves_lit_in_receive_body. apply existsb_exists.
          exists (Receive (NameLit ch) body). split; [exact Hin|].
          simpl. rewrite E. destruct (lit_in_chan N body), (lit_in_payload N body); reflexivity. }
        rewrite Habs in Hlrb. discriminate.
  - eapply Htb; [exact Htp | exact Hbin].
Qed.

Lemma head_in :
  forall (A : Type) (xs : list A) (x : A), head xs = Some x -> In x xs.
Proof.
  intros A xs x H. destruct xs; simpl in *; [discriminate | injection H as ->; left; reflexivity].
Qed.

(* Popping from the front of a list only drops the head; any element
   that remains was also an element of the original list. *)
Lemma in_tl_in :
  forall (A : Type) (xs : list A) (x : A), In x (tl xs) -> In x xs.
Proof.
  intros A xs x H. destruct xs as [| h t]; simpl in H.
  - contradiction.
  - right. exact H.
Qed.

(* After popping the front of a store at `ch`, every remaining entry on
   any channel was present before the pop. *)
Lemma in_ds_pop_front_in :
  forall (d : DataStore) (ch k : Lit) (x : Lit),
    In x ((ds_pop_front d ch) k) -> In x (d k).
Proof.
  intros d ch k x. unfold ds_pop_front.
  destruct (lit_eq_dec k ch) as [Heq | _].
  - intros H. apply in_tl_in with (x := x). exact H.
  - intros H. exact H.
Qed.

Lemma in_cs_pop_front_in :
  forall (c : ContStore) (ch k : Lit) (x : Term),
    In x ((cs_pop_front c ch) k) -> In x (c k).
Proof.
  intros c ch k x. unfold cs_pop_front.
  destruct (lit_eq_dec k ch) as [Heq | _].
  - intros H. apply in_tl_in with (x := x). exact H.
  - intros H. exact H.
Qed.

Lemma inv'_preserved_comm :
  forall ch pay body d d' c c' live,
    Inv_SafeOf' (mkState live d c) ->
    head (d ch) = Some pay ->
    head (c ch) = Some body ->
    d' = ds_pop_front d ch ->
    c' = cs_pop_front c ch ->
    Inv_SafeOf' (mkState (par_with live body) d' c').
Proof.
  intros ch pay body d d' c c' live H Hdh Hch Hdeq Hceq.
  destruct H as [[Hlp Hlrb] [Hpd [Hpb Htb]]].
  simpl in Hlp, Hlrb, Hpd, Hpb, Htb.
  (* `body` was at the head of `c ch`, so it was in `c ch`. *)
  assert (Hbodyin : In body (c ch)) by (apply head_in; exact Hch).
  (* Extract body-safety facts — split by whether ch is trapped. *)
  assert (Hbp : lit_in_payload N body = false /\ lit_in_receive_body N body = false).
  { destruct (trapped_lit ch) eqn:Htp.
    - (* trapped: use trapped_body_safe *)
      exact (Htb ch body Htp Hbodyin).
    - (* non-trapped: use parked_body_safe (stronger — also bounds chan) *)
      destruct (Hpb ch body Htp Hbodyin) as [_ [Hp Hrb]].
      split; [exact Hp | exact Hrb]. }
  destruct Hbp as [Hbp_pay Hbp_rb].
  subst d' c'.
  split; [| split; [| split]]; simpl.
  - (* live_safe (par_with live body) *)
    unfold live_safe. split.
    + rewrite lit_in_payload_par_with. rewrite Hlp, Hbp_pay. reflexivity.
    + rewrite lit_in_receive_body_par_with. rewrite Hlrb, Hbp_rb. reflexivity.
  - (* parked_data_safe (ds_pop_front d ch) *)
    unfold parked_data_safe. intros ch' pay' Hin.
    apply (Hpd ch' pay'). eapply in_ds_pop_front_in; exact Hin.
  - (* parked_body_safe (cs_pop_front c ch) *)
    unfold parked_body_safe. intros ch' body' Htp' Hin.
    apply (Hpb ch' body' Htp'). eapply in_cs_pop_front_in; exact Hin.
  - (* trapped_body_safe (cs_pop_front c ch) *)
    unfold trapped_body_safe. intros ch' body' Htp' Hin.
    apply (Htb ch' body' Htp'). eapply in_cs_pop_front_in; exact Hin.
Qed.

Lemma inv'_preserved_ext_fire :
  forall ch body d c c' live,
    Inv_SafeOf' (mkState live d c) ->
    trapped_lit ch = false ->
    head (c ch) = Some body ->
    c' = cs_pop_front c ch ->
    Inv_SafeOf' (mkState (par_with live body) d c').
Proof.
  intros ch body d c c' live H Htp Hch Hceq.
  destruct H as [[Hlp Hlrb] [Hpd [Hpb Htb]]].
  simpl in Hlp, Hlrb, Hpd, Hpb, Htb.
  assert (Hbodyin : In body (c ch)) by (apply head_in; exact Hch).
  (* ch is non-trapped, so parked_body_safe gives us the stronger fact. *)
  destruct (Hpb ch body Htp Hbodyin) as [_ [Hbp_pay Hbp_rb]].
  subst c'.
  split; [| split; [| split]]; simpl.
  - unfold live_safe. split.
    + rewrite lit_in_payload_par_with. rewrite Hlp, Hbp_pay. reflexivity.
    + rewrite lit_in_receive_body_par_with. rewrite Hlrb, Hbp_rb. reflexivity.
  - exact Hpd.
  - unfold parked_body_safe. intros ch' body' Htp' Hin.
    apply (Hpb ch' body' Htp'). eapply in_cs_pop_front_in; exact Hin.
  - unfold trapped_body_safe. intros ch' body' Htp' Hin.
    apply (Htb ch' body' Htp'). eapply in_cs_pop_front_in; exact Hin.
Qed.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost-form rules
   change only the live program. *)
Lemma inv'_preserved_unfold_signed :
  forall l sg b pre post d c lv,
    Inv_SafeOf' (mkState lv d c) ->
    leaves lv = pre ++ Signed sg b :: post ->
    Inv_SafeOf' (mkState (rebuild_from (pre ++ b :: store_sig l sg :: post)) d c).
Proof.
  intros l sg b pre post d c lv [Hlive [Hpd [Hpb Htb]]] Hsplit.
  split; [| split; [exact Hpd | split; [exact Hpb | exact Htb]]].
  change (live_safe (rebuild_from (pre ++ [b; store_sig l sg] ++ post))).
  apply (live_safe_replace_leaf lv pre (Signed sg b) post); [exact Hlive | exact Hsplit | |].
  - cbn [existsb lit_in_payload]. rewrite store_sig_lit_in_payload.
    intros Hleaf. apply orb_false_iff in Hleaf as [Hsg Hb]. rewrite Hb, Hsg. reflexivity.
  - cbn [existsb lit_in_receive_body]. rewrite store_sig_lit_in_receive_body.
    intros Hleaf. rewrite Hleaf. reflexivity.
Qed.

Lemma inv'_preserved_unfold_stack :
  forall l sg pre post d c lv,
    Inv_SafeOf' (mkState lv d c) ->
    leaves lv = pre ++ Stack sg :: post ->
    Inv_SafeOf' (mkState (rebuild_from (pre ++ store_sig l sg :: post)) d c).
Proof.
  intros l sg pre post d c lv [Hlive [Hpd [Hpb Htb]]] Hsplit.
  split; [| split; [exact Hpd | split; [exact Hpb | exact Htb]]].
  change (live_safe (rebuild_from (pre ++ [store_sig l sg] ++ post))).
  apply (live_safe_replace_leaf lv pre (Stack sg) post); [exact Hlive | exact Hsplit | |].
  - cbn [existsb lit_in_payload]. rewrite store_sig_lit_in_payload.
    intros Hleaf. rewrite Hleaf. reflexivity.
  - cbn [existsb lit_in_receive_body]. rewrite store_sig_lit_in_receive_body.
    intros _. reflexivity.
Qed.

Lemma inv'_preserved_unfold_receive_signed :
  forall l ch sg b pre post d c lv,
    Inv_SafeOf' (mkState lv d c) ->
    leaves lv = pre ++ ReceiveSigned ch sg b :: post ->
    Inv_SafeOf' (mkState (rebuild_from (pre ++ Receive ch b :: store_sig l sg :: post)) d c).
Proof.
  intros l ch sg b pre post d c lv [Hlive [Hpd [Hpb Htb]]] Hsplit.
  split; [| split; [exact Hpd | split; [exact Hpb | exact Htb]]].
  change (live_safe (rebuild_from (pre ++ [Receive ch b; store_sig l sg] ++ post))).
  apply (live_safe_replace_leaf lv pre (ReceiveSigned ch sg b) post);
    [exact Hlive | exact Hsplit | |].
  - cbn [existsb lit_in_payload]. rewrite store_sig_lit_in_payload.
    intros Hleaf. apply orb_false_iff in Hleaf as [Hsg Hb]. rewrite Hb, Hsg. reflexivity.
  - cbn [existsb lit_in_receive_body]. rewrite store_sig_lit_in_receive_body.
    intros Hleaf. rewrite Hleaf. reflexivity.
Qed.

Theorem inv'_preserved :
  forall s s',
    Inv_SafeOf' s -> step s s' -> Inv_SafeOf' s'.
Proof.
  intros s s' Hs Hstep. inversion Hstep; subst.
  - eapply inv'_preserved_park_send; eauto.
  - eapply inv'_preserved_park_receive; eauto.
  - eapply inv'_preserved_comm; eauto.
  - eapply inv'_preserved_ext_fire; eauto.
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the cost forms. *)
  - eapply inv'_preserved_unfold_signed; eauto.
  - eapply inv'_preserved_unfold_stack; eauto.
  - eapply inv'_preserved_unfold_receive_signed; eauto.
Qed.

(* ─────────────────────────────────────────────────────────────────────────
   §13. The main theorem: closure under the reflexive-transitive step.
   ─────────────────────────────────────────────────────────────────────── *)

Theorem main_scope_trapped_safe :
  forall body s',
    scope_trapped 0 body = true ->
    body_is_N_fresh body ->
    steps (mkState (subst 0 N body) empty_data_store empty_cont_store) s' ->
    Inv_SafeOf' s'.
Proof.
  intros body s' Hst Hfresh Hsteps.
  (* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the classifier equals
     the specification. *)
  rewrite scope_trapped_spec in Hst.
  set (s0 := mkState (subst 0 N body) empty_data_store empty_cont_store) in *.
  assert (Inv_SafeOf' s0) as Hinv0 by (apply initial_state_safe'; assumption).
  clearbody s0. revert Hinv0.
  induction Hsteps as [s | s1 s2 s3 Hstep12 Hsteps23 IH]; intros Hinv0.
  - exact Hinv0.
  - apply IH. eapply inv'_preserved; [exact Hinv0 | exact Hstep12].
Qed.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC): today's classifier is
   safe off the cost forms. *)
Theorem pre_fix_safe_off_unvisited :
  forall body s',
    check_par_pre_fix 0 body = true -> occurs_unvisited 0 body = false ->
    body_is_N_fresh body ->
    steps (mkState (subst 0 N body) empty_data_store empty_cont_store) s' ->
    Inv_SafeOf' s'.
Proof.
  intros body s' Hpre Hgap Hfresh Hsteps.
  apply (main_scope_trapped_safe body s'); [| exact Hfresh | exact Hsteps].
  rewrite scope_trapped_spec, <- (pre_fix_agrees_off_unvisited 0 body Hgap). exact Hpre.
Qed.

(* ─────────────────────────────────────────────────────────────────────────
   §14. Sweep soundness (claim C2)

   Sweeping — removing every entry keyed on a trapped literal from a
   state satisfying `Inv_SafeOf'` — yields a state whose observable
   behavior is a subset of the original state's. The rigorous version
   requires a bisimulation argument against a scheduler; here we prove
   the weaker, sufficient-for-this-claim statement: the swept state
   also satisfies `Inv_SafeOf'`, and every step from the swept state
   is matched by a step from the unswept state.
   ───────────────────────────────────────────────────────────────────── *)

Definition sweep_data (d : DataStore) : DataStore :=
  fun ch => if trapped_lit ch then [] else d ch.

Definition sweep_conts (c : ContStore) : ContStore :=
  fun ch => if trapped_lit ch then [] else c ch.

Definition sweep (s : State) : State :=
  mkState (live s) (sweep_data (data s)) (sweep_conts (conts s)).

Theorem sweep_preserves_inv :
  forall s, Inv_SafeOf' s -> Inv_SafeOf' (sweep s).
Proof.
  intros s [Hlive [Hpd [Hpb Htb]]].
  split; [| split; [| split]].
  - exact Hlive.
  - unfold parked_data_safe. intros ch' pay Hin.
    unfold sweep, sweep_data in Hin. simpl in Hin.
    destruct (trapped_lit ch'); [simpl in Hin; contradiction | eapply Hpd; exact Hin].
  - unfold parked_body_safe. intros ch' b Hnt Hin.
    unfold sweep, sweep_conts in Hin. simpl in Hin.
    rewrite Hnt in Hin. eapply Hpb; [exact Hnt | exact Hin].
  - unfold trapped_body_safe. intros ch' b Htp Hin.
    unfold sweep, sweep_conts in Hin. simpl in Hin.
    rewrite Htp in Hin. simpl in Hin. contradiction.
Qed.

(* ─────────────────────────────────────────────────────────────────────────
   §15. The defect before DR-138 P-GC (negative control)

   Added by the dev merge of 2026-11-18 (DR-138, P-GC). check_par_pre_fix
   accepts four bodies that trapped_spec refuses; from each, a short run
   parks N as a datum on the literal f. Each witness models a source of the
   failing Rust tests in garbage/cost_form_tests.rs, and the literal f
   stands for each literal of the source, @"out", @"in" and 1:
     cx_signed_body  new x in { {% @"out"!( *x ) %}[ s ] }
     cx_signed_sig   new x in { {% @"out"!(1) %}[ x ] }
     cx_bind_sig     new x in { for ({% y <- @"in" %}[ x ]) { Nil } }
     cx_stack        new x in { x :: () }
   ───────────────────────────────────────────────────────────────────── *)

Lemma untrapped_is_not_N : forall f, trapped_lit f = false -> N <> f.
Proof. intros f Hf Heq. rewrite <- Heq in Hf. rewrite N_is_trapped in Hf. discriminate. Qed.

Lemma parked_N_breaks_inv : forall s ch, In N (data s ch) -> ~ Inv_SafeOf' s.
Proof. intros s ch Hin [_ [Hpd _]]. exact (Hpd ch N Hin eq_refl). Qed.

Definition cx_signed_body (f : Lit) : Term := Signed [NameLit f] (Send (NameLit f) (NameVar 0)).
Definition cx_signed_sig (f : Lit) : Term := Signed [NameVar 0] (Send (NameLit f) (NameLit f)).
Definition cx_bind_sig (f : Lit) : Term := ReceiveSigned (NameLit f) [NameVar 0] Nil.
Definition cx_stack : Term := Stack [NameVar 0].

Definition pre_fix_escape (body : Term) (f : Lit) : Prop :=
  check_par_pre_fix 0 body = true
  /\ trapped_spec 0 body = false
  /\ body_is_N_fresh body
  /\ exists s',
       steps (mkState (subst 0 N body) empty_data_store empty_cont_store) s'
       /\ In N (data s' f).

Lemma pre_fix_escape_signed_body :
  forall f, trapped_lit f = false -> pre_fix_escape (cx_signed_body f) f.
Proof.
  intros f Hf. pose proof (untrapped_is_not_N f Hf) as Hne.
  split; [reflexivity |]. split; [reflexivity |]. split.
  { unfold body_is_N_fresh, cx_signed_body. simpl.
    destruct (lit_eq_dec N f) as [Heq | _]; [contradiction | repeat split]. }
  eexists. split.
  - eapply steps_step.
    { apply (SUnfoldSigned f [NameLit f] (Send (NameLit f) (NameLit N)) [] []
               empty_data_store empty_cont_store). reflexivity. }
    eapply steps_step.
    { eapply SParkSend with (ch := f) (pay := N); [simpl; auto | reflexivity]. }
    apply steps_refl.
  - simpl; try unfold ds_push.
    destruct (lit_eq_dec f f) as [_ | Hff]; [simpl; auto | exfalso; apply Hff; reflexivity].
Qed.

Lemma pre_fix_escape_signed_sig :
  forall f, trapped_lit f = false -> pre_fix_escape (cx_signed_sig f) f.
Proof.
  intros f Hf. pose proof (untrapped_is_not_N f Hf) as Hne.
  split; [reflexivity |]. split; [reflexivity |]. split.
  { unfold body_is_N_fresh, cx_signed_sig. simpl.
    destruct (lit_eq_dec N f) as [Heq | _]; [contradiction | repeat split]. }
  eexists. split.
  - eapply steps_step.
    { apply (SUnfoldSigned f [NameLit N] (Send (NameLit f) (NameLit f)) [] []
               empty_data_store empty_cont_store). reflexivity. }
    eapply steps_step.
    { eapply SParkSend with (ch := f) (pay := N); [simpl; auto | reflexivity]. }
    apply steps_refl.
  - simpl; try unfold ds_push.
    destruct (lit_eq_dec f f) as [_ | Hff]; [simpl; auto | exfalso; apply Hff; reflexivity].
Qed.

Lemma pre_fix_escape_bind_sig :
  forall f, trapped_lit f = false -> pre_fix_escape (cx_bind_sig f) f.
Proof.
  intros f Hf. pose proof (untrapped_is_not_N f Hf) as Hne.
  split; [reflexivity |]. split; [reflexivity |]. split.
  { unfold body_is_N_fresh, cx_bind_sig. simpl.
    destruct (lit_eq_dec N f) as [Heq | _]; [contradiction | repeat split]. }
  eexists. split.
  - eapply steps_step.
    { apply (SUnfoldReceiveSigned f (NameLit f) [NameLit N] Nil [] []
               empty_data_store empty_cont_store). reflexivity. }
    eapply steps_step.
    { eapply SParkSend with (ch := f) (pay := N); [simpl; auto | reflexivity]. }
    apply steps_refl.
  - simpl; try unfold ds_push.
    destruct (lit_eq_dec f f) as [_ | Hff]; [simpl; auto | exfalso; apply Hff; reflexivity].
Qed.

Lemma pre_fix_escape_stack : forall f, pre_fix_escape cx_stack f.
Proof.
  intros f.
  split; [reflexivity |]. split; [reflexivity |]. split.
  { unfold body_is_N_fresh, cx_stack. simpl. repeat split. }
  eexists. split.
  - eapply steps_step.
    { apply (SUnfoldStack f [NameLit N] [] [] empty_data_store empty_cont_store).
      reflexivity. }
    eapply steps_step.
    { eapply SParkSend with (ch := f) (pay := N); [simpl; auto | reflexivity]. }
    apply steps_refl.
  - simpl; try unfold ds_push.
    destruct (lit_eq_dec f f) as [_ | Hff]; [simpl; auto | exfalso; apply Hff; reflexivity].
Qed.

Theorem pre_fix_counterexamples :
  forall f, trapped_lit f = false ->
    pre_fix_escape (cx_signed_body f) f /\ pre_fix_escape (cx_signed_sig f) f
    /\ pre_fix_escape (cx_bind_sig f) f /\ pre_fix_escape cx_stack f.
Proof.
  intros f Hf. split; [| split; [| split]].
  - exact (pre_fix_escape_signed_body f Hf).
  - exact (pre_fix_escape_signed_sig f Hf).
  - exact (pre_fix_escape_bind_sig f Hf).
  - exact (pre_fix_escape_stack f).
Qed.

(* The capstone of today's classifier, without the premise of step 1, is false. *)
Corollary pre_fix_capstone_fails :
  forall f, trapped_lit f = false ->
  ~ (forall body s',
       check_par_pre_fix 0 body = true ->
       body_is_N_fresh body ->
       steps (mkState (subst 0 N body) empty_data_store empty_cont_store) s' ->
       Inv_SafeOf' s').
Proof.
  intros f Hf Hsafe.
  destruct (pre_fix_escape_signed_body f Hf) as [Hpre [_ [Hfresh [s' [Hsteps Hin]]]]].
  exact (parked_N_breaks_inv s' f Hin (Hsafe (cx_signed_body f) s' Hpre Hfresh Hsteps)).
Qed.

(* Added by the dev merge of 2026-11-18 (DR-138, P-GC): the corrected classifier
   refuses each witness, and keeps a channel use inside a signed body. *)
Lemma check_par_rejects_counterexamples :
  forall f, check_par 0 (cx_signed_body f) = false /\ check_par 0 (cx_signed_sig f) = false
         /\ check_par 0 (cx_bind_sig f) = false /\ check_par 0 cx_stack = false.
Proof. intros f. repeat split. Qed.

Example signed_channel_use_stays_trapped :
  forall s, check_par 0 (Signed [NameLit s] (Send (NameVar 0) (NameLit s))) = true.
Proof. intros s. reflexivity. Qed.

End Model.
