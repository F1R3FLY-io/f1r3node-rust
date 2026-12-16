use std::collections::HashMap;

use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::casper::MultiParentCasper;
use casper::rust::economics::bucket_view::LeakyBucketDecision;
use casper::rust::economics::vote_tally::VoteTally;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ClaimId, ProcessedSystemDeploy, SystemDeployData,
};
use rspace_plus_plus::rspace::history::Either;

use super::support::{
    admit_everywhere, create, create_by_own_view, finding_drained, identity, invalid_statement,
    network, open_ejection, own_view, resigned, votes, with_votes,
};
use crate::helper::test_node::TestNode;

/// Proposes in turn, every node by its own view and `voter` by `decision`,
/// admitting each block everywhere, until `voter` creates a block that carries
/// a vote, which is returned unadmitted.
async fn until_voting(
    nodes: &mut [TestNode],
    voter: usize,
    decision: impl Fn(&TestNode) -> LeakyBucketDecision,
) -> BlockMessage {
    for round in 0..60 {
        let proposer = round % nodes.len();
        let chosen = if proposer == voter {
            decision(&nodes[proposer])
        } else {
            own_view(&nodes[proposer])
        };
        let block = create(&mut nodes[proposer], chosen).await;
        if proposer == voter && !votes(&block).is_empty() {
            return block;
        }
        admit_everywhere(nodes, &block).await;
    }
    panic!("validator {voter} never came to owe a vote");
}

/// Every member of a claim's electorate owes one vote on it once the claim is
/// open at its block's floor, the target and the opener included, and owes it
/// once: one of its blocks carries it and no other repeats it. The vote is
/// the proposer's own view of the target.
#[tokio::test]
async fn each_member_votes_once_and_votes_its_view() {
    let mut nodes = network(3, |_| {}).await;
    let target = identity(&nodes[2]);
    let (_, claims) = open_ejection(&mut nodes, 0, std::slice::from_ref(&target)).await;
    let claim = &claims[0];

    let mut cast: HashMap<usize, Vec<bool>> = HashMap::new();
    for round in 0..30 {
        let proposer = round % 3;
        let decision = if proposer == 1 {
            finding_drained(&nodes[1], std::slice::from_ref(&target))
        } else {
            own_view(&nodes[proposer])
        };
        let block = create(&mut nodes[proposer], decision).await;
        for (voted, yea, testimony) in votes(&block) {
            assert_eq!(&voted, claim);
            assert_eq!(testimony, None);
            cast.entry(proposer).or_default().push(yea);
        }
        admit_everywhere(&mut nodes, &block).await;
    }
    assert_eq!(
        cast,
        HashMap::from([(0, vec![false]), (1, vec![true]), (2, vec![false])]),
        "each member votes once, by its own view"
    );
}

/// A block must cast exactly the votes it owes: withholding one, casting one
/// twice and voting on a claim that was never opened each invalidate it. A
/// vote is owed until its floor records it, and voting once it has is
/// invalid too.
#[tokio::test]
async fn a_block_casts_exactly_the_votes_it_owes() {
    let mut nodes = network(3, |_| {}).await;
    let target = identity(&nodes[2]);
    let (_, claims) = open_ejection(&mut nodes, 0, std::slice::from_ref(&target)).await;
    let claim = claims[0].clone();

    let voting = until_voting(&mut nodes, 1, own_view).await;
    assert_eq!(votes(&voting), vec![(claim.clone(), false, None)]);
    let unopened = ClaimId {
        opened_at: claim.opened_at + 1,
        ..claim.clone()
    };
    for (case, forged) in [
        ("withheld", with_votes(&voting, Vec::new())),
        (
            "doubled",
            with_votes(&voting, vec![
                (claim.clone(), false),
                (claim.clone(), false),
            ]),
        ),
        ("unopened", with_votes(&voting, vec![(unopened, false)])),
    ] {
        let forged = resigned(&nodes[1], &forged);
        let verdict = nodes[2].add_block(forged).await.expect("process");
        assert!(invalid_statement(&verdict), "{case}: {verdict:?}");
    }

    admit_everywhere(&mut nodes, &voting).await;
    let mut settled = None;
    for round in 0..40 {
        let proposer = round % nodes.len();
        let block = create_by_own_view(&mut nodes[proposer]).await;
        if proposer == 1 && votes(&block).is_empty() {
            settled = Some(block);
            break;
        }
        admit_everywhere(&mut nodes, &block).await;
    }
    let settled = settled.expect("once its floor records the vote, it is owed no more");
    let repeated = resigned(&nodes[1], &with_votes(&settled, vec![(claim, true)]));
    let verdict = nodes[0].add_block(repeated).await.expect("process");
    assert!(invalid_statement(&verdict), "repeated: {verdict:?}");
}

/// `block` re-signed by its sender with `change` applied to its vote record.
fn with_record(
    nodes: &[TestNode],
    sender: usize,
    block: &BlockMessage,
    change: impl Fn(&mut Vec<ProcessedSystemDeploy>),
) -> BlockMessage {
    let mut changed = block.clone();
    change(&mut changed.body.system_deploys);
    resigned(&nodes[sender], &changed)
}

/// A block records each vote it carries in its state, on that claim and
/// voter's own channel, with the block's sequence number; a block whose
/// record differs from its votes, or that records none, is invalid.
#[tokio::test]
async fn a_block_records_the_votes_it_carries() {
    let mut nodes = network(3, |_| {}).await;
    let target = identity(&nodes[2]);
    let (_, claims) = open_ejection(&mut nodes, 0, std::slice::from_ref(&target)).await;
    let voting = until_voting(&mut nodes, 1, own_view).await;
    assert_eq!(votes(&voting), vec![(claims[0].clone(), false, None)]);

    let flipped = with_record(&nodes, 1, &voting, |deploys| {
        for deploy in deploys.iter_mut() {
            if let ProcessedSystemDeploy::Succeeded {
                system_deploy: SystemDeployData::RecordVotes { votes },
                ..
            } = deploy
            {
                for (_, yea) in votes.iter_mut() {
                    *yea = !*yea;
                }
            }
        }
    });
    let unrecorded = with_record(&nodes, 1, &voting, |deploys| {
        deploys.retain(|deploy| {
            !matches!(deploy, ProcessedSystemDeploy::Succeeded {
                system_deploy: SystemDeployData::RecordVotes { .. },
                ..
            })
        })
    });
    for (case, forged) in [("flipped", flipped), ("unrecorded", unrecorded)] {
        let verdict = nodes[2].add_block(forged).await.expect("process");
        assert!(invalid_statement(&verdict), "{case}: {verdict:?}");
    }

    admit_everywhere(&mut nodes[..2], &voting).await;
    let recorded = nodes[0]
        .runtime_manager
        .recorded_votes(&voting.body.state.post_state_hash, &[(
            claims[0].clone(),
            identity(&nodes[1]),
        )])
        .await
        .expect("vote records");
    assert_eq!(recorded, vec![Some((i64::from(voting.seq_num), false))]);
}

/// Two validators' votes recorded in sibling blocks both survive the block
/// that merges them: each sits on its own channel, so the two never
/// conflict.
#[tokio::test]
async fn votes_recorded_in_sibling_blocks_both_survive_their_merge() {
    let mut nodes = network(4, |_| {}).await;
    let target = identity(&nodes[3]);
    let (_, claims) = open_ejection(&mut nodes, 0, std::slice::from_ref(&target)).await;
    let mut siblings = None;
    for _ in 0..30 {
        let first = create_by_own_view(&mut nodes[1]).await;
        let second = create_by_own_view(&mut nodes[2]).await;
        if !votes(&first).is_empty() && !votes(&second).is_empty() {
            siblings = Some((first, second));
            break;
        }
        for proposer in 0..nodes.len() {
            let block = create_by_own_view(&mut nodes[proposer]).await;
            admit_everywhere(&mut nodes, &block).await;
        }
    }
    let (first, second) = siblings.expect("both voters come to owe the vote");
    admit_everywhere(&mut nodes, &first).await;
    admit_everywhere(&mut nodes, &second).await;
    let merging = create_by_own_view(&mut nodes[0]).await;
    for sibling in [&first, &second] {
        assert!(
            merging
                .header
                .parents_hash_list
                .contains(&sibling.block_hash),
            "the block merges both siblings"
        );
    }
    admit_everywhere(&mut nodes, &merging).await;
    let recorded = nodes[3]
        .runtime_manager
        .recorded_votes(&merging.body.state.post_state_hash, &[
            (claims[0].clone(), identity(&nodes[1])),
            (claims[0].clone(), identity(&nodes[2])),
        ])
        .await
        .expect("vote records");
    assert_eq!(recorded, vec![
        Some((i64::from(first.seq_num), votes(&first)[0].1)),
        Some((i64::from(second.seq_num), votes(&second)[0].1)),
    ]);
}

/// A node's tally at each floor, carried from the floor before it and read
/// again only where a vote it holds has not yet landed, equals a full read of
/// that floor's state, while the claim's votes land floor by floor.
#[tokio::test]
async fn the_tally_carried_from_floor_to_floor_equals_a_full_read() {
    let mut nodes = network(4, |_| {}).await;
    let target = identity(&nodes[3]);
    open_ejection(&mut nodes, 0, std::slice::from_ref(&target)).await;
    let mut landed_counts = Vec::new();
    for round in 0..24 {
        let proposer = round % nodes.len();
        let block = create_by_own_view(&mut nodes[proposer]).await;
        admit_everywhere(&mut nodes, &block).await;

        let node = &nodes[0];
        let dag = node.block_dag_storage.get_representation().expect("dag");
        let floor = node
            .block_store
            .get(&dag.last_finalized_block())
            .expect("block store")
            .expect("the finalized block is held");
        let post_state = &floor.body.state.post_state_hash;
        let state = node
            .runtime_manager
            .floor_state(post_state)
            .await
            .expect("floor state");
        let carried = node
            .runtime_manager
            .recorded_at(
                &floor.block_hash,
                floor.body.state.block_number,
                post_state,
                &state.claims,
            )
            .await
            .expect("carried tally");
        let full = VoteTally::new()
            .at(
                &node.runtime_manager,
                &floor.block_hash,
                floor.body.state.block_number,
                post_state,
                &state.claims,
            )
            .await
            .expect("full read");
        assert_eq!(*carried, *full, "floor #{}", floor.body.state.block_number);
        let landed: usize = carried.values().map(|votes| votes.len()).sum();
        if landed_counts.last() != Some(&landed) {
            landed_counts.push(landed);
        }
    }
    assert!(
        landed_counts.len() > 2,
        "votes landed over several floors: {landed_counts:?}"
    );
}

/// When more votes are owed than a block may carry, the oldest claims are
/// voted on first, a block voting on a newer one in place of the oldest is
/// invalid, and the rest fall to later blocks. Claims opened in one block are
/// ordered by target.
#[tokio::test]
async fn the_vote_bound_takes_the_oldest_claims_first() {
    let mut nodes = network(3, |pos| pos.leaky_bucket.vote_list_bound = 1).await;
    let targets = [identity(&nodes[1]), identity(&nodes[2])];
    let (_, mut claims) = open_ejection(&mut nodes, 0, &targets).await;
    claims.sort();

    let first = until_voting(&mut nodes, 2, own_view).await;
    assert_eq!(votes(&first), vec![(claims[0].clone(), false, None)]);
    let skipping = resigned(
        &nodes[2],
        &with_votes(&first, vec![(claims[1].clone(), false)]),
    );
    let verdict = nodes[0].add_block(skipping).await.expect("process");
    assert!(invalid_statement(&verdict), "skipping: {verdict:?}");

    admit_everywhere(&mut nodes[1..], &first).await;
    let second = create_by_own_view(&mut nodes[2]).await;
    assert_eq!(votes(&second), vec![(claims[1].clone(), false, None)]);
    admit_everywhere(&mut nodes[1..], &second).await;
}

/// An equivocator's twins carry different votes; whichever twin a node
/// received first, honest nodes judge the next block on one branch alike,
/// since what it owes is read from its floor's state.
#[tokio::test]
async fn a_vote_counts_on_its_branch_whichever_twin_arrived_first() {
    let mut nodes = network(3, |_| {}).await;
    let target = identity(&nodes[2]);
    let (_, claims) = open_ejection(&mut nodes, 0, std::slice::from_ref(&target)).await;
    let claim = claims[0].clone();

    let twin = until_voting(&mut nodes, 1, own_view).await;
    let yea = finding_drained(&nodes[1], std::slice::from_ref(&target));
    let voting = create(&mut nodes[1], yea).await;
    assert_eq!(voting.seq_num, twin.seq_num);
    assert_eq!(votes(&voting), vec![(claim.clone(), true, None)]);
    assert_eq!(votes(&twin), vec![(claim, false, None)]);
    admit_everywhere(std::slice::from_mut(&mut nodes[1]), &voting).await;
    let above_voting = create_by_own_view(&mut nodes[1]).await;
    assert_eq!(
        votes(&above_voting).len(),
        1,
        "the vote is owed until its floor records it"
    );

    let mut verdicts = Vec::new();
    for (judge, first, second) in [(0, &voting, &twin), (2, &twin, &voting)] {
        let node = &mut nodes[judge];
        let verdict = node.add_block(first.clone()).await.expect("process");
        assert!(matches!(verdict, Either::Right(ValidBlock::Valid)));
        let verdict = node.add_block(second.clone()).await.expect("process");
        assert!(
            matches!(
                verdict,
                Either::Left(BlockError::Invalid(
                    InvalidBlock::IgnorableEquivocation | InvalidBlock::AdmissibleEquivocation
                ))
            ),
            "the second twin is an equivocation: {verdict:?}"
        );
        verdicts.push(node.add_block(above_voting.clone()).await.expect("process"));
    }
    assert!(
        verdicts
            .iter()
            .all(|verdict| matches!(verdict, Either::Right(ValidBlock::Valid))),
        "verdicts by arrival order (voting first, twin first): {verdicts:?}"
    );
}

/// A block that reaches a node late is judged as it would have been on time,
/// however far the node's finalized floor has moved and however many votes the
/// node has pruned below it: what the block owed is read from its own floor's
/// state, far below the node's.
#[tokio::test]
async fn a_late_block_is_judged_the_same_however_far_the_floor_has_moved() {
    // The claim deadline is an epoch, so a short one keeps the window short.
    let mut nodes = network(4, |pos| pos.epoch_length = 20).await;
    let target = identity(&nodes[1]);
    let (_, claims) = open_ejection(&mut nodes, 0, std::slice::from_ref(&target)).await;
    let claim = claims[0].clone();

    let voted = until_voting(&mut nodes, 3, own_view).await;
    admit_everywhere(&mut nodes, &voted).await;
    let late_block = create_by_own_view(&mut nodes[3]).await;
    let deadline = nodes[0]
        .casper
        .chain_parameters()
        .leaky_bucket
        .claim_deadline_blocks;
    assert!(
        claim.opened_at + deadline > late_block.body.state.block_number,
        "the claim is still open at the late block"
    );

    nodes.truncate(3);
    let window = nodes[0]
        .casper
        .chain_parameters()
        .leaky_bucket
        .retention_window_blocks;
    let mut passed = false;
    for round in 0..300 {
        let proposer = round % nodes.len();
        let block = create_by_own_view(&mut nodes[proposer]).await;
        admit_everywhere(&mut nodes, &block).await;
        let floor = nodes[0].casper.finalize().await.expect("finalization");
        if floor.body.state.block_number > voted.body.state.block_number + window {
            passed = true;
            break;
        }
    }
    assert!(
        passed,
        "the floor moves a retention window past the late block's vote"
    );
    assert!(
        nodes[0]
            .block_dag_storage
            .get_representation()
            .expect("dag")
            .statements
            .votes_from(voted.body.state.block_number)
            .is_err(),
        "votes a retention window below the floor are pruned"
    );

    let verdict = nodes[0].add_block(late_block).await.expect("process");
    assert!(
        matches!(verdict, Either::Right(ValidBlock::Valid)),
        "the late block's verdict changed: {verdict:?}"
    );
}
