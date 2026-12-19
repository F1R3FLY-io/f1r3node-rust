// See casper/src/main/scala/coop/rchain/casper/util/EventConverter.scala

use models::rust::casper::protocol::casper_message::{
    CommEvent, ConsumeEvent, Event, GuardChargeEvent, Peek, ProduceEvent,
};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::trace::event::{
    Consume, Event as RspaceEvent, GuardCharge, IOEvent, Produce, COMM as RspaceComm,
};

fn to_casper_charges(charges: &[GuardCharge]) -> Vec<GuardChargeEvent> {
    charges
        .iter()
        .map(|charge| GuardChargeEvent {
            receive: charge.receive.to_bytes_prost(),
            phlo: charge.phlo,
            starved: charge.starved,
        })
        .collect()
}

fn to_rspace_charges(charges: &[GuardChargeEvent]) -> Vec<GuardCharge> {
    charges
        .iter()
        .map(|charge| GuardCharge {
            receive: Blake2b256Hash::from_bytes_prost(&charge.receive),
            phlo: charge.phlo,
            starved: charge.starved,
        })
        .collect()
}

pub fn to_casper_event(event: RspaceEvent) -> Event {
    match event {
        RspaceEvent::Comm(RspaceComm {
            consume,
            produces,
            peeks,
            times_repeated,
        }) => Event::Comm(CommEvent {
            consume: ConsumeEvent {
                guard_charges: vec![],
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
                    guard_charges: vec![],
                    channels_hash: p.channel_hash.to_bytes_prost(),
                    hash: p.hash.to_bytes_prost(),
                    persistent: p.persistent,
                    times_repeated: *times_repeated
                        .get(&p)
                        .expect("a COMM counts every produce it lists"),
                    is_deterministic: p.is_deterministic,
                    output_value: p.output_value.clone().into_iter().map(Into::into).collect(),
                    failed: p.failed,
                })
                .collect(),
            peeks: peeks.iter().map(|p| Peek { channel_index: *p }).collect(),
        }),

        RspaceEvent::IoEvent(ioevent) => match ioevent {
            IOEvent::Produce(produce) => Event::Produce(ProduceEvent {
                guard_charges: to_casper_charges(&produce.guard_charges),
                channels_hash: produce.channel_hash.to_bytes_prost(),
                hash: produce.hash.to_bytes_prost(),
                persistent: produce.persistent,
                times_repeated: 0,
                is_deterministic: produce.is_deterministic,
                output_value: produce.output_value.into_iter().map(Into::into).collect(),
                failed: produce.failed,
            }),

            IOEvent::Consume(consume) => Event::Consume(ConsumeEvent {
                guard_charges: to_casper_charges(&consume.guard_charges),
                channels_hashes: consume
                    .channel_hashes
                    .iter()
                    .map(|h| h.to_bytes_prost())
                    .collect(),
                hash: consume.hash.to_bytes_prost(),
                persistent: consume.persistent,
            }),
        },
    }
}

pub fn to_rspace_event(event: &Event) -> RspaceEvent {
    match event {
        Event::Produce(produce_event) => RspaceEvent::IoEvent(IOEvent::Produce(Produce {
            guard_charges: to_rspace_charges(&produce_event.guard_charges),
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
            guard_charges: to_rspace_charges(&consume_event.guard_charges),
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
                guard_charges: vec![],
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
                    guard_charges: vec![],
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
    }
}

#[cfg(test)]
mod guard_charge_tests {
    use prost::Message;

    use super::*;

    fn hash(byte: u8) -> Blake2b256Hash { Blake2b256Hash::from_bytes(vec![byte; 32]) }

    fn charges() -> Vec<GuardCharge> {
        vec![
            GuardCharge {
                receive: hash(7),
                phlo: 41,
                starved: false,
            },
            GuardCharge {
                receive: hash(8),
                phlo: 5,
                starved: true,
            },
        ]
    }

    fn arrivals(charges: Vec<GuardCharge>) -> Vec<RspaceEvent> {
        let mut produce = Produce::new(hash(1), hash(2), false);
        produce.guard_charges = charges.clone();
        let consume = Consume {
            channel_hashes: vec![hash(1)],
            hash: hash(3),
            persistent: false,
            guard_charges: charges,
        };
        vec![
            RspaceEvent::IoEvent(IOEvent::Produce(produce)),
            RspaceEvent::IoEvent(IOEvent::Consume(consume)),
        ]
    }

    fn charges_of(event: &RspaceEvent) -> Vec<GuardCharge> {
        match event {
            RspaceEvent::IoEvent(IOEvent::Produce(produce)) => produce.guard_charges.clone(),
            RspaceEvent::IoEvent(IOEvent::Consume(consume)) => consume.guard_charges.clone(),
            RspaceEvent::Comm(_) => vec![],
        }
    }

    #[test]
    fn the_record_of_an_arrival_survives_the_block_format() {
        for event in arrivals(charges()) {
            let bytes = to_casper_event(event).to_proto().encode_to_vec();
            let proto = models::casper::EventProto::decode(bytes.as_slice()).unwrap();
            let back = to_rspace_event(&Event::from_proto(proto).unwrap());
            assert_eq!(charges_of(&back), charges());
        }
    }

    #[test]
    fn an_arrival_without_guard_work_keeps_its_bytes() {
        for (with, without) in arrivals(charges()).into_iter().zip(arrivals(vec![])) {
            let recorded = to_casper_event(with).to_proto().encode_to_vec();
            let plain = to_casper_event(without.clone()).to_proto();
            let mut legacy = plain.clone();
            match legacy.event_instance.as_mut().unwrap() {
                models::casper::event_proto::EventInstance::Produce(p) => p.guard_charges.clear(),
                models::casper::event_proto::EventInstance::Consume(c) => c.guard_charges.clear(),
                models::casper::event_proto::EventInstance::Comm(_) => {}
            }
            assert_eq!(plain.encode_to_vec(), legacy.encode_to_vec());
            assert!(plain.encode_to_vec().len() < recorded.len());
        }
    }

    #[test]
    fn the_record_is_not_part_of_what_makes_two_arrivals_the_same() {
        for (with, without) in arrivals(charges()).into_iter().zip(arrivals(vec![])) {
            assert_eq!(with, without);
        }
    }
}

