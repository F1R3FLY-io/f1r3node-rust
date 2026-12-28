// See rholang/src/main/scala/coop/rchain/rholang/interpreter/compiler/normalizer/processes/PInputNormalizer.scala

use std::collections::{HashMap, HashSet};

use models::rhoapi::{CostSignature, Par, Receive, ReceiveBind};
use models::rust::utils::union;
use rholang_parser::ast::{AnnProc, Bind, Name, Proc, Receipts, Source};
use rholang_parser::{SourcePos, SourceSpan};
use shared::rust::BitSet;
use uuid::Uuid;

use crate::rust::interpreter::compiler::exports::{
    FreeMap, NameVisitInputs, NameVisitOutputs, ProcVisitInputs, ProcVisitOutputs,
};
use crate::rust::interpreter::compiler::normalize::{
    normalize_ann_proc, normalize_ann_proc_in_place, VarSort,
};
use crate::rust::interpreter::compiler::normalizer::cost_accounting::pattern_guard::reject_cost_syntax_in_name_pattern;
use crate::rust::interpreter::compiler::normalizer::cost_accounting::sig::{
    signature_to_wire, wire_signature_connective_used, wire_signature_locally_free,
};
use crate::rust::interpreter::compiler::normalizer::name_normalize_matcher::normalize_name;
use crate::rust::interpreter::compiler::normalizer::processes::utils::fail_on_invalid_connective;
use crate::rust::interpreter::compiler::normalizer::remainder_normalizer_matcher::normalize_match_name;
use crate::rust::interpreter::compiler::receive_binds_sort_matcher::pre_sort_binds;
use crate::rust::interpreter::compiler::span_utils::SpanContext;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::matcher::has_locally_free::HasLocallyFree;
use crate::rust::interpreter::util::filter_and_adjust_bitset;

pub fn normalize_p_input<'ast>(
    receipts: &'ast Receipts<'ast>,
    body: &'ast AnnProc<'ast>,
    source_span: SourceSpan,
    input: ProcVisitInputs,
    env: &HashMap<String, Par>,
    parser: &'ast rholang_parser::RholangParser<'ast>,
) -> Result<ProcVisitOutputs, InterpreterError> {
    fn create_ann_proc_with_span<'ast>(proc: &'ast Proc<'ast>, span: SourceSpan) -> AnnProc<'ast> {
        AnnProc { proc, span }
    }

    if receipts.is_empty() || receipts[0].is_empty() {
        return Err(InterpreterError::BugFoundError(
            "Expected at least one receipt".to_string(),
        ));
    }

    for receipt in receipts {
        let Some(first_bind) = receipt.first() else {
            continue;
        };
        let kind = |bind: &Bind| match bind {
            Bind::Linear { .. } | Bind::Signed { .. } => 0u8,
            Bind::Repeated { .. } => 1,
            Bind::Peek { .. } => 2,
        };
        let first_kind = kind(first_bind);
        if receipt.iter().skip(1).any(|bind| kind(bind) != first_kind) {
            return Err(InterpreterError::MixedJoinBindKinds { source_span });
        }
    }

    // Multiple receipt groups (separated by `;`) are desugared into nested
    // for loops, matching Scala's PInputNormalizer behavior.
    //   for (@a <- ch1 where g1; @b <- ch2 where g2) { body }
    // becomes:
    //   for (@a <- ch1 where g1) { for (@b <- ch2 where g2) { body } }
    // Each receipt's original `where` guard is preserved on its own
    // nested `for` via alloc_for_with_guards.
    if receipts.len() > 1 {
        let desugared = receipts
            .iter()
            .rev()
            .fold(*body, |acc_body, receipt_group| AnnProc {
                proc: parser.ast_builder().alloc_for_with_guards(
                    vec![(receipt_group.binds.to_vec(), receipt_group.guard)],
                    acc_body,
                ),
                span: body.span,
            });
        return normalize_ann_proc_in_place(&desugared, input, env, parser);
    }

    let head_receipt = &receipts[0][0];

    let receipt_contains_complex_source = match head_receipt {
        Bind::Linear { rhs, .. } | Bind::Signed { rhs, .. } => match rhs {
            Source::Simple { .. } => false,
            _ => true,
        },
        _ => false,
    };

    if receipt_contains_complex_source {
        let mut list_linear_bind: Vec<Bind<'ast>> = Vec::new();
        let mut list_name_decl: Vec<rholang_parser::ast::NameDecl<'ast>> = Vec::new();

        let (sends_proc, continuation_proc): (AnnProc<'ast>, AnnProc<'ast>) = receipts
            .iter()
            .flat_map(|receipt_group| receipt_group.iter())
            .try_fold(
                (
                    // Initial sends (Nil) - inherit span from for-comprehension
                    // TODO: Update zero span
                    create_ann_proc_with_span(
                        parser.ast_builder().const_nil(),
                        SpanContext::zero_span(), // Inherit from for-comprehension
                    ),
                    // Initial continuation (original body)
                    *body,
                ),
                |(sends, continuation), bind| {
                    match bind {
                        Bind::Linear { lhs, rhs } | Bind::Signed { lhs, rhs, .. } => {
                            let signature = match bind {
                                Bind::Signed { sig, .. } => Some(sig.clone()),
                                _ => None,
                            };
                            let identifier = Uuid::new_v4().to_string();
                            // Create temporary variable - point to binding site
                            // TODO: Update zero span
                            let binding_span = SpanContext::zero_span();
                            let temp_var = Name::NameVar(rholang_parser::ast::Var::Id(
                                rholang_parser::ast::Id {
                                    name: parser.ast_builder().alloc_str(&identifier),
                                    pos: binding_span.start, // Point to binding declaration
                                },
                            ));

                            match rhs {
                                Source::Simple { .. } => {
                                    // Simple source - just add to list
                                    list_linear_bind.push(bind.clone());
                                    Ok((sends, continuation))
                                }

                                Source::ReceiveSend { name, .. } => {
                                    // ReceiveSend desugaring: x <- name?() becomes x, temp <- name & temp!()
                                    let mut new_names = lhs.names.clone();
                                    new_names.push(temp_var.clone());

                                    let lhs = rholang_parser::ast::Names {
                                        names: new_names,
                                        remainder: lhs.remainder.clone(),
                                    };
                                    let rhs = Source::Simple { name: *name };
                                    list_linear_bind.push(match signature {
                                        Some(sig) => Bind::Signed { lhs, rhs, sig },
                                        None => Bind::Linear { lhs, rhs },
                                    });

                                    // Add send: temp!()
                                    // TODO: Update zero span
                                    let temp_send = create_ann_proc_with_span(
                                        parser.ast_builder().alloc_send(
                                            rholang_parser::ast::SendType::Single,
                                            temp_var,
                                            &[],
                                        ),
                                        SpanContext::zero_span(), // Inherit from for-comprehension
                                    );

                                    let new_continuation = AnnProc {
                                        proc: parser
                                            .ast_builder()
                                            .alloc_par(temp_send, continuation),
                                        span: continuation.span,
                                    };

                                    Ok((sends, new_continuation))
                                }

                                Source::SendReceive { name, inputs, .. } => {
                                    // SendReceive desugaring: x <- name!(args) becomes new temp in { name!(temp, args) | x <- temp }
                                    list_name_decl.push(rholang_parser::ast::NameDecl {
                                        id: rholang_parser::ast::Id {
                                            name: parser.ast_builder().alloc_str(&identifier),
                                            pos: SourcePos { line: 0, col: 0 },
                                        },
                                        theory: None,
                                        uri: None,
                                    });

                                    let lhs = lhs.clone();
                                    let rhs = Source::Simple {
                                        name: temp_var.clone(),
                                    };
                                    list_linear_bind.push(match signature {
                                        Some(sig) => Bind::Signed { lhs, rhs, sig },
                                        None => Bind::Linear { lhs, rhs },
                                    });

                                    // Prepend temp variable to inputs
                                    let mut new_inputs = Vec::new();
                                    // TODO: Update zero span
                                    new_inputs.push(create_ann_proc_with_span(
                                        parser.ast_builder().alloc_eval(temp_var),
                                        SpanContext::zero_span(), // Inherit from for-comprehension
                                    ));
                                    new_inputs.extend(inputs.iter().cloned());

                                    // Create new send
                                    let new_send = AnnProc {
                                        proc: parser.ast_builder().alloc_send(
                                            rholang_parser::ast::SendType::Single,
                                            *name,
                                            &new_inputs,
                                        ),
                                        span: SourceSpan {
                                            start: SourcePos { line: 0, col: 0 },
                                            end: SourcePos { line: 0, col: 0 },
                                        },
                                    };

                                    let new_sends = AnnProc {
                                        proc: parser.ast_builder().alloc_par(new_send, sends),
                                        span: sends.span,
                                    };

                                    Ok((new_sends, continuation))
                                }
                            }
                        }
                        _ => Err(InterpreterError::BugFoundError(format!(
                            "Expected Linear bind in complex source desugaring, found {:?}",
                            bind
                        ))),
                    }
                },
            )?;

        // Create the desugared ForComprehension
        let desugared_for_comprehension = AnnProc {
            proc: parser
                .ast_builder()
                .alloc_for(vec![list_linear_bind], continuation_proc),
            span: body.span,
        };

        // Create final process (New + Par if needed)
        let final_proc = if list_name_decl.is_empty() {
            desugared_for_comprehension
        } else {
            let par_proc = AnnProc {
                proc: parser
                    .ast_builder()
                    .alloc_par(sends_proc, desugared_for_comprehension),
                span: body.span,
            };

            AnnProc {
                proc: parser.ast_builder().alloc_new(par_proc, list_name_decl),
                span: body.span,
            }
        };

        // Recursively normalize the desugared process
        normalize_ann_proc_in_place(&final_proc, input, env, parser)
    } else {
        // Simple source handling - similar to original's else branch

        // Convert receipts to the format expected by processing functions
        // Note: We flatten the nested SmallVec structure since input normalizer expects a flat list
        let flat_receipts: Vec<&Bind<'ast>> = receipts
            .iter()
            .flat_map(|receipt_group| receipt_group.iter())
            .collect();

        let processed_receipts: Result<Vec<_>, InterpreterError> = flat_receipts
            .iter()
            .map(|receipt| match receipt {
                Bind::Linear { lhs, rhs } => {
                    let names: Vec<_> = lhs.names.iter().collect();
                    let remainder = &lhs.remainder;

                    let source_name = match rhs {
                        Source::Simple { name } => name,
                        _ => {
                            return Err(InterpreterError::ParserError(
                                "Only simple sources supported in current implementation"
                                    .to_string(),
                            ))
                        }
                    };

                    Ok(((names, remainder), (source_name, None)))
                }
                Bind::Repeated { lhs, rhs } => {
                    let names: Vec<_> = lhs.names.iter().collect();
                    let remainder = &lhs.remainder;
                    Ok(((names, remainder), (rhs, None)))
                }
                Bind::Peek { lhs, rhs } => {
                    let names: Vec<_> = lhs.names.iter().collect();
                    let remainder = &lhs.remainder;
                    Ok(((names, remainder), (rhs, None)))
                }
                Bind::Signed { lhs, rhs, sig } => {
                    let names: Vec<_> = lhs.names.iter().collect();
                    let remainder = &lhs.remainder;

                    let source_name = match rhs {
                        Source::Simple { name } => name,
                        _ => {
                            return Err(InterpreterError::ParserError(
                                "Only simple sources supported in current implementation"
                                    .to_string(),
                            ))
                        }
                    };

                    Ok(((names, remainder), (source_name, Some(sig))))
                }
            })
            .collect();

        let processed = processed_receipts?;

        // Determine bind characteristics from first receipt
        let (persistent, peek) = match head_receipt {
            Bind::Linear { .. } => (false, false),
            Bind::Repeated { .. } => (true, false),
            Bind::Peek { .. } => (false, true),
            // A cost-accounted signed bind is the linear-receive form (non-
            // persistent, non-peek); the signature decorates, it does not change
            // the COMM shape (W1, recognition-only in Phase 1).
            Bind::Signed { .. } => (false, false),
        };

        // Extract patterns and sources
        let (patterns, sources): (Vec<_>, Vec<_>) = processed.into_iter().unzip();

        // Process sources using new AST name normalizer
        fn process_sources<'ast>(
            sources: Vec<(
                &'ast rholang_parser::ast::Name<'ast>,
                Option<&'ast rholang_parser::ast::Signature<'ast>>,
            )>,
            input: ProcVisitInputs,
            env: &HashMap<String, Par>,
            parser: &'ast rholang_parser::RholangParser<'ast>,
        ) -> Result<
            (
                Vec<(Par, Option<CostSignature>)>,
                FreeMap<VarSort>,
                BitSet,
                bool,
            ),
            InterpreterError,
        > {
            let mut vector_par = Vec::new();
            let mut current_known_free = input.free_map;
            let mut locally_free = Vec::new();
            let mut connective_used = false;

            for (name, signature) in sources {
                let NameVisitOutputs {
                    par,
                    free_map: updated_known_free,
                } = normalize_name(
                    name,
                    NameVisitInputs {
                        bound_map_chain: input.bound_map_chain.clone(),
                        free_map: current_known_free,
                    },
                    env,
                    parser,
                )?;

                current_known_free = updated_known_free;
                locally_free = union(
                    locally_free,
                    par.locally_free(input.bound_map_chain.depth() as i32),
                );
                connective_used = connective_used || par.connective_used();
                let signature = match signature {
                    Some(signature) => {
                        let (signature, updated_known_free) = signature_to_wire(
                            signature,
                            &input.bound_map_chain,
                            current_known_free,
                            env,
                            parser,
                        )?;
                        current_known_free = updated_known_free;
                        locally_free = union(locally_free, wire_signature_locally_free(&signature));
                        connective_used =
                            connective_used || wire_signature_connective_used(&signature);
                        Some(signature)
                    }
                    None => None,
                };
                vector_par.push((par, signature));
            }

            Ok((
                vector_par,
                current_known_free,
                locally_free,
                connective_used,
            ))
        }

        fn process_patterns<'ast>(
            patterns: Vec<(
                Vec<&'ast Name<'ast>>,
                &Option<rholang_parser::ast::Var<'ast>>,
            )>,
            input: ProcVisitInputs,
            env: &HashMap<String, Par>,
            parser: &'ast rholang_parser::RholangParser<'ast>,
        ) -> Result<
            Vec<(
                Vec<Par>,
                Option<models::rhoapi::Var>,
                FreeMap<VarSort>,
                BitSet,
            )>,
            InterpreterError,
        > {
            patterns
                .into_iter()
                .map(|(names, name_remainder)| {
                    let mut vector_par = Vec::new();
                    let mut current_known_free = FreeMap::new();
                    let mut locally_free = Vec::new();

                    for name in names {
                        // Reject cost syntax in receive-bind pattern position (W1
                        // §1.5): a signed term / token stack inside a bound name
                        // `@{...}` is a process form (recognized + metered), not a
                        // receive pattern.
                        reject_cost_syntax_in_name_pattern(name)?;

                        let NameVisitOutputs {
                            par,
                            free_map: updated_known_free,
                        } = normalize_name(
                            name,
                            NameVisitInputs {
                                bound_map_chain: input.bound_map_chain.push(),
                                free_map: current_known_free,
                            },
                            env,
                            parser,
                        )?;

                        fail_on_invalid_connective(&input, &NameVisitOutputs {
                            par: par.clone(),
                            free_map: updated_known_free.clone(),
                        })?;

                        vector_par.push(par.clone());
                        current_known_free = updated_known_free;
                        locally_free = union(
                            locally_free,
                            par.locally_free(input.bound_map_chain.depth() as i32 + 1),
                        );
                    }

                    let (optional_var, known_free) =
                        normalize_match_name(name_remainder, current_known_free)?;

                    Ok((vector_par, optional_var, known_free, locally_free))
                })
                .collect()
        }

        // A term pattern in which a hole appears more than once (T-3e) asks
        // that the values of its appearances be equal. The pairs are
        // collected here and joined to the receive's condition below.
        #[cfg(feature = "f1r3lang-ddl")]
        let (processed_patterns, hole_equalities, term_variables) = {
            use crate::rust::interpreter::compiler::theory_check;
            let ((processed, pairs), variables) = theory_check::collecting_term_variables(|| {
                theory_check::collecting_equalities(|| {
                    process_patterns(patterns, input.clone(), env, parser)
                })
            });
            (processed?, pairs, variables)
        };
        #[cfg(not(feature = "f1r3lang-ddl"))]
        let processed_patterns = process_patterns(patterns, input.clone(), env, parser)?;
        let processed_sources = process_sources(sources, input.clone(), env, parser)?;
        let (sources_par, sources_free, sources_locally_free, sources_connective_used) =
            processed_sources;

        // Pre-sort binds using span-aware version
        let receive_binds_and_free_maps = pre_sort_binds(
            processed_patterns
                .clone()
                .into_iter()
                .zip(sources_par)
                .into_iter()
                .map(|((a, b, c, _), (e, signature))| (a, b, e, c, signature))
                .collect(),
        )?;

        let (receive_binds, receive_bind_free_maps): (Vec<ReceiveBind>, Vec<FreeMap<VarSort>>) =
            receive_binds_and_free_maps.into_iter().unzip();

        // Channel duplicate check
        let channels: Vec<Par> = receive_binds
            .clone()
            .into_iter()
            .map(|rb| rb.source.unwrap())
            .collect();

        let channels_set: HashSet<Par> = channels.clone().into_iter().collect();
        let has_same_channels = channels.len() > channels_set.len();

        if has_same_channels {
            // TODO: Review
            return Err(InterpreterError::ReceiveOnSameChannelsError {
                source_span: body.span,
            });
        }

        // Merge receive bind free maps
        let receive_binds_free_map = receive_bind_free_maps.into_iter().try_fold(
            FreeMap::new(),
            |known_free, receive_bind_free_map| {
                let (updated_known_free, conflicts) = known_free.merge(receive_bind_free_map);

                match conflicts.into_iter().next() {
                    None => Ok(updated_known_free),
                    Some((shadowing_var, first_use, second_use)) => {
                        Err(InterpreterError::UnexpectedReuseOfNameContextFree {
                            var_name: shadowing_var,
                            first_use,
                            second_use,
                        })
                    }
                }
            },
        )?;

        let body_env = input
            .bound_map_chain
            .absorb_free_span(&receive_binds_free_map);

        // Optional `where`-clause guard. By the time we reach this branch
        // there is a single receipt (multi-receipt is desugared into nested
        // `for`s above), so its guard is the one we care about. Normalize
        // the guard against the same scope as the body — the merged-bind
        // free map has been absorbed into bound_map_chain, so guard and
        // body see the same de Bruijn levels.
        #[cfg(feature = "f1r3lang-ddl")]
        let scope_of_condition = body_env.clone();
        #[cfg(feature = "f1r3lang-ddl")]
        let earlier: Vec<_> = {
            use crate::rust::interpreter::compiler::theory_check;
            theory_check::enclosing()
                .into_iter()
                .filter_map(|earlier| {
                    let bound = scope_of_condition.get(&earlier.variable.name)?;
                    (bound.source_span == earlier.bound_at).then(|| {
                        (
                            earlier.variable,
                            models::rust::utils::new_boundvar_par(
                                bound.index as i32,
                                models::create_bit_vector(&[bound.index]),
                                false,
                            ),
                        )
                    })
                })
                .collect()
        };
        #[cfg(feature = "f1r3lang-ddl")]
        let membrane = receipts[0].guard.as_ref().and_then(|guard| {
            crate::rust::interpreter::compiler::where_check::under_a_membrane(
                guard,
                &term_variables,
                &earlier,
            )
        });
        #[cfg(feature = "f1r3lang-ddl")]
        let where_guard = match membrane.or(receipts[0].guard.as_ref()) {
            Some(guard) => crate::rust::interpreter::compiler::where_check::where_guard(
                parser,
                guard,
                &term_variables,
                |name| receive_binds_free_map.get(name).map(|bound| bound.level),
                !hole_equalities.is_empty(),
                receive_binds_free_map.next_level,
                &earlier,
            )?,
            None => None,
        };
        #[cfg(feature = "f1r3lang-ddl")]
        let written_guard = match (&where_guard, membrane) {
            (Some(_), None) => None,
            _ => receipts[0].guard.as_ref(),
        };
        #[cfg(feature = "f1r3lang-ddl")]
        let (where_guard, lowered_inside) = match membrane {
            Some(_) => (None, where_guard),
            None => (where_guard, None),
        };
        #[cfg(not(feature = "f1r3lang-ddl"))]
        let written_guard = receipts[0].guard.as_ref();
        let normalize_guard = |guard| {
            crate::rust::interpreter::compiler::guard_check::holds_what_a_guard_evaluates(
                guard,
                crate::rust::interpreter::compiler::guard_check::Guarded::Receive,
            )?;
            normalize_ann_proc(
                guard,
                ProcVisitInputs {
                    par: Par::default(),
                    bound_map_chain: body_env.clone(),
                    free_map: sources_free.clone(),
                },
                env,
                parser,
            )
        };
        #[cfg(feature = "f1r3lang-ddl")]
        let guard_result = match (written_guard, membrane, lowered_inside) {
            (Some(guard), Some(condition), Some(lowered)) => Some(
                crate::rust::interpreter::compiler::where_check::with_lowered(
                    condition,
                    lowered,
                    || normalize_guard(guard),
                )?,
            ),
            (Some(guard), _, _) => Some(normalize_guard(guard)?),
            (None, _, _) => None,
        };
        #[cfg(not(feature = "f1r3lang-ddl"))]
        let guard_result = match written_guard {
            Some(guard) => Some(normalize_guard(guard)?),
            None => None,
        };

        // Process body
        let normalize_body = || {
            normalize_ann_proc(
                body,
                ProcVisitInputs {
                    par: Par::default(),
                    bound_map_chain: body_env.clone(),
                    free_map: guard_result
                        .as_ref()
                        .map(|gr| gr.free_map.clone())
                        .unwrap_or(sources_free),
                },
                env,
                parser,
            )
        };
        #[cfg(feature = "f1r3lang-ddl")]
        let proc_visit_outputs = {
            use crate::rust::interpreter::compiler::theory_check;
            let received = term_variables
                .iter()
                .filter_map(|variable| {
                    Some(theory_check::Earlier {
                        variable: variable.clone(),
                        bound_at: body_env.get(&variable.name)?.source_span,
                    })
                })
                .collect();
            theory_check::within_a_receive(received, normalize_body)?
        };
        #[cfg(not(feature = "f1r3lang-ddl"))]
        let proc_visit_outputs = normalize_body()?;

        let bind_count = receive_binds_free_map.count_no_wildcards();

        let guard_par = guard_result.as_ref().map(|gr| gr.par.clone());
        // Each repeated hole adds `first == later` to the condition, in
        // front of the program's own `where`, in the same scope. The
        // condition is evaluated and priced as any other.
        #[cfg(feature = "f1r3lang-ddl")]
        let guard_par = {
            use models::rhoapi::expr::ExprInstance;
            use models::rhoapi::{EAnd, EEq, Expr};
            use models::rust::utils::new_boundvar_par;

            use crate::rust::interpreter::util::prepend_expr;

            let depth = scope_of_condition.depth() as i32;
            let expression = |instance: ExprInstance| {
                prepend_expr(
                    Par::default(),
                    Expr {
                        expr_instance: Some(instance),
                    },
                    depth,
                )
            };
            let mut condition: Option<Par> = None;
            for (first, later) in &hole_equalities {
                let variable = |name: &str| {
                    scope_of_condition.get(name).map(|bound| {
                        new_boundvar_par(
                            bound.index as i32,
                            models::create_bit_vector(&[bound.index]),
                            false,
                        )
                    })
                };
                let (Some(first), Some(later)) = (variable(first), variable(later)) else {
                    return Err(InterpreterError::BugFoundError(format!(
                        "repeated hole `{first}` is not in the scope of its receive's condition"
                    )));
                };
                let equal = expression(ExprInstance::EEqBody(EEq {
                    p1: Some(first),
                    p2: Some(later),
                }));
                condition = Some(match condition {
                    None => equal,
                    Some(so_far) => expression(ExprInstance::EAndBody(EAnd {
                        p1: Some(so_far),
                        p2: Some(equal),
                    })),
                });
            }
            match (condition, guard_par.or(where_guard)) {
                (Some(equalities), Some(written)) => {
                    Some(expression(ExprInstance::EAndBody(EAnd {
                        p1: Some(equalities),
                        p2: Some(written),
                    })))
                }
                (Some(equalities), None) => Some(equalities),
                (None, written) => written,
            }
        };
        let guard_locally_free = guard_par
            .as_ref()
            .map(|guard| guard.locally_free.clone())
            .unwrap_or_default();
        let guard_connective_used = guard_par
            .as_ref()
            .map(|guard| guard.connective_used)
            .unwrap_or(false);

        Ok(ProcVisitOutputs {
            par: input.par.clone().prepend_receive(Receive {
                binds: receive_binds,
                body: Some(proc_visit_outputs.clone().par),
                persistent,
                peek,
                bind_count: bind_count as i32,
                locally_free: {
                    union(
                        sources_locally_free,
                        union(
                            processed_patterns
                                .into_iter()
                                .map(|pattern| pattern.3)
                                .fold(Vec::new(), |locally_free1, locally_free2| {
                                    union(locally_free1, locally_free2)
                                }),
                            filter_and_adjust_bitset(
                                union(proc_visit_outputs.par.locally_free, guard_locally_free),
                                bind_count,
                            ),
                        ),
                    )
                },
                connective_used: sources_connective_used
                    || proc_visit_outputs.par.connective_used
                    || guard_connective_used,
                condition: guard_par,
            }),
            free_map: proc_visit_outputs.free_map,
        })
    }
}

// See rholang/src/test/scala/coop/rchain/rholang/interpreter/compiler/normalizer/ProcMatcherSpec.scala
#[cfg(test)]
mod tests {
    use models::create_bit_vector;
    use models::rhoapi::Receive;
    use models::rust::utils::{
        new_boundvar_par, new_elist_par, new_freevar_par, new_freevar_var, new_gint_par, new_send,
        new_send_par,
    };

    use super::*;
    use crate::rust::interpreter::compiler::compiler::Compiler;
    use crate::rust::interpreter::compiler::exports::BoundMapChain;

    fn inputs_span() -> ProcVisitInputs {
        ProcVisitInputs {
            par: Par::default(),
            bound_map_chain: BoundMapChain::new(),
            free_map: FreeMap::new(),
        }
    }

    #[test]
    fn p_input_should_handle_a_simple_receive() {
        // for ( x, y <- @Nil ) { x!(*y) }
        use rholang_parser::ast::{Bind, Names, SendType, Source};

        use crate::rust::interpreter::compiler::normalize::normalize_ann_proc;
        use crate::rust::interpreter::test_utils::par_builder_util::ParBuilderUtil;

        let (mut inputs_data, env) = (inputs_span(), HashMap::new());
        let parser = rholang_parser::RholangParser::new();

        // Create bind: x, y <- @Nil
        let nil_proc = ParBuilderUtil::create_ast_nil(&parser);
        let channel = ParBuilderUtil::create_ast_quote_name(nil_proc);

        let bind = Bind::Linear {
            lhs: Names {
                names: vec![
                    ParBuilderUtil::create_ast_name_var("x"),
                    ParBuilderUtil::create_ast_name_var("y"),
                ],
                remainder: None,
            },
            rhs: Source::Simple { name: channel },
        };

        // Create body: x!(*y)
        let x_channel = ParBuilderUtil::create_ast_name_var("x");
        let y_eval =
            ParBuilderUtil::create_ast_eval(ParBuilderUtil::create_ast_name_var("y"), &parser);
        let body =
            ParBuilderUtil::create_ast_send(x_channel, SendType::Single, vec![y_eval], &parser);

        // Create ForComprehension
        let for_comprehension =
            ParBuilderUtil::create_ast_for_comprehension(vec![vec![bind]], body, &parser);

        let result = normalize_ann_proc(&for_comprehension, inputs_data.clone(), &env, &parser);
        assert!(result.is_ok());

        let bind_count = 2;
        let expected_result = inputs_data.par.prepend_receive(Receive {
            binds: vec![ReceiveBind {
                patterns: vec![
                    new_freevar_par(0, Vec::new()),
                    new_freevar_par(1, Vec::new()),
                ],
                source: Some(Par::default()),
                remainder: None,
                free_count: 2,
                cost_signature: None,
            }],
            body: Some(new_send_par(
                new_boundvar_par(1, create_bit_vector(&[1]), false),
                vec![new_boundvar_par(0, create_bit_vector(&[0]), false)],
                false,
                create_bit_vector(&[0, 1]),
                false,
                create_bit_vector(&[0, 1]),
                false,
            )),
            persistent: false,
            peek: false,
            bind_count,
            locally_free: Vec::new(),
            connective_used: false,
            condition: None,
        });

        assert_eq!(result.clone().unwrap().par, expected_result);
        assert_eq!(result.unwrap().free_map, inputs_data.free_map);
    }

    #[test]
    fn p_input_should_handle_peek() {
        // for ( x, y <<- @Nil ) { x!(*y) }
        use crate::rust::interpreter::test_utils::par_builder_util::ParBuilderUtil;

        let result = ParBuilderUtil::mk_term(r#"for ( x, y <<- @Nil ) { x!(*y) }"#);

        assert!(
            result.is_ok(),
            "Failed to parse and normalize the Rholang code"
        );
        let normalized = result.unwrap();

        assert!(
            !normalized.receives.is_empty(),
            "Should have at least one receive"
        );
        assert!(
            normalized.receives[0].peek,
            "Peek should be true for <<- operator"
        );
    }

    #[test]
    fn p_input_should_bind_whole_list_to_the_list_remainder() {
        // for (@[...a] <- @0) { Nil }
        use rholang_parser::ast::{Bind, Id, Names, Source, Var};
        use rholang_parser::SourcePos;

        use crate::rust::interpreter::compiler::normalize::normalize_ann_proc;
        use crate::rust::interpreter::test_utils::par_builder_util::ParBuilderUtil;

        let (mut inputs_data, env) = (inputs_span(), HashMap::new());
        let parser = rholang_parser::RholangParser::new();

        // Create pattern: @[...a]
        let a_var = Var::Id(Id {
            name: "a",
            pos: SourcePos { line: 0, col: 0 },
        });
        let list_with_remainder =
            ParBuilderUtil::create_ast_list_remainder(Vec::new(), a_var, &parser);
        let pattern = ParBuilderUtil::create_ast_quote_name(list_with_remainder);

        // Create bind: @[...a] <- @Nil
        let nil_proc = ParBuilderUtil::create_ast_nil(&parser);
        let channel = ParBuilderUtil::create_ast_quote_name(nil_proc);

        let bind = Bind::Linear {
            lhs: Names {
                names: vec![pattern],
                remainder: None,
            },
            rhs: Source::Simple { name: channel },
        };

        // Create body: Nil
        let body = ParBuilderUtil::create_ast_nil(&parser);

        // Create ForComprehension
        let for_comprehension =
            ParBuilderUtil::create_ast_for_comprehension(vec![vec![bind]], body, &parser);

        let result = normalize_ann_proc(&for_comprehension, inputs_data.clone(), &env, &parser);
        assert!(result.is_ok());

        let bind_count = 1;
        let expected_result = inputs_data.par.prepend_receive(Receive {
            binds: vec![ReceiveBind {
                patterns: vec![new_elist_par(
                    Vec::new(),
                    Vec::new(),
                    true,
                    Some(new_freevar_var(0)),
                    Vec::new(),
                    true,
                )],
                source: Some(Par::default()),
                remainder: None,
                free_count: 1,
                cost_signature: None,
            }],
            body: Some(Par::default()),
            persistent: false,
            peek: false,
            bind_count,
            locally_free: Vec::new(),
            connective_used: false,
            condition: None,
        });

        assert_eq!(result.unwrap().par, expected_result);
    }

    #[test]
    fn p_input_should_handle_a_more_complicated_receive() {
        // for ( (x1, @y1) <- @Nil  & (x2, @y2) <- @1) { x1!(y2) | x2!(y1) }
        use rholang_parser::ast::{Bind, Names, SendType, Source};

        use crate::rust::interpreter::compiler::normalize::normalize_ann_proc;
        use crate::rust::interpreter::test_utils::par_builder_util::ParBuilderUtil;

        let (mut inputs_data, env) = (inputs_span(), HashMap::new());
        let parser = rholang_parser::RholangParser::new();

        // Create first bind: x1, @y1 <- @Nil
        let y1_eval =
            ParBuilderUtil::create_ast_eval(ParBuilderUtil::create_ast_name_var("y1"), &parser);
        let y1_pattern = ParBuilderUtil::create_ast_quote_name(y1_eval);
        let nil_proc = ParBuilderUtil::create_ast_nil(&parser);
        let nil_channel = ParBuilderUtil::create_ast_quote_name(nil_proc);

        let bind1 = Bind::Linear {
            lhs: Names {
                names: vec![ParBuilderUtil::create_ast_name_var("x1"), y1_pattern],
                remainder: None,
            },
            rhs: Source::Simple { name: nil_channel },
        };

        // Create second bind: x2, @y2 <- @1
        let y2_eval =
            ParBuilderUtil::create_ast_eval(ParBuilderUtil::create_ast_name_var("y2"), &parser);
        let y2_pattern = ParBuilderUtil::create_ast_quote_name(y2_eval);
        let one_proc = ParBuilderUtil::create_ast_long_literal(1, &parser);
        let one_channel = ParBuilderUtil::create_ast_quote_name(one_proc);

        let bind2 = Bind::Linear {
            lhs: Names {
                names: vec![ParBuilderUtil::create_ast_name_var("x2"), y2_pattern],
                remainder: None,
            },
            rhs: Source::Simple { name: one_channel },
        };

        // Create body: x1!(y2) | x2!(y1)
        let x1_channel = ParBuilderUtil::create_ast_name_var("x1");
        let y2_eval_send =
            ParBuilderUtil::create_ast_eval(ParBuilderUtil::create_ast_name_var("y2"), &parser);
        let send1 = ParBuilderUtil::create_ast_send(
            x1_channel,
            SendType::Single,
            vec![y2_eval_send],
            &parser,
        );

        let x2_channel = ParBuilderUtil::create_ast_name_var("x2");
        let y1_eval_send =
            ParBuilderUtil::create_ast_eval(ParBuilderUtil::create_ast_name_var("y1"), &parser);
        let send2 = ParBuilderUtil::create_ast_send(
            x2_channel,
            SendType::Single,
            vec![y1_eval_send],
            &parser,
        );

        let body = ParBuilderUtil::create_ast_par(send1, send2, &parser);

        // Create ForComprehension - Two separate receipt groups (for/; syntax)
        // With desugaring, this becomes nested for loops:
        //   for (x1, @y1 <- @Nil) { for (x2, @y2 <- @1) { x1!(y2) | x2!(y1) } }
        let for_comprehension = ParBuilderUtil::create_ast_for_comprehension(
            vec![vec![bind1], vec![bind2]],
            body,
            &parser,
        );

        let result = normalize_ann_proc(&for_comprehension, inputs_data.clone(), &env, &parser);
        assert!(result.is_ok(), "Normalization failed: {:?}", result.err());

        // Desugared form: for (x1, @y1 <- @Nil) { for (x2, @y2 <- @1) { x1!(y2) | x2!(y1) } }
        // Outer Receive: 1 bind (x1, @y1 <- @Nil), bind_count=2
        // Inner Receive: 1 bind (x2, @y2 <- @1), bind_count=2
        // Body: x1!(y2) | x2!(y1)
        //   BoundVar(0)=x2, BoundVar(1)=y2 (inner), BoundVar(2)=x1, BoundVar(3)=y1 (outer)
        let expected_result = inputs_data.par.prepend_receive(Receive {
            binds: vec![ReceiveBind {
                patterns: vec![
                    new_freevar_par(0, Vec::new()),
                    new_freevar_par(1, Vec::new()),
                ],
                source: Some(Par::default()),
                remainder: None,
                free_count: 2,
                cost_signature: None,
            }],
            body: Some({
                let mut inner_par = Par::default();
                inner_par.receives.push(Receive {
                    binds: vec![ReceiveBind {
                        patterns: vec![
                            new_freevar_par(0, Vec::new()),
                            new_freevar_par(1, Vec::new()),
                        ],
                        source: Some(new_gint_par(1, Vec::new(), false)),
                        remainder: None,
                        free_count: 2,
                        cost_signature: None,
                    }],
                    body: Some({
                        let mut par = Par::default().with_sends(vec![
                            new_send(
                                new_boundvar_par(1, create_bit_vector(&[1]), false),
                                vec![new_boundvar_par(2, create_bit_vector(&[2]), false)],
                                false,
                                create_bit_vector(&[1, 2]),
                                false,
                            ),
                            new_send(
                                new_boundvar_par(3, create_bit_vector(&[3]), false),
                                vec![new_boundvar_par(0, create_bit_vector(&[0]), false)],
                                false,
                                create_bit_vector(&[0, 3]),
                                false,
                            ),
                        ]);
                        par.locally_free = create_bit_vector(&[0, 1, 2, 3]);
                        par
                    }),
                    persistent: false,
                    peek: false,
                    bind_count: 2,
                    locally_free: create_bit_vector(&[0, 1]),
                    connective_used: false,
                    condition: None,
                });
                inner_par.locally_free = create_bit_vector(&[0, 1]);
                inner_par
            }),
            persistent: false,
            peek: false,
            bind_count: 2,
            locally_free: Vec::new(),
            connective_used: false,
            condition: None,
        });

        assert_eq!(result.unwrap().par, expected_result);
    }

    #[test]
    fn p_input_should_fail_if_a_free_variable_is_used_in_same_receipt_join() {
        // for ( (x1, @y1) <- @Nil  & (x2, @y1) <- @1) { Nil }
        // Uses & (single receipt with 2 binds = join), NOT ; (separate receipts).
        // Reusing y1 within the same join is an error.
        use rholang_parser::ast::{Bind, Names, Source};

        use crate::rust::interpreter::compiler::normalize::normalize_ann_proc;
        use crate::rust::interpreter::test_utils::par_builder_util::ParBuilderUtil;

        let parser = rholang_parser::RholangParser::new();

        let y1_eval =
            ParBuilderUtil::create_ast_eval(ParBuilderUtil::create_ast_name_var("y1"), &parser);
        let y1_pattern = ParBuilderUtil::create_ast_quote_name(y1_eval);
        let nil_proc = ParBuilderUtil::create_ast_nil(&parser);
        let nil_channel = ParBuilderUtil::create_ast_quote_name(nil_proc);

        let bind1 = Bind::Linear {
            lhs: Names {
                names: vec![ParBuilderUtil::create_ast_name_var("x1"), y1_pattern],
                remainder: None,
            },
            rhs: Source::Simple { name: nil_channel },
        };

        let y1_eval2 =
            ParBuilderUtil::create_ast_eval(ParBuilderUtil::create_ast_name_var("y1"), &parser);
        let y1_pattern2 = ParBuilderUtil::create_ast_quote_name(y1_eval2);
        let one_proc = ParBuilderUtil::create_ast_long_literal(1, &parser);
        let one_channel = ParBuilderUtil::create_ast_quote_name(one_proc);

        let bind2 = Bind::Linear {
            lhs: Names {
                names: vec![ParBuilderUtil::create_ast_name_var("x2"), y1_pattern2],
                remainder: None,
            },
            rhs: Source::Simple { name: one_channel },
        };

        let body = ParBuilderUtil::create_ast_nil(&parser);

        // Single receipt with 2 binds (& join) — NOT 2 receipt groups (;)
        let for_comprehension =
            ParBuilderUtil::create_ast_for_comprehension(vec![vec![bind1, bind2]], body, &parser);

        let result =
            normalize_ann_proc(&for_comprehension, inputs_span(), &HashMap::new(), &parser);
        assert!(result.is_err());
        assert!(matches!(
            result,
            Err(InterpreterError::UnexpectedReuseOfNameContextFree {
                var_name,
                first_use: _,
                second_use: _
            }) if var_name == "y1"
        ));
    }

    #[test]
    fn p_input_should_not_compile_when_connectives_are_used_in_the_channel() {
        // Test disjunction in channel
        let result1 = Compiler::source_to_adt(r#"for(x <- @{Nil \/ Nil}){ Nil }"#);
        assert!(result1.is_err());
        match result1 {
            Err(InterpreterError::TopLevelLogicalConnectivesNotAllowedError(msg)) => {
                assert!(msg.contains("\\/ (disjunction)"));
            }
            other => panic!(
                "Expected TopLevelLogicalConnectivesNotAllowedError, got: {:?}",
                other
            ),
        }

        // Test conjunction in channel
        let result2 = Compiler::source_to_adt(r#"for(x <- @{Nil /\ Nil}){ Nil }"#);
        assert!(result2.is_err());
        match result2 {
            Err(InterpreterError::TopLevelLogicalConnectivesNotAllowedError(msg)) => {
                assert!(msg.contains("/\\ (conjunction)"));
            }
            other => panic!(
                "Expected TopLevelLogicalConnectivesNotAllowedError, got: {:?}",
                other
            ),
        }

        // Test negation in channel
        let result3 = Compiler::source_to_adt(r#"for(x <- @{~Nil}){ Nil }"#);
        assert!(result3.is_err());
        match result3 {
            Err(InterpreterError::TopLevelLogicalConnectivesNotAllowedError(msg)) => {
                assert!(msg.contains("~ (negation)"));
            }
            other => panic!(
                "Expected TopLevelLogicalConnectivesNotAllowedError, got: {:?}",
                other
            ),
        }
    }

    #[test]
    fn p_input_should_not_compile_when_connectives_are_at_the_top_level_expression_in_the_body() {
        // Test conjunction in body
        let result1 = Compiler::source_to_adt(r#"for(x <- @Nil){ 1 /\ 2 }"#);
        assert!(result1.is_err());
        match result1 {
            Err(InterpreterError::TopLevelLogicalConnectivesNotAllowedError(msg)) => {
                assert!(msg.contains("/\\ (conjunction)"));
            }
            other => panic!(
                "Expected TopLevelLogicalConnectivesNotAllowedError, got: {:?}",
                other
            ),
        }

        // Test disjunction in body
        let result2 = Compiler::source_to_adt(r#"for(x <- @Nil){ 1 \/ 2 }"#);
        assert!(result2.is_err());
        match result2 {
            Err(InterpreterError::TopLevelLogicalConnectivesNotAllowedError(msg)) => {
                assert!(msg.contains("\\/ (disjunction)"));
            }
            other => panic!(
                "Expected TopLevelLogicalConnectivesNotAllowedError, got: {:?}",
                other
            ),
        }

        // Test negation in body
        let result3 = Compiler::source_to_adt(r#"for(x <- @Nil){ ~1 }"#);
        assert!(result3.is_err());
        match result3 {
            Err(InterpreterError::TopLevelLogicalConnectivesNotAllowedError(msg)) => {
                assert!(msg.contains("~ (negation)"));
            }
            other => panic!(
                "Expected TopLevelLogicalConnectivesNotAllowedError, got: {:?}",
                other
            ),
        }
    }

    #[test]
    fn p_input_should_not_compile_when_logical_or_or_not_is_used_in_pattern_of_receive() {
        // Test disjunction in pattern
        let result1 = Compiler::source_to_adt(r#"new x in { for(@{Nil \/ Nil} <- x) { Nil } }"#);
        assert!(result1.is_err());
        match result1 {
            Err(InterpreterError::PatternReceiveError(msg)) => {
                assert!(msg.contains("\\/ (disjunction)"));
            }
            other => panic!("Expected PatternReceiveError, got: {:?}", other),
        }

        // Test negation in pattern
        let result2 = Compiler::source_to_adt(r#"new x in { for(@{~Nil} <- x) { Nil } }"#);
        assert!(result2.is_err());
        match result2 {
            Err(InterpreterError::PatternReceiveError(msg)) => {
                assert!(msg.contains("~ (negation)"));
            }
            other => panic!("Expected PatternReceiveError, got: {:?}", other),
        }
    }

    #[test]
    fn p_input_should_compile_when_logical_and_is_used_in_pattern_of_receive() {
        // Test that conjunction in pattern is allowed
        let result1 = Compiler::source_to_adt(r#"new x in { for(@{Nil /\ Nil} <- x) { Nil } }"#);
        assert!(
            result1.is_ok(),
            "Conjunction in pattern should be allowed, but got error: {:?}",
            result1
        );
    }
}
