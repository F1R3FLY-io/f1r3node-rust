use super::score_tree::{Score, ScoreAtom, ScoredTerm, Tree};
use crate::rhoapi::cost_signature::Value;
use crate::rhoapi::{CostSignature, CostSignatureCompound, CostSignedTerm, CostStack, Par};

pub fn sort_signature(signature: &CostSignature) -> ScoredTerm<CostSignature> {
    super::sort_drive::sort_signature(signature)
}

pub(crate) fn combine_signature(
    signature: &CostSignature,
    par: Option<ScoredTerm<Par>>,
    mut elements: Vec<ScoredTerm<CostSignature>>,
) -> ScoredTerm<CostSignature> {
    match &signature.value {
        None => ScoredTerm {
            term: CostSignature::default(),
            score: Tree::<ScoreAtom>::create_leaf_from_i64(Score::ABSENT as i64),
        },
        Some(Value::Ground(bytes)) => ScoredTerm {
            term: CostSignature {
                value: Some(Value::Ground(bytes.clone())),
            },
            score: Tree::<ScoreAtom>::create_node_from_i32(Score::COST_SIG_GROUND, vec![
                Tree::<ScoreAtom>::create_leaf_from_bytes(bytes.clone()),
            ]),
        },
        Some(Value::Unit(_)) => ScoredTerm {
            term: CostSignature {
                value: Some(Value::Unit(true)),
            },
            score: Tree::<ScoreAtom>::create_node_from_i32(Score::COST_SIG_UNIT, Vec::new()),
        },
        Some(Value::BoundLevel(level)) => ScoredTerm {
            term: CostSignature {
                value: Some(Value::BoundLevel(*level)),
            },
            score: Tree::<ScoreAtom>::create_node_from_i32(Score::COST_SIG_BOUND, vec![
                Tree::<ScoreAtom>::create_leaf_from_i64(*level as i64),
            ]),
        },
        Some(Value::Quote(_)) => {
            let sorted = par.expect("signature Par child");
            ScoredTerm {
                term: CostSignature {
                    value: Some(Value::Quote(sorted.term)),
                },
                score: Tree::<ScoreAtom>::create_node_from_i32(Score::COST_SIG_QUOTE, vec![
                    sorted.score,
                ]),
            }
        }
        Some(Value::Compound(_)) => {
            elements.retain(|element| !matches!(element.term.value, Some(Value::Unit(_))));
            if elements.is_empty() {
                return ScoredTerm {
                    term: CostSignature {
                        value: Some(Value::Unit(true)),
                    },
                    score: Tree::<ScoreAtom>::create_node_from_i32(
                        Score::COST_SIG_UNIT,
                        Vec::new(),
                    ),
                };
            }
            if elements.len() == 1 {
                return elements.pop().expect("one cost-signature element");
            }
            ScoredTerm::sort_vec(&mut elements);
            let (terms, scores) = super::sort_combine::split_scored_terms(elements);
            ScoredTerm {
                term: CostSignature {
                    value: Some(Value::Compound(CostSignatureCompound { elements: terms })),
                },
                score: Tree::<ScoreAtom>::create_node_from_i32(Score::COST_SIG_COMPOUND, scores),
            }
        }
        Some(Value::Name(_)) => {
            let sorted = par.expect("signature Par child");
            ScoredTerm {
                term: CostSignature {
                    value: Some(Value::Name(sorted.term)),
                },
                score: Tree::<ScoreAtom>::create_node_from_i32(Score::COST_SIG_NAME, vec![
                    sorted.score,
                ]),
            }
        }
    }
}

// Changed by DR-131 P1: the flatten runs on an explicit work stack, so the
// native stack no longer grows with the compound depth. The stack holds the
// pending signatures in reverse source order, so the leaves come out in source
// order, as the recursive version gave them. That order matters, because
// `ScoredTerm::sort_vec` keeps ties in input order. The recursive version
// below stays as the test oracle.
#[cfg(test)]
fn collect_compound(signatures: &[CostSignature], output: &mut Vec<ScoredTerm<CostSignature>>) {
    let mut work: Vec<&CostSignature> = signatures.iter().rev().collect();
    while let Some(signature) = work.pop() {
        match &signature.value {
            Some(Value::Compound(compound)) => work.extend(compound.elements.iter().rev()),
            _ => output.push(sort_signature(signature)),
        }
    }
}

// Replaced by DR-131 P1 with the work-stack flatten above, because it recursed
// once for each compound level. It stays as the oracle of the stack-safety
// tests.
#[cfg(test)]
fn collect_compound_recursive(
    signatures: &[CostSignature],
    output: &mut Vec<ScoredTerm<CostSignature>>,
) {
    for signature in signatures {
        match &signature.value {
            Some(Value::Compound(compound)) => {
                collect_compound_recursive(&compound.elements, output)
            }
            _ => output.push(sort_signature(signature)),
        }
    }
}

pub fn sort_signed_term(term: &CostSignedTerm) -> ScoredTerm<CostSignedTerm> {
    super::sort_drive::sort_signed_term(term)
}

pub(crate) fn combine_signed_term(
    term: &CostSignedTerm,
    body: Option<ScoredTerm<Par>>,
    signature: Option<ScoredTerm<CostSignature>>,
) -> ScoredTerm<CostSignedTerm> {
    let body = body.unwrap_or_else(|| ScoredTerm {
        term: Par::default(),
        score: Tree::<ScoreAtom>::create_leaf_from_i64(Score::ABSENT as i64),
    });
    let signature = signature.unwrap_or_else(|| ScoredTerm {
        term: CostSignature::default(),
        score: Tree::<ScoreAtom>::create_leaf_from_i64(Score::ABSENT as i64),
    });
    // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6): a term can also
    // score its firing limit. It was:
    // let mut scores = Vec::with_capacity(3);
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no term is held, so a term
    // scores its signature, its body and its firing limit. It was:
    // let mut scores = Vec::with_capacity(4);
    let mut scores = Vec::with_capacity(3);
    scores.push(signature.score);
    scores.push(body.score);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the held price is stored as its
    // 32-byte big-endian token amount, and the score uses those bytes. The u64 version follows.
    // if let Some(price) = term.held_price {
    //     scores.push(Tree::<ScoreAtom>::create_leaf_from_bytes(
    //         price.to_be_bytes().to_vec(),
    //     ));
    // }
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no term is held. It was:
    // if let Some(price) = &term.held_price {
    //     scores.push(Tree::<ScoreAtom>::create_leaf_from_bytes(price.clone()));
    // }
    // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6): the firing limit is an
    // integer leaf after the held price, so it never collides with the bytes of a held price.
    if let Some(limit) = term.firing_limit {
        scores.push(Tree::<ScoreAtom>::create_leaf_from_i64(limit as i64));
    }
    ScoredTerm {
        term: CostSignedTerm {
            body: term.body.as_ref().map(|_| body.term),
            signature: term.signature.as_ref().map(|_| signature.term),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): was
            // `held_price: term.held_price,`; the bytes field is not Copy.
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
            // held_price: term.held_price.clone(),
            // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6).
            firing_limit: term.firing_limit,
        },
        score: Tree::<ScoreAtom>::create_node_from_i32(Score::COST_SIGNED_TERM, scores),
    }
}

pub fn sort_stack(stack: &CostStack) -> ScoredTerm<CostStack> {
    super::sort_drive::sort_stack(stack)
}

pub(crate) fn combine_stack(cells: Vec<ScoredTerm<CostSignature>>) -> ScoredTerm<CostStack> {
    let (cells, scores) = super::sort_combine::split_scored_terms(cells);
    ScoredTerm {
        term: CostStack { cells },
        score: Tree::<ScoreAtom>::create_node_from_i32(Score::COST_STACK, scores),
    }
}

// Added by DR-131 P1: the stack-safety tests of the cost-signature sort.
#[cfg(test)]
mod stack_safety_tests;

// Restored by the ca-canary merge of 2026-12-01 (the sort tests of 3c5d4fe4c, which the merge
// dropped when it kept the branch's sorter).
#[cfg(test)]
mod tests {
    use super::*;
    use crate::rhoapi::expr::ExprInstance;
    use crate::rhoapi::Expr;

    fn ground(b: u8) -> CostSignature {
        CostSignature {
            value: Some(Value::Ground(vec![b])),
        }
    }

    fn compound(elements: Vec<CostSignature>) -> CostSignature {
        CostSignature {
            value: Some(Value::Compound(CostSignatureCompound { elements })),
        }
    }

    fn unit_sig() -> CostSignature {
        CostSignature {
            value: Some(Value::Unit(true)),
        }
    }

    // Restored by the ca-canary merge of 2026-12-01 (3c5d4fe4c; dropped by the merge).
    #[test]
    fn compounds_are_commutative_and_associative() {
        let left = compound(vec![ground(1), compound(vec![ground(2), ground(3)])]);
        let right = compound(vec![compound(vec![ground(3), ground(1)]), ground(2)]);
        assert_eq!(sort_signature(&left).term, sort_signature(&right).term);
        assert_eq!(
            sort_signature(&left).term,
            compound(vec![ground(1), ground(2), ground(3)])
        );
    }

    // Restored by the ca-canary merge of 2026-12-01 (3c5d4fe4c; dropped by the merge).
    #[test]
    fn unit_is_the_identity_of_a_compound() {
        assert_eq!(
            sort_signature(&compound(vec![unit_sig(), ground(7)])).term,
            ground(7)
        );
        assert_eq!(
            sort_signature(&compound(vec![unit_sig(), unit_sig()])).term,
            unit_sig()
        );
    }

    // Restored by the ca-canary merge of 2026-12-01 (3c5d4fe4c; dropped by the merge).
    #[test]
    fn a_stack_keeps_its_cell_order() {
        let stack = CostStack {
            cells: vec![ground(2), ground(1)],
        };
        assert_eq!(sort_stack(&stack).term.cells, vec![ground(2), ground(1)]);
    }

    // Restored by the ca-canary merge of 2026-12-01 (3c5d4fe4c; dropped by the merge; a signed term
    // of the merged model has a firing limit and no seal). It was: seal: None,
    #[test]
    fn a_signed_term_sorts_its_body() {
        let e = |n| Expr {
            expr_instance: Some(ExprInstance::GInt(n)),
        };
        let term = CostSignedTerm {
            body: Some(Par::default().with_exprs(vec![e(2), e(1)])),
            signature: Some(ground(1)),
            firing_limit: None,
        };
        assert_eq!(
            sort_signed_term(&term).term.body,
            Some(Par::default().with_exprs(vec![e(1), e(2)]))
        );
    }

    // Restored by the ca-canary merge of 2026-12-01 (3c5d4fe4c; dropped by the merge).
    #[test]
    fn a_compound_nested_two_thousand_deep_sorts() {
        let mut signature = ground(0);
        for n in 1..2_000u32 {
            signature = compound(vec![signature, ground((n % 251) as u8)]);
        }
        let sorted = sort_signature(&signature).term;
        match sorted.value {
            Some(Value::Compound(compound)) => assert_eq!(compound.elements.len(), 2_000),
            other => panic!("expected a compound, found {other:?}"),
        }
    }
}
