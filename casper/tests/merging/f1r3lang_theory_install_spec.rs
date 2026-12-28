use std::collections::HashMap;

use casper::rust::merging::block_index;
use casper::rust::merging::deploy_chain_index::DeployChainIndex;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, DeployData, ProcessedDeploy, ProcessedSystemDeploy,
};
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::rev_stack::{CellStore, HotStoreCells};
use rholang::rust::interpreter::f1r3lang_ddl::theory_install_outcome;
use rholang::rust::interpreter::f1r3lang_theory_store::{
    lookup_theory, theory_claim_channel, theory_name_channel, theory_value_channel, StoredTheory,
};
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider;
use rspace_plus_plus::rspace::merger::merging_logic;

use super::support::{block_hash, dag_with_parents, merge_blocks, IndexedBlock};
use crate::util::genesis_builder::GenesisContext;
use crate::util::rholang::resources::with_runtime_manager;

fn theory(name: &str, unit_laws: bool) -> String {
    let laws = if unit_laws {
        "(Mult x (One)) == x;\n    (Mult (One) x) == x;"
    } else {
        ""
    };
    format!(
        r#"
Theory {name}() {{
  Types {{ Elem; }}
  Exports {{ Elem; }}
  Terms {{
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem;
  }}
  Equations {{
    (Mult (Mult x y) z) == (Mult x (Mult y z));
    {laws}
  }}
}}
"#
    )
}

fn elaborated(name: &str, source: &str) -> StoredTheory {
    theory_install_outcome(name, source.as_bytes()).expect("the theory elaborates")
}

fn install(name: &str, source: &str, sec: &PrivateKey) -> Signed<DeployData> {
    install_with_limit(name, source, sec, 5_000_000)
}

fn install_with_limit(
    name: &str,
    source: &str,
    sec: &PrivateKey,
    phlo_limit: i64,
) -> Signed<DeployData> {
    let term = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
           }}"#,
        hex::encode(source.as_bytes())
    );
    construct_deploy::source_deploy_now_full(
        term,
        Some(phlo_limit),
        None,
        Some(sec.clone()),
        None,
        None,
    )
    .unwrap()
}

struct Block {
    indexed: IndexedBlock,
    pre_state: Bytes,
    block_data: BlockData,
    processed: Vec<ProcessedDeploy>,
    processed_system: Vec<ProcessedSystemDeploy>,
}

impl Block {
    fn chain(&self) -> &DeployChainIndex {
        assert_eq!(self.indexed.chains.len(), 1, "one deploy gives one chain");
        &self.indexed.chains[0]
    }

    fn sig(&self) -> Bytes { self.processed[0].deploy.sig.clone() }
}

async fn block(
    rm: &RuntimeManager,
    pre_state: &Bytes,
    deploy: Signed<DeployData>,
    creator: &PublicKey,
    hash: BlockHash,
    may_fail: bool,
) -> Block {
    let seeds: HashMap<Bytes, Vec<u8>> = HashMap::from([(
        deploy.sig.clone(),
        models::rust::deploy_seed::deploy_name_seed(&deploy),
    )]);
    let block_data = BlockData {
        time_stamp: deploy.data.time_stamp,
        seq_num: 1,
        block_number: 1,
        sender: creator.clone(),
    };
    let (post_state, processed, processed_system) = rm
        .compute_state(
            pre_state,
            vec![deploy],
            vec![],
            block_data.clone(),
            Some(HashMap::new()),
        )
        .await
        .unwrap();
    assert!(
        may_fail || processed.iter().all(|d| !d.is_failed),
        "the install deploy fails: {:?}",
        processed
            .iter()
            .map(|d| (d.cost.cost, d.system_deploy_error.clone()))
            .collect::<Vec<_>>()
    );
    let mergeable_channels = rm
        .load_mergeable_channels(&post_state, creator.bytes.clone(), 1)
        .unwrap();
    let chains = block_index::new(
        &hash,
        1,
        &processed,
        &processed_system,
        &Blake2b256Hash::from_bytes_prost(pre_state),
        &Blake2b256Hash::from_bytes_prost(&post_state),
        &rm.get_history_repo(),
        &mergeable_channels,
    )
    .unwrap()
    .deploy_chains;
    Block {
        indexed: IndexedBlock {
            hash,
            number: 1,
            post_state,
            chains,
            seeds,
        },
        pre_state: pre_state.clone(),
        block_data,
        processed,
        processed_system,
    }
}

async fn cells(rm: &RuntimeManager, state: &Bytes) -> HotStoreCells {
    let runtime = rm.spawn_runtime(state).await.expect("the state is held");
    HotStoreCells(
        runtime
            .reducer
            .space
            .hot_store()
            .expect("the space has a hot store"),
    )
}

async fn stored(rm: &RuntimeManager, state: &Bytes, name: &str) -> Option<StoredTheory> {
    lookup_theory(&cells(rm, state).await, name).expect("the store is well formed")
}

async fn data_count(rm: &RuntimeManager, state: &Bytes, channel: &models::rhoapi::Par) -> usize {
    cells(rm, state).await.get_data(channel).len()
}

async fn replays(rm: &RuntimeManager, block: &Block) -> bool {
    let replayed = rm
        .replay_compute_state(
            &block.pre_state,
            block.processed.clone(),
            block.processed_system.clone(),
            &block.block_data,
            Some(HashMap::new()),
            false,
        )
        .await
        .expect("the block replays");
    replayed == block.indexed.post_state
}

struct Fixture {
    rm: RuntimeManager,
    genesis_state: Bytes,
    root: BlockHash,
    vaults: Vec<PrivateKey>,
    validators: Vec<PublicKey>,
}

impl Fixture {
    fn new(rm: RuntimeManager, ctx: GenesisContext, genesis_block: BlockMessage) -> Self {
        Fixture {
            rm,
            genesis_state: genesis_block.body.state.post_state_hash.clone(),
            root: BlockHash::from(genesis_block.block_hash.to_vec()),
            vaults: ctx.genesis_vaults.iter().map(|v| v.0.clone()).collect(),
            validators: ctx
                .validator_key_pairs
                .iter()
                .map(|v| v.1.clone())
                .collect(),
        }
    }

    async fn sibling(&self, index: usize, name: &str, source: &str) -> Block {
        block(
            &self.rm,
            &self.genesis_state,
            install(name, source, &self.vaults[index % self.vaults.len()]),
            &self.validators[index % self.validators.len()],
            block_hash(0xA0 + index as u8),
            false,
        )
        .await
    }

    fn merge(&self, a: &Block, b: &Block) -> super::support::Merged {
        let dag = dag_with_parents(&self.root, &[
            (&a.indexed, self.root.clone()),
            (&b.indexed, self.root.clone()),
        ]);
        merge_blocks(
            &self.rm,
            &dag,
            &self.root,
            &self.genesis_state,
            &[&a.indexed, &b.indexed],
            None,
        )
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parallel_installs_of_one_name_with_different_theories_merge_to_one_binding() {
    with_runtime_manager(
        |rm, ctx: GenesisContext, genesis_block: BlockMessage| async move {
            let fixture = Fixture::new(rm, ctx, genesis_block);
            let (with_laws, without_laws) = (theory("Monoid", true), theory("Monoid", false));
            let a = fixture.sibling(1, "Monoid", &with_laws).await;
            let b = fixture.sibling(2, "Monoid", &without_laws).await;
            let rm = &fixture.rm;
            assert_eq!(
                stored(rm, &a.indexed.post_state, "Monoid").await,
                Some(elaborated("Monoid", &with_laws))
            );
            assert_eq!(
                stored(rm, &b.indexed.post_state, "Monoid").await,
                Some(elaborated("Monoid", &without_laws))
            );

            let merged = fixture.merge(&a, &b);

            assert_eq!(merged.rejected.len(), 1, "the merge rejects one install");
            assert_eq!(merged.applied.len(), 1);
            let (survivor, survivor_source, loser_source) = if merged.rejected.contains(&b.sig()) {
                (&a, &with_laws, &without_laws)
            } else {
                (&b, &without_laws, &with_laws)
            };
            assert!(merged.applied.contains(&survivor.sig()));
            assert_eq!(
                data_count(rm, &merged.state, &theory_name_channel("Monoid")).await,
                1
            );
            let kept = elaborated("Monoid", survivor_source);
            let dropped = elaborated("Monoid", loser_source);
            assert_eq!(
                stored(rm, &merged.state, "Monoid").await,
                Some(kept.clone())
            );
            assert_eq!(
                data_count(rm, &merged.state, &theory_value_channel(&kept.hash)).await,
                1
            );
            assert_eq!(
                data_count(rm, &merged.state, &theory_value_channel(&dropped.hash)).await,
                0
            );
            assert_eq!(
                data_count(rm, &merged.state, &theory_claim_channel("Monoid")).await,
                0
            );
        },
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parallel_installs_of_different_names_both_survive() {
    with_runtime_manager(
        |rm, ctx: GenesisContext, genesis_block: BlockMessage| async move {
            let fixture = Fixture::new(rm, ctx, genesis_block);
            let (left, right) = (theory("Left", true), theory("Right", true));
            let a = fixture.sibling(1, "Left", &left).await;
            let b = fixture.sibling(2, "Right", &right).await;
            let rm = &fixture.rm;
            assert_eq!(
                merging_logic::conflict_reason(
                    &a.chain().event_log_index,
                    &b.chain().event_log_index
                ),
                None
            );

            let merged = fixture.merge(&a, &b);

            assert!(
                merged.rejected.is_empty(),
                "nothing is rejected: {:?}",
                merged.rejected
            );
            assert_eq!(merged.applied.len(), 2);
            assert_eq!(
                stored(rm, &merged.state, "Left").await,
                Some(elaborated("Left", &left))
            );
            assert_eq!(
                stored(rm, &merged.state, "Right").await,
                Some(elaborated("Right", &right))
            );
            for name in ["Left", "Right"] {
                assert_eq!(
                    data_count(rm, &merged.state, &theory_name_channel(name)).await,
                    1
                );
            }
        },
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn identical_claims_in_sibling_blocks_are_a_rule_one_conflict_and_each_block_replays() {
    with_runtime_manager(
        |rm, ctx: GenesisContext, genesis_block: BlockMessage| async move {
            let fixture = Fixture::new(rm, ctx, genesis_block);
            let source = theory("Monoid", true);
            let a = fixture.sibling(1, "Monoid", &source).await;
            let b = fixture.sibling(2, "Monoid", &source).await;
            let rm = &fixture.rm;
            let (index_a, index_b) = (&a.chain().event_log_index, &b.chain().event_log_index);
            let claim_hash = stable_hash_provider::hash(&theory_claim_channel("Monoid"));

            let shared_consumes: Vec<_> = index_a
                .consumes_produced
                .0
                .intersection(&index_b.consumes_produced.0)
                .filter(|consume| !consume.persistent)
                .filter(|consume| {
                    !(index_a.consumes_mergeable.0.contains(*consume)
                        && index_b.consumes_mergeable.0.contains(*consume))
                })
                .collect();
            let shared_produces: Vec<_> = index_a
                .produces_consumed
                .0
                .intersection(&index_b.produces_consumed.0)
                .filter(|produce| !produce.persistent)
                .filter(|produce| {
                    !(index_a.produces_mergeable.0.contains(*produce)
                        && index_b.produces_mergeable.0.contains(*produce))
                })
                .collect();
            assert_eq!(
                shared_consumes.len(),
                1,
                "the claim consume is the one linear consume that both blocks fired"
            );
            assert_eq!(
                shared_produces.len(),
                1,
                "the claim token is the one linear produce that both blocks consumed"
            );
            assert_eq!(shared_consumes[0].channel_hashes, vec![claim_hash.clone()]);
            assert_eq!(shared_produces[0].channel_hash, claim_hash);
            for index in [index_a, index_b] {
                assert_eq!(
                    index
                        .consumes_produced
                        .0
                        .iter()
                        .filter(|c| c.channel_hashes == vec![claim_hash.clone()])
                        .count(),
                    1,
                    "one block holds one claim for the name"
                );
                assert!(index.produces_touching_base_joins.0.is_empty());
            }
            let reason =
                merging_logic::conflict_reason(index_a, index_b).expect("the blocks conflict");
            assert_eq!(
                reason,
                "racesForSameIOEvent: consumeRaces=1, produceRaces=1"
            );
            let channels = merging_logic::conflicts(index_a, index_b);
            assert_eq!(channels.0.len(), 1);
            assert!(
                channels.0.contains(&claim_hash),
                "the conflict is on the claim channel only"
            );
            assert!(
                !merging_logic::depends(index_a, index_b)
                    && !merging_logic::depends(index_b, index_a)
            );

            assert!(replays(rm, &a).await, "block a replays to its post state");
            assert!(replays(rm, &b).await, "block b replays to its post state");

            let merged = fixture.merge(&a, &b);
            assert_eq!(merged.rejected.len(), 1);
            let kept = elaborated("Monoid", &source);
            assert_eq!(
                stored(rm, &merged.state, "Monoid").await,
                Some(kept.clone())
            );
            assert_eq!(
                data_count(rm, &merged.state, &theory_name_channel("Monoid")).await,
                1
            );
            assert_eq!(
                data_count(rm, &merged.state, &theory_value_channel(&kept.hash)).await,
                1
            );
            let survivor = if merged.rejected.contains(&a.sig()) {
                &b
            } else {
                &a
            };
            assert!(
                replays(rm, survivor).await,
                "the surviving block still replays after the merge"
            );
        },
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_install_that_runs_out_of_phlo_fails_as_a_deploy_and_replays() {
    with_runtime_manager(
        |rm, ctx: GenesisContext, genesis_block: BlockMessage| async move {
            let fixture = Fixture::new(rm, ctx, genesis_block);
            let source = theory("Monoid", true);
            let rm = &fixture.rm;
            let paid = fixture.sibling(1, "Monoid", &source).await;
            let full_cost = paid.processed[0].cost.cost as i64;
            assert!(replays(rm, &paid).await);

            for (index, shortfall) in [(2usize, 1i64), (3, 1000)] {
                let limit = full_cost - shortfall;
                let short = block(
                    rm,
                    &fixture.genesis_state,
                    install_with_limit(
                        "Monoid",
                        &source,
                        &fixture.vaults[index % fixture.vaults.len()],
                        limit,
                    ),
                    &fixture.validators[index % fixture.validators.len()],
                    block_hash(0xC0 + index as u8),
                    true,
                )
                .await;
                let deploy = &short.processed[0];
                assert!(
                    deploy.is_failed,
                    "a deploy {shortfall} short of the install's cost fails"
                );
                assert_eq!(
                    deploy.cost.cost as i64, limit,
                    "an out-of-phlo deploy is charged its limit"
                );
                assert_eq!(stored(rm, &short.indexed.post_state, "Monoid").await, None);
                assert_eq!(
                    data_count(
                        rm,
                        &short.indexed.post_state,
                        &theory_claim_channel("Monoid")
                    )
                    .await,
                    0
                );
                assert!(
                    replays(rm, &short).await,
                    "the failed deploy replays to the same state and cost"
                );
            }
            println!("install deploy cost in the casper harness: {full_cost}");
        },
    )
    .await
    .unwrap();
}
