use casper::rust::block_status::InvalidBlock;
use casper::rust::util::event_converter::{to_casper_event, to_rspace_event};
use casper::rust::util::proto_util::{hash_block, hash_processed_deploy_leaf};
use casper::rust::validate::Validate;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Signed;
use models::casper::BlockMessageProto;
use models::rhoapi::PCost;
use models::rust::block_implicits::get_random_block_default;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, DeployData, Event, GuardChargeEvent, ProcessedDeploy,
};
use prost::Message;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::trace::event::{
    Consume, Event as RspaceEvent, GuardCharge, IOEvent, Produce, COMM,
};

fn played_log() -> Vec<RspaceEvent> {
    let produce = Produce::create(&"ch", &5i64, false);
    let plain = Consume::create(&vec!["ch"], &vec!["r"], &"guarded body", false);
    let consume = Consume {
        guard_charges: vec![GuardCharge {
            receive: plain.hash.clone(),
            phlo: 14,
            starved: false,
        }],
        ..plain.clone()
    };
    vec![
        RspaceEvent::IoEvent(IOEvent::Produce(produce.clone())),
        RspaceEvent::IoEvent(IOEvent::Consume(consume)),
        RspaceEvent::Comm(COMM {
            consume: plain,
            produces: vec![produce.clone()],
            peeks: Default::default(),
            times_repeated: [(produce, 0)].into_iter().collect(),
        }),
    ]
}

fn block_of(log: Vec<Event>) -> BlockMessage {
    let (secret, _) = Secp256k1.new_key_pair();
    let data = DeployData {
        term: r#"new ch in { ch!(5) | for (@r <- ch where r > 2) { Nil } }"#.to_string(),
        time_stamp: 1,
        phlo_price: (1).into(),
        phlo_limit: 100_000,
        valid_after_block_number: 0,
        shard_id: "test-shard".to_string(),
        expiration_timestamp: None,
        parameters: vec![],
        cosignatures: Vec::new(),
        required_cosigners: Vec::new(),
    };
    let events = log.len();
    let mut block = get_random_block_default();
    block.body.deploys = vec![ProcessedDeploy {
        deploy: Signed::create(data, Secp256k1.box_clone(), secret).expect("the deploy is signed"),
        cost: PCost { cost: 719 },
        deploy_log: log,
        user_log: 0..events,
        is_failed: false,
        system_deploy_error: None,
    }];
    block.body.system_deploys = vec![];
    block.block_hash = hash_block(&block);
    block
}

fn records(log: &[Event]) -> Vec<(&'static str, Vec<GuardChargeEvent>)> {
    log.iter()
        .filter_map(|event| match event {
            Event::Produce(produce) if !produce.guard_charges.is_empty() => {
                Some(("send", produce.guard_charges.clone()))
            }
            Event::Consume(consume) if !consume.guard_charges.is_empty() => {
                Some(("receive", consume.guard_charges.clone()))
            }
            _ => None,
        })
        .collect()
}

fn with_phlo(block: &BlockMessage, phlo: i64) -> BlockMessage {
    let mut changed = block.clone();
    for event in &mut changed.body.deploys[0].deploy_log {
        if let Event::Consume(consume) = event {
            for charge in &mut consume.guard_charges {
                charge.phlo = phlo;
            }
        }
    }
    changed
}

fn with_the_record_on_the_send(block: &BlockMessage) -> BlockMessage {
    let mut changed = block.clone();
    let mut record = Vec::new();
    for event in &mut changed.body.deploys[0].deploy_log {
        if let Event::Consume(consume) = event {
            record.append(&mut consume.guard_charges);
        }
    }
    for event in &mut changed.body.deploys[0].deploy_log {
        if let Event::Produce(produce) = event {
            produce.guard_charges.append(&mut record);
        }
    }
    changed
}

fn refused(block: &BlockMessage) -> bool {
    matches!(Validate::block_hash(block), Either::Left(_))
        && Validate::block_hash_and_signature(block) == Err(InvalidBlock::InvalidBlockHash)
}

#[test]
fn the_block_message_keeps_the_record_and_its_carrier() {
    let played = played_log();
    let log: Vec<Event> = played.iter().cloned().map(to_casper_event).collect();
    let on_the_receive = records(&log);
    assert_eq!(on_the_receive.len(), 1);
    assert_eq!(on_the_receive[0].0, "receive");
    assert_eq!(on_the_receive[0].1[0].phlo, 14);

    let block = block_of(log.clone());
    let wire = block.clone().to_proto().encode_to_vec();
    let read = BlockMessage::from_proto(BlockMessageProto::decode(wire.as_slice()).unwrap())
        .expect("the block is read");
    assert_eq!(records(&read.body.deploys[0].deploy_log), on_the_receive);
    assert_eq!(hash_block(&read), block.block_hash);

    let back: Vec<RspaceEvent> = read.body.deploys[0]
        .deploy_log
        .iter()
        .map(to_rspace_event)
        .collect();
    for (before, after) in played.iter().zip(&back) {
        assert_eq!(format!("{before:?}"), format!("{after:?}"));
    }
}

#[test]
fn the_block_hash_binds_the_phlo_and_the_carrier_of_a_record() {
    let log: Vec<Event> = played_log().into_iter().map(to_casper_event).collect();
    let block = block_of(log);
    assert!(matches!(Validate::block_hash(&block), Either::Right(_)));

    let other_phlo = with_phlo(&block, 15);
    assert_eq!(
        records(&other_phlo.body.deploys[0].deploy_log)[0].1[0].phlo,
        15
    );
    assert_ne!(hash_block(&other_phlo), block.block_hash);
    assert_ne!(
        hash_processed_deploy_leaf(&other_phlo.body.deploys[0]),
        hash_processed_deploy_leaf(&block.body.deploys[0])
    );
    assert!(refused(&other_phlo));

    let other_carrier = with_the_record_on_the_send(&block);
    let moved = records(&other_carrier.body.deploys[0].deploy_log);
    assert_eq!(
        (moved.len(), moved[0].0, moved[0].1[0].phlo),
        (1, "send", 14)
    );
    assert_ne!(hash_block(&other_carrier), block.block_hash);
    assert_ne!(hash_block(&other_carrier), hash_block(&other_phlo));
    assert!(refused(&other_carrier));

    let mut starved = block.clone();
    for event in &mut starved.body.deploys[0].deploy_log {
        if let Event::Consume(consume) = event {
            consume.guard_charges[0].starved = true;
        }
    }
    assert_ne!(hash_block(&starved), block.block_hash);
    assert!(refused(&starved));

    let mut removed = block.clone();
    for event in &mut removed.body.deploys[0].deploy_log {
        if let Event::Consume(consume) = event {
            consume.guard_charges.clear();
        }
    }
    assert_ne!(hash_block(&removed), block.block_hash);
    assert!(refused(&removed));
}
