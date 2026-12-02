//! Term-level desugaring of the paper sugars to core signed terms, performed
//! lazily as each signed term is recognized. Both rewrites are AST→AST (allocated
//! in the parser's arena, lifetime `'ast`), then re-normalized — so the inner
//! continuation is produced by the ordinary dispatch recursion, NOT a synthetic
//! gate (native meters per-COMM; surface forms decorate).
//!
//! * **Uniform signing** `{ for(R){P} }_s  →  { for(R){ {P}_s } }_s` — a signed
//!   `for` signs its continuation with the *same* signature, so every running
//!   continuation is metered. Applied only when the continuation is not already a
//!   signed term, so it composes with lollipop without double-signing.
//! * **Lollipop transfer** `{ for(R){P} }_{s1 ⊸ s2}  →  { for(R){ {P}_{s2} } }_{s1}`
//!   — the rendezvous is funded by `s1`, the continuation re-signed with `s2`
//!   (ownership/authority `s1` → `s2`). Joint ownership is the compound `s1*s2`.
//!
//! `strip_signed_binds` (the Axis-C per-clause-signed-join recovery) is added in
//! Phase 4 alongside the signed-join recognition that uses it.

use rholang_parser::ast::{AnnProc, Proc, Signature};
use rholang_parser::RholangParser;

use crate::rust::interpreter::errors::InterpreterError;

/// Rebuild a `for`-comprehension, preserving its receipts (binds + `where`
/// guards) and replacing only the continuation body.
fn rebuild_for<'ast>(
    receipts: &'ast rholang_parser::ast::Receipts<'ast>,
    new_body: AnnProc<'ast>,
    span: rholang_parser::SourceSpan,
    parser: &'ast RholangParser<'ast>,
) -> AnnProc<'ast> {
    parser
        .ast_builder()
        .alloc_for_with_guards(
            receipts.iter().map(|r| (r.binds.iter().cloned(), r.guard)),
            new_body,
        )
        .ann(span)
}

/// Apply uniform signing to a signed term's inner process. If `inner` is a `for`
/// whose continuation is not yet a signed term, wrap that continuation in
/// `{·}_sig`; otherwise return `inner` unchanged (idempotent, and a no-op once
/// lollipop has already re-signed the continuation).
// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 2; step 6): the signed continuation
// declares the limit of the signed term (3c5d4fe4c desugar.rs:47-60). The signature was
// `uniform_sign(inner, sig, parser)`.
pub fn uniform_sign<'ast>(
    inner: AnnProc<'ast>,
    sig: &Signature<'ast>,
    limit: Option<u64>,
    parser: &'ast RholangParser<'ast>,
) -> AnnProc<'ast> {
    if let Proc::ForComprehension { receipts, proc } = inner.proc {
        if !matches!(proc.proc, Proc::SignedTerm { .. }) {
            // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 2; step 6). It was:
            // let signed_body = parser
            //     .ast_builder()
            //     .alloc_signed_term(*proc, sig.clone())
            //     .ann(proc.span);
            let signed_body = parser
                .ast_builder()
                .alloc_signed_term_with_limit(*proc, sig.clone(), limit)
                .ann(proc.span);
            return rebuild_for(receipts, signed_body, inner.span, parser);
        }
    }
    inner
}

/// Desugar the comm under a lollipop-signed term `{ for(R){P} }_{s1 ⊸ s2}`,
/// returning the rewritten inner `for(R){ {P}_{s2} }`. The caller signs the result
/// with the outer `s1` (so `s1` funds the rendezvous, `s2` the continuation). The
/// lollipop requires a comm (`for`); anything else is a type error (a transfer
/// capability has nothing to transfer through).
// Changed by the ca-canary merge of 2026-11-25 (DR-140 item 2; step 6): the re-signed continuation
// declares the limit of the signed term (3c5d4fe4c desugar.rs:66-77). The signature was
// `lollipop(inner, continuation_sig, parser)`.
pub fn lollipop<'ast>(
    inner: AnnProc<'ast>,
    continuation_sig: &Signature<'ast>,
    limit: Option<u64>,
    parser: &'ast RholangParser<'ast>,
) -> Result<AnnProc<'ast>, InterpreterError> {
    match inner.proc {
        Proc::ForComprehension { receipts, proc } => {
            // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 2; step 6). It was:
            // let signed_body = parser
            //     .ast_builder()
            //     .alloc_signed_term(*proc, continuation_sig.clone())
            //     .ann(proc.span);
            let signed_body = parser
                .ast_builder()
                .alloc_signed_term_with_limit(*proc, continuation_sig.clone(), limit)
                .ann(proc.span);
            Ok(rebuild_for(receipts, signed_body, inner.span, parser))
        }
        _ => Err(InterpreterError::NormalizerError(
            "cost-accounting: a lollipop `-o` (transfer) signature requires a comm (`for`) as its \
             signed term — it transfers the authority funding the rendezvous to the continuation"
                .to_string(),
        )),
    }
}
