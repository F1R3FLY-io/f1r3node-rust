// Added by the dev merge of 2026-11-18 (DR-138): the DR-119 cost-cursor signer
// search, moved from api/offered_funded_api_test.rs so that the merge specs can
// stage offered deploys whose cursor creations take distinct bucket locks.

use casper::rust::util::rholang::costacc::vault_payer::vault_payer;
use crypto::rust::signatures::secp256k1::Secp256k1;
use models::rhoapi::cost_signature::Value;
use models::rhoapi::CostSignature;
use prost::Message;
use rholang::rust::interpreter::accounting::principal_ground_v61;
use rholang::rust::interpreter::util::vault_address::VaultAddress;

use crate::util::genesis_builder::GenesisBuilder;

/// DR-119 (bug 11004): the SystemVault creation bucket of a cursor scope: the
/// first byte of keccak256 over the protobuf encoding of the scope's ByteArray
/// (`SystemVault.rho` `ensureCostCursor`, `reduce.rs:3707-3754`).
pub fn cost_cursor_bucket(scope: &[u8; 32]) -> u8 {
    let encoded = rholang::rust::interpreter::rho_type::RhoByteArray::create_par(scope.to_vec())
        .encode_to_vec();
    crypto::rust::hash::keccak256::Keccak256::hash(encoded)[0]
}

/// DR-119 (bug 11004): the resource scope and the fee scope of an owner's
/// owner-direct cohort. The two policy contexts are the hashes of
/// `policy_snapshot.rs:131-147`. A drift there breaks the staging
/// preconditions below.
pub fn owner_cursor_scopes(owner: &crypto::rust::public_key::PublicKey) -> [[u8; 32]; 2] {
    use crypto::rust::hash::blake2b256::Blake2b256;
    use rholang::rust::interpreter::accounting::monetary_allocation::monetary_scope_for_custodies;

    let signature = CostSignature {
        value: Some(Value::Ground(principal_ground_v61(&owner.bytes))),
    };
    let custody = vault_payer(&signature)
        .expect("a principal signature has a vault payer")
        .custody_key;
    let context = |label: &[u8]| -> [u8; 32] {
        Blake2b256::hash(label.to_vec())
            .try_into()
            .expect("a Blake2b-256 digest has 32 bytes")
    };
    [
        context(
            b"f1r3node:monetary-resource:canonical-family-lexicographic-minimax:v1:SystemVault:General",
        ),
        context(b"f1r3node:monetary-fee:rotating-capped-max-min:v1:SystemVault:General"),
    ]
    .map(|policy| monetary_scope_for_custodies(&policy, std::iter::once(&custody)))
}

pub fn owner_cursor_buckets(owner: &crypto::rust::public_key::PublicKey) -> [u8; 2] {
    owner_cursor_scopes(owner).map(|scope| cost_cursor_bucket(&scope))
}

/// DR-119 (bug 11004): the first key of the chain
/// Blake2b256("{label}-{counter}") whose cohort buckets satisfy `accept`. The
/// chain does not depend on the run, so the bucket relation that a test needs
/// holds in every run. The genesis keys do not give this: DEFAULT_SEC2 is the
/// Registry's system key, so the API refuses its offers, and the extra vault
/// keys are random per run.
pub fn searched_signer(
    label: &str,
    accept: impl Fn(&[u8; 2]) -> bool,
) -> (
    crypto::rust::private_key::PrivateKey,
    crypto::rust::public_key::PublicKey,
) {
    use crypto::rust::hash::blake2b256::Blake2b256;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;

    (0u32..65_536)
        .map(|counter| {
            let secret = crypto::rust::private_key::PrivateKey::from_bytes(&Blake2b256::hash(
                format!("{label}-{counter}").into_bytes(),
            ));
            let public = Secp256k1.to_public(&secret);
            (secret, public)
        })
        .find(|(_, public)| accept(&owner_cursor_buckets(public)))
        .expect("the key chain holds a key with the wanted buckets")
}

/// DR-119 (bug 11004): the genesis of `offered_v6_genesis` with a genesis vault
/// for each signer in `signers`. `GenesisBuilder::offered_v6` raises each of
/// these vaults to `OFFERED_TEST_VAULT_BALANCE`, 10^12 (step F0 of gap G1).
/// The signers follow the default keys in `genesis_vaults`. A genesis vault
/// avoids a funding deploy.
pub async fn offered_v6_genesis_with_signers(
    validators: usize,
    signers: &[(
        crypto::rust::private_key::PrivateKey,
        crypto::rust::public_key::PublicKey,
    )],
) -> crate::util::genesis_builder::GenesisContext {
    let mut parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(validators));
    for signer in signers {
        parameters
            .2
            .vaults
            .push(casper::rust::genesis::contracts::vault::Vault {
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

/// Added by the dev merge of 2026-11-18 (DR-138): `count` signers from the key
/// chains "{label}-{index}" whose creation buckets are pairwise disjoint, two
/// distinct buckets for each signer. Each first use of a cursor then takes its
/// own bucket lock (DR-119), so offered deploys of different signers in sibling
/// blocks, or in one block, add no conflict of their own.
pub fn disjoint_bucket_signers(
    label: &str,
    count: usize,
) -> Vec<(
    crypto::rust::private_key::PrivateKey,
    crypto::rust::public_key::PublicKey,
)> {
    let mut taken: Vec<u8> = Vec::with_capacity(2 * count);
    let mut signers = Vec::with_capacity(count);
    for index in 0..count {
        let signer = searched_signer(&format!("{label}-{index}"), |buckets| {
            buckets[0] != buckets[1] && buckets.iter().all(|bucket| !taken.contains(bucket))
        });
        taken.extend(owner_cursor_buckets(&signer.1));
        signers.push(signer);
    }
    signers
}
