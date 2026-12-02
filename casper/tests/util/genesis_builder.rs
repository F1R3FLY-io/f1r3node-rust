// See casper/src/test/scala/coop/rchain/casper/util/GenesisBuilder.scala

use std::collections::HashMap;
use std::path::PathBuf;

use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::errors::CasperError;
use casper::rust::genesis::contracts::proof_of_stake::ProofOfStake;
use casper::rust::genesis::contracts::validator::Validator;
use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::construct_deploy::{DEFAULT_PUB, DEFAULT_PUB2, DEFAULT_SEC, DEFAULT_SEC2};
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use crypto::rust::hash::blake2b256::Blake2b256;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use dashmap::DashMap;
use lazy_static::lazy_static;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, Bond, F1r3flyState, Header,
};
use models::rust::phlo_schedule::PhloGenesisPolicy;
use prost::bytes;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use shared::rust::token_amount::TokenAmount;
use tempfile::TempDir;

use crate::util::rholang::resources::{generate_scope_id, mk_test_rnode_store_manager_shared};

pub type GenesisParameters = (
    Vec<(PrivateKey, PublicKey)>,
    Vec<(PrivateKey, PublicKey)>,
    Genesis,
);

lazy_static! {

  pub static ref DEFAULT_VALIDATOR_KEY_PAIRS: [(PrivateKey, PublicKey); 4] = {
    std::array::from_fn(|_| {
      let secp = Secp256k1;
      let (secret_key, public_key) = secp.new_key_pair();
      (secret_key, public_key)
    })
  };

  pub static ref DEFAULT_VALIDATOR_SKS: [PrivateKey; 4] = {
    std::array::from_fn(|i| DEFAULT_VALIDATOR_KEY_PAIRS[i].0.clone())
  };

  pub static ref DEFAULT_VALIDATOR_PKS: [PublicKey; 4] = {
    std::array::from_fn(|i| DEFAULT_VALIDATOR_KEY_PAIRS[i].1.clone())
  };

  // Extra genesis vault key pairs (beyond DEFAULT_SEC/DEFAULT_PUB and DEFAULT_SEC2/DEFAULT_PUB2)
  // These are used for additional validators (indices 3+) and must be static for cache consistency
  pub static ref EXTRA_GENESIS_VAULT_KEY_PAIRS: [(PrivateKey, PublicKey); 4] = {
    std::array::from_fn(|_| {
      let secp = Secp256k1;
      let (secret_key, public_key) = secp.new_key_pair();
      (secret_key, public_key)
    })
  };

  pub static ref DEFAULT_POS_MULTI_SIG_PUBLIC_KEYS: [String; 3] = [
      "04db91a53a2b72fcdcb201031772da86edad1e4979eb6742928d27731b1771e0bc40c9e9c9fa6554bdec041a87cee423d6f2e09e9dfb408b78e85a4aa611aad20c".to_string(),
      "042a736b30fffcc7d5a58bb9416f7e46180818c82b15542d0a7819d1a437aa7f4b6940c50db73a67bfc5f5ec5b5fa555d24ef8339b03edaa09c096de4ded6eae14".to_string(),
      "047f0f0f5bbe1d6d1a8dac4d88a3957851940f39a57cd89d55fe25b536ab67e6d76fd3f365c83e5bfe11fe7117e549b1ae3dd39bfc867d1c725a4177692c4e7754".to_string(),
  ];

  // STATIC CACHE: Shared across all GenesisBuilder instances
  static ref GENESIS_CACHE: DashMap<(GenesisParameters, Option<PhloGenesisPolicy>), GenesisContext> = DashMap::new();
}

// Static cache counters for diagnostics
use std::sync::atomic::{AtomicU64, Ordering};
static CACHE_ACCESSES: AtomicU64 = AtomicU64::new(0);
static CACHE_MISSES: AtomicU64 = AtomicU64::new(0);

/// Added by step F0 of gap G1 (user decision C1): the balance of each funded
/// vault of an offered genesis. It covers the hold of an offer that holds its
/// whole signed limit, the limit times the price plus the fee.
pub const OFFERED_TEST_VAULT_BALANCE: u64 = 1_000_000_000_000;

// Changed by the dev merge of 2026-11-18 (DR-138): dev derives `Default`
// (cdf339acc). A derived default would build the genesis without the
// offered-funded policy, which DR-134 removed from tests, so `Default` is
// `new`, the offered-funded v6 builder (the impl after the struct).
// #[derive(Default)]
pub struct GenesisBuilder {
    vaults: Option<Vec<Vault>>,
    resource_policy: Option<PhloGenesisPolicy>,
    /// Added by DR-116 (gap G6): build a protocol-6 offered-funded genesis.
    offered_v6: bool,
}

// Added by the dev merge of 2026-11-18 (DR-138): see the note above the struct.
impl Default for GenesisBuilder {
    fn default() -> Self { Self::new() }
}

impl GenesisBuilder {
    // Changed by DR-134 (DR-66 item 1): test genesis uses protocol 6 with the
    // offered-funded resource policy, so `new` builds the same genesis as
    // `offered_v6`.
    // pub fn new() -> Self {
    //     Self {
    //         vaults: None,
    //         resource_policy: None,
    //         offered_v6: false,
    //     }
    // }
    pub fn new() -> Self { Self::offered_v6() }

    /// Added by DR-116 (gap G6): a builder for a genesis with the offered-funded
    /// v6 resource policy, header version 6 and minimum phlo price 1. Every
    /// deploy on such a chain is an offered envelope. Step F0 of gap G1 gives
    /// each funded vault `OFFERED_TEST_VAULT_BALANCE`.
    pub fn offered_v6() -> Self {
        Self {
            vaults: None,
            resource_policy: Some(crate::helper::offered_deploy::offered_v6_policy()),
            offered_v6: true,
        }
    }

    pub fn with_vaults(mut self, vaults: Vec<Vault>) -> Self {
        self.vaults = Some(vaults);
        self
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1; window gate 4.1): `with_resource_policy`,
    // whose callers (the offered source-cap, gateway-slot and prepaid API tests and the funded API
    // test's policy builder) the change deletes or retires. Every builder keeps the offered v6 policy
    // that `new` sets. Restore:
    // git show 14b867d52:casper/tests/util/genesis_builder.rs | sed -n '133,136p'

    /// Added by DR-134 (DR-66 item 5): the parameters of an offered-funded v6
    /// genesis, as `offered_v6` builds it: header version 6, a minimum phlo
    /// price of at least 1 (a test may set a higher one), and at least
    /// `OFFERED_TEST_VAULT_BALANCE` in every funded vault (a test may set a
    /// higher one). A test that compares its own parameters with the built
    /// genesis applies it too. The adjustment is idempotent.
    pub fn apply_offered_v6(parameters: &mut GenesisParameters) {
        parameters.2.version = 6;
        // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): dev holds the
        // minimum price and the vault balances as `TokenAmount`.
        // parameters.2.proof_of_stake.min_phlo_price =
        //     parameters.2.proof_of_stake.min_phlo_price.max(1);
        parameters.2.proof_of_stake.min_phlo_price = std::cmp::max(
            parameters.2.proof_of_stake.min_phlo_price.clone(),
            TokenAmount::from(1),
        );
        for vault in parameters.2.vaults.iter_mut() {
            // if vault.initial_balance > 0 {
            //     vault.initial_balance = u128::from(OFFERED_TEST_VAULT_BALANCE);
            // Changed by the dev merge of 2026-11-18 (DR-138): dev's uint256
            // bonding test (ddf2e6401) funds a vault far above the offered
            // balance and bonds more than the offered balance. The offered
            // balance is a lower bound for each funded vault, as the minimum
            // price is, so a larger balance stays.
            // if !vault.initial_balance.is_zero() {
            //     vault.initial_balance = TokenAmount::from(OFFERED_TEST_VAULT_BALANCE);
            // }
            if !vault.initial_balance.is_zero() {
                vault.initial_balance = std::cmp::max(
                    vault.initial_balance.clone(),
                    TokenAmount::from(OFFERED_TEST_VAULT_BALANCE),
                );
            }
        }
    }

    pub fn create_bonds(validators: Vec<PublicKey>) -> HashMap<PublicKey, TokenAmount> {
        validators
            .into_iter()
            .enumerate()
            .map(|(i, v)| (v, (i as u64) * 2 + 1))
            .map(|(key, stake)| (key, stake.into()))
            .collect()
    }

    pub fn build_test_genesis(validator_key_pairs: Vec<(PrivateKey, PublicKey)>) -> BlockMessage {
        let validator_pks: Vec<PublicKey> = validator_key_pairs
            .iter()
            .map(|(_, pk)| pk.clone())
            .collect();

        let bonds_map = Self::create_bonds(validator_pks);

        // Convert to the Bond format used in genesis block
        let bonds: Vec<Bond> = bonds_map
            .into_iter()
            .map(|(public_key, stake)| Bond {
                validator: public_key.bytes.clone(),
                stake,
            })
            .collect();

        let state = F1r3flyState {
            pre_state_hash: bytes::Bytes::new(),
            post_state_hash: bytes::Bytes::new(),
            block_number: 0,
            bonds,
        };

        let body = Body {
            state,
            deploys: vec![],
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: bytes::Bytes::new(),
            applied_from_scope: vec![],
            merge_base: bytes::Bytes::new(),
            v6: None,
        };

        let header = Header {
            parents_hash_list: vec![],
            timestamp: 0, // Using 0 like in GenesisBuilder
            version: 1,
            extra_bytes: bytes::Bytes::new(),
            chain_id: bytes::Bytes::new(),
        };

        BlockMessage {
            block_hash: bytes::Bytes::from(Blake2b256::hash(b"test_genesis".to_vec())), // Create a deterministic hash
            header,
            body,
            justifications: vec![],
            sender: bytes::Bytes::new(),
            seq_num: 0,
            sig: bytes::Bytes::new(),
            sig_algorithm: "secp256k1".to_string(),
            shard_id: "root".to_string(), // Using "root" like in GenesisBuilder
            extra_bytes: bytes::Bytes::new(),
        }
    }

    #[allow(clippy::type_complexity)]
    pub fn build_genesis_parameters_with_defaults(
        bonds_function: Option<fn(Vec<PublicKey>) -> HashMap<PublicKey, TokenAmount>>,
        validators_num: Option<usize>,
    ) -> GenesisParameters {
        let bonds_function = bonds_function.unwrap_or(Self::create_bonds);
        let validators_num = validators_num.unwrap_or(4);

        Self::build_genesis_parameters(
            DEFAULT_VALIDATOR_KEY_PAIRS
                .iter()
                .take(validators_num)
                .cloned()
                .collect(),
            &bonds_function(
                DEFAULT_VALIDATOR_PKS
                    .iter()
                    .take(validators_num)
                    .cloned()
                    .collect(),
            ),
        )
    }

    pub fn build_genesis_parameters(
        validator_key_pairs: Vec<(PrivateKey, PublicKey)>,
        bonds: &HashMap<PublicKey, TokenAmount>,
    ) -> GenesisParameters {
        let mut genesis_vaults: Vec<(PrivateKey, PublicKey)> = vec![
            (DEFAULT_SEC.clone(), DEFAULT_PUB.clone()),
            (DEFAULT_SEC2.clone(), DEFAULT_PUB2.clone()),
        ];

        // Use static key pairs for cache consistency (indices 3+ need extra vault keys)
        let extra_count = validator_key_pairs.len().saturating_sub(2);
        for i in 0..extra_count {
            if i < EXTRA_GENESIS_VAULT_KEY_PAIRS.len() {
                genesis_vaults.push(EXTRA_GENESIS_VAULT_KEY_PAIRS[i].clone());
            } else {
                // Fallback for more validators than we have static keys
                let secp = Secp256k1;
                let (secret_key, public_key) = secp.new_key_pair();
                genesis_vaults.push((secret_key, public_key));
            }
        }

        let vaults: Vec<Vault> = genesis_vaults
            .iter()
            .map(|(_, pk)| Self::predefined_vault(pk))
            .collect::<Vec<Vault>>()
            .into_iter()
            .chain(bonds.keys().map(|pk| {
                // Initial validator vaults contain 0 Rev
                VaultAddress::from_public_key(pk)
                    .map(|vault_address| Vault {
                        vault_address,
                        initial_balance: 0.into(),
                    })
                    .expect("GenesisBuilder: Failed to create rev address")
            }))
            .collect();

        (validator_key_pairs, genesis_vaults, Genesis {
            shard_id: "root".to_string(),
            timestamp: 0,
            proof_of_stake: ProofOfStake {
                minimum_bond: 1.into(),
                maximum_bond: (i64::MAX as u64).into(),
                // Epoch length is set to large number to prevent trigger of epoch change
                // in PoS close block method, which causes block merge conflicts
                // - epoch change can be set as a parameter in Rholang tests (e.g. PoSSpec)
                epoch_length: 1000,
                quarantine_length: 50000,
                number_of_active_validators: 100,
                fault_tolerance_threshold_ppm: 0,
                max_parent_depth: 15,
                deploy_lifespan: 50,
                min_phlo_price: (0).into(),
                // Changed by the ca-canary merge of 2026-11-25 (D4): every
                // offered test deploy signs `OFFER_PHLO_LIMIT` (1,000,000)
                // phlo, so the test cap admits that limit. The cap tests use
                // values relative to the cap. (Part 4b corrected the number
                // in this note, which was 100,000,000 before part 4a, O-8.)
                // It was:
                // max_phlo_limit: 20_000_000,
                max_phlo_limit: 100_000_000,
                validators: bonds
                    .iter()
                    .map(|(pk, stake)| Validator {
                        pk: pk.clone(),
                        stake: stake.clone(),
                    })
                    .collect(),
                pos_multi_sig_public_keys: DEFAULT_POS_MULTI_SIG_PUBLIC_KEYS.to_vec(),
                pos_multi_sig_quorum: DEFAULT_POS_MULTI_SIG_PUBLIC_KEYS.len() as u32 - 1,
            },
            vaults,
            supply: (i64::MAX as u64).into(),
            block_number: 0,
            version: 1,
            native_token_name: "F1R3CAP".to_string(),
            native_token_symbol: "F1R3".to_string(),
            native_token_decimals: 8,
            fs_bundle: Vec::new(),
            consensus_fs_snapshot_cadence: None,
        })
    }

    fn predefined_vault(pubkey: &PublicKey) -> Vault {
        Vault {
            vault_address: VaultAddress::from_public_key(pubkey)
                .expect("GenesisBuilder: Failed to create rev address"),
            initial_balance: 9000000.into(),
        }
    }

    pub async fn build_genesis_with_parameters(
        &mut self,
        parameters: Option<GenesisParameters>,
    ) -> Result<GenesisContext, CasperError> {
        let mut parameters =
            parameters.unwrap_or(Self::build_genesis_parameters_with_defaults(None, None));
        // Changed by DR-134 (DR-66 item 5): the adjustment is shared with tests
        // that compare their own parameters with the built genesis.
        // if self.offered_v6 {
        //     parameters.2.version = 6;
        //     parameters.2.proof_of_stake.min_phlo_price = 1;
        //     for vault in parameters.2.vaults.iter_mut() {
        //         if vault.initial_balance > 0 {
        //             vault.initial_balance = u128::from(OFFERED_TEST_VAULT_BALANCE);
        //         }
        //     }
        // }
        if self.offered_v6 {
            Self::apply_offered_v6(&mut parameters);
        }
        // Added by DR-134 (DR-66 item 1): the vaults of `with_vaults` replace the
        // vaults of the parameters before the cache lookup. The cache key then
        // holds the vaults that the genesis contains. A genesis with its own vaults
        // thus does not share a cache entry with the funded genesis of the same
        // parameters, for example the RhoSpec genesis and the offered genesis.
        if let Some(vaults) = &self.vaults {
            parameters.2.vaults = vaults.clone();
        }
        CACHE_ACCESSES.fetch_add(1, Ordering::SeqCst);

        let key = (parameters.clone(), self.resource_policy.clone());
        if GENESIS_CACHE.contains_key(&key) {
            Ok(GENESIS_CACHE.get(&key).unwrap().value().clone())
        } else {
            let context = self.do_build_genesis(&parameters).await?;
            GENESIS_CACHE.insert(key, context.clone());
            Ok(context)
        }
    }

    async fn do_build_genesis(
        &mut self,
        parameters: &GenesisParameters,
    ) -> Result<GenesisContext, CasperError> {
        let cache_misses = CACHE_MISSES.fetch_add(1, Ordering::SeqCst) + 1;
        let cache_accesses = CACHE_ACCESSES.load(Ordering::SeqCst);
        println!(
            "Genesis block cache miss, building a new genesis. Cache misses: {} / {} ({:.2}%) cache accesses.",
            cache_misses,
            cache_accesses,
            (cache_misses as f64 / cache_accesses as f64) * 100.0
        );

        let (validator_key_pairs, genesis_vaults, mut genesis_parameters) = parameters.clone();

        // If vaults were provided via with_vaults(), use them instead of default vaults
        if let Some(ref vaults) = self.vaults {
            genesis_parameters.vaults = vaults.clone();
        }

        // With shared LMDB, we don't need to create a separate directory for storage.
        // Use the shared LMDB path instead. The directory is kept for backward compatibility
        // and logging purposes, but actual LMDB storage is in the shared environment.
        let storage_directory_path = crate::util::rholang::resources::get_shared_lmdb_path();
        // No TempDir guard needed since we're using the shared environment

        // Generate a shared RSpace scope_id that will be used by all nodes in this test
        let rspace_scope_id = generate_scope_id();

        // Build genesis in a scoped block to ensure LMDB handles are closed
        let genesis = {
            // Create genesis with rspace_scope_id so TestNodes can share the same RSpace stores
            let mut kvs_manager = mk_test_rnode_store_manager_shared(rspace_scope_id.clone());
            let r_store = (*kvs_manager)
                .r_space_stores()
                .await
                .expect("Failed to create RSpaceStore");

            let m_store =
                crate::util::rholang::resources::mergeable_store_from_dyn(&mut *kvs_manager)
                    .await?;
            let runtime_manager = RuntimeManager::create_with_store(
                r_store,
                m_store,
                Genesis::default_mergeable_tags_arc(),
                rholang::rust::interpreter::external_services::ExternalServices::noop(),
            );

            // Changed by the ca-canary merge of 2026-11-25 (row F2(a)): the
            // genesis takes the composite policy, the default caps with the
            // builder's schedule. It was:
            // let genesis = Genesis::create_genesis_block_with_policy(
            //     &runtime_manager,
            //     &genesis_parameters,
            //     self.resource_policy.as_ref(),
            let policy = self
                .resource_policy
                .clone()
                .map(casper::rust::v6::resource_policy::ShardGenesisPolicy::with_default_caps);
            let genesis = Genesis::create_genesis_block_with_policy(
                &runtime_manager,
                &genesis_parameters,
                policy.as_ref(),
            )
            .await?;
            let block_store = KeyValueBlockStore::create_from_kvm(&mut *kvs_manager).await?;
            block_store.put(genesis.block_hash.clone(), &genesis)?;

            let block_dag_storage =
                crate::util::rholang::resources::block_dag_storage_from_dyn(&mut *kvs_manager)
                    .await?;
            block_dag_storage.insert(
                &genesis,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )?;

            genesis
            // ← kvs_manager drops here, closing LMDB handles
        };

        // Return context with scope_id.
        // With shared LMDB, storage_directory points to the shared environment path.
        // No TempDir guard needed since we're using the shared environment.
        Ok(GenesisContext {
            genesis_block: genesis,
            validator_key_pairs,
            genesis_vaults,
            storage_directory: storage_directory_path,
            rspace_scope_id,
            _tempdir_guard: None, // No tempdir guard needed with shared LMDB
        })
    }
}

pub struct GenesisContext {
    pub genesis_block: BlockMessage,
    pub validator_key_pairs: Vec<(PrivateKey, PublicKey)>,
    pub genesis_vaults: Vec<(PrivateKey, PublicKey)>,
    pub storage_directory: PathBuf,
    /// The shared RSpace scope_id for all nodes in the same test.
    /// All TestNodes in this test share the same RSpace stores to see each other's state.
    pub rspace_scope_id: String,
    // Keep TempDir guard alive to prevent auto-cleanup while context is in use
    // Only the original context holds Some(tempdir), clones have None
    _tempdir_guard: Option<TempDir>,
}

// Manual Clone implementation: clones don't get the TempDir guard
// This is intentional - only the original context (stored in cache) keeps the directory alive
impl Clone for GenesisContext {
    fn clone(&self) -> Self {
        Self {
            genesis_block: self.genesis_block.clone(),
            validator_key_pairs: self.validator_key_pairs.clone(),
            genesis_vaults: self.genesis_vaults.clone(),
            storage_directory: self.storage_directory.clone(),
            rspace_scope_id: self.rspace_scope_id.clone(),
            _tempdir_guard: None, // Clones don't own the directory
        }
    }
}

impl GenesisContext {
    pub fn validator_sks(&self) -> Vec<PrivateKey> {
        self.validator_key_pairs
            .iter()
            .map(|(sk, _)| sk.clone())
            .collect()
    }

    pub fn validator_pks(&self) -> Vec<PublicKey> {
        self.validator_key_pairs
            .iter()
            .map(|(_, pk)| pk.clone())
            .collect()
    }
}

// Moved by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3; review F5):
// from casper/tests/helper/cursor_signers.rs, which retires with the cost cursors. The merging
// specs keep it. The genesis of `GenesisBuilder::offered_v6` with a genesis vault for each signer
// in `signers`, which `apply_offered_v6` raises to `OFFERED_TEST_VAULT_BALANCE`. The signers follow
// the default keys in `genesis_vaults`. Restore the old path:
// git restore --source=14b867d52 -- casper/tests/helper/cursor_signers.rs
pub async fn offered_v6_genesis_with_signers(
    validators: usize,
    signers: &[(PrivateKey, PublicKey)],
) -> GenesisContext {
    let mut parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(validators));
    for signer in signers {
        parameters.2.vaults.push(Vault {
            vault_address: VaultAddress::from_public_key(&signer.1)
                .expect("a signer key forms a vault address"),
            initial_balance: 9_000_000.into(),
        });
        parameters.1.push(signer.clone());
    }
    GenesisBuilder::offered_v6()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("offered v6 genesis builds")
}

// Added by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.3; review F5):
// `count` signers from the key chain Blake2b256("{label}-{index}"). It replaces
// `disjoint_bucket_signers` of the retired helper/cursor_signers.rs, whose bucket search served the
// cost cursors (DR-119), which retire. The chain does not depend on the run.
pub fn chained_signers(label: &str, count: usize) -> Vec<(PrivateKey, PublicKey)> {
    (0..count)
        .map(|index| {
            let secret =
                PrivateKey::from_bytes(&Blake2b256::hash(format!("{label}-{index}").into_bytes()));
            let public = Secp256k1.to_public(&secret);
            (secret, public)
        })
        .collect()
}

/// Added by step F0 of gap G1: the funded vaults of an offered genesis.
#[cfg(test)]
mod offered_vault_tests {
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and
    // 3.3): the wallet reader replaces the balance query of the retired vault payer. It was:
    // git show 14b867d52:casper/tests/util/genesis_builder.rs | sed -n '517,518p'
    use casper::rust::v6::genesis_wallets::read_wallet_balance;
    use rholang::rust::interpreter::accounting::rev_stack::WalletOwner;
    use shared::rust::u256::U256;

    use super::*;
    use crate::helper::test_node::TestNode;

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn offered_genesis_funds_genesis_vaults_and_keeps_validator_vaults_empty() {
        let genesis = GenesisBuilder::offered_v6()
            .build_genesis_with_parameters(None)
            .await
            .expect("offered v6 genesis builds");
        let node = TestNode::standalone(genesis.clone())
            .await
            .expect("a standalone node starts on the offered genesis");
        let root = genesis.genesis_block.body.state.post_state_hash.clone();
        // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and
        // 3.3): the wallet balance is a U256 amount. It was:
        // git show 14b867d52:casper/tests/util/genesis_builder.rs | sed -n '533,534p'
        let offered_balance = OFFERED_TEST_VAULT_BALANCE;
        let funded = genesis
            .genesis_vaults
            .iter()
            .map(|(_, public)| (public, offered_balance));
        let validators = genesis
            .validator_key_pairs
            .iter()
            .map(|(_, public)| (public, 0));
        for (public, expected) in funded.chain(validators) {
            // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1
            // and 3.3): a protocol-6 genesis holds each vault's balance in its REV wallet, so the
            // test reads the wallet; the SystemVault balance query of the retired vault payer goes.
            // It was:
            // git show 14b867d52:casper/tests/util/genesis_builder.rs | sed -n '544,566p'
            let address =
                VaultAddress::from_public_key(public).expect("a genesis key forms a vault address");
            let owner = WalletOwner::from_public_key(public).expect("a genesis key names a wallet");
            let balance = read_wallet_balance(&node.runtime_manager, &root, &owner)
                .await
                .expect("the wallet balance reads at the genesis root");
            assert_eq!(
                balance,
                U256::from_u64(expected),
                "wallet {} at genesis",
                address.to_base58()
            );
        }
    }
}
