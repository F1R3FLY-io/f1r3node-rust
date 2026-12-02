// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the imports
// of the retired production limits go. It was:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/production_limits.rs | sed -n '1,30p'
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
use models::rust::phlo_wire::PhloWireLimits;
use rholang::rust::interpreter::accounting::native_phlo_rules::{
    NativeBudgetTraceLimits, NativePhloRegionLimits,
};
use rholang::rust::interpreter::accounting::{
    NativeOperationJournalLimits, NativeOperationTraceLimits, NativeRecordingWireLimits,
};

const V6_NATIVE_PATH_SEGMENTS: usize = 1_024;
// Added by the ca-canary merge of 2026-11-28 (D.3; C-1 ruling, c1-ruling.md:6-7, "No limit
// changes"): the encoded authority bytes of a native region. The value was `funding_case.key_bytes`
// of the protocol limits, which retire with the native evidence sections.
const V6_ENCODED_AUTHORITY_BYTES: usize = 262_144;

pub fn offered_funded_v6_trace_limits() -> NativeBudgetTraceLimits {
    let protocol = offered_funded_v6_limits();
    NativeBudgetTraceLimits {
        attempts: protocol.deploy_log_events,
        path_segments: V6_NATIVE_PATH_SEGMENTS,
        regions: NativePhloRegionLimits {
            regions: protocol.envelope.payload.funding.authority_nodes,
            // Changed by the ca-canary merge of 2026-11-28 (D.3; C-1 ruling): the bound is a named
            // constant with the same value. It was:
            // encoded_authority_bytes: protocol.funding_case.key_bytes,
            encoded_authority_bytes: V6_ENCODED_AUTHORITY_BYTES,
        },
    }
}

pub fn offered_funded_v6_recording_limits() -> NativeRecordingWireLimits {
    let protocol = offered_funded_v6_limits();
    NativeRecordingWireLimits {
        wire: PhloWireLimits {
            total_bytes: protocol.evidence.field_bytes,
            field_bytes: protocol.evidence.field_bytes,
        },
        budget: offered_funded_v6_trace_limits(),
        operations: protocol.deploy_log_events,
        source_entries: protocol.deploy_log_items,
        footprint_entries: protocol.deploy_log_items,
        footprint_bytes: protocol.evidence.field_bytes,
        predecessor_edges: protocol.deploy_log_items,
        total_path_segments: protocol.deploy_log_items,
    }
}

// Moved by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2) from
// direct_wallet_funding/execution/replay.rs:155-159, which retires; unchanged.
#[derive(Clone, Copy, Debug)]
pub struct NativeFundedReplayLimits {
    pub journal: NativeOperationJournalLimits,
    pub trace: NativeOperationTraceLimits,
}

pub fn offered_funded_v6_replay_limits() -> NativeFundedReplayLimits {
    let protocol = offered_funded_v6_limits();
    let recording = offered_funded_v6_recording_limits();
    NativeFundedReplayLimits {
        journal: NativeOperationJournalLimits {
            budget: recording.budget,
            operations: recording.operations,
            total_path_segments: protocol.deploy_log_items,
            source_entries: recording.source_entries,
            footprint_entries: recording.footprint_entries,
            footprint_bytes: recording.footprint_bytes,
            predecessor_edges: recording.predecessor_edges,
        },
        trace: NativeOperationTraceLimits {
            events: protocol.deploy_log_events,
            source_entries: protocol.deploy_log_items,
            source_bytes: protocol.deploy_log_bytes,
            telemetry_items: protocol.deploy_log_items,
            telemetry_bytes: protocol.deploy_log_bytes,
        },
    }
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the
// production, prepaid-inventory and prepaid-receipt limits of the vault settlement, which REV
// stacks replace. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/production_limits.rs | sed -n '86,247p'

#[cfg(test)]
mod tests {
    use super::*;

    // Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the
    // test of the retired production limits. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/costacc/production_limits.rs | sed -n '253,303p'

    #[test]
    fn v6_recording_and_replay_share_exact_structural_caps() {
        let protocol = offered_funded_v6_limits();
        let trace = offered_funded_v6_trace_limits();
        let recording = offered_funded_v6_recording_limits();
        let replay = offered_funded_v6_replay_limits();
        assert_eq!(trace.attempts, protocol.deploy_log_events);
        assert!(trace.path_segments > 0 && trace.path_segments < usize::MAX);
        assert_eq!(recording.operations, replay.journal.operations);
        assert_eq!(recording.budget.attempts, replay.journal.budget.attempts);
        assert_eq!(
            recording.budget.path_segments,
            replay.journal.budget.path_segments
        );
        assert_eq!(recording.footprint_bytes, replay.journal.footprint_bytes);
        assert_eq!(
            recording.predecessor_edges,
            replay.journal.predecessor_edges
        );
        assert_eq!(replay.trace.events, protocol.deploy_log_events);
        assert_eq!(replay.trace.telemetry_items, protocol.deploy_log_items);
        assert_eq!(replay.trace.telemetry_bytes, protocol.deploy_log_bytes);
        assert!(recording.wire.field_bytes <= recording.wire.total_bytes);
        assert!(recording.wire.total_bytes <= protocol.evidence.field_bytes);
        // Added by the ca-canary merge of 2026-11-28 (D.3; C-1 ruling): the region bounds keep
        // their values.
        assert_eq!(trace.regions.regions, 4_096);
        assert_eq!(trace.regions.encoded_authority_bytes, 262_144);
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the
    // test of the retired prepaid limits. Restore:
    // git show 14b867d52:casper/src/rust/util/rholang/costacc/production_limits.rs | sed -n '330,339p'
}
