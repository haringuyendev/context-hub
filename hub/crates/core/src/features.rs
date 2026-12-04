//! Features found from the code graph, for every language the indexer parses. Files that call, extend or implement one
//! another are clustered (deterministic Louvain over a file graph), and each cluster is named after the folder most of its
//! files live in. No name pattern is involved. The idea follows GitNexus's functional areas (clusters of the call graph,
//! labelled by their most common folder); the code is this hub's own.
//!
//! The file graph has three kinds of links: the code links between two files (calls, `extends`, `implements`, entity
//! uses); a weaker link between files of one folder, because a folder is the grouping a person chose; and a link between
//! files whose names start with the same code (`M02F00720Controller`, `M02F00720Service`), because a team that names
//! files by a code groups work by it. A hub file (linked to very many files: shared helpers, types) keeps only its folder
//! links, so it does not glue every area into one cluster. A community tied to another more than to itself is merged into it.
//!
//! A feature code is the code most of the cluster's files share when there is one (`M02F00720`), else the slug of the
//! cluster's folder (`queries`); when two clusters share a code, what sets each apart is added (the folder in front of a
//! shared code; the shared file name or the most linked file behind a folder), then the area above, then a number. The
//! same input always gives the same features, whatever its order.
use crate::discovery::{cluster_louvain_at, WeightedEdge};
use crate::format::Feature;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// A cluster of fewer code files is no feature; its files join the feature of their folder, if any.
pub const MIN_FILES: usize = 2;
/// Modularity resolution of the file clustering: above 1.0 gives more, smaller features. One value for every repo size,
/// so adding a file never moves a repo across a threshold that reshuffles its features.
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
    "src",
    "lib",
    "libs",
    "utils",
    "util",
    "common",
    "shared",
    "helpers",
    "helper",
    "pkg",
    "app",
    "main",
    "java",
    "kotlin",
    "scala",
    "com",
    "org",
    "net",
    "io",
    "crates",
    "packages",
    "source",
    "sources",
    "test",
    "tests",
    "__tests__",
    "spec",
    "specs",
    "testing",
];

fn generic(dir: &str) -> bool {
    let d = dir.to_ascii_lowercase();
    GENERIC_DIRS.contains(&d.as_str()) || d.starts_with('.') || d.is_empty()
}

/// Lowercase letters and digits joined by single `-`; Vietnamese diacritics are folded (`đơn-thuốc` → `don-thuoc`),
/// other letters are kept (`注文`).
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in crate::text::fold_text(s).chars() {
        if ch.is_alphanumeric() {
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

/// The words of a file name without its extension, lowercase: split at `_`, `-`, `.` and where a capital follows
/// a small letter (`sandbox_policy`, `SandboxPolicy` -> `sandbox`, `policy`).
pub fn name_words(path: &str) -> Vec<String> {
    let stem = stem(path);
    let mut spaced = String::new();
    let mut prev_lower = false;
    for ch in stem.chars() {
        if ch.is_uppercase() && prev_lower {
            spaced.push('-');
        }
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
        spaced.push(ch);
    }
    slug(&spaced)
        .split('-')
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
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
    // `com`, `org`, `net`, `io` are package prefixes only under `java`, `kotlin` or `scala`; elsewhere (`net` in Go
    // or Rust) they name an area
    let jvm = dirs
        .iter()
        .position(|d| matches!(d.to_ascii_lowercase().as_str(), "java" | "kotlin" | "scala"));
    let mut named = dirs
        .iter()
        .enumerate()
        .rev()
        .filter(|(i, d)| {
            let prefix = matches!(
                d.to_ascii_lowercase().as_str(),
                "com" | "org" | "net" | "io"
            );
            if prefix {
                jvm.is_none_or(|j| *i < j)
            } else {
                !generic(d)
            }
        })
        .map(|(_, d)| d);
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
    let prefix = first
        .chars()
        .zip(last.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a)
        .collect::<String>()
        .trim_end_matches(|c: char| !c.is_ascii_alphanumeric())
        .to_string();
    // not inside a number: `mod1` of `mod10`..`mod13` is no name
    let cut_number = prefix.ends_with(|c: char| c.is_ascii_digit())
        && names.iter().any(|n| {
            n.as_bytes()
                .get(prefix.len())
                .is_some_and(u8::is_ascii_digit)
        });
    if cut_number {
        prefix
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .to_string()
    } else {
        prefix
    }
}

/// One cluster before it gets its code.
struct Cluster {
    /// Sorted.
    files: Vec<String>,
    label: String,
    area: Option<String>,
    /// The longest start of a file name that more than half the files share (`M02F00720` of `M02F00720Service`,
    /// `M02F00720Controller`), when it says more than the folder.
    shared_name: Option<String>,
    /// The file most tied to the others of the cluster (ties: first in path order). A new file at the edge, with one
    /// link, never displaces it, so a name taken from it holds.
    anchor: String,
}

/// The longest prefix of at least 4 characters that more than half of `stems` start with, trimmed to letters and digits.
fn majority_prefix(stems: &[&str]) -> Option<String> {
    let need = stems.len() / 2 + 1;
    if stems.len() < 2 {
        return None;
    }
    let mut best: Option<&str> = None;
    for s in stems {
        for (end, _) in s
            .char_indices()
            .skip(4)
            .chain(std::iter::once((s.len(), ' ')))
        {
            let p = &s[..end];
            if best.is_some_and(|b| b.len() >= p.len()) {
                continue;
            }
            if stems.iter().filter(|t| t.starts_with(p)).count() >= need {
                best = Some(p);
            }
        }
    }
    // end at a word boundary: `M02F00720Co` of `M02F00720Controller`, `M02F00720Commands` is `M02F00720`
    let mut end = best?.len();
    // nor inside a number: `mod1` of `mod10`..`mod19` is no name
    let mid_word = |end: usize| {
        let b = best.unwrap().as_bytes();
        let next_is = |test: fn(&u8) -> bool| {
            stems.iter().any(|t| {
                t.starts_with(&best.unwrap()[..end]) && t.as_bytes().get(end).is_some_and(test)
            })
        };
        end > 0
            && ((b[end - 1].is_ascii_alphabetic() && next_is(u8::is_ascii_lowercase))
                || (b[end - 1].is_ascii_digit() && next_is(u8::is_ascii_digit)))
    };
    while mid_word(end) {
        end -= 1;
    }
    Some(
        best?[..end]
            .trim_end_matches(|c: char| !c.is_ascii_alphanumeric())
            .to_string(),
    )
    .filter(|b| b.len() >= 4)
}

/// `links`: the code links of the repo by file pair, as written (no folder links, no hub cut), so the anchor is the
/// file the code itself ties most to the rest.
fn cluster_of(files: Vec<String>, links: &BTreeMap<(&str, &str), f64>) -> Cluster {
    let mut weight: BTreeMap<&str, f64> = files.iter().map(|f| (f.as_str(), 0.0)).collect();
    for ((a, b), w) in links {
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
    let stems: Vec<&str> = files.iter().map(|f| stem(f)).collect();
    // else the code most file names start with (a single `IAMF40030Controller` is `IAMF40030`)
    let shared_name = majority_prefix(&stems).or_else(|| {
        let code = most_common(stems.iter().filter_map(|s| name_code(s)))?;
        (stems
            .iter()
            .filter(|s| name_code(s) == Some(code.as_str()))
            .count()
            * 2
            > stems.len())
        .then_some(code)
    });
    let labelled: Vec<(String, Option<String>)> =
        files.iter().filter_map(|f| label_and_area(f)).collect();
    if let Some(label) = most_common(labelled.iter().map(|(l, _)| l.as_str())) {
        // a folder that holds under half the files names the cluster less well than a name most files share
        // (`orders.controller`, `orders.module`, `order-service` spread over `nest/`, `routes/`, `services/`)
        let held = labelled.iter().filter(|(l, _)| *l == label).count();
        if held * 2 < files.len() {
            if let Some(name) = shared_name.clone() {
                return Cluster {
                    files,
                    label: name,
                    area: None,
                    shared_name,
                    anchor,
                };
            }
        }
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
            shared_name,
            anchor,
        };
    }
    // no telling folder (a flat repo): the work code most file names start with (`TK12A_report` beside `ISO8601`), else
    // the common start of the file names, else the one folder all files sit in even when it says little (`utils`), else
    // the most linked file's name
    let work = most_common(
        stems
            .iter()
            .filter_map(|s| name_code(s))
            .filter(|c| work_code(c)),
    );
    let prefix = common_prefix(&stems);
    let one_dir = {
        let dirs: BTreeSet<String> = files.iter().map(|f| dir_of(f)).collect();
        (dirs.len() == 1)
            .then(|| dirs.into_iter().next().unwrap_or_default())
            .and_then(|d| d.rsplit('/').next().map(str::to_string))
            .filter(|d| !d.is_empty() && !d.starts_with('.'))
    };
    let label = if let Some(code) = work {
        code
    } else if prefix.chars().count() >= 3 {
        prefix
    } else if let Some(dir) = one_dir {
        dir
    } else {
        stem(&anchor).to_string()
    };
    Cluster {
        files,
        label,
        area: None,
        shared_name,
        anchor,
    }
}

/// File-name words that say nothing about what a file does.
const PLAIN_WORDS: &[&str] = &[
    "mod", "lib", "main", "index", "init", "test", "tests", "spec", "common", "util", "utils",
    "helper", "helpers", "base", "impl", "types", "type", "config", "src", "rs", "ts", "py", "go",
    "java", "cs", "the", "and", "of", "to",
];

/// The word most of a cluster's source file names carry, when at least two carry it and it is not the label
/// (`ingest.rs`, `ingest_discovery.rs` -> `ingest`); ties by word. It moves only when files that carry it move.
fn shared_word(c: &Cluster, label: &str) -> Option<String> {
    let mut count: BTreeMap<String, usize> = BTreeMap::new();
    for f in c.files.iter().filter(|f| !is_test_path(f)) {
        let words: BTreeSet<String> = name_words(f).into_iter().collect();
        for w in words {
            if w.chars().count() >= 3
                && w != label
                && !PLAIN_WORDS.contains(&w.as_str())
                && !w.chars().all(|ch| ch.is_ascii_digit())
            {
                *count.entry(w).or_default() += 1;
            }
        }
    }
    count
        .into_iter()
        .filter(|(_, n)| *n >= 2)
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|(w, _)| w)
}

/// The non-generic folder right below the cluster's label folder that the most of its files sit in, when that is at
/// least a third of them (`tools` of `plugin/src/tools/*.rs` in a cluster labelled `plugin`).
fn sub_folder(c: &Cluster) -> Option<String> {
    let label = slug(&c.label);
    let subs: Vec<String> = c
        .files
        .iter()
        .filter_map(|f| {
            let dirs = dirs_of(f);
            let at = dirs.iter().rposition(|d| slug(d) == label)?;
            dirs[at + 1..].iter().find(|d| !generic(d)).map(|d| slug(d))
        })
        .collect();
    let best = most_common(subs.iter().map(String::as_str))?;
    let held = subs.iter().filter(|s| **s == best).count();
    (held * 3 >= c.files.len() && best != label).then_some(best)
}

/// The name most files of a cluster share, when it reads as a code (`M02F00720`, `TK_12`): letters, digits, `-` or
/// `_`, with a digit. Such a name is the cluster's code as written; a plain word pair (`billing_part` of
/// `billing_part0..9`) is not.
fn code_name(c: &Cluster) -> Option<&str> {
    c.shared_name.as_deref().filter(|n| {
        distinctive(n)
            && n.chars().any(|ch| ch.is_ascii_alphabetic())
            && n.chars().any(|ch| ch.is_ascii_digit())
            && n.chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    })
}

/// Codes unique within the index (case ignored): the name most of the cluster's files share when it reads as a code,
/// else the label; then, only where two clusters share a code, what sets the cluster apart (the label in front of a
/// shared name; behind a label, the name most of its files share or else its most linked file's name); then the area in
/// front; then a number in order of each cluster's first file.
fn assign_codes(clusters: &[Cluster]) -> Vec<String> {
    let labels: HashSet<String> = clusters.iter().map(|c| slug(&c.label)).collect();
    // a folder of a smaller top-level tree (`scripts/hook-probe/sandbox`) whose name is a word the file names of a
    // cluster in a larger tree carry (`hub/.../sandbox_policy.rs`) does not take the bare word: its area goes in front
    // (`hook-probe-sandbox`), and the word leads to the main code
    let top = |f: &str| f.split('/').next().unwrap_or("").to_string();
    let mut tree_size: HashMap<String, usize> = HashMap::new();
    for f in clusters.iter().flat_map(|c| &c.files) {
        *tree_size.entry(top(f)).or_default() += 1;
    }
    let tree_of = |c: &Cluster| {
        c.files
            .iter()
            .map(|f| tree_size[&top(f)])
            .max()
            .unwrap_or(0)
    };
    let tops = |c: &Cluster| -> HashSet<String> { c.files.iter().map(|f| top(f)).collect() };
    let words = |c: &Cluster, not_in: &HashSet<String>| -> HashSet<String> {
        c.files
            .iter()
            .filter(|f| !not_in.contains(&top(f)))
            .flat_map(|f| name_words(f))
            .collect()
    };
    let qualify: Vec<bool> = clusters
        .iter()
        .map(|c| {
            let label = slug(&c.label);
            code_name(c).is_none()
                && c.area.as_deref().map(slug).is_some_and(|a| a != label)
                && clusters.iter().any(|o| {
                    tree_of(o) > tree_of(c)
                        && slug(&o.label) != label
                        && words(o, &tops(c)).contains(&label)
                })
        })
        .collect();
    let base = |i: usize, level: usize| -> String {
        let c = &clusters[i];
        let label = slug(&c.label);
        let mut parts: Vec<String> = Vec::new();
        if level >= 2 || qualify[i] {
            if let Some(a) = c.area.as_deref().map(slug).filter(|a| *a != label) {
                parts.push(a);
            }
        }
        if let Some(name) = code_name(c) {
            if level >= 1 && slug(name) != label {
                parts.push(label);
            }
            parts.push(name.to_string());
        } else {
            parts.push(label.clone());
            if level >= 1 {
                // without the label it already has (`m02` + `M02_Prescription` reads `m02-prescription`)
                let own = c
                    .shared_name
                    .as_deref()
                    .map(slug)
                    .filter(|n| *n != label)
                    // else the sub-folder a good part of its files sit in (`plugin` + `tools`), else its most linked
                    // file: a new file at the edge moves none of these, as it would move the first file in path order
                    .or_else(|| sub_folder(c).filter(|s| !labels.contains(s)))
                    .or_else(|| shared_word(c, &label))
                    .unwrap_or_else(|| slug(stem(&c.anchor)));
                let own = own
                    .strip_prefix(&format!("{label}-"))
                    .map(str::to_string)
                    .unwrap_or(own);
                if !own.is_empty() && own != label {
                    parts.push(own);
                }
            }
        }
        match parts.join("-") {
            s if s.is_empty() => "feature".to_string(),
            s => s,
        }
    };
    let mut level = vec![0usize; clusters.len()];
    for _ in 0..2 {
        let codes: Vec<String> = level.iter().enumerate().map(|(i, l)| base(i, *l)).collect();
        let mut count: HashMap<String, usize> = HashMap::new();
        for c in &codes {
            *count.entry(c.to_lowercase()).or_default() += 1;
        }
        let clash: Vec<bool> = codes.iter().map(|c| count[&c.to_lowercase()] > 1).collect();
        for (l, clash) in level.iter_mut().zip(clash) {
            if clash {
                *l += 1;
            }
        }
    }
    let mut codes: Vec<String> = level.iter().enumerate().map(|(i, l)| base(i, *l)).collect();
    let mut seen: HashMap<String, usize> = HashMap::new();
    for code in codes.iter_mut() {
        let n = seen.entry(code.to_lowercase()).or_default();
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

/// Weight of the link between two files whose names start with the same code (`M02F00720Controller`,
/// `M02F00720Service`): as strong as a few calls, since a team that names files by a code groups work by it.
const NAME_WEIGHT: f64 = 2.0;

/// A name code that reads as a work item (`IAMF40030`, `M02F00720`, `TK12A`): a letter after a digit, or five
/// digits. A technical name (`ISO8601`, `SHA256`, `HTTP2`) is neither, so it alone makes no feature.
fn work_code(code: &str) -> bool {
    let b = code.as_bytes();
    b.windows(2)
        .any(|w| w[0].is_ascii_digit() && w[1].is_ascii_alphabetic())
        || b.iter().filter(|c| c.is_ascii_digit()).count() >= 5
}

/// The code a file name starts with: a run of capitals and digits of 5 or more characters, holding a letter and a digit,
/// before the first capitalised word (`M02F00720` of `M02F00720Service`, `TK12A` of `TK12AForm`). None for an
/// ordinary name (`OrderService`, `order_service`).
pub fn name_code(stem: &str) -> Option<&str> {
    let b = stem.as_bytes();
    let mut end = 0;
    while end < b.len() && (b[end].is_ascii_uppercase() || b[end].is_ascii_digit()) {
        end += 1;
    }
    // `...720Se`: the last capital starts the next word
    if end < b.len() && b[end].is_ascii_lowercase() && end > 0 && b[end - 1].is_ascii_uppercase() {
        end -= 1;
    }
    let code = &stem[..end];
    (code.len() >= 5
        && code.bytes().any(|c| c.is_ascii_digit())
        && code.bytes().any(|c| c.is_ascii_uppercase()))
    .then_some(code)
}

/// Links between source files whose names start with the same code, wherever they sit: a chain in path order.
fn name_links<'a>(sources: &[&'a str]) -> Vec<(&'a str, &'a str, f64)> {
    let mut by_code: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for f in sources {
        if let Some(code) = name_code(stem(f)) {
            by_code.entry(code).or_default().push(f);
        }
    }
    let mut out = Vec::new();
    for files in by_code.values() {
        for w in files.windows(2) {
            out.push((w[0], w[1], NAME_WEIGHT));
        }
    }
    out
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
    cluster_features_in(code_files, links, &[])
}

/// The files that mark the root of a package: a feature never spans two (`core` cannot hold `store` files).
const PACKAGE_MANIFESTS: &[&str] = &[
    "Cargo.toml",
    "package.json",
    "go.mod",
    "pom.xml",
    "build.gradle",
    "build.gradle.kts",
    "build.sbt",
    "pyproject.toml",
    "setup.py",
    "composer.json",
    "Gemfile",
    "mix.exs",
    "pubspec.yaml",
    "Package.swift",
];

/// The folders of `all_files` (every file of the repo) that hold a package manifest. A C# project (`*.csproj`) is no
/// package line: a solution splits by layer (Api, Core, Tests) and a feature runs across its projects.
pub fn package_roots(all_files: &[String]) -> Vec<String> {
    let mut roots: BTreeSet<String> = BTreeSet::new();
    for f in all_files {
        let name = f.rsplit('/').next().unwrap_or(f);
        if PACKAGE_MANIFESTS.contains(&name) {
            roots.insert(dir_of(f));
        }
    }
    roots.into_iter().collect()
}

/// A file in a test data tree (`fixtures`, `testdata`, `__fixtures__`): sample code, no test of the repo's features.
fn is_fixture_path(path: &str) -> bool {
    path.split('/').rev().skip(1).any(|d| {
        matches!(
            d.to_ascii_lowercase().as_str(),
            "fixtures" | "fixture" | "testdata" | "__fixtures__" | "test-data" | "test_data"
        )
    })
}

/// The deepest of `roots` that holds `file` (`""` is the repo root).
fn package_of<'a>(file: &str, roots: &'a [String]) -> &'a str {
    roots
        .iter()
        .filter(|r| r.is_empty() || file.starts_with(&format!("{r}/")))
        .max_by_key(|r| r.len())
        .map_or("", String::as_str)
}

/// `cluster_features` where no feature spans two of the package `roots` (from `package_roots`): a cluster that
/// links files of several packages splits by package, and a file left alone joins a feature of its own package first.
pub fn cluster_features_in(
    code_files: &[String],
    links: &[(String, String, f64)],
    roots: &[String],
) -> Clustered {
    let files: BTreeSet<&str> = code_files.iter().map(String::as_str).collect();
    let (tests, sources): (Vec<&str>, Vec<&str>) = files.iter().partition(|f| is_test_path(f));
    let source_set: HashSet<&str> = sources.iter().copied().collect();

    // undirected file pairs with summed weight
    let mut pairs: BTreeMap<(&str, &str), f64> = BTreeMap::new();
    for (a, b, w) in links {
        let (a, b) = (a.as_str(), b.as_str());
        if a == b || !files.contains(a) || !files.contains(b) || w.is_nan() || *w <= 0.0 {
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
    for (a, b, w) in folder_links(&sources)
        .into_iter()
        .chain(name_links(&sources))
    {
        *graph.entry((a.min(b), a.max(b))).or_default() += w;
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
    let members = merge_loose(members, &graph);
    let mut groups: Vec<Vec<String>> = members
        .into_values()
        .flat_map(|m| {
            let mut by_package: BTreeMap<&str, Vec<String>> = BTreeMap::new();
            for f in m {
                by_package.entry(package_of(&f, roots)).or_default().push(f);
            }
            by_package.into_values()
        })
        // a file named by a code (`IAMF40030Controller`) is that feature even alone: the team named the work by it
        .filter(|m| {
            m.len() >= MIN_FILES
                || m.iter()
                    .any(|f| !is_test_path(f) && name_code(stem(f)).is_some_and(work_code))
        })
        .collect();
    for g in groups.iter_mut() {
        g.sort();
    }
    // stable order: by first file
    groups.sort();
    let clusters: Vec<Cluster> = groups.into_iter().map(|g| cluster_of(g, &pairs)).collect();
    let codes = assign_codes(&clusters);

    let mut of_file: BTreeMap<String, String> = BTreeMap::new();
    for (c, code) in clusters.iter().zip(&codes) {
        for f in &c.files {
            of_file.insert(f.clone(), code.clone());
        }
    }

    // A source file left alone joins the feature it links to most, else the feature of most code in its own folder;
    // with neither it stays outside every feature. A test file joins the feature it links to most, else the feature of
    // most code in the nearest folder above it (tests sit beside or above the code they test).
    let alone: Vec<&str> = sources
        .iter()
        .copied()
        .filter(|f| !of_file.contains_key(*f))
        .collect();
    for f in alone {
        let package = package_of(f, roots);
        let own: BTreeSet<String> = of_file
            .iter()
            .filter(|(g, _)| package_of(g, roots) == package)
            .map(|(_, c)| c.clone())
            .collect();
        let code = if own.is_empty() && !roots.is_empty() {
            // a package with no feature of its own (`ctxhub/src/main.rs`) keeps its file outside every feature
            None
        } else if own.is_empty() {
            linked_feature(f, &pairs, &of_file).or_else(|| folder_feature(f, &of_file))
        } else {
            linked_feature_among(f, &pairs, &of_file, &own).or_else(|| folder_feature(f, &of_file))
        };
        if let Some(code) = code {
            of_file.insert(f.to_string(), code);
        }
    }
    // the code a test sits beside (its crate or package) decides first: a shared test helper links a test to every
    // area, so links only choose among the features of that nearest code
    let label_of: Vec<(String, String)> = clusters
        .iter()
        .zip(&codes)
        .map(|(c, code)| (slug(&c.label), code.clone()))
        .collect();
    // tests read the source features only: a test helper that already joined a feature must not pull every test that
    // uses it after it
    let sources_only = of_file.clone();
    for t in &tests {
        // test data (`tests/fixtures/langs/c/sample.c`) is no test of any feature
        if is_fixture_path(t) {
            continue;
        }
        let near = nearest_features(t, &sources_only);
        let code = match near {
            Some(near) => linked_feature_among(t, &pairs, &sources_only, &near).or_else(|| {
                most_common(
                    sources_only
                        .values()
                        .filter(|c| near.contains(*c))
                        .map(String::as_str),
                )
            }),
            None => {
                linked_feature(t, &pairs, &sources_only).or_else(|| labelled_feature(t, &label_of))
            }
        };
        // a test stays among the features of its own package (the tests of a binary crate do not go to the library
        // crate they call), and outside every feature when its package has none
        let package = package_of(t, roots);
        let own: BTreeSet<String> = sources_only
            .iter()
            .filter(|(g, _)| package_of(g, roots) == package)
            .map(|(_, c)| c.clone())
            .collect();
        let code = match code {
            Some(c) if roots.is_empty() || own.contains(&c) => Some(c),
            _ if own.is_empty() => None,
            // the code near it is of another package: only a link into its own package places it (a root package of
            // one bench feature must not take every test under `tests/`)
            _ => linked_feature_among(t, &pairs, &sources_only, &own),
        };
        if let Some(code) = code {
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
            // a cluster named by a code sits in the folder it is labelled by (`M02F00720` in `M02`); else in the area above
            module: match code_name(c) {
                Some(_) => slug(&c.label),
                None => slug(c.area.as_deref().unwrap_or(&c.label)),
            },
            // a code-like name its files share (`M02F00720` inside `M02`); a folder cluster has no name apart from its
            // code, which already says the folder
            name: code_name(c).map(str::to_string),
            files: files_of.get(code.as_str()).cloned().unwrap_or_default(),
        })
        .collect();
    features.sort_by(|a, b| a.code.cmp(&b.code));
    Clustered { features, of_file }
}

/// Merges a community into the one it links to most when that link outweighs the links inside it: modularity splits a
/// chain of a few files (controller, command, service, entity) in two, though each half is tied to the other more than
/// to itself. Only communities of up to `LOOSE_MAX` files merge: a larger one is a part Louvain meant to keep apart.
/// Smallest communities first, until nothing changes; the result does not depend on input order.
const LOOSE_MAX: usize = 3;

fn merge_loose(
    mut members: BTreeMap<u32, Vec<String>>,
    graph: &BTreeMap<(&str, &str), f64>,
) -> BTreeMap<u32, Vec<String>> {
    loop {
        let of: HashMap<&str, u32> = members
            .iter()
            .flat_map(|(k, fs)| fs.iter().map(move |f| (f.as_str(), *k)))
            .collect();
        let mut inside: HashMap<u32, f64> = HashMap::new();
        let mut between: BTreeMap<(u32, u32), f64> = BTreeMap::new();
        for ((a, b), w) in graph {
            let (Some(ka), Some(kb)) = (of.get(a), of.get(b)) else {
                continue;
            };
            if ka == kb {
                *inside.entry(*ka).or_default() += w;
            } else {
                *between.entry((*ka, *kb)).or_default() += w;
                *between.entry((*kb, *ka)).or_default() += w;
            }
        }
        let mut order: Vec<(usize, &String, u32)> = members
            .iter()
            .map(|(k, fs)| (fs.len(), fs.iter().min().unwrap(), *k))
            .collect();
        order.sort();
        let merge = order
            .iter()
            .filter(|(n, _, _)| *n <= LOOSE_MAX)
            .find_map(|(_, _, k)| {
                let own = inside.get(k).copied().unwrap_or(0.0);
                between
                    .range((*k, 0)..=(*k, u32::MAX))
                    .map(|((_, other), w)| (*other, *w))
                    .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
                    .filter(|(_, w)| *w > own)
                    .map(|(other, _)| (*k, other))
            });
        let Some((from, into)) = merge else {
            return members;
        };
        let moved = members.remove(&from).unwrap_or_default();
        members.entry(into).or_default().extend(moved);
    }
}

/// The features of the source files under the nearest folder above `file` that holds any source file in a feature.
fn nearest_features(file: &str, of_file: &BTreeMap<String, String>) -> Option<BTreeSet<String>> {
    let dirs = dirs_of(file);
    for depth in (1..=dirs.len()).rev() {
        let prefix = format!("{}/", dirs[..depth].join("/"));
        let codes: BTreeSet<String> = of_file
            .iter()
            .filter(|(f, _)| f.starts_with(&prefix) && !is_test_path(f))
            .map(|(_, c)| c.clone())
            .collect();
        if !codes.is_empty() {
            return Some(codes);
        }
    }
    None
}

/// `linked_feature` among `allowed` codes only.
fn linked_feature_among(
    file: &str,
    pairs: &BTreeMap<(&str, &str), f64>,
    of_file: &BTreeMap<String, String>,
    allowed: &BTreeSet<String>,
) -> Option<String> {
    let only: BTreeMap<String, String> = of_file
        .iter()
        .filter(|(_, c)| allowed.contains(*c))
        .map(|(f, c)| (f.clone(), c.clone()))
        .collect();
    linked_feature(file, pairs, &only)
}

/// The one feature whose folder label names a folder on `file`'s path (`HIS.Tests/M02/...` and the cluster of `M02`).
fn labelled_feature(file: &str, label_of: &[(String, String)]) -> Option<String> {
    let dirs: Vec<String> = dirs_of(file).iter().map(|d| slug(d)).collect();
    let hits: BTreeSet<&String> = label_of
        .iter()
        .filter(|(label, _)| dirs.contains(label))
        .map(|(_, code)| code)
        .collect();
    (hits.len() == 1).then(|| hits.into_iter().next().unwrap().clone())
}

/// The feature `file` has the most link weight to.
fn linked_feature(
    file: &str,
    pairs: &BTreeMap<(&str, &str), f64>,
    of_file: &BTreeMap<String, String>,
) -> Option<String> {
    let mut weight: BTreeMap<&str, f64> = BTreeMap::new();
    for ((a, b), w) in pairs {
        let other = if *a == file {
            b
        } else if *b == file {
            a
        } else {
            continue;
        };
        if let Some(code) = of_file.get(*other) {
            *weight.entry(code.as_str()).or_default() += w;
        }
    }
    weight
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(code, _)| code.to_string())
}

/// The feature most other source files of the same folder belong to.
fn folder_feature(file: &str, of_file: &BTreeMap<String, String>) -> Option<String> {
    let dir = dir_of(file);
    most_common(
        of_file
            .iter()
            .filter(|(f, _)| f.as_str() != file && dir_of(f) == dir && !is_test_path(f))
            .map(|(_, c)| c.as_str()),
    )
}

/// True when a word can be told apart from an ordinary word in free text: it holds a digit, `-` or `_` (`store-queries`,
/// `M02F00720`). A one-word code (`queries`) counts only when the text writes it as `` `queries` `` or `feature:queries`.
pub fn distinctive(word: &str) -> bool {
    word.chars()
        .any(|c| c.is_ascii_digit() || c == '-' || c == '_')
}

/// The words that name a feature, each with its code: the code itself, and its name when that differs (`M02F00720` for
/// `m02-m02f00720`). Built by the hub from the features its indexes hold.
pub type Vocab = [(String, String)];

/// The feature codes `text` names through the words of `vocab`, in order of first appearance. Case is ignored; a word
/// must stand whole (letters, digits, `-`, `_`). This replaces matching feature codes by a pattern: the hub knows its
/// features, so the text is checked against them.
pub fn codes_in(text: &str, vocab: &Vocab) -> Vec<String> {
    codes_matched(text, vocab, false)
}

/// `codes_in` for a short text a person or agent writes about their work (a note, a prompt, a question): a one-word
/// code of 4 or more characters counts as written (`sửa phần queries`), since such a text names features on purpose.
/// Long documents keep the stricter rule of `codes_in`.
pub fn codes_named(text: &str, vocab: &Vocab) -> Vec<String> {
    codes_matched(text, vocab, true)
}

fn codes_matched(text: &str, vocab: &Vocab, plain_words: bool) -> Vec<String> {
    if vocab.is_empty() {
        return Vec::new();
    }
    let known: HashMap<String, (&str, &str)> = vocab
        .iter()
        .filter(|(w, c)| !w.is_empty() && !c.is_empty())
        .map(|(w, c)| (w.to_lowercase(), (w.as_str(), c.as_str())))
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
        // a whole word, else the code a name starts with (`M02F00720Service` names `M02F00720`)
        let found = known
            .get(&token.to_lowercase())
            .or_else(|| name_code(token).and_then(|c| known.get(&c.to_lowercase())));
        let Some((word, code)) = found else {
            continue;
        };
        let marked = (start > 0 && bytes[start - 1] == '`')
            || (start >= 8
                && bytes[start - 8..start]
                    .iter()
                    .collect::<String>()
                    .eq_ignore_ascii_case("feature:"));
        let plain = plain_words && word.chars().count() >= 4;
        if (distinctive(word) || marked || plain) && !out.iter().any(|c| c == code) {
            out.push(code.to_string());
        }
    }
    out
}

/// The codes of `features` that should be renamed so the codes a repo's features had before survive a new index:
/// `previous` maps each file to the code it had. A new feature takes the old code it shares the most files with, when
/// those files are most of the new feature or most of the old one, and the old code's first part names no folder of the repo or a folder the new feature has files
/// in; largest overlaps first, a feature's own code first on a tie, each old code to one feature. A feature that takes none keeps its new code, numbered when that is now taken.
/// Ties break by code, so the answer depends only on its inputs. Returns new code -> kept code, for the features that change.
pub fn carried_codes(
    features: &[Feature],
    previous: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut old_size: BTreeMap<&str, usize> = BTreeMap::new();
    for code in previous.values() {
        *old_size.entry(code.as_str()).or_default() += 1;
    }
    let folders: HashSet<String> = previous
        .keys()
        .chain(features.iter().flat_map(|f| &f.files))
        .flat_map(|file| dirs_of(file).into_iter().map(slug))
        .collect();
    let mut overlaps: Vec<(usize, bool, &str, &str)> = Vec::new();
    for f in features {
        let mut shared: BTreeMap<&str, usize> = BTreeMap::new();
        for file in &f.files {
            if let Some(old) = previous.get(file) {
                *shared.entry(old.as_str()).or_default() += 1;
            }
        }
        // a code whose first part names a folder of the repo goes on only to files in that folder: `core` does not go
        // on to files of `store/` (a code that names the wrong place is worse than a new one)
        // nor does a bare word go on to a cluster the index named more closely in front of it (`sandbox` ->
        // `hook-probe-sandbox`): the index gave up the bare word for the main code
        let fits = |old: &str| {
            let head = slug(old.split('-').next().unwrap_or(old));
            (!folders.contains(&head)
                || f.files
                    .iter()
                    .any(|file| dirs_of(file).iter().any(|d| slug(d) == head)))
                && !f
                    .code
                    .to_lowercase()
                    .ends_with(&format!("-{}", old.to_lowercase()))
        };
        for (old, n) in shared {
            if (n * 2 > f.files.len() || n * 2 > old_size[old]) && fits(old) {
                overlaps.push((n, old != f.code, f.code.as_str(), old));
            }
        }
    }
    overlaps.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(b.2))
            .then_with(|| a.3.cmp(b.3))
    });
    let mut kept: BTreeMap<&str, &str> = BTreeMap::new();
    let mut used: HashSet<String> = HashSet::new();
    for (_, _, new, old) in overlaps {
        if kept.contains_key(new) || used.contains(&old.to_lowercase()) {
            continue;
        }
        used.insert(old.to_lowercase());
        kept.insert(new, old);
    }
    let mut renamed: BTreeMap<String, String> = BTreeMap::new();
    for f in features {
        match kept.get(f.code.as_str()) {
            Some(old) => {
                if *old != f.code {
                    renamed.insert(f.code.clone(), old.to_string());
                }
            }
            None => {
                let mut code = f.code.clone();
                let mut n = 2;
                while used.contains(&code.to_lowercase()) {
                    code = format!("{}-{n}", f.code);
                    n += 1;
                }
                used.insert(code.to_lowercase());
                if code != f.code {
                    renamed.insert(f.code.clone(), code);
                }
            }
        }
    }
    renamed
}

/// Renames feature codes everywhere in `index` (features and every record that carries one).
pub fn rename_codes(index: &mut crate::format::IndexJson, renamed: &BTreeMap<String, String>) {
    if renamed.is_empty() {
        return;
    }
    let one = |c: &mut String| {
        if let Some(n) = renamed.get(c.as_str()) {
            *c = n.clone();
        }
    };
    let opt = |c: &mut Option<String>| {
        if let Some(c) = c {
            if let Some(n) = renamed.get(c.as_str()) {
                *c = n.clone();
            }
        }
    };
    for f in index.features.iter_mut() {
        one(&mut f.code);
    }
    index.features.sort_by(|a, b| a.code.cmp(&b.code));
    index.endpoints.iter_mut().for_each(|e| one(&mut e.feature));
    index.handlers.iter_mut().for_each(|h| one(&mut h.feature));
    index.services.iter_mut().for_each(|s| opt(&mut s.feature));
    index
        .migrations
        .iter_mut()
        .for_each(|m| opt(&mut m.feature));
    index.tests.iter_mut().for_each(|t| opt(&mut t.feature));
    index.symbols.iter_mut().for_each(|s| opt(&mut s.feature));
    for c in index.commits.iter_mut() {
        c.features.iter_mut().for_each(one);
    }
    for d in index.docs.iter_mut() {
        d.features.iter_mut().for_each(one);
    }
}

/// Links between files from the code graph: a call (weight 1), an `extends` or `implements` (weight 2), a use of an entity
/// or an injection (weight 1) between symbols of two files; a guess by a unique name counts half, and a link between two
/// languages is dropped (a name that happens to match across languages is not a call). Returns the files that hold symbols
/// and the links.
pub fn file_links(graph: &crate::format::Graph) -> (Vec<String>, Vec<(String, String, f64)>) {
    let lang: HashMap<&str, &str> = graph
        .files
        .iter()
        .map(|f| (f.path.as_str(), f.language.as_str()))
        .collect();
    let file_of: HashMap<&str, &str> = graph
        .symbols
        .iter()
        .map(|s| (s.id.as_str(), s.file.as_str()))
        .chain(
            graph
                .entities
                .iter()
                .map(|e| (e.id.as_str(), e.file.as_str())),
        )
        .collect();
    let files: BTreeSet<String> = graph.symbols.iter().map(|s| s.file.clone()).collect();
    let mut links = Vec::new();
    for e in &graph.edges {
        let w = match e.kind.as_str() {
            "extends" | "implements" => 2.0,
            "calls" | "uses_entity" | "injects" => 1.0,
            _ => continue,
        };
        let w = if e.confidence == "low" { w / 2.0 } else { w };
        if let (Some(a), Some(b)) = (file_of.get(e.src.as_str()), file_of.get(e.dst.as_str())) {
            if lang.get(a) != lang.get(b) {
                continue;
            }
            links.push((a.to_string(), b.to_string(), w));
        }
    }
    (files.into_iter().collect(), links)
}

/// A file's feature in `features` gives way to the one it had before (`previous`, by code) unless its links now point
/// elsewhere clearly: more than `STAY_MARGIN` times the link weight to its old feature. Louvain redraws borders on every
/// run, and a file that moves without reason breaks the file lists people and notes rely on. Returns file -> old code
/// for the files that go back. Each file is judged against the new assignment, so the order of files does not matter.
/// A file goes back only to a feature that now has a file in its own folder (a feature never spans two packages, and a
/// folder sits in one), and never takes the last files of a feature with it.
pub fn sticky_files(
    features: &[Feature],
    previous: &BTreeMap<String, String>,
    links: &[(String, String, f64)],
) -> BTreeMap<String, String> {
    const STAY_MARGIN: f64 = 1.5;
    let mut now: HashMap<&str, &str> = HashMap::new();
    for f in features {
        for file in &f.files {
            now.insert(file.as_str(), f.code.as_str());
        }
    }
    let codes: HashSet<&str> = features.iter().map(|f| f.code.as_str()).collect();
    let mut weight: HashMap<(&str, &str), f64> = HashMap::new();
    for (a, b, w) in links {
        if a == b {
            continue;
        }
        for (x, y) in [(a, b), (b, a)] {
            if let Some(code) = now.get(y.as_str()) {
                *weight.entry((x.as_str(), code)).or_default() += w;
            }
        }
    }
    let mut folders: HashSet<(String, &str)> = HashSet::new();
    for (file, code) in &now {
        folders.insert((dir_of(file), code));
    }
    let mut back = BTreeMap::new();
    let mut files: Vec<(&&str, &&str)> = now.iter().collect();
    files.sort();
    let mut left: HashMap<&str, usize> = features
        .iter()
        .map(|f| (f.code.as_str(), f.files.len()))
        .collect();
    for (file, code) in files {
        let Some(old) = previous.get(*file) else {
            continue;
        };
        if old == code
            || !codes.contains(old.as_str())
            || !folders.contains(&(dir_of(file), old.as_str()))
        {
            continue;
        }
        let to_new = weight.get(&(*file, *code)).copied().unwrap_or(0.0);
        let to_old = weight.get(&(*file, old.as_str())).copied().unwrap_or(0.0);
        if to_new <= to_old * STAY_MARGIN && left[*code] > 1 {
            *left.get_mut(*code).unwrap() -= 1;
            back.insert(file.to_string(), old.clone());
        }
    }
    back
}

/// Moves files to other features everywhere in `index`: the feature file lists, every record of the file, and the
/// features of each commit (by the files it changed, most first).
pub fn move_files(index: &mut crate::format::IndexJson, moves: &BTreeMap<String, String>) {
    if moves.is_empty() {
        return;
    }
    for f in index.features.iter_mut() {
        f.files
            .retain(|file| moves.get(file).is_none_or(|to| *to == f.code));
    }
    for (file, to) in moves {
        if let Some(f) = index.features.iter_mut().find(|f| f.code == *to) {
            if !f.files.contains(file) {
                f.files.push(file.clone());
                f.files.sort();
            }
        }
    }
    let module: HashMap<String, String> = index
        .features
        .iter()
        .map(|f| (f.code.clone(), f.module.clone()))
        .collect();
    let of: HashMap<&str, &str> = index
        .features
        .iter()
        .flat_map(|f| {
            f.files
                .iter()
                .map(move |file| (file.as_str(), f.code.as_str()))
        })
        .collect();
    let of: HashMap<String, String> = of
        .into_iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect();
    let moved = |file: &str| moves.get(file).cloned();
    index.endpoints.iter_mut().for_each(|e| {
        if let Some(c) = moved(&e.loc.file) {
            e.feature = c
        }
    });
    index.handlers.iter_mut().for_each(|h| {
        if let Some(c) = moved(&h.loc.file) {
            h.feature = c
        }
    });
    index.services.iter_mut().for_each(|s| {
        if let Some(c) = moved(&s.loc.file) {
            s.feature = Some(c)
        }
    });
    index.migrations.iter_mut().for_each(|m| {
        if let Some(c) = moved(&m.loc.file) {
            m.feature = Some(c)
        }
    });
    index.tests.iter_mut().for_each(|t| {
        if let Some(c) = moved(&t.file) {
            t.feature = Some(c)
        }
    });
    for s in index.symbols.iter_mut() {
        if let Some(c) = moved(&s.loc.file) {
            s.module = module.get(&c).cloned().filter(|m| !m.is_empty());
            s.feature = Some(c);
        }
    }
    for cm in index.commits.iter_mut() {
        if !cm.files.iter().any(|f| moves.contains_key(f)) {
            continue;
        }
        let mut count: BTreeMap<&str, usize> = BTreeMap::new();
        for f in &cm.files {
            if let Some(code) = of.get(f) {
                *count.entry(code.as_str()).or_default() += 1;
            }
        }
        let mut ranked: Vec<(&str, usize)> = count.into_iter().collect();
        ranked.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        cm.features = ranked
            .into_iter()
            .map(|(code, _)| code.to_string())
            .collect();
    }
}

/// Keeps the feature codes and file places of an older index of the same repo and branch (`previous`, file -> code)
/// in `index`, as the hub does on submit: a small commit then does not rename the features `ctxhub index run` prints.
/// Returns new code -> kept code for the features that took an old code.
pub fn carry_forward(
    index: &mut crate::format::IndexJson,
    previous: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    if previous.is_empty() {
        return BTreeMap::new();
    }
    let renamed = carried_codes(&index.features, previous);
    rename_codes(index, &renamed);
    if let Some(graph) = index.graph.as_ref() {
        let (_, links) = file_links(graph);
        let back = sticky_files(&index.features, previous, &links);
        move_files(index, &back);
    }
    renamed
}
