// DR-116 (gap G6): protocol-6 offered test deploys.
//
// The builders keep the signatures of `casper::rust::util::construct_deploy`,
// so a test moves from legacy deploys to offered envelopes by importing this
// module in place of `construct_deploy`. `TestNode` accepts both formats.
//
// Changed by the ca-canary merge of 2026-11-28 (D.1 scope C, deletion-manifest.md sections 3.1 and
// 3.2; plan Q-B1 (a)): each offer is the exact intent that the node CLI signs on protocol 6
// (`DeployRuntime::offer`): its sources are the paying wallets of its term, and it permits no fee
// and no resource lane. The builders keep their owner-direct names. The genesis vaults
// (`DEFAULT_SEC`, `DEFAULT_SEC2` and the extra vault keys) are funded, so they can sign offers. It
// was:
// git show 14b867d52:casper/tests/helper/offered_deploy.rs | sed -n '7,9p'

use std::hash::{Hash, Hasher};
use std::time::{SystemTime, UNIX_EPOCH};

use casper::rust::errors::CasperError;
pub use casper::rust::util::construct_deploy::{DEFAULT_SEC, DEFAULT_SEC2};
// Changed by the ca-canary merge of 2026-11-28 (D.1 scope C, deletion-manifest.md sections 3.1 and
// 3.2): the imports of the retired owner-direct intent builder go (the vault payer, the cosigned
// payload, the cost signature, the phlo controls, the V3 funding intent, the source policy, the
// offered payload, prost's Message, the authority conversion, the resource permission, the
// principal ground and the signature channel). It was:
// git show 14b867d52:casper/tests/helper/offered_deploy.rs | sed -n '16,48p'
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::cost_deploy_data::DeployData;
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
use models::rust::deploy_envelope::DeployEnvelope;
use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleV1};
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::native_phlo_rules::{
    native_resource_compatibility_rule, NativePhloDimension,
};
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token amounts of the offers.
use shared::rust::u256::U256;

/// The shard of every test genesis and test node.
pub const TEST_SHARD: &str = "root";

/// The phlo limit that each offer signs. It covers the test terms with a wide
/// margin, and a genesis vault funds it (F0: offered test vaults hold 10^12).
// Changed by H1 (bug 11420, DR-126): public, so that an offer with permitted
// lanes signs the same limit.
// const OFFER_PHLO_LIMIT: u64 = 100_000_000;
// Changed by the ca-canary merge of 2026-11-25 (part 4a, O-8): a v6 proposer orders offers only
// while the summed signed limits of its block stay within the shard's demand cap, 5,845,811 phlo
// (`DEFAULT_DEMAND_CAP`, the same formula in 3c5d4fe4c), and skips the others. The new limit is
// the default of `construct_deploy::source_deploy_now_full` in 3c5d4fe4c and the limit of the v6
// executor specs. It covers a vault transfer (about 449,161 phlo) with a wide margin, and five
// offers fit one block. It was:
// pub const OFFER_PHLO_LIMIT: u64 = 100_000_000;
pub const OFFER_PHLO_LIMIT: u64 = 1_000_000;

// Retired by the ca-canary merge of 2026-11-28 (D.1 scope C, deletion-manifest.md section 3.1): the
// source cap of the retired owner-direct intent. Restore:
// git show 14b867d52:casper/tests/helper/offered_deploy.rs | sed -n '62,67p'

/// The resource schedule of the test genesis policy.
pub fn selected_schedule() -> PhloScheduleV1<'static> {
    let identities: [&[u8]; 4] = [b"compute", b"introduction", b"transfer", b"trace"];
    PhloScheduleV1 {
        protocol_version: 6,
        network: b"test",
        shard: b"root",
        settlement_asset: b"REV",
        settlement_unit: b"atomic-REV",
        decimal_scale: 8,
        classes: NativePhloDimension::ALL
            .into_iter()
            .zip(identities)
            .map(|(dimension, identity)| dimension.resource_class(identity, 1))
            .collect(),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price is a U256
        // token amount. It was:
        // actual_price: 2,
        actual_price: U256::from_u64(2),
        compatibility_rule: native_resource_compatibility_rule(),
    }
}

/// The genesis resource policy that activates offered-funded protocol 6.
pub fn offered_v6_policy() -> PhloGenesisPolicy {
    PhloGenesisPolicy::from_schedule(&selected_schedule())
        .expect("the selected schedule forms a genesis policy")
        .with_offered_funded_v6_active()
}

/// Added by the ca-canary merge of 2026-11-25 (row F2(a)): the composite
/// genesis policy of a protocol-6 test shard, the default caps with the
/// offered schedule.
pub fn offered_v6_shard_policy() -> casper::rust::v6::resource_policy::ShardGenesisPolicy {
    casper::rust::v6::resource_policy::ShardGenesisPolicy::with_default_caps(offered_v6_policy())
}

/// An owner-direct offer: the owner's vault funds only the owner's own
/// principal resources.
pub fn owner_offer(
    owner: &(PrivateKey, PublicKey),
    time_stamp: i64,
    term: String,
    valid_after_block_number: i64,
    shard_id: String,
) -> models::casper::DeployDataProto {
    owner_offer_limited(
        owner,
        time_stamp,
        term,
        valid_after_block_number,
        shard_id,
        OFFER_PHLO_LIMIT,
    )
}

/// Added by DR-113: an owner-direct offer with the given signed phlo limit.
// Changed by H1 (bug 11420, DR-126): the body became `owner_offer_with_lanes`,
// which can also permit other lanes. This function permits no other lane.
pub fn owner_offer_limited(
    owner: &(PrivateKey, PublicKey),
    time_stamp: i64,
    term: String,
    valid_after_block_number: i64,
    shard_id: String,
    phlo_limit: u64,
) -> models::casper::DeployDataProto {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope C, deletion-manifest.md section 3.2;
    // plan Q-B1 (a)): the exact intent at the price of the selected schedule. The H1 body above
    // (`owner_offer_with_lanes`) retires with lane offers. It was:
    // git show 14b867d52:casper/tests/helper/offered_deploy.rs | sed -n '128,136p'
    exact_owner_offer(
        owner,
        time_stamp,
        term,
        valid_after_block_number,
        shard_id,
        phlo_limit,
        &selected_schedule(),
    )
}

// Retired by the ca-canary merge of 2026-11-28 (D.1 scope C, deletion-manifest.md section 3.2;
// review F5): `PermittedLane`, `schedule_class` and `owner_offer_with_lanes`, the offers that
// permit other resource lanes. Lane offers retire, and the v6 gate refuses resource permissions.
// Restore:
// git show 14b867d52:casper/tests/helper/offered_deploy.rs | sed -n '139,182p'

/// Added by DR-134 (DR-66 item 1): an owner-direct offer at the given price.
/// It signs the selected schedule at that price, so a test can submit an offer
/// below the adopted minimum price.
pub fn owner_offer_priced(
    owner: &(PrivateKey, PublicKey),
    time_stamp: i64,
    term: String,
    price: u64,
) -> models::casper::DeployDataProto {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope C, deletion-manifest.md section 3.2;
    // plan Q-B1 (a)): the exact intent at `price`, signed with the selected schedule at that price.
    // It was:
    // git show 14b867d52:casper/tests/helper/offered_deploy.rs | sed -n '192,201p'
    exact_owner_offer(
        owner,
        time_stamp,
        term,
        0,
        TEST_SHARD.to_string(),
        OFFER_PHLO_LIMIT,
        &PhloScheduleV1 {
            actual_price: U256::from_u64(price),
            ..selected_schedule()
        },
    )
}

// Changed by the ca-canary merge of 2026-11-28 (D.1 scope C, deletion-manifest.md sections 3.1 and
// 3.2; plan Q-B1 (a)): the owner-direct intent with resource permissions and a vault source retires
// with direct wallet funding and vault custody. An offer is the exact intent that the node CLI
// signs on protocol 6 (`DeployRuntime::offer`), which the v6 gate admits. It was:
// git show 14b867d52:casper/tests/helper/offered_deploy.rs | sed -n '204,384p'
fn exact_owner_offer(
    owner: &(PrivateKey, PublicKey),
    time_stamp: i64,
    term: String,
    valid_after_block_number: i64,
    shard_id: String,
    phlo_limit: u64,
    schedule: &PhloScheduleV1<'_>,
) -> models::casper::DeployDataProto {
    let body = DeployData {
        parameters: Vec::new(),
        term,
        language: "rholang".to_string(),
        time_stamp,
        valid_after_block_number,
        shard_id,
        expiration_timestamp: None,
        authority_presentations: Vec::new(),
    };
    casper::rust::util::comm::deploy_runtime::DeployRuntime::offer(
        &owner.0,
        body,
        phlo_limit,
        schedule.actual_price,
        schedule,
    )
    .expect("an exact protocol-6 offer")
}

/// An owner-direct offer at block 0 in the test shard.
pub fn owner_direct_offer(
    owner: &(PrivateKey, PublicKey),
    time_stamp: i64,
    term: String,
) -> models::casper::DeployDataProto {
    owner_offer(owner, time_stamp, term, 0, TEST_SHARD.to_string())
}

/// An offered test deploy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferedDeploy {
    /// The lookup identity of the deploy: the 32-byte protocol-6 deploy id.
    /// Casper keys deploy identities under the name `sig`, as
    /// `RejectedDeploy::sig` does, so a test reads both formats the same way.
    pub sig: Bytes,
    pub envelope: DeployEnvelope,
}

impl Hash for OfferedDeploy {
    fn hash<H: Hasher>(&self, state: &mut H) { self.sig.hash(state) }
}

impl OfferedDeploy {
    pub fn from_proto(proto: models::casper::DeployDataProto) -> Self {
        let envelope = DeployEnvelope::from_proto(proto, offered_funded_v6_limits().envelope)
            .expect("an offered test deploy decodes");
        Self {
            sig: envelope.identity().as_bytes().to_vec().into(),
            envelope,
        }
    }
}

/// The legacy builders take a phlo limit and price for the legacy precharge.
/// An offered deploy is charged its measured usage at the schedule price
/// under the limit that the offer signs, so the offered builders ignore both.
pub fn source_deploy(
    source: String,
    timestamp: i64,
    _phlo_limit: Option<i64>,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the ignored price is a U256 token
    // amount (D4), as dev's builder takes a token amount (it was an i64).
    // _phlo_price: Option<i64>,
    _phlo_price: Option<U256>,
    sec: Option<PrivateKey>,
    valid_after_block_number: Option<i64>,
    shard_id: Option<String>,
) -> Result<OfferedDeploy, CasperError> {
    let secret = sec.unwrap_or_else(|| DEFAULT_SEC.clone());
    let public = Secp256k1.to_public(&secret);
    Ok(OfferedDeploy::from_proto(owner_offer(
        &(secret, public),
        timestamp,
        source,
        valid_after_block_number.unwrap_or(0),
        shard_id
            .filter(|shard| !shard.is_empty())
            .unwrap_or_else(|| TEST_SHARD.to_string()),
    )))
}

pub fn source_deploy_now(
    source: String,
    sec: Option<PrivateKey>,
    valid_after_block_number: Option<i64>,
    shard_id: Option<String>,
) -> Result<OfferedDeploy, CasperError> {
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    source_deploy(
        source,
        timestamp,
        None,
        None,
        sec,
        valid_after_block_number,
        shard_id,
    )
}

pub fn source_deploy_now_full(
    source: String,
    phlo_limit: Option<i64>,
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 token amount
    // (D4), as dev's builder takes a token amount (it was an i64).
    // phlo_price: Option<i64>,
    phlo_price: Option<U256>,
    sec: Option<PrivateKey>,
    valid_after_block_number: Option<i64>,
    shard_id: Option<String>,
) -> Result<OfferedDeploy, CasperError> {
    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    source_deploy(
        source,
        timestamp,
        phlo_limit,
        phlo_price,
        sec,
        valid_after_block_number,
        shard_id,
    )
}

pub fn basic_deploy_data(
    id: i32,
    sec: Option<PrivateKey>,
    shard_id: Option<String>,
) -> Result<OfferedDeploy, CasperError> {
    source_deploy_now(format!("@{}!({})", id, id), sec, None, shard_id)
}
