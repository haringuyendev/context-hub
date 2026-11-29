//! plugin/core/tools/batch.ts: hub_batch. Runs shell commands in order in one cwd, stores each output, and answers the queries over them,
//! always within the reply limit once the commands have run.
use super::exec::{check_shell, resolve_cwd, timeout_of};
use super::{fail, ok, ToolCtx, ToolResult, REPLY_LIMIT};
use crate::output_store::{mask, FindOpts, OutputKind, Put};
use crate::sandbox_run::failure_excerpt;
use crate::script_run::{run, Language, ScriptOpts, ScriptResult};
use crate::tool_text::{len16, utf16_prefix};
use crate::usage::report_usage;
use serde::Serialize;
use serde_json::Value;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const MAX_COMMANDS: usize = 20;
const MAX_QUERIES: usize = 5;
const HITS_PER_QUERY: usize = 5;
const LABEL_CHARS: usize = 40;
const QUERY_CHARS: usize = 60;
const CONCURRENCY_DEFAULT: usize = 4;
const CONCURRENCY_MAX: usize = 8;
const BUDGET_MAX_MS: u64 = 600_000;

#[derive(Debug, Clone, Serialize)]
struct Hit {
    label: String,
    text: String,
}

#[derive(Debug, Clone, Serialize)]
struct Row {
    label: String,
    exit_code: i32,
    bytes: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    /// Head, error lines and tail of a failing command's output (exit code not 0), so no extra call is needed to see the error.
    #[serde(skip_serializing_if = "Option::is_none")]
    excerpt: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    not_run: bool,
}

#[derive(Debug, Clone, Serialize)]
struct Answer {
    query: String,
    hits: Vec<Hit>,
}

#[derive(Debug, Clone, Serialize)]
struct Reply {
    commands: Vec<Row>,
    results: Vec<Answer>,
}

fn clip(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Cuts the text to `n` UTF-16 units, never leaving half a surrogate pair at the end.
fn cut(s: &str, n: usize) -> String {
    utf16_prefix(s, n, true)
}

fn size(r: &Reply) -> usize {
    serde_json::to_string(r).map_or(usize::MAX, |s| s.len())
}

/// Index of the longest item (the first one among equals), None for an empty list.
fn longest(lens: impl Iterator<Item = usize>) -> Option<usize> {
    lens.enumerate()
        .fold(None, |m: Option<(usize, usize)>, (i, l)| match m {
            Some((_, ml)) if l <= ml => m,
            _ => Some((i, l)),
        })
        .map(|(i, _)| i)
}

/// Splits `room` bytes among outputs of the given lengths: an even share each, where an output shorter than its share takes only its
/// length and leaves the rest to the longer ones. The result keeps the order of `lens`.
fn share(lens: &[usize], room: usize) -> Vec<usize> {
    let mut order: Vec<usize> = (0..lens.len()).collect();
    order.sort_by_key(|&i| lens[i]);
    let mut out = vec![0; lens.len()];
    let mut left = room;
    for (k, &i) in order.iter().enumerate() {
        let part = lens[i].min(left / (lens.len() - k));
        out[i] = part;
        left -= part;
    }
    out
}

/// Runs the commands with `workers` threads, each taking the next command in turn; one worker is the old one-after-another run. With a
/// budget, each command gets at most what is left of it, and a command not started before it runs out is not run (None). The results keep
/// the order of `cmds`; a command the runner could not start carries its error text.
fn run_all(
    cmds: &[(&str, &str)],
    dir: &Path,
    timeout: u64,
    project: &Path,
    workers: usize,
    budget: Option<Duration>,
) -> Vec<Option<Result<ScriptResult, String>>> {
    let start = Instant::now();
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<Result<ScriptResult, String>>>> =
        cmds.iter().map(|_| Mutex::new(None)).collect();
    let work = || loop {
        let i = next.fetch_add(1, Ordering::SeqCst);
        let Some((_, command)) = cmds.get(i) else {
            return;
        };
        let limit = match budget {
            None => timeout,
            Some(b) => {
                let left = b.saturating_sub(start.elapsed()).as_millis() as u64;
                if left == 0 {
                    continue;
                }
                timeout.min(left)
            }
        };
        let r = run(ScriptOpts::new(
            Language::Shell,
            *command,
            dir.to_path_buf(),
            limit,
            project.to_path_buf(),
        ))
        .map_err(|e| e.to_string());
        if let Ok(mut s) = slots[i].lock() {
            *s = Some(r);
        }
    };
    std::thread::scope(|s| {
        for _ in 0..workers.clamp(1, cmds.len().max(1)) {
            s.spawn(work);
        }
    });
    slots
        .into_iter()
        .map(|m| m.into_inner().ok().flatten())
        .collect()
}

/// Bytes a JSON excerpt field adds beyond its text: the key, quotes and comma.
const EXCERPT_KEY: usize = 14;
/// Below this many UTF-16 units an excerpt says nothing useful and is dropped.
const EXCERPT_MIN: usize = 16;

/// Makes the reply fit without ever failing after commands ran: trim the longest hit text, drop hits, then shrink labels and queries
/// (longest first), then drop ids, and as a last resort drop the query results.
fn fit(reply: &mut Reply, limit: usize) {
    while size(reply) > limit {
        if let Some(r) = longest(
            reply
                .commands
                .iter()
                .map(|c| c.excerpt.as_deref().map_or(0, len16)),
        )
        .filter(|r| reply.commands[*r].excerpt.is_some())
        {
            let c = &mut reply.commands[r];
            let e = c.excerpt.take().unwrap_or_default();
            let keep = (len16(&e) as f64 * 0.8).floor() as usize;
            if keep >= EXCERPT_MIN {
                c.excerpt = Some(cut(&e, keep));
            }
            continue;
        }
        let hits: Vec<(usize, usize)> = reply
            .results
            .iter()
            .enumerate()
            .flat_map(|(ri, r)| (0..r.hits.len()).map(move |hi| (ri, hi)))
            .collect();
        if let Some(i) = longest(
            hits.iter()
                .map(|(ri, hi)| len16(&reply.results[*ri].hits[*hi].text)),
        ) {
            let (ri, hi) = hits[i];
            let hit = &mut reply.results[ri].hits[hi];
            if len16(&hit.text) > 0 {
                hit.text = cut(&hit.text, (len16(&hit.text) as f64 * 0.8).floor() as usize);
                continue;
            }
        }
        if let Some(last) = reply.results.iter_mut().rev().find(|r| !r.hits.is_empty()) {
            last.hits.pop();
            continue;
        }
        let row = longest(reply.commands.iter().map(|c| len16(&c.label)));
        let qs = longest(reply.results.iter().map(|r| len16(&r.query)));
        let widest_is_command = match (row, qs) {
            (Some(r), Some(q)) => len16(&reply.results[q].query) <= len16(&reply.commands[r].label),
            (Some(_), None) => true,
            _ => false,
        };
        if widest_is_command {
            if let Some(r) = row.filter(|r| len16(&reply.commands[*r].label) > 0) {
                let c = &mut reply.commands[r];
                c.label = cut(&c.label, len16(&c.label) / 2);
                continue;
            }
        } else if let Some(q) = qs.filter(|q| len16(&reply.results[*q].query) > 0) {
            let r = &mut reply.results[q];
            r.query = cut(&r.query, len16(&r.query) / 2);
            continue;
        }
        if let Some(c) = reply.commands.iter_mut().find(|c| c.id.is_some()) {
            c.id = None;
            continue;
        }
        if !reply.results.is_empty() {
            reply.results.clear();
            continue;
        }
        return;
    }
}

pub fn batch_tool(args: &Value, ctx: &ToolCtx) -> ToolResult {
    let commands = match args.get("commands").and_then(Value::as_array) {
        Some(c) if !c.is_empty() => c,
        _ => return fail("thiếu commands"),
    };
    if commands.len() > MAX_COMMANDS {
        return fail(format!("tối đa {MAX_COMMANDS} lệnh mỗi lần"));
    }
    let mut parsed: Vec<(&str, &str)> = vec![];
    for (i, c) in commands.iter().enumerate() {
        let label = c
            .get("label")
            .and_then(Value::as_str)
            .filter(|l| !l.is_empty());
        let command = c
            .get("command")
            .and_then(Value::as_str)
            .filter(|l| !l.trim().is_empty());
        match (label, command) {
            (Some(l), Some(c)) => parsed.push((l, c)),
            _ => return fail(format!("lệnh thứ {} thiếu label hoặc command", i + 1)),
        }
    }
    let mut queries: Vec<String> = vec![];
    if let Some(q) = args.get("queries") {
        let Some(list) = q.as_array().filter(|l| l.iter().all(Value::is_string)) else {
            return fail("queries phải là mảng chuỗi");
        };
        queries = list
            .iter()
            .filter_map(Value::as_str)
            .filter(|q| !q.trim().is_empty())
            .take(MAX_QUERIES)
            .map(String::from)
            .collect();
    }

    let dir = match resolve_cwd(args.get("cwd"), ctx) {
        Ok(d) => d,
        Err(e) => return fail(e),
    };
    for (label, command) in &parsed {
        if let Some(refusal) = check_shell(command, ctx) {
            return fail(format!(
                "lệnh \"{}\" bị dừng, chưa chạy lệnh nào. {refusal}",
                clip(label, LABEL_CHARS)
            ));
        }
    }
    let Some(s) = (ctx.store)() else {
        return fail("không mở được kho output cục bộ");
    };

    let limit = ctx.reply_limit.unwrap_or(REPLY_LIMIT).min(REPLY_LIMIT);
    let timeout = timeout_of(args.get("timeout_ms"));
    let parallel = args
        .get("parallel")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let (workers, budget) = if parallel {
        let workers = args
            .get("concurrency")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .map_or(CONCURRENCY_DEFAULT, |n| {
                n.clamp(1.0, CONCURRENCY_MAX as f64) as usize
            });
        let budget = args
            .get("budget_ms")
            .and_then(Value::as_f64)
            .filter(|n| n.is_finite())
            .map_or(BUDGET_MAX_MS, |n| {
                n.clamp(1.0, BUDGET_MAX_MS as f64).ceil() as u64
            });
        (workers, Some(Duration::from_millis(budget)))
    } else {
        (1, None)
    };
    let results = run_all(&parsed, &dir, timeout, &ctx.project_dir, workers, budget);
    let mut reply = Reply {
        commands: vec![],
        results: vec![],
    };
    let mut ids: Vec<String> = vec![];
    let mut source = 0usize;
    let mut failed: Vec<(usize, String)> = vec![];
    for ((label, _), r) in parsed.iter().zip(results) {
        let Some(r) = r else {
            reply.commands.push(Row {
                label: clip(label, LABEL_CHARS),
                exit_code: -1,
                bytes: 0,
                id: None,
                excerpt: None,
                not_run: true,
            });
            continue;
        };
        let r = match r {
            Ok(r) => r,
            Err(e) => {
                // the runner could not start it: the other commands' rows stay, this one says why
                reply.commands.push(Row {
                    label: clip(label, LABEL_CHARS),
                    exit_code: -1,
                    bytes: 0,
                    id: None,
                    excerpt: Some(cut(&mask(&e), 200)),
                    not_run: false,
                });
                continue;
            }
        };
        let bytes = r.stdout.len();
        source += bytes;
        let put = s
            .put(&Put::new(&ctx.session, label, &r.stdout).kind(OutputKind::Batch))
            .ok();
        let mut row = Row {
            label: clip(label, LABEL_CHARS),
            exit_code: r.exit.unwrap_or(-1),
            bytes,
            id: None,
            excerpt: None,
            not_run: false,
        };
        if let Some(p) = put {
            ids.push(p.id.clone());
            row.id = Some(p.id);
        }
        if row.exit_code != 0 {
            failed.push((reply.commands.len(), mask(&r.stdout)));
        }
        reply.commands.push(row);
    }
    let empty = |q: &String| Answer {
        query: clip(q, QUERY_CHARS),
        hits: vec![],
    };
    // failing commands get their excerpt first; the queries share what is left
    if !failed.is_empty() {
        let frame = size(&Reply {
            commands: reply.commands.clone(),
            results: queries.iter().map(empty).collect(),
        });
        // each command can use at most its whole excerpt; share the room by that, build, measure the JSON (escaping makes it longer than
        // the text) and give back the overflow, as hub_exec's fit_excerpt does
        let caps: Vec<usize> = failed
            .iter()
            .map(|(_, out)| failure_excerpt(out, usize::MAX).len() + EXCERPT_KEY)
            .collect();
        let mut room = limit.saturating_sub(frame);
        for _ in 0..12 {
            for ((i, out), part) in failed.iter().zip(share(&caps, room)) {
                let e = failure_excerpt(out, part.saturating_sub(EXCERPT_KEY));
                reply.commands[*i].excerpt = (!e.is_empty()).then_some(e);
            }
            let over = size(&Reply {
                commands: reply.commands.clone(),
                results: queries.iter().map(empty).collect(),
            })
            .saturating_sub(limit);
            if over == 0 || room == 0 {
                break;
            }
            room = room.saturating_sub(over + 1);
        }
    }
    if !queries.is_empty() && !ids.is_empty() {
        let base = size(&Reply {
            commands: reply.commands.clone(),
            results: queries.iter().map(empty).collect(),
        });
        let room = (limit.saturating_sub(base) / queries.len()).saturating_sub(48);
        for q in &queries {
            let opts = FindOpts {
                ids: Some(ids.clone()),
                max_bytes: Some(room.max(64)),
                limit: Some(HITS_PER_QUERY),
                ..Default::default()
            };
            let hits = s
                .search(q, &opts)
                .map(|f| {
                    f.hits
                        .into_iter()
                        .map(|h| Hit {
                            label: clip(&h.label, LABEL_CHARS),
                            text: h.text,
                        })
                        .collect()
                })
                .unwrap_or_default(); // no answer for this query
            reply.results.push(Answer {
                query: clip(q, QUERY_CHARS),
                hits,
            });
        }
    } else {
        reply.results = queries.iter().map(empty).collect();
    }
    fit(&mut reply, limit);
    let text = serde_json::to_string(&reply).unwrap_or_default();
    report_usage("hub_batch", text.len() as u64, source as u64);
    let _ = s.record_usage(&ctx.session, "hub_batch", text.len() as i64, source as i64); // best effort
    ok(text)
}

#[cfg(test)]
mod tests {
    use super::share;

    #[test]
    fn share_gives_short_outputs_what_they_need_and_the_rest_to_long_ones() {
        assert_eq!(share(&[10, 1000, 1000], 900), vec![10, 445, 445]);
    }

    #[test]
    fn share_of_nothing_is_empty_and_no_room_gives_zero() {
        assert_eq!(share(&[], 900), Vec::<usize>::new());
        assert_eq!(share(&[50], 0), vec![0]);
    }
}
