//! Where the state of a root lives: `CTXHUB_HOME/projects/<hash>`, and how the `.ctxhub/` of an earlier version is taken over.
use ctxhub_core::config::{project_dir_of, root_of_dir, workdir_of};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

/// `CTXHUB_HOME` is process-wide: the tests take turns.
static ENV: Mutex<()> = Mutex::new(());

struct Fix {
    _lock: MutexGuard<'static, ()>,
    _tmp: tempfile::TempDir,
    base: PathBuf,
}

fn fix() -> Fix {
    let lock = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().canonicalize().unwrap();
    std::env::remove_var("CTXHUB_WORKDIR");
    std::env::set_var("CTXHUB_HOME", base.join(".ctxhub"));
    Fix {
        _lock: lock,
        _tmp: tmp,
        base,
    }
}

fn put(file: PathBuf, text: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, text).unwrap();
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn each_root_has_its_own_directory_under_the_home_and_a_symlink_names_the_same_root() {
    let f = fix();
    let (a, b) = (f.base.join("a"), f.base.join("b"));
    fs::create_dir_all(&a).unwrap();
    fs::create_dir_all(&b).unwrap();
    std::os::unix::fs::symlink(&a, f.base.join("link")).unwrap();
    let dir = workdir_of(&a);
    assert_eq!(dir.parent().unwrap(), f.base.join(".ctxhub/projects"));
    assert_eq!(dir.file_name().unwrap().len(), 16);
    assert_ne!(dir, workdir_of(&b));
    assert_eq!(dir, workdir_of(&f.base.join("link")));
    assert!(!dir.exists(), "asking for the place creates nothing");
}

#[test]
fn an_old_ctxhub_folder_is_copied_once_and_left_as_it_was() {
    let f = fix();
    let root = f.base.join("repo");
    let old = root.join(".ctxhub");
    put(old.join("repo.json"), r#"{"project":"p","repo":"r"}"#);
    put(old.join("session-outbox.jsonl"), "queued\n");
    put(old.join("sessions/s1.json"), "{}");
    put(old.join("sessions/s1.json.lock"), "x");
    put(old.join("outbox/n.json"), "{}");
    put(old.join("cache/parsed"), "x");
    put(old.join("indexing.json"), "{}");
    put(f.base.join("secret"), "s");
    std::os::unix::fs::symlink(f.base.join("secret"), old.join("sessions/link.json")).unwrap();
    let hour_ago = SystemTime::now() - Duration::from_secs(3600);
    fs::File::options()
        .append(true)
        .open(old.join("sessions/s1.json"))
        .unwrap()
        .set_modified(hour_ago)
        .unwrap();

    let dir = workdir_of(&root);
    assert_eq!(dir, project_dir_of(&root));
    assert_eq!(
        names(&dir),
        ["outbox", "repo.json", "session-outbox.jsonl", "sessions"]
    );
    assert_eq!(names(&dir.join("sessions")), ["s1.json"]);
    let at = fs::metadata(dir.join("sessions/s1.json"))
        .unwrap()
        .modified()
        .unwrap();
    assert!(at.elapsed().unwrap() > Duration::from_secs(3000));
    assert!(old.join("cache/parsed").exists() && old.join("sessions/s1.json.lock").exists());
    assert_eq!(names(&f.base.join(".ctxhub/projects")).len(), 1);
    let mode = fs::metadata(f.base.join(".ctxhub/projects"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);

    // the new place is the only one read from here on
    fs::write(dir.join("session-outbox.jsonl"), "").unwrap();
    assert_eq!(workdir_of(&root), dir);
    assert_eq!(
        fs::read_to_string(dir.join("session-outbox.jsonl")).unwrap(),
        ""
    );
    assert_eq!(
        fs::read_to_string(old.join("session-outbox.jsonl")).unwrap(),
        "queued\n"
    );
}

#[test]
fn many_threads_asking_at_once_leave_one_whole_copy() {
    let f = fix();
    let root = f.base.join("repo");
    for i in 0..50 {
        put(root.join(format!(".ctxhub/sessions/s{i}.json")), "{}");
    }
    std::thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| assert_eq!(names(&workdir_of(&root).join("sessions")).len(), 50));
        }
    });
    assert_eq!(names(&f.base.join(".ctxhub/projects")).len(), 1);
}

#[test]
fn when_the_copy_cannot_be_made_the_old_folder_stays_in_use() {
    let f = fix();
    let root = f.base.join("repo");
    put(root.join(".ctxhub/repo.json"), "{}");
    fs::write(f.base.join(".ctxhub"), "a file where the home should be").unwrap();
    assert_eq!(workdir_of(&root), root.join(".ctxhub"));
}

#[test]
fn the_state_home_is_not_the_old_folder_of_the_users_home() {
    let f = fix();
    put(f.base.join(".ctxhub/data/hub.sqlite"), "db");
    put(f.base.join(".ctxhub/sessions/x.json"), "{}");
    let dir = workdir_of(&f.base);
    assert_eq!(dir, project_dir_of(&f.base));
    assert!(!dir.exists());
}

#[test]
fn a_folder_enrolled_in_either_place_is_a_root() {
    let f = fix();
    let (new, old) = (f.base.join("new"), f.base.join("old"));
    fs::create_dir_all(new.join("sub")).unwrap();
    put(project_dir_of(&new).join("repo.json"), "{}");
    put(old.join(".ctxhub/repo.json"), "{}");
    fs::create_dir_all(old.join("sub")).unwrap();
    assert_eq!(root_of_dir(&new.join("sub")), Some(new));
    assert_eq!(root_of_dir(&old.join("sub")), Some(old));
    assert_eq!(root_of_dir(&f.base), None);
}
