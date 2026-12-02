use crypto::rust::hash::blake2b256::Blake2b256;
use models::rhoapi::cost_signature::Value;
use models::rhoapi::{CostSignature, Par};
use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use models::rust::rholang::sorter::sortable::Sortable;

// Changed by the ca-canary merge of 2026-11-28 (R-6): `process_owner` encodes through
// `identity_encoding`, so this module no longer encodes a message itself. It was:
// use prost::Message;
use super::owner::WalletOwner;
use crate::rust::interpreter::accounting::authority::identity_encoding;

pub const PROCESS_WALLET_DOMAIN: &[u8] = b"f1r3fly/rev-stack/process/v1";

fn canonical(process: &Par) -> Par { ParSortMatcher::sort_match(process).term }

pub fn process_owner(process: &Par) -> WalletOwner {
    let mut input = PROCESS_WALLET_DOMAIN.to_vec();
    // Changed by the ca-canary merge of 2026-11-28 (R-6): the owner hashes the identity encoding
    // of the canonical process, which holds no `locally_free`, so a stored process keeps its
    // wallet (F:206). It was:
    // input.extend(canonical(process).encode_to_vec());
    input.extend(identity_encoding(canonical(process)));
    WalletOwner::Process(Blake2b256::hash(input))
}

pub fn seals_itself(quoted: &Par, body: &Par) -> bool { canonical(quoted) == canonical(body) }

pub fn is_closed(process: &Par) -> bool { process.locally_free.iter().all(|b| *b == 0) }

pub fn hash_seal_admissible(quoted: &Par, body: &Par) -> Result<(), String> {
    if !is_closed(quoted) || !is_closed(body) {
        return Err("a `# P` seal must name a closed process".to_string());
    }
    if !seals_itself(quoted, body) {
        return Err("a signed term may name `# P` only when its body is P".to_string());
    }
    Ok(())
}

pub fn split_hash_seals(signature: &CostSignature) -> (Vec<Par>, Vec<CostSignature>) {
    let mut hashes = Vec::new();
    let mut others = Vec::new();
    let mut pending = vec![signature.clone()];
    while let Some(next) = pending.pop() {
        match next.value {
            Some(Value::Quote(process)) => hashes.push(process),
            Some(Value::Compound(compound)) => pending.extend(compound.elements),
            _ => others.push(next),
        }
    }
    (hashes, others)
}

pub fn self_sealed_envelope(term: &Par) -> Option<WalletOwner> {
    let [signed] = term.cost_signed_terms.as_slice() else {
        return None;
    };
    let mut rest = term.clone();
    rest.cost_signed_terms.clear();
    rest.locally_free.clear();
    rest.connective_used = false;
    if rest != Par::default() {
        return None;
    }
    let body = signed.body.as_ref()?;
    let Some(Value::Quote(quoted)) = signed.signature.as_ref().and_then(|s| s.value.as_ref())
    else {
        return None;
    };
    hash_seal_admissible(quoted, body)
        .ok()
        .map(|_| process_owner(body))
}

pub fn has_bare_stack(term: &Par) -> bool {
    let mut pending: Vec<&Par> = vec![term];
    while let Some(par) = pending.pop() {
        if !par.cost_stacks.is_empty() {
            return true;
        }
        for send in &par.sends {
            pending.extend(send.chan.iter().chain(&send.data));
        }
        for receive in &par.receives {
            pending.extend(receive.binds.iter().filter_map(|b| b.source.as_ref()));
            pending.extend(receive.body.iter());
        }
        pending.extend(par.news.iter().filter_map(|n| n.p.as_ref()));
        for matched in &par.matches {
            pending.extend(matched.target.iter());
            pending.extend(matched.cases.iter().filter_map(|c| c.source.as_ref()));
        }
        pending.extend(par.bundles.iter().filter_map(|b| b.body.as_ref()));
        for conditional in &par.conditionals {
            pending.extend(
                [
                    &conditional.condition,
                    &conditional.if_true,
                    &conditional.if_false,
                ]
                .into_iter()
                .flatten(),
            );
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::{Expr, Par};

    use super::{process_owner, seals_itself};

    fn number(n: i64) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::GInt(n)),
        }])
    }

    fn both(a: Par, b: Par) -> Par {
        let mut exprs = a.exprs;
        exprs.extend(b.exprs);
        Par::default().with_exprs(exprs)
    }

    #[test]
    fn a_process_owner_depends_only_on_the_canonical_process() {
        assert_eq!(
            process_owner(&both(number(1), number(2))),
            process_owner(&both(number(2), number(1)))
        );
        assert_ne!(process_owner(&number(1)), process_owner(&number(2)));
    }

    #[test]
    fn only_a_lone_closed_self_sealed_term_is_a_self_sealed_envelope() {
        use super::self_sealed_envelope;
        use crate::rust::interpreter::compiler::compiler::Compiler;
        let term = |s: &str| Compiler::source_to_adt(s).unwrap();
        let own = term(r#"{% @"x"!(1) %}[# { @"x"!(1) }]"#);
        assert_eq!(
            self_sealed_envelope(&own),
            Some(process_owner(&term(r#"@"x"!(1)"#)))
        );
        for other in [
            r#"{% @"x"!(1) %}[# { @"x"!(1) }] | @"y"!(2)"#,
            r#"{% @"x"!(2) %}[# { @"x"!(1) }]"#,
            r#"for (z <- @"c") { {% z!(1) %}[# { z!(1) }] }"#,
            r#"@"x"!(1)"#,
        ] {
            assert_eq!(self_sealed_envelope(&term(other)), None, "{other}");
        }
    }

    #[test]
    fn a_hash_seal_seals_only_its_own_process() {
        assert!(seals_itself(
            &both(number(1), number(2)),
            &both(number(2), number(1))
        ));
        assert!(!seals_itself(&number(1), &number(2)));
    }

    // Added by the ca-canary merge of 2026-11-28 (R-6): a seal identity is the identity of the
    // stored process. The history store writes every `locally_free` as empty bytes
    // (models/build.rs, `serialize_as_empty_bytes`), so `stored` is the history store's round trip.
    mod seal_identity {
        use std::collections::BTreeMap;

        use models::rhoapi::connective::ConnectiveInstance;
        use models::rhoapi::cost_signature::Value;
        use models::rhoapi::expr::ExprInstance;
        use models::rhoapi::{
            Bundle, ConnFixedPointBody, Connective, ConnectiveBody, CostSignature,
            CostSignatureCompound, CostSignedTerm, CostStack, EAnd, EApp, EDiv, EEq, EGt, EGte,
            ELambda, EList, ELt, ELte, EMap, EMatches, EMethod, EMinus, EMinusMinus, EMod, EMult,
            ENeg, ENeq, ENot, EOr, EPathMap, EPercentPercent, EPi, EPlus, EPlusPlus, ESet, ETuple,
            EZipper, Expr, If, KeyValuePair, Match, MatchCase, New, Par, Receive, ReceiveBind,
            Send,
        };
        use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
        use models::rust::rholang::sorter::sortable::Sortable;
        use prost::Message;

        use super::super::process_owner;
        use crate::rust::interpreter::accounting::authority::{
            cost_region, cost_signature_to_sig, identity_encoding, signature_identity_encoding,
        };
        use crate::rust::interpreter::compiler::compiler::Compiler;

        const USES_ITS_BINDER: &str = r#"for (x <- @"c") { @"out"!(*x) }"#;

        const FORMS: [fn(Par) -> Value; 2] = [Value::Quote, Value::Name];

        fn compiled(source: &str) -> Par {
            let term = Compiler::source_to_adt(source).expect("the process compiles");
            ParSortMatcher::sort_match(&term).term
        }

        fn stored(process: &Par) -> Par {
            bincode::deserialize(&bincode::serialize(process).expect("a par serializes"))
                .expect("a serialized par deserializes")
        }

        fn seal(form: fn(Par) -> Value, process: &Par) -> CostSignature {
            CostSignature {
                value: Some(form(process.clone())),
            }
        }

        fn lane(form: fn(Par) -> Value, process: &Par) -> [u8; 32] {
            cost_signature_to_sig(&seal(form, process))
                .expect("a canonical seal")
                .lane_hash()
        }

        fn region_identity(form: fn(Par) -> Value, process: &Par) -> Vec<u8> {
            cost_region(&seal(form, process), b"entropy", 0)
                .expect("a region")
                .instance_id
        }

        fn holds_a_nested_locally_free(process: &Par) -> bool {
            process.encode_to_vec() != stored(process).encode_to_vec()
        }

        #[test]
        fn a_process_owner_is_the_owner_of_the_stored_process() {
            let process = compiled(USES_ITS_BINDER);
            let stored = stored(&process);
            assert!(holds_a_nested_locally_free(&process));
            assert_eq!(stored, process);
            assert_eq!(process_owner(&stored), process_owner(&process));
        }

        #[test]
        fn the_lanes_of_quote_and_name_seals_are_the_lanes_of_the_stored_process() {
            let process = compiled(USES_ITS_BINDER);
            let stored = stored(&process);
            assert!(holds_a_nested_locally_free(&process));
            for form in FORMS {
                assert_eq!(
                    cost_signature_to_sig(&seal(form, &stored)).expect("a canonical seal"),
                    cost_signature_to_sig(&seal(form, &process)).expect("a canonical seal")
                );
                assert_eq!(lane(form, &stored), lane(form, &process));
                assert_eq!(
                    region_identity(form, &stored),
                    region_identity(form, &process)
                );
            }
        }

        #[test]
        fn different_processes_keep_different_owners_and_lanes() {
            for (left, right) in [
                (USES_ITS_BINDER, r#"for (x <- @"c") { @"out"!(Nil) }"#),
                (USES_ITS_BINDER, r#"for (x <- @"c") { @"elsewhere"!(*x) }"#),
                (USES_ITS_BINDER, r#"for (x, y <- @"c") { @"out"!(*y) }"#),
            ] {
                let (left, right) = (compiled(left), compiled(right));
                assert_ne!(left, right);
                for (one, other) in [
                    (left.clone(), right.clone()),
                    (stored(&left), right.clone()),
                    (left.clone(), stored(&right)),
                ] {
                    assert_ne!(process_owner(&one), process_owner(&other));
                    for form in FORMS {
                        assert_ne!(lane(form, &one), lane(form, &other));
                        assert_ne!(region_identity(form, &one), region_identity(form, &other));
                    }
                }
            }
        }

        #[test]
        fn a_stored_self_sealed_service_keeps_its_wallet() {
            use super::super::self_sealed_envelope;
            let service = compiled(USES_ITS_BINDER);
            let term = Par {
                cost_signed_terms: vec![CostSignedTerm {
                    body: Some(service.clone()),
                    signature: Some(seal(Value::Quote, &service)),
                    ..CostSignedTerm::default()
                }],
                ..Par::default()
            };
            assert!(holds_a_nested_locally_free(&term));
            let owner = self_sealed_envelope(&term).expect("a self-sealed envelope");
            assert_eq!(owner, process_owner(&service));
            assert_eq!(self_sealed_envelope(&stored(&term)), Some(owner));
        }

        fn leaf(n: i64) -> Par {
            Par {
                exprs: vec![Expr {
                    expr_instance: Some(ExprInstance::GInt(n)),
                }],
                locally_free: vec![1],
                ..Par::default()
            }
        }

        fn quote(n: i64) -> CostSignature {
            CostSignature {
                value: Some(Value::Quote(leaf(n))),
            }
        }

        fn name(n: i64) -> CostSignature {
            CostSignature {
                value: Some(Value::Name(leaf(n))),
            }
        }

        fn every_locally_free_position() -> Par {
            let some = |n: i64| Some(leaf(n));
            let free = || vec![1];
            let expressions = vec![
                ExprInstance::ENotBody(ENot { p: some(1) }),
                ExprInstance::ENegBody(ENeg { p: some(2) }),
                ExprInstance::EMultBody(EMult {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EDivBody(EDiv {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EModBody(EMod {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EPlusBody(EPlus {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EMinusBody(EMinus {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::ELtBody(ELt {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::ELteBody(ELte {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EGtBody(EGt {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EGteBody(EGte {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EEqBody(EEq {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::ENeqBody(ENeq {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EAndBody(EAnd {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EOrBody(EOr {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EPercentPercentBody(EPercentPercent {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EPlusPlusBody(EPlusPlus {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EMinusMinusBody(EMinusMinus {
                    p1: some(3),
                    p2: some(4),
                }),
                ExprInstance::EMatchesBody(EMatches {
                    target: some(5),
                    pattern: some(6),
                }),
                ExprInstance::EListBody(EList {
                    ps: vec![leaf(7)],
                    locally_free: free(),
                    ..EList::default()
                }),
                ExprInstance::ETupleBody(ETuple {
                    ps: vec![leaf(8)],
                    locally_free: free(),
                    ..ETuple::default()
                }),
                ExprInstance::ESetBody(ESet {
                    ps: vec![leaf(9)],
                    locally_free: free(),
                    ..ESet::default()
                }),
                ExprInstance::EMapBody(EMap {
                    kvs: vec![KeyValuePair {
                        key: some(10),
                        value: some(11),
                    }],
                    locally_free: free(),
                    ..EMap::default()
                }),
                ExprInstance::EMethodBody(EMethod {
                    target: some(12),
                    arguments: vec![leaf(13)],
                    locally_free: free(),
                    ..EMethod::default()
                }),
                ExprInstance::EPathmapBody(EPathMap {
                    ps: vec![leaf(14)],
                    locally_free: free(),
                    ..EPathMap::default()
                }),
                ExprInstance::EZipperBody(EZipper {
                    pathmap: Some(EPathMap {
                        ps: vec![leaf(15)],
                        locally_free: free(),
                        ..EPathMap::default()
                    }),
                    locally_free: free(),
                    ..EZipper::default()
                }),
                ExprInstance::ELambdaBody(ELambda {
                    body: some(16),
                    locally_free: free(),
                    ..ELambda::default()
                }),
                ExprInstance::EAppBody(EApp {
                    fun: some(17),
                    args: vec![leaf(18)],
                    locally_free: free(),
                    ..EApp::default()
                }),
                ExprInstance::EPiBody(EPi {
                    param_types: vec![leaf(19)],
                    codomain: some(20),
                    locally_free: free(),
                    ..EPi::default()
                }),
            ];
            let connectives = vec![
                ConnectiveInstance::ConnAndBody(ConnectiveBody { ps: vec![leaf(35)] }),
                ConnectiveInstance::ConnOrBody(ConnectiveBody { ps: vec![leaf(36)] }),
                ConnectiveInstance::ConnNotBody(leaf(37)),
                ConnectiveInstance::ConnFixedPointBody(ConnFixedPointBody { scale: some(38) }),
            ];
            Par {
                sends: vec![Send {
                    chan: some(21),
                    data: vec![leaf(22)],
                    locally_free: free(),
                    ..Send::default()
                }],
                receives: vec![Receive {
                    binds: vec![ReceiveBind {
                        patterns: vec![leaf(23)],
                        source: some(24),
                        cost_signature: Some(quote(25)),
                        ..ReceiveBind::default()
                    }],
                    body: some(26),
                    condition: some(27),
                    locally_free: free(),
                    ..Receive::default()
                }],
                news: vec![New {
                    p: some(28),
                    injections: BTreeMap::from([("rho:test".to_string(), leaf(29))]),
                    locally_free: free(),
                    ..New::default()
                }],
                exprs: expressions
                    .into_iter()
                    .map(|instance| Expr {
                        expr_instance: Some(instance),
                    })
                    .collect(),
                matches: vec![Match {
                    target: some(30),
                    cases: vec![MatchCase {
                        pattern: some(31),
                        source: some(32),
                        guard: some(33),
                        ..MatchCase::default()
                    }],
                    locally_free: free(),
                    ..Match::default()
                }],
                bundles: vec![Bundle {
                    body: some(34),
                    ..Bundle::default()
                }],
                connectives: connectives
                    .into_iter()
                    .map(|instance| Connective {
                        connective_instance: Some(instance),
                    })
                    .collect(),
                conditionals: vec![If {
                    condition: some(39),
                    if_true: some(40),
                    if_false: some(41),
                    locally_free: free(),
                    ..If::default()
                }],
                cost_signed_terms: vec![CostSignedTerm {
                    body: some(42),
                    signature: Some(CostSignature {
                        value: Some(Value::Compound(CostSignatureCompound {
                            elements: vec![quote(43), name(44)],
                        })),
                    }),
                    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
                    // held_price: None,
                    firing_limit: Some(3),
                }],
                cost_stacks: vec![CostStack {
                    cells: vec![quote(45), name(46)],
                }],
                locally_free: free(),
                ..Par::default()
            }
        }

        #[test]
        fn the_identity_encoding_is_the_encoding_of_the_stored_form_at_every_position() {
            let par = every_locally_free_position();
            let stored_par = stored(&par);
            assert!(holds_a_nested_locally_free(&par));
            assert_eq!(identity_encoding(par.clone()), stored_par.encode_to_vec());
            assert_eq!(
                identity_encoding(stored_par.clone()),
                stored_par.encode_to_vec()
            );
            let signature = CostSignature {
                value: Some(Value::Compound(CostSignatureCompound {
                    elements: vec![
                        CostSignature {
                            value: Some(Value::Quote(par.clone())),
                        },
                        CostSignature {
                            value: Some(Value::Name(par)),
                        },
                    ],
                })),
            };
            let stored_signature: CostSignature = bincode::deserialize(
                &bincode::serialize(&signature).expect("a signature serializes"),
            )
            .expect("a serialized signature deserializes");
            assert_ne!(signature.encode_to_vec(), stored_signature.encode_to_vec());
            assert_eq!(
                signature_identity_encoding(signature),
                stored_signature.encode_to_vec()
            );
        }

        #[test]
        fn a_compiled_term_has_the_identity_encoding_of_its_stored_form() {
            for source in [
                USES_ITS_BINDER,
                r#"contract @"svc"(@n) = { @"out"!(n) }"#,
                r#"new x, y in { for (@a <- x & @b <- y) { match [a, b] { [c, d] => @"r"!(c + d) _ => Nil } } }"#,
                r#"for (x <- @"c") { if (*x == 1) { @"a"!(*x) } else { @"b"!([*x], (*x,), Set(*x), {"k": *x}) } }"#,
                r#"for (x <- @"c") { {% @"out"!(*x) %}[ s ; 5 ] }"#,
                r#"{% for (x <- @"c") { @"out"!(*x) } %}[# { for (x <- @"c") { @"out"!(*x) } }]"#,
            ] {
                let term = compiled(source);
                let stored_term = stored(&term);
                assert!(holds_a_nested_locally_free(&term), "{source}");
                assert_eq!(
                    identity_encoding(term),
                    stored_term.encode_to_vec(),
                    "{source}"
                );
                assert_eq!(
                    identity_encoding(stored_term.clone()),
                    stored_term.encode_to_vec(),
                    "{source}"
                );
            }
        }

        #[test]
        fn one_process_with_two_declared_limits_keeps_two_owners() {
            let limited = |limit: u64| {
                compiled(&format!(
                    r#"{{% for (x <- @"c") {{ @"out"!(*x) }} %}}[ s ; {limit} ]"#
                ))
            };
            let (five, seven) = (limited(5), limited(7));
            assert!(holds_a_nested_locally_free(&five));
            assert_ne!(five, seven);
            for (one, other) in [
                (five.clone(), seven.clone()),
                (stored(&five), seven.clone()),
                (five.clone(), stored(&seven)),
            ] {
                assert_ne!(process_owner(&one), process_owner(&other));
                for form in FORMS {
                    assert_ne!(lane(form, &one), lane(form, &other));
                    assert_ne!(region_identity(form, &one), region_identity(form, &other));
                }
            }
        }
    }
}
