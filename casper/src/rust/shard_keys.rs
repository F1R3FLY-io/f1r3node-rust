use std::sync::OnceLock;

use crypto::rust::public_key::PublicKey;
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::identifier::ValidatorId;

use crate::rust::blocks::ingest::sender_wait::SenderWaitList;
use crate::rust::key_set_table::{KeySetEntry, KeySetTable};
use crate::rust::shard_signer::ShardSigner;

#[derive(Debug)]
pub struct ShardKeys {
    table: KeySetTable,
    waiting: SenderWaitList,
}

impl ShardKeys {
    pub fn new(signer: ShardSigner) -> Self {
        ShardKeys {
            table: KeySetTable::new(signer),
            waiting: SenderWaitList::default(),
        }
    }

    pub fn table(&self) -> &KeySetTable { &self.table }

    pub fn waiting(&self) -> &SenderWaitList { &self.waiting }

    pub fn add(&self, keys: &[PublicKey]) -> Result<(ValidatorId, Vec<BlockMessage>), String> {
        let (validator, entry) = self.table.add(keys)?;
        let released = match entry {
            KeySetEntry::Added => self.waiting.release(&validator),
            KeySetEntry::Present => Vec::new(),
        };
        Ok((validator, released))
    }
}

static ACTIVE: OnceLock<Option<ShardKeys>> = OnceLock::new();

pub fn activate(signer: ShardSigner) -> Result<(), String> {
    let suite = signer.suite();
    let active = ACTIVE.get_or_init(|| match signer {
        ShardSigner::Single => None,
        signer => Some(ShardKeys::new(signer)),
    });
    let active_suite = active.as_ref().and_then(|keys| keys.table().signer().suite());
    if active_suite == suite {
        Ok(())
    } else {
        let name = |suite: Option<crypto::rust::suite::ids::SuiteId>| {
            suite.map_or("no suite", |suite| suite.name())
        };
        Err(format!(
            "this process checks blocks for {}, and the shard has {}",
            name(active_suite),
            name(suite)
        ))
    }
}

pub fn active() -> Option<&'static ShardKeys> { ACTIVE.get().and_then(|keys| keys.as_ref()) }

#[cfg(test)]
mod tests {
    use crypto::rust::suite::backend::DEFAULT_BACKEND;
    use crypto::rust::suite::context::SuiteCrypto;
    use crypto::rust::suite::ids::SuiteId;
    use models::rust::block_implicits::get_random_block_default;

    use super::*;

    #[test]
    fn adding_a_key_set_releases_the_blocks_that_wait_for_it() {
        let crypto = SuiteCrypto::new(SuiteId::Pq1, DEFAULT_BACKEND).unwrap();
        let keys = ShardKeys::new(ShardSigner::Suite(crypto.clone()));
        let known = crypto.generate().unwrap().public;
        let other = crypto.generate().unwrap().public;

        let mut block = get_random_block_default();
        block.sender = crypto.key_identifier(&known).unwrap().into();
        keys.waiting().hold(block.clone());
        let mut second = get_random_block_default();
        second.sender = crypto.key_identifier(&other).unwrap().into();
        keys.waiting().hold(second);

        let (validator, released) = keys.add(&known).unwrap();
        assert_eq!(validator, block.sender);
        assert_eq!(released, vec![block]);
        assert_eq!(keys.waiting().len(), 1);
        assert!(keys.table().contains(&validator));

        let (_, released) = keys.add(&known).unwrap();
        assert!(released.is_empty());
        assert!(keys.add(&[]).is_err());
    }

    #[test]
    fn a_process_without_a_suite_has_no_active_keys_and_refuses_a_suite_later() {
        assert_eq!(activate(ShardSigner::Single), Ok(()));
        assert!(active().is_none());
        assert_eq!(activate(ShardSigner::Single), Ok(()));
        let signer = ShardSigner::new(Some(SuiteId::Pq1), DEFAULT_BACKEND).unwrap();
        assert!(activate(signer).is_err());
        assert!(active().is_none());
    }
}
