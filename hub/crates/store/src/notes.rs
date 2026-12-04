//! Work notes (src/notes.ts): `note.md` (six titled sections, or the file list of an automatic note without sections), one `note`
//! chunk and the structured references. Secrets are redacted line by line (sections) or dropped (ref values).
use crate::auth::{require_role, HttpError, Role, User};
use crate::feature_scope::feature_vocab;
use crate::queries::common::find_project;
use crate::submit::{store_submission_with, NewSubmission, PendingChunk};
use crate::Store;
use anyhow::Result;
use ctxhub_core::features::codes_in;
use ctxhub_core::secrets::{redact_lines, scan_secrets};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteRefs {
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub symbols: Vec<String>,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub tickets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteSections {
    pub doing: String,
    pub done: String,
    pub decisions: String,
    pub abandoned: String,
    pub pointers: String,
    pub next: String,
}

/// The six sections in the order they are written, with their titles.
pub const SECTION_TITLES: [(&str, &str); 6] = [
    ("doing", "Đang làm dở"),
    ("done", "Đã xong"),
    ("decisions", "Quyết định và lý do"),
    ("abandoned", "Đã thử rồi bỏ"),
    ("pointers", "Chỗ cần biết"),
    ("next", "Bước tiếp theo"),
];

/// Limit on the six sections together, in characters (code points) before redaction.
pub const MAX_PROSE_CHARS: usize = 2000;
const EMPTY_SECTION: &str = "(không có)";
const AUTO_FILES_TITLE: &str = "File đã sửa";
/// `note_refs.kind` for each `NoteRefs` field.
const REF_KINDS: [&str; 4] = ["file", "symbol", "feature", "ticket"];
const REF_FIELDS: [&str; 4] = ["files", "symbols", "features", "tickets"];

pub(crate) fn missing(name: &str) -> anyhow::Error {
    HttpError::new(422, format!("missing_field:{name}")).into()
}

pub(crate) fn invalid(name: &str) -> anyhow::Error {
    HttpError::new(422, format!("invalid_field:{name}")).into()
}

pub const AGENT_MAX_CHARS: usize = 40;

/// The optional `agent` of a note or a knowledge item: absent, or a short lower-case name (`^[a-z0-9][a-z0-9-]{0,39}$`).
pub fn agent_field(o: &Map<String, Value>) -> Result<Option<String>> {
    match o.get("agent") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let ok = !s.is_empty()
                && s.chars().count() <= AGENT_MAX_CHARS
                && s.chars().enumerate().all(|(i, c)| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || (i > 0 && c == '-')
                });
            if ok {
                Ok(Some(s.clone()))
            } else {
                Err(invalid("agent"))
            }
        }
        Some(_) => Err(invalid("agent")),
    }
}

fn string_field(o: &Map<String, Value>, name: &str, path: &str) -> Result<String> {
    match o.get(name) {
        Some(Value::String(s)) => Ok(s.clone()),
        _ => Err(missing(path)),
    }
}

fn string_list(o: &Map<String, Value>, name: &str) -> Result<Vec<String>> {
    match o.get(name) {
        None => Ok(Vec::new()),
        Some(Value::Array(a)) => a
            .iter()
            .map(|x| {
                x.as_str()
                    .map(str::to_string)
                    .ok_or_else(|| missing(&format!("refs.{name}")))
            })
            .collect(),
        Some(_) => Err(missing(&format!("refs.{name}"))),
    }
}

struct Checked {
    project: String,
    repo: String,
    branch: String,
    commit: String,
    session_id: String,
    auto: bool,
    dirty: bool,
    refs: NoteRefs,
    sections: Option<NoteSections>,
    agent: Option<String>,
}

/// Checks the shape of `raw` (it comes from HTTP JSON); `refs` arrays default to empty.
fn validate(raw: &Value) -> Result<Checked> {
    let empty = Map::new();
    let n = raw.as_object().unwrap_or(&empty);
    let flag = |name: &str| match n.get(name) {
        Some(Value::Bool(b)) => Ok(*b),
        _ => Err(missing(name)),
    };
    let project = string_field(n, "project", "project")?;
    let repo = string_field(n, "repo", "repo")?;
    let branch = string_field(n, "branch", "branch")?;
    let commit = string_field(n, "commit", "commit")?;
    let session_id = string_field(n, "session_id", "session_id")?;
    let auto = flag("auto")?;
    let dirty = flag("dirty")?;
    let raw_refs = match n.get("refs") {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(v) => v.clone(),
    };
    let Value::Object(refs_obj) = &raw_refs else {
        return Err(missing("refs"));
    };
    let list = |i: usize| string_list(refs_obj, REF_FIELDS[i]);
    let refs = NoteRefs {
        files: list(0)?,
        symbols: list(1)?,
        features: list(2)?,
        tickets: list(3)?,
    };
    let sections = match n.get("sections") {
        None | Some(Value::Null) if auto => None,
        None | Some(Value::Null) => return Err(missing("sections")),
        Some(Value::Object(s)) => {
            let get = |k: &str| string_field(s, k, &format!("sections.{k}"));
            Some(NoteSections {
                doing: get("doing")?,
                done: get("done")?,
                decisions: get("decisions")?,
                abandoned: get("abandoned")?,
                pointers: get("pointers")?,
                next: get("next")?,
            })
        }
        Some(_) => return Err(missing("sections")),
    };
    let agent = agent_field(n)?;
    Ok(Checked {
        project,
        repo,
        branch,
        commit,
        session_id,
        auto,
        dirty,
        refs,
        sections,
        agent,
    })
}

pub fn redaction_marker(rule: &str) -> String {
    format!("[ctxhub: redacted {rule}]")
}

/// Drops the ref values that are themselves secrets.
pub(crate) fn clean_refs(values: &[String]) -> Vec<String> {
    values
        .iter()
        .filter(|v| scan_secrets(v).is_empty())
        .cloned()
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestedNote {
    pub id: i64,
    /// Redacted section lines.
    pub redacted: usize,
    /// Codes in `refs.features` that no index in the note's scope has: kept on the note, but the caller is told.
    pub unknown_features: Vec<String>,
}

/// Repo paths written in a text (`hub/crates/plugin/src/install/codex.rs`, in backticks or not): a token with a `/`
/// and a file extension, without a scheme.
fn paths_in(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                '`' | '"' | '\'' | '(' | ')' | '[' | ']' | '<' | '>' | ','
            )
    }) {
        let t = raw
            .trim_end_matches(['.', ':', ';'])
            .trim_start_matches("./");
        // `file.rs:42` names the file
        let t = t.split(':').next().unwrap_or(t);
        let name = t.rsplit('/').next().unwrap_or(t);
        if t.contains('/')
            && !raw.contains("://")
            && name.contains('.')
            && !name.starts_with('.')
            && !out.iter().any(|x| x == t)
        {
            out.push(t.to_string());
        }
    }
    out
}

/// Stores a work note: `note.md`, one `note` chunk and the structured references. `redacted` counts the redacted section lines.
/// `input` is the JSON of a `WorkNoteInput` (project, repo, branch, commit, session_id, auto, dirty, refs, sections, agent).
/// Role: dev or admin.
pub fn ingest_work_note(
    store: &Store,
    data_dir: &Path,
    user: &User,
    input: &Value,
) -> Result<IngestedNote> {
    require_role(user, &[Role::Dev, Role::Admin])?;
    let note = validate(input)?;
    let project_id = store
        .read(|c| Ok(find_project(c, &note.project)?.map(|p| p.id)))?
        .ok_or_else(|| HttpError::new(404, "project_not_found"))?;
    // the features of the note's repo; a note without a repo takes its project's features
    let repo_scope = (!note.repo.is_empty()).then_some(note.repo.as_str());
    let vocab = store.read(|c| feature_vocab(c, Some(project_id), repo_scope))?;

    let mut redacted = 0;
    let mut sections: Option<NoteSections> = None;
    if let Some(s) = &note.sections {
        let all = [
            &s.doing,
            &s.done,
            &s.decisions,
            &s.abandoned,
            &s.pointers,
            &s.next,
        ];
        if all.iter().map(|t| t.chars().count()).sum::<usize>() > MAX_PROSE_CHARS {
            return Err(HttpError::new(422, "note_too_long").into());
        }
        let mut out = all.map(|t| {
            let r = redact_lines(t, redaction_marker);
            redacted += r.hits.len();
            r.text
        });
        sections = Some(NoteSections {
            doing: std::mem::take(&mut out[0]),
            done: std::mem::take(&mut out[1]),
            decisions: std::mem::take(&mut out[2]),
            abandoned: std::mem::take(&mut out[3]),
            pointers: std::mem::take(&mut out[4]),
            next: std::mem::take(&mut out[5]),
        });
    }
    let refs = NoteRefs {
        files: clean_refs(&note.refs.files),
        symbols: clean_refs(&note.refs.symbols),
        features: clean_refs(&note.refs.features),
        tickets: clean_refs(&note.refs.tickets),
    };

    let text = match &sections {
        Some(s) => {
            let bodies = [
                &s.doing,
                &s.done,
                &s.decisions,
                &s.abandoned,
                &s.pointers,
                &s.next,
            ];
            SECTION_TITLES
                .iter()
                .zip(bodies)
                .map(|((_, title), body)| {
                    format!(
                        "## {title}\n{}",
                        if body.trim().is_empty() {
                            EMPTY_SECTION
                        } else {
                            body
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join("\n\n")
        }
        None => {
            let list = if refs.files.is_empty() {
                EMPTY_SECTION.to_string()
            } else {
                refs.files
                    .iter()
                    .map(|f| format!("- {f}"))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            format!("## {AUTO_FILES_TITLE}\n{list}")
        }
    };
    // the features of the files the note lists and of the files its text names
    let mut named_files = note.refs.files.clone();
    named_files.extend(paths_in(&text));
    let file_features =
        store.read(|c| features_of_files(c, project_id, repo_scope, &named_files))?;
    let unknown_features: Vec<String> = refs
        .features
        .iter()
        .filter(|f| {
            !vocab
                .iter()
                .any(|(w, code)| w.eq_ignore_ascii_case(f) || code.eq_ignore_ascii_case(f))
        })
        .cloned()
        .collect();
    let mut features: Vec<String> = Vec::new();
    for f in refs
        .features
        .iter()
        .cloned()
        .chain(file_features)
        .chain(codes_in(&text, &vocab))
    {
        if !features.contains(&f) {
            features.push(f);
        }
    }

    let new = NewSubmission {
        project_id,
        kind: "work-note",
        user_id: user.id,
        repo: &note.repo,
        branch: &note.branch,
        commit: &note.commit,
        meta: None,
        files: vec![("note.md", text.as_bytes())],
        chunks: vec![PendingChunk {
            file: "note.md".into(),
            heading: String::new(),
            text: text.clone(),
            features,
            line: 1,
        }],
        origin: "note",
    };
    let id = store_submission_with(store, data_dir, new, |tx, submission_id| {
        tx.execute(
            "INSERT INTO work_notes(submission_id, session_id, auto, dirty, refs_json, sections_json, agent) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                submission_id,
                note.session_id,
                note.auto as i64,
                note.dirty as i64,
                serde_json::to_string(&refs)?,
                sections.as_ref().map(serde_json::to_string).transpose()?,
                note.agent
            ],
        )?;
        let lists = [&refs.files, &refs.symbols, &refs.features, &refs.tickets];
        let mut add = tx.prepare(
            "INSERT INTO note_refs(submission_id, repo, kind, value) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (kind, values) in REF_KINDS.iter().zip(lists) {
            for value in values {
                add.execute(params![submission_id, note.repo, kind, value])?;
            }
        }
        Ok(())
    })?;
    Ok(IngestedNote {
        id,
        redacted,
        unknown_features,
    })
}

/// The features the indexes of the repo (or, without one, of the project) put the given files in, in order of the files.
fn features_of_files(
    c: &rusqlite::Connection,
    project_id: i64,
    repo: Option<&str>,
    files: &[String],
) -> Result<Vec<String>> {
    let (from, to) = match repo {
        Some(r) => (format!("{project_id}|{r}|"), format!("{project_id}|{r}}}")),
        None => (format!("{project_id}|"), format!("{project_id}}}")),
    };
    let mut q = c.prepare_cached(
        "SELECT DISTINCT feature FROM node WHERE rsk >= ?1 AND rsk < ?2 AND file = ?3 AND feature IS NOT NULL AND feature <> ''
         ORDER BY feature",
    )?;
    let mut out: Vec<String> = Vec::new();
    for f in files {
        for code in q.query_map(rusqlite::params![from, to, f], |r| r.get::<_, String>(0))? {
            let code = code?;
            if !out.contains(&code) {
                out.push(code);
            }
        }
    }
    Ok(out)
}
