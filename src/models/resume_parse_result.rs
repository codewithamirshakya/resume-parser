use laravel::model::{create, model};
use laravel::prelude::*;
use laravel::time::{Dates, ExactDuration, Timestamp};
use serde_json::Value;

use crate::support::resumes::Parsed;

/// The resume agent's answer for a set of files, kept until it expires so the same files uploaded again are answered
/// without another call. It holds the candidate's details, so expired rows are pruned daily.
#[model]
pub struct ResumeParseResult {
    pub id: u64,
    pub content_hash: String,
    pub answer: Value,
    pub expires_at: Timestamp,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

impl ResumeParseResult {
    /// The answer kept for these contents, unless it has expired.
    pub async fn answer_for(content_hash: &str) -> laravel::Result<Option<Parsed>> {
        let result = ResumeParseResult::query()
            .filter(ResumeParseResult::content_hash.eq(content_hash) & ResumeParseResult::expires_at.gt(laravel::now()))
            .first()
            .await?;

        Ok(result.and_then(|result| match result.answer {
            Value::Object(answer) => Some(answer),
            _ => None,
        }))
    }

    /// Keeps the answer for these contents, replacing an expired one.
    pub async fn keep(content_hash: &str, answer: &Parsed, lifetime: ExactDuration) -> laravel::Result<()> {
        ResumeParseResult::update_or_create(
            ResumeParseResult::content_hash.eq(content_hash),
            create!(ResumeParseResult {
                answer: Value::Object(answer.clone()),
                expires_at: laravel::now().plus(seconds(lifetime).seconds()),
                ..
            }),
        )
        .await?;

        Ok(())
    }

    /// Deletes the expired answers, returning how many were deleted.
    pub async fn prune() -> laravel::Result<u64> {
        let deleted = ResumeParseResult::query()
            .filter(ResumeParseResult::expires_at.le(laravel::now()))
            .delete()
            .await?;

        Ok(deleted)
    }
}

fn seconds(lifetime: ExactDuration) -> i64 {
    i64::try_from(lifetime.as_secs()).unwrap_or(i64::MAX)
}
