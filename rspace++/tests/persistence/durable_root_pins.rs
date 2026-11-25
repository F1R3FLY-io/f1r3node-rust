use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;

use super::durable_backend_selection::manager_over;
use super::durable_rspace_authority::Profile;
use super::durable_rspace_checkpoint::{
    Contents, Operation, Segment, admit, consume, expected, matcher, observe_root, owner_slot,
    produce, published_root, run,
};
use super::support::trial_scratch;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hashing::stable_hash_provider::{hash, hash_from_hashes};
use crate::rspace::hot_store_trie_action::{
    HotStoreTrieAction, TrieDeleteAction, TrieDeleteConsume, TrieDeleteProduce, TrieInsertAction,
    TrieInsertBinaryConsume, TrieInsertBinaryProduce,
};
use crate::rspace::internal::{Datum, ProduceCandidate, WaitingContinuation};
use crate::rspace::persistence::{DurableStateRootV1, SemanticProfile};
use crate::rspace::rspace::RSpace;
use crate::rspace::rspace_interface::ISpace;
use crate::rspace::serializers::serializers::{encode_continuation_record, encode_datum};
use crate::rspace::shared::key_value_store_manager::{
    KeyValueStoreManager, RSpaceBackendSelection,
};
use crate::rspace::state::rspace_state_authority::DurableOwnerSlotV1;

type Space = RSpace<String, String, String, String>;
type Slot = Arc<DurableOwnerSlotV1<Profile>>;
type Candidate = ProduceCandidate<String, String, String, String>;
type Action = HotStoreTrieAction<String, String, String, String>;
type Order = [usize; FIXTURE_STEP_COUNT];

const STORE_GENESIS_PIN: &str = "601048fa7ffb1cfe0816525ea80b419850e0c4a0b60796d936bbf32345a2e643";
const FIXTURE_PIN: &str = "89cfcbb3dde62cca912893dd93bb611edbbe88b88270c510413a6a212b376d62";
const MERGED_PIN: &str = "26c3645a28e2b5ed76376c2a3443df4273e593cf57988c765cc088abb56148cf";
const PINNED_PROFILE: &[u8; 16] = b"RSpace.Rust.V1\0\0";
const INTENDED_CHANGE: &str = "an intended change of a pin is a consensus-visible format change \
                               and is recorded in docs/consensus/consensus-change-register.md";
const CHILD_MODE: &str = "RSPACE_DURABLE_ROOT_PINS_CHILD";
const CHILD_TEST: &str = "rspace::persistence::tests::durable_root_pins::every_pin_matches_in_process_in_a_child_process_and_after_reopen";
const PIN_LINE: &str = "durable-root-pin";
const GROUP_COUNT_LEN: usize = 4;
const CHANNEL_HASH_LEN: usize = 32;
const FIXTURE_STEP_COUNT: usize = 7;
const PINNED_ROOTS: [PinnedRoot; 3] =
    [PinnedRoot::StoreGenesis, PinnedRoot::Fixture, PinnedRoot::Merged];
const FIXTURE_STEPS: [FixtureStep; FIXTURE_STEP_COUNT] = [
    FixtureStep::Produce("a", "v0"),
    FixtureStep::Produce("b", "v1"),
    FixtureStep::Consume(&["c"], &["v0"], "k0"),
    FixtureStep::Consume(&["a", "b"], &["v1", "v0"], "k0"),
    FixtureStep::Consume(&["b", "a"], &["v0", "v1"], "k1"),
    FixtureStep::Consume(&["c"], &["v1"], "k1"),
    FixtureStep::Produce("c", "v1"),
];
const FIXTURE_ORDERS: [Order; 3] =
    [[0, 1, 2, 3, 4, 5, 6], [6, 5, 4, 3, 2, 1, 0], [5, 3, 0, 6, 4, 1, 2]];
const CHOICE_CONTROL: [FixtureStep; 3] = [
    FixtureStep::Consume(&["c"], &["v1"], "k0"),
    FixtureStep::Consume(&["c"], &["v1"], "k1"),
    FixtureStep::Produce("c", "v1"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FixtureStep {
    Produce(&'static str, &'static str),
    Consume(&'static [&'static str], &'static [&'static str], &'static str),
}

#[derive(Clone, Copy, Debug)]
enum PinnedRoot {
    StoreGenesis,
    Fixture,
    Merged,
}

impl PinnedRoot {
    fn name(self) -> &'static str {
        match self {
            Self::StoreGenesis => "store-genesis",
            Self::Fixture => "fixture",
            Self::Merged => "merged",
        }
    }

    fn pin(self) -> &'static str {
        match self {
            Self::StoreGenesis => STORE_GENESIS_PIN,
            Self::Fixture => FIXTURE_PIN,
            Self::Merged => MERGED_PIN,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct FiredComm {
    channels: Vec<String>,
    body: String,
    taken: Vec<(String, String)>,
    enabled_after_firing: usize,
}

#[derive(Debug)]
struct StepRecord {
    step: FixtureStep,
    enabled_on_arrival: usize,
    comm: Option<FiredComm>,
}

struct BuiltFixture {
    root: Blake2b256Hash,
    steps: Vec<StepRecord>,
}

struct Session {
    manager: Box<dyn KeyValueStoreManager>,
    slot: Slot,
    view: Space,
}

fn named(names: &[&str]) -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() }

fn channel_hash(name: &str) -> Blake2b256Hash { hash(&name.to_owned()) }

fn bucket_key(names: &[&str]) -> Blake2b256Hash {
    hash_from_hashes(&names.iter().map(|name| channel_hash(name)).collect())
}

fn hex_of(root: &Blake2b256Hash) -> String { hex::encode(&root.0) }

fn store_genesis_root() -> String {
    hex_of(&Blake2b256Hash::from(DurableStateRootV1::store_genesis::<Profile>()))
}

fn assert_pinned(pinned: PinnedRoot, root: &str, context: &str) {
    assert_eq!(
        root,
        pinned.pin(),
        "the {} root differs from its pin {context}; {INTENDED_CHANGE}",
        pinned.name()
    );
}

async fn open_session(directory: &Path) -> Session {
    let mut manager: Box<dyn KeyValueStoreManager> = Box::new(manager_over(directory));
    manager
        .select_rspace_backend("rspace", RSpaceBackendSelection::Durable)
        .await
        .expect("the durable backend is selected before the prefix is used");
    let stores = manager
        .r_space_stores()
        .await
        .expect("the manager builds the RSpace store of the durable prefix");
    let slot = owner_slot(&stores.authority());
    let view = Space::create(stores, matcher())
        .expect("RSpace::create opens a view of the selected durable store");
    Session {
        manager,
        slot,
        view,
    }
}

async fn close(session: Session) {
    let Session {
        mut manager,
        slot,
        view,
    } = session;
    drop(view);
    drop(slot);
    manager
        .shutdown()
        .await
        .expect("the store manager shuts down after its view is dropped");
}

async fn reopen(session: Session, directory: &Path) -> Session {
    close(session).await;
    open_session(directory).await
}

async fn reopened_root(session: &Session) -> Blake2b256Hash {
    let published = published_root(&session.slot);
    assert_eq!(
        session.view.get_root().await,
        published,
        "a view opened after a reopen does not stand at the root the store publishes"
    );
    published
}

fn stage(view: &Space, step: FixtureStep) {
    let store = view.get_store();
    match step {
        FixtureStep::Produce(channel, value) => {
            let channel = channel.to_owned();
            store.put_datum(&channel, Datum::create(&channel, value.to_owned(), false));
        }
        FixtureStep::Consume(channels, patterns, body) => {
            let channels = named(channels);
            let continuation = WaitingContinuation::create(
                &channels,
                &named(patterns),
                &body.to_owned(),
                false,
                BTreeSet::new(),
            );
            assert_eq!(
                store.put_continuation_with_joins(&channels, continuation),
                Some(true),
                "the hot store did not store the continuation of {step:?} as a new one"
            );
        }
    }
}

fn fire(view: &Space, candidate: Candidate) -> FiredComm {
    let (continuation, consumed) = view
        .process_match_found(candidate)
        .expect("the single enabled rendezvous of a fixture step fires");
    let mut taken: Vec<(String, String)> = consumed
        .into_iter()
        .map(|datum| (datum.channel, datum.matched_datum))
        .collect();
    taken.sort_unstable();
    FiredComm {
        channels: continuation.channels,
        body: continuation.continuation,
        taken,
        enabled_after_firing: view.enabled_rendezvous().len(),
    }
}

fn the_fixture_comm() -> FiredComm {
    FiredComm {
        channels: named(&["c"]),
        body: "k1".to_owned(),
        taken: vec![("c".to_owned(), "v1".to_owned())],
        enabled_after_firing: 0,
    }
}

fn operation_of(step: FixtureStep) -> Operation {
    match step {
        FixtureStep::Produce(channel, value) => produce(channel, value),
        FixtureStep::Consume(channels, patterns, body) => consume(channels, patterns, body),
    }
}

fn operations_of(order: &Order) -> Vec<Operation> {
    order
        .iter()
        .map(|&position| operation_of(FIXTURE_STEPS[position]))
        .collect()
}

fn modelled_fixture(order: &Order) -> (Contents, Segment) {
    let mut contents = Contents::default();
    let segment = admit(&mut contents, &operations_of(order));
    assert_eq!(segment.left_out, 0, "the model refused a fixture step of the order {order:?}");
    (contents, segment)
}

async fn build_fixture(session: &Session, order: &Order) -> BuiltFixture {
    let mut steps = Vec::with_capacity(order.len());
    for &position in order {
        let step = FIXTURE_STEPS[position];
        stage(&session.view, step);
        let mut enabled = session.view.enabled_rendezvous();
        let enabled_on_arrival = enabled.len();
        let comm = match enabled_on_arrival {
            0 => None,
            1 => Some(fire(&session.view, enabled.pop().expect("one rendezvous is enabled"))),
            several => panic!(
                "the step {step:?} of the order {order:?} enabled {several} rendezvous, a choice \
                 that a fixture must not hold"
            ),
        };
        steps.push(StepRecord {
            step,
            enabled_on_arrival,
            comm,
        });
    }
    let root = session
        .view
        .create_checkpoint()
        .await
        .expect("the durable view's hard checkpoint publishes the fixture")
        .root;
    let (contents, segment) = modelled_fixture(order);
    let fired_by_the_model: Vec<bool> = segment
        .admitted
        .iter()
        .map(|(_, fired)| fired.is_some())
        .collect();
    let fired_by_the_builder: Vec<bool> =
        steps.iter().map(|record| record.comm.is_some()).collect();
    assert_eq!(
        fired_by_the_builder, fired_by_the_model,
        "the builder fired a COMM at another step than the model in the order {order:?}"
    );
    assert_eq!(
        observe_root(&session.slot, &root),
        expected(&contents),
        "the fixture built in the order {order:?} holds other contents than the model"
    );
    BuiltFixture { root, steps }
}

fn ordered_group_record(names: &[&str], patterns: &[&str], body: &str) -> Vec<u8> {
    let continuation = WaitingContinuation::create(
        &named(names),
        &named(patterns),
        &body.to_owned(),
        false,
        BTreeSet::new(),
    );
    let encoded = encode_continuation_record(&continuation);
    let count = u32::try_from(names.len()).expect("a fixture group holds fewer than 2^32 channels");
    let mut record =
        Vec::with_capacity(GROUP_COUNT_LEN + names.len() * CHANNEL_HASH_LEN + encoded.len());
    record.extend_from_slice(&count.to_le_bytes());
    for name in names {
        record.extend_from_slice(&channel_hash(name).0);
    }
    record.extend_from_slice(&encoded);
    record
}

fn fixed_merge_actions() -> Vec<Action> {
    vec![
        HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryProduce(
            TrieInsertBinaryProduce {
                hash: channel_hash("a"),
                data: vec![encode_datum(&Datum::create(&"a".to_owned(), "v1".to_owned(), false))],
            },
        )),
        HotStoreTrieAction::TrieDeleteAction(TrieDeleteAction::TrieDeleteProduce(
            TrieDeleteProduce::new(channel_hash("b")),
        )),
        HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryConsume(
            TrieInsertBinaryConsume {
                hash: bucket_key(&["a", "b"]),
                continuations: vec![
                    ordered_group_record(&["a", "b"], &["v0", "v0"], "k1"),
                    ordered_group_record(&["b", "a"], &["v0", "v1"], "k1"),
                ],
            },
        )),
        HotStoreTrieAction::TrieDeleteAction(TrieDeleteAction::TrieDeleteConsume(
            TrieDeleteConsume::new(bucket_key(&["c"])),
        )),
    ]
}

fn modelled_merge() -> Contents {
    let mut contents = Contents::default();
    let segment = admit(&mut contents, &[
        produce("a", "v1"),
        consume(&["a", "b"], &["v0", "v0"], "k1"),
        consume(&["b", "a"], &["v0", "v1"], "k1"),
    ]);
    assert_eq!(
        (segment.left_out, segment.comms_by_produce, segment.comms_by_consume),
        (0, 0, 0),
        "the model of the merged state stores every item without a COMM"
    );
    contents
}

fn merge_fixture(session: &Session, fixture_root: &Blake2b256Hash) -> Blake2b256Hash {
    let merged = session
        .view
        .get_history_repository()
        .reset(fixture_root)
        .expect("the durable history repository resets to the fixture root")
        .do_checkpoint(fixed_merge_actions())
        .expect("the fixed merge action list applies to the fixture")
        .root();
    assert_eq!(
        observe_root(&session.slot, &merged),
        expected(&modelled_merge()),
        "the merged state holds other contents than the fixed merge action list names"
    );
    merged
}

async fn computed_roots(prefix: &str) -> [(PinnedRoot, String); 3] {
    let store_genesis = store_genesis_root();
    let scratch = trial_scratch(prefix);
    let session = open_session(scratch.path()).await;
    assert_eq!(
        hex_of(&published_root(&session.slot)),
        store_genesis,
        "a freshly opened store does not publish the store-genesis root"
    );
    assert_eq!(
        hex_of(&session.view.get_root().await),
        store_genesis,
        "a view of a freshly opened store does not stand at the store-genesis root"
    );
    let fixture = build_fixture(&session, &FIXTURE_ORDERS[0]).await.root;
    let merged = merge_fixture(&session, &fixture);
    close(session).await;
    [
        (PinnedRoot::StoreGenesis, store_genesis),
        (PinnedRoot::Fixture, hex_of(&fixture)),
        (PinnedRoot::Merged, hex_of(&merged)),
    ]
}

async fn print_computed_roots() {
    for (pinned, root) in computed_roots("durable-root-pins-child-").await {
        println!("{PIN_LINE} {} {root}", pinned.name());
    }
}

fn roots_reported_by_a_child_process() -> BTreeMap<String, String> {
    let child =
        Command::new(std::env::current_exe().expect("the test binary names its own executable"))
            .args(["--exact", CHILD_TEST, "--nocapture"])
            .env(CHILD_MODE, "1")
            .output()
            .expect("the test binary re-runs itself as a child process");
    let printed = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success(),
        "the child process failed with {}:\nstdout:\n{printed}\nstderr:\n{}",
        child.status,
        String::from_utf8_lossy(&child.stderr)
    );
    let mut reported = BTreeMap::new();
    for (_, report) in printed.lines().filter_map(|line| line.split_once(PIN_LINE)) {
        match report.split_whitespace().collect::<Vec<&str>>().as_slice() {
            [name, root] => assert!(
                reported
                    .insert((*name).to_owned(), (*root).to_owned())
                    .is_none(),
                "the child process reported the {name} root twice"
            ),
            _ => panic!("the child process printed a malformed pin line: {report}"),
        }
    }
    reported
}

async fn check_roots_after_reopen() {
    let scratch = trial_scratch("durable-root-pins-reopen-");
    let directory = scratch.path();
    let session = reopen(open_session(directory).await, directory).await;
    assert_pinned(
        PinnedRoot::StoreGenesis,
        &hex_of(&reopened_root(&session).await),
        "after a reopen of a fresh store",
    );
    build_fixture(&session, &FIXTURE_ORDERS[0]).await;
    let session = reopen(session, directory).await;
    let fixture = reopened_root(&session).await;
    assert_pinned(
        PinnedRoot::Fixture,
        &hex_of(&fixture),
        "after a reopen of the store that published the fixture",
    );
    assert_eq!(
        observe_root(&session.slot, &fixture),
        expected(&modelled_fixture(&FIXTURE_ORDERS[0]).0),
        "the reopened store holds other fixture contents than the model"
    );
    merge_fixture(&session, &fixture);
    let session = reopen(session, directory).await;
    let merged = reopened_root(&session).await;
    assert_pinned(
        PinnedRoot::Merged,
        &hex_of(&merged),
        "after a reopen of the store that published the merge",
    );
    assert_eq!(
        observe_root(&session.slot, &merged),
        expected(&modelled_merge()),
        "the reopened store holds other merged contents than the model"
    );
    close(session).await;
}

async fn check_every_pin() {
    assert_eq!(
        Profile::ID.as_bytes(),
        PINNED_PROFILE,
        "the pins are values of the semantic profile RSpace.Rust.V1"
    );
    for (pinned, root) in computed_roots("durable-root-pins-in-process-").await {
        assert_pinned(pinned, &root, "in this process");
    }
    let reported = roots_reported_by_a_child_process();
    assert_eq!(
        reported.len(),
        PINNED_ROOTS.len(),
        "the child process reported other roots than the pinned ones: {reported:?}"
    );
    for pinned in PINNED_ROOTS {
        let root = reported
            .get(pinned.name())
            .expect("the child process reports a root for every pin");
        assert_pinned(pinned, root, "in a child process");
    }
    check_roots_after_reopen().await;
}

#[tokio::test]
async fn every_pin_matches_in_process_in_a_child_process_and_after_reopen() {
    match std::env::var_os(CHILD_MODE) {
        Some(_) => print_computed_roots().await,
        None => check_every_pin().await,
    }
}

#[tokio::test]
async fn three_operation_orders_reach_the_same_pin() {
    let every_position: Order = std::array::from_fn(|position| position);
    let mut distinct_orders = BTreeSet::new();
    for order in &FIXTURE_ORDERS {
        let mut positions = *order;
        positions.sort_unstable();
        assert_eq!(
            positions, every_position,
            "the order {order:?} is not a permutation of the fixture steps"
        );
        assert!(distinct_orders.insert(*order), "the order {order:?} repeats an earlier order");
        let scratch = trial_scratch("durable-root-pins-order-");
        let session = open_session(scratch.path()).await;
        let built = build_fixture(&session, order).await;
        close(session).await;
        assert_pinned(
            PinnedRoot::Fixture,
            &hex_of(&built.root),
            &format!("for the operation order {order:?}"),
        );
    }
    let scratch = trial_scratch("durable-root-pins-ordinary-");
    let session = open_session(scratch.path()).await;
    let mut contents = Contents::default();
    run(&session.view, &mut contents, &operations_of(&FIXTURE_ORDERS[0]));
    let root = session
        .view
        .create_checkpoint()
        .await
        .expect("the durable view's hard checkpoint publishes the fixture")
        .root;
    assert_eq!(
        observe_root(&session.slot, &root),
        expected(&contents),
        "the fixture performed by ordinary operations holds other contents than the model"
    );
    close(session).await;
    assert_pinned(
        PinnedRoot::Fixture,
        &hex_of(&root),
        "for the first order performed by ordinary produce and consume calls",
    );
}

#[tokio::test]
async fn no_fixture_step_has_a_choice() {
    let mut completed_by_produce = 0_u32;
    let mut completed_by_consume = 0_u32;
    for order in &FIXTURE_ORDERS {
        let scratch = trial_scratch("durable-root-pins-choice-");
        let session = open_session(scratch.path()).await;
        let built = build_fixture(&session, order).await;
        close(session).await;
        let arrivals: Vec<usize> = built
            .steps
            .iter()
            .map(|record| record.enabled_on_arrival)
            .collect();
        assert_eq!(
            arrivals.len(),
            order.len(),
            "the builder did not check every step of the order {order:?}"
        );
        assert!(
            arrivals.iter().all(|&enabled| enabled <= 1),
            "a step of the order {order:?} enabled more than one rendezvous: {arrivals:?}"
        );
        let fired: Vec<(FixtureStep, &FiredComm)> = built
            .steps
            .iter()
            .filter_map(|record| record.comm.as_ref().map(|comm| (record.step, comm)))
            .collect();
        match fired.as_slice() {
            [(FixtureStep::Produce(..), comm)] => {
                completed_by_produce += 1;
                assert_eq!(*comm, &the_fixture_comm(), "the order {order:?} fired another COMM");
            }
            [(FixtureStep::Consume(..), comm)] => {
                completed_by_consume += 1;
                assert_eq!(*comm, &the_fixture_comm(), "the order {order:?} fired another COMM");
            }
            other => panic!(
                "the order {order:?} fired {} COMMs instead of the one of (c) k1 with c!v1: {:?}",
                other.len(),
                built.steps
            ),
        }
    }
    assert_eq!(
        (completed_by_produce, completed_by_consume),
        (2, 1),
        "the orders complete the COMM of the fixture twice with a produce and once with a consume"
    );
    let scratch = trial_scratch("durable-root-pins-choice-control-");
    let session = open_session(scratch.path()).await;
    for step in CHOICE_CONTROL {
        stage(&session.view, step);
    }
    let enabled = session.view.enabled_rendezvous().len();
    close(session).await;
    assert_eq!(
        enabled, 2,
        "two receives on c waiting for one c!v1 are two enabled rendezvous, so the check of the \
         builder sees a choice"
    );
}
