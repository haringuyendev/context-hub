//! Cross-file steps after collection: features, source retention, stable ordering, secret redaction.
//! Port of engine/assemble.ts.

use ctxhub_core::config::CtxhubConfig;
use ctxhub_core::format::{
    Call, Commit, DocChunk, Endpoint, Entity, Feature, Handler, IndexJson, Migration, Report,
    Service, Symbol, TestFile, Warning,
};
use ctxhub_core::secrets::{redact_lines, scan_secrets};
use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::sync::LazyLock;

use crate::features::{cluster_features, Clustered};
use ctxhub_core::format::Graph;

/// Everything gathered file by file, before cross-file post-processing.
#[derive(Default)]
pub struct Collected {
    pub files: Vec<String>,
    pub symbols: Vec<Symbol>,
    pub calls: Vec<Call>,
    pub endpoints: Vec<Endpoint>,
    pub handlers: Vec<Handler>,
    pub services: Vec<Service>,
    pub entities: Vec<Entity>,
    pub migrations: Vec<Migration>,
    /// SQL text per migration file, to give each statement its file line.
    pub sql_sources: HashMap<String, String>,
    pub reports: Vec<Report>,
    pub tests: Vec<TestFile>,
    pub docs: Vec<DocChunk>,
    pub warnings: Vec<Warning>,
    /// The doc comment above the first type of a file (`<summary>` in C#), by file.
    pub summaries: BTreeMap<String, String>,
}

/// What git (or the folder) and the graph steps add to the index.
pub struct Meta {
    pub engine_version: String,
    pub repo: String,
    pub branch: String,
    pub commit: String,
    pub ancestors: Vec<String>,
    pub commits: Vec<Commit>,
    pub files: Vec<String>,
    pub graph: Option<ctxhub_core::format::Graph>,
    pub discovery_graph: Option<ctxhub_core::format::DiscoveryGraph>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretLocation {
    pub file: String,
    pub line: usize,
    pub rule: String,
}

/// A secret survived redaction. Lists where, never what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretFoundError {
    pub hits: Vec<SecretLocation>,
}

impl fmt::Display for SecretFoundError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "secrets found in {} place(s)", self.hits.len())
    }
}

impl std::error::Error for SecretFoundError {}

/// Source text (`body`) is kept only for these layers.
static KEEP_BODY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(^|/)(Controllers|Features/Command|Features/Query|Service)/").unwrap()
});

fn by_loc<T>(loc: impl Fn(&T) -> (&str, u32)) -> impl Fn(&T, &T) -> std::cmp::Ordering {
    move |a, b| loc(a).cmp(&loc(b))
}

/// Cross-file steps: features, source retention, stable ordering, secret redaction.
pub fn assemble(mut c: Collected, cfg: &CtxhubConfig, mut meta: Meta) -> anyhow::Result<IndexJson> {
    c.calls
        .sort_by(|a, b| a.from.cmp(&b.from).then_with(|| a.to.cmp(&b.to)));
    for s in c
        .symbols
        .iter_mut()
        .filter(|s| !KEEP_BODY.is_match(&s.loc.file))
    {
        s.body = None;
    }
    for h in c
        .handlers
        .iter_mut()
        .filter(|h| !KEEP_BODY.is_match(&h.loc.file))
    {
        h.body = None;
    }

    let clustered = meta
        .graph
        .as_ref()
        .map(|g| {
            let (files, links) = file_links(g);
            cluster_features(&files, &links)
        })
        .unwrap_or_default();
    apply_features(&mut c, &mut meta.commits, &clustered);
    let mut features = clustered.features;
    c.endpoints
        .sort_by(by_loc(|r: &Endpoint| (r.loc.file.as_str(), r.loc.line)));
    c.handlers
        .sort_by(by_loc(|r: &Handler| (r.loc.file.as_str(), r.loc.line)));
    c.services
        .sort_by(by_loc(|r: &Service| (r.loc.file.as_str(), r.loc.line)));
    c.entities
        .sort_by(by_loc(|r: &Entity| (r.loc.file.as_str(), r.loc.line)));
    c.migrations
        .sort_by(by_loc(|r: &Migration| (r.loc.file.as_str(), r.loc.line)));
    c.reports.sort_by(|a, b| a.file.cmp(&b.file));
    c.tests.sort_by(|a, b| a.file.cmp(&b.file));
    c.symbols.sort_by(|a, b| {
        (a.loc.file.as_str(), a.loc.line, &a.id).cmp(&(b.loc.file.as_str(), b.loc.line, &b.id))
    });
    // ids repeat for overloads and same-named nested functions: the first one in file order stays
    let mut ids = std::collections::HashSet::new();
    c.symbols.retain(|s| ids.insert(s.id.clone()));
    c.docs
        .sort_by(by_loc(|r: &DocChunk| (r.file.as_str(), r.loc.line)));
    name_from_tables(&mut features, &c.docs);
    name_from_summaries(&mut features, &c.summaries);

    let mut index = IndexJson {
        engine_version: meta.engine_version,
        repo: meta.repo,
        branch: meta.branch,
        commit: meta.commit,
        ancestors: meta.ancestors,
        indexed_at: iso_now(),
        conventions: cfg_conventions(cfg).into(),
        files: meta.files,
        features,
        endpoints: c.endpoints,
        handlers: c.handlers,
        services: c.services,
        entities: c.entities,
        migrations: c.migrations,
        reports: c.reports,
        tests: c.tests,
        symbols: c.symbols,
        calls: c.calls,
        commits: meta.commits,
        docs: c.docs,
        warnings: c.warnings,
        // part of the index before redaction, so graph strings (route and contract paths, names) are scanned like the rest
        graph: meta.graph,
        discovery_graph: meta.discovery_graph,
    };

    let redacted = redact_secrets(&mut index, &c.sql_sources)?;
    index.warnings.extend(redacted);
    index
        .warnings
        .sort_by(|a, b| (&a.file, &a.reason).cmp(&(&b.file, &b.reason)));
    throw_if_secrets(&index, &c.sql_sources)?;
    Ok(index)
}

fn cfg_conventions(cfg: &CtxhubConfig) -> &'static str {
    use ctxhub_core::config::Conventions::*;
    match cfg.conventions {
        HisServer => "his-server",
        Generic => "generic",
        Folder => "folder",
    }
}

/// Links between files from the code graph: a call (weight 1), an `extends` or `implements` (weight 2), a use of an entity
/// or an injection (weight 1) between symbols of two files; a guess by a unique name counts half, and a link between two
/// languages is dropped (a name that happens to match across languages is not a call). Returns the files that hold symbols
/// and the links.
fn file_links(graph: &Graph) -> (Vec<String>, Vec<(String, String, f64)>) {
    let lang: HashMap<&str, &str> = graph
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.language.as_str()))
        .collect();
    let file_of: HashMap<&str, &str> = graph
        .symbols
        .iter()
        .map(|s| (s.id.as_str(), s.file.as_str()))
        .chain(graph.entities.iter().map(|e| (e.id.as_str(), e.file.as_str())))
        .collect();
    let files: BTreeSet<String> = graph.symbols.iter().map(|s| s.file.clone()).collect();
    let mut links = Vec::new();
    for e in &graph.edges {
        let w = match e.kind.as_str() {
            "extends" | "implements" => 2.0,
            "calls" | "uses_entity" | "injects" => 1.0,
            _ => continue,
        };
        let w = if e.confidence == "low" { w / 2.0 } else { w };
        if let (Some(a), Some(b)) = (file_of.get(e.src.as_str()), file_of.get(e.dst.as_str())) {
            if lang.get(a) != lang.get(b) {
                continue;
            }
            links.push((a.to_string(), b.to_string(), w));
        }
    }
    (files.into_iter().collect(), links)
}

/// At most this many features per document chunk: the ones it mentions most.
const DOC_FEATURES: usize = 5;

/// Words of a text that can name a file or a symbol: letters, digits, `_ . / -`, trailing dots dropped.
fn mention_tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '/' | '-')))
        .map(|t| t.trim_end_matches('.').trim_start_matches("./"))
        .filter(|t| t.len() >= 3)
}

/// A symbol name that reads as code, not as a word: it holds `_`, a digit or an inner capital (`fast_search`, `parseArgs`).
fn code_like(name: &str) -> bool {
    name.len() >= 4
        && (name.contains('_')
            || name.chars().any(|c| c.is_ascii_digit())
            || name.chars().skip(1).any(|c| c.is_ascii_uppercase()))
}

/// Puts each record on the feature of its file, gives every commit the features of the files it changed and every
/// document chunk the features of the files and symbols it mentions.
fn apply_features(c: &mut Collected, commits: &mut [Commit], cl: &Clustered) {
    let of = |file: &str| cl.feature_of(file).map(str::to_string);
    for e in c.endpoints.iter_mut() {
        e.feature = of(&e.loc.file).unwrap_or_default();
    }
    for h in c.handlers.iter_mut() {
        h.feature = of(&h.loc.file).unwrap_or_default();
    }
    for s in c.services.iter_mut() {
        s.feature = of(&s.loc.file);
    }
    for m in c.migrations.iter_mut() {
        m.feature = of(&m.loc.file);
    }
    for t in c.tests.iter_mut() {
        t.feature = of(&t.file);
    }
    for s in c.symbols.iter_mut() {
        s.feature = of(&s.loc.file);
        s.module = s
            .feature
            .as_deref()
            .and_then(|f| cl.module_of(f))
            .map(str::to_string);
    }
    for cm in commits.iter_mut() {
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for f in &cm.files {
            if let Some(code) = cl.feature_of(f) {
                *count.entry(code).or_default() += 1;
            }
        }
        let mut ranked: Vec<(&str, usize)> = count.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        cm.features = ranked.into_iter().map(|(code, _)| code.to_string()).collect();
    }

    // what a document can name: a file by any path ending of 2+ parts or a unique base name, a symbol by a code-like name
    let mut names: HashMap<String, Option<&str>> = HashMap::new();
    fn note<'a>(names: &mut HashMap<String, Option<&'a str>>, key: String, code: &'a str) {
        names
            .entry(key)
            .and_modify(|v| {
                if *v != Some(code) {
                    *v = None;
                }
            })
            .or_insert(Some(code));
    }
    for (file, code) in &cl.of_file {
        let parts: Vec<&str> = file.split('/').collect();
        for start in 0..parts.len() {
            let tail = parts[start..].join("/");
            if start + 1 < parts.len() || tail.contains('.') {
                note(&mut names, tail, code);
            }
        }
    }
    for f in &cl.features {
        if let Some(name) = f.name.as_deref().filter(|n| code_like(n)) {
            note(&mut names, name.to_string(), &f.code);
        }
    }
    for s in &c.symbols {
        if let (Some(code), true) = (cl.feature_of(&s.loc.file), code_like(&s.name)) {
            note(&mut names, s.name.clone(), code);
        }
    }
    for d in c.docs.iter_mut() {
        let mut hits: Vec<(&str, usize, usize)> = Vec::new(); // code, count, first position
        let text = format!("{}\n{}", d.heading, d.text);
        for (pos, tok) in mention_tokens(&text).enumerate() {
            let Some(Some(code)) = names.get(tok) else {
                continue;
            };
            match hits.iter_mut().find(|h| h.0 == *code) {
                Some(h) => h.1 += 1,
                None => hits.push((code, 1, pos)),
            }
        }
        hits.sort_by(|a, b| b.1.cmp(&a.1).then(a.2.cmp(&b.2)));
        let mut features: Vec<String> = d.features.clone();
        for (code, _, _) in hits.into_iter().take(DOC_FEATURES) {
            if !features.iter().any(|f| f == code) {
                features.push(code.to_string());
            }
        }
        d.features = features;
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Lang {
    Cs,
    Text,
}

/// Receives one emitted text with the file line it starts on; returns the text to keep.
type TextVisitor<'a> = dyn FnMut(&str, usize, &str, Lang) -> String + 'a;

/// Multi-line fields whose file lines are known; `each_string` visits them first and skips them later.
fn line_mapped(table: &str) -> Option<&'static str> {
    match table {
        "symbols" | "handlers" => Some("body"),
        "migrations" => Some("statements"),
        "docs" => Some("text"),
        _ => None,
    }
}

/// Where a row lives: its file, `git:<hash>` for a commit, `feature:<code>` for a feature, else the table.
fn row_place(table: &str, row: &Value) -> (String, usize) {
    if let Some(loc) = row.get("loc").filter(|l| l.is_object()) {
        let file = loc
            .get("file")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string();
        return (
            file,
            loc.get("line").and_then(Value::as_u64).unwrap_or(1) as usize,
        );
    }
    if let Some(file) = row.get("file").and_then(Value::as_str) {
        return (file.to_string(), 1);
    }
    match (
        table,
        row.get("hash").and_then(Value::as_str),
        row.get("code").and_then(Value::as_str),
    ) {
        ("commits", Some(h), _) => (format!("git:{h}"), 1),
        ("features", _, Some(code)) => (format!("feature:{code}"), 1),
        _ => (table.to_string(), 1),
    }
}

/// Rebuilds `value` with every nested string passed through `f`.
fn map_strings(value: &mut Value, f: &mut dyn FnMut(&str) -> String) {
    match value {
        Value::String(s) => *s = f(s),
        Value::Array(a) => a.iter_mut().for_each(|v| map_strings(v, f)),
        Value::Object(o) => o.values_mut().for_each(|v| map_strings(v, f)),
        _ => {}
    }
}

/// Visits every string leaf of the index except `warnings`, storing what `visit` returns.
/// Bodies, statements and doc texts get their real file line; any other string starts at its row's line.
fn each_string(
    index: &mut IndexJson,
    sql_sources: &HashMap<String, String>,
    visit: &mut TextVisitor,
    write_back: bool,
) -> Result<(), serde_json::Error> {
    each_line_mapped(index, sql_sources, visit);
    let Value::Object(mut tables) = serde_json::to_value(&*index)? else {
        return Ok(());
    };
    for (table, value) in tables.iter_mut() {
        if table == "warnings" {
            continue;
        }
        let Value::Array(rows) = value else {
            map_strings(value, &mut |s| visit("index", 1, s, Lang::Text));
            continue;
        };
        let skip = line_mapped(table);
        for row in rows.iter_mut() {
            let (file, line) = row_place(table, row);
            let mut text = |s: &str| visit(&file, line, s, Lang::Text);
            match (skip, row.as_object_mut()) {
                (Some(skip), Some(obj)) => obj
                    .iter_mut()
                    .filter(|(k, _)| k.as_str() != skip)
                    .for_each(|(_, v)| map_strings(v, &mut text)),
                _ => map_strings(row, &mut text),
            }
        }
    }
    if write_back {
        *index = serde_json::from_value(Value::Object(tables))?;
    }
    Ok(())
}

/// Bodies, migration statements and doc chunk texts, each with the file line it starts on.
fn each_line_mapped(
    index: &mut IndexJson,
    sql_sources: &HashMap<String, String>,
    visit: &mut TextVisitor,
) {
    // a block body ends on the declaration's last line
    let body_start = |s: &Symbol, body: &str| {
        let lines = body.split('\n').count();
        (s.loc.end_line.unwrap_or(s.loc.line) as usize)
            .saturating_sub(lines)
            .saturating_add(1)
    };

    let owners: HashMap<(String, String), Symbol> = index
        .symbols
        .iter()
        .filter_map(|s| {
            s.body
                .as_ref()
                .map(|b| ((s.loc.file.clone(), b.clone()), s.clone()))
        })
        .collect();
    for h in index.handlers.iter_mut() {
        let Some(body) = h.body.take() else { continue };
        let first = owners
            .get(&(h.loc.file.clone(), body.clone()))
            .map_or(h.loc.line as usize, |o| body_start(o, &body));
        h.body = Some(visit(h.loc.file.as_str(), first, &body, Lang::Cs));
    }
    for s in index.symbols.iter_mut() {
        if let Some(body) = s.body.take() {
            let first = body_start(s, &body);
            s.body = Some(visit(s.loc.file.as_str(), first, &body, Lang::Cs));
        }
    }
    for m in index.migrations.iter_mut() {
        let source = sql_sources
            .get(&m.loc.file)
            .map(String::as_str)
            .unwrap_or("");
        let lines: Vec<&str> = source
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l))
            .collect();
        let mut at = 0;
        let file = m.loc.file.clone();
        let default_line = m.loc.line as usize;
        for stmt in m.statements.iter_mut() {
            while at < lines.len()
                && lines[at].trim().chars().take(200).collect::<String>() != *stmt
            {
                at += 1;
            }
            let line = if at < lines.len() {
                at += 1;
                at
            } else {
                default_line
            };
            *stmt = visit(&file, line, stmt, Lang::Text);
        }
    }
    for d in index.docs.iter_mut() {
        d.text = visit(&d.file, d.loc.line as usize, &d.text, Lang::Text);
    }
}

/// Replaces each secret line of every string in place; one `redacted:<rule>:<line>` warning per file line.
fn redact_secrets(
    index: &mut IndexJson,
    sql_sources: &HashMap<String, String>,
) -> Result<Vec<Warning>, serde_json::Error> {
    let mut warnings: BTreeMap<(String, String), Warning> = BTreeMap::new();
    each_string(
        index,
        sql_sources,
        &mut |file, first_line, text, lang| {
            let marker = |rule: &str| {
                if lang == Lang::Cs {
                    format!("/* [ctxhub: redacted {rule}] */")
                } else {
                    format!("[ctxhub: redacted {rule}]")
                }
            };
            let out = redact_lines(text, marker);
            for h in &out.hits {
                let reason = format!("redacted:{}:{}", h.rule, first_line + h.line - 1);
                warnings.insert(
                    (file.to_string(), reason.clone()),
                    Warning {
                        file: file.to_string(),
                        reason,
                    },
                );
            }
            out.text
        },
        true,
    )?;
    Ok(warnings.into_values().collect())
}

/// Defensive check after redaction: fails with `SecretFoundError` listing every hit still present.
pub fn throw_if_secrets(
    index: &IndexJson,
    sql_sources: &HashMap<String, String>,
) -> Result<(), SecretFoundError> {
    let mut found: BTreeSet<(String, usize, String)> = BTreeSet::new();
    let mut copy = index.clone();
    each_string(
        &mut copy,
        sql_sources,
        &mut |file, first_line, text, _| {
            for h in scan_secrets(text) {
                found.insert((file.to_string(), first_line + h.line - 1, h.rule));
            }
            text.to_string()
        },
        false,
    )
    .expect("a plain-data index always converts to JSON"); // no write-back: only to_value runs
    if found.is_empty() {
        return Ok(());
    }
    Err(SecretFoundError {
        hits: found
            .into_iter()
            .map(|(file, line, rule)| SecretLocation { file, line, rule })
            .collect(),
    })
}

/// `new Date().toISOString()`: UTC with milliseconds.
pub fn iso_now() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // civil date from days since 1970-01-01 (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60,
        now.subsec_millis()
    )
}

/// A cell of a markdown table row, without emphasis, code marks and spaces.
fn table_cells(line: &str) -> Option<Vec<&str>> {
    let line = line.trim();
    if !line.starts_with('|') {
        return None;
    }
    let cells: Vec<&str> = line
        .trim_matches('|')
        .split('|')
        .map(|c| c.trim().trim_matches(|ch| ch == '*' || ch == '`' || ch == '_').trim())
        .collect();
    let separator = cells.iter().all(|c| c.chars().all(|ch| matches!(ch, '-' | ':' | ' ')));
    (!separator).then_some(cells)
}

/// A feature named only by its code takes the name a document's table gives it: the row whose cell is the code, its
/// longest cell of several words (`| M02F00720 | Chỉ định thuốc, dịch truyền | M02 |`). The first such row in file order
/// wins. Nothing is matched by pattern: only the codes the clustering gave.
/// A code-like feature still named by its code takes the doc comment of the first of its files whose name starts
/// with the code (`/// <summary>Quản lý người dùng</summary>` above `IAMF40030Controller`).
fn name_from_summaries(features: &mut [Feature], summaries: &BTreeMap<String, String>) {
    for f in features.iter_mut() {
        if f.name.as_deref().is_some_and(|n| !n.eq_ignore_ascii_case(&f.code)) || !f.code.chars().any(|c| c.is_ascii_uppercase()) {
            continue;
        }
        let named = f.files.iter().find_map(|file| {
            let name = file.rsplit('/').next().unwrap_or(file);
            let text = summaries.get(file)?.trim();
            (name.starts_with(&f.code) && !text.is_empty() && text.chars().count() <= NAME_MAX).then(|| text.to_string())
        });
        if named.is_some() {
            f.name = named;
        }
    }
}

/// A name from a table cell longer than this is a sentence, not a name.
const NAME_MAX: usize = 80;

fn name_from_tables(features: &mut [Feature], docs: &[DocChunk]) {
    let mut by_code: HashMap<String, usize> = HashMap::new();
    for (i, f) in features.iter().enumerate() {
        // only a code-like code (`M02F00720`): a word like `store` is in tables about anything
        let code_like = ctxhub_core::features::distinctive(&f.code) && f.code.chars().any(|c| c.is_ascii_uppercase());
        if code_like && f.name.as_deref().is_none_or(|n| n.eq_ignore_ascii_case(&f.code)) {
            by_code.insert(f.code.to_lowercase(), i);
        }
    }
    if by_code.is_empty() {
        return;
    }
    for d in docs {
        for cells in d.text.lines().filter_map(table_cells) {
            let Some(&i) = cells.iter().find_map(|c| by_code.get(&c.to_lowercase())) else {
                continue;
            };
            let name = cells
                .iter()
                .filter(|c| c.contains(' ') && c.chars().any(char::is_alphabetic) && c.chars().count() <= NAME_MAX)
                .max_by_key(|c| c.chars().count());
            if let Some(name) = name {
                features[i].name = Some(name.to_string());
                by_code.retain(|_, v| *v != i);
            }
        }
    }
}
