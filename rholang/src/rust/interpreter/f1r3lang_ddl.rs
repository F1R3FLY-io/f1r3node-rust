//! f1r3lang DDL: `Module` / `Theory` declarations.
//!
//! This is the node's one entry point to the DDL parser and elaborator, which
//! live in `mettail-elab` (mettail-rust). It parses and elaborates text, installs
//! one closed Theory under a name (the `rho:f1r3lang:theory:install` system
//! process calls it), and builds parser images from stored values. Nothing here
//! charges. The stored record is read through `f1r3lang_theory_store`.

pub use mettail_elab::ast::{ModuleFile, TheoryDecl};
pub use mettail_elab::diag::{Diag, DiagKind};
pub use mettail_elab::resolve::{MemResolver, ModuleRef};
pub use mettail_elab::Presentation;

/// Parse the text of one module file (`Module M { ... }`).
#[allow(clippy::result_large_err)]
pub fn parse_module(source: &str) -> Result<ModuleFile, Diag> {
    mettail_elab::parse::parse_module(source)
}

/// Parse one standalone `Theory T(...) { ... }` declaration.
#[allow(clippy::result_large_err)]
pub fn parse_theory(source: &str) -> Result<TheoryDecl, Diag> {
    mettail_elab::parse::parse_theory(source)
}

/// Elaborate the module named `entry` to a presentation: its types, terms,
/// equations and rewrites. `sources` maps module references to module text and
/// must hold `entry` and every module it imports.
pub fn elaborate_module(entry: &str, sources: &[(&str, &str)]) -> Result<Presentation, String> {
    let resolver = sources
        .iter()
        .fold(MemResolver::new(), |resolver, (reference, text)| {
            resolver.with(reference, text)
        });
    let reference = ModuleRef::parse(entry).map_err(|error| format!("{error:?}"))?;
    mettail_elab::elaborate(&reference, &resolver).map_err(|diag| diag.to_string())
}

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mettail_elab::canonical::{value_to_core, value_to_presentation, RhoValue};
pub use mettail_elab::ElaboratedLanguage;
use mettail_grammar_core::{
    CategoryId, DefaultRuntimeHost, DynamicValue, GrammarCoreV1, InstalledLanguageGrant,
    InstalledLanguageTable, InstalledParseError, LanguageRight, LanguageRights, RuntimeError,
    RuntimePolicy, RuntimeSourceViewEvent, RuntimeSourceViewValue, ScalarKind, WeightedParse,
};
pub use mettail_grammar_core::{RuntimeTemplateHole, RuntimeTemplatePiece};
use mettail_prattail::runtime_backend::{
    compile_parser_image, RUNTIME_COMPILER_ABI, RUNTIME_UNICODE_ABI,
};
use mettail_prattail::wpda_owned::backend::SharedWpdaRuntimeFactory;
use mettail_rholang_codegen::{
    dynamic_syntax_to_ground_term_with_binders, dynamic_syntax_to_ground_term_with_slots,
    reflect_flt_pattern, reflect_ground_term_par, BinderScope, BinderTable, ReflectedCodecBudget,
};
pub use mettail_rholang_codegen::{FltHole, FltPatternReflection, GroundTerm};
use models::rhoapi::Par;

use super::accounting::_cost;
use super::accounting::costs::parsing_cost;
use super::accounting::rev_stack::{CellStore, HotStoreCells};
use super::errors::InterpreterError;
use super::f1r3lang_theory_store::{
    lookup_theory, theory_claim_channel, theory_claim_continuation, theory_claim_pattern,
    theory_claim_token, theory_name_channel, theory_name_datum, theory_value_channel,
    theory_value_datum, valid_theory_name, StoredTheory, TheoryInstallState, TheoryStoreError,
};
use super::rho_runtime::RhoISpace;
use super::rho_type::{RhoBoolean, RhoByteArray, RhoString, RhoTuple2};

const LANGUAGE_CAPABILITY_ABI: &str = "mettail-language-capability/1";
const LANGUAGE_POLICY_FINGERPRINT: [u8; 32] = [0; 32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleTable {
    pub rules: usize,
    pub label_bytes: usize,
}

pub struct InstalledTheory {
    table: InstalledLanguageTable,
    grant: InstalledLanguageGrant,
    grammar: GrammarCoreV1,
    binders: BinderTable,
    label: String,
    term_table: std::sync::OnceLock<Result<mettail_lalr::Table, String>>,
}

impl InstalledTheory {
    pub fn term_table(&self) -> Result<&mettail_lalr::Table, String> {
        self.term_table
            .get_or_init(|| grammar_table(&self.grammar))
            .as_ref()
            .map_err(Clone::clone)
    }

    pub fn label(&self) -> &str { &self.label }

    pub fn rule_table(&self) -> RuleTable {
        RuleTable {
            rules: self.grammar.productions.len(),
            label_bytes: self
                .grammar
                .productions
                .iter()
                .map(|production| production.label.len())
                .sum(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReflectionAllowance {
    pub work: u64,
    pub bytes: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReflectionUse {
    pub work: u64,
    pub bytes: usize,
}

pub fn elaborate_theory(source: &str) -> Result<ElaboratedLanguage, String> {
    mettail_elab::elaborate_theory_language(source).map_err(|diag| diag.to_string())
}

pub fn language_content_commitment(language: &ElaboratedLanguage) -> [u8; 32] {
    language.canonical_value.fingerprint()
}

pub const LANGUAGE_TAG_LABEL_PREFIX: &str = "f1r3lang-theory:";

pub fn language_tag_label(language: &ElaboratedLanguage) -> String {
    language_content_commitment(language).iter().fold(
        String::from(LANGUAGE_TAG_LABEL_PREFIX),
        |mut label, byte| {
            label.push_str(&format!("{byte:02x}"));
            label
        },
    )
}

pub fn install_theory(language: &ElaboratedLanguage) -> Result<InstalledTheory, String> {
    install_grammar(
        language.grammar_core.clone(),
        mettail_elab::binder_scopes(&language.presentation),
        language_tag_label(language),
    )
}

impl InstalledTheory {
    pub fn grammar(&self) -> &GrammarCoreV1 { &self.grammar }
}

fn install_grammar(
    grammar: GrammarCoreV1,
    scopes: Vec<(String, String, String)>,
    label: String,
) -> Result<InstalledTheory, String> {
    let scopes: Vec<BinderScope> = scopes
        .into_iter()
        .map(|(constructor, binder, body)| BinderScope {
            constructor,
            binder,
            body,
        })
        .collect();
    let binders = BinderTable::new(&grammar, &scopes).map_err(|error| error.to_string())?;
    let image = compile_parser_image(&grammar).map_err(|error| format!("{error:?}"))?;
    let table = InstalledLanguageTable::with_runtime_factory(Arc::new(SharedWpdaRuntimeFactory));
    let grant = table
        .install_runtime(
            grammar.clone(),
            image,
            LanguageRights::from_rights([LanguageRight::Parse, LanguageRight::Construct]),
            RUNTIME_COMPILER_ABI,
            RUNTIME_UNICODE_ABI,
            LANGUAGE_CAPABILITY_ABI,
            LANGUAGE_POLICY_FINGERPRINT,
        )
        .map_err(|error| format!("{error:?}"))?;
    Ok(InstalledTheory {
        table,
        grant,
        grammar,
        binders,
        label,
        term_table: std::sync::OnceLock::new(),
    })
}

pub const THEORY_SOURCE_MAX_BYTES: usize = 65_536;

pub const REFUSED_NAME_INVALID: &str = "name-invalid";
pub const REFUSED_SOURCE_TOO_LARGE: &str = "source-too-large";
pub const REFUSED_SOURCE_NOT_UTF8: &str = "source-not-utf8";
pub const REFUSED_NAME_BOUND: &str = "name-bound";
pub const REFUSED_NAME_MISMATCH: &str = "name-mismatch";
pub const REFUSED_ELABORATION: &str = "elaboration-failed";
pub const REFUSED_GRAMMAR: &str = "grammar-not-admitted";
pub const CONFLICTS_SHOWN: usize = 4;

pub fn theory_tag_label(hash: &[u8; 32]) -> String {
    let mut label = String::with_capacity(LANGUAGE_TAG_LABEL_PREFIX.len() + 64);
    label.push_str(LANGUAGE_TAG_LABEL_PREFIX);
    for byte in hash {
        label.push_str(&format!("{byte:02x}"));
    }
    label
}

fn install_refused(reason: String) -> Vec<Par> {
    vec![RhoTuple2::create_par((
        RhoBoolean::create_par(false),
        RhoString::create_par(reason),
    ))]
}

fn install_accepted(theory: &StoredTheory) -> Vec<Par> {
    vec![
        RhoTuple2::create_par((
            RhoBoolean::create_par(true),
            RhoByteArray::create_par(theory.hash.to_vec()),
        )),
        RhoByteArray::create_par(theory.canonical_value.clone()),
    ]
}

fn admit_source<'a>(name: &str, source: &'a [u8]) -> Result<&'a str, String> {
    if !valid_theory_name(name) {
        return Err(REFUSED_NAME_INVALID.to_string());
    }
    if source.len() > THEORY_SOURCE_MAX_BYTES {
        return Err(REFUSED_SOURCE_TOO_LARGE.to_string());
    }
    std::str::from_utf8(source).map_err(|_| REFUSED_SOURCE_NOT_UTF8.to_string())
}

pub const UNSUPPORTED_TOKEN_REGEX: &str =
    "token declarations by regular expression are not supported";
pub const UNSUPPORTED_INTRINSIC_PREMISE: &str =
    "rewrites with an intrinsic premise are not supported";
pub const UNSUPPORTED_OPTIONS: &str = "the Options section is not supported";

fn diagnostic_position(diagnostic: &str) -> Option<(usize, usize)> {
    diagnostic
        .split(|character: char| !(character.is_ascii_digit() || character == ':'))
        .filter_map(|word| {
            let (line, column) = word.trim_matches(':').split_once(':')?;
            Some((line.parse::<usize>().ok()?, column.parse::<usize>().ok()?))
        })
        .find(|(line, _)| *line > 0)
}

fn unsupported_construct(source: &str, diagnostic: &str) -> Option<(&'static str, usize, usize)> {
    let (line, column) = diagnostic_position(diagnostic)?;
    let text = source.lines().nth(line - 1)?.trim_start();
    let construct = if diagnostic.contains("found identifier `Options`") {
        UNSUPPORTED_OPTIONS
    } else if text.starts_with("token ") && text.contains('[') {
        UNSUPPORTED_TOKEN_REGEX
    } else if text.split_whitespace().any(|word| word == "intrinsic") {
        UNSUPPORTED_INTRINSIC_PREMISE
    } else {
        return None;
    };
    Some((construct, line, column))
}

pub const REFUSED_GROUND_SORT: &str = "ground-sort-redeclared";

const RESERVED_SORTS: [&str; 9] = [
    "Int64",
    "List",
    "Tuple",
    "Set",
    "Map",
    "PathMap",
    "Zipper",
    "F1r3langProc",
    "F1r3langTerm",
];

const GROUND_SCALARS: [ScalarKind; 15] = [
    ScalarKind::Bool,
    ScalarKind::Int,
    ScalarKind::String,
    ScalarKind::Uri,
    ScalarKind::ByteArray,
    ScalarKind::Int32,
    ScalarKind::UInt8,
    ScalarKind::UInt16,
    ScalarKind::UInt32,
    ScalarKind::UInt64,
    ScalarKind::BigInt,
    ScalarKind::BigRat,
    ScalarKind::FixedPoint,
    ScalarKind::Float64,
    ScalarKind::Float32,
];

fn declared_sorts(theory: &RhoValue) -> Vec<&str> {
    let RhoValue::Map(fields) = theory else {
        return Vec::new();
    };
    let Some(RhoValue::List(types)) = fields.get("types") else {
        return Vec::new();
    };
    types
        .iter()
        .filter_map(|declared| match declared {
            RhoValue::String(name) => Some(name.as_str()),
            RhoValue::Map(declaration) => match declaration.get("name") {
                Some(RhoValue::String(name)) => Some(name.as_str()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

pub fn ground_sorts_respected(theory: &RhoValue, grammar: &GrammarCoreV1) -> Result<(), String> {
    let declared = declared_sorts(theory);
    for category in &grammar.categories {
        let name = category.name.as_str();
        if !declared.contains(&name) {
            continue;
        }
        if RESERVED_SORTS.contains(&name) {
            return Err(format!(
                "{REFUSED_GROUND_SORT}: sort {name} is reserved for a ground type"
            ));
        }
        let named = GROUND_SCALARS.iter().find(|kind| kind.sort_name() == name);
        if named.is_some_and(|kind| category.scalar != Some(*kind)) {
            return Err(format!(
                "{REFUSED_GROUND_SORT}: sort {name} has the name of a ground type and another carrier"
            ));
        }
        let Some(kind) = category.scalar else {
            continue;
        };
        let constructor = grammar
            .productions
            .iter()
            .find(|production| production.result == category.id);
        if let Some(production) = constructor {
            return Err(format!(
                "{REFUSED_GROUND_SORT}: sort {name} is the ground type {}; production {} constructs it",
                kind.sort_name(),
                production.label
            ));
        }
    }
    Ok(())
}

pub fn grammar_admission(grammar: &GrammarCoreV1) -> Result<(), String> {
    grammar_table(grammar).map(|_| ())
}

fn grammar_table(grammar: &GrammarCoreV1) -> Result<mettail_lalr::Table, String> {
    match mettail_lalr::build(grammar) {
        Ok(built) => Ok(built.table),
        Err(mettail_lalr::Refusal::Conflicts(conflicts)) => {
            let shown: Vec<String> = conflicts
                .iter()
                .take(CONFLICTS_SHOWN)
                .map(ToString::to_string)
                .collect();
            let more = match conflicts.len().saturating_sub(CONFLICTS_SHOWN) {
                0 => String::new(),
                more => format!("; and {more} more"),
            };
            Err(format!(
                "{REFUSED_GRAMMAR}: the grammar is not LALR(1), with {} conflicts: {}{more}",
                conflicts.len(),
                shown.join("; ")
            ))
        }
        Err(refusal) => Err(format!("{REFUSED_GRAMMAR}: {refusal}")),
    }
}

fn elaborated(name: &str, source: &str) -> Result<ElaboratedLanguage, String> {
    let language = elaborate_theory(source).map_err(|diagnostic| {
        match unsupported_construct(source, &diagnostic) {
            Some((construct, line, column)) => {
                format!("{REFUSED_ELABORATION}: {construct} ({line}:{column}); {diagnostic}")
            }
            None => format!("{REFUSED_ELABORATION}: {diagnostic}"),
        }
    })?;
    if language.grammar_core.name != name {
        return Err(REFUSED_NAME_MISMATCH.to_string());
    }
    Ok(language)
}

fn stored(language: &ElaboratedLanguage) -> StoredTheory {
    StoredTheory {
        hash: language_content_commitment(language),
        canonical_value: language.canonical_value.canonical_bytes(),
    }
}

fn elaborate_for_install(name: &str, source: &str) -> Result<StoredTheory, String> {
    let language = elaborated(name, source)?;
    ground_sorts_respected(&language.canonical_value, &language.grammar_core)?;
    grammar_admission(&language.grammar_core)?;
    Ok(stored(&language))
}

/// For tests only. It elaborates a theory without the LALR(1) admission check,
/// so it must never be called from a deploy path.
pub fn unadmitted_theory_for_tests(name: &str, source: &[u8]) -> Result<StoredTheory, String> {
    elaborated(name, admit_source(name, source)?).map(|language| stored(&language))
}

pub fn theory_install_outcome(name: &str, source: &[u8]) -> Result<StoredTheory, String> {
    elaborate_for_install(name, admit_source(name, source)?)
}

enum Recorded {
    Refused(String),
    Accepted(StoredTheory),
}

fn recorded_install(recorded: &[Par]) -> Result<Recorded, String> {
    let response = recorded.first().ok_or("no response")?;
    let (accepted, detail) = RhoTuple2::unapply(response).ok_or("the response is not a pair")?;
    match RhoBoolean::unapply(&accepted) {
        Some(false) if recorded.len() == 1 => RhoString::unapply(&detail)
            .map(Recorded::Refused)
            .ok_or_else(|| "the reason is not a string".to_string()),
        Some(true) if recorded.len() == 2 => {
            let hash: [u8; 32] = RhoByteArray::unapply(&detail)
                .and_then(|bytes| bytes.as_slice().try_into().ok())
                .ok_or("the hash is not 32 bytes")?;
            let canonical_value =
                RhoByteArray::unapply(&recorded[1]).ok_or("the value is not a byte array")?;
            Ok(Recorded::Accepted(StoredTheory {
                hash,
                canonical_value,
            }))
        }
        _ => Err("unknown shape".to_string()),
    }
}

fn agrees(recorded: &Recorded, own: &Result<StoredTheory, String>) -> Result<(), String> {
    match (recorded, own) {
        (Recorded::Refused(reason), Err(own)) if reason == own => Ok(()),
        (Recorded::Refused(_), _) => {
            Err("this node does not refuse the install for the recorded reason".to_string())
        }
        (Recorded::Accepted(_), Err(_)) => {
            Err("this node refuses the accepted install".to_string())
        }
        (Recorded::Accepted(theirs), Ok(ours)) if theirs.hash != ours.hash => {
            Err("the source text does not elaborate to the recorded hash".to_string())
        }
        (Recorded::Accepted(theirs), Ok(ours))
            if theirs.canonical_value != ours.canonical_value =>
        {
            Err("the recorded value is not the elaboration of the source".to_string())
        }
        (Recorded::Accepted(_), Ok(_)) => Ok(()),
    }
}

pub fn recorded_install_agrees(name: &str, source: &[u8], recorded: &[Par]) -> Result<(), String> {
    let recorded = recorded_install(recorded)?;
    match (&recorded, admit_source(name, source)) {
        (Recorded::Refused(reason), Ok(_)) if reason == REFUSED_NAME_BOUND => Ok(()),
        (_, Err(own)) => agrees(&recorded, &Err(own)),
        (_, Ok(source)) => agrees(&recorded, &elaborate_for_install(name, source)),
    }
}

fn replay_mismatch(what: String) -> InterpreterError {
    InterpreterError::BugFoundError(format!("f1r3lang theory install: recorded install: {what}"))
}

fn store_error(error: TheoryStoreError) -> InterpreterError {
    InterpreterError::BugFoundError(error.to_string())
}

pub async fn perform_theory_install(
    space: &RhoISpace,
    cost: &_cost,
    state: &TheoryInstallState,
    name: &str,
    source: &[u8],
    recorded: Option<&[Par]>,
) -> Result<Vec<Par>, InterpreterError> {
    let recorded = recorded
        .filter(|recorded| !recorded.is_empty())
        .map(|recorded| recorded_install(recorded).map_err(replay_mismatch))
        .transpose()?;
    let settle = |own: Result<StoredTheory, String>| match &recorded {
        Some(recorded) => agrees(recorded, &own)
            .map_err(replay_mismatch)
            .map(|()| own),
        None => Ok(own),
    };
    let finish = |own: Result<StoredTheory, String>| match own {
        Ok(theory) => install_accepted(&theory),
        Err(reason) => install_refused(reason),
    };

    let source = match admit_source(name, source) {
        Ok(source) => source,
        Err(reason) => return settle(Err(reason)).map(finish),
    };
    let _guard = state.lock.lock().await;
    if matches!(&recorded, Some(Recorded::Refused(reason)) if reason == REFUSED_NAME_BOUND) {
        state.note_bound_refusal(name);
        return Ok(install_refused(REFUSED_NAME_BOUND.to_string()));
    }
    let hot_store = space.hot_store().ok_or_else(|| {
        InterpreterError::BugFoundError("f1r3lang theory install: no hot store".to_string())
    })?;
    let cells = HotStoreCells(hot_store);
    if lookup_theory(&cells, name).map_err(store_error)?.is_some() {
        return settle(Err(REFUSED_NAME_BOUND.to_string())).map(finish);
    }
    cost.charge(parsing_cost(source))?;
    let theory = match settle(elaborate_for_install(name, source))? {
        Ok(theory) => theory,
        Err(reason) => return Ok(install_refused(reason)),
    };

    let claim = theory_claim_channel(name);
    let waiting = space
        .consume(
            vec![claim.clone()],
            vec![theory_claim_pattern()],
            theory_claim_continuation(name),
            false,
            BTreeSet::new(),
        )
        .await?;
    if waiting.is_some() {
        return Err(InterpreterError::BugFoundError(
            "f1r3lang theory install: a claim token was already in the space".to_string(),
        ));
    }
    if space
        .produce(claim, theory_claim_token(name), false)
        .await?
        .is_none()
    {
        return Err(InterpreterError::BugFoundError(
            "f1r3lang theory install: the claim did not fire".to_string(),
        ));
    }
    let value_channel = theory_value_channel(&theory.hash);
    if cells.get_data(&value_channel).is_empty() {
        space
            .produce(value_channel, theory_value_datum(&theory), false)
            .await?;
    }
    space
        .produce(
            theory_name_channel(name),
            theory_name_datum(name, &theory.hash),
            false,
        )
        .await?;
    Ok(install_accepted(&theory))
}

pub fn stored_theory_image(theory: &StoredTheory) -> Result<InstalledTheory, String> {
    let value = RhoValue::from_canonical_bytes(&theory.canonical_value)
        .map_err(|error| error.to_string())?;
    if value.fingerprint() != theory.hash {
        return Err("the stored value does not have the stored hash".to_string());
    }
    let grammar = value_to_core(&value).map_err(|error| format!("{error:?}"))?;
    let scopes = value_to_presentation(&value)
        .map(|(_, presentation)| mettail_elab::binder_scopes(&presentation))
        .unwrap_or_default();
    install_grammar(grammar, scopes, theory_tag_label(&theory.hash))
}

#[derive(Default)]
pub struct ParserImageCache {
    images: Mutex<BTreeMap<[u8; 32], Arc<InstalledTheory>>>,
    builds: AtomicU64,
}

impl ParserImageCache {
    pub fn new() -> Self { Self::default() }

    pub fn builds(&self) -> u64 { self.builds.load(Ordering::Relaxed) }

    pub fn image(&self, theory: &StoredTheory) -> Result<Arc<InstalledTheory>, String> {
        let mut images = self
            .images
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(image) = images.get(&theory.hash) {
            return Ok(image.clone());
        }
        let image = Arc::new(stored_theory_image(theory)?);
        self.builds.fetch_add(1, Ordering::Relaxed);
        images.insert(theory.hash, image.clone());
        Ok(image)
    }

    pub fn image_by_name(
        &self,
        store: &dyn CellStore,
        name: &str,
    ) -> Result<Option<Arc<InstalledTheory>>, String> {
        match lookup_theory(store, name).map_err(|error| error.to_string())? {
            Some(theory) => self.image(&theory).map(Some),
            None => Ok(None),
        }
    }
}

pub fn category(theory: &InstalledTheory, name: &str) -> Option<CategoryId> {
    theory
        .grammar
        .categories
        .iter()
        .find(|category| category.name == name)
        .map(|category| category.id)
}

pub const TERM_BODY_BYTES: usize = 256;
pub const PARSE_UNITS_PER_BYTE: u32 = 128;
pub const DISTINCT_PARSES: usize = 64;
pub const RETURNED_PARSES_PER_BYTE: u32 = 4;
pub const PARSE_LIMIT: &str = "parse limit: ";

const SHORTEST_HOLE: usize = "${x}".len();

pub fn template_bytes(pieces: &[RuntimeTemplatePiece]) -> usize {
    pieces
        .iter()
        .map(|piece| match piece {
            RuntimeTemplatePiece::Text(text) => text.len(),
            _ => SHORTEST_HOLE,
        })
        .sum()
}

fn parse_units(body: usize) -> u32 { PARSE_UNITS_PER_BYTE.saturating_mul(body as u32 + 1) }

fn returned_parses(body: usize) -> u32 {
    (DISTINCT_PARSES as u32).saturating_add(RETURNED_PARSES_PER_BYTE.saturating_mul(body as u32))
}

fn too_many_parses() -> String {
    format!(
        "{PARSE_LIMIT}the term has more than {DISTINCT_PARSES} parses; write the sorts of its \
         holes, or declare the associativity its theory leaves open"
    )
}

fn parse_within(
    theory: &InstalledTheory,
    category: CategoryId,
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
    body: usize,
    policy: RuntimePolicy,
) -> Result<Vec<WeightedParse>, String> {
    let parses = theory
        .table
        .parse_template(
            &theory.grant.handle,
            pieces,
            holes,
            Some(category),
            &DefaultRuntimeHost,
            policy,
            LanguageRight::Construct,
        )
        .map_err(|error| match error {
            InstalledParseError::Parse(RuntimeError::ParseItemLimit) => format!(
                "{PARSE_LIMIT}the term needs more than {} parse items, the limit for a body of \
                 {body} bytes",
                policy.max_parse_items
            ),
            InstalledParseError::Parse(RuntimeError::ForestNodeLimit) => format!(
                "{PARSE_LIMIT}the term needs more than {} parse forest nodes, the limit for a \
                 body of {body} bytes",
                policy.max_forest_nodes
            ),
            InstalledParseError::Parse(RuntimeError::SemanticResultLimit) => too_many_parses(),
            other => format!("{other:?}"),
        })?;
    let mut seen: Vec<Vec<String>> = Vec::new();
    let mut readings = Vec::new();
    for parse in parses {
        match parse_signature(&parse) {
            Some(signature) if seen.contains(&signature) => {}
            Some(signature) => {
                seen.push(signature);
                readings.push(parse);
            }
            None => readings.push(parse),
        }
        if readings.len() > DISTINCT_PARSES {
            return Err(too_many_parses());
        }
    }
    Ok(readings)
}

pub fn parse_term_template_readings_of(
    theory: &InstalledTheory,
    category: CategoryId,
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
    body: usize,
) -> Result<Vec<WeightedParse>, String> {
    if body > TERM_BODY_BYTES {
        return Err(format!(
            "{PARSE_LIMIT}the term's body is {body} bytes and a body may be at most \
             {TERM_BODY_BYTES} bytes"
        ));
    }
    parse_within(theory, category, pieces, holes, body, policy_for(body))
}

fn policy_for(body: usize) -> RuntimePolicy {
    RuntimePolicy {
        max_parse_items: parse_units(body),
        max_forest_nodes: parse_units(body),
        max_semantic_results: returned_parses(body),
        ..RuntimePolicy::default()
    }
}

/// For tests only. It applies the parser limits but not the 256-byte cap on a
/// body, so it must never be called from a deploy path.
pub fn parse_term_template_readings(
    theory: &InstalledTheory,
    category: CategoryId,
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
) -> Result<Vec<WeightedParse>, String> {
    let body = template_bytes(pieces);
    parse_within(theory, category, pieces, holes, body, policy_for(body))
}

/// For tests only. It applies the parser limits but not the 256-byte cap on a
/// body, so it must never be called from a deploy path.
pub fn parse_term_template(
    theory: &InstalledTheory,
    category: CategoryId,
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
) -> Result<WeightedParse, String> {
    let mut parses = parse_term_template_readings(theory, category, pieces, holes)?;
    match parses.len() {
        1 => Ok(parses.remove(0)),
        count => Err(format!("expected one parse, found {count}")),
    }
}

// The parser backend can return one parse more than once: the same
// constructors, spans, holes and weight. Such parses count as one. The
// signature below is what two parses must share to be the same parse; a
// parse that cannot be read has none and is never the same as another.
fn parse_signature(parse: &WeightedParse) -> Option<Vec<String>> {
    let mut signature = vec![format!("weight {:?}", parse.weight)];
    let DynamicValue::Source { source, projection } = &parse.syntax else {
        return None;
    };
    let mut view = source.view(*projection);
    loop {
        match view.try_next_raw(&mut |_| Ok::<(), ()>(())) {
            Ok(None) => return Some(signature),
            Ok(Some(RuntimeSourceViewEvent::End)) => signature.push("end".to_string()),
            Ok(Some(RuntimeSourceViewEvent::Value(value))) => signature.push(match value {
                RuntimeSourceViewValue::Term {
                    head, span, fields, ..
                } => format!("term {head:?} {}..{} {fields}", span.start, span.end),
                RuntimeSourceViewValue::Scalar(DynamicValue::TemplateHole { id, category }) => {
                    format!("hole {id} {category:?}")
                }
                RuntimeSourceViewValue::Scalar(DynamicValue::Source { .. }) => return None,
                RuntimeSourceViewValue::Scalar(scalar) => format!("scalar {scalar:?}"),
                RuntimeSourceViewValue::FreeVariable { variable, .. } => {
                    format!("free {:?} {:?}", variable.unique_id, variable.pretty_name)
                }
                RuntimeSourceViewValue::BoundVariable { variable, .. } => {
                    format!("bound {variable:?}")
                }
                RuntimeSourceViewValue::Scope {
                    variables,
                    multiple,
                } => format!("scope {variables:?} {multiple}"),
                RuntimeSourceViewValue::Sequence(length) => format!("sequence {length}"),
                RuntimeSourceViewValue::Collection { kind, length } => {
                    format!("collection {kind:?} {length}")
                }
                RuntimeSourceViewValue::Optional(present) => format!("optional {present}"),
                RuntimeSourceViewValue::Text(text) => format!("text {text:?}"),
                RuntimeSourceViewValue::Unit => "unit".to_string(),
                RuntimeSourceViewValue::GuestBody { .. } | RuntimeSourceViewValue::Predicate(_) => {
                    return None
                }
            }),
            Err(_) => return None,
        }
    }
}

pub fn value_ground_term(
    theory: &InstalledTheory,
    value: &DynamicValue,
    hole_names: &BTreeMap<u32, String>,
    allowance: ReflectionAllowance,
) -> Result<GroundTerm, String> {
    value_ground_term_used(theory, value, hole_names, allowance).map(|(term, _)| term)
}

pub fn value_ground_term_used(
    theory: &InstalledTheory,
    value: &DynamicValue,
    hole_names: &BTreeMap<u32, String>,
    allowance: ReflectionAllowance,
) -> Result<(GroundTerm, ReflectionUse), String> {
    value_ground_term_with_slots(theory, value, hole_names, &BTreeSet::new(), allowance)
}

pub fn value_ground_term_with_slots(
    theory: &InstalledTheory,
    value: &DynamicValue,
    hole_names: &BTreeMap<u32, String>,
    slots: &BTreeSet<u32>,
    allowance: ReflectionAllowance,
) -> Result<(GroundTerm, ReflectionUse), String> {
    let mut work = 0;
    let mut cancelled = || false;
    let mut budget =
        ReflectedCodecBudget::new(&mut work, allowance.work, allowance.bytes, &mut cancelled);
    let term = dynamic_syntax_to_ground_term_with_slots(
        value,
        &theory.grammar,
        hole_names,
        &theory.binders,
        slots,
        &mut budget,
    )
    .map_err(|error| error.to_string())?;
    let unused_bytes = budget.finish();
    if super::f1r3lang_ground::holds_a_bag(&term) {
        return Err(super::f1r3lang_ground::REFUSED_BAG.to_string());
    }
    Ok((term, ReflectionUse {
        work,
        bytes: allowance.bytes - unused_bytes,
    }))
}

pub fn template_ground_term(
    theory: &InstalledTheory,
    parse: &WeightedParse,
    hole_names: &BTreeMap<u32, String>,
    allowance: ReflectionAllowance,
) -> Result<(GroundTerm, ReflectionUse), String> {
    let mut work = 0;
    let mut cancelled = || false;
    let mut budget =
        ReflectedCodecBudget::new(&mut work, allowance.work, allowance.bytes, &mut cancelled);
    let term = dynamic_syntax_to_ground_term_with_binders(
        &parse.syntax,
        &theory.grammar,
        hole_names,
        &theory.binders,
        &mut budget,
    )
    .map_err(|error| error.to_string())?;
    let unused_bytes = budget.finish();
    if super::f1r3lang_ground::holds_a_bag(&term) {
        return Err(super::f1r3lang_ground::REFUSED_BAG.to_string());
    }
    Ok((term, ReflectionUse {
        work,
        bytes: allowance.bytes - unused_bytes,
    }))
}

/// The marker a stored node of `theory` carries at index 1: ground (`^gnd`)
/// or not (`^nog`). For the theory check (T-3e), which decides the marker of
/// a term built at run time from the values its holes take.
pub fn ground_marker(theory: &InstalledTheory, is_ground: bool) -> Par {
    mettail_rholang_codegen::ground_marker_tag_par(&theory.label, is_ground)
}

pub fn reflect_stored_value(theory: &InstalledTheory, term: &GroundTerm) -> Par {
    super::f1r3lang_ground::collections_final(
        &theory.label,
        reflect_ground_term_par(term, &theory.label),
    )
}

pub fn reflect_receive_pattern(
    theory: &InstalledTheory,
    term: &GroundTerm,
    holes: &[FltHole],
) -> Result<FltPatternReflection, String> {
    reflect_receive_pattern_with(theory, term, holes, &[])
}

pub fn reflect_receive_pattern_with(
    theory: &InstalledTheory,
    term: &GroundTerm,
    holes: &[FltHole],
    written: &[super::f1r3lang_ground::WrittenScalar],
) -> Result<FltPatternReflection, String> {
    let mut all: Vec<FltHole> = holes.to_vec();
    all.extend(
        written
            .iter()
            .map(|scalar| FltHole::new(scalar.slot.clone())),
    );
    let reflected =
        reflect_flt_pattern(term, &all, &theory.label).map_err(|error| format!("{error:?}"))?;
    super::f1r3lang_ground::fill_written(&theory.label, reflected, written)
}

pub fn is_ground_sort(theory: &InstalledTheory, sort: &str) -> bool {
    super::f1r3lang_ground::is_ground_sort(sort)
        || theory.grammar.categories.iter().any(|category| {
            category.name == sort
                && matches!(category.carrier, mettail_grammar_core::Carrier::Builtin(_))
        })
}
