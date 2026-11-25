//! G1-4b (DR-123): tests of the check before execution. One property test
//! covers each invariant: the hold sums, the placement, the caps, a
//! brute-force oracle, determinism, feasibility and the on-chain rule. Unit
//! tests cover the edges, the settlement limits (arbitration M3) and the
//! analysis of deep terms, which runs to completion after DR-131.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::var::VarInstance;
use models::rhoapi::{CostSignature, EVar, Expr, New, Par, Receive, ReceiveBind, Send, Var};
use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleV1};
use models::rust::phlo_source::PhloSourceLimits;
use models::rust::phlo_wire::PhloWireLimits;
use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::TestRunner;
// Added by dedup (task 11415, D2): the gate no longer imports `Message`, so
// these tests import it for `encode_to_vec`.
use prost::Message;
use rholang::rust::interpreter::accounting::authority::cost_signature_to_sig;
use rholang::rust::interpreter::accounting::cost_accounting::CostAccounting;
use rholang::rust::interpreter::accounting::delta_sigma::estimate::dismantle_term;
use rholang::rust::interpreter::accounting::native_phlo_rules::{
    native_resource_compatibility_rule, NativePhloDimension,
};
use rholang::rust::interpreter::accounting::phlo_execution::PhloSourceConsent;
use rholang::rust::interpreter::accounting::SignatureChannel;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::reduce::DebruijnInterpreter;
use rholang::rust::interpreter::rho_runtime::RhoISpace;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

use super::*;
// Added by DR-134 (DR-65, design §8.4): the capacity cap of a batch member.
use crate::rust::util::rholang::costacc::direct_wallet_funding::capped_capacity;
use crate::rust::util::rholang::costacc::production_limits::offered_funded_v6_production_limits;

// ── Fixtures ───────────────────────────────────────────────────────────────

const LANES: usize = 2;

fn limits() -> NativeOfferedFamilyLimits { offered_funded_v6_production_limits().family }

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the U256 sum of the small amounts of a
// test, which stays far below 2^256-1.
fn amount_sum(values: impl IntoIterator<Item = U256>) -> U256 {
    values.into_iter().fold(U256::ZERO, |total, value| {
        total
            .checked_add(value)
            .expect("a sum of small test amounts fits")
    })
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price is the U256 of
// `price` (it was `price`).
/// The native schedule: compute, introduction, transfer and trace, each with
/// weight 1.
fn descriptor(price: u64) -> PhloScheduleV1<'static> {
    let identities: [&'static [u8]; 4] = [b"compute", b"introduction", b"transfer", b"trace"];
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
        actual_price: U256::from_u64(price),
        compatibility_rule: native_resource_compatibility_rule(),
    }
}

fn source_limits() -> PhloSourceLimits {
    PhloSourceLimits {
        wire: PhloWireLimits {
            total_bytes: 1_048_576,
            field_bytes: 524_288,
        },
        resource_permissions: 64,
        authority_nodes: 65_536,
    }
}

/// One lane: a ground signature of one unit, its authority, its lane key and
/// the encoded supply channel that keys its resources.
struct Lane {
    signature: CostSignature,
    authority: Sig,
    key: [u8; 32],
    location: Vec<u8>,
}

fn lane(tag: u8) -> Lane {
    let signature = CostSignature {
        value: Some(CostSignatureValue::Ground(vec![tag; 4])),
    };
    let authority = cost_signature_to_sig(&signature).expect("a ground signature is a Sig");
    Lane {
        key: authority.lane_hash(),
        location: SignatureChannel::from_sig(&authority).par.encode_to_vec(),
        signature,
        authority,
    }
}

#[derive(Clone, Debug)]
struct SourceCase {
    capacity: u64,
    hold_cap: u64,
    debit_cap: u64,
    fee: bool,
    /// One permission flag for each count of the case.
    permits: Vec<bool>,
}

/// One generated instance: the counts of the estimate, its completeness, the
/// signed limit (B plus `extra`), and the sources at R0.
#[derive(Clone, Debug)]
struct Case {
    price: u64,
    /// (lane, class, count), with distinct (lane, class) and count ≥ 1.
    counts: Vec<(usize, usize, u64)>,
    extra: u64,
    complete: bool,
    sources: Vec<SourceCase>,
    /// The custody tag of each source. The tags are distinct.
    custody: Vec<u8>,
    total_exposure: u128,
    cursors: (usize, usize),
}

impl Case {
    fn bound(&self) -> u64 { self.counts.iter().map(|(_, _, count)| count).sum() }

    fn limit(&self) -> u64 { self.bound() + self.extra }

    fn remainder(&self) -> u128 {
        match self.complete {
            true => 0,
            false => u128::from(self.extra) * u128::from(self.price),
        }
    }

    fn cap(&self, index: usize) -> u64 {
        let source = &self.sources[index];
        source.capacity.min(source.hold_cap).min(source.debit_cap)
    }
}

fn arb_case(max_price: u64) -> impl Strategy<Value = Case> {
    (
        1usize..=3,
        1..=max_price,
        any::<bool>(),
        0u64..=3,
        0u128..=40,
        prop::collection::btree_map((0..LANES, 0usize..4), 1u64..=3, 0..=3),
    )
        .prop_flat_map(|(n, price, complete, extra, total_exposure, entries)| {
            let m = entries.len();
            let sources = prop::collection::vec(
                (
                    0u64..=12,
                    0u64..=12,
                    0u64..=12,
                    prop::bool::weighted(0.75),
                    prop::collection::vec(prop::bool::weighted(0.75), m),
                ),
                n,
            );
            let custody = Just((1..=n as u8).collect::<Vec<_>>()).prop_shuffle();
            (
                Just(price),
                Just(complete),
                Just(extra),
                Just(total_exposure),
                Just(entries),
                sources,
                custody,
                0..n,
                0..n,
            )
        })
        .prop_map(
            |(price, complete, extra, total_exposure, entries, sources, custody, resource, fee)| {
                Case {
                    price,
                    counts: entries
                        .into_iter()
                        .map(|((lane, class), count)| (lane, class, count))
                        .collect(),
                    extra,
                    complete,
                    sources: sources
                        .into_iter()
                        .map(|(capacity, hold_cap, debit_cap, fee, permits)| SourceCase {
                            capacity,
                            hold_cap,
                            debit_cap,
                            fee,
                            permits,
                        })
                        .collect(),
                    custody,
                    total_exposure,
                    cursors: (resource, fee),
                }
            },
        )
}

/// The estimate of a case: one count for each (lane, class), B = Σ counts
/// (weights and units are 1), and the reason `OpenData` when incomplete.
fn estimate_of(case: &Case, lanes: &[Lane]) -> CostEstimate {
    CostEstimate {
        quantities: case
            .counts
            .iter()
            .map(|(lane, class, count)| ((lanes[*lane].key, *class), *count))
            .collect(),
        bound_phlo: case.bound(),
        signatures: case
            .counts
            .iter()
            .map(|(lane, _, _)| (lanes[*lane].key, lanes[*lane].signature.clone()))
            .collect(),
        completeness: match case.complete {
            true => Completeness::Complete,
            false => Completeness::Incomplete(IncompleteReason::OpenData),
        },
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price ceilings, the signed caps, the
// funding sources, the total exposure and the price take the U256 of the small amounts of the case
// (they took the amounts), and the minimum price is the U256 zero (it was 0).
/// Builds the estimate, the signed terms and the funding side of `case`, and
/// passes them to `body`.
fn with_instance<R>(
    case: &Case,
    onchain: &[bool],
    body: impl FnOnce(&CostEstimate, &GateTerms<'_>, &GateFunding<'_>) -> R,
) -> R {
    let lanes = (0..LANES)
        .map(|tag| lane(tag as u8 + 1))
        .collect::<Vec<_>>();
    let schedule = descriptor(case.price);
    let terms_bytes = schedule
        .encode(PhloGenesisPolicy::LIMITS)
        .expect("the schedule encodes");
    let binding =
        PhloScheduleBinding::new(&schedule, PhloGenesisPolicy::LIMITS).expect("the schedule binds");
    let estimate = estimate_of(case, &lanes);
    let controls = PhloControlsV1 {
        limit: case.limit(),
        price_ceiling: U256::from_u64(case.price),
        required_owner_ceilings: vec![U256::from_u64(case.price)],
        permitted_schedules: vec![schedule.clone()],
    };
    let custodies = case
        .custody
        .iter()
        .map(|tag| [*tag; 32])
        .collect::<Vec<_>>();
    let permissions = case
        .sources
        .iter()
        .map(|source| {
            case.counts
                .iter()
                .zip(&source.permits)
                .filter(|(_, permitted)| **permitted)
                .map(|((lane, class, _), _)| PhloResource {
                    location: &lanes[*lane].location,
                    class: *class,
                    acquisition_terms: &terms_bytes,
                    authority: &lanes[*lane].authority,
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let policies = case
        .sources
        .iter()
        .zip(&custodies)
        .zip(&permissions)
        .map(|((source, custody), resources)| {
            PhloSourceConsent {
                custody,
                hold_cap: U256::from_u64(source.hold_cap),
                debit_cap: U256::from_u64(source.debit_cap),
                fee_permitted: source.fee,
                resources,
            }
            .wire_policy(
                limits().measured.settlement.matching.execution,
                source_limits(),
            )
            .expect("the source policy encodes")
        })
        .collect::<Vec<_>>();
    let mut fill_order = (0..case.sources.len()).collect::<Vec<_>>();
    fill_order.sort_by_key(|position| custodies[*position]);
    let funding = GateFunding {
        sources: case
            .sources
            .iter()
            .zip(&custodies)
            .map(|(source, custody)| PhloFundingSource {
                custody,
                capacity: U256::from_u64(source.capacity),
                exposure_limit: U256::from_u64(source.hold_cap),
                debit_limit: U256::from_u64(source.debit_cap),
            })
            .collect(),
        signed: &policies,
        onchain: onchain.to_vec(),
        fill_order,
        total_exposure: U256::from_u128(case.total_exposure),
        cursors: case.cursors,
    };
    let terms = GateTerms {
        controls: &controls,
        minimum_price: U256::ZERO,
        limit: case.limit(),
        price: U256::from_u64(case.price),
        schedule: &binding,
        selected_terms: &terms_bytes,
    };
    body(&estimate, &terms, &funding)
}

fn decide_case(case: &Case, onchain: &[bool]) -> Result<OfferedGate, OfferedGateRejection> {
    with_instance(case, onchain, |estimate, terms, funding| {
        decide(
            estimate,
            onchain.iter().any(|flag| *flag),
            terms,
            funding,
            limits(),
        )
    })
}

fn signed_only(case: &Case) -> Vec<bool> { vec![false; case.sources.len()] }

// ── The brute-force oracle ─────────────────────────────────────────────────

/// Whether some placement fits: every obligation, the fee included, splits
/// over its eligible sources, each source holds at most min(balance, hold
/// cap, debit cap), the remainder fits the room that is left, and the total
/// hold stays within the total exposure. It enumerates every split.
fn oracle_fits(case: &Case) -> bool {
    let caps = (0..case.sources.len())
        .map(|index| case.cap(index))
        .collect::<Vec<_>>();
    let mut columns = vec![(
        1u64,
        case.sources
            .iter()
            .map(|source| source.fee)
            .collect::<Vec<_>>(),
    )];
    for (index, (_, _, count)) in case.counts.iter().enumerate() {
        columns.push((
            count * case.price,
            case.sources
                .iter()
                .map(|source| source.permits[index])
                .collect(),
        ));
    }
    let mut loads = vec![0u64; caps.len()];
    let first = columns[0].0;
    search(
        &columns,
        (0, 0, first),
        &caps,
        &mut loads,
        case.remainder(),
        case.total_exposure,
    )
}

/// Places what is `left` of column `at.0`, from source `at.1` on.
fn search(
    columns: &[(u64, Vec<bool>)],
    at: (usize, usize, u64),
    caps: &[u64],
    loads: &mut [u64],
    remainder: u128,
    exposure: u128,
) -> bool {
    let (column, source, left) = at;
    if column == columns.len() {
        let room = caps
            .iter()
            .zip(loads.iter())
            .map(|(cap, load)| u128::from(cap - load))
            .sum::<u128>();
        let known = loads.iter().map(|load| u128::from(*load)).sum::<u128>();
        return room >= remainder && known + remainder <= exposure;
    }
    if source == caps.len() {
        let next = columns.get(column + 1).map_or(0, |next| next.0);
        return left == 0
            && search(
                columns,
                (column + 1, 0, next),
                caps,
                loads,
                remainder,
                exposure,
            );
    }
    let most = match columns[column].1[source] {
        true => left.min(caps[source] - loads[source]),
        false => 0,
    };
    for amount in (0..=most).rev() {
        loads[source] += amount;
        let found = search(
            columns,
            (column, source + 1, left - amount),
            caps,
            loads,
            remainder,
            exposure,
        );
        loads[source] -= amount;
        if found {
            return true;
        }
    }
    false
}

// ── Property tests, one per invariant ──────────────────────────────────────

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total hold is compared with the
    // U256 of the expected u128 sum.
    /// Hold sums (design §6.1, §6.2): a complete estimate holds B·phloPrice + 1
    /// and an incomplete one holds phloLimit·phloPrice + 1.
    #[test]
    fn the_total_hold_is_the_cost_or_the_full_limit(case in arb_case(3)) {
        if let Ok(gate) = decide_case(&case, &signed_only(&case)) {
            let price = u128::from(case.price);
            let expected = match case.complete {
                true => u128::from(case.bound()) * price + 1,
                false => u128::from(case.limit()) * price + 1,
            };
            prop_assert_eq!(gate.total_hold(), U256::from_u128(expected));
            prop_assert_eq!(gate.estimate_phlo(), case.bound());
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remainder goes in as a U256; the
    // cells, the obligation amounts, the holds and the parts are U256, so a zero test is `is_zero`,
    // the sums are checked U256 sums, and a room is the checked difference of the U256 cap and the
    // known hold (the u128 difference panicked in a debug build when the hold exceeded the cap).
    /// Placement: the known demand and the fee sit on eligible sources, the
    /// obligations are covered exactly, and the remainder fills the sources
    /// in canonical custody order.
    #[test]
    fn known_demand_sits_on_eligible_sources_and_the_remainder_follows_custody_order(
        case in arb_case(3),
    ) {
        let onchain = signed_only(&case);
        let placed = with_instance(&case, &onchain, |estimate, terms, funding| {
            let bound = match case.complete {
                true => estimate.bound_phlo,
                false => terms.limit,
            };
            with_estimated_obligations(estimate, terms, bound, limits(), |obligations| {
                let eligible = eligibility(obligations, funding, limits())?;
                let placed = place_holds(
                    obligations,
                    &funding.sources,
                    &eligible,
                    &funding.onchain,
                    funding.total_exposure,
                    funding.cursors,
                    U256::from_u128(case.remainder()),
                    &funding.fill_order,
                    limits().policy,
                )?;
                Ok((eligible, obligations.amounts().to_vec(), placed, funding.fill_order.clone()))
            })
        });
        if let Ok((eligible, amounts, placed, fill_order)) = placed {
            for (row, (cells, hold)) in placed.assignment.iter().zip(&placed.known).enumerate() {
                for (column, amount) in cells.iter().enumerate() {
                    prop_assert!(amount.is_zero() || eligible[row][column]);
                }
                prop_assert_eq!(amount_sum(cells.iter().copied()), *hold);
            }
            for (column, amount) in amounts.iter().enumerate() {
                prop_assert_eq!(
                    amount_sum(placed.assignment.iter().map(|cells| cells[column])),
                    *amount
                );
            }
            let rooms = fill_order
                .iter()
                .map(|position| {
                    U256::from_u64(case.cap(*position))
                        .checked_sub(placed.known[*position])
                        .expect("a known hold stays within the cap of its source")
                })
                .collect::<Vec<_>>();
            let parts = fill_order
                .iter()
                .map(|position| placed.remainder[*position])
                .collect::<Vec<_>>();
            let partial = parts.iter().rposition(|part| !part.is_zero());
            if let Some(last) = partial {
                for index in 0..last {
                    prop_assert_eq!(parts[index], rooms[index]);
                }
                prop_assert!(parts[last + 1..].iter().all(|part| part.is_zero()));
            }
            prop_assert_eq!(amount_sum(parts.iter().copied()), U256::from_u128(case.remainder()));
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the U256 holds are compared with the
    // U256 of the cap and of the total exposure.
    /// Caps: each hold is at most min(balance, hold cap, debit cap), and the
    /// total is at most the total exposure.
    #[test]
    fn each_hold_stays_within_the_caps_of_its_source(case in arb_case(3)) {
        if let Ok(gate) = decide_case(&case, &signed_only(&case)) {
            for (custody, hold) in gate.holds() {
                let position = case
                    .custody
                    .iter()
                    .position(|tag| [*tag; 32] == *custody)
                    .expect("every hold names a source");
                prop_assert!(*hold <= U256::from_u64(case.cap(position)));
            }
            prop_assert!(gate.total_hold() <= U256::from_u128(case.total_exposure));
        }
    }

    /// Oracle: the check rejects for insufficient phlogiston exactly when an
    /// exhaustive search on the small instance finds no fit.
    #[test]
    fn the_check_rejects_exactly_when_no_placement_fits(case in arb_case(1)) {
        let decision = decide_case(&case, &signed_only(&case));
        prop_assert_eq!(decision.is_ok(), oracle_fits(&case), "{:?}", decision);
        if let Err(rejection) = decision {
            prop_assert!(
                matches!(rejection, OfferedGateRejection::InsufficientPhlogiston(_)),
                "{rejection:?}"
            );
        }
    }

    /// Determinism (DR-102, design §6.4): the decision depends only on its
    /// inputs.
    #[test]
    fn the_decision_depends_only_on_its_inputs(case in arb_case(3)) {
        let onchain = signed_only(&case);
        let first = decide_case(&case, &onchain);
        let second = decide_case(&case, &onchain);
        prop_assert_eq!(&first, &second);
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the realized case places no
    // remainder, which is the U256 zero (it was 0).
    /// Feasibility (design §12): when realized use is at most the estimate for
    /// every lane and class and balances do not change, the selection after
    /// execution succeeds with capacity equal to the balance at R0.
    #[test]
    fn realized_use_within_the_estimate_settles(
        case in arb_case(3),
        realized in prop::collection::vec(0u64..=3, 3),
    ) {
        let case = Case { complete: true, ..case };
        let onchain = signed_only(&case);
        if decide_case(&case, &onchain).is_ok() {
            let realized_case = Case {
                counts: case
                    .counts
                    .iter()
                    .zip(&realized)
                    .map(|((lane, class, count), used)| (*lane, *class, (*count).min(*used)))
                    .filter(|(_, _, used)| *used > 0)
                    .collect(),
                ..case.clone()
            };
            let kept = case
                .counts
                .iter()
                .zip(&realized)
                .map(|((_, _, count), used)| (*count).min(*used) > 0)
                .collect::<Vec<_>>();
            let realized_case = Case {
                sources: realized_case
                    .sources
                    .iter()
                    .map(|source| SourceCase {
                        permits: source
                            .permits
                            .iter()
                            .zip(&kept)
                            .filter(|(_, kept)| **kept)
                            .map(|(permitted, _)| *permitted)
                            .collect(),
                        ..source.clone()
                    })
                    .collect(),
                extra: case.limit() - realized_case.bound(),
                ..realized_case
            };
            let settled = with_instance(&realized_case, &onchain, |estimate, terms, funding| {
                with_estimated_obligations(estimate, terms, estimate.bound_phlo, limits(), |obligations| {
                    let eligible = eligibility(obligations, funding, limits())?;
                    place_holds(
                        obligations,
                        &funding.sources,
                        &eligible,
                        &funding.onchain,
                        funding.total_exposure,
                        funding.cursors,
                        U256::ZERO,
                        &funding.fill_order,
                        limits().policy,
                    )
                })
            });
            prop_assert!(settled.is_ok(), "{:?}", settled);
        }
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): an on-chain hold is compared with
    // the U256 one (it was 1).
    /// The on-chain rule (map gap fill G-5): an offer with an on-chain payer
    /// is incomplete, binds the signed limit, and its on-chain purses hold at
    /// most the fee.
    #[test]
    fn an_on_chain_purse_holds_at_most_the_fee(
        case in arb_case(3),
        flags in prop::collection::vec(any::<bool>(), 3),
    ) {
        let onchain = flags[..case.sources.len()].to_vec();
        if let Ok(gate) = decide_case(&case, &onchain) {
            if onchain.iter().any(|flag| *flag) {
                prop_assert_eq!(gate.bound_source(), NativeBoundSource::SignedLimit);
                if case.complete {
                    prop_assert_eq!(
                        gate.kind(),
                        &OfferedEstimateKind::Incomplete(IncompleteReason::OnChainPayer)
                    );
                }
            }
            for (custody, hold) in gate.holds() {
                let position = case
                    .custody
                    .iter()
                    .position(|tag| [*tag; 32] == *custody)
                    .expect("every hold names a source");
                if onchain[position] {
                    prop_assert!(*hold <= U256::ONE, "an on-chain purse holds {hold}");
                }
            }
        }
    }

    /// Classification (design §6.1): only a complete estimate of an offer
    /// without on-chain payers binds `Certificate`, with the bound B.
    #[test]
    fn only_a_complete_estimate_binds_the_certificate(
        case in arb_case(3),
        flags in prop::collection::vec(any::<bool>(), 3),
    ) {
        let onchain = flags[..case.sources.len()].to_vec();
        if let Ok(gate) = decide_case(&case, &onchain) {
            let certified = case.complete && !onchain.iter().any(|flag| *flag);
            prop_assert_eq!(
                gate.bound_source() == NativeBoundSource::Certificate,
                certified
            );
            let bound = match certified {
                true => case.bound(),
                false => case.limit(),
            };
            prop_assert_eq!(gate.resource_bound(), bound);
        }
    }
}

/// The generated instances reach both outcomes of the check, and accepted
/// incomplete estimates place a remainder, so the property tests above are
/// not vacuous.
#[test]
fn generated_instances_reach_acceptance_and_rejection() {
    for (price, label) in [(3, "price up to 3"), (1, "oracle")] {
        let mut runner = TestRunner::deterministic();
        let strategy = arb_case(price);
        let (mut accepted, mut rejected, mut incomplete, mut remainder) = (0, 0, 0, 0);
        for _ in 0..256 {
            let case = strategy
                .new_tree(&mut runner)
                .expect("a generated case")
                .current();
            match decide_case(&case, &signed_only(&case)) {
                Ok(_) => {
                    accepted += 1;
                    if !case.complete {
                        incomplete += 1;
                        if case.remainder() > 0 {
                            remainder += 1;
                        }
                    }
                }
                Err(_) => rejected += 1,
            }
        }
        eprintln!(
            "{label}: accepted {accepted}, rejected {rejected}, incomplete {incomplete}, remainder {remainder}"
        );
        assert!(accepted >= 48, "{label}: {accepted} accepted");
        assert!(rejected >= 48, "{label}: {rejected} rejected");
        assert!(
            incomplete >= 16,
            "{label}: {incomplete} incomplete accepted"
        );
        assert!(remainder >= 8, "{label}: {remainder} remainders placed");
    }
}

// ── Edges ──────────────────────────────────────────────────────────────────

fn simple_case(complete: bool) -> Case {
    Case {
        price: 2,
        counts: vec![(0, 0, 3), (0, 1, 2), (1, 2, 1)],
        extra: 4,
        complete,
        sources: vec![
            SourceCase {
                capacity: 100,
                hold_cap: 100,
                debit_cap: 100,
                fee: true,
                permits: vec![true; 3],
            },
            SourceCase {
                capacity: 100,
                hold_cap: 100,
                debit_cap: 100,
                fee: false,
                permits: vec![true; 3],
            },
        ],
        custody: vec![2, 1],
        total_exposure: 1_000,
        cursors: (0, 0),
    }
}

/// An estimate above the signed limit is rejected before any other step
/// (design §6.3 item 1).
#[test]
fn an_estimate_above_the_signed_limit_is_rejected() {
    let case = simple_case(true);
    let decision = with_instance(&case, &signed_only(&case), |estimate, terms, funding| {
        let short = GateTerms {
            limit: estimate.bound_phlo - 1,
            ..*terms
        };
        decide(estimate, false, &short, funding, limits())
    });
    assert_eq!(
        decision,
        Err(OfferedGateRejection::EstimateAboveLimit {
            estimate: case.bound(),
            limit: case.bound() - 1
        })
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total holds are compared with the
// U256 of the same sums.
/// The worked case: a complete estimate holds B·price + 1 under
/// `Certificate`, and an incomplete one fills the remainder in custody order.
#[test]
fn the_holds_of_a_complete_and_an_incomplete_estimate() {
    let complete = decide_case(&simple_case(true), &[false, false]).expect("the holds fit");
    assert_eq!(complete.kind(), &OfferedEstimateKind::Complete);
    assert_eq!(complete.bound_source(), NativeBoundSource::Certificate);
    assert_eq!(complete.resource_bound(), 6);
    assert_eq!(complete.total_hold(), U256::from_u64(6 * 2 + 1));
    let incomplete = decide_case(&simple_case(false), &[false, false]).expect("the holds fit");
    assert_eq!(incomplete.bound_source(), NativeBoundSource::SignedLimit);
    assert_eq!(incomplete.resource_bound(), 10);
    assert_eq!(incomplete.total_hold(), U256::from_u64(10 * 2 + 1));
    assert_eq!(
        incomplete
            .holds()
            .iter()
            .map(|(custody, _)| custody[0])
            .collect::<Vec<_>>(),
        vec![1, 2],
        "the holds follow canonical custody order"
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the remainder left is the U256 one (it
// was 1).
/// The remainder of an incomplete estimate is placed completely or not at
/// all (P1:1990-1992): one atomic unit too little capacity rejects.
#[test]
fn a_remainder_that_does_not_fit_rejects_the_offer() {
    let mut case = simple_case(false);
    let hold = case.limit() * case.price + 1;
    for source in &mut case.sources {
        source.capacity = hold / 2;
    }
    case.sources[0].capacity = hold - case.sources[1].capacity;
    assert!(decide_case(&case, &[false, false]).is_ok());
    case.sources[0].capacity -= 1;
    assert_eq!(
        decide_case(&case, &[false, false]),
        Err(OfferedGateRejection::InsufficientPhlogiston(
            InsufficientCause::RemainderLeft { left: U256::ONE }
        ))
    );
}

/// A total hold above the signed total exposure rejects the offer.
#[test]
fn a_total_hold_above_the_exposure_rejects_the_offer() {
    let mut case = simple_case(false);
    let hold = u128::from(case.limit() * case.price + 1);
    case.total_exposure = hold;
    assert!(decide_case(&case, &[false, false]).is_ok());
    case.total_exposure = hold - 1;
    assert!(matches!(
        decide_case(&case, &[false, false]),
        Err(OfferedGateRejection::InsufficientPhlogiston(_))
    ));
}

/// The rejection text of P1:2210.
#[test]
fn holds_that_do_not_fit_are_insufficient_phlogiston() {
    let mut case = simple_case(true);
    for source in &mut case.sources {
        source.fee = false;
    }
    let rejection = decide_case(&case, &[false, false]).expect_err("no source pays the fee");
    assert_eq!(
        rejection,
        OfferedGateRejection::InsufficientPhlogiston(InsufficientCause::NoPlacement)
    );
    assert!(rejection.to_string().starts_with("insufficient phlogiston"));
}

/// Arbitration M3: a witness above the settlement limits rejects the offer
/// before execution. Settlement would check the same limits after all the
/// work.
#[test]
fn a_witness_above_the_settlement_limits_rejects_before_execution() {
    let case = simple_case(true);
    let mut narrow = limits();
    narrow
        .measured
        .settlement
        .matching
        .execution
        .resource_entries = 2 * case.counts.len() - 1;
    let decision = with_instance(&case, &signed_only(&case), |estimate, terms, funding| {
        decide(estimate, false, terms, funding, narrow)
    });
    assert!(
        matches!(decision, Err(OfferedGateRejection::SettlementLimits(_))),
        "{decision:?}"
    );
    narrow
        .measured
        .settlement
        .matching
        .execution
        .resource_entries = 2 * case.counts.len();
    let decision = with_instance(&case, &signed_only(&case), |estimate, terms, funding| {
        decide(estimate, false, terms, funding, narrow)
    });
    assert!(decision.is_ok(), "{decision:?}");
}

// ── The analysis inside the check ──────────────────────────────────────────

fn evaluator() -> Arc<DebruijnInterpreter> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a test runtime")
        .block_on(async {
            let mut stores = InMemoryStoreManager::new();
            let store = stores.r_space_stores().await.expect("in-memory stores");
            let space = RSpace::create(store, Arc::new(Box::new(Matcher))).expect("a test space");
            let space: RhoISpace = Arc::new(Box::new(space));
            DebruijnInterpreter::new(
                space,
                Arc::new(HashMap::new()),
                Arc::new(tokio::sync::RwLock::new(HashMap::new())),
                Arc::new(HashMap::new()),
                CostAccounting::empty_cost(),
            )
        })
}

fn funding() -> Sig { Sig::Ground(vec![9, 9, 9, 9]) }

fn bound_level(level: i32) -> Par {
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EVarBody(EVar {
            v: Some(Var {
                var_instance: Some(VarInstance::BoundVar(level)),
            }),
        })),
    }])
}

/// `depth` levels of `new x in { x!(1) | for (_ <- x) { … } }`, built from the
/// inside out without recursion.
fn deep_chain(depth: usize) -> Par {
    let mut par = Par::default();
    for _ in 0..depth {
        let mut level = Par::default();
        level.sends.push(Send {
            chan: Some(bound_level(0)),
            data: vec![Par::default().with_exprs(vec![Expr {
                expr_instance: Some(ExprInstance::GInt(1)),
            }])],
            persistent: false,
            locally_free: vec![1],
            connective_used: false,
        });
        level.receives.push(Receive {
            binds: vec![ReceiveBind {
                patterns: Vec::new(),
                source: Some(bound_level(0)),
                remainder: None,
                free_count: 0,
                cost_signature: None,
            }],
            body: Some(par),
            persistent: false,
            peek: false,
            bind_count: 0,
            locally_free: vec![1],
            connective_used: false,
            condition: None,
        });
        par = Par::default().with_news(vec![New {
            bind_count: 1,
            p: Some(level),
            uri: Vec::new(),
            injections: BTreeMap::new(),
            locally_free: Vec::new(),
        }]);
    }
    par
}

/// The G1-4a finding, after DR-131: the analysis of a 1,000-level chain runs
/// to completion on its heap work stacks, and the check gets its estimate.
#[test]
fn a_deep_chain_is_analyzed_to_completion() {
    let term = deep_chain(1_000);
    let schedule = descriptor(1);
    let binding =
        PhloScheduleBinding::new(&schedule, PhloGenesisPolicy::LIMITS).expect("the schedule binds");
    let reducer = evaluator();
    let estimate = estimate_resolved(&term, &funding(), &binding, &reducer);
    dismantle_term(term);
    assert!(estimate.is_ok(), "{estimate:?}");
}

/// A term that does not parse is invalid.
#[test]
fn a_term_that_does_not_parse_is_invalid() {
    let schedule = descriptor(1);
    let binding =
        PhloScheduleBinding::new(&schedule, PhloGenesisPolicy::LIMITS).expect("the schedule binds");
    let reducer = evaluator();
    let rand =
        || crypto::rust::hash::blake2b512_random::Blake2b512Random::create_from_bytes(b"gate");
    assert!(matches!(
        estimate_term(
            "new x in {",
            HashMap::new(),
            rand(),
            &funding(),
            &binding,
            &reducer,
        ),
        Err(OfferedGateRejection::Invalid(_))
    ));
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the signed caps, the ceilings, the
// funding source, the total exposure, the minimum price and the price are the U256 of the same
// literals, and the total hold is compared with the U256 of the same sum.
/// A real estimate passes the witness check under the bound B: the units of
/// the estimate and of the meter agree, and the hold is B·price + 1.
#[test]
fn a_real_complete_estimate_holds_its_cost_plus_the_fee() {
    let price = 3;
    let schedule = descriptor(price);
    let terms_bytes = schedule
        .encode(PhloGenesisPolicy::LIMITS)
        .expect("the schedule encodes");
    let binding =
        PhloScheduleBinding::new(&schedule, PhloGenesisPolicy::LIMITS).expect("the schedule binds");
    let reducer = evaluator();
    let estimate = estimate_term(
        "new x in { x!(0) | for (@n <- x) { Nil } }",
        HashMap::new(),
        crypto::rust::hash::blake2b512_random::Blake2b512Random::create_from_bytes(b"gate"),
        &funding(),
        &binding,
        &reducer,
    )
    .expect("the estimate runs");
    assert_eq!(estimate.completeness, Completeness::Complete);
    assert!(estimate.bound_phlo > 0);
    let authorities = estimate
        .signatures
        .iter()
        .map(|(lane, signature)| {
            let authority = cost_signature_to_sig(signature).expect("a static lane is a Sig");
            let location = SignatureChannel::from_sig(&authority).par.encode_to_vec();
            (*lane, (authority, location))
        })
        .collect::<BTreeMap<_, _>>();
    let permissions = estimate
        .quantities
        .keys()
        .map(|(lane, class)| {
            let (authority, location) = &authorities[lane];
            PhloResource {
                location,
                class: *class,
                acquisition_terms: &terms_bytes,
                authority,
            }
        })
        .collect::<Vec<_>>();
    let custody = [7u8; 32];
    let policies = vec![PhloSourceConsent {
        custody: &custody,
        hold_cap: U256::from_u64(1_000_000),
        debit_cap: U256::from_u64(1_000_000),
        fee_permitted: true,
        resources: &permissions,
    }
    .wire_policy(
        limits().measured.settlement.matching.execution,
        source_limits(),
    )
    .expect("the source policy encodes")];
    let limit = estimate.bound_phlo + 10;
    let controls = PhloControlsV1 {
        limit,
        price_ceiling: U256::from_u64(price),
        required_owner_ceilings: vec![U256::from_u64(price)],
        permitted_schedules: vec![schedule.clone()],
    };
    let funding_side = GateFunding {
        sources: vec![PhloFundingSource {
            custody: &custody,
            capacity: U256::from_u64(1_000_000),
            exposure_limit: U256::from_u64(1_000_000),
            debit_limit: U256::from_u64(1_000_000),
        }],
        signed: &policies,
        onchain: vec![false],
        fill_order: vec![0],
        total_exposure: U256::from_u64(1_000_000),
        cursors: (0, 0),
    };
    let gate = decide(
        &estimate,
        false,
        &GateTerms {
            controls: &controls,
            minimum_price: U256::ZERO,
            limit,
            price: U256::from_u64(price),
            schedule: &binding,
            selected_terms: &terms_bytes,
        },
        &funding_side,
        limits(),
    )
    .expect("the holds fit");
    assert_eq!(gate.bound_source(), NativeBoundSource::Certificate);
    assert_eq!(gate.resource_bound(), estimate.bound_phlo);
    assert_eq!(
        gate.total_hold(),
        U256::from_u128(u128::from(estimate.bound_phlo) * u128::from(price) + 1)
    );
}

/// `levels` nested `new` terms inside a quoted signature, built from the
/// inside out without recursion.
fn quoted_signature(levels: usize) -> CostSignature {
    let mut inner = Par::default();
    for _ in 0..levels {
        inner = Par::default().with_news(vec![New {
            bind_count: 1,
            p: Some(inner),
            uri: Vec::new(),
            injections: BTreeMap::new(),
            locally_free: Vec::new(),
        }]);
    }
    CostSignature {
        value: Some(CostSignatureValue::Quote(inner)),
    }
}

/// The check converts lane signatures with the conversion of `born_resource`.
/// A shallow quoted signature and a signature nested 1,000 levels deep both
/// convert to the location of their supply channel. The depth stop of the
/// metered sorter left with DR-131.
#[test]
fn a_deep_lane_signature_converts_without_a_depth_stop() {
    let key = [42u8; 32];
    let estimate = |signature: CostSignature| CostEstimate {
        quantities: BTreeMap::from([((key, 0), 1)]),
        bound_phlo: 1,
        signatures: BTreeMap::from([(key, signature)]),
        completeness: Completeness::Complete,
    };
    for levels in [8, 1_000] {
        let mut lane = estimate(quoted_signature(levels));
        let converted = EstimatedResources::new(&lane).map(|resources| {
            resources
                .lanes
                .get(&key)
                .map(|(authority, location)| (authority.clone(), location.clone()))
        });
        let authority =
            cost_signature_to_sig(&lane.signatures[&key]).expect("a lane signature is a Sig");
        assert_eq!(
            converted,
            Ok(Some((
                authority.clone(),
                SignatureChannel::from_sig(&authority).par.encode_to_vec()
            ))),
            "the conversion gives the location of the supply channel at {levels} levels"
        );
        if let Some(CostSignature {
            value: Some(CostSignatureValue::Quote(par)),
        }) = lane.signatures.remove(&key)
        {
            dismantle_term(par);
        }
    }
}

// ── The client lanes (G1-6, DR-124) ────────────────────────────────────────

/// The decision of `case` after the restriction of its estimate to `client`.
fn decide_restricted(
    case: &Case,
    client: &BTreeSet<[u8; 32]>,
) -> Result<OfferedGate, OfferedGateRejection> {
    let onchain = signed_only(case);
    with_instance(case, &onchain, |estimate, terms, funding| {
        let restricted = estimate
            .clone()
            .retain_client_lanes(client, terms.schedule.descriptor())
            .map_err(analysis_rejection)?;
        decide(&restricted, false, terms, funding, limits())
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// When every lane is a client lane, the restriction changes no decision.
    #[test]
    fn client_lanes_keep_every_decision(case in arb_case(3)) {
        let lanes = (0..LANES)
            .map(|tag| lane(tag as u8 + 1).key)
            .collect::<BTreeSet<_>>();
        prop_assert_eq!(
            decide_restricted(&case, &lanes),
            decide_case(&case, &signed_only(&case))
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total hold is compared with the
    // U256 of the same sum.
    /// A lane outside the client lanes leaves the holds. B counts the client
    /// lane only. With a counted foreign lane, an accepted offer holds its
    /// signed limit under `SignedLimit`, and a complete estimate becomes
    /// incomplete with the reason `ForeignLane`.
    #[test]
    fn a_foreign_lane_leaves_the_holds(case in arb_case(3)) {
        let client = BTreeSet::from([lane(1).key]);
        let foreign = case.counts.iter().any(|(lane, _, _)| *lane == 1);
        let client_bound = case
            .counts
            .iter()
            .filter(|(lane, _, _)| *lane == 0)
            .map(|(_, _, count)| *count)
            .sum::<u64>();
        if let Ok(gate) = decide_restricted(&case, &client) {
            prop_assert_eq!(gate.estimate_phlo(), client_bound);
            if foreign {
                prop_assert_eq!(gate.bound_source(), NativeBoundSource::SignedLimit);
                prop_assert_eq!(
                    gate.total_hold(),
                    U256::from_u128(u128::from(case.limit()) * u128::from(case.price) + 1)
                );
                if case.complete {
                    prop_assert_eq!(
                        gate.kind(),
                        &OfferedEstimateKind::Incomplete(IncompleteReason::ForeignLane)
                    );
                }
            }
        }
    }
}

/// The client lanes are the deploy lane and the lanes of the located sources.
#[test]
fn the_client_lanes_are_the_deploy_lane_and_the_located_sources() {
    let lanes = client_lane_set([1; 32], vec![[2; 32], [1; 32], [3; 32]]);
    assert_eq!(lanes, BTreeSet::from([[1; 32], [2; 32], [3; 32]]));
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total hold is compared with the U256
// of the same sum.
/// The loophole control of DR-124. A source that permits only some classes of
/// a client lane does not make that lane foreign: the class without an
/// eligible source still rejects the offer before execution. Only a lane that
/// no source is located at or permits leaves the holds (G1-6 fix).
#[test]
fn restricting_class_permissions_does_not_exclude_a_client_lane() {
    let case = Case {
        price: 2,
        counts: vec![(0, 0, 1), (1, 1, 1)],
        extra: 3,
        complete: true,
        sources: vec![SourceCase {
            capacity: 40,
            hold_cap: 40,
            debit_cap: 40,
            fee: true,
            permits: vec![true, false],
        }],
        custody: vec![1],
        total_exposure: 40,
        cursors: (0, 0),
    };
    assert_eq!(
        decide_restricted(&case, &BTreeSet::from([lane(1).key, lane(2).key])),
        Err(OfferedGateRejection::InsufficientPhlogiston(
            InsufficientCause::NoPlacement
        ))
    );
    let gate = decide_restricted(&case, &BTreeSet::from([lane(1).key]))
        .expect("the foreign lane leaves the holds");
    assert_eq!(
        gate.kind(),
        &OfferedEstimateKind::Incomplete(IncompleteReason::ForeignLane)
    );
    assert_eq!(gate.estimate_phlo(), 1);
    assert_eq!(gate.bound_source(), NativeBoundSource::SignedLimit);
    assert_eq!(
        gate.total_hold(),
        U256::from_u128(u128::from(case.limit()) * 2 + 1)
    );
}

// ── The lanes that the sources permit (G1-6 fix, DR-124) ───────────────────

/// The lanes that the signed permissions of `case` name, for any class.
fn permitted_of(case: &Case) -> BTreeSet<[u8; 32]> {
    case.sources
        .iter()
        .flat_map(|source| {
            case.counts
                .iter()
                .zip(&source.permits)
                .filter(|(_, permitted)| **permitted)
                .map(|((lane_index, _, _), _)| lane(*lane_index as u8 + 1).key)
        })
        .collect()
}

/// The client lanes of `case`, as the check computes them. Lane 0 stands
/// for the deploy lane, and the other client lanes come from the signed
/// permissions of the sources (`permitted_lanes`).
fn client_of(case: &Case) -> BTreeSet<[u8; 32]> {
    with_instance(case, &signed_only(case), |_, _, funding| {
        let permitted = permitted_lanes(funding.signed).expect("the permitted lanes");
        client_lane_set(lane(1).key, permitted)
    })
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total hold of the summary is a U256
// (it was a u128).
/// The parts of a decision that a narrowing of permissions must keep.
fn summary(gate: &OfferedGate) -> (OfferedEstimateKind, u64, u64, NativeBoundSource, U256) {
    (
        gate.kind().clone(),
        gate.estimate_phlo(),
        gate.resource_bound(),
        gate.bound_source(),
        gate.total_hold(),
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The permitted lanes are the lanes of the signed permissions, with one
    /// lane for each permission.
    #[test]
    fn the_permitted_lanes_are_the_lanes_of_the_permissions(case in arb_case(3)) {
        let permissions = case
            .sources
            .iter()
            .map(|source| source.permits.iter().filter(|permitted| **permitted).count())
            .sum::<usize>();
        let expected = permitted_of(&case);
        with_instance(&case, &signed_only(&case), |_, _, funding| {
            let lanes = permitted_lanes(funding.signed).expect("the permitted lanes");
            prop_assert_eq!(lanes.len(), permissions);
            prop_assert_eq!(lanes.iter().copied().collect::<BTreeSet<_>>(), expected.clone());
            Ok(())
        })?;
    }

    /// Fewer permitted classes never lower the decision. Each lane keeps one
    /// permission, so the client lanes stay the same. The narrowed offer is
    /// then rejected, or it reaches the same kind, estimate, bound and total
    /// hold as the offer before the narrowing (the loophole control of DR-124).
    #[test]
    fn fewer_permitted_classes_reject_or_keep_the_decision(
        case in arb_case(3),
        mask in prop::collection::vec(any::<bool>(), 0..16),
    ) {
        let mut narrowed = case.clone();
        let mut flag = 0;
        for source in &mut narrowed.sources {
            for permitted in &mut source.permits {
                if mask.get(flag).copied().unwrap_or(false) {
                    *permitted = false;
                }
                flag += 1;
            }
        }
        for (index, (lane_index, _, _)) in case.counts.iter().enumerate() {
            let lane_permits = |sources: &[SourceCase]| {
                sources.iter().any(|source| {
                    case.counts
                        .iter()
                        .zip(&source.permits)
                        .any(|((other, _, _), permitted)| other == lane_index && *permitted)
                })
            };
            if lane_permits(&case.sources) && !lane_permits(&narrowed.sources) {
                if let Some(source) = case
                    .sources
                    .iter()
                    .position(|source| source.permits[index])
                {
                    narrowed.sources[source].permits[index] = true;
                }
            }
        }
        let client = client_of(&case);
        prop_assert_eq!(&client_of(&narrowed), &client);
        match (
            decide_restricted(&narrowed, &client),
            decide_restricted(&case, &client),
        ) {
            (Err(_), _) => {}
            (Ok(narrow), Ok(wide)) => prop_assert_eq!(summary(&narrow), summary(&wide)),
            (Ok(narrow), Err(rejection)) => prop_assert!(
                false,
                "a narrowing accepted a rejected offer: {:?} after {:?}",
                narrow,
                rejection
            ),
        }
    }

    /// When every counted lane is the deploy lane or a permitted lane, the
    /// restriction to the client lanes changes no decision. A permitted lane
    /// keeps its exact holds.
    #[test]
    fn permitted_lanes_keep_every_decision(case in arb_case(3)) {
        let mut sponsored = case.clone();
        for (index, (lane_index, _, _)) in case.counts.iter().enumerate() {
            if *lane_index != 0 && !permitted_of(&sponsored).contains(&lane(*lane_index as u8 + 1).key) {
                sponsored.sources[0].permits[index] = true;
            }
        }
        let client = client_of(&sponsored);
        prop_assert!(sponsored
            .counts
            .iter()
            .all(|(lane_index, _, _)| client.contains(&lane(*lane_index as u8 + 1).key)));
        prop_assert_eq!(
            decide_restricted(&sponsored, &client),
            decide_case(&sponsored, &signed_only(&sponsored))
        );
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the holds are compared with the U256 of
// the same sums.
/// The case of the 64-source test. Two sources each permit one class of a
/// lane at whose purse no source is located. The lane is a client lane, the
/// estimate stays complete, and each class lands on the source that permits
/// it. The fee lands on the fee source.
#[test]
fn a_lane_that_sources_permit_is_a_client_lane_with_exact_holds() {
    let source = |fee: bool, permits: Vec<bool>| SourceCase {
        capacity: 40,
        hold_cap: 40,
        debit_cap: 40,
        fee,
        permits,
    };
    let case = Case {
        price: 2,
        counts: vec![(1, 0, 2), (1, 1, 3)],
        extra: 3,
        complete: true,
        sources: vec![
            source(true, vec![true, false]),
            source(false, vec![false, true]),
        ],
        custody: vec![1, 2],
        total_exposure: 40,
        cursors: (0, 0),
    };
    let client = client_of(&case);
    assert_eq!(client, BTreeSet::from([lane(1).key, lane(2).key]));
    let gate = decide_restricted(&case, &client).expect("the permitted lane is held");
    assert_eq!(gate.kind(), &OfferedEstimateKind::Complete);
    assert_eq!(gate.bound_source(), NativeBoundSource::Certificate);
    assert_eq!(gate.estimate_phlo(), 5);
    assert_eq!(gate.resource_bound(), 5);
    assert_eq!(
        gate.holds().to_vec(),
        vec![
            ([1u8; 32], U256::from_u64(2 * 2 + 1)),
            ([2u8; 32], U256::from_u64(3 * 2))
        ],
        "each class lands on the source that permits it, and the fee on the fee source"
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the total hold is compared with the U256
// of the same sum.
/// The loophole control for a permitted lane. A source permits one of the two
/// classes with demand of a lane at whose purse no source is located. The
/// lane stays a client lane, so the class without a permission rejects the
/// offer before execution. Only a lane with no permission at all is foreign,
/// and the offer then holds its signed limit.
#[test]
fn a_permitted_lane_without_a_permission_for_a_class_with_demand_rejects() {
    let case = Case {
        price: 2,
        counts: vec![(1, 0, 2), (1, 1, 3)],
        extra: 3,
        complete: true,
        sources: vec![SourceCase {
            capacity: 40,
            hold_cap: 40,
            debit_cap: 40,
            fee: true,
            permits: vec![true, false],
        }],
        custody: vec![1],
        total_exposure: 40,
        cursors: (0, 0),
    };
    let client = client_of(&case);
    assert!(client.contains(&lane(2).key));
    assert_eq!(
        decide_restricted(&case, &client),
        Err(OfferedGateRejection::InsufficientPhlogiston(
            InsufficientCause::NoPlacement
        ))
    );
    let mut unpermitted = case.clone();
    unpermitted.sources[0].permits = vec![false, false];
    let client = client_of(&unpermitted);
    assert_eq!(client, BTreeSet::from([lane(1).key]));
    let gate = decide_restricted(&unpermitted, &client).expect("the foreign lane leaves the holds");
    assert_eq!(
        gate.kind(),
        &OfferedEstimateKind::Incomplete(IncompleteReason::ForeignLane)
    );
    assert_eq!(gate.bound_source(), NativeBoundSource::SignedLimit);
    assert_eq!(
        gate.total_hold(),
        U256::from_u128(u128::from(unpermitted.limit()) * 2 + 1)
    );
}

// ── The held-capacity guard (G1-7, DR-65 item 5) ──────────────────────────

/// A purse key from a small tag.
fn purse(tag: u8) -> [u8; 32] { [tag; 32] }

/// Maps over four purses, with small amounts and amounts near the top of
/// `u128`, so that both the inequality and the overflow of the sum occur.
/// (DR-138 item 22 corrected this text: the amounts are U256 token amounts, so
/// the large ones sit just below 2^256, where the sum still overflows.)
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amounts are U256 token amounts, and
// the large ones are 2^256-1 minus 0 to 20 (they were u128::MAX minus 0 to 20). It was:
// fn arb_purse_map() -> impl Strategy<Value = BTreeMap<[u8; 32], u128>> {
//     prop::collection::btree_map(
//         (0u8..4).prop_map(purse),
//         prop_oneof![0u128..=20, (u128::MAX - 20)..=u128::MAX],
//         0..=4,
//     )
// }
fn arb_purse_map() -> impl Strategy<Value = BTreeMap<[u8; 32], U256>> {
    prop::collection::btree_map(
        (0u8..4).prop_map(purse),
        prop_oneof![
            (0u128..=20).prop_map(U256::from_u128),
            (0u128..=20).prop_map(|below| U256::MAX
                .checked_sub(U256::from_u128(below))
                .expect("2^256-1 exceeds 20")),
        ],
        0..=4,
    )
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the maps hold U256 amounts (they held
// u128 amounts), and a missing entry is the U256 zero.
/// The pointwise statement of the guard (design §8.3): the purses of the
/// debits and the later holds where balance_after(p) < debit(p) + later(p),
/// in ascending order. A sum that overflows fails its purse.
fn pointwise_failures(
    balances: &BTreeMap<[u8; 32], U256>,
    debits: &BTreeMap<[u8; 32], U256>,
    later: &BTreeMap<[u8; 32], U256>,
) -> Vec<[u8; 32]> {
    debits
        .keys()
        .chain(later.keys())
        .copied()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|purse| {
            let required = debits
                .get(purse)
                .copied()
                .unwrap_or(U256::ZERO)
                .checked_add(later.get(purse).copied().unwrap_or(U256::ZERO));
            let balance = balances.get(purse).copied().unwrap_or(U256::ZERO);
            !matches!(required, Some(required) if required <= balance)
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The guard equals the pointwise inequality over every purse of the
    /// debits and the later holds, and it lists exactly the failing purses.
    #[test]
    fn the_guard_equals_the_pointwise_inequality(
        balances in arb_purse_map(),
        debits in arb_purse_map(),
        later in arb_purse_map(),
    ) {
        let failing = pointwise_failures(&balances, &debits, &later);
        let expected = match failing.is_empty() {
            true => Ok(()),
            false => Err(failing),
        };
        prop_assert_eq!(held_capacity_guard(&balances, &debits, &later), expected);
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a missing balance is the U256 zero
    // (it was 0).
    /// With no later holds, as with one offer per block, the guard is the
    /// condition under which SystemVault reserves each debit:
    /// balance_after(p) ≥ debit(p) for every debited purse.
    #[test]
    fn with_no_later_holds_the_guard_is_the_vault_condition(
        balances in arb_purse_map(),
        debits in arb_purse_map(),
    ) {
        let vault = debits
            .iter()
            .all(|(purse, debit)| *debit <= balances.get(purse).copied().unwrap_or(U256::ZERO));
        prop_assert_eq!(
            held_capacity_guard(&balances, &debits, &BTreeMap::new()).is_ok(),
            vault
        );
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the realized case places no
    // remainder, the U256 zero (it was 0), and the guard reads the U256 capacities and known holds
    // directly (it read their u128).
    /// The rollback charge fits the restored balance when realized use is at
    /// most the estimate. With one offer per block the restored balance is
    /// the balance at R0. The check placed the hold of the estimate there,
    /// and the realized obligations, which a user failure charges in full,
    /// are placed within the same capacities. So the guard over the restored
    /// balances holds for the rollback debits.
    #[test]
    fn the_rollback_charge_fits_the_restored_balance(
        case in arb_case(3),
        realized in prop::collection::vec(0u64..=3, 3),
    ) {
        let case = Case { complete: true, ..case };
        let onchain = signed_only(&case);
        if decide_case(&case, &onchain).is_ok() {
            let kept = case
                .counts
                .iter()
                .zip(&realized)
                .map(|((_, _, count), used)| (*count).min(*used) > 0)
                .collect::<Vec<_>>();
            let realized_counts = case
                .counts
                .iter()
                .zip(&realized)
                .map(|((lane, class, count), used)| (*lane, *class, (*count).min(*used)))
                .filter(|(_, _, used)| *used > 0)
                .collect::<Vec<_>>();
            let realized_case = Case {
                counts: realized_counts,
                sources: case
                    .sources
                    .iter()
                    .map(|source| SourceCase {
                        permits: source
                            .permits
                            .iter()
                            .zip(&kept)
                            .filter(|(_, kept)| **kept)
                            .map(|(permitted, _)| *permitted)
                            .collect(),
                        ..source.clone()
                    })
                    .collect(),
                ..case.clone()
            };
            let realized_case = Case {
                extra: case.limit() - realized_case.bound(),
                ..realized_case
            };
            let fitted = with_instance(&realized_case, &onchain, |estimate, terms, funding| {
                let placed =
                    with_estimated_obligations(estimate, terms, estimate.bound_phlo, limits(), |obligations| {
                        let eligible = eligibility(obligations, funding, limits())?;
                        place_holds(
                            obligations,
                            &funding.sources,
                            &eligible,
                            &funding.onchain,
                            funding.total_exposure,
                            funding.cursors,
                            U256::ZERO,
                            &funding.fill_order,
                            limits().policy,
                        )
                    })?;
                let mut balances = BTreeMap::new();
                let mut debits = BTreeMap::new();
                for (position, source) in funding.sources.iter().enumerate() {
                    let custody: [u8; 32] = source
                        .custody
                        .try_into()
                        .expect("the case custodies have 32 bytes");
                    balances.insert(custody, source.capacity);
                    debits.insert(custody, placed.known[position]);
                }
                Ok::<_, OfferedGateRejection>(held_capacity_guard(&balances, &debits, &BTreeMap::new()))
            });
            prop_assert!(matches!(fitted, Ok(Ok(()))), "{:?}", fitted);
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances, the debits and the later
// holds are the U256 of the same literals.
/// The example of design §8.3 with two members. A purse of 1,000,000 carries
/// the holds 500,001 and 390,001. The code of member 1 pays 600,000 out of
/// the purse, and its charge is 20,000. SystemVault alone would reserve the
/// debit, but the guard fails, because 400,000 − 20,000 < 390,001. Without
/// member 2 the guard holds.
#[test]
fn the_guard_keeps_a_later_hold_that_the_vault_condition_loses() {
    let balances = BTreeMap::from([(purse(1), U256::from_u64(400_000))]);
    let debits = BTreeMap::from([(purse(1), U256::from_u64(20_000))]);
    let later = BTreeMap::from([(purse(1), U256::from_u64(390_001))]);
    assert_eq!(
        held_capacity_guard(&balances, &debits, &later),
        Err(vec![purse(1)])
    );
    assert_eq!(
        held_capacity_guard(&balances, &debits, &BTreeMap::new()),
        Ok(())
    );
    assert_eq!(
        held_capacity_guard(
            &BTreeMap::new(),
            &BTreeMap::from([(purse(2), U256::ZERO)]),
            &BTreeMap::new()
        ),
        Ok(()),
        "a zero debit needs no balance"
    );
}

// ── Feasibility with later holds (DR-134, design §8.4 and §12) ─────────────

/// The later hold of each source of `case`: the generated amount, but at most
/// the room that the hold of the member leaves at R0. The group check of
/// DR-65 item 4 admits exactly such holds, because the holds of the group on
/// a purse fit its supply.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the gate hold is a U256, so the room is
// its U256 monus from the capacity, and the later hold is the largest small amount of the test, up
// to the capacity, that is at most `raw` and fits the room: the u64 of `min(raw, room)`, found by
// comparison and never narrowed (it was the u128 `min(raw, room)`). It was:
// fn later_holds_within_the_room(
//     case: &Case,
//     gate: &OfferedGate,
//     raw: &[u128],
// ) -> BTreeMap<[u8; 32], u128> {
//     case.custody
//         .iter()
//         .zip(&case.sources)
//         .zip(raw)
//         .map(|((tag, source), raw)| {
//             let custody = [*tag; 32];
//             let hold = gate
//                 .holds()
//                 .iter()
//                 .find(|(held, _)| *held == custody)
//                 .map_or(0, |(_, hold)| *hold);
//             let room = u128::from(source.capacity).saturating_sub(hold);
//             (custody, (*raw).min(room))
//         })
//         .collect()
// }
fn later_holds_within_the_room(
    case: &Case,
    gate: &OfferedGate,
    raw: &[u128],
) -> BTreeMap<[u8; 32], u64> {
    case.custody
        .iter()
        .zip(&case.sources)
        .zip(raw)
        .map(|((tag, source), raw)| {
            let custody = [*tag; 32];
            let hold = gate
                .holds()
                .iter()
                .find(|(held, _)| *held == custody)
                .map_or(U256::ZERO, |(_, hold)| *hold);
            let room = U256::from_u64(source.capacity).monus(hold);
            let later = (0..=source.capacity)
                .rev()
                .find(|later| u128::from(*later) <= *raw && U256::from_u64(*later) <= room)
                .expect("a zero later hold fits any room");
            (custody, later)
        })
        .collect()
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the later holds are small u64 amounts of
// the test (they were u128), so the capped capacity of a source is their checked difference, and
// the case checks that `capped_capacity` gives the U256 of that difference (the case took the
// result of `capped_capacity`, which is now a U256).
/// The realized case of `case`: each count lowered to its realized use, the
/// permissions of the dropped counts removed, and the capacity of each source
/// capped by its later hold.
fn realized_under_later_holds(
    case: &Case,
    realized: &[u64],
    later: &BTreeMap<[u8; 32], u64>,
) -> Case {
    let kept = case
        .counts
        .iter()
        .zip(realized)
        .map(|((_, _, count), used)| (*count).min(*used) > 0)
        .collect::<Vec<_>>();
    let counts = case
        .counts
        .iter()
        .zip(realized)
        .map(|((lane, class, count), used)| (*lane, *class, (*count).min(*used)))
        .filter(|(_, _, used)| *used > 0)
        .collect::<Vec<_>>();
    let sources = case
        .sources
        .iter()
        .zip(&case.custody)
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the capped capacity is the
        // checked difference of the small amounts, checked against `capped_capacity`. It was:
        // .map(|(source, tag)| SourceCase {
        //     capacity: capped_capacity(
        //         source.capacity,
        //         later.get(&[*tag; 32]).copied().unwrap_or(0),
        //     ),
        //     permits: source
        //         .permits
        //         .iter()
        //         .zip(&kept)
        //         .filter(|(_, kept)| **kept)
        //         .map(|(permitted, _)| *permitted)
        //         .collect(),
        //     ..source.clone()
        // })
        .map(|(source, tag)| {
            let later = later.get(&[*tag; 32]).copied().unwrap_or(0);
            let capacity = source
                .capacity
                .checked_sub(later)
                .expect("a later hold within the room fits the capacity");
            assert_eq!(
                capped_capacity(U256::from_u64(source.capacity), U256::from_u64(later)),
                U256::from_u64(capacity),
                "the capped capacity is the capacity minus the later hold"
            );
            SourceCase {
                capacity,
                permits: source
                    .permits
                    .iter()
                    .zip(&kept)
                    .filter(|(_, kept)| **kept)
                    .map(|(permitted, _)| *permitted)
                    .collect(),
                ..source.clone()
            }
        })
        .collect();
    let realized_case = Case {
        counts,
        sources,
        ..case.clone()
    };
    Case {
        extra: case.limit() - realized_case.bound(),
        ..realized_case
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the realized case places no
    // remainder, the U256 zero (it was 0); the guard reads the U256 of the capacities, the U256
    // known holds, and the U256 of the small later holds (it read their u128).
    /// Feasibility with later holds (design §8.4 and §12): when the group of
    /// the member fits at R0, realized use is at most the estimate and
    /// balances do not change, the selection after execution succeeds with
    /// capacity equal to the balance minus the later holds. The guard over
    /// the unchanged balances then holds for the placed debits, so the later
    /// holds stay covered.
    #[test]
    fn realized_use_within_the_estimate_settles_under_later_holds(
        case in arb_case(3),
        realized in prop::collection::vec(0u64..=3, 3),
        raw_later in prop::collection::vec(0u128..=12, 3),
    ) {
        let case = Case { complete: true, ..case };
        let onchain = signed_only(&case);
        if let Ok(gate) = decide_case(&case, &onchain) {
            let later = later_holds_within_the_room(&case, &gate, &raw_later);
            let realized_case = realized_under_later_holds(&case, &realized, &later);
            let settled = with_instance(&realized_case, &onchain, |estimate, terms, funding| {
                let placed =
                    with_estimated_obligations(estimate, terms, estimate.bound_phlo, limits(), |obligations| {
                        let eligible = eligibility(obligations, funding, limits())?;
                        place_holds(
                            obligations,
                            &funding.sources,
                            &eligible,
                            &funding.onchain,
                            funding.total_exposure,
                            funding.cursors,
                            U256::ZERO,
                            &funding.fill_order,
                            limits().policy,
                        )
                    })?;
                let mut balances = BTreeMap::new();
                let mut debits = BTreeMap::new();
                for (position, (source, tag)) in case.sources.iter().zip(&case.custody).enumerate() {
                    balances.insert([*tag; 32], U256::from_u64(source.capacity));
                    debits.insert([*tag; 32], placed.known[position]);
                }
                let later_holds = later
                    .iter()
                    .map(|(custody, hold)| (*custody, U256::from_u64(*hold)))
                    .collect::<BTreeMap<_, _>>();
                Ok::<_, OfferedGateRejection>(held_capacity_guard(&balances, &debits, &later_holds))
            });
            prop_assert!(matches!(settled, Ok(Ok(()))), "{:?}", settled);
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the gate hold is a U256 and the later
// hold a small u64, so the tight capacity is the checked U256 sum of the two (it was their u128
// sum).
/// The generated instances of the property above reach accepted members
/// whose later holds take all the room on a source, so the capped capacity
/// equals the hold of the member there, and the property is not vacuous.
#[test]
fn generated_later_holds_reach_a_tight_capacity() {
    let mut runner = TestRunner::deterministic();
    let strategy = (arb_case(3), prop::collection::vec(0u128..=12, 3));
    let (mut accepted, mut held, mut tight) = (0, 0, 0);
    for _ in 0..256 {
        let (case, raw_later) = strategy
            .new_tree(&mut runner)
            .expect("a generated case")
            .current();
        let case = Case {
            complete: true,
            ..case
        };
        if let Ok(gate) = decide_case(&case, &signed_only(&case)) {
            accepted += 1;
            let later = later_holds_within_the_room(&case, &gate, &raw_later);
            if later.values().any(|hold| *hold > 0) {
                held += 1;
            }
            let reaches_the_room = case.custody.iter().zip(&case.sources).any(|(tag, source)| {
                let custody = [*tag; 32];
                let hold = gate
                    .holds()
                    .iter()
                    .find(|(held, _)| *held == custody)
                    .map_or(U256::ZERO, |(_, hold)| *hold);
                let later_hold = later.get(&custody).copied().unwrap_or(0);
                !hold.is_zero()
                    && later_hold > 0
                    && hold.checked_add(U256::from_u64(later_hold))
                        == Some(U256::from_u64(source.capacity))
            });
            if reaches_the_room {
                tight += 1;
            }
        }
    }
    eprintln!("later holds: accepted {accepted}, with a later hold {held}, tight {tight}");
    assert!(accepted >= 48, "{accepted} accepted");
    assert!(held >= 32, "{held} accepted with a later hold");
    assert!(tight >= 16, "{tight} accepted with a tight capacity");
}
