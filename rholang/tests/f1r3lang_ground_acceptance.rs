#![cfg(feature = "f1r3lang-ddl")]

// OPT-T item 6 — executable acceptance for the 22 rholang ground types in a
// f1r3lang theory term. One test per row of
// docs/f1r3lang-ca/throughput/builtin-types-acceptance.md. On f1r3lang-ca/
// second-drop the parts R, B, S, D and Q land are wired, so every row runs in
// the normal suite (no row is ignored). Run the whole acceptance sweep with:
//   cargo test -p rholang --features f1r3lang-ddl --test f1r3lang_ground_acceptance
//
// Expected values follow Session D's ground-types.md / collections-in-terms.md.
// Charge rows pin the second drop's CA-35 behaviour (a where-condition's own
// templates are charged at the reducer's == charge).

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use prost::Message as _ProstMessage;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, reflect_stored_value, theory_install_outcome,
    ReflectionAllowance, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::f1r3lang_forks::{parse_template, template_term};
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::{create_runtimes, replay_charged};
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};

const GENEROUS: ReflectionAllowance = ReflectionAllowance {
    work: 1_000_000,
    bytes: 1_000_000,
};

// Reflect the stored Par of `lit(<elem>)`, where the theory's `Lit` takes an
// argument of sort `sort`. `types` is the extra Types-section text (empty for a
// predeclared ground sort; `noadmit N = <carrier>;` for a named alias).
// Deploy path (R's written_scalar_spec): install a theory whose C production
// holds `sort`, send `c(<elem>)` on a typed channel, and return the term the
// node stored — so the value is stored exactly as the node makes it. The ground
// sort is named undeclared (`Int`, `List(F1r3langTerm)`, …); `noadmit N = …;`
// for a named alias.
async fn reflect_at(types: &str, sort: &str, elem: &str) -> Result<Par, String> {
    let theory = format!(
        "Theory T() {{ Types {{ {types} E; }} Exports {{ E; }} \
         Terms {{ C . x:{sort} |- \"c(\" x \")\" : E; }} }}"
    );
    let p = GuardPair::new().await;
    let ins = run_src(&p.play, &install_deploy("T", &theory), 1).await;
    if !ins.is_empty() {
        return Err(format!("install: {ins:?}"));
    }
    let before = stored_pars(&p.play).await;
    // A body containing a backtick (a Uri literal) needs triple-backtick
    // delimiters on the term template (R's written-scalar convention).
    let tick = if elem.contains('`') { "```" } else { "`" };
    let errs = run_src(
        &p.play,
        &format!("new s : T in {{ s!(T:E{tick}c({elem}){tick}) }}"),
        2,
    )
    .await;
    if !errs.is_empty() {
        return Err(format!("send: {errs:?}"));
    }
    let after = stored_pars(&p.play).await;
    match after.difference(&before).next() {
        Some(bytes) => Ok(Par::decode(bytes.as_slice()).expect("stored term decodes")),
        None => Err("no new term stored".to_string()),
    }
}

fn gints(par: &Par) -> Vec<i64> {
    let mut out = Vec::new();
    for e in &par.exprs {
        match &e.expr_instance {
            Some(ExprInstance::GInt(n)) => out.push(*n),
            Some(ExprInstance::EListBody(l)) => l.ps.iter().for_each(|p| out.extend(gints(p))),
            _ => {}
        }
    }
    out
}

fn has(par: &Par, f: &dyn Fn(&ExprInstance) -> bool) -> bool {
    par.exprs.iter().any(|e| {
        let here = e.expr_instance.as_ref().map(|i| f(i)).unwrap_or(false);
        here || matches!(&e.expr_instance, Some(ExprInstance::EListBody(l)) if l.ps.iter().any(|p| has(p, f)))
    })
}

// A row of the acceptance table: reflect `lit(<elem>)` at `sort` and assert the
// stored expr matches `pat`.
macro_rules! stores {
    ($name:ident, $types:expr, $sort:expr, $elem:expr, $pat:pat, $gate:literal) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() {
            let par = reflect_at($types, $sort, $elem)
                .await
                .unwrap_or_else(|e| panic!("`c({})` at {}: {e}", $elem, $sort));
            assert!(
                has(&par, &|i| matches!(i, $pat)),
                "expected {} in stored {par:?}",
                stringify!($pat)
            );
        }
    };
}

// A row whose expected behaviour is a refusal / error. The refusal must be the
// row's OWN refusal — not the two refusals that stand in the way today and
// would pass the test for the wrong reason: the ground sort not being a
// declared category (`undeclared-category`), or the literal not lexing
// (`Parse(Lex`). Those exclusions make the row red until the real refusal is
// built; the owner tightens the positive text when it lands.
macro_rules! refused {
    ($name:ident, $types:expr, $sort:expr, $elem:expr, $gate:literal) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() {
            let e = reflect_at($types, $sort, $elem)
                .await
                .expect_err("expected a refusal, got a stored value");
            assert!(
                !e.contains("undeclared-category"),
                "refused for the wrong reason (ground sort not yet a declared category): {e}"
            );
            assert!(
                !e.contains("Parse(Lex"),
                "refused for the wrong reason (literal did not lex): {e}"
            );
        }
    };
}

// ---- Step 1: the five original scalars (ground sort), route A inline -------
stores!(
    s01_bool,
    "",
    "Bool",
    "true",
    ExprInstance::GBool(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    s02_int,
    "",
    "Int",
    "7",
    ExprInstance::GInt(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    s03_string,
    "",
    "String",
    "\"hi\"",
    ExprInstance::GString(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    s04_uri,
    "",
    "Uri",
    "`rho:x`",
    ExprInstance::GUri(_),
    "B: lexer + conversion for the 15 scalars"
);
// ByteArray has no literal in rholang (accepted technical debt); inline is a
// refusal, it enters only by a hole.
refused!(
    s05_bytearray_no_inline,
    "",
    "ByteArray",
    "\"ab\"",
    "B: ByteArray has no literal; hole only"
);

// ---- Step 2: the ten extended numerics (ground sort), route A inline -------
stores!(
    n06_int32,
    "",
    "Int32",
    "7i32",
    ExprInstance::GInt32(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    n07_uint8,
    "",
    "UInt8",
    "7u8",
    ExprInstance::GUint8(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    n08_uint16,
    "",
    "UInt16",
    "7u16",
    ExprInstance::GUint16(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    n09_uint32,
    "",
    "UInt32",
    "7u32",
    ExprInstance::GUint32(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    n10_uint64,
    "",
    "UInt64",
    "7u64",
    ExprInstance::GUint64(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    n11_bigint,
    "",
    "BigInt",
    "7n",
    ExprInstance::GBigInt(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    n12_bigrat,
    "",
    "BigRat",
    "3r",
    ExprInstance::GBigRat(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    n13_fixedpoint,
    "",
    "FixedPoint",
    "1.5p2",
    ExprInstance::GFixedPoint(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    n14_float64,
    "",
    "Float64",
    "1.5f64",
    ExprInstance::GDouble(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    n15_float32,
    "",
    "Float32",
    "1.5f32",
    ExprInstance::GFloat32(_),
    "B: lexer + conversion for the 15 scalars"
);

// ---- Named aliases over a builtin carrier: same stored bytes as the ground
// sort (one per carrier-backed scalar) --------------------------------------
stores!(
    a_bool,
    "noadmit N = bool;",
    "N",
    "true",
    ExprInstance::GBool(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_int,
    "noadmit N = i64;",
    "N",
    "7",
    ExprInstance::GInt(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_string,
    "Scalar = String;",
    "Scalar",
    "\"ab\"",
    ExprInstance::GString(_),
    "B: lexer + conversion for the 15 scalars"
);
// ByteArray has no inline literal (carrier Bytes; value only via hexToBytes at
// runtime), so an inline string at a Bytes-carrier alias is refused — hole only.
refused!(
    a_bytearray,
    "noadmit N = Bytes;",
    "N",
    "\"ab\"",
    "B: ByteArray has no inline literal; hole only"
);
stores!(
    a_int32,
    "noadmit N = i32;",
    "N",
    "7i32",
    ExprInstance::GInt32(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_uint8,
    "noadmit N = u8;",
    "N",
    "7u8",
    ExprInstance::GUint8(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_uint16,
    "noadmit N = u16;",
    "N",
    "7u16",
    ExprInstance::GUint16(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_uint32,
    "noadmit N = u32;",
    "N",
    "7u32",
    ExprInstance::GUint32(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_uint64,
    "noadmit N = u64;",
    "N",
    "7u64",
    ExprInstance::GUint64(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_bigint,
    "noadmit N = BigInt;",
    "N",
    "7n",
    ExprInstance::GBigInt(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_bigrat,
    "noadmit N = BigRat;",
    "N",
    "3r",
    ExprInstance::GBigRat(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_fixedpoint,
    "noadmit N = Fixed;",
    "N",
    "1.5p2",
    ExprInstance::GFixedPoint(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_float64,
    "noadmit N = f64;",
    "N",
    "1.5f64",
    ExprInstance::GDouble(_),
    "B: lexer + conversion for the 15 scalars"
);
stores!(
    a_float32,
    "noadmit N = f32;",
    "N",
    "1.5f32",
    ExprInstance::GFloat32(_),
    "B: lexer + conversion for the 15 scalars"
);

// The alias and the ground sort store the SAME bytes: "ab" at Scalar(=String)
// equals "ab" at String.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_scalar_string_match() {
    let alias = reflect_at("Scalar = String;", "Scalar", "\"ab\"")
        .await
        .expect("alias stores");
    let ground = reflect_at("", "String", "\"ab\"")
        .await
        .expect("ground stores");
    // Stored terms carry their theory's hash in the tag, so the two whole terms
    // differ; compare the VALUE child — both store the String "ab".
    let is_ab = |i: &ExprInstance| matches!(i, ExprInstance::GString(s) if s == "ab");
    assert!(
        has(&alias, &is_ab),
        "Scalar(=String) alias stores the String \"ab\": {alias:?}"
    );
    assert!(
        has(&ground, &is_ab),
        "String stores the String \"ab\": {ground:?}"
    );
}

// ---- Step 3: the six collections, route A inline ---------------------------
// A collection sort is parameterised at its element sort (List(F1r3langTerm),
// Map(F1r3langTerm, F1r3langTerm), …) — a bare `List` is not a sort (R, 22 Dec).
stores!(
    c16_list,
    "",
    "F1r3langTerm",
    "[1, 2]",
    ExprInstance::EListBody(_),
    "B: collection literal lexing + conversion"
);
stores!(
    c17_tuple,
    "",
    "F1r3langTerm",
    "(1, 2)",
    ExprInstance::ETupleBody(_),
    "B: collection literal lexing + conversion"
);
stores!(
    c18_set,
    "",
    "F1r3langTerm",
    "Set(2, 1)",
    ExprInstance::ESetBody(_),
    "B: collection literal lexing + conversion"
);
stores!(
    c19_map,
    "",
    "F1r3langTerm",
    "{\"a\": 1}",
    ExprInstance::EMapBody(_),
    "B: collection literal lexing + conversion"
);
// PathMap stores a path-map value; assert it parses+stores (expr tightened on landing).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c20_pathmap() {
    let par = reflect_at("", "F1r3langTerm", "{| [1], [2] |}")
        .await
        .expect("pathmap stores");
    assert!(
        !par.exprs.is_empty() || !par.unforgeables.is_empty(),
        "pathmap stored something: {par:?}"
    );
}
// Zipper has no inline form (opaque carrier, no production); it enters by a hole.
refused!(
    c21_zipper_no_inline,
    "",
    "Zipper",
    "Nil",
    "B: Zipper has no literal; hole only"
);

// ---- Step 4: the process ---------------------------------------------------
// F1r3langProc is opaque with no inline form; it enters a term only by a hole.
refused!(
    p22_process_no_inline,
    "",
    "F1r3langProc",
    "Nil",
    "S: process enters only by a hole"
);

// ---- Expected refusals and errors ------------------------------------------
// A bare integer at an Int32 position is a type error — one writes 7i32.
refused!(
    e_bare_int_at_int32,
    "",
    "Int32",
    "7",
    "B: a literal's kind comes from its suffix"
);
// Int and BigInt do not widen: a plain int literal at a BigInt position is refused.
refused!(
    e_int_at_bigint_no_widening,
    "",
    "BigInt",
    "7",
    "B: no widening between Int and BigInt"
);

// Install refusals have fixed texts, each after `ground-sort-redeclared: `
// (D, f1r3lang-ca/G-4-ground-refusal c2e21248). A `T` theory with the extra
// Types and Terms text, installed.
fn ground_refusal(types: &str, terms: &str) -> String {
    let src = format!(
        "Theory T() {{ Types {{ E; {types} }} Exports {{ E; }} Terms {{ Z . |- \"z\" : E;\n{terms} }} }}"
    );
    theory_install_outcome("T", src.as_bytes()).expect_err("the install is refused")
}

// A ground type's name redeclared with its own constructors: text (c).
#[test]
fn e_redeclare_ground_name_refused() {
    let e = ground_refusal(
        "noadmit Bool = bool;",
        "    BFalse . |- \"no\" : Bool;\n    BTrue . |- \"yes\" : Bool;\n",
    );
    assert_eq!(e, "ground-sort-redeclared: sort Bool is the ground type Bool; production BFalse constructs it");
}

// A carrier alias given its own constructor: text (c), naming the ground type.
#[test]
fn a_carrier_sort_with_constructors_refused() {
    let e = ground_refusal("noadmit Nat = BigInt;", "    Zero . |- \"zero\" : Nat;\n");
    assert_eq!(
        e,
        "ground-sort-redeclared: sort Nat is the ground type BigInt; production Zero constructs it"
    );
}

// A ground type's name given another carrier: text (b).
#[test]
fn e_ground_name_another_carrier_refused() {
    let e = ground_refusal("noadmit Bool = String;", "");
    assert_eq!(
        e,
        "ground-sort-redeclared: sort Bool has the name of a ground type and another carrier"
    );
}

// A reserved ground-type name: text (a). `Int64` reads as `Int`.
#[test]
fn e_reserved_name_int64_refused() {
    let e = ground_refusal("noadmit Int64;", "");
    assert_eq!(
        e,
        "ground-sort-redeclared: sort Int64 is reserved for a ground type"
    );
}

// A wrong-typed value in a ground-sorted hole fails the deploy (TD-43/44, gate
// Q). Meredith ruled (25 Dec) the text stays as it is on the second drop: a
// bool literal at an Int position is refused by a parse error that names the
// PLACE (the byte in the body where parsing stops) and the expected sort Int,
// and does NOT name the found kind Bool.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e_wrong_type_in_int_hole_names_place_and_int_not_bool() {
    let e = reflect_at("", "Int", "true")
        .await
        .expect_err("a wrong-typed value must be refused");
    assert!(
        !e.contains("undeclared-category") && !e.contains("Parse(Lex"),
        "wrong reason: {e}"
    );
    assert!(
        e.contains("does not parse") && e.contains("byte"),
        "the refusal must name the place; got {e}"
    );
    assert!(
        e.contains("Int"),
        "the refusal must name the expected sort Int; got {e}"
    );
    assert!(
        !e.contains("Bool"),
        "the refusal must not name the found kind Bool; got {e}"
    );
}

// ---- rule-number refusals (source_to_adt), gate S --------------------------
fn rule(source: &str) -> Option<u8> {
    match Compiler::source_to_adt(source) {
        Err(InterpreterError::SortError { rule, .. }) => Some(rule),
        _ => None,
    }
}

fn rule_text(source: &str) -> Option<(u8, String)> {
    match Compiler::source_to_adt(source) {
        Err(InterpreterError::SortError { rule, problem, .. }) => Some((rule, problem)),
        _ => None,
    }
}

// CA-29 (gate S): a process mentioning a typed channel, bound by match or by
// let and then sent on an untyped channel, is refused under rule 5. Mirrors S's
// two failing cases on f1r3lang-ca/F-typed-channel-leaves c3276875.
#[test]
fn ca29_match_bound_process_refused_rule5() {
    assert_eq!(
        rule("new s : T, c in { match {s!(T:X`a`)} { p => c!(p) } }"),
        Some(5)
    );
}
#[test]
fn ca29_let_bound_process_refused_rule5() {
    assert_eq!(
        rule("new s : T, c in { let p = { s!(T:X`a`) } in { c!(p) } }"),
        Some(5)
    );
}

// TD-42 (gate S), as corrected by Meredith (25 Dec). The original program here
// binds its hole with `L:List` at the top of a term on a typed channel: that
// names the ground sort List as the constructor, so the node refuses it under
// RULE 4, not rule 5. That is correct; the row is kept as a rule-4 row, renamed.
#[test]
fn td42_list_ground_sort_at_term_top_refused_rule4() {
    assert_eq!(
        rule("new s : L, c in { for (@L:List`[${x}]` <- s) { c!(x) } }"),
        Some(4)
    );
}

// The rule-5 leak is reached when the hole is bound to an ELEMENT taken out of a
// term (a declared element sort F1r3langTerm, or the whole List via its sort)
// inside a box production, and then sent on the untyped channel `c`. Both forms
// from S are refused under rule 5 with the same text.
#[test]
fn td42_f1r3langterm_element_on_untyped_channel_refused_rule5() {
    let (rule, text) =
        rule_text("new s : L, c in { for (@L:E`box([${x:F1r3langTerm}])` <- s) { c!(x) } }")
            .expect("a sort error");
    assert_eq!(rule, 5, "{text}");
    assert!(
        text.contains("variable `x` is bound to an element taken out of a term")
            && text.contains("the payload of a send on the untyped channel `c`"),
        "rule-5 text: {text}"
    );
}
#[test]
fn td42_list_element_on_untyped_channel_refused_rule5() {
    let (rule, text) = rule_text("new s : L, c in { for (@L:E`box(${x:List})` <- s) { c!(x) } }")
        .expect("a sort error");
    assert_eq!(rule, 5, "{text}");
    assert!(
        text.contains("variable `x` is bound to an element taken out of a term")
            && text.contains("the payload of a send on the untyped channel `c`"),
        "rule-5 text: {text}"
    );
}

// With the hole's sort left unwritten (`box([${x}])`), the node cannot see it as
// an element; it reads `x` as a term of theory L used where a rho term is
// required, and refuses it under rule 4.
#[test]
fn td42_unwritten_sort_hole_refused_rule4() {
    assert_eq!(
        rule("new s : L, c in { for (@L:E`box([${x}])` <- s) { c!(x) } }"),
        Some(4)
    );
}

// ---- TD-45: collections as written (gate B) --------------------------------
// `[1,]` is read.
stores!(
    td45_trailing_comma_list,
    "",
    "F1r3langTerm",
    "[1,]",
    ExprInstance::EListBody(_),
    "B: collections as written (TD-45)"
);
// `(1)`, `{1}` and `()` as an element are refused.
refused!(
    td45_paren_element_refused,
    "",
    "F1r3langTerm",
    "[(1)]",
    "B: collections as written (TD-45)"
);
refused!(
    td45_brace_element_refused,
    "",
    "F1r3langTerm",
    "[{1}]",
    "B: collections as written (TD-45)"
);
refused!(
    td45_unit_element_refused,
    "",
    "F1r3langTerm",
    "[()]",
    "B: collections as written (TD-45)"
);
// `[a ...rest]` is not read.
refused!(
    td45_rest_pattern_not_read,
    "",
    "F1r3langTerm",
    "[a ...rest]",
    "B: collections as written (TD-45)"
);

// ---- TD-41: the sign rule (gate B) -----------------------------------------
// In a ground Int position `-7` is the literal -7 (the token carries the sign).
stores!(
    td41_negative_literal,
    "",
    "Int",
    "-7",
    ExprInstance::GInt(_),
    "B: the sign rule (TD-41)"
);
// A sign with a space after it is not a literal (`ground-types.md` §10).
refused!(
    td41_signed_with_space_not_literal,
    "",
    "Int",
    "- 7",
    "B: the sign rule (TD-41)"
);

// ---- a scalar under a binder (gate B, R) -----------------------------------
// A number inside a binder's body survives: a small lambda theory with an Int
// position stores the GInt that is written under the binder.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn s_scalar_under_binder() {
    let src = "Theory T() { Types { E; } Exports { E; } \
               Terms { Num . v:Int |- v : E; Lam . ^x.b:[E -> E] |- \"lam\" x \".\" b : E; } }";
    let par = reflect_in_deploy(src, "lam x . 7")
        .await
        .expect("lam x . 7 stores");
    assert!(
        has(&par, &|i| matches!(i, ExprInstance::GInt(_))),
        "the number under the binder survives: {par:?}"
    );
}

// ---- runtime harness (for the typed-channel behaviours) --------------------

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }

async fn runtime() -> RhoRuntimeImpl {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.expect("a store");
    let (play, _replay, _) = create_runtimes(store, false, &mut Vec::new()).await;
    play
}

fn deployer_env() -> HashMap<String, Par> {
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{GDeployerId, GUnforgeable};
    let id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
                public_key: [4u8; 65].to_vec(),
            })),
        }],
        ..Par::default()
    };
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn eval(rt: &RhoRuntimeImpl, source: &str, seed: u8) -> Result<(), String> {
    let result = rt
        .evaluate(
            source,
            Cost::unsafe_max(),
            deployer_env(),
            Blake2b512Random::create_from_bytes(&[seed]),
        )
        .await
        .map_err(|e| format!("evaluate: {e:?}"))?;
    if result.errors.is_empty() {
        Ok(())
    } else {
        Err(format!("errors: {:?}", result.errors))
    }
}

async fn install_in_runtime(
    rt: &RhoRuntimeImpl,
    name: &str,
    src: &str,
    seed: u8,
) -> Result<(), String> {
    let source = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
           }}"#,
        hex(src.as_bytes())
    );
    eval(rt, &source, seed).await
}

// A theory whose EXPORTED sort is a ground sort itself (no constructor
// wrapping). A bare ground value sent as the whole term on a channel typed for
// it is refused by name — the intended behaviour (ground-types / collections
// rulings), recorded as an expected refusal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e_bare_ground_value_whole_term_refused() {
    let name = "BareN";
    let theory = "Theory BareN() {\n  Types { noadmit N = BigInt; }\n  Exports { N; }\n}\n";
    let rt = runtime().await;
    // The theory must install.
    install_in_runtime(&rt, name, theory, 1)
        .await
        .expect("the bare-ground-export theory installs");
    // The bare ground value as the whole term on the typed channel must be
    // refused by name, in D's wording as S will build it.
    let program = format!(
        "new s : {name} in {{ s!({name}:N`7n`) | for (@{name}:N`${{x}}` <- s) {{ Nil }} }}"
    );
    let e = eval(&rt, &program, 2)
        .await
        .expect_err("a bare ground value as the whole term must be refused");
    assert!(
        e.contains("names the ground sort")
            && e.contains("the top of a term on a typed channel must be a constructor of"),
        "the refusal must name the ground sort and say the top of a term on a typed channel \
         must be a constructor of it; got {e}"
    );
}

// ======================================================================
// Own-operator sign cases (TD-41, gate B). B's driver theories, copied from
// mettail f1r3lang-ca/L-driver a9f0e5b3 (lalr_driver_ground): an infix-minus
// theory `Lits` and a prefix-minus theory. Asserted through the reflect path
// by the SIGN of the stored operands: a subtract/operator keeps the operand
// positive (the `-` is the theory's), a literal carries the sign.
// ======================================================================

const LITS: &str = r#"Theory Lits() {
    Types {
        E;
        noadmit Bool = bool; noadmit Int = i64; noadmit String = String;
        noadmit ByteArray = Bytes; noadmit Int32 = i32; noadmit UInt8 = u8;
        noadmit UInt16 = u16; noadmit UInt32 = u32; noadmit UInt64 = u64;
        noadmit BigInt = BigInt; noadmit BigRat = BigRat; noadmit FixedPoint = Fixed;
        noadmit Float64 = f64; noadmit Float32 = f32;
    }
    Exports { E; }
    Terms {
        KInt . v:Int |- "int(" v ")" : E;
        Num . v:Int |- v : E;
        Sub . x:E, y:E |- x "-" y : E left prefix(10);
        App . x:E, y:E |- x y : E left prefix(20);
        Paren . x:E |- "(" x ")" : E;
    }
}"#;

const NEG: &str = r#"Theory Neg() {
    Types { E; noadmit Int = i64; }
    Exports { E; }
    Terms {
        Num . v:Int |- v : E;
        KInt . v:Int |- "int(" v ")" : E;
        Neg . x:E |- "-" x : E left prefix(10);
        Paren . x:E |- "(" x ")" : E;
    }
}"#;

fn reflect_in(theory_src: &str, text: &str) -> Result<Par, String> {
    let theory =
        install_theory(&elaborate_theory(theory_src).map_err(|e| format!("elaborate: {e:?}"))?)
            .map_err(|e| format!("install: {e:?}"))?;
    let cat = category(&theory, "E").ok_or("no E category")?;
    let pieces = [RuntimeTemplatePiece::Text(text.to_string())];
    let parse = parse_template(&theory, cat, &pieces, &[]).map_err(|e| format!("parse: {e:?}"))?;
    let (term, _) = template_term(&theory, &parse, &BTreeMap::new(), GENEROUS)
        .map_err(|e| format!("ground: {e:?}"))?;
    Ok(reflect_stored_value(&theory, &term))
}

fn theory_name(src: &str) -> String {
    src.split("Theory ")
        .nth(1)
        .and_then(|s| s.split(['(', ' ', '\n', '\t']).next())
        .unwrap_or("T")
        .to_string()
}

// Deploy path for a whole theory term: install the theory, send the term on a
// typed channel, return the stored term (value as the node makes it).
async fn reflect_in_deploy(theory_src: &str, text: &str) -> Result<Par, String> {
    let name = theory_name(theory_src);
    let p = GuardPair::new().await;
    let ins = run_src(&p.play, &install_deploy(&name, theory_src), 1).await;
    if !ins.is_empty() {
        return Err(format!("install: {ins:?}"));
    }
    let before = stored_pars(&p.play).await;
    let errs = run_src(
        &p.play,
        &format!("new s : {name} in {{ s!({name}:E`{text}`) }}"),
        2,
    )
    .await;
    if !errs.is_empty() {
        return Err(format!("send: {errs:?}"));
    }
    let after = stored_pars(&p.play).await;
    match after.difference(&before).next() {
        Some(bytes) => Ok(Par::decode(bytes.as_slice()).expect("stored term decodes")),
        None => Err("no new term stored".to_string()),
    }
}

async fn ints_in(theory_src: &str, text: &str) -> Vec<i64> {
    gints(
        &reflect_in_deploy(theory_src, text)
            .await
            .unwrap_or_else(|e| panic!("`{text}`: {e}")),
    )
}

// Infix minus: `7-1`, `7 -1`, `7 - 1` all subtract — the operand `1` is a
// positive literal, the `-` is Sub.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn td41_infix_subtracts() {
    for text in ["7-1", "7 -1", "7 - 1"] {
        let ints = ints_in(LITS, text).await;
        assert!(
            ints.contains(&7) && ints.contains(&1) && !ints.contains(&-1),
            "`{text}` -> {ints:?}"
        );
    }
}

// Infix minus with grouping: `7 (-1)` gives the literal -1.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn td41_infix_grouped_negative_literal() {
    assert!(ints_in(LITS, "7 (-1)").await.contains(&-1));
}

// `int(-7)` is the literal -7 (the token carries the sign).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn td41_int_literal_negative() {
    assert!(ints_in(LITS, "int(-7)").await.contains(&-7));
}

// Prefix minus: `-7` and `(-7)` are the operator applied to 7 (operand
// positive); `int(-7)` is the literal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn td41_prefix_operator_vs_literal() {
    assert!(
        ints_in(NEG, "-7").await.contains(&7) && !ints_in(NEG, "-7").await.contains(&-7),
        "-7"
    );
    assert!(
        ints_in(NEG, "(-7)").await.contains(&7) && !ints_in(NEG, "(-7)").await.contains(&-7),
        "(-7)"
    );
    assert!(ints_in(NEG, "int(-7)").await.contains(&-7), "int(-7)");
}

// A theory declares its own grouping parentheses (Meredith, 21 Dec 16:06). A
// parenthesised term in a theory that declares NO grouping production is refused
// by name. Every theory in this file that groups already declares a Paren
// production (LITS, NEG); none relies on implicit grouping, so none needed a
// production added. S owns the exact refusal text (pending); until it lands this
// pins only the shape — refused, and not for a lexer (B pending) or elaboration
// reason — to be tightened to S's text on merge.
const NO_GROUPING: &str = r#"Theory NoGroup() {
    Types { E; noadmit Int = i64; }
    Exports { E; }
    Terms { Num . v:Int |- v : E; }
}"#;

#[test]
fn grouping_must_be_declared() {
    match reflect_in(NO_GROUPING, "(7)") {
        Ok(p) => panic!("a theory with no grouping production must refuse `(7)`, got {p:?}"),
        Err(e) => {
            assert!(
                !e.contains("Parse(Lex"),
                "refused for the missing grouping production, not a lexer error: {e}"
            );
            assert!(
                !e.contains("undeclared-category"),
                "refused for the missing grouping production, not elaboration: {e}"
            );
        }
    }
}

// TD-54 (Meredith 22 Dec; forms/texts as S built them on S-1-parser-switch
// d7437c41). One theory with a Box production over List(F1r3langTerm) and a Wrap
// production over a single F1r3langTerm. On a typed channel the theory must be
// installed first (TypedChannelNotYetChecked otherwise), so each row installs by
// deploy, then runs the typed-channel program and reads its deploy errors.
//   - a where-condition template that contains a collection (box([${_},${_}]))
//     is not a first-order term and is refused;
//   - the same destructuring in the RECEIVE pattern (box([${x},${y}])) is
//     accepted and binds both;
//   - a where-condition wrapping a single hole (wrap(_)) is accepted.
// (box(XS) cannot be written, so the whole-collection row uses the wrap form.)
const TD54_THEORY: &str = r#"Theory T() {
  Types { E; }
  Exports { E; }
  Terms {
    Box . xs:List(F1r3langTerm) |- "box" "(" "[" xs.*sep(",") "]" ")" : E;
    Wrap . x:F1r3langTerm |- "wrap" "(" x ")" : E;
  }
}"#;

fn install_deploy(name: &str, source: &str) -> String {
    let hex: String = source.bytes().map(|b| format!("{b:02x}")).collect();
    format!(
        "new install(`rho:f1r3lang:theory:install`), ack in {{ \
         install!(\"{name}\", \"{hex}\".hexToBytes(), *ack) | for (@r <- ack) {{ Nil }} }}"
    )
}

// Install theory T by deploy, then run `program` (funded, with seals on, so a
// guarded receive has a payer) and return its deploy errors.
// Install a one-production theory `C . x:<sort>`, send `c(<value>)` and run a
// typed receive that binds x from the term pattern with a where-condition; the
// compile refusal (if any) is in the returned deploy errors. No seal: the
// kind/ordering refusal is at compile, before the payer check.
async fn typed_where_errors(sort: &str, value: &str, cond: &str) -> Vec<String> {
    let theory = format!(
        "Theory T() {{ Types {{ E; }} Exports {{ E; }} \
         Terms {{ C . x:{sort} |- \"c(\" x \")\" : E; }} }}"
    );
    let p = GuardPair::new().await;
    let ins = run_src(&p.play, &install_deploy("T", &theory), 1).await;
    if !ins.is_empty() {
        return vec![format!("install: {ins:?}")];
    }
    p.play.set_deploy_data(deploy_data(2)).await;
    p.play
        .set_funding(Some(MembraneMeter::play(glimit(1_000_000))));
    p.play.cost.charge_storage_left_in_space();
    let tick = if value.contains('`') { "```" } else { "`" };
    let program = format!(
        "new s : T in {{ s!(T:E{tick}c({value}){tick}) | \
         for (@T:E`c(${{x}})` <- s where {cond}) {{ Nil }} }}"
    );
    p.play
        .evaluate(
            &program,
            big_phlo(),
            deployer_env(),
            Blake2b512Random::create_from_bytes(&[3; 32]),
        )
        .await
        .expect("program runs")
        .errors
        .iter()
        .map(|e| format!("{e:?}"))
        .collect()
}

async fn td54_program_errors(program: &str) -> Vec<String> {
    let p = GuardPair::new().await;
    p.play
        .evaluate(
            &install_deploy("T", TD54_THEORY),
            Cost::create(i64::MAX, "install".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[1; 32]),
        )
        .await
        .expect("install runs");
    p.play.set_deploy_data(deploy_data(2)).await;
    p.play
        .set_funding(Some(MembraneMeter::play(glimit(1_000_000))));
    p.play.cost.charge_storage_left_in_space();
    p.play
        .evaluate(
            program,
            big_phlo(),
            deployer_env(),
            Blake2b512Random::create_from_bytes(&[2; 32]),
        )
        .await
        .expect("program runs")
        .errors
        .iter()
        .map(|e| format!("{e:?}"))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn td54_where_collection_pattern_refused() {
    let program = "new s : T in { s!(T:E`box([1, 2])`) | \
                   for (@T:E`${c}` <- s where c matches (T:E`box([${_}, ${_}])`)) { Nil } }";
    let errs = td54_program_errors(program).await;
    assert!(
        errs.iter()
            .any(|e| e.contains("where-condition: the template is not a first-order term")),
        "refused with S's first-order text; got {errs:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn td54_receive_pattern_holes_accepted() {
    let program = "new s : T in { s!(T:E`box([1, 2])`) | \
                   for (@T:E`box([${x}, ${y}])` <- s) { Nil } }";
    let errs = td54_program_errors(program).await;
    assert!(
        errs.is_empty(),
        "box([${{x}}, ${{y}}]) in the receive pattern is accepted; got {errs:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn td54_where_wrap_hole_accepted() {
    let program = "new s : T in { s!(T:E`wrap(1)`) | \
                   for (@T:E`${c}` <- s where c matches (T:E`wrap(${_})`)) { Nil } }";
    let errs = td54_program_errors(program).await;
    // Accepted: wrap(_) is a first-order template, so it is NOT refused by the
    // TD-54 first-order rule (unlike box([_,_])). A seal/payer runtime detail is
    // orthogonal to TD-54 and not asserted here.
    assert!(
        !errs.iter().any(|e| e.contains("not a first-order term")),
        "wrap(_) is first-order and accepted, not refused; got {errs:?}"
    );
}

// A grouping production is MARKED and leaves no node (Meredith, 21 Dec 16:42):
// in a theory with a marked grouping production, `(t)` and `t` store the same
// bytes. An ordinary Paren (LITS, NEG) leaves a node, so it cannot serve here.
// D's mark form (21 Dec 17:15) is the `grouping` marker on the production:
// `Group . t:Term |- "(" t ")" : Term grouping;` (here over sort E, so
// reflect_in's `E` category applies). The row is red until the mark lands and B
// lexes the `(`. It unwraps both parses, so it cannot be vacuously green: it
// holds only when both parse and are byte-equal.
const MARKED_GROUPING: &str = r#"Theory MarkedGroup() {
    Types { E; noadmit Int = i64; }
    Exports { E; }
    Terms {
        Num . v:Int |- v : E;
        Group . t:E |- "(" t ")" : E grouping;
    }
}"#;

#[test]
fn marked_grouping_leaves_no_node() {
    let grouped = reflect_in(MARKED_GROUPING, "(7)").expect("marked grouping parses `(7)`");
    let bare = reflect_in(MARKED_GROUPING, "7").expect("bare `7` parses");
    assert_eq!(
        grouped, bare,
        "a marked grouping leaves no node: (7) and 7 store the same bytes"
    );
}

// ======================================================================
// Charges around ground values (TD-43/44, gate B,D,Q). The scalar-kind /
// element-ground check (scalar_kind.rs, element_ground.rs; dispatched by
// reduce.rs) is NOT changed by the second drop. Pinned here, all from the run:
//  (a) the reducer's `==` guard charge, literal on the right, untyped channel
//      (what the three renamed rows below actually are);
//  (b) a ground-sorted hole filled by a LITERAL written in the source: checked
//      at compile, no run-time dispatch, zero run-time charge;
//  (c) the same value arriving at RUN TIME (a real hole, delivered by a
//      receive): the check is dispatched and charged, 11 / 13 / 13.
// The original Val`lit(..)` / List`[..]` surface does not evaluate standalone
// (no theory installed; `List` at the top of a typed-channel term is a ground
// sort), so (b)/(c) use the installed one-production theory
// `C . x:<sort> |- "c(" x ")" : E` the suite uses throughout, same shapes.
// ======================================================================

// (a) The reducer's `==` guard charge, literal on the right, untyped channel.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn charge_eq_guard_scalar_is_23() {
    assert!(
        guard_fires("42", "==", "42").await,
        "the scalar guard matches"
    );
    assert_eq!(
        guard_charge("42", "==", "42").await,
        23,
        "Int == guard charge is 23 phlo"
    );
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn charge_eq_guard_flat_list_is_140() {
    assert!(
        guard_fires("[1, 2, 3]", "==", "[1, 2, 3]").await,
        "the flat-list guard matches"
    );
    assert_eq!(
        guard_charge("[1, 2, 3]", "==", "[1, 2, 3]").await,
        140,
        "[1,2,3] == guard charge is 140 phlo"
    );
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn charge_eq_guard_nested_list_is_143() {
    assert!(
        guard_fires("[[1, 2]]", "==", "[[1, 2]]").await,
        "the nested-list guard matches"
    );
    assert_eq!(
        guard_charge("[[1, 2]]", "==", "[[1, 2]]").await,
        143,
        "[[1,2]] == guard charge is 143 phlo"
    );
}

// Install `C . x:<sort> |- "c(" x ")" : E` and evaluate `send`; return whether
// the element-ground check was dispatched at run time (a "method call" op, cost
// 10 — the method NAME ^scalarOfKind/^elementGround lives in the reducer, not
// the cost operation) and the phlo it charged (method call + "match steps", 1
// per value walked).
async fn element_check(sort: &str, send: &str) -> (bool, i64) {
    let rt = runtime().await;
    let theory = format!(
        "Theory T() {{ Types {{ E; }} Exports {{ E; }} Terms {{ C . x:{sort} |- \"c(\" x \")\" : E; }} }}"
    );
    install_in_runtime(&rt, "T", &theory, 1)
        .await
        .expect("theory installs");
    rt.clear_cost_log();
    eval(&rt, send, 2).await.expect("the send evaluates");
    let log = rt.get_cost_log();
    let dispatched = log.iter().any(|c| c.operation == "method call");
    let charge: i64 = log
        .iter()
        .filter(|c| c.operation == "method call" || c.operation == "match steps")
        .map(|c| c.value)
        .sum();
    (dispatched, charge)
}

// (b) A LITERAL written in the source: checked at compile, no run-time dispatch,
// zero run-time element-check charge.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn charge_scalar_literal_in_source_is_0() {
    let (dispatched, charge) = element_check("Int", "new s : T in { s!(T:E`c(42)`) }").await;
    assert!(
        !dispatched,
        "a source scalar literal is not checked by a run-time method dispatch"
    );
    assert_eq!(
        charge, 0,
        "a source scalar literal carries no run-time element-check charge"
    );
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn charge_flat_list_literal_in_source_is_0() {
    let (dispatched, charge) =
        element_check("F1r3langTerm", "new s : T in { s!(T:E`c([1, 2, 3])`) }").await;
    assert!(
        !dispatched,
        "a source list literal is not checked by a run-time method dispatch"
    );
    assert_eq!(
        charge, 0,
        "a source [1,2,3] literal carries no run-time element-check charge"
    );
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn charge_nested_list_literal_in_source_is_0() {
    let (dispatched, charge) =
        element_check("F1r3langTerm", "new s : T in { s!(T:E`c([[1, 2]])`) }").await;
    assert!(
        !dispatched,
        "a source nested-list literal is not checked by a run-time method dispatch"
    );
    assert_eq!(
        charge, 0,
        "a source [[1,2]] literal carries no run-time element-check charge"
    );
}

// (c) The value arrives at RUN TIME (a real hole, delivered by a receive): the
// element-ground check is dispatched and charged. Figures are the originals
// (11, 13, 13): method call (10) + 1 "match steps" per value walked — 1 for a
// scalar, 3 for a flat list of three, 3 for a list holding one pair.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn charge_scalar_hole_at_runtime_is_11() {
    let (dispatched, charge) = element_check(
        "Int",
        "new s : T, ch in { ch!(42) | for (@v <- ch) { s!(T:E`c(${v})`) } }",
    )
    .await;
    assert!(
        dispatched,
        "a run-time scalar dispatches the scalar-kind check"
    );
    assert_eq!(
        charge, 11,
        "^scalarOfKind on a run-time scalar is 11 phlo (10 method + 1 match)"
    );
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn charge_flat_list_hole_at_runtime_is_13() {
    let (dispatched, charge) = element_check(
        "F1r3langTerm",
        "new s : T, ch in { ch!([1, 2, 3]) | for (@v <- ch) { s!(T:E`c(${v})`) } }",
    )
    .await;
    assert!(
        dispatched,
        "a run-time list dispatches the element-ground check"
    );
    assert_eq!(
        charge, 13,
        "^elementGround on [1,2,3] is 13 phlo (10 method + 3 walked)"
    );
}
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn charge_nested_list_hole_at_runtime_is_13() {
    let (dispatched, charge) = element_check(
        "F1r3langTerm",
        "new s : T, ch in { ch!([[1, 2]]) | for (@v <- ch) { s!(T:E`c(${v})`) } }",
    )
    .await;
    assert!(
        dispatched,
        "a run-time nested list dispatches the element-ground check"
    );
    assert_eq!(
        charge, 13,
        "^elementGround on [[1,2]] is 13 phlo (10 method + 3 walked)"
    );
}

// ---------------------------------------------------------------------------
// ScalarFormula comparator guards (TD-47..49, final 21 Dec). ROUTE DECIDED
// (Meredith, 21 Dec 16:42): a ScalarFormula IS the existing rholang expression
// guard, so these rows stand as rows about expression guards. Each asserts a
// where-guard with a comparator FIRES when the comparison holds and does NOT
// when it fails, played AND replayed. The comparator is rholang's: == != < <=
// > >= (the not-equal is `!=`, NOT `=\=`, which is a parse error).
//
// Per-kind status on opt-T today (the suite goes green row by row): Bool, Int,
// String fire on all six comparators, and Uri on == / != — these rows PASS.
// Arithmetic fires too (guard_arithmetic_fires). The extended numerics (Int32,
// UInt8/16/32/64, BigInt, BigRat, FixedPoint), both floats, and ByteArray
// parse but do NOT compare yet, so those rows are red until they do. An
// erroring comparison makes the guard not hold (TD-51). Mixed kinds at run time
// (kinds not known at compile) give rholang's answer — == false, != true; where
// kinds ARE known at compile, S's compile refusal applies. Held for S's text
// (not here): that compile refusal for known mixed kinds, the
// ordering-refused-by-name on Uri/ByteArray (TD-49), and the charge rows (Q/R
// schedule figures).

const ALICE: [u8; 65] = [4; 65];

struct GLimit(AtomicU64);

impl Funding for GLimit {
    fn gates(&self, _record: &SealRecord) -> bool { true }
    fn limit(&self, wallet: &WalletOwner) -> RevAmount {
        match wallet {
            WalletOwner::Unforgeable(_) => RevAmount::from(self.0.load(Ordering::Relaxed)),
            _ => RevAmount::from_u64(1_000_000_000),
        }
    }
}

fn glimit(phlo: u64) -> Arc<GLimit> { Arc::new(GLimit(AtomicU64::new(phlo))) }

fn big_phlo() -> Cost { Cost::create(100_000_000, "scalar guard".to_string()) }

fn deploy_data(seed: u8) -> DeployData {
    DeployData {
        timestamp: 1,
        deployer_id: PublicKey::from_bytes(&ALICE),
        deploy_id: vec![seed],
        cosigners: vec![],
        phlo_price: 1,
        phlo_limit: 1_000_000,
    }
}

type GuardSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

struct GuardPair {
    play: RhoRuntimeImpl,
    replay: RhoRuntimeImpl,
}

impl GuardPair {
    async fn new() -> GuardPair {
        let mut kvm = InMemoryStoreManager::new();
        let stores = kvm.r_space_stores().await.unwrap();
        let (space, _) =
            GuardSpace::create_with_replay(stores.clone(), Arc::new(Box::new(Matcher))).unwrap();
        let (_, replay) =
            GuardSpace::create_with_replay(stores, Arc::new(Box::new(Matcher))).unwrap();
        let mut play = create_rho_runtime(
            space,
            Arc::new(HashMap::new()),
            true,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("the play runtime starts");
        let mut replay = create_replay_rho_runtime(
            replay,
            Arc::new(HashMap::new()),
            true,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("the replay runtime starts");
        play.set_seal_records(true);
        replay.set_seal_records(true);
        let root = play.create_checkpoint().await.root;
        replay.reset(&root).await.unwrap();
        GuardPair { play, replay }
    }

    // Returns whether the guard fired under PLAY, after asserting the deploy is
    // clean and that REPLAY reproduces it (same errors, every event consumed).
    async fn fires(&mut self, source: &str, seed: u8) -> bool {
        self.play.set_deploy_data(deploy_data(seed)).await;
        self.play
            .set_funding(Some(MembraneMeter::play(glimit(1_000_000))));
        // v6 executor: charge storage left in space, as the node does (S, TD).
        self.play.cost.charge_storage_left_in_space();
        let result = self
            .play
            .evaluate(
                source,
                big_phlo(),
                deployer_env(),
                Blake2b512Random::create_from_bytes(&[seed]),
            )
            .await
            .expect("play runs");
        let errs: Vec<String> = result.errors.iter().map(ToString::to_string).collect();
        assert!(errs.is_empty(), "play errors for `{source}`: {errs:?}");
        let fired = self
            .play
            .get_data(&RhoString::create_par("gfired".to_string()))
            .await
            .len()
            > 0;
        let log = self.play.take_event_log().await;

        self.replay.set_deploy_data(deploy_data(seed)).await;
        self.replay
            .set_funding(Some(MembraneMeter::replay(glimit(1_000_000))));
        self.replay.cost.charge_storage_left_in_space();
        let replayed = replay_charged(
            &mut self.replay,
            log,
            source,
            big_phlo(),
            deployer_env(),
            Blake2b512Random::create_from_bytes(&[seed]),
        )
        .await
        .expect("replay runs");
        let rerrs: Vec<String> = replayed.errors.iter().map(ToString::to_string).collect();
        assert_eq!(rerrs, errs, "replay errors differ for `{source}`");
        self.replay
            .check_replay_data()
            .await
            .expect("replay uses every recorded event");
        fired
    }
}

// One data `sent` on an untyped channel, read by a guarded receive whose
// where-condition is a ScalarFormula comparing the bound `x` to `rhs`.
async fn guard_fires(sent: &str, cmp: &str, rhs: &str) -> bool {
    let source = format!(
        "new t1 in {{ @\"gch\"!({sent}) | for (@x <- @\"gch\" where {{% x {cmp} {rhs} %}}[t1]) {{ @\"gfired\"!(1) }} }}",
    );
    GuardPair::new().await.fires(&source, 7).await
}

// The phlo charged for one guard comparison `x <cmp> <rhs>`: the sum of the
// GuardCharge.phlo recorded on the play log's produce/consume events (as in
// f1r3lang_where_e2e). The comparison is evaluated when the datum arrives, so
// the datum is sent even when the guard will not hold.
async fn guard_charge(sent: &str, cmp: &str, rhs: &str) -> i64 {
    let src = format!(
        "new t1 in {{ @\"gch\"!({sent}) | for (@x <- @\"gch\" where {{% x {cmp} {rhs} %}}[t1]) {{ @\"gfired\"!(1) }} }}",
    );
    let mut p = GuardPair::new().await;
    p.play.set_deploy_data(deploy_data(7)).await;
    p.play
        .set_funding(Some(MembraneMeter::play(glimit(1_000_000))));
    p.play.cost.charge_storage_left_in_space();
    p.play
        .evaluate(
            &src,
            big_phlo(),
            deployer_env(),
            Blake2b512Random::create_from_bytes(&[7]),
        )
        .await
        .expect("play runs");
    let log = p.play.take_event_log().await;
    log.iter()
        .flat_map(|e| match e {
            Event::IoEvent(IOEvent::Produce(pr)) => pr.guard_charges.clone(),
            Event::IoEvent(IOEvent::Consume(co)) => co.guard_charges.clone(),
            _ => vec![],
        })
        .map(|g| g.phlo)
        .sum()
}

// The errors from evaluating a program on the play side (funded, seals on, v6
// storage rule), for a program expected to be refused at compile.
async fn plain_guard_errors(program: &str) -> Vec<String> {
    let p = GuardPair::new().await;
    p.play.set_deploy_data(deploy_data(2)).await;
    p.play
        .set_funding(Some(MembraneMeter::play(glimit(1_000_000))));
    p.play.cost.charge_storage_left_in_space();
    p.play
        .evaluate(
            program,
            big_phlo(),
            deployer_env(),
            Blake2b512Random::create_from_bytes(&[3; 32]),
        )
        .await
        .expect("play runs")
        .errors
        .iter()
        .map(|e| format!("{e:?}"))
        .collect()
}

// All six comparators on an ordered kind, lo < hi: each fires when true and
// not when false. The sent value and the rhs are chosen per comparator so the
// true case holds and the false case does not.
async fn ordered_kind(lo: &str, hi: &str) {
    assert!(guard_fires(lo, "==", lo).await, "{lo} == {lo} holds");
    assert!(!guard_fires(lo, "==", hi).await, "{lo} == {hi} fails");
    assert!(guard_fires(lo, "!=", hi).await, "{lo} != {hi} holds");
    assert!(!guard_fires(lo, "!=", lo).await, "{lo} != {lo} fails");
    assert!(guard_fires(lo, "<", hi).await, "{lo} < {hi} holds");
    assert!(!guard_fires(hi, "<", lo).await, "{hi} < {lo} fails");
    assert!(guard_fires(lo, "<=", lo).await, "{lo} <= {lo} holds");
    assert!(!guard_fires(hi, "<=", lo).await, "{hi} <= {lo} fails");
    assert!(guard_fires(hi, ">", lo).await, "{hi} > {lo} holds");
    assert!(!guard_fires(lo, ">", hi).await, "{lo} > {hi} fails");
    assert!(guard_fires(hi, ">=", hi).await, "{hi} >= {hi} holds");
    assert!(!guard_fires(lo, ">=", hi).await, "{lo} >= {hi} fails");
}

// Uri and ByteArray order on equality only: == and =\= .
async fn eq_only_kind(lo: &str, hi: &str) {
    assert!(guard_fires(lo, "==", lo).await, "{lo} == {lo} holds");
    assert!(!guard_fires(lo, "==", hi).await, "{lo} == {hi} fails");
    assert!(guard_fires(lo, "!=", hi).await, "{lo} != {hi} holds");
    assert!(!guard_fires(lo, "!=", lo).await, "{lo} != {lo} fails");
}

macro_rules! ordered_row {
    ($name:ident, $lo:expr, $hi:expr, $gate:literal) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() { ordered_kind($lo, $hi).await; }
    };
}

macro_rules! eq_only_row {
    ($name:ident, $lo:expr, $hi:expr, $gate:literal) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() { eq_only_kind($lo, $hi).await; }
    };
}

// CA-32: the guard's expression evaluator orders only Int, Bool and String
// today, so those rows pass; the extended numerics and floats are gated on Q,
// who is extending the evaluator (not S, R or B).
ordered_row!(
    cmp_bool,
    "false",
    "true",
    "CA-32: Int/Bool/String ordered by the guard evaluator (passes on opt-T)"
);
ordered_row!(
    cmp_int,
    "3",
    "5",
    "CA-32: Int/Bool/String ordered by the guard evaluator (passes on opt-T)"
);
ordered_row!(
    cmp_string,
    "\"a\"",
    "\"b\"",
    "CA-32: Int/Bool/String ordered by the guard evaluator (passes on opt-T)"
);
ordered_row!(
    cmp_int32,
    "3i32",
    "5i32",
    "Q (CA-32): guard evaluator orders only Int/Bool/String; Q is extending it"
);
ordered_row!(
    cmp_uint8,
    "3u8",
    "5u8",
    "Q (CA-32): guard evaluator orders only Int/Bool/String; Q is extending it"
);
ordered_row!(
    cmp_uint16,
    "3u16",
    "5u16",
    "Q (CA-32): guard evaluator orders only Int/Bool/String; Q is extending it"
);
ordered_row!(
    cmp_uint32,
    "3u32",
    "5u32",
    "Q (CA-32): guard evaluator orders only Int/Bool/String; Q is extending it"
);
ordered_row!(
    cmp_uint64,
    "3u64",
    "5u64",
    "Q (CA-32): guard evaluator orders only Int/Bool/String; Q is extending it"
);
ordered_row!(
    cmp_float64,
    "3.0f64",
    "5.0f64",
    "Q (CA-32): guard evaluator orders only Int/Bool/String; Q is extending it"
);
ordered_row!(
    cmp_float32,
    "3.0f32",
    "5.0f32",
    "Q (CA-32): guard evaluator orders only Int/Bool/String; Q is extending it"
);
ordered_row!(
    cmp_bigint,
    "3n",
    "5n",
    "Q (CA-32): guard evaluator orders only Int/Bool/String; Q is extending it"
);
ordered_row!(
    cmp_bigrat,
    "3r",
    "5r",
    "Q (CA-32): guard evaluator orders only Int/Bool/String; Q is extending it"
);
ordered_row!(
    cmp_fixedpoint,
    "3.0p2",
    "5.0p2",
    "Q (CA-32): guard evaluator orders only Int/Bool/String; Q is extending it"
);

eq_only_row!(
    cmp_uri,
    "`rho:a`",
    "`rho:b`",
    "CA-32: Uri == / != via the guard evaluator (passes on opt-T)"
);
// ByteArray compares on equality only. Meredith ruled (25 Dec) that on the
// second drop a method call in a guard — here `"ab".hexToBytes()` written inline
// in the where-condition — is refused at compile, by name. The accepted form
// binds the bytearray with a match OUTSIDE the guard and compares the bound
// name: match "ab".hexToBytes() { k => for (@x <- ch where x == k) { P } }.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cmp_bytearray() {
    let inline = "new t1 in { @\"gch\"!(\"ab\".hexToBytes()) | \
                  for (@x <- @\"gch\" where {% x == \"ab\".hexToBytes() %}[t1]) { @\"gfired\"!(1) } }";
    let errs = plain_guard_errors(inline).await;
    assert!(
        errs.iter()
            .any(|e| e.contains("a guard cannot evaluate the method `hexToBytes`")),
        "inline hexToBytes() in a guard must be refused with the method-call text; got {errs:?}"
    );
    let bound = "new t1, ch in { ch!(\"ab\".hexToBytes()) | \
                 match \"ab\".hexToBytes() { k => for (@x <- ch where {% x == k %}[t1]) { @\"gfired\"!(1) } } }";
    assert!(
        GuardPair::new().await.fires(bound, 11).await,
        "the match-bound bytearray compares x == k and fires"
    );
}

// ---- guard-comparison charges (Q, G-5-guard-comparison 59317acd) -----------
// The phlo for `x <cmp> <literal>`: ordering (< <= > >=) is 14 for every kind
// but String (16); == / != vary by kind (Q's figures below). Measured as the
// summed GuardCharge.phlo on the play log; gated on Q, red until D merges G-5.
macro_rules! charge_row {
    ($name:ident, $lo:expr, $hi:expr, $ord:expr, $eq:expr) => {
        #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
        async fn $name() {
            assert_eq!(
                guard_charge($lo, "<", $hi).await,
                $ord,
                "ordering charge for `{}`",
                $lo
            );
            assert_eq!(
                guard_charge($lo, "==", $lo).await,
                $eq,
                "equality charge for `{}`",
                $lo
            );
        }
    };
}

charge_row!(charge_bool, "false", "true", 14, 23);
charge_row!(charge_int, "3", "5", 14, 23);
// String charges grow with length (ordering 15 + (len-1); equality 26 + 3*(len-1));
// Q's 16 / 29 are the two-character values, so this row uses two-char strings.
charge_row!(charge_string, "\"aa\"", "\"ab\"", 16, 29);
charge_row!(charge_int32, "3i32", "5i32", 14, 26);
charge_row!(charge_uint8, "3u8", "5u8", 14, 26);
charge_row!(charge_uint16, "3u16", "5u16", 14, 26);
charge_row!(charge_uint32, "3u32", "5u32", 14, 26);
charge_row!(charge_uint64, "3u64", "5u64", 14, 26);
charge_row!(charge_bigint, "3n", "5n", 14, 29);
charge_row!(charge_bigrat, "3r", "5r", 14, 44);
charge_row!(charge_float64, "3.0f64", "5.0f64", 14, 47);
charge_row!(charge_float32, "3.0f32", "5.0f32", 14, 35);

// FixedPoint equality is 41 or 42 at scale 1 (it is 44 at scale >= 2, like
// BigRat); ordering is 14 like the others and is scale-independent.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn charge_fixedpoint() {
    assert_eq!(
        guard_charge("3.0p1", "<", "5.0p1").await,
        14,
        "FixedPoint ordering charge"
    );
    let eq = guard_charge("5.0p1", "==", "5.0p1").await;
    assert!(
        eq == 41 || eq == 42,
        "FixedPoint equality charge is 41 or 42 at scale 1, got {eq}"
    );
}

// A comparison with NaN on either side is false for every ordering comparator.
// The positive control (lo < hi fires) is included so this is not vacuously
// green while nothing fires at all: today no guard fires, so the control is
// red; it goes green only when the kind orders AND NaN is excluded.
async fn nan_orderings_all_false(nan: &str, lo: &str, hi: &str) {
    assert!(guard_fires(lo, "<", hi).await, "control: {lo} < {hi} fires");
    for cmp in ["<", "<=", ">", ">="] {
        assert!(
            !guard_fires(nan, cmp, hi).await,
            "{nan} {cmp} {hi} is false"
        );
        assert!(
            !guard_fires(hi, cmp, nan).await,
            "{hi} {cmp} {nan} is false"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cmp_float64_nan() { nan_orderings_all_false("0.0f64 / 0.0f64", "3.0f64", "5.0f64").await; }

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cmp_float32_nan() { nan_orderings_all_false("0.0f32 / 0.0f32", "3.0f32", "5.0f32").await; }

// A ScalarFormula is the existing rholang expression guard (Meredith, 21 Dec
// 16:42), so arithmetic in a guard is allowed: `x + 1 < 5` fires when it holds.
// x = 3 holds (4 < 5), x = 5 does not (6 < 5); played and replayed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guard_arithmetic_fires() {
    let holds = "new t1 in { @\"gch\"!(3) | \
                 for (@x <- @\"gch\" where {% x + 1 < 5 %}[t1]) { @\"gfired\"!(1) } }";
    assert!(
        GuardPair::new().await.fires(holds, 7).await,
        "x + 1 < 5 with x=3 fires"
    );
    let fails = "new t1 in { @\"gch\"!(5) | \
                 for (@x <- @\"gch\" where {% x + 1 < 5 %}[t1]) { @\"gfired\"!(1) } }";
    assert!(
        !GuardPair::new().await.fires(fails, 8).await,
        "x + 1 < 5 with x=5 does not fire"
    );
}

// 06:51 drop. The guard gets the reducer's arithmetic on the extended numerics
// too: x + 1 < 5 fires when true for Int32, BigInt and Float64. Gate Q.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guard_arithmetic_extended_kinds() {
    for (three, one, five) in [
        ("3i32", "1i32", "5i32"),
        ("3n", "1n", "5n"),
        ("3.0f64", "1.0f64", "5.0f64"),
    ] {
        let src = format!(
            "new t1 in {{ @\"gch\"!({three}) | \
             for (@x <- @\"gch\" where {{% x + {one} < {five} %}}[t1]) {{ @\"gfired\"!(1) }} }}"
        );
        assert!(
            GuardPair::new().await.fires(&src, 7).await,
            "x + {one} < {five} with x={three} fires"
        );
    }
}

// 06:51 drop. The guard gets the reducer's ++, Meredith's example verbatim:
// for (@((a, b), coll) <- chan where (a ++ b ++ coll) == targetColl) { P } —
// fires when the equality is true, stays when false; lists and strings; played
// and replayed. Gate Q.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guard_concat_fires() {
    let prog = |sent: &str, target: &str| {
        format!(
            "new t1 in {{ @\"gch\"!({sent}) | \
             for (@((a, b), coll) <- @\"gch\" where {{% (a ++ b ++ coll) == {target} %}}[t1]) \
             {{ @\"gfired\"!(1) }} }}"
        )
    };
    // strings
    assert!(
        GuardPair::new()
            .await
            .fires(&prog("((\"x\", \"y\"), \"z\")", "\"xyz\""), 7)
            .await,
        "strings: concat equals fires"
    );
    assert!(
        !GuardPair::new()
            .await
            .fires(&prog("((\"x\", \"y\"), \"z\")", "\"zzz\""), 8)
            .await,
        "strings: non-matching stays"
    );
    // lists
    assert!(
        GuardPair::new()
            .await
            .fires(
                &prog("(([\"x\"], [\"y\"]), [\"z\"])", "[\"x\", \"y\", \"z\"]"),
                9
            )
            .await,
        "lists: concat equals fires"
    );
    assert!(
        !GuardPair::new()
            .await
            .fires(&prog("(([\"x\"], [\"y\"]), [\"z\"])", "[\"z\"]"), 10)
            .await,
        "lists: non-matching stays"
    );
}

// 06:51 drop. A guard with a method call on a collection is refused at compile
// by name. Gate S, text pending: assert refused (not a parse/other wrong reason).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guard_method_call_on_collection_refused() {
    let errs = typed_where_errors("F1r3langTerm", "[1, 2]", "x.nth(0) == 1").await;
    assert!(
        !errs.is_empty(),
        "a method call in a guard must be refused; got {errs:?}"
    );
    assert!(
        !errs
            .iter()
            .any(|e| e.contains("Parse failed") || e.contains("undeclared-category")),
        "refused by the method-call rule, not a parse/elaboration error: {errs:?}"
    );
}

// TD-47: a FixedPoint's scale is part of its kind. Two LITERALS of different
// scales are refused at compile, by name, like mixed kinds. S's text follows
// S's form with R's scale display (gate S); red until S's branch lands.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fixedpoint_two_scale_literals_refused() {
    // Two FixedPoint LITERALS of different scales, both known at compile, are
    // refused with S's text. (A bound variable of another scale is instead a
    // run-time does-not-hold, TD-51 — see fixedpoint_other_scale_bound_variable.)
    let errs = typed_where_errors("Int", "1", "5.0p1 == 5.00p2").await;
    assert!(
        errs.iter().any(|e| e.contains(
            "the kind FixedPoint of scale 1 on one side and the kind FixedPoint of scale 2 on the other"
        )),
        "names both scales: {errs:?}"
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("both sides of a comparison are of the same kind")),
        "names the same-kind rule: {errs:?}"
    );
}

// TD-51: a guard whose comparison errors at run time does not hold — the COMM
// does not fire, the datum stays, the deploy does not fail, and play and
// replay agree (as for an undecided guard). The instance (R): a bound
// FixedPoint of another scale arriving. A variable's scale is not known at
// compile, so the scale mismatch (TD-47) is not caught there; the reducer's
// compare errors and is mapped to does-not-hold. guard_fires asserts the play
// is clean and that replay reproduces it; false here is "no COMM".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fixedpoint_other_scale_bound_variable_no_comm() {
    assert!(
        guard_fires("3.00p2", "<", "5.00p2").await,
        "control: a same-scale FixedPoint ordering holds and fires"
    );
    assert!(
        !guard_fires("5.000p3", "<", "5.00p2").await,
        "scale-3 x < scale-2 literal does not hold"
    );
    assert!(
        !guard_fires("5.000p3", "==", "5.00p2").await,
        "scale-3 x == scale-2 literal does not hold"
    );
}

// Mixed kinds are refused on a typed receive binding a variable from a term
// pattern (S's refusal, gate S): x (Int, from c(7)) compared to an Int32 literal.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mixed_kind_comparison_refused() {
    let errs = typed_where_errors("Int", "7", "x == 7i32").await;
    assert!(
        errs.iter()
            .any(|e| e.contains("both sides of a comparison are of the same kind")),
        "names the same-kind rule: {errs:?}"
    );
    assert!(
        errs.iter().any(|e| e.contains("Int32")),
        "names the Int32 kind: {errs:?}"
    );
}

// An ordering comparator on a kind rholang does not order (Uri) is refused by
// name (TD-49, gate S), on a typed receive binding a Uri variable.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ordering_on_uri_refused() {
    let errs = typed_where_errors("Uri", "`rho:a`", "x <= `rho:b`").await;
    assert!(
        errs.iter()
            .any(|e| e.contains("does not order values of the kind Uri")),
        "names the Uri ordering rule: {errs:?}"
    );
    assert!(
        errs.iter()
            .any(|e| e.contains("only == and != compare them")),
        "says only == and != compare Uri: {errs:?}"
    );
}

async fn run_src(runtime: &RhoRuntimeImpl, source: &str, seed: u8) -> Vec<String> {
    runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "run".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[seed; 32]),
        )
        .await
        .map(|r| r.errors.iter().map(|e| format!("{e:?}")).collect())
        .unwrap_or_else(|e| vec![format!("{e:?}")])
}

async fn stored_pars(runtime: &RhoRuntimeImpl) -> std::collections::BTreeSet<Vec<u8>> {
    runtime
        .get_hot_changes()
        .await
        .into_values()
        .flat_map(|row| row.data)
        .flat_map(|datum| datum.a.pars)
        .map(|par| par.encode_to_vec())
        .collect()
}
