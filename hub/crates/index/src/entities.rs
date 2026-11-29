//! Data entities and the symbols that touch them. C#: a class held by a `DbSet<T>` or placed in the convention's
//! entity folder; TypeScript: a Prisma `model`, a class with `@Entity()`. A method, constructor or function whose
//! text mentions an entity's name or its DbSet's name gets a `uses_entity` edge to it; a name two entities share is
//! too ambiguous to tell and gives none. Port of engine/graph/entities.ts.

use crate::conventions::{extract_entities, find_attr};
use crate::frameworks::di::TypeFinder;
use crate::frameworks::hisserver::default_config;
use crate::frameworks::java::java_entities;
use crate::frameworks::rust_services::rust_entities;
use crate::frameworks::{is_cs_path, Repo};
use crate::resolve::{dirname, gsymbol, ParsedFiles};
use ctxhub_core::format::{GEdge, GEntity, GSymbol, Symbol};
use regex::Regex;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::LazyLock;

static DBSET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bDbSet\s*<\s*([\w.]+)\s*>").unwrap());
static PRISMA_MODEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*model\s+(\w+)\s*\{").unwrap());
static PRISMA_MAP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"@@map\(\s*"([^"]*)""#).unwrap());
static IDENTIFIER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z_]\w*").unwrap());
static TABLE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Table$").unwrap());
static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Entity$").unwrap());
/// Comments and string literals, which name things without using them.
static NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"//[^\n]*|/\*[\s\S]*?\*/|@"(?:[^"]|"")*"|\$?"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|`[^`]*`"#).unwrap()
});
/// Rust comments and string literals; a char literal is left alone, since a lifetime has no closing quote.
static RS_NOISE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"//[^\n]*|/\*[\s\S]*?\*/|"(?:[^"\\]|\\.)*""#).unwrap());
/// Python comments and string literals (triple-quoted first).
static PY_NOISE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"#[^\n]*|"""[\s\S]*?"""|'''[\s\S]*?'''|"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'"#)
        .unwrap()
});
static PY_BASES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^class\s+\w+\s*\(([^)]*)\)").unwrap());
static PY_TABLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?:__tablename__|db_table)\s*=\s*["']([^"']+)["']"#).unwrap());
/// Columns declared the SQLAlchemy way, which tell a mapped `Base` subclass from any other class named `Base`.
static PY_COLUMNS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:Column|mapped_column)\(|\bMapped\[|__tablename__").unwrap());

struct Found {
    entity: GEntity,
    names: BTreeSet<String>,
}

/// The data entities of the repo.
pub fn entities(files: &ParsedFiles) -> Vec<GEntity> {
    entity_graph(files).0
}

/// The entities and the `uses_entity` edges from the symbols that touch them.
pub fn entity_graph(files: &ParsedFiles) -> (Vec<GEntity>, Vec<GEdge>) {
    let repo = Repo::new(files);
    let mut found: Vec<Found> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut add = |e: GEntity, names: &[&str]| match index.get(&e.id) {
        Some(&i) => found[i].names.extend(names.iter().map(|n| n.to_string())),
        None => {
            index.insert(e.id.clone(), found.len());
            let names = std::iter::once(e.name.as_str())
                .chain(names.iter().copied())
                .map(str::to_string)
                .collect();
            found.push(Found { entity: e, names });
        }
    };
    let table_of = |cls: Option<&Symbol>| {
        cls.and_then(|c| find_attr(c, &TABLE))
            .and_then(|(_, arg)| arg)
            .filter(|a| !a.is_empty())
    };

    let find = TypeFinder::new(&repo);
    let cfg = default_config();
    for file in repo.paths.iter().copied() {
        let symbols = repo.symbols_in(file);
        if is_cs_path(file) {
            for e in extract_entities(file, symbols, &cfg) {
                let cls = symbols
                    .iter()
                    .find(|s| s.id == format!("{file}#{}", e.table));
                let table = table_of(cls).unwrap_or_else(|| e.table.clone());
                add(
                    GEntity {
                        id: format!("{file}#{}", e.table),
                        name: e.table,
                        table: Some(table),
                        file: file.to_string(),
                        line: e.loc.line,
                    },
                    &[],
                );
            }
            for prop in symbols.iter().filter(|s| s.kind == "property") {
                let Some(ty) = DBSET.captures(&prop.signature).map(|c| c[1].to_string()) else {
                    continue;
                };
                let Some(target) = find.find(&ty, file).filter(|t| t.kind == "class") else {
                    continue;
                };
                let cls = repo
                    .symbols_in(&target.file)
                    .iter()
                    .find(|s| s.id == target.id);
                let table = table_of(cls).unwrap_or_else(|| prop.name.clone());
                let entity = GEntity {
                    id: target.id.clone(),
                    name: target.name.clone(),
                    table: Some(table),
                    file: target.file.clone(),
                    line: target.line,
                };
                add(entity, &[prop.name.as_str()]);
            }
        } else {
            for cls in symbols.iter().filter(|s| s.kind == "class") {
                if let Some((_, arg)) = find_attr(cls, &ENTITY) {
                    let table = arg.unwrap_or_else(|| cls.name.clone());
                    add(
                        GEntity {
                            id: cls.id.clone(),
                            name: cls.name.clone(),
                            table: Some(table),
                            file: file.to_string(),
                            line: cls.loc.line,
                        },
                        &[],
                    );
                }
            }
        }
    }
    for file in repo.source_paths().filter(|f| f.ends_with(".prisma")) {
        for e in prisma_models(file, repo.read(file)) {
            add(e, &[]);
        }
    }

    for (file, facts) in files.generic.iter().filter(|(f, _)| f.ends_with(".py")) {
        let lines: Vec<&str> = repo.read(file).split('\n').collect();
        for cls in facts.symbols.iter().filter(|s| s.kind == "class") {
            if let Some(table) = python_table(cls, &lines) {
                add(
                    GEntity {
                        id: cls.id.clone(),
                        name: cls.name.clone(),
                        table: Some(table),
                        file: file.to_string(),
                        line: cls.loc.line,
                    },
                    &[],
                );
            }
        }
    }

    for e in java_entities(files).into_iter().chain(rust_entities(files)) {
        add(e, &[]);
    }

    let edges = uses_entity(&repo, files, &found);
    (found.into_iter().map(|f| f.entity).collect(), edges)
}

/// The table of a Python model class (Django `Model`, SQLAlchemy `Base` with columns, `SQLModel` with `table=True`), else None.
fn python_table(cls: &Symbol, lines: &[&str]) -> Option<String> {
    let bases = PY_BASES.captures(&cls.signature)?[1].to_string();
    let from = (cls.loc.line as usize - 1).min(lines.len());
    let to = (cls.loc.end_line.unwrap_or(cls.loc.line) as usize).clamp(from, lines.len());
    let body = lines[from..to].join("\n");
    let mapped = bases
        .split(',')
        .map(str::trim)
        .any(|b| match b.rsplit('.').next().unwrap_or(b) {
            "Model" => !body.contains("abstract = True"),
            "Base" => PY_COLUMNS.is_match(&body),
            "SQLModel" => bases.contains("table=True"),
            _ => false,
        });
    mapped.then(|| {
        PY_TABLE
            .captures(&body)
            .map_or_else(|| cls.name.clone(), |c| c[1].to_string())
    })
}

fn prisma_models(file: &str, text: &str) -> Vec<GEntity> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(name) = PRISMA_MODEL.captures(line).map(|c| c[1].to_string()) else {
            continue;
        };
        let mut table = name.clone();
        for next in lines[i + 1..].iter().take_while(|l| !l.contains('}')) {
            if let Some(mapped) = PRISMA_MAP.captures(next) {
                table = mapped[1].to_string();
            }
        }
        out.push(GEntity {
            id: format!("{file}#{name}"),
            name,
            table: Some(table),
            file: file.to_string(),
            line: i as u32 + 1,
        });
    }
    out
}

fn uses_entity(repo: &Repo, files: &ParsedFiles, entities: &[Found]) -> Vec<GEdge> {
    let mut owners: HashMap<&str, Vec<&Found>> = HashMap::new();
    for e in entities {
        for n in &e.names {
            owners.entry(n.as_str()).or_default().push(e);
        }
    }
    let mut lines_of: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut edges = Vec::new();
    let generic: Vec<GSymbol> = files
        .generic
        .iter()
        .filter(|(f, _)| f.ends_with(".py") || f.ends_with(".java") || f.ends_with(".rs"))
        .flat_map(|(f, facts)| {
            facts
                .symbols
                .iter()
                .map(move |s| gsymbol(s, dirname(f).to_string()))
        })
        .collect();
    for s in repo.symbols.iter().chain(&generic) {
        if !matches!(s.kind.as_str(), "method" | "ctor" | "function") {
            continue;
        }
        let lines = lines_of
            .entry(s.file.as_str())
            .or_insert_with(|| repo.read(&s.file).split('\n').collect());
        let from = (s.line as usize - 1).min(lines.len());
        let to = (s.end_line as usize).clamp(from, lines.len());
        let noise: &Regex = if s.file.ends_with(".py") {
            &PY_NOISE
        } else if s.file.ends_with(".rs") {
            &RS_NOISE
        } else {
            &NOISE
        };
        let text = noise
            .replace_all(&lines[from..to].join("\n"), " ")
            .into_owned();
        let mut hit: HashSet<&str> = HashSet::new();
        for token in IDENTIFIER.find_iter(&text) {
            let Some([found]) = owners.get(token.as_str()).map(Vec::as_slice) else {
                continue;
            };
            let id = found.entity.id.as_str();
            if hit.contains(id) || s.id == id || s.id.starts_with(&format!("{id}.")) {
                continue;
            }
            hit.insert(id);
            edges.push(GEdge {
                src: s.id.clone(),
                dst: id.to_string(),
                kind: "uses_entity".into(),
                confidence: "low".into(),
                reason: "name-unique-guess".into(),
            });
        }
    }
    edges
}
