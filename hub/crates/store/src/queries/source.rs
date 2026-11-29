//! Text behind a source (src/queries/source.ts). The current submission of a repo-branch is read from the graph; an older one
//! from its stored `index.json.gz` (`source_pruned` once that file is gone).
use super::common::{Answer, Source, SourceKind, INDEX_NODE};
use crate::knowledge::{read_knowledge, KnowledgeItem, KnowledgeVersion};
use crate::reply::{bytes_of, cut_text, more_for, shrink, Call, MAX_REPLY_BYTES};
use anyhow::Result;
use ctxhub_core::format::IndexJson;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::io::Read;
use std::path::Path;

/// `current` and, for a report or test file, `row` (that index row) come with the source.
#[derive(Debug, Clone, Serialize)]
pub struct SourceMeta {
    #[serde(flatten)]
    pub source: Source,
    pub current: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub row: Option<Value>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SourceText {
    pub text: String,
    pub meta: SourceMeta,
    /// Knowledge item only: where it stands now and every version, oldest first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub versions: Option<Vec<KnowledgeVersion>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub versions_total: Option<usize>,
}

/// A knowledge item's reply lists at most this many versions (the newest); the rest are counted in `versions_total`.
const VERSIONS_MAX: usize = 10;

struct Found {
    text: String,
    row: Option<Value>,
}

struct Sub {
    id: i64,
    project_id: i64,
    kind: String,
    repo: String,
    branch: String,
    commit: String,
    payload_path: Option<String>,
    payload_pruned: bool,
}

pub fn get_source(c: &Connection, data_dir: &Path, src: &Source) -> Result<Answer<SourceText>> {
    let sub = c
        .query_row(
            "SELECT id, project_id, kind, repo, branch, \"commit\", payload_path, payload_pruned FROM submissions WHERE id = ?1",
            [src.submission_id],
            |r| Ok(Sub { id: r.get(0)?, project_id: r.get(1)?, kind: r.get(2)?, repo: r.get(3)?, branch: r.get(4)?, commit: r.get(5)?, payload_path: r.get(6)?, payload_pruned: r.get::<_, i64>(7)? != 0 }),
        )
        .optional()?;
    let Some(sub) = sub else {
        return Ok(Answer::empty("no_match"));
    };
    let current = sub.kind != "code-index"
        || c.prepare("SELECT 1 FROM repo_state WHERE submission_id = ?1")?
            .exists([sub.id])?;
    let src = with_origin(&sub, src);
    let answer = |found: Option<Found>| -> Answer<SourceText> {
        match found {
            Some(f) => Answer::Found(SourceText {
                text: f.text,
                meta: SourceMeta {
                    source: src.clone(),
                    current,
                    row: f.row,
                },
                status: None,
                superseded_by: None,
                versions: None,
                versions_total: None,
            }),
            None => Answer::empty("no_match"),
        }
    };

    if src.kind == SourceKind::Knowledge {
        return knowledge_text(c, &sub, &src);
    }
    if src.kind == SourceKind::Doc || src.kind == SourceKind::Note {
        let text: Option<String> = c
            .query_row(
                "SELECT text FROM chunk WHERE submission_id = ?1 AND file = ?2 AND (?3 IS NULL OR line = ?3) ORDER BY id LIMIT 1",
                params![sub.id, src.file, src.line],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(text) = text {
            return Ok(answer(Some(Found { text, row: None })));
        }
        if sub.kind != "code-index" {
            return Ok(Answer::empty("no_match"));
        }
    }
    if current {
        let rsk = format!("{}|{}|{}", sub.project_id, sub.repo, sub.branch);
        return Ok(answer(from_nodes(c, &rsk, &src)?));
    }
    match read_payload(data_dir, &sub) {
        Some(index) => Ok(answer(from_payload(&index, &src))),
        None => Ok(Answer::empty("source_pruned")),
    }
}

/// A source from a ref carries no repo, branch or commit: they come from the submission row.
fn with_origin(sub: &Sub, src: &Source) -> Source {
    let mut s = src.clone();
    s.repo = s
        .repo
        .or_else(|| Some(sub.repo.clone()).filter(|x| !x.is_empty()));
    s.branch = s
        .branch
        .or_else(|| Some(sub.branch.clone()).filter(|x| !x.is_empty()));
    s.commit = s
        .commit
        .or_else(|| Some(sub.commit.clone()).filter(|x| !x.is_empty()));
    s
}

/// An item is read by its key in the scope of the submission, so a source from an older version opens the newest one;
/// `current` says whether the source was the newest version.
fn knowledge_text(c: &Connection, sub: &Sub, src: &Source) -> Result<Answer<SourceText>> {
    if sub.kind != "knowledge" {
        return Ok(Answer::empty("no_match"));
    }
    let Some(KnowledgeItem { view, mut versions }) =
        read_knowledge(c, sub.project_id, &sub.repo, &src.file)?
    else {
        return Ok(Answer::empty("no_match"));
    };
    let total = versions.len();
    versions.drain(..total.saturating_sub(VERSIONS_MAX));
    Ok(Answer::Found(SourceText {
        text: format!("# {}\n\n{}", view.title, view.body),
        meta: SourceMeta {
            source: src.clone(),
            current: view.source.submission_id == sub.id,
            row: None,
        },
        status: Some(view.status),
        superseded_by: view.superseded_by,
        versions: Some(versions),
        versions_total: (total > VERSIONS_MAX).then_some(total),
    }))
}

fn from_nodes(c: &Connection, rsk: &str, src: &Source) -> Result<Option<Found>> {
    let one = |sql: &str, p: &[&dyn rusqlite::ToSql]| -> Result<Option<String>> {
        Ok(c.query_row(sql, p, |r| r.get::<_, Option<String>>(0))
            .optional()?
            .flatten())
    };
    let nodes = INDEX_NODE;
    if src.kind == SourceKind::Commit {
        let commit: Option<(String, Option<String>)> = c
            .query_row(
                &format!("SELECT json_extract(n.attrs, '$.message'), json_extract(n.attrs, '$.files') FROM node n WHERE n.rsk = ?1 AND n.kind = 'commit' AND n.key = ?2 AND {nodes}"),
                params![rsk, src.file],
                |r| Ok((r.get::<_, Option<String>>(0)?.unwrap_or_default(), r.get(1)?)),
            )
            .optional()?;
        return Ok(commit.map(|(message, files)| {
            let files: Vec<String> = files
                .and_then(|f| serde_json::from_str(&f).ok())
                .unwrap_or_default();
            Found {
                text: commit_text(&message, &files),
                row: None,
            }
        }));
    }
    let report: Option<(String, String)> = c.query_row(&format!("SELECT n.name, n.file FROM node n WHERE n.rsk = ?1 AND n.kind = 'report' AND n.file = ?2 AND {nodes} ORDER BY n.id LIMIT 1"), params![rsk, src.file], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
    let file: Option<Found> = match report {
        Some((code, file)) => Some(Found { text: file.clone(), row: Some(json!({ "code": code, "file": file })) }),
        None => c
            .query_row(&format!("SELECT n.file, n.module, n.feature FROM node n WHERE n.rsk = ?1 AND n.kind = 'test' AND n.file = ?2 AND {nodes} ORDER BY n.id LIMIT 1"), params![rsk, src.file], |r| {
                let file: String = r.get(0)?;
                Ok(Found { text: file.clone(), row: Some(json!({ "file": file, "module": r.get::<_, Option<String>>(1)?, "feature": r.get::<_, Option<String>>(2)? })) })
            })
            .optional()?,
    };
    if let (Some(f), None) = (&file, src.line) {
        return Ok(Some(Found {
            text: f.text.clone(),
            row: f.row.clone(),
        }));
    }
    let sym: Option<(Option<String>, Option<String>)> = c
        .query_row(
            &format!(
                "SELECT json_extract(n.attrs, '$.body'), json_extract(n.attrs, '$.signature') FROM node n
                 WHERE n.rsk = ?1 AND n.kind = 'symbol' AND json_extract(n.attrs, '$.signature') IS NOT NULL AND {nodes} AND n.file = ?2 AND (?3 IS NULL OR n.line = ?3)
                 ORDER BY json_extract(n.attrs, '$.body') IS NULL, n.line, n.id LIMIT 1"
            ),
            params![rsk, src.file, src.line],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((body, signature)) = sym {
        return Ok(Some(Found {
            text: body.or(signature).unwrap_or_default(),
            row: None,
        }));
    }
    if let Some(statements) = one(&format!("SELECT json_extract(n.attrs, '$.statements') FROM node n WHERE n.rsk = ?1 AND n.kind = 'migration' AND n.file = ?2 AND {nodes} ORDER BY n.id LIMIT 1"), &[&rsk, &src.file])? {
        let list: Vec<String> = serde_json::from_str(&statements).unwrap_or_default();
        return Ok(Some(Found { text: list.join("\n"), row: None }));
    }
    Ok(file)
}

fn from_payload(index: &IndexJson, src: &Source) -> Option<Found> {
    let at_line =
        |file: &str, line: u32| file == src.file && src.line.is_none_or(|l| l == i64::from(line));
    match src.kind {
        SourceKind::Commit => index
            .commits
            .iter()
            .find(|x| x.hash == src.file)
            .map(|c| Found {
                text: commit_text(&c.message, &c.files),
                row: None,
            }),
        SourceKind::Doc | SourceKind::Note => index
            .docs
            .iter()
            .find(|d| at_line(&d.loc.file, d.loc.line))
            .map(|d| Found {
                text: d.text.clone(),
                row: None,
            }),
        _ => {
            let file = index
                .reports
                .iter()
                .find(|r| r.file == src.file)
                .map(|r| Found {
                    text: r.file.clone(),
                    row: Some(json!({ "code": r.code, "file": r.file })),
                })
                .or_else(|| {
                    index
                        .tests
                        .iter()
                        .find(|t| t.file == src.file)
                        .map(|t| Found {
                            text: t.file.clone(),
                            row: Some(
                                json!({ "file": t.file, "module": t.module, "feature": t.feature }),
                            ),
                        })
                });
            if let (Some(f), None) = (&file, src.line) {
                return Some(Found {
                    text: f.text.clone(),
                    row: f.row.clone(),
                });
            }
            let symbols: Vec<_> = index
                .symbols
                .iter()
                .filter(|s| at_line(&s.loc.file, s.loc.line))
                .collect();
            let sym = symbols
                .iter()
                .find(|s| s.body.is_some())
                .or(symbols.first());
            if let Some(s) = sym {
                return Some(Found {
                    text: s.body.clone().unwrap_or_else(|| s.signature.clone()),
                    row: None,
                });
            }
            if let Some(m) = index.migrations.iter().find(|m| m.loc.file == src.file) {
                return Some(Found {
                    text: m.statements.join("\n"),
                    row: None,
                });
            }
            file
        }
    }
}

fn commit_text(message: &str, files: &[String]) -> String {
    format!("{message}\n\n{}", files.join("\n"))
}

fn read_payload(data_dir: &Path, sub: &Sub) -> Option<IndexJson> {
    let path = sub.payload_path.as_ref().filter(|_| !sub.payload_pruned)?;
    let file = data_dir.join(path).join("index.json.gz");
    let mut json = String::new();
    flate2::read::GzDecoder::new(std::fs::File::open(file).ok()?)
        .read_to_string(&mut json)
        .ok()?;
    serde_json::from_str(&json).ok()
}

/// A source read from `from` (a line, counted from 1): whole lines that fit the reply cap, and `more` when lines are left.
/// The answer is the JSON of a `SourceLines`: `text`, `meta`, `range` and, when they apply, the knowledge parts, `more`, `truncated`.
pub fn get_source_lines(
    c: &Connection,
    data_dir: &Path,
    src: &Source,
    from: usize,
    call: &Call,
    cap: usize,
) -> Result<Answer<Value>> {
    if from == 0 {
        return Err(crate::auth::HttpError::new(422, "invalid_field:from_line").into());
    }
    let found = match get_source(c, data_dir, src)? {
        Answer::Found(f) => f,
        Answer::Empty(e) => return Ok(Answer::Empty(e)),
    };
    let lines: Vec<&str> = found.text.split('\n').collect();
    let total = lines.len();
    if from > total {
        return Ok(Answer::empty("from_line_past_end"));
    }
    let mut whole = serde_json::to_value(&found)?;
    let Value::Object(map) = &mut whole else {
        unreachable!()
    };
    map.remove("text");
    let meta = map.remove("meta").unwrap_or(Value::Null);
    let parts: Map<String, Value> = std::mem::take(map);
    let head: Map<String, Value> = if from == 1 { parts } else { Map::new() };
    let range_to = |to: usize| json!({ "from_line": from, "to_line": to, "total_lines": total });
    let build =
        |text: String, range: Value, head: &Map<String, Value>, tail: Vec<(&str, Value)>| {
            let mut m = Map::new();
            m.insert("text".into(), Value::String(text));
            m.insert("meta".into(), meta.clone());
            m.insert("range".into(), range);
            m.extend(head.clone());
            for (k, v) in tail {
                m.insert(k.into(), v);
            }
            Value::Object(m)
        };
    let whole_text = if from == 1 {
        found.text.clone()
    } else {
        lines[from - 1..].join("\n")
    };
    let all = build(whole_text, range_to(total), &head, Vec::new());
    if bytes_of(&all) <= cap {
        return Ok(Answer::Found(all));
    }

    // The knowledge parts (status, versions) may take at most half the cap, so lines always get room.
    let (shrunk, cut) = shrink(&json!({ "head": head }), cap / 2);
    let head: Map<String, Value> = shrunk["head"].as_object().cloned().unwrap_or_default();
    let next = |to: usize| more_for(call, to + 1);
    let shell = build(
        String::new(),
        range_to(total),
        &head,
        vec![("more", next(total)), ("truncated", Value::Bool(true))],
    );
    // A head that alone passes the cap leaves no room (never less than 0, or the trim loop below could not end).
    let room = cap.saturating_sub(bytes_of(&shell));
    let json_bytes = |s: &str| bytes_of(&Value::String(s.to_string())) - 2;

    let (mut used, mut count) = (0usize, 0usize);
    while from - 1 + count < total {
        let cost = json_bytes(lines[from - 1 + count]) + if count > 0 { 2 } else { 0 };
        if used + cost > room {
            break;
        }
        used += cost;
        count += 1;
    }
    let mut cut = cut;
    let text: String;
    if count == 0 {
        count = 1;
        cut = true;
        let mut t = cut_text(lines[from - 1], room);
        while json_bytes(&t) > room {
            let over = json_bytes(&t) - room;
            t = cut_text(&t, t.len().saturating_sub(over));
        }
        text = t;
    } else {
        text = lines[from - 1..from - 1 + count].join("\n");
    }
    let to = from - 1 + count;
    let mut tail: Vec<(&str, Value)> = Vec::new();
    if to < total {
        tail.push(("more", next(to)));
    }
    if cut {
        tail.push(("truncated", Value::Bool(true)));
    }
    Ok(Answer::Found(build(text, range_to(to), &head, tail)))
}

pub const DEFAULT_CAP: usize = MAX_REPLY_BYTES;
