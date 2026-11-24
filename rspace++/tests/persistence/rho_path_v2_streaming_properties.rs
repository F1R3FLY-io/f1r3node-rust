use std::collections::BTreeSet;

use proptest::prelude::*;

use crate::rspace::persistence::SemanticNamespace;
use crate::rspace::rho_path::{RhoPathError, RhoPathStreamValidatorV2, RhoPathV1, RhoPathV2};

const MAGIC: [u8; 4] = RhoPathV2::MAGIC;

fn validator(namespace: SemanticNamespace) -> RhoPathStreamValidatorV2 {
    match namespace {
        SemanticNamespace::DataBag => RhoPathStreamValidatorV2::datum(),
        SemanticNamespace::ContinuationMap => RhoPathStreamValidatorV2::continuation(),
        SemanticNamespace::JoinBag => RhoPathStreamValidatorV2::join(),
    }
}

fn oracle(namespace: SemanticNamespace, bytes: &[u8]) -> Result<(), RhoPathError> {
    match namespace {
        SemanticNamespace::DataBag => RhoPathV2::parse_datum(bytes).map(|_| ()),
        SemanticNamespace::ContinuationMap => RhoPathV2::parse_continuation(bytes).map(|_| ()),
        SemanticNamespace::JoinBag => RhoPathV2::parse_join(bytes).map(|_| ()),
    }
}

fn length_guard(namespace: SemanticNamespace) -> usize {
    match namespace {
        SemanticNamespace::DataBag => 5,
        SemanticNamespace::ContinuationMap => 14,
        SemanticNamespace::JoinBag => 7,
    }
}

fn streamed(
    namespace: SemanticNamespace,
    bytes: &[u8],
    widths: impl IntoIterator<Item = usize>,
) -> Result<(), RhoPathError> {
    let mut validator = validator(namespace);
    let mut offset = 0usize;
    for width in widths {
        let end = offset.saturating_add(width).min(bytes.len());
        validator.push(&bytes[offset..end])?;
        offset = end;
    }
    if offset < bytes.len() {
        validator.push(&bytes[offset..])?;
    }
    validator.finish()
}

fn by_single_bytes(namespace: SemanticNamespace, bytes: &[u8]) -> Result<(), RhoPathError> {
    streamed(namespace, bytes, std::iter::repeat_n(1, bytes.len()))
}

fn assert_partition_refinement(namespace: SemanticNamespace, bytes: &[u8]) {
    let expected = oracle(namespace, bytes);
    assert_eq!(streamed(namespace, bytes, [bytes.len()]), expected);
    assert_eq!(by_single_bytes(namespace, bytes), expected);
    assert_eq!(streamed(namespace, bytes, [0, bytes.len(), 0]), expected);
    for first in 0..=bytes.len() {
        assert_eq!(streamed(namespace, bytes, [first, bytes.len() - first]), expected);
    }
}

fn favoured_tail() -> impl Strategy<Value = Vec<u8>> {
    proptest::collection::vec(
        prop_oneof![
            3 => Just(0_u8),
            2 => Just(1_u8),
            2 => Just(0xFF_u8),
            3 => any::<u8>(),
        ],
        0..48,
    )
}

fn continuation_header(kind: u8, version: u8, count: u64) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(14);
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&[kind, version]);
    bytes.extend_from_slice(&count.to_be_bytes());
    bytes
}

fn kind_header(kind: u8) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(MAGIC.len() + 1);
    bytes.extend_from_slice(&MAGIC);
    bytes.push(kind);
    bytes
}

fn with_tail(mut bytes: Vec<u8>, tail: &[u8]) -> Vec<u8> {
    bytes.extend_from_slice(tail);
    bytes
}

fn envelopes(kind: u8, version: u8, count: u64, tail: &[u8]) -> Vec<Vec<u8>> {
    let mut inputs = Vec::with_capacity(16);
    for kind in [RhoPathV2::DATUM_KIND, RhoPathV2::JOIN_KIND, kind] {
        inputs.push(with_tail(kind_header(kind), tail));
    }
    for version in [RhoPathV2::COLLECTION_VERSION, version] {
        for count in [0, 1, 2, u64::from(u32::MAX), u64::MAX, count] {
            inputs.push(with_tail(
                continuation_header(RhoPathV2::CONTINUATION_KIND, version, count),
                tail,
            ));
        }
    }
    inputs
}

fn outcome_name(outcome: Result<(), RhoPathError>) -> &'static str {
    match outcome {
        Ok(()) => "Ok",
        Err(RhoPathError::InvalidMagic) => "InvalidMagic",
        Err(RhoPathError::InvalidKind(_)) => "InvalidKind",
        Err(RhoPathError::InvalidCollectionVersion(_)) => "InvalidCollectionVersion",
        Err(RhoPathError::EmptyChannelGroup) => "EmptyChannelGroup",
        Err(RhoPathError::TruncatedFrame) => "TruncatedFrame",
        Err(RhoPathError::InvalidEscape(_)) => "InvalidEscape",
        Err(RhoPathError::PositionOverflow) => "PositionOverflow",
        Err(RhoPathError::TrailingBytes) => "TrailingBytes",
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn v2_arbitrary_bytes_match_the_contiguous_oracle_under_chunk_schedules(
        bytes in proptest::collection::vec(any::<u8>(), 0..256),
        widths in proptest::collection::vec(0usize..96, 0..96),
        kind in any::<u8>(),
        version in any::<u8>(),
        count in any::<u64>(),
        tail in favoured_tail(),
        cut in any::<prop::sample::Index>(),
    ) {
        let mut inputs = envelopes(kind, version, count, &tail);
        inputs.push(bytes);
        for input in &inputs {
            let cuts = [input.len(), cut.index(input.len() + 1), 4, 5, 6, 7, 13, 14];
            for length in cuts.into_iter().filter(|length| *length <= input.len()) {
                let prefix = &input[..length];
                for namespace in SemanticNamespace::ALL {
                    let expected = oracle(namespace, prefix);
                    prop_assert_eq!(streamed(namespace, prefix, widths.iter().copied()), expected);
                    prop_assert_eq!(by_single_bytes(namespace, prefix), expected);
                }
            }
        }
    }

    #[test]
    fn v2_streaming_matches_the_contiguous_oracle_for_all_namespaces_partitions_and_prefixes(
        channels in proptest::collection::vec(
            proptest::collection::vec(any::<u8>(), 0..12),
            1..=3,
        ),
        structure in proptest::collection::vec(any::<u8>(), 0..12),
        identity in proptest::collection::vec(any::<u8>(), 0..12),
    ) {
        let channel_slices = channels.iter().map(Vec::as_slice).collect::<Vec<_>>();
        let keys = [
            (SemanticNamespace::DataBag, RhoPathV2::datum_key(&channels[0], &structure, &identity)),
            (
                SemanticNamespace::ContinuationMap,
                RhoPathV2::continuation_key(&channel_slices, &identity)
                    .expect("a group of one to three channels has a continuation key"),
            ),
            (SemanticNamespace::JoinBag, RhoPathV2::join_key(&channels[0], &identity)),
        ];
        for (own, key) in &keys {
            prop_assert_eq!(oracle(*own, key), Ok(()));
            let below_guard = &key[..length_guard(*own) - 1];
            prop_assert_eq!(oracle(*own, below_guard), Err(RhoPathError::InvalidMagic));
            prop_assert_eq!(by_single_bytes(*own, below_guard), Err(RhoPathError::InvalidMagic));
            for namespace in SemanticNamespace::ALL {
                assert_partition_refinement(namespace, key);
                for prefix_len in 0..key.len() {
                    let prefix = &key[..prefix_len];
                    let expected = oracle(namespace, prefix);
                    prop_assert_eq!(streamed(namespace, prefix, [0, prefix_len, 0]), expected);
                    prop_assert_eq!(by_single_bytes(namespace, prefix), expected);
                }
                let mut mutant = key.clone();
                for index in 0..key.len() {
                    let original = key[index];
                    for replacement in [0, 1, 0xFF, !original] {
                        mutant[index] = replacement;
                        let expected = oracle(namespace, &mutant);
                        prop_assert_eq!(streamed(namespace, &mutant, [mutant.len()]), expected);
                        prop_assert_eq!(by_single_bytes(namespace, &mutant), expected);
                    }
                    mutant[index] = original;
                }
            }
        }
    }
}

#[test]
fn v2_frame_group_and_count_truth_tables_match_the_contiguous_parsers() {
    let datum = SemanticNamespace::DataBag;
    let continuation = SemanticNamespace::ContinuationMap;
    let join = SemanticNamespace::JoinBag;
    let empty: &[u8] = &[];
    let zero: &[u8] = &[0];
    let group = |version: u8, count: u64, tail: &[u8]| {
        with_tail(continuation_header(RhoPathV2::CONTINUATION_KIND, version, count), tail)
    };
    let cases = vec![
        (datum, RhoPathV2::datum_key(zero, zero, empty), Ok(())),
        (datum, MAGIC.to_vec(), Err(RhoPathError::InvalidMagic)),
        (datum, kind_header(1), Err(RhoPathError::TruncatedFrame)),
        (datum, kind_header(2), Err(RhoPathError::InvalidKind(2))),
        (datum, b"RHP\x01\x01\0\0\0\0".to_vec(), Err(RhoPathError::InvalidMagic)),
        (datum, with_tail(kind_header(1), b"\0"), Err(RhoPathError::TruncatedFrame)),
        (datum, with_tail(kind_header(1), b"\0\x01"), Err(RhoPathError::InvalidEscape(1))),
        (datum, with_tail(kind_header(1), b"\0\0"), Err(RhoPathError::TruncatedFrame)),
        (datum, with_tail(kind_header(1), b"\0\0a\0\x05"), Err(RhoPathError::InvalidEscape(5))),
        (datum, with_tail(kind_header(1), b"\0\0\0\0"), Ok(())),
        (datum, with_tail(kind_header(1), b"\0\0\0\0\0\x07\xFF"), Ok(())),
        (continuation, RhoPathV2::continuation_key(&[zero], empty).expect("one channel"), Ok(())),
        (continuation, group(1, 0, empty), Err(RhoPathError::EmptyChannelGroup)),
        (continuation, group(1, 0, empty)[..13].to_vec(), Err(RhoPathError::InvalidMagic)),
        (continuation, group(7, 1, empty), Err(RhoPathError::InvalidCollectionVersion(7))),
        (continuation, group(7, 1, empty)[..13].to_vec(), Err(RhoPathError::InvalidMagic)),
        (continuation, continuation_header(9, 1, 1), Err(RhoPathError::InvalidKind(9))),
        (
            continuation,
            continuation_header(9, 1, 1)[..13].to_vec(),
            Err(RhoPathError::InvalidMagic),
        ),
        (continuation, continuation_header(9, 7, 0), Err(RhoPathError::InvalidKind(9))),
        (continuation, group(7, 0, empty), Err(RhoPathError::InvalidCollectionVersion(7))),
        (continuation, group(1, 2, b"a\0\0\0\x01\0\0"), Err(RhoPathError::InvalidEscape(1))),
        (continuation, group(1, 1, b"a\0\0b\0\0\0\x01\0\0"), Err(RhoPathError::TruncatedFrame)),
        (continuation, group(1, u64::from(u32::MAX), b"a\0\0"), Err(RhoPathError::TruncatedFrame)),
        (
            continuation,
            group(1, u64::MAX, b"a\0\0"),
            usize::try_from(u64::MAX)
                .map_or(Err(RhoPathError::TrailingBytes), |_| Err(RhoPathError::TruncatedFrame)),
        ),
        (continuation, group(1, 1, b"a\0\0\0\x01\0\0\x07"), Err(RhoPathError::TrailingBytes)),
        (continuation, group(1, 1, b"a\0\0\0"), Err(RhoPathError::TruncatedFrame)),
        (continuation, group(1, 1, b"a\0\0\0\x02"), Err(RhoPathError::TruncatedFrame)),
        (continuation, group(1, 1, b"a\0\0\0\x01"), Err(RhoPathError::TruncatedFrame)),
        (continuation, group(1, 1, b"a\0\0\0\x01i\0\0"), Ok(())),
        (continuation, group(1, 3, b"\0\0\0\0\0\0\0\x01\0\0"), Ok(())),
        (continuation, group(1, 1, b"a\0\x09"), Err(RhoPathError::InvalidEscape(9))),
        (continuation, group(1, 1, empty), Err(RhoPathError::TruncatedFrame)),
        (join, RhoPathV2::join_key(zero, empty), Ok(())),
        (join, with_tail(kind_header(3), b"a"), Err(RhoPathError::InvalidMagic)),
        (join, with_tail(kind_header(3), b"\0\0"), Err(RhoPathError::TruncatedFrame)),
        (join, with_tail(kind_header(1), b"\0\0"), Err(RhoPathError::InvalidKind(1))),
        (join, with_tail(kind_header(1), b"\0"), Err(RhoPathError::InvalidMagic)),
        (join, with_tail(kind_header(3), b"\0\x01"), Err(RhoPathError::InvalidEscape(1))),
        (join, with_tail(kind_header(3), b"a\0\0\0\x01\0\0\x07"), Err(RhoPathError::TrailingBytes)),
        (join, with_tail(kind_header(3), b"a\0\0\x05\x05"), Err(RhoPathError::TruncatedFrame)),
        (join, with_tail(kind_header(3), b"a\0\0\0\x01i\0\xFFj\0\0"), Ok(())),
    ];
    let mut outcomes = BTreeSet::new();
    for (index, (namespace, bytes, expected)) in cases.iter().enumerate() {
        assert_eq!(oracle(*namespace, bytes), *expected, "the contiguous parser, case {index}");
        for width in 1..=bytes.len().max(1) {
            assert_eq!(
                streamed(*namespace, bytes, std::iter::repeat_n(width, bytes.len() + 1)),
                *expected,
                "the stream validator, case {index}, chunks of {width}",
            );
        }
        outcomes.insert(outcome_name(*expected));
    }
    assert_eq!(
        outcomes,
        BTreeSet::from([
            "EmptyChannelGroup",
            "InvalidCollectionVersion",
            "InvalidEscape",
            "InvalidKind",
            "InvalidMagic",
            "Ok",
            "TrailingBytes",
            "TruncatedFrame",
        ]),
        "the table covers every result that a contiguous V2 parser returns",
    );
}

#[test]
fn v2_namespace_kind_matrix_and_sticky_first_error_are_exact() {
    let empty: &[u8] = &[];
    let left: &[u8] = b"left";
    let right: &[u8] = b"right";
    let valid = [
        (SemanticNamespace::DataBag, RhoPathV2::datum_key(b"channel", b"shape", b"identity")),
        (
            SemanticNamespace::ContinuationMap,
            RhoPathV2::continuation_key(&[left, right], b"identity").expect("two channels"),
        ),
        (SemanticNamespace::JoinBag, RhoPathV2::join_key(b"channel", b"identity")),
        (SemanticNamespace::DataBag, RhoPathV2::datum_key(empty, empty, empty)),
        (
            SemanticNamespace::ContinuationMap,
            RhoPathV2::continuation_key(&[empty], empty).expect("one channel"),
        ),
        (SemanticNamespace::JoinBag, RhoPathV2::join_key(empty, empty)),
    ];
    for (own, key) in &valid {
        for namespace in SemanticNamespace::ALL {
            let expected = oracle(namespace, key);
            assert_eq!(streamed(namespace, key, [0, 4, 1, 0, usize::MAX]), expected);
            assert_eq!(expected.is_ok(), namespace == *own);
        }
    }

    let v1_keys = [
        RhoPathV1::datum_key(&7_u64, b"shape", b"identity"),
        RhoPathV1::collection_record_path(
            &RhoPathV1::continuation_prefix(&[7_u64, 8]),
            b"identity",
        ),
        RhoPathV1::join_prefix(&7_u64),
    ];
    for key in &v1_keys {
        for namespace in SemanticNamespace::ALL {
            assert_eq!(oracle(namespace, key), Err(RhoPathError::InvalidMagic));
            assert_eq!(by_single_bytes(namespace, key), Err(RhoPathError::InvalidMagic));
        }
    }

    for namespace in SemanticNamespace::ALL {
        let mut sticky = validator(namespace);
        let first = sticky
            .push(b"X")
            .expect_err("a byte that is not the magic is refused");
        assert_eq!(first, RhoPathError::InvalidMagic);
        assert_eq!(sticky.push(&valid[0].1), Err(first));
        assert_eq!(sticky.push(&[]), Err(first));
        assert_eq!(sticky.finish(), Err(first));
    }

    let pending = [
        (SemanticNamespace::ContinuationMap, 9, 1, RhoPathError::InvalidKind(9)),
        (SemanticNamespace::ContinuationMap, 2, 7, RhoPathError::InvalidCollectionVersion(7)),
        (SemanticNamespace::ContinuationMap, 9, 7, RhoPathError::InvalidKind(9)),
        (SemanticNamespace::JoinBag, 9, 0, RhoPathError::InvalidKind(9)),
    ];
    for (namespace, kind, next, error) in pending {
        let guard = length_guard(namespace);
        let mut key = Vec::with_capacity(guard + 1);
        key.extend_from_slice(&MAGIC);
        key.extend_from_slice(&[kind, next]);
        key.resize(guard + 1, 0);
        for length in MAGIC.len() + 1..guard {
            let mut early = validator(namespace);
            assert_eq!(early.push(&key[..length]), Ok(()));
            assert_eq!(early.finish(), Err(RhoPathError::InvalidMagic));
            assert_eq!(oracle(namespace, &key[..length]), Err(RhoPathError::InvalidMagic));
        }
        let mut at_guard = validator(namespace);
        assert_eq!(at_guard.push(&key[..guard - 1]), Ok(()));
        assert_eq!(at_guard.push(&key[guard - 1..guard]), Err(error));
        assert_eq!(at_guard.finish(), Err(error));
        assert_eq!(oracle(namespace, &key[..guard]), Err(error));
        assert_eq!(by_single_bytes(namespace, &key), Err(error));
        assert_eq!(oracle(namespace, &key), Err(error));
    }

    let mut first_wins = validator(SemanticNamespace::DataBag);
    let first = first_wins
        .push(b"RHP\x02\x01\0\x05")
        .expect_err("an escape other than 00 and FF is refused");
    assert_eq!(first, RhoPathError::InvalidEscape(5));
    assert_eq!(first_wins.push(b"\0\x06"), Err(first));
    assert_eq!(first_wins.finish(), Err(first));
}

#[test]
fn v2_stream_validator_has_constant_retained_state() {
    assert!(std::mem::size_of::<RhoPathStreamValidatorV2>() <= 32);
    assert!(!std::mem::needs_drop::<RhoPathStreamValidatorV2>());
    let empty: &[u8] = &[];
    let zeros = vec![0_u8; 65_537];
    let ones = vec![1_u8; 65_537];
    let channel: &[u8] = b"c";
    let many = vec![channel; 1_025];
    let pairs = [
        (
            SemanticNamespace::DataBag,
            RhoPathV2::datum_key(empty, empty, empty),
            RhoPathV2::datum_key(&zeros, &ones, &zeros),
        ),
        (
            SemanticNamespace::ContinuationMap,
            RhoPathV2::continuation_key(&[empty], empty).expect("one channel"),
            RhoPathV2::continuation_key(&many, &zeros).expect("1,025 channels"),
        ),
        (
            SemanticNamespace::JoinBag,
            RhoPathV2::join_key(empty, empty),
            RhoPathV2::join_key(&zeros, &ones),
        ),
    ];
    for (namespace, short, long) in &pairs {
        let mut after_short = validator(*namespace);
        let mut after_long = validator(*namespace);
        for byte in short {
            assert_eq!(after_short.push(std::slice::from_ref(byte)), Ok(()));
        }
        for byte in long {
            assert_eq!(after_long.push(std::slice::from_ref(byte)), Ok(()));
        }
        assert_eq!(after_short, after_long);
        assert_eq!(after_short.finish(), Ok(()));
        assert_eq!(after_long.finish(), Ok(()));
    }
}
