//! Port of antigravity/install.ts: builds the Context Hub plugin for the Antigravity CLI (`agy`) and installs it with `agy plugin install`.
//! `agy plugin install` COPIES the directory, so the package carries its own copy of the ctxhub binary (the hooks and the bridge are its subcommands):
//! the commands in `hooks.json` and `mcp_config.json` are relative to the installed plugin directory and no path of this machine ends up in what `agy` reads.
//! The binary's own template lookup is `<binary dir>/plugin/templates`, so the package keeps the binary at its root and the templates under `plugin/templates`.
use crate::templates::{SUMMARY as SUMMARY_TEMPLATE, WORK_NOTE as WORK_NOTE_TEMPLATE};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const PLUGIN_NAME: &str = "ctxhub";
const MCP_SERVER: &str = "context-hub";
/// The binary inside the package; commands are relative to the plugin directory.
const BIN: &str = "ctxhub";
const DESCRIPTION: &str = "Context Hub cho Antigravity: nạp trạng thái repo và ghi chú của các phiên trước vào hội thoại, tra cứu theo prompt, ghi nhật ký file sửa, nhắc viết ghi chú khi dừng lượt, và 13 tool MCP của hub (cầu nối stdio). Im lặng ở repo chưa ghi danh.";
/// The version of the plugin the package announces (plugin/.claude-plugin/plugin.json at the time of the port).
pub const PLUGIN_VERSION: &str = "1.0.0";

const RULES: &str = include_str!("../../assets/install/antigravity-rules.md");
const SKILL: &str = include_str!("../../assets/install/antigravity-skill.md");

fn hook_command(sub: &str) -> String {
    format!("./{BIN} {sub} --agent antigravity")
}

/// Timeouts in seconds, as the contract measured them: 5 for the hooks that run on every model call, 30 for Stop.
fn hooks_json() -> Value {
    let hook = json!({"type": "command", "command": hook_command("hook"), "timeout": 5});
    json!({
        PLUGIN_NAME: {
            "SessionStart": [hook],
            "PreInvocation": [hook],
            "PreToolUse": [{"matcher": "read_file|run_command", "hooks": [hook]}],
            "PostToolUse": [{"matcher": "read_file|edit_file|write_file|run_command", "hooks": [hook]}],
            "Stop": [{"type": "command", "command": hook_command("stop"), "timeout": 30}],
        }
    })
}

fn mcp_json() -> Value {
    json!({"mcpServers": {MCP_SERVER: {"command": format!("./{BIN}"), "args": ["bridge"], "env": {}}}})
}

fn write_json(file: &Path, value: &Value) -> Result<()> {
    super::write_atomic(
        file,
        (serde_json::to_string_pretty(value)? + "\n").as_bytes(),
    )
    .with_context(|| format!("không ghi được {}", file.display()))
}

fn manifest_name(dir: &Path) -> Option<String> {
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("plugin.json")).ok()?).ok()?;
    v.get("name")?.as_str().map(str::to_string)
}

/// Writes the plugin directory `dest` (an absolute path) around the binary `bin`. A directory that already holds this plugin is replaced whole;
/// any other non-empty directory is refused and left alone.
pub fn build_plugin(dest: &Path, bin: &Path) -> Result<()> {
    if !dest.is_absolute() {
        bail!("{} không phải đường dẫn tuyệt đối", dest.display());
    }
    // read first: `bin` may live inside the directory about to be replaced
    let binary = std::fs::read(bin).with_context(|| format!("không đọc được {}", bin.display()))?;
    if dest.exists() {
        let empty = std::fs::read_dir(dest)
            .with_context(|| format!("không đọc được {}", dest.display()))?
            .next()
            .is_none();
        if !empty && manifest_name(dest).as_deref() != Some(PLUGIN_NAME) {
            bail!(
                "{} đã có và không phải thư mục plugin của Context Hub; không ghi đè.",
                dest.display()
            );
        }
        std::fs::remove_dir_all(dest)?;
    }
    let templates = dest.join("plugin").join("templates");
    std::fs::create_dir_all(&templates)?;
    let target = dest.join(BIN);
    std::fs::write(&target, binary)?;
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o755))?;
    std::fs::write(templates.join("summary.md"), SUMMARY_TEMPLATE)?;
    std::fs::write(templates.join("work-note.md"), WORK_NOTE_TEMPLATE)?;

    write_json(
        &dest.join("plugin.json"),
        &json!({"name": PLUGIN_NAME, "version": PLUGIN_VERSION, "description": DESCRIPTION}),
    )?;
    write_json(&dest.join("hooks.json"), &hooks_json())?;
    write_json(&dest.join("mcp_config.json"), &mcp_json())?;
    std::fs::create_dir_all(dest.join("rules"))?;
    std::fs::write(dest.join("rules").join("AGENTS.md"), RULES)?;
    std::fs::create_dir_all(dest.join("skills").join("ctxhub"))?;
    std::fs::write(dest.join("skills").join("ctxhub").join("SKILL.md"), SKILL)?;
    Ok(())
}

/// What `agy <args>` ended with: the exit code and its stdout and stderr together.
pub struct AgyOut {
    pub code: i32,
    pub out: String,
}

/// Runs `agy <args>`; a stand-in replaces it in tests, which never start agy.
pub type AgyRunner<'a> = &'a mut dyn FnMut(&[String]) -> Result<AgyOut>;

fn run_agy(args: &[String]) -> Result<AgyOut> {
    let out = std::process::Command::new("agy")
        .args(args)
        .output()
        .map_err(|e| anyhow::anyhow!("không chạy được agy: {e}"))?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(AgyOut {
        code: out.status.code().unwrap_or(1),
        out: text,
    })
}

fn agy(run: AgyRunner, args: &[&str]) -> Result<String> {
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    let AgyOut { code, out } = run(&args)?;
    if code != 0 {
        bail!(
            "agy {} thất bại (mã {code}):\n{}",
            args[..2].join(" "),
            out.trim()
        );
    }
    Ok(out.trim().to_string())
}

/// Builds into a temporary directory under `parent`, validates, installs over any earlier install; the temporary directory goes afterwards.
pub fn install_with(parent: &Path, bin: &Path, run: AgyRunner) -> Result<String> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = parent.join(format!("ctxhub-agy-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&tmp)?;
    let result = (|| {
        let dir: PathBuf = tmp.join(PLUGIN_NAME);
        build_plugin(&dir, bin)?;
        let dir = dir.to_string_lossy().into_owned();
        agy(run, &["plugin", "validate", &dir, "--strict"])?;
        agy(run, &["plugin", "install", &dir])
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

pub fn uninstall_with(run: AgyRunner) -> Result<String> {
    agy(run, &["plugin", "uninstall", PLUGIN_NAME])
}

/// `ctxhub install antigravity install`: the real `agy`, building under the system temporary directory.
pub fn install_via_agy(bin: &Path) -> Result<String> {
    install_with(&std::env::temp_dir(), bin, &mut run_agy)
}

pub fn uninstall_via_agy() -> Result<String> {
    uninstall_with(&mut run_agy)
}

/// The binary the Antigravity package launches: the installed `~/.local/bin/ctxhub` when there is one, as the Codex config and the git
/// hook use (a worktree build must not end up in the Antigravity plugin), else the running binary.
pub fn install_binary() -> Result<std::path::PathBuf> {
    ctxhub_core::config::installed_binary()
}

/// Builds the package into `dir` (an absolute path) around [install_binary]; never starts agy (the TS `build <dir>`).
pub fn install(dir: &Path) -> Result<()> {
    build_plugin(dir, &install_binary()?)
}
