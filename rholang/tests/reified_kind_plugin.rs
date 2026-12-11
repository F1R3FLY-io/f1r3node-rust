//! Added by decision 127 (kind registry): a kind that only this test registers plugs into
//! f1r3node with trait implementations and one registration: a new outer store (`plugmap`), a
//! new discipline (`plugqueue`) with its own param (`depth`), a recorded system process and an
//! installer of its services.
//!
//! Changed by decision 128 (kind routing): the store takes the routed layout of `OuterStore`, so
//! it declares only its name and its qualifiers.
//!
//! Changed by decision 146 (kind kit, finding F11): the kind adds one store row and one
//! discipline row to the profiles of `support::family_programs`. The kind kit
//! (`support::kind_kit`) then runs its cross-cutting checks over the families of the kind.
//!
//! Changed by decision 138 (proof kind): the declaration takes its authoring names from the
//! prelude `spaces::kind`. The kind gains a third family, `plugmap:plugqueue`, whose factory has
//! an alias (`Family::aliased`). `Family::channel` derives the URN of that factory.

#[path = "support/mod.rs"]
mod support;

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

use linkme::distributed_slice;
use models::rhoapi::Par;
use models::rust::space_factory_urn::{SpaceFactoryUrn, SpaceInner, SpaceOuter, SpaceQualifier};
use models::rust::utils::{new_gbool_par, new_gint_par};
use rholang::rust::interpreter::reified::errors::ReifiedReduceError;
use rholang::rust::interpreter::reified::runtime::unavailable;
use rholang::rust::interpreter::reified::system_channels::{
    check_persistent_send, is_call_op, is_factory_op, packs_arguments,
};
use rholang::rust::interpreter::reified::system_processes::definitions;
use rholang::rust::interpreter::reified::vectordb_services::{uninstall, EmbedFailure};
use rholang::rust::interpreter::spaces::disciplines::queue::QueueDiscipline;
use rholang::rust::interpreter::spaces::factory::urn::{
    factory_capability, registered_kind_aliases,
};
use rholang::rust::interpreter::spaces::families::install_space_services;
// Changed by decision 138 (proof kind): the authoring names of the kind come from the prelude.
// The window of a discipline without the query window (`NoQueryWindow`) is one of them.
use rholang::rust::interpreter::spaces::kind::{
    Discipline, Family, GenericSpace, KindHandler, NoQueryWindow, Ordered, OuterStore, ParamCheck,
    ParamRule, ReifiedRuntime, ServiceFailure, Side, SpaceConfig, SpaceError, SpaceKind,
    SpaceProcess, SystemChannel, SPACE_KINDS,
};
use rholang::rust::interpreter::spaces::outer::hashmap::HashMapOuter;
use rholang::rust::interpreter::system_processes::non_deterministic_ops;
use serde::Serialize;
use support::family_programs::{
    DisciplineProfile, Profiles, StoreProfile, HASHMAP_STORE, QUEUE_DISCIPLINE,
};
use support::kind_kit;
use support::session::{Injections, Session};

/// The test store: the routed layout (the defaults of `OuterStore`), with the `default`
/// qualifier only.
#[derive(Clone, Copy, Debug, Default)]
struct PlugMap;

impl OuterStore for PlugMap {
    const NAME: &'static str = "plugmap";
    const QUALIFIERS: &'static [SpaceQualifier] = &[SpaceQualifier::Default];
}

/// The test discipline: the queue, with the constructor param `depth`.
#[derive(Clone, Copy, Debug, Default)]
struct PlugQueue;

impl Discipline for PlugQueue {
    const NAME: &'static str = "plugqueue";
    const USES_COUNTER: bool = QueueDiscipline::USES_COUNTER;
    const SEND_PARAMS: &'static [&'static str] = QueueDiscipline::SEND_PARAMS;
    /// Added by decision 138: the test discipline has no query window, as the queue.
    type Window = NoQueryWindow;

    fn param_rule(key: &str) -> Option<ParamCheck> {
        match key {
            "depth" => Some(depth_rule),
            _ => None,
        }
    }

    fn head<T: Serialize>(
        &self,
        side: Side,
        entries: &[Ordered<'_, T>],
    ) -> Result<Option<usize>, SpaceError> {
        QueueDiscipline.head(side, entries)
    }

    fn reaches_head(&self, side: Side, queued: usize) -> bool {
        QueueDiscipline.reaches_head(side, queued)
    }

    fn precedes(&self, side: Side, ord: i64, head: i64) -> Result<bool, SpaceError> {
        QueueDiscipline.precedes(side, ord, head)
    }
}

/// The rule of `depth`: the rule of `size` (F7).
fn depth_rule(value: &Par) -> Option<Par> { ParamRule::Size.canonical(value) }

const PLUGMAP_QUEUE_FACTORY: SystemChannel = SystemChannel {
    urn: "rho:space:plugmap:queue",
    op: 0x40,
    arity: 2,
};
const PLUG_ECHO: SystemChannel = SystemChannel {
    urn: "rho:plug:echo",
    op: 0x41,
    arity: 2,
};
const HASHMAP_PLUGQUEUE_FACTORY: SystemChannel = SystemChannel {
    urn: "rho:space:hashmap:plugqueue",
    op: 0x42,
    arity: 2,
};
/// Added by decision 138 (proof kind): the factory of the family `plugmap:plugqueue`.
/// `Family::channel` derives its URN from the names of the store and the discipline.
const PLUGMAP_PLUGQUEUE_FACTORY: SystemChannel = Family::channel::<PlugMap, PlugQueue>(0x43);

/// Added by decision 138 (proof kind): the alias of the factory of `plugmap:plugqueue`.
const PLUGGED_ALIAS: &str = "rho:space:plugged";

static PLUGMAP_QUEUE: GenericSpace<PlugMap, QueueDiscipline> =
    GenericSpace::new(PlugMap, QueueDiscipline);
static HASHMAP_PLUGQUEUE: GenericSpace<HashMapOuter, PlugQueue> =
    GenericSpace::new(HashMapOuter, PlugQueue);
/// Added by decision 138 (proof kind): the agent of the family `plugmap:plugqueue`. It joins
/// the test store and the test discipline, so both of its rows are rows of this kind.
static PLUGMAP_PLUGQUEUE: GenericSpace<PlugMap, PlugQueue> = GenericSpace::new(PlugMap, PlugQueue);

/// 0 before an install, 1 after an observer install, 2 after a validator install.
static INSTALLED: AtomicU8 = AtomicU8::new(0);

fn install_plug_services(is_validator: bool) {
    INSTALLED.store(1 + u8::from(is_validator), Ordering::SeqCst);
}

/// Changed by decision 145 (registry seams): the service of `rho:plug:echo`, a recorded process.
/// `echo!(ret, value)` replies `[value]` in play. The shared code of
/// `reified::system_processes` records the reply, and replay replies the recorded output.
fn plug_echo(
    _runtime: Arc<ReifiedRuntime>,
    args: Vec<Par>,
) -> Pin<Box<dyn Future<Output = Result<Vec<Par>, ServiceFailure>> + Send>> {
    Box::pin(async move {
        match args.as_slice() {
            [value] => Ok(vec![value.clone()]),
            _ => Err(ServiceFailure::BadArgument),
        }
    })
}

#[distributed_slice(SPACE_KINDS)]
static PLUG_KIND: SpaceKind = SpaceKind {
    families: &[
        Family::new(&PLUGMAP_QUEUE, PLUGMAP_QUEUE_FACTORY, &[], &[]),
        Family::new(
            &HASHMAP_PLUGQUEUE,
            HASHMAP_PLUGQUEUE_FACTORY,
            &["depth"],
            &[],
        ),
        // Added by decision 138 (proof kind): the family with an alias (`Family::aliased`).
        Family::new(
            &PLUGMAP_PLUGQUEUE,
            PLUGMAP_PLUGQUEUE_FACTORY,
            &["depth"],
            &[],
        )
        .aliased(&[PLUGGED_ALIAS]),
    ],
    processes: &[SpaceProcess {
        channel: PLUG_ECHO,
        handler: KindHandler::Recorded(plug_echo),
    }],
    services: Some(install_plug_services),
};

/// Added by decision 146 (kind kit): the row of the test store. The store keeps the routed
/// layout of the HashMap store, so it takes the texts of that row.
static PLUGMAP_STORE: StoreProfile = StoreProfile {
    name: PlugMap::NAME,
    ..HASHMAP_STORE
};

/// Added by decision 146 (kind kit): the row of the test discipline. The discipline is the
/// queue with the param `depth`, so it takes the texts of the queue row.
static PLUGQUEUE_DISCIPLINE: DisciplineProfile = DisciplineProfile {
    name: PlugQueue::NAME,
    params: "depth=2",
    ordered: PlugQueue::USES_COUNTER,
    ..QUEUE_DISCIPLINE
};

/// Added by decision 146 (kind kit): the built-in rows with the two rows of the test kind.
fn plug_profiles() -> Profiles {
    Profiles::built_in().with(&[&PLUGMAP_STORE], &[&PLUGQUEUE_DISCIPLINE])
}

#[test]
fn a_kind_registered_in_a_test_plugs_into_the_registry() {
    assert_eq!(SPACE_KINDS.len(), 2);
    // Changed by decision 146: the kind kit holds the registry check. It also checks that each
    // registered family has a profile in the rows of this suite.
    kind_kit::check_registry(&plug_profiles());
    let families: Vec<Family> = Family::registered().copied().collect();
    let urns: BTreeSet<SpaceFactoryUrn> = families.iter().map(|family| family.urn()).collect();
    let ops: BTreeSet<u8> = families.iter().map(|family| family.factory().op).collect();
    let bodies: BTreeSet<i64> = families
        .iter()
        .map(|family| family.factory().body_ref())
        .chain([PLUG_ECHO.body_ref()])
        .collect();
    // Changed by decision 138 (proof kind): the family `plugmap:plugqueue` adds one to each
    // count. Its alias adds no body ref, because an alias has the body ref of its family.
    assert_eq!(
        (families.len(), urns.len(), ops.len(), bodies.len()),
        (35, 35, 35, 36)
    );
    let plugmap = SpaceFactoryUrn {
        outer: SpaceOuter::named("plugmap"),
        inner: SpaceInner::Queue,
    };
    let plugqueue = SpaceFactoryUrn {
        outer: SpaceOuter::HashMap,
        inner: SpaceInner::named("plugqueue"),
    };
    assert_eq!(
        Family::of_urn(plugmap).map(Family::factory),
        Some(PLUGMAP_QUEUE_FACTORY)
    );
    assert_eq!(
        Family::of_urn(plugqueue).map(Family::factory),
        Some(HASHMAP_PLUGQUEUE_FACTORY)
    );
    // Added by decision 138 (proof kind): the URN that `Family::channel` derives, and its family.
    assert_eq!(PLUGMAP_PLUGQUEUE_FACTORY.urn, "rho:space:plugmap:plugqueue");
    assert_eq!(
        Family::of_urn(plugged_family()).map(Family::factory),
        Some(PLUGMAP_PLUGQUEUE_FACTORY)
    );
    for factory in [
        PLUGMAP_QUEUE_FACTORY,
        HASHMAP_PLUGQUEUE_FACTORY,
        PLUGMAP_PLUGQUEUE_FACTORY,
    ] {
        assert!(is_factory_op(factory.op) && is_call_op(factory.op) && packs_arguments(factory.op));
        assert_eq!(
            check_persistent_send(&factory.channel(), true),
            Err(ReifiedReduceError::PersistentFactoryCall)
        );
    }
    assert!(!is_factory_op(PLUG_ECHO.op) && !packs_arguments(PLUG_ECHO.op));
    assert!(is_call_op(PLUG_ECHO.op));
    // Changed by the base change to ca-canary (cost mapping C1.7): play records the reply of a
    // recorded process, and replay produces it, through `non_deterministic_ops`.
    assert!(non_deterministic_ops().contains(&PLUG_ECHO.body_ref()));
    // Changed by the base change to ca-canary (decision 161): rule A21 aborts a persistent send
    // to a recorded process, because ca-canary has no rule P2.
    assert_eq!(
        check_persistent_send(&PLUG_ECHO.channel(), true),
        Err(ReifiedReduceError::PersistentOpCall)
    );
    // Changed by decision 138 (proof kind): the tail holds five definitions. The factories come
    // in op order, then the alias with the body ref of its family, and last the process.
    let defined = definitions(&unavailable());
    let tail: Vec<(&str, i64)> = defined[defined.len() - 5..]
        .iter()
        .map(|definition| (definition.urn.as_str(), definition.body_ref))
        .collect();
    assert_eq!(tail, [
        (PLUGMAP_QUEUE_FACTORY.urn, PLUGMAP_QUEUE_FACTORY.body_ref()),
        (
            HASHMAP_PLUGQUEUE_FACTORY.urn,
            HASHMAP_PLUGQUEUE_FACTORY.body_ref()
        ),
        (
            PLUGMAP_PLUGQUEUE_FACTORY.urn,
            PLUGMAP_PLUGQUEUE_FACTORY.body_ref()
        ),
        (PLUGGED_ALIAS, PLUGMAP_PLUGQUEUE_FACTORY.body_ref()),
        (PLUG_ECHO.urn, PLUG_ECHO.body_ref()),
    ]);
}

/// Added by decision 138 (proof kind): the URN of the family `plugmap:plugqueue`.
fn plugged_family() -> SpaceFactoryUrn {
    SpaceFactoryUrn {
        outer: SpaceOuter::named("plugmap"),
        inner: SpaceInner::named("plugqueue"),
    }
}

/// Added by decision 138 (proof kind): a program over the alias of the family
/// `plugmap:plugqueue`. It compares the capability of the alias with the capability of the
/// family. Then it creates a space through the alias, and it sends the agent check and the
/// config of that space.
const ALIAS_PROGRAM: &str = r#"new plugged(`rho:space:plugged`), family(`rho:space:plugmap:plugqueue`),
  gsa(`rho:space:getSpaceAgent`), equal(`rho:assert:assertEqual`) in {
  for (@same <- equal!?(*plugged, *family)) { @"rrs-138-alias-capability"!(same) } |
  for (space <- plugged!?("default"; depth=2)) {
    for (@capability <- gsa!?(*space)) {
      for (@same <- equal!?(capability, *family)) { @"rrs-138-alias-agent"!(same) }
    } |
    for (@config <- space!?("config")) { @"rrs-138-alias-config"!(config) }
  }
}"#;

/// Added by decision 138 (proof kind): the seam `Family::aliased`. The alias of the family
/// `plugmap:plugqueue` has the channel and the body ref of the factory of its family. A program
/// sees one capability under both URNs. A space that the alias creates has the agent and the
/// config of the family.
///
/// The test also holds the assertion of the capture seam. The test discipline gives no commit
/// capture (the default of `Discipline::commit_capture`). So no commit of the space derives an
/// effect, and the runtime publishes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_alias_of_a_kind_family_names_the_factory_of_its_family() {
    let family = Family::of_urn(plugged_family()).expect("the aliased family is registered");
    assert_eq!(family.aliases(), [PLUGGED_ALIAS]);
    let aliases: Vec<(SystemChannel, SpaceFactoryUrn)> = registered_kind_aliases().collect();
    let [(alias, named)] = aliases.as_slice() else {
        panic!("the kind registers one alias: {aliases:?}");
    };
    assert_eq!((alias.urn, *named), (PLUGGED_ALIAS, family.urn()));
    assert_eq!(alias.channel(), PLUGMAP_PLUGQUEUE_FACTORY.channel());
    assert_eq!(alias.body_ref(), PLUGMAP_PLUGQUEUE_FACTORY.body_ref());
    let defined = definitions(&unavailable());
    let capability = |urn: &str| {
        defined
            .iter()
            .find(|definition| definition.urn == urn)
            .map(|definition| definition.to_urn_map().1)
    };
    assert_eq!(
        capability(PLUGGED_ALIAS),
        factory_capability(family.urn()),
        "the urn map binds the alias to the capability of its family"
    );
    assert_eq!(
        capability(PLUGGED_ALIAS),
        capability(PLUGMAP_PLUGQUEUE_FACTORY.urn)
    );
    let mut session = Session::new().await;
    session.run(ALIAS_PROGRAM, "rrs-138 alias").await;
    for channel in ["rrs-138-alias-capability", "rrs-138-alias-agent"] {
        assert_eq!(
            session.sole(channel).await,
            new_gbool_par(true, Vec::new(), false),
            "{channel}"
        );
    }
    let config = SpaceConfig::from_par(&session.sole("rrs-138-alias-config").await)
        .expect("the config reply of a plug-in space is a config map");
    assert_eq!(
        Family::of_config(&config).map(Family::urn),
        Some(family.urn()),
        "the config names the family and not the alias"
    );
    assert!(
        PlugQueue::commit_capture(&config).is_none(),
        "a discipline without a capture publishes nothing"
    );
}

const PROGRAM: &str = r#"new plugmap(`rho:space:plugmap:queue`), plugqueue(`rho:space:hashmap:plugqueue`),
  echo(`rho:plug:echo`), gsa(`rho:space:getSpaceAgent`), equal(`rho:assert:assertEqual`) in {
  for (@e <- echo!?(9)) { @"rrs-127-echo"!(e) } |
  for (m <- plugmap!?("default")) {
    for (@capability <- gsa!?(*m)) {
      for (@same <- equal!?(capability, *plugmap)) { @"rrs-127-agent-plugmap"!(same) }
    } |
    for (a <- m!?("gensym")) { a!(7) | for (@x <- a) { @"rrs-127-plugmap"!(x) } }
  } |
  for (q <- plugqueue!?("default"; depth=2)) {
    for (@capability <- gsa!?(*q)) {
      for (@same <- equal!?(capability, *plugqueue)) { @"rrs-127-agent-plugqueue"!(same) }
    } |
    for (b <- q!?("gensym")) { b!(8) | for (@y <- b) { @"rrs-127-plugqueue"!(y) } }
  }
}"#;

/// Added by decision 146 (kind kit, finding F11): the kind kit over the families of the test
/// kind. The suite gives it one store row and one discipline row. The kind gets each
/// cross-cutting check with one line (`kind_kit::run`).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kind_registered_in_a_test_passes_the_kind_kit() {
    let families: Vec<&'static Family> = PLUG_KIND.families.iter().collect();
    kind_kit::run(&plug_profiles(), &families).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kind_registered_in_a_test_runs_its_spaces() {
    let mut session = Session::new().await;
    session.run(PROGRAM, "rrs-127 plug-in kind").await;
    assert_eq!(
        session.sole("rrs-127-echo").await,
        new_gint_par(9, Vec::new(), false)
    );
    assert_eq!(
        session.sole("rrs-127-plugmap").await,
        new_gint_par(7, Vec::new(), false)
    );
    assert_eq!(
        session.sole("rrs-127-plugqueue").await,
        new_gint_par(8, Vec::new(), false)
    );
    for channel in ["rrs-127-agent-plugmap", "rrs-127-agent-plugqueue"] {
        assert_eq!(
            session.sole(channel).await,
            new_gbool_par(true, Vec::new(), false),
            "{channel}"
        );
    }
    session
        .fail_with(
            "new plugmap(`rho:space:plugmap:queue`) in { for (m <- plugmap!?(\"temp\")) { Nil } }",
            "rrs-127 plug-in qualifier",
            &Injections::new(),
            &["BadConstructorArgument"],
        )
        .await;
    session
        .fail_with(
            "new p(`rho:space:hashmap:plugqueue`) in { for (q <- p!?(\"default\"; depth=0)) { Nil } }",
            "rrs-127 plug-in param",
            &Injections::new(),
            &["InvalidParam"],
        )
        .await;
}

/// Added by decision 127 (kind registry, ruling D7): the node install runs the installer of
/// each kind. An observer installs the unavailable VectorDB services. No VectorDB test runs in
/// this binary, so no other test writes the services.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kind_registered_in_a_test_installs_its_services() {
    install_space_services(false);
    assert_eq!(INSTALLED.load(Ordering::SeqCst), 1);
    let installed = uninstall().expect("the VectorDB kind installs its services");
    assert!(installed.writer.is_none());
    assert_eq!(
        installed.embedder.embed(&[String::from("plug")]).await,
        Err(EmbedFailure::Unavailable)
    );
}

/// Added by decision 152 (fail-closed tests): a program with three calls of `rho:plug:echo`, whose
/// arity is 2. The first call has the arity. The second call has the reply name alone, and the
/// third call has the reply name and two values.
const ARITY_PROGRAM: &str = r#"new echo(`rho:plug:echo`) in {
  for (@e <- echo!?(9)) { @"rrs-152-echo"!(e) } |
  for (@e <- echo!?()) { @"rrs-152-echo-short"!(e) } |
  for (@e <- echo!?(7, 8)) { @"rrs-152-echo-long"!(e) }
}"#;

/// Added by decision 152 (fail-closed tests): a call of a kind process with a wrong argument
/// count gets no reply (rule KH-1). The install pattern of the process has exactly its arity, so
/// such a call never reaches the process. Its datum stays on the op channel of the process. The
/// call with the arity is the control. It gets its reply, and its datum leaves the op channel.
/// The test reads each datum of the op channel as the values after its reply name.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_call_with_a_wrong_argument_count_gets_no_reply() {
    let mut session = Session::new().await;
    session.run(ARITY_PROGRAM, "rrs-152 echo arity").await;
    assert_eq!(
        session.sole("rrs-152-echo").await,
        new_gint_par(9, Vec::new(), false)
    );
    for channel in ["rrs-152-echo-short", "rrs-152-echo-long"] {
        assert!(session.values(channel).await.is_empty(), "{channel}");
    }
    let mut kept: Vec<Vec<Par>> = session
        .data(&PLUG_ECHO.channel())
        .await
        .into_iter()
        .map(|datum| match datum.a.pars.split_first() {
            Some((_reply_name, values)) => values.to_vec(),
            None => panic!("a call on the op channel holds no reply name"),
        })
        .collect();
    kept.sort_by_key(Vec::len);
    assert_eq!(
        kept,
        [Vec::new(), vec![
            new_gint_par(7, Vec::new(), false),
            new_gint_par(8, Vec::new(), false),
        ]],
        "the two wrong calls stay on the op channel, and the call with the arity does not"
    );
}
