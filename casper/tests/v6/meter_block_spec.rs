// Added by the ca-canary merge of 2026-11-25 (DR-139 items 4, 6 and 11; step 5, design section 6):
// the executor rows of models M1, M3 and M5 that play shows. The gate reads the pre-state and
// commits before any run, a run sees the block's commitments, the record is keyed by DeployIdV6,
// the charges do not depend on the order in which runs complete, and each failure class pays as
// S4 and S5 state. Each block conserves REV: the debits equal the credits of the proposer and the
// compute wallet.
use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::block_record::EnvelopeOutcome;
use casper::rust::v6::executor::{BlockExecutor, EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::gate::{Refusal, Verdict};
use casper::rust::v6::genesis_wallets::read_wallet_balance;
use casper::rust::v6::meter::MeteredRun;
use casper::rust::v6::record::ExecutionRecord;
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, F1r3flyState, Header, ProcessedUserDeploy,
};
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use models::rust::deploy_envelope::DeployEnvelope;
use num_bigint::BigInt;
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::native_phlo_rules::NativeBoundSource;
use rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner;
use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel_id, WalletOwner};
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use shared::rust::u256::U256;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

struct Party {
    sk: PrivateKey,
    pk: PublicKey,
    owner: WalletOwner,
    address: String,
}

fn party() -> Party {
    let (sk, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).expect("a secp256k1 key names a wallet");
    let address = VaultAddress::from_public_key(&pk)
        .expect("a secp256k1 key has a vault address")
        .to_base58();
    Party {
        sk,
        pk,
        owner,
        address,
    }
}

async fn shard(funded: &[(&Party, u128)]) -> (Arc<RuntimeManager>, StateHash) {
    let rm = mk_runtime_manager(
        "v6-meter-block",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
    rm.set_protocol_v6(true);
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    let mut vaults = Vec::with_capacity(funded.len());
    for (who, balance) in funded {
        vaults.push(Vault {
            vault_address: VaultAddress::from_public_key(&who.pk)
                .expect("a secp256k1 key has a vault address"),
            initial_balance: shared::rust::token_amount::TokenAmount::new((*balance).into())
                .expect("a genesis balance is a token amount"),
        });
    }
    genesis.vaults = vaults;
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .expect("the protocol-6 genesis block is built");
    (Arc::new(rm), block.body.state.post_state_hash.clone())
}

fn envelope(term: &str, ts: i64, who: &Party, limit: u64, price: u64) -> DeployEnvelope {
    super::v6_envelope(&who.sk, ts, term, limit, price)
}

fn block_data(proposer: &Party) -> BlockData {
    BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: proposer.pk.clone(),
        seq_num: 1,
    }
}

fn transfer(to: &Party, amount: u64) -> String {
    format!(
        r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), out in {{
             w!("transfer", (*deployerId, "{}", {amount}), *out)
           }}"#,
        to.address
    )
}

const TWO_COMMS: &str = "new x in { x!(1) | for (_ <- x) { Nil } | x!(2) | for (_ <- x) { Nil } }";
const ONE_COMM: &str = "new y in { y!(3) | for (_ <- y) { Nil } }";
const PARTLY_SIGNED_JOIN: &str = r#"new d(`rho:system:deployerId`), x, w in {
    for( {% y <- x %}[ d ] & @z <- w ){ Nil } | x!(1) | w!(2)
}"#;
const LIMIT: u64 = 1_000_000;
const FUNDS: u128 = 100_000_000;

fn verdicts(
    played: &ExecutedBlock,
) -> Vec<(&Verdict, Option<casper::rust::v6::meter::RunFailure>)> {
    played
        .gate
        .entries
        .iter()
        .zip(&played.runs)
        .map(|(entry, run)| (&entry.verdict, run.metered.failure))
        .collect()
}

fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

fn plus(left: U256, right: U256) -> U256 {
    left.checked_add(right).expect("the sum is within range")
}

fn minus(left: U256, right: U256) -> U256 {
    left.checked_sub(right)
        .expect("the difference is not negative")
}

async fn balance(rm: &RuntimeManager, root: &StateHash, owner: &WalletOwner) -> U256 {
    read_wallet_balance(rm, root, owner)
        .await
        .expect("the wallet balance reads")
}

fn debit_of(played: &ExecutedBlock, who: &Party) -> U256 {
    played
        .settlement
        .debits
        .get(&wallet_channel_id(&who.owner))
        .copied()
        .unwrap_or(U256::ZERO)
}

fn committed(played: &ExecutedBlock, run: usize) -> U256 {
    played.gate.entries[run]
        .commitments
        .iter()
        .fold(U256::ZERO, |sum, commitment| plus(sum, commitment.amount))
}

async fn conserved(rm: &RuntimeManager, pre: &StateHash, played: &ExecutedBlock, proposer: &Party) {
    let settlement = &played.settlement;
    assert!(settlement.is_balanced(), "{settlement:?}");
    assert_eq!(
        settlement.debited(),
        settlement
            .proposer_credit
            .checked_add(settlement.compute_credit)
    );
    assert_eq!(
        balance(rm, &played.settled_root, &proposer.owner).await,
        settlement.proposer_credit
    );
    let compute = compute_wallet_owner();
    assert_eq!(
        balance(rm, &played.settled_root, &compute).await,
        plus(balance(rm, pre, &compute).await, settlement.compute_credit),
        "the compute wallet receives the byte REV"
    );
}

#[tokio::test]
async fn the_gate_ignores_balances_moved_by_earlier_runs() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &pre,
            vec![
                envelope(&transfer(&bob, 50_000_000), 1, &alice, LIMIT, 1),
                envelope(ONE_COMM, 2, &bob, LIMIT, 1),
            ],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert_eq!(
        played.gate.admitted(),
        vec![true, false],
        "{:?}",
        verdicts(&played)
    );
    match &played.gate.entries[1].verdict {
        Verdict::Refused(Refusal::InsufficientFunds { wallet, have, .. }) => {
            assert_eq!(wallet, &wallet_channel_id(&bob.owner));
            assert_eq!(
                *have,
                U256::ZERO,
                "the gate reads bob's balance at the pre-state"
            );
        }
        other => panic!("bob's envelope is refused for its pre-state balance, got {other:?}"),
    }
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Completed, EnvelopeOutcome::NotRun],
        "{:?}",
        verdicts(&played)
    );
    assert_eq!(
        balance(&rm, &played.settled_root, &bob.owner).await,
        rev(50_000_000)
    );
    assert_eq!(debit_of(&played, &bob), U256::ZERO);
    conserved(&rm, &pre, &played, &proposer).await;
}

#[tokio::test]
async fn no_run_sees_an_unsettled_gate() {
    let (alice, bob, proposer) = (party(), party(), party());
    let whole: u64 = 3_000_000;
    let (rm, pre) = shard(&[(&alice, u128::from(whole))]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &pre,
            vec![
                envelope(&transfer(&bob, whole), 1, &alice, LIMIT, 1),
                envelope(ONE_COMM, 2, &alice, LIMIT, 1),
            ],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert_eq!(
        played.gate.admitted(),
        vec![true, true],
        "{:?}",
        verdicts(&played)
    );
    assert!(!committed(&played, 1).is_zero());
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Completed, EnvelopeOutcome::Completed],
        "the run sees the block's commitments, so the move of the whole balance is refused: {:?}",
        verdicts(&played)
    );
    assert!(!played.processed[0].is_failed);
    assert!(played.settlement.transfers.is_empty());
    assert_eq!(
        balance(&rm, &played.settled_root, &bob.owner).await,
        U256::ZERO
    );
    assert_eq!(
        balance(&rm, &played.settled_root, &alice.owner).await,
        minus(rev(whole), debit_of(&played, &alice))
    );
    conserved(&rm, &pre, &played, &proposer).await;
}

#[tokio::test]
async fn budgets_and_runs_start_after_the_gate() {
    let (alice, carol, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &pre,
            vec![
                envelope(ONE_COMM, 1, &alice, LIMIT, 1),
                envelope(TWO_COMMS, 2, &carol, LIMIT, 1),
                envelope(TWO_COMMS, 3, &alice, LIMIT, 1),
            ],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert_eq!(played.gate.entries.len(), 3);
    assert_eq!(
        played.gate.admitted(),
        vec![true, false, true],
        "{:?}",
        verdicts(&played)
    );
    assert_eq!(
        played.outcomes,
        vec![
            EnvelopeOutcome::Completed,
            EnvelopeOutcome::NotRun,
            EnvelopeOutcome::Completed,
        ],
        "{:?}",
        verdicts(&played)
    );
    assert_eq!(
        played.runs[1].metered,
        MeteredRun::default(),
        "a refused envelope never runs"
    );
    assert!(played.runs[1].user_log.is_empty());
    assert_eq!((played.runs[1].comm_phlo, played.runs[1].byte_phlo), (0, 0));
    for run in [0, 2] {
        assert!(played.runs[run].comm_phlo > 0);
        assert!(!played.runs[run].metered.evidence.recording.is_empty());
        assert!(!played.runs[run].metered.evidence.operations.is_empty());
    }
    assert_eq!(debit_of(&played, &carol), U256::ZERO);
    conserved(&rm, &pre, &played, &proposer).await;
}

#[tokio::test]
async fn entries_are_keyed_by_deploy_id_v6() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS), (&bob, FUNDS)]).await;
    let envelopes = vec![
        envelope(TWO_COMMS, 1, &alice, LIMIT, 3),
        envelope(ONE_COMM, 2, &bob, LIMIT, 1),
    ];
    let ids: Vec<_> = envelopes.iter().map(super::v6_id).collect();
    let mut deploys = Vec::with_capacity(envelopes.len());
    for envelope in envelopes {
        deploys.push(ProcessedUserDeploy::Offered(
            OfferedProcessedDeploy::ordered(envelope).expect("an ordered body entry"),
        ));
    }
    let block = BlockMessage {
        block_hash: Bytes::from_static(b"v6-deploy-id-keys"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys,
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    };
    let record = BlockExecutor::new(rm.clone(), 2)
        .execute(&pre, &block)
        .await
        .expect("the block executes");
    let outcomes: Vec<_> = record
        .executed()
        .iter()
        .map(|entry| entry.outcome)
        .collect();
    assert_eq!(
        outcomes,
        vec![EnvelopeOutcome::Completed, EnvelopeOutcome::Completed],
        "{:?}",
        record.gate()
    );
    assert_eq!(record.envelope_ids(), ids.as_slice());
    let keys: Vec<_> = record
        .executed()
        .iter()
        .map(|entry| entry.envelope_id)
        .collect();
    assert_eq!(keys, ids);
    let gate_keys: Vec<_> = record.gate().iter().map(|entry| entry.deploy_id).collect();
    assert_eq!(gate_keys, ids);
    let settlement = record
        .settlement()
        .expect("the record carries the settlement");
    assert!(settlement
        .charges
        .iter()
        .all(|charge| ids.contains(&charge.deploy_id)));
    for id in &ids {
        assert!(settlement
            .charges
            .iter()
            .any(|charge| charge.deploy_id == *id));
    }
}

#[tokio::test]
async fn charges_do_not_depend_on_run_completion_order() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS), (&bob, FUNDS)]).await;
    let envelopes = || {
        vec![
            envelope(TWO_COMMS, 1, &alice, LIMIT, 3),
            envelope(ONE_COMM, 2, &bob, LIMIT, 2),
            envelope(ONE_COMM, 3, &alice, LIMIT, 1),
            envelope(TWO_COMMS, 4, &bob, LIMIT, 4),
        ]
    };
    let mut blocks = Vec::with_capacity(3);
    for workers in [1, 4, 2] {
        let played = EnvelopeExecutor::new(rm.clone(), workers)
            .execute(&pre, envelopes(), block_data(&proposer))
            .await
            .expect("the block executes");
        assert_eq!(
            played.outcomes,
            vec![EnvelopeOutcome::Completed; 4],
            "{:?}",
            verdicts(&played)
        );
        conserved(&rm, &pre, &played, &proposer).await;
        blocks.push(played);
    }
    for played in &blocks[1..] {
        assert_eq!(played.settlement, blocks[0].settlement);
        assert_eq!(played.outcomes, blocks[0].outcomes);
        assert_eq!(played.settled_root, blocks[0].settled_root);
        let usage = |block: &ExecutedBlock| -> Vec<(u64, u64)> {
            block
                .runs
                .iter()
                .map(|run| (run.comm_phlo, run.byte_phlo))
                .collect()
        };
        assert_eq!(usage(played), usage(&blocks[0]));
    }
}

#[tokio::test]
async fn out_of_phlo_under_the_signed_limit_is_exhausted() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS)]).await;
    let played = EnvelopeExecutor::new(rm.clone(), 2)
        .execute(
            &pre,
            vec![envelope(TWO_COMMS, 1, &alice, 5, 2)],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Exhausted],
        "{:?}",
        verdicts(&played)
    );
    assert_eq!(
        played.runs[0].metered.evidence.bound_source,
        NativeBoundSource::SignedLimit
    );
    assert_eq!(played.gate.entries[0].delta, 5);
    assert_eq!(committed(&played, 0), rev(5 * 2));
    assert_eq!(
        debit_of(&played, &alice),
        rev(5 * 2),
        "an exhausted run pays its commitment"
    );
    let row = &played.settlement.charges[0];
    assert_eq!(row.comm_phlo + row.byte_phlo, 5);
    assert_eq!(
        balance(&rm, &played.settled_root, &alice.owner).await,
        minus(U256::from_u128(FUNDS), rev(5 * 2))
    );
    conserved(&rm, &pre, &played, &proposer).await;
}

#[tokio::test]
async fn a_partly_signed_join_is_a_user_failure_and_the_block_executes() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS)]).await;
    let played = EnvelopeExecutor::new(rm.clone(), 2)
        .execute(
            &pre,
            vec![
                envelope(PARTLY_SIGNED_JOIN, 1, &alice, LIMIT, 2),
                envelope(ONE_COMM, 2, &alice, LIMIT, 1),
            ],
            block_data(&proposer),
        )
        .await
        .expect("a partly signed join does not stop the block");
    assert_eq!(
        played.gate.admitted(),
        vec![true, true],
        "{:?}",
        verdicts(&played)
    );
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::UserFailure, EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&played)
    );
    assert!(played.processed[0].is_failed);
    let failed: U256 = played
        .settlement
        .charges
        .iter()
        .filter(|charge| charge.deploy_id == played.gate.entries[0].deploy_id)
        .fold(U256::ZERO, |sum, charge| {
            plus(sum, plus(charge.comm_rev, charge.byte_rev))
        });
    assert_eq!(
        failed,
        committed(&played, 0),
        "the failed run pays its commitment (F:352)"
    );
    conserved(&rm, &pre, &played, &proposer).await;
}

#[tokio::test]
async fn an_unparsable_term_is_refused_without_a_charge() {
    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS)]).await;
    let played = EnvelopeExecutor::new(rm.clone(), 2)
        .execute(
            &pre,
            vec![
                envelope("new x in { x!(", 1, &alice, LIMIT, 2),
                envelope(ONE_COMM, 2, &alice, LIMIT, 1),
            ],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert_eq!(
        played.gate.entries[0].verdict,
        Verdict::Refused(Refusal::InvalidTerms)
    );
    assert_eq!(played.gate.entries[0].delta, 0);
    assert!(played.gate.entries[0].commitments.is_empty());
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::NotRun, EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&played)
    );
    let refused = played.gate.entries[0].deploy_id;
    assert!(played
        .settlement
        .charges
        .iter()
        .all(|charge| charge.deploy_id != refused));
    assert!(played
        .settlement
        .owner_draws
        .iter()
        .all(|draw| draw.deploy_id != refused));
    conserved(&rm, &pre, &played, &proposer).await;
}

fn recording_summary(metered: &MeteredRun) -> String {
    match rholang::rust::interpreter::accounting::decode_native_budget_recording(
        &metered.evidence.recording,
        casper::rust::util::rholang::costacc::production_limits::offered_funded_v6_recording_limits(
        ),
    ) {
        Ok(recording) => format!(
            "attempts {}, granted {}, owner refused {}, owner table {}",
            recording.attempts.len(),
            recording
                .attempts
                .iter()
                .filter(|attempt| attempt.granted)
                .count(),
            recording
                .attempts
                .iter()
                .filter(|attempt| attempt.owner_refused)
                .count(),
            recording.owner_table.len()
        ),
        Err(error) => format!("the recording does not decode: {error:?}"),
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read switch): a
// recorded entry carries no signature after C1, so the detail lists the custody keys of the
// recorded table (`v6_recorded_owner_table`). The replaced lines were:
// fn recording_detail(metered: &MeteredRun) -> String {
//     use casper::rust::v6::meter::v6_purse_of;
//     use rholang::rust::interpreter::accounting::owner_funding::OwnerPurseSet;
//
//     match rholang::rust::interpreter::accounting::decode_native_budget_recording(
//         &metered.evidence.recording,
//         casper::rust::util::rholang::costacc::production_limits::offered_funded_v6_recording_limits(),
//     ) {
//         Ok(recording) => {
//             let table: Vec<(Option<[u8; 32]>, U256)> = recording
//                 .owner_table
//                 .iter()
//                 .map(|entry| {
//                     (
//                         v6_purse_of(&entry.signature).map(|set| match set {
//                             OwnerPurseSet::Single(purse) => purse.custody,
//                             OwnerPurseSet::Compound { vault, .. } => vault.custody,
//                         }),
//                         entry.budget,
//                     )
//                 })
//                 .collect();
fn recording_detail(metered: &MeteredRun) -> String {
    use casper::rust::v6::meter::v6_recorded_owner_table;

    match rholang::rust::interpreter::accounting::decode_native_budget_recording(
        &metered.evidence.recording,
        casper::rust::util::rholang::costacc::production_limits::offered_funded_v6_recording_limits(
        ),
    ) {
        Ok(recording) => {
            let table: Result<Vec<([u8; 32], U256)>, String> =
                v6_recorded_owner_table(&recording, recording.owner_table.len())
                    .map(|table| {
                        let mut listed = Vec::with_capacity(table.len());
                        listed.extend(
                            table
                                .entries()
                                .iter()
                                .map(|(custody, entry)| (*custody, entry.budget)),
                        );
                        listed
                    })
                    .map_err(|error| format!("{error:?}"));
            let attempts = format!("{:?}", recording.attempts);
            format!(
                "owner table (custody, budget) {table:?}, attempts {}",
                attempts.chars().take(2_500).collect::<String>()
            )
        }
        Err(error) => format!("the recording does not decode: {error:?}"),
    }
}

async fn install_demand(rm: &RuntimeManager, pre: &StateHash, executed: &ExecutedBlock) -> String {
    use casper::rust::v6::meter::{classify, EnvelopeDemand, MeterSource};
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let policy = MeterSource::default()
        .policy(rm, pre)
        .await
        .expect("the meter policy reads")
        .expect("a protocol-6 root has a meter policy");
    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(pre))
        .await
        .expect("the runtime resets to the pre-state");
    let classified = classify(
        Some(policy.as_ref()),
        &runtime.reducer,
        &executed.processed[0].envelope,
    )
    .expect("the install classifies");
    let short = |bytes: &[u8]| hex::encode(&bytes[..bytes.len().min(6)]);
    let sealed: Vec<String> = classified
        .sealed
        .iter()
        .map(|owner| short(wallet_channel_id(owner).as_slice()))
        .collect();
    let named: Vec<String> = classified
        .named
        .iter()
        .map(|owner| short(wallet_channel_id(owner).as_slice()))
        .collect();
    let demand = match &classified.demand {
        EnvelopeDemand::Estimated(demand) => format!(
            "bound {:?}, lanes {:?}, keys {:?}, funding lane {}, foreign {}",
            demand.bound,
            demand
                .lanes
                .iter()
                .map(|(owner, layer)| (short(wallet_channel_id(owner).as_slice()), *layer))
                .collect::<Vec<_>>(),
            demand
                .keys
                .iter()
                .map(|key| short(key.as_slice()))
                .collect::<Vec<_>>(),
            short(demand.funding_lane.as_slice()),
            demand.foreign
        ),
        EnvelopeDemand::Unparsed => "unparsed".to_string(),
        EnvelopeDemand::InvalidTerms => "invalid terms".to_string(),
    };
    let entry = &executed.gate.entries[0];
    format!(
        "classified named {named:?}, sealed {sealed:?}, demand ({demand}); gate delta {}, \
         commitments {:?}",
        entry.delta,
        entry
            .commitments
            .iter()
            .map(|commitment| (short(commitment.wallet.as_slice()), commitment.amount))
            .collect::<Vec<_>>()
    )
}

async fn funded_process(
    rm: &RuntimeManager,
    root: &StateHash,
    term: &str,
    amount: u64,
) -> (WalletOwner, StateHash) {
    use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
    use rholang::rust::interpreter::accounting::rev_stack::RevStacks;
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let process = process_owner(&Compiler::source_to_adt(term).expect("the service compiles"));
    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .expect("the runtime resets to the root");
    RevStacks::over_hot_store(
        runtime
            .reducer
            .space
            .hot_store()
            .expect("the runtime has a native REV layer"),
    )
    .deposit(&process, rev(amount))
    .expect("the process wallet is funded");
    (
        process,
        runtime.create_checkpoint().await.root.to_bytes_prost(),
    )
}

fn drawn_by_run(played: &ExecutedBlock, run: usize, owner: &WalletOwner) -> U256 {
    let deploy_id = played.gate.entries[run].deploy_id;
    let wallet = wallet_channel_id(owner);
    played
        .settlement
        .owner_draws
        .iter()
        .filter(|row| row.deploy_id == deploy_id && row.wallet == wallet)
        .fold(U256::ZERO, |sum, row| {
            plus(sum, plus(row.comm_rev, row.byte_rev))
        })
}

#[tokio::test]
async fn owners_never_draw_more_than_their_free_share() {
    let (alice, bob, carol, dave, proposer) = (party(), party(), party(), party(), party());
    let (rm, genesis_root) = shard(&[
        (&alice, FUNDS),
        (&bob, FUNDS),
        (&carol, FUNDS),
        (&dave, FUNDS),
    ])
    .await;
    let service = r#"contract @"svc"(_) = {
        new loop in { contract loop(@n) = { loop!(n + 1) } | loop!(0) }
    }"#;
    let funding: u64 = 50_000;
    let (process, pre) = funded_process(&rm, &genesis_root, service, funding).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 4);
    // Changed by the ca-canary merge of 2026-11-28 (R1D part 4, O-9): the seal declares a firing
    // limit that each run's share of the process wallet covers. A seal without one takes the
    // install's signed phloLimit, 50,000 (F:365), more than any run's share, free / 3 (F:368), so
    // the service never fires (F:367; known issue F:456, D125). It was:
    // let sealed = format!("{{% {service} %}}[# {{ {service} }}]");
    let firing_limit = funding / 10;
    let sealed = format!("{{% {service} %}}[# {{ {service} }} ; {firing_limit}]");
    let installed = executor
        .execute(
            &pre,
            vec![envelope(&sealed, 1, &alice, funding, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the service installs");
    assert_eq!(
        installed.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&installed)
    );
    assert!(!installed.processed[0].is_failed);
    let root = installed.settled_root.clone();
    let svc = rholang::rust::interpreter::compiler::compiler::Compiler::source_to_adt(r#""svc""#)
        .expect("the channel compiles");
    let stored = rm
        .get_continuation(root.clone(), vec![svc])
        .await
        .expect("the settled root reads")
        .len();
    let funded_before_install = balance(&rm, &pre, &process).await;
    let demand = match stored {
        1 => String::new(),
        _ => install_demand(&rm, &pre, &installed).await,
    };
    assert_eq!(
        stored,
        1,
        "the install stores the service: {demand}; install comm {} byte {}, {}, by wallet {:?}, \
         owner draws {:?}, debits {:?}, process {:?} with {funded_before_install:?} at the \
         pre-state, {}",
        installed.runs[0].comm_phlo,
        installed.runs[0].byte_phlo,
        recording_summary(&installed.runs[0].metered),
        installed.runs[0]
            .metered
            .by_wallet
            .keys()
            .collect::<Vec<_>>(),
        installed.runs[0].metered.owner_draws,
        installed.settlement.debits,
        wallet_channel_id(&process),
        recording_detail(&installed.runs[0].metered)
    );
    let free = balance(&rm, &root, &process).await;
    let played = executor
        .execute(
            &root,
            vec![
                envelope(r#"@"svc"!(0)"#, 2, &bob, LIMIT, 1),
                envelope(r#"@"svc"!(0)"#, 3, &carol, LIMIT, 1),
                envelope(r#"@"svc"!(0)"#, 4, &dave, LIMIT, 1),
            ],
            block_data(&proposer),
        )
        .await
        .expect("the calls execute");
    assert_eq!(
        played.gate.admitted(),
        vec![true, true, true],
        "{:?}",
        verdicts(&played)
    );
    let share = free
        .div_rem_u64(std::num::NonZeroU64::new(3).expect("three runs"))
        .0;
    let mut total = U256::ZERO;
    for run in 0..3 {
        let drawn = drawn_by_run(&played, run, &process);
        assert!(drawn <= share, "run {run} drew {drawn} > {share}");
        total = plus(total, drawn);
    }
    let attempts: Vec<String> = played
        .runs
        .iter()
        .map(|run| recording_summary(&run.metered))
        .collect();
    let compiled = rholang::rust::interpreter::compiler::compiler::Compiler::source_to_adt(service)
        .expect("the service compiles");
    let stored_form: models::rhoapi::Par =
        bincode::deserialize(&bincode::serialize(&compiled).expect("the service serializes"))
            .expect("the service deserializes");
    assert!(
        !total.is_zero(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read
        // switch): the record lists no signatures, so the message no longer prints them; the owner
        // tables give the listed custody keys. The replaced format lines were:
        // "the service's work is drawn from its owner {:?}: free {free:?}, continuations stored at svc \
        //  {stored}, recordings {attempts:?}, outcomes {:?}, funded custody {:?}, custody of the \
        //  stored form {:?}, owner tables {:?}, stored seals {:?}, listed seals {:?}, runs {:?}",
        "the service's work is drawn from its owner {:?}: free {free:?}, continuations stored at svc \
         {stored}, recordings {attempts:?}, outcomes {:?}, funded custody {:?}, custody of the \
         stored form {:?}, owner tables {:?}, stored seals {:?}, runs {:?}",
        wallet_channel_id(&process),
        played.outcomes,
        custody(&process),
        custody(
            &rholang::rust::interpreter::accounting::rev_stack::process::process_owner(
                &stored_form
            )
        ),
        played
            .runs
            .iter()
            .map(|run| owner_table(&run.metered))
            .collect::<Vec<_>>(),
        stored_region_signatures(&rm, &root, r#""svc""#).await,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read
        // switch): the argument of "listed seals" is gone with it. It was:
        // played
        //     .runs
        //     .iter()
        //     .map(|run| owner_signature_detail(&run.metered))
        //     .collect::<Vec<_>>(),
        played
            .runs
            .iter()
            .map(|run| (
                run.metered.failure,
                run.metered.comm_phlo,
                run.metered.byte_phlo,
                &run.metered.by_wallet,
                &run.metered.owner_draws
            ))
            .collect::<Vec<_>>()
    );
    assert!(total <= free);
    assert_eq!(
        balance(&rm, &played.settled_root, &process).await,
        minus(free, total)
    );
    // Added by the ca-canary merge of 2026-11-25 (O-9 replay step, after S5-R's B2): the three
    // calls replay with the outcomes, owner draws, settlement and root of play. Before B2, a share
    // that refused a COMM inside a firing left a deferral row that native replay could not match.
    let replayed = executor
        .replay_recorded(
            &root,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the calls replay");
    assert_eq!(replayed.outcomes, played.outcomes);
    assert_eq!(replayed.runs.len(), played.runs.len());
    for (replayed_run, played_run) in replayed.runs.iter().zip(&played.runs) {
        assert_eq!(
            replayed_run.metered.owner_draws,
            played_run.metered.owner_draws
        );
    }
    assert_eq!(replayed.settlement, played.settlement);
    assert_eq!(replayed.settled_root, played.settled_root);
    conserved(&rm, &root, &played, &proposer).await;
}

#[tokio::test]
async fn moves_and_draws_never_overdraw_a_wallet() {
    let (alice, bob, carol, proposer) = (party(), party(), party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS), (&bob, FUNDS)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let install = r#"new d(`rho:system:deployerId`) in {
        {% contract @"svc"(_) = { new x in { x!(1) | for (_ <- x) { Nil } } } %}[d]
    }"#;
    let installed = executor
        .execute(
            &pre,
            vec![envelope(install, 1, &alice, LIMIT, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the owner's contract installs");
    assert_eq!(
        installed.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&installed)
    );
    assert!(!installed.processed[0].is_failed);
    let root = installed.settled_root.clone();
    let held = balance(&rm, &root, &alice.owner).await;
    let limit = LIMIT;
    let whole = minus(held, rev(limit));
    let amount = u64::try_from(BigInt::from(whole)).expect("the free amount fits u64");
    let played = executor
        .execute(
            &root,
            vec![
                envelope(r#"@"svc"!(0)"#, 2, &bob, LIMIT, 1),
                envelope(&transfer(&carol, amount), 3, &alice, limit, 1),
            ],
            block_data(&proposer),
        )
        .await
        .expect("the block executes");
    assert_eq!(
        played.gate.admitted(),
        vec![true, true],
        "{:?}",
        verdicts(&played)
    );
    assert_eq!(
        committed(&played, 1),
        rev(limit),
        "the transfer's estimate is incomplete, so alice commits her signed limit"
    );
    let drawn = drawn_by_run(&played, 0, &alice.owner);
    assert!(
        !drawn.is_zero(),
        "bob's call draws from the contract's owner"
    );
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Completed, EnvelopeOutcome::Overdrawn],
        "alice's move of her whole free amount does not fit beside the owner draw: {:?}",
        verdicts(&played)
    );
    assert!(played.settlement.transfers.is_empty());
    assert_eq!(
        balance(&rm, &played.settled_root, &carol.owner).await,
        U256::ZERO
    );
    let left = balance(&rm, &played.settled_root, &alice.owner).await;
    assert_eq!(left, minus(held, debit_of(&played, &alice)));
    assert_eq!(debit_of(&played, &alice), plus(rev(limit), drawn));
    conserved(&rm, &root, &played, &proposer).await;
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 22; step 5, decision O-9 option a): the
// client lanes hold the lane of each seal whose owner pays, whatever the estimate names, and the
// lane of a seal whose owner does not pay stays an owner lane.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read switch): a
// recorded entry carries no signature after C1, so the custody keys come from the recorded table
// (`v6_recorded_owner_table`). The replaced lines were:
// fn owner_table(metered: &MeteredRun) -> Vec<([u8; 32], U256)> {
//     use casper::rust::v6::meter::v6_purse_of;
//     use rholang::rust::interpreter::accounting::owner_funding::OwnerPurseSet;
//
//     let recording = rholang::rust::interpreter::accounting::decode_native_budget_recording(
//         &metered.evidence.recording,
//         casper::rust::util::rholang::costacc::production_limits::offered_funded_v6_recording_limits(),
//     )
//     .expect("the budget recording of play decodes");
//     let mut table = Vec::with_capacity(recording.owner_table.len());
//     table.extend(recording.owner_table.iter().map(|entry| {
//         let custody = match v6_purse_of(&entry.signature) {
//             Some(OwnerPurseSet::Single(purse)) => purse.custody,
//             Some(OwnerPurseSet::Compound { vault, .. }) => vault.custody,
//             None => panic!("a listed purse has a locatable signature"),
//         };
//         (custody, entry.budget)
//     }));
//     table
// }
fn owner_table(metered: &MeteredRun) -> Vec<([u8; 32], U256)> {
    use casper::rust::v6::meter::v6_recorded_owner_table;

    let recording = rholang::rust::interpreter::accounting::decode_native_budget_recording(
        &metered.evidence.recording,
        casper::rust::util::rholang::costacc::production_limits::offered_funded_v6_recording_limits(
        ),
    )
    .expect("the budget recording of play decodes");
    let recorded = v6_recorded_owner_table(&recording, recording.owner_table.len())
        .expect("the recorded owner table of play is a table");
    let mut table = Vec::with_capacity(recorded.len());
    table.extend(
        recorded
            .entries()
            .iter()
            .map(|(custody, entry)| (*custody, entry.budget)),
    );
    table
}

fn custody(owner: &WalletOwner) -> [u8; 32] {
    wallet_channel_id(owner)
        .try_into()
        .expect("a wallet channel id is 32 bytes")
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read switch): a
// recorded entry carries no signature after C1, so no detail of the listed signatures exists. The
// messages that printed it print the custody keys of `owner_table`. It was:
// fn owner_signature_detail(metered: &MeteredRun) -> String {
//     use rholang::rust::interpreter::accounting::authority::cost_signature_to_sig;
//
//     let recording = rholang::rust::interpreter::accounting::decode_native_budget_recording(
//         &metered.evidence.recording,
//         casper::rust::util::rholang::costacc::production_limits::offered_funded_v6_recording_limits(),
//     )
//     .expect("the budget recording of play decodes");
//     let mut detail = Vec::with_capacity(recording.owner_table.len());
//     detail.extend(recording.owner_table.iter().map(|entry| {
//         (
//             cost_signature_to_sig(&entry.signature)
//                 .map(|sig| sig.lane_hash())
//                 .ok(),
//             entry.signature.clone(),
//         )
//     }));
//     format!("{detail:?}")
// }

fn classified_term(offered: &DeployEnvelope) -> models::rhoapi::Par {
    use models::rust::normalizer_env::normalizer_env_from_envelope;
    use rholang::rust::interpreter::compiler::compiler::Compiler;

    Compiler::source_to_adt_with_normalizer_env(
        &offered.body().term,
        normalizer_env_from_envelope(offered).expect("the envelope names its signers"),
    )
    .expect("the term compiles")
}

async fn stored_region_signatures(
    rm: &RuntimeManager,
    root: &StateHash,
    channel: &str,
) -> Vec<Vec<models::rhoapi::CostSignature>> {
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .expect("the runtime resets to the root");
    let channel = Compiler::source_to_adt(channel).expect("the channel compiles");
    let waiting = runtime.get_continuations(vec![channel]).await;
    let mut stored = Vec::with_capacity(waiting.len());
    stored.extend(waiting.iter().map(|continuation| {
        continuation
            .continuation
            .cost_authority
            .iter()
            .flat_map(|authority| authority.regions.iter())
            .filter_map(|region| region.signature.clone())
            .collect::<Vec<_>>()
    }));
    stored
}

async fn stored_region_lanes(
    rm: &RuntimeManager,
    root: &StateHash,
    channel: &str,
) -> Vec<Vec<[u8; 32]>> {
    use rholang::rust::interpreter::accounting::authority::cost_signature_to_sig;
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .expect("the runtime resets to the root");
    let channel = Compiler::source_to_adt(channel).expect("the channel compiles");
    let waiting = runtime.get_continuations(vec![channel]).await;
    let mut stored = Vec::with_capacity(waiting.len());
    stored.extend(waiting.iter().map(|continuation| {
        continuation
            .continuation
            .cost_authority
            .iter()
            .flat_map(|authority| authority.regions.iter())
            .filter_map(|region| region.signature.as_ref())
            .map(|signature| {
                cost_signature_to_sig(signature)
                    .expect("a stored region has a signature")
                    .lane_hash()
            })
            .collect::<Vec<_>>()
    }));
    stored
}

#[tokio::test]
async fn the_self_seal_lane_is_the_lane_of_its_region_at_run_time() {
    use casper::rust::v6::meter::seal_lanes;

    let (alice, proposer) = (party(), party());
    let (rm, genesis_root) = shard(&[(&alice, FUNDS)]).await;
    let service = r#"contract @"svc"(@n) = { @"out"!(n) }"#;
    let funding: u64 = 50_000;
    let (process, pre) = funded_process(&rm, &genesis_root, service, funding).await;
    let offered = envelope(
        &format!("{{% {service} %}}[# {{ {service} }}]"),
        1,
        &alice,
        funding,
        1,
    );
    let term = classified_term(&offered);
    let lanes = seal_lanes(&term);
    let [(owner, lane)] = lanes.as_slice() else {
        panic!("the install has one seal whose owner is known before the run: {lanes:?}");
    };
    assert_eq!(owner, &process);
    let installed = EnvelopeExecutor::new(rm.clone(), 2)
        .execute(&pre, vec![offered], block_data(&proposer))
        .await
        .expect("the service installs");
    assert_eq!(
        installed.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&installed)
    );
    assert_eq!(
        committed(&installed, 0),
        rev(funding),
        "the estimate does not name the lane of the self-seal, so the gate commits the limit"
    );
    let table = owner_table(&installed.runs[0].metered);
    assert!(
        table.is_empty(),
        "the self-sealed payer's region is a client region in the run: owner table {table:?}, \
         process {:?}, {}",
        custody(&process),
        recording_summary(&installed.runs[0].metered)
    );
    let stored = stored_region_lanes(&rm, &installed.settled_root, r#""svc""#).await;
    assert_eq!(stored.len(), 1, "the service is stored");
    assert_eq!(
        stored,
        vec![vec![*lane]],
        "the stored service's region keeps the lane of the self-seal: static seals {:?}; stored \
         seals {:?}",
        rholang::rust::interpreter::accounting::rev_stack::region::resolved_signatures(&term),
        stored_region_signatures(&rm, &installed.settled_root, r#""svc""#).await
    );
}

#[tokio::test]
async fn a_seal_whose_owner_does_not_pay_stays_an_owner_region() {
    use casper::rust::v6::meter::seal_lanes;
    use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
    use rholang::rust::interpreter::compiler::compiler::Compiler;

    let (alice, proposer) = (party(), party());
    let (rm, genesis_root) = shard(&[(&alice, FUNDS)]).await;
    let inner = r#"contract @"other"(@n) = { @"out"!(n) }"#;
    let service = format!(
        r#"contract @"svc"(@n) = {{ @"out"!(n) }} | {{% {inner} %}}[# {{ {inner} }} ; 50000]"#
    );
    let funding: u64 = 50_000;
    let (process, pre) = funded_process(&rm, &genesis_root, &service, funding).await;
    let other = process_owner(&Compiler::source_to_adt(inner).expect("the inner process compiles"));
    let offered = envelope(
        &format!("{{% {service} %}}[# {{ {service} }}]"),
        1,
        &alice,
        funding,
        1,
    );
    let term = classified_term(&offered);
    let lanes = seal_lanes(&term);
    assert!(
        lanes.iter().any(|(owner, _)| owner == &process)
            && lanes.iter().any(|(owner, _)| owner == &other),
        "both seals have owners known before the run: {lanes:?}"
    );
    // Added by the ca-canary merge of 2026-11-28 (R-7): the control of the fill. The inner seal
    // declares its limit, so a fill with another writer limit keeps it and the service stays the
    // funded process; the gate, which fills with the signed limit, names that process as the payer
    // with the seal lanes of the unfilled term. Binds M7 `LimitFromWriterOnly` (FiringLimit.tla:
    // a bound is "its declared limit, or the signed limit of its writer"), the case of the
    // declared limit.
    {
        use casper::rust::v6::meter::EnvelopeDemand;
        use rholang::rust::interpreter::accounting::firing::fill_firing_limits;

        let mut refilled = Compiler::source_to_adt(&service).expect("the service compiles");
        fill_firing_limits(&mut refilled, funding + 1);
        assert_eq!(
            process_owner(&refilled),
            process,
            "the fill keeps the declared limit, so the service is the same process"
        );
        let classified = gate_classification(&rm, &pre, &offered).await;
        assert_eq!(
            classified.sealed,
            vec![process.clone()],
            "the fill does not change the payer: {classified:?}"
        );
        let EnvelopeDemand::Estimated(demand) = &classified.demand else {
            panic!("the install has an estimate: {classified:?}");
        };
        assert!(
            demand.seal_lanes.len() == lanes.len()
                && lanes.iter().all(|lane| demand.seal_lanes.contains(lane)),
            "the fill does not change the seal lanes: gate {:?}, unfilled {lanes:?}",
            demand.seal_lanes
        );
    }
    let installed = EnvelopeExecutor::new(rm.clone(), 2)
        .execute(&pre, vec![offered], block_data(&proposer))
        .await
        .expect("the service installs");
    assert_eq!(
        installed.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&installed)
    );
    assert_eq!(committed(&installed, 0), rev(funding));
    let table = owner_table(&installed.runs[0].metered);
    let summary = recording_summary(&installed.runs[0].metered);
    assert_eq!(
        stored_region_lanes(&rm, &installed.settled_root, r#""svc""#)
            .await
            .len(),
        1,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read
        // switch): the record lists no signatures; the owner table gives the listed custody keys.
        // The replaced lines were:
        // "the payer's own work is stored: owner table {table:?}, process {:?}, other {:?}, \
        //  {summary}; seal lanes {lanes:?}; static seals {:?}; listed seals {}",
        // custody(&process),
        // custody(&other),
        // rholang::rust::interpreter::accounting::rev_stack::region::resolved_signatures(&term),
        // owner_signature_detail(&installed.runs[0].metered)
        "the payer's own work is stored: owner table {table:?}, process {:?}, other {:?}, \
         {summary}; seal lanes {lanes:?}; static seals {:?}",
        custody(&process),
        custody(&other),
        rholang::rust::interpreter::accounting::rev_stack::region::resolved_signatures(&term)
    );
    assert!(
        stored_region_lanes(&rm, &installed.settled_root, r#""other""#)
            .await
            .is_empty(),
        "the unfunded owner's work is refused: owner table {table:?}, other {:?}, {summary}",
        custody(&other)
    );
    assert_eq!(
        table,
        vec![(custody(&other), U256::ZERO)],
        "only the seal's owner, who does not pay, is listed, with no budget: process {:?}, \
         {summary}",
        custody(&process)
    );
}

// Added by the ca-canary merge of 2026-11-28 (R-7): the wallet of `owner` at `root`, funded with
// `amount`, and the gate's classification of an envelope at a root, as `classify` computes it.
async fn funded_owner(
    rm: &RuntimeManager,
    root: &StateHash,
    owner: &WalletOwner,
    amount: u64,
) -> StateHash {
    use rholang::rust::interpreter::accounting::rev_stack::RevStacks;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .expect("the runtime resets to the root");
    RevStacks::over_hot_store(
        runtime
            .reducer
            .space
            .hot_store()
            .expect("the runtime has a native REV layer"),
    )
    .deposit(owner, rev(amount))
    .expect("the owner's wallet is funded");
    runtime.create_checkpoint().await.root.to_bytes_prost()
}

async fn gate_classification(
    rm: &RuntimeManager,
    pre: &StateHash,
    offered: &DeployEnvelope,
) -> casper::rust::v6::meter::Classified {
    use casper::rust::v6::meter::{classify, MeterSource};
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let policy = MeterSource::default()
        .policy(rm, pre)
        .await
        .expect("the meter policy reads")
        .expect("a protocol-6 root has a meter policy");
    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(pre))
        .await
        .expect("the runtime resets to the pre-state");
    classify(Some(policy.as_ref()), &runtime.reducer, offered).expect("the envelope classifies")
}

// Added by the ca-canary merge of 2026-11-28 (R-7): the gate reads the term that the run executes
// (lanes/coordinator/seal-identity-decisions.md, R-7 option (a)). The inner seal of the
// self-sealed service declares no limit, so the run fills it with the signed limit of its writer,
// and the service is the filled process. The gate's payer, its hold and its seal lane are those
// of the filled process, and they equal the owner and the lane of the service's region in the
// run. Binds M7 `LimitFromWriterOnly` (FiringLimit.tla: a bound is "its declared limit, or the
// signed limit of its writer"), the case of the writer's limit.
#[tokio::test]
async fn the_gate_names_the_payer_and_lane_of_the_filled_self_sealed_process() {
    use casper::rust::v6::meter::{seal_lanes, EnvelopeDemand};
    use rholang::rust::interpreter::accounting::firing::fill_firing_limits;
    use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
    use rholang::rust::interpreter::compiler::compiler::Compiler;

    let (alice, proposer) = (party(), party());
    let (rm, genesis_root) = shard(&[(&alice, FUNDS)]).await;
    let inner = r#"contract @"other"(@n) = { @"out"!(n) }"#;
    let service =
        format!(r#"contract @"svc"(@n) = {{ @"out"!(n) }} | {{% {inner} %}}[# {{ {inner} }}]"#);
    let funding: u64 = 50_000;
    let mut filled = Compiler::source_to_adt(&service).expect("the service compiles");
    let unfilled = process_owner(&filled);
    fill_firing_limits(&mut filled, funding);
    let payer = process_owner(&filled);
    assert_ne!(
        payer, unfilled,
        "the fill gives the inner seal its writer's limit, so the service is another process"
    );
    let pre = funded_owner(&rm, &genesis_root, &payer, funding).await;
    let other = process_owner(&Compiler::source_to_adt(inner).expect("the inner process compiles"));
    let offered = envelope(
        &format!("{{% {service} %}}[# {{ {service} }}]"),
        1,
        &alice,
        funding,
        1,
    );
    let classified = gate_classification(&rm, &pre, &offered).await;
    assert_eq!(
        classified.sealed,
        vec![payer.clone()],
        "the gate's payer is the filled service: {classified:?}"
    );
    let EnvelopeDemand::Estimated(demand) = &classified.demand else {
        panic!("the install has an estimate: {classified:?}");
    };
    let lane = demand
        .seal_lanes
        .iter()
        .find_map(|(owner, lane)| (owner == &payer).then_some(*lane))
        .expect("the gate holds the lane of the payer's seal");
    let unfilled_lanes = seal_lanes(&classified_term(&offered));
    assert!(
        unfilled_lanes
            .iter()
            .all(|(owner, unfilled_lane)| owner != &payer && unfilled_lane != &lane),
        "the unfilled term names another process and another lane: {unfilled_lanes:?}"
    );
    let installed = EnvelopeExecutor::new(rm.clone(), 2)
        .execute(&pre, vec![offered], block_data(&proposer))
        .await
        .expect("the service installs");
    assert_eq!(
        installed.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&installed)
    );
    let payer_wallet = wallet_channel_id(&payer);
    let held = installed.gate.entries[0]
        .commitments
        .iter()
        .filter(|commitment| commitment.wallet == payer_wallet)
        .fold(U256::ZERO, |sum, commitment| plus(sum, commitment.amount));
    assert_eq!(
        held,
        rev(funding),
        "the gate holds the limit on the wallet that pays: {:?}",
        installed.gate.entries[0].commitments
    );
    let table = owner_table(&installed.runs[0].metered);
    let summary = recording_summary(&installed.runs[0].metered);
    assert_eq!(
        table,
        vec![(custody(&other), U256::ZERO)],
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read
        // switch): the record lists no signatures; the compared table gives the listed custody
        // keys. The replaced lines were:
        // "the payer's region is a client region in the run, and only the inner seal's owner, who \
        //  does not pay, is listed: payer {:?}, {summary}; listed seals {}",
        // custody(&payer),
        // owner_signature_detail(&installed.runs[0].metered)
        "the payer's region is a client region in the run, and only the inner seal's owner, who \
         does not pay, is listed: payer {:?}, {summary}",
        custody(&payer)
    );
    assert_eq!(
        stored_region_lanes(&rm, &installed.settled_root, r#""svc""#).await,
        vec![vec![lane]],
        "the stored service's region has the gate's seal lane: stored seals {:?}",
        stored_region_signatures(&rm, &installed.settled_root, r#""svc""#).await
    );
    assert!(
        stored_region_lanes(&rm, &installed.settled_root, r#""other""#)
            .await
            .is_empty(),
        "the unfunded owner's work is refused: {summary}"
    );
}

#[tokio::test]
async fn a_deployer_seal_is_a_client_lane_of_its_signer() {
    use casper::rust::v6::meter::seal_lanes;
    use models::rust::deploy_envelope::DeployEnvelopeRef;
    use rholang::rust::interpreter::accounting::funding_sig;

    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, u128::from(LIMIT))]).await;
    let offered = envelope(
        r#"new d(`rho:system:deployerId`) in { {% contract @"svc"(@n) = { @"out"!(n) } %}[d] }"#,
        1,
        &alice,
        LIMIT,
        1,
    );
    let lanes = seal_lanes(&classified_term(&offered));
    let [(owner, lane)] = lanes.as_slice() else {
        panic!("the install has one seal whose owner is known before the run: {lanes:?}");
    };
    assert_eq!(owner, &alice.owner);
    let DeployEnvelopeRef::OfferedFunded(signed) = offered.view() else {
        panic!("the install is an offered envelope");
    };
    assert_ne!(
        *lane,
        funding_sig(signed).lane_hash(),
        "the deployer seal is not on the funding lane"
    );
    let installed = EnvelopeExecutor::new(rm.clone(), 2)
        .execute(&pre, vec![offered], block_data(&proposer))
        .await
        .expect("the contract installs");
    assert_eq!(
        installed.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&installed)
    );
    let held = committed(&installed, 0);
    let table = owner_table(&installed.runs[0].metered);
    assert_eq!(
        stored_region_lanes(&rm, &installed.settled_root, r#""svc""#).await,
        vec![vec![*lane]],
        "the signer's work under its deployer seal is stored: commitment {held:?} of {LIMIT}, \
         owner table {table:?}, signer {:?}, {}",
        custody(&alice.owner),
        recording_summary(&installed.runs[0].metered)
    );
    assert!(
        table.is_empty(),
        "the deployer seal's region is a client region: commitment {held:?} of {LIMIT}, {table:?}"
    );
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, part 3a): the close-order rows
// of casper (lanes/CO requests-for-S5C.md, T-S5C-1 and T-S5C-2; recording format revision 2,
// Part 4, "Close order"). A block of offered deploys for the block executor.
fn offered_block(
    hash: &'static [u8],
    envelopes: Vec<DeployEnvelope>,
    proposer: &Party,
) -> BlockMessage {
    let mut deploys = Vec::with_capacity(envelopes.len());
    for envelope in envelopes {
        deploys.push(ProcessedUserDeploy::Offered(
            OfferedProcessedDeploy::ordered(envelope).expect("an ordered body entry"),
        ));
    }
    BlockMessage {
        block_hash: Bytes::from_static(hash),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys,
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender: proposer.pk.bytes.clone(),
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    }
}

// T-S5C-2 (P; revision 1 Part 4 :1023): binds R3-7 (b), "the handle marks the close". User runs call
// REV natives with no close handle (`CloseHolds::close_order` is `None` outside the close), so no
// step of theirs takes a turn: play writes an empty tag 23, and replay accepts the block.
#[tokio::test]
async fn user_run_records_no_close_order() {
    use casper::rust::v6::block_record::BlockRecord;
    use casper::rust::v6::record::Prior;

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS), (&bob, FUNDS)]).await;
    let block = offered_block(
        b"v6-user-run-records-no-close-order",
        vec![
            envelope(&transfer(&bob, 7), 1, &alice, LIMIT, 1),
            envelope(&transfer(&alice, 5), 2, &bob, LIMIT, 1),
        ],
        &proposer,
    );
    let executor = BlockExecutor::new(rm.clone(), 2);
    let record = executor
        .execute(&pre, &block)
        .await
        .expect("the block executes");
    let outcomes: Vec<_> = record
        .executed()
        .iter()
        .map(|entry| entry.outcome)
        .collect();
    assert_eq!(
        outcomes,
        vec![EnvelopeOutcome::Completed, EnvelopeOutcome::Completed],
        "{:?}",
        record.gate()
    );
    assert_eq!(record.void_reason(), None);
    assert!(
        record.close_order().is_empty(),
        "the user runs' REV natives take no turn, and this close takes no REV step: {:?}",
        record.close_order()
    );
    let decoded = BlockRecord::decode(&record.encode()).expect("the record decodes");
    assert!(decoded.close_order().is_empty());
    let replayed = executor.replay_after(&decoded, &block, &Prior::new()).await;
    assert!(
        matches!(&replayed, Ok(root) if root == record.post_root()),
        "replay accepts the block: {replayed:?}"
    );
}

// T-S5C-1 (NC; revision 2 Part 4 :1117, refinement 1): binds the invariant `StallIsDiffers` and the
// control `StallAsCloseFailedUnsafe` of model 6.4 (`NativeCloseOrder`). The record claims that the
// close failed (void reason (d)), and its tag 23 holds the cyclic lists of C1 for the both-ways
// trace (a: [b2, a1], b: [a2, b1]). Replay reads the close order's outcome before the void reason,
// so it returns Differs and does not accept the claimed close failure. This close (the empty state)
// takes no step, so the lists stay unconsumed; the stall itself needs request R-8 (the evaluation
// progress of the close replay), and its rholang half is `close_replay_with_cyclic_order_stalls_as_differs`.
#[tokio::test]
async fn close_stall_with_a_claimed_close_failure_differs() {
    use casper::rust::v6::backend::ReplayFailureV6;
    use casper::rust::v6::block_record::BlockRecord;
    use casper::rust::v6::record::{Prior, VoidReason};
    use rholang::rust::interpreter::accounting::rev_stack::close_order::step_id;
    use rholang::rust::interpreter::accounting::rev_stack::{
        wallet_channel_id_of, CloseChannelOrder, TokenKind,
    };

    let (a, b, proposer) = (party(), party(), party());
    let (rm, _) = shard(&[(&proposer, FUNDS)]).await;
    let empty = RuntimeManager::empty_state_hash_fixed();
    let executor = BlockExecutor::new(rm.clone(), 2);
    let block = offered_block(b"v6-close-stall-claimed-failure", Vec::new(), &proposer);
    let record = executor
        .execute(&empty, &block)
        .await
        .expect("the block executes");
    assert_eq!(record.void_reason(), Some(VoidReason::CloseFailed));
    assert!(record.close_order().is_empty());
    let honest = executor.replay_after(&record, &block, &Prior::new()).await;
    assert!(honest.is_ok(), "the honest (d) record replays: {honest:?}");
    let (a1, a2) = (
        step_id(b"close transfer a", 0),
        step_id(b"close transfer a", 1),
    );
    let (b1, b2) = (
        step_id(b"close transfer b", 0),
        step_id(b"close transfer b", 1),
    );
    let mut cyclic = vec![
        CloseChannelOrder {
            channel: wallet_channel_id_of(&a.owner, &TokenKind::rev()),
            steps: vec![b2.to_vec(), a1.to_vec()],
        },
        CloseChannelOrder {
            channel: wallet_channel_id_of(&b.owner, &TokenKind::rev()),
            steps: vec![a2.to_vec(), b1.to_vec()],
        },
    ];
    cyclic.sort_by(|left, right| left.channel.cmp(&right.channel));
    let forged = record
        .clone()
        .with_close_order(cyclic)
        .expect("the cyclic lists are well formed");
    let decoded = BlockRecord::decode(&forged.encode()).expect("the forged record decodes");
    assert_eq!(decoded.void_reason(), Some(VoidReason::CloseFailed));
    match executor.replay_after(&decoded, &block, &Prior::new()).await {
        Err(ReplayFailureV6::Differs(message)) => {
            assert!(message.contains("the close order"), "{message}")
        }
        other => panic!("a close-order mismatch with a claimed close failure differs: {other:?}"),
    }
}

// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended; the native replay of a run
// whose recorded evidence leaves out its operation, with no attempts, `used` 0, an empty journal
// and an empty user log, and whose record claims a user failure, fails with an error that
// `ReplayFailureV6::classify` gives as Differs).
#[tokio::test]
async fn a_claimed_user_failure_that_leaves_out_the_runs_operation_differs_in_replay() {
    use casper::rust::util::rholang::costacc::production_limits::offered_funded_v6_recording_limits;
    use casper::rust::v6::backend::ReplayFailureV6;
    // Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): the test names the
    // error `Unrecorded`. It was:
    // use rholang::rust::interpreter::accounting::{
    //     decode_native_budget_recording, encode_native_budget_recording,
    //     encode_native_operation_journal,
    // };
    use rholang::rust::interpreter::accounting::{
        decode_native_budget_recording, encode_native_budget_recording,
        encode_native_operation_journal, NativeReplayError,
    };

    let (alice, proposer) = (party(), party());
    let (rm, root) = shard(&[(&alice, FUNDS)]).await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &root,
            vec![envelope(r#"@"rp"!(1)"#, 1, &alice, LIMIT, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the run executes");
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&played)
    );
    let honest = executor
        .replay_recorded(
            &root,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the honest run replays");
    assert_eq!(honest.outcomes, played.outcomes);
    let limits = offered_funded_v6_recording_limits();
    let mut forged = played.processed.clone();
    let mut recording = decode_native_budget_recording(&forged[0].evidence.recording, limits)
        .expect("the recording decodes");
    assert!(
        !recording.attempts.is_empty(),
        "the honest run records the attempts of its operation"
    );
    recording.attempts = Arc::from([]);
    recording.used = 0;
    forged[0].evidence.recording = Bytes::from(
        encode_native_budget_recording(&recording, limits).expect("the forged recording encodes"),
    );
    forged[0].evidence.operations = Bytes::from(
        encode_native_operation_journal(&[], &recording.paths, limits)
            .expect("the empty journal encodes"),
    );
    forged[0].deploy_log = Vec::new();
    forged[0].is_failed = true;
    forged[0].byte_phlo = 0;
    match executor
        .replay_recorded(&root, forged, &played.gate.entries, block_data(&proposer))
        .await
    {
        Err(error) => match ReplayFailureV6::classify(error) {
            // Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): the replay
            // fails with `Unrecorded`. It was:
            // ReplayFailureV6::Differs(message) => assert!(
            //     message.contains("native replay"),
            //     "the native replay rejects the left-out operation: {message}"
            // ),
            ReplayFailureV6::Differs(message) => assert!(
                message.contains(&NativeReplayError::Unrecorded.to_string()),
                "the native replay rejects the left-out operation with `Unrecorded`: {message}"
            ),
            ReplayFailureV6::Fault(error) => {
                panic!("a left-out operation is not an availability fault: {error:?}")
            }
        },
        Ok(replayed) => panic!(
            "a claimed user failure that leaves out the run's operation differs, and the replay \
             accepted it with the outcomes {:?}, the COMM and byte phlo {:?} and the settlement \
             {:?}",
            replayed.outcomes,
            replayed
                .runs
                .iter()
                .map(|run| (run.comm_phlo, run.byte_phlo))
                .collect::<Vec<_>>(),
            replayed.settlement
        ),
    }
}

// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended; an honest run in which one
// branch aborts while its sibling branches send and receive is a user failure whose block replays
// completely, so that its record is fixed).
#[tokio::test]
async fn an_aborted_branch_beside_sibling_operations_replays_and_its_record_is_fixed() {
    use casper::rust::v6::block_record::BlockRecord;
    use casper::rust::v6::record::Prior;
    use models::rust::casper::protocol::casper_message::Event;

    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS)]).await;
    let term = r#"new abort(`rho:execution:abort`) in { abort!("g1") } |
        @"g1-a"!(1) | @"g1-b"!(2) | for (_ <- @"g1-a") { Nil }"#;
    let block = offered_block(
        b"v6-an-aborted-branch-beside-sibling-operations",
        vec![envelope(term, 1, &alice, LIMIT, 1)],
        &proposer,
    );
    let executor = BlockExecutor::new(rm.clone(), 2);
    let record = executor
        .execute(&pre, &block)
        .await
        .expect("the block executes");
    let executed = record.executed();
    let outcomes: Vec<_> = executed.iter().map(|entry| entry.outcome).collect();
    assert_eq!(
        outcomes,
        vec![EnvelopeOutcome::UserFailure],
        "{:?}",
        record.gate()
    );
    let comms = executed[0]
        .user_log
        .iter()
        .filter(|event| matches!(event, Event::Comm(_)))
        .count();
    assert_eq!(
        comms, 2,
        "the record holds the COMM of the abort and the COMM of the sibling branches: {:?}",
        executed[0].user_log
    );
    let decoded = BlockRecord::decode(&record.encode()).expect("the record decodes");
    let replayed = executor.replay_after(&decoded, &block, &Prior::new()).await;
    assert!(
        matches!(&replayed, Ok(root) if root == record.post_root()),
        "the replay is complete and the record is fixed: {replayed:?}"
    );
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 to 3 and 26; step 5, part 3b, items 5
// to 7): the block rows of the native replay (`meter::replay`): seal limits, owner tables and
// draws, firings, the R-1 peek, and the close replay stall. Each test names the model invariant or
// control that it binds.
const PART_3B_LIMIT: u64 = 5_000_000;

const STALL_BOUND: std::time::Duration = std::time::Duration::from_secs(120);

async fn stored_data_limits(
    rm: &RuntimeManager,
    root: &StateHash,
    channel: &str,
) -> Vec<Vec<Option<u64>>> {
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .expect("the runtime resets to the root");
    let channel = Compiler::source_to_adt(channel).expect("the channel compiles");
    let data = runtime.get_data(&channel).await;
    let mut limits = Vec::with_capacity(data.len());
    limits.extend(data.iter().map(|datum| {
        datum
            .a
            .cost_authority
            .iter()
            .flat_map(|authority| authority.regions.iter())
            .map(|region| region.firing_limit)
            .collect::<Vec<_>>()
    }));
    limits
}

async fn installed_service(
    rm: &Arc<RuntimeManager>,
    root: &StateHash,
    owner: &Party,
    proposer: &Party,
    contract: &str,
) -> StateHash {
    let install = format!(r#"new d(`rho:system:deployerId`) in {{ {contract} }}"#);
    let installed = EnvelopeExecutor::new(rm.clone(), 2)
        .execute(
            root,
            vec![envelope(&install, 1, owner, LIMIT, 1)],
            block_data(proposer),
        )
        .await
        .expect("the owner's contract installs");
    assert_eq!(
        installed.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&installed)
    );
    installed.settled_root
}

// Item 5 (P): binds M7 `LimitFromWriterOnly` (FiringLimit.tla), the case of a declared limit. A
// seal that declares its limit keeps it in play, and replay stores the same term.
#[tokio::test]
async fn a_declared_seal_limit_stays_in_play_and_replay() {
    use casper::rust::v6::block_record::BlockRecord;
    use casper::rust::v6::record::Prior;

    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS)]).await;
    let term = r#"new d(`rho:system:deployerId`) in { {% @"seal-declared"!(1) %}[d ; 700] }"#;
    let block = offered_block(
        b"v6-a-declared-seal-limit-stays",
        vec![envelope(term, 1, &alice, LIMIT, 1)],
        &proposer,
    );
    let executor = BlockExecutor::new(rm.clone(), 2);
    let record = executor
        .execute(&pre, &block)
        .await
        .expect("the block executes");
    let outcomes: Vec<_> = record
        .executed()
        .iter()
        .map(|entry| entry.outcome)
        .collect();
    assert_eq!(
        outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        record.gate()
    );
    let limits = stored_data_limits(&rm, record.post_root(), r#""seal-declared""#).await;
    assert!(
        limits.len() == 1 && limits[0].contains(&Some(700)),
        "the declared limit stays as declared: {limits:?}"
    );
    let decoded = BlockRecord::decode(&record.encode()).expect("the record decodes");
    let replayed = executor.replay_after(&decoded, &block, &Prior::new()).await;
    assert!(
        matches!(&replayed, Ok(root) if root == record.post_root()),
        "replay stores the term that play stored: {replayed:?}"
    );
}

// Items 5 and 8 (P): binds M7 `LimitFromWriterOnly` (FiringLimit.tla), the case of the writer's
// limit. Play fills a seal that declares no limit with the signed phloLimit (F:365), and replay
// must store the same filled term. Replay fills seals when request R-12 lands (S6 item 12).
#[tokio::test]
async fn play_and_replay_store_the_same_filled_seal() {
    use casper::rust::v6::block_record::BlockRecord;
    use casper::rust::v6::record::Prior;

    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS)]).await;
    let term = r#"new d(`rho:system:deployerId`) in { {% @"seal-filled"!(1) %}[d] }"#;
    let block = offered_block(
        b"v6-play-and-replay-fill-one-seal",
        vec![envelope(term, 1, &alice, LIMIT, 1)],
        &proposer,
    );
    let executor = BlockExecutor::new(rm.clone(), 2);
    let record = executor
        .execute(&pre, &block)
        .await
        .expect("the block executes");
    let outcomes: Vec<_> = record
        .executed()
        .iter()
        .map(|entry| entry.outcome)
        .collect();
    assert_eq!(
        outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        record.gate()
    );
    let limits = stored_data_limits(&rm, record.post_root(), r#""seal-filled""#).await;
    assert!(
        limits.len() == 1 && limits[0].contains(&Some(LIMIT)) && !limits[0].contains(&None),
        "play fills the seal with the signed limit: {limits:?}"
    );
    let decoded = BlockRecord::decode(&record.encode()).expect("the record decodes");
    let replayed = executor.replay_after(&decoded, &block, &Prior::new()).await;
    assert!(
        matches!(&replayed, Ok(root) if root == record.post_root()),
        "replay stores the filled term that play stored: {replayed:?}"
    );
}

// Item 5 (P): binds `DrawOwnersVerified`, `HonestFinalPassAccepted` and `FixpointReplaysAsToday`
// of `NativeOwnerRefusal` (option G). The owner's purse pays the firing of its contract. Replay
// binds the recorded owner table with no store read, verifies the entries that it read, passes the
// end check, and derives the same owner draws.
#[tokio::test]
async fn an_owner_paid_firing_replays_with_the_same_owner_table_and_draws() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[(&alice, FUNDS), (&bob, FUNDS)]).await;
    let root = installed_service(
        &rm,
        &genesis,
        &alice,
        &proposer,
        r#"{% contract @"replayed-svc"(_) = { Nil } %}[d ; 50000]"#,
    )
    .await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &root,
            vec![envelope(r#"@"replayed-svc"!(0)"#, 2, &bob, LIMIT, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the call executes");
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&played)
    );
    let table = owner_table(&played.runs[0].metered);
    assert!(
        table
            .iter()
            .any(|(listed, _)| *listed == custody(&alice.owner)),
        "the call lists the owner's purse: {table:?}, {}",
        recording_summary(&played.runs[0].metered)
    );
    let replayed = executor
        .replay_recorded(
            &root,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the call replays");
    assert_eq!(replayed.outcomes, played.outcomes);
    assert_eq!(
        replayed.runs[0].metered.owner_draws,
        played.runs[0].metered.owner_draws
    );
    assert_eq!(replayed.settlement, played.settlement);
    assert_eq!(replayed.settled_root, played.settled_root);
    assert!(
        played.runs[0]
            .metered
            .owner_draws
            .contains_key(&wallet_channel_id(&alice.owner)),
        "the owner pays the firing of its contract: draws {:?}, {}",
        played.runs[0].metered.owner_draws,
        recording_summary(&played.runs[0].metered)
    );
}

// Item 5 (NC): binds `ForgedEntryRejected` of `NativeOwnerRefusal` (control `UnverifiedReadEntry`).
// The record raises the budget of the listed owner entry by one. Replay reads that entry and
// verifies it at the pre-state after the drain, so the record differs.
#[tokio::test]
async fn a_raised_owner_budget_in_the_record_differs_in_replay() {
    use casper::rust::util::rholang::costacc::production_limits::offered_funded_v6_recording_limits;
    use casper::rust::v6::backend::ReplayFailureV6;
    use casper::rust::v6::block_record::{BlockRecord, BlockRecordProto};
    use casper::rust::v6::record::Prior;
    use prost::Message;
    use rholang::rust::interpreter::accounting::{
        decode_native_budget_recording, encode_native_budget_recording,
    };

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[(&alice, FUNDS), (&bob, FUNDS)]).await;
    let root = installed_service(
        &rm,
        &genesis,
        &alice,
        &proposer,
        r#"{% contract @"forged-budget-svc"(_) = { Nil } %}[d ; 50000]"#,
    )
    .await;
    let block = offered_block(
        b"v6-a-raised-owner-budget-differs",
        vec![envelope(r#"@"forged-budget-svc"!(0)"#, 2, &bob, LIMIT, 1)],
        &proposer,
    );
    let executor = BlockExecutor::new(rm.clone(), 2);
    let record = executor
        .execute(&root, &block)
        .await
        .expect("the block executes");
    let outcomes: Vec<_> = record
        .executed()
        .iter()
        .map(|entry| entry.outcome)
        .collect();
    assert_eq!(
        outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        record.gate()
    );
    let honest = BlockRecord::decode(&record.encode()).expect("the record decodes");
    let replayed = executor.replay_after(&honest, &block, &Prior::new()).await;
    assert!(
        matches!(&replayed, Ok(post) if post == record.post_root()),
        "the honest record replays: {replayed:?}"
    );
    let limits = offered_funded_v6_recording_limits();
    let mut proto =
        BlockRecordProto::decode(record.encode().as_ref()).expect("the record decodes as a proto");
    let mut recording = decode_native_budget_recording(&proto.entries[0].native_recording, limits)
        .expect("the recording decodes");
    assert_eq!(
        recording.owner_table.len(),
        1,
        "the call lists the owner's purse"
    );
    let mut entries = recording.owner_table.to_vec();
    // Changed by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch,
    // S5-R): an entry is a custody key and its fields. It was:
    // entries[0].budget = entries[0]
    //     .budget
    //     .checked_add(U256::ONE)
    //     .expect("the raised owner budget fits U256");
    entries[0].1.budget = entries[0]
        .1
        .budget
        .checked_add(U256::ONE)
        .expect("the raised owner budget fits U256");
    recording.owner_table = entries.into();
    proto.entries[0].native_recording = Bytes::from(
        encode_native_budget_recording(&recording, limits).expect("the forged recording encodes"),
    );
    let forged = BlockRecord::decode(&proto.encode_to_vec()).expect("the forged record decodes");
    match executor.replay_after(&forged, &block, &Prior::new()).await {
        Err(ReplayFailureV6::Differs(message)) => {
            assert!(message.contains("owner budget"), "{message}")
        }
        other => panic!("a raised owner budget differs: {other:?}"),
    }
}

// Item 5 (P): binds `FiringsListOrderFree` of `NativeFiringRecord` (revision 1 Point 4). The
// firings of a run are its granted COMM attempts with a plan, in attempt order, so replay derives
// the same list whatever order the firings finish in.
#[tokio::test]
async fn the_firings_of_a_run_are_listed_in_attempt_order_in_play_and_replay() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[(&alice, FUNDS), (&bob, FUNDS)]).await;
    let root = installed_service(
        &rm,
        &genesis,
        &alice,
        &proposer,
        r#"{% contract @"listed-svc"(_) = { Nil } %}[d ; 50000]"#,
    )
    .await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &root,
            vec![envelope(
                r#"@"listed-svc"!(0) | @"listed-svc"!(1)"#,
                2,
                &bob,
                LIMIT,
                1,
            )],
            block_data(&proposer),
        )
        .await
        .expect("the calls execute");
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        verdicts(&played)
    );
    let firings = &played.runs[0].metered.firings;
    assert_eq!(
        firings.len(),
        2,
        "each granted COMM with a plan is a firing: {firings:?}, {}",
        recording_summary(&played.runs[0].metered)
    );
    assert!(
        firings.iter().all(|firing| firing.bound == 50_000
            && !firing.exhausted
            && firing.payer == vec![custody(&alice.owner)]),
        "the owner's purse pays each firing under its declared bound: {firings:?}"
    );
    let replayed = executor
        .replay_recorded(
            &root,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the calls replay");
    assert_eq!(
        &replayed.runs[0].metered.firings, firings,
        "replay derives the same list"
    );
    assert_eq!(replayed.settled_root, played.settled_root);
}

// Item 5 (NC): binds `FiringExhaustedOutcome` of `NativeFiringRecord` (revision 1 Point 3, control
// `ExhaustionFlagDropped`). The firing's work passes its declared bound, so the run fails with
// `FiringExhausted` in play and in replay, and the firing is listed as exhausted.
#[tokio::test]
async fn an_exhausted_firing_fails_its_run_in_play_and_replay() {
    use casper::rust::v6::meter::RunFailure;

    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[(&alice, FUNDS), (&bob, FUNDS)]).await;
    let root = installed_service(
        &rm,
        &genesis,
        &alice,
        &proposer,
        r#"{% contract @"exhausted-svc"(_) = { @"exhausted-out"!(1) | @"exhausted-out"!(2) } %}[d ; 1]"#,
    )
    .await;
    let executor = EnvelopeExecutor::new(rm.clone(), 2);
    let played = executor
        .execute(
            &root,
            vec![envelope(r#"@"exhausted-svc"!(0)"#, 2, &bob, LIMIT, 1)],
            block_data(&proposer),
        )
        .await
        .expect("the call executes");
    assert_eq!(
        played.runs[0].failure,
        Some(RunFailure::FiringExhausted),
        "{:?}, {}, firings {:?}, comm phlo {}, byte phlo {}",
        verdicts(&played),
        recording_summary(&played.runs[0].metered),
        played.runs[0].metered.firings,
        played.runs[0].comm_phlo,
        played.runs[0].byte_phlo
    );
    let firings = &played.runs[0].metered.firings;
    assert!(
        firings.len() == 1 && firings[0].exhausted && firings[0].charged == firings[0].bound,
        "the firing is listed as exhausted: {firings:?}"
    );
    let replayed = executor
        .replay_recorded(
            &root,
            played.processed.clone(),
            &played.gate.entries,
            block_data(&proposer),
        )
        .await
        .expect("the call replays");
    assert_eq!(replayed.runs[0].failure, Some(RunFailure::FiringExhausted));
    assert_eq!(&replayed.runs[0].metered.firings, firings);
    assert_eq!(replayed.settled_root, played.settled_root);
}

// Item 7 (P): R-1 at block level (lane R1D's open item 3). The deployment calls MakeMint, a genesis
// contract. The deposit of one purse into another peeks the mint's log (MakeMint.rho:130), a datum
// that the mint's system body sent in the same run. Play succeeds, and replay gives the same result
// and the same record.
#[tokio::test]
async fn a_peek_of_a_datum_that_a_system_body_sent_replays_as_played() {
    use casper::rust::v6::block_record::BlockRecord;
    use casper::rust::v6::record::Prior;
    use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoString};

    let (alice, proposer) = (party(), party());
    let (rm, pre) = shard(&[(&alice, FUNDS)]).await;
    let term = r#"new rl(`rho:registry:lookup`), mintCh in {
      rl!(`rho:system:makeMint`, *mintCh) |
      for (@(_, MakeMint) <- mintCh) {
        new mintRet, fromRet, toRet, deposited, balance in {
          @MakeMint!(*mintRet) |
          for (@mint <- mintRet) {
            @mint!("makePurse", 10, *fromRet) | @mint!("makePurse", 0, *toRet) |
            for (@from <- fromRet & @to <- toRet) {
              @to!("deposit", 4, from, *deposited) |
              for (@ok <- deposited) {
                @to!("getBalance", *balance) |
                for (@b <- balance) { @"r1-block-peek"!(ok and b == 4n) }
              }
            }
          }
        }
      }
    }"#;
    let block = offered_block(
        b"v6-a-system-body-peek-replays",
        vec![envelope(term, 1, &alice, PART_3B_LIMIT, 1)],
        &proposer,
    );
    let executor = BlockExecutor::new(rm.clone(), 2);
    let record = executor
        .execute(&pre, &block)
        .await
        .expect("the block executes");
    let outcomes: Vec<_> = record
        .executed()
        .iter()
        .map(|entry| entry.outcome)
        .collect();
    assert_eq!(
        outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        record.gate()
    );
    let answers = rm
        .get_data(
            record.post_root().clone(),
            &RhoString::create_par("r1-block-peek".to_string()),
        )
        .await
        .expect("the answer reads");
    assert_eq!(
        answers.iter().map(RhoBoolean::unapply).collect::<Vec<_>>(),
        vec![Some(true)],
        "the deposit peeks the mint's log and succeeds"
    );
    let decoded = BlockRecord::decode(&record.encode()).expect("the record decodes");
    let replayed = executor.replay_after(&decoded, &block, &Prior::new()).await;
    assert!(
        matches!(&replayed, Ok(root) if root == record.post_root()),
        "replay gives the same result and the same record: {replayed:?}"
    );
}

async fn bonded_shard(
    funded: &[(&Party, u128)],
    stake: u64,
    maximum_bond: u64,
) -> (Arc<RuntimeManager>, StateHash, PublicKey) {
    use shared::rust::token_amount::TokenAmount;

    let rm = mk_runtime_manager(
        "v6-meter-block-close",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
    rm.set_protocol_v6(true);
    let (validator_keys, _, mut genesis) =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    genesis.proof_of_stake.epoch_length = 1000;
    genesis.proof_of_stake.quarantine_length = 10;
    genesis.proof_of_stake.minimum_bond = TokenAmount::from(1u64);
    genesis.proof_of_stake.maximum_bond = TokenAmount::from(maximum_bond);
    genesis.proof_of_stake.number_of_active_validators = 100;
    for validator in genesis.proof_of_stake.validators.iter_mut() {
        validator.stake = TokenAmount::from(stake);
    }
    let validator = validator_keys
        .first()
        .map(|(_, pk)| pk.clone())
        .expect("the genesis has one validator");
    let mut vaults = Vec::with_capacity(funded.len() + 1);
    for (who, balance) in funded {
        vaults.push(Vault {
            vault_address: VaultAddress::from_public_key(&who.pk)
                .expect("a secp256k1 key has a vault address"),
            initial_balance: TokenAmount::new((*balance).into())
                .expect("a genesis balance is a token amount"),
        });
    }
    vaults.push(Vault {
        vault_address: VaultAddress::from_public_key(&validator)
            .expect("a secp256k1 key has a vault address"),
        initial_balance: TokenAmount::new(FUNDS.into())
            .expect("a genesis balance is a token amount"),
    });
    genesis.vaults = vaults;
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .expect("the protocol-6 genesis block is built");
    (
        Arc::new(rm),
        block.body.state.post_state_hash.clone(),
        validator,
    )
}

async fn refused_deposits_block(
    hash: &'static [u8],
) -> (
    BlockExecutor,
    BlockMessage,
    casper::rust::v6::block_record::BlockRecord,
) {
    let (alice, proposer) = (party(), party());
    let (rm, pre, validator) = bonded_shard(&[(&alice, FUNDS)], 1_000, 1_000).await;
    let target = hex::encode(&validator.bytes);
    let mut parts = Vec::with_capacity(2);
    for stash in ["stall-first", "stall-second"] {
        parts.push(format!(
            r#"new deposited, registered in {{
                 rb!("delegate", (*d, "{target}".hexToBytes(), 400n), *deposited) |
                 for (@deposit <- deposited) {{
                   match deposit {{
                     (true, receipt) => {{
                       @"{stash}-receipt"!(receipt) |
                       @PoS!("delegate", receipt, "{target}".hexToBytes(), 400n, *registered)
                     }}
                     (false, why) => {{ @"{stash}-deposit"!(why) }}
                   }}
                 }} |
                 for (@r <- registered) {{ @"{stash}"!(r) }}
               }}"#
        ));
    }
    let term = format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{ {} }}
           }}"#,
        parts.join(" | ")
    );
    let block = offered_block(
        hash,
        vec![envelope(&term, 1, &alice, PART_3B_LIMIT, 1)],
        &proposer,
    );
    let executor = BlockExecutor::new(rm, 2);
    let record = executor
        .execute(&pre, &block)
        .await
        .expect("the block executes");
    let outcomes: Vec<_> = record
        .executed()
        .iter()
        .map(|entry| entry.outcome)
        .collect();
    assert_eq!(
        outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        record.gate()
    );
    assert_eq!(record.void_reason(), None);
    assert!(
        !record.close_order().is_empty(),
        "the close returns the refused deposits in REV steps"
    );
    (executor, block, record)
}

// Item 6 (NC; request R-8): binds `StallIsDiffers` of model 6.4 (`NativeCloseOrder`; control
// `NoProgressWord`). The close returns two refused deposits, and tag 23 puts an id that no close
// step has first on one channel. The real step waits for that turn, so the close replay stalls,
// and the stall is Differs within the bound.
#[tokio::test]
async fn a_phantom_close_step_in_the_record_differs_without_a_hang() {
    use casper::rust::v6::backend::ReplayFailureV6;
    use casper::rust::v6::block_record::BlockRecord;
    use casper::rust::v6::record::Prior;
    use rholang::rust::interpreter::accounting::rev_stack::close_order::step_id;

    let (executor, block, record) =
        refused_deposits_block(b"v6-a-phantom-close-step-differs").await;
    let honest = executor
        .replay_after(
            &BlockRecord::decode(&record.encode()).expect("the record decodes"),
            &block,
            &Prior::new(),
        )
        .await;
    assert!(
        matches!(&honest, Ok(root) if root == record.post_root()),
        "the honest record replays: {honest:?}"
    );
    let mut phantom = record.close_order().to_vec();
    phantom[0]
        .steps
        .insert(0, step_id(b"no close step has this id", 0).to_vec());
    let forged = record
        .clone()
        .with_close_order(phantom)
        .expect("the forged lists are well formed");
    let decoded = BlockRecord::decode(&forged.encode()).expect("the forged record decodes");
    let replayed = tokio::time::timeout(
        STALL_BOUND,
        executor.replay_after(&decoded, &block, &Prior::new()),
    )
    .await
    .expect("the forged replay ends within the bound");
    assert!(
        matches!(&replayed, Err(ReplayFailureV6::Differs(message)) if message.contains("stalled")),
        "a phantom close step stalls as Differs: {replayed:?}"
    );
}

// Item 6 (NC; request R-8): binds `StallIsDiffers` of model 6.4 (`NativeCloseOrder`; control
// `NoProgressWord`). The close takes steps on two channels. Tag 23 lists the first step of each
// channel first on the other channel too, so each of the two steps waits for the other's turn,
// the close replay stalls, and the stall is Differs within the bound.
#[tokio::test]
async fn a_cyclic_close_order_of_real_steps_differs_without_a_hang() {
    use casper::rust::v6::backend::ReplayFailureV6;
    use casper::rust::v6::block_record::BlockRecord;
    use casper::rust::v6::record::Prior;

    let (executor, block, record) =
        refused_deposits_block(b"v6-a-cyclic-close-order-differs").await;
    let order = record.close_order().to_vec();
    assert!(
        order.len() >= 2,
        "the close takes steps on two channels: {order:?}"
    );
    let (first, second) = (order[0].steps[0].clone(), order[1].steps[0].clone());
    assert!(
        !order[1].steps.contains(&first) && !order[0].steps.contains(&second),
        "each of the two steps runs on one of the two channels: {order:?}"
    );
    let mut cyclic = order.clone();
    cyclic[0].steps.insert(0, second);
    cyclic[1].steps.insert(0, first);
    let forged = record
        .clone()
        .with_close_order(cyclic)
        .expect("the cyclic lists are well formed");
    let decoded = BlockRecord::decode(&forged.encode()).expect("the forged record decodes");
    let replayed = tokio::time::timeout(
        STALL_BOUND,
        executor.replay_after(&decoded, &block, &Prior::new()),
    )
    .await
    .expect("the forged replay ends within the bound");
    assert!(
        matches!(&replayed, Err(ReplayFailureV6::Differs(message)) if message.contains("stalled")),
        "a cyclic close order stalls as Differs: {replayed:?}"
    );
}
