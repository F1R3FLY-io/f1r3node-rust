// Tests for replay consistency of non-deterministic processes (OpenAI, Ollama).
// Ensures that replays produce consistent costs and error handling for non-deterministic operations.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::chromadb_service::create_noop_chromadb_service;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::openai_service::{create_mock_openai_service, OpenAIMockConfig};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::test_utils::resources::{
    create_runtimes_with_services, replay_charged,
};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::history::history_repository::HistoryRepository;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

/// Helper to create external services with mock OpenAI
fn create_test_external_services(openai_mock: OpenAIMockConfig) -> ExternalServices {
    ExternalServices {
        openai: create_mock_openai_service(openai_mock),
        ollama: rholang::rust::interpreter::ollama_service::create_disabled_ollama_service(),
        openai_enabled: true,
        ollama_enabled: false,
        is_validator: true,
        chroma: create_noop_chromadb_service(),
    }
}

/// Evaluate a term (play only), returning the result
#[allow(clippy::type_complexity)]
async fn evaluate_with_mock_service(
    term: &str,
    external_services: ExternalServices,
) -> EvaluateResult {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (runtime, _, _): (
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
    ) = create_runtimes_with_services(store, false, &mut Vec::new(), external_services).await;

    let rand = Blake2b512Random::create_from_bytes(&[]);
    let initial_phlo = Cost::create(i64::MAX, "test".to_string());

    runtime
        .evaluate(term, initial_phlo, HashMap::new(), rand)
        .await
        .expect("Evaluation failed")
}

/// Evaluate a term then replay it, returning (play_result, replay_result).
/// Evaluate-and-replay pattern for non-deterministic process testing:
///   1. Play: evaluate on normal runtime
///   2. Reset the replay runtime to the state play started from
///   3. Replay: rig play's event log, evaluate the same term, charge its searches
///   4. Verify: check_replay_data ensures all events were consumed
#[allow(clippy::type_complexity)]
async fn evaluate_and_replay(
    term: &str,
    initial_phlo: Cost,
    external_services: ExternalServices,
) -> (EvaluateResult, EvaluateResult) {
    evaluate_and_replay_counting(term, initial_phlo, external_services, None).await
}

/// `evaluate_and_replay` that also asserts replay calls no service, when
/// `calls` counts the service's calls.
#[allow(clippy::type_complexity)]
async fn evaluate_and_replay_counting(
    term: &str,
    initial_phlo: Cost,
    external_services: ExternalServices,
    calls: Option<&AtomicUsize>,
) -> (EvaluateResult, EvaluateResult) {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (mut runtime, mut replay_runtime, _): (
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
    ) = create_runtimes_with_services(store, false, &mut Vec::new(), external_services).await;

    let rand = Blake2b512Random::create_from_bytes(&[]);
    let pre_play_root = runtime.create_checkpoint().await.root;

    let play_result = runtime
        .evaluate(term, initial_phlo.clone(), HashMap::new(), rand.clone())
        .await
        .expect("Play evaluation failed");
    let log = runtime.take_event_log().await;
    let played_calls = calls.map(|calls| calls.load(Ordering::SeqCst));

    replay_runtime
        .reset(&pre_play_root)
        .await
        .expect("Replay reset failed");
    let replay_result = replay_charged(
        &mut replay_runtime,
        log,
        term,
        initial_phlo,
        HashMap::new(),
        rand,
    )
    .await
    .expect("Replay evaluation failed");

    if let (Some(calls), Some(played)) = (calls, played_calls) {
        assert_eq!(
            calls.load(Ordering::SeqCst),
            played,
            "replay called the service"
        );
    }
    // As casper judges a replayed deploy: a failed one rolls back and may leave
    // recorded COMMs unconsumed; a successful one must consume every COMM and
    // reach play's post-state.
    match replay_runtime.check_replay_data().await {
        Ok(()) => {}
        Err(InterpreterError::RSpaceError(RSpaceError::UnusedCommEvent { .. }))
            if !play_result.errors.is_empty() => {}
        Err(error) => panic!("Replay data check failed: {error:?}"),
    }
    if play_result.errors.is_empty() {
        assert_eq!(
            runtime.create_checkpoint().await.root,
            replay_runtime.create_checkpoint().await.root,
            "replay must reach play's post-state"
        );
    }

    (play_result, replay_result)
}

/// Assert that play and replay produce consistent results
fn assert_replay_consistency(
    play_result: &EvaluateResult,
    replay_result: &EvaluateResult,
    test_name: &str,
    expect_error: bool,
) {
    if expect_error {
        assert!(
            !play_result.errors.is_empty(),
            "{test_name}: play result should have errors"
        );
        assert!(
            !replay_result.errors.is_empty(),
            "{test_name}: replay result should have errors"
        );
    } else {
        assert!(
            play_result.errors.is_empty(),
            "{test_name}: play result should not have errors: {:?}",
            play_result.errors
        );
        assert!(
            replay_result.errors.is_empty(),
            "{test_name}: replay result should not have errors: {:?}",
            replay_result.errors
        );
    }

    assert_eq!(
        play_result.cost.value, replay_result.cost.value,
        "{test_name}: replay cost ({}) should match play cost ({})",
        replay_result.cost.value, play_result.cost.value
    );
}

// =====================================================
// Basic System Process Tests (no replay)
// These verify the mock services work correctly
// =====================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_gpt4_mock_service_works() {
    let external_services =
        create_test_external_services(OpenAIMockConfig::single_completion("gpt4 completion"));

    let result = evaluate_with_mock_service(
        r#"new output, gpt4(`rho:ai:gpt4`) in { gpt4!("abc", *output) }"#,
        external_services,
    )
    .await;

    assert!(
        result.errors.is_empty(),
        "GPT4 with mock service should not have errors: {:?}",
        result.errors
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_gpt4_mock_error_returns_error() {
    let external_services = create_test_external_services(OpenAIMockConfig::error_on_first_call());

    let result = evaluate_with_mock_service(
        r#"new output, gpt4(`rho:ai:gpt4`) in { gpt4!("abc", *output) }"#,
        external_services,
    )
    .await;

    // The error should be captured by the NonDeterministicProcessFailure mechanism
    assert!(
        !result.errors.is_empty(),
        "GPT4 with error mock should have errors"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_dalle3_mock_service_works() {
    let external_services = create_test_external_services(OpenAIMockConfig::single_dalle3(
        "https://example.com/generated-image.png",
    ));

    let result = evaluate_with_mock_service(
        r#"new output, dalle3(`rho:ai:dalle3`) in { dalle3!("a cat painting", *output) }"#,
        external_services,
    )
    .await;

    assert!(
        result.errors.is_empty(),
        "DALL-E 3 with mock service should not have errors: {:?}",
        result.errors
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_dalle3_mock_error_returns_error() {
    let external_services = create_test_external_services(OpenAIMockConfig::error_on_first_call());

    let result = evaluate_with_mock_service(
        r#"new output, dalle3(`rho:ai:dalle3`) in { dalle3!("a cat painting", *output) }"#,
        external_services,
    )
    .await;

    assert!(
        !result.errors.is_empty(),
        "DALL-E 3 with error mock should have errors"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_tts_mock_service_works() {
    let external_services = create_test_external_services(OpenAIMockConfig::single_tts_audio(
        b"fake audio bytes".to_vec(),
    ));

    let result = evaluate_with_mock_service(
        r#"new output, tts(`rho:ai:textToAudio`) in { tts!("Hello world", *output) }"#,
        external_services,
    )
    .await;

    assert!(
        result.errors.is_empty(),
        "Text-to-audio with mock service should not have errors: {:?}",
        result.errors
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_tts_mock_error_returns_error() {
    let external_services = create_test_external_services(OpenAIMockConfig::error_on_first_call());

    let result = evaluate_with_mock_service(
        r#"new output, tts(`rho:ai:textToAudio`) in { tts!("Hello world", *output) }"#,
        external_services,
    )
    .await;

    assert!(
        !result.errors.is_empty(),
        "Text-to-audio with error mock should have errors"
    );
}

// =====================================================
// Replay Consistency Tests
// These verify play and replay produce identical costs
// (NonDeterministicProcessesSpec)
// =====================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_gpt4_produces_consistent_costs() {
    let external_services =
        create_test_external_services(OpenAIMockConfig::single_completion("gpt4 completion"));

    let (play, replay) = evaluate_and_replay(
        r#"new output, gpt4(`rho:ai:gpt4`) in { gpt4!("abc", *output) }"#,
        Cost::create(i64::MAX, "test".to_string()),
        external_services,
    )
    .await;

    assert_replay_consistency(&play, &replay, "GPT4 replay", false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_gpt4_out_of_phlogistons_consistent_cost() {
    let external_services =
        create_test_external_services(OpenAIMockConfig::single_completion(&"a".repeat(1_000_000)));

    let (play, replay) = evaluate_and_replay(
        r#"new output, gpt4(`rho:ai:gpt4`) in { gpt4!("abc", *output) }"#,
        Cost::create(1000, "test".to_string()),
        external_services,
    )
    .await;

    assert_replay_consistency(&play, &replay, "GPT4 OutOfPhlogistons replay", true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_gpt4_service_error_consistent() {
    let external_services = create_test_external_services(OpenAIMockConfig::error_on_first_call());

    let (play, replay) = evaluate_and_replay(
        r#"new output, gpt4(`rho:ai:gpt4`) in { gpt4!("abc", *output) }"#,
        Cost::create(i64::MAX, "test".to_string()),
        external_services,
    )
    .await;

    assert_replay_consistency(&play, &replay, "GPT4 service error replay", true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_dalle3_produces_consistent_costs() {
    let external_services = create_test_external_services(OpenAIMockConfig::single_dalle3(
        "https://example.com/generated-image.png",
    ));

    let (play, replay) = evaluate_and_replay(
        r#"new output, dalle3(`rho:ai:dalle3`) in { dalle3!("a cat painting", *output) }"#,
        Cost::create(i64::MAX, "test".to_string()),
        external_services,
    )
    .await;

    assert_replay_consistency(&play, &replay, "DALL-E 3 replay", false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_dalle3_service_error_consistent() {
    let external_services = create_test_external_services(OpenAIMockConfig::error_on_first_call());

    let (play, replay) = evaluate_and_replay(
        r#"new output, dalle3(`rho:ai:dalle3`) in { dalle3!("a cat painting", *output) }"#,
        Cost::create(i64::MAX, "test".to_string()),
        external_services,
    )
    .await;

    assert_replay_consistency(&play, &replay, "DALL-E 3 service error replay", true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_tts_produces_consistent_costs() {
    let external_services = create_test_external_services(OpenAIMockConfig::single_tts_audio(
        b"fake audio bytes".to_vec(),
    ));

    let (play, replay) = evaluate_and_replay(
        r#"new output, tts(`rho:ai:textToAudio`) in { tts!("Hello world", *output) }"#,
        Cost::create(i64::MAX, "test".to_string()),
        external_services,
    )
    .await;

    assert_replay_consistency(&play, &replay, "Text-to-audio replay", false);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_tts_service_error_consistent() {
    let external_services = create_test_external_services(OpenAIMockConfig::error_on_first_call());

    let (play, replay) = evaluate_and_replay(
        r#"new output, tts(`rho:ai:textToAudio`) in { tts!("Hello world", *output) }"#,
        Cost::create(i64::MAX, "test".to_string()),
        external_services,
    )
    .await;

    assert_replay_consistency(&play, &replay, "Text-to-audio service error replay", true);
}

// =====================================================
// Repeated calls with one datum
// Each call answers differently, so replay must give every call the output
// play recorded for that call. The calls run in parallel and the loops end at
// out-of-phlo, where scheduling decides which call is cut short, so each case
// runs several times.
// =====================================================

const REPEATED_CALL_RUNS: usize = 20;

async fn replay_repeated_gpt4_calls(term: &str, phlo: i64, test_name: &str, expect_error: bool) {
    for _ in 0..REPEATED_CALL_RUNS {
        let calls = Arc::new(AtomicUsize::new(0));
        let external_services = create_test_external_services(
            OpenAIMockConfig::numbered_completions("completion ", calls.clone()),
        );

        let (play, replay) = evaluate_and_replay_counting(
            term,
            Cost::create(phlo, "test".to_string()),
            external_services,
            Some(&calls),
        )
        .await;

        assert!(
            calls.load(Ordering::SeqCst) > 1,
            "{test_name}: the service must answer more than once"
        );
        assert_replay_consistency(&play, &replay, test_name, expect_error);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_parallel_gpt4_calls_with_one_datum_is_consistent() {
    replay_repeated_gpt4_calls(
        r#"new output, gpt4(`rho:ai:gpt4`) in {
            gpt4!("abc", *output) | gpt4!("abc", *output) | gpt4!("abc", *output)
        }"#,
        i64::MAX,
        "parallel calls",
        false,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_a_loop_of_gpt4_calls_until_out_of_phlo_is_consistent() {
    replay_repeated_gpt4_calls(
        r#"new output, gpt4(`rho:ai:gpt4`), loop in {
            contract loop(@n) = { gpt4!("abc", *output) | loop!(n + 1) } | loop!(0)
        }"#,
        200_000,
        "loop of calls",
        true,
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_a_persistent_gpt4_send_until_out_of_phlo_is_consistent() {
    replay_repeated_gpt4_calls(
        r#"new output, gpt4(`rho:ai:gpt4`) in { gpt4!!("abc", *output) }"#,
        200_000,
        "persistent send",
        true,
    )
    .await;
}
