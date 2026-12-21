#![cfg(feature = "f1r3lang-ddl")]
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, parse_for_limit_tests, parse_term_template_readings_of, unadmitted_theory_for_tests,
    InstalledTheory, ParserImageCache, RuntimeTemplateHole, RuntimeTemplatePiece, DISTINCT_PARSES,
    PARSE_LIMIT, PARSE_UNITS_PER_BYTE, TERM_BODY_BYTES,
};
use rholang::rust::interpreter::f1r3lang_theory_store::{
    theory_name_channel, theory_name_datum, theory_value_channel, theory_value_datum,
};
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const SYSTEM_F: &str = include_str!("f1r3lang_parse_bound/juxtaposition_system_f.theory");
const K_Y30: &str = include_str!("f1r3lang_parse_bound/k_y30.term");
const K_Y200: &str = include_str!("f1r3lang_parse_bound/k_y200.term");
const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");

const UNLIMITED: u32 = 10_000_000;

fn image(name: &str, source: &str) -> Arc<InstalledTheory> {
    let stored =
        unadmitted_theory_for_tests(name, source.as_bytes()).expect("the theory elaborates");
    ParserImageCache::new().image(&stored).expect("an image")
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

fn read(theory: &InstalledTheory, sort: &str, body: &str) -> Result<usize, String> {
    let (pieces, holes) = template(body);
    let sort = category(theory, sort).expect("a sort");
    parse_term_template_readings_of(theory, sort, &pieces, &holes, body.len())
        .map(|parses| parses.len())
}

fn peak_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("VmHWM"))
                .and_then(|line| line.split_whitespace().nth(1)?.parse().ok())
        })
        .unwrap_or(0)
}

fn limit(result: Result<usize, String>) -> String {
    let error = result.expect_err("a limit is reached");
    assert!(error.starts_with(PARSE_LIMIT), "{error}");
    error
}

#[test]
fn the_31_constant_term_stops_at_the_item_limit() {
    let theory = image("SystemF", SYSTEM_F);
    let body = K_Y30.trim_end_matches('\n');
    assert_eq!(body.len(), 61);
    let (before, start) = (peak_kb(), Instant::now());
    let error = limit(read(&theory, "Term", body));
    println!(
        "k y x30: {error}; {:.0} ms; peak {} kB, {} kB before the parse",
        start.elapsed().as_secs_f64() * 1000.0,
        peak_kb(),
        before
    );
    assert_eq!(
        error,
        format!(
            "{PARSE_LIMIT}the term needs more than {} parse items, the limit for a body of 61 \
             bytes",
            PARSE_UNITS_PER_BYTE * 62
        )
    );
    assert!(start.elapsed().as_secs() < 5);
}

#[test]
fn the_201_constant_term_is_refused_for_its_length_before_parsing() {
    let theory = image("SystemF", SYSTEM_F);
    let body = K_Y200.trim_end_matches('\n');
    assert_eq!(body.len(), 401);
    let (before, start) = (peak_kb(), Instant::now());
    let error = limit(read(&theory, "Term", body));
    println!(
        "k y x200: {error}; {:.3} ms; peak {} kB, {} kB before",
        start.elapsed().as_secs_f64() * 1000.0,
        peak_kb(),
        before
    );
    assert_eq!(
        error,
        format!(
            "{PARSE_LIMIT}the term's body is 401 bytes and a body may be at most \
             {TERM_BODY_BYTES} bytes"
        )
    );
    assert!(start.elapsed().as_millis() < 50);
}

#[test]
fn a_body_of_257_bytes_is_refused_before_parsing_and_256_is_parsed() {
    let theory = image("RegexNullable", REGEX);
    let not_a_term = "?".repeat(257);
    let start = Instant::now();
    assert_eq!(
        limit(read(&theory, "Pattern", &not_a_term)),
        format!("{PARSE_LIMIT}the term's body is 257 bytes and a body may be at most 256 bytes"),
        "the length is the error, though the body is not a term either"
    );
    assert!(start.elapsed().as_millis() < 50);
    assert_eq!(
        limit(read(&theory, "Pattern", &".".repeat(257))),
        format!("{PARSE_LIMIT}the term's body is 257 bytes and a body may be at most 256 bytes")
    );
    let error = read(&theory, "Pattern", &"?".repeat(256)).expect_err("not a term");
    assert!(!error.starts_with(PARSE_LIMIT), "{error}");
}

#[test]
fn the_worst_256_byte_regex_terms_parse() {
    let theory = image("RegexNullable", REGEX);
    for (label, body) in [
        ("256 of `.`", ".".repeat(256)),
        ("128 of `.*`", ".*".repeat(128)),
        (
            "`.*|.?.` to 256 bytes",
            format!("{}.", vec![".*|.?."; 36].join("|")),
        ),
    ] {
        assert!(body.len() <= 256, "{label} is {} bytes", body.len());
        let (before, start) = (peak_kb(), Instant::now());
        let parses = read(&theory, "Pattern", &body);
        println!(
            "{label}, {} bytes: {parses:?}; {:.0} ms; peak {} kB, {} kB before the parse",
            body.len(),
            start.elapsed().as_secs_f64() * 1000.0,
            peak_kb(),
            before
        );
        assert_eq!(parses, Ok(1), "{label}");
    }
}

#[test]
fn more_than_64_parses_is_an_error_whichever_count_stops_it() {
    let asks = format!(
        "{PARSE_LIMIT}the term has more than {DISTINCT_PARSES} parses; write the sorts of its \
         holes, or declare the associativity its theory leaves open"
    );
    let system_f = image("SystemF", SYSTEM_F);
    assert_eq!(read(&system_f, "Term", "k y y y y y"), Ok(42));
    assert_eq!(
        limit(read(&system_f, "Term", "k y y y y y y")),
        asks,
        "132 parses"
    );

    let regex = image("RegexNullable", REGEX);
    assert_eq!(
        read(&regex, "Pattern", "${a}${b}${c}"),
        Ok(8),
        "the parser returns 48, 8 of them distinct"
    );
    assert_eq!(
        limit(read(&regex, "Pattern", "${a}${b}${c}${d}")),
        asks,
        "16 distinct parses, but the parser returns 192, more than 64 + 4 x 16"
    );
    assert_eq!(
        read(
            &regex,
            "Pattern",
            "${aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa}${b}${c}${d}"
        ),
        Ok(16),
        "in a body of 45 bytes the parser may return 64 + 4 x 45"
    );
    let (pieces, holes) = template(&"${a}".repeat(7));
    let pattern = category(&regex, "Pattern").expect("a sort");
    let counted = parse_for_limit_tests(
        &regex,
        pattern,
        &pieces,
        &holes,
        (UNLIMITED, UNLIMITED, UNLIMITED),
    );
    assert_eq!(
        counted.err(),
        Some(asks),
        "with no limit in the parser the node still counts distinct parses"
    );
}

#[test]
fn each_parser_limit_returns_an_error_and_no_parses() {
    let theory = image("RegexNullable", REGEX);
    let (pieces, holes) = template(&".".repeat(64));
    let pattern = category(&theory, "Pattern").expect("a sort");
    let within = |limits| {
        parse_for_limit_tests(&theory, pattern, &pieces, &holes, limits).map(|parses| parses.len())
    };
    assert_eq!(within((UNLIMITED, UNLIMITED, UNLIMITED)), Ok(1));
    let items = within((1_152, UNLIMITED, UNLIMITED)).expect_err("one item short");
    assert!(items.contains("more than 1152 parse items"), "{items}");
    assert_eq!(within((1_153, UNLIMITED, UNLIMITED)), Ok(1));
    let nodes = within((UNLIMITED, 1_023, UNLIMITED)).expect_err("one node short");
    assert!(
        nodes.contains("more than 1023 parse forest nodes"),
        "{nodes}"
    );
    assert_eq!(within((UNLIMITED, 1_024, UNLIMITED)), Ok(1));

    let ambiguous = image("SystemF", SYSTEM_F);
    let (pieces, holes) = template("k y y y y");
    let term = category(&ambiguous, "Term").expect("a sort");
    let returned = |limit| {
        parse_for_limit_tests(
            &ambiguous,
            term,
            &pieces,
            &holes,
            (UNLIMITED, UNLIMITED, limit),
        )
        .map(|parses| parses.len())
    };
    assert_eq!(returned(14), Ok(14));
    let short = returned(13).expect_err("one parse short");
    assert!(short.starts_with(PARSE_LIMIT), "{short}");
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
async fn through_a_deploy_both_terms_are_deploy_errors_naming_the_term_and_the_limit() {
    let mut shown = Vec::new();
    let slot = &mut shown;
    with_runtime("parse-limits-", |runtime| async move {
        plant(&runtime, "SystemF", SYSTEM_F).await;
        for term in [K_Y30, K_Y200] {
            let source = format!(
                "let t = SystemF:Term`{}` in {{ Nil }}",
                term.trim_end_matches('\n')
            );
            let (before, start) = (peak_kb(), Instant::now());
            let result = evaluate(&runtime, &source).await;
            slot.push((
                result
                    .errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>(),
                result.cost.value,
                start.elapsed().as_secs_f64() * 1000.0,
                before,
                peak_kb(),
            ));
        }
    })
    .await;
    for (errors, cost, ms, before, peak) in &shown {
        println!("{errors:?}; cost {cost}; {ms:.0} ms; peak {peak} kB, {before} kB before");
    }
    let (short, long) = (&shown[0], &shown[1]);
    assert_eq!(short.0.len(), 1);
    assert!(
        short.0[0].contains("SystemF")
            && short.0[0].contains("Term")
            && short.0[0].contains("more than 7936 parse items"),
        "{}",
        short.0[0]
    );
    assert_eq!(long.0.len(), 1);
    assert!(
        long.0[0].contains("SystemF")
            && long.0[0].contains("the term's body is 401 bytes and a body may be at most 256"),
        "{}",
        long.0[0]
    );
    assert!(
        short.1 > 0 && long.1 > 0,
        "a failed theory check is charged"
    );
    assert!(short.2 < 5_000.0 && long.2 < 5_000.0);
}
