//! Port of tests/plugin-latency.test.ts
//! Timing-bound: run it with --release (the bound is the TS one, 300 ms at p95). A debug build gets the looser bound of `budget_ms`.
mod common;

use common::{
    budget_ms, context_of, fixtures, git, note_input, prompt, session_start, TestHub, FEATURE,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

const REPOS: usize = 35;
const NOTES: usize = 100;
const RUNS: usize = 30;
const P95_LIMIT_MS: u64 = 300;

fn p95(values: &[u128]) -> u128 {
    let mut v = values.to_vec();
    v.sort_unstable();
    v[(v.len() as f64 * 0.95).ceil() as usize - 1]
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn gzip(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(bytes).unwrap();
    gz.finish().unwrap()
}

struct Fixture {
    h: TestHub,
    root: PathBuf,
}

/// The TS beforeAll: a hub holding 35 repos (the mini-his index under 35 names) and 100 notes, a checkout enrolled by its first session start.
fn fixture() -> Fixture {
    let mut h = TestHub::new();
    let mini_his = h.tmp();
    copy_dir(&fixtures().join("mini-his"), &mini_his);
    git(&mini_his, &["init", "-q", "-b", "main"]);
    git(&mini_his, &["config", "user.email", "t@example.com"]);
    git(&mini_his, &["config", "user.name", "T"]);
    git(&mini_his, &["add", "-A"]);
    git(
        &mini_his,
        &["commit", "-q", "-m", "feat(M02F00720): kê đơn"],
    );
    let index = ctxhub_index::build::build_index(&ctxhub_index::build::BuildOptions {
        repo: mini_his.clone(),
        full: false,
        graph_json: None,
    })
    .unwrap();
    let mut index: Value = serde_json::to_value(index).unwrap();

    // 35 repos the hub holds an index for: the same mini-his index under 35 names
    for i in 0..REPOS {
        index["repo"] = json!(format!("mini-his-{i}"));
        let gz = gzip(index.to_string().as_bytes());
        let summary = format!("Tóm tắt {i}");
        let res = ctxhub_index::http::post_form(
            &format!("{}/api/submit", h.url()),
            &[
                ("kind", "code-index"),
                ("project", "example"),
                ("summary", summary.as_str()),
            ],
            ("index", "index.json.gz", &gz),
            &h.token,
            Duration::from_secs(30),
        )
        .unwrap();
        assert_eq!(res.status, 200, "submit {i}: {:?}", res.body);
    }
    // the feature the prompts and notes name, known from an index the checkout's own index job will not replace
    h.know_feature("mini-his-0", FEATURE);
    for n in 1..=NOTES {
        let note = note_input(
            n as i64,
            json!({"refs": {"files": [format!("F{}.cs", n % 10)], "symbols": [], "features": [FEATURE], "tickets": []}}),
        );
        h.post_note(&note);
    }

    // the index job runs <install_dir>/ctxhub: point the config at a folder holding a link to the built binary
    let install = h.tmp();
    std::os::unix::fs::symlink(common::binary(), install.join("ctxhub")).unwrap();
    std::fs::write(
        h.config_dir.join("config.json"),
        json!({"server_url": h.url(), "mode": "local", "install_dir": install.to_string_lossy()})
            .to_string(),
    )
    .unwrap();

    let root = h.make_repo(Some(common::ORIGIN));
    // First session start enrols the checkout and starts the index job; wait for it so no job runs while the clock does.
    h.run_hook(&session_start(&root, "warmup", "startup"));
    for _ in 0..300 {
        if h.workdir.join("last-index.json").exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let last: Value = serde_json::from_str(
        &std::fs::read_to_string(h.workdir.join("last-index.json"))
            .expect("the warm-up index job did not finish"),
    )
    .unwrap();
    assert_eq!(
        last["ok"],
        json!(true),
        "the warm-up index job failed: {last}"
    ); // the timed runs see an indexed checkout
    Fixture { h, root }
}

fn read_tool(root: &Path, session: &str) -> Value {
    json!({"session_id": session, "cwd": root.to_string_lossy(), "hook_event_name": "PostToolUse", "tool_name": "Read", "tool_input": {"file_path": root.join("F1.cs").to_string_lossy()}})
}

#[derive(Default)]
struct Timings {
    start: Vec<u128>,
    prompt: Vec<u128>,
    file: Vec<u128>,
}

fn assert_under(label: &str, values: &[u128]) {
    let p = p95(values);
    assert!(
        p < budget_ms(P95_LIMIT_MS) as u128,
        "{label}: p95 {p} ms is not under {} ms",
        budget_ms(P95_LIMIT_MS)
    );
}

/// 30 runs of session start, prompt and a file read, each in a new session; the first run's output goes through `check`.
fn measure(f: &Fixture, prefix: &str, prompt_text: &str, check: impl Fn(&str, &str)) -> Timings {
    let mut t = Timings::default();
    for i in 0..RUNS {
        let session = format!("{prefix}-{i}"); // a new session each time, so no hook is cut short by what an earlier run recorded
        let start = f.h.run_hook(&session_start(&f.root, &session, "startup"));
        let pr = f.h.run_hook(&prompt(&f.root, prompt_text, &session));
        let file = f.h.run_hook(&read_tool(&f.root, &session));
        for run in [&start, &pr, &file] {
            assert_eq!(run.code, 0, "{}", run.stderr);
        }
        t.start.push(start.ms);
        t.prompt.push(pr.ms);
        t.file.push(file.ms);
        if i == 0 {
            check(&start.stdout, "session start");
            check(&pr.stdout, "prompt");
            check(&file.stdout, "file");
        }
    }
    t
}

fn report(what: &str, t: &Timings) {
    println!(
        "hook p95 (ms) over {RUNS} runs{what}: {{\"session start\":{},\"prompt\":{},\"file\":{}}}",
        p95(&t.start),
        p95(&t.prompt),
        p95(&t.file)
    );
}

#[test]
fn p95_of_each_hook_is_under_300_ms() {
    let f = fixture();
    let t = measure(
        &f,
        "lat",
        &format!("Sửa tiếp {FEATURE} giúp tôi"),
        |out, label| {
            // the runs measure the real thing: each hook has something to say
            assert!(context_of(out).is_some(), "{label} printed nothing");
        },
    );
    report(&format!(", {REPOS} repos, {NOTES} notes"), &t);
    for (label, v) in [
        ("session start", &t.start),
        ("prompt", &t.prompt),
        ("file", &t.file),
    ] {
        assert_under(label, v);
    }
}

#[test]
fn p95_of_a_shell_post_tool_use_command_record_and_current_session_note_is_under_300_ms() {
    let f = fixture();
    let session = "lat-cmd";
    f.h.run_hook(&session_start(&f.root, session, "startup"));
    let mut times = Vec::new();
    for i in 0..RUNS {
        let run = f.h.run_hook(&json!({
            "session_id": session, "cwd": f.root.to_string_lossy(), "hook_event_name": "PostToolUse", "tool_name": "Bash",
            "tool_input": {"command": format!("bun test {i}")}, "tool_response": {"stdout": "ok", "exit_code": 0},
        }));
        assert_eq!(run.code, 0, "{}", run.stderr);
        times.push(run.ms);
    }
    let store = ctxhub_plugin::output_store::Store::open(&f.h.config_dir.join("sandbox")).unwrap();
    // the runs measure the real thing
    assert_eq!(
        store
            .current_session(std::fs::canonicalize(&f.root).unwrap().to_str().unwrap())
            .unwrap()
            .as_deref(),
        Some(session)
    );
    println!("shell hook p95 (ms) over {RUNS} runs: {}", p95(&times));
    assert_under("shell hook", &times);
}

#[test]
fn p95_of_pre_tool_use_and_post_tool_use_with_the_sandbox_on_is_under_300_ms() {
    let f = fixture();
    let env = [("CTXHUB_SANDBOX", "force")];
    let cwd = f.root.to_string_lossy().into_owned();
    let pre = json!({"session_id": "lat-sb", "cwd": cwd, "hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "bun test"}});
    let post = json!({
        "session_id": "lat-sb", "cwd": cwd, "hook_event_name": "PostToolUse", "tool_name": "mcp__other__big",
        "tool_input": {}, "tool_response": {"content": [{"type": "text", "text": "y".repeat(20000)}]},
    });
    let (mut pres, mut posts) = (Vec::new(), Vec::new());
    for i in 0..RUNS {
        let a = f.h.run_hook_env(&pre, &env);
        let b = f.h.run_hook_env(&post, &env);
        assert_eq!(a.code, 0, "{}", a.stderr);
        assert_eq!(b.code, 0, "{}", b.stderr);
        if i == 0 {
            // the runs measure the real thing: a deny and a pointer
            let a: Value = serde_json::from_str(&a.stdout).unwrap();
            assert_eq!(a["hookSpecificOutput"]["permissionDecision"], "deny");
            let b: Value = serde_json::from_str(&b.stdout).unwrap();
            assert!(b["hookSpecificOutput"]["updatedMCPToolOutput"]
                .as_str()
                .unwrap()
                .contains("hub_find_output"));
        }
        pres.push(a.ms);
        posts.push(b.ms);
    }
    println!(
        "sandbox hook p95 (ms): {{\"pre\":{},\"post\":{}}}",
        p95(&pres),
        p95(&posts)
    );
    assert_under("pre", &pres);
    assert_under("post", &posts);
}

#[test]
fn p95_of_the_file_hook_from_a_parent_folder_is_under_300_ms() {
    let f = fixture();
    let parent = f.root.parent().unwrap().to_path_buf();
    let session = "lat-parent";
    let touch = |rel: String| {
        f.h.run_hook(&json!({
            "session_id": session, "cwd": parent.to_string_lossy(), "hook_event_name": "PostToolUse", "tool_name": "Edit",
            "tool_input": {"file_path": f.root.join(rel).to_string_lossy()},
        }))
    };
    // the first touch shows the repo's state block; the measured runs touch a repo the session already knows
    assert!(context_of(&touch("F0.cs".into()).stdout).is_some());
    let mut times = Vec::new();
    for i in 0..RUNS {
        let run = touch(format!("F{i}.cs"));
        assert_eq!(run.code, 0, "{}", run.stderr);
        times.push(run.ms);
    }
    println!(
        "file hook p95 (ms) from a parent folder over {RUNS} runs: {}",
        p95(&times)
    );
    assert_under("file hook from a parent folder", &times);
}

#[test]
fn p95_of_the_hooks_is_still_under_300_ms_with_50_knowledge_items() {
    let f = fixture();
    for n in 1..=50 {
        let mut item = json!({
            "key": format!("quy-uoc-ke-don-{n}"), "kind": "convention", "title": format!("Quy ước kê đơn thuốc số {n}"),
            "body": format!("Nội dung quy ước kê đơn thuốc số {n}.\n{}", "Chi tiết. ".repeat(40)), "refs": {"files": [format!("F{}.cs", n % 10)]},
        });
        if n % 5 != 0 {
            item["repo"] = json!("his");
        }
        f.h.put_item(item);
    }
    let t = measure(
        &f,
        "lat-kn",
        "nhắc lại quy ước kê đơn thuốc",
        |out, label| {
            // each hook renders knowledge items
            assert!(
                context_of(out)
                    .unwrap_or_default()
                    .contains("[convention] Quy ước kê đơn thuốc số"),
                "{label} shows no knowledge item"
            );
        },
    );
    report(" with 50 knowledge items", &t);
    for (label, v) in [
        ("session start", &t.start),
        ("prompt", &t.prompt),
        ("file", &t.file),
    ] {
        assert_under(label, v);
    }
}
