use proptest::prelude::*;
use serde::Serialize;

use super::*;

#[derive(Serialize)]
struct Probe {
    value: u8,
    failure: u8,
}

impl StableHashSerialize for Probe {
    fn stable_hash_contains_cost(&self) -> Result<bool, RSpaceError> {
        match self.failure {
            1 => Err(RSpaceError::HistoryError(HistoryError::DecodeError("route-key".into()))),
            2 => Err(RSpaceError::InterpreterError("route-key".into())),
            _ => Ok(false),
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn generated_join_routing_preserves_error_and_first_match(
        value in any::<u8>(),
        prefix in 0usize..6,
        failure in 1u8..3,
    ) {
        for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1, EventCodecEpoch::CostV2] {
            let expected = channel_hashes_for_epoch(epoch, &[Probe { value, failure: 0 }]).unwrap();
            let make_prefix = || (0..prefix).map(|i| (
                vec![i as u8], vec![Probe { value: value.wrapping_add(1), failure: 0 }],
            )).collect::<Vec<_>>();
            let mut rows = make_prefix();
            rows.push((vec![9], vec![Probe { value, failure }]));
            rows.push((vec![10], vec![Probe { value, failure: 0 }]));
            let error = StateChange::select_join_row(epoch, &expected, rows).unwrap_err();
            let wanted = if failure == 1 {
                HistoryError::DecodeError("route-key".into())
            } else {
                HistoryError::MergeError("Interpreter Error: route-key".into())
            };
            prop_assert_eq!(error, wanted);
            let mut rows = make_prefix();
            rows.push((vec![10], vec![Probe { value, failure: 0 }]));
            rows.push((vec![9], vec![Probe { value, failure }]));
            prop_assert_eq!(StateChange::select_join_row(epoch, &expected, rows).unwrap(), Some(vec![10]));
        }
    }

    #[test]
    fn generated_join_decode_retains_order_and_exact_associations(
        rows in prop::collection::vec(prop::collection::vec("[a-z]{0,8}", 0..5), 0..8),
        suffix in prop::collection::vec(any::<u8>(), 0..9),
    ) {
        for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1, EventCodecEpoch::CostV2] {
            let raw = rows.iter().map(|row| {
                let mut encoded = bincode::serialize(row).unwrap();
                encoded.extend_from_slice(&suffix);
                encoded
            }).collect::<Vec<_>>();
            let decoded = StateChange::decode_join_rows::<String>(epoch, raw.clone()).unwrap();
            let expected = raw.into_iter().zip(rows.iter().cloned()).collect::<Vec<_>>();
            prop_assert_eq!(decoded, expected);
        }
    }
}
