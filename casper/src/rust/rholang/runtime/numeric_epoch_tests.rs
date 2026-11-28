use std::sync::Arc;

use models::rhoapi::{CostAuthority, CostStack};
use models::rust::rholang::bincode_encoder;
use proptest::prelude::*;
use rholang::rust::interpreter::accounting::authority::{cost_region, sig_to_cost_signature};
use rholang::rust::interpreter::accounting::Sig;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::create_rho_runtime;
use rholang::rust::interpreter::rho_type::RhoNumber;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::EventCodecEpoch;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Event as NativeEvent, IOEvent};

use super::*;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn generated_runtime_numeric_keys_match_events_and_history(
        seed in any::<u32>(), magnitude in 0i64..1_000_000,
        persistent in any::<bool>(),
    ) {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap()
            .block_on(async {
                let mut ordinary_keys = None;
                for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1, EventCodecEpoch::CostV2] {
                    let stores = InMemoryStoreManager::new().r_space_stores().await.unwrap();
                    let space = RSpace::<Par, BindPattern, ListParWithRandom, TaggedContinuation>::create_for_epoch(
                        epoch, stores, Arc::new(Box::new(Matcher)),
                    ).unwrap();
                    let mut runtime = RuntimeOps::new(create_rho_runtime(
                        space.clone(), Arc::new(HashMap::new()), false, &mut Vec::new(),
                        ExternalServices::noop(),
                    ).await.unwrap());
                    let baseline = runtime.runtime.create_checkpoint().await.root;
                    prop_assert_eq!(runtime.runtime.reducer.space.codec_epoch(), epoch);
                    if epoch == EventCodecEpoch::Legacy {
                        let mut channel = RhoNumber::create_par(i64::from(seed) * 4 + 9);
                        channel.cost_stacks.push(CostStack::default());
                        let payload = ListParWithRandom {
                            pars: vec![RhoNumber::create_par(magnitude)],
                            random_state: Blake2b512Random::create_from_bytes(&seed.to_le_bytes()).to_bytes(),
                            ..Default::default()
                        };
                        prop_assert!(space.produce(channel.clone(), payload, persistent).await.is_err());
                        for kind in [MergeType::IntegerAdd, MergeType::BitmaskOr] {
                            let channels = HashMap::from([(channel.clone(), kind)]);
                            prop_assert!(runtime.get_number_channels_data(&channels).await.is_err());
                            prop_assert!(runtime.get_number_channels_data_metered(&channels).await.is_err());
                        }
                        let refused = runtime.runtime.create_checkpoint().await;
                        prop_assert_eq!(refused.root, baseline);
                        prop_assert!(refused.log.is_empty());
                    }
                    let mut fixtures = Vec::new();
                    for cost in [false, true] {
                        if cost && epoch == EventCodecEpoch::Legacy { continue; }
                        for (position, value) in [magnitude, -magnitude - 1].into_iter().enumerate() {
                            let mut channel = RhoNumber::create_par(i64::from(seed) * 4 + position as i64 + if cost { 2 } else { 0 });
                            if cost { channel.cost_stacks.push(CostStack::default()); }
                            let payload = ListParWithRandom {
                                pars: vec![RhoNumber::create_par(value)],
                                random_state: Blake2b512Random::create_from_bytes(&seed.to_le_bytes()).to_bytes(),
                                cost_authority: cost.then(|| CostAuthority {
                                    regions: vec![cost_region(
                                        &sig_to_cost_signature(&Sig::Unit).unwrap(), &seed.to_le_bytes(), 0,
                                    ).unwrap()],
                                }),
                                cost_stack: None,
                            };
                            prop_assert!(space.produce(channel.clone(), payload.clone(), persistent).await.unwrap().is_none());
                            let live = runtime.runtime.get_data(&channel).await.unwrap();
                            prop_assert_eq!(live.len(), 1);
                            prop_assert_eq!(bincode_encoder::encode(live[0].a.as_ref()), bincode_encoder::encode(&payload));
                            prop_assert_eq!(live[0].persist, persistent);
                            if !cost {
                                prop_assert_ne!(stable_hash_provider::hash(&channel), live[0].source.channel_hash.clone());
                            }
                            fixtures.push((channel, payload, value, live[0].source.clone()));
                        }
                    }
                    let checkpoint = runtime.runtime.create_checkpoint().await;
                    let emitted = checkpoint.log.iter().map(|event| match event {
                        NativeEvent::IoEvent(IOEvent::Produce(source)) => source,
                        other => panic!("unexpected numeric fixture event: {other:?}"),
                    }).collect::<Vec<_>>();
                    prop_assert_eq!(emitted.len(), fixtures.len());
                    let keys = fixtures.iter().filter(|(channel, _, _, _)| channel.cost_stacks.is_empty())
                        .map(|(_, _, _, source)| source.channel_hash.clone()).collect::<Vec<_>>();
                    match &ordinary_keys {
                        Some(expected) => prop_assert_eq!(&keys, expected),
                        None => ordinary_keys = Some(keys),
                    }
                    let reader = space.get_history_repository().get_history_reader_for_epoch(&checkpoint.root, epoch).unwrap();
                    prop_assert_eq!(reader.epoch(), epoch);
                    prop_assert_eq!(reader.root(), checkpoint.root.clone());
                    for kind in [MergeType::IntegerAdd, MergeType::BitmaskOr] {
                        let mut channels = HashMap::new();
                        let mut expected = BTreeMap::new();
                        for (channel, payload, value, live_source) in &fixtures {
                            let source_bytes = bincode::serialize(live_source).unwrap();
                            let matching = emitted.iter().filter(|source| bincode::serialize(*source).unwrap() == source_bytes).collect::<Vec<_>>();
                            prop_assert_eq!(matching.len(), 1);
                            let actual_key = &matching[0].channel_hash;
                            prop_assert!(expected.insert(actual_key.clone(), (*value, kind)).is_none());
                            channels.insert(channel.clone(), kind);
                            for stored in [reader.get_data(channel).unwrap(), reader.get_data_by_hash(actual_key).unwrap()] {
                                prop_assert_eq!(stored.len(), 1);
                                prop_assert_eq!(bincode_encoder::encode(stored[0].a.as_ref()), bincode_encoder::encode(payload));
                                prop_assert_eq!(stored[0].persist, persistent);
                                prop_assert_eq!(&bincode::serialize(&stored[0].source).unwrap(), &source_bytes);
                            }
                        }
                        prop_assert_eq!(&runtime.get_number_channels_data(&channels).await.unwrap(), &expected);
                        prop_assert_eq!(&runtime.get_number_channels_data_metered(&channels).await.unwrap(), &expected);
                    }
                }
                Ok(())
            })?;
    }
}
