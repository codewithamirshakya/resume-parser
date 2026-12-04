use app::models::{AiAgentModel, AiCallStatus, AiModel, AiParseLog, AiProvider, AiRequestType, AiUsageLog};
use app::services::agent_models::{self, ModelChoice};
use laravel::db;
use laravel::http::client::{self, Attachment};
use laravel::model::{create, update};
use laravel::numeric::Decimal;
use laravel::testing::prelude::*;
use serde_json::Value;

const GEMINI: &str = "generativelanguage.googleapis.com/*";
const OPENROUTER: &str = "openrouter.ai/*";

fn with_providers() -> Application {
    app::testing::configure()
        .with_envs([
            ("GEMINI_API_KEY", "test-gemini-key"),
            ("OPENROUTER_API_KEY", "test-openrouter-key"),
            ("AI_RESUME_PROVIDER", "gemini"),
            ("AI_RESUME_MODEL", "gemini-model"),
            ("AI_RESUME_FALLBACK_PROVIDER", "openrouter"),
            ("AI_RESUME_FALLBACK_MODEL", "openrouter-model"),
        ])
        .create()
}

fn configured() -> ModelChoice {
    ModelChoice {
        provider: "gemini".into(),
        model: "gemini-model".into(),
        fallback: None,
    }
}

fn resume_pdf(name: &str) -> Attachment {
    Attachment::from_data(b"%PDF-1.4\n%%EOF\n".to_vec(), name)
}

fn gemini_answer(answer: Value, usage: Value) -> Value {
    json!({
        "status": "completed",
        "steps": [{ "type": "model_output", "content": [{ "type": "text", "text": answer.to_string() }] }],
        "usage": usage,
    })
}

async fn ai_model(kind: &str, model_name: &str) -> AiModel {
    let provider = match AiProvider::first_where(AiProvider::kind.eq(kind)).await.unwrap() {
        Some(provider) => provider,
        None => create!(AiProvider::factory() { kind }).await.unwrap(),
    };

    create!(AiModel::factory() { provider: &provider, model_name })
        .await
        .unwrap()
}

fn decimal(value: &str) -> Decimal {
    value.parse().unwrap()
}

#[laravel::test(app = with_providers)]
async fn a_parse_logs_its_usage_and_how_it_went_but_none_of_the_resume(app: Application) {
    let mut model = ai_model("gemini", "gemini-model").await;
    update!(model {
        cost_per_1k_input_tokens: decimal("0.5"),
        cost_per_1k_output_tokens: decimal("2")
    })
    .await
    .unwrap();

    let _http = client::fake().with(
        GEMINI,
        gemini_answer(
            json!({
                "last_name": "山田", "first_name": "太郎", "email": "taro@example.com", "work_history": [], "skills": [],
                "phone": "", "parse_confidence": 0.85, "missing_for_screening": ["jlpt", "residence_status"],
            }),
            json!({ "total_input_tokens": 2000, "total_output_tokens": 300, "total_thought_tokens": 200, "total_cached_tokens": 1000 }),
        ),
    );

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("a.pdf"))
        .attach("files[]", resume_pdf("b.pdf"))
        .await
        .assert_ok();

    let [usage] = AiUsageLog::all().await.unwrap().try_into().unwrap();
    let [parse] = AiParseLog::all().await.unwrap().try_into().unwrap();

    assert_eq!(usage.request_type, AiRequestType::ResumeParse);
    assert_eq!(usage.status, AiCallStatus::Success);
    assert_eq!(usage.provider_name.as_deref(), Some("gemini"));
    assert_eq!(usage.model_name, "gemini-model");
    assert_eq!(usage.model_id, Some(model.id));
    assert!(usage.invocation_id.is_some());
    assert!(usage.latency_ms.is_some());
    assert_eq!((usage.input_tokens, usage.output_tokens), (2000, 500));
    assert_eq!((usage.cache_read_input_tokens, usage.reasoning_tokens), (1000, 200));
    // 2,000 input tokens, 1,000 of them cached at the input price, and 500 output tokens: 2 × 0.5 + 0.5 × 2...
    assert_eq!(usage.cost_usd, decimal("2"));

    assert_eq!(parse.document_type, AiParseLog::DOCUMENT_TYPE_RESUME);
    assert_eq!(parse.usage_log_id, Some(usage.id));
    assert_eq!(parse.status, AiCallStatus::Success);
    assert_eq!(parse.file_count, 2);
    assert_eq!(parse.total_file_bytes, 2 * b"%PDF-1.4\n%%EOF\n".len() as u64);
    assert!(!parse.used_fallback);
    assert_eq!(parse.parse_confidence, Some(decimal("0.85")));
    // last_name, first_name and email: empty strings and lists, and the parser's own metadata, are not counted...
    assert_eq!(parse.filled_field_count, Some(3));
    assert_eq!(parse.missing_for_screening, Some(json!(["jlpt", "residence_status"])));
    assert_eq!(parse.error_class, None);

    let logged = format!("{usage:?} {parse:?}");
    assert!(!logged.contains("山田") && !logged.contains("taro@example.com"));
}

#[laravel::test(app = with_providers)]
async fn a_parse_answered_by_the_fallback_is_logged_against_it(app: Application) {
    let _http = client::fake().with(GEMINI, 500).with(
        OPENROUTER,
        json!({
            "choices": [{ "message": { "content": json!({ "last_name": "山田" }).to_string() } }],
            "usage": { "prompt_tokens": 100, "completion_tokens": 20 },
        }),
    );

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("a.pdf"))
        .await
        .assert_ok();

    let [usage] = AiUsageLog::all().await.unwrap().try_into().unwrap();
    let [parse] = AiParseLog::all().await.unwrap().try_into().unwrap();

    assert_eq!(usage.provider_name.as_deref(), Some("openrouter"));
    assert_eq!(usage.model_name, "openrouter-model");
    assert_eq!(usage.model_id, None);
    assert_eq!(usage.cost_usd, decimal("0"));
    assert_eq!((usage.input_tokens, usage.output_tokens), (100, 20));
    assert!(parse.used_fallback);
}

#[laravel::test(app = with_providers)]
async fn a_parse_that_fails_is_logged_as_failed_against_the_first_model(app: Application) {
    let _http = client::fake()
        .with(GEMINI, 500)
        .with(OPENROUTER, client::failed_connection());

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("a.pdf"))
        .await
        .assert_status(502);

    let [usage] = AiUsageLog::all().await.unwrap().try_into().unwrap();
    let [parse] = AiParseLog::all().await.unwrap().try_into().unwrap();

    assert_eq!(usage.status, AiCallStatus::Failed);
    assert_eq!(usage.model_name, "gemini-model");
    assert_eq!(usage.input_tokens, 0);
    assert!(
        usage
            .error_message
            .as_deref()
            .is_some_and(|message| message.starts_with("AgentError::Http: "))
    );
    assert_eq!(parse.status, AiCallStatus::Failed);
    assert_eq!(parse.usage_log_id, Some(usage.id));
    assert_eq!(parse.error_class.as_deref(), Some("AgentError::Http"));
    assert_eq!(parse.filled_field_count, None);
}

#[laravel::test(app = with_providers)]
async fn a_parse_is_answered_even_when_its_logs_cannot_be_written(app: Application) {
    let _http = client::fake().with(GEMINI, gemini_answer(json!({ "last_name": "山田" }), json!({})));
    db::query!("DROP TABLE ai_parse_logs").statement().await.unwrap();

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("a.pdf"))
        .await
        .assert_ok()
        .assert_json_path("data.last_name", "山田");
}

#[laravel::test(app = with_providers)]
async fn the_agent_runs_on_the_model_an_admin_set_in_the_database(app: Application) {
    let model = ai_model("openrouter", "db-model").await;
    let fallback = ai_model("gemini", "db-fallback").await;
    create!(AiAgentModel {
        agent: "resume",
        ai_model: &model,
        fallback_model_id: fallback.id
    })
    .await
    .unwrap();

    let http = client::fake().with(
        OPENROUTER,
        json!({ "choices": [{ "message": { "content": json!({ "last_name": "山田" }).to_string() } }] }),
    );

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("a.pdf"))
        .await
        .assert_ok();

    http.assert_sent_count(1);
    http.assert_sent(|request| request.url().contains("openrouter.ai") && request.data()["model"] == "db-model");

    let [usage] = AiUsageLog::all().await.unwrap().try_into().unwrap();
    assert_eq!(usage.provider_name.as_deref(), Some("openrouter"));
    assert_eq!(usage.model_name, "db-model");
    assert_eq!(usage.model_id, Some(model.id));

    let choice = agent_models::choice_for("resume", configured()).await;
    assert_eq!(choice.fallback, Some(("gemini".into(), "db-fallback".into())));
}

#[laravel::test]
async fn an_inactive_model_in_the_database_leaves_the_agent_on_its_configured_model(_app: Application) {
    let mut model = ai_model("openrouter", "db-model").await;
    update!(model { is_active: false }).await.unwrap();
    create!(AiAgentModel {
        agent: "resume",
        ai_model: &model
    })
    .await
    .unwrap();

    assert_eq!(agent_models::choice_for("resume", configured()).await, configured());

    update!(model { is_active: true }).await.unwrap();
    let mut fallback = ai_model("gemini", "db-fallback").await;
    update!(fallback { is_active: false }).await.unwrap();
    let mut row = AiAgentModel::first_where(AiAgentModel::agent.eq("resume"))
        .await
        .unwrap()
        .unwrap();
    update!(row {
        fallback_model_id: fallback.id
    })
    .await
    .unwrap();

    // An inactive fallback is left out...
    let choice = agent_models::choice_for("resume", configured()).await;
    assert_eq!(
        (choice.provider.as_str(), choice.model.as_str(), choice.fallback),
        ("openrouter", "db-model", None)
    );
}

#[laravel::test]
async fn a_model_whose_provider_is_inactive_or_that_is_deleted_leaves_the_agent_on_its_configured_model(
    _app: Application,
) {
    let mut model = ai_model("openrouter", "db-model").await;
    create!(AiAgentModel {
        agent: "resume",
        ai_model: &model
    })
    .await
    .unwrap();
    let mut provider = AiProvider::find(model.provider_id).await.unwrap().unwrap();

    update!(provider { is_active: false }).await.unwrap();
    assert_eq!(agent_models::choice_for("resume", configured()).await, configured());

    update!(provider { is_active: true }).await.unwrap();
    update!(model {
        deleted_at: laravel::now()
    })
    .await
    .unwrap();
    assert_eq!(agent_models::choice_for("resume", configured()).await, configured());
}

#[laravel::test]
async fn a_model_whose_provider_is_deleted_leaves_the_agent_on_its_configured_model(_app: Application) {
    let model = ai_model("openrouter", "db-model").await;
    create!(AiAgentModel {
        agent: "resume",
        ai_model: &model
    })
    .await
    .unwrap();
    let mut provider = AiProvider::find(model.provider_id).await.unwrap().unwrap();

    update!(provider {
        deleted_at: laravel::now()
    })
    .await
    .unwrap();

    assert_eq!(agent_models::choice_for("resume", configured()).await, configured());
}
