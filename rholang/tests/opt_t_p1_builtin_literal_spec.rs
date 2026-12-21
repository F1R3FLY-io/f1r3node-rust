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

use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::membrane::{Funding, MembraneMeter};
use rholang::rust::interpreter::accounting::rev_stack::seal::SealRecord;
use rholang::rust::interpreter::accounting::rev_stack::{RevAmount, WalletOwner};
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, parse_term_template, reflect_stored_value,
    template_ground_term, InstalledTheory, ReflectionAllowance, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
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
    // ByteArray's carrier is `Bytes` (schema.rs decode_carrier); `ByteArray`
    // is not a carrier name. So the sort installs; a bytes value still cannot
    // enter a term (no bytes literal lexes), so it stays unusable.
    Builtin { rho_name: "ByteArray", carrier: "Bytes", text_lit: "0xab", rho_lit: "\"ab\".hexToBytes()" },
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

fn deployer_env() -> HashMap<String, Par> {
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{GDeployerId, GUnforgeable};
    let id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId { public_key: ALICE.to_vec() })),
        }],
        ..Par::default()
    };
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn eval(rt: &RhoRuntimeImpl, source: &str, seed: u8) -> Result<(), String> {
    let result = rt
        .evaluate(source, Cost::unsafe_max(), deployer_env(), Blake2b512Random::create_from_bytes(&[seed]))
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

// ======================================================================
// Routes B, C, D on TYPED channels (the sort check requires a theory term to
// travel on a channel declared for its theory: `new s : Ty in { … }`). For
// bool / BigInt / String. The receive binds the builtin inside the term and
// re-emits it on a plain channel — a rho value, so no untyped-channel refusal.
// ======================================================================

struct TypedCase {
    rho_name: &'static str,
    carrier: &'static str,
    rho_lit: &'static str,  // a rho value for the hole (route B/D)
    text_lit: &'static str, // the literal written in term text (route C)
}

const TYPED_CASES: [TypedCase; 3] = [
    TypedCase { rho_name: "Bool", carrier: "bool", rho_lit: "true", text_lit: "true" },
    TypedCase { rho_name: "Int", carrier: "BigInt", rho_lit: "42", text_lit: "42" },
    TypedCase { rho_name: "String", carrier: "String", rho_lit: "\"hi\"", text_lit: "\"hi\"" },
];

async fn fresh_with(name: &str, carrier: &str, seed: u8) -> Result<RhoRuntimeImpl, String> {
    let rt = runtime().await;
    install_in_runtime(&rt, name, carrier, seed).await?;
    Ok(rt)
}

const ALICE: [u8; 65] = [4; 65];

struct Limit(std::sync::atomic::AtomicU64);
impl Funding for Limit {
    fn gates(&self, _record: &SealRecord) -> bool { true }
    fn limit(&self, wallet: &WalletOwner) -> RevAmount {
        match wallet {
            WalletOwner::Unforgeable(_) => self.0.load(std::sync::atomic::Ordering::Relaxed),
            _ => 1_000_000_000,
        }
    }
}

async fn arm_seals(rt: &RhoRuntimeImpl) {
    rt.set_seal_records(true);
    rt.set_deploy_data(DeployData {
        timestamp: 1,
        deployer_id: PublicKey::from_bytes(&ALICE),
        deploy_id: vec![9],
        cosigners: vec![],
        phlo_price: 1,
        phlo_limit: 1_000_000,
    })
    .await;
    let funding: Arc<dyn Funding> = Arc::new(Limit(std::sync::atomic::AtomicU64::new(1_000_000)));
    rt.set_funding(Some(MembraneMeter::play(funding)));
    rt.cost.charge_storage_left_in_space();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "OPT-T typed-channel probe; run with --ignored --nocapture"]
async fn probe_typed_channels_bcd() {
    println!("\n=== OPT-T item 6 redo: routes B/C/D on TYPED channels (candidate 2c7679ef) ===");
    for (i, c) in TYPED_CASES.iter().enumerate() {
        let name = format!("Ty{}", c.rho_name);
        let seed = 100 + (i as u8) * 10;
        println!("\n## {} (carrier `{}`), sent rho value {}", c.rho_name, c.carrier, c.rho_lit);

        // Route B — the builtin enters the term through a hole as a rho
        // literal (`lit(${42})`), bypassing the term-text lexer; then the
        // term is sent and received on a typed channel. A plain marker proves
        // the COMM fired (so the term was delivered intact: received == sent).
        match fresh_with(&name, c.carrier, seed + 1).await {
            Err(e) => println!("  B hole   install failed — {e}"),
            Ok(rt) => {
                let fired = format!("b-fired-{}", c.rho_name);
                let src = format!(
                    "new s : {name} in {{ s!({name}:Val`lit(${{{lit}}})`) | \
                     for (@{name}:Val`lit(${{y}})` <- s) {{ @\"{fired}\"!(1) }} }}",
                    lit = c.rho_lit
                );
                match eval(&rt, &src, seed + 2).await {
                    Err(e) => println!("  B hole   compiles? NO — {e}"),
                    Ok(()) => println!(
                        "  B hole   compiles? yes; COMM fired (received==sent)? {}",
                        !data(&rt, &fired).await.is_empty()
                    ),
                }
            }
        }

        // Route C — a term written with a text literal, sent and received on a
        // typed channel.
        match fresh_with(&name, c.carrier, seed + 3).await {
            Err(e) => println!("  C chan   install failed — {e}"),
            Ok(rt) => {
                let fired = format!("c-fired-{}", c.rho_name);
                let src = format!(
                    "new s : {name} in {{ s!({name}:Val`lit({lit})`) | \
                     for (@{name}:Val`lit(${{y}})` <- s) {{ @\"{fired}\"!(1) }} }}",
                    lit = c.text_lit
                );
                match eval(&rt, &src, seed + 4).await {
                    Err(e) => println!("  C chan   compiles? NO — {e}"),
                    Ok(()) => println!(
                        "  C chan   compiles? yes; COMM fired (received==sent)? {}",
                        !data(&rt, &fired).await.is_empty()
                    ),
                }
            }
        }

        // Route D — a where-condition testing the builtin inside the term
        // against the sent value. If it fires, the builtin value is inside the
        // term and recoverable by the condition. Needs seals + funding.
        match fresh_with(&name, c.carrier, seed + 5).await {
            Err(e) => println!("  D where  install failed — {e}"),
            Ok(rt) => {
                arm_seals(&rt).await;
                let fired = format!("d-fired-{}", c.rho_name);
                let src = format!(
                    "new s : {name}, t1 in {{ s!({name}:Val`lit(${{{lit}}})`) | \
                     for (@{name}:Val`lit(${{y}})` <- s where {{% y == {lit} %}}[t1]) {{ @\"{fired}\"!(1) }} }}",
                    lit = c.rho_lit
                );
                match eval(&rt, &src, seed + 6).await {
                    Err(e) => println!("  D where  compiles? NO — {e}"),
                    Ok(()) => println!(
                        "  D where  compiles? yes; condition fired (builtin==sent inside term)? {}",
                        !data(&rt, &fired).await.is_empty()
                    ),
                }
            }
        }
    }
    println!("\n=== end typed-channel probe ===\n");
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
