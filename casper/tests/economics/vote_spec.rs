use std::collections::HashMap;

use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::casper::MultiParentCasper;
use casper::rust::economics::bucket_view::LeakyBucketDecision;
use models::rust::casper::protocol::casper_message::{BlockMessage, ClaimId};
use rspace_plus_plus::rspace::history::Either;

use super::support::{
    admit_everywhere, create, create_by_own_view, finding_drained, fund_validators, identity,
    open_ejection, own_view, resigned, votes, with_votes,
};
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

async fn network(
    size: usize,
    vote_list_bound: Option<i64>,
    epoch_length: Option<i32>,
) -> Vec<TestNode> {
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(size));
    fund_validators(&mut parameters.2);
    if let Some(bound) = vote_list_bound {
        parameters.2.proof_of_stake.leaky_bucket.vote_list_bound = bound;
    }
    if let Some(epoch_length) = epoch_length {
        parameters.2.proof_of_stake.epoch_length = epoch_length;
    }
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis, size, Some(0.0), None, None, None)
        .await
        .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    nodes
}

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

fn invalid_statement(verdict: &Either<BlockError, ValidBlock>) -> bool {
    matches!(
        verdict,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement))
    )
}

/// Every member of a claim's electorate owes one vote on it once the claim is
/// open at its block's floor, the target and the opener included, and owes it
/// once: one of its blocks carries it and no other repeats it. The vote is
/// the proposer's own view of the target.
#[tokio::test]
async fn each_member_votes_once_and_votes_its_view() {
    let mut nodes = network(3, None, None).await;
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
/// twice, voting on a claim that was never opened and voting again on one
/// already voted on each invalidate it.
#[tokio::test]
async fn a_block_casts_exactly_the_votes_it_owes() {
    let mut nodes = network(3, None, None).await;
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

    admit_everywhere(&mut nodes[..2], &voting).await;
    let next = create_by_own_view(&mut nodes[1]).await;
    assert!(votes(&next).is_empty(), "a vote cast is not owed again");
    let repeated = resigned(&nodes[1], &with_votes(&next, vec![(claim, true)]));
    let verdict = nodes[0].add_block(repeated).await.expect("process");
    assert!(invalid_statement(&verdict), "repeated: {verdict:?}");
}

/// When more votes are owed than a block may carry, the oldest claims are
/// voted on first, a block voting on a newer one in place of the oldest is
/// invalid, and the rest fall to later blocks. Claims opened in one block are
/// ordered by target.
#[tokio::test]
async fn the_vote_bound_takes_the_oldest_claims_first() {
    let mut nodes = network(3, Some(1), None).await;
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

/// An equivocator's vote counts on the branch that carries it whichever of
/// its twins a node received first, so honest nodes judge the next block on
/// that branch alike.
#[tokio::test]
async fn a_vote_counts_on_its_branch_whichever_twin_arrived_first() {
    let mut nodes = network(3, None, None).await;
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
    assert!(votes(&above_voting).is_empty());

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
/// however far the node's finalized floor has moved: what the block owed is
/// read from votes far below that floor, so none may be dropped.
#[tokio::test]
async fn a_late_block_is_judged_the_same_however_far_the_floor_has_moved() {
    // The claim deadline is an epoch, so a short one keeps the window short.
    let mut nodes = network(4, None, Some(20)).await;
    let target = identity(&nodes[1]);
    let (_, claims) = open_ejection(&mut nodes, 0, std::slice::from_ref(&target)).await;
    let claim = claims[0].clone();

    let voted = until_voting(&mut nodes, 3, own_view).await;
    admit_everywhere(&mut nodes, &voted).await;
    let late_block = create_by_own_view(&mut nodes[3]).await;
    assert!(votes(&late_block).is_empty());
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

    let verdict = nodes[0].add_block(late_block).await.expect("process");
    assert!(
        matches!(verdict, Either::Right(ValidBlock::Valid)),
        "the late block's verdict changed: {verdict:?}"
    );
}
