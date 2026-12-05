From Stdlib Require Import ZArith List Bool Lia.
Import ListNotations.
Open Scope Z_scope.

Inductive QueryResult :=
| Results (values : list (option Z))
| ExecutionFailure.

Definition in_range (value : Z) : bool :=
  (-2147483648 <=? value) && (value <=? 2147483647).

Definition decode (query : QueryResult) : option Z :=
  match query with
  | Results [Some value] => if in_range value then Some value else None
  | _ => None
  end.

Definition adopt (local : Z) (query : QueryResult) : option Z := decode query.

Inductive Request := Finalized | Explicit (block_hash : Z).

Definition epoch_response (adopted : option Z) (_request : Request) : option Z := adopted.

Definition State := Z -> QueryResult.

Definition read_at (state : State) (approved_hash : Z) : State * option Z :=
  (state, decode (state approved_hash)).

Theorem in_range_exact : forall value,
  in_range value = true <-> -2147483648 <= value <= 2147483647.
Proof.
  intro value. unfold in_range.
  rewrite Bool.andb_true_iff, !Z.leb_le. tauto.
Qed.

Theorem decode_valid : forall value,
  -2147483648 <= value <= 2147483647 ->
  decode (Results [Some value]) = Some value.
Proof.
  intros value H. simpl. apply in_range_exact in H. rewrite H. reflexivity.
Qed.

Theorem decode_sound : forall query value,
  decode query = Some value ->
  query = Results [Some value] /\ -2147483648 <= value <= 2147483647.
Proof.
  intros query value H.
  destruct query as [values|]; try discriminate.
  destruct values as [|first rest]; try discriminate.
  destruct first as [first|]; try discriminate.
  destruct rest as [|second rest]; try discriminate.
  cbn in H. destruct (in_range first) eqn:Hr; try discriminate.
  inversion H; subst. split; [reflexivity|]. apply in_range_exact. exact Hr.
Qed.

Theorem decode_overflow : forall value,
  value < -2147483648 \/ 2147483647 < value ->
  decode (Results [Some value]) = None.
Proof.
  intros value H. cbn. destruct (in_range value) eqn:Hr; [|reflexivity].
  apply in_range_exact in Hr. lia.
Qed.

Theorem decode_bad_count : forall values,
  List.length values <> 1%nat -> decode (Results values) = None.
Proof.
  intros values H. destruct values as [|first rest]; [reflexivity|].
  destruct first; destruct rest; simpl in *; congruence.
Qed.

Theorem decode_non_integer : decode (Results [None]) = None.
Proof. reflexivity. Qed.

Theorem decode_execution_failure : decode ExecutionFailure = None.
Proof. reflexivity. Qed.

Theorem adoption_ignores_local : forall local other query,
  adopt local query = adopt other query.
Proof. reflexivity. Qed.

Theorem response_is_chain_value : forall local value request,
  -2147483648 <= value <= 2147483647 ->
  epoch_response (adopt local (Results [Some value])) request = Some value.
Proof. intros. unfold epoch_response, adopt. apply decode_valid. assumption. Qed.

Theorem request_modes_agree : forall adopted block_hash,
  epoch_response adopted Finalized = epoch_response adopted (Explicit block_hash).
Proof. reflexivity. Qed.

Theorem failed_query_has_no_response : forall local query request,
  decode query = None -> epoch_response (adopt local query) request = None.
Proof. intros. exact H. Qed.

Theorem approved_state_source : forall state approved_hash,
  snd (read_at state approved_hash) = decode (state approved_hash).
Proof. reflexivity. Qed.

Theorem read_preserves_state : forall state approved_hash,
  fst (read_at state approved_hash) = state.
Proof. reflexivity. Qed.

Theorem zero_preserved : forall local request,
  epoch_response (adopt local (Results [Some 0])) request = Some 0.
Proof. reflexivity. Qed.
