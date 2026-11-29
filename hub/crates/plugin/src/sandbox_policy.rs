//! plugin/core/sandbox-policy.ts: the pre-tool decision of the output sandbox. Pure and fast (a stat and 512 bytes), and on any doubt it
//! says nothing (let it run).
use crate::adapters::{AgentAdapter, ExecArgs};
pub use crate::adapters::{BATCH_TOOL, EXEC_TOOL};
use crate::bash_rules::bash_rule_for;
use crate::repo::{real_path, resolve};
use crate::sandbox_config::is_raw;
use regex::Regex;
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const READ_BLOCK_BYTES: u64 = 16_384;
pub const FIND_TOOL: &str = "mcp__plugin_context-hub_context-hub__hub_find_output";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Http,
    Build,
    Read,
    Dump,
}

/// Why a call is refused, with the replacement the model is told to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Denial {
    pub reason: String,
    pub kind: Kind,
}

/// What the policy says: None lets the call run.
pub type Decision = Option<Denial>;

/// A tool call about to run: the tool's name and input as the sandbox sees them (Bash or Read shape) and the hook's cwd.
#[derive(Debug, Clone)]
pub struct ToolEvent {
    pub tool: String,
    pub input: Value,
    pub cwd: String,
}

/// What the decision reads besides the event: the home whose settings hold the Bash rules, and the adapter that words the replacement call
/// (Claude Code's form when none).
#[derive(Debug, Clone, Default)]
pub struct SandboxConfig<'a> {
    pub home: PathBuf,
    pub adapter: Option<&'a AgentAdapter>,
}

const MAX_REASON_BYTES: usize = 600;
const SKIP_EXT: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "pdf", "ipynb"];
const SOURCE_EXT: [&str; 19] = [
    "cs", "ts", "tsx", "js", "jsx", "mjs", "cjs", "py", "go", "rs", "java", "kt", "swift", "sql",
    "css", "scss", "html", "vue", "svelte",
];
const INFO_FLAGS: [&str; 4] = ["--version", "-v", "--help", "-h"];
const LIMITER_VERBS: [&str; 5] = ["head", "tail", "grep", "wc", "rg"];

static BUILD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(bun (test|run (test|build))|npm (test|run (test|build))|pnpm (test|build)|yarn (test|build)|npx tsc|bunx tsc|tsc|dotnet (build|test)|cargo (build|test)|go (test|build)|mvn|gradle)(\s|$)").unwrap()
});
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""[^"]*"|'[^']*'|\S+"#).unwrap());
static ENV_ASSIGN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*=").unwrap());
static QUOTED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#""[^"]*"|'[^']*'"#).unwrap());
static REDIRECT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(^|[^0-9&>])>>?\s*[^&\s]").unwrap());
static FD_REDIRECT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9]>>?\s*[^&\s]").unwrap());
static SHELL_SAFE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_./+-]+$").unwrap());

fn exec_call(adapter: Option<&AgentAdapter>, args: &ExecArgs) -> String {
    match adapter {
        Some(a) => a.exec_call(args),
        None => format!(
            "{EXEC_TOOL}({})",
            json!({"language": args.language, "code": args.code, "cwd": args.cwd, "intent": args.intent})
        ),
    }
}

fn decision(
    kind: Kind,
    why: &str,
    language: &str,
    code: &str,
    cwd: &str,
    adapter: Option<&AgentAdapter>,
) -> Decision {
    let call = exec_call(
        adapter,
        &ExecArgs {
            language: language.into(),
            code: code.into(),
            cwd: cwd.into(),
            intent: "<điều cần tìm>".into(),
        },
    );
    let reason = format!("{why}\nGọi thay: {call}\nCần xem đầy đủ: thêm tiền tố CTXHUB_RAW=1");
    (reason.len() <= MAX_REASON_BYTES).then_some(Denial { kind, reason })
}

/// The command with quoted text blanked out (same length in chars). None on unclosed quotes, heredocs or substitutions.
fn mask_of(chars: &[char]) -> Option<Vec<char>> {
    let mut masked: Vec<char> = Vec::with_capacity(chars.len());
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                } else if c == '\\' && q == '"' {
                    masked.extend([' ', ' ']);
                    i += 2;
                    continue;
                }
                masked.push(' ');
            }
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                masked.push(c);
            }
            None if c == '\\' => {
                masked.extend([' ', ' ']);
                i += 1;
            }
            None => masked.push(c),
        }
        i += 1;
    }
    let text: String = masked.iter().collect();
    if quote.is_some() || text.contains("<<") || text.contains('`') || text.contains("$(") {
        return None;
    }
    Some(masked)
}

/// Splits on `&&`, `||`, `;`, `|` and newlines outside quotes. None on unclosed quotes, heredocs or substitutions.
fn split_command(command: &str) -> Option<Vec<String>> {
    let chars: Vec<char> = command.chars().collect();
    let masked = mask_of(&chars)?;
    let mut parts: Vec<String> = vec![];
    let (mut start, mut i) = (0, 0);
    let slice = |from: usize, to: usize| {
        chars[from.min(chars.len())..to.min(chars.len())]
            .iter()
            .collect::<String>()
    };
    while i < masked.len() {
        let two = masked.get(i + 1).copied();
        let len = match (masked[i], two) {
            ('&', Some('&')) | ('|', Some('|')) => 2,
            (';', _) | ('|', _) | ('\n', _) => 1,
            _ => 0,
        };
        if len == 0 {
            i += 1;
            continue;
        }
        parts.push(slice(start, i));
        i += len;
        start = i;
    }
    parts.push(slice(start, chars.len()));
    Some(
        parts
            .into_iter()
            .map(|p| p.trim().to_string())
            .filter(|p| !p.is_empty())
            .collect(),
    )
}

fn words(segment: &str) -> Vec<String> {
    let mut out: Vec<String> = WORD
        .find_iter(segment)
        .map(|m| {
            let w = m.as_str();
            let mut cs = w.chars();
            match (cs.next(), w.chars().next_back()) {
                (Some(a @ ('"' | '\'')), Some(b)) if a == b && w.chars().count() >= 2 => {
                    w[1..w.len() - 1].to_string()
                }
                _ => w.to_string(),
            }
        })
        .collect();
    while out.first().is_some_and(|w| ENV_ASSIGN.is_match(w)) {
        out.remove(0);
    }
    out
}

fn redirects_to_file(segment: &str) -> bool {
    let bare = QUOTED.replace_all(segment, " ");
    REDIRECT.is_match(&bare) || FD_REDIRECT.is_match(&bare)
}

fn limits(segment: &str) -> bool {
    words(segment)
        .first()
        .is_some_and(|w| LIMITER_VERBS.contains(&w.as_str()))
        || redirects_to_file(segment)
}

fn big_file(path: &str, cwd: &str) -> Option<PathBuf> {
    let abs = resolve(Path::new(cwd), Path::new(path));
    let md = std::fs::metadata(&abs).ok()?;
    (md.is_file() && md.len() > READ_BLOCK_BYTES).then_some(abs)
}

fn has_nul(path: &Path) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else {
        return true;
    };
    let mut buf = [0u8; 512];
    let n = f.read(&mut buf).unwrap_or(0);
    buf[..n].contains(&0)
}

struct Hit {
    kind: Kind,
    why: &'static str,
}

fn classify(segment: &str, cwd: &str) -> Option<Hit> {
    const HTTP: &str = "Lệnh gọi mạng này có thể trả về nhiều dữ liệu.";
    let w = words(segment);
    let verb = w.first().map(String::as_str).unwrap_or("");
    let plain = w.join(" ");
    if verb == "curl" || verb == "wget" {
        return Some(Hit {
            kind: Kind::Http,
            why: HTTP,
        });
    }
    if (plain.starts_with("bun -e")
        || plain.starts_with("node -e")
        || plain.starts_with("deno eval"))
        && segment.contains("fetch(")
    {
        return Some(Hit {
            kind: Kind::Http,
            why: HTTP,
        });
    }
    if BUILD.is_match(&plain) && !w.iter().any(|a| INFO_FLAGS.contains(&a.as_str())) {
        return Some(Hit {
            kind: Kind::Build,
            why: "Lệnh build/test thường in rất nhiều dòng.",
        });
    }
    let rest = w.get(1..).unwrap_or(&[]);
    let file = match verb {
        "cat" | "less" | "more" => {
            let files: Vec<&String> = rest.iter().filter(|a| !a.starts_with('-')).collect();
            (files.len() == 1).then(|| files[0].clone())
        }
        "head" | "tail" => (rest.len() == 1 && !rest[0].starts_with('-')).then(|| rest[0].clone()),
        _ => None,
    };
    if file.is_some_and(|f| big_file(&f, cwd).is_some()) {
        return Some(Hit {
            kind: Kind::Dump,
            why: "File này lớn hơn 16 KB, đổ cả file sẽ tràn ngữ cảnh.",
        });
    }
    None
}

fn decide_bash(command: &str, cwd: &str, cfg: &SandboxConfig) -> Decision {
    if is_raw(command) {
        return None;
    }
    let parts = split_command(command)?;
    for (i, part) in parts.iter().enumerate() {
        let Some(hit) = classify(part, cwd) else {
            continue;
        };
        if redirects_to_file(part) || parts[i + 1..].iter().any(|p| limits(p)) {
            return None;
        }
        if bash_rule_for(command, Path::new(cwd), &cfg.home, None).is_some() {
            return None; // under the user's Bash deny/ask rule: Claude Code decides, no redirect around it
        }
        return decision(hit.kind, hit.why, "shell", command, cwd, cfg.adapter);
    }
    None
}

fn shell_quote(p: &str) -> String {
    if SHELL_SAFE.is_match(p) {
        p.to_string()
    } else {
        format!("'{}'", p.replace('\'', "'\\''"))
    }
}

fn decide_read(input: &Value, cwd: &str, cfg: &SandboxConfig) -> Decision {
    let file = input
        .get("file_path")
        .and_then(Value::as_str)
        .filter(|f| !f.is_empty())?;
    if input.get("offset").is_some_and(|v| !v.is_null())
        || input.get("limit").is_some_and(|v| !v.is_null())
    {
        return None;
    }
    let ext = Path::new(file)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if SKIP_EXT.contains(&ext.as_str()) || SOURCE_EXT.contains(&ext.as_str()) {
        return None;
    }
    let abs = big_file(file, cwd)?;
    if has_nul(&abs) {
        return None;
    }
    decision(
        Kind::Read,
        "File này lớn hơn 16 KB, đọc cả file sẽ tràn ngữ cảnh.",
        "shell",
        &format!("cat {}", shell_quote(&abs.to_string_lossy())),
        cwd,
        cfg.adapter,
    )
}

/// True when `child` (real path) is `root` or below it.
pub fn is_inside(child: &Path, root: &Path) -> bool {
    real_path(child).starts_with(real_path(root))
}

/// Whether the call is refused before it runs, and why. A Bash command that builds, tests, fetches or dumps a big file, or a Read of a big
/// data file, is sent to hub_exec; every other call, and every doubt, runs.
pub fn decide(event: &ToolEvent, cfg: &SandboxConfig) -> Decision {
    match event.tool.as_str() {
        "Bash" => decide_bash(
            event.input.get("command").and_then(Value::as_str)?,
            &event.cwd,
            cfg,
        ),
        "Read" => decide_read(&event.input, &event.cwd, cfg),
        _ => None,
    }
}
