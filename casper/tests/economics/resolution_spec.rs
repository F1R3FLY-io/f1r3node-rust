use casper::rust::block_status::ValidBlock;
use casper::rust::genesis::contracts::proof_of_stake::ProofOfStake;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ClaimId, ClaimOutcome, ClaimResolution, ProcessedSystemDeploy, SystemDeployData,
};
use models::rust::validator::Validator;
use rspace_plus_plus::rspace::history::Either;

use super::support::{
    admit_everywhere, admit_except, create, create_by_own_view, finding_drained, identity,
    lightest, network, open_ejection, own_view, refused, resigned, resolution_of, state_of,
};
use crate::helper::test_node::TestNode;

/// An ejected validator is not expected to propose: its silence no
/// longer holds back the synchrony constraint.
#[tokio::test]
async fn an_ejected_validator_is_not_waited_for() {
    use casper::rust::blocks::proposer::propose_result::CheckProposeConstraintsResult;
    use casper::rust::casper::Casper;

    let mut nodes = network(4, |_| {}).await;
    for index in [0, 1, 2, 3, 0, 1, 2] {
        let block = create_by_own_view(&mut nodes[index]).await;
        admit_everywhere(&mut nodes, &block).await;
    }
    let silent = identity(&nodes[3]);

    let mut snapshot = nodes[0].casper.get_snapshot().await.expect("snapshot");
    snapshot
        .on_chain_state
        .shard_conf
        .synchrony_constraint_threshold = 0.99;
    let validator = nodes[0].validator_id_opt.clone().expect("validator");
    let check = |ejected: std::collections::HashSet<Validator>| {
        let snapshot = snapshot.clone();
        let validator = validator.clone();
        async move {
            casper::rust::synchrony_constraint_checker::check(&snapshot, &validator, &ejected)
                .await
                .expect("check")
        }
    };
    assert!(
        !matches!(
            check(Default::default()).await,
            CheckProposeConstraintsResult::Success
        ),
        "a silent seated validator holds the constraint back"
    );
    let with_ejected = check(std::collections::HashSet::from([silent])).await;
    assert!(
        matches!(with_ejected, CheckProposeConstraintsResult::Success),
        "{with_ejected:?}"
    );
}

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

async fn state_of_hash(
    node: &TestNode,
    hash: &prost::bytes::Bytes,
) -> std::sync::Arc<casper::rust::rholang::runtime::FloorState> {
    node.runtime_manager
        .floor_state(hash)
        .await
        .expect("state read")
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
    let from_hash = resolutions[0]
        .from_hash
        .clone()
        .expect("a passed ejection carries the target's last block at its floor");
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
            from_hash: None,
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
        assert!(refused(&verdict), "{case}: {verdict:?}");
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
        (freezes[0].from, &freezes[0].from_hash),
        (floor_number, &from_hash)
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
        from_hash: None,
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

/// A claim is resolved by one block: the block above it, whose pre-state no
/// longer holds the claim, carries no resolution though its floor still
/// decides it. The claim's vote records, one per member while it was open, go
/// with it. A block that carries an empty, a stale or a failed resolution is
/// refused.
#[tokio::test]
async fn a_claim_is_resolved_by_one_block_and_its_vote_records_go_with_it() {
    let Decided {
        mut nodes,
        claim,
        resolving,
        ..
    } = decide_a_claim(true, |_| {}).await;
    let sender = sender_of(&nodes, &resolving);
    let open = state_of_hash(&nodes[sender], &resolving.body.state.pre_state_hash).await;
    let members: Vec<(ClaimId, Validator)> = open
        .claims
        .iter()
        .find(|record| record.claim == claim)
        .expect("the pre-state holds the claim open")
        .electorate
        .iter()
        .map(|bond| (claim.clone(), bond.validator.clone()))
        .collect();
    let before = nodes[sender]
        .runtime_manager
        .vote_records_held(&resolving.body.state.pre_state_hash, &members)
        .await
        .expect("vote records");
    assert!(
        before.iter().all(|count| *count == 1),
        "an open claim keeps one record per member: {before:?}"
    );
    admit_everywhere(&mut nodes, &resolving).await;
    let after = nodes[sender]
        .runtime_manager
        .vote_records_held(&resolving.body.state.post_state_hash, &members)
        .await
        .expect("vote records");
    assert!(
        after.iter().all(|count| *count == 0),
        "a resolved claim keeps none: {after:?}"
    );
    let applied = resolution_of(&resolving).expect("resolving").clone();

    let proposer = (sender + 1) % nodes.len();
    let quiet = create_by_own_view(&mut nodes[proposer]).await;
    assert!(
        resolution_of(&quiet).is_none(),
        "the block above carries no resolution"
    );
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
        assert!(refused(&verdict), "{case}: {verdict:?}");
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

/// A slash closes the ejection proceedings open against its validator and
/// drops the claim's vote records with it, so no block resolves the claim;
/// votes an earlier floor still shows owed on it are cast and passed over, and
/// every block stays valid.
#[tokio::test]
async fn a_slash_closes_the_claim_against_its_validator() {
    let mut nodes = network(4, |_| {}).await;
    let target_index = lightest(&nodes);
    let target = identity(&nodes[target_index]);
    let opener = (target_index + 1) % nodes.len();
    let (opening, claims) = open_ejection(&mut nodes, opener, std::slice::from_ref(&target)).await;
    let claim = claims[0].clone();
    let members: Vec<(ClaimId, Validator)> = state_of(&nodes[opener], &opening)
        .await
        .claims
        .iter()
        .find(|record| record.claim == claim)
        .expect("the claim is open")
        .electorate
        .iter()
        .map(|bond| (claim.clone(), bond.validator.clone()))
        .collect();

    let first = create_by_own_view(&mut nodes[target_index]).await;
    let shard_id = nodes[target_index].genesis.shard_id.clone();
    let second = nodes[target_index]
        .create_block_unsafe(&[casper::rust::util::construct_deploy::basic_deploy_data(
            7,
            None,
            Some(shard_id),
        )
        .expect("deploy")])
        .await
        .expect("block creation");
    for (index, node) in nodes.iter_mut().enumerate() {
        if index == target_index {
            continue;
        }
        let verdict = node.add_block(first.clone()).await.expect("process");
        assert!(matches!(verdict, Either::Right(ValidBlock::Valid)));
        let verdict = node.add_block(second.clone()).await.expect("process");
        assert!(refused(&verdict), "the second twin: {verdict:?}");
    }

    let slashing = create_by_own_view(&mut nodes[opener]).await;
    let slashed: Vec<Validator> = casper::rust::util::proto_util::slash_evidence_senders(
        casper::rust::util::proto_util::slash_evidence(&slashing),
    )
    .into_values()
    .collect();
    assert_eq!(slashed, vec![target.clone()]);
    admit_except(&mut nodes, target_index, &slashing).await;
    let after = state_of(&nodes[opener], &slashing).await;
    assert!(
        !after.claims.iter().any(|record| record.claim == claim),
        "the slash closes the claim"
    );
    let held = nodes[opener]
        .runtime_manager
        .vote_records_held(&slashing.body.state.post_state_hash, &members)
        .await
        .expect("vote records");
    assert!(
        held.iter().all(|count| *count == 0),
        "and drops its vote records: {held:?}"
    );

    for round in 0..12 {
        let proposer = (opener + round) % nodes.len();
        if proposer == target_index {
            continue;
        }
        let block = create_by_own_view(&mut nodes[proposer]).await;
        assert!(
            !resolution_of(&block).is_some_and(|data| resolutions(data)
                .iter()
                .any(|resolution| resolution.claim == claim)),
            "no block resolves the closed claim"
        );
        admit_except(&mut nodes, target_index, &block).await;
    }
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
