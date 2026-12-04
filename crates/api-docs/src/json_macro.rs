//! The shape of a `json!({..})` body: its literal keys and values as they are, and each Rust expression in it as the
//! schema of the value it computes, as far as the handler shows it.

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use serde_json::{Map, Value, json};

/// What a value in `json!` is.
pub enum JsonValue {
    Object(Vec<(String, JsonValue)>),
    Array(Vec<JsonValue>),
    Literal(Value),
    /// A Rust expression, such as `parsed` or `self.to_string()`.
    Expr(TokenStream),
}

pub fn parse(tokens: TokenStream) -> JsonValue {
    let tokens: Vec<TokenTree> = tokens.into_iter().collect();

    value(&tokens)
}

fn value(tokens: &[TokenTree]) -> JsonValue {
    match tokens {
        [TokenTree::Group(group)] if group.delimiter() == Delimiter::Brace => object(group.stream()),
        [TokenTree::Group(group)] if group.delimiter() == Delimiter::Bracket => {
            JsonValue::Array(split(group.stream(), ',').iter().map(|item| value(item)).collect())
        }
        [TokenTree::Literal(literal)] => literal_value(&literal.to_string())
            .map(JsonValue::Literal)
            .unwrap_or_else(|| JsonValue::Expr(tokens.iter().cloned().collect())),
        [TokenTree::Punct(minus), TokenTree::Literal(literal)] if minus.as_char() == '-' => {
            match literal_value(&format!("-{literal}")) {
                Some(value) => JsonValue::Literal(value),
                None => JsonValue::Expr(tokens.iter().cloned().collect()),
            }
        }
        [TokenTree::Ident(ident)] if ident == "true" => JsonValue::Literal(json!(true)),
        [TokenTree::Ident(ident)] if ident == "false" => JsonValue::Literal(json!(false)),
        [TokenTree::Ident(ident)] if ident == "null" => JsonValue::Literal(Value::Null),
        _ => JsonValue::Expr(tokens.iter().cloned().collect()),
    }
}

fn object(tokens: TokenStream) -> JsonValue {
    let mut fields = Vec::new();

    for entry in split(tokens, ',') {
        let Some(colon) = top_level_colon(&entry) else { continue };
        let (key, rest) = entry.split_at(colon);

        let key = match key {
            [TokenTree::Literal(literal)] => match literal_value(&literal.to_string()) {
                Some(Value::String(key)) => key,
                _ => literal.to_string(),
            },
            _ => key.iter().map(ToString::to_string).collect::<Vec<_>>().join(""),
        };

        fields.push((key, value(&rest[1..])));
    }

    JsonValue::Object(fields)
}

/// The tokens between top-level separators. A `::` in a path is not a `:`.
fn split(tokens: TokenStream, separator: char) -> Vec<Vec<TokenTree>> {
    let mut parts = vec![Vec::new()];

    for token in tokens {
        match &token {
            TokenTree::Punct(punct) if punct.as_char() == separator => parts.push(Vec::new()),
            _ => parts.last_mut().expect("parts is never empty").push(token),
        }
    }

    parts.retain(|part| !part.is_empty());
    parts
}

fn top_level_colon(tokens: &[TokenTree]) -> Option<usize> {
    tokens.iter().enumerate().position(|(i, token)| {
        let TokenTree::Punct(punct) = token else { return false };

        if punct.as_char() != ':' {
            return false;
        }

        let joined_with_next = punct.spacing() == proc_macro2::Spacing::Joint;
        let after_colon = i > 0 && matches!(&tokens[i - 1], TokenTree::Punct(previous) if previous.as_char() == ':');

        !joined_with_next && !after_colon
    })
}

fn literal_value(text: &str) -> Option<Value> {
    match syn::parse_str::<syn::Lit>(text).ok()? {
        syn::Lit::Str(text) => Some(json!(text.value())),
        syn::Lit::Int(int) => int.base10_parse::<i64>().ok().map(|int| json!(int)),
        syn::Lit::Float(float) => float.base10_parse::<f64>().ok().map(|float| json!(float)),
        syn::Lit::Bool(boolean) => Some(json!(boolean.value)),
        _ => text
            .strip_prefix('-')
            .and_then(|number| number.parse::<f64>().ok())
            .map(|number| json!(-number)),
    }
}

/// The schema of a `json!` value. `expr` gives the schema of a Rust expression in it.
pub fn schema(value: &JsonValue, expr: &mut dyn FnMut(&TokenStream) -> Value) -> Value {
    match value {
        JsonValue::Object(fields) => {
            let mut properties = Map::new();

            for (key, value) in fields {
                properties.insert(key.clone(), schema(value, expr));
            }

            let required: Vec<&String> = fields.iter().map(|(key, _)| key).collect();

            json!({ "type": "object", "properties": properties, "required": required })
        }
        JsonValue::Array(items) => match items.first() {
            Some(first) => json!({ "type": "array", "items": schema(first, expr) }),
            None => json!({ "type": "array" }),
        },
        JsonValue::Literal(literal) => {
            let kind = match literal {
                Value::String(_) => "string",
                Value::Number(number) if number.is_i64() => "integer",
                Value::Number(_) => "number",
                Value::Bool(_) => "boolean",
                _ => "null",
            };

            json!({ "type": kind, "example": literal })
        }
        JsonValue::Expr(tokens) => expr(tokens),
    }
}
