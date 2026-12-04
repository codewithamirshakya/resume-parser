use laravel::testing::prelude::*;

fn with_docs() -> Application {
    let app = app::testing::configure().with_env("API_DOCS_ENABLED", "true").create();
    laravel_api_docs::remember_routes(&app);

    app
}

#[laravel::test(app = with_docs)]
async fn the_resume_parse_endpoint_is_documented_from_its_source(app: Application) {
    let response = app.get("/docs/api.json").await;
    response.assert_ok();

    let document = response.json();
    let parse = &document["paths"]["/candidate/resumes/parse"]["post"];
    let files = &parse["requestBody"]["content"]["multipart/form-data"]["schema"]["properties"]["files[]"];

    // One file per `files[]` field, so the documentation page offers a file picker...
    assert_eq!(files["type"], "string");
    assert_eq!(files["format"], "binary");
    assert_eq!(files["contentMediaType"], "application/pdf");
    assert_eq!(
        files["description"],
        "Send this field once per file: 1 to 5 files. Type: pdf. At most 10240 KB."
    );
    assert_eq!(
        parse["responses"]["502"]["content"]["application/json"]["schema"]["properties"]["code"]["example"],
        "resume_parser_unavailable"
    );

    for status in ["200", "413", "422", "429", "503"] {
        assert!(parse["responses"].get(status).is_some(), "no {status} response");
    }
}

#[laravel::test(app = with_docs)]
async fn the_documentation_page_reads_the_document(app: Application) {
    app.get("/docs/api")
        .await
        .assert_ok()
        .assert_see("Scalar.createApiReference")
        .assert_see(r#"url: "/docs/api.json""#);
}

#[laravel::test]
async fn the_documentation_is_only_served_locally_unless_enabled(app: Application) {
    app.get("/docs/api").await.assert_not_found();
    app.get("/docs/api.json").await.assert_not_found();
}
