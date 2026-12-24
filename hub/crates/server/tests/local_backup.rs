//! Port of tests/local-backup.test.ts. The last case of the TS file starts the plugin's session-start hook against the restored hub; the hook
//! is not part of this crate, so that case reads the hub's own answer (GET /api/state) with the restored token instead.
mod common;

use axum::body::Body;
use axum::http::Request;
use common::Cli;
use ctxhub_server::local::{init, restore, InitOptions, RestoreOptions};
use ctxhub_server::{router, AppState};
use ctxhub_store::auth::{create_user, rotate_token, user_by_token, Role};
use ctxhub_store::backup::backup;
use ctxhub_store::queries::common::Answer;
use ctxhub_store::queries::history::{timeline, TimelineFilter};
use ctxhub_store::queries::source::get_source;
use ctxhub_store::Store;
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tower::ServiceExt;

const ORIGIN: &str = "git@example.com:org/his.git";

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// A hub on this machine in a directory whose name has a space, served by a router that keeps the db open.
struct Hub {
    data_dir: PathBuf,
    token: String,
    store: Arc<Store>,
    app: axum::Router,
}

fn start_hub(root: &Path, config_dir: &Path, port: u16) -> Hub {
    let data_dir = root.join("hub data");
    let report = init(&InitOptions {
        data_dir: &data_dir,
        config_dir,
        owner: "hai",
        port: Some(port),
        install_dir: Path::new("/nonexistent"),
    })
    .unwrap();
    Hub {
        app: serve(&data_dir),
        store: open(&data_dir),
        data_dir,
        token: report.token,
    }
}

fn open(data_dir: &Path) -> Arc<Store> {
    Arc::new(Store::open(&data_dir.join("hub.sqlite")).unwrap())
}

fn serve(data_dir: &Path) -> axum::Router {
    router(AppState {
        store: open(data_dir),
        data_dir: data_dir.to_path_buf(),
    })
}

async fn http(
    app: &axum::Router,
    method: &str,
    path: &str,
    token: &str,
    body: Option<&Value>,
) -> (u16, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(format!("http://hub{path}"))
        .header("authorization", format!("Bearer {token}"));
    let body = match body {
        Some(b) => {
            req = req.header("content-type", "application/json");
            Body::from(serde_json::to_vec(b).unwrap())
        }
        None => Body::empty(),
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = res.status().as_u16();
    let bytes = axum::body::to_bytes(res.into_body(), usize::MAX)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

impl Hub {
    async fn call(&self, path: &str, body: &Value) -> Value {
        let (status, v) = http(&self.app, "POST", path, &self.token, Some(body)).await;
        assert_eq!(status, 200, "{path}: {v}");
        v
    }

    async fn enrol(&self) {
        self.call("/api/repos", &json!({ "project": "example", "repo": "his", "origin": ORIGIN, "conventions": "his-server", "default_branch": "main", "exclude": [] })).await;
    }

    async fn note(&self, n: u32) {
        self.call(
            "/api/note",
            &json!({
                "project": "example", "repo": "his", "branch": "main", "commit": "c1", "session_id": format!("sess-{n}"), "auto": false, "dirty": false,
                "refs": { "files": [], "symbols": [], "features": [], "tickets": [] },
                "sections": { "doing": format!("Đang làm dở số {n}"), "done": "xong", "decisions": "", "abandoned": "", "pointers": "", "next": format!("Bước tiếp theo số {n}") },
            }),
        )
        .await;
    }
}

fn empty_target(root: &Path) -> PathBuf {
    let parent = tempfile::Builder::new()
        .prefix("new-")
        .tempdir_in(root)
        .unwrap()
        .keep();
    parent.join("restored hub")
}

fn restore_opts<'a>(data: &'a Path, config: &'a Path) -> RestoreOptions<'a> {
    RestoreOptions {
        data_dir: data,
        config_dir: config,
        owner: None,
        port: None,
        install_dir: Path::new("/nonexistent"),
    }
}

fn restore_err(file: &Path, opts: &RestoreOptions) -> String {
    format!("{:#}", restore(file, opts).unwrap_err())
}

// ---- local hub ----

#[test]
fn init_creates_an_admin_config_json_and_a_0600_token() {
    let root = tempfile::tempdir().unwrap();
    let cfg = root.path().join("cfg");
    let data = root.path().join("hub data");
    let report = init(&InitOptions {
        data_dir: &data,
        config_dir: &cfg,
        owner: "hai",
        port: None,
        install_dir: Path::new("/opt/ctxhub"),
    })
    .unwrap();
    let store = open(&data);
    let user = user_by_token(&store, &report.token).unwrap().unwrap();
    assert_eq!((user.name.as_str(), user.role), ("hai", Role::Admin));
    let config: Value =
        serde_json::from_str(&std::fs::read_to_string(cfg.join("config.json")).unwrap()).unwrap();
    assert_eq!(
        config,
        json!({ "server_url": "http://127.0.0.1:7777", "mode": "local", "data_dir": data.to_str().unwrap(), "install_dir": "/opt/ctxhub" })
    );
    assert_eq!(
        std::fs::read_to_string(cfg.join("token")).unwrap().trim(),
        report.token
    );
    assert_eq!(mode(&cfg.join("token")), 0o600);
}

#[test]
fn init_uses_the_port_it_is_given_and_refuses_a_hub_that_already_has_users() {
    let root = tempfile::tempdir().unwrap();
    let cfg = root.path().join("cfg");
    let data = root.path().join("data");
    let opts = |owner, port| InitOptions {
        data_dir: &data,
        config_dir: &cfg,
        owner,
        port,
        install_dir: Path::new("/x"),
    };
    init(&opts("hai", Some(7901))).unwrap();
    let config: Value =
        serde_json::from_str(&std::fs::read_to_string(cfg.join("config.json")).unwrap()).unwrap();
    assert_eq!(config["server_url"], "http://127.0.0.1:7901");
    let err = init(&opts("other", None)).unwrap_err();
    assert!(err.to_string().contains("đã khởi tạo"), "{err}");
}

#[test]
fn rotate_token_replaces_the_token_and_rejects_an_unknown_user() {
    let store = Store::open_memory().unwrap();
    let old = create_user(&store, "hai", Role::Admin).unwrap();
    let token = rotate_token(&store, "hai").unwrap();
    assert!(user_by_token(&store, &old).unwrap().is_none());
    assert_eq!(user_by_token(&store, &token).unwrap().unwrap().name, "hai");
    assert!(rotate_token(&store, "ghost")
        .unwrap_err()
        .to_string()
        .contains("ghost"));
}

// ---- backup and restore ----

#[tokio::test]
async fn backup_while_the_server_is_running_restores_every_submission() {
    let root = tempfile::tempdir().unwrap();
    let hub = start_hub(root.path(), &root.path().join("cfg"), 7777);
    hub.enrol().await;
    for n in [1, 2, 3] {
        hub.note(n).await;
    }
    let file = root.path().join("bak").join("hub.tar.gz");
    backup(&hub.data_dir, &file).unwrap(); // the server above still holds the db open

    let target = empty_target(root.path());
    restore(&file, &restore_opts(&target, &root.path().join("cfg2"))).unwrap();
    let store = open(&target);
    let Answer::Found(result) = store
        .read(|c| timeline(c, "example", &TimelineFilter::default()))
        .unwrap()
    else {
        panic!("no timeline")
    };
    assert_eq!(result.submissions.len(), 3);
    for s in &result.submissions {
        let Answer::Found(got) = store.read(|c| get_source(c, &target, &s.source)).unwrap() else {
            panic!("no source for {}", s.id)
        };
        assert!(got.text.contains("Đang làm dở số"));
        assert!(target
            .join("submissions")
            .join(s.id.to_string())
            .join("note.md")
            .exists());
    }
}

#[test]
fn backup_file_has_mode_0600() {
    let root = tempfile::tempdir().unwrap();
    let hub = start_hub(root.path(), &root.path().join("cfg"), 7777);
    let dir = root.path().join("bak");
    let file = dir.join("hub.tar.gz");
    backup(&hub.data_dir, &file).unwrap();
    assert_eq!(mode(&file), 0o600);
    backup(&hub.data_dir, &file).unwrap(); // overwriting keeps it private
    assert_eq!(mode(&file), 0o600);
    assert!(names(&dir).iter().all(|f| !f.contains(".tmp")));
}

#[test]
fn backup_refuses_a_file_inside_the_data_directory() {
    let root = tempfile::tempdir().unwrap();
    let hub = start_hub(root.path(), &root.path().join("cfg"), 7777);
    let inside = hub.data_dir.join("inside.tar.gz");
    let err = backup(&hub.data_dir, &inside).unwrap_err();
    assert!(err.to_string().contains("trong thư mục dữ liệu"), "{err}");
    assert!(!inside.exists());
}

#[test]
fn restore_refuses_a_non_empty_directory_and_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let cfg = root.path().join("cfg");
    let hub = start_hub(root.path(), &cfg, 7777);
    let file = root.path().join("bak").join("hub.tar.gz");
    backup(&hub.data_dir, &file).unwrap();
    let before = names(&cfg);

    let target = empty_target(root.path());
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("keep.txt"), "mine").unwrap();
    assert!(restore_err(&file, &restore_opts(&target, &cfg)).contains("không trống"));
    assert_eq!(names(&target), ["keep.txt"]);
    assert_eq!(
        std::fs::read_to_string(target.join("keep.txt")).unwrap(),
        "mine"
    );
    assert_eq!(names(&cfg), before);
    assert_eq!(names(target.parent().unwrap()), ["restored hub"]); // no staging leftovers
}

#[test]
fn restore_beside_the_projects_folder_of_the_plugin_keeps_it() {
    let root = tempfile::tempdir().unwrap();
    let cfg = root.path().join("cfg");
    let hub = start_hub(root.path(), &cfg, 7777);
    let file = root.path().join("bak").join("hub.tar.gz");
    backup(&hub.data_dir, &file).unwrap();
    // CTXHUB_DATA=~/.ctxhub: the hooks of this machine made projects/ there before the restore
    let target = empty_target(root.path());
    let journal = target.join("projects/0123456789abcdef/sessions/s.json");
    std::fs::create_dir_all(journal.parent().unwrap()).unwrap();
    std::fs::write(&journal, "nhật ký").unwrap();
    ctxhub_store::backup::restore(&file, &target, None).unwrap();
    assert!(target.join("hub.sqlite").is_file());
    assert_eq!(mode(&target), 0o700);
    assert_eq!(std::fs::read_to_string(&journal).unwrap(), "nhật ký");
    assert_eq!(names(target.parent().unwrap()), ["restored hub"]); // no staging leftovers

    let err = ctxhub_store::backup::restore(&file, &target, None).unwrap_err(); // a hub is there now
    assert!(err.to_string().contains("không trống"), "{err}");
}

#[test]
fn restore_into_an_existing_empty_directory_works() {
    let root = tempfile::tempdir().unwrap();
    let hub = start_hub(root.path(), &root.path().join("cfg"), 7777);
    let file = root.path().join("bak").join("hub.tar.gz");
    backup(&hub.data_dir, &file).unwrap();
    let target = empty_target(root.path());
    std::fs::create_dir_all(&target).unwrap();
    restore(&file, &restore_opts(&target, &root.path().join("cfg2"))).unwrap();
    assert!(target.join("hub.sqlite").exists());
}

#[test]
fn restore_issues_a_new_working_token_and_the_old_token_no_longer_works() {
    let root = tempfile::tempdir().unwrap();
    let hub = start_hub(root.path(), &root.path().join("cfg"), 7777);
    let file = root.path().join("bak").join("hub.tar.gz");
    backup(&hub.data_dir, &file).unwrap();

    let new_config = root.path().join("cfg2");
    let target = empty_target(root.path());
    let opts = RestoreOptions {
        port: Some(7902),
        install_dir: Path::new("/opt/ctxhub"),
        ..restore_opts(&target, &new_config)
    };
    let r = restore(&file, &opts).unwrap();
    assert_eq!(r.owner, "hai");
    assert_ne!(r.token, hub.token);

    let store = open(&target);
    assert!(user_by_token(&store, &hub.token).unwrap().is_none());
    let user = user_by_token(&store, &r.token).unwrap().unwrap();
    assert_eq!((user.name.as_str(), user.role), ("hai", Role::Admin));
    assert_eq!(
        std::fs::read_to_string(new_config.join("token"))
            .unwrap()
            .trim(),
        r.token
    );
    assert_eq!(mode(&new_config.join("token")), 0o600);
    let config: Value =
        serde_json::from_str(&std::fs::read_to_string(new_config.join("config.json")).unwrap())
            .unwrap();
    assert_eq!(
        config,
        json!({ "server_url": "http://127.0.0.1:7902", "mode": "local", "data_dir": target.to_str().unwrap(), "install_dir": "/opt/ctxhub" })
    );
    // the original hub, still running, is untouched
    assert_eq!(
        user_by_token(&hub.store, &hub.token).unwrap().unwrap().name,
        "hai"
    );
}

#[test]
fn restore_picks_the_earliest_admin_as_owner_unless_one_is_named() {
    let root = tempfile::tempdir().unwrap();
    let cfg = root.path().join("cfg");
    let hub = start_hub(root.path(), &cfg, 7777);
    create_user(&hub.store, "second", Role::Admin).unwrap();
    create_user(&hub.store, "dev1", Role::Dev).unwrap();
    let file = root.path().join("bak").join("hub.tar.gz");
    backup(&hub.data_dir, &file).unwrap();
    let with_owner = |target: &Path, owner| {
        restore(
            &file,
            &RestoreOptions {
                owner,
                ..restore_opts(target, &cfg)
            },
        )
    };
    assert_eq!(
        with_owner(&empty_target(root.path()), None).unwrap().owner,
        "hai"
    );
    assert_eq!(
        with_owner(&empty_target(root.path()), Some("second"))
            .unwrap()
            .owner,
        "second"
    );
    assert!(format!(
        "{:#}",
        with_owner(&empty_target(root.path()), Some("ghost")).unwrap_err()
    )
    .contains("ghost"));
}

#[tokio::test]
async fn restore_rejects_a_truncated_or_corrupt_backup_and_leaves_everything_alone() {
    let root = tempfile::tempdir().unwrap();
    let cfg = root.path().join("cfg");
    let hub = start_hub(root.path(), &cfg, 7777);
    hub.enrol().await;
    for n in [1, 2, 3] {
        hub.note(n).await;
    }
    let bak = root.path().join("bak");
    let good = bak.join("hub.tar.gz");
    backup(&hub.data_dir, &good).unwrap();
    let cut = bak.join("cut.tar.gz");
    let bytes = std::fs::read(&good).unwrap();
    std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
    let junk = bak.join("junk.tar.gz");
    std::fs::write(&junk, "this is not an archive").unwrap();

    let before = names(&cfg);
    for bad in [&cut, &junk] {
        let target = empty_target(root.path());
        assert!(restore_err(bad, &restore_opts(&target, &cfg)).contains("sao lưu"));
        assert!(!target.exists());
        assert!(names(target.parent().unwrap()).is_empty());
    }
    assert_eq!(names(&cfg), before);
}

fn tar_ok(args: &[&str]) {
    let st = std::process::Command::new("tar")
        .args(args)
        .env("COPYFILE_DISABLE", "1")
        .status()
        .unwrap();
    assert!(st.success(), "tar {args:?}");
}

#[test]
fn restore_refuses_an_archive_that_contains_a_symlink_and_writes_nothing() {
    let root = tempfile::tempdir().unwrap();
    let cfg = root.path().join("cfg");
    let hub = start_hub(root.path(), &cfg, 7777);
    let good = root.path().join("bak").join("hub.tar.gz");
    backup(&hub.data_dir, &good).unwrap();
    // victim: a real hub db outside the target that a followed link would modify
    let victim = root.path().join("victim").join("other.sqlite");
    std::fs::create_dir_all(victim.parent().unwrap()).unwrap();
    rusqlite::Connection::open(&victim)
        .unwrap()
        .execute("CREATE TABLE t(x)", [])
        .unwrap();
    let before = std::fs::read(&victim).unwrap();

    for member in ["hub.sqlite", "submissions/1/payload"] {
        let real = root
            .path()
            .join(format!("unpacked-{}", member.replace('/', "_")));
        std::fs::create_dir_all(&real).unwrap();
        tar_ok(&["-xzf", good.to_str().unwrap(), "-C", real.to_str().unwrap()]);
        if member == "hub.sqlite" {
            std::fs::remove_file(real.join("hub.sqlite")).unwrap();
        } else {
            std::fs::create_dir_all(real.join("submissions").join("1")).unwrap();
        }
        std::os::unix::fs::symlink(&victim, real.join(member)).unwrap();
        let evil = root
            .path()
            .join(format!("evil-{}.tar.gz", member.replace('/', "_")));
        tar_ok(&[
            "-czf",
            evil.to_str().unwrap(),
            "-C",
            real.to_str().unwrap(),
            "hub.sqlite",
            "submissions",
        ]);

        let target = empty_target(root.path());
        let config_before = names(&cfg);
        assert!(restore_err(&evil, &restore_opts(&target, &cfg)).contains("sao lưu"));
        assert!(!target.exists());
        assert!(names(target.parent().unwrap()).is_empty());
        assert_eq!(names(&cfg), config_before);
        assert_eq!(std::fs::read(&victim).unwrap(), before);
    }
}

#[tokio::test]
async fn restore_then_session_start_works_with_an_empty_config_dir() {
    let root = tempfile::tempdir().unwrap();
    let hub = start_hub(root.path(), &root.path().join("cfg"), 7777);
    hub.enrol().await;
    hub.note(7).await;
    let file = root.path().join("bak").join("hub.tar.gz");
    backup(&hub.data_dir, &file).unwrap();

    // a new machine: nothing but the backup file
    let new_config = root.path().join("cfg-new");
    assert!(!new_config.exists());
    let target = empty_target(root.path());
    restore(&file, &restore_opts(&target, &new_config)).unwrap();
    let token = std::fs::read_to_string(new_config.join("token")).unwrap();
    let app = serve(&target);

    // the clone's origin is all the new hub needs: it finds the enrolled repo, and the session-start state carries the unfinished note
    let (status, repo) = http(
        &app,
        "GET",
        &format!("/api/repo?origin={ORIGIN}"),
        token.trim(),
        None,
    )
    .await;
    assert_eq!(status, 200, "{repo}");
    assert_eq!(repo["repo"], "his");
    let (status, state) = http(
        &app,
        "GET",
        "/api/state?project=example&repo=his&branch=main",
        token.trim(),
        None,
    )
    .await;
    assert_eq!(status, 200, "{state}");
    assert!(state.to_string().contains("Đang làm dở số 7"), "{state}");
}

// ---- command line ----

#[test]
fn admin_command_line_init_backup_and_restore_run_through_the_binary_without_a_token_on_the_screen()
{
    let cli = Cli::new();
    let base = cli.root.path();
    let data = base.join("data dir");
    let file = base.join("out.tar.gz");
    let target = base.join("restored");
    let init = cli.admin(&data, &["init", "--owner", "hai", "--port", "7903"]);
    assert_eq!(init.code, 0, "{}", init.both());
    let token = std::fs::read_to_string(cli.config_dir().join("token"))
        .unwrap()
        .trim()
        .to_string();
    assert!(!init.both().contains(&token));
    assert_eq!(cli.admin(&data, &["repo", "list"]).code, 0);
    assert_eq!(
        cli.admin(&data, &["backup", file.to_str().unwrap()]).code,
        0
    );
    let restored = cli.admin(&target, &["restore", file.to_str().unwrap()]);
    assert_eq!(restored.code, 0, "{}", restored.both());
    assert!(!restored.both().contains(
        std::fs::read_to_string(cli.config_dir().join("token"))
            .unwrap()
            .trim()
    ));
    assert_eq!(
        cli.admin(&target, &["restore", file.to_str().unwrap()])
            .code,
        1
    ); // target is no longer empty
}
