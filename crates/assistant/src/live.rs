//! The real services. Claude writes through Anthropic's own client; OpenAI draws pictures through
//! its images endpoint. Both block the calling thread, which is a background job in the app.

use base64::Engine as _;

use crate::prompt::{Effort, Prompt};
use crate::{Error, Provider, Secret, Transport};

/// The Claude model. One place to change it.
pub const CLAUDE_MODEL: &str = "claude-opus-5-5";
/// The image model. OpenAI's images guide, checked on 2026-12-20, offers `gpt-image-2.6-flare`
/// (fast) and `gpt-image-2.6-sunburst` (detail); a slide background does not need the detail.
/// <https://developers.openai.com/api/reference/resources/images/methods/generate/>
pub const IMAGE_MODEL: &str = "gpt-image-2.6-flare";
const IMAGE_QUALITY: &str = "medium";
const IMAGE_URL: &str = "https://api.openai.com/v1/images/generations";
/// Room for a 40-slide deck with notes, within the client's time limit for a single reply.
const MAX_TOKENS: i64 = 16000;

/// Sends requests to the real services.
#[derive(Debug, Clone, Copy, Default)]
pub struct Live;

impl Transport for Live {
    fn send(&self, provider: Provider, key: &Secret, prompt: &Prompt) -> Result<String, Error> {
        match provider {
            Provider::Claude => claude(key, prompt, &Options::default()).and_then(checked),
            Provider::OpenAi => Err(Error::BadReply("slides are written by Claude".to_owned())),
        }
    }

    fn picture(&self, key: &Secret, description: &str, width: u32, height: u32) -> Result<Vec<u8>, Error> {
        picture(key, description, width, height, IMAGE_URL)
    }
}

/// How a Claude request is sent. The app always uses the default; the live check changes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// Another address for the API, or `None` for Anthropic's own.
    pub base_url: Option<String>,
    pub max_tokens: i64,
    /// Retries after a lost connection or a busy service; `None` keeps the client's default.
    pub max_retries: Option<u32>,
}

impl Default for Options {
    fn default() -> Self {
        Self { base_url: None, max_tokens: MAX_TOKENS, max_retries: None }
    }
}

/// One answered Claude request: the reply and what it cost. Holds nothing of the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exchange {
    pub text: String,
    /// The model that answered, which differs from [`CLAUDE_MODEL`] when the service fell back.
    pub model: String,
    /// `end_turn`, `max_tokens`, `refusal` and so on, or empty when the service gave none.
    pub stop_reason: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
}

impl Exchange {
    fn from_message(message: &anthropic::types::beta::messages::BetaMessage) -> Self {
        Self {
            text: message.text(),
            model: message.model.to_string(),
            stop_reason: message.stop_reason.as_ref().map(|r| r.as_str().to_owned()).unwrap_or_default(),
            input_tokens: message.usage.input_tokens,
            output_tokens: message.usage.output_tokens,
        }
    }
}

/// The reply's text, or the error its stop reason means.
pub fn checked(exchange: Exchange) -> Result<String, Error> {
    match exchange.stop_reason.as_str() {
        "refusal" => Err(Error::Refused),
        "max_tokens" | "model_context_window_exceeded" => Err(Error::CutOff),
        _ => Ok(exchange.text),
    }
}

/// Sends `prompt` to Claude and returns the answer, whatever its stop reason.
pub fn claude(key: &Secret, prompt: &Prompt, options: &Options) -> Result<Exchange, Error> {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| Error::Network(e.to_string()))?;
    runtime.block_on(claude_request(key, prompt, options))
}

async fn claude_request(key: &Secret, prompt: &Prompt, options: &Options) -> Result<Exchange, Error> {
    use anthropic::types::beta::messages::{
        BetaEffortLevel, BetaFallbacksParam, BetaMessageParam, BetaOutputConfig, BetaThinkingConfigAdaptive, MessageCreateParams,
    };
    let mut builder = anthropic::Client::builder().api_key(key.expose());
    if let Some(url) = &options.base_url {
        builder = builder.base_url(url.as_str());
    }
    if let Some(retries) = options.max_retries {
        builder = builder.max_retries(retries);
    }
    let client = builder.build().map_err(|_| Error::Network(String::new()))?;
    let effort = match prompt.effort {
        Effort::Low => BetaEffortLevel::Low,
        Effort::Medium => BetaEffortLevel::Medium,
    };
    let params = MessageCreateParams::new(CLAUDE_MODEL, [BetaMessageParam::user(prompt.user.as_str())], options.max_tokens)
        .system(prompt.system.as_str())
        .thinking(BetaThinkingConfigAdaptive::new())
        .output_config(BetaOutputConfig::new().effort(effort))
        .add_beta("server-side-fallback-2026-07-01")
        .fallbacks(BetaFallbacksParam::Default);
    let message = client.beta().messages().create(params).await.map_err(claude_error)?;
    Ok(Exchange::from_message(&message))
}

fn claude_error(error: anthropic::CallError) -> Error {
    use anthropic::ApiErrorKind;
    match &error {
        anthropic::CallError::Api(api) => match api.kind() {
            ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => Error::Unauthorised,
            ApiErrorKind::RateLimit | ApiErrorKind::Overloaded => Error::RateLimited,
            _ => Error::BadReply(String::new()),
        },
        anthropic::CallError::Decode(_) => Error::BadReply(String::new()),
        _ => Error::Network(String::new()),
    }
}

/// The request body for one picture.
pub(crate) fn picture_body(description: &str, width: u32, height: u32) -> serde_json::Value {
    serde_json::json!({
        "model": IMAGE_MODEL,
        "prompt": format!(
            "A presentation slide background, full bleed, no text, letters, numbers, logos or watermarks. {description}"
        ),
        "size": format!("{width}x{height}"),
        "quality": IMAGE_QUALITY,
        "n": 1,
    })
}

/// Draws one picture at `url` (OpenAI's address in the app; another in the live check).
pub fn picture(key: &Secret, description: &str, width: u32, height: u32, url: &str) -> Result<Vec<u8>, Error> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(15)))
        .timeout_recv_response(Some(std::time::Duration::from_secs(300)))
        .timeout_recv_body(Some(std::time::Duration::from_secs(300)))
        .http_status_as_error(false)
        // The operating system's own certificate store: ureq is built without bundled roots, and
        // without this setting it refuses to connect at all.
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .build()
        .into();
    let mut response = agent
        .post(url)
        .header("Authorization", format!("Bearer {}", key.expose()))
        .send_json(picture_body(description, width, height))
        .map_err(|_| Error::Network(String::new()))?;
    let status = response.status().as_u16();
    let value: serde_json::Value = response.body_mut().read_json().unwrap_or(serde_json::Value::Null);
    picture_reply(status, &value)
}

/// The PNG in an images reply, or the error the reply means.
pub(crate) fn picture_reply(status: u16, value: &serde_json::Value) -> Result<Vec<u8>, Error> {
    match status {
        200..=299 => {}
        401 | 403 => return Err(Error::Unauthorised),
        429 => return Err(Error::RateLimited),
        _ => {
            let code = value.pointer("/error/code").and_then(serde_json::Value::as_str).unwrap_or_default();
            if code.contains("moderation") || code.contains("content_policy") {
                return Err(Error::Refused);
            }
            return Err(Error::BadReply(format!("status {status}")));
        }
    }
    let b64 = value.pointer("/data/0/b64_json").and_then(serde_json::Value::as_str).ok_or_else(|| Error::BadReply("no picture".to_owned()))?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).map_err(|_| Error::BadReply("picture not base64".to_owned()))?;
    if bytes.len() < 8 {
        return Err(Error::BadReply("empty picture".to_owned()));
    }
    Ok(bytes)
}

#[cfg(test)]
mod network {
    use super::*;

    /// Reaches OpenAI over TLS with a made-up key: the answer must be the service refusing the
    /// key, not a failure to connect. Free; needs the network, so it is ignored by default.
    #[test]
    #[ignore = "needs the network"]
    fn openai_is_reached_over_tls() {
        assert_eq!(picture(&Secret::new("sk-not-a-real-key-000000000000"), "x", 1536, 864, IMAGE_URL), Err(Error::Unauthorised));
    }
}
