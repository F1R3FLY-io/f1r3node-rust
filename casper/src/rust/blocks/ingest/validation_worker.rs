use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::{
    BlockDagKeyValueStorage, InsertMode, KeyValueDagRepresentation,
};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use comm::rust::rp::connect::ConnectionsCell;
use comm::rust::rp::rp_conf::RPConf;
use comm::rust::transport::transport_layer::TransportLayer;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::BlockMessage;
use prost::Message;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;
use tokio::sync::{mpsc, Semaphore};

use super::ingest_state::WorkOutcome;
use crate::rust::block_status::{BlockError, InvalidBlock};
use crate::rust::casper::{Casper, IncomingValidation};
use crate::rust::errors::CasperError;
// The block processor's source label is part of the exported names that the
// monitoring rules read.
use crate::rust::metrics_constants::{
    BLOCK_PROCESSOR_METRICS_SOURCE, BLOCK_SIZE_METRIC, BLOCK_VALIDATION_FAILED_METRIC,
    BLOCK_VALIDATION_SUCCESS_METRIC,
};
use crate::rust::util::proto_util;
use crate::rust::ValidBlockProcessing;

/// Lifetime cap on settled-history admissions. Legitimate joins need single
/// digits (the gaps LFS's closure missed); the cap prices the worst case — a
/// bonded attacker citing self-signed junk below the anchor — at bounded,
/// alarmed storage. Past it the block is validated like any other.
pub const SETTLED_ADMISSION_BUDGET: u64 = 512;

/// Ceiling on detached block-hash announces in flight. An announce is
/// best-effort gossip, so past the ceiling further announces are dropped
/// rather than queued.
pub const ANNOUNCE_MAX_IN_FLIGHT: usize = 128;

/// Withdraw a deferral the node is not entitled to.
///
/// `Undecidable` and `AwaitingState` are the absence of a verdict, so they are
/// what an attacker would want a crafted block to induce. They are acceptable
/// only on a node whose history is cut short: a node restored from a sync
/// anchor has nothing below it, and a genesis-rooted node past block-store GC
/// no longer holds history beneath the pruning cutoff. The effective anchor
/// is the greater of the approved block's height and the furthest advance
/// GC has made, so the exemption tracks reality rather than birth
/// circumstance. A truly genesis-rooted node that has never GC'd stays at
/// zero and records the deferral as `InvalidTransaction` — a missing block
/// there is local corruption, not sync. History pruning cuts state history
/// independently of the anchor, so a state root this node recorded and later
/// pruned (`state_pruned_here`) defers at any anchor.
pub(crate) fn guard_deferral(
    status: ValidBlockProcessing,
    effective_anchor_number: i64,
    state_pruned_here: bool,
) -> ValidBlockProcessing {
    match status {
        Either::Left(BlockError::Undecidable(hash, context)) if effective_anchor_number == 0 => {
            Either::Left(BlockError::BlockException(CasperError::Other(format!(
                "block {} missing on a genesis-rooted node — local corruption, not sync{}",
                PrettyPrinter::build_string_bytes(&hash),
                context
            ))))
        }
        Either::Left(BlockError::AwaitingState(root))
            if effective_anchor_number == 0 && !state_pruned_here =>
        {
            Either::Left(BlockError::BlockException(CasperError::Other(format!(
                "state root {} missing on a genesis-rooted node — local corruption, not sync",
                root
            ))))
        }
        other => other,
    }
}

/// Whether a block cited by a bonded validator's block and at or below the
/// node's sync anchor is admitted unjudged as settled history. Each condition
/// closes a distinct attack; see the truth-table test.
///
/// `seq_below_senders_latest` refuses live-chain material wearing a sub-anchor
/// height: genuine settled stragglers sit strictly below their sender's latest
/// message, and a sender with no latest message (an unbonded historic author)
/// passes.
pub(crate) fn admit_as_settled(
    block_number: i64,
    effective_anchor_number: i64,
    budget_remaining: bool,
    seq_below_senders_latest: bool,
) -> bool {
    effective_anchor_number > 0
        && block_number <= effective_anchor_number
        && budget_remaining
        && seq_below_senders_latest
}

/// Announces judged blocks' hashes to peers. The announce is one-way gossip,
/// so it runs detached and permit-bounded: awaited inline, one unreachable
/// peer's send timeout would tax every block.
pub struct BlockAnnouncer<T: TransportLayer + Send + Sync> {
    transport: Arc<T>,
    connections: ConnectionsCell,
    conf: RPConf,
    permits: Arc<Semaphore>,
}

impl<T: TransportLayer + Send + Sync + 'static> BlockAnnouncer<T> {
    pub fn new(transport: Arc<T>, connections: ConnectionsCell, conf: RPConf) -> Self {
        Self {
            transport,
            connections,
            conf,
            permits: Arc::new(Semaphore::new(ANNOUNCE_MAX_IN_FLIGHT)),
        }
    }

    /// Announce `block`'s hash to every connected peer without waiting for
    /// the sends; past `ANNOUNCE_MAX_IN_FLIGHT` announces in flight it is
    /// dropped.
    pub fn announce(&self, block: &BlockMessage) {
        let Ok(permit) = self.permits.clone().try_acquire_owned() else {
            tracing::debug!(
                block = %PrettyPrinter::build_string_bytes(&block.block_hash),
                cap = ANNOUNCE_MAX_IN_FLIGHT,
                "dropping block-hash announce: every announce slot is held by a slow peer send"
            );
            return;
        };
        let transport = self.transport.clone();
        let connections = self.connections.clone();
        let conf = self.conf.clone();
        let block_hash: BlockHash = block.block_hash.clone();
        let sender = block.sender.clone();
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(error) = transport
                .send_block_hash(&connections, &conf, &block_hash, &sender)
                .await
            {
                tracing::warn!(
                    "Failed to send block hash {} to peers: {}",
                    PrettyPrinter::build_string_bytes(&block_hash),
                    error
                );
            }
        });
    }
}

/// Validates dispatched blocks and admits settled history, with the effects
/// of each verdict: the DAG insert, and the block-hash announce to peers.
pub struct Validation<T: TransportLayer + Send + Sync> {
    block_store: KeyValueBlockStore,
    dag: BlockDagKeyValueStorage,
    announcer: BlockAnnouncer<T>,
    settled_admissions: AtomicU64,
    state_root_fetch_tx: Option<mpsc::Sender<Blake2b256Hash>>,
}

impl<T: TransportLayer + Send + Sync + 'static> Validation<T> {
    pub fn new(
        block_store: KeyValueBlockStore,
        dag: BlockDagKeyValueStorage,
        transport: Arc<T>,
        connections: ConnectionsCell,
        conf: RPConf,
        state_root_fetch_tx: Option<mpsc::Sender<Blake2b256Hash>>,
    ) -> Self {
        Self {
            block_store,
            dag,
            announcer: BlockAnnouncer::new(transport, connections, conf),
            settled_admissions: AtomicU64::new(0),
            state_root_fetch_tx,
        }
    }

    pub fn block_store(&self) -> &KeyValueBlockStore { &self.block_store }

    /// Classify an `Undecidable(missing)` result from validation. The DAG
    /// metadata is retained past body pruning (and after an LFS restore the
    /// metadata exists for blocks whose bodies were never fetched), so a
    /// validation walk that needs the body — the `deploy_seed_reuse` walk
    /// and the `merge_name_seeds` walk in `interpreter_util` — surfaces as
    /// `BlockNotHeld` → `Undecidable`. Pre-#1176 that routed through
    /// `is_satisfied`'s metadata-level check and looped against the same
    /// absent body until quarantine; `AwaitingPrunedBody` surfaces the
    /// locally pruned case so `ingest_state` cascade-evicts dependents and
    /// records a local below-horizon floor.
    ///
    /// A storage error during either read is conservatively treated as "do
    /// not know": the normal `AwaitingBlock` path keeps the block held so
    /// the condition is not falsely upgraded to a cascade.
    fn classify_undecidable(&self, missing: BlockHash) -> WorkOutcome {
        let dag_retains = self.dag.contains(&missing).unwrap_or(false);
        let body_absent = !self.block_store.contains_key(&missing).unwrap_or(true);
        if dag_retains && body_absent {
            WorkOutcome::AwaitingPrunedBody(missing)
        } else {
            WorkOutcome::AwaitingBlock(missing)
        }
    }

    /// Validate `block` and carry out the verdict's effects.
    pub async fn validate(
        &self,
        casper: Arc<dyn Casper + Send + Sync>,
        block: &BlockMessage,
    ) -> WorkOutcome {
        match self.judge(casper, block).await {
            Ok((_, outcome)) => outcome,
            Err(error) => {
                tracing::error!(
                    block = %PrettyPrinter::build_string_bytes(&block.block_hash),
                    %error,
                    "block validation failed without a verdict"
                );
                WorkOutcome::Failed
            }
        }
    }

    /// Validate `block`, carry out the verdict's effects, and return the
    /// verdict with what block ingest does next.
    pub async fn judge(
        &self,
        casper: Arc<dyn Casper + Send + Sync>,
        block: &BlockMessage,
    ) -> Result<(ValidBlockProcessing, WorkOutcome), CasperError> {
        metrics::histogram!(BLOCK_SIZE_METRIC, "source" => BLOCK_PROCESSOR_METRICS_SOURCE)
            .record(block.to_proto().encoded_len() as f64);
        let effective_anchor_number = casper.effective_anchor_number();
        let IncomingValidation { dag, verdict } = casper.validate(block).await?;
        let status = match verdict {
            Ok(status) => status,
            Err(error) if error.is_availability() => {
                Either::Left(BlockError::from_validation_error(error))
            }
            Err(error) => return Err(error),
        };
        let state_pruned_here = match &status {
            Either::Left(BlockError::AwaitingState(root)) => casper.state_root_recorded(root)?,
            _ => false,
        };
        let status = match guard_deferral(status, effective_anchor_number, state_pruned_here) {
            // A storage failure says nothing about the block: it is retried,
            // never recorded as a verdict.
            Either::Left(BlockError::BlockException(CasperError::KvStoreError(error))) => {
                return Err(CasperError::KvStoreError(error));
            }
            status => status,
        };
        let verdict_metric = match &status {
            Either::Right(_) => BLOCK_VALIDATION_SUCCESS_METRIC,
            Either::Left(_) => BLOCK_VALIDATION_FAILED_METRIC,
        };
        metrics::counter!(verdict_metric, "source" => BLOCK_PROCESSOR_METRICS_SOURCE).increment(1);
        let outcome = match &status {
            Either::Right(_) => {
                if let Some(missing) = self.unheld_acceptance_dependency(block)? {
                    return Ok((
                        Either::Left(BlockError::Undecidable(
                            missing.clone(),
                            shared::rust::store::key_value_store::MissingBlockContext::new(
                                "acceptance: a parent or the sender's previous block",
                            ),
                        )),
                        WorkOutcome::AwaitingBlock(missing),
                    ));
                }
                casper.handle_valid_block(block).await?;
                self.announcer.announce(block);
                WorkOutcome::Settled
            }
            Either::Left(BlockError::Undecidable(missing, context)) => {
                tracing::warn!(
                    context = %context,
                    "Block {} could not be judged: this node does not hold {}.",
                    PrettyPrinter::build_string_bytes(&block.block_hash),
                    PrettyPrinter::build_string_bytes(missing)
                );
                self.classify_undecidable(missing.clone())
            }
            Either::Left(BlockError::AwaitingState(root)) => {
                tracing::warn!(
                    block = %PrettyPrinter::build_string_bytes(&block.block_hash),
                    %root,
                    "Block could not be judged: this node does not hold the state root its \
                     replay starts from."
                );
                WorkOutcome::AwaitingState(root.clone())
            }
            Either::Left(BlockError::Invalid(invalid)) => {
                self.judge_invalid(casper.as_ref(), block, invalid, &dag)?
            }
            // A block that raised an exception is recorded as an invalid
            // transaction, so blocks built on it are not stalled behind it.
            Either::Left(BlockError::BlockException(error)) => {
                tracing::warn!(
                    "Block {} raised BlockException ({}); recording as InvalidTransaction.",
                    PrettyPrinter::build_string_bytes(&block.block_hash),
                    error
                );
                self.judge_invalid(
                    casper.as_ref(),
                    block,
                    &InvalidBlock::InvalidTransaction,
                    &dag,
                )?
            }
            // Not a verdict on the block: it is retried, and the blocks that
            // wait on it keep waiting.
            Either::Left(other) => {
                tracing::warn!(
                    "Block {} validation returned {:?}; counted as a failed attempt.",
                    PrettyPrinter::build_string_bytes(&block.block_hash),
                    other
                );
                WorkOutcome::Failed
            }
        };
        tracing::info!(
            "Block {} validated {:?}.",
            PrettyPrinter::build_string_bytes(&block.block_hash),
            status
        );
        crate::rust::util::allocator::trim_after_block();
        Ok((status, outcome))
    }

    fn judge_invalid(
        &self,
        casper: &(dyn Casper + Send + Sync),
        block: &BlockMessage,
        invalid: &InvalidBlock,
        dag: &KeyValueDagRepresentation,
    ) -> Result<WorkOutcome, CasperError> {
        casper.handle_invalid_block(block, invalid, dag)?;
        self.announcer.announce(block);
        Ok(if self.dag.contains(&block.block_hash)? {
            WorkOutcome::Settled
        } else {
            WorkOutcome::Rejected {
                invalid_sender: *invalid == InvalidBlock::InvalidSender,
            }
        })
    }

    /// The first block that accepting `block` reads and the DAG does not hold:
    /// a parent, or its sender's previous block. A block that does not fit its
    /// main parent's bonds is judged on its main parent alone, so either can
    /// still be missing once it is found valid.
    fn unheld_acceptance_dependency(
        &self,
        block: &BlockMessage,
    ) -> Result<Option<BlockHash>, CasperError> {
        let previous = block
            .justifications
            .iter()
            .find(|justification| justification.validator == block.sender)
            .map(|justification| &justification.latest_block_hash);
        for dependency in block.header.parents_hash_list.iter().chain(previous) {
            if !self.dag.contains(dependency)? {
                return Ok(Some(dependency.clone()));
            }
        }
        Ok(None)
    }

    /// Admit `block` unjudged as settled history, or report that it does not
    /// qualify. Block ingest dispatches this only for a block cited by a
    /// validator bonded at the anchor.
    pub async fn admit_settled(
        &self,
        casper: Arc<dyn Casper + Send + Sync>,
        block: &BlockMessage,
    ) -> WorkOutcome {
        match self.try_admit_settled(casper, block) {
            Ok(true) => WorkOutcome::Settled,
            Ok(false) => WorkOutcome::NotSettledHistory,
            // Telling the block's line from a held sibling's needed a block
            // below both that this node does not hold yet.
            Err(CasperError::BlockNotHeld(missing, _)) => WorkOutcome::AwaitingBlock(missing),
            Err(error) => {
                tracing::error!(
                    block = %PrettyPrinter::build_string_bytes(&block.block_hash),
                    %error,
                    "settled-history admission failed"
                );
                WorkOutcome::Failed
            }
        }
    }

    fn try_admit_settled(
        &self,
        casper: Arc<dyn Casper + Send + Sync>,
        block: &BlockMessage,
    ) -> Result<bool, CasperError> {
        let effective_anchor_number = casper.effective_anchor_number();
        let seq_below_senders_latest = match self.dag.latest_message_hash(&block.sender)? {
            Some(latest_hash) => match self.dag.lookup(&latest_hash)? {
                Some(latest) => block.seq_num < latest.sequence_number,
                None => false,
            },
            None => true,
        };
        if !admit_as_settled(
            proto_util::block_number(block),
            effective_anchor_number,
            self.settled_admissions.load(Ordering::Relaxed) < SETTLED_ADMISSION_BUDGET,
            seq_below_senders_latest,
        ) {
            return Ok(false);
        }
        // Reserve the budget slot atomically, so concurrent admissions cannot
        // overshoot the bound.
        let Ok(reserved) = self.settled_admissions.fetch_update(
            Ordering::Relaxed,
            Ordering::Relaxed,
            |admitted| (admitted < SETTLED_ADMISSION_BUDGET).then_some(admitted + 1),
        ) else {
            return Ok(false);
        };
        let admitted = self
            .block_store
            .persist_block(block)
            .map_err(CasperError::from)
            .and_then(|()| {
                self.dag
                    .insert(block, InsertMode::SettledHistory)
                    .map_err(CasperError::from)
            });
        if let Err(error) = admitted {
            self.settled_admissions.fetch_sub(1, Ordering::Relaxed);
            return Err(error);
        }
        let admitted = reserved + 1;
        if admitted == SETTLED_ADMISSION_BUDGET / 2 {
            tracing::warn!(
                admitted,
                budget = SETTLED_ADMISSION_BUDGET,
                "Settled-history admissions at half budget; a healthy join needs single digits \
                 — investigate what keeps citing unheld settled blocks"
            );
        }
        tracing::info!(
            block = %PrettyPrinter::build_string_bytes(&block.block_hash),
            block_number = proto_util::block_number(block),
            anchor_number = effective_anchor_number,
            admitted,
            "Admitted solicited block as settled history (below this node's sync anchor)"
        );
        // A settled block is a legal parent whose state its children's replay
        // reads; fetch its declared roots before a child asks for them.
        for root in [
            &block.body.state.post_state_hash,
            &block.body.state.pre_state_hash,
        ] {
            self.request_state_root(Blake2b256Hash::from_bytes_prost(root));
        }
        Ok(true)
    }

    fn request_state_root(&self, root: Blake2b256Hash) {
        match &self.state_root_fetch_tx {
            Some(tx) => {
                if tx.try_send(root.clone()).is_err() {
                    tracing::warn!(%root, "state requester queue full or closed; the eager root fetch is skipped");
                }
            }
            None => {
                tracing::debug!(%root, "no state requester wired; the eager root fetch is skipped")
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use async_trait::async_trait;
    use block_storage::rust::dag::block_dag_key_value_storage::{
        DeployId, KeyValueDagRepresentation,
    };
    use comm::rust::peer_node::{Endpoint, NodeIdentifier, PeerNode};
    use comm::rust::rp::connect::Connections;
    use comm::rust::test_instances::{create_rp_conf_ask, TransportLayerStub};
    use crypto::rust::signatures::signed::Signed;
    use models::rust::block_implicits::get_random_block;
    use models::rust::casper::protocol::casper_message::DeployData;
    use prost::bytes::Bytes;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use shared::rust::store::key_value_store::{KvStoreError, MissingBlockContext};

    use super::*;
    use crate::rust::block_status::ValidBlock;
    use crate::rust::casper::{CasperSnapshot, DeployError};

    /// Returns `verdict` for every block and fails the test if the verdict's
    /// effects are carried out.
    struct ScriptedCasper {
        anchor: BlockMessage,
        dag: BlockDagKeyValueStorage,
        verdict: Result<ValidBlockProcessing, CasperError>,
    }

    #[async_trait]
    impl Casper for ScriptedCasper {
        async fn get_snapshot(&self) -> Result<CasperSnapshot, CasperError> {
            Ok(CasperSnapshot::new(
                self.dag.get_representation()?,
                prost::bytes::Bytes::new(),
            ))
        }

        fn bucket_view(&self) -> Arc<crate::rust::economics::bucket_view::BucketView> {
            unimplemented!("judge does not read the bucket view")
        }

        fn dag_contains(&self, _hash: &BlockHash) -> Result<bool, CasperError> { Ok(false) }

        fn state_root_recorded(&self, _root: &Blake2b256Hash) -> Result<bool, CasperError> {
            Ok(false)
        }

        fn signed_heights(&self) -> Vec<(models::rust::validator::Validator, i64)> { Vec::new() }

        fn get_approved_block(&self) -> Result<&BlockMessage, CasperError> { Ok(&self.anchor) }

        fn deploy(
            &self,
            _deploy: Signed<DeployData>,
            _owner: Option<[u8; 32]>,
        ) -> Result<Either<DeployError, DeployId>, CasperError> {
            unimplemented!("judge does not deploy")
        }

        async fn estimator(
            &self,
            _dag: &mut KeyValueDagRepresentation,
        ) -> Result<Vec<BlockHash>, CasperError> {
            unimplemented!("judge does not run the estimator")
        }

        fn get_version(&self) -> i64 { 1 }

        async fn validate(&self, _block: &BlockMessage) -> Result<IncomingValidation, CasperError> {
            Ok(IncomingValidation {
                dag: self.dag.get_representation()?,
                verdict: self.verdict.clone(),
            })
        }

        async fn validate_self_created(
            &self,
            _block: &BlockMessage,
            _snapshot: &mut crate::rust::casper::CasperSnapshot,
            _pre_state_hash: Bytes,
            _post_state_hash: Bytes,
        ) -> Result<Either<BlockError, ValidBlock>, CasperError> {
            unimplemented!("judge validates received blocks")
        }

        async fn handle_valid_block(
            &self,
            _block: &BlockMessage,
        ) -> Result<KeyValueDagRepresentation, CasperError> {
            panic!("the block was handled as valid")
        }

        fn handle_invalid_block(
            &self,
            _block: &BlockMessage,
            _status: &InvalidBlock,
            _dag: &KeyValueDagRepresentation,
        ) -> Result<KeyValueDagRepresentation, CasperError> {
            panic!("the block was recorded as invalid")
        }
    }

    fn storage_failure() -> Either<BlockError, ValidBlock> {
        Either::Left(BlockError::BlockException(CasperError::KvStoreError(
            KvStoreError::IoError("disk read failed".into()),
        )))
    }

    fn accepted() -> Either<BlockError, ValidBlock> { Either::Right(ValidBlock::Valid) }

    fn block(number: i64) -> BlockMessage {
        get_random_block(
            Some(number),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![]),
            None,
            Some(vec![]),
            Some(vec![]),
            Some(vec![]),
            None,
            None,
        )
    }

    /// A validation worker over a DAG holding only an anchor, and a casper
    /// that judges every block `verdict`.
    async fn judged_by(
        verdict: Result<ValidBlockProcessing, CasperError>,
    ) -> (
        Validation<TransportLayerStub>,
        Arc<dyn Casper + Send + Sync>,
        BlockMessage,
    ) {
        let mut manager = InMemoryStoreManager::new();
        let dag = BlockDagKeyValueStorage::new(&mut manager).await.unwrap();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut manager)
            .await
            .unwrap();
        let anchor = block(0);
        dag.insert(&anchor, InsertMode::Approved).unwrap();
        let local = PeerNode {
            id: NodeIdentifier {
                key: Bytes::from_static(b"local"),
            },
            endpoint: Endpoint {
                host: "host".to_string(),
                tcp_port: 40400,
                udp_port: 40400,
            },
        };
        let validation = Validation::new(
            block_store,
            dag.clone(),
            Arc::new(TransportLayerStub::new()),
            ConnectionsCell {
                peers: Arc::new(std::sync::Mutex::new(Connections::empty())),
            },
            create_rp_conf_ask(local, None, None),
            None,
        );
        let casper: Arc<dyn Casper + Send + Sync> = Arc::new(ScriptedCasper {
            anchor: anchor.clone(),
            dag,
            verdict,
        });
        (validation, casper, anchor)
    }

    #[tokio::test]
    async fn a_storage_failure_during_validation_is_retried_not_judged_invalid() {
        let (validation, casper, _) = judged_by(Ok(storage_failure())).await;
        let received = block(1);

        assert!(matches!(
            validation.judge(casper.clone(), &received).await,
            Err(CasperError::KvStoreError(_))
        ));
        assert_eq!(
            validation.validate(casper, &received).await,
            WorkOutcome::Failed
        );
    }

    /// Accepting a block runs effects that read its parents and its sender's
    /// previous block, so an accepted block waits for whichever of them the
    /// DAG does not hold instead of being handled without it.
    #[tokio::test]
    async fn an_accepted_block_waits_for_a_dependency_the_dag_does_not_hold() {
        let (validation, casper, anchor) = judged_by(Ok(accepted())).await;
        let absent = BlockHash::from(vec![9u8; 32]);

        let mut unheld_parent = block(1);
        unheld_parent.header.parents_hash_list = vec![anchor.block_hash.clone(), absent.clone()];
        let mut unheld_previous = block(1);
        unheld_previous.header.parents_hash_list = vec![anchor.block_hash.clone()];
        unheld_previous.justifications = vec![
            models::rust::casper::protocol::casper_message::Justification {
                validator: unheld_previous.sender.clone(),
                latest_block_hash: absent.clone(),
            },
        ];

        for received in [unheld_parent, unheld_previous] {
            let (verdict, outcome) = validation.judge(casper.clone(), &received).await.unwrap();
            assert!(
                matches!(&verdict, Either::Left(BlockError::Undecidable(missing, _)) if *missing == absent)
            );
            assert_eq!(outcome, WorkOutcome::AwaitingBlock(absent.clone()));
        }
    }

    #[derive(Clone, Default)]
    struct Captured(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_undecidable_verdict_names_the_walk_that_needed_the_missing_block() {
        let mut manager = InMemoryStoreManager::new();
        let dag = BlockDagKeyValueStorage::new(&mut manager).await.unwrap();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut manager)
            .await
            .unwrap();
        let anchor = block(5);
        dag.insert(&anchor, InsertMode::Approved).unwrap();
        let local = PeerNode {
            id: NodeIdentifier {
                key: Bytes::from_static(b"local"),
            },
            endpoint: Endpoint {
                host: "host".to_string(),
                tcp_port: 40400,
                udp_port: 40400,
            },
        };
        let validation = Validation::new(
            block_store,
            dag.clone(),
            Arc::new(TransportLayerStub::new()),
            ConnectionsCell {
                peers: Arc::new(std::sync::Mutex::new(Connections::empty())),
            },
            create_rp_conf_ask(local, None, None),
            None,
        );
        let missing = BlockHash::from(vec![3u8; 32]);
        let casper: Arc<dyn Casper + Send + Sync> = Arc::new(ScriptedCasper {
            anchor,
            dag,
            verdict: Err(CasperError::BlockNotHeld(
                missing.clone(),
                MissingBlockContext::with_backtrace("settled-lineage body read"),
            )),
        });
        let logs = Captured::default();
        let _subscriber = tracing::subscriber::set_default(
            tracing_subscriber::fmt()
                .with_ansi(false)
                .with_max_level(tracing::Level::INFO)
                .with_writer({
                    let logs = logs.clone();
                    move || logs.clone()
                })
                .finish(),
        );

        let outcome = validation.validate(casper, &block(6)).await;
        let output = String::from_utf8(logs.0.lock().unwrap().clone()).unwrap();

        assert_eq!(outcome, WorkOutcome::AwaitingBlock(missing));
        assert!(
            output
                .lines()
                .any(|line| line.contains("could not be judged")
                    && line.contains("settled-lineage body read")),
            "the warning must name the accessor: {output}"
        );
        assert!(
            output.contains("caller backtrace"),
            "the warning must retain the captured backtrace: {output}"
        );
        let verdict = output
            .lines()
            .find(|line| line.contains(" validated "))
            .expect("the verdict line");
        assert!(
            verdict.contains("settled-lineage body read") && !verdict.contains("fn: "),
            "the verdict line must name the accessor without the backtrace's frames: {verdict}"
        );
    }

    #[test]
    fn settled_history_admission_needs_every_condition() {
        assert!(admit_as_settled(5, 10, true, true));
        assert!(
            !admit_as_settled(5, 0, true, true),
            "a genesis-rooted node holds all history"
        );
        assert!(
            !admit_as_settled(11, 10, true, true),
            "above the anchor is live material"
        );
        assert!(!admit_as_settled(5, 10, false, true), "the budget is spent");
        assert!(
            !admit_as_settled(5, 10, true, false),
            "at or above the sender's latest message"
        );
    }

    #[test]
    fn only_a_node_with_a_hole_in_its_history_may_defer() {
        let missing = BlockHash::from(vec![7u8; 32]);
        let undecidable = || {
            Either::Left(BlockError::Undecidable(
                missing.clone(),
                MissingBlockContext::new("settled-lineage body read"),
            ))
        };
        let Either::Left(BlockError::BlockException(refusal)) =
            guard_deferral(undecidable(), 0, false)
        else {
            panic!("a genesis-rooted node must refuse to defer");
        };
        let refusal = refusal.to_string();
        assert!(
            refusal.contains("genesis-rooted") && refusal.contains("settled-lineage body read"),
            "the refusal must name both its reason and the walk that needed the block: {refusal}"
        );
        assert!(matches!(
            guard_deferral(undecidable(), 5, false),
            Either::Left(BlockError::Undecidable(_, _))
        ));
        let awaiting = || Either::Left(BlockError::AwaitingState(Blake2b256Hash::new(b"root")));
        assert!(matches!(
            guard_deferral(awaiting(), 0, false),
            Either::Left(BlockError::BlockException(_))
        ));
        assert!(matches!(
            guard_deferral(awaiting(), 5, false),
            Either::Left(BlockError::AwaitingState(_))
        ));
        assert!(matches!(
            guard_deferral(awaiting(), 0, true),
            Either::Left(BlockError::AwaitingState(_))
        ));
    }

    /// `classify_undecidable` routes `Undecidable(missing)` to
    /// `AwaitingPrunedBody` only when the local DAG retains metadata for
    /// `missing` AND the local block store does not hold its body. Every
    /// other combination — genuine missing, body present, both missing —
    /// stays on the normal `AwaitingBlock` path (#1176).
    #[tokio::test]
    async fn classify_undecidable_routes_only_metadata_without_body_to_pruned() {
        let mut manager = InMemoryStoreManager::new();
        let dag = BlockDagKeyValueStorage::new(&mut manager).await.unwrap();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut manager)
            .await
            .unwrap();
        // The approved block seeds the DAG so admissions can reference it.
        let anchor = block(0);
        dag.insert(&anchor, InsertMode::Approved).unwrap();

        // A block whose metadata is in the DAG and whose body is on disk —
        // the normal held-ancestor case.
        let held = block(1);
        dag.insert(&held, InsertMode::Normal).unwrap();
        block_store.put_block_message(&held).unwrap();

        // A block whose metadata is in the DAG but whose body is not on
        // disk — the #1176 shape.
        let pruned = block(2);
        dag.insert(&pruned, InsertMode::Normal).unwrap();

        // Two genuinely-missing hashes: one that shows nowhere, one whose
        // body is on disk but whose metadata is not (an LFS artifact shape
        // the classifier should still not treat as pruned).
        let missing_everywhere = BlockHash::from(vec![9u8; 32]);
        let orphan_body = block(3);
        block_store.put_block_message(&orphan_body).unwrap();

        let local = PeerNode {
            id: NodeIdentifier {
                key: Bytes::from_static(b"local"),
            },
            endpoint: Endpoint {
                host: "host".to_string(),
                tcp_port: 40400,
                udp_port: 40400,
            },
        };
        let validation = Validation::new(
            block_store,
            dag,
            Arc::new(TransportLayerStub::new()),
            ConnectionsCell {
                peers: Arc::new(std::sync::Mutex::new(Connections::empty())),
            },
            create_rp_conf_ask(local, None, None),
            None,
        );

        assert_eq!(
            validation.classify_undecidable(held.block_hash.clone()),
            WorkOutcome::AwaitingBlock(held.block_hash.clone()),
            "metadata + body present stays on the normal path"
        );
        assert_eq!(
            validation.classify_undecidable(pruned.block_hash.clone()),
            WorkOutcome::AwaitingPrunedBody(pruned.block_hash.clone()),
            "metadata-retained + body-absent is the #1176 shape"
        );
        assert_eq!(
            validation.classify_undecidable(missing_everywhere.clone()),
            WorkOutcome::AwaitingBlock(missing_everywhere),
            "a hash the DAG does not hold is a genuine missing dependency, not a prune"
        );
        assert_eq!(
            validation.classify_undecidable(orphan_body.block_hash.clone()),
            WorkOutcome::AwaitingBlock(orphan_body.block_hash),
            "a body without DAG metadata is not treated as pruned"
        );
    }
}
