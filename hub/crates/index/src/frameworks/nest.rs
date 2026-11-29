//! NestJS: `@Controller("x")` classes whose methods carry `@Get`, `@Post`... Port of engine/graph/entry-nest.ts.

use super::{Framework, Repo};
use crate::resolve::ParsedFiles;
use crate::route_path::{first_caps, fre, group, join, normalize, Arg};
use ctxhub_core::format::{GRoute, Symbol};
use fancy_regex::Regex;
use std::sync::LazyLock;

const VERBS: [&str; 5] = ["Get", "Post", "Put", "Patch", "Delete"];
/// A line holding nothing but one decorator: `@Get(":id")`.
static DECORATOR_ONLY: LazyLock<Regex> = LazyLock::new(|| fre(r"^\s*@[\w.]+\s*(\(.*\))?\s*$"));
static CONTROLLER_USE: LazyLock<Regex> = LazyLock::new(|| fre(r"@Controller\b"));
static CLASS_WORD: LazyLock<Regex> = LazyLock::new(|| fre(r"\bclass\b"));
static LEADING_LITERAL: LazyLock<Regex> = LazyLock::new(|| fre(r#"^(["'`])((?:(?!\1).)*)\1"#));
static PATH_LITERAL: LazyLock<Regex> =
    LazyLock::new(|| fre(r#"\bpath\s*:\s*(["'`])((?:(?!\1).)*)\1"#));

/// Path argument of `@name(...)` in `text`.
fn decorator_path(text: &str, name: &str) -> Arg {
    let Some(hit) = first_caps(&fre(&format!(r"@{name}\b\s*(?:\(([^)]*)\))?")), text) else {
        return Arg::Absent;
    };
    let args = group(&hit, 1).unwrap_or("").trim();
    if args.is_empty() {
        return Arg::Lit(String::new());
    }
    let lit = first_caps(&LEADING_LITERAL, args).or_else(|| first_caps(&PATH_LITERAL, args));
    match lit.as_ref().and_then(|l| group(l, 2)) {
        Some(s) if !s.contains("${") => Arg::Lit(s.to_string()),
        _ => Arg::Dynamic,
    }
}

/// The class's lines from its first decorator to the `class` keyword.
fn class_header(text: &[&str], cls: &Symbol) -> String {
    let mut out = Vec::new();
    for line in text.iter().skip(cls.loc.line as usize - 1) {
        out.push(*line);
        if CLASS_WORD.is_match(line).unwrap_or(false) {
            break;
        }
    }
    out.join("\n")
}

/// The decorator lines directly above a method, plus the method's own line (`@Get() list() {`).
fn method_decorators(text: &[&str], m: &Symbol) -> String {
    let at = m.loc.line as usize - 1;
    let mut out = vec![text.get(at).copied().unwrap_or("")];
    let mut i = at;
    while i > 0 && DECORATOR_ONLY.is_match(text[i - 1]).unwrap_or(false) {
        out.insert(0, text[i - 1]);
        i -= 1;
    }
    out.join("\n")
}

pub struct Nest;

impl Framework for Nest {
    fn id(&self) -> &'static str {
        "nest"
    }

    fn detect(&self, files: &ParsedFiles) -> bool {
        files
            .sources
            .iter()
            .any(|(f, text)| is_ts_ext(f) && CONTROLLER_USE.is_match(text).unwrap_or(false))
    }

    fn routes(&self, files: &ParsedFiles) -> Vec<GRoute> {
        let repo = Repo::new(files);
        let mut routes = Vec::new();
        for file in repo.ts_paths().filter(|f| is_ts_ext(f)) {
            let text: Vec<&str> = repo.read(file).split('\n').collect();
            let symbols = repo.symbols_in(file);
            for cls in symbols
                .iter()
                .filter(|s| s.kind == "class" && s.attributes.iter().any(|a| a == "Controller"))
            {
                let Arg::Lit(prefix) = decorator_path(&class_header(&text, cls), "Controller")
                else {
                    continue;
                };
                for m in symbols.iter().filter(|s| {
                    s.kind == "method" && s.container.as_deref() == Some(cls.name.as_str())
                }) {
                    let above = method_decorators(&text, m);
                    for verb in VERBS
                        .iter()
                        .filter(|v| m.attributes.iter().any(|a| a == *v))
                    {
                        let Arg::Lit(path) = decorator_path(&above, verb) else {
                            continue;
                        };
                        routes.push(GRoute {
                            verb: verb.to_uppercase(),
                            path: normalize(&join(&[&prefix, &path])),
                            handler: m.id.clone(),
                            framework: "nest".into(),
                        });
                    }
                }
            }
        }
        routes
    }
}

/// `.ts` or `.tsx` (Nest controllers are TypeScript).
fn is_ts_ext(path: &str) -> bool {
    path.ends_with(".ts") || path.ends_with(".tsx")
}
