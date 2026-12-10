//! A validator whose restore lost both its latest blocks and its signing
//! record asks its peers which of its blocks they hold; this is that request.

use crypto::rust::hash::blake2b256::Blake2b256;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{RecoveryIntent, RecoveryState};

use crate::rust::validator_identity::ValidatorIdentity;

/// What the validator signs: every field of the intent and the chain it is
/// for, each length-prefixed, so no intent is valid on another chain.
fn digest(validator: &[u8], recovery_id: &[u8], anchor_hash: &[u8], chain_id: &[u8]) -> Vec<u8> {
    let mut preimage = Vec::new();
    for field in [validator, recovery_id, anchor_hash, chain_id] {
        preimage.extend_from_slice(&(field.len() as u32).to_le_bytes());
        preimage.extend_from_slice(field);
    }
    Blake2b256::hash(preimage)
}

pub fn sign_intent(
    identity: &ValidatorIdentity,
    state: &RecoveryState,
    chain_id: &BlockHash,
) -> RecoveryIntent {
    let validator = identity.public_key.bytes.clone();
    let signature = identity.signature(&digest(
        &validator,
        &state.recovery_id,
        &state.anchor_hash,
        chain_id,
    ));
    RecoveryIntent {
        validator,
        recovery_id: state.recovery_id.clone(),
        anchor_hash: state.anchor_hash.clone(),
        sig: signature.sig,
    }
}

/// Whether `intent` is signed by its validator for the chain `chain_id`.
pub fn signed_for(intent: &RecoveryIntent, chain_id: &BlockHash) -> bool {
    Secp256k1.verify(
        &digest(
            &intent.validator,
            &intent.recovery_id,
            &intent.anchor_hash,
            chain_id,
        ),
        &intent.sig,
        &intent.validator,
    )
}

#[cfg(test)]
mod tests {
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use prost::bytes::Bytes;

    use super::*;

    #[test]
    fn an_intent_holds_only_for_its_chain_and_as_signed() {
        let (secret, _) = Secp256k1.new_key_pair();
        let identity = ValidatorIdentity::new(&secret);
        let chain: BlockHash = Bytes::from_static(&[1; 32]);
        let intent = sign_intent(
            &identity,
            &RecoveryState {
                recovery_id: Bytes::from_static(&[2; 32]),
                anchor_hash: Bytes::from_static(&[3; 32]),
            },
            &chain,
        );

        assert!(signed_for(&intent, &chain));
        assert!(!signed_for(&intent, &Bytes::from_static(&[9; 32])));
        let mut other_anchor = intent.clone();
        other_anchor.anchor_hash = Bytes::from_static(&[4; 32]);
        assert!(!signed_for(&other_anchor, &chain));
    }
}
