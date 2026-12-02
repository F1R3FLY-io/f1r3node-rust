//! Added by the ca-canary merge of 2026-11-28 (group C, option G; recording-format revision 2,
//! F10 G items 4-7 and common part items 1-4; review3 R3-3 and R3-6; rule RC): the tests of the
//! owner sinks: Play-0 at the replayable sites, the read log, the collector C_U, the channel
//! buffer of the Stored check, the log-only sink of the named event, and the signature of each
//! billed purse.

use super::*;
use crate::rust::interpreter::accounting::native_phlo_rules::OwnerReservation;

fn table_entry(purse: &OwnerPurse, budget: u64) -> ([u8; 32], OwnerTableEntry) {
    (purse.custody, OwnerTableEntry {
        budget: U256::from_u64(budget),
        funded: false,
    })
}

fn listed_view(listed: &BTreeMap<[u8; 32], U256>) -> impl Fn(&OwnerPurse) -> Option<U256> + '_ {
    move |purse| listed.get(&purse.custody).copied()
}

fn custodies(signatures: &BTreeMap<[u8; 32], CostSignature>) -> BTreeSet<[u8; 32]> {
    signatures.keys().copied().collect()
}

fn listed_two_then_unlisted_one() -> (OwnerCharge, BTreeMap<[u8; 32], U256>) {
    (
        charge(vec![single_share(purse(2), 3), single_share(purse(1), 5)]),
        BTreeMap::from([([2; 32], U256::from_u64(10))]),
    )
}

#[test]
fn replay_applies_play_zero_at_replayable_sites() {
    let (owned, listed) = listed_two_then_unlisted_one();
    let view = listed_view(&listed);
    for room_free in [true, false] {
        let log = OwnerReplayLog::default();
        let collector = OwnerReplayCollector(&log);
        assert!(
            !stored_item_passes(&owned, &view, room_free, Some(&collector)),
            "Play-0 gives the unlisted purse 0 in the Stored test"
        );
        assert!(
            !refused_item_passes(&owned, &view, room_free, Some(&collector)),
            "Play-0 gives the unlisted purse 0 in the refused-item test"
        );
        assert!(
            refusal_shortfall(&owned, &view, room_free, Some(&collector)),
            "Play-0 shows the shortfall of the unlisted purse"
        );
        let consulted = log.take_consulted();
        match room_free {
            true => assert_eq!(
                consulted,
                BTreeMap::from([([1; 32], purse(1).signature)]),
                "with room, the unlisted purse is collected into C_U"
            ),
            false => assert!(consulted.is_empty(), "a full table collects nothing"),
        }
        assert_eq!(
            custodies(&log.take_reads()),
            BTreeSet::from([[2; 32]]),
            "each read of the listed purse is logged"
        );
    }
}

#[test]
fn named_event_checks_do_not_collect() {
    let (owned, listed) = listed_two_then_unlisted_one();
    let view = listed_view(&listed);
    let log = OwnerReplayLog::default();
    assert!(!stored_item_passes(&owned, &view, true, Some(&log)));
    assert!(refusal_shortfall(&owned, &view, true, Some(&log)));
    assert!(
        log.take_consulted().is_empty(),
        "a check of the named event collects nothing"
    );
    assert_eq!(
        custodies(&log.take_reads()),
        BTreeSet::from([[2; 32]]),
        "a check of the named event still logs its reads"
    );
}

#[test]
fn stored_check_collects_only_channels_without_a_passing_datum() {
    let log = OwnerReplayLog::default();
    let buffer = OwnerChannelBuffer::default();
    let sink = OwnerBufferedSink {
        log: &log,
        buffer: &buffer,
    };
    let listed = BTreeMap::new();
    let view = listed_view(&listed);
    assert!(!stored_item_passes(
        &charge(vec![single_share(purse(1), 1)]),
        &view,
        true,
        Some(&sink),
    ));
    buffer.settle(&log, false);
    assert!(
        log.take_consulted().is_empty(),
        "a channel with a passing datum drops its consultations"
    );
    assert!(!stored_item_passes(
        &charge(vec![single_share(purse(3), 1)]),
        &view,
        true,
        Some(&sink),
    ));
    buffer.settle(&log, true);
    assert_eq!(
        custodies(&log.take_consulted()),
        BTreeSet::from([[3; 32]]),
        "a channel with no passing datum commits its consultations"
    );
    buffer.settle(&log, true);
    assert!(
        log.take_consulted().is_empty(),
        "a settled buffer holds nothing more"
    );
}

#[test]
fn play_notes_take_unlisted_purses_and_no_reads() {
    let (owned, listed) = listed_two_then_unlisted_one();
    let notes = OwnerNotes::default();
    assert!(allocate(
        &owned,
        &listed_view(&listed),
        UnlistedRule::Play,
        true,
        Some(&notes)
    )
    .is_err());
    assert_eq!(
        notes.drain(),
        vec![purse(1)],
        "play notes the unlisted purse only"
    );
}

#[test]
fn read_log_keeps_the_smallest_signature_of_each_custody() {
    let log = OwnerReplayLog::default();
    let larger = OwnerPurse {
        custody: [7; 32],
        signature: ground(9),
    };
    let smaller = OwnerPurse {
        custody: [7; 32],
        signature: ground(8),
    };
    let expected = std::cmp::min(larger.signature.clone(), smaller.signature.clone());
    log.read(&larger);
    log.read(&smaller);
    log.read(&larger);
    assert_eq!(log.take_reads(), BTreeMap::from([([7; 32], expected)]));
    assert!(log.take_reads().is_empty(), "the reads are taken once");
}

#[test]
fn read_log_covers_decisions() {
    let atoms = [3, 4];
    let signature = compound(&atoms);
    let vault = vault_of(&signature);
    let (custody, entry) = table_entry(&vault, 0);
    let table = OwnerTable::new(
        vec![(custody, OwnerTableEntry {
            funded: true,
            ..entry
        })],
        4,
    )
    .expect("one listed funded vault");
    let replayed = binding(&[], table.clone()).with_replay_log();
    assert!(
        replayed.vault_funded(&vault),
        "the listed vault is marked funded"
    );
    let log = replayed.replay_log().expect("a replay binding has a log");
    assert_eq!(
        custodies(&log.take_reads()),
        BTreeSet::from([vault.custody]),
        "the funded read of a listed vault is logged"
    );
    let unlisted = vault_of(&compound(&[5, 6]));
    let _ = replayed.vault_funded(&unlisted);
    assert!(
        log.take_reads().is_empty(),
        "a vault that the table does not list is not a listed read"
    );
    let played = binding(&[], table);
    assert!(played.vault_funded(&vault));
    assert!(played.replay_log().is_none(), "a play binding has no log");
}

#[test]
fn owner_totals_keep_the_smallest_signature_of_each_billed_purse() {
    let first = purse(1);
    let other = OwnerPurse {
        custody: first.custody,
        signature: ground(0),
    };
    let idle = purse(2);
    let table = OwnerTable::new(vec![table_entry(&first, 10), table_entry(&idle, 10)], 4)
        .expect("two listed purses");
    let mut ledger = OwnerReservation::new(table);
    let owned = charge(vec![
        single_share(first.clone(), 2),
        single_share(other.clone(), 3),
        single_share(idle, 0),
    ]);
    let draws = ledger
        .allocate_parts(&owned, UnlistedRule::Play, None)
        .expect("the budgets cover the charge");
    ledger.grant(&draws, &owned).expect("the grant applies");
    assert_eq!(
        ledger.signatures(),
        &BTreeMap::from([(
            first.custody,
            std::cmp::min(first.signature, other.signature)
        )]),
        "a billed purse keeps its smallest signature, and a purse with no draw has none"
    );
}
