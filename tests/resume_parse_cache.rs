use app::models::{AiParseLog, AiUsageLog, ResumeParseResult};
use laravel::http::client::{self, Attachment};
use laravel::testing::TestResponse;
use laravel::testing::prelude::*;
use serde_json::Value;

const GEMINI: &str = "generativelanguage.googleapis.com/*";

fn with_gemini() -> Application {
    app::testing::configure()
        .with_env("GEMINI_API_KEY", "test-gemini-key")
        .with_env("AI_RESUME_FALLBACK_PROVIDER", "")
        .create()
}

fn without_cache() -> Application {
    app::testing::configure()
        .with_env("GEMINI_API_KEY", "test-gemini-key")
        .with_env("AI_RESUME_FALLBACK_PROVIDER", "")
        .with_env("AI_RESUME_CACHE_TTL", "0")
        .create()
}

fn pdf(contents: &str, name: &str) -> Attachment {
    Attachment::from_data(format!("%PDF-1.4\n%{contents}\n%%EOF\n").into_bytes(), name)
}

fn gemini_answer(answer: Value) -> Value {
    json!({ "steps": [{ "type": "model_output", "content": [{ "type": "text", "text": answer.to_string() }] }] })
}

async fn parse(app: &Application, files: Vec<Attachment>) -> TestResponse {
    let mut request = app
        .post("/api/candidate/resumes/parse")
        .header("accept", "application/json");

    for file in files {
        request = request.attach("files[]", file);
    }

    request.await
}

#[laravel::test(app = with_gemini)]
async fn the_same_files_uploaded_again_are_answered_from_the_cache(app: Application) {
    let http = client::fake().with(
        GEMINI,
        gemini_answer(json!({ "last_name": "山田", "last_name_kana": "やまだ" })),
    );

    parse(
        &app,
        vec![pdf("rirekisho", "rirekisho.pdf"), pdf("shokumu", "shokumu.pdf")],
    )
    .await
    .assert_ok()
    .assert_json_path("data.furigana_last_name", "ヤマダ");

    // Other names, in another order...
    parse(&app, vec![pdf("shokumu", "b.pdf"), pdf("rirekisho", "a.pdf")])
        .await
        .assert_ok()
        .assert_json_path("data.last_name", "山田")
        .assert_json_path("data.furigana_last_name", "ヤマダ");

    http.assert_sent_count(1);
    app.assert_database_count("resume_parse_results", 1).await;
    app.assert_database_empty("cache").await;

    let usage_logs = AiUsageLog::all().await.unwrap();
    let parse_logs = AiParseLog::all().await.unwrap();

    assert_eq!(usage_logs.len(), 1);
    assert_eq!(
        parse_logs.iter().map(|log| log.cache_hit).collect::<Vec<_>>(),
        [false, true]
    );
    assert_eq!(parse_logs[1].usage_log_id, None);
    assert_eq!(parse_logs[1].filled_field_count, Some(2));
}

#[laravel::test(app = with_gemini)]
async fn different_files_are_read_again(app: Application) {
    let http = client::fake().with(GEMINI, gemini_answer(json!({ "last_name": "山田" })));

    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")]).await.assert_ok();
    parse(&app, vec![pdf("rirekisho, saved again", "rirekisho.pdf")])
        .await
        .assert_ok();
    parse(
        &app,
        vec![pdf("rirekisho", "rirekisho.pdf"), pdf("shokumu", "shokumu.pdf")],
    )
    .await
    .assert_ok();

    http.assert_sent_count(3);
}

#[laravel::test(app = with_gemini)]
async fn a_failed_parse_is_not_cached(app: Application) {
    let http = client::fake().with(
        GEMINI,
        client::sequence()
            .push(500)
            .push(gemini_answer(json!({ "last_name": "山田" }))),
    );

    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")])
        .await
        .assert_status(502);
    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")])
        .await
        .assert_ok()
        .assert_json_path("data.last_name", "山田");

    http.assert_sent_count(2);
}

#[laravel::test(app = with_gemini)]
async fn a_cached_answer_expires_after_a_day(app: Application) {
    let http = client::fake().with(GEMINI, gemini_answer(json!({ "last_name": "山田" })));

    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")]).await.assert_ok();
    app.travel(23.hours());
    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")]).await.assert_ok();
    http.assert_sent_count(1);

    app.travel(2.hours());
    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")]).await.assert_ok();
    http.assert_sent_count(2);
}

#[laravel::test(app = without_cache)]
async fn a_cache_ttl_of_zero_turns_the_cache_off(app: Application) {
    let http = client::fake().with(GEMINI, gemini_answer(json!({ "last_name": "山田" })));

    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")]).await.assert_ok();
    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")]).await.assert_ok();

    http.assert_sent_count(2);
    assert!(AiParseLog::all().await.unwrap().iter().all(|log| !log.cache_hit));
}

#[laravel::test(app = with_gemini)]
async fn expired_results_are_pruned_and_fresh_ones_kept(app: Application) {
    let _http = client::fake().with(GEMINI, gemini_answer(json!({ "last_name": "山田" })));

    parse(&app, vec![pdf("old", "old.pdf")]).await.assert_ok();
    app.travel(20.hours());
    parse(&app, vec![pdf("new", "new.pdf")]).await.assert_ok();
    app.travel(5.hours());

    assert_eq!(ResumeParseResult::prune().await.unwrap(), 1);
    app.assert_database_count("resume_parse_results", 1).await;
}

#[laravel::test(app = with_gemini)]
async fn an_expired_result_is_replaced_by_a_new_read(app: Application) {
    let http = client::fake().with(
        GEMINI,
        client::sequence()
            .push(gemini_answer(json!({ "last_name": "山田" })))
            .push(gemini_answer(json!({ "last_name": "田中" }))),
    );

    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")]).await.assert_ok();
    app.travel(25.hours());
    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")])
        .await
        .assert_ok()
        .assert_json_path("data.last_name", "田中");
    parse(&app, vec![pdf("rirekisho", "rirekisho.pdf")])
        .await
        .assert_ok()
        .assert_json_path("data.last_name", "田中");

    http.assert_sent_count(2);
    app.assert_database_count("resume_parse_results", 1).await;
}
