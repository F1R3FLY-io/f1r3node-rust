// See casper/src/main/scala/coop/rchain/casper/util/EventConverter.scala

use std::sync::Arc;

use models::rust::casper::protocol::casper_message::{
    CommEvent, ConsumeEvent, Event, Peek, ProduceEvent, RestingCommEvent,
};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::EventCodecEpoch;
use rspace_plus_plus::rspace::trace::event::{
    Consume, Event as RspaceEvent, IOEvent, Produce, RestingCOMM, COMM as RspaceComm,
};

use crate::rust::errors::CasperError;

/// Legacy conversion is intentionally unable to authorize a CostV2-only
/// RestingCOMM. Production conversion supplies the adopted epoch below.
pub fn to_casper_event(event: RspaceEvent) -> Result<Event, CasperError> {
    to_casper_event_for_epoch(event, EventCodecEpoch::Legacy)
}

/// The authenticated epoch, not the event payload, chooses whether a resting
/// rendezvous may enter the deploy log.
pub fn to_casper_event_for_epoch(
    event: RspaceEvent,
    epoch: EventCodecEpoch,
) -> Result<Event, CasperError> {
    Ok(match event {
        RspaceEvent::Comm(RspaceComm {
            consume,
            produces,
            peeks,
            times_repeated,
        }) => Event::Comm(CommEvent {
            consume: ConsumeEvent {
                channels_hashes: consume
                    .channel_hashes
                    .iter()
                    .map(|h| h.to_bytes_prost())
                    .collect(),
                hash: consume.hash.to_bytes_prost(),
                persistent: consume.persistent,
            },
            produces: produces
                .into_iter()
                .map(|p| ProduceEvent {
                    channels_hash: p.channel_hash.to_bytes_prost(),
                    hash: p.hash.to_bytes_prost(),
                    persistent: p.persistent,
                    times_repeated: *times_repeated.get(&p).unwrap_or(&0),
                    is_deterministic: p.is_deterministic,
                    output_value: p.output_value.clone().into_iter().map(Into::into).collect(),
                    failed: p.failed,
                })
                .collect(),
            peeks: peeks.iter().map(|p| Peek { channel_index: *p }).collect(),
        }),

        RspaceEvent::IoEvent(ioevent) => match ioevent {
            IOEvent::Produce(produce) => Event::Produce(ProduceEvent {
                channels_hash: produce.channel_hash.to_bytes_prost(),
                hash: produce.hash.to_bytes_prost(),
                persistent: produce.persistent,
                times_repeated: 0,
                is_deterministic: produce.is_deterministic,
                output_value: produce.output_value.into_iter().map(Into::into).collect(),
                failed: produce.failed,
            }),

            IOEvent::Consume(consume) => Event::Consume(ConsumeEvent {
                channels_hashes: consume
                    .channel_hashes
                    .iter()
                    .map(|h| h.to_bytes_prost())
                    .collect(),
                hash: consume.hash.to_bytes_prost(),
                persistent: consume.persistent,
            }),
        },
        RspaceEvent::RestingComm(resting) => {
            if epoch != EventCodecEpoch::CostV2 {
                return Err(CasperError::RuntimeError(
                    "RestingCOMM requires the versioned CostV2 deploy-log codec".to_string(),
                ));
            }
            let event = RestingCommEvent {
                consume: ConsumeEvent {
                    channels_hashes: resting
                        .consume
                        .channel_hashes
                        .iter()
                        .map(|h| h.to_bytes_prost())
                        .collect(),
                    hash: resting.consume.hash.to_bytes_prost(),
                    persistent: resting.consume.persistent,
                },
                continuation_index: u64::try_from(resting.continuation_index).map_err(|_| {
                    CasperError::RuntimeError("resting continuation index is negative".to_string())
                })?,
                ordered_produces: resting
                    .ordered_produces
                    .iter()
                    .map(|p| ProduceEvent {
                        channels_hash: p.channel_hash.to_bytes_prost(),
                        hash: p.hash.to_bytes_prost(),
                        persistent: p.persistent,
                        times_repeated: 0,
                        is_deterministic: p.is_deterministic,
                        output_value: p.output_value.iter().cloned().map(Into::into).collect(),
                        failed: p.failed,
                    })
                    .collect(),
                ordered_data_indices: resting
                    .ordered_data_indices
                    .iter()
                    .map(|index| {
                        u64::try_from(*index).map_err(|_| {
                            CasperError::RuntimeError("resting data index is negative".to_string())
                        })
                    })
                    .collect::<Result<Vec<_>, _>>()?,
                peeks: resting
                    .peeks
                    .iter()
                    .map(|index| Peek {
                        channel_index: *index,
                    })
                    .collect(),
            };
            event.validate().map_err(CasperError::RuntimeError)?;
            Event::RestingComm(event)
        }
    })
}

pub fn to_rspace_event(event: &Event) -> Result<RspaceEvent, CasperError> {
    to_rspace_event_for_epoch(event, EventCodecEpoch::Legacy)
}

pub fn to_rspace_event_for_epoch(
    event: &Event,
    epoch: EventCodecEpoch,
) -> Result<RspaceEvent, CasperError> {
    Ok(match event {
        Event::Produce(produce_event) => RspaceEvent::IoEvent(IOEvent::Produce(Produce {
            channel_hash: Blake2b256Hash::from_bytes_prost(&produce_event.channels_hash),
            hash: Blake2b256Hash::from_bytes_prost(&produce_event.hash),
            persistent: produce_event.persistent,
            is_deterministic: produce_event.is_deterministic,
            output_value: produce_event
                .output_value
                .clone()
                .into_iter()
                .map(|v| v.into())
                .collect(),
            failed: produce_event.failed,
        })),

        Event::Consume(consume_event) => RspaceEvent::IoEvent(IOEvent::Consume(Consume {
            channel_hashes: consume_event
                .channels_hashes
                .iter()
                .map(|h| Blake2b256Hash::from_bytes_prost(h))
                .collect(),
            hash: Blake2b256Hash::from_bytes_prost(&consume_event.hash),
            persistent: consume_event.persistent,
        })),

        Event::Comm(comm_event) => {
            let rspace_consume = Consume {
                channel_hashes: comm_event
                    .consume
                    .channels_hashes
                    .iter()
                    .map(|h| Blake2b256Hash::from_bytes_prost(h))
                    .collect(),
                hash: Blake2b256Hash::from_bytes_prost(&comm_event.consume.hash),
                persistent: comm_event.consume.persistent,
            };

            let mut produces = Vec::new();
            let mut times_repeated = std::collections::BTreeMap::new();

            for produce in &comm_event.produces {
                let rspace_produce = Produce {
                    channel_hash: Blake2b256Hash::from_bytes_prost(&produce.channels_hash),
                    hash: Blake2b256Hash::from_bytes_prost(&produce.hash),
                    persistent: produce.persistent,
                    is_deterministic: produce.is_deterministic,
                    output_value: produce
                        .output_value
                        .clone()
                        .into_iter()
                        .map(Into::into)
                        .collect(),
                    failed: produce.failed,
                };
                times_repeated.insert(rspace_produce.clone(), produce.times_repeated);
                produces.push(rspace_produce);
            }

            produces.sort_by(|a, b| {
                a.channel_hash
                    .cmp(&b.channel_hash)
                    .then_with(|| a.hash.cmp(&b.hash))
                    .then_with(|| a.persistent.cmp(&b.persistent))
            });

            let peeks: std::collections::BTreeSet<_> =
                comm_event.peeks.iter().map(|p| p.channel_index).collect();

            RspaceEvent::Comm(RspaceComm {
                consume: rspace_consume,
                produces,
                peeks,
                times_repeated,
            })
        }
        Event::RestingComm(resting) => {
            if epoch != EventCodecEpoch::CostV2 {
                return Err(CasperError::RuntimeError(
                    "RestingCOMM requires the versioned CostV2 deploy-log codec".to_string(),
                ));
            }
            resting.validate().map_err(CasperError::RuntimeError)?;
            let continuation_index = i32::try_from(resting.continuation_index).map_err(|_| {
                CasperError::RuntimeError("resting continuation index overflows".to_string())
            })?;
            let ordered_data_indices = resting
                .ordered_data_indices
                .iter()
                .map(|index| {
                    i32::try_from(*index).map_err(|_| {
                        CasperError::RuntimeError("resting data index overflows".to_string())
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            RspaceEvent::RestingComm(Arc::new(RestingCOMM {
                consume: Consume {
                    channel_hashes: resting
                        .consume
                        .channels_hashes
                        .iter()
                        .map(Blake2b256Hash::from_bytes_prost)
                        .collect(),
                    hash: Blake2b256Hash::from_bytes_prost(&resting.consume.hash),
                    persistent: resting.consume.persistent,
                },
                continuation_index,
                ordered_produces: resting
                    .ordered_produces
                    .iter()
                    .map(|p| Produce {
                        channel_hash: Blake2b256Hash::from_bytes_prost(&p.channels_hash),
                        hash: Blake2b256Hash::from_bytes_prost(&p.hash),
                        persistent: p.persistent,
                        is_deterministic: p.is_deterministic,
                        output_value: p.output_value.iter().cloned().map(Into::into).collect(),
                        failed: p.failed,
                    })
                    .collect(),
                ordered_data_indices,
                peeks: resting
                    .peeks
                    .iter()
                    .map(|peek| peek.channel_index)
                    .collect(),
            }))
        }
    })
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};
    use std::sync::Arc;

    use models::casper::{event_proto, EventProto};
    use proptest::prelude::*;
    use prost::Message;
    use rspace_plus_plus::rspace::trace::event::RestingCOMM;

    use super::*;

    fn store_index() -> impl Strategy<Value = i32> {
        prop_oneof![Just(0), Just(i32::MAX), 0..=i32::MAX]
    }

    fn producer() -> impl Strategy<Value = Produce> {
        (
            any::<[u8; 32]>(),
            any::<[u8; 32]>(),
            any::<bool>(),
            any::<bool>(),
            proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..=16), 0..=4),
            any::<bool>(),
        )
            .prop_map(
                |(channel, hash, persistent, is_deterministic, output_value, failed)| Produce {
                    channel_hash: Blake2b256Hash::from_bytes(channel.to_vec()),
                    hash: Blake2b256Hash::from_bytes(hash.to_vec()),
                    persistent,
                    is_deterministic,
                    output_value,
                    failed,
                },
            )
    }

    fn resting_source() -> impl Strategy<Value = RestingCOMM> {
        (
            any::<[u8; 32]>(),
            any::<bool>(),
            store_index(),
            proptest::collection::vec((producer(), store_index(), any::<bool>()), 2..=12),
        )
            .prop_map(|(hash, persistent, continuation_index, rows)| {
                let mut ordered_produces = Vec::with_capacity(rows.len());
                let mut ordered_data_indices = Vec::with_capacity(rows.len());
                let mut peeks = BTreeSet::new();
                for (index, (produce, data_index, peek)) in rows.into_iter().enumerate() {
                    ordered_produces.push(produce);
                    ordered_data_indices.push(data_index);
                    if peek {
                        peeks.insert(i32::try_from(index).expect("bounded bind index"));
                    }
                }
                RestingCOMM {
                    consume: Consume {
                        channel_hashes: ordered_produces
                            .iter()
                            .map(|produce| produce.channel_hash.clone())
                            .collect(),
                        hash: Blake2b256Hash::from_bytes(hash.to_vec()),
                        persistent,
                    },
                    continuation_index,
                    ordered_produces,
                    ordered_data_indices,
                    peeks,
                }
            })
    }

    fn assert_resting_payload(
        actual: &RestingCOMM,
        expected: &RestingCOMM,
    ) -> Result<(), TestCaseError> {
        prop_assert_eq!(actual, expected);
        for (actual, expected) in actual
            .ordered_produces
            .iter()
            .zip(&expected.ordered_produces)
        {
            prop_assert_eq!(actual.is_deterministic, expected.is_deterministic);
            prop_assert_eq!(&actual.output_value, &expected.output_value);
            prop_assert_eq!(actual.failed, expected.failed);
        }
        Ok(())
    }

    #[test]
    fn legacy_converter_refuses_resting_without_aliasing_comm() {
        let event = RspaceEvent::RestingComm(Arc::new(RestingCOMM {
            consume: Consume {
                channel_hashes: Vec::new(),
                hash: Blake2b256Hash::new(b"resting-waiter"),
                persistent: true,
            },
            continuation_index: 0,
            ordered_produces: Vec::new(),
            ordered_data_indices: Vec::new(),
            peeks: BTreeSet::new(),
        }));
        assert!(matches!(
            to_casper_event(event),
            Err(CasperError::RuntimeError(message)) if message.contains("versioned CostV2")
        ));
    }

    #[test]
    fn ordinary_produce_keeps_its_conversion_identity() {
        let produce = Produce::new(
            Blake2b256Hash::new(b"channel"),
            Blake2b256Hash::new(b"source"),
            false,
        );
        let original = RspaceEvent::IoEvent(IOEvent::Produce(produce));
        let encoded = to_casper_event(original.clone()).unwrap();
        assert_eq!(to_rspace_event(&encoded).unwrap(), original);
    }

    #[test]
    fn cost_v2_resting_roundtrip_preserves_ordered_store_address() {
        let channel = Blake2b256Hash::new(b"repeated-channel");
        let source = Produce::new(channel.clone(), Blake2b256Hash::new(b"datum"), false);
        let consume = Consume {
            channel_hashes: vec![channel.clone(), channel],
            hash: Blake2b256Hash::new(b"waiter"),
            persistent: true,
        };
        let resting = |indices: Vec<i32>| {
            RspaceEvent::RestingComm(Arc::new(RestingCOMM {
                consume: consume.clone(),
                continuation_index: 3,
                ordered_produces: vec![source.clone(), source.clone()],
                ordered_data_indices: indices,
                peeks: BTreeSet::from([1]),
            }))
        };
        let forward = resting(vec![1, 2]);
        let reversed = resting(vec![2, 1]);
        let encoded = to_casper_event_for_epoch(forward.clone(), EventCodecEpoch::CostV2).unwrap();
        assert_eq!(
            to_rspace_event_for_epoch(&encoded, EventCodecEpoch::CostV2).unwrap(),
            forward
        );
        assert_ne!(
            encoded.to_proto().encode_to_vec(),
            to_casper_event_for_epoch(reversed, EventCodecEpoch::CostV2)
                .unwrap()
                .to_proto()
                .encode_to_vec()
        );
        assert!(to_rspace_event_for_epoch(&encoded, EventCodecEpoch::CostV1).is_err());
    }

    #[test]
    fn resting_conversion_accepts_empty_and_maximum_store_addresses() {
        let source = RestingCOMM {
            consume: Consume {
                channel_hashes: Vec::new(),
                hash: Blake2b256Hash::new(b"empty-resting-waiter"),
                persistent: false,
            },
            continuation_index: i32::MAX,
            ordered_produces: Vec::new(),
            ordered_data_indices: Vec::new(),
            peeks: BTreeSet::new(),
        };
        let source = RspaceEvent::RestingComm(Arc::new(source));
        let encoded = to_casper_event_for_epoch(source.clone(), EventCodecEpoch::CostV2)
            .expect("maximum continuation index");
        assert_eq!(
            to_rspace_event_for_epoch(&encoded, EventCodecEpoch::CostV2)
                .expect("empty resting roster"),
            source
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn resting_conversion_preserves_full_payload_and_identity(source in resting_source()) {
            let identity = source.cost_v2_identity().expect("valid native identity");
            let source = Arc::new(source);
            let encoded = to_casper_event_for_epoch(
                RspaceEvent::RestingComm(Arc::clone(&source)), EventCodecEpoch::CostV2,
            ).expect("CostV2 conversion");
            prop_assert!(matches!(&encoded, Event::RestingComm(_)));
            let bytes = encoded.to_proto().encode_to_vec();
            let proto = EventProto::decode(bytes.as_slice()).expect("encoded event protobuf");
            prop_assert!(matches!(
                &proto.event_instance, Some(event_proto::EventInstance::RestingComm(_))
            ));
            let transported = Event::from_proto(proto).expect("valid transported event");
            prop_assert_eq!(&transported, &encoded);
            let decoded = to_rspace_event_for_epoch(&transported, EventCodecEpoch::CostV2)
                .expect("CostV2 native decode");
            let RspaceEvent::RestingComm(resting) = &decoded else {
                return Err(TestCaseError::fail("native resting event changed its variant"));
            };
            assert_resting_payload(resting, &source)?;
            prop_assert_eq!(resting.cost_v2_identity().expect("decoded identity"), identity);
            prop_assert_eq!(
                to_casper_event_for_epoch(decoded, EventCodecEpoch::CostV2)
                    .expect("native re-encoding").to_proto().encode_to_vec(),
                bytes
            );
        }

        #[test]
        fn resting_conversion_refuses_old_epochs(source in resting_source()) {
            let source = RspaceEvent::RestingComm(Arc::new(source));
            let encoded = to_casper_event_for_epoch(source.clone(), EventCodecEpoch::CostV2)
                .expect("CostV2 resting event");
            for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1] {
                prop_assert!(to_casper_event_for_epoch(source.clone(), epoch).is_err());
                prop_assert!(to_rspace_event_for_epoch(&encoded, epoch).is_err());
            }
            prop_assert!(to_casper_event(source).is_err());
            prop_assert!(to_rspace_event(&encoded).is_err());
        }

        #[test]
        fn resting_conversion_preserves_duplicate_rows_and_index_order(
            mut source in resting_source(),
            left in store_index(),
            right in store_index(),
        ) {
            prop_assume!(left != right);
            let duplicate = source.ordered_produces[0].clone();
            source.consume.channel_hashes.fill(duplicate.channel_hash.clone());
            source.ordered_produces.fill(duplicate);
            source.ordered_data_indices[0] = left;
            source.ordered_data_indices[1] = right;
            let forward = to_casper_event_for_epoch(
                RspaceEvent::RestingComm(Arc::new(source.clone())), EventCodecEpoch::CostV2,
            ).expect("duplicate ordered rows");
            source.ordered_data_indices.swap(0, 1);
            let reversed = to_casper_event_for_epoch(
                RspaceEvent::RestingComm(Arc::new(source.clone())), EventCodecEpoch::CostV2,
            ).expect("reversed ordered indices");
            prop_assert_ne!(forward.to_proto().encode_to_vec(), reversed.to_proto().encode_to_vec());
            let RspaceEvent::RestingComm(decoded) =
                to_rspace_event_for_epoch(&reversed, EventCodecEpoch::CostV2)
                    .expect("reversed native decode")
            else {
                return Err(TestCaseError::fail("resting event changed its variant"));
            };
            assert_resting_payload(&decoded, &source)?;
        }

        #[test]
        fn resting_conversion_rejects_invalid_native_and_wire_addresses(
            source in resting_source(),
            negative in i32::MIN..0,
            overflow in (i32::MAX as u64 + 1)..=u64::MAX,
        ) {
            let mut negative_continuation = source.clone();
            negative_continuation.continuation_index = negative;
            let mut negative_data = source.clone();
            negative_data.ordered_data_indices[0] = negative;
            let mut wrong_arity = source.clone();
            wrong_arity.ordered_data_indices.pop();
            let mut negative_peek = source.clone();
            negative_peek.peeks.insert(negative);
            for malformed in [negative_continuation, negative_data, wrong_arity, negative_peek] {
                prop_assert!(to_casper_event_for_epoch(
                    RspaceEvent::RestingComm(Arc::new(malformed)), EventCodecEpoch::CostV2,
                ).is_err());
            }

            let Event::RestingComm(wire) = to_casper_event_for_epoch(
                RspaceEvent::RestingComm(Arc::new(source)), EventCodecEpoch::CostV2,
            ).expect("valid wire source") else {
                return Err(TestCaseError::fail("resting event changed its variant"));
            };
            let mut overflowing_continuation = wire.clone();
            overflowing_continuation.continuation_index = overflow;
            let mut overflowing_data = wire.clone();
            overflowing_data.ordered_data_indices[0] = overflow;
            let mut repeated_producer = wire.clone();
            repeated_producer.ordered_produces[0].times_repeated = 1;
            let mut malformed_hash = wire.clone();
            malformed_hash.consume.hash = vec![0; 31].into();
            let mut duplicate_peek = wire;
            duplicate_peek.peeks = vec![Peek { channel_index: 0 }, Peek { channel_index: 0 }];
            for malformed in [
                overflowing_continuation, overflowing_data, repeated_producer,
                malformed_hash, duplicate_peek,
            ] {
                prop_assert!(to_rspace_event_for_epoch(
                    &Event::RestingComm(malformed), EventCodecEpoch::CostV2,
                ).is_err());
            }
        }

        #[test]
        fn historical_conversion_is_identical_across_epochs(
            source in resting_source(),
            times_repeated in 0i32..=i32::MAX,
        ) {
            let produce = source.ordered_produces[0].clone();
            let comm = RspaceComm {
                consume: source.consume.clone(),
                produces: source.ordered_produces,
                peeks: source.peeks,
                times_repeated: BTreeMap::from([(produce.clone(), times_repeated)]),
            };
            for original in [
                RspaceEvent::IoEvent(IOEvent::Produce(produce)),
                RspaceEvent::IoEvent(IOEvent::Consume(source.consume)),
                RspaceEvent::Comm(comm),
            ] {
                let legacy = to_casper_event(original.clone()).expect("historical encoding");
                let legacy_native = to_rspace_event(&legacy).expect("historical native decode");
                let legacy_normalized = to_casper_event(legacy_native)
                    .expect("historical native re-encoding");
                for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1, EventCodecEpoch::CostV2] {
                    let encoded = to_casper_event_for_epoch(original.clone(), epoch)
                        .expect("historical epoch encoding");
                    prop_assert_eq!(&encoded, &legacy);
                    let decoded = to_rspace_event_for_epoch(&encoded, epoch)
                        .expect("historical epoch decode");
                    prop_assert_eq!(
                        to_casper_event_for_epoch(decoded, epoch)
                            .expect("historical epoch re-encoding"),
                        legacy_normalized.clone()
                    );
                }
            }
        }
    }
}
