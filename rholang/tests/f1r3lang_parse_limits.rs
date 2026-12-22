#![cfg(feature = "f1r3lang-ddl")]
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, unadmitted_theory_for_tests, InstalledTheory, ParserImageCache, ReflectionAllowance,
    RuntimeTemplateHole, RuntimeTemplatePiece, PARSE_LIMIT, REFUSED_GRAMMAR,
};
use rholang::rust::interpreter::f1r3lang_forks::too_many_branches;
use rholang::rust::interpreter::f1r3lang_holes::{read_template, HoleChoice, SortOrder};
use rholang::rust::interpreter::f1r3lang_theory_store::{
    theory_name_channel, theory_name_datum, theory_value_channel, theory_value_datum, StoredTheory,
};
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const SYSTEM_F: &str = include_str!("f1r3lang_parse_bound/juxtaposition_system_f.theory");
const K_Y30: &str = include_str!("f1r3lang_parse_bound/k_y30.term");
const K_Y200: &str = include_str!("f1r3lang_parse_bound/k_y200.term");
const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");

const ALLOWANCE: ReflectionAllowance = ReflectionAllowance {
    work: 1_000_000,
    bytes: 1_000_000,
};

fn stored(name: &str, source: &str) -> StoredTheory {
    unadmitted_theory_for_tests(name, source.as_bytes()).expect("the theory elaborates")
}

fn image(theory: &StoredTheory) -> Arc<InstalledTheory> {
    ParserImageCache::new().image(theory).expect("an image")
}

fn template(body: &str) -> (Vec<RuntimeTemplatePiece>, Vec<RuntimeTemplateHole>) {
    let (mut pieces, mut holes) = (Vec::new(), Vec::new());
    let mut rest = body;
    while let Some(at) = rest.find("${") {
        let end = at + rest[at..].find('}').expect("a closed hole");
        if at > 0 {
            pieces.push(RuntimeTemplatePiece::Text(rest[..at].to_string()));
        }
        let id = holes.len() as u32;
        pieces.push(RuntimeTemplatePiece::Hole(id));
        holes.push(RuntimeTemplateHole { id, category: None });
        rest = &rest[end + 1..];
    }
    if !rest.is_empty() {
        pieces.push(RuntimeTemplatePiece::Text(rest.to_string()));
    }
    (pieces, holes)
}

fn read(theory: &StoredTheory, sort: &str, body: &str) -> Result<(), String> {
    let installed = image(theory);
    let order = SortOrder::of_theory(theory).expect("a sort order");
    let (pieces, holes) = template(body);
    let names: BTreeMap<u32, String> = holes
        .iter()
        .map(|hole| (hole.id, format!("h{}", hole.id)))
        .collect();
    let root = category(&installed, sort).expect("a sort");
    read_template(
        &installed,
        &order,
        HoleChoice::MostGeneral,
        (root, sort),
        &pieces,
        &holes,
        &names,
        body.len(),
        ALLOWANCE,
    )
    .map(|_| ())
}

#[test]
fn a_grammar_that_is_not_lalr_1_has_no_table_and_no_term_of_it_is_read() {
    let theory = stored("SystemF", SYSTEM_F);
    let refused = image(&theory)
        .term_table()
        .map(|_| ())
        .expect_err("juxtaposition with no declaration is not LALR(1)");
    assert!(
        refused.starts_with(&format!(
            "{REFUSED_GRAMMAR}: the grammar is not LALR(1), with 5 conflicts: "
        )),
        "{refused}"
    );
    for term in ["k", "k y", K_Y30.trim_end_matches('\n')] {
        assert_eq!(read(&theory, "Term", term), Err(refused.clone()), "{term}");
    }
}

#[test]
fn a_body_of_257_bytes_is_refused_before_parsing_and_256_is_parsed() {
    let theory = stored("RegexNullable", REGEX);
    let too_long =
        format!("{PARSE_LIMIT}the term's body is 257 bytes and a body may be at most 256 bytes");
    assert_eq!(
        read(&theory, "Pattern", &"?".repeat(257)),
        Err(too_long.clone()),
        "the length is the error, though the body is not a term either"
    );
    assert_eq!(read(&theory, "Pattern", &".".repeat(257)), Err(too_long));
    let error = read(&theory, "Pattern", &"?".repeat(256)).expect_err("not a term");
    assert!(!error.starts_with(PARSE_LIMIT), "{error}");
    assert!(
        error.starts_with("the term's body does not parse; it stops at byte 0 of the body"),
        "{error}"
    );
}

#[test]
fn the_longest_regex_terms_are_read() {
    let theory = stored("RegexNullable", REGEX);
    for (label, body) in [
        ("256 of `.`", ".".repeat(256)),
        ("128 of `.*`", ".*".repeat(128)),
        (
            "`.*|.?.` to 256 bytes",
            format!("{}.", vec![".*|.?."; 36].join("|")),
        ),
    ] {
        assert!(body.len() <= 256, "{label} is {} bytes", body.len());
        assert_eq!(read(&theory, "Pattern", &body), Ok(()), "{label}");
    }
}

#[test]
fn more_than_64_readings_of_the_holes_is_refused() {
    let theory = stored("RegexNullable", REGEX);
    let seven = vec!["${h}"; 7]
        .iter()
        .enumerate()
        .map(|(at, _)| format!("${{h{at}}}"))
        .collect::<Vec<_>>()
        .join("");
    assert_eq!(read(&theory, "Pattern", &seven), Err(too_many_branches()));
    assert!(too_many_branches().starts_with(PARSE_LIMIT));
}

async fn evaluate(runtime: &RhoRuntimeImpl, source: &str) -> EvaluateResult {
    runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "parse limits".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[]),
        )
        .await
        .expect("evaluation runs")
}

async fn plant(runtime: &RhoRuntimeImpl, name: &str, source: &str) {
    let theory = unadmitted_theory_for_tests(name, source.as_bytes()).expect("it elaborates");
    runtime.cost.set(Cost::unsafe_max());
    let space = &runtime.reducer.space;
    space
        .produce(
            theory_value_channel(&theory.hash),
            theory_value_datum(&theory),
            false,
        )
        .await
        .expect("the value is stored");
    space
        .produce(
            theory_name_channel(name),
            theory_name_datum(name, &theory.hash),
            false,
        )
        .await
        .expect("the name is bound");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn through_a_deploy_each_refusal_is_a_deploy_error_naming_the_term() {
    let mut shown = Vec::new();
    let slot = &mut shown;
    with_runtime("parse-limits-", |runtime| async move {
        plant(&runtime, "SystemF", SYSTEM_F).await;
        plant(&runtime, "RegexNullable", REGEX).await;
        for source in [
            format!(
                "let t = SystemF:Term`{}` in {{ Nil }}",
                K_Y30.trim_end_matches('\n')
            ),
            format!(
                "let t = SystemF:Term`{}` in {{ Nil }}",
                K_Y200.trim_end_matches('\n')
            ),
            format!(
                "let t = RegexNullable:Pattern`{}` in {{ Nil }}",
                ".".repeat(257)
            ),
            "let t = RegexNullable:Pattern`?` in { Nil }".to_string(),
        ] {
            let result = evaluate(&runtime, &source).await;
            slot.push((
                result
                    .errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>(),
                result.cost.value,
            ));
        }
    })
    .await;
    for (errors, cost) in &shown {
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(*cost > 0, "a failed theory check is charged");
    }
    for not_lalr in [&shown[0], &shown[1]] {
        assert!(
            not_lalr.0[0].contains("the term does not parse as a SystemF:Term: ")
                && not_lalr.0[0].contains(REFUSED_GRAMMAR),
            "{}",
            not_lalr.0[0]
        );
    }
    assert!(
        shown[2].0[0].contains("RegexNullable")
            && shown[2].0[0].contains("the term's body is 257 bytes and a body may be at most 256"),
        "{}",
        shown[2].0[0]
    );
    assert!(
        shown[3].0[0].contains(
            "the term does not parse as a RegexNullable:Pattern: the term's body does not \
             parse; it stops at byte 0 of the body, where one of these is expected: "
        ),
        "{}",
        shown[3].0[0]
    );
}
