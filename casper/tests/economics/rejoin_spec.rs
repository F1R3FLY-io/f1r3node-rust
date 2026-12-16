use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::util::{construct_deploy, proto_util};
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ClaimFamily, ClaimOutcome, OverflowTestimony, ProcessedSystemDeploy, Rejoin,
    Statement, SystemDeployData,
};
use models::rust::validator::Validator;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::token_amount::TokenAmount;

use super::support::{
    admit_everywhere, admit_except, call_pos, create, create_by_own_view, finding_drained,
    identity, invalid_statement, lightest, network, open_ejection, own_view, resigned,
    resolution_of, state_of,
};
use crate::helper::test_node::TestNode;

/// Proposes round-robin from every node but `skip`, each voting by its own
/// view except that every validator but those in `drained` finds them
/// drained, admitting each block everywhere, until a block carries a claim
/// resolution `wanted` accepts, which is returned unadmitted.
async fn propose_until_unadmitted(
    nodes: &mut [TestNode],
    skip: Option<usize>,
    drained: &[Validator],
    wanted: impl Fn(&SystemDeployData) -> bool,
) -> BlockMessage {
    for round in 0..200 {
        let index = round % nodes.len();
        if Some(index) == skip {
            continue;
        }
        let decision = if drained.contains(&identity(&nodes[index])) {
            own_view(&nodes[index])
        } else {
            finding_drained(&nodes[index], drained)
        };
        let block = create(&mut nodes[index], decision).await;
        if resolution_of(&block).is_some_and(&wanted) {
            return block;
        }
        admit_everywhere(nodes, &block).await;
    }
    panic!("no block carried the resolution");
}

/// The same, admitting the block that carries the resolution everywhere.
async fn propose_until(
    nodes: &mut [TestNode],
    skip: Option<usize>,
    drained: &[Validator],
    wanted: impl Fn(&SystemDeployData) -> bool,
) -> BlockMessage {
    let block = propose_until_unadmitted(nodes, skip, drained, wanted).await;
    admit_everywhere(nodes, &block).await;
    block
}

fn grace_expires(data: &SystemDeployData, target: &Validator) -> bool {
    matches!(data, SystemDeployData::ResolveClaims { grace_expiries, .. }
        if grace_expiries.contains(target))
}

/// The rest of the committee finds `target` drained and ejects it.
async fn eject(nodes: &mut [TestNode], target: usize) {
    let target_key = identity(&nodes[target]);
    let opener = (target + 1) % nodes.len();
    let (_, claims) = open_ejection(nodes, opener, std::slice::from_ref(&target_key)).await;
    let claim = claims[0].clone();
    propose_until(nodes, None, std::slice::from_ref(&target_key), |data| {
        matches!(data, SystemDeployData::ResolveClaims { resolutions, .. }
            if resolutions.iter().any(|r| r.claim == claim && r.outcome == ClaimOutcome::Pass))
    })
    .await;
}

fn sender_of(nodes: &[TestNode], block: &BlockMessage) -> usize {
    nodes
        .iter()
        .position(|node| identity(node) == block.sender)
        .expect("the sender runs a node")
}

/// An ejected validator that asks to rejoin with a topup covering its
/// shortfall is voted back by the electorate that ejected it, pays the topup
/// on success, and is reinstated: its freeze closes at the paying block.
#[tokio::test]
async fn a_rejoin_the_electorate_backs_reinstates_its_validator() {
    let mut nodes = network(4, |_| {}).await;
    let target = lightest(&nodes);
    let target_key = identity(&nodes[target]);
    eject(&mut nodes, target).await;

    let requesting = call_pos(&mut nodes, target, "rejoinFromEjection", &["100n"]).await;
    let opened = state_of(&nodes[0], &requesting).await;
    assert!(
        opened
            .claims
            .iter()
            .any(|record| record.claim.family == ClaimFamily::Rejoin
                && record.claim.target == target_key),
        "the request opens a rejoin claim"
    );

    let resolving = propose_until(&mut nodes, None, &[], |data| {
        matches!(data, SystemDeployData::ResolveClaims { resolutions, .. }
            if resolutions.iter().any(|r| r.claim.family == ClaimFamily::Rejoin
                && r.claim.target == target_key && r.outcome == ClaimOutcome::Pass))
    })
    .await;
    let state = state_of(&nodes[0], &resolving).await;
    assert!(
        !state
            .grace_ends
            .iter()
            .any(|(ejected, _)| *ejected == target_key),
        "the validator is reinstated"
    );
    let paid = Some(Rejoin {
        at: resolving.body.state.block_number,
        topup: 100.into(),
    });
    assert!(
        state
            .freezes
            .iter()
            .any(|(frozen, intervals)| *frozen == target_key
                && intervals.iter().any(|interval| interval.rejoin == paid)),
        "the paid rejoin closes the freeze at its block: {:?}",
        state.freezes
    );
}

/// A validator that does not rejoin within its grace is slashed by the first
/// block whose floor is past it, and a block that withholds the expiry is
/// invalid.
#[tokio::test]
async fn an_ejected_validator_is_slashed_when_its_grace_ends() {
    let mut nodes = network(4, |pos| pos.epoch_length = 10).await;
    let target = lightest(&nodes);
    let target_key = identity(&nodes[target]);
    eject(&mut nodes, target).await;

    let expiring = propose_until_unadmitted(&mut nodes, Some(target), &[], |data| {
        grace_expires(data, &target_key)
    })
    .await;
    let sender = sender_of(&nodes, &expiring);
    let judge = (0..nodes.len())
        .find(|index| *index != sender && *index != target)
        .expect("a judge");
    let mut withheld = expiring.clone();
    for deploy in withheld.body.system_deploys.iter_mut() {
        if let ProcessedSystemDeploy::Succeeded {
            system_deploy: SystemDeployData::ResolveClaims { grace_expiries, .. },
            ..
        } = deploy
        {
            grace_expiries.retain(|expired| *expired != target_key);
        }
    }
    let withheld = resigned(&nodes[sender], &withheld);
    let verdict = nodes[judge].add_block(withheld).await.expect("process");
    assert!(invalid_statement(&verdict), "withheld: {verdict:?}");

    admit_except(&mut nodes, judge, &expiring).await;
    let state = state_of(&nodes[sender], &expiring).await;
    assert!(
        !state
            .grace_ends
            .iter()
            .any(|(ejected, _)| *ejected == target_key),
        "the ejection is closed"
    );
    assert!(
        state
            .bonds
            .iter()
            .any(|bond| bond.validator == target_key && bond.stake == 0.into()),
        "the validator's bond is slashed"
    );
}

/// A block that slashes an ejected validator as its floor passes the
/// validator's grace still carries the grace expiry its floor requires; the
/// slash runs first and closes the ejection, so the contract passes over the
/// expiry, and the block is valid everywhere.
#[tokio::test]
async fn a_block_slashing_an_ejected_validator_as_its_grace_ends_passes_over_the_expiry() {
    let mut nodes = network(4, |pos| {
        pos.epoch_length = 10;
        for validator in pos.validators.iter_mut() {
            validator.stake = 100.into();
        }
    })
    .await;
    let target = lightest(&nodes);
    let target_key = identity(&nodes[target]);
    eject(&mut nodes, target).await;

    let due = propose_until_unadmitted(&mut nodes, Some(target), &[], |data| {
        grace_expires(data, &target_key)
    })
    .await;
    let proposer = sender_of(&nodes, &due);

    let first = create_by_own_view(&mut nodes[target]).await;
    let shard_id = nodes[target].genesis.shard_id.clone();
    let second = nodes[target]
        .create_block_unsafe(&[
            construct_deploy::basic_deploy_data(7, None, Some(shard_id)).expect("deploy")
        ])
        .await
        .expect("block creation");
    assert_eq!(first.seq_num, second.seq_num);
    for (index, node) in nodes.iter_mut().enumerate() {
        if index == target {
            continue;
        }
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
    }

    let slashing = create_by_own_view(&mut nodes[proposer]).await;
    let slashed: Vec<Validator> =
        proto_util::slash_evidence_senders(proto_util::slash_evidence(&slashing))
            .into_values()
            .collect();
    assert_eq!(
        slashed,
        vec![target_key.clone()],
        "the block slashes the target"
    );
    assert!(
        resolution_of(&slashing).is_some_and(|data| grace_expires(data, &target_key)),
        "the block still carries the expiry its floor requires"
    );
    admit_except(&mut nodes, target, &slashing).await;
    let state = state_of(&nodes[proposer], &slashing).await;
    assert!(
        !state
            .grace_ends
            .iter()
            .any(|(ejected, _)| *ejected == target_key),
        "the ejection is closed"
    );
    assert!(
        state
            .bonds
            .iter()
            .any(|bond| bond.validator == target_key && bond.stake == 0.into()),
        "the target is slashed"
    );
}

/// A nay on an overflow claim records what the voting block's floor shows of
/// the claimant, and a block whose nay records anything else, or nothing, is
/// invalid.
#[tokio::test]
async fn a_nay_on_an_overflow_claim_records_what_its_floor_shows() {
    let mut nodes = network(4, |_| {}).await;
    let claimant = lightest(&nodes);
    let claimant_key = identity(&nodes[claimant]);
    call_pos(&mut nodes, claimant, "claimOverflow", &["10n"]).await;

    let voter = (claimant + 2) % nodes.len();
    let on_the_claim = |statement: &Statement| {
        matches!(statement, Statement::Vote { claim, .. }
            if claim.family == ClaimFamily::Overflow && claim.target == claimant_key)
    };
    let mut voting = None;
    for round in 0..40 {
        let index = (claimant + 1 + round) % nodes.len();
        let block = create_by_own_view(&mut nodes[index]).await;
        if index == voter && block.body.statements.iter().any(on_the_claim) {
            voting = Some(block);
            break;
        }
        admit_everywhere(&mut nodes, &block).await;
    }
    let voting = voting.expect("the voter comes to owe a vote on the claim");
    let Some(Statement::Vote { yea, testimony, .. }) = voting
        .body
        .statements
        .iter()
        .find(|s| on_the_claim(s))
        .cloned()
    else {
        unreachable!()
    };
    assert!(!yea, "nothing has been earned, so the claim is refused");
    let floor = voting.body.state.floor.as_ref().expect("the block's floor");
    let testimony = testimony.expect("a nay on an overflow claim carries testimony");
    assert_eq!(testimony, OverflowTestimony {
        amount: 10.into(),
        floor_number: floor.floor_number,
        claimed_total: 0.into(),
        freezes: Vec::new(),
    });

    let forge = |carried: Option<OverflowTestimony>| {
        let mut forged = voting.clone();
        for statement in forged.body.statements.iter_mut() {
            if on_the_claim(statement) {
                if let Statement::Vote { testimony, .. } = statement {
                    *testimony = carried.clone();
                }
            }
        }
        resigned(&nodes[voter], &forged)
    };
    let forged = [
        (
            "a total the floor does not show",
            forge(Some(OverflowTestimony {
                claimed_total: TokenAmount::new(testimony.claimed_total.to_bigint() + 1)
                    .expect("a token amount"),
                ..testimony.clone()
            })),
        ),
        ("no testimony", forge(None)),
    ];
    let judge = (voter + 1) % nodes.len();
    for (what, forged) in forged {
        let verdict = nodes[judge].add_block(forged).await.expect("process");
        assert!(
            invalid_statement(&verdict),
            "a nay carrying {what}: {verdict:?}"
        );
    }
}
