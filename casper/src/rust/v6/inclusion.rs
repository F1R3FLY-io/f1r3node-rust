use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, B9): the screen reads v6.1
// envelopes, keys a refusal by DeployIdV6 and records it in the branch's envelope rejection log.
// The lines were:
// use block_storage::rust::deploy::key_value_deploy_storage::KeyValueDeployStorage;
// use block_storage::rust::deploy::offer_rejection::OfferRejection;
// use models::rust::casper::protocol::casper_message::ProcessedDeploy;
// use prost::bytes::Bytes;
use block_storage::rust::deploy::key_value_deploy_storage::{
    EnvelopeRejection, KeyValueDeployStorage,
};
use models::rust::deploy_envelope::DeployEnvelope;
use models::rust::deploy_id::DeployIdV6;
use rholang::rust::interpreter::reduce::ReducerCore;

use super::body::StateHash;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the screen classifies with
// the gate's function and bounds with the gate's demand (S1, S2; P2-integration row 12). The lines
// were `use super::executor::gate_inputs;` and
// `use super::gate::{gate_block, resolve_joint_wallets, BoundDemand, Refusal, StoreReader, Verdict};`.
use super::executor::classified_inputs;
use super::gate::{
    gate_block, resolve_joint_wallets, LaneBoundDemand, Refusal, StoreReader, Verdict,
};
use super::meter::MeterSource;
use super::run::envelope_deploy_id;
use crate::rust::errors::CasperError;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

#[async_trait]
pub trait InclusionScreen: Send + Sync {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced lines were
    // `envelopes: &[ProcessedDeploy],` and `) -> Result<Vec<(Bytes, String)>, CasperError>;`.
    async fn refused(
        &self,
        root: &StateHash,
        timestamp: i64,
        envelopes: &[&DeployEnvelope],
    ) -> Result<Vec<(DeployIdV6, String)>, CasperError>;
}

pub struct AdmitAll;

#[async_trait]
impl InclusionScreen for AdmitAll {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced lines were
    // `_envelopes: &[ProcessedDeploy],` and `) -> Result<Vec<(Bytes, String)>, CasperError> {`.
    async fn refused(
        &self,
        _root: &StateHash,
        _timestamp: i64,
        _envelopes: &[&DeployEnvelope],
    ) -> Result<Vec<(DeployIdV6, String)>, CasperError> {
        Ok(Vec::new())
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the screen reads the
// meter policy of the executor and classifies on the reducer core of one protocol-6 runtime,
// whose URN map is all that the estimate reads. It was:
// pub struct GateScreen {
//     runtime_manager: Arc<RuntimeManager>,
// }
//
// impl GateScreen {
//     pub fn new(runtime_manager: Arc<RuntimeManager>) -> Self { GateScreen { runtime_manager } }
// }
pub struct GateScreen {
    runtime_manager: Arc<RuntimeManager>,
    meter: MeterSource,
    core: tokio::sync::OnceCell<Arc<ReducerCore>>,
    workers: usize,
}

impl GateScreen {
    pub fn new(runtime_manager: Arc<RuntimeManager>) -> Self {
        GateScreen {
            runtime_manager,
            meter: MeterSource::default(),
            core: tokio::sync::OnceCell::new(),
            workers: std::thread::available_parallelism()
                .map(|cores| cores.get())
                .unwrap_or(1),
        }
    }

    pub fn with_meter_source(mut self, meter: MeterSource) -> Self {
        self.meter = meter;
        self
    }

    async fn core(&self) -> Result<Arc<ReducerCore>, CasperError> {
        self.core
            .get_or_try_init(|| async {
                let runtime = self.runtime_manager.spawn_v6_runtime().await?;
                Ok::<_, CasperError>(Arc::new(ReducerCore::clone(&runtime.reducer)))
            })
            .await
            .cloned()
    }
}

pub fn refusal_reason(refusal: &Refusal) -> String {
    match refusal {
        Refusal::ForeignSignature => {
            "a signed term names a signature that did not sign the deployment".to_string()
        }
        Refusal::InvalidTerms => "the deployment's terms are invalid".to_string(),
        Refusal::Overflow => "the deployment's demand overflows".to_string(),
        Refusal::AlreadyIncluded => "an earlier canonical record ran the deployment".to_string(),
        Refusal::Discarded => "a void block discarded the deployment".to_string(),
        Refusal::InsufficientFunds { wallet, need, have } => format!(
            "wallet {} has {have} uncommitted, the deployment needs {need}",
            hex::encode(wallet)
        ),
    }
}

#[async_trait]
impl InclusionScreen for GateScreen {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced lines were
    // `envelopes: &[ProcessedDeploy],`, `) -> Result<Vec<(Bytes, String)>, CasperError> {` and
    // `let mut inputs = gate_inputs(envelopes.iter().map(|p| &p.deploy))?;`.
    async fn refused(
        &self,
        root: &StateHash,
        _timestamp: i64,
        envelopes: &[&DeployEnvelope],
    ) -> Result<Vec<(DeployIdV6, String)>, CasperError> {
        if envelopes.is_empty() {
            return Ok(Vec::new());
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the inputs carry
        // the branch's classification, and the gate bounds each payer by its lane demand. The
        // lines were `let mut inputs = gate_inputs(envelopes.iter().copied())?;` and
        // `let outcome = gate_block(&reader, &BoundDemand, &inputs)?;`.
        let reader = StoreReader::at(&self.runtime_manager, root).await?;
        let policy = self.meter.policy(&self.runtime_manager, root).await?;
        let core = self.core().await?;
        let owned: Arc<Vec<DeployEnvelope>> = Arc::new(
            envelopes
                .iter()
                .map(|envelope| (*envelope).clone())
                .collect(),
        );
        let mut inputs = classified_inputs(policy, core, owned, self.workers).await?;
        resolve_joint_wallets(&reader, &mut inputs)?;
        let outcome = gate_block(&reader, &LaneBoundDemand, &inputs)?;
        Ok(outcome
            .entries
            .into_iter()
            .filter_map(|entry| match &entry.verdict {
                Verdict::Admitted => None,
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The line was
                // `Some((entry.envelope_sig.clone(), refusal_reason(refusal)))`.
                Verdict::Refused(refusal) => Some((entry.deploy_id, refusal_reason(refusal))),
            })
            .collect())
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, B9): the screen takes and returns
// v6.1 envelopes. A refused envelope leaves the pool through the envelope rejection log, keyed by
// its DeployIdV6. The replaced lines were `envelopes: Vec<ProcessedDeploy>,`,
// `) -> Result<Vec<ProcessedDeploy>, CasperError> {` and
// `let refused = match screen.refused(root, timestamp, &envelopes).await {`.
pub async fn screen_offers(
    screen: &dyn InclusionScreen,
    deploy_storage: &KeyValueDeployStorage,
    envelopes: Vec<DeployEnvelope>,
    root: &StateHash,
    block_number: i64,
    timestamp: i64,
) -> Result<Vec<DeployEnvelope>, CasperError> {
    if envelopes.is_empty() {
        return Ok(envelopes);
    }
    let screened = {
        let views: Vec<&DeployEnvelope> = envelopes.iter().collect();
        screen.refused(root, timestamp, &views).await
    };
    let refused = match screened {
        Ok(refused) => refused,
        Err(error) => {
            tracing::warn!(
                target: "f1r3fly.v6",
                %error,
                "v6 offer screen could not run; the block's gate decides"
            );
            return Ok(envelopes);
        }
    };
    if refused.is_empty() {
        return Ok(envelopes);
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, B9). The replaced lines were:
    // for (sig, reason) in &refused {
    //     deploy_storage.record_rejection(OfferRejection {
    //         deploy_id: sig.to_vec(),
    //         pre_state_root: Some(root.to_vec()),
    //         block_number,
    //         reason: reason.clone(),
    //     })?;
    // }
    // let refused: HashSet<Bytes> = refused.into_iter().map(|(sig, _)| sig).collect();
    // Ok(envelopes
    //     .into_iter()
    //     .filter(|envelope| !refused.contains(&envelope.deploy.sig))
    //     .collect())
    let mut refused_ids: HashSet<DeployIdV6> = HashSet::with_capacity(refused.len());
    for (deploy_id, reason) in refused {
        deploy_storage.quarantine_envelope(EnvelopeRejection {
            deploy_id,
            pre_state_root: Some(root.to_vec()),
            block_number,
            reason,
        })?;
        refused_ids.insert(deploy_id);
    }
    Ok(envelopes
        .into_iter()
        .filter(|envelope| {
            envelope_deploy_id(envelope).map_or(true, |deploy_id| !refused_ids.contains(&deploy_id))
        })
        .collect())
}
