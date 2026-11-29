//! The rule that picks the error line of a failed command's output (plugin/core/error-line.ts, src/error-line.ts). The plugin stores the
//! line with the command record and sends it in the hint query; the hub reads the stored line back with the same rule, so both
//! call this one function.
use regex::Regex;
use std::sync::LazyLock;

/// The error line sent and stored is cut here (bytes).
pub const ERROR_LINE_BYTES: usize = 300;

/// True for a line that only says the command failed, or a stack frame: nothing a past session can be matched on.
pub fn is_generic_line(line: &str) -> bool {
    static GENERIC: LazyLock<Vec<Regex>> = LazyLock::new(|| {
        [
            r"(?i)^exit code:?\s*-?[0-9]+\.?$",
            r"(?i)^command (failed|exited|interrupted).*$",
            r"(?i)^(error|errors|failed|failure|aborted|fatal)[.:!]?$",
            r"(?i)^build (failed|succeeded)\.?$",
            r"(?i)^npm (err!|warn|notice)",
            r"^(at|in)\s+\S.*[(:]",
            r"^at\s+\S+$",
            r#"^\s*File ".*", line [0-9]+"#,
            r"(?i)^\s*[0-9]+ (error|warning)\(s\)\.?$",
            r"(?i)^([0-9]+ )?(error|warning)s?\.?$",
        ]
        .iter()
        .map(|p| Regex::new(p).unwrap())
        .collect()
    });
    let l = line.trim();
    l.is_empty() || GENERIC.iter().any(|re| re.is_match(l))
}

fn cut_bytes(s: &str, max: usize) -> String {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_string()
}

/// The last line of a failed command's output that reads like an error, else the last line that is not generic; never a stack
/// frame; None when nothing specific is left.
pub fn error_line_of(output: &str) -> Option<String> {
    static ERRORISH: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)error|lỗi|fail|exception|fatal|cannot|not found|denied|refused").unwrap()
    });
    let lines: Vec<&str> = output
        .split('\n')
        .map(|l| l.trim_end_matches('\r').trim())
        .filter(|l| !is_generic_line(l))
        .collect();
    let line = lines
        .iter()
        .rev()
        .find(|l| ERRORISH.is_match(l))
        .or(lines.last())?;
    Some(cut_bytes(line, ERROR_LINE_BYTES))
}
