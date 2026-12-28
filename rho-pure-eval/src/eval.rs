use models::rhoapi::expr::ExprInstance;
use models::rhoapi::var::VarInstance;
use models::rhoapi::{
    EAnd, EEq, EGt, EGte, EList, ELt, ELte, EMinus, EMult, ENeg, ENeq, ENot, EOr, EPlus, ETuple,
    Expr, Par, Var,
};
use models::rust::par_map::ParMap;
use models::rust::par_map_type_mapper::ParMapTypeMapper;
use models::rust::par_set::ParSet;
use models::rust::par_set_type_mapper::ParSetTypeMapper;
use models::rust::sorted_par_hash_set::SortedParHashSet;
use models::rust::sorted_par_map::SortedParMap;

use crate::env::Env;
use crate::error::EvalError;
use crate::meter::{
    Collections, Matched, Meter, Operated, Operation, Order, Ordered, Unmetered, Work,
};

/// Evaluates the `exprs` slot of a Par against the given environment.
///
/// Process-level Par fields (sends, receives, news, matches, bundles,
/// unforgeables, connectives, conditionals) are preserved unchanged in
/// the returned Par. The `exprs` slot is replaced with the evaluated
/// values.
pub fn eval(par: &Par, env: &Env<Par>) -> Result<Par, EvalError> {
    eval_metered(par, env, &mut Unmetered)
}

pub fn eval_metered(par: &Par, env: &Env<Par>, meter: &mut dyn Meter) -> Result<Par, EvalError> {
    let mut acc = Par {
        sends: par.sends.clone(),
        receives: par.receives.clone(),
        news: par.news.clone(),
        matches: par.matches.clone(),
        unforgeables: par.unforgeables.clone(),
        bundles: par.bundles.clone(),
        connectives: par.connectives.clone(),
        conditionals: par.conditionals.clone(),
        exprs: Vec::new(),
        locally_free: par.locally_free.clone(),
        connective_used: par.connective_used,
        cost_signed_terms: par.cost_signed_terms.clone(),
        cost_stacks: par.cost_stacks.clone(),
    };

    for expr in &par.exprs {
        let evaled = eval_expr_to_par(expr, env, meter)?;
        acc = concatenate(acc, evaled);
    }

    Ok(acc)
}

fn concatenate(a: Par, b: Par) -> Par {
    Par {
        sends: [a.sends, b.sends].concat(),
        receives: [a.receives, b.receives].concat(),
        news: [a.news, b.news].concat(),
        exprs: [a.exprs, b.exprs].concat(),
        matches: [a.matches, b.matches].concat(),
        unforgeables: [a.unforgeables, b.unforgeables].concat(),
        bundles: [a.bundles, b.bundles].concat(),
        connectives: [a.connectives, b.connectives].concat(),
        conditionals: [a.conditionals, b.conditionals].concat(),
        locally_free: union_bytes(a.locally_free, b.locally_free),
        connective_used: a.connective_used || b.connective_used,
        cost_signed_terms: [a.cost_signed_terms, b.cost_signed_terms].concat(),
        cost_stacks: [a.cost_stacks, b.cost_stacks].concat(),
    }
}

fn union_bytes(mut a: Vec<u8>, b: Vec<u8>) -> Vec<u8> {
    if b.len() > a.len() {
        a.resize(b.len(), 0);
    }
    for (i, byte) in b.iter().enumerate() {
        a[i] |= byte;
    }
    a
}

fn eval_expr_to_par(expr: &Expr, env: &Env<Par>, meter: &mut dyn Meter) -> Result<Par, EvalError> {
    let instance = expr
        .expr_instance
        .as_ref()
        .ok_or(EvalError::MissingExprInstance)?;

    match instance {
        // Ground values - pass through.
        ExprInstance::GBool(_)
        | ExprInstance::GInt(_)
        | ExprInstance::GString(_)
        | ExprInstance::GUri(_)
        | ExprInstance::GByteArray(_)
        | ExprInstance::GDouble(_)
        | ExprInstance::GFloat32(_)
        | ExprInstance::GBigInt(_)
        | ExprInstance::GBigRat(_)
        | ExprInstance::GFixedPoint(_)
        | ExprInstance::GUint64(_)
        | ExprInstance::GInt32(_)
        | ExprInstance::GUint32(_)
        | ExprInstance::GUint16(_)
        | ExprInstance::GUint8(_) => Ok(par_with_expr(expr.clone())),

        // Collections - pass through unchanged. Their elements were
        // already values when the Par was constructed.
        ExprInstance::EListBody(_)
        | ExprInstance::ETupleBody(_)
        | ExprInstance::ESetBody(_)
        | ExprInstance::EMapBody(_)
            if meter.collections() == Collections::PassThrough =>
        {
            Ok(par_with_expr(expr.clone()))
        }

        ExprInstance::EListBody(list) => {
            meter.work(Work::Collection {
                elements: list.ps.len(),
            })?;
            let ps = eval_elements(&list.ps, env, meter)?;
            Ok(par_with_instance(ExprInstance::EListBody(EList {
                ps,
                locally_free: list.locally_free.clone(),
                connective_used: list.connective_used,
                remainder: None,
            })))
        }

        ExprInstance::ETupleBody(tuple) => {
            meter.work(Work::Collection {
                elements: tuple.ps.len(),
            })?;
            let ps = eval_elements(&tuple.ps, env, meter)?;
            Ok(par_with_instance(ExprInstance::ETupleBody(ETuple {
                ps,
                locally_free: tuple.locally_free.clone(),
                connective_used: tuple.connective_used,
            })))
        }

        ExprInstance::ESetBody(set) => {
            meter.work(Work::Collection {
                elements: set.ps.len(),
            })?;
            let ps = eval_elements(&set.ps, env, meter)?;
            if ps == set.ps {
                return Ok(par_with_expr(expr.clone()));
            }
            Ok(par_with_instance(ExprInstance::ESetBody(
                ParSetTypeMapper::par_set_to_eset(ParSet {
                    ps: SortedParHashSet::create_from_vec(ps),
                    connective_used: set.connective_used,
                    locally_free: set.locally_free.clone(),
                    remainder: set.remainder,
                }),
            )))
        }

        ExprInstance::EMapBody(map) => {
            meter.work(Work::Collection {
                elements: 2 * map.kvs.len(),
            })?;
            let mut entries = Vec::with_capacity(map.kvs.len());
            for kv in &map.kvs {
                let key = eval_metered(require_par(kv.key.as_ref())?, env, meter)?;
                let value = eval_metered(require_par(kv.value.as_ref())?, env, meter)?;
                entries.push((key, value));
            }
            let unchanged = entries.iter().zip(&map.kvs).all(|((key, value), kv)| {
                kv.key.as_ref() == Some(key) && kv.value.as_ref() == Some(value)
            });
            if unchanged {
                return Ok(par_with_expr(expr.clone()));
            }
            Ok(par_with_instance(ExprInstance::EMapBody(
                ParMapTypeMapper::par_map_to_emap(ParMap {
                    ps: SortedParMap::create_from_vec(entries),
                    connective_used: map.connective_used,
                    locally_free: map.locally_free.clone(),
                    remainder: map.remainder,
                }),
            )))
        }

        // Variable reference: look up in env, recurse on the result so
        // that any nested EVar / EOp gets resolved.
        ExprInstance::EVarBody(evar) => {
            let v = evar.v.as_ref().ok_or(EvalError::MissingExprInstance)?;
            let p = resolve_var(v, env)?;
            meter.work(Work::Variable(&p))?;
            eval_metered(&p, env, meter)
        }

        ExprInstance::ENotBody(ENot { p }) => {
            let inner = require_par(p.as_ref())?;
            let evaled = eval_metered(inner, env, meter)?;
            let v = single_expr_instance(&evaled)?;
            match v {
                ExprInstance::GBool(b) => Ok(par_with_bool(!b)),
                other => Err(operator_mismatch_unary("!", &other)),
            }
        }

        ExprInstance::ENegBody(ENeg { p }) => {
            let inner = require_par(p.as_ref())?;
            let evaled = eval_metered(inner, env, meter)?;
            let v = single_expr_instance(&evaled)?;
            match meter.negated(&v)? {
                Operated::Value(value) => return Ok(par_with_instance(value)),
                Operated::NotDefined => return Err(operator_mismatch_unary("-", &v)),
                Operated::NotProvided => {}
            }
            match v {
                ExprInstance::GInt(i) => i
                    .checked_neg()
                    .map(par_with_int)
                    .ok_or(EvalError::ArithmeticOverflow { op: "-" }),
                other => Err(operator_mismatch_unary("-", &other)),
            }
        }

        ExprInstance::EAndBody(EAnd { p1, p2 }) => bool_binop(
            "&&",
            p1.as_ref(),
            p2.as_ref(),
            env,
            meter,
            Work::And,
            |a, b| a && b,
        ),
        ExprInstance::EOrBody(EOr { p1, p2 }) => bool_binop(
            "||",
            p1.as_ref(),
            p2.as_ref(),
            env,
            meter,
            Work::Or,
            |a, b| a || b,
        ),

        ExprInstance::EEqBody(EEq { p1, p2 }) => {
            eq_binop(p1.as_ref(), p2.as_ref(), env, meter, true)
        }
        ExprInstance::ENeqBody(ENeq { p1, p2 }) => {
            eq_binop(p1.as_ref(), p2.as_ref(), env, meter, false)
        }

        ExprInstance::ELtBody(ELt { p1, p2 }) => {
            cmp_binop("<", Order::Lt, p1.as_ref(), p2.as_ref(), env, meter, |c| {
                c == -1
            })
        }
        ExprInstance::ELteBody(ELte { p1, p2 }) => cmp_binop(
            "<=",
            Order::Lte,
            p1.as_ref(),
            p2.as_ref(),
            env,
            meter,
            |c| c <= 0,
        ),
        ExprInstance::EGtBody(EGt { p1, p2 }) => {
            cmp_binop(">", Order::Gt, p1.as_ref(), p2.as_ref(), env, meter, |c| {
                c == 1
            })
        }
        ExprInstance::EGteBody(EGte { p1, p2 }) => cmp_binop(
            ">=",
            Order::Gte,
            p1.as_ref(),
            p2.as_ref(),
            env,
            meter,
            |c| c >= 0,
        ),

        ExprInstance::EPlusBody(EPlus { p1, p2 }) => {
            let (work, operation) = (Work::Sum, Operation::Sum);
            arithmetic(
                "+",
                (p1.as_ref(), p2.as_ref()),
                env,
                meter,
                work,
                operation,
                i64::checked_add,
            )
        }
        ExprInstance::EMinusBody(EMinus { p1, p2 }) => {
            let (work, operation) = (Work::Subtraction, Operation::Subtraction);
            arithmetic(
                "-",
                (p1.as_ref(), p2.as_ref()),
                env,
                meter,
                work,
                operation,
                i64::checked_sub,
            )
        }
        ExprInstance::EMultBody(EMult { p1, p2 }) => {
            let (work, operation) = (Work::Multiplication, Operation::Multiplication);
            arithmetic(
                "*",
                (p1.as_ref(), p2.as_ref()),
                env,
                meter,
                work,
                operation,
                i64::checked_mul,
            )
        }
        ExprInstance::EDivBody(models::rhoapi::EDiv { p1, p2 }) => {
            let (work, operation) = (Work::Division, Operation::Division);
            arithmetic(
                "/",
                (p1.as_ref(), p2.as_ref()),
                env,
                meter,
                work,
                operation,
                i64::checked_div,
            )
        }
        ExprInstance::EModBody(models::rhoapi::EMod { p1, p2 }) => {
            let (work, operation) = (Work::Modulo, Operation::Modulo);
            arithmetic(
                "%",
                (p1.as_ref(), p2.as_ref()),
                env,
                meter,
                work,
                operation,
                i64::checked_rem,
            )
        }

        // Stubs — supported in the full reducer but not here yet.
        ExprInstance::EMethodBody(_) => Err(EvalError::UnsupportedExpression {
            kind: "EMethodBody",
        }),
        ExprInstance::EMatchesBody(models::rhoapi::EMatches { target, pattern }) => {
            if !meter.concatenates()? {
                return Err(EvalError::UnsupportedExpression {
                    kind: "EMatchesBody",
                });
            }
            let value = eval_metered(require_par(target.as_ref())?, env, meter)?;
            match meter.matched(&value, require_par(pattern.as_ref())?)? {
                Matched::Holds(holds) => Ok(par_with_instance(ExprInstance::GBool(holds))),
                Matched::NotDefined | Matched::NotProvided => {
                    Err(EvalError::UnsupportedExpression {
                        kind: "EMatchesBody",
                    })
                }
            }
        }
        ExprInstance::EPercentPercentBody(models::rhoapi::EPercentPercent { p1, p2 }) => provided(
            "%%",
            "EPercentPercentBody",
            p1,
            p2,
            env,
            meter,
            Operation::Interpolation,
        ),
        ExprInstance::EPlusPlusBody(models::rhoapi::EPlusPlus { p1, p2 }) => {
            if !meter.concatenates()? {
                return Err(EvalError::UnsupportedExpression {
                    kind: "EPlusPlusBody",
                });
            }
            let v1 = single_expr_instance(&eval_metered(require_par(p1.as_ref())?, env, meter)?)?;
            let v2 = single_expr_instance(&eval_metered(require_par(p2.as_ref())?, env, meter)?)?;
            match meter.operated(Operation::Concatenation, &v1, &v2)? {
                Operated::Value(value) => Ok(par_with_instance(value)),
                Operated::NotDefined | Operated::NotProvided => {
                    Err(operator_mismatch_binary("++", &v1, &v2))
                }
            }
        }
        ExprInstance::EMinusMinusBody(models::rhoapi::EMinusMinus { p1, p2 }) => provided(
            "--",
            "EMinusMinusBody",
            p1,
            p2,
            env,
            meter,
            Operation::Difference,
        ),
        ExprInstance::EPathmapBody(_) => Err(EvalError::UnsupportedExpression {
            kind: "EPathmapBody",
        }),
        ExprInstance::EZipperBody(_) => Err(EvalError::UnsupportedExpression {
            kind: "EZipperBody",
        }),
        // CoC Phase 1a: pure-eval (used by match guards) does not reduce
        // lambdas or applications. Those are evaluated by the main
        // interpreter reducer. Phase 4 (type patterns) will revisit.
        ExprInstance::ELambdaBody(_) => Err(EvalError::UnsupportedExpression {
            kind: "ELambdaBody",
        }),
        ExprInstance::EAppBody(_) => Err(EvalError::UnsupportedExpression { kind: "EAppBody" }),
        // CoC Phase 2a: Pi types flow through pure-eval as opaque values
        // until the typechecker phase. Match guards that happen to have a
        // Pi in scope will error here.
        ExprInstance::EPiBody(_) => Err(EvalError::UnsupportedExpression { kind: "EPiBody" }),
    }
}

/// How many variable references evaluating `par` resolves. Each one clones
/// its bound value and walks it, so evaluation costs about this many times
/// the bound values' size, plus the size of `par`. Follows `eval`'s descent.
pub fn variable_references(par: &Par) -> usize {
    variable_references_with(par, Collections::PassThrough)
}

pub fn variable_references_with(par: &Par, collections: Collections) -> usize {
    par.exprs
        .iter()
        .map(|expr| expr_variable_references(expr, collections))
        .sum()
}

fn expr_variable_references(expr: &Expr, collections: Collections) -> usize {
    let within = |p: &Par| variable_references_with(p, collections);
    // An absent operand fails evaluation before anything is resolved.
    let operand = |p: &Option<Par>| p.as_ref().map_or(0, within);
    if collections == Collections::PassThrough
        && matches!(
            expr.expr_instance,
            Some(
                ExprInstance::EListBody(_)
                    | ExprInstance::ETupleBody(_)
                    | ExprInstance::ESetBody(_)
                    | ExprInstance::EMapBody(_)
            )
        )
    {
        return 0;
    }
    match expr.expr_instance.as_ref() {
        Some(ExprInstance::EVarBody(_)) => 1,
        Some(ExprInstance::ENotBody(ENot { p })) | Some(ExprInstance::ENegBody(ENeg { p })) => {
            operand(p)
        }
        Some(
            ExprInstance::EAndBody(EAnd { p1, p2 })
            | ExprInstance::EOrBody(EOr { p1, p2 })
            | ExprInstance::EEqBody(EEq { p1, p2 })
            | ExprInstance::ENeqBody(ENeq { p1, p2 })
            | ExprInstance::ELtBody(ELt { p1, p2 })
            | ExprInstance::ELteBody(ELte { p1, p2 })
            | ExprInstance::EGtBody(EGt { p1, p2 })
            | ExprInstance::EGteBody(EGte { p1, p2 })
            | ExprInstance::EPlusBody(EPlus { p1, p2 })
            | ExprInstance::EMinusBody(EMinus { p1, p2 })
            | ExprInstance::EMultBody(EMult { p1, p2 })
            | ExprInstance::EDivBody(models::rhoapi::EDiv { p1, p2 })
            | ExprInstance::EModBody(models::rhoapi::EMod { p1, p2 }),
        ) => operand(p1) + operand(p2),
        Some(ExprInstance::EPlusPlusBody(models::rhoapi::EPlusPlus { p1, p2 }))
            if collections == Collections::Evaluate =>
        {
            operand(p1) + operand(p2)
        }
        Some(ExprInstance::EMinusMinusBody(models::rhoapi::EMinusMinus { p1, p2 }))
            if collections == Collections::Evaluate =>
        {
            operand(p1) + operand(p2)
        }
        Some(ExprInstance::EPercentPercentBody(models::rhoapi::EPercentPercent { p1, p2 }))
            if collections == Collections::Evaluate =>
        {
            operand(p1) + operand(p2)
        }
        Some(ExprInstance::EMatchesBody(models::rhoapi::EMatches { target, .. }))
            if collections == Collections::Evaluate =>
        {
            operand(target)
        }
        Some(ExprInstance::EListBody(list)) => list.ps.iter().map(within).sum(),
        Some(ExprInstance::ETupleBody(tuple)) => tuple.ps.iter().map(within).sum(),
        Some(ExprInstance::ESetBody(set)) => set.ps.iter().map(within).sum(),
        Some(ExprInstance::EMapBody(map)) => map
            .kvs
            .iter()
            .map(|kv| operand(&kv.key) + operand(&kv.value))
            .sum(),
        _ => 0,
    }
}

fn eval_elements(
    elements: &[Par],
    env: &Env<Par>,
    meter: &mut dyn Meter,
) -> Result<Vec<Par>, EvalError> {
    elements
        .iter()
        .map(|element| eval_metered(element, env, meter))
        .collect()
}

fn par_with_instance(instance: ExprInstance) -> Par {
    par_with_expr(Expr {
        expr_instance: Some(instance),
    })
}

fn resolve_var(v: &Var, env: &Env<Par>) -> Result<Par, EvalError> {
    match v.var_instance.as_ref() {
        Some(VarInstance::BoundVar(idx)) => env
            .get(idx)
            .ok_or(EvalError::UnboundVariable { index: *idx }),
        Some(VarInstance::FreeVar(idx)) => Err(EvalError::UnboundVariable { index: *idx }),
        Some(VarInstance::Wildcard(_)) | None => Err(EvalError::MissingExprInstance),
    }
}

fn require_par(p: Option<&Par>) -> Result<&Par, EvalError> {
    p.ok_or(EvalError::MissingExprInstance)
}

fn par_with_expr(e: Expr) -> Par {
    Par {
        exprs: vec![e],
        ..Par::default()
    }
}

fn par_with_bool(b: bool) -> Par {
    par_with_expr(Expr {
        expr_instance: Some(ExprInstance::GBool(b)),
    })
}

fn par_with_int(i: i64) -> Par {
    par_with_expr(Expr {
        expr_instance: Some(ExprInstance::GInt(i)),
    })
}

/// Returns the single ExprInstance carried by `par` if it has exactly
/// one Expr and no other content. Mirrors the precondition that the
/// reducer's `eval_single_expr` upholds.
fn single_expr_instance(par: &Par) -> Result<ExprInstance, EvalError> {
    if !par.sends.is_empty()
        || !par.receives.is_empty()
        || !par.news.is_empty()
        || !par.matches.is_empty()
        || !par.bundles.is_empty()
        || !par.unforgeables.is_empty()
        || !par.connectives.is_empty()
        || !par.conditionals.is_empty()
        || !par.cost_signed_terms.is_empty()
        || !par.cost_stacks.is_empty()
        || par.exprs.len() != 1
    {
        return Err(EvalError::NotASingleValue {
            actual: Box::new(par.clone()),
        });
    }
    par.exprs[0]
        .expr_instance
        .clone()
        .ok_or(EvalError::MissingExprInstance)
}

fn bool_binop<F>(
    op: &'static str,
    p1: Option<&Par>,
    p2: Option<&Par>,
    env: &Env<Par>,
    meter: &mut dyn Meter,
    work: Work<'static>,
    f: F,
) -> Result<Par, EvalError>
where
    F: Fn(bool, bool) -> bool,
{
    let v1 = single_expr_instance(&eval_metered(require_par(p1)?, env, meter)?)?;
    let v2 = single_expr_instance(&eval_metered(require_par(p2)?, env, meter)?)?;
    match (&v1, &v2) {
        (ExprInstance::GBool(b1), ExprInstance::GBool(b2)) => {
            meter.work(work)?;
            Ok(par_with_bool(f(*b1, *b2)))
        }
        _ => Err(operator_mismatch_binary(op, &v1, &v2)),
    }
}

fn eq_binop(
    p1: Option<&Par>,
    p2: Option<&Par>,
    env: &Env<Par>,
    meter: &mut dyn Meter,
    expect_eq: bool,
) -> Result<Par, EvalError> {
    let lhs = eval_metered(require_par(p1)?, env, meter)?;
    let rhs = eval_metered(require_par(p2)?, env, meter)?;
    meter.work(Work::Equality {
        left: &lhs,
        right: &rhs,
    })?;
    // IEEE 754: any comparison involving NaN is false (so == is false and
    // != is true). Mirrors `par_contains_nan_double` in the full reducer.
    let not_a_number = par_contains_nan_double(&lhs) || par_contains_nan_double(&rhs);
    if not_a_number && meter.refuses_not_a_number() {
        return Err(EvalError::NotANumber {
            op: if expect_eq { "==" } else { "!=" },
        });
    }
    let eq = if not_a_number { false } else { lhs == rhs };
    Ok(par_with_bool(if expect_eq { eq } else { !eq }))
}

fn par_contains_nan_double(par: &Par) -> bool {
    use models::rhoapi::expr::ExprInstance::{
        EListBody, EMapBody, ESetBody, ETupleBody, GDouble, GFloat32,
    };
    par.exprs.iter().any(|e| match &e.expr_instance {
        Some(GDouble(bits)) => f64::from_bits(*bits).is_nan(),
        Some(GFloat32(bits)) => f32::from_bits(*bits).is_nan(),
        Some(EListBody(list)) => list.ps.iter().any(par_contains_nan_double),
        Some(ETupleBody(tuple)) => tuple.ps.iter().any(par_contains_nan_double),
        Some(ESetBody(set)) => set.ps.iter().any(par_contains_nan_double),
        Some(EMapBody(map)) => map.kvs.iter().any(|kv| {
            kv.key.as_ref().is_some_and(par_contains_nan_double)
                || kv.value.as_ref().is_some_and(par_contains_nan_double)
        }),
        _ => false,
    })
}

fn cmp_binop<F>(
    op: &'static str,
    order: Order,
    p1: Option<&Par>,
    p2: Option<&Par>,
    env: &Env<Par>,
    meter: &mut dyn Meter,
    interpret: F,
) -> Result<Par, EvalError>
where
    F: Fn(i64) -> bool,
{
    let v1 = single_expr_instance(&eval_metered(require_par(p1)?, env, meter)?)?;
    let v2 = single_expr_instance(&eval_metered(require_par(p2)?, env, meter)?)?;
    match meter.ordered(order, &v1, &v2)? {
        Ordered::Holds(holds) => return Ok(par_with_bool(holds)),
        Ordered::NotDefined => return Err(operator_mismatch_binary(op, &v1, &v2)),
        Ordered::NotProvided => {}
    }
    let order: i64 = match (&v1, &v2) {
        (ExprInstance::GInt(i1), ExprInstance::GInt(i2)) => {
            meter.work(Work::Comparison)?;
            i64::from(i1.cmp(i2) as i8)
        }
        (ExprInstance::GString(s1), ExprInstance::GString(s2)) => {
            meter.work(Work::StringComparison {
                left: s1.len(),
                right: s2.len(),
            })?;
            i64::from(s1.cmp(s2) as i8)
        }
        (ExprInstance::GBool(b1), ExprInstance::GBool(b2)) => {
            meter.work(Work::Comparison)?;
            i64::from(b1.cmp(b2) as i8)
        }
        _ => return Err(operator_mismatch_binary(op, &v1, &v2)),
    };
    Ok(par_with_bool(interpret(order)))
}

#[allow(clippy::too_many_arguments)]
fn provided(
    op: &'static str,
    kind: &'static str,
    p1: &Option<Par>,
    p2: &Option<Par>,
    env: &Env<Par>,
    meter: &mut dyn Meter,
    operation: Operation,
) -> Result<Par, EvalError> {
    if !meter.concatenates()? {
        return Err(EvalError::UnsupportedExpression { kind });
    }
    let v1 = single_expr_instance(&eval_metered(require_par(p1.as_ref())?, env, meter)?)?;
    let v2 = single_expr_instance(&eval_metered(require_par(p2.as_ref())?, env, meter)?)?;
    match meter.operated(operation, &v1, &v2)? {
        Operated::Value(value) => Ok(par_with_instance(value)),
        Operated::NotDefined | Operated::NotProvided => Err(operator_mismatch_binary(op, &v1, &v2)),
    }
}

fn arithmetic<F>(
    op: &'static str,
    (p1, p2): (Option<&Par>, Option<&Par>),
    env: &Env<Par>,
    meter: &mut dyn Meter,
    work: Work<'static>,
    operation: Operation,
    f: F,
) -> Result<Par, EvalError>
where
    F: Fn(i64, i64) -> Option<i64>,
{
    let v1 = single_expr_instance(&eval_metered(require_par(p1)?, env, meter)?)?;
    let v2 = single_expr_instance(&eval_metered(require_par(p2)?, env, meter)?)?;
    match meter.operated(operation, &v1, &v2)? {
        Operated::Value(value) => return Ok(par_with_instance(value)),
        Operated::NotDefined => return Err(operator_mismatch_binary(op, &v1, &v2)),
        Operated::NotProvided => {}
    }
    match (&v1, &v2) {
        (ExprInstance::GInt(i1), ExprInstance::GInt(i2)) => {
            meter.work(work)?;
            if *i2 == 0 && matches!(operation, Operation::Division | Operation::Modulo) {
                return Err(EvalError::DivisionByZero);
            }
            f(*i1, *i2)
                .map(par_with_int)
                .ok_or(EvalError::ArithmeticOverflow { op })
        }
        _ => Err(operator_mismatch_binary(op, &v1, &v2)),
    }
}

fn operator_mismatch_unary(op: &'static str, instance: &ExprInstance) -> EvalError {
    EvalError::OperatorTypeMismatch {
        op,
        left: type_name(instance).to_string(),
        right: None,
    }
}

fn operator_mismatch_binary(op: &'static str, a: &ExprInstance, b: &ExprInstance) -> EvalError {
    EvalError::OperatorTypeMismatch {
        op,
        left: type_name(a).to_string(),
        right: Some(type_name(b).to_string()),
    }
}

fn type_name(instance: &ExprInstance) -> &'static str {
    match instance {
        ExprInstance::GBool(_) => "Bool",
        ExprInstance::GInt(_) => "Int",
        ExprInstance::GUint64(_) => "UInt64",
        ExprInstance::GInt32(_) => "Int32",
        ExprInstance::GUint32(_) => "UInt32",
        ExprInstance::GUint16(_) => "UInt16",
        ExprInstance::GUint8(_) => "UInt8",
        ExprInstance::GBigInt(_) => "BigInt",
        ExprInstance::GBigRat(_) => "BigRat",
        ExprInstance::GFixedPoint(_) => "FixedPoint",
        ExprInstance::GString(_) => "String",
        ExprInstance::GUri(_) => "Uri",
        ExprInstance::GByteArray(_) => "ByteArray",
        ExprInstance::GDouble(_) => "Double",
        ExprInstance::GFloat32(_) => "Float32",
        ExprInstance::EListBody(_) => "List",
        ExprInstance::ETupleBody(_) => "Tuple",
        ExprInstance::ESetBody(_) => "Set",
        ExprInstance::EMapBody(_) => "Map",
        ExprInstance::EVarBody(_) => "EVar",
        _ => "Expr",
    }
}
