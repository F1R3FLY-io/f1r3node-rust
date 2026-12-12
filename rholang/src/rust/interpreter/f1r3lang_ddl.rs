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
