use models::rust::casper::protocol::casper_message::{Event, ProcessedUserDeploy};
use models::rust::deploy_envelope::DeployEnvelope;
use models::rust::deploy_id::{DeployIdV6, DeployLookupId};

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): a run carries the
// failure class and the measurements of the branch meter (S5).
// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b): a processed
// envelope also carries the native evidence of its run, which replay reads. It was:
// use super::meter::{MeteredRun, RunFailure};
use super::meter::{MeteredRun, NativeEvidence, RunFailure};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a run is keyed by the
// envelope's DeployIdV6, so the legacy signature bytes go.
// use prost::bytes::Bytes;

#[derive(Clone, Debug, PartialEq)]
pub struct EnvelopeRun {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the key of a run is the
    // envelope's DeployIdV6.
    // pub envelope_sig: Bytes,
    pub deploy_id: DeployIdV6,
    pub comm_phlo: u64,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131): a run uses
    // COMM phlo and stored-byte phlo only.
    // pub compute_phlo: u64,
    pub byte_phlo: u64,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): the meter's
    // failure class replaces the flag, and the run keeps its measurements (S5). It was:
    // pub failed: bool,
    pub failure: Option<RunFailure>,
    pub user_log: Vec<Event>,
    pub metered: MeteredRun,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 4 and 6): the result of one envelope
/// run, as `ProcessedDeploy` holds it for a legacy deploy. A v6.1 envelope has no legacy signed
/// form, so the result keeps the envelope itself. The run's COMM phlo is the count of COMM
/// events in its log, and `byte_phlo` is its stored-byte phlo (DR-131).
#[derive(Clone, Debug, PartialEq)]
pub struct ProcessedEnvelope {
    pub envelope: DeployEnvelope,
    pub byte_phlo: u64,
    pub deploy_log: Vec<Event>,
    pub is_failed: bool,
    pub system_deploy_error: Option<String>,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b): the
    // recorded budget recording, operation journal and bound source of the run. Play sets them
    // from its meter, and the replay of a record sets them from the record's entry, so the native
    // replay of the run reads them.
    pub evidence: NativeEvidence,
}

impl ProcessedEnvelope {
    pub fn empty(envelope: DeployEnvelope) -> Self {
        ProcessedEnvelope {
            envelope,
            byte_phlo: 0,
            deploy_log: Vec::new(),
            is_failed: false,
            system_deploy_error: None,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, part 3b): an
            // envelope that did not run has no evidence.
            evidence: NativeEvidence::default(),
        }
    }

    pub fn deploy_id(&self) -> Result<DeployIdV6, String> { envelope_deploy_id(&self.envelope) }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4): the DeployIdV6 of a protocol-6
/// envelope. A legacy identity is refused.
pub fn envelope_deploy_id(envelope: &DeployEnvelope) -> Result<DeployIdV6, String> {
    match envelope.identity() {
        DeployLookupId::V6(deploy_id) => Ok(*deploy_id),
        DeployLookupId::Legacy(_) => {
            Err("a protocol-6 envelope must carry a DeployIdV6 identity".to_string())
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, note 30695 item 3): the v6.1
/// envelope that a protocol-6 block body carries. A legacy body deploy is refused.
pub fn body_envelope(deploy: &ProcessedUserDeploy) -> Result<&DeployEnvelope, String> {
    match deploy {
        ProcessedUserDeploy::Offered(offered) => Ok(offered.envelope()),
        ProcessedUserDeploy::Legacy(_) => {
            Err("a protocol-6 block body carries only v6.1 envelopes".to_string())
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4): the DeployIdV6 of each v6.1
/// envelope of a block body, in body order. A body deploy without one names no envelope.
pub fn body_deploy_ids(deploys: &[ProcessedUserDeploy]) -> Vec<DeployIdV6> {
    let mut ids = Vec::with_capacity(deploys.len());
    ids.extend(
        deploys
            .iter()
            .filter_map(|deploy| body_envelope(deploy).ok())
            .filter_map(|envelope| envelope_deploy_id(envelope).ok()),
    );
    ids
}

impl EnvelopeRun {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131). The replaced
    // lines were `self.comm_phlo.saturating_add(self.compute_phlo)` and
    // `compute_phlo: self.compute_phlo`.
    pub fn phlo_used(&self) -> u64 { self.comm_phlo.saturating_add(self.byte_phlo) }

    pub fn recorded(&self) -> RecordedRun<'_> {
        RecordedRun {
            comm_phlo: self.comm_phlo,
            byte_phlo: self.byte_phlo,
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5). It was:
            // failed: self.failed,
            failed: self.failure.is_some(),
            user_log: &self.user_log,
        }
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5): whether the run
    // failed, by any class (S5).
    pub fn failed(&self) -> bool { self.failure.is_some() }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RecordedRun<'a> {
    pub comm_phlo: u64,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131).
    // pub compute_phlo: u64,
    pub byte_phlo: u64,
    pub failed: bool,
    pub user_log: &'a [Event],
}

impl RecordedRun<'_> {
    pub fn mismatch(&self, replayed: &EnvelopeRun) -> Option<String> {
        if self.comm_phlo != replayed.comm_phlo {
            return Some(format!(
                "comm phlo differs: recorded {}, replayed {}",
                self.comm_phlo, replayed.comm_phlo
            ));
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131). The
        // replaced check compared `compute_phlo` and reported "compute phlo differs".
        if self.byte_phlo != replayed.byte_phlo {
            return Some(format!(
                "stored-byte phlo differs: recorded {}, replayed {}",
                self.byte_phlo, replayed.byte_phlo
            ));
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5). The
        // replaced lines were `if self.failed != replayed.failed {` and
        // `self.failed, replayed.failed`.
        if self.failed != replayed.failed() {
            return Some(format!(
                "outcome differs: recorded failed={}, replayed failed={}",
                self.failed,
                replayed.failed()
            ));
        }
        if self.user_log != replayed.user_log.as_slice() {
            return Some("user logs differ".to_string());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6). The replaced lines
    // were `fn run(comm: u64, compute: u64) -> EnvelopeRun {`, `envelope_sig: Bytes::from_static(b"sig")`
    // and `compute_phlo: compute`.
    fn run(comm: u64, bytes: u64) -> EnvelopeRun {
        EnvelopeRun {
            deploy_id: DeployIdV6::try_from([7u8; 32].as_slice()).expect("a 32-byte deploy id"),
            comm_phlo: comm,
            byte_phlo: bytes,
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5). It was:
            // failed: false,
            failure: None,
            user_log: Vec::new(),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5).
            metered: MeteredRun::default(),
        }
    }

    #[test]
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6).
    // fn phlo_used_is_comm_plus_compute() {
    fn phlo_used_is_comm_plus_stored_bytes() {
        assert_eq!(run(3, 40).phlo_used(), 43);
        assert_eq!(run(u64::MAX, 1).phlo_used(), u64::MAX);
    }

    #[test]
    fn a_run_matches_its_own_recording() {
        let r = run(3, 40);
        assert_eq!(r.recorded().mismatch(&r), None);
    }

    #[test]
    fn replay_reports_each_kind_of_difference() {
        let recorded = run(3, 40);
        let rec = recorded.recorded();
        assert!(rec.mismatch(&run(4, 40)).unwrap().contains("comm phlo"));
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6).
        // assert!(rec.mismatch(&run(3, 41)).unwrap().contains("compute phlo"));
        assert!(rec
            .mismatch(&run(3, 41))
            .expect("a stored-byte difference")
            .contains("stored-byte phlo"));
        let mut failed = run(3, 40);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5). It was:
        // failed.failed = true;
        failed.failure = Some(RunFailure::User);
        assert!(rec.mismatch(&failed).unwrap().contains("outcome"));
    }
}
