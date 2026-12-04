use app::actions::PROMPT;
use laravel::http::client::{self, Attachment};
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

fn without_fallback() -> Application {
    app::testing::configure()
        .with_envs([
            ("GEMINI_API_KEY", "test-gemini-key"),
            ("AI_RESUME_FALLBACK_PROVIDER", ""),
        ])
        .create()
}

fn without_keys() -> Application {
    app::testing::configure()
        .with_envs([("GEMINI_API_KEY", ""), ("OPENROUTER_API_KEY", "")])
        .create()
}

fn limited_to_one_parse() -> Application {
    app::testing::configure()
        .with_envs([("GEMINI_API_KEY", "test-gemini-key"), ("AI_RESUME_RATE_LIMIT", "1")])
        .create()
}

fn resume_pdf(name: &str) -> Attachment {
    Attachment::from_data(b"%PDF-1.4\n%%EOF\n".to_vec(), name)
}

/// A Gemini interaction whose model output is the given structured answer.
fn gemini_answer(answer: Value) -> Value {
    json!({
        "status": "completed",
        "steps": [{ "type": "model_output", "content": [{ "type": "text", "text": answer.to_string() }] }],
    })
}

/// Parses a file of its own, so no answer is served from another parse's cache...
async fn parse(app: &Application, answer: Value) -> Value {
    let file = Attachment::from_data(format!("%PDF-1.4\n%{answer}\n%%EOF\n").into_bytes(), "rirekisho.pdf");
    let _http = client::fake().with(GEMINI, gemini_answer(answer));

    let response = app
        .post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", file)
        .await;

    response.assert_ok();

    response.json()["data"].clone()
}

#[laravel::test(app = with_providers)]
async fn resumes_are_read_in_one_prompt_and_answered_as_normal_applys_answers(app: Application) {
    let http = client::fake().with(
        GEMINI,
        gemini_answer(json!({
            "last_name": "山田", "first_name": "太郎", "last_name_kana": "やまだ", "first_name_kana": "タロウ",
            "email": "taro@example.com", "phone": "090-1234-5678", "gender": "male", "birth_date": "1990-04-01",
            "nationality": "日本", "no_of_company_change": 3, "years_of_job_type_experience": 8,
            "desired_annual_income": 600, "current_year_salary": 480, "academic_background": "university",
            "country": "JP", "parse_confidence": 0.9, "work_history": [], "desired_salary_max": 700,
        })),
    );

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("rirekisho.pdf"))
        .attach("files[]", resume_pdf("shokumukeirekisho.pdf"))
        .await
        .assert_ok()
        .assert_json(json!({ "data": {
            "last_name": "山田", "first_name": "太郎", "furigana_last_name": "ヤマダ", "furigana_first_name": "タロウ",
            "email": "taro@example.com", "phone": "090-1234-5678", "gender": "Male", "dob": "1990-04-01",
            "nationality": "japanese", "no_of_company_change": 3, "experience": 8,
            "expected_salary": 600, "recent_annual_salary": 480, "education": "university",
            "current_address_type": null, "country": null, "residence_status": null,
            "residence_status_expiry_date": null, "japanese_language_level": null, "japanese_skills": null,
            "specified_skilled_worker_field": null, "specified_skills_evaluation_exam": null,
            "nursing_japanese_evaluation_exam": null,
            "parse_confidence": 0.9, "work_history": [], "desired_salary_max": 700,
        }}))
        .assert_json_missing_path("data.last_name_kana")
        .assert_json_missing_path("data.first_name_kana")
        .assert_json_missing_path("data.birth_date")
        .assert_json_missing_path("data.years_of_job_type_experience")
        .assert_json_missing_path("data.desired_annual_income")
        .assert_json_missing_path("data.current_year_salary")
        .assert_json_missing_path("data.academic_background")
        .assert_json_missing_path("data.residence_status_type")
        .assert_json_missing_path("data.japanese_language_qualification");

    http.assert_sent_count(1);
    http.assert_sent(|request| {
        let data = request.data();
        let content = &data["input"][0]["content"];

        request.url().ends_with("/interactions")
            && request.has_header("x-goog-api-key", "test-gemini-key")
            && data["model"] == "gemini-model"
            && data["generation_config"]["temperature"] == 0
            && data["system_instruction"]
                .as_str()
                .is_some_and(|prompt| prompt.starts_with("You are a deterministic extraction engine"))
            && content[0]["text"] == PROMPT
            && content.as_array().is_some_and(|blocks| blocks.len() == 3)
            && content[1]["type"] == "document"
            && content[1]["mime_type"] == "application/pdf"
    });
}

#[laravel::test(app = with_providers)]
async fn a_foreigners_answers_fill_normal_applys_foreign_fields(app: Application) {
    let data = parse(
        &app,
        json!({
            "nationality": "Vietnam", "country": "vn", "current_address_type": "domestic",
            "residence_status_type": "specified_skilled_worker", "residence_status_expiry_date": "2027-03-31",
            "japanese_language_qualification": "n2", "japanese_skills": "intermediate",
            "specified_skilled_worker_field": "construction", "specified_skills_evaluation_exam": "pass",
            "nursing_japanese_evaluation_exam": "not_taken_fail",
        }),
    )
    .await;

    assert_eq!(data["nationality"], "foreigner");
    assert_eq!(data["country"], "VN");
    assert_eq!(data["current_address_type"], "domestic");
    assert_eq!(data["residence_status"], "specified_skilled_worker");
    assert_eq!(data["residence_status_expiry_date"], "2027-03-31");
    assert_eq!(data["japanese_language_level"], "n2");
    assert_eq!(data["japanese_skills"], "intermediate");
    assert_eq!(data["specified_skilled_worker_field"], "construction");
    assert_eq!(data["specified_skills_evaluation_exam"], "pass");
    assert_eq!(data["nursing_japanese_evaluation_exam"], "not_taken_fail");
}

#[laravel::test(app = with_providers)]
async fn the_answer_is_normalised_as_jobins_api_does_and_limited_to_the_forms_choices(app: Application) {
    let cases = [
        (
            "a japanese candidate keeps no foreign field",
            json!({ "nationality": "Japan", "country": "JP", "residence_status_type": "permanent_resident", "japanese_skills": "native_level" }),
            json!({ "nationality": "japanese", "country": null, "residence_status": null, "japanese_skills": null }),
        ),
        (
            "an unstated nationality with a residence status is a foreigner",
            json!({ "nationality": null, "residence_status_type": "specified_skilled_worker", "specified_skilled_worker_field": "construction" }),
            json!({ "nationality": "foreigner", "residence_status": "specified_skilled_worker", "specified_skilled_worker_field": "construction" }),
        ),
        (
            "a foreigner outside specified skills has no specified skilled worker field",
            json!({ "nationality": "Vietnam", "residence_status_type": "study_abroad", "specified_skilled_worker_field": "construction" }),
            json!({ "nationality": "foreigner", "specified_skilled_worker_field": null }),
        ),
        (
            "no status of residence has no expiry date",
            json!({ "nationality": "foreigner", "residence_status_type": "no_status_of_residence", "residence_status_expiry_date": "2027-01-01" }),
            json!({ "residence_status_expiry_date": null }),
        ),
        (
            "furigana becomes full-width katakana",
            json!({ "last_name_kana": "やまだ", "first_name_kana": "ﾀﾛｳ" }),
            json!({ "furigana_last_name": "ヤマダ", "furigana_first_name": "タロウ" }),
        ),
        (
            "a single desired salary is the expected salary",
            json!({ "desired_annual_income": null, "desired_salary_min": 550 }),
            json!({ "expected_salary": 550 }),
        ),
        (
            "values outside the form's choices are null",
            json!({ "gender": "other", "academic_background": "phd", "birth_date": "1990", "no_of_company_change": 120, "experience": -1, "country": "Viet Nam", "nationality": "foreigner", "japanese_skills": "fluent" }),
            json!({ "gender": null, "education": null, "dob": null, "no_of_company_change": null, "experience": null, "country": null, "japanese_skills": null }),
        ),
        (
            "romaji furigana is null",
            json!({ "last_name_kana": "Yamada", "first_name_kana": "ジョン マイケル" }),
            json!({ "furigana_last_name": null, "furigana_first_name": null }),
        ),
        (
            "blank text is null",
            json!({ "last_name": "  ", "email": "" }),
            json!({ "last_name": null, "email": null }),
        ),
    ];

    for (case, answer, expected) in cases {
        let data = parse(&app, answer).await;

        for (field, value) in expected.as_object().unwrap() {
            assert_eq!(&data[field], value, "{case}: {field}");
        }
    }
}

#[laravel::test(app = with_providers)]
async fn only_up_to_5_pdfs_of_at_most_10_mb_are_accepted(app: Application) {
    let http = client::fake();
    let parse = || {
        app.post("/api/candidate/resumes/parse")
            .header("accept", "application/json")
    };

    parse().await.assert_unprocessable();

    parse()
        .attach(
            "files[]",
            Attachment::from_data(b"PK\x03\x04 not a pdf".to_vec(), "cv.docx"),
        )
        .await
        .assert_unprocessable();

    let mut too_large = b"%PDF-1.4\n".to_vec();
    too_large.resize(10_241 * 1024, b' ');
    parse()
        .attach("files[]", Attachment::from_data(too_large, "big.pdf"))
        .await
        .assert_unprocessable();

    let mut too_many = parse();
    for index in 0..6 {
        too_many = too_many.attach("files[]", resume_pdf(&format!("{index}.pdf")));
    }
    too_many.await.assert_unprocessable();

    http.assert_nothing_sent();
}

#[laravel::test(app = with_providers)]
async fn an_agent_that_fails_on_every_provider_answers_502(app: Application) {
    let http = client::fake()
        .with(GEMINI, 500)
        .with(OPENROUTER, client::failed_connection());

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("rirekisho.pdf"))
        .await
        .assert_status(502)
        .assert_json_path("code", "resume_parser_unavailable");

    http.assert_sent_count(2);
}

#[laravel::test(app = with_providers)]
async fn the_agent_fails_over_to_the_fallback_provider_as_in_jobins_api(app: Application) {
    let answer = json!({ "last_name": "山田" });
    let http = client::fake()
        .with(
            GEMINI,
            json!({ "status": "failed", "errors": [{ "message": "overloaded" }] }),
        )
        .with(
            OPENROUTER,
            json!({ "choices": [{ "message": { "content": format!("```json\n{answer}\n```") } }] }),
        );

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("rirekisho.pdf"))
        .await
        .assert_ok()
        .assert_json_path("data.last_name", "山田");

    http.assert_sent(|request| {
        let data = request.data();
        let content = &data["messages"][1]["content"];

        request.url().ends_with("/chat/completions")
            && request.has_header("authorization", "Bearer test-openrouter-key")
            && data["model"] == "openrouter-model"
            && data["response_format"]["type"] == "json_schema"
            && content[1]["file"]["filename"] == "rirekisho.pdf"
            && content[1]["file"]["file_data"]
                .as_str()
                .is_some_and(|file| file.starts_with("data:application/pdf;base64,"))
    });
}

#[laravel::test(app = without_fallback)]
async fn an_agent_without_a_fallback_tries_one_provider(app: Application) {
    let http = client::fake().with(GEMINI, 503);

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("rirekisho.pdf"))
        .await
        .assert_status(502);

    http.assert_sent_count(1);
}

#[laravel::test(app = with_providers)]
async fn an_answer_that_is_not_json_answers_502(app: Application) {
    let _http = client::fake()
        .with(
            GEMINI,
            json!({ "steps": [{ "type": "model_output", "content": [{ "type": "text", "text": "sorry" }] }] }),
        )
        .with(OPENROUTER, json!({ "choices": [{ "message": { "content": "[]" } }] }));

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("rirekisho.pdf"))
        .await
        .assert_status(502);
}

#[laravel::test(app = without_keys)]
async fn an_agent_without_api_keys_answers_502_without_calling_out(app: Application) {
    let http = client::fake();

    app.post("/api/candidate/resumes/parse")
        .header("accept", "application/json")
        .attach("files[]", resume_pdf("rirekisho.pdf"))
        .await
        .assert_status(502);

    http.assert_nothing_sent();
}

#[laravel::test(app = limited_to_one_parse)]
async fn parses_are_limited_per_ip(app: Application) {
    let _http = client::fake().with(GEMINI, gemini_answer(json!({ "last_name": "山田" })));
    let parse = || {
        app.post("/api/candidate/resumes/parse")
            .header("accept", "application/json")
            .attach("files[]", resume_pdf("rirekisho.pdf"))
    };

    parse().await.assert_ok();
    parse().await.assert_too_many_requests();
    parse().with_ip([203, 0, 113, 7]).await.assert_ok();
}
