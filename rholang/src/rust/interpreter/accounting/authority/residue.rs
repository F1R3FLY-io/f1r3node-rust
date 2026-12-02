//! DR-101: the seal of residue that a system body leaves behind.
//!
//! A continuation sealed by system authority alone (genesis, system deploys
//! and earlier residue) runs its body for the deployment that fires it. That
//! deployment pays the body's work, but the data and continuations the body
//! stores in shared state keep a system (Unit) seal bound to the paying
//! deployment. Inside that deployment the seal resolves to the payer's own
//! region, so its charges keep their lanes and COMM counts. Any later
//! deployment sees a Unit region, which has no demand, so no deployment pays
//! for another deployment's system residue.

use std::borrow::Cow;

use super::*;
// Added by G3 (DR-135): the caller that a system body records (A1).
// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a system body records no
// caller. It was:
// use crate::rust::interpreter::accounting::owner_funding::RegionOwner;

const SYSTEM_RESIDUE_DOMAIN: &[u8] = b"f1r3node:cost-accounted-rho:system-residue:v1";

fn unit_cost_signature() -> CostSignature {
    CostSignature {
        value: Some(CostSignatureValue::Unit(true)),
    }
}

pub fn is_unit_cost_signature(signature: &CostSignature) -> bool {
    matches!(signature.value, Some(CostSignatureValue::Unit(true)))
}

fn is_unit_region(region: &CostRegion) -> bool {
    region
        .signature
        .as_ref()
        .is_some_and(is_unit_cost_signature)
}

/// DR-101: a seal of system authority alone marks a system body.
pub fn is_system_seal(seal: &CostAuthority) -> bool {
    !seal.regions.is_empty() && seal.regions.iter().all(is_unit_region)
}

/// DR-101: the payer and deployment that resolve residue seals.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResidueContext {
    payer: CostSignature,
    deploy_id: [u8; 32],
    /// Added by G3 (DR-135): the region price of the deployment. A resolved
    /// payer region carries it, as the region that the deployment opened did
    /// (R4).
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256
    // (D1). It was a `u64`.
    price: U256,
    // Added by the ca-canary merge of 2026-11-28 (R-1): the signed phloLimit of the deployment. A
    // system body of the deployment opens its payer region with this limit (DR-140 item 4,
    // F:365), so a resolved payer region carries it, as it carries the price.
    firing_limit: Option<u64>,
}

impl ResidueContext {
    pub fn new(payer: &Sig, deploy_id: [u8; 32]) -> Result<Self, AuthorityError> {
        Ok(Self {
            payer: sig_to_cost_signature(payer)?,
            deploy_id,
            // Added by G3 (DR-135): a context without a price, as outside
            // native execution.
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the U256 zero (D1). It was `0`.
            price: U256::ZERO,
            // Added by the ca-canary merge of 2026-11-28 (R-1): a context without a limit, as
            // outside native execution.
            firing_limit: None,
        })
    }

    /// The context of system work. It resolves no seal.
    pub fn system() -> Self {
        Self {
            payer: unit_cost_signature(),
            deploy_id: [0; 32],
            // Added by G3 (DR-135).
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the U256 zero (D1). It was `0`.
            price: U256::ZERO,
            // Added by the ca-canary merge of 2026-11-28 (R-1).
            firing_limit: None,
        }
    }

    /// Added by G3 (DR-135): this context with the region price of its
    /// deployment (R4).
    ///
    /// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 (D1).
    /// It was a `u64`.
    pub fn with_price(mut self, price: U256) -> Self {
        self.price = price;
        self
    }

    /// Added by the ca-canary merge of 2026-11-28 (R-1): this context with the signed phloLimit
    /// of its deployment, the limit of the payer region that a system body of the deployment
    /// opens (DR-140 item 4, F:365).
    pub fn with_firing_limit(mut self, firing_limit: Option<u64>) -> Self {
        self.firing_limit = firing_limit;
        self
    }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, collapse (iii);
    /// decision 5): the deploy id of the deployment, the origin of rule (ii). Every caller builds
    /// the context from `RuntimeBudget::deploy_id`, the source of rule (ii).
    pub fn deploy_id(&self) -> [u8; 32] { self.deploy_id }

    fn resolves(&self) -> bool { !is_unit_cost_signature(&self.payer) }
}

fn residue_preimage(deploy_id: &[u8; 32], payer_region: &[u8]) -> Vec<u8> {
    let mut bytes =
        Vec::with_capacity(SYSTEM_RESIDUE_DOMAIN.len() + deploy_id.len() + payer_region.len());
    bytes.extend_from_slice(SYSTEM_RESIDUE_DOMAIN);
    bytes.extend_from_slice(deploy_id);
    bytes.extend_from_slice(payer_region);
    bytes
}

fn residue_identity(
    deploy_id: &[u8; 32],
    payer_region: &CostRegion,
) -> Result<Vec<u8>, AuthorityError> {
    if payer_region.instance_id.len() != 32 {
        return Err(AuthorityError::InvalidRegionIdentity);
    }
    Ok(Blake2b256::hash(residue_preimage(
        deploy_id,
        &payer_region.instance_id,
    )))
}

/// DR-101: the stored seal of residue that `payer_region` pays for in
/// deployment `deploy_id`. A Unit payer region is already a system region, so
/// genesis and system deploys keep their seals.
pub fn system_residue_region(
    payer_region: &CostRegion,
    deploy_id: &[u8; 32],
) -> Result<CostRegion, AuthorityError> {
    if is_unit_region(payer_region) {
        return Ok(payer_region.clone());
    }
    payer_region
        .signature
        .as_ref()
        .ok_or(AuthorityError::MissingSignature)?;
    // Changed by G3 (DR-135): a residue region has no price and no caller.
    // S3 records the caller of a system body (A1).
    // Ok(CostRegion {
    //     instance_id: residue_identity(deploy_id, payer_region)?,
    //     signature: Some(unit_cost_signature()),
    // })
    Ok(CostRegion {
        instance_id: residue_identity(deploy_id, payer_region)?,
        signature: Some(unit_cost_signature()),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the zero price is 32
        // zero bytes (D4). It was `price: 0`.
        price: stored_price_bytes(U256::ZERO),
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // caller: None,
        // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6): a residue region is
        // a Unit region, which opens no firing, so it carries no firing limit.
        firing_limit: None,
    })
}

/// DR-101: the stored seal of residue whose introduction `introduction` pays.
pub fn system_residue_authority(
    introduction: &CostAuthority,
    deploy_id: &[u8; 32],
) -> Result<CostAuthority, AuthorityError> {
    // Changed by G3 (DR-135): the body moved, unchanged for a body without a
    // caller, into `system_residue_authority_with_caller`.
    // let regions = introduction
    //     .regions
    //     .iter()
    //     .map(|region| system_residue_region(region, deploy_id))
    //     .collect::<Result<Vec<_>, _>>()?;
    // canonical_authority(&CostAuthority { regions })
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a system body records
    // no caller, so the body of dev comes back. It was:
    // system_residue_authority_with_caller(introduction, deploy_id, None)
    let regions = introduction
        .regions
        .iter()
        .map(|region| system_residue_region(region, deploy_id))
        .collect::<Result<Vec<_>, _>>()?;
    canonical_authority(&CostAuthority { regions })
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): no system body records a
// caller (`system_residue_authority_with_caller`). Restore (the pre-merge text):
// git show 14b867d52:rholang/src/rust/interpreter/accounting/authority/residue.rs | sed -n '159,185p'

fn residue_index(seal: &CostAuthority, expected: &[u8]) -> Option<usize> {
    seal.regions
        .iter()
        .position(|region| is_unit_region(region) && region.instance_id == expected)
}

fn with_payer_region(
    seal: &CostAuthority,
    index: usize,
    payer_region: CostRegion,
) -> CostAuthority {
    let mut regions = seal.regions.clone();
    regions[index] = payer_region;
    CostAuthority { regions }
}

/// DR-101: the authority that a stored seal charges in the deployment of
/// `context`. A Unit region that this deployment derived from `entropy`
/// resolves to the payer's region. Every other region stays as stored.
pub fn resolve_system_residue<'a>(
    seal: &'a CostAuthority,
    entropy: &[u8],
    context: &ResidueContext,
) -> Result<Cow<'a, CostAuthority>, AuthorityError> {
    if !context.resolves() || !seal.regions.iter().any(is_unit_region) {
        return Ok(Cow::Borrowed(seal));
    }
    // Changed by G3 (DR-135): the resolved payer region has the price of the
    // deployment, as the region that the deployment opened has. The price is
    // not part of the identity, so the expected residue identity stays.
    // let payer_region = cost_region(&context.payer, entropy, 0)?;
    // Changed by the ca-canary merge of 2026-11-28 (R-1): the resolved payer region is the region
    // that a system body of this deployment opened, which carries the signed phloLimit of the
    // deployment (DR-140 item 4, F:365). The limit is not part of the identity, so the expected
    // residue identity stays. It was:
    // let payer_region = priced_cost_region(&context.payer, entropy, 0, context.price)?;
    let mut payer_region = priced_cost_region(&context.payer, entropy, 0, context.price)?;
    payer_region.firing_limit = context.firing_limit;
    let expected = residue_identity(&context.deploy_id, &payer_region)?;
    match residue_index(seal, &expected) {
        None => Ok(Cow::Borrowed(seal)),
        Some(index) => {
            canonical_authority(&with_payer_region(seal, index, payer_region)).map(Cow::Owned)
        }
    }
}

#[cfg(test)]
mod tests;
