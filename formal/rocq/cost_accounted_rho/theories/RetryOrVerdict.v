(** * RetryOrVerdict: which errors make a node retry a protocol-6 block,
    and which errors become a verdict

    The model-first check of the step-5 round-2 corrections of the
    ca-canary merge of 2026-11-25 (DR-139; lane I, step5-design.md,
    "Round 2 arbitration", findings 1, 4, 6 and 7). It is the Rocq
    version of formal/tlaplus/cost_accounted_rho/RetryOrVerdict.tla.

    Note of the ca-canary merge of 2026-11-30 (DR-139; ruling 6 of the
    coordinator's rulings of 2026-11-30): the code has had no close draws
    since DR-139 item 20. The close checks each owner charge alone against
    the close hold of its owner and draws nothing ("The close is recorded,
    not charged": F:448, decision 119). No apply_close_draws remains in
    casper or rholang (test
    a_continuation_fired_in_the_close_charges_its_installer,
    casper/tests/v6/close_charge_spec.rs). This module keeps its claims as
    an over-approximation of the code. Its results hold for each shortfall
    [s] and for each pattern [close_faults] of store errors of the close,
    so they hold for each close of the code, applied or void
    (VoidReason::CloseFailed). The close draws and
    settle::apply_close_draws below describe the model only.

    Note of the ca-canary merge of 2026-12-01 (DR-139 item 15; arbitration
    ARB4, Q1, Q2 and Q4; lane K6): a citer can leave out the rows of the
    last native operations of a run that completed, and claim UserFailure.
    In replay, the first live operation without a row fails with Source
    (with Unavailable for a source that has other rows, and with Deferral
    for a deferral), and the record names no limit. In the code before the
    fix of ARB4 (C1), this error does not close the replay session: the
    session completes, the error makes the run a user failure, and the
    forged record is fixed with no evidence. The module did not show this,
    because it assumed that a mismatch closes the session. Now a changed
    trace has a differing row ([DifferingTrace]) or a left-out row
    ([LeftOutTrace]), and the rule [LeftOutKeepsSession] keeps the code
    before the fix. The premise of the replay rule below states the fix.
    [difference_accused] quantifies over every record, so it covers each
    set of the parts that a citer changes.

    One envelope runs in one ordered block. The deterministic execution
    of the block gives four parts: the outcome of the run, the trace of
    the run, the status of the close and the post-state root ([det]). A
    player (the citer) plays the block and publishes its record. Each
    replayer replays the cited record.

    The rules of the design:
    - Play (S5, "What Err means"): an error outside the evaluation
      returns Err, and the engine retries the block. A failed read of
      the pre-state funding (S3-U) is such a node-local fault: the
      binding defers it during the evaluation, and play then reverts to
      its soft checkpoint and returns Err. The evaluation records every
      failure that it reports as an outcome ([play_run]). For each native
      operation of a run, an honest play writes a row or records a limit,
      or it marks its recording invalid and publishes no record (the play
      premise): update_native_operations keeps the recording valid only
      for RecordingLimitExceeded (rholang native_runtime/operations.rs,
      :862-885), and the capture refuses an invalid recording
      (recording.rs:1107-1118 and operations.rs:765). So an honest record
      has the trace of its run ([attempt]).
    - Outcome (S5; meter::run_failure and meter::outcome): play and
      replay use the same two functions ([run_failure], [outcome]).
    - Replay (S6): replay does not refuse non-user failures. A trace
      mismatch (a differing, an extra or a left-out row) fails the
      completion check, so the replay is Differs. After a differing or
      an extra row, a recorded row stays available, and the check
      reports Incomplete. After a left-out row, a live operation has no
      row, and the record names no limit: the fix of ARB4 (C1) marks the
      replay, and the check reads the mark. Replay then compares the
      outcome, the close and the root ([replay]).
    - Engine (S6; engine.rs, tick): an availability error is a Fault
      ([is_availability]: BlockNotHeld, RootNotFound, and, since S3-U
      and arbitration R3-2, PreStateFundingRead: this node failed to read
      the funded bit of a compound vault at the block's pre-state). tick
      returns the error, and the wake loop retries. Every other error is
      Differs, and apply_replay reports InvalidRecord evidence ([tick]).
    - Close (S7b): a shortfall of a close draw is a traced CloseFailed,
      so the block is void. A store error of the draws is an untraced
      Err, and the engine retries the block ([play_close]).

    The module proves, with no axiom, one result for each invariant and
    temporal property of the TLA+ model:
    - [no_evidence_against_honest] and
      [honest_publication_replays_without_evidence]
      (NoEvidenceAgainstHonest), with [absence_retries],
      [pre_state_funding_read_is_availability] and
      [funding_read_error_retries] for the availability errors;
    - [difference_accused] (DifferenceAccused and ForgeryAccused);
    - [honest_record_deterministic] (HonestRecordDeterministic);
    - [retry_only_after_node_fault] (RetryOnlyAfterNodeFault);
    - [block_executes] and [block_executes_eventually] (BlockExecutes);
    - [honest_record_fixed] (HonestRecordFixed).
    It also proves the order of the outcome function for the failure
    classes of finding 4 ([platform_or_unclassified_gives_user_failure],
    [certificate_denial_gives_certificate_overrun],
    [lane_overrun_gives_certificate_overrun]).

    Seven proved negative controls refute seven wrong rules, one for each
    failing configuration of the TLA+ model:
    - [nc_availability_as_verdict_accuses_honest]
      (AvailabilityAsVerdict);
    - [nc_refuse_non_user_failure_rejects_honest_records]
      (RefuseNonUserFailure);
    - [nc_outcome_only_accepts_a_changed_trace]
      (OutcomeOnlyComparison);
    - [nc_evaluation_error_as_err_never_executes]
      (EvaluationErrorAsErr);
    - [nc_store_error_as_close_failed_accuses_honest]
      (StoreErrorAsCloseFailed);
    - [nc_funding_read_as_verdict_accuses_honest]
      (FundingReadAsVerdict);
    - [nc_left_out_keeps_session_fixes_a_forged_failure]
      (LeftOutKeepsSession).

    Outside the model, as in the TLA+ model: a node-local error in
    replay that is not an availability error (the design makes it
    Differs, as dev does); an error that the store raises inside the
    evaluation (the design records it as an outcome, as dev does); a
    changed trace on an envelope that did not run.

    Bound to (request R-3 of lane S5-C; the S3-U design, B3,
    s3u-design.md:99-104): casper/src/rust/errors.rs:69
    (CasperError::PreStateFundingRead) and :141-161 (is_availability),
    v6/backend.rs:75-80 (ReplayFailureV6::classify), v6/engine.rs:768-772
    (tick returns a Fault), v6/meter.rs:793-798 (check_pre_state_funding)
    and :980-987 (play reverts to its soft checkpoint and returns Err),
    and node/src/rust/web/shared_handlers.rs:548 (an internal error). A
    binding that S5-C part 3b adds (case-2 record C2-8): a read error of
    the close hold (CloseBudgets::hold, v6/meter.rs:1291-1303) goes to
    the same fault slot, so it joins this class: Err in play and a Fault
    in replay, never a reply.

    The replay of a left-out operation (ARB4, Q1 and Q4) is bound to
    rholang/src/rust/interpreter/accounting/, with trep for
    native_runtime/checked_operations/trace/replay: the None arms of
    unrecorded and unrecorded_deferral (trep/limit.rs:178-181 and
    :214-217), which set the flag unrecorded of ReplayInner
    (trep.rs:206-210); the two completion checks, check_complete
    (trep.rs:1103-1110, and :1497-1509 at the boundary), which read the
    flag and, when it is set, fail with the variant Unrecorded of
    NativeReplayError (trep.rs:96-100); and the session error
    (trep/session.rs:35-40), which classify_errors classes as Platform
    (economic_failure.rs:130-139). In the failing configuration
    LeftOutKeepsSession, the error only leaves the registration, and only
    a stall closes the session (trep/progress.rs:214-217 and :232-239);
    evaluation_failed then counts the error
    (casper/src/rust/v6/meter.rs:1921-1923). *)

From Stdlib Require Import Bool Arith Lia.

(** ** Runs, failure classes and outcomes *)

Inductive bound_source := SignedLimitSource | CertificateSource.

(** The class of the evaluation errors other than the denial and the
    exhaustion (classify_errors, economic_failure.rs). *)
Inductive error_class := NoError | UserError | PlatformError | UnclassifiedError.

(** The run of the envelope, as the deterministic evaluation of its term
    gives it: the inputs of meter::run_failure and meter::outcome
    (step-5 design, section 2). *)
Record run := {
  admitted : bool;
  denied : bool;
  source : bound_source;
  overrun : bool;
  exhausted : bool;
  errors : error_class;
  overdrawn : bool;
  merged : bool
}.

Inductive run_failure_class := Certificate | FiringExhausted | SignedLimit | User.

Inductive envelope_outcome :=
| NotRun
| CertificateOverrun
| FiringExhaustedOutcome
| Exhausted
| UserFailure
| Overdrawn
| Completed
| Conflicted.

Definition certificate_source (s : bound_source) : bool :=
  match s with
  | CertificateSource => true
  | SignedLimitSource => false
  end.

Definition reports_error (c : error_class) : bool :=
  match c with
  | NoError => false
  | _ => true
  end.

(** The evaluation of an admitted envelope reports an error: the denial,
    the exhaustion, or an error of another class. The meter finds a lane
    overrun after the run, so the evaluation does not report it. *)
Definition evaluation_failed (r : run) : bool :=
  admitted r && (denied r || exhausted r || reports_error (errors r)).

(** meter::run_failure, in the order of S5. *)
Definition run_failure (bound_denied : bool) (src : bound_source)
    (lane_overrun firing_exhausted failed : bool) : option run_failure_class :=
  if (bound_denied && certificate_source src) || lane_overrun then Some Certificate
  else if firing_exhausted then Some FiringExhausted
  else if bound_denied then Some SignedLimit
  else if failed then Some User
  else None.

(** meter::outcome, in the order of S5. *)
Definition outcome (is_admitted : bool) (failure : option run_failure_class)
    (is_overdrawn is_merged : bool) : envelope_outcome :=
  if negb is_admitted then NotRun
  else
    match failure with
    | Some Certificate => CertificateOverrun
    | Some FiringExhausted => FiringExhaustedOutcome
    | Some SignedLimit => Exhausted
    | Some User => UserFailure
    | None => if is_overdrawn then Overdrawn else if is_merged then Completed else Conflicted
    end.

Definition run_outcome (r : run) (failed : bool) : envelope_outcome :=
  outcome (admitted r)
    (run_failure (denied r) (source r) (overrun r) (exhausted r) failed)
    (overdrawn r) (merged r).

Definition det_outcome (r : run) : envelope_outcome := run_outcome r (evaluation_failed r).

(** ** The failure summary and the branch's refusal *)

(** EvaluationFailureSummary (economic_failure.rs). OutOfPhlogistons is
    Certificate; SignedLimitExhausted and FiringExhausted are User; a
    trace mismatch reaches the error list as an RSpaceError string, which
    classify_errors classes as Platform (economic_failure.rs:130-139).
    Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4,
    Q6). It was: "a trace mismatch reaches the error list as an
    RSpaceError string, so it is Unclassified." *)
Record summary := {
  user_bit : bool;
  platform_bit : bool;
  certificate_bit : bool;
  unclassified_bit : bool
}.

Definition is_user_error (c : error_class) : bool :=
  match c with UserError => true | _ => false end.

Definition is_platform_error (c : error_class) : bool :=
  match c with PlatformError => true | _ => false end.

Definition is_unclassified_error (c : error_class) : bool :=
  match c with UnclassifiedError => true | _ => false end.

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q6):
   a trace mismatch sets the platform bit, not the unclassified bit. Both
   are non-user bits, so no result changes. It was:
Definition summary_of (r : run) (trace_mismatch : bool) : summary := {|
  user_bit := admitted r
              && ((denied r && negb (certificate_source (source r)))
                  || exhausted r || is_user_error (errors r));
  platform_bit := admitted r && is_platform_error (errors r);
  certificate_bit := admitted r && denied r && certificate_source (source r);
  unclassified_bit := admitted r && (is_unclassified_error (errors r) || trace_mismatch)
|}.
*)
Definition summary_of (r : run) (trace_mismatch : bool) : summary := {|
  user_bit := admitted r
              && ((denied r && negb (certificate_source (source r)))
                  || exhausted r || is_user_error (errors r));
  platform_bit := admitted r && (is_platform_error (errors r) || trace_mismatch);
  certificate_bit := admitted r && denied r && certificate_source (source r);
  unclassified_bit := admitted r && is_unclassified_error (errors r)
|}.

(** The branch's test: only the User bit. *)
Definition permits_retained_charge (s : summary) : bool :=
  negb (platform_bit s || certificate_bit s || unclassified_bit s).

(** ** Records *)

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4):
   a changed trace has a differing (or an extra) row or a left-out row. It
   was:
Inductive trace := Evaluated | EmptyTrace | ForgedTrace.
*)
(** The trace of a record: the trace of an admitted run, the empty trace of
    an envelope that did not run, a trace with a differing or an extra row,
    or a trace that leaves out a row. *)
Inductive trace := Evaluated | EmptyTrace | DifferingTrace | LeftOutTrace.

Inductive close_status := Applied | Void.

Inductive root := RootOf (o : envelope_outcome) (c : close_status) | ForgedRoot.

Record entry := {
  rec_outcome : envelope_outcome;
  rec_trace : trace;
  rec_close : close_status;
  rec_root : root
}.

Definition entry_of (o : envelope_outcome) (t : trace) (c : close_status) : entry :=
  {| rec_outcome := o; rec_trace := t; rec_close := c; rec_root := RootOf o c |}.

Definition close_of (shortfall : bool) : close_status := if shortfall then Void else Applied.

Definition trace_of (r : run) : trace := if admitted r then Evaluated else EmptyTrace.

(** The deterministic execution of the block. *)
Definition det (r : run) (shortfall : bool) : entry :=
  entry_of (det_outcome r) (trace_of r) (close_of shortfall).

Definition envelope_outcome_eq_dec (x y : envelope_outcome) : {x = y} + {x <> y}.
Proof. decide equality. Defined.

Definition trace_eq_dec (x y : trace) : {x = y} + {x <> y}.
Proof. decide equality. Defined.

Definition close_status_eq_dec (x y : close_status) : {x = y} + {x <> y}.
Proof. decide equality. Defined.

Definition root_eq_dec (x y : root) : {x = y} + {x <> y}.
Proof.
  decide equality; first [apply close_status_eq_dec | apply envelope_outcome_eq_dec].
Defined.

Definition same_outcome (x y : envelope_outcome) : bool :=
  if envelope_outcome_eq_dec x y then true else false.

Definition same_trace (x y : trace) : bool := if trace_eq_dec x y then true else false.

Definition same_close (x y : close_status) : bool :=
  if close_status_eq_dec x y then true else false.

Definition same_root (x y : root) : bool := if root_eq_dec x y then true else false.

Lemma same_outcome_true : forall x y, same_outcome x y = true -> x = y.
Proof. intros x y H. unfold same_outcome in H. destruct (envelope_outcome_eq_dec x y); [assumption | discriminate]. Qed.

Lemma same_outcome_refl : forall x, same_outcome x x = true.
Proof. intros x. unfold same_outcome. destruct (envelope_outcome_eq_dec x x); [reflexivity | contradiction]. Qed.

Lemma same_trace_true : forall x y, same_trace x y = true -> x = y.
Proof. intros x y H. unfold same_trace in H. destruct (trace_eq_dec x y); [assumption | discriminate]. Qed.

Lemma same_trace_refl : forall x, same_trace x x = true.
Proof. intros x. unfold same_trace. destruct (trace_eq_dec x x); [reflexivity | contradiction]. Qed.

Lemma same_close_true : forall x y, same_close x y = true -> x = y.
Proof. intros x y H. unfold same_close in H. destruct (close_status_eq_dec x y); [assumption | discriminate]. Qed.

Lemma same_close_refl : forall x, same_close x x = true.
Proof. intros x. unfold same_close. destruct (close_status_eq_dec x x); [reflexivity | contradiction]. Qed.

Lemma same_root_true : forall x y, same_root x y = true -> x = y.
Proof. intros x y H. unfold same_root in H. destruct (root_eq_dec x y); [assumption | discriminate]. Qed.

Lemma same_root_refl : forall x, same_root x x = true.
Proof. intros x. unfold same_root. destruct (root_eq_dec x x); [reflexivity | contradiction]. Qed.

(** ** Replay (meter::replay, S6) *)

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4):
   the rule LeftOutKeepsSession is added. It was:
Inductive replay_rule := DesignReplay | RefuseNonUserFailure | OutcomeOnlyComparison.
*)
Inductive replay_rule :=
  DesignReplay | RefuseNonUserFailure | OutcomeOnlyComparison | LeftOutKeepsSession.

(** The replay follows the recorded trace. A trace mismatch (a differing,
    an extra or a left-out row) fails the completion check of the session
    ([checks_session]). The live operation that meets the mismatch also
    adds an error to the evaluation, which counts only when a rule skips
    the check. Changed by the ca-canary merge of 2026-12-01 (DR-139 item
    15; ARB4, Q4 and Q6). It was: "A mismatch closes the session and adds
    an error to the evaluation." *)
Definition mismatch (r : run) (e : entry) : bool :=
  admitted r && negb (same_trace (rec_trace e) (trace_of r)).

Definition replay_outcome (r : run) (e : entry) : envelope_outcome :=
  run_outcome r (evaluation_failed r || mismatch r e).

(** The rule RefuseNonUserFailure keeps the branch's refusal (replay.rs,
    "a non-user economic failure"). *)
Definition refused (rule : replay_rule) (r : run) (e : entry) : bool :=
  match rule with
  | RefuseNonUserFailure => negb (permits_retained_charge (summary_of r (mismatch r e)))
  | _ => false
  end.

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4):
   the check reads the recorded trace, for the rule LeftOutKeepsSession. It
   was:
(** The rule OutcomeOnlyComparison skips the completion check of the
    session. *)
Definition checks_session (rule : replay_rule) : bool :=
  match rule with
  | OutcomeOnlyComparison => false
  | _ => true
  end.
*)
(** The completion check of the session fails on a trace mismatch. The
    rule OutcomeOnlyComparison skips the check. The rule
    LeftOutKeepsSession is the code before the fix of ARB4 (C1): a live
    operation that the record leaves out fails with an error that does not
    close the session, so the check passes after a left-out row. *)
Definition checks_session (rule : replay_rule) (e : entry) : bool :=
  match rule with
  | OutcomeOnlyComparison => false
  | LeftOutKeepsSession =>
      match rec_trace e with
      | LeftOutTrace => false
      | _ => true
      end
  | _ => true
  end.

Inductive casper_error := BlockNotHeld | RootNotFound | PreStateFundingRead | ReplayMismatch.

(** CasperError::is_availability (errors.rs:141-161): the block or the
    state root is not on this node, or this node failed to read the
    funded bit of a compound vault at the block's pre-state
    (PreStateFundingRead, errors.rs:69; S3-U and arbitration R3-2). *)
Definition is_availability (e : casper_error) : bool :=
  match e with
  | BlockNotHeld | RootNotFound | PreStateFundingRead => true
  | ReplayMismatch => false
  end.

(** CasperError::is_availability before S3-U (dev 0380cbbd4; errors.rs:150-157,
    "It was"), with which the rule FundingReadAsVerdict classifies. *)
Definition is_availability_before_s3u (e : casper_error) : bool :=
  match e with
  | BlockNotHeld | RootNotFound => true
  | PreStateFundingRead | ReplayMismatch => false
  end.

(** What the replaying node holds, and whether its read of the pre-state
    funding succeeds. [FundingReadFails]: the node holds the data, but
    its read of the funded bit at the pre-state fails. *)
Inductive holding := HoldsData | LacksBlock | LacksRoot | FundingReadFails.

Inductive replay_result := Replayed (x : root) | Failed (e : casper_error).

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4):
   the completion check reads the record. It was:
      else if mismatch r e && checks_session rule then Failed ReplayMismatch
*)
Definition replay (rule : replay_rule) (h : holding) (r : run) (shortfall : bool)
    (e : entry) : replay_result :=
  match h with
  | LacksBlock => Failed BlockNotHeld
  | LacksRoot => Failed RootNotFound
  | FundingReadFails => Failed PreStateFundingRead
  | HoldsData =>
      if refused rule r e then Failed ReplayMismatch
      else if mismatch r e && checks_session rule e then Failed ReplayMismatch
      else if negb (same_outcome (replay_outcome r e) (rec_outcome e)) then Failed ReplayMismatch
      else if negb (same_close (close_of shortfall) (rec_close e)) then Failed ReplayMismatch
      else Replayed (RootOf (replay_outcome r e) (close_of shortfall))
  end.

(** ** The engine (engine.rs, tick; core.rs, apply_replay) *)

Inductive replay_failure := Fault (e : casper_error) | Differs (e : casper_error).

(** ReplayFailureV6::classify. *)
Definition classify (e : casper_error) : replay_failure :=
  if is_availability e then Fault e else Differs e.

(** ReplayFailureV6::classify with the set of is_availability before
    S3-U. *)
Definition classify_before_s3u (e : casper_error) : replay_failure :=
  if is_availability_before_s3u e then Fault e else Differs e.

(** TypedFaults is the rule of the design. AvailabilityAsVerdict is the
    engine today: every error goes to apply_replay. FundingReadAsVerdict
    classifies with the set of is_availability before S3-U, so a failed
    read of the pre-state funding goes to apply_replay. *)
Inductive engine_rule := TypedFaults | AvailabilityAsVerdict | FundingReadAsVerdict.

Inductive tick_effect := Retry | Fix | Evidence.

(** apply_replay: fix the record when the replayed root is the recorded
    root; otherwise report InvalidRecord evidence against the citer. *)
Definition apply_replay (replayed : option root) (e : entry) : tick_effect :=
  match replayed with
  | Some x => if same_root x (rec_root e) then Fix else Evidence
  | None => Evidence
  end.

Definition tick (rule : engine_rule) (res : replay_result) (e : entry) : tick_effect :=
  match res with
  | Replayed x => apply_replay (Some x) e
  | Failed err =>
      match rule, classify err, classify_before_s3u err with
      | TypedFaults, Fault _, _ => Retry
      | FundingReadAsVerdict, _, Fault _ => Retry
      | _, _, _ => apply_replay None e
      end
  end.

(** ** Play (meter::play, S5) and the close (S7b) *)

(** RecordEvaluationFailures is the rule of the design.
    EvaluationErrorAsErr returns Err for a term-caused evaluation
    error. *)
Inductive play_rule := RecordEvaluationFailures | EvaluationErrorAsErr.

Inductive run_attempt := RunErr | RunRecorded (o : envelope_outcome).

(** One attempt of the run. [node_fault] is an error outside the
    evaluation: runtime setup, or a read of this node's state. *)
Definition play_run (rule : play_rule) (node_fault : bool) (r : run) : run_attempt :=
  if node_fault then RunErr
  else
    match rule with
    | RecordEvaluationFailures => RunRecorded (det_outcome r)
    | EvaluationErrorAsErr =>
        if evaluation_failed r then RunErr else RunRecorded (det_outcome r)
    end.

(** UntracedStoreError is the rule of the design. StoreErrorAsCloseFailed
    traces a store error of the close draws as CloseFailed. *)
Inductive close_rule := UntracedStoreError | StoreErrorAsCloseFailed.

Inductive close_attempt := CloseErr | ClosePublished (c : close_status).

(** settle::apply_close_draws inside eval_system_deploy. *)
Definition play_close (rule : close_rule) (store_error shortfall : bool) : close_attempt :=
  if store_error then
    match rule with
    | UntracedStoreError => CloseErr
    | StoreErrorAsCloseFailed => ClosePublished Void
    end
  else ClosePublished (close_of shortfall).

(** Attempt [k] of the player: [run_faults k] and [close_faults k] are
    its node-local faults. An Err makes the engine retry the block from
    its start, so each attempt runs the block again. *)
Definition attempt (prule : play_rule) (crule : close_rule)
    (run_faults close_faults : nat -> bool) (r : run) (shortfall : bool) (k : nat)
    : option entry :=
  match play_run prule (run_faults k) r with
  | RunErr => None
  | RunRecorded o =>
      match play_close crule (close_faults k) shortfall with
      | CloseErr => None
      | ClosePublished c => Some (entry_of o (trace_of r) c)
      end
  end.

(** ** Item 2: the shared outcome function *)

Lemma det_mismatch_false : forall r s, mismatch r (det r s) = false.
Proof.
  intros r s. unfold mismatch, det, entry_of. cbn [rec_trace].
  rewrite same_trace_refl. apply andb_false_r.
Qed.

Theorem play_and_replay_share_the_outcome :
  forall r s, replay_outcome r (det r s) = rec_outcome (det r s).
Proof.
  intros r s. unfold replay_outcome. rewrite det_mismatch_false, orb_false_r.
  reflexivity.
Qed.

Theorem platform_or_unclassified_gives_user_failure :
  forall r,
    admitted r = true -> denied r = false -> overrun r = false -> exhausted r = false ->
    (errors r = PlatformError \/ errors r = UnclassifiedError) ->
    det_outcome r = UserFailure.
Proof.
  intros r Ha Hd Ho He Hc.
  unfold det_outcome, run_outcome, evaluation_failed, run_failure, outcome.
  rewrite Ha, Hd, Ho, He.
  destruct Hc as [Hc | Hc]; rewrite Hc; reflexivity.
Qed.

Theorem certificate_denial_gives_certificate_overrun :
  forall r,
    admitted r = true -> denied r = true -> source r = CertificateSource ->
    det_outcome r = CertificateOverrun.
Proof.
  intros r Ha Hd Hs.
  unfold det_outcome, run_outcome, run_failure, outcome.
  rewrite Ha, Hd, Hs. reflexivity.
Qed.

Theorem lane_overrun_gives_certificate_overrun :
  forall r, admitted r = true -> overrun r = true -> det_outcome r = CertificateOverrun.
Proof.
  intros r Ha Ho.
  unfold det_outcome, run_outcome, run_failure, outcome.
  rewrite Ha, Ho, orb_true_r. reflexivity.
Qed.

(** ** Item 1: the replay verdict *)

Theorem honest_replay_returns_the_root :
  forall r s, replay DesignReplay HoldsData r s (det r s) = Replayed (rec_root (det r s)).
Proof.
  intros r s.
  pose proof (play_and_replay_share_the_outcome r s) as Hshare.
  unfold replay. cbn [refused checks_session].
  rewrite det_mismatch_false. cbn [andb].
  rewrite Hshare, same_outcome_refl. cbn [negb].
  unfold det, entry_of. cbn [rec_close rec_outcome rec_root].
  rewrite same_close_refl. reflexivity.
Qed.

Theorem honest_record_fixed :
  forall r s, tick TypedFaults (replay DesignReplay HoldsData r s (det r s)) (det r s) = Fix.
Proof.
  intros r s. rewrite honest_replay_returns_the_root.
  unfold tick, apply_replay. rewrite same_root_refl. reflexivity.
Qed.

(** A replayer that lacks the block or the root, or whose read of the
    pre-state funding fails, retries with no evidence. *)
Theorem absence_retries :
  forall rule h r s e,
    h <> HoldsData -> tick TypedFaults (replay rule h r s e) e = Retry.
Proof.
  intros rule h r s e Hh. destruct h; [contradiction | reflexivity | reflexivity | reflexivity].
Qed.

(** The failed read of the pre-state funding is an availability error, so
    ReplayFailureV6::classify makes it a Fault (errors.rs:161;
    backend.rs:75-80). *)
Theorem pre_state_funding_read_is_availability :
  is_availability PreStateFundingRead = true /\
  classify PreStateFundingRead = Fault PreStateFundingRead.
Proof. split; reflexivity. Qed.

(** A replayer whose read of the pre-state funding fails retries with no
    evidence, whatever the record (S3-U, B3; arbitration R3-2). *)
Theorem funding_read_error_retries :
  forall rule r s e, tick TypedFaults (replay rule FundingReadFails r s e) e = Retry.
Proof. intros rule r s e. apply absence_retries. discriminate. Qed.

Theorem no_evidence_against_honest :
  forall h r s, tick TypedFaults (replay DesignReplay h r s (det r s)) (det r s) <> Evidence.
Proof.
  intros h r s. destruct h.
  - rewrite honest_record_fixed. discriminate.
  - rewrite absence_retries by discriminate. discriminate.
  - rewrite absence_retries by discriminate. discriminate.
  - rewrite absence_retries by discriminate. discriminate.
Qed.

Theorem difference_accused :
  forall r s e,
    e <> det r s ->
    (admitted r = false -> rec_trace e = trace_of r) ->
    tick TypedFaults (replay DesignReplay HoldsData r s e) e = Evidence.
Proof.
  intros r s e Hne Htrace.
  unfold replay. cbn [refused checks_session].
  destruct (mismatch r e) eqn:Hm; [reflexivity |].
  cbn [andb].
  assert (Ht : rec_trace e = trace_of r).
  { unfold mismatch in Hm. destruct (admitted r) eqn:Ha.
    - cbn [andb] in Hm. apply negb_false_iff, same_trace_true in Hm. exact Hm.
    - apply Htrace. reflexivity. }
  assert (Hro : replay_outcome r e = det_outcome r).
  { unfold replay_outcome, det_outcome. rewrite Hm, orb_false_r. reflexivity. }
  rewrite Hro.
  destruct (same_outcome (det_outcome r) (rec_outcome e)) eqn:Ho; [| reflexivity].
  cbn [negb].
  destruct (same_close (close_of s) (rec_close e)) eqn:Hc; [| reflexivity].
  cbn [negb]. unfold tick, apply_replay.
  destruct (same_root (RootOf (det_outcome r) (close_of s)) (rec_root e)) eqn:Hr;
    [| reflexivity].
  exfalso. apply Hne.
  apply same_outcome_true in Ho. apply same_close_true in Hc. apply same_root_true in Hr.
  destruct e as [eo et ec er]. cbn [rec_outcome rec_trace rec_close rec_root] in *.
  subst eo et ec er. reflexivity.
Qed.

(** ** Items 3 and 4: play, the close and the publication *)

Theorem retry_only_after_node_fault :
  forall run_faults close_faults r s k,
    attempt RecordEvaluationFailures UntracedStoreError run_faults close_faults r s k = None ->
    run_faults k = true \/ close_faults k = true.
Proof.
  intros run_faults close_faults r s k H.
  unfold attempt, play_run, play_close in H.
  destruct (run_faults k); [left; reflexivity |].
  destruct (close_faults k); [right; reflexivity | discriminate].
Qed.

Theorem honest_record_deterministic :
  forall run_faults close_faults r s k e,
    attempt RecordEvaluationFailures UntracedStoreError run_faults close_faults r s k = Some e ->
    e = det r s.
Proof.
  intros run_faults close_faults r s k e H.
  unfold attempt, play_run, play_close in H.
  destruct (run_faults k); [discriminate |].
  destruct (close_faults k); [discriminate |].
  injection H as H. subst e. reflexivity.
Qed.

Theorem block_executes :
  forall run_faults close_faults r s k,
    run_faults k = false -> close_faults k = false ->
    attempt RecordEvaluationFailures UntracedStoreError run_faults close_faults r s k
    = Some (det r s).
Proof.
  intros run_faults close_faults r s k Hr Hc.
  unfold attempt, play_run, play_close. rewrite Hr, Hc. reflexivity.
Qed.

(** When the node-local faults stop, the block executes. *)
Corollary block_executes_eventually :
  forall run_faults close_faults r s,
    (exists k, run_faults k = false /\ close_faults k = false) ->
    exists k,
      attempt RecordEvaluationFailures UntracedStoreError run_faults close_faults r s k
      = Some (det r s).
Proof.
  intros run_faults close_faults r s [k [Hr Hc]].
  exists k. apply block_executes; assumption.
Qed.

Theorem honest_publication_replays_without_evidence :
  forall run_faults close_faults r s k e h,
    attempt RecordEvaluationFailures UntracedStoreError run_faults close_faults r s k = Some e ->
    tick TypedFaults (replay DesignReplay h r s e) e <> Evidence.
Proof.
  intros run_faults close_faults r s k e h H.
  apply honest_record_deterministic in H. subst e.
  apply no_evidence_against_honest.
Qed.

(** A traced CloseFailed record (a shortfall) replays and is fixed. *)
Corollary shortfall_void_is_fixed :
  forall r, tick TypedFaults (replay DesignReplay HoldsData r true (det r true)) (det r true) = Fix.
Proof. intros r. apply honest_record_fixed. Qed.

(** ** Negative controls *)

Definition platform_run : run := {|
  admitted := true; denied := false; source := SignedLimitSource; overrun := false;
  exhausted := false; errors := PlatformError; overdrawn := false; merged := true
|}.

Definition unclassified_run : run := {|
  admitted := true; denied := false; source := SignedLimitSource; overrun := false;
  exhausted := false; errors := UnclassifiedError; overdrawn := false; merged := true
|}.

Definition certificate_denial_run : run := {|
  admitted := true; denied := true; source := CertificateSource; overrun := false;
  exhausted := false; errors := NoError; overdrawn := false; merged := true
|}.

Definition user_error_run : run := {|
  admitted := true; denied := false; source := SignedLimitSource; overrun := false;
  exhausted := false; errors := UserError; overdrawn := false; merged := true
|}.

Definition completed_run : run := {|
  admitted := true; denied := false; source := SignedLimitSource; overrun := false;
  exhausted := false; errors := NoError; overdrawn := false; merged := true
|}.

(** AvailabilityAsVerdict: a replayer that lacks the pre-state root
    reports evidence against an honest citer. *)
Theorem nc_availability_as_verdict_accuses_honest :
  tick AvailabilityAsVerdict
    (replay DesignReplay LacksRoot completed_run false (det completed_run false))
    (det completed_run false) = Evidence.
Proof. vm_compute. reflexivity. Qed.

(** RefuseNonUserFailure: replay rejects the honest records of a Platform
    failure and of an Unclassified failure (both UserFailure) and of a
    denial under the Certificate source (CertificateOverrun). *)
Theorem nc_refuse_non_user_failure_rejects_honest_records :
  det_outcome platform_run = UserFailure /\
  tick TypedFaults
    (replay RefuseNonUserFailure HoldsData platform_run false (det platform_run false))
    (det platform_run false) = Evidence /\
  det_outcome unclassified_run = UserFailure /\
  tick TypedFaults
    (replay RefuseNonUserFailure HoldsData unclassified_run false (det unclassified_run false))
    (det unclassified_run false) = Evidence /\
  det_outcome certificate_denial_run = CertificateOverrun /\
  tick TypedFaults
    (replay RefuseNonUserFailure HoldsData certificate_denial_run false
       (det certificate_denial_run false))
    (det certificate_denial_run false) = Evidence.
Proof. vm_compute. repeat split. Qed.

(** OutcomeOnlyComparison: a record whose trace differs, with the outcome
    UserFailure that the replay also computes, is fixed. *)
(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4):
   the changed trace has a differing row. It was:
Definition changed_trace_record : entry :=
  {| rec_outcome := UserFailure; rec_trace := ForgedTrace; rec_close := Applied;
     rec_root := RootOf UserFailure Applied |}.
*)
Definition changed_trace_record : entry :=
  {| rec_outcome := UserFailure; rec_trace := DifferingTrace; rec_close := Applied;
     rec_root := RootOf UserFailure Applied |}.

Theorem nc_outcome_only_accepts_a_changed_trace :
  changed_trace_record <> det user_error_run false /\
  tick TypedFaults
    (replay OutcomeOnlyComparison HoldsData user_error_run false changed_trace_record)
    changed_trace_record = Fix.
Proof.
  split.
  - vm_compute. discriminate.
  - vm_compute. reflexivity.
Qed.

(** EvaluationErrorAsErr: for a term with a User error, every attempt of
    every node returns Err, whatever its node-local faults, so the block
    never executes. *)
Theorem nc_evaluation_error_as_err_never_executes :
  evaluation_failed user_error_run = true /\
  forall crule run_faults close_faults s k,
    attempt EvaluationErrorAsErr crule run_faults close_faults user_error_run s k = None.
Proof.
  split; [reflexivity |].
  intros crule run_faults close_faults s k.
  unfold attempt, play_run. destruct (run_faults k); reflexivity.
Qed.

(** StoreErrorAsCloseFailed: an honest node meets a store error of the
    close draws at its first attempt and publishes a void record; a
    replayer that holds the data reports evidence against it. *)
Theorem nc_store_error_as_close_failed_accuses_honest :
  attempt RecordEvaluationFailures StoreErrorAsCloseFailed (fun _ => false) (fun _ => true)
    completed_run false 0
  = Some (entry_of Completed Evaluated Void) /\
  entry_of Completed Evaluated Void <> det completed_run false /\
  tick TypedFaults
    (replay DesignReplay HoldsData completed_run false (entry_of Completed Evaluated Void))
    (entry_of Completed Evaluated Void) = Evidence.
Proof.
  split; [vm_compute; reflexivity |].
  split; [vm_compute; discriminate | vm_compute; reflexivity].
Qed.

(** FundingReadAsVerdict: a replayer whose read of the pre-state funding
    fails reports evidence against an honest citer, while an absence
    still retries: the rule differs from the design only in the funding
    read (request R-3). *)
Theorem nc_funding_read_as_verdict_accuses_honest :
  tick FundingReadAsVerdict
    (replay DesignReplay FundingReadFails completed_run false (det completed_run false))
    (det completed_run false) = Evidence /\
  tick FundingReadAsVerdict
    (replay DesignReplay LacksRoot completed_run false (det completed_run false))
    (det completed_run false) = Retry.
Proof. vm_compute. split; reflexivity. Qed.

(** LeftOutKeepsSession (the code before the fix of ARB4, C1; DR-139 item
    15): a citer leaves out a row of a run that completed and claims
    UserFailure, with the root of that outcome. Replay meets the live
    operation without a row, the error makes the run a user failure, and
    the session completes, so the forged record is fixed. Under the rule
    of the design, the completion check fails, and the replayer reports
    evidence. *)
Definition left_out_failure_record : entry :=
  {| rec_outcome := UserFailure; rec_trace := LeftOutTrace; rec_close := Applied;
     rec_root := RootOf UserFailure Applied |}.

Theorem nc_left_out_keeps_session_fixes_a_forged_failure :
  det_outcome completed_run = Completed /\
  left_out_failure_record <> det completed_run false /\
  tick TypedFaults
    (replay LeftOutKeepsSession HoldsData completed_run false left_out_failure_record)
    left_out_failure_record = Fix /\
  tick TypedFaults
    (replay DesignReplay HoldsData completed_run false left_out_failure_record)
    left_out_failure_record = Evidence.
Proof.
  split; [reflexivity |].
  split; [vm_compute; discriminate |].
  split; vm_compute; reflexivity.
Qed.
