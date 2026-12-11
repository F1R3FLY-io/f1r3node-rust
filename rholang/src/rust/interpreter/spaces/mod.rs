//! The native spaces of Reified RSpaces (P4 to P7): the namespace, the agent interface, the space
//! errors, the records and counters, the generic space with its outer stores and disciplines,
//! the family agent, the space types, the factory parts, the book of the ephemeral spaces of one
//! evaluation, the theory seam (P7), and the fallible heap sort.
//!
//! A native space keeps its state in the host store under the `0xE0` namespace. Every space
//! operation goes through the substrate `SpaceStoreHandle` and `SpaceTxn`.

pub mod agent;
pub mod allocator;
pub mod anchor;
pub mod counter;
pub mod disciplines;
pub mod ephemeral;
pub mod errors;
pub mod factory;
pub mod fallible_sort;
pub mod families;
pub mod generic;
pub mod join;
pub mod kind;
pub mod matching;
pub mod mirror;
pub mod namespace;
pub mod outer;
pub mod pathmap;
pub mod record;
pub mod settle;
pub mod theory;
pub mod types;

/// Added by decision 102 (plan v4 C5): the support that the unit tests of the native spaces
/// share: the scripted replay of the pick tests.
#[cfg(test)]
pub(crate) mod test_support;
