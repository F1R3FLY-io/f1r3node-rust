use std::sync::Arc;

use casper::rust::util::construct_deploy;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};

use super::support::{block_hash, dag_with_parents, index_block, merge_blocks};
use crate::util::genesis_builder::GenesisContext;
use crate::util::rholang::resources::with_runtime_manager;

#[derive(Clone, Default)]
struct Captured(Arc<parking_lot::Mutex<Vec<u8>>>);

impl std::io::Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
}

fn field<'a>(line: &'a str, name: &str) -> &'a str {
    let start = line
        .find(&format!(" {name}="))
        .unwrap_or_else(|| panic!("no {name} in {line}"))
        + name.len()
        + 2;
    line[start..].split(' ').next().unwrap()
}

fn deploy(source: String, sec: &PrivateKey) -> Signed<DeployData> {
    construct_deploy::source_deploy_now_full(
        source,
        Some(5_000_000),
        None,
        Some(sec.clone()),
        None,
        None,
    )
    .unwrap()
}

fn samples<T>(run: impl FnOnce() -> T) -> (T, Vec<String>) {
    let logs = Captured::default();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .with_writer({
            let logs = logs.clone();
            move || logs.clone()
        })
        .finish();
    let result = tracing::subscriber::with_default(subscriber, run);
    let lines = String::from_utf8(logs.0.lock().clone())
        .unwrap()
        .lines()
        .filter(|line| line.contains("merge sample"))
        .map(str::to_string)
        .collect();
    (result, lines)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_merge_writes_one_sample_with_the_user_deploys_it_resolves() {
    with_runtime_manager(
        |rm, ctx: GenesisContext, genesis_block: BlockMessage| async move {
            let genesis_state = genesis_block.body.state.post_state_hash.clone();
            let root = BlockHash::from(genesis_block.block_hash.to_vec());
            let vault = |i: usize| ctx.genesis_vaults[i % ctx.genesis_vaults.len()].0.clone();
            let validator = |i: usize| {
                ctx.validator_key_pairs[i % ctx.validator_key_pairs.len()]
                    .1
                    .clone()
            };
            let send = |i: usize| deploy(format!(r#"@"merge-sample-{i}"!({i})"#), &vault(i));

            let a = index_block(
                &rm,
                &genesis_state,
                vec![send(1), send(2)],
                &validator(1),
                block_hash(0xA1),
                1,
            )
            .await;
            let b = index_block(
                &rm,
                &genesis_state,
                vec![send(3), send(4), send(5)],
                &validator(2),
                block_hash(0xB1),
                1,
            )
            .await;
            let dag = dag_with_parents(&root, &[(&a, root.clone()), (&b, root.clone())]);

            let (merged, lines) =
                samples(|| merge_blocks(&rm, &dag, &root, &genesis_state, &[&a, &b], None));
            assert!(merged.rejected.is_empty());
            assert_eq!(lines.len(), 1, "{lines:?}");
            let line = &lines[0];
            assert_eq!(field(line, "n"), "5");
            assert_eq!(field(line, "scope_anchor"), hex::encode(&root));
            assert_eq!(field(line, "scope_blocks"), "2");
            for stage in [
                "branches_seconds",
                "conflicts_map_seconds",
                "rejection_options_seconds",
            ] {
                assert!(field(line, stage).parse::<f64>().unwrap() >= 0.0, "{line}");
            }
        },
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn each_resolver_pass_of_a_retried_merge_writes_its_own_sample() {
    use std::collections::HashMap;

    use super::number_cell_creator_spec::{
        deploy as map_deploy, init_map, insert, keys_through_one_node, CONFLICT,
    };
    use super::support::IndexedBlock;

    with_runtime_manager(
        |rm, ctx: GenesisContext, genesis_block: BlockMessage| async move {
            let genesis_state = genesis_block.body.state.post_state_hash.clone();
            let root = BlockHash::from(genesis_block.block_hash.to_vec());
            let vault = |i: usize| ctx.genesis_vaults[i % ctx.genesis_vaults.len()].0.clone();
            let validator = |i: usize| {
                ctx.validator_key_pairs[i % ctx.validator_key_pairs.len()]
                    .1
                    .clone()
            };
            let (k1, k2, _) = keys_through_one_node();

            let p = index_block(
                &rm,
                &genesis_state,
                vec![map_deploy(init_map(), &vault(0))],
                &validator(0),
                block_hash(0xA0),
                1,
            )
            .await;
            let d = map_deploy(insert(&k1, true), &vault(1));
            let c = map_deploy(format!(r#"for (_ <- @"{CONFLICT}") {{ Nil }}"#), &vault(2));
            let e = map_deploy(insert(&k2, false), &vault(3));
            let (d_sig, c_sig, e_sig) = (d.sig.clone(), c.sig.clone(), e.sig.clone());
            let a = index_block(
                &rm,
                &p.post_state,
                vec![d],
                &validator(1),
                block_hash(0xA1),
                2,
            )
            .await;
            let c_block = index_block(
                &rm,
                &p.post_state,
                vec![c],
                &validator(2),
                block_hash(0xC1),
                2,
            )
            .await;
            let b = index_block(
                &rm,
                &a.post_state,
                vec![e],
                &validator(3),
                block_hash(0xB1),
                3,
            )
            .await;

            let dag_x = dag_with_parents(&root, &[
                (&p, root.clone()),
                (&a, p.hash.clone()),
                (&c_block, p.hash.clone()),
            ]);
            let x_merge = merge_blocks(
                &rm,
                &dag_x,
                &p.hash,
                &p.post_state,
                &[&a, &c_block],
                Some(c_sig),
            );
            assert!(x_merge.rejected.contains(&d_sig));
            let x = IndexedBlock {
                hash: block_hash(0xD0),
                number: 3,
                post_state: x_merge.state,
                chains: vec![],
                seeds: HashMap::new(),
            };
            let dag_y = dag_with_parents(&root, &[
                (&p, root.clone()),
                (&a, p.hash.clone()),
                (&c_block, p.hash.clone()),
                (&x, c_block.hash.clone()),
                (&b, a.hash.clone()),
            ]);

            let (y_merge, lines) =
                samples(|| merge_blocks(&rm, &dag_y, &x.hash, &x.post_state, &[&b], None));
            assert!(y_merge.rejected.contains(&e_sig));
            let counts: Vec<&str> = lines.iter().map(|line| field(line, "n")).collect();
            assert_eq!(counts, vec!["1", "0"], "{lines:?}");
            for line in &lines {
                assert_eq!(field(line, "scope_anchor"), hex::encode(&x.hash));
                assert_eq!(field(line, "scope_blocks"), "1");
            }
        },
    )
    .await
    .unwrap();
}
