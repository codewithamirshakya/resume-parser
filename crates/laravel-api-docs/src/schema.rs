//! Rust types to JSON Schema: primitives and std collections directly, the application's structs and enums from
//! their definitions (with serde's renames and the `#[validate(..)]` rules on input fields), shared as components.

use std::collections::{BTreeMap, HashSet};

use serde_json::{Map, Value, json};
use syn::punctuated::Punctuated;
use syn::{Expr, Fields, GenericArgument, Lit, Meta, PathArguments, Token, Type};

use crate::source::{Module, SourceIndex, TypeDef, doc_text, type_ident};

/// Whether a type is read from a request (its validation rules apply) or written to a response.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Request,
    Response,
}

pub struct Schemas<'a> {
    pub index: &'a SourceIndex,
    pub components: BTreeMap<String, Value>,
    building: HashSet<String>,
}

/// A struct's fields as properties, for a request body or query string.
pub struct Object {
    pub properties: Vec<Property>,
}

pub struct Property {
    pub name: String,
    pub schema: Value,
    pub required: bool,
    pub description: Option<String>,
    /// A list of uploaded files, which a form sends as `name[]`.
    pub is_file_list: bool,
    pub is_file: bool,
}

impl<'a> Schemas<'a> {
    pub fn new(index: &'a SourceIndex) -> Self {
        Schemas {
            index,
            components: BTreeMap::new(),
            building: HashSet::new(),
        }
    }

    /// The schema of a type written in `module`.
    pub fn of(&mut self, module: &Module, ty: &Type, direction: Direction) -> Value {
        let (schema, _) = self.of_optional(module, ty, direction);

        schema
    }

    /// The schema of a type, and whether it is an `Option`.
    fn of_optional(&mut self, module: &Module, ty: &Type, direction: Direction) -> (Value, bool) {
        let ty = peel(ty);

        let Type::Path(path) = ty else {
            return match ty {
                Type::Array(array) => (array_of(self.of(module, &array.elem, direction)), false),
                Type::Slice(slice) => (array_of(self.of(module, &slice.elem, direction)), false),
                Type::Tuple(tuple) if tuple.elems.is_empty() => (json!({ "type": "null" }), false),
                Type::Tuple(tuple) => {
                    let items: Vec<Value> = tuple
                        .elems
                        .iter()
                        .map(|elem| self.of(module, elem, direction))
                        .collect();
                    let count = items.len();

                    (
                        json!({ "type": "array", "prefixItems": items, "minItems": count, "maxItems": count }),
                        false,
                    )
                }
                _ => (json!({}), false),
            };
        };

        let Some(last) = path.path.segments.last() else {
            return (json!({}), false);
        };
        let name = last.ident.to_string();
        let generics = generic_types(&last.arguments);

        let schema = match (name.as_str(), generics.as_slice()) {
            ("Option", [inner]) => return (nullable(self.of(module, inner, direction)), true),
            ("Box" | "Arc" | "Rc" | "Cow" | "Json" | "Valid", [.., inner]) => self.of(module, inner, direction),
            ("Vec" | "VecDeque" | "HashSet" | "BTreeSet" | "IndexSet", [inner]) => {
                let mut schema = array_of(self.of(module, inner, direction));

                if matches!(name.as_str(), "HashSet" | "BTreeSet" | "IndexSet") {
                    schema["uniqueItems"] = json!(true);
                }

                schema
            }
            ("HashMap" | "BTreeMap" | "IndexMap" | "Map", [_, value]) => {
                json!({ "type": "object", "additionalProperties": self.of(module, value, direction) })
            }
            ("Map", []) => json!({ "type": "object" }),
            ("String" | "str" | "char" | "Html" | "SecretString", _) => json!({ "type": "string" }),
            ("bool", _) => json!({ "type": "boolean" }),
            ("i8" | "i16" | "i32", _) => json!({ "type": "integer", "format": "int32" }),
            ("i64" | "i128" | "isize", _) => json!({ "type": "integer", "format": "int64" }),
            ("u8" | "u16" | "u32", _) => json!({ "type": "integer", "format": "int32", "minimum": 0 }),
            ("u64" | "u128" | "usize", _) => json!({ "type": "integer", "format": "int64", "minimum": 0 }),
            ("f32", _) => json!({ "type": "number", "format": "float" }),
            ("f64", _) => json!({ "type": "number", "format": "double" }),
            ("Decimal" | "BigDecimal", _) => json!({ "type": "string", "format": "decimal" }),
            ("Timestamp" | "DateTime" | "NaiveDateTime" | "Zoned" | "OffsetDateTime", _) => {
                json!({ "type": "string", "format": "date-time" })
            }
            ("Date" | "NaiveDate", _) => json!({ "type": "string", "format": "date" }),
            ("Time" | "NaiveTime", _) => json!({ "type": "string", "format": "time" }),
            ("Uuid", _) => json!({ "type": "string", "format": "uuid" }),
            ("Url", _) => json!({ "type": "string", "format": "uri" }),
            ("IpAddr", _) => json!({ "type": "string", "format": "ip" }),
            ("Value", _) => json!({}),
            ("UploadedFile", _) => json!({ "type": "string", "format": "binary" }),
            _ => match self.index.type_def(module, &path.path) {
                Some(def) => self.of_def(def, direction),
                None => json!({}),
            },
        };

        (schema, false)
    }

    /// The schema of one of the application's types: a reference to its component, or for an alias, what it aliases.
    fn of_def(&mut self, def: TypeDef<'_>, direction: Direction) -> Value {
        if let TypeDef::Alias(module, alias) = def {
            return self.of(module, &alias.ty, direction);
        }

        let name = def.name();

        if !self.components.contains_key(&name) && self.building.insert(name.clone()) {
            let schema = match def {
                TypeDef::Struct(module, item) => match &item.fields {
                    Fields::Named(_) => self.object(module, item, direction).into_schema(doc_text(&item.attrs)),
                    Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                        let inner = &fields.unnamed[0].ty;
                        with_description(self.of(module, inner, direction), doc_text(&item.attrs))
                    }
                    _ => with_description(json!({}), doc_text(&item.attrs)),
                },
                TypeDef::Enum(module, item) => self.enumeration(module, item, direction),
                TypeDef::Alias(..) => unreachable!(),
            };

            self.components.insert(name.clone(), schema);
            self.building.remove(&name);
        }

        json!({ "$ref": format!("#/components/schemas/{name}") })
    }

    /// A struct's named fields as properties: serde's renames applied, skipped and relation fields left out, and for a
    /// request, the field's validation rules.
    pub fn object(&mut self, module: &Module, item: &syn::ItemStruct, direction: Direction) -> Object {
        let serde = SerdeAttrs::of(&item.attrs);
        let mut properties = Vec::new();

        let Fields::Named(fields) = &item.fields else {
            return Object { properties };
        };

        for field in &fields.named {
            let Some(ident) = &field.ident else { continue };
            let field_serde = SerdeAttrs::of(&field.attrs);

            if field_serde.skip || is_relation(&field.ty) {
                continue;
            }

            if field_serde.flatten {
                if let Type::Path(path) = peel(&field.ty)
                    && let Some(TypeDef::Struct(module, inner)) = self.index.type_def(module, &path.path)
                {
                    properties.extend(self.object(module, inner, direction).properties);
                }
                continue;
            }

            let raw_name = ident.to_string();
            let raw_name = raw_name.strip_prefix("r#").unwrap_or(&raw_name);
            let name = field_serde.rename.clone().unwrap_or_else(|| {
                serde
                    .rename_all
                    .as_deref()
                    .map_or_else(|| raw_name.to_string(), |rule| rename(raw_name, rule))
            });

            let (mut schema, optional) = self.of_optional(module, &field.ty, direction);
            let is_file_list = is_list_of(&field.ty, "UploadedFile");
            let is_file = type_ident(peel_option(&field.ty)).is_some_and(|ident| ident == "UploadedFile");

            let mut required = !optional && !field_serde.default;

            if direction == Direction::Request {
                let rules = Rule::all(&field.attrs);

                if is_list(&field.ty) || rules.iter().any(|rule| rule.name == "required") {
                    required = !optional && rules.iter().any(|rule| rule.name == "required");
                }

                apply_rules(&mut schema, &rules);
            }

            properties.push(Property {
                name,
                schema,
                required,
                description: doc_text(&field.attrs),
                is_file_list,
                is_file,
            });
        }

        Object { properties }
    }

    fn enumeration(&mut self, module: &Module, item: &syn::ItemEnum, direction: Direction) -> Value {
        let serde = SerdeAttrs::of(&item.attrs);
        let description = doc_text(&item.attrs);

        let variant_name = |variant: &syn::Variant| {
            let own = SerdeAttrs::of(&variant.attrs);
            let raw = variant.ident.to_string();

            own.rename.unwrap_or_else(|| {
                serde
                    .rename_all
                    .as_deref()
                    .map_or(raw.clone(), |rule| rename(&raw, rule))
            })
        };

        let variants: Vec<&syn::Variant> = item
            .variants
            .iter()
            .filter(|variant| !SerdeAttrs::of(&variant.attrs).skip)
            .collect();

        if variants.iter().all(|variant| matches!(variant.fields, Fields::Unit)) {
            let names: Vec<String> = variants.iter().map(|variant| variant_name(variant)).collect();

            return with_description(json!({ "type": "string", "enum": names }), description);
        }

        let one_of: Vec<Value> = variants
            .iter()
            .map(|variant| {
                let name = variant_name(variant);

                let inner = match &variant.fields {
                    Fields::Unit => return json!({ "const": name }),
                    Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                        self.of(module, &fields.unnamed[0].ty, direction)
                    }
                    Fields::Unnamed(fields) => {
                        let items: Vec<Value> = fields
                            .unnamed
                            .iter()
                            .map(|field| self.of(module, &field.ty, direction))
                            .collect();
                        json!({ "type": "array", "prefixItems": items })
                    }
                    Fields::Named(_) => json!({ "type": "object" }),
                };

                if serde.untagged {
                    inner
                } else {
                    json!({ "type": "object", "properties": { name.clone(): inner }, "required": [name] })
                }
            })
            .collect();

        with_description(json!({ "oneOf": one_of }), description)
    }
}

impl Object {
    pub fn has_files(&self) -> bool {
        self.properties
            .iter()
            .any(|property| property.is_file || property.is_file_list)
    }

    /// The object as a form's schema. A list of files is a `name[]` field sent once per file, so it is described as
    /// one file (which documentation pages offer a file picker for), with how many files it takes.
    pub fn into_schema_for_form(self, description: Option<String>) -> Value {
        let properties = self
            .properties
            .into_iter()
            .map(|property| {
                if !property.is_file_list {
                    return property;
                }

                let mut file = property.schema["items"].clone();
                let count = match (
                    property.schema["minItems"].as_u64(),
                    property.schema["maxItems"].as_u64(),
                ) {
                    (Some(min), Some(max)) if min == max => format!("{min} files"),
                    (Some(min), Some(max)) => format!("{min} to {max} files"),
                    (Some(min), None) => format!("at least {min} files"),
                    (None, Some(max)) => format!("up to {max} files"),
                    (None, None) => "one or more files".to_string(),
                };
                let note = format!("Send this field once per file: {count}.");

                file["description"] = json!(match file["description"].as_str() {
                    Some(rules) => format!("{note} {rules}"),
                    None => note,
                });

                Property {
                    name: format!("{}[]", property.name),
                    schema: file,
                    ..property
                }
            })
            .collect();

        Object { properties }.into_schema(description)
    }

    pub fn into_schema(self, description: Option<String>) -> Value {
        let mut properties = Map::new();
        let mut required = Vec::new();

        for property in self.properties {
            if property.required {
                required.push(Value::String(property.name.clone()));
            }

            properties.insert(property.name, with_description(property.schema, property.description));
        }

        let mut schema = json!({ "type": "object", "properties": properties });

        if !required.is_empty() {
            schema["required"] = Value::Array(required);
        }

        with_description(schema, description)
    }
}

/// A validation rule from `#[validate(..)]`: its name and literal arguments.
#[derive(Debug)]
pub struct Rule {
    pub name: String,
    pub args: Vec<Value>,
}

impl Rule {
    pub fn all(attrs: &[syn::Attribute]) -> Vec<Rule> {
        attrs
            .iter()
            .filter(|attr| attr.path().is_ident("validate"))
            .filter_map(|attr| {
                attr.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
                    .ok()
            })
            .flatten()
            .filter_map(|meta| match meta {
                Meta::Path(path) => Some(Rule {
                    name: path.get_ident()?.to_string(),
                    args: Vec::new(),
                }),
                Meta::List(list) => Some(Rule {
                    name: list.path.get_ident()?.to_string(),
                    args: list
                        .parse_args_with(Punctuated::<Expr, Token![,]>::parse_terminated)
                        .map(|args| args.iter().map(literal).collect())
                        .unwrap_or_default(),
                }),
                Meta::NameValue(_) => None,
            })
            .collect()
    }
}

fn literal(expr: &Expr) -> Value {
    match expr {
        Expr::Lit(lit) => match &lit.lit {
            Lit::Str(text) => json!(text.value()),
            Lit::Int(int) => int.base10_parse::<i64>().map_or(Value::Null, |int| json!(int)),
            Lit::Float(float) => float.base10_parse::<f64>().map_or(Value::Null, |float| json!(float)),
            Lit::Bool(boolean) => json!(boolean.value),
            _ => Value::Null,
        },
        Expr::Unary(syn::ExprUnary {
            op: syn::UnOp::Neg(_),
            expr,
            ..
        }) => match literal(expr) {
            Value::Number(number) => number
                .as_i64()
                .map(|int| json!(-int))
                .or_else(|| number.as_f64().map(|float| json!(-float)))
                .unwrap_or(Value::Null),
            _ => Value::Null,
        },
        Expr::Path(path) => path
            .path
            .get_ident()
            .map_or(Value::Null, |ident| json!(ident.to_string())),
        _ => Value::Null,
    }
}

/// Adds what a field's rules say to its schema. For a list, the rules about each value (a file's type and size, a
/// string's length) describe its items.
fn apply_rules(schema: &mut Value, rules: &[Rule]) {
    let mut notes = Vec::new();

    for rule in rules {
        let first = rule.args.first();
        let target = item_schema(schema, &rule.name);

        match (rule.name.as_str(), first) {
            ("min_length", Some(n)) => target["minLength"] = n.clone(),
            ("max_length", Some(n)) => target["maxLength"] = n.clone(),
            ("one_of", _) => target["enum"] = Value::Array(rule.args.clone()),
            ("email", _) => target["format"] = json!("email"),
            ("url", _) => target["format"] = json!("uri"),
            ("uuid", _) => target["format"] = json!("uuid"),
            ("ulid", _) => target["format"] = json!("ulid"),
            ("ip", _) => target["format"] = json!("ip"),
            ("ipv4", _) => target["format"] = json!("ipv4"),
            ("ipv6", _) => target["format"] = json!("ipv6"),
            ("date", _) => target["format"] = json!("date"),
            ("datetime", _) => target["format"] = json!("date-time"),
            ("timezone", _) => target["format"] = json!("timezone"),
            ("hex_color", _) => target["pattern"] = json!("^#[0-9a-fA-F]{6}$"),
            ("regex", Some(pattern)) => target["pattern"] = pattern.clone(),
            ("digits", Some(n)) => target["pattern"] = json!(format!("^[0-9]{{{n}}}$")),
            ("alpha", _) => target["pattern"] = json!("^[\\p{L}\\p{M}]+$"),
            ("alpha_num", _) => target["pattern"] = json!("^[\\p{L}\\p{M}\\p{N}]+$"),
            ("alpha_dash", _) => target["pattern"] = json!("^[\\p{L}\\p{M}\\p{N}_-]+$"),
            ("min_value", Some(n)) => target["minimum"] = n.clone(),
            ("max_value", Some(n)) => target["maximum"] = n.clone(),
            ("between", Some(min)) => {
                target["minimum"] = min.clone();
                if let Some(max) = rule.args.get(1) {
                    target["maximum"] = max.clone();
                }
            }
            ("multiple_of", Some(n)) => target["multipleOf"] = n.clone(),
            ("min_items", Some(n)) => schema["minItems"] = n.clone(),
            ("max_items", Some(n)) => schema["maxItems"] = n.clone(),
            ("distinct", _) => schema["uniqueItems"] = json!(true),
            ("image", _) => {
                target["contentMediaType"] = json!("image/*");
                notes.push("An image (JPEG, PNG, GIF, BMP or WebP).".to_string());
            }
            ("mimes" | "extensions", _) => {
                let types: Vec<String> = rule
                    .args
                    .iter()
                    .filter_map(|arg| arg.as_str().map(str::to_string))
                    .collect();

                if let [single] = types.as_slice() {
                    target["contentMediaType"] = json!(media_type(single));
                }

                notes.push(format!("Type: {}.", types.join(", ")));
            }
            ("max_kilobytes", Some(n)) => notes.push(format!("At most {} KB.", n)),
            ("min_kilobytes", Some(n)) => notes.push(format!("At least {} KB.", n)),
            _ => {}
        }
    }

    if !notes.is_empty() {
        let target = if schema["type"] == "array" {
            &mut schema["items"]
        } else {
            &mut *schema
        };
        let existing = target["description"].as_str().map(str::to_string);

        target["description"] = json!(
            existing
                .into_iter()
                .chain([notes.join(" ")])
                .collect::<Vec<_>>()
                .join(" ")
        );
    }
}

/// The schema a rule describes: a list's items for a rule about each value, else the schema itself.
fn item_schema<'v>(schema: &'v mut Value, rule: &str) -> &'v mut Value {
    let about_the_list = matches!(rule, "min_items" | "max_items" | "distinct" | "required");

    if !about_the_list && schema["type"] == "array" && schema.get("items").is_some() {
        &mut schema["items"]
    } else {
        schema
    }
}

fn media_type(extension: &str) -> String {
    if extension.contains('/') {
        return extension.to_string();
    }

    match extension {
        "pdf" => "application/pdf",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "csv" => "text/csv",
        "txt" => "text/plain",
        "json" => "application/json",
        "zip" => "application/zip",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        _ => "application/octet-stream",
    }
    .to_string()
}

#[derive(Default)]
struct SerdeAttrs {
    rename: Option<String>,
    rename_all: Option<String>,
    skip: bool,
    flatten: bool,
    default: bool,
    untagged: bool,
}

impl SerdeAttrs {
    fn of(attrs: &[syn::Attribute]) -> Self {
        let mut serde = SerdeAttrs::default();

        for attr in attrs.iter().filter(|attr| attr.path().is_ident("serde")) {
            let _ = attr.parse_nested_meta(|meta| {
                let key = meta.path.get_ident().map(ToString::to_string).unwrap_or_default();

                match key.as_str() {
                    "rename" | "rename_all" => {
                        // `rename = "x"` or `rename(serialize = "x")`...
                        if let Ok(value) = meta.value() {
                            let text: syn::LitStr = value.parse()?;
                            if key == "rename" {
                                serde.rename = Some(text.value());
                            } else {
                                serde.rename_all = Some(text.value());
                            }
                        } else {
                            meta.parse_nested_meta(|inner| {
                                let text: syn::LitStr = inner.value()?.parse()?;
                                if inner.path.is_ident("serialize") {
                                    if key == "rename" {
                                        serde.rename = Some(text.value());
                                    } else {
                                        serde.rename_all = Some(text.value());
                                    }
                                }
                                Ok(())
                            })?;
                        }
                    }
                    "skip" | "skip_serializing" => serde.skip = true,
                    "flatten" => serde.flatten = true,
                    "untagged" => serde.untagged = true,
                    "default" | "skip_serializing_if" => {
                        serde.default = true;
                        if let Ok(value) = meta.value() {
                            let _: Expr = value.parse()?;
                        }
                    }
                    _ => {
                        if let Ok(value) = meta.value() {
                            let _: Expr = value.parse()?;
                        }
                    }
                }

                Ok(())
            });
        }

        serde
    }
}

/// A name in the case serde's `rename_all` names, from a snake_case field or PascalCase variant.
pub fn rename(name: &str, rule: &str) -> String {
    let words = words(name);

    match rule {
        "lowercase" => words.concat(),
        "UPPERCASE" => words.concat().to_uppercase(),
        "PascalCase" => words.iter().map(|word| capitalize(word)).collect(),
        "camelCase" => words
            .iter()
            .enumerate()
            .map(|(i, word)| if i == 0 { word.clone() } else { capitalize(word) })
            .collect(),
        "snake_case" => words.join("_"),
        "SCREAMING_SNAKE_CASE" => words.join("_").to_uppercase(),
        "kebab-case" => words.join("-"),
        "SCREAMING-KEBAB-CASE" => words.join("-").to_uppercase(),
        _ => name.to_string(),
    }
}

fn words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();

    for c in name.chars() {
        if c == '_' || c == '-' {
            if !current.is_empty() {
                words.push(std::mem::take(&mut current));
            }
        } else if c.is_uppercase() && !current.is_empty() {
            words.push(std::mem::take(&mut current));
            current.extend(c.to_lowercase());
        } else {
            current.extend(c.to_lowercase());
        }
    }

    if !current.is_empty() {
        words.push(current);
    }

    words
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();

    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

pub fn with_description(mut schema: Value, description: Option<String>) -> Value {
    if let Some(description) = description {
        let description = match schema.get("description").and_then(Value::as_str) {
            Some(existing) if !existing.is_empty() => format!("{description} {existing}"),
            _ => description,
        };

        if schema.get("$ref").is_some() {
            // Siblings of `$ref` are allowed in OpenAPI 3.1, but some viewers only show them under `allOf`...
            return json!({ "allOf": [schema], "description": description });
        }

        schema["description"] = json!(description);
    }

    schema
}

fn array_of(items: Value) -> Value {
    json!({ "type": "array", "items": items })
}

fn nullable(schema: Value) -> Value {
    match schema.get("type") {
        Some(Value::String(kind)) => {
            let mut schema = schema.clone();
            schema["type"] = json!([kind, "null"]);
            schema
        }
        _ if schema.as_object().is_some_and(Map::is_empty) => schema,
        _ => json!({ "anyOf": [schema, { "type": "null" }] }),
    }
}

/// The type without references, parentheses and groups.
pub fn peel(ty: &Type) -> &Type {
    match ty {
        Type::Reference(reference) => peel(&reference.elem),
        Type::Paren(paren) => peel(&paren.elem),
        Type::Group(group) => peel(&group.elem),
        _ => ty,
    }
}

fn peel_option(ty: &Type) -> &Type {
    let ty = peel(ty);

    if let Type::Path(path) = ty
        && let Some(last) = path.path.segments.last()
        && last.ident == "Option"
        && let [inner] = generic_types(&last.arguments).as_slice()
    {
        return peel(inner);
    }

    ty
}

/// The type arguments of a path segment, such as `T` in `Vec<T>`.
pub fn generic_types(arguments: &PathArguments) -> Vec<&Type> {
    match arguments {
        PathArguments::AngleBracketed(arguments) => arguments
            .args
            .iter()
            .filter_map(|argument| match argument {
                GenericArgument::Type(ty) => Some(ty),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

fn is_list(ty: &Type) -> bool {
    type_ident(peel_option(ty))
        .is_some_and(|ident| matches!(ident.as_str(), "Vec" | "VecDeque" | "HashSet" | "BTreeSet"))
}

fn is_list_of(ty: &Type, item: &str) -> bool {
    if let Type::Path(path) = peel_option(ty)
        && let Some(last) = path.path.segments.last()
        && last.ident == "Vec"
        && let [inner] = generic_types(&last.arguments).as_slice()
    {
        return type_ident(inner).is_some_and(|ident| ident == item);
    }

    false
}

/// A model's relation, which a response only has when it was loaded, so it is not documented as a field.
fn is_relation(ty: &Type) -> bool {
    type_ident(ty).is_some_and(|ident| {
        matches!(
            ident.as_str(),
            "BelongsTo"
                | "HasMany"
                | "HasOne"
                | "BelongsToMany"
                | "MorphTo"
                | "MorphMany"
                | "MorphOne"
                | "HasManyThrough"
        )
    })
}
