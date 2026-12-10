--------------------------- MODULE CarrierIndex ---------------------------
\* Rust mapping:
\* PublishAtomic -> DagPersistence::publish_with
\* RecordBlock -> CarrierIndex::record_block without DAG persistence
\* PublishBlock -> metadata publication without DAG persistence
\* AdvanceWindow -> KeyValueDagRepresentation::prune_carriers_below
\* FailRead -> carrier_index_watermark or carrier_index_proves_absence failure
\* Crash -> failed atomic transaction or interruption of separate writes
\* IndexBeforeDag controls the separate publication path.
\* FallbackOnReadFailure distinguishes refusal from false absence.
EXTENDS Naturals, FiniteSets

CONSTANTS
  Sigs,
  Blocks,
  Height,
  BlockSigs,
  Watermark,
  MaxScanStart,
  AtomicPublication,
  IndexBeforeDag,
  FallbackOnReadFailure

VARIABLES indexed, visible, scanStart, readable

vars == <<indexed, visible, scanStart, readable>>

CarrierPairs(block) == {<<sig, block>> : sig \in BlockSigs[block]}

Init ==
  /\ indexed = {}
  /\ visible = {}
  /\ scanStart = Watermark
  /\ readable = TRUE

RecordBlock(block) ==
  /\ ~AtomicPublication
  /\ block \in Blocks
  /\ indexed' = indexed \union CarrierPairs(block)
  /\ UNCHANGED <<visible, scanStart, readable>>

PublishBlock(block) ==
  /\ ~AtomicPublication
  /\ block \in Blocks
  /\ block \notin visible
  /\ (~IndexBeforeDag \/ CarrierPairs(block) \subseteq indexed)
  /\ visible' = visible \union {block}
  /\ UNCHANGED <<indexed, scanStart, readable>>

PublishAtomic(block) ==
  /\ AtomicPublication
  /\ block \in Blocks \ visible
  /\ indexed' = indexed \union CarrierPairs(block)
  /\ visible' = visible \union {block}
  /\ UNCHANGED <<scanStart, readable>>

AdvanceWindow(nextStart) ==
  /\ nextStart \in scanStart..MaxScanStart
  /\ scanStart' = nextStart
  /\ indexed' = {
       pair \in indexed : Height[pair[2]] >= nextStart
     }
  /\ UNCHANGED <<visible, readable>>

FailRead ==
  /\ readable
  /\ readable' = FALSE
  /\ UNCHANGED <<indexed, visible, scanStart>>

RestoreRead ==
  /\ ~readable
  /\ readable' = TRUE
  /\ UNCHANGED <<indexed, visible, scanStart>>

Crash == UNCHANGED vars

Next ==
  \/ \E block \in Blocks : PublishAtomic(block)
  \/ \E block \in Blocks : RecordBlock(block)
  \/ \E block \in Blocks : PublishBlock(block)
  \/ \E nextStart \in scanStart..MaxScanStart : AdvanceWindow(nextStart)
  \/ FailRead
  \/ RestoreRead
  \/ Crash

Spec == Init /\ [][Next]_vars

TypeOK ==
  /\ indexed \subseteq Sigs \X Blocks
  /\ visible \subseteq Blocks
  /\ scanStart \in Watermark..MaxScanStart
  /\ readable \in BOOLEAN

IndexCompleteForWindow ==
  \A block \in visible :
    (Height[block] >= scanStart /\ Height[block] >= Watermark)
      => CarrierPairs(block) \subseteq indexed

AllIndexedBlocksPublished ==
  \A pair \in indexed : pair[2] \in visible

NoIndexedCarrier(sig) ==
  ~\E block \in Blocks :
    /\ Height[block] >= scanStart
    /\ <<sig, block>> \in indexed

NoVisibleCarrier(sig) ==
  ~\E block \in visible :
    /\ Height[block] >= scanStart
    /\ sig \in BlockSigs[block]

FastAbsence(sig) ==
  /\ Watermark <= scanStart
  /\ IF readable
        THEN NoIndexedCarrier(sig)
        ELSE ~FallbackOnReadFailure

AbsenceProofSound ==
  \A sig \in Sigs : FastAbsence(sig) => NoVisibleCarrier(sig)

=============================================================================
