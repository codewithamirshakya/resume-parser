use std::time::Instant;

use laravel::http::UploadedFile;
use laravel::model::create;
use laravel::numeric::Decimal;
use laravel::prelude::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::services::ResumeAgent;
use crate::models::{AiCallStatus, AiParseLog, AiRequestType, AiUsageLog, ResumeParseResult};
use crate::services::agent_models::{self, ModelChoice};
use crate::services::ai_usage::{self, Success};
use crate::services::resume_agent::{self, AGENT, AgentError, Answer, Document};
use crate::support::resumes::{self, Parsed};

/// The request sent with the resumes, edited in its own file. A change is picked up at the next build, and a change
/// also misses the cached answers, since the prompt is part of their hash.
pub const PROMPT: &str = include_str!("../../resources/prompts/resume-parse-request.md").trim_ascii();

/// The resume agent could not read the resume: no provider configured, every provider failed, or the answer did not
/// fit the schema. The candidate can still fill the form in by hand, so this is a 502, never a 500.
#[derive(Debug, thiserror::Error)]
#[error("The resume could not be read right now. Please fill in the form by hand.")]
pub struct ResumeParserUnavailable;

impl IntoResponse for ResumeParserUnavailable {
    fn into_response(self) -> Response {
        let body = json!({ "message": self.to_string(), "code": "resume_parser_unavailable" });

        (StatusCode::BAD_GATEWAY, Json(body)).into_response()
    }
}

/// Reads uploaded resumes with the resume agent, as jobins-api's ParseResumeWorkflowAction does for a PDF: the files
/// are attached to one prompt, never stored, and the structured answer is normalised and answered in normal apply's
/// keys. The agent's answer is kept in `resume_parse_results` under the files' SHA-256, so the same files uploaded
/// again (under any name) are answered without another call; the same CV saved again is another file. Each parse
/// writes an `ai_parse_logs` row, and each call an `ai_usage_logs` row. Neither keeps the resume's content, and a
/// failure to write them, or to read or keep a result, never fails the parse.
pub async fn parse_resumes(files: &[UploadedFile]) -> Result<Parsed, ResumeParserUnavailable> {
    let documents = documents(files).await?;

    let config = laravel::config();
    let agent = config.section::<ResumeAgent>();
    let choice = agent_models::choice_for(AGENT, agent.configured_choice()).await;
    let content_hash = (!agent.cache_ttl.is_zero()).then(|| content_hash(&documents, &choice));

    let started_at = Instant::now();

    if let Some(parsed) = kept_answer(content_hash.as_deref()).await {
        let parse = Attempt {
            files,
            choice: &choice,
            latency_ms: elapsed_ms(started_at),
        };

        log_quietly(log_parsed(&parse, &parsed, Origin::Cache)).await;

        return Ok(resumes::prefill(resumes::normalize(parsed)));
    }

    let result = agent.prompt(&choice, PROMPT, &documents).await;
    let parse = Attempt {
        files,
        choice: &choice,
        latency_ms: elapsed_ms(started_at),
    };

    match result {
        Ok(answer) => {
            if let Some(content_hash) = &content_hash {
                report_quietly(ResumeParseResult::keep(content_hash, &answer.parsed, agent.cache_ttl).await);
            }

            log_quietly(log_success(&parse, &answer)).await;

            Ok(resumes::prefill(resumes::normalize(answer.parsed)))
        }
        Err(error) => {
            tracing::warn!(reason = %error, "The resume agent could not read a resume.");

            log_quietly(log_failure(&parse, &error)).await;

            Err(ResumeParserUnavailable)
        }
    }
}

/// The same files, in any order and under any names, read by the same model with the same prompt and schema.
fn content_hash(documents: &[Document], choice: &ModelChoice) -> String {
    let mut file_hashes: Vec<String> = documents
        .iter()
        .map(|document| hex::encode(Sha256::digest(&document.bytes)))
        .collect();
    file_hashes.sort();

    let mut hasher = Sha256::new();
    hasher.update(&*resume_agent::FINGERPRINT);
    hasher.update(PROMPT);
    hasher.update(format!("{:?}", choice));

    for file_hash in &file_hashes {
        hasher.update(file_hash);
    }

    hex::encode(hasher.finalize())
}

/// The answer kept for these contents, or none when there is none, it has expired, or it cannot be read.
async fn kept_answer(content_hash: Option<&str>) -> Option<Parsed> {
    let content_hash = content_hash?;

    ResumeParseResult::answer_for(content_hash)
        .await
        .unwrap_or_else(|error| {
            laravel::report(error);

            None
        })
}

async fn documents(files: &[UploadedFile]) -> Result<Vec<Document>, ResumeParserUnavailable> {
    let mut documents = Vec::with_capacity(files.len());

    for file in files {
        let bytes = file.bytes().await.map_err(|error| {
            tracing::warn!(reason = %error, "An uploaded resume could not be read.");

            ResumeParserUnavailable
        })?;

        documents.push(Document {
            name: file.client_name().to_string(),
            bytes,
        });
    }

    Ok(documents)
}

struct Attempt<'a> {
    files: &'a [UploadedFile],
    choice: &'a ModelChoice,
    latency_ms: u32,
}

async fn log_success(parse: &Attempt<'_>, answer: &Answer) -> laravel::Result<()> {
    let usage_log = ai_usage::record_success(
        AiRequestType::ResumeParse,
        Success {
            provider: &answer.provider,
            model: &answer.model,
            usage: &answer.usage,
            invocation_id: &laravel::str::uuid7().to_string(),
            latency_ms: parse.latency_ms,
        },
    )
    .await?;

    log_parsed(
        parse,
        &answer.parsed,
        Origin::Agent {
            usage_log_id: usage_log.id,
            provider: &answer.provider,
        },
    )
    .await
}

enum Origin<'a> {
    Agent { usage_log_id: u64, provider: &'a str },
    Cache,
}

async fn log_parsed(parse: &Attempt<'_>, parsed: &Parsed, origin: Origin<'_>) -> laravel::Result<()> {
    let (usage_log_id, used_fallback, cache_hit) = match origin {
        Origin::Agent { usage_log_id, provider } => (Some(usage_log_id), parse.choice.is_fallback(provider), false),
        Origin::Cache => (None, false, true),
    };

    create!(AiParseLog {
        document_type: AiParseLog::DOCUMENT_TYPE_RESUME,
        usage_log_id,
        status: AiCallStatus::Success,
        file_count: file_count(parse.files),
        total_file_bytes: total_file_bytes(parse.files),
        used_fallback,
        cache_hit,
        parse_confidence: parse_confidence(parsed.get("parse_confidence")),
        filled_field_count: filled_field_count(parsed),
        missing_for_screening: missing_for_screening(parsed.get("missing_for_screening")),
        latency_ms: parse.latency_ms,
    })
    .await?;

    Ok(())
}

async fn log_failure(parse: &Attempt<'_>, error: &AgentError) -> laravel::Result<()> {
    let usage_log: AiUsageLog = ai_usage::record_failure(
        AiRequestType::ResumeParse,
        parse.choice,
        &format!("{}: {error}", error.kind()),
        parse.latency_ms,
    )
    .await?;

    create!(AiParseLog {
        document_type: AiParseLog::DOCUMENT_TYPE_RESUME,
        usage_log_id: usage_log.id,
        status: AiCallStatus::Failed,
        file_count: file_count(parse.files),
        total_file_bytes: total_file_bytes(parse.files),
        error_class: error.kind(),
        latency_ms: parse.latency_ms,
    })
    .await?;

    Ok(())
}

/// Runs a logging step, reporting but never returning its failure, so the parse itself is unaffected.
async fn log_quietly(log: impl Future<Output = laravel::Result<()>>) {
    report_quietly(log.await);
}

fn report_quietly<T>(result: laravel::Result<T>) {
    if let Err(error) = result {
        laravel::report(error);
    }
}

fn file_count(files: &[UploadedFile]) -> u8 {
    u8::try_from(files.len()).unwrap_or(u8::MAX)
}

fn total_file_bytes(files: &[UploadedFile]) -> u64 {
    files.iter().map(UploadedFile::size).sum()
}

fn parse_confidence(confidence: Option<&Value>) -> Option<Decimal> {
    let confidence = match confidence? {
        Value::Number(number) => number.as_f64()?,
        Value::String(text) => text.trim().parse().ok()?,
        _ => return None,
    };

    format!("{:.3}", confidence.clamp(0.0, 1.0)).parse().ok()
}

/// The answer's fields that hold a value: not null, not an empty string and not an empty list. The parser's own
/// metadata is not counted.
fn filled_field_count(parsed: &Parsed) -> u16 {
    let filled = parsed
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "parse_confidence" | "missing_for_screening"))
        .filter(|(_, value)| match value {
            Value::Null => false,
            Value::String(text) => !text.is_empty(),
            Value::Array(items) => !items.is_empty(),
            Value::Object(fields) => !fields.is_empty(),
            Value::Bool(_) | Value::Number(_) => true,
        })
        .count();

    u16::try_from(filled).unwrap_or(u16::MAX)
}

fn missing_for_screening(missing: Option<&Value>) -> Option<Value> {
    let missing = missing?.as_array()?;

    Some(missing.iter().filter(|field| field.is_string()).cloned().collect())
}

fn elapsed_ms(started_at: Instant) -> u32 {
    u32::try_from(started_at.elapsed().as_millis()).unwrap_or(u32::MAX)
}
