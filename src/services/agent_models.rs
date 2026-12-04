//! Which model an agent runs on: the one an admin set in `ai_agent_models`, or the configured one when that row is
//! missing, its model or provider is inactive or deleted, or the database cannot be read.

use laravel::prelude::*;

use crate::models::{AiAgentModel, AiModel};

/// The provider and model an agent runs on, and the fallback tried when it fails.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelChoice {
    pub provider: String,
    pub model: String,
    pub fallback: Option<(String, String)>,
}

impl ModelChoice {
    pub fn has_fallback(&self) -> bool {
        self.fallback
            .as_ref()
            .is_some_and(|(provider, _)| *provider != self.provider)
    }

    /// The provider and model to try, then the fallback's when there is one.
    pub fn models(&self) -> Vec<(&str, &str)> {
        let mut models = vec![(self.provider.as_str(), self.model.as_str())];

        if let Some((provider, model)) = self.fallback.as_ref().filter(|_| self.has_fallback()) {
            models.push((provider.as_str(), model.as_str()));
        }

        models
    }

    pub fn is_fallback(&self, answering_provider: &str) -> bool {
        self.has_fallback()
            && self
                .fallback
                .as_ref()
                .is_some_and(|(provider, _)| provider == answering_provider)
    }
}

pub async fn choice_for(agent: &str, configured: ModelChoice) -> ModelChoice {
    match from_database(agent).await {
        Ok(Some(choice)) => choice,
        Ok(None) => configured,
        Err(error) => {
            tracing::warn!(agent, reason = %error, "The AI agent's model could not be read from the database; using its configured model.");

            configured
        }
    }
}

async fn from_database(agent: &str) -> laravel::Result<Option<ModelChoice>> {
    let row = AiAgentModel::query()
        .with((
            AiAgentModel::ai_model.with(AiModel::provider),
            AiAgentModel::fallback_model.with(AiModel::provider),
        ))
        .filter(AiAgentModel::agent.eq(agent))
        .first()
        .await?;

    let Some(row) = row else {
        return Ok(None);
    };

    let Some(provider) = row.ai_model.usable_provider() else {
        return Ok(None);
    };

    let fallback = row.fallback_model.as_ref().and_then(|fallback| {
        let provider = fallback.usable_provider()?;

        Some((provider.to_string(), fallback.model_name.clone()))
    });

    Ok(Some(ModelChoice {
        provider: provider.to_string(),
        model: row.ai_model.model_name.clone(),
        fallback,
    }))
}
