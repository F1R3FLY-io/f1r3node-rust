//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5; S3-U): native replay of
//! a compound owner whose vault the full owner table does not list (the no-room pass), with the
//! funded bit of the vault read from the pre-state R by the source of the binding.
//!
//! Replay with the bit of play replays to the state of play. Replay with the opposite bit, as a
//! replay that read another state would (the control ReplayReadsLiveBit of
//! CompoundOwnerAllocation.tla), is rejected by the check that consumes the bit: the journal
//! check for a granted share, the Stored rule for an item that play skipped, the refusal check
//! for a refused transferee, and A5 for a Matched transferee. The tests bind
//! `replay_bit_from_r_matches_play` (Rocq) and ReplayMatchesPlay (TLA+).

use models::rhoapi::cost_signature::Value as CostSignatureValue;

use super::*;
use crate::rust::interpreter::accounting::owner_funding::{PreStateFunding, PreStateFundingError};

/// A continuation signed by the compound owner `owner (*) sender`. The item test and the COMM
/// of a send on `s3u-in` charge the compound.
const SHARE_STORE: &str = r#"{% for (@x <- @"s3u-in") { Nil } %}[ owner (*) sender ]"#;
const SHARE_RUN: &str = r#"@"s3u-in"!(1)"#;
const SHARE_NAMES: [&str; 1] = ["s3u-in"];

/// A continuation of `storer` whose body is one term signed by the compound owner, so the A5
/// transferee of its COMM is the compound.
const A5_STORE: &str = r#"for (@x <- @"s3u-a5") { {% Nil %}[ owner (*) sender ] }"#;
const A5_RUN: &str = r#"@"s3u-a5"!(1)"#;
const A5_NAMES: [&str; 1] = ["s3u-a5"];

/// The source of these tests: the joint wallet of every vault holds REV at R, or none does.
struct FixedFunding(bool);

impl PreStateFunding for FixedFunding {
    fn joint_wallet_funded(&self, _vault: &OwnerPurse) -> Result<bool, PreStateFundingError> {
        Ok(self.0)
    }
}

/// The atoms of the joint wallet of these tests, the compound `owner (*) sender`.
const JOINT_ATOMS: [&str; 2] = ["owner", "sender"];

/// The purse locator of these tests with a joint wallet: the compound `owner (*) sender` has the
/// vault of its own lane and one atom purse for each element. Any other signature is one purse
/// (`test_purse`), as in the other tests. The co-signed deploy signatures of `storer` and `firer`
/// are compounds too, and they stay single purses, so only the joint wallet pays by the rules of
/// a compound.
fn joint_purse(signature: &CostSignature) -> Option<OwnerPurseSet> {
    match signature.value.as_ref()? {
        CostSignatureValue::Compound(compound)
            if compound.elements.len() == JOINT_ATOMS.len()
                && JOINT_ATOMS
                    .iter()
                    .all(|atom| compound.elements.contains(&named(atom))) =>
        {
            let mut atoms = Vec::with_capacity(compound.elements.len());
            for element in &compound.elements {
                match test_purse(element)? {
                    OwnerPurseSet::Single(purse) => atoms.push(purse),
                    OwnerPurseSet::Compound { .. } => return None,
                }
            }
            Some(OwnerPurseSet::Compound {
                vault: OwnerPurse {
                    custody: custody_of(signature),
                    signature: signature.clone(),
                },
                atoms: atoms.into(),
            })
        }
        _ => test_purse(signature),
    }
}

/// The binding of a run of `firer` over the full table of `binding(&[])`, which lists the atoms
/// `owner` and `sender` with the budget `FUNDED` and no vault, with the source
/// `FixedFunding(funded)`.
fn joint_binding(funded: bool) -> Arc<OwnerFundingBinding> {
    Arc::new(OwnerFundingBinding::with_pre_state_funding(
        [firer().lane_hash()].into_iter().collect(),
        joint_purse,
        binding(&[]).table().clone(),
        Arc::new(FixedFunding(funded)),
    ))
}

/// The number of refusals that the journal of `played` records.
fn refusals(played: &Played) -> usize {
    played.operations.iter().map(|row| row.refusals.len()).sum()
}

/// Replays `played` with `binding`, whose bit is the opposite of play's: the journal check
/// passes, and the replay rejects the journal.
async fn assert_opposite_bit_rejected(
    played: &Played,
    binding: &Arc<OwnerFundingBinding>,
    names: &[&str],
    context: &str,
) {
    let replayed = replay(
        played,
        &played.recording,
        Arc::clone(&played.operations),
        binding,
        names,
    )
    .await;
    assert!(
        replayed.is_ok(),
        "{context}: the journal check passes: {:?}",
        replayed.as_ref().err()
    );
    assert_rejected(played, replayed, context);
}

/// The fold of the journal check rebuilds the charge of each attempt with the bit of the
/// binding. Play with an unfunded vault grants the COMM of the compound by Rule 2, and its
/// journal checks and replays with the same bit. With the bit of a funded vault, Strict makes
/// the share of the unlisted vault a shortfall, and the journal check rejects the grant.
#[tokio::test]
async fn the_journal_check_recomputes_the_bit_of_an_unlisted_vault() {
    let unfunded = joint_binding(false);
    let played = play(SHARE_STORE, SHARE_RUN, b"s3u-journal", &unfunded).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert!(
        played.space.get_data(&channel("s3u-in")).await.is_empty(),
        "the atoms pay by Rule 2 and the COMM fires"
    );
    let honest = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &unfunded,
        &SHARE_NAMES,
    )
    .await;
    assert_replays(&played, honest, &SHARE_NAMES, "the unfunded vault").await;

    let funded = joint_binding(true);
    match replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &funded,
        &SHARE_NAMES,
    )
    .await
    {
        Err(error) => assert!(error.starts_with("journal:"), "{error}"),
        Ok(_) => panic!("the journal check accepted a grant that the bit of R refuses"),
    }
}

/// `replay_bit_from_r_matches_play` (Rocq) and ReplayMatchesPlay (TLA+), with the control
/// ReplayReadsLiveBit: in the no-room pass the replay of the share and of A5 gives the result
/// of play when it reads the bit of play, and the opposite bit is rejected.
///
/// - The share, funded: play's item test (R5) skips the item, because the funded vault never
///   pays by Rule 2, and the send is stored with no refusal. With the opposite bit the Stored
///   rule of replay finds the tuple.
/// - The transferee, funded: play refuses the COMM (A5, R7). With the opposite bit the refusal
///   check finds no shortfall.
/// - The transferee, unfunded: the atoms pass A5 and the COMM fires. With the opposite bit the
///   A5 check of the Matched row fails.
#[tokio::test]
async fn replay_of_an_unlisted_funded_vault_matches_play() {
    let funded = joint_binding(true);
    let unfunded = joint_binding(false);

    let played = play(SHARE_STORE, SHARE_RUN, b"s3u-share", &funded).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert_eq!(
        values(&played.space.get_data(&channel("s3u-in")).await).len(),
        1,
        "a funded vault never pays by Rule 2"
    );
    assert_eq!(refusals(&played), 0);
    let honest = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &funded,
        &SHARE_NAMES,
    )
    .await;
    assert_replays(&played, honest, &SHARE_NAMES, "the funded share").await;
    assert_opposite_bit_rejected(&played, &unfunded, &SHARE_NAMES, "the funded share").await;

    let played = play(A5_STORE, A5_RUN, b"s3u-a5", &funded).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert_eq!(
        values(&played.space.get_data(&channel("s3u-a5")).await).len(),
        1,
        "a funded transferee needs a positive vault"
    );
    assert_eq!(refusals(&played), 1);
    let honest = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &funded,
        &A5_NAMES,
    )
    .await;
    assert_replays(&played, honest, &A5_NAMES, "the funded transferee").await;
    assert_opposite_bit_rejected(&played, &unfunded, &A5_NAMES, "the funded transferee").await;

    let played = play(A5_STORE, A5_RUN, b"s3u-a5", &unfunded).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert!(
        played.space.get_data(&channel("s3u-a5")).await.is_empty(),
        "an unfunded transferee passes by its atoms"
    );
    assert_eq!(refusals(&played), 0);
    let honest = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &unfunded,
        &A5_NAMES,
    )
    .await;
    assert_replays(&played, honest, &A5_NAMES, "the unfunded transferee").await;
    assert_opposite_bit_rejected(&played, &funded, &A5_NAMES, "the unfunded transferee").await;
}
