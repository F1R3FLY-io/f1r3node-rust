use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, mpsc};

use pathmap::PathMap;
use pathmap::arena_compact::ArenaCompactTree;
use proptest::prelude::*;
use proptest::sample::{Index, subsequence};
use serde::{Deserialize, Serialize};

use crate::rspace::bag::{Bag, BagDelta, Multiplicity};
use crate::rspace::data_index::{RSpaceDataStore, SyntheticBarrierStoreGuard};
use crate::rspace::guarded_pathmap::ExclusiveRemoval;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hashing::stable_hash_provider::StableHashSerialize;
use crate::rspace::internal::Datum;
use crate::rspace::pathmap_codec::{CompactTrie, CompactTrieError};
use crate::rspace::persistence::CanonicalSink;
use crate::rspace::persistence::rba1_codec::{
    RBA1_MAGIC_AND_VERSION, Rba1Field, Rba1Image, Rba1PrepareError, prepare_rba1_checkpoint,
};
use crate::rspace::rho_path::{RhoPathEncode, RhoPathV1};
use crate::rspace::serializers::cold_store_decode::{
    ColdStoreDecode, ColdStoreDecodeError, legacy_prefix,
};
use crate::rspace::serializers::serializers::encode_datum;
use crate::rspace::trace::event::Produce;

const CHANNEL_NAMES: [&str; 6] = ["alpha", "beta", "gamma", "delta", "epsilon", "zeta"];

const LOADED_EMPTY_WITNESS_CHANNEL: &str = "eta";

pub(super) const UNLOADED_CHANNEL: &str = "unloaded";

thread_local! {
    static COUNTING_DATUM_DECODES: Cell<usize> = const { Cell::new(0) };
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub(super) struct CountingDatum(String);

impl StableHashSerialize for CountingDatum {}

impl RhoPathEncode for CountingDatum {
    fn rho_path_structure(&self) -> Vec<u8> { self.0.as_bytes().to_vec() }
}

impl ColdStoreDecode for CountingDatum {
    fn cold_decode_prefix(bytes: &[u8]) -> Result<(Self, usize), ColdStoreDecodeError> {
        COUNTING_DATUM_DECODES.with(|decodes| decodes.set(decodes.get() + 1));
        legacy_prefix(bytes)
    }
}

pub(super) fn reset_counting_datum_decodes() {
    COUNTING_DATUM_DECODES.with(|decodes| decodes.set(0));
}

pub(super) fn counting_datum_decodes() -> usize { COUNTING_DATUM_DECODES.with(Cell::get) }

fn counting_datum(value: u8, persist: bool, discriminator: u8) -> Datum<CountingDatum> {
    Datum {
        a: Arc::new(CountingDatum(format!("datum-{value}"))),
        persist,
        source: Produce::new(
            Blake2b256Hash::new(&[discriminator]),
            Blake2b256Hash::new(&[discriminator, 1]),
            persist,
        ),
    }
}

pub(super) type AuthorityStore = RSpaceDataStore<String, CountingDatum>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum BagPlan {
    LoadedEmpty,
    Datums(Vec<(u8, bool, u8)>),
    RawIdentities {
        structure: Vec<u8>,
        identities: BTreeMap<Vec<u8>, u64>,
    },
}

impl BagPlan {
    fn expected_endpoints(&self) -> BTreeMap<Vec<u8>, u64> {
        let mut endpoints = BTreeMap::new();
        match self {
            Self::LoadedEmpty => {}
            Self::Datums(datums) => {
                for &(value, persist, discriminator) in datums {
                    let datum = counting_datum(value, persist, discriminator);
                    let relative = RhoPathV1::relative_datum_key(
                        &datum.a.rho_path_structure(),
                        &encode_datum(&datum),
                    );
                    *endpoints.entry(relative).or_insert(0) += 1;
                }
            }
            Self::RawIdentities {
                structure,
                identities,
            } => {
                for (identity, multiplicity) in identities {
                    endpoints
                        .insert(RhoPathV1::relative_datum_key(structure, identity), *multiplicity);
                }
            }
        }
        endpoints
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ChannelPlan {
    pub(super) channel: String,
    pub(super) bag: BagPlan,
}

impl ChannelPlan {
    pub(super) fn marker(&self) -> Vec<u8> { RhoPathV1::datum_prefix(&self.channel) }

    pub(super) fn is_loaded_empty(&self) -> bool { matches!(self.bag, BagPlan::LoadedEmpty) }

    pub(super) fn expected_bag_act(&self) -> Vec<u8> { oracle_act(&self.bag.expected_endpoints()) }

    fn populate(&self, store: &mut AuthorityStore) {
        match &self.bag {
            BagPlan::LoadedEmpty => store
                .set_channel(self.channel.clone(), Vec::new())
                .expect("a loaded-empty channel is installed"),
            BagPlan::Datums(datums) => store
                .set_channel(
                    self.channel.clone(),
                    datums.iter().map(|&(value, persist, discriminator)| {
                        counting_datum(value, persist, discriminator)
                    }),
                )
                .expect("a channel of counting datums is installed"),
            BagPlan::RawIdentities {
                structure,
                identities,
            } => {
                let mut delta = BagDelta::new();
                for (identity, multiplicity) in identities {
                    let path = RhoPathV1::datum_key(&self.channel, structure, identity);
                    let multiplicity = Multiplicity::new(*multiplicity)
                        .expect("generated multiplicities are positive");
                    delta
                        .record_addition(&path, multiplicity)
                        .expect("a raw datum identity is recorded");
                }
                store
                    .apply_delta(&delta)
                    .expect("a raw datum delta is applied");
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct AuthorityPlan {
    pub(super) channels: Vec<ChannelPlan>,
}

impl AuthorityPlan {
    pub(super) fn populate(&self, store: &mut AuthorityStore) {
        for channel in &self.channels {
            channel.populate(store);
        }
    }

    pub(super) fn build_store(&self) -> AuthorityStore {
        let mut store = RSpaceDataStore::new();
        self.populate(&mut store);
        store
    }

    pub(super) fn loaded_empty_count(&self) -> usize {
        self.channels
            .iter()
            .filter(|channel| channel.is_loaded_empty())
            .count()
    }

    pub(super) fn has_loaded_empty_and_non_empty_channels(&self) -> bool {
        let loaded_empty = self.loaded_empty_count();
        loaded_empty > 0 && loaded_empty < self.channels.len()
    }

    pub(super) fn has_datum_endpoint(&self) -> bool {
        self.channels
            .iter()
            .any(|channel| !channel.bag.expected_endpoints().is_empty())
    }

    pub(super) fn with_loaded_empty_witness(mut self) -> Self {
        if self.loaded_empty_count() == 0 {
            self.channels.push(ChannelPlan {
                channel: LOADED_EMPTY_WITNESS_CHANNEL.to_owned(),
                bag: BagPlan::LoadedEmpty,
            });
        }
        self
    }

    pub(super) fn without_loaded_empty_channels(&self) -> Self {
        Self {
            channels: self
                .channels
                .iter()
                .filter(|channel| !channel.is_loaded_empty())
                .cloned()
                .collect(),
        }
    }

    pub(super) fn expected_outer_act(&self) -> Vec<u8> {
        oracle_act(
            &self
                .channels
                .iter()
                .map(|channel| (channel.marker(), 0))
                .collect(),
        )
    }

    pub(super) fn expected_bag_acts_by_marker(&self) -> BTreeMap<Vec<u8>, Vec<u8>> {
        self.channels
            .iter()
            .map(|channel| (channel.marker(), channel.expected_bag_act()))
            .collect()
    }

    fn barrier_paths(&self, choices: &[(u8, Index, u8)]) -> Vec<Vec<u8>> {
        let mut barrier_paths = BTreeSet::new();
        for &(kind, selector, byte) in choices {
            let barrier_path = match (kind, self.channels.is_empty()) {
                (1, false) => {
                    let marker = self.channels[selector.index(self.channels.len())].marker();
                    let cut = 1 + usize::from(byte) % (marker.len() - 1);
                    marker[..cut].to_vec()
                }
                (2, false) => {
                    let mut marker = self.channels[selector.index(self.channels.len())].marker();
                    marker.push(byte);
                    marker
                }
                _ => RhoPathV1::datum_prefix(&format!("barrier-{byte}")),
            };
            barrier_paths.insert(barrier_path);
        }
        barrier_paths.into_iter().collect()
    }
}

#[derive(Debug)]
pub(super) struct TwoLevelAuthority {
    pub(super) plan: AuthorityPlan,
    pub(super) store: AuthorityStore,
}

#[derive(Debug)]
pub(super) struct BarrierAuthority {
    pub(super) plan: AuthorityPlan,
    pub(super) guard: SyntheticBarrierStoreGuard<String, CountingDatum>,
}

impl BarrierAuthority {
    pub(super) fn expected_refusal(&self) -> Rba1PrepareError {
        let first_barrier = self
            .guard
            .barrier_paths()
            .iter()
            .min()
            .expect("a barrier authority plants at least one barrier");
        let endpoint_ordinal = self
            .plan
            .channels
            .iter()
            .filter(|channel| channel.marker() < *first_barrier)
            .count();
        Rba1PrepareError::BarrierBearingAuthority { endpoint_ordinal }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct HeaderMutation {
    pub(super) position: usize,
    pub(super) mask: u8,
}

impl HeaderMutation {
    pub(super) fn apply(&self, encoded: &[u8]) -> Vec<u8> {
        let mut mutated = encoded.to_vec();
        mutated[self.position] ^= self.mask;
        mutated
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ActTarget {
    Outer,
    Inner,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ActMutation {
    Truncate { removed: usize },
    Append { appended: Vec<u8> },
    Empty,
    WrongValueDomain,
}

impl ActMutation {
    pub(super) fn apply(&self, act: &[u8], target: ActTarget) -> Vec<u8> {
        match self {
            Self::Truncate { removed } => act[..act.len().saturating_sub(*removed)].to_vec(),
            Self::Append { appended } => [act, appended.as_slice()].concat(),
            Self::Empty => Vec::new(),
            Self::WrongValueDomain => {
                let wrong_value = match target {
                    ActTarget::Outer => 1,
                    ActTarget::Inner => 0,
                };
                let mut endpoints = oracle_endpoints(act)
                    .expect("a mutated base ACT is canonical")
                    .into_iter()
                    .map(|(path, _)| (path, wrong_value))
                    .collect::<BTreeMap<_, _>>();
                if endpoints.is_empty() {
                    endpoints.insert(vec![0], wrong_value);
                }
                oracle_act(&endpoints)
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum FrameCountChange {
    AppendValidFrame,
    RemoveFrame { selector: Index },
}

#[derive(Clone, Debug)]
pub(super) struct SubjectMutation {
    pub(super) act_target: ActTarget,
    pub(super) act_mutation: ActMutation,
    pub(super) frame_count_change: FrameCountChange,
    pub(super) byte_mask: u8,
    pub(super) extension: Vec<u8>,
    pub(super) length_delta: u8,
    pub(super) selector: Index,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum HostileClass {
    NoHeader,
    Rba1Header,
    AnyVersion,
    Framed,
}

#[derive(Clone, Debug)]
pub(super) struct HostileBytes {
    pub(super) class: HostileClass,
    pub(super) bytes: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum BagShape {
    Empty,
    Singleton,
    PrefixRelated,
    Branching,
}

fn arb_bag_plan() -> impl Strategy<Value = BagPlan> {
    let short_identities =
        prop::collection::btree_map(prop::collection::vec(0u8..4, 0..4), 1u64..4, 1..=4);
    let long_identity = (prop::collection::vec(any::<u8>(), 120..=200), 1u64..4)
        .prop_map(|(identity, multiplicity)| BTreeMap::from([(identity, multiplicity)]));
    let raw_identities = (
        prop::collection::vec(0u8..3, 0..3),
        prop_oneof![4 => short_identities, 1 => long_identity],
    )
        .prop_map(|(structure, identities)| BagPlan::RawIdentities {
            structure,
            identities,
        });
    prop_oneof![
        2 => Just(BagPlan::LoadedEmpty),
        3 => prop::collection::vec((0u8..4, any::<bool>(), 0u8..6), 1..=4).prop_map(BagPlan::Datums),
        3 => raw_identities,
    ]
}

pub(super) fn arb_authority_plan() -> impl Strategy<Value = AuthorityPlan> {
    subsequence(CHANNEL_NAMES.to_vec(), 0..=4)
        .prop_flat_map(|names| {
            let bags = prop::collection::vec(arb_bag_plan(), names.len());
            (Just(names), bags)
        })
        .prop_map(|(names, bags)| AuthorityPlan {
            channels: names
                .into_iter()
                .zip(bags)
                .map(|(channel, bag)| ChannelPlan {
                    channel: channel.to_owned(),
                    bag,
                })
                .collect(),
        })
}

pub(super) fn arb_two_level_authority() -> impl Strategy<Value = TwoLevelAuthority> {
    arb_authority_plan().prop_map(|plan| {
        let store = plan.build_store();
        TwoLevelAuthority { plan, store }
    })
}

pub(super) fn arb_rba1_image() -> impl Strategy<Value = Rba1Image> {
    arb_two_level_authority().prop_map(|authority| {
        prepare_rba1_checkpoint(&authority.store)
            .expect("a barrier-free authority prepares an RBA1 image")
    })
}

pub(super) fn arb_trailing_bytes() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..=8)
}

pub(super) fn arb_header_mutation() -> impl Strategy<Value = HeaderMutation> {
    (0usize..4, 1u8..=u8::MAX).prop_map(|(position, mask)| HeaderMutation { position, mask })
}

fn arb_act_mutation() -> impl Strategy<Value = ActMutation> {
    prop_oneof![
        (1usize..=24).prop_map(|removed| ActMutation::Truncate { removed }),
        prop::collection::vec(any::<u8>(), 1..=4)
            .prop_map(|appended| ActMutation::Append { appended }),
        Just(ActMutation::Empty),
        Just(ActMutation::WrongValueDomain),
    ]
}

pub(super) fn arb_subject_mutation() -> impl Strategy<Value = SubjectMutation> {
    (
        prop_oneof![Just(ActTarget::Outer), Just(ActTarget::Inner)],
        arb_act_mutation(),
        prop_oneof![
            Just(FrameCountChange::AppendValidFrame),
            any::<Index>().prop_map(|selector| FrameCountChange::RemoveFrame { selector }),
        ],
        1u8..=u8::MAX,
        prop::collection::vec(any::<u8>(), 1..=4),
        1u8..=3,
        any::<Index>(),
    )
        .prop_map(
            |(
                act_target,
                act_mutation,
                frame_count_change,
                byte_mask,
                extension,
                length_delta,
                selector,
            )| SubjectMutation {
                act_target,
                act_mutation,
                frame_count_change,
                byte_mask,
                extension,
                length_delta,
                selector,
            },
        )
}

pub(super) fn arb_hostile_bytes() -> impl Strategy<Value = HostileBytes> {
    let small_bytes = || prop::collection::vec(prop_oneof![8 => 0u8..8, 2 => any::<u8>()], 0..=24);
    prop_oneof![
        prop::collection::vec(any::<u8>(), 0..=24).prop_map(|bytes| HostileBytes {
            class: HostileClass::NoHeader,
            bytes,
        }),
        small_bytes().prop_map(|body| HostileBytes {
            class: HostileClass::Rba1Header,
            bytes: [RBA1_MAGIC_AND_VERSION.as_slice(), body.as_slice()].concat(),
        }),
        (any::<u8>(), small_bytes()).prop_map(|(version, body)| HostileBytes {
            class: HostileClass::AnyVersion,
            bytes: [[b'R', b'B', b'A', version].as_slice(), body.as_slice()].concat(),
        }),
        prop::collection::vec(prop::collection::vec(any::<u8>(), 0..=6), 1..=4).prop_map(
            |frames| {
                let inner_bag_acts = frames[1..].iter().map(Vec::as_slice).collect::<Vec<_>>();
                HostileBytes {
                    class: HostileClass::Framed,
                    bytes: reference_layout(
                        &frames[0],
                        inner_bag_acts.len() as u64,
                        &inner_bag_acts,
                    ),
                }
            }
        ),
    ]
}

pub(super) fn arb_barrier_authority() -> impl Strategy<Value = BarrierAuthority> {
    (arb_authority_plan(), prop::collection::vec((0u8..3, any::<Index>(), any::<u8>()), 1..=3))
        .prop_map(|(plan, choices)| {
            let barrier_paths = plan.barrier_paths(&choices);
            let populating_plan = plan.clone();
            let guard = SyntheticBarrierStoreGuard::build(
                move |store| populating_plan.populate(store),
                barrier_paths,
                None,
            );
            BarrierAuthority { plan, guard }
        })
}

pub(super) fn reference_varint(value: u64) -> Vec<u8> {
    let mut groups = Vec::with_capacity(10);
    let mut remaining = value;
    loop {
        let group = (remaining % 128) as u8;
        remaining /= 128;
        match remaining {
            0 => {
                groups.push(group);
                return groups;
            }
            _ => groups.push(group + 128),
        }
    }
}

pub(super) fn reference_non_canonical_varint(value: u64) -> Vec<u8> {
    let mut groups = reference_varint(value);
    let last = groups.len() - 1;
    groups[last] += 128;
    groups.push(0);
    groups
}

pub(super) fn reference_layout_with(
    outer_act: &[u8],
    channel_count: u64,
    inner_bag_acts: &[&[u8]],
    varint_of: impl Fn(Rba1Field, u64) -> Vec<u8>,
) -> Vec<u8> {
    let mut encoded = vec![b'R', b'B', b'A', 1];
    encoded.extend(varint_of(Rba1Field::OuterActLength, outer_act.len() as u64));
    encoded.extend_from_slice(outer_act);
    encoded.extend(varint_of(Rba1Field::ChannelCount, channel_count));
    for (index, inner_bag_act) in inner_bag_acts.iter().enumerate() {
        encoded.extend(varint_of(Rba1Field::InnerActLength { index }, inner_bag_act.len() as u64));
        encoded.extend_from_slice(inner_bag_act);
    }
    encoded
}

pub(super) fn reference_layout(
    outer_act: &[u8],
    channel_count: u64,
    inner_bag_acts: &[&[u8]],
) -> Vec<u8> {
    reference_layout_with(outer_act, channel_count, inner_bag_acts, |_, value| {
        reference_varint(value)
    })
}

pub(super) fn reference_encode(image: &Rba1Image) -> Vec<u8> {
    let inner_bag_acts = image
        .inner_bag_acts
        .iter()
        .map(Vec::as_slice)
        .collect::<Vec<_>>();
    reference_layout(&image.outer_act, inner_bag_acts.len() as u64, &inner_bag_acts)
}

pub(super) fn reference_field_offsets(image: &Rba1Image) -> Vec<(Rba1Field, usize)> {
    let mut offsets = Vec::with_capacity(2 + image.inner_bag_acts.len());
    let mut offset = 4;
    offsets.push((Rba1Field::OuterActLength, offset));
    offset += reference_varint(image.outer_act.len() as u64).len() + image.outer_act.len();
    offsets.push((Rba1Field::ChannelCount, offset));
    offset += reference_varint(image.inner_bag_acts.len() as u64).len();
    for (index, inner_bag_act) in image.inner_bag_acts.iter().enumerate() {
        offsets.push((Rba1Field::InnerActLength { index }, offset));
        offset += reference_varint(inner_bag_act.len() as u64).len() + inner_bag_act.len();
    }
    offsets
}

fn reference_read_varint(bytes: &[u8]) -> Option<(u64, &[u8])> {
    let mut value = 0u128;
    for (position, byte) in bytes.iter().enumerate().take(10) {
        value += u128::from(byte % 128) << (7 * position);
        if *byte < 128 {
            return match (position, *byte) {
                (1.., 0) => None,
                _ => u64::try_from(value)
                    .ok()
                    .map(|value| (value, &bytes[position + 1..])),
            };
        }
    }
    None
}

fn reference_read_frame(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = reference_read_varint(bytes)?;
    let length = usize::try_from(length).ok()?;
    match rest.len() >= length {
        true => Some(rest.split_at(length)),
        false => None,
    }
}

pub(super) fn reference_decode(encoded: &[u8]) -> Option<Rba1Image> {
    let body = encoded.strip_prefix([b'R', b'B', b'A', 1].as_slice())?;
    let (outer_act, mut rest) = reference_read_frame(body)?;
    let (channel_count, after_count) = reference_read_varint(rest)?;
    rest = after_count;
    let mut inner_bag_acts = Vec::new();
    for _ in 0..channel_count {
        let (inner_bag_act, after_frame) = reference_read_frame(rest)?;
        inner_bag_acts.push(inner_bag_act.to_vec());
        rest = after_frame;
    }
    match rest.is_empty() {
        true => Some(Rba1Image {
            outer_act: outer_act.to_vec(),
            inner_bag_acts,
        }),
        false => None,
    }
}

pub(super) fn reference_channel_count_field(encoded: &[u8]) -> Option<u64> {
    let body = encoded.strip_prefix([b'R', b'B', b'A', 1].as_slice())?;
    let (_, rest) = reference_read_frame(body)?;
    reference_read_varint(rest).map(|(channel_count, _)| channel_count)
}

pub(super) fn oracle_act(endpoints: &BTreeMap<Vec<u8>, u64>) -> Vec<u8> {
    let mut map = PathMap::<u64>::new();
    for (path, value) in endpoints {
        map.set_val_at(path, *value);
    }
    act_of(&map)
}

fn act_of(map: &PathMap<u64>) -> Vec<u8> {
    ArenaCompactTree::from_zipper(map.read_zipper(), |value: &u64| *value)
        .get_data()
        .to_vec()
}

pub(super) fn oracle_endpoints(
    act: &[u8],
) -> Result<Vec<(Vec<u8>, Option<u64>)>, CompactTrieError> {
    let trie = CompactTrie::parse_canonical(act)?;
    let mut endpoints = Vec::new();
    if !trie.is_empty() {
        trie.visit(|path, value| {
            endpoints.push((path.to_vec(), value));
            Ok::<(), CompactTrieError>(())
        })?;
    }
    Ok(endpoints)
}

pub(super) fn empty_bag_act() -> Vec<u8> { Bag::new().compact_bytes() }

pub(super) fn substitute_bag_act(act: &[u8]) -> Vec<u8> {
    let mut substitute = oracle_endpoints(act)
        .expect("a substituted base ACT is canonical")
        .into_iter()
        .map(|(path, value)| (path, value.map_or(1, |value| value.saturating_add(1))))
        .collect::<BTreeMap<_, _>>();
    if substitute.is_empty() {
        substitute.insert(vec![0], 1);
    }
    oracle_act(&substitute)
}

pub(super) fn bag_shapes(act: &[u8]) -> Result<BTreeSet<BagShape>, CompactTrieError> {
    let paths = oracle_endpoints(act)?
        .into_iter()
        .map(|(path, _)| path)
        .collect::<Vec<_>>();
    let mut shapes = BTreeSet::new();
    match paths.len() {
        0 => {
            shapes.insert(BagShape::Empty);
        }
        1 => {
            shapes.insert(BagShape::Singleton);
        }
        _ => {
            for (position, left) in paths.iter().enumerate() {
                for right in &paths[position + 1..] {
                    let shape = match left.starts_with(right) || right.starts_with(left) {
                        true => BagShape::PrefixRelated,
                        false => BagShape::Branching,
                    };
                    shapes.insert(shape);
                }
            }
        }
    }
    Ok(shapes)
}

#[test]
fn planted_barriers_retire_through_the_barrier_sink() {
    let plan = AuthorityPlan {
        channels: vec![
            ChannelPlan {
                channel: "alpha".to_owned(),
                bag: BagPlan::Datums(vec![(0, false, 1), (1, true, 2)]),
            },
            ChannelPlan {
                channel: "beta".to_owned(),
                bag: BagPlan::LoadedEmpty,
            },
        ],
    };
    let alpha = plan.channels[0].marker();
    let beta = plan.channels[1].marker();
    let barrier_paths = vec![
        RhoPathV1::datum_prefix(&"barrier".to_owned()),
        alpha[..alpha.len() - 1].to_vec(),
        [beta.as_slice(), &[7]].concat(),
    ];
    let (observer, retirements) = mpsc::channel();
    let guard = SyntheticBarrierStoreGuard::build(
        |store| plan.populate(store),
        barrier_paths.clone(),
        Some(observer),
    );
    assert_eq!(
        guard.barrier_paths(),
        barrier_paths.as_slice(),
        "the guard plants exactly the requested barriers"
    );
    assert!(
        matches!(
            prepare_rba1_checkpoint(guard.store()),
            Err(Rba1PrepareError::BarrierBearingAuthority { .. })
        ),
        "the planted barriers are visible to checkpoint preparation"
    );
    drop(guard);
    let retirement = retirements
        .recv()
        .expect("the guard reports its retirement when it drops");
    println!(
        "RBA1 planted_barriers_retire_through_the_barrier_sink: removals {:?}, outer endpoints {} \
         before planting, {} after planting, {} after retirement, outer ACT {} bytes before \
         planting and {} after retirement",
        retirement.removals,
        retirement.endpoint_count_before_planting,
        retirement.endpoint_count_after_planting,
        retirement.endpoint_count_after_retirement,
        retirement.outer_act_before_planting.len(),
        retirement.outer_act_after_retirement.len()
    );
    assert_eq!(
        retirement.removals,
        vec![ExclusiveRemoval::Removed; barrier_paths.len()],
        "every planted barrier is removed through the barrier sink"
    );
    assert_eq!(
        retirement.endpoint_count_before_planting,
        plan.channels.len(),
        "before planting, the outer endpoints are the loaded channels"
    );
    assert_eq!(
        retirement.endpoint_count_after_planting,
        plan.channels.len() + barrier_paths.len(),
        "each planted barrier adds one outer endpoint"
    );
    assert_eq!(
        retirement.endpoint_count_after_retirement, retirement.endpoint_count_before_planting,
        "the outer endpoint count returns to its value before planting"
    );
    assert_eq!(
        retirement.outer_act_after_retirement, retirement.outer_act_before_planting,
        "retirement restores the outer trie exactly"
    );
}

pub(super) fn authority_channel_candidates() -> Vec<String> {
    let mut candidates = Vec::with_capacity(CHANNEL_NAMES.len() + 2);
    candidates.extend(CHANNEL_NAMES.iter().map(|name| (*name).to_owned()));
    candidates.push(LOADED_EMPTY_WITNESS_CHANNEL.to_owned());
    candidates.push(UNLOADED_CHANNEL.to_owned());
    candidates
}

impl AuthorityPlan {
    pub(super) fn expected_image(&self) -> Rba1Image {
        Rba1Image {
            outer_act: self.expected_outer_act(),
            inner_bag_acts: self.expected_bag_acts_by_marker().into_values().collect(),
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum ChunkPartition {
    Whole,
    Bytewise,
    Cyclic {
        lengths: Vec<usize>,
    },
    Fractions {
        leading_empty: bool,
        selectors: Vec<Index>,
        trailing_empty: bool,
    },
}

impl ChunkPartition {
    pub(super) fn split<'bytes>(&self, bytes: &'bytes [u8]) -> Vec<&'bytes [u8]> {
        match self {
            Self::Whole => vec![bytes],
            Self::Bytewise => bytes.chunks(1).collect(),
            Self::Cyclic { lengths } => split_cyclically(bytes, lengths),
            Self::Fractions {
                leading_empty,
                selectors,
                trailing_empty,
            } => split_by_fractions(bytes, *leading_empty, selectors, *trailing_empty),
        }
    }
}

fn split_cyclically<'bytes>(bytes: &'bytes [u8], lengths: &[usize]) -> Vec<&'bytes [u8]> {
    let cycle_len = lengths.iter().sum::<usize>();
    if cycle_len == 0 {
        return vec![bytes];
    }
    let mut chunks = Vec::with_capacity((bytes.len() / cycle_len + 1) * lengths.len());
    let mut cyclic_lengths = lengths.iter().cycle();
    let mut start = 0usize;
    while start < bytes.len() {
        let length = *cyclic_lengths
            .next()
            .expect("a cycle over a non-empty length pattern never ends");
        let end = bytes.len().min(start + length);
        chunks.push(&bytes[start..end]);
        start = end;
    }
    chunks
}

fn split_by_fractions<'bytes>(
    bytes: &'bytes [u8],
    leading_empty: bool,
    selectors: &[Index],
    trailing_empty: bool,
) -> Vec<&'bytes [u8]> {
    let mut chunks = Vec::with_capacity(selectors.len() + 3);
    if leading_empty {
        chunks.push(&bytes[..0]);
    }
    let mut start = 0usize;
    for selector in selectors {
        let length = selector.index(bytes.len() - start + 1);
        chunks.push(&bytes[start..start + length]);
        start += length;
    }
    chunks.push(&bytes[start..]);
    if trailing_empty {
        chunks.push(&bytes[bytes.len()..]);
    }
    chunks
}

pub(super) fn arb_chunk_partition() -> impl Strategy<Value = ChunkPartition> {
    let chunk_length = prop_oneof![1 => Just(0usize), 4 => 1usize..=13];
    prop_oneof![
        1 => Just(ChunkPartition::Whole),
        1 => Just(ChunkPartition::Bytewise),
        3 => prop::collection::vec(chunk_length, 1..=6)
            .prop_map(|lengths| ChunkPartition::Cyclic { lengths }),
        3 => (any::<bool>(), prop::collection::vec(any::<Index>(), 0..=8), any::<bool>()).prop_map(
            |(leading_empty, selectors, trailing_empty)| ChunkPartition::Fractions {
                leading_empty,
                selectors,
                trailing_empty,
            }
        ),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ByteStep {
    Collect,
    Polynomial { multiplier: u64, increment: u64 },
    PositionWeighted { rotation: u32 },
    Histogram,
}

impl ByteStep {
    pub(super) fn initial_state(self, seed: u64) -> SinkState {
        match self {
            Self::Collect => SinkState::Collected(Vec::new()),
            Self::Polynomial {
                multiplier,
                increment,
            } => SinkState::Polynomial {
                multiplier,
                increment,
                word: seed,
            },
            Self::PositionWeighted { rotation } => SinkState::PositionWeighted {
                rotation,
                position: 0,
                accumulator: seed,
            },
            Self::Histogram => SinkState::Histogram(vec![0; 256]),
        }
    }

    pub(super) fn family(self) -> &'static str {
        match self {
            Self::Collect => "collect",
            Self::Polynomial { .. } => "polynomial",
            Self::PositionWeighted { .. } => "position-weighted",
            Self::Histogram => "histogram",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SinkState {
    Collected(Vec<u8>),
    Polynomial {
        multiplier: u64,
        increment: u64,
        word: u64,
    },
    PositionWeighted {
        rotation: u32,
        position: u64,
        accumulator: u64,
    },
    Histogram(Vec<u64>),
}

impl SinkState {
    pub(super) fn step(&mut self, byte: u8) {
        match self {
            Self::Collected(bytes) => bytes.push(byte),
            Self::Polynomial {
                multiplier,
                increment,
                word,
            } => {
                *word = word
                    .wrapping_mul(*multiplier)
                    .wrapping_add(u64::from(byte).wrapping_add(*increment));
            }
            Self::PositionWeighted {
                rotation,
                position,
                accumulator,
            } => {
                *accumulator = accumulator.rotate_left(*rotation) ^
                    (u64::from(byte) + 1).wrapping_mul(*position + 1);
                *position += 1;
            }
            Self::Histogram(counts) => counts[usize::from(byte)] += 1,
        }
    }

    pub(super) fn folded(mut self, bytes: &[u8]) -> Self {
        for &byte in bytes {
            self.step(byte);
        }
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the partial-write sink refused write {write}")]
pub(super) struct SinkRefusal {
    pub(super) write: usize,
}

#[derive(Debug)]
pub(super) struct PartialWriteSink {
    pub(super) state: SinkState,
    partition: ChunkPartition,
    refuse_at_write: Option<usize>,
    pub(super) write_calls: usize,
    pub(super) partial_writes: usize,
    pub(super) empty_partial_writes: usize,
    pub(super) accepted_bytes: usize,
    pub(super) refused_at: Option<usize>,
    pub(super) calls_after_refusal: usize,
}

impl CanonicalSink for PartialWriteSink {
    type Error = SinkRefusal;

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), Self::Error> {
        let write = self.write_calls;
        self.write_calls += 1;
        match (self.refused_at, self.refuse_at_write) {
            (Some(_), _) => {
                self.calls_after_refusal += 1;
                return Err(SinkRefusal { write });
            }
            (None, Some(refused)) if refused == write => {
                self.refused_at = Some(write);
                return Err(SinkRefusal { write });
            }
            (None, _) => {}
        }
        for piece in self.partition.split(bytes) {
            self.partial_writes += 1;
            self.empty_partial_writes += usize::from(piece.is_empty());
            for &byte in piece {
                self.state.step(byte);
            }
            self.accepted_bytes += piece.len();
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(super) struct SinkAndChunkPartition {
    pub(super) step: ByteStep,
    pub(super) seed: u64,
    pub(super) partition: ChunkPartition,
    pub(super) refuse_at_write: Option<usize>,
}

impl SinkAndChunkPartition {
    pub(super) fn sink(&self) -> PartialWriteSink {
        PartialWriteSink {
            state: self.step.initial_state(self.seed),
            partition: self.partition.clone(),
            refuse_at_write: self.refuse_at_write,
            write_calls: 0,
            partial_writes: 0,
            empty_partial_writes: 0,
            accepted_bytes: 0,
            refused_at: None,
            calls_after_refusal: 0,
        }
    }

    pub(super) fn contiguous_state(&self, bytes: &[u8]) -> SinkState {
        self.step.initial_state(self.seed).folded(bytes)
    }
}

fn arb_byte_step() -> impl Strategy<Value = ByteStep> {
    prop_oneof![
        Just(ByteStep::Collect),
        (any::<u64>(), any::<u64>()).prop_map(|(multiplier, increment)| ByteStep::Polynomial {
            multiplier: multiplier | 1,
            increment,
        }),
        (1u32..64).prop_map(|rotation| ByteStep::PositionWeighted { rotation }),
        Just(ByteStep::Histogram),
    ]
}

pub(super) fn arb_sink_and_chunk_partition() -> impl Strategy<Value = SinkAndChunkPartition> {
    (
        arb_byte_step(),
        any::<u64>(),
        arb_chunk_partition(),
        prop_oneof![3 => Just(None), 1 => (0usize..16).prop_map(Some)],
    )
        .prop_map(|(step, seed, partition, refuse_at_write)| SinkAndChunkPartition {
            step,
            seed,
            partition,
            refuse_at_write,
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum DeepShape {
    LongChannel,
    LongIdentity,
    Broom,
    Comb,
    Wide,
}

pub(super) const DEEP_SHAPES: [DeepShape; 5] = [
    DeepShape::LongChannel,
    DeepShape::LongIdentity,
    DeepShape::Broom,
    DeepShape::Comb,
    DeepShape::Wide,
];

pub(super) const DEEP_AUTHORITY_DEPTHS: [usize; 6] = [1, 64, 255, 256, 4096, 65_536];

pub(super) const DEEPEST_AUTHORITY_DEPTH: usize = 65_536;

const WIDE_DEPTH_CAP: usize = 4096;

const DEEP_ALPHABET: &[u8; 26] = b"abcdefghijklmnopqrstuvwxyz";

impl DeepShape {
    fn fan_out_range(self) -> (usize, usize) {
        match self {
            Self::LongChannel | Self::Comb => (1, 1),
            Self::LongIdentity => (1, 4),
            Self::Broom => (2, 8),
            Self::Wide => (8, 32),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct DeepAuthoritySpec {
    pub(super) shape: DeepShape,
    pub(super) depth: usize,
    pub(super) fan_out: usize,
}

impl DeepAuthoritySpec {
    pub(super) fn new(shape: DeepShape, depth: usize, fan_out: usize) -> Self {
        let (minimum_fan_out, maximum_fan_out) = shape.fan_out_range();
        let depth = match shape {
            DeepShape::Wide => depth.clamp(1, WIDE_DEPTH_CAP),
            DeepShape::LongChannel |
            DeepShape::LongIdentity |
            DeepShape::Broom |
            DeepShape::Comb => depth.max(1),
        };
        Self {
            shape,
            depth,
            fan_out: fan_out.clamp(minimum_fan_out, maximum_fan_out),
        }
    }

    pub(super) fn plan(&self) -> AuthorityPlan {
        let depth = self.depth;
        let channels = match self.shape {
            DeepShape::LongChannel => vec![
                ChannelPlan {
                    channel: deep_name(depth, None),
                    bag: BagPlan::Datums(vec![(0, false, 1), (1, true, 2)]),
                },
                ChannelPlan {
                    channel: "alpha".to_owned(),
                    bag: BagPlan::LoadedEmpty,
                },
            ],
            DeepShape::LongIdentity => {
                let mut identities = BTreeMap::new();
                for variant in 0..self.fan_out {
                    identities.insert(
                        deep_bytes(depth, Some((depth - 1, b'A' + variant as u8))),
                        1 + (variant % 3) as u64,
                    );
                }
                if depth >= 2 {
                    identities.insert(deep_bytes(depth / 2, None), 2);
                }
                vec![ChannelPlan {
                    channel: "alpha".to_owned(),
                    bag: BagPlan::RawIdentities {
                        structure: vec![1, 2],
                        identities,
                    },
                }]
            }
            DeepShape::Broom => (0..self.fan_out)
                .map(|variant| ChannelPlan {
                    channel: deep_name(depth, Some((depth - 1, b'A' + variant as u8))),
                    bag: match variant % 2 {
                        0 => BagPlan::LoadedEmpty,
                        _ => BagPlan::RawIdentities {
                            structure: vec![3],
                            identities: BTreeMap::from([(deep_bytes(depth, None), 1)]),
                        },
                    },
                })
                .collect(),
            DeepShape::Comb => {
                let mut channels = Vec::with_capacity(2 + usize::BITS as usize);
                channels.push(ChannelPlan {
                    channel: deep_name(depth, None),
                    bag: BagPlan::Datums(vec![(2, false, 3)]),
                });
                let mut branch = 0usize;
                while branch < depth {
                    channels.push(ChannelPlan {
                        channel: deep_name(depth, Some((branch, b'Z'))),
                        bag: BagPlan::LoadedEmpty,
                    });
                    branch = match branch {
                        0 => 1,
                        _ => branch * 2,
                    };
                }
                channels
            }
            DeepShape::Wide => (0..self.fan_out)
                .map(|variant| ChannelPlan {
                    channel: format!("wide-{variant:03}"),
                    bag: BagPlan::RawIdentities {
                        structure: vec![4],
                        identities: BTreeMap::from([(
                            [vec![variant as u8], deep_bytes(depth - 1, None)].concat(),
                            1,
                        )]),
                    },
                })
                .collect(),
        };
        AuthorityPlan { channels }
    }
}

fn deep_bytes(length: usize, replacement: Option<(usize, u8)>) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(length);
    bytes.extend((0..length).map(|position| DEEP_ALPHABET[position % DEEP_ALPHABET.len()]));
    if let Some((position, byte)) = replacement {
        bytes[position] = byte;
    }
    bytes
}

fn deep_name(length: usize, replacement: Option<(usize, u8)>) -> String {
    String::from_utf8(deep_bytes(length, replacement)).expect("deep channel names are ASCII")
}

pub(super) struct DeepAuthority {
    pub(super) spec: DeepAuthoritySpec,
    pub(super) plan: AuthorityPlan,
    pub(super) store: AuthorityStore,
}

impl DeepAuthority {
    pub(super) fn build(spec: DeepAuthoritySpec) -> Self {
        let plan = spec.plan();
        let store = plan.build_store();
        Self { spec, plan, store }
    }

    pub(super) fn longest_marker_len(&self) -> usize {
        self.plan
            .channels
            .iter()
            .map(|channel| channel.marker().len())
            .max()
            .unwrap_or(0)
    }
}

impl fmt::Debug for DeepAuthority {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DeepAuthority")
            .field("spec", &self.spec)
            .field("channels", &self.plan.channels.len())
            .field("longest_marker_len", &self.longest_marker_len())
            .finish_non_exhaustive()
    }
}

pub(super) fn arb_deep_authority_spec() -> impl Strategy<Value = DeepAuthoritySpec> {
    (
        prop::sample::select(DEEP_SHAPES.to_vec()),
        prop::sample::select(DEEP_AUTHORITY_DEPTHS.to_vec()),
    )
        .prop_flat_map(|(shape, depth)| {
            let (minimum_fan_out, maximum_fan_out) = shape.fan_out_range();
            (Just(shape), Just(depth), minimum_fan_out..=maximum_fan_out)
        })
        .prop_map(|(shape, depth, fan_out)| DeepAuthoritySpec::new(shape, depth, fan_out))
}

pub(super) fn arb_deep_authority() -> impl Strategy<Value = DeepAuthority> {
    arb_deep_authority_spec().prop_map(DeepAuthority::build)
}

pub(super) fn deep_authority_matrix() -> Vec<DeepAuthoritySpec> {
    let depths = [1, 256, DEEPEST_AUTHORITY_DEPTH];
    let mut matrix = Vec::with_capacity(DEEP_SHAPES.len() * depths.len());
    for shape in DEEP_SHAPES {
        for depth in depths {
            matrix.push(DeepAuthoritySpec::new(shape, depth, shape.fan_out_range().1));
        }
    }
    matrix
}
