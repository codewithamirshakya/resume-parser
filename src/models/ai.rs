//! The AI providers and models an admin can choose for an agent, and the logs of each call: what it cost and, for a
//! parse, how it went. None of them keeps what the documents said.

use laravel::model::{BelongsTo, Faker, IntoCreate, create, factory, model};
use laravel::numeric::Decimal;
use laravel::prelude::*;
use laravel::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AiCallStatus {
    Success,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Enum)]
#[serde(rename_all = "snake_case")]
pub enum AiRequestType {
    ResumeParse,
}

#[model]
pub struct AiProvider {
    pub id: u64,
    pub name: String,
    /// The provider's key, as the agents name it (e.g., gemini, openrouter).
    #[column("type")]
    pub kind: String,
    pub api_endpoint: Option<String>,
    pub region: Option<String>,
    #[default]
    pub is_active: bool,
    #[default]
    pub is_default: bool,
    #[default]
    pub priority: i32,
    #[default]
    pub rate_limit_per_minute: u32,
    pub config: Option<Value>,
    pub metadata: Option<Value>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,
}

#[model]
pub struct AiModel {
    pub id: u64,
    pub provider_id: u64,
    pub model_name: String,
    pub display_name: String,
    pub capabilities: Option<Value>,
    pub cost_per_1k_input_tokens: Option<Decimal>,
    pub cost_per_1k_output_tokens: Option<Decimal>,
    pub cost_per_1k_cache_read_tokens: Option<Decimal>,
    pub cost_per_1k_cache_write_tokens: Option<Decimal>,
    pub max_tokens: Option<u32>,
    pub context_window: Option<u32>,
    #[default]
    pub supports_streaming: bool,
    #[default]
    pub supports_function_calling: bool,
    #[default]
    pub supports_vision: bool,
    #[default]
    pub is_active: bool,
    pub metadata: Option<Value>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub deleted_at: Option<Timestamp>,

    #[belongs_to]
    pub provider: BelongsTo<AiProvider>,
}

impl AiModel {
    /// The model offered by the provider of this key, deleted ones included so a log still finds what it ran on.
    pub async fn at_provider(provider: &str, model_name: &str) -> laravel::Result<Option<Self>> {
        let model = AiModel::query()
            .filter(AiModel::model_name.eq(model_name))
            .has_where(AiModel::provider, AiProvider::kind.eq(provider))
            .first()
            .await?;

        Ok(model)
    }

    /// The provider key to run this model on, or none when the model or its provider is inactive or deleted. Needs
    /// `provider` loaded.
    pub fn usable_provider(&self) -> Option<&str> {
        let provider = self.provider.try_loaded()?;

        let usable = self.is_active && self.deleted_at.is_none() && provider.is_active && provider.deleted_at.is_none();

        usable.then_some(provider.kind.as_str())
    }

    /// What a call cost in USD, with cached input tokens at their own price when the model has one.
    pub fn cost_in_usd(&self, usage: &TokenUsage) -> Decimal {
        let input = usage.input_tokens;
        let cache_read = usage.cache_read_input_tokens.min(input);
        let cache_write = usage.cache_write_input_tokens.min(input - cache_read);

        let input_price = price(&self.cost_per_1k_input_tokens);
        let cache_read_price = self
            .cost_per_1k_cache_read_tokens
            .clone()
            .unwrap_or_else(|| input_price.clone());
        let cache_write_price = self
            .cost_per_1k_cache_write_tokens
            .clone()
            .unwrap_or_else(|| input_price.clone());

        let cost = per_thousand(input - cache_read - cache_write, &input_price)
            + per_thousand(cache_read, &cache_read_price)
            + per_thousand(cache_write, &cache_write_price)
            + per_thousand(usage.output_tokens, &price(&self.cost_per_1k_output_tokens));

        cost.round(6)
    }
}

fn price(cost: &Option<Decimal>) -> Decimal {
    cost.clone().unwrap_or_else(|| Decimal::from(0))
}

fn per_thousand(tokens: u32, price: &Decimal) -> Decimal {
    Decimal::from(tokens) / Decimal::from(1000) * price
}

/// The tokens a call used, as its provider reports them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TokenUsage {
    pub input_tokens: u32,
    pub output_tokens: u32,
    pub cache_read_input_tokens: u32,
    pub cache_write_input_tokens: u32,
    pub reasoning_tokens: u32,
}

/// The model an admin chose for an agent, and its fallback.
#[model]
pub struct AiAgentModel {
    pub id: u64,
    pub agent: String,
    pub model_id: u64,
    pub fallback_model_id: Option<u64>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,

    #[belongs_to(foreign_key = "model_id")]
    pub ai_model: BelongsTo<AiModel>,
    #[belongs_to]
    pub fallback_model: BelongsTo<Option<AiModel>>,
}

#[model]
pub struct AiUsageLog {
    pub id: u64,
    pub userable_type: Option<String>,
    pub userable_id: Option<u64>,
    pub request_type: AiRequestType,
    pub invocation_id: Option<String>,
    pub model_id: Option<u64>,
    pub provider_name: Option<String>,
    pub model_name: String,
    #[default]
    pub input_tokens: u32,
    #[default]
    pub cache_read_input_tokens: u32,
    #[default]
    pub cache_write_input_tokens: u32,
    #[default]
    pub output_tokens: u32,
    #[default]
    pub reasoning_tokens: u32,
    #[default]
    pub cost_usd: Decimal,
    pub latency_ms: Option<u32>,
    #[default]
    pub status: AiCallStatus,
    pub error_message: Option<String>,
    #[default]
    pub created_at: Timestamp,
}

#[model]
pub struct AiParseLog {
    pub id: u64,
    pub document_type: String,
    pub usage_log_id: Option<u64>,
    pub status: AiCallStatus,
    pub file_count: u8,
    pub total_file_bytes: u64,
    #[default]
    pub used_fallback: bool,
    /// Answered from the cache, without calling the agent.
    #[default]
    pub cache_hit: bool,
    pub parse_confidence: Option<Decimal>,
    pub filled_field_count: Option<u16>,
    pub missing_for_screening: Option<Value>,
    pub error_class: Option<String>,
    pub latency_ms: Option<u32>,
    #[default]
    pub created_at: Timestamp,
}

impl AiParseLog {
    pub const DOCUMENT_TYPE_RESUME: &str = "resume";
}

#[factory(AiProvider)]
pub struct AiProviderFactory;

impl AiProviderFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<AiProvider> {
        create!(AiProvider {
            name: fake.company(),
            kind: fake.unique().word(),
        })
    }
}

#[factory(AiModel)]
pub struct AiModelFactory;

impl AiModelFactory {
    fn definition(fake: &mut Faker) -> impl IntoCreate<AiModel> {
        create!(AiModel {
            provider: AiProvider::factory(),
            model_name: fake.unique().word(),
            display_name: fake.words(2),
        })
    }
}
