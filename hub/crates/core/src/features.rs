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

fn compiled(cfg: &CtxhubConfig) -> Option<Rc<FancyRegex>> {
    COMPILED.with(|cache| {
        cache
            .borrow_mut()
            .entry(cfg.feature_regex.clone())
            .or_insert_with(|| cfg.feature_regex_compiled().ok().map(Rc::new))
            .clone()
    })
}

/// Unique feature codes in order of first appearance. Case-sensitive by design.
/// An invalid `feature_regex` finds nothing.
pub fn extract_feature_codes(text: &str, cfg: &CtxhubConfig) -> Vec<String> {
    let Some(re) = compiled(cfg) else {
        return Vec::new();
    };
    let mut seen: Vec<String> = Vec::new();
    for m in re.find_iter(text).flatten() {
        let code = m.as_str().to_uppercase();
        if !seen.contains(&code) {
            seen.push(code);
        }
    }
    seen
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
pub fn feature_of_path(path: &str, cfg: &CtxhubConfig) -> PathFeature {
    let parts: Vec<&str> = path.split('/').collect();
    let (file_name, dirs) = parts.split_last().map_or(("", &[][..]), |(f, d)| (*f, d));
    if let Some(code) = extract_feature_codes(file_name, cfg).into_iter().next() {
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
