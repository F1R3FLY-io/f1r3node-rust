use std::path::{Path, PathBuf};

fn crate_path(relative: impl AsRef<Path>) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(relative)
}

fn source(relative: impl AsRef<Path>) -> String {
    let path = crate_path(relative);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()))
}

#[test]
fn concurrent_rspace_architecture_repro_hot_store_must_not_wrap_dashmaps_in_global_mutex() {
    let hot_store = source("src/rspace/hot_store.rs");

    assert!(
        !hot_store.contains("Arc<Mutex<HotStoreState") &&
            !hot_store.contains("Mutex<HotStoreState"),
        "HotStoreState is still protected by a global mutex, defeating the DashMap shard-level \
         concurrency"
    );
}

#[test]
fn concurrent_rspace_architecture_repro_ispace_mutations_must_use_shared_access() {
    let interface = source("src/rspace/rspace_interface.rs");

    for method in ["create_checkpoint", "clear", "reset", "consume", "produce", "install"] {
        let old_signature = format!("fn {method}(\n        &mut self");
        assert!(
            !interface.contains(&old_signature),
            "ISpace::{method} still requires &mut self; the interpreter must not need an \
             exclusive global RSpace lock"
        );
    }
}

#[test]
fn concurrent_rspace_architecture_repro_candidate_ordering_must_be_content_hash_deterministic() {
    let rspace = source("src/rspace/rspace.rs");

    assert!(
        !rspace.contains("thread_rng()") && !rspace.contains(".shuffle("),
        "RSpace production matching still uses random shuffle ordering; consensus requires \
         deterministic content-hash ordering"
    );
}

#[test]
fn concurrent_rspace_architecture_repro_join_matching_must_have_channel_group_locks() {
    let rspace = source("src/rspace/rspace.rs");

    assert!(
        rspace.contains("phase_a_locks") &&
            rspace.contains("phase_b_locks") &&
            rspace.contains("DashMap") &&
            rspace.contains("Mutex<()>"),
        "RSpace has no two-phase per-channel-group lock surface, so join matching cannot safely \
         maximize independent-channel parallelism"
    );
}

#[test]
fn concurrent_rspace_architecture_repro_checkpoint_gate_must_exclude_transitions() {
    let rspace = source("src/rspace/rspace.rs");

    for method in [
        "create_checkpoint",
        "reset",
        "create_soft_checkpoint",
        "revert_to_soft_checkpoint",
        "take_event_log",
    ] {
        let marker = format!("async fn {method}(");
        let start = rspace
            .find(&marker)
            .unwrap_or_else(|| panic!("RSpace::{method} is missing"));
        let body = &rspace[start..rspace.len().min(start + 320)];
        assert!(
            body.contains("operation_gate.write().await"),
            "RSpace::{method} must hold the exclusive checkpoint operation gate"
        );
    }

    assert_eq!(
        rspace
            .matches("let _operation_guard = self.operation_gate.read().await;")
            .count(),
        5,
        "consume, produce, install, and both remove-all mutation paths must hold shared permits"
    );
}

#[test]
fn concurrent_rspace_architecture_repro_replay_gate_must_match_live_authority_boundary() {
    let replay = source("src/rspace/replay_rspace.rs");

    for method in [
        "create_checkpoint",
        "reset",
        "create_soft_checkpoint",
        "revert_to_soft_checkpoint",
        "clear",
        "take_event_log",
    ] {
        let marker = format!("async fn {method}(");
        let start = replay
            .find(&marker)
            .unwrap_or_else(|| panic!("ReplayRSpace::{method} is missing"));
        let body = &replay[start..replay.len().min(start + 420)];
        assert!(
            body.contains("operation_gate.write().await"),
            "ReplayRSpace::{method} must hold the exclusive authority-transition gate"
        );
    }

    for method in ["consume", "produce", "install"] {
        let marker = format!("async fn {method}(");
        let start = replay
            .find(&marker)
            .unwrap_or_else(|| panic!("ReplayRSpace::{method} is missing"));
        let body = &replay[start..replay.len().min(start + 2_500)];
        assert!(
            body.contains("operation_gate.read().await"),
            "ReplayRSpace::{method} must hold a shared mutation permit"
        );
    }
}

fn method_body<'a>(source: &'a str, owner: &str, marker: &str) -> &'a str {
    let start = source
        .find(marker)
        .unwrap_or_else(|| panic!("{owner}: `{marker}` is missing"));
    let rest = &source[start..];
    let end = rest
        .find("\n    }\n")
        .unwrap_or_else(|| panic!("{owner}: `{marker}` has no end"));
    &rest[..end]
}

fn position_in(body: &str, owner: &str, needle: &str) -> usize {
    body.find(needle)
        .unwrap_or_else(|| panic!("{owner} must contain `{needle}`"))
}

const HISTORY_SLOT_WRITE: &str =
    "*self.history_repository.write().expect(\"history write lock\") =";
const WINDOW_OPEN: &str = "let install_window = self.install_epoch.begin();";
const WINDOW_CLOSE: &str = "drop(install_window);";

#[test]
fn concurrent_rspace_architecture_repro_readers_and_installations_follow_the_install_epoch() {
    let rspace = source("src/rspace/rspace.rs");
    let replay = source("src/rspace/replay_rspace.rs");
    let spaces = [("RSpace", rspace.as_str()), ("ReplayRSpace", replay.as_str())];

    for (owner, space) in spaces {
        for reader in ["get_data", "get_waiting_continuations", "get_joins", "get_root", "to_map"] {
            let body = method_body(space, owner, &format!("async fn {reader}("));
            let mut compact_body = String::with_capacity(body.len());
            body.split_whitespace()
                .for_each(|piece| compact_body.push_str(piece));
            assert!(
                compact_body.contains("self.install_epoch.read(") &&
                    !compact_body.contains("operation_gate"),
                "{owner}::{reader} must observe through the install epoch and take no gate"
            );
        }

        assert!(
            space.contains("    install_epoch: Arc<InstallEpoch>,\n}"),
            "{owner} must carry the install epoch as its last field"
        );

        let history_writes = space.matches(HISTORY_SLOT_WRITE).count();
        assert_eq!(
            (space.matches(WINDOW_OPEN).count(), space.matches(WINDOW_CLOSE).count()),
            (history_writes, history_writes),
            "{owner} must open and close one install window per history-slot write"
        );
        for (write_position, _) in space.match_indices(HISTORY_SLOT_WRITE) {
            let before = &space[..write_position];
            let opened = before
                .rfind(WINDOW_OPEN)
                .unwrap_or_else(|| panic!("{owner}: a history-slot write has no install window"));
            assert!(
                !before[opened..].contains(WINDOW_CLOSE) &&
                    !before[opened + WINDOW_OPEN.len()..].contains(';'),
                "{owner}: the install window must open immediately before the history-slot write"
            );
            let after = &space[write_position..];
            let closed = position_in(after, owner, WINDOW_CLOSE);
            let installation = &after[..closed];
            assert!(
                installation.contains("self.restore_installs();") &&
                    (installation
                        .contains("*self.store.write().expect(\"store write lock\") =") ||
                        installation.contains("self.create_new_hot_store(")) &&
                    !installation.contains(WINDOW_OPEN),
                "{owner}: one install window must cover the store-slot write and restore_installs"
            );
        }

        let waiting = method_body(space, owner, "fn store_waiting_continuation(");
        assert!(
            waiting.contains("put_continuation_with_joins(") && !waiting.contains("put_join("),
            "{owner}::store_waiting_continuation must store a continuation with its joins at once"
        );
        let installing = method_body(space, owner, "fn locked_install_internal(");
        assert!(
            installing.contains("install_continuation_with_joins(") &&
                !installing.contains("install_join("),
            "{owner}::locked_install_internal must install a continuation with its joins at once"
        );
        let removing_data = method_body(space, owner, "async fn remove_all_data(");
        assert!(
            removing_data.contains(".remove_all_data(channel)") &&
                !removing_data.contains("remove_datum(") &&
                !removing_data.contains("consume_lock"),
            "{owner}::remove_all_data must remove a channel's data in one store call"
        );
        let removing_continuations =
            method_body(space, owner, "async fn remove_all_continuations(");
        assert!(
            removing_continuations.contains(".remove_all_continuations(&channels)") &&
                !removing_continuations.contains("remove_continuation(") &&
                !removing_continuations.contains("consume_lock"),
            "{owner}::remove_all_continuations must remove a group's continuations in one store \
             call"
        );

        let install = method_body(space, owner, "async fn install(");
        assert!(
            position_in(install, owner, "operation_gate.read().await") <
                position_in(install, owner, "self.consume_lock(&") &&
                position_in(install, owner, "self.consume_lock(&") <
                    position_in(install, owner, "self.locked_install_internal("),
            "{owner}::install must take the channel locks after the shared gate"
        );
    }

    for method in ["rig", "rig_and_reset"] {
        let body = method_body(&replay, "ReplayRSpace", &format!("async fn {method}("));
        assert!(
            position_in(body, "ReplayRSpace", "Self::load_replay_data(") <
                position_in(body, "ReplayRSpace", "operation_gate.write().await"),
            "ReplayRSpace::{method} must build the rigged map before it takes the exclusive gate"
        );
        assert!(
            body.contains("std::mem::replace(") && !body.contains("replay_data.clear()"),
            "ReplayRSpace::{method} must swap the rigged map in under the exclusive gate"
        );
    }
    let check = method_body(&replay, "ReplayRSpace", "async fn check_replay_data(");
    assert!(
        position_in(check, "ReplayRSpace", "operation_gate.write().await") <
            position_in(check, "ReplayRSpace", "self.check_replay_data_locked()"),
        "ReplayRSpace::check_replay_data must hold the exclusive gate around its check"
    );
    assert_eq!(
        (
            replay.matches("self.check_replay_data().await").count(),
            replay.matches("self.check_replay_data_locked()?;").count()
        ),
        (0, 2),
        "both replay checkpoints must check the replay map without re-entering the gate"
    );

    let epoch = source("src/rspace/install_epoch.rs");
    let read = method_body(&epoch, "InstallEpoch", "pub(crate) async fn read<");
    assert!(
        position_in(read, "InstallEpoch::read", "self.closed.notified()") <
            position_in(read, "InstallEpoch::read", "closed.await"),
        "InstallEpoch::read must register for the window's close before it parks"
    );
}
