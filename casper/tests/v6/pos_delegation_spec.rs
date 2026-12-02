// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): stake delegation on
// PoSV6 as v6 block executor specs (lane J design section 6.2). Each test plays its blocks first,
// checks what the plays wrote, and then replays every block that it played.
use std::collections::HashMap;
use std::sync::Arc;

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::rholang::runtime::RuntimeOps;
use casper::rust::util::rholang::costacc::slash_deploy::SlashDeploy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
use casper::rust::v6::executor::BlockExecutor;
use casper::rust::v6::genesis_wallets::{read_bond_balance, read_wallet_balance};
use casper::rust::v6::record::ExecutionRecord;
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rhoapi::Par;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, Bond, F1r3flyState, Header, ProcessedUserDeploy,
};
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use num_bigint::BigInt;
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner;
use rholang::rust::interpreter::accounting::rev_stack::delegation::delegation_owner;
use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel_id, WalletOwner};
use rholang::rust::interpreter::rho_type::{
    RhoBigInt, RhoBoolean, RhoNumber, RhoString, RhoTuple2,
};
use rholang::rust::interpreter::system_processes::BlockData;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use shared::rust::token_amount::TokenAmount;
use shared::rust::u256::U256;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

const PHLO_LIMIT: u64 = 1_000_000;
const FUNDS: u64 = 1_000_000_000;
const STAKE: u64 = 1_000;
const ANOTHER_VALIDATOR: &str = "The delegation receipt is for another validator.";
const NOT_COVERED: &str = "The delegation escrow does not cover this delegation.";
const ABOVE_MAXIMUM: &str = "Delegation would exceed validator maximum effective bond.";
const LIMIT_REACHED: &str = "Validator delegator limit reached.";
const PENDING_WITHDRAWAL: &str = "Validator is pending withdrawal.";

struct Party {
    sk: PrivateKey,
    pk: PublicKey,
    owner: WalletOwner,
}

fn party() -> Party {
    let (sk, pk) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).expect("a wallet owner");
    Party { sk, pk, owner }
}

struct Setup {
    validators: usize,
    epoch_length: i32,
    quarantine_length: i32,
    minimum_bond: u64,
    maximum_bond: u64,
    active_validators: u32,
}

impl Default for Setup {
    fn default() -> Self {
        Setup {
            validators: 1,
            epoch_length: 1000,
            quarantine_length: 10,
            minimum_bond: 1,
            maximum_bond: i64::MAX as u64,
            active_validators: 100,
        }
    }
}

struct Shard {
    rm: Arc<RuntimeManager>,
    genesis: StateHash,
    validators: Vec<Party>,
    proposer: Party,
    executor: BlockExecutor,
}

async fn shard(funded: &[&Party], setup: Setup) -> Shard {
    let rm = mk_runtime_manager("v6-delegation", Some(Genesis::default_mergeable_tags_arc())).await;
    rm.set_protocol_v6(true);
    let (validator_keys, _, mut genesis) =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(setup.validators));
    genesis.version = PROTOCOL_V6;
    genesis.proof_of_stake.epoch_length = setup.epoch_length;
    genesis.proof_of_stake.quarantine_length = setup.quarantine_length;
    genesis.proof_of_stake.minimum_bond = TokenAmount::from(setup.minimum_bond);
    genesis.proof_of_stake.maximum_bond = TokenAmount::from(setup.maximum_bond);
    genesis.proof_of_stake.number_of_active_validators = setup.active_validators;
    for validator in genesis.proof_of_stake.validators.iter_mut() {
        validator.stake = TokenAmount::from(STAKE);
    }
    let validators: Vec<Party> = validator_keys
        .into_iter()
        .map(|(sk, pk)| Party {
            owner: WalletOwner::from_public_key(&pk).expect("a wallet owner"),
            sk,
            pk,
        })
        .collect();
    let mut vaults = Vec::with_capacity(funded.len() + validators.len());
    vaults.extend(funded.iter().map(|p| Vault {
        vault_address: VaultAddress::from_public_key(&p.pk).expect("a valid key"),
        initial_balance: TokenAmount::from(FUNDS),
    }));
    vaults.extend(validators.iter().map(|p| Vault {
        vault_address: VaultAddress::from_public_key(&p.pk).expect("a valid key"),
        initial_balance: TokenAmount::from(FUNDS),
    }));
    genesis.vaults = vaults;
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .expect("the genesis block");
    let rm = Arc::new(rm);
    let executor = BlockExecutor::new(rm.clone(), 2);
    Shard {
        rm,
        genesis: block.body.state.post_state_hash.clone(),
        validators,
        proposer: party(),
        executor,
    }
}

fn envelope(term: &str, ts: i64, who: &Party) -> ProcessedUserDeploy {
    ProcessedUserDeploy::Offered(
        OfferedProcessedDeploy::ordered(super::v6_envelope(&who.sk, ts, term, PHLO_LIMIT, 1))
            .expect("an ordered body entry"),
    )
}

fn block(number: i64, deploys: Vec<ProcessedUserDeploy>, proposer: &Party) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from(format!("v6-delegation-{number}").into_bytes()),
        header: Header {
            parents_hash_list: vec![],
            timestamp: number * 100 + 99,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: number,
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
        seq_num: number as i32,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    }
}

async fn play(executor: &BlockExecutor, root: &StateHash, block: &BlockMessage) -> BlockRecord {
    let record = executor
        .execute(root, block)
        .await
        .expect("the block executes");
    for (i, entry) in record.executed().iter().enumerate() {
        assert_eq!(
            entry.outcome,
            EnvelopeOutcome::Completed,
            "block {} envelope {i}: {:?}",
            block.body.state.block_number,
            record.gate().get(i).map(|g| g.verdict.clone())
        );
    }
    assert!(
        record.void_reason().is_none(),
        "block {}: {:?}",
        block.body.state.block_number,
        record.void_reason()
    );
    record
}

struct Chain<'a> {
    shard: &'a Shard,
    root: StateHash,
    number: i64,
    played: Vec<(BlockRecord, BlockMessage)>,
}

impl<'a> Chain<'a> {
    fn new(shard: &'a Shard) -> Self {
        Chain {
            shard,
            root: shard.genesis.clone(),
            number: 0,
            played: Vec::new(),
        }
    }

    fn proposal(&mut self, number: i64, deploys: &[(&str, &Party)]) -> BlockMessage {
        self.number = number;
        let mut envelopes = Vec::with_capacity(deploys.len());
        envelopes.extend(
            deploys
                .iter()
                .enumerate()
                .map(|(i, (term, who))| envelope(term, number * 100 + i as i64, who)),
        );
        block(number, envelopes, &self.shard.proposer)
    }

    async fn play_at(&mut self, number: i64, deploys: &[(&str, &Party)]) -> StateHash {
        let proposal = self.proposal(number, deploys);
        let record = play(&self.shard.executor, &self.root, &proposal).await;
        self.root = record.post_root().clone();
        self.played.push((record, proposal));
        self.root.clone()
    }

    async fn play(&mut self, deploys: &[(&str, &Party)]) -> StateHash {
        let number = self.number + 1;
        self.play_at(number, deploys).await
    }

    async fn play_unchecked(&mut self, deploys: &[(&str, &Party)]) -> BlockRecord {
        let number = self.number + 1;
        let proposal = self.proposal(number, deploys);
        let record = self
            .shard
            .executor
            .execute(&self.root, &proposal)
            .await
            .expect("the block executes");
        self.root = record.post_root().clone();
        self.played.push((record.clone(), proposal));
        record
    }

    fn charge(&self) -> BigInt {
        BigInt::from(
            self.played
                .last()
                .expect("a played block")
                .0
                .settlement()
                .expect("a settlement")
                .debited()
                .expect("the debit is within range"),
        )
    }

    fn close_phlo(&self) -> u64 { self.played.last().expect("a played block").0.close_phlo() }

    fn debit_of(&self, owner: &WalletOwner) -> BigInt {
        self.played
            .last()
            .expect("a played block")
            .0
            .settlement()
            .expect("a settlement")
            .debits
            .get(&wallet_channel_id(owner))
            .map(|debit| BigInt::from(*debit))
            .unwrap_or_default()
    }

    fn owner_draws_of(&self, owner: &WalletOwner) -> BigInt {
        let wallet = wallet_channel_id(owner);
        self.played
            .last()
            .expect("a played block")
            .0
            .settlement()
            .expect("a settlement")
            .owner_draws
            .iter()
            .filter(|row| row.wallet == wallet)
            .map(|row| BigInt::from(row.comm_rev) + BigInt::from(row.byte_rev))
            .sum()
    }

    fn rebase(&mut self, root: StateHash) { self.root = root; }

    async fn replay(&self) {
        for (record, block) in &self.played {
            let replayed = self
                .shard
                .executor
                .replay(record, block)
                .await
                .expect("the block replays");
            assert_eq!(&replayed, record.post_root());
        }
    }
}

fn key_hex(pk: &PublicKey) -> String { hex::encode(&pk.bytes) }

fn big(value: i64) -> BigInt { BigInt::from(value) }

fn delegate_term(delegations: &[(&PublicKey, u64, &str, &str)]) -> String {
    let parts = delegations
        .iter()
        .map(|(validator, deposit, amount, stash)| {
            format!(
                r#"new deposited, registered in {{
                     rb!("delegate", (*d, "{v}".hexToBytes(), {deposit}n), *deposited) |
                     for (@deposit <- deposited) {{
                       match deposit {{
                         (true, receipt) => {{
                           @"{stash}-receipt"!(receipt) |
                           @PoS!("delegate", receipt, "{v}".hexToBytes(), {amount}, *registered)
                         }}
                         (false, why) => {{ @"{stash}-deposit"!(why) }}
                       }}
                     }} |
                     for (@r <- registered) {{ @"{stash}"!(r) }}
                   }}"#,
                v = key_hex(validator)
            )
        })
        .collect::<Vec<_>>()
        .join(" | ");
    format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{ {parts} }}
           }}"#
    )
}

fn delegate_one(validator: &PublicKey, deposit: u64, amount: &str, stash: &str) -> String {
    delegate_term(&[(validator, deposit, amount, stash)])
}

fn with_delegator_handle(call: &str, answer: &str) -> String {
    format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, handleCh, out in {{
             rb!("delegatorHandle", *d, *handleCh) |
             for (@(true, handle) <- handleCh) {{
               rl!(`rho:system:pos`, *posCh) |
               for (@(_, PoS) <- posCh) {{ {call} | for (@r <- out) {{ @"{answer}"!(r) }} }}
             }}
           }}"#
    )
}

fn with_validator_handle(call: &str, answer: &str) -> String {
    format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, handleCh, out in {{
             rb!("handle", *d, *handleCh) |
             for (@(true, handle) <- handleCh) {{
               rl!(`rho:system:pos`, *posCh) |
               for (@(_, PoS) <- posCh) {{ {call} | for (@r <- out) {{ @"{answer}"!(r) }} }}
             }}
           }}"#
    )
}

fn undelegate_term(validator: &PublicKey, amount: &str, answer: &str) -> String {
    with_delegator_handle(
        &format!(
            r#"@PoS!("undelegate", handle, "{}".hexToBytes(), {amount}, *out)"#,
            key_hex(validator)
        ),
        answer,
    )
}

fn complete_term(validator: &PublicKey, answer: &str) -> String {
    with_delegator_handle(
        &format!(
            r#"@PoS!("completeUndelegate", handle, "{}".hexToBytes(), *out)"#,
            key_hex(validator)
        ),
        answer,
    )
}

fn withdraw_term(answer: &str) -> String {
    with_validator_handle(r#"@PoS!("withdraw", handle, *out)"#, answer)
}

fn bond_term(amount: u64, answer: &str) -> String {
    format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, bonded, registered, handleCh in {{
             rb!("bond", (*d, {amount}n), *bonded) |
             for (@(true, receipt) <- bonded) {{
               rl!(`rho:system:pos`, *posCh) |
               for (@(_, PoS) <- posCh) {{ @PoS!("bond", receipt, {amount}n, *registered, *handleCh) }}
             }} |
             for (@r <- registered) {{ @"{answer}"!(r) }}
           }}"#
    )
}

async fn data(rm: &RuntimeManager, root: &StateHash, channel: &str) -> Vec<Par> {
    rm.get_data(root.clone(), &RhoString::create_par(channel.to_string()))
        .await
        .expect("the data of a public channel")
}

async fn answers(
    rm: &RuntimeManager,
    root: &StateHash,
    channel: &str,
) -> Vec<(bool, Option<String>)> {
    data(rm, root, channel)
        .await
        .iter()
        .map(|par| {
            let (ok, why) = RhoTuple2::unapply(par).expect("an (ok, value) reply");
            (
                RhoBoolean::unapply(&ok).expect("a boolean"),
                RhoString::unapply(&why),
            )
        })
        .collect()
}

fn admitted() -> Vec<(bool, Option<String>)> { vec![(true, None)] }

fn refused(why: &str) -> Vec<(bool, Option<String>)> { vec![(false, Some(why.to_string()))] }

async fn pos_answer(rm: &RuntimeManager, root: &StateHash, method: &str, body: &str) -> Par {
    let query = format!(
        r#"new ret, rl(`rho:registry:lookup`), posCh, answerCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh) {{
               @PoS!("{method}", *answerCh) |
               for (@x <- answerCh) {{ {body} }}
             }}
           }}"#
    );
    let answer = super::v6_explore(rm, query, root).await;
    assert_eq!(answer.len(), 1, "{method} answers once: {body}");
    answer[0].clone()
}

async fn pos_big(rm: &RuntimeManager, root: &StateHash, method: &str, expr: &str) -> BigInt {
    RhoBigInt::unapply(&pos_answer(rm, root, method, &format!("ret!({expr})")).await)
        .unwrap_or_else(|| panic!("{method} {expr} is a BigInt"))
}

async fn pos_int(rm: &RuntimeManager, root: &StateHash, method: &str, expr: &str) -> i64 {
    RhoNumber::unapply(&pos_answer(rm, root, method, &format!("ret!({expr})")).await)
        .unwrap_or_else(|| panic!("{method} {expr} is an Int"))
}

async fn pos_check(rm: &RuntimeManager, root: &StateHash, method: &str, expr: &str) -> bool {
    RhoBoolean::unapply(&pos_answer(rm, root, method, &format!("ret!({expr})")).await)
        .unwrap_or_else(|| panic!("{method} {expr} is a boolean"))
}

async fn delegated(rm: &RuntimeManager, root: &StateHash, d: &PublicKey, v: &PublicKey) -> BigInt {
    pos_big(
        rm,
        root,
        "getDelegations",
        &format!(
            r#"x.getOrElse("{}".hexToBytes(), {{}}).getOrElse("{}".hexToBytes(), 0n)"#,
            key_hex(d),
            key_hex(v)
        ),
    )
    .await
}

async fn delegated_total(rm: &RuntimeManager, root: &StateHash, v: &PublicKey) -> BigInt {
    pos_big(
        rm,
        root,
        "getDelegatedTotals",
        &format!(r#"x.getOrElse("{}".hexToBytes(), 0n)"#, key_hex(v)),
    )
    .await
}

async fn effective(rm: &RuntimeManager, root: &StateHash, v: &PublicKey) -> BigInt {
    pos_big(
        rm,
        root,
        "getEffectiveBonds",
        &format!(r#"x.getOrElse("{}".hexToBytes(), 0n)"#, key_hex(v)),
    )
    .await
}

async fn self_bond(rm: &RuntimeManager, root: &StateHash, v: &PublicKey) -> Option<BigInt> {
    let stake = pos_big(
        rm,
        root,
        "getBonds",
        &format!(r#"x.getOrElse("{}".hexToBytes(), -1n)"#, key_hex(v)),
    )
    .await;
    match stake >= big(0) {
        true => Some(stake),
        false => None,
    }
}

async fn pending(rm: &RuntimeManager, root: &StateHash, d: &PublicKey, v: &PublicKey) -> BigInt {
    RhoBigInt::unapply(
        &pos_answer(
            rm,
            root,
            "getPendingUndelegations",
            &format!(
                r#"match x.getOrElse("{}".hexToBytes(), {{}}).getOrElse("{}".hexToBytes(), (0n, 0)) {{ (amount, _) => {{ ret!(amount) }} }}"#,
                key_hex(d),
                key_hex(v)
            ),
        )
        .await,
    )
    .expect("a pending amount is a BigInt")
}

async fn listed(rm: &RuntimeManager, root: &StateHash, d: &PublicKey, v: &PublicKey) -> bool {
    pos_check(
        rm,
        root,
        "getValidatorDelegators",
        &format!(
            r#"x.getOrElse("{}".hexToBytes(), {{}}).contains("{}".hexToBytes())"#,
            key_hex(v),
            key_hex(d)
        ),
    )
    .await
}

async fn absent(rm: &RuntimeManager, root: &StateHash, method: &str, key: &PublicKey) -> bool {
    pos_check(
        rm,
        root,
        method,
        &format!(r#"x.contains("{}".hexToBytes()) == false"#, key_hex(key)),
    )
    .await
}

async fn escrow(rm: &RuntimeManager, root: &StateHash, d: &PublicKey, v: &PublicKey) -> BigInt {
    BigInt::from(
        read_wallet_balance(rm, root, &delegation_owner(&d.bytes, &v.bytes))
            .await
            .expect("an escrow balance"),
    )
}

async fn wallet(rm: &RuntimeManager, root: &StateHash, owner: &WalletOwner) -> BigInt {
    BigInt::from(
        read_wallet_balance(rm, root, owner)
            .await
            .expect("a wallet balance"),
    )
}

async fn bond_balance(rm: &RuntimeManager, root: &StateHash, v: &PublicKey) -> BigInt {
    BigInt::from(
        read_bond_balance(rm, root, &v.bytes)
            .await
            .expect("a bond balance"),
    )
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Admitted,
    Refused(String),
    Unsettled,
}

async fn outcome(rm: &RuntimeManager, root: &StateHash, receipt_stash: &str) -> Outcome {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): a receipt takes
    // the kind of its first bind (dev's normalizer), so the peek is a receipt of its own and keeps
    // its datum. It was:
    //              for (@(_, PoS) <- posCh & @receipt <<- @"{receipt_stash}") {{
    let query = format!(
        r#"new ret, rl(`rho:registry:lookup`), posCh, answerCh in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh; @receipt <<- @"{receipt_stash}") {{
               @PoS!("getDelegationOutcome", receipt, *answerCh) |
               for (@x <- answerCh) {{ ret!(x) }}
             }}
           }}"#
    );
    let answer = super::v6_explore(rm, query, root).await;
    assert_eq!(answer.len(), 1, "getDelegationOutcome answers once");
    match RhoTuple2::unapply(&answer[0]) {
        Some((ok, why)) => match RhoBoolean::unapply(&ok).expect("a boolean") {
            true => Outcome::Admitted,
            false => Outcome::Refused(RhoString::unapply(&why).expect("a refusal text")),
        },
        None => Outcome::Unsettled,
    }
}

fn stake_of(bonds: &[Bond], v: &PublicKey) -> Option<TokenAmount> {
    bonds
        .iter()
        .find(|bond| bond.validator == v.bytes)
        .map(|bond| bond.stake.clone())
}

async fn slash(shard: &Shard, root: &StateHash, offender: &PublicKey) -> StateHash {
    let mut equivocation = block(0, vec![], &shard.proposer);
    equivocation.sender = offender.bytes.clone();
    let mut twin = equivocation.clone();
    twin.header.timestamp += 1;
    let mut evidence = models::rust::casper::protocol::casper_message::EquivocationEvidence {
        first: casper::rust::util::proto_util::block_commitment(&equivocation),
        second: casper::rust::util::proto_util::block_commitment(&twin),
    };
    if casper::rust::util::proto_util::commitment_hash(&evidence.first)
        > casper::rust::util::proto_util::commitment_hash(&evidence.second)
    {
        std::mem::swap(&mut evidence.first, &mut evidence.second);
    }
    let slash = SlashDeploy::new(evidence, shard.proposer.pk.clone(), 1);
    let invalid = slash.cited_block_hash();
    let data = BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: shard.proposer.pk.clone(),
        seq_num: 1,
    };
    let invalid_blocks = HashMap::from([(invalid, offender.bytes.clone())]);
    let (slashed, _, system) = shard
        .rm
        .compute_state(
            root,
            vec![],
            vec![SystemDeployEnum::Slash(slash)],
            data.clone(),
            Some(invalid_blocks.clone()),
        )
        .await
        .expect("the slash runs");
    assert_eq!(system.len(), 1);
    assert!(!system[0].clone().failed(), "{:?}", system[0]);
    let replayed = shard
        .rm
        .replay_compute_state(root, vec![], system, &data, Some(invalid_blocks), false)
        .await
        .expect("the slash replays");
    assert_eq!(replayed, slashed);
    slashed
}

async fn move_native(
    rm: &RuntimeManager,
    root: &StateHash,
    from: &WalletOwner,
    to: &WalletOwner,
    amount: u64,
) -> StateHash {
    use rholang::rust::interpreter::accounting::rev_stack::RevStacks;
    use rholang::rust::interpreter::rho_runtime::RhoRuntime;
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    let mut runtime = rm.spawn_runtime().await.expect("a runtime of the shard");
    runtime
        .reset(&Blake2b256Hash::from_bytes_prost(root))
        .await
        .expect("the runtime resets to the root");
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().expect("a hot store"))
        .transfer(from, to, U256::from_u64(amount))
        .expect("the test store moves the REV");
    runtime.create_checkpoint().await.root.to_bytes_prost()
}

#[tokio::test]
async fn a_delegation_is_admitted_at_the_close_and_counts_as_weight() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(answers(rm, &post, "alice").await, admitted());
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(300));
    assert_eq!(delegated_total(rm, &post, validator).await, big(300));
    assert!(listed(rm, &post, &alice.pk, validator).await);
    assert_eq!(effective(rm, &post, validator).await, big(1_300));
    assert_eq!(self_bond(rm, &post, validator).await, Some(big(1_000)));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(300));
    assert_eq!(outcome(rm, &post, "alice-receipt").await, Outcome::Admitted);
    let bonds = rm.compute_bonds(&post).await.expect("the bonds");
    assert_eq!(
        stake_of(&bonds, validator),
        Some(TokenAmount::from(1_300u64))
    );
    chain.replay().await;
}

#[tokio::test]
async fn an_undelegation_moves_stake_to_pending_and_out_of_the_weight() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "100n", "undelegated");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(answers(rm, &post, "undelegated").await, admitted());
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(200));
    assert_eq!(delegated_total(rm, &post, validator).await, big(200));
    assert_eq!(pending(rm, &post, &alice.pk, validator).await, big(100));
    assert_eq!(effective(rm, &post, validator).await, big(1_200));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(300));
    assert!(
        pos_check(
            rm,
            &post,
            "getPendingUndelegations",
            &format!(
                r#"x.get("{}".hexToBytes()).get("{}".hexToBytes()) == (100n, 1002)"#,
                key_hex(&alice.pk),
                key_hex(validator)
            ),
        )
        .await
    );
    chain.replay().await;
}

#[tokio::test]
async fn pending_undelegations_do_not_count_as_weight() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "300n", "undelegated");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(answers(rm, &post, "undelegated").await, admitted());
    assert_eq!(pending(rm, &post, &alice.pk, validator).await, big(300));
    assert_eq!(delegated_total(rm, &post, validator).await, big(0));
    assert_eq!(effective(rm, &post, validator).await, big(1_000));
    let bonds = rm.compute_bonds(&post).await.expect("the bonds");
    assert_eq!(
        stake_of(&bonds, validator),
        Some(TokenAmount::from(1_000u64))
    );
    chain.replay().await;
}

#[tokio::test]
async fn claiming_delegator_rewards_is_refused_while_rewards_are_zero() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = with_delegator_handle(r#"@PoS!("claimDelegatorRewards", handle, *out)"#, "claimed");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(
        answers(rm, &post, "claimed").await,
        refused("No delegator rewards available.")
    );
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(300));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(300));
    chain.replay().await;
}

#[tokio::test]
async fn delegator_rewards_report_zero() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        epoch_length: 2,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    chain.play(&[]).await;
    let post = chain.play(&[]).await;
    assert!(pos_check(rm, &post, "getDelegatorRewards", "x == {}").await);
    assert_eq!(
        pos_big(
            rm,
            &post,
            "getRewards",
            &format!(r#"x.getOrElse("{}".hexToBytes(), -1n)"#, key_hex(validator)),
        )
        .await,
        big(0)
    );
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(300));
    chain.replay().await;
}

#[tokio::test]
async fn a_validator_withdraw_converts_its_delegations_to_pending_undelegations() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        validators: 2,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0];
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(&validator.pk, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = withdraw_term("withdrawn");
    let post = chain.play(&[(&term, validator)]).await;
    assert_eq!(answers(rm, &post, "withdrawn").await, admitted());
    assert_eq!(delegated(rm, &post, &alice.pk, &validator.pk).await, big(0));
    assert_eq!(delegated_total(rm, &post, &validator.pk).await, big(0));
    assert_eq!(pending(rm, &post, &alice.pk, &validator.pk).await, big(300));
    assert!(!listed(rm, &post, &alice.pk, &validator.pk).await);
    assert!(absent(rm, &post, "getDelegations", &alice.pk).await);
    assert_eq!(escrow(rm, &post, &alice.pk, &validator.pk).await, big(300));
    chain.replay().await;
}

#[tokio::test]
async fn a_pending_undelegation_is_slashed_before_completion() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        epoch_length: 2,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "100n", "undelegated");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(pending(rm, &post, &alice.pk, validator).await, big(100));
    let compute = wallet(rm, &post, &compute_wallet_owner()).await;
    let slashed = slash(&shard, &post, validator).await;
    assert_eq!(
        wallet(rm, &slashed, &compute_wallet_owner()).await - compute,
        big(1_000 + 300)
    );
    assert_eq!(escrow(rm, &slashed, &alice.pk, validator).await, big(0));
    assert_eq!(pending(rm, &slashed, &alice.pk, validator).await, big(0));
    assert_eq!(delegated(rm, &slashed, &alice.pk, validator).await, big(0));
    chain.rebase(slashed);
    let term = complete_term(validator, "completed");
    let after = chain.play_at(5, &[(&term, &alice)]).await;
    assert_eq!(
        answers(rm, &after, "completed").await,
        refused("No pending undelegation for validator.")
    );
    chain.replay().await;
}

#[tokio::test]
async fn a_slash_takes_active_and_pending_delegated_stake_to_the_compute_wallet() {
    let (alice, bob) = (party(), party());
    let shard = shard(&[&alice, &bob], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = delegate_one(validator, 200, "200n", "bob");
    chain.play(&[(&term, &bob)]).await;
    let term = undelegate_term(validator, "50n", "undelegated");
    let post = chain.play(&[(&term, &bob)]).await;
    assert_eq!(pending(rm, &post, &bob.pk, validator).await, big(50));
    let compute = wallet(rm, &post, &compute_wallet_owner()).await;
    let slashed = slash(&shard, &post, validator).await;
    assert_eq!(
        wallet(rm, &slashed, &compute_wallet_owner()).await - compute,
        big(1_000 + 300 + 200)
    );
    assert_eq!(escrow(rm, &slashed, &alice.pk, validator).await, big(0));
    assert_eq!(escrow(rm, &slashed, &bob.pk, validator).await, big(0));
    assert_eq!(bond_balance(rm, &slashed, validator).await, big(0));
    assert_eq!(delegated_total(rm, &slashed, validator).await, big(0));
    assert_eq!(pending(rm, &slashed, &bob.pk, validator).await, big(0));
    assert_eq!(self_bond(rm, &slashed, validator).await, Some(big(0)));
    assert_eq!(effective(rm, &slashed, validator).await, big(0));
    chain.replay().await;
}

#[tokio::test]
async fn a_slash_affects_only_its_validator_across_delegators() {
    let (alice, bob, carol) = (party(), party(), party());
    let shard = shard(&[&alice, &bob, &carol], Setup {
        validators: 2,
        ..Setup::default()
    })
    .await;
    let (first, second) = (&shard.validators[0].pk, &shard.validators[1].pk);
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(first, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = delegate_one(first, 200, "200n", "bob");
    chain.play(&[(&term, &bob)]).await;
    let term = delegate_one(second, 100, "100n", "carol");
    let post = chain.play(&[(&term, &carol)]).await;
    let compute = wallet(rm, &post, &compute_wallet_owner()).await;
    let slashed = slash(&shard, &post, first).await;
    assert_eq!(
        wallet(rm, &slashed, &compute_wallet_owner()).await - compute,
        big(1_000 + 300 + 200)
    );
    assert_eq!(escrow(rm, &slashed, &alice.pk, first).await, big(0));
    assert_eq!(escrow(rm, &slashed, &bob.pk, first).await, big(0));
    assert_eq!(escrow(rm, &slashed, &carol.pk, second).await, big(100));
    assert_eq!(delegated(rm, &slashed, &carol.pk, second).await, big(100));
    assert_eq!(delegated_total(rm, &slashed, second).await, big(100));
    assert_eq!(effective(rm, &slashed, second).await, big(1_100));
    assert_eq!(bond_balance(rm, &slashed, second).await, big(1_000));
    chain.replay().await;
}

#[tokio::test]
async fn a_slash_keeps_a_delegation_to_another_validator() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        validators: 2,
        ..Setup::default()
    })
    .await;
    let (first, second) = (&shard.validators[0].pk, &shard.validators[1].pk);
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_term(&[
        (first, 300, "300n", "to-first"),
        (second, 200, "200n", "to-second"),
    ]);
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(answers(rm, &post, "to-first").await, admitted());
    assert_eq!(answers(rm, &post, "to-second").await, admitted());
    let slashed = slash(&shard, &post, first).await;
    assert_eq!(escrow(rm, &slashed, &alice.pk, first).await, big(0));
    assert_eq!(escrow(rm, &slashed, &alice.pk, second).await, big(200));
    assert_eq!(delegated(rm, &slashed, &alice.pk, first).await, big(0));
    assert_eq!(delegated(rm, &slashed, &alice.pk, second).await, big(200));
    assert!(listed(rm, &slashed, &alice.pk, second).await);
    assert_eq!(delegated_total(rm, &slashed, second).await, big(200));
    chain.replay().await;
}

#[tokio::test]
async fn a_delegation_above_the_maximum_effective_bond_is_refused_at_the_close() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        maximum_bond: 1_500,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 600, "600n", "above");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(answers(rm, &post, "above").await, admitted());
    assert_eq!(
        outcome(rm, &post, "above-receipt").await,
        Outcome::Refused(ABOVE_MAXIMUM.to_string())
    );
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(0));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(0));
    let term = delegate_one(validator, 500, "500n", "at");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(outcome(rm, &post, "at-receipt").await, Outcome::Admitted);
    assert_eq!(effective(rm, &post, validator).await, big(1_500));
    chain.replay().await;
}

#[tokio::test]
async fn an_int_delegation_is_refused() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300", "int");
    let post = chain.play(&[(&term, &alice)]).await;
    let why = "Delegation amount must be a BigInt.";
    assert_eq!(answers(rm, &post, "int").await, refused(why));
    assert_eq!(
        outcome(rm, &post, "int-receipt").await,
        Outcome::Refused(why.to_string())
    );
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(0));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(0));
    chain.replay().await;
}

#[tokio::test]
async fn an_int_undelegation_is_refused() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "100", "int");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(
        answers(rm, &post, "int").await,
        refused("Undelegation amount must be a BigInt.")
    );
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(300));
    assert_eq!(pending(rm, &post, &alice.pk, validator).await, big(0));
    chain.replay().await;
}

#[tokio::test]
async fn a_delegation_below_the_minimum_is_refused() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        minimum_bond: 100,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 50, "50n", "small");
    let post = chain.play(&[(&term, &alice)]).await;
    let why = "Delegation is less than minimum.";
    assert_eq!(answers(rm, &post, "small").await, refused(why));
    assert_eq!(
        outcome(rm, &post, "small-receipt").await,
        Outcome::Refused(why.to_string())
    );
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(0));
    chain.replay().await;
}

#[tokio::test]
async fn a_second_pending_undelegation_for_the_pair_is_refused() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "100n", "first");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "50n", "second");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(answers(rm, &post, "first").await, admitted());
    assert_eq!(
        answers(rm, &post, "second").await,
        refused("Pending undelegation already exists for validator.")
    );
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(200));
    assert_eq!(pending(rm, &post, &alice.pk, validator).await, big(100));
    chain.replay().await;
}

#[tokio::test]
async fn bond_cannot_change_a_bonded_validator_after_delegation() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0];
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(&validator.pk, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = bond_term(500, "rebond");
    let post = chain.play(&[(&term, validator)]).await;
    assert_eq!(
        answers(rm, &post, "rebond").await,
        refused("Public key is already bonded.")
    );
    assert_eq!(self_bond(rm, &post, &validator.pk).await, Some(big(1_000)));
    assert_eq!(effective(rm, &post, &validator.pk).await, big(1_300));
    assert_eq!(
        delegated(rm, &post, &alice.pk, &validator.pk).await,
        big(300)
    );
    chain.replay().await;
}

#[tokio::test]
async fn delegated_totals_and_effective_bonds_reflect_the_active_remainder() {
    let (alice, bob) = (party(), party());
    let shard = shard(&[&alice, &bob], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = delegate_one(validator, 200, "200n", "bob");
    chain.play(&[(&term, &bob)]).await;
    let term = undelegate_term(validator, "100n", "undelegated");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(200));
    assert_eq!(delegated(rm, &post, &bob.pk, validator).await, big(200));
    assert_eq!(delegated_total(rm, &post, validator).await, big(400));
    assert_eq!(effective(rm, &post, validator).await, big(1_400));
    chain.replay().await;
}

#[tokio::test]
async fn the_bond_getters_expose_the_genesis_parameters() {
    let shard = shard(&[], Setup {
        minimum_bond: 7,
        maximum_bond: 9_000,
        active_validators: 5,
        epoch_length: 12,
        quarantine_length: 34,
        ..Setup::default()
    })
    .await;
    let (rm, root) = (&shard.rm, &shard.genesis);
    assert_eq!(pos_big(rm, root, "getMinimumBond", "x").await, big(7));
    assert_eq!(pos_big(rm, root, "getMaximumBond", "x").await, big(9_000));
    assert_eq!(
        pos_int(rm, root, "getNumberOfActiveValidators", "x").await,
        5
    );
    assert_eq!(
        pos_int(rm, root, "getMaximumDelegatorsPerValidator", "x").await,
        80
    );
    assert_eq!(pos_int(rm, root, "getEpochLength", "x").await, 12);
    assert_eq!(pos_int(rm, root, "getQuarantineLength", "x").await, 34);
}

async fn fill_the_cap(chain: &mut Chain<'_>, validator: &PublicKey, delegators: &[Party]) {
    for (i, delegator) in delegators.iter().enumerate() {
        let stash = format!("cap-{i}");
        let term = delegate_one(validator, 100, "100n", &stash);
        let post = chain.play(&[(&term, delegator)]).await;
        assert_eq!(
            outcome(&chain.shard.rm, &post, &format!("{stash}-receipt")).await,
            Outcome::Admitted,
            "delegator {i}"
        );
    }
}

fn cap_setup() -> Setup {
    Setup {
        active_validators: 1,
        ..Setup::default()
    }
}

#[tokio::test]
async fn a_cap_sized_delegator_set_is_admitted_and_one_more_is_refused() {
    let delegators: Vec<Party> = (0..17).map(|_| party()).collect();
    let funded: Vec<&Party> = delegators.iter().collect();
    let shard = shard(&funded, cap_setup()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    assert_eq!(
        pos_int(rm, &shard.genesis, "getMaximumDelegatorsPerValidator", "x").await,
        16
    );
    let mut chain = Chain::new(&shard);
    fill_the_cap(&mut chain, validator, &delegators[..16]).await;
    let term = delegate_one(validator, 100, "100n", "one-more");
    let post = chain.play(&[(&term, &delegators[16])]).await;
    assert_eq!(
        outcome(rm, &post, "one-more-receipt").await,
        Outcome::Refused(LIMIT_REACHED.to_string())
    );
    assert_eq!(
        escrow(rm, &post, &delegators[16].pk, validator).await,
        big(0)
    );
    assert_eq!(delegated_total(rm, &post, validator).await, big(1_600));
    chain.replay().await;
}

#[tokio::test]
async fn a_capped_delegator_can_top_up() {
    let delegators: Vec<Party> = (0..16).map(|_| party()).collect();
    let funded: Vec<&Party> = delegators.iter().collect();
    let shard = shard(&funded, cap_setup()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    fill_the_cap(&mut chain, validator, &delegators).await;
    let term = delegate_one(validator, 50, "50n", "top-up");
    let post = chain.play(&[(&term, &delegators[0])]).await;
    assert_eq!(
        outcome(rm, &post, "top-up-receipt").await,
        Outcome::Admitted
    );
    assert_eq!(
        delegated(rm, &post, &delegators[0].pk, validator).await,
        big(150)
    );
    assert_eq!(
        escrow(rm, &post, &delegators[0].pk, validator).await,
        big(150)
    );
    chain.replay().await;
}

#[tokio::test]
async fn an_undelegated_account_leaves_the_delegation_map_and_the_validator_index() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "300n", "undelegated");
    let post = chain.play(&[(&term, &alice)]).await;
    assert!(absent(rm, &post, "getDelegations", &alice.pk).await);
    assert!(absent(rm, &post, "getValidatorDelegators", validator).await);
    assert!(absent(rm, &post, "getDelegatedTotals", validator).await);
    chain.replay().await;
}

#[tokio::test]
async fn a_freed_slot_can_be_reused() {
    let delegators: Vec<Party> = (0..17).map(|_| party()).collect();
    let funded: Vec<&Party> = delegators.iter().collect();
    let shard = shard(&funded, cap_setup()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    fill_the_cap(&mut chain, validator, &delegators[..16]).await;
    let term = undelegate_term(validator, "100n", "freed");
    chain.play(&[(&term, &delegators[0])]).await;
    let term = delegate_one(validator, 100, "100n", "reused");
    let post = chain.play(&[(&term, &delegators[16])]).await;
    assert_eq!(
        outcome(rm, &post, "reused-receipt").await,
        Outcome::Admitted
    );
    assert!(listed(rm, &post, &delegators[16].pk, validator).await);
    assert!(!listed(rm, &post, &delegators[0].pk, validator).await);
    chain.replay().await;
}

#[tokio::test]
async fn the_delegator_cap_derives_from_the_active_validator_count() {
    for (active, cap) in [(1u32, 16i64), (3, 48)] {
        let shard = shard(&[], Setup {
            active_validators: active,
            ..Setup::default()
        })
        .await;
        assert_eq!(
            pos_int(
                &shard.rm,
                &shard.genesis,
                "getMaximumDelegatorsPerValidator",
                "x"
            )
            .await,
            cap
        );
    }
}

#[tokio::test]
async fn a_completed_undelegation_is_paid_at_the_close_to_the_delegator_wallet() {
    let (alice, bob) = (party(), party());
    let shard = shard(&[&alice, &bob], Setup {
        epoch_length: 2,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "100n", "first");
    chain.play(&[(&term, &alice)]).await;
    let term = complete_term(validator, "completed");
    let before = wallet(rm, &chain.root, &alice.owner).await;
    let post = chain.play_at(4, &[(&term, &alice)]).await;
    assert_eq!(answers(rm, &post, "completed").await, admitted());
    assert_eq!(
        wallet(rm, &post, &alice.owner).await,
        before + big(100) - chain.charge()
    );
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(200));
    assert_eq!(pending(rm, &post, &alice.pk, validator).await, big(0));

    let term = undelegate_term(validator, "200n", "second");
    chain.play(&[(&term, &alice)]).await;
    let handed_over = r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`) in {
             rb!("delegatorHandle", *d, "alice-handle")
           }"#;
    chain.play(&[(handed_over, &alice)]).await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): a receipt takes
    // the kind of its first bind (dev's normalizer), so the peek is a receipt of its own and keeps
    // its datum. It was:
    //              for (@(_, PoS) <- posCh & @(true, handle) <<- @"alice-handle") {{
    let presented = format!(
        r#"new rl(`rho:registry:lookup`), posCh, out in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh; @(true, handle) <<- @"alice-handle") {{
               @PoS!("completeUndelegate", handle, "{}".hexToBytes(), *out) |
               for (@r <- out) {{ @"presented"!(r) }}
             }}
           }}"#,
        key_hex(validator)
    );
    let before = wallet(rm, &chain.root, &alice.owner).await;
    let post = chain.play_at(8, &[(&presented, &bob)]).await;
    assert_eq!(answers(rm, &post, "presented").await, admitted());
    assert!(chain.debit_of(&alice.owner) > big(0));
    assert_eq!(
        chain.debit_of(&alice.owner),
        chain.owner_draws_of(&alice.owner)
    );
    assert_eq!(
        wallet(rm, &post, &alice.owner).await,
        before + big(200) - chain.debit_of(&alice.owner)
    );
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(0));
    chain.replay().await;
}

#[tokio::test]
async fn completion_before_the_cooldown_is_refused() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        epoch_length: 10,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "100n", "undelegated");
    chain.play(&[(&term, &alice)]).await;
    let term = complete_term(validator, "early");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(
        answers(rm, &post, "early").await,
        refused("Undelegation cooldown not finished.")
    );
    assert_eq!(pending(rm, &post, &alice.pk, validator).await, big(100));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(300));
    chain.replay().await;
}

#[tokio::test]
async fn a_receipt_credits_once() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let twice = format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, deposited, first, second in {{
             rb!("delegate", (*d, "{v}".hexToBytes(), 300n), *deposited) |
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh & @(true, receipt) <- deposited) {{
               @"twice-receipt"!(receipt) |
               @PoS!("delegate", receipt, "{v}".hexToBytes(), 300n, *first) |
               @PoS!("delegate", receipt, "{v}".hexToBytes(), 300n, *second)
             }} |
             for (@r <- first) {{ @"twice"!(r) }} |
             for (@r <- second) {{ @"twice"!(r) }}
           }}"#,
        v = key_hex(validator)
    );
    let post = chain.play(&[(&twice, &alice)]).await;
    assert_eq!(answers(rm, &post, "twice").await, vec![
        (true, None),
        (true, None)
    ]);
    assert_eq!(outcome(rm, &post, "twice-receipt").await, Outcome::Admitted);
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(300));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(300));
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): a receipt takes
    // the kind of its first bind (dev's normalizer), so the peek is a receipt of its own and keeps
    // its datum. It was:
    //              for (@(_, PoS) <- posCh & @receipt <<- @"twice-receipt") {{
    let again = format!(
        r#"new rl(`rho:registry:lookup`), posCh, out in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh; @receipt <<- @"twice-receipt") {{
               @PoS!("delegate", receipt, "{}".hexToBytes(), 300n, *out) |
               for (@r <- out) {{ @"again"!(r) }}
             }}
           }}"#,
        key_hex(validator)
    );
    let post = chain.play(&[(&again, &alice)]).await;
    assert_eq!(answers(rm, &post, "again").await, admitted());
    assert_eq!(outcome(rm, &post, "twice-receipt").await, Outcome::Admitted);
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(300));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(300));
    chain.replay().await;
}

#[tokio::test]
async fn a_receipt_for_another_validator_is_refused_and_swept() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        validators: 2,
        ..Setup::default()
    })
    .await;
    let (first, second) = (&shard.validators[0].pk, &shard.validators[1].pk);
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let wrong = format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, deposited, registered in {{
             rb!("delegate", (*d, "{first}".hexToBytes(), 200n), *deposited) |
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh & @(true, receipt) <- deposited) {{
               @"wrong-receipt"!(receipt) |
               @PoS!("delegate", receipt, "{second}".hexToBytes(), 200n, *registered)
             }} |
             for (@r <- registered) {{ @"wrong"!(r) }}
           }}"#,
        first = key_hex(first),
        second = key_hex(second)
    );
    let before = wallet(rm, &chain.root, &alice.owner).await;
    let post = chain.play(&[(&wrong, &alice)]).await;
    assert_eq!(
        answers(rm, &post, "wrong").await,
        refused(ANOTHER_VALIDATOR)
    );
    assert_eq!(
        outcome(rm, &post, "wrong-receipt").await,
        Outcome::Refused(ANOTHER_VALIDATOR.to_string())
    );
    assert_eq!(escrow(rm, &post, &alice.pk, first).await, big(0));
    assert_eq!(escrow(rm, &post, &alice.pk, second).await, big(0));
    assert_eq!(
        wallet(rm, &post, &alice.owner).await,
        before - chain.charge()
    );
    chain.replay().await;
}

#[tokio::test]
async fn an_uncovered_registration_is_refused_and_the_excess_is_swept() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 100, "300n", "uncovered");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(answers(rm, &post, "uncovered").await, admitted());
    assert_eq!(
        outcome(rm, &post, "uncovered-receipt").await,
        Outcome::Refused(NOT_COVERED.to_string())
    );
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(0));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(0));
    chain.replay().await;
}

#[tokio::test]
async fn a_refused_registration_returns_the_deposit_at_the_close() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        maximum_bond: 1_100,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let before = wallet(rm, &chain.root, &alice.owner).await;
    let term = delegate_one(validator, 400, "400n", "returned");
    let post = chain.play(&[(&term, &alice)]).await;
    assert_eq!(
        outcome(rm, &post, "returned-receipt").await,
        Outcome::Refused(ABOVE_MAXIMUM.to_string())
    );
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(0));
    assert_eq!(
        wallet(rm, &post, &alice.owner).await,
        before - chain.charge()
    );
    chain.replay().await;
}

#[tokio::test]
async fn two_delegations_in_one_block_merge_one_and_conflict_the_other() {
    let (alice, bob) = (party(), party());
    let shard = shard(&[&alice, &bob], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let for_alice = delegate_one(validator, 300, "300n", "alice");
    let for_bob = delegate_one(validator, 200, "200n", "bob");
    let record = chain
        .play_unchecked(&[(&for_alice, &alice), (&for_bob, &bob)])
        .await;
    assert!(record.void_reason().is_none(), "{:?}", record.void_reason());
    let outcomes: Vec<EnvelopeOutcome> = record.executed().iter().map(|e| e.outcome).collect();
    assert_eq!(outcomes.len(), 2);
    assert_eq!(
        outcomes
            .iter()
            .filter(|o| **o == EnvelopeOutcome::Completed)
            .count(),
        1,
        "{outcomes:?}"
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|o| **o == EnvelopeOutcome::Conflicted)
            .count(),
        1,
        "{outcomes:?}"
    );
    let post = record.post_root().clone();
    let (kept, dropped, amount) = match outcomes[0] {
        EnvelopeOutcome::Completed => (&alice, &bob, 300),
        _ => (&bob, &alice, 200),
    };
    assert_eq!(delegated(rm, &post, &kept.pk, validator).await, big(amount));
    assert_eq!(delegated(rm, &post, &dropped.pk, validator).await, big(0));
    assert_eq!(escrow(rm, &post, &dropped.pk, validator).await, big(0));
    assert_eq!(delegated_total(rm, &post, validator).await, big(amount));
    chain.replay().await;
}

#[tokio::test]
async fn delegation_play_and_replay_agree() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        epoch_length: 2,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "100n", "undelegated");
    chain.play(&[(&term, &alice)]).await;
    let term = complete_term(validator, "completed");
    let paid = chain.play_at(4, &[(&term, &alice)]).await;
    assert_eq!(answers(rm, &paid, "completed").await, admitted());
    let slashed = slash(&shard, &paid, validator).await;
    assert_eq!(escrow(rm, &slashed, &alice.pk, validator).await, big(0));
    chain.rebase(slashed);
    chain.play(&[]).await;
    chain.replay().await;
}

#[tokio::test]
async fn the_ledger_indices_agree() {
    let (alice, bob) = (party(), party());
    let shard = shard(&[&alice, &bob], Setup {
        validators: 2,
        ..Setup::default()
    })
    .await;
    let (first, second) = (&shard.validators[0].pk, &shard.validators[1].pk);
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_term(&[(first, 300, "300n", "a1"), (second, 100, "100n", "a2")]);
    chain.play(&[(&term, &alice)]).await;
    let term = delegate_one(first, 200, "200n", "b1");
    chain.play(&[(&term, &bob)]).await;
    let term = undelegate_term(first, "300n", "a-out");
    let post = chain.play(&[(&term, &alice)]).await;
    let (a, b, v1, v2) = (
        key_hex(&alice.pk),
        key_hex(&bob.pk),
        key_hex(first),
        key_hex(second),
    );
    assert!(
        pos_check(
            rm,
            &post,
            "getDelegations",
            &format!(
                r#"x == {{"{a}".hexToBytes(): {{"{v2}".hexToBytes(): 100n}}, "{b}".hexToBytes(): {{"{v1}".hexToBytes(): 200n}}}}"#
            ),
        )
        .await
    );
    assert!(
        pos_check(
            rm,
            &post,
            "getValidatorDelegators",
            &format!(
                r#"x == {{"{v1}".hexToBytes(): {{"{b}".hexToBytes(): Nil}}, "{v2}".hexToBytes(): {{"{a}".hexToBytes(): Nil}}}}"#
            ),
        )
        .await
    );
    assert!(
        pos_check(
            rm,
            &post,
            "getDelegatedTotals",
            &format!(r#"x == {{"{v1}".hexToBytes(): 200n, "{v2}".hexToBytes(): 100n}}"#),
        )
        .await
    );
    assert_eq!(pending(rm, &post, &alice.pk, first).await, big(300));
    chain.replay().await;
}

#[tokio::test]
async fn an_empty_queue_close_costs_the_same_for_any_ledger_size() {
    let delegators: Vec<Party> = (0..5).map(|_| party()).collect();
    let funded: Vec<&Party> = delegators.iter().collect();
    let shard = shard(&funded, Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 100, "100n", "d0");
    chain.play(&[(&term, &delegators[0])]).await;
    chain.play(&[]).await;
    let small = chain.close_phlo();
    for (i, delegator) in delegators.iter().enumerate().skip(1) {
        let term = delegate_one(validator, 100, "100n", &format!("d{i}"));
        chain.play(&[(&term, delegator)]).await;
    }
    let post = chain.play(&[]).await;
    let large = chain.close_phlo();
    assert_eq!(delegated_total(&shard.rm, &post, validator).await, big(500));
    assert_eq!(
        small, large,
        "an empty-queue close costs the same for 1 and 5 delegations"
    );
    chain.replay().await;
}

#[tokio::test]
async fn an_erroring_continuation_on_any_name_given_to_a_delegation_entry_point_voids_no_block() {
    let bob = party();
    let shard = shard(&[&bob], Setup {
        validators: 2,
        epoch_length: 2,
        ..Setup::default()
    })
    .await;
    let (first, second) = (&shard.validators[0].pk, &shard.validators[1].pk);
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(first, 300, "300n", "bob-1");
    chain.play(&[(&term, &bob)]).await;
    let term = undelegate_term(first, "100n", "bob-2");
    chain.play(&[(&term, &bob)]).await;
    let trap = |name: &str, answer: &str| {
        format!(
            r#"for (@r <- {name}) {{ @"{answer}"!(r) | for (_ <- {name}) {{ @"e"!(1 + "a") }} }}"#
        )
    };
    let traps = [
        trap("outA", "bob-a"),
        trap("outB", "bob-b"),
        trap("outC", "bob-c"),
        trap("outD", "bob-d"),
        trap("outE", "bob-e"),
    ]
    .join(" | ");
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): a receipt takes
    // the kind of its first bind (dev's normalizer), so the peek is a receipt of its own and keeps
    // its datum. It was:
    //                   @(true, admitted) <- admitCh & @(true, refused) <- refuseCh &
    let term = format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`),
               posCh, handleCh, admitCh, refuseCh, outA, outB, outC, outD, outE in {{
             rb!("delegatorHandle", *d, *handleCh) |
             rb!("delegate", (*d, "{v1}".hexToBytes(), 200n), *admitCh) |
             rb!("delegate", (*d, "{v1}".hexToBytes(), 100n), *refuseCh) |
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh & @(true, handle) <- handleCh &
                  @(true, admitted) <- admitCh & @(true, refused) <- refuseCh;
                  @earlier <<- @"bob-1-receipt") {{
               @"bob-admit-receipt"!(admitted) |
               @"bob-refuse-receipt"!(refused) |
               @PoS!("delegate", admitted, "{v1}".hexToBytes(), 200n, *outA) |
               @PoS!("delegate", refused, "{v2}".hexToBytes(), 100n, *outB) |
               @PoS!("completeUndelegate", handle, "{v1}".hexToBytes(), *outC) |
               @PoS!("claimDelegatorRewards", handle, *outD) |
               @PoS!("getDelegationOutcome", earlier, *outE)
             }} |
             {traps}
           }}"#,
        v1 = key_hex(first),
        v2 = key_hex(second)
    );
    let post = chain.play_at(4, &[(&term, &bob)]).await;
    assert_eq!(answers(rm, &post, "bob-a").await, admitted());
    assert_eq!(
        answers(rm, &post, "bob-b").await,
        refused(ANOTHER_VALIDATOR)
    );
    assert_eq!(answers(rm, &post, "bob-c").await, admitted());
    assert_eq!(
        answers(rm, &post, "bob-d").await,
        refused("No delegator rewards available.")
    );
    assert_eq!(answers(rm, &post, "bob-e").await, admitted());
    assert_eq!(
        outcome(rm, &post, "bob-admit-receipt").await,
        Outcome::Admitted
    );
    assert_eq!(
        outcome(rm, &post, "bob-refuse-receipt").await,
        Outcome::Refused(ANOTHER_VALIDATOR.to_string())
    );
    assert_eq!(delegated(rm, &post, &bob.pk, first).await, big(400));
    assert_eq!(escrow(rm, &post, &bob.pk, first).await, big(400));
    assert!(data(rm, &post, "e").await.is_empty());
    let after = chain.play(&[]).await;
    assert!(data(rm, &after, "e").await.is_empty());
    assert_eq!(escrow(rm, &after, &bob.pk, first).await, big(400));
    chain.replay().await;
}

#[tokio::test]
async fn a_requeuing_continuation_on_any_name_given_to_a_delegation_entry_point_voids_no_block() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        epoch_length: 2,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice-1");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "100n", "alice-2");
    chain.play(&[(&term, &alice)]).await;
    let term = format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`),
               posCh, handleCh, deposited, outA, outA2, outC, outC2 in {{
             rb!("delegatorHandle", *d, *handleCh) |
             rb!("delegate", (*d, "{v}".hexToBytes(), 200n), *deposited) |
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh & @(true, handle) <- handleCh & @(true, receipt) <- deposited) {{
               @"requeued-receipt"!(receipt) |
               @PoS!("delegate", receipt, "{v}".hexToBytes(), 200n, *outA) |
               @PoS!("completeUndelegate", handle, "{v}".hexToBytes(), *outC) |
               for (@r <- outA) {{
                 @"alice-a"!(r) |
                 @PoS!("delegate", receipt, "{v}".hexToBytes(), 200n, *outA2)
               }} |
               for (@r <- outC) {{
                 @"alice-c"!(r) |
                 @PoS!("completeUndelegate", handle, "{v}".hexToBytes(), *outC2)
               }}
             }} |
             for (@r <- outA2) {{ @"alice-a2"!(r) }} |
             for (@r <- outC2) {{ @"alice-c2"!(r) }}
           }}"#,
        v = key_hex(validator)
    );
    let before = wallet(rm, &chain.root, &alice.owner).await;
    let post = chain.play_at(4, &[(&term, &alice)]).await;
    assert_eq!(answers(rm, &post, "alice-a").await, admitted());
    assert_eq!(answers(rm, &post, "alice-a2").await, admitted());
    assert_eq!(answers(rm, &post, "alice-c").await, admitted());
    assert_eq!(
        answers(rm, &post, "alice-c2").await,
        refused("No pending undelegation for validator.")
    );
    assert_eq!(
        outcome(rm, &post, "requeued-receipt").await,
        Outcome::Admitted
    );
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(400));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(400));
    assert_eq!(
        wallet(rm, &post, &alice.owner).await,
        before - big(200) + big(100) - chain.charge()
    );
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): a receipt takes
    // the kind of its first bind (dev's normalizer), so the peek is a receipt of its own and keeps
    // its datum. It was:
    //              for (@(_, PoS) <- posCh & @receipt <<- @"requeued-receipt") {{
    let again = format!(
        r#"new rl(`rho:registry:lookup`), posCh, out in {{
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh; @receipt <<- @"requeued-receipt") {{
               @PoS!("delegate", receipt, "{}".hexToBytes(), 200n, *out) |
               for (@r <- out) {{ @"alice-again"!(r) }}
             }}
           }}"#,
        key_hex(validator)
    );
    let post = chain.play(&[(&again, &alice)]).await;
    assert_eq!(answers(rm, &post, "alice-again").await, admitted());
    assert_eq!(
        outcome(rm, &post, "requeued-receipt").await,
        Outcome::Admitted
    );
    assert_eq!(delegated(rm, &post, &alice.pk, validator).await, big(400));
    assert_eq!(escrow(rm, &post, &alice.pk, validator).await, big(400));
    chain.replay().await;
}

#[tokio::test]
async fn a_registration_appended_by_code_that_the_close_fires_is_settled_by_the_next_close() {
    let bob = party();
    let shard = shard(&[&bob], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`),
               posCh, deposited, bonded, registered, handleCh, late in {{
             rb!("delegate", (*d, "{v}".hexToBytes(), 300n), *deposited) |
             rb!("bond", (*d, 1000n), *bonded) |
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh & @(true, receipt) <- deposited & @(true, bondReceipt) <- bonded) {{
               @"late-receipt"!(receipt) |
               @PoS!("bond", bondReceipt, 1000n, *registered, *handleCh) |
               for (_ <- handleCh) {{
                 @PoS!("delegate", receipt, "{v}".hexToBytes(), 300n, *late)
               }}
             }} |
             for (@r <- registered) {{ @"bob-bond"!(r) }} |
             for (@r <- late) {{ @"bob-late"!(r) }}
           }}"#,
        v = key_hex(validator)
    );
    let fired = chain.play(&[(&term, &bob)]).await;
    assert_eq!(answers(rm, &fired, "bob-bond").await, admitted());
    assert_eq!(self_bond(rm, &fired, &bob.pk).await, Some(big(1_000)));
    assert_eq!(answers(rm, &fired, "bob-late").await, admitted());
    let settled = chain.play(&[]).await;
    assert_eq!(
        outcome(rm, &settled, "late-receipt").await,
        Outcome::Admitted
    );
    assert_eq!(delegated(rm, &settled, &bob.pk, validator).await, big(300));
    assert_eq!(escrow(rm, &settled, &bob.pk, validator).await, big(300));
    chain.replay().await;
}

#[tokio::test]
async fn the_close_records_each_delegation_outcome() {
    let (alice, bob, carol) = (party(), party(), party());
    let shard = shard(&[&alice, &bob, &carol], Setup {
        validators: 2,
        ..Setup::default()
    })
    .await;
    let (first, second) = (&shard.validators[0].pk, &shard.validators[1].pk);
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(first, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let wrong = format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, deposited, registered in {{
             rb!("delegate", (*d, "{first}".hexToBytes(), 200n), *deposited) |
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, PoS) <- posCh & @(true, receipt) <- deposited) {{
               @"bob-receipt"!(receipt) |
               @PoS!("delegate", receipt, "{second}".hexToBytes(), 200n, *registered)
             }} |
             for (@r <- registered) {{ @"bob"!(r) }}
           }}"#,
        first = key_hex(first),
        second = key_hex(second)
    );
    chain.play(&[(&wrong, &bob)]).await;
    let unregistered = format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), deposited in {{
             rb!("delegate", (*d, "{}".hexToBytes(), 50n), *deposited) |
             for (@(true, receipt) <- deposited) {{ @"carol-receipt"!(receipt) }}
           }}"#,
        key_hex(first)
    );
    let post = chain.play(&[(&unregistered, &carol)]).await;
    assert_eq!(outcome(rm, &post, "alice-receipt").await, Outcome::Admitted);
    assert_eq!(
        outcome(rm, &post, "bob-receipt").await,
        Outcome::Refused(ANOTHER_VALIDATOR.to_string())
    );
    assert_eq!(
        outcome(rm, &post, "carol-receipt").await,
        Outcome::Unsettled
    );
    assert_eq!(escrow(rm, &post, &bob.pk, first).await, big(0));
    assert_eq!(escrow(rm, &post, &carol.pk, first).await, big(50));
    chain.replay().await;
}

#[tokio::test]
async fn a_payment_that_fails_in_two_consecutive_closes_leaves_both_closes_successful() {
    let (alice, elsewhere) = (party(), party());
    let shard = shard(&[&alice], Setup {
        epoch_length: 2,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let pair = delegation_owner(&alice.pk.bytes, &validator.bytes);
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = undelegate_term(validator, "300n", "undelegated");
    let undelegated = chain.play(&[(&term, &alice)]).await;
    let drained = move_native(rm, &undelegated, &pair, &elsewhere.owner, 300).await;
    chain.rebase(drained);
    let term = complete_term(validator, "completed");
    let before = wallet(rm, &chain.root, &alice.owner).await;
    let first_try = chain.play_at(4, &[(&term, &alice)]).await;
    let after_charge = before - chain.charge();
    assert_eq!(answers(rm, &first_try, "completed").await, admitted());
    assert_eq!(
        wallet(rm, &first_try, &alice.owner).await,
        after_charge.clone()
    );
    let second_try = chain.play(&[]).await;
    assert_eq!(
        wallet(rm, &second_try, &alice.owner).await,
        after_charge.clone()
    );
    assert_eq!(escrow(rm, &second_try, &alice.pk, validator).await, big(0));
    let restored = move_native(rm, &second_try, &elsewhere.owner, &pair, 300).await;
    chain.rebase(restored);
    let paid = chain.play(&[]).await;
    assert_eq!(
        wallet(rm, &paid, &alice.owner).await,
        after_charge.clone() + big(300)
    );
    assert_eq!(escrow(rm, &paid, &alice.pk, validator).await, big(0));
    let once = chain.play(&[]).await;
    assert_eq!(
        wallet(rm, &once, &alice.owner).await,
        after_charge + big(300)
    );
    chain.replay().await;
}

#[tokio::test]
async fn a_slash_of_a_validator_only_in_quarantine_does_not_add_it_back() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        validators: 2,
        epoch_length: 1,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0];
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(&validator.pk, 300, "300n", "alice");
    chain.play(&[(&term, &alice)]).await;
    let term = withdraw_term("withdrawn");
    let withdrawn = chain.play(&[(&term, validator)]).await;
    assert_eq!(answers(rm, &withdrawn, "withdrawn").await, admitted());
    assert_eq!(self_bond(rm, &withdrawn, &validator.pk).await, None);
    let compute = wallet(rm, &withdrawn, &compute_wallet_owner()).await;
    let slashed = slash(&shard, &withdrawn, &validator.pk).await;
    assert_eq!(
        wallet(rm, &slashed, &compute_wallet_owner()).await - compute,
        big(1_000 + 300)
    );
    assert!(absent(rm, &slashed, "getBonds", &validator.pk).await);
    assert!(absent(rm, &slashed, "getWithdrawers", &validator.pk).await);
    chain.rebase(slashed);
    let term = bond_term(800, "rebonded");
    let rebonded = chain.play(&[(&term, validator)]).await;
    assert_eq!(answers(rm, &rebonded, "rebonded").await, admitted());
    assert_eq!(
        self_bond(rm, &rebonded, &validator.pk).await,
        Some(big(800))
    );
    chain.replay().await;
}

#[tokio::test]
async fn a_slash_moves_only_the_stake_and_leaves_an_unadmitted_bond_deposit() {
    let shard = shard(&[], Setup::default()).await;
    let validator = &shard.validators[0];
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let deposit = r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), bonded in {
             rb!("bond", (*d, 500n), *bonded) |
             for (@(true, receipt) <- bonded) { @"unadmitted-receipt"!(receipt) }
           }"#;
    let post = chain.play(&[(deposit, validator)]).await;
    assert_eq!(bond_balance(rm, &post, &validator.pk).await, big(1_500));
    let compute = wallet(rm, &post, &compute_wallet_owner()).await;
    let slashed = slash(&shard, &post, &validator.pk).await;
    assert_eq!(
        wallet(rm, &slashed, &compute_wallet_owner()).await - compute,
        big(1_000)
    );
    assert_eq!(bond_balance(rm, &slashed, &validator.pk).await, big(500));
    assert_eq!(self_bond(rm, &slashed, &validator.pk).await, Some(big(0)));
    chain.replay().await;
}

#[tokio::test]
async fn get_withdrawers_answers_devs_shape_and_quarantined_stakes_reads_it() {
    let shard = shard(&[], Setup {
        validators: 2,
        epoch_length: 1,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0];
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = withdraw_term("withdrawn");
    chain.play(&[(&term, validator)]).await;
    let post = chain.play(&[]).await;
    assert!(
        pos_check(
            rm,
            &post,
            "getWithdrawers",
            &format!(
                r#"x == {{"{}".hexToBytes(): (1000n, 12)}}"#,
                key_hex(&validator.pk)
            ),
        )
        .await
    );
    let quarantined = rm
        .quarantined_stakes(&post)
        .await
        .expect("the quarantined stakes");
    assert_eq!(quarantined.len(), 1, "{quarantined:?}");
    assert_eq!(quarantined[0].validator, validator.pk.bytes);
    assert_eq!(quarantined[0].stake, TokenAmount::from(1_000u64));
    chain.replay().await;
}

#[tokio::test]
async fn get_rewards_answers_zero_for_each_bonded_key() {
    let shard = shard(&[], Setup {
        validators: 2,
        ..Setup::default()
    })
    .await;
    let (rm, root) = (&shard.rm, &shard.genesis);
    for validator in &shard.validators {
        assert_eq!(
            pos_big(
                rm,
                root,
                "getRewards",
                &format!(
                    r#"x.getOrElse("{}".hexToBytes(), -1n)"#,
                    key_hex(&validator.pk)
                ),
            )
            .await,
            big(0)
        );
    }
    assert!(pos_check(rm, root, "getRewards", "x.size() == 2").await);
}

#[tokio::test]
async fn compute_bonds_reads_effective_bonds_strictly_on_protocol_6() {
    let alice = party();
    let shard = shard(&[&alice], Setup::default()).await;
    let validator = &shard.validators[0].pk;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = delegate_one(validator, 300, "300n", "alice");
    let post = chain.play(&[(&term, &alice)]).await;
    let bonds = rm.compute_bonds(&post).await.expect("the bonds");
    assert_eq!(
        stake_of(&bonds, validator),
        Some(TokenAmount::from(1_300u64))
    );
    let mut ops = RuntimeOps::new(rm.spawn_runtime().await.expect("a runtime of the shard"));
    let effective_bonds = ops
        .compute_bonds(&post, true)
        .await
        .expect("the effective bonds");
    assert_eq!(
        stake_of(&effective_bonds, validator),
        Some(TokenAmount::from(1_300u64))
    );
    let self_bonds = ops
        .compute_bonds(&post, false)
        .await
        .expect("the self bonds");
    assert_eq!(
        stake_of(&self_bonds, validator),
        Some(TokenAmount::from(1_000u64))
    );
    chain.replay().await;
}

#[tokio::test]
async fn a_delegation_to_a_withdrawing_validator_in_the_same_block_is_refused() {
    let alice = party();
    let shard = shard(&[&alice], Setup {
        validators: 2,
        ..Setup::default()
    })
    .await;
    let validator = &shard.validators[0];
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let withdraw = withdraw_term("withdrawn");
    let delegate = delegate_one(&validator.pk, 300, "300n", "late");
    let post = chain
        .play(&[(&withdraw, validator), (&delegate, &alice)])
        .await;
    assert_eq!(answers(rm, &post, "withdrawn").await, admitted());
    assert_eq!(answers(rm, &post, "late").await, admitted());
    assert_eq!(
        outcome(rm, &post, "late-receipt").await,
        Outcome::Refused(PENDING_WITHDRAWAL.to_string())
    );
    assert_eq!(escrow(rm, &post, &alice.pk, &validator.pk).await, big(0));
    assert_eq!(delegated(rm, &post, &alice.pk, &validator.pk).await, big(0));
    chain.replay().await;
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): a native bond deposit
// and a PoSV6 registration with the amount literal `amount`, for the bond checks of PoSTest.rho.
fn bond_registration_term(deposit: u64, amount: &str, answer: &str) -> String {
    format!(
        r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`), posCh, bonded, registered, handleCh in {{
             rb!("bond", (*d, {deposit}), *bonded) |
             for (@reply <- bonded) {{
               match reply {{
                 (true, receipt) => {{
                   rl!(`rho:system:pos`, *posCh) |
                   for (@(_, PoS) <- posCh) {{ @PoS!("bond", receipt, {amount}, *registered, *handleCh) }}
                 }}
                 (false, why) => {{ @"{answer}-deposit"!(why) }}
               }}
             }} |
             for (@r <- registered) {{ @"{answer}"!(r) }}
           }}"#
    )
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): ported from the
// PoSTest.rho tests "bonding fails if bond is not positive", "bonding fails if bond is too small",
// "bonding fails if bond is too large" and "bonding fails if deposit fails". RhoSpec cannot move
// REV for a test deployer id on protocol 6, so the checks run on the v6 block executor.
#[tokio::test]
async fn a_bond_outside_the_genesis_limits_or_without_a_deposit_is_refused() {
    let (alice, bob, carol, dave) = (party(), party(), party(), party());
    let shard = shard(&[&alice, &bob, &carol, &dave], Setup {
        minimum_bond: 100,
        maximum_bond: 10_000,
        ..Setup::default()
    })
    .await;
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    for (who, deposit, amount, answer, why) in [
        (&alice, 1_000, "0n", "zero", "Bond amount must be positive."),
        (&bob, 1_000, "50n", "small", "Bond is less than minimum!"),
        (
            &carol,
            20_000,
            "20000n",
            "large",
            "Bond is greater than maximum!",
        ),
    ] {
        let term = bond_registration_term(deposit, amount, answer);
        let post = chain.play(&[(&term, who)]).await;
        assert_eq!(answers(rm, &post, answer).await, refused(why), "{answer}");
        assert_eq!(self_bond(rm, &post, &who.pk).await, None, "{answer}");
    }
    let term = bond_registration_term(FUNDS * 2, "1000n", "unfunded");
    let post = chain.play(&[(&term, &dave)]).await;
    let refusals = data(rm, &post, "unfunded-deposit").await;
    assert_eq!(refusals.len(), 1, "the native bond refuses the deposit");
    assert!(RhoString::unapply(&refusals[0]).is_some());
    assert!(data(rm, &post, "unfunded").await.is_empty());
    assert_eq!(self_bond(rm, &post, &dave.pk).await, None);
    chain.replay().await;
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): ported from the
// PoSTest.rho test "commited random matches its image". On protocol 6 the validator presents its
// bond handle, which only its own seal takes, so the test runs on the v6 block executor.
#[tokio::test]
async fn the_random_commit_and_reveal_follow_devs_rules() {
    let shard = shard(&[], Setup::default()).await;
    let validator = &shard.validators[0];
    let rm = &shard.rm;
    let mut chain = Chain::new(&shard);
    let term = r#"new rb(`rho:rev:bond`), d(`rho:system:deployerId`), rl(`rho:registry:lookup`),
               keccak(`rho:crypto:keccak256Hash`), posCh, handleCh, h00, hFF, r0, r1, r2, r3, r4 in {
             rb!("handle", *d, *handleCh) |
             keccak!("00".hexToBytes(), *h00) |
             keccak!("FF".hexToBytes(), *hFF) |
             rl!(`rho:system:pos`, *posCh) |
             for (@(true, handle) <- handleCh & @(_, PoS) <- posCh & @hash00 <- h00 & @hashFF <- hFF) {
               @PoS!("revealRandom", handle, "FF".hexToBytes(), *r0) |
               for (@a0 <- r0) {
                 @"random-0"!(a0 == (false, "Previously committed random image not found")) |
                 @PoS!("commitRandomImage", handle, hash00, *r1) |
                 for (@a1 <- r1) {
                   @"random-1"!(a1 == true) |
                   @PoS!("commitRandomImage", handle, hashFF, *r2) |
                   for (@a2 <- r2) {
                     @"random-2"!(a2 == (false, "Image already committed")) |
                     @PoS!("revealRandom", handle, "FF".hexToBytes(), *r3) |
                     for (@a3 <- r3) {
                       @"random-3"!(a3 == (false, "Previously committed image doesn't match the random number")) |
                       @PoS!("revealRandom", handle, "00".hexToBytes(), *r4) |
                       for (@a4 <- r4) { @"random-4"!(a4 == true) }
                     }
                   }
                 }
               }
             }
           }"#;
    let post = chain.play(&[(term, validator)]).await;
    for step in 0..5 {
        let answer = data(rm, &post, &format!("random-{step}")).await;
        assert_eq!(answer.len(), 1, "step {step} answers once");
        assert_eq!(RhoBoolean::unapply(&answer[0]), Some(true), "step {step}");
    }
    chain.replay().await;
}
