//! The admin command line through the real binary. Ports the CLI cases the store-level ports left for this task: "hub-admin CLI" of
//! tests/server-auth.test.ts, "admin candidate CLI" of server-candidates.test.ts, "admin log scrub" of server-log-scrub.test.ts and
//! "hub-admin submission CLI" of server-submissions.test.ts; the `stats`, `repo list` and `migrate` commands are checked here too.
mod common;

use common::{gz, index_as, mini_his, Cli};
use ctxhub_store::auth::{create_user, user_by_token, Role};
use ctxhub_store::sessions::{ingest_records, now_ms};
use ctxhub_store::submit::{
    ingest_code_index, ingest_session_note, CodeIndexSubmission, SessionNoteSubmission,
};
use ctxhub_store::Store;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn store(dir: &Path) -> Store {
    Store::open(&dir.join("hub.sqlite")).unwrap()
}

fn add_project(s: &Store, slug: &str, name: &str) {
    s.write(|c| {
        Ok(c.execute(
            "INSERT INTO projects(slug, name, default_branch) VALUES (?1, ?2, 'main')",
            [slug, name],
        )?)
    })
    .unwrap();
}

fn count(s: &Store, sql: &str) -> i64 {
    s.read(|c| Ok(c.query_row(sql, [], |r| r.get(0))?)).unwrap()
}

// ---- hub-admin CLI (server-auth) ----

#[test]
fn user_add_prints_token_once_list_hides_it_duplicates_exit_1_revoke_marks() {
    let cli = Cli::new();
    let dir = cli.root.path().join("hubadmin");
    let add = cli.admin(&dir, &["user", "add", "linh", "--role", "ba"]);
    assert_eq!(add.code, 0, "{}", add.both());
    let token = add
        .out
        .lines()
        .find_map(|l| l.strip_prefix("token: "))
        .expect("a token line")
        .to_string();
    assert!(
        token.starts_with("ch_")
            && token.len() == 35
            && token[3..].chars().all(|c| c.is_ascii_alphanumeric()),
        "{token}"
    );
    assert!(dir.join("hub.sqlite").exists());
    assert_eq!(
        user_by_token(&store(&dir), &token).unwrap().unwrap().name,
        "linh"
    );

    let dup = cli.admin(&dir, &["user", "add", "linh", "--role", "dev"]);
    assert_eq!(dup.code, 1);
    assert!(dup.err.contains("linh"), "{}", dup.err);

    let list = cli.admin(&dir, &["user", "list"]);
    assert_eq!(list.code, 0);
    assert!(list.out.contains("linh"));
    assert!(list.out.contains("ba"));
    assert!(!list.out.contains(&token));
    assert!(!list.out.contains("revoked"));

    assert_eq!(cli.admin(&dir, &["user", "revoke", "linh"]).code, 0);
    assert!(cli.admin(&dir, &["user", "list"]).out.contains("revoked"));
    let ghost = cli.admin(&dir, &["user", "revoke", "ghost"]);
    assert_eq!(ghost.code, 1);
    assert_eq!(ghost.err.trim(), "không có user ghost đang hoạt động"); // the message the Bun revokeUser throws
    assert_eq!(
        cli.admin(&dir, &["user", "add", "x", "--role", "boss"])
            .code,
        1
    );
}

#[test]
fn project_add_and_duplicate_slug_exits_1() {
    let cli = Cli::new();
    let dir = cli.root.path().join("hubadmin");
    assert_eq!(
        cli.admin(
            &dir,
            &[
                "project",
                "add",
                "his",
                "HIS Server",
                "--default-branch",
                "main"
            ]
        )
        .code,
        0
    );
    let dup = cli.admin(
        &dir,
        &["project", "add", "his", "Other", "--default-branch", "main"],
    );
    assert_eq!(dup.code, 1);
    assert!(dup.err.contains("his"), "{}", dup.err);
}

#[test]
fn an_unknown_command_or_option_prints_the_usage_and_exits_1() {
    let cli = Cli::new();
    let dir = cli.root.path().join("d");
    let bad = cli.admin(&dir, &["nothing", "here"]);
    assert_eq!(bad.code, 1);
    assert!(
        bad.err
            .starts_with("hub-admin\n  user add <name> --role ba|dev|admin"),
        "{}",
        bad.err
    );
    assert_eq!(cli.admin(&dir, &["user", "list", "--nope"]).code, 1);
    assert_eq!(cli.admin(&dir, &["init", "--port", "70000"]).code, 1);
}

// ---- admin candidate CLI (server-candidates) ----

fn cli_hub(cli: &Cli) -> PathBuf {
    let dir = cli.root.path().join("ctxhub-cand-cli");
    let s = store(&dir);
    add_project(&s, "syn", "S");
    add_project(&s, "other", "O");
    create_user(&s, "dev1", Role::Dev).unwrap();
    create_user(&s, "admin1", Role::Admin).unwrap();
    create_user(&s, "admin2", Role::Admin).unwrap();
    create_user(&s, "ba1", Role::Ba).unwrap();
    let dev = ctxhub_store::auth::user_by_token(&s, &create_user(&s, "dev2", Role::Dev).unwrap())
        .unwrap()
        .unwrap();
    let at = ctxhub_store::queries::history::iso_of(now_ms());
    let rec = |seq: i64, text: &str| json!({ "seq": seq, "kind": "user", "label": "human", "at": at, "text": text });
    let body = json!({
        "agent": "claude-code", "session": "s", "project": "syn", "repo": "synthetic", "branch": "main", "head": "a",
        "records": [rec(1, "đã revert cách cache"), rec(2, "rollback nữa")],
    });
    ingest_records(&s, &dev, &body, now_ms()).unwrap();
    dir
}

#[test]
fn candidate_list_accept_and_reject_work_and_name_the_reviewer() {
    let cli = Cli::new();
    let dir = cli_hub(&cli);
    let list = cli.admin(&dir, &["candidate", "list", "syn", "--state", "pending"]);
    assert_eq!(list.code, 0, "{}", list.both());
    assert!(list.out.contains("đã revert cách cache"));
    let ok = cli.admin(
        &dir,
        &[
            "candidate",
            "accept",
            "1",
            "--project",
            "syn",
            "--as",
            "admin2",
            "--kind",
            "decision",
            "--title",
            "Không cache theo file",
        ],
    );
    assert_eq!(ok.err, "");
    assert_eq!(ok.code, 0);
    assert!(ok.out.contains("admin2"));
    let no = cli.admin(
        &dir,
        &[
            "candidate",
            "reject",
            "2",
            "--project",
            "syn",
            "--as",
            "dev1",
        ],
    );
    assert_eq!(no.code, 0, "{}", no.both());
    let s = store(&dir);
    let (agent, name, source_session): (String, String, i64) = s
        .read(|c| {
            Ok(c.query_row(
                "SELECT k.agent, u.name, k.source_session FROM knowledge k JOIN submissions s ON s.id = k.submission_id JOIN users u ON u.id = s.submitter_id",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .unwrap();
    assert_eq!(
        (agent.as_str(), name.as_str(), source_session),
        ("admin-cli", "admin2", 1)
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM candidate WHERE project_id = 1 AND state = 'pending'"
        ),
        0
    );
}

#[test]
fn as_and_project_are_required_ba_and_unknown_users_are_refused_a_candidate_of_another_project_is_refused(
) {
    let cli = Cli::new();
    let dir = cli_hub(&cli);
    let code = |args: &[&str]| cli.admin(&dir, args).code;
    assert_eq!(code(&["candidate", "reject", "1", "--project", "syn"]), 1);
    assert_eq!(code(&["candidate", "reject", "1", "--as", "admin1"]), 1);
    assert_eq!(
        code(&[
            "candidate",
            "reject",
            "1",
            "--project",
            "syn",
            "--as",
            "ba1"
        ]),
        1
    );
    assert_eq!(
        code(&[
            "candidate",
            "reject",
            "1",
            "--project",
            "syn",
            "--as",
            "nobody"
        ]),
        1
    );
    assert_eq!(
        code(&[
            "candidate",
            "accept",
            "1",
            "--project",
            "syn",
            "--as",
            "admin1",
            "--kind",
            "fact"
        ]),
        1
    );
    let cross = cli.admin(
        &dir,
        &[
            "candidate",
            "reject",
            "1",
            "--project",
            "other",
            "--as",
            "admin1",
        ],
    );
    assert_eq!(cross.code, 1);
    assert!(cross.err.contains("candidate_not_found"), "{}", cross.err);
    assert!(cli
        .admin(&dir, &["candidate", "list", "syn", "--state", "pending"])
        .out
        .contains("đã revert"));
}

// ---- admin log scrub (server-log-scrub) ----

const SECRETS: [&str; 4] = [
    "SECRET-DOING",
    "SECRET-TEXT",
    "SECRET-SUMMARY",
    "SECRET-RAW",
];

fn scrub_hub(cli: &Cli) -> PathBuf {
    let dir = cli.root.path().join("data");
    let s = store(&dir);
    let sections = json!({ "doing": "SECRET-DOING", "next": "-" });
    let rows: Vec<(&str, String)> = vec![
        ("hub_note", json!({ "project": "his", "repo": "his-server", "sections": sections }).to_string()),
        ("hub_submit", json!({ "kind": "session-note", "project": "his", "text": "SECRET-TEXT", "summary": "SECRET-SUMMARY" }).to_string()),
        ("hub_search", json!({ "query": "tìm kiếm", "project": "his" }).to_string()),
        ("hub_note", json!({ "project": "his", "sections": { "bytes": 5 }, "note": { "bytes": 7 } }).to_string()),
        ("hub_submit", "not json SECRET-RAW".to_string()),
    ];
    s.write(|c| {
        for (tool, args) in &rows {
            c.execute(
                "INSERT INTO tool_log(tool, args_json, result_count) VALUES (?1, ?2, 1)",
                [tool, args.as_str()],
            )?;
        }
        Ok(())
    })
    .unwrap();
    dir
}

fn log_rows(dir: &Path) -> Vec<(String, String)> {
    store(dir)
        .read(|c| {
            let mut st = c.prepare("SELECT tool, args_json FROM tool_log ORDER BY id")?;
            let rows = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })
        .unwrap()
}

fn parsed(s: &str) -> Value {
    serde_json::from_str(s).unwrap()
}

#[test]
fn log_scrub_replaces_raw_argument_text_in_old_rows_with_sizes_and_leaves_current_rows_untouched() {
    let cli = Cli::new();
    let dir = scrub_hub(&cli);
    let before = log_rows(&dir);
    let r = cli.admin(&dir, &["log", "scrub"]);
    assert_eq!(r.code, 0, "{}", r.both());
    let after = log_rows(&dir);
    let sections_bytes = json!({ "doing": "SECRET-DOING", "next": "-" })
        .to_string()
        .len();
    assert_eq!(
        parsed(&after[0].1),
        json!({ "project": "his", "repo": "his-server", "sections": { "bytes": sections_bytes } })
    );
    assert_eq!(
        parsed(&after[1].1),
        json!({ "kind": "session-note", "project": "his", "text": { "bytes": 11 }, "summary": { "bytes": 14 } })
    );
    assert_eq!(
        after[2],
        (
            before[2].0.clone(),
            r#"{"query":{"bytes":11},"project":"his"}"#.to_string()
        )
    );
    assert_eq!(after[3], before[3]);
    assert_eq!(
        parsed(&after[4].1),
        json!({ "bytes": "not json SECRET-RAW".len() })
    );
    assert_eq!(
        after.iter().map(|a| a.0.clone()).collect::<Vec<_>>(),
        before.iter().map(|b| b.0.clone()).collect::<Vec<_>>()
    );
    for s in SECRETS {
        assert!(!format!("{after:?}").contains(s));
    }
}

#[test]
fn log_scrub_dry_run_reports_and_changes_nothing() {
    let cli = Cli::new();
    let dir = scrub_hub(&cli);
    let before = log_rows(&dir);
    let r = cli.admin(&dir, &["log", "scrub", "--dry-run"]);
    assert_eq!(r.code, 0, "{}", r.both());
    assert!(r.out.contains("5 dòng"), "{}", r.out);
    assert!(r.out.contains("4 dòng"), "{}", r.out);
    assert_eq!(log_rows(&dir), before);
}

#[test]
fn a_second_scrub_rewrites_nothing() {
    let cli = Cli::new();
    let dir = scrub_hub(&cli);
    cli.admin(&dir, &["log", "scrub"]);
    let once = log_rows(&dir);
    let second = cli.admin(&dir, &["log", "scrub"]);
    assert_eq!(second.code, 0);
    assert!(second.out.contains("viết lại 0 dòng"), "{}", second.out);
    assert_eq!(log_rows(&dir), once);
}

#[test]
fn the_scrub_output_contains_no_argument_text() {
    let cli = Cli::new();
    let dir = scrub_hub(&cli);
    for flags in [vec![], vec!["--dry-run"], vec![]] {
        let mut args = vec!["log", "scrub"];
        args.extend(flags);
        let r = cli.admin(&dir, &args);
        assert_eq!(r.code, 0);
        for s in SECRETS {
            assert!(!r.both().contains(s));
        }
        assert!(!r.both().contains("tìm kiếm"));
    }
}

// ---- hub-admin submission CLI (server-submissions) ----

#[test]
fn submission_list_and_delete_through_a_subprocess() {
    let cli = Cli::new();
    let dir = cli.root.path().join("data");
    let s = store(&dir);
    add_project(&s, "his", "HIS");
    let hai = create_user(&s, "hai", Role::Dev).unwrap();
    let user = user_by_token(&s, &hai).unwrap().unwrap();
    let idx = index_as(&mini_his(), "his-server", "main", "a1");
    let index_id = ingest_code_index(
        &s,
        &dir,
        &CodeIndexSubmission {
            user_id: user.id,
            project: "his",
            index_gz: &gz(&idx),
            summary: "s",
        },
    )
    .unwrap()
    .id;
    let note_id = ingest_session_note(
        &s,
        &dir,
        &SessionNoteSubmission {
            user_id: user.id,
            project: "his",
            repo: "r",
            branch: "main",
            commit: "c1",
            text: "hi",
        },
    )
    .unwrap();
    drop(s);

    let list = cli.admin(&dir, &["submission", "list", "his"]);
    assert_eq!(list.code, 0, "{}", list.both());
    let lines: Vec<&str> = list.out.trim_end().split('\n').collect();
    assert_eq!(lines.len(), 2);
    assert!(
        lines[0].starts_with(&format!("{note_id}  session-note  ")),
        "{}",
        lines[0]
    );
    assert!(
        lines[1].starts_with(&format!("{index_id}  code-index  ")),
        "{}",
        lines[1]
    );
    assert!(
        lines[1].contains("  hai  his-server@main  a1"),
        "{}",
        lines[1]
    );
    assert_eq!(cli.admin(&dir, &["submission", "list", "ghost"]).code, 1);

    let del = cli.admin(&dir, &["submission", "delete", &index_id.to_string()]);
    assert_eq!(del.code, 0, "{}", del.both());
    assert!(
        del.out.contains(&format!(
            "deleted submission {index_id} (code-index, project his)"
        )),
        "{}",
        del.out
    );
    assert!(
        del.out.contains(
            "repo state cleared for his-server@main; the next submission is treated as first"
        ),
        "{}",
        del.out
    );
    let del2 = cli.admin(&dir, &["submission", "delete", &note_id.to_string()]);
    assert_eq!(del2.code, 0);
    assert!(!del2.out.contains("repo state cleared"));
    let bad = cli.admin(&dir, &["submission", "delete", "999"]);
    assert_eq!(bad.code, 1);
    assert!(bad.err.contains("submission_not_found"), "{}", bad.err);
    assert_eq!(cli.admin(&dir, &["submission", "delete", "abc"]).code, 1);
}

// ---- stats and repo list ----

#[test]
fn stats_prints_the_window_and_rejects_a_bad_days() {
    let cli = Cli::new();
    let dir = cli.root.path().join("data");
    let s = store(&dir);
    s.write(|c| {
        Ok(c.execute(
            "INSERT INTO usage(tool, served_bytes, source_bytes) VALUES ('hub', 100, 400)",
            [],
        )?)
    })
    .unwrap();
    drop(s);
    let r = cli.admin(&dir, &["stats", "--days", "7"]);
    assert_eq!(r.code, 0, "{}", r.both());
    assert_eq!(
        r.out,
        "7 ngày gần nhất\ncalls\t1\nserved\t100 byte\nsource\t400 byte\nsaved_ratio\t75.0%\nreuse\t0\ntool hub\t1\n"
    );
    assert!(cli
        .admin(&dir, &["stats"])
        .out
        .starts_with("30 ngày gần nhất\n"));
    assert_eq!(cli.admin(&dir, &["stats", "--days", "0"]).code, 1);
    assert_eq!(cli.admin(&dir, &["stats", "--days", "x"]).code, 1);
}

#[test]
fn repo_list_prints_one_tab_separated_line_per_repo() {
    let cli = Cli::new();
    let dir = cli.root.path().join("data");
    let s = store(&dir);
    add_project(&s, "his", "HIS");
    let admin = user_by_token(&s, &create_user(&s, "hai", Role::Admin).unwrap())
        .unwrap()
        .unwrap();
    let cfg = ctxhub_store::repos::RepoConfig {
        project: "his".into(),
        repo: "his-server".into(),
        origin: "example.com/org/his-server".into(),
        local_path: None,
        conventions: ctxhub_core::config::Conventions::HisServer,
        default_branch: "main".into(),
        exclude: vec![],
        feature_regex: String::new(),
    };
    ctxhub_store::repos::enroll_repo(&s, &admin, &cfg, false).unwrap();
    drop(s);
    let r = cli.admin(&dir, &["repo", "list"]);
    assert_eq!(r.code, 0, "{}", r.both());
    assert_eq!(
        r.out,
        "his\this-server\texample.com/org/his-server\this-server\tmain\n"
    );
}

// ---- migrate ----

const BUN_SCHEMA: &str = include_str!("../../store/tests/fixtures/bun-schema.sql");

fn bun_hub(cli: &Cli) -> PathBuf {
    let dir = cli.root.path().join("bun data");
    std::fs::create_dir_all(&dir).unwrap();
    let c = rusqlite::Connection::open(dir.join("hub.sqlite")).unwrap();
    c.execute_batch(BUN_SCHEMA).unwrap();
    c.execute(
        "INSERT INTO projects(id, slug, name, default_branch) VALUES (1, 'his', 'HIS', 'main')",
        [],
    )
    .unwrap();
    dir
}

fn backups(dir: &Path) -> usize {
    std::fs::read_dir(dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("backup-")
        })
        .count()
}

#[test]
fn migrate_says_what_it_will_do_then_moves_a_bun_hub_and_a_second_run_does_nothing() {
    let cli = Cli::new();
    let dir = bun_hub(&cli);
    // one current code-index submission whose payload the real re-ingest reads back into the new graph
    let payload = dir.join("submissions").join("1");
    std::fs::create_dir_all(&payload).unwrap();
    std::fs::write(
        payload.join("index.json.gz"),
        gz(&index_as(&mini_his(), "his-server", "main", "a1")),
    )
    .unwrap();
    let c = rusqlite::Connection::open(dir.join("hub.sqlite")).unwrap();
    c.execute(
        "INSERT INTO submissions(id, project_id, kind, repo, branch, \"commit\", payload_path) VALUES (1, 1, 'code-index', 'his-server', 'main', 'a1', 'submissions/1')",
        [],
    )
    .unwrap();
    c.execute("INSERT INTO repo_state(project_id, repo, branch, submission_id, \"commit\") VALUES (1, 'his-server', 'main', 1, 'a1')", []).unwrap();
    drop(c);

    let r = cli.admin(&dir, &["migrate"]);
    assert_eq!(r.code, 0, "{}", r.both());
    let plan = r.out.find("sẽ chuyển").expect("the plan is printed");
    let done = r.out.find("đã sao lưu vào").expect("the result is printed");
    assert!(plan < done, "{}", r.out);
    assert!(r.out.contains("nạp lại 1 submission"), "{}", r.out);
    assert_eq!(backups(&dir), 1);
    let s = store(&dir);
    assert!(
        count(&s, "SELECT count(*) FROM node") > 0,
        "the re-ingest filled the graph"
    );
    drop(s);

    let again = cli.admin(&dir, &["migrate"]);
    assert_eq!(again.code, 0, "{}", again.both());
    assert!(again.out.contains("không có gì để chuyển"), "{}", again.out);
    assert_eq!(backups(&dir), 1);
}

#[test]
fn migrate_refuses_while_a_bun_server_holds_the_db_and_writes_nothing() {
    let cli = Cli::new();
    let dir = bun_hub(&cli);
    let holder = rusqlite::Connection::open(dir.join("hub.sqlite")).unwrap();
    holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let r = cli.admin(&dir, &["migrate"]);
    assert_eq!(r.code, 1);
    assert!(
        r.out.contains("sẽ chuyển"),
        "the plan comes before the refusal: {}",
        r.out
    );
    assert!(r.err.contains("dừng server Bun"), "{}", r.err);
    assert_eq!(backups(&dir), 0);
}

#[test]
fn migrate_without_a_database_does_nothing() {
    let cli = Cli::new();
    let dir = cli.root.path().join("empty");
    let r = cli.admin(&dir, &["migrate"]);
    assert_eq!(r.code, 0, "{}", r.both());
    assert!(r.out.contains("không có gì để chuyển"), "{}", r.out);
    assert!(!dir.join("hub.sqlite").exists());
}

/// Answers every request on 127.0.0.1 with 200 {"ok":true}, as a hub's /health does; returns its address.
fn fake_health() -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            use std::io::{Read, Write};
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let body = r#"{"ok":true}"#;
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        }
    });
    addr
}

#[test]
fn migrate_refuses_while_a_server_answers_health_and_writes_nothing() {
    let cli = Cli::new();
    let dir = bun_hub(&cli);
    std::fs::create_dir_all(cli.config_dir()).unwrap();
    std::fs::write(
        cli.config_dir().join("config.json"),
        serde_json::json!({"server_url": fake_health(), "mode": "local"}).to_string(),
    )
    .unwrap();
    let r = cli.admin(&dir, &["migrate"]);
    assert_eq!(r.code, 1, "{}", r.both());
    assert!(r.err.contains("đang chạy"), "{}", r.err);
    assert_eq!(backups(&dir), 0);
}

#[test]
fn migrate_refuses_while_another_process_holds_server_lock() {
    let cli = Cli::new();
    let dir = bun_hub(&cli);
    std::fs::create_dir_all(cli.config_dir()).unwrap();
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(cli.config_dir().join("server.lock"))
        .unwrap();
    held.lock().unwrap();
    let r = cli.admin(&dir, &["migrate"]);
    assert_eq!(r.code, 1, "{}", r.both());
    assert!(r.err.contains("server.lock"), "{}", r.err);
    assert_eq!(backups(&dir), 0);
}
