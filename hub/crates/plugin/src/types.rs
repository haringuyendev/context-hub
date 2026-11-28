//! JSON shapes of the hub, declared again here because the plugin must not depend on the hub's crates at run time
//! (plugin/core/types.ts). tests/repo.rs fails when a field or its order drifts from ctxhub-store. The hub's replies are read
//! leniently (defaults, no `deny_unknown_fields`): a reply that fails to parse would silently drop a whole block.
//! `source` stays a JSON value so the `source: {...}` line prints the keys in the order the hub sent them.
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A hub repo as the plugin knows it (`ctxhub.json`, the hub's `/api/repo` reply, the cache `repo.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoConfig {
    pub project: String,
    pub repo: String,
    #[serde(default)]
    pub origin: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    /// `his-server`, `generic` or `folder`.
    pub conventions: String,
    pub default_branch: String,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub feature_regex: String,
}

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

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteSections {
    #[serde(default)]
    pub doing: String,
    #[serde(default)]
    pub done: String,
    #[serde(default)]
    pub decisions: String,
    #[serde(default)]
    pub abandoned: String,
    #[serde(default)]
    pub pointers: String,
    #[serde(default)]
    pub next: String,
}

/// What the plugin posts to `/api/note`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkNoteInput {
    pub project: String,
    pub repo: String,
    pub branch: String,
    pub commit: String,
    pub session_id: String,
    pub auto: bool,
    pub dirty: bool,
    pub refs: NoteRefs,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sections: Option<NoteSections>,
    /// Which agent wrote the note (`claude-code`, `codex`); informational only, never used to filter.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

/// Commits that touched an item's files after it was written, or "unknown".
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Stale {
    Commits { commits: i64, index_commit: String },
    Unknown { unknown: bool },
}

impl Default for Stale {
    fn default() -> Self {
        Stale::Unknown { unknown: true }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NoteView {
    #[serde(default)]
    pub id: i64,
    #[serde(default)]
    pub session_id: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub branch: String,
    #[serde(default)]
    pub commit: String,
    #[serde(default)]
    pub auto: bool,
    #[serde(default)]
    pub dirty: bool,
    #[serde(default)]
    pub refs: NoteRefs,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sections: Option<NoteSections>,
    #[serde(default)]
    pub later_files: Vec<String>,
    #[serde(default)]
    pub stale: Stale,
    #[serde(default)]
    pub source: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexInfo {
    pub commit: String,
    pub submitted_at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Unwritten {
    pub session_id: String,
    pub created_at: String,
    #[serde(default)]
    pub files: Vec<String>,
    #[serde(default)]
    pub source: Value,
}

/// One line of a repo's state: what an item is called and where to read it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeLine {
    pub key: String,
    /// `decision`, `convention`, `fact` or `guide`.
    pub kind: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub source: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct KnowledgeFileLine {
    #[serde(flatten)]
    pub line: KnowledgeLine,
    #[serde(default)]
    pub first_line: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<Stale>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RepoStateView {
    pub project: String,
    pub repo: String,
    pub branch: String,
    #[serde(default)]
    pub index: Option<IndexInfo>,
    #[serde(default)]
    pub notes: Vec<NoteView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knowledge: Option<Vec<KnowledgeLine>>,
    #[serde(default)]
    pub unwritten: Vec<Unwritten>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FileCommit {
    pub hash: String,
    pub date: String,
    pub author: String,
    pub message: String,
    #[serde(default)]
    pub source: Value,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSymbol {
    pub name: String,
    pub kind: String,
    pub line: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FileView {
    pub path: String,
    #[serde(default)]
    pub notes: Vec<NoteView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub knowledge: Option<Vec<KnowledgeFileLine>>,
    #[serde(default)]
    pub commits: Vec<FileCommit>,
    #[serde(default)]
    pub features: Vec<String>,
    #[serde(default)]
    pub symbols: Vec<FileSymbol>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecallRefs {
    #[serde(default)]
    pub files: Vec<String>,
}

/// An item of a recall reply; `kind` is `doc`, `feature`, `symbol`, `commit`, `note`, `file` or `knowledge`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RecallItem {
    pub key: String,
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub snippet: String,
    #[serde(default)]
    pub source: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<NoteView>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<Stale>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refs: Option<RecallRefs>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}
