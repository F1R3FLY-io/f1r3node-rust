use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use models::rhoapi::Par;
use rholang_parser::ast::AnnProc;
use rholang_parser::{RholangParser, SourceSpan};

use super::exports::{BoundMapChain, FreeMap, ProcVisitInputs};
use super::normalize::{at_nesting, nesting, normalize_ann_proc_in_place, VarSort};
use super::normalizer::cost_accounting::elaborate::{self, Elaboration};
use super::sort_check::{self, Notes};
use super::threads;
use crate::rust::interpreter::errors::InterpreterError;

const ROUNDS: usize = 4;

type Normalized = Result<(Vec<Par>, FreeMap<VarSort>), InterpreterError>;

struct Carried {
    nesting: (usize, usize),
    elaboration: Option<Elaboration>,
    notes: Notes,
    #[cfg(feature = "f1r3lang-ddl")]
    theory: super::theory_check::Carried,
}

struct Effects {
    settled: Vec<SourceSpan>,
    #[cfg(feature = "f1r3lang-ddl")]
    theory: super::theory_check::Effects,
}

fn carry() -> Option<Carried> {
    #[cfg(feature = "f1r3lang-ddl")]
    if super::where_check::a_condition_is_lowered() {
        return None;
    }
    Some(Carried {
        nesting: nesting(),
        elaboration: elaborate::current(),
        notes: sort_check::carry_notes(),
        #[cfg(feature = "f1r3lang-ddl")]
        theory: super::theory_check::carry()?,
    })
}

fn carried<R>(carried: &Carried, f: impl FnOnce() -> R) -> (R, Effects) {
    let within = || {
        threads::with(1, || {
            elaborate::within(carried.elaboration.clone(), || {
                at_nesting(carried.nesting, || {
                    sort_check::with_carried_notes(carried.notes.clone(), f)
                })
            })
        })
    };
    #[cfg(feature = "f1r3lang-ddl")]
    let ((result, settled), theory) = super::theory_check::carried(&carried.theory, within);
    #[cfg(not(feature = "f1r3lang-ddl"))]
    let (result, settled) = within();
    (
        result,
        Effects {
            settled,
            #[cfg(feature = "f1r3lang-ddl")]
            theory,
        },
    )
}

fn in_turn<'ast>(
    procs: &[&AnnProc<'ast>],
    bound_map_chain: &BoundMapChain<VarSort>,
    mut free_map: FreeMap<VarSort>,
    env: &HashMap<String, Par>,
    parser: &'ast RholangParser<'ast>,
) -> Normalized {
    let mut normalized = Vec::with_capacity(procs.len());
    for proc in procs {
        let result = normalize_ann_proc_in_place(
            proc,
            ProcVisitInputs {
                par: Par::default(),
                free_map,
                bound_map_chain: bound_map_chain.clone(),
            },
            env,
            parser,
        )?;
        normalized.push(result.par);
        free_map = result.free_map;
    }
    Ok((normalized, free_map))
}

pub(super) fn branches<'ast>(
    procs: &[&'ast AnnProc<'ast>],
    bound_map_chain: &BoundMapChain<VarSort>,
    mut free_map: FreeMap<VarSort>,
    env: &HashMap<String, Par>,
    parser: &'ast RholangParser<'ast>,
) -> Normalized {
    let mut normalized = Vec::with_capacity(procs.len());
    let mut done = 0;
    let mut rounds = 0;
    while done < procs.len() {
        let left = &procs[done..];
        let workers = if bound_map_chain.depth() == 0 && rounds < ROUNDS {
            threads::count().min(left.len() / threads::each())
        } else {
            1
        };
        let state = if workers < 2 { None } else { carry() };
        let Some(state) = state else {
            let (rest, last) = in_turn(left, bound_map_chain, free_map, env, parser)?;
            normalized.extend(rest);
            return Ok((normalized, last));
        };
        rounds += 1;
        let parts: Vec<&[&AnnProc<'ast>]> = left.chunks(left.len().div_ceil(workers)).collect();
        let start = &free_map;
        let state = &state;
        let others: Vec<Mutex<Option<(Normalized, Effects)>>> =
            parts[1..].iter().map(|_| Mutex::new(None)).collect();
        let next = AtomicUsize::new(0);
        let elsewhere = || loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some(part) = parts.get(index + 1) else {
                return;
            };
            let normalized = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let own = RholangParser::new();
                carried(state, || {
                    in_turn(part, bound_map_chain, start.clone(), env, &own)
                })
            }));
            if let Ok(normalized) = normalized {
                *others[index]
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(normalized);
            }
        };
        let mut first = None;
        threads::share(
            parts.len() - 1,
            || {
                first = Some(in_turn(
                    parts[0],
                    bound_map_chain,
                    start.clone(),
                    env,
                    parser,
                ));
                if matches!(first, Some(Ok(_))) {
                    elsewhere();
                }
            },
            &elsewhere,
        );
        let Some(first) = first else {
            return Err(InterpreterError::BugFoundError(
                "the first branches of a par were not normalized".to_string(),
            ));
        };
        let others = others.into_iter().map(|other| {
            other
                .into_inner()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
        });
        let (first, mut reached) = first?;
        normalized.extend(first);
        done += parts[0].len();
        for (part, other) in parts[1..].iter().zip(others) {
            if reached != free_map {
                break;
            }
            let Some((result, effects)) = other else {
                rounds = ROUNDS;
                break;
            };
            #[cfg(feature = "f1r3lang-ddl")]
            if effects.theory.asked_for_what_was_not_kept() {
                effects.theory.keep_what_was_asked_for();
                break;
            }
            #[cfg(feature = "f1r3lang-ddl")]
            effects.theory.apply()?;
            sort_check::settle_carried(&effects.settled);
            let (pars, last) = result?;
            normalized.extend(pars);
            done += part.len();
            threads::normalized_on_another_thread(part.len());
            reached = last;
        }
        free_map = reached;
    }
    Ok((normalized, free_map))
}
