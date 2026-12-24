//! The prompt (plugin/core/events/prompt.ts): context for a prompt that clearly matches something the hub holds.
use crate::adapters::{AgentAdapter, CanonicalEvent};
use crate::events::session_start::NO_SESSION;
use crate::frame::{relevant, strip_hub_data};
use crate::hub_client::{hub, Method};
use crate::journal::{load_journal, start_journal, update_journal};
use crate::local::start_unknown;
use crate::render::{render_recall, render_recall_in};
use crate::repo::{cached_context, resolve_repo, RepoContext};
use crate::session_index::session_roots;
use crate::session_log::{append_records, to_record, RawRecord, RecordKind};
use crate::types::RecallItem;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

/// The items that answer the prompt; one that shares no specific word with it is not worth the room.
fn answering(prompt: &str, items: Vec<RecallItem>) -> Vec<RecallItem> {
    items
        .into_iter()
        .filter(|it| {
            // a feature the prompt names by its code, as a whole word (`sửa phần queries`): the hub already decided the
            // prompt names it, so a plain word counts as a code with digits does
            if it.kind == "feature" && names_feature(prompt, &it.title) {
                return true;
            }
            // what a note is about, beside its words
            let named = it
                .note
                .as_ref()
                .map(|n| {
                    [
                        &n.refs.features,
                        &n.refs.tickets,
                        &n.refs.files,
                        &n.refs.symbols,
                    ]
                    .iter()
                    .flat_map(|v| v.iter().map(String::as_str))
                    .collect::<Vec<_>>()
                    .join(" ")
                })
                .unwrap_or_default();
            let file = it.source.get("file").and_then(Value::as_str).unwrap_or("");
            let body = it.body.as_deref().unwrap_or(&it.snippet);
            relevant(prompt, &it.title, &[body, named.as_str(), file].join("\n"))
        })
        .collect()
}

fn recall(project: &str, repo: &str, prompt: &str, exclude: &[String]) -> Vec<RecallItem> {
    let body = json!({"project": project, "repo": repo, "prompt": prompt, "exclude": exclude});
    hub(Method::Post, "/api/recall", Some(&body), 2000)
        .and_then(|v| serde_json::from_value(v.get("items")?.clone()).ok())
        .unwrap_or_default()
}

fn remember_shown(ctx: &RepoContext, session_id: &str, shown: Vec<String>) {
    if !shown.is_empty() {
        update_journal(ctx, session_id, |j| {
            for k in shown {
                if !j.injected.contains(&k) {
                    j.injected.push(k);
                }
            }
        });
    }
}

/// Context for a prompt that clearly matches something the hub holds; None otherwise. Items shown earlier in the session are not shown again.
pub fn on_prompt(a: &AgentAdapter, input: &Value) -> Option<String> {
    let prompt = strip_hub_data(&a.prompt(input)); // the hub's own earlier blocks are never searched
    if prompt.is_empty() {
        return None;
    }
    let session_id = Some(a.session_id(input))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| NO_SESSION.to_string());
    let cwd = a.cwd(input);
    let said = to_record(RecordKind::User, RawRecord::text(&prompt));
    // kept on this machine before the hub is asked who this folder is
    let local = start_unknown(Path::new(&cwd), &session_id);
    let kept = local
        .as_ref()
        .and_then(|l| append_records(l, &session_id, said.clone().into_iter().collect()));
    let Some(ctx) = resolve_repo(Path::new(&cwd)) else {
        if let Some(local) = &local {
            update_journal(local, &session_id, |_| {});
        }
        let text = recall_touched(&session_id, &prompt)?;
        return Some(a.context(CanonicalEvent::Prompt, &text, None));
    };
    // the hub knows the repo: this prompt is taken back before the journal is settled, and recorded for the hub below; not when another
    // hook merged it as local already
    let for_hub = kept.is_none_or(|f| std::fs::remove_file(f).is_ok());
    let journal = start_journal(&ctx, &session_id);
    if let Some(said) = said {
        // before the recall: a silent hub still leaves the prompt in the log
        if for_hub {
            append_records(&ctx, &session_id, vec![said]);
        }
        update_journal(&ctx, &session_id, |_| {}); // the prompt is the natural point to merge what shell hooks appended since the last one
    }
    let items = answering(
        &prompt,
        recall(&ctx.cfg.project, &ctx.cfg.repo, &prompt, &journal.injected),
    );
    if items.is_empty() {
        return None;
    }
    let text = render_recall_in(&ctx, &items);
    // An item the size cap cut off was not shown, so it may come again.
    let shown = items
        .iter()
        .filter(|it| text.contains(&it.source.to_string()))
        .map(|it| it.key.clone())
        .collect();
    remember_shown(&ctx, &session_id, shown);
    Some(a.context(CanonicalEvent::Prompt, &text, None))
}

/// A session folder the hub does not know (a parent of many checkouts): recall only from the repos the session touched, in one hub call for
/// the project of the repo touched last (R28). Each shown item is remembered in the journal of the repo it belongs to. None before any touch.
fn recall_touched(session_id: &str, prompt: &str) -> Option<String> {
    let touched: Vec<RepoContext> = session_roots(session_id)
        .iter()
        .filter_map(|(root, _)| cached_context(Path::new(root)))
        .collect();
    let first = touched.first()?;
    let (project, repo) = (first.cfg.project.clone(), first.cfg.repo.clone());
    let mut by_repo: HashMap<String, &RepoContext> = HashMap::new();
    for c in touched.iter().filter(|c| c.cfg.project == project) {
        by_repo.entry(c.cfg.repo.clone()).or_insert(c); // newest checkout wins
    }
    let mut exclude: Vec<String> = vec![];
    for c in &touched {
        for k in load_journal(c, session_id)
            .map(|j| j.injected)
            .unwrap_or_default()
        {
            if !exclude.contains(&k) {
                exclude.push(k);
            }
        }
    }
    // a knowledge item of the whole project (no repo) belongs to the project queried, so it may come too
    let repo_of = |it: &RecallItem| {
        it.source
            .get("repo")
            .and_then(Value::as_str)
            .map(String::from)
    };
    let project_wide = |it: &RecallItem| it.kind == "knowledge" && repo_of(it).is_none();
    let items: Vec<RecallItem> = answering(prompt, recall(&project, &repo, prompt, &exclude))
        .into_iter()
        .filter(|it| project_wide(it) || repo_of(it).is_some_and(|r| by_repo.contains_key(&r)))
        .collect();
    if items.is_empty() {
        return None;
    }
    let ctx_of = |it: &RecallItem| -> &RepoContext {
        by_repo
            .get(repo_of(it).as_deref().unwrap_or(""))
            .copied()
            .unwrap_or(first)
    };
    let text = render_recall(&ctx_of, &items);
    let mut roots: Vec<&RepoContext> = vec![];
    for it in &items {
        let c = ctx_of(it);
        if !roots.iter().any(|r| r.root == c.root) {
            roots.push(c); // a project-wide item is remembered in the journal of the repo queried
        }
    }
    for c in roots {
        let shown = items
            .iter()
            .filter(|it| ctx_of(it).root == c.root && text.contains(&it.source.to_string()))
            .map(|it| it.key.clone())
            .collect();
        remember_shown(c, session_id, shown);
    }
    Some(text)
}

/// True when the feature code (the first word of a feature title) is a whole word of `prompt`, case ignored.
fn names_feature(prompt: &str, title: &str) -> bool {
    let Some(code) = title.split_whitespace().next() else {
        return false;
    };
    let code = code.to_lowercase();
    prompt
        .to_lowercase()
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
        .any(|w| w == code)
}
