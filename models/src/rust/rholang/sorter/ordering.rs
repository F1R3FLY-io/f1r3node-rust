// See models/src/main/scala/coop/rchain/models/rholang/sorter/ordering.scala

use std::collections::HashMap;

use prost::Message;

use super::par_sort_matcher::ParSortMatcher;
use super::score_tree::{compare_score_trees, EmittedBytes, ScoredTerm};
use super::sortable::Sortable;
use crate::rhoapi::Par;
use crate::rust::rholang::value::{has_sorted_keys, is_sorted_value};
use crate::rust::sorted_par_map::SortedParMap;

pub struct Ordering;

impl Ordering {
    pub fn sort_pars<'a>(ps: impl IntoIterator<Item = &'a Par>) -> Vec<Par> {
        let mut ps_sorted: Vec<ScoredTerm<Par>> =
            ps.into_iter().map(ParSortMatcher::sort_match).collect();
        ScoredTerm::sort_vec(&mut ps_sorted);
        ps_sorted.into_iter().map(|st| st.term).collect()
    }

    /// The sorted list of a map with these entries; of two entries with the
    /// same key, the map has the later one.
    pub fn sort_entries(entries: Vec<(Par, Par)>) -> Vec<(Par, Par)> {
        if !has_sorted_keys(&entries) {
            return SortedParMap::create_from_vec(entries).sorted_list;
        }
        let sorted = |value: Par| match is_sorted_value(&value) {
            true => value,
            false => ParSortMatcher::sort_match(&value).term,
        };
        let entries = entries.into_iter();
        entries.map(|(key, value)| (key, sorted(value))).collect()
    }

    pub fn sort_key_value_pair(key: &Par, value: &Par) -> ScoredTerm<(Par, Par)> {
        let sorted_key = ParSortMatcher::sort_match(key);
        let sorted_value = ParSortMatcher::sort_match(value);

        ScoredTerm {
            term: (sorted_key.term, sorted_value.term),
            score: sorted_key.score,
        }
    }

    // When two raw keys canonicalize to the same form their scores tie, and a
    // stable sort would preserve the (nondeterministic) HashMap iteration order.
    // Different sorted keys of the same score are ordered as in
    // `ScoredTerm::sort_vec`. Then break ties by the protobuf-encoded raw-key
    // bytes so the output is a pure function of the input. See the SortedParMap determinism test.
    pub fn sort_map(ps: &HashMap<Par, Par>) -> Vec<(Par, Par)> {
        let mut rows: Vec<(&Par, ScoredTerm<(Par, Par)>)> = ps
            .iter()
            .map(|(k, v)| (k, Ordering::sort_key_value_pair(k, v)))
            .collect();

        rows.sort_by(|(a_raw, a), (b_raw, b)| {
            compare_score_trees(&a.score, &b.score)
                .then_with(|| a.term.0.emitted_bytes().cmp(&b.term.0.emitted_bytes()))
                .then_with(|| a_raw.encode_to_vec().cmp(&b_raw.encode_to_vec()))
        });

        rows.into_iter().map(|(_, st)| st.term).collect()
    }

    /// Merges two sequences in sorted order of their `key` into one. Where both
    /// hold an item with the same key, the item from `right` is kept.
    pub fn union_sorted<T>(
        left: Vec<T>,
        right: Vec<T>,
        key: impl Fn(&T) -> ScoredTerm<Par>,
    ) -> Vec<T> {
        let mut merged = Vec::with_capacity(left.len() + right.len());
        let mut left = left.into_iter().map(|t| (key(&t), t)).peekable();
        let mut right = right.into_iter().map(|t| (key(&t), t)).peekable();
        loop {
            let order = match (left.peek(), right.peek()) {
                (Some((l, _)), Some((r, _))) => l.compare(r),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => return merged,
            };
            let (_, item) = match order {
                std::cmp::Ordering::Less => left.next(),
                std::cmp::Ordering::Greater => right.next(),
                std::cmp::Ordering::Equal => {
                    left.next();
                    right.next()
                }
            }
            .expect("the peeked side has an item");
            merged.push(item);
        }
    }

    /// The items of `left` whose key no item of `right` has. Both are in sorted
    /// order of their keys.
    pub fn diff_sorted<T, U>(
        left: Vec<T>,
        right: &[U],
        key_left: impl Fn(&T) -> ScoredTerm<Par>,
        key_right: impl Fn(&U) -> ScoredTerm<Par>,
    ) -> Vec<T> {
        let mut right = right.iter().map(key_right).peekable();
        left.into_iter()
            .filter(|item| {
                let key = key_left(item);
                while right.next_if(|r| r.compare(&key).is_lt()).is_some() {}
                right.peek().is_none_or(|r| r.compare(&key).is_ne())
            })
            .collect()
    }
}
