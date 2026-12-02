// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): a transfer is keyed by the
// envelope's DeployIdV6. The line was `use prost::bytes::Bytes;`.
use models::rust::deploy_id::DeployIdV6;
use rholang::rust::interpreter::accounting::rev_stack::compute::compute_wallet_owner;
use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel_id, RevAmount};

use super::block_record::BlockRecord;
use super::gate::WalletId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferKind {
    CommCharge,
    ComputeCharge,
    UserTransfer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevTransfer {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The line was
    // `pub envelope_id: Bytes,`.
    pub envelope_id: DeployIdV6,
    pub from: WalletId,
    pub to: WalletId,
    pub amount: RevAmount,
    pub kind: TransferKind,
}

pub fn transfers(record: &BlockRecord) -> Vec<RevTransfer> {
    let Some(settlement) = record.settlement() else {
        return Vec::new();
    };
    let compute = wallet_channel_id(&compute_wallet_owner());
    let mut out = Vec::new();
    for t in settlement.transfers.iter().filter(|t| t.kind.is_rev()) {
        let Some(from) = t.from.payer() else {
            continue;
        };
        out.push(RevTransfer {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4). The line was
            // `envelope_id: t.envelope_sig.clone(),`.
            envelope_id: t.deploy_id,
            from: wallet_channel_id(from),
            to: wallet_channel_id(&t.to),
            amount: t.amount,
            kind: TransferKind::UserTransfer,
        });
    }
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the charges are
    // 256-bit amounts keyed by DeployIdV6. The replaced lines were `if charge.comm_rev > 0 {`,
    // `if charge.compute_rev > 0 {` and, in both pushes, `envelope_id: charge.envelope_sig.clone(),`.
    for charge in &settlement.charges {
        if !charge.comm_rev.is_zero() {
            out.push(RevTransfer {
                envelope_id: charge.deploy_id,
                from: charge.wallet.clone(),
                to: settlement.proposer.clone(),
                amount: charge.comm_rev,
                kind: TransferKind::CommCharge,
            });
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 6; step 5): the
        // compute wallet receives the stored-byte REV (S4). The replaced lines were
        // `if !charge.compute_rev.is_zero() {` and `amount: charge.compute_rev,`.
        if !charge.byte_rev.is_zero() {
            out.push(RevTransfer {
                envelope_id: charge.deploy_id,
                from: charge.wallet.clone(),
                to: compute.clone(),
                amount: charge.byte_rev,
                kind: TransferKind::ComputeCharge,
            });
        }
    }
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1 and 3; step 5): an owner draw
    // moves its COMM REV to the proposer and its byte REV to the compute wallet (S4).
    for draw in &settlement.owner_draws {
        if !draw.comm_rev.is_zero() {
            out.push(RevTransfer {
                envelope_id: draw.deploy_id,
                from: draw.wallet.clone(),
                to: settlement.proposer.clone(),
                amount: draw.comm_rev,
                kind: TransferKind::CommCharge,
            });
        }
        if !draw.byte_rev.is_zero() {
            out.push(RevTransfer {
                envelope_id: draw.deploy_id,
                from: draw.wallet.clone(),
                to: compute.clone(),
                amount: draw.byte_rev,
                kind: TransferKind::ComputeCharge,
            });
        }
    }
    out
}

pub fn wallet_history<'a>(
    records: impl IntoIterator<Item = &'a BlockRecord>,
    wallet: &WalletId,
) -> Vec<RevTransfer> {
    records
        .into_iter()
        .flat_map(transfers)
        .filter(|t| &t.from == wallet || &t.to == wallet)
        .collect()
}
