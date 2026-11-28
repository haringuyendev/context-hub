//! Reading Java sources for the framework extractors: annotations, class headers and the entity classes. Everything
//! comes from the parsed symbols and the source text already held in `ParsedFiles`; nothing is parsed again. The
//! argument reading (`Args`, `balanced`) is the one the Python frameworks use: both languages write `name = value` lists.

use super::python::{balanced, Args};
use crate::resolve::ParsedFiles;
use crate::tags::FileFacts;
use ctxhub_core::format::{GEntity, Symbol};
use regex::Regex;
use std::collections::HashMap;
use std::sync::LazyLock;

const MODIFIERS: [&str; 13] = [
    "public",
    "private",
    "protected",
    "static",
    "final",
    "abstract",
    "default",
    "sealed",
    "strictfp",
    "synchronized",
    "transient",
    "volatile",
    "native",
];

static STRING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""((?:[^"\\]|\\.)*)""#).unwrap());
static TYPE_HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:class|interface|record|enum)[ \t]+(\w+)").unwrap());
static HEADER_KEYWORD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:extends|implements)\b").unwrap());
static ENTITY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^Entity$").unwrap());

/// A Java file the indexer parsed: its path, source text, generic facts and the byte offset of each line.
pub(crate) struct JavaFile<'a> {
    pub path: &'a str,
    pub text: &'a str,
    pub facts: &'a FileFacts,
    starts: Vec<usize>,
}

pub(crate) fn java_files(files: &ParsedFiles) -> Vec<JavaFile<'_>> {
    files
        .generic
        .iter()
        .filter(|(p, _)| p.ends_with(".java"))
        .map(|(p, facts)| {
            let text = files.sources.get(p).map_or("", String::as_str);
            let starts = std::iter::once(0)
                .chain(text.match_indices('\n').map(|(i, _)| i + 1))
                .collect();
            JavaFile {
                path: p.as_str(),
                text,
                facts,
                starts,
            }
        })
        .collect()
}

/// Whether some Java source imports from `package` (`import org.springframework.web...`).
pub(crate) fn imports_package(files: &ParsedFiles, package: &str) -> bool {
    files
        .generic
        .iter()
        .filter(|(p, _)| p.ends_with(".java"))
        .any(|(_, f)| {
            f.imports
                .iter()
                .any(|i| i.module.trim_start_matches("static ").starts_with(package))
        })
}

/// An annotation: its simple name (`GetMapping` for `@org.x.GetMapping`) and its arguments.
#[derive(Debug)]
pub(crate) struct Annotation {
    pub name: String,
    pub args: Args,
}

impl Annotation {
    /// The strings the annotation's path argument (`value`, `path` or the first positional) lists: `[""]` when it has
    /// none, None when it is not made of literals (a constant or a concatenation).
    pub fn paths(&self) -> Option<Vec<String>> {
        let raw = self
            .args
            .kw("value")
            .or_else(|| self.args.kw("path"))
            .or_else(|| self.args.pos.first().map(String::as_str));
        let Some(raw) = raw else {
            return Some(vec![String::new()]);
        };
        let rest = STRING.replace_all(raw, "");
        if rest
            .chars()
            .any(|c| !(c.is_whitespace() || matches!(c, '{' | '}' | ',')))
        {
            return None;
        }
        let found: Vec<String> = STRING
            .captures_iter(raw)
            .map(|c| c[1].to_string())
            .collect();
        Some(if found.is_empty() {
            vec![String::new()]
        } else {
            found
        })
    }

    /// The string a single-valued argument holds (`name = "items"`).
    pub fn string(&self, key: &str) -> Option<String> {
        STRING
            .captures(self.args.kw(key)?)
            .map(|c| c[1].to_string())
    }
}

pub(crate) fn has(annotations: &[Annotation], names: &[&str]) -> bool {
    annotations.iter().any(|a| names.contains(&a.name.as_str()))
}

impl JavaFile<'_> {
    /// The annotations written before `symbol`'s name: the declaration node starts at its first annotation, and
    /// comments or modifiers may sit between them.
    pub fn annotations(&self, symbol: &Symbol) -> Vec<Annotation> {
        let Some(&start) = self
            .starts
            .get((symbol.loc.line as usize).saturating_sub(1))
        else {
            return Vec::new();
        };
        let text = self.text;
        let bytes = text.as_bytes();
        let (mut i, mut out) = (start, Vec::new());
        while i < bytes.len() {
            let rest = &text[i..];
            let trimmed = rest.trim_start();
            i += rest.len() - trimmed.len();
            if trimmed.starts_with("//") {
                i += trimmed.find('\n').unwrap_or(trimmed.len());
            } else if trimmed.starts_with("/*") {
                i += trimmed.find("*/").map_or(trimmed.len(), |e| e + 2);
            } else if let Some(after) = trimmed.strip_prefix('@') {
                let len = after
                    .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '.' || c == '$'))
                    .unwrap_or(after.len());
                let full = &after[..len];
                if full.is_empty() || full == "interface" {
                    break;
                }
                i += 1 + len;
                let mut args = Args::default();
                if text[i..].starts_with('(') {
                    if let Some((inner, next)) = balanced(text, i) {
                        args = Args::parse(inner);
                        i = next;
                    }
                }
                out.push(Annotation {
                    name: full.rsplit('.').next().unwrap_or(full).to_string(),
                    args,
                });
            } else {
                let word_len = trimmed
                    .find(|c: char| !c.is_alphanumeric())
                    .unwrap_or(trimmed.len());
                if !MODIFIERS.contains(&&trimmed[..word_len]) {
                    break;
                }
                i += word_len;
            }
        }
        out
    }
}

/// `Optional<Item>` -> `Optional`; `a.b.Item` -> `Item`.
pub(crate) fn simple_type(text: &str) -> String {
    let head = text.split('<').next().unwrap_or(text).trim();
    head.rsplit('.').next().unwrap_or(head).trim().to_string()
}

/// Splits at the commas that sit outside `<>`, `()` and `[]`.
pub(crate) fn split_commas(s: &str) -> Vec<&str> {
    let (mut depth, mut start, mut parts) = (0usize, 0, Vec::new());
    for (i, c) in s.char_indices() {
        match c {
            '<' | '(' | '[' | '{' => depth += 1,
            '>' | ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// A type a class or interface extends or implements: its simple name and the text of its type arguments.
#[derive(Debug, Clone)]
pub(crate) struct Super {
    pub name: String,
    pub args: String,
}

/// The supertypes each type declared in the file names, by type name.
pub(crate) fn supertypes(text: &str) -> HashMap<String, Vec<Super>> {
    let mut out: HashMap<String, Vec<Super>> = HashMap::new();
    for hit in TYPE_HEADER.captures_iter(text) {
        let after = &text[hit.get(0).unwrap().end()..];
        let Some(open) = after.find(['{', ';']) else {
            continue;
        };
        let mut header = after[..open].trim_start();
        if header.starts_with('<') {
            let close = header.find(['{']).unwrap_or(header.len());
            let mut depth = 0;
            let end = header[..close]
                .char_indices()
                .find(|&(_, c)| {
                    depth += (c == '<') as i32 - (c == '>') as i32;
                    depth == 0
                })
                .map_or(close, |(i, _)| i + 1);
            header = header[end..].trim_start();
        }
        let Some(first) = HEADER_KEYWORD.find(header) else {
            continue;
        };
        let list = HEADER_KEYWORD.replace_all(&header[first.start()..], ",");
        let list = list.split("permits").next().unwrap_or("");
        let supers = split_commas(list)
            .into_iter()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| {
                let args = s
                    .find('<')
                    .map_or("", |i| s[i + 1..].trim_end().trim_end_matches('>'));
                Super {
                    name: simple_type(s),
                    args: args.to_string(),
                }
            })
            .collect();
        out.entry(hit[1].to_string())
            .or_default()
            .extend::<Vec<Super>>(supers);
    }
    out
}

/// The JPA entities: classes annotated `@Entity`, with the table `@Table(name = ...)` gives, else the class name.
pub(crate) fn java_entities(files: &ParsedFiles) -> Vec<GEntity> {
    let mut out = Vec::new();
    for file in java_files(files)
        .iter()
        .filter(|f| f.text.contains("Entity"))
    {
        for cls in file.facts.symbols.iter().filter(|s| s.kind == "class") {
            let notes = file.annotations(cls);
            if !notes.iter().any(|a| ENTITY.is_match(&a.name)) {
                continue;
            }
            let table = notes
                .iter()
                .find(|a| a.name == "Table")
                .and_then(|a| a.string("name"))
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| cls.name.clone());
            out.push(GEntity {
                id: cls.id.clone(),
                name: cls.name.clone(),
                table: Some(table),
                file: file.path.to_string(),
                line: cls.loc.line,
            });
        }
    }
    out
}
