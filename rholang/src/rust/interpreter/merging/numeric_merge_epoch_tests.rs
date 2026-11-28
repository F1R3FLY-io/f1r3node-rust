use std::sync::Arc;

use models::rhoapi::CostStack;
use models::rust::rholang::bincode_encoder;
use proptest::prelude::*;

use super::*;
use crate::rust::interpreter::accounting::authority::{cost_region, sig_to_cost_signature};
use crate::rust::interpreter::accounting::Sig;

fn epochs() -> [EventCodecEpoch; 3] {
    [
        EventCodecEpoch::Legacy,
        EventCodecEpoch::CostV1,
        EventCodecEpoch::CostV2,
    ]
}

fn authority(seed: u64) -> CostAuthority {
    let signature = sig_to_cost_signature(&Sig::Unit).unwrap();
    CostAuthority {
        regions: vec![cost_region(&signature, &seed.to_le_bytes(), 0).unwrap()],
    }
}

fn payload(value: i64, seed: u64, cost: bool) -> ListParWithRandom {
    ListParWithRandom {
        pars: vec![RhoNumber::create_par(value)],
        random_state: Blake2b512Random::create_from_bytes(&seed.to_le_bytes()).to_bytes(),
        cost_authority: cost.then(|| authority(seed)),
        cost_stack: None,
    }
}

fn datum(
    epoch: EventCodecEpoch,
    channel: &Par,
    value: i64,
    seed: u64,
    cost: bool,
) -> Datum<ListParWithRandom> {
    Datum::create_for_epoch(epoch, channel, payload(value, seed, cost), false).unwrap()
}

fn frame(epoch: EventCodecEpoch, datum: &Datum<ListParWithRandom>) -> Vec<u8> {
    let mut bytes = match epoch {
        EventCodecEpoch::Legacy => bincode_encoder::encode_legacy(datum.a.as_ref()),
        EventCodecEpoch::CostV1 => bincode_encoder::encode_cost_v1(datum.a.as_ref()),
        EventCodecEpoch::CostV2 => bincode_encoder::encode(datum.a.as_ref()),
    };
    bytes.extend(bincode::serialize(&(datum.persist, &datum.source)).unwrap());
    bytes
}

fn merged(
    epoch: EventCodecEpoch,
    channel: &Par,
    base: Vec<Datum<ListParWithRandom>>,
    changes: &ChannelChange<Vec<u8>>,
    diff: i64,
    kind: MergeType,
) -> Result<(Blake2b256Hash, Vec<u8>, Datum<ListParWithRandom>), HistoryError> {
    let channel_hash = stable_hash_provider::channel_hash_for_epoch(epoch, channel).unwrap();
    let action = RholangMergingLogic::calculate_number_channel_merge(
        epoch,
        &channel_hash,
        diff,
        kind,
        changes,
        |_| Ok(base.clone()),
    )?;
    match action {
        HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryProduce(action)) => {
            assert_eq!(action.data.len(), 1);
            let bytes = action.data.into_iter().next().unwrap();
            let decoded = serializers::decode_datum_for_epoch(epoch, &bytes).unwrap();
            Ok((action.hash, bytes, decoded))
        }
        other => panic!("unexpected numeric merge action: {other:?}"),
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn generated_numeric_epoch_scalar_and_leaf_bytes(
        value in any::<i64>(), seed in any::<u64>(), cost in any::<bool>(),
        persist in any::<bool>(), failed in any::<bool>(), deterministic in any::<bool>(),
        suffix in proptest::collection::vec(any::<u8>(), 0..12),
    ) {
        let channel = RhoNumber::create_par(value);
        for epoch in epochs() {
            if epoch == EventCodecEpoch::Legacy && cost {
                let stored = datum(EventCodecEpoch::CostV2, &channel, value, seed, true);
                prop_assert!(serializers::encode_datum_for_epoch(epoch, &stored).is_err());
                prop_assert!(serializers::encode_datums_for_epoch(epoch, &[stored]).is_err());
                continue;
            }
            let mut stored = Datum::create_for_epoch(epoch, &channel, payload(value, seed, cost), persist).unwrap();
            stored.source.failed = failed;
            stored.source.is_deterministic = deterministic;
            stored.source.output_value = vec![seed.to_le_bytes().to_vec()];
            let expected = frame(epoch, &stored);
            let actual = serializers::encode_datum_for_epoch(epoch, &stored).unwrap();
            prop_assert_eq!(&actual, &expected);
            let second = datum(epoch, &channel, value.wrapping_add(1), seed.wrapping_add(1), cost);
            let mut expected_rows = vec![expected.clone(), frame(epoch, &second), expected];
            expected_rows.sort();
            let leaf = serializers::encode_datums_for_epoch(epoch, &[stored.clone(), second, stored.clone()]).unwrap();
            let rows: Vec<Vec<u8>> = bincode::deserialize(&leaf).unwrap();
            prop_assert_eq!(rows, expected_rows);
            let mut suffixed = actual;
            suffixed.extend(&suffix);
            let decoded: Datum<ListParWithRandom> = serializers::decode_datum_for_epoch(epoch, &suffixed).unwrap();
            prop_assert_eq!(bincode_encoder::encode(decoded.a.as_ref()), bincode_encoder::encode(stored.a.as_ref()));
            prop_assert_eq!(decoded.persist, stored.persist);
            prop_assert_eq!(bincode::serialize(&decoded.source).unwrap(), bincode::serialize(&stored.source).unwrap());
        }
    }

    #[test]
    fn generated_numeric_epoch_output_matches_actual_event_constructor(
        base in 0i64..1_000_000, diff in 0i64..1_000_000, seed in any::<u64>(),
        cost in any::<bool>(), bitmask in any::<bool>(), duplicate in any::<bool>(),
    ) {
        let channel = RhoNumber::create_par(seed as i64);
        for epoch in epochs() {
            let has_cost = cost && epoch != EventCodecEpoch::Legacy;
            let initial = datum(epoch, &channel, base, seed.wrapping_add(1), false);
            let output = datum(epoch, &channel, base + diff, seed, has_cost);
            let mut added = vec![frame(epoch, &output)];
            if duplicate { added.push(added[0].clone()); }
            let changes = ChannelChange { added, removed: vec![frame(epoch, &initial)] };
            let kind = if bitmask { MergeType::BitmaskOr } else { MergeType::IntegerAdd };
            let expected_value = if bitmask { base | diff } else { base + diff };
            let (hash, bytes, result) = merged(epoch, &channel, vec![initial], &changes, diff, kind).unwrap();
            let expected = datum(epoch, &channel, expected_value, seed, has_cost);
            prop_assert_eq!(hash, expected.source.channel_hash.clone());
            prop_assert_eq!(bytes, frame(epoch, &expected));
            prop_assert_eq!(bincode::serialize(&result.source).unwrap(), bincode::serialize(&expected.source).unwrap());
            prop_assert_eq!(&result.a.random_state, &output.a.random_state);
            prop_assert_eq!(&result.a.cost_authority, &output.a.cost_authority);
            prop_assert!(result.a.cost_stack.is_none());
        }
    }

    #[test]
    fn generated_numeric_epoch_retained_base_uses_exact_bytes(
        value in 0i64..1_000_000, seed in any::<u64>(), remove in any::<bool>(), extra_removal in any::<bool>(),
    ) {
        let channel = RhoNumber::create_par(seed as i64);
        for epoch in [EventCodecEpoch::CostV1, EventCodecEpoch::CostV2] {
            let initial = datum(epoch, &channel, value, seed, true);
            let output = datum(epoch, &channel, value, seed.wrapping_add(1), false);
            let mut removed = if remove { vec![frame(epoch, &initial)] } else { vec![] };
            if remove && extra_removal { removed.push(removed[0].clone()); }
            let changes = ChannelChange { added: vec![frame(epoch, &output)], removed };
            let (_, _, result) = merged(epoch, &channel, vec![initial.clone()], &changes, 0, MergeType::IntegerAdd).unwrap();
            let expected_authority = if remove { None } else { initial.a.cost_authority.clone() };
            prop_assert_eq!(&result.a.cost_authority, &expected_authority);
            prop_assert_eq!(&result.a.random_state, &output.a.random_state);
        }
    }

    #[test]
    fn generated_numeric_epoch_random_order_and_duplicates(
        value in 0i64..1_000_000, seed in any::<u64>(), reverse in any::<bool>(), duplicate in any::<bool>(),
    ) {
        let channel = RhoNumber::create_par(seed as i64);
        for epoch in epochs() {
            let left = datum(epoch, &channel, value, seed, false);
            let right = datum(epoch, &channel, value, seed.wrapping_add(1), false);
            let mut added = vec![frame(epoch, &left), frame(epoch, &right)];
            if duplicate { added.push(added[0].clone()); }
            if reverse { added.reverse(); }
            let changes = ChannelChange { added, removed: vec![] };
            let (_, _, result) = merged(epoch, &channel, vec![], &changes, value, MergeType::IntegerAdd).unwrap();
            let mut states = vec![left.a.random_state.clone(), right.a.random_state.clone()];
            states.sort();
            let expected = Blake2b512Random::merge(states.iter().map(|s| Blake2b512Random::from_bytes(s)).collect()).to_bytes();
            prop_assert_eq!(&result.a.random_state, &expected);
        }
    }

    #[test]
    fn generated_numeric_epoch_overfill_and_decode_refusal(
        value in any::<i64>(), seed in any::<u64>(), count in 0usize..4, remove in any::<bool>(),
        short in proptest::collection::vec(any::<u8>(), 0..8),
    ) {
        let channel = RhoNumber::create_par(seed as i64);
        for epoch in epochs() {
            let initial = datum(epoch, &channel, value, seed, false);
            let encoded = frame(epoch, &initial);
            let added = (0..count).map(|i| frame(epoch, &datum(epoch, &channel, value, seed.wrapping_add(i as u64 + 1), false))).collect();
            let changes = ChannelChange { added, removed: if remove { vec![encoded.clone()] } else { vec![] } };
            let result = RholangMergingLogic::check_single_value_cell_not_overfilled(epoch, &initial.source.channel_hash, &[initial.clone()], &[encoded.clone()], &changes);
            prop_assert_eq!(result.is_err(), usize::from(!remove) + count > 1 && count != 0);
            prop_assert!(RholangMergingLogic::encoded_datum_is_number(epoch, &encoded));
            prop_assert!(!RholangMergingLogic::encoded_datum_is_number(epoch, &short));
            prop_assert!(RholangMergingLogic::decode_rnd(epoch, &short).is_err());
            let malformed = ChannelChange { added: vec![encoded, short.clone()], removed: vec![] };
            prop_assert!(merged(epoch, &channel, vec![], &malformed, 0, MergeType::IntegerAdd).is_err());
        }
    }

    #[test]
    fn generated_numeric_epoch_cost_layout_refusals(value in any::<i64>(), seed in any::<u64>()) {
        let channel = RhoNumber::create_par(seed as i64);
        let mut stored = datum(EventCodecEpoch::CostV2, &channel, value, seed, true);
        Arc::make_mut(&mut stored.a).cost_stack = Some(CostStack {
            cells: vec![],
            parallel_tail: vec![CostStack::default(), CostStack::default()],
        });
        stored.source = Produce::create_for_epoch(EventCodecEpoch::CostV2, &channel, stored.a.as_ref(), false).unwrap();
        prop_assert!(serializers::encode_datum_for_epoch(EventCodecEpoch::Legacy, &stored).is_err());
        prop_assert!(serializers::encode_datum_for_epoch(EventCodecEpoch::CostV1, &stored).is_err());
        let encoded = serializers::encode_datum_for_epoch(EventCodecEpoch::CostV2, &stored).unwrap();
        let decoded: Datum<ListParWithRandom> = serializers::decode_datum_for_epoch(EventCodecEpoch::CostV2, &encoded).unwrap();
        prop_assert_eq!(decoded.a.cost_stack.as_ref().unwrap().parallel_tail.len(), 2);
        let changes = ChannelChange { added: vec![encoded], removed: vec![] };
        prop_assert!(merged(EventCodecEpoch::CostV2, &channel, vec![], &changes, 0, MergeType::IntegerAdd).is_err());
    }
}
