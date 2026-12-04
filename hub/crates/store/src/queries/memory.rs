//! What the hub remembers about a repo (src/queries/memory.ts): the state a session starts from (index, notes, knowledge), what is
//! known about one file, the notes that name a symbol, and the items that clearly match a user prompt (recall). Commits, features,
//! files and symbols of the code index are read from the unified graph (`node` rows).
use super::common::{
    code_source, find_project, qualified_of, select_states, sym_row, Answer, Project, RepoState,
    Source, SourceKind, Stale, INDEX_NODE, INDEX_SYMBOL, SYM_COLUMNS,
};
use super::search::SearchKind;
use crate::feature_scope::feature_vocab;
use crate::knowledge::{
    knowledge_by_submission, knowledge_for_file, knowledge_lines, knowledge_rejected_for_file,
    KnowledgeFileLine, KnowledgeLine, RecalledKnowledge,
};
use crate::notes::{NoteRefs, NoteSections};
use anyhow::Result;
use ctxhub_core::features::{codes_in, codes_named};
use ctxhub_core::text::fold_text;
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

#[derive(Debug, Clone, Serialize)]
pub struct NoteView {
    pub id: i64,
    pub session_id: String,
    pub created_at: String,
    pub branch: String,
    pub commit: String,
    pub auto: bool,
    pub dirty: bool,
    pub refs: NoteRefs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sections: Option<NoteSections>,
    pub later_files: Vec<String>,
    pub stale: Stale,
    pub source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IndexInfo {
    pub commit: String,
    pub submitted_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Unwritten {
    pub session_id: String,
    pub created_at: String,
    pub files: Vec<String>,
    pub source: Source,
}

#[derive(Debug, Clone, Serialize)]
pub struct RepoStateView {
    pub project: String,
    pub repo: String,
    pub branch: String,
    pub index: Option<IndexInfo>,
    pub notes: Vec<NoteView>,
    /// Active knowledge items of the repo and its project, at most five, titles only.
    pub knowledge: Vec<KnowledgeLine>,
    pub unwritten: Vec<Unwritten>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileCommit {
    pub hash: String,
    pub date: String,
    pub author: String,
    pub message: String,
    pub source: Source,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileSymbol {
    pub name: String,
    pub kind: String,
    pub line: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileView {
    pub path: String,
    pub notes: Vec<NoteView>,
    /// Active knowledge items that name the file in their refs, then the rejected ones ("tránh: ...").
    pub knowledge: Vec<KnowledgeFileLine>,
    pub commits: Vec<FileCommit>,
    pub features: Vec<String>,
    pub symbols: Vec<FileSymbol>,
}

#[derive(Debug, Clone, Serialize)]
pub struct RecallRefs {
    pub files: Vec<String>,
}

/// A recalled knowledge item also carries `body`, `item_kind` (decision, convention, ...), `refs.files`, `updated_at` and, when it has
/// file refs, `stale`.
#[derive(Debug, Clone, Serialize)]
pub struct RecallItem {
    pub key: String,
    pub kind: SearchKind,
    pub title: String,
    pub snippet: String,
    pub source: Source,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<NoteView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<Stale>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refs: Option<RecallRefs>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

const MAX_NOTES: usize = 3;
const MAX_UNWRITTEN: usize = 5;
const MAX_FILE_COMMITS: i64 = 10;
const MAX_RECALL: usize = 3;
/// Only this many characters of a prompt are examined.
const PROMPT_CHARS: usize = 2000;
/// Bounds on what one prompt can ask the database for.
const MAX_TOKENS: usize = 60;
const MAX_WORDS: usize = 30;
const SNIPPET_CHARS: usize = 200;
/// Candidate chunks read from the full-text index before the two-word check.
const CANDIDATES: i64 = 100;
/// Most extra spellings of one word searched in the full-text index (see `d_variants`).
const MAX_D_VARIANTS: usize = 4;

/// Words that never make a prompt match by themselves: common Vietnamese (folded, no diacritics) and English function words and
/// filler verbs. Deliberately short; a word missing here only costs a weaker match because an item still needs two different
/// meaningful words.
static STOP_WORDS: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    [
        // Vietnamese
        "anh", "chi", "em", "toi", "minh", "ban", "oi", "nhe", "nha", "chao", "cam", "xin", "vui",
        "long", "va", "la", "cua", "cho", "voi", "trong", "tren", "duoi", "mot", "nhung", "cac",
        "nhieu", "khong", "chua", "co", "duoc", "bi", "boi", "tai", "theo", "ve", "nay", "kia",
        "do", "day", "thi", "ma", "de", "neu", "khi", "cung", "van", "con", "lai", "nua", "roi",
        "da", "dang", "se", "can", "muon", "giup", "lam", "hay", "the", "nao", "gi", "sao", "nhu",
        "tu", "den", "ra", "vao", "len", "xuong", "rat", "hon", "qua", "sua", "them", "xem",
        // English
        "the", "and", "for", "with", "this", "that", "from", "are", "was", "were", "have", "has",
        "had", "not", "but", "you", "your", "can", "could", "should", "would", "will", "please",
        "hello", "thanks", "thank", "how", "what", "why", "when", "where", "which", "who", "there",
        "their", "then", "than", "into", "out", "about", "just", "also", "some", "any", "all",
        "get", "got", "let", "need", "want", "help", "fix", "add", "make", "use", "see",
    ]
    .into_iter()
    .collect()
});

/// The most features a prompt names by plain words for them to count.
const PROMPT_FEATURES: usize = 3;

fn snippet_of(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() > SNIPPET_CHARS {
        format!("{}…", flat.chars().take(SNIPPET_CHARS).collect::<String>())
    } else {
        flat
    }
}

fn note_source(r: &NoteRow) -> Source {
    Source {
        submission_id: r.id,
        repo: Some(r.repo.clone()),
        branch: Some(r.branch.clone()),
        commit: Some(r.commit.clone()),
        file: "note.md".into(),
        line: Some(1),
        end_line: None,
        kind: SourceKind::Note,
    }
}

/// A work-note row with its submission columns.
#[derive(Debug, Clone)]
struct NoteRow {
    id: i64,
    created_at: String,
    repo: String,
    branch: String,
    commit: String,
    session_id: String,
    auto: bool,
    dirty: bool,
    refs_json: String,
    sections_json: Option<String>,
    agent: Option<String>,
}

const NOTE_SELECT: &str = "SELECT s.id, s.created_at, s.repo, s.branch, s.\"commit\", w.session_id, w.auto, w.dirty, w.refs_json, w.sections_json, w.agent
  FROM work_notes w JOIN submissions s ON s.id = w.submission_id";
const NEWEST_FIRST: &str = "ORDER BY s.created_at DESC, s.id DESC";

fn note_row(r: &rusqlite::Row) -> rusqlite::Result<NoteRow> {
    Ok(NoteRow {
        id: r.get(0)?,
        created_at: r.get(1)?,
        repo: r.get(2)?,
        branch: r.get(3)?,
        commit: r.get(4)?,
        session_id: r.get(5)?,
        auto: r.get::<_, i64>(6)? != 0,
        dirty: r.get::<_, i64>(7)? != 0,
        refs_json: r.get(8)?,
        sections_json: r.get(9)?,
        agent: r.get(10)?,
    })
}

fn notes_of_repo(c: &Connection, project: &Project, repo: &str) -> Result<Vec<NoteRow>> {
    let mut q = c.prepare(&format!(
        "{NOTE_SELECT} WHERE s.project_id = ?1 AND s.repo = ?2 {NEWEST_FIRST}"
    ))?;
    let rows = q.query_map(params![project.id, repo], note_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn notes_by_ids(c: &Connection, project: &Project, ids: &[i64]) -> Result<Vec<NoteRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut q = c.prepare(&format!("{NOTE_SELECT} WHERE s.project_id = ?1 AND s.id IN (SELECT value FROM json_each(?2)) {NEWEST_FIRST}"))?;
    let rows = q.query_map(params![project.id, serde_json::to_string(ids)?], note_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn refs_of(r: &NoteRow) -> NoteRefs {
    serde_json::from_str(&r.refs_json).unwrap_or_default()
}

struct IndexedCommits {
    hashes: Vec<String>,
    files: Vec<HashSet<String>>,
}

/// Turns note rows into `NoteView`s. The index a note is compared with is the one repo-state of its repo chosen like every other query
/// (`branch`, else the project's default, else the freshest branch); commits and same-session notes are read once per repo.
struct NoteViewer<'a> {
    c: &'a Connection,
    project: &'a Project,
    states: HashMap<String, RepoState>,
    commits: RefCell<HashMap<String, std::rc::Rc<IndexedCommits>>>,
    sessions: RefCell<HashMap<String, std::rc::Rc<Vec<NoteRow>>>>,
}

impl<'a> NoteViewer<'a> {
    fn new(c: &'a Connection, project: &'a Project, branch: Option<&str>) -> Result<Self> {
        let states = select_states(c, project, branch)?
            .into_iter()
            .map(|s| (s.repo.clone(), s))
            .collect();
        Ok(NoteViewer {
            c,
            project,
            states,
            commits: RefCell::new(HashMap::new()),
            sessions: RefCell::new(HashMap::new()),
        })
    }

    fn indexed(&self, state: &RepoState) -> Result<std::rc::Rc<IndexedCommits>> {
        if let Some(found) = self.commits.borrow().get(&state.rsk) {
            return Ok(found.clone());
        }
        let mut q = self.c.prepare(&format!(
            "SELECT n.key, json_extract(n.attrs, '$.files') FROM node n WHERE n.kind = 'commit' AND {INDEX_NODE} AND n.rsk = ?1 ORDER BY n.id"
        ))?;
        let rows: Vec<(String, Option<String>)> = q
            .query_map([&state.rsk], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let loaded = std::rc::Rc::new(IndexedCommits {
            hashes: rows.iter().map(|r| r.0.clone()).collect(),
            files: rows
                .iter()
                .map(|r| {
                    r.1.as_deref()
                        .and_then(|j| serde_json::from_str::<Vec<String>>(j).ok())
                        .unwrap_or_default()
                        .into_iter()
                        .collect()
                })
                .collect(),
        });
        self.commits
            .borrow_mut()
            .insert(state.rsk.clone(), loaded.clone());
        Ok(loaded)
    }

    /// The index orders commits newest first, so the ones after the note's commit have lower positions.
    fn stale(&self, row: &NoteRow, files: &[String]) -> Result<Stale> {
        let Some(state) = self.states.get(&row.repo) else {
            return Ok(Stale::Unknown { unknown: true });
        };
        let idx = self.indexed(state)?;
        let Some(at) = idx.hashes.iter().position(|h| *h == row.commit) else {
            return Ok(Stale::Unknown { unknown: true });
        };
        let commits = (0..at)
            .filter(|i| files.iter().any(|f| idx.files[*i].contains(f)))
            .count() as i64;
        Ok(Stale::Commits {
            commits,
            index_commit: state.commit.clone(),
        })
    }

    fn later_files(&self, row: &NoteRow, own: &[String]) -> Result<Vec<String>> {
        let k = format!("{}|{}", row.repo, row.session_id);
        let cached = self.sessions.borrow().get(&k).cloned();
        let all = match cached {
            Some(a) => a,
            None => {
                let mut q = self.c.prepare(&format!("{NOTE_SELECT} WHERE s.project_id = ?1 AND s.repo = ?2 AND w.session_id = ?3 {NEWEST_FIRST}"))?;
                let rows: Vec<NoteRow> = q
                    .query_map(params![self.project.id, row.repo, row.session_id], note_row)?
                    .collect::<rusqlite::Result<_>>()?;
                let rc = std::rc::Rc::new(rows);
                self.sessions.borrow_mut().insert(k, rc.clone());
                rc
            }
        };
        let mut out: Vec<String> = Vec::new();
        for n in all.iter().rev() {
            // oldest first, so files keep the order the session touched them
            let later =
                n.created_at > row.created_at || (n.created_at == row.created_at && n.id > row.id);
            if !n.auto || !later || n.branch != row.branch {
                continue; // another checkout's work in the same session is not this note's
            }
            for f in refs_of(n).files {
                if !own.contains(&f) && !out.contains(&f) {
                    out.push(f);
                }
            }
        }
        Ok(out)
    }

    fn view(&self, row: &NoteRow) -> Result<NoteView> {
        let refs = refs_of(row);
        Ok(NoteView {
            id: row.id,
            session_id: row.session_id.clone(),
            created_at: row.created_at.clone(),
            branch: row.branch.clone(),
            commit: row.commit.clone(),
            auto: row.auto,
            dirty: row.dirty,
            sections: row
                .sections_json
                .as_deref()
                .and_then(|s| serde_json::from_str(s).ok()),
            later_files: self.later_files(row, &refs.files)?,
            stale: self.stale(row, &refs.files)?,
            source: note_source(row),
            agent: row.agent.clone().filter(|a| !a.is_empty()),
            refs,
        })
    }

    fn views(&self, rows: &[NoteRow]) -> Result<Vec<NoteView>> {
        rows.iter().map(|r| self.view(r)).collect()
    }
}

/// Is the repo known to the hub: enrolled, or at least one submission names it.
fn repo_known(c: &Connection, project: &Project, repo: &str) -> Result<bool> {
    let enrolled = c
        .query_row(
            "SELECT 1 FROM repos WHERE project_id = ?1 AND name = ?2",
            params![project.id, repo],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    Ok(enrolled
        || c.query_row(
            "SELECT 1 FROM submissions WHERE project_id = ?1 AND repo = ?2 LIMIT 1",
            params![project.id, repo],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

/// What a session should know on start: the index the hub holds, up to three prose notes (the newest of each session and branch,
/// asked branch first), and sessions that left only automatic notes on a branch. Notes are shared across checkouts and branches of
/// the repo.
pub fn repo_state(
    c: &Connection,
    project: &str,
    repo: &str,
    branch: &str,
) -> Result<Answer<RepoStateView>> {
    let Some(p) = find_project(c, project)? else {
        return Ok(Answer::empty("project_not_found"));
    };
    if !repo_known(c, &p, repo)? {
        return Ok(Answer::empty("repo_not_found"));
    }
    let state = select_states(c, &p, Some(branch))?
        .into_iter()
        .find(|s| s.repo == repo);
    let index = match &state {
        Some(s) => {
            let at: String = c.query_row(
                "SELECT created_at FROM submissions WHERE id = ?1",
                [s.submission_id],
                |r| r.get(0),
            )?;
            Some(IndexInfo {
                commit: s.commit.clone(),
                submitted_at: at,
            })
        }
        None => None,
    };

    // Keyed by session and branch: a session opened in a parent folder writes one note per checkout, all with its session id. Two
    // checkouts on the same branch in one session still share a key (the newer note wins).
    let key = |r: &NoteRow| format!("{}\n{}", r.session_id, r.branch);
    let mut prose: Vec<(String, NoteRow)> = Vec::new();
    let mut autos: Vec<(String, Vec<NoteRow>)> = Vec::new();
    for row in notes_of_repo(c, &p, repo)? {
        // newest first: the first prose note of a key is its newest
        let k = key(&row);
        if !row.auto {
            if !prose.iter().any(|(pk, _)| *pk == k) {
                prose.push((k, row));
            }
        } else if let Some((_, list)) = autos.iter_mut().find(|(ak, _)| *ak == k) {
            list.push(row);
        } else {
            autos.push((k, vec![row]));
        }
    }
    let viewer = NoteViewer::new(c, &p, Some(branch))?;
    let mut ordered: Vec<&NoteRow> = prose.iter().map(|(_, r)| r).collect();
    ordered.sort_by_key(|r| std::cmp::Reverse(r.branch == branch)); // stable: newest first within a group
    let notes = ordered
        .into_iter()
        .take(MAX_NOTES)
        .map(|r| viewer.view(r))
        .collect::<Result<Vec<_>>>()?;
    let unwritten = autos
        .iter()
        .filter(|(k, _)| !prose.iter().any(|(pk, _)| pk == k))
        .take(MAX_UNWRITTEN)
        .map(|(_, rows)| {
            let mut files: Vec<String> = Vec::new();
            for f in rows.iter().flat_map(|r| refs_of(r).files) {
                if !files.contains(&f) {
                    files.push(f);
                }
            }
            Unwritten {
                session_id: rows[0].session_id.clone(),
                created_at: rows[0].created_at.clone(),
                files,
                source: note_source(&rows[0]),
            }
        })
        .collect();
    Ok(Answer::Found(RepoStateView {
        project: project.to_string(),
        repo: repo.to_string(),
        branch: branch.to_string(),
        index,
        notes,
        knowledge: knowledge_lines(c, p.id, repo)?,
        unwritten,
    }))
}

/// Notes of `repo` whose `note_refs` of `kind` has `value` (exact) or a value ending in `suffix` + that value.
fn notes_referencing(
    c: &Connection,
    p: &Project,
    repo: Option<&str>,
    kind: &str,
    value: &str,
    suffix: Option<&str>,
) -> Result<Vec<i64>> {
    let mut q = c.prepare(
        "SELECT DISTINCT r.submission_id FROM note_refs r JOIN submissions s ON s.id = r.submission_id
         WHERE s.project_id = ?1 AND (?2 IS NULL OR r.repo = ?2) AND r.kind = ?3
           AND (r.value = ?4 OR (?5 IS NOT NULL AND length(r.value) > length(?4) + 1
                AND substr(r.value, -(length(?4) + 1)) = ?5 || ?4))",
    )?;
    let rows = q.query_map(params![p.id, repo, kind, value, suffix], |r| {
        r.get::<_, i64>(0)
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Notes that reference the symbol, by its name or its qualified name.
pub fn notes_for_symbol(
    c: &Connection,
    project: &Project,
    repo: &str,
    branch: &str,
    name: &str,
    qualified: &str,
) -> Result<Vec<NoteView>> {
    let mut ids: Vec<i64> = Vec::new();
    let mut values = vec![name];
    if qualified != name {
        values.push(qualified);
    }
    for value in values {
        for id in notes_referencing(c, project, Some(repo), "symbol", value, None)? {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    let viewer = NoteViewer::new(c, project, Some(branch))?;
    viewer.views(&notes_by_ids(c, project, &ids)?)
}

/// What the hub knows about one file of a repo: notes that name it, its commits, features and symbols.
pub fn file_history(
    c: &Connection,
    project: &str,
    repo: &str,
    path: &str,
) -> Result<Answer<FileView>> {
    let Some(p) = find_project(c, project)? else {
        return Ok(Answer::empty("project_not_found"));
    };
    if !repo_known(c, &p, repo)? {
        return Ok(Answer::empty("repo_not_found"));
    }
    let viewer = NoteViewer::new(c, &p, None)?;
    let notes = viewer.views(&notes_by_ids(
        c,
        &p,
        &notes_referencing(c, &p, Some(repo), "file", path, None)?,
    )?)?;
    let state = select_states(c, &p, None)?
        .into_iter()
        .find(|s| s.repo == repo);
    let (mut commits, mut features, mut symbols) = (Vec::new(), Vec::new(), Vec::new());
    if let Some(state) = &state {
        let mut q = c.prepare(&format!(
            "SELECT n.key, json_extract(n.attrs, '$.date'), json_extract(n.attrs, '$.author'), json_extract(n.attrs, '$.message') FROM node n
             WHERE n.kind = 'commit' AND {INDEX_NODE} AND n.rsk = ?1 AND ?2 IN (SELECT value FROM json_each(json_extract(n.attrs, '$.files')))
             ORDER BY n.id LIMIT ?3"
        ))?;
        commits = q
            .query_map(params![state.rsk, path, MAX_FILE_COMMITS], |r| {
                let hash: String = r.get(0)?;
                let text = |i: usize| r.get::<_, Option<String>>(i).map(Option::unwrap_or_default);
                Ok(FileCommit {
                    date: text(1)?,
                    author: text(2)?,
                    message: text(3)?,
                    source: code_source(state, &hash, None, None, SourceKind::Commit),
                    hash,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut sq = c.prepare(&format!(
            "SELECT n.name, json_extract(n.attrs, '$.symbol_kind'), n.line, n.feature FROM node n WHERE {INDEX_SYMBOL} AND n.rsk = ?1 AND n.file = ?2 ORDER BY n.line, n.id"
        ))?;
        let syms: Vec<(String, String, i64, Option<String>)> = sq
            .query_map(params![state.rsk, path], |r| {
                Ok((
                    r.get(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                    r.get(3)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut fq = c.prepare(&format!(
            "SELECT n.key FROM node n WHERE n.kind = 'feature' AND {INDEX_NODE} AND n.rsk = ?1
               AND ?2 IN (SELECT value FROM json_each(json_extract(n.attrs, '$.files'))) ORDER BY n.id"
        ))?;
        features = fq
            .query_map(params![state.rsk, path], |r| r.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for f in syms.iter().filter_map(|s| s.3.clone()) {
            if !features.contains(&f) {
                features.push(f);
            }
        }
        symbols = syms
            .into_iter()
            .map(|(name, kind, line, _)| FileSymbol { name, kind, line })
            .collect();
    }
    let mut knowledge = knowledge_for_file(c, p.id, repo, path, state.as_ref())?;
    knowledge.extend(knowledge_rejected_for_file(c, p.id, repo, path)?);
    if notes.is_empty()
        && knowledge.is_empty()
        && commits.is_empty()
        && features.is_empty()
        && symbols.is_empty()
    {
        return Ok(Answer::empty("no_match"));
    }
    Ok(Answer::Found(FileView {
        path: path.to_string(),
        notes,
        knowledge,
        commits,
        features,
        symbols,
    }))
}

/// What one recall asks.
#[derive(Debug, Clone)]
pub struct RecallQuery<'a> {
    pub project: &'a str,
    pub repo: &'a str,
    pub prompt: &'a str,
    /// Keys already shown.
    pub exclude: &'a [String],
}

/// An item found, with what ranking needs; `knowledge` is kept so its costly `stale` runs only for the items returned.
struct Found {
    item: RecallItem,
    repo: String,
    sid: i64,
    knowledge: Option<RecalledKnowledge>,
}

fn kind_name(k: SearchKind) -> &'static str {
    match k {
        SearchKind::Doc => "doc",
        SearchKind::Feature => "feature",
        SearchKind::Symbol => "symbol",
        SearchKind::Commit => "commit",
        SearchKind::Note => "note",
        SearchKind::File => "file",
        SearchKind::Knowledge => "knowledge",
    }
}

fn key_of(kind: SearchKind, source: &Source) -> String {
    format!(
        "{}:{}:{}:{}",
        kind_name(kind),
        source.submission_id,
        source.file,
        source.line.unwrap_or(0)
    )
}

struct Recall<'a> {
    c: &'a Connection,
    p: &'a Project,
    viewer: &'a NoteViewer<'a>,
    repo: &'a str,
}

impl Recall<'_> {
    fn knowledge(&self, ids: &[i64]) -> Result<Vec<Found>> {
        Ok(knowledge_by_submission(self.c, self.p.id, self.repo, ids)?
            .into_iter()
            .map(knowledge_item)
            .collect())
    }

    fn note_item(&self, row: &NoteRow) -> Result<Found> {
        let note = self.viewer.view(row)?;
        let text = match &row.sections_json {
            Some(j) => serde_json::from_str::<NoteSections>(j)
                .map(|s| {
                    [
                        s.doing,
                        s.done,
                        s.decisions,
                        s.abandoned,
                        s.pointers,
                        s.next,
                    ]
                    .into_iter()
                    .filter(|x| !x.trim().is_empty())
                    .collect::<Vec<_>>()
                    .join(" ")
                })
                .unwrap_or_default(),
            None => refs_of(row).files.join(" "),
        };
        let item = RecallItem {
            key: key_of(SearchKind::Note, &note.source),
            kind: SearchKind::Note,
            title: format!("Ghi chú phiên làm việc ({})", row.branch),
            snippet: snippet_of(&text),
            source: note.source.clone(),
            note: Some(note),
            body: None,
            item_kind: None,
            stale: None,
            refs: None,
            updated_at: None,
        };
        Ok(Found {
            item,
            repo: row.repo.clone(),
            sid: row.id,
            knowledge: None,
        })
    }
}

/// A recalled knowledge item. Its key is the item's, not a version's, so it holds across rewrites and cannot equal a note's.
fn knowledge_item(k: RecalledKnowledge) -> Found {
    let repo = k.line.repo.clone().unwrap_or_default();
    let item = RecallItem {
        key: format!("knowledge:{repo}:{}", k.line.key),
        kind: SearchKind::Knowledge,
        title: k.line.title.clone(),
        snippet: snippet_of(&k.body),
        source: k.line.source.clone(),
        note: None,
        body: Some(k.body.clone()),
        item_kind: Some(k.line.kind.clone()),
        stale: None,
        refs: None,
        updated_at: Some(k.line.updated_at.clone()),
    };
    Found {
        sid: k.line.source.submission_id,
        item,
        repo,
        knowledge: Some(k),
    }
}

/// Items that clearly match a user prompt, at most three; empty when nothing does. Reads only the first 2,000 characters. With an
/// identifier in the prompt (feature code, ticket, file path or name, symbol name) the answer is what the hub holds on that identifier:
/// notes first, then the feature, symbol or file itself. Without one, an item matches when it contains at least two different
/// meaningful words of the prompt. Knowledge items (of the repo, then of its project) come first, then same-repo items, notes before
/// other kinds, newest first; `exclude` lists keys already shown.
pub fn recall(c: &Connection, q: &RecallQuery) -> Result<Vec<RecallItem>> {
    let Some(p) = find_project(c, q.project)? else {
        return Ok(Vec::new());
    };
    let prompt: String = q.prompt.chars().take(PROMPT_CHARS).collect();
    let viewer = NoteViewer::new(c, &p, None)?;
    let states = select_states(c, &p, None)?;
    let rsks = serde_json::to_string(&states.iter().map(|s| s.rsk.as_str()).collect::<Vec<_>>())?;
    let index_state = states.iter().find(|s| s.repo == q.repo).cloned();
    let cx = Recall {
        c,
        p: &p,
        viewer: &viewer,
        repo: q.repo,
    };
    let found = match by_identifier(&cx, &prompt, &states, &rsks)? {
        Some(f) => f,
        None => by_words(&cx, &prompt, &states)?,
    };
    let mut seen: HashSet<String> = q.exclude.iter().cloned().collect();
    let mut items: Vec<Found> = Vec::new();
    for f in found {
        if seen.insert(f.item.key.clone()) {
            items.push(f);
        }
    }
    let rank = |f: &Found| {
        (
            f.item.kind != SearchKind::Knowledge,
            f.repo != q.repo,
            f.item.kind != SearchKind::Note,
        )
    };
    items.sort_by(|a, b| rank(a).cmp(&rank(b)).then(b.sid.cmp(&a.sid)));
    items.truncate(MAX_RECALL);
    items
        .into_iter()
        .map(|mut f| {
            if let Some(k) = &f.knowledge {
                f.item.refs = Some(RecallRefs { files: k.files() });
                f.item.stale = k.stale(c, index_state.as_ref())?;
            }
            Ok(f.item)
        })
        .collect()
}

/// Splits a prompt into candidate tokens: whitespace and brackets separate, edge punctuation goes.
fn tokens_of(prompt: &str) -> Vec<String> {
    static SPLIT: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"[\s,;()\[\]{}"'`<>]+"#).unwrap());
    let mut out: Vec<String> = Vec::new();
    for t in SPLIT.split(prompt) {
        let t = t.trim_matches(|c| matches!(c, '.' | ',' | ':' | ';' | '!' | '?'));
        if !t.is_empty() && !out.iter().any(|x| x == t) {
            out.push(t.to_string());
        }
    }
    out.truncate(MAX_TOKENS);
    out
}

fn is_identifier(t: &str) -> bool {
    let n = t.chars().count();
    (3..=100).contains(&n)
        && t.chars()
            .enumerate()
            .all(|(i, c)| c == '_' || c.is_ascii_alphabetic() || (i > 0 && c.is_ascii_digit()))
}

fn has_file_extension(t: &str) -> bool {
    t.rsplit_once('.').is_some_and(|(_, e)| {
        (1..=5).contains(&e.len()) && e.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

fn tickets_of(prompt: &str) -> Vec<String> {
    static TICKET: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"[A-Z][A-Z0-9]+-[0-9]+").unwrap());
    let mut out: Vec<String> = Vec::new();
    for m in TICKET.find_iter(prompt) {
        if !out.iter().any(|x| x == m.as_str()) {
            out.push(m.as_str().to_string());
        }
    }
    out
}

/// Matches by identifier, or None when the prompt names none (the word rule then applies).
fn by_identifier(
    cx: &Recall,
    prompt: &str,
    states: &[RepoState],
    rsks: &str,
) -> Result<Option<Vec<Found>>> {
    let (c, p) = (cx.c, cx.p);
    let by_rsk: HashMap<&str, &RepoState> = states.iter().map(|s| (s.rsk.as_str(), s)).collect();
    let mut note_ids: Vec<i64> = Vec::new();
    let add = |ids: &mut Vec<i64>, more: Vec<i64>| {
        for id in more {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    };
    let mut hits: Vec<Found> = Vec::new();
    let mut named = false;
    // Submissions naming the identifier; a knowledge version counts only when it is the newest, active one of an item of this repo or
    // the project.
    let referencing = |kind: &str, value: &str, suffix: Option<&str>| -> Result<Vec<i64>> {
        let ids = notes_referencing(c, p, None, kind, value, suffix)?;
        if ids.is_empty() {
            return Ok(ids);
        }
        let mut q = c.prepare(
            "SELECT k.submission_id FROM knowledge k WHERE k.submission_id IN (SELECT value FROM json_each(?1))
               AND NOT (k.status = 'active' AND k.repo IN (?2, '')
                 AND k.version = (SELECT max(m.version) FROM knowledge m WHERE m.project_id = k.project_id AND m.repo = k.repo AND m.key = k.key))",
        )?;
        let ignored: HashSet<i64> = q
            .query_map(params![serde_json::to_string(&ids)?, cx.repo], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(ids.into_iter().filter(|id| !ignored.contains(id)).collect())
    };

    // recall reads the whole project, so a code of any of its repos counts
    // a plain word counts when the prompt names one to PROMPT_FEATURES codes (`how do orders and payments relate`):
    // a sentence that names more is ordinary text that happens to hold folder names, so only marked codes count there
    let vocab = feature_vocab(c, Some(p.id), None)?;
    let plain = codes_named(prompt, &vocab);
    let codes = if (1..=PROMPT_FEATURES).contains(&plain.len()) {
        plain
    } else {
        codes_in(prompt, &vocab)
    };
    for code in &codes {
        let ids = referencing("feature", code, None)?; // a code the hub knows nothing about is no identifier
        let before = hits.len();
        add(&mut note_ids, ids.clone());
        let mut fq = c.prepare(&format!(
            "SELECT n.rsk, n.key, n.name, json_extract(n.attrs, '$.files') FROM node n
             WHERE n.kind = 'feature' AND {INDEX_NODE} AND n.rsk IN (SELECT value FROM json_each(?1)) AND n.key = ?2 ORDER BY n.id"
        ))?;
        let rows: Vec<(String, String, String, Option<String>)> = fq
            .query_map(params![rsks, code], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (rsk, key, name, files) in rows {
            let state = by_rsk[rsk.as_str()];
            let files: Vec<String> = files
                .and_then(|f| serde_json::from_str(&f).ok())
                .unwrap_or_default();
            let source = code_source(
                state,
                files.first().map_or("", String::as_str),
                None,
                None,
                SourceKind::Code,
            );
            hits.push(Found {
                item: RecallItem {
                    key: key_of(SearchKind::Feature, &source),
                    kind: SearchKind::Feature,
                    title: if name != key && !name.is_empty() {
                        format!("{key} {name}")
                    } else {
                        key.clone()
                    },
                    snippet: format!("{key}: {} file", files.len()),
                    source,
                    note: None,
                    body: None,
                    item_kind: None,
                    stale: None,
                    refs: None,
                    updated_at: None,
                },
                repo: state.repo.clone(),
                sid: state.submission_id,
                knowledge: None,
            });
        }
        if !ids.is_empty() || hits.len() > before {
            named = true;
        }
    }
    for t in tickets_of(prompt) {
        let ids = referencing("ticket", &t, None)?;
        if !ids.is_empty() {
            named = true;
        }
        add(&mut note_ids, ids);
    }

    let names = tokens_of(prompt);
    for token in names
        .iter()
        .filter(|t| t.contains('/') || has_file_extension(t))
    {
        let before = note_ids.len();
        add(&mut note_ids, referencing("file", token, Some("/"))?);
        let mut fq = c.prepare(&format!(
            "SELECT n.rsk, n.file FROM node n WHERE n.kind = 'file' AND {INDEX_NODE} AND n.rsk IN (SELECT value FROM json_each(?1))
               AND (n.file = ?2 OR (length(n.file) > length(?2) + 1 AND substr(n.file, -(length(?2) + 1)) = '/' || ?2)) ORDER BY n.id"
        ))?;
        let files: Vec<(String, String)> = fq
            .query_map(params![rsks, token], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        // A bare name shared by several files of one repo says nothing about which; only a full path is that precise.
        let mut per_repo: HashMap<&str, usize> = HashMap::new();
        for (rsk, _) in &files {
            *per_repo.entry(rsk.as_str()).or_default() += 1;
        }
        for (rsk, path) in &files {
            if path != token && per_repo[rsk.as_str()] > 1 {
                continue;
            }
            let state = by_rsk[rsk.as_str()];
            let source = code_source(state, path, None, None, SourceKind::Code);
            hits.push(Found {
                item: RecallItem {
                    key: key_of(SearchKind::File, &source),
                    kind: SearchKind::File,
                    title: path.clone(),
                    snippet: path.clone(),
                    source,
                    note: None,
                    body: None,
                    item_kind: None,
                    stale: None,
                    refs: None,
                    updated_at: None,
                },
                repo: state.repo.clone(),
                sid: state.submission_id,
                knowledge: None,
            });
            named = true;
        }
        if note_ids.len() > before {
            named = true;
        }
    }

    let symbol_names: Vec<&String> = names.iter().filter(|t| is_identifier(t)).collect();
    if !symbol_names.is_empty() {
        let mut sq = c.prepare(&format!(
            "SELECT {SYM_COLUMNS} FROM node n WHERE {INDEX_SYMBOL} AND n.rsk IN (SELECT value FROM json_each(?1)) AND n.name IN (SELECT value FROM json_each(?2)) ORDER BY n.id"
        ))?;
        let rows = sq
            .query_map(
                params![rsks, serde_json::to_string(&symbol_names)?],
                sym_row,
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut owners: HashMap<&str, usize> = HashMap::new();
        for r in &rows {
            *owners.entry(r.name.as_str()).or_default() += 1;
        }
        for r in &rows {
            if owners[r.name.as_str()] != 1 {
                continue; // a name shared by several symbols is not a clear match
            }
            let state = by_rsk[r.rsk.as_str()];
            let source = code_source(state, &r.file, r.line, r.end_line, SourceKind::Code);
            let title = qualified_of(&r.name, r.container.as_deref());
            hits.push(Found {
                item: RecallItem {
                    key: key_of(SearchKind::Symbol, &source),
                    kind: SearchKind::Symbol,
                    title: title.clone(),
                    snippet: r.signature.clone().unwrap_or_else(|| title.clone()),
                    source,
                    note: None,
                    body: None,
                    item_kind: None,
                    stale: None,
                    refs: None,
                    updated_at: None,
                },
                repo: state.repo.clone(),
                sid: state.submission_id,
                knowledge: None,
            });
            named = true;
            add(
                &mut note_ids,
                notes_referencing(c, p, None, "symbol", &r.name, None)?,
            );
            if r.container.as_deref().is_some_and(|x| !x.is_empty()) {
                add(
                    &mut note_ids,
                    notes_referencing(c, p, None, "symbol", &title, None)?,
                );
            }
        }
    }

    if !named {
        return Ok(None);
    }
    let mut out = cx.knowledge(&note_ids)?;
    for row in notes_by_ids(c, p, &note_ids)? {
        out.push(cx.note_item(&row)?);
    }
    out.extend(hits);
    Ok(Some(out))
}

fn quote(w: &str) -> String {
    format!("\"{}\"", w.replace('"', "\"\""))
}

/// The FTS tokenizer folds diacritics but keeps `đ` apart from `d`, while people type Vietnamese with and without it. `word` is
/// already folded (every `đ` is `d`): returns it plus the spelling with every `d` as `đ` and the ones with a single `d` as `đ`, at
/// most `MAX_D_VARIANTS` extra.
fn d_variants(word: &str) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    let spots: Vec<usize> = chars
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == 'd')
        .map(|(i, _)| i)
        .collect();
    if spots.is_empty() {
        return vec![word.to_string()];
    }
    let swap = |at: &[usize]| -> String {
        chars
            .iter()
            .enumerate()
            .map(|(i, c)| if at.contains(&i) { 'đ' } else { *c })
            .collect()
    };
    let mut variants: Vec<String> = vec![swap(&spots)];
    variants.extend(spots.iter().map(|i| swap(&[*i])));
    let mut out = vec![word.to_string()];
    for v in variants {
        if !out.contains(&v) {
            out.push(v);
        }
    }
    out.truncate(MAX_D_VARIANTS + 1);
    out
}

/// The distinct words of `s` (folded: lower case, no diacritics, `[a-z0-9]` runs), in the order they first appear.
fn word_list(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for w in fold_text(s)
        .split(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit()))
        .filter(|w| !w.is_empty())
    {
        if !out.iter().any(|x| x == w) {
            out.push(w.to_string());
        }
    }
    out
}

fn word_set(s: &str) -> HashSet<String> {
    word_list(s).into_iter().collect()
}

/// Matches by meaningful words: an item must contain at least two different ones.
fn by_words(cx: &Recall, prompt: &str, states: &[RepoState]) -> Result<Vec<Found>> {
    let (c, p) = (cx.c, cx.p);
    let mut words: Vec<String> = word_list(prompt)
        .into_iter()
        .filter(|w| w.len() >= 3 && !STOP_WORDS.contains(w.as_str()))
        .collect();
    words.truncate(MAX_WORDS);
    if words.len() < 2 {
        return Ok(Vec::new());
    }
    let mut terms: Vec<String> = Vec::new();
    for t in words.iter().flat_map(|w| d_variants(w)) {
        if !terms.contains(&t) {
            terms.push(t);
        }
    }
    let match_expr = terms
        .iter()
        .map(|t| quote(t))
        .collect::<Vec<_>>()
        .join(" OR ");
    let sids = serde_json::to_string(&states.iter().map(|s| s.submission_id).collect::<Vec<_>>())?;
    let mut q = c.prepare(
        "SELECT c.submission_id, c.file, c.heading, c.line, c.origin, c.text, s.repo, s.branch, s.\"commit\"
         FROM chunk_fts JOIN chunk c ON c.id = chunk_fts.rowid JOIN submissions s ON s.id = c.submission_id
         WHERE chunk_fts MATCH ?1 AND s.project_id = ?2 AND c.origin IN ('note', 'document', 'repo-doc', 'knowledge')
           AND (c.origin != 'repo-doc' OR c.submission_id IN (SELECT value FROM json_each(?3)))
           AND (c.origin != 'knowledge' OR c.submission_id IN (
             SELECT k.submission_id FROM knowledge k WHERE k.project_id = s.project_id AND k.status = 'active' AND k.repo IN (?4, '')))
         ORDER BY bm25(chunk_fts) LIMIT ?5",
    )?;
    struct Hit {
        sid: i64,
        file: String,
        heading: Option<String>,
        line: Option<i64>,
        origin: String,
        text: Option<String>,
        repo: String,
        branch: String,
        commit: String,
    }
    let rows: Vec<Hit> = q
        .query_map(params![match_expr, p.id, sids, cx.repo, CANDIDATES], |r| {
            Ok(Hit {
                sid: r.get(0)?,
                file: r.get(1)?,
                heading: r.get(2)?,
                line: r.get(3)?,
                origin: r.get(4)?,
                text: r.get(5)?,
                repo: r.get(6)?,
                branch: r.get(7)?,
                commit: r.get(8)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let matching: Vec<&Hit> = rows
        .iter()
        .filter(|r| {
            let have = word_set(&format!(
                "{} {}",
                r.heading.as_deref().unwrap_or(""),
                r.text.as_deref().unwrap_or("")
            ));
            words.iter().filter(|w| have.contains(*w)).count() >= 2
        })
        .collect();
    let ids_of = |origin: &str| -> Vec<i64> {
        matching
            .iter()
            .filter(|r| r.origin == origin)
            .map(|r| r.sid)
            .collect()
    };
    let note_rows: HashMap<i64, NoteRow> = notes_by_ids(c, p, &ids_of("note"))?
        .into_iter()
        .map(|r| (r.id, r))
        .collect();
    let items: HashMap<i64, Found> = cx
        .knowledge(&ids_of("knowledge"))?
        .into_iter()
        .map(|f| (f.sid, f))
        .collect();
    let mut out: Vec<Found> = Vec::new();
    for r in matching {
        if r.origin == "knowledge" {
            if let Some(f) = items.get(&r.sid) {
                out.push(clone_found(f));
            }
            continue;
        }
        if r.origin == "note" {
            if let Some(note) = note_rows.get(&r.sid) {
                out.push(cx.note_item(note)?);
                continue;
            }
        }
        let kind = if r.origin == "note" {
            SearchKind::Note
        } else {
            SearchKind::Doc
        };
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        let source = Source {
            submission_id: r.sid,
            repo: some(&r.repo),
            branch: some(&r.branch),
            commit: some(&r.commit),
            file: r.file.clone(),
            line: r.line,
            end_line: None,
            kind: if kind == SearchKind::Note {
                SourceKind::Note
            } else {
                SourceKind::Doc
            },
        };
        let heading = r.heading.clone().unwrap_or_default();
        out.push(Found {
            item: RecallItem {
                key: key_of(kind, &source),
                kind,
                title: if heading.is_empty() {
                    r.file.clone()
                } else {
                    format!("{} › {heading}", r.file)
                },
                snippet: snippet_of(r.text.as_deref().unwrap_or("")),
                source,
                note: None,
                body: None,
                item_kind: None,
                stale: None,
                refs: None,
                updated_at: None,
            },
            repo: r.repo.clone(),
            sid: r.sid,
            knowledge: None,
        });
    }
    Ok(out)
}

fn clone_found(f: &Found) -> Found {
    Found {
        item: f.item.clone(),
        repo: f.repo.clone(),
        sid: f.sid,
        knowledge: f.knowledge.clone(),
    }
}
