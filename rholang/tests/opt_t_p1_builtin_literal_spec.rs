#![cfg(feature = "f1r3lang-ddl")]

// OPT-T finish-line item 6: can theories use the original rholang builtin
// types (Bool, Int, String, Uri, ByteArray)? This probes, by running, each
// builtin type across four routes:
//   A  the literal written in the term's text        lit(42)
//   B  the builtin passed through a hole              lit(${n}), n bound in the program
//   C  a typed channel carrying such a term           sent and received
//   D  a where-condition testing the builtin in term
// For each: installs? compiles? what is stored? received == sent?
// Measure only — nothing here fixes anything. Run with:
//   cargo test -p rholang --features f1r3lang-ddl --test \
//     opt_t_p1_builtin_literal_spec probe -- --ignored --nocapture

use std::collections::{BTreeMap, HashMap};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{Par};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, parse_term_template, reflect_stored_value,
    template_ground_term, InstalledTheory, ReflectionAllowance, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const GENEROUS: ReflectionAllowance = ReflectionAllowance { work: 1_000_000, bytes: 1_000_000 };

// ---- the five builtin types, each with its MeTTaIL carrier spelling, a text
// literal for routes A/C/D, and a rho literal for route B's hole. ----
struct Builtin {
    rho_name: &'static str, // the rholang type name
    carrier: &'static str,  // the spelling tried on the right of `noadmit N = _`
    text_lit: &'static str, // the literal as written in the term's text (route A)
    rho_lit: &'static str,  // a rho value for the hole (route B)
}

const BUILTINS: [Builtin; 5] = [
    Builtin { rho_name: "Bool", carrier: "bool", text_lit: "true", rho_lit: "true" },
    Builtin { rho_name: "Int", carrier: "BigInt", text_lit: "42", rho_lit: "42" },
    Builtin { rho_name: "String", carrier: "String", text_lit: "\"hi\"", rho_lit: "\"hi\"" },
    Builtin { rho_name: "Uri", carrier: "Uri", text_lit: "`rho:x`", rho_lit: "`rho:x`" },
    Builtin {
        rho_name: "ByteArray",
        carrier: "ByteArray",
        text_lit: "\"ab\".hexToBytes()",
        rho_lit: "\"ab\".hexToBytes()",
    },
];

fn theory_src(name: &str, carrier: &str) -> String {
    format!(
        "Theory {name}() {{\n  Types {{ Val; noadmit N = {carrier}; }}\n  Exports {{ Val; }}\n  \
         Terms {{\n    Lit . n:N |- \"lit\" \"(\" n \")\" : Val;\n  }}\n}}\n"
    )
}

fn installed(name: &str, carrier: &str) -> Result<InstalledTheory, String> {
    let language = elaborate_theory(&theory_src(name, carrier)).map_err(|e| format!("{e:?}"))?;
    install_theory(&language).map_err(|e| format!("{e:?}"))
}

// Route A: the literal in the term's text, via the reflect path (exactly what
// a produce would store). Returns the stored Par or the failure.
fn route_a(theory: &InstalledTheory, text_lit: &str) -> Result<Par, String> {
    let cat = category(theory, "Val").ok_or("no Val category")?;
    let text = format!("lit({text_lit})");
    let pieces = [RuntimeTemplatePiece::Text(text.clone())];
    let parse = parse_term_template(theory, cat, &pieces, &[]).map_err(|e| format!("parse: {e:?}"))?;
    let (term, _) =
        template_ground_term(theory, &parse, &BTreeMap::new(), GENEROUS).map_err(|e| format!("ground: {e:?}"))?;
    Ok(reflect_stored_value(theory, &term))
}

// ---- a minimal play runtime: install a theory, evaluate a program, read a
// named channel back. No seals; routes A-C need none. ----
async fn runtime() -> RhoRuntimeImpl {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.expect("a store");
    let (play, _replay, _) = create_runtimes(store, false, &mut Vec::new()).await;
    play
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn install_in_runtime(rt: &RhoRuntimeImpl, name: &str, carrier: &str, seed: u8) -> Result<(), String> {
    let src = format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
           }}"#,
        hex(theory_src(name, carrier).as_bytes())
    );
    eval(rt, &src, seed).await
}

async fn eval(rt: &RhoRuntimeImpl, source: &str, seed: u8) -> Result<(), String> {
    let result = rt
        .evaluate(source, Cost::unsafe_max(), HashMap::new(), Blake2b512Random::create_from_bytes(&[seed]))
        .await
        .map_err(|e| format!("evaluate failed: {e:?}"))?;
    if result.errors.is_empty() {
        Ok(())
    } else {
        Err(format!("errors: {:?}", result.errors))
    }
}

async fn data(rt: &RhoRuntimeImpl, channel: &str) -> Vec<Par> {
    rt.get_data(&RhoString::create_par(channel.to_string()))
        .await
        .into_iter()
        .flat_map(|d| d.a.pars)
        .collect()
}

fn short(par: &Par) -> String {
    let mut s = format!("{par:?}");
    if s.len() > 180 {
        s.truncate(180);
        s.push_str(" …");
    }
    s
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

// ---------------------------------------------------------------- the probe
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "OPT-T builtin-types probe; run with --ignored --nocapture"]
async fn probe_builtin_types_across_routes() {
    println!("\n=== OPT-T item 6: builtin types x routes (candidate 2c7679ef) ===");
    for (i, b) in BUILTINS.iter().enumerate() {
        let name = format!("Ty{}", b.rho_name);
        println!("\n## {} (carrier `{}`)", b.rho_name, b.carrier);

        // installs?
        let theory = installed(&name, b.carrier);
        match &theory {
            Ok(_) => println!("  installs?  yes"),
            Err(e) => {
                println!("  installs?  NO — {e}");
                println!("  routes A-D: n/a (theory does not install)");
                continue;
            }
        }
        let theory = theory.unwrap();

        // Route A — literal in the term's text (reflect path).
        match route_a(&theory, b.text_lit) {
            Ok(par) => println!(
                "  A text   compiles? yes; stored GInts={:?}; stored={}",
                gints(&par),
                short(&par)
            ),
            Err(e) => println!("  A text   compiles? NO — {e}"),
        }

        // Route B — the builtin through a hole, n bound in the program.
        let rt = runtime().await;
        let seed = (i as u8) * 10;
        if let Err(e) = install_in_runtime(&rt, &name, b.carrier, seed + 1).await {
            println!("  B hole   runtime install failed — {e}");
        } else {
            let out = format!("b-out-{}", b.rho_name);
            let src = format!(
                "new ch in {{ ch!({lit}) | for (@n <- ch) {{ @\"{out}\"!({name}:Val`lit(${{n}})`) }} }}",
                lit = b.rho_lit
            );
            match eval(&rt, &src, seed + 2).await {
                Ok(()) => {
                    let stored = data(&rt, &out).await;
                    match stored.first() {
                        Some(par) => println!("  B hole   compiles? yes; stored={}", short(par)),
                        None => println!("  B hole   compiles? yes; but nothing stored on {out}"),
                    }
                }
                Err(e) => println!("  B hole   compiles? NO — {e}"),
            }
        }

        // Route C — a typed channel carrying such a term, sent and received.
        let rt = runtime().await;
        if let Err(e) = install_in_runtime(&rt, &name, b.carrier, seed + 3).await {
            println!("  C chan   runtime install failed — {e}");
        } else {
            let out = format!("c-out-{}", b.rho_name);
            let src = format!(
                "@\"c-ch-{n}\"!({name}:Val`lit({lit})`) | for (@x <- @\"c-ch-{n}\") {{ @\"{out}\"!(x) }}",
                n = b.rho_name,
                lit = b.text_lit
            );
            match eval(&rt, &src, seed + 4).await {
                Ok(()) => {
                    let received = data(&rt, &out).await;
                    let sent = route_a(&theory, b.text_lit).ok();
                    match (received.first(), sent) {
                        (Some(r), Some(s)) => println!(
                            "  C chan   compiles? yes; received==sent? {}; received={}",
                            *r == s,
                            short(r)
                        ),
                        (Some(r), None) => {
                            println!("  C chan   compiles? yes; received={} (no reflect baseline to compare)", short(r))
                        }
                        (None, _) => println!("  C chan   compiles? yes; but the COMM left nothing on {out}"),
                    }
                }
                Err(e) => println!("  C chan   compiles? NO — {e}"),
            }
        }

        // Route D — a where-condition testing the builtin inside the term.
        let rt = runtime().await;
        if let Err(e) = install_in_runtime(&rt, &name, b.carrier, seed + 5).await {
            println!("  D where  runtime install failed — {e}");
        } else {
            let out = format!("d-out-{}", b.rho_name);
            // A sealed where-condition that tests the term structurally against
            // the same literal. t1 is the seal name.
            let src = format!(
                "new t1 in {{ @\"d-ch-{n}\"!({name}:Val`lit({lit})`) | \
                 for (@x <- @\"d-ch-{n}\" where {{% x == {name}:Val`lit({lit})` %}}[t1]) {{ @\"{out}\"!(x) }} }}",
                n = b.rho_name,
                lit = b.text_lit
            );
            match eval(&rt, &src, seed + 6).await {
                Ok(()) => {
                    let fired = data(&rt, &out).await;
                    println!("  D where  compiles? yes; condition fired? {}", !fired.is_empty());
                }
                Err(e) => println!("  D where  compiles? NO — {e}"),
            }
        }
    }
    println!("\n=== end probe ===\n");
}

// ---- pinned findings from the first pass (kept green) ----

const NUM: &str = r#"
Theory Num() {
  Types { Val; noadmit N = BigInt; }
  Exports { Val; }
  Terms { Lit . n:N |- "lit" "(" n ")" : Val; }
}
"#;

const FLAG: &str = r#"
Theory Flag() {
  Types { Val; noadmit B = bool; }
  Exports { Val; }
  Terms { Set . b:B |- "set" "(" b ")" : Val; }
}
"#;

fn stored(theory: &InstalledTheory, sort: &str, text: &str) -> Par {
    let cat = category(theory, sort).expect("a category of the theory");
    let pieces = [RuntimeTemplatePiece::Text(text.to_string())];
    let parse = parse_term_template(theory, cat, &pieces, &[])
        .unwrap_or_else(|e| panic!("`{text}` parses: {e:?}"));
    let (term, _) = template_ground_term(theory, &parse, &BTreeMap::new(), GENEROUS)
        .unwrap_or_else(|e| panic!("`{text}` grounds: {e:?}"));
    reflect_stored_value(theory, &term)
}

fn has_gbool(par: &Par) -> bool {
    par.exprs.iter().any(|e| {
        matches!(e.expr_instance, Some(ExprInstance::GBool(_)))
            || matches!(&e.expr_instance, Some(ExprInstance::EListBody(l)) if l.ps.iter().any(has_gbool))
    })
}

#[test]
fn an_integer_literal_of_a_builtin_numeric_sort_does_not_reach_a_stored_term() {
    let num = install_theory(&elaborate_theory(NUM).expect("Num elaborates")).expect("Num installs");
    let cat = category(&num, "Val").expect("Val");
    for text in ["lit(42)", "lit(4)", "42", "4"] {
        let pieces = [RuntimeTemplatePiece::Text(text.to_string())];
        let err = parse_term_template(&num, cat, &pieces, &[])
            .err()
            .map(|e| format!("{e:?}"))
            .unwrap_or_default();
        assert!(err.contains("Lex"), "`{text}` expected a lexer rejection, got `{err}`");
    }
}

#[test]
fn a_boolean_literal_of_a_builtin_sort_is_dropped() {
    let flag = install_theory(&elaborate_theory(FLAG).expect("Flag elaborates")).expect("Flag installs");
    let par = stored(&flag, "Val", "set(true)");
    assert!(!has_gbool(&par), "boolean literal unexpectedly survived: {par:?}");
}
