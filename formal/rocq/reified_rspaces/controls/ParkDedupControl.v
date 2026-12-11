(* ParkDedupControl.v — the negative control of F14 park_always_adds

   This module is a fixture, not a theory. It lies outside theories/ and
   outside _CoqProject, so the library never contains it.

   Added by the base change to ca-canary. The hot store of ca-canary keeps
   two byte-identical continuations (commit c9a4c3245). So F14 in
   theories/ContinuationCollection.v states that a park always adds its
   waiter (park_always_adds). The old base skipped a park whose bytes equal
   a parked waiter. This fixture states that deduplicating park and proves
   that it refutes the property of park_always_adds. The counterexample is
   the park of the waiter 0 on a side that holds the waiter 0.

   The textual mutation of the negative-controls script is the main
   control: it puts the deduplicating park into ContinuationCollection.v,
   and the proof of park_always_adds must fail. This fixture shows the same
   result as a closed proof. It imports only the Rocq standard library and
   states no Axiom, Parameter or Hypothesis. *)

From Stdlib Require Import List Arith PeanoNat.
Import ListNotations.

(* The park of the old base: nothing when a waiter with the same identity is
   parked, and otherwise the waiter in front. *)
Definition dedup_park (w : nat) (ws : list nat) : list nat :=
  if existsb (Nat.eqb w) ws then ws else w :: ws.

(* The property of park_always_adds, stated for a park function. *)
Definition always_adds (park : nat -> list nat -> list nat) : Prop :=
  forall w ws,
    park w ws = w :: ws /\
    count_occ Nat.eq_dec (park w ws) w = S (count_occ Nat.eq_dec ws w) /\
    (forall v, v <> w -> count_occ Nat.eq_dec (park w ws) v = count_occ Nat.eq_dec ws v).

(* The deduplicating park does not always add: the park of 0 on [0] keeps
   the side [0], where a park that always adds gives [0; 0]. *)
Theorem dedup_park_refutes_always_adds : ~ always_adds dedup_park.
Proof.
  intros H. destruct (H 0 [0]) as [E _].
  cbn in E. discriminate E.
Qed.

(* The park of ca-canary satisfies the property, so the control separates
   the two parks. *)
Theorem front_park_always_adds : always_adds (fun w ws => w :: ws).
Proof.
  intros w ws. split; [reflexivity |]. split.
  - apply count_occ_cons_eq. reflexivity.
  - intros v Hvw. apply count_occ_cons_neq. intros E. apply Hvw. symmetry. exact E.
Qed.

Print Assumptions dedup_park_refutes_always_adds.
Print Assumptions front_park_always_adds.
