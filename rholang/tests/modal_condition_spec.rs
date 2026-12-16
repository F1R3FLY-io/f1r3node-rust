use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang_parser::{SourcePos, SourceSpan};

fn refusal(source: &str) -> (String, SourceSpan, String) {
    match Compiler::source_to_adt(source) {
        Err(error @ InterpreterError::ModalConditionNotYetChecked { .. }) => {
            let text = error.to_string();
            let InterpreterError::ModalConditionNotYetChecked {
                kernel,
                source_span,
            } = error
            else {
                unreachable!()
            };
            (kernel, source_span, text)
        }
        other => panic!("`{source}` should be refused as a modal condition, got {other:?}"),
    }
}

fn span(from: usize, to: usize) -> SourceSpan {
    SourceSpan {
        start: SourcePos { line: 1, col: from },
        end: SourcePos { line: 1, col: to },
    }
}

#[test]
fn the_plain_form_is_refused_by_name_and_span() {
    let (kernel, at, text) = refusal("for (@x <- @\"a\" where <|K|> x) { Nil }");
    assert_eq!(kernel, "K");
    assert_eq!(at, span(23, 30));
    assert_eq!(
        text,
        format!("Modal condition <|K|> (at {at}): modal conditions are not yet checked.")
    );
}

#[test]
fn the_graded_form_is_refused_by_name_and_span() {
    let (kernel, at, text) = refusal("for (@x <- @\"a\" where <|a | b; r|> x) { Nil }");
    assert_eq!(kernel, "a | b");
    assert_eq!(at, span(23, 37));
    assert!(text.ends_with("modal conditions are not yet checked."), "{text}");
}

#[test]
fn both_forms_are_refused_under_not_and_or_and_in_a_match_guard() {
    for source in [
        "for (@x <- @\"a\" where not <|K|> x) { Nil }",
        "for (@x <- @\"a\" where x and <|K; r|> x) { Nil }",
        "for (@x <- @\"a\" where x or <|K|> x) { Nil }",
        "match 1 { y where <|K; r|> y => Nil _ => Nil }",
        "new out in { out!(<|K|> true) }",
    ] {
        let (kernel, _, _) = refusal(source);
        assert_eq!(kernel, "K", "{source}");
    }
}

#[test]
fn the_same_programs_without_the_modality_compile() {
    for source in [
        "for (@x <- @\"a\" where x) { Nil }",
        "for (@x <- @\"a\" where not x) { Nil }",
        "match 1 { y where y => Nil _ => Nil }",
    ] {
        assert!(Compiler::source_to_adt(source).is_ok(), "{source}");
    }
}
