use casper::rust::chain_parameters::WindowBasis;
use models::rust::casper::protocol::casper_message::{ClaimFamily, ClaimOutcome, SystemDeployData};

use super::support::{
    admit_everywhere, identity, lightest, network, propose_by_own_view, resolution_of,
};

/// A 4-validator shard in which one validator never proposes. The others
/// drive everything from their own views, as a running proposer does: the
/// idle validator drains, is offered, voted out, and, never topping up,
/// slashed when its grace ends.
///
/// An epoch of 20 makes the claim deadline 20 and grace 40. The idle
/// validator is the lightest, so the rest hold the stake an ejection needs.
#[tokio::test]
async fn an_idle_validator_is_ejected_and_slashed_by_the_committee_alone() {
    let mut nodes = network(4, |pos| pos.epoch_length = 20).await;
    let idle = lightest(&nodes);
    let idle_key = identity(&nodes[idle]);
    let honest: Vec<usize> = (0..nodes.len()).filter(|i| *i != idle).collect();

    let params = *nodes[0].casper.bucket_view.params();
    let chain = nodes[0].casper.chain_parameters.clone();
    let basis = WindowBasis {
        max_parent_depth: chain.max_parent_depth,
        deploy_lifespan: chain.deploy_lifespan,
        epoch_length: chain.epoch_length,
    };
    let drain = (1_000_000 - params.theta_eject_ppm).div_ceil(params.lambda_ppm) as i64;
    let rounds = drain
        + params.eject_observation_blocks as i64
        + params.claim_deadline_blocks
        + basis.ejection_grace_blocks()
        + i64::from(chain.epoch_length);

    let mut ejected_at = None;
    let mut expiring = None;
    for round in 0..rounds as usize {
        let proposer = honest[round % honest.len()];
        let block = propose_by_own_view(&mut nodes[proposer]).await;
        admit_everywhere(&mut nodes, &block).await;
        if let Some(SystemDeployData::ResolveClaims {
            resolutions,
            grace_expiries,
            ..
        }) = resolution_of(&block)
        {
            if resolutions.iter().any(|resolution| {
                resolution.claim.family == ClaimFamily::Eject
                    && resolution.claim.target == idle_key
                    && resolution.outcome == ClaimOutcome::Pass
            }) {
                ejected_at = Some(block.body.state.block_number);
            }
            if grace_expiries.contains(&idle_key) {
                expiring = Some(block);
                break;
            }
        }
        for &other in &honest {
            assert!(
                !nodes[other]
                    .casper
                    .bucket_view
                    .proposal(&identity(&nodes[other]))
                    .drained
                    .iter()
                    .any(|drained| *drained != idle_key),
                "an honest proposer drained in round {round}"
            );
        }
    }

    let ejected_at = ejected_at.expect("the idle validator is ejected");
    let expiring = expiring.expect("its grace ends");
    assert!(expiring.body.state.block_number > ejected_at);
    let state = super::support::state_of(&nodes[0], &expiring).await;
    assert!(
        state
            .bonds
            .iter()
            .any(|bond| bond.validator == idle_key && bond.stake == 0.into()),
        "the idle validator is slashed"
    );
    assert!(state
        .grace_ends
        .iter()
        .all(|(validator, _)| *validator != idle_key));
}
