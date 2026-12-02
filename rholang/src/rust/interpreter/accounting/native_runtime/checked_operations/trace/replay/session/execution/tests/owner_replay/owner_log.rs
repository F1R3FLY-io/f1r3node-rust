//! Added by the ca-canary merge of 2026-11-28 (group C, option G; recording-format revision 2, F10
//! G items 4, 5 and 7 and common part items 1-5; TLA+ HonestFinalPassAccepted and
//! OmittedPurseRejected): the read log and the collector C_U of a replay binding. An honest pass
//! with room, in which play noted nothing, replays with C_U = ∅ and logs the entries that its
//! decisions read. A pass whose table omits a purse that the run consults replays with that purse
//! in C_U, so the end check rejects it while the table has room.

use super::*;

const STORE: &str = r#"for (@x <- @"log-in") { {% Nil %}[ w ] }"#;
const RUN: &str = r#"@"log-in"!(1)"#;
const NAMES: [&str; 1] = ["log-in"];

/// The binding of a run of `firer` whose table lists every signature of these tests but `omit`,
/// each with the budget `FUNDED`, and keeps room for two more purses. A replay binding has a log.
fn roomy_binding(omit: Option<&str>, replay_log: bool) -> Arc<OwnerFundingBinding> {
    let mut signatures: Vec<CostSignature> = Vec::with_capacity(6);
    signatures.extend(
        ["owner", "sender", "other_sender", "w"]
            .into_iter()
            .filter(|name| Some(*name) != omit)
            .map(named),
    );
    for signer in [storer(), firer()] {
        signatures.push(sig_to_cost_signature(&signer).expect("a ground signature"));
    }
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = Vec::with_capacity(signatures.len());
    entries.extend(signatures.into_iter().map(|signature| {
        (custody_of(&signature), OwnerTableEntry {
            budget: U256::from_u64(FUNDED),
            funded: false,
        })
    }));
    entries.sort_by_key(|(custody, _)| *custody);
    let room = entries.len() + 2;
    let binding = OwnerFundingBinding::new(
        [firer().lane_hash()].into_iter().collect(),
        test_purse,
        OwnerTable::new(entries, room).expect("distinct custody keys"),
    );
    Arc::new(match replay_log {
        true => binding.with_replay_log(),
        false => binding,
    })
}

#[tokio::test]
async fn honest_final_pass_replays_with_no_collection_and_logs_its_reads() {
    let played_binding = roomy_binding(None, false);
    let played = play(STORE, RUN, b"log-honest", &played_binding).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert!(
        played_binding.take_notes().is_empty(),
        "play consulted no unlisted purse, so the pass is final"
    );
    assert!(
        played.space.get_data(&channel("log-in")).await.is_empty(),
        "the funded transferee lets the COMM fire"
    );
    let replay_binding = roomy_binding(None, true);
    let replayed = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &replay_binding,
        &NAMES,
    )
    .await;
    assert_replays(&played, replayed, &NAMES, "the honest final pass").await;
    let log = replay_binding
        .replay_log()
        .expect("a replay binding has a log");
    assert!(
        log.take_consulted().is_empty(),
        "an honest final pass with room collects nothing"
    );
    let reads = log.take_reads();
    assert_eq!(
        reads.get(&custody_of(&named("w"))),
        Some(&named("w")),
        "the A5 read of the transferee is logged"
    );
}

#[tokio::test]
async fn omitted_purse_is_collected_into_c_u() {
    let played_binding = roomy_binding(Some("w"), false);
    let played = play(STORE, RUN, b"log-omitted", &played_binding).await;
    assert!(played.outcome.0.is_ok(), "{:?}", played.outcome.0);
    assert_eq!(
        played_binding
            .take_notes()
            .into_iter()
            .map(|purse| purse.custody)
            .collect::<Vec<_>>(),
        vec![custody_of(&named("w"))],
        "play notes the omitted transferee"
    );
    assert_eq!(
        played
            .operations
            .iter()
            .map(|row| row.refusals.len())
            .sum::<usize>(),
        1,
        "the omitted transferee refuses the COMM"
    );
    let replay_binding = roomy_binding(Some("w"), true);
    let replayed = replay(
        &played,
        &played.recording,
        Arc::clone(&played.operations),
        &replay_binding,
        &NAMES,
    )
    .await;
    assert_replays(&played, replayed, &NAMES, "the pass that omits w").await;
    let log = replay_binding
        .replay_log()
        .expect("a replay binding has a log");
    assert_eq!(
        log.take_consulted(),
        std::collections::BTreeMap::from([(custody_of(&named("w")), named("w"))]),
        "the refusal check collects the omitted purse, so the end check rejects the pass"
    );
    assert!(
        replay_binding.table().has_room(),
        "the table has room for it"
    );
}
