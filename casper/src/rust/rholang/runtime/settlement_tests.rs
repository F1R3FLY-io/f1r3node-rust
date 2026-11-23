use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::Arc;

use proptest::prelude::*;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::create_runtime_from_kv_store;
use rholang::rust::interpreter::rho_type::RhoNumber;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::EventCodecEpoch;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Consume, Event as NativeEvent, RestingCOMM};

use super::*;

fn executor() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap()
}

async fn runtime() -> RuntimeOps {
    let store = InMemoryStoreManager::new().r_space_stores().await.unwrap();
    RuntimeOps::new(
        create_runtime_from_kv_store(
            store,
            Arc::new(HashMap::new()),
            false,
            &mut Vec::new(),
            Arc::new(Box::new(Matcher)),
            ExternalServices::noop(),
        )
        .await
        .unwrap(),
    )
}

async fn produce(runtime: &RhoRuntimeImpl, channel: i64, value: i64) {
    runtime
        .reducer
        .space
        .produce(
            RhoNumber::create_par(channel),
            ListParWithRandom {
                pars: vec![RhoNumber::create_par(value)],
                ..Default::default()
            },
            false,
        )
        .await
        .unwrap();
}

fn resting(seed: u8) -> NativeEvent {
    NativeEvent::RestingComm(Arc::new(RestingCOMM {
        consume: Consume {
            channel_hashes: Vec::new(),
            hash: Blake2b256Hash::new(&[seed]),
            persistent: false,
        },
        continuation_index: i32::from(seed),
        ordered_produces: Vec::new(),
        ordered_data_indices: Vec::new(),
        peeks: BTreeSet::new(),
    }))
}

fn deploy(source: String, timestamp: i64) -> Signed<DeployData> {
    let algorithm = Secp256k1;
    let key = PrivateKey::from_bytes(&[2; 32]);
    Signed::create(
        DeployData {
            term: source,
            time_stamp: timestamp,
            phlo_price: 1,
            phlo_limit: 1_000_000,
            valid_after_block_number: 0,
            shard_id: "root".to_owned(),
            expiration_timestamp: None,
        },
        Box::new(algorithm),
        key,
    )
    .unwrap()
}

struct SystemFixture {
    seed: u8,
    outcome: u8,
}

impl SystemDeployTrait for SystemFixture {
    type Output = RhoNumber;
    type Result = i64;

    fn source() -> &'static str {
        "new target(`test:target`), value(`test:value`), ret(`sys:casper:return`) in { target!(*value) | ret!(7) }"
    }

    fn process_result(value: i64) -> Either<SystemDeployUserError, i64> { Either::Right(value) }

    fn as_any(&self) -> &dyn std::any::Any { self }

    fn rand(&self) -> Blake2b512Random { Blake2b512Random::create_from_bytes(&[self.seed]) }

    fn env(&mut self) -> HashMap<String, Par> {
        HashMap::from([
            (
                "test:target".to_owned(),
                RhoNumber::create_par(10_000 + i64::from(self.seed)),
            ),
            (
                "test:value".to_owned(),
                RhoNumber::create_par(i64::from(self.seed)),
            ),
            self.mk_return_channel(),
        ])
    }

    fn return_channel(&mut self) -> Result<Par, CasperError> {
        if self.outcome == 2 {
            Err(CasperError::RuntimeError(
                "system result refusal".to_owned(),
            ))
        } else {
            Ok(self.mk_return_channel().1)
        }
    }

    fn extract_result(&self, _: &Par) -> Either<SystemDeployUserError, i64> {
        if self.outcome == 1 {
            Either::Left(SystemDeployUserError::new("user refusal".to_owned()))
        } else {
            Either::Right(7)
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn generated_conversion_failure_restores_real_runtime(
        seed in any::<u8>(), epoch in 0u8..3, restore_fails in any::<bool>(), repeats in 1usize..5,
    ) {
        executor().block_on(async {
            let mut runtime = runtime().await;
            produce(&runtime.runtime, 101, i64::from(seed)).await;
            let baseline = runtime.runtime.create_checkpoint().await.root;
            for _ in 0..repeats {
                produce(&runtime.runtime, 102, i64::from(seed)).await;
            }
            let mut log = runtime.runtime.take_event_log().await;
            assert_eq!(log.len(), repeats);
            log.push(resting(seed));
            let epoch = [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1, EventCodecEpoch::CostV2][usize::from(epoch)];
            let converted = log.into_iter()
                .map(|event| event_converter::to_casper_event_for_epoch(event, epoch))
                .collect::<Result<Vec<_>, _>>();
            let expected = converted.clone();
            let calls = Cell::new(0);
            runtime.runtime.cost.set(Cost::create(i64::from(seed) + 100, "attempted work"));
            let remaining = runtime.runtime.cost.get();
            let result = restore_on_error(converted, async {
                calls.set(calls.get() + 1);
                if restore_fails {
                    Err(CasperError::RuntimeError("restore refusal".to_owned()))
                } else {
                    runtime.runtime.reset(&baseline).await.map_err(CasperError::InterpreterError)
                }
            }).await;
            assert_eq!(runtime.runtime.cost.get(), remaining);
            if epoch == EventCodecEpoch::CostV2 {
                assert_eq!(calls.get(), 0);
                assert_eq!(result, expected);
                assert_eq!(runtime.runtime.get_data(&RhoNumber::create_par(102)).await.unwrap().len(), repeats);
            } else {
                assert_eq!(calls.get(), 1);
                if restore_fails {
                    assert_eq!(result, Err(CasperError::RuntimeError("restore refusal".to_owned())));
                    assert_eq!(runtime.runtime.get_data(&RhoNumber::create_par(102)).await.unwrap().len(), repeats);
                } else {
                    assert_eq!(result, expected);
                    assert!(runtime.runtime.get_data(&RhoNumber::create_par(102)).await.unwrap().is_empty());
                    let restored = runtime.runtime.create_soft_checkpoint().await;
                    assert!(restored.log.is_empty());
                    assert!(restored.produce_counter.is_empty());
                    assert_eq!(runtime.runtime.create_checkpoint().await.root, baseline);
                }
            }
        });
    }

    #[test]
    fn generated_soft_transaction_restores_prefix_and_counters(
        seed in any::<u8>(), outcome in 0u8..3, repeats in 1usize..5,
    ) {
        executor().block_on(async {
            let mut runtime = runtime().await;
            for _ in 0..repeats {
                produce(&runtime.runtime, 201, i64::from(seed)).await;
            }
            let baseline = runtime.runtime.create_soft_checkpoint().await;
            let prefix_log = baseline.log.clone();
            let prefix_counters = baseline.produce_counter.clone();
            runtime.runtime.revert_to_soft_checkpoint(baseline).await;
            let candidate = runtime.runtime.clone();
            let error = CasperError::RuntimeError(format!("conversion refusal {seed}"));
            let expected_error = error.clone();
            let result = runtime.with_soft_transaction(move || async move {
                produce(&candidate, 202, i64::from(seed)).await;
                candidate.cost.set(Cost::create(i64::from(seed) + 100, "attempted work"));
                if outcome == 2 { Err(error) } else { Ok((seed, outcome == 0)) }
            }).await;
            assert_eq!(runtime.runtime.cost.get().value, i64::from(seed) + 100);
            assert_eq!(runtime.runtime.get_data(&RhoNumber::create_par(201)).await.unwrap().len(), repeats);
            let snapshot = runtime.runtime.create_soft_checkpoint().await;
            if outcome == 0 {
                assert_eq!(result, Ok(seed));
                assert_eq!(runtime.runtime.get_data(&RhoNumber::create_par(202)).await.unwrap().len(), 1);
                assert_eq!(snapshot.log.len(), 1);
            } else {
                assert_eq!(result, if outcome == 1 { Ok(seed) } else { Err(expected_error) });
                assert!(runtime.runtime.get_data(&RhoNumber::create_par(202)).await.unwrap().is_empty());
                assert_eq!(snapshot.log, prefix_log);
                assert_eq!(snapshot.produce_counter, prefix_counters);
            }
        });
    }

    #[test]
    fn generated_system_deploy_result_keeps_existing_success_behavior(seed in any::<u8>(), outcome in 0u8..3) {
        executor().block_on(async {
            let mut runtime = runtime().await;
            let baseline = runtime.runtime.create_checkpoint().await.root;
            let result = runtime.play_system_deploy(
                &baseline.to_bytes_prost(), &mut SystemFixture { seed, outcome },
            ).await;
            let data = runtime.runtime.get_data(&RhoNumber::create_par(10_000 + i64::from(seed))).await.unwrap();
            match outcome {
                0 => {
                    assert!(matches!(result, Ok(SystemDeployResult::PlaySucceeded { result: 7, .. })));
                    assert_eq!(data.len(), 1);
                }
                1 => {
                    assert!(matches!(result, Ok(SystemDeployResult::PlayFailed { .. })));
                    assert_eq!(data.len(), 1);
                }
                _ => {
                    assert!(matches!(result, Err(CasperError::RuntimeError(ref error)) if error == "system result refusal"));
                    assert!(data.is_empty());
                    let snapshot = runtime.runtime.create_soft_checkpoint().await;
                    assert!(snapshot.log.is_empty());
                    assert!(snapshot.produce_counter.is_empty());
                    assert_eq!(runtime.runtime.create_checkpoint().await.root, baseline);
                }
            }
        });
    }

    #[test]
    fn generated_genesis_batch_restores_prior_success_on_fatal_error(seed in any::<u8>(), fails in any::<bool>()) {
        executor().block_on(async {
            let mut runtime = runtime().await;
            let baseline = runtime.runtime.create_checkpoint().await.root;
            let channel = 20_000 + i64::from(seed);
            let second_channel = channel + 256;
            let mut deploys = vec![deploy(format!("@{channel}!({seed})"), 1)];
            let expected_error = if fails {
                let mut rejected = deploy(format!("@{second_channel}!({seed})"), 2);
                rejected.data.time_stamp = 3;
                let error = ProcessedDeploy::empty(rejected.clone()).unwrap_err();
                assert!(error.contains("failed signature verification"));
                deploys.push(rejected);
                Some(CasperError::RuntimeError(error))
            } else { None };
            let result = runtime.play_deploys_for_genesis(&baseline.to_bytes_prost(), deploys).await;
            let data = runtime.runtime.get_data(&RhoNumber::create_par(channel)).await.unwrap();
            if let Some(error) = expected_error {
                assert_eq!(result, Err(error));
                assert!(data.is_empty());
                assert!(runtime.runtime.get_data(&RhoNumber::create_par(second_channel)).await.unwrap().is_empty());
                assert_eq!(runtime.runtime.create_checkpoint().await.root, baseline);
            } else {
                let (_, processed) = result.unwrap();
                assert_eq!(processed.len(), 1);
                assert!(!processed[0].0.is_failed);
                assert_eq!(data.len(), 1);
            }
        });
    }

    #[test]
    fn generated_state_batch_restores_precharge_effects(seed in any::<u8>()) {
        executor().block_on(async {
            let mut runtime = runtime().await;
            let baseline = runtime.runtime.create_checkpoint().await.root;
            let candidate = deploy(format!("@30000!({seed})"), i64::from(seed));
            assert!(runtime.play_deploy_with_cost_accounting(candidate.clone()).await.is_err());
            assert_ne!(runtime.runtime.create_checkpoint().await.root, baseline);
            let result = runtime.play_deploys_for_state(&baseline.to_bytes_prost(), vec![candidate], None).await;
            assert!(result.is_err());
            assert_eq!(runtime.runtime.create_checkpoint().await.root, baseline);
        });
    }

    #[test]
    fn generated_user_failure_remains_a_receipt_with_attempted_cost(seed in any::<u8>()) {
        executor().block_on(async {
            let mut runtime = runtime().await;
            let baseline = runtime.runtime.create_checkpoint().await.root;
            let result = runtime.play_deploys_for_genesis(
                &baseline.to_bytes_prost(),
                vec![deploy("new x in { x!(1 / 0) }".to_owned(), i64::from(seed))],
            ).await.unwrap();
            assert_eq!(result.1.len(), 1);
            assert!(result.1[0].0.is_failed);
            assert!(result.1[0].0.cost.cost > 0);
            assert_eq!(result.0, baseline.to_bytes_prost());
        });
    }
}
