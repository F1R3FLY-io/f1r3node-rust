//! f1r3lang DDL: `Module` / `Theory` declarations.
//!
//! This is the node's one entry point to the DDL parser and elaborator, which
//! live in `mettail-elab` (mettail-rust). It parses and elaborates text only.
//! Nothing here charges, stores a theory, or exposes a system process; those
//! arrive in later tranches and must go through this module.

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
use std::sync::Arc;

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
    let grammar = language.grammar_core.clone();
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
        label: language_tag_label(language),
    })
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
