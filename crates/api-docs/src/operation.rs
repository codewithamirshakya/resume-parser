//! One route as an OpenAPI operation: what its handler takes (body, query, path), what it returns, the errors its
//! error type and middleware answer with, and its doc comment as the summary and description.

use std::collections::HashMap;

use proc_macro2::TokenStream;
use quote::ToTokens;
use serde_json::{Map, Value, json};
use syn::visit::Visit;
use syn::{Expr, FnArg, ItemFn, Pat, ReturnType, Stmt, Type};

use crate::Route;
use crate::json_macro;
use crate::schema::{Direction, Schemas, generic_types, peel};
use crate::source::{Module, TypeDef, doc_lines, doc_text, last_ident, type_ident};

pub fn operation(schemas: &mut Schemas<'_>, route: &Route, path_params: &[String]) -> Value {
    let mut operation = Map::new();
    let mut responses = Responses::default();

    operation.insert("operationId".into(), json!(operation_id(&route.handler)));
    operation.insert("tags".into(), json!([tag(&route.handler)]));

    let handler = schemas.index.handler(&route.handler);

    let mut parameters: Vec<Value> = path_params
        .iter()
        .map(|name| json!({ "name": name, "in": "path", "required": true, "schema": { "type": "string" } }))
        .collect();

    if let Some((module, function)) = handler {
        let lines = doc_lines(&function.attrs);
        let (summary, description) = summary_and_description(&lines);

        if let Some(summary) = summary {
            operation.insert("summary".into(), json!(summary));
        }
        if let Some(description) = description {
            operation.insert("description".into(), json!(description));
        }

        let locals = Locals::of(schemas, module, function);

        for argument in &function.sig.inputs {
            let FnArg::Typed(argument) = argument else { continue };
            let Some((extractor, inner)) = extractor(&argument.ty) else {
                continue;
            };

            match extractor.as_str() {
                "Valid" | "Json" | "Form" => {
                    if let Some(body) = request_body(schemas, module, inner, &extractor) {
                        operation.insert("requestBody".into(), body);
                    }

                    if extractor == "Valid" {
                        responses.add(422, validation_error());
                    }
                }
                "Query" => parameters.extend(query_parameters(schemas, module, inner)),
                "Path" => path_types(schemas, module, inner, &mut parameters),
                _ => {}
            }
        }

        returns(schemas, module, function, &locals, &mut responses);
    } else {
        responses.add(200, json!({ "description": "OK" }));
    }

    for middleware in &route.middleware {
        middleware_responses(middleware, &mut responses);
    }

    if !parameters.is_empty() {
        operation.insert("parameters".into(), Value::Array(parameters));
    }

    operation.insert("responses".into(), responses.into_value());

    Value::Object(operation)
}

#[derive(Default)]
struct Responses {
    by_status: std::collections::BTreeMap<u16, Value>,
}

impl Responses {
    /// Adds a response, keeping the first one given for a status.
    fn add(&mut self, status: u16, response: Value) {
        self.by_status.entry(status).or_insert(response);
    }

    fn into_value(self) -> Value {
        let mut responses = Map::new();

        for (status, response) in self.by_status {
            responses.insert(status.to_string(), response);
        }

        if responses.is_empty() {
            responses.insert("200".into(), json!({ "description": "OK" }));
        }

        Value::Object(responses)
    }
}

/// The first line of the doc comment as the summary, and the rest as the description.
fn summary_and_description(lines: &[String]) -> (Option<String>, Option<String>) {
    let mut paragraphs = lines.split(String::is_empty).filter(|paragraph| !paragraph.is_empty());

    let Some(first) = paragraphs.next() else {
        return (None, None);
    };
    let first = first.join(" ");

    // A short first sentence is the summary; a long first paragraph is a description...
    let (summary, rest_of_first) = match first.find(". ") {
        Some(end) if end < 120 => (
            first[..=end].trim().to_string(),
            Some(first[end + 1..].trim().to_string()),
        ),
        _ if first.len() <= 120 => (first.clone(), None),
        _ => (String::new(), Some(first.clone())),
    };

    let description: Vec<String> = rest_of_first
        .into_iter()
        .chain(paragraphs.map(|paragraph| paragraph.join(" ")))
        .filter(|text| !text.is_empty())
        .collect();

    let summary = (!summary.is_empty()).then_some(summary.trim_end_matches('.').to_string());

    (summary, (!description.is_empty()).then(|| description.join("\n\n")))
}

fn operation_id(handler: &str) -> String {
    let segments: Vec<&str> = handler.split("::").collect();

    segments[segments.len().saturating_sub(2)..].join(".")
}

/// The handler's module as a tag: `posts` → `Posts`, `resume_parses` → `Resume parses`.
pub fn tag(handler: &str) -> String {
    let segments: Vec<&str> = handler.split("::").collect();
    let module = segments
        .get(segments.len().saturating_sub(2))
        .copied()
        .unwrap_or("default");
    let words = module.replace('_', " ");
    let mut chars = words.chars();

    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// The extractor a handler argument is (`Valid`, `Query`, ...) and the type it extracts.
fn extractor(ty: &Type) -> Option<(String, &Type)> {
    let Type::Path(path) = peel(ty) else { return None };
    let last = path.path.segments.last()?;
    let generics = generic_types(&last.arguments);

    Some((last.ident.to_string(), *generics.first()?))
}

fn request_body(schemas: &mut Schemas<'_>, module: &Module, ty: &Type, extractor: &str) -> Option<Value> {
    let Type::Path(path) = peel(ty) else { return None };

    if let Some(TypeDef::Struct(def_module, item)) = schemas.index.type_def(module, &path.path) {
        let object = schemas.object(def_module, item, Direction::Request);
        let description = doc_text(&item.attrs);

        let (content_type, schema) = if object.has_files() {
            ("multipart/form-data", object.into_schema_for_form(description))
        } else if extractor == "Form" {
            ("application/x-www-form-urlencoded", object.into_schema(description))
        } else {
            let name = item.ident.to_string();
            schemas.components.insert(name.clone(), object.into_schema(description));
            (
                "application/json",
                json!({ "$ref": format!("#/components/schemas/{name}") }),
            )
        };

        return Some(json!({ "required": true, "content": { content_type: { "schema": schema } } }));
    }

    let schema = schemas.of(module, ty, Direction::Request);

    Some(json!({ "required": true, "content": { "application/json": { "schema": schema } } }))
}

fn query_parameters(schemas: &mut Schemas<'_>, module: &Module, ty: &Type) -> Vec<Value> {
    let Type::Path(path) = peel(ty) else { return Vec::new() };
    let Some(TypeDef::Struct(def_module, item)) = schemas.index.type_def(module, &path.path) else {
        return Vec::new();
    };

    schemas
        .object(def_module, item, Direction::Request)
        .properties
        .into_iter()
        .map(|property| {
            let mut parameter = json!({
                "name": property.name,
                "in": "query",
                "required": property.required,
                "schema": property.schema,
            });

            if let Some(description) = property.description {
                parameter["description"] = json!(description);
            }

            parameter
        })
        .collect()
}

/// Gives the route's path parameters the types `Path<..>` reads them as: a tuple by position, one type for a single
/// parameter, or a struct's fields by name.
fn path_types(schemas: &mut Schemas<'_>, module: &Module, ty: &Type, parameters: &mut [Value]) {
    let positions: Vec<usize> = (0..parameters.len())
        .filter(|&i| parameters[i]["in"] == "path")
        .collect();

    match peel(ty) {
        Type::Tuple(tuple) => {
            for (&i, ty) in positions.iter().zip(&tuple.elems) {
                parameters[i]["schema"] = schemas.of(module, ty, Direction::Request);
            }
        }
        Type::Path(path) => {
            if let Some(TypeDef::Struct(def_module, item)) = schemas.index.type_def(module, &path.path) {
                let properties = schemas.object(def_module, item, Direction::Request).properties;

                for &i in &positions {
                    if let Some(property) = properties
                        .iter()
                        .find(|property| parameters[i]["name"] == property.name.as_str())
                    {
                        parameters[i]["schema"] = property.schema.clone();
                    }
                }
            } else if let [i] = positions.as_slice() {
                parameters[*i]["schema"] = schemas.of(module, ty, Direction::Request);
            }
        }
        _ => {}
    }
}

/// The types of a handler's locals that its responses use: arguments it binds, `let` bindings with a type, and
/// `let` bindings from a call to one of the application's functions (`let parsed = parse(..).await?`).
struct Locals {
    types: HashMap<String, (Type, bool)>,
}

impl Locals {
    fn of(schemas: &Schemas<'_>, module: &Module, function: &ItemFn) -> Self {
        let mut types = HashMap::new();

        for argument in &function.sig.inputs {
            if let FnArg::Typed(argument) = argument {
                // `Valid(input): Valid<ParseResumes>` binds `input` to the extracted type...
                match &*argument.pat {
                    Pat::Ident(ident) => {
                        types.insert(ident.ident.to_string(), ((*argument.ty).clone(), false));
                    }
                    Pat::TupleStruct(tuple) => {
                        if let (Some(Pat::Ident(ident)), Some((_, inner))) =
                            (tuple.elems.first(), extractor(&argument.ty))
                        {
                            types.insert(ident.ident.to_string(), (inner.clone(), false));
                        }
                    }
                    _ => {}
                }
            }
        }

        for stmt in &function.block.stmts {
            let Stmt::Local(local) = stmt else { continue };

            let (name, annotated) = match &local.pat {
                Pat::Ident(ident) => (ident.ident.to_string(), None),
                Pat::Type(typed) => match &*typed.pat {
                    Pat::Ident(ident) => (ident.ident.to_string(), Some((*typed.ty).clone())),
                    _ => continue,
                },
                _ => continue,
            };

            if let Some(ty) = annotated {
                types.insert(name, (ty, false));
                continue;
            }

            if let Some(init) = &local.init
                && let Some(ty) = call_type(schemas, module, &init.expr)
            {
                types.insert(name, ty);
            }
        }

        Locals { types }
    }
}

/// The type a call to one of the application's functions gives, through `.await` and `?`. The flag says whether it
/// is still wrapped (no `?` unwrapped the function's `Result`).
fn call_type(schemas: &Schemas<'_>, module: &Module, expr: &Expr) -> Option<(Type, bool)> {
    let mut expr = expr;
    let mut tried = false;

    loop {
        match expr {
            Expr::Try(inner) => {
                tried = true;
                expr = &inner.expr;
            }
            Expr::Await(inner) => expr = &inner.base,
            Expr::Paren(inner) => expr = &inner.expr,
            _ => break,
        }
    }

    let Expr::Call(call) = expr else { return None };
    let Expr::Path(path) = &*call.func else { return None };
    let (_, function) = schemas.index.function(module, &path.path)?;
    let ReturnType::Type(_, output) = &function.sig.output else {
        return None;
    };

    if tried
        && let Type::Path(path) = peel(output)
        && let Some(last) = path.path.segments.last()
        && matches!(last.ident.to_string().as_str(), "Result" | "Option")
        && let Some(ok) = generic_types(&last.arguments).first()
    {
        return Some(((*ok).clone(), false));
    }

    Some(((**output).clone(), !tried))
}

fn returns(schemas: &mut Schemas<'_>, module: &Module, function: &ItemFn, locals: &Locals, responses: &mut Responses) {
    let ReturnType::Type(_, output) = &function.sig.output else {
        responses.add(200, json!({ "description": "OK" }));
        return;
    };

    let (ok, error) = split_result(output);
    let status = success_status(function);

    responses.add(status, success_response(schemas, module, function, locals, ok, status));

    if let Some(error) = error {
        error_responses(schemas, module, error, responses);
    }
}

/// A `Result`'s success and error types. `laravel::Result<T>` has no error type to document.
fn split_result(ty: &Type) -> (&Type, Option<&Type>) {
    if let Type::Path(path) = peel(ty)
        && let Some(last) = path.path.segments.last()
        && last.ident == "Result"
    {
        let generics = generic_types(&last.arguments);

        return match generics.as_slice() {
            [ok, error] => (ok, Some(error)),
            [ok] => (ok, None),
            _ => (ty, None),
        };
    }

    (ty, None)
}

/// 201 when the handler answers with `StatusCode::CREATED`, 204 for `NO_CONTENT`, else 200.
fn success_status(function: &ItemFn) -> u16 {
    let body = function.block.to_token_stream().to_string();

    if body.contains("StatusCode :: CREATED") {
        201
    } else if body.contains("StatusCode :: ACCEPTED") {
        202
    } else if body.contains("StatusCode :: NO_CONTENT") {
        204
    } else {
        200
    }
}

fn success_response(
    schemas: &mut Schemas<'_>,
    module: &Module,
    function: &ItemFn,
    locals: &Locals,
    ok: &Type,
    status: u16,
) -> Value {
    let description = match status {
        201 => "Created",
        202 => "Accepted",
        204 => "No Content",
        _ => "OK",
    };

    let ok = match peel(ok) {
        // `(StatusCode, Json<T>)`: the body is the last element...
        Type::Tuple(tuple) if !tuple.elems.is_empty() => tuple.elems.last().expect("not empty"),
        ok => ok,
    };

    let Some(name) = type_ident(ok) else {
        return json!({ "description": description });
    };

    let (content_type, schema) = match name.as_str() {
        "Json" => {
            let inner = extractor(ok).map(|(_, inner)| inner);

            match inner {
                Some(inner) if type_ident(inner).is_some_and(|ident| ident == "Value") => (
                    "application/json",
                    json_bodies(schemas, module, &function.block.to_token_stream(), locals),
                ),
                Some(inner) => ("application/json", Some(schemas.of(module, inner, Direction::Response))),
                None => ("application/json", None),
            }
        }
        "Html" | "View" => ("text/html", Some(json!({ "type": "string" }))),
        "String" | "str" => ("text/plain", Some(json!({ "type": "string" }))),
        "Redirect" => return json!({ "description": "Redirect" }),
        "StatusCode" => return json!({ "description": description }),
        _ => return json!({ "description": description }),
    };

    match schema {
        Some(schema) => json!({ "description": description, "content": { content_type: { "schema": schema } } }),
        None => json!({ "description": description }),
    }
}

/// The schema of the `json!` bodies in some code: one, or each as one of them.
fn json_bodies(schemas: &mut Schemas<'_>, module: &Module, tokens: &TokenStream, locals: &Locals) -> Option<Value> {
    let block: syn::Block = syn::parse2(quote::quote!({ #tokens })).ok()?;
    let mut finder = JsonMacros::default();
    finder.visit_block(&block);

    let mut bodies: Vec<Value> = finder
        .bodies
        .into_iter()
        .map(|tokens| {
            let value = json_macro::parse(tokens);

            json_macro::schema(&value, &mut |expr| expr_schema(schemas, module, locals, expr))
        })
        .collect();

    match bodies.len() {
        0 => None,
        1 => bodies.pop(),
        _ => Some(json!({ "oneOf": bodies })),
    }
}

#[derive(Default)]
struct JsonMacros {
    bodies: Vec<TokenStream>,
}

impl<'ast> Visit<'ast> for JsonMacros {
    fn visit_macro(&mut self, mac: &'ast syn::Macro) {
        if last_ident(&mac.path) == "json" {
            self.bodies.push(mac.tokens.clone());
        }
    }
}

/// The schema of a Rust expression in a `json!` body: a local whose type is known, or a value whose method shows
/// what it is (`.to_string()`, `.len()`).
fn expr_schema(schemas: &mut Schemas<'_>, module: &Module, locals: &Locals, tokens: &TokenStream) -> Value {
    let Ok(expr) = syn::parse2::<Expr>(tokens.clone()) else {
        return json!({});
    };

    match &expr {
        Expr::Path(path) => {
            if let Some(ident) = path.path.get_ident()
                && let Some((ty, _)) = locals.types.get(&ident.to_string())
            {
                return schemas.of(module, ty, Direction::Response);
            }

            json!({})
        }
        Expr::MethodCall(call) => match call.method.to_string().as_str() {
            "to_string" | "to_owned" | "format" | "as_str" | "into_string" | "to_lowercase" | "to_uppercase" => {
                json!({ "type": "string" })
            }
            "len" | "count" => json!({ "type": "integer", "minimum": 0 }),
            name if name.starts_with("is_") || name.starts_with("has_") => json!({ "type": "boolean" }),
            _ => json!({}),
        },
        Expr::Macro(mac) if last_ident(&mac.mac.path) == "format" => json!({ "type": "string" }),
        Expr::Lit(_) => json!({}),
        _ => json!({}),
    }
}

/// The responses an error type gives: its `#[status(..)]`, or the status and `json!` body of its `IntoResponse`.
fn error_responses(schemas: &mut Schemas<'_>, module: &Module, error: &Type, responses: &mut Responses) {
    let Type::Path(path) = peel(error) else { return };
    let Some(def) = schemas.index.type_def(module, &path.path) else {
        return;
    };

    let message = error_message(def.attrs());
    let description = doc_lines(def.attrs())
        .into_iter()
        .take_while(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let description = if description.is_empty() {
        def.name()
    } else {
        description
    };

    if let Some(status) = status_attr(def.attrs()) {
        responses.add(status, error_response(&description, message_schema(message.as_deref())));
        return;
    }

    let Some((impl_module, implementation)) = schemas.index.trait_impl("IntoResponse", &def.name()) else {
        return;
    };

    let tokens = implementation.to_token_stream();
    let status = status_code(&tokens.to_string()).unwrap_or(500);

    let locals = Locals { types: HashMap::new() };
    let schema = json_bodies(schemas, impl_module, &tokens, &locals).map(|mut schema| {
        // `self.to_string()` is the `#[error("..")]` message...
        if let Some(message) = &message
            && let Some(properties) = schema.get_mut("properties").and_then(Value::as_object_mut)
        {
            for property in properties.values_mut() {
                if property.get("example").is_none() && property["type"] == "string" {
                    property["example"] = json!(message);
                    break;
                }
            }
        }

        schema
    });

    let schema = schema.unwrap_or_else(|| message_schema(message.as_deref()));

    responses.add(status, error_response(&description, schema));
}

fn error_response(description: &str, schema: Value) -> Value {
    json!({ "description": description, "content": { "application/json": { "schema": schema } } })
}

fn message_schema(message: Option<&str>) -> Value {
    let mut property = json!({ "type": "string" });

    if let Some(message) = message {
        property["example"] = json!(message);
    }

    json!({ "type": "object", "properties": { "message": property }, "required": ["message"] })
}

fn error_message(attrs: &[syn::Attribute]) -> Option<String> {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("error"))
        .find_map(|attr| attr.parse_args::<syn::LitStr>().ok().map(|text| text.value()))
}

fn status_attr(attrs: &[syn::Attribute]) -> Option<u16> {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("status"))
        .find_map(|attr| attr.parse_args::<syn::LitInt>().ok()?.base10_parse().ok())
}

/// The status a `StatusCode::NAME` in some code names.
fn status_code(code: &str) -> Option<u16> {
    const STATUSES: &[(&str, u16)] = &[
        ("BAD_REQUEST", 400),
        ("UNAUTHORIZED", 401),
        ("PAYMENT_REQUIRED", 402),
        ("FORBIDDEN", 403),
        ("NOT_FOUND", 404),
        ("METHOD_NOT_ALLOWED", 405),
        ("NOT_ACCEPTABLE", 406),
        ("REQUEST_TIMEOUT", 408),
        ("CONFLICT", 409),
        ("GONE", 410),
        ("PAYLOAD_TOO_LARGE", 413),
        ("UNSUPPORTED_MEDIA_TYPE", 415),
        ("UNPROCESSABLE_ENTITY", 422),
        ("LOCKED", 423),
        ("TOO_MANY_REQUESTS", 429),
        ("INTERNAL_SERVER_ERROR", 500),
        ("NOT_IMPLEMENTED", 501),
        ("BAD_GATEWAY", 502),
        ("SERVICE_UNAVAILABLE", 503),
        ("GATEWAY_TIMEOUT", 504),
    ];

    STATUSES
        .iter()
        .find(|(name, _)| code.contains(&format!("StatusCode :: {name}")))
        .map(|(_, status)| *status)
}

fn validation_error() -> Value {
    json!({
        "description": "Validation error",
        "content": { "application/json": { "schema": {
            "type": "object",
            "properties": {
                "message": { "type": "string", "description": "The first error, and how many more there are.", "example": "The files field is required." },
                "errors": {
                    "type": "object",
                    "description": "Each invalid field's errors.",
                    "additionalProperties": { "type": "array", "items": { "type": "string" } },
                },
            },
            "required": ["message", "errors"],
        } } },
    })
}

/// The responses a route's middleware gives before the handler runs.
fn middleware_responses(middleware: &str, responses: &mut Responses) {
    let name = middleware.rsplit("::").next().unwrap_or(middleware);

    let (status, description, message) = match name {
        "Throttle" => (429, "Too many requests", "Too Many Attempts."),
        "LimitUploads" | "LimitBody" => (413, "The request body or upload is too large", "Content Too Large"),
        "Timeout" => (503, "The request took too long", "Service Unavailable"),
        "Authenticate" | "Auth" | "RequireAuth" => (401, "Unauthenticated", "Unauthenticated."),
        "Authorize" | "Can" => (403, "Forbidden", "This action is unauthorized."),
        "EnsureEmailIsVerified" | "Verified" => (
            409,
            "The email address is not verified",
            "Your email address is not verified.",
        ),
        _ => return,
    };

    responses.add(status, error_response(description, message_schema(Some(message))));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(|line| line.trim().to_string()).collect()
    }

    #[test]
    fn the_first_sentence_is_the_summary() {
        assert_eq!(
            summary_and_description(&lines("Parses resumes. Answers in normal apply's keys.\n\nMore here.")),
            (
                Some("Parses resumes".into()),
                Some("Answers in normal apply's keys.\n\nMore here.".into())
            )
        );
        assert_eq!(
            summary_and_description(&lines("Lists posts")),
            (Some("Lists posts".into()), None)
        );
    }

    #[test]
    fn a_tag_is_the_handlers_module_in_words() {
        assert_eq!(tag("app::http::handlers::resume_parses::store"), "Resume parses");
        assert_eq!(
            operation_id("app::http::handlers::resume_parses::store"),
            "resume_parses.store"
        );
    }

    #[test]
    fn status_codes_are_read_from_code() {
        assert_eq!(status_code("(StatusCode :: BAD_GATEWAY , Json (body))"), Some(502));
        assert_eq!(status_code("nothing"), None);
    }
}
