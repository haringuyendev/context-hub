//! Language registry: one tree-sitter grammar and one `tags.scm` query per language.

use std::sync::OnceLock;
use tree_sitter::{Language, Query};

pub struct LangSpec {
    pub id: &'static str,
    pub exts: &'static [&'static str],
    pub language: fn() -> Language,
    pub tags_query: &'static str,
    compiled: OnceLock<Option<Query>>,
}

impl LangSpec {
    /// The compiled `tags_query`, built once per language; `None` when the query does not compile.
    pub fn query(&self) -> Option<&Query> {
        self.compiled
            .get_or_init(|| Query::new(&(self.language)(), self.tags_query).ok())
            .as_ref()
    }
}

macro_rules! spec {
    ($id:literal, [$($ext:literal),+], $lang:expr) => {
        LangSpec {
            id: $id,
            exts: &[$($ext),+],
            language: || $lang.into(),
            tags_query: include_str!(concat!("../queries/", $id, "/tags.scm")),
            compiled: OnceLock::new(),
        }
    };
}

static LANGS: [LangSpec; 16] = [
    spec!("csharp", [".cs"], tree_sitter_c_sharp::LANGUAGE),
    spec!(
        "typescript",
        [".ts", ".mts", ".cts"],
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT
    ),
    spec!("tsx", [".tsx"], tree_sitter_typescript::LANGUAGE_TSX),
    spec!(
        "javascript",
        [".js", ".mjs", ".cjs", ".jsx"],
        tree_sitter_javascript::LANGUAGE
    ),
    spec!("python", [".py"], tree_sitter_python::LANGUAGE),
    spec!("java", [".java"], tree_sitter_java::LANGUAGE),
    spec!("rust", [".rs"], tree_sitter_rust::LANGUAGE),
    spec!("go", [".go"], tree_sitter_go::LANGUAGE),
    spec!("kotlin", [".kt", ".kts"], tree_sitter_kotlin_ng::LANGUAGE),
    spec!("php", [".php"], tree_sitter_php::LANGUAGE_PHP),
    spec!("ruby", [".rb"], tree_sitter_ruby::LANGUAGE),
    spec!("c", [".c", ".h"], tree_sitter_c::LANGUAGE),
    spec!(
        "cpp",
        [".cc", ".cpp", ".cxx", ".hpp", ".hh", ".hxx"],
        tree_sitter_cpp::LANGUAGE
    ),
    spec!("swift", [".swift"], tree_sitter_swift::LANGUAGE),
    spec!("scala", [".scala"], tree_sitter_scala::LANGUAGE),
    spec!("bash", [".sh", ".bash"], tree_sitter_bash::LANGUAGE),
];

/// Language of a source file by its path and text: a `.h` header that declares a class, a namespace or a template is
/// C++, not C (most C++ code names its headers `.h`).
pub fn for_source(path: &str, bytes: &[u8]) -> Option<&'static LangSpec> {
    let spec = for_path(path)?;
    if spec.id != "c" || !path.to_ascii_lowercase().ends_with(".h") {
        return Some(spec);
    }
    let text = String::from_utf8_lossy(bytes);
    let cpp = text.lines().any(|line| {
        let t = line.trim_start();
        [
            "class ",
            "namespace ",
            "template<",
            "template <",
            "public:",
            "private:",
            "protected:",
        ]
        .iter()
        .any(|w| t.starts_with(w))
            || t.contains("std::")
    });
    if cpp {
        LANGS.iter().find(|l| l.id == "cpp")
    } else {
        Some(spec)
    }
}

pub fn all() -> &'static [LangSpec] {
    &LANGS
}

/// Language of a source path by extension. Declaration files (`.d.ts`, `.d.mts`, `.d.cts`) are never source.
pub fn for_path(path: &str) -> Option<&'static LangSpec> {
    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".d.ts") || lower.ends_with(".d.mts") || lower.ends_with(".d.cts") {
        return None;
    }
    LANGS
        .iter()
        .find(|l| l.exts.iter().any(|e| lower.ends_with(e)))
}
