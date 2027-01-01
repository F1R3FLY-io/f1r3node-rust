use models::rust::casper::protocol::casper_message::BlockMessage;

use crate::rust::block_status::InvalidBlock;
use crate::rust::metrics_constants::BLOCK_INTEGRITY_REJECTED_METRIC;
use crate::rust::shard_keys::{self, ShardKeys};
use crate::rust::validate::{SenderKeys, Validate};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrityFailure {
    Malformed,
    HashMismatch,
    SenderUnknown,
}

impl IntegrityFailure {
    fn reason(self) -> &'static str {
        match self {
            IntegrityFailure::Malformed => "malformed",
            IntegrityFailure::HashMismatch => "hash-mismatch",
            IntegrityFailure::SenderUnknown => "sender-unknown",
        }
    }
}

/// A block whose fields, signature and hash have been checked against its
/// contents. `check` is the only way to get one, so no step keyed by a block's
/// hash acts on a hash that a message only claims.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckedBlock(BlockMessage);

impl CheckedBlock {
    pub fn check(
        block: BlockMessage,
        source: &'static str,
    ) -> Result<Self, (Box<BlockMessage>, IntegrityFailure)> {
        Self::check_in(block, source, shard_keys::active())
    }

    pub fn check_in(
        block: BlockMessage,
        source: &'static str,
        keys: Option<&ShardKeys>,
    ) -> Result<Self, (Box<BlockMessage>, IntegrityFailure)> {
        let failure = if !Validate::format_of_fields(&block) {
            IntegrityFailure::Malformed
        } else {
            let verdict = match keys {
                None => Validate::block_hash_and_signature(&block).map(|_| SenderKeys::Verified),
                Some(keys) => Validate::block_hash_and_signature_of_table(keys.table(), &block),
            };
            match (verdict, keys) {
                (Ok(SenderKeys::Verified), _) => return Ok(Self(block)),
                (Ok(SenderKeys::Unknown), Some(keys)) => {
                    keys.waiting().hold(block.clone());
                    IntegrityFailure::SenderUnknown
                }
                (Ok(SenderKeys::Unknown), None) => IntegrityFailure::Malformed,
                (Err(InvalidBlock::InvalidBlockHash), _) => IntegrityFailure::HashMismatch,
                (Err(_), _) => IntegrityFailure::Malformed,
            }
        };
        metrics::counter!(BLOCK_INTEGRITY_REJECTED_METRIC, "source" => source, "reason" => failure.reason())
            .increment(1);
        Err((Box::new(block), failure))
    }

    pub fn block(&self) -> &BlockMessage { &self.0 }

    pub fn into_block(self) -> BlockMessage { self.0 }
}

#[cfg(test)]
mod tests {
    use crypto::rust::suite::backend::DEFAULT_BACKEND;
    use crypto::rust::suite::context::SuiteCrypto;
    use crypto::rust::suite::registry::suites;
    use models::rust::block_implicits::get_random_block_default;

    use super::*;
    use crate::rust::shard_signer::ShardSigner;
    use crate::rust::validator_identity::ValidatorIdentity;

    const SOURCE: &str = "test";

    fn failure(result: Result<CheckedBlock, (Box<BlockMessage>, IntegrityFailure)>) -> IntegrityFailure {
        result.expect_err("the block is refused").1
    }

    #[test]
    fn a_block_of_a_suite_is_held_until_the_keys_of_its_sender_are_known() {
        for suite in suites() {
            let name = suite.id.name();
            let crypto = SuiteCrypto::new(suite.id, DEFAULT_BACKEND).unwrap();
            let pair = crypto.generate().unwrap();
            let signer = ShardSigner::Suite(crypto);
            let identity = ValidatorIdentity::for_shard(signer.clone(), &pair.secret).unwrap();
            let block = identity.sign_block(&get_random_block_default());
            let keys = ShardKeys::new(signer);

            assert_eq!(
                failure(CheckedBlock::check_in(block.clone(), SOURCE, Some(&keys))),
                IntegrityFailure::SenderUnknown,
                "{name}"
            );
            assert_eq!(keys.waiting().len(), 1, "{name}");
            assert_eq!(
                failure(CheckedBlock::check_in(block.clone(), SOURCE, Some(&keys))),
                IntegrityFailure::SenderUnknown,
                "{name}"
            );
            assert_eq!(keys.waiting().len(), 1, "{name}");

            let (validator, released) = keys.add(&pair.public).unwrap();
            assert_eq!(validator, block.sender, "{name}");
            assert_eq!(released, vec![block.clone()], "{name}");
            assert!(keys.waiting().is_empty(), "{name}");

            let checked = CheckedBlock::check_in(block.clone(), SOURCE, Some(&keys)).unwrap();
            assert_eq!(checked.block(), &block, "{name}");
        }
    }

    #[test]
    fn a_block_of_a_suite_with_a_wrong_signature_or_hash_is_not_held() {
        for suite in suites() {
            let name = suite.id.name();
            let crypto = SuiteCrypto::new(suite.id, DEFAULT_BACKEND).unwrap();
            let pair = crypto.generate().unwrap();
            let signer = ShardSigner::Suite(crypto);
            let identity = ValidatorIdentity::for_shard(signer.clone(), &pair.secret).unwrap();
            let block = identity.sign_block(&get_random_block_default());
            let keys = ShardKeys::new(signer);
            keys.add(&pair.public).unwrap();

            let mut changed = block.clone();
            let mut bytes = changed.signatures[0].sig.to_vec();
            bytes[0] ^= 1;
            changed.signatures[0].sig = bytes.into();
            assert_eq!(
                failure(CheckedBlock::check_in(changed, SOURCE, Some(&keys))),
                IntegrityFailure::Malformed,
                "{name}"
            );

            let mut rehashed = block.clone();
            rehashed.seq_num += 1;
            assert_eq!(
                failure(CheckedBlock::check_in(rehashed, SOURCE, Some(&keys))),
                IntegrityFailure::HashMismatch,
                "{name}"
            );

            let mut unsigned = block.clone();
            unsigned.signatures.clear();
            assert_eq!(
                failure(CheckedBlock::check_in(unsigned, SOURCE, Some(&keys))),
                IntegrityFailure::Malformed,
                "{name}"
            );
            assert!(keys.waiting().is_empty(), "{name}");
        }
    }

    #[test]
    fn a_block_of_a_shard_without_a_suite_is_checked_as_before() {
        use crypto::rust::signatures::registry;

        let (secret_key, _) = registry::default_algorithm().new_key_pair();
        let block = ValidatorIdentity::new(&secret_key).sign_block(&get_random_block_default());
        assert!(CheckedBlock::check_in(block.clone(), SOURCE, None).is_ok());

        let crypto = SuiteCrypto::new(suites()[0].id, DEFAULT_BACKEND).unwrap();
        let keys = ShardKeys::new(ShardSigner::Suite(crypto));
        assert_eq!(
            failure(CheckedBlock::check_in(block, SOURCE, Some(&keys))),
            IntegrityFailure::SenderUnknown
        );
    }
}
