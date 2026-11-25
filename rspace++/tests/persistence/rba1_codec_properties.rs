use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use proptest::prelude::*;
use proptest::sample::Index;
use proptest::test_runner::{RngAlgorithm, TestCaseError, TestRng, TestRunner};

use super::rba1_generators::{
    ActTarget, AuthorityPlan, AuthorityStore, BagShape, FrameCountChange, HostileClass,
    UNLOADED_CHANNEL, arb_authority_plan, arb_barrier_authority, arb_header_mutation,
    arb_hostile_bytes, arb_rba1_image, arb_subject_mutation, arb_trailing_bytes,
    arb_two_level_authority, bag_shapes, counting_datum_decodes, empty_bag_act, oracle_endpoints,
    reference_channel_count_field, reference_decode, reference_encode, reference_field_offsets,
    reference_layout, reference_layout_with, reference_non_canonical_varint, reference_varint,
    reset_counting_datum_decodes, substitute_bag_act,
};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::persistence::rba1_codec::{
    RBA1_AUTHORITATIVE_PATH_KEY_PROFILE, RBA1_HASH_DOMAIN, RBA1_MAGIC_AND_VERSION,
    RBA1_SHADOW_PATH_KEY_PROFILE, Rba1DecodeError, Rba1Field, Rba1Image, Rba1PathKeyProfile,
    Rba1PrepareError, Rba1ValidationError, decode_rba1, decode_rba1_body, decode_rba1_prefix,
    encode_rba1, encode_rba1_into, prepare_rba1_checkpoint, rba1_channel_path,
    rba1_checkpoint_digest, rba1_checkpoint_hash_preimage, rba1_direct_act_objects,
    rba1_direct_object_replay, rba1_inner_bag_act_of_channel, validate_rba1, write_rba1_checkpoint,
};
use crate::rspace::rho_path::RhoPathV1;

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

fn prepared(store: &AuthorityStore, property: &str) -> Result<Rba1Image, TestCaseError> {
    prepare_rba1_checkpoint(store).map_err(|error| {
        TestCaseError::fail(format!("{property}: a barrier-free authority was refused: {error}"))
    })
}

fn readable_endpoints(
    act: &[u8],
    property: &str,
) -> Result<Vec<(Vec<u8>, Option<u64>)>, TestCaseError> {
    oracle_endpoints(act).map_err(|error| {
        TestCaseError::fail(format!("{property}: the ACT image is not canonical: {error}"))
    })
}

fn has_multi_byte_length(image: &Rba1Image) -> bool {
    image.outer_act.len() >= 128 ||
        image
            .inner_bag_acts
            .iter()
            .any(|inner_bag_act| inner_bag_act.len() >= 128)
}

#[derive(Debug, Default)]
struct RoundTripCoverage {
    images_with_inner_frames: usize,
    images_with_loaded_empty_frames: usize,
    hostile_accepted: usize,
    hostile_rejected: usize,
}

#[test]
fn encode_decode_round_trip_is_exact() {
    let empty_bag = empty_bag_act();
    let coverage = RefCell::new(RoundTripCoverage::default());
    deterministic_runner(64)
        .run(
            &(arb_rba1_image(), arb_trailing_bytes(), arb_hostile_bytes()),
            |(image, trailing, hostile)| {
                let encoded = encode_rba1(&image);
                let body_with_suffix =
                    [&encoded[RBA1_MAGIC_AND_VERSION.len()..], trailing.as_slice()].concat();
                prop_assert_eq!(
                    decode_rba1_body(&body_with_suffix),
                    Ok((image.view(), trailing.as_slice())),
                    "RbaInvDecodeEncode rba1_body_round_trip: the body decoder returns the image \
                     and the untouched suffix"
                );
                let encoded_with_suffix = [encoded.as_slice(), trailing.as_slice()].concat();
                prop_assert_eq!(
                    decode_rba1_prefix(&encoded_with_suffix),
                    Ok((image.view(), trailing.as_slice())),
                    "RbaInvDecodeEncode rba1_prefix_round_trip: the prefix decoder returns the \
                     image and the untouched suffix"
                );
                prop_assert_eq!(
                    decode_rba1(&encoded),
                    Ok(image.view()),
                    "RbaInvDecodeEncode rba1_decode_encode_identity: decoding an encoding returns \
                     its image"
                );
                let production = decode_rba1(&hostile.bytes);
                let formal = reference_decode(&hostile.bytes);
                let agreement = match (&production, &formal) {
                    (Ok(view), Some(formal_image)) => *view == formal_image.view(),
                    (Err(_), None) => true,
                    _ => false,
                };
                prop_assert!(
                    agreement,
                    "RbaInvDecodeEncode decode_rba1: the production decoder ({:?}) and the formal \
                     reader ({:?}) disagree on {:?}",
                    production,
                    formal,
                    hostile
                );
                let mut counters = coverage.borrow_mut();
                counters.images_with_inner_frames += usize::from(!image.inner_bag_acts.is_empty());
                counters.images_with_loaded_empty_frames +=
                    usize::from(image.inner_bag_acts.contains(&empty_bag));
                match production {
                    Ok(_) => counters.hostile_accepted += 1,
                    Err(_) => counters.hostile_rejected += 1,
                }
                Ok(())
            },
        )
        .expect("RBA1 encoding and decoding are exact inverses");
    let coverage = coverage.into_inner();
    println!("RBA1 encode_decode_round_trip_is_exact coverage: {coverage:?}");
    assert!(
        coverage.images_with_inner_frames > 0,
        "RbaInvDecodeEncode: no generated image had an inner frame"
    );
    assert!(
        coverage.images_with_loaded_empty_frames > 0,
        "RbaInvDecodeEncode: no generated image held a loaded-empty Bag frame"
    );
    assert!(
        coverage.hostile_accepted > 0,
        "decode_rba1: no hostile input was accepted by both readers"
    );
    assert!(
        coverage.hostile_rejected > 0,
        "decode_rba1: no hostile input was rejected by both readers"
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum InjectivityPair {
    Independent,
    Identical,
    ByteChanged,
    Resized,
    Resplit,
}

fn frame_mut(image: &mut Rba1Image, frame: usize) -> &mut Vec<u8> {
    match frame {
        0 => &mut image.outer_act,
        inner => &mut image.inner_bag_acts[inner - 1],
    }
}

fn injectivity_pairs(
    left: &Rba1Image,
    right: &Rba1Image,
    selector: Index,
    mask: u8,
) -> Vec<(InjectivityPair, Rba1Image, Rba1Image)> {
    let mut pairs = Vec::with_capacity(5);
    pairs.push((InjectivityPair::Independent, left.clone(), right.clone()));
    pairs.push((InjectivityPair::Identical, left.clone(), left.clone()));
    let frame = selector.index(1 + left.inner_bag_acts.len());
    let mut byte_changed = left.clone();
    if let Some(first_byte) = frame_mut(&mut byte_changed, frame).first_mut() {
        *first_byte ^= mask;
        pairs.push((InjectivityPair::ByteChanged, left.clone(), byte_changed));
    }
    let mut resized = left.clone();
    frame_mut(&mut resized, frame).push(mask);
    pairs.push((InjectivityPair::Resized, left.clone(), resized));
    if left.inner_bag_acts.len() >= 2 {
        let boundary = selector.index(left.inner_bag_acts.len() - 1);
        let mut resplit = left.clone();
        match resplit.inner_bag_acts[boundary].pop() {
            Some(byte) => resplit.inner_bag_acts[boundary + 1].insert(0, byte),
            None if !resplit.inner_bag_acts[boundary + 1].is_empty() => {
                let byte = resplit.inner_bag_acts[boundary + 1].remove(0);
                resplit.inner_bag_acts[boundary].push(byte);
            }
            None => {}
        }
        if resplit != *left {
            pairs.push((InjectivityPair::Resplit, left.clone(), resplit));
        }
    }
    pairs
}

#[test]
fn encoding_is_injective() {
    let coverage = RefCell::new(BTreeMap::<(InjectivityPair, bool), usize>::new());
    deterministic_runner(64)
        .run(
            &(arb_rba1_image(), arb_rba1_image(), any::<Index>(), 1u8..=u8::MAX),
            |(left, right, selector, mask)| {
                for (kind, first, second) in injectivity_pairs(&left, &right, selector, mask) {
                    let equal_encodings = encode_rba1(&first) == encode_rba1(&second);
                    prop_assert_eq!(
                        equal_encodings,
                        first == second,
                        "RbaInvInjective rba1_encoding_is_injective: a {:?} pair has equal \
                         encodings exactly when its images are equal: {:?} / {:?}",
                        kind,
                        first,
                        second
                    );
                    *coverage
                        .borrow_mut()
                        .entry((kind, equal_encodings))
                        .or_insert(0) += 1;
                }
                Ok(())
            },
        )
        .expect("the RBA1 encoding is injective");
    let coverage = coverage.into_inner();
    println!("RBA1 encoding_is_injective coverage: {coverage:?}");
    let equal_encoding_pairs = coverage
        .iter()
        .filter(|((_, equal_encodings), _)| *equal_encodings)
        .map(|(_, count)| *count)
        .sum::<usize>();
    assert!(
        equal_encoding_pairs > 0,
        "witness_encoding_injectivity_antecedent WitnessCodecInjective: no generated pair had \
         equal encodings"
    );
    assert!(
        coverage
            .get(&(InjectivityPair::Resplit, false))
            .is_some_and(|count| *count > 0),
        "RbaInvInjective: no generated pair re-split two adjacent inner frames"
    );
}

#[derive(Debug, Default)]
struct TrailingCoverage {
    generated_non_empty: usize,
    witnessed: usize,
}

#[test]
fn trailing_bytes_are_rejected() {
    let coverage = RefCell::new(TrailingCoverage::default());
    deterministic_runner(64)
        .run(&(arb_rba1_image(), arb_trailing_bytes()), |(image, trailing)| {
            let encoded = encode_rba1(&image);
            for suffix in [trailing.as_slice(), [0u8].as_slice()] {
                if suffix.is_empty() {
                    continue;
                }
                let extended = [encoded.as_slice(), suffix].concat();
                let expected = Err(Rba1DecodeError::TrailingBytes {
                    offset: encoded.len(),
                    length: suffix.len(),
                });
                prop_assert_eq!(
                    decode_rba1(&extended),
                    expected,
                    "RbaInvTrailingRejected rba1_rejects_trailing_bytes: {} trailing bytes after \
                     the image are rejected",
                    suffix.len()
                );
            }
            let mut counters = coverage.borrow_mut();
            counters.generated_non_empty += usize::from(!trailing.is_empty());
            counters.witnessed += 1;
            Ok(())
        })
        .expect("bytes after an RBA1 image are rejected");
    let coverage = coverage.into_inner();
    println!("RBA1 trailing_bytes_are_rejected coverage: {coverage:?}");
    assert!(
        coverage.generated_non_empty > 0,
        "witness_trailing_bytes_antecedent WitnessCodecTrailing: no generated suffix was non-empty"
    );
    assert!(coverage.witnessed > 0, "RbaInvTrailingRejected: no image was extended");
}

#[derive(Debug, Default)]
struct HeaderCoverage {
    magic: usize,
    version: usize,
}

#[test]
fn wrong_magic_or_version_is_rejected() {
    assert_eq!(
        decode_rba1(b"EPM1"),
        Err(Rba1DecodeError::WrongMagic { found: *b"EPM" }),
        "RbaInvMagicRejected rba1_rejects_wrong_magic: the EPM1 magic is rejected"
    );
    assert_eq!(
        decode_rba1(&[b'E', b'P', b'M', 1]),
        Err(Rba1DecodeError::WrongMagic { found: *b"EPM" }),
        "RbaInvMagicRejected rba1_rejects_wrong_magic: a foreign magic before RBA1's version byte \
         is rejected"
    );
    assert_eq!(
        decode_rba1(&[b'R', b'B', b'A', 2]),
        Err(Rba1DecodeError::WrongVersion { found: 2 }),
        "RbaInvVersionRejected rba1_rejects_wrong_version: version 2 is rejected"
    );
    let coverage = RefCell::new(HeaderCoverage::default());
    deterministic_runner(64)
        .run(&(arb_rba1_image(), arb_header_mutation()), |(image, mutation)| {
            let mutated = mutation.apply(&encode_rba1(&image));
            match mutation.position {
                3 => {
                    let expected = Rba1DecodeError::WrongVersion { found: mutated[3] };
                    prop_assert_eq!(
                        decode_rba1(&mutated),
                        Err(expected.clone()),
                        "RbaInvVersionRejected rba1_rejects_wrong_version: a changed version byte \
                         is rejected"
                    );
                    prop_assert_eq!(
                        validate_rba1(&mutated),
                        Err(Rba1ValidationError::Decode(expected)),
                        "RbaInvVersionRejected rba1_rejects_wrong_version: validation rejects a \
                         changed version byte"
                    );
                    coverage.borrow_mut().version += 1;
                }
                _ => {
                    let expected = Rba1DecodeError::WrongMagic {
                        found: [mutated[0], mutated[1], mutated[2]],
                    };
                    prop_assert_eq!(
                        decode_rba1(&mutated),
                        Err(expected.clone()),
                        "RbaInvMagicRejected rba1_rejects_wrong_magic: a changed magic byte is \
                         rejected"
                    );
                    prop_assert_eq!(
                        validate_rba1(&mutated),
                        Err(Rba1ValidationError::Decode(expected)),
                        "RbaInvMagicRejected rba1_rejects_wrong_magic: validation rejects a \
                         changed magic byte"
                    );
                    coverage.borrow_mut().magic += 1;
                }
            }
            Ok(())
        })
        .expect("a changed RBA1 header is rejected");
    let coverage = coverage.into_inner();
    println!("RBA1 wrong_magic_or_version_is_rejected coverage: {coverage:?}");
    assert!(coverage.magic > 0, "RbaInvMagicRejected: no magic byte was changed");
    assert!(coverage.version > 0, "RbaInvVersionRejected: no version byte was changed");
}

#[test]
fn frames_are_the_native_act_objects() {
    let loaded_empty_authorities = RefCell::new(0usize);
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            let image = prepared(&authority.store, "RbaInvDirectObjects")?;
            let view = image.view();
            let objects = rba1_direct_act_objects(&view).collect::<Vec<_>>();
            prop_assert_eq!(
                objects.len(),
                1 + authority.plan.channels.len(),
                "RbaInvDirectObjects rba1_frames_are_exact_pathmap_act_objects: one outer ACT \
                 object and one Bag ACT object per loaded channel"
            );
            let expected_outer_act = authority.plan.expected_outer_act();
            prop_assert_eq!(
                objects[0],
                expected_outer_act.as_slice(),
                "RbaInvDirectObjects rba1_frames_are_exact_pathmap_act_objects: the outer object \
                 is PathMap's own ACT image of the outer channel trie"
            );
            let mut inner_objects = objects[1..]
                .iter()
                .map(|object| object.to_vec())
                .collect::<Vec<_>>();
            inner_objects.sort();
            let mut expected_inner_objects = authority
                .plan
                .expected_bag_acts_by_marker()
                .into_values()
                .collect::<Vec<_>>();
            expected_inner_objects.sort();
            prop_assert_eq!(
                inner_objects,
                expected_inner_objects,
                "RbaInvDirectObjects rba1_frames_are_exact_pathmap_act_objects: the inner objects \
                 are PathMap's own ACT images of the channel Bags"
            );
            *loaded_empty_authorities.borrow_mut() +=
                usize::from(authority.plan.loaded_empty_count() > 0);
            Ok(())
        })
        .expect("RBA1 frames are the native ACT objects");
    let loaded_empty_authorities = loaded_empty_authorities.into_inner();
    println!(
        "RBA1 frames_are_the_native_act_objects loaded_empty_authorities: \
         {loaded_empty_authorities:?}"
    );
    assert!(
        loaded_empty_authorities > 0,
        "RbaInvDirectObjects: no generated authority had a loaded-empty channel"
    );
}

#[derive(Debug, Default)]
struct ReplayCoverage {
    replays: usize,
    non_replays: usize,
    datum_authorities: usize,
}

#[test]
fn direct_replay_uses_no_logical_projection() {
    let coverage = RefCell::new(ReplayCoverage::default());
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            reset_counting_datum_decodes();
            let image = prepared(&authority.store, "RbaInvNoLogicalProjection")?;
            let mut written = Vec::new();
            write_rba1_checkpoint(&authority.store, &mut written).map_err(|error| {
                TestCaseError::fail(format!(
                    "RbaInvNoLogicalProjection rba1_direct_replay_uses_no_logical_projection: the \
                     writer refused a barrier-free authority: {error}"
                ))
            })?;
            let datum_decodes = counting_datum_decodes();
            let encoded = encode_rba1(&image);
            prop_assert_eq!(
                &written,
                &encoded,
                "RbaInvNoLogicalProjection rba1_direct_replay_uses_no_logical_projection: the \
                 writer emits the encoding of the prepared image"
            );
            let view = image.view();
            let concatenated = rba1_direct_act_objects(&view).collect::<Vec<_>>().concat();
            prop_assert!(
                rba1_direct_object_replay(&view, &concatenated),
                "RbaInvNoLogicalProjection rba1_direct_replay_uses_no_logical_projection: the \
                 direct objects replay their own concatenation"
            );
            let extended = [concatenated.as_slice(), [9u8].as_slice()].concat();
            prop_assert!(
                !rba1_direct_object_replay(&view, &extended),
                "RbaInvNoLogicalProjection rba1_direct_replay_uses_no_logical_projection: a \
                 candidate with one extra byte is not a replay"
            );
            prop_assert!(
                !rba1_direct_object_replay(&view, &concatenated[..concatenated.len() - 1]),
                "RbaInvNoLogicalProjection rba1_direct_replay_uses_no_logical_projection: a \
                 candidate missing its last byte is not a replay"
            );
            prop_assert_eq!(
                datum_decodes,
                0,
                "RbaInvNoLogicalProjection rba1_direct_replay_uses_no_logical_projection: \
                 preparing and writing the checkpoint decoded {} datums",
                datum_decodes
            );
            let mut counters = coverage.borrow_mut();
            counters.replays += 1;
            counters.non_replays += 2;
            counters.datum_authorities += usize::from(authority.plan.has_datum_endpoint());
            Ok(())
        })
        .expect("direct RBA1 replay uses no logical projection");
    let coverage = coverage.into_inner();
    println!("RBA1 direct_replay_uses_no_logical_projection coverage: {coverage:?}");
    assert!(
        coverage.replays > 0 && coverage.non_replays > 0,
        "witness_direct_replay_both_sides WitnessCodecDirectReplay: replay and non-replay were \
         not both exercised"
    );
    assert!(
        coverage.datum_authorities > 0,
        "RbaInvNoLogicalProjection: no generated authority held a datum endpoint"
    );
}

#[derive(Debug, Default)]
struct BarrierCoverage {
    barrier_authorities: usize,
    barriers: usize,
}

#[test]
fn barrier_bearing_authority_is_refused() {
    let coverage = RefCell::new(BarrierCoverage::default());
    deterministic_runner(64)
        .run(&arb_barrier_authority(), |authority| {
            let store = authority.guard.store();
            let expected = authority.expected_refusal();
            prop_assert_eq!(
                prepare_rba1_checkpoint(store),
                Err(expected),
                "RbaInvBarrierRejected \
                 checkpoint_preparation_rejects_every_barrier_bearing_authority: preparation \
                 refuses at the first barrier in outer endpoint order"
            );
            let sentinel = vec![0xA5, 0x5A, 0xA5];
            let mut output = sentinel.clone();
            prop_assert_eq!(
                write_rba1_checkpoint(store, &mut output),
                Err(expected),
                "RbaInvBarrierRejected \
                 checkpoint_preparation_rejects_every_barrier_bearing_authority: the writer \
                 refuses a barrier-bearing authority"
            );
            prop_assert_eq!(
                output,
                sentinel,
                "RbaInvBarrierRejected \
                 checkpoint_preparation_rejects_every_barrier_bearing_authority: no byte is \
                 written before the refusal"
            );
            let mut counters = coverage.borrow_mut();
            counters.barrier_authorities += 1;
            counters.barriers += authority.guard.barrier_paths().len();
            Ok(())
        })
        .expect("a barrier-bearing authority is refused before any byte is written");
    let coverage = coverage.into_inner();
    println!("RBA1 barrier_bearing_authority_is_refused coverage: {coverage:?}");
    assert!(
        coverage.barrier_authorities > 0 && coverage.barriers > 0,
        "witness_barrier_antecedent WitnessCodecBarrier: no generated authority carried a barrier"
    );
}

#[derive(Debug, Default)]
struct OrderCoverage {
    loaded_empty_and_non_empty: usize,
    barrier_authorities: usize,
}

#[test]
fn inner_frames_follow_outer_endpoint_order() {
    let coverage = RefCell::new(OrderCoverage::default());
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            let image = prepared(&authority.store, "RbaInvInnerOuterOrder")?;
            let endpoints = readable_endpoints(
                &image.outer_act,
                "RbaInvInnerOuterOrder prepared_inner_frames_follow_exact_outer_endpoint_order",
            )?;
            prop_assert_eq!(
                image.inner_bag_acts.len(),
                endpoints.len(),
                "RbaInvInnerOuterOrder prepared_inner_frames_follow_exact_outer_endpoint_order: \
                 one inner frame per outer endpoint"
            );
            let expected_by_marker = authority.plan.expected_bag_acts_by_marker();
            for (ordinal, ((marker, _), inner_bag_act)) in
                endpoints.iter().zip(&image.inner_bag_acts).enumerate()
            {
                prop_assert_eq!(
                    Some(inner_bag_act),
                    expected_by_marker.get(marker),
                    "RbaInvInnerOuterOrder \
                     prepared_inner_frames_follow_exact_outer_endpoint_order: inner frame {} is \
                     the Bag of the channel at outer endpoint {}",
                    ordinal,
                    ordinal
                );
            }
            coverage.borrow_mut().loaded_empty_and_non_empty +=
                usize::from(authority.plan.has_loaded_empty_and_non_empty_channels());
            Ok(())
        })
        .expect("inner frames follow the outer endpoint order");
    deterministic_runner(64)
        .run(&arb_barrier_authority(), |authority| {
            prop_assert!(
                matches!(
                    prepare_rba1_checkpoint(authority.guard.store()),
                    Err(Rba1PrepareError::BarrierBearingAuthority { .. })
                ),
                "RbaInvInnerOuterOrder prepare_rba1_checkpoint: a barrier-bearing authority \
                 prepares no image"
            );
            coverage.borrow_mut().barrier_authorities += 1;
            Ok(())
        })
        .expect("checkpoint preparation is defined only for barrier-free authorities");
    let coverage = coverage.into_inner();
    println!("RBA1 inner_frames_follow_outer_endpoint_order coverage: {coverage:?}");
    assert!(
        coverage.loaded_empty_and_non_empty > 0,
        "witness_prepared_checkpoint_antecedents WitnessCodecInnerOrder: no prepared image had \
         both a loaded-empty and a non-empty channel"
    );
    assert!(
        coverage.barrier_authorities > 0,
        "RbaInvInnerOuterOrder: no barrier-bearing authority was prepared"
    );
}

#[test]
fn channel_count_is_outer_endpoint_count() {
    let loaded_empty_and_non_empty = RefCell::new(0usize);
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            let image = prepared(&authority.store, "RbaInvChannelCount")?;
            let mut written = Vec::new();
            write_rba1_checkpoint(&authority.store, &mut written).map_err(|error| {
                TestCaseError::fail(format!(
                    "RbaInvChannelCount prepared_channel_count_is_exact_outer_endpoint_count: the \
                     writer refused a barrier-free authority: {error}"
                ))
            })?;
            let endpoints = readable_endpoints(
                &image.outer_act,
                "RbaInvChannelCount prepared_channel_count_is_exact_outer_endpoint_count",
            )?;
            prop_assert_eq!(
                reference_channel_count_field(&written),
                Some(endpoints.len() as u64),
                "RbaInvChannelCount prepared_channel_count_is_exact_outer_endpoint_count: the \
                 written channel count is the outer endpoint count"
            );
            prop_assert_eq!(
                endpoints.len(),
                authority.plan.channels.len(),
                "RbaInvChannelCount prepared_channel_count_is_exact_outer_endpoint_count: the \
                 outer endpoints are the loaded channels"
            );
            prop_assert_eq!(
                image.channel_count(),
                endpoints.len(),
                "RbaInvChannelCount prepared_channel_count_is_exact_outer_endpoint_count: the \
                 prepared image has one inner frame per outer endpoint"
            );
            *loaded_empty_and_non_empty.borrow_mut() +=
                usize::from(authority.plan.has_loaded_empty_and_non_empty_channels());
            Ok(())
        })
        .expect("the RBA1 channel count is the outer endpoint count");
    let loaded_empty_and_non_empty = loaded_empty_and_non_empty.into_inner();
    println!(
        "RBA1 channel_count_is_outer_endpoint_count loaded_empty_and_non_empty: \
         {loaded_empty_and_non_empty:?}"
    );
    assert!(
        loaded_empty_and_non_empty > 0,
        "WitnessCodecChannelCount: no prepared image had both a loaded-empty and a non-empty \
         channel"
    );
}

#[test]
fn loaded_empty_differs_from_unloaded() {
    let empty_bag = empty_bag_act();
    let loaded_empty_channels = RefCell::new(0usize);
    let empty_frames = |image: &Rba1Image| {
        image
            .inner_bag_acts
            .iter()
            .filter(|inner_bag_act| **inner_bag_act == empty_bag)
            .count()
    };
    deterministic_runner(64)
        .run(
            &arb_authority_plan().prop_map(AuthorityPlan::with_loaded_empty_witness),
            |with_plan| {
                let without_plan = with_plan.without_loaded_empty_channels();
                let loaded_empty = with_plan.loaded_empty_count();
                let with_image = prepared(&with_plan.build_store(), "RbaInvLoadedEmptyDistinct")?;
                let without_image =
                    prepared(&without_plan.build_store(), "RbaInvLoadedEmptyDistinct")?;
                prop_assert_eq!(
                    with_image.inner_bag_acts.len(),
                    without_image.inner_bag_acts.len() + loaded_empty,
                    "RbaInvLoadedEmptyDistinct \
                     loaded_empty_is_distinct_from_unloaded_for_every_act_image: each \
                     loaded-empty channel keeps its own inner frame"
                );
                prop_assert_eq!(
                    empty_frames(&with_image),
                    empty_frames(&without_image) + loaded_empty,
                    "RbaInvLoadedEmptyDistinct \
                     loaded_empty_is_distinct_from_unloaded_for_every_act_image: each \
                     loaded-empty frame is the empty Bag's ACT image"
                );
                prop_assert_ne!(
                    &with_image,
                    &without_image,
                    "RbaInvLoadedEmptyDistinct \
                     loaded_empty_is_distinct_from_unloaded_for_every_act_image: the two images \
                     differ"
                );
                let loaded_empty_only = Rba1Image {
                    outer_act: with_image.outer_act.clone(),
                    inner_bag_acts: vec![empty_bag.clone()],
                };
                let unloaded_only = Rba1Image {
                    outer_act: with_image.outer_act.clone(),
                    inner_bag_acts: Vec::new(),
                };
                prop_assert_ne!(
                    encode_rba1(&loaded_empty_only),
                    encode_rba1(&unloaded_only),
                    "RbaInvLoadedEmptyBytesDistinct \
                     loaded_empty_and_unloaded_have_distinct_rba1_bytes: one loaded-empty frame \
                     changes the bytes"
                );
                prop_assert_ne!(
                    encode_rba1(&with_image),
                    encode_rba1(&without_image),
                    "RbaInvLoadedEmptyBytesDistinct \
                     loaded_empty_and_unloaded_have_distinct_rba1_bytes: the loaded-empty \
                     authority and its unloaded variant have distinct bytes"
                );
                *loaded_empty_channels.borrow_mut() += loaded_empty;
                Ok(())
            },
        )
        .expect("a loaded-empty channel is distinct from an unloaded one");
    let loaded_empty_channels = loaded_empty_channels.into_inner();
    println!(
        "RBA1 loaded_empty_differs_from_unloaded loaded_empty_channels: {loaded_empty_channels:?}"
    );
    assert!(
        loaded_empty_channels > 0,
        "RbaInvLoadedEmptyDistinct: no generated authority had a loaded-empty channel"
    );
}

#[test]
fn hash_preimage_is_domain_separated() {
    deterministic_runner(64)
        .run(&arb_rba1_image(), |image| {
            let preimage = rba1_checkpoint_hash_preimage(&image);
            prop_assert_ne!(
                &preimage[..4],
                b"EPM1".as_slice(),
                "RbaInvHashDomainSeparated rba1_hash_preimage_is_domain_separated_from_epm1: the \
                 RBA1 hash preimage does not begin with the EPM1 magic"
            );
            let expected =
                [[82u8, 66, 65, 72, 1].as_slice(), encode_rba1(&image).as_slice()].concat();
            prop_assert_eq!(
                preimage,
                expected,
                "RbaInvHashDomainSeparated rba1_checkpoint_hash_preimage: the preimage is RBAH \
                 0x01 followed by the RBA1 encoding"
            );
            Ok(())
        })
        .expect("the RBA1 hash preimage is domain separated");
}

#[derive(Debug, Default)]
struct LayoutCoverage {
    loaded_empty_frames: usize,
    multi_byte_lengths: usize,
}

#[test]
fn encoder_matches_the_formal_layout() {
    assert_eq!(
        RBA1_MAGIC_AND_VERSION,
        [82, 66, 65, 1],
        "rba1_magic_and_version: RBA1 begins with RBA and version 1"
    );
    assert_eq!(
        RBA1_HASH_DOMAIN,
        [82, 66, 65, 72, 1],
        "rba1_hash_domain: the RBA1 hash domain is RBAH and version 1"
    );
    let fixture = Rba1Image {
        outer_act: vec![1, 2, 3],
        inner_bag_acts: vec![vec![4, 5], Vec::new()],
    };
    assert_eq!(
        encode_rba1(&fixture),
        [82, 66, 65, 1, 3, 1, 2, 3, 2, 2, 4, 5, 0],
        "encode_rba1: the formal fixture"
    );
    let empty_bag = empty_bag_act();
    let coverage = RefCell::new(LayoutCoverage::default());
    deterministic_runner(64)
        .run(&(arb_rba1_image(), prop::collection::vec(any::<u8>(), 0..=4)), |(image, prefix)| {
            let encoded = encode_rba1(&image);
            let formal = reference_encode(&image);
            prop_assert_eq!(&encoded, &formal, "encode_rba1: the encoder writes the formal layout");
            let mut appended = prefix.clone();
            encode_rba1_into(&image, &mut appended);
            let expected_appended = [prefix.as_slice(), formal.as_slice()].concat();
            prop_assert_eq!(
                appended,
                expected_appended,
                "encode_rba1: encode_rba1_into appends exactly the formal layout"
            );
            let mut counters = coverage.borrow_mut();
            counters.loaded_empty_frames += usize::from(image.inner_bag_acts.contains(&empty_bag));
            counters.multi_byte_lengths += usize::from(has_multi_byte_length(&image));
            Ok(())
        })
        .expect("the RBA1 encoder writes the formal layout");
    let coverage = coverage.into_inner();
    println!("RBA1 encoder_matches_the_formal_layout coverage: {coverage:?}");
    assert!(
        coverage.loaded_empty_frames > 0,
        "encode_rba1: no generated image held a loaded-empty Bag frame"
    );
    assert!(
        coverage.multi_byte_lengths > 0,
        "encode_rba1: no generated frame needed a multi-byte length"
    );
}

#[test]
fn channel_paths_use_rho_path_v1() {
    assert_ne!(
        RBA1_AUTHORITATIVE_PATH_KEY_PROFILE,
        Rba1PathKeyProfile::Rci2Shadow,
        "RbaCompatInvRci2ShadowOnly rci2_is_not_authoritative_during_first_cutover: RCI2 is not \
         the authoritative path-key profile"
    );
    assert_eq!(
        RBA1_SHADOW_PATH_KEY_PROFILE,
        Some(Rba1PathKeyProfile::Rci2Shadow),
        "RbaCompatInvRci2ShadowOnly rci2_is_not_authoritative_during_first_cutover: RCI2 stays \
         the shadow profile"
    );
    assert_eq!(
        RBA1_AUTHORITATIVE_PATH_KEY_PROFILE,
        Rba1PathKeyProfile::RhoPathV1,
        "RbaCompatInvRhoPathAuthoritative first_cutover_keeps_rho_path_v1_authoritative: \
         RhoPathV1 is the authoritative path-key profile"
    );
    let channels = RefCell::new(0usize);
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            let image = prepared(&authority.store, "RbaCompatInvRhoPathAuthoritative")?;
            let mut channel_paths = Vec::with_capacity(authority.plan.channels.len());
            for channel in &authority.plan.channels {
                let channel_path = rba1_channel_path(&channel.channel);
                let rho_path_v1 = RhoPathV1::datum_prefix(&channel.channel);
                prop_assert_eq!(
                    &channel_path,
                    &rho_path_v1,
                    "RbaCompatInvRhoPathAuthoritative \
                     first_cutover_keeps_rho_path_v1_authoritative: channel {} is keyed by its \
                     RhoPathV1 prefix",
                    channel.channel
                );
                channel_paths.push(channel_path);
            }
            channel_paths.sort();
            let outer_paths = readable_endpoints(
                &image.outer_act,
                "RbaCompatInvRhoPathAuthoritative first_cutover_keeps_rho_path_v1_authoritative",
            )?
            .into_iter()
            .map(|(path, _)| path)
            .collect::<Vec<_>>();
            prop_assert_eq!(
                outer_paths,
                channel_paths,
                "RbaCompatInvRhoPathAuthoritative first_cutover_keeps_rho_path_v1_authoritative: \
                 the outer ACT's endpoints are exactly the channels' RhoPathV1 prefixes"
            );
            *channels.borrow_mut() += authority.plan.channels.len();
            Ok(())
        })
        .expect("RBA1 channel paths use RhoPathV1");
    let channels = channels.into_inner();
    println!("RBA1 channel_paths_use_rho_path_v1 channels: {channels:?}");
    assert!(channels > 0, "RbaCompatInvRhoPathAuthoritative: no generated authority had a channel");
}

#[derive(Debug, Default)]
struct IdentityCoverage {
    distinct_channel_acts: usize,
    loaded_empty_lookups: usize,
}

#[test]
fn physical_identity_is_the_domain_separated_preimage() {
    let coverage = RefCell::new(IdentityCoverage::default());
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            let image = prepared(&authority.store, "RbaCompatInvPhysicalNotSemanticIdentity")?;
            let view = image.view();
            let encoded = encode_rba1(&image);
            let preimage = [[82u8, 66, 65, 72, 1].as_slice(), encoded.as_slice()].concat();
            let expected_digest = Blake2b256Hash::new(&preimage).bytes();
            prop_assert_eq!(
                rba1_checkpoint_digest(&encoded).to_vec(),
                expected_digest,
                "RbaCompatInvPhysicalNotSemanticIdentity \
                 physical_checkpoint_is_not_used_as_semantic_channel_identity: the physical \
                 identity is BLAKE2b-256 of RBAH 0x01 and the encoding"
            );
            let expected_by_marker = authority.plan.expected_bag_acts_by_marker();
            for channel in &authority.plan.channels {
                let found =
                    rba1_inner_bag_act_of_channel(&view, &channel.channel).map_err(|error| {
                        TestCaseError::fail(format!(
                            "RbaCompatInvPhysicalNotSemanticIdentity \
                             physical_checkpoint_is_not_used_as_semantic_channel_identity: the \
                             outer ACT is unreadable: {error}"
                        ))
                    })?;
                let marker = channel.marker();
                prop_assert_eq!(
                    found,
                    expected_by_marker.get(&marker).map(Vec::as_slice),
                    "RbaCompatInvPhysicalNotSemanticIdentity \
                     physical_checkpoint_is_not_used_as_semantic_channel_identity: channel {} is \
                     found by its semantic path",
                    channel.channel
                );
            }
            let unloaded = UNLOADED_CHANNEL.to_owned();
            prop_assert_eq!(
                rba1_inner_bag_act_of_channel(&view, &unloaded),
                Ok(None),
                "RbaCompatInvPhysicalNotSemanticIdentity \
                 physical_checkpoint_is_not_used_as_semantic_channel_identity: an unloaded \
                 channel has no inner frame"
            );
            let mut counters = coverage.borrow_mut();
            counters.distinct_channel_acts +=
                usize::from(expected_by_marker.values().collect::<BTreeSet<_>>().len() >= 2);
            counters.loaded_empty_lookups += authority.plan.loaded_empty_count();
            Ok(())
        })
        .expect("the physical identity is the domain-separated preimage, not a channel identity");
    let coverage = coverage.into_inner();
    println!("RBA1 physical_identity_is_the_domain_separated_preimage coverage: {coverage:?}");
    assert!(
        coverage.distinct_channel_acts > 0,
        "RbaCompatInvPhysicalNotSemanticIdentity: no generated authority had two channels with \
         distinct Bags"
    );
    assert!(
        coverage.loaded_empty_lookups > 0,
        "RbaCompatInvPhysicalNotSemanticIdentity: no loaded-empty channel was looked up"
    );
}

#[derive(Debug, Default)]
struct ValidationCoverage {
    images_with_channels: usize,
    images_with_loaded_empty_frames: usize,
}

#[test]
fn valid_acts_validate() {
    let empty_bag = empty_bag_act();
    let coverage = RefCell::new(ValidationCoverage::default());
    deterministic_runner(64)
        .run(&arb_rba1_image(), |image| {
            let encoded = encode_rba1(&image);
            let validated = validate_rba1(&encoded);
            let expected = Ok(image.view());
            prop_assert_eq!(
                &validated,
                &expected,
                "every_repeated_true_validation_is_true: a prepared image validates and is \
                 recovered exactly"
            );
            let recovered = validated.map_err(|error| {
                TestCaseError::fail(format!(
                    "every_repeated_true_validation_is_true: a prepared image was rejected: \
                     {error}"
                ))
            })?;
            prop_assert_eq!(
                recovered.channel_count(),
                image.channel_count(),
                "every_repeated_true_validation_is_true: the recovered image keeps the prepared \
                 channel count"
            );
            let mut counters = coverage.borrow_mut();
            counters.images_with_channels += usize::from(image.channel_count() > 0);
            counters.images_with_loaded_empty_frames +=
                usize::from(image.inner_bag_acts.contains(&empty_bag));
            Ok(())
        })
        .expect("every prepared RBA1 image validates");
    let coverage = coverage.into_inner();
    println!("RBA1 valid_acts_validate coverage: {coverage:?}");
    assert!(
        coverage.images_with_channels > 0,
        "every_repeated_true_validation_is_true: no generated image had a channel"
    );
    assert!(
        coverage.images_with_loaded_empty_frames > 0,
        "every_repeated_true_validation_is_true: no generated image held a loaded-empty frame"
    );
}

#[derive(Debug, Default)]
struct InvalidActCoverage {
    outer: usize,
    inner: usize,
    inner_at_last_position: usize,
    inner_elsewhere: usize,
}

#[test]
fn invalid_outer_or_inner_act_is_rejected() {
    let coverage = RefCell::new(InvalidActCoverage::default());
    deterministic_runner(64)
        .run(&(arb_two_level_authority(), arb_subject_mutation()), |(authority, mutation)| {
            let image = prepared(&authority.store, "every_repeated_true_validation_is_true")?;
            let base = reference_encode(&image);
            let expected_base = Ok(image.view());
            prop_assert_eq!(
                &validate_rba1(&base),
                &expected_base,
                "every_repeated_true_validation_is_true: the unmutated subject validates"
            );
            let inner_bag_acts = image
                .inner_bag_acts
                .iter()
                .map(Vec::as_slice)
                .collect::<Vec<_>>();
            let channel_count = inner_bag_acts.len() as u64;
            match mutation.act_target {
                ActTarget::Outer => {
                    let mutated_outer_act = mutation
                        .act_mutation
                        .apply(&image.outer_act, ActTarget::Outer);
                    let subject =
                        reference_layout(&mutated_outer_act, channel_count, &inner_bag_acts);
                    let validated = validate_rba1(&subject);
                    prop_assert!(
                        matches!(validated, Err(Rba1ValidationError::InvalidOuterAct(_))),
                        "RbaCompatInvInvalidOuterRejected \
                         invalid_outer_act_exposes_no_recovered_authority: a {:?} outer ACT is \
                         rejected, got {:?}",
                        mutation.act_mutation,
                        validated
                    );
                    coverage.borrow_mut().outer += 1;
                }
                ActTarget::Inner => {
                    for (index, inner_bag_act) in inner_bag_acts.iter().enumerate() {
                        let mutated_inner_bag_act =
                            mutation.act_mutation.apply(inner_bag_act, ActTarget::Inner);
                        let mut mutated_inner_bag_acts = inner_bag_acts.clone();
                        mutated_inner_bag_acts[index] = &mutated_inner_bag_act;
                        let subject = reference_layout(
                            &image.outer_act,
                            channel_count,
                            &mutated_inner_bag_acts,
                        );
                        let validated = validate_rba1(&subject);
                        prop_assert!(
                            matches!(
                                &validated,
                                Err(Rba1ValidationError::InvalidInnerAct { index: rejected, .. })
                                    if *rejected == index
                            ),
                            "RbaCompatInvInvalidInnerRejected \
                             any_invalid_inner_act_exposes_no_recovered_authority: a {:?} inner \
                             ACT at position {} is rejected, got {:?}",
                            mutation.act_mutation,
                            index,
                            validated
                        );
                        let mut counters = coverage.borrow_mut();
                        counters.inner += 1;
                        match index + 1 == inner_bag_acts.len() {
                            true => counters.inner_at_last_position += 1,
                            false => counters.inner_elsewhere += 1,
                        }
                    }
                }
            }
            Ok(())
        })
        .expect("an invalid outer or inner ACT exposes no recovered authority");
    let coverage = coverage.into_inner();
    println!("RBA1 invalid_outer_or_inner_act_is_rejected coverage: {coverage:?}");
    assert!(coverage.outer > 0, "RbaCompatInvInvalidOuterRejected: no outer ACT was mutated");
    assert!(coverage.inner > 0, "RbaCompatInvInvalidInnerRejected: no inner ACT was mutated");
    assert!(
        coverage.inner_at_last_position > 0 && coverage.inner_elsewhere > 0,
        "RbaCompatInvInvalidInnerRejected: inner ACTs were not mutated both at the last position \
         and elsewhere"
    );
}

#[derive(Debug, Default)]
struct CountMismatchCoverage {
    appended: usize,
    removed: usize,
}

#[test]
fn validation_count_mismatch_is_rejected() {
    let empty_bag = empty_bag_act();
    let coverage = RefCell::new(CountMismatchCoverage::default());
    deterministic_runner(64)
        .run(&(arb_two_level_authority(), arb_subject_mutation()), |(authority, mutation)| {
            let image = prepared(&authority.store, "every_repeated_true_validation_is_true")?;
            let base = reference_encode(&image);
            let expected_base = Ok(image.view());
            prop_assert_eq!(
                &validate_rba1(&base),
                &expected_base,
                "every_repeated_true_validation_is_true: the unmutated subject validates"
            );
            let mut inner_bag_acts = image
                .inner_bag_acts
                .iter()
                .map(Vec::as_slice)
                .collect::<Vec<_>>();
            let outer_endpoint_count = inner_bag_acts.len();
            match (mutation.frame_count_change, outer_endpoint_count) {
                (FrameCountChange::RemoveFrame { selector }, 1..) => {
                    inner_bag_acts.remove(selector.index(outer_endpoint_count));
                    coverage.borrow_mut().removed += 1;
                }
                _ => {
                    inner_bag_acts.push(empty_bag.as_slice());
                    coverage.borrow_mut().appended += 1;
                }
            }
            let subject =
                reference_layout(&image.outer_act, inner_bag_acts.len() as u64, &inner_bag_acts);
            let expected = Err(Rba1ValidationError::ChannelCountMismatch {
                channel_count: inner_bag_acts.len(),
                outer_endpoint_count,
            });
            prop_assert_eq!(
                validate_rba1(&subject),
                expected,
                "RbaCompatInvCountMismatchRejected \
                 mismatched_validation_count_exposes_no_recovered_authority: {} inner Bag ACTs \
                 for {} outer endpoints are rejected",
                inner_bag_acts.len(),
                outer_endpoint_count
            );
            Ok(())
        })
        .expect("a validation count mismatch exposes no recovered authority");
    let coverage = coverage.into_inner();
    println!("RBA1 validation_count_mismatch_is_rejected coverage: {coverage:?}");
    assert!(
        coverage.appended > 0 && coverage.removed > 0,
        "RbaCompatInvCountMismatchRejected: frames were not both appended and removed"
    );
}

#[derive(Debug, Default)]
struct MatrixCoverage {
    zero_channels: usize,
    one_channel: usize,
    several_channels: usize,
    loaded_empty_pairs: usize,
    shapes: BTreeMap<BagShape, usize>,
}

#[derive(Debug, Default)]
struct SubjectMutationCoverage {
    truncations: usize,
    extensions: usize,
    byte_changes: usize,
    count_changes: usize,
    frame_length_changes: usize,
    non_canonical_varints: usize,
    substitutions: usize,
}

#[test]
fn generator_covers_the_required_matrix() {
    let matrix = RefCell::new(MatrixCoverage::default());
    deterministic_runner(64)
        .run(&arb_two_level_authority(), |authority| {
            let image = prepared(&authority.store, "Required executable matrix 1")?;
            let mut counters = matrix.borrow_mut();
            match authority.plan.channels.len() {
                0 => counters.zero_channels += 1,
                1 => counters.one_channel += 1,
                _ => counters.several_channels += 1,
            }
            if authority.plan.loaded_empty_count() > 0 {
                let unloaded_image = prepared(
                    &authority.plan.without_loaded_empty_channels().build_store(),
                    "Required executable matrix 2",
                )?;
                prop_assert_ne!(
                    &image,
                    &unloaded_image,
                    "Required executable matrix 2: loaded-empty versus unloaded: the two \
                     authorities prepare distinct images"
                );
                counters.loaded_empty_pairs += 1;
            }
            for inner_bag_act in &image.inner_bag_acts {
                let shapes = bag_shapes(inner_bag_act).map_err(|error| {
                    TestCaseError::fail(format!(
                        "Required executable matrix 3: an inner Bag ACT is not canonical: {error}"
                    ))
                })?;
                for shape in shapes {
                    *counters.shapes.entry(shape).or_insert(0) += 1;
                }
            }
            Ok(())
        })
        .expect("the authority generator covers matrix items 1 to 3");
    let matrix = matrix.into_inner();
    println!("RBA1 generator_covers_the_required_matrix matrix: {matrix:?}");
    assert!(
        matrix.zero_channels > 0 && matrix.one_channel > 0 && matrix.several_channels > 0,
        "Required executable matrix 1: zero, one and several loaded channels were not all \
         generated"
    );
    assert!(
        matrix.loaded_empty_pairs > 0,
        "Required executable matrix 2: no loaded-empty authority was compared with its unloaded \
         variant"
    );
    for shape in
        [BagShape::Empty, BagShape::Singleton, BagShape::PrefixRelated, BagShape::Branching]
    {
        assert!(
            matrix.shapes.get(&shape).is_some_and(|count| *count > 0),
            "Required executable matrix 3: no {shape:?} inner Bag was generated"
        );
    }

    let mutations = RefCell::new(SubjectMutationCoverage::default());
    deterministic_runner(64)
        .run(&(arb_rba1_image(), arb_subject_mutation()), |(image, mutation)| {
            let base = reference_encode(&image);
            let base_view = image.view();
            let expected_base = Ok(base_view.clone());
            prop_assert_eq!(
                &validate_rba1(&base),
                &expected_base,
                "every_repeated_true_validation_is_true: the unmutated subject validates"
            );
            let base_digest = rba1_checkpoint_digest(&base);
            for length in 0..base.len() {
                prop_assert!(
                    decode_rba1(&base[..length]).is_err(),
                    "Required executable matrix 8: the truncation to {} bytes is rejected",
                    length
                );
            }
            let extended = [base.as_slice(), mutation.extension.as_slice()].concat();
            let expected_trailing = Err(Rba1DecodeError::TrailingBytes {
                offset: base.len(),
                length: mutation.extension.len(),
            });
            prop_assert_eq!(
                decode_rba1(&extended),
                expected_trailing,
                "Required executable matrix 8: an extension is rejected as trailing bytes"
            );
            for position in 0..base.len() {
                let mut changed = base.clone();
                changed[position] ^= mutation.byte_mask;
                if let Ok(view) = decode_rba1(&changed) {
                    prop_assert_ne!(
                        &view,
                        &base_view,
                        "Required executable matrix 8: a byte change at {} never decodes to the \
                         base image",
                        position
                    );
                    prop_assert_eq!(
                        reference_encode(&view.to_image()),
                        changed.clone(),
                        "Required executable matrix 8: an accepted byte change at {} is a \
                         canonical encoding",
                        position
                    );
                }
                prop_assert_ne!(
                    rba1_checkpoint_digest(&changed),
                    base_digest,
                    "Required executable matrix 8: a byte change at {} changes the physical \
                     identity",
                    position
                );
            }
            let inner_bag_acts = image
                .inner_bag_acts
                .iter()
                .map(Vec::as_slice)
                .collect::<Vec<_>>();
            let channel_count = inner_bag_acts.len() as u64;
            let changed_counts = match channel_count {
                0 => vec![1],
                _ => vec![channel_count + 1, channel_count - 1],
            };
            for changed_count in &changed_counts {
                let subject = reference_layout(&image.outer_act, *changed_count, &inner_bag_acts);
                prop_assert!(
                    decode_rba1(&subject).is_err(),
                    "Required executable matrix 8: a channel count of {} for {} frames is rejected",
                    changed_count,
                    channel_count
                );
            }
            let frame = mutation.selector.index(1 + inner_bag_acts.len());
            let (target_field, frame_length) = match frame {
                0 => (Rba1Field::OuterActLength, image.outer_act.len() as u64),
                inner => (
                    Rba1Field::InnerActLength { index: inner - 1 },
                    inner_bag_acts[inner - 1].len() as u64,
                ),
            };
            let length_delta = u64::from(mutation.length_delta);
            let changed_lengths =
                [Some(frame_length + length_delta), frame_length.checked_sub(length_delta)];
            for changed_length in changed_lengths.into_iter().flatten() {
                let subject = reference_layout_with(
                    &image.outer_act,
                    channel_count,
                    &inner_bag_acts,
                    |field, value| match field == target_field {
                        true => reference_varint(changed_length),
                        false => reference_varint(value),
                    },
                );
                if let Ok(view) = decode_rba1(&subject) {
                    prop_assert_ne!(
                        &view,
                        &base_view,
                        "Required executable matrix 8: a changed frame length never decodes to \
                         the base image"
                    );
                    prop_assert_eq!(
                        reference_encode(&view.to_image()),
                        subject.clone(),
                        "Required executable matrix 8: an accepted frame length change is a \
                         canonical encoding"
                    );
                }
            }
            let field_offsets = reference_field_offsets(&image);
            for (field, offset) in &field_offsets {
                let subject = reference_layout_with(
                    &image.outer_act,
                    channel_count,
                    &inner_bag_acts,
                    |candidate, value| match candidate == *field {
                        true => reference_non_canonical_varint(value),
                        false => reference_varint(value),
                    },
                );
                let expected = Err(Rba1DecodeError::NonCanonicalVarint {
                    field: *field,
                    offset: *offset,
                });
                prop_assert_eq!(
                    decode_rba1(&subject),
                    expected,
                    "Required executable matrix 8: a non-canonical varint in {:?} is rejected",
                    field
                );
            }
            let mut counters = mutations.borrow_mut();
            if !image.inner_bag_acts.is_empty() {
                let index = mutation.selector.index(image.inner_bag_acts.len());
                let mut substituted = image.clone();
                substituted.inner_bag_acts[index] =
                    substitute_bag_act(&image.inner_bag_acts[index]);
                let subject = reference_encode(&substituted);
                let expected_decoded = Ok(substituted.view());
                prop_assert_eq!(
                    decode_rba1(&subject),
                    expected_decoded,
                    "Required executable matrix 8: a same-cardinality substitute decodes to its \
                     own image"
                );
                let expected_validated = Ok(substituted.view());
                prop_assert_eq!(
                    validate_rba1(&subject),
                    expected_validated,
                    "Required executable matrix 8: a same-cardinality substitute is itself valid"
                );
                prop_assert_ne!(
                    rba1_checkpoint_digest(&subject),
                    base_digest,
                    "Required executable matrix 8: a same-cardinality substitute has another \
                     physical identity"
                );
                counters.substitutions += 1;
            }
            counters.truncations += base.len();
            counters.extensions += 1;
            counters.byte_changes += base.len();
            counters.count_changes += changed_counts.len();
            counters.frame_length_changes += 1;
            counters.non_canonical_varints += field_offsets.len();
            Ok(())
        })
        .expect("every subject mutation of an RBA1 image is rejected or decodes canonically");
    let mutations = mutations.into_inner();
    println!("RBA1 generator_covers_the_required_matrix mutations: {mutations:?}");
    for (kind, count) in [
        ("truncations", mutations.truncations),
        ("extensions", mutations.extensions),
        ("byte changes", mutations.byte_changes),
        ("count changes", mutations.count_changes),
        ("frame length changes", mutations.frame_length_changes),
        ("non-canonical varints", mutations.non_canonical_varints),
        ("same-cardinality substitutions", mutations.substitutions),
    ] {
        assert!(count > 0, "Required executable matrix 8: no {kind} were generated");
    }
}

#[derive(Debug, Default)]
struct HostileCoverage {
    rejections: BTreeMap<HostileClass, usize>,
    decoded: usize,
}

#[test]
fn hostile_bytes_get_a_typed_rejection_without_panic() {
    let coverage = RefCell::new(HostileCoverage::default());
    deterministic_runner(256)
        .run(&arb_hostile_bytes(), |hostile| {
            let decoded = decode_rba1(&hostile.bytes);
            let validated = validate_rba1(&hostile.bytes);
            if let Ok(view) = &decoded {
                prop_assert_eq!(
                    reference_encode(&view.to_image()),
                    hostile.bytes.clone(),
                    "Required executable matrix 9: an accepted input is the canonical encoding of \
                     its image"
                );
            }
            prop_assert!(
                validated.is_err() || decoded.is_ok(),
                "Required executable matrix 9: validation accepted an input the decoder rejected: \
                 {:?}",
                hostile
            );
            let mut counters = coverage.borrow_mut();
            counters.decoded += usize::from(decoded.is_ok());
            if decoded.is_err() || validated.is_err() {
                *counters.rejections.entry(hostile.class).or_insert(0) += 1;
            }
            Ok(())
        })
        .expect("hostile bytes receive a typed rejection without a panic");
    let coverage = coverage.into_inner();
    println!("RBA1 hostile_bytes_get_a_typed_rejection_without_panic coverage: {coverage:?}");
    for class in [
        HostileClass::NoHeader,
        HostileClass::Rba1Header,
        HostileClass::AnyVersion,
        HostileClass::Framed,
    ] {
        assert!(
            coverage
                .rejections
                .get(&class)
                .is_some_and(|count| *count > 0),
            "Required executable matrix 9: no {class:?} input received a typed rejection"
        );
    }
    assert!(coverage.decoded > 0, "Required executable matrix 9: no hostile input was decoded");
}
