//! The last block this node's validator key signed, kept durably outside the
//! data directory so a node that loses its DAG, or rolls it back, still knows
//! which sequence numbers the key has used.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use models::casper::BlockMessageProto;
use models::rust::casper::protocol::casper_message::BlockMessage;
use prost::Message;

use crate::rust::validate::Validate;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SigningRecordError {
    #[error("signing record {path}: {reason}")]
    Io { path: String, reason: String },
    #[error("signing record {path} does not hold a block this node can read: {reason}")]
    Unreadable { path: String, reason: String },
    #[error("signing record {path} holds a block signed by another key")]
    ForeignKey { path: String },
    #[error(
        "refusing to sign sequence number {requested}: the signing record already holds \
         sequence number {recorded} for this chain"
    )]
    NotAbove { requested: i32, recorded: i32 },
}

pub struct SigningRecord {
    path: PathBuf,
    validator: Vec<u8>,
    last: Mutex<Option<BlockMessage>>,
}

impl SigningRecord {
    /// Opens the record at `path` for the key whose public key is
    /// `validator`, creating its directory. An absent file is an empty record.
    pub fn open(path: &Path, validator: &[u8]) -> Result<Self, SigningRecordError> {
        let io = |error: std::io::Error| SigningRecordError::Io {
            path: path.display().to_string(),
            reason: error.to_string(),
        };
        fs::create_dir_all(Self::directory_of(path)).map_err(io)?;
        let last = match fs::read(path) {
            Ok(bytes) => Some(Self::decode(path, &bytes, validator)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(io(error)),
        };
        Ok(Self {
            path: path.to_path_buf(),
            validator: validator.to_vec(),
            last: Mutex::new(last),
        })
    }

    fn decode(
        path: &Path,
        bytes: &[u8],
        validator: &[u8],
    ) -> Result<BlockMessage, SigningRecordError> {
        let unreadable = |reason: String| SigningRecordError::Unreadable {
            path: path.display().to_string(),
            reason,
        };
        let proto =
            BlockMessageProto::decode(bytes).map_err(|error| unreadable(error.to_string()))?;
        let block = BlockMessage::from_proto(proto).map_err(unreadable)?;
        Validate::block_hash_and_signature(&block)
            .map_err(|invalid| unreadable(format!("{:?}", invalid)))?;
        if block.sender.as_ref() != validator {
            return Err(SigningRecordError::ForeignKey {
                path: path.display().to_string(),
            });
        }
        Ok(block)
    }

    /// The last block recorded, whatever its chain.
    pub fn last_signed(&self) -> Option<BlockMessage> {
        self.last
            .lock()
            .expect("the signing record lock is never held across a panic")
            .clone()
    }

    /// The last block recorded for the chain whose genesis is `chain_id`.
    pub fn last_signed_on(&self, chain_id: &[u8]) -> Option<BlockMessage> {
        self.last_signed()
            .filter(|block| block.header.chain_id.as_ref() == chain_id)
    }

    /// Makes `block` the record, durably, before it may leave this node.
    /// Refuses a block of the recorded chain that does not advance the
    /// recorded sequence number: that number was already signed.
    pub fn record(&self, block: &BlockMessage) -> Result<(), SigningRecordError> {
        let mut last = self
            .last
            .lock()
            .expect("the signing record lock is never held across a panic");
        if block.sender.as_ref() != self.validator.as_slice() {
            return Err(SigningRecordError::ForeignKey {
                path: self.path.display().to_string(),
            });
        }
        if let Some(recorded) = last
            .as_ref()
            .filter(|recorded| recorded.header.chain_id == block.header.chain_id)
        {
            if block.seq_num <= recorded.seq_num {
                return Err(SigningRecordError::NotAbove {
                    requested: block.seq_num,
                    recorded: recorded.seq_num,
                });
            }
        }
        self.write(&block.to_proto().encode_to_vec())?;
        *last = Some(block.clone());
        Ok(())
    }

    /// Replaces the file atomically: the new bytes are synced under a
    /// temporary name, renamed over the record, and the rename is synced
    /// through the directory, so a crash leaves the old record or the new.
    fn write(&self, bytes: &[u8]) -> Result<(), SigningRecordError> {
        let io = |error: std::io::Error| SigningRecordError::Io {
            path: self.path.display().to_string(),
            reason: error.to_string(),
        };
        let directory = Self::directory_of(&self.path);
        let file_name = self
            .path
            .file_name()
            .ok_or_else(|| SigningRecordError::Io {
                path: self.path.display().to_string(),
                reason: "the path names no file".to_string(),
            })?;
        let mut temporary_name = file_name.to_os_string();
        temporary_name.push(".tmp");
        let temporary = directory.join(temporary_name);

        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&temporary)
            .map_err(io)?;
        file.write_all(bytes).map_err(io)?;
        file.sync_all().map_err(io)?;
        drop(file);
        fs::rename(&temporary, &self.path).map_err(io)?;
        File::open(&directory)
            .and_then(|dir| dir.sync_all())
            .map_err(io)
    }

    fn directory_of(path: &Path) -> PathBuf {
        match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        }
    }
}

#[cfg(test)]
mod tests {
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rust::block_implicits::get_random_block_default;
    use prost::bytes::Bytes;

    use super::*;
    use crate::rust::validator_identity::ValidatorIdentity;

    fn signed(identity: &ValidatorIdentity, seq_num: i32, chain: &[u8]) -> BlockMessage {
        let mut block = get_random_block_default();
        block.seq_num = seq_num;
        block.header.chain_id = Bytes::copy_from_slice(chain);
        identity.sign_block(&block)
    }

    fn identity() -> ValidatorIdentity {
        let (secret, _) = Secp256k1.new_key_pair();
        ValidatorIdentity::new(&secret)
    }

    #[test]
    fn a_recorded_block_is_read_back_by_the_next_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("not-yet-created").join("record");
        let key = identity();
        let block = signed(&key, 4, b"chain");

        SigningRecord::open(&path, &key.public_key.bytes)
            .unwrap()
            .record(&block)
            .unwrap();

        let reopened = SigningRecord::open(&path, &key.public_key.bytes).unwrap();
        assert_eq!(reopened.last_signed(), Some(block.clone()));
        assert_eq!(reopened.last_signed_on(b"chain"), Some(block));
        assert_eq!(reopened.last_signed_on(b"other"), None);
    }

    #[test]
    fn a_sequence_number_at_or_below_the_record_is_refused_on_its_chain() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("record");
        let key = identity();
        let record = SigningRecord::open(&path, &key.public_key.bytes).unwrap();
        record.record(&signed(&key, 4, b"chain")).unwrap();

        for seq_num in [3, 4] {
            assert_eq!(
                record.record(&signed(&key, seq_num, b"chain")),
                Err(SigningRecordError::NotAbove {
                    requested: seq_num,
                    recorded: 4
                })
            );
        }
        record.record(&signed(&key, 5, b"chain")).unwrap();
        record.record(&signed(&key, 1, b"new chain")).unwrap();
        assert_eq!(record.last_signed().unwrap().seq_num, 1);
    }

    #[test]
    fn a_record_of_another_key_or_a_damaged_record_refuses_to_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("record");
        let owner = identity();
        SigningRecord::open(&path, &owner.public_key.bytes)
            .unwrap()
            .record(&signed(&owner, 1, b"chain"))
            .unwrap();

        assert!(matches!(
            SigningRecord::open(&path, &identity().public_key.bytes),
            Err(SigningRecordError::ForeignKey { .. })
        ));

        let mut bytes = fs::read(&path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        fs::write(&path, bytes).unwrap();
        assert!(matches!(
            SigningRecord::open(&path, &owner.public_key.bytes),
            Err(SigningRecordError::Unreadable { .. })
        ));
    }
}
