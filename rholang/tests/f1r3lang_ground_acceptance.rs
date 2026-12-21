#![cfg(feature = "f1r3lang-ddl")]

// OPT-T item 6 — executable acceptance for the 22 rholang ground types in a
// f1r3lang theory term. One test per row of
// docs/f1r3lang-ca/throughput/builtin-types-acceptance.md. Every test asserts
// the EXPECTED (target) behaviour and is #[ignore]d with the gate that blocks
// it today, so the suite goes green row by row as R, B, S and D land their
// parts. Run the whole acceptance sweep with:
//   cargo test -p rholang --features f1r3lang-ddl --test f1r3lang_ground_acceptance -- --ignored
//
// Expected values follow Session D's ground-types.md / collections-in-terms.md
// (f1r3lang-ca/N-1-collections-note @ 6eda60175). Today's baseline (candidate
// 2c7679ef, R @ 1bd3114c9): no ground type is usable on any route. Collection
// and process expr assertions are provisional and may be tightened by the
// owner as the part lands.

use std::collections::{BTreeMap, HashMap};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, parse_term_template, reflect_stored_value,
    template_ground_term, ReflectionAllowance, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const GENEROUS: ReflectionAllowance = ReflectionAllowance { work: 1_000_000, bytes: 1_000_000 };

// Reflect the stored Par of `lit(<elem>)`, where the theory's `Lit` takes an
// argument of sort `sort`. `types` is the extra Types-section text (empty for a
// predeclared ground sort; `noadmit N = <carrier>;` for a named alias).
fn reflect_at(types: &str, sort: &str, elem: &str) -> Result<Par, String> {
    let src = format!(
        "Theory T() {{\n  Types {{ Val; {types} }}\n  Exports {{ Val; }}\n  \
         Terms {{\n    Lit . n:{sort} |- \"lit\" \"(\" n \")\" : Val;\n  }}\n}}\n"
    );
    let theory = install_theory(&elaborate_theory(&src).map_err(|e| format!("elaborate: {e:?}"))?)
        .map_err(|e| format!("install: {e:?}"))?;
    let cat = category(&theory, "Val").ok_or("no Val category")?;
    let pieces = [RuntimeTemplatePiece::Text(format!("lit({elem})"))];
    let parse = parse_term_template(&theory, cat, &pieces, &[]).map_err(|e| format!("parse: {e:?}"))?;
    let (term, _) = template_ground_term(&theory, &parse, &BTreeMap::new(), GENEROUS)
        .map_err(|e| format!("ground: {e:?}"))?;
    Ok(reflect_stored_value(&theory, &term))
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
        #[test]
        #[ignore = $gate]
        fn $name() {
            let par = reflect_at($types, $sort, $elem)
                .unwrap_or_else(|e| panic!("`lit({})` at {}: {e}", $elem, $sort));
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
        #[test]
        #[ignore = $gate]
        fn $name() {
            let e = reflect_at($types, $sort, $elem).expect_err("expected a refusal, got a stored value");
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
stores!(s01_bool, "", "Bool", "true", ExprInstance::GBool(_), "B: lexer + conversion for the 15 scalars");
stores!(s02_int, "", "Int", "7", ExprInstance::GInt(_), "B: lexer + conversion for the 15 scalars");
stores!(s03_string, "", "String", "\"hi\"", ExprInstance::GString(_), "B: lexer + conversion for the 15 scalars");
stores!(s04_uri, "", "Uri", "`rho:x`", ExprInstance::GUri(_), "B: lexer + conversion for the 15 scalars");
// ByteArray has no literal in rholang (accepted technical debt); inline is a
// refusal, it enters only by a hole.
refused!(s05_bytearray_no_inline, "", "ByteArray", "\"ab\"", "B: ByteArray has no literal; hole only");

// ---- Step 2: the ten extended numerics (ground sort), route A inline -------
stores!(n06_int32, "", "Int32", "7i32", ExprInstance::GInt32(_), "B: lexer + conversion for the 15 scalars");
stores!(n07_uint8, "", "UInt8", "7u8", ExprInstance::GUint8(_), "B: lexer + conversion for the 15 scalars");
stores!(n08_uint16, "", "UInt16", "7u16", ExprInstance::GUint16(_), "B: lexer + conversion for the 15 scalars");
stores!(n09_uint32, "", "UInt32", "7u32", ExprInstance::GUint32(_), "B: lexer + conversion for the 15 scalars");
stores!(n10_uint64, "", "UInt64", "7u64", ExprInstance::GUint64(_), "B: lexer + conversion for the 15 scalars");
stores!(n11_bigint, "", "BigInt", "7n", ExprInstance::GBigInt(_), "B: lexer + conversion for the 15 scalars");
stores!(n12_bigrat, "", "BigRat", "3r", ExprInstance::GBigRat(_), "B: lexer + conversion for the 15 scalars");
stores!(n13_fixedpoint, "", "FixedPoint", "1.5p2", ExprInstance::GFixedPoint(_), "B: lexer + conversion for the 15 scalars");
stores!(n14_float64, "", "Float64", "1.5f64", ExprInstance::GDouble(_), "B: lexer + conversion for the 15 scalars");
stores!(n15_float32, "", "Float32", "1.5f32", ExprInstance::GFloat32(_), "B: lexer + conversion for the 15 scalars");

// ---- Named aliases over a builtin carrier: same stored bytes as the ground
// sort (one per carrier-backed scalar) --------------------------------------
stores!(a_bool, "noadmit N = bool;", "N", "true", ExprInstance::GBool(_), "B: lexer + conversion for the 15 scalars");
stores!(a_int, "noadmit N = i64;", "N", "7", ExprInstance::GInt(_), "B: lexer + conversion for the 15 scalars");
stores!(a_string, "Scalar = String;", "Scalar", "\"ab\"", ExprInstance::GString(_), "B: lexer + conversion for the 15 scalars");
stores!(a_bytearray, "noadmit N = Bytes;", "N", "\"ab\"", ExprInstance::GByteArray(_), "B: ByteArray has no literal; hole only");
stores!(a_int32, "noadmit N = i32;", "N", "7i32", ExprInstance::GInt32(_), "B: lexer + conversion for the 15 scalars");
stores!(a_uint8, "noadmit N = u8;", "N", "7u8", ExprInstance::GUint8(_), "B: lexer + conversion for the 15 scalars");
stores!(a_uint16, "noadmit N = u16;", "N", "7u16", ExprInstance::GUint16(_), "B: lexer + conversion for the 15 scalars");
stores!(a_uint32, "noadmit N = u32;", "N", "7u32", ExprInstance::GUint32(_), "B: lexer + conversion for the 15 scalars");
stores!(a_uint64, "noadmit N = u64;", "N", "7u64", ExprInstance::GUint64(_), "B: lexer + conversion for the 15 scalars");
stores!(a_bigint, "noadmit N = BigInt;", "N", "7n", ExprInstance::GBigInt(_), "B: lexer + conversion for the 15 scalars");
stores!(a_bigrat, "noadmit N = BigRat;", "N", "3r", ExprInstance::GBigRat(_), "B: lexer + conversion for the 15 scalars");
stores!(a_fixedpoint, "noadmit N = Fixed;", "N", "1.5p2", ExprInstance::GFixedPoint(_), "B: lexer + conversion for the 15 scalars");
stores!(a_float64, "noadmit N = f64;", "N", "1.5f64", ExprInstance::GDouble(_), "B: lexer + conversion for the 15 scalars");
stores!(a_float32, "noadmit N = f32;", "N", "1.5f32", ExprInstance::GFloat32(_), "B: lexer + conversion for the 15 scalars");

// The alias and the ground sort store the SAME bytes: "ab" at Scalar(=String)
// equals "ab" at String.
#[test]
#[ignore = "B: lexer + conversion for the 15 scalars"]
fn a_scalar_string_match() {
    let alias = reflect_at("Scalar = String;", "Scalar", "\"ab\"").expect("alias stores");
    let ground = reflect_at("", "String", "\"ab\"").expect("ground stores");
    assert_eq!(alias, ground, "a Scalar(=String) value must store as a String value");
}

// ---- Step 3: the six collections, route A inline ---------------------------
stores!(c16_list, "", "List", "[1, 2, 3]", ExprInstance::EListBody(_), "B: collection literal lexing + conversion");
stores!(c17_tuple, "", "Tuple", "(1, \"a\")", ExprInstance::ETupleBody(_), "B: collection literal lexing + conversion");
stores!(c18_set, "", "Set", "Set(1, 2)", ExprInstance::ESetBody(_), "B: collection literal lexing + conversion");
stores!(c19_map, "", "Map", "{\"k\": [true, false]}", ExprInstance::EMapBody(_), "B: collection literal lexing + conversion");
// PathMap stores a path-map value; assert it parses+stores (expr tightened on landing).
#[test]
#[ignore = "B: collection literal lexing + conversion"]
fn c20_pathmap() {
    let par = reflect_at("", "PathMap", "{| [1], [2] |}").expect("pathmap stores");
    assert!(!par.exprs.is_empty() || !par.unforgeables.is_empty(), "pathmap stored something: {par:?}");
}
// Zipper has no inline form (opaque carrier, no production); it enters by a hole.
refused!(c21_zipper_no_inline, "", "Zipper", "Nil", "B: Zipper has no literal; hole only");

// ---- Step 4: the process ---------------------------------------------------
// F1r3langProc is opaque with no inline form; it enters a term only by a hole.
refused!(p22_process_no_inline, "", "F1r3langProc", "Nil", "S: process enters only by a hole");

// ---- Expected refusals and errors ------------------------------------------
// A bare integer at an Int32 position is a type error — one writes 7i32.
refused!(e_bare_int_at_int32, "", "Int32", "7", "B: a literal's kind comes from its suffix");
// Int and BigInt do not widen: a plain int literal at a BigInt position is refused.
refused!(e_int_at_bigint_no_widening, "", "BigInt", "7", "B: no widening between Int and BigInt");

// A theory that redeclares a ground type's name with its OWN constructors is
// refused at install (different meaning, no shadowing).
#[test]
#[ignore = "D: refuse a ground-name redeclaration with its own constructors"]
fn e_redeclare_ground_name_refused() {
    let src = "Theory T() {\n  Types { Bool; }\n  Exports { Bool; }\n  \
               Terms {\n    BTrue . |- \"yes\" : Bool;\n  }\n}\n";
    let got = elaborate_theory(src)
        .map_err(|e| format!("{e:?}"))
        .and_then(|l| install_theory(&l).map(|_| ()).map_err(|e| format!("{e:?}")));
    assert!(got.is_err(), "redeclaring Bool with own constructors must be refused, got {got:?}");
}

// A wrong-typed value in a ground-sorted hole fails the deploy with an error.
// (Probed as a reflect-time refusal: a bool literal at an Int position.)
refused!(e_wrong_type_in_int_hole, "", "Int", "true", "B/S: wrong-typed value in a ground-sorted hole is a deploy error");

// ---- runtime harness (for the typed-channel behaviours) --------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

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
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId { public_key: [4u8; 65].to_vec() })),
        }],
        ..Par::default()
    };
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn eval(rt: &RhoRuntimeImpl, source: &str, seed: u8) -> Result<(), String> {
    let result = rt
        .evaluate(source, Cost::unsafe_max(), deployer_env(), Blake2b512Random::create_from_bytes(&[seed]))
        .await
        .map_err(|e| format!("evaluate: {e:?}"))?;
    if result.errors.is_empty() { Ok(()) } else { Err(format!("errors: {:?}", result.errors)) }
}

async fn install_in_runtime(rt: &RhoRuntimeImpl, name: &str, src: &str, seed: u8) -> Result<(), String> {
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
#[ignore = "S: bare-ground refusal"]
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
    let program = format!("new s : {name} in {{ s!({name}:N`7n`) | for (@{name}:N`${{x}}` <- s) {{ Nil }} }}");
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

// A carrier sort that declares its OWN constructors (not a bare `noadmit`
// alias) reuses a builtin carrier with a different meaning, and is refused at
// install — so an alias row's "stores the ground value" expectation holds only
// for the constructor-free `noadmit` form.
#[test]
#[ignore = "D: install refusal for constructors on a carrier sort"]
fn a_carrier_sort_with_constructors_refused() {
    // A carrier sort `N = BigInt` given its OWN production `Mk`. The refusal
    // must be at install, and must name the sort N — not the reflect of a
    // literal that fails to lex.
    let with_ctor = "Theory T() {\n  Types { Val; N = BigInt; }\n  Exports { Val; }\n  \
                     Terms {\n    Mk . |- \"mk\" : N;\n    Lit . n:N |- \"lit\" \"(\" n \")\" : Val;\n  }\n}\n";
    let language = elaborate_theory(with_ctor).expect("the theory elaborates");
    let e = install_theory(&language)
        .map(|_| ())
        .map_err(|e| format!("{e:?}"))
        .expect_err("a carrier sort with its own constructors must be refused at install");
    assert!(e.contains("N"), "the install refusal must name the sort N; got {e}");
}
