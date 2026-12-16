use casper::rust::block_status::ValidBlock;
use casper::rust::genesis::contracts::proof_of_stake::ProofOfStake;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ClaimId, ClaimOutcome, ClaimResolution, ProcessedSystemDeploy, SystemDeployData,
};
use models::rust::validator::Validator;
use rspace_plus_plus::rspace::history::Either;

use super::support::{
    admit_everywhere, create, create_by_own_view, finding_drained, identity, invalid_statement,
    lightest, network, open_ejection, own_view, resigned, resolution_of, state_of,
};
use crate::helper::test_node::TestNode;

struct Decided {
    nodes: Vec<TestNode>,
    target: Validator,
    claim: ClaimId,
    /// The first block that resolves the claim, admitted nowhere.
    resolving: BlockMessage,
}

/// A network of four in which a claim to eject the lightest validator has
/// just become decidable: the rest of the committee voted yea on it when
/// `backed`, nay otherwise, and the target nay.
async fn decide_a_claim(backed: bool, adjust: impl FnOnce(&mut ProofOfStake)) -> Decided {
    let mut nodes = network(4, adjust).await;
    let target_index = lightest(&nodes);
    let target = identity(&nodes[target_index]);
    let opener = (target_index + 1) % nodes.len();
    let (_, claims) = open_ejection(&mut nodes, opener, std::slice::from_ref(&target)).await;
    for round in 0..60 {
        let proposer = round % nodes.len();
        let decision = if backed && proposer != target_index {
            finding_drained(&nodes[proposer], std::slice::from_ref(&target))
        } else {
            own_view(&nodes[proposer])
        };
        let block = create(&mut nodes[proposer], decision).await;
        if resolution_of(&block).is_some() {
            return Decided {
                nodes,
                target,
                claim: claims[0].clone(),
                resolving: block,
            };
        }
        admit_everywhere(&mut nodes, &block).await;
    }
    panic!("the claim resolves once a floor shows the votes");
}

fn sender_of(nodes: &[TestNode], block: &BlockMessage) -> usize {
    nodes
        .iter()
        .position(|node| identity(node) == block.sender)
        .expect("the sender runs a node")
}

fn resolutions(data: &SystemDeployData) -> &[ClaimResolution] {
    match data {
        SystemDeployData::ResolveClaims { resolutions, .. } => resolutions,
        other => panic!("not a claim resolution: {other:?}"),
    }
}

/// `block` re-signed by its sender, carrying `resolution` in place of the
/// claim resolution it carries, or none.
fn with_resolution(
    nodes: &[TestNode],
    block: &BlockMessage,
    resolution: Option<ProcessedSystemDeploy>,
) -> BlockMessage {
    let mut changed = block.clone();
    changed.body.system_deploys.retain(|deploy| {
        !matches!(deploy, ProcessedSystemDeploy::Succeeded {
            system_deploy: SystemDeployData::ResolveClaims { .. },
            ..
        })
    });
    if let Some(resolution) = resolution {
        let before_close = changed.body.system_deploys.len() - 1;
        changed.body.system_deploys.insert(before_close, resolution);
    }
    resigned(&nodes[sender_of(nodes, block)], &changed)
}

fn succeeded(data: SystemDeployData) -> Option<ProcessedSystemDeploy> {
    Some(ProcessedSystemDeploy::Succeeded {
        event_list: Vec::new(),
        system_deploy: data,
    })
}

/// A validator the rest of the committee finds drained is ejected once their
/// votes are visible at a floor: the first block whose floor shows them
/// passes the claim, freezes the target from its sequence number at that
/// floor and starts its grace. That block carries exactly what its floor
/// decides: withholding it, reversing it or adding to it is invalid.
#[tokio::test]
async fn a_claim_the_committee_backs_ejects_its_target() {
    let Decided {
        mut nodes,
        target,
        claim,
        resolving,
    } = decide_a_claim(true, |_| {}).await;

    let required = resolution_of(&resolving).expect("resolving").clone();
    let SystemDeployData::ResolveClaims {
        resolutions,
        grace_expiries,
        expiries,
        floor_hash,
        floor_number,
    } = required.clone()
    else {
        unreachable!()
    };
    assert_eq!(resolutions.len(), 1);
    assert_eq!(resolutions[0].claim, claim);
    assert_eq!(resolutions[0].outcome, ClaimOutcome::Pass);
    let from_sequence = resolutions[0]
        .from_sequence
        .expect("a passed ejection carries the target's sequence number");
    assert!(grace_expiries.is_empty() && expiries.is_empty());
    let committed = resolving
        .body
        .state
        .floor
        .as_ref()
        .expect("the block's floor");
    assert_eq!(
        (&floor_hash, floor_number),
        (&committed.floor_hash, committed.floor_number),
        "the resolution names the block's own floor"
    );

    let sender = sender_of(&nodes, &resolving);
    let judge = (sender + 1) % nodes.len();
    let reversed = SystemDeployData::ResolveClaims {
        resolutions: vec![ClaimResolution {
            outcome: ClaimOutcome::Fail,
            from_sequence: None,
            ..resolutions[0].clone()
        }],
        grace_expiries: Vec::new(),
        expiries: Vec::new(),
        floor_hash: floor_hash.clone(),
        floor_number,
    };
    let padded = SystemDeployData::ResolveClaims {
        resolutions: resolutions.clone(),
        grace_expiries: vec![target.clone()],
        expiries: Vec::new(),
        floor_hash,
        floor_number,
    };
    for (case, resolution) in [
        ("withheld", None),
        ("reversed", succeeded(reversed)),
        ("padded", succeeded(padded)),
    ] {
        let forged = with_resolution(&nodes, &resolving, resolution);
        let verdict = nodes[judge].add_block(forged).await.expect("process");
        assert!(invalid_statement(&verdict), "{case}: {verdict:?}");
    }

    admit_everywhere(std::slice::from_mut(&mut nodes[sender]), &resolving).await;
    let state = state_of(&nodes[sender], &resolving).await;
    assert!(
        state
            .grace_ends
            .iter()
            .any(|(ejected, _)| *ejected == target),
        "the target is ejected"
    );
    assert!(
        !state.claims.iter().any(|record| record.claim == claim),
        "the passed claim's slot is cleared"
    );
    let freezes = state
        .freezes
        .iter()
        .find(|(frozen, _)| *frozen == target)
        .map(|(_, intervals)| intervals.clone())
        .expect("the target is frozen");
    assert_eq!(freezes.len(), 1);
    assert_eq!(
        (freezes[0].from, freezes[0].from_sequence),
        (floor_number, from_sequence)
    );
}

/// A claim the committee votes down fails once the nays are visible at a
/// floor: its slot is cleared and its target stays.
#[tokio::test]
async fn a_claim_the_committee_rejects_clears_its_slot() {
    let Decided {
        mut nodes,
        target,
        claim,
        resolving,
    } = decide_a_claim(false, |_| {}).await;

    let required = resolution_of(&resolving).expect("resolving");
    assert_eq!(resolutions(required), &[ClaimResolution {
        claim: claim.clone(),
        outcome: ClaimOutcome::Fail,
        from_sequence: None,
    }]);

    admit_everywhere(&mut nodes, &resolving).await;
    let state = state_of(&nodes[0], &resolving).await;
    assert!(
        !state
            .grace_ends
            .iter()
            .any(|(ejected, _)| *ejected == target),
        "the target is not ejected"
    );
    assert!(
        !state.claims.iter().any(|record| record.claim == claim),
        "the failed claim's slot is cleared"
    );
}

/// Every block whose floor decides a claim carries that decision, so a block
/// above the one that applied it, on a floor that still records the claim,
/// carries it again; the contract passes over the claim it no longer records,
/// and the state is as the first block left it. Once the floor has the
/// resolving block, blocks carry no resolution, and one that carries an
/// empty, a stale or a failed resolution is invalid.
#[tokio::test]
async fn a_resolution_repeated_on_its_floor_changes_nothing() {
    let Decided {
        mut nodes,
        resolving,
        ..
    } = decide_a_claim(true, |_| {}).await;
    admit_everywhere(&mut nodes, &resolving).await;
    let resolved = state_of(&nodes[0], &resolving).await;
    let applied = resolution_of(&resolving).expect("resolving").clone();

    let proposer = (sender_of(&nodes, &resolving) + 1) % nodes.len();
    let repeating = create_by_own_view(&mut nodes[proposer]).await;
    let decided = |data: &SystemDeployData| -> Vec<(ClaimId, ClaimOutcome)> {
        resolutions(data)
            .iter()
            .map(|resolution| (resolution.claim.clone(), resolution.outcome))
            .collect()
    };
    assert_eq!(
        resolution_of(&repeating).map(decided),
        Some(decided(&applied)),
        "the block above carries the same decision"
    );
    admit_everywhere(&mut nodes, &repeating).await;
    let repeated = state_of(&nodes[0], &repeating).await;
    assert_eq!(
        (&repeated.claims, &repeated.grace_ends, &repeated.freezes),
        (&resolved.claims, &resolved.grace_ends, &resolved.freezes),
        "the repeat changes nothing"
    );

    let mut quiet = None;
    for round in 0..40 {
        let index = (proposer + 1 + round) % nodes.len();
        let block = create_by_own_view(&mut nodes[index]).await;
        if resolution_of(&block).is_none() {
            quiet = Some(block);
            break;
        }
        admit_everywhere(&mut nodes, &block).await;
    }
    let quiet = quiet.expect("once the floor has the resolution, none is required");
    let sender = sender_of(&nodes, &quiet);
    let (judge, forged_judge) = ((sender + 1) % nodes.len(), (sender + 2) % nodes.len());
    let verdict = nodes[judge]
        .add_block(quiet.clone())
        .await
        .expect("process");
    assert!(matches!(verdict, Either::Right(ValidBlock::Valid)));

    let SystemDeployData::ResolveClaims {
        floor_hash,
        floor_number,
        ..
    } = &applied
    else {
        unreachable!()
    };
    let empty = SystemDeployData::ResolveClaims {
        resolutions: Vec::new(),
        grace_expiries: Vec::new(),
        expiries: Vec::new(),
        floor_hash: floor_hash.clone(),
        floor_number: *floor_number,
    };
    for (case, resolution) in [
        ("empty", succeeded(empty)),
        ("stale", succeeded(applied.clone())),
    ] {
        let forged = with_resolution(&nodes, &quiet, resolution);
        let verdict = nodes[forged_judge]
            .add_block(forged)
            .await
            .expect("process");
        assert!(invalid_statement(&verdict), "{case}: {verdict:?}");
    }
    let failed = with_resolution(
        &nodes,
        &quiet,
        Some(ProcessedSystemDeploy::Failed {
            event_list: Vec::new(),
            error_msg: "Claim resolution failed unexpectedly".to_string(),
        }),
    );
    let verdict = nodes[forged_judge].add_block(failed).await;
    assert!(
        !matches!(verdict, Ok(Either::Right(ValidBlock::Valid))),
        "a failed system-deploy record does not pass: {verdict:?}"
    );
}

/// Every member votes in its next block, so a claim the whole committee
/// proposes on in turn is decided whatever the parent depth: the depth bounds
/// how far apart a block's parents may sit, not how long a member may go
/// between blocks.
#[tokio::test]
async fn a_claim_voted_on_in_turn_is_decided_at_the_smallest_depth() {
    let Decided {
        claim, resolving, ..
    } = decide_a_claim(true, |pos| pos.max_parent_depth = 1).await;
    let required = resolution_of(&resolving).expect("resolving");
    assert!(resolutions(required)
        .iter()
        .any(|resolution| resolution.claim == claim && resolution.outcome == ClaimOutcome::Pass));
}
