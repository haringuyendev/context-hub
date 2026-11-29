//! Review follow-up (rust-port review.md, after fix-review): `ctxhub install antigravity` builds the package around ~/.local/bin/ctxhub
//! when it is installed there, as `install codex` and the git hook do (a worktree build must not end up in the Antigravity plugin); else
//! the running binary.
use ctxhub_plugin::install::antigravity::install_binary;
use std::os::unix::fs::PermissionsExt;

#[test]
fn antigravity_install_prefers_the_installed_binary_over_the_running_one() {
    let home = tempfile::tempdir().unwrap();
    let saved = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());
    let running = std::env::current_exe().unwrap();
    let before = install_binary().unwrap();
    let pinned = home.path().join(".local/bin/ctxhub");
    std::fs::create_dir_all(pinned.parent().unwrap()).unwrap();
    std::fs::write(&pinned, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&pinned, std::fs::Permissions::from_mode(0o755)).unwrap();
    let installed = install_binary().unwrap();
    let pkg = tempfile::tempdir().unwrap();
    let built = ctxhub_plugin::install::antigravity::install(pkg.path());
    match saved {
        Some(v) => std::env::set_var("HOME", v),
        None => std::env::remove_var("HOME"),
    }
    assert_eq!(before, running, "nothing installed: the running binary");
    assert_eq!(installed, pinned);
    built.unwrap();
    let packaged = walk(pkg.path())
        .into_iter()
        .filter(|f| f.file_name().is_some_and(|n| n == "ctxhub"))
        .map(|f| std::fs::read(f).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        packaged,
        vec![b"#!/bin/sh\n".to_vec()],
        "the package carries a copy of the installed binary"
    );
}

fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}
