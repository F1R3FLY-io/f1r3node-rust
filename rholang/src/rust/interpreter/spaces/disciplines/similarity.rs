//! Added by decision 128 (kind routing): the types of a similarity selection (P6, design v3 4.4
//! and 4.6). Changed by decision 138: the window of the join engine is the query window
//! (`disciplines::query`). That module holds the steps and the types that name no vector. This
//! module keeps the config and the checked query of a similarity selection. It also gives the
//! element in flight and the eligible record of the query window over a vector and a score. The
//! VectorDB discipline is the one discipline of these types, and it re-exports them under its own
//! names.

use super::query;
pub use super::query::{EligibleOrder, ListFire, Mode};
use crate::rust::interpreter::tensor::exact::{Bound, Metric, Query, Score};
use crate::rust::interpreter::tensor::num::ExactVector;

/// The key of the query vector in the policy of a parked waiter: the positional key of the query
/// window.
pub const QUERY_VECTOR_KEY: &str = query::POSITIONAL_QUERY_KEY;

/// The length of a record id: the hash of the source produce of the record.
pub const ID_LEN: usize = 32;

/// The params of a space of a similarity selection (design v3 4.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimilarityConfig {
    /// The most records of each collection.
    pub capacity: usize,
    /// The length of every vector of the space.
    pub dimensions: usize,
    /// The metric of a query without `metric`.
    pub metric: Metric,
}

/// A checked query of a receive (design v3 4.4).
pub struct SimilarityQuery {
    /// The query vector with its metric, or `None` for a read in canonical order.
    pub exact: Option<Query>,
    /// The `threshold` or the `radius`, or `None`.
    pub bound: Option<Bound>,
    /// Single mode or list mode.
    pub mode: Mode,
    /// True for `scores = true`.
    pub scores: bool,
    /// The ids of `ids`, sorted and without duplicates, or `None`.
    pub ids: Option<Vec<[u8; ID_LEN]>>,
}

/// Added by decision 138: an element in flight as a similarity selection sees it. It is the
/// element in flight of the query window, and its key is the vector of its record.
pub type Flight<'a> = query::Flight<'a, ExactVector>;

/// Added by decision 138: an eligible record of a similarity selection. It is the eligible record
/// of the query window, and its rank is its score.
pub type Eligible = query::Eligible<Score>;
