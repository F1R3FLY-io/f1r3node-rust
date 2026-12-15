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
pub fn parse_module(source: &str) -> Result<ModuleFile, Diag> {
    mettail_elab::parse::parse_module(source)
}

/// Parse one standalone `Theory T(...) { ... }` declaration.
pub fn parse_theory(source: &str) -> Result<TheoryDecl, Diag> {
    mettail_elab::parse::parse_theory(source)
}

/// Elaborate the module named `entry` to a presentation: its types, terms,
/// equations and rewrites. `sources` maps module references to module text and
/// must hold `entry` and every module it imports.
pub fn elaborate_module(entry: &str, sources: &[(&str, &str)]) -> Result<Presentation, String> {
    let resolver = sources
        .iter()
        .fold(MemResolver::new(), |resolver, (reference, text)| resolver.with(reference, text));
    let reference = ModuleRef::parse(entry).map_err(|error| format!("{error:?}"))?;
    mettail_elab::elaborate(&reference, &resolver).map_err(|diag| diag.to_string())
}

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mettail_elab::canonical::{value_to_core, RhoValue};

use mettail_grammar_core::{
    CategoryId, DefaultRuntimeHost, GrammarCoreV1, InstalledLanguageGrant,
    InstalledLanguageTable, LanguageRight, LanguageRights, RuntimePolicy, WeightedParse,
};
use mettail_prattail::runtime_backend::{
    compile_parser_image, RUNTIME_COMPILER_ABI, RUNTIME_UNICODE_ABI,
};
use mettail_prattail::wpda_owned::backend::SharedWpdaRuntimeFactory;
use mettail_rholang_codegen::{
    dynamic_syntax_to_ground_term_with_budget, reflect_flt_pattern, reflect_ground_term_par,
    ReflectedCodecBudget,
};
use models::rhoapi::Par;

use super::accounting::rev_stack::CellStore;
use super::f1r3lang_theory_store::{
    bind_theory_once, lookup_theory, valid_theory_name, StoredTheory, TheoryStoreError,
};
use super::rho_type::{RhoBoolean, RhoByteArray, RhoString, RhoTuple2};

pub use mettail_elab::ElaboratedLanguage;
pub use mettail_grammar_core::{RuntimeTemplateHole, RuntimeTemplatePiece};
pub use mettail_rholang_codegen::{FltHole, FltPatternReflection, GroundTerm};

const LANGUAGE_CAPABILITY_ABI: &str = "mettail-language-capability/1";
const LANGUAGE_POLICY_FINGERPRINT: [u8; 32] = [0; 32];

pub struct InstalledTheory {
    table: InstalledLanguageTable,
    grant: InstalledLanguageGrant,
    grammar: GrammarCoreV1,
    label: String,
}

impl InstalledTheory {
    pub fn label(&self) -> &str {
        &self.label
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
    install_grammar(language.grammar_core.clone(), language_tag_label(language))
}

fn install_grammar(grammar: GrammarCoreV1, label: String) -> Result<InstalledTheory, String> {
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
        label,
    })
}

pub const THEORY_SOURCE_MAX_BYTES: usize = 65_536;

pub const REFUSED_NAME_INVALID: &str = "name-invalid";
pub const REFUSED_SOURCE_TOO_LARGE: &str = "source-too-large";
pub const REFUSED_SOURCE_NOT_UTF8: &str = "source-not-utf8";
pub const REFUSED_NAME_BOUND: &str = "name-bound";
pub const REFUSED_ELABORATION: &str = "elaboration-failed";

static THEORY_INSTALL_LOCK: Mutex<()> = Mutex::new(());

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

fn admit_source<'a>(name: &str, source: &'a [u8]) -> Result<&'a str, &'static str> {
    if !valid_theory_name(name) {
        return Err(REFUSED_NAME_INVALID);
    }
    if source.len() > THEORY_SOURCE_MAX_BYTES {
        return Err(REFUSED_SOURCE_TOO_LARGE);
    }
    std::str::from_utf8(source).map_err(|_| REFUSED_SOURCE_NOT_UTF8)
}

fn elaborate_for_install(source: &str) -> Result<StoredTheory, String> {
    match elaborate_theory(source) {
        Ok(language) => Ok(StoredTheory {
            hash: language_content_commitment(&language),
            canonical_value: language.canonical_value.canonical_bytes(),
        }),
        Err(diagnostic) => Err(format!("{REFUSED_ELABORATION}: {diagnostic}")),
    }
}

pub fn play_theory_install(
    store: &dyn CellStore,
    name: &str,
    source: &[u8],
) -> Result<Vec<Par>, TheoryStoreError> {
    let source = match admit_source(name, source) {
        Ok(source) => source,
        Err(reason) => return Ok(install_refused(reason.to_string())),
    };
    if lookup_theory(store, name)?.is_some() {
        return Ok(install_refused(REFUSED_NAME_BOUND.to_string()));
    }
    let theory = match elaborate_for_install(source) {
        Ok(theory) => theory,
        Err(reason) => return Ok(install_refused(reason)),
    };
    let _guard = THEORY_INSTALL_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if bind_theory_once(store, name, &theory)? {
        Ok(install_accepted(&theory))
    } else {
        Ok(install_refused(REFUSED_NAME_BOUND.to_string()))
    }
}

pub fn replay_theory_install(
    store: &dyn CellStore,
    name: &str,
    source: &[u8],
    recorded: &[Par],
) -> Result<Vec<Par>, TheoryStoreError> {
    let mismatch = |what: &str| TheoryStoreError::Corrupt(format!("recorded install: {what}"));
    let response = recorded.first().ok_or_else(|| mismatch("no response"))?;
    let (accepted, detail) =
        RhoTuple2::unapply(response).ok_or_else(|| mismatch("response is not a pair"))?;
    let admitted = admit_source(name, source);
    match RhoBoolean::unapply(&accepted) {
        Some(false) if recorded.len() == 1 => {
            let reason = RhoString::unapply(&detail)
                .ok_or_else(|| mismatch("the reason is not a string"))?;
            let agrees = match admitted {
                Err(own) => reason == own,
                Ok(_) if reason == REFUSED_NAME_BOUND => true,
                Ok(source) => elaborate_for_install(source).err().as_deref() == Some(&reason),
            };
            if agrees {
                Ok(recorded.to_vec())
            } else {
                Err(mismatch("this node does not refuse the install for the recorded reason"))
            }
        }
        Some(true) if recorded.len() == 2 => {
            let hash: [u8; 32] = RhoByteArray::unapply(&detail)
                .and_then(|bytes| bytes.as_slice().try_into().ok())
                .ok_or_else(|| mismatch("hash is not 32 bytes"))?;
            let canonical_value = RhoByteArray::unapply(&recorded[1])
                .ok_or_else(|| mismatch("value is not a byte array"))?;
            let source =
                admitted.map_err(|_| mismatch("this node refuses the accepted install"))?;
            let theory = elaborate_for_install(source)
                .map_err(|_| mismatch("the source text does not elaborate on this node"))?;
            if theory.hash != hash {
                return Err(mismatch("the source text does not elaborate to the recorded hash"));
            }
            if theory.canonical_value != canonical_value {
                return Err(mismatch("the recorded value is not the elaboration of the source"));
            }
            let _guard =
                THEORY_INSTALL_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            if bind_theory_once(store, name, &theory)? {
                Ok(recorded.to_vec())
            } else {
                Err(mismatch("the name was bound before the accepted install"))
            }
        }
        _ => Err(mismatch("unknown shape")),
    }
}

pub fn stored_theory_image(theory: &StoredTheory) -> Result<InstalledTheory, String> {
    let value = RhoValue::from_canonical_bytes(&theory.canonical_value)
        .map_err(|error| error.to_string())?;
    if value.fingerprint() != theory.hash {
        return Err("the stored value does not have the stored hash".to_string());
    }
    let grammar = value_to_core(&value).map_err(|error| format!("{error:?}"))?;
    install_grammar(grammar, theory_tag_label(&theory.hash))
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
        let mut images = self.images.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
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

pub fn parse_term_template(
    theory: &InstalledTheory,
    category: CategoryId,
    pieces: &[RuntimeTemplatePiece],
    holes: &[RuntimeTemplateHole],
) -> Result<WeightedParse, String> {
    let mut parses = theory
        .table
        .parse_template(
            &theory.grant.handle,
            pieces,
            holes,
            Some(category),
            &DefaultRuntimeHost,
            RuntimePolicy::default(),
            LanguageRight::Construct,
        )
        .map_err(|error| format!("{error:?}"))?;
    match parses.len() {
        1 => Ok(parses.remove(0)),
        count => Err(format!("expected one parse, found {count}")),
    }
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
    let term = dynamic_syntax_to_ground_term_with_budget(
        &parse.syntax,
        &theory.grammar,
        hole_names,
        &mut budget,
    )
    .map_err(|error| error.to_string())?;
    let unused_bytes = budget.finish();
    Ok((
        term,
        ReflectionUse {
            work,
            bytes: allowance.bytes - unused_bytes,
        },
    ))
}

pub fn reflect_stored_value(theory: &InstalledTheory, term: &GroundTerm) -> Par {
    reflect_ground_term_par(term, &theory.label)
}

pub fn reflect_receive_pattern(
    theory: &InstalledTheory,
    term: &GroundTerm,
    holes: &[FltHole],
) -> Result<FltPatternReflection, String> {
    reflect_flt_pattern(term, holes, &theory.label).map_err(|error| format!("{error:?}"))
}
