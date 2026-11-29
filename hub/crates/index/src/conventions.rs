//! his-server conventions: endpoints, handlers, services, entities, migrations, reports, tests.
//! Port of engine/extract/*.ts.
use crate::csharp::RawCall;
use crate::features::{extract_feature_codes, feature_of_path, module_of};
use ctxhub_core::config::CtxhubConfig;
use ctxhub_core::format::{
    Endpoint, Entity, Handler, Loc, Migration, Prop, Report, Service, Symbol, TestFile,
};
use regex::Regex;
use std::collections::HashSet;
use std::sync::LazyLock;

fn re(p: &str) -> Regex {
    Regex::new(p).unwrap()
}

static IN_CONTROLLERS: LazyLock<Regex> = LazyLock::new(|| re("(^|/)Controllers/"));
static HTTP: LazyLock<Regex> = LazyLock::new(|| re("^Http(Get|Post|Put|Delete|Patch)$"));
static FEATURE_CALL: LazyLock<Regex> = LazyLock::new(|| re("^([^.]+)(Commands|Queries)\\."));
static ROUTE: LazyLock<Regex> = LazyLock::new(|| re("^Route$"));
static SERVICE_DIR: LazyLock<Regex> = LazyLock::new(|| re("(^|/)Service/([^/]+)/"));
static ENTITY_DIR: LazyLock<Regex> = LazyLock::new(|| re("(^|/)EntityFramework/Entity/([^/]+)/"));
static MODIFIERS: LazyLock<Regex> = LazyLock::new(|| {
    re("^(public|static|virtual|override|new|required|readonly|sealed|abstract)\\s+")
});
static BODY_BRACE: LazyLock<Regex> = LazyLock::new(|| re("(?s)\\{.*$"));
static STATEMENT: LazyLock<Regex> =
    LazyLock::new(|| re("(?i)^(CREATE|ALTER|DROP|INSERT|UPDATE)\\b"));
static MODULE_TOKEN: LazyLock<Regex> = LazyLock::new(|| re("^[A-Z][A-Z0-9]{1,2}$"));
static MIGRATION_NAME: LazyLock<Regex> = LazyLock::new(|| re("^([0-9]{8})_?(.*)$"));
static SQL_EXT: LazyLock<Regex> = LazyLock::new(|| re("(?i)\\.sql$"));
static ANY_EXT: LazyLock<Regex> = LazyLock::new(|| re("\\.[^.]*$"));
static TEST_DIR: LazyLock<Regex> = LazyLock::new(|| re("(^|/)HIS\\.Tests/([^/]+)/"));
static LEADING_ATTR: LazyLock<Regex> = LazyLock::new(|| re("^\\s*\\[[^\\]]*\\]\\s*"));
static DEFAULT_VALUE: LazyLock<Regex> = LazyLock::new(|| re("(?s)\\s*=[^=].*$"));
static PARAM_NAME: LazyLock<Regex> = LazyLock::new(|| re("\\s+[A-Za-z_@][A-Za-z0-9_]*$"));
static BASE_SEP: LazyLock<Regex> = LazyLock::new(|| re("\\s:\\s"));
static PUBLIC: LazyLock<Regex> = LazyLock::new(|| re("^public(?-u:\\b)"));

/// `Microsoft.AspNetCore.Mvc.HttpGetAttribute` -> `HttpGet`.
pub(crate) fn normalize_attr(name: &str) -> &str {
    let last = name.rsplit('.').next().unwrap_or(name);
    match last.strip_suffix("Attribute") {
        Some(stem) if !stem.is_empty() => stem,
        _ => last,
    }
}

/// Find an attribute by normalised name; the second item is its first string argument.
pub(crate) fn find_attr(sym: &Symbol, matcher: &Regex) -> Option<(String, Option<String>)> {
    sym.attributes.iter().find_map(|raw| {
        let name = normalize_attr(raw);
        matcher.is_match(name).then(|| {
            (
                name.to_string(),
                sym.attr_args.as_ref().and_then(|a| a.get(raw)).cloned(),
            )
        })
    })
}

/// Split on commas that are not inside `<>`, `()` or `[]`.
pub(crate) fn split_top_level(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut cur = String::new();
    for ch in text.chars() {
        if "<([".contains(ch) {
            depth += 1;
        } else if ">)]".contains(ch) {
            depth -= 1;
        }
        if ch == ',' && depth == 0 {
            parts.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        parts.push(cur.trim().to_string());
    }
    parts
}

/// Parameter type texts of a method/ctor signature, as written.
pub(crate) fn param_types(signature: &str) -> Vec<String> {
    let (Some(open), Some(close)) = (signature.find('('), signature.rfind(')')) else {
        return Vec::new();
    };
    if close < open {
        return Vec::new();
    }
    split_top_level(&signature[open + 1..close])
        .iter()
        .map(|p| {
            let no_attr = LEADING_ATTR.replace(p, "");
            let no_default = DEFAULT_VALUE.replace(&no_attr, "");
            PARAM_NAME.replace(no_default.trim(), "").into_owned()
        })
        .collect()
}

/// Entries of the base list in a class signature (`class A : B, IC` -> `["B", "IC"]`).
pub(crate) fn base_list(signature: &str) -> Vec<String> {
    BASE_SEP
        .find(signature)
        .map_or_else(Vec::new, |m| split_top_level(&signature[m.end()..]))
}

fn is_public(s: &Symbol) -> bool {
    PUBLIC.is_match(&s.signature)
}

fn top_classes(symbols: &[Symbol]) -> impl Iterator<Item = &Symbol> {
    symbols
        .iter()
        .filter(|s| s.kind == "class" && s.container.is_none())
}

fn members<'a>(
    symbols: &'a [Symbol],
    kind: &'a str,
    container: &'a str,
) -> impl Iterator<Item = &'a Symbol> {
    symbols
        .iter()
        .filter(move |s| s.kind == kind && s.container.as_deref() == Some(container))
}

fn join_route(class_route: &str, method_route: Option<&str>) -> String {
    let route = match method_route {
        None | Some("") => class_route.to_string(),
        Some(m) if m.starts_with("~/") || m.starts_with('/') => {
            m.strip_prefix('~').unwrap_or(m)[1..].to_string()
        }
        Some(m) if class_route.is_empty() => m.to_string(),
        Some(m) => format!("{class_route}/{m}"),
    };
    route.trim_start_matches('/').to_string()
}

pub fn extract_endpoints(
    file: &str,
    symbols: &[Symbol],
    raw_calls: &[RawCall],
    cfg: &CtxhubConfig,
) -> Vec<Endpoint> {
    if !IN_CONTROLLERS.is_match(file) {
        return Vec::new();
    }
    let Some(feature) = feature_of_path(file, cfg).feature else {
        return Vec::new();
    };

    let mut out = Vec::new();
    for cls in top_classes(symbols) {
        let short = cls.name.strip_suffix("Controller").unwrap_or(&cls.name);
        let class_route = find_attr(cls, &ROUTE)
            .and_then(|(_, arg)| arg)
            .unwrap_or_default()
            .replace("[controller]", short);
        for m in members(symbols, "method", &cls.name) {
            let Some((http_name, http_arg)) = find_attr(m, &HTTP) else {
                continue;
            };
            let sends = raw_calls
                .iter()
                .find(|c| {
                    c.from == m.id
                        && FEATURE_CALL
                            .captures(&c.callee)
                            .is_some_and(|hit| !extract_feature_codes(&hit[1], cfg).is_empty())
                })
                .map(|c| c.callee.clone());
            out.push(Endpoint {
                verb: HTTP
                    .captures(&http_name)
                    .map(|c| c[1].to_uppercase())
                    .unwrap_or_default(),
                route: join_route(&class_route, http_arg.as_deref()),
                controller: cls.name.clone(),
                method: m.name.clone(),
                sends,
                feature: feature.clone(),
                loc: m.loc.clone(),
            });
        }
    }
    out
}

/// One Handler per request class nested in `<Code>Commands` / `<Code>Queries`.
pub fn extract_handlers(file: &str, symbols: &[Symbol], cfg: &CtxhubConfig) -> Vec<Handler> {
    let kinds: [(Regex, &str, &str); 2] = [
        (re("(^|/)Features/Command/"), "command", "Commands"),
        (re("(^|/)Features/Query/"), "query", "Queries"),
    ];
    let Some((_, kind, suffix)) = kinds.iter().find(|(r, _, _)| r.is_match(file)) else {
        return Vec::new();
    };
    let Some(feature) = feature_of_path(file, cfg).feature else {
        return Vec::new();
    };

    let holders: HashSet<&str> = top_classes(symbols)
        .filter(|s| s.name.ends_with(suffix) && !extract_feature_codes(&s.name, cfg).is_empty())
        .map(|s| s.name.as_str())
        .collect();
    let nested: Vec<&Symbol> = symbols
        .iter()
        .filter(|s| {
            s.kind == "class" && s.container.as_deref().is_some_and(|c| holders.contains(c))
        })
        .collect();
    let handle_of = |cls: &Symbol| {
        let container = format!(
            "{}.{}",
            cls.container.as_deref().unwrap_or_default(),
            cls.name
        );
        symbols.iter().find(|s| {
            s.kind == "method" && s.name == "Handle" && s.container.as_deref() == Some(&container)
        })
    };

    let handler_classes: Vec<&Symbol> = nested
        .iter()
        .copied()
        .filter(|c| handle_of(c).is_some())
        .collect();
    let mut out = Vec::new();
    for req in nested.iter().filter(|c| handle_of(c).is_none()) {
        let handler = handler_classes
            .iter()
            .find(|h| {
                handle_of(h)
                    .and_then(|m| param_types(&m.signature).into_iter().next())
                    .as_deref()
                    == Some(req.name.as_str())
            })
            .or_else(|| {
                handler_classes
                    .iter()
                    .find(|h| h.name == format!("{}Handler", req.name))
            });
        out.push(Handler {
            request: req.name.clone(),
            handler: handler.map(|h| h.name.clone()).unwrap_or_default(),
            kind: kind.to_string(),
            feature: feature.clone(),
            loc: req.loc.clone(),
            body: handler
                .and_then(|h| handle_of(h))
                .and_then(|m| m.body.clone())
                .filter(|b| !b.is_empty()),
        });
    }
    out
}

pub fn extract_services(file: &str, symbols: &[Symbol], cfg: &CtxhubConfig) -> Vec<Service> {
    let Some(dir) = SERVICE_DIR.captures(file) else {
        return Vec::new();
    };
    let path = feature_of_path(file, cfg);

    top_classes(symbols)
        .map(|cls| {
            let ctor = members(symbols, "ctor", &cls.name).next();
            Service {
                interface: base_list(&cls.signature).into_iter().find(|b| {
                    let mut chars = b.chars();
                    chars.next() == Some('I')
                        && chars.next().is_some_and(|c| c.is_ascii_uppercase())
                }),
                class: cls.name.clone(),
                deps: ctor.map(|c| param_types(&c.signature)).unwrap_or_default(),
                methods: members(symbols, "method", &cls.name)
                    .filter(|s| is_public(s))
                    .map(|s| s.name.clone())
                    .collect(),
                module: path.module.clone().unwrap_or_else(|| dir[2].to_string()),
                feature: path.feature.clone(),
                loc: cls.loc.clone(),
            }
        })
        .collect()
}

/// `public virtual string? Name { get; set; }` -> `string?`.
fn prop_type(sig: &str, name: &str) -> String {
    let mut s = BODY_BRACE.replace(sig, "").trim().to_string();
    while let Some(m) = MODIFIERS.find(&s) {
        s = s[m.end()..].to_string();
    }
    let tail = Regex::new(&format!("\\s+{}\\s*$", regex::escape(name))).unwrap();
    tail.replace(&s, "").trim().to_string()
}

pub fn extract_entities(file: &str, symbols: &[Symbol], _cfg: &CtxhubConfig) -> Vec<Entity> {
    let Some(dir) = ENTITY_DIR.captures(file) else {
        return Vec::new();
    };
    top_classes(symbols)
        .map(|cls| Entity {
            table: cls.name.clone(),
            module: dir[2].to_string(),
            props: members(symbols, "property", &cls.name)
                .filter(|s| is_public(s))
                .map(|s| Prop {
                    name: s.name.clone(),
                    ty: prop_type(&s.signature, &s.name),
                })
                .collect(),
            loc: cls.loc.clone(),
        })
        .collect()
}

/// `20260617_M02_AddFrequency.sql` -> date `20260617`, name `M02_AddFrequency`.
pub fn extract_migration(file: &str, sql: &str, cfg: &CtxhubConfig) -> Migration {
    let base = SQL_EXT
        .replace(file.rsplit('/').next().unwrap_or(file), "")
        .into_owned();
    let (date, name) = match MIGRATION_NAME.captures(&base) {
        Some(m) => (m[1].to_string(), m[2].to_string()),
        None => (String::new(), base.clone()),
    };

    let feature = extract_feature_codes(&name, cfg).into_iter().next();
    let token = name.split('_').next().unwrap_or_default();
    let module = match &feature {
        Some(f) => Some(module_of(f)),
        None => MODULE_TOKEN.is_match(token).then(|| token.to_string()),
    };

    let statements = sql
        .split('\n')
        .map(str::trim)
        .filter(|l| STATEMENT.is_match(l))
        .map(|l| l.chars().take(200).collect())
        .collect();

    Migration {
        date,
        feature,
        module,
        name,
        statements,
        loc: Loc {
            file: file.to_string(),
            line: 1,
            end_line: None,
        },
    }
}

/// `REPORT/R04R90001.repx` -> code `R04R90001`.
pub fn extract_report(file: &str) -> Report {
    let base = file.rsplit('/').next().unwrap_or(file);
    Report {
        code: ANY_EXT.replace(base, "").into_owned(),
        file: file.to_string(),
    }
}

pub fn extract_test(file: &str, cfg: &CtxhubConfig) -> TestFile {
    TestFile {
        file: file.to_string(),
        module: TEST_DIR
            .captures(file)
            .map(|c| c[2].to_string())
            .unwrap_or_default(),
        feature: extract_feature_codes(file, cfg).into_iter().next(),
    }
}
