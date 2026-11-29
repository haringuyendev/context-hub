//! `injects` edges. A DI registration `AddScoped<I, T>` links the interface to the class that serves it
//! (`di-registration`); a constructor parameter links the class that takes it to the parameter's type
//! (`ctor-param`). Types the repo does not define, or that two namespaces both define, give no edge.
//! Port of engine/graph/di.ts.

use super::{is_cs_path, Framework, Repo};
use crate::conventions::{param_types, split_top_level};
use crate::resolve::{qualified_matches, visible_type, ParsedFiles};
use crate::route_path::resolve_spec;
use ctxhub_core::format::{GEdge, GRoute, GSymbol};
use regex::Regex;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

static REGISTRATION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:AddScoped|AddTransient|AddSingleton)\s*<\s*([\w.]+(?:<[^<>]*>)?)\s*,\s*([\w.]+(?:<[^<>]*>)?)\s*>\s*\(").unwrap()
});
static USING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*(?:global\s+)?using\s+(?:static\s+)?([\w.]+)\s*;").unwrap()
});
static TYPE_ARGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<.*$").unwrap());
static TYPE_SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[?\[\]\s]+$").unwrap());
static CTOR_DECORATOR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"@\w+\([^)]*\)\s*").unwrap());
static PARAM_DEFAULT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)\s*=[^=>].*$").unwrap());
static PARAM_TYPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?s)^[^:]*:\s*([A-Za-z_$][\w$.]*)\s*(?:<.*>)?(?:\[\])?$").unwrap()
});

fn last_segment(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

/// `IRepo<T>?` -> `IRepo`; `A.B[]` -> `A.B`.
fn bare_type(text: &str) -> String {
    let no_args = TYPE_ARGS.replace(text, "");
    TYPE_SUFFIX.replace(&no_args, "").trim().to_string()
}

/// Finds the one class or interface a type name written in some file refers to; None when none or several qualify.
pub(crate) struct TypeFinder<'a> {
    repo: &'a Repo<'a>,
    by_name: HashMap<&'a str, Vec<&'a GSymbol>>,
    module_of_file: HashMap<&'a str, &'a str>,
    visible: RefCell<HashMap<String, Vec<String>>>,
}

impl<'a> TypeFinder<'a> {
    pub fn new(repo: &'a Repo<'a>) -> Self {
        let mut by_name: HashMap<&str, Vec<&GSymbol>> = HashMap::new();
        let mut module_of_file = HashMap::new();
        for s in &repo.symbols {
            module_of_file.insert(s.file.as_str(), s.module.as_str());
            if s.kind == "class" || s.kind == "interface" {
                by_name.entry(s.name.as_str()).or_default().push(s);
            }
        }
        TypeFinder {
            repo,
            by_name,
            module_of_file,
            visible: RefCell::new(HashMap::new()),
        }
    }

    fn visible_modules(&self, file: &str) -> Vec<String> {
        self.visible
            .borrow_mut()
            .entry(file.to_string())
            .or_insert_with(|| {
                let mut seen = vec![self
                    .module_of_file
                    .get(file)
                    .copied()
                    .unwrap_or("")
                    .to_string()];
                if is_cs_path(file) {
                    seen.extend(
                        USING
                            .captures_iter(self.repo.read(file))
                            .map(|m| m[1].to_string()),
                    );
                }
                seen
            })
            .clone()
    }

    fn imported_files(&self, file: &str, name: &str) -> Vec<String> {
        let files = &self.repo.paths;
        self.repo
            .imports_in(file)
            .iter()
            .filter(|imp| {
                imp.names.iter().any(|n| n == name) || imp.default.as_deref() == Some(name)
            })
            .filter_map(|imp| resolve_spec(file, &imp.spec, files))
            .collect()
    }

    pub fn find(&self, type_name: &str, from_file: &str) -> Option<&'a GSymbol> {
        let name = bare_type(type_name);
        let candidates = self
            .by_name
            .get(last_segment(&name))
            .cloned()
            .unwrap_or_default();
        let types = qualified_matches(candidates, &name);
        if types.len() <= 1 {
            return types.first().copied();
        }
        visible_type(
            &types,
            &self.visible_modules(from_file),
            &self.imported_files(from_file, last_segment(&name)),
            Some(from_file),
        )
    }
}

/// Parameter type names of a TS constructor signature: `constructor(private readonly a: A, @Inject(T) b?: B<C>)`.
fn ts_param_types(signature: &str) -> Vec<String> {
    let (Some(open), Some(close)) = (signature.find('('), signature.rfind(')')) else {
        return Vec::new();
    };
    if close < open {
        return Vec::new();
    }
    split_top_level(&signature[open + 1..close])
        .iter()
        .filter_map(|param| {
            let no_decorator = CTOR_DECORATOR.replace_all(param, "");
            let plain = PARAM_DEFAULT.replace(&no_decorator, "");
            PARAM_TYPE
                .captures(plain.trim())
                .map(|hit| hit[1].to_string())
        })
        .collect()
}

pub(crate) fn di_edges(repo: &Repo) -> Vec<GEdge> {
    let find = TypeFinder::new(repo);
    let mut edges = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |src: &str, dst: &str, reason: &str| {
        if src != dst && seen.insert((src.to_string(), dst.to_string(), reason.to_string())) {
            edges.push(GEdge {
                src: src.into(),
                dst: dst.into(),
                kind: "injects".into(),
                confidence: "high".into(),
                reason: reason.into(),
            });
        }
    };

    for file in repo.cs_paths() {
        for m in REGISTRATION.captures_iter(repo.read(file)) {
            if let (Some(iface), Some(imp)) = (find.find(&m[1], file), find.find(&m[2], file)) {
                add(&iface.id, &imp.id, "di-registration");
            }
        }
    }

    let class_ids: HashSet<&str> = repo
        .symbols
        .iter()
        .filter(|s| s.kind == "class")
        .map(|s| s.id.as_str())
        .collect();
    for file in &repo.paths {
        let is_cs = is_cs_path(file);
        for ctor in repo.symbols_in(file).iter().filter(|s| s.kind == "ctor") {
            let Some(container) = &ctor.container else {
                continue;
            };
            let owner = format!("{file}#{container}");
            if !class_ids.contains(owner.as_str()) {
                continue;
            }
            let types = if is_cs {
                param_types(&ctor.signature)
            } else {
                ts_param_types(&ctor.signature)
            };
            for ty in types {
                if let Some(target) = find.find(&ty, file) {
                    add(&owner, &target.id, "ctor-param");
                }
            }
        }
    }
    edges
}

/// The dependency-injection pass as a framework: no routes, only `injects` edges.
pub struct Di;

impl Framework for Di {
    fn id(&self) -> &'static str {
        "di"
    }

    fn detect(&self, _files: &ParsedFiles) -> bool {
        true
    }

    fn routes(&self, _files: &ParsedFiles) -> Vec<GRoute> {
        Vec::new()
    }

    fn edges(&self, files: &ParsedFiles) -> Vec<GEdge> {
        di_edges(&Repo::new(files))
    }
}
