use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;

#[test]
fn mixed_bind_kinds_in_one_join_are_rejected() {
    let cases = [
        "for (_ <- @\"a\" & _ <= @\"b\") { Nil }",
        "for (_ <= @\"a\" & _ <- @\"b\") { Nil }",
        "for (_ <- @\"a\" & _ <<- @\"b\") { Nil }",
        "for (_ <<- @\"a\" & _ <- @\"b\") { Nil }",
        "for (_ <= @\"a\" & _ <<- @\"b\") { Nil }",
        "for (_ <<- @\"a\" & _ <= @\"b\") { Nil }",
        "for (_ <- @\"a\" & _ <- @\"b\" & _ <<- @\"c\") { Nil }",
        "for (_ <- @\"a\"; _ <<- @\"b\" & _ <= @\"c\") { Nil }",
    ];

    for source in cases {
        assert_eq!(
            Compiler::source_to_adt(source),
            Err(InterpreterError::ParserError(
                "A join must use one bind operator".to_string()
            )),
            "{source}"
        );
    }
}

#[test]
fn uniform_joins_and_separate_receipts_still_compile() {
    let cases = [
        "for (_ <- @\"a\" & _ <- @\"b\") { Nil }",
        "for (_ <= @\"a\" & _ <= @\"b\") { Nil }",
        "for (_ <<- @\"a\" & _ <<- @\"b\") { Nil }",
        "for (_ <- @\"a\"; _ <= @\"b\"; _ <<- @\"c\") { Nil }",
    ];

    for source in cases {
        Compiler::source_to_adt(source).unwrap_or_else(|error| panic!("{source}: {error}"));
    }
}
