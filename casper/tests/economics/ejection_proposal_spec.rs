use casper::rust::casper::Casper;
use casper::rust::economics::bucket_view::LeakyBucketProposal;
use models::rust::casper::protocol::casper_message::{BlockMessage, ClaimFamily, ProcessedDeploy};
use models::rust::validator::Validator;
use rspace_plus_plus::rspace::history::Either;

use super::support::{
    admit_everywhere, call_pos, create, create_by_own_view, fund_validators, identity, lightest,
    network, open_ejection, own_view, request_ejections, state_of,
};
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

/// Three funded nodes of a genesis that bonds four validators, so two
/// proposers have two seated validators other than themselves to target.
async fn three_of_four() -> (Vec<TestNode>, Vec<Validator>) {
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    fund_validators(&mut parameters.2);
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let validators: Vec<Validator> = genesis
        .validator_pks()
        .iter()
        .map(|pk| prost::bytes::Bytes::copy_from_slice(&pk.bytes))
        .collect();
    let nodes = TestNode::create_network(genesis, 3, Some(0.0), None, None, None)
        .await
        .expect("network");
    (nodes, validators)
}

/// The ejection requests `block` carries.
fn ejection_deploys(block: &BlockMessage) -> Vec<&ProcessedDeploy> {
    block
        .body
        .deploys
        .iter()
        .filter(|deploy| deploy.deploy.data.term.contains("\"ejectValidator\""))
        .collect()
}

async fn admits(node: &mut TestNode, block: &BlockMessage) -> bool {
    let verdict = node.add_block(block.clone()).await.expect("process");
    matches!(verdict, Either::Right(_))
}

/// A block from `node` carrying its request to eject one of `targets`.
async fn create_offering(node: &mut TestNode, targets: &[Validator]) -> BlockMessage {
    request_ejections(node, targets).await;
    create(node, LeakyBucketProposal::abstaining().fixed()).await
}

/// The targets of the ejection claims `block` opened, in identity order.
async fn ejections(node: &TestNode, block: &BlockMessage) -> Vec<Validator> {
    let mut opened: Vec<Validator> = state_of(node, block)
        .await
        .claims
        .iter()
        .filter(|record| {
            record.claim.family == ClaimFamily::Eject
                && record.claim.opened_at == block.body.state.block_number
        })
        .map(|record| record.claim.target.clone())
        .collect();
    opened.sort();
    opened
}

/// The ejection requests waiting in `node`'s pool.
fn pooled_requests(node: &TestNode) -> usize {
    node.deploy_storage
        .read_all()
        .expect("pool")
        .into_iter()
        .filter(|deploy| deploy.data.term.contains("\"ejectValidator\""))
        .count()
}

/// A node asks once for each target while its request waits, and withdraws
/// the request once its floor holds another validator's claim against the
/// target open.
#[tokio::test]
async fn a_waiting_request_is_not_repeated_and_is_withdrawn_once_a_claim_opens() {
    let mut nodes = network(3, |_| {}).await;
    let target = identity(&nodes[2]);

    request_ejections(&nodes[0], std::slice::from_ref(&target)).await;
    request_ejections(&nodes[0], std::slice::from_ref(&target)).await;
    assert_eq!(pooled_requests(&nodes[0]), 1, "asked once");

    open_ejection(&mut nodes, 1, std::slice::from_ref(&target)).await;
    let mut rounds = 0;
    while !nodes[0].casper.bucket_view.ejection_claim_open(&target) {
        assert!(rounds < 12, "the floor comes to hold the claim");
        let block = create_by_own_view(&mut nodes[1 + rounds % 2]).await;
        admit_everywhere(&mut nodes, &block).await;
        rounds += 1;
    }

    request_ejections(&nodes[0], std::slice::from_ref(&target)).await;
    assert_eq!(
        pooled_requests(&nodes[0]),
        0,
        "the waiting request is withdrawn"
    );
}

/// A request waiting in the pool survives a restart, and the restarted node
/// does not ask for the same ejection again.
#[tokio::test]
async fn a_restarted_node_does_not_repeat_a_waiting_request() {
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(3));
    fund_validators(&mut parameters.2);
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis.clone(), 3, Some(0.0), None, None, None)
        .await
        .expect("network");
    let target = identity(&nodes[2]);
    request_ejections(&nodes[0], std::slice::from_ref(&target)).await;
    assert_eq!(pooled_requests(&nodes[0]), 1);

    let restarted = nodes.remove(0).reopen(&genesis).await;
    request_ejections(&restarted, std::slice::from_ref(&target)).await;
    assert_eq!(
        pooled_requests(&restarted),
        1,
        "asked once across the restart"
    );
}

/// A view can be stale, so a request the contract refuses opens nothing, and
/// the requester takes its targets in turn, so a refused one does not hold
/// back an acceptable one.
#[tokio::test]
async fn refused_ejection_requests_open_nothing() {
    let mut nodes = network(3, |_| {}).await;

    let stranger: Validator = prost::bytes::Bytes::from(vec![9u8; 65]);
    let first = create_offering(&mut nodes[0], std::slice::from_ref(&stranger)).await;
    assert!(
        ejections(&nodes[0], &first).await.is_empty(),
        "an unseated target is refused"
    );
    admit_everywhere(&mut nodes, &first).await;

    let target = identity(&nodes[2]);
    let opening = create_offering(&mut nodes[0], std::slice::from_ref(&target)).await;
    assert_eq!(ejections(&nodes[0], &opening).await, vec![target.clone()]);
    admit_everywhere(&mut nodes, &opening).await;

    // An unseated target, one already under proceedings, an acceptable one
    // and the requester itself: one request a block, in turn, and only the
    // acceptable one opens.
    let other = identity(&nodes[0]);
    let own = identity(&nodes[1]);
    let offered = [stranger, target, other.clone(), own];
    let mut opened = Vec::new();
    for _ in 0..3 {
        let block = create_offering(&mut nodes[1], &offered).await;
        opened.extend(ejections(&nodes[1], &block).await);
        admit_everywhere(&mut nodes, &block).await;
    }
    assert_eq!(opened, vec![other]);
}

/// A validator asks to eject two targets one request at a time, each an
/// ordinary deploy paid at the chain's minimum price; every node replays
/// them, and a block merging the second as a secondary parent keeps both
/// claims.
#[tokio::test]
async fn paid_ejections_replay_on_every_node_and_survive_a_merge() {
    let mut nodes = network(4, |pos| pos.min_phlo_price = 1.into()).await;
    let accuser = lightest(&nodes);
    let stake_of = |validator: &Validator| {
        nodes[0]
            .genesis
            .body
            .state
            .bonds
            .iter()
            .find(|bond| bond.validator == *validator)
            .expect("bonded")
            .stake
            .clone()
    };
    let heavy = (0..nodes.len())
        .max_by_key(|index| stake_of(&identity(&nodes[*index])))
        .expect("nodes");
    let targets: Vec<Validator> = (0..nodes.len())
        .filter(|index| *index != accuser && *index != heavy)
        .map(|index| identity(&nodes[index]))
        .collect();
    assert_eq!(targets.len(), 2);

    let mut expected = targets.clone();
    expected.sort();
    let first = create_offering(&mut nodes[accuser], &targets).await;
    admit_everywhere(&mut nodes, &first).await;
    let accusing = create_offering(&mut nodes[accuser], &targets).await;
    for (block, target) in [(&first, &expected[0]), (&accusing, &expected[1])] {
        assert_eq!(
            ejections(&nodes[accuser], block).await,
            vec![target.clone()],
            "each block opens the next target"
        );
        let requests = ejection_deploys(block);
        assert_eq!(requests.len(), 1, "one request at a time");
        assert_eq!(requests[0].deploy.pk.bytes, identity(&nodes[accuser]));
        assert_eq!(
            requests[0].deploy.data.phlo_price,
            1.into(),
            "at the chain's minimum price"
        );
        assert!(
            !requests[0].is_failed && requests[0].cost.cost > 0,
            "the request runs and is paid for"
        );
    }
    let sibling = create_by_own_view(&mut nodes[heavy]).await;
    admit_everywhere(&mut nodes, &accusing).await;
    admit_everywhere(&mut nodes, &sibling).await;

    let child_proposer = (0..nodes.len())
        .find(|index| *index != accuser && *index != heavy)
        .expect("a third node");
    let child = create_by_own_view(&mut nodes[child_proposer]).await;
    assert_eq!(
        child.header.parents_hash_list.first(),
        Some(&sibling.block_hash),
        "the heavier sibling is the main parent"
    );
    assert!(child
        .header
        .parents_hash_list
        .contains(&accusing.block_hash));
    admit_everywhere(&mut nodes, &child).await;
    let state = state_of(&nodes[0], &child).await;
    for target in &targets {
        assert!(
            state
                .claims
                .iter()
                .any(|record| record.claim.family == ClaimFamily::Eject
                    && record.claim.target == *target),
            "both claims survive the merge"
        );
    }
}

/// A vault that covers one opening, asked to eject two validators, opens one
/// claim rather than splitting itself between two requests that both run
/// out.
#[tokio::test]
async fn a_vault_that_covers_one_opening_opens_a_claim() {
    let mut nodes = network(4, |pos| pos.min_phlo_price = 1.into()).await;
    let accuser = lightest(&nodes);
    let targets: Vec<Validator> = (0..nodes.len())
        .filter(|index| *index != accuser)
        .take(2)
        .map(|index| identity(&nodes[index]))
        .collect();
    let measuring = create_offering(&mut nodes[accuser], &targets[..1]).await;
    let cost = ejection_deploys(&measuring)[0].cost.cost;

    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(4));
    parameters.2.proof_of_stake.min_phlo_price = 1.into();
    fund_validators(&mut parameters.2);
    let lightest_key = parameters
        .2
        .proof_of_stake
        .validators
        .iter()
        .min_by_key(|validator| validator.stake.clone())
        .expect("validators")
        .pk
        .clone();
    let vault = rholang::rust::interpreter::util::vault_address::VaultAddress::from_public_key(
        &lightest_key,
    )
    .expect("vault");
    for funded in parameters.2.vaults.iter_mut() {
        if funded.vault_address == vault {
            funded.initial_balance = (cost * 3 / 2).into();
        }
    }
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis, 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    let accuser = nodes
        .iter()
        .position(|node| identity(node).as_ref() == lightest_key.bytes.as_ref())
        .expect("the lightest validator runs a node");
    let targets: Vec<Validator> = (0..nodes.len())
        .filter(|index| *index != accuser)
        .take(2)
        .map(|index| identity(&nodes[index]))
        .collect();
    let accusing = create_offering(&mut nodes[accuser], &targets).await;
    let requests = ejection_deploys(&accusing);
    assert_eq!(requests.len(), 1, "one request at a time");
    assert!(!requests[0].is_failed, "the request is funded");
    assert_eq!(ejections(&nodes[accuser], &accusing).await.len(), 1);
}

/// A validator whose vault cannot pay asks for no ejection.
#[tokio::test]
async fn a_validator_that_cannot_pay_requests_no_ejection() {
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(4));
    parameters.2.proof_of_stake.min_phlo_price = 1.into();
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis, 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    let target = identity(&nodes[1]);
    let offering = create_offering(&mut nodes[0], std::slice::from_ref(&target)).await;
    assert!(ejection_deploys(&offering).is_empty());
    assert!(
        ejections(&nodes[0], &offering).await.is_empty(),
        "an unfunded validator opens nothing"
    );
    admit_everywhere(&mut nodes, &offering).await;
}

/// A withdrawing validator's floor can drop it from its own block's committee
/// while its main parent's committee still seats it, so it may still propose.
/// That block holds back its waiting ejection request, which the contract
/// would refuse there and charge for.
#[tokio::test]
async fn a_proposer_outside_its_own_committee_holds_back_its_ejection_request() {
    let mut nodes = network(4, |pos| pos.epoch_length = 10).await;
    let size = nodes.len();
    let (leaving, target) = (0usize, 1usize);
    let leaving_key = identity(&nodes[leaving]);
    let target_key = identity(&nodes[target]);
    call_pos(&mut nodes, leaving, "withdraw", &[]).await;

    for round in 0..60 {
        let block = create_by_own_view(&mut nodes[1 + round % (size - 1)]).await;
        admit_everywhere(&mut nodes, &block).await;

        request_ejections(&nodes[leaving], std::slice::from_ref(&target_key)).await;
        let snapshot = nodes[leaving]
            .casper
            .get_snapshot()
            .await
            .expect("snapshot");
        assert!(
            snapshot
                .on_chain_state
                .bonds_map
                .get(&leaving_key)
                .is_some_and(|stake| *stake > num_bigint::BigInt::from(0)),
            "the main parent dropped the validator before its own committee did"
        );
        let decision = own_view(&nodes[leaving]);
        let candidate = create(&mut nodes[leaving], decision).await;
        let seated = candidate
            .body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == leaving_key && !bond.stake.is_zero());
        if seated {
            continue;
        }

        assert!(
            ejection_deploys(&candidate).is_empty(),
            "the request is held back"
        );
        assert_eq!(
            pooled_requests(&nodes[leaving]),
            1,
            "and still waits in the pool"
        );
        assert!(
            admits(&mut nodes[2], &candidate).await,
            "the block is valid"
        );
        return;
    }
    panic!("the validator's own committee never dropped it");
}

/// Sibling blocks that each open proceedings both write the PoS state, so a
/// block merging them keeps one claim while both blocks stay accepted.
#[tokio::test]
async fn merging_sibling_ejections_keeps_one_claim() {
    let (mut nodes, validators) = three_of_four().await;
    let proposers = [identity(&nodes[0]), identity(&nodes[1])];
    let targets: Vec<Validator> = validators
        .iter()
        .filter(|validator| !proposers.contains(validator))
        .cloned()
        .collect();
    assert!(targets.len() >= 2, "two seated non-proposers to target");

    let left = create_offering(&mut nodes[0], &targets[..1]).await;
    let right = create_offering(&mut nodes[1], &targets[1..2]).await;
    assert_eq!(ejections(&nodes[0], &left).await, targets[..1].to_vec());
    assert_eq!(ejections(&nodes[1], &right).await, targets[1..2].to_vec());

    for block in [&left, &right] {
        assert!(admits(&mut nodes[2], block).await);
    }
    let merge = create_offering(&mut nodes[2], &[]).await;
    assert_eq!(
        merge.header.parents_hash_list.len(),
        2,
        "the merge cites both siblings"
    );
    assert!(admits(&mut nodes[2], &merge).await);

    let state = &merge.body.state.post_state_hash;
    let runtime_manager = &nodes[2].runtime_manager;
    let floor = runtime_manager
        .floor_state(state)
        .await
        .expect("floor state");
    assert_eq!(
        floor.claims.len(),
        1,
        "one of the two claims survives the merge"
    );
    assert!(targets[..2].contains(&floor.claims[0].claim.target));

    // The combined read answers what the separate reads answer.
    assert_eq!(
        floor.bonds,
        runtime_manager.compute_bonds(state).await.expect("bonds")
    );
    assert_eq!(
        floor.active_validators,
        runtime_manager
            .get_active_validators(state)
            .await
            .expect("active")
    );
}

/// Whether `block` resolves or expires `claim`.
fn closes(
    block: &BlockMessage,
    claim: &models::rust::casper::protocol::casper_message::ClaimId,
) -> bool {
    matches!(
        super::support::resolution_of(block),
        Some(models::rust::casper::protocol::casper_message::SystemDeployData::ResolveClaims {
            resolutions,
            expiries,
            ..
        }) if resolutions.iter().any(|resolution| resolution.claim == *claim)
            || expiries.contains(claim)
    )
}

/// What a block's floor records, its pre-state still holds: merges reject
/// only chains above the floor, so a claim recorded at the floor survives
/// into every later block until a block in its ancestry resolves or expires
/// it.
#[tokio::test]
async fn every_claim_at_a_blocks_floor_is_in_its_pre_state() {
    let (mut nodes, validators) = three_of_four().await;

    // Sibling blocks that each open a claim, so their PoS writes conflict.
    let mut blocks = Vec::new();
    for (index, node) in nodes.iter_mut().enumerate() {
        let own = identity(node);
        let target = validators
            .iter()
            .filter(|validator| **validator != own)
            .nth(index)
            .expect("a target")
            .clone();
        blocks.push(create_offering(node, &[target]).await);
    }
    for block in &blocks {
        for node in nodes.iter_mut() {
            node.add_block(block.clone()).await.expect("process");
        }
    }
    for round in 0..12 {
        let index = round % nodes.len();
        let block = create_offering(&mut nodes[index], &[]).await;
        for node in nodes.iter_mut() {
            assert!(admits(node, &block).await);
        }
        blocks.push(block);
    }

    let ftt = casper::rust::safety::clique_oracle::FtThreshold::from_ppm(
        nodes[0]
            .casper
            .get_snapshot()
            .await
            .expect("snapshot")
            .on_chain_state
            .chain
            .fault_tolerance_threshold_ppm,
    );
    let mut checked_nonempty = 0;
    for block in &blocks {
        let snapshot = nodes[0].casper.get_snapshot().await.expect("snapshot");
        let latest_messages = block
            .justifications
            .iter()
            .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
            .collect();
        let floor = casper::rust::finality::floor_context::FloorContext::derive(
            &snapshot.dag,
            &nodes[0].block_store,
            &block.header.parents_hash_list,
            &latest_messages,
            ftt,
        )
        .await
        .expect("floor");
        let runtime_manager = &nodes[0].runtime_manager;
        let at_floor = runtime_manager
            .floor_state(&floor.floor_state)
            .await
            .expect("floor read")
            .claims
            .clone();
        let at_pre_state = runtime_manager
            .floor_state(&block.body.state.pre_state_hash)
            .await
            .expect("pre-state read")
            .claims
            .clone();
        for record in &at_floor {
            let closed_above = blocks.iter().any(|other| {
                closes(other, &record.claim)
                    && block.header.parents_hash_list.iter().any(|parent| {
                        *parent == other.block_hash
                            || snapshot
                                .dag
                                .is_dag_ancestor(&other.block_hash, parent)
                                .expect("ancestry")
                    })
            });
            assert!(
                at_pre_state.contains(record) || closed_above,
                "block {} lost {record:?} recorded at its floor {}",
                block.body.state.block_number,
                floor.floor.block_number
            );
        }
        if !at_floor.is_empty() {
            checked_nonempty += 1;
        }
    }
    assert!(
        checked_nonempty > 0,
        "no floor carried a claim, so the property was never exercised"
    );
}
