// See rholang/src/test/scala/coop/rchain/rholang/Resources.scala

use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::history::history_repository::HistoryRepository;
use rspace_plus_plus::rspace::rspace::{RSpace, RSpaceStore};
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::shared::lmdb_dir_store_manager::MB;
use rspace_plus_plus::rspace::shared::rspace_store_manager::mk_rspace_store_manager;
use tempfile::Builder;

use crate::rust::interpreter::external_services::ExternalServices;
use crate::rust::interpreter::matcher::r#match::Matcher;
use crate::rust::interpreter::merging::mergeable_tags::default_mergeable_tags;
use crate::rust::interpreter::rho_runtime;
use crate::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntimeImpl,
};
use crate::rust::interpreter::system_processes::Definition;
#[cfg(feature = "chromadb")]
use crate::rust::interpreter::{ollama_service::OllamaConfig, openai_service::OpenAIConfig};

pub fn mk_temp_dir(prefix: &str) -> PathBuf {
    let temp_dir = Builder::new()
        .prefix(prefix)
        .tempdir()
        .expect("Failed to create temp dir");
    temp_dir.keep()
}

pub fn with_temp_dir<F, R>(prefix: &str, f: F) -> R
where F: FnOnce(&Path) -> R {
    let temp_dir = Builder::new()
        .prefix(prefix)
        .tempdir()
        .expect("Failed to create temp dir");

    // Run the function with the temp_dir path
    let result = f(temp_dir.path());

    // TempDir will be dropped here and automatically cleaned up
    // unless we've decided to manually persist it
    result
}

pub async fn with_runtime<F, Fut, R>(prefix: &str, f: F) -> R
where
    F: FnOnce(RhoRuntimeImpl) -> Fut,
    Fut: Future<Output = R>,
{
    let temp_dir = Builder::new()
        .prefix(prefix)
        .tempdir()
        .expect("Failed to create temp dir");

    let mut store_manager = mk_rspace_store_manager(temp_dir.path().to_path_buf(), 100 * MB);
    let rspace_store = store_manager.r_space_stores().await.unwrap();

    // `ExternalServices::for_validator` constructs a `ChromaDBClient`,
    // which builds `SBERTEmbeddings::new()`, which forces lazy-init of
    // `rust_bert::common::resources::remote::CACHE`. That cache builds a
    // `reqwest::blocking::Client`, which internally creates+drops a
    // fresh current-thread `tokio::runtime::Runtime` inside
    // `reqwest::blocking::wait::enter`. Doing that from inside our
    // outer `#[tokio::test]` async context trips tokio's
    // "Cannot drop a runtime in a context where blocking is not allowed"
    // guard at `tokio::runtime::blocking::shutdown::Receiver::wait` and
    // panics the test. `spawn_blocking` runs the construction on a
    // blocking-pool worker so the inner Runtime never touches the outer
    // async context. The expensive part (model download + reqwest
    // client build) runs unchanged; the only cost is the microsecond
    // hand-off to a blocking-pool thread, and the `lazy_static! CACHE`
    // is warm for every subsequent test in the same process.
    #[cfg(feature = "chromadb")]
    let external_services = tokio::task::spawn_blocking(|| {
        ExternalServices::for_validator(&OpenAIConfig::disabled(), &OllamaConfig::disabled())
    })
    .await
    .expect("ExternalServices::for_validator panicked during test setup");
    #[cfg(not(feature = "chromadb"))]
    let external_services = ExternalServices::noop();

    let runtime = rho_runtime::create_runtime_from_kv_store(
        rspace_store,
        Arc::new(default_mergeable_tags()),
        false,
        &mut Vec::new(),
        Arc::new(Box::new(Matcher)),
        external_services,
    )
    .await
    .unwrap();

    f(runtime).await
}

pub async fn create_runtimes(
    stores: RSpaceStore,
    init_registry: bool,
    additional_system_processes: &mut Vec<Definition>,
) -> (
    RhoRuntimeImpl,
    RhoRuntimeImpl,
    Arc<
        Box<
            dyn HistoryRepository<Par, BindPattern, ListParWithRandom, TaggedContinuation>
                + Send
                + Sync
                + 'static,
        >,
    >,
) {
    create_runtimes_with_services(
        stores,
        init_registry,
        additional_system_processes,
        ExternalServices::noop(),
    )
    .await
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03):
// `with_runtime` for a protocol-6 shard, whose runtime registers
// `rho:rev:wallet`.
pub async fn with_v6_runtime<F, Fut, R>(prefix: &str, f: F) -> R
where
    F: FnOnce(RhoRuntimeImpl) -> Fut,
    Fut: Future<Output = R>,
{
    use crate::rust::interpreter::accounting::rev_stack::native::rev_wallet_definition;
    let temp_dir = Builder::new()
        .prefix(prefix)
        .tempdir()
        .expect("Failed to create temp dir");
    let mut store_manager = mk_rspace_store_manager(temp_dir.path().to_path_buf(), 100 * MB);
    let rspace_store = store_manager
        .r_space_stores()
        .await
        .expect("a store manager makes the space stores");
    let runtime = rho_runtime::create_runtime_from_kv_store(
        rspace_store,
        Arc::new(default_mergeable_tags()),
        false,
        &mut vec![rev_wallet_definition()],
        Arc::new(Box::new(Matcher)),
        ExternalServices::noop(),
    )
    .await
    .expect("a protocol-6 runtime");
    f(runtime).await
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 4; P2-03):
// the runtimes of a protocol-6 shard, which register `rho:rev:wallet` in play
// and in replay. Each runtime takes its own definition, because a runtime
// drains the extra processes that it is given.
pub async fn create_v6_runtimes(
    stores: RSpaceStore,
    init_registry: bool,
) -> (
    RhoRuntimeImpl,
    RhoRuntimeImpl,
    Arc<
        Box<
            dyn HistoryRepository<Par, BindPattern, ListParWithRandom, TaggedContinuation>
                + Send
                + Sync
                + 'static,
        >,
    >,
) {
    use crate::rust::interpreter::accounting::rev_stack::native::rev_wallet_definition;
    let (space, replay) =
        RSpace::<Par, BindPattern, ListParWithRandom, TaggedContinuation>::create_with_replay(
            stores,
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory store makes a space and its replay");
    let rho_runtime = create_rho_runtime(
        space.clone(),
        Arc::new(default_mergeable_tags()),
        init_registry,
        &mut vec![rev_wallet_definition()],
        ExternalServices::noop(),
    )
    .await
    .expect("a protocol-6 play runtime");
    let replay_rho_runtime = create_replay_rho_runtime(
        replay,
        Arc::new(default_mergeable_tags()),
        init_registry,
        &mut vec![rev_wallet_definition()],
        ExternalServices::noop(),
    )
    .await
    .expect("a protocol-6 replay runtime");
    (
        rho_runtime,
        replay_rho_runtime,
        space.get_history_repository(),
    )
}

/// Create runtimes with custom external services for testing
pub async fn create_runtimes_with_services(
    stores: RSpaceStore,
    init_registry: bool,
    additional_system_processes: &mut Vec<Definition>,
    external_services: ExternalServices,
) -> (
    RhoRuntimeImpl,
    RhoRuntimeImpl,
    Arc<
        Box<
            dyn HistoryRepository<Par, BindPattern, ListParWithRandom, TaggedContinuation>
                + Send
                + Sync
                + 'static,
        >,
    >,
) {
    let hrstores =
        RSpace::<Par, BindPattern, ListParWithRandom, TaggedContinuation>::create_with_replay(
            stores,
            Arc::new(Box::new(Matcher)),
        )
        .unwrap();

    let (space, replay) = hrstores;

    let rho_runtime = create_rho_runtime(
        space.clone(),
        Arc::new(default_mergeable_tags()),
        init_registry,
        additional_system_processes,
        external_services.clone(),
    )
    .await
    .unwrap();

    let replay_rho_runtime = create_replay_rho_runtime(
        replay,
        Arc::new(default_mergeable_tags()),
        init_registry,
        additional_system_processes,
        external_services,
    )
    .await
    .unwrap();
    (
        rho_runtime,
        replay_rho_runtime,
        space.get_history_repository(),
    )
}
