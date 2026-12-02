// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the admission
// arithmetic of the evidence limits (lane K model 6.1).
use std::collections::{BTreeMap, BTreeSet};

use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{Expr, Par};
use proptest::prelude::*;
use rspace_plus_plus::rspace::trace::event::{Consume, Produce, COMM};

use super::*;
use crate::rust::interpreter::accounting::native_runtime::{
    NativeCommSource, NativeConsumeSource, NativeProduceSource,
};

fn channel(id: i64) -> Par {
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::GInt(id)),
    }])
}

fn produce(seed: u8) -> NativeProduceSource {
    NativeProduceSource {
        channel: [seed; 32],
        hash: [seed.wrapping_add(1); 32],
        // Changed by the ca-canary merge of 2026-11-30 (gate G2, clippy::manual_is_multiple_of):
        // the parity test uses `is_multiple_of`. It was:
        // persistent: seed % 2 == 0,
        persistent: seed.is_multiple_of(2),
    }
}

fn source(channels: usize, produces: usize, peeks: usize, repetitions: usize) -> NativeCommSource {
    let mut consume_channels = Vec::with_capacity(channels);
    consume_channels.extend((0..channels).map(|index| [index as u8; 32]));
    let mut produced = Vec::with_capacity(produces);
    produced.extend((0..produces).map(|index| produce(index as u8)));
    let mut peeked = Vec::with_capacity(peeks);
    peeked.extend((0..peeks).map(|index| index as i32));
    let mut repeated = Vec::with_capacity(repetitions);
    repeated.extend((0..repetitions).map(|index| (produce(index as u8), 2)));
    NativeCommSource {
        consume: NativeConsumeSource {
            channels: consume_channels.into(),
            hash: [7; 32],
            persistent: false,
        },
        produces: produced.into(),
        peeks: peeked.into(),
        repetitions: repeated.into(),
    }
}

fn within(cost: &EvidenceUse, bound: &EvidenceUse) -> bool { cost.fits(bound) }

proptest! {
    /// Design section 5 and revision 1 (N2; lane K 6.1, Rocq `comm_source_bound_ge_candidate` and
    /// TLA+ `BoundCoversCandidate`): the actual evidence a(s) of every candidate of a row with at
    /// most k binds is within B(k), over the counts of channels, produces, peeks and repetitions.
    #[test]
    fn comm_source_bound_covers_every_candidate(
        binds in 0usize..64,
        channels in 0usize..64,
        produces in 0usize..64,
        peeks in 0usize..64,
        repetitions in 0usize..64,
    ) {
        let candidate = source(
            channels.min(binds),
            produces.min(binds),
            peeks.min(binds),
            repetitions.min(binds),
        );
        prop_assert!(within(&comm_source_use(&candidate), &comm_source_bound(binds)));
    }

    /// Revision 1 (lane K 6.1, TLA+ `MarginOnlyDifference` and Rocq `margin_only_difference`): a
    /// test at the bound refuses whenever a test at the actual cost refuses, so the bound refuses
    /// only at the margin between the two.
    #[test]
    fn bound_refuses_only_at_the_margin(
        binds in 0usize..32,
        channels in 0usize..32,
        used_bytes in 0u64..4096,
        room in 0u64..8192,
    ) {
        let candidate = comm_source_use(&source(channels.min(binds), 0, 0, 0));
        let used = EvidenceUse { operation_bytes: used_bytes, ..EvidenceUse::default() };
        let limits = EvidenceUse { operation_bytes: room, ..EvidenceUse::UNBOUNDED };
        if used.admits(&comm_source_bound(binds), &limits) {
            prop_assert!(used.admits(&candidate, &limits));
        }
    }

    /// Revision 1 (N2; lane K 6.1, TLA+ `BoundCoversCandidate`): the COMM of a join whose binds
    /// repeat a channel has one consume channel and one produce for each bind, so its captured
    /// source is within B(k) for the bind count k of the consume, with any peeks and repetitions.
    #[test]
    fn comm_source_bound_covers_joins_that_repeat_a_channel(
        letters in proptest::collection::vec(0i64..2, 1..8),
        peeks in any::<u8>(),
        repeats in any::<u8>(),
    ) {
        let mut join = Vec::with_capacity(letters.len());
        join.extend(letters.iter().map(|letter| channel(*letter)));
        let mut produces = Vec::with_capacity(join.len());
        produces.extend(join.iter().enumerate().map(|(bind, on)| {
            Produce::create(on, &u64::try_from(bind).expect("a small bind"), false)
        }));
        let mut peeked = BTreeSet::new();
        peeked.extend((0..join.len()).filter(|bind| peeks >> bind & 1 == 1).map(|bind| {
            i32::try_from(bind).expect("a small bind")
        }));
        let mut repeated = BTreeMap::new();
        repeated.extend(produces.iter().enumerate().filter(|(bind, _)| repeats >> bind & 1 == 1).map(
            |(_, produce)| (produce.clone(), 2),
        ));
        let comm = COMM {
            consume: Consume::create(&join, &vec![0u8; join.len()], &7u8, false),
            produces,
            peeks: peeked,
            times_repeated: repeated,
        };
        let captured = NativeCommSource::capture(&comm).expect("the COMM source captures");
        prop_assert!(within(&comm_source_use(&captured), &comm_source_bound(join.len())));
    }
}

#[test]
fn the_bound_is_exact_for_a_full_candidate() {
    for binds in [0usize, 1, 2, 7, 64] {
        assert_eq!(
            comm_source_use(&source(binds, binds, binds, binds)),
            comm_source_bound(binds)
        );
    }
    assert_eq!(comm_source_bound(0).operation_bytes, 73);
    assert_eq!(comm_source_bound(1).operation_bytes, 73 + 218);
    assert_eq!(comm_source_bound(1).sources, 5);
}

#[test]
fn admission_is_tested_in_every_component() {
    let limits = EvidenceUse {
        rows: 2,
        purse_bytes: 10,
        ..EvidenceUse::UNBOUNDED
    };
    let used = EvidenceUse {
        rows: 1,
        purse_bytes: 9,
        ..EvidenceUse::default()
    };
    assert!(used.admits(
        &EvidenceUse {
            rows: 1,
            ..EvidenceUse::default()
        },
        &limits
    ));
    assert!(!used.admits(
        &EvidenceUse {
            rows: 2,
            ..EvidenceUse::default()
        },
        &limits
    ));
    assert!(used.admits(
        &EvidenceUse {
            purse_bytes: 1,
            ..EvidenceUse::default()
        },
        &limits
    ));
    assert!(!used.admits(
        &EvidenceUse {
            purse_bytes: 2,
            ..EvidenceUse::default()
        },
        &limits
    ));
    let full = EvidenceUse {
        log_bytes: u64::MAX,
        ..EvidenceUse::default()
    };
    assert!(!full.admits(
        &EvidenceUse {
            log_bytes: 1,
            ..EvidenceUse::default()
        },
        &EvidenceUse::UNBOUNDED
    ));
    assert_eq!(REFUSAL_OVERHEAD_BOUND.operation_bytes, 8);
}

// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, round 3
// arbitration F1): the potential parts of an attempt.
fn no_purse(
    _: &models::rhoapi::CostSignature,
) -> Option<crate::rust::interpreter::accounting::owner_funding::OwnerPurseSet> {
    None
}

/// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, F1):
/// the potential parts of an attempt count every region and the encoded authority bytes of each
/// row (`region_demands_filtered`), and bind each client region once with its binding bytes
/// (`locate_purses`). An owner region binds no purse (casper `keeps_client_region`); without an
/// owner binding every region is a client region. A region out of canonical order, or with an
/// identity that is not 32 bytes, does not fit.
#[test]
fn potential_parts_bind_each_client_region_once() {
    use crate::rust::interpreter::accounting::authority::{
        self, sig_to_cost_signature, AuthorityByteEventKind,
    };
    use crate::rust::interpreter::accounting::owner_funding::OwnerTable;
    use crate::rust::interpreter::accounting::Sig;

    let client = Sig::Ground(vec![0xc1; 33]);
    let owner = Sig::Ground(vec![0x0e; 33]);
    let region = |seal: &Sig, index: u32| {
        authority::cost_region(
            &sig_to_cost_signature(seal).expect("a canonical seal"),
            b"potential parts",
            index,
        )
        .expect("a region")
    };
    let mut regions = vec![region(&client, 0), region(&owner, 1), region(&Sig::Unit, 2)];
    regions.sort_by(|left, right| left.instance_id.cmp(&right.instance_id));
    let observation = ByteObservation {
        event_id: [7; 32],
        kind: AuthorityByteEventKind::Comm,
        authority: models::rhoapi::CostAuthority { regions },
        measurement: None,
        legacy_amount: None,
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
        data_only: Vec::new(),
    };
    let binding = OwnerFundingBinding::new(
        BTreeSet::from([client.lane_hash()]),
        no_purse,
        OwnerTable::empty(0),
    );
    let binding_bytes = |seal: &Sig| {
        let signature = sig_to_cost_signature(seal).expect("a canonical seal");
        widen(NativePhloPurseLimits::binding_bytes(&signature).expect("a supported seal"))
    };
    let row = EvidenceUse {
        regions: 3,
        authority_bytes: widen(observation.authority.encoded_len()),
        ..EvidenceUse::default()
    };
    let mut bindings = RegionBindings::default();
    let first = potential_use(&observation, Some(&binding), &bindings).expect("canonical regions");
    assert_eq!(first.cost, EvidenceUse {
        purse_bindings: 2,
        purse_bytes: binding_bytes(&client) + binding_bytes(&Sig::Unit),
        ..row
    });
    bindings.grant(first);
    let again = potential_use(&observation, Some(&binding), &bindings).expect("canonical regions");
    assert_eq!(again.cost, row);
    bindings.grant(again);
    let unowned =
        potential_use(&observation, None, &RegionBindings::default()).expect("canonical regions");
    assert_eq!(unowned.cost, EvidenceUse {
        purse_bindings: 3,
        purse_bytes: binding_bytes(&client) + binding_bytes(&owner) + binding_bytes(&Sig::Unit),
        ..row
    });
    let mut reversed = observation.clone();
    reversed.authority.regions.reverse();
    assert!(potential_use(&reversed, None, &RegionBindings::default()).is_none());
    let mut short = observation.clone();
    short.authority.regions[0].instance_id.pop();
    assert!(potential_use(&short, None, &RegionBindings::default()).is_none());
}
