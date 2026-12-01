//! Markdown chunks, feature-catalog names and C# summary comments. Port of engine/docs.ts.
use crate::config::CtxhubConfig;
use crate::features::{codes_in, extract_feature_codes};
use crate::format::{DocChunk, Loc, Symbol};
use regex::Regex;
use std::collections::BTreeMap;
use std::sync::LazyLock;

const MAX_WORDS: usize = 800;

static HEADING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#{1,3}\s+(.+?)\s*$").unwrap());
static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*(`{3,}|~{3,})").unwrap());
static CATALOG_CODE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\*\*(.+)\*\*$").unwrap());
static EMPHASIS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[*`]|__").unwrap());
static SUMMARY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)<summary>(.*?)</summary>").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());

struct Line<'a> {
    n: u32,
    s: &'a str,
}

struct Piece {
    text: String,
    line: u32,
    end: u32,
}

fn collapse_spaces(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Lines split on `\r?\n`.
fn split_lines(text: &str) -> Vec<&str> {
    let parts: Vec<&str> = text.split('\n').collect();
    let last = parts.len() - 1;
    parts
        .into_iter()
        .enumerate()
        .map(|(i, p)| {
            if i < last {
                p.strip_suffix('\r').unwrap_or(p)
            } else {
                p
            }
        })
        .collect()
}

/// Consecutive non-blank lines.
fn paragraphs<'a, 'b>(lines: &'b [Line<'a>]) -> Vec<&'b [Line<'a>]> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, l) in lines.iter().enumerate() {
        match (l.s.trim().is_empty(), start) {
            (false, None) => start = Some(i),
            (true, Some(st)) => {
                out.push(&lines[st..i]);
                start = None;
            }
            _ => {}
        }
    }
    if let Some(st) = start {
        out.push(&lines[st..]);
    }
    out
}

/// Body lines of one section -> pieces of at most MAX_WORDS words.
fn split_body(lines: &[Line]) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut group: Vec<&[Line]> = Vec::new();
    let mut count = 0;
    let flush = |group: &mut Vec<&[Line]>, count: &mut usize, pieces: &mut Vec<Piece>| {
        if let (Some(first), Some(last)) = (
            group.first().map(|p| p[0].n),
            group.last().map(|p| p[p.len() - 1].n),
        ) {
            let text = lines
                .iter()
                .filter(|l| l.n >= first && l.n <= last)
                .map(|l| l.s)
                .collect::<Vec<_>>()
                .join("\n");
            pieces.push(Piece {
                text: text.trim().to_string(),
                line: first,
                end: last,
            });
        }
        group.clear();
        *count = 0;
    };
    for p in paragraphs(lines) {
        let n: usize = p.iter().map(|l| l.s.split_whitespace().count()).sum();
        if n > MAX_WORDS {
            flush(&mut group, &mut count, &mut pieces);
            let toks: Vec<(&str, u32)> = p
                .iter()
                .flat_map(|l| l.s.split_whitespace().map(move |w| (w, l.n)))
                .collect();
            for part in toks.chunks(MAX_WORDS) {
                let text = part.iter().map(|t| t.0).collect::<Vec<_>>().join(" ");
                pieces.push(Piece {
                    text,
                    line: part[0].1,
                    end: part[part.len() - 1].1,
                });
            }
            continue;
        }
        if count + n > MAX_WORDS {
            flush(&mut group, &mut count, &mut pieces);
        }
        group.push(p);
        count += n;
    }
    flush(&mut group, &mut count, &mut pieces);
    pieces
}

/// Splits markdown at `#`..`###` headings into searchable chunks of at most 800 words.
pub fn chunk_markdown(file: &str, text: &str, cfg: &CtxhubConfig) -> Vec<DocChunk> {
    chunk_markdown_in(file, text, &[&cfg.feature_regex])
}

/// `chunk_markdown` whose chunks carry the feature codes of the given patterns.
pub fn chunk_markdown_in(file: &str, text: &str, patterns: &[&str]) -> Vec<DocChunk> {
    let mut sections: Vec<(String, Vec<Line>)> = vec![(String::new(), Vec::new())];
    let mut fence: Option<char> = None;
    for (i, s) in split_lines(text).into_iter().enumerate() {
        let f = FENCE.captures(s);
        if let Some(f) = &f {
            let c = f[1].chars().next();
            if fence.is_none() {
                fence = c;
            } else if c == fence {
                fence = None;
            }
        }
        let heading = if f.is_none() && fence.is_none() {
            HEADING.captures(s)
        } else {
            None
        };
        match heading {
            Some(h) => sections.push((h[1].to_string(), Vec::new())),
            None => sections
                .last_mut()
                .unwrap()
                .1
                .push(Line { n: i as u32 + 1, s }),
        }
    }

    let mut chunks = Vec::new();
    for (heading, body) in &sections {
        for p in split_body(body) {
            chunks.push(DocChunk {
                file: file.to_string(),
                heading: heading.clone(),
                features: codes_in(&format!("{heading}\n{}", p.text), patterns),
                text: p.text,
                loc: Loc {
                    file: file.to_string(),
                    line: p.line,
                    end_line: Some(p.end),
                },
            });
        }
    }
    chunks
}

/// Code -> Vietnamese name from the markdown catalog table (first cell `**CODE**`, second cell the name).
pub fn feature_names_from_catalog(text: &str, cfg: &CtxhubConfig) -> BTreeMap<String, String> {
    let mut names = BTreeMap::new();
    for raw in split_lines(text) {
        let line = raw.trim();
        if !line.starts_with('|') {
            continue;
        }
        let cells: Vec<&str> = line.split('|').skip(1).map(str::trim).collect();
        let Some(code) = cells
            .first()
            .and_then(|c| CATALOG_CODE.captures(c))
            .map(|m| m[1].to_string())
        else {
            continue;
        };
        let codes = extract_feature_codes(&code, cfg);
        if codes.len() != 1 || codes[0] != code {
            continue;
        }
        let name = collapse_spaces(&EMPHASIS.replace_all(cells.get(1).copied().unwrap_or(""), ""));
        if !name.is_empty() {
            names.entry(code).or_insert(name);
        }
    }
    names
}

/// Text of the `<summary>` doc comment directly above the first class (attributes skipped).
pub fn first_summary_comment(source: &str, symbols: &[Symbol]) -> Option<String> {
    let cls = symbols
        .iter()
        .filter(|s| s.kind == "class")
        .min_by_key(|s| s.loc.line)?;
    let lines = split_lines(source);
    let at = |i: i64| {
        usize::try_from(i)
            .ok()
            .and_then(|i| lines.get(i))
            .map(|l| l.trim())
    };
    let mut i = i64::from(cls.loc.line) - 2;
    while at(i).is_some_and(|l| l.starts_with('[')) {
        i -= 1;
    }
    let mut doc: Vec<&str> = Vec::new();
    while let Some(l) = at(i).filter(|l| l.starts_with("///")) {
        doc.insert(0, &l[3..]);
        i -= 1;
    }
    let inner = SUMMARY.captures(&doc.join("\n"))?[1].to_string();
    let out = collapse_spaces(&TAG.replace_all(&inner, ""));
    (!out.is_empty()).then_some(out)
}
