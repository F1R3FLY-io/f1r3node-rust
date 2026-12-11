//! The Array outer store of the native spaces (P5d, F7, F8 and F11, P5 design v3 A.10).
//!
//! An Array space has `size` names, the `size` param of its config: a `GInt` in `1..=i64::MAX`
//! that the factory requires (F7). The optional `cyclic` param is a `GBool`, and its default is
//! `false`. The space names each collection by an index name `N(sid ‖ u64_be(i))`, and the
//! allocator of the space hands out the indices (`spaces::allocator`):
//!
//! * a fixed Array space allocates the indices `0..size` once each, in order, and an allocation
//!   that does not fit fails with `OutOfNames` and allocates nothing;
//! * a cyclic Array space allocates the indices in order modulo `size`, so it reuses each name
//!   after `size` allocations.
//!
//! A collection of an Array space has the key, the channels and the counter of the HashMap store
//! (A5), so the store delegates them to [`HashMapOuter`]. The disciplines, the counters and the
//! joins of a collection are the ones of the HashMap store. The store accepts only the index names
//! of its own space below its size, and every other channel fails with `NotAnIndexName` before any
//! staging (F8). The storage is lazy: a collection exists from its first operation, and nothing
//! is preallocated.
//!
//! The legacy array store kept its next index in memory, so a restart lost it, and its cyclic
//! allocation raced between parallel branches (D8). This store keeps the next index in the
//! allocator record `A(sid)`, which the creation stages and every allocation consumes and produces
//! again. So the allocator is consensus state, and two branches that allocate from one space race
//! on its record.

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{ListParWithRandom, Par, SealRecordProto};

use super::hashmap::HashMapOuter;
use crate::rust::interpreter::spaces::agent::AllocOp;
use crate::rust::interpreter::spaces::allocator::{self, AllocationRule};
use crate::rust::interpreter::spaces::errors::SpaceError;
// Added by decision 145 (registry seams): the value rules of the two params.
use crate::rust::interpreter::spaces::factory::defaults::{ParamCheck, ParamRule};
/// The config params of an Array space (F7): `size` holds its number of names, and `cyclic`
/// makes it wrap around (default `false`). The constructor schema of the factory owns the names.
pub use crate::rust::interpreter::spaces::factory::defaults::{CYCLIC_PARAM, SIZE_PARAM};
use crate::rust::interpreter::spaces::generic::{AllocCx, OuterStore};
use crate::rust::interpreter::spaces::namespace::{CollectionKey, NativeSpace};
use crate::rust::interpreter::spaces::record;
use crate::rust::interpreter::spaces::types::config::SpaceConfig;

/// The Array outer store.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ArrayOuter;

/// The shape of an Array space, from the params of its config.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ArrayShape {
    /// The number of names of the space, in `1..=i64::MAX`.
    pub size: i64,
    /// True when the space reuses its names modulo `size`.
    pub cyclic: bool,
}

impl ArrayShape {
    /// Decodes the shape from the params of `config`. The factory validates the params when it
    /// creates the space, so a stored config without a positive `GInt` size, or with a `cyclic`
    /// param that is not a `GBool`, is `Inconsistent`.
    pub fn of_config(config: &SpaceConfig) -> Result<ArrayShape, SpaceError> {
        let size = match param(config, SIZE_PARAM) {
            Some(value) => positive_size(value)?,
            None => {
                return Err(SpaceError::Inconsistent(
                    "the config of an Array space has no size",
                ))
            }
        };
        let cyclic = match param(config, CYCLIC_PARAM) {
            Some(value) => cyclic_flag(value)?,
            None => false,
        };
        Ok(ArrayShape { size, cyclic })
    }

    /// The allocation rule of the shape: modulo `size` for a cyclic space, and at most `size`
    /// names for a fixed space.
    pub fn rule(self) -> AllocationRule {
        match self.cyclic {
            true => AllocationRule::Cyclic { size: self.size },
            false => AllocationRule::Fixed { size: self.size },
        }
    }
}

/// The value of the param `key` of `config`, or `None`.
fn param<'c>(config: &'c SpaceConfig, key: &str) -> Option<&'c Par> { config.params.get(key) }

/// The size in the param value `value`: exactly one `GInt` of at least 1, without a connective.
fn positive_size(value: &Par) -> Result<i64, SpaceError> {
    match (record::sole_expr(value), value.connective_used) {
        (Some(ExprInstance::GInt(size)), false) if *size >= 1 => Ok(*size),
        _ => Err(SpaceError::Inconsistent(
            "the size of an Array space is not a positive integer",
        )),
    }
}

/// The flag in the param value `value`: exactly one `GBool`, without a connective.
fn cyclic_flag(value: &Par) -> Result<bool, SpaceError> {
    match (record::sole_expr(value), value.connective_used) {
        (Some(ExprInstance::GBool(cyclic)), false) => Ok(*cyclic),
        _ => Err(SpaceError::Inconsistent(
            "the cyclic flag of an Array space is not a Boolean",
        )),
    }
}

/// Added by decision 145 (registry seams): the value rule of the constructor param `size`, from
/// the rule table (`ParamRule::Size`).
fn size_rule(value: &Par) -> Option<Par> { ParamRule::Size.canonical(value) }

/// Added by decision 145 (registry seams): the value rule of the constructor param `cyclic`,
/// from the rule table (`ParamRule::Cyclic`).
fn cyclic_rule(value: &Par) -> Option<Par> { ParamRule::Cyclic.canonical(value) }

impl OuterStore for ArrayOuter {
    const NAME: &'static str = "array";
    const ALLOCATOR: bool = true;

    /// Added by decision 145 (registry seams): the Array store brings the value rules of its
    /// params `size` and `cyclic` (F7). The shared constructor then names no param of the store.
    fn param_rule(key: &str) -> Option<ParamCheck> {
        match key {
            SIZE_PARAM => Some(size_rule),
            CYCLIC_PARAM => Some(cyclic_rule),
            _ => None,
        }
    }

    /// The key of the HashMap store (A5).
    fn key(&self, channel: &Par) -> Result<CollectionKey, SpaceError> { HashMapOuter.key(channel) }

    /// Accepts `channel` only when it is an index name of this space with an index below the
    /// size of the space, and otherwise fails with `NotAnIndexName` (F8). The routed key is the
    /// key of `channel`, because routing computes it from the channel, so the store checks the
    /// channel only.
    fn check_key(
        &self,
        config: &SpaceConfig,
        channel: &Par,
        _key: &CollectionKey,
    ) -> Result<(), SpaceError> {
        let index = allocator::index_of_name(config, channel)?;
        let shape = ArrayShape::of_config(config)?;
        allocator::check_below(index, shape.size)
    }

    /// The data channel of the HashMap store (A5).
    fn data_channel(&self, space: NativeSpace, key: &CollectionKey) -> Par {
        HashMapOuter.data_channel(space, key)
    }

    /// The counter channel of the HashMap store (A5).
    fn counter_channel(&self, space: NativeSpace, key: &CollectionKey) -> Par {
        HashMapOuter.counter_channel(space, key)
    }

    /// The allocator `A(sid) = 0` (`allocator::creation_records`).
    fn creation_records(
        &self,
        space: NativeSpace,
        random: &Blake2b512Random,
        seal: Option<&SealRecordProto>,
    ) -> Result<Vec<(Par, ListParWithRandom)>, SpaceError> {
        Ok(allocator::creation_records(space, random, seal))
    }

    /// Checks the shape of `config` before an allocation ([`ArrayShape::of_config`]). A config
    /// without a valid shape is `Inconsistent`, and the allocation commits nothing.
    fn check_allocation(&self, config: &SpaceConfig) -> Result<(), SpaceError> {
        ArrayShape::of_config(config).map(|_| ())
    }

    /// Allocates the names of `op` with the rule of the shape of `config`: modulo the size for a
    /// cyclic space, and at most the size for a fixed space (`allocator::allocate`).
    fn allocate(
        &self,
        cx: &mut AllocCx<'_>,
        config: &SpaceConfig,
        op: &AllocOp,
    ) -> Result<Vec<u64>, SpaceError> {
        let rule = ArrayShape::of_config(config)?.rule();
        allocator::allocate(cx, rule, op)
    }

    /// An Array space allocates its names with an allocation job (`SpaceAgent::allocate`),
    /// which reads and writes its allocator record. This method touches no storage, so it cannot
    /// allocate an index, and a random-tail name would fail the key check of the space. So it
    /// fails closed with `Inconsistent`. The family agent and the handle method `gensym` never
    /// call it for an Array space.
    fn gensym(&self, _space: NativeSpace, _random: &Blake2b512Random) -> Result<Par, SpaceError> {
        Err(SpaceError::Inconsistent(
            "an Array space allocates its names with an allocation job",
        ))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use models::rhoapi::{BindPattern, TaggedContinuation};
    use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter};
    use models::rust::utils::{new_freevar_var, new_gbool_par, new_gint_par, new_gstring_par};
    use rspace_plus_plus::rspace::rspace::RSpace;
    use rspace_plus_plus::rspace::rspace_interface::ISpace;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use rspace_plus_plus::rspace::space_store_handle::{SpaceStoreHandle, SpaceTxnError};

    use super::*;
    use crate::rust::interpreter::accounting::costs::Cost;
    use crate::rust::interpreter::accounting::CostManager;
    use crate::rust::interpreter::matcher::r#match::Matcher;
    use crate::rust::interpreter::reified::charges::JobCharges;
    use crate::rust::interpreter::spaces::agent::{
        Allocated, Allocation, SpaceAgent, SpaceCreation, SpaceEnv,
    };
    use crate::rust::interpreter::spaces::disciplines::queue::QueueDiscipline;
    use crate::rust::interpreter::spaces::generic::{
        begin_allocation, Discipline, FamilySpace, GenericSpace,
    };
    use crate::rust::interpreter::spaces::namespace::{self, Durability, NameTail, SID_LEN};
    // Added by plan v4 errata (V4-19): UT-7 ends the record inside an allocation.
    use crate::rust::interpreter::spaces::test_support::ScriptedReplay;
    use crate::rust::interpreter::spaces::types::qualifier::SpaceQualifier;

    type ParRSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;
    type ArrayQueue = GenericSpace<ArrayOuter, QueueDiscipline>;

    const SPACE: NativeSpace = NativeSpace {
        sid: [6; SID_LEN],
        durability: Durability::Durable,
    };

    fn int(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

    fn string(value: &str) -> Par { new_gstring_par(value.to_string(), Vec::new(), false) }

    fn config_with(params: &[(&str, Par)]) -> SpaceConfig {
        let mut config = SpaceConfig::new(
            SPACE.sid,
            ArrayOuter::NAME,
            QueueDiscipline::NAME,
            SpaceQualifier::Default,
        );
        for (key, value) in params {
            config.params.insert(key.to_string(), value.clone());
        }
        config
    }

    fn array(size: i64, cyclic: bool) -> SpaceConfig {
        config_with(&[
            (SIZE_PARAM, int(size)),
            (CYCLIC_PARAM, new_gbool_par(cyclic, Vec::new(), false)),
        ])
    }

    fn check(config: &SpaceConfig, channel: &Par) -> Result<(), SpaceError> {
        let key = ArrayOuter.key(channel)?;
        ArrayOuter.check_key(config, channel, &key)
    }

    #[test]
    fn space_array_store_shares_the_hashmap_key_and_channels() {
        assert_eq!(ArrayOuter::NAME, SpaceOuter::Array.as_str());
        let channels = [
            allocator::index_name(SPACE, 0),
            allocator::index_name(SPACE, u64::MAX),
            string("a channel"),
        ];
        for channel in &channels {
            let key = ArrayOuter.key(channel).expect("a key");
            assert_eq!(Ok(key.clone()), HashMapOuter.key(channel));
            assert_eq!(
                ArrayOuter.data_channel(SPACE, &key),
                HashMapOuter.data_channel(SPACE, &key)
            );
            assert_eq!(
                ArrayOuter.counter_channel(SPACE, &key),
                HashMapOuter.counter_channel(SPACE, &key)
            );
        }
    }

    #[test]
    fn space_array_shape_decodes_the_size_and_the_cyclic_flag() {
        assert_eq!(
            ArrayShape::of_config(&config_with(&[(SIZE_PARAM, int(3))])),
            Ok(ArrayShape {
                size: 3,
                cyclic: false
            })
        );
        assert_eq!(
            ArrayShape::of_config(&array(5, true)).map(ArrayShape::rule),
            Ok(AllocationRule::Cyclic { size: 5 })
        );
        assert_eq!(
            ArrayShape::of_config(&array(i64::MAX, false)).map(ArrayShape::rule),
            Ok(AllocationRule::Fixed { size: i64::MAX })
        );
        let no_size = SpaceError::Inconsistent("the config of an Array space has no size");
        let bad_size =
            SpaceError::Inconsistent("the size of an Array space is not a positive integer");
        let bad_flag =
            SpaceError::Inconsistent("the cyclic flag of an Array space is not a Boolean");
        let mut flagged = int(3);
        flagged.connective_used = true;
        let mut pair = int(3);
        pair.exprs.extend(int(4).exprs);
        for (params, expected) in [
            (vec![], no_size.clone()),
            (
                vec![(CYCLIC_PARAM, new_gbool_par(true, Vec::new(), false))],
                no_size,
            ),
            (vec![(SIZE_PARAM, int(0))], bad_size.clone()),
            (vec![(SIZE_PARAM, int(-4))], bad_size.clone()),
            (vec![(SIZE_PARAM, string("3"))], bad_size.clone()),
            (vec![(SIZE_PARAM, flagged)], bad_size.clone()),
            (vec![(SIZE_PARAM, pair)], bad_size.clone()),
            (vec![(SIZE_PARAM, Par::default())], bad_size),
            (
                vec![(SIZE_PARAM, int(3)), (CYCLIC_PARAM, int(1))],
                bad_flag.clone(),
            ),
            (
                vec![(SIZE_PARAM, int(3)), (CYCLIC_PARAM, Par::default())],
                bad_flag,
            ),
        ] {
            assert_eq!(
                ArrayShape::of_config(&config_with(&params)),
                Err(expected),
                "{params:?}"
            );
        }
    }

    #[test]
    fn space_array_check_key_accepts_its_index_names_below_its_size() {
        for cyclic in [false, true] {
            let config = array(3, cyclic);
            for index in 0..3 {
                assert_eq!(check(&config, &allocator::index_name(SPACE, index)), Ok(()));
            }
            let other = NativeSpace {
                sid: [7; SID_LEN],
                ..SPACE
            };
            for forged in [
                allocator::index_name(SPACE, 3),
                allocator::index_name(SPACE, u64::MAX),
                allocator::index_name(other, 0),
                namespace::gprivate(namespace::name_id(SPACE, NameTail::Random([6; 32]))),
                string("a channel"),
                int(0),
            ] {
                assert_eq!(
                    check(&config, &forged),
                    Err(SpaceError::NotAnIndexName),
                    "{forged:?}"
                );
            }
        }
        // A channel of the space under a corrupt config fails with the decode of the shape.
        assert_eq!(
            check(&config_with(&[]), &allocator::index_name(SPACE, 0)),
            Err(SpaceError::Inconsistent(
                "the config of an Array space has no size"
            ))
        );
    }

    #[test]
    fn space_array_gensym_fails_closed() {
        let random = Blake2b512Random::create_from_bytes(b"gensym call");
        assert_eq!(
            ArrayOuter.gensym(SPACE, &random),
            Err(SpaceError::Inconsistent(
                "an Array space allocates its names with an allocation job"
            ))
        );
        assert_eq!(
            ArrayQueue::default().gensym(SPACE, &random),
            Err(SpaceError::Inconsistent(
                "an Array space allocates its names with an allocation job"
            ))
        );
    }

    async fn space_env() -> (ParRSpace, SpaceEnv) {
        let mut stores = InMemoryStoreManager::new();
        let space = ParRSpace::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space");
        let env = SpaceEnv {
            store: SpaceStoreHandle::new(space.clone()),
            cost: CostManager::new(Cost::create(1_000_000, "array store test")),
            charges: JobCharges::new(),
            volatile: Default::default(),
            origin: Default::default(),
        };
        (space, env)
    }

    fn creation(config: &SpaceConfig) -> SpaceCreation {
        SpaceCreation {
            space: SPACE,
            config: config.to_par(),
            handle_pattern: BindPattern {
                patterns: Vec::new(),
                remainder: Some(new_freevar_var(0)),
                free_count: 1,
            },
            handle_continuation:
                crate::rust::interpreter::spaces::test_support::handle_continuation(),
            random: Blake2b512Random::create_from_bytes(b"array factory call"),
            stored: None,
            family: SpaceFactoryUrn {
                outer: SpaceOuter::Array,
                inner: SpaceInner::Queue,
            },
        }
    }

    /// Runs the allocation of `count` names with the random state of the job `job`.
    async fn allocate(env: &SpaceEnv, job: u8, count: u64) -> Result<Vec<u64>, SpaceError> {
        let op = AllocOp {
            space: SPACE,
            count,
            random_state: Blake2b512Random::create_from_bytes(&[job]).to_bytes(),
            stored: None,
        };
        match ArrayQueue::default().allocate(env, op).await? {
            Allocation::Indices(prepared) => match prepared.commit().await? {
                Allocated::Names(names) => Ok(names),
                Allocated::Withheld => panic!("play without a meter withholds no name"),
            },
            Allocation::Baseline => panic!("an Array space has an allocator"),
        }
    }

    async fn allocator_value(space: &ParRSpace) -> Vec<i64> {
        space
            .get_data(&allocator::allocator_channel(SPACE))
            .await
            .iter()
            .map(|datum| record::counter_value(&datum.a).expect("an allocator record"))
            .collect()
    }

    #[tokio::test]
    async fn space_array_agent_allocates_fixed_and_cyclic_names() {
        let (space, env) = space_env().await;
        ArrayQueue::default()
            .prepare_create(&env, creation(&array(3, false)))
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        assert_eq!(
            space.take_event_log().await.len(),
            4,
            "the config, the space counter, the allocator and the handle"
        );
        assert_eq!(allocator_value(&space).await, vec![0]);
        assert_eq!(allocate(&env, 1, 2).await, Ok(vec![0, 1]));
        assert_eq!(
            space.take_event_log().await.len(),
            5,
            "the anchor and its COMM, the take and its COMM, and the put (rule R0)"
        );
        assert_eq!(allocate(&env, 2, 2).await, Err(SpaceError::OutOfNames));
        assert_eq!(
            space.take_event_log().await.len(),
            2,
            "the failed allocation commits its anchor and allocates nothing (rule R6)"
        );
        assert_eq!(allocator_value(&space).await, vec![2]);
        assert_eq!(allocate(&env, 3, 1).await, Ok(vec![2]));
        assert_eq!(allocate(&env, 4, 1).await, Err(SpaceError::OutOfNames));
        assert_eq!(allocator_value(&space).await, vec![3]);

        let (space, env) = space_env().await;
        ArrayQueue::default()
            .prepare_create(&env, creation(&array(3, true)))
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        assert_eq!(allocate(&env, 1, 2).await, Ok(vec![0, 1]));
        assert_eq!(allocate(&env, 2, 2).await, Ok(vec![2, 0]));
        assert_eq!(allocate(&env, 3, 4).await, Ok(vec![1, 2, 0, 1]));
        assert_eq!(allocator_value(&space).await, vec![2]);
    }

    /// Added by plan v4 errata (V4-19, rules CR-6 and CR-32): UT-7. A record end inside an
    /// allocation, after the followed anchor and take of the allocator, ends the staging. The
    /// transaction commits the anchor and the take, and the allocation then fails with the
    /// staging error, so it returns no index whose put did not commit.
    #[tokio::test]
    async fn space_array_allocation_record_end_commits_the_take() {
        let (space, env) = space_env().await;
        ArrayQueue::default()
            .prepare_create(&env, creation(&array(3, false)))
            .await
            .expect("the creation stages")
            .commit()
            .await
            .expect("the creation commits");
        space.take_event_log().await;
        let mut opened = begin_allocation(&env, SPACE)
            .await
            .expect("the allocation opens");
        opened.txn = Box::new(ScriptedReplay {
            inner: opened.txn,
            comms: None,
            stages: Some(2),
            // Added by decision 102 (plan v4 C5.3): no per-source rows.
            rows: Vec::new(),
        });
        let op = AllocOp {
            space: SPACE,
            count: 2,
            random_state: Blake2b512Random::create_from_bytes(&[1]).to_bytes(),
            stored: None,
        };
        let allocated = match ArrayQueue::default()
            .run_allocate(&env, opened, &op)
            .expect("the allocation stages its prefix")
        {
            Allocation::Indices(prepared) => prepared.commit().await,
            Allocation::Baseline => panic!("an Array space has an allocator"),
        };
        assert_eq!(
            allocated,
            Err(SpaceError::Substrate(SpaceTxnError::RecordEnded))
        );
        assert_eq!(
            space.take_event_log().await.len(),
            4,
            "the anchor and the take of the allocator, each with its COMM"
        );
        assert!(
            allocator_value(&space).await.is_empty(),
            "the put of the next value did not stage"
        );
    }
}
