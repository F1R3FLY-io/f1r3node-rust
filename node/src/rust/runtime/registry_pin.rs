use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::OnceLock;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use itertools::Itertools;
use mettail_elab::ast::ModuleFile;
use mettail_elab::canonical::RhoValue;
use mettail_elab::module::CanonicalModuleValue;
use mettail_elab::registry::{
    RegistryLanguageRecord, RegistryModuleRecord, REGISTRY_MODULE_SCHEMA_V1,
};
use mettail_elab::resolve::{ModuleRef, Program, RegistryResolver, VersionedRegistryReader};
use mettail_elab::wire::{decode_ddl_value, ParsedDdl};
use mettail_rholang_runtime::language_install::{
    par_to_canonical_value, CanonicalValueLimits, LanguageInstallService, RegistrySnapshot,
};
use models::rhoapi::Par;
use models::rust::rholang::implicits::GPrivateBuilder;
use rholang::rust::build::compile_rholang_source::CompiledRholangSource;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::frontend::PreparedProgram;
use rholang::rust::interpreter::registry::semver::{parse_pattern, Pattern};
use rholang::rust::interpreter::registry::versioned_urn::{parse_urn, ParsedUrn};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};

pub const REGISTRY_PINS_ENVIRONMENT: &str = "F1R3LANG_REGISTRY_PINS";
pub const MAX_REGISTRY_PINS: usize = 256;
const REGISTRY_SERVICE_VERSION: &str = "1.0.0";
const REPLY_URN_PREFIX: &str = "rho:f1r3lang:registry-pin:";
const FILL_SOURCE_NAME: &str = "F1r3langRegistryPins.rho";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegistryPins {
    uris: Vec<String>,
}

impl RegistryPins {
    pub fn from_setting(setting: Option<&str>) -> Result<Self, RegistryPinError> {
        match setting.map(str::trim) {
            None | Some("") => Ok(Self::default()),
            Some(entries) => Self::from_uris(entries.split(',').map(str::trim)),
        }
    }

    pub fn from_uris<I, S>(uris: I) -> Result<Self, RegistryPinError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let entries: Vec<S> = uris.into_iter().collect();
        if entries.len() > MAX_REGISTRY_PINS {
            return Err(RegistryPinError::TooManyPins {
                count: entries.len(),
                limit: MAX_REGISTRY_PINS,
            });
        }
        let mut seen = BTreeSet::new();
        let mut checked = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter().enumerate() {
            let uri = entry.as_ref();
            if uri.is_empty() {
                return Err(RegistryPinError::EmptyPinEntry { index });
            }
            check_pin_uri(uri)?;
            if !seen.insert(uri) {
                return Err(RegistryPinError::DuplicatePin {
                    uri: uri.to_owned(),
                });
            }
            checked.push(uri.to_owned());
        }
        Ok(Self { uris: checked })
    }

    pub fn uris(&self) -> &[String] { &self.uris }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PinnedModule {
    pub(crate) record: RegistryModuleRecord,
    pub(crate) signed_payload: Vec<u8>,
    pub(crate) content_commitment: [u8; 32],
}

pub struct PinnedVersionedRegistry {
    pins: RegistryPins,
    pinned: OnceLock<BTreeMap<String, PinnedModule>>,
}

impl PinnedVersionedRegistry {
    pub fn new(pins: RegistryPins) -> Self {
        Self {
            pins,
            pinned: OnceLock::new(),
        }
    }

    pub fn pins(&self) -> &RegistryPins { &self.pins }

    pub fn is_filled(&self) -> bool { self.pinned.get().is_some() }

    pub(crate) async fn fill(
        &self,
        service: &LanguageInstallService,
        runtime: &mut RhoRuntimeImpl,
    ) -> Result<(), RegistryPinError> {
        if self.is_filled() {
            return Err(RegistryPinError::AlreadyFilled);
        }
        let uris = self.pins.uris();
        if uris.is_empty() {
            return self.set(BTreeMap::new());
        }
        let payloads = read_payloads(runtime, uris).await?;
        let mut values = Vec::with_capacity(payloads.len());
        for (uri, payload) in uris.iter().zip(&payloads) {
            let value = par_to_canonical_value(payload, CanonicalValueLimits::default()).map_err(
                |error| RegistryPinError::Decode {
                    uri: uri.clone(),
                    message: error.to_string(),
                },
            )?;
            values.push(value);
        }
        let pinned = pin_values(uris, values, service)?;
        for (uri, pin) in &pinned {
            tracing::info!(
                uri = %uri,
                module = module_name(&pin.record),
                exports = %pin.record.exports.keys().join(", "),
                content_commitment = %hex::encode(pin.content_commitment),
                "F1R3Lang registry pin admitted"
            );
        }
        self.set(pinned)
    }

    fn set(&self, pinned: BTreeMap<String, PinnedModule>) -> Result<(), RegistryPinError> {
        self.pinned
            .set(pinned)
            .map_err(|_| RegistryPinError::AlreadyFilled)
    }

    fn filled(&self) -> Result<&BTreeMap<String, PinnedModule>, String> {
        self.pinned
            .get()
            .ok_or_else(|| "F1R3Lang registry pins are not filled".to_owned())
    }
}

impl RegistrySnapshot for PinnedVersionedRegistry {
    fn lookup_module(&self, uri: &str) -> Result<Option<RegistryModuleRecord>, String> {
        Ok(self.filled()?.get(uri).map(|pin| pin.record.clone()))
    }

    fn lookup_language(&self, _name: &str) -> Result<Option<RegistryLanguageRecord>, String> {
        self.filled().map(|_| None)
    }

    fn verify_module_trust(
        &self,
        uri: &str,
        signed_payload: &[u8],
        signatures: &RhoValue,
    ) -> Result<(), String> {
        check_pin(uri, self.filled()?.get(uri), signed_payload, signatures)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RegistryPinError {
    #[error("F1R3LANG_REGISTRY_PINS is not valid Unicode")]
    NotUnicode,
    #[error("F1R3LANG_REGISTRY_PINS entry {index} is empty")]
    EmptyPinEntry { index: usize },
    #[error("F1R3LANG_REGISTRY_PINS lists `{uri}` more than once")]
    DuplicatePin { uri: String },
    #[error("F1R3LANG_REGISTRY_PINS lists {count} URIs, above the limit of {limit}")]
    TooManyPins { count: usize, limit: usize },
    #[error("registry pin `{uri}` is invalid: {reason}")]
    InvalidPinUri { uri: String, reason: &'static str },
    #[error("registry pin program did not compile: {0}")]
    Compile(String),
    #[error("registry pin evaluation failed: {0}")]
    Evaluation(String),
    #[error("registry pin evaluation reported errors: {0}")]
    EvaluationErrors(String),
    #[error("registry pin `{uri}` received no single registry reply")]
    NoReply { uri: String },
    #[error(
        "registry pin `{uri}` is not published, is deprecated, or is not committed in the eval registry"
    )]
    NotPublished { uri: String },
    #[error("registry pin `{uri}` payload is not a closed canonical value: {message}")]
    Decode { uri: String, message: String },
    #[error("registry pin `{uri}` payload is not a registry module: {message}")]
    NotAModule { uri: String, message: String },
    #[error("registry pin `{uri}` import `{import}` {reason}")]
    Import {
        uri: String,
        import: String,
        reason: &'static str,
    },
    #[error("registry pins contain an import cycle or depend on one: {}", .uris.join(", "))]
    ImportCycle { uris: Vec<String> },
    #[error("registry pin `{uri}` does not elaborate: {message}")]
    Elaboration { uri: String, message: String },
    #[error("registry pin `{uri}` cannot install by URI: {message}")]
    NotInstallable { uri: String, message: String },
    #[error("registry pins are already filled")]
    AlreadyFilled,
}

pub(crate) fn reply_urn(index: usize) -> String { format!("{REPLY_URN_PREFIX}{index}") }

pub(crate) fn fill_program(uris: &[String]) -> String {
    let capacity = uris.iter().fold(256, |total, uri| total + uri.len() + 160);
    let mut program = String::with_capacity(capacity);
    program.push_str("new getRegistry(`rho:registry:1.0.0`), registryReply, notify");
    for index in 0..uris.len() {
        write!(program, ",\n    reply{index}(`{}`)", reply_urn(index))
            .expect("a registry pin program writes into a String");
    }
    program.push_str(
        " in {\n  getRegistry!(*registryReply, *notify) |\n  for (@registry <- registryReply) {\n",
    );
    for (index, uri) in uris.iter().enumerate() {
        if index > 0 {
            program.push_str(" |\n");
        }
        write!(
            program,
            "    @registry!(\"lookupVersion\", \"{uri}\", Nil, *reply{index})"
        )
        .expect("a registry pin program writes into a String");
    }
    program.push_str("\n  }\n}\n");
    program
}

async fn read_payloads(
    runtime: &mut RhoRuntimeImpl,
    uris: &[String],
) -> Result<Vec<Par>, RegistryPinError> {
    let mut replies = Vec::with_capacity(uris.len());
    let mut environment = HashMap::with_capacity(uris.len());
    for index in 0..uris.len() {
        let reply = GPrivateBuilder::new_par();
        environment.insert(reply_urn(index), reply.clone());
        replies.push(reply);
    }
    let compiled =
        CompiledRholangSource::new(fill_program(uris), environment, FILL_SOURCE_NAME.to_owned())
            .map_err(|error| RegistryPinError::Compile(error.to_string()))?;
    let checkpoint = runtime.create_soft_checkpoint().await;
    let outcome = evaluate_and_read(runtime, compiled.term, uris, &replies).await;
    runtime.revert_to_soft_checkpoint(checkpoint).await;
    outcome
}

async fn evaluate_and_read(
    runtime: &mut RhoRuntimeImpl,
    term: Par,
    uris: &[String],
    replies: &[Par],
) -> Result<Vec<Par>, RegistryPinError> {
    let result = runtime
        .evaluate_prepared(
            PreparedProgram::from_normalized(term),
            Cost::unsafe_max(),
            Blake2b512Random::create_from_length(128),
        )
        .await
        .map_err(|error| RegistryPinError::Evaluation(error.to_string()))?;
    if !result.errors.is_empty() {
        return Err(RegistryPinError::EvaluationErrors(
            result.errors.iter().join("; "),
        ));
    }
    let mut payloads = Vec::with_capacity(uris.len());
    for (uri, reply) in uris.iter().zip(replies) {
        let data = runtime.get_data(reply).await.map_err(|error| {
            RegistryPinError::Evaluation(format!("registry pin reply for `{uri}`: {error}"))
        })?;
        match data.as_slice() {
            [datum] => match datum.a.pars.as_slice() {
                [payload] => payloads.push(payload.clone()),
                _ => return Err(RegistryPinError::NoReply { uri: uri.clone() }),
            },
            _ => return Err(RegistryPinError::NoReply { uri: uri.clone() }),
        }
    }
    Ok(payloads)
}

pub(crate) fn pin_values(
    uris: &[String],
    values: Vec<RhoValue>,
    service: &LanguageInstallService,
) -> Result<BTreeMap<String, PinnedModule>, RegistryPinError> {
    let configured: BTreeSet<&str> = uris.iter().map(String::as_str).collect();
    let mut values = values.into_iter();
    let mut pending = BTreeMap::new();
    for uri in uris {
        let value = match values.next() {
            Some(value) => value,
            None => return Err(RegistryPinError::NoReply { uri: uri.clone() }),
        };
        let payload = classify(uri, value)?;
        let dependencies = dependency_uris(uri, &payload, &configured)?;
        pending.insert(uri.clone(), (payload, dependencies));
    }
    let host = service
        .builtin_host_profile_binding()
        .ok()
        .and_then(|(_, snapshot)| snapshot.raw_signature().ok());
    let mut pinned: BTreeMap<String, PinnedModule> = BTreeMap::new();
    while !pending.is_empty() {
        let mut ready = Vec::with_capacity(pending.len());
        ready.extend(
            pending
                .iter()
                .filter(|(_, (_, dependencies))| {
                    dependencies
                        .iter()
                        .all(|dependency| pinned.contains_key(dependency))
                })
                .map(|(uri, _)| uri.clone()),
        );
        if ready.is_empty() {
            return Err(RegistryPinError::ImportCycle {
                uris: pending.into_keys().collect(),
            });
        }
        for uri in ready {
            let (payload, _) = pending.remove(&uri).expect("a ready pin is pending");
            let record = match payload {
                PinPayload::Record(record) => record,
                PinPayload::Module(module) => {
                    let entry = ModuleRef::Registry(uri.clone());
                    let resolver = RegistryResolver::new(PinReader {
                        pinned: &pinned,
                        entry: None,
                    });
                    let elaborated = match host.as_ref() {
                        Some(host) => mettail_elab::elaborate_module_ast_at_with_host(
                            &entry, module, &resolver, host,
                        ),
                        None => mettail_elab::elaborate_module_ast_at(&entry, module, &resolver),
                    }
                    .map_err(|error| RegistryPinError::Elaboration {
                        uri: uri.clone(),
                        message: error.to_string(),
                    })?;
                    let canonical = CanonicalModuleValue::from_rho_value(
                        &elaborated.canonical_value,
                    )
                    .map_err(|error| RegistryPinError::Elaboration {
                        uri: uri.clone(),
                        message: error.to_string(),
                    })?;
                    RegistryModuleRecord::new(String::new(), canonical, RhoValue::Nil)
                }
            };
            let entry = admit(&uri, record, &pinned)?;
            pinned.insert(uri, entry);
        }
    }
    Ok(pinned)
}

enum PinPayload {
    Record(RegistryModuleRecord),
    Module(ModuleFile),
}

fn check_pin_uri(uri: &str) -> Result<(), RegistryPinError> {
    let invalid = |reason: &'static str| RegistryPinError::InvalidPinUri {
        uri: uri.to_owned(),
        reason,
    };
    if !uri
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b':' | b'.' | b'_' | b'-'))
    {
        return Err(invalid("contains a character outside [A-Za-z0-9:._-]"));
    }
    let ParsedUrn {
        namespace,
        service_version,
        pub_key,
        project_version,
        ..
    } = parse_urn(uri).ok_or_else(|| invalid("is not a versioned registry URN"))?;
    if namespace != "lib" {
        return Err(invalid("is not in the lib namespace"));
    }
    if service_version != REGISTRY_SERVICE_VERSION {
        return Err(invalid("does not name registry service version 1.0.0"));
    }
    match pub_key.as_deref() {
        Some(key)
            if key.len().is_multiple_of(2)
                && key
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')) => {}
        _ => {
            return Err(invalid(
                "does not have a lowercase hexadecimal public key of even length",
            ))
        }
    }
    match project_version
        .as_deref()
        .map(|version| (version, parse_pattern(version)))
    {
        Some((version, Ok(Pattern::Exact(exact)))) if exact.to_string() == version => Ok(()),
        _ => Err(invalid("does not name one exact canonical project version")),
    }
}

fn classify(uri: &str, value: RhoValue) -> Result<PinPayload, RegistryPinError> {
    let not_a_module = |message: String| RegistryPinError::NotAModule {
        uri: uri.to_owned(),
        message,
    };
    match value {
        RhoValue::Nil => Err(RegistryPinError::NotPublished {
            uri: uri.to_owned(),
        }),
        record @ RhoValue::Map(_) if has_registry_module_schema(&record) => {
            RegistryModuleRecord::from_rho_value(&record)
                .map(PinPayload::Record)
                .map_err(|error| not_a_module(error.to_string()))
        }
        declaration @ RhoValue::List(_) => match decode_ddl_value(declaration) {
            Ok(ParsedDdl::Module(module)) => Ok(PinPayload::Module(module)),
            Ok(ParsedDdl::Theory(_)) => Err(not_a_module(
                "the DDL value is a standalone Theory, not a Module".to_owned(),
            )),
            Err(error) => Err(not_a_module(error.to_string())),
        },
        _ => Err(not_a_module(format!(
            "expected a `{REGISTRY_MODULE_SCHEMA_V1}` record or a DDL Module value"
        ))),
    }
}

fn has_registry_module_schema(value: &RhoValue) -> bool {
    match value {
        RhoValue::Map(fields) => matches!(
            fields.get("schema"),
            Some(RhoValue::String(schema)) if schema == REGISTRY_MODULE_SCHEMA_V1
        ),
        _ => false,
    }
}

fn dependency_uris(
    uri: &str,
    payload: &PinPayload,
    configured: &BTreeSet<&str>,
) -> Result<BTreeSet<String>, RegistryPinError> {
    let mut dependencies = BTreeSet::new();
    match payload {
        PinPayload::Record(record) => {
            for dependency in &record.dependencies {
                add_dependency(
                    uri,
                    &dependency.reference.external_form(),
                    Some(&dependency.reference),
                    configured,
                    &mut dependencies,
                )?;
            }
        }
        PinPayload::Module(module) => {
            for import in &module.imports {
                let reference = ModuleRef::parse(import.url()).ok();
                add_dependency(
                    uri,
                    import.url(),
                    reference.as_ref(),
                    configured,
                    &mut dependencies,
                )?;
            }
        }
    }
    Ok(dependencies)
}

fn add_dependency(
    uri: &str,
    import: &str,
    reference: Option<&ModuleRef>,
    configured: &BTreeSet<&str>,
    dependencies: &mut BTreeSet<String>,
) -> Result<(), RegistryPinError> {
    let refused = |reason: &'static str| RegistryPinError::Import {
        uri: uri.to_owned(),
        import: import.to_owned(),
        reason,
    };
    match reference {
        Some(ModuleRef::Registry(dependency)) if configured.contains(dependency.as_str()) => {
            dependencies.insert(dependency.clone());
            Ok(())
        }
        Some(ModuleRef::Registry(_)) => Err(refused("is not configured in F1R3LANG_REGISTRY_PINS")),
        Some(ModuleRef::File(_)) | None => Err(refused("is not a Registry reference")),
    }
}

fn admit(
    uri: &str,
    record: RegistryModuleRecord,
    pinned: &BTreeMap<String, PinnedModule>,
) -> Result<PinnedModule, RegistryPinError> {
    let not_installable = |message: String| RegistryPinError::NotInstallable {
        uri: uri.to_owned(),
        message,
    };
    record
        .export_records()
        .map_err(|error| not_installable(error.to_string()))?;
    let signed_payload = record
        .signed_payload()
        .map_err(|error| not_installable(error.to_string()))?;
    let content_commitment = record
        .content_commitment()
        .map_err(|error| not_installable(error.to_string()))?;
    let candidate = PinnedModule {
        record,
        signed_payload,
        content_commitment,
    };
    {
        let resolver = RegistryResolver::new(PinReader {
            pinned,
            entry: Some((uri, &candidate)),
        });
        Program::check_registry_closure(&ModuleRef::Registry(uri.to_owned()), &resolver)
            .map_err(|error| not_installable(error.to_string()))?;
    }
    Ok(candidate)
}

fn check_pin(
    uri: &str,
    pin: Option<&PinnedModule>,
    signed_payload: &[u8],
    signatures: &RhoValue,
) -> Result<(), String> {
    match pin {
        Some(pin)
            if pin.signed_payload == signed_payload && &pin.record.signatures == signatures =>
        {
            Ok(())
        }
        Some(_) => Err(format!(
            "registry payload for `{uri}` differs from its startup pin"
        )),
        None => Err(format!("`{uri}` is not a startup-pinned registry module")),
    }
}

fn module_name(record: &RegistryModuleRecord) -> &str {
    match &record.module {
        RhoValue::Map(fields) => match fields.get("name") {
            Some(RhoValue::String(name)) => name.as_str(),
            _ => "",
        },
        _ => "",
    }
}

struct PinReader<'a> {
    pinned: &'a BTreeMap<String, PinnedModule>,
    entry: Option<(&'a str, &'a PinnedModule)>,
}

impl PinReader<'_> {
    fn pin(&self, uri: &str) -> Option<&PinnedModule> {
        match self.entry {
            Some((entry_uri, entry)) if entry_uri == uri => Some(entry),
            _ => self.pinned.get(uri),
        }
    }
}

impl VersionedRegistryReader for PinReader<'_> {
    fn lookup_module(&self, uri: &str) -> Result<Option<RegistryModuleRecord>, String> {
        Ok(self.pin(uri).map(|pin| pin.record.clone()))
    }

    fn verify_module_trust(
        &self,
        uri: &str,
        signed_payload: &[u8],
        signatures: &RhoValue,
    ) -> Result<(), String> {
        check_pin(uri, self.pin(uri), signed_payload, signatures)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use mettail_elab::module::CanonicalModuleDependency;
    use mettail_rholang_runtime::guard_discharge::LoweringOptions;
    use mettail_rholang_runtime::language_install::EmptyRegistrySnapshot;
    use mettail_rholang_runtime::rholang_ast::{RholangPreparationPolicy, RholangProgramFrontend};
    use mettail_rholang_runtime::EmptyFltResolver;
    use rholang::rust::interpreter::frontend::ProgramFrontend;

    use super::*;
    use crate::rust::runtime::f1r3lang::inline_language_install_policy;

    const BASE: &str = "rho:lib:1.0.0:00:pin-base:1.0.0";
    const PAIR: &str = "rho:lib:1.0.0:00:pin-pair:1.0.0";
    const LATE: &str = "rho:lib:1.0.0:00:pin-late:1.0.0";
    const CYCLE_A: &str = "rho:lib:1.0.0:00:cycle-a:1.0.0";
    const CYCLE_B: &str = "rho:lib:1.0.0:00:cycle-b:1.0.0";
    const SELF_IMPORT: &str = "rho:lib:1.0.0:00:self-import:1.0.0";
    const IMPORTER: &str = "rho:lib:1.0.0:00:importer:1.0.0";
    const UNCONFIGURED: &str = "rho:lib:1.0.0:00:unconfigured:1.0.0";
    const PROJECTION: &str = "rho:lib:1.0.0:00:projection-probe:1.0.0";
    const PROJECTION_PAIR: &str = "rho:lib:1.0.0:00:projection-pair:1.0.0";

    const BASE_SOURCE: &str = r#"Module PinBase {
        Theory Base() { Types { BaseExpr; } Terms { BaseLiteral . |- "base" : BaseExpr; } }
        theory Base()
    }"#;

    const PAIR_SOURCE: &str = r#"import "rho:lib:1.0.0:00:pin-base:1.0.0" as base
    Module PinPair {
        Theory Pair() { Types { PairExpr; } Terms { PairLiteral . |- "pair" : PairExpr; } }
        theory Pair()
        theory base.Base()
    }"#;

    const THEORY_SOURCE: &str = r#"Theory Standalone() {
        Types { StandaloneExpr; }
        Terms { StandaloneLiteral . |- "standalone" : StandaloneExpr; }
    }"#;

    const PROJECTION_SOURCE: &str = r#"Module ProjectionProbe {
        Theory FlagTheory() {
            Types { noadmit Flag; noadmit Holder; }
            Terms {
                On . |- "on" : Flag;
                Off . |- "off" : Flag;
                Box . flag: Flag |- "box" "(" flag ")" : Holder;
                Check . flag: Flag |- "check" "(" flag ")" : Flag;
            }
            Rewrites {
                CheckOn : (Check (On)) ~> (On);
                CheckOff : (Check (Off)) ~> (Off);
                projection Identity : Flag <~> host::Bool {
                    OnIdentity : (On) <~> true;
                    OffIdentity : (Off) <~> false;
                }
            }
        }
        theory FlagTheory()
    }"#;

    const PROJECTION_PAIR_SOURCE: &str = r#"import "rho:lib:1.0.0:00:pin-base:1.0.0" as base
    Module ProjectionPair {
        Theory FlagTheory() {
            Types { noadmit Flag; noadmit Holder; }
            Terms {
                On . |- "on" : Flag;
                Off . |- "off" : Flag;
                Box . flag: Flag |- "box" "(" flag ")" : Holder;
                Check . flag: Flag |- "check" "(" flag ")" : Flag;
            }
            Rewrites {
                CheckOn : (Check (On)) ~> (On);
                CheckOff : (Check (Off)) ~> (Off);
                projection Identity : Flag <~> host::Bool {
                    OnIdentity : (On) <~> true;
                    OffIdentity : (Off) <~> false;
                }
            }
        }
        theory FlagTheory()
        theory base.Base()
    }"#;

    fn install_service() -> LanguageInstallService {
        LanguageInstallService::new(
            Arc::new(EmptyRegistrySnapshot),
            inline_language_install_policy(),
        )
    }

    fn ddl_value(source: &str) -> RhoValue {
        let frontend = RholangProgramFrontend::new(
            RholangPreparationPolicy {
                max_source_bytes: 1_000_000,
                max_import_entries: 16,
                max_import_nodes: 4096,
                max_import_payload_bytes: 65_536,
                lowering: LoweringOptions::NO_DISCHARGE,
            },
            Arc::new(EmptyFltResolver),
        );
        let prepared = frontend
            .prepare(source, HashMap::new())
            .expect("the F1R3Lang frontend prepares the DDL literal");
        par_to_canonical_value(prepared.as_par(), CanonicalValueLimits::default())
            .expect("the DDL literal is a closed canonical value")
    }

    fn importing_module(import: &str, name: &str) -> RhoValue {
        ddl_value(&format!(
            r#"import "{import}" as dependency
            Module {name} {{
                Theory {name}Theory() {{
                    Types {{ {name}Expr; }}
                    Terms {{ {name}Literal . |- "{name}" : {name}Expr; }}
                }}
                theory {name}Theory()
            }}"#
        ))
    }

    fn pin_list(uris: &[&str]) -> Vec<String> {
        let mut list = Vec::with_capacity(uris.len());
        list.extend(uris.iter().map(|uri| (*uri).to_owned()));
        list
    }

    fn base_and_pair(service: &LanguageInstallService) -> BTreeMap<String, PinnedModule> {
        pin_values(
            &pin_list(&[BASE, PAIR]),
            vec![ddl_value(BASE_SOURCE), ddl_value(PAIR_SOURCE)],
            service,
        )
        .expect("BASE and PAIR pin")
    }

    fn export_schema<'a>(pin: &'a PinnedModule, export: &str) -> Option<&'a str> {
        match pin.record.exports.get(export) {
            Some(RhoValue::Map(fields)) => match fields.get("mettail") {
                Some(RhoValue::String(schema)) => Some(schema.as_str()),
                _ => None,
            },
            _ => None,
        }
    }

    #[test]
    fn absent_or_blank_pin_setting_has_no_pins() {
        for setting in [None, Some(""), Some(" \t ")] {
            assert_eq!(
                RegistryPins::from_setting(setting),
                Ok(RegistryPins::default()),
                "{setting:?}"
            );
        }
    }

    #[test]
    fn pin_setting_keeps_trimmed_exact_uris_in_order() {
        let pins = RegistryPins::from_setting(Some(&format!(" {PAIR} , {BASE} ")))
            .expect("two valid pins");
        assert_eq!(pins.uris(), [PAIR, BASE]);
    }

    #[test]
    fn valid_pin_uris_are_accepted() {
        for uri in [
            "rho:lib:1.0.0:00:p:1.0.0",
            "rho:lib:1.0.0:0a1b:p-q_r.s:10.20.30",
            "rho:lib:1.0.0:00:p:1.0.0-rc1",
        ] {
            assert_eq!(check_pin_uri(uri), Ok(()), "{uri}");
            assert_eq!(
                RegistryPins::from_uris([uri]).map(|pins| pins.uris().to_vec()),
                Ok(vec![uri.to_owned()])
            );
        }
    }

    #[test]
    fn invalid_pin_uris_refuse_with_the_offending_uri() {
        for uri in [
            "rho:lib:1.0.0:00:p:1.*",
            "rho:lib:1.0.0:00:p:*",
            "rho:lib:1.0.0:00:p:1.0",
            "rho:lib:1.0.0:00:p:01.0.0",
            "rho:lib:1.0.0:00:p:1.0.0-rc.1",
            "rho:serve:1.0.0:00:p:1.0.0",
            "rho:registry:1.0.0",
            "rho:lib:2.0.0:00:p:1.0.0",
            "rho:lib:1.0.0:0A:p:1.0.0",
            "rho:lib:1.0.0:0:p:1.0.0",
            "rho:lib:1.0.0:zz:p:1.0.0",
            "rho:lib:1.0.0:00:p\"x:1.0.0",
            "rho:lib:1.0.0:00:p:1.0.0:x",
            "lib:1.0.0:00:p:1.0.0",
            "rho:lib:1.0.0:00::1.0.0",
        ] {
            match RegistryPins::from_uris([uri]) {
                Err(RegistryPinError::InvalidPinUri { uri: refused, .. }) => {
                    assert_eq!(refused, uri)
                }
                other => panic!("`{uri}` must refuse as an invalid pin, got {other:?}"),
            }
        }
    }

    #[test]
    fn empty_duplicate_and_excess_pin_entries_refuse() {
        assert_eq!(
            RegistryPins::from_setting(Some(&format!("{BASE},,{PAIR}"))),
            Err(RegistryPinError::EmptyPinEntry { index: 1 })
        );
        assert_eq!(
            RegistryPins::from_setting(Some(&format!("{BASE},{BASE}"))),
            Err(RegistryPinError::DuplicatePin {
                uri: BASE.to_owned()
            })
        );
        let mut excess = Vec::with_capacity(MAX_REGISTRY_PINS + 1);
        excess.extend(
            (0..=MAX_REGISTRY_PINS).map(|index| format!("rho:lib:1.0.0:00:p{index}:1.0.0")),
        );
        assert_eq!(
            RegistryPins::from_uris(&excess),
            Err(RegistryPinError::TooManyPins {
                count: MAX_REGISTRY_PINS + 1,
                limit: MAX_REGISTRY_PINS,
            })
        );
        assert_eq!(
            RegistryPins::from_uris(&excess[..MAX_REGISTRY_PINS]).map(|pins| pins.uris().len()),
            Ok(MAX_REGISTRY_PINS)
        );
    }

    #[test]
    fn unfilled_registry_refuses_every_snapshot_query() {
        let registry =
            PinnedVersionedRegistry::new(RegistryPins::from_uris([BASE]).expect("one pin"));
        assert!(!registry.is_filled());
        assert_eq!(registry.pins().uris(), [BASE]);
        match registry.lookup_module(BASE) {
            Err(message) => assert!(message.contains("not filled"), "{message}"),
            Ok(found) => panic!("an unfilled registry must refuse lookups, got {found:?}"),
        }
        match registry.lookup_language("Base") {
            Err(message) => assert!(message.contains("not filled"), "{message}"),
            Ok(_) => panic!("an unfilled registry must refuse language lookups"),
        }
        match registry.verify_module_trust(BASE, b"payload", &RhoValue::Nil) {
            Err(message) => assert!(message.contains("not filled"), "{message}"),
            Ok(()) => panic!("an unfilled registry must refuse trust"),
        }
    }

    #[test]
    fn fill_program_compiles_and_binds_one_reply_per_uri() {
        for count in [1usize, 3] {
            let mut uris = Vec::with_capacity(count);
            uris.extend((0..count).map(|index| format!("rho:lib:1.0.0:00:fill-{index}:1.0.0")));
            let program = fill_program(&uris);
            let mut environment = HashMap::with_capacity(count);
            for index in 0..count {
                environment.insert(reply_urn(index), GPrivateBuilder::new_par());
            }
            if let Err(error) = CompiledRholangSource::new(
                program.clone(),
                environment,
                FILL_SOURCE_NAME.to_owned(),
            ) {
                panic!("the registry pin program must compile: {error}\n{program}");
            }
            for (index, uri) in uris.iter().enumerate() {
                assert_eq!(program.matches(uri.as_str()).count(), 1, "{program}");
                assert_eq!(
                    program.matches(reply_urn(index).as_str()).count(),
                    1,
                    "{program}"
                );
            }
        }
    }

    #[test]
    fn pin_values_orders_imports_independently_of_configuration_order() {
        let service = install_service();
        let forward = base_and_pair(&service);
        let reversed = pin_values(
            &pin_list(&[PAIR, BASE]),
            vec![ddl_value(PAIR_SOURCE), ddl_value(BASE_SOURCE)],
            &service,
        )
        .expect("PAIR and BASE pin in reverse configuration order");
        assert_eq!(forward, reversed);
        let base = &forward[BASE];
        let pair = &forward[PAIR];
        assert_eq!(pair.record.dependencies, vec![CanonicalModuleDependency {
            reference: ModuleRef::Registry(BASE.to_owned()),
            commitment: base.content_commitment,
        }]);
        assert_eq!(pair.record.source, "");
        assert_eq!(pair.record.signatures, RhoValue::Nil);
        assert_eq!(module_name(&base.record), "PinBase");
        assert_eq!(module_name(&pair.record), "PinPair");
    }

    #[test]
    fn pin_values_accepts_published_record_maps() {
        let service = install_service();
        let pinned = pin_values(&pin_list(&[BASE]), vec![ddl_value(BASE_SOURCE)], &service)
            .expect("BASE pins from its DDL value");
        let record = pinned[BASE]
            .record
            .to_rho_value()
            .expect("an elaborated record encodes");
        let again = pin_values(&pin_list(&[BASE]), vec![record], &service)
            .expect("BASE pins from its published record map");
        assert_eq!(again[BASE], pinned[BASE]);
    }

    #[test]
    fn pin_values_refuses_cycles_and_self_imports() {
        let service = install_service();
        assert_eq!(
            pin_values(
                &pin_list(&[CYCLE_A, CYCLE_B]),
                vec![
                    importing_module(CYCLE_B, "CycleA"),
                    importing_module(CYCLE_A, "CycleB"),
                ],
                &service,
            ),
            Err(RegistryPinError::ImportCycle {
                uris: pin_list(&[CYCLE_A, CYCLE_B]),
            })
        );
        assert_eq!(
            pin_values(
                &pin_list(&[SELF_IMPORT]),
                vec![importing_module(SELF_IMPORT, "SelfImport")],
                &service,
            ),
            Err(RegistryPinError::ImportCycle {
                uris: pin_list(&[SELF_IMPORT]),
            })
        );
    }

    #[test]
    fn pin_values_refuses_unconfigured_file_and_relative_imports() {
        let service = install_service();
        match pin_values(
            &pin_list(&[IMPORTER]),
            vec![importing_module(UNCONFIGURED, "Importer")],
            &service,
        ) {
            Err(RegistryPinError::Import {
                uri,
                import,
                reason,
            }) => {
                assert_eq!(uri, IMPORTER);
                assert_eq!(import, UNCONFIGURED);
                assert_eq!(reason, "is not configured in F1R3LANG_REGISTRY_PINS");
            }
            other => panic!("an unconfigured import must refuse, got {other:?}"),
        }
        for file_import in ["file:base.module", "base"] {
            match pin_values(
                &pin_list(&[IMPORTER]),
                vec![importing_module(file_import, "Importer")],
                &service,
            ) {
                Err(RegistryPinError::Import {
                    uri,
                    import,
                    reason,
                }) => {
                    assert_eq!(uri, IMPORTER);
                    assert_eq!(import, file_import);
                    assert_eq!(reason, "is not a Registry reference");
                }
                other => panic!("`{file_import}` must refuse as an import, got {other:?}"),
            }
        }
    }

    #[test]
    fn pin_values_classifies_non_module_payloads() {
        let service = install_service();
        let single = |value: RhoValue| pin_values(&pin_list(&[BASE]), vec![value], &service);
        assert_eq!(
            single(RhoValue::Nil),
            Err(RegistryPinError::NotPublished {
                uri: BASE.to_owned()
            })
        );
        let pinned = pin_values(&pin_list(&[BASE]), vec![ddl_value(BASE_SOURCE)], &service)
            .expect("BASE pins from its DDL value");
        let bare_module = pinned[BASE].record.module.clone();
        let mut record_without_exports = pinned[BASE]
            .record
            .to_rho_value()
            .expect("an elaborated record encodes");
        match &mut record_without_exports {
            RhoValue::Map(fields) => {
                fields
                    .remove("exports")
                    .expect("an encoded record has exports");
            }
            other => panic!("an encoded record is a map, got {other:?}"),
        }
        for value in [
            RhoValue::String("not a module".to_owned()),
            ddl_value(THEORY_SOURCE),
            bare_module,
            record_without_exports,
        ] {
            match single(value) {
                Err(RegistryPinError::NotAModule { uri, .. }) => assert_eq!(uri, BASE),
                other => panic!("a non-module payload must refuse, got {other:?}"),
            }
        }
    }

    #[test]
    fn pin_values_admits_language4_exports_for_install_by_uri() {
        let service = install_service();
        let single = pin_values(
            &pin_list(&[PROJECTION]),
            vec![ddl_value(PROJECTION_SOURCE)],
            &service,
        )
        .expect("a module with a projection export pins");
        assert_eq!(
            export_schema(&single[PROJECTION], "FlagTheory"),
            Some("language/4")
        );
        let paired = pin_values(
            &pin_list(&[PROJECTION_PAIR, BASE]),
            vec![ddl_value(PROJECTION_PAIR_SOURCE), ddl_value(BASE_SOURCE)],
            &service,
        )
        .expect("a projected module that imports BASE pins");
        let base = &paired[BASE];
        let projected = &paired[PROJECTION_PAIR];
        assert_eq!(projected.record.dependencies, vec![
            CanonicalModuleDependency {
                reference: ModuleRef::Registry(BASE.to_owned()),
                commitment: base.content_commitment,
            }
        ]);
        assert_eq!(module_name(&projected.record), "ProjectionPair");
        assert_eq!(projected.record.exports.keys().collect::<Vec<_>>(), [
            "Base",
            "FlagTheory"
        ]);
        assert_eq!(export_schema(projected, "FlagTheory"), Some("language/4"));
        let record = projected
            .record
            .to_rho_value()
            .expect("the projected record encodes");
        let again = pin_values(
            &pin_list(&[BASE, PROJECTION_PAIR]),
            vec![ddl_value(BASE_SOURCE), record],
            &service,
        )
        .expect("the published projected record map pins");
        assert_eq!(again[PROJECTION_PAIR], *projected);
    }

    #[test]
    fn pin_values_keeps_refusal_controls_for_language4_modules() {
        let service = install_service();
        let pinned = pin_values(
            &pin_list(&[BASE, PROJECTION_PAIR]),
            vec![ddl_value(BASE_SOURCE), ddl_value(PROJECTION_PAIR_SOURCE)],
            &service,
        )
        .expect("BASE and the projected module pin");
        let mut canonical =
            CanonicalModuleValue::from_rho_value(&pinned[PROJECTION_PAIR].record.module)
                .expect("the projected module carries a canonical module");
        match canonical.dependencies.as_mut_slice() {
            [dependency] => dependency.commitment = [0; 32],
            other => panic!("the projected module depends on BASE only, got {other:?}"),
        }
        let stale = RegistryModuleRecord::new(String::new(), canonical, RhoValue::Nil)
            .to_rho_value()
            .expect("the stale record encodes");
        match pin_values(
            &pin_list(&[BASE, PROJECTION_PAIR]),
            vec![ddl_value(BASE_SOURCE), stale],
            &service,
        ) {
            Err(RegistryPinError::NotInstallable { uri, message }) => {
                assert_eq!(uri, PROJECTION_PAIR);
                assert!(message.contains("content commitment mismatch"), "{message}");
            }
            other => panic!("a stale dependency commitment must refuse, got {other:?}"),
        }
        let registry = PinnedVersionedRegistry::new(
            RegistryPins::from_uris([BASE, PROJECTION_PAIR]).expect("two valid pins"),
        );
        registry
            .set(pinned.clone())
            .expect("the first set fills the registry");
        let base = &pinned[BASE];
        let projected = &pinned[PROJECTION_PAIR];
        assert_eq!(
            registry.verify_module_trust(
                PROJECTION_PAIR,
                &projected.signed_payload,
                &projected.record.signatures
            ),
            Ok(())
        );
        let differs = registry
            .verify_module_trust(
                PROJECTION_PAIR,
                &base.signed_payload,
                &base.record.signatures,
            )
            .expect_err("BASE's payload is not the pin of the projected module");
        assert!(
            differs.contains("differs from its startup pin"),
            "{differs}"
        );
    }

    #[test]
    fn pin_values_refuses_stale_dependency_commitments() {
        let service = install_service();
        let pinned = base_and_pair(&service);
        let mut canonical = CanonicalModuleValue::from_rho_value(&pinned[PAIR].record.module)
            .expect("PAIR carries a canonical module");
        match canonical.dependencies.as_mut_slice() {
            [dependency] => dependency.commitment = [0; 32],
            other => panic!("PAIR depends on BASE only, got {other:?}"),
        }
        let stale = RegistryModuleRecord::new(String::new(), canonical, RhoValue::Nil)
            .to_rho_value()
            .expect("the stale record encodes");
        match pin_values(
            &pin_list(&[BASE, PAIR]),
            vec![ddl_value(BASE_SOURCE), stale],
            &service,
        ) {
            Err(RegistryPinError::NotInstallable { uri, .. }) => assert_eq!(uri, PAIR),
            other => panic!("a stale dependency commitment must refuse, got {other:?}"),
        }
    }

    #[test]
    fn filled_registry_answers_exact_uris_and_pinned_payloads_only() {
        let service = install_service();
        let pinned = base_and_pair(&service);
        let registry = PinnedVersionedRegistry::new(
            RegistryPins::from_uris([BASE, PAIR]).expect("two valid pins"),
        );
        registry
            .set(pinned.clone())
            .expect("the first set fills the registry");
        assert!(registry.is_filled());
        let base = &pinned[BASE];
        let pair = &pinned[PAIR];
        assert_eq!(registry.lookup_module(BASE), Ok(Some(base.record.clone())));
        assert_eq!(registry.lookup_module(&format!("{BASE} ")), Ok(None));
        assert_eq!(registry.lookup_module(&BASE.to_uppercase()), Ok(None));
        assert_eq!(
            registry.verify_module_trust(BASE, &base.signed_payload, &base.record.signatures),
            Ok(())
        );
        let differs = registry
            .verify_module_trust(BASE, &pair.signed_payload, &pair.record.signatures)
            .expect_err("PAIR's payload is not BASE's pin");
        assert!(
            differs.contains("differs from its startup pin"),
            "{differs}"
        );
        assert!(registry
            .verify_module_trust(
                BASE,
                &base.signed_payload,
                &RhoValue::String("forged".to_owned())
            )
            .is_err());
        let unpinned = registry
            .verify_module_trust(LATE, &base.signed_payload, &RhoValue::Nil)
            .expect_err("LATE is not pinned");
        assert!(unpinned.contains("is not a startup-pinned"), "{unpinned}");
        assert!(matches!(registry.lookup_language("Base"), Ok(None)));
        assert_eq!(registry.set(pinned), Err(RegistryPinError::AlreadyFilled));
    }
}
