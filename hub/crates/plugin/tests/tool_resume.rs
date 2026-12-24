//! Port of tests/plugin-tool-resume.test.ts
//! The TS cases go through the bridge process; here they call `local_tools::call` with the same inputs. The hook cases run the real `ctxhub hook` process
//! against a test hub (the TS hook harness), as the TS does.
mod common;

use common::{session_start, TestHub, ORIGIN};
use ctxhub_core::config::workdir_of;
use ctxhub_plugin::adapters::{adapter, CommandRun};
use ctxhub_plugin::local_tools::{call, LocalCtx, TOOLS};
use ctxhub_plugin::output_store::Store;
use ctxhub_plugin::sandbox_policy::{BATCH_TOOL, EXEC_TOOL};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const AT: &str = "2026-11-21T10:00:00.000Z";

struct Fix {
    h: TestHub,
    work: PathBuf,
}

/// An enrolled folder (a .ctxhub/repo.json) with a test hub's config dir around it.
fn fix() -> Fix {
    let mut h = TestHub::new();
    let work = h.tmp();
    std::fs::create_dir_all(workdir_of(&work)).unwrap();
    std::fs::write(
        workdir_of(&work).join("repo.json"),
        json!({"project": "example", "repo": "his", "conventions": "generic"}).to_string(),
    )
    .unwrap();
    Fix { h, work }
}

type Rec = Value;

fn user(t: &str) -> Rec {
    json!({"kind": "user", "label": "human", "text": t})
}

fn edit(file: &str, line: Option<i64>) -> Rec {
    let mut r = json!({"kind": "edit", "label": "tool", "file": file});
    if let Some(l) = line {
        r["line"] = json!(l);
    }
    r
}

fn cmd(t: &str, exit_code: Option<i64>) -> Rec {
    let mut r = json!({"kind": "command", "label": "tool", "text": t});
    if let Some(c) = exit_code {
        r["exit_code"] = json!(c);
    }
    r
}

impl Fix {
    fn sandbox(&self) -> PathBuf {
        self.h.config_dir.join("sandbox")
    }

    fn write_journal(&self, session: &str, records: Vec<Rec>, extra: Value) {
        let dir = workdir_of(&self.work).join("sessions");
        std::fs::create_dir_all(&dir).unwrap();
        let n = records.len();
        let mut j = json!({
            "session_id": session, "started_at": AT, "start_head": "h", "start_dirty": [], "edited": [], "injected": [], "file_hinted": [], "noted_files": [],
            "records": records.into_iter().map(|mut r| { r["at"] = json!(AT); r }).collect::<Vec<_>>(), "next_seq": n, "epoch": "e1",
        });
        j.as_object_mut()
            .unwrap()
            .extend(extra.as_object().cloned().unwrap_or_default());
        std::fs::write(dir.join(format!("{session}.json")), j.to_string()).unwrap();
    }

    fn set_current(&self, session: &str) {
        let s = Store::open(&self.sandbox()).unwrap();
        s.set_current_session(&self.work.to_string_lossy(), session)
            .unwrap();
    }

    fn ctx_in(&self, dir: &Path) -> LocalCtx {
        LocalCtx::new(dir, dir, "s").with_store_dir(self.sandbox())
    }

    fn resume_in(&self, dir: &Path, args: Value) -> String {
        text(&call("hub_resume", &args, &self.ctx_in(dir)).unwrap())
    }

    fn resume(&self, args: Value) -> String {
        self.resume_in(&self.work, args)
    }
}

fn text(r: &Value) -> String {
    r["content"][0]["text"].as_str().unwrap().to_string()
}

fn fp(code: &str) -> String {
    Sha256::digest(code.as_bytes())
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn cursor_of(t: &str) -> String {
    let json: Value = serde_json::from_str(t.rsplit("hub_resume ").next().unwrap()).unwrap();
    json["cursor"].as_str().unwrap().to_string()
}

#[test]
fn is_listed_with_read_only_hint() {
    let a = TOOLS
        .iter()
        .find(|t| t.name == "hub_resume")
        .unwrap()
        .annotations
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(a).unwrap()["readOnlyHint"],
        json!(true)
    );
}

#[test]
fn state_block_is_at_most_2048_bytes_with_the_four_sections() {
    let f = fix();
    f.write_journal(
        "s1",
        vec![
            user("Sửa lỗi kê đơn"),
            edit("src/a.ts", Some(3)),
            edit("src/b.ts", None),
            cmd("bun test a", Some(1)),
            cmd("bun test a", Some(0)),
            cmd("bun test b\nerror: boom", Some(1)),
            cmd("bunx tsc --noEmit", Some(0)),
        ],
        json!({}),
    );
    f.set_current("s1");
    let t = f.resume(json!({}));
    assert!(t.len() <= 2048);
    for h in ["Đang làm", "File đã sửa", "Lệnh gần nhất", "Lỗi đang mở"] {
        assert!(t.contains(h), "{t}");
    }
    assert!(t.contains("Sửa lỗi kê đơn"));
    assert!(t.contains("src/b.ts"));
}

#[test]
fn open_error_excludes_a_command_that_later_passed() {
    let f = fix();
    f.write_journal(
        "s1",
        vec![
            cmd("bun test a", Some(1)),
            cmd("bun test b\nerror: boom", Some(1)),
            cmd("bun test a", Some(0)),
            cmd("ls", Some(0)),
        ],
        json!({}),
    );
    f.set_current("s1");
    let t = f.resume(json!({}));
    let open = t.split("Lỗi đang mở:").nth(1).unwrap();
    assert!(open.contains("bun test b"));
    assert!(open.contains("error: boom"));
    assert!(!open.contains("bun test a"));
}

#[test]
fn a_failure_whose_newest_run_failed_stays_open_one_with_no_exit_code_never_opens() {
    let f = fix();
    f.write_journal(
        "s1",
        vec![
            cmd("make", Some(2)),
            cmd("make", Some(1)),
            cmd("sleep 9", None),
        ],
        json!({}),
    );
    f.set_current("s1");
    let t = f.resume(json!({}));
    let open = t.split("Lỗi đang mở:").nth(1).unwrap();
    assert!(open.contains("make → 1"));
    assert!(!open.contains("make → 2"));
    assert!(!open.contains("sleep"));
}

#[test]
fn hub_exec_runs_of_different_scripts_stay_apart_the_same_script_passing_closes_its_failure() {
    let f = fix();
    let fp8 = |c: &str| fp(c);
    f.write_journal(
        "s1",
        vec![
            cmd(
                &format!("hub_exec shell [{}] #i1", fp8("bun test")),
                Some(1),
            ),
            cmd(&format!("hub_exec shell [{}]", fp8("ls")), Some(0)),
            cmd(&format!("hub_exec shell [{}] #i2", fp8("make")), Some(2)),
            cmd(&format!("hub_exec shell [{}]", fp8("make")), Some(0)),
        ],
        json!({}),
    );
    f.set_current("s1");
    let t = f.resume(json!({}));
    let open = t.split("Lỗi đang mở:").nth(1).unwrap();
    assert!(open.contains(&fp8("bun test"))); // a passing different script does not close it
    assert!(!open.contains(&fp8("make"))); // the same script passing does
}

#[test]
fn a_3_kb_file_path_cannot_trap_the_cursor() {
    let f = fix();
    f.write_journal("s1", vec![json!({"kind": "edit", "label": "tool", "file": format!("p/{}", "d".repeat(3000)), "text": "t".repeat(3000)})], json!({}));
    f.set_current("s1");
    let first = f.resume(json!({"seq": 1}));
    assert!(first.len() <= 2048);
    let next = cursor_of(&first);
    assert!(next.parse::<u64>().unwrap() > 0);
    let again = f.resume(json!({"seq": 1, "cursor": next}));
    assert!(again.len() <= 2048);
    let after = if again.contains("hub_resume ") {
        cursor_of(&again).parse::<f64>().unwrap()
    } else {
        f64::INFINITY
    };
    assert!(after > next.parse::<f64>().unwrap());
}

#[test]
fn the_file_line_is_cut_at_160_characters() {
    let f = fix();
    f.write_journal(
        "s1",
        (0..6)
            .map(|i| edit(&format!("src/{}{i}.ts", "f".repeat(40)), None))
            .collect(),
        json!({}),
    );
    f.set_current("s1");
    let t = f.resume(json!({}));
    let line = t
        .split("File đã sửa:\n- ")
        .nth(1)
        .unwrap()
        .split('\n')
        .next()
        .unwrap();
    assert!(line.chars().count() <= 160, "{}", line.chars().count());
}

#[test]
fn a_block_of_long_multi_byte_lines_still_fits_2048_bytes() {
    let f = fix();
    let long = |n: usize| format!("Kiểm tra đơn thuốc số {n} {}", "ệ".repeat(300));
    let mut recs = vec![user(&long(0))];
    for i in 0..12 {
        recs.push(edit(&format!("src/{}{i}.ts", "đ".repeat(30)), None));
        recs.push(cmd(&long(i), Some(1)));
    }
    f.write_journal("s1", recs, json!({}));
    f.set_current("s1");
    assert!(f.resume(json!({})).len() <= 2048);
}

#[test]
fn seq_counts_from_next_seq_a_long_line_becomes_a_seq_pointer_and_seq_returns_it_whole() {
    let f = fix();
    let long_text = format!("Yêu cầu dài {}", "x".repeat(600));
    f.write_journal(
        "s1",
        vec![user(&long_text), edit("a.ts", None), cmd("ls", Some(0))],
        json!({"next_seq": 40}),
    ); // 37 records already aged out of the journal
    f.set_current("s1");
    let t = f.resume(json!({}));
    assert!(t.contains("… (seq 38)"), "{t}");
    assert!(!t.contains("xxxxxxxxxx"));
    let whole = f.resume(json!({"seq": 38}));
    assert!(whole.contains(&long_text.chars().take(500).collect::<String>()));
    assert!(whole.contains("seq 38 · user"));
    assert!(whole.len() <= 2048);
    assert!(f.resume(json!({"seq": 37})).contains("đã trôi khỏi sổ"));
}

#[test]
fn a_record_longer_than_2048_bytes_comes_in_pages_joined_by_cursor() {
    let f = fix();
    let body = format!("Đ{}", "ệ".repeat(1800)); // about 5.4 KB
    f.write_journal("s1", vec![user(&body)], json!({}));
    f.set_current("s1");
    let (mut got, mut cursor): (String, Option<String>) = (String::new(), None);
    for _ in 0..6 {
        let t = f.resume(match &cursor {
            None => json!({"seq": 1}),
            Some(c) => json!({"seq": 1, "cursor": c}),
        });
        assert!(t.len() <= 2048);
        let rest = &t[t.find('\n').unwrap() + 1..]; // the first line is the record's head
        match rest.rfind("\n… còn tiếp: hub_resume ") {
            None => {
                got += rest;
                break;
            }
            Some(marker) => {
                got += &rest[..marker];
                let next: Value =
                    serde_json::from_str(rest[marker..].split("hub_resume ").nth(1).unwrap())
                        .unwrap();
                cursor = next["cursor"].as_str().map(String::from);
            }
        }
    }
    assert_eq!(got, body);
}

#[test]
fn aged_out_seq() {
    let f = fix();
    f.write_journal("s1", vec![user("x")], json!({}));
    f.set_current("s1");
    assert!(f.resume(json!({"seq": 999999})).contains("đã trôi khỏi sổ"));
}

#[test]
fn the_session_comes_from_current_session_else_the_repos_newest_journal() {
    let f = fix();
    f.write_journal("old", vec![user("việc của phiên cũ")], json!({}));
    f.write_journal("new", vec![user("việc của phiên mới")], json!({}));
    let old = workdir_of(&f.work).join("sessions").join("old.json");
    let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(5 * 365 * 86400);
    std::fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    assert!(f.resume(json!({})).contains("phiên mới")); // no current session recorded
    f.set_current("old");
    assert!(f.resume(json!({})).contains("phiên cũ"));
}

#[test]
fn a_folder_that_is_not_enrolled_gets_a_plain_reason() {
    let mut f = fix();
    let bare = f.h.tmp();
    assert!(f.resume_in(&bare, json!({})).contains("chưa ghi danh"));
}

#[test]
fn an_enrolled_repo_with_no_journal_says_so() {
    let f = fix();
    assert!(f.resume(json!({})).contains("chưa có sổ phiên"));
}

// ---- claude-code command records for the sandbox tools

fn post(tool_name: &str, tool_input: Value, reply: Value) -> Value {
    let text = match reply {
        Value::String(s) => s,
        other => other.to_string(),
    };
    json!({"hook_event_name": "PostToolUse", "tool_name": tool_name, "tool_input": tool_input, "tool_response": {"content": [{"type": "text", "text": text}]}})
}

fn run(command: &str, exit_code: Option<i64>) -> Option<CommandRun> {
    Some(CommandRun {
        command: command.to_string(),
        exit_code,
    })
}

#[test]
fn hub_exec_shell_is_a_label_with_the_store_id_and_exit_code_never_the_code() {
    let claude = adapter("claude-code").unwrap();
    let c = claude.command(&post(
        EXEC_TOOL,
        json!({"language": "shell", "code": "bun test SECRETCODE"}),
        json!({"id": "ab12", "exit_code": 3, "bytes": 9, "stored": true, "excerpt": ""}),
    ));
    assert_eq!(
        c,
        run(
            &format!("hub_exec shell [{}] #ab12", fp("bun test SECRETCODE")),
            Some(3)
        )
    );
    assert_eq!(
        claude.command(&post(
            EXEC_TOOL,
            json!({"language": "shell", "code": "x"}),
            json!({"exit_code": 0, "bytes": 1, "stored": false, "excerpt": ""})
        )),
        run(&format!("hub_exec shell [{}]", fp("x")), Some(0))
    );
    assert_eq!(
        claude.command(&post(
            EXEC_TOOL,
            json!({"language": "shell", "code": "x"}),
            json!("refused")
        )),
        run(&format!("hub_exec shell [{}]", fp("x")), None)
    );
    assert_eq!(
        claude.command(&post(
            EXEC_TOOL,
            json!({"language": "javascript", "code": "1"}),
            json!({"exit_code": 0})
        )),
        None
    );
}

#[test]
fn hub_batch_is_its_labels_with_the_first_failing_exit_code_never_the_commands() {
    let claude = adapter("claude-code").unwrap();
    let input = json!({"commands": [{"label": "build", "command": "make SECRET"}, {"label": "test", "command": "bun test"}]});
    let good = json!({"commands": [{"label": "build", "exit_code": 0, "bytes": 1}, {"label": "test", "exit_code": 0, "bytes": 1}]});
    let bad = json!({"commands": [{"label": "build", "exit_code": 0, "bytes": 1}, {"label": "test", "exit_code": 4, "bytes": 1}]});
    assert_eq!(
        claude.command(&post(BATCH_TOOL, input.clone(), good)),
        run("hub_batch: build, test", Some(0))
    );
    assert_eq!(
        claude.command(&post(BATCH_TOOL, input.clone(), bad)),
        run("hub_batch: build, test", Some(4))
    );
    assert_eq!(
        claude.command(&post(BATCH_TOOL, input, json!("refused"))),
        run("hub_batch: build, test", None)
    );
}

// ---- hooks keep the session book

fn hook_post(
    repo: &Path,
    tool_name: &str,
    output: Value,
    tool_input: Value,
    session_id: &str,
) -> Value {
    json!({"session_id": session_id, "cwd": repo.to_string_lossy(), "hook_event_name": "PostToolUse", "tool_name": tool_name, "tool_input": tool_input, "tool_response": {"content": [{"type": "text", "text": output.to_string()}]}})
}

#[test]
fn hub_exec_is_journaled_without_its_code_hub_batch_without_its_commands() {
    let mut h = TestHub::new();
    let repo = h.make_repo(Some(ORIGIN));
    h.run_hook(&session_start(&repo, "sess-a", "startup"));
    h.run_hook(&hook_post(
        &repo,
        EXEC_TOOL,
        json!({"id": "zz9", "exit_code": 0, "bytes": 4, "stored": true, "excerpt": ""}),
        json!({"language": "shell", "code": "bun test SECRETCODE"}),
        "sess-a",
    ));
    h.run_hook(&hook_post(
        &repo,
        BATCH_TOOL,
        json!({"commands": [{"label": "lint-step", "exit_code": 0, "bytes": 1}]}),
        json!({"commands": [{"label": "lint-step", "command": "bunx SECRETBATCH"}]}),
        "sess-a",
    ));
    let log = h.merged_journal("sess-a").to_string();
    assert!(!log.contains("SECRETCODE"));
    assert!(!log.contains("SECRETBATCH"));
    assert!(
        regex::Regex::new(r"hub_exec shell \[[0-9a-f]{8}\] #zz9")
            .unwrap()
            .is_match(&log),
        "{log}"
    );
    assert!(log.contains("hub_batch: lint-step"), "{log}");
}

#[test]
fn hook_records_the_current_session_for_the_bridge() {
    let mut h = TestHub::new();
    let repo = h.make_repo(Some(ORIGIN));
    h.run_hook(&session_start(&repo, "sess-a", "startup"));
    h.run_hook(&hook_post(
        &repo,
        "Read",
        json!("x"),
        json!({"file_path": repo.join("a.txt").to_string_lossy()}),
        "sess-7",
    ));
    let current = |h: &TestHub| {
        Store::open(&h.config_dir.join("sandbox"))
            .unwrap()
            .current_session(&repo.to_string_lossy())
            .unwrap()
    };
    assert_eq!(current(&h).as_deref(), Some("sess-7"));
    h.run_hook(&session_start(&repo, "sess-8", "startup"));
    assert_eq!(current(&h).as_deref(), Some("sess-8"));
}

#[test]
fn a_folder_the_cache_does_not_know_leaves_the_store_alone() {
    let mut h = TestHub::new();
    let stray = h.tmp();
    h.run_hook(&json!({"session_id": "sess-z", "cwd": stray.to_string_lossy(), "hook_event_name": "PostToolUse", "tool_name": "Read", "tool_input": {"file_path": stray.join("x").to_string_lossy()}}));
    let s = Store::open(&h.config_dir.join("sandbox")).unwrap();
    assert_eq!(s.current_session(&stray.to_string_lossy()).unwrap(), None);
}

// ---- hub_resume saved section

fn save_named(f: &Fix, name: &str, value: Value) {
    Store::open(&f.sandbox())
        .unwrap()
        .save(&f.work.to_string_lossy(), name, &value)
        .unwrap();
}

#[test]
fn lists_saved_names_with_size_and_age_within_2048_bytes_absent_when_nothing_saved() {
    let f = fix();
    f.write_journal("s1", vec![user("x"), cmd("ls", Some(0))], json!({}));
    f.set_current("s1");
    assert!(!f.resume(json!({})).contains("Đã lưu"));
    save_named(&f, "endpoints", json!([1, 2, 3]));
    save_named(&f, "tables", json!({"a": 1}));
    let t = f.resume(json!({}));
    assert!(t.contains("Đã lưu:"), "{t}");
    assert!(
        regex::Regex::new(r"- endpoints \(7 B, 0 phút\)")
            .unwrap()
            .is_match(&t),
        "{t}"
    );
    assert!(t.contains("- tables ("), "{t}");
    assert!(t.len() <= 2048);
}

#[test]
fn saved_list_is_dropped_first_when_space_is_tight_the_other_sections_keep_their_full_shape() {
    let f = fix();
    let c = |i: usize| cmd(&format!("bun test {}{i}", "t".repeat(90)), Some(1));
    let mut recs = vec![user(&"y".repeat(100))];
    recs.extend((0..8).map(|i| edit(&format!("src/{}{i}.ts", "d".repeat(10)), None)));
    recs.extend((0..6).map(c));
    f.write_journal("s1", recs, json!({}));
    f.set_current("s1");
    let before = f.resume(json!({}));
    assert!(!before.contains("Đã lưu"));
    assert_eq!(
        regex::Regex::new(r"(?m)^- bun test ")
            .unwrap()
            .find_iter(&before)
            .count(),
        8
    ); // 5 recent commands + 3 open errors: the first shape
    for i in 0..10 {
        save_named(&f, &format!("{}-{i}", "n".repeat(70)), json!(i));
    }
    let t = f.resume(json!({}));
    assert!(t.len() <= 2048);
    assert!(!t.contains("Đã lưu"));
    assert_eq!(t, before);
}

#[test]
fn more_than_10_names_end_with_a_plus_n_khac_line() {
    let f = fix();
    f.write_journal("s1", vec![user("x")], json!({}));
    f.set_current("s1");
    for i in 0..12 {
        save_named(&f, &format!("r-{i}"), json!(i));
    }
    let t = f.resume(json!({}));
    assert_eq!(
        regex::Regex::new(r"(?m)^- r-")
            .unwrap()
            .find_iter(&t)
            .count(),
        10
    );
    assert!(t.contains("+2 khác"), "{t}");
}
