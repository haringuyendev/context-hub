//! Review finding (Nit 4): `ctxhub install codex` writes ~/.local/bin/ctxhub into the Codex config when it is installed there, as the git
//! hook does (a worktree build must not end up in ~/.codex); else the running binary.
use ctxhub_plugin::install::codex::install_binary;
use std::os::unix::fs::PermissionsExt;

#[test]
fn codex_install_prefers_the_installed_binary_over_the_running_one() {
    let home = tempfile::tempdir().unwrap();
    let saved = std::env::var_os("HOME");
    std::env::set_var("HOME", home.path());
    let running = std::env::current_exe().unwrap();
    let before = install_binary().unwrap();
    let pinned = home.path().join(".local/bin/ctxhub");
    std::fs::create_dir_all(pinned.parent().unwrap()).unwrap();
    std::fs::write(&pinned, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&pinned, std::fs::Permissions::from_mode(0o644)).unwrap();
    let not_executable = install_binary().unwrap();
    std::fs::set_permissions(&pinned, std::fs::Permissions::from_mode(0o755)).unwrap();
    let installed = install_binary().unwrap();
    match saved {
        Some(v) => std::env::set_var("HOME", v),
        None => std::env::remove_var("HOME"),
    }
    assert_eq!(before, running, "nothing installed: the running binary");
    assert_eq!(
        not_executable, running,
        "a file that cannot run is not used"
    );
    assert_eq!(installed, pinned);
}
