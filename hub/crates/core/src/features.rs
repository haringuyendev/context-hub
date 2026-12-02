//! Features found from the code graph, for every language the indexer parses. Files that call, extend or implement one
//! another are clustered (deterministic Louvain over a file graph), and each cluster is named after the folder most of its
//! files live in. No name pattern is involved. The idea follows GitNexus's functional areas (clusters of the call graph,
//! labelled by their most common folder); the code is this hub's own.
//!
//! The file graph has two kinds of links: the code links between two files (calls, `extends`, `implements`, entity uses),
//! and a weaker link between files of one folder, because a folder is the grouping a person chose. Calls then merge folders
//! that work together and split a folder whose parts do not. A hub file (linked to very many files: shared helpers, types)
//! keeps only its folder links, so it does not glue every area into one cluster.
//!
//! A feature code is the slug of the cluster's folder (`queries`); when two clusters share it, the area above is put in
//! front (`plugin-events`), then the name of the cluster's most linked file (`plugin-bridge`), then a number. The same input
//! always gives the same features, whatever its order.
use crate::discovery::{cluster_louvain_at, WeightedEdge};
use crate::format::Feature;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// A cluster of fewer code files is no feature; its files join the feature of their folder, if any.
pub const MIN_FILES: usize = 2;
/// Modularity resolution of the file clustering: above 1.0 gives more, smaller features.
pub const RESOLUTION: f64 = 2.0;
/// Total weight of the links a file gets to the other files of its folder.
const FOLDER_WEIGHT: f64 = 1.0;
/// A folder of more files than this links each file to its two next neighbours in name order instead of to every file.
const FOLDER_CLIQUE: usize = 24;

/// A file linked to more other files than this is a hub: at least 20, else the 95th percentile of the repo.
fn hub_threshold(degrees: &[usize]) -> usize {
    let mut d = degrees.to_vec();
    d.sort_unstable();
    let p95 = d
        .get((d.len().saturating_sub(1) * 95) / 100)
        .copied()
        .unwrap_or(0);
    p95.max(20)
}

/// Folder names that say nothing about what the code does; the label looks past them to the folder above.
const GENERIC_DIRS: &[&str] = &[
    "src", "lib", "libs", "utils", "util", "common", "shared", "helpers", "helper", "internal", "pkg", "app", "main",
    "java", "kotlin", "scala", "com", "org", "net", "io", "crates", "packages", "source", "sources", "test", "tests",
    "__tests__", "spec", "specs", "testing",
];

fn generic(dir: &str) -> bool {
    let d = dir.to_ascii_lowercase();
    GENERIC_DIRS.contains(&d.as_str()) || d.starts_with('.') || d.is_empty()
}

/// Lowercase ASCII letters and digits joined by single `-`.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(ch.to_ascii_lowercase());
        } else {
            dash = true;
        }
    }
    out
}

/// True for a test file in any language: a test folder on the path, or a test-shaped file name.
pub fn is_test_path(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let (name, dirs) = parts.split_last().map_or(("", &[][..]), |(f, d)| (*f, d));
    if dirs.iter().any(|d| {
        matches!(
            d.to_ascii_lowercase().as_str(),
            "test" | "tests" | "__tests__" | "spec" | "specs" | "testing"
        )
    }) {
        return true;
    }
    let stem = name.split('.').next().unwrap_or(name);
    let lower = name.to_ascii_lowercase();
    stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem.ends_with("_spec")
        || stem.ends_with("Test")
        || stem.ends_with("Tests")
        || stem.ends_with("Spec")
        || lower.contains(".test.")
        || lower.contains(".spec.")
}

fn dirs_of(path: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    parts
}

fn dir_of(path: &str) -> String {
    dirs_of(path).join("/")
}

fn stem(path: &str) -> &str {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.split('.').next().unwrap_or(name)
}

/// The deepest non-generic folder of `path` and the nearest non-generic folder above it (its area).
fn label_and_area(path: &str) -> Option<(String, Option<String>)> {
    let dirs = dirs_of(path);
    let mut named = dirs.iter().rev().filter(|d| !generic(d));
    let label = named.next()?.to_string();
    Some((label, named.next().map(|d| d.to_string())))
}

fn most_common<'a, I: Iterator<Item = &'a str>>(it: I) -> Option<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for s in it {
        *counts.entry(s).or_default() += 1;
    }
    // highest count first; ties by name, so the choice does not depend on file order
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(s, _)| s.to_string())
}

fn common_prefix(names: &[&str]) -> String {
    let (Some(first), Some(last)) = (names.iter().min(), names.iter().max()) else {
        return String::new();
    };
    first
        .chars()
        .zip(last.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a)
        .collect::<String>()
        .trim_end_matches(|c: char| !c.is_ascii_alphanumeric())
        .to_string()
}

/// One cluster before it gets its code.
struct Cluster {
    /// Sorted.
    files: Vec<String>,
    label: String,
    area: Option<String>,
    /// The file with the most link weight inside the cluster.
    anchor: String,
}

fn cluster_of(files: Vec<String>, inner: &BTreeMap<(&str, &str), f64>) -> Cluster {
    let mut weight: BTreeMap<&str, f64> = files.iter().map(|f| (f.as_str(), 0.0)).collect();
    for ((a, b), w) in inner {
        if weight.contains_key(a) && weight.contains_key(b) {
            *weight.get_mut(a).unwrap() += w;
            *weight.get_mut(b).unwrap() += w;
        }
    }
    let anchor = weight
        .iter()
        .max_by(|a, b| a.1.total_cmp(b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(f, _)| f.to_string())
        .unwrap_or_default();
    let labelled: Vec<(String, Option<String>)> =
        files.iter().filter_map(|f| label_and_area(f)).collect();
    if let Some(label) = most_common(labelled.iter().map(|(l, _)| l.as_str())) {
        let area = most_common(
            labelled
                .iter()
                .filter(|(l, _)| *l == label)
                .filter_map(|(_, a)| a.as_deref()),
        );
        return Cluster {
            files,
            label,
            area,
            anchor,
        };
    }
    // no telling folder (a flat repo): the common start of the file names, else the most linked file's name
    let stems: Vec<&str> = files.iter().map(|f| stem(f)).collect();
    let prefix = common_prefix(&stems);
    let label = if prefix.chars().count() >= 3 {
        prefix
    } else {
        stem(&anchor).to_string()
    };
    Cluster {
        files,
        label,
        area: None,
        anchor,
    }
}

/// Codes unique within the index: the label, then (only where two clusters share a code) the anchor file's name behind,
/// then the area in front, then a number in order of each cluster's first file.
fn assign_codes(clusters: &[Cluster]) -> Vec<String> {
    let base = |c: &Cluster, level: usize| -> String {
        let mut parts: Vec<&str> = Vec::new();
        if level >= 2 {
            if let Some(a) = c.area.as_deref().filter(|a| *a != c.label) {
                parts.push(a);
            }
        }
        parts.push(&c.label);
        let anchor = stem(&c.anchor);
        if level >= 1 && !anchor.is_empty() && slug(anchor) != slug(&c.label) {
            parts.push(anchor);
        }
        match slug(&parts.join("-")) {
            s if s.is_empty() => "feature".to_string(),
            s => s,
        }
    };
    let mut level = vec![0usize; clusters.len()];
    for _ in 0..2 {
        let codes: Vec<String> = clusters.iter().zip(&level).map(|(c, l)| base(c, *l)).collect();
        let mut count: HashMap<&str, usize> = HashMap::new();
        for c in &codes {
            *count.entry(c).or_default() += 1;
        }
        let clash: Vec<bool> = codes.iter().map(|c| count[c.as_str()] > 1).collect();
        for (l, clash) in level.iter_mut().zip(clash) {
            if clash {
                *l += 1;
            }
        }
    }
    let mut codes: Vec<String> = clusters.iter().zip(&level).map(|(c, l)| base(c, *l)).collect();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for code in codes.iter_mut() {
        let n = seen.entry(code.clone()).or_default();
        *n += 1;
        if *n > 1 {
            *code = format!("{code}-{n}");
        }
    }
    codes
}

/// The features of one index and the feature of each file that belongs to one.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Clustered {
    /// Sorted by code.
    pub features: Vec<Feature>,
    pub of_file: BTreeMap<String, String>,
}

impl Clustered {
    pub fn feature_of(&self, file: &str) -> Option<&str> {
        self.of_file.get(file).map(String::as_str)
    }
    pub fn module_of(&self, code: &str) -> Option<&str> {
        self.features
            .binary_search_by(|f| f.code.as_str().cmp(code))
            .ok()
            .map(|i| self.features[i].module.as_str())
    }
}

/// The links between the files of each folder, `FOLDER_WEIGHT` in all per file.
fn folder_links<'a>(sources: &[&'a str]) -> Vec<(&'a str, &'a str, f64)> {
    let mut by_dir: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for f in sources {
        by_dir.entry(dir_of(f)).or_default().push(f);
    }
    let mut out = Vec::new();
    for files in by_dir.values() {
        let n = files.len();
        if n < 2 {
            continue;
        }
        if n <= FOLDER_CLIQUE {
            let w = FOLDER_WEIGHT / (n - 1) as f64;
            for i in 0..n {
                for j in i + 1..n {
                    out.push((files[i], files[j], w));
                }
            }
        } else {
            let w = FOLDER_WEIGHT / 4.0;
            for i in 0..n {
                for j in i + 1..(i + 3).min(n) {
                    out.push((files[i], files[j], w));
                }
            }
        }
    }
    out
}

/// Clusters `code_files` (files that hold symbols) by the weighted links between them (`(file, file, weight)`, either
/// direction, links inside one file ignored) and by their folders. Test files are kept out of the clustering and then
/// join the feature they link to most, else the feature that holds most code near them. The result does not depend on the
/// order of either input.
pub fn cluster_features(code_files: &[String], links: &[(String, String, f64)]) -> Clustered {
    let files: BTreeSet<&str> = code_files.iter().map(String::as_str).collect();
    let (tests, sources): (Vec<&str>, Vec<&str>) = files.iter().partition(|f| is_test_path(f));
    let source_set: HashSet<&str> = sources.iter().copied().collect();

    // undirected file pairs with summed weight
    let mut pairs: BTreeMap<(&str, &str), f64> = BTreeMap::new();
    for (a, b, w) in links {
        let (a, b) = (a.as_str(), b.as_str());
        if a == b || !files.contains(a) || !files.contains(b) || !(*w > 0.0) {
            continue;
        }
        let key = if a < b { (a, b) } else { (b, a) };
        *pairs.entry(key).or_default() += w;
    }

    let mut neighbours: BTreeMap<&str, usize> = BTreeMap::new();
    for (a, b) in pairs.keys() {
        if source_set.contains(a) && source_set.contains(b) {
            *neighbours.entry(a).or_default() += 1;
            *neighbours.entry(b).or_default() += 1;
        }
    }
    let threshold = hub_threshold(&neighbours.values().copied().collect::<Vec<_>>());
    let hub = |f: &str| neighbours.get(f).copied().unwrap_or(0) > threshold;

    // code links count more than folder links; many calls between two files count more than one, but not linearly
    let mut graph: BTreeMap<(&str, &str), f64> = BTreeMap::new();
    for ((a, b), w) in &pairs {
        if source_set.contains(a) && source_set.contains(b) && !hub(a) && !hub(b) {
            *graph.entry((a, b)).or_default() += 1.0 + w.ln_1p();
        }
    }
    for (a, b, w) in folder_links(&sources) {
        *graph.entry((a, b)).or_default() += w;
    }
    let edges: Vec<WeightedEdge> = graph
        .iter()
        .map(|((a, b), w)| WeightedEdge {
            src: a.to_string(),
            dst: b.to_string(),
            weight: Some(*w),
        })
        .collect();
    let nodes: Vec<String> = sources.iter().map(|s| s.to_string()).collect();
    let communities = cluster_louvain_at(&nodes, &edges, RESOLUTION);

    let mut members: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for (file, k) in communities {
        members.entry(k).or_default().push(file);
    }
    let mut groups: Vec<Vec<String>> = members
        .into_values()
        .filter(|m| m.len() >= MIN_FILES)
        .collect();
    for g in groups.iter_mut() {
        g.sort();
    }
    // stable order: by first file
    groups.sort();
    let clusters: Vec<Cluster> = groups
        .into_iter()
        .map(|g| cluster_of(g, &graph))
        .collect();
    let codes = assign_codes(&clusters);

    let mut of_file: BTreeMap<String, String> = BTreeMap::new();
    for (c, code) in clusters.iter().zip(&codes) {
        for f in &c.files {
            of_file.insert(f.clone(), code.clone());
        }
    }

    // source files left alone (a folder of one file linked to no cluster): the feature of most code near them
    let alone: Vec<&str> = sources.iter().copied().filter(|f| !of_file.contains_key(*f)).collect();
    for f in alone {
        if let Some(code) = nearest_feature(f, &of_file) {
            of_file.insert(f.to_string(), code);
        }
    }

    // test files: the feature they link to with the most weight, else the feature of most code in the nearest folder above
    for t in &tests {
        let mut weight: BTreeMap<&str, f64> = BTreeMap::new();
        for ((a, b), w) in &pairs {
            let other = if a == t {
                b
            } else if b == t {
                a
            } else {
                continue;
            };
            if let Some(code) = of_file.get(*other) {
                *weight.entry(code.as_str()).or_default() += w;
            }
        }
        let linked = weight
            .into_iter()
            .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(a.0)))
            .map(|(code, _)| code.to_string());
        if let Some(code) = linked.or_else(|| nearest_feature(t, &of_file)) {
            of_file.insert(t.to_string(), code);
        }
    }

    let mut files_of: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for (f, code) in &of_file {
        files_of.entry(code.as_str()).or_default().push(f.clone());
    }
    let mut features: Vec<Feature> = clusters
        .iter()
        .zip(&codes)
        .map(|(c, code)| Feature {
            code: code.clone(),
            module: slug(c.area.as_deref().unwrap_or(&c.label)),
            name: Some(c.label.clone()),
            files: files_of.get(code.as_str()).cloned().unwrap_or_default(),
        })
        .collect();
    features.sort_by(|a, b| a.code.cmp(&b.code));
    Clustered { features, of_file }
}

/// The feature most source files under the nearest folder above `file` belong to (tests sit beside or above their code).
fn nearest_feature(file: &str, of_file: &BTreeMap<String, String>) -> Option<String> {
    let dirs = dirs_of(file);
    for depth in (1..=dirs.len()).rev() {
        let prefix = format!("{}/", dirs[..depth].join("/"));
        let codes = of_file
            .iter()
            .filter(|(f, _)| f.starts_with(&prefix) && !is_test_path(f))
            .map(|(_, c)| c.as_str());
        if let Some(code) = most_common(codes) {
            return Some(code);
        }
    }
    None
}

/// True when a code can be told apart from an ordinary word in free text: it holds a digit, `-` or `_` (`store-queries`,
/// `M02F00720`). A one-word code (`queries`) counts only when the text writes it as `` `queries` `` or `feature:queries`.
fn distinctive(code: &str) -> bool {
    code.chars().any(|c| c.is_ascii_digit() || c == '-' || c == '_')
}

/// The codes of `vocab` that `text` names, in order of first appearance, spelled as in `vocab`. Case is ignored; a code
/// must be a whole word (letters, digits, `-`, `_`). This replaces matching feature codes by a pattern: the hub knows its
/// codes, so the text is checked against them.
pub fn codes_in(text: &str, vocab: &[String]) -> Vec<String> {
    if vocab.is_empty() {
        return Vec::new();
    }
    let known: HashMap<String, &str> = vocab
        .iter()
        .filter(|c| !c.is_empty())
        .map(|c| (c.to_lowercase(), c.as_str()))
        .collect();
    let mut out: Vec<String> = Vec::new();
    let bytes: Vec<char> = text.chars().collect();
    let word = |c: char| c.is_alphanumeric() || c == '-' || c == '_';
    let mut i = 0;
    while i < bytes.len() {
        if !word(bytes[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && word(bytes[i]) {
            i += 1;
        }
        let token: String = bytes[start..i].iter().collect::<String>();
        let token = token.trim_matches(|c| c == '-' || c == '_');
        let Some(code) = known.get(&token.to_lowercase()) else {
            continue;
        };
        let marked = (start > 0 && bytes[start - 1] == '`')
            || (start >= 8
                && bytes[start - 8..start]
                    .iter()
                    .collect::<String>()
                    .eq_ignore_ascii_case("feature:"));
        if (distinctive(code) || marked) && !out.iter().any(|c| c == code) {
            out.push(code.to_string());
        }
    }
    out
}
