//! Port of tests/plugin-multi-repo.test.ts
mod common;

use common::{
    context_of, git, init_repo, note_input, plain_lines, prompt, put, session_start, tool, HookRun,
    Silent, TestHub, FEATURE, ORIGIN,
};
use ctxhub_core::config::workdir_of;
use ctxhub_plugin::repo::repo_root_of;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

const KHO_ORIGIN: &str = "git@example.com:org/kho.git";
const STATE_BYTES: usize = 4096;
const FILE_HINT_BYTES: usize = 1024;
const TITLES: [&str; 6] = [
    "Đang làm dở",
    "Đã xong",
    "Quyết định và lý do",
    "Đã thử rồi bỏ",
    "Chỗ cần biết",
    "Bước tiếp theo",
];

/// Each repo keeps its own `.ctxhub/` (no CTXHUB_WORKDIR), as on the owner's machine with many checkouts under one folder.
const ENV: [(&str, &str); 1] = [("CTXHUB_WORKDIR", "")];

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

struct Fx {
    h: TestHub,
    parent: PathBuf,
    his: PathBuf,
    kho: PathBuf,
}

/// A git repo at `parent/name`; a fresh lock stands in for a running index job, so no background job outlives the test.
fn child(parent: &Path, name: &str, origin: Option<&str>) -> PathBuf {
    let root = parent.join(name);
    std::fs::create_dir_all(&root).unwrap();
    init_repo(&root, origin);
    lock_index(&root);
    root
}

fn lock_index(root: &Path) {
    std::fs::create_dir_all(workdir_of(root)).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis();
    std::fs::write(
        workdir_of(root).join("indexing.json"),
        json!({"head": "x", "at": now}).to_string(),
    )
    .unwrap();
}

fn fx() -> Fx {
    let mut h = TestHub::new();
    h.call_post("/api/repos", &json!({"project": "example", "repo": "kho", "origin": KHO_ORIGIN, "conventions": "generic", "default_branch": "main", "exclude": [], "feature_regex": ""}));
    let parent = h.tmp();
    let his = child(&parent, "his", Some(ORIGIN));
    let kho = child(&parent, "kho", Some(KHO_ORIGIN));
    Fx {
        h,
        parent,
        his,
        kho,
    }
}

fn edit(h: &TestHub, cwd: &Path, file: &Path) -> HookRun {
    h.run_hook_env(&tool(cwd, "Edit", &s(file), "sess-a"), &ENV)
}

fn read(h: &TestHub, cwd: &Path, file: &Path) -> HookRun {
    h.run_hook_env(&tool(cwd, "Read", &s(file), "sess-a"), &ENV)
}

fn read_s(h: &TestHub, cwd: &Path, file: &Path, session: &str) -> HookRun {
    h.run_hook_env(&tool(cwd, "Read", &s(file), session), &ENV)
}

fn journal_path(root: &Path) -> PathBuf {
    workdir_of(root).join("sessions").join("sess-a.json")
}

fn journal_of(root: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(journal_path(root)).unwrap()).unwrap()
}

fn has_journal(root: &Path) -> bool {
    journal_path(root).exists()
}

fn note_on(repo: &str, file: &str, n: i64) -> Value {
    note_input(
        n,
        json!({"repo": repo, "refs": {"files": [file], "symbols": [], "features": [], "tickets": []}, "sections": {"doing": "đang làm", "done": "", "decisions": format!("Giữ nguyên chữ ký hàm số {n}"), "abandoned": "", "pointers": "", "next": ""}}),
    )
}

fn files(v: &Value) -> Vec<String> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap().to_string())
        .collect()
}

fn ctx(run: &HookRun) -> String {
    context_of(&run.stdout).unwrap_or_else(|| panic!("no context: {:?}", run))
}

fn branch_order(block: &str) -> Vec<String> {
    let re = regex::Regex::new(r"(?m)^(?:\[[^\]]+\] )?- \S+ (\S+) @").unwrap();
    re.captures_iter(block).map(|c| c[1].to_string()).collect()
}

// ---- repo of a touched file ----

#[test]
fn repo_root_of_finds_the_nearest_root_nested_repo_folder_root_none() {
    let dir = tempfile::tempdir().unwrap();
    let parent = std::fs::canonicalize(dir.path()).unwrap();
    let his = parent.join("his");
    std::fs::create_dir_all(&his).unwrap();
    init_repo(&his, Some("git@example.com:org/his.git"));
    std::fs::create_dir_all(his.join("inner").join(".git")).unwrap();
    std::fs::create_dir_all(his.join("inner").join("src")).unwrap();
    assert_eq!(
        repo_root_of(&his.join("inner").join("src").join("x.cs")),
        Some(his.join("inner"))
    );
    assert_eq!(
        repo_root_of(&his.join("src").join("a.cs")),
        Some(his.clone())
    ); // a directory that does not exist yet
    let folder = parent.join("docs");
    put(&folder, ".ctxhub/repo.json", "{}");
    assert_eq!(repo_root_of(&folder.join("a").join("b.txt")), Some(folder));
    assert_eq!(repo_root_of(&parent.join("loose.txt")), None);
}

#[test]
fn a_session_in_the_parent_folder_journals_each_edit_in_the_repo_that_holds_the_file() {
    let f = fx();
    assert_eq!(
        edit(&f.h, &f.parent, &f.his.join("src").join("a.cs")).code,
        0
    );
    assert_eq!(
        edit(&f.h, &f.parent, &f.kho.join("lib").join("b.ts")).code,
        0
    );
    assert_eq!(journal_of(&f.his)["edited"], json!(["src/a.cs"]));
    assert_eq!(journal_of(&f.kho)["edited"], json!(["lib/b.ts"]));
}

#[test]
fn the_first_touch_of_another_repo_injects_its_state_block_once() {
    let f = fx();
    let first = read(&f.h, &f.parent, &f.his.join("a.txt"));
    assert_eq!(first.code, 0);
    let text = ctx(&first);
    assert!(
        text.contains("# Context Hub: example/his nhánh main"),
        "{text}"
    );
    assert!(text.contains("ghi chú làm việc của phiên này"), "{text}");
    assert!(text.len() <= STATE_BYTES);
    assert_eq!(read(&f.h, &f.parent, &f.his.join("b.txt")).stdout, "");
    // another repo has its own first touch
    assert!(
        ctx(&read(&f.h, &f.parent, &f.kho.join("a.txt"))).contains("# Context Hub: example/kho")
    );
}

#[test]
fn the_state_block_and_the_file_hint_come_together_on_a_first_touch_each_within_its_cap() {
    let f = fx();
    for n in 1..=30 {
        f.h.post_note(&note_on("his", "src/x.cs", n));
    }
    let text = ctx(&read(&f.h, &f.parent, &f.his.join("src").join("x.cs")));
    let hint_at = text.find("# Context Hub: src/x.cs").expect(&text);
    assert!(plain_lines(&text)[0].starts_with("# Context Hub: example/his"));
    assert!(hint_at > 0);
    assert!(text[..hint_at].trim_end().len() <= STATE_BYTES);
    assert!(text[hint_at..].len() <= FILE_HINT_BYTES);
    assert_eq!(journal_of(&f.his)["file_hinted"], json!(["src/x.cs"]));
}

#[test]
fn a_file_in_a_nested_repo_belongs_to_the_nested_repo_not_to_the_enrolled_parent() {
    let f = fx();
    // kho checked out inside his; and an unknown repo inside his
    let inner = f.his.join("vendor").join("kho");
    std::fs::create_dir_all(&inner).unwrap();
    init_repo(&inner, Some(KHO_ORIGIN));
    let unknown = f.his.join("vendor").join("other");
    std::fs::create_dir_all(&unknown).unwrap();
    init_repo(&unknown, Some("git@example.com:org/other.git"));
    f.h.post_note(&note_on("his", "vendor/other/x.cs", 1));
    f.h.run_hook_env(&session_start(&f.his, "sess-a", "startup"), &ENV);

    assert_eq!(edit(&f.h, &f.his, &inner.join("x.cs")).code, 0);
    assert_eq!(edit(&f.h, &f.his, &unknown.join("x.cs")).stdout, "");
    assert_eq!(read(&f.h, &f.his, &unknown.join("x.cs")).stdout, "");
    assert_eq!(journal_of(&f.his)["edited"], json!([]));
    assert_eq!(journal_of(&f.his)["file_hinted"], json!([]));
    assert_eq!(journal_of(&inner)["edited"], json!(["x.cs"]));
    assert!(!has_journal(&unknown));
}

#[test]
fn a_file_outside_every_known_root_prints_nothing_and_writes_nothing() {
    let f = fx();
    let loose = f.parent.join("notes");
    std::fs::create_dir(&loose).unwrap();
    let names = |d: &Path| -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    };
    let before = names(&f.h.config_dir);
    for run in [
        edit(&f.h, &f.parent, &loose.join("x.md")),
        read(&f.h, &f.parent, &loose.join("x.md")),
        edit(&f.h, &f.parent, Path::new("/x.md")),
    ] {
        assert_eq!(run.code, 0);
        assert_eq!(run.stdout, "");
    }
    assert!(names(&loose).is_empty());
    assert!(!f.h.config_dir.join("sessions").exists());
    assert_eq!(names(&f.h.config_dir), before);
    assert!(!has_journal(&f.his));
}

#[test]
fn prompt_recall_in_the_parent_folder_searches_the_last_touched_repo_and_nothing_before_any_touch()
{
    let f = fx();
    f.h.post_note(&note_input(1, json!({"repo": "kho", "refs": {"files": ["F1.cs"], "symbols": [], "features": [FEATURE], "tickets": []}, "sections": {"doing": format!("Làm xong {FEATURE} ở kho"), "done": "", "decisions": "", "abandoned": "", "pointers": "", "next": ""}})));
    let ask = || {
        f.h.run_hook_env(
            &prompt(&f.parent, &format!("Sửa tiếp {FEATURE} giúp tôi"), "sess-a"),
            &ENV,
        )
    };
    let none = ask();
    assert_eq!(none.code, 0);
    assert_eq!(none.stdout, "");

    read(&f.h, &f.parent, &f.his.join("a.txt"));
    // only his is touched: kho's item is not for this session (R28)
    assert_eq!(ask().stdout, "");
    f.h.post_note(&note_input(2, json!({"repo": "his", "refs": {"files": ["F2.cs"], "symbols": [], "features": [FEATURE], "tickets": []}, "sections": {"doing": format!("Làm xong {FEATURE} ở his"), "done": "", "decisions": "", "abandoned": "", "pointers": "", "next": ""}})));
    let his_only = ctx(&ask());
    assert!(
        his_only.contains(&format!("Làm xong {FEATURE} ở his")),
        "{his_only}"
    );
    assert!(!his_only.contains("ở kho"));
    assert_eq!(journal_of(&f.his)["injected"].as_array().unwrap().len(), 1);

    read(&f.h, &f.parent, &f.kho.join("a.txt"));
    // both are touched now: kho's item comes, his item is not shown twice
    let both = ctx(&ask());
    assert!(
        both.contains(&format!("Làm xong {FEATURE} ở kho")),
        "{both}"
    );
    assert!(!both.contains("ở his"));
    assert_eq!(journal_of(&f.kho)["injected"].as_array().unwrap().len(), 1);
    assert_eq!(journal_of(&f.his)["injected"].as_array().unwrap().len(), 1);
    assert_eq!(ask().stdout, "");
}

#[test]
fn a_state_block_whose_fetch_failed_comes_on_a_later_touch_at_most_one_try_a_minute() {
    let f = fx();
    read(&f.h, &f.parent, &f.his.join("a.txt")); // resolves and caches the repo while the hub is up
    let later = f.h.config_dir.join("sessions").join("sess-b.json");
    f.h.write_config("http://127.0.0.1:1", true); // hub down
    let down = read_s(&f.h, &f.parent, &f.his.join("b.txt"), "sess-b");
    assert_eq!(down.code, 0);
    assert_eq!(down.stdout, "");
    f.h.write_config(&f.h.url(), true);
    assert_eq!(
        read_s(&f.h, &f.parent, &f.his.join("c.txt"), "sess-b").stdout,
        ""
    ); // tried less than a minute ago
    let mut ix: Value = serde_json::from_str(&std::fs::read_to_string(&later).unwrap()).unwrap();
    let two_minutes_ago = (chrono::Utc::now() - chrono::Duration::minutes(2))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    for (_, e) in ix["roots"].as_object_mut().unwrap() {
        if e.get("state_tried_at").is_some_and(|v| !v.is_null()) {
            e["state_tried_at"] = json!(two_minutes_ago);
        }
    }
    std::fs::write(&later, ix.to_string()).unwrap();
    assert!(
        ctx(&read_s(&f.h, &f.parent, &f.his.join("d.txt"), "sess-b"))
            .contains("# Context Hub: example/his")
    );
    assert_eq!(
        read_s(&f.h, &f.parent, &f.his.join("e.txt"), "sess-b").stdout,
        ""
    );
}

#[test]
fn with_the_hub_down_a_repo_never_resolved_is_not_silenced_and_a_cached_repo_still_journals() {
    let f = fx();
    f.h.write_config("http://127.0.0.1:1", true);
    let down = edit(&f.h, &f.parent, &f.his.join("x.cs"));
    assert_eq!(down.code, 0);
    assert_eq!(down.stdout, "");
    assert!(down.ms < common::budget_ms(2000) as u128, "{} ms", down.ms);
    assert!(!has_journal(&f.his)); // no project/repo to journal under
    f.h.write_config(&f.h.url(), true);
    edit(&f.h, &f.parent, &f.his.join("y.cs")); // hub back: resolved at once, not silenced
    assert_eq!(journal_of(&f.his)["edited"], json!(["y.cs"]));

    f.h.write_config("http://127.0.0.1:1", true); // his now has a fresh cache
    let cached = edit(&f.h, &f.parent, &f.his.join("z.cs"));
    assert_eq!(cached.code, 0);
    assert_eq!(cached.stdout, "");
    assert!(
        cached.ms < common::budget_ms(2000) as u128,
        "{} ms",
        cached.ms
    );
    assert_eq!(journal_of(&f.his)["edited"], json!(["y.cs", "z.cs"]));
}

#[test]
fn a_session_opened_inside_a_repo_behaves_as_before() {
    let f = fx();
    f.h.post_note(&note_on("his", "src/x.cs", 1));
    let start = ctx(&f
        .h
        .run_hook_env(&session_start(&f.his, "sess-a", "startup"), &ENV));
    assert!(start.contains("# Context Hub: example/his"), "{start}");
    let hint = ctx(&read(&f.h, &f.his, &f.his.join("src").join("x.cs")));
    assert!(
        plain_lines(&hint)[0].starts_with("# Context Hub: src/x.cs"),
        "{hint}"
    );
    assert!(!hint.contains("example/his"));
    assert_eq!(edit(&f.h, &f.his, &f.his.join("b.cs")).stdout, "");
    assert_eq!(journal_of(&f.his)["edited"], json!(["b.cs"]));
    // the session index has the session repo, owner-only
    let dir = f.h.config_dir.join("sessions");
    assert!(std::fs::read_to_string(dir.join("sess-a.json"))
        .unwrap()
        .contains(&s(&f.his)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            std::fs::metadata(dir.join("sess-a.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

// ---- work notes for every touched repo ----

fn stop_in(h: &TestHub, cwd: &Path, active: bool) -> HookRun {
    h.run_stop_env(&json!({"session_id": "sess-a", "cwd": s(cwd), "hook_event_name": "Stop", "stop_hook_active": active}), &ENV)
}

/// A git repo `parent/name` that the hub knows as example/<name>.
fn enrolled_child(f: &Fx, name: &str) -> PathBuf {
    let origin = format!("git@example.com:org/{name}.git");
    f.h.call_post("/api/repos", &json!({"project": "example", "repo": name, "origin": origin, "conventions": "generic", "default_branch": "main", "exclude": [], "feature_regex": ""}));
    child(&f.parent, name, Some(&origin))
}

fn note_path(root: &Path) -> PathBuf {
    workdir_of(root).join("notes").join("sess-a.md")
}

fn write_note(root: &Path, done: &str) {
    std::fs::create_dir_all(workdir_of(root).join("notes")).unwrap();
    let text = TITLES
        .iter()
        .map(|t| format!("## {t}\n{}\n", if *t == "Đã xong" { done } else { "" }))
        .collect::<Vec<_>>()
        .join("\n");
    std::fs::write(note_path(root), text).unwrap();
}

fn state_of(h: &TestHub, repo: &str) -> Value {
    h.call_get(&format!(
        "/api/state?project=example&repo={repo}&branch=main"
    ))
}

fn outbox_of(root: &Path) -> usize {
    std::fs::read_dir(workdir_of(root).join("outbox"))
        .map(|d| d.count())
        .unwrap_or(0)
}

fn reason_of(run: &HookRun) -> String {
    let v: Value = serde_json::from_str(run.stdout.trim()).unwrap_or_else(|_| panic!("{:?}", run));
    v["reason"].as_str().unwrap().to_string()
}

fn wait_for(read: impl Fn() -> Vec<Value>) -> Vec<Value> {
    let end = std::time::Instant::now() + Duration::from_millis(6000);
    while std::time::Instant::now() < end {
        let n = read();
        if !n.is_empty() {
            return n;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    read()
}

fn arr(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

fn set_last_note(root: &Path, ago_minutes: i64) {
    let mut j = journal_of(root);
    j["last_note_at"] = json!(
        (chrono::Utc::now() - chrono::Duration::minutes(ago_minutes))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    );
    std::fs::write(journal_path(root), j.to_string()).unwrap();
}

#[test]
fn one_stop_asks_once_for_two_repos_and_names_both_note_files() {
    let f = fx();
    edit(&f.h, &f.parent, &f.his.join("src").join("a.cs"));
    edit(&f.h, &f.parent, &f.kho.join("lib").join("b.ts"));
    edit(&f.h, &f.parent, &f.kho.join("lib").join("c.ts"));
    let run = stop_in(&f.h, &f.parent, false);
    assert_eq!(run.code, 0);
    let lines: Vec<&str> = run.stdout.trim().split('\n').collect();
    assert_eq!(lines.len(), 1);
    let out: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(out["decision"], "block");
    let reason = out["reason"].as_str().unwrap();
    assert!(
        reason.contains(&format!(
            "example/his: 1 file → {}",
            note_path(&f.his).display()
        )),
        "{reason}"
    );
    assert!(
        reason.contains(&format!(
            "example/kho: 2 file → {}",
            note_path(&f.kho).display()
        )),
        "{reason}"
    );
    assert_eq!(reason.matches("2.000 ký tự").count(), 1); // the shared instructions come once
    assert!(journal_of(&f.his)["last_note_at"].is_string());
    assert!(journal_of(&f.kho)["last_note_at"].is_string());
    assert_eq!(stop_in(&f.h, &f.parent, false).stdout, "");
}

#[test]
fn both_notes_are_submitted_on_the_next_stop_each_with_its_own_files_only() {
    let f = fx(); // the secret scan is in-process in the Rust hook (no install_dir to point at)
    edit(&f.h, &f.parent, &f.his.join("src").join("a.cs"));
    edit(&f.h, &f.parent, &f.kho.join("lib").join("b.ts"));
    write_note(&f.his, "xong his\nPassword=Abc12345;");
    write_note(&f.kho, "xong kho");
    let run = stop_in(&f.h, &f.parent, true);
    assert_eq!(run.stdout, "");
    let h1 = state_of(&f.h, "his")["notes"][0].clone();
    let k1 = state_of(&f.h, "kho")["notes"][0].clone();
    assert_eq!(h1["refs"]["files"], json!(["src/a.cs"]));
    assert_eq!(h1["branch"], "main");
    assert!(h1["sections"]["done"]
        .as_str()
        .unwrap()
        .contains("xong his"));
    assert!(!h1["sections"]["done"]
        .as_str()
        .unwrap()
        .contains("Abc12345"));
    assert_eq!(k1["refs"]["files"], json!(["lib/b.ts"]));
    assert_eq!(k1["sections"]["done"], "xong kho");
    assert!(!note_path(&f.his).exists());
    assert!(!note_path(&f.kho).exists());
    assert_eq!(journal_of(&f.kho)["noted_files"], json!(["lib/b.ts"]));
}

#[test]
fn two_checkouts_of_one_origin_on_different_branches_each_keep_their_note_a_new_session_in_each_sees_its_own(
) {
    let f = fx();
    let kho_b = child(&f.parent, "kho-b", Some(KHO_ORIGIN));
    git(&kho_b, &["checkout", "-q", "-b", "feat-b"]);
    edit(&f.h, &f.parent, &f.kho.join("lib").join("b.ts"));
    edit(&f.h, &f.parent, &kho_b.join("lib").join("c.ts"));
    write_note(&f.kho, "xong tren main");
    write_note(&kho_b, "xong tren feat-b");
    assert_eq!(stop_in(&f.h, &f.parent, true).stdout, "");
    let all = arr(&state_of(&f.h, "kho")["notes"]);
    let mut got: Vec<(String, String)> = all
        .iter()
        .map(|n| {
            (
                n["branch"].as_str().unwrap().to_string(),
                n["sections"]["done"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            ("feat-b".to_string(), "xong tren feat-b".to_string()),
            ("main".to_string(), "xong tren main".to_string())
        ]
    );

    let block_of = |root: &Path, session: &str| {
        context_of(
            &f.h.run_hook_env(&session_start(root, session, "startup"), &ENV)
                .stdout,
        )
        .unwrap_or_default()
    };
    // the block lists each note as "- <date> <branch> @<commit>": its own branch's note comes first, the other one after
    assert_eq!(
        branch_order(&block_of(&kho_b, "sess-b")),
        vec!["feat-b", "main"]
    );
    assert_eq!(
        branch_order(&block_of(&f.kho, "sess-c")),
        vec!["main", "feat-b"]
    );
}

#[test]
fn a_parent_folder_session_that_edits_the_main_repo_and_its_worktree_files_two_notes_on_two_branches_of_one_repo(
) {
    let f = fx();
    let solo = f.parent.join("solo");
    std::fs::create_dir_all(&solo).unwrap();
    init_repo(&solo, None); // no remote: the hub knows it by its path
    let solo_wt = f.parent.join("solo-wt");
    git(
        &solo,
        &["worktree", "add", "-q", "-b", "feat-w", &s(&solo_wt)],
    );
    for root in [&solo, &solo_wt] {
        lock_index(root);
    }
    f.h.call_post("/api/repos", &json!({"project": "example", "repo": "solo", "origin": "", "local_path": s(&solo), "conventions": "generic", "default_branch": "main", "exclude": [], "feature_regex": ""}));
    edit(&f.h, &f.parent, &solo.join("lib").join("b.ts"));
    edit(&f.h, &f.parent, &solo_wt.join("lib").join("c.ts"));
    assert_eq!(journal_of(&solo)["edited"], json!(["lib/b.ts"])); // journals stay per worktree
    assert_eq!(journal_of(&solo_wt)["edited"], json!(["lib/c.ts"]));
    write_note(&solo, "xong tren main");
    write_note(&solo_wt, "xong tren feat-w");
    assert_eq!(stop_in(&f.h, &f.parent, true).stdout, "");
    let notes = arr(&state_of(&f.h, "solo")["notes"]);
    let mut got: Vec<(String, String, Vec<String>)> = notes
        .iter()
        .map(|n| {
            (
                n["branch"].as_str().unwrap().into(),
                n["sections"]["done"].as_str().unwrap().into(),
                files(&n["refs"]["files"]),
            )
        })
        .collect();
    got.sort();
    assert_eq!(
        got,
        vec![
            (
                "feat-w".to_string(),
                "xong tren feat-w".to_string(),
                vec!["lib/c.ts".to_string()]
            ),
            (
                "main".to_string(),
                "xong tren main".to_string(),
                vec!["lib/b.ts".to_string()]
            ),
        ]
    );
}

#[test]
fn a_seventh_touched_repo_waits_one_stop_handles_five_repos_newest_first() {
    let f = fx();
    let roots: Vec<PathBuf> = (1..=7)
        .map(|n| enrolled_child(&f, &format!("r{n}")))
        .collect();
    for root in &roots {
        edit(&f.h, &f.parent, &root.join("x.cs"));
    }
    let reason = reason_of(&stop_in(&f.h, &f.parent, false));
    for n in [3, 4, 5, 6, 7] {
        assert!(
            reason.contains(&format!("example/r{n}: 1 file")),
            "{reason}"
        );
    }
    assert!(!reason.contains("example/r1:"));
    assert!(!reason.contains("example/r2:"));
    assert!(reason.find("example/r7:").unwrap() < reason.find("example/r3:").unwrap());
    assert!(journal_of(&roots[0])
        .get("last_note_at")
        .is_none_or(|v| v.is_null()));
}

#[test]
fn five_repos_that_were_only_read_do_not_push_out_the_repo_that_was_edited() {
    let f = fx();
    let read_only: Vec<PathBuf> = (1..=5)
        .map(|n| enrolled_child(&f, &format!("r{n}")))
        .collect();
    edit(&f.h, &f.parent, &f.his.join("src").join("a.cs"));
    for root in &read_only {
        read(&f.h, &f.parent, &root.join("a.txt"));
    }
    let run = stop_in(&f.h, &f.parent, false);
    let out: Value = serde_json::from_str(&run.stdout).unwrap();
    assert_eq!(out["decision"], "block");
    let reason = out["reason"].as_str().unwrap();
    assert!(reason.contains(&s(&note_path(&f.his))), "{reason}");
    for root in &read_only {
        assert!(!reason.contains(&s(&note_path(root))));
    }
}

#[test]
fn a_note_file_written_for_a_repo_outside_the_five_named_ones_is_still_collected_on_the_next_stop()
{
    let f = fx();
    let roots: Vec<PathBuf> = (1..=7)
        .map(|n| enrolled_child(&f, &format!("r{n}")))
        .collect();
    for root in &roots {
        edit(&f.h, &f.parent, &root.join("x.cs"));
    }
    write_note(&roots[0], "xong r1");
    let reason = reason_of(&stop_in(&f.h, &f.parent, false));
    assert!(!reason.contains("example/r1:"));
    assert!(!note_path(&roots[0]).exists());
    // TS: "no secret scan in this harness: the note goes without prose" (listed under `unwritten`). The Rust hook scans in-process, so the same
    // note is collected WITH its prose and listed under `notes`; what the case asserts (collected once, with its own files) is checked there.
    let st = state_of(&f.h, "r1");
    let all = arr(&st["notes"]);
    assert_eq!(all.len(), 1, "{st}");
    assert_eq!(all[0]["refs"]["files"], json!(["x.cs"]));
    assert_eq!(all[0]["sections"]["done"], "xong r1");
    assert!(arr(&st["unwritten"]).is_empty());
}

#[test]
fn a_sixth_repo_with_un_noted_work_is_asked_about_on_a_later_stop() {
    let f = fx();
    let roots: Vec<PathBuf> = (1..=7)
        .map(|n| enrolled_child(&f, &format!("r{n}")))
        .collect();
    for root in &roots {
        edit(&f.h, &f.parent, &root.join("x.cs"));
    }
    let first = reason_of(&stop_in(&f.h, &f.parent, false));
    assert!(!first.contains("example/r1:"));
    assert!(!first.contains("example/r2:"));
    for root in &roots[2..] {
        // the interval has passed for the five named
        set_last_note(root, 31);
    }
    let second = reason_of(&stop_in(&f.h, &f.parent, false));
    let lines: Vec<&str> = second
        .split('\n')
        .filter(|l| l.starts_with("- example/"))
        .collect();
    assert_eq!(lines.len(), 5, "{second}");
    let mut firsts: Vec<&str> = lines[..2]
        .iter()
        .map(|l| l.split(':').next().unwrap())
        .collect();
    firsts.sort();
    assert_eq!(firsts, vec!["- example/r1", "- example/r2"]);
}

#[test]
fn a_repo_asked_less_than_30_minutes_ago_takes_no_slot() {
    let f = fx();
    let roots: Vec<PathBuf> = (1..=6)
        .map(|n| enrolled_child(&f, &format!("r{n}")))
        .collect();
    for root in &roots {
        edit(&f.h, &f.parent, &root.join("x.cs"));
    }
    set_last_note(&roots[5], 10);
    let reason = reason_of(&stop_in(&f.h, &f.parent, false));
    for n in [1, 2, 3, 4, 5] {
        assert!(
            reason.contains(&format!("example/r{n}: 1 file")),
            "{reason}"
        );
    }
    assert!(!reason.contains("example/r6:"));
}

#[test]
fn session_end_submits_one_auto_note_per_touched_repo() {
    let f = fx();
    edit(&f.h, &f.parent, &f.his.join("src").join("a.cs"));
    edit(&f.h, &f.parent, &f.kho.join("lib").join("b.ts"));
    let run = f.h.run_hook_env(&json!({"session_id": "sess-a", "cwd": s(&f.parent), "hook_event_name": "SessionEnd", "reason": "other"}), &ENV);
    assert_eq!(run.code, 0);
    let his_auto = wait_for(|| arr(&state_of(&f.h, "his")["unwritten"]));
    let kho_auto = wait_for(|| arr(&state_of(&f.h, "kho")["unwritten"]));
    assert_eq!(his_auto.len(), 1);
    assert_eq!(his_auto[0]["files"], json!(["src/a.cs"]));
    assert_eq!(kho_auto.len(), 1);
    assert_eq!(kho_auto[0]["files"], json!(["lib/b.ts"]));
}

#[test]
fn a_stop_in_a_session_that_touched_nothing_asks_nothing() {
    let f = fx();
    let run = stop_in(&f.h, &f.parent, false);
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "");
}

#[test]
fn the_work_note_ask_for_two_repos_and_the_ba_ask_give_one_block() {
    let f = fx();
    put(
        &f.his,
        "ctxhub.json",
        &json!({"project": "example", "repo": "his"}).to_string(),
    );
    git(&f.his, &["add", "ctxhub.json"]);
    git(&f.his, &["commit", "-q", "-m", "config"]);
    f.h.run_hook_env(&session_start(&f.his, "sess-a", "startup"), &ENV);
    assert_eq!(stop_in(&f.h, &f.his, false).stdout, ""); // the first run only records HEAD for the BA note
    f.h.commit(&f.his, "src/new.cs", "feature code");
    edit(&f.h, &f.his, &f.his.join("src").join("a.cs"));
    edit(&f.h, &f.his, &f.kho.join("lib").join("b.ts"));
    let run = stop_in(&f.h, &f.his, false);
    let lines: Vec<&str> = run.stdout.trim().split('\n').collect();
    assert_eq!(lines.len(), 1, "{:?}", run);
    let out: Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(out["decision"], "block");
    let reason = out["reason"].as_str().unwrap();
    assert!(reason.contains(&s(&note_path(&f.his))), "{reason}");
    assert!(reason.contains(&s(&note_path(&f.kho))), "{reason}");
    assert!(reason.contains("session-note"), "{reason}");
}

#[test]
fn hub_down_the_stop_hook_exits_0_with_empty_stdout_in_under_2_s_with_five_touched_repos() {
    let f = fx();
    let mut roots = vec![f.his.clone(), f.kho.clone()];
    for n in 1..=3 {
        roots.push(enrolled_child(&f, &format!("r{n}")));
    }
    for root in &roots {
        edit(&f.h, &f.parent, &root.join("x.cs"));
        write_note(root, "xong");
    }
    // a hub that takes the connection and never answers
    let hanging = Silent::start(None);
    f.h.write_config(&format!("http://127.0.0.1:{}", hanging.port), true);
    let run = stop_in(&f.h, &f.parent, true);
    assert_eq!(run.code, 0);
    assert_eq!(run.stdout, "");
    assert!(run.ms < common::budget_ms(2000) as u128, "{} ms", run.ms);
    for root in &roots {
        assert_eq!(outbox_of(root), 1, "{}", root.display());
        assert!(!note_path(root).exists());
    }
}
