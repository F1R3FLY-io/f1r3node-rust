use shared::rust::store::memory_key_value_store::MemoryKeyValueStore;

use super::*;

#[tokio::test(start_paused = true)]
async fn different_blocks_with_the_same_state_root_keep_separate_leases() {
    let history = MemoryKeyValueStore::new();
    let leases = StateExportLeases::default();
    let shared_root = Blake2b256Hash::new(b"shared state");
    let older_root = Blake2b256Hash::new(b"old window");
    let newer_root = Blake2b256Hash::new(b"new window");
    let older_block = BlockHash::from_static(&[1; 32]);
    let newer_block = BlockHash::from_static(&[2; 32]);
    let first = NodeIdentifier::new(&"01".repeat(20)).unwrap();
    let second = NodeIdentifier::new(&"02".repeat(20)).unwrap();
    history
        .put(
            [&shared_root, &older_root, &newer_root]
                .into_iter()
                .map(|root| (root.bytes(), vec![1]))
                .collect(),
        )
        .unwrap();

    assert!(leases
        .reserve(
            first,
            older_block,
            shared_root.clone(),
            HashSet::from([older_root.clone()]),
            0,
            &history,
        )
        .unwrap());
    tokio::time::advance(Duration::from_secs(9 * 60)).await;
    assert!(leases
        .reserve(
            second,
            newer_block,
            shared_root.clone(),
            HashSet::from([newer_root.clone()]),
            1,
            &history,
        )
        .unwrap());

    let mut retained = Vec::new();
    leases.retain_roots(&mut retained).unwrap();
    assert_eq!(
        retained.into_iter().collect::<HashSet<_>>(),
        HashSet::from([shared_root.clone(), older_root, newer_root.clone()])
    );

    tokio::time::advance(Duration::from_secs(2 * 60)).await;
    let mut retained = Vec::new();
    leases.retain_roots(&mut retained).unwrap();
    assert_eq!(
        retained.into_iter().collect::<HashSet<_>>(),
        HashSet::from([shared_root, newer_root])
    );
}

#[test]
fn gc_can_start_during_root_checks_and_invalidates_the_result() {
    let leases = StateExportLeases::default();
    let anchor = Blake2b256Hash::new(b"anchor");
    let peer = NodeIdentifier::new(&"01".repeat(20)).unwrap();

    let approved = leases
        .reserve_checked(
            peer.clone(),
            anchor.to_bytes_prost(),
            anchor.clone(),
            HashSet::new(),
            0,
            |keys| {
                assert_eq!(keys, vec![anchor.bytes()]);
                assert!(leases.prune_state.try_lock().is_some());
                drop(leases.begin_prune(0));
                Ok(true)
            },
        )
        .unwrap();
    assert!(!approved);
    let mut retained = Vec::new();
    leases.retain_roots(&mut retained).unwrap();
    assert!(retained.is_empty());

    assert!(leases
        .reserve_checked(
            peer,
            anchor.to_bytes_prost(),
            anchor.clone(),
            HashSet::new(),
            0,
            |_| Ok(true)
        )
        .unwrap());
    leases.retain_roots(&mut retained).unwrap();
    assert_eq!(retained, vec![anchor]);
}

#[test]
fn overlapping_admissions_cannot_commit_against_the_same_budget_snapshot() {
    let leases = StateExportLeases::default();
    let anchor = Blake2b256Hash::new(b"first checkpoint");
    let other = Blake2b256Hash::new(b"other checkpoint");
    let first = NodeIdentifier::new(&"01".repeat(20)).unwrap();
    let second = NodeIdentifier::new(&"02".repeat(20)).unwrap();

    let approved = leases
        .reserve_checked(
            first,
            anchor.to_bytes_prost(),
            anchor,
            HashSet::new(),
            0,
            |_| {
                assert!(leases
                    .reserve_checked(
                        second,
                        other.to_bytes_prost(),
                        other.clone(),
                        HashSet::new(),
                        0,
                        |_| Ok(true)
                    )
                    .unwrap());
                Ok(true)
            },
        )
        .unwrap();
    assert!(!approved);

    let mut retained = Vec::new();
    leases.retain_roots(&mut retained).unwrap();
    assert_eq!(retained, vec![other]);
}

#[test]
fn lone_checkpoint_can_exceed_shared_root_budget() {
    let history = MemoryKeyValueStore::new();
    let leases = StateExportLeases::default();
    let roots: HashSet<_> = (0..=MAX_SHARED_EXPORT_ROOTS)
        .map(|index| Blake2b256Hash::new(&index.to_le_bytes()))
        .collect();
    let anchor = Blake2b256Hash::new(&0_usize.to_le_bytes());
    let other_anchor = Blake2b256Hash::new(b"other checkpoint");
    let first = NodeIdentifier::new(&"01".repeat(20)).unwrap();
    let second = NodeIdentifier::new(&"02".repeat(20)).unwrap();
    history
        .put(
            roots
                .iter()
                .chain([&other_anchor])
                .map(|root| (root.bytes(), vec![1]))
                .collect(),
        )
        .unwrap();

    assert!(leases
        .reserve(
            first.clone(),
            anchor.to_bytes_prost(),
            anchor.clone(),
            roots.clone(),
            0,
            &history
        )
        .unwrap());
    assert!(leases
        .reserve(
            second.clone(),
            anchor.to_bytes_prost(),
            anchor,
            roots.clone(),
            0,
            &history
        )
        .unwrap());
    assert!(!leases
        .reserve(
            first,
            other_anchor.to_bytes_prost(),
            other_anchor,
            HashSet::new(),
            0,
            &history
        )
        .unwrap());

    let mut retained = vec![Blake2b256Hash::new(&0_usize.to_le_bytes())];
    leases.retain_roots(&mut retained).unwrap();
    assert_eq!(retained.len(), roots.len());
    assert_eq!(retained.into_iter().collect::<HashSet<_>>(), roots);
}

#[test]
fn rejected_lease_leaves_existing_checkpoint_retained() {
    let history = MemoryKeyValueStore::new();
    let leases = StateExportLeases::default();
    let roots: HashSet<_> = (0..MAX_SHARED_EXPORT_ROOTS)
        .map(|index| Blake2b256Hash::new(&index.to_le_bytes()))
        .collect();
    let anchor = Blake2b256Hash::new(&0_usize.to_le_bytes());
    let next = Blake2b256Hash::new(b"next checkpoint");
    history
        .put(
            roots
                .iter()
                .chain([&next])
                .map(|root| (root.bytes(), vec![1]))
                .collect(),
        )
        .unwrap();
    let peer = NodeIdentifier::new(&"01".repeat(20)).unwrap();

    assert!(leases
        .reserve(
            peer.clone(),
            anchor.to_bytes_prost(),
            anchor,
            roots.clone(),
            0,
            &history
        )
        .unwrap());
    assert!(!leases
        .reserve(
            peer,
            next.to_bytes_prost(),
            next,
            HashSet::new(),
            0,
            &history
        )
        .unwrap());
    let mut retained = Vec::new();
    leases.retain_roots(&mut retained).unwrap();
    assert_eq!(retained.into_iter().collect::<HashSet<_>>(), roots);
}

struct FixedRoots(Vec<Blake2b256Hash>);

impl LiveRoots for FixedRoots {
    fn live_roots(&self) -> Result<Vec<Blake2b256Hash>, String> { Ok(self.0.clone()) }
}

#[test]
fn gc_retains_the_roots_of_a_live_reader_once_and_forgets_a_dropped_one() {
    let leases = StateExportLeases::default();
    let dag_root = Blake2b256Hash::new(b"dag root");
    let executor_root = Blake2b256Hash::new(b"executor root");
    let dropped_root = Blake2b256Hash::new(b"dropped reader root");
    let live: Arc<dyn LiveRoots> = Arc::new(FixedRoots(vec![
        executor_root.clone(),
        dag_root.clone(),
        executor_root.clone(),
    ]));
    let dropped: Arc<dyn LiveRoots> = Arc::new(FixedRoots(vec![dropped_root.clone()]));
    leases.hold_live_roots(Arc::downgrade(&live));
    leases.hold_live_roots(Arc::downgrade(&dropped));
    drop(dropped);

    let mut roots = vec![dag_root.clone()];
    leases.retain_roots(&mut roots).unwrap();

    assert_eq!(roots, vec![dag_root, executor_root]);
    assert!(!roots.contains(&dropped_root));
    assert_eq!(leases.live.lock().len(), 1);
}
