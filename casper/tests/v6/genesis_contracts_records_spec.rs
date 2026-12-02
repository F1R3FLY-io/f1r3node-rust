use std::collections::BTreeMap;
use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): a deploy is a v6.1
// envelope. The replaced line was `use casper::rust::util::construct_deploy;`.
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::executor::{EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::genesis_wallets::read_wallet_balance;
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block::state_hash::StateHash;
use rholang::rust::interpreter::accounting::rev_stack::WalletOwner;
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoString, RhoTuple2};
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
    let (sk, pk) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).unwrap();
    let address = VaultAddress::from_public_key(&pk).unwrap().to_base58();
    Party {
        sk,
        pk,
        owner,
        address,
    }
}

async fn shard(funded: &[&Party]) -> (Arc<RuntimeManager>, StateHash) {
    let rm = mk_runtime_manager(
        "v6-genesis-records",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    genesis.vaults = funded
        .iter()
        .map(|p| Vault {
            vault_address: VaultAddress::from_public_key(&p.pk).unwrap(),
            initial_balance: 10_000_000.into(),
        })
        .collect();
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .unwrap();
    (Arc::new(rm), block.body.state.post_state_hash.clone())
}

async fn execute(
    rm: &Arc<RuntimeManager>,
    pre: &StateHash,
    term: &str,
    who: &Party,
    proposer: &Party,
) -> ExecutedBlock {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the envelope is a
    // v6.1 offer that signs the same limit and price. It was:
    // let envelope = construct_deploy::source_deploy(
    //     term.to_string(),
    //     1,
    //     Some(5_000_000),
    //     Some(1.into()),
    //     Some(who.sk.clone()),
    //     None,
    //     Some("root".to_string()),
    // )
    // .unwrap();
    let envelope = super::v6_envelope(&who.sk, 1, term, 5_000_000, 1);
    let data = BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: proposer.pk.clone(),
        seq_num: 1,
    };
    let executed = EnvelopeExecutor::new(rm.clone(), 2)
        .execute(pre, vec![envelope], data)
        .await
        .unwrap();
    assert_eq!(executed.gate.admitted(), vec![true]);
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, decision O-10):
    // the message names the run's failure class, its outcome, its measured phlo and its owner
    // draws, the attempts of its budget recording (granted, refused by an owner) and the event
    // that the recording names as over its limit, the errors and economic failures of the same
    // term evaluated unmetered at the same pre-state by the same signer, and those of the term
    // evaluated natively again with the execution contract, owner binding, trace limits and record
    // room of play, so that a failed run can be classified as an error of the term or a failure of
    // the meter. It was:
    // assert!(
    //     !executed.processed[0].is_failed,
    //     "{:?}",
    //     executed.processed[0]
    // );
    let (recorded, unmetered, native) = match executed.processed[0].is_failed {
        true => (
            recording_summary(&executed),
            unmetered_evaluation(rm, pre, term, who).await,
            native_evaluation(rm, pre, &executed, who, proposer).await,
        ),
        false => (String::new(), String::new(), String::new()),
    };
    assert!(
        !executed.processed[0].is_failed,
        "failure {:?}, outcome {:?}, comm phlo {}, byte phlo {}, owner draws {:?}, firings {:?}, \
         recording: {recorded}, unmetered evaluation: {unmetered}, native evaluation: {native}",
        executed.runs[0].failure,
        executed.outcomes[0],
        executed.runs[0].comm_phlo,
        executed.runs[0].byte_phlo,
        executed.runs[0].metered.owner_draws,
        executed.runs[0].metered.firings
    );
    executed
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, decision O-10): the
// attempts of a run's budget recording, and the text of the recording from its `limit:` field,
// which names the first event over the evidence limits.
fn recording_summary(executed: &ExecutedBlock) -> String {
    match rholang::rust::interpreter::accounting::decode_native_budget_recording(
        &executed.runs[0].metered.evidence.recording,
        casper::rust::util::rholang::costacc::production_limits::offered_funded_v6_recording_limits(
        ),
    ) {
        Ok(recording) => {
            let text = format!("{recording:?}");
            let limit = text
                .rfind("limit: ")
                .map(|at| text[at..].chars().take(200).collect::<String>())
                .unwrap_or_default();
            format!(
                "attempts {}, granted {}, owner refused {}, owner table {}, {limit}",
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
            )
        }
        Err(error) => format!("the recording does not decode: {error:?}"),
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, decision O-10): the
// errors and economic failures of the run's envelope evaluated natively at the pre-state on a
// protocol-6 runtime, as the executor runs it: the signer's funding hold, an open journal, and the
// execution contract, the owner binding, the trace limits and the record room of play, up to
// `ATTEMPTS` times until one attempt fails, because the evaluation races.
async fn native_evaluation(
    rm: &Arc<RuntimeManager>,
    pre: &StateHash,
    executed: &ExecutedBlock,
    who: &Party,
    proposer: &Party,
) -> String {
    use std::collections::{BTreeSet, HashMap};

    use casper::rust::util::rholang::costacc::production_limits::offered_funded_v6_recording_limits;
    use casper::rust::util::rholang::tools::Tools;
    use casper::rust::v6::gate::StoreReader;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read
    // switch, released by the coordinator): the table is built by `v6_recorded_owner_table`. It
    // was:
    // use casper::rust::v6::meter::{owner_binding, v6_purse_of, MeterSource, OwnerBudgets};
    // Changed by the ca-canary merge of 2026-11-28 (D.3; review decision F6): `MeterPolicy` names
    // the record room. It was:
    // sed -n '188,190p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__v6__genesis_contracts_records_spec.rs
    use casper::rust::v6::meter::{
        owner_binding, v6_recorded_owner_table, MeterPolicy, MeterSource, OwnerBudgets,
    };
    use casper::rust::v6::surface::BlockPurses;
    use models::rust::cost_protocol_limits::offered_funded_v6_limits;
    use models::rust::deploy_envelope::DeployEnvelopeRef;
    use models::rust::normalizer_env::normalizer_env_from_envelope;
    use models::rust::phlo_intent::{PhloFundingIntentV3, PhloFundingIntentV3Limits};
    use models::rust::phlo_schedule::PhloGenesisPolicy;
    use rholang::rust::interpreter::accounting::native_phlo_rules::NativePhloExecutionContract;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read
    // switch, released by the coordinator): the test no longer keys the entries itself. It was:
    // use rholang::rust::interpreter::accounting::owner_funding::{OwnerPurseSet, OwnerTable};
    use rholang::rust::interpreter::accounting::phlo_controls::{
        check_offered_phlo_controls, PhloControlsBinding, PhloOffer, PhloScheduleBinding,
    };
    use rholang::rust::interpreter::accounting::rev_stack::journal::open_journal;
    use rholang::rust::interpreter::accounting::rev_stack::ops::HotStoreCells;
    use rholang::rust::interpreter::accounting::rev_stack::reserve::{
        set_reservation, Reservation,
    };
    use rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id;
    use rholang::rust::interpreter::accounting::{
        decode_native_budget_recording, funding_sig, NativeRuntimeConfig,
    };
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rholang::rust::interpreter::system_processes::DeployData as SystemProcessDeployData;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use rspace_plus_plus::rspace::merger::merging_logic::MergeType;

    let envelope = &executed.processed[0].envelope;
    let DeployEnvelopeRef::OfferedFunded(signed) = envelope.view() else {
        return "the run is not an offered envelope".to_string();
    };
    let identity: [u8; 32] = envelope
        .identity()
        .as_bytes()
        .try_into()
        .expect("an offered envelope identity is 32 bytes");
    let policy = MeterSource::default()
        .policy(rm, pre)
        .await
        .expect("the meter policy reads")
        .expect("a protocol-6 root has a meter policy");
    let base = offered_funded_v6_limits().envelope.payload.funding;
    let intent_limits = PhloFundingIntentV3Limits {
        wire: base.wire,
        base,
        grant_uses: base.wire.total_bytes / 8,
        grant_id_bytes: base.wire.field_bytes,
        quote_evidence_bytes: base.wire.field_bytes,
    };
    let intent = PhloFundingIntentV3::decode(signed.data.funding_intent(), intent_limits)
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
    let controls = PhloControlsBinding::new(&intent.base.controls, intent_limits.base.controls())
        .expect("the signed controls bind");
    let view = controls.view().expect("the signed controls have a view");
    let evidence = &executed.runs[0].metered.evidence;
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
        executed.gate.entries[0].delta,
    )
    .expect("the signed controls check")
    .controls();
    let recording =
        decode_native_budget_recording(&evidence.recording, offered_funded_v6_recording_limits())
            .expect("the budget recording of play decodes");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 25; step 5, part 3c; C1 read
    // switch, released by the coordinator): a recorded entry carries no signature after C1, so the
    // table is the recorded table that `v6_recorded_owner_table` keys by custody. It was:
    // let mut entries = Vec::with_capacity(recording.owner_table.len());
    // entries.extend(recording.owner_table.iter().map(|entry| {
    //     let custody = match v6_purse_of(&entry.signature) {
    //         Some(OwnerPurseSet::Single(purse)) => purse.custody,
    //         Some(OwnerPurseSet::Compound { vault, .. }) => vault.custody,
    //         None => panic!("a listed purse has a locatable signature"),
    //     };
    //     (custody, entry.clone())
    // }));
    // entries.sort_by_key(|(custody, _)| *custody);
    // let room = offered_funded_v6_limits()
    //     .envelope
    //     .payload
    //     .funding
    //     .sources
    //     .saturating_sub(1);
    // let table = OwnerTable::new(entries, room).expect("the recorded owner table is a table");
    let room = offered_funded_v6_limits()
        .envelope
        .payload
        .funding
        .sources
        .saturating_sub(1);
    let table =
        v6_recorded_owner_table(&recording, room).expect("the recorded owner table is a table");
    let reader = StoreReader::at(rm, pre).await.expect("the pre-state reads");
    let purses = Arc::new(BlockPurses::new(
        Box::new(reader),
        executed.gate.table.clone(),
    ));
    let budgets = OwnerBudgets::new(purses, &executed.gate);
    let client_lanes = BTreeSet::from([funding_sig(signed).lane_hash()]);
    let wallet = wallet_channel_id(&who.owner);
    let hold = Reservation {
        visible: executed
            .gate
            .committed_through(0, &wallet)
            .expect("the commitments on the signer's wallet are within the token range"),
        held: executed.gate.table.committed(&wallet),
    };
    let mut before = rm.spawn_runtime().await.expect("a runtime spawns");
    before
        .reset(&Blake2b256Hash::from_bytes_prost(pre))
        .await
        .expect("the runtime resets to the pre-state");
    const ATTEMPTS: usize = 6;
    let mut outcomes = Vec::with_capacity(ATTEMPTS);
    for attempt in 1..=ATTEMPTS {
        let contract = NativePhloExecutionContract::new(checked, &schedule, evidence.bound_source)
            .expect("the execution contract binds");
        let binding = owner_binding(&client_lanes, &budgets, table.clone())
            .expect("the owner binding of play builds");
        // Changed by the ca-canary merge of 2026-11-28 (D.3; review decision F6):
        // `MeterPolicy::record_room` takes no policy. The second line was
        // `.with_record_room(policy.record_room())`.
        let config = NativeRuntimeConfig::new(contract, policy.trace_limits())
            .with_record_room(MeterPolicy::record_room())
            .with_owner_funding(Arc::clone(&binding));
        let mut runtime = rm
            .spawn_v6_runtime()
            .await
            .expect("a protocol-6 runtime spawns");
        runtime
            .reset(&Blake2b256Hash::from_bytes_prost(pre))
            .await
            .expect("the runtime resets to the pre-state");
        runtime
            .set_block_data(BlockData {
                time_stamp: 1,
                block_number: 1,
                sender: proposer.pk.clone(),
                seq_num: 1,
            })
            .await;
        runtime.set_invalid_blocks(HashMap::new()).await;
        let cells = HotStoreCells(
            runtime
                .reducer
                .space
                .hot_store()
                .expect("the runtime has a native REV layer"),
        );
        set_reservation(&cells, &who.owner, hold).expect("the signer's funding hold is taken");
        open_journal(&cells).expect("the journal opens");
        runtime
            .set_deploy_data(SystemProcessDeployData::from_envelope(envelope))
            .await;
        runtime.cost.set_unmetered(false);
        runtime
            .cost
            .set_deploy_id_funded(identity, funding_sig(signed))
            .expect("the envelope is funded");
        let evaluated = runtime
            .evaluate_with_native_phlo(
                &envelope.body().term,
                normalizer_env_from_envelope(envelope).expect("the envelope names its deployer"),
                Tools::user_envelope_rng(envelope),
                None,
                config,
            )
            .await;
        let result = match evaluated {
            Ok(result) => result,
            Err(error) => {
                outcomes.push(format!(
                    "attempt {attempt}: the evaluation fails: {error:?}"
                ));
                break;
            }
        };
        let mut cleared = Vec::with_capacity(result.mergeable.len());
        for (channel, merge_type) in &result.mergeable {
            if *merge_type != MergeType::BitmaskOr {
                continue;
            }
            let Some(start) = bitmask(&before.get_data(channel).await) else {
                continue;
            };
            let end = bitmask(&runtime.get_data(channel).await).unwrap_or(0);
            let bits = (start as u64) & !(end as u64);
            if bits != 0 {
                cleared.push((start, end, bits));
            }
        }
        let clean = result.errors.is_empty()
            && result.economic_failures == Default::default()
            && cleared.is_empty();
        outcomes.push(format!(
            "attempt {attempt}: errors {:?}, economic failures {:?}, bitmask bits cleared \
             (start, end, bits) {cleared:?}",
            result.errors, result.economic_failures
        ));
        if !clean {
            break;
        }
    }
    outcomes.join("; ")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, decision O-10): the
// bitmask value of a channel's data, as `RuntimeOps::reject_bitmask_clears` reads it.
fn bitmask(
    data: &[rspace_plus_plus::rspace::internal::Datum<models::rhoapi::ListParWithRandom>],
) -> Option<i64> {
    let numbers: Vec<i64> = data
        .iter()
        .filter(|datum| datum.a.pars.len() == 1)
        .filter_map(|datum| {
            rholang::rust::interpreter::rho_type::RhoNumber::unapply(&datum.a.pars[0])
        })
        .collect();
    casper::rust::rholang::runtime::RuntimeOps::fold_bitmask_or(&numbers)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 6; step 5, decision O-10): the
// errors and economic failures of a term evaluated unmetered at a pre-state by its signer, on a
// protocol-6 runtime, which registers `rho:rev:wallet` as the executor's runtimes do.
async fn unmetered_evaluation(
    rm: &RuntimeManager,
    pre: &StateHash,
    term: &str,
    who: &Party,
) -> String {
    use casper::rust::util::construct_deploy;
    use casper::rust::util::rholang::tools::Tools;
    use models::rust::normalizer_env::normalizer_env_from_deploy;
    use rholang::rust::interpreter::accounting::costs::Cost;
    use rholang::rust::interpreter::accounting::{funding_sig_single, principal_ground_v61};
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rholang::rust::interpreter::system_processes::DeployData as SystemProcessDeployData;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let deploy = construct_deploy::source_deploy(
        term.to_string(),
        1,
        None,
        None,
        Some(who.sk.clone()),
        None,
        Some("root".to_string()),
    )
    .expect("the term is signed");
    let mut runtime = rm
        .spawn_v6_runtime()
        .await
        .expect("a protocol-6 runtime spawns");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(pre))
        .await
        .expect("the runtime resets to the pre-state");
    runtime
        .set_deploy_data(SystemProcessDeployData::from_deploy(&deploy))
        .await;
    runtime.cost.set_deploy_signature_funded(
        &deploy.sig,
        funding_sig_single(&principal_ground_v61(&who.pk.bytes)),
    );
    let _unmetered = runtime.cost.enter_unmetered_scope();
    match runtime
        .evaluate(
            &deploy.data.term,
            Cost::unsafe_max(),
            normalizer_env_from_deploy(&deploy).expect("the term names its deployer"),
            Tools::deploy_name_rng(&deploy),
        )
        .await
    {
        Ok(result) => format!(
            "errors {:?}, economic failures {:?}",
            result.errors, result.economic_failures
        ),
        Err(error) => format!("the evaluation failed: {error:?}"),
    }
}

async fn checks(rm: &RuntimeManager, root: &StateHash) -> BTreeMap<String, bool> {
    rm.get_data(root.clone(), &RhoString::create_par("check".to_string()))
        .await
        .unwrap()
        .iter()
        .map(|par| {
            let (label, ok) = RhoTuple2::unapply(par).unwrap();
            (
                RhoString::unapply(&label).unwrap(),
                RhoBoolean::unapply(&ok).unwrap(),
            )
        })
        .collect()
}

const UTILITIES: &str = r#"
new rl(`rho:registry:lookup`), insert(`rho:registry:insertArbitrary`),
    listOpsCh, eitherCh, numberCh, mintCh, authCh, stackCh, tokenCh, mapCh in {
  rl!(`rho:lang:listOps`, *listOpsCh) |
  for (@(_, ListOps) <- listOpsCh) {
    new sum, folded, add in {
      contract add(@x, @acc, ret) = { ret!(x + acc) } |
      @ListOps!("sum", [1, 2, 3], *sum) |
      @ListOps!("fold", [1, 2, 3], 10, *add, *folded) |
      for (@s <- sum & @f <- folded) { @"check"!(("listOps", s == 6 and f == 16)) }
    }
  } |
  rl!(`rho:lang:either`, *eitherCh) |
  for (@(_, Either) <- eitherCh) {
    new right, left in {
      @Either!("fromBoolean", true, "no", *right) |
      @Either!("fromBoolean", false, "no", *left) |
      for (@r <- right & @l <- left) { @"check"!(("either", r == (true, Nil) and l == (false, "no"))) }
    }
  } |
  rl!(`rho:lang:nonNegativeNumber`, *numberCh) |
  for (@(_, NonNegativeNumber) <- numberCh) {
    new numberRet, added, value in {
      @NonNegativeNumber!(5, *numberRet) |
      for (@number <- numberRet) {
        @number!("add", 3, *added) |
        for (@ok <- added) {
          @number!("value", *value) |
          for (@v <- value) { @"check"!(("nonNegativeNumber", ok and v == 8n)) }
        }
      }
    }
  } |
  rl!(`rho:system:makeMint`, *mintCh) |
  for (@(_, MakeMint) <- mintCh) {
    new mintRet, purseRet, balance in {
      @MakeMint!(*mintRet) |
      for (@mint <- mintRet) {
        @mint!("makePurse", 10, *purseRet) |
        for (@purse <- purseRet) {
          @purse!("getBalance", *balance) |
          for (@b <- balance) { @"check"!(("makeMint", b == 10n)) }
        }
      }
    }
  } |
  rl!(`rho:system:authKey`, *authCh) |
  for (@(_, AuthKey) <- authCh) {
    new keyRet, same, other in {
      @AuthKey!("make", "shape", *keyRet) |
      for (key <- keyRet) {
        @AuthKey!("check", *key, "shape", *same) |
        @AuthKey!("check", *key, "other", *other) |
        for (@s <- same & @o <- other) { @"check"!(("authKey", s and not o)) }
      }
    }
  } |
  rl!(`rho:lang:stack`, *stackCh) |
  for (@(_, Stack) <- stackCh) {
    new stackRet, empty in {
      @Stack!("init", *stackRet) |
      for (@stack <- stackRet) {
        @Stack!("isEmpty", stack, *empty) |
        for (@e <- empty) { @"check"!(("stack", e)) }
      }
    }
  } |
  rl!(`rho:system:tokenMetadata`, *tokenCh) |
  for (@(_, TokenMetadata) <- tokenCh) {
    new all in {
      @TokenMetadata!("all", *all) |
      for (@(name, symbol, decimals) <- all) {
        @"check"!(("tokenMetadata", name != "" and symbol != "" and decimals >= 0))
      }
    }
  } |
  rl!(`rho:lang:treeHashMap`, *mapCh) |
  for (TreeHashMap <- mapCh) {
    new mapRet, set, got in {
      TreeHashMap!("init", 2, *mapRet) |
      for (@map <- mapRet) {
        TreeHashMap!("set", map, "k", 7, *set) |
        for (_ <- set) {
          TreeHashMap!("get", map, "k", *got) |
          for (@v <- got) { @"check"!(("treeHashMap", v == 7)) }
        }
      }
    }
  } |
  new uriRet, looked, target in {
    insert!(bundle+{*target}, *uriRet) |
    for (@uri <- uriRet) {
      rl!(uri, *looked) |
      for (@found <- looked) { @"check"!(("registry", found == bundle+{*target})) }
    }
  }
}
"#;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; step 5, request R-4): under REV
// stacks native U256, the "balance" reply of `rho:rev:wallet` is a BigInt (rholang
// rev_stack/native.rs:107-116), which Rholang does not compare with an Int, so the balance check
// compares it with BigInt literals. The line of the term was:
//     for (@(ok, b) <- balance) { @"check"!(("balance", ok and b > 0 and b <= 10000000)) } |
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the facade also checks
// findOrCreate, the balance of the vault it gives, the vault's transfer refusal and both key
// refusals (lane J design section 6.3). The term was:
// new rl(`rho:registry:lookup`), d(`rho:system:deployerId`), svCh, found, balance, transfer in {
//   rl!(`rho:vault:system`, *svCh) |
//   for (@(_, SystemVault) <- svCh) {
//     @SystemVault!("find", "__ALICE__", *found) |
//     @SystemVault!("balance", "__ALICE__", *balance) |
//     @SystemVault!("transfer", "__BOB__", 100, *d, *transfer) |
//     for (@(ok, handle) <- found) { @"check"!(("find", ok and handle != Nil)) } |
//     for (@(ok, b) <- balance) { @"check"!(("balance", ok and b > 0n and b <= 10000000n)) } |
//     for (_ <- transfer) { @"check"!(("transfer answered", false)) }
//   }
// }
const VAULT_FACADE: &str = r#"
new rl(`rho:registry:lookup`), d(`rho:system:deployerId`), svCh, found, balance, created,
    vaultBalance, transfer, deployerKey, unforgeableKey, seed in {
  rl!(`rho:vault:system`, *svCh) |
  for (@(_, SystemVault) <- svCh) {
    @SystemVault!("find", "__ALICE__", *found) |
    @SystemVault!("balance", "__ALICE__", *balance) |
    @SystemVault!("findOrCreate", "__ALICE__", *created) |
    @SystemVault!("deployerAuthKey", *d, *deployerKey) |
    @SystemVault!("unforgeableAuthKey", *seed, *unforgeableKey) |
    for (@(ok, handle) <- found) { @"check"!(("find", ok and handle != Nil)) } |
    for (@(ok, b) <- balance) { @"check"!(("balance", ok and b > 0n and b <= 10000000n)) } |
    for (@(ok, vault) <- created) {
      @"check"!(("findOrCreate", ok)) |
      @vault!("balance", *vaultBalance) |
      @vault!("transfer", "__BOB__", 100, *d, *transfer)
    } |
    for (@b <- vaultBalance) { @"check"!(("vault balance", b > 0n and b <= 10000000n)) } |
    for (@(ok, message) <- transfer) {
      @"check"!(("vault transfer refused", not ok and message == "__TRANSFER_REFUSAL__"))
    } |
    for (@(ok, message) <- deployerKey) {
      @"check"!(("deployerAuthKey refused", not ok and message == "__KEY_REFUSAL__"))
    } |
    for (@(ok, message) <- unforgeableKey) {
      @"check"!(("unforgeableAuthKey refused", not ok and message == "__KEY_REFUSAL__"))
    }
  }
}
"#;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
const VAULT_TRANSFER_REFUSAL: &str = "A vault transfer is not available on protocol 6. Move REV with rho:rev:wallet at the top level of your own deployment (decision 70).";

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
const AUTHORIZATION_KEY_REFUSAL: &str = "An authorization key is not available on protocol 6. Move REV with rho:rev:wallet at the top level of your own deployment (decision 70).";

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the 15 entry points of
// the delegation port (lane J design section 6.3), and dev's getRewards answer, one entry at 0n
// (section 6.1). The replaced lines were
// `        threshold, params, withdraw, slash, close, imageCh, committed, revealed, registered, handleCh in {`
// and `      for (@r <- rewards) { @"check"!(("getRewards", r == {})) } |`.
const POS_ENTRY_POINTS: &str = r#"
new rl(`rho:registry:lookup`), d(`rho:system:deployerId`), keccak(`rho:crypto:keccak256Hash`), posCh in {
  rl!(`rho:system:pos`, *posCh) |
  for (@(_, PoS) <- posCh) {
    new bonds, active, withdrawers, pending, rewards, epochRewards, epoch, quarantine,
        threshold, params, withdraw, slash, close, imageCh, committed, revealed, registered, handleCh,
        minimumBond, maximumBond, activeCount, delegatorCap, delegationsCh, delegatorsCh, totalsCh,
        pendingUndelegationsCh, delegatorRewardsCh, effectiveCh, outcomeCh, delegated, undelegated,
        completed, claimed in {
      @PoS!("getBonds", *bonds) |
      @PoS!("getActiveValidators", *active) |
      @PoS!("getWithdrawers", *withdrawers) |
      @PoS!("getPendingWithdrawer", *pending) |
      @PoS!("getRewards", *rewards) |
      @PoS!("getCurrentEpochRewards", *epochRewards) |
      @PoS!("getEpochLength", *epoch) |
      @PoS!("getQuarantineLength", *quarantine) |
      @PoS!("getFaultToleranceThresholdPpm", *threshold) |
      @PoS!("getConsensusParameters", *params) |
      @PoS!("getMinimumBond", *minimumBond) |
      @PoS!("getMaximumBond", *maximumBond) |
      @PoS!("getNumberOfActiveValidators", *activeCount) |
      @PoS!("getMaximumDelegatorsPerValidator", *delegatorCap) |
      @PoS!("getDelegations", *delegationsCh) |
      @PoS!("getValidatorDelegators", *delegatorsCh) |
      @PoS!("getDelegatedTotals", *totalsCh) |
      @PoS!("getPendingUndelegations", *pendingUndelegationsCh) |
      @PoS!("getDelegatorRewards", *delegatorRewardsCh) |
      @PoS!("getEffectiveBonds", *effectiveCh) |
      @PoS!("getDelegationOutcome", *d, *outcomeCh) |
      @PoS!("delegate", *d, "00".hexToBytes(), 100n, *delegated) |
      @PoS!("undelegate", *d, "00".hexToBytes(), 100n, *undelegated) |
      @PoS!("completeUndelegate", *d, "00".hexToBytes(), *completed) |
      @PoS!("claimDelegatorRewards", *d, *claimed) |
      for (@m <- minimumBond) { @"check"!(("getMinimumBond", m >= 0n)) } |
      for (@m <- maximumBond) { @"check"!(("getMaximumBond", m >= 0n)) } |
      for (@n <- activeCount) { @"check"!(("getNumberOfActiveValidators", n > 0)) } |
      for (@n <- delegatorCap) { @"check"!(("getMaximumDelegatorsPerValidator", n > 0)) } |
      for (@x <- delegationsCh) { @"check"!(("getDelegations", x == {})) } |
      for (@x <- delegatorsCh) { @"check"!(("getValidatorDelegators", x == {})) } |
      for (@x <- totalsCh) { @"check"!(("getDelegatedTotals", x == {})) } |
      for (@x <- pendingUndelegationsCh) { @"check"!(("getPendingUndelegations", x == {})) } |
      for (@x <- delegatorRewardsCh) { @"check"!(("getDelegatorRewards", x == {})) } |
      for (@x <- effectiveCh) { @"check"!(("getEffectiveBonds", x.size() == 1)) } |
      for (@x <- outcomeCh) { @"check"!(("getDelegationOutcome", x == Nil)) } |
      for (@x <- delegated) { @"check"!(("delegate", x == (false, "expected a delegation receipt from rho:rev:bond"))) } |
      for (@x <- undelegated) { @"check"!(("undelegate", x == (false, "Unknown delegator handle"))) } |
      for (@x <- completed) { @"check"!(("completeUndelegate", x == (false, "Unknown delegator handle"))) } |
      for (@x <- claimed) { @"check"!(("claimDelegatorRewards", x == (false, "Unknown delegator handle"))) } |
      for (@b <- bonds) { @"check"!(("getBonds", b.size() == 1)) } |
      for (@a <- active) { @"check"!(("getActiveValidators", a.size() == 1)) } |
      for (@w <- withdrawers) { @"check"!(("getWithdrawers", w == {})) } |
      for (@p <- pending) { @"check"!(("getPendingWithdrawer", p == {})) } |
      for (@r <- rewards) {
        match r.toList() {
          [(_, reward)] => { @"check"!(("getRewards", reward == 0n)) }
          _ => { @"check"!(("getRewards", false)) }
        }
      } |
      for (@r <- epochRewards) { @"check"!(("getCurrentEpochRewards", r.size() == 1)) } |
      for (@e <- epoch) { @"check"!(("getEpochLength", e > 0)) } |
      for (@q <- quarantine) { @"check"!(("getQuarantineLength", q >= 0)) } |
      for (@t <- threshold) { @"check"!(("getFaultToleranceThresholdPpm", t >= 0)) } |
      for (@(depth, lifespan, price, epochLength, phloLimit) <- params) {
        @"check"!(("getConsensusParameters", depth != Nil and lifespan != Nil and price != Nil and epochLength > 0 and phloLimit > 0))
      } |
      @PoS!("withdraw", *d, *withdraw) |
      for (@(ok, why) <- withdraw) { @"check"!(("withdraw", not ok and why == "Unknown validator handle")) } |
      @PoS!("slash", *d, "00".hexToBytes(), Nil, *slash) |
      for (@(ok, _) <- slash) { @"check"!(("slash", not ok)) } |
      @PoS!("closeBlock", Nil, *close) |
      for (@(ok, _) <- close) { @"check"!(("closeBlock", not ok)) } |
      keccak!("secret".toByteArray(), *imageCh) |
      for (@image <- imageCh) {
        @PoS!("commitRandomImage", *d, image, *committed) |
        @PoS!("revealRandom", *d, "secret".toByteArray(), *revealed) |
        for (@(c, why) <- committed) { @"check"!(("commitRandomImage", not c and why == "Unknown validator handle")) } |
        for (@(r, why) <- revealed) { @"check"!(("revealRandom", not r and why == "Unknown validator handle")) }
      } |
      @PoS!("bond", *d, 1000, *registered, *handleCh) |
      for (@b <- registered) { @"check"!(("bond", b == (false, "expected a bond receipt from rho:rev:bond"))) }
    }
  }
}
"#;

// Added by the ca-canary merge of 2026-11-28 (R1D, part 2 step 3): the nine checks of
// `UTILITIES`, each a term with the header of `UTILITIES`. The top-level checks of the term are
// separated by `\n  } |\n`, so each part closes its own `for` or `new` and the header `new`.
fn utility_parts() -> Vec<String> {
    let opening = " in {\n";
    let body_start = UTILITIES
        .find(opening)
        .expect("the utility term has a header")
        + opening.len();
    let body_end = UTILITIES.rfind("\n}\n").expect("the utility term closes");
    let (header, body) = (&UTILITIES[..body_start], &UTILITIES[body_start..body_end]);
    let blocks: Vec<&str> = body.split("\n  } |\n").collect();
    let last = blocks.len() - 1;
    blocks
        .iter()
        .enumerate()
        .map(|(index, block)| match index == last {
            true => format!("{header}{block}\n}}\n"),
            false => format!("{header}{block}\n  }}\n}}\n"),
        })
        .collect()
}

#[tokio::test]
async fn the_v6_utility_contracts_answer_under_seal_records() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice]).await;
    // Changed by the ca-canary merge of 2026-11-28 (R1D, part 2 step 3): each of the nine checks
    // runs in its own deployment from the genesis state, and the test reads the checks of all
    // nine. In one deployment the authority bytes of the nine checks exceed the authority byte
    // bound (`encoded_authority_bytes`, 262,144 bytes): 291,910 bytes in 1,588 rows, near the sum
    // of the nine checks run alone (293,175 bytes; 22,657 to 50,895 bytes each). It was:
    // let executed = execute(&rm, &genesis, UTILITIES, &alice, &proposer).await;
    // let checks = checks(&rm, &executed.mid_root).await;
    let parts = utility_parts();
    assert_eq!(parts.len(), 9);
    let mut answered = BTreeMap::new();
    for part in &parts {
        let executed = execute(&rm, &genesis, part, &alice, &proposer).await;
        answered.extend(checks(&rm, &executed.mid_root).await);
    }
    let checks = answered;
    let labels = [
        "authKey",
        "either",
        "listOps",
        "makeMint",
        "nonNegativeNumber",
        "registry",
        "stack",
        "tokenMetadata",
        "treeHashMap",
    ];
    assert_eq!(
        checks.keys().cloned().collect::<Vec<_>>(),
        labels.map(String::from).to_vec()
    );
    assert!(checks.values().all(|ok| *ok), "{checks:?}");
}

// Retired by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the facade answers a
// vault transfer with a refusal, and
// the_v6_vault_facade_finds_reads_and_refuses_a_transfer_and_the_keys_under_seal_records replaces
// this test (lane J design sections 5.1, 6.3 and 6.4). Its `transfer` sent to SystemVault itself
// still gets no answer, because the facade answers `transfer` only on a vault. This merge had
// changed its balance assertions to U256 amounts (DR-139 item 3). Restore the test
// the_v6_vault_facade_finds_and_reads_under_seal_records_and_has_no_transfer and its term
// VAULT_FACADE from:
// git show 3c5d4fe4c:casper/tests/v6/genesis_contracts_records_spec.rs

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port).
#[tokio::test]
async fn the_v6_vault_facade_finds_reads_and_refuses_a_transfer_and_the_keys_under_seal_records() {
    let (alice, bob, proposer) = (party(), party(), party());
    let (rm, genesis) = shard(&[&alice]).await;
    let term = VAULT_FACADE
        .replace("__ALICE__", &alice.address)
        .replace("__BOB__", &bob.address)
        .replace("__TRANSFER_REFUSAL__", VAULT_TRANSFER_REFUSAL)
        .replace("__KEY_REFUSAL__", AUTHORIZATION_KEY_REFUSAL);
    let executed = execute(&rm, &genesis, &term, &alice, &proposer).await;
    let checks = checks(&rm, &executed.mid_root).await;
    let labels = [
        "balance",
        "deployerAuthKey refused",
        "find",
        "findOrCreate",
        "unforgeableAuthKey refused",
        "vault balance",
        "vault transfer refused",
    ];
    assert_eq!(
        checks,
        labels
            .map(|label| (label.to_string(), true))
            .into_iter()
            .collect::<BTreeMap<_, _>>()
    );
    assert_eq!(
        read_wallet_balance(&rm, &executed.settled_root, &bob.owner)
            .await
            .expect("the payee's balance reads"),
        U256::ZERO
    );
    assert_eq!(
        read_wallet_balance(&rm, &executed.settled_root, &alice.owner)
            .await
            .expect("the payer's balance reads"),
        U256::from_u64(10_000_000)
            .checked_sub(
                executed
                    .settlement
                    .debited()
                    .expect("the debit is within range")
            )
            .expect("the debit is at most the balance")
    );
}

#[tokio::test]
async fn every_pos_v6_entry_point_answers_under_seal_records() {
    let (alice, proposer) = (party(), party());
    let (rm, genesis) = shard(&[&alice]).await;
    let executed = execute(&rm, &genesis, POS_ENTRY_POINTS, &alice, &proposer).await;
    let checks = checks(&rm, &executed.mid_root).await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): 31 labels, with the 15
    // entry points of the delegation port (lane J design section 6.3). The 16 replaced labels were
    // bond, closeBlock, commitRandomImage, getActiveValidators, getBonds, getConsensusParameters,
    // getCurrentEpochRewards, getEpochLength, getFaultToleranceThresholdPpm, getPendingWithdrawer,
    // getQuarantineLength, getRewards, getWithdrawers, revealRandom, slash and withdraw.
    let labels = [
        "bond",
        "claimDelegatorRewards",
        "closeBlock",
        "commitRandomImage",
        "completeUndelegate",
        "delegate",
        "getActiveValidators",
        "getBonds",
        "getConsensusParameters",
        "getCurrentEpochRewards",
        "getDelegatedTotals",
        "getDelegationOutcome",
        "getDelegations",
        "getDelegatorRewards",
        "getEffectiveBonds",
        "getEpochLength",
        "getFaultToleranceThresholdPpm",
        "getMaximumBond",
        "getMaximumDelegatorsPerValidator",
        "getMinimumBond",
        "getNumberOfActiveValidators",
        "getPendingUndelegations",
        "getPendingWithdrawer",
        "getQuarantineLength",
        "getRewards",
        "getValidatorDelegators",
        "getWithdrawers",
        "revealRandom",
        "slash",
        "undelegate",
        "withdraw",
    ];
    assert_eq!(
        checks.keys().cloned().collect::<Vec<_>>(),
        labels.map(String::from).to_vec()
    );
    assert!(checks.values().all(|ok| *ok), "{checks:?}");
}
