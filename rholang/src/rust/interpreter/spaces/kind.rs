//! Added by decision 145 (registry seams): the prelude of a space kind.
//!
//! A kind of reified space brings a store, a discipline or both, and the families that they
//! make. It can also bring system processes and an installer of its services. Its author
//! implements [`OuterStore`] and [`Discipline`], builds each family with [`Family::new`] over a
//! [`GenericSpace`], and registers one [`SpaceKind`] in [`SPACE_KINDS`]. This module gives the
//! names of this crate that such a declaration uses, so a kind imports one module and edits no
//! shared file.
//!
//! A kind writes each registry row in its own code:
//!
//! - The URN of a factory: `Family::channel` derives it from the names of the store and the
//!   discipline.
//! - An alias of a factory: `Family::aliased`.
//! - A system process: a [`SpaceProcess`] with a [`KindHandler`], which holds a [`PlainHandler`]
//!   or a [`RecordedService`].
//! - The value rule of a constructor param: `OuterStore::param_rule` or
//!   `Discipline::param_rule`, each a [`ParamCheck`].
//! - The creation rule: `Discipline::check_creation`.
//! - A derived entry of the `config` reply: `Discipline::config_entries`.
//! - A value that a commit derives: `Discipline::commit_capture`, with a [`CommitCapture`] and a
//!   [`CommitEffect`].
//! - The query window (decision 138): `Discipline::Window` with a [`QueryWindow`], or
//!   [`NoQueryWindow`] for a kind without one. `Discipline::ENGINE_ROUTE` (decision 142) routes
//!   each operation of the kind to the join engine.
//! - The data of a list-mode bind (decision 148): [`list_data`], with [`payload_value`] and
//!   [`list_of`].
//!
//! The module holds the traits and the registry types of a declaration. It also holds each
//! public type of this crate that the signatures of these traits and registry types name. It
//! holds [`ParDatum`] too: a step of the query window reads such records from a [`StoreView`]
//! and puts them into a [`ListFire`]. The signature of a step or of an override of a provided
//! function then needs no other import from this crate. A type of another crate is not here,
//! for example `Par` or the constructor qualifier of `models`.
//!
//! The module names no built-in store and no built-in discipline (decision 126).

pub use super::agent::{
    AllocOp, CommitCapture, CommitEffect, ConsumeOp, ParSpaceReceipt, Prepared, ProduceOp,
    QueryParams, SettleOp, SpaceEnv, SpaceOp, SpaceOutcome, SpaceReissue,
};
pub use super::disciplines::lanes::{Lane, Level};
pub use super::disciplines::query::{
    list_data, list_of, payload_value, Eligible, EligibleOrder, Flight, ListFire, Mode,
    NoQueryWindow, QueryWindow, POSITIONAL_QUERY_KEY,
};
pub use super::errors::SpaceError;
pub use super::factory::defaults::{ParamCheck, ParamRule};
pub use super::families::{Family, SpaceKind, SPACE_KINDS};
pub use super::generic::{
    AllocCx, CollectionTxn, Cx, Discipline, FamilySpace, GenericSpace, JoinWindow, OpView, Ordered,
    OuterStore, ParDatum, Side, SideBound, StoreView,
};
pub use super::join::{JoinRoute, JoinScope};
pub use super::namespace::{CollectionKey, NativeSpace};
pub use super::record::WaiterPolicy;
pub use super::types::config::SpaceConfig;
pub use crate::rust::interpreter::errors::InterpreterError;
pub use crate::rust::interpreter::reified::runtime::ReifiedRuntime;
pub use crate::rust::interpreter::reified::system_channels::SystemChannel;
pub use crate::rust::interpreter::reified::system_processes::{
    KindHandler, PlainHandler, RecordedService, ServiceFailure, SpaceProcess,
};
pub use crate::rust::interpreter::system_processes::{Arity, BodyRef};
