use std::collections::HashMap;
use std::sync::Arc;

use casper::rust::rholang::runtime::RuntimeOps;
use casper::rust::util::construct_deploy::{self, DEFAULT_PUB, DEFAULT_SEC, DEFAULT_SEC2};
use casper::rust::v6::executor::EnvelopeExecutor;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::signed::Signed;
use models::rust::casper::protocol::casper_message::DeployData;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

use crate::util::rholang::resources::with_runtime_manager;

fn envelope(term: &str, ts: i64, sec: &PrivateKey) -> Signed<DeployData> {
    construct_deploy::source_deploy(
        term.to_string(),
        ts,
        Some(100_000),
        Some(0.into()),
        Some(sec.clone()),
        None,
        Some("root".to_string()),
    )
    .unwrap()
}

fn block_data() -> BlockData {
    BlockData {
        time_stamp: 1,
        block_number: 1,
        sender: DEFAULT_PUB.clone(),
        seq_num: 1,
    }
}

#[tokio::test]
async fn execute_and_replay_agree_and_record_comm_and_compute_phlo() {
    with_runtime_manager(|runtime_manager, _, genesis| async move {
        let executor = EnvelopeExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let envelopes = vec![
            envelope(
                "new x in { x!(1) | for (_ <- x) { Nil } | x!(2) | for (_ <- x) { Nil } }",
                1,
                &DEFAULT_SEC,
            ),
            envelope("@\"v6-shared\"!(7)", 2, &DEFAULT_SEC2),
            envelope("new y in { y!(3) }", 3, &DEFAULT_SEC),
        ];

        let executed = executor
            .execute(&pre_root, envelopes, block_data())
            .await
            .expect("the block executes");
        assert_eq!(executed.runs.len(), 3);
        assert_eq!(executed.runs[0].comm_phlo, 2);
        assert_eq!(executed.runs[1].comm_phlo, 0);
        assert_eq!(executed.runs[2].comm_phlo, 0);
        assert!(executed.runs.iter().all(|run| run.compute_phlo > 0));
        assert!(executed.runs.iter().all(|run| !run.failed));
        assert_eq!(executed.merged, vec![true, true, true]);
        assert_ne!(executed.mid_root, pre_root);

        let replayed = executor
            .replay(
                &pre_root,
                executed.processed.clone(),
                &executed.gate.entries,
                block_data(),
            )
            .await
            .expect("the block replays");
        assert_eq!(replayed.mid_root, executed.mid_root);
        assert_eq!(replayed.merged, executed.merged);
        for (recorded, again) in executed.runs.iter().zip(&replayed.runs) {
            assert_eq!(recorded.recorded().mismatch(again), None);
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_conflicting_envelope_loses_in_block_order() {
    with_runtime_manager(|runtime_manager, _, genesis| async move {
        let executor = EnvelopeExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let envelopes = vec![
            envelope("@\"v6-race\"!(1)", 1, &DEFAULT_SEC),
            envelope("for (_ <- @\"v6-race\") { Nil }", 2, &DEFAULT_SEC2),
        ];
        let executed = executor
            .execute(&pre_root, envelopes, block_data())
            .await
            .expect("the block executes");
        assert_eq!(executed.merged, vec![true, false]);

        let replayed = executor
            .replay(
                &pre_root,
                executed.processed.clone(),
                &executed.gate.entries,
                block_data(),
            )
            .await
            .expect("the block replays");
        assert_eq!(replayed.mid_root, executed.mid_root);
        assert_eq!(replayed.merged, executed.merged);
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn envelopes_pay_only_the_storage_they_leave_and_replay_agrees() {
    with_runtime_manager(|runtime_manager, _, genesis| async move {
        let pre_root = genesis.body.state.post_state_hash.clone();
        let matched = "new x in { x!(1) | for (_ <- x) { Nil } | x!(2) | for (_ <- x) { Nil } }";
        let mixed = "new x, p, k in { x!!(1) | for (_ <- x) { Nil } | for (_ <- x) { Nil } | \
                     p!(2) | for (_ <<- p) { Nil } | contract k(@n) = { Nil } | k!(3) | k!(4) }";

        let mut dev = RuntimeOps::new(runtime_manager.spawn_runtime(&pre_root).await.unwrap());
        dev.runtime
            .reset(&Blake2b256Hash::from_bytes_prost(&pre_root))
            .await
            .unwrap();
        dev.runtime.set_block_data(block_data()).await;
        dev.runtime.set_invalid_blocks(HashMap::new()).await;
        let (dev_matched, _) = dev
            .process_deploy(envelope(matched, 1, &DEFAULT_SEC))
            .await
            .unwrap();

        let executor = EnvelopeExecutor::new(Arc::new(runtime_manager), 2);
        let executed = executor
            .execute(
                &pre_root,
                vec![
                    envelope(matched, 1, &DEFAULT_SEC),
                    envelope(mixed, 2, &DEFAULT_SEC2),
                ],
                block_data(),
            )
            .await
            .expect("the block executes");
        assert!(executed.runs.iter().all(|run| !run.failed));
        assert!(executed.runs[0].compute_phlo < dev_matched.cost.cost);

        let replayed = executor
            .replay(
                &pre_root,
                executed.processed.clone(),
                &executed.gate.entries,
                block_data(),
            )
            .await
            .expect("the block replays with the same storage charge");
        assert_eq!(replayed.mid_root, executed.mid_root);
        for (recorded, again) in executed.runs.iter().zip(&replayed.runs) {
            assert_eq!(recorded.recorded().mismatch(again), None);
        }
    })
    .await
    .unwrap();
}

type Samples = Vec<(String, String, Vec<f64>)>;

fn histograms(snapshotter: &metrics_util::debugging::Snapshotter) -> Samples {
    snapshotter
        .snapshot()
        .into_vec()
        .into_iter()
        .filter_map(|(key, _, _, value)| {
            let phase = key
                .key()
                .labels()
                .find(|label| label.key() == "phase")?
                .value()
                .to_string();
            match value {
                metrics_util::debugging::DebugValue::Histogram(samples) => Some((
                    key.key().name().to_string(),
                    phase,
                    samples
                        .into_iter()
                        .map(|sample| sample.into_inner())
                        .collect(),
                )),
                _ => None,
            }
        })
        .collect()
}

fn histogram(samples: &Samples, name: &str, phase: &str) -> Vec<f64> {
    samples
        .iter()
        .filter(|(n, p, _)| n == name && p == phase)
        .flat_map(|(_, _, values)| values.clone())
        .collect()
}

#[tokio::test]
async fn each_envelope_records_its_time_and_seal_attribution_in_play_and_replay() {
    let recorder = metrics_util::debugging::DebuggingRecorder::new();
    let snapshotter = recorder.snapshotter();
    let _guard = metrics::set_default_local_recorder(&recorder);
    let block = with_runtime_manager(|runtime_manager, _, genesis| async move {
        let executor = EnvelopeExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let envelopes = vec![
            envelope(
                "new x in { x!(1) | for (_ <- x) { Nil } | x!(2) | for (_ <- x) { Nil } }",
                1,
                &DEFAULT_SEC,
            ),
            envelope("new y in { y!(3) }", 2, &DEFAULT_SEC2),
        ];
        let executed = executor
            .execute(&pre_root, envelopes, block_data())
            .await
            .expect("the block executes");
        let replayed = executor
            .replay(
                &pre_root,
                executed.processed.clone(),
                &executed.gate.entries,
                block_data(),
            )
            .await
            .expect("the block replays");
        (executed.timings, replayed.timings)
    })
    .await
    .unwrap();

    let samples = histograms(&snapshotter);
    for phase in ["play", "replay"] {
        let times = histogram(&samples, "v7.envelope.time", phase);
        let attribution = histogram(&samples, "accounting.seal-attribution.time", phase);
        let spans = histogram(&samples, "accounting.seal-attribution.spans", phase);
        assert_eq!(
            times.len(),
            2,
            "{phase}: one envelope time for each envelope"
        );
        assert_eq!(
            attribution.len(),
            2,
            "{phase}: one attribution time for each envelope"
        );
        assert_eq!(spans.len(), 2, "{phase}: one span count for each envelope");
        assert!(times.iter().all(|t| *t > 0.0), "{phase}: {times:?}");
        assert!(
            spans.iter().any(|count| *count > 0.0),
            "{phase}: the COMM envelope enters attribution: {spans:?}"
        );
        assert!(
            attribution
                .iter()
                .zip(&times)
                .all(|(part, whole)| part <= whole),
            "{phase}: attribution {attribution:?} is part of the envelope time {times:?}"
        );
    }
    let (played, replayed) = block;
    for (phase, timings) in [("play", played), ("replay", replayed)] {
        let spans: f64 = histogram(&samples, "accounting.seal-attribution.spans", phase)
            .iter()
            .sum();
        let attribution: f64 = histogram(&samples, "accounting.seal-attribution.time", phase)
            .iter()
            .sum();
        let times: f64 = histogram(&samples, "v7.envelope.time", phase).iter().sum();
        assert_eq!(timings.seal_spans as f64, spans, "{phase}");
        assert!(
            (timings.seal_attribution.as_secs_f64() - attribution).abs() < 1e-6,
            "{phase}"
        );
        assert!(
            (timings.envelope_time.as_secs_f64() - times).abs() < 1e-6,
            "{phase}"
        );
        assert!(timings.envelope_time >= timings.seal_attribution, "{phase}");
    }
}

fn firings(count: usize) -> String {
    let sends = std::iter::repeat_n(" | x!(1)", count).collect::<String>();
    format!("new x in {{ for (_ <= x) {{ Nil }}{sends} }}")
}

#[tokio::test]
async fn repeated_entries_of_one_deployment_seal_cost_the_same_and_replay_agrees() {
    with_runtime_manager(|runtime_manager, _, genesis| async move {
        let executor = EnvelopeExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let chained = "new a, b, c in { contract a(@n) = { b!(n) | c!(n) } | \
                       contract b(@n) = { c!(n) } | contract c(@_) = { Nil } | \
                       a!(1) | a!(2) | a!(3) | a!(4) | a!(5) | a!(6) | a!(7) | a!(8) | \
                       b!(9) | b!(10) | b!(11) | b!(12) | c!(13) | c!(14) | c!(15) | c!(16) }";
        let mut envelopes = (0..5)
            .map(|count| envelope(&firings(count), count as i64 + 1, &DEFAULT_SEC))
            .collect::<Vec<_>>();
        envelopes.push(envelope(&firings(32), 6, &DEFAULT_SEC2));
        envelopes.push(envelope(chained, 7, &DEFAULT_SEC2));

        let executed = executor
            .execute(&pre_root, envelopes, block_data())
            .await
            .expect("the block executes");
        assert!(executed.runs.iter().all(|run| !run.failed));
        assert_eq!(executed.merged, vec![true; 7]);

        let phlo = executed
            .runs
            .iter()
            .map(|run| run.compute_phlo)
            .collect::<Vec<_>>();
        let first = phlo[1] - phlo[0];
        assert!(first > 0);
        for count in 1..4 {
            assert_eq!(phlo[count + 1] - phlo[count], first, "{phlo:?}");
        }
        assert_eq!(phlo[5], phlo[0] + 32 * first, "{phlo:?}");

        let replayed = executor
            .replay(
                &pre_root,
                executed.processed.clone(),
                &executed.gate.entries,
                block_data(),
            )
            .await
            .expect("the block replays");
        assert_eq!(replayed.mid_root, executed.mid_root);
        assert_eq!(replayed.merged, executed.merged);
        for (recorded, again) in executed.runs.iter().zip(&replayed.runs) {
            assert_eq!(recorded.recorded().mismatch(again), None);
        }
    })
    .await
    .unwrap();
}
