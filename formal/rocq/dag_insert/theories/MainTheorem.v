From Stdlib Require Import Arith.PeanoNat Bool.Bool Lists.List ZArith.BinInt Lia.
From DagInsert Require Import KeyedRows.
Import ListNotations.

Definition contents {A} (row : option (list A)) : list A :=
  match row with Some value => value | None => [] end.

Definition append_new {A} (same : A -> A -> bool) (entry : A)
    (row : option (list A)) : option (list A) :=
  if existsb (same entry) (contents row)
  then None
  else Some (contents row ++ [entry]).

Record carrier := Carrier { carrier_hash : nat; carrier_height : Z }.
Record seed_carrier := SeedCarrier { seed_block : carrier; seed_signature : nat }.

Definition same_carrier (left right : carrier) : bool :=
  Nat.eqb (carrier_hash left) (carrier_hash right).

Definition same_seed_carrier (left right : seed_carrier) : bool :=
  same_carrier (seed_block left) (seed_block right) &&
  Nat.eqb (seed_signature left) (seed_signature right).

Definition edit_signature (_ : nat) := append_new same_carrier.
Definition edit_seed (_ : nat) := append_new same_seed_carrier.

Inductive kind := Included (failed : bool) | Rejected (duplicate : bool).

Definition same_kind (left right : kind) : bool :=
  match left, right with
  | Included _, Included _ | Rejected _, Rejected _ => true
  | _, _ => false
  end.

Record event := Event { event_block : carrier; event_kind : kind }.
Record lifecycle_row := LifecycleRow {
  row_start : option Z;
  row_events : list event
}.

Definition same_event (left right : event) : bool :=
  same_carrier (event_block left) (event_block right) &&
  same_kind (event_kind left) (event_kind right).

Definition edit_lifecycle (terminal : nat -> bool) (signature : nat)
    (item : option Z * event) (previous : option lifecycle_row) : option lifecycle_row :=
  let '(start, entry) := item in
  let row := match previous with Some value => value | None => LifecycleRow None [] end in
  if terminal signature then None
  else
    match append_new same_event entry (Some (row_events row)) with
    | None => None
    | Some events =>
        Some (LifecycleRow (match row_start row with Some h => Some h | None => start end)
          events)
    end.

Record deploy := Deploy {
  deploy_signature : nat;
  deploy_seed : nat;
  deploy_start : Z;
  deploy_failed : bool
}.

Record block := Block {
  block_position : carrier;
  block_deploys : list deploy;
  block_rejections : list (nat * bool);
  defer_events : bool
}.

Definition signature_items (b : block) : list (nat * carrier) :=
  map (fun d => (deploy_signature d, block_position b)) (block_deploys b).

Definition seed_items (b : block) : list (nat * seed_carrier) :=
  map (fun d => (deploy_seed d, SeedCarrier (block_position b) (deploy_signature d)))
    (block_deploys b).

Definition lifecycle_items (b : block) : list (nat * (option Z * event)) :=
  if defer_events b then [] else
    map (fun d => (deploy_signature d,
      (Some (deploy_start d), Event (block_position b) (Included (deploy_failed d)))))
      (block_deploys b) ++
    map (fun '(sig, duplicate) =>
      (sig, (None, Event (block_position b) (Rejected duplicate))))
      (block_rejections b).

Record tables := Tables {
  signatures : rows (list carrier);
  seeds : rows (list seed_carrier);
  lifecycle : rows lifecycle_row
}.

Definition tables_agree (left right : tables) : Prop :=
  (forall key, signatures left key = signatures right key) /\
  (forall key, seeds left key = seeds right key) /\
  (forall key, lifecycle left key = lifecycle right key).

Definition write_batch (terminal : nat -> bool) (db : tables) (b : block) : tables :=
  Tables
    (batch edit_signature (signatures db) (signature_items b))
    (batch edit_seed (seeds db) (seed_items b))
    (batch (edit_lifecycle terminal) (lifecycle db) (lifecycle_items b)).

Definition write_sequential (terminal : nat -> bool) (db : tables) (b : block) : tables :=
  Tables
    (reference edit_signature (signatures db) (signature_items b))
    (reference edit_seed (seeds db) (seed_items b))
    (reference (edit_lifecycle terminal) (lifecycle db) (lifecycle_items b)).

Theorem dag_insert_batch_rows_equivalent :
  forall terminal db sequential b,
    tables_agree db sequential ->
    tables_agree (write_batch terminal db b) (write_sequential terminal sequential b).
Proof.
  intros terminal db sequential b [Hsig [Hseed Hevent]].
  repeat split; cbn; apply batch_matches_reference; assumption.
Qed.

Definition batch_count (keys : list nat) : nat :=
  match keys with [] => 0 | _ :: _ => 1 end.

Theorem dag_insert_one_write_per_table :
  forall terminal db b,
    let sigs := dirty_keys edit_signature (signatures db) (signature_items b) in
    let names := dirty_keys edit_seed (seeds db) (seed_items b) in
    let events := dirty_keys (edit_lifecycle terminal) (lifecycle db) (lifecycle_items b) in
    (NoDup sigs /\ batch_count sigs <= 1) /\
    (NoDup names /\ batch_count names <= 1) /\
    (NoDup events /\ batch_count events <= 1).
Proof.
  intros terminal db b. cbn zeta.
  assert (Hcount : forall keys, batch_count keys <= 1).
  { intros [|key keys]; cbn; lia. }
  repeat split; try apply Hcount; apply (proj1 (dirty_rows_once _ _ _)).
Qed.

Record snapshot := Snapshot { published : list block; stored : tables }.

Definition block_hash (b : block) : nat := carrier_hash (block_position b).

Definition already_published (b : block) (s : snapshot) : bool :=
  existsb (fun entry => Nat.eqb (block_hash b) (block_hash entry)) (published s).

Record attempt := Attempt {
  incoming : block;
  terminal_sigs : nat -> bool;
  commits : bool
}.

Definition prepare (op : attempt) (s : snapshot) : option snapshot :=
  let b := incoming op in
  if already_published b s then None
  else Some (Snapshot (b :: published s) (write_batch (terminal_sigs op) (stored s) b)).

Definition atomic_publish (op : attempt) (s : snapshot) : snapshot * nat :=
  match prepare op s, commits op with
  | Some next, true => (next, 1)
  | _, _ => (s, 0)
  end.

Definition sequential_publish (op : attempt) (s : snapshot) : snapshot :=
  let b := incoming op in
  if already_published b s then s
  else if commits op
       then Snapshot (b :: published s) (write_sequential (terminal_sigs op) (stored s) b)
       else s.

Definition snapshots_agree (left right : snapshot) : Prop :=
  published left = published right /\ tables_agree (stored left) (stored right).

Theorem dag_insert_one_commit_or_no_change :
  forall op s,
    atomic_publish op s =
    if already_published (incoming op) s || negb (commits op) then (s, 0)
    else (Snapshot (incoming op :: published s)
      (write_batch (terminal_sigs op) (stored s) (incoming op)), 1).
Proof.
  intros. unfold atomic_publish, prepare.
  destruct (already_published (incoming op) s), (commits op); reflexivity.
Qed.

Lemma publish_preserves_agreement :
  forall op left right,
    snapshots_agree left right ->
    snapshots_agree (fst (atomic_publish op left)) (sequential_publish op right).
Proof.
  intros op left right [Hblocks Hrows].
  rewrite dag_insert_one_commit_or_no_change.
  unfold sequential_publish, already_published. rewrite Hblocks.
  destruct (existsb _ (published right)), (commits op); cbn; try (split; assumption).
  split; cbn; [reflexivity|now apply dag_insert_batch_rows_equivalent].
Qed.

Theorem dag_insert_history_equivalent :
  forall ops left right,
    snapshots_agree left right ->
    snapshots_agree
      (fold_left (fun s op => fst (atomic_publish op s)) ops left)
      (fold_left (fun s op => sequential_publish op s) ops right).
Proof.
  induction ops as [|op ops IH]; intros; cbn; auto using publish_preserves_agreement.
Qed.

Inductive separate_stage :=
| BeforeRows
| SeedRowsWritten
| SignatureRowsWritten
| LifecycleRowsWritten
| DagPublished.

Definition separate_snapshot (stage : separate_stage) (op : attempt) (s : snapshot)
    : snapshot :=
  let b := incoming op in
  let db := stored s in
  let next := write_batch (terminal_sigs op) db b in
  if already_published b s then s else
    match stage with
    | BeforeRows => s
    | SeedRowsWritten =>
        Snapshot (published s) (Tables (signatures db) (seeds next) (lifecycle db))
    | SignatureRowsWritten =>
        Snapshot (published s) (Tables (signatures next) (seeds next) (lifecycle db))
    | LifecycleRowsWritten => Snapshot (published s) next
    | DagPublished => Snapshot (b :: published s) next
    end.

Theorem dag_insert_separate_publication_order :
  forall op s stage,
    (stage <> DagPublished ->
      published (separate_snapshot stage op s) = published s) /\
    (already_published (incoming op) s = false ->
      separate_snapshot DagPublished op s =
        Snapshot (incoming op :: published s)
          (stored (separate_snapshot LifecycleRowsWritten op s))).
Proof.
  intros op s stage. unfold separate_snapshot. split.
  - intros Hstage. destruct (already_published _ _), stage; cbn; congruence.
  - intros Hnew. now rewrite Hnew.
Qed.

Definition has_carrier (db : rows (list carrier)) (sig hash : nat) : Prop :=
  In hash (map carrier_hash (contents (db sig))).

Lemma signature_step_membership :
  forall db item sig hash,
    has_carrier (reference_step edit_signature db item) sig hash <->
    has_carrier db sig hash \/ (sig = fst item /\ hash = carrier_hash (snd item)).
Proof.
  intros db [key entry] sig hash.
  unfold has_carrier, reference_step, edit_signature, append_new.
  cbn [fst snd].
  destruct (existsb (same_carrier entry) (contents (db key))) eqn:Hfound.
  - split; [now left|intros [H|[-> ->]]; [exact H|]].
    apply existsb_exists in Hfound as [other [Hin Hhash]].
    apply in_map_iff. exists other. split; [symmetry; now apply Nat.eqb_eq|exact Hin].
  - unfold put. destruct (Nat.eqb sig key) eqn:Hkey.
    + apply Nat.eqb_eq in Hkey. subst key. cbn [contents].
      rewrite map_app, in_app_iff. cbn. intuition congruence.
    + apply Nat.eqb_neq in Hkey. intuition.
Qed.

Lemma signature_reference_membership :
  forall items db sig hash,
    has_carrier (reference edit_signature db items) sig hash <->
    has_carrier db sig hash \/
    exists entry, In (sig, entry) items /\ hash = carrier_hash entry.
Proof.
  unfold reference. induction items as [|[key entry] items IH]; intros db sig hash.
  - cbn. split; [auto|intros [H|[other [Hnone _]]]; [exact H|contradiction]].
  - cbn [fold_left]. rewrite IH, signature_step_membership. cbn.
    firstorder congruence.
Qed.

Lemma signature_batch_membership :
  forall terminal db b sig hash,
    has_carrier (signatures (write_batch terminal db b)) sig hash <->
    has_carrier (signatures db) sig hash \/
    exists entry, In (sig, entry) (signature_items b) /\ hash = carrier_hash entry.
Proof.
  intros. unfold has_carrier at 1. cbn [write_batch signatures].
  rewrite batch_matches_reference with (sequential := signatures db) by reflexivity.
  apply signature_reference_membership.
Qed.

Definition complete_carriers (s : snapshot) : Prop :=
  forall b d,
    In b (published s) -> In d (block_deploys b) ->
    has_carrier (signatures (stored s)) (deploy_signature d) (block_hash b).

Lemma publish_preserves_carriers :
  forall op s, complete_carriers s -> complete_carriers (fst (atomic_publish op s)).
Proof.
  intros op s H. rewrite dag_insert_one_commit_or_no_change.
  destruct (_ || _); [exact H|].
  intros b d Hin Hd. cbn in Hin.
  cbn [fst stored]. apply signature_batch_membership.
  destruct Hin as [<-|Hin].
  - right. exists (block_position (incoming op)). split; [|reflexivity].
    unfold signature_items. apply in_map_iff. eauto.
  - left. now apply H.
Qed.

Theorem dag_insert_history_carriers_complete :
  forall ops s, complete_carriers s ->
    complete_carriers (fold_left (fun state op => fst (atomic_publish op state)) ops s).
Proof.
  induction ops as [|op ops IH]; intros; cbn; auto using publish_preserves_carriers.
Qed.

Lemma signature_step_unique :
  forall db item sig,
    NoDup (map carrier_hash (contents (db sig))) ->
    NoDup (map carrier_hash (contents (reference_step edit_signature db item sig))).
Proof.
  intros db [key entry] sig H.
  unfold reference_step, edit_signature, append_new.
  destruct (existsb (same_carrier entry) (contents (db key))) eqn:Hfound; [exact H|].
  unfold put. destruct (Nat.eqb sig key) eqn:Hkey; [|exact H].
  apply Nat.eqb_eq in Hkey. subst key. cbn [contents]. rewrite map_app.
  apply NoDup_app; repeat split; auto.
  - constructor; [easy|constructor].
  - intros hash Hhash [<-|Hempty]; [|contradiction].
    apply in_map_iff in Hhash as [other [Hhash Hin]].
    assert (existsb (same_carrier entry) (contents (db sig)) = true) as Htrue.
    { apply existsb_exists. exists other. split; [exact Hin|].
      apply Nat.eqb_eq. symmetry. exact Hhash. }
    congruence.
Qed.

Lemma signature_reference_unique :
  forall items db sig,
    NoDup (map carrier_hash (contents (db sig))) ->
    NoDup (map carrier_hash (contents (reference edit_signature db items sig))).
Proof.
  unfold reference. induction items as [|item items IH]; intros; cbn;
    auto using signature_step_unique.
Qed.

Definition unique_carriers (s : snapshot) : Prop :=
  forall sig, NoDup (map carrier_hash (contents (signatures (stored s) sig))).

Lemma publish_preserves_unique :
  forall op s, unique_carriers s -> unique_carriers (fst (atomic_publish op s)).
Proof.
  intros op s H. rewrite dag_insert_one_commit_or_no_change.
  destruct (_ || _); [exact H|].
  intros sig. cbn [fst stored write_batch signatures].
  rewrite batch_matches_reference with (sequential := signatures (stored s)) by reflexivity.
  now apply signature_reference_unique.
Qed.

Theorem dag_insert_history_carriers_unique :
  forall ops s, unique_carriers s ->
    unique_carriers (fold_left (fun state op => fst (atomic_publish op state)) ops s).
Proof.
  induction ops as [|op ops IH]; intros; cbn; auto using publish_preserves_unique.
Qed.

Definition no_orphan_carriers (s : snapshot) : Prop :=
  forall sig hash,
    has_carrier (signatures (stored s)) sig hash ->
    exists b, In b (published s) /\ block_hash b = hash.

Lemma publish_preserves_no_orphans :
  forall op s, no_orphan_carriers s -> no_orphan_carriers (fst (atomic_publish op s)).
Proof.
  intros op s H. rewrite dag_insert_one_commit_or_no_change.
  destruct (_ || _); [exact H|].
  intros sig hash Hin. cbn [fst stored] in Hin.
  apply signature_batch_membership in Hin as [Hexisting|[entry [Hentry Hhash]]].
  - apply H in Hexisting as [b [Hpublished Heq]].
    exists b. split; [now right|exact Heq].
  - unfold signature_items in Hentry.
    apply in_map_iff in Hentry as [d [Heq Hd]]. injection Heq as _ Hentry.
    exists (incoming op). split; [now left|].
    unfold block_hash. now rewrite Hentry, Hhash.
Qed.

Theorem dag_insert_history_no_orphans :
  forall ops s, no_orphan_carriers s ->
    no_orphan_carriers (fold_left (fun state op => fst (atomic_publish op state)) ops s).
Proof.
  induction ops as [|op ops IH]; intros; cbn; auto using publish_preserves_no_orphans.
Qed.
