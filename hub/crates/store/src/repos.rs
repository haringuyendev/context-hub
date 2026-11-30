//! Repo enrolment: one row per repo, keyed by its normalised git origin, or by its absolute path when it has no remote.
use crate::auth::{require_role, HttpError, Role, User};
use crate::Store;
use anyhow::Result;
use ctxhub_core::config::{default_feature_regex, Conventions};
use regex::Regex;
use rusqlite::{Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoConfig {
    pub project: String,
    pub repo: String,
    /// Normalised git origin; empty for a repo identified by its path.
    #[serde(default)]
    pub origin: String,
    /// Absolute path on the machine that enrolled it; only for a repo without a remote.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    pub conventions: Conventions,
    pub default_branch: String,
    #[serde(default)]
    pub exclude: Vec<String>,
    #[serde(default)]
    pub feature_regex: String,
}

fn strip_tail(path: &str) -> String {
    let p = path.trim_end_matches('/');
    let p = p.strip_suffix(".git").unwrap_or(p);
    p.trim_end_matches('/').to_string()
}

/// `host[:port]/path` for any common git remote form; host lower-cased, path case kept.
pub fn normalize_origin(url: &str) -> String {
    static SCHEME: OnceLock<Regex> = OnceLock::new();
    static SCP: OnceLock<Regex> = OnceLock::new();
    let s = url.trim();
    // userinfo (a user, a password or a token) runs to the last @ before the path and is dropped
    let scheme = SCHEME.get_or_init(|| {
        Regex::new(r"(?is)^[a-z][a-z0-9+.-]*://(?:[^/]*@)?([^/@]+)(/.*)?$").unwrap()
    });
    if let Some(m) = scheme.captures(s) {
        return m[1].to_lowercase() + &strip_tail(m.get(2).map_or("", |x| x.as_str()));
    }
    let scp = SCP.get_or_init(|| Regex::new(r"(?s)^(?:[^@/:]+@)?([^:/]+):(.+)$").unwrap());
    if let Some(m) = scp.captures(s) {
        if !m[2].starts_with('/') {
            return m[1].to_lowercase() + "/" + &strip_tail(&m[2]);
        }
    }
    match s.find('/') {
        None => s.to_lowercase(),
        Some(i) => s[..i].to_lowercase() + &s[i..],
    }
}

// A path-identified repo keeps `local:<absolute path>` in the origin column; nothing outside this file sees that key.
const PATH_KEY: &str = "local:";

/// Lexically normalised absolute path (`.`, `..` and a trailing slash resolved), like Node's `path.resolve`.
fn resolve(path: &str) -> String {
    let mut out = PathBuf::new();
    for c in Path::new(path).components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out.to_string_lossy().into_owned()
}

fn path_key(path: &str) -> String {
    format!("{PATH_KEY}{}", resolve(path))
}

fn conventions_str(c: Conventions) -> &'static str {
    match c {
        Conventions::HisServer => "his-server",
        Conventions::Generic => "generic",
        Conventions::Folder => "folder",
    }
}

fn parse_conventions(s: &str) -> Result<Conventions> {
    Ok(match s {
        "his-server" => Conventions::HisServer,
        "generic" => Conventions::Generic,
        "folder" => Conventions::Folder,
        other => anyhow::bail!("conventions không hợp lệ trong DB: {other}"),
    })
}

struct RepoRow {
    slug: String,
    name: String,
    origin: String,
    conventions: String,
    default_branch: String,
    exclude_json: String,
    feature_regex: String,
}

fn to_config(r: RepoRow) -> Result<RepoConfig> {
    let by_path = r.origin.starts_with(PATH_KEY);
    Ok(RepoConfig {
        project: r.slug,
        repo: r.name,
        local_path: by_path.then(|| r.origin[PATH_KEY.len()..].to_string()),
        origin: if by_path { String::new() } else { r.origin },
        conventions: parse_conventions(&r.conventions)?,
        default_branch: r.default_branch,
        exclude: serde_json::from_str(&r.exclude_json)?,
        feature_regex: r.feature_regex,
    })
}

const SELECT: &str = "SELECT p.slug, r.name, r.origin, r.conventions, r.default_branch, r.exclude_json, r.feature_regex
  FROM repos r JOIN projects p ON p.id = r.project_id";

fn row(r: &rusqlite::Row) -> rusqlite::Result<RepoRow> {
    Ok(RepoRow {
        slug: r.get(0)?,
        name: r.get(1)?,
        origin: r.get(2)?,
        conventions: r.get(3)?,
        default_branch: r.get(4)?,
        exclude_json: r.get(5)?,
        feature_regex: r.get(6)?,
    })
}

/// A client origin that is, or normalises to, a path key could claim someone else's folder: refused.
fn client_origin(origin: &str) -> Result<String> {
    let normalized = normalize_origin(origin);
    if origin.trim().to_lowercase().starts_with(PATH_KEY) || normalized.starts_with(PATH_KEY) {
        return Err(HttpError::new(422, "invalid_field:origin").into());
    }
    Ok(normalized)
}

fn invalid(code: &str) -> anyhow::Error {
    HttpError::new(422, code).into()
}

/// Refuses a config the engine would later misread; nothing is written on failure.
fn validate(cfg: &RepoConfig) -> Result<()> {
    for (name, v) in [
        ("project", &cfg.project),
        ("repo", &cfg.repo),
        ("default_branch", &cfg.default_branch),
    ] {
        if v.is_empty() {
            return Err(invalid(&format!("missing_field:{name}")));
        }
    }
    let path = cfg.local_path.as_deref().unwrap_or("");
    if cfg.origin.is_empty() && path.is_empty() {
        return Err(invalid("missing_field:origin"));
    }
    if !cfg.origin.is_empty() && !path.is_empty() {
        return Err(invalid("invalid_field:local_path"));
    }
    if cfg.origin.is_empty() && !Path::new(path).is_absolute() {
        return Err(invalid("invalid_field:local_path"));
    }
    if cfg.conventions == Conventions::Folder && !cfg.origin.is_empty() {
        return Err(invalid("invalid_field:conventions")); // a folder has no remote
    }
    Ok(())
}

fn find_project(c: &Connection, slug: &str) -> Result<Option<i64>> {
    Ok(
        c.query_row("SELECT id FROM projects WHERE slug = ?1", [slug], |r| {
            r.get(0)
        })
        .optional()?,
    )
}

/// Records a repo under its normalised origin, or under its path when it has no remote; re-enrolling in the same
/// project updates the config. `move_` rebinds the repo of that name (project, name) to the identity given now, origin
/// or path in any direction; notes, index and state are keyed by (project, name) and stay with it. An identity another
/// repo holds is still refused (`origin_in_other_project`, `repo_name_mismatch`).
/// Returns `(id, created)`.
pub fn enroll_repo(
    store: &Store,
    user: &User,
    cfg: &RepoConfig,
    move_: bool,
) -> Result<(i64, bool)> {
    let declared = (!cfg.feature_regex.is_empty()).then_some(cfg.feature_regex.as_str());
    enroll_repo_declared(store, user, cfg, declared, move_)
}

/// `enroll_repo` with the regex as the client declared it (`cfg.feature_regex` is ignored).
/// `None` (declared nothing): a new repo gets `default_feature_regex(conventions)`, an enrolled one keeps its stored
/// regex. `Some("")` turns feature codes off, for every convention; `Some(v)` stores `v`.
pub fn enroll_repo_declared(
    store: &Store,
    user: &User,
    cfg: &RepoConfig,
    declared: Option<&str>,
    move_: bool,
) -> Result<(i64, bool)> {
    require_role(user, &[Role::Dev, Role::Admin])?;
    validate(cfg)?;
    let origin = if cfg.origin.is_empty() {
        path_key(cfg.local_path.as_deref().unwrap_or(""))
    } else {
        client_origin(&cfg.origin)?
    };
    // only the his-server preset carries a regex; any other new repo that declares none has feature codes off
    let new_regex = declared.unwrap_or(default_feature_regex(cfg.conventions));
    let conventions = conventions_str(cfg.conventions);
    let exclude = serde_json::to_string(&cfg.exclude)?;
    // One transaction: a refused enrolment must not leave a freshly created project behind.
    store.write(|c| {
        let tx = c.transaction()?;
        let mut project = find_project(&tx, &cfg.project)?;
        let existing: Option<(i64, i64, String)> = tx
            .query_row("SELECT id, project_id, name FROM repos WHERE origin = ?1", [&origin], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .optional()?;
        if let Some((_, project_id, _)) = &existing {
            if Some(*project_id) != project {
                return Err(HttpError::new(409, "origin_in_other_project").into());
            }
        }
        if let Some((_, _, name)) = &existing {
            if *name != cfg.repo {
                return Err(HttpError::new(409, "repo_name_mismatch").into());
            }
        }
        let same_name: Option<i64> = match (&existing, project) {
            (None, Some(pid)) => tx
                .query_row("SELECT id FROM repos WHERE project_id = ?1 AND name = ?2", rusqlite::params![pid, cfg.repo], |r| r.get(0))
                .optional()?,
            _ => None,
        };
        if same_name.is_some() && !move_ {
            return Err(HttpError::new(409, "repo_name_taken").into());
        }
        let project_id = match project.take() {
            Some(id) => id,
            None => {
                if user.role != Role::Admin {
                    return Err(HttpError::new(404, "project_not_found").into());
                }
                tx.execute(
                    "INSERT INTO projects(slug, name, default_branch) VALUES (?1, ?2, ?3)",
                    rusqlite::params![cfg.project, cfg.project, cfg.default_branch],
                )?;
                tx.last_insert_rowid()
            }
        };
        let result = if let Some(id) = same_name {
            tx.execute(
                "UPDATE repos SET origin = ?1, conventions = ?2, default_branch = ?3, exclude_json = ?4, feature_regex = COALESCE(?5, feature_regex) WHERE id = ?6",
                rusqlite::params![origin, conventions, cfg.default_branch, exclude, declared, id],
            )?;
            (id, false)
        } else if let Some((id, _, _)) = existing {
            tx.execute(
                "UPDATE repos SET conventions = ?1, default_branch = ?2, exclude_json = ?3, feature_regex = COALESCE(?4, feature_regex) WHERE id = ?5",
                rusqlite::params![conventions, cfg.default_branch, exclude, declared, id],
            )?;
            (id, false)
        } else {
            tx.execute(
                "INSERT INTO repos(project_id, name, origin, conventions, default_branch, exclude_json, feature_regex) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![project_id, cfg.repo, origin, conventions, cfg.default_branch, exclude, new_regex],
            )?;
            (tx.last_insert_rowid(), true)
        };
        tx.commit()?;
        Ok(result)
    })
}

pub fn find_repo_by_origin(store: &Store, origin: &str) -> Result<Option<RepoConfig>> {
    let key = client_origin(origin)?;
    store.read(|c| {
        c.query_row(&format!("{SELECT} WHERE r.origin = ?1"), [key], row)
            .optional()?
            .map(to_config)
            .transpose()
    })
}

/// The repo enrolled under this absolute path (a trailing slash is the same folder); None for a relative path.
pub fn find_repo_by_path(store: &Store, path: &str) -> Result<Option<RepoConfig>> {
    if !Path::new(path).is_absolute() {
        return Ok(None);
    }
    let key = path_key(path);
    store.read(|c| {
        c.query_row(&format!("{SELECT} WHERE r.origin = ?1"), [key], row)
            .optional()?
            .map(to_config)
            .transpose()
    })
}

pub fn list_repos(store: &Store, project: Option<&str>) -> Result<Vec<RepoConfig>> {
    store.read(|c| {
        let (sql, args): (String, Vec<&str>) = match project {
            None => (format!("{SELECT} ORDER BY r.id"), vec![]),
            Some(p) => (format!("{SELECT} WHERE p.slug = ?1 ORDER BY r.id"), vec![p]),
        };
        let mut st = c.prepare(&sql)?;
        let rows = st
            .query_map(rusqlite::params_from_iter(args), row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter().map(to_config).collect()
    })
}
