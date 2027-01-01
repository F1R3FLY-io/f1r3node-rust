// Casper metrics sources
pub const CASPER_METRICS_SOURCE: &str = "f1r3fly.casper";
pub const MERGING_METRICS_SOURCE: &str = "f1r3fly.casper.merging";
pub const RUNNING_METRICS_SOURCE: &str = "f1r3fly.casper.running";
pub const BLOCK_RETRIEVER_METRICS_SOURCE: &str = "f1r3fly.casper.block-retriever";
pub const APPROVE_BLOCK_METRICS_SOURCE: &str = "f1r3fly.casper.approve-block";
pub const REPORT_REPLAY_METRICS_SOURCE: &str = "f1r3fly.casper.report-replay";
pub const VALIDATOR_METRICS_SOURCE: &str = "f1r3fly.casper.validator";
pub const RHO_RUNTIME_METRICS_SOURCE: &str = "f1r3fly.casper.rho-runtime";
pub const REPLAY_RHO_RUNTIME_METRICS_SOURCE: &str = "f1r3fly.casper.replay-rho-runtime";
pub const BLOCK_PROCESSOR_METRICS_SOURCE: &str = "f1r3fly.casper.block-processor";
pub const MERGEABLE_CHANNELS_GC_METRICS_SOURCE: &str = "f1r3fly.casper.mergeable-channels-gc";
pub const CREATE_BLOCK_METRICS_SOURCE: &str = "f1r3fly.create-block";
pub const BLOCK_API_METRICS_SOURCE: &str = "f1r3fly.block-api";
pub const DEPLOY_API_METRICS_SOURCE: &str = "f1r3fly.block-api.deploy";
pub const GET_BLOCK_API_METRICS_SOURCE: &str = "f1r3fly.block-api.get-block";
pub const REPORTING_RUNTIME_METRICS_SOURCE: &str = "f1r3fly.rholang.reportingRuntime";

// Casper counter metrics
pub const SNAPSHOT_RETIRED_PARENT_SKIPPED_METRIC: &str = "snapshot.retired_parent.skipped";
pub const BLOCK_HASH_RECEIVED_METRIC: &str = "block.hash.received";
pub const BLOCK_REQUEST_RECEIVED_METRIC: &str = "block.request.received";
pub const BLOCK_REQUESTS_TOTAL_METRIC: &str = "block.requests.total";
pub const BLOCK_REQUESTS_RETRIES_METRIC: &str = "block.requests.retries";
pub const LFS_HORIZON_STALLS_METRIC: &str = "lfs.horizon.stalls";
pub const BLOCK_INGEST_METRICS_SOURCE: &str = "f1r3fly.casper.block-ingest";
pub const BLOCK_INGEST_HELD_METRIC: &str = "block.ingest.held";
pub const BLOCK_INGEST_DISK_ENTRIES_METRIC: &str = "block.ingest.disk-entries";
pub const BLOCK_INGEST_NEEDS_METRIC: &str = "block.ingest.needs";
pub const BLOCK_INGEST_UNCITED_NEEDS_METRIC: &str = "block.ingest.uncited-needs";
pub const BLOCK_INGEST_ROOT_NEEDS_METRIC: &str = "block.ingest.root-needs";
pub const BLOCK_INGEST_REQUESTS_OUTSTANDING_METRIC: &str = "block.ingest.requests.outstanding";
pub const BLOCK_INGEST_EVICTIONS_METRIC: &str = "block.ingest.evictions";
pub const BLOCK_INGEST_DROPPED_METRIC: &str = "block.ingest.dropped";
pub const BLOCK_INGEST_NEEDS_DROPPED_METRIC: &str = "block.ingest.needs.dropped";
pub const BLOCK_INGEST_PRUNED_RESPONSES_METRIC: &str = "block.ingest.pruned-responses";
pub const BLOCK_INGEST_LOCAL_BODY_MISSING_METRIC: &str = "block.ingest.local-body-missing";
pub const BLOCK_INGEST_BELOW_HORIZON_METRIC: &str = "block.ingest.below-horizon";
pub const BLOCK_INGEST_INSERTS_PENDING_METRIC: &str = "block.ingest.inserts-pending";
pub const BLOCK_INGEST_LANE_DROPS_METRIC: &str = "block.ingest.lane-drops";
pub const BLOCK_INGEST_OUTBOUND_DROPS_METRIC: &str = "block.ingest.outbound-drops";
pub const BLOCK_INGEST_PEER_REPUTATION_STRIKES_METRIC: &str =
    "block.ingest.peer-reputation.strikes";
pub const BLOCK_INGEST_PEER_REPUTATION_IGNORED_PEERS_METRIC: &str =
    "block.ingest.peer-reputation.ignored-peers";
pub const BLOCK_INGEST_PEER_REPUTATION_DROPPED_MESSAGES_METRIC: &str =
    "block.ingest.peer-reputation.dropped-messages";
pub const ACTIVE_VALIDATORS_CACHE_SIZE_METRIC: &str = "active-validators-cache.size";
pub const DEPLOYS_IN_SCOPE_SIZE_METRIC: &str = "deploys-in-scope.size";
pub const DEPLOYS_IN_SCOPE_SIG_BYTES_ESTIMATE_METRIC: &str = "deploys-in-scope.sig-bytes-estimate";
pub const BLOCK_INDEX_CACHE_SIZE_METRIC: &str = "block-index-cache.size";
pub const PARENTS_POST_STATE_CACHE_SIZE_METRIC: &str = "parents-post-state-cache.size";
pub const REPLAY_CACHE_ENTRIES_METRIC: &str = "replay-cache.entries";
pub const REPLAY_CACHE_RETAINED_BYTES_METRIC: &str = "replay-cache.retained-bytes";
pub const PROPOSER_QUEUE_PENDING_METRIC: &str = "proposer.queue.pending";
// Issue #24 Track A metric (CLAIM-CASPER-STAGE-METRICS-001, TASK-021-17).
// Histogram: pending propose requests before each take from the queue.
pub const PROPOSER_QUEUE_DEPTH_METRIC: &str = "proposer.queue.depth";
// Issue #24 heartbeat stage metrics (CLAIM-CASPER-STAGE-METRICS-001).
// Counter: heartbeat checks, one per wake or interval tick.
pub const HEARTBEAT_CHECKS_METRIC: &str = "heartbeat.checks";
// Counter: proposals that a heartbeat check triggered.
pub const HEARTBEAT_PROPOSALS_METRIC: &str = "heartbeat.proposals";
// Counter: heartbeat wakes from a new deploy when no propose function reacts to it.
pub const HEARTBEAT_DEPLOY_WAKE_METRIC: &str = "heartbeat.deploy-wake";
// Counter: heartbeat checks run when a timer shortened to the end of the self-propose cooldown fires.
pub const HEARTBEAT_COOLDOWN_RECHECK_METRIC: &str = "heartbeat.cooldown-recheck";
pub const PROPOSER_QUEUE_REJECTED_TOTAL_METRIC: &str = "proposer.queue.rejected.total";
pub const INIT_BLOCK_MESSAGE_QUEUE_PENDING_METRIC: &str = "init.block-message.queue.pending";
pub const INIT_TUPLE_SPACE_QUEUE_PENDING_METRIC: &str = "init.tuple-space.queue.pending";
pub const DAG_BLOCKS_SIZE_METRIC: &str = "dag.blocks.size";
pub const DAG_CHILDREN_INDEX_SIZE_METRIC: &str = "dag.children-index.size";
pub const DAG_HEIGHTS_SIZE_METRIC: &str = "dag.heights.size";
pub const DAG_FINALIZED_BLOCKS_SIZE_METRIC: &str = "dag.finalized-blocks.size";
pub const GENESIS_METRIC: &str = "genesis";
pub const BLOCK_VALIDATION_SUCCESS_METRIC: &str = "block.validation.success";
pub const BLOCK_VALIDATION_FAILED_METRIC: &str = "block.validation.failed";
pub const CASPER_INIT_ATTEMPTS_METRIC: &str = "casper.init.attempts";
pub const CASPER_INIT_RETRY_NO_APPROVED_BLOCK_METRIC: &str = "casper.init.retry.no-approved-block";
pub const CASPER_INIT_APPROVED_BLOCK_RECEIVED_METRIC: &str = "casper.init.approved-block.received";
pub const CASPER_INIT_TRANSITION_TO_RUNNING_METRIC: &str = "casper.init.transition-to-running";
pub const ALLOCATOR_TRIM_TOTAL_METRIC: &str = "allocator.trim.total";
pub const BLOCK_PROCESSING_PARALLEL_LIMIT_METRIC: &str = "block-processing.parallel-limit";
pub const BLOCK_PROCESSING_ACTIVE_METRIC: &str = "block-processing.active";
pub const BLOCK_PROCESSING_QUEUE_PENDING_METRIC: &str = "block-processing.queue.pending";
pub const BLOCK_PROCESSING_IN_FLIGHT_METRIC: &str = "block-processing.in-flight";
pub const BLOCK_PROCESSING_IN_FLIGHT_OLDEST_AGE_METRIC: &str =
    "block-processing.in-flight.oldest-age-seconds";
// TODO: Port MergeableChannelsGC metric when PR #367 is merged
// See: https://github.com/F1R3FLY-io/f1r3node/pull/367
// pub const MERGEABLE_CHANNELS_GC_DELETED_METRIC: &str = "mergeable.channels.gc.deleted";

// Casper timer metrics (recorded as histograms with _seconds suffix)
pub const BLOCK_PROCESSING_VALIDATION_SETUP_TIME_METRIC: &str =
    "block.processing.stage.validation-setup.time";
pub const BLOCK_VALIDATION_TIME_METRIC: &str = "block.validation.time";
pub const BLOCK_PROCESSING_STORAGE_TIME_METRIC: &str = "block.processing.stage.storage.time";
pub const BLOCK_INTEGRITY_REJECTED_METRIC: &str = "block.integrity.rejected";
pub const BLOCK_PROCESSING_REPLAY_TIME_METRIC: &str = "block.processing.stage.replay.time";
pub const BLOCK_PROCESSING_PARENTS_POST_STATE_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.time";
pub const BLOCK_FACTS_CACHE_CLEARED_METRIC: &str = "block-facts.cache.cleared";
pub const DAG_MERGE_COMPUTE_TRIE_ACTIONS_TIME_METRIC: &str = "dag.merge.compute-trie-actions.time";
pub const DAG_MERGE_APPLY_TRIE_ACTIONS_TIME_METRIC: &str = "dag.merge.apply-trie-actions.time";
pub const DAG_MERGE_BRANCHES_TIME_METRIC: &str = "dag.merge.branches.time";
pub const DAG_MERGE_CONFLICTS_MAP_TIME_METRIC: &str = "dag.merge.conflicts-map.time";
pub const DAG_MERGE_REJECTION_OPTIONS_TIME_METRIC: &str = "dag.merge.rejection-options.time";
pub const DAG_MERGE_REJECTION_GREEDY_GROUPS_METRIC: &str = "dag.merge.rejection-greedy-groups";
pub const DAG_MERGE_REJECTION_SELECTION_TIME_METRIC: &str = "dag.merge.rejection-selection.time";
pub const DAG_MERGE_RELATION_ITEMS_METRIC: &str = "dag.merge.relation.items";
pub const DAG_MERGE_RELATION_BRANCHES_METRIC: &str = "dag.merge.relation.branches";
pub const DAG_MERGE_CONFLICT_EDGES_METRIC: &str = "dag.merge.conflict.edges";
pub const DAG_MERGE_REJECTION_OPTIONS_METRIC: &str = "dag.merge.rejection.options";
pub const DAG_MERGE_STATE_APPLICATION_ACTIONS_METRIC: &str = "dag.merge.state-application.actions";
pub const DAG_MERGE_REJECTED_NUMBER_CELL_WITHOUT_CREATOR_METRIC: &str =
    "dag.merge.rejected.number-cell-without-creator";
pub const BLOCK_INDEX_CREATED_CELL_LINK_METRIC: &str = "block-index.created-cell-link";
pub const BLOCK_REPLAY_SYSDEPLOY_EVAL_TIME_METRIC: &str = "block.replay.sysdeploy.eval.time";
pub const BLOCK_REPLAY_SYSDEPLOY_CHECK_TIME_METRIC: &str = "block.replay.sysdeploy.check.time";
pub const BLOCK_REPLAY_RUNTIME_LOCK_WAIT_TIME_METRIC: &str = "block.replay.runtime.lock-wait.time";
pub const BLOCK_REPLAY_RUNTIME_REPORTING_DEFERRED_METRIC: &str =
    "block.replay.runtime.reporting-deferred";
pub const BLOCK_REPLAY_RUNTIME_EXECUTE_TIME_METRIC: &str = "block.replay.runtime.execute.time";
pub const BLOCK_REPLAY_RUNTIME_SAVE_MERGEABLE_TIME_METRIC: &str =
    "block.replay.runtime.save-mergeable.time";
pub const CASPER_INIT_TIME_TO_APPROVED_BLOCK_METRIC: &str = "casper.init.time-to-approved-block";
pub const CASPER_INIT_TIME_TO_RUNNING_METRIC: &str = "casper.init.time-to-running";

// Casper record/histogram metrics
pub const BLOCK_SIZE_METRIC: &str = "block.size";
pub const BLOCK_ARRIVAL_DEPTH_METRIC: &str = "block.arrival.depth";
pub const BLOCK_ARRIVED_UNCITABLE_METRIC: &str = "block.arrived-uncitable";
pub const BLOCK_DOWNLOAD_END_TO_END_TIME_METRIC: &str = "block.download.end-to-end-time";
pub const BLOCK_REPLAY_PHASE_RESET_TIME_METRIC: &str = "block.replay.phase.reset.time";
pub const V7_ENVELOPE_TIME_METRIC: &str = "v7.envelope.time";
pub const V7_BLOCK_EXECUTION_TIME_METRIC: &str = "v7.block.execution.time";
pub const V7_BLOCK_ENVELOPES_METRIC: &str = "v7.block.envelopes";
pub const SEAL_ATTRIBUTION_TIME_METRIC: &str = "accounting.seal-attribution.time";
pub const SEAL_ATTRIBUTION_SPANS_METRIC: &str = "accounting.seal-attribution.spans";
pub const BLOCK_REPLAY_PHASE_USER_DEPLOYS_TIME_METRIC: &str =
    "block.replay.phase.user-deploys.time";
pub const BLOCK_REPLAY_PHASE_SYSTEM_DEPLOYS_TIME_METRIC: &str =
    "block.replay.phase.system-deploys.time";
pub const BLOCK_REPLAY_PHASE_CREATE_CHECKPOINT_TIME_METRIC: &str =
    "block.replay.phase.create-checkpoint.time";
pub const BLOCK_REPLAY_PHASE_RESET_CALLS_METRIC: &str = "block.replay.phase.reset.calls";
pub const BLOCK_REPLAY_PHASE_USER_DEPLOYS_WORK_METRIC: &str =
    "block.replay.phase.user-deploys.work";
pub const BLOCK_REPLAY_PHASE_SYSTEM_DEPLOYS_WORK_METRIC: &str =
    "block.replay.phase.system-deploys.work";
pub const BLOCK_REPLAY_PHASE_CREATE_CHECKPOINT_CALLS_METRIC: &str =
    "block.replay.phase.create-checkpoint.calls";
pub const BLOCK_REPLAY_SYSDEPLOY_CHECKPOINT_MERGEABLE_TIME_METRIC: &str =
    "block.replay.sysdeploy.checkpoint-mergeable.time";
pub const BLOCK_REPLAY_SYSDEPLOY_RIG_TIME_METRIC: &str = "block.replay.sysdeploy.rig.time";
pub const BLOCK_REPLAY_SYSDEPLOY_EVAL_EVALUATE_SOURCE_TIME_METRIC: &str =
    "block.replay.sysdeploy.eval.evaluate-source.time";
pub const BLOCK_REPLAY_SYSDEPLOY_EVAL_CONSUME_RESULT_TIME_METRIC: &str =
    "block.replay.sysdeploy.eval.consume-result.time";

// Per-step breakdown of `compute_parents_post_state`'s full-merge path. The
// outer stage histogram (`…parents-post-state.time`) dominates block cost in
// sustained-load soaks while the `dag.merge.*` buckets stay small (issue #24);
// these attribute the gap. `merge-call` times the `dag_merger::merge` call
// alone — the prior-rejection-counts walk is timed separately, and the
// settled-sig probe closures invoked from inside the merge are surfaced by
// the wrapper counters below.
pub const PARENTS_POST_STATE_CACHE_LOOKUP_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.cache-lookup.time";
pub const PARENTS_POST_STATE_FLOOR_DERIVE_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.floor-derive.time";
pub const PARENTS_POST_STATE_BASE_HOLDS_FLOOR_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.base-holds-floor.time";
pub const PARENTS_POST_STATE_BASE_LINEAGE_WALK_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.base-lineage-walk.time";
pub const PARENTS_POST_STATE_COLLECT_ANCESTORS_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.collect-ancestors.time";
pub const PARENTS_POST_STATE_ENSURE_MERGEABLE_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.ensure-mergeable.time";
pub const PARENTS_POST_STATE_PRIOR_REJECTION_COUNTS_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.prior-rejection-counts.time";
pub const PARENTS_POST_STATE_MERGE_CALL_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.merge-call.time";
pub const PARENTS_POST_STATE_POST_MERGE_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.post-merge.time";
pub const PARENTS_POST_STATE_SETTLED_PROBE_CALLS_METRIC: &str =
    "block.processing.stage.parents-post-state.settled-probe.wrapper.calls";
pub const PARENTS_POST_STATE_SETTLED_PROBE_TIME_NS_METRIC: &str =
    "block.processing.stage.parents-post-state.settled-probe.wrapper.time-ns";
// The batched settled-sig index (CLAIM-FINALITY-001): one lineage walk per
// merge replaces the per-sig probe walks; these time that build and record
// its depth. The wrapper counters above keep running — after the batching
// they measure set-membership lookups, which is the before/after evidence.
pub const PARENTS_POST_STATE_SETTLED_INDEX_BUILD_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.settled-index.build.time";
pub const PARENTS_POST_STATE_SETTLED_INDEX_BLOCKS_METRIC: &str =
    "block.processing.stage.parents-post-state.settled-index.blocks";
// The floor probe's per-floor lazy builds, kept separate from the base
// index above so the two walks stay individually attributable.
pub const PARENTS_POST_STATE_SETTLED_FLOOR_INDEX_BUILD_TIME_METRIC: &str =
    "block.processing.stage.parents-post-state.settled-floor-index.build.time";
pub const PARENTS_POST_STATE_SETTLED_FLOOR_INDEX_BLOCKS_METRIC: &str =
    "block.processing.stage.parents-post-state.settled-floor-index.blocks";

// Wrapper counters surfacing the unaccounted overhead inside
// `evaluate_system_source` (env build + rand clone + post-evaluate fixup) and
// `eval_system_deploy` (everything outside the two phase histograms above).
// Time is accumulated in nanoseconds; calls counter increments once per call.
pub const EVALUATE_SOURCE_WRAPPER_CALLS_METRIC: &str =
    "block.replay.sysdeploy.eval.evaluate-source.wrapper.calls";
pub const EVALUATE_SOURCE_WRAPPER_TIME_NS_METRIC: &str =
    "block.replay.sysdeploy.eval.evaluate-source.wrapper.time_ns";
pub const EVAL_SYSTEM_DEPLOY_WRAPPER_CALLS_METRIC: &str =
    "block.replay.sysdeploy.eval.wrapper.calls";
pub const EVAL_SYSTEM_DEPLOY_WRAPPER_TIME_NS_METRIC: &str =
    "block.replay.sysdeploy.eval.wrapper.time_ns";

// Per-deploy replay breakdown metrics
pub const BLOCK_REPLAY_DEPLOY_RIG_TIME_METRIC: &str = "block.replay.deploy.rig.time";
pub const BLOCK_REPLAY_DEPLOY_PRECHARGE_TIME_METRIC: &str = "block.replay.deploy.precharge.time";
pub const BLOCK_REPLAY_DEPLOY_EVALUATE_TIME_METRIC: &str = "block.replay.deploy.evaluate.time";
pub const BLOCK_REPLAY_DEPLOY_REFUND_TIME_METRIC: &str = "block.replay.deploy.refund.time";
pub const BLOCK_REPLAY_DEPLOY_DISCARD_EVENT_LOG_TIME_METRIC: &str =
    "block.replay.deploy.discard-event-log.time";
pub const BLOCK_REPLAY_DEPLOY_CHECK_REPLAY_DATA_TIME_METRIC: &str =
    "block.replay.deploy.check-replay-data.time";

// Per-deploy play (propose) breakdown metrics — mirrors the replay ones above,
// minus rig/discard-event-log/check-replay-data which have no play-path equivalent.
pub const BLOCK_PLAY_DEPLOY_PRECHARGE_TIME_METRIC: &str = "block.play.deploy.precharge.time";
pub const BLOCK_PLAY_DEPLOY_EVALUATE_TIME_METRIC: &str = "block.play.deploy.evaluate.time";
pub const BLOCK_PLAY_DEPLOY_REFUND_TIME_METRIC: &str = "block.play.deploy.refund.time";

// Runtime spawn timing metrics
pub const RUNTIME_SPAWN_TIME_METRIC: &str = "runtime.spawn.time";
pub const RUNTIME_SPAWN_REPLAY_TIME_METRIC: &str = "runtime.spawn-replay.time";
pub const RUNTIME_SPAWN_REPLAY_CALLS_METRIC: &str = "runtime.spawn-replay.calls";

// Block validation step time metrics (7 variants)
pub const BLOCK_VALIDATION_STEP_BLOCK_SUMMARY_TIME_METRIC: &str =
    "block.validation.step.block-summary.time";
pub const BLOCK_VALIDATION_STEP_CHECKPOINT_TIME_METRIC: &str =
    "block.validation.step.checkpoint.time";
pub const BLOCK_VALIDATION_STEP_BONDS_CACHE_TIME_METRIC: &str =
    "block.validation.step.bonds-cache.time";
pub const BLOCK_VALIDATION_STEP_NEGLECTED_EQUIVOCATION_TIME_METRIC: &str =
    "block.validation.step.neglected-equivocation.time";
pub const BLOCK_VALIDATION_STEP_PHLO_PRICE_TIME_METRIC: &str =
    "block.validation.step.phlo-price.time";
pub const BLOCK_VALIDATION_STEP_SIMPLE_EQUIVOCATION_TIME_METRIC: &str =
    "block.validation.step.simple-equivocation.time";

// Sub-step breakdown of `play_exploratory_par` — runtime reset, Rholang
// injection, and result collection. Used by `compute_bonds` and
// `get_active_validators`.
pub const BONDS_CACHE_RESET_TIME_METRIC: &str = "bonds-cache.reset.time";
pub const BONDS_CACHE_INJ_TIME_METRIC: &str = "bonds-cache.inj.time";
pub const BONDS_CACHE_GET_DATA_TIME_METRIC: &str = "bonds-cache.get-data.time";

// `dag_merger::merge` rejection-expansion: walks DAG descendants of rejected
// source blocks and rebuilds `to_merge`. The counter increments when the
// expansion path actually fires (any descendants in scope).
pub const DAG_MERGE_REJECTION_EXPANSION_TIME_METRIC: &str = "dag.merge.rejection-expansion.time";
pub const DAG_MERGE_REJECTION_EXPANSION_FIRED_METRIC: &str = "dag.merge.rejection-expansion.fired";

// `compute_parents_post_state` internal breakdown.
pub const COMPUTE_PARENTS_POST_STATE_FETCH_TIME_METRIC: &str =
    "compute-parents-post-state.fetch.time";
pub const COMPUTE_PARENTS_POST_STATE_BUFFER_ADMITS_TIME_METRIC: &str =
    "compute-parents-post-state.buffer-admits.time";

// `Validate::block_summary` sub-step breakdown.
pub const BLOCK_VALIDATION_BLOCK_HASH_TIME_METRIC: &str = "block.validation.block-hash.time";
pub const BLOCK_VALIDATION_TIMESTAMP_TIME_METRIC: &str = "block.validation.timestamp.time";
pub const BLOCK_VALIDATION_DEPLOYS_SHARD_IDENTIFIER_TIME_METRIC: &str =
    "block.validation.deploys-shard-identifier.time";
pub const BLOCK_VALIDATION_REPEAT_DEPLOY_TIME_METRIC: &str = "block.validation.repeat-deploy.time";
pub const REPEAT_DEPLOY_PARENTS_TIME_METRIC: &str = "block.validation.repeat-deploy.parents.time";
pub const REPEAT_DEPLOY_REJECTED_SIGS_TIME_METRIC: &str =
    "block.validation.repeat-deploy.rejected-sigs.time";
pub const REPEAT_DEPLOY_RETRY_GATE_TIME_METRIC: &str =
    "block.validation.repeat-deploy.retry-gate.time";
pub const REPEAT_DEPLOY_CARRIER_WATERMARK_TIME_METRIC: &str =
    "block.validation.repeat-deploy.carrier.watermark.time";
pub const REPEAT_DEPLOY_CARRIER_PROBES_TIME_METRIC: &str =
    "block.validation.repeat-deploy.carrier.probes.time";
pub const REPEAT_DEPLOY_ANCESTOR_SCAN_TIME_METRIC: &str =
    "block.validation.repeat-deploy.ancestor-scan.time";
pub const REPEAT_DEPLOY_CARRIER_WATERMARK_ENGAGED_METRIC: &str =
    "block.validation.repeat-deploy.carrier.watermark-engaged";
pub const REPEAT_DEPLOY_CARRIER_WATERMARK_NOT_READY_METRIC: &str =
    "block.validation.repeat-deploy.carrier.watermark-not-ready";
pub const REPEAT_DEPLOY_CARRIER_INDEX_ABSENCE_METRIC: &str =
    "block.validation.repeat-deploy.carrier.index-absence";
pub const REPEAT_DEPLOY_CARRIER_INDEX_HIT_METRIC: &str =
    "block.validation.repeat-deploy.carrier.index-hit";
pub const REPEAT_DEPLOY_CARRIER_INDEX_READ_FAILURE_METRIC: &str =
    "block.validation.repeat-deploy.carrier.index-read-failure";
pub const REPEAT_DEPLOY_CARRIER_FALLBACK_SCAN_METRIC: &str =
    "block.validation.repeat-deploy.carrier.fallback-scan";
pub const REPEAT_DEPLOY_CARRIER_ROW_READS_METRIC: &str =
    "block.validation.repeat-deploy.carrier.row-reads";
pub const REPEAT_DEPLOY_ANCESTOR_METADATA_VISITS_METRIC: &str =
    "block.validation.repeat-deploy.ancestor.metadata-visits";
pub const REPEAT_DEPLOY_ANCESTOR_BODY_READS_METRIC: &str =
    "block.validation.repeat-deploy.ancestor.body-reads";
pub const BLOCK_VALIDATION_BLOCK_NUMBER_TIME_METRIC: &str = "block.validation.block-number.time";
pub const BLOCK_VALIDATION_FUTURE_TRANSACTION_TIME_METRIC: &str =
    "block.validation.future-transaction.time";
pub const BLOCK_VALIDATION_TRANSACTION_EXPIRATION_TIME_METRIC: &str =
    "block.validation.transaction-expiration.time";
pub const BLOCK_VALIDATION_TIME_BASED_EXPIRATION_TIME_METRIC: &str =
    "block.validation.time-based-expiration.time";
pub const BLOCK_VALIDATION_JUSTIFICATION_FOLLOWS_TIME_METRIC: &str =
    "block.validation.justification-follows.time";
pub const BLOCK_VALIDATION_PARENTS_TIME_METRIC: &str = "block.validation.parents.time";
pub const BLOCK_VALIDATION_SEQUENCE_NUMBER_TIME_METRIC: &str =
    "block.validation.sequence-number.time";
pub const BLOCK_VALIDATION_JUSTIFICATION_REGRESSIONS_TIME_METRIC: &str =
    "block.validation.justification-regressions.time";

// `block_creator::create` (proposer) phase breakdown.
pub const BLOCK_CREATOR_PREPARE_USER_DEPLOYS_TIME_METRIC: &str =
    "block-creator.prepare-user-deploys.time";
pub const BLOCK_CREATOR_COMPUTE_PARENTS_POST_STATE_TIME_METRIC: &str =
    "block-creator.compute-parents-post-state.time";
pub const BLOCK_CREATOR_COMPUTE_DEPLOYS_CHECKPOINT_TIME_METRIC: &str =
    "block-creator.compute-deploys-checkpoint.time";
pub const BLOCK_CREATOR_PACKAGE_BLOCK_TIME_METRIC: &str = "block-creator.package-block.time";
pub const BLOCK_CREATOR_PACKED_BLOCK_BYTES_METRIC: &str = "block-creator.packed-block.bytes";
pub const BLOCK_CREATOR_TOTAL_TIME_METRIC: &str = "block-creator.total.time";
// Issue #24 high-phase stage metrics (CLAIM-CASPER-STAGE-METRICS-001).
// Counter: ordinary deploy candidates that a block left out (cap or bytes).
pub const BLOCK_CREATOR_ORDINARY_DEPLOYS_DEFERRED_METRIC: &str =
    "block-creator.ordinary-deploys.deferred";
// Counter: deploy preparations with the ordinary lane disabled.
pub const BLOCK_CREATOR_ORDINARY_LANE_DISABLED_METRIC: &str =
    "block-creator.ordinary-lane.disabled";
// Counter: proposals skipped because the block would be empty.
pub const BLOCK_CREATOR_EMPTY_BLOCK_SKIPPED_METRIC: &str = "block-creator.empty-block.skipped";
// Counter: block builds that go ahead with no user deploys (heartbeat lane or
// system deploys only).
pub const BLOCK_CREATOR_EMPTY_BLOCK_BUILT_METRIC: &str = "block-creator.empty-block.built";
// Histogram: age of each user deploy when a block selects it, from the deploy
// timestamp to the block creation time, in seconds.
pub const DEPLOY_SELECTION_AGE_TIME_METRIC: &str = "deploy.selection.age.time";
// Issue #24 Track A metrics (CLAIM-CASPER-STAGE-METRICS-001, TASK-021-17).
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_FRESH_LOCAL_METRIC: &str =
    "block-creator.deploy-admission.fresh-local";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_OLDEST_FRESH_AGE_MS_METRIC: &str =
    "block-creator.deploy-admission.oldest-fresh-age-ms";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_IN_SCOPE_LOCAL_METRIC: &str =
    "block-creator.deploy-admission.in-scope-local";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_STRANDED_IN_SCOPE_METRIC: &str =
    "block-creator.deploy-admission.stranded-in-scope";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_OLDEST_IN_SCOPE_AGE_MS_METRIC: &str =
    "block-creator.deploy-admission.oldest-in-scope-age-ms";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_ALREADY_IN_SCOPE_METRIC: &str =
    "block-creator.deploy-admission.already-in-scope";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_ORDINARY_METRIC: &str =
    "block-creator.deploy-admission.selected-ordinary";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_RETRY_METRIC: &str =
    "block-creator.deploy-admission.selected-retry";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_IN_SCOPE_RECOVERY_METRIC: &str =
    "block-creator.deploy-admission.selected-in-scope-recovery";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_USER_BYTES_METRIC: &str =
    "block-creator.deploy-admission.selected-user-bytes";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_DEFERRED_USER_BYTES_METRIC: &str =
    "block-creator.deploy-admission.deferred-user-bytes";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_USER_BYTE_BUDGET_METRIC: &str =
    "block-creator.deploy-admission.user-byte-budget";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_BYTE_CAP_HIT_METRIC: &str =
    "block-creator.deploy-admission.byte-cap-hit";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_FALLBACK_ENABLED_METRIC: &str =
    "block-creator.deploy-admission.fallback-enabled";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_FALLBACK_CAP_METRIC: &str =
    "block-creator.deploy-admission.fallback-cap";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_BACKPRESSURE_METRIC: &str =
    "block-creator.deploy-admission.backpressure";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_CAP_SOURCE_METRIC: &str =
    "block-creator.deploy-admission.cap-source";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_IN_SCOPE_RECOVERY_CAP_SOURCE_METRIC: &str =
    "block-creator.deploy-admission.in-scope-recovery-cap-source";
// Counters: one ordinary-cap decision per admission, by cap source (CLAIM-CASPER-STAGE-METRICS-001).
pub const BLOCK_CREATOR_CAP_SOURCE_NORMAL_METRIC: &str =
    "block-creator.deploy-admission.cap-source.normal";
pub const BLOCK_CREATOR_CAP_SOURCE_BASE_METRIC: &str =
    "block-creator.deploy-admission.cap-source.base";
pub const BLOCK_CREATOR_CAP_SOURCE_BACKLOG_METRIC: &str =
    "block-creator.deploy-admission.cap-source.backlog";
pub const BLOCK_CREATOR_CAP_SOURCE_SOFT_BACKLOG_METRIC: &str =
    "block-creator.deploy-admission.cap-source.soft-backlog";
pub const BLOCK_CREATOR_CAP_SOURCE_SOFT_STALLED_METRIC: &str =
    "block-creator.deploy-admission.cap-source.soft-stalled";
pub const BLOCK_CREATOR_CAP_SOURCE_STALE_METRIC: &str =
    "block-creator.deploy-admission.cap-source.stale";
pub const BLOCK_CREATOR_CAP_SOURCE_HARD_METRIC: &str =
    "block-creator.deploy-admission.cap-source.hard";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_DAG_TIP_METRIC: &str =
    "block-creator.deploy-admission.dag-tip";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_LFB_METRIC: &str =
    "block-creator.deploy-admission.last-finalized";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_LFB_LAG_METRIC: &str =
    "block-creator.deploy-admission.lfb-lag";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_PROGRESS_NEW_SIGS_METRIC: &str =
    "block-creator.deploy-admission.progress-new-sigs";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_PROGRESS_RECYCLED_SIGS_METRIC: &str =
    "block-creator.deploy-admission.progress-recycled-sigs";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_SIGNATURE_STALE_METRIC: &str =
    "block-creator.deploy-admission.signature-stale";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_BLOCK_TIME_STALE_METRIC: &str =
    "block-creator.deploy-admission.block-time-stale";
pub const BLOCK_CREATOR_DEPLOY_ADMISSION_MISSING_PROGRESS_METADATA_METRIC: &str =
    "block-creator.deploy-admission.missing-progress-metadata";

// Finalization pipeline.
pub const CLIQUE_ORACLE_COMPUTE_TIME_METRIC: &str = "clique-oracle.compute.time";

// Counter incremented every time `compute_parents_post_state` refuses to build
// a merge because the finalized-floor distance exceeded the deterministic
// backstop (`MAX_FLOOR_DISTANCE_BLOCKS`). Unlike the former silent
// single-parent fallback (which dropped every non-max parent's writes), this
// now returns an `Err` so the proposer parks/retries and a validator rejects
// the over-distance block deterministically — never a lossy substitution.
pub const MERGE_SCOPE_BACKSTOP_ERROR_METRIC: &str =
    "compute-parents-post-state.merge-scope-backstop.error";

// Histogram of the finalized-floor distance Δ = num(maxParent) − num(floor)
// observed per multi-parent merge. This is the deterministic quantity the
// backstop keys on and the ratchet driver we bound; watching its distribution
// is how an operator sees finality lag before it approaches the backstop.
pub const FLOOR_DISTANCE_METRIC: &str = "compute-parents-post-state.floor-distance";
pub const FLOOR_PACING_ENGAGED_METRIC: &str = "block-creator.floor-pacing-engaged";

// Histogram of the merge scope size (|visible_blocks| in the unfinalized band).
// Demoted from a reject condition to an observability metric: unlike the floor
// distance, the scope size is NOT node-deterministic (it depends on branch
// width in each node's view), so it must never gate admission — a divergent
// gate would fork. Kept as a metric to watch merge cost.
pub const MERGE_SCOPE_SIZE_METRIC: &str = "compute-parents-post-state.merge-scope-size";

// Counter of clique-oracle (`ft_witnessed`) calls made while deriving a parent
// frontier. This is the expensive-per-step quantity the frontier cache exists
// to bound; under the fix it is amortized O(1) per merge (up-walk over the
// finality advance) instead of O(Δ) (full down-walk of the unfinalized band).
pub const FLOOR_WALK_ORACLE_CALLS_METRIC: &str = "finality.floor.walk.oracle-calls";

// Histogram of the finality advance resolved by one warm frontier up-walk —
// how many blocks the cached pivot moved up under the larger snapshot. Its sum
// telescopes to the spine length, which is why the up-walk is amortized O(1).
pub const FLOOR_FRONTIER_ADVANCE_METRIC: &str = "finality.floor.frontier.advance";

// Counter: warm frontier path taken (cached pivot present, guards passed).
pub const FLOOR_FRONTIER_CACHE_HIT_METRIC: &str = "finality.floor.frontier.cache-hit";

// Counter: cold frontier path taken (no cached pivot, or a guard tripped).
pub const FLOOR_FRONTIER_CACHE_MISS_METRIC: &str = "finality.floor.frontier.cache-miss";

// Counter: the warm up-walk was abandoned for the cold down-walk because the
// committee (corresponding weight map) changed across the band or the pivot no
// longer finalized over the larger snapshot — the L-ANC / L-SNAP premises that
// make warm == cold. Falling back keeps the frontier transparent (identical to
// the cold walk); a nonzero rate flags bonding activity in the finality band.
pub const FLOOR_INCREMENTAL_GUARD_FALLBACK_METRIC: &str =
    "finality.floor.frontier.incremental-guard-fallback";

// Counter: the containment gate refused a streak of strictly rising derived
// floors against one pinned LFB — the shard is finalizing state this node
// settled differently: a finality DIVERGENCE. The most severe event the
// finalizer can observe; alert on any nonzero value.
pub const FINALITY_DIVERGENCE_DETECTED_METRIC: &str = "finality.divergence.detected";
// Issue #24 finalizer stage metrics (CLAIM-CASPER-STAGE-METRICS-001).
// Histogram: one sample per finalizer cycle, timeouts included.
pub const FINALIZER_RUN_TIME_METRIC: &str = "finalizer.run.time";
// Counter: cycles that returned an error.
pub const FINALIZER_RUN_FAILURES_METRIC: &str = "finalizer.run.failures";
// Counter: cycles abandoned by the finalizer's backstop compute timeout.
pub const FINALIZER_RUN_TIMEOUTS_METRIC: &str = "finalizer.run.timeouts";
pub const FINALIZER_CURSOR_YIELDS_METRIC: &str = "finalizer.cursor.yields";
pub const FINALIZER_CURSOR_RESUMES_METRIC: &str = "finalizer.cursor.resumes";
pub const FINALIZER_CURSOR_INVALIDATIONS_METRIC: &str = "finalizer.cursor.invalidations";
pub const FINALIZER_CURSOR_FREEZES_METRIC: &str = "finalizer.cursor.freezes";
pub const COMMIT_LFB_REFUSALS_METRIC: &str = "finalizer.commit.refusals";
pub const COMMIT_LFB_ALIN_VIOLATIONS_METRIC: &str = "finalizer.commit.alin-violations";
pub const V7_VOID_BLOCKS_METRIC: &str = "v7.void-blocks";
pub const V7_LINEARIZER_ALIN_HOLDS_METRIC: &str = "v7.linearizer.alin-holds";
pub const V7_LINEARIZER_ADVANCE_TIME_METRIC: &str = "v7.linearizer.advance.time";
pub const FINALIZATION_EVENTS_REPLAYED_METRIC: &str = "finalizer.events.replayed";
// Counter: cycles that ended with a trigger pending, so another cycle follows.
pub const FINALIZER_RUN_RERUNS_METRIC: &str = "finalizer.run.reruns";
// Counter: triggers that arrived while a finalizer run was in progress.
pub const FINALIZER_RUN_QUEUED_METRIC: &str = "finalizer.run.queued";

// `BlockDagKeyValueStorage::insert`.
pub const DAG_INSERT_TIME_METRIC: &str = "dag.insert.time";

// Counter incremented on every `is_mergeable_channel` call (every channel
// produce/consume during deploy execution).
pub const IS_MERGEABLE_CHANNEL_CALLS_METRIC: &str = "is-mergeable-channel.calls";

// Network gossip timings (currently unused; reserved for future wiring on
// proposer broadcast and peer-side message-buffer pickup).
pub const BLOCK_BROADCAST_TIME_METRIC: &str = "block.broadcast.time";
pub const BLOCK_RECEIVE_BUFFER_TIME_METRIC: &str = "block.receive-buffer.time";

// Mergeable-channels GC pass timing.
pub const MERGEABLE_CHANNELS_GC_TIME_METRIC: &str = "mergeable-channels.gc.time";

// Casper tracing span names
pub const DEPLOY_SPAN: &str = "deploy";
pub const GET_BLOCK_SPAN: &str = "get-block";
pub const CREATE_BLOCK_SPAN: &str = "create-block";
pub const DO_PROPOSE_SPAN: &str = "do-propose";
pub const COMPUTE_STATE_SPAN: &str = "compute-state";
pub const PLAY_DEPLOYS_SPAN: &str = "play-deploys";
pub const COMPUTE_GENESIS_SPAN: &str = "compute-genesis";
pub const PRECHARGE_SPAN: &str = "precharge";
pub const REFUND_SPAN: &str = "refund";
pub const USER_DEPLOY_SPAN: &str = "user-deploy";
pub const PLAY_DEPLOY_SPAN: &str = "play-deploy";
pub const EVALUATE_SYSTEM_SOURCE_SPAN: &str = "evaluate-system-source";
pub const CONSUME_SYSTEM_RESULT_SPAN: &str = "consume-system-result";
pub const REPLAY_COMPUTE_STATE_SPAN: &str = "replay-compute-state";
pub const REPLAY_DEPLOY_SPAN: &str = "replay-deploy";
pub const REPLAY_SYS_DEPLOY_SPAN: &str = "replay-sys-deploy";
pub const CREATE_CHECKPOINT_SPAN: &str = "create-checkpoint";
pub const REPLAY_SYSTEM_DEPLOY_SPAN: &str = "replay-system-deploy";
pub const COMPUTE_MAX_CLIQUE_WEIGHT_SPAN: &str = "compute-max-clique-weight";
pub const NORMALIZED_FAULT_TOLERANCE_SPAN: &str = "normalized-fault-tolerance";

// Issue #24 proposal and lifecycle stage metrics (CLAIM-CASPER-STAGE-METRICS-001).
// Histograms in seconds: the four steps of one proposal.
pub const PROPOSER_CONSTRAINTS_TIME_METRIC: &str = "proposer.constraints.time";
pub const PROPOSER_CREATE_TIME_METRIC: &str = "proposer.create.time";
pub const PROPOSER_VALIDATE_TIME_METRIC: &str = "proposer.validate.time";
pub const PROPOSER_EFFECT_TIME_METRIC: &str = "proposer.effect.time";
// Histograms in seconds: one deploy-lifecycle settle per finalizer cycle, and
// the carrier prune, which runs only on a cycle that advanced the LFB.
pub const DEPLOY_LIFECYCLE_SETTLE_TIME_METRIC: &str = "deploy-lifecycle.settle.time";
pub const DEPLOY_LIFECYCLE_CARRIER_PRUNE_TIME_METRIC: &str = "deploy-lifecycle.carrier-prune.time";
// Counter: pool copies of terminal deploys whose removal failed; each is
// retried on the next finalizer cycle.
pub const DEPLOY_LIFECYCLE_RELEASE_FAILURES_METRIC: &str = "deploy-lifecycle.release.failures";
// Counter: open lifecycle rows a settle could not decide because of an error;
// each is retried by the next settle.
pub const DEPLOY_LIFECYCLE_SETTLE_ROW_FAILURES_METRIC: &str =
    "deploy-lifecycle.settle.row-failures";
pub const DEPLOY_ADMISSION_REFUSED_METRIC: &str = "deploy-admission.refused";

// Validator recovery. Gauges: 1 while this node's validator recovers, and the
// stake that has committed to its recovery.
pub const RECOVERY_RECOVERING_METRIC: &str = "validator-recovery.recovering";
pub const RECOVERY_COMMITTED_STAKE_METRIC: &str = "validator-recovery.committed-stake";
// Counters: intents this node sent; intents it received, labelled `outcome`
// kept or refused; commitments its blocks made; recoveries it signed; blocks
// that met a held block of their sender at their sequence number on another
// line; false commitments it kept proof of.
pub const RECOVERY_INTENTS_SENT_METRIC: &str = "validator-recovery.intents.sent";
pub const RECOVERY_INTENTS_RECEIVED_METRIC: &str = "validator-recovery.intents.received";
pub const RECOVERY_COMMITMENTS_MADE_METRIC: &str = "validator-recovery.commitments.made";
pub const RECOVERY_COMPLETED_METRIC: &str = "validator-recovery.completed";
pub const RECOVERY_SEPARATED_LINES_METRIC: &str = "validator-recovery.separated-lines";
pub const RECOVERY_LIES_KEPT_METRIC: &str = "validator-recovery.lies-kept";

pub fn register_zero_series() {
    for name in [
        V7_LINEARIZER_ALIN_HOLDS_METRIC,
        COMMIT_LFB_ALIN_VIOLATIONS_METRIC,
    ] {
        metrics::counter!(name, "source" => CASPER_METRICS_SOURCE).increment(0);
    }
}
