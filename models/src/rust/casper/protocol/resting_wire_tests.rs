use proptest::prelude::*;

use super::*;

fn produce() -> impl Strategy<Value = ProduceEvent> {
    (
        proptest::collection::vec(any::<u8>(), 0..=40),
        proptest::collection::vec(any::<u8>(), 0..=40),
        any::<bool>(),
        any::<i32>(),
        any::<bool>(),
        proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..=16), 0..=4),
        any::<bool>(),
    )
        .prop_map(
            |(channel, hash, persistent, times_repeated, is_deterministic, output, failed)| {
                ProduceEvent {
                    channels_hash: channel.into(),
                    hash: hash.into(),
                    persistent,
                    times_repeated,
                    is_deterministic,
                    output_value: output.into_iter().map(Into::into).collect(),
                    failed,
                }
            },
        )
}

fn store_index() -> impl Strategy<Value = u64> {
    prop_oneof![Just(0), Just(i32::MAX as u64), 0..=i32::MAX as u64]
}

pub(crate) fn resting_event() -> impl Strategy<Value = RestingCommEvent> {
    (
        any::<[u8; 32]>(),
        any::<bool>(),
        store_index(),
        proptest::collection::vec((produce(), store_index(), any::<bool>()), 2..=12),
    )
        .prop_map(|(hash, persistent, continuation_index, rows)| {
            let mut ordered_produces = Vec::new();
            let mut ordered_data_indices = Vec::new();
            let mut peeks = Vec::new();
            for (index, (mut producer, data_index, peek)) in rows.into_iter().enumerate() {
                let mut channel = producer.channels_hash.to_vec();
                channel.resize(32, 0);
                producer.channels_hash = channel.into();
                let mut hash = producer.hash.to_vec();
                hash.resize(32, 0);
                producer.hash = hash.into();
                producer.times_repeated = 0;
                ordered_produces.push(producer);
                ordered_data_indices.push(data_index);
                if peek {
                    peeks.push(Peek {
                        channel_index: index as i32,
                    });
                }
            }
            RestingCommEvent {
                consume: ConsumeEvent {
                    channels_hashes: ordered_produces
                        .iter()
                        .map(|p| p.channels_hash.clone())
                        .collect(),
                    hash: hash.to_vec().into(),
                    persistent,
                },
                continuation_index,
                ordered_produces,
                ordered_data_indices,
                peeks,
            }
        })
}

#[test]
fn historical_event_wire_goldens() {
    let produce = ProduceEvent {
        channels_hash: vec![1].into(),
        hash: vec![2].into(),
        persistent: true,
        times_repeated: 3,
        is_deterministic: true,
        output_value: vec![vec![4, 5].into(), Vec::new().into()],
        failed: true,
    };
    let consume = ConsumeEvent {
        channels_hashes: vec![vec![1].into(), vec![1].into()],
        hash: vec![2].into(),
        persistent: true,
    };
    let comm = CommEvent {
        consume: consume.clone(),
        produces: vec![produce.clone(), produce.clone()],
        peeks: vec![Peek { channel_index: 0 }, Peek { channel_index: 2 }],
    };
    for (event, hex) in [
        (Event::Produce(produce), "0a140a01011201021801200328013202040532003801"),
        (Event::Consume(consume), "120b0a01010a01011201021801"),
        (Event::Comm(comm), "1a3f0a0b0a01010a0101120102180112140a0101120102180120032801320204053200380112140a010112010218012003280132020405320038011a001a020802"),
    ] {
        let expected = hex::decode(hex).unwrap();
        assert_eq!(event.to_proto().encode_to_vec(), expected);
        assert_eq!(Event::from_proto(EventProto::decode(expected.as_slice()).unwrap()).unwrap(), event);
    }
}

#[test]
fn resting_wire_accepts_empty_roster_and_maximum_store_address() {
    let event = Event::RestingComm(RestingCommEvent {
        consume: ConsumeEvent {
            channels_hashes: Vec::new(),
            hash: vec![0; 32].into(),
            persistent: false,
        },
        continuation_index: i32::MAX as u64,
        ordered_produces: Vec::new(),
        ordered_data_indices: Vec::new(),
        peeks: Vec::new(),
    });
    let bytes = event.to_proto().encode_to_vec();
    assert_eq!(bytes[0], 0x22);
    assert_eq!(
        Event::from_proto(EventProto::decode(bytes.as_slice()).unwrap()).unwrap(),
        event
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn resting_wire_preserves_every_field(event in resting_event()) {
        prop_assert!(event.validate().is_ok());
        let expected = Event::RestingComm(event);
        let bytes = expected.to_proto().encode_to_vec();
        prop_assert_eq!(bytes[0], 0x22);
        let proto = EventProto::decode(bytes.as_slice()).unwrap();
        prop_assert!(matches!(&proto.event_instance, Some(event_proto::EventInstance::RestingComm(_))));
        let decoded = Event::from_proto(proto).unwrap();
        prop_assert_eq!(&decoded, &expected);
        prop_assert_eq!(decoded.to_proto().encode_to_vec(), bytes);
    }

    #[test]
    fn resting_wire_preserves_repeated_channels_and_permutation_identity(
        mut event in resting_event(),
        left in store_index(),
        right in store_index(),
    ) {
        prop_assume!(left != right);
        let channel = event.ordered_produces[0].channels_hash.clone();
        for producer in &mut event.ordered_produces {
            producer.channels_hash = channel.clone();
        }
        event.consume.channels_hashes.fill(channel);
        event.ordered_data_indices[0] = left;
        event.ordered_data_indices[1] = right;
        let bytes = Event::RestingComm(event.clone()).to_proto().encode_to_vec();
        event.ordered_data_indices.swap(0, 1);
        let reversed = Event::RestingComm(event);
        let reversed_bytes = reversed.to_proto().encode_to_vec();
        prop_assert_ne!(&bytes, &reversed_bytes);
        prop_assert_eq!(Event::from_proto(EventProto::decode(reversed_bytes.as_slice()).unwrap()).unwrap(), reversed);
    }

    #[test]
    fn resting_wire_rejects_malformed_addresses(
        event in resting_event(),
        overflow in (i32::MAX as u64 + 1)..=u64::MAX,
        wrong_hash_size in (0usize..=64).prop_filter("noncanonical hash width", |n| *n != 32),
        nonzero_repetition in any::<i32>().prop_filter("nonzero repetition", |n| *n != 0),
    ) {
        let original = event.to_proto();
        let mut malformed = Vec::new();
        let mut wire = original.clone();
        wire.consume = None;
        malformed.push(wire);
        let mut wire = original.clone();
        wire.ordered_data_indices.pop();
        malformed.push(wire);
        let mut wire = original.clone();
        wire.ordered_produces.pop();
        malformed.push(wire);
        let mut wire = original.clone();
        wire.consume.as_mut().unwrap().channels_hashes.pop();
        malformed.push(wire);
        let mut wire = original.clone();
        wire.continuation_index = overflow;
        malformed.push(wire);
        let mut wire = original.clone();
        wire.ordered_data_indices[0] = overflow;
        malformed.push(wire);
        let mut wire = original.clone();
        wire.consume.as_mut().unwrap().hash = vec![0; wrong_hash_size].into();
        malformed.push(wire);
        let mut wire = original.clone();
        wire.consume.as_mut().unwrap().channels_hashes[0] = vec![0; wrong_hash_size].into();
        malformed.push(wire);
        let mut wire = original.clone();
        wire.ordered_produces[0].hash = vec![0; wrong_hash_size].into();
        malformed.push(wire);
        let mut wire = original.clone();
        wire.ordered_produces[0].channels_hash = vec![0; wrong_hash_size].into();
        malformed.push(wire);
        let mut wire = original.clone();
        wire.ordered_produces[0].times_repeated = nonzero_repetition;
        malformed.push(wire);
        for peeks in [vec![-1], vec![event.ordered_produces.len() as i32], vec![0, 0], vec![1, 0]] {
            let mut wire = original.clone();
            wire.peeks = peeks.into_iter().map(|channel_index| PeekProto { channel_index }).collect();
            malformed.push(wire);
        }
        for wire in malformed {
            let encoded = EventProto { event_instance: Some(event_proto::EventInstance::RestingComm(wire)) }.encode_to_vec();
            prop_assert!(Event::from_proto(EventProto::decode(encoded.as_slice()).unwrap()).is_err());
        }
        prop_assert!(RestingCommEvent::from_proto(original).is_ok());
    }

    #[test]
    fn historical_wire_roundtrip_preserves_every_field(
        producer in produce(),
        channels in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..=40), 0..=12),
        hash in proptest::collection::vec(any::<u8>(), 0..=40),
        persistent in any::<bool>(),
        producers in proptest::collection::vec(produce(), 0..=12),
        peeks in proptest::collection::vec(any::<i32>(), 0..=12),
    ) {
        let consume = ConsumeEvent {
            channels_hashes: channels.into_iter().map(Into::into).collect(),
            hash: hash.into(),
            persistent,
        };
        let comm = CommEvent {
            consume: consume.clone(),
            produces: producers,
            peeks: peeks.into_iter().map(|channel_index| Peek { channel_index }).collect(),
        };
        for (tag, event) in [(0x0a, Event::Produce(producer)), (0x12, Event::Consume(consume)), (0x1a, Event::Comm(comm))] {
            let bytes = event.to_proto().encode_to_vec();
            prop_assert_eq!(bytes[0], tag);
            let decoded = Event::from_proto(EventProto::decode(bytes.as_slice()).unwrap()).unwrap();
            prop_assert_eq!(&decoded, &event);
            prop_assert_eq!(decoded.to_proto().encode_to_vec(), bytes);
        }
    }
}
