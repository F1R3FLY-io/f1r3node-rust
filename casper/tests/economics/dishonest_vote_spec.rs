use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::casper::MultiParentCasper;
use casper::rust::economics::bucket_view::Observation;
use casper::rust::economics::dishonest_vote::{spills, Testimony};
use casper::rust::economics::reward::PPM;
use models::rust::casper::protocol::casper_message::{
    ClaimFamily, ClaimId, DishonestVoteEvidence, ProcessedSystemDeploy, SlashEvidence, Statement,
    SystemDeployData,
};
use num_bigint::BigInt;
use rspace_plus_plus::rspace::history::Either;

use super::support::{
    admit_everywhere, call_pos, casting_nay, create, create_by_own_view, dishonest_votes,
    finding_no_overflow, identity, network, state_of, SPILLING_RATE_PPM,
};

/// The claimant equivocates: a block right after its own last one, and a twin
/// at the same sequence number built after every other member has proposed. Two nodes receive the
/// twins in opposite orders, so each credits the one it received first and
/// stores the other as the equivocation. The claimant then builds on the
/// later twin. The overflow the claimant's blocks a node cites prove, as that
/// node's next vote would count it, is never more than that node's view
/// holds: following the claimant's own chain would count the later twin,
/// which the node that received the early one first never credited.
#[tokio::test]
async fn the_cited_blocks_prove_no_more_than_a_view_that_stored_a_twin_as_the_equivocation_holds() {
    let mut nodes = network(4, |pos| {
        pos.leaky_bucket.reward_rate_ppm = SPILLING_RATE_PPM
    })
    .await;
    let claimant = 0;
    let claimant_key = identity(&nodes[claimant]);
    for _ in 0..3 {
        for index in [1, 2, 3, claimant] {
            let block = create_by_own_view(&mut nodes[index]).await;
            admit_everywhere(&mut nodes, &block).await;
        }
    }

    let early = create_by_own_view(&mut nodes[claimant]).await;
    for index in 1..nodes.len() {
        let block = create_by_own_view(&mut nodes[index]).await;
        admit_everywhere(&mut nodes, &block).await;
    }
    let late = create_by_own_view(&mut nodes[claimant]).await;
    assert_eq!(
        early.seq_num, late.seq_num,
        "the twins share a sequence number"
    );

    let (early_first, late_first) = (1, 2);
    for (index, first, second) in [
        (early_first, &early, &late),
        (late_first, &late, &early),
        (3, &late, &early),
    ] {
        let verdict = nodes[index]
            .add_block(first.clone())
            .await
            .expect("process");
        assert!(matches!(verdict, Either::Right(ValidBlock::Valid)));
        let verdict = nodes[index]
            .add_block(second.clone())
            .await
            .expect("process");
        assert!(
            matches!(
                verdict,
                Either::Left(BlockError::Invalid(
                    InvalidBlock::IgnorableEquivocation | InvalidBlock::AdmissibleEquivocation
                ))
            ),
            "node {index} stores the second twin as the equivocation: {verdict:?}"
        );
    }
    let verdict = nodes[claimant]
        .add_block(late.clone())
        .await
        .expect("process");
    assert!(matches!(verdict, Either::Right(ValidBlock::Valid)));

    let reward = nodes[0].casper.chain_parameters().leaky_bucket.reward;
    let spill_of = |hash| {
        let dag = nodes[late_first]
            .block_dag_storage
            .get_representation()
            .expect("dag");
        let observation = Observation::read(
            &dag,
            &dag.lookup_unsafe(hash).expect("held"),
            reward.previous_reach,
        )
        .expect("observation");
        let stake = observation.committee[&claimant_key].clone();
        (observation.reward(&reward) - stake * PPM).max(BigInt::from(0))
    };
    let (late_spill, early_spill) = (spill_of(&late.block_hash), spill_of(&early.block_hash));
    assert!(
        late_spill > early_spill,
        "the later twin acknowledges more members, so it spills more: {late_spill} against \
         {early_spill}"
    );

    let child = create_by_own_view(&mut nodes[claimant]).await;
    admit_everywhere(&mut nodes, &child).await;

    for (index, node) in nodes.iter().enumerate().skip(1) {
        let dag = node.block_dag_storage.get_representation().expect("dag");
        let voter = identity(node);
        let cited = dag
            .latest_message_hash(&claimant_key)
            .expect("a latest block of the claimant");
        let previous = dag
            .latest_message_hash(&voter)
            .expect("a block of the voter");
        let testimony = Testimony {
            voter: &voter,
            cited: Some(&cited),
            previous: Some(&previous),
        };
        let proven: BigInt = spills(&dag, testimony, &claimant_key, &[], 0, &reward)
            .expect("the cited blocks are held")
            .into_iter()
            .map(|spill| spill.spill)
            .sum();
        let held = node
            .casper
            .bucket_view
            .proposal(&identity(node))
            .overflow
            .get(&claimant_key)
            .cloned()
            .expect("the view tracks the claimant");
        assert!(
            proven > BigInt::from(0),
            "node {index}: the blocks it cites prove some overflow"
        );
        assert!(
            proven <= held,
            "node {index}: the blocks it cites prove {proven} where its view holds {held}"
        );
    }
}

/// A proposer whose view finds no overflow still backs a claim the
/// claimant's blocks its own blocks cite prove. A validator whose nay those
/// blocks prove dishonest is slashed on another node's evidence, and that
/// node accuses no one else. Evidence naming a claim the vote block casts no
/// nay on makes the accusing block invalid.
#[tokio::test]
async fn a_nay_its_voters_own_blocks_contradict_is_slashed() {
    let mut nodes = network(4, |pos| {
        pos.leaky_bucket.reward_rate_ppm = SPILLING_RATE_PPM
    })
    .await;
    let (claimant, liar, accuser) = (0, 1, 2);
    let claimant_key = identity(&nodes[claimant]);
    let liar_key = identity(&nodes[liar]);
    for _ in 0..3 {
        for index in [1, 2, 3, claimant] {
            let block = create_by_own_view(&mut nodes[index]).await;
            admit_everywhere(&mut nodes, &block).await;
        }
    }
    let claiming = call_pos(&mut nodes, claimant, "claimOverflow", &["10n"]).await;
    let claim = ClaimId {
        family: ClaimFamily::Overflow,
        target: claimant_key.clone(),
        opened_at: claiming.body.state.block_number,
        proposer: claimant_key.clone(),
    };
    assert!(
        state_of(&nodes[0], &claiming)
            .await
            .claims
            .iter()
            .any(|record| record.claim == claim),
        "the claim opens"
    );

    let mut honest = None;
    for _ in 0..20 {
        let decision = finding_no_overflow(&nodes[liar]);
        let block = create(&mut nodes[liar], decision).await;
        let votes_on_claim = block.body.statements.iter().any(
            |statement| matches!(statement, Statement::Vote { claim: voted, .. } if *voted == claim),
        );
        if votes_on_claim {
            honest = Some(block);
            break;
        }
        admit_everywhere(&mut nodes, &block).await;
        for index in [2, 3, claimant] {
            let block = create_by_own_view(&mut nodes[index]).await;
            admit_everywhere(&mut nodes, &block).await;
        }
    }
    let honest = honest.expect("the liar comes to owe a vote on the claim");
    assert!(
        honest.body.statements.iter().any(|statement| matches!(
            statement,
            Statement::Vote { claim: voted, yea: true, .. } if *voted == claim
        )),
        "a view finding no overflow would refuse the claim, but the liar's proposer backs \
         what its own blocks prove"
    );
    let lying = casting_nay(&mut nodes[liar], &honest, &claim).await;
    admit_everywhere(&mut nodes, &lying).await;

    let accusing = create_by_own_view(&mut nodes[accuser]).await;
    assert_eq!(
        dishonest_votes(&accusing),
        vec![DishonestVoteEvidence {
            vote_block: casper::rust::util::proto_util::block_commitment(&lying),
            claim: claim.clone(),
        }],
        "the accuser slashes the liar's nay, and no one else"
    );

    let mut forged = accusing.clone();
    for deploy in forged.body.system_deploys.iter_mut() {
        if let ProcessedSystemDeploy::Succeeded {
            system_deploy: SystemDeployData::Slash { evidence, .. },
            ..
        } = deploy
        {
            if let SlashEvidence::DishonestVote(vote) = evidence.as_mut() {
                vote.claim.opened_at += 1;
            }
        }
    }
    let forged = super::support::resigned(&nodes[accuser], &forged);
    let verdict = nodes[3].add_block(forged).await.expect("process");
    assert!(
        matches!(
            verdict,
            Either::Left(BlockError::Invalid(InvalidBlock::UnauthorizedSlashDeploy))
        ),
        "evidence naming a claim the block casts no nay on: {verdict:?}"
    );

    admit_everywhere(&mut nodes, &accusing).await;
    let state = state_of(&nodes[0], &accusing).await;
    assert!(
        state
            .bonds
            .iter()
            .any(|bond| bond.validator == liar_key && bond.stake.is_zero()),
        "the liar's bond is slashed"
    );
}
