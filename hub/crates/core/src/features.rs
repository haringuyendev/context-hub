//! Feature codes from text and paths. Port of engine/features.ts.
use crate::config::CtxhubConfig;
use fancy_regex::Regex as FancyRegex;
use regex::Regex;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

static MODULE_DIR: LazyLock<Regex> = LazyLock::new(|| Regex::new("^[A-Z][A-Z0-9]{1,2}$").unwrap());
static FEATURE_SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new("F[0-9]{5}$").unwrap());

thread_local! {
    /// Compiled `feature_regex` per pattern: callers ask for codes once per call site and file.
    static COMPILED: RefCell<HashMap<String, Option<Rc<FancyRegex>>>> = RefCell::new(HashMap::new());
}

/// `None` for an empty or invalid pattern.
fn compiled(pattern: &str) -> Option<Rc<FancyRegex>> {
    if pattern.is_empty() {
        return None;
    }
    COMPILED.with(|cache| {
        cache
            .borrow_mut()
            .entry(pattern.to_string())
            .or_insert_with(|| FancyRegex::new(pattern).ok().map(Rc::new))
            .clone()
    })
}

/// Unique feature codes of all `patterns`, in order of first appearance in `text`. Case-sensitive by design.
/// An empty or invalid pattern finds nothing, and a match of no text (a stored `[A-Z]*`) is no code.
pub fn codes_in(text: &str, patterns: &[&str]) -> Vec<String> {
    let mut hits: Vec<(usize, String)> = Vec::new();
    for re in patterns.iter().filter_map(|p| compiled(p)) {
        for m in re.find_iter(text).flatten().filter(|m| !m.as_str().is_empty()) {
            hits.push((m.start(), m.as_str().to_uppercase()));
        }
    }
    hits.sort_by_key(|(at, _)| *at);
    let mut seen: Vec<String> = Vec::new();
    for (_, code) in hits {
        if !seen.contains(&code) {
            seen.push(code);
        }
    }
    seen
}

/// Feature codes of the repo's `feature_regex`; none when it is empty (feature codes off).
pub fn extract_feature_codes(text: &str, cfg: &CtxhubConfig) -> Vec<String> {
    codes_in(text, &[&cfg.feature_regex])
}

/// `M02F00720` -> `M02` (everything before the `F` + 5 digits).
pub fn module_of(code: &str) -> String {
    FEATURE_SUFFIX.replace(code, "").into_owned()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathFeature {
    pub feature: Option<String>,
    pub module: Option<String>,
}

/// Feature from the file name first, then module from a module-named directory.
/// A repo without a `feature_regex` has neither.
pub fn feature_of_path(path: &str, cfg: &CtxhubConfig) -> PathFeature {
    feature_of_path_in(path, &[&cfg.feature_regex])
}

/// `feature_of_path` for the given patterns; no non-empty pattern gives neither feature nor module.
pub fn feature_of_path_in(path: &str, patterns: &[&str]) -> PathFeature {
    if patterns.iter().all(|p| p.is_empty()) {
        return PathFeature::default();
    }
    let parts: Vec<&str> = path.split('/').collect();
    let (file_name, dirs) = parts.split_last().map_or(("", &[][..]), |(f, d)| (*f, d));
    if let Some(code) = codes_in(file_name, patterns).into_iter().next() {
        return PathFeature {
            module: Some(module_of(&code)),
            feature: Some(code),
        };
    }
    PathFeature {
        feature: None,
        module: dirs
            .iter()
            .find(|p| MODULE_DIR.is_match(p))
            .map(|p| p.to_string()),
    }
}
