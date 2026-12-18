use std::collections::BTreeSet;
use std::error::Error;
use std::marker::PhantomData;
use std::sync::{Arc, Barrier, Mutex};
use std::time::Instant;

use metrics_util::debugging::{DebugValue, DebuggingRecorder};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::checkpoint_writer::KvCheckpointWriter;
use rspace_plus_plus::rspace::history::cold_gc::NoopColdGc;
use rspace_plus_plus::rspace::history::cold_store_codec::ColdStoreCodec;
use rspace_plus_plus::rspace::history::history::HistoryInstances;
use rspace_plus_plus::rspace::history::history_repository::{
    HistoryRepository, HistoryRepositoryInstances,
};
use rspace_plus_plus::rspace::history::history_repository_impl::HistoryRepositoryImpl;
use rspace_plus_plus::rspace::history::instances::radix_history::RadixHistory;
use rspace_plus_plus::rspace::history::prune_guard::PruneGuard;
use rspace_plus_plus::rspace::history::root_repository::RootRepository;
use rspace_plus_plus::rspace::history::roots_store::RootsStoreInstances;
use rspace_plus_plus::rspace::hot_store::HotStoreInstances;
use rspace_plus_plus::rspace::logging::BasicLogger;
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::replay_rspace::ReplayRSpace;
use rspace_plus_plus::rspace::rspace::{RSpace, RSpaceStore};
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::state::instances::rspace_exporter_store::RSpaceExporterStore;
use rspace_plus_plus::rspace::state::instances::rspace_importer_store::RSpaceImporterStore;
use serde_json::{Value, json};
use shared::rust::store::key_value_store::KeyValueStore;
use shared::rust::store::lmdb_key_value_store::LmdbKeyValueStore;
use shared::rust::store::memory_key_value_store::MemoryEnvironment;

type Result<T> = std::result::Result<T, Box<dyn Error + Send + Sync>>;
type Repository = Box<dyn HistoryRepository<String, String, String, String> + Send + Sync>;
const LEAVES: usize = 8;
const ITERATIONS: usize = 16;
const BODY_BYTES: usize = 64 * 1024;

fn failure(error: impl std::fmt::Debug) -> Box<dyn Error + Send + Sync> {
    format!("{error:?}").into()
}

fn stores(path: Option<&std::path::Path>) -> Result<RSpaceStore> {
    if let Some(path) = path {
        let env = Arc::new(unsafe {
            heed::EnvOpenOptions::new()
                .map_size(128 * 1024 * 1024)
                .max_dbs(3)
                .open(path)?
        });
        let mut txn = env.write_txn()?;
        let history = env.create_database(&mut txn, Some("history"))?;
        let roots = env.create_database(&mut txn, Some("roots"))?;
        let cold = env.create_database(&mut txn, Some("cold"))?;
        txn.commit()?;
        Ok(RSpaceStore {
            history: Arc::new(LmdbKeyValueStore::new(env.clone(), history)),
            roots: Arc::new(LmdbKeyValueStore::new(env.clone(), roots)),
            cold: Arc::new(LmdbKeyValueStore::new(env, cold)),
        })
    } else {
        let env = Arc::new(MemoryEnvironment::new());
        Ok(RSpaceStore {
            history: Arc::new(env.create_store()),
            roots: Arc::new(env.create_store()),
            cold: Arc::new(env.create_store()),
        })
    }
}

fn repository(stores: RSpaceStore, mode: usize) -> Result<Repository> {
    if mode != 0 {
        let stores = stores.with_cold_compression(mode == 2);
        return HistoryRepositoryInstances::lmdb_repository(
            stores.history,
            stores.roots,
            stores.cold,
        )
        .map_err(failure);
    }
    let roots = RootRepository {
        roots_store: Box::new(RootsStoreInstances::roots_store(stores.roots.clone())),
    };
    let history =
        HistoryInstances::create(RadixHistory::empty_root_node_hash(), stores.history.clone())
            .map_err(failure)?;
    Ok(Box::new(HistoryRepositoryImpl {
        current_history: Arc::new(Mutex::new(Box::new(history))),
        roots_repository: Arc::new(Mutex::new(roots)),
        checkpoint_writer: Arc::new(KvCheckpointWriter {
            history: stores.history.clone(),
            roots: stores.roots.clone(),
        }),
        rspace_exporter: Arc::new(RSpaceExporterStore::create(
            stores.history.clone(),
            stores.cold.clone(),
        )),
        rspace_importer: Arc::new(RSpaceImporterStore::create(
            stores.history.clone(),
            stores.cold.clone(),
            stores.roots,
        )),
        leaf_store: stores.cold,
        history_kv_store: stores.history,
        prune_guard: Arc::new(PruneGuard::new()),
        cold_gc: Arc::new(NoopColdGc),
        strict_missing_leaf: false,
        _marker: PhantomData,
    }))
}

#[derive(Clone)]
struct Wildcard;
impl Match<String, String, String> for Wildcard {
    fn get(&self, _: &String, value: &String) -> Option<String> { Some(value.clone()) }
    fn pattern_size(&self, value: &String) -> usize { value.len() }
    fn data_size(&self, value: &String) -> usize { value.len() }
}

fn distribution(mut samples: Vec<u64>) -> Value {
    samples.sort_unstable();
    let at = |percent: usize| {
        samples
            .get((samples.len() * percent).div_ceil(100).saturating_sub(1))
            .copied()
            .unwrap_or(0)
    };
    json!({"samples":samples.len(),"p50_ns":at(50),"p95_ns":at(95),"p99_ns":at(99),"max_ns":samples.last().copied().unwrap_or(0)})
}

struct Samples {
    export: Vec<u64>,
    replay: Vec<u64>,
    checkpoint: Vec<u64>,
    root: String,
    physical_bytes: usize,
    canonical_bytes: usize,
    compressed_rows: usize,
}

fn prepare(mode: usize, lmdb: bool) -> Result<impl FnOnce() -> Result<Samples> + Send> {
    let directory = tempfile::tempdir()?;
    let stores = stores(lmdb.then_some(directory.path()))?;
    let repo = Arc::new(repository(stores.clone(), mode)?);
    let empty = repo.root();
    let hot =
        HotStoreInstances::create_from_hr(repo.get_history_reader(&empty).map_err(failure)?.base());
    let matcher: Arc<Box<dyn Match<String, String, String>>> = Arc::new(Box::new(Wildcard));
    let space = RSpace::apply(repo.clone(), hot, matcher.clone());
    let replay_hot =
        HotStoreInstances::create_from_hr(repo.get_history_reader(&empty).map_err(failure)?.base());
    let replay = ReplayRSpace::apply_with_logger(
        repo,
        Arc::new(replay_hot),
        matcher,
        Box::new(BasicLogger::new()),
    );
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let (initial, played, exporter, expected, keys, mut samples) = runtime.block_on(async {
        for i in 0..LEAVES {
            space
                .consume(
                    vec![format!("channel-{i}")],
                    vec!["*".into()],
                    format!("{i}:{}", "x".repeat(BODY_BYTES)),
                    true,
                    BTreeSet::new(),
                )
                .await
                .map_err(failure)?;
        }
        let initial = space.create_checkpoint().await.map_err(failure)?;
        for i in 0..LEAVES {
            assert!(
                space
                    .produce(format!("channel-{i}"), "datum".into(), false)
                    .await
                    .map_err(failure)?
                    .is_some()
            );
        }
        let played = space.create_checkpoint().await.map_err(failure)?;
        let logical = ColdStoreCodec::new(stores.cold.clone(), false).to_map()?;
        let physical = stores.cold.to_map()?;
        let keys = logical
            .keys()
            .cloned()
            .map(Blake2b256Hash::from_bytes)
            .collect::<Vec<_>>();
        let exporter = space.get_history_repository().exporter();
        let expected = exporter.get_data_items(keys.clone())?;
        assert_eq!(expected.len(), logical.len());
        for (hash, value) in &expected {
            assert_eq!(logical.get(&hash.bytes()), Some(value));
        }
        let samples = Samples {
            export: vec![],
            replay: vec![],
            checkpoint: vec![],
            root: String::new(),
            physical_bytes: physical.values().map(Vec::len).sum(),
            canonical_bytes: logical.values().map(Vec::len).sum(),
            compressed_rows: physical
                .values()
                .filter(|v| v.starts_with(b"F1CLZ4\0\0"))
                .count(),
        };
        assert_eq!(samples.compressed_rows > 0, mode == 2);
        Ok::<_, Box<dyn Error + Send + Sync>>((initial, played, exporter, expected, keys, samples))
    })?;
    Ok(move || {
        let _directory = directory;
        runtime.block_on(async {
            for iteration in 0..ITERATIONS + 2 {
                let start = Instant::now();
                let exported = exporter.get_data_items(keys.clone())?;
                let export_ns = start.elapsed().as_nanos() as u64;
                assert_eq!(exported, expected);
                let start = Instant::now();
                replay
                    .rig_and_reset(initial.root.clone(), played.log.clone())
                    .await
                    .map_err(failure)?;
                for i in 0..LEAVES {
                    assert!(
                        replay
                            .produce(format!("channel-{i}"), "datum".into(), false)
                            .await
                            .map_err(failure)?
                            .is_some()
                    );
                }
                let replayed = replay.create_checkpoint().await.map_err(failure)?;
                let replay_ns = start.elapsed().as_nanos() as u64;
                assert_eq!(replayed.root, played.root);
                space.reset(&empty).await.map_err(failure)?;
                for i in 0..LEAVES {
                    space
                        .consume(
                            vec![format!("channel-{i}")],
                            vec!["*".into()],
                            format!("{i}-{iteration}:{}", "x".repeat(BODY_BYTES)),
                            true,
                            BTreeSet::new(),
                        )
                        .await
                        .map_err(failure)?;
                }
                let start = Instant::now();
                let checkpoint = space.create_checkpoint().await.map_err(failure)?;
                let checkpoint_ns = start.elapsed().as_nanos() as u64;
                samples.root = hex::encode(checkpoint.root.bytes());
                if iteration >= 2 {
                    samples.export.push(export_ns);
                    samples.replay.push(replay_ns);
                    samples.checkpoint.push(checkpoint_ns);
                }
            }
            Ok(samples)
        })
    })
}

fn measure(mode: usize, lmdb: bool, workers: usize) -> Result<Value> {
    let prepared = (0..workers)
        .map(|_| prepare(mode, lmdb))
        .collect::<Result<Vec<_>>>()?;
    let barrier = &Barrier::new(workers);
    let start = Instant::now();
    let results = std::thread::scope(|scope| {
        let handles: Vec<_> = prepared
            .into_iter()
            .map(|run| {
                scope.spawn(move || {
                    barrier.wait();
                    run()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().map_err(|_| "benchmark worker panicked")?)
            .collect::<Result<Vec<_>>>()
    })?;
    let root = results[0].root.clone();
    assert!(results.iter().all(|result| result.root == root));
    let physical: usize = results.iter().map(|r| r.physical_bytes).sum();
    let canonical: usize = results.iter().map(|r| r.canonical_bytes).sum();
    let compressed: usize = results.iter().map(|r| r.compressed_rows).sum();
    let mut export = vec![];
    let mut replay = vec![];
    let mut checkpoint = vec![];
    for result in results {
        export.extend(result.export);
        replay.extend(result.replay);
        checkpoint.extend(result.checkpoint);
    }
    Ok(
        json!({"mode":(["legacy-unwrapped","disabled","compressed"][mode]),"backend":if lmdb {"lmdb"} else {"memory"},"workers":workers,
        "wall_seconds":start.elapsed().as_secs_f64(),"physical_value_bytes":physical,"canonical_value_bytes":canonical,"compressed_rows":compressed,
        "root":root,"export":distribution(export),"replay":distribution(replay),"checkpoint":distribution(checkpoint)}),
    )
}

fn main() -> Result<()> {
    if std::env::args().len() != 1 {
        return Err("cold_store_workloads takes no arguments".into());
    }
    let mut measurements = vec![];
    let recorder = DebuggingRecorder::new();
    let snapshotter = recorder.snapshotter();
    metrics::set_global_recorder(recorder).map_err(failure)?;
    let mut root = None;
    for round in 0..3 {
        for lmdb in [false, true] {
            for workers in [1, 2, 4, 8] {
                for offset in 0..3 {
                    let mut measurement = measure((round + offset) % 3, lmdb, workers)?;
                    let waits = snapshotter
                        .snapshot()
                        .into_vec()
                        .into_iter()
                        .find_map(|(key, _, _, value)| {
                            if key.key().name() == "rspace.cold-codec.wait.seconds" {
                                if let DebugValue::Histogram(values) = value {
                                    return Some(
                                        values
                                            .into_iter()
                                            .map(|value| (value.0 * 1e9) as u64)
                                            .collect(),
                                    );
                                }
                            }
                            None
                        })
                        .unwrap_or_default();
                    measurement["permit_wait"] = distribution(waits);
                    if let Some(expected) = &root {
                        assert_eq!(expected, &measurement["root"]);
                    }
                    root = Some(measurement["root"].clone());
                    measurement["round"] = json!(round);
                    measurements.push(measurement);
                }
            }
        }
    }
    serde_json::to_writer_pretty(
        std::io::stdout().lock(),
        &json!({"schema":"cold-store-workloads/v1","iterations":ITERATIONS,"warmup":2,"leaves":LEAVES,"body_bytes":BODY_BYTES,"measurements":measurements}),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_preserve_roots_and_exported_values() {
        let mut roots = vec![];
        for mode in 0..3 {
            let result = prepare(mode, false).unwrap()().unwrap();
            assert_eq!(result.export.len(), ITERATIONS);
            assert_eq!(result.replay.len(), ITERATIONS);
            assert_eq!(result.checkpoint.len(), ITERATIONS);
            roots.push(result.root);
        }
        assert!(roots.iter().all(|root| root == &roots[0]));
    }

    #[test]
    fn empty_distribution_is_defined() {
        assert_eq!(
            distribution(vec![]),
            json!({"samples":0,"p50_ns":0,"p95_ns":0,"p99_ns":0,"max_ns":0})
        );
    }
}
