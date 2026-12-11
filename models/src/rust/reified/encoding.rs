//! The protobuf fields of the Reified RSpaces syntax (decision 112).
//!
//! | Source                          | Field                                             |
//! |---------------------------------|---------------------------------------------------|
//! | `use s { P }`                   | a `UseBlock` in `Par.use_blocks`                  |
//! | `new x : s, y in P`             | `New.space_types`, one entry per plain binder     |
//! | `x!(d…; p…, k=v…)`              | `Send.params`, a `SendParams`                     |
//! | `for (y <- ch ~ (q…; k=v…)) P`  | `ReceiveBind.query_spec`, a `QuerySpec`           |
//! | `free Th(a…)`                   | an `Expr` with the arm `EFreeBody`                |
//!
//! The reducer forwards the params of a send to a factory or a handle as a last data element
//! that holds the `Expr` arm `EParamsBody`. Only the reducer writes that arm.
//!
//! A decoder returns `Ok(None)` for a term without the field form of its position, and `Err`
//! for a field form that breaks an invariant of its construct. A field form has one encoding,
//! so a decoder compares nothing with a re-encoding of its result.

use std::collections::BTreeMap;
use std::fmt;

use super::validation::{is_param_key, is_theory_name, IdentifierPosition};
use crate::rhoapi::expr::ExprInstance;
use crate::rhoapi::g_unforgeable::UnfInstance;
use crate::rhoapi::{EFree, Expr, GPrivate, GUnforgeable, New, Par};
use crate::rust::utils::union;

/// The namespace tag of the Reified RSpaces names (plan decision 7).
pub const REIFIED_TAG: u8 = 0xE0;

/// The head of a marker tuple: the name `GPrivate([REIFIED_TAG, m])`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[repr(u8)]
pub enum Marker {
    /// `use s { P }`.
    Use = 0xD0,
    /// `new` with at least one space annotation.
    NewSpace = 0xD1,
    /// The params of a send.
    Params = 0xD2,
    /// The query of a receive bind.
    Query = 0xD3,
    /// `free Th(a…)`.
    Free = 0xD4,
}

impl Marker {
    /// Every marker, in id order.
    pub const ALL: [Marker; 5] = [
        Marker::Use,
        Marker::NewSpace,
        Marker::Params,
        Marker::Query,
        Marker::Free,
    ];

    /// The 2-byte id `[0xE0, m]` of the marker name.
    pub const fn id(self) -> [u8; 2] { [REIFIED_TAG, self as u8] }

    /// The number of tuple elements, the head included.
    pub const fn tuple_arity(self) -> usize {
        match self {
            Marker::Use | Marker::NewSpace | Marker::Params | Marker::Free => 3,
            Marker::Query => 4,
        }
    }

    /// The marker name: a `Par` with exactly one `GPrivate` that has the marker id.
    pub fn par(self) -> Par {
        Par {
            unforgeables: vec![GUnforgeable {
                unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                    id: self.id().to_vec(),
                })),
            }],
            ..Par::default()
        }
    }

    /// The marker with the id `id`. Only a 2-byte id with the Reified tag can match.
    pub fn from_id(id: &[u8]) -> Option<Marker> {
        match id {
            [REIFIED_TAG, index] => Marker::ALL
                .into_iter()
                .find(|marker| *marker as u8 == *index),
            _ => None,
        }
    }

    /// The marker name in diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Marker::Use => "USE",
            Marker::NewSpace => "NEWSPACE",
            Marker::Params => "PARAMS",
            Marker::Query => "QUERY",
            Marker::Free => "FREE",
        }
    }
}

impl fmt::Display for Marker {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}

/// `use s { P }`: `space` is the default space of the untagged names in `body`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UseBlock {
    pub space: Par,
    pub body: Par,
}

/// `new x_1[: s_1], … in P` with at least one annotation. Entry `i` of `annotations`
/// annotates plain binder `i` of `new`, in binding order; the URI binders have no entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewSpace {
    pub annotations: Vec<Option<Par>>,
    pub new: New,
}

pub use crate::rhoapi::{QuerySpec, SendParams};

/// `free Th(a…)`: a theory name and its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FreeTheory {
    pub name: String,
    pub args: Vec<Par>,
}

/// A Reified construct of any marker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReifiedConstruct {
    Use(UseBlock),
    NewSpace(NewSpace),
    Params(SendParams),
    Query(QuerySpec),
    Free(FreeTheory),
}

impl ReifiedConstruct {
    /// The marker of the construct.
    pub fn marker(&self) -> Marker {
        match self {
            ReifiedConstruct::Use(_) => Marker::Use,
            ReifiedConstruct::NewSpace(_) => Marker::NewSpace,
            ReifiedConstruct::Params(_) => Marker::Params,
            ReifiedConstruct::Query(_) => Marker::Query,
            ReifiedConstruct::Free(_) => Marker::Free,
        }
    }
}

/// A construct without a canonical encoding.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReifiedEncodeError {
    #[error("PARAMS needs a positional or a named param")]
    EmptyParams,
    #[error("QUERY needs a payload element or a named param")]
    EmptyQuery,
    #[error("NEWSPACE needs an annotated binder")]
    NoAnnotation,
    #[error(
        "NEWSPACE has {annotations} annotations for a New with {bind_count} binders and {uris} \
         URIs"
    )]
    AnnotationCount {
        annotations: usize,
        bind_count: i32,
        uris: usize,
    },
    #[error("{name:?} is not a valid {position}")]
    InvalidIdentifier {
        name: String,
        position: IdentifierPosition,
    },
}

/// The element kind that a decoder expects at a tuple index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExpectedElement {
    /// The USE or the NEWSPACE marker name.
    ProcessMarker,
    /// A `Par` that is exactly one list.
    List,
    /// A `Par` that is exactly one map.
    Map,
    /// A `Par` that is exactly one string.
    String,
}

impl fmt::Display for ExpectedElement {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            ExpectedElement::ProcessMarker => "the USE or the NEWSPACE marker",
            ExpectedElement::List => "a list",
            ExpectedElement::Map => "a map",
            ExpectedElement::String => "a string",
        })
    }
}

/// A term with a marker head that is not the canonical encoding of a construct.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReifiedDecodeError {
    #[error("the {marker} tuple has {actual} elements instead of {expected}")]
    WrongArity {
        marker: Marker,
        expected: usize,
        actual: usize,
    },
    #[error("tuple element {index} is not {expected}")]
    ElementKind {
        index: usize,
        expected: ExpectedElement,
    },
    #[error("tuple element {index} has a remainder")]
    Remainder { index: usize },
    #[error("a named param has a key that is not a string")]
    NonStringKey,
    #[error("{name:?} is not a valid {position}")]
    InvalidIdentifier {
        name: String,
        position: IdentifierPosition,
    },
    #[error("annotation {binder} is neither [] nor [s]")]
    AnnotationShape { binder: usize },
    #[error(
        "NEWSPACE has {annotations} annotations for a New with {bind_count} binders and {uris} \
         URIs"
    )]
    AnnotationCount {
        annotations: usize,
        bind_count: i32,
        uris: usize,
    },
    #[error("the {marker} tuple holds an erased empty form")]
    EmptyCanonicalForm { marker: Marker },
    #[error("NEWSPACE element 2 is not a Par with exactly one New")]
    NotSoleNew,
    #[error("the {marker} tuple is not the canonical encoding of its construct")]
    NonCanonical { marker: Marker },
}

/// The one component of a `Par` that holds nothing else. The bit sets do not count.
enum SoleComponent<'a> {
    Expr(&'a ExprInstance),
    Other,
}

fn sole_component(par: &Par) -> SoleComponent<'_> {
    let Par {
        sends,
        receives,
        news,
        exprs,
        matches,
        unforgeables,
        bundles,
        connectives,
        conditionals,
        locally_free: _,
        connective_used: _,
        cost_signed_terms,
        cost_stacks,
        use_blocks,
    } = par;
    let structural = sends.is_empty()
        && receives.is_empty()
        && matches.is_empty()
        && bundles.is_empty()
        && connectives.is_empty()
        && conditionals.is_empty()
        && cost_signed_terms.is_empty()
        && use_blocks.is_empty()
        && cost_stacks.is_empty();
    match (
        structural,
        exprs.as_slice(),
        unforgeables.as_slice(),
        news.as_slice(),
    ) {
        (
            true,
            [Expr {
                expr_instance: Some(instance),
            }],
            [],
            [],
        ) => SoleComponent::Expr(instance),
        _ => SoleComponent::Other,
    }
}

/// The expression of a `Par` that holds exactly one expression and nothing else.
pub(crate) fn sole_expr(par: &Par) -> Option<&ExprInstance> {
    match sole_component(par) {
        SoleComponent::Expr(instance) => Some(instance),
        SoleComponent::Other => None,
    }
}

/// True when `name` is a token of the grammar rule `var`:
/// `[a-zA-Z][a-zA-Z0-9_']*` or `_[a-zA-Z0-9_']+`.
pub fn is_identifier(name: &str) -> bool {
    match name.as_bytes() {
        [first, rest @ ..] if first.is_ascii_alphabetic() => {
            rest.iter().all(|byte| is_identifier_tail(*byte))
        }
        [b'_', rest @ ..] => !rest.is_empty() && rest.iter().all(|byte| is_identifier_tail(*byte)),
        _ => false,
    }
}

fn is_identifier_tail(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'\''
}

/// The `locally_free` union and the `connective_used` disjunction of `pars`, as the
/// collection normalizer computes them.
fn bits_of(pars: &[Par]) -> (Vec<u8>, bool) {
    pars.iter().fold(
        (Vec::new(), false),
        |(locally_free, connective_used), par| {
            (
                union(locally_free, par.locally_free.clone()),
                connective_used || par.connective_used,
            )
        },
    )
}

/// A `Par` that holds exactly one expression, as `prepend_expr` builds it.
fn expr_par(instance: ExprInstance, locally_free: Vec<u8>, connective_used: bool) -> Par {
    Par {
        exprs: vec![Expr {
            expr_instance: Some(instance),
        }],
        locally_free,
        connective_used,
        ..Par::default()
    }
}

fn annotation_count_matches(annotations: usize, new: &New) -> bool {
    match (
        usize::try_from(new.bind_count),
        annotations.checked_add(new.uri.len()),
    ) {
        (Ok(binders), Some(slots)) => binders == slots,
        (Ok(_), None) | (Err(_), Some(_) | None) => false,
    }
}

fn check_keys(named: &BTreeMap<String, Par>) -> Result<(), ReifiedEncodeError> {
    match named.keys().find(|key| !is_param_key(key)) {
        Some(key) => Err(ReifiedEncodeError::InvalidIdentifier {
            name: key.clone(),
            position: IdentifierPosition::ParamKey,
        }),
        None => Ok(()),
    }
}

/// The trailing data element of a send. A send without params has none.
pub fn encode_params(params: &SendParams) -> Result<Option<Par>, ReifiedEncodeError> {
    if params.positional.is_empty() && params.named.is_empty() {
        return Ok(None);
    }
    check_keys(&params.named)?;
    let (locally_free, connective_used) =
        params.positional.iter().chain(params.named.values()).fold(
            (Vec::new(), false),
            |(locally_free, connective_used), value| {
                (
                    union(locally_free, value.locally_free.clone()),
                    connective_used || value.connective_used,
                )
            },
        );
    Ok(Some(expr_par(
        ExprInstance::EParamsBody(params.clone()),
        locally_free,
        connective_used,
    )))
}

/// The `EFree` message with the theory `name`. `builders::efree` and `encode_free` share it.
pub(crate) fn efree_message(name: &str, args: Vec<Par>) -> Result<EFree, ReifiedEncodeError> {
    match is_theory_name(name) {
        true => Ok(EFree {
            theory: name.to_owned(),
            args,
        }),
        false => Err(ReifiedEncodeError::InvalidIdentifier {
            name: name.to_owned(),
            position: IdentifierPosition::TheoryName,
        }),
    }
}

/// The value of `free Th(a…)`.
pub fn encode_free(theory: &FreeTheory) -> Result<Par, ReifiedEncodeError> {
    let free = efree_message(&theory.name, theory.args.clone())?;
    let (locally_free, connective_used) = bits_of(&free.args);
    Ok(expr_par(
        ExprInstance::EFreeBody(free),
        locally_free,
        connective_used,
    ))
}

/// Decodes a use block of `Par.use_blocks`. The space and the body must both be present.
pub fn decode_use_block(block: &crate::rhoapi::UseBlock) -> Result<UseBlock, ReifiedDecodeError> {
    match (block.space.as_ref(), block.body.as_ref()) {
        (Some(space), Some(body)) => Ok(UseBlock {
            space: space.clone(),
            body: body.clone(),
        }),
        _ => Err(ReifiedDecodeError::NonCanonical {
            marker: Marker::Use,
        }),
    }
}

/// Decodes the annotations of `new`. The `New` of the result has no `space_types`.
pub fn decode_new_space(new: &New) -> Result<NewSpace, ReifiedDecodeError> {
    match annotation_count_matches(new.space_types.len(), new) {
        true => {}
        false => {
            return Err(ReifiedDecodeError::AnnotationCount {
                annotations: new.space_types.len(),
                bind_count: new.bind_count,
                uris: new.uri.len(),
            })
        }
    }
    let annotations: Vec<Option<Par>> = new
        .space_types
        .iter()
        .map(|annotation| annotation.space.clone())
        .collect();
    match annotations.iter().any(Option::is_some) {
        true => {}
        false => {
            return Err(ReifiedDecodeError::EmptyCanonicalForm {
                marker: Marker::NewSpace,
            })
        }
    }
    let mut plain_new = new.clone();
    plain_new.space_types.clear();
    Ok(NewSpace {
        annotations,
        new: plain_new,
    })
}

fn check_param_keys(named: &BTreeMap<String, Par>) -> Result<(), ReifiedDecodeError> {
    match named.keys().find(|key| !is_param_key(key)) {
        Some(key) => Err(ReifiedDecodeError::InvalidIdentifier {
            name: key.clone(),
            position: IdentifierPosition::ParamKey,
        }),
        None => Ok(()),
    }
}

/// Checks the invariants of the params of a send: at least one param, and valid param keys.
pub fn check_send_params(params: &SendParams) -> Result<(), ReifiedDecodeError> {
    match (params.positional.is_empty(), params.named.is_empty()) {
        (true, true) => Err(ReifiedDecodeError::EmptyCanonicalForm {
            marker: Marker::Params,
        }),
        _ => check_param_keys(&params.named),
    }
}

/// Checks the invariants of the query of a bind: a payload or a named param, and valid keys.
pub fn check_query_spec(query: &QuerySpec) -> Result<(), ReifiedDecodeError> {
    match (query.payload.is_empty(), query.named.is_empty()) {
        (true, true) => Err(ReifiedDecodeError::EmptyCanonicalForm {
            marker: Marker::Query,
        }),
        _ => check_param_keys(&query.named),
    }
}

fn decode_free_expr(free: &EFree) -> Result<FreeTheory, ReifiedDecodeError> {
    match is_theory_name(&free.theory) {
        true => Ok(FreeTheory {
            name: free.theory.clone(),
            args: free.args.clone(),
        }),
        false => Err(ReifiedDecodeError::InvalidIdentifier {
            name: free.theory.clone(),
            position: IdentifierPosition::TheoryName,
        }),
    }
}

/// Decodes the params of a send from its last data element (hook H3).
pub fn split_trailing_params(data: &[Par]) -> Result<Option<SendParams>, ReifiedDecodeError> {
    let Some(last) = data.last() else {
        return Ok(None);
    };
    match sole_expr(last) {
        Some(ExprInstance::EParamsBody(params)) => {
            check_send_params(params)?;
            Ok(Some(params.clone()))
        }
        _ => Ok(None),
    }
}

/// Decodes the value of `free Th(a…)`, which the P4 factories read.
pub fn decode_free_value(value: &Par) -> Result<Option<FreeTheory>, ReifiedDecodeError> {
    match sole_expr(value) {
        Some(ExprInstance::EFreeBody(free)) => decode_free_expr(free).map(Some),
        _ => Ok(None),
    }
}
