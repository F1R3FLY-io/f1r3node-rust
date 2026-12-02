use async_trait::async_trait;
use crypto::rust::public_key::PublicKey;
use models::rust::casper::protocol::casper_message::BlockMessage;
// Added by the ca-canary merge of 2026-11-28 (D.1, scope D): the reporting logger of a block
// report.
use rholang::rust::interpreter::rho_runtime::RhoSpaceLogger;
use rholang::rust::interpreter::system_processes::BlockData;

use super::body::StateHash;
// Added by the ca-canary merge of 2026-11-28 (D.1, scope D).
use super::executor::ReportedRuns;
use super::record::{ExecutionRecord, Prior};
use crate::rust::errors::CasperError;
use crate::rust::util::rholang::costacc::close_block_deploy::CloseBlockDeploy;
use crate::rust::util::rholang::system_deploy_enum::SystemDeployEnum;
use crate::rust::util::rholang::system_deploy_util;

#[async_trait]
pub trait ExecutionBackend: Send + Sync {
    type Record: ExecutionRecord;

    async fn execute(
        &self,
        pre_root: &StateHash,
        block: &BlockMessage,
    ) -> Result<Self::Record, CasperError>;
    async fn replay(
        &self,
        record: &Self::Record,
        block: &BlockMessage,
    ) -> Result<StateHash, CasperError>;

    async fn execute_after(
        &self,
        pre_root: &StateHash,
        block: &BlockMessage,
        _prior: &Prior,
    ) -> Result<Self::Record, CasperError> {
        self.execute(pre_root, block).await
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 1):
    // a replay error that states an absence on this node is a `Fault`, which the engine
    // retries; every other error is `Differs`, as before. It was:
    // async fn replay_after(
    //     &self,
    //     record: &Self::Record,
    //     block: &BlockMessage,
    //     _prior: &Prior,
    // ) -> Result<StateHash, CasperError> {
    //     self.replay(record, block).await
    // }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, review of the
    // recording-format design): the default classifies its error as the executor does, so a
    // missing root on this node is a `Fault`. The line was
    // `.map_err(|error| ReplayFailureV6::Differs(error.to_string()))`.
    async fn replay_after(
        &self,
        record: &Self::Record,
        block: &BlockMessage,
        _prior: &Prior,
    ) -> Result<StateHash, ReplayFailureV6> {
        self.replay(record, block)
            .await
            .map_err(ReplayFailureV6::classify)
    }

    // Added by the ca-canary merge of 2026-11-28 (D.1, scope D; d1-reporting-design.md section 4,
    // step 4; review decision F2): the two halves of the record replay of a block report, which
    // `BlockExecutor` implements. A backend without reporting refuses, so the test backends need no
    // change.
    async fn report_runs(
        &self,
        _record: &Self::Record,
        _block: &BlockMessage,
        _prior: &Prior,
        _loggers: Vec<Option<RhoSpaceLogger>>,
    ) -> Result<Option<ReportedRuns>, CasperError> {
        Err(reporting_unsupported())
    }

    async fn report_close(
        &self,
        _record: &Self::Record,
        _runs: ReportedRuns,
        _replayed_close: Result<StateHash, CasperError>,
    ) -> Result<StateHash, CasperError> {
        Err(reporting_unsupported())
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1, scope D).
fn reporting_unsupported() -> CasperError {
    CasperError::RuntimeError("reporting is not supported by this backend".to_string())
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 1): the
// two kinds of replay failure, split as dev's replay splits them (0380cbbd4
// interpreter_util.rs:672-688).
#[derive(Debug)]
pub enum ReplayFailureV6 {
    Fault(CasperError),
    Differs(String),
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 1).
impl ReplayFailureV6 {
    pub fn classify(error: CasperError) -> Self {
        match error.is_availability() {
            true => ReplayFailureV6::Fault(error),
            false => ReplayFailureV6::Differs(error.to_string()),
        }
    }
}

pub(super) fn block_data(block: &BlockMessage) -> BlockData {
    BlockData {
        time_stamp: block.header.timestamp,
        block_number: block.body.state.block_number,
        sender: PublicKey::from_bytes(&block.sender),
        seq_num: block.seq_num,
    }
}

pub(super) fn close_block(block: &BlockMessage) -> SystemDeployEnum {
    SystemDeployEnum::Close(CloseBlockDeploy {
        initial_rand: system_deploy_util::generate_close_deploy_random_seed_from_pk(
            PublicKey::from_bytes(&block.sender),
            block.seq_num,
        ),
    })
}

#[cfg(test)]
mod tests {
    use models::rust::casper::protocol::casper_message::{Body, F1r3flyState, Header};
    use prost::bytes::Bytes;

    use super::*;

    fn empty_block(timestamp: i64, block_number: i64, seq_num: i32) -> BlockMessage {
        BlockMessage {
            block_hash: Bytes::new(),
            header: Header {
                parents_hash_list: vec![],
                timestamp,
                version: 1,
                extra_bytes: Bytes::new(),
                chain_id: Bytes::new(),
            },
            body: Body {
                state: F1r3flyState {
                    pre_state_hash: Bytes::new(),
                    post_state_hash: Bytes::new(),
                    bonds: vec![],
                    block_number,
                },
                deploys: vec![],
                rejected_deploys: vec![],
                system_deploys: vec![],
                extra_bytes: Bytes::new(),
                applied_from_scope: vec![],
                merge_base: Bytes::new(),
                v6: None,
            },
            justifications: vec![],
            sender: vec![0xAAu8; 33].into(),
            seq_num,
            sig: Bytes::new(),
            sig_algorithm: String::new(),
            shard_id: String::new(),
            extra_bytes: Bytes::new(),
        }
    }

    #[test]
    fn block_data_mirrors_the_block_header_and_sender() {
        let block = empty_block(1_700_000_000, 42, 7);
        let data = block_data(&block);
        assert_eq!(data.time_stamp, 1_700_000_000);
        assert_eq!(data.block_number, 42);
        assert_eq!(data.seq_num, 7);
        assert_eq!(data.sender.bytes.as_ref(), block.sender.as_ref());
    }

    #[test]
    fn the_close_block_seed_follows_the_sender_and_sequence_number() {
        let seed = |block: &BlockMessage| match close_block(block) {
            SystemDeployEnum::Close(close) => close.initial_rand,
            _ => panic!("expected the close-block system deploy"),
        };
        let block = empty_block(1, 1, 7);
        assert_eq!(
            seed(&block),
            system_deploy_util::generate_close_deploy_random_seed_from_pk(
                PublicKey::from_bytes(&block.sender),
                7,
            )
        );
        assert_eq!(seed(&block), seed(&empty_block(2, 9, 7)));
        assert_ne!(seed(&block), seed(&empty_block(1, 1, 8)));
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, review of the
    // recording-format design): a backend whose replay fails with the given error.
    struct FailingReplay(fn() -> CasperError);

    #[async_trait]
    impl ExecutionBackend for FailingReplay {
        type Record = super::super::block_record::BlockRecord;

        async fn execute(
            &self,
            _pre_root: &StateHash,
            _block: &BlockMessage,
        ) -> Result<Self::Record, CasperError> {
            Err((self.0)())
        }

        async fn replay(
            &self,
            _record: &Self::Record,
            _block: &BlockMessage,
        ) -> Result<StateHash, CasperError> {
            Err((self.0)())
        }
    }

    fn missing_root() -> CasperError {
        use rholang::rust::interpreter::errors::InterpreterError;
        use rspace_plus_plus::rspace::errors::{HistoryError, RSpaceError, RootError};
        use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
        CasperError::InterpreterError(InterpreterError::RSpaceError(RSpaceError::HistoryError(
            HistoryError::RootError(RootError::RootNotFound(Blake2b256Hash::from_bytes(vec![
                7;
                32
            ]))),
        )))
    }

    fn missing_block() -> CasperError {
        CasperError::BlockNotHeld(
            Bytes::from(vec![5; 32]),
            shared::rust::store::key_value_store::MissingBlockContext::new("a replay test"),
        )
    }

    fn differing() -> CasperError {
        CasperError::RuntimeError("v6 record replay mismatch: post-state root".to_string())
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, review of the
    // recording-format design): a replay error is a `Fault` exactly when `is_availability`
    // holds, and any other error is `Differs`, both through `classify` and through the
    // default `replay_after`.
    #[tokio::test]
    async fn a_replay_error_is_a_fault_only_when_it_states_an_absence() {
        for (error, fault) in [
            (missing_root as fn() -> CasperError, true),
            (missing_block, true),
            (differing, false),
        ] {
            assert_eq!(error().is_availability(), fault);
            assert_eq!(
                matches!(
                    ReplayFailureV6::classify(error()),
                    ReplayFailureV6::Fault(_)
                ),
                fault
            );
            let block = empty_block(1, 1, 1);
            let record = super::super::block_record::BlockRecord::voided(
                block.block_hash.clone(),
                Bytes::from(vec![1; 32]),
                &[],
                super::super::record::VoidReason::SlashRecords,
            );
            let replayed = FailingReplay(error)
                .replay_after(&record, &block, &Prior::new())
                .await;
            match (replayed, fault) {
                (Err(ReplayFailureV6::Fault(found)), true) => assert!(found.is_availability()),
                (Err(ReplayFailureV6::Differs(found)), false) => {
                    assert_eq!(found, error().to_string())
                }
                (other, _) => panic!("a misclassified replay error: {other:?}"),
            }
        }
    }
}
