//! The application's source, parsed once per document: every module under `src/`, what it defines and what it
//! imports, so a handler path from the route table leads to its function, and a type name to its definition.

use std::collections::HashMap;
use std::path::Path;

use syn::{Attribute, Item, ItemEnum, ItemFn, ItemImpl, ItemStruct, ItemType, UseTree};

pub struct Module {
    /// The module's path in the crate, without the crate name: `["http", "handlers", "posts"]`.
    pub path: Vec<String>,
    pub file: syn::File,
    /// What each name brought in with `use` stands for: an absolute path that starts with `crate` for the
    /// application's own items.
    uses: HashMap<String, Vec<String>>,
}

/// A struct, enum or type alias, and the module it is defined in.
#[derive(Clone, Copy)]
pub enum TypeDef<'a> {
    Struct(&'a Module, &'a ItemStruct),
    Enum(&'a Module, &'a ItemEnum),
    Alias(&'a Module, &'a ItemType),
}

impl<'a> TypeDef<'a> {
    pub fn name(&self) -> String {
        match self {
            TypeDef::Struct(_, item) => item.ident.to_string(),
            TypeDef::Enum(_, item) => item.ident.to_string(),
            TypeDef::Alias(_, item) => item.ident.to_string(),
        }
    }

    pub fn attrs(&self) -> &'a [Attribute] {
        match self {
            TypeDef::Struct(_, item) => &item.attrs,
            TypeDef::Enum(_, item) => &item.attrs,
            TypeDef::Alias(_, item) => &item.attrs,
        }
    }
}

pub struct SourceIndex {
    crate_name: String,
    modules: HashMap<Vec<String>, Module>,
}

impl SourceIndex {
    /// Parses every `.rs` file under `src`. A file that does not parse is left out, so the rest is still documented.
    pub fn load(src: &Path, crate_name: &str) -> std::io::Result<Self> {
        let mut index = SourceIndex {
            crate_name: crate_name.to_string(),
            modules: HashMap::new(),
        };

        index.load_dir(src, src)?;

        Ok(index)
    }

    fn load_dir(&mut self, root: &Path, dir: &Path) -> std::io::Result<()> {
        let mut entries: Vec<_> = std::fs::read_dir(dir)?.filter_map(Result::ok).collect();
        entries.sort_by_key(|entry| entry.path());

        for entry in entries {
            let path = entry.path();

            if path.is_dir() {
                self.load_dir(root, &path)?;
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let Some(module_path) = module_path(root, &path) else {
                    continue;
                };
                let Ok(source) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(file) = syn::parse_file(&source) else { continue };

                self.add(module_path, file);
            }
        }

        Ok(())
    }

    fn add(&mut self, path: Vec<String>, file: syn::File) {
        let mut uses = HashMap::new();

        for item in &file.items {
            if let Item::Use(item) = item {
                flatten_use(&path, &self.crate_name, Vec::new(), &item.tree, &mut uses);
            }
        }

        self.modules.insert(path.clone(), Module { path, file, uses });
    }

    /// The handler a route table entry names, such as `app::http::handlers::posts::store`.
    pub fn handler(&self, handler: &str) -> Option<(&Module, &ItemFn)> {
        let mut segments: Vec<String> = handler.split("::").map(str::to_string).collect();

        if segments.first() != Some(&self.crate_name) {
            return None;
        }

        segments.remove(0);
        let name = segments.pop()?;

        self.function_in(&segments, &name)
    }

    fn function_in(&self, module: &[String], name: &str) -> Option<(&Module, &ItemFn)> {
        let module = self.modules.get(module)?;

        module.file.items.iter().find_map(|item| match item {
            Item::Fn(function) if function.sig.ident == name => Some((module, function)),
            _ => None,
        })
    }

    /// The function a call such as `parse_resumes(..)` or `actions::parse_resumes(..)` in `module` calls.
    pub fn function(&self, module: &Module, path: &syn::Path) -> Option<(&Module, &ItemFn)> {
        let segments: Vec<String> = path.segments.iter().map(|segment| segment.ident.to_string()).collect();
        let (module_path, name) = self.absolute(module, &segments)?;

        self.function_in(&module_path, &name).or_else(|| {
            self.reexported(&module_path, &name, 0, |index, module, name| {
                index.function_in(module, name)
            })
        })
    }

    /// The struct, enum or alias a type path names, as seen from `module`.
    pub fn type_def(&self, module: &Module, path: &syn::Path) -> Option<TypeDef<'_>> {
        let segments: Vec<String> = path.segments.iter().map(|segment| segment.ident.to_string()).collect();
        let name = segments.last()?.clone();

        if let Some((module_path, name)) = self.absolute(module, &segments)
            && let Some(found) = self.type_in(&module_path, &name, 0)
        {
            return Some(found);
        }

        // A name from a crate outside the application (`serde_json::Value`) is not found by name elsewhere...
        if segments.len() == 1 && !module.uses.contains_key(&name) {
            return self.unique_type(&name);
        }

        None
    }

    fn type_in(&self, module: &[String], name: &str, depth: u8) -> Option<TypeDef<'_>> {
        let found = self.modules.get(module).and_then(|module| {
            module.file.items.iter().find_map(|item| match item {
                Item::Struct(item) if item.ident == name => Some(TypeDef::Struct(module, item)),
                Item::Enum(item) if item.ident == name => Some(TypeDef::Enum(module, item)),
                Item::Type(item) if item.ident == name => Some(TypeDef::Alias(module, item)),
                _ => None,
            })
        });

        found.or_else(|| {
            self.reexported(module, name, depth, |index, module, name| {
                index.type_in(module, name, depth + 1)
            })
        })
    }

    /// Follows a `pub use` in `module` that brings `name` in from another of the application's modules.
    fn reexported<'s, T>(
        &'s self,
        module: &[String],
        name: &str,
        depth: u8,
        find: impl Fn(&'s Self, &[String], &str) -> Option<T>,
    ) -> Option<T> {
        if depth > 8 {
            return None;
        }

        let target = self.absolutize(module, self.modules.get(module)?.uses.get(name)?)?;
        let (target_module, target_name) = local(&target)?;

        find(self, &target_module, &target_name)
    }

    /// The only struct or enum of this name in the application, when there is exactly one.
    fn unique_type(&self, name: &str) -> Option<TypeDef<'_>> {
        let mut found = self.modules.values().flat_map(|module| {
            module.file.items.iter().filter_map(move |item| match item {
                Item::Struct(item) if item.ident == name => Some(TypeDef::Struct(module, item)),
                Item::Enum(item) if item.ident == name => Some(TypeDef::Enum(module, item)),
                Item::Type(item) if item.ident == name => Some(TypeDef::Alias(module, item)),
                _ => None,
            })
        });

        let first = found.next()?;

        found.next().is_none().then_some(first)
    }

    /// Resolves a path written in `module` to the application module that defines its last segment, and that name.
    /// None for a path into another crate.
    fn absolute(&self, module: &Module, segments: &[String]) -> Option<(Vec<String>, String)> {
        let (name, prefix) = segments.split_last()?;

        if prefix.is_empty() {
            return match module.uses.get(name) {
                Some(target) => local(&self.absolutize(&module.path, target)?),
                None => Some((module.path.clone(), name.clone())),
            };
        }

        let mut resolved = match prefix[0].as_str() {
            "crate" => vec!["crate".to_string()],
            first if *first == self.crate_name => vec!["crate".to_string()],
            "self" => absolute_module(&module.path),
            "super" => absolute_module(&module.path[..module.path.len().saturating_sub(1)]),
            first => match module.uses.get(first) {
                Some(target) => self.absolutize(&module.path, target)?,
                None if self
                    .modules
                    .contains_key(&[module.path.clone(), vec![first.to_string()]].concat()) =>
                {
                    let mut path = absolute_module(&module.path);
                    path.push(first.to_string());
                    path
                }
                None => return None,
            },
        };

        resolved.extend(prefix[1..].iter().cloned());
        resolved.push(name.clone());

        local(&resolved)
    }

    /// A `use` path made absolute: one that starts with a child module of `module` (`use posts::Post;` beside
    /// `mod posts;`) is relative to it. None for a path into another crate.
    fn absolutize(&self, module: &[String], target: &[String]) -> Option<Vec<String>> {
        let first = target.first()?;

        if first == "crate" {
            return Some(target.to_vec());
        }

        let mut child = module.to_vec();
        child.push(first.clone());

        self.modules.contains_key(&child).then(|| {
            let mut path = absolute_module(module);
            path.extend(target.iter().cloned());
            path
        })
    }

    /// Every `impl Trait for Type` in the application whose trait and type end in these names.
    pub fn trait_impl(&self, trait_name: &str, type_name: &str) -> Option<(&Module, &ItemImpl)> {
        self.modules.values().find_map(|module| {
            module.file.items.iter().find_map(|item| match item {
                Item::Impl(item)
                    if item
                        .trait_
                        .as_ref()
                        .is_some_and(|(_, path, _)| last_ident(path) == trait_name)
                        && type_ident(&item.self_ty).is_some_and(|ident| ident == type_name) =>
                {
                    Some((module, item))
                }
                _ => None,
            })
        })
    }
}

fn local(path: &[String]) -> Option<(Vec<String>, String)> {
    let (first, rest) = path.split_first()?;

    if first != "crate" {
        return None;
    }

    let (name, module) = rest.split_last()?;

    Some((module.to_vec(), name.clone()))
}

fn absolute_module(path: &[String]) -> Vec<String> {
    let mut absolute = vec!["crate".to_string()];
    absolute.extend(path.iter().cloned());
    absolute
}

fn flatten_use(
    module: &[String],
    crate_name: &str,
    mut prefix: Vec<String>,
    tree: &UseTree,
    uses: &mut HashMap<String, Vec<String>>,
) {
    match tree {
        UseTree::Path(path) => {
            let segment = path.ident.to_string();

            match (prefix.is_empty(), segment.as_str()) {
                (true, "crate") => prefix.push("crate".into()),
                (true, first) if first == crate_name => prefix.push("crate".into()),
                (true, "self") => prefix = absolute_module(module),
                (true, "super") => prefix = absolute_module(&module[..module.len().saturating_sub(1)]),
                (false, "super") => {
                    prefix.pop();
                }
                _ => prefix.push(segment),
            }

            flatten_use(module, crate_name, prefix, &path.tree, uses);
        }
        UseTree::Name(name) => {
            let name = name.ident.to_string();

            if name == "self" {
                if let Some(last) = prefix.last().cloned() {
                    uses.insert(last, prefix);
                }
            } else {
                prefix.push(name.clone());
                uses.insert(name, prefix);
            }
        }
        UseTree::Rename(rename) => {
            prefix.push(rename.ident.to_string());
            uses.insert(rename.rename.to_string(), prefix);
        }
        UseTree::Group(group) => {
            for tree in &group.items {
                flatten_use(module, crate_name, prefix.clone(), tree, uses);
            }
        }
        UseTree::Glob(_) => {}
    }
}

fn module_path(root: &Path, file: &Path) -> Option<Vec<String>> {
    let relative = file.strip_prefix(root).ok()?;
    let mut segments: Vec<String> = relative
        .iter()
        .map(|segment| segment.to_string_lossy().into_owned())
        .collect();

    let file_name = segments.pop()?;
    let stem = file_name.strip_suffix(".rs")?;

    match (segments.is_empty(), stem) {
        (true, "lib") => {}
        (true, "main") => return None,
        (_, "mod") => {}
        _ => segments.push(stem.to_string()),
    }

    // `src/bin/*` holds other binaries, not modules of the library...
    if segments.first().is_some_and(|first| first == "bin") {
        return None;
    }

    Some(segments)
}

pub fn last_ident(path: &syn::Path) -> String {
    path.segments
        .last()
        .map(|segment| segment.ident.to_string())
        .unwrap_or_default()
}

pub fn type_ident(ty: &syn::Type) -> Option<String> {
    match ty {
        syn::Type::Path(path) => Some(last_ident(&path.path)),
        syn::Type::Reference(reference) => type_ident(&reference.elem),
        syn::Type::Paren(paren) => type_ident(&paren.elem),
        syn::Type::Group(group) => type_ident(&group.elem),
        _ => None,
    }
}

/// The lines of an item's `///` comments, trimmed.
pub fn doc_lines(attrs: &[Attribute]) -> Vec<String> {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("doc"))
        .filter_map(|attr| match &attr.meta {
            syn::Meta::NameValue(syn::MetaNameValue {
                value:
                    syn::Expr::Lit(syn::ExprLit {
                        lit: syn::Lit::Str(text),
                        ..
                    }),
                ..
            }) => Some(text.value().trim().to_string()),
            _ => None,
        })
        .collect()
}

/// An item's doc comment as one text, its paragraphs kept apart, or none when it has none.
pub fn doc_text(attrs: &[Attribute]) -> Option<String> {
    let mut paragraphs: Vec<String> = Vec::new();
    let mut current = String::new();

    for line in doc_lines(attrs) {
        if line.is_empty() {
            if !current.is_empty() {
                paragraphs.push(std::mem::take(&mut current));
            }
        } else {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(&line);
        }
    }

    if !current.is_empty() {
        paragraphs.push(current);
    }

    (!paragraphs.is_empty()).then(|| paragraphs.join("\n\n"))
}
