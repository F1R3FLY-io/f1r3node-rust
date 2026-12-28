#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;
use std::panic::AssertUnwindSafe;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use futures::FutureExt;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::compiler::theory_check;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const MONOID: &str = r#"
Theory Monoid() {
  Types { Elem; }
  Exports { Elem; }
  Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem;
  }
}
"#;

const TYPED: &str = "new s : Monoid in { s!(Monoid:Elem`1`) }";
const UNKNOWN: &str = "new s : NotInstalled in { Nil }";
const PANICS: [&str; 2] = [
    "contract q(@s, ...r) = { Nil }",
    "select { s <- @Nil => { Nil } }",
];

fn install(name: &str, source: &str) -> String {
    let hex: String = source.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{hex}".hexToBytes(), *ack) | for (@r <- ack) {{ @"installed {name}"!(r) }}
           }}"#
    )
}

fn not_yet_checked(source: &str) -> bool {
    matches!(
        Compiler::source_to_adt(source),
        Err(InterpreterError::TypedChannelNotYetChecked { .. })
    )
}

#[test]
fn a_caught_panic_in_the_compile_step_leaves_the_theory_check_as_it_was() {
    let on_its_own_thread = std::thread::spawn(|| {
        let reactor = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        reactor.block_on(with_runtime("r16-unwind-", |runtime| async move {
            let installed = runtime
                .evaluate(
                    &install("Monoid", MONOID),
                    Cost::create(i64::MAX, "r16".to_string()),
                    HashMap::new(),
                    Blake2b512Random::create_from_bytes(&[0]),
                )
                .await
                .expect("the install runs");
            assert!(installed.errors.is_empty(), "{:?}", installed.errors);

            assert!(!theory_check::is_active());
            assert!(not_yet_checked(TYPED));
            assert!(not_yet_checked(UNKNOWN));

            for (index, source) in PANICS.iter().enumerate() {
                let attempt = runtime.evaluate(
                    source,
                    Cost::create(1_000_000, "r16".to_string()),
                    HashMap::new(),
                    Blake2b512Random::create_from_bytes(&[index as u8 + 1]),
                );
                assert!(AssertUnwindSafe(attempt).catch_unwind().await.is_err());

                assert!(!theory_check::is_active(), "{source}");
                assert!(not_yet_checked(TYPED), "{source}");
                assert!(not_yet_checked(UNKNOWN), "{source}");
            }
        }));
    });
    on_its_own_thread.join().expect("the thread ends");
}

#[test]
fn a_panic_inside_within_or_as_skeleton_restores_the_previous_value() {
    let on_its_own_thread = std::thread::spawn(|| {
        assert!(!theory_check::is_active());
        let skeleton = std::panic::catch_unwind(|| {
            theory_check::as_skeleton(|| {
                assert!(theory_check::is_active());
                panic!("inside the skeleton");
            })
        });
        assert!(skeleton.is_err());
        assert!(!theory_check::is_active());

        let nested = std::panic::catch_unwind(|| {
            theory_check::as_skeleton(|| {
                let inner = std::panic::catch_unwind(|| {
                    theory_check::within(None, || panic!("inside within"))
                });
                assert!(inner.is_err());
                assert!(theory_check::is_active());
            })
        });
        assert!(nested.is_ok());
        assert!(!theory_check::is_active());
    });
    on_its_own_thread.join().expect("the thread ends");
}
