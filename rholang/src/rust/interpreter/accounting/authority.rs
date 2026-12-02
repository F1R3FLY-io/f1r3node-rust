use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::g_unforgeable::UnfInstance;
// Changed by G3 (DR-135): the canonical regions keep the caller of a region.
// use models::rhoapi::{
//     CostAuthority, CostRegion, CostSignature, CostSignatureCompound, GPrivate, GUnforgeable, Par,
// };
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): no region records a caller.
// It was:
// use models::rhoapi::{
//     CostAuthority, CostCaller, CostRegion, CostSignature, CostSignatureCompound, GPrivate,
//     GUnforgeable, Par,
// };
use models::rhoapi::{
    CostAuthority, CostRegion, CostSignature, CostSignatureCompound, GPrivate, GUnforgeable, Par,
};
use models::rust::rholang::sorter::cost_accounting_sorter::sort_signature;
use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use models::rust::rholang::sorter::sortable::Sortable;
use prost::Message;
use serde::{Deserialize, Serialize};
use shared::rust::u256::U256;
use thiserror::Error;

use super::Sig;

mod monetary;
mod residue;
mod valuation;
pub use monetary::monetary_funding_signatures;
// Changed by G3 (DR-135): a system body that runs for a caller records it in
// its residue (A1).
// pub use residue::{
//     is_system_seal, is_unit_cost_signature, resolve_system_residue, system_residue_authority,
//     system_residue_region, ResidueContext,
// };
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a system body records no
// caller. It was:
// pub use residue::{
//     is_system_seal, is_unit_cost_signature, resolve_system_residue, system_residue_authority,
//     system_residue_authority_with_caller, system_residue_region, ResidueContext,
// };
pub use residue::{
    is_system_seal, is_unit_cost_signature, resolve_system_residue, system_residue_authority,
    system_residue_region, ResidueContext,
};
pub use valuation::AuthorityResourceDemand;

const CERTIFICATE_DOMAIN: &[u8] = b"f1r3node:authority-funding-certificate:v9";
const WITNESS_DOMAIN: &[u8] = b"f1r3node:authority-cost-witness:v9";
pub const AUTHORITY_ACCOUNTING_PROTOCOL_VERSION: u32 = 9;
const REGION_DOMAIN: &[u8] = b"f1r3node:cost-accounted-rho:region:v1";
const REGION_OCCURRENCE_DOMAIN: &[u8] = b"f1r3node:cost-accounted-rho:region-occurrence:v1";
// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, identity (i)).
const ORIGIN_REGION_DOMAIN: &[u8] = b"f1r3node:cost-accounted-rho:origin-region:v1";
const STACK_TRANSFER_EVENT_DOMAIN: &[u8] = b"f1r3node:cost-accounted-rho:stack-transfer-event:v1";

pub fn stack_transfer_event_id(produce_hash: &[u8; 32], cell_index: u64) -> [u8; 32] {
    let mut bytes = Vec::with_capacity(
        STACK_TRANSFER_EVENT_DOMAIN.len() + produce_hash.len() + std::mem::size_of::<u64>(),
    );
    bytes.extend_from_slice(STACK_TRANSFER_EVENT_DOMAIN);
    bytes.extend_from_slice(produce_hash);
    bytes.extend_from_slice(&cell_index.to_le_bytes());
    Blake2b256::hash(bytes)
        .try_into()
        .expect("Blake2b-256 digest length")
}

pub fn canonical_cost_signature(
    signature: &CostSignature,
) -> Result<CostSignature, AuthorityError> {
    let canonical = sort_signature(signature).term;
    validate_cost_signature(&canonical)?;
    if &canonical != signature {
        return Err(AuthorityError::NonCanonicalSignature);
    }
    Ok(canonical)
}

fn validate_cost_signature(signature: &CostSignature) -> Result<(), AuthorityError> {
    match signature.value.as_ref() {
        Some(CostSignatureValue::Ground(_)) | Some(CostSignatureValue::Unit(true)) => Ok(()),
        Some(CostSignatureValue::Unit(false)) => Err(AuthorityError::NonCanonicalSignature),
        Some(CostSignatureValue::BoundLevel(_)) => Err(AuthorityError::UnresolvedBoundLevel),
        Some(CostSignatureValue::Quote(par)) | Some(CostSignatureValue::Name(par)) => {
            if ParSortMatcher::sort_match(par).term == *par {
                Ok(())
            } else {
                Err(AuthorityError::NonCanonicalSignature)
            }
        }
        Some(CostSignatureValue::Compound(compound)) if compound.elements.len() >= 2 => compound
            .elements
            .iter()
            .try_for_each(validate_cost_signature),
        Some(CostSignatureValue::Compound(_)) => Err(AuthorityError::MalformedCompound),
        None => Err(AuthorityError::MissingSignature),
    }
}

pub use seal_identity::{identity_encoding, signature_identity_encoding};

/// Added by the ca-canary merge of 2026-11-28 (R-6): the one encoding from which accounting
/// derives a seal identity. It is the prost encoding of a copy in which every `locally_free` is
/// empty. That is the form that the history store keeps (models/build.rs writes every
/// `locally_free` as empty bytes), so a stored process keeps its owner, its lane and its regions.
/// Every other field stays, the declared firing limits too (R-7). The walk runs on an explicit
/// work stack, and each message is destructured completely, so a new field or variant of the
/// generated types does not compile until the walk names it.
mod seal_identity {
    use models::rhoapi::connective::ConnectiveInstance;
    use models::rhoapi::cost_signature::Value;
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::{
        Bundle, ConnFixedPointBody, Connective, ConnectiveBody, CostSignature,
        CostSignatureCompound, CostSignedTerm, CostStack, EAnd, EApp, EDiv, EEq, EGt, EGte,
        ELambda, EList, ELt, ELte, EMap, EMatches, EMethod, EMinus, EMinusMinus, EMod, EMult, ENeg,
        ENeq, ENot, EOr, EPathMap, EPercentPercent, EPi, EPlus, EPlusPlus, ESet, ETuple, EZipper,
        Expr, If, KeyValuePair, Match, MatchCase, New, Par, Receive, ReceiveBind, Send,
    };
    use prost::Message;

    enum Node<'a> {
        Par(&'a mut Par),
        Signature(&'a mut CostSignature),
    }

    pub fn identity_encoding(mut par: Par) -> Vec<u8> {
        clear_locally_free(Node::Par(&mut par));
        par.encode_to_vec()
    }

    pub fn signature_identity_encoding(mut signature: CostSignature) -> Vec<u8> {
        clear_locally_free(Node::Signature(&mut signature));
        signature.encode_to_vec()
    }

    fn clear_locally_free(root: Node<'_>) {
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            match node {
                Node::Signature(CostSignature { value }) => match value {
                    Some(Value::Quote(par)) | Some(Value::Name(par)) => {
                        pending.push(Node::Par(par))
                    }
                    Some(Value::Compound(CostSignatureCompound { elements })) => {
                        pending.extend(elements.iter_mut().map(Node::Signature))
                    }
                    Some(Value::Ground(_))
                    | Some(Value::BoundLevel(_))
                    | Some(Value::Unit(_))
                    | None => {}
                },
                Node::Par(Par {
                    sends,
                    receives,
                    news,
                    exprs,
                    matches,
                    unforgeables: _,
                    bundles,
                    connectives,
                    conditionals,
                    locally_free,
                    connective_used: _,
                    cost_signed_terms,
                    cost_stacks,
                }) => {
                    locally_free.clear();
                    for Send {
                        chan,
                        data,
                        persistent: _,
                        locally_free,
                        connective_used: _,
                    } in sends
                    {
                        locally_free.clear();
                        pending.extend(chan.iter_mut().chain(data.iter_mut()).map(Node::Par));
                    }
                    for Receive {
                        binds,
                        body,
                        persistent: _,
                        peek: _,
                        bind_count: _,
                        locally_free,
                        connective_used: _,
                        condition,
                    } in receives
                    {
                        locally_free.clear();
                        for ReceiveBind {
                            patterns,
                            source,
                            remainder: _,
                            free_count: _,
                            cost_signature,
                        } in binds
                        {
                            pending.extend(
                                patterns.iter_mut().chain(source.iter_mut()).map(Node::Par),
                            );
                            pending.extend(cost_signature.iter_mut().map(Node::Signature));
                        }
                        pending.extend(body.iter_mut().chain(condition.iter_mut()).map(Node::Par));
                    }
                    for New {
                        bind_count: _,
                        p,
                        uri: _,
                        injections,
                        locally_free,
                    } in news
                    {
                        locally_free.clear();
                        pending.extend(p.iter_mut().chain(injections.values_mut()).map(Node::Par));
                    }
                    for Expr { expr_instance } in exprs {
                        expression_pars(expr_instance, &mut pending);
                    }
                    for Match {
                        target,
                        cases,
                        locally_free,
                        connective_used: _,
                    } in matches
                    {
                        locally_free.clear();
                        pending.extend(target.iter_mut().map(Node::Par));
                        for MatchCase {
                            pattern,
                            source,
                            free_count: _,
                            guard,
                        } in cases
                        {
                            pending.extend(
                                pattern
                                    .iter_mut()
                                    .chain(source.iter_mut())
                                    .chain(guard.iter_mut())
                                    .map(Node::Par),
                            );
                        }
                    }
                    for Bundle {
                        body,
                        write_flag: _,
                        read_flag: _,
                    } in bundles
                    {
                        pending.extend(body.iter_mut().map(Node::Par));
                    }
                    for Connective {
                        connective_instance,
                    } in connectives
                    {
                        connective_pars(connective_instance, &mut pending);
                    }
                    for If {
                        condition,
                        if_true,
                        if_false,
                        locally_free,
                        connective_used: _,
                    } in conditionals
                    {
                        locally_free.clear();
                        pending.extend(
                            condition
                                .iter_mut()
                                .chain(if_true.iter_mut())
                                .chain(if_false.iter_mut())
                                .map(Node::Par),
                        );
                    }
                    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): a signed term
                    // has no held price. It was:
                    // for CostSignedTerm {
                    //     body,
                    //     signature,
                    //     held_price: _,
                    //     firing_limit: _,
                    // } in cost_signed_terms
                    for CostSignedTerm {
                        body,
                        signature,
                        firing_limit: _,
                    } in cost_signed_terms
                    {
                        pending.extend(body.iter_mut().map(Node::Par));
                        pending.extend(signature.iter_mut().map(Node::Signature));
                    }
                    for CostStack { cells } in cost_stacks {
                        pending.extend(cells.iter_mut().map(Node::Signature));
                    }
                }
            }
        }
    }

    fn connective_pars<'a>(
        instance: &'a mut Option<ConnectiveInstance>,
        pending: &mut Vec<Node<'a>>,
    ) {
        match instance {
            Some(ConnectiveInstance::ConnAndBody(ConnectiveBody { ps }))
            | Some(ConnectiveInstance::ConnOrBody(ConnectiveBody { ps })) => {
                pending.extend(ps.iter_mut().map(Node::Par))
            }
            Some(ConnectiveInstance::ConnNotBody(par)) => pending.push(Node::Par(par)),
            Some(ConnectiveInstance::ConnFixedPointBody(ConnFixedPointBody { scale })) => {
                pending.extend(scale.iter_mut().map(Node::Par))
            }
            Some(ConnectiveInstance::VarRefBody(_))
            | Some(ConnectiveInstance::ConnBool(_))
            | Some(ConnectiveInstance::ConnInt(_))
            | Some(ConnectiveInstance::ConnString(_))
            | Some(ConnectiveInstance::ConnUri(_))
            | Some(ConnectiveInstance::ConnByteArray(_))
            | Some(ConnectiveInstance::ConnInt32(_))
            | Some(ConnectiveInstance::ConnUint64(_))
            | Some(ConnectiveInstance::ConnUint32(_))
            | Some(ConnectiveInstance::ConnUint16(_))
            | Some(ConnectiveInstance::ConnUint8(_))
            | Some(ConnectiveInstance::ConnFloat64(_))
            | Some(ConnectiveInstance::ConnFloat32(_))
            | Some(ConnectiveInstance::ConnBigInt(_))
            | Some(ConnectiveInstance::ConnBigRat(_))
            | Some(ConnectiveInstance::ConnType(_))
            | None => {}
        }
    }

    fn expression_pars<'a>(instance: &'a mut Option<ExprInstance>, pending: &mut Vec<Node<'a>>) {
        match instance {
            Some(ExprInstance::ENotBody(ENot { p })) | Some(ExprInstance::ENegBody(ENeg { p })) => {
                pending.extend(p.iter_mut().map(Node::Par))
            }
            Some(ExprInstance::EMultBody(EMult { p1, p2 }))
            | Some(ExprInstance::EDivBody(EDiv { p1, p2 }))
            | Some(ExprInstance::EModBody(EMod { p1, p2 }))
            | Some(ExprInstance::EPlusBody(EPlus { p1, p2 }))
            | Some(ExprInstance::EMinusBody(EMinus { p1, p2 }))
            | Some(ExprInstance::ELtBody(ELt { p1, p2 }))
            | Some(ExprInstance::ELteBody(ELte { p1, p2 }))
            | Some(ExprInstance::EGtBody(EGt { p1, p2 }))
            | Some(ExprInstance::EGteBody(EGte { p1, p2 }))
            | Some(ExprInstance::EEqBody(EEq { p1, p2 }))
            | Some(ExprInstance::ENeqBody(ENeq { p1, p2 }))
            | Some(ExprInstance::EAndBody(EAnd { p1, p2 }))
            | Some(ExprInstance::EOrBody(EOr { p1, p2 }))
            | Some(ExprInstance::EPercentPercentBody(EPercentPercent { p1, p2 }))
            | Some(ExprInstance::EPlusPlusBody(EPlusPlus { p1, p2 }))
            | Some(ExprInstance::EMinusMinusBody(EMinusMinus { p1, p2 })) => {
                pending.extend(p1.iter_mut().chain(p2.iter_mut()).map(Node::Par))
            }
            Some(ExprInstance::EMatchesBody(EMatches { target, pattern })) => {
                pending.extend(target.iter_mut().chain(pattern.iter_mut()).map(Node::Par))
            }
            Some(ExprInstance::EListBody(EList {
                ps,
                locally_free,
                connective_used: _,
                remainder: _,
            }))
            | Some(ExprInstance::ESetBody(ESet {
                ps,
                locally_free,
                connective_used: _,
                remainder: _,
            }))
            | Some(ExprInstance::EPathmapBody(EPathMap {
                ps,
                locally_free,
                connective_used: _,
                remainder: _,
            }))
            | Some(ExprInstance::ETupleBody(ETuple {
                ps,
                locally_free,
                connective_used: _,
            })) => {
                locally_free.clear();
                pending.extend(ps.iter_mut().map(Node::Par));
            }
            Some(ExprInstance::EMapBody(EMap {
                kvs,
                locally_free,
                connective_used: _,
                remainder: _,
            })) => {
                locally_free.clear();
                for KeyValuePair { key, value } in kvs {
                    pending.extend(key.iter_mut().chain(value.iter_mut()).map(Node::Par));
                }
            }
            Some(ExprInstance::EMethodBody(EMethod {
                method_name: _,
                target,
                arguments,
                locally_free,
                connective_used: _,
            })) => {
                locally_free.clear();
                pending.extend(target.iter_mut().chain(arguments.iter_mut()).map(Node::Par));
            }
            Some(ExprInstance::EZipperBody(EZipper {
                pathmap,
                current_path: _,
                is_write_zipper: _,
                locally_free,
                connective_used: _,
            })) => {
                locally_free.clear();
                if let Some(EPathMap {
                    ps,
                    locally_free,
                    connective_used: _,
                    remainder: _,
                }) = pathmap
                {
                    locally_free.clear();
                    pending.extend(ps.iter_mut().map(Node::Par));
                }
            }
            Some(ExprInstance::ELambdaBody(ELambda {
                bind_count: _,
                body,
                locally_free,
                connective_used: _,
            })) => {
                locally_free.clear();
                pending.extend(body.iter_mut().map(Node::Par));
            }
            Some(ExprInstance::EAppBody(EApp {
                fun,
                args,
                locally_free,
                connective_used: _,
            })) => {
                locally_free.clear();
                pending.extend(fun.iter_mut().chain(args.iter_mut()).map(Node::Par));
            }
            Some(ExprInstance::EPiBody(EPi {
                bind_count: _,
                param_types,
                codomain,
                locally_free,
                connective_used: _,
            })) => {
                locally_free.clear();
                pending.extend(
                    param_types
                        .iter_mut()
                        .chain(codomain.iter_mut())
                        .map(Node::Par),
                );
            }
            Some(ExprInstance::GBool(_))
            | Some(ExprInstance::GInt(_))
            | Some(ExprInstance::GString(_))
            | Some(ExprInstance::GUri(_))
            | Some(ExprInstance::GByteArray(_))
            | Some(ExprInstance::EVarBody(_))
            | Some(ExprInstance::GDouble(_))
            | Some(ExprInstance::GBigInt(_))
            | Some(ExprInstance::GBigRat(_))
            | Some(ExprInstance::GFixedPoint(_))
            | Some(ExprInstance::GUint64(_))
            | Some(ExprInstance::GFloat32(_))
            | Some(ExprInstance::GInt32(_))
            | Some(ExprInstance::GUint32(_))
            | Some(ExprInstance::GUint16(_))
            | Some(ExprInstance::GUint8(_))
            | None => {}
        }
    }
}

pub fn cost_signature_to_sig(signature: &CostSignature) -> Result<Sig, AuthorityError> {
    let canonical = canonical_cost_signature(signature)?;
    match canonical.value {
        Some(CostSignatureValue::Ground(bytes)) => Ok(Sig::Ground(bytes)),
        Some(CostSignatureValue::Unit(true)) => Ok(Sig::Unit),
        Some(CostSignatureValue::Unit(false)) => Err(AuthorityError::NonCanonicalSignature),
        // Changed by the ca-canary merge of 2026-11-28 (R-6): the bytes of a `Quote` or a `Name`
        // seal are the identity encoding of its process, which holds no `locally_free`, so a
        // stored process keeps its lane. It was:
        // Some(CostSignatureValue::Quote(par)) => Ok(Sig::Quote(par.encode_to_vec())),
        // Some(CostSignatureValue::Name(par)) => Ok(Sig::Ground(par.encode_to_vec())),
        Some(CostSignatureValue::Quote(par)) => Ok(Sig::Quote(identity_encoding(par))),
        Some(CostSignatureValue::Name(par)) => Ok(Sig::Ground(identity_encoding(par))),
        Some(CostSignatureValue::Compound(compound)) => {
            let mut elements = compound
                .elements
                .iter()
                .map(cost_signature_to_sig)
                .collect::<Result<Vec<_>, _>>()?;
            if elements.len() < 2 {
                return Err(AuthorityError::MalformedCompound);
            }
            while elements.len() > 1 {
                let mut next = Vec::with_capacity(elements.len().div_ceil(2));
                let mut pairs = elements.into_iter();
                while let Some(left) = pairs.next() {
                    match pairs.next() {
                        Some(right) => next.push(Sig::And(Box::new(left), Box::new(right))),
                        None => next.push(left),
                    }
                }
                elements = next;
            }
            elements.pop().ok_or(AuthorityError::MalformedCompound)
        }
        Some(CostSignatureValue::BoundLevel(_)) => Err(AuthorityError::UnresolvedBoundLevel),
        None => Err(AuthorityError::MissingSignature),
    }
}

pub fn sig_to_cost_signature(signature: &Sig) -> Result<CostSignature, AuthorityError> {
    match signature {
        Sig::Unit => Ok(CostSignature {
            value: Some(CostSignatureValue::Unit(true)),
        }),
        Sig::Ground(bytes) | Sig::Quote(bytes) => Ok(CostSignature {
            value: Some(CostSignatureValue::Ground(bytes.clone())),
        }),
        Sig::And(left, right) => compound_cost_signatures(
            &sig_to_cost_signature(left)?,
            &sig_to_cost_signature(right)?,
        ),
        _ => Err(AuthorityError::UnsupportedFundingSignature),
    }
}

pub fn compound_cost_signatures(
    left: &CostSignature,
    right: &CostSignature,
) -> Result<CostSignature, AuthorityError> {
    let signature = sort_signature(&CostSignature {
        value: Some(CostSignatureValue::Compound(CostSignatureCompound {
            elements: vec![
                canonical_cost_signature(left)?,
                canonical_cost_signature(right)?,
            ],
        })),
    })
    .term;
    validate_cost_signature(&signature)?;
    Ok(signature)
}

pub fn cost_region(
    signature: &CostSignature,
    entropy: &[u8],
    discriminator: u32,
) -> Result<CostRegion, AuthorityError> {
    let signature = canonical_cost_signature(signature)?;
    // Changed by the ca-canary merge of 2026-11-28 (R-6): the identity of a region hashes the
    // identity encoding of its seal, which holds no `locally_free`, so the region of a stored seal
    // is the region of the seal. The region still keeps the seal as it is. It was:
    // let signature_bytes = signature.encode_to_vec();
    let signature_bytes = signature_identity_encoding(signature.clone());
    let mut bytes = Vec::with_capacity(
        REGION_DOMAIN.len() + entropy.len() + signature_bytes.len() + std::mem::size_of::<u32>(),
    );
    bytes.extend_from_slice(REGION_DOMAIN);
    bytes.extend_from_slice(&(entropy.len() as u64).to_le_bytes());
    bytes.extend_from_slice(entropy);
    bytes.extend_from_slice(&discriminator.to_le_bytes());
    bytes.extend_from_slice(&(signature_bytes.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&signature_bytes);
    // Changed by G3 (DR-135): the region has no price and no caller. A
    // creating context with a price uses `priced_cost_region`.
    // Ok(CostRegion {
    //     instance_id: Blake2b256::hash(bytes),
    //     signature: Some(signature),
    // })
    Ok(CostRegion {
        instance_id: Blake2b256::hash(bytes),
        signature: Some(signature),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a price is 32
        // bytes, so the zero price is 32 zero bytes (D4). It was `price: 0`.
        price: stored_price_bytes(U256::ZERO),
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // caller: None,
        // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6): the region has no
        // firing limit. The context that creates it sets one (DR-140 item 4).
        firing_limit: None,
    })
}

/// Added by G3 (DR-135): the region of `cost_region` with the signed price of
/// the context that creates it (R4). The identity keeps its preimage, because
/// one context always derives one price, so the price adds nothing to the
/// identity.
///
/// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 and the
/// region stores it as 32 bytes (D4). The price was a `u64` stored as it is.
pub fn priced_cost_region(
    signature: &CostSignature,
    entropy: &[u8],
    discriminator: u32,
    price: U256,
) -> Result<CostRegion, AuthorityError> {
    let mut region = cost_region(signature, entropy, discriminator)?;
    // region.price = price;
    region.price = stored_price_bytes(price);
    Ok(region)
}

/// Added by the dev merge of 2026-11-18 (DR-138 item 22): the stored form of a region or
/// caller price, exactly 32 unsigned big-endian bytes (D4, `TokenAmount::to_wire`).
pub fn stored_price_bytes(price: U256) -> Vec<u8> { price.to_be_bytes().to_vec() }

/// Added by the dev merge of 2026-11-18 (DR-138 item 22): the price that `bytes` stores.
/// Exactly 32 unsigned big-endian bytes are a price (D4, `TokenAmount::from_wire`), and any other
/// length is refused.
pub fn stored_price(bytes: &[u8]) -> Result<U256, AuthorityError> {
    <[u8; 32]>::try_from(bytes)
        .map(U256::from_be_bytes)
        .map_err(|_| AuthorityError::InvalidPrice)
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, identity (i)): the
/// region that the code of the deployment `origin` opens for `signature` at `price` with
/// `firing_limit`. Its identity hashes the origin, the price, the firing limit and the identity
/// encoding of the signature, so two regions with one identity have equal terms (SA2), and the
/// regions of one membrane of one deployment are one region (F:204). The identity is 32 bytes,
/// as the entropy identity of `cost_region` is, so no measure changes.
pub fn origin_cost_region(
    signature: &CostSignature,
    origin: &[u8; 32],
    price: U256,
    firing_limit: Option<u64>,
) -> Result<CostRegion, AuthorityError> {
    let signature = canonical_cost_signature(signature)?;
    let signature_bytes = signature_identity_encoding(signature.clone());
    let price_bytes = stored_price_bytes(price);
    let mut bytes = Vec::with_capacity(
        ORIGIN_REGION_DOMAIN.len()
            + origin.len()
            + price_bytes.len()
            + 1
            + 2 * std::mem::size_of::<u64>()
            + signature_bytes.len(),
    );
    bytes.extend_from_slice(ORIGIN_REGION_DOMAIN);
    bytes.extend_from_slice(origin);
    bytes.extend_from_slice(&price_bytes);
    match firing_limit {
        Some(limit) => {
            bytes.push(1);
            bytes.extend_from_slice(&limit.to_le_bytes());
        }
        None => bytes.push(0),
    }
    bytes.extend_from_slice(&(signature_bytes.len() as u64).to_le_bytes());
    bytes.extend_from_slice(&signature_bytes);
    Ok(CostRegion {
        instance_id: Blake2b256::hash(bytes),
        signature: Some(signature),
        price: price_bytes,
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // caller: None,
        firing_limit,
    })
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii) and collapse
/// (iii)): whether `region` has the identity (i) of the deployment `origin`, that is, whether its
/// identity recomputes under `origin_cost_region` with its own signature, price and firing limit.
pub fn has_origin_identity(region: &CostRegion, origin: &[u8; 32]) -> bool {
    match (region.signature.as_ref(), stored_price(&region.price)) {
        (Some(signature), Ok(price)) => {
            origin_cost_region(signature, origin, price, region.firing_limit)
                .is_ok_and(|recomputed| recomputed.instance_id == region.instance_id)
        }
        _ => false,
    }
}

/// Added by D-F1 (DR-117): an authority that canonicalization produced. Its
/// regions have 32-byte identities in strictly ascending order, and each
/// signature is canonical, so a new canonicalization returns it unchanged.
/// Only this module constructs it, through canonicalization or through a
/// rekey of a witness. A holder therefore never validates its regions again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CanonicalAuthority(CostAuthority);

impl CanonicalAuthority {
    #[cfg(test)]
    pub(crate) fn as_authority(&self) -> &CostAuthority { &self.0 }

    pub(crate) fn into_authority(self) -> CostAuthority { self.0 }

    pub(crate) fn is_empty(&self) -> bool { self.0.regions.is_empty() }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution): the regions, in
    /// strictly ascending identity order.
    pub(crate) fn regions(&self) -> &[CostRegion] { &self.0.regions }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, collapse (iii)):
    /// the witness without the regions whose positions `dropped` marks. The other regions keep
    /// their identity order, so the witness stays canonical.
    pub(crate) fn without(self, dropped: &[bool]) -> CanonicalAuthority {
        let mut regions = Vec::with_capacity(self.0.regions.len());
        for (position, region) in self.0.regions.into_iter().enumerate() {
            if !dropped.get(position).copied().unwrap_or(false) {
                regions.push(region);
            }
        }
        CanonicalAuthority(CostAuthority { regions })
    }
}

// Changed by D-F1 (DR-117): the body moved, unchanged, into
// `canonical_regions`, which reads borrowed regions and returns the witness.
pub fn canonical_authority(authority: &CostAuthority) -> Result<CostAuthority, AuthorityError> {
    canonical_regions(&authority.regions).map(CanonicalAuthority::into_authority)
}

/// Added by D-F1 (DR-117): `canonical_authority` over borrowed regions, in
/// their order. The value and the first error are those of
/// `canonical_authority` of an authority with these regions.
pub(crate) fn canonical_regions<'a>(
    input: impl IntoIterator<Item = &'a CostRegion>,
) -> Result<CanonicalAuthority, AuthorityError> {
    // Changed by G3 (DR-135): an identity keeps its price and its caller, so
    // a merge never drops the price. A repeated identity with another price
    // or caller is a conflict, as one with another signature is (SA2).
    // let mut regions = BTreeMap::<Vec<u8>, CostSignature>::new();
    let mut regions = BTreeMap::<Vec<u8>, RegionTerms>::new();
    for region in input {
        if region.instance_id.len() != 32 {
            return Err(AuthorityError::InvalidRegionIdentity);
        }
        let signature = canonical_cost_signature(
            region
                .signature
                .as_ref()
                .ok_or(AuthorityError::MissingSignature)?,
        )?;
        // Changed by G3 (DR-135): the comparison covers the price and the
        // caller.
        // match regions.get(&region.instance_id) {
        //     Some(existing) if existing != &signature => {
        //         return Err(AuthorityError::RegionIdentityConflict)
        //     }
        //     Some(_) => {}
        //     None => {
        //         regions.insert(region.instance_id.clone(), signature);
        //     }
        // }
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the stored price is read
        // as a U256, so a price that is not 32 bytes is refused (D4). The terms compare the price
        // that it stores. The match was:
        // match regions.get(&region.instance_id) {
        //     Some(existing) if !existing.matches(&signature, region) => {
        //         return Err(AuthorityError::RegionIdentityConflict)
        //     }
        //     Some(_) => {}
        //     None => {
        //         regions.insert(
        //             region.instance_id.clone(),
        //             RegionTerms::of(signature, region),
        //         );
        //     }
        // }
        let price = stored_price(&region.price)?;
        match regions.get(&region.instance_id) {
            Some(existing) if !existing.matches(&signature, price, region) => {
                return Err(AuthorityError::RegionIdentityConflict)
            }
            Some(_) => {}
            None => {
                regions.insert(
                    region.instance_id.clone(),
                    RegionTerms::of(signature, price, region),
                );
            }
        }
    }
    // Changed by G3 (DR-135): the rebuilt region keeps its price and caller.
    // Ok(CanonicalAuthority(CostAuthority {
    //     regions: regions
    //         .into_iter()
    //         .map(|(instance_id, signature)| CostRegion {
    //             instance_id,
    //             signature: Some(signature),
    //         })
    //         .collect(),
    // }))
    Ok(CanonicalAuthority(CostAuthority {
        regions: regions
            .into_iter()
            .map(|(instance_id, terms)| terms.into_region(instance_id))
            .collect(),
    }))
}

/// Added by G3 (DR-135): the terms of a region besides its identity: the
/// canonical signature, the price and the caller. Two regions with one
/// identity must agree on all three (SA2).
///
/// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is the U256 that the
/// region stores as 32 bytes (D4), so `of` and `matches` take the price that the caller read
/// with `stored_price`, and `into_region` stores it as 32 bytes. The price was the stored `u64`.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a region has no caller,
/// so the terms are the canonical signature, the price and the firing limit.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RegionTerms {
    signature: CostSignature,
    price: U256,
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
    // caller: Option<CostCaller>,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6): the firing limit.
    /// Two regions with one identity must agree on it too (SA2).
    firing_limit: Option<u64>,
}

impl RegionTerms {
    // /// The terms of `region` with its canonical `signature`.
    // fn of(signature: CostSignature, region: &CostRegion) -> Self {
    //     Self {
    //         signature,
    //         price: region.price,
    //         caller: region.caller.clone(),
    //     }
    // }
    /// The terms of `region` with its canonical `signature` and its stored `price`.
    fn of(signature: CostSignature, price: U256, region: &CostRegion) -> Self {
        Self {
            signature,
            price,
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
            // caller: region.caller.clone(),
            // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6).
            firing_limit: region.firing_limit,
        }
    }

    // /// Whether `region`, with its canonical `signature`, has these terms.
    // fn matches(&self, signature: &CostSignature, region: &CostRegion) -> bool {
    //     &self.signature == signature && self.price == region.price && self.caller == region.caller
    // }
    /// Whether `region`, with its canonical `signature` and its stored `price`, has these terms.
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6): the terms also
    // compare the firing limit (SA2). It was:
    // fn matches(&self, signature: &CostSignature, price: U256, region: &CostRegion) -> bool {
    //     &self.signature == signature && self.price == price && self.caller == region.caller
    // }
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): the terms compare no
    // caller. It was:
    // fn matches(&self, signature: &CostSignature, price: U256, region: &CostRegion) -> bool {
    //     &self.signature == signature
    //         && self.price == price
    //         && self.caller == region.caller
    //         && self.firing_limit == region.firing_limit
    // }
    fn matches(&self, signature: &CostSignature, price: U256, region: &CostRegion) -> bool {
        &self.signature == signature
            && self.price == price
            && self.firing_limit == region.firing_limit
    }

    fn into_region(self, instance_id: Vec<u8>) -> CostRegion {
        CostRegion {
            instance_id,
            signature: Some(self.signature),
            // price: self.price,
            price: stored_price_bytes(self.price),
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
            // caller: self.caller,
            // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6).
            firing_limit: self.firing_limit,
        }
    }
}

/// Added by D-F1 (DR-117): the canonical merge of `authorities`, read in
/// place. It canonicalizes the borrowed regions in participant order. The
/// copying merge passed the same regions in the same order to the same
/// canonicalization, so the value and the first error are the same.
pub(crate) fn merge_canonical<'a, I>(authorities: I) -> Result<CanonicalAuthority, AuthorityError>
where I: IntoIterator<Item = &'a CostAuthority> {
    canonical_regions(
        authorities
            .into_iter()
            .flat_map(|authority| authority.regions.iter()),
    )
}

pub fn merge_authorities<'a, I>(authorities: I) -> Result<CostAuthority, AuthorityError>
where I: IntoIterator<Item = &'a CostAuthority> {
    let mut merged = CostAuthority::default();
    for authority in authorities {
        merged.regions.extend(authority.regions.iter().cloned());
    }
    canonical_authority(&merged)
}

pub fn extend_authority(
    authority: &CostAuthority,
    region: CostRegion,
) -> Result<CostAuthority, AuthorityError> {
    let mut extended = authority.clone();
    extended.regions.push(region);
    canonical_authority(&extended)
}

pub fn authority_demand(
    authority: &CostAuthority,
) -> Result<ResourceMultiset<[u8; 32]>, AuthorityError> {
    let regions = authority_regions(authority)?;
    let mut demand = ResourceMultiset::default();
    for signature in regions.values() {
        let signature = cost_signature_to_sig(signature)?;
        if signature == Sig::Unit {
            continue;
        }
        demand = demand.checked_add(&ResourceMultiset::singleton(signature.lane_hash(), 1))?;
    }
    Ok(demand)
}

/// Added by D-F1 (DR-117): the demand of a witness. The regions are canonical
/// and in identity order, so the lanes come in the order and from the
/// signatures that `authority_demand` reads after its canonicalization.
pub(crate) fn authority_demand_from_canonical(
    witness: &CanonicalAuthority,
) -> Result<ResourceMultiset<[u8; 32]>, AuthorityError> {
    let mut demand = ResourceMultiset::default();
    for region in &witness.0.regions {
        let signature = cost_signature_to_sig(
            region
                .signature
                .as_ref()
                .ok_or(AuthorityError::MissingSignature)?,
        )?;
        if signature == Sig::Unit {
            continue;
        }
        demand = demand.checked_add(&ResourceMultiset::singleton(signature.lane_hash(), 1))?;
    }
    Ok(demand)
}

pub fn funding_sig_channel(signature: &Sig) -> Result<Par, AuthorityError> {
    let mut pending = vec![signature];
    let mut channel = Par::default();
    while let Some(signature) = pending.pop() {
        match signature {
            Sig::Unit => {}
            Sig::Ground(bytes) | Sig::Quote(bytes) => {
                channel.unforgeables.push(GUnforgeable {
                    unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                        id: Blake2b256::hash_parts([bytes.as_slice()]),
                    })),
                });
            }
            Sig::And(left, right) => {
                pending.push(right.as_ref());
                pending.push(left.as_ref());
            }
            _ => return Err(AuthorityError::UnsupportedFundingSignature),
        }
    }
    if channel.unforgeables.len() < 2 {
        return Ok(channel);
    }
    Ok(ParSortMatcher::sort_match(&channel).term)
}

pub fn authority_regions(
    authority: &CostAuthority,
) -> Result<BTreeMap<[u8; 32], CostSignature>, AuthorityError> {
    let authority = canonical_authority(authority)?;
    authority
        .regions
        .into_iter()
        .map(|region| {
            let instance_id = region
                .instance_id
                .as_slice()
                .try_into()
                .map_err(|_| AuthorityError::InvalidRegionIdentity)?;
            let signature = region.signature.ok_or(AuthorityError::MissingSignature)?;
            Ok((instance_id, signature))
        })
        .collect()
}

fn signature_atoms(signature: &CostSignature) -> Result<Vec<CostSignature>, AuthorityError> {
    let signature = canonical_cost_signature(signature)?;
    match signature.value {
        Some(CostSignatureValue::Unit(true)) => Ok(Vec::new()),
        Some(CostSignatureValue::Compound(compound)) => {
            let mut atoms = Vec::new();
            for element in &compound.elements {
                atoms.extend(signature_atoms(element)?);
            }
            Ok(atoms)
        }
        Some(_) => Ok(vec![signature]),
        None => Err(AuthorityError::MissingSignature),
    }
}

fn signature_from_atoms(atoms: &[CostSignature]) -> Result<CostSignature, AuthorityError> {
    match atoms {
        [] => sig_to_cost_signature(&Sig::Unit),
        [single] => canonical_cost_signature(single),
        _ => {
            let signature = sort_signature(&CostSignature {
                value: Some(CostSignatureValue::Compound(CostSignatureCompound {
                    elements: atoms.to_vec(),
                })),
            })
            .term;
            validate_cost_signature(&signature)?;
            Ok(signature)
        }
    }
}

fn event_atoms(event: &AuthorityEvent<[u8; 32]>) -> Result<Vec<CostSignature>, AuthorityError> {
    event.verify_authority()?;
    let mut signatures = BTreeMap::<[u8; 32], CostSignature>::new();
    for signature in authority_regions(&event.authority)?.into_values() {
        let key = cost_signature_to_sig(&signature)?.lane_hash();
        match signatures.get(&key) {
            Some(existing) if existing != &signature => {
                return Err(AuthorityError::EventSignatureConflict);
            }
            Some(_) => {}
            None => {
                signatures.insert(key, signature);
            }
        }
    }
    let mut atoms = Vec::new();
    for (key, amount) in &event.debit.0 {
        let signature = signatures
            .get(key)
            .ok_or(AuthorityError::EventDebitMismatch)?;
        let signature_atoms = signature_atoms(signature)?;
        for _ in 0..*amount {
            atoms.extend(signature_atoms.iter().cloned());
        }
    }
    atoms.sort_by_key(|signature| {
        cost_signature_to_sig(signature)
            .expect("validated cost signature")
            .lane_hash()
    });
    Ok(atoms)
}

pub fn authority_funding_options(
    event: &AuthorityEvent<[u8; 32]>,
) -> Result<Vec<ResourceMultiset<[u8; 32]>>, AuthorityError> {
    let atoms = event_atoms(event)?;
    if atoms.is_empty() {
        return Ok(vec![ResourceMultiset::default()]);
    }
    let mut unique = BTreeMap::new();
    for allocation in [
        event.debit.clone(),
        valuation::demand_from_atoms(&atoms)?,
        ResourceMultiset::singleton(
            cost_signature_to_sig(&signature_from_atoms(&atoms)?)?.lane_hash(),
            1,
        ),
    ] {
        let mut canonical = Vec::new();
        allocation.write_canonical(&mut canonical);
        unique.insert(canonical, allocation);
    }
    let mut options: Vec<_> = unique.into_values().collect();
    options.sort_by(|left, right| {
        let left_cells: u128 = left.0.values().map(|amount| u128::from(*amount)).sum();
        let right_cells: u128 = right.0.values().map(|amount| u128::from(*amount)).sum();
        left_cells.cmp(&right_cells).then_with(|| {
            let mut left_bytes = Vec::new();
            let mut right_bytes = Vec::new();
            left.write_canonical(&mut left_bytes);
            right.write_canonical(&mut right_bytes);
            left_bytes.cmp(&right_bytes)
        })
    });
    Ok(options)
}

pub fn authority_funding_signatures(
    events: &[AuthorityEvent<[u8; 32]>],
) -> Result<BTreeMap<[u8; 32], CostSignature>, AuthorityError> {
    authority_funding_signatures_with_presentations(events, &[])
}

pub fn authority_funding_signatures_with_presentations(
    events: &[AuthorityEvent<[u8; 32]>],
    presentations: &[CostSignature],
) -> Result<BTreeMap<[u8; 32], CostSignature>, AuthorityError> {
    authority_funding_signatures_for_events(events, &[], presentations)
}

pub fn authority_funding_signatures_for_events(
    events: &[AuthorityEvent<[u8; 32]>],
    byte_events: &[AuthorityByteEvent],
    presentations: &[CostSignature],
) -> Result<BTreeMap<[u8; 32], CostSignature>, AuthorityError> {
    fn insert(
        signatures: &mut BTreeMap<[u8; 32], CostSignature>,
        signature: CostSignature,
    ) -> Result<(), AuthorityError> {
        let signature = canonical_cost_signature(&signature)?;
        let runtime_signature = cost_signature_to_sig(&signature)?;
        if runtime_signature == Sig::Unit {
            return Ok(());
        }
        let key = runtime_signature.lane_hash();
        match signatures.get(&key) {
            Some(existing) if existing != &signature => Err(AuthorityError::EventSignatureConflict),
            Some(_) => Ok(()),
            None => {
                signatures.insert(key, signature);
                Ok(())
            }
        }
    }

    let mut signatures = BTreeMap::new();
    for event in events {
        let atoms = event_atoms(event)?;
        for signature in authority_regions(&event.authority)?.into_values() {
            insert(&mut signatures, signature)?;
        }
        for atom in &atoms {
            insert(&mut signatures, atom.clone())?;
        }
        if !atoms.is_empty() {
            insert(&mut signatures, signature_from_atoms(&atoms)?)?;
        }
    }
    for event in byte_events {
        event.verify_authority()?;
        for signature in authority_regions(&event.authority)?.into_values() {
            insert(&mut signatures, signature)?;
        }
        let funding_event = event.funding_event()?;
        let atoms = event_atoms(&funding_event)?;
        for atom in &atoms {
            insert(&mut signatures, atom.clone())?;
        }
        if !atoms.is_empty() {
            insert(&mut signatures, signature_from_atoms(&atoms)?)?;
        }
    }
    for presentation in presentations {
        insert(&mut signatures, presentation.clone())?;
    }
    Ok(signatures)
}

pub fn allocate_authority_events(
    events: &[AuthorityEvent<[u8; 32]>],
    available: &ResourceMultiset<[u8; 32]>,
) -> Result<ResourceMultiset<[u8; 32]>, AuthorityError> {
    allocate_authority_event_draws(events, available)?
        .into_iter()
        .try_fold(ResourceMultiset::default(), |total, draw| {
            total.checked_add(&draw.balances)
        })
}

pub fn allocate_quantitative_debit(
    funding_event: &AuthorityEvent<[u8; 32]>,
    amount: u64,
    available: &ResourceMultiset<[u8; 32]>,
) -> Result<ResourceMultiset<[u8; 32]>, AuthorityError> {
    if amount == 0 {
        return Ok(ResourceMultiset::default());
    }
    for option in authority_funding_options(funding_event)? {
        let scaled = option.0.into_iter().try_fold(
            ResourceMultiset::default(),
            |mut allocation, (key, units)| {
                let debit = units
                    .checked_mul(amount)
                    .ok_or(AuthorityError::ArithmeticOverflow)?;
                if debit > 0 {
                    allocation.0.insert(key, debit);
                }
                Ok::<_, AuthorityError>(allocation)
            },
        )?;
        if available.dominates(&scaled) {
            return Ok(scaled);
        }
    }
    Err(AuthorityError::InsufficientAuthority)
}

pub fn allocate_quantitative_events(
    events: &[AuthorityByteEvent],
    available: &ResourceMultiset<[u8; 32]>,
) -> Result<ResourceMultiset<[u8; 32]>, AuthorityError> {
    let mut events = events.iter().collect::<Vec<_>>();
    events.sort_by_key(|event| event.canonical_key());
    let options = events
        .iter()
        .map(|event| {
            event.verify_authority()?;
            authority_funding_options(&event.funding_event()?)?
                .into_iter()
                .map(|option| {
                    option.0.into_iter().try_fold(
                        ResourceMultiset::default(),
                        |mut allocation, (key, units)| {
                            let debit = units
                                .checked_mul(event.amount)
                                .ok_or(AuthorityError::ArithmeticOverflow)?;
                            if debit > 0 {
                                allocation.0.insert(key, debit);
                            }
                            Ok(allocation)
                        },
                    )
                })
                .collect::<Result<Vec<_>, AuthorityError>>()
        })
        .collect::<Result<Vec<_>, AuthorityError>>()?;
    let mut failed = BTreeSet::new();
    allocate_event_options(&options, available, &mut failed)
        .map(|(_, draws)| {
            draws
                .into_iter()
                .try_fold(ResourceMultiset::default(), |total, draw| {
                    total.checked_add(&draw)
                })
        })
        .transpose()?
        .ok_or(AuthorityError::InsufficientAuthority)
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthorityBalanceSettlement<K: Ord = [u8; 32]> {
    pub logical_debit: ResourceMultiset<K>,
    pub custody_debit: ResourceMultiset<K>,
}

pub fn allocate_authority_events_with_custody(
    events: &[AuthorityEvent<[u8; 32]>],
    available: &ResourceMultiset<[u8; 32]>,
    balance_custody: &BTreeMap<[u8; 32], [u8; 32]>,
) -> Result<AuthorityBalanceSettlement<[u8; 32]>, AuthorityError> {
    let options = events
        .iter()
        .map(authority_funding_options)
        .collect::<Result<Vec<_>, _>>()?;
    allocate_event_options_with_custody(&options, available, balance_custody)
}

pub fn allocate_quantitative_events_with_custody(
    events: &[AuthorityByteEvent],
    available: &ResourceMultiset<[u8; 32]>,
    balance_custody: &BTreeMap<[u8; 32], [u8; 32]>,
) -> Result<AuthorityBalanceSettlement<[u8; 32]>, AuthorityError> {
    let mut events = events.iter().collect::<Vec<_>>();
    events.sort_by_key(|event| event.canonical_key());
    let options = events
        .iter()
        .map(|event| {
            event.verify_authority()?;
            authority_funding_options(&event.funding_event()?)?
                .into_iter()
                .map(|option| {
                    option.0.into_iter().try_fold(
                        ResourceMultiset::default(),
                        |mut allocation, (key, units)| {
                            let debit = units
                                .checked_mul(event.amount)
                                .ok_or(AuthorityError::ArithmeticOverflow)?;
                            if debit > 0 {
                                allocation.0.insert(key, debit);
                            }
                            Ok(allocation)
                        },
                    )
                })
                .collect::<Result<Vec<_>, AuthorityError>>()
        })
        .collect::<Result<Vec<_>, AuthorityError>>()?;
    allocate_event_options_with_custody(&options, available, balance_custody)
}

pub fn allocate_authority_event_draws(
    events: &[AuthorityEvent<[u8; 32]>],
    available: &ResourceMultiset<[u8; 32]>,
) -> Result<Vec<AuthorityPhysicalEventDraw>, AuthorityError> {
    let options = events
        .iter()
        .map(authority_funding_options)
        .collect::<Result<Vec<_>, _>>()?;
    let mut failed = BTreeSet::new();
    allocate_event_options(&options, available, &mut failed)
        .map(|(_, draws)| {
            events
                .iter()
                .zip(draws)
                .map(|(event, balances)| AuthorityPhysicalEventDraw {
                    event_id: event.event_id,
                    balances,
                    stack_ids: Vec::new(),
                })
                .collect()
        })
        .ok_or(AuthorityError::InsufficientAuthority)
}

fn allocate_event_options(
    options: &[Vec<ResourceMultiset<[u8; 32]>>],
    available: &ResourceMultiset<[u8; 32]>,
    failed: &mut BTreeSet<(usize, Vec<([u8; 32], u64)>)>,
) -> Option<(ResourceMultiset<[u8; 32]>, Vec<ResourceMultiset<[u8; 32]>>)> {
    struct Frame {
        index: usize,
        next_option: usize,
        available: ResourceMultiset<[u8; 32]>,
    }

    let mut frames = vec![Frame {
        index: 0,
        next_option: 0,
        available: available.clone(),
    }];
    let mut draws = Vec::with_capacity(options.len());
    while let Some(frame) = frames.last_mut() {
        if frame.index == options.len() {
            return Some((frame.available.clone(), draws));
        }
        let state = (
            frame.index,
            frame
                .available
                .0
                .iter()
                .map(|(key, amount)| (*key, *amount))
                .collect(),
        );
        if failed.contains(&state) || frame.next_option == options[frame.index].len() {
            failed.insert(state);
            let had_parent = frame.index != 0;
            frames.pop();
            if had_parent {
                draws.pop();
            }
            continue;
        }
        let draw = options[frame.index][frame.next_option].clone();
        let next_index = frame.index + 1;
        frame.next_option += 1;
        if let Ok(remaining) = frame.available.checked_sub(&draw) {
            draws.push(draw);
            frames.push(Frame {
                index: next_index,
                next_option: 0,
                available: remaining,
            });
        }
    }
    None
}

fn allocate_event_options_with_custody(
    options: &[Vec<ResourceMultiset<[u8; 32]>>],
    available: &ResourceMultiset<[u8; 32]>,
    balance_custody: &BTreeMap<[u8; 32], [u8; 32]>,
) -> Result<AuthorityBalanceSettlement<[u8; 32]>, AuthorityError> {
    struct Frame {
        index: usize,
        next_option: usize,
        available: ResourceMultiset<[u8; 32]>,
    }

    if options.iter().flatten().any(|option| {
        option
            .0
            .keys()
            .any(|lane| !balance_custody.contains_key(lane))
    }) {
        return Err(AuthorityError::UnknownPhysicalCustody);
    }

    let mut frames = vec![Frame {
        index: 0,
        next_option: 0,
        available: available.clone(),
    }];
    let mut draws = Vec::with_capacity(options.len());
    let mut failed = BTreeSet::new();
    while let Some(frame) = frames.last_mut() {
        if frame.index == options.len() {
            let logical_debit = draws
                .iter()
                .try_fold(ResourceMultiset::default(), |total, draw| {
                    total.checked_add(draw)
                })?;
            let custody_debit = physicalize_balance_debit(&logical_debit, balance_custody)?;
            return Ok(AuthorityBalanceSettlement {
                logical_debit,
                custody_debit,
            });
        }
        let state = (
            frame.index,
            frame
                .available
                .0
                .iter()
                .map(|(key, amount)| (*key, *amount))
                .collect::<Vec<_>>(),
        );
        if failed.contains(&state) || frame.next_option == options[frame.index].len() {
            failed.insert(state);
            let had_parent = frame.index != 0;
            frames.pop();
            if had_parent {
                draws.pop();
            }
            continue;
        }
        let draw = options[frame.index][frame.next_option].clone();
        let custody_draw = physicalize_balance_debit(&draw, balance_custody)?;
        let next_index = frame.index + 1;
        frame.next_option += 1;
        if let Ok(remaining) = frame.available.checked_sub(&custody_draw) {
            draws.push(draw);
            frames.push(Frame {
                index: next_index,
                next_option: 0,
                available: remaining,
            });
        }
    }
    Err(AuthorityError::InsufficientAuthority)
}

pub fn instantiate_persistent_regions(
    authority: &CostAuthority,
    persistent_regions: &BTreeSet<[u8; 32]>,
    occurrence: [u8; 32],
) -> Result<CostAuthority, AuthorityError> {
    // Changed by D-F1 (DR-117): the body moved, unchanged, into
    // `instantiate_persistent_regions_canonical`, which returns the witness.
    instantiate_persistent_regions_canonical(authority, persistent_regions, occurrence)
        .map(CanonicalAuthority::into_authority)
}

/// Added by D-F1 (DR-117): `instantiate_persistent_regions` with its
/// canonical result as a witness.
pub(crate) fn instantiate_persistent_regions_canonical(
    authority: &CostAuthority,
    persistent_regions: &BTreeSet<[u8; 32]>,
    occurrence: [u8; 32],
) -> Result<CanonicalAuthority, AuthorityError> {
    // Changed by G3 (DR-135): the instantiation reads the canonical regions
    // themselves, so each keeps its price and caller (SA2). The
    // canonicalization and its errors are those of `authority_regions`.
    // let regions = authority_regions(authority)?;
    // let instantiated = CostAuthority {
    //     regions: regions
    //         .into_iter()
    //         .map(|(instance_id, signature)| {
    //             let instance_id = if persistent_regions.contains(&instance_id) {
    //                 let mut bytes = Vec::with_capacity(
    //                     REGION_OCCURRENCE_DOMAIN.len() + instance_id.len() + occurrence.len(),
    //                 );
    //                 bytes.extend_from_slice(REGION_OCCURRENCE_DOMAIN);
    //                 bytes.extend_from_slice(&instance_id);
    //                 bytes.extend_from_slice(&occurrence);
    //                 Blake2b256::hash(bytes)
    //             } else {
    //                 instance_id.to_vec()
    //             };
    //             CostRegion {
    //                 instance_id,
    //                 signature: Some(signature),
    //             }
    //         })
    //         .collect(),
    // };
    let regions = canonical_authority(authority)?.regions;
    let mut instantiated = CostAuthority {
        regions: Vec::with_capacity(regions.len()),
    };
    for region in regions {
        let key: [u8; 32] = region
            .instance_id
            .as_slice()
            .try_into()
            .map_err(|_| AuthorityError::InvalidRegionIdentity)?;
        let instance_id = if persistent_regions.contains(&key) {
            let mut bytes =
                Vec::with_capacity(REGION_OCCURRENCE_DOMAIN.len() + key.len() + occurrence.len());
            bytes.extend_from_slice(REGION_OCCURRENCE_DOMAIN);
            bytes.extend_from_slice(&key);
            bytes.extend_from_slice(&occurrence);
            Blake2b256::hash(bytes)
        } else {
            region.instance_id
        };
        instantiated.regions.push(CostRegion {
            instance_id,
            ..region
        });
    }
    canonical_regions(&instantiated.regions)
}

/// Added by D-F1 (DR-117): the persistent-occurrence instantiation of a
/// witness. A persistent region takes a fresh identity from its identity and
/// the occurrence, and every other region keeps its identity. The witness is
/// canonical, so no signature is validated again. Only the new identity order
/// and the conflict check of a repeated new identity remain. The value and
/// the first error are those of `instantiate_persistent_regions`, which
/// canonicalizes the witness again before and after the new identities.
pub(crate) fn rekey(
    witness: CanonicalAuthority,
    persistent_regions: &BTreeSet<[u8; 32]>,
    occurrence: [u8; 32],
) -> Result<CanonicalAuthority, AuthorityError> {
    rekey_by(witness, |instance_id| {
        let key: [u8; 32] = instance_id
            .as_slice()
            .try_into()
            .map_err(|_| AuthorityError::InvalidRegionIdentity)?;
        if !persistent_regions.contains(&key) {
            return Ok(instance_id);
        }
        let mut bytes =
            Vec::with_capacity(REGION_OCCURRENCE_DOMAIN.len() + key.len() + occurrence.len());
        bytes.extend_from_slice(REGION_OCCURRENCE_DOMAIN);
        bytes.extend_from_slice(&key);
        bytes.extend_from_slice(&occurrence);
        Ok(Blake2b256::hash(bytes))
    })
}

/// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, the mask): the
/// identity that `rekey` gives the region with identity `key`: the occurrence identity of the key
/// when the key is persistent, else the key.
pub(crate) fn rekeyed_key(
    key: [u8; 32],
    persistent_regions: &BTreeSet<[u8; 32]>,
    occurrence: [u8; 32],
) -> [u8; 32] {
    match persistent_regions.contains(&key) {
        false => key,
        true => {
            let mut bytes =
                Vec::with_capacity(REGION_OCCURRENCE_DOMAIN.len() + key.len() + occurrence.len());
            bytes.extend_from_slice(REGION_OCCURRENCE_DOMAIN);
            bytes.extend_from_slice(&key);
            bytes.extend_from_slice(&occurrence);
            Blake2b256::hash(bytes)
                .try_into()
                .expect("Blake2b-256 digest length")
        }
    }
}

/// Added by D-F1 (DR-117): the rekey of a witness with an arbitrary identity
/// map, so that a test can force a collision of new identities. The regions
/// are visited in identity order, as the canonicalization visits them.
fn rekey_by(
    witness: CanonicalAuthority,
    mut new_identity: impl FnMut(Vec<u8>) -> Result<Vec<u8>, AuthorityError>,
) -> Result<CanonicalAuthority, AuthorityError> {
    // Changed by G3 (DR-135): a new identity keeps the price and the caller of
    // its region, and a collision with other terms is a conflict (SA2).
    // let mut regions = BTreeMap::<Vec<u8>, CostSignature>::new();
    // for region in witness.0.regions {
    //     let signature = region.signature.ok_or(AuthorityError::MissingSignature)?;
    //     let instance_id = new_identity(region.instance_id)?;
    //     match regions.get(&instance_id) {
    //         Some(existing) => {
    //             if existing != &signature {
    //                 return Err(AuthorityError::RegionIdentityConflict);
    //             }
    //         }
    //         None => {
    //             regions.insert(instance_id, signature);
    //         }
    //     }
    // }
    // let mut sorted = Vec::with_capacity(regions.len());
    // for (instance_id, signature) in regions {
    //     sorted.push(CostRegion {
    //         instance_id,
    //         signature: Some(signature),
    //     });
    // }
    let mut regions = BTreeMap::<Vec<u8>, RegionTerms>::new();
    for region in witness.0.regions {
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the stored price is read
        // as a U256, so a price that is not 32 bytes is refused (D4). It was `price: region.price`.
        let terms = RegionTerms {
            signature: region.signature.ok_or(AuthorityError::MissingSignature)?,
            price: stored_price(&region.price)?,
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
            // caller: region.caller,
            // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6).
            firing_limit: region.firing_limit,
        };
        let instance_id = new_identity(region.instance_id)?;
        match regions.get(&instance_id) {
            Some(existing) => {
                if existing != &terms {
                    return Err(AuthorityError::RegionIdentityConflict);
                }
            }
            None => {
                regions.insert(instance_id, terms);
            }
        }
    }
    let mut sorted = Vec::with_capacity(regions.len());
    for (instance_id, terms) in regions {
        sorted.push(terms.into_region(instance_id));
    }
    Ok(CanonicalAuthority(CostAuthority { regions: sorted }))
}

pub trait CanonicalAuthorityKey {
    fn write_canonical(&self, output: &mut Vec<u8>);
}

impl CanonicalAuthorityKey for [u8; 32] {
    fn write_canonical(&self, output: &mut Vec<u8>) { output.extend_from_slice(self); }
}

impl CanonicalAuthorityKey for Vec<u8> {
    fn write_canonical(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(&(self.len() as u64).to_le_bytes());
        output.extend_from_slice(self);
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(bound(
    serialize = "K: Ord + Serialize",
    deserialize = "K: Ord + Deserialize<'de>"
))]
pub struct ResourceMultiset<K>(pub BTreeMap<K, u64>);

impl<K> Default for ResourceMultiset<K> {
    fn default() -> Self { Self(BTreeMap::new()) }
}

impl<K: Ord + Clone> ResourceMultiset<K> {
    pub fn singleton(key: K, amount: u64) -> Self {
        let mut values = BTreeMap::new();
        if amount > 0 {
            values.insert(key, amount);
        }
        Self(values)
    }

    pub fn get(&self, key: &K) -> u64 { self.0.get(key).copied().unwrap_or(0) }

    pub fn dominates(&self, other: &Self) -> bool {
        other.0.iter().all(|(key, amount)| self.get(key) >= *amount)
    }

    pub fn checked_add(&self, other: &Self) -> Result<Self, AuthorityError> {
        let mut result = self.clone();
        for (key, amount) in &other.0 {
            let next = result
                .get(key)
                .checked_add(*amount)
                .ok_or(AuthorityError::ArithmeticOverflow)?;
            if next == 0 {
                result.0.remove(key);
            } else {
                result.0.insert(key.clone(), next);
            }
        }
        Ok(result)
    }

    pub fn checked_sub(&self, other: &Self) -> Result<Self, AuthorityError> {
        if !self.dominates(other) {
            return Err(AuthorityError::InsufficientAuthority);
        }
        let mut result = self.clone();
        for (key, amount) in &other.0 {
            let next = result.get(key) - *amount;
            if next == 0 {
                result.0.remove(key);
            } else {
                result.0.insert(key.clone(), next);
            }
        }
        Ok(result)
    }
}

impl<K: CanonicalAuthorityKey + Ord> ResourceMultiset<K> {
    fn write_canonical(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(&(self.0.len() as u64).to_le_bytes());
        for (key, amount) in &self.0 {
            key.write_canonical(output);
            output.extend_from_slice(&amount.to_le_bytes());
        }
    }
}

/// Added by the dev merge of 2026-11-18 (DR-138 item 22): the multiset of the token amounts
/// that owner funding draws, debits and keeps as remaining budgets. These amounts are REV, so they
/// are U256 values (D1), while `ResourceMultiset` keeps its u64 authority units. The operations are
/// those of `ResourceMultiset`, with the same errors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenMultiset<K>(pub BTreeMap<K, U256>);

impl<K> Default for TokenMultiset<K> {
    fn default() -> Self { Self(BTreeMap::new()) }
}

impl<K: Ord + Clone> TokenMultiset<K> {
    pub fn get(&self, key: &K) -> U256 { self.0.get(key).copied().unwrap_or(U256::ZERO) }

    pub fn dominates(&self, other: &Self) -> bool {
        other.0.iter().all(|(key, amount)| self.get(key) >= *amount)
    }

    pub fn checked_add(&self, other: &Self) -> Result<Self, AuthorityError> {
        let mut result = self.clone();
        for (key, amount) in &other.0 {
            let next = result
                .get(key)
                .checked_add(*amount)
                .ok_or(AuthorityError::ArithmeticOverflow)?;
            if next.is_zero() {
                result.0.remove(key);
            } else {
                result.0.insert(key.clone(), next);
            }
        }
        Ok(result)
    }

    pub fn checked_sub(&self, other: &Self) -> Result<Self, AuthorityError> {
        let mut result = self.clone();
        for (key, amount) in &other.0 {
            let next = result
                .get(key)
                .checked_sub(*amount)
                .ok_or(AuthorityError::InsufficientAuthority)?;
            if next.is_zero() {
                result.0.remove(key);
            } else {
                result.0.insert(key.clone(), next);
            }
        }
        Ok(result)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(bound(
    serialize = "K: Ord + Serialize",
    deserialize = "K: Ord + Deserialize<'de>"
))]
pub struct AuthorityPhysicalInventory<K: Ord = [u8; 32]> {
    pub balances: ResourceMultiset<K>,
    #[serde(default)]
    pub balance_custody: BTreeMap<K, K>,
    pub stacks: BTreeMap<[u8; 32], Vec<CostSignature>>,
    #[serde(default)]
    pub born_stacks: BTreeMap<[u8; 32], [u8; 32]>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(bound(
    serialize = "K: Ord + Serialize",
    deserialize = "K: Ord + Deserialize<'de>"
))]
pub struct AuthorityPhysicalEventDraw<K: Ord = [u8; 32]> {
    pub event_id: [u8; 32],
    pub balances: ResourceMultiset<K>,
    pub stack_ids: Vec<[u8; 32]>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(bound(
    serialize = "K: Ord + Serialize",
    deserialize = "K: Ord + Deserialize<'de>"
))]
pub struct AuthorityPhysicalSettlement<K: Ord = [u8; 32]> {
    pub draws: Vec<AuthorityPhysicalEventDraw<K>>,
    pub balance_debit: ResourceMultiset<K>,
    pub custody_debit: ResourceMultiset<K>,
    pub stack_pops: BTreeMap<[u8; 32], u64>,
}

impl<K: Ord + Clone> AuthorityPhysicalInventory<K> {
    pub fn insert_balance_lane(
        &mut self,
        lane: K,
        custody: K,
        balance: u64,
    ) -> Result<(), AuthorityError> {
        if self
            .balance_custody
            .get(&lane)
            .is_some_and(|existing| existing != &custody)
        {
            return Err(AuthorityError::PhysicalCustodyMismatch);
        }
        let known = self
            .balance_custody
            .values()
            .any(|existing| existing == &custody);
        if known && self.balances.get(&custody) != balance {
            return Err(AuthorityError::PhysicalCustodyMismatch);
        }
        if !known && balance > 0 {
            self.balances.0.insert(custody.clone(), balance);
        }
        self.balance_custody.insert(lane, custody);
        Ok(())
    }

    pub fn physical_debit(
        &self,
        logical: &ResourceMultiset<K>,
    ) -> Result<ResourceMultiset<K>, AuthorityError> {
        physicalize_balance_debit(logical, &self.balance_custody)
    }

    pub fn logical_balance_view(&self) -> ResourceMultiset<K> {
        logical_balance_view(&self.balances, &self.balance_custody)
    }
}

pub fn physicalize_balance_debit<K: Ord + Clone>(
    logical: &ResourceMultiset<K>,
    balance_custody: &BTreeMap<K, K>,
) -> Result<ResourceMultiset<K>, AuthorityError> {
    let mut physical = ResourceMultiset::default();
    for (lane, amount) in &logical.0 {
        let custody = balance_custody
            .get(lane)
            .ok_or(AuthorityError::UnknownPhysicalCustody)?;
        let total = physical
            .get(custody)
            .checked_add(*amount)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        if total > 0 {
            physical.0.insert(custody.clone(), total);
        }
    }
    Ok(physical)
}

pub fn logical_balance_view<K: Ord + Clone>(
    physical: &ResourceMultiset<K>,
    balance_custody: &BTreeMap<K, K>,
) -> ResourceMultiset<K> {
    ResourceMultiset(
        balance_custody
            .iter()
            .filter_map(|(lane, custody)| {
                let balance = physical.get(custody);
                (balance > 0).then(|| (lane.clone(), balance))
            })
            .collect(),
    )
}

fn add_signature_atoms(
    target: &mut ResourceMultiset<[u8; 32]>,
    signatures: &mut BTreeMap<[u8; 32], CostSignature>,
    signature: &CostSignature,
    amount: u64,
) -> Result<(), AuthorityError> {
    for atom in signature_atoms(signature)? {
        let key = cost_signature_to_sig(&atom)?.lane_hash();
        match signatures.get(&key) {
            Some(existing) if existing != &atom => {
                return Err(AuthorityError::EventSignatureConflict);
            }
            Some(_) => {}
            None => {
                signatures.insert(key, atom);
            }
        }
        let next = target
            .get(&key)
            .checked_add(amount)
            .ok_or(AuthorityError::ArithmeticOverflow)?;
        target.0.insert(key, next);
    }
    Ok(())
}

pub fn verify_physical_settlement(
    events: &[AuthorityEvent<[u8; 32]>],
    signatures: &BTreeMap<[u8; 32], CostSignature>,
    inventory: &AuthorityPhysicalInventory<[u8; 32]>,
    draws: &[AuthorityPhysicalEventDraw<[u8; 32]>],
) -> Result<AuthorityPhysicalSettlement<[u8; 32]>, AuthorityError> {
    if events.len() != draws.len() {
        return Err(AuthorityError::SettlementPresentationMismatch);
    }
    let mut remaining = inventory.balances.clone();
    let mut stack_positions = BTreeMap::<[u8; 32], usize>::new();
    let mut balance_debit = ResourceMultiset::default();
    let mut custody_debit = ResourceMultiset::default();
    let mut stack_pops = BTreeMap::<[u8; 32], u64>::new();
    let event_positions = events
        .iter()
        .enumerate()
        .map(|(index, event)| (event.event_id, index))
        .collect::<BTreeMap<_, _>>();
    let mut born_available_after = BTreeMap::new();
    for (stack_id, produce_hash) in &inventory.born_stacks {
        let cells = inventory
            .stacks
            .get(stack_id)
            .ok_or(AuthorityError::UnknownStackResource)?;
        let mut available_after = None;
        for index in 0..cells.len() {
            let transfer = stack_transfer_event_id(produce_hash, index as u64);
            let position = *event_positions
                .get(&transfer)
                .ok_or(AuthorityError::SettlementPresentationMismatch)?;
            available_after =
                Some(available_after.map_or(position, |prior: usize| prior.max(position)));
        }
        born_available_after.insert(
            *stack_id,
            available_after.ok_or(AuthorityError::MissingSignature)?,
        );
    }

    for (event_index, (event, draw)) in events.iter().zip(draws).enumerate() {
        event.verify_authority()?;
        if event.event_id != draw.event_id {
            return Err(AuthorityError::SettlementPresentationMismatch);
        }
        if draw.stack_ids.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(AuthorityError::NonCanonicalStackDraw);
        }
        let physical_draw = inventory.physical_debit(&draw.balances)?;
        remaining = remaining.checked_sub(&physical_draw)?;
        balance_debit = balance_debit.checked_add(&draw.balances)?;
        custody_debit = custody_debit.checked_add(&physical_draw)?;

        let mut expected = ResourceMultiset::default();
        let mut expected_signatures = BTreeMap::new();
        for atom in event_atoms(event)? {
            add_signature_atoms(&mut expected, &mut expected_signatures, &atom, 1)?;
        }

        let mut presented = ResourceMultiset::default();
        let mut presented_signatures = BTreeMap::new();
        for (key, amount) in &draw.balances.0 {
            let signature = signatures
                .get(key)
                .ok_or(AuthorityError::UnknownPhysicalSignature)?;
            if cost_signature_to_sig(signature)?.lane_hash() != *key {
                return Err(AuthorityError::EventSignatureConflict);
            }
            add_signature_atoms(
                &mut presented,
                &mut presented_signatures,
                signature,
                *amount,
            )?;
        }
        for stack_id in &draw.stack_ids {
            if born_available_after
                .get(stack_id)
                .is_some_and(|available_after| event_index <= *available_after)
            {
                return Err(AuthorityError::PhysicalAuthorityMismatch);
            }
            let cells = inventory
                .stacks
                .get(stack_id)
                .ok_or(AuthorityError::UnknownStackResource)?;
            let position = stack_positions.entry(*stack_id).or_default();
            let signature = cells
                .get(*position)
                .ok_or(AuthorityError::ExhaustedStackResource)?;
            add_signature_atoms(&mut presented, &mut presented_signatures, signature, 1)?;
            *position += 1;
            *stack_pops.entry(*stack_id).or_default() += 1;
        }
        if presented != expected || presented_signatures != expected_signatures {
            return Err(AuthorityError::PhysicalAuthorityMismatch);
        }
    }

    Ok(AuthorityPhysicalSettlement {
        draws: draws.to_vec(),
        balance_debit,
        custody_debit,
        stack_pops,
    })
}

#[derive(Clone)]
enum PhysicalCandidate {
    Balance { lane: [u8; 32], custody: [u8; 32] },
    Stack([u8; 32]),
}

type PhysicalSearchState = (
    usize,
    Vec<([u8; 32], u64)>,
    Vec<([u8; 32], u64)>,
    Vec<([u8; 32], usize)>,
    Vec<[u8; 32]>,
);

#[derive(Clone)]
struct PhysicalSearchNode {
    event_index: usize,
    event_remaining: ResourceMultiset<[u8; 32]>,
    balances: ResourceMultiset<[u8; 32]>,
    stack_positions: BTreeMap<[u8; 32], usize>,
    event_balances: ResourceMultiset<[u8; 32]>,
    event_stacks: BTreeSet<[u8; 32]>,
    draws: Option<Arc<PhysicalDrawLink>>,
}

struct PhysicalDrawLink {
    previous: Option<Arc<PhysicalDrawLink>>,
    draw: AuthorityPhysicalEventDraw<[u8; 32]>,
}

enum PhysicalSearchWork {
    Search(PhysicalSearchNode),
    MarkFailed(PhysicalSearchState),
}

#[allow(clippy::too_many_arguments)]
fn search_physical_settlement(
    events: &[AuthorityEvent<[u8; 32]>],
    expected: &[ResourceMultiset<[u8; 32]>],
    balance_atoms: &BTreeMap<[u8; 32], ResourceMultiset<[u8; 32]>>,
    balance_custody: &BTreeMap<[u8; 32], [u8; 32]>,
    stack_atoms: &BTreeMap<[u8; 32], Vec<ResourceMultiset<[u8; 32]>>>,
    event_index: usize,
    event_remaining: ResourceMultiset<[u8; 32]>,
    balances: ResourceMultiset<[u8; 32]>,
    stack_positions: BTreeMap<[u8; 32], usize>,
    event_balances: ResourceMultiset<[u8; 32]>,
    event_stacks: BTreeSet<[u8; 32]>,
    born_available_after: &BTreeMap<[u8; 32], usize>,
    failed: &mut BTreeSet<PhysicalSearchState>,
) -> Result<Option<Vec<AuthorityPhysicalEventDraw<[u8; 32]>>>, AuthorityError> {
    let initial = PhysicalSearchNode {
        event_index,
        event_remaining,
        balances,
        stack_positions,
        event_balances,
        event_stacks,
        draws: None,
    };
    let mut work = vec![PhysicalSearchWork::Search(initial)];

    while let Some(next_work) = work.pop() {
        let mut node = match next_work {
            PhysicalSearchWork::Search(node) => node,
            PhysicalSearchWork::MarkFailed(state) => {
                failed.insert(state);
                continue;
            }
        };

        if node.event_index == events.len() {
            if !node.event_remaining.0.is_empty() {
                continue;
            }
            let mut draws = Vec::with_capacity(events.len());
            let mut link = node.draws;
            while let Some(current) = link {
                draws.push(current.draw.clone());
                link = current.previous.clone();
            }
            draws.reverse();
            return Ok(Some(draws));
        }

        if node.event_remaining.0.is_empty() {
            let next_index = node
                .event_index
                .checked_add(1)
                .ok_or(AuthorityError::ArithmeticOverflow)?;
            let next_expected = expected.get(next_index);
            let draw = AuthorityPhysicalEventDraw {
                event_id: events[node.event_index].event_id,
                balances: std::mem::take(&mut node.event_balances),
                stack_ids: std::mem::take(&mut node.event_stacks).into_iter().collect(),
            };
            node.event_index = next_index;
            node.event_remaining = next_expected.cloned().unwrap_or_default();
            node.draws = Some(Arc::new(PhysicalDrawLink {
                previous: node.draws,
                draw,
            }));
            work.push(PhysicalSearchWork::Search(node));
            continue;
        }

        let state = (
            node.event_index,
            node.event_remaining
                .0
                .iter()
                .map(|(key, amount)| (*key, *amount))
                .collect(),
            node.balances
                .0
                .iter()
                .map(|(key, amount)| (*key, *amount))
                .collect(),
            node.stack_positions
                .iter()
                .map(|(key, position)| (*key, *position))
                .collect(),
            node.event_stacks.iter().copied().collect(),
        );
        if failed.contains(&state) {
            continue;
        }

        let Some(pivot) = node.event_remaining.0.keys().next().copied() else {
            continue;
        };
        let mut candidates =
            Vec::<(std::cmp::Reverse<u64>, u8, [u8; 32], PhysicalCandidate)>::new();
        for (lane, custody) in balance_custody {
            if node.balances.get(custody) == 0 {
                continue;
            }
            let Some(atoms) = balance_atoms.get(lane) else {
                return Ok(None);
            };
            if atoms.get(&pivot) > 0 && node.event_remaining.dominates(atoms) {
                candidates.push((
                    std::cmp::Reverse(atoms.0.values().copied().sum()),
                    1,
                    *lane,
                    PhysicalCandidate::Balance {
                        lane: *lane,
                        custody: *custody,
                    },
                ));
            }
        }
        for (stack_id, cells) in stack_atoms {
            if node.event_stacks.contains(stack_id) {
                continue;
            }
            if born_available_after
                .get(stack_id)
                .is_some_and(|available_after| node.event_index <= *available_after)
            {
                continue;
            }
            let position = node
                .stack_positions
                .get(stack_id)
                .copied()
                .unwrap_or_default();
            let Some(atoms) = cells.get(position) else {
                continue;
            };
            if atoms.get(&pivot) > 0 && node.event_remaining.dominates(atoms) {
                candidates.push((
                    std::cmp::Reverse(atoms.0.values().copied().sum()),
                    0,
                    *stack_id,
                    PhysicalCandidate::Stack(*stack_id),
                ));
            }
        }
        candidates.sort_by_key(|candidate| (candidate.0, candidate.1, candidate.2));
        work.push(PhysicalSearchWork::MarkFailed(state));

        for (_, _, _, candidate) in candidates.into_iter().rev() {
            let mut next = node.clone();
            let atoms = match candidate {
                PhysicalCandidate::Balance { lane, custody } => {
                    let Some(balances) = next
                        .balances
                        .checked_sub(&ResourceMultiset::singleton(custody, 1))
                        .ok()
                    else {
                        return Ok(None);
                    };
                    next.balances = balances;
                    let Some(event_balances) = next
                        .event_balances
                        .checked_add(&ResourceMultiset::singleton(lane, 1))
                        .ok()
                    else {
                        return Ok(None);
                    };
                    next.event_balances = event_balances;
                    let Some(atoms) = balance_atoms.get(&lane) else {
                        return Ok(None);
                    };
                    atoms.clone()
                }
                PhysicalCandidate::Stack(stack_id) => {
                    let position = next.stack_positions.entry(stack_id).or_default();
                    let Some(atoms) = stack_atoms
                        .get(&stack_id)
                        .and_then(|cells| cells.get(*position))
                    else {
                        return Ok(None);
                    };
                    let atoms = atoms.clone();
                    *position += 1;
                    next.event_stacks.insert(stack_id);
                    atoms
                }
            };
            let Some(event_remaining) = next.event_remaining.checked_sub(&atoms).ok() else {
                return Ok(None);
            };
            next.event_remaining = event_remaining;
            work.push(PhysicalSearchWork::Search(next));
        }
    }

    Ok(None)
}

pub fn allocate_physical_settlement(
    events: &[AuthorityEvent<[u8; 32]>],
    signatures: &BTreeMap<[u8; 32], CostSignature>,
    inventory: &AuthorityPhysicalInventory<[u8; 32]>,
) -> Result<AuthorityPhysicalSettlement<[u8; 32]>, AuthorityError> {
    let mut atom_signatures = BTreeMap::new();
    let mut expected = Vec::with_capacity(events.len());
    for event in events {
        event.verify_authority()?;
        let mut atoms = ResourceMultiset::default();
        for atom in event_atoms(event)? {
            add_signature_atoms(&mut atoms, &mut atom_signatures, &atom, 1)?;
        }
        expected.push(atoms);
    }
    let mut balance_atoms = BTreeMap::new();
    for key in inventory.balance_custody.keys() {
        let signature = signatures
            .get(key)
            .ok_or(AuthorityError::UnknownPhysicalSignature)?;
        if cost_signature_to_sig(signature)?.lane_hash() != *key {
            return Err(AuthorityError::EventSignatureConflict);
        }
        let mut atoms = ResourceMultiset::default();
        add_signature_atoms(&mut atoms, &mut atom_signatures, signature, 1)?;
        balance_atoms.insert(*key, atoms);
    }
    let mut stack_atoms = BTreeMap::new();
    for (stack_id, cells) in &inventory.stacks {
        let mut prepared = Vec::with_capacity(cells.len());
        for cell in cells {
            let mut atoms = ResourceMultiset::default();
            add_signature_atoms(&mut atoms, &mut atom_signatures, cell, 1)?;
            prepared.push(atoms);
        }
        stack_atoms.insert(*stack_id, prepared);
    }
    let event_positions = events
        .iter()
        .enumerate()
        .map(|(index, event)| (event.event_id, index))
        .collect::<BTreeMap<_, _>>();
    let mut born_available_after = BTreeMap::new();
    for (stack_id, produce_hash) in &inventory.born_stacks {
        let cells = inventory
            .stacks
            .get(stack_id)
            .ok_or(AuthorityError::UnknownStackResource)?;
        let mut available_after = None;
        for index in 0..cells.len() {
            let transfer = stack_transfer_event_id(produce_hash, index as u64);
            let position = *event_positions
                .get(&transfer)
                .ok_or(AuthorityError::SettlementPresentationMismatch)?;
            available_after =
                Some(available_after.map_or(position, |prior: usize| prior.max(position)));
        }
        born_available_after.insert(
            *stack_id,
            available_after.ok_or(AuthorityError::MissingSignature)?,
        );
    }
    let draws = search_physical_settlement(
        events,
        &expected,
        &balance_atoms,
        &inventory.balance_custody,
        &stack_atoms,
        0,
        expected.first().cloned().unwrap_or_default(),
        inventory.balances.clone(),
        BTreeMap::new(),
        ResourceMultiset::default(),
        BTreeSet::new(),
        &born_available_after,
        &mut BTreeSet::new(),
    )?
    .ok_or(AuthorityError::InsufficientAuthority)?;
    verify_physical_settlement(events, signatures, inventory, &draws)
}

pub fn apply_physical_settlement(
    inventory: &mut AuthorityPhysicalInventory<[u8; 32]>,
    settlement: &AuthorityPhysicalSettlement<[u8; 32]>,
) -> Result<(), AuthorityError> {
    inventory.balances = inventory.balances.checked_sub(&settlement.custody_debit)?;
    for (stack_id, pop_count) in &settlement.stack_pops {
        let cells = inventory
            .stacks
            .get_mut(stack_id)
            .ok_or(AuthorityError::UnknownStackResource)?;
        let pop_count =
            usize::try_from(*pop_count).map_err(|_| AuthorityError::ArithmeticOverflow)?;
        if pop_count > cells.len() {
            return Err(AuthorityError::ExhaustedStackResource);
        }
        cells.drain(..pop_count);
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UnprovableDemand {
    RecursiveDequotation,
    DynamicAuthority,
    UnboundedControlFlow,
    UnsupportedSyntax,
}

impl UnprovableDemand {
    pub fn tag(&self) -> u8 {
        match self {
            Self::RecursiveDequotation => 0,
            Self::DynamicAuthority => 1,
            Self::UnboundedControlFlow => 2,
            Self::UnsupportedSyntax => 3,
        }
    }

    pub fn from_tag(tag: u8) -> Result<Self, AuthorityError> {
        match tag {
            0 => Ok(Self::RecursiveDequotation),
            1 => Ok(Self::DynamicAuthority),
            2 => Ok(Self::UnboundedControlFlow),
            3 => Ok(Self::UnsupportedSyntax),
            _ => Err(AuthorityError::InvalidUnprovableDemand),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DemandBound<K: Ord> {
    Exact(ResourceMultiset<K>),
    FiniteUpperBound {
        bound: ResourceMultiset<K>,
        proof: Vec<u8>,
    },
    Unprovable(UnprovableDemand),
}

impl<K: CanonicalAuthorityKey + Ord> DemandBound<K> {
    fn write_canonical(&self, output: &mut Vec<u8>) {
        match self {
            Self::Exact(bound) => {
                output.push(0);
                bound.write_canonical(output);
            }
            Self::FiniteUpperBound { bound, proof } => {
                output.push(1);
                bound.write_canonical(output);
                output.extend_from_slice(&(proof.len() as u64).to_le_bytes());
                output.extend_from_slice(proof);
            }
            Self::Unprovable(reason) => {
                output.push(2);
                output.push(reason.tag());
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FundingCertificate<K: Ord> {
    pub protocol_version: u32,
    pub program_hash: [u8; 32],
    pub pre_state_root: [u8; 32],
    pub reservation_id: [u8; 32],
    pub demand: DemandBound<K>,
    pub allocation: ResourceMultiset<K>,
    #[serde(default)]
    pub stack_reservations: BTreeMap<[u8; 32], u64>,
    #[serde(default)]
    pub fee_allocation: ResourceMultiset<K>,
    pub fee_plan: Option<super::monetary_allocation::MonetaryFeeEvidence>,
    #[serde(default)]
    pub fee_recipient: Vec<u8>,
    pub byte_cost_schedule_version: u32,
    pub byte_cost_schedule_digest: [u8; 32],
    pub byte_cost_bound: u64,
    pub byte_allocation: ResourceMultiset<K>,
}

impl<K: CanonicalAuthorityKey + Ord + Clone + Eq> FundingCertificate<K> {
    pub fn verify(
        &self,
        protocol_version: u32,
        program_hash: [u8; 32],
        pre_state_root: [u8; 32],
        available: &ResourceMultiset<K>,
    ) -> Result<(), AuthorityError> {
        self.verify_with(
            protocol_version,
            program_hash,
            pre_state_root,
            available,
            |_, _| false,
        )
    }

    pub fn verify_with<F>(
        &self,
        protocol_version: u32,
        program_hash: [u8; 32],
        pre_state_root: [u8; 32],
        available: &ResourceMultiset<K>,
        verify_finite_bound: F,
    ) -> Result<(), AuthorityError>
    where
        F: FnOnce(&ResourceMultiset<K>, &[u8]) -> bool,
    {
        self.verify_with_allocation(
            protocol_version,
            program_hash,
            pre_state_root,
            available,
            verify_finite_bound,
            |demand, allocation| demand == allocation,
        )
    }

    pub fn verify_with_allocation<F, A>(
        &self,
        protocol_version: u32,
        program_hash: [u8; 32],
        pre_state_root: [u8; 32],
        available: &ResourceMultiset<K>,
        verify_finite_bound: F,
        verify_allocation: A,
    ) -> Result<(), AuthorityError>
    where
        F: FnOnce(&ResourceMultiset<K>, &[u8]) -> bool,
        A: FnOnce(&ResourceMultiset<K>, &ResourceMultiset<K>) -> bool,
    {
        if self.protocol_version != protocol_version {
            return Err(AuthorityError::ProtocolVersionMismatch);
        }
        if self.program_hash != program_hash {
            return Err(AuthorityError::ProgramHashMismatch);
        }
        if self.pre_state_root != pre_state_root {
            return Err(AuthorityError::PreStateMismatch);
        }
        if self.byte_cost_schedule_version != super::byte_accounting::BYTE_COST_SCHEDULE_VERSION
            || self.byte_cost_schedule_digest != super::byte_accounting::byte_cost_schedule_digest()
        {
            return Err(AuthorityError::ProtocolVersionMismatch);
        }
        self.verify_stack_reservations()?;
        let reservation = match &self.demand {
            DemandBound::Exact(bound) => bound,
            DemandBound::FiniteUpperBound { bound, proof } if proof.is_empty() => {
                return Err(AuthorityError::MissingBoundProof);
            }
            DemandBound::FiniteUpperBound { bound, proof } if verify_finite_bound(bound, proof) => {
                bound
            }
            DemandBound::FiniteUpperBound { .. } => {
                return Err(AuthorityError::InvalidBoundProof);
            }
            DemandBound::Unprovable(_) => return Err(AuthorityError::UnprovableDemand),
        };
        if !verify_allocation(reservation, &self.allocation) {
            return Err(AuthorityError::AllocationMismatch);
        }
        let total_allocation = self
            .allocation
            .checked_add(&self.byte_allocation)?
            .checked_add(&self.fee_allocation)?;
        if !available.dominates(&total_allocation) {
            return Err(AuthorityError::InsufficientAuthority);
        }
        Ok(())
    }

    pub fn verify_with_custody<F, A>(
        &self,
        protocol_version: u32,
        program_hash: [u8; 32],
        pre_state_root: [u8; 32],
        available: &ResourceMultiset<K>,
        balance_custody: &BTreeMap<K, K>,
        verify_finite_bound: F,
        verify_allocation: A,
    ) -> Result<(), AuthorityError>
    where
        F: FnOnce(&ResourceMultiset<K>, &[u8]) -> bool,
        A: FnOnce(&ResourceMultiset<K>, &ResourceMultiset<K>) -> bool,
    {
        let logical_available = logical_balance_view(available, balance_custody);
        self.verify_with_allocation(
            protocol_version,
            program_hash,
            pre_state_root,
            &logical_available,
            verify_finite_bound,
            verify_allocation,
        )?;
        let total_allocation = self
            .allocation
            .checked_add(&self.byte_allocation)?
            .checked_add(&self.fee_allocation)?;
        let custody_allocation = physicalize_balance_debit(&total_allocation, balance_custody)?;
        if !available.dominates(&custody_allocation) {
            return Err(AuthorityError::InsufficientAuthority);
        }
        Ok(())
    }

    pub fn verify_stack_reservations(&self) -> Result<(), AuthorityError> {
        if self.stack_reservations.values().any(|count| *count == 0) {
            return Err(AuthorityError::SettlementPresentationMismatch);
        }
        Ok(())
    }

    pub fn certificate_id(&self) -> [u8; 32] {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(CERTIFICATE_DOMAIN);
        bytes.extend_from_slice(&self.protocol_version.to_le_bytes());
        bytes.extend_from_slice(&self.program_hash);
        bytes.extend_from_slice(&self.pre_state_root);
        bytes.extend_from_slice(&self.reservation_id);
        self.demand.write_canonical(&mut bytes);
        self.allocation.write_canonical(&mut bytes);
        bytes.extend_from_slice(&(self.stack_reservations.len() as u64).to_le_bytes());
        for (stack_id, count) in &self.stack_reservations {
            bytes.extend_from_slice(stack_id);
            bytes.extend_from_slice(&count.to_le_bytes());
        }
        self.fee_allocation.write_canonical(&mut bytes);
        match &self.fee_plan {
            Some(plan) => {
                bytes.push(1);
                plan.write_canonical(&mut bytes);
            }
            None => bytes.push(0),
        }
        bytes.extend_from_slice(&(self.fee_recipient.len() as u64).to_le_bytes());
        bytes.extend_from_slice(&self.fee_recipient);
        bytes.extend_from_slice(&self.byte_cost_schedule_version.to_le_bytes());
        bytes.extend_from_slice(&self.byte_cost_schedule_digest);
        bytes.extend_from_slice(&self.byte_cost_bound.to_le_bytes());
        self.byte_allocation.write_canonical(&mut bytes);
        Blake2b256::hash(bytes)
            .try_into()
            .expect("Blake2b-256 digest length")
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorityEvent<K: Ord> {
    pub event_id: [u8; 32],
    pub authority: CostAuthority,
    pub debit: ResourceMultiset<K>,
}

#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Serialize,
    Deserialize
)]
pub enum AuthorityByteEventKind {
    ProduceIntroduction,
    ConsumeIntroduction,
    Comm,
}

impl AuthorityByteEventKind {
    pub fn tag(self) -> u8 {
        match self {
            Self::ProduceIntroduction => 0,
            Self::ConsumeIntroduction => 1,
            Self::Comm => 2,
        }
    }

    pub fn from_tag(tag: u8) -> Result<Self, AuthorityError> {
        match tag {
            0 => Ok(Self::ProduceIntroduction),
            1 => Ok(Self::ConsumeIntroduction),
            2 => Ok(Self::Comm),
            _ => Err(AuthorityError::InvalidByteEventKind),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorityByteEvent {
    pub event_id: [u8; 32],
    pub kind: AuthorityByteEventKind,
    pub authority: CostAuthority,
    pub amount: u64,
}

impl AuthorityByteEvent {
    pub fn verify_authority(&self) -> Result<(), AuthorityError> {
        if self.amount == 0 {
            return Err(AuthorityError::InvalidByteEventAmount);
        }
        if canonical_authority(&self.authority)? != self.authority {
            return Err(AuthorityError::NonCanonicalAuthority);
        }
        Ok(())
    }

    fn funding_event(&self) -> Result<AuthorityEvent<[u8; 32]>, AuthorityError> {
        Ok(AuthorityEvent {
            event_id: self.event_id,
            authority: self.authority.clone(),
            debit: authority_demand(&self.authority)?,
        })
    }

    pub(super) fn canonical_key(&self) -> Vec<u8> {
        let mut key = Vec::new();
        key.extend_from_slice(&self.event_id);
        key.push(self.kind.tag());
        let encoded = self.authority.encode_to_vec();
        key.extend_from_slice(&(encoded.len() as u64).to_le_bytes());
        key.extend_from_slice(&encoded);
        key.extend_from_slice(&self.amount.to_le_bytes());
        key
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorityStackBirth {
    pub produce_hash: [u8; 32],
    pub cells: Vec<CostSignature>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorityBornStack {
    pub stack_id: [u8; 32],
    pub produce_hash: [u8; 32],
    pub cells: Vec<CostSignature>,
}

impl AuthorityEvent<[u8; 32]> {
    pub fn verify_authority(&self) -> Result<(), AuthorityError> {
        if canonical_authority(&self.authority)? != self.authority {
            return Err(AuthorityError::NonCanonicalAuthority);
        }
        let declared = authority_demand(&self.authority)?;
        if declared != self.debit {
            return Err(AuthorityError::EventDebitMismatch);
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthorityCostWitness<K: Ord> {
    pub protocol_version: u32,
    pub certificate_id: [u8; 32],
    pub pre_state_root: [u8; 32],
    pub post_state_root: [u8; 32],
    pub events: Vec<AuthorityEvent<K>>,
    pub realized: ResourceMultiset<K>,
    pub settlement: ResourceMultiset<K>,
    #[serde(default)]
    pub physical_draws: Vec<AuthorityPhysicalEventDraw<K>>,
    #[serde(default)]
    pub born_stacks: Vec<AuthorityBornStack>,
    pub byte_cost_schedule_version: u32,
    pub byte_cost_schedule_digest: [u8; 32],
    pub byte_events: Vec<AuthorityByteEvent>,
    pub byte_cost: u64,
    pub byte_settlement: ResourceMultiset<K>,
}

impl<K: CanonicalAuthorityKey + Ord + Clone + Eq> AuthorityCostWitness<K> {
    pub fn verify_structure(&self) -> Result<(), AuthorityError> {
        let mut identities = BTreeSet::new();
        let mut realized = ResourceMultiset::default();
        for event in &self.events {
            if !identities.insert(event.event_id) {
                return Err(AuthorityError::NonCanonicalEventOrder);
            }
            realized = realized.checked_add(&event.debit)?;
        }
        if realized != self.realized {
            return Err(AuthorityError::RealizedCostMismatch);
        }
        let mut byte_identities = BTreeMap::new();
        let mut byte_cost = 0_u64;
        let mut previous_byte_key = None;
        for event in &self.byte_events {
            event.verify_authority()?;
            let key = event.canonical_key();
            if previous_byte_key
                .as_ref()
                .is_some_and(|previous| previous > &key)
            {
                return Err(AuthorityError::NonCanonicalEventOrder);
            }
            previous_byte_key = Some(key);
            match byte_identities.get(&event.event_id) {
                Some(existing)
                    if existing != &(event.kind, event.authority.clone(), event.amount) =>
                {
                    return Err(AuthorityError::EventIdentityConflict);
                }
                Some(_) => {}
                None => {
                    byte_identities.insert(
                        event.event_id,
                        (event.kind, event.authority.clone(), event.amount),
                    );
                }
            }
            byte_cost = byte_cost
                .checked_add(event.amount)
                .ok_or(AuthorityError::ArithmeticOverflow)?;
        }
        if byte_cost != self.byte_cost {
            return Err(AuthorityError::ByteCostMismatch);
        }
        if !self.physical_draws.is_empty()
            && (self.physical_draws.len() != self.events.len()
                || self
                    .events
                    .iter()
                    .zip(&self.physical_draws)
                    .any(|(event, draw)| {
                        event.event_id != draw.event_id
                            || draw.stack_ids.windows(2).any(|pair| pair[0] >= pair[1])
                    }))
        {
            return Err(AuthorityError::SettlementPresentationMismatch);
        }
        if self
            .born_stacks
            .windows(2)
            .any(|pair| pair[0].stack_id >= pair[1].stack_id)
        {
            return Err(AuthorityError::SettlementPresentationMismatch);
        }
        let event_ids = self
            .events
            .iter()
            .map(|event| event.event_id)
            .collect::<BTreeSet<_>>();
        for birth in &self.born_stacks {
            if birth.cells.is_empty() {
                return Err(AuthorityError::MissingSignature);
            }
            for (index, cell) in birth.cells.iter().enumerate() {
                let cell = canonical_cost_signature(cell)?;
                if cost_signature_to_sig(&cell)? == Sig::Unit {
                    return Err(AuthorityError::NonCanonicalSignature);
                }
                if !event_ids.contains(&stack_transfer_event_id(&birth.produce_hash, index as u64))
                {
                    return Err(AuthorityError::SettlementPresentationMismatch);
                }
            }
        }
        Ok(())
    }

    pub fn verify(&self, certificate: &FundingCertificate<K>) -> Result<(), AuthorityError> {
        self.verify_with_settlement(certificate, |_, realized, _| Ok(realized.clone()))
    }

    pub fn verify_with_settlement<F>(
        &self,
        certificate: &FundingCertificate<K>,
        settle: F,
    ) -> Result<(), AuthorityError>
    where
        F: FnOnce(
            &[AuthorityEvent<K>],
            &ResourceMultiset<K>,
            &ResourceMultiset<K>,
        ) -> Result<ResourceMultiset<K>, AuthorityError>,
    {
        if self.protocol_version != certificate.protocol_version {
            return Err(AuthorityError::ProtocolVersionMismatch);
        }
        if self.byte_cost_schedule_version != certificate.byte_cost_schedule_version
            || self.byte_cost_schedule_digest != certificate.byte_cost_schedule_digest
            || self.byte_cost > certificate.byte_cost_bound
            || !certificate.byte_allocation.dominates(&self.byte_settlement)
        {
            return Err(AuthorityError::SettlementMismatch);
        }
        if self.certificate_id != certificate.certificate_id() {
            return Err(AuthorityError::CertificateMismatch);
        }
        if self.pre_state_root != certificate.pre_state_root {
            return Err(AuthorityError::PreStateMismatch);
        }
        certificate.verify_stack_reservations()?;
        self.verify_structure()?;
        let demand = match &certificate.demand {
            DemandBound::Exact(bound) | DemandBound::FiniteUpperBound { bound, .. } => bound,
            DemandBound::Unprovable(_) => return Err(AuthorityError::UnprovableDemand),
        };
        if !demand.dominates(&self.realized) {
            return Err(AuthorityError::RealizedCostExceedsReservation);
        }
        let expected_settlement = settle(&self.events, &self.realized, &certificate.allocation)?;
        if expected_settlement != self.settlement {
            return Err(AuthorityError::SettlementMismatch);
        }
        if !certificate.allocation.dominates(&self.settlement) {
            return Err(AuthorityError::SettlementExceedsReservation);
        }
        let mut stack_pops = BTreeMap::<[u8; 32], u64>::new();
        for draw in &self.physical_draws {
            for stack_id in &draw.stack_ids {
                let count = stack_pops.entry(*stack_id).or_default();
                *count = count
                    .checked_add(1)
                    .ok_or(AuthorityError::ArithmeticOverflow)?;
            }
        }
        if stack_pops.iter().any(|(stack_id, count)| {
            let reserved = certificate
                .stack_reservations
                .get(stack_id)
                .copied()
                .unwrap_or_default();
            let born = self
                .born_stacks
                .iter()
                .find(|birth| birth.stack_id == *stack_id)
                .map(|birth| birth.cells.len() as u64)
                .unwrap_or_default();
            reserved
                .checked_add(born)
                .is_none_or(|available| available < *count)
        }) {
            return Err(AuthorityError::SettlementExceedsReservation);
        }
        Ok(())
    }

    pub fn refund(
        &self,
        certificate: &FundingCertificate<K>,
    ) -> Result<ResourceMultiset<K>, AuthorityError> {
        certificate
            .allocation
            .checked_sub(&self.settlement)?
            .checked_add(
                &certificate
                    .byte_allocation
                    .checked_sub(&self.byte_settlement)?,
            )
    }

    pub fn witness_id(&self) -> [u8; 32] {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(WITNESS_DOMAIN);
        bytes.extend_from_slice(&self.protocol_version.to_le_bytes());
        bytes.extend_from_slice(&self.certificate_id);
        bytes.extend_from_slice(&self.pre_state_root);
        bytes.extend_from_slice(&self.post_state_root);
        bytes.extend_from_slice(&(self.events.len() as u64).to_le_bytes());
        for event in &self.events {
            bytes.extend_from_slice(&event.event_id);
            let authority = canonical_authority(&event.authority)
                .expect("verified authority witness contains canonical authority");
            let encoded = authority.encode_to_vec();
            bytes.extend_from_slice(&(encoded.len() as u64).to_le_bytes());
            bytes.extend_from_slice(&encoded);
            event.debit.write_canonical(&mut bytes);
        }
        self.realized.write_canonical(&mut bytes);
        self.settlement.write_canonical(&mut bytes);
        bytes.extend_from_slice(&(self.physical_draws.len() as u64).to_le_bytes());
        for draw in &self.physical_draws {
            bytes.extend_from_slice(&draw.event_id);
            draw.balances.write_canonical(&mut bytes);
            bytes.extend_from_slice(&(draw.stack_ids.len() as u64).to_le_bytes());
            for stack_id in &draw.stack_ids {
                bytes.extend_from_slice(stack_id);
            }
        }
        bytes.extend_from_slice(&(self.born_stacks.len() as u64).to_le_bytes());
        for birth in &self.born_stacks {
            bytes.extend_from_slice(&birth.stack_id);
            bytes.extend_from_slice(&birth.produce_hash);
            bytes.extend_from_slice(&(birth.cells.len() as u64).to_le_bytes());
            for cell in &birth.cells {
                let encoded = canonical_cost_signature(cell)
                    .expect("verified authority witness contains canonical born stack")
                    .encode_to_vec();
                bytes.extend_from_slice(&(encoded.len() as u64).to_le_bytes());
                bytes.extend_from_slice(&encoded);
            }
        }
        bytes.extend_from_slice(&self.byte_cost_schedule_version.to_le_bytes());
        bytes.extend_from_slice(&self.byte_cost_schedule_digest);
        bytes.extend_from_slice(&(self.byte_events.len() as u64).to_le_bytes());
        for event in &self.byte_events {
            bytes.extend_from_slice(&event.canonical_key());
        }
        bytes.extend_from_slice(&self.byte_cost.to_le_bytes());
        self.byte_settlement.write_canonical(&mut bytes);
        Blake2b256::hash(bytes)
            .try_into()
            .expect("Blake2b-256 digest length")
    }
}

impl AuthorityCostWitness<[u8; 32]> {
    pub fn verify_event_authorities(&self) -> Result<(), AuthorityError> {
        self.events
            .iter()
            .try_for_each(AuthorityEvent::verify_authority)?;
        self.byte_events
            .iter()
            .try_for_each(AuthorityByteEvent::verify_authority)
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum AuthorityError {
    #[error("cost authority is missing a signature")]
    MissingSignature,
    #[error("a billable communication has no cost-authority wrapper")]
    MissingAuthority,
    #[error("cost authority contains an unresolved bound signature")]
    UnresolvedBoundLevel,
    #[error("cost authority contains a malformed compound signature")]
    MalformedCompound,
    #[error("cost authority contains a non-canonical signature")]
    NonCanonicalSignature,
    #[error("cost authority regions are not in canonical order")]
    NonCanonicalAuthority,
    #[error("runtime funding signature cannot be represented by the cost-accounting grammar")]
    UnsupportedFundingSignature,
    #[error("cost authority region identity must be exactly 32 bytes")]
    InvalidRegionIdentity,
    #[error("cost authority region identity maps to conflicting signatures")]
    RegionIdentityConflict,
    #[error("one COMM identity maps to conflicting authority demands")]
    EventIdentityConflict,
    #[error("one authority lane maps to conflicting canonical signatures")]
    EventSignatureConflict,
    #[error("a COMM debit is not justified by its wrapper authority")]
    EventDebitMismatch,
    #[error("a byte-accounting event kind is not recognized")]
    InvalidByteEventKind,
    #[error("a byte-accounting event amount must be positive")]
    InvalidByteEventAmount,
    #[error("the byte-accounting event sum differs from the declared quantitative cost")]
    ByteCostMismatch,
    #[error("authority arithmetic overflow")]
    ArithmeticOverflow,
    #[error("insufficient authority")]
    InsufficientAuthority,
    #[error("demand has no finite proof")]
    UnprovableDemand,
    #[error("unprovable-demand reason is not recognized by this protocol version")]
    InvalidUnprovableDemand,
    #[error("finite demand bound is missing its proof")]
    MissingBoundProof,
    #[error("finite demand bound proof is invalid")]
    InvalidBoundProof,
    #[error("protocol version mismatch")]
    ProtocolVersionMismatch,
    #[error("program hash mismatch")]
    ProgramHashMismatch,
    #[error("pre-state root mismatch")]
    PreStateMismatch,
    #[error("certificate allocation does not satisfy its proven demand")]
    AllocationMismatch,
    #[error("cost witness references a different funding certificate")]
    CertificateMismatch,
    #[error("authority event identities are not unique")]
    NonCanonicalEventOrder,
    #[error("realized cost does not equal the event fold")]
    RealizedCostMismatch,
    #[error("realized cost exceeds the reserved authority")]
    RealizedCostExceedsReservation,
    #[error("physical settlement does not match the realized authority events")]
    SettlementMismatch,
    #[error("physical settlement exceeds the reserved purse cells")]
    SettlementExceedsReservation,
    #[error("physical settlement presentation does not correspond to its authority events")]
    SettlementPresentationMismatch,
    #[error("physical settlement contains a non-canonical stack draw")]
    NonCanonicalStackDraw,
    #[error("physical settlement references an unknown signature")]
    UnknownPhysicalSignature,
    #[error("physical settlement references an unknown custody identity")]
    UnknownPhysicalCustody,
    #[error("logical authority aliases disagree on their physical custody state")]
    PhysicalCustodyMismatch,
    #[error("physical settlement references an unknown stack resource")]
    UnknownStackResource,
    #[error("physical settlement attempts to pop an exhausted stack resource")]
    ExhaustedStackResource,
    #[error("physical settlement does not exactly realize the event authority")]
    PhysicalAuthorityMismatch,
    // Added by the dev merge of 2026-11-18 (DR-138 item 22): a stored region or
    // caller price is exactly 32 bytes (D4).
    #[error("cost authority price must be exactly 32 bytes")]
    InvalidPrice,
}

#[cfg(test)]
mod tests {
    use models::rhoapi::cost_signature::Value as CostSignatureValue;
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{CostAuthority, CostRegion, CostSignature, GPrivate, GUnforgeable, Par};
    use proptest::prelude::*;

    use super::*;

    fn funding_tree_with_atoms() -> impl Strategy<Value = (Sig, Vec<Vec<u8>>)> {
        (0_u8..5, any::<bool>())
            .prop_map(|(atom, quoted)| {
                if atom == 0 {
                    (Sig::Unit, Vec::new())
                } else {
                    let bytes = vec![atom];
                    let signature = if quoted {
                        Sig::Quote(bytes.clone())
                    } else {
                        Sig::Ground(bytes.clone())
                    };
                    (signature, vec![bytes])
                }
            })
            .prop_recursive(4, 64, 2, |inner| {
                (inner.clone(), inner).prop_map(|((left, mut atoms), (right, others))| {
                    atoms.extend(others);
                    (Sig::And(Box::new(left), Box::new(right)), atoms)
                })
            })
    }

    fn byte_schedule_version() -> u32 { super::super::byte_accounting::BYTE_COST_SCHEDULE_VERSION }

    fn byte_schedule_digest() -> [u8; 32] {
        super::super::byte_accounting::byte_cost_schedule_digest()
    }

    fn certificate(allocation: ResourceMultiset<[u8; 32]>) -> FundingCertificate<[u8; 32]> {
        FundingCertificate {
            protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            program_hash: [1; 32],
            pre_state_root: [2; 32],
            reservation_id: [3; 32],
            demand: DemandBound::Exact(allocation.clone()),
            allocation,
            stack_reservations: BTreeMap::new(),
            fee_allocation: ResourceMultiset::default(),
            fee_plan: None,
            fee_recipient: Vec::new(),
            byte_cost_schedule_version: byte_schedule_version(),
            byte_cost_schedule_digest: byte_schedule_digest(),
            byte_cost_bound: 0,
            byte_allocation: ResourceMultiset::default(),
        }
    }

    #[test]
    fn funding_certificate_id_matches_python_client_golden_vector() {
        use super::super::monetary_allocation::{MonetaryFeeEvidence, MonetaryFeeFields};

        let mut certificate = FundingCertificate {
            protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            program_hash: [b'm'; 32],
            pre_state_root: [b'p'; 32],
            reservation_id: [b'r'; 32],
            demand: DemandBound::Exact(ResourceMultiset::singleton([b's'; 32], 2)),
            allocation: ResourceMultiset::singleton([b's'; 32], 2),
            stack_reservations: BTreeMap::from([([b'k'; 32], 1)]),
            fee_allocation: ResourceMultiset::singleton([b'g'; 32], 1),
            fee_plan: None,
            fee_recipient: b"proposer".to_vec(),
            byte_cost_schedule_version: byte_schedule_version(),
            byte_cost_schedule_digest: byte_schedule_digest(),
            byte_cost_bound: 0,
            byte_allocation: ResourceMultiset::default(),
        };

        assert_eq!(
            hex::encode(certificate.certificate_id()),
            "093145bb99125f8918e7c93f711a6164c7f8cfc6d166a9f4657b1c8a19410205"
        );
        certificate.fee_plan = Some(
            MonetaryFeeEvidence::try_from(MonetaryFeeFields {
                policy_version: 1,
                policy_context: hex::decode(
                    "5d2e52ab4952964ed53953a58c6a84b4bde70f7416f0422376523a99d1f07e00",
                )
                .unwrap()
                .try_into()
                .unwrap(),
                scope: hex::decode(
                    "42c6a8c9435cf30c7e388e7f0e1c31c6910ec375a467536373638a272a364d01",
                )
                .unwrap()
                .try_into()
                .unwrap(),
                payer_custodies: vec![[b'g'; 32], [b'h'; 32]],
                obligation: 1,
                expected_revision: 0,
                expected_position: 0,
                next_revision: 1,
                next_position: 1,
            })
            .unwrap(),
        );
        assert_eq!(
            hex::encode(certificate.certificate_id()),
            "8baf872246032dda3ce22fa51ad22371420acd16256b6b593e68492e58c71257"
        );
    }

    fn ground(bytes: &[u8]) -> CostSignature {
        CostSignature {
            value: Some(CostSignatureValue::Ground(bytes.to_vec())),
        }
    }

    fn private_name(bytes: &[u8]) -> CostSignature {
        CostSignature {
            value: Some(CostSignatureValue::Name(Par::default().with_unforgeables(
                vec![GUnforgeable {
                    unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: bytes.to_vec() })),
                }],
            ))),
        }
    }

    fn event(signatures: &[CostSignature]) -> AuthorityEvent<[u8; 32]> {
        let authority = canonical_authority(&CostAuthority {
            regions: signatures
                .iter()
                .enumerate()
                .map(|(index, signature)| {
                    cost_region(signature, b"authority allocation test", index as u32).unwrap()
                })
                .collect(),
        })
        .unwrap();
        AuthorityEvent {
            event_id: [21; 32],
            debit: authority_demand(&authority).unwrap(),
            authority,
        }
    }

    fn byte_event(
        event_id: u8,
        kind: AuthorityByteEventKind,
        signatures: &[CostSignature],
        amount: u64,
    ) -> AuthorityByteEvent {
        let event = event(signatures);
        AuthorityByteEvent {
            event_id: [event_id; 32],
            kind,
            authority: event.authority,
            amount,
        }
    }

    #[test]
    fn authority_merge_is_canonical_deduplicating_and_conflict_rejecting() {
        let first = cost_region(&ground(b"a"), b"redex", 0).unwrap();
        let second = cost_region(&ground(b"b"), b"redex", 1).unwrap();
        let left = CostAuthority {
            regions: vec![second.clone(), first.clone(), first.clone()],
        };
        let right = CostAuthority {
            regions: vec![first.clone(), second.clone()],
        };
        let merged = merge_authorities([&left, &right]).unwrap();
        assert_eq!(merged.regions.len(), 2);
        assert!(merged.regions[0].instance_id < merged.regions[1].instance_id);

        let conflict = CostAuthority {
            regions: vec![CostRegion {
                instance_id: first.instance_id,
                signature: Some(ground(b"different")),
                // Added by the dev merge of 2026-11-18 (DR-138 item 22): the zero price is 32 zero
                // bytes (D4). The default price is empty, and `stored_price` refuses an empty
                // price.
                price: stored_price_bytes(U256::ZERO),
                // Added by G3 (DR-135): no price and no caller.
                ..Default::default()
            }],
        };
        assert_eq!(
            merge_authorities([&merged, &conflict]),
            Err(AuthorityError::RegionIdentityConflict)
        );
    }

    #[test]
    fn funding_channel_matches_historical_reflection() {
        let signatures = [
            Sig::Unit,
            Sig::Ground(b"a".to_vec()),
            Sig::Quote(b"a".to_vec()),
            Sig::And(
                Box::new(Sig::And(
                    Box::new(Sig::Ground(b"b".to_vec())),
                    Box::new(Sig::Unit),
                )),
                Box::new(Sig::And(
                    Box::new(Sig::Quote(b"a".to_vec())),
                    Box::new(Sig::Ground(b"a".to_vec())),
                )),
            ),
        ];
        for signature in &signatures {
            assert_eq!(
                funding_sig_channel(signature),
                Ok(super::super::SignatureChannel::from_sig(signature).par)
            );
        }
        assert_eq!(
            funding_sig_channel(&Sig::Plus(Box::new(Sig::Unit), Box::new(Sig::Unit))),
            Err(AuthorityError::UnsupportedFundingSignature)
        );
    }

    #[test]
    fn event_debit_must_exactly_match_declared_authority() {
        let event = event(&[ground(b"a"), ground(b"b")]);
        event.verify_authority().unwrap();

        let mut weakened = event.clone();
        weakened.debit.0.pop_last();
        assert_eq!(
            weakened.verify_authority(),
            Err(AuthorityError::EventDebitMismatch)
        );

        let mut amplified = event;
        let key = *amplified.debit.0.keys().next().unwrap();
        amplified.debit.0.insert(key, 2);
        assert_eq!(
            amplified.verify_authority(),
            Err(AuthorityError::EventDebitMismatch)
        );
    }

    #[test]
    fn serialized_private_name_presentation_cannot_create_event_authority() {
        let signer = ground(b"signed-event-authority");
        let exposed_name = private_name(&[7; 32]);
        let event = event(std::slice::from_ref(&signer));
        let signatures = authority_funding_signatures_with_presentations(
            std::slice::from_ref(&event),
            std::slice::from_ref(&exposed_name),
        )
        .unwrap();
        let exposed_key = cost_signature_to_sig(&exposed_name).unwrap().lane_hash();
        let inventory = AuthorityPhysicalInventory {
            balances: ResourceMultiset::singleton(exposed_key, u64::MAX),
            balance_custody: BTreeMap::from([(exposed_key, exposed_key)]),
            stacks: BTreeMap::new(),
            born_stacks: BTreeMap::new(),
        };

        assert_eq!(
            allocate_physical_settlement(std::slice::from_ref(&event), &signatures, &inventory,),
            Err(AuthorityError::InsufficientAuthority)
        );
        assert_eq!(
            allocate_quantitative_debit(&event, 1, &inventory.balances),
            Err(AuthorityError::InsufficientAuthority)
        );
    }

    proptest! {
        #[test]
        fn capability_evidence_cannot_become_payable_signature(
            (funding, mut expected_atoms) in funding_tree_with_atoms(),
            contexts in proptest::collection::vec((funding_tree_with_atoms(), any::<bool>()), 0..12),
        ) {
            prop_assert!(funding.is_funding_former());
            let encoded = sig_to_cost_signature(&funding).unwrap();
            let mut actual_atoms = signature_atoms(&encoded).unwrap().into_iter().map(|atom| {
                match atom.value {
                    Some(CostSignatureValue::Ground(bytes)) => bytes,
                    other => panic!("unexpected payable atom: {other:?}"),
                }
            }).collect::<Vec<_>>();
            actual_atoms.sort();
            expected_atoms.sort();
            prop_assert_eq!(actual_atoms, expected_atoms);

            let capabilities = [
                Sig::Plus(Box::new(funding.clone()), Box::new(Sig::Unit)),
                Sig::With(Box::new(funding.clone()), Box::new(funding.clone())),
                Sig::Bang(Box::new(funding.clone())),
                Sig::WhyNot(Box::new(funding.clone())),
                Sig::Lolly(Box::new(funding.clone()), Box::new(funding.clone())),
                Sig::Threshold { threshold: 1, members: vec![funding] },
            ];
            for mut signature in capabilities {
                for ((context, _), left) in &contexts {
                    signature = if *left {
                        Sig::And(Box::new(context.clone()), Box::new(signature))
                    } else {
                        Sig::And(Box::new(signature), Box::new(context.clone()))
                    };
                }
                prop_assert!(!signature.is_funding_former());
                prop_assert_eq!(sig_to_cost_signature(&signature),
                    Err(AuthorityError::UnsupportedFundingSignature));
            }
        }

        #[test]
        fn arbitrary_private_name_presentations_cannot_create_event_authority(
            private_id in any::<[u8; 32]>(),
            available in 1_u64..u64::MAX,
        ) {
            let signer = ground(b"signed-event-authority");
            let exposed_name = private_name(&private_id);
            let event = event(std::slice::from_ref(&signer));
            let signatures = authority_funding_signatures_with_presentations(
                std::slice::from_ref(&event),
                std::slice::from_ref(&exposed_name),
            )
            .unwrap();
            let exposed_key = cost_signature_to_sig(&exposed_name).unwrap().lane_hash();
            let inventory = AuthorityPhysicalInventory {
                balances: ResourceMultiset::singleton(exposed_key, available),
                balance_custody: BTreeMap::from([(exposed_key, exposed_key)]),
                stacks: BTreeMap::new(),
                born_stacks: BTreeMap::new(),
            };

            prop_assert_eq!(
                allocate_physical_settlement(
                    std::slice::from_ref(&event),
                    &signatures,
                    &inventory,
                ),
                Err(AuthorityError::InsufficientAuthority)
            );
            prop_assert_eq!(
                allocate_quantitative_debit(&event, 1, &inventory.balances),
                Err(AuthorityError::InsufficientAuthority)
            );
        }
    }

    #[test]
    fn bound_signatures_cannot_cross_the_runtime_authority_boundary() {
        let signature = CostSignature {
            value: Some(CostSignatureValue::BoundLevel(0)),
        };
        assert_eq!(
            cost_signature_to_sig(&signature),
            Err(AuthorityError::UnresolvedBoundLevel)
        );
    }

    #[test]
    fn one_region_is_one_cell_even_when_its_signature_is_compound() {
        let signature = compound_cost_signatures(&ground(b"a"), &ground(b"b")).unwrap();
        let region = cost_region(&signature, b"redex", 0).unwrap();
        let authority = CostAuthority {
            regions: vec![region],
        };
        let demand = authority_demand(&authority).unwrap();
        assert_eq!(demand.0.len(), 1);
        assert_eq!(
            demand.get(&cost_signature_to_sig(&signature).unwrap().lane_hash()),
            1
        );
    }

    #[test]
    fn quantitative_debit_uses_combined_pool_then_balanced_components() {
        let left = ground(b"quantitative-left");
        let right = ground(b"quantitative-right");
        let event = event(&[left.clone(), right.clone()]);
        let combined = compound_cost_signatures(&left, &right).unwrap();
        let combined_key = cost_signature_to_sig(&combined).unwrap().lane_hash();
        let left_key = cost_signature_to_sig(&left).unwrap().lane_hash();
        let right_key = cost_signature_to_sig(&right).unwrap().lane_hash();

        assert_eq!(
            allocate_quantitative_debit(&event, 7, &ResourceMultiset::singleton(combined_key, 7),)
                .unwrap(),
            ResourceMultiset::singleton(combined_key, 7)
        );

        let components = ResourceMultiset(BTreeMap::from([(left_key, 7), (right_key, 7)]));
        assert_eq!(
            allocate_quantitative_debit(&event, 7, &components).unwrap(),
            components
        );
        assert_eq!(
            allocate_quantitative_debit(&event, 7, &ResourceMultiset::singleton(left_key, 7),),
            Err(AuthorityError::InsufficientAuthority)
        );
    }

    #[test]
    fn quantitative_debit_rejects_scaled_overflow() {
        let signature = ground(b"quantitative-overflow");
        let key = cost_signature_to_sig(&signature).unwrap().lane_hash();
        let event = event(&[signature.clone(), signature]);

        assert_eq!(
            allocate_quantitative_debit(
                &event,
                u64::MAX,
                &ResourceMultiset::singleton(key, u64::MAX),
            ),
            Err(AuthorityError::ArithmeticOverflow)
        );
    }

    #[test]
    fn quantitative_events_debit_their_own_located_purses() {
        let outer = ground(b"outer-purse");
        let continuation = ground(b"continuation-purse");
        let outer_key = cost_signature_to_sig(&outer).unwrap().lane_hash();
        let continuation_key = cost_signature_to_sig(&continuation).unwrap().lane_hash();
        let events = vec![
            byte_event(
                1,
                AuthorityByteEventKind::Comm,
                std::slice::from_ref(&outer),
                5,
            ),
            byte_event(
                2,
                AuthorityByteEventKind::ProduceIntroduction,
                std::slice::from_ref(&continuation),
                7,
            ),
        ];
        let available = ResourceMultiset(BTreeMap::from([(outer_key, 5), (continuation_key, 7)]));

        assert_eq!(
            allocate_quantitative_events(&events, &available).unwrap(),
            available
        );
        assert_eq!(
            allocate_quantitative_events(&events, &ResourceMultiset::singleton(outer_key, 12),),
            Err(AuthorityError::InsufficientAuthority)
        );
    }

    #[test]
    fn quantitative_event_allocation_backtracks_across_compound_choices() {
        let left = ground(b"byte-left");
        let right = ground(b"byte-right");
        let combined = compound_cost_signatures(&left, &right).unwrap();
        let left_key = cost_signature_to_sig(&left).unwrap().lane_hash();
        let right_key = cost_signature_to_sig(&right).unwrap().lane_hash();
        let combined_key = cost_signature_to_sig(&combined).unwrap().lane_hash();
        let events = vec![
            byte_event(1, AuthorityByteEventKind::Comm, &[left, right], 1),
            byte_event(
                2,
                AuthorityByteEventKind::ConsumeIntroduction,
                &[combined],
                1,
            ),
        ];
        let available = ResourceMultiset(BTreeMap::from([
            (left_key, 1),
            (right_key, 1),
            (combined_key, 1),
        ]));

        assert_eq!(
            allocate_quantitative_events(&events, &available).unwrap(),
            available
        );
    }

    #[test]
    fn quantitative_event_allocation_is_permutation_invariant_and_stack_safe() {
        let signature = ground(b"byte-trace-payer");
        let key = cost_signature_to_sig(&signature).unwrap().lane_hash();
        let count = 4096_u64;
        let events = (0..count)
            .map(|index| {
                let mut event = byte_event(
                    0,
                    AuthorityByteEventKind::ProduceIntroduction,
                    std::slice::from_ref(&signature),
                    1,
                );
                event.event_id[..8].copy_from_slice(&index.to_le_bytes());
                event
            })
            .collect::<Vec<_>>();
        let mut reversed = events.clone();
        reversed.reverse();
        let available = ResourceMultiset::singleton(key, count);

        assert_eq!(
            allocate_quantitative_events(&events, &available).unwrap(),
            allocate_quantitative_events(&reversed, &available).unwrap()
        );
    }

    #[test]
    fn unit_authority_requires_no_resource_cell() {
        let signature = sig_to_cost_signature(&Sig::Unit).unwrap();
        let authority = CostAuthority {
            regions: vec![cost_region(&signature, b"unit authority", 0).unwrap()],
        };
        let event = AuthorityEvent {
            event_id: [22; 32],
            debit: authority_demand(&authority).unwrap(),
            authority,
        };

        assert!(event.debit.0.is_empty());
        event.verify_authority().unwrap();
        assert_eq!(authority_funding_options(&event).unwrap(), vec![
            ResourceMultiset::default()
        ]);
        assert!(authority_funding_signatures(&[event]).unwrap().is_empty());
    }

    #[test]
    fn split_and_combined_cells_fund_each_other_without_partial_consumption() {
        let a = ground(b"a");
        let b = ground(b"b");
        let compound = compound_cost_signatures(&a, &b).unwrap();
        let compound_key = cost_signature_to_sig(&compound).unwrap().lane_hash();
        let a_key = cost_signature_to_sig(&a).unwrap().lane_hash();
        let b_key = cost_signature_to_sig(&b).unwrap().lane_hash();

        let split_event = event(&[a.clone(), b.clone()]);
        let combined_only = ResourceMultiset::singleton(compound_key, 1);
        assert_eq!(
            allocate_authority_events(std::slice::from_ref(&split_event), &combined_only).unwrap(),
            combined_only
        );

        let compound_event = event(&[compound]);
        let split_only = ResourceMultiset(BTreeMap::from([(a_key, 1), (b_key, 1)]));
        assert_eq!(
            allocate_authority_events(std::slice::from_ref(&compound_event), &split_only).unwrap(),
            split_only
        );
    }

    #[test]
    fn physical_presentation_accepts_an_arbitrary_join_partition() {
        let a = ground(b"a");
        let b = ground(b"b");
        let c = ground(b"c");
        let d = ground(b"d");
        let event = event(&[a.clone(), b.clone(), c.clone(), d.clone()]);
        let ab = compound_cost_signatures(&a, &b).unwrap();
        let cd = compound_cost_signatures(&c, &d).unwrap();
        let ab_key = cost_signature_to_sig(&ab).unwrap().lane_hash();
        let cd_key = cost_signature_to_sig(&cd).unwrap().lane_hash();
        let balances = ResourceMultiset(BTreeMap::from([(ab_key, 1), (cd_key, 1)]));
        let signatures = BTreeMap::from([(ab_key, ab), (cd_key, cd)]);
        let inventory = AuthorityPhysicalInventory {
            balances: balances.clone(),
            balance_custody: balances.0.keys().map(|key| (*key, *key)).collect(),
            stacks: BTreeMap::new(),
            born_stacks: BTreeMap::new(),
        };
        let draws = vec![AuthorityPhysicalEventDraw {
            event_id: event.event_id,
            balances: balances.clone(),
            stack_ids: Vec::new(),
        }];

        let settlement = verify_physical_settlement(
            std::slice::from_ref(&event),
            &signatures,
            &inventory,
            &draws,
        )
        .unwrap();
        assert_eq!(settlement.balance_debit, balances);
        assert!(settlement.stack_pops.is_empty());
        assert_eq!(
            allocate_physical_settlement(std::slice::from_ref(&event), &signatures, &inventory,)
                .unwrap(),
            settlement
        );
    }

    #[test]
    fn explicit_region_cannot_spend_an_unrelated_default_balance() {
        let default = ground(b"default envelope payer");
        let explicit = ground(b"explicit region payer");
        let default_key = cost_signature_to_sig(&default).unwrap().lane_hash();
        let explicit_key = cost_signature_to_sig(&explicit).unwrap().lane_hash();
        let authority_event = event(std::slice::from_ref(&explicit));
        let stack_id = [31; 32];
        let signatures = BTreeMap::from([(default_key, default)]);
        let without_explicit_stack = AuthorityPhysicalInventory {
            balances: ResourceMultiset::singleton(default_key, 100),
            balance_custody: BTreeMap::from([(default_key, default_key)]),
            stacks: BTreeMap::new(),
            born_stacks: BTreeMap::new(),
        };

        assert_eq!(
            allocate_physical_settlement(
                std::slice::from_ref(&authority_event),
                &signatures,
                &without_explicit_stack,
            ),
            Err(AuthorityError::InsufficientAuthority)
        );

        let inventory = AuthorityPhysicalInventory {
            balances: ResourceMultiset::singleton(default_key, 100),
            balance_custody: BTreeMap::from([(default_key, default_key)]),
            stacks: BTreeMap::from([(stack_id, vec![explicit])]),
            born_stacks: BTreeMap::new(),
        };
        let settlement = allocate_physical_settlement(
            std::slice::from_ref(&authority_event),
            &signatures,
            &inventory,
        )
        .unwrap();

        assert!(settlement.balance_debit.0.is_empty());
        assert_eq!(settlement.stack_pops, BTreeMap::from([(stack_id, 1)]));
        assert_eq!(settlement.draws[0].stack_ids, vec![stack_id]);
        assert_eq!(authority_event.debit.get(&explicit_key), 1);
        assert_eq!(authority_event.debit.get(&default_key), 0);
    }

    #[test]
    fn physical_settlement_search_is_stack_safe_for_long_event_traces() {
        let signature = ground(b"stack-safe");
        let key = cost_signature_to_sig(&signature).unwrap().lane_hash();
        let event_count = 4096_u64;
        let events = (0..event_count)
            .map(|index| {
                let mut authority_event = event(std::slice::from_ref(&signature));
                authority_event.event_id[..8].copy_from_slice(&index.to_le_bytes());
                authority_event
            })
            .collect::<Vec<_>>();
        let inventory = AuthorityPhysicalInventory {
            balances: ResourceMultiset::singleton(key, event_count),
            balance_custody: BTreeMap::from([(key, key)]),
            stacks: BTreeMap::new(),
            born_stacks: BTreeMap::new(),
        };
        let settlement =
            allocate_physical_settlement(&events, &BTreeMap::from([(key, signature)]), &inventory)
                .unwrap();

        assert_eq!(settlement.draws.len(), event_count as usize);
        assert_eq!(
            settlement.balance_debit,
            ResourceMultiset::singleton(key, event_count)
        );
        assert!(settlement.stack_pops.is_empty());
    }

    #[test]
    fn aliased_logical_lanes_share_one_physical_balance() {
        let lane_a = [1; 32];
        let lane_b = [2; 32];
        let lane_c = [3; 32];
        let custody = [9; 32];
        let mut inventory = AuthorityPhysicalInventory::default();

        inventory.insert_balance_lane(lane_a, custody, 7).unwrap();
        inventory.insert_balance_lane(lane_b, custody, 7).unwrap();

        assert_eq!(inventory.balances, ResourceMultiset::singleton(custody, 7));
        assert_eq!(
            inventory.logical_balance_view(),
            ResourceMultiset(BTreeMap::from([(lane_a, 7), (lane_b, 7)]))
        );
        assert_eq!(
            inventory.insert_balance_lane(lane_c, custody, 8),
            Err(AuthorityError::PhysicalCustodyMismatch)
        );
        assert_eq!(
            inventory.insert_balance_lane(lane_a, [8; 32], 7),
            Err(AuthorityError::PhysicalCustodyMismatch)
        );
    }

    #[test]
    fn aliased_lanes_cannot_double_spend_one_physical_cell() {
        let signature_a = ground(b"alias-a");
        let signature_b = ground(b"alias-b");
        let lane_a = cost_signature_to_sig(&signature_a).unwrap().lane_hash();
        let lane_b = cost_signature_to_sig(&signature_b).unwrap().lane_hash();
        let custody = [9; 32];
        let mut event_a = event(std::slice::from_ref(&signature_a));
        let mut event_b = event(std::slice::from_ref(&signature_b));
        event_a.event_id = [1; 32];
        event_b.event_id = [2; 32];
        let available = ResourceMultiset::singleton(custody, 1);
        let aliases = BTreeMap::from([(lane_a, custody), (lane_b, custody)]);

        let one = allocate_authority_events_with_custody(
            std::slice::from_ref(&event_a),
            &available,
            &aliases,
        )
        .unwrap();
        assert_eq!(one.logical_debit, ResourceMultiset::singleton(lane_a, 1));
        assert_eq!(one.custody_debit, ResourceMultiset::singleton(custody, 1));
        assert_eq!(
            allocate_authority_events_with_custody(&[event_a, event_b], &available, &aliases),
            Err(AuthorityError::InsufficientAuthority)
        );
    }

    #[test]
    fn physical_settlement_rejects_alias_overdraw() {
        let signature_a = ground(b"settlement-alias-a");
        let signature_b = ground(b"settlement-alias-b");
        let lane_a = cost_signature_to_sig(&signature_a).unwrap().lane_hash();
        let lane_b = cost_signature_to_sig(&signature_b).unwrap().lane_hash();
        let custody = [7; 32];
        let mut event_a = event(std::slice::from_ref(&signature_a));
        let mut event_b = event(std::slice::from_ref(&signature_b));
        event_a.event_id = [1; 32];
        event_b.event_id = [2; 32];
        let inventory = AuthorityPhysicalInventory {
            balances: ResourceMultiset::singleton(custody, 1),
            balance_custody: BTreeMap::from([(lane_a, custody), (lane_b, custody)]),
            stacks: BTreeMap::new(),
            born_stacks: BTreeMap::new(),
        };
        let draws = [
            AuthorityPhysicalEventDraw {
                event_id: event_a.event_id,
                balances: ResourceMultiset::singleton(lane_a, 1),
                stack_ids: Vec::new(),
            },
            AuthorityPhysicalEventDraw {
                event_id: event_b.event_id,
                balances: ResourceMultiset::singleton(lane_b, 1),
                stack_ids: Vec::new(),
            },
        ];

        assert_eq!(
            verify_physical_settlement(
                &[event_a, event_b],
                &BTreeMap::from([(lane_a, signature_a), (lane_b, signature_b)]),
                &inventory,
                &draws,
            ),
            Err(AuthorityError::InsufficientAuthority)
        );
    }

    #[test]
    fn compute_byte_and_fee_allocations_share_physical_capacity() {
        let signature_a = ground(b"phase-alias-a");
        let signature_b = ground(b"phase-alias-b");
        let lane_a = cost_signature_to_sig(&signature_a).unwrap().lane_hash();
        let lane_b = cost_signature_to_sig(&signature_b).unwrap().lane_hash();
        let custody = [5; 32];
        let aliases = BTreeMap::from([(lane_a, custody), (lane_b, custody)]);
        let available = ResourceMultiset::singleton(custody, 1);
        let bytes = [
            byte_event(1, AuthorityByteEventKind::Comm, &[signature_a], 1),
            byte_event(2, AuthorityByteEventKind::Comm, &[signature_b], 1),
        ];

        assert_eq!(
            allocate_quantitative_events_with_custody(&bytes, &available, &aliases),
            Err(AuthorityError::InsufficientAuthority)
        );

        let mut certificate = certificate(ResourceMultiset::singleton(lane_a, 1));
        certificate.fee_allocation = ResourceMultiset::singleton(lane_b, 1);
        assert_eq!(
            certificate.verify_with_custody(
                AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
                certificate.program_hash,
                certificate.pre_state_root,
                &available,
                &aliases,
                |_, _| false,
                |demand, allocation| demand == allocation,
            ),
            Err(AuthorityError::InsufficientAuthority)
        );
    }

    proptest! {
        #[test]
        fn aliased_lane_allocation_never_exceeds_physical_capacity(
            demand_a in 0_usize..24,
            demand_b in 0_usize..24,
            capacity in 0_u64..48,
        ) {
            let signature_a = ground(b"property-alias-a");
            let signature_b = ground(b"property-alias-b");
            let lane_a = cost_signature_to_sig(&signature_a).unwrap().lane_hash();
            let lane_b = cost_signature_to_sig(&signature_b).unwrap().lane_hash();
            let custody = [4; 32];
            let mut events = Vec::with_capacity(demand_a + demand_b);
            for index in 0..demand_a {
                let mut authority_event = event(std::slice::from_ref(&signature_a));
                authority_event.event_id[..8].copy_from_slice(&(index as u64).to_le_bytes());
                authority_event.event_id[8] = 1;
                events.push(authority_event);
            }
            for index in 0..demand_b {
                let mut authority_event = event(std::slice::from_ref(&signature_b));
                authority_event.event_id[..8].copy_from_slice(&(index as u64).to_le_bytes());
                authority_event.event_id[8] = 2;
                events.push(authority_event);
            }
            let available = ResourceMultiset::singleton(custody, capacity);
            let aliases = BTreeMap::from([(lane_a, custody), (lane_b, custody)]);
            let result = allocate_authority_events_with_custody(&events, &available, &aliases);
            let demand = (demand_a + demand_b) as u64;

            prop_assert_eq!(result.is_ok(), demand <= capacity);
            if let Ok(settlement) = result {
                prop_assert_eq!(settlement.custody_debit.get(&custody), demand);
                prop_assert!(available.dominates(&settlement.custody_debit));
            }
        }
    }

    #[test]
    fn physical_presentation_rejects_weakening_a_compound_cell() {
        let a = ground(b"a");
        let b = ground(b"b");
        let event = event(std::slice::from_ref(&a));
        let ab = compound_cost_signatures(&a, &b).unwrap();
        let ab_key = cost_signature_to_sig(&ab).unwrap().lane_hash();
        let balances = ResourceMultiset::singleton(ab_key, 1);
        let inventory = AuthorityPhysicalInventory {
            balances: balances.clone(),
            balance_custody: BTreeMap::from([(ab_key, ab_key)]),
            stacks: BTreeMap::new(),
            born_stacks: BTreeMap::new(),
        };
        let draws = vec![AuthorityPhysicalEventDraw {
            event_id: event.event_id,
            balances,
            stack_ids: Vec::new(),
        }];

        assert_eq!(
            verify_physical_settlement(
                std::slice::from_ref(&event),
                &BTreeMap::from([(ab_key, ab)]),
                &inventory,
                &draws,
            ),
            Err(AuthorityError::PhysicalAuthorityMismatch)
        );
    }

    #[test]
    fn physical_presentation_pops_a_stack_in_event_order() {
        let a = ground(b"a");
        let b = ground(b"b");
        let mut first = event(std::slice::from_ref(&a));
        first.event_id = [1; 32];
        let mut second = event(std::slice::from_ref(&b));
        second.event_id = [2; 32];
        let stack_id = [9; 32];
        let inventory = AuthorityPhysicalInventory {
            balances: ResourceMultiset::default(),
            balance_custody: BTreeMap::new(),
            stacks: BTreeMap::from([(stack_id, vec![a, b])]),
            born_stacks: BTreeMap::new(),
        };
        let draws = vec![
            AuthorityPhysicalEventDraw {
                event_id: first.event_id,
                balances: ResourceMultiset::default(),
                stack_ids: vec![stack_id],
            },
            AuthorityPhysicalEventDraw {
                event_id: second.event_id,
                balances: ResourceMultiset::default(),
                stack_ids: vec![stack_id],
            },
        ];

        let settlement = verify_physical_settlement(
            &[first.clone(), second.clone()],
            &BTreeMap::new(),
            &inventory,
            &draws,
        )
        .unwrap();
        assert_eq!(settlement.stack_pops, BTreeMap::from([(stack_id, 2)]));
        assert_eq!(
            allocate_physical_settlement(
                &[first.clone(), second.clone()],
                &BTreeMap::new(),
                &inventory,
            )
            .unwrap(),
            settlement
        );
        let reverse_draws = vec![
            AuthorityPhysicalEventDraw {
                event_id: second.event_id,
                balances: ResourceMultiset::default(),
                stack_ids: vec![stack_id],
            },
            AuthorityPhysicalEventDraw {
                event_id: first.event_id,
                balances: ResourceMultiset::default(),
                stack_ids: vec![stack_id],
            },
        ];
        assert_eq!(
            verify_physical_settlement(
                &[second, first],
                &BTreeMap::new(),
                &inventory,
                &reverse_draws,
            ),
            Err(AuthorityError::PhysicalAuthorityMismatch)
        );
    }

    #[test]
    fn born_stack_cannot_fund_its_own_transfer_but_can_fund_a_later_event() {
        let a = ground(b"a");
        let key = cost_signature_to_sig(&a).unwrap().lane_hash();
        let produce_hash = [7; 32];
        let stack_id = [9; 32];
        let mut transfer = event(std::slice::from_ref(&a));
        transfer.event_id = stack_transfer_event_id(&produce_hash, 0);
        let mut use_event = event(std::slice::from_ref(&a));
        use_event.event_id = [8; 32];
        let signatures = BTreeMap::from([(key, a.clone())]);
        let unfunded = AuthorityPhysicalInventory {
            balances: ResourceMultiset::default(),
            balance_custody: BTreeMap::new(),
            stacks: BTreeMap::from([(stack_id, vec![a.clone()])]),
            born_stacks: BTreeMap::from([(stack_id, produce_hash)]),
        };

        assert_eq!(
            allocate_physical_settlement(std::slice::from_ref(&transfer), &signatures, &unfunded,),
            Err(AuthorityError::InsufficientAuthority)
        );

        let funded = AuthorityPhysicalInventory {
            balances: ResourceMultiset::singleton(key, 1),
            balance_custody: BTreeMap::from([(key, key)]),
            ..unfunded
        };
        assert_eq!(
            allocate_physical_settlement(
                &[use_event.clone(), transfer.clone()],
                &signatures,
                &funded,
            ),
            Err(AuthorityError::InsufficientAuthority)
        );
        let settlement =
            allocate_physical_settlement(&[transfer, use_event], &signatures, &funded).unwrap();
        assert_eq!(
            settlement.balance_debit,
            ResourceMultiset::singleton(key, 1)
        );
        assert_eq!(settlement.stack_pops, BTreeMap::from([(stack_id, 1)]));
    }

    #[test]
    fn certificate_and_witness_separate_semantic_demand_from_physical_settlement() {
        let a = ground(b"a");
        let b = ground(b"b");
        let event = event(&[a.clone(), b.clone()]);
        let compound = compound_cost_signatures(&a, &b).unwrap();
        let compound_key = cost_signature_to_sig(&compound).unwrap().lane_hash();
        let physical = ResourceMultiset::singleton(compound_key, 2);
        let demand = event.debit.clone();
        let certificate = FundingCertificate {
            protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            program_hash: [1; 32],
            pre_state_root: [2; 32],
            reservation_id: [3; 32],
            demand: DemandBound::Exact(demand.clone()),
            allocation: physical.clone(),
            stack_reservations: BTreeMap::new(),
            fee_allocation: ResourceMultiset::default(),
            fee_plan: None,
            fee_recipient: Vec::new(),
            byte_cost_schedule_version: byte_schedule_version(),
            byte_cost_schedule_digest: byte_schedule_digest(),
            byte_cost_bound: 0,
            byte_allocation: ResourceMultiset::default(),
        };
        certificate
            .verify_with_allocation(
                AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
                [1; 32],
                [2; 32],
                &physical,
                |_, _| false,
                |bound, allocation| {
                    bound == &demand
                        && allocate_authority_events(std::slice::from_ref(&event), allocation)
                            .is_ok()
                },
            )
            .unwrap();
        let settlement = ResourceMultiset::singleton(compound_key, 1);
        let witness = AuthorityCostWitness {
            protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            certificate_id: certificate.certificate_id(),
            pre_state_root: [2; 32],
            post_state_root: [4; 32],
            events: vec![event],
            realized: demand,
            settlement: settlement.clone(),
            byte_cost_schedule_version: byte_schedule_version(),
            byte_cost_schedule_digest: byte_schedule_digest(),
            byte_events: Vec::new(),
            byte_cost: 0,
            byte_settlement: ResourceMultiset::default(),
            physical_draws: Vec::new(),
            born_stacks: Vec::new(),
        };
        witness
            .verify_with_settlement(&certificate, |events, _, reserved| {
                allocate_authority_events(events, reserved)
            })
            .unwrap();
        assert_eq!(
            witness.refund(&certificate).unwrap(),
            ResourceMultiset::singleton(compound_key, 1)
        );
    }

    #[test]
    fn witness_refunds_the_unforced_reservation() {
        let key = [7; 32];
        let cert = certificate(ResourceMultiset::singleton(key, 3));
        let witness = AuthorityCostWitness {
            protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            certificate_id: cert.certificate_id(),
            pre_state_root: [2; 32],
            post_state_root: [4; 32],
            events: vec![AuthorityEvent {
                event_id: [5; 32],
                authority: CostAuthority::default(),
                debit: ResourceMultiset::singleton(key, 1),
            }],
            realized: ResourceMultiset::singleton(key, 1),
            settlement: ResourceMultiset::singleton(key, 1),
            byte_cost_schedule_version: byte_schedule_version(),
            byte_cost_schedule_digest: byte_schedule_digest(),
            byte_events: Vec::new(),
            byte_cost: 0,
            byte_settlement: ResourceMultiset::default(),
            physical_draws: Vec::new(),
            born_stacks: Vec::new(),
        };

        witness.verify(&cert).unwrap();
        assert_eq!(
            cert.allocation
                .checked_sub(&witness.realized)
                .unwrap()
                .get(&key),
            2
        );
    }

    #[test]
    fn witness_refund_includes_unused_authority_and_byte_reservations() {
        let key = [7; 32];
        let mut cert = certificate(ResourceMultiset::singleton(key, 5));
        cert.byte_cost_bound = 7;
        cert.byte_allocation = ResourceMultiset::singleton(key, 7);
        let witness = AuthorityCostWitness {
            protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            certificate_id: cert.certificate_id(),
            pre_state_root: [2; 32],
            post_state_root: [4; 32],
            events: vec![AuthorityEvent {
                event_id: [5; 32],
                authority: CostAuthority::default(),
                debit: ResourceMultiset::singleton(key, 1),
            }],
            realized: ResourceMultiset::singleton(key, 1),
            settlement: ResourceMultiset::singleton(key, 1),
            byte_cost_schedule_version: byte_schedule_version(),
            byte_cost_schedule_digest: byte_schedule_digest(),
            byte_events: vec![AuthorityByteEvent {
                event_id: [8; 32],
                kind: AuthorityByteEventKind::Comm,
                authority: CostAuthority::default(),
                amount: 3,
            }],
            byte_cost: 3,
            byte_settlement: ResourceMultiset::singleton(key, 3),
            physical_draws: Vec::new(),
            born_stacks: Vec::new(),
        };

        witness.verify(&cert).unwrap();
        assert_eq!(
            witness.refund(&cert).unwrap(),
            ResourceMultiset::singleton(key, 8)
        );
    }

    #[test]
    fn byte_event_witness_rejects_omission_reordering_conflicts_and_zero_amounts() {
        let base = AuthorityCostWitness::<[u8; 32]> {
            protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            certificate_id: [1; 32],
            pre_state_root: [2; 32],
            post_state_root: [3; 32],
            events: Vec::new(),
            realized: ResourceMultiset::default(),
            settlement: ResourceMultiset::default(),
            physical_draws: Vec::new(),
            born_stacks: Vec::new(),
            byte_cost_schedule_version: byte_schedule_version(),
            byte_cost_schedule_digest: byte_schedule_digest(),
            byte_events: vec![
                AuthorityByteEvent {
                    event_id: [1; 32],
                    kind: AuthorityByteEventKind::ProduceIntroduction,
                    authority: CostAuthority::default(),
                    amount: 1,
                },
                AuthorityByteEvent {
                    event_id: [2; 32],
                    kind: AuthorityByteEventKind::Comm,
                    authority: CostAuthority::default(),
                    amount: 2,
                },
            ],
            byte_cost: 3,
            byte_settlement: ResourceMultiset::default(),
        };
        base.verify_structure().unwrap();

        let mut omitted = base.clone();
        omitted.byte_events.pop();
        assert_eq!(
            omitted.verify_structure(),
            Err(AuthorityError::ByteCostMismatch)
        );

        let mut reordered = base.clone();
        reordered.byte_events.reverse();
        assert_eq!(
            reordered.verify_structure(),
            Err(AuthorityError::NonCanonicalEventOrder)
        );

        let mut conflicting = base.clone();
        conflicting.byte_events = vec![
            AuthorityByteEvent {
                event_id: [1; 32],
                kind: AuthorityByteEventKind::ProduceIntroduction,
                authority: CostAuthority::default(),
                amount: 1,
            },
            AuthorityByteEvent {
                event_id: [1; 32],
                kind: AuthorityByteEventKind::ProduceIntroduction,
                authority: CostAuthority::default(),
                amount: 2,
            },
        ];
        assert_eq!(
            conflicting.verify_structure(),
            Err(AuthorityError::EventIdentityConflict)
        );

        let mut zero = base.clone();
        zero.byte_events[0].amount = 0;
        assert_eq!(
            zero.verify_structure(),
            Err(AuthorityError::InvalidByteEventAmount)
        );

        let mut changed = base.clone();
        changed.byte_events[0].kind = AuthorityByteEventKind::ConsumeIntroduction;
        assert_ne!(base.witness_id(), changed.witness_id());
    }

    #[test]
    fn finite_bound_requires_an_explicit_verifier_and_is_digest_committed() {
        let key = [8; 32];
        let allocation = ResourceMultiset::singleton(key, 3);
        let mut cert = certificate(allocation.clone());
        cert.demand = DemandBound::FiniteUpperBound {
            bound: allocation.clone(),
            proof: b"proof-a".to_vec(),
        };
        let first_id = cert.certificate_id();

        assert_eq!(
            cert.verify(
                AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
                [1; 32],
                [2; 32],
                &allocation,
            ),
            Err(AuthorityError::InvalidBoundProof)
        );
        cert.verify_with(
            AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            [1; 32],
            [2; 32],
            &allocation,
            |bound, proof| bound == &allocation && proof == b"proof-a",
        )
        .unwrap();

        if let DemandBound::FiniteUpperBound { proof, .. } = &mut cert.demand {
            *proof = b"proof-b".to_vec();
        }
        assert_ne!(first_id, cert.certificate_id());
    }

    #[test]
    fn resource_multiset_covers_zero_overflow_subtraction_and_dominance_boundaries() {
        let key = [6; 32];
        assert_eq!(
            ResourceMultiset::singleton(key, 0),
            ResourceMultiset::default()
        );

        let zero_entry = ResourceMultiset(BTreeMap::from([(key, 0)]));
        assert_eq!(
            ResourceMultiset::default()
                .checked_add(&zero_entry)
                .unwrap(),
            ResourceMultiset::default()
        );

        let maximum = ResourceMultiset(BTreeMap::from([(key, u64::MAX)]));
        assert_eq!(
            maximum.checked_add(&ResourceMultiset::singleton(key, 1)),
            Err(AuthorityError::ArithmeticOverflow)
        );

        let three = ResourceMultiset::singleton(key, 3);
        assert_eq!(
            three.checked_sub(&ResourceMultiset::singleton(key, 4)),
            Err(AuthorityError::InsufficientAuthority)
        );
        assert_eq!(
            three
                .checked_sub(&ResourceMultiset::singleton(key, 1))
                .unwrap()
                .get(&key),
            2
        );
        assert_eq!(
            three
                .checked_sub(&ResourceMultiset::singleton(key, 3))
                .unwrap(),
            ResourceMultiset::default()
        );
    }

    #[test]
    fn certificate_verification_rejects_every_invalid_binding_and_authority_case() {
        let key = [10; 32];
        let allocation = ResourceMultiset::singleton(key, 3);
        let exact = certificate(allocation.clone());

        assert_eq!(
            exact.verify(
                AUTHORITY_ACCOUNTING_PROTOCOL_VERSION + 1,
                [1; 32],
                [2; 32],
                &allocation,
            ),
            Err(AuthorityError::ProtocolVersionMismatch)
        );
        assert_eq!(
            exact.verify(
                AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
                [9; 32],
                [2; 32],
                &allocation
            ),
            Err(AuthorityError::ProgramHashMismatch)
        );
        assert_eq!(
            exact.verify(
                AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
                [1; 32],
                [9; 32],
                &allocation
            ),
            Err(AuthorityError::PreStateMismatch)
        );

        let mut missing_proof = exact.clone();
        missing_proof.demand = DemandBound::FiniteUpperBound {
            bound: allocation.clone(),
            proof: Vec::new(),
        };
        assert_eq!(
            missing_proof.verify_with(
                AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
                [1; 32],
                [2; 32],
                &allocation,
                |_, _| true,
            ),
            Err(AuthorityError::MissingBoundProof)
        );

        let mut unprovable = exact.clone();
        unprovable.demand = DemandBound::Unprovable(UnprovableDemand::DynamicAuthority);
        assert_eq!(
            unprovable.verify(
                AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
                [1; 32],
                [2; 32],
                &allocation,
            ),
            Err(AuthorityError::UnprovableDemand)
        );

        let mut mismatched = exact.clone();
        mismatched.allocation = ResourceMultiset::singleton(key, 2);
        assert_eq!(
            mismatched.verify(
                AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
                [1; 32],
                [2; 32],
                &allocation,
            ),
            Err(AuthorityError::AllocationMismatch)
        );
        assert_eq!(
            exact.verify(
                AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
                [1; 32],
                [2; 32],
                &ResourceMultiset::singleton(key, 2),
            ),
            Err(AuthorityError::InsufficientAuthority)
        );
    }

    #[test]
    fn witness_verification_rejects_every_invalid_binding_fold_and_order_case() {
        let key = [11; 32];
        let cert = certificate(ResourceMultiset::singleton(key, 3));
        let valid_events = vec![
            AuthorityEvent {
                event_id: [1; 32],
                authority: CostAuthority::default(),
                debit: ResourceMultiset::singleton(key, 1),
            },
            AuthorityEvent {
                event_id: [2; 32],
                authority: CostAuthority::default(),
                debit: ResourceMultiset::singleton(key, 1),
            },
        ];
        let valid = AuthorityCostWitness {
            protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            certificate_id: cert.certificate_id(),
            pre_state_root: cert.pre_state_root,
            post_state_root: [12; 32],
            events: valid_events.clone(),
            realized: ResourceMultiset::singleton(key, 2),
            settlement: ResourceMultiset::singleton(key, 2),
            byte_cost_schedule_version: byte_schedule_version(),
            byte_cost_schedule_digest: byte_schedule_digest(),
            byte_events: Vec::new(),
            byte_cost: 0,
            byte_settlement: ResourceMultiset::default(),
            physical_draws: Vec::new(),
            born_stacks: Vec::new(),
        };
        valid.verify(&cert).unwrap();

        let mut wrong_version = valid.clone();
        wrong_version.protocol_version += 1;
        assert_eq!(
            wrong_version.verify(&cert),
            Err(AuthorityError::ProtocolVersionMismatch)
        );

        let mut wrong_certificate = valid.clone();
        wrong_certificate.certificate_id = [13; 32];
        assert_eq!(
            wrong_certificate.verify(&cert),
            Err(AuthorityError::CertificateMismatch)
        );

        let mut wrong_pre_state = valid.clone();
        wrong_pre_state.pre_state_root = [14; 32];
        assert_eq!(
            wrong_pre_state.verify(&cert),
            Err(AuthorityError::PreStateMismatch)
        );

        let mut noncanonical = valid.clone();
        noncanonical.events[1].event_id = noncanonical.events[0].event_id;
        assert_eq!(
            noncanonical.verify(&cert),
            Err(AuthorityError::NonCanonicalEventOrder)
        );

        let mut causally_reversed = valid.clone();
        causally_reversed.events.reverse();
        causally_reversed.verify(&cert).unwrap();
        assert_ne!(causally_reversed.witness_id(), valid.witness_id());

        let mut wrong_realized = valid.clone();
        wrong_realized.realized = ResourceMultiset::singleton(key, 1);
        assert_eq!(
            wrong_realized.verify(&cert),
            Err(AuthorityError::RealizedCostMismatch)
        );

        let excessive_event = AuthorityCostWitness {
            events: vec![AuthorityEvent {
                event_id: [1; 32],
                authority: CostAuthority::default(),
                debit: ResourceMultiset::singleton(key, 4),
            }],
            realized: ResourceMultiset::singleton(key, 4),
            ..valid.clone()
        };
        assert_eq!(
            excessive_event.verify(&cert),
            Err(AuthorityError::RealizedCostExceedsReservation)
        );

        let overflowing_fold = AuthorityCostWitness {
            events: vec![
                AuthorityEvent {
                    event_id: [1; 32],
                    authority: CostAuthority::default(),
                    debit: ResourceMultiset::singleton(key, u64::MAX),
                },
                AuthorityEvent {
                    event_id: [2; 32],
                    authority: CostAuthority::default(),
                    debit: ResourceMultiset::singleton(key, 1),
                },
            ],
            realized: ResourceMultiset::default(),
            ..valid
        };
        assert_eq!(
            overflowing_fold.verify(&cert),
            Err(AuthorityError::ArithmeticOverflow)
        );
    }

    #[test]
    fn canonical_identifiers_commit_every_demand_reason_key_and_event_field() {
        let vector_key = vec![1, 2, 3];
        let allocation = ResourceMultiset::singleton(vector_key.clone(), 2);
        let base = FundingCertificate {
            protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            program_hash: [1; 32],
            pre_state_root: [2; 32],
            reservation_id: [3; 32],
            demand: DemandBound::Exact(allocation.clone()),
            allocation: allocation.clone(),
            stack_reservations: BTreeMap::new(),
            fee_allocation: ResourceMultiset::default(),
            fee_plan: None,
            fee_recipient: Vec::new(),
            byte_cost_schedule_version: byte_schedule_version(),
            byte_cost_schedule_digest: byte_schedule_digest(),
            byte_cost_bound: 0,
            byte_allocation: ResourceMultiset::default(),
        };
        let base_id = base.certificate_id();
        for reason in [
            UnprovableDemand::RecursiveDequotation,
            UnprovableDemand::DynamicAuthority,
            UnprovableDemand::UnboundedControlFlow,
            UnprovableDemand::UnsupportedSyntax,
        ] {
            let mut changed = base.clone();
            changed.demand = DemandBound::Unprovable(reason);
            assert_ne!(base_id, changed.certificate_id());
        }
        let mut finite = base.clone();
        finite.demand = DemandBound::FiniteUpperBound {
            bound: allocation.clone(),
            proof: vec![4],
        };
        assert_ne!(base_id, finite.certificate_id());
        let mut stack_bound = base.clone();
        stack_bound.stack_reservations.insert([9; 32], 2);
        assert_ne!(base_id, stack_bound.certificate_id());
        let mut fee_recipient = base.clone();
        fee_recipient.fee_recipient = vec![10; 65];
        assert_ne!(base_id, fee_recipient.certificate_id());

        let witness = AuthorityCostWitness {
            protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
            certificate_id: base_id,
            pre_state_root: [2; 32],
            post_state_root: [5; 32],
            events: vec![AuthorityEvent {
                event_id: [6; 32],
                authority: CostAuthority::default(),
                debit: ResourceMultiset::singleton(vector_key, 1),
            }],
            realized: ResourceMultiset::singleton(vec![1, 2, 3], 1),
            settlement: ResourceMultiset::singleton(vec![1, 2, 3], 1),
            byte_cost_schedule_version: byte_schedule_version(),
            byte_cost_schedule_digest: byte_schedule_digest(),
            byte_events: Vec::new(),
            byte_cost: 0,
            byte_settlement: ResourceMultiset::default(),
            physical_draws: Vec::new(),
            born_stacks: Vec::new(),
        };
        let witness_id = witness.witness_id();
        let mut changed = witness;
        changed.post_state_root = [7; 32];
        assert_ne!(witness_id, changed.witness_id());
    }

    proptest! {
        #[test]
        fn complete_join_payable_atoms_preserve_all_surfaces(
            clauses in prop::collection::vec((
                prop::collection::vec(0_u8..5, 0..7),
                prop::collection::vec(0_u8..5, 0..7),
            ), 0..17),
            cuts in prop::collection::vec(any::<bool>(), 0..192),
        ) {
            let unit = sig_to_cost_signature(&Sig::Unit).unwrap();
            let surfaces = clauses.iter().flat_map(|(receiver, sender)| [receiver, sender])
                .map(|atoms| atoms.iter().fold(unit.clone(), |compound, atom| {
                    let next = if *atom == 0 { unit.clone() } else { ground(&[*atom]) };
                    compound_cost_signatures(&compound, &next).unwrap()
                })).collect::<Vec<_>>();
            let mut expected = clauses.iter().flat_map(|(receiver, sender)| receiver.iter().chain(sender))
                .filter(|atom| **atom != 0)
                .map(|atom| ground(&[*atom]).encode_to_vec())
                .collect::<Vec<_>>();
            expected.sort();
            let combined = surfaces.iter().fold(unit.clone(), |compound, surface| {
                compound_cost_signatures(&compound, surface).unwrap()
            });
            let mut combined_atoms = signature_atoms(&combined).unwrap().iter()
                .map(Message::encode_to_vec).collect::<Vec<_>>();
            combined_atoms.sort();
            prop_assert_eq!(&combined_atoms, &expected);
            let join = event(&surfaces);
            let mut event_atoms = super::event_atoms(&join).unwrap().iter()
                .map(Message::encode_to_vec).collect::<Vec<_>>();
            event_atoms.sort();
            prop_assert_eq!(&event_atoms, &expected);

            let mut balances = ResourceMultiset::default();
            let mut signatures = BTreeMap::new();
            for atom in clauses.iter().flat_map(|(receiver, sender)| receiver.iter().chain(sender))
                .filter(|atom| **atom != 0)
            {
                let signature = ground(&[*atom]);
                let key = cost_signature_to_sig(&signature).unwrap().lane_hash();
                *balances.0.entry(key).or_default() += 1;
                signatures.insert(key, signature);
            }
            let inventory = AuthorityPhysicalInventory {
                balances: balances.clone(),
                balance_custody: balances.0.keys().map(|key| (*key, *key)).collect(),
                stacks: BTreeMap::new(),
                born_stacks: BTreeMap::new(),
            };
            let draw = AuthorityPhysicalEventDraw {
                event_id: join.event_id,
                balances: balances.clone(),
                stack_ids: Vec::new(),
            };
            let settled = verify_physical_settlement(
                std::slice::from_ref(&join), &signatures, &inventory, std::slice::from_ref(&draw),
            ).unwrap();
            prop_assert_eq!(&settled.balance_debit, &balances);

            let mut groups = Vec::<CostSignature>::new();
            for (index, atom) in clauses.iter()
                .flat_map(|(receiver, sender)| receiver.iter().chain(sender))
                .filter(|atom| **atom != 0).enumerate()
            {
                let signature = ground(&[*atom]);
                if index == 0 || cuts.get(index - 1).copied().unwrap_or(false) {
                    groups.push(signature);
                } else {
                    let group = groups.last_mut().unwrap();
                    *group = compound_cost_signatures(group, &signature).unwrap();
                }
            }
            let mut grouped_balances = ResourceMultiset::default();
            let mut grouped_signatures = BTreeMap::new();
            for group in groups {
                let key = cost_signature_to_sig(&group).unwrap().lane_hash();
                *grouped_balances.0.entry(key).or_default() += 1;
                grouped_signatures.insert(key, group);
            }
            let grouped_inventory = AuthorityPhysicalInventory {
                balances: grouped_balances.clone(),
                balance_custody: grouped_balances.0.keys().map(|key| (*key, *key)).collect(),
                stacks: BTreeMap::new(),
                born_stacks: BTreeMap::new(),
            };
            let grouped_draw = AuthorityPhysicalEventDraw {
                event_id: join.event_id,
                balances: grouped_balances.clone(),
                stack_ids: Vec::new(),
            };
            let grouped = verify_physical_settlement(
                std::slice::from_ref(&join), &grouped_signatures, &grouped_inventory, &[grouped_draw],
            ).unwrap();
            prop_assert_eq!(grouped.balance_debit, grouped_balances);

            let reversed = event(&surfaces.into_iter().rev().collect::<Vec<_>>());
            let regrouped = verify_physical_settlement(
                &[reversed], &signatures, &inventory, std::slice::from_ref(&draw),
            ).unwrap();
            prop_assert_eq!(&regrouped.balance_debit, &balances);
            if let Some(key) = balances.0.keys().next().copied() {
                let mut weakened = draw.clone();
                weakened.balances = weakened.balances.checked_sub(&ResourceMultiset::singleton(key, 1)).unwrap();
                prop_assert_eq!(
                    verify_physical_settlement(&[join], &signatures, &inventory, &[weakened]),
                    Err(AuthorityError::PhysicalAuthorityMismatch),
                );
            }
        }

        #[test]
        fn born_stack_readiness_matches_all_creation_events(
            seeds in prop::collection::vec((1_u8..5, any::<u64>()), 1..13),
            insertion_seed in any::<usize>(),
            use_seed in any::<usize>(),
        ) {
            let cells = seeds.iter().map(|(atom, _)| ground(&[*atom])).collect::<Vec<_>>();
            let payer = ground(b"creation-payer");
            let payer_lane = cost_signature_to_sig(&payer).unwrap().lane_hash();
            let produce_hash = [199; 32];
            let stack_id = [198; 32];
            let inventory = AuthorityPhysicalInventory {
                balances: ResourceMultiset::singleton(payer_lane, cells.len() as u64),
                balance_custody: BTreeMap::from([(payer_lane, payer_lane)]),
                stacks: BTreeMap::from([(stack_id, cells.clone())]),
                born_stacks: BTreeMap::from([(stack_id, produce_hash)]),
            };
            let signatures = BTreeMap::from([(payer_lane, payer.clone())]);
            let mut creation_order = (0..cells.len()).collect::<Vec<_>>();
            creation_order.sort_by_key(|index| (seeds[*index].1, *index));
            let creations = creation_order.into_iter().map(|index| {
                let mut creation = event(std::slice::from_ref(&payer));
                creation.event_id = stack_transfer_event_id(&produce_hash, index as u64);
                let draw = AuthorityPhysicalEventDraw {
                    event_id: creation.event_id,
                    balances: ResourceMultiset::singleton(payer_lane, 1),
                    stack_ids: Vec::new(),
                };
                (creation, draw)
            }).collect::<Vec<_>>();
            let used = 1 + use_seed % cells.len();
            let uses = cells.iter().take(used).enumerate().map(|(index, signature)| {
                let mut use_event = event(std::slice::from_ref(signature));
                use_event.event_id = [197; 32];
                use_event.event_id[0] = index as u8;
                let draw = AuthorityPhysicalEventDraw {
                    event_id: use_event.event_id,
                    balances: ResourceMultiset::default(),
                    stack_ids: vec![stack_id],
                };
                (use_event, draw)
            }).collect::<Vec<_>>();
            let insertion = insertion_seed % (creations.len() + 1);
            let mut candidate = creations.clone();
            candidate.splice(insertion..insertion, uses.clone());
            let (events, draws): (Vec<_>, Vec<_>) = candidate.into_iter().unzip();
            let checked = verify_physical_settlement(&events, &signatures, &inventory, &draws);
            if insertion == cells.len() {
                let settlement = checked.unwrap();
                prop_assert_eq!(settlement.stack_pops, BTreeMap::from([(stack_id, used as u64)]));
                prop_assert_eq!(settlement.balance_debit, inventory.balances.clone());
            } else {
                prop_assert_eq!(checked, Err(AuthorityError::PhysicalAuthorityMismatch));
                let mut without_birth_guard = inventory.clone();
                without_birth_guard.born_stacks.clear();
                prop_assert!(verify_physical_settlement(&events, &signatures, &without_birth_guard, &draws).is_ok());
            }

            let mut complete = creations;
            complete.extend(uses);
            let (complete_events, complete_draws): (Vec<_>, Vec<_>) = complete.clone().into_iter().unzip();
            let settlement = verify_physical_settlement(&complete_events, &signatures, &inventory, &complete_draws).unwrap();
            prop_assert_eq!(settlement.stack_pops, BTreeMap::from([(stack_id, used as u64)]));
            prop_assert_eq!(settlement.balance_debit, inventory.balances.clone());
            complete.remove(0);
            let (missing_events, missing_draws): (Vec<_>, Vec<_>) = complete.into_iter().unzip();
            prop_assert_eq!(verify_physical_settlement(&missing_events, &signatures, &inventory, &missing_draws),
                Err(AuthorityError::SettlementPresentationMismatch));
            let mut empty = inventory;
            empty.stacks.insert(stack_id, Vec::new());
            prop_assert_eq!(verify_physical_settlement(&complete_events, &signatures, &empty, &complete_draws),
                Err(AuthorityError::MissingSignature));
            prop_assert_eq!(verify_physical_settlement(&[], &signatures, &empty, &[]),
                Err(AuthorityError::MissingSignature));
            empty.stacks.insert(stack_id, cells);
            prop_assert_eq!(verify_physical_settlement(&[], &signatures, &empty, &[]),
                Err(AuthorityError::SettlementPresentationMismatch));
            empty.stacks.remove(&stack_id);
            prop_assert_eq!(verify_physical_settlement(&[], &signatures, &empty, &[]),
                Err(AuthorityError::UnknownStackResource));
        }

        #[test]
        fn selected_stack_histories_preserve_exact_prefixes(
            seeds in prop::collection::vec(prop::collection::vec(1_u8..5, 1..8), 1..9),
            masks in prop::collection::vec(any::<u8>(), 1..33),
            split_seed in any::<usize>(),
        ) {
            let stacks = seeds.iter().enumerate().map(|(index, seed)| {
                let cells = (0..masks.len() + seed.len())
                    .map(|position| ground(&[seed[position % seed.len()]]))
                    .collect::<Vec<_>>();
                ([index as u8 + 1; 32], cells)
            }).chain(std::iter::once(([240; 32], vec![ground(b"untouched")]))).collect::<BTreeMap<_, _>>();
            let inventory = AuthorityPhysicalInventory {
                balances: ResourceMultiset::default(),
                balance_custody: BTreeMap::new(),
                stacks: stacks.clone(),
                born_stacks: BTreeMap::new(),
            };
            let mut counts = BTreeMap::<[u8; 32], u64>::new();
            let mut events = Vec::new();
            let mut draws = Vec::new();
            for (position, mask) in masks.iter().enumerate() {
                let mut ids = (0..seeds.len())
                    .filter(|index| mask & (1_u8 << index) != 0)
                    .map(|index| [index as u8 + 1; 32])
                    .collect::<Vec<_>>();
                if ids.is_empty() {
                    ids.push([position as u8 % seeds.len() as u8 + 1; 32]);
                }
                let signatures = ids.iter().map(|id| {
                    let used = counts.entry(*id).or_default();
                    let signature = stacks[id][*used as usize].clone();
                    *used += 1;
                    signature
                }).collect::<Vec<_>>();
                let mut selected_event = event(&signatures);
                selected_event.event_id = [position as u8 + 1; 32];
                draws.push(AuthorityPhysicalEventDraw {
                    event_id: selected_event.event_id,
                    balances: ResourceMultiset::default(),
                    stack_ids: ids,
                });
                events.push(selected_event);
            }

            let whole = verify_physical_settlement(&events, &BTreeMap::new(), &inventory, &draws).unwrap();
            prop_assert_eq!(&whole.stack_pops, &counts);
            prop_assert!(whole.balance_debit.0.is_empty());
            prop_assert!(whole.custody_debit.0.is_empty());
            prop_assert_eq!(&inventory.stacks, &stacks);
            prop_assert!(!whole.stack_pops.contains_key(&[240; 32]));

            let split = split_seed % (events.len() + 1);
            let prefix = verify_physical_settlement(&events[..split], &BTreeMap::new(), &inventory, &draws[..split]).unwrap();
            let residual_stacks = stacks.iter().map(|(id, cells)| {
                let used = prefix.stack_pops.get(id).copied().unwrap_or_default() as usize;
                (*id, cells[used..].to_vec())
            }).collect();
            let residual = AuthorityPhysicalInventory {
                balances: ResourceMultiset::default(),
                balance_custody: BTreeMap::new(),
                stacks: residual_stacks,
                born_stacks: BTreeMap::new(),
            };
            let suffix = verify_physical_settlement(&events[split..], &BTreeMap::new(), &residual, &draws[split..]).unwrap();
            for (id, expected) in &counts {
                prop_assert_eq!(
                    prefix.stack_pops.get(id).copied().unwrap_or_default()
                        + suffix.stack_pops.get(id).copied().unwrap_or_default(),
                    *expected,
                );
            }

            let first_id = draws[0].stack_ids[0];
            let mut exhausted = inventory.clone();
            exhausted.stacks.get_mut(&first_id).unwrap().truncate(counts[&first_id] as usize - 1);
            let exhausted_before = exhausted.stacks.clone();
            prop_assert_eq!(
                verify_physical_settlement(&events, &BTreeMap::new(), &exhausted, &draws),
                Err(AuthorityError::ExhaustedStackResource),
            );
            prop_assert_eq!(exhausted.stacks, exhausted_before);

            let mut duplicate = draws.clone();
            duplicate[0].stack_ids.insert(0, first_id);
            prop_assert_eq!(
                verify_physical_settlement(&events, &BTreeMap::new(), &inventory, &duplicate),
                Err(AuthorityError::NonCanonicalStackDraw),
            );
            let mut missing = inventory.clone();
            missing.stacks.remove(&first_id);
            prop_assert_eq!(
                verify_physical_settlement(&events, &BTreeMap::new(), &missing, &draws),
                Err(AuthorityError::UnknownStackResource),
            );
        }

        #[test]
        fn compound_and_split_stack_histories_preserve_each_occurrence(
            seeds in prop::collection::vec(prop::collection::vec(1_u8..5, 1..8), 1..33),
            rounds in 1_usize..9,
            split_seed in any::<usize>(),
            changed_seed in any::<usize>(),
        ) {
            let split_stacks = seeds.iter().enumerate().map(|(index, seed)| {
                let cells = (0..rounds + 2)
                    .map(|position| ground(&[seed[position % seed.len()]]))
                    .collect::<Vec<_>>();
                ([index as u8 + 1; 32], cells)
            }).collect::<BTreeMap<_, _>>();
            let grouped_cells = (0..rounds + 2).map(|position| {
                let mut signatures = split_stacks.values().map(|cells| cells[position].clone());
                let first = signatures.next().unwrap();
                signatures.fold(first, |left, right| compound_cost_signatures(&left, &right).unwrap())
            }).collect::<Vec<_>>();
            let group_id = [200; 32];
            let untouched_id = [240; 32];
            let untouched = vec![ground(b"untouched")];
            let split_inventory = AuthorityPhysicalInventory {
                balances: ResourceMultiset::default(),
                balance_custody: BTreeMap::new(),
                stacks: split_stacks.clone().into_iter()
                    .chain(std::iter::once((untouched_id, untouched.clone()))).collect(),
                born_stacks: BTreeMap::new(),
            };
            let grouped_inventory = AuthorityPhysicalInventory {
                stacks: BTreeMap::from([(group_id, grouped_cells), (untouched_id, untouched)]),
                ..split_inventory.clone()
            };
            let events = (0..rounds).map(|position| {
                let signatures = split_stacks.values().map(|cells| cells[position].clone()).collect::<Vec<_>>();
                let mut current = event(&signatures);
                current.event_id = [position as u8 + 1; 32];
                current
            }).collect::<Vec<_>>();
            let grouped_draws = events.iter().map(|current| AuthorityPhysicalEventDraw {
                event_id: current.event_id,
                balances: ResourceMultiset::default(),
                stack_ids: vec![group_id],
            }).collect::<Vec<_>>();
            let split_draws = events.iter().map(|current| AuthorityPhysicalEventDraw {
                stack_ids: split_stacks.keys().copied().collect(),
                event_id: current.event_id,
                balances: ResourceMultiset::default(),
            }).collect::<Vec<_>>();
            for (inventory, draws, selected) in [
                (&grouped_inventory, &grouped_draws, vec![group_id]),
                (&split_inventory, &split_draws, split_stacks.keys().copied().collect()),
            ] {
                let original = inventory.stacks.clone();
                let whole = verify_physical_settlement(&events, &BTreeMap::new(), inventory, draws).unwrap();
                let expected = selected.iter().map(|id| (*id, rounds as u64)).collect::<BTreeMap<_, _>>();
                prop_assert_eq!(&whole.stack_pops, &expected);
                prop_assert!(whole.balance_debit.0.is_empty());
                prop_assert!(whole.custody_debit.0.is_empty());
                prop_assert_eq!(&inventory.stacks, &original);

                let split = split_seed % (rounds + 1);
                let prefix = verify_physical_settlement(&events[..split], &BTreeMap::new(), inventory, &draws[..split]).unwrap();
                let residual = AuthorityPhysicalInventory {
                    stacks: inventory.stacks.iter().map(|(id, cells)| {
                        let used = prefix.stack_pops.get(id).copied().unwrap_or_default() as usize;
                        (*id, cells[used..].to_vec())
                    }).collect(),
                    ..inventory.clone()
                };
                let suffix = verify_physical_settlement(&events[split..], &BTreeMap::new(), &residual, &draws[split..]).unwrap();
                for id in &selected {
                    let first = prefix.stack_pops.get(id).copied().unwrap_or_default();
                    let last = suffix.stack_pops.get(id).copied().unwrap_or_default();
                    prop_assert_eq!(first + last, rounds as u64);
                    prop_assert_eq!(&residual.stacks[id][last as usize..], &original[id][rounds..]);
                }
                prop_assert_eq!(&residual.stacks[&untouched_id], &original[&untouched_id]);

                let mut changed = inventory.clone();
                let changed_id = selected[changed_seed % selected.len()];
                changed.stacks.get_mut(&changed_id).unwrap()[changed_seed % rounds] = ground(b"unfunded");
                prop_assert_eq!(
                    verify_physical_settlement(&events, &BTreeMap::new(), &changed, draws),
                    Err(AuthorityError::PhysicalAuthorityMismatch),
                );

                let mut duplicated = draws.clone();
                duplicated[0].stack_ids.insert(0, selected[0]);
                prop_assert_eq!(
                    verify_physical_settlement(&events, &BTreeMap::new(), inventory, &duplicated),
                    Err(AuthorityError::NonCanonicalStackDraw),
                );
            }
        }

        #[test]
        fn worklist_settlement_preserves_event_order_and_exact_debits(
            choices in prop::collection::vec(any::<bool>(), 1..257),
        ) {
            let left = ground(b"worklist-left");
            let right = ground(b"worklist-right");
            let left_key = cost_signature_to_sig(&left).unwrap().lane_hash();
            let right_key = cost_signature_to_sig(&right).unwrap().lane_hash();
            let mut balances = ResourceMultiset::default();
            let events = choices
                .iter()
                .enumerate()
                .map(|(index, choose_right)| {
                    let (signature, key) = if *choose_right {
                        (&right, right_key)
                    } else {
                        (&left, left_key)
                    };
                    balances = balances
                        .checked_add(&ResourceMultiset::singleton(key, 1))
                        .unwrap();
                    let mut authority_event = event(std::slice::from_ref(signature));
                    authority_event.event_id[..8]
                        .copy_from_slice(&(index as u64).to_le_bytes());
                    authority_event
                })
                .collect::<Vec<_>>();
            let inventory = AuthorityPhysicalInventory {
                balances: balances.clone(),
                balance_custody: balances.0.keys().map(|key| (*key, *key)).collect(),
                stacks: BTreeMap::new(),
                born_stacks: BTreeMap::new(),
            };
            let settlement = allocate_physical_settlement(
                &events,
                &BTreeMap::from([(left_key, left), (right_key, right)]),
                &inventory,
            )
            .unwrap();

            prop_assert_eq!(settlement.draws.len(), events.len());
            prop_assert_eq!(settlement.balance_debit, balances);
            prop_assert!(settlement
                .draws
                .iter()
                .zip(&events)
                .all(|(draw, authority_event)| draw.event_id == authority_event.event_id));
        }

        #[test]
        fn every_contiguous_partition_is_a_valid_physical_join(
            atom_count in 1_usize..9,
            cuts in prop::collection::vec(any::<bool>(), 0..8),
        ) {
            let atoms = (0..atom_count)
                .map(|index| ground(&[index as u8 + 1]))
                .collect::<Vec<_>>();
            let event = event(&atoms);
            let mut groups = Vec::<Vec<CostSignature>>::new();
            for (index, atom) in atoms.into_iter().enumerate() {
                if index == 0 || cuts.get(index - 1).copied().unwrap_or(false) {
                    groups.push(Vec::new());
                }
                groups.last_mut().unwrap().push(atom);
            }
            let mut balances = ResourceMultiset::default();
            let mut signatures = BTreeMap::new();
            for group in groups {
                let signature = signature_from_atoms(&group).unwrap();
                let key = cost_signature_to_sig(&signature).unwrap().lane_hash();
                balances = balances
                    .checked_add(&ResourceMultiset::singleton(key, 1))
                    .unwrap();
                signatures.insert(key, signature);
            }
            let inventory = AuthorityPhysicalInventory {
                balances: balances.clone(),
                balance_custody: balances.0.keys().map(|key| (*key, *key)).collect(),
                stacks: BTreeMap::new(),
                born_stacks: BTreeMap::new(),
            };
            let draws = vec![AuthorityPhysicalEventDraw {
                event_id: event.event_id,
                balances: balances.clone(),
                stack_ids: Vec::new(),
            }];

            prop_assert_eq!(
                verify_physical_settlement(
                    std::slice::from_ref(&event),
                    &signatures,
                    &inventory,
                    &draws,
                )
                .unwrap()
                .balance_debit,
                balances,
            );
            prop_assert!(
                allocate_physical_settlement(
                    std::slice::from_ref(&event),
                    &signatures,
                    &inventory,
                )
                .is_ok()
            );
        }

        #[test]
        fn authority_merge_is_permutation_invariant(
            a in prop::collection::vec(any::<u8>(), 0..64),
            b in prop::collection::vec(any::<u8>(), 0..64),
        ) {
            let first = cost_region(&ground(&a), b"first", 0).unwrap();
            let second = cost_region(&ground(&b), b"second", 0).unwrap();
            let left = CostAuthority { regions: vec![first.clone(), second.clone()] };
            let right = CostAuthority { regions: vec![second, first] };
            prop_assert_eq!(canonical_authority(&left), canonical_authority(&right));
        }

        #[test]
        fn addition_is_commutative(a in 0u64..1_000_000, b in 0u64..1_000_000) {
            let left = ResourceMultiset::singleton([1; 32], a);
            let right = ResourceMultiset::singleton([1; 32], b);
            prop_assert_eq!(left.checked_add(&right), right.checked_add(&left));
        }

        #[test]
        fn verified_realized_cost_never_exceeds_reservation(
            reserved in 0u64..10_000,
            realized in 0u64..10_000,
        ) {
            let key = [9; 32];
            let cert = certificate(ResourceMultiset::singleton(key, reserved));
            let witness = AuthorityCostWitness {
                protocol_version: AUTHORITY_ACCOUNTING_PROTOCOL_VERSION,
                certificate_id: cert.certificate_id(),
                pre_state_root: [2; 32],
                post_state_root: [4; 32],
                events: if realized == 0 { Vec::new() } else { vec![AuthorityEvent {
                    event_id: [5; 32],
                    authority: CostAuthority::default(),
                    debit: ResourceMultiset::singleton(key, realized),
                }]},
                realized: ResourceMultiset::singleton(key, realized),
                settlement: ResourceMultiset::singleton(key, realized),
                byte_cost_schedule_version: byte_schedule_version(),
                byte_cost_schedule_digest: byte_schedule_digest(),
                byte_events: Vec::new(),
                byte_cost: 0,
                byte_settlement: ResourceMultiset::default(),
                physical_draws: Vec::new(),
                born_stacks: Vec::new(),
            };
            prop_assert_eq!(witness.verify(&cert).is_ok(), realized <= reserved);
        }

        #[test]
        fn quantitative_compound_debit_is_balanced_and_exact(
            amount in 1u64..1_000_000,
            slack in 0u64..1_000_000,
        ) {
            let left = ground(b"quantitative-property-left");
            let right = ground(b"quantitative-property-right");
            let event = event(&[left.clone(), right.clone()]);
            let left_key = cost_signature_to_sig(&left).unwrap().lane_hash();
            let right_key = cost_signature_to_sig(&right).unwrap().lane_hash();
            let available = ResourceMultiset(BTreeMap::from([
                (left_key, amount.checked_add(slack).unwrap()),
                (right_key, amount.checked_add(slack).unwrap()),
            ]));

            let debit = allocate_quantitative_debit(&event, amount, &available).unwrap();
            prop_assert_eq!(debit.get(&left_key), amount);
            prop_assert_eq!(debit.get(&right_key), amount);
            prop_assert_eq!(debit.0.len(), 2);
            prop_assert!(available.dominates(&debit));
        }

        #[test]
        fn quantitative_event_permutations_preserve_local_conservation(
            outer_amount in 1u64..100_000,
            continuation_amount in 1u64..100_000,
            outer_slack in 0u64..100_000,
            continuation_slack in 0u64..100_000,
        ) {
            let outer = ground(b"property-outer");
            let continuation = ground(b"property-continuation");
            let outer_key = cost_signature_to_sig(&outer).unwrap().lane_hash();
            let continuation_key = cost_signature_to_sig(&continuation).unwrap().lane_hash();
            let events = vec![
                byte_event(
                    1,
                    AuthorityByteEventKind::Comm,
                    std::slice::from_ref(&outer),
                    outer_amount,
                ),
                byte_event(
                    2,
                    AuthorityByteEventKind::ConsumeIntroduction,
                    std::slice::from_ref(&continuation),
                    continuation_amount,
                ),
            ];
            let available = ResourceMultiset(BTreeMap::from([
                (outer_key, outer_amount.checked_add(outer_slack).unwrap()),
                (
                    continuation_key,
                    continuation_amount.checked_add(continuation_slack).unwrap(),
                ),
            ]));
            let mut reversed = events.clone();
            reversed.reverse();
            let debit = allocate_quantitative_events(&events, &available).unwrap();

            prop_assert_eq!(debit.clone(), allocate_quantitative_events(&reversed, &available).unwrap());
            prop_assert_eq!(debit.get(&outer_key), outer_amount);
            prop_assert_eq!(debit.get(&continuation_key), continuation_amount);
            prop_assert!(available.dominates(&debit));
        }
    }

    /// A Par nested `depth` levels deep through sends.
    fn send_chain(depth: usize) -> Par {
        let mut par = Par::default();
        for _ in 0..depth {
            par = Par {
                sends: vec![models::rhoapi::Send {
                    chan: Some(Par::default()),
                    data: vec![par],
                    ..Default::default()
                }],
                ..Default::default()
            };
        }
        par
    }

    fn quoted_chain(depth: usize) -> CostSignature {
        CostSignature {
            value: Some(CostSignatureValue::Quote(send_chain(depth))),
        }
    }

    /// D-F1 (DR-117): the authority pipeline of one COMM before the witness.
    /// It runs the copying merge, the instantiation (which canonicalizes
    /// before and after the new identities), the canonicalization of the
    /// observation, the empty-authority check and the demand, which
    /// canonicalizes again.
    fn legacy_comm_pipeline(
        participants: &[CostAuthority],
        persistent: &BTreeSet<[u8; 32]>,
        occurrence: [u8; 32],
    ) -> Result<(CostAuthority, ResourceMultiset<[u8; 32]>), AuthorityError> {
        let merged = merge_authorities(participants)?;
        let instantiated = instantiate_persistent_regions(&merged, persistent, occurrence)?;
        let observed = canonical_authority(&instantiated)?;
        if observed.regions.is_empty() {
            return Err(AuthorityError::MissingAuthority);
        }
        let demand = authority_demand(&observed)?;
        Ok((observed, demand))
    }

    /// D-F1 (DR-117): the same pipeline with the witness: the in-place merge,
    /// the rekey, the empty-authority check and the demand of the witness.
    fn witness_comm_pipeline(
        participants: &[CostAuthority],
        persistent: &BTreeSet<[u8; 32]>,
        occurrence: [u8; 32],
    ) -> Result<(CostAuthority, ResourceMultiset<[u8; 32]>), AuthorityError> {
        let merged = merge_canonical(participants)?;
        let rekeyed = rekey(merged, persistent, occurrence)?;
        if rekeyed.is_empty() {
            return Err(AuthorityError::MissingAuthority);
        }
        let demand = authority_demand_from_canonical(&rekeyed)?;
        Ok((rekeyed.into_authority(), demand))
    }

    /// D-F1 (DR-117): the signatures of the generated pipeline inputs, with
    /// canonical, non-canonical and missing signatures.
    fn pipeline_signature() -> impl Strategy<Value = Option<CostSignature>> {
        prop_oneof![
            4 => (0_u8..3).prop_map(|byte| Some(ground(&[byte]))),
            2 => (0_u8..3).prop_map(|byte| Some(private_name(&[byte]))),
            2 => (1_usize..4).prop_map(|depth| Some(quoted_chain(depth))),
            1 => Just(Some(CostSignature {
                value: Some(CostSignatureValue::Unit(true)),
            })),
            1 => Just(Some(
                compound_cost_signatures(&ground(&[1]), &ground(&[2])).expect("compound"),
            )),
            1 => Just(None),
            1 => Just(Some(CostSignature { value: None })),
            1 => Just(Some(CostSignature {
                value: Some(CostSignatureValue::Unit(false)),
            })),
            1 => Just(Some(CostSignature {
                value: Some(CostSignatureValue::BoundLevel(0)),
            })),
            1 => Just(Some(CostSignature {
                value: Some(CostSignatureValue::Compound(CostSignatureCompound {
                    elements: vec![ground(&[1])],
                })),
            })),
            1 => Just(Some(CostSignature {
                value: Some(CostSignatureValue::Compound(CostSignatureCompound {
                    elements: vec![ground(&[2]), ground(&[1])],
                })),
            })),
        ]
    }

    /// D-F1 (DR-117): participants with repeated identities (so equal and
    /// conflicting regions occur), short identities and the signatures above.
    fn pipeline_participants() -> impl Strategy<Value = Vec<CostAuthority>> {
        prop::collection::vec(
            prop::collection::vec((0_u8..6, 0_u8..10, pipeline_signature()), 0..4),
            0..4,
        )
        .prop_map(|participants| {
            participants
                .into_iter()
                .map(|regions| CostAuthority {
                    regions: regions
                        .into_iter()
                        .map(|(identity, shape, signature)| CostRegion {
                            instance_id: if shape == 0 {
                                vec![identity; 31]
                            } else {
                                vec![identity; 32]
                            },
                            signature,
                            // Added by the dev merge of 2026-11-18 (DR-138 item 22): the zero price
                            // is 32 zero bytes (D4). The default price is empty, and `stored_price`
                            // refuses an empty price.
                            price: stored_price_bytes(U256::ZERO),
                            // Added by G3 (DR-135): no price and no caller.
                            ..Default::default()
                        })
                        .collect(),
                })
                .collect()
        })
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// D-F1 (DR-117): the witness pipeline returns the value or the first
        /// error of the legacy pipeline, on valid, invalid and conflicting
        /// authorities.
        #[test]
        fn canonical_witness_pipeline_matches_legacy_pipeline(
            participants in pipeline_participants(),
            persistent_mask in any::<u8>(),
            occurrence in any::<[u8; 32]>(),
        ) {
            let persistent: BTreeSet<[u8; 32]> = (0_u8..6)
                .filter(|identity| persistent_mask & (1 << identity) != 0)
                .map(|identity| [identity; 32])
                .collect();
            let legacy = legacy_comm_pipeline(&participants, &persistent, occurrence);
            let witness = witness_comm_pipeline(&participants, &persistent, occurrence);
            prop_assert_eq!(witness, legacy);
        }
    }

    /// D-F1 (DR-117): the in-place merge allocates exactly what the
    /// canonicalization of the concatenated regions allocates. The copying
    /// merge allocated the copies of the regions as well.
    #[test]
    fn merge_from_borrowed_regions_copies_no_intermediate_region() {
        let participants: Vec<CostAuthority> = (1_u8..4)
            .map(|identity| CostAuthority {
                regions: vec![CostRegion {
                    instance_id: vec![identity; 32],
                    signature: Some(quoted_chain(usize::from(identity))),
                    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the zero price is 32
                    // zero bytes (D4). The default price is empty, and `stored_price` refuses an
                    // empty price.
                    price: stored_price_bytes(U256::ZERO),
                    // Added by G3 (DR-135): no price and no caller.
                    ..Default::default()
                }],
            })
            .collect();
        let flat = CostAuthority {
            regions: participants
                .iter()
                .flat_map(|authority| authority.regions.iter().cloned())
                .collect(),
        };
        let (merged, merge_bytes) =
            crate::rust::interpreter::accounting::measured_allocations(|| {
                merge_canonical(&participants)
            });
        let (canonical, canonical_bytes) =
            crate::rust::interpreter::accounting::measured_allocations(|| {
                canonical_regions(&flat.regions)
            });
        let canonical = canonical.expect("canonical").into_authority();
        assert_eq!(merged.expect("merge").into_authority(), canonical);
        assert_eq!(merge_bytes, canonical_bytes);
        let (legacy, legacy_bytes) =
            crate::rust::interpreter::accounting::measured_allocations(|| {
                merge_authorities(&participants)
            });
        assert_eq!(legacy.expect("legacy merge"), canonical);
        assert!(
            legacy_bytes > merge_bytes,
            "the copying merge allocated {legacy_bytes} bytes, the in-place merge {merge_bytes}"
        );
    }

    /// D-F1 (DR-117): a rekey that maps two regions to one new identity keeps
    /// the conflict check. Equal signatures merge into one region, and
    /// different signatures conflict.
    #[test]
    fn rekey_keeps_the_conflict_check_of_new_identities() {
        let region = |identity: u8, signature: CostSignature| CostRegion {
            instance_id: vec![identity; 32],
            signature: Some(signature),
            // Added by the dev merge of 2026-11-18 (DR-138 item 22): the zero price is 32 zero
            // bytes (D4). The default price is empty, and `stored_price` refuses an empty price.
            price: stored_price_bytes(U256::ZERO),
            // Added by G3 (DR-135): no price and no caller.
            ..Default::default()
        };
        let collide = |_: Vec<u8>| Ok(vec![9; 32]);
        let different = canonical_regions(&[region(1, ground(&[1])), region(2, ground(&[2]))])
            .expect("canonical");
        assert!(matches!(
            rekey_by(different, collide),
            Err(AuthorityError::RegionIdentityConflict)
        ));
        let equal = canonical_regions(&[region(1, ground(&[1])), region(2, ground(&[1]))])
            .expect("canonical");
        let merged = rekey_by(equal, collide).expect("equal signatures merge");
        assert_eq!(merged.as_authority().regions, vec![region(9, ground(&[1]))]);
    }

    /// Added by G3 (DR-135): every canonicalization keeps the price and the
    /// caller of a region (SA2): the canonical authority, the merge of
    /// participants, the instantiation and the rekey of persistent regions. A
    /// repeated identity with another price or another caller conflicts, as
    /// one with another signature does.
    ///
    /// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a region has no
    /// caller, so the test keeps the prices and the price conflict.
    #[test]
    fn canonical_merge_keeps_prices_and_rejects_a_price_conflict() {
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // let caller = CostCaller {
        //     signature: Some(ground(b"caller")),
        //     // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1),
        //     // so the literal amounts widen. It was: `price: 9,`
        //     price: stored_price_bytes(U256::from_u64(9)),
        // };
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1), so
        // the literal amounts widen. It was: `let priced = priced_cost_region(&ground(b"a"),
        // b"redex", 0, 3).expect("a region");`
        let priced =
            priced_cost_region(&ground(b"a"), b"redex", 0, U256::from_u64(3)).expect("a region");
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): the second region
        // records no caller. It was:
        // let called = CostRegion {
        //     caller: Some(caller.clone()),
        //     // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256 (D1),
        //     // so the literal amounts widen. It was: `..priced_cost_region(&ground(b"b"), b"redex",
        //     // 1, 0).expect("a region")`
        //     ..priced_cost_region(&ground(b"b"), b"redex", 1, U256::ZERO).expect("a region")
        // };
        let called = priced_cost_region(&ground(b"b"), b"redex", 1, U256::ZERO).expect("a region");
        let plain = cost_region(&ground(b"c"), b"redex", 2).expect("a region");
        let left = CostAuthority {
            regions: vec![called.clone(), priced.clone(), called.clone()],
        };
        let right = CostAuthority {
            regions: vec![plain.clone(), priced.clone()],
        };

        let canonical = canonical_authority(&left).expect("canonical");
        assert_eq!(canonical.regions.len(), 2);
        assert!(canonical.regions.contains(&priced));
        assert!(canonical.regions.contains(&called));

        let merged = merge_authorities([&left, &right]).expect("a merge");
        let witness = merge_canonical([&left, &right]).expect("a merge");
        assert_eq!(witness.clone().into_authority(), merged);
        assert_eq!(merged.regions.len(), 3);
        for region in [&priced, &called, &plain] {
            assert!(merged.regions.contains(region));
        }

        let persistent: BTreeSet<[u8; 32]> = [priced
            .instance_id
            .as_slice()
            .try_into()
            .expect("a 32-byte identity")]
        .into();
        let occurrence = [4; 32];
        let instantiated =
            instantiate_persistent_regions(&merged, &persistent, occurrence).expect("instantiated");
        let rekeyed = rekey(witness, &persistent, occurrence)
            .expect("rekeyed")
            .into_authority();
        assert_eq!(rekeyed, instantiated);
        assert!(!instantiated.regions.contains(&priced));
        let fresh = instantiated
            .regions
            .iter()
            .find(|region| region.signature == priced.signature)
            .expect("the persistent region has a fresh identity");
        assert_ne!(fresh.instance_id, priced.instance_id);
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the region stores its price as
        // 32 bytes (D4).
        // assert_eq!(fresh.price, 3);
        assert_eq!(fresh.price, stored_price_bytes(U256::from_u64(3)));
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // assert_eq!(fresh.caller, None);
        assert!(instantiated.regions.contains(&called));
        assert!(instantiated.regions.contains(&plain));

        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): one conflicting
        // region is left, so the loop over the conflicts is one check. It was:
        // for conflict in [
        let conflict = CostRegion {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are U256
            // (D1), so the literal amounts widen. It was: `price: 4,`
            price: stored_price_bytes(U256::from_u64(4)),
            ..priced.clone()
        };
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a region has no
        // caller to conflict on. It was:
        // CostRegion {
        //     caller: Some(caller.clone()),
        //     ..priced.clone()
        // },
        // CostRegion {
        //     caller: Some(CostCaller {
        //         // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are
        //         // U256 (D1), so the literal amounts widen. It was: `price: 10,`
        //         price: stored_price_bytes(U256::from_u64(10)),
        //         ..caller.clone()
        //     }),
        //     ..called.clone()
        // },
        // CostRegion {
        //     caller: None,
        //     ..called.clone()
        // },
        // ] {
        let conflicting = CostAuthority {
            regions: vec![conflict],
        };
        assert_eq!(
            merge_authorities([&merged, &conflicting]),
            Err(AuthorityError::RegionIdentityConflict)
        );
        assert_eq!(
            merge_canonical([&merged, &conflicting]).map(CanonicalAuthority::into_authority),
            Err(AuthorityError::RegionIdentityConflict)
        );
        // }

        let collide = |_: Vec<u8>| Ok(vec![9; 32]);
        let priced_at = |entropy: &[u8], price: u64| {
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): priced_cost_region takes a
            // U256 price; the closure keeps its u64 price and widens it.
            // priced_cost_region(&ground(b"a"), entropy, 0, price).expect("a region")
            priced_cost_region(&ground(b"a"), entropy, 0, U256::from_u64(price)).expect("a region")
        };
        let other_prices =
            canonical_regions(&[priced_at(b"one", 1), priced_at(b"two", 2)]).expect("canonical");
        assert!(matches!(
            rekey_by(other_prices, collide),
            Err(AuthorityError::RegionIdentityConflict)
        ));
        let equal_prices =
            canonical_regions(&[priced_at(b"one", 2), priced_at(b"two", 2)]).expect("canonical");
        let rekeyed = rekey_by(equal_prices, collide).expect("equal terms merge");
        assert_eq!(rekeyed.as_authority().regions, vec![CostRegion {
            instance_id: vec![9; 32],
            ..priced_at(b"one", 2)
        }]);
    }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): every region stores its price as
    // exactly 32 bytes (D4), and cost_region stores the zero price, so a region without a price no
    // longer encodes to the bytes of a region before G3. The test below checks the 32-byte encoding
    // and the refusal of the legacy bytes, which hold no price (D5). It was:
    // /// Added by G3 (DR-135): a region without a price and a caller encodes to
    // /// the prost bytes of a region before G3, field 1 (the identity) and
    // /// field 2 (the signature), and those bytes decode to it. Prost omits a
    // /// zero price and an absent caller, so genesis and system work keep their
    // /// observation bytes. A price appends field 3 and a caller field 4. The
    // /// price is not part of the identity.
    // #[test]
    // fn unpriced_regions_keep_their_prost_bytes() {
    //     fn legacy_bytes(region: &CostRegion) -> Vec<u8> {
    //         let mut bytes = Vec::new();
    //         prost::encoding::bytes::encode(1, &region.instance_id, &mut bytes);
    //         if let Some(signature) = region.signature.as_ref() {
    //             prost::encoding::message::encode(2, signature, &mut bytes);
    //         }
    //         bytes
    //     }
    //     let signatures = [
    //         ground(b"a"),
    //         private_name(&[7; 32]),
    //         compound_cost_signatures(&ground(b"a"), &private_name(&[7; 32])).expect("a compound"),
    //         CostSignature {
    //             value: Some(CostSignatureValue::Unit(true)),
    //         },
    //     ];
    //     for signature in &signatures {
    //         for discriminator in [0, 1, u32::MAX] {
    //             let region = cost_region(signature, b"entropy", discriminator).expect("a region");
    //             assert_eq!(
    //                 // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are
    //                 // U256 (D1), so the literal amounts widen. It was:
    //                 // `priced_cost_region(signature, b"entropy", discriminator, 0).expect("a
    //                 // region"),`
    //                 priced_cost_region(signature, b"entropy", discriminator, U256::ZERO)
    //                     .expect("a region"),
    //                 region
    //             );
    //             let legacy = legacy_bytes(&region);
    //             assert_eq!(region.encode_to_vec(), legacy);
    //             assert_eq!(
    //                 CostRegion::decode(legacy.as_slice()).expect("legacy bytes decode"),
    //                 region
    //             );
    //             let mut legacy_authority = Vec::new();
    //             prost::encoding::bytes::encode(1, &legacy, &mut legacy_authority);
    //             assert_eq!(
    //                 CostAuthority {
    //                     regions: vec![region.clone()],
    //                 }
    //                 .encode_to_vec(),
    //                 legacy_authority
    //             );
    //             for price in [1, 127, 128, u64::MAX] {
    //                 let priced = priced_cost_region(signature, b"entropy", discriminator, price)
    //                     .expect("a region");
    //                 assert_eq!(priced.instance_id, region.instance_id);
    //                 let mut expected = legacy.clone();
    //                 prost::encoding::uint64::encode(3, &price, &mut expected);
    //                 assert_eq!(priced.encode_to_vec(), expected);
    //             }
    //             let caller = CostCaller {
    //                 signature: Some(signature.clone()),
    //                 // Changed by the dev merge of 2026-11-18 (DR-138 item 22): token amounts are
    //                 // U256 (D1), so the literal amounts widen. It was: `price: 5,`
    //                 price: stored_price_bytes(U256::from_u64(5)),
    //             };
    //             let called = CostRegion {
    //                 caller: Some(caller.clone()),
    //                 ..region.clone()
    //             };
    //             let mut expected = legacy.clone();
    //             prost::encoding::message::encode(4, &caller, &mut expected);
    //             assert_eq!(called.encode_to_vec(), expected);
    //         }
    //     }
    // }
    /// Added by the dev merge of 2026-11-18 (DR-138 item 22): every region encodes field 1 (the
    /// identity), field 2 (the signature), field 4 (the caller, when it has one) and field 5, its
    /// price as exactly 32 unsigned big-endian bytes (D4), also for the zero price. Prost encodes
    /// the fields in tag order. The price is not part of the identity. The bytes of a region
    /// before G3 hold no price, and the price that they decode to is refused (D5).
    ///
    /// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): field 4 is reserved,
    /// because no region records a caller.
    #[test]
    fn region_prices_encode_as_32_bytes_outside_the_identity() {
        fn legacy_bytes(region: &CostRegion) -> Vec<u8> {
            let mut bytes = Vec::new();
            prost::encoding::bytes::encode(1, &region.instance_id, &mut bytes);
            if let Some(signature) = region.signature.as_ref() {
                prost::encoding::message::encode(2, signature, &mut bytes);
            }
            bytes
        }
        let signatures = [
            ground(b"a"),
            private_name(&[7; 32]),
            compound_cost_signatures(&ground(b"a"), &private_name(&[7; 32])).expect("a compound"),
            CostSignature {
                value: Some(CostSignatureValue::Unit(true)),
            },
        ];
        let prices = [
            U256::ONE,
            U256::from_u64(127),
            U256::from_u64(128),
            U256::from_u64(u64::MAX),
            U256::from_u128(1_u128 << 64),
            U256::MAX,
        ];
        for signature in &signatures {
            for discriminator in [0, 1, u32::MAX] {
                let region = cost_region(signature, b"entropy", discriminator).expect("a region");
                assert_eq!(
                    priced_cost_region(signature, b"entropy", discriminator, U256::ZERO)
                        .expect("a region"),
                    region
                );
                assert_eq!(stored_price(&region.price), Ok(U256::ZERO));
                let mut encoded = legacy_bytes(&region);
                prost::encoding::bytes::encode(5, &stored_price_bytes(U256::ZERO), &mut encoded);
                assert_eq!(region.encode_to_vec(), encoded);
                assert_eq!(
                    CostRegion::decode(encoded.as_slice()).expect("the region bytes decode"),
                    region
                );
                let legacy = CostRegion::decode(legacy_bytes(&region).as_slice())
                    .expect("legacy bytes decode");
                assert_eq!(
                    stored_price(&legacy.price),
                    Err(AuthorityError::InvalidPrice)
                );
                let mut authority = Vec::new();
                prost::encoding::bytes::encode(1, &encoded, &mut authority);
                assert_eq!(
                    CostAuthority {
                        regions: vec![region.clone()],
                    }
                    .encode_to_vec(),
                    authority
                );
                for price in prices {
                    let priced = priced_cost_region(signature, b"entropy", discriminator, price)
                        .expect("a region");
                    assert_eq!(priced.instance_id, region.instance_id);
                    assert_eq!(stored_price(&priced.price), Ok(price));
                    let mut expected = legacy_bytes(&region);
                    prost::encoding::bytes::encode(5, &stored_price_bytes(price), &mut expected);
                    assert_eq!(priced.encode_to_vec(), expected);
                }
                // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): field 4 is
                // reserved, because no region records a caller. It was:
                // let caller = CostCaller {
                //     signature: Some(signature.clone()),
                //     price: stored_price_bytes(U256::from_u64(5)),
                // };
                // let called = CostRegion {
                //     caller: Some(caller.clone()),
                //     ..region.clone()
                // };
                // let mut expected = legacy_bytes(&region);
                // prost::encoding::message::encode(4, &caller, &mut expected);
                // prost::encoding::bytes::encode(5, &stored_price_bytes(U256::ZERO), &mut expected);
                // assert_eq!(called.encode_to_vec(), expected);
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, the mask): the
    /// identity that `rekeyed_key` gives a region is the identity that `rekey` gives it, for a
    /// persistent region and for any other, so the mask finds each region of the data seals at
    /// its position in the rekeyed witness.
    #[test]
    fn rekeyed_key_is_the_identity_that_rekey_gives() {
        let region = |identity: u8| CostRegion {
            instance_id: vec![identity; 32],
            signature: Some(ground(&[identity])),
            price: stored_price_bytes(U256::ZERO),
            ..Default::default()
        };
        let witness =
            canonical_regions(&[region(1), region(2), region(3)]).expect("a canonical witness");
        let occurrence = [9_u8; 32];
        for persistent in [Vec::new(), vec![[1_u8; 32]], vec![[2; 32], [3; 32]], vec![
            [1; 32], [2; 32], [3; 32],
        ]] {
            let persistent: BTreeSet<[u8; 32]> = persistent.into_iter().collect();
            let rekeyed = rekey(witness.clone(), &persistent, occurrence).expect("no conflict");
            assert_eq!(rekeyed.regions().len(), 3);
            for identity in [1_u8, 2, 3] {
                let key = rekeyed_key([identity; 32], &persistent, occurrence);
                assert_eq!(key == [identity; 32], !persistent.contains(&[identity; 32]));
                let position = rekeyed
                    .regions()
                    .binary_search_by(|region| region.instance_id.as_slice().cmp(key.as_slice()))
                    .expect("the rekeyed identity is in the witness");
                assert_eq!(
                    rekeyed.regions()[position].signature,
                    Some(ground(&[identity]))
                );
            }
        }
    }

    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, identity (i)):
    /// identity (i) commits the origin, the price, the firing limit and the identity encoding of
    /// the signature, and `has_origin_identity` recomputes it from the terms of the region. Another
    /// origin, price, limit or signature gives another identity. A region whose terms differ from
    /// those of its identity, an entropy region, a region without a signature and a region whose
    /// price is not 32 bytes have no identity (i) of the origin. Identity (i) has 32 bytes, as the
    /// entropy identity has, so the region encodes to the length of the entropy region of the same
    /// terms.
    #[test]
    fn origin_identity_commits_its_terms_and_recomputes() {
        let origin = [7_u8; 32];
        let signature = ground(b"a");
        let price = U256::from_u64(11);
        let region =
            origin_cost_region(&signature, &origin, price, Some(5)).expect("an origin region");
        assert_eq!(region.instance_id.len(), 32);
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // assert_eq!(region.caller, None);
        assert!(has_origin_identity(&region, &origin));
        assert!(!has_origin_identity(&region, &[8; 32]));
        for (from, terms_price, limit, terms_signature) in [
            ([8_u8; 32], price, Some(5), signature.clone()),
            (origin, U256::from_u64(12), Some(5), signature.clone()),
            (origin, price, Some(6), signature.clone()),
            (origin, price, Some(0), signature.clone()),
            (origin, price, None, signature.clone()),
            (origin, price, Some(5), ground(b"b")),
        ] {
            let other = origin_cost_region(&terms_signature, &from, terms_price, limit)
                .expect("an origin region");
            assert_ne!(other.instance_id, region.instance_id);
            assert!(has_origin_identity(&other, &from));
        }
        for forged in [
            CostRegion {
                price: stored_price_bytes(U256::from_u64(12)),
                ..region.clone()
            },
            CostRegion {
                firing_limit: None,
                ..region.clone()
            },
            CostRegion {
                signature: Some(ground(b"b")),
                ..region.clone()
            },
            CostRegion {
                signature: None,
                ..region.clone()
            },
            CostRegion {
                price: Vec::new(),
                ..region.clone()
            },
        ] {
            assert!(!has_origin_identity(&forged, &origin), "{forged:?}");
        }
        let entropy = CostRegion {
            firing_limit: Some(5),
            ..priced_cost_region(&signature, b"entropy", 0, price).expect("an entropy region")
        };
        assert!(!has_origin_identity(&entropy, &origin));
        assert_eq!(entropy.encoded_len(), region.encoded_len());
    }
}
