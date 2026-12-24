use super::*;

fn waiting(ids: &[u32], announce_first: bool) -> (IngestState, Dag) {
    let (mut s, mut dag) = full_area_holding_a_waiting_child();
    let peers = [peer("q")];
    s.handle(received(meta(10000, 10, ids)), 0, &dag);
    tick(&mut s, 0, &peers, &dag);
    for &id in ids {
        s.handle(IngestInput::LocalMiss { hash: hash(id) }, 0, &dag);
    }
    for now in (0..=4000).step_by(500) {
        let actions = tick(&mut s, now, &peers, &dag);
        for &id in ids {
            assert!(network_fetches_for(&actions, &hash(id)) > 0);
            let announcement = IngestInput::Announced {
                hash: hash(id),
                peer: peers[0].clone(),
            };
            let refusal = area_full_at(id, 9);
            let inputs = if announce_first {
                [announcement, refusal]
            } else {
                [refusal, announcement]
            };
            for input in inputs {
                assert!(s.handle(input, now + 50, &dag).is_empty());
            }
        }
    }
    dag.area.bytes = LIMITS.max_bytes;
    (s, dag)
}

#[test]
fn announcements_preserve_backoff_when_the_area_stays_full() {
    for announce_first in [true, false] {
        let (mut s, dag) = waiting(&[9], announce_first);
        assert!(s.is_needed(&hash(9)));
        assert_eq!(s.outstanding_requests(4100), 0);
        let peers = [peer("q")];
        for now in [4500, 4999] {
            assert_eq!(
                network_fetches_for(&tick(&mut s, now, &peers, &dag), &hash(9)),
                0
            );
        }
        assert!(network_fetches_for(&tick(&mut s, 5000, &peers, &dag), &hash(9)) > 0);
    }
}

#[test]
fn early_retries_share_free_space_across_ticks() {
    let (mut s, mut dag) = waiting(&[8, 9], true);
    let peers = [peer("q")];
    dag.area.blocks -= 1;
    dag.area.bytes -= 9;
    assert!(fetches(&tick(&mut s, 4500, &peers, &dag)).is_empty());
    dag.area.bytes -= 1;
    let first = tick(&mut s, 4600, &peers, &dag);
    assert!(network_fetches_for(&first, &hash(8)) > 0);
    assert_eq!(network_fetches_for(&first, &hash(9)), 0);
    assert_eq!(
        network_fetches_for(&tick(&mut s, 4700, &peers, &dag), &hash(9)),
        0
    );
    s.handle(received(meta(8, 9, &[0])), 4800, &dag);
    assert!(network_fetches_for(&tick(&mut s, 4900, &peers, &dag), &hash(9)) > 0);
}

#[test]
fn reserved_retry_still_uses_the_base_interval() {
    let (mut s, mut dag) = waiting(&[9], false);
    dag.area.blocks -= 1;
    dag.area.bytes -= 10;
    assert!(s
        .handle(area_full_at(9, 9), 4150, &dag)
        .contains(&reserve(9, b"v1")));
    dag.area.blocks += 1;
    dag.area.bytes += 10;
    let peers = [peer("q")];
    assert_eq!(
        network_fetches_for(&tick(&mut s, 4499, &peers, &dag), &hash(9)),
        0
    );
    assert!(network_fetches_for(&tick(&mut s, 4500, &peers, &dag), &hash(9)) > 0);
}

#[test]
fn refused_replies_free_the_network_window_for_other_needs() {
    use crate::rust::blocks::ingest::fetch_scheduler::MAX_OUTSTANDING_FETCHES;
    let (mut s, dag) = full_area_holding_a_waiting_child();
    let peers = [peer("q")];
    let last = MAX_OUTSTANDING_FETCHES as u32 + 10;
    for id in 10..=last {
        s.handle(IngestInput::Need { hash: hash(id) }, 0, &dag);
        s.handle(IngestInput::LocalMiss { hash: hash(id) }, 0, &dag);
    }
    let actions = tick(&mut s, 0, &peers, &dag);
    assert_eq!(s.outstanding_requests(1), MAX_OUTSTANDING_FETCHES);
    assert_eq!(network_fetches_for(&actions, &hash(last)), 0);
    s.handle(area_full_at(10, 9), 50, &dag);
    let next = tick(&mut s, 100, &peers, &dag);
    assert!(network_fetches_for(&next, &hash(last)) > 0);
    assert!(s.is_needed(&hash(10)));
    assert_eq!(s.outstanding_requests(101), MAX_OUTSTANDING_FETCHES);
}

#[test]
fn reserved_area_full_releases_network_slot_and_does_not_repeat_evictions() {
    let (mut s, dag) = full_area_holding_a_waiting_child();
    let peers = [peer("q")];
    s.handle(IngestInput::Need { hash: hash(4) }, 0, &dag);
    s.handle(IngestInput::LocalMiss { hash: hash(4) }, 0, &dag);
    assert!(network_fetches_for(&tick(&mut s, 0, &peers, &dag), &hash(4)) > 0);
    assert_eq!(s.outstanding_requests(1), 1);

    let first_refusal = s.handle(area_full_at(4, 4), 50, &dag);
    assert!(first_refusal.contains(&reserve(4, b"v1")));
    assert!(first_refusal.contains(&Effect::DiscardPending(hash(5))));
    assert!(s.is_needed(&hash(4)));
    assert_eq!(s.outstanding_requests(100), 0);

    let repeated = s.handle(area_full_at(4, 4), 200, &dag);
    assert!(repeated.is_empty());
    assert!(s.is_needed(&hash(4)));
    assert_eq!(s.outstanding_requests(250), 0);

    assert_eq!(
        network_fetches_for(&tick(&mut s, 499, &peers, &dag), &hash(4)),
        0
    );
    assert!(network_fetches_for(&tick(&mut s, 500, &peers, &dag), &hash(4)) > 0);
    assert_eq!(s.outstanding_requests(501), 1);
}

#[test]
fn reserved_retry_waits_for_network_slot_and_keeps_reservation() {
    use crate::rust::blocks::ingest::fetch_scheduler::MAX_OUTSTANDING_FETCHES;
    let (mut s, dag) = full_area_holding_a_waiting_child();
    let peers = [peer("q")];
    let last = MAX_OUTSTANDING_FETCHES as u32 + 9;
    for id in 10..=last {
        s.handle(IngestInput::Need { hash: hash(id) }, 0, &dag);
        s.handle(IngestInput::LocalMiss { hash: hash(id) }, 0, &dag);
    }
    tick(&mut s, 0, &peers, &dag);
    assert_eq!(s.outstanding_requests(1), MAX_OUTSTANDING_FETCHES);

    s.handle(IngestInput::Need { hash: hash(4) }, 0, &dag);
    s.handle(IngestInput::LocalMiss { hash: hash(4) }, 0, &dag);
    let refusal = s.handle(area_full_at(4, 4), 10, &dag);
    assert!(refusal.contains(&reserve(4, b"v1")));
    assert_eq!(
        network_fetches_for(&tick(&mut s, 20, &peers, &dag), &hash(4)),
        0
    );
    assert!(s.is_needed(&hash(4)));

    s.handle(
        received(pending(meta(10, 1, &[0]), b"v1", true, None)),
        30,
        &dag,
    );
    assert!(network_fetches_for(&tick(&mut s, 40, &peers, &dag), &hash(4)) > 0);
    assert_eq!(s.outstanding_requests(41), MAX_OUTSTANDING_FETCHES);
}

#[test]
fn periodic_retry_without_room_does_not_consume_available_room() {
    fn area_full_sized(block: u32, height: i64, size: usize) -> IngestInput {
        IngestInput::IntakeRefused(Refused {
            hash: hash(block),
            from: Some(peer("q")),
            unsolicited: false,
            size,
            sender: Bytes::from_static(b"v1"),
            height,
            reason: Refusal::Pending(PendingRefusal::AreaFull),
        })
    }

    let (mut s, mut dag) = full_area_holding_a_waiting_child();
    let peers = [peer("q")];
    s.handle(received(meta(10000, 10, &[8, 9])), 0, &dag);
    for id in [8, 9] {
        s.handle(IngestInput::LocalMiss { hash: hash(id) }, 0, &dag);
    }
    let first = tick(&mut s, 0, &peers, &dag);
    assert!(network_fetches_for(&first, &hash(8)) > 0);
    assert!(network_fetches_for(&first, &hash(9)) > 0);

    assert!(s.handle(area_full_sized(8, 8, 9), 50, &dag).is_empty());
    assert!(s.handle(area_full_sized(9, 9, 8), 50, &dag).is_empty());
    dag.area.blocks -= 1;
    dag.area.bytes = LIMITS.max_bytes - 8;

    let actions = tick(&mut s, 500, &peers, &dag);
    assert!(network_fetches_for(&actions, &hash(8)) > 0);
    assert!(network_fetches_for(&actions, &hash(9)) > 0);
}
