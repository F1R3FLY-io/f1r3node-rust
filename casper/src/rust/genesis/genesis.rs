// See casper/src/main/scala/coop/rchain/casper/genesis/Genesis.scala

use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::signatures::signed::Signed;
use models::rhoapi::Par;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, Bond, DeployData, F1r3flyState, ProcessedDeploy,
};
use prost::bytes::Bytes;
use rholang::rust::interpreter::merging::mergeable_tags;
use rspace_plus_plus::rspace::merger::merging_logic::MergeType;
use shared::rust::token_amount::TokenAmount;

use super::contracts::proof_of_stake::ProofOfStake;
use super::contracts::standard_deploys;
use super::contracts::vault::Vault;
use crate::rust::errors::CasperError;
use crate::rust::util::proto_util;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::v6::genesis_wallets::{genesis_lines, genesis_supply_of};
use crate::rust::v6::hooks::{authority_addresses, genesis_authority};
use crate::rust::v6::resource_policy::{ShardGenesisPolicy, PROTOCOL_V6};

#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Genesis {
    pub shard_id: String,
    pub timestamp: i64,
    pub block_number: i64,
    pub proof_of_stake: ProofOfStake,
    pub vaults: Vec<Vault>,
    pub supply: TokenAmount,
    pub version: i64,
    /// Full display name of the native token (e.g. "F1R3CAP"). Baked into
    /// the `TokenMetadata` Rholang contract at genesis.
    pub native_token_name: String,
    /// Ticker symbol of the native token (e.g. "F1R3").
    pub native_token_symbol: String,
    /// Number of decimal places for native token display (dust per token = 10^decimals).
    pub native_token_decimals: u32,
    /// Static FsGenesis bundle entries — one per operator-provisioned
    /// (file or directory, logical name) pair that user deploys can
    /// resolve via `Fs.openFile(name, ...)` / `Fs.openDir(name, ...)`.
    /// Empty by default (MVP posture: `openFile` / `openDir` return
    /// `FSERR_UNSUPPORTED`); tests + production shards populate this
    /// via `GenesisParameters` customization.  Threaded into
    /// `standard_deploys::fs_generator`, which bakes the entries
    /// into the composed FsGenesis Rholang source.  Different
    /// bundles across leader and validators would produce
    /// different fs_generator deploys → genesis diverges → peering
    /// handshake rejects.
    pub fs_bundle: Vec<super::contracts::fs_genesis::BundleEntry>,
    /// Consensus-mode FsGenesis snapshot cadence — the deploy-count
    /// interval at which the WAL-snapshot schedule fires under
    /// `BundleConsensusMode::Consensus`.  `None` disables the
    /// scheduler (MVP posture).  Baked into the composed FsGenesis
    /// deploy term, so a cadence drift between leader and validator
    /// surfaces as a genesis divergence at `validate_candidate`.
    pub consensus_fs_snapshot_cadence: Option<u64>,
}

impl Genesis {
    pub fn non_negative_mergeable_tag_name() -> Par {
        mergeable_tags::non_negative_mergeable_tag_name()
    }

    pub fn bitmask_or_mergeable_tag_name() -> Par {
        mergeable_tags::bitmask_or_mergeable_tag_name()
    }

    pub fn default_mergeable_tags() -> HashMap<Par, MergeType> {
        mergeable_tags::default_mergeable_tags()
    }

    pub fn default_mergeable_tags_arc() -> Arc<HashMap<Par, MergeType>> {
        Arc::new(Self::default_mergeable_tags())
    }

    pub fn default_blessed_terms_with_timestamp(
        timestamp: i64,
        pos_params: &ProofOfStake,
        vaults: &Vec<Vault>,
        supply: TokenAmount,
        shard_id: &str,
        native_token_name: &str,
        native_token_symbol: &str,
        native_token_decimals: u32,
        fs_bundle: &[super::contracts::fs_genesis::BundleEntry],
        consensus_fs_snapshot_cadence: Option<u64>,
    ) -> Vec<Signed<DeployData>> {
        Self::default_blessed_terms_with_timestamp_policy(
            timestamp,
            pos_params,
            vaults,
            supply,
            shard_id,
            native_token_name,
            native_token_symbol,
            native_token_decimals,
            fs_bundle,
            consensus_fs_snapshot_cadence,
            None,
        )
    }

    pub fn default_blessed_terms_with_timestamp_policy(
        timestamp: i64,
        pos_params: &ProofOfStake,
        vaults: &Vec<Vault>,
        // Changed by the dev merge of 2026-11-18 (DR-138): dev's genesis
        // supply is a `TokenAmount` (the uint256 series, dev PR #881).
        // supply: i64,
        supply: TokenAmount,
        shard_id: &str,
        native_token_name: &str,
        native_token_symbol: &str,
        native_token_decimals: u32,
        fs_bundle: &[super::contracts::fs_genesis::BundleEntry],
        consensus_fs_snapshot_cadence: Option<u64>,
        resource_policy: Option<&ShardGenesisPolicy>,
    ) -> Vec<Signed<DeployData>> {
        // Splits initial vaults creation in multiple deploys (batches)
        const BATCH_SIZE: usize = 100;

        // Create vault deploys only if vaults are not empty
        let mut vault_deploys = Vec::new();
        if resource_policy.is_some() {
            let lines = genesis_lines(vaults).expect("wallets.txt is checked before genesis");
            let batches: Vec<_> = lines.chunks(BATCH_SIZE).collect();
            for (idx, batch) in batches.iter().enumerate() {
                vault_deploys.push(standard_deploys::rev_stacks_generator(
                    batch,
                    timestamp + idx as i64,
                    shard_id,
                ));
            }
            let authority = genesis_authority(pos_params)
                .expect("the hook authority is checked before genesis");
            vault_deploys.push(standard_deploys::rev_hooks_generator(
                authority.threshold(),
                &authority_addresses(&authority),
                timestamp + batches.len() as i64,
                shard_id,
            ));
            vault_deploys.push(standard_deploys::rev_bonds_generator(
                &pos_params.validators,
                timestamp + batches.len() as i64 + 1,
                shard_id,
            ));
        } else if !vaults.is_empty() {
            let batch_count = (vaults.len() + BATCH_SIZE - 1) / BATCH_SIZE;
            vault_deploys.reserve(batch_count);

            for (idx, chunk) in vaults.chunks(BATCH_SIZE).enumerate() {
                let is_last_batch = idx == batch_count - 1;
                let deploy_timestamp = timestamp + idx as i64;

                let batch_vaults = chunk.to_vec();

                let deploy = standard_deploys::vaults_generator(
                    batch_vaults,
                    supply.clone(),
                    deploy_timestamp,
                    is_last_batch,
                    shard_id,
                );

                vault_deploys.push(deploy);
            }
        }

        // Order of deploys is important for Registry to work correctly
        // - dependencies must be defined first in the list
        let registry = standard_deploys::registry(shard_id);
        let versioned_registry = standard_deploys::versioned_registry(shard_id);
        let list_ops = standard_deploys::list_ops(shard_id);
        let either = standard_deploys::either(shard_id);
        let non_negative_number = standard_deploys::non_negative_number(shard_id);
        let make_mint = standard_deploys::make_mint(shard_id);
        let auth_key = standard_deploys::auth_key(shard_id);
        let v6 = resource_policy.is_some();
        let system_vault = if v6 {
            standard_deploys::system_vault_v6(shard_id)
        } else {
            standard_deploys::system_vault(shard_id)
        };
        let multi_sig_system_vault =
            (!v6).then(|| standard_deploys::multi_sig_system_vault(shard_id));
        let stack = standard_deploys::stack(shard_id);
        let token_metadata = standard_deploys::token_metadata_with_policy(
            native_token_name,
            native_token_symbol,
            native_token_decimals,
            shard_id,
            resource_policy,
        );
        let pos_generator = if v6 {
            standard_deploys::pos_v6_generator(pos_params, shard_id)
        } else {
            standard_deploys::pos_generator(pos_params, shard_id)
        };
        // File I/O FIP MVP: shared-Fs model with empty static bundle +
        // no snapshot cadence.  Config-driven bundle / cadence
        // threading (fs_bundle / consensus_fs_snapshot_cadence on
        // the Genesis struct) is a follow-up slice; the MVP posture
        // is "the Fs cap exists at genesis but openFile / openDir
        // return FSERR_UNSUPPORTED for every logical name — stdio
        // methods work".  See fs_genesis module docstring.
        //
        // Safe to invoke now: slices 5.31-5.35 landed the fs-native
        // URN registration behind a reducer-level filter (default
        // true = reject user deploys) with per-play / per-replay
        // toggles around genesis.  FsGenesis's composed source binds
        // the raw fs_* primitives via the toggled-off filter; user
        // deploys attempting the same get a ReduceError.
        let fs_generator =
            standard_deploys::fs_generator(shard_id, fs_bundle, consensus_fs_snapshot_cadence);

        let mut all_deploys = Vec::with_capacity(13 + vault_deploys.len());
        all_deploys.push(registry);
        all_deploys.push(versioned_registry);
        all_deploys.push(list_ops);
        all_deploys.push(either);
        all_deploys.push(non_negative_number);
        all_deploys.push(make_mint);
        all_deploys.push(auth_key);
        all_deploys.push(system_vault);
        all_deploys.extend(multi_sig_system_vault);
        all_deploys.push(stack);
        all_deploys.push(token_metadata);
        all_deploys.extend(vault_deploys);
        all_deploys.push(pos_generator);
        all_deploys.push(fs_generator);

        all_deploys
    }

    pub fn default_blessed_terms(
        pos_params: &ProofOfStake,
        vaults: &Vec<Vault>,
        supply: TokenAmount,
        shard_id: &str,
        native_token_name: &str,
        native_token_symbol: &str,
        native_token_decimals: u32,
        fs_bundle: &[super::contracts::fs_genesis::BundleEntry],
        consensus_fs_snapshot_cadence: Option<u64>,
    ) -> Vec<Signed<DeployData>> {
        Self::default_blessed_terms_with_policy(
            pos_params,
            vaults,
            supply,
            shard_id,
            native_token_name,
            native_token_symbol,
            native_token_decimals,
            fs_bundle,
            consensus_fs_snapshot_cadence,
            None,
        )
    }

    pub fn default_blessed_terms_with_policy(
        pos_params: &ProofOfStake,
        vaults: &Vec<Vault>,
        // Changed by the dev merge of 2026-11-18 (DR-138): dev's genesis
        // supply is a `TokenAmount` (the uint256 series, dev PR #881).
        // supply: i64,
        supply: TokenAmount,
        shard_id: &str,
        native_token_name: &str,
        native_token_symbol: &str,
        native_token_decimals: u32,
        fs_bundle: &[super::contracts::fs_genesis::BundleEntry],
        consensus_fs_snapshot_cadence: Option<u64>,
        resource_policy: Option<&ShardGenesisPolicy>,
    ) -> Vec<Signed<DeployData>> {
        // Use hardcoded timestamp for backwards compatibility
        const BASE_TIMESTAMP: i64 = 1565818101792;
        Self::default_blessed_terms_with_timestamp_policy(
            BASE_TIMESTAMP,
            pos_params,
            vaults,
            supply,
            shard_id,
            native_token_name,
            native_token_symbol,
            native_token_decimals,
            fs_bundle,
            consensus_fs_snapshot_cadence,
            resource_policy,
        )
    }

    /// Every token comes from a genesis wallet or bond, and transfers only
    /// move tokens, so a total within range keeps every balance within range.
    fn validate_total_allocation(
        vaults: &[Vault],
        validators: &[super::contracts::validator::Validator],
    ) -> Result<(), CasperError> {
        let wallets = vaults
            .iter()
            .map(|vault| vault.initial_balance.as_bigint())
            .sum::<num_bigint::BigInt>();
        let bonds = validators
            .iter()
            .map(|validator| validator.stake.as_bigint())
            .sum::<num_bigint::BigInt>();
        TokenAmount::new(wallets + bonds)
            .map(|_| ())
            .map_err(|error| {
                CasperError::RuntimeError(format!("genesis wallets and bonds in total: {error}"))
            })
    }

    pub async fn create_genesis_block(
        runtime_manager: &RuntimeManager,
        genesis: &Genesis,
    ) -> Result<BlockMessage, CasperError> {
        Self::create_genesis_block_with_policy(runtime_manager, genesis, None).await
    }

    pub async fn create_genesis_block_with_policy(
        runtime_manager: &RuntimeManager,
        genesis: &Genesis,
        resource_policy: Option<&ShardGenesisPolicy>,
    ) -> Result<BlockMessage, CasperError> {
        // Changed by DR-134 (DR-66 item 5): a genesis requires the active
        // offered-funded protocol-6 resource policy, checked before execution.
        // if let Some(policy) = resource_policy {
        //     policy
        //         .validate_context(
        //             genesis.version,
        //             &genesis.shard_id,
        //             genesis.native_token_decimals,
        //         )
        //         .map_err(|error| CasperError::RuntimeError(error.to_string()))?;
        // }
        // Changed by the ca-canary merge of 2026-11-25 (row F2(a)): the policy is the
        // composite shard policy. Its schedule passes the branch's checks above, and
        // ca-canary's checks follow: protocol 6 (P1-03 D3), the caps, the genesis
        // wallets, the hook authority and the supply.
        let policy = resource_policy
            .filter(|policy| policy.schedule.offered_funded_v6_active())
            .ok_or_else(
                crate::rust::util::rholang::costacc::offered_only::protocol_6_genesis_required,
            )?;
        if genesis.version != PROTOCOL_V6 {
            return Err(CasperError::RuntimeError(format!(
                "a shard resource policy needs a protocol {PROTOCOL_V6} genesis, not version {}",
                genesis.version
            )));
        }
        policy.caps.check().map_err(CasperError::RuntimeError)?;
        policy
            .schedule
            .validate_context(
                genesis.version,
                &genesis.shard_id,
                genesis.native_token_decimals,
            )
            .map_err(|error| CasperError::RuntimeError(error.to_string()))?;
        genesis_lines(&genesis.vaults)?;
        genesis_authority(&genesis.proof_of_stake)?;
        genesis_supply_of(&genesis.vaults, &genesis.proof_of_stake)?;
        // Added by the dev merge of 2026-11-18 (DR-138): dev's cap on the
        // genesis wallets and bonds in total (class a, a fix), checked after
        // the branch's protocol-6 policy gate.
        Self::validate_total_allocation(&genesis.vaults, &genesis.proof_of_stake.validators)?;
        let blessed_terms = Self::default_blessed_terms_with_policy(
            &genesis.proof_of_stake,
            &genesis.vaults,
            genesis.supply.clone(),
            &genesis.shard_id,
            &genesis.native_token_name,
            &genesis.native_token_symbol,
            genesis.native_token_decimals,
            &genesis.fs_bundle,
            genesis.consensus_fs_snapshot_cadence,
            resource_policy,
        );

        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 7, P2-03): the genesis
        // is protocol 6, so its runtime registers `rho:rev:wallet` for `SystemVaultV6.rho`. The
        // line was `.compute_genesis(blessed_terms, genesis.timestamp, genesis.block_number)`.
        let (start_hash, state_hash, processed_deploys) = runtime_manager
            .compute_v6_genesis(blessed_terms, genesis.timestamp, genesis.block_number)
            .await?;

        let block_message =
            Self::create_processed_deploy(genesis, start_hash, state_hash, processed_deploys);

        Ok(block_message)
    }

    fn create_processed_deploy(
        genesis: &Genesis,
        start_hash: StateHash,
        state_hash: StateHash,
        processed_deploys: Vec<ProcessedDeploy>,
    ) -> BlockMessage {
        let state = F1r3flyState {
            pre_state_hash: start_hash,
            post_state_hash: state_hash,
            block_number: genesis.block_number,
            bonds: Self::bonds_proto(&genesis.proof_of_stake),
        };

        let failed_deploys: Vec<_> = processed_deploys
            .iter()
            .filter(|deploy| deploy.is_failed)
            .collect();

        assert!(failed_deploys.is_empty(), "Failed deploys found");

        let sorted_deploys: Vec<_> = processed_deploys
            .into_iter()
            .filter(|deploy| !deploy.is_failed)
            .map(|mut deploy| {
                use prost::Message;
                deploy.deploy_log.sort_by(|a, b| {
                    let a_bytes = a.to_proto().encode_to_vec();
                    let b_bytes = b.to_proto().encode_to_vec();
                    a_bytes.cmp(&b_bytes)
                });
                deploy
            })
            .collect();

        let body = Body {
            state,
            deploys: sorted_deploys.into_iter().map(Into::into).collect(),
            rejected_deploys: Vec::new(),
            system_deploys: Vec::new(),
            extra_bytes: Bytes::new(),
            applied_from_scope: Vec::new(),
            merge_base: Bytes::new(),
            v6: None,
        };

        let header = proto_util::block_header(Vec::new(), genesis.version, genesis.timestamp);
        proto_util::unsigned_block_proto(body, header, Vec::new(), genesis.shard_id.clone(), None)
    }

    fn bonds_proto(proof_of_stake: &ProofOfStake) -> Vec<Bond> {
        let mut bonds: Vec<_> = proof_of_stake
            .validators
            .iter()
            .map(|validator| (validator.pk.clone(), validator.stake.clone()))
            .collect();

        bonds.sort_by_key(|(pk, _)| pk.bytes.clone());

        bonds
            .into_iter()
            .map(|(pk, stake)| Bond {
                validator: pk.bytes.into(),
                stake,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn genesis_total_allocation_is_capped_at_the_token_maximum() {
        use rholang::rust::interpreter::util::vault_address::VaultAddress;

        use super::super::contracts::standard_deploys;
        use super::super::contracts::validator::Validator;

        let vault = |balance: TokenAmount| Vault {
            vault_address: VaultAddress::from_public_key(&standard_deploys::POS_GENERATOR_PUB_KEY)
                .unwrap(),
            initial_balance: balance,
        };
        let validators = [Validator {
            pk: standard_deploys::POS_GENERATOR_PUB_KEY.clone(),
            stake: 1.into(),
        }];
        let below_bond = TokenAmount::new(TokenAmount::max().into_bigint() - 1u8).unwrap();
        assert!(Genesis::validate_total_allocation(&[vault(below_bond)], &validators).is_ok());
        assert!(
            Genesis::validate_total_allocation(&[vault(TokenAmount::max())], &validators).is_err()
        );
    }

    /// Pin that default_blessed_terms includes a deploy signed by
    /// FS_GENERATOR_PK — the fs_generator deploy that publishes the
    /// shared Fs cap at genesis.  A regression that silently drops
    /// fs_generator from the deploy list would leave the Fs cap
    /// unpublished at `fs_genesis_uri(FS_GENERATOR_PUB_KEY)` and
    /// every deploy's `rl!(fs_genesis_uri)` lookup would stall.
    #[test]
    fn default_blessed_terms_includes_fs_generator_deploy() {
        use super::super::contracts::standard_deploys;
        use super::super::contracts::validator::Validator;

        let pos_params = ProofOfStake {
            minimum_bond: 1.into(),
            maximum_bond: TokenAmount::max(),
            validators: vec![Validator {
                pk: standard_deploys::POS_GENERATOR_PUB_KEY.clone(),
                stake: 100.into(),
            }],
            epoch_length: 10,
            quarantine_length: 20,
            number_of_active_validators: 1,
            fault_tolerance_threshold_ppm: 100_000,
            max_parent_depth: 1,
            deploy_lifespan: 1,
            min_phlo_price: (1).into(),
            max_phlo_limit: 20_000_000,
            pos_multi_sig_public_keys: vec![hex::encode(
                &*standard_deploys::POS_GENERATOR_PUB_KEY.bytes,
            )],
            pos_multi_sig_quorum: 1,
        };
        let deploys = Genesis::default_blessed_terms(
            &pos_params,
            &vec![],
            0.into(),
            "root",
            "F1R3CAP",
            "F1R3",
            18,
            &[],
            None,
        );
        let fs_pk = &*standard_deploys::FS_GENERATOR_PUB_KEY;
        let found = deploys.iter().any(|d| d.pk.bytes == fs_pk.bytes);
        assert!(
            found,
            "default_blessed_terms must include a deploy signed by \
             FS_GENERATOR_PK; otherwise the Fs cap never gets published \
             at genesis and every rl!(fs_genesis_uri) lookup stalls.  \
             Found {} deploys with signer pubkeys: {:?}",
            deploys.len(),
            deploys
                .iter()
                .map(|d| hex::encode(&d.pk.bytes))
                .collect::<Vec<_>>()
        );
    }
}
