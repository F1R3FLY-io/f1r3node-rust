-------------------- MODULE NativeAttemptReplay --------------------
(***************************************************************************)
(* Added by the ca-canary merge of 2026-11-25 (DR-139, model-first for     *)
(* step 5, round 3; Plan agent A, F2 (4); the step-5 design, S5a). The     *)
(* rest of the module models the BoundExceeded denial of concurrent        *)
(* attempts and its replay, as before.                                     *)
(*                                                                         *)
(* S5a: evidence limits are recorded outcomes. Each limit that replay      *)
(* enforces on the evidence of an entry is also an admission limit in      *)
(* play. Cap stands for the count limits of the evidence and Room for its  *)
(* existing field-byte limit (evidence.field_bytes). The user ruled out a  *)
(* record room per entry (F5) in this merge, so Room is not such a room.   *)
(* Play admits the attempt of worker w only while the record fits it:      *)
(* Len(trace) + 1 <= Cap and bytes + size[w] <= Room. Play names the       *)
(* first attempt that does not fit. The refusal is sticky: that attempt    *)
(* and every later attempt record nothing. The run then ends with an       *)
(* outcome (UserFailure), never with an Err. A dishonest proposer can      *)
(* forge a limit (Forge): it names an attempt that has not run. Replay     *)
(* refuses an attempt that the record lacks only when the record has a     *)
(* limit. Replay requires that the named attempt does not fit the          *)
(* record. Otherwise it rejects the record.                                *)
(*                                                                         *)
(* Invariants:                                                             *)
(*   RecordWithinCaps      the record stays within Cap and Room.           *)
(*   EveryRunHasAnOutcome  no limit invalidates the recording.             *)
(*   HonestLimitAccepted   replay accepts an honest record and decides as  *)
(*                         play did.                                       *)
(*   ForgedLimitRejected   replay rejects a forged record that no honest   *)
(*                         play makes (HonestlyMade). Changed by the       *)
(*                         ca-canary merge of 2026-12-01; it was: replay   *)
(*                         rejects a forged limit whose named attempt fits *)
(*                         the record.                                     *)
(*   RecordTypeOK          the types of the variables of S5a.              *)
(* RecordedAttemptCoverage now counts an attempt that a limit refused as   *)
(* covered.                                                                *)
(*                                                                         *)
(* Failing configurations (constant Defect), each with its target:         *)
(*   Invalidate      the first refusal invalidates the recording, as the   *)
(*                   code does today. It refutes EveryRunHasAnOutcome.     *)
(*   UncheckedLimit  replay does not check the limit. It refutes           *)
(*                   ForgedLimitRejected.                                  *)
(*   UnnamedRefusal  replay checks the first refused attempt that it       *)
(*                   meets, not the named one (MaxSize >= 2). It refutes   *)
(*                   HonestLimitAccepted.                                  *)
(*   CheckAfterAdd   play appends the attempt and then tests the limit.    *)
(*                   It refutes RecordWithinCaps.                          *)
(*                                                                         *)
(* Bound to: rholang native_runtime/recording.rs (reserve_record,          *)
(* record_owner_refusal) and operations.rs (start_operation); the replay   *)
(* in casper direct_wallet_funding/execution/replay.rs; Plan agent A's     *)
(* report, F2 (1) and F2 (4).                                              *)
(*                                                                         *)
(* Added by the ca-canary merge of 2026-11-25 (DR-139, section 6.1 of      *)
(* revision 2 of the recording-format design, with the decisions G, H1 and *)
(* L1 of its second review): the module also models journal V4, in the     *)
(* section "Journal V4" below, with its own specification SpecV4. Spec     *)
(* leaves the variables of V4 idle, and SpecV4 leaves the variables above  *)
(* at their initial values. RecordWithinCaps, EveryRunHasAnOutcome,        *)
(* HonestLimitAccepted and ForgedLimitRejected are the conjunctions of     *)
(* their S5a parts and their V4 parts, so each configuration checks the    *)
(* part that its specification runs.                                       *)
(*                                                                         *)
(* Added by the ca-canary merge of 2026-11-28 (DR-139; K3-1, the request   *)
(* of lane S5-R; S5a, round 3 arbitration F1): the potential parts of an   *)
(* attempt. The measurement of casper reads only the granted rows. So S5a  *)
(* also counts four parts of each granted attempt: its regions and its     *)
(* encoded authority bytes, each summed over the granted attempts, and the *)
(* purse bindings and binding bytes of its client regions that no granted  *)
(* attempt before it bound. Play tests an attempt with its potential parts *)
(* before it decides the attempt, and adds them only when it grants the    *)
(* attempt. A denied attempt adds only its record cost. The binding bytes  *)
(* of an attempt depend on the record prefix. Replay recomputes the        *)
(* potential parts from the record, over the granted attempts in record    *)
(* order, and tests the named attempt against them (ReplayFits).           *)
(*                                                                         *)
(* The specification SpecPot gives each attempt regions from               *)
(* PotentialRegions and a seal length from PotentialSeals. The regions     *)
(* stand for the two additive parts, because each additive part is a sum   *)
(* of a quantity of the attempt over the granted attempts. The binding     *)
(* bytes stand for the two prefix parts, because the binding count is the  *)
(* binding bytes when each seal length is 1. Spec and SpecV4 carry no      *)
(* potential parts (NoPotential), so their configurations check what they  *)
(* checked before. Outside the model: seal lengths that differ between the *)
(* regions of one attempt (each attempt has one seal length), owner        *)
(* regions (each region of the model is a client region), and the          *)
(* completion index that play adds to a deferral introduction.             *)
(*                                                                         *)
(* Failing configurations of SpecPot (constant Defect), each with its      *)
(* target:                                                                 *)
(*   PotentialOnDenial   play also adds the potential parts of a denied    *)
(*                       attempt, without binding its regions. It refutes  *)
(*                       HonestLimitAccepted against the grant-only        *)
(*                       recomputation of replay.                          *)
(*   BindingsOutOfOrder  replay recomputes the potential parts in the      *)
(*                       reverse of record order. It refutes               *)
(*                       HonestLimitAccepted, and also                     *)
(*                       ForgedLimitRejected: when two granted attempts    *)
(*                       carry one region with different seal lengths, the *)
(*                       binding bytes depend on the order, in both        *)
(*                       directions. When each region has one seal length, *)
(*                       the order changes no sum.                         *)
(*                                                                         *)
(* Bound to (the live tree at 2026-11-28 18:24 UTC;                        *)
(* rholang/src/rust/interpreter/accounting/, with trep for                 *)
(* native_runtime/checked_operations/trace/replay):                        *)
(* - native_runtime/recording.rs: record_charge (:438-445) and             *)
(*   try_record_charge (:447-709) test the attempt with its potential      *)
(*   parts (:481-494). A grant then adds the tested evidence and binds the *)
(*   regions of the attempt, and a denial adds only the evidence of the    *)
(*   attempt (:682-688).                                                   *)
(* - native_runtime/evidence.rs: potential_use (:484-525) is AddPotential  *)
(*   and NewBindingBytes: a bound region adds no binding, and the binding  *)
(*   bytes come from the seal of the attempt. recorded_use (:538-612) adds *)
(*   the potential parts of the granted attempts in record order           *)
(*   (:591-594): RecordPotential and ReplayPotential.                      *)
(* - trep/limit.rs: check (:99-115) is check 2, and attempt_fits           *)
(*   (:494-593) tests the named attempt with its potential parts against   *)
(*   the bindings of the whole record (:575-592): ReplayFits.              *)
(* - mod.rs: each call of reserve_observation_usage (:975, :1005, :1412)   *)
(*   holds the authority state lock, and native_runtime.rs:915 calls       *)
(*   record_charge under it. The test, the decision and the append are one *)
(*   critical section, as Admit is one step.                               *)
(* - native_phlo_rules/measurements/regions/purses.rs: binding_bytes       *)
(*   (:23-28) gives the seal length, and locate_purses (:102-157) is the   *)
(*   measurement of casper. It rejects two different seals of one region   *)
(*   (RegionIdentityConflict, :122).                                       *)
(*                                                                         *)
(* Tests (trep/session/operations/tests/limits/potential_parts.rs and      *)
(* native_runtime/tests/evidence.rs):                                      *)
(* - authority_bytes_crossing_the_measured_limit_are_refused_at_the_comm   *)
(*   (potential_parts.rs:260) and                                          *)
(*   regions_crossing_the_measured_limit_are_refused_at_the_comm (:289)    *)
(*   bind an additive part: play names the crossing COMM, replay accepts   *)
(*   the refusal (HonestLimitAccepted), and the measurement of casper      *)
(*   passes (RecordWithinCaps).                                            *)
(* - purse_bindings_and_binding_bytes_crossing_their_limits_are_refused    *)
(*   (potential_parts.rs:317) binds the prefix part: the COMM binds no     *)
(*   region that the introduction before it bound, so the limit names the  *)
(*   introduction.                                                         *)
(* - potential_parts_bind_each_client_region_once (evidence.rs:207) binds  *)
(*   NewBindingBytes.                                                      *)
(*                                                                         *)
(* No test in these two files binds PotentialOnDenial, BindingsOutOfOrder, *)
(* or ForgedLimitRejected with potential parts.                            *)
(*                                                                         *)
(* Added by the ca-canary merge of 2026-12-01 (DR-139 item 15; arbitration *)
(* ARB4, Q1, Q2 and Q4; lane K6): a dishonest proposer can also leave out  *)
(* the rows of some recorded attempts and name no limit (ForgeOmission),   *)
(* after play decided every attempt, and it keeps the record within the    *)
(* limits that the measurement of casper checks. Replay then meets each    *)
(* left-out attempt as an attempt that the record lacks, without a limit.  *)
(* In the code, the operation fails with Source (with Unavailable for a    *)
(* source that has other rows, and with Deferral for a deferral). The fix  *)
(* of ARB4 (C1) marks the replay there, and the completion check fails, so *)
(* replay rejects the record (ReplayUnrecorded). ForgedLimitRejected now   *)
(* states that replay rejects every forged record that no honest play      *)
(* makes (HonestlyMade): a record with a limit names an attempt that does  *)
(* not fit it, and a record without a limit holds every attempt.           *)
(* RecordedAttemptCoverage, ReplayDecisionAgreement and                    *)
(* ReplayUsageAgreement describe the records that leave out no row         *)
(* (RowsLeftOut); replay refuses each left-out attempt, so it differs from *)
(* play there by design. Each run of Spec or SpecPot that does not reach   *)
(* ForgeOmission is a run of the module before this change.                *)
(*                                                                         *)
(* Failing configuration (constant Defect) with its target:                *)
(*   OmissionAsFailure   at an attempt that the record lacks, when the     *)
(*                       record names no limit, replay leaves the verdict  *)
(*                       unchanged, as the code before the fix does: the   *)
(*                       error of the operation becomes a user failure,    *)
(*                       and the session completes. It refutes             *)
(*                       ForgedLimitRejected.                              *)
(*                                                                         *)
(* Bound to (rholang/src/rust/interpreter/accounting/, with trep as        *)
(* above): the None arms of unrecorded and unrecorded_deferral             *)
(* (trep/limit.rs:178-181 and :214-217), which set the flag unrecorded of  *)
(* ReplayInner (trep.rs:206-210); the two completion checks,               *)
(* check_complete (trep.rs:1103-1110, and :1497-1509 at the boundary),     *)
(* which read the flag and, when it is set, fail with the variant          *)
(* Unrecorded of NativeReplayError (trep.rs:96-100); select_slot           *)
(* (trep.rs:950-952), which raises Source.                                 *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, Sequences

CONSTANTS Workers, Limit, RecordDenied, UseRecordedDecision

\* Added by the ca-canary merge of 2026-11-25 (DR-139, round 3; F2, S5a).
CONSTANTS Cap, Room, MaxSize, Defect

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, revised section 6.1 of the recording
\* format): Defect also names the failing configurations of journal V4. It was:
\*        /\ Defect \in {"None", "Invalidate", "UncheckedLimit", "UnnamedRefusal", "CheckAfterAdd"}
\* Changed by the ca-canary merge of 2026-11-28 (DR-139; K3-1, the request of lane S5-R): Defect also
\* names the two controls of the potential parts. It was:
\*        /\ Defect \in {"None", "Invalidate", "UncheckedLimit", "UnnamedRefusal", "CheckAfterAdd",
\*                       "UnrecordedPick", "V3Encoding", "TruncatedRefusalsRejected",
\*                       "ConsumeRejectedRefusals", "ReplayCanonicalPick", "BoundFromPick",
\*                       "StartCostAtMeet", "SourceCountedTwice", "TruncatedPredecessor",
\*                       "BoundInUsed", "FootprintCountBound", "PrepareErrorDropsTicket",
\*                       "PrepareErrorBeforeTicket"}
\* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): Defect also names the
\* control of the replay of a left-out row. It was:
\*        /\ Defect \in {"None", "Invalidate", "UncheckedLimit", "UnnamedRefusal", "CheckAfterAdd",
\*                       "UnrecordedPick", "V3Encoding", "TruncatedRefusalsRejected",
\*                       "ConsumeRejectedRefusals", "ReplayCanonicalPick", "BoundFromPick",
\*                       "StartCostAtMeet", "SourceCountedTwice", "TruncatedPredecessor",
\*                       "BoundInUsed", "FootprintCountBound", "PrepareErrorDropsTicket",
\*                       "PrepareErrorBeforeTicket", "PotentialOnDenial", "BindingsOutOfOrder"}
ASSUME /\ Cap \in Nat
       /\ Room \in Nat
       /\ MaxSize \in Nat \ {0}
       /\ Defect \in {"None", "Invalidate", "UncheckedLimit", "UnnamedRefusal", "CheckAfterAdd",
                      "UnrecordedPick", "V3Encoding", "TruncatedRefusalsRejected",
                      "ConsumeRejectedRefusals", "ReplayCanonicalPick", "BoundFromPick",
                      "StartCostAtMeet", "SourceCountedTwice", "TruncatedPredecessor",
                      "BoundInUsed", "FootprintCountBound", "PrepareErrorDropsTicket",
                      "PrepareErrorBeforeTicket", "PotentialOnDenial", "BindingsOutOfOrder",
                      "OmissionAsFailure"}
       /\ 0 \notin Workers

VARIABLES phase, costs, prepared, play, trace, used, replay, replayUsed
vars == <<phase, costs, prepared, play, trace, used, replay, replayUsed>>

\* Added by the ca-canary merge of 2026-11-25 (DR-139, round 3; F2, S5a): the record of S5a.
\*   size     the evidence bytes of the attempt of each worker
\*   bytes    the evidence bytes in the record
\*   limited  the record has a limit
\*   named    the attempt that the limit names (0: none)
\*   forged   the proposer forged the limit
\*   verdict  the verdict of replay on the record
\*   checked  the refused attempt whose fit replay checked (0: none)
VARIABLES size, bytes, limited, named, forged, verdict, checked
s5a == <<size, bytes, limited, named, forged, verdict, checked>>
allVars == <<vars, s5a>>

\* Added by the ca-canary merge of 2026-11-28 (DR-139; K3-1, the request of lane S5-R; S5a, round 3
\* arbitration F1): the potential parts of the attempt of each worker. They stay fixed in a
\* behavior, so each specification keeps them UNCHANGED.
\*   regs  the regions of the attempt
\*   seal  the binding bytes of each region of the attempt: the encoded length of its seal and of
\*         the signature channel of the seal (binding_bytes)
VARIABLES regs, seal
pot == <<regs, seal>>

\* Added by the ca-canary merge of 2026-11-25 (DR-139, revised section 6.1 of the recording
\* format): the variables of journal V4.
\*   phase4    "Idle" under Spec; else "Play", "Sealed", "Done", "Invalid" (the ticket of a
\*             preparation invalidated the recording) or "Halted" (play returned an error)
\*   scen4     the scenario: the limit L, the kind and the candidate tuples of each row, the
\*             row whose introduction is unpreparable (0: none), and whether the two rows
\*             share a channel
\*   pc4       the next stage of each row
\*   cur4      the tuple that each row tests (0: none)
\*   rec4      the record of each row
\*   used4     the used of play (the bound rule R_bnd)
\*   shadow4   the used of the rule R_act, which tests each event at its actual cost (M5)
\*   div4      the first event where R_bnd and R_act decide differently: "None", "Margin" or
\*             "Other"
\*   limit4    the recorded limit: the kind of the named event and its row
\*   forged4   the proposer changed the record
\*   just4     some honest play makes the record that the proposer wrote
\*   verdict4  the verdict of replay
VARIABLES phase4, scen4, pc4, cur4, rec4, used4, shadow4, div4, limit4, forged4, just4, verdict4
v4 == <<phase4, scen4, pc4, cur4, rec4, used4, shadow4, div4, limit4, forged4, just4, verdict4>>

Rows4 == {1, 2}
NoLimit4 == [kind |-> "None", row |-> 0]
NoRecord4 == [started |-> FALSE, pred |-> 0, intro |-> "Absent", comm |-> 0, src |-> 0,
              refs |-> <<>>, comp |-> "Pending"]
IdleScenario4 == [L |-> 0, kind |-> <<"Produce", "Produce">>, cands |-> <<<<>>, <<>>>>,
                  iun |-> 0, shared |-> FALSE]

\* The values of the variables of V4 before a run of V4.
FreshV4 ==
  /\ pc4 = [r \in Rows4 |-> "Start"]
  /\ cur4 = [r \in Rows4 |-> 0]
  /\ rec4 = [r \in Rows4 |-> NoRecord4]
  /\ used4 = 0
  /\ shadow4 = 0
  /\ div4 = "None"
  /\ limit4 = NoLimit4
  /\ forged4 = FALSE
  /\ just4 = FALSE
  /\ verdict4 = "Pending"

IdleV4 == phase4 = "Idle" /\ scen4 = IdleScenario4 /\ FreshV4

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F2, S5a): a limit can refuse
\* an attempt. It was:
\* Outcomes == {"Unseen", "Accepted", "Denied"}
Outcomes == {"Unseen", "Accepted", "Denied", "Refused"}
TraceWorkers == {trace[i] : i \in 1..Len(trace)}

RECURSIVE Charge(_, _)
Charge(workers, outcomes) ==
  IF workers = {} THEN 0
  ELSE LET w == CHOOSE actor \in workers : TRUE
       IN (IF outcomes[w] = "Accepted" THEN costs[w] ELSE 0)
          + Charge(workers \ {w}, outcomes)

Init ==
  /\ phase = "Play"
  /\ costs \in [Workers -> 0..Limit]
  /\ prepared = {}
  /\ play = [w \in Workers |-> "Unseen"]
  /\ trace = <<>>
  /\ used = 0
  /\ replay = [w \in Workers |-> "Unseen"]
  /\ replayUsed = 0

Prepare(w) ==
  /\ phase = "Play"
  /\ w \notin prepared
  /\ prepared' = prepared \cup {w}
  /\ UNCHANGED <<phase, costs, play, trace, used, replay, replayUsed>>

Reserve(w) ==
  /\ phase = "Play"
  /\ w \in prepared
  /\ play[w] = "Unseen"
  /\ LET accept == used + costs[w] <= Limit
     IN /\ play' = [play EXCEPT ![w] = IF accept THEN "Accepted" ELSE "Denied"]
        /\ used' = IF accept THEN used + costs[w] ELSE used
        /\ trace' = IF accept \/ RecordDenied THEN Append(trace, w) ELSE trace
  /\ UNCHANGED <<phase, costs, prepared, replay, replayUsed>>

Seal ==
  /\ phase = "Play"
  /\ \A w \in Workers : play[w] # "Unseen"
  /\ phase' = "Replay"
  /\ UNCHANGED <<costs, prepared, play, trace, used, replay, replayUsed>>

Replay(w) ==
  /\ phase = "Replay"
  /\ w \in TraceWorkers
  /\ replay[w] = "Unseen"
  /\ LET accept == IF UseRecordedDecision THEN play[w] = "Accepted"
                   ELSE replayUsed + costs[w] <= Limit
     IN /\ replay' = [replay EXCEPT ![w] = IF accept THEN "Accepted" ELSE "Denied"]
        /\ replayUsed' = IF accept THEN replayUsed + costs[w] ELSE replayUsed
  /\ UNCHANGED <<phase, costs, prepared, play, trace, used>>

Finish ==
  /\ phase = "Replay"
  /\ \A w \in TraceWorkers : replay[w] # "Unseen"
  /\ phase' = "Done"
  /\ UNCHANGED <<costs, prepared, play, trace, used, replay, replayUsed>>

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F2, S5a): the next-state
\* relation and the specification below take their place, with the record of S5a. It was:
\* Next == (\E w \in Workers : Prepare(w) \/ Reserve(w) \/ Replay(w)) \/ Seal \/ Finish
\* Spec == Init /\ [][Next]_vars

\* Added by the ca-canary merge of 2026-11-25 (DR-139, round 3; F2, S5a): the admission of
\* play against the limits, the forged limit, and the check of replay.
InitRecord ==
  /\ Init
  /\ size \in [Workers -> 1..MaxSize]
  /\ bytes = 0
  /\ limited = FALSE
  /\ named = 0
  /\ forged = FALSE
  /\ verdict = "Pending"
  /\ checked = 0

\* Added by the ca-canary merge of 2026-11-28 (DR-139; K3-1, the request of lane S5-R; S5a, round 3
\* arbitration F1): the potential parts of an attempt. Spec and SpecV4 carry none (NoPotential).
\* SpecPot draws the regions of each attempt from PotentialRegions and its seal length from
\* PotentialSeals, against the limits RegionLimit (the additive part) and BindingByteLimit (the
\* prefix part).
PotentialRegions == {1, 2}
PotentialSeals == {1, 2}
RegionLimit == 3
BindingByteLimit == 2

NoPotential == regs = [w \in Workers |-> {}] /\ seal = [w \in Workers |-> 1]
InitPotential == regs \in [Workers -> SUBSET PotentialRegions] /\ seal \in [Workers -> PotentialSeals]

\* A potential use: the regions of the counted attempts, with multiplicity (the additive part); the
\* regions that the granted attempts bound; and the binding bytes of each bound region, at the seal
\* of the attempt that bound it (the prefix part).
NoUse == [regions |-> 0, bound |-> {}, bytes |-> 0]

\* The binding bytes of the regions of the attempt of w that bound does not hold yet.
NewBindingBytes(bound, w) == Cardinality(regs[w] \ bound) * seal[w]

\* The use u after the attempt of w adds its potential parts. It binds the regions of w when bind
\* holds.
AddPotential(u, w, bind) ==
  [regions |-> u.regions + Cardinality(regs[w]),
   bound   |-> IF bind THEN u.bound \cup regs[w] ELSE u.bound,
   bytes   |-> u.bytes + NewBindingBytes(u.bound, w)]

\* The potential use of the recorded attempts s, in the order of s, from the use u. A granted
\* attempt adds its potential parts and binds its regions. A denied attempt adds them, without
\* binding, only when onDenial holds.
RECURSIVE FoldPotential(_, _, _)
FoldPotential(s, u, onDenial) ==
  IF s = <<>> THEN u
  ELSE FoldPotential(Tail(s),
                     CASE play[Head(s)] = "Accepted" -> AddPotential(u, Head(s), TRUE)
                       [] onDenial                   -> AddPotential(u, Head(s), FALSE)
                       [] OTHER                      -> u,
                     onDenial)

Reverse(s) == [i \in 1..Len(s) |-> s[Len(s) + 1 - i]]

\* The potential use of the record: its granted attempts, in record order. It is the measurement
\* of casper (region_demands, locate_purses) on the granted rows.
RecordPotential == FoldPotential(trace, NoUse, FALSE)

\* The potential use that play adds. Under PotentialOnDenial, play adds the potential parts of a
\* denied attempt too.
PlayPotential == FoldPotential(trace, NoUse, Defect = "PotentialOnDenial")

\* The potential use that replay recomputes from the record. Under BindingsOutOfOrder, replay
\* recomputes it in the reverse of record order.
ReplayPotential ==
  FoldPotential(IF Defect = "BindingsOutOfOrder" THEN Reverse(trace) ELSE trace, NoUse, FALSE)

\* The attempt of w fits after the use u: its regions and the binding bytes of its regions that u
\* has not bound. The test does not depend on the decision that follows it.
PotentialFits(u, w) ==
  /\ u.regions + Cardinality(regs[w]) <= RegionLimit
  /\ u.bytes + NewBindingBytes(u.bound, w) <= BindingByteLimit

PotentialWithin(u) == u.regions <= RegionLimit /\ u.bytes <= BindingByteLimit

\* The record still fits the next attempt, the attempt of worker w.
\* Changed by the ca-canary merge of 2026-11-28 (DR-139; K3-1): play also tests the potential parts
\* of the attempt against the potential use that it added. It was:
\* Fits(w) == Len(trace) + 1 <= Cap /\ bytes + size[w] <= Room
Fits(w) == Len(trace) + 1 <= Cap /\ bytes + size[w] <= Room /\ PotentialFits(PlayPotential, w)

\* Added by the ca-canary merge of 2026-11-28 (DR-139; K3-1): the test of replay, with the potential
\* use that it recomputes from the record.
ReplayFits(w) ==
  Len(trace) + 1 <= Cap /\ bytes + size[w] <= Room /\ PotentialFits(ReplayPotential, w)

\* The named attempt does not fit the record.
Justified == named \in Workers /\ ~Fits(named)

RefusedWorkers == {w \in Workers : play[w] = "Refused"}

PrepareRecord(w) == Prepare(w) /\ UNCHANGED s5a

\* An attempt after the limit is refused and records nothing.
RefuseAfterLimit(w) ==
  /\ play' = [play EXCEPT ![w] = "Refused"]
  /\ UNCHANGED <<phase, costs, prepared, trace, used, replay, replayUsed>>
  /\ UNCHANGED s5a

\* The first attempt that does not fit is named and refused. Under the
\* defect Invalidate, the refusal invalidates the recording.
RefuseAtLimit(w) ==
  /\ play' = [play EXCEPT ![w] = "Refused"]
  /\ limited' = TRUE
  /\ named' = w
  /\ phase' = IF Defect = "Invalidate" THEN "Invalid" ELSE phase
  /\ UNCHANGED <<costs, prepared, trace, used, replay, replayUsed>>
  /\ UNCHANGED <<size, bytes, forged, verdict, checked>>

\* The step of Reserve, and the bytes of a recorded attempt. Under the
\* defect CheckAfterAdd, play tests the limit after the append.
RecordAttempt(w) ==
  /\ Reserve(w)
  /\ bytes' = IF Len(trace') > Len(trace) THEN bytes + size[w] ELSE bytes
  /\ IF Defect = "CheckAfterAdd" /\ ~Fits(w)
       THEN (limited' = TRUE /\ named' = w)
       ELSE UNCHANGED <<limited, named>>
  /\ UNCHANGED <<size, forged, verdict, checked>>

Admit(w) ==
  /\ phase = "Play"
  /\ w \in prepared
  /\ play[w] = "Unseen"
  /\ IF limited
       THEN RefuseAfterLimit(w)
       ELSE IF Defect # "CheckAfterAdd" /\ ~Fits(w)
              THEN RefuseAtLimit(w)
              ELSE RecordAttempt(w)

\* A dishonest proposer ends the record early. It names an attempt that
\* has not run and refuses it.
Forge ==
  /\ phase = "Play"
  /\ ~limited
  /\ \E w \in Workers :
       /\ play[w] = "Unseen"
       /\ play' = [play EXCEPT ![w] = "Refused"]
       /\ named' = w
  /\ limited' = TRUE
  /\ forged' = TRUE
  /\ UNCHANGED <<phase, costs, prepared, trace, used, replay, replayUsed>>
  /\ UNCHANGED <<size, bytes, verdict, checked>>

\* Added by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): the evidence bytes of the
\* attempts of the workers in ws.
RECURSIVE SizeOf(_)
SizeOf(ws) ==
  IF ws = {} THEN 0
  ELSE LET w == CHOOSE x \in ws : TRUE IN size[w] + SizeOf(ws \ {w})

\* Added by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): a dishonest proposer
\* leaves out the rows of some recorded attempts and names no limit, after play decided every
\* attempt. The record keeps the bytes of the rows that it holds. The proposer keeps the record
\* within the limits, which the measurement of casper checks on the record (RecordWithinCaps): the
\* count and the bytes only fall, but the binding bytes can grow, because a later attempt can bind a
\* region with a longer seal.
ForgeOmission ==
  /\ phase = "Play"
  /\ \A w \in Workers : play[w] # "Unseen"
  /\ ~limited
  /\ ~forged
  /\ \E left \in (SUBSET TraceWorkers) \ {{}} :
       LET kept == SelectSeq(trace, LAMBDA w : w \notin left)
       IN  /\ PotentialWithin(FoldPotential(kept, NoUse, FALSE))
           /\ trace' = kept
           /\ bytes' = bytes - SizeOf(left)
  /\ forged' = TRUE
  /\ UNCHANGED <<phase, costs, prepared, play, used, replay, replayUsed>>
  /\ UNCHANGED <<size, limited, named, verdict, checked>>

SealRecord == Seal /\ UNCHANGED s5a

ReplayRecorded(w) == Replay(w) /\ UNCHANGED s5a

\* Replay meets an attempt that the record lacks. It refuses the attempt
\* when the record has a limit. Without a limit, the operation finds no
\* row (Source), and replay rejects the record. Replay checks that the
\* named attempt does not fit the record. Under UnnamedRefusal, it checks
\* the first refused attempt that it meets instead. Under UncheckedLimit,
\* it checks nothing.
\* Added by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): without a limit, the
\* operation fails with Source, Unavailable or Deferral, the fix of ARB4 (C1) marks the replay, and
\* the completion check fails (unrecorded). Under OmissionAsFailure, the code before the fix, the
\* error becomes a user failure of the run and the session completes, so the verdict is unchanged.
ReplayUnrecorded(w) ==
  /\ phase = "Replay"
  /\ w \notin TraceWorkers
  /\ replay[w] = "Unseen"
  /\ replay' = [replay EXCEPT ![w] = "Refused"]
  /\ LET check == CASE Defect = "UncheckedLimit" -> FALSE
                    [] Defect = "UnnamedRefusal" -> checked = 0
                    [] OTHER                     -> w = named
         unrecorded == ~limited /\ Defect # "OmissionAsFailure"
     IN /\ checked' = IF check THEN w ELSE checked
        \* Changed by the ca-canary merge of 2026-11-28 (DR-139; K3-1): replay tests the named
        \* attempt with the potential use that it recomputes from the record. It was:
        \* /\ verdict' = IF ~limited \/ (check /\ Fits(w)) THEN "Reject" ELSE verdict
        \* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): the attempt
        \* without a limit rejects the record through unrecorded. It was:
        \* /\ verdict' = IF ~limited \/ (check /\ ReplayFits(w)) THEN "Reject" ELSE verdict
        /\ verdict' = IF unrecorded \/ (check /\ ReplayFits(w)) THEN "Reject" ELSE verdict
  /\ UNCHANGED <<phase, costs, prepared, play, trace, used, replayUsed>>
  /\ UNCHANGED <<size, bytes, limited, named, forged>>

\* Replay ends when its evaluation has met every attempt.
FinishRecord ==
  /\ Finish
  /\ \A w \in Workers : replay[w] # "Unseen"
  /\ verdict' = IF verdict = "Reject" THEN "Reject" ELSE "Accept"
  /\ UNCHANGED <<size, bytes, limited, named, forged, checked>>

\* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): Next also takes the step
\* ForgeOmission. It was:
\* Next ==
\*   \/ \E w \in Workers :
\*        PrepareRecord(w) \/ Admit(w) \/ ReplayRecorded(w) \/ ReplayUnrecorded(w)
\*   \/ Forge
\*   \/ SealRecord
\*   \/ FinishRecord
Next ==
  \/ \E w \in Workers :
       PrepareRecord(w) \/ Admit(w) \/ ReplayRecorded(w) \/ ReplayUnrecorded(w)
  \/ Forge
  \/ ForgeOmission
  \/ SealRecord
  \/ FinishRecord
\* Changed by the ca-canary merge of 2026-11-25 (DR-139, revised section 6.1 of the recording
\* format): the variables of journal V4 stay idle. It was:
\* Spec == InitRecord /\ [][Next]_allVars
\* Changed by the ca-canary merge of 2026-11-28 (DR-139; K3-1): the attempts carry no potential
\* parts. It was:
\* Spec == InitRecord /\ IdleV4 /\ [][Next /\ UNCHANGED v4]_<<allVars, v4>>
Spec == InitRecord /\ NoPotential /\ IdleV4 /\ [][Next /\ UNCHANGED <<v4, pot>>]_<<allVars, v4, pot>>

\* Added by the ca-canary merge of 2026-11-28 (DR-139; K3-1): the specification of the potential
\* parts. The attempt of each worker carries regions and a seal length.
SpecPot ==
  InitRecord /\ InitPotential /\ IdleV4 /\ [][Next /\ UNCHANGED <<v4, pot>>]_<<allVars, v4, pot>>

TypeOK ==
  /\ phase \in {"Play", "Replay", "Done"}
  /\ costs \in [Workers -> 0..Limit]
  /\ prepared \subseteq Workers
  /\ play \in [Workers -> Outcomes]
  /\ replay \in [Workers -> Outcomes]
  /\ trace \in Seq(Workers)
  /\ Len(trace) = Cardinality(TraceWorkers)
  /\ used \in Nat
  /\ replayUsed \in Nat

ExactUsage == used = Charge(Workers, play) /\ replayUsed = Charge(Workers, replay)
HardCeiling == used <= Limit /\ replayUsed <= Limit
\* Added by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): the record leaves out
\* rows and names no limit (ForgeOmission).
RowsLeftOut == forged /\ ~limited

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, round 3; F2, S5a): an attempt that a
\* limit refuses records nothing, and the limit covers it. It was:
\* RecordedAttemptCoverage == phase # "Play" => TraceWorkers = Workers
\* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): RecordedAttemptCoverage,
\* ReplayDecisionAgreement and ReplayUsageAgreement describe the records that leave out no row.
\* Replay refuses each left-out attempt, so it differs from play there by design, and
\* ForgedLimitRejected requires that it rejects the record. Without ForgeOmission, RowsLeftOut is
\* FALSE in every state, so each of the three is as before. It was:
\* RecordedAttemptCoverage ==
\*   phase \in {"Replay", "Done"} =>
\*     /\ TraceWorkers \cup RefusedWorkers = Workers
\*     /\ TraceWorkers \cap RefusedWorkers = {}
\* ReplayDecisionAgreement == phase = "Done" => replay = play
\* ReplayUsageAgreement == phase = "Done" => replayUsed = used
RecordedAttemptCoverage ==
  (phase \in {"Replay", "Done"} /\ ~RowsLeftOut) =>
    /\ TraceWorkers \cup RefusedWorkers = Workers
    /\ TraceWorkers \cap RefusedWorkers = {}
ReplayDecisionAgreement == (phase = "Done" /\ ~RowsLeftOut) => replay = play
ReplayUsageAgreement == (phase = "Done" /\ ~RowsLeftOut) => replayUsed = used
IndependentPreparationEnabled == phase = "Play" =>
  \A w \in Workers \ prepared : ENABLED Prepare(w)
IndependentReplayEnabled == phase = "Replay" =>
  \A w \in TraceWorkers : replay[w] = "Unseen" => ENABLED Replay(w)

\* Added by the ca-canary merge of 2026-11-25 (DR-139, round 3; F2, S5a).
RecordTypeOK ==
  /\ phase \in {"Play", "Replay", "Done", "Invalid"}
  /\ size \in [Workers -> 1..MaxSize]
  /\ bytes \in Nat
  /\ limited \in BOOLEAN
  /\ named \in Workers \cup {0}
  /\ forged \in BOOLEAN
  /\ verdict \in {"Pending", "Accept", "Reject"}
  /\ checked \in Workers \cup {0}
  /\ limited <=> named \in Workers
  \* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): a forged record has a
  \* limit (Forge), or it leaves out rows of a play that decided every attempt (ForgeOmission). It
  \* was:
  \* /\ forged => limited
  /\ RowsLeftOut =>
       /\ \A w \in Workers : play[w] \in {"Accepted", "Denied"}
       /\ TraceWorkers # Workers
  \* Added by the ca-canary merge of 2026-11-28 (DR-139; K3-1): the potential parts.
  /\ regs \in [Workers -> SUBSET PotentialRegions]
  /\ seal \in [Workers -> PotentialSeals]

\* Changed by the ca-canary merge of 2026-11-25 (DR-139, revised section 6.1 of the recording
\* format): the four invariants below are the S5a parts of RecordWithinCaps,
\* EveryRunHasAnOutcome, HonestLimitAccepted and ForgedLimitRejected, which the end of the
\* module defines with their V4 parts. It was:
\* RecordWithinCaps == Len(trace) <= Cap /\ bytes <= Room
\*
\* EveryRunHasAnOutcome == phase # "Invalid"
\*
\* HonestLimitAccepted ==
\*   (phase = "Done" /\ ~forged) => (verdict = "Accept" /\ replay = play)
\*
\* ForgedLimitRejected ==
\*   (phase = "Done" /\ forged /\ ~Justified) => verdict = "Reject"
\* Changed by the ca-canary merge of 2026-11-28 (DR-139; K3-1): the potential parts of the granted
\* attempts stay within their limits, so the measurement of casper passes on the record. It was:
\* RecordWithinCapsS5a == Len(trace) <= Cap /\ bytes <= Room
RecordWithinCapsS5a == Len(trace) <= Cap /\ bytes <= Room /\ PotentialWithin(RecordPotential)

EveryRunHasAnOutcomeS5a == phase # "Invalid"

HonestLimitAcceptedS5a ==
  (phase = "Done" /\ ~forged) => (verdict = "Accept" /\ replay = play)

\* Added by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): some honest play makes the
\* record. Honest play names the first attempt that does not fit (Justified), or, without a limit,
\* it records every attempt (RecordDenied).
HonestlyMade == IF limited THEN Justified ELSE TraceWorkers = Workers

\* Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15; ARB4, Q4): replay rejects every
\* forged record that no honest play makes. Before ForgeOmission, every forged record had a limit,
\* so the two forms agree on the runs of the module before this change. It was:
\* ForgedLimitRejectedS5a ==
\*   (phase = "Done" /\ forged /\ ~Justified) => verdict = "Reject"
ForgedLimitRejectedS5a ==
  (phase = "Done" /\ forged /\ ~HonestlyMade) => verdict = "Reject"

(***************************************************************************)
(* Journal V4. Added by the ca-canary merge of 2026-11-25 (DR-139, section *)
(* 6.1 of revision 2 of the recording-format design, which closes M1, M4,  *)
(* M5, M6, M7 and N2 of its first review, with the decisions G, H1 and L1  *)
(* of its second review).                                                  *)
(*                                                                         *)
(* Two rows run in play. Row 1 is a produce with at most two candidate     *)
(* tuples; row 2 is a produce or a consume with at most one. Each event of *)
(* a row is admitted against one limit L of the evidence (one component;   *)
(* the Rocq lemma margin_only_difference covers every component). The      *)
(* stages of a row are Start, Intro, then (CommSource, AttemptTest,        *)
(* Refusal)* for the tuples that the owner refuses, then CommSource and    *)
(* the COMM attempt (revised F3).                                          *)
(* - Start costs 1, plus 1 for a predecessor edge: a row that shares a     *)
(*   channel with the other row starts after the other row finished (the   *)
(*   lock), and records the edge.                                          *)
(* - Intro costs 1. An unpreparable introduction never fits (F5).          *)
(* - CommSource picks an untried tuple c in any order (the DR-129          *)
(*   shuffle). It is tested at B(k) and adds a(c) (M5). a(c) is the bind   *)
(*   count of c, and k is the largest bind count of a candidate of the row *)
(*   (N2): a join like x & x has two binds on one channel. The pick is     *)
(*   recorded in the row as a SourceOnly COMM (tag 2).                     *)
(* - The attempt test costs A(c). The ticket of the preparation is taken   *)
(*   before M7 rows 2-6 run (H1), so an attempt whose observation cannot   *)
(*   be constructed or prepared is unpreparable and never fits (F5): play  *)
(*   names Attempt{row, Comm}, publishes the ticket, and the row keeps its *)
(*   source as COMM tag 2. A test that ends in an owner refusal adds       *)
(*   nothing (M1). A granted attempt adds A(c), and the row completes      *)
(*   Matched.                                                              *)
(* - Refusal is tested at O_max and adds O. It takes over the source of    *)
(*   its tuple (M1). A produce then tries its next tuple, or completes     *)
(*   Stored when none is left. A consume tries one tuple, so it completes  *)
(*   Stored (L1).                                                          *)
(* The first event that does not fit is named in the limit: Start,         *)
(* Attempt, Refusal or CommSource (G withdraws the OwnerTable limit). The  *)
(* refusal is sticky. A row in progress ends Rejected with the stages it   *)
(* recorded (F7): no introduction, or no COMM, or a SourceOnly COMM, with  *)
(* the refusals it recorded. A row that has not started records nothing.   *)
(*                                                                         *)
(* A dishonest proposer changes one thing: it names a pending event of     *)
(* play (ForgeName4), drops the last event of a complete row               *)
(* (TruncateRow4), or makes a consume with a refusal Rejected              *)
(* (ForgeConsume4). just4 says whether some honest play, in some racing    *)
(* order, makes the same record.                                           *)
(*                                                                         *)
(* Replay (Replay4) accepts the record when the decoder accepts each row   *)
(* (check 1), the used that it recomputes from the record is within L      *)
(* (check 2), the named event is met and does not fit (check 3: a Start    *)
(* after the drain; an attempt at the recorded pick, or unpreparable; a    *)
(* CommSource at B(k); a Refusal at O_max after the refusal is verified),  *)
(* the cross-checks of M6 hold (check 4), and each row re-executes with    *)
(* the recorded picks (checks 5 and 7, the verified refusals and the       *)
(* completion).                                                            *)
(*                                                                         *)
(* Scope: the COMM-stage candidate search of a CommSource row. Added by    *)
(* the ca-canary merge of 2026-11-28 (DR-139; DR-129 E3-a applied to this  *)
(* search; the coordinator's ruling of 2026-11-28 08:03 UTC, amended at    *)
(* 12:12 UTC). The rule covers two kinds of row: the row that the recorded *)
(* limit names, and every other row that the limit truncated after a       *)
(* granted introduction and before a COMM source (completion Rejected, no  *)
(* COMM), whether or not the limit names it. A candidate tuple of the      *)
(* model (Cands4, Admissible4) stands for a continuation whose patterns    *)
(* match data whose item tests pass, at S_r under Play-0. In the search of *)
(* either kind of row, a continuation whose commit can veto                *)
(* (Match::commit_may_veto) counts as a candidate by this spatial and item *)
(* match: replay does not evaluate its guard (nor the commit check inside  *)
(* match_data), because play evaluated the guard on its own random pick,   *)
(* and the record does not hold that pick. The model has no guards. It     *)
(* requires a candidate for both kinds of row: NamedCheck4 for the named   *)
(* row (:1110) and LiveRow4 for a truncated row (:1147). The bound check   *)
(* B(k) applies to the named row only.                                     *)
(*                                                                         *)
(* Residual R1 of DR-129 (a dishonest producer can claim Stored on a       *)
(* guarded continuation, as dev allows) now also includes a CommSource     *)
(* limit event named at a met limit on a guarded continuation whose guard  *)
(* vetoes every tuple. This power is narrower: it stops a run instead of   *)
(* suppressing a COMM, and the bound check stays exact. An unnamed         *)
(* truncated row counts a guarded continuation in the same way. That case  *)
(* is harmless: the run has already stopped at the named event, the        *)
(* deploy's writes roll back, and a stored row and a row truncated before  *)
(* its source carry the same admitted events and charges (an inference of  *)
(* the ruling).                                                            *)
(*                                                                         *)
(* Invariants of V4:                                                       *)
(*   PickRecordedBeforeCandidateCost                                       *)
(*                          a candidate-dependent cost is tested only      *)
(*                          after the pick is recorded in the row.         *)
(*   TruncatedRowsEncodable the decoder accepts every truncated state of   *)
(*                          play under a limit, and no Rejected row        *)
(*                          without a limit. Every truncated row of an     *)
(*                          honest record is such a state.                 *)
(*   AcceptedStatesReachable                                               *)
(*                          every row state that the decoder accepts is a  *)
(*                          state that play reaches (PlayRowState4). Every *)
(*                          row of an honest record is in PlayRowState4.   *)
(*   HonestLimitAccepted    replay accepts every honest record.            *)
(*   ForgedLimitRejected    replay rejects every record that no honest     *)
(*                          play makes.                                    *)
(*   MarginOnlyDifference   R_bnd and R_act add the same amounts, and they *)
(*                          first decide differently only at a CommSource  *)
(*                          or Refusal test with U + a <= L < U + B (M5).  *)
(*   BoundCoversCandidate   a(c) <= B(k) for every candidate (N2).         *)
(*   EveryRunHasAnOutcome   no preparation error invalidates the recording *)
(*                          or halts play.                                 *)
(*   RecordWithinCaps       the actual bytes of the record are within L.   *)
(*                                                                         *)
(* Failing configurations (constant Defect), each with its target:         *)
(*   UnrecordedPick         the CommSource stage does not record the pick; *)
(*                          PickRecordedBeforeCandidateCost.               *)
(*   V3Encoding             the decoder of V3; TruncatedRowsEncodable.     *)
(*   TruncatedRefusalsRejected                                             *)
(*                          no M4 arms; TruncatedRowsEncodable.            *)
(*   ConsumeRejectedRefusals                                               *)
(*                          the decoder also accepts a consume with        *)
(*                          refusals in a Rejected row (the arm that L1    *)
(*                          leaves out); AcceptedStatesReachable.          *)
(*   ReplayCanonicalPick    replay picks in the fixed order;               *)
(*                          HonestLimitAccepted.                           *)
(*   BoundFromPick          the CommSource bound comes from the pick, so   *)
(*                          replay, which has no pick, uses the first      *)
(*                          candidate; HonestLimitAccepted.                *)
(*   StartCostAtMeet        replay computes a named Start when it meets    *)
(*                          it; HonestLimitAccepted.                       *)
(*   SourceCountedTwice     a Refusal counts its source again (the         *)
(*                          review's M1); HonestLimitAccepted.             *)
(*   TruncatedPredecessor   no check of truncated predecessors (M6);       *)
(*                          ForgedLimitRejected.                           *)
(*   BoundInUsed            used counts a source at its bound (the old     *)
(*                          rule); MarginOnlyDifference.                   *)
(*   FootprintCountBound    k counts the deduplicated footprint;           *)
(*                          BoundCoversCandidate.                          *)
(*   PrepareErrorDropsTicket                                               *)
(*                          an unpreparable attempt drops its ticket, and  *)
(*                          the ticket invalidates the recording;          *)
(*                          EveryRunHasAnOutcome.                          *)
(*   PrepareErrorBeforeTicket                                              *)
(*                          the construction (M7 rows 2-6) runs before the *)
(*                          ticket, so its error leaves a row with a       *)
(*                          source and no COMM; finish_operation rejects   *)
(*                          the row (nr/operations.rs:430-437), and play   *)
(*                          halts; EveryRunHasAnOutcome.                   *)
(* The two ticket configurations have unpreparable COMM attempts only, so  *)
(* the error is at the step from the CommSource to the attempt (H1).       *)
(* UnrecordedPick, V3Encoding, TruncatedRefusalsRejected and               *)
(* FootprintCountBound run with quiet scenarios (Quiet4): no limit is      *)
(* reached and no event is unpreparable. With a limit, each of them also   *)
(* makes replay reject honest records, and the cross-checks of each        *)
(* configuration show that it refutes only its target.                     *)
(***************************************************************************)

InProgress4 == {"Intro", "Src", "Att", "Ref"}
Other4(r) == 3 - r
Never4 == 1000

\* The candidate profiles. a(c) is the bind count of the tuple; a repeated channel counts once
\* per bind (N2).
\*   "a"  one bind, attempt cost 1
\*   "b"  two binds on two channels, attempt cost 2
\*   "x"  two binds on one channel (a join like x & x), attempt cost 1
\*   "r"  one bind; the owner refuses the tuple
\*   "u"  one bind; the observation of the attempt cannot be constructed or prepared (M7 rows
\*        2-7)
Profiles4 == {"a", "b", "x", "r", "u"}
PBinds4(p) == IF p \in {"b", "x"} THEN 2 ELSE 1
PChannels4(p) == IF p = "b" THEN {"c", "d"} ELSE {"c"}
PAtt4(p) == IF p = "b" THEN 2 ELSE 1
PRefuses4(p) == p = "r"
PUnprep4(p) == p = "u"

Quiet4 == Defect \in {"UnrecordedPick", "V3Encoding", "TruncatedRefusalsRejected",
                      "FootprintCountBound"}
ProfileChoices4 == IF Quiet4 THEN Profiles4 \ {"u"} ELSE Profiles4
LimitChoices4 == IF Quiet4 THEN {99} ELSE 2..7
IntroUnprepChoices4 ==
  IF Quiet4 \/ Defect \in {"PrepareErrorDropsTicket", "PrepareErrorBeforeTicket"} THEN {0}
  ELSE {0, 1, 2}
Lists4(n) ==
  {<<>>} \cup {<<p>> : p \in ProfileChoices4}
         \cup (IF n = 2 THEN {<<p, q>> : p \in ProfileChoices4, q \in ProfileChoices4} ELSE {})

ScenariosOver4(limits, introUnprep) ==
  {[L |-> l, kind |-> <<"Produce", k>>, cands |-> <<c1, c2>>, iun |-> iu, shared |-> sh] :
     l \in limits, k \in {"Produce", "Consume"}, c1 \in Lists4(2), c2 \in Lists4(1),
     iu \in introUnprep, sh \in BOOLEAN}
Scenarios4 == ScenariosOver4(LimitChoices4, IntroUnprepChoices4)

Lim4 == scen4.L
Kind4(r) == scen4.kind[r]
Cands4(r) == DOMAIN scen4.cands[r]
Prof4(r, c) == scen4.cands[r][c]
Binds4(r, c) == PBinds4(Prof4(r, c))
Att4(r, c) == PAtt4(Prof4(r, c))
Refuses4(r, c) == PRefuses4(Prof4(r, c))
Unprep4(r, c) == PUnprep4(Prof4(r, c))
IntroUnprep4(r) == scen4.iun = r

\* N2: k is the largest bind count of a candidate, with repeats. The footprint count of
\* locked_footprint deduplicates the channels.
K4(r) ==
  IF Cands4(r) = {} THEN 0
  ELSE CHOOSE m \in {Binds4(r, c) : c \in Cands4(r)} : \A c \in Cands4(r) : Binds4(r, c) <= m
Footprint4(r) == Cardinality(UNION {PChannels4(Prof4(r, c)) : c \in Cands4(r)})
KUsed4(r) == IF Defect = "FootprintCountBound" THEN Footprint4(r) ELSE K4(r)

\* comm_source_bound (B), the refusal overhead (O) and its bound (O_max).
B4(k) == k
O4 == 1
OMax4 == 2

RefSet4(r) == {rec4[r].refs[i] : i \in DOMAIN rec4[r].refs}
Untried4(r) == Cands4(r) \ (RefSet4(r) \cup {cur4[r]})

\* The rule of play (R_bnd): the cost that each event is tested at, and the amount that it
\* adds when it is admitted.
StartCost4(r) == 1 + (IF scen4.shared /\ rec4[Other4(r)].started THEN 1 ELSE 0)
BTest4(r, c) == IF Defect = "BoundFromPick" THEN B4(Binds4(r, c)) ELSE B4(KUsed4(r))
SrcAdd4(r, c) == IF Defect = "BoundInUsed" THEN B4(KUsed4(r)) ELSE Binds4(r, c)
RefTest4(r) == IF Defect = "SourceCountedTwice" THEN B4(KUsed4(r)) + OMax4 ELSE OMax4
RefAdd4(r, c) == IF Defect = "SourceCountedTwice" THEN Binds4(r, c) + O4 ELSE O4

\* R_act: the rule of play with each bound (B(k), O_max) replaced by the actual cost it
\* bounds. It tests each event at the amount it adds.
SrcAct4(r, c) == Binds4(r, c)
RefAct4(r, c) == IF Defect = "SourceCountedTwice" THEN Binds4(r, c) + O4 ELSE O4

\* M5: R_act runs beside play on the same events with its own used (shadow4), up to the first
\* event that the two rules decide differently. div4 records that event.
Shadow4(kind, bTest, aTest, aAdd) ==
  IF div4 # "None" THEN <<shadow4, div4>>
  ELSE LET bFits == used4 + bTest <= Lim4
           aFits == shadow4 + aTest <= Lim4
       IN IF bFits = aFits
            THEN <<IF aFits THEN shadow4 + aAdd ELSE shadow4, "None">>
            ELSE <<shadow4,
                   IF ~bFits /\ aFits /\ kind \in {"CommSource", "Refusal"} /\ shadow4 = used4
                   THEN "Margin" ELSE "Other">>
SetShadow4(kind, bTest, aTest, aAdd) ==
  LET s == Shadow4(kind, bTest, aTest, aAdd) IN shadow4' = s[1] /\ div4' = s[2]

\* A refused event records nothing, and the refusal is sticky (S5a). A row in progress ends
\* Rejected with the stages it recorded (F7). A row that has not started records nothing.
TruncateAll4(lim) ==
  /\ limit4' = lim
  /\ pc4' = [q \in Rows4 |-> CASE pc4[q] \in InProgress4 -> "Trunc"
                              [] pc4[q] = "Start" -> "NoRow"
                              [] OTHER -> pc4[q]]
  /\ rec4' = [q \in Rows4 |-> IF pc4[q] \in InProgress4
                               THEN [rec4[q] EXCEPT !.comp = "Rejected"] ELSE rec4[q]]
  /\ phase4' = "Sealed"

PlayStep4 == phase4 = "Play" /\ limit4 = NoLimit4

Invalidate4 ==
  /\ phase4' = "Invalid"
  /\ UNCHANGED <<scen4, pc4, cur4, rec4, used4, shadow4, div4, limit4, forged4, just4, verdict4>>

\* Play returns an error: finish_operation rejects a row that has a source and no COMM when no
\* event is named (nr/operations.rs:430-437).
Halt4 ==
  /\ phase4' = "Halted"
  /\ UNCHANGED <<scen4, pc4, cur4, rec4, used4, shadow4, div4, limit4, forged4, just4, verdict4>>

\* A row that shares a channel with the other row starts only when the other row is not in
\* progress (the lock of the channel).
StartRow4(r) ==
  /\ PlayStep4
  /\ pc4[r] = "Start"
  /\ ~(scen4.shared /\ pc4[Other4(r)] \in InProgress4)
  /\ LET t == StartCost4(r) IN
     /\ SetShadow4("Start", t, t, t)
     /\ IF used4 + t <= Lim4
          THEN /\ used4' = used4 + t
               /\ rec4' = [rec4 EXCEPT ![r].started = TRUE,
                                       ![r].pred = IF scen4.shared /\ rec4[Other4(r)].started
                                                   THEN Other4(r) ELSE 0]
               /\ pc4' = [pc4 EXCEPT ![r] = "Intro"]
               /\ UNCHANGED <<phase4, limit4>>
          ELSE /\ TruncateAll4([kind |-> "Start", row |-> r])
               /\ UNCHANGED used4
  /\ UNCHANGED <<scen4, cur4, forged4, just4, verdict4>>

Introduce4(r) ==
  /\ PlayStep4
  /\ pc4[r] = "Intro"
  /\ IF IntroUnprep4(r) /\ Defect = "PrepareErrorDropsTicket"
       THEN Invalidate4
       ELSE LET t == IF IntroUnprep4(r) THEN Never4 ELSE 1 IN
            /\ SetShadow4("Attempt", t, t, t)
            /\ IF used4 + t <= Lim4
                 THEN /\ used4' = used4 + t
                      /\ rec4' = [rec4 EXCEPT ![r].intro = "Granted",
                                              ![r].comp = IF Cands4(r) = {} THEN "Stored"
                                                          ELSE "Pending"]
                      /\ pc4' = [pc4 EXCEPT ![r] = IF Cands4(r) = {} THEN "Fin" ELSE "Src"]
                      /\ UNCHANGED <<phase4, limit4>>
                 ELSE /\ TruncateAll4([kind |-> "AttIntro", row |-> r])
                      /\ UNCHANGED used4
            /\ UNCHANGED <<scen4, cur4, forged4, just4, verdict4>>

PickSource4(r, c) ==
  /\ PlayStep4
  /\ pc4[r] = "Src"
  /\ c \in Untried4(r)
  /\ LET bTest == BTest4(r, c) IN
     /\ SetShadow4("CommSource", bTest, SrcAct4(r, c), SrcAct4(r, c))
     /\ IF used4 + bTest <= Lim4
          THEN /\ used4' = used4 + SrcAdd4(r, c)
               /\ cur4' = [cur4 EXCEPT ![r] = c]
               /\ rec4' = IF Defect = "UnrecordedPick" THEN rec4
                          ELSE [rec4 EXCEPT ![r].comm = 2, ![r].src = c]
               /\ pc4' = [pc4 EXCEPT ![r] = "Att"]
               /\ UNCHANGED <<phase4, limit4>>
          ELSE /\ TruncateAll4([kind |-> "CommSource", row |-> r])
               /\ UNCHANGED <<used4, cur4>>
  /\ UNCHANGED <<scen4, forged4, just4, verdict4>>

TryAttempt4(r) ==
  /\ PlayStep4
  /\ pc4[r] = "Att"
  /\ LET c == cur4[r] IN
     CASE Unprep4(r, c) /\ Defect = "PrepareErrorDropsTicket" -> Invalidate4
       [] Unprep4(r, c) /\ Defect = "PrepareErrorBeforeTicket" ->
            \* No ticket is taken, so no event is named. The row keeps its source (COMM tag 2)
            \* and has no COMM.
            Halt4
       [] OTHER ->
            LET t == IF Unprep4(r, c) THEN Never4 ELSE Att4(r, c) IN
            /\ IF used4 + t > Lim4
                 THEN /\ SetShadow4("Attempt", t, t, t)
                      /\ TruncateAll4([kind |-> "AttComm", row |-> r])
                      /\ UNCHANGED <<used4, cur4>>
                 ELSE IF Refuses4(r, c)
                   THEN /\ SetShadow4("Attempt", t, t, 0)
                        /\ pc4' = [pc4 EXCEPT ![r] = "Ref"]
                        /\ UNCHANGED <<phase4, rec4, used4, cur4, limit4>>
                   ELSE /\ SetShadow4("Attempt", t, t, t)
                        /\ used4' = used4 + t
                        /\ rec4' = [rec4 EXCEPT ![r].comm = 1, ![r].src = c,
                                                ![r].comp = "Matched"]
                        /\ pc4' = [pc4 EXCEPT ![r] = "Fin"]
                        /\ cur4' = [cur4 EXCEPT ![r] = 0]
                        /\ UNCHANGED <<phase4, limit4>>
            /\ UNCHANGED <<scen4, forged4, just4, verdict4>>

RecordRefusal4(r) ==
  /\ PlayStep4
  /\ pc4[r] = "Ref"
  /\ LET c == cur4[r]
         bTest == RefTest4(r)
         done == Kind4(r) = "Consume" \/ Cands4(r) \ (RefSet4(r) \cup {c}) = {}
     IN /\ SetShadow4("Refusal", bTest, RefAct4(r, c), RefAct4(r, c))
        /\ IF used4 + bTest <= Lim4
             THEN /\ used4' = used4 + RefAdd4(r, c)
                  /\ rec4' = [rec4 EXCEPT ![r].refs = Append(rec4[r].refs, c), ![r].comm = 0,
                                          ![r].src = 0,
                                          ![r].comp = IF done THEN "Stored" ELSE "Pending"]
                  /\ pc4' = [pc4 EXCEPT ![r] = IF done THEN "Fin" ELSE "Src"]
                  /\ cur4' = [cur4 EXCEPT ![r] = 0]
                  /\ UNCHANGED <<phase4, limit4>>
             ELSE /\ TruncateAll4([kind |-> "Refusal", row |-> r])
                  /\ UNCHANGED <<used4, cur4>>
  /\ UNCHANGED <<scen4, forged4, just4, verdict4>>

\* Play reaches no limit, and the record has no limit (G: there is no OwnerTable stop).
SealPlay4 ==
  /\ PlayStep4
  /\ \A r \in Rows4 : pc4[r] = "Fin"
  /\ phase4' = "Sealed"
  /\ UNCHANGED <<scen4, pc4, cur4, rec4, used4, shadow4, div4, limit4, forged4, just4, verdict4>>

\* The forger names a pending event e and refuses it. The record is honest exactly when e does
\* not fit under the rule of play.
ForgeAt4(lim, justified) ==
  /\ TruncateAll4(lim)
  /\ forged4' = TRUE
  /\ just4' = justified
  /\ UNCHANGED <<scen4, cur4, used4, shadow4, div4, verdict4>>

ForgeName4 ==
  /\ PlayStep4
  /\ \E r \in Rows4 :
       \/ /\ pc4[r] = "Start"
          /\ ~(scen4.shared /\ pc4[Other4(r)] \in InProgress4)
          /\ ForgeAt4([kind |-> "Start", row |-> r], used4 + StartCost4(r) > Lim4)
       \/ /\ pc4[r] = "Intro"
          /\ ForgeAt4([kind |-> "AttIntro", row |-> r], IntroUnprep4(r) \/ used4 + 1 > Lim4)
       \/ /\ pc4[r] = "Src"
          /\ ForgeAt4([kind |-> "CommSource", row |-> r],
                      \E c \in Untried4(r) : used4 + BTest4(r, c) > Lim4)
       \/ /\ pc4[r] = "Att"
          /\ ForgeAt4([kind |-> "AttComm", row |-> r],
                      Unprep4(r, cur4[r]) \/ used4 + Att4(r, cur4[r]) > Lim4)
       \/ /\ pc4[r] = "Att"
          /\ ~Unprep4(r, cur4[r])
          /\ used4 + Att4(r, cur4[r]) <= Lim4
          /\ ~Refuses4(r, cur4[r])
          /\ ForgeAt4([kind |-> "Refusal", row |-> r], FALSE)
       \/ /\ pc4[r] = "Ref"
          /\ ForgeAt4([kind |-> "Refusal", row |-> r], used4 + RefTest4(r) > Lim4)

\* The named event does not fit at used U under the rule of play.
NamedRefusedAt4(U) ==
  LET k == limit4.kind
      r == limit4.row
  IN CASE k = "Start" -> U + StartCost4(r) > Lim4
       [] k = "AttIntro" -> IntroUnprep4(r) \/ U + 1 > Lim4
       [] k = "AttComm" ->
            rec4[r].comm = 2 /\ (Unprep4(r, rec4[r].src) \/ U + Att4(r, rec4[r].src) > Lim4)
       [] k = "Refusal" ->
            rec4[r].comm = 2 /\ Refuses4(r, rec4[r].src) /\ U + RefTest4(r) > Lim4
       [] k = "CommSource" -> \E c \in Untried4(r) : U + BTest4(r, c) > Lim4
       [] OTHER -> FALSE

\* q is a predecessor of the named event: the recorded edge of the named row, or a row that
\* shares a channel with a named Start (its edges after the drain).
PredOfNamed4(q) ==
  IF limit4.kind = "Start" THEN scen4.shared ELSE rec4[limit4.row].pred = q

\* The last event of a complete row and the amount that play added for it.
DropLast4(q) ==
  LET R == rec4[q]
      n == Len(R.refs)
  IN CASE R.comm = 1 ->
            [rec |-> [R EXCEPT !.comm = 2, !.comp = "Rejected"], cost |-> Att4(q, R.src)]
       [] n > 0 ->
            [rec |-> [R EXCEPT !.refs = SubSeq(R.refs, 1, n - 1), !.comm = 2,
                               !.src = R.refs[n], !.comp = "Rejected"],
             cost |-> RefAdd4(q, R.refs[n])]
       [] OTHER ->
            [rec |-> [R EXCEPT !.intro = "Absent", !.comp = "Rejected"], cost |-> 1]

\* The forger drops the last event of a complete row, as if the event came after the named
\* event in a racing order. That order exists when the row is not a predecessor of the named
\* event and the named event still does not fit.
TruncateRow4 ==
  /\ phase4 = "Sealed"
  /\ ~forged4
  /\ \E q \in Rows4 :
       /\ pc4[q] = "Fin"
       /\ LET d == DropLast4(q) IN
          /\ rec4' = [rec4 EXCEPT ![q] = d.rec]
          /\ pc4' = [pc4 EXCEPT ![q] = "Trunc"]
          /\ forged4' = TRUE
          /\ just4' = /\ limit4.kind # "None"
                      /\ ~PredOfNamed4(q)
                      /\ NamedRefusedAt4(used4 - d.cost)
  /\ UNCHANGED <<phase4, scen4, cur4, used4, shadow4, div4, limit4, verdict4>>

\* L1: the forger makes a consume that recorded a refusal and completed Stored a Rejected row.
ForgeConsume4 ==
  /\ phase4 = "Sealed"
  /\ ~forged4
  /\ \E q \in Rows4 :
       /\ Kind4(q) = "Consume"
       /\ pc4[q] = "Fin"
       /\ rec4[q].comp = "Stored"
       /\ rec4[q].refs # <<>>
       /\ rec4' = [rec4 EXCEPT ![q].comp = "Rejected"]
       /\ pc4' = [pc4 EXCEPT ![q] = "Trunc"]
       /\ limit4' = IF limit4 = NoLimit4 THEN [kind |-> "CommSource", row |-> q] ELSE limit4
  /\ forged4' = TRUE
  /\ just4' = FALSE
  /\ UNCHANGED <<phase4, scen4, cur4, used4, shadow4, div4, verdict4>>

RecordedRows4 == {r \in Rows4 : rec4[r].started}

\* The shape of a row, as the decoder and check_refusals see it.
Shape4(r) ==
  [kind |-> Kind4(r), intro |-> rec4[r].intro, comm |-> rec4[r].comm,
   hasRefs |-> rec4[r].refs # <<>>, comp |-> rec4[r].comp]
Shapes4 ==
  [kind : {"Produce", "Consume"}, intro : {"Absent", "Granted"}, comm : {0, 1, 2},
   hasRefs : BOOLEAN, comp : {"Stored", "Matched", "Rejected"}]
LimitKinds4 == {"None", "Start", "AttIntro", "AttComm", "Refusal", "CommSource"}

\* The truncated states of play (F7, with L1): no introduction and nothing else; or a granted
\* introduction with no COMM or a SourceOnly COMM, with refusals only on a produce.
HonestTruncated4(s) ==
  /\ s.comp = "Rejected"
  /\ \/ s.intro = "Absent" /\ s.comm = 0 /\ ~s.hasRefs
     \/ s.intro = "Granted" /\ s.comm \in {0, 2} /\ (s.hasRefs => s.kind = "Produce")

\* The M4 arms of check_refusals: L1 keeps only (Produce, Rejected).
RefusalArm4(kind) ==
  CASE Defect = "TruncatedRefusalsRejected" -> FALSE
    [] Defect = "ConsumeRejectedRefusals" -> TRUE
    [] OTHER -> kind = "Produce"

\* Check 1: the acceptance rule of the decoder and the journal check for one row.
AcceptShape4(s, lk) ==
  IF s.comp # "Rejected"
    THEN /\ s.intro = "Granted"
         /\ (s.comp = "Matched") = (s.comm = 1)
         /\ s.comm # 2
         /\ s.hasRefs => (s.kind = "Produce" \/ s.comp = "Stored")
    ELSE /\ Defect # "V3Encoding"
         /\ lk # "None"
         /\ \/ s.intro = "Absent" /\ s.comm = 0 /\ ~s.hasRefs
            \/ s.intro = "Granted" /\ s.comm \in {0, 2} /\ (s.hasRefs => RefusalArm4(s.kind))

\* Check 2: replay recomputes used from the record and counts each source once (M1). atBound
\* counts sources at the bound (the defect BoundInUsed, in play and replay alike).
SourceCost4(r, c, atBound) == IF atBound THEN B4(KUsed4(r)) ELSE Binds4(r, c)
RowCost4(r, atBound) ==
  LET R == rec4[r]
      n == Len(R.refs)
  IN IF ~R.started THEN 0
     ELSE 1 + (IF R.pred # 0 THEN 1 ELSE 0)
          + (IF R.intro = "Granted" THEN 1 ELSE 0)
          + (IF n >= 1 THEN SourceCost4(r, R.refs[1], atBound) + O4 ELSE 0)
          + (IF n >= 2 THEN SourceCost4(r, R.refs[2], atBound) + O4 ELSE 0)
          + (IF R.comm \in {1, 2} THEN SourceCost4(r, R.src, atBound) ELSE 0)
          + (IF R.comm = 1 THEN Att4(r, R.src) ELSE 0)
UsedTotal4 == RowCost4(1, Defect = "BoundInUsed") + RowCost4(2, Defect = "BoundInUsed")
ActualCost4 == RowCost4(1, FALSE) + RowCost4(2, FALSE)

\* The tuples that a further COMM of row r can try in replay. A consume tries one tuple.
RecTried4(r) == RefSet4(r) \cup (IF rec4[r].comm \in {1, 2} THEN {rec4[r].src} ELSE {})
Admissible4(r) ==
  IF Kind4(r) = "Consume" /\ rec4[r].refs # <<>> THEN {} ELSE Cands4(r) \ RecTried4(r)
Canonical4(S) == CHOOSE c \in S : \A d \in S : c <= d
ReplayBound4(r) ==
  IF Defect = "BoundFromPick" THEN B4(Binds4(r, Canonical4(Admissible4(r)))) ELSE B4(KUsed4(r))
\* met: the recorded rows that replay has run when it checks a named Start. The design checks
\* after the drain, when met holds every recorded row.
ReplayStartCost4(r, met) == 1 + (IF scen4.shared /\ Other4(r) \in met THEN 1 ELSE 0)

\* Check 3: the named event is met and does not fit at the used of the record.
NamedCheck4(met) ==
  LET k == limit4.kind
      r == limit4.row
      U == UsedTotal4
  IN CASE k = "None" -> TRUE
       [] k = "Start" -> ~rec4[r].started /\ U + ReplayStartCost4(r, met) > Lim4
       [] k = "AttIntro" -> IntroUnprep4(r) \/ U + 1 > Lim4
       [] k = "AttComm" ->
            rec4[r].comm = 2 /\ (Unprep4(r, rec4[r].src) \/ U + Att4(r, rec4[r].src) > Lim4)
       [] k = "Refusal" ->
            /\ rec4[r].comm = 2
            /\ Refuses4(r, rec4[r].src) /\ ~Unprep4(r, rec4[r].src)
            /\ U + OMax4 > Lim4
       [] k = "CommSource" -> Admissible4(r) # {} /\ U + ReplayBound4(r) > Lim4

\* Check 4: the cross-checks of M6.
CrossCheck4 ==
  LET k == limit4.kind
      r == limit4.row
  IN /\ CASE k = "AttIntro" -> rec4[r].started /\ rec4[r].intro = "Absent"
          [] k = "AttComm" -> rec4[r].started /\ rec4[r].comm = 2
          [] k = "Refusal" ->
               /\ rec4[r].started
               /\ rec4[r].intro = "Granted"
               /\ rec4[r].comm = 2
               /\ rec4[r].comp = "Rejected"
          [] k = "CommSource" ->
               /\ rec4[r].started
               /\ rec4[r].intro = "Granted"
               /\ rec4[r].comm = 0
               /\ rec4[r].comp = "Rejected"
          [] OTHER -> TRUE
     /\ (k # "None" /\ Defect # "TruncatedPredecessor") =>
          \A q \in RecordedRows4 \ {r} : rec4[q].comp = "Rejected" => ~PredOfNamed4(q)

\* Checks 5 and 7: replay re-executes the row with the recorded picks. Each refusal is verified,
\* a truncated row is reached at its missing stage, and the completion matches.
LiveRow4(r) ==
  LET R == rec4[r]
      picks == R.refs \o (IF R.comm \in {1, 2} THEN <<R.src>> ELSE <<>>)
  IN /\ \A i \in DOMAIN picks : picks[i] \in Cands4(r)
     /\ Cardinality({picks[i] : i \in DOMAIN picks}) = Len(picks)
     /\ \A i \in DOMAIN R.refs : Refuses4(r, R.refs[i]) /\ ~Unprep4(r, R.refs[i])
     /\ Defect = "ReplayCanonicalPick" => \A i \in DOMAIN picks : picks[i] = i
     /\ Kind4(r) = "Consume" => Len(picks) <= 1
     /\ R.comm = 1 => (~Refuses4(r, R.src) /\ ~Unprep4(r, R.src))
     /\ CASE R.comp = "Matched" -> R.intro = "Granted" /\ R.comm = 1
          [] R.comp = "Stored" -> R.intro = "Granted" /\ R.comm = 0 /\ Admissible4(r) = {}
          [] R.comp = "Rejected" ->
               \/ R.intro = "Absent" /\ R.comm = 0 /\ R.refs = <<>>
               \/ R.intro = "Granted" /\ R.comm = 0 /\ Admissible4(r) # {}
               \/ R.intro = "Granted" /\ R.comm = 2
          [] OTHER -> FALSE

ReplayAccepts4(met) ==
  /\ \A r \in RecordedRows4 : AcceptShape4(Shape4(r), limit4.kind)
  /\ UsedTotal4 <= Lim4
  /\ NamedCheck4(met)
  /\ CrossCheck4
  /\ \A r \in RecordedRows4 : LiveRow4(r)
  /\ limit4 = NoLimit4 => RecordedRows4 = Rows4

MetChoices4 ==
  IF Defect = "StartCostAtMeet" /\ limit4.kind = "Start"
    THEN SUBSET RecordedRows4 ELSE {RecordedRows4}

Replay4 ==
  /\ phase4 = "Sealed"
  /\ \E met \in MetChoices4 : verdict4' = IF ReplayAccepts4(met) THEN "Accept" ELSE "Reject"
  /\ phase4' = "Done"
  /\ UNCHANGED <<scen4, pc4, cur4, rec4, used4, shadow4, div4, limit4, forged4, just4>>

InitV4 ==
  /\ phase = "Play"
  /\ costs = [w \in Workers |-> 0]
  /\ prepared = {}
  /\ play = [w \in Workers |-> "Unseen"]
  /\ trace = <<>>
  /\ used = 0
  /\ replay = [w \in Workers |-> "Unseen"]
  /\ replayUsed = 0
  /\ size = [w \in Workers |-> 1]
  /\ bytes = 0
  /\ limited = FALSE
  /\ named = 0
  /\ forged = FALSE
  /\ verdict = "Pending"
  /\ checked = 0
  /\ phase4 = "Play"
  /\ scen4 \in Scenarios4
  /\ FreshV4

NextV4 ==
  \/ \E r \in Rows4 :
       \/ StartRow4(r) \/ Introduce4(r) \/ TryAttempt4(r) \/ RecordRefusal4(r)
       \/ \E c \in Cands4(r) : PickSource4(r, c)
  \/ SealPlay4
  \/ ForgeName4
  \/ TruncateRow4
  \/ ForgeConsume4
  \/ Replay4

\* Changed by the ca-canary merge of 2026-11-28 (DR-139; K3-1): the attempts of S5a carry no
\* potential parts. It was:
\* SpecV4 == InitV4 /\ [][NextV4 /\ UNCHANGED allVars]_<<allVars, v4>>
SpecV4 == InitV4 /\ NoPotential /\ [][NextV4 /\ UNCHANGED <<allVars, pot>>]_<<allVars, v4, pot>>

TypeOK4 ==
  /\ phase4 \in {"Idle", "Play", "Sealed", "Done", "Invalid", "Halted"}
  /\ pc4 \in [Rows4 -> {"Start", "Intro", "Src", "Att", "Ref", "Fin", "Trunc", "NoRow"}]
  /\ cur4 \in [Rows4 -> 0..2]
  /\ used4 \in Nat
  /\ shadow4 \in Nat
  /\ div4 \in {"None", "Margin", "Other"}
  /\ limit4.kind \in LimitKinds4
  /\ forged4 \in BOOLEAN
  /\ just4 \in BOOLEAN
  /\ verdict4 \in {"Pending", "Accept", "Reject"}

PickRecordedBeforeCandidateCost ==
  \A r \in Rows4 : pc4[r] = "Att" => (rec4[r].comm = 2 /\ rec4[r].src = cur4[r])

\* The decoder accepts every truncated state of play under each limit, and no Rejected row
\* without a limit (a constant).
TruncatedShapesAccepted4 ==
  \A s \in Shapes4, lk \in LimitKinds4 :
    s.comp = "Rejected" =>
      /\ (HonestTruncated4(s) /\ lk # "None") => AcceptShape4(s, lk)
      /\ lk = "None" => ~AcceptShape4(s, lk)

TruncatedRowsEncodable ==
  /\ TruncatedShapesAccepted4
  /\ (phase4 \in {"Sealed", "Done"} /\ ~forged4) =>
       \A r \in RecordedRows4 :
         rec4[r].comp = "Rejected" => (HonestTruncated4(Shape4(r)) /\ limit4.kind # "None")

\* The row states that play reaches. A complete row has a granted introduction. A Matched row
\* has a linked COMM (tag 1), and only a produce has refusals before it: a consume tries one
\* tuple and completes Stored after a refusal (L1). A Stored row has no COMM. A Rejected row is
\* a truncated state of play, under a limit.
PlayRowState4(s, lk) ==
  CASE s.comp = "Matched" ->
         s.intro = "Granted" /\ s.comm = 1 /\ (s.hasRefs => s.kind = "Produce")
    [] s.comp = "Stored" -> s.intro = "Granted" /\ s.comm = 0
    [] s.comp = "Rejected" -> HonestTruncated4(s) /\ lk # "None"
    [] OTHER -> FALSE

\* Every row state that the decoder accepts is reachable in play (a constant), and every row of
\* an honest record is a state of PlayRowState4.
AcceptedStatesReachable ==
  /\ \A s \in Shapes4, lk \in LimitKinds4 : AcceptShape4(s, lk) => PlayRowState4(s, lk)
  /\ (phase4 \in {"Sealed", "Done"} /\ ~forged4) =>
       \A r \in RecordedRows4 : PlayRowState4(Shape4(r), limit4.kind)

MarginOnlyDifference == div4 # "Other" /\ (div4 = "None" => shadow4 = used4)

BoundCoversCandidate ==
  phase4 # "Idle" => \A r \in Rows4 : \A c \in Cands4(r) : Binds4(r, c) <= B4(KUsed4(r))

\* Added by the ca-canary merge of 2026-11-25 (DR-139, revised section 6.1 of the recording
\* format): each invariant below is the conjunction of its S5a part and its V4 part.
RecordWithinCaps == RecordWithinCapsS5a /\ (phase4 # "Idle" => ActualCost4 <= Lim4)

EveryRunHasAnOutcome == EveryRunHasAnOutcomeS5a /\ phase4 \notin {"Invalid", "Halted"}

HonestLimitAccepted ==
  /\ HonestLimitAcceptedS5a
  /\ (phase4 = "Done" /\ ~forged4) => verdict4 = "Accept"

ForgedLimitRejected ==
  /\ ForgedLimitRejectedS5a
  /\ (phase4 = "Done" /\ forged4 /\ ~just4) => verdict4 = "Reject"
=============================================================================
