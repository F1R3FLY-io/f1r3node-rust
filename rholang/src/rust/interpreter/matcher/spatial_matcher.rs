// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - trait SpatialMatcher

use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

use models::rust::rholang::implicits::vector_par;
use models::rust::utils::*;
use shared::rust::stack::with_stack_headroom;

use super::exports::*;
use super::fold_match::FoldMatch;
use super::has_locally_free::HasLocallyFree;
use super::list_match::{ListMatch, Pattern};
use super::match_pars::match_pars;
use super::par_count::ParCount;
use super::sub_pars::sub_pars;
use crate::list_match;

list_match!(
    Par,
    KeyValuePair,
    Send,
    Receive,
    New,
    Expr,
    Match,
    Bundle,
    GUnforgeable,
    ReceiveBind,
    CostSignedTerm,
    UseBlock,
    CostStack
);

pub trait SpatialMatcher<T, P> {
    fn spatial_match(&mut self, target: &T, pattern: &P) -> Option<()>;
}

/// Steps every match attempt may take regardless of the size of its inputs.
/// The test suites and the genesis contracts all match within 256 plus one per
/// byte; these allow sixteen times that.
const BASE_MATCH_STEPS: usize = 4096;

/// Steps a match attempt may take per encoded byte of its target and pattern.
const MATCH_STEPS_PER_BYTE: usize = 16;

/// The steps left to a match attempt, shared by every copy of its context. A
/// step is a bounded unit of work: a pattern level, a bit or element a split
/// touches.
#[derive(Clone)]
pub struct StepBudget(Rc<(Cell<usize>, Cell<bool>)>);

impl StepBudget {
    pub fn new(steps: usize) -> Self { StepBudget(Rc::new((Cell::new(steps), Cell::new(false)))) }

    /// Spends `steps`; `None`, spending nothing, when fewer are left. Once a
    /// spend is refused every later one is too, so an attempt that ran out
    /// cannot go on to succeed through a cheaper alternative: whether it
    /// matches would then depend on the size of the budget.
    pub fn spend(&self, steps: usize) -> Option<()> {
        let (left, exhausted) = &*self.0;
        if exhausted.get() {
            return None;
        }
        match left.get().checked_sub(steps) {
            Some(remaining) => {
                left.set(remaining);
                Some(())
            }
            None => {
                exhausted.set(true);
                None
            }
        }
    }

    pub fn left(&self) -> usize { self.0 .0.get() }

    /// Whether a spend was refused for want of steps.
    pub fn exhausted(&self) -> bool { self.0 .1.get() }
}

/// Running out of steps ends the attempt as a failed match. Until then the
/// outcome depends only on the inputs, so a caller whose budget is not itself
/// a function of the inputs must treat running out as a failure, not a
/// non-match.
pub struct SpatialMatcherContext {
    pub free_map: FreeMap,
    budget: StepBudget,
    /// What each binding replaced, in the order in which they were made.
    replaced: Vec<(i32, Option<Box<Par>>)>,
}

impl SpatialMatcherContext {
    /// A context for matching inputs whose encodings total `input_bytes`.
    pub fn new(input_bytes: usize) -> Self {
        Self::with_budget(StepBudget::new(
            BASE_MATCH_STEPS + MATCH_STEPS_PER_BYTE * input_bytes,
        ))
    }

    pub fn with_budget(budget: StepBudget) -> Self {
        SpatialMatcherContext {
            free_map: new_free_map(),
            budget,
            replaced: Vec::new(),
        }
    }

    /// A context that goes on from this one without changing its bindings.
    fn branch(&self) -> Self {
        SpatialMatcherContext {
            free_map: self.free_map.clone(),
            budget: self.budget.clone(),
            replaced: Vec::new(),
        }
    }

    fn bind(&mut self, level: i32, value: Par) {
        let old = self.free_map.insert(level, value);
        self.replaced.push((level, old.map(Box::new)));
    }

    /// Takes back the bindings that were made since `replaced` had `length`
    /// entries.
    fn unbind(&mut self, length: usize) {
        while self.replaced.len() > length {
            match self.replaced.pop() {
                Some((level, Some(old))) => self.free_map.insert(level, *old),
                Some((level, None)) => self.free_map.remove(&level),
                None => None,
            };
        }
    }

    /// Spends one step of the attempt's budget; `None` once it is spent.
    pub fn step(&self) -> Option<()> { self.budget.spend(1) }

    /// Matches `target` against `pattern` and hands back the bindings found.
    pub fn into_match_result(mut self, target: Par, pattern: Par) -> Option<FreeMap> {
        self.spatial_match(&target, &pattern).map(|_| self.free_map)
    }

    /// Borrowing variant used by hot `match` fall-through loops. A literal
    /// pattern takes no step.
    pub fn match_result(mut self, target: &Par, pattern: &Par) -> Option<FreeMap> {
        if !pattern.connective_used {
            return if match_pars(target, pattern) {
                Some(self.free_map)
            } else {
                None
            };
        }
        self.spatial_match(target, pattern).map(|_| self.free_map)
    }
}

impl SpatialMatcher<KeyValuePair, KeyValuePair> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &KeyValuePair, pattern: &KeyValuePair) -> Option<()> {
        self.spatial_match(
            present(&target.key, "an EMap entry has a key"),
            present(&pattern.key, "an EMap entry has a key"),
        )?;
        self.spatial_match(
            present(&target.value, "an EMap entry has a value"),
            present(&pattern.value, "an EMap entry has a value"),
        )
    }
}

fn present<'a>(field: &'a Option<Par>, what: &str) -> &'a Par {
    field.as_ref().unwrap_or_else(|| panic!("{what}"))
}

/// The expression of a par that has one, as `single_expr` finds it.
fn only_expr(p: &Par) -> Option<&Expr> {
    match &p.exprs[..] {
        [expr]
            if p.sends.is_empty()
                && p.receives.is_empty()
                && p.news.is_empty()
                && p.matches.is_empty()
                && p.bundles.is_empty()
                && p.use_blocks.is_empty() =>
        {
            Some(expr)
        }
        _ => None,
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - connectiveMatcher
impl SpatialMatcher<Par, Connective> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &Par, pattern: &Connective) -> Option<()> {
        match &pattern.connective_instance {
            Some(ConnAndBody(connective_body)) => connective_body
                .ps
                .iter()
                .try_for_each(|p| self.spatial_match(target, p)),

            Some(ConnOrBody(connective_body)) => connective_body.ps.iter().find_map(|p| {
                let before = self.replaced.len();
                self.spatial_match(target, p)?;
                self.unbind(before);
                Some(())
            }),

            Some(ConnNotBody(p)) => {
                // Check if there is a ConnOrBody inside the ConnNotBody
                let has_or_body = match p {
                    Par { connectives, .. } => connectives
                        .iter()
                        .any(|c| matches!(c.connective_instance, Some(ConnOrBody(_)))),
                };

                if has_or_body {
                    // If there is a ConnOrBody inside, we need to handle it specially
                    let match_option = self.spatial_match(target, p);
                    match match_option {
                        Some(_) => None,  // If inner pattern matches, the negation fails
                        None => Some(()), // If inner pattern doesn't match, the negation succeeds
                    }
                } else {
                    // Regular negation handling
                    let match_option = self.spatial_match(target, p);
                    match match_option {
                        Some(_) => None,
                        None => Some(()),
                    }
                }
            }

            Some(VarRefBody(_)) => None,

            Some(ConnBool(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GBool(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnInt(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GInt(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnString(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GString(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnUri(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GUri(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnByteArray(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GByteArray(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnInt32(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GInt32(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnUint64(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GUint64(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnUint32(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GUint32(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnUint16(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GUint16(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnUint8(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GUint8(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnFloat64(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GDouble(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnFloat32(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GFloat32(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnBigInt(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GBigInt(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnBigRat(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GBigRat(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnFixedPointBody(body)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(GFixedPoint(gfp)),
                }) => {
                    let scale_target = Par::default().with_exprs(vec![Expr {
                        expr_instance: Some(GInt(gfp.scale as i64)),
                    }]);
                    match &body.scale {
                        Some(scale) => self.spatial_match(&scale_target, scale),
                        None => self.spatial_match(&scale_target, &Par::default()),
                    }
                }
                _ => None,
            },

            // CoC Phase 2c: `Type` matches any type-level value. Phase
            // 2d (typechecker) will refine this to "target typechecks to
            // Type". For now, match the universe constant, Pi types, and
            // base-type tokens as the inhabitants.
            Some(ConnType(_)) => match only_expr(target) {
                Some(Expr {
                    expr_instance: Some(EPiBody(_)),
                }) => Some(()),
                _ => match target.connectives.first() {
                    Some(c) => match &c.connective_instance {
                        Some(ConnBool(_))
                        | Some(ConnInt(_))
                        | Some(ConnString(_))
                        | Some(ConnUri(_))
                        | Some(ConnByteArray(_))
                        | Some(ConnType(_))
                        | Some(ConnInt32(_))
                        | Some(ConnUint64(_))
                        | Some(ConnUint32(_))
                        | Some(ConnUint16(_))
                        | Some(ConnUint8(_))
                        | Some(ConnFloat64(_))
                        | Some(ConnFloat32(_))
                        | Some(ConnBigInt(_))
                        | Some(ConnBigRat(_))
                        | Some(ConnFixedPointBody(_)) => Some(()),
                        _ => None,
                    },
                    None => None,
                },
            },

            None => None,
        }
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - parSpatialMatcher
impl SpatialMatcher<Par, Par> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &Par, pattern: &Par) -> Option<()> {
        self.step()?;
        with_stack_headroom(|| self.spatial_match_par_level(target, pattern))
    }
}

/// Whether the expression is a free variable or a wildcard.
pub(super) fn binds(expr: &Expr) -> bool {
    matches!(
        &expr.expr_instance,
        Some(EVarBody(EVar {
            v: Some(Var {
                var_instance: Some(FreeVar(_) | Wildcard(_)),
            }),
        }))
    )
}

/// The free variable or wildcard that is all there is in `pattern`.
fn only_var(pattern: &Par) -> Option<&VarInstance> {
    match &pattern.exprs[..] {
        [Expr {
            expr_instance:
                Some(EVarBody(EVar {
                    v:
                        Some(Var {
                            var_instance: Some(var @ (FreeVar(_) | Wildcard(_))),
                        }),
                })),
        }] if pattern.sends.is_empty()
            && pattern.receives.is_empty()
            && pattern.news.is_empty()
            && pattern.matches.is_empty()
            && pattern.unforgeables.is_empty()
            && pattern.bundles.is_empty()
            && pattern.connectives.is_empty()
            && pattern.cost_signed_terms.is_empty()
            && pattern.cost_stacks.is_empty()
            && pattern.use_blocks.is_empty() =>
        {
            Some(var)
        }
        _ => None,
    }
}

impl SpatialMatcherContext {
    fn spatial_match_par_level(&mut self, target: &Par, pattern: &Par) -> Option<()> {
        if !pattern.connective_used {
            // guard(pattern == target)
            guard(match_pars(target, pattern))
        } else {
            if let Some(var) = only_var(pattern) {
                return match var {
                    FreeVar(level) => self.bind_whole(target, *level),
                    _ => Some(()),
                };
            }

            let var_level: Option<i32> = pattern.exprs.iter().find_map(|expr| match expr {
                Expr {
                    expr_instance:
                        Some(EVarBody(EVar {
                            v:
                                Some(Var {
                                    var_instance: Some(FreeVar(level)),
                                }),
                        })),
                } => Some(*level),
                _ => None,
            });

            let wildcard: bool = pattern
                .exprs
                .iter()
                .find_map(|expr| match expr {
                    Expr {
                        expr_instance:
                            Some(EVarBody(EVar {
                                v:
                                    Some(Var {
                                        var_instance: Some(Wildcard(_)),
                                    }),
                            })),
                    } => Some(()),
                    _ => None,
                })
                .is_some();

            let pc = ParCount::without_frees(pattern);
            let min_rem = pc.clone();
            let max_rem = if wildcard || !var_level.is_none() {
                pc._max()
            } else {
                pc.clone()
            };

            let individual_bounds: Vec<(ParCount, ParCount)> = pattern
                .connectives
                .iter()
                .map(|con| pc.min_max_con(con))
                .collect();

            let mut remainder_bounds: Vec<(ParCount, ParCount)> = vec![(min_rem, max_rem)];
            for bounds in individual_bounds.iter().rev() {
                let last = remainder_bounds.last().unwrap();
                remainder_bounds.push((bounds.0.add(&last.0), bounds.1.add(&last.1)));
            }
            remainder_bounds.pop();
            remainder_bounds.reverse();

            let connectives_with_bounds: Vec<(
                &Connective,
                &(ParCount, ParCount),
                &(ParCount, ParCount),
            )> = pattern
                .connectives
                .iter()
                .zip(individual_bounds.iter())
                .zip(remainder_bounds.iter())
                .map(|((connective, individual_bound), remainder_bound)| {
                    (connective, individual_bound, remainder_bound)
                })
                .collect();

            fn match_connective_with_bounds(
                s: &mut SpatialMatcherContext,
                target: &Par,
                con: &Connective,
                bounds: &(ParCount, ParCount),
                remainders: &(ParCount, ParCount),
            ) -> Option<Par> {
                let budget = s.budget.clone();
                let mut splits = sub_pars(
                    target,
                    &bounds.0,
                    &bounds.1,
                    &remainders.0,
                    &remainders.1,
                    &budget,
                );
                while let Some(sub) = splits.next_sub() {
                    s.step()?;
                    if s.spatial_match(&*sub, con).is_some() {
                        return splits.complement();
                    }
                }
                None
            }

            let remainder = connectives_with_bounds.iter().try_fold(
                Cow::Borrowed(target),
                |acc, &(connective, bounds1, bounds2)| {
                    match_connective_with_bounds(self, &acc, connective, bounds1, bounds2)
                        .map(Cow::Owned)
                },
            )?;

            self.list_match_single_(
                remainder.sends.iter().collect(),
                pattern.sends.iter().collect(),
                &|p, s| p.with_sends(s),
                var_level,
                wildcard,
            )
            .and_then(|_| {
                self.list_match_single_(
                    remainder.receives.iter().collect(),
                    pattern.receives.iter().collect(),
                    &|p, s| p.with_receives(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.news.iter().collect(),
                    pattern.news.iter().collect(),
                    &|p, s| p.with_news(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.exprs.iter().collect(),
                    pattern.exprs.iter().filter(|expr| !binds(expr)).collect(),
                    &|p, s| p.with_exprs(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.matches.iter().collect(),
                    pattern.matches.iter().collect(),
                    &|p, s| p.with_matches(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.bundles.iter().collect(),
                    pattern.bundles.iter().collect(),
                    &|p, s| p.with_bundles(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.unforgeables.iter().collect(),
                    pattern.unforgeables.iter().collect(),
                    &|p, s| p.with_unforgeables(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.cost_signed_terms.iter().collect(),
                    pattern.cost_signed_terms.iter().collect(),
                    &|mut p, s| {
                        p.cost_signed_terms = s;
                        p
                    },
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.use_blocks.iter().collect(),
                    pattern.use_blocks.iter().collect(),
                    &|mut p, s| {
                        p.use_blocks = s;
                        p
                    },
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.cost_stacks.iter().collect(),
                    pattern.cost_stacks.iter().collect(),
                    &|mut p, s| {
                        p.cost_stacks = s;
                        p
                    },
                    var_level,
                    wildcard,
                )
            })
        }
    }

    /// Matches a variable alone: it takes each kind of term of the target, in
    /// the order in which the kinds are matched beside other patterns.
    fn bind_whole(&mut self, target: &Par, level: i32) -> Option<()> {
        let old = self.free_map.get(&level).cloned();
        let mut value = old.unwrap_or_else(|| vector_par(Vec::new(), false));
        let mut taken = 0;
        macro_rules! take {
            ($($kind:ident),*) => {
                $(
                    if target.$kind.iter().all(|t| t.locally_free(0).is_empty()) {
                        value.$kind = target.$kind.clone();
                        taken += 1;
                    } else {
                        if taken > 0 {
                            self.bind(level, value);
                        }
                        return None;
                    }
                )*
            };
        }
        take!(
            sends,
            receives,
            news,
            exprs,
            matches,
            bundles,
            unforgeables,
            cost_signed_terms,
            use_blocks,
            cost_stacks
        );
        self.bind(level, value);
        Some(())
    }
}

impl SpatialMatcher<CostSignedTerm, CostSignedTerm> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &CostSignedTerm, pattern: &CostSignedTerm) -> Option<()> {
        guard(target == pattern)
    }
}

impl SpatialMatcher<UseBlock, UseBlock> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &UseBlock, pattern: &UseBlock) -> Option<()> {
        guard(target == pattern)
    }
}

impl SpatialMatcher<CostStack, CostStack> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &CostStack, pattern: &CostStack) -> Option<()> {
        guard(target == pattern)
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - bundleSpatialMatcherInstance
// Apparently this code is never reached according to Scala code comment
impl SpatialMatcher<Bundle, Bundle> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &Bundle, pattern: &Bundle) -> Option<()> {
        guard(pattern == target)
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - sendSpatialMatcherInstance
impl SpatialMatcher<Send, Send> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &Send, pattern: &Send) -> Option<()> {
        let result =
            guard(target.persistent == pattern.persistent && target.params == pattern.params)
                .and_then(|_| {
                    self.spatial_match(
                        target.chan.as_ref().unwrap(),
                        pattern.chan.as_ref().unwrap(),
                    )
                })
                .and_then(|_| self.fold_match(&target.data, &pattern.data, None));

        result.map(|_| ())
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - receiveSpatialMatcherInstance
impl SpatialMatcher<Receive, Receive> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &Receive, pattern: &Receive) -> Option<()> {
        guard(target.persistent == pattern.persistent)
            .and_then(|_| {
                self.list_match_single(
                    target.binds.iter().collect(),
                    pattern.binds.iter().collect(),
                )
            })
            .and_then(|_| {
                self.spatial_match(
                    target.body.as_ref().unwrap(),
                    pattern.body.as_ref().unwrap(),
                )
            })
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - newSpatialMatcherInstance
impl SpatialMatcher<New, New> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &New, pattern: &New) -> Option<()> {
        guard(target.bind_count == pattern.bind_count && target.space_types == pattern.space_types)
            .and_then(|_| {
                self.spatial_match(target.p.as_ref().unwrap(), pattern.p.as_ref().unwrap())
            })
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - exprSpatialMatcherInstance
impl SpatialMatcher<Expr, Expr> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &Expr, pattern: &Expr) -> Option<()> {
        match (&target.expr_instance, &pattern.expr_instance) {
            (
                Some(EListBody(EList {
                    ps: tlist,
                    locally_free: _,
                    connective_used: _,
                    remainder: _,
                })),
                Some(EListBody(EList {
                    ps: plist,
                    locally_free: _,
                    connective_used: _,
                    remainder: rem,
                })),
            ) => {
                let matched_rem = self.fold_match(tlist, plist, rem.clone())?;

                match rem {
                    Some(Var {
                        var_instance: Some(FreeVar(level)),
                    }) => {
                        self.bind(
                            *level,
                            new_elist_par(matched_rem, Vec::new(), false, None, Vec::new(), false),
                        );
                        Some(())
                    }

                    _ => Some(()),
                }
            }

            (
                Some(ETupleBody(ETuple {
                    ps: tlist,
                    locally_free: _,
                    connective_used: _,
                })),
                Some(ETupleBody(ETuple {
                    ps: plist,
                    locally_free: _,
                    connective_used: _,
                })),
            ) => self.fold_match(tlist, plist, None).map(|_| ()),

            (
                Some(ESetBody(ESet { ps: tlist, .. })),
                Some(ESetBody(ESet {
                    ps: plist,
                    remainder: rem,
                    ..
                })),
            ) => {
                let is_wildcard = match rem {
                    Some(Var {
                        var_instance: Some(Wildcard(_)),
                    }) => true,
                    _ => false,
                };

                let remainder_var_opt = match rem {
                    Some(Var {
                        var_instance: Some(FreeVar(level)),
                    }) => Some(level),
                    _ => None,
                };

                let merger = |p: Par, r: Vec<Par>| {
                    p.with_exprs(vec![new_eset_expr(r, Vec::new(), false, None)])
                };

                self.list_match_single_(
                    tlist.iter().collect(),
                    plist.iter().collect(),
                    &merger,
                    remainder_var_opt.copied(),
                    is_wildcard,
                )
            }

            (
                Some(EMapBody(EMap { kvs: tkvs, .. })),
                Some(EMapBody(EMap {
                    kvs: pkvs,
                    remainder: rem,
                    ..
                })),
            ) => {
                let is_wildcard = match rem {
                    Some(Var {
                        var_instance: Some(Wildcard(_)),
                    }) => true,
                    _ => false,
                };

                let remainder_var_opt = match rem {
                    Some(Var {
                        var_instance: Some(FreeVar(level)),
                    }) => Some(level),
                    _ => None,
                };

                let merger = |p: Par, r: Vec<KeyValuePair>| {
                    p.with_exprs(vec![new_emap_expr(r, Vec::new(), false, None)])
                };

                self.list_match_single_(
                    tkvs.iter().collect(),
                    pkvs.iter().collect(),
                    &merger,
                    remainder_var_opt.copied(),
                    is_wildcard,
                )
            }

            (Some(EVarBody(EVar { v: vp })), Some(EVarBody(EVar { v: vt }))) => guard(vp == vt),

            (Some(ENotBody(ENot { p: t })), Some(ENotBody(ENot { p }))) => {
                self.spatial_match(t.as_ref().unwrap(), p.as_ref().unwrap())
            }

            (Some(ENegBody(ENeg { p: t })), Some(ENegBody(ENeg { p }))) => {
                self.spatial_match(t.as_ref().unwrap(), p.as_ref().unwrap())
            }

            (Some(EMultBody(EMult { p1: t1, p2: t2 })), Some(EMultBody(EMult { p1, p2 }))) => self
                .spatial_match(t1.as_ref().unwrap(), p1.as_ref().unwrap())
                .and_then(|_| self.spatial_match(t2.as_ref().unwrap(), p2.as_ref().unwrap())),

            (Some(EDivBody(EDiv { p1: t1, p2: t2 })), Some(EDivBody(EDiv { p1, p2 }))) => self
                .spatial_match(t1.as_ref().unwrap(), p1.as_ref().unwrap())
                .and_then(|_| self.spatial_match(t2.as_ref().unwrap(), p2.as_ref().unwrap())),

            (Some(EModBody(EMod { p1: t1, p2: t2 })), Some(EModBody(EMod { p1, p2 }))) => self
                .spatial_match(t1.as_ref().unwrap(), p1.as_ref().unwrap())
                .and_then(|_| self.spatial_match(t2.as_ref().unwrap(), p2.as_ref().unwrap())),

            (
                Some(EPercentPercentBody(EPercentPercent { p1: t1, p2: t2 })),
                Some(EPercentPercentBody(EPercentPercent { p1, p2 })),
            ) => self
                .spatial_match(t1.as_ref().unwrap(), p1.as_ref().unwrap())
                .and_then(|_| self.spatial_match(t2.as_ref().unwrap(), p2.as_ref().unwrap())),

            (Some(EPlusBody(EPlus { p1: t1, p2: t2 })), Some(EPlusBody(EPlus { p1, p2 }))) => self
                .spatial_match(t1.as_ref().unwrap(), p1.as_ref().unwrap())
                .and_then(|_| self.spatial_match(t2.as_ref().unwrap(), p2.as_ref().unwrap())),

            (
                Some(EPlusPlusBody(EPlusPlus { p1: t1, p2: t2 })),
                Some(EPlusPlusBody(EPlusPlus { p1, p2 })),
            ) => self
                .spatial_match(t1.as_ref().unwrap(), p1.as_ref().unwrap())
                .and_then(|_| self.spatial_match(t2.as_ref().unwrap(), p2.as_ref().unwrap())),

            (
                Some(EMinusMinusBody(EMinusMinus { p1: t1, p2: t2 })),
                Some(EMinusMinusBody(EMinusMinus { p1, p2 })),
            ) => self
                .spatial_match(t1.as_ref().unwrap(), p1.as_ref().unwrap())
                .and_then(|_| self.spatial_match(t2.as_ref().unwrap(), p2.as_ref().unwrap())),

            (Some(EFreeBody(target)), Some(EFreeBody(pattern))) => guard(target == pattern),

            (Some(EParamsBody(target)), Some(EParamsBody(pattern))) => guard(target == pattern),

            _ => None,
        }
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - matchSpatialMatcherInstance
impl SpatialMatcher<Match, Match> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &Match, pattern: &Match) -> Option<()> {
        let result = self
            .spatial_match(
                target.target.as_ref().unwrap(),
                pattern.target.as_ref().unwrap(),
            )
            .and_then(|_| self.fold_match(&target.cases, &pattern.cases, None));

        result.map(|_| ())
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - unfSpatialMatcherInstance
// Apparently this code is never reached according to Scala code comment
impl SpatialMatcher<GUnforgeable, GUnforgeable> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &GUnforgeable, pattern: &GUnforgeable) -> Option<()> {
        match (&target.unf_instance, &pattern.unf_instance) {
            (Some(GPrivateBody(t)), Some(GPrivateBody(p))) => guard(t == p),
            (Some(GDeployerIdBody(t)), Some(GDeployerIdBody(p))) => guard(t == p),
            _ => None,
        }
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - receiveBindSpatialMatcherInstance
impl SpatialMatcher<ReceiveBind, ReceiveBind> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &ReceiveBind, pattern: &ReceiveBind) -> Option<()> {
        guard(
            target.patterns == pattern.patterns
                && target.cost_signature == pattern.cost_signature
                && target.query_spec == pattern.query_spec,
        )
        .and_then(|_| {
            self.spatial_match(
                target.source.as_ref().unwrap(),
                pattern.source.as_ref().unwrap(),
            )
        })
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - matchCaseSpatialMatcherInstance
impl SpatialMatcher<MatchCase, MatchCase> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: &MatchCase, pattern: &MatchCase) -> Option<()> {
        guard(target.pattern == pattern.pattern).and_then(|_| {
            self.spatial_match(
                target.source.as_ref().unwrap(),
                pattern.source.as_ref().unwrap(),
            )
        })
    }
}
