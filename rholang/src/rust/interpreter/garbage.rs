// Conservative garbage-collection analysis for Rholang unforgeable names.
// See docs/rholang/garbage-collection.md for the theorem and proof.

// Added by the dev merge of 2026-11-18 (DR-138, P-GC): the atoms of a cost
// signature.
use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::var::VarInstance;
// Changed by the dev merge of 2026-11-18 (DR-138, P-GC): the classifier reads
// the cost forms.
// use models::rhoapi::{Expr, Par};
use models::rhoapi::{CostSignature, CostSignedTerm, Expr, Par};
use models::rust::utils::bitset_contains;

use super::matcher::has_locally_free::HasLocallyFree;

/// Returns `true` iff bound-variable index `idx` (measured in the de Bruijn
/// scope that directly contains `par`) appears in `par` only in positions
/// from which it cannot escape the lexical closure of the `new` that bound
/// it:
///
/// - top-level `Send.chan` or `Receive.source` positions (reachable
///   through par-composition, bundles in channel position, nested `new.p`,
///   match-case sources, and if-branches — constructs that reduce
///   immediately rather than park a body in rspace).
///
/// Any other occurrence — including any mention of `idx` inside a
/// `Receive` body — disqualifies trappedness. Receive bodies are stored
/// as parked continuations and are executed later if the enclosing
/// receive fires; even when the receive is parked on `idx` itself, a
/// persistent receive combined with a nested receive on a non-trapped
/// channel can still leak a further-reaching reference. See
/// `docs/rholang/garbage-collection.md`.
///
/// Added by the dev merge of 2026-11-18 (DR-138, P-GC): implements Rocq
/// `scope_trapped`, which is `check_par`
/// (`formal/rocq/scope_trapped_gc/theories/ScopeTrapped.v`). A mention of
/// `idx` in a cost signature disqualifies trappedness. The body of a signed
/// term is walked at `idx`, because it runs at once in the same scope.
pub fn is_scope_trapped(idx: usize, par: &Par) -> bool { check_par(idx, par) }

// `set_bits_until(_, 0)` in `substitute.rs` produces an empty bitset
// whenever a sub-par is substituted with `env.shift == 0`, which is
// indistinguishable from a genuinely-Nil subtree. Trusting the empty cache
// as "no reference" turned H1 into a vacuous "trapped" verdict that the
// sweep then acted on, retiring state-cell initializers (e.g., MakeMint's
// `logStore!(Nil)`) that the enclosing contract body still peeks on —
// surfaced by `bridge_vault_registration_test`. At eval_new entry, if the
// body carries substantive structure (any send/receive/new/match/bundle/
// conditional) but its cached `locally_free` is empty, treat the cache as
// unreliable and report NOT-trapped. False negatives (missed sweeps) are
// safe; false positives (sweeping live state) are not.
fn par_lf_is_unreliably_empty(par: &Par) -> bool {
    // Changed by the dev merge of 2026-11-18 (DR-138, P-GC): a cost form is
    // structure too; a substitution with `env.shift == 0` clears its cache
    // as well (seam S1; outside the Rocq model).
    // par.locally_free.is_empty()
    //     && (!par.sends.is_empty()
    //         || !par.receives.is_empty()
    //         || !par.news.is_empty()
    //         || !par.matches.is_empty()
    //         || !par.bundles.is_empty()
    //         || !par.conditionals.is_empty())
    par.locally_free.is_empty()
        && (!par.sends.is_empty()
            || !par.receives.is_empty()
            || !par.news.is_empty()
            || !par.matches.is_empty()
            || !par.bundles.is_empty()
            || !par.conditionals.is_empty()
            || !par.cost_signed_terms.is_empty()
            || !par.cost_stacks.is_empty())
}

/// Added by the dev merge of 2026-11-18 (DR-138, P-GC): implements Rocq
/// `check_par`. Sends, receives and news are its cases `Send`, `Receive` and
/// `New`; the flat `Par` is its `Par` tree; the cost forms are its cases
/// `Signed`, `Stack` and `ReceiveSigned`. Matches, bundles, expressions,
/// conditionals and connectives are outside the model. A clear cache bit
/// skips an element (seam S1; Rocq `check_par_not_free`).
fn check_par(idx: usize, par: &Par) -> bool {
    if par_lf_is_unreliably_empty(par) {
        return false;
    }
    if !bitset_contains(&par.locally_free, idx) {
        return true;
    }

    for s in &par.sends {
        if !bitset_contains(&s.locally_free, idx) {
            continue;
        }
        let chan = s.chan.as_ref().expect("send chan");
        if !check_in_chan(idx, chan) {
            return false;
        }
        for d in &s.data {
            if bitset_contains(&d.locally_free, idx) {
                return false;
            }
        }
    }

    for r in &par.receives {
        if !bitset_contains(&r.locally_free, idx) {
            continue;
        }
        for b in &r.binds {
            let source = b.source.as_ref().expect("receive source");
            if !check_in_chan(idx, source) {
                return false;
            }
            for p in &b.patterns {
                if bitset_contains(&p.locally_free, idx) {
                    return false;
                }
            }
            // Added by the dev merge of 2026-11-18 (DR-138, P-GC): Rocq
            // `check_par`, case `ReceiveSigned`. The runtime stores the
            // substituted signature with the parked continuation
            // (reduce.rs::eval_receive). The signature lies outside the binders
            // of the receive, so its index is `idx`
            // (p_input_normalizer.rs::process_sources).
            if b.cost_signature
                .as_ref()
                .is_some_and(|signature| signature_mentions(idx, signature))
            {
                return false;
            }
        }
        // Strictest-safe rule: if the trapped variable appears anywhere in
        // the Receive body, we cannot prove garbage without reasoning about
        // when the enclosing receive fires. Even if the receive is parked
        // on `idx` itself, a persistent receive on `idx` could fire from
        // an inside-closure send and emit a further-reaching reference
        // (e.g., through a nested receive on a non-trapped channel inside
        // the body). Rather than enumerate those sub-cases, disallow any
        // occurrence of `idx` inside a stored body.
        let body = r.body.as_ref().expect("receive body");
        let body_idx = idx + r.bind_count as usize;
        if bitset_contains(&body.locally_free, body_idx) {
            return false;
        }
        if let Some(cond) = &r.condition {
            if bitset_contains(&cond.locally_free, body_idx) {
                return false;
            }
        }
    }

    for n in &par.news {
        if !bitset_contains(&n.locally_free, idx) {
            continue;
        }
        let inner_body = n.p.as_ref().expect("new body");
        if !check_par(idx + n.bind_count as usize, inner_body) {
            return false;
        }
    }

    for m in &par.matches {
        if !bitset_contains(&m.locally_free, idx) {
            continue;
        }
        let target = m.target.as_ref().expect("match target");
        if bitset_contains(&target.locally_free, idx) {
            return false;
        }
        for c in &m.cases {
            let pat = c.pattern.as_ref().expect("match pattern");
            if bitset_contains(&pat.locally_free, idx) {
                return false;
            }
            let src = c.source.as_ref().expect("match case source");
            if !check_par(idx + c.free_count as usize, src) {
                return false;
            }
            if let Some(g) = &c.guard {
                if bitset_contains(&g.locally_free, idx + c.free_count as usize) {
                    return false;
                }
            }
        }
    }

    for b in &par.bundles {
        let body = b.body.as_ref().expect("bundle body");
        if bitset_contains(&body.locally_free, idx) {
            return false;
        }
    }

    for e in &par.exprs {
        if bitset_contains(&e.locally_free(0), idx) {
            return false;
        }
    }

    for cond in &par.conditionals {
        let c = cond.condition.as_ref().expect("if condition");
        if bitset_contains(&c.locally_free, idx) {
            return false;
        }
        let t = cond.if_true.as_ref().expect("if_true");
        if !check_par(idx, t) {
            return false;
        }
        let f = cond.if_false.as_ref().expect("if_false");
        if !check_par(idx, f) {
            return false;
        }
    }

    for c in &par.connectives {
        if bitset_contains(&c.locally_free(0), idx) {
            return false;
        }
    }

    // Added by the dev merge of 2026-11-18 (DR-138, P-GC): Rocq `check_par`,
    // cases `Signed` and `Stack`.
    if !par
        .cost_signed_terms
        .iter()
        .all(|term| check_signed_term(idx, term))
    {
        return false;
    }
    if par
        .cost_stacks
        .iter()
        .any(|stack| stack.cells.iter().any(|cell| signature_mentions(idx, cell)))
    {
        return false;
    }

    true
}

/// Added by the dev merge of 2026-11-18 (DR-138, P-GC): Rocq `check_par`,
/// case `Signed`. The runtime stores the substituted signature with each datum
/// and continuation that the body makes (reduce.rs::eval_cost_signed_term,
/// eval_send). The body runs at once in the same scope and space, so the walk
/// enters it at `idx` (recognize.rs::recognize_signed_term). A term without a
/// signature or a body is malformed, and the walk refuses it.
fn check_signed_term(idx: usize, term: &CostSignedTerm) -> bool {
    let (Some(signature), Some(body)) = (term.signature.as_ref(), term.body.as_ref()) else {
        return false;
    };
    !signature_mentions(idx, signature)
        && (!bitset_contains(&body.locally_free, idx) || check_par(idx, body))
}

/// Added by the dev merge of 2026-11-18 (DR-138, P-GC): Rocq
/// `sig_mentions_var`. A bound level names the variable directly. A quote or a
/// name holds a process whose cache flags its free variables (seam S1). A
/// signature without a value is malformed and counts as a mention.
fn signature_mentions(idx: usize, signature: &CostSignature) -> bool {
    let mut pending = vec![signature];
    while let Some(signature) = pending.pop() {
        match &signature.value {
            Some(CostSignatureValue::BoundLevel(level)) => {
                if usize::try_from(*level).is_ok_and(|level| level == idx) {
                    return true;
                }
            }
            Some(CostSignatureValue::Quote(par)) | Some(CostSignatureValue::Name(par)) => {
                if bitset_contains(&par.locally_free, idx) {
                    return true;
                }
            }
            Some(CostSignatureValue::Compound(compound)) => {
                pending.extend(compound.elements.iter())
            }
            Some(CostSignatureValue::Ground(_)) | Some(CostSignatureValue::Unit(_)) => {}
            None => return true,
        }
    }
    false
}

/// Added by the dev merge of 2026-11-18 (DR-138, P-GC): seam S4, outside the
/// Rocq model, whose channels are names.
fn check_in_chan(idx: usize, chan: &Par) -> bool {
    if !bitset_contains(&chan.locally_free, idx) {
        return true;
    }

    // Changed by the dev merge of 2026-11-18 (DR-138, P-GC): a signed term or a
    // token stack in a channel keeps the name inside the key of a row (seam S4).
    // if !chan.sends.is_empty()
    //     || !chan.receives.is_empty()
    //     || !chan.news.is_empty()
    //     || !chan.matches.is_empty()
    //     || !chan.conditionals.is_empty()
    //     || !chan.connectives.is_empty()
    // {
    //     return false;
    // }
    if !chan.sends.is_empty()
        || !chan.receives.is_empty()
        || !chan.news.is_empty()
        || !chan.matches.is_empty()
        || !chan.conditionals.is_empty()
        || !chan.connectives.is_empty()
        || !chan.cost_signed_terms.is_empty()
        || !chan.cost_stacks.is_empty()
    {
        return false;
    }

    for b in &chan.bundles {
        let body = b.body.as_ref().expect("bundle body");
        if !check_in_chan(idx, body) {
            return false;
        }
    }

    for e in &chan.exprs {
        if !check_expr_in_chan(idx, e) {
            return false;
        }
    }

    true
}

fn check_expr_in_chan(idx: usize, e: &Expr) -> bool {
    if let Some(ExprInstance::EVarBody(ev)) = &e.expr_instance {
        if let Some(VarInstance::BoundVar(i)) = ev.v.as_ref().and_then(|v| v.var_instance.as_ref())
        {
            if (*i as usize) == idx {
                return true;
            }
        }
    }
    !bitset_contains(&e.locally_free(0), idx)
}

/// Returns the `GPrivate.id` bytes iff `par` is a bare `GPrivate` and
/// nothing else. `None` for every other channel shape, including the
/// system unforgeables `GDeployId`, `GDeployerId`, `GSysAuthToken` that
/// must never be swept.
pub fn gprivate_bytes_if_bare(par: &Par) -> Option<&[u8]> {
    if !par.sends.is_empty()
        || !par.receives.is_empty()
        || !par.news.is_empty()
        || !par.exprs.is_empty()
        || !par.matches.is_empty()
        || !par.bundles.is_empty()
        || !par.connectives.is_empty()
        || !par.conditionals.is_empty()
    {
        return None;
    }
    if par.unforgeables.len() != 1 {
        return None;
    }
    match &par.unforgeables[0].unf_instance {
        Some(UnfInstance::GPrivateBody(gp)) => Some(&gp.id),
        _ => None,
    }
}

/// Pin the GPrivate id behind `par` in `registry`, returning an RAII handle.
///
/// Call from Rust-side code that predicts or otherwise holds a reference to
/// an unforgeable name — for example an exploratory deploy that computes its
/// return channel via `Tools::unforgeable_name_rng` and later reads from it.
/// While the handle is live, `sweep_channels` on the same space skips this
/// id even if it was classified as scope-trapped by `is_scope_trapped`.
///
/// Returns `None` when `par` is not a bare `GPrivate` (the only channel
/// shape today's sweep considers). Callers who care about richer channel
/// shapes should treat `None` as "nothing to pin" and proceed — the sweep
/// would not have targeted those shapes anyway.
pub fn pin_unforgeable(
    registry: &std::sync::Arc<rspace_plus_plus::rspace::gc_roots::GcRootRegistry>,
    par: &Par,
) -> Option<rspace_plus_plus::rspace::gc_roots::GcRootHandle> {
    gprivate_bytes_if_bare(par).map(|id| registry.pin_by_key(id.to_vec()))
}

/// Returns `true` iff `par` is a bare `GPrivate` whose id is currently pinned
/// in `registry`. Mirrors `pin_unforgeable`'s acceptance predicate: non-bare
/// pars return `false` (they can't be pinned, so they can't be "pinned").
pub fn is_unforgeable_pinned(
    registry: &rspace_plus_plus::rspace::gc_roots::GcRootRegistry,
    par: &Par,
) -> bool {
    gprivate_bytes_if_bare(par).is_some_and(|id| registry.is_pinned_by_key(id))
}

#[cfg(test)]
mod tests;

// Added by the dev merge of 2026-11-18 (DR-138, P-GC): escapes through the
// branch's cost forms.
#[cfg(test)]
mod cost_form_tests;

// Added by the dev merge of 2026-11-18 (DR-138, P-GC): binds the classifier to
// the Rocq model.
#[cfg(test)]
mod model_tests;
