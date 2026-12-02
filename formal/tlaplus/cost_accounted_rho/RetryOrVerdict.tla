--------------------------- MODULE RetryOrVerdict ---------------------------
(***************************************************************************)
(* Which errors make a node retry a protocol-6 block, and which errors     *)
(* become a verdict. This is the model-first check of the step-5 round-2   *)
(* corrections of the ca-canary merge of 2026-11-25 (DR-139; lane I,       *)
(* step5-design.md, "Round 2 arbitration", findings 1, 4, 6 and 7).        *)
(*                                                                         *)
(* Note of the ca-canary merge of 2026-11-30 (DR-139; ruling 6 of the      *)
(* coordinator's rulings of 2026-11-30): the code has had no close draws   *)
(* since DR-139 item 20. The close checks each owner charge alone against  *)
(* the close hold of its owner and draws nothing ("The close is recorded,  *)
(* not charged": F:448, decision 119). No apply_close_draws remains in     *)
(* casper or rholang (test                                                 *)
(* a_continuation_fired_in_the_close_charges_its_installer,                *)
(* casper/tests/v6/close_charge_spec.rs). This model keeps its claims as   *)
(* an over-approximation of the code. The shortfall is a free choice of    *)
(* the scenario (shortfall \in BOOLEAN), and the store error of the draws  *)
(* is an optional fault, so the closes of the model include each close of  *)
(* the code, applied or void (VoidReason::CloseFailed). The close draws    *)
(* and settle::apply_close_draws below describe the model only.            *)
(*                                                                         *)
(* Note of the ca-canary merge of 2026-12-01 (DR-139 item 15; arbitration  *)
(* ARB4, Q1, Q2 and Q4; lane K6): a citer can leave out the rows of the    *)
(* last native operations of a run that completed, and claim UserFailure.  *)
(* In replay, the first live operation without a row fails with Source     *)
(* (with Unavailable for a source that has other rows, and with Deferral   *)
(* for a deferral), and the record names no limit. In the code before the  *)
(* fix of ARB4 (C1), this error does not close the replay session: the     *)
(* session completes, the error makes the run a user failure, and the      *)
(* forged record is fixed with no evidence. The model did not show this    *)
(* for two reasons. It assumed that a mismatch closes the session, and its *)
(* citer changed one part of a record at a time. Now the citer changes a   *)
(* set of parts and computes a consistent root, a changed trace has a      *)
(* differing row or a left-out row, and the failing configuration          *)
(* LeftOutKeepsSession keeps the code before the fix. The premise of the   *)
(* replay rule below states the fix.                                       *)
(*                                                                         *)
(* One envelope runs in one ordered block. The deterministic execution of  *)
(* the block gives four parts: the outcome of the run, the trace of the    *)
(* run, the status of the close and the post-state root. A player (the     *)
(* citer) plays the block and publishes its record. An honest citer        *)
(* changes nothing. A dishonest citer changes a non-empty set of parts of  *)
(* its record: the outcome, the trace, the close and the root. A changed   *)
(* trace has a differing (or an extra) row or a left-out row, never both.  *)
(* The citer computes the root from the outcome and the close that it      *)
(* publishes, unless the root is one of the parts that it changes. Each    *)
(* replayer replays the cited record. At first, a replayer can lack the    *)
(* block or the pre-state root. It obtains them later. The player can meet *)
(* node-local faults: an error outside the evaluation, or a store error of *)
(* the close draws.                                                        *)
(*                                                                         *)
(* The rules of the design:                                                *)
(* - Play (S5, "What Err means"). An error outside the evaluation returns  *)
(*   Err, and the engine retries the block. A failed read of the pre-state *)
(*   funding (S3-U) is such a node-local fault: the binding defers it      *)
(*   during the evaluation, and play then reverts to its soft checkpoint   *)
(*   and returns Err. Play records every failure that the evaluation       *)
(*   reports as an outcome. For each native operation of a run, an honest  *)
(*   play writes a row or records a limit, or it marks its recording       *)
(*   invalid and publishes no record (the play premise):                   *)
(*   update_native_operations keeps the recording valid only for           *)
(*   RecordingLimitExceeded (rholang native_runtime/operations.rs,         *)
(*   :862-885), and the capture refuses an invalid recording               *)
(*   (recording.rs:1107-1118 and operations.rs:765).                       *)
(* - Outcome (S5; meter::run_failure and meter::outcome). Play and replay  *)
(*   use the same two functions. A Platform or Unclassified failure is a   *)
(*   User failure, so it gives UserFailure when no earlier class applies.  *)
(*   A denial under the Certificate source, or a lane overrun, gives       *)
(*   CertificateOverrun.                                                   *)
(* - Replay (S6). Replay does not refuse non-user failures. A trace        *)
(*   mismatch (a differing, an extra or a left-out row) fails the          *)
(*   completion check, so the replay is Differs. After a differing or an   *)
(*   extra row, a recorded row stays available, and the check reports      *)
(*   Incomplete. After a left-out row, a live operation has no row, and    *)
(*   the record names no limit: the fix of ARB4 (C1) marks the replay, and *)
(*   the check reads the mark. Replay then compares the outcome, the close *)
(*   and the root.                                                         *)
(* - Engine (S6; engine.rs, tick). An availability error is a Fault: the   *)
(*   block or the root is not on this node, or this node failed to read    *)
(*   the funded bit of a compound vault at the block's pre-state (S3-U and *)
(*   arbitration R3-2). The set Availability holds these errors            *)
(*   (CasperError::is_availability). tick returns the error, the wake loop *)
(*   retries, and apply_replay does not run. Every other error and every   *)
(*   difference is Differs. apply_replay then reports InvalidRecord        *)
(*   evidence against the citer (core.rs, apply_replay). This evidence is  *)
(*   Safety evidence and slashable (evidence.rs, Offence::class and        *)
(*   Offence::slashable).                                                  *)
(* - Close (S7b). A shortfall of a close draw is a traced CloseFailed.     *)
(*   The block is void, and replay matches it. A store error of the draws  *)
(*   is an untraced Err, and the engine retries the block.                 *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   NoEvidenceAgainstHonest    Evidence goes only against a citer that    *)
(*                              changed its record, so that the record     *)
(*                              differs from the deterministic execution.  *)
(*   DifferenceAccused          A replayer that holds the data and         *)
(*                              replays a differing record reports         *)
(*                              evidence.                                  *)
(*   HonestRecordDeterministic  An honest citer publishes the              *)
(*                              deterministic execution.                   *)
(*   RetryOnlyAfterNodeFault    The player starts the block again only     *)
(*                              after a node-local fault.                  *)
(* Temporal properties (weak fairness; at most MaxFaults faults):          *)
(*   BlockExecutes              The player publishes its record.           *)
(*   HonestRecordFixed          Each replayer fixes an honest record.      *)
(*   ForgeryAccused             Each replayer reports evidence against a   *)
(*                              changed record.                            *)
(*                                                                         *)
(* Failing configurations (constant Defect), each with its target:         *)
(*   AvailabilityAsVerdict    Every availability error goes to             *)
(*                            apply_replay. It refutes                     *)
(*                            NoEvidenceAgainstHonest.                     *)
(*   RefuseNonUserFailure     Replay keeps the refusal of non-user         *)
(*                            failures (permits_retained_charge). It       *)
(*                            refutes NoEvidenceAgainstHonest.             *)
(*   OutcomeOnlyComparison    Replay skips the completion check of the     *)
(*                            session. It refutes DifferenceAccused.       *)
(*   EvaluationErrorAsErr     A term-caused evaluation error returns Err.  *)
(*                            It refutes RetryOnlyAfterNodeFault. Under    *)
(*                            fairness, it also refutes BlockExecutes.     *)
(*   StoreErrorAsCloseFailed  A store error of the close draws is traced   *)
(*                            as CloseFailed. It refutes                   *)
(*                            NoEvidenceAgainstHonest.                     *)
(*   FundingReadAsVerdict     A failed read of the pre-state funding goes  *)
(*                            to apply_replay: tick classifies with the    *)
(*                            set of is_availability before S3-U (request  *)
(*                            R-3). It refutes NoEvidenceAgainstHonest.    *)
(*   LeftOutKeepsSession      A left-out row adds an error to the          *)
(*                            evaluation and does not close the session,   *)
(*                            so the completion check passes, as in the    *)
(*                            code before the fix of ARB4 (C1). It         *)
(*                            refutes DifferenceAccused and                *)
(*                            ForgeryAccused.                              *)
(*                                                                         *)
(* Outside the model:                                                      *)
(* - A node-local error in replay that is not in Availability, for example *)
(*   an I/O error of the store. The design makes it Differs, as dev does.  *)
(* - An error that the store raises inside the evaluation. The design      *)
(*   records it as an outcome, as dev does, so the other nodes reject      *)
(*   the record.                                                           *)
(* - A changed trace on an envelope that did not run.                      *)
(*                                                                         *)
(* Bound to: casper/src/rust/v6/engine.rs (tick), core.rs (apply_replay)   *)
(* and evidence.rs (Offence); the step-5 design, section 2: meter::play,   *)
(* meter::replay, meter::run_failure, meter::outcome,                      *)
(* ReplayFailureV6::classify and settle::apply_close_draws.                *)
(*                                                                         *)
(* The availability set (request R-3 of lane S5-C; the S3-U design, B3,    *)
(* s3u-design.md:99-104): casper/src/rust/errors.rs:69                     *)
(* (CasperError::PreStateFundingRead) and :141-161 (is_availability),      *)
(* v6/backend.rs:75-80 (ReplayFailureV6::classify), v6/engine.rs:768-772   *)
(* (tick returns a Fault), v6/meter.rs:793-798 (check_pre_state_funding)   *)
(* and :980-987 (play reverts to its soft checkpoint and returns Err), and *)
(* node/src/rust/web/shared_handlers.rs:548 (an internal error). A binding *)
(* that S5-C part 3b adds (case-2 record C2-8): a read error of the close  *)
(* hold (CloseBudgets::hold, v6/meter.rs:1291-1303) goes to the same fault *)
(* slot, so it joins this class: Err in play and a Fault in replay, never  *)
(* a reply.                                                                *)
(*                                                                         *)
(* The replay of a left-out operation (ARB4, Q1 and Q4) is bound to        *)
(* rholang/src/rust/interpreter/accounting/, with trep for                 *)
(* native_runtime/checked_operations/trace/replay: the None arms of        *)
(* unrecorded and unrecorded_deferral (trep/limit.rs:178-181 and           *)
(* :214-217), which set the flag unrecorded of ReplayInner                 *)
(* (trep.rs:206-210); the two completion checks, check_complete            *)
(* (trep.rs:1103-1110, and :1497-1509 at the boundary), which read the     *)
(* flag and, when it is set, fail with the variant Unrecorded of           *)
(* NativeReplayError (trep.rs:96-100); and the session error               *)
(* (trep/session.rs:35-40), which classify_errors classes as Platform      *)
(* (economic_failure.rs:130-139). In the failing configuration             *)
(* LeftOutKeepsSession, the error only leaves the registration, and only a *)
(* stall closes the session (trep/progress.rs:214-217 and :232-239);       *)
(* evaluation_failed then counts the error                                 *)
(* (casper/src/rust/v6/meter.rs:1921-1923).                                *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Replayers,  \* the validators that replay the cited record (model values)
    MaxFaults,  \* the number of node-local faults that the player can meet
    Defect      \* "None", or the name of one wrong rule (see the header)

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4,    *)
(* Q4): the failing configuration LeftOutKeepsSession is added. It was:   *)
\* Defects == {"None", "AvailabilityAsVerdict", "RefuseNonUserFailure",
\*             "OutcomeOnlyComparison", "EvaluationErrorAsErr",
\*             "StoreErrorAsCloseFailed", "FundingReadAsVerdict"}
Defects == {"None", "AvailabilityAsVerdict", "RefuseNonUserFailure",
            "OutcomeOnlyComparison", "EvaluationErrorAsErr",
            "StoreErrorAsCloseFailed", "FundingReadAsVerdict",
            "LeftOutKeepsSession"}

ASSUME /\ Replayers # {}
       /\ MaxFaults \in Nat
       /\ Defect \in Defects

Sources == {"SignedLimit", "Certificate"}
EvalClasses == {"None", "User", "Platform", "Unclassified"}

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4,    *)
(* Q4): a forgery is the set of the parts that the citer changes, and the *)
(* empty set (NoForgery) is the honest citer. A changed trace has a       *)
(* differing (or an extra) row or a left-out row, never both. It was:     *)
\* Forgeries == {"None", "Outcome", "Trace", "Close", "Root"}
Parts == {"Outcome", "TraceDiffering", "TraceLeftOut", "Close", "Root"}
TraceParts == {"TraceDiffering", "TraceLeftOut"}
Forgeries == {f \in SUBSET Parts : Cardinality(f \cap TraceParts) <= 1}
NoForgery == {}

(* CasperError::is_availability (errors.rs:141-161): the errors for which *)
(* tick returns a Fault, so that the wake loop retries with no evidence.  *)
(* PreStateFundingRead joined the set with S3-U (arbitration R3-2).       *)
Availability == {"BlockNotHeld", "RootNotFound", "PreStateFundingRead"}

(* The set of is_availability before S3-U (errors.rs:150-157, "It was"),  *)
(* with which the failing configuration FundingReadAsVerdict classifies.  *)
AvailabilityBeforeS3U == {"BlockNotHeld", "RootNotFound"}

(* The run of the envelope, as the deterministic evaluation of its term   *)
(* gives it. The fields are the inputs of meter::run_failure and          *)
(* meter::outcome (step-5 design, section 2).                             *)
RunInputs == [admitted : BOOLEAN,   \* the gate admitted the envelope
              denied : BOOLEAN,     \* the reservation denied a COMM attempt
              source : Sources,     \* the recorded bound source (tag 23)
              overrun : BOOLEAN,    \* the per-lane check finds an overrun
              exhausted : BOOLEAN,  \* a firing record has exhausted (step 6)
              eval : EvalClasses,   \* the class of the other evaluation errors
              overdrawn : BOOLEAN,  \* an in-run overdraw, or no fit (Decision 49)
              merged : BOOLEAN]     \* the merge keeps the run

(* An envelope that the gate did not admit does not run, so the model     *)
(* fixes its other fields.                                                *)
NotAdmitted == [admitted |-> FALSE, denied |-> FALSE, source |-> "SignedLimit",
                overrun |-> FALSE, exhausted |-> FALSE, eval |-> "None",
                overdrawn |-> FALSE, merged |-> FALSE]

Runs == {r \in RunInputs : r.admitted} \cup {NotAdmitted}

VARIABLES
    run,        \* the run of the envelope
    shortfall,  \* a purse cannot cover its close draw (S7b, the defense)
    forgery,    \* the parts of its record that the citer changes
    playPc,     \* the player: "run", "close" or "published"
    attempts,   \* the number of times that the player started the block
    faults,     \* the number of node-local faults that the player met
    record,     \* the record that the citer publishes
    holds,      \* each replayer holds the block and the pre-state root
    readFails,  \* each replayer's read of the pre-state funding fails
    verdict     \* each replayer: "pending", "fixed" or "accused"

scenario == <<run, shortfall, forgery>>
vars == <<scenario, playPc, attempts, faults, record, holds, readFails, verdict>>

(* The evaluation of an admitted envelope reports an error: the denial,   *)
(* the exhaustion, or an error of another class. The meter finds a lane   *)
(* overrun after the run, so the evaluation does not report it.           *)
EvaluationFailed(r) == r.admitted /\ (r.denied \/ r.exhausted \/ r.eval # "None")

(* meter::run_failure, in the order of S5. "failed" is the input         *)
(* evaluation_failed.                                                     *)
RunFailure(r, failed) ==
    IF (r.denied /\ r.source = "Certificate") \/ r.overrun THEN "Certificate"
    ELSE IF r.exhausted THEN "FiringExhausted"
    ELSE IF r.denied THEN "SignedLimit"
    ELSE IF failed THEN "User"
    ELSE "None"

(* meter::outcome, in the order of S5.                                    *)
Outcome(r, failure) ==
    IF ~r.admitted THEN "NotRun"
    ELSE IF failure = "Certificate" THEN "CertificateOverrun"
    ELSE IF failure = "FiringExhausted" THEN "FiringExhausted"
    ELSE IF failure = "SignedLimit" THEN "Exhausted"
    ELSE IF failure = "User" THEN "UserFailure"
    ELSE IF r.overdrawn THEN "Overdrawn"
    ELSE IF r.merged THEN "Completed"
    ELSE "Conflicted"

(* The failure summary of an evaluation (EvaluationFailureSummary,        *)
(* classify_errors). OutOfPhlogistons is Certificate.                     *)
(* SignedLimitExhausted and FiringExhausted are User. A trace mismatch    *)
(* reaches the error list as an RSpaceError string, which classify_errors *)
(* classes as Platform (economic_failure.rs:130-139).                     *)
UserBit(r) == (r.denied /\ r.source = "SignedLimit") \/ r.exhausted \/ r.eval = "User"

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4,    *)
(* Q6): a trace mismatch sets the Platform bit, not the Unclassified bit. *)
(* Both are non-user bits, so no result changes. It was:                  *)
\* SummaryBits(r, mismatch) ==
\*     IF ~r.admitted THEN {}
\*     ELSE (IF r.denied /\ r.source = "Certificate" THEN {"Certificate"} ELSE {})
\*          \cup (IF UserBit(r) THEN {"User"} ELSE {})
\*          \cup (IF r.eval = "Platform" THEN {"Platform"} ELSE {})
\*          \cup (IF r.eval = "Unclassified" \/ mismatch THEN {"Unclassified"} ELSE {})
SummaryBits(r, mismatch) ==
    IF ~r.admitted THEN {}
    ELSE (IF r.denied /\ r.source = "Certificate" THEN {"Certificate"} ELSE {})
         \cup (IF UserBit(r) THEN {"User"} ELSE {})
         \cup (IF r.eval = "Platform" \/ mismatch THEN {"Platform"} ELSE {})
         \cup (IF r.eval = "Unclassified" THEN {"Unclassified"} ELSE {})

(* The branch's test (economic_failure.rs): only the User bit.            *)
PermitsRetainedCharge(bits) == bits \subseteq {"User"}

CloseOf(s) == IF s THEN "Void" ELSE "Applied"
Root(o, c) == <<o, c>>
ForgedRoot == <<"Forged", "Forged">>
TraceOf(r) == IF r.admitted THEN "Evaluated" ELSE "Empty"
Entry(o, t, c) == [outcome |-> o, trace |-> t, close |-> c, root |-> Root(o, c)]
NoRecord == [outcome |-> "None", trace |-> "None", close |-> "None",
             root |-> <<"None", "None">>]

DetOutcome == Outcome(run, RunFailure(run, EvaluationFailed(run)))

(* The deterministic execution of the block.                              *)
Det == Entry(DetOutcome, TraceOf(run), CloseOf(shortfall))

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4,    *)
(* Q4): the citer changes each part of its forgery. It computes the root  *)
(* from the outcome and the close that it publishes, unless it changes    *)
(* the root itself, so a changed outcome or close comes with a consistent *)
(* root. Each forgery other than NoForgery gives a record that differs    *)
(* from the record that it changes. It was:                               *)
\* The citer changes one part of its record. Each change gives a record
\* that differs from the record that it changes.
\* Forge(e) ==
\*     IF forgery = "Outcome"
\*     THEN [e EXCEPT !.outcome = IF @ = "Completed" THEN "UserFailure" ELSE "Completed"]
\*     ELSE IF forgery = "Trace" THEN [e EXCEPT !.trace = "Forged"]
\*     ELSE IF forgery = "Close"
\*     THEN [e EXCEPT !.close = IF @ = "Void" THEN "Applied" ELSE "Void"]
\*     ELSE IF forgery = "Root" THEN [e EXCEPT !.root = ForgedRoot]
\*     ELSE e
Forge(e) ==
    LET o == IF "Outcome" \in forgery
             THEN IF e.outcome = "Completed" THEN "UserFailure" ELSE "Completed"
             ELSE e.outcome
        t == IF "TraceDiffering" \in forgery THEN "Differing"
             ELSE IF "TraceLeftOut" \in forgery THEN "LeftOut"
             ELSE e.trace
        c == IF "Close" \in forgery
             THEN IF e.close = "Void" THEN "Applied" ELSE "Void"
             ELSE e.close
    IN  [outcome |-> o, trace |-> t, close |-> c,
         root |-> IF "Root" \in forgery THEN ForgedRoot ELSE Root(o, c)]

(* Replay on a node that holds the data (meter::replay, S6). The replay   *)
(* follows the recorded trace. A trace mismatch (a differing, an extra or *)
(* a left-out row) fails the completion check (SessionFails). The live    *)
(* operation that meets the mismatch also adds an error to the            *)
(* evaluation, which counts only when a defect skips the check.           *)
(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4,    *)
(* Q4 and Q6): the text above. It was: "The replay follows the recorded   *)
(* trace. A mismatch closes the session and adds an error to the          *)
(* evaluation."                                                           *)
Mismatch == run.admitted /\ record.trace # TraceOf(run)
ReplayOutcome == Outcome(run, RunFailure(run, EvaluationFailed(run) \/ Mismatch))

(* Added by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): *)
(* the completion check of the session fails on a trace mismatch.         *)
(* OutcomeOnlyComparison skips the check. LeftOutKeepsSession is the code *)
(* before the fix of ARB4 (C1): a live operation that the record leaves   *)
(* out fails with an error that does not close the session, so the check  *)
(* passes after a left-out row.                                           *)
SessionFails ==
    /\ Mismatch
    /\ Defect # "OutcomeOnlyComparison"
    /\ ~(Defect = "LeftOutKeepsSession" /\ record.trace = "LeftOut")

Differs == [ok |-> FALSE, root |-> <<"None", "None">>]
Replayed(x) == [ok |-> TRUE, root |-> x]

(* The failing configuration RefuseNonUserFailure keeps the branch's      *)
(* refusal (replay.rs, "a non-user economic failure").                    *)
Refused ==
    Defect = "RefuseNonUserFailure" /\ ~PermitsRetainedCharge(SummaryBits(run, Mismatch))

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4,    *)
(* Q4): the check of the session is SessionFails. It was:                 *)
\* ReplayResult ==
\*     IF Refused THEN Differs
\*     ELSE IF Mismatch /\ Defect # "OutcomeOnlyComparison" THEN Differs
\*     ELSE IF ReplayOutcome # record.outcome THEN Differs
\*     ELSE IF CloseOf(shortfall) # record.close THEN Differs
\*     ELSE Replayed(Root(ReplayOutcome, CloseOf(shortfall)))
ReplayResult ==
    IF Refused THEN Differs
    ELSE IF SessionFails THEN Differs
    ELSE IF ReplayOutcome # record.outcome THEN Differs
    ELSE IF CloseOf(shortfall) # record.close THEN Differs
    ELSE Replayed(Root(ReplayOutcome, CloseOf(shortfall)))

(* apply_replay: fix the record when the replayed root is the recorded    *)
(* root; otherwise report InvalidRecord evidence against the citer.        *)
ReplayVerdict ==
    IF ReplayResult.ok /\ ReplayResult.root = record.root THEN "fixed" ELSE "accused"

Init ==
    /\ run \in Runs
    /\ shortfall \in BOOLEAN
    /\ forgery \in Forgeries
    \* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4,
    \* Q4): a forgery is a set of parts. It was:
    \* /\ forgery = "Trace" => run.admitted
    /\ forgery \cap TraceParts # {} => run.admitted
    /\ playPc = "run"
    /\ attempts = 0
    /\ faults = 0
    /\ record = NoRecord
    /\ holds \in [Replayers -> BOOLEAN]
    /\ readFails \in [Replayers -> BOOLEAN]
    /\ verdict = [v \in Replayers |-> "pending"]

(* The Execute arm of tick (meter::play). An error outside the            *)
(* evaluation (runtime setup, a read of this node's state) returns Err,   *)
(* and the wake loop retries the block. The bound on attempts keeps the   *)
(* failing configuration EvaluationErrorAsErr finite; under the rules of  *)
(* the design, attempts never exceeds faults + 1.                         *)
PlayRun ==
    /\ playPc = "run"
    /\ attempts <= MaxFaults + 1
    /\ attempts' = attempts + 1
    /\ \/ /\ faults < MaxFaults
          /\ faults' = faults + 1
          /\ UNCHANGED playPc
       \/ /\ Defect = "EvaluationErrorAsErr"
          /\ EvaluationFailed(run)
          /\ UNCHANGED <<faults, playPc>>
       \/ /\ ~(Defect = "EvaluationErrorAsErr" /\ EvaluationFailed(run))
          /\ playPc' = "close"
          /\ UNCHANGED faults
    /\ UNCHANGED <<scenario, record, holds, readFails, verdict>>

(* The close and the publication (settle::apply_close_draws inside        *)
(* eval_system_deploy). A store error of the draws returns an untraced    *)
(* Err, and the engine retries the block from its start.                  *)
PlayClose ==
    /\ playPc = "close"
    /\ \/ /\ faults < MaxFaults
          /\ faults' = faults + 1
          /\ IF Defect = "StoreErrorAsCloseFailed"
             THEN /\ playPc' = "published"
                  /\ record' = Forge(Entry(DetOutcome, TraceOf(run), "Void"))
             ELSE /\ playPc' = "run"
                  /\ UNCHANGED record
       \/ /\ playPc' = "published"
          /\ record' = Forge(Entry(DetOutcome, TraceOf(run), CloseOf(shortfall)))
          /\ UNCHANGED faults
    /\ UNCHANGED <<scenario, attempts, holds, readFails, verdict>>

(* A replayer obtains the block and the pre-state root.                   *)
Obtain(v) ==
    /\ ~holds[v]
    /\ holds' = [holds EXCEPT ![v] = TRUE]
    /\ UNCHANGED <<scenario, playPc, attempts, faults, record, readFails, verdict>>

(* A later read of the pre-state funding by a replayer succeeds: the      *)
(* error is node-local, and a persistent read error retries as            *)
(* RootNotFound does (S3-U, B3).                                          *)
Recover(v) ==
    /\ readFails[v]
    /\ readFails' = [readFails EXCEPT ![v] = FALSE]
    /\ UNCHANGED <<scenario, playPc, attempts, faults, record, holds, verdict>>

(* The node-local errors that a replay attempt of v can meet. holds[v]    *)
(* stands for the block and the root together, so its absence is          *)
(* BlockNotHeld or RootNotFound. The read of the pre-state funding runs   *)
(* only on a node that holds the data.                                    *)
LocalErrors(v) ==
    IF ~holds[v] THEN {"BlockNotHeld", "RootNotFound"}
    ELSE IF readFails[v] THEN {"PreStateFundingRead"}
    ELSE {}

(* The errors that tick returns as a Fault (ReplayFailureV6::classify).   *)
(* AvailabilityAsVerdict is the engine before S6: every error goes to     *)
(* apply_replay. FundingReadAsVerdict classifies with the set of          *)
(* is_availability before S3-U.                                           *)
FaultErrors ==
    IF Defect = "AvailabilityAsVerdict" THEN {}
    ELSE IF Defect = "FundingReadAsVerdict" THEN AvailabilityBeforeS3U
    ELSE Availability

(* The Replay arm of tick. A replay that meets a node-local error fails.  *)
(* For a Fault, tick returns the error, and the wake loop retries; the    *)
(* model shows this retry as the absence of a step. Any other error goes  *)
(* to apply_replay, which reports evidence against the citer.             *)
ReplayStep(v) ==
    /\ playPc = "published"
    /\ verdict[v] = "pending"
    /\ \/ /\ LocalErrors(v) = {}
          /\ verdict' = [verdict EXCEPT ![v] = ReplayVerdict]
       \/ /\ \E e \in LocalErrors(v) : e \notin FaultErrors
          /\ verdict' = [verdict EXCEPT ![v] = "accused"]
    /\ UNCHANGED <<scenario, playPc, attempts, faults, record, holds, readFails>>

Next ==
    \/ PlayRun
    \/ PlayClose
    \/ \E v \in Replayers : Obtain(v) \/ Recover(v) \/ ReplayStep(v)

Fairness ==
    /\ WF_vars(PlayRun)
    /\ WF_vars(PlayClose)
    /\ \A v \in Replayers :
           WF_vars(Obtain(v)) /\ WF_vars(Recover(v)) /\ WF_vars(ReplayStep(v))

Spec == Init /\ [][Next]_vars /\ Fairness

TypeOK ==
    /\ run \in Runs
    /\ shortfall \in BOOLEAN
    /\ forgery \in Forgeries
    /\ playPc \in {"run", "close", "published"}
    /\ attempts \in 0..(MaxFaults + 2)
    /\ faults \in 0..MaxFaults
    /\ holds \in [Replayers -> BOOLEAN]
    /\ readFails \in [Replayers -> BOOLEAN]
    /\ verdict \in [Replayers -> {"pending", "fixed", "accused"}]

(* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4,    *)
(* Q4): the honest citer is NoForgery, the empty set of parts. It was     *)
(* "None" in NoEvidenceAgainstHonest, HonestRecordDeterministic,          *)
(* HonestRecordFixed and ForgeryAccused:                                  *)
\* NoEvidenceAgainstHonest ==
\*     \A v \in Replayers :
\*         verdict[v] = "accused" => (forgery # "None" /\ record # Det)
\* HonestRecordDeterministic ==
\*     (playPc = "published" /\ forgery = "None") => record = Det
\* HonestRecordFixed ==
\*     \A v \in Replayers : (forgery = "None") ~> (verdict[v] = "fixed")
\* ForgeryAccused ==
\*     \A v \in Replayers : (forgery # "None") ~> (verdict[v] = "accused")
NoEvidenceAgainstHonest ==
    \A v \in Replayers :
        verdict[v] = "accused" => (forgery # NoForgery /\ record # Det)

DifferenceAccused ==
    \A v \in Replayers :
        (holds[v] /\ verdict[v] # "pending" /\ record # Det) => verdict[v] = "accused"

HonestRecordDeterministic ==
    (playPc = "published" /\ forgery = NoForgery) => record = Det

RetryOnlyAfterNodeFault == attempts <= faults + 1

BlockExecutes == <>(playPc = "published")

HonestRecordFixed ==
    \A v \in Replayers : (forgery = NoForgery) ~> (verdict[v] = "fixed")

ForgeryAccused ==
    \A v \in Replayers : (forgery # NoForgery) ~> (verdict[v] = "accused")

=============================================================================
