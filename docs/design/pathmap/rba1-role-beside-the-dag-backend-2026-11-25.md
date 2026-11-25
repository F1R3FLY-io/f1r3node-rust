# RBA1's role beside the DAG backend

Date: 2026-11-25

Status: design; formal model checked (Rocq through the proof gate, TLC on the baseline and on nine mutants); implementation leaves proposed; no production code

Scope: the role of the RBA1 checkpoint format beside the content-addressed DAG backend of RSpace, its formal model, the invariant ledger that maps every formal statement to a property-based test, and the decomposition into implementation leaves

Decisions this design implements: the owner's answer 44 (2026-11-25), which approves building RBA1 and its persisted format, and the binding rulings quoted in [section 3.2](#32-the-binding-rulings-verbatim)

## Contents

1. [Summary](#1-summary)
2. [Vocabulary](#2-vocabulary)
3. [Context](#3-context)
4. [The role](#4-the-role)
5. [Answers to the questions of the design leaf](#5-answers-to-the-questions-of-the-design-leaf)
6. [Alternatives considered](#6-alternatives-considered)
7. [The role against each binding ruling](#7-the-role-against-each-binding-ruling)
8. [The formal model](#8-the-formal-model)
9. [The invariant ledger](#9-the-invariant-ledger)
10. [Decomposition into implementation leaves](#10-decomposition-into-implementation-leaves)
11. [Value, risks and the enablement criterion](#11-value-risks-and-the-enablement-criterion)
12. [Findings](#12-findings)
13. [Questions for the owner](#13-questions-for-the-owner)
14. [Evidence](#14-evidence)
15. [References](#15-references)

## 1. Summary

RBA1 (RSpace Bag Authority, version 1) is a byte format for the *data domain* of an RSpace state: the outer map from channels to their Bags, and every inner Bag, each stored as PathMap's own serialized image. Six Rocq theories written on 2026-09-02 prove its codec, its chunked streaming, its compatibility with the legacy bytes and its recovery after a crash. They were written for a role in which RBA1 would one day *replace* the DAG backend as the recovery authority of the data layout. The owner's answer 54 rules that out: no second persistence backend, no heavy fork of the code.

This note gives RBA1 a role that duplicates none of the DAG backend's responsibilities:

> **Role (decision D-1).** RBA1 is an optional, derived image of the data domain of the one state that a DAG generation checkpoint keeps. It is written only inside that generation's maintenance publication, as one more object of the generation's ordered inventory, bound by the generation's descriptor and its write-ahead-log receipt. A view adopts it only when the view is created at exactly that state, from an acknowledged generation, after validating the object as it reads it; the adopted image is then a read-through data source below the view's cache. The object is reclaimed with its generation. No consensus identity, closure, retention manifest or state transfer reads it.

The DAG backend stays the only persistence authority. Every question the design leaf asks has the same short answer: the DAG does it, exactly as without RBA1, and RBA1 can only make the first reads of a view at a generation's own state cheaper.

| Question of the design leaf | Answer under the role | Section |
|---|---|---|
| How does a node reset to the state of an earlier block? | Through the DAG: a fresh lazy view at the block's state root. The view adopts an image only if that root is exactly the state of the current, acknowledged generation. | [5.1](#51-reset-to-the-state-of-an-earlier-block) |
| How are the consensus state roots computed? | Unchanged. LMDB mode keeps its RadixHistory roots; durable mode keeps `DirectManifestV1`, the digest of the semantic manifest. Neither reads RBA1. | [5.2](#52-consensus-state-roots) |
| How does replay work? | Unchanged: replay resets to each block's pre-state; reads, matches, costs, change sets and roots are those of the plain view. | [5.3](#53-replay) |
| How does state transfer work? | Unchanged: transfer exports the retained closure, which contains no RBA1 object. | [5.4](#54-state-transfer) |
| How does garbage collection work? | Unchanged: the object lives in its generation's pack and is deleted with it; a reader holds the generation lease. | [5.5](#55-garbage-collection) |
| How is history kept without writing the whole state at every block? | By the DAG's incremental publications, which write only changed objects. RBA1 is written at most once per maintenance publication and never by a block. | [5.6](#56-history-without-writing-the-whole-state-at-every-block) |

The formal model adds a Rocq theory of the role (25 statements, 21 reported capstones, no axiom), a Rocq theory of non-vacuity witnesses for every conditional statement of the six theories and of the role (33 statements, 16 reported capstones), and a TLA+ model of the crash-recovery and concurrency protocol with 13 invariants and nine mutants, each of which TLC shows to violate its intended invariant. The [invariant ledger](#9-the-invariant-ledger) maps 382 statements, catalog rows, invariants, mutants and design rules to a property test, its generator and the implementation leaf that writes it. The [decomposition](#10-decomposition-into-implementation-leaves) has ten leaves of weight 1, ordered so that a measurement decides, before any change to the DAG backend, whether the image is worth writing at all.

## 2. Vocabulary

Every term below is used in the rest of the note with exactly this meaning.

- **DAG backend**: the durable persistence of RSpace in `rspace++/src/rspace/persistence/`. States are stored as content-addressed objects (radix nodes and blobs) that refer to each other by digest, so two states share every unchanged object (a Merkle DAG, after Merkle [[8]](#ref-merkle)).
- **Object, `ObjectRefV1`**: one content-addressed record in a pack; `ObjectRefV1` names it by digest and exact encoded length. An `ObjectRefV1` needs an encoded length of at least 32 bytes, the object envelope header (`rspace++/src/rspace/persistence/canonical.rs`, lines 10 and 62).
- **Domain**: the sixteen-byte string with which every DAG object and record kind begins, for example `RSpaceDAG.Node` followed by two zero bytes. The role theory lists all eighteen.
- **Semantic manifest**: the `SemanticStateManifestV1` of a state, which names the roots of its data, continuations and joins. Its digest is the durable state root `DirectManifestV1`.
- **Retained closure**: every object reachable from the manifests of the states that retention keeps.
- **Generation checkpoint, generation**: an immutable rewrite of the retained closure into fresh packs, described by a *descriptor* (its fixed body names the kept state, the physical index generation and the inventory digest) and an *ordered inventory* (the list of its objects). A generation *keeps* one current state.
- **Maintenance publication**: the publication of a new generation (`publish_generation_checkpoint_v1` and `compact_generation_v1` in `rspace++/src/rspace/persistence/durable/publication.rs`).
- **Incremental publication, block publication**: the publication of the objects a block changed, inside the current generation.
- **WAL, receipt**: the write-ahead log. A publication writes a `PREPARE` record, its objects, then a `COMMIT` record; the *receipt* is the committed record that binds the descriptor, the inventory digest and the physical index generation.
- **`catalog.v1`, slot image**: the file that selects the current generation. After a crash its slot is *old* (the predecessor is current), *torn* (the successor was half written) or *complete* (the successor is fully written).
- **Restart grade**: the DAG's verdict on a complete successor: exact receipt, checksums, and structural and semantic admission all hold. `select_after_crash` (`formal/rocq/stack_safe_pda/theories/GenerationCheckpointPublication.v`, line 771) selects the predecessor for an old or torn slot, the successor for a complete restart-grade slot, and refuses to open otherwise.
- **Readmission, acknowledgement**: after publication and at every restart, the reconstruction and semantic admission of the selected generation from its durable bytes; a generation is *acknowledged* once readmission succeeded.
- **Generation lease, `reclaim.v1`**: a reader of a generation holds its lease (`GenerationLeaseRegistryV1`); `reclaim.v1` deletes the packs of a superseded generation once no lease holds it.
- **View, hot store**: the RSpace state that a block runs on. A view at root $`r`$ starts with an empty cache and loads a channel from the DAG on its first read (`rspace++/src/rspace/rspace.rs`, lines 921 to 969; `view_at` at `rspace++/src/rspace/state/rspace_state_authority.rs`, line 1326).
- **Loaded, loaded-empty, unloaded**: a channel is *loaded* when its outer endpoint exists in the two-level data store; *loaded-empty* when the endpoint exists and its Bag is empty; *unloaded* when no endpoint exists. Loaded-empty and unloaded are observably different.
- **Change set**: the list of actions that a checkpoint of a view writes; `HotStore::checkpoint_changes` emits one action for every loaded record (`rspace++/src/rspace/hot_store.rs`, line 2244).
- **ACT**: an `ArenaCompactTree`, PathMap's native serialized image of a PathMap.
- **Outer map, inner Bag**: the two levels of the data domain. The outer map is a PathMap keyed by the exact channel path; each endpoint owns an inner Bag, a `PathMap<Multiplicity>` relative to its channel.
- **RBA1 image**: the bytes `"RBA" 0x01`, the frame of the outer ACT, the channel count, and the frame of each inner Bag ACT in the outer map's own order ([section 3.1](#31-rba1-as-it-exists)).
- **Adoption**: the decision, at view creation, to use an RBA1 image as the view's read-through data source.
- **Read-through data source**: a source consulted on the first read of a channel, *below* the cache: the read loads the channel into the cache exactly as a DAG read would.
- **Property test, generator, red control**: a property test states a property for every input that a *generator* produces (Claessen and Hughes [[3]](#ref-quickcheck)); a *red control* injects one fault into the implementation and requires the property to fail for its stated reason (mutation analysis, DeMillo, Lipton and Sayward [[4]](#ref-mutation)).

## 3. Context

### 3.1 RBA1 as it exists

The format is fixed by `TwoLevelRSpaceCheckpointCodec.v` (lines 12 to 44):

| Part | Bytes | Meaning |
|---|---|---|
| magic and version | `52 42 41 01` (`"RBA"` 0x01) | identifies RBA1, version 1 |
| outer frame | varint length, then the outer ACT | the outer map: one endpoint per loaded channel |
| channel count | canonical unsigned varint | the number of outer endpoints |
| inner frames | for each endpoint, in the outer map's own cursor order: varint length, then the inner Bag ACT | the Bag of each channel; an empty Bag still has its frame |

Writing $`\mathrm{frame}(x) = \mathrm{varint}(|x|) \mathbin{\Vert} x`$, an image $`I`$ with outer ACT $`o`$ and inner ACTs $`b_1, \dots, b_n`$ encodes as

```math
\operatorname{encode}(I) = \texttt{RBA}\,\texttt{0x01} \mathbin{\Vert} \operatorname{frame}(o) \mathbin{\Vert} \operatorname{varint}(n) \mathbin{\Vert} \operatorname{frame}(b_1) \mathbin{\Vert} \cdots \mathbin{\Vert} \operatorname{frame}(b_n)
```

and its content digest is BLAKE2b-256 [[7]](#ref-blake2) of the domain-separated preimage $`\texttt{RBAH}\,\texttt{0x01} \mathbin{\Vert} \operatorname{encode}(I)`$ (`rba1_checkpoint_hash_preimage`). Nothing is decoded, sorted or flattened: the frames hold PathMap's own bytes.

What the format cannot hold matters as much: an RBA1 image has no continuation and no join. It is the data domain only ([fact F2](#33-facts-that-decide-the-role)).

### 3.2 The binding rulings, verbatim

- **Answer 44 (2026-11-25)**: "Build it, the specification and formal models are complete which means the implementation will be straightforward. Be sure to exhaustively extract all the invariants from the formal specifications to make them property-based tests to ensure the implementation aligns with the specification. The specification and formal modeling are the most difficult and time-consuming parts so long as they are truly complete." The answer is the go-ahead for RBA1's persisted format.
- **Answer 54 (2026-11-25)**: "Rollback window? There should not be a rollback window and I am absolutely not a fan of maintaining heavy forks of code within the same project. Once the pathmap backend is migrated to, remove the lmdb backend."
- **Ruling D1**: a chain runs on one backend from genesis.
- **PathMaps stay PathMaps (2026-11-23)**: never sort entries for hashing, never flatten a PathMap to a list; lexicographic trie order and PathMap's native serialization are settled.
- **Answer 31 (2026-11-17)**: lock-free first; shared readers if a lock is needed; minimal critical sections. "Race conditions are unacceptable."
- **Consensus**: the consensus state roots must stay the frozen RadixHistory roots that the coupled binding binds; a choice that changes consensus-visible bytes (roots, block contents) or a wire message goes to the owner before it is made. Answer 44 covers RBA1's persisted format only.
- **Formal proofs**: no axiom, assumption or admission written in the repository; an axiom of Rocq's standard library may be relied on and is then named as the library's.

### 3.3 Facts that decide the role

Each fact was read in the source tree of this design (base `c23682383`).

| Fact | Statement | Where |
|---|---|---|
| F1 | The 2026-09-02 design made RBA1 a future *recovery authority* that replaces the DAG for the data layout: "RBA1 may become a production recovery authority only after ... restart comparison proves exact semantic equivalence with the canonical-DAG baseline." Read literally, that role is a second persistence backend. | [RBA1 catalog](rba1-checkpoint-recovery-invariant-catalog-2026-09-02.md), lines 13 and 118 |
| F2 | RBA1 encodes the data domain only; continuations and joins stay "inside the same exact state value", outside RBA1. So RBA1 can never stand in for a whole state: it cannot be a backend, a backup, an export or a transfer format. | `TwoLevelRSpaceCheckpointCodec.v` header; `TwoLevelRSpaceCheckpointRecovery.v`, lines 546 to 549 |
| F3 | The approved recovery model already places RBA1 inside the DAG's generation publication: one content-addressed object in the generation's ordered inventory, keyed by the digest of the `RBAH` 0x01 preimage and bound by the WAL receipt; the physical index generation advances while the semantic state generation is kept. | `TwoLevelRSpaceCheckpointRecovery.v`, lines 412 to 416, 461 and 480 |
| F4 | The engineering journal's decision J-034 reserved a slot for "ACT images" in "a separately bound, discardable accelerator manifest"; `AcceleratorArtifactKind::ActImage = 5` exists and is unused. The receive accelerator fixed the adoption rule for persisted accelerators: adopt only when the bound semantic manifest equals the target's `ObjectRefV1`. | [engineering journal](pathmap-engineering-journal-2026-08-23.md), lines 2551 to 2566; `rspace++/src/rspace/persistence/manifest.rs`, line 310; [integration design](../rspace/pathmap-bag-rspace-integration.md), lines 1791 to 1848 |
| F5 | After every durable checkpoint and every reset, RSpace installs a fresh lazy view with an empty cache; the only entry that takes a cache is `store_on`. | `rspace++/src/rspace/rspace.rs`, lines 921 to 969; `rspace++/src/rspace/state/rspace_state_authority.rs`, lines 1326 to 1372 |
| F6 | A generation descriptor has a fixed body with no accelerator field; its inventory is the retained union plus the retention-manifest singleton (V1) or the metadata closure (V2). Every one of the eighteen sixteen-byte DAG domains begins with the bytes `RS` (82, 83); the RBA1 magic and hash domain begin with `RB` (82, 66). | `rspace++/src/rspace/persistence/checkpoint.rs`, lines 28 to 34, 184 to 301 and 430 to 486; the domain list of the role theory |
| F7 | `ObjectRefV1::new` refuses an encoded length below 32 bytes. | `rspace++/src/rspace/persistence/canonical.rs`, lines 10 and 60 to 69 |
| F8 | Durable mode's consensus identity is `DirectManifestV1`, the digest of the semantic manifest; the coupled RadixHistory binding governs LMDB mode only, and its bridge is deferred. | [generation-checkpoint catalog](generation-checkpoint-invariant-catalog-2026-08-28.md): [durable state roots](generation-checkpoint-invariant-catalog-2026-08-28.md#durable-state-roots-2026-11-11), [direct manifest identity contract](generation-checkpoint-invariant-catalog-2026-08-28.md#direct-manifest-identity-contract-2026-11-11), [preserved legacy consensus-identity contract](generation-checkpoint-invariant-catalog-2026-08-28.md#preserved-legacy-consensus-identity-contract-2026-09-07) |
| F9 | Generation publication has no production caller at this base: every call of `publish_generation_checkpoint_v1` and `compact_generation_v1` outside their own module is in `rspace++/tests/persistence/`, and eviction has no production caller ("the retention policy that evicts is task 7756"). | `rspace++/src/rspace/persistence/durable/publication.rs`, lines 724, 894, 1306 and 1317; [generation-checkpoint catalog](generation-checkpoint-invariant-catalog-2026-08-28.md), lines 3030 to 3031 |
| F10 | `HotStore::changes` and `HotStore::checkpoint_changes` emit one action for every *loaded* record, and the data store keeps no clean or dirty mark. A view whose cache were pre-filled from an image would therefore re-write every adopted channel at its next checkpoint. | `rspace++/src/rspace/hot_store.rs`, lines 2196 to 2290; `rspace++/src/rspace/data_index.rs` |

## 4. The role

### 4.1 Statement

Decision D-1 is quoted in the [summary](#1-summary). It follows from the facts: F1 and answer 54 exclude the replacement role; F2 excludes every role in which RBA1 stands for a whole state; F3 shows where the approved recovery model already puts the object; F4 supplies the precedent of a discardable accelerator and its exact adoption rule; F6 shows that the object cannot be confused with any DAG object.

![RBA1 beside the DAG backend: the DAG owns the manifests, closures, generations, catalog, reclamation and state transfer; RBA1 is one optional object in a generation's inventory that a view's adoption check reads; the durable state root and state transfer never reach it.](figures/rba1-role-placement.svg)

*Figure 1. Placement. Solid arrows are the dependencies the role allows; red dashed arrows are dependencies the role forbids, each refuted by a model invariant and a test. ([PlantUML source](figures/rba1-role-placement.puml))*

### 4.2 The rules of the role

| Rule | Statement | Proven or checked by |
|---|---|---|
| R1 | An image is written only inside a maintenance publication of a generation, from the state the generation keeps, streamed in the outer map's own cursor order; at most one image per generation; never in a block publication. A failure of the writer fails the whole publication through the DAG's existing failure-atomic path. | `block_publications_write_no_rba1_byte`, `appended_blocks_write_no_rba1_byte`; TLA+ `Rba1WritesWithinGenerationPublications`, `AtMostOneImagePerGeneration` |
| R2 | The image is one more singleton of the generation's ordered inventory, bound by the descriptor's state and the WAL receipt. An image shorter than 32 bytes, the least length an `ObjectRefV1` allows, is not written. | `constructed_rba1_object_is_exactly_inventory_bound`; F7 |
| R3 | Restart selection is the DAG's. A present RBA1 object must validate exactly, or the node refuses to open (fail closed, as the approved recovery model specifies). | `accelerated_selection_refines_the_dag_selection`, `damaged_present_rba1_rejects_a_complete_successor`; TLA+ `NeverAdmitsDamagedGeneration` |
| R4 | A view created at root $`r`$ adopts the image of generation $`g`$ only if $`g`$ is selected and acknowledged, the object validates exactly as it is read, and the state $`g`$ keeps equals $`r`$ as an `ObjectRefV1`. | `adoption_requires_the_exact_state_acknowledgement_and_validation`, `physical_index_adoption_is_refuted`; TLA+ `AdoptedImageIsValid`, `AdoptedFromAcknowledgedGeneration` |
| R5 | An adopted image is a read-through data source below the cache: the first read of a channel loads it from the image's inner Bag when the channel is an outer endpoint of the image (an empty Bag stays loaded and empty), and from the DAG otherwise. The view's loaded set, change set, roots, match results and costs are those of the plain view (decision D-4). | `adopted_view_reads_equal_dag_reads`, `adopted_loaded_empty_channel_stays_loaded_and_empty`; TLA+ `ViewReadsEqualDagReads`; the change-set obligation is executable only (RBA1-ROLE-04) |
| R6 | The object lives and dies with its generation's packs (`reclaim.v1`); a stream reader holds the generation lease while it reads; a new generation writes a fresh image of its own state and never carries an earlier one forward. | `live_rba1_images_never_exceed_live_generations`; TLA+ `ReadersReadLiveGenerations`, `ImagesMatchTheirGeneration`, `ImagesBelongToUsedGenerations`, `LiveImagesWithinLiveGenerations` |
| R7 | No semantic object references the image, no closure, retention manifest or state transfer contains it, and no consensus identity reads it. | `consensus_identity_ignores_the_rba1_object_and_the_inventory`; TLA+ `IdentityIsManifestOnly` |

The rules add no lock, no thread and no scheduler: the writer runs inside the DAG's single-writer publication; adoption is one atomic read of the current generation snapshot followed by reads of immutable bytes under a lease that the DAG already provides ([section 7.4](#74-answer-31-lock-free-first)).

### 4.3 The lifecycle of one image

![Sequence of one generation's RBA1 object: the DAG owner writes WAL PREPARE, the RBA1 writer streams the kept state's data domain into the pack while hashing, the descriptor and inventory bind the object, WAL COMMIT and the catalog slot publish the generation, readmission validates the object or refuses to open, blocks publish only changed objects, a view at the kept state adopts the image, and reclamation deletes the object with its generation.](figures/rba1-generation-lifecycle.svg)

*Figure 2. One generation's image from its write to its reclamation. ([PlantUML source](figures/rba1-generation-lifecycle.puml))*

**The writer, in literate form.** The writer runs inside the maintenance publication of generation $`g`$, after the DAG has written `PREPARE` and the retained closure into $`g`$'s pack, and before the descriptor. It needs the state $`s`$ that $`g`$ keeps and the pack writer of $`g`$. Every byte it emits goes to the pack and to one incremental BLAKE2b-256 hasher, so the object's digest is known the moment its last byte is written, and no buffer ever holds the whole image (the streaming theory's `streaming_eliminates_the_whole_rspace_buffer`).

```text
procedure WRITE_RBA1_IMAGE(pack, s)                        ▷ inside the publication of g
    hasher ← BLAKE2b-256 fed with "RBAH" 0x01              ▷ the hash domain
    length ← 0
    procedure EMIT(bytes)                                  ▷ the only output path
        pack.append(bytes); hasher.update(bytes); length ← length + |bytes|
    EMIT("RBA" 0x01)
    outer ← the outer map of the data domain of s          ▷ a PathMap, read through a view at s
    EMIT(frame(ACT(outer)))                                ▷ PathMap's own serializer
    EMIT(varint(number of endpoints of outer))
    for each endpoint c of outer, in outer's own cursor order:
        bag ← the inner Bag of c at s                      ▷ PathMap<Multiplicity>, possibly empty
        EMIT(frame(ACT(bag)))                              ▷ one inner ACT retained at a time
    if length < 32 then
        return NO_IMAGE                                    ▷ rule R2; the generation carries no image
    return ObjectRefV1(hasher.digest(), length)            ▷ the DAG adds it to the inventory
```

The loop never sorts: the outer map's cursor order is PathMap's lexicographic trie order, which the rulings settle. The peak retained bytes are those of the largest single ACT, as the streaming theory states (`current_peak_materialization_is_exactly_one_largest_act_object`). If an append fails, the procedure returns the error and the DAG's publication fails as a whole: no catalog slot changes and the predecessor stays current (the compatibility theory's `rejected_migration_is_strongly_atomic`).

*Migration* under the role is the same procedure applied to a store that has no image yet: the first maintenance publication after the writer is enabled writes the first image. Nothing rewrites an existing generation in place.

### 4.4 Restart selection

![Activity diagram of restart selection: an old or torn slot selects the predecessor; a complete successor that fails the DAG's restart grade is refused; with no RBA1 object the successor is selected; with an object, an exact validation selects the successor and exposes its image, and a damaged object refuses to open.](figures/rba1-restart-selection.svg)

*Figure 3. Restart selection with an optional RBA1 object. ([PlantUML source](figures/rba1-restart-selection.puml))*

The DAG's `select_after_crash(slot, grade)` returns `SelectOld` for an old or torn slot, and `SelectNew` or `RejectDamagedNew` for a complete slot according to its restart grade. The role changes only the grade, and only by a conjunction:

```math
\mathrm{grade}_{\mathrm{acc}}(c) \;=\; \mathrm{grade}_{\mathrm{dag}}(c) \;\wedge\; \bigl(\mathrm{rba1}(c) = \bot \;\vee\; \mathrm{exact}(\mathrm{rba1}(c))\bigr)
```

where $`c`$ is the complete successor, $`\mathrm{rba1}(c) = \bot`$ means that its inventory holds no RBA1 object, and $`\mathrm{exact}`$ is the exact validation of the recovery theory (complete bytes, exact receipt, exact physical and semantic generations). Because the grade only loses a conjunct's worth of truth, the selection with RBA1 *refines* the DAG's selection (theorem `accelerated_selection_refines_the_dag_selection`):

```math
\mathrm{sel}_{\mathrm{acc}}(c) = \mathtt{SelectNew} \;\Rightarrow\; \mathrm{sel}_{\mathrm{dag}}(c) = \mathtt{SelectNew},
\qquad
\mathrm{sel}_{\mathrm{dag}}(c) = \mathtt{SelectOld} \;\Leftrightarrow\; \mathrm{sel}_{\mathrm{acc}}(c) = \mathtt{SelectOld}.
```

An RBA1 object can therefore never select a generation the DAG would not select, never change the choice of the predecessor, and can only turn a `SelectNew` into a `RejectDamagedNew` when it is damaged. That one difference is the fail-closed rule R3; [question Q3](#q3-damaged-rba1-object-at-restart-fail-closed-or-fail-open) asks the owner to confirm it.

### 4.5 Adoption and reads

![Activity diagram in two lanes: at view creation, one atomic read of the current generation snapshot decides whether the generation is acknowledged, carries an RBA1 object and keeps exactly the view's root; if so, the object is read under the generation lease and validated, and attached as a read-through source, otherwise the view is a plain lazy view; on the first read of a channel, an outer endpoint of the image loads from its inner Bag, any other channel from the DAG, and either way the channel is loaded exactly as without the image.](figures/rba1-view-adoption.svg)

*Figure 4. Adoption at view creation, and the first read of a channel. ([PlantUML source](figures/rba1-view-adoption.puml))*

**Adoption, in literate form.** A view is created by a reset, by the pre-state of a replayed block or by a restart. Creation reads the current generation snapshot once; nothing is locked. The comparison of the state is a comparison of `ObjectRefV1` values, never of physical index generations, because the physical index advances under maintenance while the state stays (the role theory refutes the physical-index rule by a counterexample, `physical_index_adoption_is_refuted`).

```text
procedure CREATE_VIEW(r)
    view ← a lazy view at r with an empty cache            ▷ exactly as without RBA1 (F5)
    snapshot ← the current generation snapshot             ▷ one atomic read
    if snapshot.acknowledged and snapshot.rba1 ≠ NONE and snapshot.state = r then
        lease ← the generation lease of snapshot           ▷ the DAG's existing lease
        match VALIDATE_AS_READ(lease, snapshot.rba1):
            EXACT(source)  → view.read_through ← source    ▷ immutable, shared, kept with the lease
            DAMAGED(error) → report error                  ▷ the view stays plain; restart refuses (R3)
    return view

procedure FIRST_READ(view, c)                              ▷ c is not loaded in view's cache
    if view.read_through ≠ NONE and c is an outer endpoint of view.read_through then
        bag ← the inner Bag of c in the image               ▷ an empty Bag is loaded and empty
    else
        bag ← the DAG's Bag of c at view.root
    load c with bag into view's cache                      ▷ the same load as the plain view
    return bag
```

`VALIDATE_AS_READ` streams the object once: it recomputes the digest, checks the framing, the canonical varints, the channel count, every ACT, and the exact receipt and generations, and returns an immutable source that keeps the validated bytes and, for each outer endpoint, the offset of its inner frame in a PathMap keyed by the channel path. The source is never flattened into a list and never sorted.

Why the source sits *below* the cache and does not pre-fill it is decision D-4 (fact F10): a pre-filled cache would make every adopted channel *loaded*, and the next checkpoint would write an action for each of them. The root would not change (a canonical radix DAG is a function of its endpoints), but every checkpoint after an adoption would re-encode the whole data domain once, and the change set would differ from the plain view's. With a read-through source the loaded set and the change set are those of the plain view by construction, and the comparison leaf checks it.

The read function is the one the role theory models, so its theorem applies to both placements:

```math
\mathrm{read}_{v}(c) =
\begin{cases}
\mathrm{cache}_{v}(c) & \text{if } c \text{ is loaded in } v,\\
\mathrm{contents}\bigl(D(\mathrm{root}(v)), c\bigr) & \text{otherwise,}
\end{cases}
\qquad
\mathrm{adopt}(r, a) \iff \mathrm{state}(a) = r \wedge \mathrm{ack}(a) \wedge \mathrm{valid}(a)
```

where $`D(r)`$ is the data domain of the state with root $`r`$. Theorem `adopted_view_reads_equal_dag_reads` states that whenever the accelerator is *sound* (every acknowledged and validated image refines the state it names), $`\mathrm{read}_{\mathrm{adopt}(r, a)}(c) = \mathrm{contents}(D(r), c)`$ for every channel $`c`$.

## 5. Answers to the questions of the design leaf

### 5.1 Reset to the state of an earlier block

A reset is the DAG's: the node resolves the block's state root to a retained state and installs a fresh lazy view at that root (F5). The view runs `CREATE_VIEW(r)` of [section 4.5](#45-adoption-and-reads): it adopts an image only when $`r`$ is exactly the state of the current, acknowledged generation; for any other earlier block it is a plain lazy view. RBA1 never holds the state of an earlier block unless that block's state is the one a generation keeps, and a reset never reads any other generation's image.

### 5.2 Consensus state roots

The roots are computed exactly as without RBA1, in both modes:

- **LMDB mode**: the frozen RadixHistory roots. LMDB mode has no DAG generation, hence no RBA1 object at all.
- **Durable mode**: `DirectManifestV1`, the digest of the `SemanticStateManifestV1`, by the owner's ruling of 2026-11-11 (F8). The manifest names the data, continuation and join roots of the DAG; nothing in it names an RBA1 object (R7).

Theorem `consensus_identity_ignores_the_rba1_object_and_the_inventory` states the second point for any identity function of the manifest: two generations with the same manifest have the same identity whatever their inventories and RBA1 objects. TLA+ checks it as `IdentityIsManifestOnly`, and the mutant `identity-reads-rba1` shows the invariant catches a root that hashes the image. No consensus-visible byte and no wire message changes, so no owner decision is needed under the consensus ruling. The design leaf's premise that the roots "stay the frozen RadixHistory roots bound by the coupled binding" holds for LMDB mode only; [finding 3](#12-findings) records it.

### 5.3 Replay

Replay resets the view to each block's pre-state, runs the block's deploys and compares the post-state root with the block's. Under the role a replayed block's view adopts an image only at a generation's own state; its reads equal DAG reads (`adopted_view_reads_equal_dag_reads`), and by rule R5 its loaded set and change set are those of the plain view. Matches, costs and the post-state root are therefore identical with and without the image; the comparison leaf checks all five observations on generated block sequences (RBA1-ROLE-04).

### 5.4 State transfer

State transfer exports the retained closure of a root (`rspace++/src/rspace/persistence/durable/transfer_export.rs`, lines 613 and 774). The RBA1 object is in no closure (R7), so the transfer stream is byte-identical with and without RBA1 and the receiving node gets no image; it writes its own at its next maintenance publication if its writer is enabled. RBA1 adds no transfer format (F2 forbids it anyway).

### 5.5 Garbage collection

The object is stored in its generation's packs and listed in its inventory; `reclaim.v1` deletes those packs once a successor generation is acknowledged and no lease holds the predecessor, and the object goes with them (R6). A stream reader, including `VALIDATE_AS_READ` and a view's read-through source, holds the generation lease, so reclamation can never delete an image under a reader (TLA+ `ReadersReadLiveGenerations`; the mutant `reclaim-under-reader` violates it). Because the object is outside every closure, closure-based reachability never needs to know it: the image is reachable only through its inventory, and it dies with the inventory. RBA1 adds no collector, no retention policy and no lease kind.

### 5.6 History without writing the whole state at every block

History is the DAG's: each block publication writes only the objects the block changed, and every retained state shares every unchanged object with its neighbours, which is the point of a Merkle DAG [[8]](#ref-merkle). The design leaf notes the alternative's cost: an envelope that holds a complete image and no reference to an earlier checkpoint costs, over $`N`$ retained checkpoints of a state of size $`|S|`$,

```math
E_{\mathrm{envelope}}(N) = N \cdot |S| .
```

The role writes no envelope per block. Let $`\tau`$ be a trace of publications, $`B(\tau)`$ and $`M(\tau)`$ its numbers of block and maintenance publications, and $`\hat{I}`$ an upper bound on one image's length. The role theory proves

```math
\mathrm{bytes}_{\mathrm{RBA1}}(\tau) \le M(\tau) \cdot \hat{I},
\qquad
\mathrm{bytes}_{\mathrm{RBA1}}(\tau \cdot \beta) = \mathrm{bytes}_{\mathrm{RBA1}}(\tau)
\ \text{for every sequence } \beta \text{ of block publications,}
```

(`trace_rba1_bytes_are_bounded_by_maintenance`, `appended_blocks_write_no_rba1_byte`), while an envelope per block grows by $`|S|`$ with every block (`envelope_per_block_cost_grows_with_every_block`):

```math
E(\tau \cdot \langle b \rangle) = E(\tau) + |S|,
\qquad
\mathrm{bytes}_{\mathrm{RBA1}}(\tau \cdot \langle b \rangle) = \mathrm{bytes}_{\mathrm{RBA1}}(\tau).
```

Live images never exceed live generations (`live_rba1_images_never_exceed_live_generations`), so the disk held by images at any moment is at most one image per live generation, normally the current one and a superseded one awaiting reclamation. The resource leaf measures the constants on the benchmark states; this note states no number it did not measure.

## 6. Alternatives considered

| Alternative | Why it was rejected |
|---|---|
| RBA1 as the replacement recovery authority of the data layout (the 2026-09-02 activation rule, F1) | A second persistence backend beside the DAG: answer 54 forbids it, and ruling D1 forbids a chain that changes backend. |
| RBA1 as a backup or export format | RBA1 holds no continuation and no join (F2); it cannot restore a state, and state transfer already exports the retained closure. |
| RBA1 as the checkpoint written at every block (an envelope) | Costs $`N \cdot \lvert S \rvert`$ for $`N`$ retained checkpoints ([section 5.6](#56-history-without-writing-the-whole-state-at-every-block)) and duplicates the DAG's incremental publication. |
| RBA1 files beside the DAG, outside its inventory (a sidecar) | Needs its own durability, recovery, garbage collection and leases: a second store in all but name. It is option C of [question Q2](#q2-the-dag-side-consequences-of-the-inventory-placement). |
| An image of the hot store's working set at the publication | After every checkpoint the view's cache is empty (F5), so at a maintenance publication the working set is almost always empty; the role writes the whole data domain of the kept state. The role theory proves that both kinds of image refine their state (`working_set_image_refines_its_state`, `whole_state_image_refines_its_state`), so the read path is correct for either. |
| Adoption keyed by the physical index generation | Unsound: maintenance advances the physical index while the state stays, so an older image would be adopted for a newer state; `physical_index_adoption_is_refuted` exhibits the wrong read. |
| Fail open: ignore a damaged image at restart | Possible and safe for reads (the DAG is complete), but it departs from the approved recovery model and hides pack corruption; [question Q3](#q3-damaged-rba1-object-at-restart-fail-closed-or-fail-open) asks the owner. |
| Pre-filling the view's cache with the image | Changes the change set of every following checkpoint (F10); the read-through source does not (decision D-4). |
| Adopting an image of an earlier generation state at a later root, for the channels that the blocks in between did not change | Would raise the hit rate of adoption, but needs an exact changed-channel set per block and a new formal obligation; deferred to [question Q4](#q4-what-triggers-the-image-write-in-production). |

## 7. The role against each binding ruling

### 7.1 Answer 54: no second persistence backend, no heavy fork

The DAG keeps every responsibility of a persistence backend: the manifests and closures, generation publication and its failure atomicity, the WAL, the catalog and its restart selection, readmission, reclamation and leases, state transfer and the consensus identity. RBA1 takes none of them:

- it is written by the DAG's own publication and stored in the DAG's own packs (R1, R2);
- it can only withdraw a successor, never select one (R3 and `accelerated_selection_refines_the_dag_selection`);
- a view without it is complete; with it, reads are the DAG's reads (R5);
- it has no collector, lease, transfer or identity of its own (R6, R7).

There is no second code path for any of these responsibilities, so there is nothing to fork, and removing RBA1 would remove one object kind, one writer step, one restart conjunct and one adoption check. The stop condition of the design leaf, "no role avoids a second backend", therefore does not apply.

### 7.2 Ruling D1: one backend from genesis

A chain runs on the DAG backend from genesis whether or not its nodes write images; an image is a derived object inside that backend, and a node with the writer disabled reads the same chain. Enabling or disabling the writer changes no consensus byte (R7), so it is not a change of backend.

### 7.3 PathMaps stay PathMaps

The writer emits PathMap's own ACT bytes for the outer map and for each inner Bag, in the outer map's own cursor order; it sorts nothing and flattens nothing ([section 4.3](#43-the-lifecycle-of-one-image)). The reader validates those bytes and keeps them, with a PathMap from channel path to frame offset ([section 4.5](#45-adoption-and-reads)). The only list in the format is the sequence of inner frames, which *is* the outer cursor order, not a projection of it. The executable rule is the ledger row of the streaming leaf `writer_streams_native_cursor_order_without_sorting_or_flattening`.

### 7.4 Answer 31: lock-free first

- The writer runs inside the DAG's single-writer publication; it takes no lock of its own.
- Adoption is one atomic read of the current generation snapshot; the validated source is immutable and shared by reference between views; the generation lease is the DAG's existing lease.
- The first read of a channel reads immutable bytes; the cache it loads is the view's own, as without RBA1.

No critical section is added. Race freedom between readers and reclamation is the invariant `ReadersReadLiveGenerations`, checked by TLC; the inventory leaf adds a model-checked schedule test of the lease against reclamation.

### 7.5 Consensus-visible bytes and wire messages

Neither changes: the durable state root reads the manifest only, block contents do not mention images, the transfer stream carries the closure only, and no wire message gains a field ([section 5.2](#52-consensus-state-roots), [section 5.4](#54-state-transfer)). The DAG-side changes that the inventory placement needs are persisted-format changes of the node's own store, within answer 44's scope; [question Q2](#q2-the-dag-side-consequences-of-the-inventory-placement) lists them so that the owner sees each one.

### 7.6 Answer 44's scope: RBA1's persisted format

The design adds one persisted object kind (the RBA1 object in a generation's inventory) and no other record kind, magic number or file. The object's bytes are exactly the approved format; the descriptor, the WAL records and the catalog keep their layouts ([question Q2](#q2-the-dag-side-consequences-of-the-inventory-placement), option A).

### 7.7 Formal proofs without local axioms

The two new theories close every reported capstone under the global context: the gate's `Print Assumptions` reports "Closed under the global context" for all 21 and 16 capstones, and `coqchk` accepts the eight RBA1 modules ([section 14](#14-evidence)). Neither theory declares an axiom, a parameter or an admission.

## 8. The formal model

### 8.1 The six theories, read under the role

The six 2026-09-02 theories keep every statement and every proof. They speak of RBA1 as an *authority*; under the role, the authority is the image that recovery exposes beside the selected DAG generation, and "legacy" is the DAG's own reading of the state and its decoders. The reading of each family:

| Family | Statements | Reading under the role |
|---|---|---|
| Codec (`TwoLevelRSpaceCheckpointCodec.v`) | 16 | Unchanged: the image's bytes. |
| Streaming (`TwoLevelRSpaceCheckpointStreaming.v`) | 17 | Unchanged: the writer and the reader of [section 4](#4-the-role). |
| Compatibility (`TwoLevelRSpaceCheckpointCompatibility.v`) | 16 | Consensus, protobuf and bincode bytes are unchanged (R7); *migration* is the first image of a store without one, inside a maintenance publication, failure-atomic and written once; *current-format precedence* is the dispatch of an object that begins with the RBA1 magic to the RBA1 decoder only. |
| Codec mutants (`TwoLevelRSpaceCheckpointMutants.v`) | 3 | Each of the 40 mutants becomes a red control of the implementation (see O1 below). |
| Recovery (`TwoLevelRSpaceCheckpointRecovery.v`) | 24 | The exposed image of the selected generation; a damaged image never falls through (R3); the semantic generation of an image is the kept state's, and an image written after accepted matches images the post-match state (`accepted_match_binds_artifact_to_exact_successor_state_generation`). |
| Recovery mutants (`TwoLevelRSpaceCheckpointRecoveryMutants.v`) | 6 | The four RBA1-REC-M controls, unchanged. |

**Observation O1.** The two mutant theories prove that a reference observation differs from a literal "mutated" observation; the mutated side is a constant, not the output of a mutated definition. The statements are true and not vacuous, but each shows that the fixture *distinguishes* the two observations, not that the fault *produces* the mutated one. The ledger therefore maps every mutant to a red control that injects the fault into the implementation, where the mutation is real.

### 8.2 The role theory

[`TwoLevelRSpaceCheckpointRole.v`](../../../formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRole.v) has 25 statements in five groups; its catalog `rba1_role_invariant_catalog` has 11 IDs.

| Group | Statements | What they prove |
|---|---|---|
| Domain separation | `dag_domains_are_eighteen_distinct_sixteen_byte_strings`, `every_dag_domain_begins_with_rs`, `rba1_bytes_never_begin_with_a_dag_domain`, `rba1_hash_preimages_never_begin_with_a_dag_domain` | The eighteen DAG domains, copied byte for byte from the sources, are distinct sixteen-byte strings that begin with `RS`; no RBA1 image and no RBA1 hash preimage begins with any of them. |
| Restart selection | `absent_rba1_keeps_the_dag_selection`, `restart_grade_rba1_keeps_the_dag_selection`, `old_or_torn_slot_selects_the_predecessor_with_or_without_rba1`, `damaged_present_rba1_rejects_a_complete_successor`, `accelerated_selection_refines_the_dag_selection`, `selected_accelerated_successor_exposes_its_exact_rba1_image` | [Section 4.4](#44-restart-selection), over the DAG's own `select_after_crash` and the recovery theory's `restart_grade_rba1` and `recover_rba1_generation`. |
| Consensus identity | `consensus_identity_ignores_the_rba1_object_and_the_inventory` | An identity computed from the manifest ignores the inventory and the object; a restatement of the definition, kept because rule R7 rests on it. |
| Adoption | `adopted_view_reads_equal_dag_reads`, `adoption_requires_the_exact_state_acknowledgement_and_validation`, `adopted_loaded_empty_channel_stays_loaded_and_empty`, `physical_index_adoption_is_refuted`, `working_set_image_refines_its_state`, `whole_state_image_refines_its_state` | [Section 4.5](#45-adoption-and-reads). The refutation is an `Example` with a concrete state, accelerator and channel on which the physical-index rule reads a datum that the DAG does not hold. |
| History cost and lifetime | `block_publications_write_no_rba1_byte`, `trace_rba1_bytes_are_bounded_by_maintenance`, `appended_blocks_write_no_rba1_byte`, `envelope_per_block_cost_grows_with_every_block`, `superseded_image_count_is_bounded`, `live_rba1_images_never_exceed_live_generations`, `block_publications_leave_live_generations_unchanged`, `rba1_role_invariant_catalog_is_unique_and_exact` | [Section 5.6](#56-history-without-writing-the-whole-state-at-every-block) over an abstract publication trace (`BlockPublication`, `MaintenancePublication`, `GenerationReclamation`). Two of them are restatements of a definition (`block_publications_write_no_rba1_byte`, `block_publications_leave_live_generations_unchanged`) and are mapped all the same. |

The model's key definitions, in the notation of [section 4](#4-the-role):

- `accelerated_restart_grade` is $`\mathrm{grade}_{\mathrm{acc}}`$; `accelerated_selection` and `dag_selection` apply `select_after_crash` to it and to $`\mathrm{grade}_{\mathrm{dag}}`$.
- `adoption_is_allowed root a` is $`\mathrm{adopt}(r, a)`$; `adopt_view` gives the view the image when it holds and an empty cache otherwise; `view_read` is $`\mathrm{read}_v`$.
- `accelerator_is_sound` says that every acknowledged and validated image refines the state it names (`image_refines_state`).
- `rba1_bytes_written` charges only `MaintenancePublication _ (Some bytes)`; `envelope_per_block_bytes` charges $`|S|`$ per block publication.

### 8.3 The witness theory: no statement is vacuous

A conditional statement is *vacuous* when no value satisfies its hypotheses; it is then true and says nothing. [`TwoLevelRSpaceCheckpointRoleWitnesses.v`](../../../formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRoleWitnesses.v) exhibits, for each of the 28 conditional statements of the six theories (26 implications and 2 biconditionals) and the 12 of the role theory, values that satisfy all hypotheses at once, using the theories' own fixtures: a real `prepare_match_changes` run, and the recovery theory's real publication trace. For the one refutation, `refused_match_cannot_publish_successor_semantic_state`, it shows each set of all but one non-trivial hypothesis satisfiable, so every hypothesis is needed (`witness_refused_match_hypotheses_are_each_needed`). The witness catalog `rba1_role_witness_catalog` has 40 IDs. In the ledger each witness becomes a *coverage assertion* of a generator: the property test must count the generated cases that satisfy the antecedent and fail if there are none.

### 8.4 The TLA+ model

The role adds a crash-recovery and concurrency protocol (the writer inside publication, adoption at view creation, readers against reclamation, restart selection, corruption), so it is model-checked in TLA+ [[1]](#ref-tla) [[2]](#ref-specifying-systems): [`RSpaceRba1Role.tla`](../../../formal/tlaplus/stack_safe_pda/RSpaceRba1Role.tla), with the baseline configuration `RSpaceRba1Role.cfg` (`MaxStates = 3`, `MaxGenerations = 2`, at most one injected corruption).

![State diagram of the model: the node is up, down or refused; Init starts up with generation 1 keeping state 1 and a valid image; blocks, views, generation publication, acknowledgement, reads and reclamation keep it up; a crash takes it down; restart brings it up when the current image is exact or absent and refuses when it is damaged; eight faulty steps from up and the faulty RestartPastDamage are the mutants.](figures/rba1-role-model-states.svg)

*Figure 5. The model's control states and actions, with the nine faulty actions of the mutants. ([PlantUML source](figures/rba1-role-model-states.puml))*

**Variables.** `mode` (up, down, refused); `root`, the current view's root; `nextState`, the next block's state; `dag`, the states the DAG holds; `cache`, the current view's adopted image if any; `gens`, the generation slots; `images`, the RBA1 objects of each generation; `cur`, the generation the catalog selects; `pending`, the publication in flight; `readers`, the generations whose lease a stream reader holds; `imageWritesByBlocks`; `lastIdentity`, the last block's state and identity; `admittedDamaged`; `corruptions`.

**Abstraction.** A state's data is represented by the state's name (`DagRead(s) == s`) and its identity by the name too (`ManifestIdentity(s) == s`). Distinct states thus have distinct data, which is the pessimistic choice: any read of the wrong state's image is a visible violation.

**Actions.** `Block` (a block publication: a new state and a fresh view with no cache), `MakeView(r)` (adoption by rule R4), `BeginGeneration(g)`, `CommitGeneration` and `AcknowledgeGeneration` (a maintenance publication writing one image of the kept state; acknowledgement refuses a damaged image), `Crash`, `Restart(r)` (selection by rule R3), `Refused` (stutter), `Corrupt(g)` (damages one image, at most once), `StartRead(g)` and `EndRead(g)` (a stream reader with its lease) and `Reclaim(g)`.

**Invariants**, all checked on every reachable state:

| Invariant | Meaning |
|---|---|
| `TypeOK` | Every variable has its type. |
| `ViewReadsEqualDagReads` | The current view reads the DAG's data of its root. |
| `AdoptedImageIsValid` | An adopted image is valid. |
| `AdoptedFromAcknowledgedGeneration` | An adopted image comes from an acknowledged generation. |
| `IdentityIsManifestOnly` | The last block's identity is the identity of its state's manifest. |
| `Rba1WritesWithinGenerationPublications` | No image is written outside a generation publication. |
| `ReadersReadLiveGenerations` | Every generation a reader holds still exists. |
| `NeverAdmitsDamagedGeneration` | No generation with a damaged image is ever admitted. |
| `ImagesMatchTheirGeneration` | Every image images its own generation's state. |
| `AtMostOneImagePerGeneration` | No generation has two images. |
| `ImagesBelongToUsedGenerations` | No image exists in an unused generation slot. |
| `CurrentGenerationExists` | The selected generation exists. |
| `LiveImagesWithinLiveGenerations` | Live images never exceed live generations. |

**Mutants.** Each mutant configuration sets the constant `Fault`, which enables exactly one faulty action; each faulty action is guarded by one line `/\ Fault = "<fault>"`, so a red control can enable it by replacing that line with `/\ TRUE`. Observed on 2026-11-25 with TLC 2.19 ([section 14](#14-evidence)):

| Fault | Faulty action | Invariant violated | Counterexample (actions after `Initial`) |
|---|---|---|---|
| `adopt-foreign` | `MakeViewAdoptingForeign` | `ViewReadsEqualDagReads` | `Block`, `MakeViewAdoptingForeign` |
| `adopt-unacknowledged` | `MakeViewAdoptingUnacknowledged` | `AdoptedFromAcknowledgedGeneration` | `BeginGeneration`, `CommitGeneration`, `MakeViewAdoptingUnacknowledged` |
| `adopt-unvalidated` | `MakeViewAdoptingUnvalidated` | `AdoptedImageIsValid` | `Corrupt`, `MakeViewAdoptingUnvalidated` |
| `stale-cache` | `BlockKeepingCache` | `ViewReadsEqualDagReads` | `MakeView`, `BlockKeepingCache` |
| `identity-reads-rba1` | `BlockWithImageIdentity` | `IdentityIsManifestOnly` | `BlockWithImageIdentity` |
| `image-per-block` | `BlockWritingImage` | `Rba1WritesWithinGenerationPublications` | `BlockWritingImage` |
| `reclaim-under-reader` | `ReclaimUnderReader` | `ReadersReadLiveGenerations` | `Block`, `StartRead`, `BeginGeneration`, `CommitGeneration`, `AcknowledgeGeneration`, `ReclaimUnderReader` |
| `damaged-falls-through` | `RestartPastDamage` | `NeverAdmitsDamagedGeneration` | `Corrupt`, `Crash`, `RestartPastDamage` |
| `carry-forward-image` | `BeginGenerationCarryingImage` | `ImagesMatchTheirGeneration` | `Block`, `BeginGenerationCarryingImage` |

Every counterexample takes its faulty action, and every mutant violates the invariant it was written against.

The counterexamples above come from one run with two TLC workers. With more than one worker, TLC's search is not strictly breadth-first, so another run may report another counterexample, and not always one of the same length: a later two-worker run reported the `reclaim-under-reader` counterexample without its first `Block` and the `damaged-falls-through` counterexample with a `Block` before `Corrupt`. What cannot change is that a counterexample of a mutant takes its faulty action: a behaviour without that action is a behaviour of the baseline specification under the same constants, and the baseline run shows that every invariant holds in all of those. The runner therefore checks the violated invariant and the faulty action, never the length of the counterexample.

### 8.5 Running the model

From the repository root:

```text
scripts/check-stack-safe-pda-proofs.sh --rba1-role     # the eight RBA1 theories, closed counts, coqchk
scripts/check-rspace-rba1-role-model.sh               # TLC: the baseline, then each mutant must fail
```

The proof gate compiles the dependency chain, requires the closed-capstone counts 4, 4, 5, 3, 14 and 6 for the six theories and 21 and 16 for the two new ones, scans the eight theories for placeholders and runs `coqchk`. The TLC runner checks the baseline for the 13 invariants and requires each mutant to fail with its invariant and a trace; it writes its logs under `target/verification/rba1-role/`. The main path of the proof gate runs both.

### 8.6 What the model does not cover

- **Bounds.** TLC checks every state within `MaxStates = 3`, `MaxGenerations = 2` and one corruption; it proves nothing beyond them. The Rocq statements are unbounded.
- **Liveness.** No liveness property is stated: a node may refuse to open forever after a corruption, which is the fail-closed choice.
- **Change sets.** Both models model the read function, not the hot store's change set; decision D-4's obligation (RBA1-ROLE-04) is executable only.
- **Data.** The TLA+ model abstracts data by state names; the content of an image is the Rocq theories' and the codec tests' concern.
- **Refinement.** The implementation's refinement of the model is checked by replaying random action sequences of the model against the implementation (`implementation_traces_refine_the_tla_model`, after the refinement mappings of Abadi and Lamport [[9]](#ref-refinement)), not proven.
- **Mutant theories.** Observation O1 ([section 8.1](#81-the-six-theories-read-under-the-role)).

## 9. The invariant ledger

### 9.1 How to read it

The ledger has one row per statement. Its columns are those of the delivered tab-separated file: *source file*, *statement name*, *kind*, *property test*, *generator* and *implementation leaf*. Below, the rows are grouped by source file, so the source file is the heading of each table.

**Kinds.** *theorem*, *lemma* and *example* are proved Rocq statements (an `Example` is proved like a theorem); *definition* is a Rocq definition that the implementation must match; *formal catalog id* is a constructor of an invariant or witness catalog; *Rocq mutant* is a constructor of a mutant catalog; *TLA+ invariant* and *TLA+ mutant* are the model's; *catalog row* is a row of the [RBA1 catalog](rba1-checkpoint-recovery-invariant-catalog-2026-09-02.md) or a family of the [two-level catalog](two-level-rspace-authority-invariant-catalog-2026-09-02.md); *design rule* is a rule of this note with no formal statement.

**Property tests.** A test is named `module::test`. The modules live in `rspace++/tests/persistence/` as `<module>.rs`, except the two benchmarks, which live in `rspace++/benches/`:

| Module | Kind | Leaf |
|---|---|---|
| `rba1_codec_properties` | property tests | 1 |
| `rba1_stream_properties` | property tests | 2 |
| `rba1_warm_start_bench` | benchmark | 3 |
| `rba1_inventory_properties` | property tests and a schedule test | 4 |
| `rba1_writer_properties` | property tests | 5 |
| `rba1_recovery_properties` | property tests | 6 |
| `rba1_adoption_properties` | property tests | 7 |
| `rba1_comparison_properties` | property tests and model-trace replay | 8 |
| `rba1_resource_bench` | benchmark | 9 |
| `rba1_registry` | registry tests | 10 |

A parenthesis after a test says how the row uses it: *(red control: ...)* names the fault the leaf injects, under which the test must fail for the stated reason; *(coverage: ...)* names the generated cases the test must count and require; *(restatement ...)* marks a statement that restates a definition, which the test checks on the implementation's constant or function.

**Generators.** Every generator is *dependent*: valid inputs are built from a generated store through the production code, and an invalid input changes exactly one typed fact of a valid one, as the RBA1 catalog's generator discipline requires.

| Generator | Produces | Written in leaf |
|---|---|---|
| `arb_two_level_authority` | a two-level data store with zero, one or several channels, loaded-empty endpoints, and empty, singleton, prefix-related and branching Bags (matrix items 1 to 3) | 1 |
| `arb_rba1_image` | the image of an `arb_two_level_authority` store, through the production writer | 1 |
| `arb_trailing_bytes` | a non-empty byte suffix | 1 |
| `arb_header_mutation` | one changed byte of the magic or the version | 1 |
| `arb_subject_mutation` | one typed mutation of a valid image or its validation subject: a truncation at any offset, an extension, a changed byte inside a frame, a changed count or varint, a non-canonical frame, a same-cardinality substitute (matrix item 8) | 1 |
| `arb_hostile_bytes` | arbitrary bytes, with and without the RBA1 header (matrix item 9) | 1 |
| `arb_barrier_authority` | a data store with at least one barrier-bearing entry | 1 |
| `arb_chunk_partition` | a partition of a byte string into chunks of arbitrary sizes, empty chunks included | 2 |
| `arb_sink_and_chunk_partition` | a chunk partition and a sink that accepts partial writes | 2 |
| `arb_deep_authority` | stores with deep channel paths and large Bags, for the resource and depth properties (matrix item 10) | 2 |
| `bench_states` | the benchmark state families of the measurement leaves | 3 |
| `arb_publication_trace` | a trace of block publications, maintenance publications with or without an image, and reclamations | 4 |
| `arb_reader_schedule` | interleavings of a stream reader with reclamation, explored by a model-checking scheduler | 4 |
| `arb_match_sequence` | produce and consume sequences with accepted and refused matches (matrix item 7) | 5 |
| `arb_migration_fault` | a first-image publication with a fault injected at each step | 5 |
| `arb_generation_candidate` | a predecessor and a successor generation with an old, torn or complete slot, an absent, exact or damaged image, receipts equal or with one field changed, and physical and semantic generations varied independently (matrix items 4 to 6) | 6 |
| `arb_crash_cutpoint` | a crash at every durable step of a publication | 6 |
| `arb_view_root_choice` | a view root: the current generation's state, an earlier block's state or a foreign root | 7 |
| `arb_adoption_candidate` | a generation snapshot whose acknowledgement, validation and state vary independently | 7 |
| `arb_channel_subset` | a subset of channels that an image covers | 7 |
| `arb_operation_sequence` | block sequences run twice, with and without the image | 8 |
| `model_action_sequence` | random walks of the TLA+ model's actions, replayed against the implementation | 8 |
| `none (a fixed check)` | no input: a check of constants or catalogs | 1 |

A generator is written in the first leaf that needs it and reused by later leaves; the leaves are numbered in their dependency order, so every row's generators exist when its leaf starts.

### 9.2 The ledger

<!-- ledger:begin (generated from one source with the TSV; do not edit by hand) -->

#### [`TwoLevelRSpaceCheckpointCodec.v`](../../../formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointCodec.v)

Source file: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointCodec.v`; 35 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `rba1_body_round_trip` | lemma | `rba1_codec_properties::encode_decode_round_trip_is_exact` | arb_rba1_image × arb_trailing_bytes | 1 rba1-codec |
| `rba1_prefix_round_trip` | theorem | `rba1_codec_properties::encode_decode_round_trip_is_exact` | arb_rba1_image × arb_trailing_bytes | 1 rba1-codec |
| `rba1_decode_encode_identity` | theorem | `rba1_codec_properties::encode_decode_round_trip_is_exact` | arb_rba1_image | 1 rba1-codec |
| `rba1_encoding_is_injective` | theorem | `rba1_codec_properties::encoding_is_injective` | arb_rba1_image × arb_rba1_image (independent pairs and one-frame neighbours) | 1 rba1-codec |
| `rba1_rejects_trailing_bytes` | theorem | `rba1_codec_properties::trailing_bytes_are_rejected` | arb_rba1_image × arb_trailing_bytes | 1 rba1-codec |
| `rba1_rejects_wrong_magic` | theorem | `rba1_codec_properties::wrong_magic_or_version_is_rejected` | arb_header_mutation | 1 rba1-codec |
| `rba1_rejects_wrong_version` | theorem | `rba1_codec_properties::wrong_magic_or_version_is_rejected` | arb_header_mutation | 1 rba1-codec |
| `rba1_frames_are_exact_pathmap_act_objects` | theorem | `rba1_codec_properties::frames_are_the_native_act_objects` | arb_two_level_authority | 1 rba1-codec |
| `rba1_direct_replay_uses_no_logical_projection` | theorem | `rba1_codec_properties::direct_replay_uses_no_logical_projection` | arb_two_level_authority | 1 rba1-codec |
| `checkpoint_preparation_rejects_every_barrier_bearing_authority` | theorem | `rba1_codec_properties::barrier_bearing_authority_is_refused` | arb_barrier_authority | 1 rba1-codec |
| `prepared_inner_frames_follow_exact_outer_endpoint_order` | theorem | `rba1_codec_properties::inner_frames_follow_outer_endpoint_order` | arb_two_level_authority | 1 rba1-codec |
| `prepared_channel_count_is_exact_outer_endpoint_count` | theorem | `rba1_codec_properties::channel_count_is_outer_endpoint_count` | arb_two_level_authority | 1 rba1-codec |
| `loaded_empty_is_distinct_from_unloaded_for_every_act_image` | theorem | `rba1_codec_properties::loaded_empty_differs_from_unloaded` | arb_two_level_authority (with a loaded-empty endpoint, and the same authority without it) | 1 rba1-codec |
| `loaded_empty_and_unloaded_have_distinct_rba1_bytes` | theorem | `rba1_codec_properties::loaded_empty_differs_from_unloaded` | arb_two_level_authority (with a loaded-empty endpoint, and the same authority without it) | 1 rba1-codec |
| `rba1_hash_preimage_is_domain_separated_from_epm1` | theorem | `rba1_codec_properties::hash_preimage_is_domain_separated` | arb_rba1_image | 1 rba1-codec |
| `rba1_codec_invariant_catalog_is_unique_and_exact` | theorem | `rba1_registry::formal_catalogs_have_one_owner_per_id` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `rba1_magic_and_version` | definition | `rba1_codec_properties::encoder_matches_the_formal_layout` | none (a fixed check) | 1 rba1-codec |
| `rba1_hash_domain` | definition | `rba1_codec_properties::encoder_matches_the_formal_layout` | none (a fixed check) | 1 rba1-codec |
| `encode_rba1` | definition | `rba1_codec_properties::encoder_matches_the_formal_layout` | arb_rba1_image | 1 rba1-codec |
| `decode_rba1` | definition | `rba1_codec_properties::encode_decode_round_trip_is_exact` | arb_rba1_image × arb_hostile_bytes | 1 rba1-codec |
| `prepare_rba1_checkpoint` | definition | `rba1_codec_properties::inner_frames_follow_outer_endpoint_order` | arb_two_level_authority × arb_barrier_authority | 1 rba1-codec |
| `rba1_checkpoint_hash_preimage` | definition | `rba1_codec_properties::hash_preimage_is_domain_separated` | arb_rba1_image | 1 rba1-codec |
| `RbaInvDecodeEncode` | formal catalog id | `rba1_codec_properties::encode_decode_round_trip_is_exact` | arb_rba1_image × arb_trailing_bytes | 1 rba1-codec |
| `RbaInvInjective` | formal catalog id | `rba1_codec_properties::encoding_is_injective` | arb_rba1_image × arb_rba1_image (independent pairs and one-frame neighbours) | 1 rba1-codec |
| `RbaInvTrailingRejected` | formal catalog id | `rba1_codec_properties::trailing_bytes_are_rejected` | arb_rba1_image × arb_trailing_bytes | 1 rba1-codec |
| `RbaInvMagicRejected` | formal catalog id | `rba1_codec_properties::wrong_magic_or_version_is_rejected` | arb_header_mutation | 1 rba1-codec |
| `RbaInvVersionRejected` | formal catalog id | `rba1_codec_properties::wrong_magic_or_version_is_rejected` | arb_header_mutation | 1 rba1-codec |
| `RbaInvDirectObjects` | formal catalog id | `rba1_codec_properties::frames_are_the_native_act_objects` | arb_two_level_authority | 1 rba1-codec |
| `RbaInvNoLogicalProjection` | formal catalog id | `rba1_codec_properties::direct_replay_uses_no_logical_projection` | arb_two_level_authority | 1 rba1-codec |
| `RbaInvBarrierRejected` | formal catalog id | `rba1_codec_properties::barrier_bearing_authority_is_refused` | arb_barrier_authority | 1 rba1-codec |
| `RbaInvInnerOuterOrder` | formal catalog id | `rba1_codec_properties::inner_frames_follow_outer_endpoint_order` | arb_two_level_authority | 1 rba1-codec |
| `RbaInvChannelCount` | formal catalog id | `rba1_codec_properties::channel_count_is_outer_endpoint_count` | arb_two_level_authority | 1 rba1-codec |
| `RbaInvLoadedEmptyDistinct` | formal catalog id | `rba1_codec_properties::loaded_empty_differs_from_unloaded` | arb_two_level_authority (with a loaded-empty endpoint, and the same authority without it) | 1 rba1-codec |
| `RbaInvLoadedEmptyBytesDistinct` | formal catalog id | `rba1_codec_properties::loaded_empty_differs_from_unloaded` | arb_two_level_authority (with a loaded-empty endpoint, and the same authority without it) | 1 rba1-codec |
| `RbaInvHashDomainSeparated` | formal catalog id | `rba1_codec_properties::hash_preimage_is_domain_separated` | arb_rba1_image | 1 rba1-codec |

#### [`TwoLevelRSpaceCheckpointCompatibility.v`](../../../formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointCompatibility.v)

Source file: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointCompatibility.v`; 29 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `first_cutover_keeps_rho_path_v1_authoritative` | theorem | `rba1_codec_properties::channel_paths_use_rho_path_v1` (restatement: the profile constant) | arb_two_level_authority | 1 rba1-codec |
| `rci2_is_not_authoritative_during_first_cutover` | theorem | `rba1_codec_properties::channel_paths_use_rho_path_v1` (restatement: the profile constant) | arb_two_level_authority | 1 rba1-codec |
| `physical_checkpoint_is_not_used_as_semantic_channel_identity` | theorem | `rba1_codec_properties::physical_identity_is_the_domain_separated_preimage` (restatement of two identity functions) | arb_rba1_image | 1 rba1-codec |
| `checkpointing_does_not_change_legacy_consensus_preimage` | theorem | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (restatement of an identity function) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `checkpointing_does_not_change_protobuf_egress` | theorem | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (restatement of an identity function) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `checkpointing_does_not_change_bincode_egress` | theorem | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (restatement of an identity function) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `every_repeated_true_validation_is_true` | lemma | `rba1_codec_properties::valid_acts_validate` | arb_rba1_image | 1 rba1-codec |
| `successor_is_never_equal_to_predecessor` | lemma | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `invalid_outer_act_exposes_no_recovered_authority` | theorem | `rba1_codec_properties::invalid_outer_or_inner_act_is_rejected` | arb_subject_mutation (outer ACT mutations) | 1 rba1-codec |
| `any_invalid_inner_act_exposes_no_recovered_authority` | theorem | `rba1_codec_properties::invalid_outer_or_inner_act_is_rejected` | arb_subject_mutation (inner ACT mutations at every position) | 1 rba1-codec |
| `mismatched_validation_count_exposes_no_recovered_authority` | theorem | `rba1_codec_properties::validation_count_mismatch_is_rejected` | arb_subject_mutation (count and frame-number mutations) | 1 rba1-codec |
| `rejected_migration_is_strongly_atomic` | theorem | `rba1_writer_properties::failed_migration_leaves_the_generation_unchanged` | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `accepted_migration_publishes_one_decodable_rba1_authority` | theorem | `rba1_writer_properties::accepted_migration_publishes_exactly_one_decodable_image` | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `current_rba1_has_precedence_over_legacy_fallback` | theorem | `rba1_inventory_properties::rba1_magic_dispatches_before_dag_domains` | arb_rba1_image × arb_hostile_bytes | 4 rba1-generation-inventory-object |
| `rba1_compatibility_invariant_catalog_is_unique_and_exact` | theorem | `rba1_registry::formal_catalogs_have_one_owner_per_id` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `complete_rba1_formal_registry_has_exactly_forty_obligations` | theorem | `rba1_registry::formal_catalogs_have_one_owner_per_id` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `RbaCompatInvRhoPathAuthoritative` | formal catalog id | `rba1_codec_properties::channel_paths_use_rho_path_v1` (restatement: the profile constant) | arb_two_level_authority | 1 rba1-codec |
| `RbaCompatInvRci2ShadowOnly` | formal catalog id | `rba1_codec_properties::channel_paths_use_rho_path_v1` (restatement: the profile constant) | arb_two_level_authority | 1 rba1-codec |
| `RbaCompatInvPhysicalNotSemanticIdentity` | formal catalog id | `rba1_codec_properties::physical_identity_is_the_domain_separated_preimage` (restatement of two identity functions) | arb_rba1_image | 1 rba1-codec |
| `RbaCompatInvLegacyHashUnchanged` | formal catalog id | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `RbaCompatInvProtobufUnchanged` | formal catalog id | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `RbaCompatInvBincodeUnchanged` | formal catalog id | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `RbaCompatInvInvalidOuterRejected` | formal catalog id | `rba1_codec_properties::invalid_outer_or_inner_act_is_rejected` | arb_subject_mutation (outer ACT mutations) | 1 rba1-codec |
| `RbaCompatInvInvalidInnerRejected` | formal catalog id | `rba1_codec_properties::invalid_outer_or_inner_act_is_rejected` | arb_subject_mutation (inner ACT mutations at every position) | 1 rba1-codec |
| `RbaCompatInvCountMismatchRejected` | formal catalog id | `rba1_codec_properties::validation_count_mismatch_is_rejected` | arb_subject_mutation (count and frame-number mutations) | 1 rba1-codec |
| `RbaCompatInvMigrationFailureAtomic` | formal catalog id | `rba1_writer_properties::failed_migration_leaves_the_generation_unchanged` | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `RbaCompatInvMigrationOnePublication` | formal catalog id | `rba1_writer_properties::accepted_migration_publishes_exactly_one_decodable_image` | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `RbaCompatInvMigrationDecodable` | formal catalog id | `rba1_writer_properties::accepted_migration_publishes_exactly_one_decodable_image` | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `RbaCompatInvCurrentFormatPrecedence` | formal catalog id | `rba1_recovery_properties::exact_current_image_preempts_every_fallback` | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |

#### [`TwoLevelRSpaceCheckpointStreaming.v`](../../../formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointStreaming.v)

Source file: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointStreaming.v`; 32 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `concat_map_encode_frame` | lemma | `rba1_stream_properties::chunks_concatenate_to_the_contiguous_encoding` | arb_rba1_image | 2 rba1-streaming-writer-and-reader |
| `rba1_stream_chunks_concatenate_to_exact_checkpoint` | theorem | `rba1_stream_properties::chunks_concatenate_to_the_contiguous_encoding` | arb_rba1_image | 2 rba1-streaming-writer-and-reader |
| `rba1_chunked_decode_refines_contiguous_decode` | theorem | `rba1_stream_properties::chunked_reader_equals_contiguous_decoder` | arb_rba1_image × arb_chunk_partition | 2 rba1-streaming-writer-and-reader |
| `rba1_chunk_writer_refines_contiguous_sink` | theorem | `rba1_stream_properties::chunked_writer_equals_contiguous_sink` | arb_rba1_image × arb_sink_and_chunk_partition | 2 rba1-streaming-writer-and-reader |
| `rba1_hash_chunks_concatenate_to_exact_domain_preimage` | theorem | `rba1_stream_properties::hash_chunks_concatenate_to_the_domain_preimage` | arb_rba1_image | 2 rba1-streaming-writer-and-reader |
| `rba1_streamed_hash_refines_contiguous_preimage` | theorem | `rba1_stream_properties::streamed_digest_equals_contiguous_digest` | arb_rba1_image × arb_chunk_partition | 2 rba1-streaming-writer-and-reader |
| `streaming_eliminates_the_whole_rspace_buffer` | theorem | `rba1_stream_properties::writer_never_buffers_the_whole_image` (restatement of a constant field; the test instruments the allocator) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `current_peak_materialization_is_exactly_one_largest_act_object` | theorem | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` (restatement of a field; the test measures the peak) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `every_object_is_bounded_by_maximum_length` | lemma | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `every_outer_or_inner_act_fits_the_modeled_peak` | theorem | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `inner_frame_count_is_exact` | theorem | `rba1_stream_properties::inner_frame_count_equals_channel_count` | arb_two_level_authority | 2 rba1-streaming-writer-and-reader |
| `loaded_empty_stream_contains_one_inner_frame` | theorem | `rba1_stream_properties::loaded_empty_channel_streams_one_frame` | arb_two_level_authority (with loaded-empty endpoints) | 2 rba1-streaming-writer-and-reader |
| `unloaded_stream_contains_no_inner_frame` | theorem | `rba1_stream_properties::unloaded_channel_streams_no_frame` | arb_two_level_authority | 2 rba1-streaming-writer-and-reader |
| `truncated_inner_length_frame_is_rejected` | theorem | `rba1_stream_properties::every_truncation_is_rejected` | arb_rba1_image × every truncation offset | 2 rba1-streaming-writer-and-reader |
| `streaming_writer_has_constant_native_control` | theorem | `rba1_stream_properties::writer_control_state_is_constant` (restatement of a constant function; the test measures the stack) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `streaming_writer_has_no_configured_traversal_depth_limit` | theorem | `rba1_stream_properties::writer_accepts_every_depth` | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `rba1_streaming_invariant_catalog_is_unique_and_exact` | theorem | `rba1_registry::formal_catalogs_have_one_owner_per_id` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `rba1_stream_chunks` | definition | `rba1_stream_properties::chunks_concatenate_to_the_contiguous_encoding` | arb_rba1_image | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvConcatExact` | formal catalog id | `rba1_stream_properties::chunks_concatenate_to_the_contiguous_encoding` | arb_rba1_image | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvDecodeRefinement` | formal catalog id | `rba1_stream_properties::chunked_reader_equals_contiguous_decoder` | arb_rba1_image × arb_chunk_partition | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvSinkRefinement` | formal catalog id | `rba1_stream_properties::chunked_writer_equals_contiguous_sink` | arb_rba1_image × arb_sink_and_chunk_partition | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvHashConcat` | formal catalog id | `rba1_stream_properties::hash_chunks_concatenate_to_the_domain_preimage` | arb_rba1_image | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvHashRefinement` | formal catalog id | `rba1_stream_properties::streamed_digest_equals_contiguous_digest` | arb_rba1_image × arb_chunk_partition | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvNoWholeBuffer` | formal catalog id | `rba1_stream_properties::writer_never_buffers_the_whole_image` | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvPeakOneAct` | formal catalog id | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvEveryActFitsPeak` | formal catalog id | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvFrameCount` | formal catalog id | `rba1_stream_properties::inner_frame_count_equals_channel_count` | arb_two_level_authority | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvLoadedEmptyFrame` | formal catalog id | `rba1_stream_properties::loaded_empty_channel_streams_one_frame` | arb_two_level_authority (with loaded-empty endpoints) | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvUnloadedNoFrame` | formal catalog id | `rba1_stream_properties::unloaded_channel_streams_no_frame` | arb_two_level_authority | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvTruncationRejected` | formal catalog id | `rba1_stream_properties::every_truncation_is_rejected` | arb_rba1_image × every truncation offset | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvConstantControl` | formal catalog id | `rba1_stream_properties::writer_control_state_is_constant` | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `RbaStreamInvNoDepthLimit` | formal catalog id | `rba1_stream_properties::writer_accepts_every_depth` | arb_deep_authority | 2 rba1-streaming-writer-and-reader |

#### [`TwoLevelRSpaceCheckpointMutants.v`](../../../formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointMutants.v)

Source file: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointMutants.v`; 43 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `every_rba1_mutant_has_a_causal_witness` | theorem | `rba1_registry::every_mutant_has_a_red_control` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `rba1_mutant_catalog_is_unique_complete_and_exact` | theorem | `rba1_registry::every_mutant_has_a_red_control` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `every_rba1_obligation_has_exactly_one_mutant_class` | theorem | `rba1_registry::every_mutant_has_a_red_control` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `MutDecodeDropsInnerFrame` | Rocq mutant | `rba1_codec_properties::encode_decode_round_trip_is_exact` (red control: the decoder drops the last inner frame) | arb_rba1_image | 1 rba1-codec |
| `MutEncodeCollision` | Rocq mutant | `rba1_codec_properties::encoding_is_injective` (red control: the encoder writes inner frames without their length prefixes, so two splits of the same bytes collide) | arb_rba1_image × arb_rba1_image (independent pairs and one-frame neighbours) | 1 rba1-codec |
| `MutTrailingBytesAccepted` | Rocq mutant | `rba1_codec_properties::trailing_bytes_are_rejected` (red control: the decoder ignores trailing bytes) | arb_rba1_image × arb_trailing_bytes | 1 rba1-codec |
| `MutWrongMagicAccepted` | Rocq mutant | `rba1_codec_properties::wrong_magic_or_version_is_rejected` (red control: the magic check is removed) | arb_header_mutation | 1 rba1-codec |
| `MutWrongVersionAccepted` | Rocq mutant | `rba1_codec_properties::wrong_magic_or_version_is_rejected` (red control: the version check is removed) | arb_header_mutation | 1 rba1-codec |
| `MutActObjectsFlattened` | Rocq mutant | `rba1_codec_properties::frames_are_the_native_act_objects` (red control: the writer joins the ACTs into one frame) | arb_two_level_authority | 1 rba1-codec |
| `MutLogicalParProjectionInserted` | Rocq mutant | `rba1_codec_properties::direct_replay_uses_no_logical_projection` (red control: the writer decodes every datum to a Par and re-encodes it; the test counts Par decodes and requires none) | arb_two_level_authority | 1 rba1-codec |
| `MutBarrierAccepted` | Rocq mutant | `rba1_codec_properties::barrier_bearing_authority_is_refused` (red control: the barrier check is removed) | arb_barrier_authority | 1 rba1-codec |
| `MutInnerOrderReversed` | Rocq mutant | `rba1_codec_properties::inner_frames_follow_outer_endpoint_order` (red control: inner frames in reverse order) | arb_two_level_authority | 1 rba1-codec |
| `MutChannelCountOffByOne` | Rocq mutant | `rba1_codec_properties::channel_count_is_outer_endpoint_count` (red control: the count is written plus one) | arb_two_level_authority | 1 rba1-codec |
| `MutLoadedEmptyConflated` | Rocq mutant | `rba1_codec_properties::loaded_empty_differs_from_unloaded` (red control: the writer skips empty Bags) | arb_two_level_authority (with a loaded-empty endpoint, and the same authority without it) | 1 rba1-codec |
| `MutLoadedEmptyBytesConflated` | Rocq mutant | `rba1_codec_properties::loaded_empty_differs_from_unloaded` (red control: the encoder drops empty inner frames) | arb_two_level_authority (with a loaded-empty endpoint, and the same authority without it) | 1 rba1-codec |
| `MutHashDomainReusesEpm1` | Rocq mutant | `rba1_codec_properties::hash_preimage_is_domain_separated` (red control: the hash domain is the EPM1 magic) | arb_rba1_image | 1 rba1-codec |
| `MutChunkConcatenationReordered` | Rocq mutant | `rba1_stream_properties::chunks_concatenate_to_the_contiguous_encoding` (red control: the count is emitted before the outer frame) | arb_rba1_image | 2 rba1-streaming-writer-and-reader |
| `MutChunkDecodeDiffers` | Rocq mutant | `rba1_stream_properties::chunked_reader_equals_contiguous_decoder` (red control: the reader resets its state at a chunk boundary) | arb_rba1_image × arb_chunk_partition | 2 rba1-streaming-writer-and-reader |
| `MutChunkSinkDiffers` | Rocq mutant | `rba1_stream_properties::chunked_writer_equals_contiguous_sink` (red control: the sink drops the last chunk) | arb_rba1_image × arb_sink_and_chunk_partition | 2 rba1-streaming-writer-and-reader |
| `MutHashChunkConcatenationReordered` | Rocq mutant | `rba1_stream_properties::hash_chunks_concatenate_to_the_domain_preimage` (red control: the domain is hashed after the bytes) | arb_rba1_image | 2 rba1-streaming-writer-and-reader |
| `MutStreamedHashDiffers` | Rocq mutant | `rba1_stream_properties::streamed_digest_equals_contiguous_digest` (red control: the hasher restarts at every chunk) | arb_rba1_image × arb_chunk_partition | 2 rba1-streaming-writer-and-reader |
| `MutWholeRspaceBuffered` | Rocq mutant | `rba1_stream_properties::writer_never_buffers_the_whole_image` (red control: the writer collects the image in one buffer) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `MutAllActsBufferedAtOnce` | Rocq mutant | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` (red control: every inner ACT is serialized before the first write) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `MutPeakUnderstatesAct` | Rocq mutant | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` (red control: the meter counts frame headers only) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `MutInnerFrameCountWrong` | Rocq mutant | `rba1_stream_properties::inner_frame_count_equals_channel_count` (red control: one extra empty frame) | arb_two_level_authority | 2 rba1-streaming-writer-and-reader |
| `MutLoadedEmptyFrameMissing` | Rocq mutant | `rba1_stream_properties::loaded_empty_channel_streams_one_frame` (red control: empty frames are skipped) | arb_two_level_authority (with loaded-empty endpoints) | 2 rba1-streaming-writer-and-reader |
| `MutUnloadedFrameInvented` | Rocq mutant | `rba1_stream_properties::unloaded_channel_streams_no_frame` (red control: a frame for an absent channel) | arb_two_level_authority | 2 rba1-streaming-writer-and-reader |
| `MutTruncatedFrameAccepted` | Rocq mutant | `rba1_stream_properties::every_truncation_is_rejected` (red control: a short final frame is accepted) | arb_rba1_image × every truncation offset | 2 rba1-streaming-writer-and-reader |
| `MutWriterControlGrows` | Rocq mutant | `rba1_stream_properties::writer_control_state_is_constant` (red control: a recursive traversal) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `MutWriterDepthCapIntroduced` | Rocq mutant | `rba1_stream_properties::writer_accepts_every_depth` (red control: a traversal depth limit) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `MutRci2MadeAuthoritative` | Rocq mutant | `rba1_codec_properties::channel_paths_use_rho_path_v1` (red control: outer keys in the RCI2 encoding) | arb_two_level_authority | 1 rba1-codec |
| `MutRci2LeavesShadowMode` | Rocq mutant | `rba1_codec_properties::channel_paths_use_rho_path_v1` (red control: the profile constant is flipped) | arb_two_level_authority | 1 rba1-codec |
| `MutCheckpointHashBecomesChannelIdentity` | Rocq mutant | `rba1_codec_properties::physical_identity_is_the_domain_separated_preimage` (red control: a channel lookup keyed by the image digest) | arb_rba1_image | 1 rba1-codec |
| `MutLegacyHashChanged` | Rocq mutant | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (red control: the state root hashes the image digest) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `MutProtobufEgressChanged` | Rocq mutant | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (red control: protobuf egress carries the image digest) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `MutBincodeEgressChanged` | Rocq mutant | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (red control: bincode egress carries the image digest) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `MutInvalidOuterPublished` | Rocq mutant | `rba1_codec_properties::invalid_outer_or_inner_act_is_rejected` (red control: outer ACT validation is skipped) | arb_subject_mutation (outer ACT mutations) | 1 rba1-codec |
| `MutInvalidInnerPublished` | Rocq mutant | `rba1_codec_properties::invalid_outer_or_inner_act_is_rejected` (red control: inner ACT validation is skipped) | arb_subject_mutation (inner ACT mutations at every position) | 1 rba1-codec |
| `MutCountMismatchPublished` | Rocq mutant | `rba1_codec_properties::validation_count_mismatch_is_rejected` (red control: the count check is skipped) | arb_subject_mutation (count and frame-number mutations) | 1 rba1-codec |
| `MutMigrationFailureOverwritesLegacy` | Rocq mutant | `rba1_writer_properties::failed_migration_leaves_the_generation_unchanged` (red control: a partial object stays in the inventory) | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `MutMigrationPublishesTwice` | Rocq mutant | `rba1_writer_properties::accepted_migration_publishes_exactly_one_decodable_image` (red control: the image is written twice) | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `MutMigrationPublishesUndecodableBytes` | Rocq mutant | `rba1_writer_properties::accepted_migration_publishes_exactly_one_decodable_image` (red control: publication before validation) | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `MutLegacyFallbackPreemptsRba1` | Rocq mutant | `rba1_recovery_properties::exact_current_image_preempts_every_fallback` (red control: the DAG fallback is consulted first) | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |

#### [`TwoLevelRSpaceCheckpointRecovery.v`](../../../formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRecovery.v)

Source file: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRecovery.v`; 30 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `canonical_checkpoint_validation_recovers_exact_image` | theorem | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_rba1_image | 6 rba1-restart-and-corruption-recovery |
| `exact_recovery_is_sound` | theorem | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `exact_validation_evidence_is_complete` | theorem | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `canonical_exact_recovery_recovers_exact_image` | theorem | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_rba1_image | 6 rba1-restart-and-corruption-recovery |
| `checkpoint_binding_eqb_reflects_exact_receipt` | theorem | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate (receipt pairs equal or with one field changed) | 6 rba1-restart-and-corruption-recovery |
| `old_or_torn_slot_recovers_exact_predecessor` | theorem | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `complete_restart_grade_candidate_recovers_exact_successor` | theorem | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `complete_non_restart_grade_candidate_exposes_no_new_authority` | theorem | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `wrong_successor_generation_is_rejected` | theorem | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `receipt_mismatch_is_rejected` | theorem | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate (receipt pairs equal or with one field changed) | 6 rba1-restart-and-corruption-recovery |
| `invalid_rba1_is_rejected_without_partial_authority` | theorem | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `selected_new_implies_complete_valid_exactly_bound_successor` | theorem | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `loaded_empty_rba1_survives_restart_exactly` | theorem | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` | arb_two_level_authority (with loaded-empty endpoints) × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `accepted_migration_can_become_restart_authority_only_after_validation` | theorem | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` | arb_migration_fault × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `constructed_rba1_object_is_exactly_inventory_bound` | theorem | `rba1_inventory_properties::rba1_object_inventory_binding_is_exact` | arb_rba1_image | 4 rba1-generation-inventory-object |
| `rba1_store_refinement_uses_exact_outer_and_inner_cursor_order` | theorem | `rba1_writer_properties::written_image_equals_the_encoding_of_the_kept_state` | arb_two_level_authority | 5 rba1-generation-writer-and-migration |
| `accepted_match_binds_artifact_to_exact_successor_state_generation` | theorem | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `refused_match_cannot_publish_successor_semantic_state` | theorem | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `runtime_new_authority_requires_acknowledged_exact_readmission` | theorem | `rba1_recovery_properties::rba1_authority_is_unobservable_before_exact_readmission` | arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `rba1_object_construction_and_inventory_binding_are_inhabited` | example | `rba1_inventory_properties::rba1_object_inventory_binding_is_exact` | arb_rba1_image | 4 rba1-generation-inventory-object |
| `acknowledged_exact_rba1_readmission_is_reachable_and_inhabited` | example | `rba1_recovery_properties::rba1_authority_is_unobservable_before_exact_readmission` | arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `invalid_current_rba1_never_falls_through_to_legacy` | theorem | `rba1_recovery_properties::damaged_image_fails_closed_and_is_never_reinterpreted` | arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `canonical_current_rba1_preempts_every_legacy_decoder` | theorem | `rba1_recovery_properties::exact_current_image_preempts_every_fallback` | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `rba1_recovery_invariant_catalog_is_duplicate_free_and_exact` | theorem | `rba1_registry::formal_catalogs_have_one_owner_per_id` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `RecoveryInvExactValidationSubject` | formal catalog id | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `RecoveryInvObjectInventoryBinding` | formal catalog id | `rba1_inventory_properties::rba1_object_inventory_binding_is_exact` | arb_rba1_image | 4 rba1-generation-inventory-object |
| `RecoveryInvSeparatedGenerationBinding` | formal catalog id | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `RecoveryInvMatchSuccessorGeneration` | formal catalog id | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `RecoveryInvNoPartialAuthority` | formal catalog id | `rba1_recovery_properties::rba1_authority_is_unobservable_before_exact_readmission` | arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `RecoveryInvRestartAndLoadedEmptyExact` | formal catalog id | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |

#### [`TwoLevelRSpaceCheckpointRecoveryMutants.v`](../../../formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRecoveryMutants.v)

Source file: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRecoveryMutants.v`; 10 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `exact_subject_validation_kills_same_cardinality_substitution` | example | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` (red control: validate a same-cardinality substitute) | arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `exact_inventory_binding_kills_detached_object` | example | `rba1_inventory_properties::rba1_object_inventory_binding_is_exact` (red control: detach the object from the inventory) | arb_rba1_image | 4 rba1-generation-inventory-object |
| `semantic_successor_kills_pre_match_state_generation_substitution` | example | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (red control: bind the pre-match state generation) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `restart_exactness_kills_loaded_empty_erasure` | example | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (red control: erase a loaded-empty endpoint) | arb_two_level_authority (with loaded-empty endpoints) × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `every_recovery_seam_mutant_has_a_causal_witness` | theorem | `rba1_registry::every_mutant_has_a_red_control` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `recovery_seam_mutant_catalog_is_unique_complete_and_exact` | theorem | `rba1_registry::every_mutant_has_a_red_control` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `MutValidationSubjectSubstitution` | Rocq mutant | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` (red control: validate a same-cardinality substitute) | arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `MutObjectDetachedFromInventory` | Rocq mutant | `rba1_inventory_properties::rba1_object_inventory_binding_is_exact` (red control: detach the object from the inventory) | arb_rba1_image | 4 rba1-generation-inventory-object |
| `MutPostMatchUsesPreMatchStateGeneration` | Rocq mutant | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (red control: bind the pre-match state generation) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `MutRestartErasesLoadedEmptyEndpoint` | Rocq mutant | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (red control: erase a loaded-empty endpoint) | arb_two_level_authority (with loaded-empty endpoints) × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |

#### [`TwoLevelRSpaceCheckpointRole.v`](../../../formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRole.v)

Source file: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRole.v`; 41 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `dag_domains_are_eighteen_distinct_sixteen_byte_strings` | theorem | `rba1_inventory_properties::rba1_object_kind_is_domain_separated_from_every_dag_domain` | none (a fixed check) | 4 rba1-generation-inventory-object |
| `every_dag_domain_begins_with_rs` | lemma | `rba1_inventory_properties::rba1_object_kind_is_domain_separated_from_every_dag_domain` | none (a fixed check) | 4 rba1-generation-inventory-object |
| `rba1_bytes_never_begin_with_a_dag_domain` | theorem | `rba1_inventory_properties::rba1_object_kind_is_domain_separated_from_every_dag_domain` | arb_rba1_image × arb_hostile_bytes | 4 rba1-generation-inventory-object |
| `rba1_hash_preimages_never_begin_with_a_dag_domain` | theorem | `rba1_inventory_properties::rba1_object_kind_is_domain_separated_from_every_dag_domain` | arb_rba1_image | 4 rba1-generation-inventory-object |
| `absent_rba1_keeps_the_dag_selection` | theorem | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `restart_grade_rba1_keeps_the_dag_selection` | theorem | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `old_or_torn_slot_selects_the_predecessor_with_or_without_rba1` | theorem | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `damaged_present_rba1_rejects_a_complete_successor` | theorem | `rba1_recovery_properties::damaged_image_fails_closed_and_is_never_reinterpreted` | arb_generation_candidate × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `accelerated_selection_refines_the_dag_selection` | theorem | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `selected_accelerated_successor_exposes_its_exact_rba1_image` | theorem | `rba1_recovery_properties::selected_successor_exposes_its_exact_image` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `consensus_identity_ignores_the_rba1_object_and_the_inventory` | theorem | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (restatement of the design rule R7) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `adopted_view_reads_equal_dag_reads` | theorem | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `adoption_requires_the_exact_state_acknowledgement_and_validation` | theorem | `rba1_adoption_properties::adoption_requires_exact_state_acknowledgement_and_validation` | arb_adoption_candidate | 7 rba1-view-adoption |
| `adopted_loaded_empty_channel_stays_loaded_and_empty` | theorem | `rba1_adoption_properties::adopted_loaded_empty_channel_stays_loaded_and_empty` | arb_view_root_choice × arb_two_level_authority (with loaded-empty endpoints) | 7 rba1-view-adoption |
| `physical_index_adoption_is_refuted` | example | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` (red control: adoption keyed by the physical index generation) | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `working_set_image_refines_its_state` | theorem | `rba1_adoption_properties::partial_image_reads_fall_back_to_the_dag` | arb_view_root_choice × arb_channel_subset | 7 rba1-view-adoption |
| `whole_state_image_refines_its_state` | theorem | `rba1_writer_properties::written_image_equals_the_encoding_of_the_kept_state` | arb_two_level_authority | 5 rba1-generation-writer-and-migration |
| `block_publications_write_no_rba1_byte` | theorem | `rba1_writer_properties::block_publications_write_no_rba1_byte` (restatement of a definition) | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `trace_rba1_bytes_are_bounded_by_maintenance` | theorem | `rba1_writer_properties::rba1_bytes_are_bounded_by_maintenance_publications` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `appended_blocks_write_no_rba1_byte` | theorem | `rba1_writer_properties::block_publications_write_no_rba1_byte` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `envelope_per_block_cost_grows_with_every_block` | theorem | `rba1_resource_bench::history_cost_does_not_grow_with_blocks` | bench_states | 9 rba1-resource-measurements |
| `superseded_image_count_is_bounded` | lemma | `rba1_writer_properties::live_images_never_exceed_live_generations` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `live_rba1_images_never_exceed_live_generations` | theorem | `rba1_writer_properties::live_images_never_exceed_live_generations` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `block_publications_leave_live_generations_unchanged` | theorem | `rba1_writer_properties::block_publications_write_no_rba1_byte` (restatement of a definition) | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `rba1_role_invariant_catalog_is_unique_and_exact` | theorem | `rba1_registry::formal_catalogs_have_one_owner_per_id` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `dag_domains` | definition | `rba1_inventory_properties::rba1_object_kind_is_domain_separated_from_every_dag_domain` | none (a fixed check) | 4 rba1-generation-inventory-object |
| `accelerated_restart_grade` | definition | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `adoption_is_allowed` | definition | `rba1_adoption_properties::adoption_requires_exact_state_acknowledgement_and_validation` | arb_adoption_candidate | 7 rba1-view-adoption |
| `view_read` | definition | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `rba1_bytes_written` | definition | `rba1_writer_properties::block_publications_write_no_rba1_byte` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `RoleInvDomainSeparation` | formal catalog id | `rba1_inventory_properties::rba1_object_kind_is_domain_separated_from_every_dag_domain` | arb_rba1_image × arb_hostile_bytes | 4 rba1-generation-inventory-object |
| `RoleInvAbsentOrValidRba1KeepsDagSelection` | formal catalog id | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `RoleInvDamagedRba1FailsClosed` | formal catalog id | `rba1_recovery_properties::damaged_image_fails_closed_and_is_never_reinterpreted` | arb_generation_candidate × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `RoleInvSelectedSuccessorExposesExactImage` | formal catalog id | `rba1_recovery_properties::selected_successor_exposes_its_exact_image` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `RoleInvConsensusIdentityReadsManifestOnly` | formal catalog id | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `RoleInvAdoptedReadsEqualDagReads` | formal catalog id | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `RoleInvAdoptionIsExact` | formal catalog id | `rba1_adoption_properties::adoption_requires_exact_state_acknowledgement_and_validation` | arb_adoption_candidate | 7 rba1-view-adoption |
| `RoleInvLoadedEmptyStaysLoaded` | formal catalog id | `rba1_adoption_properties::adopted_loaded_empty_channel_stays_loaded_and_empty` | arb_view_root_choice × arb_two_level_authority (with loaded-empty endpoints) | 7 rba1-view-adoption |
| `RoleInvWriterRefinesState` | formal catalog id | `rba1_writer_properties::written_image_equals_the_encoding_of_the_kept_state` | arb_two_level_authority | 5 rba1-generation-writer-and-migration |
| `RoleInvNoImagePerBlock` | formal catalog id | `rba1_writer_properties::block_publications_write_no_rba1_byte` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `RoleInvLiveImagesWithinLiveGenerations` | formal catalog id | `rba1_writer_properties::live_images_never_exceed_live_generations` | arb_publication_trace | 5 rba1-generation-writer-and-migration |

#### [`TwoLevelRSpaceCheckpointRoleWitnesses.v`](../../../formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRoleWitnesses.v)

Source file: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRoleWitnesses.v`; 73 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `witness_encoding_injectivity_antecedent` | example | `rba1_codec_properties::encoding_is_injective` (coverage: generated pairs with equal encodings) | arb_rba1_image × arb_rba1_image (independent pairs and one-frame neighbours) | 1 rba1-codec |
| `witness_trailing_bytes_antecedent` | example | `rba1_codec_properties::trailing_bytes_are_rejected` (coverage: non-empty trailing bytes) | arb_rba1_image × arb_trailing_bytes | 1 rba1-codec |
| `witness_direct_replay_both_sides` | example | `rba1_codec_properties::direct_replay_uses_no_logical_projection` (coverage: a replay and a non-replay) | arb_two_level_authority | 1 rba1-codec |
| `witness_barrier_antecedent` | example | `rba1_codec_properties::barrier_bearing_authority_is_refused` (coverage: at least one barrier) | arb_barrier_authority | 1 rba1-codec |
| `witness_prepared_checkpoint_antecedents` | example | `rba1_codec_properties::inner_frames_follow_outer_endpoint_order` (coverage: a prepared image with loaded-empty and non-empty channels) | arb_two_level_authority | 1 rba1-codec |
| `witness_migration_antecedents` | example | `rba1_writer_properties::accepted_migration_publishes_exactly_one_decodable_image` (coverage: both derivation outcomes) | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `witness_maximum_length_antecedent` | example | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` (coverage: every ACT object measured) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `witness_exact_recovery_antecedents` | example | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` (coverage: exact recoveries) | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `witness_receipt_reflection_both_sides` | example | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` (coverage: equal and unequal receipts) | arb_generation_candidate (receipt pairs equal or with one field changed) | 6 rba1-restart-and-corruption-recovery |
| `witness_predecessor_antecedents` | example | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage: old and torn slots) | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `witness_restart_grade_successor_antecedents` | example | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage: complete exact successors) | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `witness_non_restart_grade_antecedents` | example | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage: complete damaged successors) | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `witness_receipt_mismatch_antecedents` | example | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` (coverage: receipt mismatches) | arb_generation_candidate (receipt pairs equal or with one field changed) | 6 rba1-restart-and-corruption-recovery |
| `witness_invalid_rba1_antecedents` | example | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` (coverage: undecodable objects) | arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `witness_loaded_empty_restart_antecedents` | example | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage: loaded-empty restarts) | arb_two_level_authority (with loaded-empty endpoints) × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `witness_migrated_restart_antecedents` | example | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage: migrated generations) | arb_migration_fault × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `witness_inventory_binding_antecedent` | example | `rba1_inventory_properties::rba1_object_inventory_binding_is_exact` (coverage: bound objects) | arb_rba1_image | 4 rba1-generation-inventory-object |
| `witness_store_refinement_antecedent` | example | `rba1_writer_properties::written_image_equals_the_encoding_of_the_kept_state` (coverage: refining images) | arb_two_level_authority | 5 rba1-generation-writer-and-migration |
| `witness_runtime_readmission_antecedents` | example | `rba1_recovery_properties::rba1_authority_is_unobservable_before_exact_readmission` (coverage: acknowledged readmissions) | arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `witness_legacy_fall_through_antecedents` | example | `rba1_recovery_properties::damaged_image_fails_closed_and_is_never_reinterpreted` (coverage: decodable but invalid images) | arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `witness_match_preparation_is_ready` | lemma | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (coverage: an accepted match that changes a channel) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `witness_removed_entries_are_canonical` | lemma | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (coverage: an accepted match that changes a channel) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `witness_channel_contents` | lemma | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (coverage: an accepted match that changes a channel) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `witness_changed_artifact_is_wal_bound` | lemma | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (coverage: an accepted match that changes a channel) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `witness_accepted_changing_match_antecedents` | theorem | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (coverage: an accepted match that changes a channel) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `witness_empty_match_preparation_is_ready` | lemma | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (coverage: an accepted match that changes nothing) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `witness_accepted_unchanged_match_antecedents` | theorem | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (coverage: an accepted match that changes nothing) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `witness_refused_match_hypotheses_are_each_needed` | example | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (coverage: each hypothesis set without one hypothesis) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `witness_accelerated_selection_antecedents` | example | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` (coverage: absent, exact, torn and damaged objects) | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `witness_consensus_identity_antecedent` | example | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (coverage: one manifest, different inventories and objects) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `witness_adoption_antecedents` | example | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` (coverage: sound adopted images, loaded-empty included) | arb_view_root_choice × arb_two_level_authority (with loaded-empty endpoints) | 7 rba1-view-adoption |
| `witness_history_cost_antecedents` | example | `rba1_writer_properties::rba1_bytes_are_bounded_by_maintenance_publications` (coverage: traces with blocks, maintenance and reclamation) | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `rba1_role_witness_catalog_is_unique_and_exact` | theorem | `rba1_registry::formal_catalogs_have_one_owner_per_id` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `WitnessCodecInjective` | formal catalog id | `rba1_codec_properties::encoding_is_injective` (coverage) | arb_rba1_image × arb_rba1_image (independent pairs and one-frame neighbours) | 1 rba1-codec |
| `WitnessCodecTrailing` | formal catalog id | `rba1_codec_properties::trailing_bytes_are_rejected` (coverage) | arb_rba1_image × arb_trailing_bytes | 1 rba1-codec |
| `WitnessCodecDirectReplay` | formal catalog id | `rba1_codec_properties::direct_replay_uses_no_logical_projection` (coverage) | arb_two_level_authority | 1 rba1-codec |
| `WitnessCodecBarrier` | formal catalog id | `rba1_codec_properties::barrier_bearing_authority_is_refused` (coverage) | arb_barrier_authority | 1 rba1-codec |
| `WitnessCodecInnerOrder` | formal catalog id | `rba1_codec_properties::inner_frames_follow_outer_endpoint_order` (coverage) | arb_two_level_authority | 1 rba1-codec |
| `WitnessCodecChannelCount` | formal catalog id | `rba1_codec_properties::channel_count_is_outer_endpoint_count` (coverage) | arb_two_level_authority | 1 rba1-codec |
| `WitnessCompatMigrationRejected` | formal catalog id | `rba1_writer_properties::failed_migration_leaves_the_generation_unchanged` (coverage) | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `WitnessCompatMigrationAccepted` | formal catalog id | `rba1_writer_properties::accepted_migration_publishes_exactly_one_decodable_image` (coverage) | arb_migration_fault | 5 rba1-generation-writer-and-migration |
| `WitnessStreamMaximumLength` | formal catalog id | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` (coverage) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `WitnessStreamPeak` | formal catalog id | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` (coverage) | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `WitnessRecoverySound` | formal catalog id | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` (coverage) | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryComplete` | formal catalog id | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` (coverage) | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryReceiptReflection` | formal catalog id | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` (coverage) | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryPredecessor` | formal catalog id | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage) | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryRestartGradeSuccessor` | formal catalog id | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage) | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryNonRestartGrade` | formal catalog id | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage) | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryWrongGeneration` | formal catalog id | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` (coverage) | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryReceiptMismatch` | formal catalog id | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` (coverage) | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryInvalidRba1` | formal catalog id | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` (coverage) | arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoverySelectedNew` | formal catalog id | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage) | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryLoadedEmpty` | formal catalog id | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage) | arb_two_level_authority (with loaded-empty endpoints) × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryMigratedRestart` | formal catalog id | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (coverage) | arb_migration_fault × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryInventoryBinding` | formal catalog id | `rba1_inventory_properties::rba1_object_inventory_binding_is_exact` (coverage) | arb_rba1_image | 4 rba1-generation-inventory-object |
| `WitnessRecoveryStoreRefinement` | formal catalog id | `rba1_writer_properties::written_image_equals_the_encoding_of_the_kept_state` (coverage) | arb_two_level_authority | 5 rba1-generation-writer-and-migration |
| `WitnessRecoveryAcceptedMatch` | formal catalog id | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (coverage) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `WitnessRecoveryRefusedMatch` | formal catalog id | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (coverage) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `WitnessRecoveryRuntimeReadmission` | formal catalog id | `rba1_recovery_properties::rba1_authority_is_unobservable_before_exact_readmission` (coverage) | arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `WitnessRecoveryLegacyFallThrough` | formal catalog id | `rba1_recovery_properties::damaged_image_fails_closed_and_is_never_reinterpreted` (coverage) | arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `WitnessRoleDomainSeparation` | formal catalog id | `rba1_inventory_properties::rba1_object_kind_is_domain_separated_from_every_dag_domain` (coverage) | arb_rba1_image × arb_hostile_bytes | 4 rba1-generation-inventory-object |
| `WitnessRoleAbsentRba1` | formal catalog id | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` (coverage) | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `WitnessRoleValidRba1` | formal catalog id | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` (coverage) | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `WitnessRolePredecessor` | formal catalog id | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` (coverage) | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `WitnessRoleDamagedRba1` | formal catalog id | `rba1_recovery_properties::damaged_image_fails_closed_and_is_never_reinterpreted` (coverage) | arb_generation_candidate × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `WitnessRoleSelectedSuccessor` | formal catalog id | `rba1_recovery_properties::selected_successor_exposes_its_exact_image` (coverage) | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `WitnessRoleConsensusIdentity` | formal catalog id | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (coverage) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `WitnessRoleAdoptedReads` | formal catalog id | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` (coverage) | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `WitnessRoleAdoptionExact` | formal catalog id | `rba1_adoption_properties::adoption_requires_exact_state_acknowledgement_and_validation` (coverage) | arb_adoption_candidate | 7 rba1-view-adoption |
| `WitnessRoleLoadedEmpty` | formal catalog id | `rba1_adoption_properties::adopted_loaded_empty_channel_stays_loaded_and_empty` (coverage) | arb_view_root_choice × arb_two_level_authority (with loaded-empty endpoints) | 7 rba1-view-adoption |
| `WitnessRoleTraceBound` | formal catalog id | `rba1_writer_properties::rba1_bytes_are_bounded_by_maintenance_publications` (coverage) | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `WitnessRoleAppendedBlocks` | formal catalog id | `rba1_writer_properties::block_publications_write_no_rba1_byte` (coverage) | arb_publication_trace | 5 rba1-generation-writer-and-migration |

#### [`RSpaceRba1Role.tla`](../../../formal/tlaplus/stack_safe_pda/RSpaceRba1Role.tla)

Source file: `formal/tlaplus/stack_safe_pda/RSpaceRba1Role.tla`; 22 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `TypeOK` | TLA+ invariant | `rba1_comparison_properties::implementation_traces_refine_the_tla_model` | model_action_sequence | 8 rba1-comparison-against-the-dag-backend |
| `ViewReadsEqualDagReads` | TLA+ invariant | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `AdoptedImageIsValid` | TLA+ invariant | `rba1_adoption_properties::adoption_requires_exact_state_acknowledgement_and_validation` | arb_adoption_candidate | 7 rba1-view-adoption |
| `AdoptedFromAcknowledgedGeneration` | TLA+ invariant | `rba1_adoption_properties::adoption_requires_exact_state_acknowledgement_and_validation` | arb_adoption_candidate | 7 rba1-view-adoption |
| `IdentityIsManifestOnly` | TLA+ invariant | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `Rba1WritesWithinGenerationPublications` | TLA+ invariant | `rba1_writer_properties::block_publications_write_no_rba1_byte` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `ReadersReadLiveGenerations` | TLA+ invariant | `rba1_inventory_properties::rba1_reader_holds_the_generation_lease` | arb_reader_schedule | 4 rba1-generation-inventory-object |
| `NeverAdmitsDamagedGeneration` | TLA+ invariant | `rba1_recovery_properties::damaged_image_fails_closed_and_is_never_reinterpreted` | arb_generation_candidate × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `ImagesMatchTheirGeneration` | TLA+ invariant | `rba1_writer_properties::every_image_images_its_own_generation_state` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `AtMostOneImagePerGeneration` | TLA+ invariant | `rba1_inventory_properties::at_most_one_rba1_object_per_inventory` | arb_rba1_image × arb_publication_trace | 4 rba1-generation-inventory-object |
| `ImagesBelongToUsedGenerations` | TLA+ invariant | `rba1_inventory_properties::rba1_object_is_reclaimed_with_its_generation` | arb_publication_trace × arb_reader_schedule | 4 rba1-generation-inventory-object |
| `CurrentGenerationExists` | TLA+ invariant | `rba1_comparison_properties::implementation_traces_refine_the_tla_model` | model_action_sequence | 8 rba1-comparison-against-the-dag-backend |
| `LiveImagesWithinLiveGenerations` | TLA+ invariant | `rba1_writer_properties::live_images_never_exceed_live_generations` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `adopt-foreign` | TLA+ mutant | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` (red control: adoption ignores the state equality) | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `adopt-unacknowledged` | TLA+ mutant | `rba1_adoption_properties::adoption_requires_exact_state_acknowledgement_and_validation` (red control: adoption ignores the acknowledgement) | arb_adoption_candidate | 7 rba1-view-adoption |
| `adopt-unvalidated` | TLA+ mutant | `rba1_adoption_properties::adoption_requires_exact_state_acknowledgement_and_validation` (red control: adoption skips validation) | arb_adoption_candidate | 7 rba1-view-adoption |
| `stale-cache` | TLA+ mutant | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` (red control: a view keeps its image source after a block) | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `identity-reads-rba1` | TLA+ mutant | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (red control: the state root hashes the image digest) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `image-per-block` | TLA+ mutant | `rba1_writer_properties::block_publications_write_no_rba1_byte` (red control: a block publication writes an image) | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `reclaim-under-reader` | TLA+ mutant | `rba1_inventory_properties::rba1_reader_holds_the_generation_lease` (red control: the reader takes no lease) | arb_reader_schedule | 4 rba1-generation-inventory-object |
| `damaged-falls-through` | TLA+ mutant | `rba1_recovery_properties::damaged_image_fails_closed_and_is_never_reinterpreted` (red control: restart ignores a damaged image) | arb_generation_candidate × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `carry-forward-image` | TLA+ mutant | `rba1_writer_properties::every_image_images_its_own_generation_state` (red control: a new generation reuses the old image) | arb_publication_trace | 5 rba1-generation-writer-and-migration |

#### [`rba1-checkpoint-recovery-invariant-catalog-2026-09-02.md`](rba1-checkpoint-recovery-invariant-catalog-2026-09-02.md)

Source file: `docs/design/pathmap/rba1-checkpoint-recovery-invariant-catalog-2026-09-02.md`; 54 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `RBA1-REC-01` | catalog row | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `RBA1-REC-02` | catalog row | `rba1_inventory_properties::rba1_object_inventory_binding_is_exact` | arb_rba1_image | 4 rba1-generation-inventory-object |
| `RBA1-REC-03` | catalog row | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| `RBA1-REC-04` | catalog row | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `RBA1-REC-05` | catalog row | `rba1_recovery_properties::rba1_authority_is_unobservable_before_exact_readmission` | arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `RBA1-REC-06` | catalog row | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `RBA1-REC-M01` | catalog row | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` (red control: validate a same-cardinality substitute) | arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `RBA1-REC-M02` | catalog row | `rba1_inventory_properties::rba1_object_inventory_binding_is_exact` (red control: detach the object from the inventory) | arb_rba1_image | 4 rba1-generation-inventory-object |
| `RBA1-REC-M03` | catalog row | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` (red control: bind the pre-match state generation) | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| `RBA1-REC-M04` | catalog row | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (red control: erase a loaded-empty endpoint) | arb_two_level_authority (with loaded-empty endpoints) × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| Required executable matrix 1: zero, one and several loaded channels | catalog row | `rba1_codec_properties::generator_covers_the_required_matrix` | arb_two_level_authority | 1 rba1-codec |
| Required executable matrix 2: loaded-empty versus unloaded | catalog row | `rba1_codec_properties::generator_covers_the_required_matrix` | arb_two_level_authority | 1 rba1-codec |
| Required executable matrix 3: empty, singleton, prefix-related and branching inner Bags | catalog row | `rba1_codec_properties::generator_covers_the_required_matrix` | arb_two_level_authority | 1 rba1-codec |
| Required executable matrix 4: old-only, torn-new, complete-valid-new and complete-invalid-new restart states | catalog row | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| Required executable matrix 5: every exact-field receipt mutation | catalog row | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate (receipt pairs equal or with one field changed) | 6 rba1-restart-and-corruption-recovery |
| Required executable matrix 6: independent physical-index and semantic-generation changes | catalog row | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| Required executable matrix 7: accepted and refused matches | catalog row | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| Required executable matrix 8: every truncation, extension, checksum mutation and canonicality violation | catalog row | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| Required executable matrix 9: arbitrary hostile bytes with typed rejection and no panic | catalog row | `rba1_codec_properties::hostile_bytes_get_a_typed_rejection_without_panic` | arb_hostile_bytes | 1 rba1-codec |
| Required executable matrix 10: bounded stack, scratch and descriptors, no input-sized flattened projection | catalog row | `rba1_stream_properties::peak_retained_bytes_are_one_largest_act` | arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| Derivation matrix RBA1-REC-01 | catalog row | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| Derivation matrix RBA1-REC-02 | catalog row | `rba1_inventory_properties::rba1_object_inventory_binding_is_exact` | arb_rba1_image | 4 rba1-generation-inventory-object |
| Derivation matrix RBA1-REC-03 | catalog row | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| Derivation matrix RBA1-REC-04 | catalog row | `rba1_writer_properties::rba1_match_publication_uses_exact_semantic_successor` | arb_match_sequence | 5 rba1-generation-writer-and-migration |
| Derivation matrix RBA1-REC-05 | catalog row | `rba1_recovery_properties::rba1_authority_is_unobservable_before_exact_readmission` | arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| Derivation matrix RBA1-REC-06 | catalog row | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| Authority relation fact 1: the candidate's bytes are the artifact's bytes | catalog row | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_rba1_image × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| Authority relation fact 2: validation of the artifact's bytes yields the image | catalog row | `rba1_recovery_properties::rba1_exact_validation_rejects_every_subject_mutation` | arb_rba1_image | 6 rba1-restart-and-corruption-recovery |
| Authority relation fact 3: the expected receipt is the observed receipt | catalog row | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate (receipt pairs equal or with one field changed) | 6 rba1-restart-and-corruption-recovery |
| Authority relation fact 4: the receipt's physical index generation is the artifact's | catalog row | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| Authority relation fact 5: artifact, descriptor and store agree on the semantic generation | catalog row | `rba1_recovery_properties::rba1_physical_and_semantic_generations_bind_independently` | arb_generation_candidate | 6 rba1-restart-and-corruption-recovery |
| Authority relation fact 6: the image is the RBA1 encoding of the store | catalog row | `rba1_writer_properties::written_image_equals_the_encoding_of_the_kept_state` | arb_two_level_authority | 5 rba1-generation-writer-and-migration |
| Authority relation fact 7: the semantic state after readmission is the store | catalog row | `rba1_recovery_properties::rba1_authority_is_unobservable_before_exact_readmission` | arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| Generator and oracle discipline: dependent generators, one typed mutation per invalid fixture, no flattening or sorting in production paths | catalog row | `rba1_registry::generators_are_dependent_and_mutate_one_fact` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| Activation rule, read under the role: the writer is enabled only when every row is bound, every control fails for its reason and the comparison holds | catalog row | `rba1_registry::rba1_writer_is_enabled_only_when_the_ledger_is_bound` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |
| `RBA1-ROLE-01` | catalog row | `rba1_inventory_properties::rba1_object_kind_is_domain_separated_from_every_dag_domain` | arb_rba1_image × arb_hostile_bytes | 4 rba1-generation-inventory-object |
| `RBA1-ROLE-02` | catalog row | `rba1_recovery_properties::accelerated_selection_refines_the_dag_selection` | arb_generation_candidate × arb_crash_cutpoint | 6 rba1-restart-and-corruption-recovery |
| `RBA1-ROLE-03` | catalog row | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `RBA1-ROLE-04` | catalog row | `rba1_comparison_properties::adoption_preserves_reads_matches_costs_roots_and_change_sets` | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `RBA1-ROLE-05` | catalog row | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `RBA1-ROLE-06` | catalog row | `rba1_writer_properties::block_publications_write_no_rba1_byte` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `RBA1-ROLE-07` | catalog row | `rba1_writer_properties::every_image_images_its_own_generation_state` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `RBA1-ROLE-08` | catalog row | `rba1_inventory_properties::rba1_object_is_reclaimed_with_its_generation` | arb_publication_trace × arb_reader_schedule | 4 rba1-generation-inventory-object |
| `RBA1-ROLE-09` | catalog row | `rba1_inventory_properties::rba1_object_is_outside_every_closure_and_transfer` | arb_publication_trace × arb_rba1_image | 4 rba1-generation-inventory-object |
| `RBA1-ROLE-M01` | catalog row | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` (red control: adoption ignores the state equality) | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `RBA1-ROLE-M02` | catalog row | `rba1_adoption_properties::adoption_requires_exact_state_acknowledgement_and_validation` (red control: adoption ignores the acknowledgement) | arb_adoption_candidate | 7 rba1-view-adoption |
| `RBA1-ROLE-M03` | catalog row | `rba1_adoption_properties::adoption_requires_exact_state_acknowledgement_and_validation` (red control: adoption skips validation) | arb_adoption_candidate | 7 rba1-view-adoption |
| `RBA1-ROLE-M04` | catalog row | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` (red control: a view keeps its image source after a block) | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |
| `RBA1-ROLE-M05` | catalog row | `rba1_comparison_properties::rba1_leaves_consensus_and_egress_bytes_unchanged` (red control: the state root hashes the image digest) | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| `RBA1-ROLE-M06` | catalog row | `rba1_writer_properties::block_publications_write_no_rba1_byte` (red control: a block publication writes an image) | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `RBA1-ROLE-M07` | catalog row | `rba1_inventory_properties::rba1_reader_holds_the_generation_lease` (red control: the reader takes no lease) | arb_reader_schedule | 4 rba1-generation-inventory-object |
| `RBA1-ROLE-M08` | catalog row | `rba1_recovery_properties::damaged_image_fails_closed_and_is_never_reinterpreted` (red control: restart ignores a damaged image) | arb_generation_candidate × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |
| `RBA1-ROLE-M09` | catalog row | `rba1_writer_properties::every_image_images_its_own_generation_state` (red control: a new generation reuses the old image) | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| `RBA1-ROLE-M10` | catalog row | `rba1_adoption_properties::adopted_view_reads_equal_dag_reads` (red control: adoption keyed by the physical index generation) | arb_view_root_choice × arb_two_level_authority | 7 rba1-view-adoption |

#### [`two-level-rspace-authority-invariant-catalog-2026-09-02.md`](two-level-rspace-authority-invariant-catalog-2026-09-02.md)

Source file: `docs/design/pathmap/two-level-rspace-authority-invariant-catalog-2026-09-02.md`; 3 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| `TLRS-PROP-08` | catalog row | `rba1_codec_properties::encode_decode_round_trip_is_exact` (with every other codec and compatibility property of leaf 1) | arb_two_level_authority × arb_rba1_image × arb_subject_mutation × arb_hostile_bytes | 1 rba1-codec |
| `TLRS-PROP-09` | catalog row | `rba1_stream_properties::chunked_reader_equals_contiguous_decoder` (with every other streaming property of leaf 2) | arb_rba1_image × arb_chunk_partition × arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| `TLRS-PROP-10` | catalog row | `rba1_recovery_properties::rba1_restart_matrix_preserves_loaded_empty_exactly` (with every other recovery property of leaf 6) | arb_generation_candidate × arb_crash_cutpoint × arb_subject_mutation | 6 rba1-restart-and-corruption-recovery |

#### This note (design rules)

Source file: `docs/design/pathmap/rba1-role-beside-the-dag-backend-2026-11-25.md`; 10 rows.

| Statement | Kind | Property test | Generator | Leaf |
|---|---|---|---|---|
| R1: an image is written only inside a maintenance generation publication, from the state it keeps | design rule | `rba1_writer_properties::rba1_writer_runs_only_inside_generation_publication` | arb_publication_trace | 5 rba1-generation-writer-and-migration |
| R2: an image shorter than an ObjectRefV1 allows (32 bytes) is not written | design rule | `rba1_writer_properties::short_images_are_not_written` | arb_two_level_authority (tiny authorities) | 5 rba1-generation-writer-and-migration |
| R5: the adopted image is a read-through source; loads and change sets equal the plain view's | design rule | `rba1_comparison_properties::adoption_preserves_reads_matches_costs_roots_and_change_sets` | arb_operation_sequence | 8 rba1-comparison-against-the-dag-backend |
| R7: no closure, transfer export or semantic object references an RBA1 object | design rule | `rba1_inventory_properties::rba1_object_is_outside_every_closure_and_transfer` | arb_publication_trace × arb_rba1_image | 4 rba1-generation-inventory-object |
| Answer 31: adoption and validation take no new lock; readers share one immutable image | design rule | `rba1_adoption_properties::adoption_takes_no_lock_and_shares_one_immutable_image` | arb_reader_schedule | 7 rba1-view-adoption |
| Dispatch: an object that begins with RBA 0x01 is read only as RBA1, and a DAG object never as RBA1 | design rule | `rba1_inventory_properties::rba1_magic_dispatches_before_dag_domains` | arb_rba1_image × arb_hostile_bytes | 4 rba1-generation-inventory-object |
| PathMaps stay PathMaps: the writer streams PathMap's own ACT bytes in cursor order, with no sort and no flattening | design rule | `rba1_stream_properties::writer_streams_native_cursor_order_without_sorting_or_flattening` | arb_two_level_authority × arb_deep_authority | 2 rba1-streaming-writer-and-reader |
| Enablement criterion: adoption shortens the warm start by the stated margin | design rule | `rba1_warm_start_bench::warm_start_with_image_against_lazy_dag_view` | bench_states | 3 rba1-warm-start-measurement |
| Resource bounds of the integrated writer, reader and adoption | design rule | `rba1_resource_bench::writer_reader_and_adoption_resource_bounds` | bench_states | 9 rba1-resource-measurements |
| Every ledger row is bound to an existing test, and every red control fails for its stated reason | design rule | `rba1_registry::every_ledger_row_is_bound_to_a_test` | none (a fixed check) | 10 rba1-ledger-registry-and-gate |

<!-- ledger:end -->

## 10. Decomposition into implementation leaves

Each leaf has weight 1, lands with its own tests, and is created under item 5642 `rspace-pathmap-index-layout`. Leaves 1 to 3 touch no DAG code; leaf 4 starts only when leaf 3's enablement criterion holds ([section 11](#11-value-risks-and-the-enablement-criterion)) and the owner has answered questions Q1 and Q2.

| Leaf | Title | Depends on | Writes |
|---|---|---|---|
| 1 `rba1-codec` | Build the RBA1 codec with its property tests | none | the encoder, the exact decoder and validator, typed rejections; `rba1_codec_properties` |
| 2 `rba1-streaming-writer-and-reader` | Build RBA1's streaming writer and reader | 1 | the chunked writer with its hasher, the chunked reader; `rba1_stream_properties` |
| 3 `rba1-warm-start-measurement` | Measure RBA1's warm start against the lazy DAG view before any DAG change | 1, 2 | `rba1_warm_start_bench` and the enablement verdict |
| 4 `rba1-generation-inventory-object` | Make RBA1 an object kind of the generation inventory | 3, Q1, Q2 | dispatch on the magic, the inventory singleton, the lease for readers; `rba1_inventory_properties` |
| 5 `rba1-generation-writer-and-migration` | Write RBA1 inside generation publication, with migration | 2, 4 | the writer step of maintenance publication; `rba1_writer_properties` |
| 6 `rba1-restart-and-corruption-recovery` | Recover RBA1 at restart, with restart and corruption tests | 4, 5 | the restart conjunct and readmission; `rba1_recovery_properties` |
| 7 `rba1-view-adoption` | Adopt an RBA1 image in a view at the generation's state | 6 | `CREATE_VIEW` and `FIRST_READ`; `rba1_adoption_properties` |
| 8 `rba1-comparison-against-the-dag-backend` | Compare RSpace with and without RBA1 against the DAG backend | 7 | `rba1_comparison_properties`, the model-trace replay |
| 9 `rba1-resource-measurements` | Measure RBA1's resources | 8 | `rba1_resource_bench` |
| 10 `rba1-ledger-registry-and-gate` | Bind every ledger row to its test and gate the RBA1 controls | 9 | `rba1_registry`; the gate step; the catalogs' statuses |

![Dependency graph of the ten leaves: codec, then streaming, then the warm-start measurement; the measurement's enablement criterion and owner questions Q1 and Q2 gate the inventory object kind; then the writer and migration, restart recovery (whose damaged-image rule owner question Q3 decides), view adoption, the comparison, the resource measurements, and the ledger registry and gate.](figures/rba1-implementation-leaves.svg)

*Figure 6. The leaves and their order, with the owner's questions that gate them. ([PlantUML source](figures/rba1-implementation-leaves.puml))*

The ledger's last column assigns every row to exactly one leaf; each leaf's acceptance requires the tests of its rows, under their exact names, with their red controls failing for their stated reasons.

## 11. Value, risks and the enablement criterion

**Where the image helps.** Adoption needs a view created at exactly the state a generation keeps. That happens when a node restarts right after a maintenance publication (for example one published at a clean shutdown), and when a reset or a replay lands on that state. Every other view is a plain lazy view, as today. The gain is that the first reads of such a view come from one validated, contiguous object instead of a walk of the radix DAG per channel; the cost is that adoption validates the whole image before its first read.

**Risks.**

1. *Little or no gain.* For a large state and a small first block, validating the whole image may cost more than the few lazy reads it replaces. Leaf 3 measures it before any DAG change.
2. *No production trigger.* Generation publication has no production caller at this base (F9), so until the DAG's maintenance is scheduled (the retention policy of task 7756, or another trigger) an enabled writer would never run in production ([question Q4](#q4-what-triggers-the-image-write-in-production)).
3. *A new failure mode at restart.* Under the fail-closed rule a damaged image stops a node that the DAG alone could have opened ([question Q3](#q3-damaged-rba1-object-at-restart-fail-closed-or-fail-open)).

**Enablement criterion (decided by leaf 3, before leaf 4).** On the benchmark state families of leaf 3, run with pinned CPU cores at their fixed maximum frequency, at least ten measured runs per configuration, the time from view creation to the end of the first block's reads *with* adoption, including reading and validating the image, must be lower than *without* adoption with non-overlapping 95% confidence intervals, on at least one family that the leaf states in advance as representative of a restart; and the peak resident memory with adoption must not exceed the peak without adoption by more than the image's length. If the criterion fails, the campaign stops after leaf 3 and returns to the owner with the measurements; leaves 1 to 3 stay useful as the tested format.

## 12. Findings

1. **The 2026-09-02 activation rule conflicts with answer 54** (F1): read literally, it makes RBA1 a replacement recovery authority. The RBA1 catalog's new section reads it under the role, without changing any `RBA1-REC-*` row.
2. **The role's runtime value is small and unmeasured** ([section 11](#11-value-risks-and-the-enablement-criterion)); the decomposition puts a measurement before any DAG change.
3. **The leaf's premise about consensus roots holds in LMDB mode only** (F8): durable mode's identity is `DirectManifestV1`; RBA1 changes neither.
4. **Generation publication has no production caller** (F9), so the writer depends on a maintenance trigger that does not exist yet.
5. **The inventory placement changes the DAG's admission** ([question Q2](#q2-the-dag-side-consequences-of-the-inventory-placement)): today's admission knows only `RS` domains and an inventory of the retained union plus manifest singletons.
6. **Images shorter than 32 bytes cannot be objects** (F7); the writer skips them (R2). Only a store with almost no data produces one.
7. **The six theories have 82 statements**, not the 76 that the design leaf counts; their 2,185 lines match the leaf's figure. Commit `9be709237`, a sixth commit that the leaf does not name, also touched the recovery theory.
8. **The mutant theories compare literal observations** (observation O1); the ledger maps every mutant to a real red control instead.
9. **A pre-filled cache would change change sets** (F10); the role uses a read-through source (decision D-4).

## 13. Questions for the owner

### Q1. Confirm the role and the measurement gate

*Context.* The 2026-09-02 design meant RBA1 to replace the DAG as recovery authority; answer 54 forbids that. This note gives RBA1 the role of an optional image inside a DAG generation, adopted only by a view at exactly that generation's state ([section 4](#4-the-role)). The value of that role is not yet measured ([section 11](#11-value-risks-and-the-enablement-criterion)).

*Options.*

- **A (recommended).** Build leaves 1 to 3 (codec, streaming, warm-start measurement); continue with leaves 4 to 10 only if the enablement criterion holds; otherwise come back with the measurements. Consequence: no DAG change before there is evidence of a gain; if the gain is absent, the tested format stays and nothing else is built.
- **B.** Build all ten leaves regardless of the measurement. Consequence: the DAG's admission and restart path change (question Q2) even if the image never pays for itself.
- **C.** Stop after this design. Consequence: RBA1 stays a formal specification with a ledger and no code.

### Q2. The DAG-side consequences of the inventory placement

*Context.* The approved recovery model puts the image in the generation's ordered inventory, bound by the descriptor and the WAL receipt (F3). Today's DAG admission accepts only objects that begin with an `RS` domain, and an inventory of the retained union plus manifest singletons (F6).

*Options.*

- **A (recommended).** Admission learns the RBA1 object kind by dispatching on the `"RBA"` 0x01 magic (no DAG domain begins with it, `rba1_bytes_never_begin_with_a_dag_domain`); the object's digest is BLAKE2b-256 of `RBAH` 0x01 followed by its bytes; the descriptor's inventory count and digest include it; the startup scan after `PREPARE` discovers it; a binary without RBA1 support refuses to open a store whose inventory holds one. Consequence: no new record kind, magic or file beyond the approved format; the descriptor and WAL layouts are unchanged; downgrading a node across the first image needs a release note.
- **B.** A new descriptor version that names the image in its own field. Consequence: a second descriptor layout to keep, for no semantic gain.
- **C.** Sidecar files outside the inventory. Consequence: RBA1 needs its own durability, recovery, collection and leases, which is close to the second store answer 54 forbids.

### Q3. Damaged RBA1 object at restart: fail closed or fail open

*Context.* The approved recovery model rejects a complete successor whose RBA1 object is damaged, and the DAG's own recovery refuses to open on typed corruption (`rspace++/src/rspace/persistence/durable/recovery.rs`, lines 456 to 520). Under the role the DAG is complete without the image, so ignoring a damaged image would be safe for reads.

*Options.*

- **A (recommended).** Fail closed, as approved: the node refuses to open and reports the damaged object. Consequence: pack corruption surfaces before any block runs on that pack; an operator must repair the store or remove the generation's image.
- **B.** Fail open: ignore the damaged image, select the DAG's choice, report it. Consequence: availability is unchanged by RBA1; corruption in the image's pack range is reported but not acted on, and the next maintenance publication writes a fresh image.

This question does not block leaves 1 to 5; leaf 6 implements the answer.

### Q4. What triggers the image write in production

*Context.* The writer runs inside generation publication, which no production path calls at this base (F9). Adoption needs a view at exactly a generation's state, so a generation published every $`n`$ blocks helps a restart only when the restart lands on that state.

*Options.*

- **A (recommended).** Ride on whatever maintenance the DAG gets (the retention policy of task 7756); RBA1 is inert in production until then. Consequence: no new DAG behaviour; the role's value waits for maintenance.
- **B.** Publish a generation at clean shutdown. Consequence: a new maintenance trigger in the DAG; every clean shutdown rewrites the retained closure, and every restart after a clean shutdown can adopt.
- **C.** Adopt the image of the current generation at later roots for the channels that the blocks since then did not change. Consequence: a higher hit rate, but an exact changed-channel set per block, a new formal obligation and a larger adoption path.

This question does not block leaves 1 to 3; leaf 3's measurements should inform it.

## 14. Evidence

Runs of 2026-11-25 on the tree of this design (base `c23682383`):

- **Proof gate**, `scripts/check-stack-safe-pda-proofs.sh --rba1-role` under `systemd-run --user --scope -p MemoryMax=32G -p CPUQuota=1800% -p IOWeight=30 -p TasksMax=200`: exit 0; the registry check printed "PathMap aggregate registry current" and "PathMap aggregate registry mutation controls passed"; closed-context counts Codec 4, Streaming 4, Compatibility 5, Mutants 3, Recovery 14, Recovery mutants 6, Role 21, Witnesses 16; no axiom reported; `coqchk` printed "Modules were successfully checked"; last line "stack-safe-pda: focused RBA1 role proof gate passed: six RBA1 theories, the role theory and its witnesses".
- **TLC**, `scripts/check-rspace-rba1-role-model.sh`, TLC 2.19 (revision `5a47802`): baseline "Model checking completed. No error has been found.", 76,033 states generated, 12,952 distinct states, 0 left on queue, depth 23, 13 invariants; each of the nine mutants failed with the invariant and counterexample of [section 8.4](#84-the-tla-model).
- **Baseline against each fault**: with the guard `/\ Fault = "<fault>"` of one faulty action replaced by `/\ TRUE`, and one TLC worker, the baseline configuration of 13 invariants fails for each of the nine faults. The first invariant reported is the mutant's own for eight faults; for `adopt-unvalidated` it is `ViewReadsEqualDagReads`, which the configuration lists before `AdoptedImageIsValid` and which the same state also violates.
- **Figures**: the six PlantUML sources rendered twice with PlantUML 1.2026.8 to byte-identical SVG files.
- **Ledger**: every statement of the eight theories, every catalog constructor and mutant, every TLA+ invariant and fault, every `RBA1-REC-*` and `RBA1-ROLE-*` row, the ten matrix items and the three two-level families were checked to have exactly one ledger row.

The counterexamples of [section 8.4](#84-the-tla-model) are those of one two-worker run; another run may report other counterexamples, of other lengths, through the same faulty actions, as that section explains.

## 15. References

1. <a id="ref-tla"></a>Lamport, L. (1994). The temporal logic of actions. *ACM Transactions on Programming Languages and Systems*, 16(3), 872–923. [doi:10.1145/177492.177726](https://doi.org/10.1145/177492.177726)
2. <a id="ref-specifying-systems"></a>Lamport, L. (2002). *Specifying Systems: The TLA+ Language and Tools for Hardware and Software Engineers*. Addison-Wesley. ISBN 0-321-14306-X.
3. <a id="ref-quickcheck"></a>Claessen, K., and Hughes, J. (2000). QuickCheck: a lightweight tool for random testing of Haskell programs. *Proceedings of the Fifth ACM SIGPLAN International Conference on Functional Programming (ICFP '00)*, 268–279. [doi:10.1145/351240.351266](https://doi.org/10.1145/351240.351266)
4. <a id="ref-mutation"></a>DeMillo, R. A., Lipton, R. J., and Sayward, F. G. (1978). Hints on test data selection: help for the practicing programmer. *Computer*, 11(4), 34–41. [doi:10.1109/C-M.1978.218136](https://doi.org/10.1109/C-M.1978.218136)
5. <a id="ref-aries"></a>Mohan, C., Haderle, D., Lindsay, B., Pirahesh, H., and Schwarz, P. (1992). ARIES: a transaction recovery method supporting fine-granularity locking and partial rollbacks using write-ahead logging. *ACM Transactions on Database Systems*, 17(1), 94–162. [doi:10.1145/128765.128770](https://doi.org/10.1145/128765.128770)
6. <a id="ref-literate"></a>Knuth, D. E. (1984). Literate programming. *The Computer Journal*, 27(2), 97–111. [doi:10.1093/comjnl/27.2.97](https://doi.org/10.1093/comjnl/27.2.97)
7. <a id="ref-blake2"></a>Saarinen, M.-J., and Aumasson, J.-P. (2015). *The BLAKE2 Cryptographic Hash and Message Authentication Code (MAC)*. RFC 7693. [doi:10.17487/RFC7693](https://doi.org/10.17487/RFC7693)
8. <a id="ref-merkle"></a>Merkle, R. C. (1988). A digital signature based on a conventional encryption function. *Advances in Cryptology: CRYPTO '87*, Lecture Notes in Computer Science 293, 369–378. [doi:10.1007/3-540-48184-2_32](https://doi.org/10.1007/3-540-48184-2_32)
9. <a id="ref-refinement"></a>Abadi, M., and Lamport, L. (1991). The existence of refinement mappings. *Theoretical Computer Science*, 82(2), 253–284. [doi:10.1016/0304-3975(91)90224-P](https://doi.org/10.1016/0304-3975(91)90224-P)

The write-ahead-log discipline of [section 2](#2-vocabulary) (records `PREPARE` and `COMMIT` before the catalog changes) is the one ARIES [[5]](#ref-aries) made standard; the pseudocode of [section 4](#4-the-role) follows Knuth's literate style [[6]](#ref-literate): each procedure is preceded by the prose that explains it.
