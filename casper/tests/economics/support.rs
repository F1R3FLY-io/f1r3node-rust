use std::collections::HashSet;
use std::sync::Arc;

use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::blocks::proposer::block_creator;
use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::blocks::proposer::proposer::DeploySelection;
use casper::rust::casper::{Casper, MultiParentCasper};
use casper::rust::economics::bucket_view::{LeakyBucketDecision, LeakyBucketProposal};
use casper::rust::genesis::contracts::proof_of_stake::ProofOfStake;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::rholang::runtime::FloorState;
use casper::rust::util::construct_deploy;
use crypto::rust::signatures::signed::Signed;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ClaimFamily, ClaimId, DeployData, DishonestVoteEvidence, OverflowTestimony,
    ProcessedSystemDeploy, SlashEvidence, Statement, SystemDeployData,
};
use models::rust::validator::Validator;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::block_util::resign_block;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

/// A network of `size` funded validators that may propose empty blocks, its
/// genesis proof-of-stake parameters changed by `adjust`.
pub async fn network(size: usize, adjust: impl FnOnce(&mut ProofOfStake)) -> Vec<TestNode> {
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(size));
    fund_validators(&mut parameters.2);
    adjust(&mut parameters.2.proof_of_stake);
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

/// The node of the validator with the least stake.
pub fn lightest(nodes: &[TestNode]) -> usize {
    let bonds = &nodes[0].genesis.body.state.bonds;
    nodes
        .iter()
        .enumerate()
        .min_by_key(|(_, node)| {
            bonds
                .iter()
                .find(|bond| bond.validator == identity(node))
                .expect("every node is bonded at genesis")
                .stake
                .clone()
        })
        .map(|(index, _)| index)
        .expect("a network has nodes")
}

/// Funds every genesis validator's vault, which the default genesis leaves
/// empty, so validators can pay for their own deploys.
pub fn fund_validators(genesis: &mut Genesis) {
    let validator_vaults: Vec<rholang::rust::interpreter::util::vault_address::VaultAddress> =
        genesis
            .proof_of_stake
            .validators
            .iter()
            .map(|validator| {
                rholang::rust::interpreter::util::vault_address::VaultAddress::from_public_key(
                    &validator.pk,
                )
                .expect("vault address")
            })
            .collect();
    for vault in genesis.vaults.iter_mut() {
        if validator_vaults.contains(&vault.vault_address) {
            vault.initial_balance = 1_000_000.into();
        }
    }
}

pub fn identity(node: &TestNode) -> Validator {
    prost::bytes::Bytes::copy_from_slice(
        &node
            .validator_id_opt
            .as_ref()
            .expect("validator")
            .public_key
            .bytes,
    )
}

/// Every node that does not hold `block` admits it as valid, then runs a
/// finalizer cycle.
pub async fn admit_everywhere(nodes: &mut [TestNode], block: &BlockMessage) {
    for node in nodes.iter_mut() {
        if !node.contains(&block.block_hash) {
            let verdict = node
                .add_block(block.clone())
                .await
                .expect("block processing");
            assert!(
                matches!(verdict, Either::Right(_)),
                "block #{} is valid, got {verdict:?}",
                block.body.state.block_number
            );
        }
        node.casper.finalize().await.expect("finalization");
    }
}

/// `block` re-signed by `node`'s key after its contents were changed.
pub fn resigned(node: &TestNode, block: &BlockMessage) -> BlockMessage {
    resign_block(
        block,
        &node
            .validator_id_opt
            .as_ref()
            .expect("validator")
            .private_key,
    )
}

/// A block from `node`, carrying no deploys, whose votes `decision` decides.
pub async fn create(node: &mut TestNode, decision: LeakyBucketDecision) -> BlockMessage {
    let snapshot = node.casper.get_snapshot().await.expect("snapshot");
    let validator = node.casper.get_validator().expect("validator");
    match block_creator::create(
        &snapshot,
        &validator,
        None,
        node.deploy_storage.clone(),
        node.rejected_deploy_buffer.clone(),
        &node.runtime_manager,
        &mut node.block_store,
        DeploySelection::StandardAllowEmpty,
        decision,
    )
    .await
    .expect("block creation")
    {
        BlockCreatorResult::Created(block, ..) => block,
        other => panic!("expected a created block, got {other:?}"),
    }
}

/// A block from `node`, carrying no deploys, that votes by its own view.
pub async fn create_by_own_view(node: &mut TestNode) -> BlockMessage {
    let decision = own_view(node);
    create(node, decision).await
}

/// A block from `node` built as its proposer builds one: it first asks for
/// the ejection its view offers, then votes by its own view.
pub async fn propose_by_own_view(node: &mut TestNode) -> BlockMessage {
    let snapshot = node.casper.get_snapshot().await.expect("snapshot");
    node.casper
        .request_ejections(&snapshot)
        .await
        .expect("ejection requests");
    create_by_own_view(node).await
}

/// Admits to `node`'s pool its request to eject one of `targets`.
pub async fn request_ejections(node: &TestNode, targets: &[Validator]) {
    let snapshot = node.casper.get_snapshot().await.expect("snapshot");
    node.casper
        .request_ejections_of(&snapshot, targets)
        .await
        .expect("ejection requests");
}

/// `node`'s own view, as its proposer decides.
pub fn own_view(node: &TestNode) -> LeakyBucketDecision {
    node.casper.bucket_view.decision(identity(node))
}

/// `node`'s own view, except that it finds `drained` drained, so it votes yea
/// on ejecting each of them.
pub fn finding_drained(node: &TestNode, drained: &[Validator]) -> LeakyBucketDecision {
    let own = own_view(node);
    let drained: HashSet<Validator> = drained.iter().cloned().collect();
    Arc::new(move |knowledge| LeakyBucketProposal {
        drained: drained.clone(),
        ..own(knowledge)
    })
}

/// A deploy signed by `node`'s key that calls the PoS `method` with the
/// deployer's identity, then `arguments`.
pub fn pos_deploy(
    node: &TestNode,
    method: &str,
    arguments: &[&str],
    timestamp: i64,
) -> Signed<DeployData> {
    let arguments: String = arguments
        .iter()
        .map(|argument| format!(", {argument}"))
        .collect();
    construct_deploy::source_deploy(
        format!(
            r#"new rl(`rho:registry:lookup`), posCh, deployerId(`rho:system:deployerId`), ret in {{
                 rl!(`rho:system:pos`, *posCh) |
                 for (@(_, pos) <- posCh) {{
                   @pos!("{method}", *deployerId{arguments}, *ret)
                 }}
               }}"#
        ),
        timestamp,
        Some(500_000),
        None,
        Some(
            node.validator_id_opt
                .as_ref()
                .expect("validator")
                .private_key
                .clone(),
        ),
        None,
        Some(node.genesis.shard_id.clone()),
    )
    .expect("PoS deploy")
}

/// A block from `caller` whose one deploy calls the PoS `method`, admitted
/// everywhere.
pub async fn call_pos(
    nodes: &mut [TestNode],
    caller: usize,
    method: &str,
    arguments: &[&str],
) -> BlockMessage {
    let deploy = pos_deploy(&nodes[caller], method, arguments, 1);
    let block = nodes[caller]
        .create_block_unsafe(&[deploy])
        .await
        .expect("block creation");
    admit_everywhere(nodes, &block).await;
    block
}

/// A block from `opener`, admitted everywhere, whose deploy opens ejection
/// proceedings against `target`, and the claim it opens.
pub async fn open_ejection(
    nodes: &mut [TestNode],
    opener: usize,
    targets: &[Validator],
) -> (BlockMessage, Vec<ClaimId>) {
    let deploys: Vec<_> = targets
        .iter()
        .enumerate()
        .map(|(index, target)| {
            pos_deploy(
                &nodes[opener],
                "ejectValidator",
                &[&format!(r#""{}".hexToBytes()"#, hex::encode(target))],
                1 + index as i64,
            )
        })
        .collect();
    let block = nodes[opener]
        .create_block_unsafe(&deploys)
        .await
        .expect("block creation");
    admit_everywhere(nodes, &block).await;
    let opened = state_of(&nodes[opener], &block).await;
    let claims: Vec<ClaimId> = targets
        .iter()
        .map(|target| ClaimId {
            family: ClaimFamily::Eject,
            target: target.clone(),
            opened_at: block.body.state.block_number,
            proposer: identity(&nodes[opener]),
        })
        .collect();
    for claim in &claims {
        assert!(
            opened.claims.iter().any(|record| record.claim == *claim),
            "the block opens {claim:?}"
        );
    }
    (block, claims)
}

/// The votes `block` carries, in order.
pub fn votes(block: &BlockMessage) -> Vec<(ClaimId, bool, Option<OverflowTestimony>)> {
    block
        .body
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Statement::Vote {
                claim,
                yea,
                testimony,
            } => Some((claim.clone(), *yea, testimony.clone())),
            _ => None,
        })
        .collect()
}

/// The claim resolution `block` carries, if it carries one.
pub fn resolution_of(block: &BlockMessage) -> Option<&SystemDeployData> {
    block
        .body
        .system_deploys
        .iter()
        .find_map(|deploy| match deploy {
            ProcessedSystemDeploy::Succeeded {
                system_deploy: data @ SystemDeployData::ResolveClaims { .. },
                ..
            } => Some(data),
            _ => None,
        })
}

/// Every node but `skip` admits `block` as valid, then runs a finalizer
/// cycle.
pub async fn admit_except(nodes: &mut [TestNode], skip: usize, block: &BlockMessage) {
    for (index, node) in nodes.iter_mut().enumerate() {
        if index != skip {
            admit_everywhere(std::slice::from_mut(node), block).await;
        }
    }
}

/// Whether `verdict` refuses the block, on any ground: a forged system
/// deploy is refused by replay before any rule on its contents runs.
pub fn refused(verdict: &Either<BlockError, ValidBlock>) -> bool {
    matches!(verdict, Either::Left(_))
}

pub fn invalid_statement(verdict: &Either<BlockError, ValidBlock>) -> bool {
    matches!(
        verdict,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement))
    )
}

/// What `block`'s post-state records, as `node` reads it.
pub async fn state_of(node: &TestNode, block: &BlockMessage) -> Arc<FloorState> {
    node.runtime_manager
        .floor_state(&block.body.state.post_state_hash)
        .await
        .expect("post-state read")
}

/// Shipped values pay so little at four validators that no block spills; this
/// rate makes a block that acknowledges every other member spill.
pub const SPILLING_RATE_PPM: i64 = 2_666_667;

/// `node`'s own view, except that it finds no overflow owed, so it would
/// refuse every overflow claim.
pub fn finding_no_overflow(node: &TestNode) -> LeakyBucketDecision {
    let own = own_view(node);
    Arc::new(move |knowledge| LeakyBucketProposal {
        overflow: Default::default(),
        ..own(knowledge)
    })
}

/// `block`, just created by `node` and carrying only its votes and its close,
/// with a nay on `claim` in place of its vote there, and its state computed as
/// a proposer casting that nay would compute it. No honest proposer signs it:
/// its own check backs a claim its history proves.
pub async fn casting_nay(
    node: &mut TestNode,
    block: &BlockMessage,
    claim: &ClaimId,
) -> BlockMessage {
    use std::collections::BTreeMap;

    use casper::rust::economics::bucket_view::Knowledge;
    use casper::rust::economics::claims::{recorded_votes, testimony};
    use casper::rust::finality::floor_context::FloorContext;
    use casper::rust::safety::clique_oracle::FtThreshold;
    use casper::rust::util::rholang::costacc::close_block_deploy::CloseBlockDeploy;
    use casper::rust::util::rholang::costacc::record_votes_deploy::RecordVotesDeploy;
    use casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum;
    use casper::rust::util::rholang::{interpreter_util, system_deploy_util};
    use rholang::rust::interpreter::system_processes::BlockData;

    assert!(
        block.body.deploys.is_empty()
            && block.body.system_deploys.iter().all(|deploy| matches!(
                deploy,
                ProcessedSystemDeploy::Succeeded {
                    system_deploy: SystemDeployData::RecordVotes { .. }
                        | SystemDeployData::CloseBlockSystemDeployData {
                            handoff_record: None
                        },
                    ..
                }
            )),
        "the block carries only its votes and its close"
    );
    let snapshot = node.casper.get_snapshot().await.expect("snapshot");
    let parents: Vec<BlockMessage> = block
        .header
        .parents_hash_list
        .iter()
        .map(|parent| {
            node.block_store
                .get(parent)
                .expect("store")
                .expect("parent")
        })
        .collect();
    let latest_messages: BTreeMap<Validator, _> = block
        .justifications
        .iter()
        .map(|justification| {
            (
                justification.validator.clone(),
                justification.latest_block_hash.clone(),
            )
        })
        .collect();
    let floor_ctx = FloorContext::derive(
        &snapshot.dag,
        &node.block_store,
        &block.header.parents_hash_list,
        &latest_messages,
        FtThreshold::from_ppm(snapshot.on_chain_state.chain.fault_tolerance_threshold_ppm),
    )
    .await
    .expect("floor");
    assert_eq!(
        Some(&floor_ctx.floor.hash),
        block
            .body
            .state
            .floor
            .as_ref()
            .map(|floor| &floor.floor_hash)
    );
    let floor_state = node
        .runtime_manager
        .floor_state(&floor_ctx.floor_state)
        .await
        .expect("floor state");
    let record = floor_state
        .claims
        .iter()
        .find(|record| record.claim == *claim)
        .expect("the claim is open at the floor");
    let knowledge = Knowledge::of(&floor_state, floor_ctx.floor.block_number);
    let mut statements = block.body.statements.clone();
    for statement in statements.iter_mut() {
        if let Statement::Vote {
            claim: voted,
            yea,
            testimony: carried,
        } = statement
        {
            if voted == claim {
                *yea = false;
                *carried = testimony(record, false, &knowledge);
            }
        }
    }

    let identity = node.validator_id_opt.clone().expect("validator");
    let checkpoint = interpreter_util::compute_deploys_checkpoint(
        &mut node.block_store,
        parents,
        Vec::new(),
        vec![
            SystemDeployEnum::RecordVotes(RecordVotesDeploy {
                voter: identity.public_key.clone(),
                sequence: block.seq_num,
                votes: recorded_votes(&statements),
                initial_rand: system_deploy_util::generate_record_votes_deploy_random_seed(
                    block.sender.clone(),
                    block.seq_num,
                ),
            }),
            SystemDeployEnum::Close(CloseBlockDeploy {
                initial_rand: system_deploy_util::generate_close_deploy_random_seed_from_pk(
                    identity.public_key.clone(),
                    block.seq_num,
                ),
                handoff_record: None,
            }),
        ],
        &snapshot,
        &node.runtime_manager,
        BlockData {
            time_stamp: block.header.timestamp,
            block_number: block.body.state.block_number,
            sender: identity.public_key.clone(),
            seq_num: block.seq_num,
            committee: block.body.state.bonds.clone(),
        },
        snapshot.invalid_blocks.clone(),
        Some(&node.rejected_deploy_buffer),
        Some(&floor_ctx),
        Some(&block.sender),
    )
    .await
    .expect("checkpoint");
    let mut lying = block.clone();
    lying.body.state.pre_state_hash = checkpoint.pre_state_hash;
    lying.body.state.post_state_hash = checkpoint.post_state_hash;
    lying.body.system_deploys = checkpoint.system_deploys;
    lying.body.statements = statements;
    identity.sign_block(&lying)
}

/// The dishonest-vote slashes `block` carries: the vote block and claim each
/// names.
pub fn dishonest_votes(block: &BlockMessage) -> Vec<DishonestVoteEvidence> {
    block
        .body
        .system_deploys
        .iter()
        .filter_map(|deploy| match deploy {
            ProcessedSystemDeploy::Succeeded {
                system_deploy: SystemDeployData::Slash { evidence, .. },
                ..
            } => match evidence.as_ref() {
                SlashEvidence::DishonestVote(vote) => Some(vote.as_ref().clone()),
                SlashEvidence::Equivocation(_) | SlashEvidence::LyingCommitment(_) => None,
            },
            _ => None,
        })
        .collect()
}

/// `block` with `votes` in place of the votes it carries, recording them in
/// its state as a proposer casting them would.
pub fn with_votes(block: &BlockMessage, votes: Vec<(ClaimId, bool)>) -> BlockMessage {
    let mut changed = block.clone();
    changed
        .body
        .statements
        .retain(|statement| !matches!(statement, Statement::Vote { .. }));
    changed.body.system_deploys.retain(|deploy| {
        !matches!(deploy, ProcessedSystemDeploy::Succeeded {
            system_deploy: SystemDeployData::RecordVotes { .. },
            ..
        })
    });
    if !votes.is_empty() {
        let before_close = changed.body.system_deploys.len() - 1;
        changed
            .body
            .system_deploys
            .insert(before_close, ProcessedSystemDeploy::Succeeded {
                event_list: Vec::new(),
                system_deploy: SystemDeployData::RecordVotes {
                    votes: votes.clone(),
                },
            });
    }
    changed
        .body
        .statements
        .extend(votes.into_iter().map(|(claim, yea)| Statement::Vote {
            claim,
            yea,
            testimony: None,
        }));
    changed
}
