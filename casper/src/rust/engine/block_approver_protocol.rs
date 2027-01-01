// See casper/src/main/scala/coop/rchain/casper/engine/BlockApproverProtocol.scala

use std::collections::HashMap;
use std::sync::Arc;

use comm::rust::peer_node::PeerNode;
use comm::rust::rp::rp_conf::RPConf;
use comm::rust::transport::transport_layer::{Blob, TransportLayer};
use crypto::rust::hash::blake2b256::Blake2b256;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlockCandidate, BlockApproval, ProcessedDeploy, ProcessedSystemDeploy, UnapprovedBlock,
};
use models::rust::casper::protocol::packet_type_tag::ToPacket;
use prost::bytes::Bytes;
use prost::Message;
use shared::rust::token_amount::TokenAmount;
use tracing::{info, warn};

use crate::rust::errors::CasperError;
use crate::rust::genesis::contracts::proof_of_stake::ProofOfStake;
use crate::rust::genesis::contracts::validator::Validator;
use crate::rust::genesis::contracts::vault::Vault;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validator_identity::ValidatorIdentity;

/// What this node's configuration says genesis is built from: its bonds,
/// vaults and shard parameters.
#[derive(Clone)]
pub struct GenesisInputs {
    pub vaults: Vec<Vault>,
    pub bonds_bytes: HashMap<Bytes, TokenAmount>, // helper map keyed by raw bytes
    pub minimum_bond: TokenAmount,
    pub maximum_bond: TokenAmount,
    pub epoch_length: i32,
    pub quarantine_length: i32,
    pub number_of_active_validators: u32,
    pub fault_tolerance_threshold_ppm: i64,
    pub max_parent_depth: i32,
    pub deploy_lifespan: i64,
    pub min_phlo_price: TokenAmount,
    pub max_phlo_limit: i64,
    pub required_sigs: i32,
    pub pos_multi_sig_public_keys: Vec<String>,
    pub pos_multi_sig_quorum: u32,
    pub native_token_name: String,
    pub native_token_symbol: String,
    pub native_token_decimals: u32,

    /// Operator-declared fs cap bundle (projected from the local
    /// HOCON's `storage.{oracle,consensus}-static-*` entries by
    /// `node::rust::configuration::provisioning_merge::project_bundle`).
    /// The validator feeds this to `default_blessed_terms` so its
    /// locally-reconstructed deploy list matches the ceremony master's.
    /// Mismatch → `BlockApproverProtocol::validate_candidate` returns
    /// a deploy-count-or-shape error at the length check in the
    /// blessed-contracts comparison, which is the correct behavior
    /// when leader and follower disagree on `fs_bundle`.
    pub fs_bundle: Vec<crate::rust::genesis::contracts::fs_genesis::BundleEntry>,

    /// Operator-declared snapshot cadence for consensus-fs state.
    /// Hardcoded `None` on the ceremony-master side today
    /// (`approve_block_protocol.rs:206`); threaded here so the two
    /// sides stay in sync when either lifts cadence from `None`.
    pub consensus_fs_snapshot_cadence: Option<u64>,
    pub protocol_version: i64,
}

impl GenesisInputs {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        vaults: Vec<Vault>,
        bonds: HashMap<crypto::rust::public_key::PublicKey, TokenAmount>,
        minimum_bond: TokenAmount,
        maximum_bond: TokenAmount,
        epoch_length: i32,
        quarantine_length: i32,
        number_of_active_validators: u32,
        fault_tolerance_threshold_ppm: i64,
        max_parent_depth: i32,
        deploy_lifespan: i64,
        min_phlo_price: TokenAmount,
        max_phlo_limit: i64,
        required_sigs: i32,
        pos_multi_sig_public_keys: Vec<String>,
        pos_multi_sig_quorum: u32,
        native_token_name: String,
        native_token_symbol: String,
        native_token_decimals: u32,
        fs_bundle: Vec<crate::rust::genesis::contracts::fs_genesis::BundleEntry>,
        consensus_fs_snapshot_cadence: Option<u64>,
        protocol_version: i64,
    ) -> Self {
        Self {
            vaults,
            bonds_bytes: bonds
                .iter()
                .map(|(pk, stake)| (pk.bytes.clone(), stake.clone()))
                .collect(),
            minimum_bond,
            maximum_bond,
            epoch_length,
            quarantine_length,
            number_of_active_validators,
            fault_tolerance_threshold_ppm,
            max_parent_depth,
            deploy_lifespan,
            min_phlo_price,
            max_phlo_limit,
            required_sigs,
            pos_multi_sig_public_keys,
            pos_multi_sig_quorum,
            native_token_name,
            native_token_symbol,
            native_token_decimals,
            fs_bundle,
            consensus_fs_snapshot_cadence,
            protocol_version,
        }
    }

    /// Whether `candidate` is the genesis these inputs build.
    pub async fn check(
        &self,
        runtime_manager: &RuntimeManager,
        candidate: &ApprovedBlockCandidate,
        shard_id: &str,
    ) -> Result<(), String> {
        validate_candidate(
            runtime_manager,
            candidate,
            self.required_sigs,
            &self.vaults,
            &self.bonds_bytes,
            self.minimum_bond.clone(),
            self.maximum_bond.clone(),
            self.epoch_length,
            self.quarantine_length,
            self.number_of_active_validators,
            self.fault_tolerance_threshold_ppm,
            self.max_parent_depth,
            self.deploy_lifespan,
            self.min_phlo_price.clone(),
            self.max_phlo_limit,
            shard_id,
            &self.pos_multi_sig_public_keys,
            self.pos_multi_sig_quorum,
            &self.native_token_name,
            &self.native_token_symbol,
            self.native_token_decimals,
            &self.fs_bundle,
            self.consensus_fs_snapshot_cadence,
            self.protocol_version,
        )
        .await
    }

    /// Whether `block` is the genesis these inputs build, whatever signature
    /// count the approved block that carried it names: its shard, its
    /// contents, and the hash it carries, which a node pins as its chain.
    pub async fn builds(
        &self,
        runtime_manager: &RuntimeManager,
        block: &models::rust::casper::protocol::casper_message::BlockMessage,
        shard_id: &str,
    ) -> Result<(), String> {
        if block.shard_id != shard_id {
            return Err(format!(
                "it belongs to shard {}, not {shard_id}",
                block.shard_id
            ));
        }
        if crate::rust::util::proto_util::hash_block(block) != block.block_hash {
            return Err("the hash it carries is not the hash of its contents".to_string());
        }
        let candidate = ApprovedBlockCandidate {
            block: block.clone(),
            required_sigs: self.required_sigs,
        };
        self.check(runtime_manager, &candidate, shard_id).await
    }
}

/// Rust port of `coop.rchain.casper.engine.BlockApproverProtocol` from Scala.
#[derive(Clone)]
pub struct BlockApproverProtocol<T: TransportLayer + Send + Sync + 'static> {
    validator_id: ValidatorIdentity,
    inputs: GenesisInputs,
    transport: Arc<T>,
    conf: Arc<RPConf>,
}

impl<T: TransportLayer + Send + Sync + 'static> BlockApproverProtocol<T> {
    /// Corresponds to Scala `BlockApproverProtocol.of` – constructor with basic validation.
    pub fn new(
        validator_id: ValidatorIdentity,
        inputs: GenesisInputs,
        transport: Arc<T>,
        conf: Arc<RPConf>,
    ) -> Result<Self, CasperError> {
        tracing::info!(
            required_sigs = inputs.required_sigs,
            "Validator configured required_sigs"
        );

        if inputs.bonds_bytes.len() <= inputs.required_sigs as usize {
            return Err(CasperError::RuntimeError(format!(
                "Required sigs ({}) must be smaller than the number of bonded validators ({})",
                inputs.required_sigs,
                inputs.bonds_bytes.len()
            )));
        }

        Ok(Self {
            validator_id,
            inputs,
            transport,
            conf,
        })
    }

    pub fn inputs(&self) -> &GenesisInputs { &self.inputs }

    /// Corresponds to Scala `BlockApproverProtocol.getBlockApproval` / `getApproval` –
    /// signs candidate ApprovedBlockCandidate and creates `BlockApproval`.
    pub fn get_block_approval(&self, candidate: &ApprovedBlockCandidate) -> BlockApproval {
        let sig_data = Blake2b256::hash(candidate.clone().to_proto().encode_to_vec());
        let sig = self.validator_id.signature(&sig_data);
        BlockApproval {
            candidate: candidate.clone(),
            sig,
        }
    }
}

/// Corresponds to Scala `BlockApproverProtocol.validateCandidate` – performs
/// full validation of the candidate genesis block.
#[allow(clippy::too_many_arguments)]
pub async fn validate_candidate(
    runtime_manager: &RuntimeManager,
    candidate: &ApprovedBlockCandidate,
    required_sigs: i32,
    vaults: &Vec<Vault>,
    bonds: &HashMap<Bytes, TokenAmount>,
    minimum_bond: TokenAmount,
    maximum_bond: TokenAmount,
    epoch_length: i32,
    quarantine_length: i32,
    number_of_active_validators: u32,
    fault_tolerance_threshold_ppm: i64,
    max_parent_depth: i32,
    deploy_lifespan: i64,
    min_phlo_price: TokenAmount,
    max_phlo_limit: i64,
    shard_id: &str,
    pos_multi_sig_public_keys: &[String],
    pos_multi_sig_quorum: u32,
    native_token_name: &str,
    native_token_symbol: &str,
    native_token_decimals: u32,
    fs_bundle: &[crate::rust::genesis::contracts::fs_genesis::BundleEntry],
    consensus_fs_snapshot_cadence: Option<u64>,
    protocol_version: i64,
) -> Result<(), String> {
    // Basic checks – required sigs, absence of system deploys, bonds equality
    if candidate.required_sigs < required_sigs {
        return Err(format!(
            "Candidate required_sigs mismatch: expected {}, got {}",
            required_sigs, candidate.required_sigs
        ));
    }

    let block = &candidate.block;
    if block.header.version != protocol_version {
        return Err(format!(
            "Candidate protocol version mismatch: expected {}, got {}",
            protocol_version, block.header.version
        ));
    }
    if !block.body.system_deploys.is_empty() {
        return Err("Candidate must not contain system deploys.".to_string());
    }

    // PoS is set up with every configured bond, as the ceremony master set it
    // up; the block's own bonds are the committee PoS picks from them.
    if block.body.state.bonds.is_empty()
        || !block
            .body
            .state
            .bonds
            .iter()
            .all(|bond| bonds.get(&bond.validator) == Some(&bond.stake))
    {
        return Err("Block bonds are not among the configured bonds.".to_string());
    }
    let validators: Vec<Validator> = bonds
        .iter()
        .map(|(pk_bytes, stake)| Validator {
            pk: crypto::rust::public_key::PublicKey::new(pk_bytes.clone()),
            stake: stake.clone(),
        })
        .collect();

    let pos_params = ProofOfStake {
        minimum_bond,
        maximum_bond,
        validators,
        epoch_length,
        quarantine_length,
        number_of_active_validators,
        // Must match the ceremony master's values: the pos_generator deploy
        // is replayed byte-for-byte, so any mismatch fails genesis
        // validation — ceremony participants must agree on the consensus
        // parameters like every other genesis parameter.
        fault_tolerance_threshold_ppm,
        max_parent_depth,
        deploy_lifespan,
        min_phlo_price,
        max_phlo_limit,
        pos_multi_sig_public_keys: pos_multi_sig_public_keys.to_vec(),
        pos_multi_sig_quorum,
    };

    tracing::info!(
        shard_id = %shard_id,
        pos_minimum_bond = %pos_params.minimum_bond,
        pos_maximum_bond = %pos_params.maximum_bond,
        pos_epoch_length = pos_params.epoch_length,
        pos_quarantine_length = pos_params.quarantine_length,
        vault_count = vaults.len(),
        "genesis parameters resolved",
    );

    // Expected blessed contracts.
    //
    // `fs_bundle` + `consensus_fs_snapshot_cadence` are threaded
    // in from the caller's local operator config so the validator's
    // locally-reconstructed deploy list matches the ceremony
    // master's byte-for-byte.  A mismatch here (e.g., leader's
    // bundle has entries the validator's config does not) surfaces
    // at the length check below as the specific
    // "Mismatch between number of candidate deploys and expected
    // number of deploys" error — the correct outcome when
    // leader and follower disagree on the fs bundle.
    //
    // Shape invariant: both sides project their `fs_bundle` from
    // the SAME HOCON block via
    // `node::rust::configuration::provisioning_merge::project_bundle`,
    // which is deterministic over its input.  Operators who want
    // their validators to approve a non-empty bundle must ship
    // the same `storage.{oracle,consensus}-static-*` entries to
    // every participant.
    let resource_policy = (protocol_version == crate::rust::v6::resource_policy::PROTOCOL_V7)
        .then(crate::rust::v6::resource_policy::ShardResourcePolicy::default);
    let genesis_blessed_contracts =
        crate::rust::genesis::genesis::Genesis::default_blessed_terms_with_policy(
            &pos_params,
            vaults,
            (i64::MAX as u64).into(),
            shard_id,
            native_token_name,
            native_token_symbol,
            native_token_decimals,
            fs_bundle,
            consensus_fs_snapshot_cadence,
            resource_policy.as_ref(),
        );

    let block_deploys: &Vec<ProcessedDeploy> = &block.body.deploys;

    if block_deploys.len() != genesis_blessed_contracts.len() {
        return Err(
            "Mismatch between number of candidate deploys and expected number of deploys."
                .to_string(),
        );
    }

    // Check deploys equality (order matters)
    let wrong_deploys: Vec<String> = block_deploys
        .iter()
        .zip(genesis_blessed_contracts.iter())
        .filter(|(candidate_deploy, expected_contract)| {
            candidate_deploy.deploy.data.term != expected_contract.data.term
        })
        .map(|(candidate_deploy, _)| {
            let term = &candidate_deploy.deploy.data.term;
            term.chars().take(100).collect::<String>()
        })
        .take(5)
        .collect();

    if !wrong_deploys.is_empty() {
        return Err(format!(
                "Genesis candidate deploys do not match expected blessed contracts.\nBad contracts (5 first):\n{}",
                wrong_deploys.join("\n")
            ));
    }

    // State hash checks
    let empty_state_hash = RuntimeManager::empty_state_hash_fixed();
    let state_hash = runtime_manager
        .replay_compute_state(
            &empty_state_hash,
            block_deploys.clone(),
            Vec::<ProcessedSystemDeploy>::new(),
            &rholang::rust::interpreter::system_processes::BlockData::from_block(block),
            None,
            true,
        )
        .await
        .map_err(|e| format!("Failed status during replay: {:?}.", e))?;

    if state_hash != block.body.state.post_state_hash {
        return Err("Tuplespace hash mismatch.".to_string());
    }

    // Bonds computed from tuplespace
    let tuplespace_bonds = runtime_manager
        .compute_bonds(&block.body.state.post_state_hash)
        .await
        .map_err(|e| format!("{:?}", e))?;

    let tuplespace_bonds_map: HashMap<Bytes, TokenAmount> = tuplespace_bonds
        .into_iter()
        .map(|b| (b.validator, b.stake))
        .collect();

    if &tuplespace_bonds_map != bonds {
        return Err("Tuplespace bonds don't match expected ones.".to_string());
    }

    let committee: HashMap<Bytes, TokenAmount> =
        crate::rust::genesis::genesis::Genesis::genesis_committee(
            runtime_manager,
            &block.body.state.post_state_hash,
            protocol_version,
        )
        .await
        .map_err(|e| format!("{:?}", e))?
        .into_iter()
        .map(|b| (b.validator, b.stake))
        .collect();
    let block_bonds: HashMap<Bytes, TokenAmount> = block
        .body
        .state
        .bonds
        .iter()
        .map(|b| (b.validator.clone(), b.stake.clone()))
        .collect();
    if block_bonds != committee {
        return Err("Block bonds are not the committee its state picks.".to_string());
    }

    Ok(())
}

impl<T: TransportLayer + Send + Sync + 'static> BlockApproverProtocol<T> {
    /// Corresponds to Scala `BlockApproverProtocol.unapprovedBlockPacketHandler` –
    /// verifies candidate message from peer and streams approval if valid.
    pub async fn unapproved_block_packet_handler(
        &self,
        runtime_manager: &RuntimeManager,
        peer: &PeerNode,
        unapproved_block: UnapprovedBlock,
        shard_id: &str,
    ) -> Result<(), CasperError> {
        let candidate = unapproved_block.candidate.clone();
        info!(
            "Received expected genesis block candidate from {}. Verifying...",
            peer.endpoint.host
        );

        match self
            .inputs
            .check(runtime_manager, &candidate, shard_id)
            .await
        {
            Ok(_) => {
                let approval = self.get_block_approval(&candidate);
                let packet = approval.to_proto().mk_packet();
                let blob = Blob {
                    sender: self.conf.local.clone(),
                    packet,
                };

                self.transport.stream(peer, &blob).await.map_err(|e| {
                    CasperError::RuntimeError(format!(
                        "Failed to stream BlockApproval to peer: {}",
                        e
                    ))
                })?;

                info!(
                    "Approved genesis block candidate from {}. Approval sent in response.",
                    peer.endpoint.host
                );
            }
            Err(err_msg) => {
                warn!(
                    "Received unexpected genesis block candidate from {} because: {}",
                    peer.endpoint.host, err_msg
                );
            }
        }

        Ok(())
    }
}
