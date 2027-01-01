use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet, VecDeque};

use models::rust::block_hash::BlockHash;
use shared::rust::dag::observation_work::{NoopWork, WorkKind, WorkMeter};
use shared::rust::store::key_value_store::KvStoreError;

pub trait DagAncestryStore {
    fn block_number_unsafe(&self, hash: &BlockHash) -> Result<i64, KvStoreError>;

    fn parents_metered<W: WorkMeter>(
        &self,
        meter: &W,
        hash: &BlockHash,
    ) -> Result<Vec<BlockHash>, KvStoreError>;
}

#[derive(Default)]
pub struct DagAncestryStats {
    pub visits: usize,
    pub ancestor_checks: usize,
    pub parent_cache_entries: usize,
    pub parent_cache_edges: usize,
    pub height_cache_entries: usize,
}

struct MetadataCache {
    heights: HashMap<BlockHash, i64>,
    parents: HashMap<BlockHash, Vec<BlockHash>>,
    parent_slots: usize,
    parent_slot_limit: usize,
}

pub struct DagAncestry<'a, D, const MEASURE: bool = false> {
    dag: &'a D,
    cache: Option<MetadataCache>,
    visits: usize,
    ancestor_checks: usize,
}

impl<'a, D: DagAncestryStore> DagAncestry<'a, D> {
    pub(crate) fn uncached(dag: &'a D) -> Self {
        Self {
            dag,
            cache: None,
            visits: 0,
            ancestor_checks: 0,
        }
    }
}

impl<'a, D: DagAncestryStore, const MEASURE: bool> DagAncestry<'a, D, MEASURE> {
    pub fn cached(dag: &'a D, parent_slot_limit: usize) -> Self {
        Self {
            dag,
            cache: Some(MetadataCache {
                heights: HashMap::new(),
                parents: HashMap::new(),
                parent_slots: 0,
                parent_slot_limit,
            }),
            visits: 0,
            ancestor_checks: 0,
        }
    }

    pub fn stats(&self) -> DagAncestryStats {
        let mut stats = DagAncestryStats {
            visits: self.visits,
            ancestor_checks: self.ancestor_checks,
            ..Default::default()
        };
        if let Some(cache) = &self.cache {
            stats.parent_cache_entries = cache.parents.len();
            stats.parent_cache_edges = cache.parent_slots - cache.parents.len();
            stats.height_cache_entries = cache.heights.len();
        }
        stats
    }

    pub fn block_number(&mut self, hash: &BlockHash) -> Result<i64, KvStoreError> {
        let Some(cache) = &mut self.cache else {
            return self.dag.block_number_unsafe(hash);
        };
        if let Some(number) = cache.heights.get(hash) {
            return Ok(*number);
        }
        let number = self.dag.block_number_unsafe(hash)?;
        cache.heights.insert(hash.clone(), number);
        Ok(number)
    }

    fn parents<W: WorkMeter>(
        &mut self,
        meter: &W,
        hash: &BlockHash,
    ) -> Result<Cow<'_, [BlockHash]>, KvStoreError> {
        let Some(cache) = &mut self.cache else {
            return self.dag.parents_metered(meter, hash).map(Cow::Owned);
        };
        match cache.parents.entry(hash.clone()) {
            Entry::Occupied(entry) => Ok(Cow::Borrowed(entry.into_mut().as_slice())),
            Entry::Vacant(entry) => {
                let parents = self.dag.parents_metered(meter, hash)?;
                let slots = parents.capacity().saturating_add(1);
                if slots > cache.parent_slot_limit - cache.parent_slots {
                    return Ok(Cow::Owned(parents));
                }
                cache.parent_slots += slots;
                Ok(Cow::Borrowed(entry.insert(parents).as_slice()))
            }
        }
    }

    pub fn is_ancestor(
        &mut self,
        ancestor: &BlockHash,
        descendant: &BlockHash,
    ) -> Result<bool, KvStoreError> {
        self.is_ancestor_metered(&NoopWork, ancestor, descendant)
    }

    pub(crate) fn is_ancestor_metered<W: WorkMeter>(
        &mut self,
        meter: &W,
        ancestor: &BlockHash,
        descendant: &BlockHash,
    ) -> Result<bool, KvStoreError> {
        if MEASURE {
            self.ancestor_checks += 1;
        }
        if ancestor == descendant {
            return Ok(true);
        }

        let stop_height = self.block_number(ancestor)?;
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();
        meter.allocate(2, 128)?;
        visited.insert(descendant.clone());
        queue.push_back(descendant.clone());

        while let Some(current) = queue.pop_front() {
            if MEASURE {
                self.visits += 1;
            }
            meter.step(WorkKind::Traversal)?;
            if current == *ancestor {
                return Ok(true);
            }
            if self.block_number(&current)? <= stop_height {
                continue;
            }
            match self.parents(meter, &current)? {
                Cow::Borrowed(parents) => {
                    enqueue_parents(meter, parents.iter().cloned(), &mut visited, &mut queue)?;
                }
                Cow::Owned(parents) => enqueue_parents(meter, parents, &mut visited, &mut queue)?,
            }
        }
        Ok(false)
    }
}

fn enqueue_parents<W: WorkMeter>(
    meter: &W,
    parents: impl IntoIterator<Item = BlockHash>,
    visited: &mut HashSet<BlockHash>,
    queue: &mut VecDeque<BlockHash>,
) -> Result<(), KvStoreError> {
    for parent in parents {
        meter.step(WorkKind::Traversal)?;
        meter.allocate(2, 128)?;
        if visited.insert(parent.clone()) {
            queue.push_back(parent);
        }
    }
    Ok(())
}
