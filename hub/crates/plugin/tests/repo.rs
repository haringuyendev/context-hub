//! Port of tests/plugin-repo.test.ts
mod common;

use common::{
    context_of, enrol_by_path, git, note_input, prompt, put, session_start, Silent, TestHub,
};
use ctxhub_plugin::hub_client::{hub, Method};
use ctxhub_plugin::journal::{
    load_journal, outbox_add, outbox_flush, save_journal, start_journal, Journal,
};
use ctxhub_plugin::repo::{main_worktree_root, resolve_repo, spawn_count, RepoContext};
use ctxhub_plugin::types::*;
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ORIGIN_HIS: &str = "https://example.com/org/his.git";

fn read_json(p: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn ctx_of(root: &Path, workdir: PathBuf) -> RepoContext {
    let cfg = RepoConfig {
        project: "medviet".into(),
        repo: "his".into(),
        conventions: "his-server".into(),
        default_branch: "main".into(),
        ..Default::default()
    };
    RepoContext {
        root: root.to_path_buf(),
        workdir,
        git: true,
        branch: "main".into(),
        head: "h1".into(),
        cfg,
    }
}

fn note() -> WorkNoteInput {
    WorkNoteInput {
        project: "medviet".into(),
        repo: "his".into(),
        branch: "main".into(),
        commit: "c1".into(),
        session_id: "s1".into(),
        auto: true,
        dirty: false,
        refs: NoteRefs {
            files: vec!["a.cs".into()],
            ..Default::default()
        },
        sections: None,
        agent: None,
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|d| {
            d.map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn exclude_text(root: &Path) -> String {
    std::fs::read_to_string(root.join(".git").join("info").join("exclude")).unwrap_or_default()
}

fn age_cache(file: &Path, hours: i64) {
    let mut cached = read_json(file);
    cached["fetched_at"] = json!((chrono::Utc::now() - chrono::Duration::hours(hours))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    std::fs::write(file, cached.to_string()).unwrap();
}

fn worktree_of(h: &mut TestHub, root: &Path, branch: &str) -> PathBuf {
    let wt = h.tmp().join(branch);
    git(
        root,
        &["worktree", "add", "-q", "-b", branch, &wt.to_string_lossy()],
    );
    wt
}

// ---- the compile-time drift guard of the TS test, as a round trip against the hub's own types ----

fn same<S: Serialize, P: Serialize + DeserializeOwned>(s: &S) {
    let a = serde_json::to_string(s).unwrap();
    let p: P = serde_json::from_str(&a).unwrap();
    assert_eq!(
        serde_json::to_string(&p).unwrap(),
        a,
        "the plugin's type drifted from the hub's"
    );
}

#[test]
fn the_plugins_types_agree_with_the_hubs_shapes() {
    use ctxhub_store::knowledge as sk;
    use ctxhub_store::notes as sn;
    use ctxhub_store::queries::common as sc;
    use ctxhub_store::queries::memory as sm;
    use ctxhub_store::queries::search::SearchKind;
    use ctxhub_store::repos as sr;
    let source = sc::Source {
        submission_id: 7,
        repo: Some("his".into()),
        branch: Some("main".into()),
        commit: Some("abc".into()),
        file: "a.cs".into(),
        line: Some(3),
        end_line: Some(4),
        kind: sc::SourceKind::Note,
    };
    let src_json = serde_json::to_value(&source).unwrap();
    same::<_, Value>(&source);
    let note = sm::NoteView {
        id: 1,
        session_id: "s".into(),
        created_at: "2026-11-16T10:00:00.000Z".into(),
        branch: "main".into(),
        commit: "c".into(),
        auto: true,
        dirty: false,
        refs: sn::NoteRefs {
            files: vec!["a.cs".into()],
            symbols: vec![],
            features: vec!["ABF12345".into()],
            tickets: vec![],
        },
        sections: Some(sn::NoteSections {
            doing: "d".into(),
            done: "".into(),
            decisions: "x".into(),
            abandoned: "".into(),
            pointers: "".into(),
            next: "n".into(),
        }),
        later_files: vec!["b.cs".into()],
        stale: sc::Stale::Commits {
            commits: 2,
            index_commit: "i".into(),
        },
        source: source.clone(),
        agent: Some("claude-code".into()),
    };
    same::<_, NoteView>(&note);
    same::<_, NoteView>(&sm::NoteView {
        stale: sc::Stale::Unknown { unknown: true },
        sections: None,
        agent: None,
        ..note.clone()
    });
    let line = sk::KnowledgeLine {
        key: "k".into(),
        kind: "fact".into(),
        title: "t".into(),
        repo: Some("his".into()),
        updated_at: "u".into(),
        source: source.clone(),
    };
    same::<_, KnowledgeLine>(&line);
    same::<_, KnowledgeFileLine>(&sk::KnowledgeFileLine {
        line: line.clone(),
        first_line: "f".into(),
        stale: Some(sc::Stale::Unknown { unknown: true }),
    });
    let state = sm::RepoStateView {
        project: "p".into(),
        repo: "r".into(),
        branch: "main".into(),
        index: Some(sm::IndexInfo {
            commit: "c".into(),
            submitted_at: "s".into(),
        }),
        notes: vec![note.clone()],
        knowledge: vec![line],
        unwritten: vec![sm::Unwritten {
            session_id: "s".into(),
            created_at: "c".into(),
            files: vec!["a".into()],
            source: source.clone(),
        }],
    };
    same::<_, RepoStateView>(&state);
    same::<_, FileView>(&sm::FileView {
        path: "a.cs".into(),
        notes: vec![note.clone()],
        knowledge: vec![],
        commits: vec![sm::FileCommit {
            hash: "h".into(),
            date: "d".into(),
            author: "a".into(),
            message: "m".into(),
            source: source.clone(),
        }],
        features: vec!["F".into()],
        symbols: vec![sm::FileSymbol {
            name: "n".into(),
            kind: "class".into(),
            line: 3,
        }],
    });
    same::<_, RecallItem>(&sm::RecallItem {
        key: "k".into(),
        kind: SearchKind::Knowledge,
        title: "t".into(),
        snippet: "s".into(),
        source: source.clone(),
        note: Some(note),
        body: Some("b".into()),
        item_kind: Some("decision".into()),
        stale: Some(sc::Stale::Commits {
            commits: 1,
            index_commit: "i".into(),
        }),
        refs: Some(sm::RecallRefs {
            files: vec!["a.cs".into()],
        }),
        updated_at: Some("u".into()),
    });
    same::<_, RepoConfig>(&sr::RepoConfig {
        project: "p".into(),
        repo: "r".into(),
        origin: "o".into(),
        local_path: Some("/x".into()),
        conventions: ctxhub_core::config::Conventions::Folder,
        default_branch: "main".into(),
        exclude: vec!["bin/**".into()],
        feature_regex: "x".into(),
    });
    let _ = src_json;
}

// ---- resolveRepo ----

#[test]
fn recognises_a_repo_by_origin_without_ctxhub_json() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN_HIS));
    let ctx = resolve_repo(&root).unwrap();
    assert_eq!(
        (ctx.cfg.project.as_str(), ctx.cfg.repo.as_str()),
        ("medviet", "his")
    );
    let cached = read_json(&root.join(".ctxhub").join("repo.json"));
    assert_eq!(cached["project"], "medviet");
    assert_eq!(cached["server_url"], h.url());
    let at = chrono::DateTime::parse_from_rfc3339(cached["fetched_at"].as_str().unwrap()).unwrap();
    assert!((chrono::Utc::now() - at.with_timezone(&chrono::Utc)).num_milliseconds() < 10_000);
    assert!(exclude_text(&root).split('\n').any(|l| l == ".ctxhub/"));
    resolve_repo(&root);
    assert_eq!(
        exclude_text(&root)
            .split('\n')
            .filter(|l| *l == ".ctxhub/")
            .count(),
        1
    );
}

#[test]
fn uses_ctxhub_json_without_calling_the_hub() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some("https://example.com/other/unknown.git"));
    put(
        &root,
        "ctxhub.json",
        &json!({"project": "p", "repo": "r", "conventions": "generic"}).to_string(),
    );
    h.server.stop();
    let ctx = resolve_repo(&root).unwrap();
    assert_eq!(
        (
            ctx.cfg.project.as_str(),
            ctx.cfg.repo.as_str(),
            ctx.cfg.conventions.as_str(),
            ctx.cfg.default_branch.as_str()
        ),
        ("p", "r", "generic", "main")
    );
    assert_eq!(ctx.head, git(&root, &["rev-parse", "HEAD"]));
}

#[test]
fn unknown_repo_resolves_to_null_and_writes_nothing() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some("https://example.com/org/unknown.git"));
    assert!(resolve_repo(&root).is_none());
    assert!(!root.join(".ctxhub").exists());
    assert!(!exclude_text(&root).contains(".ctxhub"));
}

#[test]
fn a_repo_with_no_origin_resolves_to_null() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    assert!(resolve_repo(&root).is_none());
}

#[test]
fn uses_the_cached_repo_json_when_the_hub_is_down() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN_HIS));
    assert_eq!(resolve_repo(&root).unwrap().cfg.project, "medviet");
    // Stale cache + hub down: still served from the cache.
    age_cache(&root.join(".ctxhub").join("repo.json"), 48);
    h.server.stop();
    assert_eq!(resolve_repo(&root).unwrap().cfg.project, "medviet");
}

#[test]
fn a_fresh_repo_json_is_used_without_asking_the_hub() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN_HIS));
    resolve_repo(&root);
    h.server.stop();
    assert_eq!(resolve_repo(&root).unwrap().cfg.repo, "his");
}

#[test]
fn a_fresh_repo_json_written_by_enrol_is_git_excluded_on_the_next_resolve() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN_HIS));
    put(&root, ".ctxhub/repo.json", &json!({"project": "medviet", "repo": "his", "fetched_at": chrono::Utc::now().to_rfc3339()}).to_string());
    h.server.stop();
    assert_eq!(resolve_repo(&root).unwrap().cfg.repo, "his");
    assert_eq!(git(&root, &["status", "--porcelain", "-uall"]), "");
}

#[test]
fn a_fresh_repo_json_in_a_worktree_is_git_excluded_too() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN_HIS));
    let wt = h.tmp().join("tree");
    git(
        &root,
        &["worktree", "add", "-q", "-b", "side", &wt.to_string_lossy()],
    );
    put(&wt, ".ctxhub/repo.json", &json!({"project": "medviet", "repo": "his", "fetched_at": chrono::Utc::now().to_rfc3339()}).to_string());
    assert_eq!(resolve_repo(&wt).unwrap().cfg.repo, "his");
    assert_eq!(git(&wt, &["status", "--porcelain", "-uall"]), "");
}

/// A forwarding proxy that records the request lines it sees.
fn spy(real_port: u16) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut client) = stream else { break };
            let log = log.clone();
            std::thread::spawn(move || {
                let mut buf = vec![0u8; 16384];
                let n = client.read(&mut buf).unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]).into_owned();
                log.lock()
                    .unwrap()
                    .push(head.lines().next().unwrap_or("").to_string());
                let rewritten = head.replacen("\r\n", "\r\nconnection: close\r\n", 1);
                let Ok(mut real) = TcpStream::connect(("127.0.0.1", real_port)) else {
                    return;
                };
                let _ = real.write_all(rewritten.as_bytes());
                let mut out = Vec::new();
                let _ = real.read_to_end(&mut out);
                let _ = client.write_all(&out);
            });
        }
    });
    (port, seen)
}

#[test]
fn credentials_in_the_origin_url_are_not_sent_to_the_hub_or_kept() {
    let mut h = TestHub::new();
    let (spy_port, seen) = spy(h.server.port);
    h.write_config(&format!("http://127.0.0.1:{spy_port}"), true);
    let root = h.make_repo(Some("https://user:made-up-secret@example.com/org/his.git"));
    let ctx = resolve_repo(&root).unwrap();
    assert_eq!(ctx.cfg.repo, "his");
    let seen = seen.lock().unwrap().join("\n");
    assert!(!seen.is_empty());
    assert!(!seen.contains("made-up-secret"));
    assert_eq!(ctx.cfg.origin, ORIGIN_HIS);
    assert!(
        !std::fs::read_to_string(root.join(".ctxhub").join("repo.json"))
            .unwrap()
            .contains("made-up-secret")
    );
}

#[test]
fn not_a_git_repo_resolves_to_null() {
    let mut h = TestHub::new();
    let plain = h.tmp();
    assert!(resolve_repo(&plain).is_none());
}

#[test]
fn ctxhub_workdir_outside_the_repo_leaves_git_info_exclude_alone() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN_HIS));
    let workdir = h.tmp();
    std::env::set_var("CTXHUB_WORKDIR", &workdir);
    assert_eq!(resolve_repo(&root).unwrap().workdir, workdir);
    assert!(workdir.join("repo.json").exists());
    assert!(!root.join(".ctxhub").exists());
    assert!(!exclude_text(&root).contains(".ctxhub"));
}

#[test]
fn works_from_a_git_worktree() {
    let mut h = TestHub::new();
    let root = h.make_repo(Some(ORIGIN_HIS));
    let wt = h.tmp().join("tree");
    git(
        &root,
        &["worktree", "add", "-q", "-b", "side", &wt.to_string_lossy()],
    );
    let ctx = resolve_repo(&wt).unwrap();
    assert_eq!(ctx.cfg.project, "medviet");
    assert_eq!(ctx.branch, "side");
    let common = git(&wt, &["rev-parse", "--git-common-dir"]);
    let common = if common.starts_with('/') {
        PathBuf::from(common)
    } else {
        wt.join(common)
    };
    assert!(std::fs::read_to_string(common.join("info").join("exclude"))
        .unwrap()
        .contains(".ctxhub/"));
}

// ---- hub() ----

#[test]
fn hub_returns_null_within_2_s_when_the_server_never_answers() {
    let h = TestHub::new();
    let silent = Silent::start(None);
    h.write_config(&format!("http://127.0.0.1:{}", silent.port), true);
    let t0 = Instant::now();
    assert!(hub(Method::Get, "/api/state?project=a&repo=b", None, 2000).is_none());
    assert!(t0.elapsed() < Duration::from_millis(2300)); // a network timeout, not CPU work: the TS bound in every profile
}

#[test]
fn hub_returns_null_on_401_and_on_connection_refused() {
    let mut h = TestHub::new();
    std::fs::write(h.config_dir.join("token"), "wrong-token").unwrap();
    assert!(hub(Method::Get, "/api/state?project=a&repo=b", None, 2000).is_none());
    h.write_config(&h.url(), true);
    let dead = h.server.port;
    h.server.stop();
    h.write_config(&format!("http://127.0.0.1:{dead}"), true);
    assert!(hub(Method::Get, "/api/repo?origin=x", None, 2000).is_none());
}

#[test]
fn hub_makes_no_call_without_a_config_or_a_token() {
    let h = TestHub::new();
    let counting = Silent::start(None);
    h.write_config(&format!("http://127.0.0.1:{}", counting.port), false);
    std::fs::remove_file(h.config_dir.join("token")).unwrap();
    assert!(hub(Method::Get, "/x", None, 2000).is_none());
    std::fs::remove_file(h.config_dir.join("config.json")).unwrap();
    std::fs::write(h.config_dir.join("token"), &h.token).unwrap();
    assert!(hub(Method::Get, "/x", None, 2000).is_none());
    assert_eq!(*counting.requests.lock().unwrap(), 0);
}

#[test]
fn ctxhub_token_overrides_the_token_file() {
    let h = TestHub::new();
    std::fs::write(h.config_dir.join("token"), "wrong-token").unwrap();
    std::env::set_var("CTXHUB_TOKEN", &h.token);
    let got = hub(
        Method::Get,
        "/api/repo?origin=https%3A%2F%2Fexample.com%2Forg%2Fhis.git",
        None,
        2000,
    )
    .unwrap();
    assert_eq!(got["project"], "medviet");
}

// ---- journal ----

#[test]
fn two_sessions_keep_separate_journals() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    let ctx = ctx_of(&root, h.tmp().join(".ctxhub"));
    let s1 = start_journal(&ctx, "s1");
    start_journal(&ctx, "s2");
    assert_eq!(names(&ctx.workdir.join("sessions")), ["s1.json", "s2.json"]);
    assert_eq!(s1.start_head, "h1");
    save_journal(
        &ctx,
        &Journal {
            edited: vec!["a.cs".into()],
            ..s1
        },
    );
    assert_eq!(load_journal(&ctx, "s1").unwrap().edited, ["a.cs"]);
    assert!(load_journal(&ctx, "s2").unwrap().edited.is_empty());
    assert!(load_journal(&ctx, "nope").is_none());
}

#[test]
fn start_journal_records_files_that_are_already_dirty() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    put(&root, "a.txt", "changed");
    put(&root, "new.txt", "n");
    let mut j = start_journal(&ctx_of(&root, h.tmp().join(".ctxhub")), "s1");
    j.start_dirty.sort();
    assert_eq!(j.start_dirty, ["a.txt", "new.txt"]);
}

#[test]
fn start_journal_returns_an_existing_journal_unchanged() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    let ctx = ctx_of(&root, h.tmp().join(".ctxhub"));
    let first = start_journal(&ctx, "s1");
    save_journal(
        &ctx,
        &Journal {
            edited: vec!["a.cs".into()],
            injected: vec!["k1".into()],
            file_hinted: vec!["a.cs".into()],
            last_note_at: Some("t".into()),
            noted_files: vec!["a.cs".into()],
            noted_head: Some("h".into()),
            ..first
        },
    );
    let again = start_journal(&ctx, "s1");
    assert_eq!(again.edited, ["a.cs"]);
    assert_eq!(again.injected, ["k1"]);
    assert_eq!(again.noted_head.as_deref(), Some("h"));
    assert_eq!(load_journal(&ctx, "s1").unwrap(), again);
}

#[test]
fn start_dirty_holds_plain_paths_for_renames_spaces_and_non_ascii_names() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    put(&root, "old name.txt", "o");
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "more"]);
    git(&root, &["mv", "old name.txt", "new name.txt"]);
    put(&root, "có dấu.txt", "v");
    put(&root, "a b.txt", "s");
    let mut j = start_journal(&ctx_of(&root, h.tmp().join(".ctxhub")), "s1");
    j.start_dirty.sort();
    let mut want = vec!["a b.txt", "có dấu.txt", "new name.txt"];
    want.sort();
    assert_eq!(j.start_dirty, want);
}

#[test]
fn save_journal_never_throws() {
    let mut h = TestHub::new();
    let base = h.tmp();
    std::fs::write(base.join(".ctxhub"), "a file where the workdir should be").unwrap();
    let root = h.make_repo(None);
    let ctx = ctx_of(&root, base.join(".ctxhub"));
    assert!(!save_journal(
        &ctx,
        &Journal {
            session_id: "s1".into(),
            ..Default::default()
        }
    ));
}

#[test]
fn session_id_with_path_characters_cannot_escape_the_sessions_dir() {
    let mut h = TestHub::new();
    let base = h.tmp();
    let root = h.make_repo(None);
    let ctx = ctx_of(&root, base.join(".ctxhub"));
    start_journal(&ctx, "../x");
    start_journal(&ctx, &"a/b\\c".repeat(40));
    assert!(!base.join("x.json").exists());
    let files = names(&ctx.workdir.join("sessions"));
    assert_eq!(files.len(), 2);
    let ok = regex::Regex::new(r"^[A-Za-z0-9_-]{1,100}\.json$").unwrap();
    for f in &files {
        assert!(ok.is_match(f), "{f}");
    }
    assert_eq!(load_journal(&ctx, "../x").unwrap().session_id, "../x");
    assert!(!names(&ctx.workdir.join("sessions"))
        .iter()
        .any(|f| f.ends_with(".tmp")));
}

// ---- outbox ----

#[test]
fn the_2_s_budget_covers_the_whole_flush_when_the_hub_never_answers() {
    // First request is answered with an error after 1 s, later ones never: a per-call timeout alone would allow 3 s.
    let mut h = TestHub::new();
    let silent = Silent::start(Some(Duration::from_millis(1000)));
    h.write_config(&format!("http://127.0.0.1:{}", silent.port), true);
    let root = h.make_repo(None);
    let ctx = ctx_of(&root, h.tmp().join(".ctxhub"));
    outbox_add(&ctx, &note());
    outbox_add(
        &ctx,
        &WorkNoteInput {
            session_id: "s2".into(),
            ..note()
        },
    );
    let t0 = Instant::now();
    assert_eq!(outbox_flush(&ctx), 0);
    assert!(t0.elapsed() < Duration::from_millis(2300)); // a network timeout, not CPU work: the TS bound in every profile
    assert_eq!(names(&ctx.workdir.join("outbox")).len(), 2);
}

#[test]
fn keeps_a_note_when_the_hub_is_down_and_sends_it_later() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    let ctx = ctx_of(&root, h.tmp().join(".ctxhub"));
    let port = h.server.port;
    h.server.stop();
    h.write_config(&format!("http://127.0.0.1:{port}"), true);
    outbox_add(&ctx, &note());
    assert_eq!(outbox_flush(&ctx), 0);
    assert_eq!(names(&ctx.workdir.join("outbox")).len(), 1);

    h.restart_with_new_hub();
    let enrolled = hub(
        Method::Post,
        "/api/repos",
        Some(
            &json!({"project": "medviet", "repo": "his", "origin": "git@example.com:org/his.git", "conventions": "his-server", "default_branch": "main", "exclude": [], "feature_regex": ""}),
        ),
        2000,
    );
    assert!(enrolled.is_some());
    assert_eq!(outbox_flush(&ctx), 1);
    assert_eq!(names(&ctx.workdir.join("outbox")).len(), 0);
    assert_eq!(outbox_flush(&ctx), 0);
}

// ---- resolveRepo for a repo without a remote ----

#[test]
fn a_repo_without_an_origin_is_recognised_by_its_real_path_and_the_cache_keeps_the_path() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    enrol_by_path("nogit", &root);
    let ctx = resolve_repo(&root).unwrap();
    assert_eq!(
        (
            ctx.cfg.project.as_str(),
            ctx.cfg.repo.as_str(),
            ctx.cfg.origin.as_str()
        ),
        ("medviet", "nogit", "")
    );
    assert_eq!(
        ctx.cfg.local_path.as_deref(),
        Some(root.to_string_lossy().as_ref())
    );
    let cached = read_json(&root.join(".ctxhub").join("repo.json"));
    assert_eq!(
        (cached["repo"].as_str(), cached["local_path"].as_str()),
        (Some("nogit"), Some(root.to_string_lossy().as_ref()))
    );
    h.server.stop();
    assert_eq!(resolve_repo(&root).unwrap().cfg.repo, "nogit"); // the fresh cache answers
}

#[test]
fn a_symlinked_path_to_the_repo_resolves_to_the_same_repo() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    enrol_by_path("nogit", &root);
    let link = h.tmp().join("link");
    std::os::unix::fs::symlink(&root, &link).unwrap();
    let ctx = resolve_repo(&link).unwrap();
    assert_eq!(ctx.cfg.repo, "nogit");
    assert_eq!(ctx.root, root);
}

#[test]
fn a_cache_copied_to_another_folder_is_not_trusted_for_that_folder() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    enrol_by_path("nogit", &root);
    resolve_repo(&root);
    let copy = h.make_repo(None);
    std::fs::create_dir_all(copy.join(".ctxhub")).unwrap();
    std::fs::copy(
        root.join(".ctxhub").join("repo.json"),
        copy.join(".ctxhub").join("repo.json"),
    )
    .unwrap();
    assert!(resolve_repo(&copy).is_none());
}

#[test]
fn a_repo_enrolled_by_path_that_later_gains_a_remote_is_still_found() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    enrol_by_path("nogit", &root);
    resolve_repo(&root);
    git(
        &root,
        &[
            "remote",
            "add",
            "origin",
            "https://example.com/org/new-remote.git",
        ],
    );
    age_cache(&root.join(".ctxhub").join("repo.json"), 48); // stale: the hub is asked again
    assert_eq!(resolve_repo(&root).unwrap().cfg.repo, "nogit");
}

#[test]
fn a_linked_worktree_resolves_to_the_main_repo_and_its_cache_names_the_main_path() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    enrol_by_path("nogit", &root);
    let wt = worktree_of(&mut h, &root, "side");
    let ctx = resolve_repo(&wt).unwrap();
    assert_eq!(
        (
            ctx.root.as_path(),
            ctx.branch.as_str(),
            ctx.cfg.repo.as_str()
        ),
        (wt.as_path(), "side", "nogit")
    );
    assert_eq!(
        ctx.cfg.local_path.as_deref(),
        Some(root.to_string_lossy().as_ref())
    );
    let cached = read_json(&wt.join(".ctxhub").join("repo.json"));
    assert_eq!(
        (cached["repo"].as_str(), cached["local_path"].as_str()),
        (Some("nogit"), Some(root.to_string_lossy().as_ref()))
    );
    h.server.stop();
    assert_eq!(resolve_repo(&wt).unwrap().cfg.repo, "nogit"); // the fresh cache answers without the hub
}

#[test]
fn a_worktree_whose_main_repo_is_not_enrolled_stays_silent() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    let wt = worktree_of(&mut h, &root, "side");
    assert!(resolve_repo(&wt).is_none());
    assert!(!wt.join(".ctxhub").join("repo.json").exists());
}

#[test]
fn a_copied_folder_of_a_remoteless_repo_is_still_a_different_repo() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    enrol_by_path("nogit", &root);
    assert_eq!(resolve_repo(&root).unwrap().cfg.repo, "nogit");
    let copy = h.tmp().join("copy");
    let status = std::process::Command::new("cp")
        .arg("-R")
        .arg(&root)
        .arg(&copy)
        .status()
        .unwrap(); // its own .git folder, and the cache with it
    assert!(status.success());
    assert!(resolve_repo(&copy).is_none());
}

#[test]
fn a_worktree_enrolled_under_its_own_path_before_worktrees_shared_an_identity_does_not_disturb_the_main_repo(
) {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    let wt = worktree_of(&mut h, &root, "side");
    enrol_by_path("nogit", &root);
    enrol_by_path("old-worktree", &wt);
    assert_eq!(resolve_repo(&root).unwrap().cfg.repo, "nogit");
    assert_eq!(resolve_repo(&wt).unwrap().cfg.repo, "nogit");
}

#[test]
fn the_main_worktree_lookup_starts_no_process_on_the_hot_path() {
    let mut h = TestHub::new();
    let root = h.make_repo(None);
    let wt = worktree_of(&mut h, &root, "side");
    let bare = h.tmp().join("r.git");
    git(
        &root,
        &[
            "clone",
            "-q",
            "--bare",
            &root.to_string_lossy(),
            &bare.to_string_lossy(),
        ],
    );
    let bare_wt = h.tmp().join("b");
    git(
        &bare,
        &["worktree", "add", "-q", &bare_wt.to_string_lossy(), "main"],
    );
    let before = spawn_count();
    assert_eq!(main_worktree_root(&wt), root);
    assert_eq!(main_worktree_root(&root), root);
    assert_eq!(
        main_worktree_root(&bare_wt),
        std::fs::canonicalize(&bare).unwrap()
    ); // the git directory of a bare repo is its identity
    assert_eq!(spawn_count(), before, "a process was started");
}

// ---- hooks in a path-enrolled repo ----

fn enrolled(h: &mut TestHub) -> PathBuf {
    let root = h.make_repo(None);
    assert!(enrol_by_path("nogit", &root).is_some());
    root
}

fn nogit_note(over: Value) -> Value {
    let mut n = note_input(1, json!({}));
    n["repo"] = json!("nogit");
    for (k, v) in over.as_object().unwrap() {
        n[k] = v.clone();
    }
    n
}

#[test]
fn session_start_in_a_path_enrolled_repo_injects_the_state_block() {
    let mut h = TestHub::new();
    let root = enrolled(&mut h);
    h.post_note(&nogit_note(json!({})));
    let run = h.run_hook(&session_start(&root, "sess-a", "startup"));
    assert_eq!(run.code, 0);
    let text = context_of(&run.stdout).unwrap();
    assert!(text.contains("medviet/nogit"), "{text}");
    assert!(text.contains("Đang làm dở số 1"), "{text}");
}

#[test]
fn a_session_in_a_linked_worktree_of_a_remoteless_repo_gets_the_main_repos_notes() {
    let mut h = TestHub::new();
    let root = enrolled(&mut h);
    let wt = h.tmp().join("side");
    git(
        &root,
        &["worktree", "add", "-q", "-b", "side", &wt.to_string_lossy()],
    );
    h.post_note(&nogit_note(json!({"branch": "main"})));
    let mut second = note_input(2, json!({}));
    second["repo"] = json!("nogit");
    second["branch"] = json!("side");
    h.post_note(&second);
    let run = h.run_hook_env(
        &session_start(&wt, "sess-w", "startup"),
        &[("CTXHUB_WORKDIR", "")],
    ); // the worktree keeps its own .ctxhub/
    assert_eq!(run.code, 0);
    let text = context_of(&run.stdout).unwrap();
    assert!(text.contains("medviet/nogit"), "{text}");
    // "- <date> <branch> @<commit>": the worktree's own branch first, then the main repo's
    let re = regex::Regex::new(r"(?m)^(?:\[[^\]]+\] )?- \S+ (\S+) @").unwrap();
    let branches: Vec<String> = re.captures_iter(&text).map(|c| c[1].to_string()).collect();
    assert_eq!(branches, vec!["side", "main"], "{text}");
    // the pending-note file line names a file under the worktree's .ctxhub/ and is the one allowed path
    let notes_dir = wt
        .join(".ctxhub")
        .join("notes")
        .to_string_lossy()
        .into_owned();
    let rest = text
        .split('\n')
        .filter(|l| !l.contains(&notes_dir))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!rest.contains(&*root.to_string_lossy()), "{rest}");
    assert!(!rest.contains(&*wt.to_string_lossy()), "{rest}");
}

#[test]
fn the_absolute_path_is_not_in_the_state_block_the_recall_block_or_a_submitted_note() {
    let mut h = TestHub::new();
    let root = enrolled(&mut h);
    h.post_note(&nogit_note(json!({"sections": {"doing": "billing export", "done": "", "decisions": "", "abandoned": "", "pointers": "", "next": "billing export"}})));
    let start = h.run_hook(&session_start(&root, "sess-a", "startup"));
    h.run_hook(&json!({"session_id": "sess-a", "cwd": root.to_string_lossy(), "hook_event_name": "PostToolUse", "tool_name": "Edit", "tool_input": {"file_path": root.join("a.txt").to_string_lossy()}}));
    let recall = h.run_hook(&prompt(&root, "continue the billing export", "sess-a"));
    assert!(context_of(&recall.stdout).is_some());
    h.run_stop(&json!({"session_id": "sess-a", "cwd": root.to_string_lossy(), "hook_event_name": "Stop", "stop_hook_active": false}));
    let state = h
        .call_get("/api/state?project=medviet&repo=nogit&branch=main")
        .to_string();
    // The pending-note file line names a file under the repo's .ctxhub/; that line is the one allowed path.
    let notes = h.workdir.join("notes").to_string_lossy().into_owned();
    let strip = |s: String| {
        s.split('\n')
            .filter(|l| !l.contains(&notes))
            .collect::<Vec<_>>()
            .join("\n")
    };
    let root_s = root.to_string_lossy().into_owned();
    for out in [
        strip(context_of(&start.stdout).unwrap()),
        strip(context_of(&recall.stdout).unwrap()),
        state,
    ] {
        assert!(!out.contains(&root_s), "{out}");
    }
}
