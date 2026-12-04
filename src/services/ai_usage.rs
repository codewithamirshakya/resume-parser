//! Writes an `ai_usage_logs` row for each AI call: its tokens and cost when it answered, its error when it failed.

use laravel::model::create;
use laravel::numeric::Decimal;

use crate::models::{AiCallStatus, AiModel, AiRequestType, AiUsageLog, TokenUsage};
use crate::services::agent_models::ModelChoice;

const ERROR_MESSAGE_LIMIT: usize = 2000;

/// A call that answered, logged against the provider and model that answered it.
pub struct Success<'a> {
    pub provider: &'a str,
    pub model: &'a str,
    pub usage: &'a TokenUsage,
    pub invocation_id: &'a str,
    pub latency_ms: u32,
}

pub async fn record_success(request_type: AiRequestType, call: Success<'_>) -> laravel::Result<AiUsageLog> {
    let model = AiModel::at_provider(call.provider, call.model).await?;

    let cost_usd = match &model {
        Some(model) => model.cost_in_usd(call.usage),
        None => {
            tracing::warn!(
                provider = call.provider,
                model = call.model,
                "An AI call was logged at no cost: its model has no ai_models row."
            );

            Decimal::from(0)
        }
    };

    let log = create!(AiUsageLog {
        request_type,
        invocation_id: call.invocation_id,
        model_id: model.map(|model| model.id),
        provider_name: call.provider,
        model_name: call.model,
        input_tokens: call.usage.input_tokens,
        cache_read_input_tokens: call.usage.cache_read_input_tokens,
        cache_write_input_tokens: call.usage.cache_write_input_tokens,
        output_tokens: call.usage.output_tokens,
        reasoning_tokens: call.usage.reasoning_tokens,
        cost_usd,
        latency_ms: call.latency_ms,
        status: AiCallStatus::Success,
    })
    .await?;

    Ok(log)
}

/// A call that failed on every provider, logged against the first model it tried.
pub async fn record_failure(
    request_type: AiRequestType,
    choice: &ModelChoice,
    error_message: &str,
    latency_ms: u32,
) -> laravel::Result<AiUsageLog> {
    let model = AiModel::at_provider(&choice.provider, &choice.model).await?;
    let error_message: String = error_message.chars().take(ERROR_MESSAGE_LIMIT).collect();

    let log = create!(AiUsageLog {
        request_type,
        model_id: model.map(|model| model.id),
        provider_name: &choice.provider,
        model_name: &choice.model,
        latency_ms,
        status: AiCallStatus::Failed,
        error_message,
    })
    .await?;

    Ok(log)
}
