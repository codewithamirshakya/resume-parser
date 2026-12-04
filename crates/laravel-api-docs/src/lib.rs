//! OpenAPI documentation for a Laravel for Rust application, without annotations: the routes come from the route
//! table, and what each one takes and answers comes from its handler's source — the `#[validate(..)]` rules of the
//! input it validates, the `Json` it returns, the `json!` bodies it builds, its error type's status, and the
//! responses its middleware gives — with the doc comments as descriptions.
//!
//! Register [`ApiDocsServiceProvider`] and remember the routes when the application starts:
//!
//! ```ignore
//! // src/app.rs
//! .with_providers(|providers| {
//!     providers.add(laravel_api_docs::ApiDocsServiceProvider);
//! })
//!
//! // src/main.rs
//! let app = app::create();
//! laravel_api_docs::remember_routes(&app);
//! app.run()
//! ```
//!
//! The documentation is at `/docs/api` and the document at `/docs/api.json`, in the `local` environment unless
//! `API_DOCS_ENABLED` says otherwise. `api-docs:export` writes the document to a file.

mod json_macro;
mod operation;
mod schema;
mod source;

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use laravel::Application;
use laravel::config::{Config, Env, Section};
use laravel::console::{Console, clap};
use laravel::container::Registrar;
use laravel::foundation::ServiceProvider;
use laravel::prelude::*;
use laravel::view::Html;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::schema::Schemas;
use crate::source::SourceIndex;

/// The documentation's settings, from the environment.
#[derive(Debug, Clone, laravel::config::Section)]
pub struct ApiDocs {
    /// Whether `/docs/api` is served. Unset, it is served in the `local` environment only.
    #[env("API_DOCS_ENABLED")]
    pub enabled: Option<bool>,

    /// Where the documentation is served; the document is at this path with `.json` added.
    #[env("API_DOCS_PATH", default = "docs/api")]
    pub path: String,

    /// The prefix of the routes to document, as `api` documents `/api/...`. Empty documents every route.
    #[env("API_DOCS_API_PATH", default = "api")]
    pub api_path: String,

    /// The document's title. Unset, it is the application's name.
    #[env("API_DOCS_TITLE")]
    pub title: Option<String>,

    /// The documentation page: `scalar` or `stoplight`.
    #[env("API_DOCS_UI", default = "scalar")]
    pub ui: String,

    #[env("API_DOCS_VERSION", default = "0.1.0")]
    pub version: String,

    #[env("API_DOCS_DESCRIPTION")]
    pub description: Option<String>,

    /// The application's source directory, read for the handlers and types.
    #[env("API_DOCS_SOURCE", default = "src")]
    pub source: String,

    /// The application's library name, which its handler paths start with.
    #[env("API_DOCS_CRATE", default = "app")]
    pub crate_name: String,
}

impl ApiDocs {
    fn is_enabled(&self) -> bool {
        self.enabled.unwrap_or_else(|| laravel::config().app.env.is_local())
    }

    fn settings(&self) -> Settings {
        let config = laravel::config();

        Settings {
            title: self.title.clone().unwrap_or_else(|| config.app.name.clone()),
            version: self.version.clone(),
            description: self.description.clone(),
            server_url: config.app.url.trim_end_matches('/').to_string(),
            api_path: self.api_path.trim_matches('/').to_string(),
            crate_name: self.crate_name.clone(),
            source: PathBuf::from(&self.source),
        }
    }

    fn ui_path(&self) -> String {
        format!("/{}", self.path.trim_matches('/'))
    }
}

pub struct ApiDocsServiceProvider;

impl ServiceProvider for ApiDocsServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let docs = app.config().section::<ApiDocs>().clone();
        let ui = docs.ui_path();

        app.routing().routes(move |route| {
            route.get(&ui, show);
            route.get(&format!("{ui}.json"), document);
        });

        app.commands().add::<ExportApiDocs>();
    }
}

static ROUTES: OnceLock<Vec<Route>> = OnceLock::new();

/// Keeps the application's routes for `/docs/api.json`, which a handler cannot read from the application itself.
pub fn remember_routes(app: &Application) {
    let _ = ROUTES.set(routes_of(app));
}

fn routes_of(app: &Application) -> Vec<Route> {
    app.routes().iter().map(Route::from).collect()
}

/// `GET /docs/api`: the documentation, read from `/docs/api.json`.
pub async fn show(docs: Section<ApiDocs>) -> laravel::Result<Html> {
    if !docs.is_enabled() {
        return Err(laravel::abort(404));
    }

    let settings = docs.settings();

    Ok(Html::raw(page(
        &docs.ui,
        &settings.title,
        &format!("{}.json", docs.ui_path()),
    )))
}

/// `GET /docs/api.json`: the OpenAPI document, read from the routes and source as they are now.
pub async fn document(docs: Section<ApiDocs>) -> laravel::Result<Json<Value>> {
    if !docs.is_enabled() {
        return Err(laravel::abort(404));
    }

    let Some(routes) = ROUTES.get() else {
        return Err(laravel::abort_with(
            503,
            "The API documentation needs the routes: call `laravel_api_docs::remember_routes(&app)` in `src/main.rs`.",
        ));
    };

    let document = generate(routes, &docs.settings()).map_err(|error| {
        laravel::abort_with(500, format!("The API documentation could not read the source: {error}"))
    })?;

    Ok(Json(document))
}

/// Write the OpenAPI document to a file.
#[derive(clap::Parser)]
#[command(name = "api-docs:export")]
pub struct ExportApiDocs {
    /// Where to write the document.
    #[arg(long, default_value = "api.json")]
    path: PathBuf,
}

#[laravel::console::command]
impl ExportApiDocs {
    async fn handle(self, app: &Application, docs: Section<ApiDocs>, console: &mut Console) -> laravel::Result<()> {
        let document = generate(&routes_of(app), &docs.settings())?;
        let operations: usize = document["paths"]
            .as_object()
            .map(|paths| paths.values().filter_map(Value::as_object).map(Map::len).sum())
            .unwrap_or(0);

        std::fs::write(&self.path, serde_json::to_string_pretty(&document)? + "\n")?;

        console.success(format!(
            "Documented {operations} operations in `{}`.",
            self.path.display()
        ));

        Ok(())
    }
}

/// A route as the route table lists it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Route {
    pub methods: Vec<String>,
    pub uri: String,
    pub handler: String,
    #[serde(default)]
    pub middleware: Vec<String>,
}

impl From<&laravel::routing::RouteInfo> for Route {
    fn from(route: &laravel::routing::RouteInfo) -> Self {
        Route {
            methods: route.methods.clone(),
            uri: route.uri.clone(),
            handler: route.handler.clone(),
            middleware: route.middleware.clone(),
        }
    }
}

/// What the document says about the API as a whole, and where to read the application from.
#[derive(Debug, Clone)]
pub struct Settings {
    pub title: String,
    pub version: String,
    pub description: Option<String>,
    /// The application's URL; the API is at this URL and `api_path`.
    pub server_url: String,
    pub api_path: String,
    pub crate_name: String,
    pub source: PathBuf,
}

/// The OpenAPI 3.1 document for these routes, read from the application's source.
pub fn generate(routes: &[Route], settings: &Settings) -> std::io::Result<Value> {
    let index = SourceIndex::load(&settings.source, &settings.crate_name)?;
    let mut schemas = Schemas::new(&index);
    let prefix = if settings.api_path.is_empty() {
        String::new()
    } else {
        format!("/{}", settings.api_path)
    };

    let mut paths = std::collections::BTreeMap::<String, Map<String, Value>>::new();

    for route in routes {
        if !is_documented(route, settings, &prefix) {
            continue;
        }

        let uri = route.uri[prefix.len()..].to_string();
        let (path, path_params) = openapi_path(if uri.is_empty() { "/" } else { &uri });

        for method in &route.methods {
            let method = method.to_lowercase();

            if !matches!(method.as_str(), "get" | "post" | "put" | "patch" | "delete" | "options") {
                continue;
            }

            let operation = operation::operation(&mut schemas, route, &path_params);
            paths.entry(path.clone()).or_default().insert(method, operation);
        }
    }

    let mut info = json!({ "title": settings.title, "version": settings.version });

    if let Some(description) = &settings.description {
        info["description"] = json!(description);
    }

    let tags: std::collections::BTreeSet<String> = paths
        .values()
        .flat_map(|operations| operations.values())
        .filter_map(|operation| operation["tags"][0].as_str().map(str::to_string))
        .collect();

    Ok(json!({
        "openapi": "3.1.0",
        "info": info,
        "servers": [{ "url": format!("{}{prefix}", settings.server_url) }],
        "tags": tags.iter().map(|tag| json!({ "name": tag })).collect::<Vec<_>>(),
        "paths": paths,
        "components": { "schemas": schemas.components },
    }))
}

/// A route of the application's own, under the API's prefix, with a named handler (not a closure or a framework
/// route such as a fallback).
fn is_documented(route: &Route, settings: &Settings, prefix: &str) -> bool {
    let under_prefix = prefix.is_empty()
        || route.uri == prefix
        || route.uri.strip_prefix(prefix).is_some_and(|rest| rest.starts_with('/'));

    under_prefix
        && route.handler.starts_with(&format!("{}::", settings.crate_name))
        && !route.handler.contains("{{closure}}")
        && !route.methods.iter().any(|method| method == "ANY")
}

/// The route's URI as an OpenAPI path, `{*rest}` as `{rest}`, and its parameters' names.
fn openapi_path(uri: &str) -> (String, Vec<String>) {
    let mut path = String::new();
    let mut params = Vec::new();
    let mut rest = uri;

    while let Some(start) = rest.find('{') {
        let Some(end) = rest[start..].find('}') else { break };
        let name = rest[start + 1..start + end].trim_start_matches('*').to_string();

        path.push_str(&rest[..start]);
        path.push_str(&format!("{{{name}}}"));
        params.push(name);
        rest = &rest[start + end + 1..];
    }

    path.push_str(rest);

    (path, params)
}

/// The documentation page reading the document: Scalar, or Stoplight Elements.
fn page(ui: &str, title: &str, document_url: &str) -> String {
    let template = match ui {
        "stoplight" => include_str!("../resources/stoplight.html"),
        _ => include_str!("../resources/scalar.html"),
    };

    template
        .replace("{{ title_js }}", &script_string(title))
        .replace("{{ document_url_js }}", &script_string(document_url))
        .replace("{{ title }}", &escape(title))
        .replace("{{ document_url }}", &escape(document_url))
}

/// A string for a `<script>`: JSON, with `<` escaped so it cannot close the script.
fn script_string(text: &str) -> String {
    Value::String(text.to_string()).to_string().replace('<', "\\u003c")
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

/// Reads the application in `src` and documents these routes, for tests.
pub fn generate_from(routes: &[Route], src: &Path, crate_name: &str) -> std::io::Result<Value> {
    generate(
        routes,
        &Settings {
            title: "API".into(),
            version: "0.1.0".into(),
            description: None,
            server_url: "http://localhost".into(),
            api_path: "api".into(),
            crate_name: crate_name.into(),
            source: src.to_path_buf(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_cannot_be_broken_out_of_by_its_title() {
        let page = page("scalar", "Amir's </script> API", "/docs/api.json");

        assert!(page.contains(r#"title: "Amir's \u003c/script> API""#));
        assert!(page.contains("<title>Amir&#39;s &lt;/script&gt; API</title>"));
        assert!(page.contains(r#"url: "/docs/api.json""#));
        assert!(page.contains("showDeveloperTools: 'never'"));
    }

    #[test]
    fn a_route_uri_is_an_openapi_path() {
        assert_eq!(
            openapi_path("/posts/{post}/comments/{*rest}"),
            (
                "/posts/{post}/comments/{rest}".into(),
                vec!["post".into(), "rest".into()]
            )
        );
    }
}
