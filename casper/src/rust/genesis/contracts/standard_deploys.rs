// See casper/src/main/scala/coop/rchain/casper/genesis/contracts/StandardDeploys.scala

use std::collections::HashMap;

use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Signed;
use lazy_static::lazy_static;
use models::rust::casper::protocol::casper_message::DeployData;
use rholang::rust::build::compile_rholang_source::{
    CompiledRholangSource, CompiledRholangTemplate,
};

use super::proof_of_stake::ProofOfStake;
use super::vault::Vault;
use super::vaults_generator::VaultsGenerator;
use super::{embedded_rho, fs_genesis};
use crate::rust::v6::resource_policy::ShardResourcePolicy;

/// Build a `CompiledRholangSource` from an embedded `.rho` constant. The
/// `name` is preserved on the resulting source as identification metadata
/// (used by the deploy/path field) — it is not a filesystem path.
fn embedded_source(name: &str, code: &str) -> CompiledRholangSource {
    CompiledRholangSource::new(code.to_string(), HashMap::new(), name.to_string())
        .unwrap_or_else(|e| panic!("Failed to compile embedded {}: {:?}", name, e))
}

// NonNegativeNumber's PK and timestamp live in rholang because they're
// also used (as a seed) to derive the IntegerAdd mergeable tag's
// unforgeable name; re-exported here so genesis-deploy code keeps a
// single import surface.
pub use rholang::rust::interpreter::merging::mergeable_tags::{
    GENESIS_VALID_AFTER_BLOCK_NUMBER, NON_NEGATIVE_NUMBER_PK, NON_NEGATIVE_NUMBER_TIMESTAMP,
};

// Private keys used to sign blessed (standard) contracts
pub const REGISTRY_PK: &str = "5a0bde2f5857124b1379c78535b07a278e3b9cefbcacc02e62ab3294c02765a1";
pub const VERSIONED_REGISTRY_PK: &str =
    "71fae159c934184222b4e6ae01247d17eceec6e5e48ef3808a91c1a30a99b365";
pub const LIST_OPS_PK: &str = "867c21c6a3245865444d80e49cac08a1c11e23b35965b566bbe9f49bb9897511";
pub const EITHER_PK: &str = "5248f8913f8572d8227a3c7787b54bd8263389f7209adc1422e36bb2beb160dc";
pub const MAKE_MINT_PK: &str = "de19d53f28d4cdee74bad062342d8486a90a652055f3de4b2efa5eb2fccc9d53";
pub const AUTH_KEY_PK: &str = "f450b26bac63e5dd9343cd46f5fae1986d367a893cd21eedd98a4cb3ac699abc";
pub const SYSTEM_VAULT_PK: &str =
    "27e5718bf55dd673cc09f13c2bcf12ed7949b178aef5dcb6cd492ad422d05e9d";
pub const MULTI_SIG_SYSTEM_VAULT_PK: &str =
    "2a2eaa76d6fea9f502629e32b0f8eea19b9de8e2188ec0d589fcafa98fb1f031";
pub const POS_GENERATOR_PK: &str =
    "a9585a0687761139ab3587a4938fb5ab9fcba675c79fefba889859674046d4a5";
pub const VAULTS_GENERATOR_PK: &str =
    "a06959868e39bb3a8502846686a23119716ecd001700baf9e2ecfa0dbf1a3247";
pub const STACK_PK: &str = "c94e647de6876c954ebb7b64c40a220227770f9be003635edfe3336a1a2c8605";
// Private key, timestamp, pubkey, signature, and URI for TokenMetadata were generated
// via RegistrySigGen. See casper/tests/util/rholang/token_metadata_sig_gen.rs for the
// one-off generator and the derivation table at the top of TokenMetadata.rhox.
pub const TOKEN_METADATA_PK: &str =
    "8f9a1c3b2d4e5f6a7b8c9d0e1f2a3b4c5d6e7f8a9b0c1d2e3f4a5b6c7d8e9f0a";

// File I/O FIP fs_generator deploy signing key.  Treat any change as
// a Genesis hard-fork — alters FS_GENERATOR_PUB_KEY, the FsGenesis
// registry URI, and the deploy signature.  Validators must agree on
// it byte-for-byte (same pattern as REGISTRY_PK, LIST_OPS_PK, etc.).
pub const FS_GENERATOR_PK: &str =
    "7d85dc0b95f8cff6a762f2ed4006f70b9da847d09f025bc324ccdac27920fa23";

// Timestamps for each deploy
pub const REGISTRY_TIMESTAMP: i64 = 1559156071321;
pub const VERSIONED_REGISTRY_TIMESTAMP: i64 = 1781568000000;
pub const LIST_OPS_TIMESTAMP: i64 = 1559156082324;
pub const EITHER_TIMESTAMP: i64 = 1559156217509;
pub const MAKE_MINT_TIMESTAMP: i64 = 1559156452968;
pub const AUTH_KEY_TIMESTAMP: i64 = 1559156356769;
pub const SYSTEM_VAULT_TIMESTAMP: i64 = 1559156183943;
pub const MULTI_SIG_SYSTEM_VAULT_TIMESTAMP: i64 = 1571408470880;
pub const POS_GENERATOR_TIMESTAMP: i64 = 1559156420651;
pub const STACK_TIMESTAMP: i64 = 1751539590099;
pub const TOKEN_METADATA_TIMESTAMP: i64 = 1737500000000;
pub const FS_GENERATOR_TIMESTAMP: i64 = 1785600000000;

lazy_static! {
    pub static ref REGISTRY_PUB_KEY: PublicKey = to_public(REGISTRY_PK);
    pub static ref VERSIONED_REGISTRY_PUB_KEY: PublicKey = to_public(VERSIONED_REGISTRY_PK);
    pub static ref LIST_OPS_PUB_KEY: PublicKey = to_public(LIST_OPS_PK);
    pub static ref EITHER_PUB_KEY: PublicKey = to_public(EITHER_PK);
    pub static ref NON_NEGATIVE_NUMBER_PUB_KEY: PublicKey = to_public(NON_NEGATIVE_NUMBER_PK);
    pub static ref MAKE_MINT_PUB_KEY: PublicKey = to_public(MAKE_MINT_PK);
    pub static ref AUTH_KEY_PUB_KEY: PublicKey = to_public(AUTH_KEY_PK);
    pub static ref SYSTEM_VAULT_PUB_KEY: PublicKey = to_public(SYSTEM_VAULT_PK);
    pub static ref MULTI_SIG_SYSTEM_VAULT_PUB_KEY: PublicKey = to_public(MULTI_SIG_SYSTEM_VAULT_PK);
    pub static ref POS_GENERATOR_PUB_KEY: PublicKey = to_public(POS_GENERATOR_PK);
    pub static ref VAULTS_GENERATOR_PUB_KEY: PublicKey = to_public(VAULTS_GENERATOR_PK);
    pub static ref STACK_PUB_KEY: PublicKey = to_public(STACK_PK);
    pub static ref TOKEN_METADATA_PUB_KEY: PublicKey = to_public(TOKEN_METADATA_PK);
    pub static ref FS_GENERATOR_PUB_KEY: PublicKey = to_public(FS_GENERATOR_PK);
}

pub fn system_public_keys() -> Vec<&'static PublicKey> {
    vec![
        &REGISTRY_PUB_KEY,
        &VERSIONED_REGISTRY_PUB_KEY,
        &LIST_OPS_PUB_KEY,
        &EITHER_PUB_KEY,
        &NON_NEGATIVE_NUMBER_PUB_KEY,
        &MAKE_MINT_PUB_KEY,
        &AUTH_KEY_PUB_KEY,
        &SYSTEM_VAULT_PUB_KEY,
        &MULTI_SIG_SYSTEM_VAULT_PUB_KEY,
        &POS_GENERATOR_PUB_KEY,
        &VAULTS_GENERATOR_PUB_KEY,
        &STACK_PUB_KEY,
        &TOKEN_METADATA_PUB_KEY,
        &FS_GENERATOR_PUB_KEY,
    ]
}

fn to_deploy(
    compiled_source: CompiledRholangSource,
    private_key_hex: &str,
    timestamp: i64,
    shard_id: &str,
) -> Signed<DeployData> {
    let sk = PrivateKey::from_bytes(
        &hex::decode(private_key_hex).expect("Invalid private key hex string"),
    );

    let deploy_data = DeployData {
        time_stamp: timestamp,
        term: compiled_source.code,
        phlo_limit: i64::MAX, // Equivalent to accounting.MAX_VALUE in Scala
        phlo_price: (0).into(),
        valid_after_block_number: GENESIS_VALID_AFTER_BLOCK_NUMBER,
        shard_id: shard_id.to_string(),
        expiration_timestamp: None,
        parameters: Vec::new(),
        cosignatures: Vec::new(),
        required_cosigners: Vec::new(),
    };

    Signed::create(deploy_data, Box::new(Secp256k1), sk).expect("Failed to create signed deploy")
}

pub fn registry(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source("Registry.rho", embedded_rho::REGISTRY),
        REGISTRY_PK,
        REGISTRY_TIMESTAMP,
        shard_id,
    )
}

pub fn versioned_registry(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source("VersionedRegistry.rho", embedded_rho::VERSIONED_REGISTRY),
        VERSIONED_REGISTRY_PK,
        VERSIONED_REGISTRY_TIMESTAMP,
        shard_id,
    )
}

pub fn list_ops(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source("ListOps.rho", embedded_rho::LIST_OPS),
        LIST_OPS_PK,
        LIST_OPS_TIMESTAMP,
        shard_id,
    )
}

pub fn either(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source("Either.rho", embedded_rho::EITHER),
        EITHER_PK,
        EITHER_TIMESTAMP,
        shard_id,
    )
}

pub fn non_negative_number(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source("NonNegativeNumber.rho", embedded_rho::NON_NEGATIVE_NUMBER),
        NON_NEGATIVE_NUMBER_PK,
        NON_NEGATIVE_NUMBER_TIMESTAMP,
        shard_id,
    )
}

pub fn make_mint(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source("MakeMint.rho", embedded_rho::MAKE_MINT),
        MAKE_MINT_PK,
        MAKE_MINT_TIMESTAMP,
        shard_id,
    )
}

pub fn auth_key(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source("AuthKey.rho", embedded_rho::AUTH_KEY),
        AUTH_KEY_PK,
        AUTH_KEY_TIMESTAMP,
        shard_id,
    )
}

pub fn system_vault(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source("SystemVault.rho", embedded_rho::SYSTEM_VAULT),
        SYSTEM_VAULT_PK,
        SYSTEM_VAULT_TIMESTAMP,
        shard_id,
    )
}

pub fn system_vault_v6(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source("SystemVaultV6.rho", embedded_rho::SYSTEM_VAULT_V6),
        SYSTEM_VAULT_PK,
        SYSTEM_VAULT_TIMESTAMP,
        shard_id,
    )
}

pub fn multi_sig_system_vault(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source(
            "MultiSigSystemVault.rho",
            embedded_rho::MULTI_SIG_SYSTEM_VAULT,
        ),
        MULTI_SIG_SYSTEM_VAULT_PK,
        MULTI_SIG_SYSTEM_VAULT_TIMESTAMP,
        shard_id,
    )
}

pub fn stack(shard_id: &str) -> Signed<DeployData> {
    to_deploy(
        embedded_source("Stack.rho", embedded_rho::STACK),
        STACK_PK,
        STACK_TIMESTAMP,
        shard_id,
    )
}

/// Composes the File I/O FIP library agents (File / Dir / Stream /
/// Buffer / Stdin / Stdout / Fs) into a single genesis deploy that
/// publishes a shared Fs cap at the registry URI derived from
/// FS_GENERATOR_PK.  Source assembly happens in `fs_genesis`; the
/// signature is derived deterministically from the well-known
/// FS_GENERATOR_PK + FS_GENERATOR_TIMESTAMP + FS_NONCE triple.
///
/// See `fs_genesis` module docstring for the MVP simplifications
/// (shared-Fs model, empty static bundle, hardwired stdio fds).
pub fn fs_generator(
    shard_id: &str,
    bundle: &[fs_genesis::BundleEntry],
    consensus_fs_snapshot_cadence: Option<u64>,
) -> Signed<DeployData> {
    let sk = PrivateKey::from_bytes(
        &hex::decode(FS_GENERATOR_PK).expect("FS_GENERATOR_PK must be valid hex"),
    );
    let sig_hex = fs_genesis::fs_genesis_signature_hex(&sk, FS_GENERATOR_TIMESTAMP);
    let pk_hex = hex::encode(FS_GENERATOR_PUB_KEY.bytes.clone());
    // CRIT-2 fix (2026-08-06): forward cadence to the composed
    // source.  The composed source embeds cadence as a Rholang
    // literal so deploy-term diff at `BlockApproverProtocol::
    // validate_candidate` catches leader/validator disagreement.
    let source = fs_genesis::compose_fs_genesis_source(
        &pk_hex,
        &sig_hex,
        bundle,
        consensus_fs_snapshot_cadence,
    );
    to_deploy(
        embedded_source("FsGenesis.rho", &source),
        FS_GENERATOR_PK,
        FS_GENERATOR_TIMESTAMP,
        shard_id,
    )
}

/// Deploys the `TokenMetadata` contract that stores the native token's
/// name, symbol, and decimals. Values are substituted into the Rholang
/// source at genesis time and registered at `rho:system:tokenMetadata`.
pub fn token_metadata(
    native_token_name: &str,
    native_token_symbol: &str,
    native_token_decimals: u32,
    shard_id: &str,
) -> Signed<DeployData> {
    token_metadata_with_policy(
        native_token_name,
        native_token_symbol,
        native_token_decimals,
        shard_id,
        None,
    )
}

pub fn token_metadata_with_policy(
    native_token_name: &str,
    native_token_symbol: &str,
    native_token_decimals: u32,
    shard_id: &str,
    resource_policy: Option<&ShardResourcePolicy>,
) -> Signed<DeployData> {
    let decimals_str = native_token_decimals.to_string();
    let getter = resource_policy.map_or_else(String::new, |policy| {
        format!(
            "contract TokenMetadata(@\"resourcePolicy\", ret) = {{ ret!(\"{}\".hexToBytes()) }} |\n  ",
            hex::encode(policy.encode())
        )
    });
    to_deploy(
        CompiledRholangTemplate::new(
            "TokenMetadata.rhox",
            embedded_rho::TOKEN_METADATA,
            HashMap::new(),
            &[
                ("nativeTokenName", native_token_name),
                ("nativeTokenSymbol", native_token_symbol),
                ("nativeTokenDecimals", &decimals_str),
                ("resourcePolicyGetter", &getter),
            ],
        ),
        TOKEN_METADATA_PK,
        TOKEN_METADATA_TIMESTAMP,
        shard_id,
    )
}

pub fn pos_v6_generator(pos: &ProofOfStake, shard_id: &str) -> Signed<DeployData> {
    assert!(pos.minimum_bond <= pos.maximum_bond);
    assert!(!pos.validators.is_empty());

    to_deploy(
        CompiledRholangTemplate::new("PoSV6.rhox", embedded_rho::POS_V6, HashMap::new(), &[
            ("minimumBond", &pos.minimum_bond.to_string()),
            ("maximumBond", &pos.maximum_bond.to_string()),
            (
                "initialBonds",
                &ProofOfStake::initial_bonds_with_suffix(&pos.validators, ""),
            ),
            (
                "keySetsEntry",
                &ProofOfStake::key_sets_entry(&pos.validators),
            ),
            (
                "keySetsContract",
                &ProofOfStake::key_sets_contract(&pos.validators),
            ),
            ("epochLength", &pos.epoch_length.to_string()),
            ("quarantineLength", &pos.quarantine_length.to_string()),
            (
                "numberOfActiveValidators",
                &pos.number_of_active_validators.to_string(),
            ),
            (
                "faultToleranceThresholdPpm",
                &pos.fault_tolerance_threshold_ppm.to_string(),
            ),
            ("maxParentDepth", &pos.max_parent_depth.to_string()),
            ("deployLifespan", &pos.deploy_lifespan.to_string()),
            ("minPhloPrice", &pos.min_phlo_price.to_string()),
            ("maxPhloLimit", &pos.max_phlo_limit.to_string()),
        ]),
        POS_GENERATOR_PK,
        POS_GENERATOR_TIMESTAMP,
        shard_id,
    )
}

pub fn pos_generator(pos: &ProofOfStake, shard_id: &str) -> Signed<DeployData> {
    assert!(pos.minimum_bond <= pos.maximum_bond);
    assert!(!pos.validators.is_empty());

    to_deploy(
        CompiledRholangTemplate::new("PoS.rhox", embedded_rho::POS, HashMap::new(), &[
            ("minimumBond", &pos.minimum_bond.to_string()),
            ("maximumBond", &pos.maximum_bond.to_string()),
            (
                "initialBonds",
                &ProofOfStake::initial_bonds(&pos.validators),
            ),
            ("epochLength", &pos.epoch_length.to_string()),
            ("quarantineLength", &pos.quarantine_length.to_string()),
            (
                "numberOfActiveValidators",
                &pos.number_of_active_validators.to_string(),
            ),
            (
                "faultToleranceThresholdPpm",
                &pos.fault_tolerance_threshold_ppm.to_string(),
            ),
            ("maxParentDepth", &pos.max_parent_depth.to_string()),
            ("deployLifespan", &pos.deploy_lifespan.to_string()),
            ("minPhloPrice", &pos.min_phlo_price.to_string()),
            ("maxPhloLimit", &pos.max_phlo_limit.to_string()),
            (
                "posMultiSigPublicKeys",
                &ProofOfStake::public_keys(&pos.pos_multi_sig_public_keys),
            ),
            ("posMultiSigQuorum", &pos.pos_multi_sig_quorum.to_string()),
        ]),
        POS_GENERATOR_PK,
        POS_GENERATOR_TIMESTAMP,
        shard_id,
    )
}

pub fn vaults_generator(
    vaults: Vec<Vault>,
    supply: shared::rust::token_amount::TokenAmount,
    timestamp: i64,
    is_last_batch: bool,
    shard_id: &str,
) -> Signed<DeployData> {
    let vaults_generator = VaultsGenerator::create_from_user_vaults(vaults, supply, is_last_batch);
    to_deploy(
        CompiledRholangSource::new(
            vaults_generator.code,
            HashMap::new(),
            "<synthetic in VaultsGenerator.scala>".to_string(),
        )
        .expect("Failed to compile VaultsGenerator.rho"),
        VAULTS_GENERATOR_PK,
        timestamp,
        shard_id,
    )
}

pub fn rev_stacks_generator(
    lines: &[(String, u64)],
    timestamp: i64,
    shard_id: &str,
) -> Signed<DeployData> {
    let list = lines
        .iter()
        .map(|(address, amount)| format!("(\"{address}\", {amount})"))
        .collect::<Vec<_>>()
        .join(", ");
    let code = format!(
        "new revGenesis(`rho:rev:genesis`), ret in {{ revGenesis!(\"mint\", [{list}], *ret) }}"
    );
    to_deploy(
        CompiledRholangSource::new(
            code,
            HashMap::new(),
            "<synthetic rev stacks generator>".to_string(),
        )
        .expect("Failed to compile the REV stacks generator"),
        VAULTS_GENERATOR_PK,
        timestamp,
        shard_id,
    )
}

pub fn rev_bonds_generator(
    validators: &[super::validator::Validator],
    timestamp: i64,
    shard_id: &str,
) -> Signed<DeployData> {
    let mut sorted = validators.to_vec();
    sorted.sort_by(|a, b| a.pk.bytes.cmp(&b.pk.bytes));
    let list = sorted
        .iter()
        .map(|v| {
            format!(
                "(\"{}\".hexToBytes(), {})",
                hex::encode(&v.pk.bytes),
                v.stake
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let code = format!(
        "new revGenesis(`rho:rev:genesis`), ret in {{ revGenesis!(\"bonds\", [{list}], *ret) }}"
    );
    to_deploy(
        CompiledRholangSource::new(
            code,
            HashMap::new(),
            "<synthetic rev bonds generator>".to_string(),
        )
        .expect("Failed to compile the REV bonds generator"),
        VAULTS_GENERATOR_PK,
        timestamp,
        shard_id,
    )
}

pub fn rev_hooks_generator(
    threshold: u32,
    addresses: &[String],
    timestamp: i64,
    shard_id: &str,
) -> Signed<DeployData> {
    let list = addresses
        .iter()
        .map(|a| format!("\"{a}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let code = format!(
        "new revGenesis(`rho:rev:genesis`), ret in {{ revGenesis!(\"hooks\", ({threshold}, [{list}]), *ret) }}"
    );
    to_deploy(
        CompiledRholangSource::new(
            code,
            HashMap::new(),
            "<synthetic rev hooks generator>".to_string(),
        )
        .expect("Failed to compile the REV hooks generator"),
        VAULTS_GENERATOR_PK,
        timestamp,
        shard_id,
    )
}

pub fn to_public(priv_key_hex: &str) -> PublicKey {
    let private_key =
        PrivateKey::from_bytes(&hex::decode(priv_key_hex).expect("Invalid private key hex string"));
    let secp256k1 = Secp256k1;
    secp256k1.to_public(&private_key)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// fs_generator produces a Signed<DeployData> that compiles the
    /// composed FsGenesis source + signs with FS_GENERATOR_PK.  A
    /// panic here indicates either the composed source fails to
    /// parse / normalize (fs_genesis.rs or embedded .rho divergence)
    /// or the signature derivation drifted.
    fn pinned_pos() -> ProofOfStake {
        use crypto::rust::public_key::PublicKey;

        use crate::rust::genesis::contracts::validator::Validator;

        ProofOfStake {
            minimum_bond: 1.into(),
            maximum_bond: (i64::MAX as u64).into(),
            validators: vec![
                Validator {
                    keys: Vec::new(),
                    pk: PublicKey::from_bytes(&[0x04; 65]),
                    stake: 100u64.into(),
                },
                Validator {
                    keys: Vec::new(),
                    pk: PublicKey::from_bytes(&[0x05; 65]),
                    stake: 250u64.into(),
                },
            ],
            epoch_length: 1000,
            quarantine_length: 50000,
            number_of_active_validators: 100,
            fault_tolerance_threshold_ppm: 0,
            max_parent_depth: 15,
            deploy_lifespan: 50,
            min_phlo_price: 0.into(),
            max_phlo_limit: 20_000_000,
            pos_multi_sig_public_keys: Vec::new(),
            pos_multi_sig_quorum: 0,
        }
    }

    #[test]
    fn the_protocol_6_proof_of_stake_deploy_without_key_sets_has_the_pinned_text() {
        let deploy = pos_v6_generator(&pinned_pos(), "root");
        let digest = crypto::rust::hash::blake2b256::Blake2b256::hash(
            deploy.data.term.as_bytes().to_vec(),
        );
        assert_eq!(hex::encode(digest), "ef1bacfafbe1af23d9bce29e70a8b27026e93efdf71930f780185e7c245708e5");
        assert_eq!(hex::encode(&deploy.sig), "304402206b8164e8bea1a23660f87a96bee848ae0bd42c976a43964a502ba00e097d46d40220414d6b45d0c450244737cbc2a5e985884313b4a5f3d1df8f92d49dd7dae5e7e3");
    }

    #[test]
    fn fs_generator_empty_bundle_compiles() { let _ = fs_generator("root", &[], None); }

    /// Deterministic signing: identical inputs produce identical
    /// deploy signatures (required for consensus replay).
    #[test]
    fn fs_generator_is_deterministic() {
        let a = fs_generator("root", &[], None);
        let b = fs_generator("root", &[], None);
        assert_eq!(a.sig, b.sig);
    }

    /// Cadence flows into the composed source → deploy term, so
    /// different cadences produce different deploy terms (CRIT-2
    /// 2026-08-06 fix for leader/validator cadence disagreement).
    #[test]
    fn fs_generator_cadence_affects_deploy_term() {
        let a = fs_generator("root", &[], None);
        let b = fs_generator("root", &[], Some(42));
        assert_ne!(
            a.data.term, b.data.term,
            "cadence must appear in the deploy term so \
             BlockApproverProtocol::validate_candidate catches drift"
        );
    }
}
