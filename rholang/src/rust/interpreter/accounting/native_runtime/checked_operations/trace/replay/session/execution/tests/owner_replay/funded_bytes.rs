//! Added by the ca-canary merge of 2026-11-28 (group C, option G; C1 owner-table switch;
//! s5c-part3c-decisions.md "The funded mark at the C1 switch"): the record copies the funded byte
//! of each entry of the play binding's table, and native replay compares the recorded table, with
//! its funded bytes, to the table of its binding.

use super::*;

const C1_STORE: &str = r#"for (@x <- @"c1-in") { {% Nil %}[ w ] }"#;
const C1_RUN: &str = r#"@"c1-in"!(1)"#;
const C1_NAMES: [&str; 1] = ["c1-in"];

/// The binding of `binding`'s client lanes and purses whose table lists the entries of `binding`,
/// with the funded byte of the entry of `custody` set to `funded`.
fn with_funded_byte(
    binding: &OwnerFundingBinding,
    custody: &[u8; 32],
    funded: bool,
) -> Arc<OwnerFundingBinding> {
    let table = binding.table();
    assert!(table.get(custody).is_some(), "the table lists the purse");
    let mut entries = Vec::with_capacity(table.len());
    entries.extend(table.entries().iter().map(|(key, entry)| {
        let byte = match key == custody {
            true => funded,
            false => entry.funded,
        };
        (*key, OwnerTableEntry {
            budget: entry.budget,
            funded: byte,
        })
    }));
    Arc::new(OwnerFundingBinding::new(
        [firer().lane_hash()].into_iter().collect(),
        test_purse,
        OwnerTable::new(entries, table.room()).expect("the keys and the room of the table"),
    ))
}

#[tokio::test]
async fn the_record_carries_the_funded_bytes_of_the_binding() {
    let transferee = custody_of(&named("w"));
    let unmarked = binding(&[]);
    let marked = with_funded_byte(&unmarked, &transferee, true);
    let played = play(C1_STORE, C1_RUN, b"c1", &marked).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert_eq!(
        played.recording.owner_table.as_ref(),
        marked.table().entries(),
        "the record copies the table of the binding"
    );
    assert!(
        played
            .recording
            .owner_table
            .iter()
            .any(|(custody, entry)| *custody == transferee && entry.funded),
        "the funded byte of the marked entry is recorded"
    );
    let honest = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &marked,
        &C1_NAMES,
    )
    .await;
    assert_replays(&played, honest, &C1_NAMES, "the recorded funded bytes").await;
    let replayed = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &unmarked,
        &C1_NAMES,
    )
    .await;
    assert_rejected(
        &played,
        replayed,
        "a replay binding with the other funded byte",
    );
}
