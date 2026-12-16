use std::collections::HashMap;

use block_storage::rust::dag::block_dag_key_value_storage::{BlockDagKeyValueStorage, InsertMode};
use casper::rust::economics::claims::{required_resolution, ClaimRecord, ClaimTerms, FloorView};
use casper::rust::economics::vote_tally::Recorded;
use casper::rust::rholang::runtime::FloorState;
use casper::rust::safety::clique_oracle::FtThreshold;
use models::rust::block_implicits::get_random_block;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Bond, ClaimFamily, ClaimId, ClaimOutcome, ClaimResolution, SystemDeployData,
};
use models::rust::validator::Validator;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

/// θ = 0.4: a claim is decided by 70% of the counted stake, so two of three
/// equal members decide nothing.
const THRESHOLD_PPM: i64 = 400_000;
const DEADLINE: i64 = 10;
const THREE: &[(u8, i64)] = &[(1, 1), (2, 1), (3, 1)];

fn validator(byte: u8) -> Validator { Bytes::from(vec![byte; 65]) }

fn bonds(stakes: &[(u8, i64)]) -> Vec<Bond> {
    stakes
        .iter()
        .map(|(byte, stake)| Bond {
            validator: validator(*byte),
            stake: u64::try_from(*stake)
                .expect("test stakes are non-negative")
                .into(),
        })
        .collect()
}

fn block(number: i64, sender: &Validator, parent: &BlockMessage) -> BlockMessage {
    get_random_block(
        Some(number),
        Some(1),
        None,
        None,
        Some(sender.clone()),
        None,
        None,
        Some(vec![parent.block_hash.clone()]),
        Some(Vec::new()),
        Some(Vec::new()),
        None,
        Some(Vec::new()),
        None,
        None,
    )
}

fn claim(family: ClaimFamily, target: u8) -> ClaimId {
    ClaimId {
        family,
        target: validator(target),
        opened_at: 0,
        proposer: validator(201),
    }
}

fn ejection(target: u8) -> ClaimRecord {
    ClaimRecord {
        claim: claim(ClaimFamily::Eject, target),
        electorate: bonds(THREE),
        terms: ClaimTerms::Eject,
    }
}

/// A floor numbered `floor_number` whose state records `records`, the bonds
/// and withdrawers given, every bonded validator active, `grace_ends`, and
/// each of `votes` on the first of `records`: a voter and the records of its
/// votes, as (sequence number, yea).
struct Scene<'a> {
    records: Vec<ClaimRecord>,
    votes: Vec<(u8, Vec<(i64, bool)>)>,
    floor_number: i64,
    bonds: &'a [(u8, i64)],
    withdrawers: &'a [(u8, i64)],
    grace_ends: Vec<(Validator, i64)>,
}

impl Default for Scene<'_> {
    fn default() -> Self {
        Self {
            records: vec![ejection(200)],
            votes: Vec::new(),
            floor_number: 2,
            bonds: THREE,
            withdrawers: &[],
            grace_ends: Vec::new(),
        }
    }
}

impl Scene<'_> {
    async fn required(&self) -> Option<SystemDeployData> {
        let genesis = get_random_block(
            Some(0),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(Vec::new()),
            None,
            None,
            None,
            Some(Vec::new()),
            None,
            None,
        );
        let floor = block(self.floor_number, &validator(9), &genesis);
        let mut kvm = InMemoryStoreManager::new();
        let storage = BlockDagKeyValueStorage::new(&mut kvm)
            .await
            .expect("storage");
        storage
            .insert(&genesis, InsertMode::Approved)
            .expect("genesis");
        storage.insert(&floor, InsertMode::Normal).expect("floor");
        let dag = storage.get_representation().expect("dag");
        let recorded: Recorded = self
            .records
            .iter()
            .map(|record| (record.claim.clone(), HashMap::new()))
            .chain(self.records.first().map(|first| {
                (
                    first.claim.clone(),
                    self.votes
                        .iter()
                        .map(|(voter, records)| (validator(*voter), records.clone()))
                        .collect(),
                )
            }))
            .collect();
        let state = FloorState {
            bonds: bonds(self.bonds),
            active_validators: self
                .bonds
                .iter()
                .map(|(byte, _)| validator(*byte))
                .collect(),
            withdrawers: bonds(self.withdrawers),
            freezes: Vec::new(),
            claimed: Vec::new(),
            claims: self.records.clone(),
            grace_ends: self.grace_ends.clone(),
        };
        let view = FloorView::new(
            &dag.lookup_unsafe(&floor.block_hash).expect("floor"),
            &state,
        );
        required_resolution(
            &dag,
            &view,
            &state,
            &recorded,
            DEADLINE,
            FtThreshold::from_ppm(THRESHOLD_PPM),
        )
        .expect("required resolution")
    }

    /// What the floor decides of the first of `records`.
    async fn outcome(&self) -> Option<ClaimOutcome> {
        let wanted = &self.records[0].claim;
        match self.required().await {
            Some(SystemDeployData::ResolveClaims { resolutions, .. }) => resolutions
                .into_iter()
                .find(|resolution| resolution.claim == *wanted)
                .map(|resolution| resolution.outcome),
            _ => None,
        }
    }
}

/// Each of `votes` recorded once, at sequence number 1.
fn once(votes: &[(u8, bool)]) -> Vec<(u8, Vec<(i64, bool)>)> {
    votes
        .iter()
        .map(|(voter, yea)| (*voter, vec![(1, *yea)]))
        .collect()
}

fn yeas(voters: &[u8]) -> Vec<(u8, bool)> { voters.iter().map(|v| (*v, true)).collect() }

fn nays(voters: &[u8]) -> Vec<(u8, bool)> { voters.iter().map(|v| (*v, false)).collect() }

/// A claim passes or fails only once one side clears (1 + θ) / 2 of the
/// counted stake.
#[tokio::test]
async fn a_claim_is_decided_only_at_the_finality_bar() {
    for (votes, expected) in [
        (yeas(&[1, 2]), None),
        (yeas(&[1, 2, 3]), Some(ClaimOutcome::Pass)),
        (nays(&[1, 2]), None),
        (nays(&[1, 2, 3]), Some(ClaimOutcome::Fail)),
    ] {
        let scene = Scene {
            votes: once(&votes),
            ..Scene::default()
        };
        assert_eq!(scene.outcome().await, expected, "{votes:?}");
    }
}

/// A voter slashed by the floor counts in neither the votes nor the
/// electorate; one that unbonded honestly still counts.
#[tokio::test]
async fn a_slashed_voter_is_dropped_and_an_unbonded_one_is_not() {
    let votes = [(1, true), (2, true), (3, false)];
    for (bonds, withdrawers, expected) in [
        (THREE, &[][..], None),
        (
            &[(1, 1), (2, 1), (3, 0)][..],
            &[][..],
            Some(ClaimOutcome::Pass),
        ),
        (&[(1, 1), (2, 1)][..], &[(3, 1)][..], None),
        (
            &[(1, 1), (2, 1)][..],
            &[(3, 0)][..],
            Some(ClaimOutcome::Pass),
        ),
    ] {
        let scene = Scene {
            votes: once(&votes),
            bonds,
            withdrawers,
            ..Scene::default()
        };
        assert_eq!(
            scene.outcome().await,
            expected,
            "bonds {bonds:?}, withdrawers {withdrawers:?}"
        );
    }
}

/// A member that left the committee without voting counts for nothing; one
/// that voted before leaving still counts.
#[tokio::test]
async fn a_member_that_left_without_voting_is_dropped() {
    let yeas = yeas(&[1, 2]);
    let split = [(1, true), (2, true), (3, false)];
    for (votes, bonds, withdrawers, expected) in [
        (&yeas[..], THREE, &[][..], None),
        (
            &yeas[..],
            &[(1, 1), (2, 1)][..],
            &[(3, 1)][..],
            Some(ClaimOutcome::Pass),
        ),
        (
            &yeas[..],
            &[(1, 1), (2, 1)][..],
            &[][..],
            Some(ClaimOutcome::Pass),
        ),
        (&split[..], &[(1, 1), (2, 1)][..], &[][..], None),
    ] {
        let scene = Scene {
            votes: once(votes),
            bonds,
            withdrawers,
            ..Scene::default()
        };
        assert_eq!(scene.outcome().await, expected, "{votes:?} over {bonds:?}");
    }
}

/// Only the electorate frozen into the claim votes on it, and a voter that
/// cast its vote more than once counts by its latest block; twins of one
/// sequence number count as a nay.
#[tokio::test]
async fn only_the_electorate_votes_and_a_voters_latest_vote_counts() {
    let outsider = Scene {
        votes: once(&[(1, true), (2, true), (4, true)]),
        ..Scene::default()
    };
    assert_eq!(outsider.outcome().await, None);
    let changed = Scene {
        votes: vec![
            (1, vec![(1, true)]),
            (2, vec![(1, true)]),
            (3, vec![(4, true), (2, false)]),
        ],
        ..Scene::default()
    };
    assert_eq!(changed.outcome().await, Some(ClaimOutcome::Pass));
    let twins = Scene {
        votes: vec![
            (1, vec![(1, true)]),
            (2, vec![(1, true)]),
            (3, vec![(3, true), (3, false)]),
        ],
        ..Scene::default()
    };
    assert_eq!(twins.outcome().await, None);
}

/// A floor decides a claim whenever its tally crosses, before the deadline
/// or after it, and expires a claim only once it reaches the deadline with
/// the tally undecided. A passed ejection carries its target's sequence
/// number at the floor, 0 when the floor holds no block of its own.
#[tokio::test]
async fn a_claim_expires_only_at_its_deadline_and_undecided() {
    let decided = ejection(200);
    let undecided = ejection(202);
    let passed = ClaimResolution {
        claim: decided.claim.clone(),
        outcome: ClaimOutcome::Pass,
        from_sequence: Some(0),
    };
    let votes = yeas(&[1, 2, 3]);
    let at = |floor_number: i64| Scene {
        records: vec![decided.clone(), undecided.clone()],
        votes: once(&votes),
        floor_number,
        ..Scene::default()
    };
    let resolved = |expiries: Vec<ClaimId>, floor_number: i64| {
        Some(SystemDeployData::ResolveClaims {
            resolutions: vec![passed.clone()],
            grace_expiries: Vec::new(),
            expiries,
            floor_hash: Bytes::new(),
            floor_number,
        })
    };
    let without_hash = |required: Option<SystemDeployData>| match required {
        Some(SystemDeployData::ResolveClaims {
            resolutions,
            grace_expiries,
            expiries,
            floor_number,
            ..
        }) => Some(SystemDeployData::ResolveClaims {
            resolutions,
            grace_expiries,
            expiries,
            floor_hash: Bytes::new(),
            floor_number,
        }),
        other => other,
    };
    assert_eq!(
        without_hash(at(DEADLINE - 1).required().await),
        resolved(Vec::new(), DEADLINE - 1)
    );
    assert_eq!(
        without_hash(at(DEADLINE).required().await),
        resolved(vec![undecided.claim.clone()], DEADLINE)
    );
    assert_eq!(
        without_hash(at(DEADLINE + 5).required().await),
        resolved(vec![undecided.claim], DEADLINE + 5),
        "a floor past the deadline still decides"
    );
}

/// Grace runs over floor blocks: a floor past an ejected validator's last
/// grace block expires it, in identity order, and nothing else is required.
#[tokio::test]
async fn grace_expires_once_the_floor_passes_it() {
    let at = |floor_number: i64| Scene {
        records: Vec::new(),
        floor_number,
        grace_ends: vec![
            (validator(2), 100),
            (validator(1), 100),
            (validator(3), 101),
        ],
        ..Scene::default()
    };
    assert_eq!(at(100).required().await, None);
    match at(101).required().await {
        Some(SystemDeployData::ResolveClaims {
            resolutions,
            grace_expiries,
            expiries,
            ..
        }) => {
            assert!(resolutions.is_empty() && expiries.is_empty());
            assert_eq!(grace_expiries, vec![validator(1), validator(2)]);
        }
        other => panic!("expected the grace expiries, got {other:?}"),
    }
}

/// A rejoin the electorate backs passes at a floor within its grace and at
/// none past it.
#[tokio::test]
async fn a_rejoin_passes_only_at_a_floor_within_its_grace() {
    let rejoin = ClaimRecord {
        claim: claim(ClaimFamily::Rejoin, 200),
        electorate: bonds(THREE),
        terms: ClaimTerms::Rejoin {
            topup: 1.into(),
            grace_end: 5,
        },
    };
    let votes = yeas(&[1, 2, 3]);
    let at = |floor_number: i64| Scene {
        records: vec![rejoin.clone()],
        votes: once(&votes),
        floor_number,
        ..Scene::default()
    };
    assert_eq!(at(5).outcome().await, Some(ClaimOutcome::Pass));
    assert_eq!(at(6).required().await, None);
}
