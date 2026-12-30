//! How often a space copies a datum that no one shares until a receive has it.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use serde::{Deserialize, Serialize};

static COPIES: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
struct Datum(u8);

impl Clone for Datum {
    fn clone(&self) -> Self {
        COPIES.fetch_add(1, Ordering::Relaxed);
        Datum(self.0)
    }
}

struct Any;

impl Match<u8, Datum, u8> for Any {
    fn get(&self, _: &u8, datum: &Datum) -> Option<Datum> { Some(datum.clone()) }

    fn pattern_size(&self, _: &u8) -> usize { 1 }

    fn data_size(&self, _: &Datum) -> usize { 1 }
}

#[tokio::test]
async fn a_communication_copies_its_datum_at_most_three_times() {
    let stores = InMemoryStoreManager::new().r_space_stores().await.unwrap();
    let space: RSpace<String, u8, Datum, u8> =
        RSpace::create(stores, Arc::new(Box::new(Any))).unwrap();
    let channel = || "channel".to_string();
    let receive = || space.consume(vec![channel()], vec![0], 0, false, BTreeSet::new());

    receive().await.unwrap();
    COPIES.store(0, Ordering::Relaxed);
    let sent = space.produce(channel(), Datum(1), false).await.unwrap();
    let to_a_receive = COPIES.load(Ordering::Relaxed);
    assert_eq!(sent.unwrap().1[0].matched_datum, Datum(1));

    let sent = space.produce(channel(), Datum(2), false).await.unwrap();
    assert!(sent.is_none());
    COPIES.store(0, Ordering::Relaxed);
    let received = receive().await.unwrap();
    let from_the_space = COPIES.load(Ordering::Relaxed);
    assert_eq!(received.unwrap().1[0].matched_datum, Datum(2));

    assert!(
        to_a_receive <= 3 && from_the_space <= 3,
        "{to_a_receive} copies to a receive that waits, {from_the_space} of a datum that waits"
    );
}
