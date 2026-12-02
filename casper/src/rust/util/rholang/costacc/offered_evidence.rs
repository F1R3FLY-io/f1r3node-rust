// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1 and
// correction 4): the committed-evidence codec, the funding-case and prepaid-delta encoders and the
// DR-115 settlement suffix retire with the native evidence sections and the vault settlement. The
// recording codec and the user-event count stay for the v6 meter. The imports were:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/offered_evidence.rs | sed -n '1,27p'
use rholang::rust::interpreter::accounting::{
    encode_native_budget_recording, encode_native_operation_journal, NativeOperationRecord,
    NativeRecordingWireLimits,
};
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rspace_plus_plus::rspace::rspace_interface::RSpaceOperationCompletion;

use crate::rust::errors::CasperError;

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the prepaid
// evidence domains. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/offered_evidence.rs | sed -n '29,30p'

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodedNativeRuntimeRecording {
    pub budget: Vec<u8>,
    pub journal: Vec<u8>,
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1):
// `encode_committed_native_evidence`. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/offered_evidence.rs | sed -n '38,45p'

fn invalid(reason: &str) -> CasperError { CasperError::RuntimeError(reason.to_owned()) }

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the size
// and source-index helpers of the funding-case encoder. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/offered_evidence.rs | sed -n '49,62p'

pub fn encode_measured_runtime_recording(
    evaluation: &EvaluateResult,
    limits: NativeRecordingWireLimits,
) -> Result<EncodedNativeRuntimeRecording, CasperError> {
    let used = evaluation
        .native_phlo_usage
        .ok_or_else(|| invalid("native evaluation has no measured phlo usage"))?;
    let recording = evaluation
        .native_budget_recording
        .as_ref()
        .ok_or_else(|| invalid("native evaluation has no complete budget recording"))?;
    let journal = evaluation
        .native_operation_recording
        .as_deref()
        .ok_or_else(|| invalid("native evaluation has no complete operation journal"))?;
    if recording.used != used {
        return Err(invalid(
            "native budget recording differs from measured phlo usage",
        ));
    }
    Ok(EncodedNativeRuntimeRecording {
        budget: encode_native_budget_recording(recording, limits)
            .map_err(|error| invalid(&error.to_string()))?,
        journal: encode_native_operation_journal(journal, &recording.paths, limits)
            .map_err(|error| invalid(&error.to_string()))?,
    })
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1):
// `decode_committed_runtime_recording`. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/offered_evidence.rs | sed -n '92,121p'

// Moved by DR-115 from direct_wallet_funding/execution/replay.rs, unchanged,
// so the merge index slices the same user-event boundary as replay.
pub(crate) fn native_user_event_count(
    operations: &[NativeOperationRecord],
    maximum: usize,
) -> Result<usize, CasperError> {
    operations.iter().try_fold(0usize, |count, operation| {
        let width = match operation.completion {
            RSpaceOperationCompletion::Rejected => 0,
            RSpaceOperationCompletion::Stored => 1,
            RSpaceOperationCompletion::Matched => 2,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5, S1a and
            // recfmt F6): a native-store row records a granted introduction that stores nothing in
            // the space and writes no event, so its width in the user trace is 0, as the width of
            // `bind_trace` gives it (rholang checked_operations/trace.rs).
            RSpaceOperationCompletion::NativeStored => 0,
            // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3): a deferral row
            // records a granted introduction (the precharge), no COMM and no event, so its width
            // in the user trace is 0, as the width of `bind_trace` gives it (rholang
            // checked_operations/trace.rs).
            RSpaceOperationCompletion::Deferred { .. } => 0,
        };
        count
            .checked_add(width)
            .filter(|count| *count <= maximum)
            .ok_or_else(|| invalid("native user event count exceeds replay limit"))
    })
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1):
// `committed_user_event_count`, `committed_settlement_suffix`, `failed_offered_committed_suffix`,
// `encode_measured_funding_case` and `encode_measured_prepaid_delta`. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/offered_evidence.rs | sed -n '142,501p'

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1): the tests
// of the funding-case source index and of the DR-115 settlement suffix. Restore:
// git show 14b867d52:casper/src/rust/util/rholang/costacc/offered_evidence.rs | sed -n '503,644p'
