use std::borrow::Cow;
use std::fmt::Debug;

use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use serde::{Deserialize, Serialize};

use crate::rspace::hashing::stable_hash_provider::StableHashSerialize;
use crate::rspace::persistence::SemanticNamespace;
use crate::rspace::rho_path::{
    self, ReceiveChannelGroup, ReceiveChannelProfile, ReceiveChannelQuery, RhoPathChannelError,
    RhoPathChannelImage, RhoPathEncode, RhoPathError, RhoPathV1, RhoPathV2,
};
use crate::rspace::serializers::cold_store_decode::{
    ColdStoreDecode, ColdStoreDecodeError, legacy_prefix,
};

const PROPERTY_SEED: u64 = 14_397;
const PROPERTY_CASES: u32 = 256;
const V1_MAGIC: [u8; 4] = *b"RHP\x01";
const V2_MAGIC: [u8; 4] = *b"RHP\x02";
const GROUP_END: [u8; 2] = [0x00, 0x01];
const FRAME_END: [u8; 2] = [0x00, 0x00];
const EMPTY_GROUP_HEADER: [u8; 14] =
    [0x52, 0x48, 0x50, 0x02, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
const ROCQ_ZERO_COUNT_KEY: [u8; 18] = [
    0x52, 0x48, 0x50, 0x02, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01,
    0x00, 0x00,
];
const ROCQ_COUNT_MISMATCH_KEY: [u8; 16] = [
    0x52, 0x48, 0x50, 0x02, 0x02, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
];
const CANONICAL_TAG: u8 = 0x01;
const ALIAS_TAG: u8 = 0x02;
const UNKNOWN_TAG: u8 = 0x7F;
const CHANNEL_MISMATCH: &str = "channel identity does not re-encode exactly";
const INDEXED_CHANNEL_MISMATCH: &str = "indexed channel does not re-encode exactly";
const INVALID_UTF8_IMAGES: [&[u8]; 10] = [
    &[0xFF],
    &[0x80],
    &[0xC3],
    &[0xC3, 0x28],
    &[0xC0, 0x80],
    &[0xE2, 0x82],
    &[0xED, 0xA0, 0x80],
    &[0xF4, 0x90, 0x80, 0x80],
    &[b'o', b'k', 0xFF, b'o', b'k'],
    &[0x00, 0xFF, 0x00],
];

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ImageProbeChannel {
    payload: Vec<u8>,
}

impl StableHashSerialize for ImageProbeChannel {}

impl RhoPathEncode for ImageProbeChannel {}

impl RhoPathChannelImage for ImageProbeChannel {
    fn rho_path_channel_image(&self) -> Vec<u8> { tagged_image(CANONICAL_TAG, &self.payload) }

    fn from_rho_path_channel_image(image: &[u8]) -> Result<Self, String> {
        match image {
            [CANONICAL_TAG | ALIAS_TAG, payload @ ..] => Ok(Self {
                payload: payload.to_vec(),
            }),
            [tag, ..] => Err(format!("an image probe channel has the unknown tag {tag}")),
            [] => Err("an image probe channel image is empty".to_owned()),
        }
    }
}

impl ColdStoreDecode for ImageProbeChannel {
    fn cold_decode_prefix(bytes: &[u8]) -> Result<(Self, usize), ColdStoreDecodeError> {
        legacy_prefix(bytes)
    }
}

trait DecodableImageChannel:
    Clone + Debug + PartialEq + RhoPathEncode + RhoPathChannelImage + ColdStoreDecode
{
}

impl<C: Clone + Debug + PartialEq + RhoPathEncode + RhoPathChannelImage + ColdStoreDecode>
    DecodableImageChannel for C
{
}

fn seeded_config() -> ProptestConfig {
    ProptestConfig {
        cases: PROPERTY_CASES,
        rng_seed: RngSeed::Fixed(PROPERTY_SEED),
        failure_persistence: None,
        ..ProptestConfig::default()
    }
}

fn grammar_magic<G: rho_path::RhoPathKeySyntax>() -> [u8; 4] { G::MAGIC }

fn grammar_datum_prefix<G, C>(channel: &C) -> Vec<u8>
where G: rho_path::RhoPathGrammar<C> {
    G::datum_prefix(channel)
}

fn grammar_continuation_prefix<G, C>(channels: &[C]) -> Vec<u8>
where G: rho_path::RhoPathGrammar<C> {
    G::continuation_prefix(channels)
}

fn grammar_join_prefix<G, C>(channel: &C) -> Vec<u8>
where G: rho_path::RhoPathGrammar<C> {
    G::join_prefix(channel)
}

fn grammar_channel_field<G, C>(channel: &C) -> Vec<u8>
where G: rho_path::RhoPathGrammar<C> {
    G::channel_field(channel)
}

fn grammar_datum_channel_prefix_len<G: rho_path::RhoPathKeySyntax>(
    path: &[u8],
) -> Result<usize, RhoPathError> {
    G::parse_datum(path).map(|view| G::datum_channel_prefix_len(&view))
}

fn grammar_continuation_group<G: rho_path::RhoPathKeySyntax>(
    path: &[u8],
) -> Result<ReceiveChannelGroup<'_>, RhoPathError> {
    G::parse_continuation(path).map(|view| G::continuation_group(&view))
}

fn grammar_parse_continuation_group<G: rho_path::RhoPathKeySyntax>(
    prefix: &[u8],
) -> Result<ReceiveChannelGroup<'_>, RhoPathError> {
    G::parse_continuation_group(prefix)
}

fn grammar_join_record<G: rho_path::RhoPathKeySyntax>(
    path: &[u8],
) -> Result<Cow<'_, [u8]>, RhoPathError> {
    G::parse_join(path).map(|view| G::join_record(&view))
}

fn grammar_join_record_path<G: rho_path::RhoPathKeySyntax>(
    join_prefix: &[u8],
    join_record: &[u8],
) -> Vec<u8> {
    G::join_record_path(join_prefix, join_record)
}

fn grammar_validate_key<G: rho_path::RhoPathKeySyntax>(
    namespace: SemanticNamespace,
    path: &[u8],
) -> Result<(), RhoPathError> {
    G::validate_key(namespace, path)
}

fn grammar_stream_outcome<G: rho_path::RhoPathKeySyntax>(
    namespace: SemanticNamespace,
    bytes: &[u8],
) -> Result<(), RhoPathError> {
    let mut validator = G::stream_validator(namespace);
    let pushed = rho_path::RhoPathStreamValidate::push(&mut validator, bytes);
    let finished = rho_path::RhoPathStreamValidate::finish(validator);
    pushed.and(finished)
}

fn grammar_datum_channel<G, C>(path: &[u8]) -> Result<C, RhoPathChannelError>
where G: rho_path::RhoPathGrammarDecode<C> {
    let view = G::parse_datum(path).expect("the datum key parses");
    G::decode_datum_channel(&view)
}

fn grammar_continuation_channels<G, C>(path: &[u8]) -> Result<Vec<C>, RhoPathChannelError>
where G: rho_path::RhoPathGrammarDecode<C> {
    let view = G::parse_continuation(path).expect("the continuation key parses");
    G::decode_continuation_channels(&view)
}

fn grammar_join_channel<G, C>(path: &[u8]) -> Result<C, RhoPathChannelError>
where G: rho_path::RhoPathGrammarDecode<C> {
    let view = G::parse_join(path).expect("the join key parses");
    G::decode_join_channel(&view)
}

fn grammar_prefix_channel<G, C>(datum_prefix: &[u8]) -> Result<C, RhoPathChannelError>
where G: rho_path::RhoPathGrammarDecode<C> {
    G::prefix_channel(datum_prefix)
}

fn grammar_prefix_legacy_identity<G, C>(
    datum_prefix: &[u8],
) -> Result<Vec<u8>, RhoPathChannelError>
where G: rho_path::RhoPathGrammarDecode<C> {
    G::prefix_legacy_identity(datum_prefix)
}

fn field_bytes() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(
        prop_oneof![Just(0_u8), Just(1_u8), Just(0xFF_u8), any::<u8>()],
        0..12,
    )
}

fn record_bytes() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(
        prop_oneof![Just(0_u8), Just(1_u8), Just(0xFF_u8), any::<u8>()],
        1..12,
    )
}

fn tagged_image(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut image = Vec::with_capacity(1 + payload.len());
    image.push(tag);
    image.extend_from_slice(payload);
    image
}

fn borrowed(images: &[Vec<u8>]) -> Vec<&[u8]> { images.iter().map(Vec::as_slice).collect() }

fn with_count(bytes: &[u8], count: u64) -> Vec<u8> {
    let mut rewritten = bytes.to_vec();
    rewritten
        .get_mut(6..14)
        .expect("a continuation key holds an eight-byte count")
        .copy_from_slice(&count.to_be_bytes());
    rewritten
}

fn group_with_a_repeat<C: Clone>(pool: &[C], picks: &[usize]) -> Vec<C> {
    let mut group = Vec::with_capacity(picks.len() + 1);
    for pick in picks {
        group.push(pool[*pick % pool.len()].clone());
    }
    let first = group
        .first()
        .cloned()
        .expect("a generated group has a first channel");
    group.push(first);
    group
}

fn v2_group_parse(prefix: &[u8]) -> Result<ReceiveChannelGroup<'_>, RhoPathError> {
    let through_trait = grammar_parse_continuation_group::<RhoPathV2>(prefix);
    assert_eq!(
        through_trait,
        RhoPathV2::parse_continuation_group(prefix),
        "the group parse of the trait is RhoPathV2::parse_continuation_group",
    );
    through_trait
}

fn assert_datum_prefix_heads_every_datum_key<C: DecodableImageChannel>(
    channel: &C,
    other_channel: &C,
    datums: &[(Vec<u8>, Vec<u8>)],
) {
    let image = channel.rho_path_channel_image();
    let other_image = other_channel.rho_path_channel_image();
    let datum_prefix = grammar_datum_prefix::<RhoPathV2, C>(channel);
    assert_eq!(
        datum_prefix,
        RhoPathV2::datum_prefix(&image),
        "the datum prefix of the trait is RhoPathV2::datum_prefix of the channel image",
    );
    assert_eq!(
        grammar_channel_field::<RhoPathV2, C>(channel),
        image,
        "the channel field is the channel image",
    );
    for (datum_structure, datum_identity) in datums {
        let datum_key = RhoPathV2::datum_key(&image, datum_structure, datum_identity);
        assert_eq!(
            datum_key.get(..datum_prefix.len()),
            Some(datum_prefix.as_slice()),
            "every datum key of the channel begins with its datum prefix",
        );
        assert_eq!(
            datum_key.get(datum_prefix.len()..),
            Some(RhoPathV1::relative_datum_key(datum_structure, datum_identity).as_slice()),
            "the datum prefix is followed by the RhoPathV1 datum-relative bytes",
        );
        assert_eq!(
            grammar_datum_channel_prefix_len::<RhoPathV2>(&datum_key),
            Ok(datum_prefix.len()),
            "datum_channel_prefix_len is the length of the datum prefix",
        );
        assert_eq!(
            grammar_validate_key::<RhoPathV2>(SemanticNamespace::DataBag, &datum_key),
            Ok(()),
            "validate_key admits the datum key",
        );
        assert_eq!(
            grammar_stream_outcome::<RhoPathV2>(SemanticNamespace::DataBag, &datum_key),
            Ok(()),
            "the stream validator admits the datum key",
        );
        assert_eq!(
            grammar_datum_channel::<RhoPathV2, C>(&datum_key),
            Ok(channel.clone()),
            "decode_datum_channel returns the channel",
        );
        assert_eq!(
            grammar_prefix_channel::<RhoPathV2, C>(&datum_key),
            Err(RhoPathChannelError::Path(RhoPathError::TrailingBytes)),
            "prefix_channel accepts the datum prefix itself and no longer key",
        );
        let other_datum_key = RhoPathV2::datum_key(&other_image, datum_structure, datum_identity);
        assert_eq!(
            other_datum_key.starts_with(&datum_prefix),
            other_image == image,
            "a datum key of another channel begins with the prefix exactly when the images are \
             equal",
        );
    }
    assert_eq!(
        grammar_prefix_channel::<RhoPathV2, C>(&datum_prefix),
        Ok(channel.clone()),
        "prefix_channel returns the channel of the datum prefix",
    );
    let legacy_identity = grammar_prefix_legacy_identity::<RhoPathV2, C>(&datum_prefix)
        .expect("the datum prefix of a channel has a legacy identity");
    assert_eq!(
        legacy_identity,
        channel.rho_path_identity(),
        "prefix_legacy_identity is rho_path_identity of the decoded channel",
    );
    assert_eq!(
        C::cold_decode(&legacy_identity),
        Ok(channel.clone()),
        "the legacy identity decodes to the channel",
    );
    for cut in 0..datum_prefix.len() {
        let cut_prefix = &datum_prefix[..cut];
        let refusal = RhoPathChannelError::Path(
            RhoPathV2::parse_datum_prefix(cut_prefix)
                .expect_err("a cut datum prefix does not parse"),
        );
        assert_eq!(
            grammar_prefix_channel::<RhoPathV2, C>(cut_prefix),
            Err(refusal.clone()),
            "prefix_channel refuses a cut datum prefix with the error of parse_datum_prefix",
        );
        assert_eq!(
            grammar_prefix_legacy_identity::<RhoPathV2, C>(cut_prefix),
            Err(refusal),
            "prefix_legacy_identity refuses a cut datum prefix with the error of \
             parse_datum_prefix",
        );
    }
}

fn assert_group_parse_equals_key_group<C: DecodableImageChannel>(group: &[C], identity: &[u8]) {
    let images = group
        .iter()
        .map(C::rho_path_channel_image)
        .collect::<Vec<_>>();
    let image_slices = borrowed(&images);
    let group_prefix = grammar_continuation_prefix::<RhoPathV2, C>(group);
    assert_eq!(
        RhoPathV2::continuation_prefix(&image_slices),
        Ok(group_prefix.clone()),
        "the continuation prefix of the trait is RhoPathV2::continuation_prefix of the images",
    );
    let continuation_key = RhoPathV2::continuation_key(&image_slices, identity)
        .expect("a group of at least one channel has a continuation key");
    assert_eq!(
        continuation_key.get(..group_prefix.len()),
        Some(group_prefix.as_slice()),
        "the continuation key begins with the group prefix",
    );
    let prefix_group = v2_group_parse(&group_prefix).expect("the group prefix parses");
    let key_group = grammar_continuation_group::<RhoPathV2>(&continuation_key)
        .expect("the continuation key parses");
    assert_eq!(
        prefix_group, key_group,
        "the group parse of the prefix equals the group of the full key's view",
    );
    assert_eq!(prefix_group.profile(), ReceiveChannelProfile::Rci2V2);
    assert_eq!(prefix_group.channel_count(), group.len());
    assert_eq!(
        prefix_group.frames().collect::<Vec<_>>(),
        key_group.frames().collect::<Vec<_>>(),
        "both groups yield the same channel frames",
    );
    assert_eq!(prefix_group.frames().len(), group.len());
    let mut repeated_images = 0_usize;
    for image in &images {
        let expected_positions = images
            .iter()
            .enumerate()
            .filter(|(_, other_image)| *other_image == image)
            .map(|(index, _)| u64::try_from(index).expect("a generated group is short"))
            .collect::<Vec<_>>();
        for parsed_group in [prefix_group, key_group] {
            let positions = parsed_group
                .channel_positions_for(ReceiveChannelQuery::Rci2V2(image.as_slice()))
                .expect("a group of the RCI2 profile answers an RCI2 query")
                .map(|position| position.get())
                .collect::<Vec<_>>();
            assert_eq!(
                positions, expected_positions,
                "the group keeps every position of the image, duplicates included",
            );
            assert!(
                parsed_group
                    .channel_positions_for(ReceiveChannelQuery::LegacyV1(image.as_slice()))
                    .is_none(),
                "a group of the RCI2 profile answers no legacy query",
            );
        }
        if expected_positions.len() > 1 {
            repeated_images += 1;
        }
    }
    assert!(repeated_images > 0, "the generated group repeats a channel");
    assert_eq!(
        RhoPathV2::parse_continuation(&group_prefix).map(|_| ()),
        Err(RhoPathError::TruncatedFrame),
        "the group prefix alone is not a continuation key",
    );
    assert_eq!(
        grammar_validate_key::<RhoPathV2>(SemanticNamespace::ContinuationMap, &continuation_key),
        Ok(()),
        "validate_key admits the continuation key",
    );
    assert_eq!(
        grammar_stream_outcome::<RhoPathV2>(SemanticNamespace::ContinuationMap, &continuation_key),
        Ok(()),
        "the stream validator admits the continuation key",
    );
    assert!(
        RhoPathV2::parse_continuation(&continuation_key)
            .expect("the continuation key parses")
            .identity_matches(identity),
        "the continuation key ends with the frame of the identity",
    );
    assert_eq!(
        grammar_continuation_channels::<RhoPathV2, C>(&continuation_key),
        Ok(group.to_vec()),
        "decode_continuation_channels returns the group in order",
    );
}

fn assert_group_refusals(images: &[Vec<u8>], identity: &[u8], suffix: &[u8]) {
    let image_slices = borrowed(images);
    let group_prefix = RhoPathV2::continuation_prefix(&image_slices)
        .expect("a group of at least one channel has a continuation prefix");
    let continuation_key = RhoPathV2::continuation_key(&image_slices, identity)
        .expect("a group of at least one channel has a continuation key");
    let channel_count = u64::try_from(images.len()).expect("a generated group is short");
    assert_eq!(
        v2_group_parse(&group_prefix).map(|group| group.channel_count()),
        Ok(images.len()),
        "the group parse accepts the exact group prefix",
    );

    let zero_count_prefixes = [
        EMPTY_GROUP_HEADER.to_vec(),
        [EMPTY_GROUP_HEADER.as_slice(), GROUP_END.as_slice()].concat(),
        with_count(&group_prefix, 0),
        ROCQ_ZERO_COUNT_KEY.to_vec(),
    ];
    for candidate in &zero_count_prefixes {
        assert_eq!(
            v2_group_parse(candidate),
            Err(RhoPathError::EmptyChannelGroup),
            "the group parse refuses a count of 0",
        );
    }
    for candidate in [with_count(&continuation_key, 0), ROCQ_ZERO_COUNT_KEY.to_vec()] {
        assert_eq!(
            RhoPathV2::parse_continuation(&candidate).map(|_| ()),
            Err(RhoPathError::EmptyChannelGroup),
            "the full-key parser refuses a count of 0",
        );
    }

    let fewer_frames_count = channel_count
        .checked_sub(1)
        .filter(|count| *count > 0)
        .map(|count| (count, RhoPathError::TruncatedFrame));
    let mismatched_counts = [
        (channel_count + 1, RhoPathError::InvalidEscape(1)),
        (channel_count + 2, RhoPathError::InvalidEscape(1)),
    ]
    .into_iter()
    .chain(fewer_frames_count);
    for (count, refusal) in mismatched_counts {
        assert_eq!(
            v2_group_parse(&with_count(&group_prefix, count)),
            Err(refusal),
            "the group parse refuses a count that is not the number of frames",
        );
        assert_eq!(
            RhoPathV2::parse_continuation(&with_count(&continuation_key, count)).map(|_| ()),
            Err(refusal),
            "the full-key parser refuses the same count with the same error",
        );
    }
    assert_eq!(
        v2_group_parse(&ROCQ_COUNT_MISMATCH_KEY),
        Err(RhoPathError::TruncatedFrame),
        "the group parse refuses the bytes of continuation_count_mismatch_is_rejected",
    );
    assert_eq!(
        RhoPathV2::parse_continuation(&ROCQ_COUNT_MISMATCH_KEY).map(|_| ()),
        Err(RhoPathError::TruncatedFrame),
        "the full-key parser refuses the bytes of continuation_count_mismatch_is_rejected",
    );

    let trailing_candidates = [
        [group_prefix.as_slice(), suffix].concat(),
        [group_prefix.as_slice(), GROUP_END.as_slice()].concat(),
        continuation_key,
    ];
    for candidate in &trailing_candidates {
        assert_eq!(
            v2_group_parse(candidate),
            Err(RhoPathError::TrailingBytes),
            "the group parse refuses trailing bytes after the group end",
        );
    }
}

fn assert_extension_is_refused(extension: &[u8]) {
    assert_eq!(
        RhoPathV2::parse_continuation(extension).map(|_| ()),
        Err(RhoPathError::EmptyChannelGroup),
        "the full-key parser refuses every extension of the count-0 header",
    );
    assert_eq!(
        v2_group_parse(extension),
        Err(RhoPathError::EmptyChannelGroup),
        "the group parse refuses every extension of the count-0 header",
    );
    assert_eq!(
        grammar_parse_continuation_group::<RhoPathV1>(extension),
        Err(RhoPathError::InvalidMagic),
        "the RhoPathV1 group parse refuses every extension of the count-0 header",
    );
    for namespace in SemanticNamespace::ALL {
        let v2_refusal = match namespace {
            SemanticNamespace::ContinuationMap => RhoPathError::EmptyChannelGroup,
            SemanticNamespace::DataBag | SemanticNamespace::JoinBag => {
                RhoPathError::InvalidKind(RhoPathV2::CONTINUATION_KIND)
            }
        };
        assert_eq!(
            grammar_validate_key::<RhoPathV2>(namespace, extension),
            Err(v2_refusal),
            "RhoPathV2 admits no extension of the count-0 header in any namespace",
        );
        assert_eq!(
            grammar_stream_outcome::<RhoPathV2>(namespace, extension),
            Err(v2_refusal),
            "the RhoPathV2 stream validator admits no extension of the count-0 header",
        );
        assert_eq!(
            grammar_validate_key::<RhoPathV1>(namespace, extension),
            Err(RhoPathError::InvalidMagic),
            "RhoPathV1 admits no extension of the count-0 header in any namespace",
        );
        assert_eq!(
            grammar_stream_outcome::<RhoPathV1>(namespace, extension),
            Err(RhoPathError::InvalidMagic),
            "the RhoPathV1 stream validator admits no extension of the count-0 header",
        );
    }
}

fn assert_no_key_extends_the_empty_group_header<C: DecodableImageChannel>(
    channel: &C,
    datum_structure: &[u8],
    record: &[u8],
    identity: &[u8],
) {
    let image = channel.rho_path_channel_image();
    let group = [channel.clone(), channel.clone()];
    let admitted_keys = [
        (
            SemanticNamespace::DataBag,
            RhoPathV2::datum_key(&image, datum_structure, record),
            RhoPathV1::datum_key(channel, datum_structure, record),
        ),
        (
            SemanticNamespace::ContinuationMap,
            RhoPathV2::continuation_key(&[image.as_slice(), image.as_slice()], identity)
                .expect("a group of two channels has a continuation key"),
            RhoPathV1::collection_record_path(
                &grammar_continuation_prefix::<RhoPathV1, C>(&group),
                identity,
            ),
        ),
        (
            SemanticNamespace::JoinBag,
            grammar_join_record_path::<RhoPathV2>(
                &grammar_join_prefix::<RhoPathV2, C>(channel),
                record,
            ),
            grammar_join_record_path::<RhoPathV1>(
                &grammar_join_prefix::<RhoPathV1, C>(channel),
                record,
            ),
        ),
    ];
    for (namespace, v2_key, v1_key) in &admitted_keys {
        assert_eq!(
            grammar_validate_key::<RhoPathV2>(*namespace, v2_key),
            Ok(()),
            "RhoPathV2 admits its key",
        );
        assert_eq!(
            grammar_validate_key::<RhoPathV1>(*namespace, v1_key),
            Ok(()),
            "RhoPathV1 admits its key",
        );
        assert!(
            !v2_key.starts_with(&EMPTY_GROUP_HEADER) && !v1_key.starts_with(&EMPTY_GROUP_HEADER),
            "no admitted key begins with the count-0 header",
        );
    }
}

fn assert_join_record_paths<C: DecodableImageChannel>(channel: &C, records: &[Vec<u8>]) {
    let image = channel.rho_path_channel_image();
    let join_prefix = grammar_join_prefix::<RhoPathV2, C>(channel);
    assert_eq!(
        join_prefix,
        RhoPathV2::join_prefix(&image),
        "the join prefix of the trait is RhoPathV2::join_prefix of the channel image",
    );
    let mut record_paths = Vec::with_capacity(records.len());
    for record in records {
        let record_path = grammar_join_record_path::<RhoPathV2>(&join_prefix, record);
        assert_eq!(
            record_path,
            RhoPathV2::join_key(&image, record),
            "the join record path has the bytes of RhoPathV2::join_key",
        );
        let zero_bytes = record.iter().filter(|byte| **byte == 0x00).count();
        assert_eq!(
            record_path.len(),
            join_prefix.len() + record.len() + zero_bytes + FRAME_END.len(),
            "the record is framed: every zero byte is escaped and 00 00 ends the frame",
        );
        assert_eq!(
            record_path.get(..join_prefix.len()),
            Some(join_prefix.as_slice()),
            "the join record path begins with the join prefix",
        );
        assert!(record_path.ends_with(&FRAME_END), "the join record path ends with 00 00");
        let join_record = grammar_join_record::<RhoPathV2>(&record_path)
            .expect("the join record path is a join key");
        assert_eq!(join_record.as_ref(), record.as_slice(), "join_record unescapes the record");
        assert_eq!(
            grammar_join_record_path::<RhoPathV2>(&join_prefix, &join_record),
            record_path,
            "the path of the parsed record is the same path",
        );
        assert_eq!(
            grammar_validate_key::<RhoPathV2>(SemanticNamespace::JoinBag, &record_path),
            Ok(()),
            "validate_key admits the join record path",
        );
        assert_eq!(
            grammar_stream_outcome::<RhoPathV2>(SemanticNamespace::JoinBag, &record_path),
            Ok(()),
            "the stream validator admits the join record path",
        );
        assert_eq!(
            grammar_join_channel::<RhoPathV2, C>(&record_path),
            Ok(channel.clone()),
            "decode_join_channel returns the indexed channel",
        );
        record_paths.push(record_path);
    }
    for (record, record_path) in records.iter().zip(&record_paths) {
        for (other_record, other_record_path) in records.iter().zip(&record_paths) {
            assert_eq!(
                other_record_path.starts_with(record_path),
                other_record == record,
                "one record path begins with another exactly when their records are equal",
            );
        }
    }
}

fn assert_decoders_refuse<C: DecodableImageChannel>(
    image: &[u8],
    decodable_image: &[u8],
    datum_structure: &[u8],
    record: &[u8],
    refusal: &RhoPathChannelError,
    join_refusal: &RhoPathChannelError,
) {
    let datum_key = RhoPathV2::datum_key(image, datum_structure, record);
    let datum_prefix = RhoPathV2::datum_prefix(image);
    let continuation_key = RhoPathV2::continuation_key(&[decodable_image, image], record)
        .expect("a group of two channels has a continuation key");
    let join_key = RhoPathV2::join_key(image, record);
    for (namespace, key) in [
        (SemanticNamespace::DataBag, &datum_key),
        (SemanticNamespace::ContinuationMap, &continuation_key),
        (SemanticNamespace::JoinBag, &join_key),
    ] {
        assert_eq!(
            grammar_validate_key::<RhoPathV2>(namespace, key),
            Ok(()),
            "the key parses, so a refusal comes from the image decoder",
        );
    }
    assert_eq!(
        grammar_datum_channel::<RhoPathV2, C>(&datum_key),
        Err(refusal.clone()),
        "decode_datum_channel refuses the image with a typed error",
    );
    assert_eq!(
        grammar_continuation_channels::<RhoPathV2, C>(&continuation_key),
        Err(refusal.clone()),
        "decode_continuation_channels refuses the group with a typed error",
    );
    assert_eq!(
        grammar_join_channel::<RhoPathV2, C>(&join_key),
        Err(join_refusal.clone()),
        "decode_join_channel refuses the image with a typed error",
    );
    assert_eq!(
        grammar_prefix_channel::<RhoPathV2, C>(&datum_prefix),
        Err(refusal.clone()),
        "prefix_channel refuses the image with a typed error",
    );
    assert_eq!(
        grammar_prefix_legacy_identity::<RhoPathV2, C>(&datum_prefix),
        Err(refusal.clone()),
        "prefix_legacy_identity refuses the image with a typed error",
    );
}

fn assert_grammars_are_disjoint<C: DecodableImageChannel>(
    channel: &C,
    datum_structure: &[u8],
    datum_identity: &[u8],
    record: &[u8],
    identity: &[u8],
) {
    let image = channel.rho_path_channel_image();
    let group = [channel.clone(), channel.clone()];
    let v1_prefixes = [
        grammar_datum_prefix::<RhoPathV1, C>(channel),
        grammar_continuation_prefix::<RhoPathV1, C>(&group),
        grammar_join_prefix::<RhoPathV1, C>(channel),
    ];
    let v2_prefixes = [
        grammar_datum_prefix::<RhoPathV2, C>(channel),
        grammar_continuation_prefix::<RhoPathV2, C>(&group),
        grammar_join_prefix::<RhoPathV2, C>(channel),
    ];
    let v1_keys = [
        RhoPathV1::datum_key(channel, datum_structure, datum_identity),
        RhoPathV1::collection_record_path(&v1_prefixes[1], identity),
        grammar_join_record_path::<RhoPathV1>(&v1_prefixes[2], record),
    ];
    let v2_keys = [
        RhoPathV2::datum_key(&image, datum_structure, datum_identity),
        RhoPathV2::continuation_key(&[image.as_slice(), image.as_slice()], identity)
            .expect("a group of two channels has a continuation key"),
        grammar_join_record_path::<RhoPathV2>(&v2_prefixes[2], record),
    ];
    for (namespace, (v1_key, v2_key)) in SemanticNamespace::ALL
        .into_iter()
        .zip(v1_keys.iter().zip(&v2_keys))
    {
        assert_eq!(
            grammar_validate_key::<RhoPathV1>(namespace, v1_key),
            Ok(()),
            "RhoPathV1 admits its key in its namespace",
        );
        assert_eq!(
            grammar_validate_key::<RhoPathV2>(namespace, v2_key),
            Ok(()),
            "RhoPathV2 admits its key in its namespace",
        );
    }
    for v1_bytes in v1_keys.iter().chain(&v1_prefixes) {
        for namespace in SemanticNamespace::ALL {
            assert_eq!(
                grammar_validate_key::<RhoPathV2>(namespace, v1_bytes),
                Err(RhoPathError::InvalidMagic),
                "RhoPathV2 refuses a RhoPathV1 key or prefix in every namespace",
            );
            assert_eq!(
                grammar_stream_outcome::<RhoPathV2>(namespace, v1_bytes),
                Err(RhoPathError::InvalidMagic),
                "the RhoPathV2 stream validator refuses a RhoPathV1 key or prefix",
            );
        }
        assert_eq!(
            grammar_parse_continuation_group::<RhoPathV2>(v1_bytes),
            Err(RhoPathError::InvalidMagic),
            "the RhoPathV2 group parse refuses a RhoPathV1 key or prefix",
        );
        for v2_prefix in &v2_prefixes {
            assert!(
                !v1_bytes.starts_with(v2_prefix),
                "no RhoPathV1 key or prefix begins with a RhoPathV2 prefix",
            );
        }
    }
    for v2_bytes in v2_keys.iter().chain(&v2_prefixes) {
        for namespace in SemanticNamespace::ALL {
            assert_eq!(
                grammar_validate_key::<RhoPathV1>(namespace, v2_bytes),
                Err(RhoPathError::InvalidMagic),
                "RhoPathV1 refuses a RhoPathV2 key or prefix in every namespace",
            );
            assert_eq!(
                grammar_stream_outcome::<RhoPathV1>(namespace, v2_bytes),
                Err(RhoPathError::InvalidMagic),
                "the RhoPathV1 stream validator refuses a RhoPathV2 key or prefix",
            );
        }
        assert_eq!(
            grammar_parse_continuation_group::<RhoPathV1>(v2_bytes),
            Err(RhoPathError::InvalidMagic),
            "the RhoPathV1 group parse refuses a RhoPathV2 key or prefix",
        );
        for v1_prefix in &v1_prefixes {
            assert!(
                !v2_bytes.starts_with(v1_prefix),
                "no RhoPathV2 key or prefix begins with a RhoPathV1 prefix",
            );
        }
    }
    let foreign_prefix_refusal: Result<C, RhoPathChannelError> =
        Err(RhoPathChannelError::Path(RhoPathError::InvalidMagic));
    assert_eq!(
        grammar_prefix_channel::<RhoPathV2, C>(&v1_prefixes[0]),
        foreign_prefix_refusal.clone(),
        "the RhoPathV2 prefix_channel refuses a RhoPathV1 datum prefix",
    );
    assert_eq!(
        grammar_prefix_legacy_identity::<RhoPathV2, C>(&v1_prefixes[0]),
        Err(RhoPathChannelError::Path(RhoPathError::InvalidMagic)),
        "the RhoPathV2 prefix_legacy_identity refuses a RhoPathV1 datum prefix",
    );
    assert_eq!(
        grammar_prefix_channel::<RhoPathV1, C>(&v2_prefixes[0]),
        foreign_prefix_refusal,
        "the RhoPathV1 prefix_channel refuses a RhoPathV2 datum prefix",
    );
    assert_eq!(
        grammar_prefix_legacy_identity::<RhoPathV1, C>(&v2_prefixes[0]),
        Err(RhoPathChannelError::Path(RhoPathError::InvalidMagic)),
        "the RhoPathV1 prefix_legacy_identity refuses a RhoPathV2 datum prefix",
    );
}

proptest! {
    #![proptest_config(seeded_config())]

    #[test]
    fn v2_datum_prefix_is_a_prefix_of_every_datum_key_of_the_channel(
        text in ".{0,12}",
        other_text in ".{0,12}",
        payload in field_bytes(),
        other_payload in field_bytes(),
        datums in proptest::collection::vec((field_bytes(), field_bytes()), 1..5),
    ) {
        assert_datum_prefix_heads_every_datum_key(&text, &other_text, &datums);
        assert_datum_prefix_heads_every_datum_key(&text, &text, &datums);
        let probe = ImageProbeChannel { payload };
        let zero_byte_probe = ImageProbeChannel {
            payload: [probe.payload.as_slice(), [0x00_u8].as_slice()].concat(),
        };
        let other_probe = ImageProbeChannel { payload: other_payload };
        assert_datum_prefix_heads_every_datum_key(&probe, &other_probe, &datums);
        assert_datum_prefix_heads_every_datum_key(&zero_byte_probe, &probe, &datums);
    }

    #[test]
    fn v2_continuation_group_parse_equals_the_full_key_view_group(
        texts in proptest::collection::vec(".{0,12}", 3),
        payloads in proptest::collection::vec(field_bytes(), 3),
        picks in proptest::collection::vec(0_usize..3, 1..7),
        identity in field_bytes(),
    ) {
        let probes = payloads
            .into_iter()
            .map(|payload| ImageProbeChannel { payload })
            .collect::<Vec<_>>();
        assert_group_parse_equals_key_group(&group_with_a_repeat(&texts, &picks), &identity);
        assert_group_parse_equals_key_group(&group_with_a_repeat(&probes, &picks), &identity);
    }

    #[test]
    fn v2_continuation_group_parse_rejects_zero_count_mismatch_and_trailing_bytes(
        images in proptest::collection::vec(field_bytes(), 1..5),
        identity in field_bytes(),
        suffix in proptest::collection::vec(any::<u8>(), 1..8),
    ) {
        assert_group_refusals(&images, &identity, &suffix);
        let mut repeated_images = Vec::with_capacity(images.len() + 1);
        repeated_images.extend_from_slice(&images);
        repeated_images.push(images[0].clone());
        assert_group_refusals(&repeated_images, &identity, &suffix);
    }

    #[test]
    fn v2_empty_continuation_prefix_is_extended_by_no_admitted_key(
        arbitrary_suffix in proptest::collection::vec(any::<u8>(), 0..48),
        images in proptest::collection::vec(field_bytes(), 1..4),
        identity in field_bytes(),
        text in ".{0,12}",
        payload in field_bytes(),
        datum_structure in field_bytes(),
        record in record_bytes(),
    ) {
        assert_eq!(
            grammar_continuation_prefix::<RhoPathV2, String>(&[]),
            EMPTY_GROUP_HEADER,
            "the continuation prefix of the empty group is the count-0 header",
        );
        assert_eq!(
            grammar_continuation_prefix::<RhoPathV2, ImageProbeChannel>(&[]),
            EMPTY_GROUP_HEADER,
            "the continuation prefix of the empty group does not depend on the channel type",
        );
        assert_eq!(
            RhoPathV2::continuation_prefix(&[]),
            Err(RhoPathError::EmptyChannelGroup),
            "the inherent builder refuses the empty group",
        );
        assert_eq!(
            RhoPathV2::continuation_key(&[], &identity),
            Err(RhoPathError::EmptyChannelGroup),
            "the empty group has no continuation key (empty_continuation_is_rejected)",
        );
        let continuation_key = RhoPathV2::continuation_key(&borrowed(&images), &identity)
            .expect("a group of at least one channel has a continuation key");
        let extensions = [
            EMPTY_GROUP_HEADER.to_vec(),
            [EMPTY_GROUP_HEADER.as_slice(), arbitrary_suffix.as_slice()].concat(),
            [EMPTY_GROUP_HEADER.as_slice(), &continuation_key[EMPTY_GROUP_HEADER.len()..]].concat(),
            ROCQ_ZERO_COUNT_KEY.to_vec(),
        ];
        for extension in &extensions {
            assert_extension_is_refused(extension);
        }
        assert_no_key_extends_the_empty_group_header(&text, &datum_structure, &record, &identity);
        assert_no_key_extends_the_empty_group_header(
            &ImageProbeChannel { payload },
            &datum_structure,
            &record,
            &identity,
        );
    }

    #[test]
    fn v2_join_record_path_frames_the_record_and_round_trips(
        text in ".{0,12}",
        payload in field_bytes(),
        generated_records in proptest::collection::vec(field_bytes(), 1..5),
    ) {
        let mut records = Vec::with_capacity(generated_records.len() + 3);
        records.extend(generated_records);
        records.extend([Vec::new(), Vec::from([0x00_u8]), Vec::from([0x00_u8, 0xFF, 0x00])]);
        assert_join_record_paths(&text, &records);
        assert_join_record_paths(&ImageProbeChannel { payload }, &records);
    }

    #[test]
    fn v2_decoders_refuse_undecodable_images_with_a_typed_error(
        text in ".{0,12}",
        payload in field_bytes(),
        datum_structure in field_bytes(),
        record in field_bytes(),
    ) {
        for invalid_image in INVALID_UTF8_IMAGES {
            let utf8_error =
                std::str::from_utf8(invalid_image).expect_err("the fixture is not valid UTF-8");
            let refusal = RhoPathChannelError::Detail(format!(
                "a String channel image is not valid UTF-8: {utf8_error}"
            ));
            assert_decoders_refuse::<String>(
                invalid_image,
                text.as_bytes(),
                &datum_structure,
                &record,
                &refusal,
                &refusal,
            );
        }
        let canonical_image = tagged_image(CANONICAL_TAG, &payload);
        let unknown_tag_refusal = RhoPathChannelError::Detail(format!(
            "an image probe channel has the unknown tag {UNKNOWN_TAG}"
        ));
        assert_decoders_refuse::<ImageProbeChannel>(
            &tagged_image(UNKNOWN_TAG, &payload),
            &canonical_image,
            &datum_structure,
            &record,
            &unknown_tag_refusal,
            &unknown_tag_refusal,
        );
        let empty_image_refusal =
            RhoPathChannelError::Detail("an image probe channel image is empty".to_owned());
        assert_decoders_refuse::<ImageProbeChannel>(
            &[],
            &canonical_image,
            &datum_structure,
            &record,
            &empty_image_refusal,
            &empty_image_refusal,
        );
        assert_decoders_refuse::<ImageProbeChannel>(
            &tagged_image(ALIAS_TAG, &payload),
            &canonical_image,
            &datum_structure,
            &record,
            &RhoPathChannelError::Mismatch(CHANNEL_MISMATCH),
            &RhoPathChannelError::Mismatch(INDEXED_CHANNEL_MISMATCH),
        );
        let probe = ImageProbeChannel { payload };
        let canonical_continuation_key =
            RhoPathV2::continuation_key(&[canonical_image.as_slice()], &record)
                .expect("a group of one channel has a continuation key");
        assert_eq!(
            grammar_datum_channel::<RhoPathV2, ImageProbeChannel>(&RhoPathV2::datum_key(
                &canonical_image,
                &datum_structure,
                &record,
            )),
            Ok(probe.clone()),
            "decode_datum_channel returns the channel of a canonical image",
        );
        assert_eq!(
            grammar_continuation_channels::<RhoPathV2, ImageProbeChannel>(
                &canonical_continuation_key
            ),
            Ok(Vec::from([probe.clone()])),
            "decode_continuation_channels returns the channel of a canonical image",
        );
        assert_eq!(
            grammar_join_channel::<RhoPathV2, ImageProbeChannel>(&RhoPathV2::join_key(
                &canonical_image,
                &record,
            )),
            Ok(probe.clone()),
            "decode_join_channel returns the channel of a canonical image",
        );
        assert_eq!(
            grammar_prefix_channel::<RhoPathV2, ImageProbeChannel>(&RhoPathV2::datum_prefix(
                &canonical_image
            )),
            Ok(probe),
            "prefix_channel returns the channel of a canonical image",
        );
    }

    #[test]
    fn v1_and_v2_keys_of_one_channel_never_parse_under_the_other_grammar(
        text in ".{0,12}",
        payload in field_bytes(),
        datum_structure in field_bytes(),
        datum_identity in field_bytes(),
        record in record_bytes(),
        identity in field_bytes(),
    ) {
        assert_eq!(grammar_magic::<RhoPathV1>(), V1_MAGIC, "the RhoPathV1 magic is RHP 01");
        assert_eq!(grammar_magic::<RhoPathV2>(), V2_MAGIC, "the RhoPathV2 magic is RHP 02");
        assert_grammars_are_disjoint(&text, &datum_structure, &datum_identity, &record, &identity);
        assert_grammars_are_disjoint(
            &ImageProbeChannel { payload },
            &datum_structure,
            &datum_identity,
            &record,
            &identity,
        );
    }
}
