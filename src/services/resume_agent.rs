//! Reads a 履歴書 / 職務経歴書 into structured candidate data: jobins-api's ResumeIntelligenceAgent, with the same
//! schema, its prompt (in English) and the same provider failover, sent as Laravel AI's Gemini and OpenRouter gateways do.

use std::sync::LazyLock;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use laravel::http::client;
use laravel::time::ExactDuration;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::services::{Gemini, OpenRouter, ResumeAgent};
use crate::models::TokenUsage;
use crate::services::agent_models::ModelChoice;
use crate::support::resumes::Parsed;

const INSTRUCTIONS: &str = include_str!("../../resources/prompts/resume-intelligence-agent.md");

static SCHEMA: LazyLock<Value> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../resources/schemas/resume-intelligence-agent.json"))
        .expect("the resume agent's schema is valid JSON")
});

/// The prompt, schema and instructions an answer was read with, so a cached answer is never served once they change.
pub static FINGERPRINT: LazyLock<String> = LazyLock::new(|| {
    let mut hasher = Sha256::new();
    hasher.update(INSTRUCTIONS);
    hasher.update(SCHEMA.to_string());

    hex::encode(hasher.finalize())
});

/// Seconds left, past the agent's own timeouts, to normalise the answer, write the logs and respond.
const TIME_LIMIT_MARGIN: Duration = Duration::from_secs(30);

pub const AGENT: &str = "resume";

/// A PDF to attach to the prompt.
pub struct Document {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// The structured answer, and the provider and model that gave it.
pub struct Answer {
    pub parsed: Parsed,
    pub provider: String,
    pub model: String,
    pub usage: TokenUsage,
}

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("no API key is set for the {0} provider")]
    MissingKey(&'static str),
    #[error("the {0} provider is not supported")]
    UnsupportedProvider(String),
    #[error(transparent)]
    Http(#[from] client::Error),
    #[error("{provider} answered with an error: {message}")]
    Provider { provider: &'static str, message: String },
    #[error("the answer does not fit the schema: {0}")]
    Decode(#[from] serde_json::Error),
}

impl AgentError {
    /// The kind of failure, logged in place of an exception class.
    pub fn kind(&self) -> &'static str {
        match self {
            AgentError::MissingKey(_) => "AgentError::MissingKey",
            AgentError::UnsupportedProvider(_) => "AgentError::UnsupportedProvider",
            AgentError::Http(_) => "AgentError::Http",
            AgentError::Provider { .. } => "AgentError::Provider",
            AgentError::Decode(_) => "AgentError::Decode",
        }
    }
}

struct Reply {
    text: String,
    usage: TokenUsage,
}

impl ResumeAgent {
    /// The configured provider and model, and the fallback's when both are set.
    pub fn configured_choice(&self) -> ModelChoice {
        let has_fallback = !self.fallback_provider.is_empty() && !self.fallback_model.is_empty();

        ModelChoice {
            provider: self.provider.clone(),
            model: self.model.clone(),
            fallback: has_fallback.then(|| (self.fallback_provider.clone(), self.fallback_model.clone())),
        }
    }

    /// How long a parse may take: the agent's timeout for a provider and a fallback, as an admin may add a fallback
    /// in the database after the routes are built, and a margin to respond.
    pub fn request_limit(&self) -> ExactDuration {
        ExactDuration::from(*self.timeout * 2 + TIME_LIMIT_MARGIN)
    }

    /// Reads the documents in one prompt, trying each of the choice's providers in turn until one answers.
    pub async fn prompt(
        &self,
        choice: &ModelChoice,
        prompt: &str,
        documents: &[Document],
    ) -> Result<Answer, AgentError> {
        let mut failure = None;

        for (provider, model) in choice.models() {
            match self.prompt_with(provider, model, prompt, documents).await {
                Ok(parsed) => return Ok(parsed),
                Err(error) => {
                    tracing::warn!(provider, model, reason = %error, "A resume agent provider failed.");
                    failure = Some(error);
                }
            }
        }

        Err(failure.expect("the resume agent always has a provider"))
    }

    async fn prompt_with(
        &self,
        provider: &str,
        model: &str,
        prompt: &str,
        documents: &[Document],
    ) -> Result<Answer, AgentError> {
        let reply = match provider {
            "gemini" => self.gemini(model, prompt, documents).await?,
            "openrouter" => self.openrouter(model, prompt, documents).await?,
            other => return Err(AgentError::UnsupportedProvider(other.to_string())),
        };

        Ok(Answer {
            parsed: serde_json::from_str(without_code_fence(&reply.text))?,
            provider: provider.to_string(),
            model: model.to_string(),
            usage: reply.usage,
        })
    }

    async fn gemini(&self, model: &str, prompt: &str, documents: &[Document]) -> Result<Reply, AgentError> {
        let config = laravel::config();
        let gemini = config.section::<Gemini>();
        let key = api_key(&gemini.key, "gemini")?;

        let mut content = vec![json!({ "type": "text", "text": prompt })];
        content.extend(documents.iter().map(|document| {
            json!({ "type": "document", "mime_type": "application/pdf", "data": BASE64.encode(&document.bytes) })
        }));

        let body = json!({
            "model": model,
            "input": [{ "type": "user_input", "content": content }],
            "store": false,
            "system_instruction": INSTRUCTIONS.trim(),
            "response_format": { "type": "text", "mime_type": "application/json", "schema": SCHEMA.clone() },
            "generation_config": { "temperature": 0 },
        });

        let data: Value = client::post(format!("{}/interactions", gemini.url.trim_end_matches('/')))
            .header("x-goog-api-key", key)
            .json(body)
            .timeout(self.timeout)
            .ensure_successful()
            .await?
            .json()?;

        if let Some(message) = gemini_failure(&data) {
            return Err(AgentError::Provider {
                provider: "gemini",
                message,
            });
        }

        Ok(Reply {
            text: gemini_text(&data),
            usage: gemini_usage(&data),
        })
    }

    async fn openrouter(&self, model: &str, prompt: &str, documents: &[Document]) -> Result<Reply, AgentError> {
        let config = laravel::config();
        let openrouter = config.section::<OpenRouter>();
        let key = api_key(&openrouter.key, "openrouter")?;

        let mut content = vec![json!({ "type": "text", "text": prompt })];
        content.extend(documents.iter().map(|document| {
            json!({
                "type": "file",
                "file": {
                    "filename": document.name,
                    "file_data": format!("data:application/pdf;base64,{}", BASE64.encode(&document.bytes)),
                },
            })
        }));

        let body = json!({
            "model": model,
            "messages": [
                { "role": "system", "content": INSTRUCTIONS.trim() },
                { "role": "user", "content": content },
            ],
            "response_format": {
                "type": "json_schema",
                "json_schema": { "name": "schema_definition", "schema": SCHEMA.clone(), "strict": false },
            },
            "temperature": 0,
        });

        let data: Value = client::post(format!("{}/chat/completions", openrouter.url.trim_end_matches('/')))
            .token(key)
            .json(body)
            .timeout(self.timeout)
            .ensure_successful()
            .await?
            .json()?;

        match data["choices"][0]["message"]["content"].as_str() {
            Some(text) => Ok(Reply {
                text: text.to_string(),
                usage: openrouter_usage(&data),
            }),
            None => Err(AgentError::Provider {
                provider: "openrouter",
                message: data["error"]["message"].as_str().unwrap_or("no answer").to_string(),
            }),
        }
    }
}

fn api_key<'a>(key: &'a Option<String>, provider: &'static str) -> Result<&'a str, AgentError> {
    key.as_deref()
        .filter(|key| !key.is_empty())
        .ok_or(AgentError::MissingKey(provider))
}

/// An interaction that errored, failed or was cancelled, as Laravel AI's Gemini gateway reads one.
fn gemini_failure(data: &Value) -> Option<String> {
    if let Some(error) = data.get("error") {
        return Some(error["message"].as_str().unwrap_or("unknown Gemini error").to_string());
    }

    match data["status"].as_str() {
        Some(status @ ("failed" | "cancelled")) => {
            Some(data["errors"][0]["message"].as_str().unwrap_or(status).to_string())
        }
        _ => None,
    }
}

fn gemini_text(data: &Value) -> String {
    let steps = data["steps"].as_array().into_iter().flatten();

    steps
        .filter(|step| step["type"] == "model_output")
        .flat_map(|step| step["content"].as_array().into_iter().flatten())
        .filter_map(|block| block["text"].as_str())
        .collect()
}

/// Gemini reports thought tokens outside its output tokens, so they are added back, as Laravel AI does...
fn gemini_usage(data: &Value) -> TokenUsage {
    let usage = &data["usage"];
    let reasoning_tokens = tokens(&usage["total_thought_tokens"]);

    TokenUsage {
        input_tokens: tokens(&usage["total_input_tokens"]),
        output_tokens: tokens(&usage["total_output_tokens"]) + reasoning_tokens,
        cache_read_input_tokens: tokens(&usage["total_cached_tokens"]),
        cache_write_input_tokens: 0,
        reasoning_tokens,
    }
}

fn openrouter_usage(data: &Value) -> TokenUsage {
    let usage = &data["usage"];

    TokenUsage {
        input_tokens: tokens(&usage["prompt_tokens"]),
        output_tokens: tokens(&usage["completion_tokens"]),
        cache_read_input_tokens: tokens(&usage["prompt_tokens_details"]["cached_tokens"]),
        cache_write_input_tokens: tokens(&usage["prompt_tokens_details"]["cache_write_tokens"]),
        reasoning_tokens: tokens(&usage["completion_tokens_details"]["reasoning_tokens"]),
    }
}

fn tokens(value: &Value) -> u32 {
    value
        .as_u64()
        .map_or(0, |tokens| u32::try_from(tokens).unwrap_or(u32::MAX))
}

fn without_code_fence(answer: &str) -> &str {
    let answer = answer.trim();

    answer
        .strip_prefix("```json")
        .or_else(|| answer.strip_prefix("```"))
        .and_then(|inner| inner.strip_suffix("```"))
        .map_or(answer, str::trim)
}
