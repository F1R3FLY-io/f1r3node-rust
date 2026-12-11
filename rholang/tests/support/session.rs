//! A session over one play runtime, as the P4 queue suite runs deploys (`reified_queue.rs`), for
//! a space of any family.
//!
//! A deploy runs as Casper runs a user deploy (`process_deploy`): a soft checkpoint, the
//! evaluation, the event log, and a revert of the soft checkpoint when the deploy fails. A deploy
//! that succeeds is checkpointed, as a block is, so the next deploy starts at its root.
//!
//! Rigged replay certifies each deploy from its pre-state, as a validator replays it
//! ([`super::certify`]). Replay must give the error codes and the cost of play, and it must use
//! each COMM event of the log. It must also reach the root that play settles at. A failed deploy
//! settles at its pre-state root.
//!
//! The setup deploy creates a space with a factory and two names of it, and later deploys read
//! the handle and the names from the store with peeks ([`with_space`]). The readers decode the
//! records, the parked continuations and the counters of the collection of a name in a
//! HashMap-keyed space.
//

use std::collections::{BTreeMap, BTreeSet, HashMap};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use models::rust::utils::new_gstring_par;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::reified::scope::{classify_space_ref, SpaceRef};
use rholang::rust::interpreter::rho_runtime::{RhoHistoryRepository, RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::spaces::namespace::{
    self, CollectionKey, NativeSpace, REIFIED_TAG,
};
use rholang::rust::interpreter::spaces::record;
use rholang::rust::interpreter::system_processes::Definition;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::hash;
use rspace_plus_plus::rspace::internal::{Datum, WaitingContinuation};
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent, Produce};

use super::certify::{
    assert_certified, fresh_runtimes_with, initial_phlo, play_runtime, Certification, PlaySpace,
    Validator, AMPLE_LIMIT,
};

/// The phlo limit of a deploy.
pub const PHLO: u64 = AMPLE_LIMIT;

/// The source of a deploy that creates a space with the factory `urn`, called with the
/// constructor arguments `ctor` (Rholang source, for example `"default"`), and two names of it.
/// The handle goes to `@"rrs-handle"` and the names go to `@"rrs-names"`.
pub fn setup_source(urn: &str, ctor: &str) -> String {
    format!(
        r#"
new factory(`{urn}`) in {{
  for (space <- factory!?({ctor})) {{
    @"rrs-handle"!(*space) |
    for (a <- space!?("gensym")) {{
      for (b <- space!?("gensym")) {{
        @"rrs-names"!(*a, *b)
      }}
    }}
  }}
}}
"#
    )
}

/// `body` with the handle of the setup space bound to `space` and its names bound to `a` and
/// `b`.
pub fn with_space(body: &str) -> String {
    format!("for (space <<- @\"rrs-handle\") {{ for (a, b <<- @\"rrs-names\") {{\n{body}\n}} }}")
}

/// The URI of an injected name.
pub fn injected(name: &str) -> String { format!("rho:rrs:test:{name}") }

/// The names that a deploy injects, by URI.
pub type Injections = HashMap<String, Par>;

/// Added by decision 90: a runtime binds only the bitmask tag URI
/// (`rho:system:bitmaskMergeableTag`). So a test that names an IntegerAdd channel injects the
/// IntegerAdd tag of `NonNegativeNumber.rho` through this test-only URI.
pub const INTEGER_ADD_TAG_URI: &str = "rho:test:integerAddMergeableTag";

/// Added by decision 90: the injection of [`INTEGER_ADD_TAG_URI`], bound to dev's IntegerAdd tag.
pub fn integer_add_tag() -> Injections {
    HashMap::from([(
        INTEGER_ADD_TAG_URI.to_owned(),
        rholang::rust::interpreter::merging::mergeable_tags::non_negative_mergeable_tag_name(),
    )])
}

/// One deploy: its result, its event log, and the space-scoped channels with data that it left
/// in the store before the revert of a failed deploy.
pub struct Deploy {
    pub result: EvaluateResult,
    pub log: Vec<Event>,
    pub residue: BTreeSet<Vec<u8>>,
}

impl Deploy {
    /// The error codes of the deploy, in error order.
    pub fn codes(&self) -> Vec<String> { error_codes(&self.result.errors) }
}

/// The codes of `errors`: the code of a Reified error, and the debug text of any other error.
pub fn error_codes(errors: &[InterpreterError]) -> Vec<String> {
    let mut codes = Vec::with_capacity(errors.len());
    for error in errors {
        push_codes(error, &mut codes);
    }
    codes
}

/// Added by decision 164: the codes of `errors` as a multiset, in sorted order. Replay must give
/// these codes of play. `inj` awaits the fired bodies of a deploy in the order in which they
/// register. `spawn_deferred_dispatch` starts the task of a body before it registers the body.
/// So a body that a fired body fires can register first, and a race sets the order of the
/// errors. Casper compares only the failure and the cost of a deploy.
pub fn error_code_multiset(errors: &[InterpreterError]) -> Vec<String> {
    let mut codes = error_codes(errors);
    codes.sort_unstable();
    codes
}

/// Changed by the base change to ca-canary (cost mapping C1.6): a space error arrives as a
/// `ReduceError`, and `Inconsistent` arrives as a `BugFoundError`. Each message starts with
/// `reified:<Code>:`, so both give the code. A `BugFoundError` without the prefix keeps its debug
/// text.
fn push_codes(error: &InterpreterError, codes: &mut Vec<String>) {
    match error {
        InterpreterError::AggregateError { interpreter_errors } => {
            for inner in interpreter_errors {
                push_codes(inner, codes);
            }
        }
        InterpreterError::ReduceError(message) => codes.push(
            reified_code(message)
                .map(str::to_owned)
                .unwrap_or_else(|| message.clone()),
        ),
        InterpreterError::BugFoundError(message) => codes.push(
            reified_code(message)
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{error:?}")),
        ),
        other => codes.push(format!("{other:?}")),
    }
}

/// The `<Code>` of a message that starts with `reified:<Code>:`, and `None` for any other
/// message.
fn reified_code(message: &str) -> Option<&str> {
    message
        .strip_prefix("reified:")
        .and_then(|rest| rest.split(':').next())
}

/// A play runtime over a fresh in-memory store, and the validator of its store.
pub struct Session {
    pub play: RhoRuntimeImpl,
    /// The play space of the runtime. Its history repository is the pre-state of the next
    /// deploy.
    space: PlaySpace,
    /// The replay side of the store of the session. It certifies each deploy.
    validator: Validator,
    /// The extra system processes of the runtime. Each replay runtime installs them too.
    processes: fn() -> Vec<Definition>,
    /// The space-scoped channels with data that a deploy of the session left in the hot store,
    /// by id. A checkpoint empties the hot store, so [`Session::space_data_channels`] reads these
    /// channels again.
    touched: BTreeMap<Vec<u8>, Par>,
}

impl Session {
    pub async fn new() -> Self { Self::with_processes(Vec::new).await }

    /// A session whose runtime also installs the system processes of `processes`, as the test
    /// framework contracts of the factory suite (`reified_factory.rs`).
    pub async fn with_processes(processes: fn() -> Vec<Definition>) -> Self {
        let (play, space, validator) = fresh_runtimes_with(processes).await;
        Self {
            play,
            space,
            validator,
            processes,
            touched: BTreeMap::new(),
        }
    }

    /// Runs one deploy of `source` with the phlo limit `limit`. A failed deploy is reverted, and
    /// a deploy that succeeds is checkpointed. Rigged replay then certifies the deploy from its
    /// pre-state. Replay must give the error codes and the cost of play, use each COMM event of
    /// the log, and reach the root that play settles at.
    pub async fn deploy_full(
        &mut self,
        source: &str,
        label: &str,
        injections: &Injections,
        limit: u64,
    ) -> Deploy {
        let pre_root = self.play.get_root().await;
        let before = self.space_data_channels().await;
        let fallback = self.play.create_soft_checkpoint().await;
        let random = Blake2b512Random::create_from_bytes(label.as_bytes());
        let result = self
            .play
            .evaluate(
                source,
                initial_phlo(limit),
                injections.clone(),
                random.clone(),
            )
            .await
            .unwrap_or_else(|error| panic!("{label}: play returns no result: {error:?}"));
        let log = self.play.take_event_log().await;
        self.touch().await;
        let residue = self
            .space_data_channels()
            .await
            .difference(&before)
            .cloned()
            .collect();
        let root = match result.errors.is_empty() {
            true => self.play.create_checkpoint().await.root,
            false => {
                self.play.revert_to_soft_checkpoint(fallback).await;
                pre_root.clone()
            }
        };
        let certification = self
            .validator
            .certify(
                &pre_root,
                log.clone(),
                source,
                limit,
                random,
                injections.clone(),
            )
            .await;
        assert_certified(label, &result, Some(&root), &certification);
        Deploy {
            result,
            log,
            residue,
        }
    }

    /// Added by decision 93 (decision 111): rigged replay of the deploy `source`, from the root
    /// `root` of the store of the session. The deploy has the label `label` and the injected names
    /// `injections`, and its play gave the result `result` and the event log `log`. Each run
    /// replays its own log (decision 111). The replay must succeed with the error codes of play
    /// and use each COMM event of the log. The result is the root of the replay.
    pub async fn replay_from(
        &mut self,
        root: &Blake2b256Hash,
        source: &str,
        label: &str,
        injections: &Injections,
        result: &EvaluateResult,
        log: &[Event],
    ) -> Blake2b256Hash {
        self.reset(root).await;
        let random = Blake2b512Random::create_from_bytes(label.as_bytes());
        let certification = self
            .validator
            .certify(root, log.to_vec(), source, PHLO, random, injections.clone())
            .await;
        let evaluation = certification
            .evaluation
            .as_ref()
            .unwrap_or_else(|error| panic!("{label}: replay evaluates with an error: {error:?}"));
        assert_eq!(
            error_codes(&evaluation.errors),
            error_codes(&result.errors),
            "{label}: replay gives the error codes of play"
        );
        assert!(
            evaluation.errors.is_empty(),
            "{label}: replay fails: {:?}",
            evaluation.errors
        );
        assert_eq!(
            certification.complete,
            Ok(()),
            "{label}: replay uses each COMM event of the log"
        );
        certification
            .root
            .unwrap_or_else(|error| panic!("{label}: the replay reaches no root: {error}"))
    }

    /// Rigged replay of the deploy `source` from the root `root` of the store of the session,
    /// against the event log `log`. The deploy has the label `label` and the injected names
    /// `injections`, and the log can come from the play of another session. The result is the
    /// certification, with the cost of the replay. The play runtime of the session does not
    /// change.
    ///
    /// Added by the base change to ca-canary (rulings B5 and B8): the search charge of ca-canary
    /// follows the order of the log, so two racing plays of one program can differ in cost. A
    /// replay of one log over two stores compares the cost of that log.
    pub async fn certify_at(
        &self,
        root: &Blake2b256Hash,
        source: &str,
        label: &str,
        injections: &Injections,
        log: &[Event],
    ) -> Certification {
        let random = Blake2b512Random::create_from_bytes(label.as_bytes());
        self.validator
            .certify(root, log.to_vec(), source, PHLO, random, injections.clone())
            .await
    }

    /// Records the space-scoped channels with data in the hot store (decision 90, C6).
    async fn touch(&mut self) {
        for (channels, row) in self.play.get_hot_changes().await {
            if let ([channel], false) = (channels.as_slice(), row.data.is_empty()) {
                if let Some(id) = space_id(channel) {
                    self.touched.entry(id).or_insert_with(|| channel.clone());
                }
            }
        }
    }

    /// Runs one deploy of `source` with the names `injections`.
    pub async fn deploy_with(
        &mut self,
        source: &str,
        label: &str,
        injections: &Injections,
    ) -> Deploy {
        self.deploy_full(source, label, injections, PHLO).await
    }

    /// Runs one deploy of `source` that must succeed.
    pub async fn run(&mut self, source: &str, label: &str) -> Deploy {
        let deploy = self.deploy_with(source, label, &Injections::new()).await;
        assert!(
            deploy.result.errors.is_empty(),
            "{label}: the deploy fails: {:?}",
            deploy.result.errors
        );
        deploy
    }

    /// A deploy that must fail with exactly the error codes `expected` and leave no new space
    /// data.
    pub async fn fail_with(
        &mut self,
        source: &str,
        label: &str,
        injections: &Injections,
        expected: &[&str],
    ) -> Deploy {
        let deploy = self.deploy_with(source, label, injections).await;
        assert_eq!(deploy.codes(), expected, "{label}: the error codes");
        assert!(
            deploy.residue.is_empty(),
            "{label}: a failed deploy wrote space data before it failed"
        );
        deploy
    }

    /// Added by decision 90 (C6): runs one deploy that must succeed, with the injected names
    /// `injections`, as the P4 suites run it.
    pub async fn run_with(&mut self, source: &str, label: &str, injections: &Injections) -> Deploy {
        let deploy = self.deploy_with(source, label, injections).await;
        assert!(
            deploy.result.errors.is_empty(),
            "{label}: the deploy fails: {:?}",
            deploy.result.errors
        );
        deploy
    }

    /// Added by decision 90 (C6): a second runtime over the store of the session, reset to the
    /// root `root`, as another node reads the state of the store. It has the system processes
    /// of the session.
    pub async fn runtime_at(&self, root: &Blake2b256Hash) -> RhoRuntimeImpl {
        let space = self
            .space
            .spawn(root)
            .expect("spawn a space over the store of the session");
        let mut runtime = play_runtime(space, &mut (self.processes)()).await;
        runtime
            .reset(root)
            .await
            .expect("reset the second runtime to the root");
        runtime
    }

    /// Added by decision 90 (C6): resets the runtime to the checkpoint root `root`, as a
    /// validator starts each branch of a merge at its pre-state. The next deploy plays and
    /// certifies from `root`.
    pub async fn reset(&mut self, root: &Blake2b256Hash) {
        self.play
            .reset(root)
            .await
            .expect("reset the runtime to a checkpoint root");
    }

    /// Added by decision 90 (C6): checkpoints the runtime and returns the root. A deploy that
    /// succeeds is already checkpointed, so this checkpoint adds no change.
    pub async fn checkpoint(&mut self) -> Blake2b256Hash {
        self.play.create_checkpoint().await.root
    }

    /// Added by decision 90 (C6): the history repository of the store of the session. Its
    /// readers read the state at each checkpoint root of the session.
    pub fn history(&self) -> RhoHistoryRepository { self.space.get_history_repository() }

    /// The replay side of the store of the session. Its certifications start at a root of the
    /// session, as a validator replays a deploy from its pre-state.
    pub fn validator(&self) -> &Validator { &self.validator }

    /// The data on the string channel `channel`, as their pars.
    pub async fn values(&self, channel: &str) -> Vec<Vec<Par>> {
        self.play
            .get_data(&new_gstring_par(channel.to_string(), Vec::new(), false))
            .await
            .into_iter()
            .map(|datum| datum.a.pars)
            .collect()
    }

    /// The only value of the only datum on the string channel `channel`.
    pub async fn sole(&self, channel: &str) -> Par {
        match <[Vec<Par>; 1]>::try_from(self.values(channel).await) {
            Ok([pars]) => match <[Par; 1]>::try_from(pars) {
                Ok([value]) => value,
                Err(pars) => panic!("@{channel:?} holds a datum of {} values", pars.len()),
            },
            Err(data) => panic!("@{channel:?} holds {} data instead of one", data.len()),
        }
    }

    /// The data on `channel`.
    pub async fn data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.play.get_data(channel).await
    }

    /// The waiting continuations on `channel`.
    pub async fn waiters(
        &self,
        channel: &Par,
    ) -> Vec<WaitingContinuation<BindPattern, TaggedContinuation>> {
        self.play.get_continuations(vec![channel.clone()]).await
    }

    /// The ids of the space-scoped channels that hold data in the hot store.
    pub async fn space_data_channels(&self) -> BTreeSet<Vec<u8>> {
        let mut ids: BTreeSet<Vec<u8>> = self
            .play
            .get_hot_changes()
            .await
            .into_iter()
            .filter(|(_, row)| !row.data.is_empty())
            .filter_map(|(channels, _)| match channels.as_slice() {
                [channel] => space_id(channel),
                _ => None,
            })
            .collect();
        for (id, channel) in &self.touched {
            if !ids.contains(id) && !self.play.get_data(channel).await.is_empty() {
                ids.insert(id.clone());
            }
        }
        ids
    }

    /// Runs [`setup_source`] with the factory `urn` and the constructor arguments `ctor`, and
    /// returns the space and the channels of its two names.
    pub async fn setup(&mut self, urn: &str, ctor: &str) -> Space {
        self.run(&setup_source(urn, ctor), &format!("rrs-p5-setup {urn}"))
            .await;
        let space = native(&self.sole("rrs-handle").await);
        let names = match <[Vec<Par>; 1]>::try_from(self.values("rrs-names").await) {
            Ok([names]) => names,
            Err(data) => panic!("@\"rrs-names\" holds {} data", data.len()),
        };
        let [a, b] = <[Par; 2]>::try_from(names).expect("the setup makes two names");
        Space { space, a, b }
    }

    /// The records of the collection of `name`, in `ord` order: `(ord, payload, persistent)`.
    pub async fn records(&self, space: NativeSpace, name: &Par) -> Vec<(i64, Vec<Par>, bool)> {
        let mut records: Vec<(i64, Vec<Par>, bool)> = self
            .data(&data_channel(space, name))
            .await
            .into_iter()
            .map(|datum| {
                let decoded = record::unwrap_datum(&datum.a).expect("a datum record decodes");
                (decoded.ord, decoded.datum.pars, datum.persist)
            })
            .collect();
        records.sort_by_key(|(ord, _, _)| *ord);
        records
    }

    /// The parked continuations of the collection of `name`, in `ord` order: `(ord,
    /// persistent, peek)`.
    pub async fn parked(&self, space: NativeSpace, name: &Par) -> Vec<(i64, bool, bool)> {
        let mut parked: Vec<(i64, bool, bool)> = self
            .waiters(&data_channel(space, name))
            .await
            .into_iter()
            .map(|waiter| {
                let ord = record::continuation_ord(&waiter.continuation)
                    .expect("a parked continuation decodes");
                (ord, waiter.persist, !waiter.peeks.is_empty())
            })
            .collect();
        parked.sort_by_key(|(ord, _, _)| *ord);
        parked
    }

    /// The value of the counter of the collection of `name`.
    pub async fn counter(&self, space: NativeSpace, name: &Par) -> i64 {
        counter_of(&self.data(&counter_channel(space, name)).await)
    }

    /// The value of the space counter.
    pub async fn space_counter(&self, space: NativeSpace) -> i64 {
        counter_of(&self.data(&space_counter_channel(space)).await)
    }
}

/// Added by decision 90 (C6): the id of `channel` when it is a space-scoped channel: a private
/// name whose id starts with the Reified tag and has more than two bytes.
fn space_id(channel: &Par) -> Option<Vec<u8>> {
    namespace::sole_gprivate_id(channel)
        .filter(|id| id.first() == Some(&REIFIED_TAG) && id.len() > 2)
        .map(<[u8]>::to_vec)
}

/// The value of the only counter record of a counter channel.
pub fn counter_of(data: &[Datum<ListParWithRandom>]) -> i64 {
    match data {
        [datum] => {
            assert!(!datum.persist, "a counter record is never persistent");
            record::counter_value(&datum.a).expect("a counter record decodes")
        }
        other => panic!("a counter channel holds {} records", other.len()),
    }
}

/// The setup space and its two names.
pub struct Space {
    pub space: NativeSpace,
    pub a: Par,
    pub b: Par,
}

impl Space {
    /// The labels of the channels of the space for event signatures: `C`, `S`, `H`, and `S:x`,
    /// `D:x`, `N:x` for the name `x`.
    pub fn labels(&self) -> Labels {
        let mut labels = vec![
            (hash(&config_channel(self.space)), "C".to_owned()),
            (hash(&space_counter_channel(self.space)), "S".to_owned()),
            (
                hash(&namespace::gprivate(namespace::handle_channel(self.space))),
                "H".to_owned(),
            ),
        ];
        for (label, name) in [("a", &self.a), ("b", &self.b)] {
            labels.push((
                hash(&counter_channel(self.space, name)),
                format!("S:{label}"),
            ));
            labels.push((hash(&data_channel(self.space, name)), format!("D:{label}")));
            labels.push((hash(name), format!("N:{label}")));
        }
        Labels(labels)
    }
}

/// Channel labels for the event signatures of a log.
pub struct Labels(pub Vec<(Blake2b256Hash, String)>);

impl Labels {
    /// The label of the channel with the hash `channel`.
    pub fn label(&self, channel: &Blake2b256Hash) -> Option<&str> {
        self.0
            .iter()
            .find(|(key, _)| key == channel)
            .map(|(_, label)| label.as_str())
    }

    /// The signature of each event of `log` on a labeled channel, in log order: `P` for a
    /// produce, `C` for a consume, `M` for a COMM, then the label. A persistent event ends with
    /// `!`, and a COMM with peeks ends with `peek`.
    pub fn signature(&self, log: &[Event]) -> Vec<String> {
        log.iter()
            .filter_map(|event| match event {
                Event::IoEvent(IOEvent::Produce(produce)) => self
                    .label(&produce.channel_hash)
                    .map(|label| format!("P {label}{}", bang(produce.persistent))),
                Event::IoEvent(IOEvent::Consume(consume)) => {
                    match consume.channel_hashes.as_slice() {
                        [channel] => self
                            .label(channel)
                            .map(|label| format!("C {label}{}", bang(consume.persistent))),
                        _ => None,
                    }
                }
                Event::Comm(comm) => match comm.consume.channel_hashes.as_slice() {
                    [channel] => self.label(channel).map(|label| {
                        format!(
                            "M {label}{}{}",
                            bang(comm.consume.persistent),
                            if comm.peeks.is_empty() { "" } else { " peek" }
                        )
                    }),
                    _ => None,
                },
            })
            .collect()
    }
}

fn bang(persistent: bool) -> &'static str {
    match persistent {
        true => "!",
        false => "",
    }
}

/// The native space of a handle capability.
pub fn native(handle: &Par) -> NativeSpace {
    match classify_space_ref(handle) {
        Ok(SpaceRef::Native(space)) => space,
        other => panic!("the value is not a native space handle: {other:?}"),
    }
}

/// The config channel `C(sid)`.
pub fn config_channel(space: NativeSpace) -> Par {
    namespace::gprivate(namespace::config_channel(space))
}

/// The space counter `S(sid)`.
pub fn space_counter_channel(space: NativeSpace) -> Par {
    namespace::gprivate(namespace::space_counter(space))
}

/// The collection key of `channel`.
pub fn key(channel: &Par) -> CollectionKey {
    CollectionKey::of_channel(channel).expect("a channel has a collection key")
}

/// The counter channel `S(sid,k)` of the collection of `channel`.
pub fn counter_channel(space: NativeSpace, channel: &Par) -> Par {
    namespace::gprivate(namespace::collection_counter(space, &key(channel)))
}

/// The data channel `D(sid,k)` of the collection of `channel`.
pub fn data_channel(space: NativeSpace, channel: &Par) -> Par {
    namespace::gprivate(namespace::data_channel(space, &key(channel)))
}

/// The number of events of `log` that touch `channel`.
pub fn events_touching(log: &[Event], channel: &Par) -> usize {
    let key = hash(channel);
    log.iter()
        .filter(|event| match event {
            Event::IoEvent(IOEvent::Produce(produce)) => produce.channel_hash == key,
            Event::IoEvent(IOEvent::Consume(consume)) => consume.channel_hashes.contains(&key),
            Event::Comm(comm) => comm.consume.channel_hashes.contains(&key),
        })
        .count()
}

/// The number of COMMs of `log` whose consume is on `channel` alone.
pub fn comms_on(log: &[Event], channel: &Par) -> usize {
    let key = hash(channel);
    log.iter()
        .filter(|event| match event {
            Event::Comm(comm) => {
                comm.consume.channel_hashes.as_slice() == std::slice::from_ref(&key)
            }
            Event::IoEvent(_) => false,
        })
        .count()
}

/// The produce events of `log` on `channel`, in log order.
pub fn data_produces(log: &[Event], channel: &Par) -> Vec<Produce> {
    let key = hash(channel);
    log.iter()
        .filter_map(|event| match event {
            Event::IoEvent(IOEvent::Produce(produce)) if produce.channel_hash == key => {
                Some(produce.clone())
            }
            _ => None,
        })
        .collect()
}
