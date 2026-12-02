use crypto::rust::public_key::PublicKey;
use models::rhoapi::connective::ConnectiveInstance;
use models::rhoapi::cost_signature::Value;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{Connective, CostSignature, Expr, New, Par};

// Changed by the ca-canary merge of 2026-11-28 (R-6): `unresolved_owner` no longer encodes a
// signature itself. It was:
// use prost::Message;
use super::kind::is_stack_body;
use super::{RevStackError, WalletOwner};

pub fn name_owner(name: &Par) -> Option<WalletOwner> {
    let solely_unforgeable = name.sends.is_empty()
        && name.receives.is_empty()
        && name.news.is_empty()
        && name.exprs.is_empty()
        && name.matches.is_empty()
        && name.bundles.is_empty()
        && name.connectives.is_empty()
        && name.conditionals.is_empty()
        && name.cost_signed_terms.is_empty()
        && name.cost_stacks.is_empty();
    match (solely_unforgeable, name.unforgeables.as_slice()) {
        (true, [unforgeable]) => match &unforgeable.unf_instance {
            Some(UnfInstance::GDeployerIdBody(id)) => {
                WalletOwner::from_public_key(&PublicKey::from_bytes(&id.public_key)).ok()
            }
            Some(UnfInstance::GPrincipalIdBody(id)) if id.key_family == 1 => {
                WalletOwner::from_public_key(&PublicKey::from_bytes(&id.public_key)).ok()
            }
            Some(UnfInstance::GPrivateBody(private)) => {
                Some(WalletOwner::from_unforgeable(private))
            }
            _ => None,
        },
        _ => None,
    }
}

pub fn signature_owner(signature: &CostSignature) -> Result<WalletOwner, RevStackError> {
    let unresolved = || {
        RevStackError::InvalidOwner(format!(
            "the signature names no wallet: {:?}",
            signature.value
        ))
    };
    match &signature.value {
        Some(Value::Ground(ground)) => WalletOwner::from_ground(ground),
        Some(Value::Name(name)) => name_owner(name).ok_or_else(unresolved),
        Some(Value::Quote(process)) => Ok(super::process::process_owner(process)),
        Some(Value::Compound(compound)) => WalletOwner::compound(
            compound
                .elements
                .iter()
                .map(signature_owner)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        _ => Err(unresolved()),
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4): the
// wallets that a REV-stack native may draw on, from the signature of the
// region around the call (r28:742, r28:753). The first value is the owner of
// the seal. A compound seal holds each component and the compound. A unit and
// a bound level name no wallet.
pub fn wallet_owners_of(
    signature: &CostSignature,
) -> Result<(WalletOwner, Vec<WalletOwner>), RevStackError> {
    let owner = signature_owner(signature)?;
    let signers = match &owner {
        WalletOwner::Compound(components) => {
            let mut signers = Vec::with_capacity(components.len() + 1);
            signers.extend(components.iter().cloned());
            signers.push(owner.clone());
            signers
        }
        single => vec![single.clone()],
    };
    Ok((owner, signers))
}

pub fn admissible(owner: &WalletOwner, signers: &[WalletOwner]) -> bool {
    match owner {
        WalletOwner::Compound(components) => components.iter().all(|c| signers.contains(c)),
        single => signers.contains(single),
    }
}

pub fn paying_owners(
    deployer: &WalletOwner,
    named: &[WalletOwner],
    joint: &[WalletOwner],
) -> Vec<WalletOwner> {
    if named.is_empty() {
        return vec![deployer.clone()];
    }
    let mut owners: Vec<WalletOwner> = Vec::new();
    for owner in named {
        let components = match owner {
            compound if joint.contains(compound) => vec![compound.clone()],
            WalletOwner::Compound(components) => components.clone(),
            single => vec![single.clone()],
        };
        for component in components {
            if !owners.contains(&component) {
                owners.push(component);
            }
        }
    }
    owners.sort_by_cached_key(WalletOwner::canonical_bytes);
    owners
}

fn unresolved_owner(signature: &CostSignature) -> WalletOwner {
    // Changed by the ca-canary merge of 2026-11-28 (R-6): the owner is derived from the identity
    // encoding, which clears every `locally_free`. It was:
    // WalletOwner::Unforgeable(signature.encode_to_vec())
    WalletOwner::Unforgeable(
        crate::rust::interpreter::accounting::authority::signature_identity_encoding(
            signature.clone(),
        ),
    )
}

// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 6; step 6): the walk of the owners
// that a term names uses an explicit work stack (K13), and each resolved owner keeps the static
// signature that names it, which `resolved_signatures` gives the holders of a firing. It was:
// enum Named {
//     Resolved(WalletOwner),
//     Quoted(WalletOwner, WalletOwner),
//     Unresolved(WalletOwner),
// }
//
// fn collect(term: &Par) -> Vec<Named> {
//     let mut named = Vec::new();
//     let mut scope = Vec::new();
//     visit_par(term, &mut scope, &mut named);
//     named
// }
//
// pub fn named_owners(term: &Par) -> Vec<WalletOwner> {
//     collect(term)
//         .into_iter()
//         .map(|named| match named {
//             Named::Resolved(owner) | Named::Quoted(_, owner) | Named::Unresolved(owner) => owner,
//         })
//         .collect()
// }
//
// pub fn resolved_owners(term: &Par) -> Vec<WalletOwner> {
//     collect(term)
//         .into_iter()
//         .filter_map(|named| match named {
//             Named::Resolved(owner) | Named::Quoted(owner, _) => Some(owner),
//             Named::Unresolved(_) => None,
//         })
//         .collect()
// }
//
// type Scope = Vec<Option<WalletOwner>>;
//
// fn static_owner(signature: &CostSignature, scope: &Scope) -> Option<WalletOwner> {
//     match &signature.value {
//         Some(Value::BoundLevel(index)) => usize::try_from(*index)
//             .ok()
//             .and_then(|index| scope.len().checked_sub(index + 1))
//             .and_then(|position| scope[position].clone()),
//         Some(Value::Name(name)) => name_owner(name),
//         Some(Value::Compound(compound)) => compound
//             .elements
//             .iter()
//             .map(|element| static_owner(element, scope))
//             .collect::<Option<Vec<_>>>()
//             .and_then(|owners| WalletOwner::compound(owners).ok()),
//         _ => None,
//     }
// }
//
// fn names_a_kind(signature: &CostSignature, scope: &Scope) -> bool {
//     match &signature.value {
//         Some(Value::BoundLevel(_)) => static_owner(signature, scope).is_none(),
//         Some(Value::Name(_)) => super::kind::stack_kind(signature).is_some(),
//         _ => false,
//     }
// }
//
// enum StackSeal {
//     Kind,
//     KindPaidBy(CostSignature),
//     Wallet,
// }
//
// fn stack_payer(signature: &CostSignature, scope: &Scope) -> StackSeal {
//     let Some(Value::Compound(compound)) = &signature.value else {
//         return if names_a_kind(signature, scope) {
//             StackSeal::Kind
//         } else {
//             StackSeal::Wallet
//         };
//     };
//     let (kinds, payers): (Vec<_>, Vec<_>) = compound
//         .elements
//         .iter()
//         .cloned()
//         .partition(|element| names_a_kind(element, scope));
//     match (kinds.is_empty(), payers.len()) {
//         (true, _) => StackSeal::Wallet,
//         (false, 0) => StackSeal::Kind,
//         (false, 1) => StackSeal::KindPaidBy(payers.into_iter().next().expect("one payer")),
//         (false, _) => StackSeal::KindPaidBy(CostSignature {
//             value: Some(Value::Compound(models::rhoapi::CostSignatureCompound {
//                 elements: payers,
//             })),
//         }),
//     }
// }
//
// fn name_signature(signature: &CostSignature, scope: &mut Scope, named: &mut Vec<Named>) {
//     named.push(match (static_owner(signature, scope), &signature.value) {
//         (Some(owner), _) => Named::Resolved(owner),
//         (None, Some(Value::Quote(process))) => Named::Quoted(
//             super::process::process_owner(process),
//             unresolved_owner(signature),
//         ),
//         (None, _) => Named::Unresolved(unresolved_owner(signature)),
//     });
//     visit_signature_pars(signature, scope, named);
// }
//
// fn visit_signature_pars(signature: &CostSignature, scope: &mut Scope, named: &mut Vec<Named>) {
//     match &signature.value {
//         Some(Value::Quote(par)) | Some(Value::Name(par)) => visit_par(par, scope, named),
//         Some(Value::Compound(compound)) => compound
//             .elements
//             .iter()
//             .for_each(|element| visit_signature_pars(element, scope, named)),
//         _ => {}
//     }
// }
//
// fn with_binders(
//     scope: &mut Scope,
//     binders: Vec<Option<WalletOwner>>,
//     body: Option<&Par>,
//     named: &mut Vec<Named>,
// ) {
//     let depth = scope.len();
//     scope.extend(binders);
//     if let Some(body) = body {
//         visit_par(body, scope, named);
//     }
//     scope.truncate(depth);
// }
//
// fn new_binders(new: &New) -> Vec<Option<WalletOwner>> {
//     let count = usize::try_from(new.bind_count).unwrap_or(0);
//     let fresh = count.saturating_sub(new.uri.len());
//     std::iter::repeat_n(None, fresh)
//         .chain(
//             new.uri
//                 .iter()
//                 .map(|uri| new.injections.get(uri).and_then(name_owner)),
//         )
//         .collect()
// }
//
// fn visit_par(par: &Par, scope: &mut Scope, named: &mut Vec<Named>) {
//     for term in &par.cost_signed_terms {
//         let stack_body = term.body.as_ref().is_some_and(is_stack_body);
//         match &term.signature {
//             Some(signature) if stack_body => match stack_payer(signature, scope) {
//                 StackSeal::Kind => visit_signature_pars(signature, scope, named),
//                 StackSeal::KindPaidBy(payer) => {
//                     name_signature(&payer, scope, named);
//                     visit_signature_pars(signature, scope, named);
//                 }
//                 StackSeal::Wallet => name_signature(signature, scope, named),
//             },
//             Some(signature) => name_signature(signature, scope, named),
//             None => {}
//         }
//         if let Some(body) = &term.body {
//             visit_par(body, scope, named);
//         }
//     }
//     for stack in &par.cost_stacks {
//         for cell in &stack.cells {
//             visit_signature_pars(cell, scope, named);
//         }
//     }
//     for send in &par.sends {
//         send.chan
//             .iter()
//             .chain(&send.data)
//             .for_each(|p| visit_par(p, scope, named));
//     }
//     for receive in &par.receives {
//         for bind in &receive.binds {
//             if let Some(signature) = &bind.cost_signature {
//                 name_signature(signature, scope, named);
//             }
//             bind.source.iter().for_each(|p| visit_par(p, scope, named));
//         }
//         let bound = usize::try_from(receive.bind_count).unwrap_or(0);
//         with_binders(scope, vec![None; bound], receive.body.as_ref(), named);
//     }
//     for new in &par.news {
//         with_binders(scope, new_binders(new), new.p.as_ref(), named);
//     }
//     for matched in &par.matches {
//         matched
//             .target
//             .iter()
//             .for_each(|p| visit_par(p, scope, named));
//         for case in &matched.cases {
//             let bound = usize::try_from(case.free_count).unwrap_or(0);
//             with_binders(scope, vec![None; bound], case.source.as_ref(), named);
//         }
//     }
//     for bundle in &par.bundles {
//         bundle.body.iter().for_each(|p| visit_par(p, scope, named));
//     }
//     for conditional in &par.conditionals {
//         [
//             &conditional.condition,
//             &conditional.if_true,
//             &conditional.if_false,
//         ]
//         .into_iter()
//         .flatten()
//         .for_each(|p| visit_par(p, scope, named));
//     }
//     for connective in &par.connectives {
//         visit_connective(connective, scope, named);
//     }
//     for expr in &par.exprs {
//         visit_expr(expr, scope, named);
//     }
// }
//
// fn visit_connective(connective: &Connective, scope: &mut Scope, named: &mut Vec<Named>) {
//     match &connective.connective_instance {
//         Some(ConnectiveInstance::ConnAndBody(body))
//         | Some(ConnectiveInstance::ConnOrBody(body)) => {
//             body.ps.iter().for_each(|p| visit_par(p, scope, named))
//         }
//         Some(ConnectiveInstance::ConnNotBody(p)) => visit_par(p, scope, named),
//         _ => {}
//     }
// }
//
// fn visit_expr(expr: &Expr, scope: &mut Scope, named: &mut Vec<Named>) {
//     let mut pars: Vec<&Par> = Vec::new();
//     match &expr.expr_instance {
//         Some(ExprInstance::ENotBody(e)) => pars.extend(&e.p),
//         Some(ExprInstance::ENegBody(e)) => pars.extend(&e.p),
//         Some(ExprInstance::EMultBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EDivBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EModBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EPlusBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EMinusBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::ELtBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::ELteBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EGtBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EGteBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EEqBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::ENeqBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EAndBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EOrBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EPercentPercentBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EPlusPlusBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EMinusMinusBody(e)) => pars.extend(e.p1.iter().chain(&e.p2)),
//         Some(ExprInstance::EMatchesBody(e)) => pars.extend(e.target.iter().chain(&e.pattern)),
//         Some(ExprInstance::EListBody(e)) => pars.extend(&e.ps),
//         Some(ExprInstance::ETupleBody(e)) => pars.extend(&e.ps),
//         Some(ExprInstance::ESetBody(e)) => pars.extend(&e.ps),
//         Some(ExprInstance::EPathmapBody(e)) => pars.extend(&e.ps),
//         Some(ExprInstance::EZipperBody(e)) => {
//             pars.extend(e.pathmap.iter().flat_map(|pathmap| &pathmap.ps))
//         }
//         Some(ExprInstance::EMapBody(e)) => {
//             pars.extend(e.kvs.iter().flat_map(|kv| kv.key.iter().chain(&kv.value)))
//         }
//         Some(ExprInstance::EMethodBody(e)) => pars.extend(e.target.iter().chain(&e.arguments)),
//         _ => {}
//     }
//     pars.into_iter().for_each(|p| visit_par(p, scope, named));
// }

enum Named {
    Resolved(WalletOwner, CostSignature),
    Quoted(WalletOwner, WalletOwner, CostSignature),
    Unresolved(WalletOwner),
}

enum Binders<'a> {
    Fresh(usize),
    New(&'a New),
}

enum Frame<'a> {
    Par(&'a Par),
    Name(&'a CostSignature),
    PaidBy(CostSignature, Vec<&'a CostSignature>),
    SignaturePars(&'a CostSignature),
    Bind(Binders<'a>, Option<&'a Par>),
    Truncate(usize),
}

fn collect(term: &Par) -> Vec<Named> {
    let mut named = Vec::new();
    let mut scope = Scope::new();
    let mut work = vec![Frame::Par(term)];
    while let Some(frame) = work.pop() {
        match frame {
            Frame::Par(par) => par_frames(par, &scope, &mut work),
            Frame::Name(signature) => {
                named.push(name_of(signature, &scope));
                work.push(Frame::SignaturePars(signature));
            }
            Frame::PaidBy(payer, elements) => {
                named.push(name_of(&payer, &scope));
                work.extend(elements.into_iter().rev().map(Frame::SignaturePars));
            }
            Frame::SignaturePars(signature) => match &signature.value {
                Some(Value::Quote(par)) | Some(Value::Name(par)) => work.push(Frame::Par(par)),
                Some(Value::Compound(compound)) => {
                    work.extend(compound.elements.iter().rev().map(Frame::SignaturePars))
                }
                _ => {}
            },
            Frame::Bind(binders, body) => {
                let depth = scope.len();
                match binders {
                    Binders::Fresh(count) => scope.extend(std::iter::repeat_n(None, count)),
                    Binders::New(new) => scope.extend(new_binders(new)),
                }
                work.push(Frame::Truncate(depth));
                if let Some(body) = body {
                    work.push(Frame::Par(body));
                }
            }
            Frame::Truncate(depth) => scope.truncate(depth),
        }
    }
    named
}

pub fn named_owners(term: &Par) -> Vec<WalletOwner> {
    collect(term)
        .into_iter()
        .map(|named| match named {
            Named::Resolved(owner, _) | Named::Quoted(_, owner, _) | Named::Unresolved(owner) => {
                owner
            }
        })
        .collect()
}

pub fn resolved_owners(term: &Par) -> Vec<WalletOwner> {
    collect(term)
        .into_iter()
        .filter_map(|named| match named {
            Named::Resolved(owner, _) | Named::Quoted(owner, _, _) => Some(owner),
            Named::Unresolved(_) => None,
        })
        .collect()
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 6; step 6): the static signature of
/// each owner of `resolved_owners`, in the same order. A bound level that a `new` injection
/// binds becomes the name of the injection.
pub fn resolved_signatures(term: &Par) -> Vec<CostSignature> {
    collect(term)
        .into_iter()
        .filter_map(|named| match named {
            Named::Resolved(_, signature) | Named::Quoted(_, _, signature) => Some(signature),
            Named::Unresolved(_) => None,
        })
        .collect()
}

type Scope = Vec<Option<(WalletOwner, CostSignature)>>;

fn static_owner(signature: &CostSignature, scope: &Scope) -> Option<(WalletOwner, CostSignature)> {
    enum Step<'a> {
        Enter(&'a CostSignature),
        Compound(usize),
    }
    let mut steps = vec![Step::Enter(signature)];
    let mut values: Vec<(WalletOwner, CostSignature)> = Vec::new();
    while let Some(step) = steps.pop() {
        match step {
            Step::Enter(current) => match &current.value {
                Some(Value::BoundLevel(index)) => values.push(
                    usize::try_from(*index)
                        .ok()
                        .and_then(|index| scope.len().checked_sub(index.checked_add(1)?))
                        .and_then(|position| scope[position].clone())?,
                ),
                Some(Value::Name(name)) => values.push((name_owner(name)?, current.clone())),
                Some(Value::Compound(compound)) => {
                    steps.push(Step::Compound(compound.elements.len()));
                    steps.extend(compound.elements.iter().rev().map(Step::Enter));
                }
                _ => return None,
            },
            Step::Compound(count) => {
                let parts = values.split_off(values.len().checked_sub(count)?);
                let mut owners = Vec::with_capacity(parts.len());
                let mut elements = Vec::with_capacity(parts.len());
                for (owner, element) in parts {
                    owners.push(owner);
                    elements.push(element);
                }
                values.push((WalletOwner::compound(owners).ok()?, CostSignature {
                    value: Some(Value::Compound(models::rhoapi::CostSignatureCompound {
                        elements,
                    })),
                }));
            }
        }
    }
    values.pop()
}

fn names_a_kind(signature: &CostSignature, scope: &Scope) -> bool {
    match &signature.value {
        Some(Value::BoundLevel(_)) => static_owner(signature, scope).is_none(),
        Some(Value::Name(_)) => super::kind::stack_kind(signature).is_some(),
        _ => false,
    }
}

fn name_of(signature: &CostSignature, scope: &Scope) -> Named {
    match (static_owner(signature, scope), &signature.value) {
        (Some((owner, resolved)), _) => Named::Resolved(owner, resolved),
        (None, Some(Value::Quote(process))) => Named::Quoted(
            super::process::process_owner(process),
            unresolved_owner(signature),
            signature.clone(),
        ),
        (None, _) => Named::Unresolved(unresolved_owner(signature)),
    }
}

fn signature_frames<'a>(
    signature: &'a CostSignature,
    stack_body: bool,
    scope: &Scope,
    frames: &mut Vec<Frame<'a>>,
) {
    if !stack_body {
        frames.push(Frame::Name(signature));
        return;
    }
    let Some(Value::Compound(compound)) = &signature.value else {
        frames.push(match names_a_kind(signature, scope) {
            true => Frame::SignaturePars(signature),
            false => Frame::Name(signature),
        });
        return;
    };
    let (kinds, payers): (Vec<&CostSignature>, Vec<&CostSignature>) = compound
        .elements
        .iter()
        .partition(|element| names_a_kind(element, scope));
    match (kinds.is_empty(), payers.as_slice()) {
        (true, _) => frames.push(Frame::Name(signature)),
        (false, []) => frames.push(Frame::SignaturePars(signature)),
        (false, [payer]) => {
            frames.push(Frame::Name(payer));
            frames.push(Frame::SignaturePars(signature));
        }
        (false, _) => {
            let payer = CostSignature {
                value: Some(Value::Compound(models::rhoapi::CostSignatureCompound {
                    elements: payers.iter().map(|payer| (*payer).clone()).collect(),
                })),
            };
            frames.push(Frame::PaidBy(payer, payers));
            frames.push(Frame::SignaturePars(signature));
        }
    }
}

fn new_binders(new: &New) -> impl Iterator<Item = Option<(WalletOwner, CostSignature)>> + '_ {
    let count = usize::try_from(new.bind_count).unwrap_or(0);
    let fresh = count.saturating_sub(new.uri.len());
    std::iter::repeat_n(None, fresh).chain(new.uri.iter().map(|uri| {
        new.injections.get(uri).and_then(|name| {
            name_owner(name).map(|owner| {
                (owner, CostSignature {
                    value: Some(Value::Name(name.clone())),
                })
            })
        })
    }))
}

fn par_frames<'a>(par: &'a Par, scope: &Scope, work: &mut Vec<Frame<'a>>) {
    let mut frames = Vec::new();
    for term in &par.cost_signed_terms {
        let stack_body = term.body.as_ref().is_some_and(is_stack_body);
        if let Some(signature) = &term.signature {
            signature_frames(signature, stack_body, scope, &mut frames);
        }
        frames.extend(term.body.iter().map(Frame::Par));
    }
    for stack in &par.cost_stacks {
        frames.extend(stack.cells.iter().map(Frame::SignaturePars));
    }
    for send in &par.sends {
        frames.extend(send.chan.iter().chain(&send.data).map(Frame::Par));
    }
    for receive in &par.receives {
        for bind in &receive.binds {
            frames.extend(bind.cost_signature.iter().map(Frame::Name));
            frames.extend(bind.source.iter().map(Frame::Par));
        }
        let bound = usize::try_from(receive.bind_count).unwrap_or(0);
        frames.push(Frame::Bind(Binders::Fresh(bound), receive.body.as_ref()));
    }
    for new in &par.news {
        frames.push(Frame::Bind(Binders::New(new), new.p.as_ref()));
    }
    for matched in &par.matches {
        frames.extend(matched.target.iter().map(Frame::Par));
        for case in &matched.cases {
            let bound = usize::try_from(case.free_count).unwrap_or(0);
            frames.push(Frame::Bind(Binders::Fresh(bound), case.source.as_ref()));
        }
    }
    for bundle in &par.bundles {
        frames.extend(bundle.body.iter().map(Frame::Par));
    }
    for conditional in &par.conditionals {
        frames.extend(
            [
                &conditional.condition,
                &conditional.if_true,
                &conditional.if_false,
            ]
            .into_iter()
            .flatten()
            .map(Frame::Par),
        );
    }
    for connective in &par.connectives {
        connective_frames(connective, &mut frames);
    }
    for expr in &par.exprs {
        expr_frames(expr, &mut frames);
    }
    work.extend(frames.into_iter().rev());
}

fn connective_frames<'a>(connective: &'a Connective, frames: &mut Vec<Frame<'a>>) {
    match &connective.connective_instance {
        Some(ConnectiveInstance::ConnAndBody(body))
        | Some(ConnectiveInstance::ConnOrBody(body)) => {
            frames.extend(body.ps.iter().map(Frame::Par))
        }
        Some(ConnectiveInstance::ConnNotBody(p)) => frames.push(Frame::Par(p)),
        _ => {}
    }
}

fn expr_frames<'a>(expr: &'a Expr, frames: &mut Vec<Frame<'a>>) {
    match &expr.expr_instance {
        Some(ExprInstance::ENotBody(e)) => frames.extend(e.p.iter().map(Frame::Par)),
        Some(ExprInstance::ENegBody(e)) => frames.extend(e.p.iter().map(Frame::Par)),
        Some(ExprInstance::EMultBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::EDivBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::EModBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::EPlusBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::EMinusBody(e)) => {
            frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par))
        }
        Some(ExprInstance::ELtBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::ELteBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::EGtBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::EGteBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::EEqBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::ENeqBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::EAndBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::EOrBody(e)) => frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par)),
        Some(ExprInstance::EPercentPercentBody(e)) => {
            frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par))
        }
        Some(ExprInstance::EPlusPlusBody(e)) => {
            frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par))
        }
        Some(ExprInstance::EMinusMinusBody(e)) => {
            frames.extend(e.p1.iter().chain(&e.p2).map(Frame::Par))
        }
        Some(ExprInstance::EMatchesBody(e)) => {
            frames.extend(e.target.iter().chain(&e.pattern).map(Frame::Par))
        }
        Some(ExprInstance::EListBody(e)) => frames.extend(e.ps.iter().map(Frame::Par)),
        Some(ExprInstance::ETupleBody(e)) => frames.extend(e.ps.iter().map(Frame::Par)),
        Some(ExprInstance::ESetBody(e)) => frames.extend(e.ps.iter().map(Frame::Par)),
        Some(ExprInstance::EPathmapBody(e)) => frames.extend(e.ps.iter().map(Frame::Par)),
        Some(ExprInstance::EZipperBody(e)) => frames.extend(
            e.pathmap
                .iter()
                .flat_map(|pathmap| &pathmap.ps)
                .map(Frame::Par),
        ),
        Some(ExprInstance::EMapBody(e)) => frames.extend(
            e.kvs
                .iter()
                .flat_map(|kv| kv.key.iter().chain(&kv.value))
                .map(Frame::Par),
        ),
        Some(ExprInstance::EMethodBody(e)) => {
            frames.extend(e.target.iter().chain(&e.arguments).map(Frame::Par))
        }
        _ => {}
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4): one test
// for each row of `wallet_owners_of`.
#[cfg(test)]
mod wallet_owner_tests {
    use models::rhoapi::cost_signature::Value;
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{
        CostSignature, CostSignatureCompound, GDeployerId, GPrincipalId, GPrivate, GUnforgeable,
        Par,
    };

    use super::wallet_owners_of;
    use crate::rust::interpreter::accounting::rev_stack::process::process_owner;
    use crate::rust::interpreter::accounting::rev_stack::WalletOwner;
    use crate::rust::interpreter::rho_type::RhoNumber;

    fn key() -> Vec<u8> {
        hex::decode(
            "04fa70d7be5eb750e0915c0f6d19e7085d18bb1c22d030feb2a877ca2cd226d04438aa819359c56c720142fbc66e9da03a5ab960a3d8b75363a226b7c800f60420",
        )
        .expect("a valid hex public key")
    }

    fn signature(value: Value) -> CostSignature { CostSignature { value: Some(value) } }

    fn family_one_ground(public_key: &[u8]) -> Vec<u8> {
        let mut ground = Vec::with_capacity(6 + public_key.len());
        ground.extend_from_slice(&1u16.to_be_bytes());
        ground.extend_from_slice(
            &u32::try_from(public_key.len())
                .expect("a key length fits u32")
                .to_be_bytes(),
        );
        ground.extend_from_slice(public_key);
        ground
    }

    fn name(instance: UnfInstance) -> Par {
        Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(instance),
        }])
    }

    fn address() -> WalletOwner {
        WalletOwner::from_deployer_id(&key()).expect("a valid key owns an address")
    }

    #[test]
    fn a_family_one_ground_owns_the_address_of_its_key() {
        let raw = signature(Value::Ground(key()));
        let principal = signature(Value::Ground(family_one_ground(&key())));
        for seal in [raw, principal] {
            assert_eq!(wallet_owners_of(&seal), Ok((address(), vec![address()])));
        }
    }

    #[test]
    fn a_deployer_name_owns_the_address_of_its_key() {
        let deployer = signature(Value::Name(name(UnfInstance::GDeployerIdBody(
            GDeployerId { public_key: key() },
        ))));
        let principal = signature(Value::Name(name(UnfInstance::GPrincipalIdBody(
            GPrincipalId {
                key_family: 1,
                public_key: key(),
            },
        ))));
        for seal in [deployer, principal] {
            assert_eq!(wallet_owners_of(&seal), Ok((address(), vec![address()])));
        }
    }

    #[test]
    fn a_compound_holds_its_components_and_itself() {
        let unforgeable = WalletOwner::Unforgeable(vec![7; 32]);
        let seal = signature(Value::Compound(CostSignatureCompound {
            elements: vec![
                signature(Value::Name(name(UnfInstance::GPrivateBody(GPrivate {
                    id: vec![7; 32],
                })))),
                signature(Value::Ground(key())),
            ],
        }));
        let joint = WalletOwner::compound(vec![address(), unforgeable.clone()])
            .expect("two components make a compound");
        let WalletOwner::Compound(components) = joint.clone() else {
            panic!("two distinct components make a compound");
        };
        let mut signers = components;
        signers.push(joint.clone());
        assert_eq!(wallet_owners_of(&seal), Ok((joint, signers)));
    }

    #[test]
    fn an_unforgeable_name_owns_its_unforgeable_wallet() {
        let seal = signature(Value::Name(name(UnfInstance::GPrivateBody(GPrivate {
            id: vec![9; 32],
        }))));
        let owner = WalletOwner::Unforgeable(vec![9; 32]);
        assert_eq!(wallet_owners_of(&seal), Ok((owner.clone(), vec![owner])));
    }

    #[test]
    fn a_process_owns_its_process_wallet() {
        let process = RhoNumber::create_par(42);
        let owner = process_owner(&process);
        assert!(matches!(owner, WalletOwner::Process(_)));
        let seal = signature(Value::Quote(process));
        assert_eq!(wallet_owners_of(&seal), Ok((owner.clone(), vec![owner])));
    }

    #[test]
    fn a_unit_or_a_bound_level_names_no_wallet() {
        for seal in [
            signature(Value::Unit(true)),
            signature(Value::BoundLevel(0)),
            CostSignature { value: None },
        ] {
            assert!(wallet_owners_of(&seal).is_err(), "{seal:?}");
        }
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-140 item 6; step 6): the walk of the owners
// that a term names, on a deep term (K13) and on the static signatures of its resolved owners.
#[cfg(test)]
mod owner_walk_tests {
    use std::collections::BTreeMap;

    use models::rhoapi::cost_signature::Value;
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{CostSignature, CostSignedTerm, GPrivate, GUnforgeable, New, Par};
    use models::rust::rholang::dismantle::dismantle_term;

    use super::{named_owners, resolved_owners, resolved_signatures};
    use crate::rust::interpreter::accounting::rev_stack::process::process_owner;
    use crate::rust::interpreter::accounting::rev_stack::WalletOwner;

    const DEEP_NESTING: usize = 100_000;
    const SMALL_STACK_BYTES: usize = 256 * 1024;
    const OWNER_URI: &str = "rho:test:owner";

    fn private_id(level: usize) -> Vec<u8> { level.to_be_bytes().to_vec() }

    fn private_name(level: usize) -> Par {
        Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                id: private_id(level),
            })),
        }])
    }

    fn signed(signature: Value, body: Par) -> CostSignedTerm {
        CostSignedTerm {
            body: Some(body),
            signature: Some(CostSignature {
                value: Some(signature),
            }),
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
            // held_price: None,
            firing_limit: None,
        }
    }

    fn new_of(bind_count: i32, uri: Vec<String>, injections: BTreeMap<String, Par>, p: Par) -> New {
        New {
            bind_count,
            p: Some(p),
            uri,
            injections,
            locally_free: Vec::new(),
        }
    }

    /// `depth` nested `new` terms, built from the inside out. Level `i` binds its name to the
    /// injection of the private name `i`, and its body signs an empty term with that name
    /// (bound level 0) next to level `i + 1`.
    fn deep_injected_chain(depth: usize) -> Par {
        let mut par = Par::default();
        for level in (0..depth).rev() {
            let mut body = par;
            body.cost_signed_terms
                .push(signed(Value::BoundLevel(0), Par::default()));
            let mut outer = Par::default();
            outer.news.push(new_of(
                1,
                vec![OWNER_URI.to_string()],
                BTreeMap::from([(OWNER_URI.to_string(), private_name(level))]),
                body,
            ));
            par = outer;
        }
        par
    }

    #[test]
    fn the_owner_walk_resolves_one_hundred_thousand_nested_seals_on_a_small_stack() {
        let term = deep_injected_chain(DEEP_NESTING);
        let (owners, signatures) = std::thread::scope(|scope| {
            std::thread::Builder::new()
                .name("owner-walk-small-stack".to_string())
                .stack_size(SMALL_STACK_BYTES)
                .spawn_scoped(scope, || {
                    (resolved_owners(&term), resolved_signatures(&term))
                })
                .expect("spawn the small-stack thread")
                .join()
                .expect("the owner walk stays within a small stack")
        });
        assert_eq!(owners.len(), DEEP_NESTING);
        assert_eq!(signatures.len(), DEEP_NESTING);
        for (level, (owner, signature)) in owners.iter().zip(&signatures).enumerate() {
            assert_eq!(owner, &WalletOwner::Unforgeable(private_id(level)));
            assert_eq!(signature, &CostSignature {
                value: Some(Value::Name(private_name(level))),
            });
        }
        dismantle_term(term);
    }

    #[test]
    fn a_resolved_owner_keeps_the_signature_that_names_it() {
        let body = Par {
            cost_signed_terms: vec![
                signed(Value::BoundLevel(0), Par::default()),
                signed(Value::Name(private_name(7)), Par::default()),
                signed(Value::Quote(Par::default()), Par::default()),
            ],
            ..Par::default()
        };
        let term = Par {
            news: vec![new_of(1, Vec::new(), BTreeMap::new(), body)],
            ..Par::default()
        };
        assert_eq!(named_owners(&term).len(), 3);
        assert_eq!(resolved_owners(&term), vec![
            WalletOwner::Unforgeable(private_id(7)),
            process_owner(&Par::default()),
        ]);
        assert_eq!(resolved_signatures(&term), vec![
            CostSignature {
                value: Some(Value::Name(private_name(7))),
            },
            CostSignature {
                value: Some(Value::Quote(Par::default())),
            },
        ]);
    }
}
