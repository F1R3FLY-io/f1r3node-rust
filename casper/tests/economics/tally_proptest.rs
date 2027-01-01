use std::collections::HashSet;

use casper::rust::economics::claims::tally;
use casper::rust::safety::clique_oracle::FtThreshold;
use models::rust::casper::protocol::casper_message::{Bond, ClaimOutcome};
use models::rust::validator::Validator;
use proptest::prelude::*;

fn validator(index: usize) -> Validator { Validator::from(vec![index as u8; 33]) }

#[derive(Clone, Copy, Debug)]
struct Member {
    stake: u64,
    vote: Option<bool>,
    slashed: bool,
    seated: bool,
}

/// An electorate whose members each hold a vote or none, may be slashed, and
/// may have left the committee. Small stakes make an exact split at the bar
/// common.
fn electorate() -> impl Strategy<Value = Vec<Member>> {
    prop::collection::vec(
        (
            prop_oneof![1u64..4, 1u64..1_000_000],
            prop::option::of(any::<bool>()),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(|(stake, vote, slashed, seated)| Member {
                stake,
                vote,
                slashed,
                seated,
            }),
        1..16,
    )
}

/// A fault-tolerance threshold θ in parts per million, the ends included.
fn threshold() -> impl Strategy<Value = FtThreshold> {
    prop_oneof![
        Just(0i64),
        Just(1_000_000i64),
        Just(333_333i64),
        0i64..=1_000_000
    ]
    .prop_map(FtThreshold::from_ppm)
}

fn decide(members: &[Member], threshold: FtThreshold) -> Option<ClaimOutcome> {
    let bonds: Vec<Bond> = members
        .iter()
        .enumerate()
        .map(|(index, member)| Bond {
            validator: validator(index),
            stake: member.stake.into(),
        })
        .collect();
    let with = |flag: fn(&Member) -> bool| -> HashSet<Validator> {
        members
            .iter()
            .enumerate()
            .filter(|(_, member)| flag(member))
            .map(|(index, _)| validator(index))
            .collect()
    };
    tally(
        &bonds,
        &with(|m| m.slashed),
        &with(|m| m.seated),
        threshold,
        |voter| members[voter[0] as usize].vote,
    )
}

/// The stake of the members that count, unslashed and either voting or
/// seated, and of those among them voting yea and nay.
fn stakes(members: &[Member]) -> (i128, i128, i128) {
    let counted = members
        .iter()
        .filter(|m| !m.slashed && (m.vote.is_some() || m.seated));
    let total = counted.clone().map(|m| m.stake as i128).sum();
    let with = |vote: bool| {
        counted
            .clone()
            .filter(|m| m.vote == Some(vote))
            .map(|m| m.stake as i128)
            .sum()
    };
    (total, with(true), with(false))
}

/// Whether `side` holds a strict majority of `total` and at least the
/// fraction (1 + θ) / 2 of it.
fn clears(side: i128, total: i128, threshold: FtThreshold) -> bool {
    let (num, den) = (i128::from(threshold.num), i128::from(threshold.den));
    2 * side > total && 2 * side * den >= total * (den + num)
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 1024,
        .. ProptestConfig::default()
    })]

    /// A claim passes exactly when its yeas clear the bar finality clears,
    /// fails exactly when its nays do, and is otherwise undecided.
    #[test]
    fn a_claim_is_decided_at_the_finality_bar(members in electorate(), threshold in threshold()) {
        let (total, yea, nay) = stakes(&members);
        let expected = if clears(yea, total, threshold) {
            Some(ClaimOutcome::Pass)
        } else if clears(nay, total, threshold) {
            Some(ClaimOutcome::Fail)
        } else {
            None
        };
        prop_assert_eq!(decide(&members, threshold), expected);
    }

    /// Counted stake that withholds its yea, more than (1 - θ) / 2 of the
    /// counted total, blocks a pass whatever the rest does.
    #[test]
    fn stake_withholding_its_yea_past_the_bar_blocks_a_pass(
        members in electorate(),
        threshold in threshold(),
    ) {
        let (total, yea, _) = stakes(&members);
        let (num, den) = (i128::from(threshold.num), i128::from(threshold.den));
        if 2 * (total - yea) * den > total * (den - num) {
            prop_assert_ne!(decide(&members, threshold), Some(ClaimOutcome::Pass));
        }
    }

    /// A slashed member's stake and vote count for nothing.
    #[test]
    fn a_slashed_member_counts_for_nothing(members in electorate(), threshold in threshold()) {
        let unslashed: Vec<Member> = members.iter().filter(|m| !m.slashed).copied().collect();
        prop_assume!(!unslashed.is_empty());
        prop_assert_eq!(decide(&members, threshold), decide(&unslashed, threshold));
    }

    /// A member that left the committee without voting counts for nothing.
    #[test]
    fn a_member_that_left_without_voting_counts_for_nothing(
        members in electorate(),
        threshold in threshold(),
    ) {
        let remaining: Vec<Member> = members
            .iter()
            .filter(|m| m.seated || m.vote.is_some())
            .copied()
            .collect();
        prop_assume!(!remaining.is_empty());
        prop_assert_eq!(decide(&members, threshold), decide(&remaining, threshold));
    }

    /// A member that voted before leaving the committee counts as if seated.
    #[test]
    fn a_member_that_voted_before_leaving_still_counts(
        members in electorate(),
        threshold in threshold(),
    ) {
        let voters_seated: Vec<Member> = members
            .iter()
            .map(|m| Member { seated: m.seated || m.vote.is_some(), ..*m })
            .collect();
        prop_assert_eq!(decide(&members, threshold), decide(&voters_seated, threshold));
    }
}
