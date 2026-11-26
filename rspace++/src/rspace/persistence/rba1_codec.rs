use std::cmp::Ordering;

use blake2::digest::consts::U32;
use blake2::{Blake2b, Digest};

use crate::rspace::bag::BagCodecError;
use crate::rspace::data_index::{OuterChannelSlot, RSpaceDataStore};
use crate::rspace::pathmap_codec::{CanonicalCompactTrieCursor, CompactTrieError};
use crate::rspace::rho_path::{RhoPathEncode, RhoPathV1};

pub const RBA1_MAGIC_AND_VERSION: [u8; 4] = *b"RBA\x01";

pub const RBA1_HASH_DOMAIN: [u8; 5] = *b"RBAH\x01";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rba1PathKeyProfile {
    RhoPathV1,
    Rci2Shadow,
}

pub const RBA1_AUTHORITATIVE_PATH_KEY_PROFILE: Rba1PathKeyProfile = Rba1PathKeyProfile::RhoPathV1;

pub const RBA1_SHADOW_PATH_KEY_PROFILE: Option<Rba1PathKeyProfile> =
    Some(Rba1PathKeyProfile::Rci2Shadow);

pub fn rba1_channel_path<C: RhoPathEncode>(channel: &C) -> Vec<u8> {
    RhoPathV1::datum_prefix(channel)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rba1Image {
    pub outer_act: Vec<u8>,
    pub inner_bag_acts: Vec<Vec<u8>>,
}

impl Rba1Image {
    pub fn channel_count(&self) -> usize { self.inner_bag_acts.len() }

    pub fn view(&self) -> Rba1ImageView<'_> {
        Rba1ImageView {
            outer_act: &self.outer_act,
            inner_bag_acts: self.inner_bag_acts.iter().map(Vec::as_slice).collect(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rba1ImageView<'a> {
    pub outer_act: &'a [u8],
    pub inner_bag_acts: Vec<&'a [u8]>,
}

impl Rba1ImageView<'_> {
    pub fn channel_count(&self) -> usize { self.inner_bag_acts.len() }

    pub fn to_image(&self) -> Rba1Image {
        Rba1Image {
            outer_act: self.outer_act.to_vec(),
            inner_bag_acts: self
                .inner_bag_acts
                .iter()
                .map(|inner_bag_act| inner_bag_act.to_vec())
                .collect(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rba1Field {
    OuterActLength,
    ChannelCount,
    InnerActLength { index: usize },
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Rba1DecodeError {
    #[error("RBA1 header rejected as truncated: {length} bytes, 4 required")]
    TruncatedHeader { length: usize },
    #[error("RBA1 magic rejected: found {found:?}, expected \"RBA\"")]
    WrongMagic { found: [u8; 3] },
    #[error("RBA1 version rejected: found {found}, expected 1")]
    WrongVersion { found: u8 },
    #[error("RBA1 varint rejected as truncated in {field:?} at offset {offset}")]
    TruncatedVarint { field: Rba1Field, offset: usize },
    #[error("RBA1 varint rejected as non-canonical in {field:?} at offset {offset}")]
    NonCanonicalVarint { field: Rba1Field, offset: usize },
    #[error("RBA1 varint rejected as overflowing u64 in {field:?} at offset {offset}")]
    VarintOverflow { field: Rba1Field, offset: usize },
    #[error(
        "RBA1 frame rejected as overrunning the image in {field:?} at offset {offset}: {declared} \
         bytes declared, {available} available"
    )]
    FrameOverrun {
        field: Rba1Field,
        offset: usize,
        declared: u64,
        available: usize,
    },
    #[error("RBA1 trailing bytes rejected: {length} bytes after the image at offset {offset}")]
    TrailingBytes { offset: usize, length: usize },
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Rba1OuterActError {
    #[error("RBA1 outer ACT rejected as a non-canonical ACTree03 image: {0}")]
    CompactTrie(#[from] CompactTrieError),
    #[error("RBA1 outer ACT rejected: endpoint {ordinal} carries no channel slot value")]
    ValueFreeEndpoint { ordinal: usize },
    #[error("RBA1 outer ACT rejected: endpoint {ordinal} carries slot value {value}, not 0")]
    NonzeroSlotValue { ordinal: usize, value: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Rba1ValidationError {
    #[error("RBA1 checkpoint rejected by the exact decoder: {0}")]
    Decode(#[from] Rba1DecodeError),
    #[error("RBA1 checkpoint rejected: invalid outer ACT: {0}")]
    InvalidOuterAct(#[source] Rba1OuterActError),
    #[error("RBA1 checkpoint rejected: invalid inner Bag ACT {index}: {source}")]
    InvalidInnerAct {
        index: usize,
        #[source]
        source: BagCodecError,
    },
    #[error(
        "RBA1 checkpoint rejected: {channel_count} inner Bag ACTs for {outer_endpoint_count} \
         outer ACT endpoints"
    )]
    ChannelCountMismatch {
        channel_count: usize,
        outer_endpoint_count: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Rba1PrepareError {
    #[error("RBA1 checkpoint refused: outer endpoint {endpoint_ordinal} is a synthetic barrier")]
    BarrierBearingAuthority { endpoint_ordinal: usize },
}

pub fn encode_rba1(image: &Rba1Image) -> Vec<u8> {
    let mut encoded = Vec::new();
    encode_rba1_into(image, &mut encoded);
    encoded
}

pub fn encode_rba1_into(image: &Rba1Image, output: &mut Vec<u8>) {
    output.reserve(rba1_encoded_len(image));
    output.extend_from_slice(&RBA1_MAGIC_AND_VERSION);
    encode_rba1_body_into(image, output);
}

fn encode_rba1_body_into(image: &Rba1Image, output: &mut Vec<u8>) {
    let inner_bag_acts = &image.inner_bag_acts;
    write_rba1_frame(output, &image.outer_act);
    write_rba1_varint(output, inner_bag_acts.len() as u64);
    for inner_bag_act in inner_bag_acts {
        write_rba1_frame(output, inner_bag_act);
    }
}

fn write_rba1_frame(output: &mut Vec<u8>, frame: &[u8]) {
    write_rba1_varint(output, frame.len() as u64);
    output.extend_from_slice(frame);
}

fn write_rba1_varint(output: &mut Vec<u8>, value: u64) {
    let mut remaining = value;
    while remaining >= 0x80 {
        output.push(((remaining & 0x7f) as u8) | 0x80);
        remaining >>= 7;
    }
    output.push(remaining as u8);
}

fn rba1_encoded_len(image: &Rba1Image) -> usize {
    let header_and_outer = RBA1_MAGIC_AND_VERSION
        .len()
        .saturating_add(rba1_frame_len(&image.outer_act))
        .saturating_add(rba1_varint_len(image.inner_bag_acts.len() as u64));
    image
        .inner_bag_acts
        .iter()
        .fold(header_and_outer, |encoded_len, inner_bag_act| {
            encoded_len.saturating_add(rba1_frame_len(inner_bag_act))
        })
}

fn rba1_frame_len(frame: &[u8]) -> usize {
    rba1_varint_len(frame.len() as u64).saturating_add(frame.len())
}

fn rba1_varint_len(value: u64) -> usize {
    let significant_bits = (u64::BITS - value.leading_zeros()) as usize;
    significant_bits.div_ceil(7).max(1)
}

pub fn decode_rba1(encoded: &[u8]) -> Result<Rba1ImageView<'_>, Rba1DecodeError> {
    let (view, suffix) = decode_rba1_prefix(encoded)?;
    match suffix.len() {
        0 => Ok(view),
        length => Err(Rba1DecodeError::TrailingBytes {
            offset: encoded.len() - length,
            length,
        }),
    }
}

pub fn decode_rba1_prefix(encoded: &[u8]) -> Result<(Rba1ImageView<'_>, &[u8]), Rba1DecodeError> {
    match encoded {
        [b'R', b'B', b'A', 0x01, ..] => decode_rba1_body_at(encoded, RBA1_MAGIC_AND_VERSION.len()),
        [b'R', b'B', b'A', version, ..] => Err(Rba1DecodeError::WrongVersion { found: *version }),
        [first, second, third, _, ..] => Err(Rba1DecodeError::WrongMagic {
            found: [*first, *second, *third],
        }),
        _ => Err(Rba1DecodeError::TruncatedHeader {
            length: encoded.len(),
        }),
    }
}

pub fn decode_rba1_body(body: &[u8]) -> Result<(Rba1ImageView<'_>, &[u8]), Rba1DecodeError> {
    decode_rba1_body_at(body, 0)
}

fn decode_rba1_body_at(
    encoded: &[u8],
    start: usize,
) -> Result<(Rba1ImageView<'_>, &[u8]), Rba1DecodeError> {
    let (outer_act, after_outer_act) = read_rba1_frame(encoded, start, Rba1Field::OuterActLength)?;
    let (channel_count, mut cursor) =
        read_rba1_varint(encoded, after_outer_act, Rba1Field::ChannelCount)?;
    let remaining = encoded.len() - cursor;
    let capacity = usize::try_from(channel_count).map_or(remaining, |count| count.min(remaining));
    let mut inner_bag_acts = Vec::with_capacity(capacity);
    for _ in 0..channel_count {
        let field = Rba1Field::InnerActLength {
            index: inner_bag_acts.len(),
        };
        let (inner_bag_act, after_inner_bag_act) = read_rba1_frame(encoded, cursor, field)?;
        inner_bag_acts.push(inner_bag_act);
        cursor = after_inner_bag_act;
    }
    Ok((
        Rba1ImageView {
            outer_act,
            inner_bag_acts,
        },
        &encoded[cursor..],
    ))
}

pub(super) fn read_rba1_frame(
    encoded: &[u8],
    offset: usize,
    field: Rba1Field,
) -> Result<(&[u8], usize), Rba1DecodeError> {
    let (declared, start) = read_rba1_varint(encoded, offset, field)?;
    let available = encoded.len() - start;
    match usize::try_from(declared) {
        Ok(length) if length <= available => Ok((&encoded[start..start + length], start + length)),
        _ => Err(Rba1DecodeError::FrameOverrun {
            field,
            offset,
            declared,
            available,
        }),
    }
}

pub(super) fn read_rba1_varint(
    encoded: &[u8],
    offset: usize,
    field: Rba1Field,
) -> Result<(u64, usize), Rba1DecodeError> {
    let mut value = 0u64;
    let mut shift = 0u32;
    let mut cursor = offset;
    loop {
        let byte = *encoded
            .get(cursor)
            .ok_or(Rba1DecodeError::TruncatedVarint { field, offset })?;
        cursor += 1;
        let payload = u64::from(byte & 0x7f);
        match (shift, byte & 0x80, payload) {
            (63, 0x80, _) | (63, _, 2..) => {
                return Err(Rba1DecodeError::VarintOverflow { field, offset });
            }
            (1.., 0, 0) => return Err(Rba1DecodeError::NonCanonicalVarint { field, offset }),
            (_, 0, _) => return Ok((value | (payload << shift), cursor)),
            _ => {
                value |= payload << shift;
                shift += 7;
            }
        }
    }
}

pub fn validate_rba1(encoded: &[u8]) -> Result<Rba1ImageView<'_>, Rba1ValidationError> {
    let view = decode_rba1(encoded)?;
    let outer_endpoint_count =
        validate_rba1_outer_act(view.outer_act).map_err(Rba1ValidationError::InvalidOuterAct)?;
    for (index, inner_bag_act) in view.inner_bag_acts.iter().enumerate() {
        validate_rba1_inner_bag_act(inner_bag_act)
            .map_err(|source| Rba1ValidationError::InvalidInnerAct { index, source })?;
    }
    match view.inner_bag_acts.len() == outer_endpoint_count {
        true => Ok(view),
        false => Err(Rba1ValidationError::ChannelCountMismatch {
            channel_count: view.inner_bag_acts.len(),
            outer_endpoint_count,
        }),
    }
}

pub fn validate_rba1_outer_act(outer_act: &[u8]) -> Result<usize, Rba1OuterActError> {
    let mut outer = CanonicalCompactTrieCursor::new(outer_act)?;
    if outer.is_empty() {
        return Ok(0);
    }
    let mut outer_endpoint_count = 0usize;
    while let Some(endpoint) = outer.next_endpoint() {
        match endpoint.value {
            Some(0) => outer_endpoint_count += 1,
            Some(value) => {
                return Err(Rba1OuterActError::NonzeroSlotValue {
                    ordinal: outer_endpoint_count,
                    value,
                });
            }
            None => {
                return Err(Rba1OuterActError::ValueFreeEndpoint {
                    ordinal: outer_endpoint_count,
                });
            }
        }
    }
    Ok(outer_endpoint_count)
}

pub fn validate_rba1_inner_bag_act(inner_bag_act: &[u8]) -> Result<(), BagCodecError> {
    let mut inner = CanonicalCompactTrieCursor::new(inner_bag_act)?;
    if inner.is_empty() {
        return Ok(());
    }
    while let Some(endpoint) = inner.next_endpoint() {
        match endpoint.value {
            Some(0) => return Err(BagCodecError::ZeroMultiplicity),
            Some(_) => {}
            None => return Err(BagCodecError::MissingMultiplicity),
        }
    }
    Ok(())
}

pub fn write_rba1_checkpoint<C, A: Clone>(
    store: &RSpaceDataStore<C, A>,
    output: &mut Vec<u8>,
) -> Result<(), Rba1PrepareError> {
    let image = prepare_rba1_checkpoint(store)?;
    encode_rba1_into(&image, output);
    Ok(())
}

pub fn prepare_rba1_checkpoint<C, A: Clone>(
    store: &RSpaceDataStore<C, A>,
) -> Result<Rba1Image, Rba1PrepareError> {
    let index = store.index();
    let mut inner_bag_acts = Vec::with_capacity(index.loaded_channel_count());
    index.try_visit_outer_slots(|_, slot| match slot {
        OuterChannelSlot::Loaded(bag) => {
            inner_bag_acts.push(bag.compact_bytes());
            Ok(())
        }
        OuterChannelSlot::SyntheticBarrier => Err(Rba1PrepareError::BarrierBearingAuthority {
            endpoint_ordinal: inner_bag_acts.len(),
        }),
    })?;
    Ok(Rba1Image {
        outer_act: index.outer_compact_bytes(),
        inner_bag_acts,
    })
}

fn rba1_hash_domain() -> &'static [u8] { &RBA1_HASH_DOMAIN }

pub fn rba1_checkpoint_hash_preimage(image: &Rba1Image) -> Vec<u8> {
    let hash_domain = rba1_hash_domain();
    let mut preimage =
        Vec::with_capacity(hash_domain.len().saturating_add(rba1_encoded_len(image)));
    preimage.extend_from_slice(hash_domain);
    encode_rba1_into(image, &mut preimage);
    preimage
}

pub fn rba1_checkpoint_digest(encoded: &[u8]) -> [u8; 32] {
    let mut hasher = Blake2b::<U32>::new();
    hasher.update(rba1_hash_domain());
    hasher.update(encoded);
    hasher.finalize().into()
}

pub fn rba1_direct_act_objects<'view, 'image>(
    view: &'view Rba1ImageView<'image>,
) -> impl Iterator<Item = &'image [u8]> + 'view {
    std::iter::once(view.outer_act).chain(view.inner_bag_acts.iter().copied())
}

pub fn rba1_direct_object_replay(view: &Rba1ImageView<'_>, candidate: &[u8]) -> bool {
    let mut remaining = candidate;
    for object in rba1_direct_act_objects(view) {
        match remaining.strip_prefix(object) {
            Some(rest) => remaining = rest,
            None => return false,
        }
    }
    remaining.is_empty()
}

pub fn rba1_inner_bag_act_of_channel<'image, C: RhoPathEncode>(
    view: &Rba1ImageView<'image>,
    channel: &C,
) -> Result<Option<&'image [u8]>, Rba1OuterActError> {
    let channel_path = rba1_channel_path(channel);
    let mut outer = CanonicalCompactTrieCursor::new(view.outer_act)?;
    if outer.is_empty() {
        return Ok(None);
    }
    let mut ordinal = 0usize;
    while let Some(endpoint) = outer.next_value_endpoint() {
        match endpoint.path.cmp(channel_path.as_slice()) {
            Ordering::Less => ordinal += 1,
            Ordering::Equal => return Ok(view.inner_bag_acts.get(ordinal).copied()),
            Ordering::Greater => return Ok(None),
        }
    }
    Ok(None)
}
