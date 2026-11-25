use std::collections::BTreeMap;
use std::fmt::Debug;
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use tokio::sync::RwLock;

use super::super::canonical_rebuild_oracle::Entries;
use super::super::checkpoint_real_io_resource::status_bytes;
use super::super::checkpoint_wal::fixture_for_profile;
use super::super::durable_publication::install_checkpoint_image;
use super::super::durable_recovery::checkpoint_image_for_profile;
use super::super::durable_rspace_authority::{Profile, Store, poll_checkpoint_with};
use super::super::kind1_recovery_protocol_properties::{
    AllocationMeasurement, measure_allocations,
};
use super::super::support::{nonzero, trial_scratch};
use super::{
    Occurrences, View, frame_reservation, in_memory_roots, key_bytes, longest_key,
    node_occurrences, pre_frame_walk, projected_endpoints, put_value,
};
use crate::rspace::hot_store::{DurableHotStoreBootstrapLimits, HotStoreInstances};
use crate::rspace::persistence::difference::{StateDifferenceLimits, visit_state_difference};
use crate::rspace::persistence::durable::{
    DurableAdmissionLimitsV1, DurableRSpacePublicationLimitsV1, DurableStateRootV1,
    TrustedSuccessorPolicyV1, recover_read_authority,
};
use crate::rspace::persistence::{
    CanonicalObjectStore, DagTransactionLimits, DurableLimits, EndpointValue, ImmutableObjectStore,
    LogPackDecodeLimits, ObjectDigest, ObjectRefV1, SemanticProfile, SemanticRoots,
};

const PLAN_ENV: &str = "RSPACE_WALK_PLAN";
const PROBE_ELEMENTS: u64 = 1 << 10;
const HEX_DIGITS: &str = "0123456789abcdef";

type Pairs = Vec<(String, String)>;
type Fields = Vec<(&'static str, String)>;

#[derive(Clone, Copy, Debug)]
enum Arm {
    Frame,
    Worklist,
}

#[derive(Clone, Copy, Debug)]
struct Reservation {
    longest_key: u64,
    worklist: u64,
    path: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Walked {
    reads: u64,
    read_bytes: u64,
    differences: u64,
    peak_items: u64,
    peak_path: u64,
    reserved_items: u64,
    reserved_path: u64,
}

enum CellStates {
    Durable { base: Pairs, added: Pairs },
    Memory(Entries),
}

struct Plan(BTreeMap<String, String>);

impl Plan {
    fn parse(text: &str) -> Self {
        Self(
            text.split('\t')
                .map(|field| {
                    let (key, value) = field
                        .split_once('=')
                        .expect("a plan field is a key and a value");
                    (key.to_owned(), value.to_owned())
                })
                .collect(),
        )
    }

    fn text(&self, key: &str) -> &str {
        self.0
            .get(key)
            .unwrap_or_else(|| panic!("the plan has no field {key}"))
    }

    fn number(&self, key: &str) -> u64 {
        self.text(key)
            .parse()
            .unwrap_or_else(|_| panic!("the plan field {key} is not a number"))
    }

    fn arm(&self) -> Arm {
        match self.text("arm") {
            "frame" => Arm::Frame,
            "worklist" => Arm::Worklist,
            arm => panic!("unknown arm {arm}"),
        }
    }

    fn reservation(&self) -> Reservation {
        Reservation {
            longest_key: self.number("longest_key"),
            worklist: self.number("worklist"),
            path: self.number("path"),
        }
    }
}

fn with_value(channels: Vec<String>, value: &str) -> Pairs {
    channels
        .into_iter()
        .map(|channel| (channel, value.to_owned()))
        .collect()
}

fn two_byte_channels(alphabet: usize) -> Vec<String> {
    let bytes = 1..=u8::try_from(alphabet).expect("a wide alphabet has at most 127 bytes");
    bytes
        .clone()
        .flat_map(|first| {
            bytes.clone().map(move |second| {
                String::from_utf8(vec![first, second]).expect("bytes below 128 are UTF-8")
            })
        })
        .collect()
}

fn comb_channels(teeth: usize, spine: &str, tip: &str) -> Vec<String> {
    (0..teeth)
        .map(|depth| format!("{}{tip}", spine.repeat(depth)))
        .collect()
}

fn digit_channels(digits: usize) -> Vec<String> {
    let count = 16usize.pow(u32::try_from(digits).expect("a digit count fits u32"));
    (0..count)
        .map(|number| format!("{number:0digits$x}"))
        .collect()
}

fn repeated_digit_channels(digits: usize) -> Vec<String> {
    HEX_DIGITS
        .chars()
        .map(|digit| digit.to_string().repeat(digits))
        .collect()
}

fn two_byte_entries(keys: usize) -> Entries {
    let side = (0..=256usize)
        .find(|side| side * side == keys)
        .expect("an in-memory cell holds a square number of keys, at most 65536");
    let one = EndpointValue::Multiplicity(nonzero(1));
    let mut entries = Entries::new();
    for first in 0..side {
        for second in 0..side {
            let key = [first, second].map(|byte| u8::try_from(byte).expect("a key byte fits u8"));
            entries.insert(key.to_vec(), one);
        }
    }
    entries
}

fn cell_states(cell: &str) -> CellStates {
    let (shape, size) = cell.split_once(':').expect("a cell is a shape and a size");
    let size: usize = size.parse().expect("a cell size is a number");
    let durable = |base, added| CellStates::Durable { base, added };
    match shape {
        "wide" => durable(Pairs::new(), with_value(two_byte_channels(size), "v")),
        "deep-high" => durable(Pairs::new(), with_value(comb_channels(size, "b", "a"), "v")),
        "deep-low" => durable(Pairs::new(), with_value(comb_channels(size, "a", "b"), "v")),
        "balanced" => durable(Pairs::new(), with_value(digit_channels(size), "v")),
        "sparse" => durable(
            with_value(digit_channels(size), "v"),
            with_value(repeated_digit_channels(size), "w"),
        ),
        "whole" => {
            durable(with_value(digit_channels(size), "v"), with_value(digit_channels(size), "w"))
        }
        "long-key" => {
            let mut base = with_value(digit_channels(2), "v");
            base.push(("z".to_owned(), "v".repeat(size)));
            durable(base, with_value(repeated_digit_channels(2), "w"))
        }
        "memory" => CellStates::Memory(two_byte_entries(size)),
        _ => panic!("unknown shape {shape}"),
    }
}

fn production_limits() -> DurableRSpacePublicationLimitsV1 {
    DurableRSpacePublicationLimitsV1 {
        transaction: DagTransactionLimits::UNBOUNDED,
        recovery: DurableLimits::UNBOUNDED,
        wal: LogPackDecodeLimits::UNBOUNDED,
        admission: DurableAdmissionLimitsV1::UNBOUNDED,
        trusted: TrustedSuccessorPolicyV1::UNBOUNDED,
    }
}

fn recovered(directory: &Path) -> View {
    recover_read_authority::<Profile>(
        directory,
        DurableLimits::UNBOUNDED,
        LogPackDecodeLimits::UNBOUNDED,
        DurableAdmissionLimitsV1::UNBOUNDED,
    )
    .expect("recover a read view of the fixture")
}

fn published(
    directory: &Path,
    base: &Pairs,
    added: &Pairs,
) -> (View, SemanticRoots, SemanticRoots) {
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(directory)
        .expect("create the fixture directory");
    install_checkpoint_image(
        directory,
        &checkpoint_image_for_profile::<Profile>(fixture_for_profile(Profile::ID)),
    );
    let genesis = recovered(directory);
    let hot: Store = Arc::new(
        HotStoreInstances::create_from_durable(&genesis, DurableHotStoreBootstrapLimits::default())
            .expect("start a hot store on the empty state"),
    );
    let gate = Arc::new(RwLock::new(()));
    let mut owner = genesis
        .into_rspace_authority(&hot)
        .unwrap_or_else(|failure| panic!("{:?}", failure.1));
    let mut versions = Vec::with_capacity(2);
    for data in [base, added] {
        for (channel, value) in data {
            put_value(&hot, channel, value);
        }
        versions.push(match data.is_empty() {
            true => owner.state(&hot).expect("read the empty state"),
            false => poll_checkpoint_with(&mut owner, &gate, &hot, production_limits())
                .expect("the owner publishes the state"),
        });
    }
    drop(owner);
    let view = recovered(directory);
    let [previous, current] = versions[..] else {
        panic!("a fixture has a base state and a current state");
    };
    let roots = |manifest| {
        view.resolve(DurableStateRootV1::of_manifest(manifest))
            .expect("a published state is retained and resolves")
            .roots()
    };
    let (current, previous) = (roots(current.manifest()), roots(previous.manifest()));
    (view, current, previous)
}

fn in_memory_states(entries: &Entries) -> (CanonicalObjectStore, SemanticRoots, SemanticRoots) {
    let store = CanonicalObjectStore::new();
    let current = in_memory_roots(&store, entries);
    let base = in_memory_roots(&store, &Entries::new());
    (store, current, base)
}

fn roots_text(roots: SemanticRoots) -> String {
    roots
        .iter()
        .map(|(_, root)| format!("{}:{}", root.digest(), root.encoded_len()))
        .join(",")
}

fn parsed_roots(text: &str) -> SemanticRoots {
    let roots: Vec<ObjectRefV1> = text
        .split(',')
        .map(|root| {
            let (digest, length) = root
                .split_once(':')
                .expect("a root is a digest and a length");
            let digest = hex::decode(digest).expect("a root digest is hexadecimal");
            ObjectRefV1::new(
                ObjectDigest::from_slice(&digest).expect("a root digest has 32 bytes"),
                length.parse().expect("a root length is a number"),
            )
            .expect("a root length includes the envelope")
        })
        .collect();
    let [data_bag, continuation_map, join_bag] = roots[..] else {
        panic!("a state has three namespace roots");
    };
    SemanticRoots {
        data_bag,
        continuation_map,
        join_bag,
    }
}

fn walk_once<S>(
    arm: Arm,
    store: &S,
    from: SemanticRoots,
    to: SemanticRoots,
    reservation: Reservation,
) -> Walked
where
    S: ImmutableObjectStore,
    S::Error: Debug,
{
    match arm {
        Arm::Frame => {
            let report = visit_state_difference(
                store,
                from,
                to,
                reservation.longest_key,
                StateDifferenceLimits {
                    max_object_reads: u64::MAX,
                    max_object_read_bytes: u64::MAX,
                },
                |namespace, path, from_value, to_value| {
                    let _ = std::hint::black_box((namespace, path, from_value, to_value));
                    Ok(())
                },
            )
            .expect("the frame walk succeeds");
            Walked {
                reads: report.object_reads,
                read_bytes: report.object_read_bytes,
                differences: report.differences,
                peak_items: report.maximum_frames,
                peak_path: report.maximum_path_bytes,
                reserved_items: report.reserved_frames,
                reserved_path: report.reserved_path_bytes,
            }
        }
        Arm::Worklist => {
            let report = pre_frame_walk::visit_state_difference(
                store,
                from,
                to,
                pre_frame_walk::StateDifferenceLimits {
                    max_object_reads: u64::MAX,
                    max_object_read_bytes: u64::MAX,
                    max_worklist: reservation.worklist,
                    max_path_bytes: reservation.path,
                },
                |namespace, path, from_value, to_value| {
                    let _ = std::hint::black_box((namespace, path, from_value, to_value));
                    Ok(())
                },
            )
            .expect("the worklist walk succeeds");
            Walked {
                reads: report.object_reads,
                read_bytes: report.object_read_bytes,
                differences: report.differences,
                peak_items: report.maximum_worklist,
                peak_path: report.maximum_path_bytes,
                reserved_items: reservation.worklist,
                reserved_path: reservation.path,
            }
        }
    }
}

fn timed<S>(
    arm: Arm,
    store: &S,
    from: SemanticRoots,
    to: SemanticRoots,
    reservation: Reservation,
    warmup: u64,
    rounds: u64,
) -> (Walked, Vec<u64>, AllocationMeasurement)
where
    S: ImmutableObjectStore,
    S::Error: Debug,
{
    let mut samples =
        Vec::with_capacity(usize::try_from(rounds).expect("a round count fits usize"));
    let mut reference = None;
    let mut same = |walked: Walked| {
        assert_eq!(
            *reference.get_or_insert(walked),
            walked,
            "every walk of one cell and arm reports the same counts"
        );
    };
    for _ in 0..warmup {
        same(walk_once(arm, store, from, to, reservation));
    }
    for _ in 0..rounds {
        let start = Instant::now();
        let walked = std::hint::black_box(walk_once(arm, store, from, to, reservation));
        let elapsed = start.elapsed();
        samples.push(u64::try_from(elapsed.as_nanos()).expect("a walk's nanoseconds fit u64"));
        same(walked);
    }
    let (walked, allocations) =
        measure_allocations(|| walk_once(arm, store, from, to, reservation));
    same(walked);
    (walked, samples, allocations)
}

fn element_bytes() -> (u64, u64) {
    let one = EndpointValue::Multiplicity(nonzero(1));
    let (store, current, base) = in_memory_states(&Entries::from([(b"a".to_vec(), one)]));
    let probe = Reservation {
        longest_key: PROBE_ELEMENTS - 1,
        worklist: PROBE_ELEMENTS,
        path: PROBE_ELEMENTS,
    };
    let reservations =
        [(Arm::Frame, frame_reservation(probe.longest_key)), (Arm::Worklist, probe.worklist)];
    let [frame, item] = reservations.map(|(arm, reserved_elements)| {
        let (_, allocations) = measure_allocations(|| walk_once(arm, &store, current, base, probe));
        assert_eq!(
            allocations.max_single_bytes % reserved_elements,
            0,
            "the largest allocation of a walk on the in-memory store is its element reservation"
        );
        allocations.max_single_bytes / reserved_elements
    });
    (frame, item)
}

fn longest_chain(side: &Occurrences, other: &Occurrences) -> usize {
    let mut ancestors: Vec<(_, &[u8])> = Vec::new();
    let mut longest = 0;
    for (namespace, start, _) in side.difference(other) {
        while let Some((above, prefix)) = ancestors.last().copied() {
            if above == namespace && start.len() > prefix.len() && start.starts_with(prefix) {
                break;
            }
            ancestors.pop();
        }
        ancestors.push((namespace, start.as_slice()));
        longest = longest.max(ancestors.len());
    }
    longest
}

fn fixture_record<S>(
    cell: &str,
    store: &S,
    current: SemanticRoots,
    base: SemanticRoots,
    longest_current_key: u64,
    longest_base_key: u64,
) -> Fields
where
    S: ImmutableObjectStore,
    S::Error: Debug,
{
    let current_occurrences = node_occurrences(store, current);
    let base_occurrences = node_occurrences(store, base);
    let unshared: Vec<u64> = current_occurrences
        .symmetric_difference(&base_occurrences)
        .map(|(_, _, reference)| reference.encoded_len())
        .collect();
    let ample = Reservation {
        longest_key: longest_current_key,
        worklist: u64::try_from(unshared.len()).expect("an occurrence count fits u64") + 1,
        path: longest_current_key.max(longest_base_key) + 1,
    };
    let frame = walk_once(Arm::Frame, store, current, base, ample);
    let loose = walk_once(Arm::Worklist, store, current, base, ample);
    let exact = Reservation {
        longest_key: longest_current_key,
        worklist: loose.peak_items,
        path: loose.peak_path,
    };
    let worklist = walk_once(Arm::Worklist, store, current, base, exact);
    assert_eq!(
        (
            worklist.reads,
            worklist.read_bytes,
            worklist.differences,
            worklist.peak_items,
            worklist.peak_path
        ),
        (loose.reads, loose.read_bytes, loose.differences, loose.peak_items, loose.peak_path),
        "the worklist walk with exact caps repeats the walk with ample caps"
    );
    let (frame_bytes, item_bytes) = element_bytes();
    vec![
        ("cell", cell.to_owned()),
        ("from", roots_text(current)),
        ("to", roots_text(base)),
        ("longest_key", longest_current_key.to_string()),
        ("longest_base_key", longest_base_key.to_string()),
        ("worklist", worklist.peak_items.to_string()),
        ("path", worklist.peak_path.to_string()),
        ("unshared", unshared.len().to_string()),
        ("unshared_bytes", unshared.iter().sum::<u64>().to_string()),
        ("largest_object", unshared.iter().max().copied().unwrap_or(0).to_string()),
        ("chain_from", longest_chain(&current_occurrences, &base_occurrences).to_string()),
        ("chain_to", longest_chain(&base_occurrences, &current_occurrences).to_string()),
        ("frame_reads", frame.reads.to_string()),
        ("frame_read_bytes", frame.read_bytes.to_string()),
        ("frame_differences", frame.differences.to_string()),
        ("frame_peak", frame.peak_items.to_string()),
        ("frame_peak_path", frame.peak_path.to_string()),
        ("worklist_reads", worklist.reads.to_string()),
        ("worklist_read_bytes", worklist.read_bytes.to_string()),
        ("worklist_differences", worklist.differences.to_string()),
        ("frame_bytes", frame_bytes.to_string()),
        ("item_bytes", item_bytes.to_string()),
    ]
}

fn cell_record(cell: &str, directory: Option<&Path>) -> Fields {
    match (cell_states(cell), directory) {
        (CellStates::Durable { base, added }, Some(directory)) => {
            let (view, current, previous) = published(directory, &base, &added);
            fixture_record(
                cell,
                view.verified_state().object_store(),
                current,
                previous,
                longest_key(&projected_endpoints(&view, current)),
                longest_key(&projected_endpoints(&view, previous)),
            )
        }
        (CellStates::Memory(entries), None) => {
            let (store, current, base) = in_memory_states(&entries);
            let longest = key_bytes(entries.keys().map(Vec::len).max().unwrap_or(0));
            fixture_record(cell, &store, current, base, longest, 0)
        }
        (CellStates::Durable { .. }, None) => panic!("the durable cell {cell} needs a fixture"),
        (CellStates::Memory(_), Some(_)) => panic!("the in-memory cell {cell} takes no fixture"),
    }
}

fn rebuilt_in_memory(cell: &str) -> CanonicalObjectStore {
    let CellStates::Memory(entries) = cell_states(cell) else {
        panic!("the durable cell {cell} needs a fixture");
    };
    in_memory_states(&entries).0
}

fn resident(field: &str) -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").expect("read the process status");
    status_bytes(&status, field).expect("the process status has the field")
}

fn emit(tag: &str, fields: &[(&str, String)]) {
    let line = std::iter::once(format!("{tag}\tv1"))
        .chain(fields.iter().map(|(key, value)| format!("{key}={value}")))
        .collect::<Vec<_>>()
        .join("\t");
    let mut output = std::io::stdout().lock();
    writeln!(output, "{line}").expect("write a measurement record");
    output.flush().expect("flush a measurement record");
}

fn time<S>(plan: &Plan, store: &S)
where
    S: ImmutableObjectStore,
    S::Error: Debug,
{
    let (cell, arm) = (plan.text("cell"), plan.arm());
    let (from, to) = (parsed_roots(plan.text("from")), parsed_roots(plan.text("to")));
    let reservation = plan.reservation();
    std::fs::write("/proc/self/clear_refs", "5").expect("reset the peak resident set size");
    let rss_before = resident("VmRSS:");
    let first = walk_once(arm, store, from, to, reservation);
    let (hwm_after, rss_after) = (resident("VmHWM:"), resident("VmRSS:"));
    let (walked, samples, allocations) =
        timed(arm, store, from, to, reservation, plan.number("warmup"), plan.number("rounds"));
    assert_eq!(walked, first, "the later walks repeat the first walk");
    let arm_name = plan.text("arm");
    for (round, nanoseconds) in samples.iter().enumerate() {
        emit("WALK_SAMPLE", &[
            ("cell", cell.to_owned()),
            ("arm", arm_name.to_owned()),
            ("round", round.to_string()),
            ("ns", nanoseconds.to_string()),
        ]);
    }
    emit("WALK_PROCESS", &[
        ("cell", cell.to_owned()),
        ("arm", arm_name.to_owned()),
        ("reads", walked.reads.to_string()),
        ("read_bytes", walked.read_bytes.to_string()),
        ("differences", walked.differences.to_string()),
        ("peak_items", walked.peak_items.to_string()),
        ("peak_path", walked.peak_path.to_string()),
        ("reserved_items", walked.reserved_items.to_string()),
        ("reserved_path", walked.reserved_path.to_string()),
        ("allocations", allocations.count.to_string()),
        ("allocated_bytes", allocations.total_bytes.to_string()),
        ("largest_allocation", allocations.max_single_bytes.to_string()),
        ("peak_live_bytes", allocations.peak_live_bytes.to_string()),
        ("live_at_end", allocations.live_at_end.to_string()),
        ("rss_before", rss_before.to_string()),
        ("hwm_after", hwm_after.to_string()),
        ("rss_after", rss_after.to_string()),
    ]);
}

#[test]
#[ignore = "driven by scripts/bench/state-difference-walks.py"]
fn walk_child() {
    let Some(plan) = std::env::var_os(PLAN_ENV) else {
        return;
    };
    let plan = Plan::parse(plan.to_str().expect("the plan is UTF-8"));
    let (cell, directory) = (plan.text("cell"), plan.0.get("fixture").map(Path::new));
    match (plan.text("mode"), directory) {
        ("build", directory) => emit("WALK_FIXTURE", &cell_record(cell, directory)),
        ("time", Some(directory)) => {
            time(&plan, recovered(directory).verified_state().object_store());
        }
        ("time", None) => time(&plan, &rebuilt_in_memory(cell)),
        (mode, _) => panic!("unknown mode {mode}"),
    }
}

fn plan_of(record: &Fields) -> Plan {
    Plan::parse(
        &record
            .iter()
            .map(|(key, value)| format!("{key}={value}"))
            .collect::<Vec<_>>()
            .join("\t"),
    )
}

fn both_arms<S>(plan: &Plan, store: &S) -> [Walked; 2]
where
    S: ImmutableObjectStore,
    S::Error: Debug,
{
    let (from, to) = (parsed_roots(plan.text("from")), parsed_roots(plan.text("to")));
    [Arm::Frame, Arm::Worklist].map(|arm| {
        let (walked, samples, allocations) = timed(arm, store, from, to, plan.reservation(), 1, 3);
        assert_eq!(samples.len(), 3, "every timed walk gives one sample");
        assert!(
            allocations.count >= 2 && allocations.peak_live_bytes >= allocations.max_single_bytes,
            "a counted walk reserves its elements and its path"
        );
        walked
    })
}

#[test]
fn the_walk_measurement_runs_both_walks_on_the_same_difference() {
    let scratch = trial_scratch("walk-measurement-");
    let directory = scratch.path().join("fixture");
    for (cell, directory) in [("sparse:1", Some(directory.as_path())), ("memory:16", None)] {
        let plan = plan_of(&cell_record(cell, directory));
        let [frame, worklist] = match directory {
            Some(directory) => {
                both_arms(&plan, recovered(directory).verified_state().object_store())
            }
            None => both_arms(&plan, &rebuilt_in_memory(cell)),
        };
        assert_eq!(
            (frame.reads, frame.read_bytes, frame.differences, frame.peak_path),
            (worklist.reads, worklist.read_bytes, worklist.differences, worklist.peak_path),
            "both walks of {cell} read the same objects and visit the same differences"
        );
        assert_eq!(
            (frame.reads, frame.differences),
            (plan.number("unshared"), 16),
            "a walk of {cell} reads every unshared node once and visits the 16 changed endpoints"
        );
        assert_eq!(
            (worklist.peak_items, worklist.reserved_items),
            (plan.number("worklist"), plan.number("worklist")),
            "the worklist walk of {cell} fills exactly the reservation that it was given"
        );
    }
}

#[test]
#[cfg(target_pointer_width = "64")]
fn a_frame_takes_88_bytes_and_a_pending_item_104() {
    assert_eq!(
        element_bytes(),
        (88, 104),
        "the element sizes that the catalog states the memory bounds with"
    );
}
