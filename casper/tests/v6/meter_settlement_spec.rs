// Added by the ca-canary merge of 2026-11-25 (DR-139 items 3, 6 and 11; step 5, design section 6):
// the settlement rows of model M5, of F:352 and of DR-113. A failed run pays each wallet its
// commitment, a row's phlo times its price is its debit, the proposer receives the COMM REV and
// the compute wallet the byte REV, each owner draw is debited and credited once, and a
// certificate overrun pays nothing (S4, S5).
use std::collections::{BTreeMap, HashMap};

use casper::rust::errors::CasperError;
use casper::rust::v6::block_record::EnvelopeOutcome;
use casper::rust::v6::gate::{
    gate_block, GateEntry, GateInput, GateOutcome, LaneBoundDemand, WalletId, WalletReader,
};
use casper::rust::v6::meter::{
    outcome, run_failure, EnvelopeDemand, LaneDemand, MeteredRun, OwnerDraw, RunFailure,
    WalletUsage,
};
use casper::rust::v6::run::EnvelopeRun;
use casper::rust::v6::settle::{charges, Settlement};
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::deploy_id::DeployIdV6;
use proptest::prelude::*;
use rholang::rust::interpreter::accounting::native_phlo_rules::NativeBoundSource;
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

fn rich(owners: &[&WalletOwner]) -> Balances {
    let mut map = HashMap::with_capacity(owners.len());
    for owner in owners {
        map.insert(wallet_channel_id(owner), U256::MAX);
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

fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

fn plus(left: U256, right: U256) -> U256 {
    left.checked_add(right).expect("the sum is within range")
}

fn deploy_id(i: usize) -> DeployIdV6 {
    let mut id = [0u8; 32];
    id[24..].copy_from_slice(&u64::try_from(i).expect("a small index").to_be_bytes());
    DeployIdV6::try_from(id.as_slice()).expect("a 32-byte deploy id")
}

fn offer(
    i: usize,
    signers: Vec<WalletOwner>,
    price: u64,
    lanes: Vec<(WalletOwner, u64)>,
) -> GateInput {
    let bound = lanes.iter().map(|(_, layer)| *layer).sum::<u64>();
    let mut keys = Vec::with_capacity(lanes.len());
    for lane in 0..lanes.len() {
        keys.push([u8::try_from(lane + 1).expect("a small lane index"); 32]);
    }
    GateInput {
        deploy_id: deploy_id(i),
        deployer: WalletOwner::compound(signers.clone()).expect("at least one signer"),
        named: Vec::new(),
        signers,
        cosignatures_valid: true,
        joint: Vec::new(),
        sealed: Vec::new(),
        bare_stack: false,
        phlo_limit: 1_000_000,
        phlo_price: rev(price),
        prior: None,
        demand: EnvelopeDemand::Estimated(LaneDemand {
            bound: Some(bound),
            lanes,
            keys,
            funding_lane: [0; 32],
            foreign: false,
            seal_lanes: Vec::new(),
        }),
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the sources are the
        // paying wallets and the caps cover every need.
        intent: casper::rust::v6::gate::FundingIntent::Exact,
    }
}

fn gated(inputs: &[GateInput], payers: &[&WalletOwner]) -> GateOutcome {
    let out = gate_block(&rich(payers), &LaneBoundDemand, inputs).expect("the gate runs");
    assert!(
        out.entries.iter().all(GateEntry::admitted),
        "{:?}",
        out.entries
    );
    out
}

fn usage(owner: &WalletOwner, comm_phlo: u64, byte_phlo: u64) -> (WalletId, WalletUsage) {
    (wallet_channel_id(owner), WalletUsage {
        owner: owner.clone(),
        comm_phlo,
        byte_phlo,
    })
}

fn owner_draw(
    owner: &WalletOwner,
    price: u64,
    comm_phlo: u64,
    byte_phlo: u64,
) -> (WalletId, OwnerDraw) {
    (wallet_channel_id(owner), OwnerDraw {
        owner: owner.clone(),
        comm_phlo,
        comm_rev: rev(price * comm_phlo),
        byte_phlo,
        byte_rev: rev(price * byte_phlo),
    })
}

fn run(
    entry: &GateEntry,
    failure: Option<RunFailure>,
    usages: Vec<(WalletId, WalletUsage)>,
    draws: Vec<(WalletId, OwnerDraw)>,
) -> EnvelopeRun {
    let by_wallet: BTreeMap<WalletId, WalletUsage> = usages.into_iter().collect();
    let comm_phlo = by_wallet.values().map(|usage| usage.comm_phlo).sum();
    let byte_phlo = by_wallet.values().map(|usage| usage.byte_phlo).sum();
    EnvelopeRun {
        deploy_id: entry.deploy_id,
        comm_phlo,
        byte_phlo,
        failure,
        user_log: Vec::new(),
        metered: MeteredRun {
            failure,
            comm_phlo,
            byte_phlo,
            by_wallet,
            owner_draws: draws.into_iter().collect(),
            ..MeteredRun::default()
        },
    }
}

fn row_of<'a>(
    settlement: &'a Settlement,
    owner: &WalletOwner,
) -> &'a casper::rust::v6::settle::EnvelopeCharge {
    let wallet = wallet_channel_id(owner);
    let mut rows = settlement.charges.iter().filter(|row| row.wallet == wallet);
    let row = rows.next().expect("the wallet has a charge row");
    assert!(rows.next().is_none(), "one row per wallet");
    row
}

fn debit_of(settlement: &Settlement, owner: &WalletOwner) -> U256 {
    settlement
        .debits
        .get(&wallet_channel_id(owner))
        .copied()
        .unwrap_or(U256::ZERO)
}

const FAILED: [(Option<RunFailure>, EnvelopeOutcome); 4] = [
    (Some(RunFailure::User), EnvelopeOutcome::UserFailure),
    (Some(RunFailure::SignedLimit), EnvelopeOutcome::Exhausted),
    (None, EnvelopeOutcome::Overdrawn),
    (
        Some(RunFailure::FiringExhausted),
        EnvelopeOutcome::FiringExhausted,
    ),
];

#[test]
fn a_failed_run_pays_each_wallet_its_commitment() {
    let os = owners(3);
    let (a, b, proposer) = (&os[0], &os[1], &os[2]);
    let inputs = vec![offer(0, vec![a.clone(), b.clone()], 2, vec![
        (a.clone(), 100),
        (b.clone(), 300),
    ])];
    let gate = gated(&inputs, &[a, b]);
    assert_eq!(gate.table.committed(&wallet_channel_id(a)), rev(200));
    assert_eq!(gate.table.committed(&wallet_channel_id(b)), rev(600));
    for (failure, failed) in FAILED {
        let runs = vec![run(
            &gate.entries[0],
            failure,
            vec![usage(a, 30, 5), usage(b, 50, 0)],
            Vec::new(),
        )];
        let settlement =
            charges(&inputs, &gate.entries, &runs, &[failed], proposer).expect("the block settles");
        assert_eq!(debit_of(&settlement, a), rev(200), "{failed:?}");
        assert_eq!(debit_of(&settlement, b), rev(600), "{failed:?}");
        assert_eq!(
            (
                row_of(&settlement, a).comm_phlo,
                row_of(&settlement, a).byte_phlo
            ),
            (30, 70)
        );
        assert_eq!(
            (
                row_of(&settlement, b).comm_phlo,
                row_of(&settlement, b).byte_phlo
            ),
            (50, 250)
        );
    }
}

#[test]
fn a_failed_run_credits_the_rest_to_the_compute_wallet() {
    let os = owners(3);
    let (a, b, proposer) = (&os[0], &os[1], &os[2]);
    let inputs = vec![offer(0, vec![a.clone(), b.clone()], 2, vec![
        (a.clone(), 100),
        (b.clone(), 300),
    ])];
    let gate = gated(&inputs, &[a, b]);
    let runs = vec![run(
        &gate.entries[0],
        Some(RunFailure::User),
        vec![usage(a, 30, 5), usage(b, 50, 0)],
        Vec::new(),
    )];
    let settlement = charges(
        &inputs,
        &gate.entries,
        &runs,
        &[EnvelopeOutcome::UserFailure],
        proposer,
    )
    .expect("the block settles");
    assert_eq!(settlement.proposer, wallet_channel_id(proposer));
    assert_eq!(settlement.proposer_credit, rev(2 * (30 + 50)));
    assert_eq!(settlement.compute_credit, rev(2 * (70 + 250)));
    assert_eq!(settlement.debited(), Some(rev(800)));
    assert!(settlement.is_balanced());
}

#[test]
fn the_byte_rev_reaches_the_compute_wallet() {
    let os = owners(4);
    let (a, owner, proposer) = (&os[0], &os[1], &os[2]);
    let inputs = vec![offer(0, vec![a.clone()], 5, vec![(a.clone(), 100)])];
    let gate = gated(&inputs, &[a]);
    let runs = vec![run(&gate.entries[0], None, vec![usage(a, 3, 7)], vec![
        owner_draw(owner, 4, 2, 6),
    ])];
    let settlement = charges(
        &inputs,
        &gate.entries,
        &runs,
        &[EnvelopeOutcome::Completed],
        proposer,
    )
    .expect("the block settles");
    let byte_rev = settlement
        .charges
        .iter()
        .map(|row| row.byte_rev)
        .chain(settlement.owner_draws.iter().map(|row| row.byte_rev))
        .fold(U256::ZERO, plus);
    assert_eq!(byte_rev, rev(5 * 7 + 4 * 6));
    assert_eq!(settlement.compute_credit, byte_rev, "no byte REV is burned");
    assert_eq!(settlement.proposer_credit, rev(5 * 3 + 4 * 2));
    assert_eq!(debit_of(&settlement, a), rev(5 * (3 + 7)));
    assert_eq!(debit_of(&settlement, owner), rev(4 * (2 + 6)));
    assert!(settlement.is_balanced());
}

#[test]
fn owner_draws_are_credited_once_per_component() {
    let os = owners(5);
    let (a, x, y, proposer) = (&os[0], &os[1], &os[2], &os[3]);
    let inputs = vec![
        offer(0, vec![a.clone()], 1, vec![(a.clone(), 100)]),
        offer(1, vec![a.clone()], 1, vec![(a.clone(), 100)]),
        offer(2, vec![a.clone()], 1, vec![(a.clone(), 100)]),
    ];
    let gate = gated(&inputs, &[a]);
    let runs = vec![
        run(&gate.entries[0], None, vec![usage(a, 1, 1)], vec![
            owner_draw(x, 3, 2, 1),
            owner_draw(y, 3, 2, 1),
        ]),
        run(&gate.entries[1], None, vec![usage(a, 1, 1)], vec![
            owner_draw(x, 3, 4, 0),
        ]),
        run(
            &gate.entries[2],
            Some(RunFailure::Certificate),
            vec![usage(a, 1, 1)],
            vec![owner_draw(x, 3, 50, 50)],
        ),
    ];
    let outcomes = [
        EnvelopeOutcome::Completed,
        EnvelopeOutcome::Completed,
        EnvelopeOutcome::CertificateOverrun,
    ];
    let settlement =
        charges(&inputs, &gate.entries, &runs, &outcomes, proposer).expect("the block settles");
    let rows: Vec<(DeployIdV6, WalletId)> = settlement
        .owner_draws
        .iter()
        .map(|row| (row.deploy_id, row.wallet.clone()))
        .collect();
    let mut expected = vec![
        (deploy_id(0), wallet_channel_id(x)),
        (deploy_id(0), wallet_channel_id(y)),
        (deploy_id(1), wallet_channel_id(x)),
    ];
    expected.sort();
    let mut found = rows.clone();
    found.sort();
    assert_eq!(found, expected, "one row per component and charging run");
    assert_eq!(debit_of(&settlement, x), rev(3 * (2 + 1) + 3 * 4));
    assert_eq!(debit_of(&settlement, y), rev(3 * (2 + 1)));
    let drawn_comm = settlement
        .owner_draws
        .iter()
        .map(|row| row.comm_rev)
        .fold(U256::ZERO, plus);
    let drawn_bytes = settlement
        .owner_draws
        .iter()
        .map(|row| row.byte_rev)
        .fold(U256::ZERO, plus);
    assert_eq!(drawn_comm, rev(3 * (2 + 2 + 4)));
    assert_eq!(drawn_bytes, rev(3 * (1 + 1)));
    assert_eq!(settlement.proposer_credit, plus(drawn_comm, rev(2)));
    assert_eq!(settlement.compute_credit, plus(drawn_bytes, rev(2)));
    assert!(settlement.is_balanced());
}

#[test]
fn a_lane_over_its_certified_bound_is_a_certificate_overrun_and_is_not_charged() {
    let os = owners(3);
    let (a, owner, proposer) = (&os[0], &os[1], &os[2]);
    let failure = run_failure(false, NativeBoundSource::Certificate, true, false, false);
    assert_eq!(failure, Some(RunFailure::Certificate));
    let overrun = outcome(true, failure, false, true);
    assert_eq!(overrun, EnvelopeOutcome::CertificateOverrun);
    let inputs = vec![offer(0, vec![a.clone()], 2, vec![(a.clone(), 100)])];
    let gate = gated(&inputs, &[a]);
    let runs = vec![run(
        &gate.entries[0],
        failure,
        vec![usage(a, 90, 40)],
        vec![owner_draw(owner, 1, 5, 5)],
    )];
    let settlement =
        charges(&inputs, &gate.entries, &runs, &[overrun], proposer).expect("the block settles");
    assert!(settlement.charges.is_empty());
    assert!(settlement.owner_draws.is_empty());
    assert!(settlement.debits.is_empty());
    assert_eq!(settlement.proposer_credit, U256::ZERO);
    assert_eq!(settlement.compute_credit, U256::ZERO);
}

#[test]
fn a_lane_over_its_bound_under_the_signed_limit_is_a_certificate_overrun() {
    for evaluation_failed in [false, true] {
        let failure = run_failure(
            false,
            NativeBoundSource::SignedLimit,
            true,
            false,
            evaluation_failed,
        );
        assert_eq!(failure, Some(RunFailure::Certificate));
        assert_eq!(
            outcome(true, failure, false, true),
            EnvelopeOutcome::CertificateOverrun
        );
    }
    let denied = run_failure(true, NativeBoundSource::SignedLimit, true, false, true);
    assert_eq!(
        denied,
        Some(RunFailure::Certificate),
        "the lane check comes before the source"
    );
}

#[test]
fn a_bound_denial_takes_the_class_of_the_bound_source() {
    assert_eq!(
        run_failure(true, NativeBoundSource::Certificate, false, false, true),
        Some(RunFailure::Certificate)
    );
    assert_eq!(
        run_failure(true, NativeBoundSource::SignedLimit, false, false, true),
        Some(RunFailure::SignedLimit)
    );
}

#[test]
fn an_out_of_phlogistons_without_a_bound_denial_is_a_user_failure() {
    for source in [
        NativeBoundSource::Certificate,
        NativeBoundSource::SignedLimit,
    ] {
        let failure = run_failure(false, source, false, false, true);
        assert_eq!(failure, Some(RunFailure::User));
        assert_eq!(
            outcome(true, failure, false, true),
            EnvelopeOutcome::UserFailure
        );
    }
}

#[test]
fn a_signed_limit_denial_beside_a_user_abort_is_exhausted() {
    let failure = run_failure(true, NativeBoundSource::SignedLimit, false, false, true);
    assert_eq!(failure, Some(RunFailure::SignedLimit));
    assert_eq!(
        outcome(true, failure, false, true),
        EnvelopeOutcome::Exhausted
    );
}

proptest! {
    #[test]
    fn a_failed_rows_phlo_times_price_equals_its_debit(
        price in 0u64..1_000_000,
        layers in (0u64..10_000, 0u64..10_000),
        used in ((0u64..20_000, 0u64..500), (0u64..20_000, 0u64..500)),
        failed in 0usize..4,
    ) {
        let os = owners(3);
        let (a, b, proposer) = (&os[0], &os[1], &os[2]);
        let inputs = vec![offer(0, vec![a.clone(), b.clone()], price, vec![(a.clone(), layers.0), (b.clone(), layers.1)])];
        let gate = gated(&inputs, &[a, b]);
        let (failure, failed) = FAILED[failed];
        let runs = vec![run(
            &gate.entries[0],
            failure,
            vec![usage(a, used.0.0, used.0.1), usage(b, used.1.0, used.1.1)],
            Vec::new(),
        )];
        let settlement = charges(&inputs, &gate.entries, &runs, &[failed], proposer).expect("the block settles");
        for (row, (owner, comm_used, share)) in [(a, used.0.0, layers.0), (b, used.1.0, layers.1)]
            .into_iter()
            .filter(|(_, _, share)| price != 0 && *share != 0)
            .map(|(owner, comm_used, share)| (row_of(&settlement, owner), (owner, comm_used, share)))
        {
            let debit = plus(row.comm_rev, row.byte_rev);
            prop_assert_eq!(row.phlo_price.mul_u64(row.comm_phlo + row.byte_phlo), Some(debit));
            prop_assert_eq!(row.comm_phlo + row.byte_phlo, share);
            prop_assert_eq!(row.comm_phlo, comm_used.min(share));
            prop_assert_eq!(debit, gate.table.committed(&wallet_channel_id(owner)));
            prop_assert_eq!(debit_of(&settlement, owner), debit);
        }
        prop_assert_eq!(settlement.debited(), gate.table.wallets().map(|(_, amount)| *amount).try_fold(U256::ZERO, |sum, amount| sum.checked_add(amount)));
        prop_assert!(settlement.is_balanced());
    }
}
