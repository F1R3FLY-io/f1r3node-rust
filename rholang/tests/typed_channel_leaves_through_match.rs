use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;

fn rule(source: &str) -> Option<u8> {
    match Compiler::source_to_adt(source) {
        Err(InterpreterError::SortError { rule, .. }) => Some(rule),
        _ => None,
    }
}

#[test]
fn a_process_sent_directly_that_mentions_a_typed_channel_is_refused() {
    assert_eq!(rule("new s : T, c in { c!(s!(T:X`a`)) }"), Some(5));
}

#[test]
fn the_same_process_bound_by_match_and_then_sent_is_refused() {
    assert_eq!(
        rule("new s : T, c in { match {s!(T:X`a`)} { p => c!(p) } }"),
        Some(5)
    );
}

#[test]
fn the_same_process_bound_by_let_and_then_sent_is_refused() {
    assert_eq!(
        rule("new s : T, c in { let p = { s!(T:X`a`) } in { c!(p) } }"),
        Some(5)
    );
}
