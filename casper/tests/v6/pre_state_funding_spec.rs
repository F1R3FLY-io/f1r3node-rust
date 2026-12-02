// Added by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, S3-U and arbitration R3-2):
// the casper side of the funded bit of a compound vault that the owner table does not list. Every
// v6 owner binding reads the bit from the block's pre-state R through `BlockPurses::balance`, the
// function of the funded marks, so play and replay read one bit (U5). Play discovers an unlisted
// funded vault and draws from it by Rule 3; replay's journal check, with the binding that replay
// builds at R, accepts the journal of play. Changed by the ca-canary merge of 2026-11-25 (part 4b,
// C1T; recording-format revision 2, option G): replay binds the recorded table, so the journal
// check accepts the journal of play also with the opposite bit, and the check of the read entries
// after the drain (`OwnerBudgets::verify_reads`) rejects that replay. The sentence ended: "accepts
// the journal of play, and with the opposite bit it rejects the journal (the control of S5-R's
// `replay_of_an_unlisted_funded_vault_matches_play`)." A failed read is a Fault
// (s3u-design.md:99-104). The joint service is installed by a native evaluation of an offered
// envelope that its installer signs, outside the gate, because the gate refuses a compound seal
// with a hash component (`admissible`), a trusted install runs as Unit and so may not name the
// installer, an unmetered install stores its regions at price 0 (an owner at price 0 draws
// nothing), and the test is about the run that calls it.
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use casper::rust::errors::CasperError;
use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, S3-U): the joint service
// is installed natively from an offered envelope, so these imports are unused. They were:
// use casper::rust::rholang::runtime::RuntimeOps;
// use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::costacc::production_limits::{
    offered_funded_v6_recording_limits, offered_funded_v6_replay_limits,
};
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::util::rholang::tools::Tools;
use casper::rust::v6::backend::ReplayFailureV6;
use casper::rust::v6::block_record::EnvelopeOutcome;
use casper::rust::v6::executor::{EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::gate::{
    CommitmentTable, GateEntry, GateOutcome, StoreReader, Verdict, WalletReader,
};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read switch):
// the recorded table is built by `v6_recorded_owner_table`. It was:
// use casper::rust::v6::meter::{
//     check_pre_state_funding, owner_binding, v6_purse_of, MeterPolicy, MeterSource, OwnerBudgets,
// };
use casper::rust::v6::meter::{
    check_pre_state_funding, owner_binding, v6_purse_of, v6_recorded_owner_table, MeterPolicy,
    MeterSource, OwnerBudgets,
};
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use casper::rust::v6::surface::BlockPurses;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::{CostSignature, CostSignatureCompound};
use models::rust::block::state_hash::StateHash;
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeRef};
use models::rust::deploy_id::DeployIdV6;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, S3-U): the native install
// reads the normalizer environment and the bound source of an offered envelope, and needs no
// unmetered cost. The lines were `use models::rust::normalizer_env::normalizer_env_from_deploy;`,
// `use rholang::rust::interpreter::accounting::costs::Cost;` and
// `use rholang::rust::interpreter::accounting::native_phlo_rules::NativePhloExecutionContract;`.
use models::rust::normalizer_env::normalizer_env_from_envelope;
use models::rust::phlo_intent::{PhloFundingIntentV3, PhloFundingIntentV3Limits};
use models::rust::phlo_schedule::PhloGenesisPolicy;
use rholang::rust::interpreter::accounting::native_phlo_rules::{
    NativeBoundSource, NativePhloExecutionContract,
};
// Changed by the ca-canary merge of 2026-11-25 (part 4b, C1T): the replay of the test keeps its
// owner binding, which logs the read entries. It was:
// use rholang::rust::interpreter::accounting::owner_funding::{OwnerPurseSet, OwnerTable, OwnerTotals};
use rholang::rust::interpreter::accounting::owner_funding::{
    OwnerFundingBinding, OwnerPurseSet, OwnerTable, OwnerTotals,
};
use rholang::rust::interpreter::accounting::phlo_controls::{
    check_offered_phlo_controls, PhloControlsBinding, PhloOffer, PhloScheduleBinding,
};
use rholang::rust::interpreter::accounting::rev_stack::process::process_owner;
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, RevAmount, RevStacks, WalletOwner,
};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, S3-U): the native install
// needs `NativeRuntimeConfig` and no longer uses `funding_sig_single`. It was:
// use rholang::rust::interpreter::accounting::{
//     decode_native_budget_recording, decode_native_operation_journal, funding_sig,
//     funding_sig_single, principal_ground_v61, NativeBudgetRecording,
// };
use rholang::rust::interpreter::accounting::{
    decode_native_budget_recording, decode_native_operation_journal, funding_sig,
    principal_ground_v61, NativeBudgetRecording, NativeRuntimeConfig,
};
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::system_processes::{
    BlockData, DeployData as SystemProcessDeployData,
};
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use shared::rust::u256::U256;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

const FUNDS: u64 = 100_000_000;
const JOINT_FUNDS: u64 = 50_000_000;
const LIMIT: u64 = 1_000_000;
const SERVICE: &str =
    r#"contract @"s3u-joint"(_) = { @"s3u-ping"!(1) | for (_ <- @"s3u-ping") { Nil } }"#;
const CALL: &str = r#"@"s3u-joint"!(0)"#;

struct Party {
    sk: PrivateKey,
    pk: PublicKey,
    owner: WalletOwner,
}

fn party() -> Party {
    let (sk, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).expect("a secp256k1 key names a wallet");
    Party { sk, pk, owner }
}

fn rev(amount: u64) -> U256 { U256::from_u64(amount) }

fn custody(owner: &WalletOwner) -> [u8; 32] {
    wallet_channel_id(owner)
        .as_slice()
        .try_into()
        .expect("a wallet id is 32 bytes")
}

async fn shard(funded: &[&Party]) -> (Arc<RuntimeManager>, StateHash) {
    let rm = mk_runtime_manager(
        "v6-pre-state-funding",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
    rm.set_protocol_v6(true);
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    let mut vaults = Vec::with_capacity(funded.len());
    for who in funded {
        vaults.push(Vault {
            vault_address: VaultAddress::from_public_key(&who.pk)
                .expect("a secp256k1 key has a vault address"),
            initial_balance: shared::rust::token_amount::TokenAmount::new(FUNDS.into())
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

async fn install_joint_service(
    rm: &RuntimeManager,
    root: &StateHash,
    installer: &Party,
) -> (WalletOwner, StateHash) {
    let process = process_owner(&Compiler::source_to_adt(SERVICE).expect("the service compiles"));
    let joint = WalletOwner::compound(vec![installer.owner.clone(), process])
        .expect("two owners form a joint wallet");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, S3-U): the install
    // runs natively, with the execution contract of its offered envelope and no owner binding, so
    // its regions carry the envelope price (`reset_for_native_execution`) and the stored service
    // names its owner at that price. An unmetered evaluation leaves the region price 0, and an
    // owner at price 0 draws nothing, so the call paid all of the service work (test-7e). It was:
    // let install = construct_deploy::source_deploy(
    //     format!("new d(`rho:system:deployerId`) in {{ {{% {SERVICE} %}}[d (*) # {{ {SERVICE} }}] }}"),
    //     1,
    //     None,
    //     None,
    //     Some(installer.sk.clone()),
    //     None,
    //     Some("root".to_string()),
    // )
    // .expect("the install deploy is signed");
    // let mut ops = RuntimeOps::new(rm.spawn_runtime().await.expect("a runtime spawns"));
    // ops.runtime
    //     .reset(&Blake2b256Hash::from_bytes_prost(root))
    //     .await
    //     .expect("the runtime resets to the root");
    // ops.runtime
    //     .set_deploy_data(SystemProcessDeployData::from_deploy(&install))
    //     .await;
    // ops.runtime.cost.set_deploy_signature_funded(
    //     &install.sig,
    //     funding_sig_single(&principal_ground_v61(&installer.pk.bytes)),
    // );
    // let installed = {
    //     let _unmetered = ops.runtime.cost.enter_unmetered_scope();
    //     ops.runtime
    //         .evaluate(
    //             &install.data.term,
    //             Cost::unsafe_max(),
    //             normalizer_env_from_deploy(&install).expect("the install names its deployer"),
    //             Tools::deploy_name_rng(&install),
    //         )
    //         .await
    //         .expect("the install evaluates")
    // };
    // assert!(installed.errors.is_empty(), "{:?}", installed.errors);
    // RevStacks::over_hot_store(
    //     ops.runtime
    //         .reducer
    //         .space
    //         .hot_store()
    //         .expect("the runtime has a native REV layer"),
    // )
    // .deposit(&joint, rev(JOINT_FUNDS))
    // .expect("the joint wallet is funded");
    // (
    //     joint,
    //     ops.runtime.create_checkpoint().await.root.to_bytes_prost(),
    // )
    let install = super::v6_envelope(
        &installer.sk,
        1,
        &format!(
            "new d(`rho:system:deployerId`) in {{ {{% {SERVICE} %}}[d (*) # {{ {SERVICE} }}] }}"
        ),
        LIMIT,
        1,
    );
    let DeployEnvelopeRef::OfferedFunded(signed) = install.view() else {
        panic!("the install is an offered envelope");
    };
    let identity: [u8; 32] = install
        .identity()
        .as_bytes()
        .try_into()
        .expect("an offered envelope identity is 32 bytes");
    let policy = MeterSource::default()
        .policy(rm, root)
        .await
        .expect("the meter policy reads")
        .expect("a protocol-6 root has a meter policy");
    let intent = PhloFundingIntentV3::decode(signed.data.funding_intent(), intent_limits())
        .expect("the signed funding intent decodes");
    let selected = intent
        .base
        .controls
        .permitted_schedules
        .iter()
        .find(|schedule| {
            schedule.actual_price == signed.data.phlo_price()
                && schedule
                    .digest(PhloGenesisPolicy::LIMITS)
                    .expect("a signed schedule has a digest")
                    == intent.base.schedule_commitment
        })
        .expect("the intent selects its signed schedule");
    let schedule = PhloScheduleBinding::new(selected, PhloGenesisPolicy::LIMITS)
        .expect("the signed schedule binds");
    let controls = PhloControlsBinding::new(&intent.base.controls, intent_limits().base.controls())
        .expect("the signed controls bind");
    let view = controls.view().expect("the signed controls have a view");
    let checked = check_offered_phlo_controls(
        schedule.schedule().environment,
        policy.minimum_price(),
        U256::MAX,
        PhloOffer {
            limit: signed.data.phlo_limit(),
            price: signed.data.phlo_price(),
        },
        view.terms(),
        schedule.schedule(),
        LIMIT,
    )
    .expect("the signed controls check")
    .controls();
    let contract =
        NativePhloExecutionContract::new(checked, &schedule, NativeBoundSource::SignedLimit)
            .expect("the execution contract binds");
    // Changed by the ca-canary merge of 2026-11-28 (D.3; review decision F6):
    // `MeterPolicy::record_room` takes no policy. The second line was
    // `.with_record_room(policy.record_room())`.
    let config = NativeRuntimeConfig::new(contract, policy.trace_limits())
        .with_record_room(MeterPolicy::record_room());
    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .expect("the runtime resets to the root");
    runtime
        .set_deploy_data(SystemProcessDeployData::from_envelope(&install))
        .await;
    runtime.cost.set_unmetered(false);
    runtime
        .cost
        .set_deploy_id_funded(identity, funding_sig(signed))
        .expect("the install is funded");
    let installed = runtime
        .evaluate_with_native_phlo(
            &install.body().term,
            normalizer_env_from_envelope(&install).expect("the install names its deployer"),
            Tools::user_envelope_rng(&install),
            None,
            config,
        )
        .await
        .expect("the install evaluates");
    assert!(installed.errors.is_empty(), "{:?}", installed.errors);
    RevStacks::over_hot_store(
        runtime
            .reducer
            .space
            .hot_store()
            .expect("the runtime has a native REV layer"),
    )
    .deposit(&joint, rev(JOINT_FUNDS))
    .expect("the joint wallet is funded");
    (
        joint,
        runtime.create_checkpoint().await.root.to_bytes_prost(),
    )
}

struct Scenario {
    rm: Arc<RuntimeManager>,
    root: StateHash,
    joint: WalletOwner,
    envelope: DeployEnvelope,
    policy: Arc<MeterPolicy>,
    played: ExecutedBlock,
    stored: usize,
    authorities: String,
}

async fn joint_call() -> Scenario {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[&alice, &bob]).await;
    let (joint, root) = install_joint_service(&rm, &genesis, &alice).await;
    let stored = rm
        .get_continuation(root.clone(), vec![Compiler::source_to_adt(
            r#""s3u-joint""#,
        )
        .expect("the channel compiles")])
        .await
        .expect("the root reads")
        .len();
    let authorities = stored_authorities(&rm, &root).await;
    let envelope = super::v6_envelope(&bob.sk, 1, CALL, LIMIT, 1);
    let policy = MeterSource::default()
        .policy(&rm, &root)
        .await
        .expect("the meter policy reads")
        .expect("a protocol-6 root has a meter policy");
    let played = EnvelopeExecutor::new(Arc::clone(&rm), 2)
        .execute(&root, vec![envelope.clone()], BlockData {
            time_stamp: 1,
            block_number: 1,
            sender: proposer.pk.clone(),
            seq_num: 1,
        })
        .await
        .expect("the block executes");
    Scenario {
        rm,
        root,
        joint,
        envelope,
        policy,
        played,
        stored,
        authorities,
    }
}

async fn stored_authorities(rm: &RuntimeManager, root: &StateHash) -> String {
    let mut runtime = rm.spawn_runtime().await.expect("a runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .expect("the runtime resets to the root");
    let channel = Compiler::source_to_adt(r#""s3u-joint""#).expect("the channel compiles");
    let waiting = runtime.get_continuations(vec![channel]).await;
    let mut authorities = Vec::with_capacity(waiting.len());
    authorities.extend(waiting.iter().map(|stored| {
        stored
            .continuation
            .cost_authority
            .as_ref()
            .map(|authority| {
                authority
                    .regions
                    .iter()
                    .map(|region| {
                        (
                            region
                                .signature
                                .as_ref()
                                .and_then(v6_purse_of)
                                .map(|set| match set {
                                    OwnerPurseSet::Single(purse) => purse.custody,
                                    OwnerPurseSet::Compound { vault, .. } => vault.custody,
                                }),
                            region.price.clone(),
                            region.firing_limit,
                            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a
                            // region has no caller. It was:
                            // region.caller.is_some(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
    }));
    format!("{authorities:?}")
}

fn recording_of(played: &ExecutedBlock) -> NativeBudgetRecording {
    decode_native_budget_recording(
        &played.runs[0].metered.evidence.recording,
        offered_funded_v6_recording_limits(),
    )
    .expect("the budget recording of play decodes")
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read switch): a
// recorded entry carries no signature after C1, so the table is the recorded table that
// `v6_recorded_owner_table` keys by custody, and the listed custody keys are its keys. The
// replaced lines were:
// fn listed_custody(signature: &CostSignature) -> [u8; 32] {
//     match v6_purse_of(signature) {
//         Some(OwnerPurseSet::Single(purse)) => purse.custody,
//         Some(OwnerPurseSet::Compound { vault, .. }) => vault.custody,
//         None => panic!("a listed purse has a locatable signature: {signature:?}"),
//     }
// }
//
// fn recorded_table(recording: &NativeBudgetRecording) -> OwnerTable {
//     let mut entries = Vec::with_capacity(recording.owner_table.len());
//     entries.extend(
//         recording
//             .owner_table
//             .iter()
//             .map(|entry| (listed_custody(&entry.signature), entry.clone())),
//     );
//     entries.sort_by_key(|(custody, _)| *custody);
//     let room = offered_funded_v6_limits()
//         .envelope
//         .payload
//         .funding
//         .sources
//         .saturating_sub(1);
//     OwnerTable::new(entries, room).expect("the recorded owner table is a table")
// }
fn recorded_table(recording: &NativeBudgetRecording) -> OwnerTable {
    let room = offered_funded_v6_limits()
        .envelope
        .payload
        .funding
        .sources
        .saturating_sub(1);
    v6_recorded_owner_table(recording, room).expect("the recorded owner table is a table")
}

fn listed_custody_keys(recording: &NativeBudgetRecording) -> Vec<[u8; 32]> {
    let table = recorded_table(recording);
    let mut keys = Vec::with_capacity(table.len());
    keys.extend(table.entries().iter().map(|(custody, _)| *custody));
    keys
}

fn intent_limits() -> PhloFundingIntentV3Limits {
    let base = offered_funded_v6_limits().envelope.payload.funding;
    PhloFundingIntentV3Limits {
        wire: base.wire,
        base,
        grant_uses: base.wire.total_bytes / 8,
        grant_id_bytes: base.wire.field_bytes,
        quote_evidence_bytes: base.wire.field_bytes,
    }
}

async fn reader_at(scenario: &Scenario) -> StoreReader {
    StoreReader::at(&scenario.rm, &scenario.root)
        .await
        .expect("the pre-state reads")
}

// Added by the ca-canary merge of 2026-11-25 (part 4b, C1T; recording-format revision 2, option G):
// a replay of the journal of play that keeps its owner binding, which logs the read entries, and
// its owner budgets at R, so that a test can check the read entries after the drain, as the real
// replay does (`OwnerBudgets::verify_reads`).
struct LoggedReplay {
    totals: OwnerTotals,
    binding: Arc<OwnerFundingBinding>,
    budgets: OwnerBudgets,
}

// Added by the ca-canary merge of 2026-11-25 (part 4b, C1T): the owner totals of `logged_replay`,
// which the former `replay_journal` returned.
fn replay_journal(
    scenario: &Scenario,
    reader: Box<dyn WalletReader + Send + Sync>,
) -> Result<OwnerTotals, String> {
    logged_replay(scenario, reader).map(|replayed| replayed.totals)
}

// Changed by the ca-canary merge of 2026-11-25 (part 4b, C1T): the binding of the replay logs its
// read entries, as the binding of the real replay does (meter.rs, `with_replay_log`), and the
// replay returns the binding and the owner budgets with its owner totals. The signature was:
// fn replay_journal(
//     scenario: &Scenario,
//     reader: Box<dyn WalletReader + Send + Sync>,
// ) -> Result<OwnerTotals, String> {
fn logged_replay(
    scenario: &Scenario,
    reader: Box<dyn WalletReader + Send + Sync>,
) -> Result<LoggedReplay, String> {
    let played = &scenario.played;
    let DeployEnvelopeRef::OfferedFunded(signed) = scenario.envelope.view() else {
        panic!("the call is an offered envelope");
    };
    let identity: [u8; 32] = scenario
        .envelope
        .identity()
        .as_bytes()
        .try_into()
        .expect("an offered envelope identity is 32 bytes");
    let intent = PhloFundingIntentV3::decode(signed.data.funding_intent(), intent_limits())
        .expect("the signed funding intent decodes");
    let selected = intent
        .base
        .controls
        .permitted_schedules
        .iter()
        .find(|schedule| {
            schedule.actual_price == signed.data.phlo_price()
                && schedule
                    .digest(PhloGenesisPolicy::LIMITS)
                    .expect("a signed schedule has a digest")
                    == intent.base.schedule_commitment
        })
        .expect("the intent selects its signed schedule");
    let schedule = PhloScheduleBinding::new(selected, PhloGenesisPolicy::LIMITS)
        .expect("the signed schedule binds");
    let controls = PhloControlsBinding::new(&intent.base.controls, intent_limits().base.controls())
        .expect("the signed controls bind");
    let view = controls.view().expect("the signed controls have a view");
    let evidence = &played.runs[0].metered.evidence;
    let checked = check_offered_phlo_controls(
        schedule.schedule().environment,
        scenario.policy.minimum_price(),
        U256::MAX,
        PhloOffer {
            limit: signed.data.phlo_limit(),
            price: signed.data.phlo_price(),
        },
        view.terms(),
        schedule.schedule(),
        played.gate.entries[0].delta,
    )
    .expect("the signed controls check")
    .controls();
    let contract = NativePhloExecutionContract::new(checked, &schedule, evidence.bound_source)
        .expect("the execution contract binds");
    let mut recording = recording_of(played);
    let journal = decode_native_operation_journal(
        &evidence.operations,
        &mut recording,
        offered_funded_v6_recording_limits(),
    )
    .expect("the operation journal of play decodes");
    let purses = Arc::new(BlockPurses::new(reader, played.gate.table.clone()));
    let budgets = OwnerBudgets::new(purses, &played.gate);
    let client_lanes = BTreeSet::from([funding_sig(signed).lane_hash()]);
    // Changed by the ca-canary merge of 2026-11-25 (part 4b, C1T): the binding logs its read
    // entries. It was:
    // let binding = owner_binding(&client_lanes, &budgets, recorded_table(&recording))
    //     .map_err(|error| format!("binding: {error}"))?;
    let binding = Arc::new(
        Arc::try_unwrap(
            owner_binding(&client_lanes, &budgets, recorded_table(&recording))
                .map_err(|error| format!("binding: {error}"))?,
        )
        .map_err(|_| "binding: a new owner binding has one holder".to_string())?
        .with_replay_log(),
    );
    let journal_checked = contract.check_operation_journal_with_owners(
        identity,
        &recording,
        journal,
        offered_funded_v6_replay_limits().journal,
        Some(&*binding),
    );
    check_pre_state_funding(&binding).map_err(|error| format!("fault: {error}"))?;
    // Changed by the ca-canary merge of 2026-11-25 (part 4b, C1T): the replay returns its binding
    // and its owner budgets with the owner totals. The lines were:
    // journal_checked
    //     .map_err(|error| format!("journal: {error:?}"))?
    //     .owner_totals()
    //     .ok_or_else(|| "journal: the check has no owner totals".to_string())
    let totals = journal_checked
        .map_err(|error| format!("journal: {error:?}"))?
        .owner_totals()
        .ok_or_else(|| "journal: the check has no owner totals".to_string())?;
    Ok(LoggedReplay {
        totals,
        binding,
        budgets,
    })
}

struct OppositeBit {
    inner: StoreReader,
    joint: WalletOwner,
}

impl WalletReader for OppositeBit {
    fn balance(&self, owner: &WalletOwner) -> Result<RevAmount, CasperError> {
        match owner == &self.joint {
            true => Ok(RevAmount::ZERO),
            false => self.inner.balance(owner),
        }
    }
}

#[tokio::test]
async fn an_unlisted_funded_vault_draws_as_rule_three_in_play_and_in_replay() {
    let scenario = joint_call().await;
    let played = &scenario.played;
    let vault = custody(&scenario.joint);
    assert_eq!(played.gate.admitted(), vec![true]);
    assert_eq!(
        played.outcomes,
        vec![EnvelopeOutcome::Completed],
        "failure {:?}, owner draws {:?}",
        played.runs[0].failure,
        played.runs[0].metered.owner_draws
    );
    let draws = &played.runs[0].metered.owner_draws;
    let recording = recording_of(played);
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a region has no caller,
    // so the message lists the regions as (custody, price, firing limit). It was:
    //     "only the joint wallet pays, by Rule 3: {draws:?}; continuations stored at the service {}, \
    //      their regions (custody, price, firing limit, caller) {}, the joint wallet {:?}, comm {} \
    assert_eq!(
        draws.keys().cloned().collect::<Vec<_>>(),
        vec![vault.to_vec()],
        "only the joint wallet pays, by Rule 3: {draws:?}; continuations stored at the service {}, \
         their regions (custody, price, firing limit) {}, the joint wallet {:?}, comm {} \
         byte {}, by wallet {:?}, attempts {} granted {} owner refused {}, owner table {:?}",
        scenario.stored,
        scenario.authorities,
        vault,
        played.runs[0].comm_phlo,
        played.runs[0].byte_phlo,
        played.runs[0].metered.by_wallet.keys().collect::<Vec<_>>(),
        recording.attempts.len(),
        recording.attempts.iter().filter(|attempt| attempt.granted).count(),
        recording
            .attempts
            .iter()
            .filter(|attempt| attempt.owner_refused)
            .count(),
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read
        // switch): the listed custody keys come from the recorded table. It was:
        // recording
        //     .owner_table
        //     .iter()
        //     .map(|entry| listed_custody(&entry.signature))
        //     .collect::<Vec<_>>()
        listed_custody_keys(&recording)
    );
    let drawn = draws[vault.as_slice()]
        .rev()
        .expect("the draw of the joint wallet fits");
    assert!(
        !drawn.is_zero(),
        "the joint wallet pays for the service's COMM"
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read
    // switch): the listed custody keys come from the recorded table. It was:
    // let listed = recording_of(played)
    //     .owner_table
    //     .iter()
    //     .map(|entry| listed_custody(&entry.signature))
    //     .collect::<Vec<_>>();
    let listed = listed_custody_keys(&recording_of(played));
    assert_eq!(
        listed,
        vec![vault],
        "play lists the funded vault, which the run read as unlisted, and none of its atoms"
    );

    let replayed = replay_journal(&scenario, Box::new(reader_at(&scenario).await))
        .expect("replay with the bit of R accepts the journal of play");
    assert_eq!(
        replayed.debits.keys().copied().collect::<Vec<_>>(),
        vec![vault],
        "replay draws from the joint wallet only, by Rule 3"
    );
    assert_eq!(replayed.debits[&vault], drawn);
}

#[tokio::test]
async fn a_replay_that_reads_the_opposite_bit_is_rejected() {
    let scenario = joint_call().await;
    assert_eq!(
        scenario.played.outcomes,
        vec![EnvelopeOutcome::Completed],
        "{:?}",
        scenario.played.runs[0].failure
    );
    assert!(
        replay_journal(&scenario, Box::new(reader_at(&scenario).await)).is_ok(),
        "the control: replay with the bit of R accepts the journal of play"
    );
    let opposite = OppositeBit {
        inner: reader_at(&scenario).await,
        joint: scenario.joint.clone(),
    };
    // Changed by the ca-canary merge of 2026-11-25 (part 4b, C1T; recording-format revision 2,
    // option G; S5-R's diagnosis of 19:31 UTC in lanes/S5C/requests.md): replay binds the recorded
    // table, which gives the funded byte of a listed entry without a store read, so the journal
    // check accepts the journal of play also with the opposite bit. The real replay checks its read
    // entries against the pre-state after the drain (`OwnerBudgets::verify_reads`, which the run
    // replay of meter.rs, `replay`, calls as its check 17). With the opposite bit the
    // joint wallet holds nothing at R, so its owner budget at the pre-state is 0, not its recorded
    // budget, and `verify_reads` rejects the replay at the budget, which it checks before the
    // funded byte. owner_budget_spec `replay_rejects_a_read_entry_with_a_wrong_funded_byte` binds
    // the check of the funded byte alone. The control replays with the bit of R, and its read
    // entries pass the same check. The negative half was:
    // match replay_journal(&scenario, Box::new(opposite)) {
    //     Err(reason) => assert!(reason.starts_with("journal:"), "{reason}"),
    //     Ok(totals) => panic!(
    //         "replay with the opposite bit accepted the journal of play: {:?}",
    //         totals.debits
    //     ),
    // }
    let joint = custody(&scenario.joint);
    let control = logged_replay(&scenario, Box::new(reader_at(&scenario).await))
        .expect("the control: replay with the bit of R accepts the journal of play");
    let control_reads = control
        .binding
        .replay_log()
        .expect("a replay binding has a read log")
        .take_reads();
    assert!(
        control_reads.contains_key(&joint),
        "the control: the journal check reads the listed joint vault: {:?}",
        control_reads.keys().collect::<Vec<_>>()
    );
    control
        .budgets
        .verify_reads(&control_reads, control.binding.table())
        .expect("the control: the read entries of a replay with the bit of R pass the check");
    let replayed = logged_replay(&scenario, Box::new(opposite)).expect(
        "replay binds the recorded table, so the journal check accepts the journal of play also \
         with the opposite bit",
    );
    let reads = replayed
        .binding
        .replay_log()
        .expect("a replay binding has a read log")
        .take_reads();
    assert!(
        reads.contains_key(&joint),
        "the journal check reads the listed joint vault: {:?}",
        reads.keys().collect::<Vec<_>>()
    );
    let refused = replayed
        .budgets
        .verify_reads(&reads, replayed.binding.table())
        .expect_err("the check of the read entries rejects a replay with the opposite bit");
    assert!(
        refused
            .to_string()
            .contains("a read owner budget differs from its budget at the pre-state"),
        "{refused}"
    );
}

struct UnreadableJoint {
    joint: WalletOwner,
    reads: Arc<AtomicUsize>,
}

impl WalletReader for UnreadableJoint {
    fn balance(&self, owner: &WalletOwner) -> Result<RevAmount, CasperError> {
        self.reads.fetch_add(1, Ordering::SeqCst);
        match owner == &self.joint {
            true => Err(CasperError::RuntimeError(
                "the joint wallet's cell does not read".to_string(),
            )),
            false => Ok(RevAmount::ZERO),
        }
    }
}

fn ground(pk: &PublicKey) -> CostSignature {
    CostSignature {
        value: Some(CostSignatureValue::Ground(principal_ground_v61(&pk.bytes))),
    }
}

#[test]
fn a_failed_funding_read_is_a_fault() {
    let (a, b) = (party(), party());
    let signature = CostSignature {
        value: Some(CostSignatureValue::Compound(CostSignatureCompound {
            elements: vec![ground(&a.pk), ground(&b.pk)],
        })),
    };
    let Some(OwnerPurseSet::Compound { vault, .. }) = v6_purse_of(&signature) else {
        panic!("a compound of two keys has a vault");
    };
    let joint = WalletOwner::compound(vec![a.owner.clone(), b.owner.clone()])
        .expect("two owners form a joint wallet");
    assert_eq!(vault.custody, custody(&joint));
    let reads = Arc::new(AtomicUsize::new(0));
    let purses = Arc::new(BlockPurses::new(
        Box::new(UnreadableJoint {
            joint,
            reads: Arc::clone(&reads),
        }),
        CommitmentTable::default(),
    ));
    let gate = GateOutcome {
        entries: vec![GateEntry {
            deploy_id: DeployIdV6::try_from([1u8; 32].as_slice()).expect("a 32-byte deploy id"),
            delta: 10,
            verdict: Verdict::Admitted,
            commitments: Vec::new(),
        }],
        table: CommitmentTable::default(),
    };
    let budgets = OwnerBudgets::new(purses, &gate);
    let binding = owner_binding(&BTreeSet::new(), &budgets, OwnerTable::empty(4))
        .expect("a table with no entry has no mark to read");
    assert_eq!(reads.load(Ordering::SeqCst), 0);
    assert!(
        binding.vault_funded(&vault),
        "a failed read gives the placeholder of a void run"
    );
    assert_eq!(reads.load(Ordering::SeqCst), 1);
    assert!(binding.vault_funded(&vault));
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "after a failed read the binding reads nothing more"
    );
    let error = check_pre_state_funding(&binding).expect_err("the failed read is checked");
    assert!(
        matches!(error, CasperError::PreStateFundingRead(_)),
        "{error}"
    );
    assert!(error.is_availability(), "{error}");
    assert!(
        matches!(ReplayFailureV6::classify(error), ReplayFailureV6::Fault(_)),
        "replay retries a failed read with no evidence"
    );
    let again = owner_binding(&BTreeSet::new(), &budgets, OwnerTable::empty(4))
        .expect("a table with no entry has no mark to read");
    assert!(again.vault_funded(&vault));
    assert_eq!(
        reads.load(Ordering::SeqCst),
        2,
        "a failed read is not cached"
    );
    assert!(check_pre_state_funding(&again).is_err());
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, part 3c; C2-8): binds the
// invariant `NoEvidenceAgainstHonest` of RetryOrVerdict, with the control
// `RetryOrVerdictFundingReadAsVerdictUnsafe`. A failed read of a close hold is no reply to the
// close's code: the hold gives the placeholder 0, and the error goes to the fault slot of the
// close's one binding, which `CloseMeter::config` gives to the close's evaluation. The check after
// the close makes it `PreStateFundingRead`, an error in play and a fault in replay, so a replayer
// retries and reports no evidence. As a reply, the error would change the close on the node whose
// read failed, and that node would accuse an honest citer (the control).
#[test]
fn a_close_hold_read_error_is_a_fault_not_a_reply() {
    use std::collections::BTreeMap;

    use casper::rust::v6::meter::{CloseBudgets, CloseMeter};
    use rholang::rust::interpreter::accounting::rev_stack::CloseHolds;

    let (a, b) = (party(), party());
    let joint = WalletOwner::compound(vec![a.owner.clone(), b.owner.clone()])
        .expect("two owners form a joint wallet");
    let reads = Arc::new(AtomicUsize::new(0));
    let purses = Arc::new(BlockPurses::new(
        Box::new(UnreadableJoint {
            joint: joint.clone(),
            reads: Arc::clone(&reads),
        }),
        CommitmentTable::default(),
    ));
    let budgets = Arc::new(CloseBudgets::new(BTreeMap::new(), purses));
    let meter = CloseMeter::new(
        Arc::new(MeterPolicy::at_genesis(
            Arc::new(offered_v6_shard_policy()),
            U256::ONE,
        )),
        Arc::clone(&budgets),
    );
    let (_, binding) = meter.config().expect("the close's configuration builds");
    assert!(
        Arc::ptr_eq(&binding, budgets.binding()),
        "the close's evaluation has the binding that its holds note faults in"
    );
    check_pre_state_funding(&binding).expect("no read has failed yet");
    assert_eq!(
        budgets.hold(&a.owner),
        Ok(RevAmount::ZERO),
        "a readable wallet with no balance holds 0"
    );
    check_pre_state_funding(&binding).expect("a read that succeeds is no fault");
    assert_eq!(
        budgets.hold(&joint),
        Ok(RevAmount::ZERO),
        "a failed read of a hold gives the placeholder 0 and no reply"
    );
    assert_eq!(reads.load(Ordering::SeqCst), 2);
    let error = check_pre_state_funding(&binding).expect_err("the failed read is checked");
    assert!(
        matches!(error, CasperError::PreStateFundingRead(_)),
        "{error}"
    );
    assert!(error.is_availability(), "{error}");
    assert!(
        matches!(ReplayFailureV6::classify(error), ReplayFailureV6::Fault(_)),
        "replay retries a failed read of a close hold with no evidence"
    );
}
