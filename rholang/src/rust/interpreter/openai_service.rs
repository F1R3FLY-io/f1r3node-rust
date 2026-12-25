// See rholang/src/main/scala/coop/rchain/rholang/externalservices/OpenAIService.scala
// Ported from Scala PR #123 and #140
//
// This module provides OpenAI integration with configuration support.
// Uses enum-based dispatch instead of trait objects for async compatibility.

use std::env;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dotenv::dotenv;
use openai_api_rs::v1::api::OpenAIClient;
use openai_api_rs::v1::audio::{self, AudioSpeechRequest, TTS_1};
use openai_api_rs::v1::chat_completion::{self, ChatCompletionRequest};
use openai_api_rs::v1::common::GPT4_O_MINI;
use openai_api_rs::v1::image::ImageGenerationRequest;

use super::errors::InterpreterError;

/// Configuration for OpenAI service
/// Matches Scala HOCON config structure from PR #123:
/// ```hocon
/// openai {
///   enabled = false
///   api-key = ""
///   validate-api-key = true
///   validation-timeout-sec = 15
/// }
/// ```
const DEFAULT_VALIDATE_API_KEY: bool = true;
const DEFAULT_VALIDATION_TIMEOUT_SEC: u64 = 15;

#[derive(Clone, Debug)]
pub struct OpenAIConfig {
    /// Whether OpenAI service is enabled
    /// Priority: 1. OPENAI_ENABLED env, 2. config file, 3. default (false)
    pub enabled: bool,
    /// API key for OpenAI (only required if enabled)
    /// Priority: 1. config file, 2. OPENAI_API_KEY env, 3. OPENAI_SCALA_CLIENT_API_KEY env
    pub api_key: Option<String>,
    /// Whether to validate API key at startup by calling a lightweight endpoint
    /// Default: true
    pub validate_api_key: bool,
    /// Timeout for API key validation call in seconds
    /// Default: 15
    pub validation_timeout_sec: u64,
}

impl OpenAIConfig {
    /// Load configuration from environment variables only
    /// Matches Scala resolution logic from OpenAIServiceImpl
    /// Use this when no HOCON config is available
    pub fn from_env() -> Self {
        // Use empty config values as base, let env vars take priority
        Self::from_config_values(
            false,
            String::new(),
            DEFAULT_VALIDATE_API_KEY,
            DEFAULT_VALIDATION_TIMEOUT_SEC,
        )
    }

    /// Load configuration merging HOCON config values with environment variables
    /// Priority order per Issue #127:
    /// - enabled: 1. OPENAI_ENABLED env, 2. config value, 3. default (false)
    /// - api_key: 1. OPENAI_API_KEY env, 2. OPENAI_SCALA_CLIENT_API_KEY env, 3. config value
    /// - validate_api_key: 1. OPENAI_VALIDATE_API_KEY env, 2. config value, 3. default (true)
    /// - validation_timeout_sec: 1. OPENAI_VALIDATION_TIMEOUT_SEC env, 2. config value, 3. default (15)
    pub fn from_config_values(
        config_enabled: bool,
        config_api_key: String,
        config_validate_api_key: bool,
        config_validation_timeout_sec: u64,
    ) -> Self {
        dotenv().ok();

        // enabled: env var takes priority over config
        let enabled = parse_bool_env("OPENAI_ENABLED").unwrap_or(config_enabled);

        // api_key: env var takes priority, then config
        let api_key = if enabled {
            let key = env::var("OPENAI_API_KEY")
                .ok()
                .filter(|k| !k.is_empty())
                .or_else(|| {
                    if !config_api_key.is_empty() {
                        Some(config_api_key.clone())
                    } else {
                        None
                    }
                });

            if key.is_none() {
                tracing::error!(
                    "OpenAI is enabled but no API key provided. \
                     Set OPENAI_API_KEY environment variable, \
                     or configure 'openai.api-key' in the config file."
                );
                panic!(
                    "OpenAI API key is not configured. Provide it via env var OPENAI_API_KEY \
                     or openai.api-key config when openai is enabled."
                );
            }
            key
        } else {
            None
        };

        let validate_api_key = config_validate_api_key;
        let validation_timeout_sec = config_validation_timeout_sec;

        Self {
            enabled,
            api_key,
            validate_api_key,
            validation_timeout_sec,
        }
    }

    /// Create a disabled configuration
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            api_key: None,
            validate_api_key: DEFAULT_VALIDATE_API_KEY,
            validation_timeout_sec: DEFAULT_VALIDATION_TIMEOUT_SEC,
        }
    }

    /// Create a test configuration with specified settings
    #[cfg(test)]
    pub fn for_test(enabled: bool, api_key: Option<String>) -> Self {
        Self {
            enabled,
            api_key,
            validate_api_key: false, // Skip validation in tests
            validation_timeout_sec: 5,
        }
    }
}

/// Parse boolean environment variable with Scala-compatible values
/// Accepts: true/false, 1/0, yes/no, on/off (case insensitive)
pub fn parse_bool_env(name: &str) -> Option<bool> {
    env::var(name).ok().and_then(|v| {
        match v.to_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Some(true),
            "false" | "0" | "no" | "off" => Some(false),
            _ => None, // Invalid values return None
        }
    })
}

/// Validate API key by calling a lightweight endpoint (models list).
/// Matches Scala's OpenAIServiceImpl.validateApiKeyOrFail behavior.
///
/// This function panics if validation fails, failing fast at startup
/// rather than at first use.
fn validate_api_key_or_fail_sync(api_key: &str, timeout_sec: u64) {
    use std::thread;

    let api_key = api_key.to_string();
    let timeout = Duration::from_secs(timeout_sec);

    // Run validation in blocking context since we're called during initialization
    let result = thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("Failed to create tokio runtime for validation");

        rt.block_on(async { tokio::time::timeout(timeout, validate_api_key_async(&api_key)).await })
    })
    .join();

    match result {
        Ok(Ok(Ok(model_count))) => {
            tracing::info!(
                "OpenAI API key validated ({} models available)",
                model_count
            );
        }
        Ok(Ok(Err(e))) => {
            tracing::error!(error = %e, "OpenAI API key validation failed");
            panic!(
                "OpenAI API key validation failed. Check 'openai.api-key' or \
                 'OPENAI_API_KEY' or 'OPENAI_SCALA_CLIENT_API_KEY'. Error: {}",
                e
            );
        }
        Ok(Err(_)) => {
            tracing::error!(timeout_sec, "OpenAI API key validation timed out");
            panic!(
                "OpenAI API key validation timed out after {} seconds. \
                 Check network connectivity or increase validation-timeout-sec.",
                timeout_sec
            );
        }
        Err(_) => {
            panic!("OpenAI API key validation thread panicked");
        }
    }
}

/// Async helper to validate API key by listing models
async fn validate_api_key_async(api_key: &str) -> Result<usize, String> {
    let mut client = OpenAIClient::builder()
        .with_api_key(api_key.to_string())
        .build()
        .map_err(|e| format!("Failed to build OpenAI client: {}", e))?;

    // Use list_model to validate the API key (lightweight endpoint)
    // This matches Scala's service.listModels call
    match client.list_models().await {
        Ok(response) => Ok(response.data.len()),
        Err(e) => Err(format!("API call failed: {}", e)),
    }
}

/// Mock configuration for OpenAI service
#[derive(Clone)]
pub struct OpenAIMockConfig {
    pub gpt4_response: Option<Result<String, String>>,
    pub dalle3_response: Option<Result<String, String>>,
    pub tts_response: Option<Result<Vec<u8>, String>>,
    /// Counts GPT4 calls; when set, each completion ends with its call number.
    pub gpt4_calls: Option<Arc<AtomicUsize>>,
}

impl OpenAIMockConfig {
    /// Create mock that returns a single GPT4 completion
    pub fn single_completion(text: &str) -> Self {
        Self {
            gpt4_response: Some(Ok(text.to_string())),
            dalle3_response: None,
            tts_response: None,
            gpt4_calls: None,
        }
    }

    /// Create mock whose GPT4 completions are `text` followed by the call
    /// number, counted in `calls`.
    pub fn numbered_completions(text: &str, calls: Arc<AtomicUsize>) -> Self {
        Self {
            gpt4_calls: Some(calls),
            ..Self::single_completion(text)
        }
    }

    /// Create mock that returns a single DALL-E 3 image URL
    pub fn single_dalle3(url: &str) -> Self {
        Self {
            gpt4_response: None,
            dalle3_response: Some(Ok(url.to_string())),
            tts_response: None,
            gpt4_calls: None,
        }
    }

    /// Create mock that returns TTS audio bytes
    pub fn single_tts_audio(audio: Vec<u8>) -> Self {
        Self {
            gpt4_response: None,
            dalle3_response: None,
            tts_response: Some(Ok(audio)),
            gpt4_calls: None,
        }
    }

    /// Create mock that returns an error on first call
    pub fn error_on_first_call() -> Self {
        Self {
            gpt4_response: Some(Err("Mock error on first call".to_string())),
            dalle3_response: Some(Err("Mock error on first call".to_string())),
            tts_response: Some(Err("Mock error on first call".to_string())),
            gpt4_calls: None,
        }
    }
}

/// OpenAI service implementation using enum dispatch for async compatibility
/// This avoids the dyn-compatibility issues with async trait methods
#[derive(Clone)]
pub enum OpenAIService {
    /// Real implementation that calls OpenAI API
    Real(Arc<tokio::sync::Mutex<OpenAIClient>>),
    /// NoOp implementation that returns empty results
    NoOp,
    /// Mock implementation for testing
    Mock(OpenAIMockConfig),
}

impl OpenAIService {
    /// Create a new real OpenAI service with the given API key
    /// Note: Call validate_api_key_or_fail separately if validation is needed
    pub fn new_real(api_key: &str) -> Self {
        let client = OpenAIClient::builder()
            .with_api_key(api_key.to_string())
            .build()
            .expect("Failed to build OpenAI client");

        tracing::info!("OpenAI service initialized successfully");
        Self::Real(Arc::new(tokio::sync::Mutex::new(client)))
    }

    /// Create a NoOp service
    pub fn new_noop() -> Self {
        tracing::debug!("NoOpOpenAIService created - OpenAI functionality is disabled");
        Self::NoOp
    }

    /// Create from configuration with optional validation
    /// Matches Scala OpenAIServiceImpl.instance behavior
    pub fn from_config(config: &OpenAIConfig) -> Self {
        if config.enabled {
            if let Some(ref api_key) = config.api_key {
                let service = Self::new_real(api_key);

                // Validate API key if configured (matches Scala validateApiKeyOrFail)
                if config.validate_api_key {
                    validate_api_key_or_fail_sync(api_key, config.validation_timeout_sec);
                }

                service
            } else {
                Self::new_noop()
            }
        } else {
            Self::new_noop()
        }
    }

    /// Check if this service is enabled
    pub fn is_enabled(&self) -> bool { matches!(self, Self::Real(_)) }

    /// Create audio speech from text (text-to-speech)
    /// Returns the raw audio bytes for use as non-deterministic produce output
    pub async fn create_audio_speech(
        &self,
        input: &str,
        output_path: &str,
    ) -> Result<Vec<u8>, InterpreterError> {
        match self {
            Self::Real(client) => {
                let request = AudioSpeechRequest::new(
                    TTS_1.to_string(),
                    input.to_string(),
                    audio::VOICE_SHIMMER.to_string(),
                    output_path.to_string(),
                );

                let mut client = client.lock().await;
                let response = client.audio_speech(request).await?;
                if !response.result {
                    return Err(InterpreterError::OpenAIError(format!(
                        "Failed to create audio speech: {:?}",
                        response.headers
                    )));
                }
                let bytes = tokio::fs::read(&output_path).await.map_err(|e| {
                    InterpreterError::OpenAIError(format!(
                        "Failed to read audio file {}: {}",
                        output_path, e
                    ))
                })?;
                let _ = tokio::fs::remove_file(&output_path).await;
                Ok(bytes)
            }
            Self::NoOp => {
                tracing::debug!(
                    "OpenAI service is disabled - ttsCreateAudioSpeech request ignored"
                );
                Ok(vec![])
            }
            Self::Mock(config) => match &config.tts_response {
                Some(Ok(bytes)) => Ok(bytes.clone()),
                Some(Err(e)) => Err(InterpreterError::OpenAIError(e.clone())),
                None => Ok(vec![]),
            },
        }
    }

    /// Create image using DALL-E 3
    pub async fn dalle3_create_image(&self, prompt: &str) -> Result<String, InterpreterError> {
        match self {
            Self::Real(client) => {
                let request = ImageGenerationRequest {
                    prompt: prompt.to_string(),
                    model: Some("dall-e-3".to_string()),
                    n: Some(1),
                    size: Some("1024x1024".to_string()),
                    response_format: Some("url".to_string()),
                    user: None,
                };

                let mut client = client.lock().await;
                let response = client.image_generation(request).await?;
                let image_url = response.data[0].url.clone();
                Ok(image_url)
            }
            Self::NoOp => {
                tracing::debug!("OpenAI service is disabled - dalle3CreateImage request ignored");
                Ok(String::new())
            }
            Self::Mock(config) => match &config.dalle3_response {
                Some(Ok(url)) => Ok(url.clone()),
                Some(Err(e)) => Err(InterpreterError::OpenAIError(e.clone())),
                None => Ok(String::new()),
            },
        }
    }

    /// Get text completion using GPT-4
    pub async fn gpt4_chat_completion(&self, prompt: &str) -> Result<String, InterpreterError> {
        match self {
            Self::Real(client) => {
                let request = ChatCompletionRequest::new(GPT4_O_MINI.to_string(), vec![
                    chat_completion::ChatCompletionMessage {
                        role: chat_completion::MessageRole::user,
                        content: chat_completion::Content::Text(prompt.to_string()),
                        name: None,
                        tool_calls: None,
                        tool_call_id: None,
                    },
                ]);

                let mut client = client.lock().await;
                let response = client.chat_completion(request).await?;
                let answer = response.choices[0]
                    .message
                    .content
                    .clone()
                    .unwrap_or_else(|| "No answer".to_string());

                Ok(answer)
            }
            Self::NoOp => {
                tracing::debug!("OpenAI service is disabled - gpt4TextCompletion request ignored");
                Ok(String::new())
            }
            Self::Mock(config) => match &config.gpt4_response {
                Some(Ok(text)) => Ok(match &config.gpt4_calls {
                    Some(calls) => format!("{text}{}", calls.fetch_add(1, Ordering::SeqCst)),
                    None => text.clone(),
                }),
                Some(Err(e)) => Err(InterpreterError::OpenAIError(e.clone())),
                None => Ok(String::new()),
            },
        }
    }
}

/// Type alias for thread-safe OpenAI service
pub type SharedOpenAIService = Arc<tokio::sync::Mutex<OpenAIService>>;

/// Create a shared OpenAI service based on configuration
pub fn create_openai_service(config: &OpenAIConfig) -> SharedOpenAIService {
    Arc::new(tokio::sync::Mutex::new(OpenAIService::from_config(config)))
}

/// Create a NoOp OpenAI service
pub fn create_noop_openai_service() -> SharedOpenAIService {
    Arc::new(tokio::sync::Mutex::new(OpenAIService::new_noop()))
}

/// Create a Mock OpenAI service for testing
pub fn create_mock_openai_service(config: OpenAIMockConfig) -> SharedOpenAIService {
    Arc::new(tokio::sync::Mutex::new(OpenAIService::Mock(config)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_disabled_config() {
        let config = OpenAIConfig::disabled();
        assert!(!config.enabled);
        assert!(config.api_key.is_none());
    }

    #[test]
    fn test_noop_service() {
        let service = OpenAIService::new_noop();
        assert!(!service.is_enabled());
    }

    #[tokio::test]
    async fn test_noop_service_returns_empty() {
        let service = OpenAIService::new_noop();

        assert!(service
            .create_audio_speech("test", "test.mp3")
            .await
            .is_ok());
        assert_eq!(service.dalle3_create_image("test").await.unwrap(), "");
        assert_eq!(service.gpt4_chat_completion("test").await.unwrap(), "");
    }

    #[tokio::test]
    async fn mock_single_completion_answers_gpt4_only() {
        let service = OpenAIService::Mock(OpenAIMockConfig::single_completion("answer"));
        assert!(!service.is_enabled());
        assert_eq!(service.gpt4_chat_completion("q").await.unwrap(), "answer");
        assert_eq!(service.dalle3_create_image("q").await.unwrap(), "");
        assert_eq!(
            service.create_audio_speech("q", "out.mp3").await.unwrap(),
            Vec::<u8>::new()
        );
    }

    #[tokio::test]
    async fn mock_single_dalle3_answers_image_only() {
        let service = OpenAIService::Mock(OpenAIMockConfig::single_dalle3("http://image"));
        assert_eq!(
            service.dalle3_create_image("q").await.unwrap(),
            "http://image"
        );
        assert_eq!(service.gpt4_chat_completion("q").await.unwrap(), "");
    }

    #[tokio::test]
    async fn mock_single_tts_answers_audio_only() {
        let service = OpenAIService::Mock(OpenAIMockConfig::single_tts_audio(vec![1, 2, 3]));
        assert_eq!(
            service.create_audio_speech("q", "out.mp3").await.unwrap(),
            vec![1, 2, 3]
        );
        assert_eq!(service.dalle3_create_image("q").await.unwrap(), "");
    }

    #[tokio::test]
    async fn mock_error_config_fails_every_endpoint() {
        let service = OpenAIService::Mock(OpenAIMockConfig::error_on_first_call());
        assert!(matches!(
            service.gpt4_chat_completion("q").await,
            Err(InterpreterError::OpenAIError(_))
        ));
        assert!(matches!(
            service.dalle3_create_image("q").await,
            Err(InterpreterError::OpenAIError(_))
        ));
        assert!(matches!(
            service.create_audio_speech("q", "out.mp3").await,
            Err(InterpreterError::OpenAIError(_))
        ));
    }

    #[test]
    fn from_config_returns_noop_when_disabled_or_keyless() {
        let disabled = OpenAIService::from_config(&OpenAIConfig::disabled());
        assert!(!disabled.is_enabled());

        let keyless_enabled = OpenAIService::from_config(&OpenAIConfig::for_test(true, None));
        assert!(!keyless_enabled.is_enabled());
    }

    #[tokio::test]
    async fn shared_service_constructors_wrap_the_expected_variants() {
        let noop = create_noop_openai_service();
        assert!(!noop.lock().await.is_enabled());

        let from_config = create_openai_service(&OpenAIConfig::disabled());
        assert!(!from_config.lock().await.is_enabled());

        let mock = create_mock_openai_service(OpenAIMockConfig::single_completion("m"));
        assert_eq!(
            mock.lock().await.gpt4_chat_completion("q").await.unwrap(),
            "m"
        );
    }

    #[test]
    fn parse_bool_env_accepts_scala_compatible_values() {
        let var = "RHOLANG_TEST_OPENAI_PARSE_BOOL";
        assert_eq!(parse_bool_env(var), None);

        for (value, expected) in [
            ("true", Some(true)),
            ("TRUE", Some(true)),
            ("1", Some(true)),
            ("yes", Some(true)),
            ("on", Some(true)),
            ("false", Some(false)),
            ("0", Some(false)),
            ("no", Some(false)),
            ("OFF", Some(false)),
            ("maybe", None),
        ] {
            env::set_var(var, value);
            assert_eq!(parse_bool_env(var), expected, "value {value}");
        }
        env::remove_var(var);
    }

    #[test]
    fn for_test_config_skips_validation() {
        let config = OpenAIConfig::for_test(true, Some("key".to_string()));
        assert!(config.enabled);
        assert_eq!(config.api_key, Some("key".to_string()));
        assert!(!config.validate_api_key);
    }
}
