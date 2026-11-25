---------------------------- MODULE RSpaceRba1Role ----------------------------
(***************************************************************************)
(* RBA1's role beside the DAG backend (design leaf 14613, 2026-11-25).     *)
(*                                                                         *)
(* The DAG backend is the only persistence authority.  It publishes the    *)
(* state of every block incrementally (Block) and, at maintenance points,  *)
(* a generation checkpoint (BeginGeneration, CommitGeneration,             *)
(* AcknowledgeGeneration).  RBA1 is at most one more object in the         *)
(* generation's ordered inventory: the image of the data authority of the  *)
(* state that the generation keeps.  A view created at root r adopts the   *)
(* image as its initial data cache only when the current generation is     *)
(* acknowledged, keeps state r, and its RBA1 object validates as it is     *)
(* read; otherwise the view reads the DAG.  A superseded generation is     *)
(* reclaimed together with its RBA1 object, never while a stream reader    *)
(* holds the generation's lease.  A crash discards an uncommitted          *)
(* generation; a restart readmits the current generation only if its RBA1  *)
(* object, when present, is exact (fail closed, as                         *)
(* TwoLevelRSpaceCheckpointRecovery.v specifies).                          *)
(*                                                                         *)
(* Semantic states are named 1..MaxStates, and the DAG's data at state s   *)
(* is abstracted to s itself, so a read is correct exactly when it returns *)
(* the view's root.  The consensus identity of a state is a function of    *)
(* its manifest, abstracted to the state itself.  Each Fault enables one   *)
(* faulty action; the runner requires every counterexample to take a step  *)
(* of that action.                                                         *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS MaxStates, MaxGenerations, Fault

Faults == {"none", "adopt-foreign", "adopt-unacknowledged",
           "adopt-unvalidated", "stale-cache", "identity-reads-rba1",
           "image-per-block", "reclaim-under-reader",
           "damaged-falls-through", "carry-forward-image"}

ASSUME Fault \in Faults
ASSUME MaxStates \in Nat /\ MaxStates >= 2
ASSUME MaxGenerations \in Nat /\ MaxGenerations >= 2

States == 1..MaxStates
Generations == 1..MaxGenerations
Modes == {"up", "down", "refused"}

Image(s, ok) == [of |-> s, valid |-> ok]
Images == [of : States, valid : BOOLEAN]
Unused == [used |-> FALSE, state |-> 0, ack |-> FALSE]
Generation(s, acknowledged) == [used |-> TRUE, state |-> s, ack |-> acknowledged]
NoCache == [present |-> FALSE, of |-> 0, valid |-> FALSE, acknowledged |-> FALSE]
Idle == [active |-> FALSE, gen |-> 0, committed |-> FALSE]

ManifestIdentity(s) == s
DagRead(s) == s

VARIABLES
    mode,                 \* the node: running, crashed, or refusing to open
    root,                 \* the root of the node's current view
    nextState,            \* the name of the next block's state
    dag,                  \* states the DAG holds (keep-all retention)
    cache,                \* the current view's adopted data cache, if any
    gens,                 \* generation slots of the DAG backend
    images,               \* RBA1 objects in each generation's inventory
    cur,                  \* the generation the catalog selects
    pending,              \* the generation publication in flight, if any
    readers,              \* generations whose lease a stream reader holds
    imageWritesByBlocks,  \* RBA1 objects written outside generation publication
    lastIdentity,         \* the last block's state and consensus identity
    admittedDamaged,      \* a generation was admitted with a damaged RBA1 object
    corruptions           \* injected storage corruptions (at most one)

vars == <<mode, root, nextState, dag, cache, gens, images, cur, pending,
          readers, imageWritesByBlocks, lastIdentity, admittedDamaged,
          corruptions>>

HasImage(g) == images[g] # {}
ImageValid(g) == \A i \in images[g] : i.valid

ViewRead ==
    IF cache.present
    THEN IF cache.valid THEN cache.of ELSE 0
    ELSE DagRead(root)

AdoptedCache(g) ==
    [present |-> TRUE, of |-> gens[g].state, valid |-> ImageValid(g),
     acknowledged |-> gens[g].ack]

Adoptable(r) ==
    /\ HasImage(cur)
    /\ gens[cur].ack
    /\ gens[cur].state = r
    /\ ImageValid(cur)

ViewAt(r) == IF Adoptable(r) THEN AdoptedCache(cur) ELSE NoCache

TypeOK ==
    /\ mode \in Modes
    /\ root \in States
    /\ nextState \in 2..(MaxStates + 1)
    /\ dag = 1..(nextState - 1)
    /\ cache \in [present : BOOLEAN, of : 0..MaxStates, valid : BOOLEAN,
                  acknowledged : BOOLEAN]
    /\ gens \in [Generations -> [used : BOOLEAN, state : 0..MaxStates,
                                 ack : BOOLEAN]]
    /\ images \in [Generations -> SUBSET Images]
    /\ cur \in Generations
    /\ pending \in [active : BOOLEAN, gen : 0..MaxGenerations,
                    committed : BOOLEAN]
    /\ readers \subseteq Generations
    /\ imageWritesByBlocks \in Nat
    /\ lastIdentity \in States \X Nat
    /\ admittedDamaged \in BOOLEAN
    /\ corruptions \in 0..1

Init ==
    /\ mode = "up"
    /\ root = 1
    /\ nextState = 2
    /\ dag = {1}
    /\ cache = NoCache
    /\ gens = [g \in Generations |-> IF g = 1 THEN Generation(1, TRUE) ELSE Unused]
    /\ images = [g \in Generations |-> IF g = 1 THEN {Image(1, TRUE)} ELSE {}]
    /\ cur = 1
    /\ pending = Idle
    /\ readers = {}
    /\ imageWritesByBlocks = 0
    /\ lastIdentity = <<1, ManifestIdentity(1)>>
    /\ admittedDamaged = FALSE
    /\ corruptions = 0

(***************************************************************************)
(* A block: the DAG's incremental publication of the successor state.  It  *)
(* writes no RBA1 byte, and RSpace installs a fresh view with an empty     *)
(* cache at the new root.                                                  *)
(***************************************************************************)
BlockCore ==
    /\ mode = "up"
    /\ nextState <= MaxStates
    /\ dag' = dag \cup {nextState}
    /\ root' = nextState
    /\ nextState' = nextState + 1
    /\ UNCHANGED <<mode, gens, images, cur, pending, readers,
                   admittedDamaged, corruptions>>

Block ==
    /\ BlockCore
    /\ lastIdentity' = <<nextState, ManifestIdentity(nextState)>>
    /\ cache' = NoCache
    /\ UNCHANGED imageWritesByBlocks

BlockWritingImage ==
    /\ Fault = "image-per-block"
    /\ BlockCore
    /\ lastIdentity' = <<nextState, ManifestIdentity(nextState)>>
    /\ cache' = NoCache
    /\ imageWritesByBlocks' = imageWritesByBlocks + 1

BlockWithImageIdentity ==
    /\ Fault = "identity-reads-rba1"
    /\ BlockCore
    /\ lastIdentity' = <<nextState, ManifestIdentity(nextState) +
                                    (IF HasImage(cur) THEN MaxStates ELSE 0)>>
    /\ cache' = NoCache
    /\ UNCHANGED imageWritesByBlocks

BlockKeepingCache ==
    /\ Fault = "stale-cache"
    /\ BlockCore
    /\ lastIdentity' = <<nextState, ManifestIdentity(nextState)>>
    /\ UNCHANGED <<cache, imageWritesByBlocks>>

(***************************************************************************)
(* A view at root r: a reset to an earlier block, a replay's pre-state, or *)
(* the view a restart opens.  Adoption is exact (rules R4 and R5).         *)
(***************************************************************************)
ViewUnchanged ==
    UNCHANGED <<mode, nextState, dag, gens, images, cur, pending, readers,
                imageWritesByBlocks, lastIdentity, admittedDamaged, corruptions>>

MakeView(r) ==
    /\ mode = "up"
    /\ r \in dag
    /\ root' = r
    /\ cache' = ViewAt(r)
    /\ ViewUnchanged

MakeViewAdoptingForeign(r) ==
    /\ Fault = "adopt-foreign"
    /\ mode = "up"
    /\ r \in dag
    /\ HasImage(cur) /\ gens[cur].ack /\ ImageValid(cur)
    /\ root' = r
    /\ cache' = AdoptedCache(cur)
    /\ ViewUnchanged

MakeViewAdoptingUnacknowledged(r) ==
    /\ Fault = "adopt-unacknowledged"
    /\ mode = "up"
    /\ r \in dag
    /\ HasImage(cur) /\ gens[cur].state = r /\ ImageValid(cur)
    /\ ~gens[cur].ack
    /\ root' = r
    /\ cache' = AdoptedCache(cur)
    /\ ViewUnchanged

MakeViewAdoptingUnvalidated(r) ==
    /\ Fault = "adopt-unvalidated"
    /\ mode = "up"
    /\ r \in dag
    /\ HasImage(cur) /\ gens[cur].ack /\ gens[cur].state = r
    /\ ~ImageValid(cur)
    /\ root' = r
    /\ cache' = AdoptedCache(cur)
    /\ ViewUnchanged

(***************************************************************************)
(* Generation checkpoint publication.  The new generation keeps the state  *)
(* at the node's current root; its inventory carries an RBA1 image of that *)
(* state, or none when the image would be shorter than an ObjectRefV1      *)
(* allows (rule R2).  The physical index advances; the state may be the    *)
(* current generation's state (a maintenance publication without blocks).  *)
(***************************************************************************)
BeginCore(g) ==
    /\ mode = "up"
    /\ ~pending.active
    /\ ~gens[g].used
    /\ gens' = [gens EXCEPT ![g] = Generation(root, FALSE)]
    /\ pending' = [active |-> TRUE, gen |-> g, committed |-> FALSE]
    /\ UNCHANGED <<mode, root, nextState, dag, cache, cur, readers,
                   imageWritesByBlocks, lastIdentity, admittedDamaged,
                   corruptions>>

BeginGeneration(g) ==
    /\ BeginCore(g)
    /\ \E withImage \in BOOLEAN :
         images' = [images EXCEPT ![g] =
                      IF withImage THEN {Image(root, TRUE)} ELSE {}]

BeginGenerationCarryingImage(g) ==
    /\ Fault = "carry-forward-image"
    /\ BeginCore(g)
    /\ images' = [images EXCEPT ![g] = {Image(root, TRUE)} \cup images[cur]]

CommitGeneration ==
    /\ mode = "up"
    /\ pending.active /\ ~pending.committed
    /\ cur' = pending.gen
    /\ pending' = [pending EXCEPT !.committed = TRUE]
    /\ UNCHANGED <<mode, root, nextState, dag, cache, gens, images, readers,
                   imageWritesByBlocks, lastIdentity, admittedDamaged,
                   corruptions>>

(***************************************************************************)
(* Self-recovery after the catalog commit: readmission validates the RBA1  *)
(* object exactly; a damaged object makes the node fail closed.            *)
(***************************************************************************)
AcknowledgeGeneration ==
    /\ mode = "up"
    /\ pending.active /\ pending.committed
    /\ IF ImageValid(pending.gen)
       THEN /\ gens' = [gens EXCEPT ![pending.gen].ack = TRUE]
            /\ mode' = "up"
       ELSE /\ mode' = "refused"
            /\ UNCHANGED gens
    /\ pending' = Idle
    /\ UNCHANGED <<root, nextState, dag, cache, images, cur, readers,
                   imageWritesByBlocks, lastIdentity, admittedDamaged,
                   corruptions>>

Crash ==
    /\ mode = "up"
    /\ mode' = "down"
    /\ cache' = NoCache
    /\ readers' = {}
    /\ IF pending.active /\ ~pending.committed
       THEN /\ gens' = [gens EXCEPT ![pending.gen] = Unused]
            /\ images' = [images EXCEPT ![pending.gen] = {}]
            /\ pending' = Idle
       ELSE UNCHANGED <<gens, images, pending>>
    /\ UNCHANGED <<root, nextState, dag, cur, imageWritesByBlocks,
                   lastIdentity, admittedDamaged, corruptions>>

(***************************************************************************)
(* Restart: the DAG's selection of the current generation, which is        *)
(* restart grade only if its RBA1 object, when present, is exact (rule     *)
(* R3).  The node then opens a view at the root its block store names.     *)
(***************************************************************************)
Restart(r) ==
    /\ mode = "down"
    /\ r \in dag
    /\ IF ImageValid(cur)
       THEN /\ mode' = "up"
            /\ gens' = [gens EXCEPT ![cur].ack = TRUE]
            /\ root' = r
       ELSE /\ mode' = "refused"
            /\ UNCHANGED <<gens, root>>
    /\ cache' = NoCache
    /\ pending' = Idle
    /\ UNCHANGED <<nextState, dag, images, cur, readers, imageWritesByBlocks,
                   lastIdentity, admittedDamaged, corruptions>>

RestartPastDamage(r) ==
    /\ Fault = "damaged-falls-through"
    /\ mode = "down"
    /\ r \in dag
    /\ ~ImageValid(cur)
    /\ mode' = "up"
    /\ gens' = [gens EXCEPT ![cur].ack = TRUE]
    /\ root' = r
    /\ admittedDamaged' = TRUE
    /\ cache' = NoCache
    /\ pending' = Idle
    /\ UNCHANGED <<nextState, dag, images, cur, readers, imageWritesByBlocks,
                   lastIdentity, corruptions>>

Refused ==
    /\ mode = "refused"
    /\ UNCHANGED vars

(***************************************************************************)
(* Storage corruption of one RBA1 object, at any time.                    *)
(***************************************************************************)
Corrupt(g) ==
    /\ corruptions < 1
    /\ HasImage(g)
    /\ images' = [images EXCEPT ![g] = {Image(i.of, FALSE) : i \in images[g]}]
    /\ corruptions' = corruptions + 1
    /\ UNCHANGED <<mode, root, nextState, dag, cache, gens, cur, pending,
                   readers, imageWritesByBlocks, lastIdentity, admittedDamaged>>

(***************************************************************************)
(* Stream readers and reclamation (rule R6).                               *)
(***************************************************************************)
StartRead(g) ==
    /\ mode = "up"
    /\ gens[g].used /\ HasImage(g)
    /\ g \notin readers
    /\ readers' = readers \cup {g}
    /\ UNCHANGED <<mode, root, nextState, dag, cache, gens, images, cur,
                   pending, imageWritesByBlocks, lastIdentity,
                   admittedDamaged, corruptions>>

EndRead(g) ==
    /\ g \in readers
    /\ readers' = readers \ {g}
    /\ UNCHANGED <<mode, root, nextState, dag, cache, gens, images, cur,
                   pending, imageWritesByBlocks, lastIdentity,
                   admittedDamaged, corruptions>>

ReclaimCore(g) ==
    /\ mode = "up"
    /\ gens[g].used
    /\ g # cur
    /\ ~pending.active
    /\ gens' = [gens EXCEPT ![g] = Unused]
    /\ images' = [images EXCEPT ![g] = {}]
    /\ UNCHANGED <<mode, root, nextState, dag, cache, cur, pending, readers,
                   imageWritesByBlocks, lastIdentity, admittedDamaged,
                   corruptions>>

Reclaim(g) ==
    /\ g \notin readers
    /\ ReclaimCore(g)

ReclaimUnderReader(g) ==
    /\ Fault = "reclaim-under-reader"
    /\ g \in readers
    /\ ReclaimCore(g)

Next ==
    \/ Block
    \/ BlockWritingImage
    \/ BlockWithImageIdentity
    \/ BlockKeepingCache
    \/ \E r \in States :
         \/ MakeView(r)
         \/ MakeViewAdoptingForeign(r)
         \/ MakeViewAdoptingUnacknowledged(r)
         \/ MakeViewAdoptingUnvalidated(r)
         \/ Restart(r)
         \/ RestartPastDamage(r)
    \/ \E g \in Generations :
         \/ BeginGeneration(g)
         \/ BeginGenerationCarryingImage(g)
         \/ Corrupt(g)
         \/ StartRead(g)
         \/ EndRead(g)
         \/ Reclaim(g)
         \/ ReclaimUnderReader(g)
    \/ CommitGeneration
    \/ AcknowledgeGeneration
    \/ Crash
    \/ Refused

Spec == Init /\ [][Next]_vars

(***************************************************************************)
(* Invariants.                                                             *)
(***************************************************************************)

\* Rules R4 and R5: every read of the current view equals the DAG's data at
\* the view's root.
ViewReadsEqualDagReads == ViewRead = DagRead(root)

\* Rule R4: an adopted image validated exactly as it was read.
AdoptedImageIsValid == cache.present => cache.valid

\* Rule R4: an adopted image came from an acknowledged generation.
AdoptedFromAcknowledgedGeneration == cache.present => cache.acknowledged

\* Rule R7: the consensus identity of a block's state reads its manifest only.
IdentityIsManifestOnly == lastIdentity[2] = ManifestIdentity(lastIdentity[1])

\* Rule R1: each generation publication writes at most one RBA1 object and
\* nothing else writes one, so RBA1 writes never exceed generation
\* publications and do not grow with blocks.
Rba1WritesWithinGenerationPublications == imageWritesByBlocks = 0

\* Rule R6: a stream reader only ever reads an RBA1 object that still exists.
ReadersReadLiveGenerations ==
    \A g \in readers : gens[g].used /\ HasImage(g)

\* Rule R3: no generation is admitted with a damaged RBA1 object.
NeverAdmitsDamagedGeneration == ~admittedDamaged

\* Rules R1 and R2: a generation's RBA1 object images the state it keeps.
ImagesMatchTheirGeneration ==
    \A g \in Generations : \A i \in images[g] : i.of = gens[g].state

\* Rule R1: at most one RBA1 object per generation.
AtMostOneImagePerGeneration ==
    \A g \in Generations : Cardinality(images[g]) <= 1

\* Rule R6: an RBA1 object lives and dies with its generation.
ImagesBelongToUsedGenerations ==
    \A g \in Generations : HasImage(g) => gens[g].used

\* The catalog always selects a generation that exists.
CurrentGenerationExists == gens[cur].used

\* The live RBA1 images never outnumber the live generations.
LiveImagesWithinLiveGenerations ==
    Cardinality({g \in Generations : HasImage(g)}) <=
        Cardinality({g \in Generations : gens[g].used})
===============================================================================
