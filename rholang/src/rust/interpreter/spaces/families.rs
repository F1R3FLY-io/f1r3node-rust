//! The space agent of every family (P5 design v3, A.3.4).
//!
//! [`FamilyAgent`] is the [`SpaceAgent`] of the native spaces. A collection operation opens its
//! transaction over the channels of its collection and reads the config of its space once. The
//! agent of the family that the config names then runs the operation in that transaction
//! ([`FamilySpace::run_with`]). The registry of kinds holds the families, and a family that is
//! not registered fails with `FamilyUnavailable`.
//!
//! [`Family`] is the one source of truth for the wired families. It gives the agent of each
//! family, its send params and its query params. The factory and the handle method `produce`
//! read the param schemas from it.
//!
//! A store of a routed layout keys a collection by the canonical bytes of its channel (A5), so
//! the agent opens the collection with the channels of that layout.
//!
//! The dispatch asks the registry for the family that the config names (`Family::of_config`).
//! The registration order keeps the dispatch of every earlier family unchanged.

// Added by decision 145 (registry seams).
use std::collections::BTreeMap;
// Added by decision 127 (kind registry).
use std::fmt;
use std::hash::{Hash, Hasher};
// Added by decision 145 (registry seams).
use std::marker::PhantomData;

use async_trait::async_trait;
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
// Added by decision 127 (kind registry).
use linkme::distributed_slice;
use models::rhoapi::Par;
use models::rust::space_factory_urn::{
    SpaceFactoryUrn, SpaceInner, SpaceOuter, SpaceQualifier, SPACE_URN_PREFIX,
};

use super::agent::{
    AllocOp, Allocation, ConsumeOp, JoinOp, Prepared, ProduceOp, SettleOp, SpaceAgent,
    SpaceCreation, SpaceEnv, SpaceOp, SpaceOutcome,
};
use super::disciplines::bag::BagDiscipline;
use super::disciplines::cell::CellDiscipline;
use super::disciplines::priority_queue::PriorityQueueDiscipline;
// Added by decision 128 (kind routing). Changed by decision 138: the key comes from the query
// window, so the import names no space kind.
use super::disciplines::query::POSITIONAL_QUERY_KEY;
use super::disciplines::queue::QueueDiscipline;
use super::disciplines::set::SetDiscipline;
use super::disciplines::stack::StackDiscipline;
use super::disciplines::vectordb::VectorDbDiscipline;
use super::errors::SpaceError;
// Added by decision 127 (kind registry).
use super::factory::defaults::{
    ParamCheck, ARRAY_PARAMS, ARRAY_PRIORITY_QUEUE_PARAMS, ARRAY_REQUIRED, NO_PARAMS,
    PRIORITY_QUEUE_PARAMS, VECTORDB_PARAMS, VECTORDB_REQUIRED,
};
use super::generic::{
    begin_allocation, begin_collection, begin_join, begin_operation, charge_declared_first_row,
    family_unavailable, prepare_collection_op, read_config_map, CollectionTxn, Discipline,
    FamilySpace, GenericSpace, JoinWindow, OuterStore,
};
use super::namespace::NativeSpace;
use super::outer::array::ArrayOuter;
use super::outer::hashmap::HashMapOuter;
use super::outer::hashset::HashSetOuter;
use super::outer::pathmap::PathMapOuter;
use super::outer::vector::VectorOuter;
use super::types::config::SpaceConfig;
// Added by decision 127 (kind registry).
use crate::rust::interpreter::reified::system_channels::{
    is_kind_op, SystemChannel, ARRAY_BAG_FACTORY, ARRAY_CELL_FACTORY, ARRAY_PRIORITY_QUEUE_FACTORY,
    ARRAY_QUEUE_FACTORY, ARRAY_SET_FACTORY, ARRAY_STACK_FACTORY, HASHMAP_BAG_FACTORY,
    HASHMAP_CELL_FACTORY, HASHMAP_PRIORITY_QUEUE_FACTORY, HASHMAP_QUEUE_FACTORY,
    HASHMAP_SET_FACTORY, HASHMAP_STACK_FACTORY, HASHMAP_VECTORDB_FACTORY, HASHSET_BAG_FACTORY,
    HASHSET_CELL_FACTORY, HASHSET_PRIORITY_QUEUE_FACTORY, HASHSET_QUEUE_FACTORY,
    HASHSET_SET_FACTORY, HASHSET_STACK_FACTORY, P4_SYSTEM_CHANNELS, P5_SYSTEM_CHANNELS,
    P6_PROCESSES, P6_SYSTEM_CHANNELS, P7_SYSTEM_CHANNELS, P8_PROCESSES, PATHMAP_BAG_FACTORY,
    PATHMAP_CELL_FACTORY, PATHMAP_PRIORITY_QUEUE_FACTORY, PATHMAP_QUEUE_FACTORY,
    PATHMAP_SET_FACTORY, PATHMAP_STACK_FACTORY, VECTOR_BAG_FACTORY, VECTOR_CELL_FACTORY,
    VECTOR_PRIORITY_QUEUE_FACTORY, VECTOR_QUEUE_FACTORY, VECTOR_SET_FACTORY, VECTOR_STACK_FACTORY,
    VECTOR_VECTORDB_FACTORY,
};
use crate::rust::interpreter::reified::system_processes::SpaceProcess;

/// The agent of the family `hashmap:queue`.
static HASHMAP_QUEUE: GenericSpace<HashMapOuter, QueueDiscipline> =
    GenericSpace::new(HashMapOuter, QueueDiscipline);

/// The agent of the family `hashmap:bag`.
static HASHMAP_BAG: GenericSpace<HashMapOuter, BagDiscipline> =
    GenericSpace::new(HashMapOuter, BagDiscipline);

/// The agent of the family `hashmap:stack`.
static HASHMAP_STACK: GenericSpace<HashMapOuter, StackDiscipline> =
    GenericSpace::new(HashMapOuter, StackDiscipline);

/// The agent of the family `hashmap:set`.
static HASHMAP_SET: GenericSpace<HashMapOuter, SetDiscipline> =
    GenericSpace::new(HashMapOuter, SetDiscipline);

/// The agent of the family `hashmap:cell`.
static HASHMAP_CELL: GenericSpace<HashMapOuter, CellDiscipline> =
    GenericSpace::new(HashMapOuter, CellDiscipline);

/// The agent of the family `hashmap:priorityqueue`.
static HASHMAP_PRIORITY_QUEUE: GenericSpace<HashMapOuter, PriorityQueueDiscipline> =
    GenericSpace::new(HashMapOuter, PriorityQueueDiscipline);

/// The agent of the family `array:bag`.
static ARRAY_BAG: GenericSpace<ArrayOuter, BagDiscipline> =
    GenericSpace::new(ArrayOuter, BagDiscipline);

/// The agent of the family `array:queue`.
static ARRAY_QUEUE: GenericSpace<ArrayOuter, QueueDiscipline> =
    GenericSpace::new(ArrayOuter, QueueDiscipline);

/// The agent of the family `array:stack`.
static ARRAY_STACK: GenericSpace<ArrayOuter, StackDiscipline> =
    GenericSpace::new(ArrayOuter, StackDiscipline);

/// The agent of the family `array:set`.
static ARRAY_SET: GenericSpace<ArrayOuter, SetDiscipline> =
    GenericSpace::new(ArrayOuter, SetDiscipline);

/// The agent of the family `array:cell`.
static ARRAY_CELL: GenericSpace<ArrayOuter, CellDiscipline> =
    GenericSpace::new(ArrayOuter, CellDiscipline);

/// The agent of the family `array:priorityqueue`.
static ARRAY_PRIORITY_QUEUE: GenericSpace<ArrayOuter, PriorityQueueDiscipline> =
    GenericSpace::new(ArrayOuter, PriorityQueueDiscipline);

/// The agent of the family `vector:bag`.
static VECTOR_BAG: GenericSpace<VectorOuter, BagDiscipline> =
    GenericSpace::new(VectorOuter, BagDiscipline);

/// The agent of the family `vector:queue`.
static VECTOR_QUEUE: GenericSpace<VectorOuter, QueueDiscipline> =
    GenericSpace::new(VectorOuter, QueueDiscipline);

/// The agent of the family `vector:stack`.
static VECTOR_STACK: GenericSpace<VectorOuter, StackDiscipline> =
    GenericSpace::new(VectorOuter, StackDiscipline);

/// The agent of the family `vector:set`.
static VECTOR_SET: GenericSpace<VectorOuter, SetDiscipline> =
    GenericSpace::new(VectorOuter, SetDiscipline);

/// The agent of the family `vector:cell`.
static VECTOR_CELL: GenericSpace<VectorOuter, CellDiscipline> =
    GenericSpace::new(VectorOuter, CellDiscipline);

/// The agent of the family `vector:priorityqueue`.
static VECTOR_PRIORITY_QUEUE: GenericSpace<VectorOuter, PriorityQueueDiscipline> =
    GenericSpace::new(VectorOuter, PriorityQueueDiscipline);

/// The agent of the family `pathmap:bag` (P5e).
static PATHMAP_BAG: GenericSpace<PathMapOuter, BagDiscipline> =
    GenericSpace::new(PathMapOuter, BagDiscipline);

/// The agent of the family `pathmap:queue` (P5e).
static PATHMAP_QUEUE: GenericSpace<PathMapOuter, QueueDiscipline> =
    GenericSpace::new(PathMapOuter, QueueDiscipline);

/// The agent of the family `pathmap:stack` (P5e).
static PATHMAP_STACK: GenericSpace<PathMapOuter, StackDiscipline> =
    GenericSpace::new(PathMapOuter, StackDiscipline);

/// The agent of the family `pathmap:set` (P5e).
static PATHMAP_SET: GenericSpace<PathMapOuter, SetDiscipline> =
    GenericSpace::new(PathMapOuter, SetDiscipline);

/// The agent of the family `pathmap:cell` (P5e).
static PATHMAP_CELL: GenericSpace<PathMapOuter, CellDiscipline> =
    GenericSpace::new(PathMapOuter, CellDiscipline);

/// The agent of the family `pathmap:priorityqueue` (P5e).
static PATHMAP_PRIORITY_QUEUE: GenericSpace<PathMapOuter, PriorityQueueDiscipline> =
    GenericSpace::new(PathMapOuter, PriorityQueueDiscipline);

/// The agent of the family `hashmap:vectordb` (P6).
static HASHMAP_VECTORDB: GenericSpace<HashMapOuter, VectorDbDiscipline> =
    GenericSpace::new(HashMapOuter, VectorDbDiscipline);

/// The agent of the family `vector:vectordb` (P6).
static VECTOR_VECTORDB: GenericSpace<VectorOuter, VectorDbDiscipline> =
    GenericSpace::new(VectorOuter, VectorDbDiscipline);

/// The agent of the family `hashset:bag` (P7).
static HASHSET_BAG: GenericSpace<HashSetOuter, BagDiscipline> =
    GenericSpace::new(HashSetOuter, BagDiscipline);

/// The agent of the family `hashset:queue` (P7).
static HASHSET_QUEUE: GenericSpace<HashSetOuter, QueueDiscipline> =
    GenericSpace::new(HashSetOuter, QueueDiscipline);

/// The agent of the family `hashset:stack` (P7).
static HASHSET_STACK: GenericSpace<HashSetOuter, StackDiscipline> =
    GenericSpace::new(HashSetOuter, StackDiscipline);

/// The agent of the family `hashset:set` (P7).
static HASHSET_SET: GenericSpace<HashSetOuter, SetDiscipline> =
    GenericSpace::new(HashSetOuter, SetDiscipline);

/// The agent of the family `hashset:cell` (P7).
static HASHSET_CELL: GenericSpace<HashSetOuter, CellDiscipline> =
    GenericSpace::new(HashSetOuter, CellDiscipline);

/// The agent of the family `hashset:priorityqueue` (P7).
static HASHSET_PRIORITY_QUEUE: GenericSpace<HashSetOuter, PriorityQueueDiscipline> =
    GenericSpace::new(HashSetOuter, PriorityQueueDiscipline);

/// A wired family of native spaces.
#[derive(Clone, Copy)]
pub struct Family {
    urn: SpaceFactoryUrn,
    factory: SystemChannel,
    agent: &'static dyn FamilySpace,
    send_params: &'static [&'static str],
    query_params: &'static [&'static str],
    constructor: &'static [&'static str],
    required: &'static [&'static str],
    qualifiers: &'static [SpaceQualifier],
    param_rule: fn(&str) -> Option<ParamCheck>,
    /// Added by decision 128 (kind routing): the join window of the discipline of the family.
    window: JoinWindow,
    /// Added by decision 145 (registry seams): the creation rule of the discipline of the family
    /// (`Discipline::check_creation`).
    creation_rule: fn(SpaceQualifier, &BTreeMap<String, Par>) -> Result<(), SpaceError>,
    /// Added by decision 145 (registry seams): the derived entries of the `config` reply, from
    /// the discipline of the family (`Discipline::config_entries`).
    config_entries: fn(NativeSpace, &SpaceConfig) -> Vec<(&'static str, Par)>,
    /// Added by decision 145 (registry seams): the alias URNs of the factory of the family.
    aliases: &'static [&'static str],
}

// Added by decision 127 (kind registry): a family is its URN, as the variant was.
impl PartialEq for Family {
    fn eq(&self, other: &Family) -> bool { self.urn == other.urn }
}

impl Eq for Family {}

impl Hash for Family {
    fn hash<H: Hasher>(&self, state: &mut H) { self.urn.hash(state) }
}

impl fmt::Debug for Family {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "Family({})", self.urn) }
}

// Added by decision 127 (kind registry): the constants keep the names of the old variants.
#[allow(non_upper_case_globals)]
impl Family {
    /// `hashmap:queue` (P4).
    pub const HashMapQueue: Family =
        Family::new(&HASHMAP_QUEUE, HASHMAP_QUEUE_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `hashmap:bag` (P5a).
    pub const HashMapBag: Family =
        Family::new(&HASHMAP_BAG, HASHMAP_BAG_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `hashmap:stack` (P5b).
    pub const HashMapStack: Family =
        Family::new(&HASHMAP_STACK, HASHMAP_STACK_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `hashmap:set` (P5a).
    pub const HashMapSet: Family =
        Family::new(&HASHMAP_SET, HASHMAP_SET_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `hashmap:cell` (P5, F15).
    pub const HashMapCell: Family =
        Family::new(&HASHMAP_CELL, HASHMAP_CELL_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `hashmap:priorityqueue` (P5b, decision 38).
    pub const HashMapPriorityQueue: Family = Family::new(
        &HASHMAP_PRIORITY_QUEUE,
        HASHMAP_PRIORITY_QUEUE_FACTORY,
        PRIORITY_QUEUE_PARAMS,
        NO_PARAMS,
    );
    /// `array:bag` (P5d).
    pub const ArrayBag: Family =
        Family::new(&ARRAY_BAG, ARRAY_BAG_FACTORY, ARRAY_PARAMS, ARRAY_REQUIRED);
    /// `array:queue` (P5d).
    pub const ArrayQueue: Family = Family::new(
        &ARRAY_QUEUE,
        ARRAY_QUEUE_FACTORY,
        ARRAY_PARAMS,
        ARRAY_REQUIRED,
    );
    /// `array:stack` (P5d).
    pub const ArrayStack: Family = Family::new(
        &ARRAY_STACK,
        ARRAY_STACK_FACTORY,
        ARRAY_PARAMS,
        ARRAY_REQUIRED,
    );
    /// `array:set` (P5d).
    pub const ArraySet: Family =
        Family::new(&ARRAY_SET, ARRAY_SET_FACTORY, ARRAY_PARAMS, ARRAY_REQUIRED);
    /// `array:cell` (P5d).
    pub const ArrayCell: Family = Family::new(
        &ARRAY_CELL,
        ARRAY_CELL_FACTORY,
        ARRAY_PARAMS,
        ARRAY_REQUIRED,
    );
    /// `array:priorityqueue` (P5d).
    pub const ArrayPriorityQueue: Family = Family::new(
        &ARRAY_PRIORITY_QUEUE,
        ARRAY_PRIORITY_QUEUE_FACTORY,
        ARRAY_PRIORITY_QUEUE_PARAMS,
        ARRAY_REQUIRED,
    );
    /// `vector:bag` (P5d).
    pub const VectorBag: Family =
        Family::new(&VECTOR_BAG, VECTOR_BAG_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `vector:queue` (P5d).
    pub const VectorQueue: Family =
        Family::new(&VECTOR_QUEUE, VECTOR_QUEUE_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `vector:stack` (P5d).
    pub const VectorStack: Family =
        Family::new(&VECTOR_STACK, VECTOR_STACK_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `vector:set` (P5d).
    pub const VectorSet: Family =
        Family::new(&VECTOR_SET, VECTOR_SET_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `vector:cell` (P5d).
    pub const VectorCell: Family =
        Family::new(&VECTOR_CELL, VECTOR_CELL_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `vector:priorityqueue` (P5d).
    pub const VectorPriorityQueue: Family = Family::new(
        &VECTOR_PRIORITY_QUEUE,
        VECTOR_PRIORITY_QUEUE_FACTORY,
        PRIORITY_QUEUE_PARAMS,
        NO_PARAMS,
    );
    /// `pathmap:bag` (P5e).
    pub const PathMapBag: Family =
        Family::new(&PATHMAP_BAG, PATHMAP_BAG_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `pathmap:queue` (P5e).
    pub const PathMapQueue: Family =
        Family::new(&PATHMAP_QUEUE, PATHMAP_QUEUE_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `pathmap:stack` (P5e).
    pub const PathMapStack: Family =
        Family::new(&PATHMAP_STACK, PATHMAP_STACK_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `pathmap:set` (P5e).
    pub const PathMapSet: Family =
        Family::new(&PATHMAP_SET, PATHMAP_SET_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `pathmap:cell` (P5e).
    pub const PathMapCell: Family =
        Family::new(&PATHMAP_CELL, PATHMAP_CELL_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `pathmap:priorityqueue` (P5e).
    pub const PathMapPriorityQueue: Family = Family::new(
        &PATHMAP_PRIORITY_QUEUE,
        PATHMAP_PRIORITY_QUEUE_FACTORY,
        PRIORITY_QUEUE_PARAMS,
        NO_PARAMS,
    );
    /// `hashmap:vectordb` (P6).
    pub const HashMapVectorDb: Family = Family::new(
        &HASHMAP_VECTORDB,
        HASHMAP_VECTORDB_FACTORY,
        VECTORDB_PARAMS,
        VECTORDB_REQUIRED,
    );
    /// `vector:vectordb` (P6).
    pub const VectorVectorDb: Family = Family::new(
        &VECTOR_VECTORDB,
        VECTOR_VECTORDB_FACTORY,
        VECTORDB_PARAMS,
        VECTORDB_REQUIRED,
    );
    /// `hashset:bag` (P7).
    pub const HashSetBag: Family =
        Family::new(&HASHSET_BAG, HASHSET_BAG_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `hashset:queue` (P7).
    pub const HashSetQueue: Family =
        Family::new(&HASHSET_QUEUE, HASHSET_QUEUE_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `hashset:stack` (P7).
    pub const HashSetStack: Family =
        Family::new(&HASHSET_STACK, HASHSET_STACK_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `hashset:set` (P7).
    pub const HashSetSet: Family =
        Family::new(&HASHSET_SET, HASHSET_SET_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `hashset:cell` (P7).
    pub const HashSetCell: Family =
        Family::new(&HASHSET_CELL, HASHSET_CELL_FACTORY, NO_PARAMS, NO_PARAMS);
    /// `hashset:priorityqueue` (P7).
    pub const HashSetPriorityQueue: Family = Family::new(
        &HASHSET_PRIORITY_QUEUE,
        HASHSET_PRIORITY_QUEUE_FACTORY,
        PRIORITY_QUEUE_PARAMS,
        NO_PARAMS,
    );

    /// The wired families, in dispatch order: `hashmap:queue` first, then ascending family index,
    /// then the PathMap families of P5e, the VectorDB families of P6, and the HashSet families of
    /// P7 last. So the dispatch of each family that a later phase found wired makes the comparisons
    /// that it made before.
    pub const WIRED: [Family; 32] = [
        Family::HashMapQueue,
        Family::HashMapBag,
        Family::HashMapStack,
        Family::HashMapSet,
        Family::HashMapCell,
        Family::HashMapPriorityQueue,
        Family::ArrayBag,
        Family::ArrayQueue,
        Family::ArrayStack,
        Family::ArraySet,
        Family::ArrayCell,
        Family::ArrayPriorityQueue,
        Family::VectorBag,
        Family::VectorQueue,
        Family::VectorStack,
        Family::VectorSet,
        Family::VectorCell,
        Family::VectorPriorityQueue,
        Family::PathMapBag,
        Family::PathMapQueue,
        Family::PathMapStack,
        Family::PathMapSet,
        Family::PathMapCell,
        Family::PathMapPriorityQueue,
        Family::HashMapVectorDb,
        Family::VectorVectorDb,
        Family::HashSetBag,
        Family::HashSetQueue,
        Family::HashSetStack,
        Family::HashSetSet,
        Family::HashSetCell,
        Family::HashSetPriorityQueue,
    ];

    /// Added by decision 127 (kind registry): the family of `agent` with the factory `factory`,
    /// the constructor schema `constructor` and the required params `required`. The names, the
    /// send and query params, the qualifiers, the param rules and the join window come from `S`
    /// and `D`.
    /// Changed by decision 145 (registry seams): the creation rule and the derived config entries
    /// come from `D` too. The family starts with no alias ([`Family::aliased`]).
    pub const fn new<S: OuterStore, D: Discipline>(
        agent: &'static GenericSpace<S, D>,
        factory: SystemChannel,
        constructor: &'static [&'static str],
        required: &'static [&'static str],
    ) -> Family {
        Family {
            urn: SpaceFactoryUrn {
                outer: SpaceOuter::named(S::NAME),
                inner: SpaceInner::named(D::NAME),
            },
            factory,
            agent,
            send_params: D::SEND_PARAMS,
            query_params: D::QUERY_PARAMS,
            constructor,
            required,
            qualifiers: S::QUALIFIERS,
            param_rule: family_param_rule::<S, D>,
            // Added by decision 128 (kind routing): the window of the discipline.
            window: D::JOIN_WINDOW,
            // Added by decision 145 (registry seams): the creation rule and the derived config
            // entries of the discipline, and no alias.
            creation_rule: D::check_creation,
            config_entries: D::config_entries,
            aliases: &[],
        }
    }

    /// Added by decision 145 (registry seams): this family with the alias URNs `aliases` of its
    /// factory. The registration gives each alias the factory of the family, as a FIPS alias has
    /// the factory of its family (`urn::registered_kind_aliases`). An alias must start with the
    /// prefix of the space URNs, and it must repeat no URN (`check_space_kinds`).
    pub const fn aliased(self, aliases: &'static [&'static str]) -> Family {
        Family { aliases, ..self }
    }

    /// Added by decision 145 (registry seams): the factory channel of the kind family of `S` and
    /// `D` with the op `op`. Its URN is `rho:space:<S::NAME>:<D::NAME>`, the text of the URN of
    /// the family, so a kind writes no URN literal. Its arity is 2, for `(ret, ctor)`. The text
    /// is built at compile time. Names that do not fit its buffer of `FAMILY_URN_ROOM` bytes fail
    /// the const evaluation, so the build of the kind stops.
    pub const fn channel<S: OuterStore, D: Discipline>(op: u8) -> SystemChannel {
        SystemChannel {
            urn: FamilyUrn::<S, D>::TEXT,
            op,
            arity: 2,
        }
    }

    /// The family of the factory URN `urn`, or `None` when it is not wired.
    pub fn of_urn(urn: SpaceFactoryUrn) -> Option<&'static Family> {
        Family::registered().find(|family| family.urn == urn)
    }

    /// The family that `config` names, or `None` when it is not registered.
    pub fn of_config(config: &SpaceConfig) -> Option<&'static Family> {
        Family::registered().find(|family| family.is_named_by(config))
    }

    /// True when `config` names this family.
    fn is_named_by(&self, config: &SpaceConfig) -> bool {
        config.is_family(self.urn.outer.as_str(), self.urn.inner.as_str())
    }

    /// The agent of this family.
    pub fn agent(&self) -> &'static dyn FamilySpace { self.agent }

    /// The named params of a send to a collection of this family: the schema of its discipline.
    pub fn send_params(&self) -> &'static [&'static str] { self.send_params }

    /// The named query params of a receive on a collection of this family.
    pub fn query_params(&self) -> &'static [&'static str] { self.query_params }

    /// Added by decision 127 (kind registry): the URN of this family.
    pub fn urn(&self) -> SpaceFactoryUrn { self.urn }

    /// Added by decision 127 (kind registry): the factory system channel of this family.
    pub fn factory(&self) -> SystemChannel { self.factory }

    /// Added by decision 127 (kind registry): the named params of the factory of this family, in
    /// bytewise order.
    pub fn constructor_schema(&self) -> &'static [&'static str] { self.constructor }

    /// Added by decision 127 (kind registry): the named params that the factory of this family
    /// requires.
    pub fn required_params(&self) -> &'static [&'static str] { self.required }

    /// Added by decision 127 (kind registry): true when a space of this family can have the
    /// qualifier `qualifier`.
    pub fn supports_qualifier(&self, qualifier: SpaceQualifier) -> bool {
        self.qualifiers.contains(&qualifier)
    }

    /// Added by decision 127 (kind registry): the value rule of the constructor param `key` of
    /// this family, or `None` for a key without a rule. Changed by decision 145 (registry seams):
    /// the discipline and the store of the family hold each rule, and no built-in table stands
    /// behind them.
    pub fn param_rule(&self, key: &str) -> Option<ParamCheck> { (self.param_rule)(key) }

    /// Added by decision 128 (kind routing): the join window of the discipline of the family.
    pub fn window(&self) -> JoinWindow { self.window }

    /// Added by decision 145 (registry seams): the creation rule of this family, which is gate 9
    /// of the constructor. The discipline of the family checks the qualifier `qualifier` with the
    /// canonical params `params` (`Discipline::check_creation`).
    pub fn check_creation(
        &self,
        qualifier: SpaceQualifier,
        params: &BTreeMap<String, Par>,
    ) -> Result<(), SpaceError> {
        (self.creation_rule)(qualifier, params)
    }

    /// Added by decision 145 (registry seams): the derived entries of the `config` reply of the
    /// space `space` of this family with the config `config` (`Discipline::config_entries`).
    pub fn config_entries(
        &self,
        space: NativeSpace,
        config: &SpaceConfig,
    ) -> Vec<(&'static str, Par)> {
        (self.config_entries)(space, config)
    }

    /// Added by decision 145 (registry seams): the alias URNs of the factory of this family, in
    /// their declared order. A built-in family has none, because the FIPS aliases keep their rows
    /// (`urn::P5_ALIAS_ROWS`).
    pub fn aliases(&self) -> &'static [&'static str] { self.aliases }

    /// Added by decision 127 (kind registry, ruling D3): the built-in families in the order of
    /// `WIRED`, then the families of the registered kinds.
    pub fn registered() -> impl Iterator<Item = &'static Family> {
        BUILT_IN_FAMILIES.iter().chain(kind_families())
    }
}

/// The named params of a send to a collection of the family `urn`, or `None` when the family is
/// not wired. The queue takes none, so `priority` is an unknown param of a queue.
pub fn send_params(urn: SpaceFactoryUrn) -> Option<&'static [&'static str]> {
    Family::of_urn(urn).map(Family::send_params)
}

/// The named query params of a receive on a collection of the family `urn`, or `None` when the
/// family is not wired.
pub fn query_params(urn: SpaceFactoryUrn) -> Option<&'static [&'static str]> {
    Family::of_urn(urn).map(Family::query_params)
}

/// Added by decision 127 (kind registry): the value rule of the constructor param `key` of the
/// family of `S` and `D`: the rule of the discipline, then the rule of the store.
fn family_param_rule<S: OuterStore, D: Discipline>(key: &str) -> Option<ParamCheck> {
    D::param_rule(key).or_else(|| S::param_rule(key))
}

/// Added by decision 145 (registry seams): the room of the URN text of a kind family, in bytes.
/// The longest built-in URN takes 31 bytes.
const FAMILY_URN_ROOM: usize = 64;

/// Added by decision 145 (registry seams): the bytes of the URN `rho:space:<outer>:<inner>` and
/// their count, for const evaluation. It copies the prefix of the space URNs, `outer`, a colon
/// and `inner` into a buffer of `FAMILY_URN_ROOM` bytes. A text that does not fit indexes the
/// buffer after its end. That fails the const evaluation, so the build of the kind stops.
const fn family_urn_bytes(outer: &str, inner: &str) -> ([u8; FAMILY_URN_ROOM], usize) {
    let parts: [&[u8]; 4] = [
        SPACE_URN_PREFIX.as_bytes(),
        outer.as_bytes(),
        b":",
        inner.as_bytes(),
    ];
    let mut bytes = [0_u8; FAMILY_URN_ROOM];
    let mut count = 0;
    let mut part = 0;
    while part < parts.len() {
        let mut index = 0;
        while index < parts[part].len() {
            bytes[count] = parts[part][index];
            count += 1;
            index += 1;
        }
        part += 1;
    }
    (bytes, count)
}

/// Added by decision 145 (registry seams): the URN text of the family of `S` and `D`, as
/// associated consts. A generic type holds them, because a const fn cannot keep a text that it
/// builds from its type params. The type has no value.
struct FamilyUrn<S, D>(PhantomData<(S, D)>);

impl<S: OuterStore, D: Discipline> FamilyUrn<S, D> {
    /// The buffer with the bytes of the URN, and the count of the filled bytes.
    const BYTES: &'static ([u8; FAMILY_URN_ROOM], usize) = &family_urn_bytes(S::NAME, D::NAME);

    /// The URN text: the filled part of the buffer. The parts of the URN are texts, so the
    /// bytes are UTF-8 and the second arm never runs. That arm gives the empty text, which
    /// `check_space_kinds` refuses as the factory URN of a family.
    const TEXT: &'static str = match core::str::from_utf8(Self::BYTES.0.split_at(Self::BYTES.1).0) {
        Ok(text) => text,
        Err(_) => "",
    };
}

/// Added by decision 127 (kind registry): a kind of reified space: its families, its system
/// processes and the installer of its external services. A kind registers itself with one
/// `#[distributed_slice(SPACE_KINDS)]` static, as an FS handler registers in `FS_HANDLERS`.
pub struct SpaceKind {
    /// The families of the kind.
    pub families: &'static [Family],
    /// The system processes of the kind.
    pub processes: &'static [SpaceProcess],
    /// The installer of the external services of the kind. It takes `is_validator`: a
    /// validator installs the services of the build, and an observer installs the unavailable
    /// services (decision 109).
    pub services: Option<fn(bool)>,
}

/// Added by decision 127 (kind registry): the registered kinds. The built-in families are not
/// here (`BUILT_IN_FAMILIES`), so in production the slice holds the VectorDB services alone.
#[distributed_slice]
pub static SPACE_KINDS: [SpaceKind] = [..];

/// Added by decision 127 (kind registry, ruling D3): the built-in families, in the order of
/// `Family::WIRED`. They stay out of `SPACE_KINDS`, so the linker cannot drop them and the op
/// predicates never scan them.
static BUILT_IN_FAMILIES: &[Family] = &Family::WIRED;

/// Added by decision 127 (kind registry, ruling D3): the families of the registered kinds.
pub fn kind_families() -> impl Iterator<Item = &'static Family> {
    SPACE_KINDS.iter().flat_map(|kind| kind.families.iter())
}

/// Added by decision 127 (kind registry): the system processes of the registered kinds.
pub fn kind_processes() -> impl Iterator<Item = &'static SpaceProcess> {
    SPACE_KINDS.iter().flat_map(|kind| kind.processes.iter())
}

/// Added by decision 127 (kind registry): installs the external services of each registered
/// kind, once, at node start (decision 109).
pub fn install_space_services(is_validator: bool) {
    for install in SPACE_KINDS.iter().filter_map(|kind| kind.services) {
        install(is_validator);
    }
}

/// Added by decision 128 (kind routing): true for a key that the query map of a parked waiter
/// may hold: the positional key `q` or a query param of a registered family with the query
/// window. Without a plug-in these are the 8 keys of the built-in families with that window.
/// Changed by decision 138: the key and the window name no space kind.
pub fn is_policy_key(key: &str) -> bool {
    key == POSITIONAL_QUERY_KEY
        || Family::registered().any(|family| match family.window() {
            JoinWindow::Query => family.query_params().contains(&key),
            _ => false,
        })
}

/// Added by decision 127 (kind registry, ruling Q2): the check of the registry, in the form of
/// the base check of `CONSENSUS_FOLD`. It sorts the entries, checks them and names each broken
/// entry. The URNs of all system channels are unique. The ops of the kind channels are unique
/// and free (ruling D4), so their body refs are unique too. Each family has the factory of its
/// URN. The node runs it once at start (`setup_node_program`), and a broken registry stops the
/// start.
/// Changed by decision 145 (registry seams): the alias URNs of the kind families are among the
/// unique URNs. Each alias starts with the prefix of the space URNs. Each key of the constructor
/// schema of a registered family has a value rule.
pub fn check_space_kinds() -> Result<(), String> { check_kinds(&SPACE_KINDS) }

/// Added by decision 145 (registry seams): the check of `check_space_kinds` over the kinds
/// `kinds` and the built-in families. The kinds come as a slice, so a unit test checks a kind
/// that it does not register.
fn check_kinds(kinds: &[SpaceKind]) -> Result<(), String> {
    let families = || kinds.iter().flat_map(|kind| kind.families.iter());
    let registered = || BUILT_IN_FAMILIES.iter().chain(families());
    let mut channels: Vec<SystemChannel> = families()
        .map(Family::factory)
        .chain(
            kinds
                .iter()
                .flat_map(|kind| kind.processes.iter())
                .map(|process| process.channel),
        )
        .collect();
    channels.sort_by_key(|channel| channel.op);
    let mut urns: Vec<&'static str> = P4_SYSTEM_CHANNELS
        .iter()
        .chain(&P5_SYSTEM_CHANNELS)
        .chain(&P6_SYSTEM_CHANNELS)
        .chain(&P6_PROCESSES)
        .chain(&P7_SYSTEM_CHANNELS)
        .chain(&P8_PROCESSES)
        .chain(&channels)
        .map(|channel| channel.urn)
        // Added by decision 145 (registry seams): the alias URNs of the kind families.
        .chain(families().flat_map(|family| family.aliases().iter().copied()))
        .collect();
    urns.sort_unstable();
    let mut broken = Vec::<String>::new();
    broken.extend(registered().filter_map(|family| {
        let urn = family.urn().to_string();
        match urn == family.factory().urn {
            true => None,
            false => Some(format!(
                "the family {urn} has the factory {}",
                family.factory().urn
            )),
        }
    }));
    broken.extend(
        channels
            .iter()
            .filter_map(|channel| match is_kind_op(channel.op) {
                true => None,
                false => Some(format!(
                    "{} takes the reserved op {:#04x}",
                    channel.urn, channel.op
                )),
            }),
    );
    broken.extend(channels.windows(2).filter_map(|pair| match pair {
        [first, second] if first.op == second.op => Some(format!(
            "{} and {} share the op {:#04x}",
            first.urn, second.urn, first.op
        )),
        _ => None,
    }));
    broken.extend(urns.windows(2).filter_map(|pair| match pair {
        [first, second] if first == second => Some(format!("two channels have the URN {first}")),
        _ => None,
    }));
    // Added by decision 145 (registry seams): an alias of a kind family is a space URN. So a
    // kind binds no URN outside the namespace of the spaces.
    broken.extend(families().flat_map(|family| {
        family
            .aliases()
            .iter()
            .filter_map(move |alias| match alias.starts_with(SPACE_URN_PREFIX) {
                true => None,
                false => Some(format!(
                    "the alias {alias} of the family {} does not start with {SPACE_URN_PREFIX}",
                    family.urn()
                )),
            })
    }));
    // Added by decision 145 (registry seams): each key of a constructor schema has a value
    // rule. So no constructor of a registered family fails for a missing rule.
    broken.extend(registered().flat_map(|family| {
        family
            .constructor_schema()
            .iter()
            .filter_map(move |key| match family.param_rule(key) {
                Some(_) => None,
                None => Some(format!(
                    "the family {} has no value rule for the param {key}",
                    family.urn()
                )),
            })
    }));
    match broken.is_empty() {
        true => Ok(()),
        false => Err(broken.join(", ")),
    }
}

/// Added by decision 128 (kind routing): the outer store of phase A of every keyed operation.
/// It has the routed layout of A5 and the random-tail names of P4, which are the defaults of
/// `OuterStore`. Phase A locks the channels of the routed key before the config names the family
/// (decision 94), so it cannot use the store of the family. No family has this store, so no
/// config names it, and nothing reads its name.
#[derive(Clone, Copy, Debug, Default)]
struct RoutedLayout;

impl OuterStore for RoutedLayout {
    const NAME: &'static str = "routed";
}

/// The space agent of every wired family.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FamilyAgent;

/// Runs the collection operation `op` in the open transaction `opened` with the agent of the
/// family that the config names: the driver of the collection, or the join engine of P5c after
/// the escalation of its locks (`generic::prepare_collection_op`).
async fn dispatch(
    env: &SpaceEnv,
    opened: CollectionTxn,
    op: SpaceOp,
) -> Result<Prepared<SpaceOutcome>, SpaceError> {
    match Family::of_config(&opened.config) {
        Some(family) => prepare_collection_op(family.agent(), env, opened, op).await,
        None => Err(family_unavailable(opened.config)),
    }
}

#[async_trait]
impl SpaceAgent for FamilyAgent {
    async fn prepare_produce(
        &self,
        env: &SpaceEnv,
        op: ProduceOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        let opened = begin_collection(&RoutedLayout, env, op.space, &op.key, &op.channel).await?;
        dispatch(env, opened, SpaceOp::Produce(op)).await
    }

    async fn prepare_consume(
        &self,
        env: &SpaceEnv,
        op: ConsumeOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        let opened = begin_collection(&RoutedLayout, env, op.space, &op.key, &op.channel).await?;
        dispatch(env, opened, SpaceOp::Consume(op)).await
    }

    async fn prepare_settle(
        &self,
        env: &SpaceEnv,
        op: SettleOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        let opened = begin_collection(&RoutedLayout, env, op.space, &op.key, &op.channel).await?;
        dispatch(env, opened, SpaceOp::Settle(op)).await
    }

    /// The join locks the collections of its binds in the routed layout, as every keyed
    /// operation does (A5).
    async fn prepare_join(
        &self,
        env: &SpaceEnv,
        op: JoinOp,
    ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
        let opened = begin_join(&RoutedLayout, env, &op).await?;
        dispatch(env, opened, SpaceOp::Join(op)).await
    }

    async fn allocate(&self, env: &SpaceEnv, op: AllocOp) -> Result<Allocation, SpaceError> {
        let opened = begin_allocation(env, op.space).await?;
        match Family::of_config(&opened.config) {
            Some(family) => family.agent().run_allocate(env, opened, &op),
            None => Err(family_unavailable(opened.config)),
        }
    }

    /// Sends the creation to the agent of the family of the factory. That agent decodes the new
    /// config and checks that it names the family, so a creation whose config names another
    /// family fails with `FamilyUnavailable`.
    async fn prepare_create(
        &self,
        env: &SpaceEnv,
        creation: SpaceCreation,
    ) -> Result<Prepared<()>, SpaceError> {
        match Family::of_urn(creation.family) {
            Some(family) => family.agent().prepare_create(env, creation).await,
            None => Err(SpaceError::FamilyUnavailable {
                outer: creation.family.outer.as_str().to_string(),
                inner: creation.family.inner.as_str().to_string(),
            }),
        }
    }

    async fn read_config(&self, env: &SpaceEnv, space: NativeSpace) -> Result<Par, SpaceError> {
        read_config_map(env, space).await
    }

    async fn charge_first_row(&self, env: &SpaceEnv, op: &SpaceOp) -> Result<(), SpaceError> {
        let opened = begin_operation(&RoutedLayout, env, op).await?;
        match Family::of_config(&opened.config) {
            Some(family) => charge_declared_first_row(family.agent(), env, &opened, op),
            None => Err(family_unavailable(opened.config)),
        }
    }

    async fn charge_first_allocation_row(
        &self,
        env: &SpaceEnv,
        op: &AllocOp,
    ) -> Result<(), SpaceError> {
        let opened = begin_allocation(env, op.space).await?;
        match Family::of_config(&opened.config) {
            Some(family) => family.agent().charge_allocation_first_row(env, op),
            None => Err(family_unavailable(opened.config)),
        }
    }

    /// The random-tail name of the HashMap store. The PathMap store names its private subtrees
    /// the same way, and an Array or a Vector space allocates its index names with
    /// [`SpaceAgent::allocate`] instead (P5d).
    fn gensym(&self, space: NativeSpace, random: &Blake2b512Random) -> Result<Par, SpaceError> {
        RoutedLayout.gensym(space, random)
    }
}

#[cfg(test)]
mod tests {

    // Added by decision 128 (kind routing): the tests of the routed layout and of the window
    // steps.
    use std::collections::BTreeMap;

    // Added by decision 138: the stored record of the fail-closed steps of the query window.
    use models::rhoapi::ListParWithRandom;
    use models::rust::utils::{new_gbool_par, new_gint_par, new_gstring_par};

    use super::*;
    // Added by decision 138: the steps of the query window, read through `Discipline::Window`.
    use crate::rust::interpreter::spaces::disciplines::query::QueryWindow;
    // Added by decision 145 (registry seams): the oracle of the built-in param rules.
    use crate::rust::interpreter::spaces::factory::defaults::ParamRule;
    use crate::rust::interpreter::spaces::namespace::{Durability, SID_LEN};
    use crate::rust::interpreter::spaces::record::WaiterPolicy;
    use crate::rust::interpreter::spaces::types::qualifier::SpaceQualifier;

    fn config(outer: &str, inner: &str) -> SpaceConfig {
        SpaceConfig::new([3; SID_LEN], outer, inner, SpaceQualifier::Default)
    }

    /// Added by decision 145 (registry seams): a store that only the tests of the registry check
    /// use. It has the defaults of `OuterStore`, and no built-in family has it.
    #[derive(Clone, Copy, Debug, Default)]
    struct SeamStore;

    impl OuterStore for SeamStore {
        const NAME: &'static str = "seamstore";
    }

    /// The agent of the test family `seamstore:queue`.
    static SEAM_QUEUE: GenericSpace<SeamStore, QueueDiscipline> =
        GenericSpace::new(SeamStore, QueueDiscipline);

    /// The derived factory channel of the test family, on a free op of the kinds.
    const SEAM_QUEUE_FACTORY: SystemChannel = Family::channel::<SeamStore, QueueDiscipline>(0x40);

    /// The test family, without a param and without an alias.
    const SEAM_FAMILY: Family = Family::new(&SEAM_QUEUE, SEAM_QUEUE_FACTORY, NO_PARAMS, NO_PARAMS);

    /// The result of the registry check over one kind that has the families `families` alone.
    fn check_families(families: &'static [Family]) -> Result<(), String> {
        check_kinds(&[SpaceKind {
            families,
            processes: &[],
            services: None,
        }])
    }

    /// The URN of the family `outer:inner`.
    fn urn(outer: SpaceOuter, inner: SpaceInner) -> SpaceFactoryUrn {
        SpaceFactoryUrn::all()
            .find(|urn| urn.outer == outer && urn.inner == inner)
            .expect("a factory family")
    }

    /// The wired families in dispatch order, with the names of their configs.
    const WIRED_NAMES: [(Family, &str, &str); 32] = [
        (Family::HashMapQueue, "hashmap", "queue"),
        (Family::HashMapBag, "hashmap", "bag"),
        (Family::HashMapStack, "hashmap", "stack"),
        (Family::HashMapSet, "hashmap", "set"),
        (Family::HashMapCell, "hashmap", "cell"),
        (Family::HashMapPriorityQueue, "hashmap", "priorityqueue"),
        (Family::ArrayBag, "array", "bag"),
        (Family::ArrayQueue, "array", "queue"),
        (Family::ArrayStack, "array", "stack"),
        (Family::ArraySet, "array", "set"),
        (Family::ArrayCell, "array", "cell"),
        (Family::ArrayPriorityQueue, "array", "priorityqueue"),
        (Family::VectorBag, "vector", "bag"),
        (Family::VectorQueue, "vector", "queue"),
        (Family::VectorStack, "vector", "stack"),
        (Family::VectorSet, "vector", "set"),
        (Family::VectorCell, "vector", "cell"),
        (Family::VectorPriorityQueue, "vector", "priorityqueue"),
        (Family::PathMapBag, "pathmap", "bag"),
        (Family::PathMapQueue, "pathmap", "queue"),
        (Family::PathMapStack, "pathmap", "stack"),
        (Family::PathMapSet, "pathmap", "set"),
        (Family::PathMapCell, "pathmap", "cell"),
        (Family::PathMapPriorityQueue, "pathmap", "priorityqueue"),
        (Family::HashMapVectorDb, "hashmap", "vectordb"),
        (Family::VectorVectorDb, "vector", "vectordb"),
        (Family::HashSetBag, "hashset", "bag"),
        (Family::HashSetQueue, "hashset", "queue"),
        (Family::HashSetStack, "hashset", "stack"),
        (Family::HashSetSet, "hashset", "set"),
        (Family::HashSetCell, "hashset", "cell"),
        (Family::HashSetPriorityQueue, "hashset", "priorityqueue"),
    ];

    #[test]
    fn space_families_wire_exactly_the_listed_families() {
        assert_eq!(WIRED_NAMES.map(|(family, _, _)| family), Family::WIRED);
        let wired = WIRED_NAMES.map(|(family, outer, inner)| {
            let outer = SpaceOuter::parse(outer).expect("an outer store");
            let inner = SpaceInner::parse(inner).expect("an inner collection");
            (urn(outer, inner), family)
        });
        assert_eq!(wired[0].0, SpaceFactoryUrn::HASHMAP_QUEUE);
        for urn in SpaceFactoryUrn::all() {
            let family = wired
                .iter()
                .find(|(wired_urn, _)| *wired_urn == urn)
                .map(|(_, family)| *family);
            assert_eq!(Family::of_urn(urn).copied(), family, "{urn}");
            assert_eq!(
                send_params(urn),
                family.as_ref().map(Family::send_params),
                "{urn}"
            );
            assert_eq!(
                query_params(urn),
                family.as_ref().map(Family::query_params),
                "{urn}"
            );
        }
        for (family, send, query) in [
            (
                Family::HashMapQueue,
                QueueDiscipline::SEND_PARAMS,
                QueueDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashMapBag,
                BagDiscipline::SEND_PARAMS,
                BagDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashMapStack,
                StackDiscipline::SEND_PARAMS,
                StackDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashMapCell,
                CellDiscipline::SEND_PARAMS,
                CellDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashMapSet,
                SetDiscipline::SEND_PARAMS,
                SetDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashMapPriorityQueue,
                PriorityQueueDiscipline::SEND_PARAMS,
                PriorityQueueDiscipline::QUERY_PARAMS,
            ),
            (
                Family::ArrayBag,
                BagDiscipline::SEND_PARAMS,
                BagDiscipline::QUERY_PARAMS,
            ),
            (
                Family::ArrayQueue,
                QueueDiscipline::SEND_PARAMS,
                QueueDiscipline::QUERY_PARAMS,
            ),
            (
                Family::ArrayStack,
                StackDiscipline::SEND_PARAMS,
                StackDiscipline::QUERY_PARAMS,
            ),
            (
                Family::ArrayCell,
                CellDiscipline::SEND_PARAMS,
                CellDiscipline::QUERY_PARAMS,
            ),
            (
                Family::ArraySet,
                SetDiscipline::SEND_PARAMS,
                SetDiscipline::QUERY_PARAMS,
            ),
            (
                Family::ArrayPriorityQueue,
                PriorityQueueDiscipline::SEND_PARAMS,
                PriorityQueueDiscipline::QUERY_PARAMS,
            ),
            (
                Family::VectorBag,
                BagDiscipline::SEND_PARAMS,
                BagDiscipline::QUERY_PARAMS,
            ),
            (
                Family::VectorQueue,
                QueueDiscipline::SEND_PARAMS,
                QueueDiscipline::QUERY_PARAMS,
            ),
            (
                Family::VectorStack,
                StackDiscipline::SEND_PARAMS,
                StackDiscipline::QUERY_PARAMS,
            ),
            (
                Family::VectorCell,
                CellDiscipline::SEND_PARAMS,
                CellDiscipline::QUERY_PARAMS,
            ),
            (
                Family::VectorSet,
                SetDiscipline::SEND_PARAMS,
                SetDiscipline::QUERY_PARAMS,
            ),
            (
                Family::VectorPriorityQueue,
                PriorityQueueDiscipline::SEND_PARAMS,
                PriorityQueueDiscipline::QUERY_PARAMS,
            ),
            (
                Family::PathMapBag,
                BagDiscipline::SEND_PARAMS,
                BagDiscipline::QUERY_PARAMS,
            ),
            (
                Family::PathMapQueue,
                QueueDiscipline::SEND_PARAMS,
                QueueDiscipline::QUERY_PARAMS,
            ),
            (
                Family::PathMapStack,
                StackDiscipline::SEND_PARAMS,
                StackDiscipline::QUERY_PARAMS,
            ),
            (
                Family::PathMapCell,
                CellDiscipline::SEND_PARAMS,
                CellDiscipline::QUERY_PARAMS,
            ),
            (
                Family::PathMapSet,
                SetDiscipline::SEND_PARAMS,
                SetDiscipline::QUERY_PARAMS,
            ),
            (
                Family::PathMapPriorityQueue,
                PriorityQueueDiscipline::SEND_PARAMS,
                PriorityQueueDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashMapVectorDb,
                VectorDbDiscipline::SEND_PARAMS,
                VectorDbDiscipline::QUERY_PARAMS,
            ),
            (
                Family::VectorVectorDb,
                VectorDbDiscipline::SEND_PARAMS,
                VectorDbDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashSetBag,
                BagDiscipline::SEND_PARAMS,
                BagDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashSetQueue,
                QueueDiscipline::SEND_PARAMS,
                QueueDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashSetStack,
                StackDiscipline::SEND_PARAMS,
                StackDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashSetSet,
                SetDiscipline::SEND_PARAMS,
                SetDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashSetCell,
                CellDiscipline::SEND_PARAMS,
                CellDiscipline::QUERY_PARAMS,
            ),
            (
                Family::HashSetPriorityQueue,
                PriorityQueueDiscipline::SEND_PARAMS,
                PriorityQueueDiscipline::QUERY_PARAMS,
            ),
        ] {
            assert_eq!(family.send_params(), send, "{family:?}");
            assert_eq!(family.query_params(), query, "{family:?}");
        }
    }

    #[test]
    fn space_families_dispatch_by_config() {
        let unwired = [
            ("hashmap", "deque"),
            ("pathmap", "vectordb"),
            ("array", "vectordb"),
            ("hashset", "vectordb"),
        ];
        let mut cases = Vec::with_capacity(WIRED_NAMES.len() + unwired.len());
        for (family, outer, inner) in WIRED_NAMES {
            cases.push((outer, inner, Some(family)));
        }
        for (outer, inner) in unwired {
            cases.push((outer, inner, None));
        }
        for (outer, inner, expected) in cases {
            assert_eq!(
                Family::of_config(&config(outer, inner)).copied(),
                expected,
                "{outer}:{inner}"
            );
        }
    }

    /// Added by decision 127 (kind registry, rulings D2 and D3): without a plug-in, the slice
    /// holds the VectorDB services alone, the registry is the wired families in order, the
    /// registry passes its check, and the registered URNs, ops and body refs are unique.
    #[test]
    fn space_kind_registry_holds_the_wired_families() {
        assert_eq!(SPACE_KINDS.len(), 1);
        assert_eq!(
            Family::registered().copied().collect::<Vec<_>>(),
            Family::WIRED.to_vec()
        );
        assert_eq!((kind_families().count(), kind_processes().count()), (0, 0));
        assert_eq!(check_space_kinds(), Ok(()));
        let mut urns = std::collections::BTreeSet::new();
        let mut ops = std::collections::BTreeSet::new();
        let mut bodies = std::collections::BTreeSet::new();
        let channels = Family::registered()
            .map(Family::factory)
            .chain(kind_processes().map(|process| process.channel));
        for channel in channels {
            assert!(urns.insert(channel.urn), "{}", channel.urn);
            assert!(ops.insert(channel.op), "{}", channel.urn);
            assert!(bodies.insert(channel.body_ref()), "{}", channel.urn);
        }
        for family in Family::registered() {
            assert_eq!(family.factory().urn, family.urn().to_string(), "{family:?}");
            assert_eq!(
                family.urn().family_index(),
                Some(family.factory().op),
                "{family:?}"
            );
            assert_eq!(
                matches!(family.window(), JoinWindow::Lanes),
                family.urn().inner.as_str() == "priorityqueue",
                "{family:?}"
            );
            assert_eq!(
                matches!(family.window(), JoinWindow::Query),
                family.urn().inner.as_str() == "vectordb",
                "{family:?}"
            );
            for qualifier in models::rust::space_factory_urn::SpaceQualifier::ALL {
                assert_eq!(
                    family.supports_qualifier(qualifier),
                    family.urn().supports_qualifier(qualifier),
                    "{family:?} {qualifier}"
                );
            }
            // Changed by decision 145 (registry seams): the store or the discipline of a built-in
            // family holds the rule of each key of its schema.
            for key in family.constructor_schema() {
                assert!(family.param_rule(key).is_some(), "{family:?} {key}");
            }
        }
    }

    /// Added by decision 145 (registry seams): a registered family gives the rule of the built-in
    /// table for each key of its constructor schema. `ParamRule::of` with `ParamRule::canonical`
    /// is the oracle, on accepted and on refused values.
    #[test]
    fn space_family_param_rules_agree_with_the_built_in_table() {
        let counts = [
            i64::MIN,
            -1,
            0,
            1,
            2,
            4096,
            4097,
            1_000_000,
            1_000_001,
            i64::MAX,
        ];
        let flags = [true, false];
        let texts = ["cosine", "chroma", "Cosine", "nope", ""];
        // The samples also hold the empty value and three values with the connective flag.
        let mut samples: Vec<Par> =
            Vec::with_capacity(counts.len() + flags.len() + texts.len() + 4);
        samples.extend(counts.map(|count| new_gint_par(count, Vec::new(), false)));
        samples.extend(flags.map(|flag| new_gbool_par(flag, Vec::new(), false)));
        samples.extend(texts.map(|text| new_gstring_par(text.to_string(), Vec::new(), false)));
        samples.push(Par::default());
        samples.push(Par {
            connective_used: true,
            ..new_gint_par(1, Vec::new(), false)
        });
        samples.push(Par {
            connective_used: true,
            ..new_gbool_par(true, Vec::new(), false)
        });
        samples.push(Par {
            connective_used: true,
            ..new_gstring_par("cosine".to_string(), Vec::new(), false)
        });
        let mut checked = std::collections::BTreeSet::new();
        for family in Family::registered() {
            for key in family.constructor_schema() {
                let rule = family
                    .param_rule(key)
                    .expect("a schema key of a registered family has a rule");
                let oracle = ParamRule::of(key).expect("a param of the built-in table");
                let mut accepted = 0;
                for sample in &samples {
                    let canonical = rule(sample);
                    assert_eq!(canonical, oracle.canonical(sample), "{family:?} {key}");
                    accepted += usize::from(canonical.is_some());
                }
                assert!(
                    0 < accepted && accepted < samples.len(),
                    "{family:?} {key}: the samples hold accepted and refused values"
                );
                checked.insert(*key);
            }
        }
        assert_eq!(checked.into_iter().collect::<Vec<_>>(), [
            "capacity",
            "cyclic",
            "dimensions",
            "metric",
            "mirror",
            "priorities",
            "size",
        ]);
    }

    /// Added by decision 145 (registry seams): the derived factory channel of a store and a
    /// discipline is the channel constant of their built-in family. The families of the priority
    /// queue on `hashmap`, `pathmap` and `hashset` have the longest names. A family with a
    /// derived channel passes the registry check, with an alias in the namespace of the spaces.
    #[test]
    fn space_family_channel_derives_the_urn_of_the_family() {
        assert_eq!(
            Family::channel::<HashMapOuter, QueueDiscipline>(HASHMAP_QUEUE_FACTORY.op),
            HASHMAP_QUEUE_FACTORY
        );
        assert_eq!(
            Family::channel::<HashMapOuter, PriorityQueueDiscipline>(
                HASHMAP_PRIORITY_QUEUE_FACTORY.op
            ),
            HASHMAP_PRIORITY_QUEUE_FACTORY
        );
        assert_eq!(
            Family::channel::<PathMapOuter, PriorityQueueDiscipline>(
                PATHMAP_PRIORITY_QUEUE_FACTORY.op
            ),
            PATHMAP_PRIORITY_QUEUE_FACTORY
        );
        assert_eq!(
            Family::channel::<HashSetOuter, PriorityQueueDiscipline>(
                HASHSET_PRIORITY_QUEUE_FACTORY.op
            ),
            HASHSET_PRIORITY_QUEUE_FACTORY
        );
        assert_eq!(
            Family::channel::<ArrayOuter, BagDiscipline>(ARRAY_BAG_FACTORY.op),
            ARRAY_BAG_FACTORY
        );
        assert_eq!(
            Family::channel::<VectorOuter, VectorDbDiscipline>(VECTOR_VECTORDB_FACTORY.op),
            VECTOR_VECTORDB_FACTORY
        );
        let longest = Family::registered()
            .map(|family| family.factory().urn.len())
            .max();
        assert_eq!(longest, Some(HASHMAP_PRIORITY_QUEUE_FACTORY.urn.len()));
        assert!(longest < Some(FAMILY_URN_ROOM));
        assert_eq!(SEAM_QUEUE_FACTORY, SystemChannel {
            urn: "rho:space:seamstore:queue",
            op: 0x40,
            arity: 2,
        });
        assert_eq!(SEAM_QUEUE_FACTORY.urn, SEAM_FAMILY.urn().to_string());
        assert!(SEAM_FAMILY.aliases().is_empty());
        assert!(Family::WIRED
            .iter()
            .all(|family| family.aliases().is_empty()));
        const ALIASED: &[Family] = &[SEAM_FAMILY.aliased(&["rho:space:SeamSpace"])];
        assert_eq!(ALIASED[0].aliases(), ["rho:space:SeamSpace"]);
        assert_eq!(ALIASED[0], SEAM_FAMILY);
        assert_eq!(check_families(&[SEAM_FAMILY]), Ok(()));
        assert_eq!(check_families(ALIASED), Ok(()));
    }

    /// Added by decision 145 (registry seams): the registry check names an alias of a kind
    /// family that repeats a URN. The repeated URN is a factory URN, a FIPS alias or another
    /// alias.
    #[test]
    fn space_kind_check_names_an_alias_that_repeats_a_urn() {
        const REPEATS_A_FACTORY: &[Family] = &[SEAM_FAMILY.aliased(&["rho:space:hashmap:queue"])];
        const REPEATS_ITS_FAMILY: &[Family] =
            &[SEAM_FAMILY.aliased(&["rho:space:seamstore:queue"])];
        const REPEATS_A_FIPS_ALIAS: &[Family] =
            &[SEAM_FAMILY.aliased(&["rho:space:HashMapBagSpace"])];
        const REPEATS_AN_ALIAS: &[Family] =
            &[SEAM_FAMILY.aliased(&["rho:space:SeamSpace", "rho:space:SeamSpace"])];
        for (families, urn) in [
            (REPEATS_A_FACTORY, "rho:space:hashmap:queue"),
            (REPEATS_ITS_FAMILY, "rho:space:seamstore:queue"),
            (REPEATS_A_FIPS_ALIAS, "rho:space:HashMapBagSpace"),
            (REPEATS_AN_ALIAS, "rho:space:SeamSpace"),
        ] {
            assert_eq!(
                check_families(families),
                Err(format!("two channels have the URN {urn}")),
                "{urn}"
            );
        }
    }

    /// Added by decision 145 (registry seams): the registry check names an alias of a kind
    /// family outside the namespace of the spaces. Such an alias does not start with the prefix
    /// of the space URNs.
    #[test]
    fn space_kind_check_names_an_alias_outside_the_space_urns() {
        const OUTSIDE: &[Family] = &[SEAM_FAMILY.aliased(&["rho:io:seam", "rho:space:SeamSpace"])];
        assert_eq!(
            check_families(OUTSIDE),
            Err(
                "the alias rho:io:seam of the family rho:space:seamstore:queue does not start \
                 with rho:space:"
                    .to_string()
            )
        );
    }

    /// Added by decision 145 (registry seams): the registry check names a family whose
    /// constructor schema holds a key without a value rule.
    #[test]
    fn space_kind_check_names_a_schema_key_without_a_rule() {
        const UNRULED: &[Family] = &[Family::new(
            &SEAM_QUEUE,
            SEAM_QUEUE_FACTORY,
            &["depth"],
            NO_PARAMS,
        )];
        assert_eq!(
            check_families(UNRULED),
            Err(
                "the family rho:space:seamstore:queue has no value rule for the param depth"
                    .to_string()
            )
        );
    }

    /// Added by decision 128 (kind routing): the policy keys of the registry are the 8 keys that
    /// `record::VDB_QUERY_KEYS` listed.
    #[test]
    fn space_policy_keys_are_the_query_keys_of_the_vectordb_families() {
        const VDB_QUERY_KEYS: [&str; 8] = [
            "ids",
            "k",
            "metric",
            "q",
            "radius",
            "results",
            "scores",
            "threshold",
        ];
        let mut keys: Vec<&str> = Family::registered()
            .flat_map(|family| family.query_params().iter().copied())
            .collect();
        keys.extend([
            "q",
            "priority",
            "score",
            "tensors",
            "precision",
            "embedding",
            "",
        ]);
        for key in keys {
            assert_eq!(is_policy_key(key), VDB_QUERY_KEYS.contains(&key), "{key}");
        }
    }

    /// Added by decision 128 (kind routing): phase A and the HashMap store keep one layout. The
    /// unit tests of the HashMap store pin the bytes of that layout.
    #[test]
    fn space_family_agent_opens_the_routed_layout() {
        let space = NativeSpace {
            sid: [5; SID_LEN],
            durability: Durability::Durable,
        };
        let channel = new_gstring_par("rrs-128-routed".to_string(), Vec::new(), false);
        let key = RoutedLayout
            .key(&channel)
            .expect("a string channel has a routed key");
        assert_eq!(HashMapOuter.key(&channel), Ok(key.clone()));
        assert_eq!(
            RoutedLayout.data_channel(space, &key),
            HashMapOuter.data_channel(space, &key)
        );
        assert_eq!(
            RoutedLayout.counter_channel(space, &key),
            HashMapOuter.counter_channel(space, &key)
        );
        let random = Blake2b512Random::create_from_bytes(&[1, 2, 8]);
        assert_eq!(
            RoutedLayout.gensym(space, &random),
            HashMapOuter.gensym(space, &random)
        );
    }

    /// Added by decision 128 (kind routing): a discipline without a window keeps the defaults of
    /// the window steps, and they fail closed. Changed by decision 138: the steps of the query
    /// window are those of `NoQueryWindow`, read through `Discipline::Window`. A stored record
    /// fails closed in `payload` and in `record_ord`.
    #[test]
    fn space_window_steps_fail_closed_by_default() {
        assert_eq!(
            <QueueDiscipline as Discipline>::Window::config(&config("hashmap", "queue")),
            Err(SpaceError::Inconsistent(
                "the discipline has no query window"
            ))
        );
        assert_eq!(
            QueueDiscipline::send_level(&BTreeMap::<String, Par>::new()),
            Err(SpaceError::Inconsistent(
                "the discipline has no lanes window"
            ))
        );
        assert_eq!(
            QueueDiscipline::receive_lane(&None),
            Err(SpaceError::Inconsistent(
                "the discipline has no lanes window"
            ))
        );
        assert_eq!(
            <QueueDiscipline as Discipline>::Window::policy_of_query(None),
            WaiterPolicy::None
        );
        assert_eq!(
            <QueueDiscipline as Discipline>::Window::payload(&ListParWithRandom::default()),
            Err(SpaceError::Inconsistent(
                "the discipline has no query window"
            ))
        );
        assert_eq!(
            <QueueDiscipline as Discipline>::Window::record_ord(&ListParWithRandom::default()),
            Err(SpaceError::Inconsistent(
                "the discipline has no query window"
            ))
        );
    }

    /// Added by decision 152 (fail-closed tests): the registry check names a factory channel with
    /// another URN than its family. This is fault 1 of rule RG-1. The channel keeps the free op
    /// of `SEAM_QUEUE_FACTORY`, and no other channel has its URN. So the check gives this entry
    /// alone. The control is the assertion `check_families(&[SEAM_FAMILY]) == Ok(())` of the test
    /// `space_family_channel_derives_the_urn_of_the_family`.
    #[test]
    fn space_kind_check_names_a_factory_with_another_urn() {
        const OTHER_URN: &[Family] = &[Family::new(
            &SEAM_QUEUE,
            SystemChannel {
                urn: "rho:space:seamstore:other",
                ..SEAM_QUEUE_FACTORY
            },
            NO_PARAMS,
            NO_PARAMS,
        )];
        assert_eq!(
            check_families(OTHER_URN),
            Err(
                "the family rho:space:seamstore:queue has the factory rho:space:seamstore:other"
                    .to_string()
            )
        );
    }

    /// Added by decision 152 (fail-closed tests): the test family with its derived factory channel
    /// on the op `op`.
    const fn seam_family_on(op: u8) -> Family {
        Family::new(
            &SEAM_QUEUE,
            Family::channel::<SeamStore, QueueDiscipline>(op),
            NO_PARAMS,
            NO_PARAMS,
        )
    }

    /// Added by decision 152 (fail-closed tests): the registry check names a factory channel on a
    /// reserved op byte. This is fault 2 of rule RG-1. The cases take one op of each reserved
    /// range: the built-in channels, the handle ops, the markers and the agent tag. Each case
    /// gives one entry, which shows the op as `0x` and two hex digits in lower case. The control
    /// is the assertion `check_families(&[SEAM_FAMILY]) == Ok(())` of the test
    /// `space_family_channel_derives_the_urn_of_the_family`.
    #[test]
    fn space_kind_check_names_a_reserved_op() {
        const BUILT_IN: &[Family] = &[seam_family_on(0x25)];
        const HANDLE: &[Family] = &[seam_family_on(0x30)];
        const MARKER: &[Family] = &[seam_family_on(0xD0)];
        const AGENT: &[Family] = &[seam_family_on(0xFF)];
        for (families, op) in [
            (BUILT_IN, "0x25"),
            (HANDLE, "0x30"),
            (MARKER, "0xd0"),
            (AGENT, "0xff"),
        ] {
            assert_eq!(
                check_families(families),
                Err(format!(
                    "rho:space:seamstore:queue takes the reserved op {op}"
                )),
                "{op}"
            );
        }
    }

    /// Added by decision 152 (fail-closed tests): the agent of the second test family,
    /// `seamstore:stack`.
    static SEAM_STACK: GenericSpace<SeamStore, StackDiscipline> =
        GenericSpace::new(SeamStore, StackDiscipline);

    /// Added by decision 152 (fail-closed tests): the derived factory channel of the second test
    /// family. It takes the op of `SEAM_QUEUE_FACTORY`.
    const SEAM_STACK_FACTORY: SystemChannel =
        Family::channel::<SeamStore, StackDiscipline>(SEAM_QUEUE_FACTORY.op);

    /// Added by decision 152 (fail-closed tests): the registry check names two channels of one
    /// kind that share an op byte. This is fault 3 of rule RG-1. The second family has a URN of
    /// its own, so the check gives this entry alone. The sort of the channels is stable, so the
    /// entry names the two URNs in the order of the families. The control is the assertion
    /// `check_families(&[SEAM_FAMILY]) == Ok(())` of the test
    /// `space_family_channel_derives_the_urn_of_the_family`.
    #[test]
    fn space_kind_check_names_two_channels_with_one_op() {
        const SHARED_OP: &[Family] = &[
            SEAM_FAMILY,
            Family::new(&SEAM_STACK, SEAM_STACK_FACTORY, NO_PARAMS, NO_PARAMS),
        ];
        assert_eq!(
            check_families(SHARED_OP),
            Err(
                "rho:space:seamstore:queue and rho:space:seamstore:stack share the op 0x40"
                    .to_string()
            )
        );
    }
}
