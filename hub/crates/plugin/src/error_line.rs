//! The rule that picks the error line of a failed command's output (plugin/core/error-line.ts). The plugin stores the line with the command
//! record and sends it in the hint query; the hub reads the stored line back with the same rule.
use regex::Regex;
use std::sync::LazyLock;

/// The error line sent and stored is cut here (bytes).
pub const ERROR_LINE_BYTES: usize = 300;

/// Lines that only restate that something failed, and stack frames: nothing a past session can be matched on.
static GENERIC: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?i)^exit code:?\s*-?\d+\.?$",
        r"(?i)^command (failed|exited|interrupted).*$",
        r"(?i)^(error|errors|failed|failure|aborted|fatal)[.:!]?$",
        r"(?i)^build (failed|succeeded)\.?$",
        r"(?i)^npm (err!|warn|notice)",
        r"^(at|in)\s+\S.*[(:]",
        r"^at\s+\S+$",
        r#"^\s*File ".*", line \d+"#,
        r"(?i)^\s*\d+ (error|warning)\(s\)\.?$",
        r"(?i)^(\d+ )?(error|warning)s?\.?$",
    ]
    .iter()
    .map(|p| Regex::new(p).unwrap())
    .collect()
});

static LOOKS_LIKE_ERROR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)error|lỗi|fail|exception|fatal|cannot|not found|denied|refused").unwrap());

/// True for a line that only says the command failed, or a stack frame.
pub fn is_generic_line(line: &str) -> bool {
    let l = line.trim();
    l.is_empty() || GENERIC.iter().any(|re| re.is_match(l))
}

fn cut_bytes(s: &str, max: usize) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if out.len() + ch.len_utf8() > max {
            break;
        }
        out.push(ch);
    }
    out
}

/// The line of a failed command's output that names the error: the last line that reads like an error, else the last line that is not
/// generic; never a stack frame; None when nothing specific is left.
pub fn error_line_of(output: &str) -> Option<String> {
    let lines: Vec<&str> = output.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l).trim()).filter(|l| !is_generic_line(l)).collect();
    let line = lines.iter().rev().find(|l| LOOKS_LIKE_ERROR.is_match(l)).or(lines.last())?;
    Some(cut_bytes(line, ERROR_LINE_BYTES)).filter(|l| !l.is_empty())
}
