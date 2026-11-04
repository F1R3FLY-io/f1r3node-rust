------------------------------ MODULE FsUndo ------------------------------
(***************************************************************************)
(* DR-136: a model of a proposed design, the proposer's undo journal for   *)
(* consensus file changes. The node does not implement this journal; the   *)
(* branch fixes H7 with the self-replay echo instead (2026-11-03).         *)
(* One proposal: the plays, the R2 restore, the self-replays, a discard,   *)
(* the seal, the store (the DAG insert), the settle's DAG read, which can  *)
(* fail, and crashes. The model leaves out renames; the unit test U3       *)
(* covers them.                                                            *)
(*                                                                         *)
(* Scope (DR-136, section 3): one writing validator. The proposer's        *)
(* executions are the only executions that change the consensus            *)
(* directory: one validator gets every deploy that changes it, and that    *)
(* validator has a validator key and runs without dev_mode, so it runs no  *)
(* block report and no exploratory deploy. The model has no other writer.  *)
(*                                                                         *)
(* Each flag is one design rule. FsUndo.cfg sets every flag to TRUE, and   *)
(* every invariant must hold. Each *Unsafe.cfg sets one flag to FALSE, and *)
(* TLC must report a counterexample to the invariant that it names. So     *)
(* each rule is necessary within the bounds of the model.                  *)
(***************************************************************************)
EXTENDS Naturals, Sequences

CONSTANTS Paths, Vals, Members,
          RestoreBeforeReplay,   \* R2: undo the play before the self-replay
          ResetDedupPerSegment,  \* rule 2: each mark and each restore starts a new dedup segment
          CaptureBeforeChange,   \* S2: the record is durable before the system call
          KeepRequiresStore,     \* settle keeps the changes only if the DAG has the block
          FailClosedDagRead      \* Q9: a failed DAG read changes nothing; the journal stays

VARIABLES disk, jrnl, sealed, stored,   \* durable
          touched, mark, member, pc,    \* volatile
          dStart, dMember, dPost        \* ghost

vars == <<disk, jrnl, sealed, stored, touched, mark, member, pc, dStart, dMember, dPost>>

Last(s) == s[Len(s)]
Front(s) == SubSeq(s, 1, Len(s) - 1)
Floor == IF pc = "undo" THEN mark ELSE 0
Fresh(t) == IF ResetDedupPerSegment THEN {} ELSE t

Init == /\ disk \in [Paths -> Vals]
        /\ jrnl = << >>
        /\ sealed = FALSE
        /\ stored = FALSE
        /\ touched = {}
        /\ mark = 0
        /\ member = 0
        /\ pc = "idle"
        /\ dStart = disk
        /\ dMember = disk
        /\ dPost = disk

Begin == /\ pc = "idle"
         /\ ~stored
         /\ jrnl = << >>
         /\ pc' = "play"
         /\ member' = 1
         /\ mark' = 0
         /\ touched' = {}
         /\ dStart' = disk
         /\ dMember' = disk
         /\ UNCHANGED <<disk, jrnl, sealed, stored, dPost>>

Capture(p) == /\ pc \in {"play", "certify"}
              /\ p \notin touched
              /\ jrnl' = Append(jrnl, [path |-> p, pre |-> disk[p]])
              /\ touched' = touched \cup {p}
              /\ UNCHANGED <<disk, sealed, stored, mark, member, pc, dStart, dMember, dPost>>

Change(p, v) == /\ pc \in {"play", "certify"}
                /\ (p \in touched \/ ~CaptureBeforeChange)
                /\ disk' = [disk EXCEPT ![p] = v]
                /\ UNCHANGED <<jrnl, sealed, stored, touched, mark, member, pc, dStart, dMember, dPost>>

\* Without the restore (the code at 1b5a92f13), the records of the play stay
\* below the mark, so nothing undoes them before the self-replay starts.
EndPlay == /\ pc = "play"
           /\ touched' = Fresh(touched)
           /\ IF RestoreBeforeReplay
                 THEN (pc' = "undo" /\ mark' = mark)
                 ELSE (pc' = "certify" /\ mark' = Len(jrnl))
           /\ UNCHANGED <<disk, jrnl, sealed, stored, member, dStart, dMember, dPost>>

UndoApply == /\ pc \in {"undo", "settle"}
             /\ Len(jrnl) > Floor
             /\ disk' = [disk EXCEPT ![Last(jrnl).path] = Last(jrnl).pre]
             /\ UNCHANGED <<jrnl, sealed, stored, touched, mark, member, pc, dStart, dMember, dPost>>

UndoDrop == /\ pc \in {"undo", "settle"}
            /\ Len(jrnl) > Floor
            /\ disk[Last(jrnl).path] = Last(jrnl).pre
            /\ jrnl' = Front(jrnl)
            /\ UNCHANGED <<disk, sealed, stored, touched, mark, member, pc, dStart, dMember, dPost>>

StartCertify == /\ pc = "undo"
                /\ Len(jrnl) = mark
                /\ pc' = "certify"
                /\ touched' = Fresh(touched)
                /\ UNCHANGED <<disk, jrnl, sealed, stored, mark, member, dStart, dMember, dPost>>

NextMember == /\ pc = "certify"
              /\ member < Members
              /\ member' = member + 1
              /\ mark' = Len(jrnl)
              /\ touched' = Fresh(touched)
              /\ dMember' = disk
              /\ pc' = "play"
              /\ UNCHANGED <<disk, jrnl, sealed, stored, dStart, dPost>>

Seal == /\ pc = "certify"
        /\ member = Members
        /\ sealed' = TRUE
        /\ dPost' = disk
        /\ pc' = "sealed"
        /\ UNCHANGED <<disk, jrnl, stored, touched, mark, member, dStart, dMember>>

Discard == /\ pc \in {"play", "undo", "certify"}
           /\ pc' = "settle"
           /\ UNCHANGED <<disk, jrnl, sealed, stored, touched, mark, member, dStart, dMember, dPost>>

Store == /\ pc = "sealed"
         /\ ~stored
         /\ stored' = TRUE
         /\ UNCHANGED <<disk, jrnl, sealed, touched, mark, member, pc, dStart, dMember, dPost>>

\* The settle, with a DAG read that succeeds. The settle reads the DAG only
\* when the journal is sealed; without a seal it undoes every record.
Decide == /\ pc \in {"sealed", "down"}
          /\ sealed' = FALSE
          /\ IF sealed /\ (stored \/ ~KeepRequiresStore)
                THEN (jrnl' = << >> /\ pc' = "idle")
                ELSE (jrnl' = jrnl /\ pc' = "settle")
          /\ UNCHANGED <<disk, stored, touched, mark, member, dStart, dMember, dPost>>

\* Q9: the DAG read of the settle fails. With FailClosedDagRead, a failed read
\* changes nothing: the settle fails, the journal stays, and a later settle,
\* or the next boot, reads again. Without it (the draft's settle predicate),
\* a failed read counts as "not in the DAG", so the settle undoes the changes
\* of a block that the DAG may have.
DagReadFails == /\ pc \in {"sealed", "down"}
                /\ sealed
                /\ IF FailClosedDagRead
                      THEN UNCHANGED vars
                      ELSE /\ sealed' = FALSE
                           /\ pc' = "settle"
                           /\ UNCHANGED <<disk, jrnl, stored, touched, mark, member, dStart, dMember, dPost>>

EndSettle == /\ pc = "settle"
             /\ jrnl = << >>
             /\ pc' = "idle"
             /\ UNCHANGED <<disk, jrnl, sealed, stored, touched, mark, member, dStart, dMember, dPost>>

Crash == /\ pc \notin {"idle", "down"}
         /\ pc' = "down"
         /\ touched' = {}
         /\ UNCHANGED <<disk, jrnl, sealed, stored, mark, member, dStart, dMember, dPost>>

Next == \/ Begin
        \/ EndPlay
        \/ UndoApply
        \/ UndoDrop
        \/ StartCertify
        \/ NextMember
        \/ Seal
        \/ Discard
        \/ Store
        \/ Decide
        \/ DagReadFails
        \/ EndSettle
        \/ Crash
        \/ \E p \in Paths : Capture(p)
        \/ \E p \in Paths, v \in Vals : Change(p, v)

Spec == Init /\ [][Next]_vars

TypeOK == /\ disk \in [Paths -> Vals]
          /\ dStart \in [Paths -> Vals]
          /\ dMember \in [Paths -> Vals]
          /\ dPost \in [Paths -> Vals]
          /\ \A i \in 1..Len(jrnl) : jrnl[i] \in [path : Paths, pre : Vals]
          /\ touched \subseteq Paths
          /\ mark \in Nat
          /\ member \in 0..Members
          /\ sealed \in BOOLEAN
          /\ stored \in BOOLEAN
          /\ pc \in {"idle", "play", "undo", "certify", "sealed", "settle", "down"}

\* I1: the self-replay of each member starts on the pre-state of that member.
SelfReplayPre == (pc = "certify" /\ Len(jrnl) = mark) => disk = dMember

\* S2: until the proposal is kept, each changed path has a record.
WriteAhead == ~stored => \A p \in Paths : disk[p] # dStart[p] =>
                            \E i \in 1..Len(jrnl) : jrnl[i].path = p

\* I2 and I3: when no proposal is in progress, the disk is the pre-state of
\* the proposal, or the post-state of the stored block.
Recovered == pc = "idle" => disk = (IF stored THEN dPost ELSE dStart)
=============================================================================
