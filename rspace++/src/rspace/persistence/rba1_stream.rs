use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};

use crate::rspace::bag::{Bag, BagCodecError};
use crate::rspace::data_index::{OuterChannelSlot, RSpaceDataIndex, RSpaceDataStore};
use crate::rspace::guarded_pathmap::{DisposeValue, GuardedPathMap, TeardownBarrier};
use crate::rspace::pathmap_codec::CanonicalCompactTrieCursor;
use crate::rspace::persistence::CanonicalSink;
use crate::rspace::persistence::rba1_codec::{
    RBA1_HASH_DOMAIN, RBA1_MAGIC_AND_VERSION, Rba1DecodeError, Rba1Field, Rba1OuterActError,
    Rba1PrepareError, Rba1ValidationError, rba1_channel_path, read_rba1_frame, read_rba1_varint,
    validate_rba1_inner_bag_act, validate_rba1_outer_act,
};
use crate::rspace::rho_path::RhoPathEncode;

const RBA1_VARINT_MAX_LEN: usize = 10;

pub(crate) trait Rba1OuterAuthority {
    fn rba1_outer_act(&self) -> Vec<u8>;

    fn rba1_outer_endpoint_count(&self) -> usize;

    fn try_visit_rba1_outer_endpoints<E>(
        &self,
        visitor: impl FnMut(&[u8], OuterChannelSlot<'_>) -> Result<(), E>,
    ) -> Result<(), E>;
}

impl Rba1OuterAuthority for RSpaceDataIndex {
    fn rba1_outer_act(&self) -> Vec<u8> { self.outer_compact_bytes() }

    fn rba1_outer_endpoint_count(&self) -> usize { self.loaded_channel_count() }

    fn try_visit_rba1_outer_endpoints<E>(
        &self,
        visitor: impl FnMut(&[u8], OuterChannelSlot<'_>) -> Result<(), E>,
    ) -> Result<(), E> {
        self.try_visit_outer_slots(visitor)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rba1ChunkKind {
    Header,
    OuterFrame,
    ChannelCount,
    InnerFrame,
}

pub trait Rba1StreamMeter {
    fn act_materialized(&mut self, act_len: usize);

    fn act_released(&mut self, act_len: usize);

    fn chunk_emitted(&mut self, kind: Rba1ChunkKind, chunk_len: usize);

    fn hash_absorbed(&mut self, absorbed: &[u8]);

    fn outer_walk_started(&mut self);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rba1UnmeteredStream;

impl Rba1StreamMeter for Rba1UnmeteredStream {
    #[inline]
    fn act_materialized(&mut self, _act_len: usize) {}

    #[inline]
    fn act_released(&mut self, _act_len: usize) {}

    #[inline]
    fn chunk_emitted(&mut self, _kind: Rba1ChunkKind, _chunk_len: usize) {}

    #[inline]
    fn hash_absorbed(&mut self, _absorbed: &[u8]) {}

    #[inline]
    fn outer_walk_started(&mut self) {}
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rba1RetainedBytesMeter {
    retained_act_bytes: usize,
    retained_act_objects: usize,
    peak_retained_act_bytes: usize,
    peak_retained_act_objects: usize,
    measured_act_objects: usize,
    largest_act_bytes: usize,
    emitted_chunks: usize,
    inner_frame_chunks: usize,
    emitted_bytes: u64,
    hashed_bytes: u64,
    outer_walks: usize,
}

impl Rba1RetainedBytesMeter {
    pub fn new() -> Self { Self::default() }

    pub fn retained_act_bytes(&self) -> usize { self.retained_act_bytes }

    pub fn retained_act_objects(&self) -> usize { self.retained_act_objects }

    pub fn peak_retained_act_bytes(&self) -> usize { self.peak_retained_act_bytes }

    pub fn peak_retained_act_objects(&self) -> usize { self.peak_retained_act_objects }

    pub fn measured_act_objects(&self) -> usize { self.measured_act_objects }

    pub fn largest_act_bytes(&self) -> usize { self.largest_act_bytes }

    pub fn emitted_chunks(&self) -> usize { self.emitted_chunks }

    pub fn inner_frame_chunks(&self) -> usize { self.inner_frame_chunks }

    pub fn emitted_bytes(&self) -> u64 { self.emitted_bytes }

    pub fn hashed_bytes(&self) -> u64 { self.hashed_bytes }

    pub fn outer_walks(&self) -> usize { self.outer_walks }
}

impl Rba1StreamMeter for Rba1RetainedBytesMeter {
    fn act_materialized(&mut self, act_len: usize) {
        self.retained_act_bytes = self.retained_act_bytes.saturating_add(act_len);
        self.retained_act_objects = self.retained_act_objects.saturating_add(1);
        self.peak_retained_act_bytes = self.peak_retained_act_bytes.max(self.retained_act_bytes);
        self.peak_retained_act_objects = self
            .peak_retained_act_objects
            .max(self.retained_act_objects);
        self.measured_act_objects = self.measured_act_objects.saturating_add(1);
        self.largest_act_bytes = self.largest_act_bytes.max(act_len);
    }

    fn act_released(&mut self, act_len: usize) {
        self.retained_act_bytes = self.retained_act_bytes.saturating_sub(act_len);
        self.retained_act_objects = self.retained_act_objects.saturating_sub(1);
    }

    fn chunk_emitted(&mut self, kind: Rba1ChunkKind, chunk_len: usize) {
        self.emitted_chunks = self.emitted_chunks.saturating_add(1);
        self.emitted_bytes = self.emitted_bytes.saturating_add(chunk_len as u64);
        match kind {
            Rba1ChunkKind::InnerFrame => {
                self.inner_frame_chunks = self.inner_frame_chunks.saturating_add(1);
            }
            Rba1ChunkKind::Header | Rba1ChunkKind::OuterFrame | Rba1ChunkKind::ChannelCount => {}
        }
    }

    fn hash_absorbed(&mut self, absorbed: &[u8]) {
        self.hashed_bytes = self.hashed_bytes.saturating_add(absorbed.len() as u64);
    }

    fn outer_walk_started(&mut self) { self.outer_walks = self.outer_walks.saturating_add(1); }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rba1StreamReceipt {
    pub digest: [u8; 32],
    pub encoded_len: u64,
    pub channel_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Rba1StreamWriteError<E> {
    #[error("RBA1 stream refused: {0}")]
    Refused(#[source] Rba1PrepareError),
    #[error("RBA1 stream sink rejected a chunk: {0}")]
    Sink(E),
    #[error(
        "RBA1 stream refused: the authority declared {declared} outer endpoints and its cursor \
         reached {visited}"
    )]
    EndpointCountMismatch { declared: usize, visited: usize },
}

struct Rba1StreamEmitter<'run, S, M> {
    sink: &'run mut S,
    meter: &'run mut M,
    hasher: Blake2b<U32>,
    emitted_len: u64,
}

impl<'run, S, M> Rba1StreamEmitter<'run, S, M>
where
    S: CanonicalSink,
    M: Rba1StreamMeter,
{
    fn new(sink: &'run mut S, meter: &'run mut M) -> Self {
        let mut hasher = Blake2b::<U32>::new();
        hasher.update(RBA1_HASH_DOMAIN);
        meter.hash_absorbed(&RBA1_HASH_DOMAIN);
        Self {
            sink,
            meter,
            hasher,
            emitted_len: 0,
        }
    }

    fn emit(&mut self, bytes: &[u8]) -> Result<(), Rba1StreamWriteError<S::Error>> {
        self.sink
            .write_all(bytes)
            .map_err(Rba1StreamWriteError::Sink)?;
        self.hasher.update(bytes);
        self.meter.hash_absorbed(bytes);
        self.emitted_len = self.emitted_len.saturating_add(bytes.len() as u64);
        Ok(())
    }

    fn emit_header(&mut self) -> Result<(), Rba1StreamWriteError<S::Error>> {
        self.emit(&RBA1_MAGIC_AND_VERSION)?;
        self.meter
            .chunk_emitted(Rba1ChunkKind::Header, RBA1_MAGIC_AND_VERSION.len());
        Ok(())
    }

    fn emit_channel_count(
        &mut self,
        channel_count: usize,
    ) -> Result<(), Rba1StreamWriteError<S::Error>> {
        let mut scratch = [0u8; RBA1_VARINT_MAX_LEN];
        let encoded_count = rba1_varint_bytes(channel_count as u64, &mut scratch);
        self.emit(encoded_count)?;
        self.meter
            .chunk_emitted(Rba1ChunkKind::ChannelCount, encoded_count.len());
        Ok(())
    }

    fn emit_act_frame(
        &mut self,
        kind: Rba1ChunkKind,
        act: Vec<u8>,
    ) -> Result<(), Rba1StreamWriteError<S::Error>> {
        self.meter.act_materialized(act.len());
        let emitted = self.emit_frame(kind, &act);
        self.meter.act_released(act.len());
        emitted
    }

    fn emit_frame(
        &mut self,
        kind: Rba1ChunkKind,
        payload: &[u8],
    ) -> Result<(), Rba1StreamWriteError<S::Error>> {
        let mut scratch = [0u8; RBA1_VARINT_MAX_LEN];
        let length_prefix = rba1_varint_bytes(payload.len() as u64, &mut scratch);
        self.emit(length_prefix)?;
        self.emit(payload)?;
        self.meter
            .chunk_emitted(kind, length_prefix.len() + payload.len());
        Ok(())
    }

    fn finish(self, channel_count: usize) -> Rba1StreamReceipt {
        Rba1StreamReceipt {
            digest: self.hasher.finalize().into(),
            encoded_len: self.emitted_len,
            channel_count,
        }
    }
}

fn rba1_varint_bytes(value: u64, scratch: &mut [u8; RBA1_VARINT_MAX_LEN]) -> &[u8] {
    let mut remaining = value;
    let mut length = 0usize;
    while remaining >= 0x80 {
        scratch[length] = ((remaining & 0x7f) as u8) | 0x80;
        remaining >>= 7;
        length += 1;
    }
    scratch[length] = remaining as u8;
    &scratch[..=length]
}

pub fn write_rba1_checkpoint_stream<C, A, S, M>(
    store: &RSpaceDataStore<C, A>,
    sink: &mut S,
    meter: &mut M,
) -> Result<Rba1StreamReceipt, Rba1StreamWriteError<S::Error>>
where
    A: Clone,
    S: CanonicalSink,
    M: Rba1StreamMeter,
{
    write_rba1_stream(store.index(), sink, meter)
}

pub(crate) fn write_rba1_stream<A, S, M>(
    authority: &A,
    sink: &mut S,
    meter: &mut M,
) -> Result<Rba1StreamReceipt, Rba1StreamWriteError<S::Error>>
where
    A: Rba1OuterAuthority,
    S: CanonicalSink,
    M: Rba1StreamMeter,
{
    let mut emitter = Rba1StreamEmitter::new(sink, meter);
    emitter.emit_header()?;
    emitter.emit_act_frame(Rba1ChunkKind::OuterFrame, authority.rba1_outer_act())?;
    let declared = authority.rba1_outer_endpoint_count();
    emitter.emit_channel_count(declared)?;
    emitter.meter.outer_walk_started();
    let mut visited = 0usize;
    authority.try_visit_rba1_outer_endpoints(|_channel_path, slot| {
        match (slot, visited < declared) {
            (OuterChannelSlot::SyntheticBarrier, _) => {
                Err(Rba1StreamWriteError::Refused(Rba1PrepareError::BarrierBearingAuthority {
                    endpoint_ordinal: visited,
                }))
            }
            (OuterChannelSlot::Loaded(_), false) => {
                Err(Rba1StreamWriteError::EndpointCountMismatch {
                    declared,
                    visited: visited + 1,
                })
            }
            (OuterChannelSlot::Loaded(bag), true) => {
                emitter.emit_act_frame(Rba1ChunkKind::InnerFrame, bag.compact_bytes())?;
                visited += 1;
                Ok(())
            }
        }
    })?;
    match visited == declared {
        true => Ok(emitter.finish(visited)),
        false => Err(Rba1StreamWriteError::EndpointCountMismatch { declared, visited }),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rba1InnerFrameOffset(u64);

impl Rba1InnerFrameOffset {
    fn from_offset(offset: usize) -> Self { Self(offset as u64) }

    fn offset(self) -> Option<usize> { usize::try_from(self.0).ok() }
}

#[derive(Clone, Copy, Debug, Default)]
struct Rba1InnerFrameOffsetDisposer;

impl DisposeValue<Rba1InnerFrameOffset> for Rba1InnerFrameOffsetDisposer {
    #[inline]
    fn dispose(&self, _value: Rba1InnerFrameOffset) {}
}

#[derive(Clone, Copy, Debug, Default)]
struct Rba1InnerFrameOffsetBarrier;

impl TeardownBarrier<Rba1InnerFrameOffset> for Rba1InnerFrameOffsetBarrier {
    #[inline]
    fn make_barrier() -> Rba1InnerFrameOffset { Rba1InnerFrameOffset(0) }
}

type Rba1ChannelIndex =
    GuardedPathMap<Rba1InnerFrameOffset, Rba1InnerFrameOffsetDisposer, Rba1InnerFrameOffsetBarrier>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rba1ReadPosition {
    Header,
    OuterFrame,
    ChannelCount,
    InnerFrame,
    Complete,
}

#[derive(Clone)]
pub struct Rba1StreamReader {
    received: Vec<u8>,
    hasher: Blake2b<U32>,
    position: Rba1ReadPosition,
    cursor: usize,
    outer_act: Range<usize>,
    outer_endpoint_count: usize,
    channel_count: u64,
    first_inner_frame: usize,
    inner_frames_read: usize,
    framing_error: Option<Rba1DecodeError>,
    act_error: Option<Rba1ValidationError>,
}

impl Default for Rba1StreamReader {
    fn default() -> Self { Self::new() }
}

impl Rba1StreamReader {
    pub fn new() -> Self {
        let mut hasher = Blake2b::<U32>::new();
        hasher.update(RBA1_HASH_DOMAIN);
        Self {
            received: Vec::new(),
            hasher,
            position: Rba1ReadPosition::Header,
            cursor: 0,
            outer_act: 0..0,
            outer_endpoint_count: 0,
            channel_count: 0,
            first_inner_frame: 0,
            inner_frames_read: 0,
            framing_error: None,
            act_error: None,
        }
    }

    pub fn with_capacity(expected_len: usize) -> Self {
        let mut reader = Self::new();
        match reader.received.try_reserve_exact(expected_len) {
            Ok(()) => reader,
            Err(_) => Self::new(),
        }
    }

    pub fn push(&mut self, chunk: &[u8]) -> Result<(), Rba1ValidationError> {
        if let Some(error) = &self.framing_error {
            return Err(Rba1ValidationError::Decode(error.clone()));
        }
        self.hasher.update(chunk);
        self.received.extend_from_slice(chunk);
        match self.advance() {
            Ok(()) => Ok(()),
            Err(error) => {
                self.framing_error = Some(error.clone());
                Err(Rba1ValidationError::Decode(error))
            }
        }
    }

    fn advance(&mut self) -> Result<(), Rba1DecodeError> {
        loop {
            match self.position {
                Rba1ReadPosition::Header => match self.received.as_slice() {
                    [b'R', b'B', b'A', 0x01, ..] => {
                        self.cursor = RBA1_MAGIC_AND_VERSION.len();
                        self.position = Rba1ReadPosition::OuterFrame;
                    }
                    [b'R', b'B', b'A', version, ..] => {
                        return Err(Rba1DecodeError::WrongVersion { found: *version });
                    }
                    [first, second, third, _, ..] => {
                        return Err(Rba1DecodeError::WrongMagic {
                            found: [*first, *second, *third],
                        });
                    }
                    _ => return Ok(()),
                },
                Rba1ReadPosition::OuterFrame => {
                    match read_rba1_frame(&self.received, self.cursor, Rba1Field::OuterActLength) {
                        Ok((outer_act, after_outer_act)) => {
                            match validate_rba1_outer_act(outer_act) {
                                Ok(endpoint_count) => self.outer_endpoint_count = endpoint_count,
                                Err(error) => {
                                    self.act_error =
                                        Some(Rba1ValidationError::InvalidOuterAct(error));
                                }
                            }
                            self.outer_act = after_outer_act - outer_act.len()..after_outer_act;
                            self.cursor = after_outer_act;
                            self.position = Rba1ReadPosition::ChannelCount;
                        }
                        Err(
                            Rba1DecodeError::TruncatedVarint { .. } |
                            Rba1DecodeError::FrameOverrun { .. },
                        ) => return Ok(()),
                        Err(error) => return Err(error),
                    }
                }
                Rba1ReadPosition::ChannelCount => {
                    match read_rba1_varint(&self.received, self.cursor, Rba1Field::ChannelCount) {
                        Ok((channel_count, after_count)) => {
                            self.channel_count = channel_count;
                            self.cursor = after_count;
                            self.first_inner_frame = after_count;
                            self.position = match channel_count {
                                0 => Rba1ReadPosition::Complete,
                                _ => Rba1ReadPosition::InnerFrame,
                            };
                        }
                        Err(Rba1DecodeError::TruncatedVarint { .. }) => return Ok(()),
                        Err(error) => return Err(error),
                    }
                }
                Rba1ReadPosition::InnerFrame => {
                    let index = self.inner_frames_read;
                    match read_rba1_frame(&self.received, self.cursor, Rba1Field::InnerActLength {
                        index,
                    }) {
                        Ok((inner_bag_act, after_inner_bag_act)) => {
                            let inner_act_error = match self.act_error {
                                Some(_) => None,
                                None => validate_rba1_inner_bag_act(inner_bag_act).err(),
                            };
                            if let Some(source) = inner_act_error {
                                self.act_error =
                                    Some(Rba1ValidationError::InvalidInnerAct { index, source });
                            }
                            self.inner_frames_read = index + 1;
                            self.cursor = after_inner_bag_act;
                            self.position =
                                match self.inner_frames_read as u64 == self.channel_count {
                                    true => Rba1ReadPosition::Complete,
                                    false => Rba1ReadPosition::InnerFrame,
                                };
                        }
                        Err(
                            Rba1DecodeError::TruncatedVarint { .. } |
                            Rba1DecodeError::FrameOverrun { .. },
                        ) => return Ok(()),
                        Err(error) => return Err(error),
                    }
                }
                Rba1ReadPosition::Complete => return Ok(()),
            }
        }
    }

    fn pending_framing_error(&self) -> Option<Rba1DecodeError> {
        match self.position {
            Rba1ReadPosition::Header => Some(Rba1DecodeError::TruncatedHeader {
                length: self.received.len(),
            }),
            Rba1ReadPosition::OuterFrame => {
                read_rba1_frame(&self.received, self.cursor, Rba1Field::OuterActLength).err()
            }
            Rba1ReadPosition::ChannelCount => {
                read_rba1_varint(&self.received, self.cursor, Rba1Field::ChannelCount).err()
            }
            Rba1ReadPosition::InnerFrame => {
                read_rba1_frame(&self.received, self.cursor, Rba1Field::InnerActLength {
                    index: self.inner_frames_read,
                })
                .err()
            }
            Rba1ReadPosition::Complete => match self.received.len() - self.cursor {
                0 => None,
                length => Some(Rba1DecodeError::TrailingBytes {
                    offset: self.cursor,
                    length,
                }),
            },
        }
    }

    pub fn finish(self) -> Result<Rba1ValidatedSource, Rba1ValidationError> {
        let framing_error = match &self.framing_error {
            Some(error) => Some(error.clone()),
            None => self.pending_framing_error(),
        };
        if let Some(error) = framing_error {
            return Err(Rba1ValidationError::Decode(error));
        }
        if let Some(error) = self.act_error {
            return Err(error);
        }
        if self.inner_frames_read != self.outer_endpoint_count {
            return Err(Rba1ValidationError::ChannelCountMismatch {
                channel_count: self.inner_frames_read,
                outer_endpoint_count: self.outer_endpoint_count,
            });
        }
        let channel_index = build_rba1_channel_index(
            &self.received,
            self.outer_act.clone(),
            self.first_inner_frame,
        )?;
        Ok(Rba1ValidatedSource {
            bytes: Arc::new(self.received),
            digest: self.hasher.finalize().into(),
            channel_count: self.inner_frames_read,
            channel_index,
        })
    }
}

impl CanonicalSink for Rba1StreamReader {
    type Error = Rba1ValidationError;

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Self::Error> { self.push(bytes) }
}

fn build_rba1_channel_index(
    received: &[u8],
    outer_act: Range<usize>,
    first_inner_frame: usize,
) -> Result<Rba1ChannelIndex, Rba1ValidationError> {
    let mut channel_index = Rba1ChannelIndex::new_with_barrier(Rba1InnerFrameOffsetDisposer);
    let mut outer = CanonicalCompactTrieCursor::new(&received[outer_act]).map_err(|error| {
        Rba1ValidationError::InvalidOuterAct(Rba1OuterActError::CompactTrie(error))
    })?;
    if outer.is_empty() {
        return Ok(channel_index);
    }
    channel_index.with_write_cursor(|mut cursor| -> Result<(), Rba1DecodeError> {
        let mut frame_offset = first_inner_frame;
        let mut index = 0usize;
        while let Some(endpoint) = outer.next_endpoint() {
            let (_, after_frame) =
                read_rba1_frame(received, frame_offset, Rba1Field::InnerActLength { index })?;
            cursor.move_to_path(endpoint.path);
            cursor.set_val(Rba1InnerFrameOffset::from_offset(frame_offset));
            frame_offset = after_frame;
            index += 1;
        }
        Ok(())
    })?;
    Ok(channel_index)
}

#[derive(Clone)]
pub struct Rba1ValidatedSource {
    bytes: Arc<Vec<u8>>,
    digest: [u8; 32],
    channel_count: usize,
    channel_index: Rba1ChannelIndex,
}

impl fmt::Debug for Rba1ValidatedSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Rba1ValidatedSource")
            .field("encoded_len", &self.bytes.len())
            .field("channel_count", &self.channel_count)
            .field("digest", &self.digest)
            .finish_non_exhaustive()
    }
}

impl Rba1ValidatedSource {
    pub fn bytes(&self) -> &[u8] { &self.bytes }

    pub fn digest(&self) -> [u8; 32] { self.digest }

    pub fn encoded_len(&self) -> usize { self.bytes.len() }

    pub fn channel_count(&self) -> usize { self.channel_count }

    pub fn is_outer_endpoint<C: RhoPathEncode>(&self, channel: &C) -> bool {
        self.is_outer_endpoint_path(&rba1_channel_path(channel))
    }

    pub fn is_outer_endpoint_path(&self, channel_path: &[u8]) -> bool {
        self.channel_index.contains(channel_path)
    }

    pub fn inner_frame_offset_at_path(&self, channel_path: &[u8]) -> Option<usize> {
        self.channel_index
            .get(channel_path)
            .and_then(|offset| offset.offset())
    }

    pub fn inner_bag_act_at_path(&self, channel_path: &[u8]) -> Option<&[u8]> {
        let frame_offset = self.inner_frame_offset_at_path(channel_path)?;
        read_rba1_frame(&self.bytes, frame_offset, Rba1Field::InnerActLength { index: 0 })
            .ok()
            .map(|(inner_bag_act, _)| inner_bag_act)
    }

    pub fn inner_bag_act<C: RhoPathEncode>(&self, channel: &C) -> Option<&[u8]> {
        self.inner_bag_act_at_path(&rba1_channel_path(channel))
    }

    pub fn inner_bag<C: RhoPathEncode>(&self, channel: &C) -> Result<Option<Bag>, BagCodecError> {
        match self.inner_bag_act(channel) {
            Some(inner_bag_act) => Bag::from_compact_bytes(inner_bag_act).map(Some),
            None => Ok(None),
        }
    }
}
