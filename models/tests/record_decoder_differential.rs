//! # DR-131 P2b: the differential of the cold-store decode machine
//!
//! Ported from `feature/f1r3lang-mettail-only`
//! (`e5102e945:models/tests/bincode_decoder_differential.rs`) to this branch's
//! machine, `models::rust::rholang::record_decoder`.
//!
//! ## What is proved
//!
//! The machine must accept the same language as the derived decoder. For every
//! byte string `b`,
//!
//! ```text
//!     T::cold_decode(b)   and   bincode::deserialize::<T>(b)
//! ```
//!
//! give the same value, or both fail. This file covers the `Ok` half on
//! well-formed inputs. `record_decoder_malformed.rs` covers the rejection set,
//! which is the half that consensus sees.
//!
//! ## The oracle
//!
//! Every `rhoapi` type still derives `Deserialize`. The production read path
//! no longer calls it, so the compiler-generated decoder is the oracle, and it
//! cannot drift from the format.
//!
//! ## Value equality
//!
//! The hand-written `PartialEq` of the `rhoapi` types (`models/src/lib.rs`)
//! skips `locally_free`. So every comparison here also compares the `Debug`
//! text, which holds every field. A decoder that read the right length of a
//! `locally_free` field but kept the wrong bytes fails that comparison.
//!
//! ## Why `decode(encode(x)) == x` is not the main property
//!
//! The serializer writes the 13 `locally_free` fields as empty bytes, so a
//! round trip loses them, for the derived decoder too. The round trip is
//! asserted only with `PartialEq`, which skips those fields. Everything else is
//! asserted as a differential, which holds whatever the encoder does.
//!
//! ## Changes from the F1R3Lang file
//!
//! - The trie-snapshot test is not ported. This branch's `EPathMap` is a plain
//!   message with derived serde and no trie snapshot.
//! - The random corpus is `record_corpus::random_par`, because the workspace
//!   generator is vacuous on this branch (see the corpus module).
//! - The alphabet checks also cover the six cost-signature arms.
//! - The deep cost-signature test uses 100,000 levels, releases the value with
//!   `dismantle_term`, and also rejects a truncated row that holds the deep
//!   value.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;

use models::rhoapi::cost_signature::Value as CostValue;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{
    BindPattern, CostSignature, CostSignatureCompound, CostStack, ETuple, EZipper, Expr,
    ListBindPatterns, ListParWithRandom, Par, ParWithRandom, TaggedContinuation,
};
use models::rust::rholang::dismantle::dismantle_term;
use models::rust::rholang::record_decoder::{
    cold_decode_list_bind_patterns_for_test, cold_decode_par_with_random_for_test,
    connective_instance_variant_index, cost_value_variant_index, expr_instance_variant_index,
    CS_COMPOUND, CS_UNIT,
};
use proptest::prelude::*;
use rspace_plus_plus::rspace::serializers::cold_store_decode::ColdStoreDecode;
use serde::de::DeserializeOwned;
use serde::Serialize;
use shared::rust::u256::U256;

mod record_corpus;
use record_corpus as corpus;

/// Equality of every field: `PartialEq` and the `Debug` text.
fn same_value<T: PartialEq + Debug>(left: &T, right: &T) -> bool {
    left == right && format!("{left:?}") == format!("{right:?}")
}

/// The verdict of the differential, as a pure function of one observation.
///
/// It is separate from [`agree`] so that `the_differential_can_go_red` can
/// run it on the output of a drifted decoder and show that it rejects, and
/// which of its two clauses rejects.
///
/// The extent clause matters: a native history row holds the root as a
/// prefix, so a decoder that read the right value but reported the wrong
/// extent would read the following fields from the wrong place.
fn differential_verdict<T: PartialEq + Debug>(
    label: &str,
    machine: &T,
    consumed: usize,
    oracle: &T,
    exact_len: usize,
) -> Result<(), String> {
    if !same_value(machine, oracle) {
        return Err(format!(
            "{label}: the machine and the derived oracle produced DIFFERENT values"
        ));
    }
    if consumed != exact_len {
        return Err(format!(
            "{label}: the machine reported the wrong byte extent ({consumed}, want \
             {exact_len}). A row holds the root as a PREFIX, so a wrong extent reads the \
             fields that follow it from the wrong place"
        ));
    }
    Ok(())
}

/// The machine and the derived oracle agree on the encoding of `value`, and
/// the machine reports the exact length of the encoding.
fn agree<T>(label: &str, value: &T)
where T: ColdStoreDecode + Serialize + DeserializeOwned + PartialEq + Debug {
    let bytes = bincode::serialize(value).expect("oracle: serialize");
    let oracle: T = bincode::deserialize(&bytes).expect("oracle: deserialize");
    let (machine, consumed) = T::cold_decode_prefix(&bytes)
        .unwrap_or_else(|e| panic!("{label}: the machine rejected a well-formed encoding: {e}"));
    if let Err(why) = differential_verdict(label, &machine, consumed, &oracle, bytes.len()) {
        panic!("{why}");
    }
}

/// `allow_trailing_bytes()` is part of the options of the reader. A decoder
/// that rejected trailing bytes would accept a smaller language, which is
/// also a fork.
fn agree_with_trailing<T>(label: &str, value: &T)
where T: ColdStoreDecode + Serialize + DeserializeOwned + PartialEq + Debug {
    let mut bytes = bincode::serialize(value).expect("oracle: serialize");
    let exact_len = bytes.len();
    bytes.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);

    let oracle: T = bincode::deserialize(&bytes)
        .expect("oracle: trailing bytes must be ACCEPTED (allow_trailing_bytes)");
    let (machine, consumed) = T::cold_decode_prefix(&bytes)
        .unwrap_or_else(|e| panic!("{label}: the machine rejected trailing bytes: {e}"));
    assert!(
        same_value(&machine, &oracle),
        "{label}: disagreement with trailing bytes"
    );
    assert_eq!(
        consumed, exact_len,
        "{label}: the extent must exclude the trailing bytes"
    );
}

// ===========================================================================
// Each corpus reaches the whole alphabet that it is credited with
// ===========================================================================
//
// A test that asserts agreement arm by arm cannot falsify a claim about an
// arm that its corpus never reaches, however many cases the corpus has. On the
// F1R3Lang line a one-field drift in the `ETuple` arm turned six tests of that
// file red and left five green, all three generator proptests among the green,
// because the generator cannot produce an `ETuple`. So each test below checks
// that its corpus reaches every `ExprInstance`, `ConnectiveInstance` and
// cost-signature arm.

/// The `ExprInstance` alphabet, keyed by serde variant index.
fn expr_alphabet() -> BTreeMap<u32, &'static str> {
    corpus::every_expr_instance()
        .into_iter()
        .map(|(name, instance)| (expr_instance_variant_index(&instance), name))
        .collect()
}

/// The `ConnectiveInstance` alphabet.
fn connective_alphabet() -> BTreeMap<u32, &'static str> {
    corpus::every_connective_instance()
        .into_iter()
        .map(|(name, instance)| (connective_instance_variant_index(&instance), name))
        .collect()
}

/// The cost-signature alphabet. The absent value has no arm.
fn cost_alphabet() -> BTreeMap<u32, &'static str> {
    corpus::every_cost_signature()
        .into_iter()
        .filter_map(|(name, signature)| {
            signature
                .value
                .as_ref()
                .map(|value| (cost_value_variant_index(value), name))
        })
        .collect()
}

fn missing(alphabet: &BTreeMap<u32, &'static str>, reached: &BTreeSet<u32>) -> Vec<&'static str> {
    alphabet
        .iter()
        .filter(|(index, _)| !reached.contains(*index))
        .map(|(_, name)| *name)
        .collect()
}

/// The verdict of the alphabet check, pure over the reached sets. The error
/// names every missing arm.
fn alphabet_verdict(label: &str, reached: &corpus::ReachedArms) -> Result<(), String> {
    let missing_exprs = missing(&expr_alphabet(), &reached.exprs);
    let missing_connectives = missing(&connective_alphabet(), &reached.connectives);
    let missing_costs = missing(&cost_alphabet(), &reached.cost_values);
    if missing_exprs.is_empty() && missing_connectives.is_empty() && missing_costs.is_empty() {
        return Ok(());
    }
    Err(format!(
        "ALPHABET COVERAGE FAILED for `{label}`: the corpus never reaches ExprInstance arm(s) \
         [{}], ConnectiveInstance arm(s) [{}] or cost-signature arm(s) [{}]. A differential \
         cannot falsify a claim about an arm that its corpus cannot express.",
        missing_exprs.join(", "),
        missing_connectives.join(", "),
        missing_costs.join(", ")
    ))
}

fn assert_alphabet_complete<'a>(label: &str, roots: impl IntoIterator<Item = &'a Par>) {
    if let Err(why) = alphabet_verdict(label, &corpus::reached_arms(roots)) {
        panic!("{why}");
    }
}

/// Every `Par` that a `TaggedContinuation` holds directly.
fn tagged_continuation_pars(v: &TaggedContinuation) -> Vec<&Par> {
    let mut out: Vec<&Par> = v.guard.iter().collect();
    if let Some(TaggedCont::ParBody(with_random)) = v.tagged_cont.as_ref() {
        out.extend(with_random.body.iter());
    }
    out
}

// ===========================================================================
// The constructed corpus
// ===========================================================================

#[test]
fn par_corpus_agrees_with_the_derived_oracle() {
    let cases = corpus::par_corpus();
    assert!(
        cases.len() >= 60,
        "ANTI-VACUITY: the Par corpus shrank to {} cases",
        cases.len()
    );
    assert_alphabet_complete("par_corpus", cases.iter().map(|(_, par)| par));
    for (label, par) in cases {
        agree(&label, &par);
    }
}

#[test]
fn par_corpus_accepts_trailing_bytes_exactly_as_the_oracle_does() {
    let cases = corpus::par_corpus();
    assert_alphabet_complete("par_corpus+trailing", cases.iter().map(|(_, par)| par));
    for (label, par) in cases {
        agree_with_trailing(&label, &par);
    }
}

#[test]
fn list_par_with_random_corpus_agrees() {
    let cases = corpus::list_par_with_random_corpus();
    assert_alphabet_complete(
        "list_par_with_random_corpus",
        cases.iter().flat_map(|(_, v)| v.pars.iter()),
    );
    for (label, v) in cases {
        agree(&label, &v);
        agree_with_trailing(&label, &v);
    }
}

#[test]
fn bind_pattern_corpus_agrees() {
    let cases = corpus::bind_pattern_corpus();
    assert_alphabet_complete(
        "bind_pattern_corpus",
        cases.iter().flat_map(|(_, v)| v.patterns.iter()),
    );
    for (label, v) in cases {
        agree(&label, &v);
        agree_with_trailing(&label, &v);
    }
}

#[test]
fn tagged_continuation_corpus_agrees() {
    let cases = corpus::tagged_continuation_corpus();
    assert_alphabet_complete(
        "tagged_continuation_corpus",
        cases.iter().flat_map(|(_, v)| tagged_continuation_pars(v)),
    );
    for (label, v) in cases {
        agree(&label, &v);
        agree_with_trailing(&label, &v);
    }
}

/// `ParWithRandom` and `ListBindPatterns` are on the machine but are not the
/// root of any history row. Their test entry points run their programs, so
/// that no program of the machine stays unrun.
#[test]
fn non_root_machine_types_agree() {
    let with_randoms = corpus::par_with_random_corpus();
    assert_alphabet_complete(
        "par_with_random_corpus",
        with_randoms.iter().flat_map(|(_, v)| v.body.iter()),
    );
    let bind_lists = corpus::list_bind_patterns_corpus();
    assert_alphabet_complete(
        "list_bind_patterns_corpus",
        bind_lists
            .iter()
            .flat_map(|(_, v)| v.patterns.iter())
            .flat_map(|p| p.patterns.iter()),
    );
    for (label, v) in with_randoms {
        let bytes = bincode::serialize(&v).expect("serialize ParWithRandom");
        let oracle: ParWithRandom = bincode::deserialize(&bytes).expect("oracle ParWithRandom");
        let (machine, consumed) =
            cold_decode_par_with_random_for_test(&bytes).expect("machine ParWithRandom");
        differential_verdict(
            &format!("ParWithRandom::{label}"),
            &machine,
            consumed,
            &oracle,
            bytes.len(),
        )
        .unwrap_or_else(|why| panic!("{why}"));
    }
    for (label, v) in bind_lists {
        let bytes = bincode::serialize(&v).expect("serialize ListBindPatterns");
        let oracle: ListBindPatterns =
            bincode::deserialize(&bytes).expect("oracle ListBindPatterns");
        let (machine, consumed) =
            cold_decode_list_bind_patterns_for_test(&bytes).expect("machine ListBindPatterns");
        differential_verdict(
            &format!("ListBindPatterns::{label}"),
            &machine,
            consumed,
            &oracle,
            bytes.len(),
        )
        .unwrap_or_else(|why| panic!("{why}"));
    }
}

// ===========================================================================
// The differential can go red
// ===========================================================================

/// The production machine with a drift injected in one arm: an `ETuple` comes
/// back with `connective_used` flipped and one element fewer. That is the
/// shape of the smallest realistic defect of a hand-written decoder, an arm
/// whose field list has drifted by one from its type. The drift is injected
/// on the returned value.
fn decode_with_an_etuple_field_drift(bytes: &[u8]) -> (Par, usize) {
    let (mut par, consumed) = Par::cold_decode_prefix(bytes).expect("drifted decoder: machine");
    for expr in par.exprs.iter_mut() {
        if let Some(ExprInstance::ETupleBody(tuple)) = expr.expr_instance.as_mut() {
            tuple.connective_used = !tuple.connective_used;
            tuple.ps.pop();
        }
    }
    (par, consumed)
}

/// The production machine with an extent one byte short.
fn decode_with_an_extent_drift(bytes: &[u8]) -> (Par, usize) {
    let (par, consumed) = Par::cold_decode_prefix(bytes).expect("drifted decoder: machine");
    (par, consumed.saturating_sub(1))
}

/// One named case of the constructed corpus. A test that skipped a renamed
/// case without a failure would hide exactly the defect it looks for.
fn corpus_case(label: &str) -> Par {
    corpus::par_corpus()
        .into_iter()
        .find(|(name, _)| name == label)
        .map(|(_, par)| par)
        .unwrap_or_else(|| panic!("the constructed corpus no longer has a case labelled `{label}`"))
}

fn etuple_index() -> u32 {
    expr_instance_variant_index(&ExprInstance::ETupleBody(ETuple::default()))
}

fn reaches_an_etuple(par: &Par) -> bool {
    corpus::reached_arms(std::iter::once(par))
        .exprs
        .contains(&etuple_index())
}

/// Both clauses of [`differential_verdict`] run on data that each excludes:
///
/// | decoder                               | reaches `ETuple`         | does not       |
/// |---------------------------------------|--------------------------|----------------|
/// | production                            | accepts                  | accepts        |
/// | [`decode_with_an_etuple_field_drift`] | rejects (value clause)   | accepts        |
/// | [`decode_with_an_extent_drift`]       | rejects (extent clause)  | rejects        |
///
/// The second row shows that a defect local to one arm is invisible to a
/// corpus that never reaches the arm. The third row shows that an extent
/// defect is not local, so every corpus catches it.
#[test]
fn the_differential_can_go_red() {
    let risky = corpus_case("expr::ETupleBody");
    let control = corpus_case("deep_list::7");
    assert!(
        reaches_an_etuple(&risky),
        "the risky shape must reach the ETuple arm"
    );
    assert!(
        !reaches_an_etuple(&control),
        "the control must NOT reach the ETuple arm"
    );

    for (label, par, expect_drifted_red) in [("risky", &risky, true), ("control", &control, false)]
    {
        let bytes = bincode::serialize(par).expect("serialize");
        let oracle: Par = bincode::deserialize(&bytes).expect("oracle");

        let (machine, consumed) = Par::cold_decode_prefix(&bytes).expect("machine");
        differential_verdict(label, &machine, consumed, &oracle, bytes.len())
            .expect("the PRODUCTION decoder must agree with the oracle on both shapes");

        let (drifted, drifted_consumed) = decode_with_an_etuple_field_drift(&bytes);
        let verdict = differential_verdict(label, &drifted, drifted_consumed, &oracle, bytes.len());
        if expect_drifted_red {
            let why = verdict
                .expect_err("an ETuple field drift MUST be caught on a shape with an ETuple");
            assert!(
                why.contains("DIFFERENT values"),
                "the rejection must come from the VALUE clause; got: {why}"
            );
            assert!(
                drifted != machine,
                "the drift left the value unchanged, so the rejection is not its effect"
            );
        } else {
            verdict.expect("an ETuple defect must be INVISIBLE to a shape without an ETuple");
        }

        let (same_value_drift, short_extent) = decode_with_an_extent_drift(&bytes);
        let why =
            differential_verdict(label, &same_value_drift, short_extent, &oracle, bytes.len())
                .expect_err("an extent one byte short MUST be caught");
        assert!(
            why.contains("wrong byte extent"),
            "the rejection must come from the EXTENT clause; got: {why}"
        );
    }
}

/// How many `random_par(3)` draws the alphabet measurement takes.
const GENERATOR_ALPHABET_DRAWS: u32 = 512;

/// The arms that the random corpus reaches, measured.
///
/// 1. The reached `ExprInstance` arms are a subset of [`corpus::RANDOM_EXPR_ARMS`].
/// 2. They do not contain `ETupleBody`.
/// 3. The generator really sampled: at least two distinct arms.
/// 4. The constructed corpus reaches every arm that the generator reaches, and
///    more. That is why both corpora exist.
///
/// A failure here is not a decoder defect. It means that the generator
/// changed, and the account of what its proptests can see must be derived
/// again.
#[test]
fn the_generator_corpus_cannot_reach_the_arm_the_constructed_one_can() {
    use proptest::strategy::ValueTree;
    use proptest::test_runner::TestRunner;

    let mut runner = TestRunner::deterministic();
    let strategy = corpus::random_par(3);
    let mut drawn: Vec<Par> = Vec::with_capacity(GENERATOR_ALPHABET_DRAWS as usize);
    for _ in 0..GENERATOR_ALPHABET_DRAWS {
        drawn.push(
            strategy
                .new_tree(&mut runner)
                .expect("random_par must produce a value tree")
                .current(),
        );
    }

    let generated = corpus::reached_arms(drawn.iter());
    let alphabet = expr_alphabet();
    let name_of = |index: &u32| *alphabet.get(index).unwrap_or(&"<unknown arm>");
    let reached_names: Vec<&str> = generated.exprs.iter().map(name_of).collect();

    assert!(
        generated.exprs.len() >= 2,
        "the generator reached {} distinct ExprInstance arm(s) in {GENERATOR_ALPHABET_DRAWS} \
         draws [{}]",
        generated.exprs.len(),
        reached_names.join(", ")
    );
    let unexpected: Vec<&str> = reached_names
        .iter()
        .copied()
        .filter(|name| !corpus::RANDOM_EXPR_ARMS.contains(name))
        .collect();
    assert!(
        unexpected.is_empty(),
        "random_par produced arm(s) [{}] outside its documented set [{}]",
        unexpected.join(", "),
        corpus::RANDOM_EXPR_ARMS.join(", ")
    );
    assert!(
        !generated.exprs.contains(&etuple_index()),
        "random_par produced an ETuple in {GENERATOR_ALPHABET_DRAWS} draws"
    );

    let constructed = corpus::reached_arms(
        corpus::par_corpus()
            .iter()
            .map(|(_, par)| par)
            .collect::<Vec<_>>(),
    );
    assert!(
        constructed.exprs.contains(&etuple_index()),
        "the constructed corpus must reach the arm that the generator cannot"
    );
    assert!(
        generated.exprs.is_subset(&constructed.exprs) && generated.exprs != constructed.exprs,
        "the generator's arms must be a STRICT subset of the constructed corpus's arms"
    );
    assert!(
        generated.connectives.is_subset(&constructed.connectives),
        "the generator reached ConnectiveInstance arms that the constructed corpus does not"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// The differential over random terms. Its corpus does not reach every
    /// arm (see the generator test above). It explores combinations that the
    /// constructed corpus does not.
    #[test]
    fn generated_pars_agree_with_the_derived_oracle(par in corpus::random_par(3)) {
        let bytes = bincode::serialize(&par).expect("serialize");
        let oracle: Par = bincode::deserialize(&bytes).expect("oracle");
        let (machine, consumed) = Par::cold_decode_prefix(&bytes).expect("machine");
        prop_assert!(same_value(&machine, &oracle));
        prop_assert_eq!(consumed, bytes.len());
    }

    /// `cold_decode(encode(x)) == x` with `PartialEq`, which skips the
    /// `locally_free` fields that the serializer blanks.
    #[test]
    fn round_trip_over_random_par(par in corpus::random_par(3)) {
        let bytes = bincode::serialize(&par).expect("serialize");
        let decoded = Par::cold_decode(&bytes).expect("machine");
        prop_assert!(decoded == par);
    }

    /// The same, inside each of the other three roots.
    #[test]
    fn round_trip_through_every_root(par in corpus::random_par(2)) {
        let list = ListParWithRandom {
            pars: vec![par.clone()],
            random_state: vec![1u8, 2],
            cost_authority: Some(corpus::cost_authority()),
            cost_stack: Some(corpus::cost_stack()),
        };
        prop_assert!(ListParWithRandom::cold_decode(
            &bincode::serialize(&list).expect("serialize")).expect("machine") == list);

        let pattern = BindPattern { patterns: vec![par.clone()], remainder: None, free_count: 3 };
        prop_assert!(BindPattern::cold_decode(
            &bincode::serialize(&pattern).expect("serialize")).expect("machine") == pattern);

        let continuation = TaggedContinuation {
            guard: Some(par),
            cost_authority: None,
            tagged_cont: Some(TaggedCont::ScalaBodyRef(5)),
        };
        prop_assert!(TaggedContinuation::cold_decode(
            &bincode::serialize(&continuation).expect("serialize")).expect("machine")
            == continuation);
    }
}

// ===========================================================================
// The EPathMap shapes
// ===========================================================================

/// `EPathMap` reaches the machine through `EPathmapBody`, and through
/// `EZipper.pathmap`, whose `Option<EPathMap>` adds a tag byte that the direct
/// arm does not have.
#[test]
fn epathmap_shapes_agree() {
    use models::rhoapi::EPathMap;

    let shapes = vec![
        ("with_remainder", corpus::pathmap()),
        ("plain", corpus::plain_pathmap()),
        ("empty", EPathMap::default()),
        ("locally_free_only", EPathMap {
            ps: vec![corpus::gint(1)],
            locally_free: vec![1, 2, 3],
            connective_used: false,
            remainder: None,
        }),
    ];
    for (label, map) in shapes {
        agree(
            &format!("epathmap::{label}::body"),
            &corpus::par_of(ExprInstance::EPathmapBody(map.clone())),
        );
        agree(
            &format!("epathmap::{label}::zipper"),
            &corpus::par_of(ExprInstance::EZipperBody(EZipper {
                pathmap: Some(map),
                current_path: vec![vec![1], vec![]],
                is_write_zipper: false,
                locally_free: vec![9],
                connective_used: true,
            })),
        );
    }

    agree(
        "epathmap::absent::zipper",
        &corpus::par_of(ExprInstance::EZipperBody(EZipper {
            pathmap: None,
            current_path: vec![],
            is_write_zipper: true,
            locally_free: vec![],
            connective_used: false,
        })),
    );
}

// ===========================================================================
// The cost family
// ===========================================================================

#[test]
fn cost_schema_fields_match_derived_bincode_decoder() {
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{
        CostSignedTerm, GAuthorityId, GPrincipalId, GUnforgeable, Receive, ReceiveBind,
    };

    let compound = CostSignature {
        value: Some(CostValue::Compound(CostSignatureCompound {
            elements: vec![
                CostSignature {
                    value: Some(CostValue::Ground(vec![0, 255])),
                },
                CostSignature {
                    value: Some(CostValue::BoundLevel(-7)),
                },
                CostSignature {
                    value: Some(CostValue::Quote(Par::default())),
                },
                CostSignature {
                    value: Some(CostValue::Name(Par::default())),
                },
                corpus::unit_signature(),
            ],
        })),
    };
    let stack = CostStack {
        cells: vec![
            CostSignature { value: None },
            corpus::unit_signature(),
            compound.clone(),
        ],
    };
    let par = Par {
        receives: vec![Receive {
            binds: vec![ReceiveBind {
                patterns: vec![Par::default()],
                source: Some(Par::default()),
                remainder: None,
                free_count: 1,
                cost_signature: Some(compound.clone()),
            }],
            ..Default::default()
        }],
        exprs: vec![Expr {
            expr_instance: Some(ExprInstance::GFloat32(0x7fc0_dead)),
        }],
        unforgeables: vec![
            GUnforgeable {
                unf_instance: Some(UnfInstance::GAuthorityIdBody(GAuthorityId { id: vec![8] })),
            },
            GUnforgeable {
                unf_instance: Some(UnfInstance::GPrincipalIdBody(GPrincipalId {
                    key_family: 2,
                    public_key: vec![9],
                })),
            },
        ],
        cost_signed_terms: vec![CostSignedTerm {
            body: Some(Par::default()),
            signature: Some(compound),
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305). It was:
            // // Added by G3 (DR-135, S3b): the largest held price.
            // // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is dev's 32-byte
            // // token amount; it was `Some(u64::MAX)`.
            // held_price: Some(U256::MAX.to_be_bytes().to_vec()),
            // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6): the widest
            // firing limit.
            firing_limit: Some(u64::MAX),
        }],
        cost_stacks: vec![stack.clone()],
        ..Default::default()
    };
    let continuation = TaggedContinuation {
        guard: Some(par.clone()),
        cost_authority: Some(corpus::cost_authority()),
        tagged_cont: None,
    };
    let list = ListParWithRandom {
        pars: vec![par.clone()],
        random_state: vec![4, 5],
        cost_authority: Some(corpus::cost_authority()),
        cost_stack: Some(stack),
    };

    agree("cost Par", &par);
    agree("cost TaggedContinuation", &continuation);
    agree("cost ListParWithRandom", &list);
    agree_with_trailing("cost Par trailing", &par);
    agree_with_trailing("cost TaggedContinuation trailing", &continuation);
    agree_with_trailing("cost ListParWithRandom trailing", &list);

    fn truncations_agree<T>(value: &T)
    where T: ColdStoreDecode + Serialize + DeserializeOwned + PartialEq + Debug {
        let bytes = bincode::serialize(value).expect("serialize");
        for end in 0..bytes.len() {
            let prefix = &bytes[..end];
            assert_eq!(
                T::cold_decode_prefix(prefix).is_ok(),
                bincode::deserialize::<T>(prefix).is_ok(),
                "truncation at {end} of {} bytes",
                bytes.len(),
            );
        }
    }
    truncations_agree(&par);
    truncations_agree(&continuation);
    truncations_agree(&list);
}

/// The nesting depth of the deep compound signature.
const DEEP_COMPOUND_NESTING: usize = 100_000;

/// The stack of the threads that decode the deep compound signature.
const SMALL_STACK_BYTES: usize = 256 * 1024;

/// The encoding of a `Par` whose one cost stack holds one signature: `depth`
/// compounds of one element each, around `Unit(true)`. It is built by hand,
/// because the derived encoder recurses once for each level.
fn encoded_par_with_compound_depth(depth: usize) -> Vec<u8> {
    let mut bytes = bincode::serialize(&Par::default()).expect("empty Par");
    // The last field of `Par` is `cost_stacks`: its count is the last 8 bytes.
    let stack_count = bytes.len() - 8;
    bytes[stack_count..].copy_from_slice(&1u64.to_le_bytes());
    bytes.reserve(8 + depth * 13 + 6);
    bytes.extend_from_slice(&1u64.to_le_bytes()); // CostStack.cells: one cell
    for _ in 0..depth {
        bytes.push(1); // Some(value)
        bytes.extend_from_slice(&CS_COMPOUND.to_le_bytes());
        bytes.extend_from_slice(&1u64.to_le_bytes()); // one element
    }
    bytes.push(1); // Some(value)
    bytes.extend_from_slice(&CS_UNIT.to_le_bytes());
    bytes.push(1); // Unit(true)
    bytes
}

/// The number of compound levels of the one signature in `par`, counted
/// without recursion.
fn compound_depth(par: &Par) -> usize {
    let mut depth = 0usize;
    let mut current = par
        .cost_stacks
        .first()
        .and_then(|stack| stack.cells.first())
        .expect("one cost stack with one cell");
    while let Some(CostValue::Compound(compound)) = current.value.as_ref() {
        depth += 1;
        current = compound.elements.first().expect("one element per level");
    }
    assert_eq!(
        current,
        &corpus::unit_signature(),
        "the innermost value is Unit(true)"
    );
    depth
}

#[test]
fn deeply_nested_cost_signature_decodes_and_tears_down_on_small_stack() {
    let shallow = encoded_par_with_compound_depth(3);
    let oracle: Par = bincode::deserialize(&shallow).expect("derived shallow decode");
    let (machine, consumed) = Par::cold_decode_prefix(&shallow).expect("machine shallow decode");
    assert!(same_value(&machine, &oracle));
    assert_eq!(consumed, shallow.len());
    assert_eq!(compound_depth(&machine), 3);

    let deep = encoded_par_with_compound_depth(DEEP_COMPOUND_NESTING);
    std::thread::Builder::new()
        .name("deep-compound-decode".to_string())
        .stack_size(SMALL_STACK_BYTES)
        .spawn(move || {
            let (value, consumed) = Par::cold_decode_prefix(&deep).expect("deep decode");
            assert_eq!(consumed, deep.len());
            assert_eq!(compound_depth(&value), DEEP_COMPOUND_NESTING);
            dismantle_term(value);
            assert!(Par::cold_decode_prefix(&deep[..deep.len() - 1]).is_err());
        })
        .expect("spawn the small-stack thread")
        .join()
        .expect("the deep compound decodes and tears down within a small stack");
}

/// A row that fails after the deep value is complete. The machine then holds
/// the deep value on its value stacks, and its `Drop` must release it without
/// recursion.
#[test]
fn a_truncated_row_that_holds_a_deep_compound_is_rejected_on_a_small_stack() {
    let par = encoded_par_with_compound_depth(DEEP_COMPOUND_NESTING);
    let mut row = Vec::with_capacity(8 + par.len() + 8 + 2);
    row.extend_from_slice(&1u64.to_le_bytes()); // ListParWithRandom.pars: one
    row.extend_from_slice(&par);
    row.extend_from_slice(&0u64.to_le_bytes()); // random_state: empty
    row.push(0); // cost_authority: None
    row.push(0); // cost_stack: None
    let whole = row.clone();
    std::thread::Builder::new()
        .name("deep-compound-truncated".to_string())
        .stack_size(SMALL_STACK_BYTES)
        .spawn(move || {
            let (value, consumed) =
                ListParWithRandom::cold_decode_prefix(&whole).expect("the whole row decodes");
            assert_eq!(consumed, whole.len());
            let mut pars = value.pars;
            assert_eq!(pars.len(), 1);
            let deep = pars.pop().expect("one payload");
            assert_eq!(compound_depth(&deep), DEEP_COMPOUND_NESTING);
            dismantle_term(deep);
            // Without the final `cost_stack` tag the decode fails after the
            // whole payload is built.
            assert!(
                ListParWithRandom::cold_decode_prefix(&row[..row.len() - 1]).is_err(),
                "a truncated row must be REJECTED"
            );
        })
        .expect("spawn the small-stack thread")
        .join()
        .expect("the machine overflowed a small stack while TEARING DOWN a rejected row");
}

// ===========================================================================
// Added by G3 (DR-135): the price and the caller of a region (SA3)
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a region has no caller.
// ===========================================================================

/// Added by G3 (DR-135): every combination of a region's signature, price and
/// caller decodes as the derived decoder reads it, with the exact extent and
/// with trailing bytes. The decoded regions hold the encoded prices and
/// callers. A machine that skipped the two fields would misread every later
/// region, and the field check names the first region that differs.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a region has no caller,
/// so the regions combine each signature with each price, and the truncations take one region of
/// each price shape. The test was `record_decoder_decodes_prices_and_callers`.
#[test]
fn record_decoder_decodes_prices_and_firing_limits() {
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
    // use models::rhoapi::{CostAuthority, CostCaller, CostRegion};
    use models::rhoapi::{CostAuthority, CostRegion};

    let signatures = [
        None,
        Some(corpus::unit_signature()),
        Some(corpus::compound_signature()),
    ];
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a price is a byte sequence, the
    // 32-byte token amount, and the machine accepts any length as the derived decoder does, so the
    // prices include an empty, a 31-byte and a 33-byte sequence. The prices were
    // `[0_u64, 1, u64::MAX]`, and the callers' prices were 0 and 2.
    let prices = [
        U256::ZERO.to_be_bytes().to_vec(),
        U256::ONE.to_be_bytes().to_vec(),
        U256::MAX.to_be_bytes().to_vec(),
        Vec::new(),
        vec![0xA5; 31],
        vec![0x5A; 33],
    ];
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a region has no caller.
    // It was:
    // let callers = [
    //     None,
    //     Some(CostCaller {
    //         signature: None,
    //         price: U256::ZERO.to_be_bytes().to_vec(),
    //     }),
    //     Some(CostCaller {
    //         signature: Some(corpus::compound_signature()),
    //         price: U256::from_u64(2).to_be_bytes().to_vec(),
    //     }),
    //     Some(corpus::quoting_caller()),
    // ];
    // let mut regions = Vec::with_capacity(signatures.len() * prices.len() * callers.len());
    // for signature in &signatures {
    //     for price in &prices {
    //         for caller in &callers {
    //             let index = u8::try_from(regions.len()).expect("fewer than 256 regions");
    //             regions.push(CostRegion {
    //                 instance_id: vec![index; 32],
    //                 signature: signature.clone(),
    //                 price: price.clone(),
    //                 caller: caller.clone(),
    //                 // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6): no limit,
    //                 // the zero limit and the widest limit, with every caller shape.
    //                 firing_limit: [None, Some(0), Some(u64::MAX)][usize::from(index) % 3],
    //             });
    //         }
    //     }
    // }
    let mut regions = Vec::with_capacity(signatures.len() * prices.len());
    for signature in &signatures {
        for price in &prices {
            let index = u8::try_from(regions.len()).expect("fewer than 256 regions");
            regions.push(CostRegion {
                instance_id: vec![index; 32],
                signature: signature.clone(),
                price: price.clone(),
                // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6): no limit,
                // the zero limit and the widest limit.
                firing_limit: [None, Some(0), Some(u64::MAX)][usize::from(index) % 3],
            });
        }
    }
    let authority = CostAuthority { regions };
    let list = ListParWithRandom {
        pars: vec![corpus::gint(1)],
        random_state: vec![3],
        cost_authority: Some(authority.clone()),
        cost_stack: None,
    };
    let continuation = TaggedContinuation {
        guard: None,
        cost_authority: Some(authority.clone()),
        tagged_cont: Some(TaggedCont::ScalaBodyRef(7)),
    };
    agree("priced ListParWithRandom", &list);
    agree("priced TaggedContinuation", &continuation);
    agree_with_trailing("priced ListParWithRandom trailing", &list);
    agree_with_trailing("priced TaggedContinuation trailing", &continuation);

    let decoded = ListParWithRandom::cold_decode(&bincode::serialize(&list).expect("serialize"))
        .expect("the machine decodes priced regions");
    let decoded = decoded
        .cost_authority
        .expect("the decoded datum keeps its authority")
        .regions;
    assert_eq!(decoded.len(), authority.regions.len());
    for (index, (decoded, encoded)) in decoded.iter().zip(&authority.regions).enumerate() {
        assert_eq!(decoded.price, encoded.price, "the price of region {index}");
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
        // assert_eq!(
        //     decoded.caller, encoded.caller,
        //     "the caller of region {index}"
        // );
        assert_eq!(decoded, encoded, "region {index}");
    }

    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): one region of each
    // price shape, because a region has no caller. It was:
    // // Every truncation of one region of each caller shape is rejected exactly
    // // when the derived decoder rejects it.
    // Every truncation of one region of each price shape is rejected exactly
    // when the derived decoder rejects it.
    let short = ListParWithRandom {
        pars: Vec::new(),
        random_state: Vec::new(),
        cost_authority: Some(CostAuthority {
            regions: authority
                .regions
                .iter()
                // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
                // .skip(signatures.len() * prices.len() * callers.len() - callers.len())
                .skip(signatures.len() * prices.len() - prices.len())
                .cloned()
                .collect(),
        }),
        cost_stack: None,
    };
    let bytes = bincode::serialize(&short).expect("serialize");
    for end in 0..bytes.len() {
        let prefix = &bytes[..end];
        assert_eq!(
            ListParWithRandom::cold_decode_prefix(prefix).is_ok(),
            bincode::deserialize::<ListParWithRandom>(prefix).is_ok(),
            "truncation at {end} of {} bytes",
            bytes.len(),
        );
    }
}

// Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a region has no caller, so
// no row holds a caller signature, and the test that used this row is removed (restore:
// `git show 14b867d52:models/tests/record_decoder_differential.rs | sed -n '1009,1091p'`).
// `a_deep_region_signature_decodes_and_tears_down_on_a_small_stack` below takes its place. No
// commit holds this text, so it stays here as a comment. It was:
// /// Added by G3 (DR-135): the encoding of a datum row whose one region has a
// /// caller. The caller's signature is `depth` compounds of one element around
// /// `Unit(true)`. It is built by hand, because the derived encoder recurses
// /// once for each level. The region's price is 5 and the caller's price is 9.
// /// (DR-138 item 22: each price is written as a byte sequence, a u64 length and
// /// the 32-byte token amount; it was one u64.)
// fn encoded_row_with_deep_caller(depth: usize) -> Vec<u8> {
//     // Changed by the dev merge of 2026-11-18 (DR-138 item 22): each price takes 8 + 32 bytes; the
//     // capacity was `8 + 8 + 1 + 8 + 8 + 32 + 1 + 8 + 2 + depth * 13 + 6 + 8 + 1`.
//     // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6): the region ends with
//     // the tag of its firing limit. The capacity was
//     // `8 + 8 + 1 + 8 + 8 + 32 + 1 + 40 + 2 + depth * 13 + 6 + 40 + 1`.
//     let mut row =
//         Vec::with_capacity(8 + 8 + 1 + 8 + 8 + 32 + 1 + 40 + 2 + depth * 13 + 6 + 40 + 1 + 1);
//     row.extend_from_slice(&0u64.to_le_bytes()); // pars: none
//     row.extend_from_slice(&0u64.to_le_bytes()); // random_state: empty
//     row.push(1); // cost_authority: Some
//     row.extend_from_slice(&1u64.to_le_bytes()); // regions: one
//     row.extend_from_slice(&32u64.to_le_bytes()); // instance_id: 32 bytes
//     row.extend_from_slice(&[7; 32]);
//     row.push(0); // signature: None
//                  // Changed by the dev merge of 2026-11-18 (DR-138 item 22): was
//                  // `row.extend_from_slice(&5u64.to_le_bytes()); // price`.
//     row.extend_from_slice(&32u64.to_le_bytes()); // price: 32 bytes
//     row.extend_from_slice(&U256::from_u64(5).to_be_bytes());
//     row.push(1); // caller: Some
//     row.push(1); // caller.signature: Some
//     for _ in 0..depth {
//         row.push(1); // Some(value)
//         row.extend_from_slice(&CS_COMPOUND.to_le_bytes());
//         row.extend_from_slice(&1u64.to_le_bytes()); // one element
//     }
//     row.push(1); // Some(value)
//     row.extend_from_slice(&CS_UNIT.to_le_bytes());
//     row.push(1); // Unit(true)
//                  // Changed by the dev merge of 2026-11-18 (DR-138 item 22): was
//                  // `row.extend_from_slice(&9u64.to_le_bytes()); // caller.price`.
//     row.extend_from_slice(&32u64.to_le_bytes()); // caller.price: 32 bytes
//     row.extend_from_slice(&U256::from_u64(9).to_be_bytes());
//     // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6).
//     row.push(0); // firing_limit: None
//     row.push(0); // cost_stack: None
//     row
// }

/// Added by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): in place of the deep caller
/// signature, the encoding of a datum row whose one region has a signature of `depth` compounds of
/// one element around `Unit(true)`. It is built by hand, because the derived encoder recurses once
/// for each level. The region's price is 5, written as a byte sequence: a u64 length and the
/// 32-byte token amount.
fn encoded_row_with_deep_region_signature(depth: usize) -> Vec<u8> {
    let mut row = Vec::with_capacity(8 + 8 + 1 + 8 + 8 + 32 + 1 + depth * 13 + 6 + 40 + 1 + 1);
    row.extend_from_slice(&0u64.to_le_bytes()); // pars: none
    row.extend_from_slice(&0u64.to_le_bytes()); // random_state: empty
    row.push(1); // cost_authority: Some
    row.extend_from_slice(&1u64.to_le_bytes()); // regions: one
    row.extend_from_slice(&32u64.to_le_bytes()); // instance_id: 32 bytes
    row.extend_from_slice(&[7; 32]);
    row.push(1); // signature: Some
    for _ in 0..depth {
        row.push(1); // Some(value)
        row.extend_from_slice(&CS_COMPOUND.to_le_bytes());
        row.extend_from_slice(&1u64.to_le_bytes()); // one element
    }
    row.push(1); // Some(value)
    row.extend_from_slice(&CS_UNIT.to_le_bytes());
    row.push(1); // Unit(true)
    row.extend_from_slice(&32u64.to_le_bytes()); // price: 32 bytes
    row.extend_from_slice(&U256::from_u64(5).to_be_bytes());
    row.push(0); // firing_limit: None
    row.push(0); // cost_stack: None
    row
}

/// Added by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): takes the signature of the
/// one region of a decoded row, checks the price, counts its compound levels without recursion,
/// and releases it with `dismantle_term`.
fn region_signature_depth_and_release(row: ListParWithRandom) -> usize {
    let mut regions = row
        .cost_authority
        .expect("the row keeps its authority")
        .regions;
    assert_eq!(regions.len(), 1, "one region");
    let region = regions.pop().expect("one region");
    assert_eq!(
        region.price,
        U256::from_u64(5).to_be_bytes().to_vec(),
        "the region price"
    );
    let signature = region.signature.expect("the region keeps its signature");
    let mut depth = 0usize;
    let mut current = &signature;
    while let Some(CostValue::Compound(compound)) = current.value.as_ref() {
        depth += 1;
        current = compound.elements.first().expect("one element per level");
    }
    assert_eq!(
        current,
        &corpus::unit_signature(),
        "Unit(true) is innermost"
    );
    dismantle_term(Par {
        cost_stacks: vec![CostStack {
            cells: vec![signature],
        }],
        ..Default::default()
    });
    depth
}

/// Added by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): in place of the deep caller
/// signature, a region signature 100,000 levels deep decodes and tears down on a small stack. Two
/// truncated rows are rejected on the same stack: one fails after the region is complete, and one
/// fails inside the region's price, while the deep signature still waits on the machine's stack.
/// The second case fails if the machine took the signature off its stack before it read the price.
#[test]
fn a_deep_region_signature_decodes_and_tears_down_on_a_small_stack() {
    let shallow = encoded_row_with_deep_region_signature(3);
    let oracle: ListParWithRandom =
        bincode::deserialize(&shallow).expect("the hand-built row is the derived layout");
    let (machine, consumed) =
        ListParWithRandom::cold_decode_prefix(&shallow).expect("machine shallow decode");
    assert!(same_value(&machine, &oracle));
    assert_eq!(consumed, shallow.len());
    assert_eq!(region_signature_depth_and_release(machine), 3);

    let deep = encoded_row_with_deep_region_signature(DEEP_COMPOUND_NESTING);
    std::thread::Builder::new()
        .name("deep-region-signature-decode".to_string())
        .stack_size(SMALL_STACK_BYTES)
        .spawn(move || {
            let (value, consumed) =
                ListParWithRandom::cold_decode_prefix(&deep).expect("deep region signature decode");
            assert_eq!(consumed, deep.len());
            assert_eq!(
                region_signature_depth_and_release(value),
                DEEP_COMPOUND_NESTING
            );
            assert!(
                ListParWithRandom::cold_decode_prefix(&deep[..deep.len() - 1]).is_err(),
                "a row without its cost_stack tag must be REJECTED"
            );
            assert!(
                ListParWithRandom::cold_decode_prefix(&deep[..deep.len() - 5]).is_err(),
                "a row with a truncated region price must be REJECTED"
            );
        })
        .expect("spawn the small-stack thread")
        .join()
        .expect("the deep region signature decodes and tears down within a small stack");
}
