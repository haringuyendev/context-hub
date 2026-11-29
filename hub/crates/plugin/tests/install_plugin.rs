//! New in the Rust port (no TS test): `ctxhub install plugin` copies the binary into the plugin folder and into `$HOME/.local/bin`.
mod common;

use common::{binary, run_ctxhub, TestHub};
use ctxhub_plugin::install::plugin::install_to;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn help_exits_0(bin: &Path) {
    let out = std::process::Command::new(bin)
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success(), "{} --help: {:?}", bin.display(), out);
}

fn executable(p: &Path) -> bool {
    p.is_file() && std::fs::metadata(p).unwrap().permissions().mode() & 0o111 != 0
}

#[test]
fn install_plugin_copies_binary() {
    let mut h = TestHub::new();
    let repo = h.tmp();
    let home = h.tmp();
    std::fs::create_dir_all(repo.join("plugin")).unwrap();
    install_to(&repo, binary(), &home).unwrap();
    let in_plugin = repo.join("plugin").join("bin").join("ctxhub");
    let in_path = home.join(".local").join("bin").join("ctxhub");
    for p in [&in_plugin, &in_path] {
        assert!(executable(p), "{}", p.display());
        help_exits_0(p);
    }
    // installing again over a copy that exists replaces it
    install_to(&repo, binary(), &home).unwrap();
    assert!(executable(&in_plugin) && executable(&in_path));
}

#[test]
fn install_plugin_from_the_command_line_uses_repo_root_and_home() {
    let mut h = TestHub::new();
    let repo = h.tmp();
    let home = h.tmp();
    std::fs::create_dir_all(repo.join("plugin")).unwrap();
    let r = run_ctxhub(
        &["install", "plugin", "--repo-root", &repo.to_string_lossy()],
        "",
        &[("HOME", &home.to_string_lossy())],
    );
    assert_eq!(r.code, 0, "{}", r.stderr);
    assert!(executable(&repo.join("plugin").join("bin").join("ctxhub")));
    assert!(executable(&home.join(".local").join("bin").join("ctxhub")));
}

#[test]
fn install_plugin_refuses_a_folder_without_plugin_and_writes_nothing() {
    let mut h = TestHub::new();
    let repo = h.tmp();
    let home = h.tmp();
    assert!(install_to(&repo, binary(), &home).is_err());
    assert!(!home.join(".local").exists());
    assert!(!repo.join("plugin").exists());
}
