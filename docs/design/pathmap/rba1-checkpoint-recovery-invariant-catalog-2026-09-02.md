# RBA1 checkpoint recovery invariant catalog

Date: 2026-09-02

Status: formal authority verified; executable property registry established; production RBA1 codec and recovery adapter open

Scope: direct checkpoints of the selected two-level RSpace layout

## Purpose

This living engineering report is the traceability authority for recovery of a direct two-level PathMap checkpoint. The checkpoint format is named **RBA1**: RSpace Bag Authority version 1. It contains one canonical outer PathMap image and the canonical image of every independently guarded inner Bag in outer-cursor order.

The formal model is verified, but RBA1 is not yet a production persistence authority. The existing canonical content-addressed directed-acyclic-graph (DAG) backend remains the durable implementation until the selected two-level layout, direct codec, and recovery adapter satisfy every executable obligation below. A formal proof row marked **GAP** is therefore a mandatory implementation target, not a claim that current Rust code already discharges it.

The required development order is:

1. verify the recovery authority and causal controls;
2. extract every invariant into this catalog and the mechanical Rust registry;
3. implement the two-level PathMap authority;
4. implement the direct RBA1 codec and recovery adapter;
5. require proofs, property tests, corruption differentials, restart tests, and bounded-resource measurements to pass before enabling RBA1 authority.

## Vocabulary

- **Outer authority**: the PathMap keyed by exact canonical channel identity. Each real endpoint stores one independently guarded channel-relative Bag.
- **Inner Bag**: a `PathMap<Multiplicity>` relative to one channel. A loaded channel with no data has a present outer endpoint whose value is an empty Bag.
- **Loaded-empty**: the semantically observable state in which the outer endpoint exists and its inner Bag is empty. It is different from an unloaded channel, whose outer endpoint is absent.
- **Physical index generation**: the generation of the on-disk index selected by a receipt. Maintenance may advance it without changing RSpace semantics.
- **Semantic state generation**: the generation of the admitted RSpace state. An accepted match advances it exactly once; a refused match does not advance it.
- **Exact validation subject**: the complete canonical bytes that recovery proposes to admit. Validation of a projection, cardinality, alternate serialization, or same-sized substitute is insufficient.
- **Readmission**: reconstruction and semantic admission of the exact store represented by the validated RBA1 image. Merely parsing bytes or selecting a catalog slot is not readmission.

## Authority relation

Let `C` be a recovery candidate, `A` its generation artifact, `S` the admitted transactional store, `I` the decoded RBA1 image, `g_i` the physical index generation, and `g_s` the semantic state generation. New authority is observable only when all of the following facts hold simultaneously:

```math
\begin{aligned}
\operatorname{bytes}(C) &= \operatorname{bytes}(A), \\
\operatorname{validate}(\operatorname{bytes}(A)) &= I, \\
\operatorname{receipt}_{expected} &= \operatorname{receipt}_{observed}, \\
\operatorname{receipt}.g_i &= A.g_i, \\
A.g_s &= \operatorname{descriptor}.g_s = S.g_s, \\
I &= \operatorname{encode}_{RBA1}(S), \\
\operatorname{semanticAfter} &= S.
\end{aligned}
```

The physical and semantic generations are intentionally separate. A maintenance checkpoint may change `g_i` while preserving `g_s`; an accepted match must change `g_s` even when a physical index identifier happens to remain otherwise valid.

## Formal evidence

- Recovery authority: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRecovery.v`
- Causal controls: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRecoveryMutants.v`
- Integrated gate: `scripts/check-stack-safe-pda-proofs.sh`
- Stable implementation checkpoint: `d7dd385de`

The recovery theory closes 14 reported capstones under the global context. The causal-control theory closes 6 reported capstones. `coqchk` accepts both compiled modules. The non-vacuity fixtures construct a real content object and execute the complete affine publication path through exact validation, physical recovery, semantic readmission, and acknowledgement for one loaded-empty channel.

## Exhaustive recovery property catalog

| ID | Required property | Executable property target | Current status |
|---|---|---|---|
| RBA1-REC-01 | Recovery validates the complete canonical RBA1 bytes and recovers exactly their image. A decodable but invalid current-format image is rejected and never reinterpreted as legacy data. | `rba1_exact_validation_rejects_every_subject_mutation` | GAP |
| RBA1-REC-02 | The authoritative content object is constructed from the domain-separated checkpoint preimage and exact canonical length, inserted into the expected inventory, and recovered from that same inventory. | `rba1_object_inventory_binding_is_exact` | GAP |
| RBA1-REC-03 | The expected receipt equals the observed receipt; its physical index generation equals the selected artifact index generation; descriptor, artifact, and store semantic generations agree independently. | `rba1_physical_and_semantic_generations_bind_independently` | GAP |
| RBA1-REC-04 | An accepted match binds the checkpoint to the exact successor semantic state. A refused match cannot publish a successor semantic generation. Physical maintenance generations cannot mask a stale semantic generation. | `rba1_match_publication_uses_exact_semantic_successor` | GAP |
| RBA1-REC-05 | New authority remains unobservable until exact bytes, exact receipts, exact image-to-store refinement, physical recovery, semantic readmission, catalog-directory durability, and unique-writer transfer all hold. | `rba1_authority_is_unobservable_before_exact_readmission` | GAP |
| RBA1-REC-06 | Restart selects old, exact complete new, or rejection according to durability and validity. Loaded-empty survives exactly, and accepted legacy migration becomes authority only after canonical re-encoding and validation. | `rba1_restart_matrix_preserves_loaded_empty_exactly` | GAP |

## Formal-to-executable derivation matrix

| ID | Rocq capstones | Causal control | Refinement class |
|---|---|---|---|
| RBA1-REC-01 | `canonical_checkpoint_validation_recovers_exact_image`, `exact_recovery_is_sound`, `selected_new_implies_complete_valid_exactly_bound_successor`, `invalid_current_rba1_never_falls_through_to_legacy` | RBA1-REC-M01 | P |
| RBA1-REC-02 | `constructed_rba1_object_is_exactly_inventory_bound`, `rba1_object_construction_and_inventory_binding_are_inhabited` | RBA1-REC-M02 | P |
| RBA1-REC-03 | `checkpoint_binding_eqb_reflects_exact_receipt`, `selected_new_implies_complete_valid_exactly_bound_successor` | RBA1-REC-M03 | P |
| RBA1-REC-04 | `accepted_match_binds_artifact_to_exact_successor_state_generation`, `refused_match_cannot_publish_successor_semantic_state` | RBA1-REC-M03 | P |
| RBA1-REC-05 | `runtime_new_authority_requires_acknowledged_exact_readmission`, `acknowledged_exact_rba1_readmission_is_reachable_and_inhabited` | RBA1-REC-M01, RBA1-REC-M02, RBA1-REC-M03, RBA1-REC-M04 | P |
| RBA1-REC-06 | `loaded_empty_rba1_survives_restart_exactly`, `accepted_migration_can_become_restart_authority_only_after_validation`, `rba1_recovery_invariant_catalog_is_duplicate_free_and_exact` | RBA1-REC-M04 | P |

`P` means the formal statement partially specifies a production property whose filesystem, parser, PathMap, and failure-injection refinement remains executable work. No row is marked as a completed executable refinement yet.

## Causal-control catalog

| ID | Forbidden mutation | Formal witness | Expected executable observation |
|---|---|---|---|
| RBA1-REC-M01 | Validate a same-cardinality substitute instead of the candidate bytes. | `exact_subject_validation_kills_same_cardinality_substitution` | Validation rejects before authority selection. |
| RBA1-REC-M02 | Detach the RBA1 object from the authenticated expected inventory. | `exact_inventory_binding_kills_detached_object` | Publication or recovery rejects the missing object binding. |
| RBA1-REC-M03 | Bind an accepted match to its pre-match semantic generation while leaving the physical index generation valid. | `semantic_successor_kills_pre_match_state_generation_substitution` | Semantic-generation verification rejects independently of physical index validity. |
| RBA1-REC-M04 | Erase a loaded-empty endpoint and reinterpret it as unloaded. | `restart_exactness_kills_loaded_empty_erasure` | Exact store comparison detects the endpoint loss. |

The mutant metatheorems `every_recovery_seam_mutant_has_a_causal_witness` and `recovery_seam_mutant_catalog_is_unique_complete_and_exact` establish that the four controls are distinct, complete for this seam, and observably different from the reference behavior.

## Generator and oracle discipline

The executable properties must use dependent generators rather than discard-heavy assumptions. Valid fixtures generate the store first, derive outer and inner canonical ACT bytes from it, construct the content object from those exact bytes, and derive receipts and both generation domains from the publication transcript. Invalid fixtures mutate exactly one typed fact while holding the others fixed.

The reference oracle may materialize small logical observations for comparison. Production code must not flatten a PathMap into `Vec<Par>`, sort elements, or rebuild an equivalent trie merely to encode or validate it. RBA1 production paths must stream canonical outer and inner ACT bytes in cursor order and bind the resulting bytes directly to their artifact and receipt.

## Required executable matrix

Each property target must cover:

1. zero, one, and several loaded channels;
2. loaded-empty versus unloaded;
3. empty, singleton, prefix-related, and branching inner Bags;
4. old-only, torn-new, complete-valid-new, and complete-invalid-new restart states;
5. every exact-field receipt mutation;
6. independent physical-index and semantic-generation changes;
7. accepted and refused matches;
8. every byte truncation, extension, checksum mutation, and canonicality violation;
9. arbitrary hostile bytes with typed rejection and no panic;
10. bounded native stack, bounded scratch, bounded open descriptors, and no input-sized flattened projection.

## Activation rule

RBA1 may become a production recovery authority only after every `RBA1-REC-*` row is bound to a non-ignored executable property, every `RBA1-REC-M*` control fails for its intended reason, the selected two-level PathMap layout is the sole live logical authority, and restart comparison proves exact semantic equivalence with the canonical-DAG baseline. Until then, RBA1 remains a formally specified implementation target.

## Living-document protocol

Any change to RBA1 bytes, PathMap layout, generation semantics, WAL receipts, restart selection, or semantic admission must update this catalog in the same commit. New obligations receive stable IDs; existing IDs are never silently repurposed. A status may move from GAP to VERIFIED only when its named executable target, causal control, integration evidence, and resource evidence are all present and enforced by the repository gate.

## Role beside the DAG backend (2026-11-25)

Status: formal role verified; every executable target below is GAP; the RBA1 writer is not enabled.

Design: [RBA1's role beside the DAG backend](rba1-role-beside-the-dag-backend-2026-11-25.md), which also holds the invariant ledger that maps every statement of the eight RBA1 theories, every row of this catalog and every invariant of the TLA+ model to a property test, its generator and the implementation leaf that writes it.

By the owner's answer 54 RBA1 is not a second persistence backend, so it never becomes a replacement recovery authority. Its role: RBA1 is an optional image of the data domain (the outer channel map and the inner Bags) of the one state that a DAG generation checkpoint keeps. It is written only inside that generation's maintenance publication, as one object of the generation's ordered inventory bound by the descriptor and the WAL receipt; it is adopted only by a view created at exactly that state; it is reclaimed with its generation; no consensus identity, closure or transfer reads it. Every `RBA1-REC-*` row above keeps its ID and meaning, with "authority" read as "the image that recovery exposes beside the selected DAG generation". The activation rule above is read under this role: the writer may be enabled only when every `RBA1-REC-*` and `RBA1-ROLE-*` row is bound to a non-ignored executable property, every control fails for its intended reason, and the comparison against the DAG backend (RBA1-ROLE-04) holds. An RBA1 object never replaces the DAG's restart selection; it can only withdraw a complete successor that the DAG would select.

Formal evidence:

- Role theory: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRole.v` (21 reported capstones; catalog `rba1_role_invariant_catalog`, 11 IDs)
- Non-vacuity witnesses: `formal/rocq/stack_safe_pda/theories/TwoLevelRSpaceCheckpointRoleWitnesses.v` (16 reported capstones; catalog `rba1_role_witness_catalog`, 40 IDs), one witness for every conditional statement of the six RBA1 theories and of the role theory
- TLA+ model: `formal/tlaplus/stack_safe_pda/RSpaceRba1Role.tla` with `RSpaceRba1Role.cfg` (13 invariants) and nine mutant configurations
- Gates: `scripts/check-stack-safe-pda-proofs.sh --rba1-role` (the eight RBA1 theories) and `scripts/check-rspace-rba1-role-model.sh` (TLC on the baseline and every mutant); the main path of `scripts/check-stack-safe-pda-proofs.sh` runs both

### Role property catalog

| ID | Required property | Executable property target | Current status |
|---|---|---|---|
| RBA1-ROLE-01 | No RBA1 object and no RBA1 hash preimage begins with any of the 18 sixteen-byte object and record domains of the DAG backend, and the admission path dispatches on the RBA1 magic before any DAG decoder. | `rba1_object_kind_is_domain_separated_from_every_dag_domain` | GAP |
| RBA1-ROLE-02 | Restart selection with an optional RBA1 object refines the DAG's selection: an absent or exact object keeps it, a damaged object withdraws a complete successor (the node refuses to open), old and torn slots select the predecessor either way, and a selected successor exposes its exact image. | `accelerated_selection_refines_the_dag_selection` | GAP |
| RBA1-ROLE-03 | A view adopts an image only when the image's generation is acknowledged, the object validates exactly as it is read, and the generation keeps exactly the view's root; every read of an adopted view equals the DAG read at that root; a loaded-empty channel stays loaded and empty. | `adopted_view_reads_equal_dag_reads` | GAP |
| RBA1-ROLE-04 | An adopted image is a read-through data source below the hot-store cache: a view with an adopted image loads the same channels, reports the same checkpoint change set, and computes the same roots, match results and costs as the plain view. | `adoption_preserves_reads_matches_costs_roots_and_change_sets` | GAP |
| RBA1-ROLE-05 | No consensus identity, block content, egress encoding or state-transfer stream depends on an RBA1 object or on its presence in an inventory. | `rba1_leaves_consensus_and_egress_bytes_unchanged` | GAP |
| RBA1-ROLE-06 | No block publication writes an RBA1 byte; the RBA1 bytes of any publication trace are at most the number of maintenance publications times the largest image; live images never exceed live generations. | `block_publications_write_no_rba1_byte` | GAP |
| RBA1-ROLE-07 | Each RBA1 object images exactly the state its generation keeps, streamed from that state in native cursor order without sorting or flattening; a new generation never carries an earlier generation's image. | `every_image_images_its_own_generation_state` | GAP |
| RBA1-ROLE-08 | Each RBA1 object belongs to exactly one generation, at most one per generation, and is reclaimed with it; a stream reader holds the generation's lease while it reads. | `rba1_object_is_reclaimed_with_its_generation` | GAP |
| RBA1-ROLE-09 | No semantic object, closure, retention manifest or state-transfer export references or contains an RBA1 object. | `rba1_object_is_outside_every_closure_and_transfer` | GAP |

### Role derivation matrix

| ID | Rocq statements | TLA+ invariants | Controls |
|---|---|---|---|
| RBA1-ROLE-01 | `dag_domains_are_eighteen_distinct_sixteen_byte_strings`, `every_dag_domain_begins_with_rs`, `rba1_bytes_never_begin_with_a_dag_domain`, `rba1_hash_preimages_never_begin_with_a_dag_domain` | none | executable control of the implementation leaf |
| RBA1-ROLE-02 | `absent_rba1_keeps_the_dag_selection`, `restart_grade_rba1_keeps_the_dag_selection`, `old_or_torn_slot_selects_the_predecessor_with_or_without_rba1`, `damaged_present_rba1_rejects_a_complete_successor`, `accelerated_selection_refines_the_dag_selection`, `selected_accelerated_successor_exposes_its_exact_rba1_image` | `NeverAdmitsDamagedGeneration` | RBA1-ROLE-M08 |
| RBA1-ROLE-03 | `adopted_view_reads_equal_dag_reads`, `adoption_requires_the_exact_state_acknowledgement_and_validation`, `adopted_loaded_empty_channel_stays_loaded_and_empty`, `physical_index_adoption_is_refuted`, `working_set_image_refines_its_state` | `ViewReadsEqualDagReads`, `AdoptedImageIsValid`, `AdoptedFromAcknowledgedGeneration` | RBA1-ROLE-M01, RBA1-ROLE-M02, RBA1-ROLE-M03, RBA1-ROLE-M04, RBA1-ROLE-M10 |
| RBA1-ROLE-04 | none: the models cover the read function, not the change set | `ViewReadsEqualDagReads` | executable control of the implementation leaf |
| RBA1-ROLE-05 | `consensus_identity_ignores_the_rba1_object_and_the_inventory` | `IdentityIsManifestOnly` | RBA1-ROLE-M05 |
| RBA1-ROLE-06 | `block_publications_write_no_rba1_byte`, `trace_rba1_bytes_are_bounded_by_maintenance`, `appended_blocks_write_no_rba1_byte`, `envelope_per_block_cost_grows_with_every_block`, `superseded_image_count_is_bounded`, `live_rba1_images_never_exceed_live_generations`, `block_publications_leave_live_generations_unchanged` | `Rba1WritesWithinGenerationPublications`, `LiveImagesWithinLiveGenerations` | RBA1-ROLE-M06 |
| RBA1-ROLE-07 | `whole_state_image_refines_its_state` | `ImagesMatchTheirGeneration` | RBA1-ROLE-M09 |
| RBA1-ROLE-08 | none | `ReadersReadLiveGenerations`, `AtMostOneImagePerGeneration`, `ImagesBelongToUsedGenerations`, `CurrentGenerationExists` | RBA1-ROLE-M07 |
| RBA1-ROLE-09 | none | none | executable control of the implementation leaf |

The catalog metatheorems `rba1_role_invariant_catalog_is_unique_and_exact` and `rba1_role_witness_catalog_is_unique_and_exact` establish that the 11 role IDs and the 40 witness IDs are distinct and complete. The role IDs are owned as follows: `RoleInvDomainSeparation` by RBA1-ROLE-01; `RoleInvAbsentOrValidRba1KeepsDagSelection`, `RoleInvDamagedRba1FailsClosed` and `RoleInvSelectedSuccessorExposesExactImage` by RBA1-ROLE-02; `RoleInvAdoptedReadsEqualDagReads`, `RoleInvAdoptionIsExact` and `RoleInvLoadedEmptyStaysLoaded` by RBA1-ROLE-03; `RoleInvConsensusIdentityReadsManifestOnly` by RBA1-ROLE-05; `RoleInvNoImagePerBlock` and `RoleInvLiveImagesWithinLiveGenerations` by RBA1-ROLE-06; `RoleInvWriterRefinesState` by RBA1-ROLE-07. Each witness ID is owned by the generator-coverage assertion of the property that its statement maps to in the ledger.

### Role causal-control catalog

| ID | Forbidden mutation | Formal witness | Expected executable observation |
|---|---|---|---|
| RBA1-ROLE-M01 | Adopt an image whose generation keeps a state other than the view's root. | TLA+ fault `adopt-foreign`: `ViewReadsEqualDagReads` violated | An adopted read differs from the DAG read at the view's root. |
| RBA1-ROLE-M02 | Adopt from a generation that is committed but not acknowledged. | TLA+ fault `adopt-unacknowledged`: `AdoptedFromAcknowledgedGeneration` violated | Adoption happens before acknowledgement. |
| RBA1-ROLE-M03 | Adopt without validating the object as it is read. | TLA+ fault `adopt-unvalidated`: `AdoptedImageIsValid` violated | A damaged image is adopted. |
| RBA1-ROLE-M04 | Keep the adopted source after a block moves the view to a new root. | TLA+ fault `stale-cache`: `ViewReadsEqualDagReads` violated | A read after the block returns the earlier state's data. |
| RBA1-ROLE-M05 | Let a consensus identity read the RBA1 object. | TLA+ fault `identity-reads-rba1`: `IdentityIsManifestOnly` violated | A state root differs with and without RBA1. |
| RBA1-ROLE-M06 | Write an image in a block publication. | TLA+ fault `image-per-block`: `Rba1WritesWithinGenerationPublications` violated | A block publication carries RBA1 bytes. |
| RBA1-ROLE-M07 | Reclaim a generation while a stream reader reads its image. | TLA+ fault `reclaim-under-reader`: `ReadersReadLiveGenerations` violated | The reader observes reclaimed bytes. |
| RBA1-ROLE-M08 | Restart past a damaged RBA1 object. | TLA+ fault `damaged-falls-through`: `NeverAdmitsDamagedGeneration` violated | Restart admits a generation whose RBA1 object is damaged. |
| RBA1-ROLE-M09 | Carry the previous generation's image into a new generation. | TLA+ fault `carry-forward-image`: `ImagesMatchTheirGeneration` violated | A generation's image differs from the image of its kept state. |
| RBA1-ROLE-M10 | Adopt by physical index generation instead of the kept state. | Rocq `physical_index_adoption_is_refuted` | An adopted read differs from the DAG read at the view's root. |

TLC checks the 13 invariants of the baseline configuration (bounds `MaxStates = 3`, `MaxGenerations = 2`, at most one injected corruption), and each of the nine mutant configurations enables exactly one faulty action and must violate the invariant named above. These rows follow the living-document protocol above: an `RBA1-ROLE-*` status may move from GAP only with its executable target, its control, integration evidence and resource evidence enforced by the repository gate.
