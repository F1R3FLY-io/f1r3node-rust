#[test]
fn locally_available_root_releases_an_active_slot_and_clears_its_path() {
    let (mut core, recorded) = core_with_store();
    for tag in 0..MAX_PENDING_ROOTS as u8 {
        assert!(core.on_fetch(root(tag)).is_some());
    }
    let waiting = root(MAX_PENDING_ROOTS as u8);
    assert_eq!(core.on_fetch(waiting.clone()), None);

    let resolved = root(0);
    recorded.lock().unwrap().insert(resolved.clone());

    assert!(core.on_tick().is_empty());
    assert_eq!(core.take_outcomes(), vec![(
        resolved.clone(),
        StateFetchResult::Imported
    )]);
    assert!(!core.path_to_root.contains_key(&vec![(resolved, None)]));
    assert_eq!(core.fill_window(), vec![vec![(waiting, None)]]);
    core.on_tick();
    assert!(core.take_outcomes().is_empty());
}

#[test]
fn a_root_available_at_the_deadline_is_imported_without_a_resend() {
    let (mut core, recorded) = core_with_store();
    let resolved = root(0x41);
    assert!(core.on_fetch(resolved.clone()).is_some());
    let pending = core.pending.get_mut(&resolved).unwrap();
    pending.started -= ROOT_DEADLINE;
    pending.sent_at -= RESEND_INTERVAL;
    recorded.lock().unwrap().insert(resolved.clone());

    assert!(core.on_tick().is_empty());
    assert_eq!(core.take_outcomes(), vec![(
        resolved,
        StateFetchResult::Imported
    )]);
}

#[test]
fn a_root_visible_after_the_first_page_still_needs_the_remaining_pages() {
    let (mut core, recorded) = core_with_store();
    let requested = root(0xE0);
    let first = core.on_fetch(requested.clone()).unwrap();
    let cursor = vec![(root(0x11), Some(3))];
    let next = deliver(&mut core, chunk(first, cursor, 1), true).unwrap();
    recorded.lock().unwrap().insert(requested.clone());
    core.pending.get_mut(&requested).unwrap().sent_at -= RESEND_INTERVAL;

    let retries = core.on_tick();
    assert!(core.take_outcomes().is_empty());
    assert_eq!(retries, vec![next.clone()]);

    assert!(deliver(&mut core, chunk(next.clone(), next, 1), true).is_none());
    assert_eq!(core.take_outcomes(), vec![(
        requested,
        StateFetchResult::Imported
    )]);
}
