use std::collections::HashMap;
use std::sync::Mutex;

use shared::rust::lock_probe::{timed_lock, Site};

use super::rev_stack::seal::SealRecord;

type Payer = Option<SealRecord>;

#[derive(Debug, Default)]
pub struct LeftInSpace {
    data: HashMap<Vec<u8>, Vec<Payer>>,
    continuations: HashMap<Vec<u8>, Vec<Payer>>,
    taken: HashMap<Vec<u8>, u32>,
    taken_continuations: HashMap<Vec<u8>, u32>,
    announced: HashMap<Vec<u8>, Vec<Payer>>,
}

const SHARDS: usize = 64;

#[repr(align(128))]
#[derive(Debug, Default)]
struct Shard(Mutex<LeftInSpace>);

#[derive(Debug)]
pub struct Shared {
    shards: Box<[Shard]>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            shards: (0..SHARDS).map(|_| Shard::default()).collect(),
        }
    }
}

fn shard_of(id: &[u8]) -> usize {
    let hash = id.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    (hash % SHARDS as u64) as usize
}

impl Shared {
    pub fn with<T>(&self, id: &[u8], f: impl FnOnce(&mut LeftInSpace) -> T) -> T {
        let mut rule = timed_lock(Site::StorageRule, &self.shards[shard_of(id)].0)
            .expect("storage rule lock");
        f(&mut rule)
    }
}

fn add(items: &mut HashMap<Vec<u8>, u32>, id: &[u8]) {
    *items.entry(id.to_vec()).or_insert(0) += 1;
}

fn take(items: &mut HashMap<Vec<u8>, u32>, id: &[u8]) -> bool {
    match items.get_mut(id) {
        Some(count) if *count > 1 => {
            *count -= 1;
            true
        }
        Some(_) => {
            items.remove(id);
            true
        }
        None => false,
    }
}

fn keep(items: &mut HashMap<Vec<u8>, Vec<Payer>>, id: &[u8], payer: Payer) {
    items.entry(id.to_vec()).or_default().push(payer);
}

fn release(items: &mut HashMap<Vec<u8>, Vec<Payer>>, id: &[u8]) -> Option<Payer> {
    let payers = items.get_mut(id)?;
    let payer = payers.remove(0);
    if payers.is_empty() {
        items.remove(id);
    }
    Some(payer)
}

impl LeftInSpace {
    pub fn stored_datum(&mut self, id: &[u8], payer: Payer) { keep(&mut self.data, id, payer); }

    pub fn stored_continuation(&mut self, id: &[u8], payer: Payer) {
        keep(&mut self.continuations, id, payer);
    }

    pub fn removed_datum(&mut self, id: &[u8]) -> Option<Payer> {
        let payer = release(&mut self.data, id);
        if payer.is_none() {
            add(&mut self.taken, id);
        }
        payer
    }

    pub fn removed_continuation(&mut self, id: &[u8]) -> Option<Payer> {
        let payer = release(&mut self.continuations, id);
        if payer.is_none() {
            add(&mut self.taken_continuations, id);
        }
        payer
    }

    pub fn left_datum(&mut self, id: &[u8], payer: Payer) -> bool {
        if take(&mut self.taken, id) {
            return false;
        }
        self.stored_datum(id, payer);
        true
    }

    pub fn left_continuation(&mut self, id: &[u8], payer: Payer) -> bool {
        if take(&mut self.taken_continuations, id) {
            return false;
        }
        self.stored_continuation(id, payer);
        true
    }

    pub fn restores(&mut self, id: &[u8]) -> bool { take(&mut self.taken, id) }

    pub fn announce_datum(&mut self, id: &[u8], payer: Payer) {
        keep(&mut self.announced, id, payer);
    }

    pub fn withdraw_announcement(&mut self, id: &[u8]) { release(&mut self.announced, id); }

    pub fn datum_payer(&self, id: &[u8]) -> Option<Payer> {
        self.data
            .get(id)
            .or_else(|| self.announced.get(id))
            .and_then(|payers| payers.first().cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::{LeftInSpace, Shared};
    use crate::rust::interpreter::accounting::rev_stack::seal::{Origin, SealKind, SealRecord};
    use crate::rust::interpreter::accounting::rev_stack::WalletOwner;

    fn payer(owner: u8) -> Option<SealRecord> {
        Some(SealRecord::new(
            WalletOwner::Unforgeable(vec![owner; 32]),
            SealKind::Signed,
            Origin {
                envelope: vec![9; 64],
                signers: vec![WalletOwner::Unforgeable(vec![owner; 32])],
                phlo_price: 1,
                phlo_limit: 0,
            },
        ))
    }

    #[test]
    fn only_items_the_run_stored_count_as_its_own() {
        let mut rule = LeftInSpace::default();
        rule.stored_datum(b"a", None);
        rule.stored_datum(b"a", None);
        assert!(rule.removed_datum(b"a").is_some());
        assert!(rule.removed_datum(b"a").is_some());
        assert!(rule.removed_datum(b"a").is_none());
        assert!(rule.removed_datum(b"pre").is_none());
        assert!(rule.restores(b"pre"));
        assert!(!rule.restores(b"pre"));
        rule.stored_continuation(b"k", None);
        assert!(rule.removed_continuation(b"k").is_some());
        assert!(rule.removed_continuation(b"k").is_none());
    }

    #[test]
    fn an_item_taken_before_its_store_is_recorded_is_not_left_in_space() {
        let mut rule = LeftInSpace::default();
        assert!(rule.removed_datum(b"d").is_none());
        assert!(!rule.left_datum(b"d", None));
        assert!(rule.removed_datum(b"d").is_none());
        assert!(rule.left_datum(b"e", None));
        assert!(rule.removed_datum(b"e").is_some());
        assert!(rule.removed_continuation(b"k").is_none());
        assert!(!rule.left_continuation(b"k", None));
        assert!(rule.left_continuation(b"j", None));
        assert!(rule.removed_continuation(b"j").is_some());
    }

    #[test]
    fn a_removed_item_names_the_record_that_paid_for_it() {
        let mut rule = LeftInSpace::default();
        rule.stored_datum(b"a", payer(1));
        rule.stored_datum(b"a", payer(2));
        assert!(rule.left_continuation(b"k", payer(3)));
        assert_eq!(rule.removed_datum(b"a"), Some(payer(1)));
        assert_eq!(rule.removed_datum(b"a"), Some(payer(2)));
        assert_eq!(rule.removed_continuation(b"k"), Some(payer(3)));
    }

    #[derive(Clone, Copy)]
    enum Step {
        StoredDatum,
        StoredContinuation,
        RemovedDatum,
        RemovedContinuation,
        LeftDatum,
        LeftContinuation,
        Restores,
        Announce,
        Withdraw,
        DatumPayer,
    }

    const STEPS: [Step; 10] = [
        Step::StoredDatum,
        Step::StoredContinuation,
        Step::RemovedDatum,
        Step::RemovedContinuation,
        Step::LeftDatum,
        Step::LeftContinuation,
        Step::Restores,
        Step::Announce,
        Step::Withdraw,
        Step::DatumPayer,
    ];

    fn taken(rule: &mut LeftInSpace, step: Step, id: &[u8], by: u8) -> String {
        match step {
            Step::StoredDatum => format!("{:?}", rule.stored_datum(id, payer(by))),
            Step::StoredContinuation => format!("{:?}", rule.stored_continuation(id, payer(by))),
            Step::RemovedDatum => format!("{:?}", rule.removed_datum(id)),
            Step::RemovedContinuation => format!("{:?}", rule.removed_continuation(id)),
            Step::LeftDatum => format!("{:?}", rule.left_datum(id, payer(by))),
            Step::LeftContinuation => format!("{:?}", rule.left_continuation(id, payer(by))),
            Step::Restores => format!("{:?}", rule.restores(id)),
            Step::Announce => format!("{:?}", rule.announce_datum(id, payer(by))),
            Step::Withdraw => format!("{:?}", rule.withdraw_announcement(id)),
            Step::DatumPayer => format!("{:?}", rule.datum_payer(id)),
        }
    }

    fn sequence(length: usize, ids: u64, mut state: u64) -> Vec<(Step, Vec<u8>, u8)> {
        let mut next = move || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            state >> 33
        };
        (0..length)
            .map(|_| {
                let step = STEPS[(next() % STEPS.len() as u64) as usize];
                let id = (next() % ids).to_be_bytes().to_vec();
                (step, id, (next() % 4) as u8)
            })
            .collect()
    }

    #[test]
    fn the_shards_answer_every_sequence_of_steps_as_one_table_does() {
        for seed in 0..20 {
            let mut one = LeftInSpace::default();
            let shards = Shared::default();
            for (step, id, by) in sequence(4_000, 150, seed) {
                let expected = taken(&mut one, step, &id, by);
                let found = shards.with(&id, |rule| taken(rule, step, &id, by));
                assert_eq!(found, expected, "seed {seed}");
            }
        }
    }

    #[test]
    fn steps_on_other_ids_in_other_threads_do_not_change_the_answers_for_an_id() {
        let shards = std::sync::Arc::new(Shared::default());
        let workers: Vec<_> = (0..8u64)
            .map(|worker| {
                let shards = shards.clone();
                std::thread::spawn(move || {
                    let mut one = LeftInSpace::default();
                    for (step, mut id, by) in sequence(20_000, 40, worker) {
                        id.push(worker as u8);
                        let expected = taken(&mut one, step, &id, by);
                        let found = shards.with(&id, |rule| taken(rule, step, &id, by));
                        assert_eq!(found, expected, "worker {worker}");
                    }
                })
            })
            .collect();
        for worker in workers {
            worker.join().expect("a worker");
        }
    }
}
