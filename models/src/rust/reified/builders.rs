//! Builders of the Reified protobuf fields for the frontends.
//!
//! Each builder checks the syntax that a forged field could otherwise express, then emits the
//! canonical field. The `locally_free` and `connective_used` fields follow the normalizer: the
//! `push_` builders take the union and the disjunction of the values that they add, as
//! `prepend_expr` does. The frontend applies `validation::validate_param_value` to each literal
//! param value.

use super::encoding::{efree_message, ReifiedEncodeError};
use super::params::{collect_send_params, SendParam};
use super::query_spec::collect_query_params;
use super::validation::ReifiedSyntaxError;
use crate::rhoapi::expr::ExprInstance;
use crate::rhoapi::{EFree, Expr, New, Par, QuerySpec, SendParams, SpaceAnnotation, UseBlock};
use crate::rust::utils::union;

/// `use s { P }`: the use block of a `Par`.
pub fn use_block(space: Par, body: Par) -> UseBlock {
    UseBlock {
        space: Some(space),
        body: Some(body),
    }
}

/// `new x_1[: s_1], … in P` with at least one annotation: the `New` with its `space_types`.
///
/// `new` is the normalized `New`. `binder_annotations` holds one entry for each binder in
/// binding order: the plain binders in source order, then the URI binders. The annotations
/// are normalized in the scope outside the `new`. A URI binder takes no annotation.
pub fn new_space(
    new: New,
    binder_annotations: Vec<Option<Par>>,
) -> Result<New, ReifiedSyntaxError> {
    let binders = binder_annotations.len();
    let plain = match (
        usize::try_from(new.bind_count),
        binders.checked_sub(new.uri.len()),
    ) {
        (Ok(bind_count), Some(plain)) if bind_count == binders => plain,
        (Ok(_) | Err(_), Some(_) | None) => {
            return Err(ReifiedSyntaxError::AnnotationCount {
                annotations: binders,
                bind_count: new.bind_count,
                uris: new.uri.len(),
            })
        }
    };
    let mut annotations = binder_annotations;
    match annotations.get(plain..) {
        Some(uri_annotations) if uri_annotations.iter().any(Option::is_some) => {
            return Err(ReifiedSyntaxError::SpaceTypeOnUriBinding)
        }
        Some(_) | None => annotations.truncate(plain),
    }
    match annotations.iter().any(Option::is_some) {
        true => {}
        false => return Err(ReifiedEncodeError::NoAnnotation.into()),
    }
    let mut new = new;
    new.space_types = annotations
        .into_iter()
        .map(|space| SpaceAnnotation { space })
        .collect();
    for annotation in &new.space_types {
        if let Some(space) = &annotation.space {
            new.locally_free = union(new.locally_free, space.locally_free.clone());
        }
    }
    Ok(new)
}

/// `x!(d…; p…, k=v…)`: the `params` field of the send, or `None` when the send has no params.
/// `x!(a;)` thus builds the same term as `x!(a)`.
pub fn send_params(params: Vec<SendParam>) -> Result<Option<SendParams>, ReifiedSyntaxError> {
    let SendParams { positional, named } = collect_send_params(params)?;
    match (positional.is_empty(), named.is_empty()) {
        (true, true) => Ok(None),
        _ => Ok(Some(SendParams { positional, named })),
    }
}

/// `for (y <- ch ~ (q…; k=v…)) P`: the `query_spec` field of the bind. A bare `ch ~ e` has
/// the payload `[e]`.
pub fn query_spec(
    payload: Vec<Par>,
    params: Vec<SendParam>,
) -> Result<QuerySpec, ReifiedSyntaxError> {
    let named = collect_query_params(params)?;
    match (payload.is_empty(), named.is_empty()) {
        (true, true) => Err(ReifiedEncodeError::EmptyQuery.into()),
        _ => Ok(QuerySpec { payload, named }),
    }
}

/// `free Th(a…)`: the `EFree` message.
pub fn efree(name: &str, args: Vec<Par>) -> Result<EFree, ReifiedSyntaxError> {
    Ok(efree_message(name, args)?)
}

/// Adds a use block in front of the blocks of a process `Par`, with the flags of its space and
/// its body, as `prepend_expr` adds the flags of an expression.
pub fn push_use_block(par: Par, block: UseBlock) -> Par {
    let mut locally_free = par.locally_free;
    let mut connective_used = par.connective_used;
    for part in [block.space.as_ref(), block.body.as_ref()]
        .into_iter()
        .flatten()
    {
        locally_free = union(locally_free, part.locally_free.clone());
        connective_used = connective_used || part.connective_used;
    }
    let mut use_blocks = Vec::with_capacity(par.use_blocks.len() + 1);
    use_blocks.push(block);
    use_blocks.extend(par.use_blocks);
    Par {
        use_blocks,
        locally_free,
        connective_used,
        ..par
    }
}

/// Adds `free Th(a…)` in front of the expressions of a process `Par`, with the flags of its
/// arguments, as `prepend_expr` adds the flags of an expression.
pub fn push_free(par: Par, free: EFree) -> Par {
    let mut locally_free = par.locally_free;
    let mut connective_used = par.connective_used;
    for arg in &free.args {
        locally_free = union(locally_free, arg.locally_free.clone());
        connective_used = connective_used || arg.connective_used;
    }
    let mut exprs = Vec::with_capacity(par.exprs.len() + 1);
    exprs.push(Expr {
        expr_instance: Some(ExprInstance::EFreeBody(free)),
    });
    exprs.extend(par.exprs);
    Par {
        exprs,
        locally_free,
        connective_used,
        ..par
    }
}
