// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - trait SpatialMatcher

use std::cell::Cell;
use std::rc::Rc;

use models::rust::rholang::implicits::{single_expr, vector_par};
use models::rust::utils::*;
use shared::rust::stack::with_stack_headroom;

use super::exports::*;
use super::fold_match::FoldMatch;
use super::has_locally_free::HasLocallyFree;
use super::list_match::{aggregate_updates, ListMatch, Pattern};
use super::match_pars::match_pars;
use super::par_count::ParCount;
use super::sub_pars::sub_pars;
use crate::list_match;

list_match!(
    Par,
    (Par, Par),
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
    fn spatial_match(&mut self, target: T, pattern: P) -> Option<()>;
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
#[derive(Clone)]
pub struct SpatialMatcherContext {
    pub free_map: FreeMap,
    budget: StepBudget,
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
        }
    }

    /// Spends one step of the attempt's budget; `None` once it is spent.
    pub fn step(&self) -> Option<()> { self.budget.spend(1) }

    /// Matches `target` against `pattern` and hands back the bindings found.
    pub fn into_match_result(mut self, target: Par, pattern: Par) -> Option<FreeMap> {
        self.spatial_match(target, pattern).map(|_| self.free_map)
    }

    /// Borrowing variant used by hot `match` fall-through loops that would
    /// otherwise clone a possibly large scrutinee once per case before
    /// discovering the case did not match. The literal-pattern fast path
    /// (shared with `spatial_match<Par, Par>` at `pattern.connective_used ==
    /// false`) completes without any clone of `target`.
    pub fn match_result(mut self, target: &Par, pattern: Par) -> Option<FreeMap> {
        if !pattern.connective_used {
            return if match_pars(target, &pattern) {
                Some(self.free_map)
            } else {
                None
            };
        }
        self.spatial_match(target.clone(), pattern)
            .map(|_| self.free_map)
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - forTuple
impl SpatialMatcher<(Par, Par), (Par, Par)> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: (Par, Par), pattern: (Par, Par)) -> Option<()> {
        self.spatial_match(target.0, pattern.0)
            .and_then(|_| self.spatial_match(target.1, pattern.1))
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - connectiveMatcher
impl SpatialMatcher<Par, Connective> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: Par, pattern: Connective) -> Option<()> {
        match pattern.connective_instance {
            Some(ConnAndBody(connective_body)) => {
                connective_body.ps.into_iter().try_fold((), |_, p| {
                    let match_result = self.spatial_match(target.clone(), p);
                    match_result.map(|_| ())
                })
            }

            Some(ConnOrBody(connective_body)) => connective_body.ps.into_iter().find_map(|p| {
                let matches = self.free_map.clone();
                self.spatial_match(target.clone(), p)?;
                self.free_map = matches;
                Some(())
            }),

            Some(ConnNotBody(p)) => {
                // Check if there is a ConnOrBody inside the ConnNotBody
                let has_or_body = match &p {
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

            Some(ConnBool(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GBool(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnInt(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GInt(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnString(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GString(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnUri(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GUri(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnByteArray(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GByteArray(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnInt32(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GInt32(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnUint64(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GUint64(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnUint32(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GUint32(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnUint16(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GUint16(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnUint8(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GUint8(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnFloat64(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GDouble(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnFloat32(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GFloat32(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnBigInt(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GBigInt(_)),
                }) => Some(()),
                _ => None,
            },
            Some(ConnBigRat(_)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GBigRat(_)),
                }) => Some(()),
                _ => None,
            },

            Some(ConnFixedPointBody(body)) => match single_expr(&target) {
                Some(Expr {
                    expr_instance: Some(GFixedPoint(gfp)),
                }) => {
                    let scale_target = Par::default().with_exprs(vec![Expr {
                        expr_instance: Some(GInt(gfp.scale as i64)),
                    }]);
                    let scale_pattern = body.scale.unwrap_or_default();
                    self.spatial_match(scale_target, scale_pattern)
                }
                _ => None,
            },

            // CoC Phase 2c: `Type` matches any type-level value. Phase
            // 2d (typechecker) will refine this to "target typechecks to
            // Type". For now, match the universe constant, Pi types, and
            // base-type tokens as the inhabitants.
            Some(ConnType(_)) => match single_expr(&target) {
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
    fn spatial_match(&mut self, target: Par, pattern: Par) -> Option<()> {
        self.step()?;
        with_stack_headroom(|| self.spatial_match_par_level(target, pattern))
    }
}

impl SpatialMatcherContext {
    fn spatial_match_par_level(&mut self, target: Par, pattern: Par) -> Option<()> {
        if !pattern.connective_used {
            // guard(pattern == target)
            guard(match_pars(&target, &pattern))
        } else {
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

            let filtered_pattern = no_frees(&pattern);
            let pc = ParCount::new(&filtered_pattern);
            let min_rem = pc.clone();
            let max_rem = if wildcard || !var_level.is_none() {
                pc._max()
            } else {
                pc.clone()
            };

            let individual_bounds: Vec<(ParCount, ParCount)> = filtered_pattern
                .connectives
                .iter()
                .map(|con| pc.min_max_con(con.clone()))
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
            )> = filtered_pattern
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
                target: Par,
                labeled_connective: (Connective, (ParCount, ParCount), (ParCount, ParCount)),
            ) -> Option<Par> {
                let (con, bounds, remainders) = labeled_connective;

                let budget = s.budget.clone();
                let mut splits = sub_pars(
                    &target,
                    &bounds.0,
                    &bounds.1,
                    &remainders.0,
                    &remainders.1,
                    &budget,
                );
                while let Some(sub) = splits.next() {
                    s.step()?;
                    if s.spatial_match(sub, con.clone()).is_some() {
                        return splits.complement();
                    }
                }
                None
            }

            let remainder = connectives_with_bounds.iter().try_fold(
                target,
                |acc, &(connective, bounds1, bounds2)| {
                    match_connective_with_bounds(
                        self,
                        acc,
                        (connective.clone(), bounds1.clone(), bounds2.clone()),
                    )
                },
            )?;

            self.list_match_single_(
                remainder.sends,
                pattern.sends,
                &|p, s| p.with_sends(s),
                var_level,
                wildcard,
            )
            .and_then(|_| {
                self.list_match_single_(
                    remainder.receives,
                    pattern.receives,
                    &|p, s| p.with_receives(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.news,
                    pattern.news,
                    &|p, s| p.with_news(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.exprs,
                    no_frees_exprs(&pattern.exprs),
                    &|p, s| p.with_exprs(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.matches,
                    pattern.matches,
                    &|p, s| p.with_matches(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.bundles,
                    pattern.bundles,
                    &|p, s| p.with_bundles(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.unforgeables,
                    pattern.unforgeables,
                    &|p, s| p.with_unforgeables(s),
                    var_level,
                    wildcard,
                )
            })
            .and_then(|_| {
                self.list_match_single_(
                    remainder.cost_signed_terms,
                    pattern.cost_signed_terms,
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
                    remainder.use_blocks,
                    pattern.use_blocks,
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
                    remainder.cost_stacks,
                    pattern.cost_stacks,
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
}

impl SpatialMatcher<CostSignedTerm, CostSignedTerm> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: CostSignedTerm, pattern: CostSignedTerm) -> Option<()> {
        guard(target == pattern)
    }
}

impl SpatialMatcher<UseBlock, UseBlock> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: UseBlock, pattern: UseBlock) -> Option<()> {
        guard(target == pattern)
    }
}

impl SpatialMatcher<CostStack, CostStack> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: CostStack, pattern: CostStack) -> Option<()> {
        guard(target == pattern)
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - bundleSpatialMatcherInstance
// Apparently this code is never reached according to Scala code comment
impl SpatialMatcher<Bundle, Bundle> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: Bundle, pattern: Bundle) -> Option<()> {
        guard(pattern == target)
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - sendSpatialMatcherInstance
impl SpatialMatcher<Send, Send> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: Send, pattern: Send) -> Option<()> {
        let result =
            guard(target.persistent == pattern.persistent && target.params == pattern.params)
                .and_then(|_| self.spatial_match(target.chan.unwrap(), pattern.chan.unwrap()))
                .and_then(|_| self.fold_match(&target.data, &pattern.data, None));

        result.map(|_| ())
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - receiveSpatialMatcherInstance
impl SpatialMatcher<Receive, Receive> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: Receive, pattern: Receive) -> Option<()> {
        guard(target.persistent == pattern.persistent)
            .and_then(|_| self.list_match_single(target.binds, pattern.binds))
            .and_then(|_| self.spatial_match(target.body.unwrap(), pattern.body.unwrap()))
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - newSpatialMatcherInstance
impl SpatialMatcher<New, New> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: New, pattern: New) -> Option<()> {
        guard(target.bind_count == pattern.bind_count && target.space_types == pattern.space_types)
            .and_then(|_| self.spatial_match(target.p.unwrap(), pattern.p.unwrap()))
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - exprSpatialMatcherInstance
impl SpatialMatcher<Expr, Expr> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: Expr, pattern: Expr) -> Option<()> {
        match (target.expr_instance, pattern.expr_instance) {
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
                let matched_rem = self.fold_match(&tlist, &plist, rem.clone())?;

                match &rem {
                    Some(Var {
                        var_instance: Some(FreeVar(level)),
                    }) => {
                        self.free_map.insert(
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
            ) => self.fold_match(&tlist, &plist, None).map(|_| ()),

            (
                Some(ESetBody(ESet { ps: tlist, .. })),
                Some(ESetBody(ESet {
                    ps: plist,
                    remainder: ref rem,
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
                    tlist,
                    plist,
                    &merger,
                    remainder_var_opt.copied(),
                    is_wildcard,
                )
            }

            (
                Some(EMapBody(EMap { kvs: tkvs, .. })),
                Some(EMapBody(EMap {
                    kvs: pkvs,
                    remainder: ref rem,
                    ..
                })),
            ) => {
                let entries = |kvs: Vec<KeyValuePair>| -> Vec<(Par, Par)> {
                    kvs.into_iter()
                        .map(|kv| {
                            (
                                kv.key.expect("EMap entry has a key"),
                                kv.value.expect("EMap entry has a value"),
                            )
                        })
                        .collect()
                };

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

                let merger = |p: Par, r: Vec<(Par, Par)>| {
                    p.with_exprs(vec![new_emap_expr(
                        r.into_iter()
                            .map(|(k, v)| KeyValuePair {
                                key: Some(k),
                                value: Some(v),
                            })
                            .collect(),
                        Vec::new(),
                        false,
                        None,
                    )])
                };

                self.list_match_single_(
                    entries(tkvs),
                    entries(pkvs),
                    &merger,
                    remainder_var_opt.copied(),
                    is_wildcard,
                )
            }

            (Some(EVarBody(EVar { v: vp })), Some(EVarBody(EVar { v: vt }))) => guard(vp == vt),

            (Some(ENotBody(ENot { p: t })), Some(ENotBody(ENot { p }))) => {
                self.spatial_match(t.unwrap(), p.unwrap())
            }

            (Some(ENegBody(ENeg { p: t })), Some(ENegBody(ENeg { p }))) => {
                self.spatial_match(t.unwrap(), p.unwrap())
            }

            (Some(EMultBody(EMult { p1: t1, p2: t2 })), Some(EMultBody(EMult { p1, p2 }))) => self
                .spatial_match(t1.unwrap(), p1.unwrap())
                .and_then(|_| self.spatial_match(t2.unwrap(), p2.unwrap())),

            (Some(EDivBody(EDiv { p1: t1, p2: t2 })), Some(EDivBody(EDiv { p1, p2 }))) => self
                .spatial_match(t1.unwrap(), p1.unwrap())
                .and_then(|_| self.spatial_match(t2.unwrap(), p2.unwrap())),

            (Some(EModBody(EMod { p1: t1, p2: t2 })), Some(EModBody(EMod { p1, p2 }))) => self
                .spatial_match(t1.unwrap(), p1.unwrap())
                .and_then(|_| self.spatial_match(t2.unwrap(), p2.unwrap())),

            (
                Some(EPercentPercentBody(EPercentPercent { p1: t1, p2: t2 })),
                Some(EPercentPercentBody(EPercentPercent { p1, p2 })),
            ) => self
                .spatial_match(t1.unwrap(), p1.unwrap())
                .and_then(|_| self.spatial_match(t2.unwrap(), p2.unwrap())),

            (Some(EPlusBody(EPlus { p1: t1, p2: t2 })), Some(EPlusBody(EPlus { p1, p2 }))) => self
                .spatial_match(t1.unwrap(), p1.unwrap())
                .and_then(|_| self.spatial_match(t2.unwrap(), p2.unwrap())),

            (
                Some(EPlusPlusBody(EPlusPlus { p1: t1, p2: t2 })),
                Some(EPlusPlusBody(EPlusPlus { p1, p2 })),
            ) => self
                .spatial_match(t1.unwrap(), p1.unwrap())
                .and_then(|_| self.spatial_match(t2.unwrap(), p2.unwrap())),

            (
                Some(EMinusMinusBody(EMinusMinus { p1: t1, p2: t2 })),
                Some(EMinusMinusBody(EMinusMinus { p1, p2 })),
            ) => self
                .spatial_match(t1.unwrap(), p1.unwrap())
                .and_then(|_| self.spatial_match(t2.unwrap(), p2.unwrap())),

            (Some(EFreeBody(target)), Some(EFreeBody(pattern))) => guard(target == pattern),

            (Some(EParamsBody(target)), Some(EParamsBody(pattern))) => guard(target == pattern),

            _ => None,
        }
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - matchSpatialMatcherInstance
impl SpatialMatcher<Match, Match> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: Match, pattern: Match) -> Option<()> {
        let result = self
            .spatial_match(target.target.unwrap(), pattern.target.unwrap())
            .and_then(|_| self.fold_match(&target.cases, &pattern.cases, None));

        result.map(|_| ())
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - unfSpatialMatcherInstance
// Apparently this code is never reached according to Scala code comment
impl SpatialMatcher<GUnforgeable, GUnforgeable> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: GUnforgeable, pattern: GUnforgeable) -> Option<()> {
        match (target.unf_instance, pattern.unf_instance) {
            (Some(GPrivateBody(t)), Some(GPrivateBody(p))) => guard(t == p),
            (Some(GDeployerIdBody(t)), Some(GDeployerIdBody(p))) => guard(t == p),
            _ => None,
        }
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - receiveBindSpatialMatcherInstance
impl SpatialMatcher<ReceiveBind, ReceiveBind> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: ReceiveBind, pattern: ReceiveBind) -> Option<()> {
        guard(
            target.patterns == pattern.patterns
                && target.cost_signature == pattern.cost_signature
                && target.query_spec == pattern.query_spec,
        )
        .and_then(|_| self.spatial_match(target.source.unwrap(), pattern.source.unwrap()))
    }
}

// See rholang/src/main/scala/coop/rchain/rholang/interpreter/matcher/SpatialMatcher.scala - matchCaseSpatialMatcherInstance
impl SpatialMatcher<MatchCase, MatchCase> for SpatialMatcherContext {
    fn spatial_match(&mut self, target: MatchCase, pattern: MatchCase) -> Option<()> {
        guard(target.pattern == pattern.pattern)
            .and_then(|_| self.spatial_match(target.source.unwrap(), pattern.source.unwrap()))
    }
}

// This implementation for type 'KeyValuePair' is NOT on the Scala side
// Somewhere, somehow, on Scala side they are are just calling this logic
// Could be related to ParMap. See RhoTypes.proto and how they set custom types for fields
// impl SpatialMatcher<KeyValuePair, KeyValuePair> for SpatialMatcherContext {
//     fn spatial_match(&mut self, target: KeyValuePair, pattern: KeyValuePair) -> Option<()> {
//         self.spatial_match(target.key.unwrap(), pattern.key.unwrap())
//             .and_then(|_| self.spatial_match(target.value.unwrap(), pattern.value.unwrap()))
//     }
// }
