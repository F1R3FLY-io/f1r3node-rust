// References below to `formal/{rocq,tlaplus,sage}/slashing/`,
// `FINDINGS.md`, `slashing-search-horizon.{md,sh}`, `slashing-traceability.md`,
// `docs/casper/theory/slashing/methodology/`, and `.mutants.toml` point at
// audit-corpus artifacts preserved on the `analysis/slashing` branch.
//
// Integration test — Tier 1 production-path verification of the
// `InvalidTransaction` arm reached via the BlockException dispatch
// path (sibling to UC-34, which exercises the `Right(None)` path).
//
// Theorem citation: T-9.3 (catch-all dispatcher), Rocq
// formal/rocq/slashing/theories/BugFixDispatcher.v `t_9_3_dispatch_complete`.
// Spec reference: docs/casper/theory/slashing/design/09-bug-fixes-and-rationale.md §9.4.
//
// What this pins (and UC-34 does not):
//   - The BlockException catch-all in `Validation::judge`
//     (blocks/ingest/validation_worker.rs). UC-34
//     reaches InvalidTransaction via the `Right(None)` path in
//     validation_dispatcher.rs:114-118 (returned from
//     validate_block_checkpoint when computed_post_state_hash disagrees
//     with block.body.state.post_state_hash). The two paths feed
//     bit-identical arguments into effects_for_invalid_block at the
//     DAG-mutation layer, BUT they are NOT identical at the
//     returned-status layer:
//       * UC-34 (Right(None) path): returned status is converted to
//         `Left(BlockError::Invalid(InvalidTransaction))` by the
//         dispatcher at validation_dispatcher.rs:114-118 before
//         returning to `Validation::judge`; both DAG and status are
//         normalized.
//       * This test (BlockException path): returned status is the
//         ORIGINAL `Left(BlockError::BlockException(_))` raised by
//         validate_block_checkpoint; the `Validation::judge`
//         catch-all converts ONLY at the DAG-mutation layer (via
//         `effects_for_invalid_block(..., &InvalidBlock::InvalidTransaction, ...)`),
//         NOT at the status returned to the caller.
//   - The propose_with_block_mutation helper's "mutation runs AFTER
//     compute_deploys_checkpoint records the deployLog" property for
//     timestamp-class mutations.
//   - T-9.3 invariant across BOTH dispatcher entry paths: regardless
//     of which path was taken, the EquivocationRecord IS minted on
//     v0 because both paths flow through the dispatcher's
//     is_slashable() catch-all (validation_dispatcher.rs:548).
//
// Forge mechanics:
//   compute_deploys_checkpoint records the closeBlock system deploy's
//   deployLog against the original BlockData.time_stamp (= parent_max_ts
//   + 1). The mutator increments header.timestamp AFTER the deployLog is
//   sealed but BEFORE signing. The receiver derives a fresh BlockData
//   from the (mutated) header during replay; closeBlock produces events
//   on blockDataCh with the NEW timestamp; the matcher compares against
//   the recorded deployLog (events for the OLD timestamp); ConsumeFailed
//   fires; after the 3-retry budget gives up, BlockException propagates
//   out of validate_block_checkpoint; the `Validation::judge`
//   catch-all maps it to InvalidTransaction; the dispatcher's
//   is_slashable() arm (validation_dispatcher.rs:548) mints an
//   EquivocationRecord at (v0, seq-1) identically to the
//   AdmissibleEquivocation arm.

// Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-30): the verdict
// is `Valid` (below). It was:
// use casper::rust::block_status::BlockError;
use casper::rust::block_status::ValidBlock;
use rspace_plus_plus::rspace::history::Either;

use super::integration_helpers::{
    canonical_validator_order, production_snapshot_at, propose_with_block_mutation,
};
use super::observer::SlashingObserver;
// Changed by DR-134 (DR-66 item 1): offered deploys.
// use casper::rust::util::construct_deploy;
use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

#[serial_test::serial]
#[tokio::test]
// Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-30): the old name
// states a refusal that protocol 6 does not make; the test checks that the receiving node accepts
// the block (below). It was:
// async fn integration_t_invalid_transaction_block_exception() {
async fn integration_t_a_block_with_a_later_timestamp_is_valid() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();

    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("Failed to create network");

    let validators = canonical_validator_order(&genesis);

    let d1 = construct_deploy::basic_deploy_data(0, None, Some(shard_id.clone())).expect("d1");
    let mutated = propose_with_block_mutation(&mut nodes[0], vec![d1], |b| {
        // Mutate header.timestamp by +1ms AFTER compute_deploys_checkpoint
        // has recorded the closeBlock deployLog against the original
        // timestamp. The +1ms is the smallest viable perturbation —
        // closeBlock writes (block_num, sender, timestamp) to rspace via
        // rho:block:data, and the receiver's replay re-derives all three
        // from block.header at validation time. With the timestamp changed,
        // the replay's events diverge from the recorded deployLog
        // verbatim, surfacing as SystemRuntimeError(ConsumeFailed) after
        // the 3-retry budget gives up.
        b.header.timestamp += 1;
    })
    .await
    .expect("propose_with_block_mutation");

    let status = nodes[1]
        .process_block(mutated.clone())
        .await
        .expect("process_block");

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-30): no node
    // replays a protocol-6 block on the consensus path: the checkpoint step runs only on a node
    // without a v6 engine (validation_dispatcher.rs; the same condition at 3c5d4fe4c), and a
    // protocol-6 block carries no close-block system deploy (v6/validity.rs check_structure), so a
    // timestamp one millisecond later passes `block_summary` and the protocol-6 checks, and the
    // receiving node accepts the block. It was:
    // // Status assertion: the BlockException is returned to the caller
    // // verbatim. The `Validation::judge` catch-all does NOT
    // // convert the status — only the DAG-level state. This is the
    // // semantic distinction from UC-34, which receives the converted
    // // `Left(BlockError::Invalid(InvalidTransaction))` because the
    // // dispatcher normalizes status BEFORE the value reaches
    // // `Validation::judge`'s match arms (validation_dispatcher.rs:114-118).
    // assert!(
    //     matches!(status, Either::Left(BlockError::BlockException(_))),
    //     "expected BlockException raised by closeBlock replay \
    //      (SystemRuntimeError(ConsumeFailed) after 3-retry budget), \
    //      got: {:?}",
    //     status
    // );
    assert!(
        matches!(status, Either::Right(ValidBlock::Valid)),
        "expected Valid, got: {:?}",
        status
    );

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-30): the
    // receiving node accepts the block, so it holds no slash evidence of the block. It was:
    // // DAG-layer assertion: the dispatcher routed the InvalidTransaction
    // // verdict to the drop arm — replay-mismatch is judged against local
    // // state, so it is demoted and must NOT mint an EquivocationRecord.
    // // The status layer still carries the original BlockException.
    let snapshot = production_snapshot_at(
        &nodes[1],
        &genesis.genesis_block,
        &genesis.genesis_block,
        validators,
    )
    .await
    .expect("snapshot");

    let has_v0 = (0..=10).any(|b| <_ as SlashingObserver>::has_record(&snapshot, "v0", b));
    assert!(
        !has_v0,
        "demoted: BlockException → InvalidTransaction is judged against \
         local replay state and mints no slash evidence"
    );
}
