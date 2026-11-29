use ctxhub_index::lang::{all, for_path};
use ctxhub_index::tags::{extract, SkipReason};
use ctxhub_index::walk::{is_indexable, EXTENSIONS};
use std::path::PathBuf;
use tree_sitter::Query;

const R18: [&str; 16] = [
    "csharp",
    "typescript",
    "tsx",
    "javascript",
    "python",
    "java",
    "rust",
    "go",
    "kotlin",
    "php",
    "ruby",
    "c",
    "cpp",
    "swift",
    "scala",
    "bash",
];

fn fixture(id: &str, file: &str) -> Vec<u8> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures/langs")
        .join(id)
        .join(file);
    std::fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn spec(id: &str) -> &'static ctxhub_index::lang::LangSpec {
    all().iter().find(|l| l.id == id).unwrap()
}

#[test]
fn registry_lists_query_dir_for_every_language() {
    let ids: Vec<&str> = all().iter().map(|l| l.id).collect();
    assert_eq!(ids, R18);
    for l in all() {
        let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("queries")
            .join(l.id)
            .join("tags.scm");
        assert!(file.is_file(), "missing {}", file.display());
        let q = Query::new(&(l.language)(), l.tags_query);
        assert!(q.is_ok(), "{}: {:?}", l.id, q.err());
    }
}

#[test]
fn for_path_maps_extensions_and_skips_declaration_files() {
    assert_eq!(for_path("src/A.cs").unwrap().id, "csharp");
    assert_eq!(for_path("a/b.tsx").unwrap().id, "tsx");
    assert_eq!(for_path("a/b.ts").unwrap().id, "typescript");
    assert_eq!(for_path("a/b.PY").unwrap().id, "python");
    assert!(for_path("a/b.d.ts").is_none());
    assert!(for_path("a/b.txt").is_none());
}

#[test]
fn walk_extensions_cover_registry_plus_docs() {
    for l in all() {
        for e in l.exts {
            assert!(EXTENSIONS.contains(e), "{e}");
        }
    }
    for e in [".sql", ".md", ".repx"] {
        assert!(EXTENSIONS.contains(&e));
    }
    assert!(is_indexable("src/A.cs"));
    assert!(is_indexable("docs/a.md"));
    assert!(!is_indexable("src/types.d.ts"));
    assert!(!is_indexable("node_modules/x/a.ts"));
    assert!(!is_indexable("web/dist/a.tsx"));
    assert!(is_indexable("web/dist/a.py"));
    assert!(!is_indexable("README"));
}

/// Fixture check: class (optional), two functions with lines, one import, one call `from` -> `callee`.
fn check(
    id: &str,
    file: &str,
    class: Option<&str>,
    fns: [(&str, u32); 2],
    import: &str,
    call: (&str, &str),
) {
    let facts = extract(spec(id), file, &fixture(id, file)).unwrap();
    if let Some(c) = class {
        let s = facts
            .symbols
            .iter()
            .find(|s| s.name == c)
            .unwrap_or_else(|| panic!("{id}: no {c} in {:?}", facts.symbols));
        assert!(
            ["class", "struct"].contains(&s.kind.as_str()),
            "{id}: kind {}",
            s.kind
        );
    }
    for (name, line) in fns {
        let s = facts
            .symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("{id}: no {name} in {:?}", facts.symbols));
        assert!(
            ["function", "method"].contains(&s.kind.as_str()),
            "{id}: kind {}",
            s.kind
        );
        assert_eq!(s.loc.line, line, "{id}: {name}");
        assert_eq!(s.loc.file, file);
    }
    assert!(
        facts.imports.iter().any(|i| i.module == import),
        "{id}: imports {:?}",
        facts.imports
    );
    let want_from = format!("{file}#{}", call.0);
    assert!(
        facts
            .calls
            .iter()
            .any(|c| c.from == want_from && c.callee == call.1),
        "{id}: calls {:?}",
        facts.calls
    );
}

#[test]
fn extracts_csharp() {
    check(
        "csharp",
        "sample.cs",
        Some("Greeter"),
        [("Helper", 7), ("Run", 9)],
        "System.Collections",
        ("Greeter.Run", "Helper"),
    );
}
#[test]
fn extracts_typescript() {
    check(
        "typescript",
        "sample.ts",
        Some("Greeter"),
        [("helper", 5), ("run", 9)],
        "./dep",
        ("run", "helper"),
    );
}
#[test]
fn extracts_tsx() {
    check(
        "tsx",
        "sample.tsx",
        Some("Greeter"),
        [("helper", 5), ("run", 9)],
        "./dep",
        ("run", "helper"),
    );
}
#[test]
fn extracts_javascript() {
    check(
        "javascript",
        "sample.js",
        Some("Greeter"),
        [("helper", 5), ("run", 9)],
        "./dep",
        ("run", "helper"),
    );
}
#[test]
fn extracts_python() {
    check(
        "python",
        "sample.py",
        Some("Greeter"),
        [("helper", 8), ("run", 12)],
        "os",
        ("run", "helper"),
    );
}
#[test]
fn extracts_java() {
    check(
        "java",
        "Sample.java",
        Some("Greeter"),
        [("helper", 4), ("run", 6)],
        "java.util.List",
        ("Greeter.run", "helper"),
    );
}
#[test]
fn extracts_rust() {
    check(
        "rust",
        "sample.rs",
        Some("Greeter"),
        [("helper", 5), ("run", 9)],
        "std::collections::HashMap",
        ("run", "helper"),
    );
}
#[test]
fn extracts_go() {
    check(
        "go",
        "sample.go",
        Some("Greeter"),
        [("helper", 7), ("run", 11)],
        "fmt",
        ("run", "helper"),
    );
    let facts = extract(spec("go"), "sample.go", &fixture("go", "sample.go")).unwrap();
    let c = facts.calls.iter().find(|c| c.callee == "Println").unwrap();
    assert_eq!(c.receiver.as_deref(), Some("fmt"));
}
#[test]
fn extracts_kotlin() {
    check(
        "kotlin",
        "sample.kt",
        Some("Greeter"),
        [("helper", 5), ("run", 9)],
        "kotlin.collections.List",
        ("run", "helper"),
    );
}
#[test]
fn extracts_php() {
    check(
        "php",
        "sample.php",
        Some("Greeter"),
        [("helper", 6), ("run", 10)],
        "Demo\\Dep",
        ("run", "helper"),
    );
}
#[test]
fn extracts_ruby() {
    check(
        "ruby",
        "sample.rb",
        Some("Greeter"),
        [("helper", 6), ("run", 10)],
        "set",
        ("run", "helper"),
    );
}
#[test]
fn extracts_c() {
    check(
        "c",
        "sample.c",
        Some("Greeter"),
        [("helper", 5), ("run", 9)],
        "stdio.h",
        ("run", "helper"),
    );
}
#[test]
fn extracts_cpp() {
    check(
        "cpp",
        "sample.cpp",
        Some("Greeter"),
        [("helper", 5), ("run", 9)],
        "vector",
        ("run", "helper"),
    );
}
#[test]
fn extracts_swift() {
    check(
        "swift",
        "sample.swift",
        Some("Greeter"),
        [("helper", 5), ("run", 9)],
        "Foundation",
        ("run", "helper"),
    );
}
#[test]
fn extracts_scala() {
    check(
        "scala",
        "Sample.scala",
        Some("Greeter"),
        [("helper", 6), ("run", 8)],
        "scala.collection.mutable",
        ("Fns.run", "helper"),
    );
}
#[test]
fn extracts_bash() {
    check(
        "bash",
        "sample.sh",
        None,
        [("helper", 4), ("run", 8)],
        "./lib.sh",
        ("run", "helper"),
    );
}

#[test]
fn python_method_gets_container_and_method_kind() {
    let src = b"class A:\n    def m(self):\n        self.n()\n";
    let f = extract(spec("python"), "a.py", src).unwrap();
    let m = f.symbols.iter().find(|s| s.name == "m").unwrap();
    assert_eq!(
        (m.kind.as_str(), m.container.as_deref(), m.id.as_str()),
        ("method", Some("A"), "a.py#A.m")
    );
    assert_eq!(f.calls[0].receiver.as_deref(), Some("self"));
    assert_eq!(f.calls[0].from, "a.py#A.m");
}

#[test]
fn rust_impl_method_gets_type_container() {
    let src = b"struct Svc;\nimpl Svc {\n    fn get(&self) {\n        self.x();\n    }\n}\nimpl<T> Repo<T> {\n    fn find() {}\n}\nimpl Display for Svc {\n    fn fmt(&self) {}\n}\n";
    let f = extract(spec("rust"), "a.rs", src).unwrap();
    let find = |name: &str| {
        f.symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no {name}: {:?}", f.symbols))
    };
    let get = find("get");
    assert_eq!(
        (get.kind.as_str(), get.container.as_deref(), get.id.as_str()),
        ("method", Some("Svc"), "a.rs#Svc.get")
    );
    assert_eq!(find("find").container.as_deref(), Some("Repo"));
    assert_eq!(find("fmt").id, "a.rs#Svc.fmt");
    assert!(
        f.symbols.iter().all(|s| s.kind != "impl"),
        "{:?}",
        f.symbols
    );
    assert_eq!(f.calls[0].from, "a.rs#Svc.get");
}

#[test]
fn go_receiver_method_gets_type_container() {
    let src = b"package p\n\ntype G struct{}\n\nfunc (g *G) Run() {\n\thelper()\n}\n\nfunc (g G) Stop() {}\n\nfunc helper() {}\n";
    let f = extract(spec("go"), "a.go", src).unwrap();
    let find = |name: &str| {
        f.symbols
            .iter()
            .find(|s| s.name == name)
            .unwrap_or_else(|| panic!("no {name}: {:?}", f.symbols))
    };
    let run = find("Run");
    assert_eq!(
        (run.kind.as_str(), run.container.as_deref(), run.id.as_str()),
        ("method", Some("G"), "a.go#G.Run")
    );
    assert_eq!(find("Stop").id, "a.go#G.Stop");
    assert_eq!(find("helper").container, None);
    assert!(
        f.calls
            .iter()
            .any(|c| c.from == "a.go#G.Run" && c.callee == "helper"),
        "{:?}",
        f.calls
    );
}

#[test]
fn csharp_object_creation_is_a_ref() {
    let src = b"class A { void M() { var g = new Greeter(); } }";
    let f = extract(spec("csharp"), "A.cs", src).unwrap();
    assert!(
        f.refs.iter().any(|r| r.name == "Greeter" && r.line == 1),
        "{:?}",
        f.refs
    );
}

#[test]
fn skips_file_over_1mb() {
    let big = vec![b' '; (1 << 20) + 1];
    assert_eq!(
        extract(spec("csharp"), "Big.cs", &big).unwrap_err(),
        SkipReason::TooLarge
    );
    let ok = vec![b' '; 1 << 20];
    assert!(extract(spec("csharp"), "Ok.cs", &ok).is_ok());
}

#[test]
fn skips_non_utf8() {
    assert_eq!(
        extract(spec("csharp"), "B.cs", &[b'c', 0xff, 0xfe, b'x']).unwrap_err(),
        SkipReason::NotUtf8
    );
}

#[test]
fn broken_syntax_still_returns_partial_facts_or_skip() {
    let src = b"public class Ok { public int A() { return 1; } } public class Broken { void (( {{ ";
    match extract(spec("csharp"), "Broken.cs", src) {
        Ok(f) => assert!(f.symbols.iter().any(|s| s.name == "Ok")),
        Err(e) => assert_eq!(e, SkipReason::ParseFailed),
    }
    for l in all() {
        let _ = extract(l, "x", b"}{ ((( class def fn \x00 \"unterminated");
    }
}
