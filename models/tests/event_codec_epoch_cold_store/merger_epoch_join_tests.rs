use std::sync::Arc;

use models::rhoapi::{CostStack, Par};
use models::rust::rholang::bincode_encoder;
use proptest::prelude::*;
use rspace_plus_plus::rspace::errors::HistoryError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::{
    EventCodecEpoch, channel_hashes_for_epoch, hash_from_hashes,
};
use rspace_plus_plus::rspace::history::history_reader::HistoryReader;
use rspace_plus_plus::rspace::history::history_repository::{
    HistoryRepository, HistoryRepositoryInstances,
};
use rspace_plus_plus::rspace::hot_store_trie_action::{
    HotStoreTrieAction, TrieInsertAction, TrieInsertBinaryConsume, TrieInsertBinaryJoins,
};
use rspace_plus_plus::rspace::internal::WaitingContinuation;
use rspace_plus_plus::rspace::merger::event_log_index::EventLogIndex;
use rspace_plus_plus::rspace::merger::merging_logic::NumberChannelsDiff;
use rspace_plus_plus::rspace::merger::state_change::StateChange;
use rspace_plus_plus::rspace::merger::state_change_merger;
use rspace_plus_plus::rspace::serializers::serializers::{
    encode_continuations_for_epoch, encode_joins_for_epoch,
};
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use rspace_plus_plus::rspace::trace::event::Consume;

fn repository() -> Box<dyn HistoryRepository<Par, String, String, String> + Send + Sync> {
    HistoryRepositoryInstances::lmdb_repository(
        Arc::new(InMemoryKeyValueStore::new()),
        Arc::new(InMemoryKeyValueStore::new()),
        Arc::new(InMemoryKeyValueStore::new()),
    )
    .unwrap()
}

fn channels(epoch: EventCodecEpoch, value: i64, width: usize, cost: bool) -> Vec<Par> {
    (0..width)
        .map(|index| {
            let mut channel = Par::default().with_exprs(vec![models::rhoapi::Expr {
                expr_instance: Some(models::rhoapi::expr::ExprInstance::GInt(
                    value + index as i64,
                )),
            }]);
            if epoch != EventCodecEpoch::Legacy && cost {
                channel.cost_stacks.push(CostStack::default());
            }
            channel
        })
        .collect()
}

fn row(epoch: EventCodecEpoch, values: &[Par], suffix: &[u8]) -> Vec<u8> {
    let encoded = encode_joins_for_epoch(epoch, &vec![values.to_vec()]).unwrap();
    let mut rows: Vec<Vec<u8>> = bincode::deserialize(&encoded).unwrap();
    let mut raw = rows.remove(0);
    raw.extend_from_slice(suffix);
    raw
}

fn event_index(epoch: EventCodecEpoch, values: &[Par]) -> EventLogIndex {
    let mut index = EventLogIndex::empty();
    let patterns = vec!["pattern".to_owned(); values.len()];
    index.consumes_linear_and_peeks.0.insert(
        Consume::create_for_epoch(epoch, values, &patterns, &"body".to_owned(), false).unwrap(),
    );
    index
}

fn join_action(
    hash: &Blake2b256Hash,
    rows: Vec<Vec<u8>>,
) -> HotStoreTrieAction<Par, String, String, String> {
    HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryJoins(
        TrieInsertBinaryJoins {
            hash: hash.clone(),
            joins: rows,
        },
    ))
}

fn change(
    epoch: EventCodecEpoch,
    values: &[Par],
    pre: Vec<Vec<u8>>,
    post: Vec<Vec<u8>>,
) -> Result<StateChange, HistoryError> {
    let repo = repository();
    let keys = channel_hashes_for_epoch(epoch, values).unwrap();
    let before = repo.do_checkpoint(vec![join_action(&keys[0], pre)]);
    let after = before.do_checkpoint(vec![join_action(&keys[0], post)]);
    StateChange::new(
        after.get_history_reader_struct(&before.root()).unwrap(),
        after.get_history_reader_struct(&after.root()).unwrap(),
        &event_index(epoch, values),
        epoch,
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn generated_merger_epoch_join_rows_retain_first_exact_bytes(
        value in -1000i64..1000,
        width in 1usize..5,
        cost in any::<bool>(),
        suffix in prop::collection::vec(any::<u8>(), 0..9),
        pre_match in any::<bool>(),
        duplicate in any::<bool>(),
    ) {
        for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1, EventCodecEpoch::CostV2] {
            let mut values = channels(epoch, value, width, cost);
            if duplicate { values.push(values[0].clone()); }
            let different = channels(epoch, value + 10000, width, cost);
            let mut reversed = values.clone();
            reversed.reverse();
            let first = row(epoch, &reversed, &suffix);
            let second = row(epoch, &values, &[0xa7, 0x49]);
            let mut pre = vec![row(epoch, &different, &[])];
            if pre_match { pre.extend([first.clone(), second.clone()]); }
            pre.sort();
            let mut post = vec![first.clone(), second.clone()];
            post.sort();
            let expected = if pre_match { first.min(second) } else { post[0].clone() };
            let result = change(epoch, &values, pre, post).unwrap();
            let keys = channel_hashes_for_epoch(epoch, &values).unwrap();
            prop_assert_eq!(result.consume_channels_to_join_serialized_map.get(&keys), Some(&expected));
            prop_assert!(result.datums_changes.is_empty());
            prop_assert!(result.cont_changes.is_empty());
        }
    }

    #[test]
    fn generated_merger_epoch_join_rows_eager_decode_refuses_late_rows(
        value in -1000i64..1000,
        width in 1usize..5,
        malformed_post in any::<bool>(),
        cost in any::<bool>(),
    ) {
        for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1, EventCodecEpoch::CostV2] {
            let values = channels(epoch, value, width, cost);
            let good = row(epoch, &values, &[7, 8]);
            let bad = vec![255];
            let expected = rspace_plus_plus::rspace::serializers::cold_store_decode::cold_decode_vec_prefix_for_epoch::<Par>(epoch, &bad).unwrap_err().to_string();
            let (pre, post) = if malformed_post {
                (vec![good.clone()], vec![good, bad])
            } else {
                (vec![good, bad], Vec::new())
            };
            let result = change(epoch, &values, pre, post);
            prop_assert_eq!(result.unwrap_err(), HistoryError::DecodeError(expected));
        }
    }

    #[test]
    fn generated_merger_epoch_join_rows_no_match_preserves_noop(
        value in -1000i64..1000,
        width in 1usize..5,
        count in 0usize..6,
        cost in any::<bool>(),
    ) {
        for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1, EventCodecEpoch::CostV2] {
            let values = channels(epoch, value, width, cost);
            let different = channels(epoch, value + 10000, width, cost);
            let rows = (0..count).map(|index| row(epoch, &different, &[index as u8])).collect::<Vec<_>>();
            let result = change(epoch, &values, rows.clone(), rows).unwrap();
            prop_assert!(result.consume_channels_to_join_serialized_map.is_empty());
            prop_assert!(result.cont_changes.is_empty());
            prop_assert!(result.datums_changes.is_empty());
        }
    }

    #[test]
    fn generated_merger_epoch_join_rows_survive_binary_merge(
        value in -1000i64..1000,
        width in 1usize..5,
        suffix in prop::collection::vec(any::<u8>(), 0..9),
        cost in any::<bool>(),
    ) {
        for epoch in [EventCodecEpoch::Legacy, EventCodecEpoch::CostV1, EventCodecEpoch::CostV2] {
            let values = channels(epoch, value, width, cost);
            let keys = channel_hashes_for_epoch(epoch, &values).unwrap();
            let raw = row(epoch, &values, &suffix);
            let repo = repository();
            let base_root = repo.root();
            let waiting = WaitingContinuation::create_for_epoch(
                epoch, &values, &vec!["pattern".to_owned(); width], &"body".to_owned(), false, Default::default(),
            ).unwrap();
            let mut encoded: Vec<Vec<u8>> = bincode::deserialize(&encode_continuations_for_epoch(epoch, &[waiting]).unwrap()).unwrap();
            let continuation = encoded.remove(0);
            let mut actions = keys.iter().map(|key| join_action(key, vec![raw.clone()])).collect::<Vec<_>>();
            actions.push(HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryConsume(
                TrieInsertBinaryConsume { hash: hash_from_hashes(&keys), continuations: vec![continuation.clone()] },
            )));
            let post = repo.do_checkpoint(actions);
            let result = StateChange::new(
                post.get_history_reader_struct(&base_root).unwrap(),
                post.get_history_reader_struct(&post.root()).unwrap(),
                &event_index(epoch, &values),
                epoch,
            ).unwrap();
            prop_assert_eq!(result.cont_changes.get(&keys).unwrap().added.as_slice(), &[continuation]);
            prop_assert_eq!(result.consume_channels_to_join_serialized_map.get(&keys), Some(&raw));
            let base_reader = post.get_history_reader(&base_root).unwrap();
            let actions = state_change_merger::compute_trie_actions(
                &result, &base_reader, &NumberChannelsDiff::default(), |_, _, _| Ok(None),
            ).unwrap();
            let merged = repo.do_checkpoint(actions);
            let reader = merged.get_history_reader_struct(&merged.root()).unwrap();
            for key in &keys {
                prop_assert_eq!(reader.get_joins_proj_binary(key).unwrap(), vec![raw.clone()]);
            }
            prop_assert_eq!(merged.root(), post.root());
        }
    }

    #[test]
    fn generated_merger_epoch_join_rows_use_authenticated_codec(
        value in -1000i64..1000,
        suffix in prop::collection::vec(any::<u8>(), 0..9),
    ) {
        let values = channels(EventCodecEpoch::Legacy, value, 1, false);
        let legacy = row(EventCodecEpoch::Legacy, &values, &[]);
        prop_assert!(change(EventCodecEpoch::Legacy, &values, vec![legacy.clone()], Vec::new()).is_ok());
        prop_assert!(matches!(change(EventCodecEpoch::CostV2, &values, vec![legacy], Vec::new()), Err(HistoryError::DecodeError(_))), "wrong authenticated codec must refuse truncated current layout");
        let mut v1_cost = values[0].clone();
        v1_cost.cost_stacks.push(CostStack::default());
        let raw = row(EventCodecEpoch::CostV1, &[v1_cost], &suffix);
        let result = change(EventCodecEpoch::Legacy, &values, vec![raw.clone()], Vec::new()).unwrap();
        let keys = channel_hashes_for_epoch(EventCodecEpoch::Legacy, &values).unwrap();
        prop_assert_eq!(result.consume_channels_to_join_serialized_map.get(&keys), Some(&raw));
        let legacy_value = bincode_encoder::encode_legacy(&values[0]);
        prop_assert_eq!(&raw[8..8 + legacy_value.len()], legacy_value.as_slice());
    }
}

fn resting_event(values: &[Par], identity: usize) -> rspace_plus_plus::rspace::trace::event::Event {
    use rspace_plus_plus::rspace::trace::event::{Event, Produce, RestingCOMM};
    let epoch = EventCodecEpoch::CostV2;
    let body = format!("resting-{identity}");
    let patterns = vec!["pattern".to_owned(); values.len()];
    let consume = Consume::create_for_epoch(epoch, values, &patterns, &body, false).unwrap();
    let resting = RestingCOMM {
        consume,
        continuation_index: identity as i32,
        ordered_produces: values
            .iter()
            .map(|value| Produce::create_for_epoch(epoch, value, &body, false).unwrap())
            .collect(),
        ordered_data_indices: (0..values.len() as i32).collect(),
        peeks: Default::default(),
    };
    resting.cost_v2_identity().unwrap();
    Event::RestingComm(Arc::new(resting))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn generated_empty_resting_consume_refuses_before_history_reads(
        value in -1000i64..1000,
        count in 1usize..6,
        position in 0usize..8,
        cost in any::<bool>(),
    ) {
        let epoch = EventCodecEpoch::CostV2;
        let values = channels(epoch, value, 1, cost);
        let key = channel_hashes_for_epoch(epoch, &values).unwrap().remove(0);
        let repo = repository().do_checkpoint(vec![join_action(&key, vec![vec![255]])]);
        let valid_log = (0..count).map(|index| resting_event(&values, index)).collect::<Vec<_>>();
        let valid_index = EventLogIndex::new(valid_log.clone(), |_| false, |_| false, NumberChannelsDiff::default());
        let valid = StateChange::new(
            repo.get_history_reader_struct(&repo.root()).unwrap(),
            repo.get_history_reader_struct(&repo.root()).unwrap(),
            &valid_index, epoch,
        );
        prop_assert!(matches!(valid, Err(HistoryError::DecodeError(_))), "nonempty path retains its actual decoder refusal");
        let mut log = valid_log;
        log.insert(position % (count + 1), resting_event(&[], count));
        let index = EventLogIndex::new(log, |_| false, |_| false, NumberChannelsDiff::default());
        let affected = rspace_plus_plus::rspace::merger::merging_logic::consumes_affected(&index);
        prop_assert!(affected.0.iter().any(|consume| consume.channel_hashes.is_empty()));
        let result = StateChange::new(
            repo.get_history_reader_struct(&repo.root()).unwrap(),
            repo.get_history_reader_struct(&repo.root()).unwrap(),
            &index, epoch,
        );
        prop_assert_eq!(result.unwrap_err(), HistoryError::MergeError("affected consume channels cannot be empty".into()));
    }

    #[test]
    fn generated_nonempty_resting_consume_preserves_state_change(
        value in -1000i64..1000,
        count in 0usize..6,
        width in 1usize..5,
        cost in any::<bool>(),
        duplicate in any::<bool>(),
    ) {
        let epoch = EventCodecEpoch::CostV2;
        let mut values = channels(epoch, value, width, cost);
        if duplicate { values.push(values[0].clone()); }
        let log = (0..count).map(|index| resting_event(&values, index)).collect::<Vec<_>>();
        let index = EventLogIndex::new(log, |_| false, |_| false, NumberChannelsDiff::default());
        let affected = rspace_plus_plus::rspace::merger::merging_logic::consumes_affected(&index);
        prop_assert!(affected.0.iter().all(|consume| !consume.channel_hashes.is_empty()));
        let repo = repository();
        let result = StateChange::new(
            repo.get_history_reader_struct(&repo.root()).unwrap(),
            repo.get_history_reader_struct(&repo.root()).unwrap(),
            &index, epoch,
        ).unwrap();
        prop_assert!(result.datums_changes.is_empty());
        prop_assert!(result.cont_changes.is_empty());
        prop_assert!(result.consume_channels_to_join_serialized_map.is_empty());
    }
}
