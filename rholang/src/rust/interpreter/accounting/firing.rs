// Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 to 9; step 6): the declared
// per-firing limit (F:365-369, F:375, F:383, F:385; model M7 FiringLimit).

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 3).
use std::sync::PoisonError;
use std::sync::{Arc, Mutex};

// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
use crossbeam_queue::SegQueue;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
use crypto::rust::hash::blake2b256::Blake2b256;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::connective::ConnectiveInstance;
use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{
    CostRegion, CostSignature, CostSignedTerm, Expr, If, ListParWithRandom, Match, MatchCase, New,
    Par, Receive, ReceiveBind, Send, TaggedContinuation,
};
use models::rust::rholang::dismantle::dismantle_term;
use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use models::rust::rholang::sorter::sortable::Sortable;
use shared::rust::u256::U256;

// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no term is held, so no own seal
// reads a held price. It was:
// use super::authority::{canonical_cost_signature, is_unit_cost_signature, stored_price};
use super::authority::{canonical_cost_signature, is_unit_cost_signature};
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10).
use super::native_runtime::NativeFiringUsage;
use super::owner_funding::{comm_transferee, seal_signer, OwnerFundingBinding, OwnerPurseSet};
use super::rev_stack::kind::is_stack_body;
use super::rev_stack::region::resolved_signatures;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-8).
use super::NativeObservationLink;
use super::RuntimeBudget;
use crate::rust::interpreter::compiler::normalizer::cost_accounting::recognize::solely_signed;
use crate::rust::interpreter::errors::InterpreterError;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 3).
use crate::rust::interpreter::execution_space::EvaluationProgress;

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 6; step 6): the lower of two
/// firing limits. A missing limit bounds nothing.
pub fn lowest_firing_limit(left: Option<u64>, right: Option<u64>) -> Option<u64> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (Some(limit), None) | (None, Some(limit)) => Some(limit),
        (None, None) => None,
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 6; step 6): the firing limit of a
/// seal (F:366): the lowest limit of its non-Unit regions. A seal of one region has the limit
/// of that region. A seal that joins the regions of several seals is bounded by each of them.
pub fn seal_firing_limit<'a>(regions: impl IntoIterator<Item = &'a CostRegion>) -> Option<u64> {
    regions
        .into_iter()
        .filter(|region| {
            region
                .signature
                .as_ref()
                .is_some_and(|signature| !is_unit_cost_signature(signature))
        })
        .map(|region| region.firing_limit)
        .fold(None, lowest_firing_limit)
}

enum Slot<'a> {
    Par(&'a mut Par),
    Signature(&'a mut CostSignature),
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 3; step 6): a seal that declares no
/// limit takes the signed phloLimit of the deployment that wrote it (F:365, M7
/// `LimitFromWriterOnly`). The walk sets `writer_limit` on every `CostSignedTerm` of `term`
/// whose `firing_limit` is `None`, in every position, so that one text names one term within
/// a deployment. The limit is part of the sort score, so a filled term is sorted again, and
/// the unsorted term is dropped without recursion.
pub fn fill_firing_limits(term: &mut Par, writer_limit: u64) {
    if fill_unsorted(term, writer_limit) {
        let sorted = ParSortMatcher::sort_match(term).term;
        dismantle_term(std::mem::replace(term, sorted));
    }
}

fn fill_unsorted(term: &mut Par, writer_limit: u64) -> bool {
    let mut filled = false;
    let mut work = vec![Slot::Par(term)];
    while let Some(slot) = work.pop() {
        match slot {
            Slot::Signature(signature) => match signature.value.as_mut() {
                Some(CostSignatureValue::Quote(par)) | Some(CostSignatureValue::Name(par)) => {
                    work.push(Slot::Par(par))
                }
                Some(CostSignatureValue::Compound(compound)) => {
                    work.extend(compound.elements.iter_mut().map(Slot::Signature))
                }
                Some(CostSignatureValue::Ground(_))
                | Some(CostSignatureValue::BoundLevel(_))
                | Some(CostSignatureValue::Unit(_))
                | None => {}
            },
            Slot::Par(par) => {
                let Par {
                    sends,
                    receives,
                    news,
                    exprs,
                    matches,
                    bundles,
                    connectives,
                    conditionals,
                    cost_signed_terms,
                    cost_stacks,
                    ..
                } = par;
                for signed in cost_signed_terms.iter_mut() {
                    if signed.firing_limit.is_none() {
                        signed.firing_limit = Some(writer_limit);
                        filled = true;
                    }
                    let CostSignedTerm {
                        body, signature, ..
                    } = signed;
                    work.extend(signature.as_mut().map(Slot::Signature));
                    work.extend(body.as_mut().map(Slot::Par));
                }
                for stack in cost_stacks.iter_mut() {
                    work.extend(stack.cells.iter_mut().map(Slot::Signature));
                }
                for send in sends.iter_mut() {
                    let Send { chan, data, .. } = send;
                    work.extend(chan.as_mut().map(Slot::Par));
                    work.extend(data.iter_mut().map(Slot::Par));
                }
                for receive in receives.iter_mut() {
                    let Receive {
                        binds,
                        body,
                        condition,
                        ..
                    } = receive;
                    for bind in binds.iter_mut() {
                        let ReceiveBind {
                            patterns,
                            source,
                            cost_signature,
                            ..
                        } = bind;
                        work.extend(patterns.iter_mut().map(Slot::Par));
                        work.extend(source.as_mut().map(Slot::Par));
                        work.extend(cost_signature.as_mut().map(Slot::Signature));
                    }
                    work.extend(body.as_mut().map(Slot::Par));
                    work.extend(condition.as_mut().map(Slot::Par));
                }
                for new in news.iter_mut() {
                    let New { p, injections, .. } = new;
                    work.extend(p.as_mut().map(Slot::Par));
                    work.extend(injections.values_mut().map(Slot::Par));
                }
                for matched in matches.iter_mut() {
                    let Match { target, cases, .. } = matched;
                    work.extend(target.as_mut().map(Slot::Par));
                    for case in cases.iter_mut() {
                        let MatchCase {
                            pattern,
                            source,
                            guard,
                            ..
                        } = case;
                        work.extend(pattern.as_mut().map(Slot::Par));
                        work.extend(source.as_mut().map(Slot::Par));
                        work.extend(guard.as_mut().map(Slot::Par));
                    }
                }
                for bundle in bundles.iter_mut() {
                    work.extend(bundle.body.as_mut().map(Slot::Par));
                }
                for conditional in conditionals.iter_mut() {
                    let If {
                        condition,
                        if_true,
                        if_false,
                        ..
                    } = conditional;
                    work.extend(condition.as_mut().map(Slot::Par));
                    work.extend(if_true.as_mut().map(Slot::Par));
                    work.extend(if_false.as_mut().map(Slot::Par));
                }
                for connective in connectives.iter_mut() {
                    match connective.connective_instance.as_mut() {
                        Some(ConnectiveInstance::ConnAndBody(body))
                        | Some(ConnectiveInstance::ConnOrBody(body)) => {
                            work.extend(body.ps.iter_mut().map(Slot::Par))
                        }
                        Some(ConnectiveInstance::ConnNotBody(par)) => work.push(Slot::Par(par)),
                        Some(_) | None => {}
                    }
                }
                for expr in exprs.iter_mut() {
                    expr_slots(expr, &mut work);
                }
            }
        }
    }
    filled
}

fn operand_pair<'a>(
    left: &'a mut Option<Par>,
    right: &'a mut Option<Par>,
    work: &mut Vec<Slot<'a>>,
) {
    work.extend(left.as_mut().map(Slot::Par));
    work.extend(right.as_mut().map(Slot::Par));
}

fn expr_slots<'a>(expr: &'a mut Expr, work: &mut Vec<Slot<'a>>) {
    let Some(instance) = expr.expr_instance.as_mut() else {
        return;
    };
    match instance {
        ExprInstance::GBool(_)
        | ExprInstance::GInt(_)
        | ExprInstance::GString(_)
        | ExprInstance::GUri(_)
        | ExprInstance::GByteArray(_)
        | ExprInstance::GDouble(_)
        | ExprInstance::GBigInt(_)
        | ExprInstance::GBigRat(_)
        | ExprInstance::GFixedPoint(_)
        | ExprInstance::GUint64(_)
        | ExprInstance::GFloat32(_)
        | ExprInstance::GInt32(_)
        | ExprInstance::GUint32(_)
        | ExprInstance::GUint16(_)
        | ExprInstance::GUint8(_)
        | ExprInstance::EVarBody(_) => {}
        ExprInstance::ENotBody(body) => work.extend(body.p.as_mut().map(Slot::Par)),
        ExprInstance::ENegBody(body) => work.extend(body.p.as_mut().map(Slot::Par)),
        ExprInstance::EMultBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EDivBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EModBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EPlusBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EMinusBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::ELtBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::ELteBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EGtBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EGteBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EEqBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::ENeqBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EAndBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EOrBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EPercentPercentBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EPlusPlusBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EMinusMinusBody(body) => operand_pair(&mut body.p1, &mut body.p2, work),
        ExprInstance::EMatchesBody(body) => operand_pair(&mut body.target, &mut body.pattern, work),
        ExprInstance::EListBody(list) => work.extend(list.ps.iter_mut().map(Slot::Par)),
        ExprInstance::ETupleBody(tuple) => work.extend(tuple.ps.iter_mut().map(Slot::Par)),
        ExprInstance::ESetBody(set) => work.extend(set.ps.iter_mut().map(Slot::Par)),
        ExprInstance::EMapBody(map) => {
            for entry in map.kvs.iter_mut() {
                operand_pair(&mut entry.key, &mut entry.value, work);
            }
        }
        ExprInstance::EMethodBody(method) => {
            work.extend(method.target.as_mut().map(Slot::Par));
            work.extend(method.arguments.iter_mut().map(Slot::Par));
        }
        ExprInstance::EPathmapBody(pathmap) => work.extend(pathmap.ps.iter_mut().map(Slot::Par)),
        ExprInstance::EZipperBody(zipper) => {
            if let Some(pathmap) = zipper.pathmap.as_mut() {
                work.extend(pathmap.ps.iter_mut().map(Slot::Par));
            }
        }
        ExprInstance::ELambdaBody(lambda) => work.extend(lambda.body.as_mut().map(Slot::Par)),
        ExprInstance::EAppBody(app) => {
            work.extend(app.fun.as_mut().map(Slot::Par));
            work.extend(app.args.iter_mut().map(Slot::Par));
        }
        ExprInstance::EPiBody(pi) => {
            work.extend(pi.param_types.iter_mut().map(Slot::Par));
            work.extend(pi.codomain.as_mut().map(Slot::Par));
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 6; step 6): one holder of a firing:
/// a gated purse set and the highest price that the plan records for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FiringHolder {
    pub custody: [u8; 32],
    pub signature: CostSignature,
    pub purses: OwnerPurseSet,
    pub price: U256,
}

impl FiringHolder {
    /// The hold of the holder, `bound * price`, or `None` above TOKEN_MAX.
    pub fn hold(&self, bound: u64) -> Option<U256> { self.price.mul_u64(bound) }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 6; step 6): the plan of a firing,
/// a pure function of the stored continuation and the run's binding. `bound` is the limit of
/// the innermost seal (F:366, M7 `InnermostBound`), `payer` the custody key of the purse set
/// that pays an exhausted bound, and `holders` the holders in ascending custody order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FiringPlan {
    pub bound: u64,
    pub payer: [u8; 32],
    pub holders: Arc<[FiringHolder]>,
}

impl FiringPlan {
    /// The holder with custody key `custody`.
    pub fn holder(&self, custody: &[u8; 32]) -> Option<&FiringHolder> {
        self.holders
            .binary_search_by(|holder| holder.custody.cmp(custody))
            .ok()
            .map(|index| &self.holders[index])
    }

    /// The hold of the purse `custody`: the sum of the holds of the holders whose purse sets
    /// contain it (a compound's vault and each of its atoms hold the compound's hold), or
    /// `None` when no holder contains it. A sum above the U256 range saturates.
    pub fn purse_hold(&self, custody: &[u8; 32]) -> Option<U256> {
        self.holders
            .iter()
            .filter(|holder| purse_set_contains(&holder.purses, custody))
            .map(|holder| holder.hold(self.bound).unwrap_or(U256::MAX))
            .fold(None, |total: Option<U256>, hold| {
                Some(match total {
                    Some(total) => total.checked_add(hold).unwrap_or(U256::MAX),
                    None => hold,
                })
            })
    }
}

fn purse_set_contains(purses: &OwnerPurseSet, custody: &[u8; 32]) -> bool {
    match purses {
        OwnerPurseSet::Single(purse) => purse.custody == *custody,
        OwnerPurseSet::Compound { vault, atoms } => {
            vault.custody == *custody || atoms.iter().any(|atom| atom.custody == *custody)
        }
    }
}

/// The custody key of a purse set: its purse, or the vault of a compound.
pub fn purse_set_key(purses: &OwnerPurseSet) -> [u8; 32] {
    match purses {
        OwnerPurseSet::Single(purse) => purse.custody,
        OwnerPurseSet::Compound { vault, .. } => vault.custody,
    }
}

fn purse_set_signature(purses: &OwnerPurseSet) -> &CostSignature {
    match purses {
        OwnerPurseSet::Single(purse) => &purse.signature,
        OwnerPurseSet::Compound { vault, .. } => &vault.signature,
    }
}

fn malformed(error: impl std::fmt::Display) -> InterpreterError {
    InterpreterError::ReduceError(format!(
        "cost-accounting: a stored seal is malformed: {error}"
    ))
}

fn add_holder(
    holders: &mut BTreeMap<[u8; 32], FiringHolder>,
    signature: CostSignature,
    purses: OwnerPurseSet,
    price: U256,
) {
    let custody = purse_set_key(&purses);
    match holders.get_mut(&custody) {
        Some(holder) => holder.price = holder.price.max(price),
        None => {
            holders.insert(custody, FiringHolder {
                custody,
                signature,
                purses,
                price,
            });
        }
    }
}

struct OwnSeal {
    purses: OwnerPurseSet,
    firing_limit: Option<u64>,
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no term is held, so an own
    // seal has no held price. It was:
    // price: Option<U256>,
}

/// The own seal of a fired body: the body is solely one signed term that is not a stack body,
/// and its signature resolves to a gated purse set (the A5 transferee).
///
/// Added by the ca-canary merge of 2026-12-01 (R-18; arbitration of 2026-11-30, section 1,
/// R18-a): this test excludes every stack body, and A5 (`comm_transferee`) excludes only a stack
/// whose signature names a kind, because the two ask different questions. The own seal gives
/// the limit of the firing and pays its exhausted bound (F:366). A stack declares no limit
/// (FX-21) and runs no process, only its native payment or mint, so the firing keeps the limit
/// and the payer of the continuation's seal. A5 asks whether the body runs for its signer. A REV
/// stack opens its seal's region, so that seal keeps A5. A kind stack opens no region (F:502,
/// D42), so it has no transferee.
fn own_seal(
    binding: &OwnerFundingBinding,
    budget: &RuntimeBudget,
    continuation: &TaggedContinuation,
    body: Option<&Par>,
    data: &[&ListParWithRandom],
) -> Result<Option<OwnSeal>, InterpreterError> {
    let Some(term) = body.and_then(solely_signed) else {
        return Ok(None);
    };
    if term.body.as_ref().is_some_and(is_stack_body) {
        return Ok(None);
    }
    let Some(Some(purses)) = comm_transferee(binding, budget, continuation, data)? else {
        return Ok(None);
    };
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no term is held. It was:
    // let price = term
    //     .held_price
    //     .as_deref()
    //     .map(stored_price)
    //     .transpose()
    //     .map_err(malformed)?;
    // Ok(Some(OwnSeal {
    //     purses,
    //     firing_limit: term.firing_limit,
    //     price,
    // }))
    Ok(Some(OwnSeal {
        purses,
        firing_limit: term.firing_limit,
    }))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 6; step 6): the plan of the firing
/// that a COMM with `continuation` and `data` starts, or `None` when the continuation opens no
/// firing. A firing exists only when the continuation's seal is gated: its signer is not a
/// client and resolves to a purse set (item 5). A gated seal without a limit is code that no
/// deployment filled, a trusted install, and opens no firing.
pub(crate) fn firing_plan(
    binding: &OwnerFundingBinding,
    budget: &RuntimeBudget,
    continuation: &TaggedContinuation,
    data: &[&ListParWithRandom],
) -> Result<Option<FiringPlan>, InterpreterError> {
    let Some(TaggedCont::ParBody(body)) = continuation.tagged_cont.as_ref() else {
        return Ok(None);
    };
    let Some(seal) = continuation.cost_authority.as_ref() else {
        return Ok(None);
    };
    let Some(owner) = seal_signer(seal)? else {
        return Ok(None);
    };
    if binding
        .is_client_signature(&owner.signature)
        .map_err(malformed)?
    {
        return Ok(None);
    }
    let Some(owner_purses) = binding.locate(&owner.signature) else {
        return Ok(None);
    };
    let own = own_seal(binding, budget, continuation, body.body.as_ref(), data)?;
    let bound = match own.as_ref() {
        Some(own) => own.firing_limit,
        None => owner.firing_limit,
    };
    let Some(bound) = bound else {
        return Ok(None);
    };
    let mut holders = BTreeMap::new();
    let mut payer = purse_set_key(&owner_purses);
    add_holder(
        &mut holders,
        owner.signature.clone(),
        owner_purses,
        owner.price,
    );
    if let Some(own) = own {
        payer = purse_set_key(&own.purses);
        let signature = purse_set_signature(&own.purses).clone();
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the own seal holds at the
        // owner's price. It was:
        // add_holder(
        //     &mut holders,
        //     signature,
        //     own.purses,
        //     own.price.unwrap_or(owner.price),
        // );
        add_holder(&mut holders, signature, own.purses, owner.price);
    }
    if let Some(stored) = body.body.as_ref() {
        for signature in resolved_signatures(stored) {
            let Ok(signature) = canonical_cost_signature(&signature) else {
                continue;
            };
            if is_unit_cost_signature(&signature)
                || binding.is_client_signature(&signature).unwrap_or(true)
            {
                continue;
            }
            if let Some(purses) = binding.locate(&signature) {
                add_holder(&mut holders, signature, purses, owner.price);
            }
        }
    }
    Ok(Some(FiringPlan {
        bound,
        payer,
        holders: holders.into_values().collect(),
    }))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 7; step 6): no hold of a plan fits
/// the share of its purse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FiringShortfall;

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 7; step 6): the holds of one run
/// (F:368, M7 `BoundHeldAgainstOwner`). A granted COMM that starts a firing holds the firing's
/// bound at each holder's price, all or nothing, and only when every hold fits the holder's
/// share. Holds only grow, and they last until the run ends: the end of a firing releases
/// nothing. Whether a set of plans fits therefore does not depend on their order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FiringHolds {
    held: BTreeMap<[u8; 32], U256>,
}

impl FiringHolds {
    /// The total that the run holds of the purse set with custody key `custody`.
    pub fn held(&self, custody: &[u8; 32]) -> U256 {
        self.held.get(custody).copied().unwrap_or(U256::ZERO)
    }

    /// Holds `plan` when, for every holder `w`, `held(w) + bound * price_w <= share(w)`.
    /// Otherwise nothing changes.
    pub fn admit(
        &mut self,
        plan: &FiringPlan,
        share: &dyn Fn(&[u8; 32]) -> U256,
    ) -> Result<(), FiringShortfall> {
        let mut totals = Vec::with_capacity(plan.holders.len());
        for holder in plan.holders.iter() {
            let total = holder
                .hold(plan.bound)
                .and_then(|hold| self.held(&holder.custody).checked_add(hold))
                .ok_or(FiringShortfall)?;
            if total > share(&holder.custody) {
                return Err(FiringShortfall);
            }
            totals.push((holder.custody, total));
        }
        self.held.extend(totals);
        Ok(())
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6): a draw of a charge
/// inside a firing, pending until the firing finishes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingDraw {
    pub custody: [u8; 32],
    pub amount: U256,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6): an operation that a
/// firing defers until it finishes within its bound.
pub type Deferred = Box<
    dyn FnOnce() -> Pin<Box<dyn Future<Output = Result<(), InterpreterError>> + std::marker::Send>>
        + std::marker::Send,
>;

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6): the end of a firing.
pub enum Finished {
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 item 4; open
    // question 16): the deferred operations run in parallel. It was:
    // /// The firing stayed within its bound: its pending draws move to the run's owner ledger,
    // /// and its deferred operations run in deferral order.
    /// The firing stayed within its bound: its pending draws move to the run's owner ledger,
    /// and its deferred operations are spawned in parallel; their errors are drained.
    Within {
        used: u64,
        draws: Vec<PendingDraw>,
        deferred: Vec<Deferred>,
    },
    /// The firing passed its bound: its draws and operations are dropped, and the payer is
    /// debited the bound at its price (F:375, F:383).
    Exhausted {
        payer: [u8; 32],
        bound: u64,
        comm_used: u64,
    },
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1): a charge
/// passed the firing's bound or a holder's hold, a purse that holds nothing paid it, or the
/// firing was already exhausted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FiringExhausted;

impl From<FiringExhausted> for InterpreterError {
    fn from(_: FiringExhausted) -> Self { InterpreterError::FiringExhausted }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1): the state
// of a firing is shared with the fold through `firing_step`. It was:
// #[derive(Default)]
// struct FiringState {
#[derive(Default)]
pub(crate) struct FiringState {
    used: u64,
    comm_used: u64,
    rev: BTreeMap<[u8; 32], U256>,
    pending: Vec<PendingDraw>,
    deferred: Vec<Deferred>,
    exhausted: bool,
}

impl FiringState {
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1): the
    // shared step returns its own error. It was:
    // fn exhaust(&mut self) -> InterpreterError {
    //     self.exhausted = true;
    //     self.pending.clear();
    //     self.deferred.clear();
    //     InterpreterError::FiringExhausted
    // }
    fn exhaust(&mut self) -> FiringExhausted {
        self.exhausted = true;
        self.pending.clear();
        self.deferred.clear();
        FiringExhausted
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-4): one
/// step of a firing, shared by `FiringScope::charge` and the fold, for a granted charge that
/// owner purses pay: `purses` are the custody keys that pay it, `usage` its phlo usage,
/// `comm_usage` the COMM part of `usage` and `draws` its draws. Exhaustion is sticky. A purse
/// that is no holder exhausts the firing, and so does a usage above the bound or a draw above a
/// holder's hold; exhaustion drops the pending draws and the deferred operations.
pub(crate) fn firing_step(
    state: &mut FiringState,
    plan: &FiringPlan,
    purses: &[[u8; 32]],
    usage: u64,
    comm_usage: u64,
    draws: Vec<PendingDraw>,
) -> Result<(), FiringExhausted> {
    if state.exhausted {
        return Err(FiringExhausted);
    }
    if purses
        .iter()
        .chain(draws.iter().map(|draw| &draw.custody))
        .any(|custody| plan.purse_hold(custody).is_none())
    {
        return Err(state.exhaust());
    }
    state.used = state.used.saturating_add(usage);
    state.comm_used = state.comm_used.saturating_add(comm_usage);
    let mut over_hold = false;
    for draw in &draws {
        let total = state
            .rev
            .get(&draw.custody)
            .copied()
            .unwrap_or(U256::ZERO)
            .checked_add(draw.amount)
            .unwrap_or(U256::MAX);
        let hold = plan.purse_hold(&draw.custody).unwrap_or(U256::MAX);
        over_hold |= total > hold;
        state.rev.insert(draw.custody, total);
    }
    if state.used > plan.bound || over_hold {
        return Err(state.exhaust());
    }
    state.pending.extend(draws);
    Ok(())
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request B2-1 of
/// S5-R; recording-format revision 2, Point 1 (b)): exhausts the firing of the fold's `state` for a
/// charge in the firing that the holds cannot cover. Its allocation failed, so it has no draws for
/// `firing_step`. Exhaustion is sticky and drops the pending draws and the deferred operations.
// Changed by the ca-canary merge of 2026-11-28 (B2; request B2-1 of S5-R): the fold
// (native_phlo_rules/execution/budget_trace.rs `OwnerFolding::scoped`) calls it, so it needs no
// dead-code allowance. The last sentence of the doc comment and the allowance were:
// /// Until S5-R's fold calls it, only the tests do.
// #[allow(dead_code)]
pub(crate) fn firing_exhaust(state: &mut FiringState) { state.exhaust(); }

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6): the scope of one firing
/// (F:369, M7 `FailedFiringPaysBound`). Each granted charge that owner purses pay inside the
/// scope counts toward the firing: a purse that is no holder exhausts it, and so does a usage
/// above the bound or a draw above a holder's hold. A charge of the client meter, or an
/// unmetered one, never reaches the scope.
// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-8): the
// scope carries the index of the COMM attempt that opened it, if any. It was:
// pub struct FiringScope {
//     plan: FiringPlan,
//     state: Mutex<FiringState>,
// }
pub struct FiringScope {
    plan: FiringPlan,
    id: Option<usize>,
    state: Mutex<FiringState>,
    // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 3): the
    // tasks that run in the scope, so that the firing finishes after the last of them.
    tasks: Mutex<ScopeTasks>,
    ended: tokio::sync::Notify,
    // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10):
    // the collection of a firing of the close.
    close: Option<CloseFiring>,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10; rev1
/// Point 6; design :2053-2057): the domain of the id of a firing of the close.
const CLOSE_FIRING_DOMAIN: &[u8] = b"f1r3node:firing:v1";

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10; rev1
/// Point 6; design :2053-2057): the id of the firing that a COMM of the close starts,
/// Blake2b256("f1r3node:firing:v1" ‖ `merged_rand`), where `merged_rand` is the random state of
/// the fired `body` merged with the random states of `data`, as dispatch merges them for the
/// body. Ids need not be unique, so block tag 22 is a sorted multiset.
pub fn close_firing_id(
    body: &models::rhoapi::ParWithRandom,
    data: &[ListParWithRandom],
) -> Result<[u8; 32], InterpreterError> {
    let [_, ..] = data else {
        return Err(InterpreterError::BugFoundError(
            "a COMM fires a body with no data".to_string(),
        ));
    };
    let mut randoms = Vec::with_capacity(1 + data.len());
    randoms.push(Blake2b512Random::from_bytes(&body.random_state));
    randoms.extend(
        data.iter()
            .map(|datum| Blake2b512Random::from_bytes(&datum.random_state)),
    );
    let merged_rand = Blake2b512Random::merge(randoms).to_bytes();
    Blake2b256::hash_parts([CLOSE_FIRING_DOMAIN, merged_rand.as_slice()])
        .try_into()
        .map_err(|_| InterpreterError::BugFoundError("a Blake2b256 hash has 32 bytes".to_string()))
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10; rev1
/// Point 6): a firing of the close, which its scope collects when it finishes: the usage of the
/// firing before any charge, and the run's collection of the finished firings of the close.
pub(crate) struct CloseFiring {
    usage: NativeFiringUsage,
    finished: Arc<SegQueue<NativeFiringUsage>>,
}

impl CloseFiring {
    /// The firing of `plan` with the id `firing_id`, collected into `finished`.
    pub(crate) fn started(
        firing_id: [u8; 32],
        plan: &FiringPlan,
        finished: Arc<SegQueue<NativeFiringUsage>>,
    ) -> Result<Self, InterpreterError> {
        let usage = NativeFiringUsage::started(firing_id, plan).map_err(|_| {
            InterpreterError::BugFoundError("the payer of a firing plan is no holder".to_string())
        })?;
        Ok(CloseFiring { usage, finished })
    }

    /// Collects the firing with its verdict: `charged` is the summed usage `used` within the
    /// bound, and the bound when the firing is exhausted.
    fn finish(&self, used: u64, exhausted: bool) {
        let mut usage = self.usage.clone();
        match exhausted {
            true => {
                usage.charged = usage.bound;
                usage.exhausted = true;
            }
            false => usage.charged = used,
        }
        self.finished.push(usage);
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10; rev1
/// Point 6): the collection of the firing of `plan` that the COMM of `body` with `data` starts,
/// when the running native execution is the owner-only mode of the close, and `None` in every
/// other execution.
pub(crate) fn close_firing(
    budget: &RuntimeBudget,
    plan: &FiringPlan,
    body: &models::rhoapi::ParWithRandom,
    data: &[ListParWithRandom],
) -> Result<Option<CloseFiring>, InterpreterError> {
    match budget.close_firing_collection() {
        Some(finished) => {
            CloseFiring::started(close_firing_id(body, data)?, plan, finished).map(Some)
        }
        None => Ok(None),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 3): the tasks
/// that run in a firing scope, and the progress of the evaluation of the task that waits for
/// them while it does not count in it.
#[derive(Default)]
struct ScopeTasks {
    live: usize,
    waiter: Option<Arc<dyn EvaluationProgress>>,
}

impl FiringScope {
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-8):
    // a scope made with `new` has no id, as a firing of the close has no recorded COMM attempt.
    // It was:
    // pub fn new(plan: FiringPlan) -> Self {
    //     FiringScope {
    //         plan,
    //         state: Mutex::new(FiringState::default()),
    //     }
    // }
    pub fn new(plan: FiringPlan) -> Self {
        FiringScope {
            plan,
            id: None,
            state: Mutex::new(FiringState::default()),
            tasks: Mutex::new(ScopeTasks::default()),
            ended: tokio::sync::Notify::new(),
            // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request
            // R-10).
            close: None,
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-8):
    /// the scope of the firing that the granted COMM attempt `attempt` opens.
    pub fn opened_by(plan: FiringPlan, attempt: usize) -> Self {
        FiringScope {
            plan,
            id: Some(attempt),
            state: Mutex::new(FiringState::default()),
            tasks: Mutex::new(ScopeTasks::default()),
            ended: tokio::sync::Notify::new(),
            // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request
            // R-10).
            close: None,
        }
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10):
    /// the scope collects its firing into `close` when it finishes, if the firing is a firing of
    /// the close.
    pub(crate) fn collected_by(self, close: Option<CloseFiring>) -> Self {
        FiringScope { close, ..self }
    }

    pub fn plan(&self) -> &FiringPlan { &self.plan }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-8):
    /// the index of the COMM attempt that opened the firing, the scope flag of every attempt in
    /// the scope. `None` for a firing with no recorded COMM attempt (the close), which records
    /// no flag.
    pub fn id(&self) -> Option<usize> { self.id }

    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 1 and 2;
    // R3-4): the step is `firing_step`, which the fold shares. It was:
    // /// Counts a granted owner charge: `purses` are the custody keys that pay it, `usage` its
    // /// phlo usage, `comm_usage` the COMM part of `usage` and `draws` its draws.
    // pub fn charge(
    //     &self,
    //     purses: &[[u8; 32]],
    //     usage: u64,
    //     comm_usage: u64,
    //     draws: Vec<PendingDraw>,
    // ) -> Result<(), InterpreterError> {
    //     let mut state = self.state.lock().expect("the firing state");
    //     if state.exhausted {
    //         return Err(InterpreterError::FiringExhausted);
    //     }
    //     if purses
    //         .iter()
    //         .chain(draws.iter().map(|draw| &draw.custody))
    //         .any(|custody| self.plan.purse_hold(custody).is_none())
    //     {
    //         return Err(state.exhaust());
    //     }
    //     state.used = state.used.saturating_add(usage);
    //     state.comm_used = state.comm_used.saturating_add(comm_usage);
    //     let mut over_hold = false;
    //     for draw in &draws {
    //         let total = state
    //             .rev
    //             .get(&draw.custody)
    //             .copied()
    //             .unwrap_or(U256::ZERO)
    //             .checked_add(draw.amount)
    //             .unwrap_or(U256::MAX);
    //         let hold = self.plan.purse_hold(&draw.custody).unwrap_or(U256::MAX);
    //         over_hold |= total > hold;
    //         state.rev.insert(draw.custody, total);
    //     }
    //     if state.used > self.plan.bound || over_hold {
    //         return Err(state.exhaust());
    //     }
    //     state.pending.extend(draws);
    //     Ok(())
    // }
    /// Counts a granted charge that owner purses pay (R3-4): `purses` are the custody keys that
    /// pay it, `usage` its phlo usage, `comm_usage` the COMM part of `usage` and `draws` its
    /// draws. A charge that no owner purse pays (a charge of the client meter, or an unmetered
    /// one) never reaches the scope, so such a call is an invariant violation and changes
    /// nothing.
    pub fn owner_charge(
        &self,
        purses: &[[u8; 32]],
        usage: u64,
        comm_usage: u64,
        draws: Vec<PendingDraw>,
    ) -> Result<(), InterpreterError> {
        if purses.is_empty() {
            return Err(InterpreterError::BugFoundError(
                "a charge that no owner purse pays reached a firing scope".to_string(),
            ));
        }
        let mut state = self.state.lock().expect("the firing state");
        firing_step(&mut state, &self.plan, purses, usage, comm_usage, draws)
            .map_err(InterpreterError::from)
    }

    /// Defers `operation` until the firing finishes. An exhausted firing drops it.
    pub fn defer(&self, operation: Deferred) {
        let mut state = self.state.lock().expect("the firing state");
        if !state.exhausted {
            state.deferred.push(operation);
        }
    }

    pub fn is_exhausted(&self) -> bool { self.state.lock().expect("the firing state").exhausted }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request B2-1 of
    /// S5-R; recording-format revision 2, Point 1 (a)): exhausts the firing for a charge in the
    /// scope that the holds cannot cover. Its allocation failed, so it has no draws for `charge`.
    /// Exhaustion is sticky and drops the pending draws and the deferred operations.
    // Changed by the ca-canary merge of 2026-11-28 (B2; request B2-1 of S5-R): play's recorder
    // (native_runtime/recording.rs `try_record_charge`) and native replay (trace/replay.rs
    // `observe`) call it, so it needs no dead-code allowance. The last sentence of the doc
    // comment and the allowance were:
    // /// Until S5-R's recorder calls it, only the tests do.
    // #[allow(dead_code)]
    pub(crate) fn exhaust(&self) { self.state.lock().expect("the firing state").exhaust(); }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 3): waits
    /// until no task runs in the scope. Every task that runs in the scope is counted before the
    /// task that starts it stops counting, so the count reaches zero only after the last task
    /// that inherited the scope has ended. While it waits, the waiting task does not count in
    /// `progress`, the progress of its evaluation, so that a replay whose live tasks all wait on
    /// recorded operations is declared stalled. The task that ends last counts the waiter again
    /// before it stops counting itself, so no finish between the two declares a false stall.
    pub async fn tasks_ended(&self, progress: Option<Arc<dyn EvaluationProgress>>) {
        {
            let mut tasks = self.tasks.lock().expect("the firing tasks");
            if tasks.live == 0 {
                return;
            }
            if let Some(progress) = progress {
                progress.finish();
                tasks.waiter = Some(progress);
            }
        }
        let _recount = Recount(self);
        loop {
            let ended = self.ended.notified();
            tokio::pin!(ended);
            ended.as_mut().enable();
            if self.tasks.lock().expect("the firing tasks").live == 0 {
                return;
            }
            ended.await;
        }
    }

    /// Ends the firing.
    pub fn finish(&self) -> Finished {
        let mut state = self.state.lock().expect("the firing state");
        // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10;
        // rev1 Point 6): a firing of the close is collected with its verdict.
        if let Some(close) = self.close.as_ref() {
            close.finish(state.used, state.exhausted);
        }
        match state.exhausted {
            true => Finished::Exhausted {
                payer: self.plan.payer,
                bound: self.plan.bound,
                comm_used: state.comm_used,
            },
            false => Finished::Within {
                used: state.used,
                draws: std::mem::take(&mut state.pending),
                deferred: std::mem::take(&mut state.deferred),
            },
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 1; R3-8): the
/// scope that a COMM with the plan `plan` opens, by the link `link` that records the COMM's
/// charge. A COMM recorded as the attempt `index` opens the scope with the id `index`. A COMM with
/// no recorded charge (the close keeps no journal) opens a scope with no id, which records no
/// flag. Invariant: a COMM recorded as a retry cannot open a scope, so a retry link, and an
/// introduction's precharge link, is an invariant violation.
pub fn comm_scope(
    plan: FiringPlan,
    link: Option<NativeObservationLink>,
) -> Result<FiringScope, InterpreterError> {
    match link {
        Some(NativeObservationLink::Attempt(index)) => Ok(FiringScope::opened_by(plan, index)),
        None => Ok(FiringScope::new(plan)),
        Some(NativeObservationLink::Retry(_)) => Err(InterpreterError::BugFoundError(
            "a COMM recorded as a retry cannot open a firing scope".to_string(),
        )),
        Some(NativeObservationLink::Precharged(_)) => Err(InterpreterError::BugFoundError(
            "a COMM recorded with an introduction's precharge link cannot open a firing scope"
                .to_string(),
        )),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 3): a task that
/// runs in a firing scope. It counts from its creation, in the task that starts it, until it is
/// dropped, when the task ends or is aborted.
pub(crate) struct ScopeTask(Arc<FiringScope>);

impl ScopeTask {
    pub(crate) fn enter(scope: Arc<FiringScope>) -> Self {
        scope.tasks.lock().expect("the firing tasks").live += 1;
        ScopeTask(scope)
    }
}

impl Drop for ScopeTask {
    fn drop(&mut self) {
        let (ended, waiter) = {
            let mut tasks = self.0.tasks.lock().unwrap_or_else(PoisonError::into_inner);
            tasks.live -= 1;
            match tasks.live {
                0 => (true, tasks.waiter.take()),
                _ => (false, None),
            }
        };
        if let Some(progress) = waiter {
            progress.enter();
        }
        if ended {
            self.0.ended.notify_waiters();
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 3): counts the
/// waiter of `tasks_ended` again when its wait ends before the last task of the scope counted it,
/// as a cancelled wait does.
struct Recount<'a>(&'a FiringScope);

impl Drop for Recount<'_> {
    fn drop(&mut self) {
        let waiter = self
            .0
            .tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waiter
            .take();
        if let Some(progress) = waiter {
            progress.enter();
        }
    }
}

tokio::task_local! {
    static CURRENT_FIRING: Arc<FiringScope>;
    // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6; R3-8): the
    // slot of the link of the granted COMM that the running space operation forms.
    static FIRED_COMM: std::cell::Cell<Option<NativeObservationLink>>;
    // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6; R3-8): the
    // link of the COMM whose continuation the running task dispatches.
    static DISPATCHED_COMM: Option<NativeObservationLink>;
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6; R3-8): runs
/// `operation`, a space operation of the reducer, and returns its output with the link of the
/// granted COMM that it formed, which the recorder notes in play and the replay session notes in
/// replay (`note_fired_comm`). `None`: no COMM was noted.
pub async fn fired_comm<F: Future>(operation: F) -> (F::Output, Option<NativeObservationLink>) {
    FIRED_COMM
        .scope(std::cell::Cell::new(None), async move {
            let output = operation.await;
            (output, FIRED_COMM.with(std::cell::Cell::take))
        })
        .await
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6; R3-8): notes
/// `link`, the link of the granted COMM that the running space operation forms. Outside
/// `fired_comm` it does nothing.
// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2; R3-8; request R6 of
// S6): play (native_runtime/operations.rs `publish_operation_link`) and replay (trace/replay.rs)
// call it, so it needs no dead-code allowance. It was:
// #[allow(dead_code)]
pub(crate) fn note_fired_comm(link: NativeObservationLink) {
    let _outside = FIRED_COMM.try_with(|slot| slot.set(Some(link)));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6; R3-8): runs
/// `future`, which dispatches the continuations of a space operation, with `link`, the link of the
/// COMM that the operation formed.
pub fn dispatching<F: Future>(
    link: Option<NativeObservationLink>,
    future: F,
) -> impl Future<Output = F::Output> {
    DISPATCHED_COMM.scope(link, future)
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6; R3-8): the
/// link of the COMM whose continuation the running task dispatches.
pub fn dispatched_comm() -> Option<NativeObservationLink> {
    DISPATCHED_COMM.try_with(|link| *link).ok().flatten()
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6): the firing of the
/// running task.
pub fn current() -> Option<Arc<FiringScope>> { CURRENT_FIRING.try_with(Arc::clone).ok() }

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6): runs `future` inside
/// `firing`.
pub async fn scope<F: Future>(firing: Arc<FiringScope>, future: F) -> F::Output {
    CURRENT_FIRING.scope(firing, future).await
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6): `future` in the firing
/// of the task that calls `inherit`, so that a spawned evaluation shares its firing.
// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 6): the
// task counts in the firing that it inherits from its start until it ends, and it keeps the link of
// the COMM whose continuation it dispatches. It was:
// pub fn inherit<F: Future>(future: F) -> impl Future<Output = F::Output> {
//     let firing = current();
//     async move {
//         match firing {
//             Some(firing) => CURRENT_FIRING.scope(firing, future).await,
//             None => future.await,
//         }
//     }
// }
pub fn inherit<F: Future>(future: F) -> impl Future<Output = F::Output> {
    let task = current().map(ScopeTask::enter);
    let dispatched = dispatched_comm();
    async move {
        let carried = DISPATCHED_COMM.scope(dispatched, future);
        match task {
            Some(task) => {
                let output = CURRENT_FIRING.scope(Arc::clone(&task.0), carried).await;
                drop(task);
                output
            }
            None => carried.await,
        }
    }
}

impl RuntimeBudget {
    /// Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 and 4; step 6): the signed
    /// phloLimit of the running deployment, the limit of its implicit top-level seal.
    pub fn signed_firing_limit(&self) -> Option<u64> {
        self.signed_firing_limit.load_full().map(|limit| *limit)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 items 3 and 4; step 6): sets the
    /// signed phloLimit of the running deployment. A reset clears it.
    pub fn set_signed_firing_limit(&self, limit: Option<u64>) {
        self.signed_firing_limit.store(limit.map(Arc::new));
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10;
    /// rev1 Point 6): takes the firings that finished during the owner-only (close) native
    /// execution, for block tag 22, in play and in replay. They are in the order in which they
    /// finished, which is not deterministic, so the caller sorts them. Taking them empties the
    /// collection, and so does a reset.
    pub fn take_close_firings(&self) -> Vec<NativeFiringUsage> {
        let mut firings = Vec::with_capacity(self.close_firings.len());
        while let Some(firing) = self.close_firings.pop() {
            firings.push(firing);
        }
        firings
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2, request R-10):
    /// the collection of the firings of the close while the running native execution is the
    /// owner-only mode of the close, the only mode with a close hold (S7b).
    pub(crate) fn close_firing_collection(&self) -> Option<Arc<SegQueue<NativeFiringUsage>>> {
        self.close_holds().map(|_| Arc::clone(&self.close_firings))
    }
}

#[cfg(test)]
mod tests;
