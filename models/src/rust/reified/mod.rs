//! The frontend-neutral layer of the Reified RSpaces syntax (plan decisions 18 and 21).
//!
//! Each Reified construct has a protobuf field or message of `Par`, `Send`, `ReceiveBind`, `New`
//! or `Expr` (decision 112). Ordinary terms keep their prost bytes, and their bincode grows
//! once. The module has no parser dependency: the tree-sitter normalizers and later frontends
//! call the same builders.

pub mod builders;
pub mod encoding;
pub mod params;
pub mod query_spec;
pub mod validation;
