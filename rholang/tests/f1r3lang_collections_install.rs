#![cfg(feature = "f1r3lang-ddl")]

use rholang::rust::interpreter::f1r3lang_ddl::theory_install_outcome;

fn theory(terms: &str) -> String {
    format!(
        "Theory T() {{ Types {{ E; K; V; }} Exports {{ E; }} Terms {{\n    Z . |- \"z\" : E;\n    A . |- \"a\" : K;\n    B . |- \"b\" : V;\n{terms} }} }}"
    )
}

fn installs(terms: &str) -> bool {
    theory_install_outcome("T", theory(terms).as_bytes()).is_ok()
}

fn refusal(terms: &str) -> String {
    theory_install_outcome("T", theory(terms).as_bytes()).expect_err("the install is refused")
}

#[test]
fn a_theory_with_a_separated_collection_installs() {
    for terms in [
        r#"    L . xs:List(E) |- "[" xs.*sep(",") "]" : E;"#,
        r#"    S . xs:Set(E) |- "{" xs.*sep(",") "}" : E;"#,
        r#"    G . xs:HashBag(E) |- "<" xs.*sep("|") ">" : E;"#,
        r#"    M . m:Map(K, V) |- "{" m.*sep(",") "}" : E;"#,
        r#"    M . m:Map(String, Int) |- "{" m.*sep(",") "}" : E;"#,
        r#"    F . a:List(K), b:List(V) |- "f" "(" a.*sep(",") ";" b.*sep(",") ")" : E;"#,
    ] {
        assert!(installs(terms), "{terms}");
    }
}

#[test]
fn a_collection_with_no_separator_is_refused_with_the_changed_text() {
    assert_eq!(
        refusal(r#"    L . xs:List(E) |- "[" xs "]" : E;"#),
        "grammar-not-admitted: production L has a collection with no separator, which has no table form yet"
    );
}

#[test]
fn a_separator_that_is_not_a_token_is_refused() {
    assert_eq!(
        refusal(r#"    L . xs:List(E) |- "[" xs.*sep("") "]" : E;"#),
        "grammar-not-admitted: production L has a collection whose separator is not a token, which has no table form yet"
    );
}

#[test]
fn more_than_four_collections_in_a_production_are_refused() {
    assert_eq!(
        refusal(
            r#"    F . a:List(E), b:List(E), c:List(E), d:List(E), e:List(E) |- "f" "(" a.*sep(",") ";" b.*sep(",") ";" c.*sep(",") ";" d.*sep(",") ";" e.*sep(",") ")" : E;"#
        ),
        "grammar-not-admitted: production F has more than four collections, which has no table form yet"
    );
}

#[test]
fn a_path_map_written_out_is_refused_before_the_table() {
    assert_eq!(
        refusal(r#"    M . m:PathMap(K, V) |- "{|" m.*sep(",") "|}" : E;"#),
        "elaboration-failed: 5:5: [argument-use] term `M` applies a separator projection to `m`, a path map, which has no table form yet"
    );
}

#[test]
fn a_refusal_is_the_same_each_time() {
    let terms = r#"    L . xs:List(E) |- "[" xs "]" : E;"#;
    assert_eq!(refusal(terms), refusal(terms));
}
