// See models/src/main/scala/coop/rchain/models/BlockMetadata.scala

use std::cmp::Ordering;
use std::collections::BTreeMap;

use prost::bytes::Bytes;
use prost::Message;
use shared::rust::token_amount::TokenAmount;

use super::casper::protocol::casper_message::{BlockMessage, Bond, F1r3flyState, Justification};
use super::identifier::ValidatorId;
use crate::casper::BlockMetadataInternal;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct BlockMetadata {
    #[serde(with = "shared::rust::serde_bytes")]
    pub block_hash: Bytes,
    #[serde(with = "shared::rust::serde_vec_bytes")]
    pub parents: Vec<Bytes>,
    #[serde(with = "crate::rust::identifier::serde_validator_id")]
    pub sender: ValidatorId,
    pub justifications: Vec<Justification>,
    #[serde(with = "crate::rust::identifier::serde_validator_weight_map")]
    pub weight_map: BTreeMap<ValidatorId, TokenAmount>,
    pub block_number: i64,
    pub sequence_number: i32,
    /// The sender's other block at `sequence_number`, set when this block is
    /// held as an equivocation. The only kind of block stored invalid.
    #[serde(with = "shared::rust::serde_option_bytes", default)]
    pub equivocates: Option<Bytes>,
    pub directly_finalized: bool,
    pub finalized: bool,
    pub fault_tolerance_value: f32,
    /// The block's recorded state parent (`BlockProto.body.mergeBase`),
    /// copied verbatim at insert. Empty means the base is header-derivable:
    /// a single-parent block's base is its sole parent; genesis has none.
    /// Derivation from `parents` is the reader's job, never done here.
    #[serde(with = "shared::rust::serde_bytes", default)]
    pub merge_base: Bytes,
}

impl PartialEq for BlockMetadata {
    fn eq(&self, other: &Self) -> bool {
        self.block_hash == other.block_hash
            && self.parents == other.parents
            && self.sender == other.sender
            && self.justifications == other.justifications
            && self.weight_map == other.weight_map
            && self.block_number == other.block_number
            && self.sequence_number == other.sequence_number
            && self.equivocates == other.equivocates
            && self.directly_finalized == other.directly_finalized
            && self.finalized == other.finalized
            && self.merge_base == other.merge_base
    }
}

impl Eq for BlockMetadata {}

impl std::hash::Hash for BlockMetadata {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.block_hash.hash(state);
        self.parents.hash(state);
        self.sender.hash(state);
        self.justifications.hash(state);
        self.weight_map.iter().for_each(|(k, v)| {
            k.hash(state);
            v.hash(state);
        });
        self.block_number.hash(state);
        self.sequence_number.hash(state);
        self.equivocates.hash(state);
        self.directly_finalized.hash(state);
        self.finalized.hash(state);
        self.merge_base.hash(state);
    }
}

impl BlockMetadata {
    pub fn from_proto(proto: BlockMetadataInternal) -> Result<Self, String> {
        Ok(BlockMetadata {
            block_hash: proto.block_hash,
            parents: proto.parents,
            sender: proto.sender.into(),
            justifications: proto
                .justifications
                .into_iter()
                .map(|j| Justification::from_proto(j))
                .collect(),
            weight_map: proto
                .bonds
                .into_iter()
                .map(|b| {
                    let bond = Bond::from_proto(b)?;
                    Ok((bond.validator, bond.stake))
                })
                .collect::<Result<_, String>>()?,
            block_number: proto.block_num,
            sequence_number: proto.seq_num,
            equivocates: (!proto.equivocates.is_empty()).then_some(proto.equivocates),
            directly_finalized: proto.directly_finalized,
            finalized: proto.finalized,
            fault_tolerance_value: proto.fault_tolerance_value,
            merge_base: proto.merge_base,
        })
    }

    pub fn to_proto(&self) -> BlockMetadataInternal {
        BlockMetadataInternal {
            block_hash: self.block_hash.clone(),
            parents: self.parents.clone(),
            sender: self.sender.clone().into(),
            justifications: self.justifications.iter().map(|j| j.to_proto()).collect(),
            bonds: self
                .weight_map
                .iter()
                .map(|(v, s)| {
                    Bond {
                        validator: v.clone(),
                        stake: s.clone(),
                    }
                    .to_proto()
                })
                .collect(),
            block_num: self.block_number,
            seq_num: self.sequence_number,
            equivocates: self.equivocates.clone().unwrap_or_default(),
            directly_finalized: self.directly_finalized,
            finalized: self.finalized,
            fault_tolerance_value: self.fault_tolerance_value,
            merge_base: self.merge_base.clone(),
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> { self.to_proto().encode_to_vec() }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        let proto = BlockMetadataInternal::decode(bytes).map_err(|error| error.to_string())?;
        Self::from_proto(proto)
    }

    fn bytes_ordering(left: &Bytes, right: &Bytes) -> Ordering { left.iter().cmp(right.iter()) }

    pub fn ordering_by_num(left: &BlockMetadata, right: &BlockMetadata) -> Ordering {
        match left.block_number.cmp(&right.block_number) {
            Ordering::Equal => Self::bytes_ordering(&left.block_hash, &right.block_hash),
            other => other,
        }
    }

    fn weight_map(state: &F1r3flyState) -> BTreeMap<ValidatorId, TokenAmount> {
        state
            .bonds
            .iter()
            .map(|b| (b.validator.clone(), b.stake.clone()))
            .collect()
    }

    pub fn is_invalid(&self) -> bool { self.equivocates.is_some() }

    pub fn from_block(
        b: &BlockMessage,
        equivocates: Option<Bytes>,
        directly_finalized: Option<bool>,
        finalized: Option<bool>,
    ) -> Self {
        let directly_finalized = directly_finalized.unwrap_or(false);
        let finalized = finalized.unwrap_or(false);
        Self {
            block_hash: b.block_hash.clone(),
            parents: b.header.parents_hash_list.clone(),
            sender: b.sender.clone(),
            justifications: b.justifications.clone(),
            weight_map: Self::weight_map(&b.body.state),
            block_number: b.body.state.block_number,
            sequence_number: b.seq_num,
            equivocates,
            // this value is not used anywhere down the call pipeline, so its safe to set it to false
            directly_finalized,
            finalized,
            fault_tolerance_value: 0.0,
            merge_base: b.body.merge_base.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::hash::{DefaultHasher, Hash, Hasher};

    use super::*;
    use crate::rust::block_implicits::get_random_block_default;

    fn sample() -> BlockMetadata {
        BlockMetadata {
            block_hash: Bytes::from_static(b"hash-a"),
            parents: vec![
                Bytes::from_static(b"parent-1"),
                Bytes::from_static(b"parent-2"),
            ],
            sender: Bytes::from_static(b"sender").into(),
            justifications: vec![Justification {
                validator: Bytes::from_static(b"validator").into(),
                latest_block_hash: Bytes::from_static(b"latest"),
            }],
            weight_map: BTreeMap::from([
                (Bytes::from_static(b"v1"), 10.into()),
                (Bytes::from_static(b"v2"), 20.into()),
            ])
            .into_iter()
            .map(|(k, v)| (k.into(), v))
            .collect(),
            block_number: 7,
            sequence_number: 3,
            equivocates: Some(Bytes::from_static(b"sibling")),
            directly_finalized: true,
            finalized: true,
            fault_tolerance_value: 0.5,
            merge_base: Bytes::from_static(b"base"),
        }
    }

    #[test]
    fn the_stored_form_is_pinned() {
        let stored = bincode::serialize(&sample()).unwrap();
        assert_eq!(hex::encode(&stored), "0600000000000000686173682d6102000000000000000800000000000000706172656e742d310800000000000000706172656e742d32060000000000000073656e6465720100000000000000090000000000000076616c696461746f7206000000000000006c61746573740200000000000000020000000000000076310200000000000000313002000000000000007632020000000000000032300700000000000000030000000107000000000000007369626c696e6701010000003f040000000000000062617365");
        let back: BlockMetadata = bincode::deserialize(&stored).unwrap();
        assert_eq!(back, sample());
        assert_eq!(back.weight_map, sample().weight_map);
        assert_eq!(back.justifications, sample().justifications);
    }

    #[test]
    fn the_stored_form_of_a_justification_is_pinned() {
        let stored = bincode::serialize(&sample().justifications[0]).unwrap();
        assert_eq!(
            hex::encode(&stored),
            "090000000000000076616c696461746f7206000000000000006c6174657374"
        );
    }

    #[test]
    fn the_wire_form_is_pinned() {
        use prost::Message;
        assert_eq!(hex::encode(sample().to_proto().encode_to_vec()), "0a06686173682d611208706172656e742d311208706172656e742d321a0673656e64657222130a0976616c696461746f7212066c61746573742a260a0276311a20000000000000000000000000000000000000000000000000000000000000000a2a260a0276321a20000000000000000000000000000000000000000000000000000000000000001430073803480150015d0000003f6204626173656a077369626c696e67");
    }

    fn hash_of(m: &BlockMetadata) -> u64 {
        let mut hasher = DefaultHasher::new();
        m.hash(&mut hasher);
        hasher.finish()
    }

    #[test]
    fn bigint_metadata_round_trip_and_invalid_wire_errors() {
        let mut metadata = sample();
        metadata
            .weight_map
            .insert(Bytes::from_static(b"huge").into(), TokenAmount::max());
        assert_eq!(
            BlockMetadata::from_bytes(&metadata.to_bytes()).unwrap(),
            metadata
        );
        let mut wire = metadata.to_proto();
        wire.bonds[0].stake = Bytes::new();
        assert!(BlockMetadata::from_proto(wire).is_err());
        assert!(BlockMetadata::from_bytes(&[255]).is_err());
    }

    #[test]
    fn proto_round_trip_preserves_every_field() {
        let metadata = sample();
        let round_tripped = BlockMetadata::from_proto(metadata.to_proto()).unwrap();
        assert_eq!(round_tripped, metadata);
        assert_eq!(
            round_tripped.fault_tolerance_value,
            metadata.fault_tolerance_value
        );
    }

    #[test]
    fn bytes_round_trip_preserves_every_field() {
        let metadata = sample();
        let round_tripped = BlockMetadata::from_bytes(&metadata.to_bytes()).unwrap();
        assert_eq!(round_tripped, metadata);
        assert_eq!(
            round_tripped.fault_tolerance_value,
            metadata.fault_tolerance_value
        );
    }

    #[test]
    fn to_proto_maps_weight_map_to_bonds() {
        let proto = sample().to_proto();
        let validators: Vec<&[u8]> = proto.bonds.iter().map(|b| b.validator.as_ref()).collect();
        let stakes: Vec<TokenAmount> = proto
            .bonds
            .iter()
            .map(|b| TokenAmount::from_wire(&b.stake).unwrap())
            .collect();
        assert_eq!(validators, vec![b"v1".as_ref(), b"v2".as_ref()]);
        assert_eq!(stakes, vec![10.into(), 20.into()]);
    }

    #[test]
    fn ordering_by_num_orders_by_block_number_first() {
        let mut low = sample();
        low.block_number = 1;
        let mut high = sample();
        high.block_number = 2;
        assert_eq!(BlockMetadata::ordering_by_num(&low, &high), Ordering::Less);
        assert_eq!(
            BlockMetadata::ordering_by_num(&high, &low),
            Ordering::Greater
        );
    }

    #[test]
    fn ordering_by_num_breaks_ties_by_block_hash() {
        let mut a = sample();
        a.block_hash = Bytes::from_static(b"aaa");
        let mut b = sample();
        b.block_hash = Bytes::from_static(b"bbb");
        assert_eq!(BlockMetadata::ordering_by_num(&a, &b), Ordering::Less);
        assert_eq!(BlockMetadata::ordering_by_num(&a, &a), Ordering::Equal);
    }

    #[test]
    fn from_block_copies_block_fields_and_defaults_flags() {
        let block = get_random_block_default();
        let sibling = Bytes::from_static(b"sibling");
        let metadata = BlockMetadata::from_block(&block, Some(sibling.clone()), None, None);

        assert_eq!(metadata.block_hash, block.block_hash);
        assert_eq!(metadata.parents, block.header.parents_hash_list);
        assert_eq!(metadata.sender, block.sender);
        assert_eq!(metadata.justifications, block.justifications);
        assert_eq!(metadata.block_number, block.body.state.block_number);
        assert_eq!(metadata.sequence_number, block.seq_num);
        assert_eq!(metadata.merge_base, block.body.merge_base);
        assert_eq!(metadata.equivocates, Some(sibling));
        assert!(metadata.is_invalid());
        assert!(!metadata.directly_finalized);
        assert!(!metadata.finalized);
        assert_eq!(metadata.fault_tolerance_value, 0.0);

        for bond in &block.body.state.bonds {
            assert_eq!(metadata.weight_map.get(&bond.validator), Some(&bond.stake));
        }
        assert_eq!(metadata.weight_map.len(), block.body.state.bonds.len());
    }

    #[test]
    fn from_block_honors_explicit_finalization_flags() {
        let block = get_random_block_default();
        let metadata = BlockMetadata::from_block(&block, None, Some(true), Some(true));
        assert!(!metadata.is_invalid());
        assert!(metadata.directly_finalized);
        assert!(metadata.finalized);
    }

    #[test]
    fn equality_and_hash_ignore_fault_tolerance_value() {
        let a = sample();
        let mut b = sample();
        b.fault_tolerance_value = -1.0;
        assert_eq!(a, b);
        assert_eq!(hash_of(&a), hash_of(&b));
    }

    #[test]
    fn equality_distinguishes_block_hash() {
        let a = sample();
        let mut b = sample();
        b.block_hash = Bytes::from_static(b"other");
        assert_ne!(a, b);
        assert_ne!(hash_of(&a), hash_of(&b));
    }
}
