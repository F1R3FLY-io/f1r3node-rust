pub mod block_executor_spec;
pub mod executor_spec;
pub mod offer_status_spec;
pub mod gate_spec;
pub mod hooks_spec;
pub mod settlement_spec;
pub mod gated_executor_spec;
pub mod pos_v6_spec;
pub mod pos_bond_admin_spec;
pub mod genesis_contracts_records_spec;
pub mod region_spec;
pub mod forms_spec;
pub mod offer_screen_spec;
pub mod conservation_spec;
pub mod exit_spec;
pub mod close_charge_spec;
pub mod close_bound_spec;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 16; step 5): the replay
// failure classes of the block executor and the close observation of the branch meter.
pub mod close_observation_spec;
pub mod replay_failure_spec;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1, 3, 4, 6 and 11; step 5, design
// section 6): the gate, owner-budget, settlement and executor rows of the branch meter.
pub mod lane_gate_spec;
pub mod meter_block_spec;
pub mod meter_settlement_spec;
pub mod owner_budget_spec;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 4 and 6; step 5, the coordinator's
// request on R10): a REV transfer by an elaborated v6 offered deploy, paid by its signer.
pub mod offered_transfer_spec;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, S3-U): the funded bit of an
// unlisted compound vault at the block's pre-state, in play, in replay's journal check, and as a
// Fault when its read fails.
pub mod pre_state_funding_spec;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 5, S1a): the stored
// bytes of native REV moves in play, replay, settlement and unit contexts (tests T3, T7, T10, T12,
// T13 and the delta pin of design section 6).
pub mod native_cell_bytes_spec;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): stake delegation on
// PoSV6 (lane J design section 6.2).
pub mod pos_delegation_spec;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): a v6.1 owner-direct
// offered envelope for the protocol-6 tests. The owner signs the signed phlo limit and price.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the owner signs the offer
// that the node CLI signs on protocol 6, whose intent is exact (plan Q-B1 (a)): its sources are
// the paying wallets that the gate computes from the term (B.4), each cap is the price times the
// limit, and no source permits a fee or names a resource. The replaced lines were
// `use casper::rust::util::rholang::costacc::owner_offer::{`,
// `default_resource_schedule, owner_direct_offer,`, `};`, `let proto = owner_direct_offer(` and
// `.expect("an owner-direct offer");`.
pub fn v6_envelope(
    owner: &crypto::rust::private_key::PrivateKey,
    time_stamp: i64,
    term: &str,
    phlo_limit: u64,
    phlo_price: u64,
) -> models::rust::deploy_envelope::DeployEnvelope {
    use casper::rust::util::comm::deploy_runtime::DeployRuntime;
    use casper::rust::util::rholang::costacc::owner_offer::default_resource_schedule;
    let body = models::rust::cost_deploy_data::DeployData {
        term: term.to_string(),
        language: "rholang".to_string(),
        time_stamp,
        valid_after_block_number: 0,
        shard_id: "root".to_string(),
        expiration_timestamp: None,
        authority_presentations: Vec::new(),
        parameters: Vec::new(),
    };
    let proto = DeployRuntime::offer(
        owner,
        body,
        phlo_limit,
        shared::rust::u256::U256::from_u64(phlo_price),
        &default_resource_schedule("root"),
    )
    .expect("an exact protocol-6 offer");
    models::rust::deploy_envelope::DeployEnvelope::from_proto(
        proto,
        models::rust::cost_protocol_limits::offered_funded_v6_limits().envelope,
    )
    .expect("a v6.1 envelope")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the DeployIdV6 of a v6.1
// envelope.
pub fn v6_id(
    envelope: &models::rust::deploy_envelope::DeployEnvelope,
) -> models::rust::deploy_id::DeployIdV6 {
    models::rust::deploy_id::DeployIdV6::try_from(envelope.identity().as_bytes())
        .expect("a v6.1 envelope has a DeployIdV6")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6, plan E.1): a test read of state on a
// protocol-6 shard. DR-134 deleted the legacy exploratory deploy, and the dry run that replaced it
// needs the adopted policy, which the test shards (minimum price 0) do not adopt. A test read is
// an internal read, so it uses the strict read on a runtime of the shard, as
// merge_number_channel_spec does.
pub async fn v6_explore(
    runtime_manager: &casper::rust::util::rholang::runtime_manager::RuntimeManager,
    query: String,
    root: &models::rust::block::state_hash::StateHash,
) -> Vec<models::rhoapi::Par> {
    casper::rust::rholang::runtime::RuntimeOps::new(
        runtime_manager
            .spawn_runtime()
            .await
            .expect("a runtime of the shard spawns"),
    )
    .play_exploratory_par_strict(
        rholang::rust::interpreter::compiler::compiler::Compiler::source_to_adt(&query)
            .expect("the query compiles"),
        root,
    )
    .await
    .expect("the query runs")
}
