use mettail_elab::canonical::RhoValue;
use mettail_elab::module::CanonicalModuleDependency;
use mettail_elab::registry::RegistryModuleRecord;
use mettail_elab::resolve::ModuleRef;
use mettail_rholang_codegen::ReflectedCodecBudget;
use mettail_rholang_runtime::guard_discharge::LoweringOptions;
use mettail_rholang_runtime::language_install::RegistrySnapshot;
use mettail_rholang_runtime::rholang_ast::RholangPreparationPolicy;
use mettail_rholang_runtime::semantic_wire::{
    decode_projection_result_v3, decode_u64, DecodedProjectionResult,
};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Expr;
use proptest::collection::vec;
use proptest::prelude::{Just, Strategy};
use proptest::prop_oneof;
use proptest::sample::select;
use proptest::test_runner::{Config, TestRunner};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

use super::*;
use crate::rust::runtime::f1r3lang::{
    ensure_eval_registry, inline_language_install_policy, F1r3langComposition,
};
use crate::rust::runtime::registry_pin::{PinnedVersionedRegistry, RegistryPins};

const PUBLISHER: &str = "00";
const BASE_URI: &str = "rho:lib:1.0.0:00:pin-base:1.0.0";
const BASE_NEXT_URI: &str = "rho:lib:1.0.0:00:pin-base:1.0.1";
const BASE_WILDCARD_URI: &str = "rho:lib:1.0.0:00:pin-base:1.*";
const PAIR_URI: &str = "rho:lib:1.0.0:00:pin-pair:1.0.0";
const LATE_URI: &str = "rho:lib:1.0.0:00:pin-late:1.0.0";
const OLD_URI: &str = "rho:lib:1.0.0:00:pin-old:1.0.0";
const BAD_URI: &str = "rho:lib:1.0.0:00:pin-bad:1.0.0";
const MISSING_URI: &str = "rho:lib:1.0.0:00:pin-missing:1.0.0";
const FLAG_URI: &str = "rho:lib:1.0.0:00:pin-flag:1.0.0";
const REGEX_URI: &str = "rho:lib:1.0.0:00:regex-gslt:1.0.0";
const REGEX_MODULE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../mettail-module-dev/mettail-rust/rholang-runtime/tests/fixtures/regex_gslt.rho"
));

const LATE_MODULE: &str = r#"Module PinLate { Theory Late() { Types { LateExpr; } Terms { LateLiteral . |- "late" : LateExpr; } } theory Late() }"#;
const OLD_MODULE: &str = r#"Module PinOld { Theory Old() { Types { OldExpr; } Terms { OldLiteral . |- "old" : OldExpr; } } theory Old() }"#;

fn base_module(literal: &str) -> String {
    format!(
        r#"Module PinBase {{ Theory Base() {{ Types {{ BaseExpr; }} Terms {{ BaseLiteral . |- "{literal}" : BaseExpr; }} }} theory Base() }}"#
    )
}

fn pair_module() -> String {
    format!(
        r#"(import "{BASE_URI}" as base Module PinPair {{ Theory Pair() {{ Types {{ PairExpr; }} Terms {{ PairLiteral . |- "pair" : PairExpr; }} }} theory Pair() theory base.Base() }})"#
    )
}

fn publish_source() -> String {
    format!(
        r#"new getRegistry(`rho:registry:1.0.0`), deployData(`rho:deploy:data`),
    deployerIdOps(`rho:system:deployerId:ops`) in {{
  new registryReply, notify, deployReply, keyReply,
      baseDone, nextDone, pairDone, lateDone, oldDone, badDone, oldDeprecated in {{
    getRegistry!(*registryReply, *notify) |
    deployData!(*deployReply) |
    for (@_timestamp, @deployerId, @_phlo <- deployReply) {{
      deployerIdOps!("pubKeyBytes", deployerId, *keyReply) |
      for (@key <- keyReply) {{ @"pin.publisher"!(key.bytesToHex()) }}
    }} |
    for (@registry <- registryReply) {{
      @registry!("insertVersion", "lib", "pin-base", "1.0.0", {base}, *baseDone) |
      @registry!("insertVersion", "lib", "pin-base", "1.0.1", {next}, *nextDone) |
      @registry!("insertVersion", "lib", "pin-pair", "1.0.0", {pair}, *pairDone) |
      @registry!("insertVersion", "lib", "pin-late", "1.0.0", {late}, *lateDone) |
      @registry!("insertVersion", "lib", "pin-old", "1.0.0", {old}, *oldDone) |
      @registry!("insertVersion", "lib", "pin-bad", "1.0.0", "not a module", *badDone) |
      for (@base <- baseDone; @next <- nextDone; @pair <- pairDone;
           @late <- lateDone; @old <- oldDone; @bad <- badDone) {{
        @"pin.inserted"!([base, next, pair, late, old, bad]) |
        @registry!("deprecateVersion", "lib", "pin-old", "1.0.0", *oldDeprecated)
      }} |
      for (@deprecated <- oldDeprecated) {{ @"pin.deprecated"!(deprecated) }}
    }}
  }}
}}"#,
        base = base_module("base"),
        next = base_module("next"),
        pair = pair_module(),
        late = LATE_MODULE,
        old = OLD_MODULE,
    )
}

fn registry_reference(uri: &str) -> String {
    format!(r#"{{"mettail": "mettail-registry-module-ref/1", "uri": "{uri}"}}"#)
}

fn installed_and_parsed(
    reply: &str,
    module_channel: &str,
    parses: &[(&str, &str, &str, &str)],
) -> String {
    let mut names = Vec::with_capacity(parses.len());
    let mut steps = Vec::with_capacity(2 * parses.len() + 1);
    steps.push(format!(
        r#"@"{module_channel}"!(installed.get("ok").get("module"))"#
    ));
    for (index, (export, text, category, channel)) in parses.iter().enumerate() {
        let parsed = format!("parsed{index}");
        steps.push(format!(
            r#"parse!(["mettail-language-parse/1", installed.get("ok").get("exports_by_name").get("{export}"), "{text}", "{category}", *{parsed}])"#
        ));
        steps.push(format!(
            r#"for (@result <- {parsed}) {{ @"{channel}"!(result.get("ok").get("status")) }}"#
        ));
        names.push(parsed);
    }
    format!(
        "for (@installed <- {reply}) {{\n      new {} in {{\n        {}\n      }}\n    }}",
        names.join(", "),
        steps.join(" |\n        ")
    )
}

fn refused_code(reply: &str, channel: &str) -> String {
    format!(r#"for (@refused <- {reply}) {{ @"{channel}"!(refused.get("error").get("code")) }}"#)
}

fn install_source() -> String {
    let steps = [
        format!("install!({}, *baseInstalled)", registry_reference(BASE_URI)),
        format!("install!({}, *pairInstalled)", registry_reference(PAIR_URI)),
        format!("install!({}, *lateInstalled)", registry_reference(LATE_URI)),
        format!(
            "install!({}, *nextInstalled)",
            registry_reference(BASE_NEXT_URI)
        ),
        format!(
            "install!({}, *wildcardInstalled)",
            registry_reference(BASE_WILDCARD_URI)
        ),
        format!(
            r#"install!((import "{BASE_URI}" as base Module PinInline {{ theory base.Base() }}), *inlineInstalled)"#
        ),
        format!(
            r#"install!((import "{LATE_URI}" as late Module PinLateImport {{ theory late.Late() }}), *unpinnedInstalled)"#
        ),
        installed_and_parsed("baseInstalled", "pin.base.module", &[(
            "Base",
            "base",
            "BaseExpr",
            "pin.base.parse",
        )]),
        installed_and_parsed("pairInstalled", "pin.pair.module", &[
            ("Pair", "pair", "PairExpr", "pin.pair.parse"),
            ("Base", "base", "BaseExpr", "pin.pair.base.parse"),
        ]),
        installed_and_parsed("inlineInstalled", "pin.inline.module", &[(
            "Base",
            "base",
            "BaseExpr",
            "pin.inline.parse",
        )]),
        refused_code("lateInstalled", "pin.late.code"),
        refused_code("nextInstalled", "pin.next.code"),
        refused_code("wildcardInstalled", "pin.wildcard.code"),
        refused_code("unpinnedInstalled", "pin.unpinned-import.code"),
    ];
    format!(
        "new install(`rho:mettail:install`), parse(`rho:mettail:parse`) in {{\n  new baseInstalled, pairInstalled, lateInstalled, nextInstalled, wildcardInstalled,\n      inlineInstalled, unpinnedInstalled in {{\n    {}\n  }}\n}}",
        steps.join(" |\n    ")
    )
}

fn install_base_source() -> String {
    format!(
        "new install(`rho:mettail:install`), parse(`rho:mettail:parse`) in {{\n  new baseInstalled in {{\n    install!({}, *baseInstalled) |\n    {}\n  }}\n}}",
        registry_reference(BASE_URI),
        installed_and_parsed(
            "baseInstalled",
            "pin.base.module",
            &[("Base", "base", "BaseExpr", "pin.base.parse")],
        ),
    )
}

fn flag_module() -> String {
    format!(
        r#"(import "{BASE_URI}" as base Module PinFlag {{ Theory FlagTheory() {{ Types {{ noadmit Flag; noadmit Holder; }} Terms {{ On . |- "on" : Flag; Off . |- "off" : Flag; Box . flag: Flag |- "box" "(" flag ")" : Holder; Check . flag: Flag |- "check" "(" flag ")" : Flag; }} Rewrites {{ CheckOn : (Check (On)) ~> (On); CheckOff : (Check (Off)) ~> (Off); projection Identity : Flag <~> host::Bool {{ OnIdentity : (On) <~> true; OffIdentity : (Off) <~> false; }} projection Invert : Flag <~> host::Bool {{ OnInvert : (On) <~> false; OffInvert : (Off) <~> true; }} }} }} theory FlagTheory() theory base.Base() }})"#
    )
}

fn publish_flag_source() -> String {
    format!(
        r#"new getRegistry(`rho:registry:1.0.0`) in {{
  new registryReply, notify, baseDone, flagDone in {{
    getRegistry!(*registryReply, *notify) |
    for (@registry <- registryReply) {{
      @registry!("insertVersion", "lib", "pin-base", "1.0.0", {base}, *baseDone) |
      @registry!("insertVersion", "lib", "pin-flag", "1.0.0", {flag}, *flagDone) |
      for (@base <- baseDone; @flag <- flagDone) {{ @"pin.flag.inserted"!([base, flag]) }}
    }}
  }}
}}"#,
        base = base_module("base"),
        flag = flag_module(),
    )
}

fn publish_regex_source() -> String {
    format!(
        r#"new getRegistry(`rho:registry:1.0.0`) in {{
  new registryReply, notify, regexDone in {{
    getRegistry!(*registryReply, *notify) |
    for (@registry <- registryReply) {{
      @registry!("insertVersion", "lib", "regex-gslt", "1.0.0", {REGEX_MODULE}, *regexDone) |
      for (@regex <- regexDone) {{ @"pin.regex.inserted"!([regex]) }}
    }}
  }}
}}"#
    )
}

fn install_flag_source() -> String {
    format!(
        r#"new install(`rho:mettail:install`), parse(`rho:mettail:parse`),
    project(`rho:mettail:flt:project`) in {{
  new flagInstalled, handles, parsedBase, reversed in {{
    install!({reference}, *flagInstalled) |
    for (@installed <- flagInstalled) {{
      @"pin.flag.module"!(installed.get("ok").get("module")) |
      handles!(installed.get("ok").get("exports_by_name").get("FlagTheory")) |
      parse!(["mettail-language-parse/1",
        installed.get("ok").get("exports_by_name").get("Base"), "base", "BaseExpr", *parsedBase]) |
      for (@result <- parsedBase) {{ @"pin.flag.base.parse"!(result.get("ok").get("status")) }}
    }} |
    for (h <- handles) {{
      @"pin.flag.expected.box"!(h:Holder`box(on)`) |
      project!([3, *h, "Identity", 0, h:Flag`on`, 1, [], "pin.flag.identity.on"]) |
      project!([3, *h, "Invert", 0, h:Flag`on`, 1, [], "pin.flag.invert.on"]) |
      project!([3, *h, "Identity", 1, true, 1, [], *reversed]) |
      for (@[3, 0, [2, [[term, receipt]], [1, 0]], usage] <- reversed) {{
        @"pin.flag.reversed.box"!(h:Holder`box(${{term:Flag}})`)
      }}
    }}
  }}
}}"#,
        reference = registry_reference(FLAG_URI),
    )
}

fn install_regex_source() -> String {
    format!(
        r#"new install(`rho:mettail:install`), observe(`rho:mettail:flt:observe-relation`) in {{
  new regexInstalled, handles, nullable in {{
    install!({reference}, *regexInstalled) |
    for (@installed <- regexInstalled) {{
      @"pin.regex.module"!(installed.get("ok").get("module")) |
      handles!(installed.get("ok").get("exports_by_name").get("Regex"))
    }} |
    for (regex <- handles) {{
      observe!([2, *regex, "Computation", "CheckBooleanTerminal", "TerminalVerdict",
        regex:Computation`nullable(a?)`, [], *nullable])
    }} |
    for (@[2, 0, [[term, relationReceipt, terminalReceipts, projectionReceipts]], usage] <- nullable) {{
      @"pin.regex.nullable"!(true)
    }}
  }}
}}"#,
        reference = registry_reference(REGEX_URI),
    )
}

fn pinned_composition(pins: &[&str]) -> F1r3langComposition {
    F1r3langComposition::with_registry_pins(
        RegistryPins::from_uris(pins.iter().copied()).expect("the test pins are valid"),
        inline_language_install_policy(),
        RholangPreparationPolicy {
            max_source_bytes: 1_000_000,
            max_import_entries: 16,
            max_import_nodes: 4096,
            max_import_payload_bytes: 65_536,
            lowering: LoweringOptions::NO_DISCHARGE,
        },
        100_000_000,
    )
    .expect("the pinned F1R3Lang composition is valid")
}

async fn pinned_runtime(
    stores: &mut InMemoryStoreManager,
    composition: &mut F1r3langComposition,
) -> RhoRuntimeImpl {
    create_runtime_from_kv_store_for_epoch(
        EventCodecEpoch::CostV2,
        stores
            .eval_stores()
            .await
            .expect("the in-memory eval stores open"),
        Arc::new(HashMap::new()),
        false,
        &mut composition.definitions,
        Arc::new(Box::new(composition.evaluation.matcher.clone())),
        ExternalServices::noop(),
    )
    .await
    .expect("the registry pin test runtime initializes")
}

async fn pinned_service(
    stores: &mut InMemoryStoreManager,
    pins: &[&str],
) -> Result<(ReplGrpcServiceImpl, Arc<PinnedVersionedRegistry>), String> {
    let mut composition = pinned_composition(pins);
    let mut runtime = pinned_runtime(stores, &mut composition).await;
    ensure_eval_registry(&mut runtime).await?;
    composition.fill_registry_pins(&mut runtime).await?;
    let registry = composition
        .registry_pins
        .clone()
        .expect("a pinned composition keeps its registry");
    assert!(composition
        .evaluation
        .lookahead
        .bind_standalone_host(runtime.cost().clone()));
    Ok((
        ReplGrpcServiceImpl::with_f1r3lang(runtime, composition.evaluation),
        registry,
    ))
}

async fn started(
    stores: &mut InMemoryStoreManager,
    pins: &[&str],
) -> (ReplGrpcServiceImpl, Arc<PinnedVersionedRegistry>) {
    match pinned_service(stores, pins).await {
        Ok(service) => service,
        Err(error) => panic!("the node must start with the pins {pins:?}: {error}"),
    }
}

async fn refused_start(stores: &mut InMemoryStoreManager, pins: &[&str]) -> String {
    match pinned_service(stores, pins).await {
        Ok(_) => panic!("the node must refuse to start with the pins {pins:?}"),
        Err(error) => error,
    }
}

async fn publish(stores: &mut InMemoryStoreManager, commit: bool) {
    let (service, _) = started(stores, &[]).await;
    assert_clean(&public_eval(&service, &publish_source()).await);
    assert_eq!(strings(&public_values(&service, "pin.publisher").await), [
        PUBLISHER
    ]);
    assert_eq!(
        boolean_lists(&public_values(&service, "pin.inserted").await),
        [[true; 6]]
    );
    assert_eq!(
        booleans(&public_values(&service, "pin.deprecated").await),
        [true]
    );
    if commit {
        service.runtime.lock().await.create_checkpoint().await;
    }
    drop(service);
}

fn pinned_record(registry: &PinnedVersionedRegistry, uri: &str) -> RegistryModuleRecord {
    match registry.lookup_module(uri) {
        Ok(Some(record)) => record,
        other => panic!("`{uri}` must be pinned, got {other:?}"),
    }
}

async fn publish_committed(
    stores: &mut InMemoryStoreManager,
    source: &str,
    channel: &str,
    count: usize,
) {
    let (service, _) = started(stores, &[]).await;
    assert_clean(&public_eval(&service, source).await);
    assert_eq!(boolean_lists(&public_values(&service, channel).await), [
        vec![true; count]
    ]);
    service.runtime.lock().await.create_checkpoint().await;
    drop(service);
}

fn export_schema<'a>(record: &'a RegistryModuleRecord, export: &str) -> Option<&'a str> {
    match record.exports.get(export) {
        Some(RhoValue::Map(fields)) => match fields.get("mettail") {
            Some(RhoValue::String(schema)) => Some(schema.as_str()),
            _ => None,
        },
        _ => None,
    }
}

fn projected_boolean(values: &[Par]) -> bool {
    let fields = match values {
        [reply] => match expression(reply) {
            ExprInstance::EListBody(list) => &list.ps,
            other => panic!("expected a projection reply list, got {other:?}"),
        },
        _ => panic!("expected one projection reply, got {values:?}"),
    };
    let mut work = 0;
    let mut cancel = || false;
    let mut budget = ReflectedCodecBudget::new(&mut work, 1_000_000, 1_000_000, &mut cancel);
    match fields.as_slice() {
        [abi, status, result, _usage] => {
            assert_eq!(decode_u64(abi, &mut budget), Ok(3));
            assert_eq!(decode_u64(status, &mut budget), Ok(0));
            let DecodedProjectionResult::Selected {
                results,
                selected_index,
            } = decode_projection_result_v3(result, &mut budget)
                .expect("complete public projection result")
            else {
                panic!("expected the selected projection family");
            };
            assert_eq!(selected_index, Some(0));
            match results.as_slice() {
                [selected] => boolean(selected.term),
                other => panic!("expected one selected projection, got {}", other.len()),
            }
        }
        other => panic!("expected a four-field projection reply, got {other:?}"),
    }
}

fn assert_clean(response: &ReplResponse) {
    assert!(
        response.output.contains("Storage Contents"),
        "{}",
        response.output
    );
    assert!(
        !response.output.contains("Errors received"),
        "{}",
        response.output
    );
    assert!(
        !response.output.starts_with("Error:"),
        "{}",
        response.output
    );
}

fn expression(value: &Par) -> &ExprInstance {
    match value.exprs.as_slice() {
        [Expr {
            expr_instance: Some(instance),
        }] => instance,
        _ => panic!("expected one expression, got {value:?}"),
    }
}

fn strings(values: &[Par]) -> Vec<String> {
    let mut decoded = Vec::with_capacity(values.len());
    for value in values {
        match expression(value) {
            ExprInstance::GString(text) => decoded.push(text.clone()),
            other => panic!("expected a string, got {other:?}"),
        }
    }
    decoded
}

fn boolean(value: &Par) -> bool {
    match expression(value) {
        ExprInstance::GBool(flag) => *flag,
        other => panic!("expected a Boolean, got {other:?}"),
    }
}

fn booleans(values: &[Par]) -> Vec<bool> {
    let mut decoded = Vec::with_capacity(values.len());
    decoded.extend(values.iter().map(boolean));
    decoded
}

fn boolean_lists(values: &[Par]) -> Vec<Vec<bool>> {
    let mut decoded = Vec::with_capacity(values.len());
    for value in values {
        match expression(value) {
            ExprInstance::EListBody(list) => decoded.push(booleans(&list.ps)),
            other => panic!("expected a list, got {other:?}"),
        }
    }
    decoded
}

#[tokio::test]
async fn published_modules_pin_at_restart_and_install_by_uri() {
    let mut stores = InMemoryStoreManager::new();
    publish(&mut stores, true).await;
    let (service, registry) = started(&mut stores, &[PAIR_URI, BASE_URI]).await;
    let base = pinned_record(&registry, BASE_URI);
    let pair = pinned_record(&registry, PAIR_URI);
    assert_eq!(pair.dependencies, [CanonicalModuleDependency {
        reference: ModuleRef::Registry(BASE_URI.to_owned()),
        commitment: base
            .content_commitment()
            .expect("the pinned BASE record has a content commitment"),
    }]);
    assert_eq!(pair.source, "");
    assert_clean(&public_eval(&service, &install_source()).await);
    for (channel, module) in [
        ("pin.base.module", "PinBase"),
        ("pin.pair.module", "PinPair"),
        ("pin.inline.module", "PinInline"),
    ] {
        assert_eq!(
            strings(&public_values(&service, channel).await),
            [module],
            "{channel}"
        );
    }
    for channel in [
        "pin.base.parse",
        "pin.pair.parse",
        "pin.pair.base.parse",
        "pin.inline.parse",
    ] {
        assert_eq!(
            strings(&public_values(&service, channel).await),
            ["accepted"],
            "{channel}"
        );
    }
    for channel in ["pin.late.code", "pin.next.code", "pin.wildcard.code"] {
        assert_eq!(
            strings(&public_values(&service, channel).await),
            ["RegistryModuleNotFound"],
            "{channel}"
        );
    }
    assert_eq!(
        strings(&public_values(&service, "pin.unpinned-import.code").await),
        ["InvalidSurfaceDdl"]
    );
}

#[tokio::test]
async fn startup_refuses_missing_deprecated_non_module_and_unconfigured_import_pins() {
    let mut stores = InMemoryStoreManager::new();
    publish(&mut stores, true).await;
    let (service, _) = started(&mut stores, &[]).await;
    let root = service.runtime.lock().await.get_root().await;
    drop(service);
    for (uri, phrase) in [
        (MISSING_URI, "is not published"),
        (OLD_URI, "is not published"),
        (BAD_URI, "is not a registry module"),
        (PAIR_URI, "is not configured"),
    ] {
        let error = refused_start(&mut stores, &[uri]).await;
        assert!(error.contains(uri), "{error}");
        assert!(error.contains(phrase), "{error}");
    }
    let (service, _) = started(&mut stores, &[BASE_URI]).await;
    assert_eq!(service.runtime.lock().await.get_root().await, root);
}

#[tokio::test]
async fn registry_pin_fill_leaves_the_eval_rspace_unchanged() {
    let mut stores = InMemoryStoreManager::new();
    publish(&mut stores, true).await;
    let mut composition = pinned_composition(&[BASE_URI, PAIR_URI]);
    let mut runtime = pinned_runtime(&mut stores, &mut composition).await;
    ensure_eval_registry(&mut runtime)
        .await
        .expect("the committed eval registry is installed");
    let root = runtime.get_root().await;
    let hot_changes = runtime.get_hot_changes().await;
    composition
        .fill_registry_pins(&mut runtime)
        .await
        .expect("BASE and PAIR pin");
    assert!(matches!(
        &composition.registry_pins,
        Some(registry) if registry.is_filled()
    ));
    assert_eq!(runtime.get_root().await, root);
    assert_eq!(runtime.get_hot_changes().await, hot_changes);
    match composition.fill_registry_pins(&mut runtime).await {
        Err(error) => assert!(error.contains("already filled"), "{error}"),
        Ok(()) => panic!("a second fill must refuse"),
    }
}

#[tokio::test]
async fn pinned_snapshot_refuses_differing_payloads_and_unpinned_uris() {
    let mut stores = InMemoryStoreManager::new();
    publish(&mut stores, true).await;
    let (_service, registry) = started(&mut stores, &[BASE_URI, PAIR_URI]).await;
    let base = pinned_record(&registry, BASE_URI);
    let pair = pinned_record(&registry, PAIR_URI);
    let base_payload = base
        .signed_payload()
        .expect("the pinned BASE record has a signed payload");
    let pair_payload = pair
        .signed_payload()
        .expect("the pinned PAIR record has a signed payload");
    assert_eq!(
        registry.verify_module_trust(BASE_URI, &base_payload, &base.signatures),
        Ok(())
    );
    match registry.verify_module_trust(BASE_URI, &pair_payload, &pair.signatures) {
        Err(message) => assert!(
            message.contains("differs from its startup pin"),
            "{message}"
        ),
        Ok(()) => panic!("the PAIR payload must not verify as BASE"),
    }
    assert!(registry
        .verify_module_trust(
            BASE_URI,
            &base_payload,
            &RhoValue::String("forged".to_owned())
        )
        .is_err());
    match registry.verify_module_trust(LATE_URI, &base_payload, &base.signatures) {
        Err(message) => assert!(message.contains("is not a startup-pinned"), "{message}"),
        Ok(()) => panic!("an unpinned URI must not verify"),
    }
    for uri in [
        LATE_URI.to_owned(),
        BASE_NEXT_URI.to_owned(),
        format!("{BASE_URI} "),
    ] {
        assert_eq!(registry.lookup_module(&uri), Ok(None), "{uri}");
    }
    assert!(matches!(registry.lookup_language("Base"), Ok(None)));
}

#[tokio::test]
async fn successful_public_request_is_durable_for_startup_pins() {
    let mut stores = InMemoryStoreManager::new();
    publish(&mut stores, false).await;
    let (_service, registry) = started(&mut stores, &[BASE_URI]).await;
    assert!(registry.is_filled());
    assert!(matches!(registry.lookup_module(BASE_URI), Ok(Some(_))));
}

#[derive(Clone, Debug)]
enum RegistryOperation {
    PublishBaseVersion { minor: u8, patch: u8 },
    RepublishPinnedBase,
    PublishUnpinned { project: &'static str },
    DeprecatePinnedBase,
    ApprovePinnedBase,
}

impl RegistryOperation {
    fn source(&self) -> String {
        let request = match self {
            Self::PublishBaseVersion { minor, patch } => format!(
                r#"@registry!("insertVersion", "lib", "pin-base", "1.{minor}.{patch}", {}, *done)"#,
                base_module(&format!("v{minor}{patch}"))
            ),
            Self::RepublishPinnedBase => format!(
                r#"@registry!("insertVersion", "lib", "pin-base", "1.0.0", {}, *done)"#,
                base_module("forged")
            ),
            Self::PublishUnpinned { project } => format!(
                r#"@registry!("insertVersion", "lib", "{project}", "1.0.0", {LATE_MODULE}, *done)"#
            ),
            Self::DeprecatePinnedBase => {
                r#"@registry!("deprecateVersion", "lib", "pin-base", "1.0.0", *done)"#.to_owned()
            }
            Self::ApprovePinnedBase => {
                r#"@registry!("approveVersion", "lib", "pin-base", "1.0.0", *done)"#.to_owned()
            }
        };
        format!(
            "new getRegistry(`rho:registry:1.0.0`) in {{\n  new registryReply, notify, done in {{\n    getRegistry!(*registryReply, *notify) |\n    for (@registry <- registryReply) {{\n      {request}\n    }}\n  }}\n}}"
        )
    }
}

fn registry_operation() -> impl Strategy<Value = RegistryOperation> {
    prop_oneof![
        (1u8..=3, 0u8..=3)
            .prop_map(|(minor, patch)| RegistryOperation::PublishBaseVersion { minor, patch }),
        Just(RegistryOperation::RepublishPinnedBase),
        select(vec!["pin-late", "pin-other"])
            .prop_map(|project| RegistryOperation::PublishUnpinned { project }),
        Just(RegistryOperation::DeprecatePinnedBase),
        Just(RegistryOperation::ApprovePinnedBase),
    ]
}

struct PinnedFixture {
    service: ReplGrpcServiceImpl,
    registry: Arc<PinnedVersionedRegistry>,
    root: Blake2b256Hash,
    base: RegistryModuleRecord,
    payload: Vec<u8>,
}

async fn registry_case(fixture: &PinnedFixture, operations: &[RegistryOperation]) {
    fixture
        .service
        .runtime
        .lock()
        .await
        .reset(&fixture.root)
        .await
        .expect("each case starts from the pinned root");
    for operation in operations {
        assert_clean(&public_eval(&fixture.service, &operation.source()).await);
    }
    let registry = &fixture.registry;
    assert_eq!(
        registry.lookup_module(BASE_URI),
        Ok(Some(fixture.base.clone()))
    );
    assert_eq!(
        registry.verify_module_trust(BASE_URI, &fixture.payload, &RhoValue::Nil),
        Ok(())
    );
    assert!(registry
        .verify_module_trust(BASE_URI, b"altered", &RhoValue::Nil)
        .is_err());
    assert!(registry
        .verify_module_trust(
            BASE_URI,
            &fixture.payload,
            &RhoValue::String("forged".to_owned())
        )
        .is_err());
    assert!(registry
        .verify_module_trust(LATE_URI, &fixture.payload, &RhoValue::Nil)
        .is_err());
    for uri in [LATE_URI, BASE_NEXT_URI, "rho:lib:1.0.0:00:pin-base:1.1.0"] {
        assert_eq!(registry.lookup_module(uri), Ok(None), "{uri}");
    }
    assert_clean(&public_eval(&fixture.service, &install_base_source()).await);
    assert_eq!(
        strings(&public_values(&fixture.service, "pin.base.parse").await),
        ["accepted"]
    );
}

#[test]
fn startup_pin_is_constant_under_later_registry_operations() {
    let executor = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("the property test Tokio runtime builds");
    let _runtime_context = executor.enter();
    let mut stores = InMemoryStoreManager::new();
    let fixture = executor.block_on(async {
        publish(&mut stores, true).await;
        let (service, registry) = started(&mut stores, &[BASE_URI]).await;
        let root = service.runtime.lock().await.get_root().await;
        let base = pinned_record(&registry, BASE_URI);
        let payload = base
            .signed_payload()
            .expect("the pinned BASE record has a signed payload");
        PinnedFixture {
            service,
            registry,
            root,
            base,
            payload,
        }
    });
    let mut runner = TestRunner::new(Config {
        cases: 12,
        failure_persistence: None,
        ..Config::default()
    });
    runner
        .run(&vec(registry_operation(), 1..=4), |operations| {
            executor.block_on(registry_case(&fixture, &operations));
            Ok(())
        })
        .expect("startup pins stay constant under later registry operations");
}

#[tokio::test]
async fn published_language4_module_pins_at_restart_and_installs_by_uri() {
    let mut stores = InMemoryStoreManager::new();
    publish_committed(&mut stores, &publish_flag_source(), "pin.flag.inserted", 2).await;
    let (service, registry) = started(&mut stores, &[FLAG_URI, BASE_URI]).await;
    let base = pinned_record(&registry, BASE_URI);
    let flag = pinned_record(&registry, FLAG_URI);
    assert_eq!(flag.dependencies, [CanonicalModuleDependency {
        reference: ModuleRef::Registry(BASE_URI.to_owned()),
        commitment: base
            .content_commitment()
            .expect("the pinned BASE record has a content commitment"),
    }]);
    assert_eq!(export_schema(&flag, "FlagTheory"), Some("language/4"));
    assert_clean(&public_eval(&service, &install_flag_source()).await);
    assert_eq!(
        strings(&public_values(&service, "pin.flag.module").await),
        ["PinFlag"]
    );
    assert_eq!(
        strings(&public_values(&service, "pin.flag.base.parse").await),
        ["accepted"]
    );
    for (channel, expected) in [
        ("pin.flag.identity.on", true),
        ("pin.flag.invert.on", false),
    ] {
        assert_eq!(
            projected_boolean(&public_values(&service, channel).await),
            expected,
            "{channel}"
        );
    }
    let reversed = public_values(&service, "pin.flag.reversed.box").await;
    assert_eq!(reversed.len(), 1);
    assert_eq!(
        reversed,
        public_values(&service, "pin.flag.expected.box").await
    );
    let flag_payload = flag
        .signed_payload()
        .expect("the pinned projected record has a signed payload");
    let base_payload = base
        .signed_payload()
        .expect("the pinned BASE record has a signed payload");
    assert_eq!(
        registry.verify_module_trust(FLAG_URI, &flag_payload, &flag.signatures),
        Ok(())
    );
    match registry.verify_module_trust(FLAG_URI, &base_payload, &base.signatures) {
        Err(message) => assert!(
            message.contains("differs from its startup pin"),
            "{message}"
        ),
        Ok(()) => panic!("the BASE payload must not verify as the projected module"),
    }
}

#[tokio::test]
async fn published_regex_module_pins_at_restart_and_installs_by_uri() {
    let mut stores = InMemoryStoreManager::new();
    publish_committed(
        &mut stores,
        &publish_regex_source(),
        "pin.regex.inserted",
        1,
    )
    .await;
    let (service, registry) = started(&mut stores, &[REGEX_URI]).await;
    let regex = pinned_record(&registry, REGEX_URI);
    assert!(regex.dependencies.is_empty(), "{:?}", regex.dependencies);
    assert_eq!(export_schema(&regex, "Regex"), Some("language/4"));
    assert_clean(&public_eval(&service, &install_regex_source()).await);
    assert_eq!(
        strings(&public_values(&service, "pin.regex.module").await),
        ["RegexGSLT"]
    );
    assert_eq!(
        booleans(&public_values(&service, "pin.regex.nullable").await),
        [true]
    );
}
