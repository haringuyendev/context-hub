use std::process::Command;

#[test]
fn help_lists_subcommands() {
    let out = Command::new(env!("CARGO_BIN_EXE_ctxhub"))
        .arg("--help")
        .output()
        .unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    for sub in [
        "serve", "admin", "index", "hook", "stop", "bridge", "install",
    ] {
        assert!(text.contains(sub), "--help lacks {sub}: {text}");
    }
}
