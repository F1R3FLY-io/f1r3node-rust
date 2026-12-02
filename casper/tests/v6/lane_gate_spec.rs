// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5, design section 6): the gate
// rows of models M1 and M5 under the branch's lane-bound demand. Each paying wallet commits its
// share of the estimate's lanes at the signed price, checked against its own balance at the
// pre-state. A mirror test sets up the scenario of a failing configuration of the model and
// asserts that the gate does not do what the defect does.
use std::collections::HashMap;

use casper::rust::errors::CasperError;
use casper::rust::v6::gate::{
    gate_block, resolve_joint_wallets, GateInput, GateOutcome, LaneBoundDemand, Refusal, Verdict,
    WalletId, WalletReader,
};
use casper::rust::v6::meter::{EnvelopeDemand, LaneDemand};
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::deploy_id::DeployIdV6;
use num_bigint::BigInt;
use proptest::prelude::*;
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, RevAmount, WalletOwner,
};
use shared::rust::u256::U256;

struct Balances(HashMap<WalletId, RevAmount>);

impl WalletReader for Balances {
    fn balance(&self, owner: &WalletOwner) -> Result<RevAmount, CasperError> {
        Ok(self
            .0
            .get(&wallet_channel_id(owner))
            .copied()
            .unwrap_or(U256::ZERO))
    }
}

fn balances(funds: &[(&WalletOwner, RevAmount)]) -> Balances {
    let mut map = HashMap::with_capacity(funds.len());
    for (owner, amount) in funds {
        map.insert(wallet_channel_id(owner), *amount);
    }
    Balances(map)
}

fn owners(n: usize) -> Vec<WalletOwner> {
    let mut owners = Vec::with_capacity(n);
    for _ in 0..n {
        owners.push(
            WalletOwner::from_public_key(&Secp256k1.new_key_pair().1)
                .expect("a secp256k1 key names a wallet"),
        );
    }
    owners
}

fn pair(a: &WalletOwner, b: &WalletOwner) -> WalletOwner {
    WalletOwner::compound(vec![a.clone(), b.clone()]).expect("two components")
}

fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

fn deploy_id(i: usize) -> DeployIdV6 {
    let mut id = [0u8; 32];
    id[24..].copy_from_slice(&u64::try_from(i).expect("a small index").to_be_bytes());
    DeployIdV6::try_from(id.as_slice()).expect("a 32-byte deploy id")
}

fn demand(bound: Option<u64>, lanes: Vec<(WalletOwner, u64)>) -> EnvelopeDemand {
    let mut keys = Vec::with_capacity(lanes.len());
    for lane in 0..lanes.len() {
        keys.push([u8::try_from(lane + 1).expect("a small lane index"); 32]);
    }
    EnvelopeDemand::Estimated(LaneDemand {
        bound,
        lanes,
        keys,
        funding_lane: [0; 32],
        foreign: false,
        seal_lanes: Vec::new(),
    })
}

fn offer(
    i: usize,
    signers: Vec<WalletOwner>,
    limit: i64,
    price: U256,
    demand: EnvelopeDemand,
) -> GateInput {
    let deployer = WalletOwner::compound(signers.clone()).expect("at least one signer");
    GateInput {
        deploy_id: deploy_id(i),
        deployer,
        named: Vec::new(),
        signers,
        cosignatures_valid: true,
        joint: Vec::new(),
        sealed: Vec::new(),
        bare_stack: false,
        phlo_limit: limit,
        phlo_price: price,
        prior: None,
        demand,
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the sources are the
        // paying wallets and the caps cover every need.
        intent: casper::rust::v6::gate::FundingIntent::Exact,
    }
}

fn committed(out: &GateOutcome, owner: &WalletOwner) -> U256 {
    out.table.committed(&wallet_channel_id(owner))
}

fn lanes_of(input: &GateInput) -> &LaneDemand {
    match &input.demand {
        EnvelopeDemand::Estimated(lanes) => lanes,
        other => panic!("an estimated demand was expected, got {other:?}"),
    }
}

fn sum(amounts: impl Iterator<Item = U256>) -> U256 {
    amounts.fold(U256::ZERO, |total, amount| {
        total.checked_add(amount).expect("the sum is within range")
    })
}

proptest! {
    #[test]
    fn per_signature_shares_fit_each_wallet(
        funds in proptest::collection::vec(0u64..5_000, 3),
        offers in proptest::collection::vec(
            (
                0usize..3,
                proptest::option::of(0usize..3),
                0i64..400,
                0u64..20,
                proptest::option::of(0u64..800),
                0u64..300,
                0u64..300,
            ),
            0..30,
        ),
    ) {
        let os = owners(3);
        let funded: Vec<(&WalletOwner, RevAmount)> =
            os.iter().zip(&funds).map(|(owner, fund)| (owner, rev(*fund))).collect();
        let reader = balances(&funded);
        let mut inputs = Vec::with_capacity(offers.len());
        for (i, (first, second, limit, price, bound, own, cosigned)) in offers.iter().enumerate() {
            let mut signers = vec![os[*first].clone()];
            let mut lanes = vec![(os[*first].clone(), *own)];
            if let Some(second) = second.filter(|second| second != first) {
                signers.push(os[second].clone());
                lanes.push((os[second].clone(), *cosigned));
            }
            inputs.push(offer(i, signers, *limit, rev(*price), demand(*bound, lanes)));
        }
        let out = gate_block(&reader, &LaneBoundDemand, &inputs).expect("the gate runs");
        prop_assert_eq!(out.entries.len(), inputs.len());
        for (owner, fund) in os.iter().zip(&funds) {
            let wallet = wallet_channel_id(owner);
            let mut running = U256::ZERO;
            for (i, entry) in out.entries.iter().enumerate() {
                for commitment in entry.commitments.iter().filter(|c| c.wallet == wallet) {
                    running = running
                        .checked_add(commitment.amount)
                        .expect("the commitments are within the balance");
                }
                prop_assert!(running <= rev(*fund));
                prop_assert_eq!(out.committed_through(i, &wallet), Some(running));
            }
            prop_assert_eq!(out.table.committed(&wallet), running);
        }
        for (entry, input) in out.entries.iter().zip(&inputs) {
            if !entry.admitted() {
                prop_assert!(entry.commitments.is_empty());
                continue;
            }
            let lanes = lanes_of(input);
            let limit = u64::try_from(input.phlo_limit).expect("an admitted limit is nonnegative");
            let delta = lanes.bound.map_or(limit, |bound| bound.min(limit));
            prop_assert_eq!(entry.delta, delta);
            for payer in input.paying_wallets() {
                let own: u64 = lanes
                    .lanes
                    .iter()
                    .filter(|(owner, _)| *owner == payer)
                    .map(|(_, layer)| *layer)
                    .sum();
                let share = match lanes.bound {
                    Some(_) => own.min(delta),
                    None => delta,
                };
                let need = input.phlo_price.mul_u64(share).expect("a small need");
                let wallet = wallet_channel_id(&payer);
                let paid = sum(
                    entry
                        .commitments
                        .iter()
                        .filter(|c| c.wallet == wallet)
                        .map(|c| c.amount),
                );
                prop_assert_eq!(paid, need);
            }
        }
    }

    #[test]
    fn need_is_exact_or_refused_overflow(
        words in proptest::array::uniform4(any::<u64>()),
        zeroed in 0usize..4,
        layer in any::<u64>(),
        limit in 0i64..=i64::MAX,
    ) {
        let os = owners(1);
        let mut bytes = [0u8; 32];
        for (i, word) in words.iter().enumerate().skip(zeroed) {
            bytes[i * 8..i * 8 + 8].copy_from_slice(&word.to_be_bytes());
        }
        let price = U256::from_be_bytes(bytes);
        let reader = balances(&[(&os[0], U256::MAX)]);
        let input = offer(0, vec![os[0].clone()], limit, price, demand(Some(layer), vec![(os[0].clone(), layer)]));
        let out = gate_block(&reader, &LaneBoundDemand, &[input]).expect("the gate runs");
        let delta = layer.min(u64::try_from(limit).expect("a nonnegative limit"));
        prop_assert_eq!(out.entries[0].delta, delta);
        let exact = BigInt::from(price) * BigInt::from(delta);
        match exact <= BigInt::from(U256::MAX) {
            true => {
                prop_assert_eq!(&out.entries[0].verdict, &Verdict::Admitted);
                prop_assert_eq!(BigInt::from(committed(&out, &os[0])), exact.clone());
                prop_assert_eq!(out.entries[0].commitments.len(), usize::from(exact != BigInt::from(0u8)));
            }
            false => {
                prop_assert_eq!(&out.entries[0].verdict, &Verdict::Refused(Refusal::Overflow));
                prop_assert!(out.entries[0].commitments.is_empty());
                prop_assert_eq!(committed(&out, &os[0]), U256::ZERO);
            }
        }
    }
}

#[test]
fn a_wallet_is_checked_against_its_own_share_only() {
    let os = owners(2);
    let (a, b) = (&os[0], &os[1]);
    let lanes = || demand(Some(400), vec![(a.clone(), 100), (b.clone(), 300)]);
    let funded = balances(&[(a, rev(200)), (b, rev(600))]);
    let out = gate_block(&funded, &LaneBoundDemand, &[offer(
        0,
        os.clone(),
        1_000,
        rev(2),
        lanes(),
    )])
    .expect("the gate runs");
    assert_eq!(out.entries[0].verdict, Verdict::Admitted);
    assert_eq!(committed(&out, a), rev(200));
    assert_eq!(committed(&out, b), rev(600));

    let pooled = balances(&[(a, rev(100)), (b, rev(700))]);
    let out = gate_block(&pooled, &LaneBoundDemand, &[offer(
        0,
        os.clone(),
        1_000,
        rev(2),
        lanes(),
    )])
    .expect("the gate runs");
    assert_eq!(
        out.entries[0].verdict,
        Verdict::Refused(Refusal::InsufficientFunds {
            wallet: wallet_channel_id(a),
            need: rev(200),
            have: rev(100),
        }),
        "the pooled balance of 800 covers the whole need, but a's own balance does not cover its share"
    );
    assert!(out.entries[0].commitments.is_empty());
    assert_eq!(committed(&out, b), U256::ZERO);
}

#[test]
fn each_component_commits_the_compound_layer_demand() {
    let os = owners(2);
    let (a, b) = (&os[0], &os[1]);
    let reader = balances(&[(a, rev(10_000)), (b, rev(10_000))]);
    let mut inputs = vec![offer(
        0,
        os.clone(),
        1_000,
        rev(2),
        demand(Some(70), vec![(pair(a, b), 20), (a.clone(), 30)]),
    )];
    resolve_joint_wallets(&reader, &mut inputs).expect("the balances read");
    assert!(inputs[0].joint.is_empty());
    let out = gate_block(&reader, &LaneBoundDemand, &inputs).expect("the gate runs");
    assert_eq!(out.entries[0].verdict, Verdict::Admitted);
    assert_eq!(out.entries[0].delta, 70);
    assert_eq!(committed(&out, a), rev(2 * (20 + 30)));
    assert_eq!(committed(&out, b), rev(2 * 20));
}

#[test]
fn a_funded_joint_wallet_commits_once() {
    let os = owners(2);
    let (a, b) = (&os[0], &os[1]);
    let joint = pair(a, b);
    let reader = balances(&[(&joint, rev(1_000)), (a, rev(1_000)), (b, rev(1_000))]);
    let mut inputs = vec![offer(
        0,
        os.clone(),
        1_000,
        rev(2),
        demand(Some(40), vec![(joint.clone(), 20)]),
    )];
    resolve_joint_wallets(&reader, &mut inputs).expect("the balances read");
    assert_eq!(inputs[0].joint, vec![joint.clone()]);
    assert_eq!(inputs[0].paying_wallets(), vec![joint.clone()]);
    let out = gate_block(&reader, &LaneBoundDemand, &inputs).expect("the gate runs");
    assert_eq!(out.entries[0].verdict, Verdict::Admitted);
    assert_eq!(out.entries[0].commitments.len(), 1);
    assert_eq!(committed(&out, &joint), rev(2 * 20));
    assert_eq!(committed(&out, a), U256::ZERO);
    assert_eq!(committed(&out, b), U256::ZERO);
}

#[test]
fn a_later_envelope_sees_earlier_commitments() {
    let os = owners(1);
    let a = &os[0];
    let reader = balances(&[(a, rev(500))]);
    let mut inputs = Vec::with_capacity(3);
    for i in 0..3 {
        inputs.push(offer(
            i,
            vec![a.clone()],
            1_000,
            rev(2),
            demand(Some(100), vec![(a.clone(), 100)]),
        ));
    }
    let out = gate_block(&reader, &LaneBoundDemand, &inputs).expect("the gate runs");
    assert_eq!(out.admitted(), vec![true, true, false]);
    assert_eq!(
        out.entries[2].verdict,
        Verdict::Refused(Refusal::InsufficientFunds {
            wallet: wallet_channel_id(a),
            need: rev(200),
            have: rev(100),
        })
    );
    assert_eq!(committed(&out, a), rev(400));
}

#[test]
fn an_unfunded_component_refuses_the_envelope() {
    let os = owners(2);
    let (a, b) = (&os[0], &os[1]);
    let reader = balances(&[(a, rev(10_000))]);
    let mut inputs = vec![offer(
        0,
        os.clone(),
        1_000,
        rev(2),
        demand(Some(40), vec![(pair(a, b), 20)]),
    )];
    resolve_joint_wallets(&reader, &mut inputs).expect("the balances read");
    let out = gate_block(&reader, &LaneBoundDemand, &inputs).expect("the gate runs");
    assert_eq!(
        out.entries[0].verdict,
        Verdict::Refused(Refusal::InsufficientFunds {
            wallet: wallet_channel_id(b),
            need: rev(40),
            have: U256::ZERO,
        })
    );
    assert!(out.entries[0].commitments.is_empty());
    assert_eq!(committed(&out, a), U256::ZERO);
}

#[test]
fn a_component_is_not_charged_a_split_share() {
    let os = owners(2);
    let (a, b) = (&os[0], &os[1]);
    let lanes = || demand(Some(40), vec![(pair(a, b), 20)]);
    let exact = balances(&[(a, rev(20)), (b, rev(20))]);
    let out = gate_block(&exact, &LaneBoundDemand, &[offer(
        0,
        os.clone(),
        1_000,
        rev(1),
        lanes(),
    )])
    .expect("the gate runs");
    assert_eq!(out.entries[0].verdict, Verdict::Admitted);
    assert_eq!(committed(&out, a), rev(20));
    assert_eq!(committed(&out, b), rev(20));

    let short = balances(&[(a, rev(19)), (b, rev(20))]);
    let out = gate_block(&short, &LaneBoundDemand, &[offer(
        0,
        os.clone(),
        1_000,
        rev(1),
        lanes(),
    )])
    .expect("the gate runs");
    assert_eq!(
        out.entries[0].verdict,
        Verdict::Refused(Refusal::InsufficientFunds {
            wallet: wallet_channel_id(a),
            need: rev(20),
            have: rev(19),
        }),
        "a split share of 10 would fit a's 19"
    );
}

#[test]
fn an_unfunded_joint_wallet_makes_each_component_pay() {
    let os = owners(2);
    let (a, b) = (&os[0], &os[1]);
    let joint = pair(a, b);
    let reader = balances(&[(&joint, U256::ZERO), (a, rev(1_000)), (b, rev(1_000))]);
    let mut inputs = vec![offer(
        0,
        os.clone(),
        1_000,
        rev(2),
        demand(Some(40), vec![(joint.clone(), 20)]),
    )];
    resolve_joint_wallets(&reader, &mut inputs).expect("the balances read");
    assert!(inputs[0].joint.is_empty());
    let mut components = os.clone();
    components.sort_by_cached_key(WalletOwner::canonical_bytes);
    assert_eq!(inputs[0].paying_wallets(), components);
    let out = gate_block(&reader, &LaneBoundDemand, &inputs).expect("the gate runs");
    assert_eq!(out.entries[0].verdict, Verdict::Admitted);
    assert_eq!(committed(&out, a), rev(2 * 20));
    assert_eq!(committed(&out, b), rev(2 * 20));
    assert_eq!(committed(&out, &joint), U256::ZERO);
}

#[test]
fn a_self_sealed_envelope_commits_the_estimate_not_the_limit() {
    let os = owners(2);
    let (deployer, process) = (&os[0], &os[1]);
    let reader = balances(&[(process, rev(10_000))]);
    let sealed = offer(
        0,
        vec![deployer.clone()],
        1_000,
        rev(2),
        demand(Some(40), vec![(process.clone(), 40)]),
    )
    .with_sealed(vec![process.clone()]);
    assert_eq!(sealed.paying_wallets(), vec![process.clone()]);
    let out = gate_block(&reader, &LaneBoundDemand, &[sealed]).expect("the gate runs");
    assert_eq!(out.entries[0].verdict, Verdict::Admitted);
    assert_eq!(out.entries[0].delta, 40);
    assert_eq!(committed(&out, process), rev(2 * 40));
    assert_eq!(committed(&out, deployer), U256::ZERO);
}
