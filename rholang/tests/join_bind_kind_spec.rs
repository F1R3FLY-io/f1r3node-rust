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
        match Compiler::source_to_adt(source) {
            Err(InterpreterError::MixedJoinBindKinds { source_span }) => {
                assert_eq!(source_span.start.line, 1, "{source}");
                assert_eq!(source_span.start.col, 1, "{source}");
                assert_eq!(source_span.end.line, 1, "{source}");
                assert!(source_span.end.col > source_span.start.col, "{source}");
            }
            result => panic!("expected a mixed join error for {source}: {result:?}"),
        }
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

#[test]
fn signed_binds_join_with_linear_binds_and_no_other_kind() {
    let joined = [
        "new s in { for ({% @y <- @\"a\" %}[s] & _ <- @\"b\") { Nil } }",
        "new s in { for (_ <- @\"a\" & {% @y <- @\"b\" %}[s]) { Nil } }",
        "new s in { for ({% @y <- @\"a\" %}[s] & {% @z <- @\"b\" %}[s]) { Nil } }",
    ];
    for source in joined {
        Compiler::source_to_adt(source).unwrap_or_else(|error| panic!("{source}: {error}"));
    }
    let mixed = [
        "new s in { for ({% @y <- @\"a\" %}[s] & _ <= @\"b\") { Nil } }",
        "new s in { for (_ <<- @\"a\" & {% @y <- @\"b\" %}[s]) { Nil } }",
    ];
    for source in mixed {
        match Compiler::source_to_adt(source) {
            Err(InterpreterError::MixedJoinBindKinds { .. }) => {}
            result => panic!("expected a mixed join error for {source}: {result:?}"),
        }
    }
}
