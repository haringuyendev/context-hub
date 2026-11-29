//! plugin/core/sandbox-run.ts: the excerpt hub_exec returns for an output that does not fit the reply: intent matches, the head, error
//! lines and the tail, filled in that order until the byte budget is used.
use regex::Regex;
use std::sync::LazyLock;

const EDGE_LINES: usize = 20;
const ERROR_LINES: usize = 20;
const MAX_LINE_CHARS: usize = 300;

static ERROR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)error|fail|exception|panic").unwrap());
static SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}_-]+").unwrap());

fn tokens(q: &str) -> Vec<String> {
    SPLIT
        .split(&q.to_lowercase())
        .filter(|t| t.encode_utf16().count() > 1)
        .map(String::from)
        .collect()
}

fn match_lines(lines: &[&str], toks: &[String]) -> Vec<String> {
    if toks.is_empty() {
        return vec![];
    }
    lines
        .iter()
        .filter(|l| {
            let x = l.to_lowercase();
            toks.iter().any(|t| x.contains(t.as_str()))
        })
        .map(|l| l.to_string())
        .collect()
}

/// `line` cut to its first `n` characters.
fn prefix(line: &str, n: usize) -> &str {
    match line.char_indices().nth(n) {
        Some((i, _)) => &line[..i],
        None => line,
    }
}

/// Fills the excerpt section by section until `fits` fails; the line that does not fit is cut to the longest prefix that does.
fn fill_excerpt(fits: &dyn Fn(&str) -> bool, sections: &[Vec<String>]) -> String {
    let mut excerpt = String::new();
    for section in sections {
        for raw in section {
            let line: String = if raw.chars().count() > MAX_LINE_CHARS {
                format!("{}…", prefix(raw, MAX_LINE_CHARS))
            } else {
                raw.clone()
            };
            let join = |part: &str| {
                if excerpt.is_empty() {
                    part.to_string()
                } else {
                    format!("{excerpt}\n{part}")
                }
            };
            let next = join(&line);
            if fits(&next) {
                excerpt = next;
                continue;
            }
            let (mut lo, mut hi) = (0usize, line.chars().count());
            while lo < hi {
                let mid = (lo + hi).div_ceil(2);
                if fits(&join(prefix(&line, mid))) {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            if lo > 0 {
                excerpt = join(prefix(&line, lo));
            }
            return excerpt;
        }
    }
    excerpt
}

/// Lines at the end of a failing output that its excerpt always tries to keep: tools print the error and the summary last.
const LAST_LINES: usize = 5;

/// Excerpt of a failing command's output within `budget` bytes, the error first: error lines (before the last lines), the last lines,
/// then the head. Under a tight budget the error and the end survive and the head goes.
pub fn failure_excerpt(text: &str, budget: usize) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let n = lines.len();
    let tail_at = n.saturating_sub(LAST_LINES);
    let error_at: Vec<usize> = (0..tail_at)
        .filter(|&i| ERROR_RE.is_match(lines[i]))
        .take(ERROR_LINES)
        .collect();
    let errors = error_at.iter().map(|&i| lines[i].to_string()).collect();
    let last = lines[tail_at..].iter().map(|l| l.to_string()).collect();
    let head = (0..tail_at.min(EDGE_LINES))
        .filter(|i| !error_at.contains(i))
        .map(|i| lines[i].to_string())
        .collect();
    fill_excerpt(&|e| e.len() <= budget, &[errors, last, head])
}

/// Excerpt of `text` within `budget` bytes: intent matches (from `pool` when given), head, error lines, tail.
pub fn build_excerpt(text: &str, intent: &str, budget: usize, pool: Option<&[String]>) -> String {
    let mut lines: Vec<&str> = text.split('\n').collect();
    if lines.last() == Some(&"") {
        lines.pop();
    }
    let toks = tokens(intent);
    let intent_lines = if toks.is_empty() {
        vec![]
    } else {
        match pool {
            Some(p) => match_lines(&p.iter().map(String::as_str).collect::<Vec<_>>(), &toks),
            None => match_lines(&lines, &toks),
        }
    };
    let n = lines.len();
    let to_vec = |s: &[&str]| s.iter().map(|l| l.to_string()).collect::<Vec<_>>();
    let head = to_vec(&lines[..n.min(EDGE_LINES)]);
    let mid_end = EDGE_LINES.max(n.saturating_sub(EDGE_LINES));
    let errors: Vec<String> = if n > EDGE_LINES {
        lines[EDGE_LINES..mid_end]
            .iter()
            .filter(|l| ERROR_RE.is_match(l))
            .take(ERROR_LINES)
            .map(|l| l.to_string())
            .collect()
    } else {
        vec![]
    };
    let tail = if n > mid_end {
        to_vec(&lines[mid_end..])
    } else {
        vec![]
    };
    let sections = if intent_lines.is_empty() {
        vec![head, errors, tail]
    } else {
        vec![intent_lines, head, errors, tail]
    };
    fill_excerpt(&|e| e.len() <= budget, &sections)
}
