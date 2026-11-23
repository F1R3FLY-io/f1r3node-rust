use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{CostStack, Expr, Par};
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ConsumeEvent, Event, Peek, ProcessedUserDeploy, ProduceEvent, RestingCommEvent,
};
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
use proptest::prelude::*;
use prost::Message;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::{self, EventCodecEpoch};

use super::BlockAPI;

fn channel(identity: (u8, bool)) -> Par {
    let mut value = Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::GInt(i64::from(identity.0))),
    }]);
    if identity.1 {
        value.cost_stacks = vec![CostStack {
            cells: Vec::new(),
            parallel_tail: Vec::new(),
        }];
    }
    value
}

fn resting_event(channels: &[(u8, bool)], seed: u8, peek: bool) -> Event {
    let keys: Vec<_> = channels
        .iter()
        .map(|identity| {
            stable_hash_provider::channel_hash_for_epoch(
                EventCodecEpoch::CostV2,
                &channel(*identity),
            )
            .unwrap()
            .to_bytes_prost()
        })
        .collect();
    let event = RestingCommEvent {
        consume: ConsumeEvent {
            channels_hashes: keys.clone(),
            hash: vec![seed; 32].into(),
            persistent: seed % 2 == 0,
        },
        continuation_index: u64::from(seed),
        ordered_produces: keys
            .into_iter()
            .enumerate()
            .map(|(index, key)| ProduceEvent {
                channels_hash: key,
                hash: vec![seed.wrapping_add(index as u8); 32].into(),
                persistent: index % 2 == 0,
                times_repeated: 0,
                is_deterministic: seed % 3 == 0,
                output_value: vec![vec![seed, index as u8].into()],
                failed: seed % 5 == 0,
            })
            .collect(),
        ordered_data_indices: (0..channels.len())
            .map(|index| u64::from(seed) + index as u64)
            .collect(),
        peeks: if peek {
            (0..channels.len())
                .map(|index| Peek {
                    channel_index: index as i32,
                })
                .collect()
        } else {
            Vec::new()
        },
    };
    event.validate().unwrap();
    Event::RestingComm(event)
}

fn historical_events(
    identities: &[(u8, bool)],
    epoch: EventCodecEpoch,
    seed: u8,
    peek: bool,
) -> [Event; 3] {
    use models::rhoapi::tagged_continuation::TaggedCont;
    use models::rhoapi::{BindPattern, ListParWithRandom, ParWithRandom, TaggedContinuation};
    use rspace_plus_plus::rspace::trace::event::{
        Consume, Event as NativeEvent, IOEvent, Produce, COMM,
    };

    use crate::rust::util::event_converter::to_casper_event_for_epoch;

    let channels: Vec<_> = identities.iter().copied().map(channel).collect();
    let patterns: Vec<_> = identities
        .iter()
        .map(|_| BindPattern {
            patterns: vec![channel((seed, false))],
            ..Default::default()
        })
        .collect();
    let continuation = TaggedContinuation {
        tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
            body: Some(channel((seed, false))),
            random_state: Vec::new(),
        })),
        ..Default::default()
    };
    let consume =
        Consume::create_for_epoch(epoch, &channels, &patterns, &continuation, seed % 2 == 0)
            .unwrap();
    let produces: Vec<_> = channels
        .iter()
        .enumerate()
        .map(|(index, channel)| {
            Produce::create_for_epoch(
                epoch,
                channel,
                &ListParWithRandom {
                    pars: patterns[index].patterns.clone(),
                    ..Default::default()
                },
                index % 2 == 0,
            )
            .unwrap()
        })
        .collect();
    [
        NativeEvent::IoEvent(IOEvent::Produce(produces[0].clone())),
        NativeEvent::IoEvent(IOEvent::Consume(consume.clone())),
        NativeEvent::Comm(COMM {
            consume,
            produces,
            peeks: if peek {
                (0..channels.len()).map(|index| index as i32).collect()
            } else {
                Default::default()
            },
            times_repeated: Default::default(),
        }),
    ]
    .map(|event| to_casper_event_for_epoch(event, epoch).unwrap())
}

fn replace_log(block: &mut BlockMessage, events: Vec<Event>) {
    let source = crate::rust::util::rholang::costacc::v6_merge::test_offered_deploy(None, 1);
    let source = source.as_offered().unwrap();
    let limits = offered_funded_v6_limits().evidence;
    let receipt = OfferedProcessedDeploy::new(
        source.envelope().clone(),
        source.cost().clone(),
        events,
        source.is_failed(),
        source.native_cost_evidence_bytes().to_vec(),
        limits,
    )
    .unwrap();
    receipt
        .validate_for_epoch(limits, EventCodecEpoch::CostV2)
        .unwrap();
    block.body.deploys = vec![ProcessedUserDeploy::Offered(receipt)];
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn generated_resting_listening_selection(
        channels in prop::collection::vec((0u8..12, any::<bool>()), 0..9),
        query in prop::collection::vec((0u8..16, any::<bool>()), 0..10),
        seed in any::<u8>(),
        peek in any::<bool>(),
    ) {
        let event = resting_event(&channels, seed, peek);
        let before = event.clone().to_proto().encode_to_vec();
        let query_values: Vec<_> = query.iter().copied().map(channel).collect();
        let mut group = channels.clone();
        let mut query_group = query.clone();
        group.sort();
        query_group.sort();
        let expected = group == query_group
            || (query.len() == 1 && channels.contains(&query[0]));
        prop_assert_eq!(
            BlockAPI::event_reduces_listening_name(&event, &query_values, EventCodecEpoch::CostV2).unwrap(),
            expected,
        );
        for identity in &channels {
            prop_assert!(BlockAPI::event_reduces_listening_name(
                &event, &[channel(*identity)], EventCodecEpoch::CostV2,
            ).unwrap());
        }
        let mut reversed: Vec<_> = channels.iter().copied().map(channel).collect();
        reversed.reverse();
        prop_assert!(BlockAPI::event_reduces_listening_name(
            &event, &reversed, EventCodecEpoch::CostV2,
        ).unwrap());
        let unrelated = channel((240, true));
        prop_assert!(!BlockAPI::event_reduces_listening_name(
            &event, &[unrelated], EventCodecEpoch::CostV2,
        ).unwrap());
        if let Some(identity) = channels.first() {
            let longer = vec![channel(*identity); channels.len() + 2];
            prop_assert!(!BlockAPI::event_reduces_listening_name(
                &event, &longer, EventCodecEpoch::CostV2,
            ).unwrap());
        }
        prop_assert_eq!(event.to_proto().encode_to_vec(), before);
    }

    #[test]
    fn generated_resting_listening_epoch_refusal(
        channels in prop::collection::vec((0u8..12, any::<bool>()), 0..9),
        seed in any::<u8>(),
        peek in any::<bool>(),
    ) {
        let event = resting_event(&channels, seed, peek);
        let before = event.clone().to_proto().encode_to_vec();
        let query: Vec<_> = channels.iter().copied().map(channel).collect();
        for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1] {
            let error = BlockAPI::event_reduces_listening_name(&event, &query, epoch).unwrap_err();
            prop_assert_eq!(error.to_string(), "resting COMM is not active in this event codec epoch");
        }
        prop_assert!(BlockAPI::event_reduces_listening_name(
            &event, &query, EventCodecEpoch::CostV2,
        ).unwrap());
        prop_assert_eq!(event.to_proto().encode_to_vec(), before);
    }

    #[test]
    fn generated_listening_historical_compatibility(
        identities in prop::collection::vec((0u8..12, any::<bool>()), 1..9),
        query in prop::collection::vec((0u8..16, any::<bool>()), 0..10),
        seed in any::<u8>(),
        peek in any::<bool>(),
    ) {
        for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1, EventCodecEpoch::CostV2] {
            let identities: Vec<_> = identities.iter().map(|&(id, cost)| {
                (id, cost && epoch != EventCodecEpoch::Legacy)
            }).collect();
            let query: Vec<_> = query.iter().map(|&(id, cost)| {
                (id, cost && epoch != EventCodecEpoch::Legacy)
            }).collect();
            let events = historical_events(&identities, epoch, seed, peek);
            let query_values: Vec<_> = query.iter().copied().map(channel).collect();
            let mut expected_group = identities.clone();
            let mut query_group = query.clone();
            expected_group.sort();
            query_group.sort();
            let group_matches = expected_group == query_group;
            let expected = [
                query == vec![identities[0]],
                group_matches,
                group_matches || (query.len() == 1 && identities.contains(&query[0])),
            ];
            for (event, expected) in events.iter().zip(expected) {
                let before = event.clone().to_proto().encode_to_vec();
                prop_assert_eq!(BlockAPI::event_reduces_listening_name(event, &query_values, epoch).unwrap(), expected);
                prop_assert!(!BlockAPI::event_reduces_listening_name(event, &[channel((240, false))], epoch).unwrap());
                prop_assert_eq!(event.clone().to_proto().encode_to_vec(), before);
            }
            prop_assert!(BlockAPI::event_reduces_listening_name(&events[0], &[channel(identities[0])], epoch).unwrap());
            let reversed: Vec<_> = identities.iter().rev().copied().map(channel).collect();
            for event in &events[1..] {
                prop_assert!(BlockAPI::event_reduces_listening_name(event, &reversed, epoch).unwrap());
            }
            for identity in &identities {
                prop_assert!(BlockAPI::event_reduces_listening_name(&events[2], &[channel(*identity)], epoch).unwrap());
            }
        }
    }

    #[test]
    fn generated_listening_scan_preserves_first_match(
        identity in 0u8..200,
        seed in any::<u8>(),
        peek in any::<bool>(),
    ) {
        let query = channel((identity, false));
        let Event::RestingComm(resting) = resting_event(&[(identity, false)], seed, peek) else {
            unreachable!()
        };
        let [matching, _, _] = historical_events(
            &[(identity, false)], EventCodecEpoch::Legacy, seed, peek,
        );
        let resting = Event::RestingComm(resting);
        let mut block = models::rust::block_implicits::get_random_block_default();
        replace_log(&mut block, vec![matching.clone(), resting.clone()]);
        prop_assert!(BlockAPI::is_listening_name_reduced(
            &block, &[query.clone()], EventCodecEpoch::Legacy,
        ).unwrap());
        prop_assert!(BlockAPI::is_listening_name_reduced(
            &block, &[channel((240, false))], EventCodecEpoch::Legacy,
        ).is_err());
        replace_log(&mut block, vec![resting, matching]);
        prop_assert!(BlockAPI::is_listening_name_reduced(
            &block, &[query.clone()], EventCodecEpoch::Legacy,
        ).is_err());
        prop_assert!(BlockAPI::is_listening_name_reduced(
            &block, &[query.clone()], EventCodecEpoch::CostV2,
        ).unwrap());
        block.body.deploys.clear();
        prop_assert!(!BlockAPI::is_listening_name_reduced(
            &block, &[query], EventCodecEpoch::Legacy,
        ).unwrap());
    }
}

#[tokio::test]
async fn listening_callers_use_adopted_epoch_and_propagate_query_refusal() {
    use std::sync::Arc;

    use models::rhoapi::tagged_continuation::TaggedCont;
    use models::rhoapi::{BindPattern, ListParWithRandom, ParWithRandom, TaggedContinuation};
    use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleV1};
    use rholang::rust::interpreter::accounting::native_phlo_rules::{
        native_resource_compatibility_rule, NativePhloDimension,
    };
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use rspace_plus_plus::rspace::hot_store_action::{
        HotStoreAction, InsertAction, InsertContinuations, InsertData, InsertJoins,
    };
    use rspace_plus_plus::rspace::internal::{Datum, WaitingContinuation};

    use crate::rust::casper::test_helpers::TestCasperWithSnapshot;
    use crate::rust::casper::CasperShardConf;
    use crate::rust::genesis::genesis::Genesis;
    use crate::rust::test_utils::util::genesis_builder::GenesisBuilder;
    use crate::rust::test_utils::util::rholang::resources::mk_runtime_manager;
    use crate::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy;

    let manager = Arc::new(mk_runtime_manager("resting-listening-query", None).await);
    let (_, _, mut parameters) =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    parameters.version = 7;
    parameters.proof_of_stake.min_phlo_price = 1;
    let identities: [&[u8]; 4] = [b"compute", b"introduction", b"transfer", b"trace"];
    let schedule = PhloScheduleV1 {
        protocol_version: 7,
        network: b"test",
        shard: parameters.shard_id.as_bytes(),
        settlement_asset: b"REV",
        settlement_unit: b"atomic-REV",
        decimal_scale: u8::try_from(parameters.native_token_decimals).unwrap(),
        classes: NativePhloDimension::ALL
            .into_iter()
            .zip(identities)
            .map(|(dimension, identity)| dimension.resource_class(identity, 1))
            .collect(),
        actual_price: 2,
        compatibility_rule: native_resource_compatibility_rule(),
    };
    let record = PhloGenesisPolicy::from_schedule(&schedule)
        .unwrap()
        .with_offered_funded_active();
    let genesis = Genesis::create_genesis_block_with_policy(&manager, &parameters, Some(&record))
        .await
        .unwrap();
    let mut configuration = CasperShardConf::new();
    configuration.casper_version = parameters.version;
    configuration.min_phlo_price = parameters.proof_of_stake.min_phlo_price;
    configuration.shard_name = parameters.shard_id.clone();
    let adopted = AdoptedResourcePolicy::load(&manager, &genesis, &configuration)
        .await
        .unwrap();
    assert_eq!(adopted.event_codec_epoch(), EventCodecEpoch::CostV2);
    let active = TestCasperWithSnapshot::new(
        TestCasperWithSnapshot::create_empty_snapshot(),
        genesis.clone(),
    )
    .with_adopted_policy(adopted);
    let legacy = TestCasperWithSnapshot::new(
        TestCasperWithSnapshot::create_empty_snapshot(),
        genesis.clone(),
    );
    let mut block = genesis;
    replace_log(&mut block, vec![resting_event(
        &[(1, true), (2, false)],
        3,
        false,
    )]);
    let channels = vec![channel((1, true)), channel((2, false))];
    let datum_value = channel((90, false));
    let body = channel((91, false));
    let patterns = vec![
        BindPattern {
            patterns: vec![channel((92, false))],
            ..Default::default()
        },
        BindPattern {
            patterns: vec![channel((93, false))],
            ..Default::default()
        },
    ];
    let continuation = TaggedContinuation {
        tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
            body: Some(body.clone()),
            random_state: Vec::new(),
        })),
        ..Default::default()
    };
    let datum = Datum::create_for_epoch(
        EventCodecEpoch::CostV2,
        &channels[0],
        ListParWithRandom {
            pars: vec![datum_value.clone()],
            ..Default::default()
        },
        false,
    )
    .unwrap();
    let waiter = WaitingContinuation::create_for_epoch(
        EventCodecEpoch::CostV2,
        &channels,
        &patterns,
        &continuation,
        false,
        Default::default(),
    )
    .unwrap();
    let history = manager
        .get_history_repo()
        .reset(&Blake2b256Hash::from_bytes_prost(
            &block.body.state.post_state_hash,
        ))
        .unwrap()
        .checkpoint_for_epoch(EventCodecEpoch::CostV2, vec![
            HotStoreAction::Insert(InsertAction::InsertData(InsertData {
                channel: channels[0].clone(),
                data: vec![datum],
            })),
            HotStoreAction::Insert(InsertAction::InsertContinuations(InsertContinuations {
                channels: channels.clone(),
                continuations: vec![waiter],
            })),
            HotStoreAction::Insert(InsertAction::InsertJoins(InsertJoins {
                channel: channels[0].clone(),
                joins: vec![channels.clone()],
            })),
            HotStoreAction::Insert(InsertAction::InsertJoins(InsertJoins {
                channel: channels[1].clone(),
                joins: vec![channels.clone()],
            })),
        ])
        .unwrap();
    block.body.state.post_state_hash = history.root().to_bytes_prost();
    let data = BlockAPI::get_data_with_block_info(
        &active,
        Arc::clone(&manager),
        &channels[0],
        &block,
        false,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(data.post_block_data, vec![datum_value]);
    let continuations = BlockAPI::get_continuations_with_block_info(
        &active,
        Arc::clone(&manager),
        &channels,
        &block,
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(continuations.post_block_continuations.len(), 1);
    assert_eq!(
        continuations.post_block_continuations[0].post_block_patterns,
        patterns
    );
    assert_eq!(
        continuations.post_block_continuations[0].post_block_continuation,
        Some(body)
    );
    assert!(manager
        .get_data(block.body.state.post_state_hash.clone(), &channels[0])
        .await
        .is_err());
    assert!(manager
        .get_continuation(block.body.state.post_state_hash.clone(), channels)
        .await
        .is_err());
    let query = channel((240, true));
    assert!(BlockAPI::get_data_with_block_info(
        &active,
        Arc::clone(&manager),
        &query,
        &block,
        false,
    )
    .await
    .unwrap()
    .is_none());
    assert!(BlockAPI::get_continuations_with_block_info(
        &active,
        Arc::clone(&manager),
        &[query.clone()],
        &block,
    )
    .await
    .unwrap()
    .is_none());
    assert_eq!(
        BlockAPI::get_data_with_block_info(&legacy, Arc::clone(&manager), &query, &block, false,)
            .await
            .unwrap_err()
            .to_string(),
        "resting COMM is not active in this event codec epoch"
    );
    assert_eq!(
        BlockAPI::get_continuations_with_block_info(&legacy, manager, &[query], &block,)
            .await
            .unwrap_err()
            .to_string(),
        "resting COMM is not active in this event codec epoch"
    );
}
