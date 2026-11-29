//! Knowledge items (src/knowledge.ts): decisions, conventions, facts and guides that dev or admin write straight into the hub, one
//! row per version, with no review. The same key in the same scope (a repo, or the whole project) makes the next version and the
//! older ones stay readable.
use crate::auth::{require_role, HttpError, Role, User};
use crate::ingest::{add_chunk, rsk_of, NewChunk};
use crate::notes::{agent_field, invalid, missing, redaction_marker};
use crate::queries::common::{find_project, RepoState, Source, SourceKind, Stale};
use crate::submit::{discard_payload, store_submission_in, NewSubmission, PendingChunk};
use crate::Store;
use anyhow::Result;
use ctxhub_core::secrets::{redact_lines, scan_secrets};
use ctxhub_core::text::fold_text;
use rusqlite::types::Value as Sql;
use rusqlite::{
    params, params_from_iter, Connection, OptionalExtension, Transaction, TransactionBehavior,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

pub const KNOWLEDGE_KINDS: [&str; 4] = ["decision", "convention", "fact", "guide"];
pub const MAX_TITLE_CHARS: usize = 200;
pub const MAX_BODY_CHARS: usize = 2000;
pub const MAX_KEY_CHARS: usize = 64;
pub const MAX_REFS: usize = 50;
pub const MAX_REF_CHARS: usize = 300;
/// `submissions.repo` and `note_refs.repo` of an item that belongs to the whole project.
pub const PROJECT_SCOPE: &str = "";
/// Items shown in a repo's state.
const MAX_STATE_LINES: usize = 5;
const FIRST_LINE_CHARS: usize = 200;
/// Items listed for one file: the newest first, and only as many as the staleness scan is worth running for.
const MAX_FILE_LINES: usize = 5;
const MAX_AVOID_LINES: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeRefs {
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub tickets: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct KnowledgeView {
    pub key: String,
    pub kind: String,
    pub title: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    pub version: i64,
    pub updated_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    pub refs: KnowledgeRefs,
    pub source: Source,
}

#[derive(Debug, Clone, Serialize)]
pub struct KnowledgeVersion {
    pub version: i64,
    pub updated_at: String,
    pub title: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// The current version of an item and every version, oldest first.
#[derive(Debug, Clone, Serialize)]
pub struct KnowledgeItem {
    #[serde(flatten)]
    pub view: KnowledgeView,
    pub versions: Vec<KnowledgeVersion>,
}

/// One line of a repo's state: what the item is called and where to read it, never its body.
#[derive(Debug, Clone, Serialize)]
pub struct KnowledgeLine {
    pub key: String,
    pub kind: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    pub updated_at: String,
    pub source: Source,
}

#[derive(Debug, Clone, Serialize)]
pub struct KnowledgeFileLine {
    #[serde(flatten)]
    pub line: KnowledgeLine,
    pub first_line: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<Stale>,
}

/// A knowledge item matched by a recall. `stale` runs the commit scan, so a caller calls it only for the items it returns.
#[derive(Debug, Clone)]
pub struct RecalledKnowledge {
    pub line: KnowledgeLine,
    pub body: String,
    row: ItemRow,
}

impl RecalledKnowledge {
    pub fn files(&self) -> Vec<String> {
        file_refs(&self.row)
    }

    pub fn stale(&self, c: &Connection, state: Option<&RepoState>) -> Result<Option<Stale>> {
        stale_of(c, state, &self.row)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Put {
    pub key: String,
    pub version: i64,
    pub created: bool,
}

fn key_ok(s: &str) -> bool {
    let n = s.chars().count();
    (1..=MAX_KEY_CHARS).contains(&n)
        && s.chars()
            .enumerate()
            .all(|(i, c)| c.is_ascii_lowercase() || c.is_ascii_digit() || (i > 0 && c == '-'))
}

fn text_field(o: &Map<String, Value>, name: &str, max: usize) -> Result<String> {
    let Some(Value::String(v)) = o.get(name) else {
        return Err(missing(name));
    };
    if v.trim().is_empty() || v.chars().count() > max {
        return Err(invalid(name));
    }
    Ok(v.clone())
}

fn optional_key(o: &Map<String, Value>, name: &str) -> Result<Option<String>> {
    match o.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if key_ok(s) => Ok(Some(s.clone())),
        Some(_) => Err(invalid(name)),
    }
}

/// One refs list: strings only; empty entries and repeats dropped; too many or too long is refused.
fn ref_list(refs: &Map<String, Value>, name: &str) -> Result<Vec<String>> {
    let bad = || invalid(&format!("refs.{name}"));
    let list = match refs.get(name) {
        None => return Ok(Vec::new()),
        Some(Value::Array(a)) => a,
        Some(_) => return Err(bad()),
    };
    let mut values: Vec<String> = Vec::new();
    for x in list {
        let Value::String(s) = x else {
            return Err(bad());
        };
        let s = s.trim();
        if !s.is_empty() && !values.iter().any(|v| v == s) {
            values.push(s.to_string());
        }
    }
    if values.len() > MAX_REFS || values.iter().any(|v| v.chars().count() > MAX_REF_CHARS) {
        return Err(bad());
    }
    Ok(values)
}

struct Checked {
    project: String,
    kind: String,
    title: String,
    body: String,
    repo: Option<String>,
    key: Option<String>,
    supersedes: Option<String>,
    status: Option<String>,
    refs: KnowledgeRefs,
    agent: Option<String>,
}

/// Checks the shape of `raw` (it comes from HTTP or MCP JSON); nothing here reads the database.
fn validate(raw: &Value) -> Result<Checked> {
    let empty = Map::new();
    let n = raw.as_object().unwrap_or(&empty);
    let Some(Value::String(project)) = n.get("project") else {
        return Err(missing("project"));
    };
    let Some(Value::String(kind)) = n.get("kind") else {
        return Err(missing("kind"));
    };
    if !KNOWLEDGE_KINDS.contains(&kind.as_str()) {
        return Err(invalid("kind"));
    }
    let title = text_field(n, "title", MAX_TITLE_CHARS)?;
    let body = text_field(n, "body", MAX_BODY_CHARS)?;
    let repo = match n.get("repo") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(_) => return Err(invalid("repo")),
    };
    let key = optional_key(n, "key")?;
    let supersedes = optional_key(n, "supersedes")?;
    let status = match n.get("status") {
        None => None,
        Some(Value::String(s)) if ["active", "retired", "rejected"].contains(&s.as_str()) => {
            Some(s.clone())
        }
        Some(_) => return Err(invalid("status")),
    };
    if supersedes.is_some() && status.as_deref().is_some_and(|s| s != "active") {
        return Err(invalid("status"));
    }
    let raw_refs = match n.get("refs") {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(v) => v.clone(),
    };
    let Value::Object(refs_obj) = &raw_refs else {
        return Err(invalid("refs"));
    };
    let refs = KnowledgeRefs {
        files: ref_list(refs_obj, "files")?,
        features: ref_list(refs_obj, "features")?,
        tickets: ref_list(refs_obj, "tickets")?,
    };
    let agent = agent_field(n)?;
    Ok(Checked {
        project: project.clone(),
        kind: kind.clone(),
        title,
        body,
        repo,
        key,
        supersedes,
        status,
        refs,
        agent,
    })
}

/// True when redaction left nothing of the title but placeholders: a secret must not become an item's name or key.
fn is_only_redaction(title: &str) -> bool {
    title
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .all(|l| {
            l.strip_prefix("[ctxhub: redacted ")
                .and_then(|r| r.strip_suffix(']'))
                .is_some_and(|rule| !rule.contains(']'))
        })
}

/// A key from a title: no Vietnamese marks, lower case, runs of other characters as one dash, at most 64 characters.
pub fn derive_key(title: &str) -> String {
    let mut out = String::new();
    for c in fold_text(title).chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_start_matches('-');
    let cut: String = out.chars().take(MAX_KEY_CHARS).collect();
    cut.trim_end_matches('-').to_string()
}

pub(crate) fn repo_enrolled(c: &Connection, project: &str, repo: &str) -> Result<bool> {
    Ok(c.query_row(
        "SELECT 1 FROM repos r JOIN projects p ON p.id = r.project_id WHERE p.slug = ?1 AND r.name = ?2",
        params![project, repo],
        |_| Ok(()),
    )
    .optional()?
    .is_some())
}

struct Latest {
    version: i64,
    title: String,
    status: String,
    superseded_by: Option<String>,
}

fn latest_of(c: &Connection, project_id: i64, scope: &str, key: &str) -> Result<Option<Latest>> {
    Ok(c.query_row(
        "SELECT version, title, status, superseded_by FROM knowledge WHERE project_id = ?1 AND repo = ?2 AND key = ?3 ORDER BY version DESC LIMIT 1",
        params![project_id, scope, key],
        |r| Ok(Latest { version: r.get(0)?, title: r.get(1)?, status: r.get(2)?, superseded_by: r.get(3)? }),
    )
    .optional()?)
}

/// Writes one version of a knowledge item, with no review. `input` is the JSON of a `KnowledgeInput` (project, repo, key, kind, title,
/// body, refs, supersedes, status, agent). `title` and every body line are redacted before anything is stored. Row, `note_refs` and
/// payload file are written in one transaction, so a refused write leaves nothing. Role: dev or admin.
pub fn put_knowledge(
    store: &Store,
    data_dir: &Path,
    user: &User,
    input: &Value,
    source_session: Option<i64>,
) -> Result<Put> {
    let mut created: Option<PathBuf> = None;
    let result = store.write(|c| {
        let tx = c.transaction()?;
        let put = put_knowledge_in(&tx, data_dir, user, input, source_session, &mut created)?;
        tx.commit()?;
        Ok(put)
    });
    if result.is_err() {
        discard_payload(created);
    }
    result
}

/// `put_knowledge` inside the caller's transaction; the payload directory it makes is left in `created` for the caller to remove
/// when the transaction does not commit.
pub fn put_knowledge_in(
    tx: &Transaction,
    data_dir: &Path,
    user: &User,
    input: &Value,
    source_session: Option<i64>,
    created: &mut Option<PathBuf>,
) -> Result<Put> {
    require_role(user, &[Role::Dev, Role::Admin])?;
    let k = validate(input)?;
    let project =
        find_project(tx, &k.project)?.ok_or_else(|| HttpError::new(404, "project_not_found"))?;
    if let Some(repo) = &k.repo {
        if !repo_enrolled(tx, &k.project, repo)? {
            return Err(invalid("repo"));
        }
    }
    let title = redact_lines(&k.title, redaction_marker).text;
    let body = redact_lines(&k.body, redaction_marker).text;
    if is_only_redaction(&title) {
        return Err(invalid("title"));
    }
    let derived = k.key.is_none();
    let key = k.key.clone().unwrap_or_else(|| derive_key(&title));
    if !key_ok(&key) {
        return Err(invalid("key"));
    }
    if k.supersedes.as_deref() == Some(key.as_str()) {
        return Err(invalid("supersedes"));
    }
    let scope = k.repo.clone().unwrap_or_else(|| PROJECT_SCOPE.to_string());
    let clean = |v: &[String]| -> Vec<String> {
        v.iter()
            .filter(|x| scan_secrets(x).is_empty())
            .cloned()
            .collect()
    };
    let refs = KnowledgeRefs {
        files: clean(&k.refs.files),
        features: clean(&k.refs.features),
        tickets: clean(&k.refs.tickets),
    };

    // The payload is one file and the searchable text is the current version only; `features` stays empty so feature lookups never
    // list an item as a document.
    let payload = format!("# {title}\n\n{body}\n");
    let new = NewSubmission {
        project_id: project.id,
        kind: "knowledge",
        user_id: user.id,
        repo: &scope,
        branch: "",
        commit: "",
        meta: Some(json!({ "key": key, "kind": k.kind })),
        files: vec![("knowledge.md", payload.as_bytes())],
        chunks: vec![PendingChunk {
            file: key.clone(),
            heading: title.clone(),
            text: body.clone(),
            features: Vec::new(),
            line: 1,
        }],
        origin: "knowledge",
    };
    let mut version = 0;
    store_submission_in(tx, data_dir, &new, created, |tx, submission_id| {
        // The version is read inside the transaction, after the submission insert took the write lock.
        let latest = latest_of(tx, project.id, &scope, &key)?;
        // A key made from the title may only rewrite the item that has this very title; a collision is not a rewrite.
        if derived && latest.as_ref().is_some_and(|l| l.title != title) {
            return Err(HttpError::new(409, "key_exists").into());
        }
        version = latest.as_ref().map_or(0, |l| l.version) + 1;
        // A rewrite keeps the item's status unless one is given; "active" brings a retired or replaced item back. A submission
        // that supersedes another item is the replacement: it is written active (validate refuses it with a non-active status).
        let status = k.status.clone().unwrap_or_else(|| {
            if k.supersedes.is_some() {
                "active".into()
            } else {
                latest
                    .as_ref()
                    .map_or("active".into(), |l| l.status.clone())
            }
        });
        let superseded_by = if status == "superseded" {
            latest.as_ref().and_then(|l| l.superseded_by.clone())
        } else {
            None
        };
        // Features whose name changes: those the item named before, those the replaced item named, and those it names now.
        let mut affected = latest_feature_refs(tx, project.id, &scope, &key)?;
        if let Some(old) = &k.supersedes {
            affected.extend(latest_feature_refs(tx, project.id, &scope, old)?);
        }
        affected.extend(refs.features.iter().cloned());
        drop_item_chunks(tx, project.id, &scope, &key, Some(submission_id))?;
        if let Some(old) = &k.supersedes {
            supersede(tx, project.id, &scope, old, &key)?;
        }
        tx.execute(
            "INSERT INTO knowledge(submission_id, project_id, repo, key, version, kind, title, body, status, superseded_by, agent, refs_json, source_session)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![submission_id, project.id, scope, key, version, k.kind, title, body, status, superseded_by, k.agent, serde_json::to_string(&refs)?, source_session],
        )?;
        let mut add = tx.prepare(
            "INSERT INTO note_refs(submission_id, repo, kind, value) VALUES (?1, ?2, ?3, ?4)",
        )?;
        for (kind, values) in [
            ("file", &refs.files),
            ("feature", &refs.features),
            ("ticket", &refs.tickets),
        ] {
            for value in values {
                add.execute(params![submission_id, scope, kind, value])?;
            }
        }
        affected.sort();
        affected.dedup();
        if !affected.is_empty() {
            crate::feature_search::rebuild_feature_search(tx, project.id, Some(&affected))?;
        }
        Ok(())
    })?;
    Ok(Put {
        key,
        version,
        created: version == 1,
    })
}

/// Newest versions with no search chunk; `?1` is a project id, `?2` a scope and `?3` a key, all NULL for every item. An item's chunk is
/// the `knowledge` chunk of its scope (`rsk` = `<project>|<scope>|`) named by its key, brought by the submission of the version. The migration of a
/// Bun hub copies the chunks without a submission; those orphans do not count (search joins on the submission), so the backfill replaces
/// them (see `add_missing`). The lookup carries `origin = 'knowledge'` so it can use the partial index
/// `idx_chunk_knowledge` (see `init_schema`): a scan of `chunk` per item would cost items x chunks on every open.
pub const KNOWLEDGE_GAP_SQL: &str = "SELECT k.submission_id, k.project_id, k.repo, k.key, k.title, k.body FROM knowledge k
  WHERE (?1 IS NULL OR (k.project_id = ?1 AND k.repo = ?2 AND k.key = ?3))
    AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key)
    AND NOT EXISTS (SELECT 1 FROM chunk c WHERE c.origin = 'knowledge' AND c.rsk = k.project_id || '|' || k.repo || '|' AND c.file = k.key AND c.submission_id = k.submission_id)";

/// One item (project id, scope, key) whose search chunk is checked.
pub struct OneItem<'a> {
    pub project_id: i64,
    pub scope: &'a str,
    pub key: &'a str,
}

type Gap = (i64, i64, String, String, String, String);

fn gaps(c: &Connection, only: Option<&OneItem>) -> Result<Vec<Gap>> {
    let mut q = c.prepare(KNOWLEDGE_GAP_SQL)?;
    let rows = q.query_map(
        params![
            only.map(|o| o.project_id),
            only.map(|o| o.scope),
            only.map(|o| o.key)
        ],
        |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        },
    )?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn add_missing(c: &Connection, only: Option<&OneItem>) -> Result<()> {
    for (submission_id, project_id, repo, key, title, body) in gaps(c, only)? {
        let rsk = rsk_of(project_id, &repo, "");
        drop_item_chunks(c, project_id, &repo, &key, Some(submission_id))?; // an orphan without a submission goes: no duplicate
        add_chunk(
            c,
            &rsk,
            submission_id,
            &NewChunk {
                file: &key,
                heading: &title,
                text: &body,
                features: &[],
                line: 1,
            },
            "knowledge",
        )?;
    }
    Ok(())
}

/// Gives the newest version of each item (all of them, or only `only`) the search chunk it lacks: items stored before chunks were
/// written, and the version left newest when a newer one is deleted. Touches only `chunk` and `chunk_fts`; running it again finds
/// nothing to add.
pub fn ensure_knowledge_chunks(c: &mut Connection, only: Option<&OneItem>) -> Result<()> {
    if gaps(c, only)?.is_empty() {
        return Ok(()); // the usual case, with no write lock taken
    }
    // Read again under the write lock: another process opening the database now may have filled the gap already.
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    add_missing(&tx, only)?;
    tx.commit()?;
    Ok(())
}

/// `ensure_knowledge_chunks` for one item inside the caller's transaction.
pub fn ensure_knowledge_chunks_in(tx: &Transaction, only: &OneItem) -> Result<()> {
    add_missing(tx, Some(only))
}

/// Feature codes the newest version of an item references, as written (empty when there is no such item).
pub fn latest_feature_refs(
    c: &Connection,
    project_id: i64,
    scope: &str,
    key: &str,
) -> Result<Vec<String>> {
    let row: Option<String> = c
        .query_row(
            "SELECT refs_json FROM knowledge WHERE project_id = ?1 AND repo = ?2 AND key = ?3 ORDER BY version DESC LIMIT 1",
            params![project_id, scope, key],
            |r| r.get(0),
        )
        .optional()?;
    Ok(row
        .and_then(|j| serde_json::from_str::<KnowledgeRefs>(&j).ok())
        .map(|r| r.features)
        .unwrap_or_default())
}

/// Removes the search chunks of an item (`rsk` of its scope, `file` its key), except the one that submission `keep` brought, so only
/// the version about to be written can match.
pub fn drop_item_chunks(
    c: &Connection,
    project_id: i64,
    scope: &str,
    key: &str,
    keep: Option<i64>,
) -> Result<()> {
    let ours = "SELECT id FROM chunk WHERE origin = 'knowledge' AND rsk = ?1 AND file = ?2 AND (?3 IS NULL OR submission_id IS NOT ?3)";
    let rsk = rsk_of(project_id, scope, "");
    c.execute(
        &format!("DELETE FROM chunk_fts WHERE rowid IN ({ours})"),
        params![rsk, key, keep],
    )?;
    c.execute(
        &format!("DELETE FROM chunk WHERE id IN ({ours})"),
        params![rsk, key, keep],
    )?;
    Ok(())
}

/// Marks the current version of `old` as replaced by `new`; an item that is already retired or replaced keeps its state.
fn supersede(c: &Connection, project_id: i64, scope: &str, old: &str, new: &str) -> Result<()> {
    let current: Option<(i64, String)> = c
        .query_row(
            "SELECT submission_id, status FROM knowledge WHERE project_id = ?1 AND repo = ?2 AND key = ?3 ORDER BY version DESC LIMIT 1",
            params![project_id, scope, old],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((submission_id, status)) = current else {
        return Err(invalid("supersedes"));
    };
    if status == "active" {
        c.execute("UPDATE knowledge SET status = 'superseded', superseded_by = ?1 WHERE submission_id = ?2", params![new, submission_id])?;
    }
    Ok(())
}

/// The current version of an item and the list of all its versions, oldest first; None when there is no such key in that scope.
pub fn get_knowledge(
    c: &Connection,
    project: &str,
    repo: Option<&str>,
    key: &str,
) -> Result<Option<KnowledgeItem>> {
    match find_project(c, project)? {
        Some(p) => read_knowledge(c, p.id, repo.unwrap_or(PROJECT_SCOPE), key),
        None => Ok(None),
    }
}

/// `get_knowledge` for a project id and a scope (`""` = the project itself).
pub fn read_knowledge(
    c: &Connection,
    project_id: i64,
    scope: &str,
    key: &str,
) -> Result<Option<KnowledgeItem>> {
    let repo = (scope != PROJECT_SCOPE).then(|| scope.to_string());
    let mut q = c.prepare(
        "SELECT k.submission_id, k.version, k.kind, k.title, k.body, k.status, k.superseded_by, k.agent, k.refs_json, s.created_at
         FROM knowledge k JOIN submissions s ON s.id = k.submission_id
         WHERE k.project_id = ?1 AND k.repo = ?2 AND k.key = ?3 ORDER BY k.version",
    )?;
    type Row = (
        i64,
        i64,
        String,
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        String,
    );
    let rows: Vec<Row> = q
        .query_map(params![project_id, scope, key], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
                r.get(8)?,
                r.get(9)?,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let Some(latest) = rows.last() else {
        return Ok(None);
    };
    let refs: KnowledgeRefs = serde_json::from_str(&latest.8).unwrap_or_default();
    let view = KnowledgeView {
        key: key.to_string(),
        kind: latest.2.clone(),
        title: latest.3.clone(),
        body: latest.4.clone(),
        repo: repo.clone(),
        status: latest.5.clone(),
        superseded_by: latest.6.clone().filter(|s| !s.is_empty()),
        version: latest.1,
        updated_at: latest.9.clone(),
        agent: latest.7.clone().filter(|s| !s.is_empty()),
        refs,
        source: Source {
            submission_id: latest.0,
            repo,
            branch: None,
            commit: None,
            file: key.to_string(),
            line: None,
            end_line: None,
            kind: SourceKind::Knowledge,
        },
    };
    let versions = rows
        .iter()
        .map(|r| KnowledgeVersion {
            version: r.1,
            updated_at: r.9.clone(),
            title: r.3.clone(),
            body: r.4.clone(),
            agent: r.7.clone().filter(|s| !s.is_empty()),
        })
        .collect();
    Ok(Some(KnowledgeItem { view, versions }))
}

#[derive(Debug, Clone)]
struct ItemRow {
    submission_id: i64,
    repo: String,
    key: String,
    kind: String,
    title: String,
    body: String,
    refs_json: String,
    created_at: String,
}

/// The items a repo sees: the newest version of each key, in `status` (a constant of this module, never user input), whose scope is
/// the repo or the project. Repo items come before project items, newest first. `?1` is the project id and `?2` the repo; `where_sql`
/// adds conditions (it may use `?3` and on) and `tail` follows the ordering.
fn items_with_status(
    c: &Connection,
    status: &str,
    project_id: i64,
    repo: &str,
    where_sql: &str,
    tail: &str,
    extra: Vec<Sql>,
) -> Result<Vec<ItemRow>> {
    let mut q = c.prepare(&format!(
        "SELECT k.submission_id, k.repo, k.key, k.kind, k.title, k.body, k.refs_json, s.created_at
         FROM knowledge k JOIN submissions s ON s.id = k.submission_id
         WHERE k.project_id = ?1 AND k.repo IN (?2, '') AND k.status = '{status}'
           AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key)
           {where_sql}
         ORDER BY k.repo = '', s.created_at DESC, s.id DESC {tail}"
    ))?;
    let mut args: Vec<Sql> = vec![Sql::Integer(project_id), Sql::Text(repo.to_string())];
    args.extend(extra);
    let rows = q.query_map(params_from_iter(args), |r| {
        Ok(ItemRow {
            submission_id: r.get(0)?,
            repo: r.get(1)?,
            key: r.get(2)?,
            kind: r.get(3)?,
            title: r.get(4)?,
            body: r.get(5)?,
            refs_json: r.get(6)?,
            created_at: r.get(7)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn active_items(
    c: &Connection,
    project_id: i64,
    repo: &str,
    where_sql: &str,
    tail: &str,
    extra: Vec<Sql>,
) -> Result<Vec<ItemRow>> {
    items_with_status(c, "active", project_id, repo, where_sql, tail, extra)
}

fn line_of(r: &ItemRow) -> KnowledgeLine {
    let repo = (!r.repo.is_empty()).then(|| r.repo.clone());
    KnowledgeLine {
        key: r.key.clone(),
        kind: r.kind.clone(),
        title: r.title.clone(),
        repo: repo.clone(),
        updated_at: r.created_at.clone(),
        source: Source {
            submission_id: r.submission_id,
            repo,
            branch: None,
            commit: None,
            file: r.key.clone(),
            line: None,
            end_line: None,
            kind: SourceKind::Knowledge,
        },
    }
}

/// The lines of a repo's state: at most five active items, no body.
pub fn knowledge_lines(c: &Connection, project_id: i64, repo: &str) -> Result<Vec<KnowledgeLine>> {
    Ok(active_items(
        c,
        project_id,
        repo,
        "",
        "LIMIT ?3",
        vec![Sql::Integer(MAX_STATE_LINES as i64)],
    )?
    .iter()
    .map(line_of)
    .collect())
}

/// The file refs of an item, from the row already read.
fn file_refs(r: &ItemRow) -> Vec<String> {
    serde_json::from_str::<KnowledgeRefs>(&r.refs_json)
        .map(|x| x.files)
        .unwrap_or_default()
}

/// How far the files of an item have moved since it was written: commits of the repo's index that touched them and are dated after
/// the item. None for an item with no file refs; unknown when the repo has no index or its index holds no commits. One scan of the
/// repo's commits: call it only for items that are returned.
fn stale_of(c: &Connection, state: Option<&RepoState>, r: &ItemRow) -> Result<Option<Stale>> {
    let files = file_refs(r);
    if files.is_empty() {
        return Ok(None);
    }
    let Some(state) = state else {
        return Ok(Some(Stale::Unknown { unknown: true }));
    };
    let (total, later): (i64, i64) = c.query_row(
        &format!(
            "SELECT count(*), coalesce(sum(julianday(json_extract(n.attrs, '$.date')) > julianday(?2)
               AND EXISTS (SELECT 1 FROM json_each(json_extract(n.attrs, '$.files')) WHERE value IN (SELECT value FROM json_each(?3)))), 0)
             FROM node n WHERE n.kind = 'commit' AND {} AND n.rsk = ?1",
            crate::queries::common::INDEX_NODE
        ),
        params![state.rsk, r.created_at, serde_json::to_string(&files)?],
        |x| Ok((x.get(0)?, x.get(1)?)),
    )?;
    Ok(Some(if total > 0 {
        Stale::Commits {
            commits: later,
            index_commit: state.commit.clone(),
        }
    } else {
        Stale::Unknown { unknown: true }
    }))
}

fn first_line_of(body: &str) -> String {
    let line = body
        .split('\n')
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if line.chars().count() > FIRST_LINE_CHARS {
        format!(
            "{}…",
            line.chars().take(FIRST_LINE_CHARS).collect::<String>()
        )
    } else {
        line.to_string()
    }
}

const FILE_REF_FILTER: &str = "AND k.submission_id IN (SELECT submission_id FROM note_refs WHERE repo IN (?2, '') AND kind = 'file' AND value = ?3)";

/// The newest five active items of the repo and its project that name `path` among their file refs. `state` is the repo's index, if any.
pub fn knowledge_for_file(
    c: &Connection,
    project_id: i64,
    repo: &str,
    path: &str,
    state: Option<&RepoState>,
) -> Result<Vec<KnowledgeFileLine>> {
    let rows = active_items(
        c,
        project_id,
        repo,
        FILE_REF_FILTER,
        "LIMIT ?4",
        vec![
            Sql::Text(path.to_string()),
            Sql::Integer(MAX_FILE_LINES as i64),
        ],
    )?;
    rows.iter()
        .map(|r| {
            Ok(KnowledgeFileLine {
                line: line_of(r),
                first_line: first_line_of(&r.body),
                stale: stale_of(c, state, r)?,
            })
        })
        .collect()
}

/// Of the submissions `ids`, the ones that are the newest version of an active item of the repo or its project, with body.
pub fn knowledge_by_submission(
    c: &Connection,
    project_id: i64,
    repo: &str,
    ids: &[i64],
) -> Result<Vec<RecalledKnowledge>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let rows = active_items(
        c,
        project_id,
        repo,
        "AND k.submission_id IN (SELECT value FROM json_each(?3))",
        "",
        vec![Sql::Text(serde_json::to_string(ids)?)],
    )?;
    Ok(rows
        .into_iter()
        .map(|r| RecalledKnowledge {
            line: line_of(&r),
            body: r.body.clone(),
            row: r,
        })
        .collect())
}

/// Rejected items that name `path` (approaches tried and given up), newest first, at most three, titles only: the caller labels them
/// "tránh: …".
pub fn knowledge_rejected_for_file(
    c: &Connection,
    project_id: i64,
    repo: &str,
    path: &str,
) -> Result<Vec<KnowledgeFileLine>> {
    let rows = items_with_status(
        c,
        "rejected",
        project_id,
        repo,
        FILE_REF_FILTER,
        "LIMIT ?4",
        vec![
            Sql::Text(path.to_string()),
            Sql::Integer(MAX_AVOID_LINES as i64),
        ],
    )?;
    Ok(rows
        .iter()
        .map(|r| {
            let mut line = line_of(r);
            line.title = format!("tránh: {}", r.title);
            KnowledgeFileLine {
                line,
                first_line: first_line_of(&r.body),
                stale: None,
            }
        })
        .collect())
}
