use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, A4 row G9): the gate reads the
// branch's v6.1 envelope, and Greg's cosignature fields 16 and 17 are reserved.
// use crypto::rust::signatures::signed::Signed;
use models::rust::block::state_hash::StateHash;
// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G9): the commented import of
// `Cosignature`, Greg's cosignature wire type, which is not adopted. Restore:
// sed -n '8,8p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__gate.rs
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeRef};
use models::rust::deploy_id::{DeployIdV6, DeployLookupId};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the signed funding intent
// that the gate checks (B1-B3).
use models::rust::phlo_intent::{PhloConversionCompositionV3, PhloFundingIntentV3};
use prost::bytes::Bytes;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the funding lane of an
// envelope that `meter::classify` has not estimated (S1).
use rholang::rust::interpreter::accounting::funding_sig;
use rholang::rust::interpreter::accounting::rev_stack::region::{admissible, paying_owners};
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the Decision 49 room
// reads the balance of a token kind (section 4). It was:
// use rholang::rust::interpreter::accounting::rev_stack::{
//     wallet_channel_id, CellStore, HotStoreCells, RevAmount, RevStacks, WalletOwner,
// };
use rholang::rust::interpreter::accounting::rev_stack::{
    wallet_channel_id, CellStore, HotStoreCells, RevAmount, RevStacks, TokenKind, WalletOwner,
};
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use shared::rust::u256::U256;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the demand of an envelope
// (S1, S2).
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the gate decodes the
// signed funding intent as `meter::classify` decodes it (B1-B3). It was:
// use super::meter::{EnvelopeDemand, LaneDemand};
use super::meter::{candidate_limits, intent_allocation, EnvelopeDemand, LaneDemand};
use crate::rust::errors::CasperError;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

pub type WalletId = Vec<u8>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateInput {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the identity of a v6.1
    // envelope is its DeployIdV6, and its legacy signature field is empty.
    // pub envelope_sig: Bytes,
    pub deploy_id: DeployIdV6,
    pub deployer: WalletOwner,
    pub named: Vec<WalletOwner>,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, A4 row G9): the signers are
    // the selected members of the v6.1 authorization, with no primary member (V61:306-338).
    // pub cosigners: Vec<WalletOwner>,
    pub signers: Vec<WalletOwner>,
    pub cosignatures_valid: bool,
    pub joint: Vec<WalletOwner>,
    pub sealed: Vec<WalletOwner>,
    pub bare_stack: bool,
    pub phlo_limit: i64,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the signed price is a
    // 256-bit token amount.
    // pub phlo_price: num_bigint::BigInt,
    pub phlo_price: U256,
    pub prior: Option<Refusal>,
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the branch's estimate
    // of the envelope, with its per-lane bounds, replaces Greg's static bound (S1, S2). It was:
    // pub static_bound: Option<u64>,
    pub demand: EnvelopeDemand,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the signed funding
    // intent that the gate checks (B1-B3).
    pub intent: FundingIntent,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the signed funding intent
/// of an envelope as the gate reads it. An intent that does not decode is refused, and an
/// allocation failure while it decodes is an error of the gate, never a refusal (round 3, F11).
/// `Exact` stands for an intent whose sources are the paying wallets with caps that cover every
/// need, the model's `Intents = "Exact"` (FirstComeGate.tla); only tests construct it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FundingIntent {
    Signed(SignedIntent),
    Undecodable,
    AllocationFailed,
    #[cfg(any(test, feature = "test-utils"))]
    Exact,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the signed data of a
/// funding intent that the gate checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedIntent {
    pub sources: Vec<SignedSource>,
    pub grant_uses: usize,
    pub converts: bool,
    pub total_exposure: U256,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): one signed source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedSource {
    pub wallet: WalletId,
    pub hold_cap: U256,
    pub debit_cap: U256,
    pub fee_permitted: bool,
    pub resources: usize,
}

impl SignedIntent {
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7).
    fn read(intent: &PhloFundingIntentV3<'_>) -> Self {
        let mut sources = Vec::with_capacity(intent.base.sources.len());
        for source in &intent.base.sources {
            sources.push(SignedSource {
                wallet: source.custody().to_vec(),
                hold_cap: source.hold_cap(),
                debit_cap: source.debit_cap(),
                fee_permitted: source.fee_permitted(),
                resources: source.resources().len(),
            });
        }
        SignedIntent {
            sources,
            grant_uses: intent.grant_uses.len(),
            converts: !matches!(intent.conversion, PhloConversionCompositionV3::NoConversion),
            total_exposure: intent.base.total_exposure,
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the signed data that
    /// the gate admits: no grant use (B2), no conversion (B3), no fee and no resource on any
    /// source (Q6), at least one source, and an exposure that covers the signed limit at the
    /// signed price with no fee on v6 (`check_offer_terms`, acceptance.rs).
    fn plain(&self, phlo_limit: i64, phlo_price: U256) -> bool {
        let ceiling = u64::try_from(phlo_limit)
            .ok()
            .and_then(|limit| phlo_price.mul_u64(limit));
        self.grant_uses == 0
            && !self.converts
            && !self.sources.is_empty()
            && self
                .sources
                .iter()
                .all(|source| !source.fee_permitted && source.resources == 0)
            && ceiling.is_some_and(|ceiling| ceiling <= self.total_exposure)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): B1 (Q6, exact). The
    /// signed sources are the paying wallets, and each paying wallet's need is within its
    /// source's hold cap and debit cap. The decoder refuses a repeated custody, and the paying
    /// wallets are distinct, so equal counts and one source for each need make the two sets
    /// equal.
    fn covers(&self, needs: &[(WalletOwner, RevAmount)]) -> bool {
        self.sources.len() == needs.len()
            && needs.iter().all(|(owner, need)| {
                let wallet = wallet_channel_id(owner);
                self.sources.iter().any(|source| {
                    source.wallet == wallet && *need <= source.hold_cap && *need <= source.debit_cap
                })
            })
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the intent decodes with the
/// limits of `meter::classify`, and an allocation failure keeps its classification there.
fn funding_intent(signed: &[u8]) -> FundingIntent {
    match PhloFundingIntentV3::decode(signed, candidate_limits().funding) {
        Ok(intent) => FundingIntent::Signed(SignedIntent::read(&intent)),
        Err(error) => match intent_allocation(&error) {
            true => FundingIntent::AllocationFailed,
            false => FundingIntent::Undecodable,
        },
    }
}

impl GateInput {
    pub fn with_prior(mut self, prior: Option<&super::record::PriorStatus>) -> Self {
        self.prior = prior.map(|status| match status {
            super::record::PriorStatus::Included => Refusal::AlreadyIncluded,
            super::record::PriorStatus::Discarded => Refusal::Discarded,
        });
        self
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G9): the commented
    // `GateInput::from_deploy`, which read Greg's cosignatures (`Cosignature::verified_cosigners`),
    // which are not adopted; `from_envelope` reads the v6.1 envelope. Restore:
    // sed -n '183,214p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__v6__gate.rs
    pub fn from_envelope(
        envelope: &DeployEnvelope,
        named: Vec<WalletOwner>,
    ) -> Result<Self, CasperError> {
        let refused = |reason: &str| CasperError::RuntimeError(reason.to_string());
        let DeployEnvelopeRef::OfferedFunded(signed) = envelope.view() else {
            return Err(refused(
                "a protocol-6 envelope must use the offered-funded authorization",
            ));
        };
        let DeployLookupId::V6(deploy_id) = envelope.identity() else {
            return Err(refused(
                "a protocol-6 envelope must carry a DeployIdV6 identity",
            ));
        };
        let mut signers = Vec::with_capacity(envelope.signers().len());
        for member in envelope
            .signers()
            .iter()
            .filter(|member| !member.sig.is_empty())
        {
            match member.scheme_id_v61() {
                Ok(1 | 2) => {}
                _ => {
                    return Err(refused(
                        "a protocol-6 signer must use an active secp256k1 scheme",
                    ))
                }
            }
            signers.push(
                WalletOwner::from_public_key(&member.pk)
                    .map_err(|e| CasperError::RuntimeError(e.to_string()))?,
            );
        }
        signers.sort_by_cached_key(WalletOwner::canonical_bytes);
        signers.dedup();
        let deployer = match signers.as_slice() {
            [] => return Err(refused("a protocol-6 envelope selects no signer")),
            [single] => single.clone(),
            _ => WalletOwner::compound(signers.clone())
                .map_err(|e| CasperError::RuntimeError(e.to_string()))?,
        };
        Ok(GateInput {
            deploy_id: *deploy_id,
            deployer,
            named,
            signers,
            cosignatures_valid: signed.validate_envelope().is_ok(),
            joint: Vec::new(),
            sealed: Vec::new(),
            bare_stack: false,
            phlo_limit: signed.data.phlo_limit(),
            phlo_price: signed.data.phlo_price(),
            prior: None,
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): an envelope
            // that `meter::classify` has not estimated commits its signed limit, as
            // PhloLimitDemand does. It was:
            // static_bound: None,
            demand: EnvelopeDemand::Estimated(LaneDemand::without_estimate(
                funding_sig(signed).lane_hash(),
            )),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7).
            intent: funding_intent(signed.data.funding_intent()),
        })
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): `with_demand` takes
    // the place of the static bound. It was:
    // pub fn with_static_bound(mut self, bound: Option<u64>) -> Self {
    //     self.static_bound = bound;
    //     self
    // }
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the demand that
    // `meter::classify` gives (S1).
    pub fn with_demand(mut self, demand: EnvelopeDemand) -> Self {
        self.demand = demand;
        self
    }

    pub fn signers(&self) -> Vec<WalletOwner> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): the selected members;
        // a compound deployer is their compound, not an extra member.
        // std::iter::once(self.deployer.clone())
        //     .chain(self.cosigners.iter().cloned())
        //     .collect()
        self.signers.clone()
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4; report 2, section A.1): a
    /// term that names no seal is paid as if it named the deployer, so a compound deployer
    /// expands to its components unless its joint wallet holds REV (F:297; Decision 43).
    pub fn effective_named(&self) -> Vec<WalletOwner> {
        match self.named.is_empty() {
            true => vec![self.deployer.clone()],
            false => self.named.clone(),
        }
    }

    fn expanded(&self, owner: &WalletOwner) -> Vec<WalletOwner> {
        paying_owners(owner, std::slice::from_ref(owner), &self.joint)
    }

    pub fn with_sealed(mut self, sealed: Vec<WalletOwner>) -> Self {
        self.sealed = sealed;
        self
    }

    pub fn with_bare_stack(mut self, bare_stack: bool) -> Self {
        self.bare_stack = bare_stack;
        self
    }

    pub fn paying_wallets(&self) -> Vec<WalletOwner> {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4; report 2, section A.1):
        // an empty named set pays as the deployer, expanded as a named compound is, and a
        // compound deployer that pays for its stacks pays through its components.
        // let mut owners = if self.named.is_empty() && !self.sealed.is_empty() {
        //     Vec::new()
        // } else {
        //     paying_owners(&self.deployer, &self.named, &self.joint)
        // };
        // for owner in &self.sealed {
        //     if !owners.contains(owner) {
        //         owners.push(owner.clone());
        //     }
        // }
        // let self_sealed = self.named.is_empty() && !self.sealed.is_empty();
        // if (self.bare_stack || !self_sealed) && !owners.contains(&self.deployer) {
        //     owners.push(self.deployer.clone());
        // }
        // owners.sort_by_cached_key(WalletOwner::canonical_bytes);
        // owners
        let self_sealed = self.named.is_empty() && !self.sealed.is_empty();
        let mut owners = match self_sealed {
            true => Vec::with_capacity(self.sealed.len() + self.signers.len()),
            false => paying_owners(&self.deployer, &self.effective_named(), &self.joint),
        };
        for owner in &self.sealed {
            if !owners.contains(owner) {
                owners.push(owner.clone());
            }
        }
        if self.bare_stack || !self_sealed {
            for owner in self.expanded(&self.deployer) {
                if !owners.contains(&owner) {
                    owners.push(owner);
                }
            }
        }
        owners.sort_by_cached_key(WalletOwner::canonical_bytes);
        owners
    }
}

pub fn resolve_joint_wallets<R: WalletReader>(
    reader: &R,
    inputs: &mut [GateInput],
) -> Result<(), CasperError> {
    for input in inputs.iter_mut() {
        let mut joint = Vec::new();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the named set
        // includes a compound deployer that the term does not name, and a balance is a U256.
        // for owner in &input.named {
        //     if matches!(owner, WalletOwner::Compound(_))
        //         && !joint.contains(owner)
        //         && reader.balance(owner)? > 0
        //     {
        //         joint.push(owner.clone());
        //     }
        // }
        let mut candidates = input.effective_named();
        if !candidates.contains(&input.deployer) {
            candidates.push(input.deployer.clone());
        }
        for owner in candidates {
            if matches!(owner, WalletOwner::Compound(_))
                && !joint.contains(&owner)
                && !reader.balance(&owner)?.is_zero()
            {
                joint.push(owner);
            }
        }
        input.joint = joint;
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    ForeignSignature,
    InvalidTerms,
    Overflow,
    InsufficientFunds {
        wallet: WalletId,
        need: RevAmount,
        have: RevAmount,
    },
    AlreadyIncluded,
    Discarded,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Admitted,
    Refused(Refusal),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commitment {
    pub wallet: WalletId,
    pub amount: RevAmount,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateEntry {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): an entry is keyed by the
    // envelope's DeployIdV6.
    // pub envelope_sig: Bytes,
    pub deploy_id: DeployIdV6,
    pub delta: u64,
    pub verdict: Verdict,
    pub commitments: Vec<Commitment>,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3): a token amount on the wire is a
/// fixed 32-byte big-endian word (note 30673, R6).
pub fn amount_bytes(amount: U256) -> Bytes { Bytes::copy_from_slice(&amount.to_be_bytes()) }

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3): decodes a 32-byte big-endian
/// token amount; any other length is refused.
pub fn amount_from_bytes(bytes: &[u8], what: &str) -> Result<U256, String> {
    let word: [u8; 32] = bytes
        .try_into()
        .map_err(|_| format!("{what} must be a 32-byte big-endian token amount"))?;
    Ok(U256::from_be_bytes(word))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 4): decodes the DeployIdV6 key of a
/// recorded entry.
pub fn deploy_id_from_bytes(bytes: &[u8]) -> Result<DeployIdV6, String> {
    DeployIdV6::try_from(bytes).map_err(|_| "a recorded deploy id must be 32 bytes".to_string())
}

impl GateEntry {
    pub fn admitted(&self) -> bool { self.verdict == Verdict::Admitted }

    pub fn to_proto(&self) -> GateEntryProto {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the key is the
        // DeployIdV6, and the need and the balance are 32-byte token amounts that only an
        // InsufficientFunds verdict carries.
        // let (verdict, wallet, need, have) = match &self.verdict {
        //     Verdict::Admitted => (VERDICT_ADMITTED, Bytes::new(), 0, 0),
        //     Verdict::Refused(Refusal::ForeignSignature) => {
        //         (VERDICT_FOREIGN_SIGNATURE, Bytes::new(), 0, 0)
        //     }
        //     Verdict::Refused(Refusal::InvalidTerms) => (VERDICT_INVALID_TERMS, Bytes::new(), 0, 0),
        //     Verdict::Refused(Refusal::Overflow) => (VERDICT_OVERFLOW, Bytes::new(), 0, 0),
        //     Verdict::Refused(Refusal::AlreadyIncluded) => {
        //         (VERDICT_ALREADY_INCLUDED, Bytes::new(), 0, 0)
        //     }
        //     Verdict::Refused(Refusal::Discarded) => (VERDICT_DISCARDED, Bytes::new(), 0, 0),
        //     Verdict::Refused(Refusal::InsufficientFunds { wallet, need, have }) => (
        //         VERDICT_INSUFFICIENT_FUNDS,
        //         Bytes::copy_from_slice(wallet),
        //         *need,
        //         *have,
        //     ),
        // };
        // GateEntryProto {
        //     envelope_sig: self.envelope_sig.clone(),
        //     delta: self.delta,
        //     verdict,
        //     wallet,
        //     need,
        //     have,
        //     commitments: self
        //         .commitments
        //         .iter()
        //         .map(|c| CommitmentProto {
        //             wallet: Bytes::copy_from_slice(&c.wallet),
        //             amount: c.amount,
        //         })
        //         .collect(),
        // }
        let (verdict, wallet, need, have) = match &self.verdict {
            Verdict::Admitted => (VERDICT_ADMITTED, Bytes::new(), Bytes::new(), Bytes::new()),
            Verdict::Refused(Refusal::ForeignSignature) => (
                VERDICT_FOREIGN_SIGNATURE,
                Bytes::new(),
                Bytes::new(),
                Bytes::new(),
            ),
            Verdict::Refused(Refusal::InvalidTerms) => (
                VERDICT_INVALID_TERMS,
                Bytes::new(),
                Bytes::new(),
                Bytes::new(),
            ),
            Verdict::Refused(Refusal::Overflow) => {
                (VERDICT_OVERFLOW, Bytes::new(), Bytes::new(), Bytes::new())
            }
            Verdict::Refused(Refusal::AlreadyIncluded) => (
                VERDICT_ALREADY_INCLUDED,
                Bytes::new(),
                Bytes::new(),
                Bytes::new(),
            ),
            Verdict::Refused(Refusal::Discarded) => {
                (VERDICT_DISCARDED, Bytes::new(), Bytes::new(), Bytes::new())
            }
            Verdict::Refused(Refusal::InsufficientFunds { wallet, need, have }) => (
                VERDICT_INSUFFICIENT_FUNDS,
                Bytes::copy_from_slice(wallet),
                amount_bytes(*need),
                amount_bytes(*have),
            ),
        };
        GateEntryProto {
            deploy_id: Bytes::copy_from_slice(self.deploy_id.as_ref()),
            delta: self.delta,
            verdict,
            wallet,
            need,
            have,
            commitments: self
                .commitments
                .iter()
                .map(|c| CommitmentProto {
                    wallet: Bytes::copy_from_slice(&c.wallet),
                    amount: amount_bytes(c.amount),
                })
                .collect(),
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the key decodes as a
    // DeployIdV6, the amounts as 32-byte token amounts, and a verdict other than
    // InsufficientFunds carries no amount.
    // pub fn from_proto(proto: GateEntryProto) -> Result<Self, String> {
    //     let verdict = match proto.verdict {
    //         VERDICT_ADMITTED => Verdict::Admitted,
    //         VERDICT_FOREIGN_SIGNATURE => Verdict::Refused(Refusal::ForeignSignature),
    //         VERDICT_INVALID_TERMS => Verdict::Refused(Refusal::InvalidTerms),
    //         VERDICT_OVERFLOW => Verdict::Refused(Refusal::Overflow),
    //         VERDICT_ALREADY_INCLUDED => Verdict::Refused(Refusal::AlreadyIncluded),
    //         VERDICT_DISCARDED => Verdict::Refused(Refusal::Discarded),
    //         VERDICT_INSUFFICIENT_FUNDS => Verdict::Refused(Refusal::InsufficientFunds {
    //             wallet: proto.wallet.to_vec(),
    //             need: proto.need,
    //             have: proto.have,
    //         }),
    //         other => return Err(format!("unknown gate verdict {other}")),
    //     };
    //     if verdict != Verdict::Admitted && !proto.commitments.is_empty() {
    //         return Err("a refused envelope carries no commitment".to_string());
    //     }
    //     Ok(GateEntry {
    //         envelope_sig: proto.envelope_sig,
    //         delta: proto.delta,
    //         verdict,
    //         commitments: proto
    //             .commitments
    //             .into_iter()
    //             .map(|c| Commitment {
    //                 wallet: c.wallet.to_vec(),
    //                 amount: c.amount,
    //             })
    //             .collect(),
    //     })
    // }
    pub fn from_proto(proto: GateEntryProto) -> Result<Self, String> {
        let no_amounts = |proto: &GateEntryProto| {
            if proto.need.is_empty() && proto.have.is_empty() {
                Ok(())
            } else {
                Err("only an InsufficientFunds verdict carries amounts".to_string())
            }
        };
        let verdict = match proto.verdict {
            VERDICT_INSUFFICIENT_FUNDS => Verdict::Refused(Refusal::InsufficientFunds {
                wallet: proto.wallet.to_vec(),
                need: amount_from_bytes(&proto.need, "a gate need")?,
                have: amount_from_bytes(&proto.have, "a gate balance")?,
            }),
            VERDICT_ADMITTED => no_amounts(&proto).map(|()| Verdict::Admitted)?,
            VERDICT_FOREIGN_SIGNATURE => {
                no_amounts(&proto).map(|()| Verdict::Refused(Refusal::ForeignSignature))?
            }
            VERDICT_INVALID_TERMS => {
                no_amounts(&proto).map(|()| Verdict::Refused(Refusal::InvalidTerms))?
            }
            VERDICT_OVERFLOW => no_amounts(&proto).map(|()| Verdict::Refused(Refusal::Overflow))?,
            VERDICT_ALREADY_INCLUDED => {
                no_amounts(&proto).map(|()| Verdict::Refused(Refusal::AlreadyIncluded))?
            }
            VERDICT_DISCARDED => {
                no_amounts(&proto).map(|()| Verdict::Refused(Refusal::Discarded))?
            }
            other => return Err(format!("unknown gate verdict {other}")),
        };
        if verdict != Verdict::Admitted && !proto.commitments.is_empty() {
            return Err("a refused envelope carries no commitment".to_string());
        }
        let mut commitments = Vec::with_capacity(proto.commitments.len());
        for c in proto.commitments {
            commitments.push(Commitment {
                wallet: c.wallet.to_vec(),
                amount: amount_from_bytes(&c.amount, "a commitment")?,
            });
        }
        Ok(GateEntry {
            deploy_id: deploy_id_from_bytes(&proto.deploy_id)?,
            delta: proto.delta,
            verdict,
            commitments,
        })
    }
}

const VERDICT_ADMITTED: u32 = 0;
const VERDICT_FOREIGN_SIGNATURE: u32 = 1;
const VERDICT_INVALID_TERMS: u32 = 2;
const VERDICT_OVERFLOW: u32 = 3;
const VERDICT_INSUFFICIENT_FUNDS: u32 = 4;
const VERDICT_ALREADY_INCLUDED: u32 = 5;
const VERDICT_DISCARDED: u32 = 6;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; report 2, section A.3): the
// amount is a 32-byte big-endian token amount under a new tag, and tag 2 is reserved.
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct CommitmentProto {
    #[prost(bytes = "bytes", tag = "1")]
    pub wallet: Bytes,
    // #[prost(uint64, tag = "2")]
    // pub amount: u64,
    #[prost(bytes = "bytes", tag = "3")]
    pub amount: Bytes,
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4; report 2, section A.3):
// tag 1 holds the 32-byte DeployIdV6; need and have are 32-byte big-endian token amounts under
// tags 8 and 9, and tags 5 and 6 are reserved.
#[derive(Clone, PartialEq, ::prost::Message)]
pub struct GateEntryProto {
    // #[prost(bytes = "bytes", tag = "1")]
    // pub envelope_sig: Bytes,
    #[prost(bytes = "bytes", tag = "1")]
    pub deploy_id: Bytes,
    #[prost(uint64, tag = "2")]
    pub delta: u64,
    #[prost(uint32, tag = "3")]
    pub verdict: u32,
    #[prost(bytes = "bytes", tag = "4")]
    pub wallet: Bytes,
    // #[prost(uint64, tag = "5")]
    // pub need: u64,
    // #[prost(uint64, tag = "6")]
    // pub have: u64,
    #[prost(bytes = "bytes", tag = "8")]
    pub need: Bytes,
    #[prost(bytes = "bytes", tag = "9")]
    pub have: Bytes,
    #[prost(message, repeated, tag = "7")]
    pub commitments: Vec<CommitmentProto>,
}

pub trait Demand {
    fn delta(&self, input: &GateInput) -> Option<u64>;
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the part of Δ that one
    // paying wallet commits (S2; note 30673 Q3/Q4).
    fn share(&self, input: &GateInput, wallet: &WalletOwner, delta: u64) -> u64;
}

pub struct PhloLimitDemand;

impl Demand for PhloLimitDemand {
    fn delta(&self, input: &GateInput) -> Option<u64> { u64::try_from(input.phlo_limit).ok() }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): each payer commits Δ,
    // as before.
    fn share(&self, _input: &GateInput, _wallet: &WalletOwner, delta: u64) -> u64 { delta }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): LaneBoundDemand reads the
// branch's estimate in place of Greg's static bound (S1, S2). It was:
// pub struct BoundDemand;
//
// impl Demand for BoundDemand {
//     fn delta(&self, input: &GateInput) -> Option<u64> {
//         let limit = u64::try_from(input.phlo_limit).ok()?;
//         Some(input.static_bound.map_or(limit, |bound| bound.min(limit)))
//     }
// }

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): Δ is the smaller of the
// estimate's bound and the signed limit, or the limit when the estimate is incomplete, and an
// envelope whose terms do not parse or do not check has no Δ (S1). A complete estimate gives
// each paying wallet its share of the lanes that it pays (S2).
pub struct LaneBoundDemand;

impl Demand for LaneBoundDemand {
    fn delta(&self, input: &GateInput) -> Option<u64> {
        match &input.demand {
            EnvelopeDemand::Estimated(demand) => demand.delta(input, &input.paying_wallets()),
            EnvelopeDemand::Unparsed | EnvelopeDemand::InvalidTerms => None,
        }
    }

    fn share(&self, input: &GateInput, wallet: &WalletOwner, delta: u64) -> u64 {
        match &input.demand {
            EnvelopeDemand::Estimated(demand) => {
                demand.share(input, &input.paying_wallets(), wallet, delta)
            }
            EnvelopeDemand::Unparsed | EnvelopeDemand::InvalidTerms => delta,
        }
    }
}

pub trait WalletReader {
    fn balance(&self, owner: &WalletOwner) -> Result<RevAmount, CasperError>;
}

pub struct StoreReader {
    stacks: RevStacks,
}

impl StoreReader {
    pub fn new(store: Arc<dyn CellStore>) -> Self {
        StoreReader {
            stacks: RevStacks::new(store),
        }
    }

    pub async fn at(
        runtime_manager: &RuntimeManager,
        pre_root: &StateHash,
    ) -> Result<Self, CasperError> {
        let mut runtime = runtime_manager.spawn_runtime().await?;
        runtime
            .reset(&Blake2b256Hash::from_bytes_prost(pre_root))
            .await?;
        let store = runtime.reducer.space.hot_store().ok_or_else(|| {
            CasperError::RuntimeError("the runtime's space has no native REV layer".to_string())
        })?;
        Ok(Self::new(Arc::new(HotStoreCells(store))))
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 11; step 5): the balance of a token
    // kind at the pre-state, which the Decision 49 room reads for a kind other than REV
    // (section 4).
    pub fn kind_balance(
        &self,
        owner: &WalletOwner,
        kind: &TokenKind,
    ) -> Result<RevAmount, CasperError> {
        self.stacks
            .of_kind(kind)
            .balance(owner)
            .map_err(|e| CasperError::RuntimeError(e.to_string()))
    }
}

impl WalletReader for StoreReader {
    fn balance(&self, owner: &WalletOwner) -> Result<RevAmount, CasperError> {
        self.stacks
            .balance(owner)
            .map_err(|e| CasperError::RuntimeError(e.to_string()))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CommitmentTable {
    committed: BTreeMap<WalletId, RevAmount>,
}

impl CommitmentTable {
    pub fn from_committed(committed: BTreeMap<WalletId, RevAmount>) -> Self {
        CommitmentTable { committed }
    }

    pub fn committed(&self, wallet: &[u8]) -> RevAmount {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): amounts are U256.
        // self.committed.get(wallet).copied().unwrap_or(0)
        self.committed.get(wallet).copied().unwrap_or(U256::ZERO)
    }

    pub fn wallets(&self) -> impl Iterator<Item = (&WalletId, &RevAmount)> { self.committed.iter() }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; report 2, section A.2): the
    // sum is checked. First-come keeps it within the wallet's balance, so the error is a
    // defense.
    // fn add(&mut self, commitments: &[Commitment]) {
    //     for c in commitments {
    //         *self.committed.entry(c.wallet.clone()).or_insert(0) += c.amount;
    //     }
    // }
    fn add(&mut self, commitments: &[Commitment]) -> Result<(), CasperError> {
        for c in commitments {
            let committed = self.committed.entry(c.wallet.clone()).or_insert(U256::ZERO);
            *committed = committed.checked_add(c.amount).ok_or_else(|| {
                CasperError::RuntimeError(
                    "the commitments on a wallet pass the token range".to_string(),
                )
            })?;
        }
        Ok(())
    }
}

pub struct Gate<'a, R: WalletReader, D: Demand> {
    reader: &'a R,
    demand: &'a D,
    balances: HashMap<WalletId, RevAmount>,
    table: CommitmentTable,
    entries: Vec<GateEntry>,
}

impl<'a, R: WalletReader, D: Demand> Gate<'a, R, D> {
    pub fn new(reader: &'a R, demand: &'a D) -> Self {
        Gate {
            reader,
            demand,
            balances: HashMap::new(),
            table: CommitmentTable::default(),
            entries: Vec::new(),
        }
    }

    pub fn admit(&mut self, input: &GateInput) -> Result<&GateEntry, CasperError> {
        let entry = self.decide(input)?;
        if entry.admitted() {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): the add is checked.
            // self.table.add(&entry.commitments);
            self.table.add(&entry.commitments)?;
        }
        self.entries.push(entry);
        Ok(self.entries.last().expect("an entry was pushed"))
    }

    pub fn finish(self) -> GateOutcome {
        GateOutcome {
            entries: self.entries,
            table: self.table,
        }
    }

    fn decide(&mut self, input: &GateInput) -> Result<GateEntry, CasperError> {
        let refuse = |delta: u64, refusal: Refusal| GateEntry {
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4): keyed by DeployIdV6.
            // envelope_sig: input.envelope_sig.clone(),
            deploy_id: input.deploy_id,
            delta,
            verdict: Verdict::Refused(refusal),
            commitments: Vec::new(),
        };
        if let Some(prior) = &input.prior {
            return Ok(refuse(0, prior.clone()));
        }
        if !input.cosignatures_valid {
            return Ok(refuse(0, Refusal::InvalidTerms));
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): a term that does not
        // parse, or terms that do not check, are refused before any commitment (S1).
        if let EnvelopeDemand::Unparsed | EnvelopeDemand::InvalidTerms = input.demand {
            return Ok(refuse(0, Refusal::InvalidTerms));
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the signed data of
        // the funding intent is checked before any commitment, and an allocation failure is an
        // error, not a refusal (F11).
        let intent = match &input.intent {
            FundingIntent::Signed(intent) => Some(intent),
            FundingIntent::Undecodable => return Ok(refuse(0, Refusal::InvalidTerms)),
            FundingIntent::AllocationFailed => {
                return Err(CasperError::RuntimeError(
                    "the gate could not allocate the signed funding intent".into(),
                ))
            }
            #[cfg(any(test, feature = "test-utils"))]
            FundingIntent::Exact => None,
        };
        if intent.is_some_and(|intent| !intent.plain(input.phlo_limit, input.phlo_price)) {
            return Ok(refuse(0, Refusal::InvalidTerms));
        }
        let signers = input.signers();
        if input.named.iter().any(|s| !admissible(s, &signers)) {
            return Ok(refuse(0, Refusal::ForeignSignature));
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; report 2, section A.2):
        // the signed price is already a U256 token amount, so the conversion and its
        // InvalidTerms refusal go, and the need is the checked product in the token range.
        // let Ok(price) = u64::try_from(&input.phlo_price) else {
        //     return Ok(refuse(0, Refusal::InvalidTerms));
        // };
        let price = input.phlo_price;
        let Some(delta) = self.demand.delta(input) else {
            return Ok(refuse(0, Refusal::InvalidTerms));
        };
        if i64::try_from(delta).map_or(true, |d| d > input.phlo_limit) {
            return Ok(refuse(delta, Refusal::InvalidTerms));
        }
        // let Some(need) = delta.checked_mul(price) else {
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): each paying wallet
        // needs its share of Δ at the signed price, and each need is a separate checked product
        // (S2). The lines were:
        // let Some(need) = price.mul_u64(delta) else {
        //     return Ok(refuse(delta, Refusal::Overflow));
        // };
        // let payers = input.paying_wallets();
        // let mut commitments = Vec::with_capacity(payers.len());
        // for owner in payers {
        let payers = input.paying_wallets();
        let mut needs = Vec::with_capacity(payers.len());
        for owner in payers {
            let Some(need) = price.mul_u64(self.demand.share(input, &owner, delta)) else {
                return Ok(refuse(delta, Refusal::Overflow));
            };
            needs.push((owner, need));
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): B1, decided before
        // any balance is read.
        if intent.is_some_and(|intent| !intent.covers(&needs)) {
            return Ok(refuse(delta, Refusal::InvalidTerms));
        }
        let mut commitments = Vec::with_capacity(needs.len());
        for (owner, need) in needs {
            let wallet = wallet_channel_id(&owner);
            let balance = self.balance(&wallet, &owner)?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): `monus` is the
            // U256 form of the saturating subtraction.
            // let have = balance.saturating_sub(self.table.committed(&wallet));
            let have = balance.monus(self.table.committed(&wallet));
            if have < need {
                return Ok(refuse(delta, Refusal::InsufficientFunds {
                    wallet,
                    need,
                    have,
                }));
            }
            // if need > 0 {
            if !need.is_zero() {
                commitments.push(Commitment {
                    wallet,
                    amount: need,
                });
            }
        }
        Ok(GateEntry {
            // envelope_sig: input.envelope_sig.clone(),
            deploy_id: input.deploy_id,
            delta,
            verdict: Verdict::Admitted,
            commitments,
        })
    }

    fn balance(
        &mut self,
        wallet: &WalletId,
        owner: &WalletOwner,
    ) -> Result<RevAmount, CasperError> {
        if let Some(b) = self.balances.get(wallet) {
            return Ok(*b);
        }
        let b = self.reader.balance(owner)?;
        self.balances.insert(wallet.clone(), b);
        Ok(b)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GateOutcome {
    pub entries: Vec<GateEntry>,
    pub table: CommitmentTable,
}

impl GateOutcome {
    pub fn admitted(&self) -> Vec<bool> { self.entries.iter().map(GateEntry::admitted).collect() }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3; report 2, section A.2): the
    // sum is checked, and an overflow gives None.
    // pub fn committed_through(&self, position: usize, wallet: &[u8]) -> RevAmount {
    //     self.entries
    //         .iter()
    //         .take(position.saturating_add(1))
    //         .flat_map(|e| e.commitments.iter())
    //         .filter(|c| c.wallet == wallet)
    //         .map(|c| c.amount)
    //         .sum()
    // }
    pub fn committed_through(&self, position: usize, wallet: &[u8]) -> Option<RevAmount> {
        self.entries
            .iter()
            .take(position.saturating_add(1))
            .flat_map(|e| e.commitments.iter())
            .filter(|c| c.wallet == wallet)
            .try_fold(U256::ZERO, |sum, c| sum.checked_add(c.amount))
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): checked, as above.
    // pub fn visible_balance(
    //     &self,
    //     pre_balance: RevAmount,
    //     position: usize,
    //     wallet: &[u8],
    // ) -> RevAmount {
    //     pre_balance.saturating_sub(self.committed_through(position, wallet))
    // }
    pub fn visible_balance(
        &self,
        pre_balance: RevAmount,
        position: usize,
        wallet: &[u8],
    ) -> Option<RevAmount> {
        self.committed_through(position, wallet)
            .map(|committed| pre_balance.monus(committed))
    }
}

pub fn gate_block<R: WalletReader, D: Demand>(
    reader: &R,
    demand: &D,
    inputs: &[GateInput],
) -> Result<GateOutcome, CasperError> {
    let mut gate = Gate::new(reader, demand);
    for input in inputs {
        gate.admit(input)?;
    }
    Ok(gate.finish())
}

pub fn check_recorded<R: WalletReader, D: Demand>(
    reader: &R,
    demand: &D,
    inputs: &[GateInput],
    recorded: &[GateEntry],
) -> Result<GateOutcome, String> {
    let outcome = gate_block(reader, demand, inputs).map_err(|e| e.to_string())?;
    if outcome.entries.len() != recorded.len() {
        return Err(format!(
            "the record holds {} gate entries for {} envelopes",
            recorded.len(),
            outcome.entries.len()
        ));
    }
    for (i, (got, want)) in outcome.entries.iter().zip(recorded).enumerate() {
        if got != want {
            return Err(format!("gate entry {i} differs from the record"));
        }
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 3 and 4): the tests key
    // entries by DeployIdV6 and state amounts as U256. A negative price cannot be signed, and a
    // price above u64 is a valid token amount, so the two tests that relied on them are
    // replaced below, and the M5 counterparts are added.
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use proptest::prelude::*;

    use super::*;

    struct MapReader(HashMap<WalletId, RevAmount>);

    impl WalletReader for MapReader {
        fn balance(&self, owner: &WalletOwner) -> Result<RevAmount, CasperError> {
            Ok(self
                .0
                .get(&wallet_channel_id(owner))
                .copied()
                .unwrap_or(U256::ZERO))
        }
    }

    fn owners(n: usize) -> Vec<WalletOwner> {
        (0..n)
            .map(|_| {
                WalletOwner::from_public_key(&Secp256k1.new_key_pair().1)
                    .expect("a secp256k1 key names a wallet")
            })
            .collect()
    }

    fn deploy_id(i: usize) -> DeployIdV6 {
        let mut id = [0u8; 32];
        id[24..].copy_from_slice(&(i as u64).to_be_bytes());
        DeployIdV6::try_from(id.as_slice()).expect("a 32-byte deploy id")
    }

    fn amount(value: u64) -> U256 { U256::from_u64(value) }

    fn input(deployer: &WalletOwner, limit: i64, price: U256, i: usize) -> GateInput {
        GateInput {
            deploy_id: deploy_id(i),
            deployer: deployer.clone(),
            named: Vec::new(),
            phlo_limit: limit,
            phlo_price: price,
            cosignatures_valid: true,
            signers: vec![deployer.clone()],
            joint: Vec::new(),
            sealed: Vec::new(),
            bare_stack: false,
            prior: None,
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the input holds
            // an estimate without a bound, which commits the signed limit. It was:
            // static_bound: None,
            demand: EnvelopeDemand::Estimated(LaneDemand::without_estimate([0; 32])),
            // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the sources are
            // the paying wallets and the caps cover every need.
            intent: FundingIntent::Exact,
        }
    }

    fn reader(owners: &[WalletOwner], balances: &[RevAmount]) -> MapReader {
        MapReader(
            owners
                .iter()
                .zip(balances)
                .map(|(o, b)| (wallet_channel_id(o), *b))
                .collect(),
        )
    }

    #[test]
    fn a_self_sealed_envelope_is_paid_by_its_process_wallet_alone() {
        let os = owners(2);
        let r = reader(&os, &[amount(0), amount(1_000)]);
        let sealed = input(&os[0], 100, amount(4), 0).with_sealed(vec![os[1].clone()]);
        assert_eq!(sealed.paying_wallets(), vec![os[1].clone()]);
        let out = gate_block(&r, &PhloLimitDemand, &[sealed]).expect("the gate runs");
        assert_eq!(out.admitted(), vec![true]);
        assert_eq!(out.table.committed(&wallet_channel_id(&os[1])), amount(400));
        assert_eq!(out.table.committed(&wallet_channel_id(&os[0])), amount(0));
    }

    #[test]
    fn later_envelopes_see_earlier_commitments() {
        let os = owners(1);
        let r = reader(&os, &[amount(1_000)]);
        let inputs: Vec<_> = (0..3).map(|i| input(&os[0], 100, amount(4), i)).collect();
        let out = gate_block(&r, &PhloLimitDemand, &inputs).expect("the gate runs");
        assert_eq!(out.admitted(), vec![true, true, false]);
        let w = wallet_channel_id(&os[0]);
        assert_eq!(out.table.committed(&w), amount(800));
        assert_eq!(
            out.entries[2].verdict,
            Verdict::Refused(Refusal::InsufficientFunds {
                wallet: w.clone(),
                need: amount(400),
                have: amount(200)
            })
        );
        assert_eq!(out.visible_balance(amount(1_000), 0, &w), Some(amount(600)));
        assert_eq!(out.visible_balance(amount(1_000), 2, &w), Some(amount(200)));
    }

    #[test]
    fn a_term_naming_another_signature_is_refused() {
        let os = owners(2);
        let r = reader(&os, &[amount(1_000), amount(1_000)]);
        let mut foreign = input(&os[0], 10, amount(1), 0);
        foreign.named = vec![os[0].clone(), os[1].clone()];
        let mut own = input(&os[0], 10, amount(1), 1);
        own.named = vec![os[0].clone()];
        let out = gate_block(&r, &PhloLimitDemand, &[foreign, own]).expect("the gate runs");
        assert_eq!(
            out.entries[0].verdict,
            Verdict::Refused(Refusal::ForeignSignature)
        );
        assert!(out.entries[0].commitments.is_empty());
        assert!(out.entries[1].admitted());
    }

    #[test]
    fn invalid_terms_and_overflow_are_refused() {
        let os = owners(1);
        let r = reader(&os, &[U256::MAX]);
        let out = gate_block(&r, &PhloLimitDemand, &[
            input(&os[0], -1, amount(1), 0),
            input(&os[0], 2, U256::MAX, 2),
            input(&os[0], 5, amount(0), 3),
        ])
        .expect("the gate runs");
        assert_eq!(
            out.entries[0].verdict,
            Verdict::Refused(Refusal::InvalidTerms)
        );
        assert_eq!(out.entries[1].verdict, Verdict::Refused(Refusal::Overflow));
        assert!(out.entries[1].commitments.is_empty());
        assert!(out.entries[2].admitted());
        assert!(out.entries[2].commitments.is_empty());
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3): a price above u64 is a
    // valid token amount, so it is no longer refused as invalid terms. The test that follows
    // replaces this one.
    // #[test]
    // fn an_unrepresentable_u256_price_is_refused_without_charging() {
    //     let os = owners(1);
    //     let r = reader(&os, &[1_000]);
    //     let mut envelope = input(&os[0], 1, 1, 0);
    //     envelope.phlo_price = num_bigint::BigInt::from(1) << 200usize;
    //     let out = gate_block(&r, &PhloLimitDemand, &[envelope]).unwrap();
    //     assert_eq!(
    //         out.entries[0].verdict,
    //         Verdict::Refused(Refusal::InvalidTerms)
    //     );
    //     assert!(out.entries[0].commitments.is_empty());
    // }
    #[test]
    fn a_price_above_u64_is_gated_on_the_balance_without_charging() {
        let os = owners(1);
        let r = reader(&os, &[amount(1_000)]);
        let price = U256::from_u128(1u128 << 100);
        let out =
            gate_block(&r, &PhloLimitDemand, &[input(&os[0], 1, price, 0)]).expect("the gate runs");
        assert_eq!(
            out.entries[0].verdict,
            Verdict::Refused(Refusal::InsufficientFunds {
                wallet: wallet_channel_id(&os[0]),
                need: price,
                have: amount(1_000),
            })
        );
        assert!(out.entries[0].commitments.is_empty());
    }

    #[test]
    fn a_balance_above_i64_admits_an_envelope_that_it_covers() {
        let os = owners(1);
        let balance = U256::from_u128(u128::from(u64::MAX) * 4);
        let r = reader(&os, &[balance]);
        let price = U256::from_u128(u128::from(u64::MAX));
        let out =
            gate_block(&r, &PhloLimitDemand, &[input(&os[0], 3, price, 0)]).expect("the gate runs");
        assert!(out.entries[0].admitted());
        let need = U256::from_u128(u128::from(u64::MAX) * 3);
        assert_eq!(out.entries[0].commitments[0].amount, need);
        assert_eq!(
            out.visible_balance(balance, 0, &wallet_channel_id(&os[0])),
            Some(U256::from_u128(u128::from(u64::MAX)))
        );
    }

    #[test]
    fn a_product_beyond_the_token_range_is_refused_and_never_wraps() {
        let os = owners(1);
        let r = reader(&os, &[U256::MAX]);
        let half = U256::from_be_bytes({
            let mut word = [0u8; 32];
            word[0] = 0x80;
            word
        });
        let out =
            gate_block(&r, &PhloLimitDemand, &[input(&os[0], 2, half, 0)]).expect("the gate runs");
        assert_eq!(out.entries[0].verdict, Verdict::Refused(Refusal::Overflow));
        assert_eq!(out.table.committed(&wallet_channel_id(&os[0])), U256::ZERO);
    }

    struct Fixed(u64);

    impl Demand for Fixed {
        fn delta(&self, _: &GateInput) -> Option<u64> { Some(self.0) }

        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5).
        fn share(&self, _: &GateInput, _: &WalletOwner, delta: u64) -> u64 { delta }
    }

    #[test]
    fn a_demand_above_the_signed_limit_is_refused() {
        let os = owners(1);
        let r = reader(&os, &[amount(1_000)]);
        let out =
            gate_block(&r, &Fixed(11), &[input(&os[0], 10, amount(1), 0)]).expect("the gate runs");
        assert_eq!(
            out.entries[0].verdict,
            Verdict::Refused(Refusal::InvalidTerms)
        );
        let out =
            gate_block(&r, &Fixed(3), &[input(&os[0], 10, amount(2), 0)]).expect("the gate runs");
        assert_eq!(out.entries[0].commitments[0].amount, amount(6));
    }

    #[test]
    fn replay_checks_the_recorded_entries() {
        let os = owners(1);
        let r = reader(&os, &[amount(500)]);
        let inputs: Vec<_> = (0..2).map(|i| input(&os[0], 100, amount(3), i)).collect();
        let out = gate_block(&r, &PhloLimitDemand, &inputs).expect("the gate runs");
        assert!(check_recorded(&r, &PhloLimitDemand, &inputs, &out.entries).is_ok());
        let mut forged = out.entries.clone();
        forged[1].verdict = Verdict::Admitted;
        forged[1].commitments = vec![Commitment {
            wallet: wallet_channel_id(&os[0]),
            amount: amount(300),
        }];
        assert!(check_recorded(&r, &PhloLimitDemand, &inputs, &forged).is_err());
        assert!(check_recorded(&r, &PhloLimitDemand, &inputs, &out.entries[..1]).is_err());
    }

    #[test]
    fn a_refused_entry_with_a_commitment_does_not_decode() {
        let os = owners(1);
        let r = reader(&os, &[amount(500)]);
        let inputs: Vec<_> = (0..2).map(|i| input(&os[0], 100, amount(3), i)).collect();
        let out = gate_block(&r, &PhloLimitDemand, &inputs).expect("the gate runs");
        for e in &out.entries {
            assert_eq!(
                GateEntry::from_proto(e.to_proto()).expect("an entry round-trips"),
                *e
            );
        }
        let mut bad = out.entries[1].to_proto();
        bad.commitments = out.entries[0].to_proto().commitments;
        assert!(GateEntry::from_proto(bad).is_err());
    }

    #[test]
    fn an_entry_with_a_short_key_or_amount_does_not_decode() {
        let os = owners(1);
        let r = reader(&os, &[amount(500)]);
        let inputs: Vec<_> = (0..2).map(|i| input(&os[0], 100, amount(3), i)).collect();
        let out = gate_block(&r, &PhloLimitDemand, &inputs).expect("the gate runs");
        let mut short_key = out.entries[0].to_proto();
        short_key.deploy_id = Bytes::from_static(b"sig");
        assert!(GateEntry::from_proto(short_key).is_err());
        let mut short_amount = out.entries[0].to_proto();
        short_amount.commitments[0].amount = Bytes::from_static(&[1, 44]);
        assert!(GateEntry::from_proto(short_amount).is_err());
        let mut stray_amount = out.entries[0].to_proto();
        stray_amount.need = amount_bytes(amount(1));
        assert!(GateEntry::from_proto(stray_amount).is_err());
        let refused = out.entries[1].to_proto();
        assert_eq!(refused.need.len(), 32);
        assert_eq!(refused.have.len(), 32);
    }

    #[test]
    fn a_compound_deployer_that_names_no_seal_pays_through_each_component() {
        let os = owners(2);
        let compound = WalletOwner::compound(os.clone()).expect("two components");
        let r = reader(&os, &[amount(1_000), amount(50)]);
        let mut joint = input(&compound, 10, amount(2), 0);
        joint.signers = os.clone();
        let mut inputs = vec![joint];
        resolve_joint_wallets(&r, &mut inputs).expect("the balances read");
        let mut expected = os.clone();
        expected.sort_by_cached_key(WalletOwner::canonical_bytes);
        assert_eq!(inputs[0].paying_wallets(), expected);
        let out = gate_block(&r, &PhloLimitDemand, &inputs).expect("the gate runs");
        assert!(out.entries[0].admitted());
        for o in &os {
            assert_eq!(out.table.committed(&wallet_channel_id(o)), amount(20));
        }
    }

    #[test]
    fn a_funded_joint_wallet_pays_once_for_its_compound_deployer() {
        let os = owners(2);
        let compound = WalletOwner::compound(os.clone()).expect("two components");
        let r = reader(&[compound.clone()], &[amount(100)]);
        let mut joint = input(&compound, 10, amount(2), 0);
        joint.signers = os.clone();
        let mut inputs = vec![joint];
        resolve_joint_wallets(&r, &mut inputs).expect("the balances read");
        assert_eq!(inputs[0].paying_wallets(), vec![compound.clone()]);
        let out = gate_block(&r, &PhloLimitDemand, &inputs).expect("the gate runs");
        assert!(out.entries[0].admitted());
        assert_eq!(
            out.table.committed(&wallet_channel_id(&compound)),
            amount(20)
        );
        for o in &os {
            assert_eq!(out.table.committed(&wallet_channel_id(o)), U256::ZERO);
        }
    }

    proptest! {
        #[test]
        fn commitments_never_exceed_a_balance(
            balances in proptest::collection::vec(0u64..10_000, 1..5),
            envs in proptest::collection::vec((0usize..5, -5i64..300, 0u64..50), 0..40),
        ) {
            let os = owners(balances.len());
            let balances: Vec<RevAmount> = balances.into_iter().map(amount).collect();
            let r = reader(&os, &balances);
            let inputs: Vec<_> = envs
                .iter()
                .enumerate()
                .map(|(i, (w, l, p))| input(&os[w % os.len()], *l, amount(*p), i))
                .collect();
            let out = gate_block(&r, &PhloLimitDemand, &inputs).expect("the gate runs");
            prop_assert_eq!(out.entries.len(), inputs.len());
            for (o, b) in os.iter().zip(&balances) {
                let w = wallet_channel_id(o);
                prop_assert!(out.table.committed(&w) <= *b);
                let mut running = U256::ZERO;
                for (i, e) in out.entries.iter().enumerate() {
                    for c in e.commitments.iter().filter(|c| c.wallet == w) {
                        running = running.checked_add(c.amount).expect("within the balance");
                    }
                    prop_assert!(running <= *b);
                    prop_assert_eq!(out.committed_through(i, &w), Some(running));
                    prop_assert_eq!(out.visible_balance(*b, i, &w), b.checked_sub(running));
                }
                prop_assert_eq!(running, out.table.committed(&w));
            }
            for (e, inp) in out.entries.iter().zip(&inputs) {
                if e.admitted() {
                    let limit = u64::try_from(inp.phlo_limit).expect("an admitted limit is nonnegative");
                    let need = inp.phlo_price.mul_u64(limit).expect("an admitted need is in range");
                    let total = e
                        .commitments
                        .iter()
                        .try_fold(U256::ZERO, |sum, c| sum.checked_add(c.amount))
                        .expect("within the balance");
                    prop_assert_eq!(total, need);
                } else {
                    prop_assert!(e.commitments.is_empty());
                }
            }
            prop_assert_eq!(gate_block(&r, &PhloLimitDemand, &inputs).expect("the gate runs"), out.clone());
            prop_assert!(check_recorded(&r, &PhloLimitDemand, &inputs, &out.entries).is_ok());
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the bound comes from
    // the branch's estimate through LaneBoundDemand (S1); the ported test follows. It was:
    // #[test]
    // fn the_bound_demand_commits_the_smaller_of_the_limit_and_the_static_bound() {
    //     let os = owners(1);
    //     let r = reader(&os, &[amount(10_000)]);
    //     let small = input(&os[0], 1_000, amount(2), 0).with_static_bound(Some(300));
    //     let large = input(&os[0], 1_000, amount(2), 1).with_static_bound(Some(5_000));
    //     let open = input(&os[0], 1_000, amount(2), 2);
    //     let out =
    //         gate_block(&r, &BoundDemand, &[small.clone(), large, open]).expect("the gate runs");
    //     assert_eq!(
    //         out.entries.iter().map(|e| e.delta).collect::<Vec<_>>(),
    //         vec![300, 1_000, 1_000]
    //     );
    //     assert_eq!(
    //         out.entries[0]
    //             .commitments
    //             .iter()
    //             .try_fold(U256::ZERO, |sum, c| sum.checked_add(c.amount)),
    //         Some(amount(600))
    //     );
    //     assert_eq!(
    //         out.table.committed(&wallet_channel_id(&os[0])),
    //         amount(600 + 2_000 + 2_000)
    //     );
    //     assert!(check_recorded(&r, &BoundDemand, &[small.clone()], &out.entries[..1]).is_ok());
    //     assert!(check_recorded(&r, &PhloLimitDemand, &[small], &out.entries[..1]).is_err());
    // }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): an estimate whose whole
    // bound is the demand of the owner's one lane, as the estimate's bound is the sum of its lane
    // demands (S2).
    fn bounded(owner: &WalletOwner, bound: Option<u64>) -> EnvelopeDemand {
        EnvelopeDemand::Estimated(LaneDemand {
            bound,
            lanes: vec![(owner.clone(), bound.unwrap_or(0))],
            keys: vec![[1; 32]],
            funding_lane: [0; 32],
            foreign: false,
            seal_lanes: Vec::new(),
        })
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the port of the test
    // above to the branch's estimate (S1).
    #[test]
    fn the_lane_bound_demand_commits_the_smaller_of_the_limit_and_the_bound() {
        let os = owners(1);
        let r = reader(&os, &[amount(10_000)]);
        let small = input(&os[0], 1_000, amount(2), 0).with_demand(bounded(&os[0], Some(300)));
        let large = input(&os[0], 1_000, amount(2), 1).with_demand(bounded(&os[0], Some(5_000)));
        let open = input(&os[0], 1_000, amount(2), 2);
        let out =
            gate_block(&r, &LaneBoundDemand, &[small.clone(), large, open]).expect("the gate runs");
        assert_eq!(
            out.entries.iter().map(|e| e.delta).collect::<Vec<_>>(),
            vec![300, 1_000, 1_000]
        );
        assert_eq!(
            out.entries[0]
                .commitments
                .iter()
                .try_fold(U256::ZERO, |sum, c| sum.checked_add(c.amount)),
            Some(amount(600))
        );
        assert_eq!(
            out.table.committed(&wallet_channel_id(&os[0])),
            amount(600 + 2_000 + 2_000)
        );
        assert!(check_recorded(&r, &LaneBoundDemand, &[small.clone()], &out.entries[..1]).is_ok());
        assert!(check_recorded(&r, &PhloLimitDemand, &[small], &out.entries[..1]).is_err());
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): a term that does not
    // parse, or terms that do not check, are refused with no commitment, whatever the demand
    // rule (S1).
    #[test]
    fn an_unparsed_or_invalid_demand_is_refused_before_any_commitment() {
        let os = owners(1);
        let r = reader(&os, &[amount(10_000)]);
        for demand in [EnvelopeDemand::Unparsed, EnvelopeDemand::InvalidTerms] {
            let refused = input(&os[0], 1_000, amount(2), 0).with_demand(demand);
            for out in [
                gate_block(&r, &LaneBoundDemand, &[refused.clone()]).expect("the gate runs"),
                gate_block(&r, &PhloLimitDemand, &[refused.clone()]).expect("the gate runs"),
            ] {
                assert_eq!(
                    out.entries[0].verdict,
                    Verdict::Refused(Refusal::InvalidTerms)
                );
                assert_eq!(out.entries[0].delta, 0);
                assert!(out.entries[0].commitments.is_empty());
                assert_eq!(out.table.committed(&wallet_channel_id(&os[0])), U256::ZERO);
            }
        }
    }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): under a complete
    // estimate each paying wallet commits the demand of its own lanes, not Δ (S2; note 30673
    // Q3/Q4), and an incomplete estimate commits Δ on every payer.
    #[test]
    fn each_payer_commits_its_share_of_a_complete_estimate() {
        let os = owners(2);
        let r = reader(&os, &[amount(10_000), amount(10_000)]);
        let mut paired = input(&os[0], 1_000, amount(2), 0);
        paired.named = vec![os[0].clone(), os[1].clone()];
        paired.signers = vec![os[0].clone(), os[1].clone()];
        let lanes = |bound: Option<u64>| {
            EnvelopeDemand::Estimated(LaneDemand {
                bound,
                lanes: vec![(os[0].clone(), 100), (os[1].clone(), 300)],
                keys: vec![[1; 32], [2; 32]],
                funding_lane: [0; 32],
                foreign: false,
                seal_lanes: Vec::new(),
            })
        };
        let complete = paired.clone().with_demand(lanes(Some(400)));
        let out = gate_block(&r, &LaneBoundDemand, &[complete]).expect("the gate runs");
        assert_eq!(out.entries[0].verdict, Verdict::Admitted);
        assert_eq!(out.entries[0].delta, 400);
        assert_eq!(out.table.committed(&wallet_channel_id(&os[0])), amount(200));
        assert_eq!(out.table.committed(&wallet_channel_id(&os[1])), amount(600));
        let incomplete = paired.with_demand(lanes(None));
        let out = gate_block(&r, &LaneBoundDemand, &[incomplete]).expect("the gate runs");
        assert_eq!(out.entries[0].delta, 1_000);
        assert_eq!(
            out.table.committed(&wallet_channel_id(&os[0])),
            amount(2_000)
        );
        assert_eq!(
            out.table.committed(&wallet_channel_id(&os[1])),
            amount(2_000)
        );
    }
}
