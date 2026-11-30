//! Broad discovery search (src/queries/fast-search.ts): community-clustered discovery graphs (the `discovery:` nodes of the unified graph),
//! graph-hop expansion, and the unified hub search (docs, knowledge, notes, features, commits). Answers within 6,144 bytes and pages
//! through `more`.
use super::common::{
    find_project, project_of, select_states, Answer, RepoState, Source, SourceKind,
};
use super::graph_impact::staleness_for;
use super::r#ref::{at_of, encode_ref, with_ref};
use super::search::{search, SearchKind, SearchOptions};
use crate::auth::HttpError;
use crate::reply::{cut_text, decode_cursor, Call};
use crate::usage::{note_source, page_object_sourced, Sourced};
use anyhow::Result;
use ctxhub_core::text::{fold_text, fts_terms, split_identifier};
use regex::Regex;
use rusqlite::{params, Connection};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::LazyLock;

pub const FAST_SEARCH_BYTES: usize = 6144;
pub const FAST_SEARCH_MAX_QUERY_CHARS: usize = 500;
const DEFAULT_DEPTH: i64 = 1;
const MAX_DEPTH: i64 = 2;
const DEFAULT_LIMIT: i64 = 12;
const MAX_LIMIT: i64 = 30;
const TRIGRAM_MIN: usize = 3;
const DISCOVERY: &str = "discovery:";

pub const FAST_SEARCH_DESCRIPTION: &str = "Tra cứu khám phá diện rộng trên đồ thị cộng đồng (code + docs) kết hợp FTS/trigram, knowledge, work notes, features và commits. Dùng khi tìm tổng quan, khái niệm, ngữ cảnh rộng hoặc repo đa ngôn ngữ; lập kế hoạch/tác động chi tiết dùng `hub`. Hỗ trợ mở rộng depth 0..2 hop, trả trong 6.144 byte (có `more` thì gọi lại đúng `more`).";

const STOP_WORDS: &[&str] = &[
    // Vietnamese
    "anh", "chi", "em", "toi", "minh", "ban", "va", "la", "cua", "cho", "voi", "trong", "tren",
    "duoi", "mot", "nhung", "cac", "nhieu", "khong", "chua", "co", "duoc", "bi", "boi", "tai",
    "theo", "ve", "nay", "kia", "do", "day", "thi", "ma", "de", "neu", "khi", "cung", "van", "con",
    "lai", "nua", "roi", "da", "dang", "se", "can", "muon", "giup", "lam", "hay", "the", "nao",
    "gi", "sao", "nhu", "tu", "den", "ra", "vao", "len", "xuong", "rat", "hon", "qua", "xem",
    "tim", "tong", "quan", // English
    "the", "and", "for", "with", "this", "that", "from", "are", "was", "were", "have", "has",
    "had", "not", "but", "you", "your", "can", "could", "should", "would", "will", "please", "how",
    "what", "why", "when", "where", "which", "who", "there", "their", "then", "than", "into",
    "out", "about", "just", "also", "some", "any", "all", "get", "got", "let", "need", "want",
    "help", "show", "find",
];
const RELATIONAL_TERMS: &[&str] = &[
    "call",
    "calls",
    "caller",
    "callers",
    "callee",
    "callees",
    "link",
    "links",
    "linked",
    "connect",
    "connects",
    "connected",
    "related",
    "relation",
    "depend",
    "depends",
    "dependency",
    "dependencies",
    "import",
    "imports",
    "extend",
    "extends",
    "implement",
    "implements",
    "use",
    "uses",
    "used",
    "flow",
    "flows",
    "hub",
    "community",
    "cluster",
    "goi",
    "lien",
    "ket",
    "noi",
    "phu",
    "thuoc",
    "cum",
];

static TEST_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(^|/)(test|tests|spec|specs|__tests__|HIS\.Tests)/|\.(test|spec)\.[a-z0-9]+$")
        .unwrap()
});

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FastSearchArgs {
    pub query: Option<String>,
    pub project: Option<String>,
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub depth: Option<i64>,
    pub limit: Option<i64>,
    pub include_external: Option<bool>,
    pub demote_tests: Option<bool>,
    pub cursor: Option<String>,
}

/// A discovery node read back from the unified graph; `key` is the node id of the payload (without the `discovery:` prefix).
#[derive(Debug, Clone)]
pub struct DNode {
    pub id: i64,
    key: String,
    label: String,
    file: String,
    line: i64,
    kind: String,
    community: Option<i64>,
    degree: i64,
    search_text: String,
}

struct EdgeRow {
    src: i64,
    dst: i64,
    relation: String,
    confidence: String,
    weight: f64,
}

/// A JSON number that prints as an integer when it is one, as JS does.
fn num(f: f64) -> Value {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        Value::from(f as i64)
    } else {
        Value::from(f)
    }
}

fn d_variants(token: &str) -> Vec<String> {
    let folded = fold_text(token);
    let replaced = fold_text(&token.replace(['đ', 'Đ'], "d"));
    if folded == replaced {
        vec![folded]
    } else {
        vec![folded, replaced]
    }
}

fn tokenize_fast_query(raw: &str) -> Vec<String> {
    static PART: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\p{L}\p{N}_./-]+").unwrap());
    let mut tokens: Vec<String> = Vec::new();
    for part in PART.find_iter(raw).map(|m| m.as_str()) {
        let mut pieces = vec![part.to_string()];
        pieces.extend(split_identifier(part));
        for p in pieces {
            for v in d_variants(&p) {
                let clean =
                    v.trim_matches(|c: char| !c.is_ascii_lowercase() && !c.is_ascii_digit());
                if clean.chars().count() >= 2 {
                    tokens.push(clean.to_string());
                }
            }
        }
    }
    let stop = |t: &str| STOP_WORDS.contains(&t);
    let filtered: Vec<&String> = tokens
        .iter()
        .filter(|t| !stop(t) && !RELATIONAL_TERMS.contains(&t.as_str()))
        .collect();
    let chosen: Vec<&String> = if filtered.is_empty() {
        tokens.iter().filter(|t| !stop(t)).collect()
    } else {
        filtered
    };
    let chosen: Vec<&String> = if chosen.is_empty() {
        tokens.iter().collect()
    } else {
        chosen
    };
    let mut out: Vec<String> = Vec::new();
    for t in chosen {
        if !out.contains(t) {
            out.push(t.clone());
        }
    }
    out.truncate(16);
    out
}

fn build_ref(state: &RepoState, file: &str, line: i64) -> Option<(String, String)> {
    if file.is_empty() {
        return None;
    }
    let lower = file.to_lowercase();
    let kind = if [".md", ".mdx", ".txt"].iter().any(|e| lower.ends_with(e)) {
        SourceKind::Doc
    } else {
        SourceKind::Code
    };
    let src = Source {
        submission_id: state.submission_id,
        repo: Some(state.repo.clone()),
        branch: Some(state.branch.clone()),
        commit: Some(state.commit.clone()),
        file: file.to_string(),
        line: Some(if line > 0 { line } else { 1 }),
        end_line: None,
        kind,
    };
    Some((encode_ref(&src), at_of(&src)))
}

fn safe_fts_match(terms: &[String]) -> Option<String> {
    let parts: Vec<String> = terms
        .iter()
        .filter_map(|t| fts_terms(t))
        .map(|s| format!("{s}*"))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" OR "))
}

fn safe_trigram_match(terms: &[String]) -> Option<String> {
    let parts: Vec<String> = terms
        .iter()
        .filter(|t| t.chars().count() >= TRIGRAM_MIN)
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" OR "))
}

fn score_seed(node: &DNode, terms: &[String], demote_tests: bool) -> (f64, Vec<String>) {
    let folded_label = fold_text(&node.label.replace(['đ', 'Đ'], "d"));
    let folded_file = fold_text(&node.file.replace(['đ', 'Đ'], "d"));
    let mut matched: Vec<String> = Vec::new();
    let mut bonus = 0.0;
    for term in terms {
        if node.search_text.contains(term.as_str())
            || folded_label.contains(term.as_str())
            || folded_file.contains(term.as_str())
        {
            matched.push(term.clone());
            if folded_label == *term {
                bonus += 5.0;
            } else if folded_label.starts_with(term.as_str()) {
                bonus += 2.5;
            } else if folded_label.contains(term.as_str()) {
                bonus += 1.5;
            }
            if folded_file.contains(term.as_str()) {
                bonus += 1.0;
            }
        }
    }
    if matched.is_empty() {
        return (0.0, matched);
    }
    let coverage = matched.len() as f64 / terms.len().max(1) as f64;
    let mut score =
        coverage * coverage * 10.0 + bonus + ((node.degree.max(0) as f64).ln_1p() / 5.0).min(1.0);
    if matches!(node.kind.as_str(), "endpoint" | "document" | "entity") {
        score += 0.5;
    }
    if demote_tests && !node.file.is_empty() && TEST_PATH.is_match(&node.file) {
        score *= 0.25;
    }
    ((score * 1000.0).round() / 1000.0, matched)
}

const NODE_COLS: &str = "n.id, n.key, n.name, coalesce(n.file, ''), coalesce(n.line, 1), n.kind, json_extract(n.attrs, '$.community'), coalesce(json_extract(n.attrs, '$.degree'), 0)";

fn dnode(r: &rusqlite::Row, text_col: usize) -> rusqlite::Result<DNode> {
    let key: String = r.get(1)?;
    Ok(DNode {
        id: r.get(0)?,
        key: key.strip_prefix(DISCOVERY).unwrap_or(&key).to_string(),
        label: r.get::<_, Option<String>>(2)?.unwrap_or_default(),
        file: r.get(3)?,
        line: r.get(4)?,
        kind: r.get(5)?,
        community: r.get(6)?,
        degree: r.get(7)?,
        search_text: r.get::<_, Option<String>>(text_col)?.unwrap_or_default(),
    })
}

/// (rsk, community id) -> (repo, how many nodes matched in it)
type CommunityHits = Vec<((String, i64), (String, usize))>;

struct Neighbor {
    node: DNode,
    hop: i64,
    via: String,
    relation: String,
    confidence: String,
    weight: f64,
}

fn confidence_rank(c: &str) -> i64 {
    match c {
        "EXTRACTED" => 0,
        "INFERRED" => 1,
        "AMBIGUOUS" => 2,
        _ => 9,
    }
}

/// Broad multi-source discovery search across community-clustered discovery graphs, graph-hop neighbourhood expansion, and unified
/// hub search hits (docs, knowledge, notes, features, commits). The reply carries its size before paging (see `Sourced`).
pub fn fast_search(c: &Connection, args: &FastSearchArgs) -> Result<Sourced> {
    let start = decode_cursor("fast_search", args.cursor.as_deref())?;
    let query = args.query.as_deref().map_or("", str::trim).to_string();
    if query.is_empty() {
        return Err(HttpError::new(422, "missing_field:query").into());
    }
    if query.chars().count() > FAST_SEARCH_MAX_QUERY_CHARS {
        return Err(HttpError::new(422, "invalid_field:query").into());
    }
    let depth = args.depth.unwrap_or(DEFAULT_DEPTH);
    if !(0..=MAX_DEPTH).contains(&depth) {
        return Err(HttpError::new(422, "invalid_field:depth").into());
    }
    let limit = args.limit.unwrap_or(DEFAULT_LIMIT);
    if !(1..=MAX_LIMIT).contains(&limit) {
        return Err(HttpError::new(422, "invalid_field:limit").into());
    }
    let limit_n = limit as usize;
    let include_external = args.include_external == Some(true);
    let demote_tests = args.demote_tests != Some(false);

    let slug = project_of(c, args.project.as_deref(), args.repo.as_deref())?;
    let Some(project) = find_project(c, &slug)? else {
        return Ok(note_source(
            serde_json::to_value(super::common::empty("project_not_found"))?,
            None,
        ));
    };
    let all_states = select_states(c, &project, args.branch.as_deref())?;
    let states: Vec<RepoState> = match &args.repo {
        Some(r) => all_states.into_iter().filter(|s| &s.repo == r).collect(),
        None => all_states,
    };
    if let (Some(repo), true) = (&args.repo, states.is_empty()) {
        let exists = c
            .prepare("SELECT 1 FROM submissions WHERE project_id = ?1 AND repo = ?2 LIMIT 1")?
            .exists(params![project.id, repo])?;
        if !exists {
            return Ok(note_source(
                serde_json::to_value(super::common::empty("repo_not_found"))?,
                None,
            ));
        }
    }

    let terms = tokenize_fast_query(&query);
    let fts_expr = safe_fts_match(&terms);
    let trigram_expr = safe_trigram_match(&terms);

    let mut seeds: Vec<(Map<String, Value>, f64, i64)> = Vec::new();
    let mut neighbor_items: Vec<Value> = Vec::new();
    let mut edge_items: Vec<Value> = Vec::new();
    let mut touched_files: Vec<String> = Vec::new();
    let mut touched_symbols: Vec<String> = Vec::new();
    let touch = |list: &mut Vec<String>, s: &str| {
        if !list.iter().any(|x| x == s) {
            list.push(s.to_string());
        }
    };
    let mut community_hits: CommunityHits = Vec::new();
    let hit_community =
        |hits: &mut CommunityHits, rsk: &str, repo: &str, community: Option<i64>| {
            let Some(id) = community else { return };
            match hits.iter_mut().find(|h| h.0 .0 == rsk && h.0 .1 == id) {
                Some(h) => h.1 .1 += 1,
                None => hits.push(((rsk.to_string(), id), (repo.to_string(), 1))),
            }
        };
    let mut seen_seed_keys: HashSet<String> = HashSet::new();

    // One statement per text source for the whole project, not one per repo state.
    let metas: Vec<Option<f64>> = states.iter().map(|s| discovery_meta(c, &s.rsk)).collect();
    let rsks_where = |with_meta: bool| -> Vec<String> {
        states
            .iter()
            .zip(&metas)
            .filter(|(_, m)| m.is_some() == with_meta)
            .map(|(s, _)| s.rsk.clone())
            .collect()
    };
    let mut discovery = discovery_candidates(
        c,
        &rsks_where(true),
        fts_expr.as_deref(),
        trigram_expr.as_deref(),
        &terms,
        limit_n,
    )?;
    let mut symbols = match &fts_expr {
        Some(expr) => symbol_candidates(c, &rsks_where(false), expr, limit)?,
        None => HashMap::new(),
    };

    for (state, meta) in states.iter().zip(metas) {
        if let Some(hub_threshold) = meta {
            let candidates = discovery.remove(&state.rsk).unwrap_or_default();
            struct Scored {
                node: DNode,
                score: f64,
                matched: Vec<String>,
            }
            let mut scored: Vec<Scored> = candidates
                .into_iter()
                .filter(|n| include_external || n.kind != "external")
                .map(|n| {
                    let (score, matched) = score_seed(&n, &terms, demote_tests);
                    Scored {
                        node: n,
                        score,
                        matched,
                    }
                })
                .filter(|s| s.score > 0.0)
                .collect();
            scored.sort_by(|a, b| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(b.node.degree.cmp(&a.node.degree))
                    .then(a.node.key.cmp(&b.node.key))
            });
            // Keep the top `limit` plus one per query term, so one prolific term does not starve the others.
            let mut selected: Vec<usize> = (0..scored.len().min(limit_n)).collect();
            let mut picked: HashSet<usize> = selected.iter().copied().collect();
            for term in &terms {
                if selected.len() >= limit_n + terms.len() {
                    break;
                }
                if !selected.iter().any(|&i| scored[i].matched.contains(term)) {
                    if let Some(extra) = (0..scored.len())
                        .find(|i| !picked.contains(i) && scored[*i].matched.contains(term))
                    {
                        selected.push(extra);
                        picked.insert(extra);
                    }
                }
            }

            let mut cache: HashMap<i64, DNode> = HashMap::new();
            for &i in &selected {
                let Scored { node, score, .. } = &scored[i];
                cache.insert(node.id, node.clone());
                let mut item = Map::new();
                item.insert("repo".into(), json!(state.repo));
                item.insert("id".into(), json!(node.key));
                item.insert("label".into(), json!(cut_text(&node.label, 160)));
                item.insert("kind".into(), json!(node.kind));
                if !node.file.is_empty() {
                    item.insert("file".into(), json!(node.file));
                    item.insert("line".into(), json!(node.line));
                }
                item.insert("community".into(), json!(node.community));
                item.insert("degree".into(), json!(node.degree));
                item.insert("score".into(), num(*score));
                if let Some((r, at)) = build_ref(state, &node.file, node.line) {
                    item.insert("ref".into(), json!(r));
                    item.insert("at".into(), json!(at));
                }
                seeds.push((item, *score, node.degree));
                seen_seed_keys.insert(format!("{}:{}", state.repo, node.label));
                if !node.file.is_empty() {
                    touch(&mut touched_files, &node.file);
                }
                touch(&mut touched_symbols, &node.label);
                hit_community(&mut community_hits, &state.rsk, &state.repo, node.community);
            }

            if depth > 0 && !selected.is_empty() {
                let seed_nodes: Vec<DNode> =
                    selected.iter().map(|&i| scored[i].node.clone()).collect();
                let mut visited: HashSet<i64> = seed_nodes.iter().map(|n| n.id).collect();
                let mut frontier: Vec<DNode> = seed_nodes.clone();
                let mut state_neighbors: Vec<Neighbor> = Vec::new();
                let mut induced: BTreeMap<(i64, i64, String), EdgeRow> = BTreeMap::new();
                for hop in 1..=depth {
                    if frontier.is_empty() {
                        break;
                    }
                    // Guard against exploding through god nodes beyond hop 1
                    let expandable: Vec<&DNode> = if hop == 1 {
                        frontier.iter().collect()
                    } else {
                        frontier
                            .iter()
                            .filter(|n| (n.degree as f64) < hub_threshold)
                            .collect()
                    };
                    if expandable.is_empty() {
                        break;
                    }
                    let ids = serde_json::to_string(
                        &expandable.iter().map(|n| n.id).collect::<Vec<_>>(),
                    )?;
                    let edges = edges_touching(c, &ids)?;
                    let frontier_set: HashSet<i64> = expandable.iter().map(|n| n.id).collect();
                    let mut neighbor_ids: Vec<i64> = Vec::new();
                    for e in &edges {
                        if frontier_set.contains(&e.src) && !visited.contains(&e.dst) {
                            neighbor_ids.push(e.dst);
                        }
                        if frontier_set.contains(&e.dst) && !visited.contains(&e.src) {
                            neighbor_ids.push(e.src);
                        }
                    }
                    load_nodes(c, &state.rsk, &neighbor_ids, &mut cache)?;
                    let mut next_frontier: Vec<DNode> = Vec::new();
                    let mut step: Vec<Neighbor> = Vec::new();
                    for e in &edges {
                        let from_src = frontier_set.contains(&e.src) && !visited.contains(&e.dst);
                        let from_dst = frontier_set.contains(&e.dst) && !visited.contains(&e.src);
                        let mut pairs: Vec<(i64, i64)> = Vec::new();
                        if from_src {
                            pairs.push((e.src, e.dst));
                        }
                        if from_dst {
                            pairs.push((e.dst, e.src));
                        }
                        for (via, target_id) in pairs {
                            let Some(target) = cache.get(&target_id) else {
                                continue;
                            };
                            if (!include_external && target.kind == "external")
                                || visited.contains(&target_id)
                            {
                                continue;
                            }
                            visited.insert(target_id);
                            next_frontier.push(target.clone());
                            let via_key = cache.get(&via).map_or(String::new(), |n| n.key.clone());
                            step.push(Neighbor {
                                node: target.clone(),
                                hop,
                                via: via_key,
                                relation: e.relation.clone(),
                                confidence: e.confidence.clone(),
                                weight: e.weight,
                            });
                            induced.insert(
                                (e.src, e.dst, e.relation.clone()),
                                EdgeRow {
                                    src: e.src,
                                    dst: e.dst,
                                    relation: e.relation.clone(),
                                    confidence: e.confidence.clone(),
                                    weight: e.weight,
                                },
                            );
                        }
                    }
                    step.sort_by(|a, b| {
                        confidence_rank(&a.confidence)
                            .cmp(&confidence_rank(&b.confidence))
                            .then(
                                b.weight
                                    .partial_cmp(&a.weight)
                                    .unwrap_or(std::cmp::Ordering::Equal),
                            )
                            .then(b.node.degree.cmp(&a.node.degree))
                    });
                    state_neighbors.extend(step.into_iter().take(limit_n * 2));
                    next_frontier.truncate(limit_n * 2);
                    frontier = next_frontier;
                }

                // Also capture direct induced edges among kept nodes (seeds + kept neighbors)
                let mut kept: Vec<i64> = seed_nodes.iter().map(|n| n.id).collect();
                kept.extend(state_neighbors.iter().take(limit_n * 3).map(|n| n.node.id));
                kept.sort_unstable();
                kept.dedup();
                if kept.len() > 1 {
                    let ids = serde_json::to_string(&kept)?;
                    let mut q = c.prepare(
                        "SELECT src, dst, kind, confidence, weight FROM edge
                         WHERE src IN (SELECT value FROM json_each(?1)) AND dst IN (SELECT value FROM json_each(?1))",
                    )?;
                    for e in q.query_map([&ids], edge_row)? {
                        let e = e?;
                        induced.insert((e.src, e.dst, e.relation.clone()), e);
                    }
                }
                for n in state_neighbors.iter().take(limit_n * 3) {
                    let mut item = Map::new();
                    item.insert("repo".into(), json!(state.repo));
                    item.insert("id".into(), json!(n.node.key));
                    item.insert("label".into(), json!(cut_text(&n.node.label, 160)));
                    item.insert("kind".into(), json!(n.node.kind));
                    if !n.node.file.is_empty() {
                        item.insert("file".into(), json!(n.node.file));
                        item.insert("line".into(), json!(n.node.line));
                    }
                    item.insert("community".into(), json!(n.node.community));
                    item.insert("hop".into(), json!(n.hop));
                    item.insert("via".into(), json!(n.via));
                    item.insert("relation".into(), json!(n.relation));
                    item.insert("confidence".into(), json!(n.confidence));
                    if let Some((r, at)) = build_ref(state, &n.node.file, n.node.line) {
                        item.insert("ref".into(), json!(r));
                        item.insert("at".into(), json!(at));
                    }
                    neighbor_items.push(Value::Object(item));
                    if !n.node.file.is_empty() {
                        touch(&mut touched_files, &n.node.file);
                    }
                    touch(&mut touched_symbols, &n.node.label);
                    hit_community(
                        &mut community_hits,
                        &state.rsk,
                        &state.repo,
                        n.node.community,
                    );
                }
                load_nodes(
                    c,
                    &state.rsk,
                    &induced
                        .values()
                        .flat_map(|e| [e.src, e.dst])
                        .collect::<Vec<_>>(),
                    &mut cache,
                )?;
                for e in induced.values().take(limit_n * 4) {
                    let key = |id: i64| cache.get(&id).map_or(String::new(), |n| n.key.clone());
                    edge_items.push(json!({ "repo": state.repo, "src": key(e.src), "dst": key(e.dst), "relation": e.relation, "confidence": e.confidence }));
                }
            }
        } else if fts_expr.is_some() {
            // Fallback for repos indexed without `discovery_graph`: the symbols of the code graph.
            let rows = symbols.remove(&state.rsk).unwrap_or_default();
            for r in &rows {
                let mut item = Map::new();
                item.insert("repo".into(), json!(state.repo));
                item.insert("id".into(), json!(r.key));
                item.insert("label".into(), json!(cut_text(&r.label, 160)));
                item.insert("kind".into(), json!(r.kind));
                item.insert("file".into(), json!(r.file));
                item.insert("line".into(), json!(r.line));
                item.insert("community".into(), Value::Null);
                item.insert("score".into(), json!(1));
                if let Some((rf, at)) = build_ref(state, &r.file, r.line) {
                    item.insert("ref".into(), json!(rf));
                    item.insert("at".into(), json!(at));
                }
                seeds.push((item, 1.0, 0));
                seen_seed_keys.insert(format!("{}:{}", state.repo, r.label));
                if !r.file.is_empty() {
                    touch(&mut touched_files, &r.file);
                }
                touch(&mut touched_symbols, &r.label);
            }
            if depth > 0 && !rows.is_empty() {
                let ids = serde_json::to_string(&rows.iter().map(|r| r.id).collect::<Vec<_>>())?;
                let mut q = c.prepare(
                    "SELECT DISTINCT e.dst, e.kind, e.confidence, t.key, coalesce(t.name, ''), coalesce(t.file, ''), coalesce(t.line, 1), s.key
                     FROM edge e JOIN node t ON t.id = e.dst JOIN node s ON s.id = e.src
                     WHERE e.src IN (SELECT value FROM json_each(?1)) LIMIT ?2",
                )?;
                let by_id: HashMap<i64, &DNode> = rows.iter().map(|r| (r.id, r)).collect();
                let mut seen_n: HashSet<i64> = by_id.keys().copied().collect();
                let found = q.query_map(params![ids, limit * 2], |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, i64>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, String>(3)?,
                    ))
                })?;
                for row in found {
                    let (dst, relation, confidence, label, file, line, src_key, dst_key) = row?;
                    let conf = if confidence == "high" {
                        "EXTRACTED"
                    } else {
                        "INFERRED"
                    };
                    edge_items.push(json!({ "repo": state.repo, "src": src_key, "dst": dst_key, "relation": relation, "confidence": conf }));
                    if !seen_n.contains(&dst) && !file.is_empty() {
                        seen_n.insert(dst);
                        let mut item = Map::new();
                        item.insert("repo".into(), json!(state.repo));
                        item.insert("id".into(), json!(dst_key));
                        item.insert("label".into(), json!(cut_text(&label, 160)));
                        item.insert("kind".into(), json!("code"));
                        item.insert("file".into(), json!(file));
                        item.insert("line".into(), json!(line));
                        item.insert("community".into(), Value::Null);
                        item.insert("hop".into(), json!(1));
                        item.insert("via".into(), json!(src_key));
                        item.insert("relation".into(), json!(relation));
                        item.insert("confidence".into(), json!(conf));
                        if let Some((rf, at)) = build_ref(state, &file, line) {
                            item.insert("ref".into(), json!(rf));
                            item.insert("at".into(), json!(at));
                        }
                        neighbor_items.push(Value::Object(item));
                        touch(&mut touched_files, &file);
                    }
                }
            }
        }
    }

    seeds.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(b.2.cmp(&a.2))
    });
    let top_seeds: Vec<Value> = seeds
        .into_iter()
        .take(limit_n)
        .map(|s| Value::Object(s.0))
        .collect();

    // Unified enrichment across docs, knowledge, work notes, features, and commits (plus files/symbols only when seeds are empty)
    let search_query = if terms.is_empty() {
        query.clone()
    } else {
        terms.join(" ")
    };
    let mut kinds = vec![
        SearchKind::Knowledge,
        SearchKind::Doc,
        SearchKind::Note,
        SearchKind::Feature,
        SearchKind::Commit,
    ];
    if top_seeds.is_empty() {
        kinds.extend([SearchKind::File, SearchKind::Symbol]);
    }
    let raw = search(
        c,
        &search_query,
        &SearchOptions {
            project: Some(&slug),
            kinds,
            limit: Some(limit_n.min(10)),
            branch: args.branch.as_deref(),
        },
    )?;
    let unified: Vec<Value> = match raw {
        Answer::Found(hits) => hits
            .into_iter()
            .filter(|h| args.repo.is_none() || h.source.repo == args.repo)
            .filter(|h| {
                !(h.kind == SearchKind::Symbol
                    && seen_seed_keys.contains(&format!(
                        "{}:{}",
                        h.source.repo.as_deref().unwrap_or(""),
                        h.title
                    )))
            })
            .take(8)
            .map(|mut h| {
                h.snippet = cut_text(&h.snippet, 180);
                with_ref(&h)
            })
            .collect(),
        Answer::Empty(_) => Vec::new(),
    };

    let note_refs = note_refs_of(
        c,
        project.id,
        args.repo.as_deref(),
        &touched_files,
        &touched_symbols,
    )?;

    if top_seeds.is_empty()
        && neighbor_items.is_empty()
        && unified.is_empty()
        && note_refs.is_empty()
    {
        return Ok(note_source(
            serde_json::to_value(super::common::empty("no_match"))?,
            None,
        ));
    }

    // Matched community summaries
    let mut communities: Vec<Value> = Vec::new();
    community_hits.sort_by(|a, b| b.1 .1.cmp(&a.1 .1));
    for ((_, id), (repo, matched)) in community_hits.iter().take(6) {
        let row: Option<(String, i64, Option<String>)> = c
            .query_row(
                "SELECT coalesce(label, ''), coalesce(size, 0), attrs FROM community WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .ok();
        if let Some((label, size, attrs)) = row {
            let cohesion = attrs
                .and_then(|a| serde_json::from_str::<Value>(&a).ok())
                .and_then(|v| v.get("cohesion").cloned())
                .unwrap_or(Value::Null);
            communities.push(json!({ "repo": repo, "id": id, "label": cut_text(&label, 80), "cohesion": cohesion, "node_count": size, "matched": matched }));
        }
    }

    let mut repos: Vec<Value> = Vec::new();
    for s in &states {
        repos.push(json!({ "repo": s.repo, "branch": s.branch, "commit": s.commit, "staleness": staleness_for(c, &slug, Some(&s.repo), Some(&s.branch), args.head.as_deref())? }));
    }

    let mut cursor_args = Map::new();
    cursor_args.insert("query".into(), json!(query));
    cursor_args.insert("project".into(), json!(slug));
    for (k, v) in [
        ("repo", &args.repo),
        ("branch", &args.branch),
        ("head", &args.head),
    ] {
        if let Some(v) = v {
            cursor_args.insert(k.into(), json!(v));
        }
    }
    cursor_args.insert("depth".into(), json!(depth));
    cursor_args.insert("limit".into(), json!(limit));
    if let Some(v) = args.include_external {
        cursor_args.insert("include_external".into(), json!(v));
    }
    if let Some(v) = args.demote_tests {
        cursor_args.insert("demote_tests".into(), json!(v));
    }

    let lists = vec![
        ("seeds".to_string(), top_seeds),
        ("hits".to_string(), unified),
        ("note_refs".to_string(), note_refs),
        ("neighbors".to_string(), neighbor_items),
        ("edges".to_string(), edge_items),
    ];
    let base =
        json!({ "query": query, "depth": depth, "repos": repos, "communities": communities });
    Ok(page_object_sourced(
        &base,
        &lists,
        &Call {
            tool: "fast_search".into(),
            args: cursor_args,
            key: None,
        },
        start,
        FAST_SEARCH_BYTES,
    ))
}

fn edge_row(r: &rusqlite::Row) -> rusqlite::Result<EdgeRow> {
    Ok(EdgeRow {
        src: r.get(0)?,
        dst: r.get(1)?,
        relation: r.get(2)?,
        confidence: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
        weight: r.get::<_, Option<f64>>(4)?.unwrap_or(1.0),
    })
}

fn edges_touching(c: &Connection, ids: &str) -> Result<Vec<EdgeRow>> {
    let mut q = c.prepare(
        "SELECT src, dst, kind, confidence, weight FROM edge
         WHERE src IN (SELECT value FROM json_each(?1)) OR dst IN (SELECT value FROM json_each(?1))",
    )?;
    let rows = q
        .query_map([ids], edge_row)?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// The `hub_threshold` of a repo state's discovery graph; `None` when the state was indexed without one.
fn discovery_meta(c: &Connection, rsk: &str) -> Option<f64> {
    c.query_row(
        "SELECT body FROM summary WHERE rsk = ?1 AND scope_kind = 'discovery' AND scope_key = 'meta'",
        [rsk],
        |r| r.get::<_, String>(0),
    )
    .ok()
    .and_then(|b| serde_json::from_str::<Value>(&b).ok())
    .map(|v| v.get("hub_threshold").and_then(Value::as_f64).unwrap_or(f64::MAX))
}

/// A full-text table joined to `node n` (`from`), with the column read as the node's search text.
struct MatchSource {
    fts: &'static str,
    from: &'static str,
    text: &'static str,
}

const FTS_SOURCE: MatchSource = MatchSource {
    fts: "node_fts",
    from: "node_fts JOIN node n ON n.id = node_fts.rowid",
    text: "node_fts.text",
};

const TRIGRAM_SOURCE: MatchSource = MatchSource {
    fts: "node_trigram",
    from: "node_trigram JOIN node n ON n.id = node_trigram.rowid LEFT JOIN node_fts f ON f.rowid = n.id",
    text: "f.text",
};

/// One MATCH statement over every rsk in `rsks`, keeping the first `per_rsk` rows of each rsk by node id: the rows the
/// old per-rsk `... MATCH ?2 LIMIT N` returned (FTS5 without ORDER BY yields rowid order, and rowid is the node id).
fn ranked_matches(
    c: &Connection,
    source: &MatchSource,
    filter: &str,
    rsks: &[String],
    expr: &str,
    per_rsk: i64,
) -> Result<Vec<(String, DNode)>> {
    let mut q = c.prepare(&format!(
        "SELECT * FROM (
           SELECT {NODE_COLS}, {text}, n.rsk AS rsk, ROW_NUMBER() OVER (PARTITION BY n.rsk ORDER BY n.id) AS rn
           FROM {from}
           WHERE n.rsk IN (SELECT value FROM json_each(?1)) AND {filter} AND {fts} MATCH ?2
         ) WHERE rn <= ?3 ORDER BY rsk, rn",
        text = source.text,
        fts = source.fts,
        from = source.from,
    ))?;
    let rows = q
        .query_map(params![serde_json::to_string(rsks)?, expr, per_rsk], |r| {
            Ok((r.get::<_, String>(9)?, dnode(r, 8)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

/// Seed candidates of the discovery graphs of `rsks`, by rsk: FTS (80 per rsk), then trigram (60 per rsk) for the rsks with
/// fewer than `limit_n * 3` FTS hits, then a LIKE scan (60 per rsk, by node id) for the rsks neither of them found anything in.
#[doc(hidden)]
pub fn discovery_candidates(
    c: &Connection,
    rsks: &[String],
    fts: Option<&str>,
    trigram: Option<&str>,
    terms: &[String],
    limit_n: usize,
) -> Result<HashMap<String, Vec<DNode>>> {
    let mut out: HashMap<String, Vec<DNode>> = HashMap::new();
    if rsks.is_empty() {
        return Ok(out);
    }
    let add = |out: &mut HashMap<String, Vec<DNode>>, (rsk, n): (String, DNode)| {
        let list = out.entry(rsk).or_default();
        if !list.iter().any(|x| x.id == n.id) {
            list.push(n);
        }
    };
    let discovery = format!("substr(n.key, 1, 10) = '{DISCOVERY}'");
    if let Some(expr) = fts {
        for row in ranked_matches(c, &FTS_SOURCE, &discovery, rsks, expr, 80)? {
            add(&mut out, row);
        }
    }
    if let Some(expr) = trigram {
        let short: Vec<String> = rsks
            .iter()
            .filter(|r| out.get(*r).map_or(0, Vec::len) < limit_n * 3)
            .cloned()
            .collect();
        if !short.is_empty() {
            for row in ranked_matches(c, &TRIGRAM_SOURCE, &discovery, &short, expr, 60)? {
                add(&mut out, row);
            }
        }
    }
    let empty: Vec<&String> = rsks
        .iter()
        .filter(|r| out.get(*r).is_none_or(Vec::is_empty))
        .collect();
    if !empty.is_empty() && !terms.is_empty() {
        let like = terms
            .iter()
            .map(|_| "f.text LIKE ?")
            .collect::<Vec<_>>()
            .join(" OR ");
        let mut q = c.prepare(&format!(
            "SELECT * FROM (
               SELECT {NODE_COLS}, f.text, n.rsk AS rsk, ROW_NUMBER() OVER (PARTITION BY n.rsk ORDER BY n.id) AS rn
               FROM node n JOIN node_fts f ON f.rowid = n.id
               WHERE n.rsk IN (SELECT value FROM json_each(?)) AND {discovery} AND ({like})
             ) WHERE rn <= 60 ORDER BY rsk, rn"
        ))?;
        let mut bind: Vec<String> = vec![serde_json::to_string(&empty)?];
        bind.extend(terms.iter().map(|t| format!("%{t}%")));
        for r in q.query_map(rusqlite::params_from_iter(bind.iter()), |r| {
            Ok((r.get::<_, String>(9)?, dnode(r, 8)?))
        })? {
            add(&mut out, r?);
        }
    }
    Ok(out)
}

/// Code-graph symbols matching `fts` for the repos indexed without a discovery graph, at most `limit` per rsk.
#[doc(hidden)]
pub fn symbol_candidates(
    c: &Connection,
    rsks: &[String],
    fts: &str,
    limit: i64,
) -> Result<HashMap<String, Vec<DNode>>> {
    let mut out: HashMap<String, Vec<DNode>> = HashMap::new();
    if rsks.is_empty() {
        return Ok(out);
    }
    for (rsk, n) in ranked_matches(
        c,
        &FTS_SOURCE,
        &format!("n.kind = 'symbol' AND substr(n.key, 1, 10) <> '{DISCOVERY}'"),
        rsks,
        fts,
        limit,
    )? {
        out.entry(rsk).or_default().push(n);
    }
    Ok(out)
}

/// Loads the discovery nodes of `rsk` named by `ids` that are not in the cache yet.
fn load_nodes(
    c: &Connection,
    rsk: &str,
    ids: &[i64],
    cache: &mut HashMap<i64, DNode>,
) -> Result<()> {
    let missing: Vec<i64> = ids
        .iter()
        .copied()
        .filter(|i| !cache.contains_key(i))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let mut q = c.prepare(&format!(
        "SELECT {NODE_COLS}, f.text FROM node n LEFT JOIN node_fts f ON f.rowid = n.id
         WHERE n.rsk = ?1 AND substr(n.key, 1, 10) = '{DISCOVERY}' AND n.id IN (SELECT value FROM json_each(?2))"
    ))?;
    for r in q.query_map(params![rsk, serde_json::to_string(&missing)?], |r| {
        dnode(r, 8)
    })? {
        let n = r?;
        cache.insert(n.id, n);
    }
    Ok(())
}

/// Related work notes linked via `note_refs` on touched files / symbols.
fn note_refs_of(
    c: &Connection,
    project_id: i64,
    repo: Option<&str>,
    files: &[String],
    symbols: &[String],
) -> Result<Vec<Value>> {
    let files: Vec<&String> = files.iter().take(20).collect();
    let symbols: Vec<&String> = symbols.iter().take(20).collect();
    if files.is_empty() && symbols.is_empty() {
        return Ok(Vec::new());
    }
    let mut clauses: Vec<&str> = Vec::new();
    if !files.is_empty() {
        clauses.push("(r.kind = 'file' AND r.value IN (SELECT value FROM json_each(?2)))");
    }
    if !symbols.is_empty() {
        clauses.push("(r.kind = 'symbol' AND r.value IN (SELECT value FROM json_each(?3)))");
    }
    let mut q = c.prepare(&format!(
        "SELECT DISTINCT s.id, r.value, s.repo, s.branch, s.\"commit\", coalesce(w.session_id, 'note'), coalesce(w.sections_json, '{{}}'), s.created_at
         FROM note_refs r JOIN submissions s ON s.id = r.submission_id LEFT JOIN work_notes w ON w.submission_id = s.id
         WHERE s.project_id = ?1 AND (?4 IS NULL OR s.repo = ?4) AND ({})
         ORDER BY s.created_at DESC, s.id DESC LIMIT 6",
        clauses.join(" OR ")
    ))?;
    let rows = q.query_map(
        params![
            project_id,
            serde_json::to_string(&files)?,
            serde_json::to_string(&symbols)?,
            repo
        ],
        |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
            ))
        },
    )?;
    let mut seen: HashSet<i64> = HashSet::new();
    let mut out = Vec::new();
    for row in rows {
        let (id, matched, repo, branch, commit, session_id, sections_json) = row?;
        if !seen.insert(id) {
            continue;
        }
        let summary = serde_json::from_str::<Value>(&sections_json)
            .map(|s| {
                ["doing", "done", "decisions", "next"]
                    .iter()
                    .filter_map(|k| s.get(*k).and_then(Value::as_str).filter(|v| !v.is_empty()))
                    .collect::<Vec<_>>()
                    .join(" · ")
            })
            .unwrap_or_default();
        let src = Source {
            submission_id: id,
            repo: Some(repo.clone()),
            branch: Some(branch),
            commit: Some(commit),
            file: "note.md".into(),
            line: Some(1),
            end_line: None,
            kind: SourceKind::Note,
        };
        out.push(json!({
            "repo": repo, "matched": matched, "session_id": session_id,
            "summary": cut_text(if summary.is_empty() { &session_id } else { &summary }, 180),
            "ref": encode_ref(&src), "at": at_of(&src),
        }));
    }
    Ok(out)
}
