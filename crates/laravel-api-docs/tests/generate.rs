use std::path::Path;

use laravel_api_docs::{Route, generate_from};
use serde_json::{Value, json};

fn route(methods: &[&str], uri: &str, handler: &str, middleware: &[&str]) -> Route {
    serde_json::from_value(json!({ "methods": methods, "uri": uri, "handler": handler, "middleware": middleware }))
        .unwrap()
}

fn document() -> Value {
    let routes = [
        route(&["GET", "HEAD"], "/api/posts", "app::http::handlers::posts::index", &[]),
        route(
            &["POST"],
            "/api/posts",
            "app::http::handlers::posts::store",
            &["laravel::http::middleware::throttle::Throttle"],
        ),
        route(
            &["GET", "HEAD"],
            "/api/posts/{post}",
            "app::http::handlers::posts::show",
            &[],
        ),
        route(
            &["DELETE"],
            "/api/posts/{post}",
            "app::http::handlers::posts::destroy",
            &[],
        ),
        route(&["GET"], "/about", "app::http::handlers::posts::index", &[]),
        route(
            &["ANY"],
            "/api/{fallback}",
            "app::routes::api::routes::{{closure}}",
            &[],
        ),
    ];

    generate_from(
        &routes,
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/src"),
        "app",
    )
    .unwrap()
}

#[test]
fn only_the_apis_own_routes_are_documented_under_the_api_prefix() {
    let document = document();

    assert_eq!(document["servers"][0]["url"], "http://localhost/api");
    assert_eq!(
        document["paths"].as_object().unwrap().keys().collect::<Vec<_>>(),
        ["/posts", "/posts/{post}"]
    );
    assert!(document["paths"]["/posts"].get("head").is_none());
}

#[test]
fn a_validated_json_body_is_documented_with_its_rules() {
    let document = document();
    let store = &document["paths"]["/posts"]["post"];

    assert_eq!(store["summary"], "Creates a post");
    assert_eq!(
        store["requestBody"]["content"]["application/json"]["schema"],
        json!({ "$ref": "#/components/schemas/StorePost" })
    );

    let body = &document["components"]["schemas"]["StorePost"];
    assert_eq!(body["required"], json!(["title", "status"]));
    assert_eq!(
        body["properties"]["title"],
        json!({ "type": "string", "maxLength": 255 })
    );
    assert_eq!(
        body["properties"]["contact"],
        json!({ "type": ["string", "null"], "format": "email" })
    );
    assert_eq!(body["properties"]["status"]["enum"], json!(["draft", "published"]));

    assert!(store["responses"].get("422").is_some());
    assert!(store["responses"].get("429").is_some());
    assert_eq!(
        store["responses"]["201"]["content"]["application/json"]["schema"],
        json!({ "$ref": "#/components/schemas/Post" })
    );
}

#[test]
fn a_response_model_is_a_component_with_serdes_renames() {
    let document = document();
    let post = &document["components"]["schemas"]["Post"];

    assert_eq!(post["description"], "A blog post.");
    assert_eq!(
        post["properties"].as_object().unwrap().keys().collect::<Vec<_>>(),
        ["id", "title", "publishedAt", "status"]
    );
    assert_eq!(post["required"], json!(["id", "title", "status"]));
    assert_eq!(post["properties"]["title"]["description"], "The post's title.");
    assert_eq!(post["properties"]["publishedAt"]["type"], json!(["string", "null"]));
    assert_eq!(
        document["components"]["schemas"]["Status"],
        json!({ "type": "string", "enum": ["draft", "in_review", "published"] })
    );
}

#[test]
fn query_and_path_parameters_are_typed() {
    let document = document();

    let index = &document["paths"]["/posts"]["get"];
    assert_eq!(
        index["parameters"],
        json!([{ "name": "page", "in": "query", "required": false, "description": "The page to show.",
                 "schema": { "type": ["integer", "null"], "format": "int32", "minimum": 1 } }])
    );
    assert_eq!(
        index["responses"]["200"]["content"]["application/json"]["schema"]["items"],
        json!({ "$ref": "#/components/schemas/Post" })
    );

    let show = &document["paths"]["/posts/{post}"]["get"];
    assert_eq!(
        show["parameters"][0]["schema"],
        json!({ "type": "integer", "format": "int64", "minimum": 0 })
    );
}

#[test]
fn an_error_with_a_status_is_documented_with_its_message() {
    let document = document();
    let show = &document["paths"]["/posts/{post}"]["get"];

    assert_eq!(show["responses"]["404"]["description"], "The post was not found.");
    assert_eq!(
        show["responses"]["404"]["content"]["application/json"]["schema"]["properties"]["message"]["example"],
        "No such post."
    );
    assert!(
        document["paths"]["/posts/{post}"]["delete"]["responses"]
            .get("204")
            .is_some()
    );
}
