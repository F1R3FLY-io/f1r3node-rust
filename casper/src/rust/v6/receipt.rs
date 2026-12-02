// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, A4 G10): the branch's envelope
// rejection log, keyed by DeployIdV6, replaces Greg's offer rejection log.
// use block_storage::rust::deploy::offer_rejection::OfferRejection;
use block_storage::rust::deploy::key_value_deploy_storage::EnvelopeRejection;
use models::rust::block_hash::BlockHash;

use super::block_record::{BlockRecord, EnvelopeOutcome};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PoolStatus {
    Pending,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, A4 G10).
    // Rejected(OfferRejection),
    Rejected(EnvelopeRejection),
    Absent,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferedReceipt {
    pub block_hash: BlockHash,
    pub outcome: EnvelopeOutcome,
    pub comm_phlo: u64,
    pub compute_phlo: u64,
    pub event_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OfferedStatus {
    Unknown,
    Pending,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, A4 G10).
    // Rejected(OfferRejection),
    Rejected(EnvelopeRejection),
    Ordered { block_hash: BlockHash },
    NotRetained { block_hash: BlockHash },
    Executed(OfferedReceipt),
}

pub fn receipt_of(
    record: &BlockRecord,
    block_hash: &BlockHash,
    deploy_id: &[u8],
) -> Option<OfferedReceipt> {
    let entry = record
        .entries()
        .iter()
        .find(|entry| entry.executed.envelope_id.as_ref() == deploy_id)?;
    Some(OfferedReceipt {
        block_hash: block_hash.clone(),
        outcome: entry.executed.outcome,
        comm_phlo: entry.executed.comm_phlo,
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6, DR-131): the
        // receipt's compute slot holds the stored-byte phlo, which the compute wallet receives.
        // compute_phlo: entry.executed.compute_phlo,
        compute_phlo: entry.executed.byte_phlo,
        event_count: entry.executed.user_log.len(),
    })
}

#[cfg(test)]
mod tests {
    use prost::bytes::Bytes;

    use super::*;
    use crate::rust::v6::block_record::{ExecutedEnvelope, RecordEntry};

    fn h(s: &str) -> Bytes { Bytes::copy_from_slice(s.as_bytes()) }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 4).
    fn id(n: u8) -> models::rust::deploy_id::DeployIdV6 {
        models::rust::deploy_id::DeployIdV6::try_from([n; 32].as_slice())
            .expect("a 32-byte deploy id")
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3, 4 and 6). The replaced lines
    // were `fn entry(id: &str, outcome: EnvelopeOutcome, comm: u64, compute: u64) -> RecordEntry {`,
    // `envelope_id: h(id)`, `compute_phlo: compute`, `surfaces: Vec::new()` and `work: Vec::new()`.
    fn entry(n: u8, outcome: EnvelopeOutcome, comm: u64, bytes: u64) -> RecordEntry {
        RecordEntry {
            executed: ExecutedEnvelope {
                envelope_id: id(n),
                outcome,
                comm_phlo: comm,
                byte_phlo: bytes,
                user_log: Vec::new(),
                footprint: Default::default(),
                // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): an entry
                // carries the native evidence of its run (S5).
                evidence: Default::default(),
            },
        }
    }

    #[test]
    fn the_receipt_reads_the_offer_entry_from_the_block_record() {
        let record = BlockRecord::new(
            h("b1"),
            h("r0"),
            h("m"),
            h("r1"),
            vec![
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The replaced keys
                // were "a" and "b".
                entry(1, EnvelopeOutcome::Completed, 2, 40),
                entry(2, EnvelopeOutcome::Conflicted, 0, 15),
            ],
            Vec::new(),
        )
        .unwrap();
        assert_eq!(
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
            // receipt_of(&record, &h("b1"), b"b"),
            receipt_of(&record, &h("b1"), id(2).as_ref()),
            Some(OfferedReceipt {
                block_hash: h("b1"),
                outcome: EnvelopeOutcome::Conflicted,
                comm_phlo: 0,
                compute_phlo: 15,
                event_count: 0,
            })
        );
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4).
        // assert_eq!(receipt_of(&record, &h("b1"), b"c"), None);
        assert_eq!(receipt_of(&record, &h("b1"), id(3).as_ref()), None);
    }
}
