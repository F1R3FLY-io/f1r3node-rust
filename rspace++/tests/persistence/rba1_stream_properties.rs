use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::convert::Infallible;
use std::process::Command;
use std::rc::Rc;

use proptest::prelude::*;
use proptest::test_runner::{RngAlgorithm, TestCaseError, TestRng, TestRunner};

use super::kind1_recovery_protocol_properties::{AllocationMeasurement, measure_allocations};
use super::rba1_generators::{
    AuthorityPlan, AuthorityStore, ChunkPartition, DEEP_SHAPES, DEEPEST_AUTHORITY_DEPTH,
    DeepAuthority, DeepAuthoritySpec, DeepShape, SinkRefusal, UNLOADED_CHANNEL, arb_authority_plan,
    arb_barrier_authority, arb_chunk_partition, arb_deep_authority, arb_hostile_bytes,
    arb_rba1_image, arb_sink_and_chunk_partition, arb_two_level_authority,
    authority_channel_candidates, deep_authority_matrix, empty_bag_act, oracle_act,
    oracle_endpoints, reference_channel_count_field, reference_encode, reference_field_offsets,
    reference_layout, reference_varint,
};
use crate::rspace::data_index::{OuterChannelSlot, RSpaceDataIndex};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::persistence::CanonicalSink;
use crate::rspace::persistence::rba1_codec::{
    RBA1_HASH_DOMAIN, RBA1_MAGIC_AND_VERSION, Rba1DecodeError, Rba1Field, Rba1Image, Rba1ImageView,
    Rba1ValidationError, decode_rba1, encode_rba1, prepare_rba1_checkpoint, rba1_channel_path,
    rba1_checkpoint_digest, rba1_checkpoint_hash_preimage, rba1_inner_bag_act_of_channel,
    validate_rba1,
};
use crate::rspace::persistence::rba1_stream::{
    Rba1ChunkKind, Rba1OuterAuthority, Rba1RetainedBytesMeter, Rba1StreamMeter, Rba1StreamReader,
    Rba1StreamReceipt, Rba1StreamWriteError, Rba1UnmeteredStream, Rba1ValidatedSource,
    write_rba1_checkpoint_stream, write_rba1_stream,
};

const STREAM_PROPERTY_MODULE: &str = "rspace::persistence::tests::rba1_stream_properties::";
const ISOLATED_PROPERTY_ENV: &str = "RSPACE_RBA1_STREAM_ISOLATED_PROPERTY";
const ISOLATED_PROPERTY_COMPLETE: &str = "RBA1 stream isolated property complete:";
const BOUNDED_STACK_BYTES: usize = 256 * 1024;
const HARNESS_STACK_BYTES: usize = 64 * 1024 * 1024;
const MINIMUM_NATIVE_FRAME_BYTES: usize = 16;
const MAXIMUM_VARINT_LEN: usize = 10;
const DEEP_RANDOM_CASES: u32 = 12;
const DEEP_READER_RANDOM_CASES: u32 = 8;
const DEEP_DEPTH_THRESHOLD: usize = 4096;
const FINGERPRINT_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FINGERPRINT_PRIME: u64 = 0x0000_0100_0000_01b3;
const STREAM_SOURCE: &str = include_str!("../../src/rspace/persistence/rba1_stream.rs");
const WRITER_SECTION_START: &str = "pub(crate) trait Rba1OuterAuthority";
const WRITER_SECTION_END: &str = "struct Rba1InnerFrameOffset(u64);";
const READER_SECTION_START: &str = "pub struct Rba1StreamReader";
const WRITER_FORBIDDEN_TOKENS: [&str; 13] = [
    "sort",
    ".collect",
    "BTreeMap",
    "BTreeSet",
    "HashMap",
    "HashSet",
    "VecDeque",
    "Vec<Vec",
    "Vec::new",
    "Vec::with_capacity",
    "vec!",
    "extend_from_slice",
    ".push(",
];
const READER_FORBIDDEN_TOKENS: [&str; 9] = [
    "sort", ".collect", "BTreeMap", "BTreeSet", "HashMap", "HashSet", "VecDeque", "Vec<Vec",
    "Vec<(",
];

type Endpoints = Vec<(Vec<u8>, Option<u64>)>;

fn deterministic_runner(cases: u32) -> TestRunner {
    TestRunner::new_with_rng(
        ProptestConfig {
            cases,
            failure_persistence: None,
            max_shrink_iters: 32,
            ..ProptestConfig::default()
        },
        TestRng::deterministic_rng(RngAlgorithm::ChaCha),
    )
}

fn fail(message: String) -> TestCaseError { TestCaseError::fail(message) }

fn prepared(store: &AuthorityStore, property: &str) -> Result<Rba1Image, TestCaseError> {
    prepare_rba1_checkpoint(store)
        .map_err(|error| fail(format!("{property}: a barrier-free authority was refused: {error}")))
}

fn readable_endpoints(act: &[u8], property: &str) -> Result<Endpoints, TestCaseError> {
    oracle_endpoints(act)
        .map_err(|error| fail(format!("{property}: the ACT image is not canonical: {error}")))
}

fn streamed_bytes(
    store: &AuthorityStore,
    property: &str,
) -> Result<(Vec<u8>, Rba1RetainedBytesMeter), TestCaseError> {
    let mut streamed = Vec::<u8>::new();
    let mut meter = Rba1RetainedBytesMeter::new();
    write_rba1_checkpoint_stream(store, &mut streamed, &mut meter).map_err(|error| {
        fail(format!("{property}: the writer refused a barrier-free authority: {error}"))
    })?;
    Ok((streamed, meter))
}

fn validated_source(bytes: &[u8], property: &str) -> Result<Rba1ValidatedSource, TestCaseError> {
    let mut reader = Rba1StreamReader::with_capacity(bytes.len());
    reader
        .push(bytes)
        .and_then(|()| reader.finish())
        .map_err(|error| {
            fail(format!("{property}: the streaming reader rejected the image: {error}"))
        })
}

fn stream_write_count(image: &Rba1Image) -> usize { 4 + 2 * image.inner_bag_acts.len() }

fn act_object_lengths(image: &Rba1Image) -> Vec<usize> {
    let mut lengths = Vec::with_capacity(1 + image.inner_bag_acts.len());
    lengths.push(image.outer_act.len());
    lengths.extend(image.inner_bag_acts.iter().map(Vec::len));
    lengths
}

fn largest_act_object(image: &Rba1Image) -> usize {
    act_object_lengths(image).into_iter().max().unwrap_or(0)
}

fn expected_stream_chunks(image: &Rba1Image) -> Vec<Vec<u8>> {
    let mut chunks = Vec::with_capacity(3 + image.inner_bag_acts.len());
    chunks.push(RBA1_MAGIC_AND_VERSION.to_vec());
    chunks.push([reference_varint(image.outer_act.len() as u64), image.outer_act.clone()].concat());
    chunks.push(reference_varint(image.inner_bag_acts.len() as u64));
    for inner_bag_act in &image.inner_bag_acts {
        chunks.push([reference_varint(inner_bag_act.len() as u64), inner_bag_act.clone()].concat());
    }
    chunks
}

fn split_at_lengths<'bytes>(bytes: &'bytes [u8], lengths: &[usize]) -> Option<Vec<&'bytes [u8]>> {
    let mut pieces = Vec::with_capacity(lengths.len());
    let mut start = 0usize;
    for length in lengths {
        let end = start.checked_add(*length)?;
        pieces.push(bytes.get(start..end)?);
        start = end;
    }
    match start == bytes.len() {
        true => Some(pieces),
        false => None,
    }
}

fn fingerprint_step(fingerprint: u64, byte: u8) -> u64 {
    (fingerprint ^ u64::from(byte)).wrapping_mul(FINGERPRINT_PRIME)
}

fn fingerprint_of(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(FINGERPRINT_OFFSET, |fingerprint, byte| fingerprint_step(fingerprint, *byte))
}

fn on_stack<T: Send>(name: &str, stack_bytes: usize, operation: impl FnOnce() -> T + Send) -> T {
    std::thread::scope(|scope| {
        let joined = std::thread::Builder::new()
            .name(name.to_owned())
            .stack_size(stack_bytes)
            .spawn_scoped(scope, operation)
            .expect("an RBA1 stream property thread starts")
            .join();
        match joined {
            Ok(value) => value,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    })
}

fn on_bounded_stack<T: Send>(operation: impl FnOnce() -> T + Send) -> T {
    on_stack("rba1-stream-bounded-stack", BOUNDED_STACK_BYTES, operation)
}

fn on_harness_stack<T: Send>(operation: impl FnOnce() -> T + Send) -> T {
    on_stack("rba1-stream-harness", HARNESS_STACK_BYTES, operation)
}

fn run_isolated(test_name: &str, invariant: &str, property: impl FnOnce() + Send) {
    match std::env::var(ISOLATED_PROPERTY_ENV) {
        Ok(requested) if requested == test_name => {
            on_harness_stack(property);
            println!("{ISOLATED_PROPERTY_COMPLETE} {test_name}");
        }
        _ => {
            let executable = std::env::current_exe().expect("the running test binary has a path");
            let output = Command::new(executable)
                .arg("--exact")
                .arg(format!("{STREAM_PROPERTY_MODULE}{test_name}"))
                .arg("--nocapture")
                .arg("--test-threads=1")
                .env(ISOLATED_PROPERTY_ENV, test_name)
                .output()
                .expect("the isolated RBA1 stream property process starts");
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            println!("{test_name}: isolated property output:\n{stdout}");
            let completed = stdout.contains(&format!("{ISOLATED_PROPERTY_COMPLETE} {test_name}"));
            assert!(
                output.status.success() && completed,
                "{invariant}: the isolated property process of {test_name} did not complete \
                 ({}):\nstdout:\n{stdout}\nstderr:\n{stderr}",
                output.status
            );
        }
    }
}

fn for_each_deep_authority(
    property: &str,
    check: impl Fn(&DeepAuthority) -> Result<(), TestCaseError>,
) {
    for spec in deep_authority_matrix() {
        let authority = DeepAuthority::build(spec);
        if let Err(error) = check(&authority) {
            panic!("{property}: the deep-authority matrix case {spec:?} failed: {error}");
        }
    }
    deterministic_runner(DEEP_RANDOM_CASES)
        .run(&arb_deep_authority(), |authority| check(&authority))
        .unwrap_or_else(|error| panic!("{property}: a generated deep authority failed: {error}"));
}

#[cfg(target_os = "linux")]
fn open_descriptor_count() -> Option<usize> {
    Some(std::fs::read_dir("/proc/self/fd").ok()?.count())
}

#[cfg(not(target_os = "linux"))]
fn open_descriptor_count() -> Option<usize> { None }

fn stream_source_section(start_marker: &str, end_marker: Option<&str>) -> Option<&'static str> {
    let start = STREAM_SOURCE.find(start_marker)?;
    let section = &STREAM_SOURCE[start..];
    match end_marker {
        Some(marker) => section.find(marker).map(|end| &section[..end]),
        None => Some(section),
    }
}

fn forbidden_tokens_in(section: &str, tokens: &[&'static str]) -> Vec<&'static str> {
    tokens
        .iter()
        .copied()
        .filter(|token| section.contains(token))
        .collect()
}

#[derive(Debug)]
struct RecordingSink {
    bytes: Vec<u8>,
    write_lengths: Vec<usize>,
}

impl RecordingSink {
    fn with_capacity(encoded_len: usize, writes: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(encoded_len),
            write_lengths: Vec::with_capacity(writes),
        }
    }

    fn writes(&self) -> Vec<&[u8]> {
        let mut writes = Vec::with_capacity(self.write_lengths.len());
        let mut start = 0usize;
        for length in &self.write_lengths {
            writes.push(&self.bytes[start..start + length]);
            start += length;
        }
        writes
    }
}

impl CanonicalSink for RecordingSink {
    type Error = Infallible;

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Self::Error> {
        self.bytes.extend_from_slice(bytes);
        self.write_lengths.push(bytes.len());
        Ok(())
    }
}

#[derive(Debug)]
struct MeasuringSink {
    writes: usize,
    bytes: usize,
    largest_write: usize,
    fingerprint: u64,
}

impl MeasuringSink {
    fn new() -> Self {
        Self {
            writes: 0,
            bytes: 0,
            largest_write: 0,
            fingerprint: FINGERPRINT_OFFSET,
        }
    }
}

impl CanonicalSink for MeasuringSink {
    type Error = Infallible;

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Self::Error> {
        self.writes += 1;
        self.bytes += bytes.len();
        self.largest_write = self.largest_write.max(bytes.len());
        self.fingerprint = bytes
            .iter()
            .fold(self.fingerprint, |fingerprint, byte| fingerprint_step(fingerprint, *byte));
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MeterEvent {
    Materialized(usize),
    Released(usize),
    Chunk(Rba1ChunkKind, usize),
    Absorbed(Vec<u8>),
    WalkStarted,
}

#[derive(Debug)]
struct RecordingMeter {
    events: Vec<MeterEvent>,
}

fn meter_event_count(channel_count: usize) -> usize { 11 + 5 * channel_count }

impl RecordingMeter {
    fn for_channels(channel_count: usize) -> Self {
        Self {
            events: Vec::with_capacity(meter_event_count(channel_count)),
        }
    }

    fn chunks(&self) -> Vec<(Rba1ChunkKind, usize)> {
        self.events
            .iter()
            .filter_map(|event| match event {
                MeterEvent::Chunk(kind, length) => Some((*kind, *length)),
                _ => None,
            })
            .collect()
    }

    fn absorbed(&self) -> Vec<&[u8]> {
        self.events
            .iter()
            .filter_map(|event| match event {
                MeterEvent::Absorbed(bytes) => Some(bytes.as_slice()),
                _ => None,
            })
            .collect()
    }

    fn act_lifecycle(&self) -> Vec<MeterEvent> {
        self.events
            .iter()
            .filter(|event| matches!(event, MeterEvent::Materialized(_) | MeterEvent::Released(_)))
            .cloned()
            .collect()
    }

    fn walks(&self) -> usize {
        self.events
            .iter()
            .filter(|event| matches!(event, MeterEvent::WalkStarted))
            .count()
    }
}

impl Rba1StreamMeter for RecordingMeter {
    fn act_materialized(&mut self, act_len: usize) {
        self.events.push(MeterEvent::Materialized(act_len));
    }

    fn act_released(&mut self, act_len: usize) { self.events.push(MeterEvent::Released(act_len)); }

    fn chunk_emitted(&mut self, kind: Rba1ChunkKind, chunk_len: usize) {
        self.events.push(MeterEvent::Chunk(kind, chunk_len));
    }

    fn hash_absorbed(&mut self, absorbed: &[u8]) {
        self.events.push(MeterEvent::Absorbed(absorbed.to_vec()));
    }

    fn outer_walk_started(&mut self) { self.events.push(MeterEvent::WalkStarted); }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CursorEvent {
    OuterActSerialized(usize),
    EndpointCountRead(usize),
    WalkStarted,
    Visited(Vec<u8>),
    WalkFinished,
    Written(Vec<u8>),
}

fn cursor_event_summaries(events: &[CursorEvent]) -> Vec<String> {
    events
        .iter()
        .map(|event| match event {
            CursorEvent::OuterActSerialized(length) => format!("OuterActSerialized({length})"),
            CursorEvent::EndpointCountRead(count) => format!("EndpointCountRead({count})"),
            CursorEvent::WalkStarted => "WalkStarted".to_owned(),
            CursorEvent::Visited(path) => format!("Visited({} bytes)", path.len()),
            CursorEvent::WalkFinished => "WalkFinished".to_owned(),
            CursorEvent::Written(bytes) => format!("Written({} bytes)", bytes.len()),
        })
        .collect()
}

struct InstrumentedOuterMap<'index> {
    index: &'index RSpaceDataIndex,
    events: Rc<RefCell<Vec<CursorEvent>>>,
}

impl Rba1OuterAuthority for InstrumentedOuterMap<'_> {
    fn rba1_outer_act(&self) -> Vec<u8> {
        let outer_act = self.index.rba1_outer_act();
        self.events
            .borrow_mut()
            .push(CursorEvent::OuterActSerialized(outer_act.len()));
        outer_act
    }

    fn rba1_outer_endpoint_count(&self) -> usize {
        let count = self.index.rba1_outer_endpoint_count();
        self.events
            .borrow_mut()
            .push(CursorEvent::EndpointCountRead(count));
        count
    }

    fn try_visit_rba1_outer_endpoints<E>(
        &self,
        mut visitor: impl FnMut(&[u8], OuterChannelSlot<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        self.events.borrow_mut().push(CursorEvent::WalkStarted);
        let walked = self
            .index
            .try_visit_rba1_outer_endpoints(|channel_path, slot| {
                self.events
                    .borrow_mut()
                    .push(CursorEvent::Visited(channel_path.to_vec()));
                visitor(channel_path, slot)
            });
        self.events.borrow_mut().push(CursorEvent::WalkFinished);
        walked
    }
}

struct EventSink {
    events: Rc<RefCell<Vec<CursorEvent>>>,
}

impl CanonicalSink for EventSink {
    type Error = Infallible;

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Self::Error> {
        self.events
            .borrow_mut()
            .push(CursorEvent::Written(bytes.to_vec()));
        Ok(())
    }
}

struct MiscountingAuthority<'index> {
    index: &'index RSpaceDataIndex,
    declared: usize,
}

impl Rba1OuterAuthority for MiscountingAuthority<'_> {
    fn rba1_outer_act(&self) -> Vec<u8> { self.index.rba1_outer_act() }

    fn rba1_outer_endpoint_count(&self) -> usize { self.declared }

    fn try_visit_rba1_outer_endpoints<E>(
        &self,
        visitor: impl FnMut(&[u8], OuterChannelSlot<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        self.index.try_visit_rba1_outer_endpoints(visitor)
    }
}

fn allocation_profile(measurement: &AllocationMeasurement) -> [u64; 5] {
    [
        measurement.count,
        measurement.total_bytes,
        measurement.max_single_bytes,
        measurement.peak_live_bytes,
        measurement.live_at_end,
    ]
}

fn reference_one_act_at_a_time(index: &RSpaceDataIndex) -> AllocationMeasurement {
    let (walked, measurement) = measure_allocations(|| {
        drop(index.outer_compact_bytes());
        index.try_visit_outer_slots(|_, slot| {
            if let OuterChannelSlot::Loaded(bag) = slot {
                drop(bag.compact_bytes());
            }
            Ok::<(), Infallible>(())
        })
    });
    match walked {
        Ok(()) => measurement,
        Err(never) => match never {},
    }
}

struct MeasuredWrite {
    written: Result<Rba1StreamReceipt, Rba1StreamWriteError<Infallible>>,
    allocations: AllocationMeasurement,
    sink: MeasuringSink,
    meter: Rba1RetainedBytesMeter,
}

fn measured_write(index: &RSpaceDataIndex) -> MeasuredWrite {
    let mut sink = MeasuringSink::new();
    let mut meter = Rba1RetainedBytesMeter::new();
    let (written, allocations) =
        measure_allocations(|| write_rba1_stream(index, &mut sink, &mut meter));
    MeasuredWrite {
        written,
        allocations,
        sink,
        meter,
    }
}

#[derive(Debug, Default)]
struct ChunkCoverage {
    authorities: usize,
    empty_authorities: usize,
    several_inner_frames: usize,
    multi_byte_lengths: usize,
}

#[test]
fn chunks_concatenate_to_the_contiguous_encoding() {
    let coverage = RefCell::new(ChunkCoverage::default());
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            let image = prepared(&authority.store, "RbaStreamInvConcatExact")?;
            let encoded = encode_rba1(&image);
            let mut sink = RecordingSink::with_capacity(encoded.len(), stream_write_count(&image));
            let mut meter = RecordingMeter::for_channels(image.channel_count());
            let receipt = write_rba1_checkpoint_stream(&authority.store, &mut sink, &mut meter)
                .map_err(|error| {
                    fail(format!(
                        "RbaStreamInvConcatExact: the writer refused a barrier-free authority: \
                         {error}"
                    ))
                })?;
            let expected_chunks = expected_stream_chunks(&image);
            let mut expected_kinds = Vec::with_capacity(expected_chunks.len());
            expected_kinds.extend([
                Rba1ChunkKind::Header,
                Rba1ChunkKind::OuterFrame,
                Rba1ChunkKind::ChannelCount,
            ]);
            expected_kinds
                .extend(std::iter::repeat_n(Rba1ChunkKind::InnerFrame, image.channel_count()));
            let chunk_records = meter.chunks();
            let kinds = chunk_records
                .iter()
                .map(|(kind, _)| *kind)
                .collect::<Vec<_>>();
            prop_assert_eq!(
                &kinds,
                &expected_kinds,
                "rba1_stream_chunks RbaStreamInvConcatExact: the writer emits the header, the \
                 outer frame, the count and one frame per inner Bag, in that order"
            );
            let lengths = chunk_records
                .iter()
                .map(|(_, length)| *length)
                .collect::<Vec<_>>();
            let chunks = split_at_lengths(&sink.bytes, &lengths).ok_or_else(|| {
                fail(format!(
                    "rba1_stream_chunks: the recorded chunk lengths {lengths:?} do not partition \
                     the {} emitted bytes",
                    sink.bytes.len()
                ))
            })?;
            let expected_chunk_slices = expected_chunks
                .iter()
                .map(Vec::as_slice)
                .collect::<Vec<_>>();
            prop_assert_eq!(
                &chunks,
                &expected_chunk_slices,
                "rba1_stream_chunks RbaStreamInvConcatExact: every emitted chunk is the formal \
                 chunk (the magic, the outer ACT's frame, the count varint, each inner Bag ACT's \
                 frame)"
            );
            let frames_start = expected_chunks[..3].iter().map(Vec::len).sum::<usize>();
            prop_assert_eq!(
                chunks[3..].concat(),
                encoded[frames_start..].to_vec(),
                "concat_map_encode_frame: the inner frame chunks concatenate to the contiguous \
                 encoder's frame sequence"
            );
            prop_assert_eq!(
                &sink.bytes,
                &encoded,
                "rba1_stream_chunks_concatenate_to_exact_checkpoint RbaStreamInvConcatExact: the \
                 chunks concatenate to encode_rba1 of the prepared image"
            );
            prop_assert_eq!(
                &encoded,
                &reference_encode(&image),
                "rba1_stream_chunks_concatenate_to_exact_checkpoint: encode_rba1 is the formal \
                 layout"
            );
            prop_assert_eq!(
                receipt,
                Rba1StreamReceipt {
                    digest: rba1_checkpoint_digest(&encoded),
                    encoded_len: encoded.len() as u64,
                    channel_count: image.channel_count(),
                },
                "RbaStreamInvConcatExact: the receipt reports the digest, the length and the \
                 channel count of the contiguous encoding"
            );
            let mut counters = coverage.borrow_mut();
            counters.authorities += 1;
            counters.empty_authorities += usize::from(image.channel_count() == 0);
            counters.several_inner_frames += usize::from(image.channel_count() >= 2);
            counters.multi_byte_lengths += usize::from(
                act_object_lengths(&image)
                    .into_iter()
                    .any(|length| length >= 128),
            );
            Ok(())
        })
        .expect("the RBA1 stream chunks concatenate to the contiguous encoding");
    let coverage = coverage.into_inner();
    println!("RBA1 chunks_concatenate_to_the_contiguous_encoding coverage: {coverage:?}");
    assert!(
        coverage.empty_authorities > 0,
        "rba1_stream_chunks: no generated authority was empty, so no stream without inner frames \
         was checked"
    );
    assert!(
        coverage.several_inner_frames > 0,
        "concat_map_encode_frame: no generated image had two or more inner frames"
    );
    assert!(
        coverage.multi_byte_lengths > 0,
        "RbaStreamInvConcatExact: no generated image had a frame length of two varint bytes"
    );
}

#[derive(Debug, Default)]
struct ReaderCoverage {
    accepted: usize,
    framing_refused_while_reading: usize,
    act_errors_deferred_to_finish: usize,
    count_mismatches: usize,
    framing_errors_at_finish: usize,
    partitions_with_empty_chunks: usize,
    bytewise_partitions: usize,
    multi_chunk_partitions: usize,
    deep_images_accepted: usize,
}

struct ChunkedRead {
    result: Result<Rba1ValidatedSource, Rba1ValidationError>,
    first_push_error: Option<Rba1ValidationError>,
    refusals_repeat: bool,
    chunks: usize,
    empty_chunks: usize,
}

fn read_in_chunks(bytes: &[u8], partition: &ChunkPartition) -> ChunkedRead {
    let chunks = partition.split(bytes);
    let mut reader = Rba1StreamReader::new();
    let mut first_push_error = None;
    let mut refusals_repeat = true;
    for chunk in &chunks {
        let pushed = reader.push(chunk);
        match first_push_error.clone() {
            None => first_push_error = pushed.err(),
            Some(first) => refusals_repeat &= pushed == Err(first),
        }
    }
    ChunkedRead {
        result: reader.finish(),
        first_push_error,
        refusals_repeat,
        chunks: chunks.len(),
        empty_chunks: chunks.iter().filter(|chunk| chunk.is_empty()).count(),
    }
}

fn check_source_matches_view(
    source: &Rba1ValidatedSource,
    bytes: &[u8],
    view: &Rba1ImageView<'_>,
) -> Result<(), TestCaseError> {
    prop_assert_eq!(
        source.bytes(),
        bytes,
        "RbaStreamInvDecodeRefinement: the validated source keeps exactly the validated bytes"
    );
    prop_assert_eq!(source.encoded_len(), bytes.len());
    prop_assert_eq!(
        source.digest(),
        rba1_checkpoint_digest(bytes),
        "RbaStreamInvDecodeRefinement: the source's incremental digest is the contiguous digest"
    );
    prop_assert_eq!(
        source.channel_count(),
        view.channel_count(),
        "RbaStreamInvDecodeRefinement: the source has the contiguous decoder's channel count"
    );
    let endpoints = readable_endpoints(view.outer_act, "RbaStreamInvDecodeRefinement")?;
    let mut frame_offsets = Vec::with_capacity(view.channel_count());
    frame_offsets.extend(
        reference_field_offsets(&view.to_image())
            .into_iter()
            .filter_map(|(field, offset)| match field {
                Rba1Field::InnerActLength { .. } => Some(offset),
                Rba1Field::OuterActLength | Rba1Field::ChannelCount => None,
            }),
    );
    prop_assert_eq!(endpoints.len(), frame_offsets.len());
    let endpoint_paths = endpoints
        .iter()
        .map(|(path, _)| path.as_slice())
        .collect::<BTreeSet<_>>();
    for (ordinal, ((path, _), inner_bag_act)) in
        endpoints.iter().zip(&view.inner_bag_acts).enumerate()
    {
        prop_assert!(
            source.is_outer_endpoint_path(path),
            "TLRS-PROP-09 RbaStreamInvDecodeRefinement: outer endpoint {ordinal} is in the \
             source's PathMap"
        );
        prop_assert_eq!(
            source.inner_frame_offset_at_path(path),
            Some(frame_offsets[ordinal]),
            "TLRS-PROP-09 RbaStreamInvDecodeRefinement: the PathMap maps outer endpoint {} to the \
             offset of inner frame {}",
            ordinal,
            ordinal
        );
        prop_assert_eq!(
            source.inner_bag_act_at_path(path),
            Some(*inner_bag_act),
            "TLRS-PROP-09 RbaStreamInvDecodeRefinement: outer endpoint {} resolves to its own \
             inner Bag ACT",
            ordinal
        );
        let mut extended = path.clone();
        extended.push(0);
        for probe in [&path[..path.len().saturating_sub(1)], extended.as_slice()] {
            if !endpoint_paths.contains(probe) {
                prop_assert!(
                    !source.is_outer_endpoint_path(probe),
                    "TLRS-PROP-09: a path that is not an outer endpoint is absent from the source"
                );
                prop_assert_eq!(source.inner_frame_offset_at_path(probe), None);
                prop_assert_eq!(source.inner_bag_act_at_path(probe), None);
            }
        }
    }
    Ok(())
}

fn check_channels_match_view(
    source: &Rba1ValidatedSource,
    view: &Rba1ImageView<'_>,
    channels: &[String],
) -> Result<(), TestCaseError> {
    for channel in channels {
        let expected = rba1_inner_bag_act_of_channel(view, channel).map_err(|error| {
            fail(format!("RbaStreamInvDecodeRefinement: the outer ACT is unreadable: {error}"))
        })?;
        prop_assert_eq!(
            source.is_outer_endpoint(channel),
            expected.is_some(),
            "TLRS-PROP-09 RbaStreamInvDecodeRefinement: is_outer_endpoint agrees with the \
             contiguous image for a channel of {} bytes",
            channel.len()
        );
        prop_assert_eq!(
            source.inner_bag_act(channel),
            expected,
            "TLRS-PROP-09 RbaStreamInvDecodeRefinement: inner_bag_act agrees with the contiguous \
             image"
        );
        match (source.inner_bag(channel), expected) {
            (Ok(Some(bag)), Some(inner_bag_act)) => prop_assert_eq!(
                bag.compact_bytes(),
                inner_bag_act.to_vec(),
                "TLRS-PROP-09 RbaStreamInvDecodeRefinement: inner_bag loads the channel's Bag"
            ),
            (Ok(None), None) => {}
            (loaded, expected) => {
                return Err(fail(format!(
                    "TLRS-PROP-09 RbaStreamInvDecodeRefinement: inner_bag returned {:?} for the \
                     image's {:?}",
                    loaded.map(|bag| bag.map(|bag| bag.compact_bytes().len())),
                    expected.map(<[u8]>::len)
                )));
            }
        }
    }
    Ok(())
}

fn check_chunked_read(
    bytes: &[u8],
    partition: &ChunkPartition,
    channels: &[String],
    coverage: &RefCell<ReaderCoverage>,
) -> Result<Option<Rba1ValidatedSource>, TestCaseError> {
    let read = read_in_chunks(bytes, partition);
    let contiguous = validate_rba1(bytes);
    prop_assert!(
        read.refusals_repeat,
        "RbaStreamInvDecodeRefinement: after a framing refusal every later chunk is refused with \
         the same error"
    );
    match (&read.first_push_error, &contiguous) {
        (None, _) => {}
        (Some(push_error), Err(expected)) => prop_assert_eq!(
            push_error,
            expected,
            "RbaStreamInvDecodeRefinement: a chunk is refused only with the contiguous decoder's \
             own error"
        ),
        (Some(push_error), Ok(_)) => {
            return Err(fail(format!(
                "RbaStreamInvDecodeRefinement: a chunk of a valid image was refused: {push_error}"
            )));
        }
    }
    let mut counters = coverage.borrow_mut();
    counters.partitions_with_empty_chunks += usize::from(read.empty_chunks > 0);
    counters.bytewise_partitions += usize::from(read.chunks == bytes.len() && bytes.len() > 1);
    counters.multi_chunk_partitions += usize::from(read.chunks - read.empty_chunks >= 2);
    match (read.result, contiguous) {
        (Ok(source), Ok(view)) => {
            check_source_matches_view(&source, bytes, &view)?;
            check_channels_match_view(&source, &view, channels)?;
            counters.accepted += 1;
            Ok(Some(source))
        }
        (Err(streamed), Err(expected)) => {
            prop_assert_eq!(
                &streamed,
                &expected,
                "rba1_chunked_decode_refines_contiguous_decode RbaStreamInvDecodeRefinement \
                 TLRS-PROP-09: the chunked reader rejects with exactly the contiguous decoder's \
                 typed error"
            );
            match (&streamed, &read.first_push_error) {
                (Rba1ValidationError::Decode(_), Some(_)) => {
                    counters.framing_refused_while_reading += 1;
                }
                (Rba1ValidationError::Decode(_), None) => counters.framing_errors_at_finish += 1,
                (
                    Rba1ValidationError::InvalidOuterAct(_) |
                    Rba1ValidationError::InvalidInnerAct { .. },
                    _,
                ) => counters.act_errors_deferred_to_finish += 1,
                (Rba1ValidationError::ChannelCountMismatch { .. }, _) => {
                    counters.count_mismatches += 1;
                }
            }
            Ok(None)
        }
        (streamed, expected) => Err(fail(format!(
            "rba1_chunked_decode_refines_contiguous_decode RbaStreamInvDecodeRefinement \
             TLRS-PROP-09: the chunked reader returned {:?} where the contiguous decoder returned \
             {:?}",
            streamed.map(|source| source.encoded_len()),
            expected.map(|view| view.channel_count())
        ))),
    }
}

fn typed_invalid_variants(image: &Rba1Image) -> Vec<Vec<u8>> {
    let inner_bag_acts = image
        .inner_bag_acts
        .iter()
        .map(Vec::as_slice)
        .collect::<Vec<_>>();
    let count = inner_bag_acts.len();
    let mut variants = Vec::with_capacity(4);
    let invalid_outer = reference_layout(&[], count as u64, &inner_bag_acts);
    let mut invalid_outer_with_trailing_byte = invalid_outer.clone();
    invalid_outer_with_trailing_byte.push(0);
    variants.push(invalid_outer_with_trailing_byte);
    variants.push(invalid_outer);
    if let Some((_, leading)) = inner_bag_acts.split_last() {
        variants.push(reference_layout(&image.outer_act, leading.len() as u64, leading));
        let mut damaged = inner_bag_acts.clone();
        damaged[count - 1] = &[];
        variants.push(reference_layout(&image.outer_act, count as u64, &damaged));
    }
    variants
}

fn check_deep_chunked_read(
    authority: &DeepAuthority,
    partition: &ChunkPartition,
    coverage: &RefCell<ReaderCoverage>,
) -> Result<(), TestCaseError> {
    let image = prepared(&authority.store, "TLRS-PROP-09")?;
    let encoded = encode_rba1(&image);
    let mut deep_channels = Vec::with_capacity(authority.plan.channels.len() + 1);
    deep_channels.extend(
        authority
            .plan
            .channels
            .iter()
            .map(|channel| channel.channel.clone()),
    );
    deep_channels.push(UNLOADED_CHANNEL.to_owned());
    let source =
        check_chunked_read(&encoded, partition, &deep_channels, coverage)?.ok_or_else(|| {
            fail(format!(
                "TLRS-PROP-09: the chunked reader rejected the image of {:?}",
                authority.spec
            ))
        })?;
    for channel in &authority.plan.channels {
        prop_assert!(
            source.is_outer_endpoint(&channel.channel),
            "TLRS-PROP-09: a deep channel is an outer endpoint of the validated source"
        );
        let bag = source
            .inner_bag(&channel.channel)
            .map_err(|error| fail(format!("TLRS-PROP-09: a deep Bag does not load: {error}")))?
            .ok_or_else(|| fail("TLRS-PROP-09: a deep channel has no inner Bag".to_owned()))?;
        prop_assert_eq!(
            bag.compact_bytes(),
            channel.expected_bag_act(),
            "TLRS-PROP-09: a deep channel resolves to its own Bag"
        );
    }
    coverage.borrow_mut().deep_images_accepted +=
        usize::from(authority.spec.depth >= DEEP_DEPTH_THRESHOLD);
    Ok(())
}

#[test]
fn chunked_reader_equals_contiguous_decoder() {
    on_harness_stack(|| {
        let reader_section = stream_source_section(READER_SECTION_START, None)
            .expect("the reader section of rba1_stream.rs is found by its marker");
        let flattening = forbidden_tokens_in(reader_section, &READER_FORBIDDEN_TOKENS);
        assert!(
            flattening.is_empty(),
            "TLRS-PROP-09 RbaStreamInvDecodeRefinement: the validated source is a PathMap, never \
             a sorted or flattened list; the reader uses {flattening:?}"
        );
        let channels = authority_channel_candidates();
        let coverage = RefCell::new(ReaderCoverage::default());
        deterministic_runner(64)
            .run(&(arb_rba1_image(), arb_chunk_partition()), |(image, partition)| {
                let encoded = encode_rba1(&image);
                prop_assert!(
                    check_chunked_read(&encoded, &partition, &channels, &coverage)?.is_some(),
                    "RbaStreamInvDecodeRefinement: the chunked reader rejected a valid image"
                );
                for variant in typed_invalid_variants(&image) {
                    prop_assert!(
                        check_chunked_read(&variant, &partition, &channels, &coverage)?.is_none(),
                        "RbaStreamInvDecodeRefinement: a typed invalid variant of a valid image \
                         was accepted"
                    );
                }
                Ok(())
            })
            .expect(
                "the chunked reader equals the contiguous decoder on valid images and variants",
            );
        deterministic_runner(64)
            .run(&(arb_hostile_bytes(), arb_chunk_partition()), |(hostile, partition)| {
                check_chunked_read(&hostile.bytes, &partition, &channels, &coverage)?;
                Ok(())
            })
            .expect("the chunked reader equals the contiguous decoder on hostile bytes");
        let matrix_partitions =
            [ChunkPartition::Whole, ChunkPartition::Bytewise, ChunkPartition::Cyclic {
                lengths: vec![7, 0, 13],
            }];
        for spec in deep_authority_matrix() {
            let authority = DeepAuthority::build(spec);
            for partition in &matrix_partitions {
                if let Err(error) = check_deep_chunked_read(&authority, partition, &coverage) {
                    panic!("TLRS-PROP-09: the deep-authority matrix case {spec:?} failed: {error}");
                }
            }
        }
        deterministic_runner(DEEP_READER_RANDOM_CASES)
            .run(&(arb_deep_authority(), arb_chunk_partition()), |(authority, partition)| {
                check_deep_chunked_read(&authority, &partition, &coverage)
            })
            .expect("the chunked reader equals the contiguous decoder on deep images");
        let coverage = coverage.into_inner();
        println!("RBA1 chunked_reader_equals_contiguous_decoder coverage: {coverage:?}");
        assert!(coverage.accepted > 0, "RbaStreamInvDecodeRefinement: no image was accepted");
        assert!(
            coverage.framing_refused_while_reading > 0,
            "RbaStreamInvDecodeRefinement: no framing error was refused while the chunks arrived"
        );
        assert!(
            coverage.framing_errors_at_finish > 0,
            "RbaStreamInvDecodeRefinement: no framing error (truncation or trailing bytes) was \
             reported at the end of the stream"
        );
        assert!(
            coverage.act_errors_deferred_to_finish > 0,
            "RbaStreamInvDecodeRefinement: no ACT error was deferred to the end of the stream"
        );
        assert!(
            coverage.count_mismatches > 0,
            "RbaStreamInvDecodeRefinement: no channel-count mismatch was rejected"
        );
        assert!(
            coverage.partitions_with_empty_chunks > 0,
            "rba1_chunked_decode_refines_contiguous_decode: no partition had an empty chunk"
        );
        assert!(
            coverage.bytewise_partitions > 0,
            "rba1_chunked_decode_refines_contiguous_decode: no image was read byte by byte"
        );
        assert!(
            coverage.multi_chunk_partitions > 0,
            "MutChunkDecodeDiffers: no image was split into two or more non-empty chunks"
        );
        assert!(
            coverage.deep_images_accepted > 0,
            "TLRS-PROP-09: no deep image (depth of at least {DEEP_DEPTH_THRESHOLD}) was read"
        );
    });
}

#[derive(Debug, Default)]
struct SinkCoverage {
    families: BTreeSet<&'static str>,
    completed: usize,
    refusals: usize,
    empty_partial_writes: usize,
    split_writes: usize,
    non_empty_authorities: usize,
}

#[test]
fn chunked_writer_equals_contiguous_sink() {
    let coverage = RefCell::new(SinkCoverage::default());
    deterministic_runner(64)
        .run(
            &(arb_two_level_authority(), arb_sink_and_chunk_partition()),
            |(authority, sink_plan)| {
                let image = prepared(&authority.store, "RbaStreamInvSinkRefinement")?;
                let encoded = encode_rba1(&image);
                let mut recorded =
                    RecordingSink::with_capacity(encoded.len(), stream_write_count(&image));
                write_rba1_checkpoint_stream(
                    &authority.store,
                    &mut recorded,
                    &mut Rba1UnmeteredStream,
                )
                .map_err(|error| {
                    fail(format!(
                        "RbaStreamInvSinkRefinement: the writer refused a barrier-free authority: \
                         {error}"
                    ))
                })?;
                let mut sink = sink_plan.sink();
                let written = write_rba1_checkpoint_stream(
                    &authority.store,
                    &mut sink,
                    &mut Rba1UnmeteredStream,
                );
                let mut counters = coverage.borrow_mut();
                match sink_plan.refuse_at_write {
                    Some(refused) if refused < recorded.write_lengths.len() => {
                        prop_assert_eq!(
                            written,
                            Err(Rba1StreamWriteError::Sink(SinkRefusal { write: refused })),
                            "RbaStreamInvSinkRefinement: a refusing sink stops the writer with \
                             the sink's own error"
                        );
                        let delivered = recorded.write_lengths[..refused].iter().sum::<usize>();
                        prop_assert_eq!(
                            &sink.state,
                            &sink_plan.contiguous_state(&encoded[..delivered]),
                            "rba1_chunk_writer_refines_contiguous_sink \
                             RbaStreamInvSinkRefinement: before a refusal the sink holds the \
                             contiguous fold of the delivered prefix"
                        );
                        prop_assert_eq!(
                            sink.write_calls,
                            refused + 1,
                            "RbaStreamInvSinkRefinement: the writer makes no write after the \
                             refused one"
                        );
                        prop_assert_eq!(sink.calls_after_refusal, 0);
                        counters.refusals += 1;
                    }
                    _ => {
                        let receipt = written.map_err(|error| {
                            fail(format!(
                                "RbaStreamInvSinkRefinement: the writer failed on an accepting \
                                 sink: {error}"
                            ))
                        })?;
                        prop_assert_eq!(
                            &sink.state,
                            &sink_plan.contiguous_state(&encoded),
                            "rba1_chunk_writer_refines_contiguous_sink \
                             RbaStreamInvSinkRefinement: the {} sink's state after the chunked \
                             stream equals its state after the contiguous encoding",
                            sink_plan.step.family()
                        );
                        prop_assert_eq!(
                            sink.accepted_bytes,
                            encoded.len(),
                            "RbaStreamInvSinkRefinement: the sink accepted every byte of the \
                             encoding"
                        );
                        prop_assert_eq!(receipt.encoded_len, encoded.len() as u64);
                        prop_assert_eq!(sink.write_calls, recorded.write_lengths.len());
                        counters.completed += 1;
                        counters.split_writes +=
                            usize::from(sink.partial_writes > sink.write_calls);
                    }
                }
                counters.families.insert(sink_plan.step.family());
                counters.empty_partial_writes += usize::from(sink.empty_partial_writes > 0);
                counters.non_empty_authorities += usize::from(image.channel_count() > 0);
                Ok(())
            },
        )
        .expect("the chunked writer refines the contiguous sink");
    let coverage = coverage.into_inner();
    println!("RBA1 chunked_writer_equals_contiguous_sink coverage: {coverage:?}");
    assert_eq!(
        coverage.families.len(),
        4,
        "rba1_chunk_writer_refines_contiguous_sink: not every sink family was exercised"
    );
    assert!(coverage.completed > 0, "RbaStreamInvSinkRefinement: no stream completed");
    assert!(coverage.refusals > 0, "RbaStreamInvSinkRefinement: no sink refused a write");
    assert!(
        coverage.empty_partial_writes > 0,
        "RbaStreamInvSinkRefinement: no sink accepted an empty partial write"
    );
    assert!(
        coverage.split_writes > 0,
        "RbaStreamInvSinkRefinement: no sink accepted a write as several partial writes"
    );
    assert!(
        coverage.non_empty_authorities > 0,
        "MutChunkSinkDiffers: no streamed image had an inner frame"
    );
}

#[test]
fn hash_chunks_concatenate_to_the_domain_preimage() {
    let hash_domain: &[u8] = &RBA1_HASH_DOMAIN;
    let several_absorptions = RefCell::new(0usize);
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            let image = prepared(&authority.store, "RbaStreamInvHashConcat")?;
            let preimage = rba1_checkpoint_hash_preimage(&image);
            let mut sink = RecordingSink::with_capacity(
                preimage.len() - hash_domain.len(),
                stream_write_count(&image),
            );
            let mut meter = RecordingMeter::for_channels(image.channel_count());
            let receipt = write_rba1_checkpoint_stream(&authority.store, &mut sink, &mut meter)
                .map_err(|error| {
                    fail(format!(
                        "RbaStreamInvHashConcat: the writer refused a barrier-free authority: \
                         {error}"
                    ))
                })?;
            let absorbed = meter.absorbed();
            prop_assert_eq!(
                absorbed.first().copied(),
                Some(hash_domain),
                "rba1_hash_stream_chunks RbaStreamInvHashConcat: the hash domain is absorbed \
                 before every chunk"
            );
            prop_assert_eq!(
                absorbed.concat(),
                preimage.clone(),
                "rba1_hash_chunks_concatenate_to_exact_domain_preimage RbaStreamInvHashConcat: \
                 the absorbed chunks concatenate to the domain-separated preimage"
            );
            let writes = sink.writes();
            prop_assert_eq!(
                &absorbed[1..],
                writes.as_slice(),
                "RbaStreamInvHashConcat: every emitted piece is absorbed exactly once, in \
                 emission order"
            );
            prop_assert_eq!(
                receipt.digest.to_vec(),
                Blake2b256Hash::new(&preimage).bytes(),
                "rba1_hash_chunks_concatenate_to_exact_domain_preimage RbaStreamInvHashConcat: \
                 the receipt digest is BLAKE2b-256 of the preimage"
            );
            *several_absorptions.borrow_mut() += usize::from(absorbed.len() > 5);
            Ok(())
        })
        .expect("the hashed chunks concatenate to the domain-separated preimage");
    let several_absorptions = several_absorptions.into_inner();
    println!(
        "RBA1 hash_chunks_concatenate_to_the_domain_preimage streams with inner frames: \
         {several_absorptions}"
    );
    assert!(several_absorptions > 0, "RbaStreamInvHashConcat: no stream absorbed an inner frame");
}

#[derive(Debug, Default)]
struct DigestCoverage {
    multi_chunk_partitions: usize,
    partitions_with_empty_chunks: usize,
}

#[test]
fn streamed_digest_equals_contiguous_digest() {
    let coverage = RefCell::new(DigestCoverage::default());
    deterministic_runner(64)
        .run(&(arb_two_level_authority(), arb_chunk_partition()), |(authority, partition)| {
            let image = prepared(&authority.store, "RbaStreamInvHashRefinement")?;
            let encoded = encode_rba1(&image);
            let contiguous_digest = rba1_checkpoint_digest(&encoded);
            let mut meter = RecordingMeter::for_channels(image.channel_count());
            let receipt = write_rba1_checkpoint_stream(
                &authority.store,
                &mut MeasuringSink::new(),
                &mut meter,
            )
            .map_err(|error| {
                fail(format!(
                    "RbaStreamInvHashRefinement: the writer refused a barrier-free authority: \
                     {error}"
                ))
            })?;
            prop_assert_eq!(
                receipt.digest,
                contiguous_digest,
                "rba1_streamed_hash_refines_contiguous_preimage RbaStreamInvHashRefinement: the \
                 writer's incremental digest is the contiguous digest"
            );
            let chunks = partition.split(&encoded);
            let mut reader = Rba1StreamReader::new();
            for chunk in &chunks {
                reader.push(chunk).map_err(|error| {
                    fail(format!("RbaStreamInvHashRefinement: a chunk was refused: {error}"))
                })?;
            }
            let source = reader.finish().map_err(|error| {
                fail(format!("RbaStreamInvHashRefinement: the image was rejected: {error}"))
            })?;
            prop_assert_eq!(
                source.digest(),
                contiguous_digest,
                "rba1_streamed_hash_refines_contiguous_preimage RbaStreamInvHashRefinement: the \
                 reader's incremental digest over any chunk partition is the contiguous digest"
            );
            let preimage = rba1_checkpoint_hash_preimage(&image);
            let chunked_fold = meter
                .absorbed()
                .into_iter()
                .flatten()
                .fold(FINGERPRINT_OFFSET, |state, byte| fingerprint_step(state, *byte));
            prop_assert_eq!(
                chunked_fold,
                fingerprint_of(&preimage),
                "rba1_streamed_hash_refines_contiguous_preimage: an arbitrary byte-step hash \
                 folded over the absorbed chunks equals its fold over the contiguous preimage"
            );
            let mut counters = coverage.borrow_mut();
            counters.multi_chunk_partitions +=
                usize::from(chunks.iter().filter(|chunk| !chunk.is_empty()).count() >= 2);
            counters.partitions_with_empty_chunks +=
                usize::from(chunks.iter().any(|chunk| chunk.is_empty()));
            Ok(())
        })
        .expect("the streamed digest equals the contiguous digest");
    let coverage = coverage.into_inner();
    println!("RBA1 streamed_digest_equals_contiguous_digest coverage: {coverage:?}");
    assert!(
        coverage.multi_chunk_partitions > 0,
        "RbaStreamInvHashRefinement: no image was hashed in two or more non-empty chunks"
    );
    assert!(
        coverage.partitions_with_empty_chunks > 0,
        "RbaStreamInvHashRefinement: no partition had an empty chunk"
    );
}

#[derive(Debug, Default)]
struct BufferCoverage {
    authorities: usize,
    separating: usize,
    deepest: usize,
}

#[test]
fn writer_never_buffers_the_whole_image() {
    run_isolated(
        "writer_never_buffers_the_whole_image",
        "RbaStreamInvNoWholeBuffer streaming_eliminates_the_whole_rspace_buffer",
        || {
            let coverage = RefCell::new(BufferCoverage::default());
            for_each_deep_authority("RbaStreamInvNoWholeBuffer", |authority| {
                let image = prepared(&authority.store, "RbaStreamInvNoWholeBuffer")?;
                let encoded = encode_rba1(&image);
                let index = authority.store.index();
                let reference = on_bounded_stack(|| reference_one_act_at_a_time(index));
                let measured = on_bounded_stack(|| measured_write(index));
                let receipt = measured.written.map_err(|error| {
                    fail(format!(
                        "RbaStreamInvNoWholeBuffer: the writer refused {:?}: {error}",
                        authority.spec
                    ))
                })?;
                prop_assert_eq!(receipt.digest, rba1_checkpoint_digest(&encoded));
                prop_assert_eq!(
                    (measured.sink.bytes, measured.sink.fingerprint),
                    (encoded.len(), fingerprint_of(&encoded)),
                    "RbaStreamInvNoWholeBuffer: the sink received exactly the contiguous encoding"
                );
                prop_assert_eq!(
                    measured.sink.writes,
                    stream_write_count(&image),
                    "RbaStreamInvNoWholeBuffer streaming_eliminates_the_whole_rspace_buffer: the \
                     image reaches the sink as one write per header, length prefix, count and ACT \
                     payload, never as one buffered image"
                );
                prop_assert_eq!(
                    (
                        measured.meter.emitted_chunks(),
                        measured.meter.emitted_bytes(),
                        measured.meter.hashed_bytes()
                    ),
                    (
                        3 + image.channel_count(),
                        encoded.len() as u64,
                        (RBA1_HASH_DOMAIN.len() + encoded.len()) as u64
                    ),
                    "RbaStreamInvNoWholeBuffer: the meter counts one chunk per header, outer \
                     frame, count and inner frame, every emitted byte, and every byte of the hash \
                     preimage"
                );
                let largest_write_bound = largest_act_object(&image).max(MAXIMUM_VARINT_LEN);
                prop_assert!(
                    measured.sink.largest_write <= largest_write_bound,
                    "RbaStreamInvNoWholeBuffer streaming_eliminates_the_whole_rspace_buffer: a \
                     sink write of {} bytes exceeds one ACT object ({largest_write_bound} bytes) \
                     for a {}-byte image",
                    measured.sink.largest_write,
                    encoded.len()
                );
                prop_assert_eq!(
                    allocation_profile(&measured.allocations),
                    allocation_profile(&reference),
                    "RbaStreamInvNoWholeBuffer streaming_eliminates_the_whole_rspace_buffer: the \
                     writer allocates exactly what serializing one ACT object at a time beside \
                     one cursor allocates (count, total, largest, peak, live at end): writer \
                     {:?}, reference {:?}",
                    measured.allocations,
                    reference
                );
                let mut counters = coverage.borrow_mut();
                counters.authorities += 1;
                counters.separating +=
                    usize::from(reference.max_single_bytes < encoded.len() as u64);
                counters.deepest += usize::from(authority.spec.depth == DEEPEST_AUTHORITY_DEPTH);
                Ok(())
            });
            let coverage = coverage.into_inner();
            println!("RBA1 writer_never_buffers_the_whole_image coverage: {coverage:?}");
            assert!(
                coverage.separating > 0,
                "RbaStreamInvNoWholeBuffer: no authority made a whole-image buffer larger than \
                 every allocation of the one-ACT-at-a-time reference"
            );
            assert!(
                coverage.deepest > 0,
                "RbaStreamInvNoWholeBuffer: no authority of depth {DEEPEST_AUTHORITY_DEPTH} was \
                 streamed"
            );
        },
    );
}

#[derive(Debug, Default)]
struct PeakCoverage {
    authorities: usize,
    every_object_measured: usize,
    largest_object_is_inner: usize,
    largest_object_is_outer: usize,
    several_objects_retained_at_once_would_differ: usize,
}

#[test]
fn peak_retained_bytes_are_one_largest_act() {
    run_isolated(
        "peak_retained_bytes_are_one_largest_act",
        "RbaStreamInvPeakOneAct current_peak_materialization_is_exactly_one_largest_act_object",
        || {
            let coverage = RefCell::new(PeakCoverage::default());
            for_each_deep_authority("RbaStreamInvPeakOneAct", |authority| {
                let image = prepared(&authority.store, "RbaStreamInvPeakOneAct")?;
                let lengths = act_object_lengths(&image);
                let maximum_length = largest_act_object(&image);
                let index = authority.store.index();
                let reference = on_bounded_stack(|| reference_one_act_at_a_time(index));
                let measured = on_bounded_stack(|| measured_write(index));
                measured.written.map_err(|error| {
                    fail(format!(
                        "RbaStreamInvPeakOneAct: the writer refused {:?}: {error}",
                        authority.spec
                    ))
                })?;
                let meter = measured.meter;
                prop_assert_eq!(
                    meter.measured_act_objects(),
                    lengths.len(),
                    "witness_maximum_length_antecedent: every ACT object, the outer ACT and each \
                     inner Bag ACT, is measured"
                );
                prop_assert_eq!(
                    meter.peak_retained_act_bytes(),
                    maximum_length,
                    "current_peak_materialization_is_exactly_one_largest_act_object \
                     RbaStreamInvPeakOneAct: the peak retained ACT bytes are exactly the largest \
                     ACT object"
                );
                prop_assert_eq!(meter.largest_act_bytes(), maximum_length);
                prop_assert_eq!(
                    meter.peak_retained_act_objects(),
                    1,
                    "RbaStreamInvPeakOneAct: at most one ACT object is retained at a time"
                );
                for length in &lengths {
                    prop_assert!(
                        *length <= meter.peak_retained_act_bytes(),
                        "every_object_is_bounded_by_maximum_length \
                         every_outer_or_inner_act_fits_the_modeled_peak \
                         RbaStreamInvEveryActFitsPeak: an ACT object of {length} bytes exceeds \
                         the measured peak of {} bytes",
                        meter.peak_retained_act_bytes()
                    );
                }
                prop_assert_eq!(
                    (meter.retained_act_bytes(), meter.retained_act_objects()),
                    (0usize, 0usize),
                    "RbaStreamInvPeakOneAct: no ACT object is retained after the stream"
                );
                let channel_count = image.channel_count();
                let lifecycle = on_bounded_stack(|| {
                    let mut recording = RecordingMeter::for_channels(channel_count);
                    let written =
                        write_rba1_stream(index, &mut MeasuringSink::new(), &mut recording);
                    (written.is_ok(), recording.act_lifecycle())
                });
                let mut expected_lifecycle = Vec::with_capacity(2 * lengths.len());
                for length in &lengths {
                    expected_lifecycle.push(MeterEvent::Materialized(*length));
                    expected_lifecycle.push(MeterEvent::Released(*length));
                }
                prop_assert_eq!(
                    lifecycle,
                    (true, expected_lifecycle),
                    "RbaStreamInvPeakOneAct: each ACT object is materialized, emitted and \
                     released before the next one is materialized"
                );
                prop_assert_eq!(
                    measured.allocations.peak_live_bytes,
                    reference.peak_live_bytes,
                    "Required executable matrix 10 RbaStreamInvPeakOneAct: the writer's peak live \
                     heap is that of materializing one ACT object at a time beside one cursor \
                     (writer {:?}, reference {:?})",
                    measured.allocations,
                    reference
                );
                prop_assert_eq!(
                    measured.allocations.live_at_end,
                    0,
                    "Required executable matrix 10: the writer keeps no scratch after it returns"
                );
                let mut counters = coverage.borrow_mut();
                counters.authorities += 1;
                counters.every_object_measured += usize::from(lengths.len() >= 2);
                counters.largest_object_is_inner +=
                    usize::from(maximum_length > image.outer_act.len());
                counters.largest_object_is_outer +=
                    usize::from(lengths.len() >= 2 && maximum_length == image.outer_act.len());
                counters.several_objects_retained_at_once_would_differ +=
                    usize::from(lengths.iter().sum::<usize>() > maximum_length);
                Ok(())
            });
            let coverage = coverage.into_inner();
            println!("RBA1 peak_retained_bytes_are_one_largest_act coverage: {coverage:?}");
            assert!(
                coverage.every_object_measured > 0,
                "witness_maximum_length_antecedent: no image had an outer ACT and an inner ACT to \
                 measure"
            );
            assert!(
                coverage.largest_object_is_inner > 0,
                "WitnessStreamMaximumLength: no image had its largest ACT object after the first"
            );
            assert!(
                coverage.largest_object_is_outer > 0,
                "WitnessStreamMaximumLength: no image had the outer ACT as its largest object"
            );
            assert!(
                coverage.several_objects_retained_at_once_would_differ > 0,
                "WitnessStreamPeak: no image would have a larger peak if its ACT objects were \
                 retained together"
            );
        },
    );
}

#[derive(Debug, Default)]
struct FrameCountCoverage {
    several_channels: usize,
    loaded_empty_and_non_empty: usize,
    barrier_authorities: usize,
}

#[test]
fn inner_frame_count_equals_channel_count() {
    let coverage = RefCell::new(FrameCountCoverage::default());
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            let (streamed, meter) = streamed_bytes(&authority.store, "RbaStreamInvFrameCount")?;
            let view = decode_rba1(&streamed).map_err(|error| {
                fail(format!(
                    "inner_frame_count_is_exact RbaStreamInvFrameCount: the streamed image does \
                     not decode: {error}"
                ))
            })?;
            let loaded = authority.plan.channels.len();
            prop_assert_eq!(
                view.inner_bag_acts.len(),
                loaded,
                "inner_frame_count_is_exact RbaStreamInvFrameCount: the stream holds exactly one \
                 inner frame per loaded channel"
            );
            prop_assert_eq!(
                reference_channel_count_field(&streamed),
                Some(loaded as u64),
                "inner_frame_count_is_exact RbaStreamInvFrameCount: the count field is the number \
                 of inner frames"
            );
            prop_assert_eq!(
                meter.inner_frame_chunks(),
                loaded,
                "RbaStreamInvFrameCount: the meter counts one inner frame chunk per channel"
            );
            let endpoints = readable_endpoints(view.outer_act, "RbaStreamInvFrameCount")?;
            prop_assert_eq!(
                endpoints.len(),
                loaded,
                "RbaStreamInvFrameCount: the outer ACT has one endpoint per inner frame"
            );
            let source = validated_source(&streamed, "RbaStreamInvFrameCount")?;
            prop_assert_eq!(source.channel_count(), loaded);
            let index = authority.store.index();
            let over_declared = write_rba1_stream(
                &MiscountingAuthority {
                    index,
                    declared: loaded + 1,
                },
                &mut Vec::<u8>::new(),
                &mut Rba1UnmeteredStream,
            );
            prop_assert_eq!(
                over_declared,
                Err(Rba1StreamWriteError::EndpointCountMismatch {
                    declared: loaded + 1,
                    visited: loaded,
                }),
                "inner_frame_count_is_exact RbaStreamInvFrameCount: an authority whose cursor \
                 reaches fewer endpoints than it declares yields no image"
            );
            if let Some(under) = loaded.checked_sub(1) {
                let under_declared = write_rba1_stream(
                    &MiscountingAuthority {
                        index,
                        declared: under,
                    },
                    &mut Vec::<u8>::new(),
                    &mut Rba1UnmeteredStream,
                );
                prop_assert_eq!(
                    under_declared,
                    Err(Rba1StreamWriteError::EndpointCountMismatch {
                        declared: under,
                        visited: loaded,
                    }),
                    "inner_frame_count_is_exact RbaStreamInvFrameCount: an authority whose cursor \
                     reaches more endpoints than it declares yields no image"
                );
            }
            let mut counters = coverage.borrow_mut();
            counters.several_channels += usize::from(loaded >= 2);
            counters.loaded_empty_and_non_empty +=
                usize::from(authority.plan.has_loaded_empty_and_non_empty_channels());
            Ok(())
        })
        .expect("the inner frame count equals the channel count");
    deterministic_runner(64)
        .run(&arb_barrier_authority(), |authority| {
            let mut written = Vec::<u8>::new();
            let refused = write_rba1_checkpoint_stream(
                authority.guard.store(),
                &mut written,
                &mut Rba1UnmeteredStream,
            );
            prop_assert_eq!(
                refused,
                Err(Rba1StreamWriteError::Refused(authority.expected_refusal())),
                "RbaStreamInvFrameCount: a barrier-bearing authority streams no image; the walk \
                 refuses at the first barrier in cursor order"
            );
            prop_assert!(
                validate_rba1(&written).is_err(),
                "RbaStreamInvFrameCount: the bytes written before a refusal never form a valid \
                 image"
            );
            coverage.borrow_mut().barrier_authorities += 1;
            Ok(())
        })
        .expect("a barrier-bearing authority streams no image");
    let coverage = coverage.into_inner();
    println!("RBA1 inner_frame_count_equals_channel_count coverage: {coverage:?}");
    assert!(
        coverage.several_channels > 0,
        "RbaStreamInvFrameCount: no authority had two or more channels"
    );
    assert!(
        coverage.loaded_empty_and_non_empty > 0,
        "RbaStreamInvFrameCount: no authority had both a loaded-empty and a non-empty channel"
    );
    assert!(
        coverage.barrier_authorities > 0,
        "RbaStreamInvFrameCount: no barrier-bearing authority was streamed"
    );
}

#[derive(Debug, Default)]
struct LoadedEmptyCoverage {
    loaded_empty_channels: usize,
    loaded_empty_and_non_empty: usize,
}

#[test]
fn loaded_empty_channel_streams_one_frame() {
    let empty_bag = empty_bag_act();
    let coverage = RefCell::new(LoadedEmptyCoverage::default());
    deterministic_runner(64)
        .run(&arb_authority_plan().prop_map(AuthorityPlan::with_loaded_empty_witness), |plan| {
            let store = plan.build_store();
            let (streamed, meter) = streamed_bytes(&store, "RbaStreamInvLoadedEmptyFrame")?;
            let view = validate_rba1(&streamed).map_err(|error| {
                fail(format!(
                    "loaded_empty_stream_contains_one_inner_frame RbaStreamInvLoadedEmptyFrame: \
                     the streamed image does not validate: {error}"
                ))
            })?;
            let endpoints = readable_endpoints(view.outer_act, "RbaStreamInvLoadedEmptyFrame")?;
            let empty_frames = view
                .inner_bag_acts
                .iter()
                .filter(|inner_bag_act| **inner_bag_act == empty_bag.as_slice())
                .count();
            prop_assert_eq!(
                empty_frames,
                plan.loaded_empty_count(),
                "loaded_empty_stream_contains_one_inner_frame RbaStreamInvLoadedEmptyFrame: each \
                 loaded-empty channel streams exactly one frame, the empty Bag's ACT"
            );
            prop_assert_eq!(meter.inner_frame_chunks(), plan.channels.len());
            let source = validated_source(&streamed, "RbaStreamInvLoadedEmptyFrame")?;
            let mut counters = coverage.borrow_mut();
            for channel in plan
                .channels
                .iter()
                .filter(|channel| channel.is_loaded_empty())
            {
                let marker = channel.marker();
                let ordinal = endpoints
                    .iter()
                    .position(|(path, _)| *path == marker)
                    .ok_or_else(|| {
                        fail(
                            "RbaStreamInvLoadedEmptyFrame: a loaded-empty channel is not an outer \
                             endpoint"
                                .to_owned(),
                        )
                    })?;
                prop_assert_eq!(
                    view.inner_bag_acts[ordinal],
                    empty_bag.as_slice(),
                    "loaded_empty_stream_contains_one_inner_frame RbaStreamInvLoadedEmptyFrame: \
                     the loaded-empty channel's frame is the empty Bag's ACT"
                );
                prop_assert!(
                    source.is_outer_endpoint(&channel.channel),
                    "RbaStreamInvLoadedEmptyFrame: a loaded-empty channel is an outer endpoint of \
                     the validated source"
                );
                prop_assert_eq!(
                    source.inner_bag_act(&channel.channel),
                    Some(empty_bag.as_slice()),
                    "RbaStreamInvLoadedEmptyFrame: the source resolves a loaded-empty channel to \
                     the empty Bag's ACT"
                );
                match source.inner_bag(&channel.channel) {
                    Ok(Some(bag)) => prop_assert!(
                        bag.is_empty(),
                        "RbaStreamInvLoadedEmptyFrame: a loaded-empty channel loads an empty Bag"
                    ),
                    other => {
                        return Err(fail(format!(
                            "RbaStreamInvLoadedEmptyFrame: a loaded-empty channel loaded {:?}",
                            other.map(|bag| bag.map(|bag| bag.compact_bytes().len()))
                        )));
                    }
                }
                let single = AuthorityPlan {
                    channels: vec![channel.clone()],
                };
                let (single_streamed, single_meter) =
                    streamed_bytes(&single.build_store(), "RbaStreamInvLoadedEmptyFrame")?;
                prop_assert_eq!(
                    single_meter.inner_frame_chunks(),
                    1,
                    "loaded_empty_stream_contains_one_inner_frame RbaStreamInvLoadedEmptyFrame: \
                     an authority whose only channel is loaded-empty streams exactly one inner \
                     frame"
                );
                let single_view = decode_rba1(&single_streamed).map_err(|error| {
                    fail(format!(
                        "RbaStreamInvLoadedEmptyFrame: the single-channel stream does not decode: \
                         {error}"
                    ))
                })?;
                prop_assert_eq!(single_view.inner_bag_acts, vec![empty_bag.as_slice()]);
                counters.loaded_empty_channels += 1;
            }
            counters.loaded_empty_and_non_empty +=
                usize::from(plan.has_loaded_empty_and_non_empty_channels());
            Ok(())
        })
        .expect("a loaded-empty channel streams exactly one frame");
    let coverage = coverage.into_inner();
    println!("RBA1 loaded_empty_channel_streams_one_frame coverage: {coverage:?}");
    assert!(
        coverage.loaded_empty_channels > 0,
        "RbaStreamInvLoadedEmptyFrame: no loaded-empty channel was streamed"
    );
    assert!(
        coverage.loaded_empty_and_non_empty > 0,
        "RbaStreamInvLoadedEmptyFrame: no authority had both a loaded-empty and a non-empty \
         channel"
    );
}

#[test]
fn unloaded_channel_streams_no_frame() {
    let unloaded = UNLOADED_CHANNEL.to_owned();
    let unloaded_marker = rba1_channel_path(&unloaded);
    let empty_store = AuthorityStore::new();
    let empty_image = prepare_rba1_checkpoint(&empty_store)
        .expect("RbaStreamInvUnloadedNoFrame: the empty authority prepares an image");
    let mut sink = RecordingSink::with_capacity(
        encode_rba1(&empty_image).len(),
        stream_write_count(&empty_image),
    );
    let mut meter = RecordingMeter::for_channels(empty_image.channel_count());
    let receipt = write_rba1_checkpoint_stream(&empty_store, &mut sink, &mut meter)
        .expect("RbaStreamInvUnloadedNoFrame: the empty authority streams");
    assert_eq!(
        meter
            .chunks()
            .into_iter()
            .map(|(kind, _)| kind)
            .collect::<Vec<_>>(),
        [Rba1ChunkKind::Header, Rba1ChunkKind::OuterFrame, Rba1ChunkKind::ChannelCount],
        "unloaded_stream_contains_no_inner_frame RbaStreamInvUnloadedNoFrame: an authority with \
         no loaded channel streams the header, the outer frame and a zero count, and no inner \
         frame"
    );
    assert_eq!(meter.walks(), 1, "RbaStreamInvUnloadedNoFrame: the empty outer map is walked");
    assert_eq!(receipt.channel_count, 0);
    assert_eq!(reference_channel_count_field(&sink.bytes), Some(0));
    let source = validated_source(&sink.bytes, "RbaStreamInvUnloadedNoFrame")
        .expect("RbaStreamInvUnloadedNoFrame: the empty authority's image validates");
    assert!(
        !source.is_outer_endpoint(&unloaded),
        "RbaStreamInvUnloadedNoFrame: an unloaded channel is not an outer endpoint"
    );
    assert!(
        matches!(source.inner_bag(&unloaded), Ok(None)),
        "RbaStreamInvUnloadedNoFrame: an unloaded channel has no inner Bag"
    );
    let empty_authorities = RefCell::new(0usize);
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            let (streamed, meter) =
                streamed_bytes(&authority.store, "RbaStreamInvUnloadedNoFrame")?;
            let view = validate_rba1(&streamed).map_err(|error| {
                fail(format!(
                    "RbaStreamInvUnloadedNoFrame: the streamed image does not validate: {error}"
                ))
            })?;
            prop_assert_eq!(
                meter.inner_frame_chunks(),
                authority.plan.channels.len(),
                "unloaded_stream_contains_no_inner_frame RbaStreamInvUnloadedNoFrame: only loaded \
                 channels stream frames"
            );
            prop_assert_eq!(
                rba1_inner_bag_act_of_channel(&view, &unloaded),
                Ok(None),
                "unloaded_stream_contains_no_inner_frame RbaStreamInvUnloadedNoFrame: the \
                 unloaded channel has no frame in the stream"
            );
            let endpoints = readable_endpoints(view.outer_act, "RbaStreamInvUnloadedNoFrame")?;
            prop_assert!(
                endpoints.iter().all(|(path, _)| *path != unloaded_marker),
                "RbaStreamInvUnloadedNoFrame: the unloaded channel is not an outer endpoint"
            );
            let source = validated_source(&streamed, "RbaStreamInvUnloadedNoFrame")?;
            prop_assert!(
                !source.is_outer_endpoint(&unloaded),
                "RbaStreamInvUnloadedNoFrame: the validated source does not list the unloaded \
                 channel"
            );
            prop_assert!(
                matches!(source.inner_bag(&unloaded), Ok(None)),
                "RbaStreamInvUnloadedNoFrame: the validated source has no Bag for the unloaded \
                 channel"
            );
            *empty_authorities.borrow_mut() += usize::from(authority.plan.channels.is_empty());
            Ok(())
        })
        .expect("an unloaded channel streams no frame");
    let empty_authorities = empty_authorities.into_inner();
    println!("RBA1 unloaded_channel_streams_no_frame empty authorities: {empty_authorities}");
    assert!(empty_authorities > 0, "RbaStreamInvUnloadedNoFrame: no generated authority was empty");
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TruncationRegion {
    Header,
    OuterLength,
    OuterPayload,
    ChannelCount,
    InnerLength,
    InnerPayload,
    FinalInnerPayload,
}

fn truncation_region(image: &Rba1Image, cut: usize) -> TruncationRegion {
    let offsets = reference_field_offsets(image);
    let Some((field, offset)) = offsets
        .iter()
        .rev()
        .find(|(_, offset)| *offset <= cut)
        .copied()
    else {
        return TruncationRegion::Header;
    };
    match field {
        Rba1Field::OuterActLength => {
            let varint_len = reference_varint(image.outer_act.len() as u64).len();
            match cut < offset + varint_len {
                true => TruncationRegion::OuterLength,
                false => TruncationRegion::OuterPayload,
            }
        }
        Rba1Field::ChannelCount => TruncationRegion::ChannelCount,
        Rba1Field::InnerActLength { index } => {
            let varint_len = reference_varint(image.inner_bag_acts[index].len() as u64).len();
            match (cut < offset + varint_len, index + 1 == image.inner_bag_acts.len()) {
                (true, _) => TruncationRegion::InnerLength,
                (false, false) => TruncationRegion::InnerPayload,
                (false, true) => TruncationRegion::FinalInnerPayload,
            }
        }
    }
}

#[test]
fn every_truncation_is_rejected() {
    let empty_outer = oracle_act(&BTreeMap::new());
    let fixture = [reference_layout(&empty_outer, 1, &[]), vec![2, 42]].concat();
    let fixture_error = Rba1ValidationError::Decode(Rba1DecodeError::FrameOverrun {
        field: Rba1Field::InnerActLength { index: 0 },
        offset: fixture.len() - 2,
        declared: 2,
        available: 1,
    });
    assert_eq!(
        validate_rba1(&fixture).map(|view| view.channel_count()),
        Err(fixture_error.clone()),
        "truncated_inner_length_frame_is_rejected: the contiguous decoder rejects the frame [2, \
         42]"
    );
    let mut whole = Rba1StreamReader::new();
    assert_eq!(whole.push(&fixture), Ok(()));
    assert_eq!(
        whole.finish().map(|source| source.encoded_len()),
        Err(fixture_error.clone()),
        "truncated_inner_length_frame_is_rejected RbaStreamInvTruncationRejected: the streaming \
         reader rejects the frame [2, 42] at the end of the stream"
    );
    let mut bytewise = Rba1StreamReader::new();
    for byte in &fixture {
        assert_eq!(bytewise.push(std::slice::from_ref(byte)), Ok(()));
    }
    assert_eq!(
        bytewise.finish().map(|source| source.encoded_len()),
        Err(fixture_error),
        "truncated_inner_length_frame_is_rejected RbaStreamInvTruncationRejected: the frame [2, \
         42] fed byte by byte is rejected"
    );
    let coverage = RefCell::new(BTreeMap::<TruncationRegion, usize>::new());
    deterministic_runner(64)
        .run(&arb_rba1_image(), |image| {
            let encoded = encode_rba1(&image);
            let mut bytewise = Rba1StreamReader::with_capacity(encoded.len());
            for cut in 0..encoded.len() {
                let prefix = &encoded[..cut];
                let expected = match validate_rba1(prefix) {
                    Ok(_) => {
                        return Err(fail(format!(
                            "RbaStreamInvTruncationRejected: the contiguous decoder accepted the \
                             proper prefix of length {cut}"
                        )));
                    }
                    Err(error) => error,
                };
                let mut whole = Rba1StreamReader::new();
                prop_assert_eq!(
                    whole.push(prefix),
                    Ok(()),
                    "RbaStreamInvTruncationRejected: a proper prefix of a valid image is never \
                     refused before its end"
                );
                prop_assert_eq!(
                    whole.finish().map(|source| source.encoded_len()),
                    Err(expected.clone()),
                    "truncated_inner_length_frame_is_rejected RbaStreamInvTruncationRejected: the \
                     prefix of length {} fed whole is rejected with the contiguous decoder's \
                     typed error",
                    cut
                );
                prop_assert_eq!(
                    bytewise.clone().finish().map(|source| source.encoded_len()),
                    Err(expected),
                    "truncated_inner_length_frame_is_rejected RbaStreamInvTruncationRejected: the \
                     prefix of length {} fed byte by byte is rejected with the contiguous \
                     decoder's typed error",
                    cut
                );
                prop_assert_eq!(bytewise.push(&encoded[cut..cut + 1]), Ok(()));
                *coverage
                    .borrow_mut()
                    .entry(truncation_region(&image, cut))
                    .or_insert(0) += 1;
            }
            prop_assert_eq!(
                bytewise.finish().map(|source| source.encoded_len()),
                Ok(encoded.len()),
                "RbaStreamInvTruncationRejected: the complete image fed byte by byte is accepted"
            );
            Ok(())
        })
        .expect("every truncation of an RBA1 image is rejected");
    let coverage = coverage.into_inner();
    println!("RBA1 every_truncation_is_rejected regions: {coverage:?}");
    for region in [
        TruncationRegion::Header,
        TruncationRegion::OuterLength,
        TruncationRegion::OuterPayload,
        TruncationRegion::ChannelCount,
        TruncationRegion::InnerLength,
        TruncationRegion::InnerPayload,
    ] {
        assert!(
            coverage.get(&region).is_some_and(|count| *count > 0),
            "RbaStreamInvTruncationRejected: no truncation ended in the {region:?} region"
        );
    }
    assert!(
        coverage
            .get(&TruncationRegion::FinalInnerPayload)
            .is_some_and(|count| *count > 0),
        "MutTruncatedFrameAccepted: no truncation ended inside the final inner frame"
    );
}

#[derive(Debug, Default)]
struct ControlCoverage {
    depths: BTreeSet<usize>,
    shapes: BTreeSet<DeepShape>,
    longest_outer_key: usize,
    descriptor_measurements: usize,
}

#[test]
fn writer_control_state_is_constant() {
    run_isolated(
        "writer_control_state_is_constant",
        "RbaStreamInvConstantControl streaming_writer_has_constant_native_control",
        || {
            let coverage = RefCell::new(ControlCoverage::default());
            for_each_deep_authority("RbaStreamInvConstantControl", |authority| {
                let image = prepared(&authority.store, "RbaStreamInvConstantControl")?;
                let encoded = encode_rba1(&image);
                let index = authority.store.index();
                let descriptors_before = open_descriptor_count();
                let (written, sink, meter) = on_bounded_stack(|| {
                    let mut sink = MeasuringSink::new();
                    let mut meter = Rba1RetainedBytesMeter::new();
                    let written = write_rba1_stream(index, &mut sink, &mut meter);
                    (written, sink, meter)
                });
                let descriptors_after = open_descriptor_count();
                let receipt = written.map_err(|error| {
                    fail(format!(
                        "RbaStreamInvConstantControl: the writer refused {:?}: {error}",
                        authority.spec
                    ))
                })?;
                prop_assert_eq!(receipt.encoded_len, encoded.len() as u64);
                prop_assert_eq!(
                    sink.fingerprint,
                    fingerprint_of(&encoded),
                    "RbaStreamInvConstantControl: the bounded-stack writer streams the contiguous \
                     encoding"
                );
                prop_assert_eq!(
                    meter.outer_walks(),
                    1,
                    "streaming_writer_has_constant_native_control RbaStreamInvConstantControl: \
                     the writer walks the outer map with exactly one native cursor, whatever the \
                     depth"
                );
                prop_assert_eq!(
                    descriptors_after,
                    descriptors_before,
                    "Required executable matrix 10 RbaStreamInvConstantControl: the writer opens \
                     no descriptor"
                );
                let mut counters = coverage.borrow_mut();
                counters.depths.insert(authority.spec.depth);
                counters.shapes.insert(authority.spec.shape);
                counters.longest_outer_key = counters
                    .longest_outer_key
                    .max(authority.longest_marker_len());
                counters.descriptor_measurements += usize::from(descriptors_before.is_some());
                Ok(())
            });
            let coverage = coverage.into_inner();
            println!(
                "RBA1 writer_control_state_is_constant coverage: {coverage:?}; every case \
                 completed on a {BOUNDED_STACK_BYTES}-byte stack"
            );
            assert!(
                coverage.depths.contains(&1) && coverage.depths.contains(&DEEPEST_AUTHORITY_DEPTH),
                "RbaStreamInvConstantControl: the same bounded stack was not exercised from depth \
                 1 to depth {DEEPEST_AUTHORITY_DEPTH}"
            );
            assert_eq!(
                coverage.shapes.len(),
                DEEP_SHAPES.len(),
                "RbaStreamInvConstantControl: not every deep shape was streamed"
            );
            assert!(
                coverage.longest_outer_key * MINIMUM_NATIVE_FRAME_BYTES > BOUNDED_STACK_BYTES,
                "MutWriterControlGrows: no outer key was long enough that one native frame of \
                 {MINIMUM_NATIVE_FRAME_BYTES} bytes per key byte would exceed the \
                 {BOUNDED_STACK_BYTES}-byte stack"
            );
            assert!(
                !cfg!(target_os = "linux") || coverage.descriptor_measurements > 0,
                "RbaStreamInvConstantControl: no descriptor count was measured"
            );
        },
    );
}

#[derive(Debug, Default)]
struct DepthCoverage {
    depths: BTreeSet<usize>,
    shapes: BTreeSet<DeepShape>,
    channels_resolved: usize,
}

#[test]
fn writer_accepts_every_depth() {
    run_isolated(
        "writer_accepts_every_depth",
        "RbaStreamInvNoDepthLimit streaming_writer_has_no_configured_traversal_depth_limit",
        || {
            let coverage = RefCell::new(DepthCoverage::default());
            for_each_deep_authority("RbaStreamInvNoDepthLimit", |authority| {
                let image = prepared(&authority.store, "RbaStreamInvNoDepthLimit")?;
                prop_assert_eq!(
                    &image,
                    &authority.plan.expected_image(),
                    "RbaStreamInvNoDepthLimit: the prepared deep image is the oracle's image"
                );
                let encoded = encode_rba1(&image);
                let index = authority.store.index();
                let encoded_len = encoded.len();
                let (written, validated) = on_bounded_stack(|| {
                    let mut reader = Rba1StreamReader::with_capacity(encoded_len);
                    let written = write_rba1_stream(index, &mut reader, &mut Rba1UnmeteredStream);
                    (written, reader.finish())
                });
                let receipt = written.map_err(|error| {
                    fail(format!(
                        "streaming_writer_has_no_configured_traversal_depth_limit \
                         RbaStreamInvNoDepthLimit: the writer refused an authority of depth {} \
                         ({:?}): {error}",
                        authority.spec.depth, authority.spec
                    ))
                })?;
                let source = validated.map_err(|error| {
                    fail(format!(
                        "RbaStreamInvNoDepthLimit: the streamed deep image does not validate: \
                         {error}"
                    ))
                })?;
                prop_assert_eq!(
                    source.bytes(),
                    encoded.as_slice(),
                    "streaming_writer_has_no_configured_traversal_depth_limit \
                     RbaStreamInvNoDepthLimit: the chunks exist and concatenate to encode_rba1 at \
                     every depth"
                );
                prop_assert_eq!(receipt.digest, source.digest());
                for channel in &authority.plan.channels {
                    prop_assert!(
                        source.is_outer_endpoint(&channel.channel),
                        "RbaStreamInvNoDepthLimit: every deep channel is an outer endpoint"
                    );
                    let bag = source
                        .inner_bag(&channel.channel)
                        .map_err(|error| {
                            fail(format!(
                                "RbaStreamInvNoDepthLimit: a deep Bag does not load: {error}"
                            ))
                        })?
                        .ok_or_else(|| {
                            fail("RbaStreamInvNoDepthLimit: a deep channel has no Bag".to_owned())
                        })?;
                    prop_assert_eq!(
                        bag.compact_bytes(),
                        channel.expected_bag_act(),
                        "RbaStreamInvNoDepthLimit: every channel of every depth resolves to its \
                         Bag"
                    );
                }
                prop_assert!(!source.is_outer_endpoint(&UNLOADED_CHANNEL.to_owned()));
                let mut counters = coverage.borrow_mut();
                counters.depths.insert(authority.spec.depth);
                counters.shapes.insert(authority.spec.shape);
                counters.channels_resolved += authority.plan.channels.len();
                Ok(())
            });
            let coverage = coverage.into_inner();
            println!("RBA1 writer_accepts_every_depth coverage: {coverage:?}");
            assert!(
                coverage.depths.contains(&DEEPEST_AUTHORITY_DEPTH),
                "RbaStreamInvNoDepthLimit: no authority of depth {DEEPEST_AUTHORITY_DEPTH} was \
                 streamed"
            );
            assert_eq!(
                coverage.shapes.len(),
                DEEP_SHAPES.len(),
                "RbaStreamInvNoDepthLimit: not every deep shape was streamed"
            );
            assert!(coverage.channels_resolved > 0);
        },
    );
}

#[derive(Debug, Default)]
struct CursorCoverage {
    walks: usize,
    empty_walks: usize,
    several_endpoints: usize,
    deep_branching_walks: usize,
}

fn check_native_cursor_order(
    store: &AuthorityStore,
    plan: &AuthorityPlan,
    spec: Option<DeepAuthoritySpec>,
    coverage: &RefCell<CursorCoverage>,
) -> Result<(), TestCaseError> {
    let index = store.index();
    let cursor_event_capacity = 8 + 3 * plan.channels.len();
    let (written, events) = on_bounded_stack(|| {
        let events = Rc::new(RefCell::new(Vec::with_capacity(cursor_event_capacity)));
        let outer_map = InstrumentedOuterMap {
            index,
            events: Rc::clone(&events),
        };
        let mut sink = EventSink {
            events: Rc::clone(&events),
        };
        let written = write_rba1_stream(&outer_map, &mut sink, &mut Rba1UnmeteredStream);
        drop(sink);
        drop(outer_map);
        let events = Rc::try_unwrap(events)
            .map(RefCell::into_inner)
            .expect("the cursor event log has one owner after the stream");
        (written, events)
    });
    written.map_err(|error| {
        fail(format!(
            "PathMaps stay PathMaps: the writer refused a barrier-free authority: {error}"
        ))
    })?;
    let image = plan.expected_image();
    let encoded = encode_rba1(&image);
    let count = image.channel_count();
    let expected_prefix = [
        CursorEvent::Written(RBA1_MAGIC_AND_VERSION.to_vec()),
        CursorEvent::OuterActSerialized(image.outer_act.len()),
        CursorEvent::Written(reference_varint(image.outer_act.len() as u64)),
        CursorEvent::Written(image.outer_act.clone()),
        CursorEvent::EndpointCountRead(count),
        CursorEvent::Written(reference_varint(count as u64)),
        CursorEvent::WalkStarted,
    ];
    prop_assert!(
        events.get(..expected_prefix.len()) == Some(expected_prefix.as_slice()),
        "PathMaps stay PathMaps: the writer emits the header, serializes the outer map once with \
         PathMap's own serializer, reads its endpoint count once and starts exactly one cursor \
         walk, in that order; found {:?}",
        cursor_event_summaries(&events[..events.len().min(expected_prefix.len())])
    );
    let endpoints = readable_endpoints(&image.outer_act, "PathMaps stay PathMaps")?;
    let walk = &events[expected_prefix.len()..];
    let mut position = 0usize;
    let mut previous_path: Option<&[u8]> = None;
    for (ordinal, ((endpoint_path, _), inner_bag_act)) in
        endpoints.iter().zip(&image.inner_bag_acts).enumerate()
    {
        match walk.get(position..position + 3) {
            Some(
                [
                    CursorEvent::Visited(path),
                    CursorEvent::Written(length_prefix),
                    CursorEvent::Written(payload),
                ],
            ) => {
                prop_assert_eq!(
                    path,
                    endpoint_path,
                    "PathMaps stay PathMaps: visit {} is the outer ACT's endpoint {}, in native \
                     cursor order",
                    ordinal,
                    ordinal
                );
                prop_assert_eq!(length_prefix, &reference_varint(inner_bag_act.len() as u64));
                prop_assert_eq!(
                    payload,
                    inner_bag_act,
                    "PathMaps stay PathMaps: the frame written right after visit {} is that \
                     endpoint's own Bag ACT",
                    ordinal
                );
                if let Some(previous) = previous_path {
                    prop_assert!(
                        previous < path.as_slice(),
                        "PathMaps stay PathMaps: endpoints are visited in strictly increasing \
                         lexicographic order, hence each exactly once"
                    );
                }
                previous_path = Some(path.as_slice());
            }
            other => {
                return Err(fail(format!(
                    "PathMaps stay PathMaps: endpoint {ordinal} is not visited and then framed \
                     before the next visit; the walk shows {:?}",
                    other.map(cursor_event_summaries)
                )));
            }
        }
        position += 3;
    }
    match walk.get(position..) {
        Some([CursorEvent::WalkFinished]) => {}
        other => {
            return Err(fail(format!(
                "PathMaps stay PathMaps: after the last endpoint's frame the walk ends and \
                 nothing more is written; found {:?}",
                other.map(cursor_event_summaries)
            )));
        }
    }
    let streamed = events
        .iter()
        .filter_map(|event| match event {
            CursorEvent::Written(bytes) => Some(bytes.as_slice()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .concat();
    prop_assert_eq!(
        streamed,
        encoded,
        "PathMaps stay PathMaps: the streamed bytes are the contiguous encoding"
    );
    let mut counters = coverage.borrow_mut();
    counters.walks += 1;
    counters.empty_walks += usize::from(count == 0);
    counters.several_endpoints += usize::from(count >= 2);
    counters.deep_branching_walks += usize::from(
        count >= 2 &&
            spec.is_some_and(|spec| {
                spec.depth >= DEEP_DEPTH_THRESHOLD &&
                    matches!(spec.shape, DeepShape::Broom | DeepShape::Comb)
            }),
    );
    Ok(())
}

#[test]
fn writer_streams_native_cursor_order_without_sorting_or_flattening() {
    run_isolated(
        "writer_streams_native_cursor_order_without_sorting_or_flattening",
        "PathMaps stay PathMaps",
        || {
            let writer_section =
                stream_source_section(WRITER_SECTION_START, Some(WRITER_SECTION_END))
                    .expect("the writer section of rba1_stream.rs is found by its markers");
            let forbidden = forbidden_tokens_in(writer_section, &WRITER_FORBIDDEN_TOKENS);
            assert!(
                forbidden.is_empty(),
                "PathMaps stay PathMaps: the writer neither sorts nor collects nor buffers; its \
                 source uses {forbidden:?}"
            );
            let coverage = RefCell::new(CursorCoverage::default());
            deterministic_runner(64)
                .run(&arb_two_level_authority(), |authority| {
                    check_native_cursor_order(&authority.store, &authority.plan, None, &coverage)
                })
                .expect("PathMaps stay PathMaps: the writer streams in native cursor order");
            for_each_deep_authority("PathMaps stay PathMaps", |authority| {
                check_native_cursor_order(
                    &authority.store,
                    &authority.plan,
                    Some(authority.spec),
                    &coverage,
                )
            });
            let coverage = coverage.into_inner();
            println!(
                "RBA1 writer_streams_native_cursor_order_without_sorting_or_flattening coverage: \
                 {coverage:?}"
            );
            assert!(
                coverage.empty_walks > 0,
                "PathMaps stay PathMaps: no empty outer map was walked"
            );
            assert!(
                coverage.several_endpoints > 0,
                "PathMaps stay PathMaps: no outer map with two or more endpoints was walked"
            );
            assert!(
                coverage.deep_branching_walks > 0,
                "PathMaps stay PathMaps: no deep branching outer map was walked"
            );
        },
    );
}
