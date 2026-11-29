//! New test (no TS counterpart): the Rust types keep the JSON shape of engine/types.ts
use ctxhub_core::format::{fields, is_valid_index, IndexJson, FORMAT_VERSION};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn full_index() -> Value {
    let loc = json!({"file": "A.cs", "line": 3, "end_line": 9});
    json!({
        "engine_version": "0.1.0", "repo": "his", "branch": "main", "commit": "abc", "ancestors": ["p1"],
        "indexed_at": "2026-11-27T00:00:00Z", "conventions": "his-server", "files": ["A.cs"],
        "features": [{"code": "M02F00720", "module": "M02", "name": "n", "files": ["A.cs"]}],
        "endpoints": [{"verb": "POST", "route": "/a", "controller": "C", "method": "M", "sends": "Cmd", "feature": "M02F00720", "loc": loc}],
        "handlers": [{"request": "Cmd", "handler": "H", "kind": "command", "feature": "M02F00720", "loc": loc, "body": "b"}],
        "services": [{"interface": "I", "class": "S", "deps": ["d"], "methods": ["m"], "module": "M02", "feature": "M02F00720", "loc": loc}],
        "entities": [{"table": "T", "module": "M02", "props": [{"name": "Id", "type": "int"}], "loc": loc}],
        "migrations": [{"date": "20260101", "feature": "M02F00720", "module": "M02", "name": "m", "statements": ["x"], "loc": loc}],
        "reports": [{"code": "R04R90001", "file": "r.repx"}],
        "tests": [{"file": "T.cs", "module": "M02", "feature": "M02F00720"}],
        "symbols": [{"id": "A.cs#C.M", "kind": "method", "name": "M", "container": "C", "signature": "void M()", "body": "{}",
            "attributes": ["HttpPost"], "attr_args": {"Route": "a"}, "feature": "M02F00720", "module": "M02", "loc": loc}],
        "calls": [{"from": "a", "to": "b", "resolution": "by-name"}],
        "commits": [{"hash": "h", "date": "d", "author": "a", "message": "m", "features": ["M02F00720"], "jira": ["HIS-1"], "files": ["A.cs"]}],
        "docs": [{"file": "d.md", "heading": "h", "text": "t", "features": [], "loc": {"file": "d.md", "line": 1}}],
        "warnings": [{"file": "A.cs", "reason": "r"}],
        "graph": {
            "files": [{"path": "A.cs", "language": "csharp", "hash": "x"}],
            "symbols": [{"id": "s", "kind": "method", "name": "M", "qualified": "C.M", "file": "A.cs", "line": 1, "end_line": 2, "summary": "s", "module": "M02"}],
            "edges": [{"src": "a", "dst": "b", "kind": "calls", "confidence": "high", "reason": "same-class"}],
            "routes": [{"verb": "GET", "path": "/", "handler": "h", "framework": "aspnet"}],
            "entities": [{"id": "e", "name": "E", "table": "T", "file": "A.cs", "line": 1}],
            "flows": [{"id": "f", "label": "l", "entry": "a", "terminal": "b", "kind": "http", "steps": ["a", "b"]}],
            "unresolved": [{"symbol": "s", "cause": "dynamic", "count": 2}],
            "contracts": [{"role": "provider", "verb": "GET", "path": "/", "symbol": "s"}]
        },
        "discovery_graph": {
            "version": 1, "producer": "ctxhub-louvain", "hub_threshold": 3,
            "nodes": [{"id": "n", "label": "N", "file": "A.cs", "line": 1, "kind": "code", "community": 0, "degree": 1}],
            "edges": [{"src": "n", "dst": "m", "relation": "calls", "confidence": "EXTRACTED", "weight": 1.5}],
            "communities": [{"id": 0, "label": "c", "cohesion": 0.5, "node_count": 1, "top_nodes": ["n"]}]
        }
    })
}

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            collect(&p, out);
        } else if p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("index") && (n.contains(".json")))
        {
            out.push(p);
        }
    }
}

fn roundtrip(v: Value) {
    let typed: IndexJson = serde_json::from_value(v.clone()).unwrap();
    let back = serde_json::to_value(&typed).unwrap();
    assert_eq!(back, v);
}

#[test]
fn index_json_roundtrips_fixture() {
    roundtrip(full_index());
    let mut files = vec![];
    collect(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures"),
        &mut files,
    );
    for f in files
        .into_iter()
        .filter(|f| f.extension().is_some_and(|e| e == "json"))
    {
        roundtrip(serde_json::from_str(&std::fs::read_to_string(f).unwrap()).unwrap());
    }
}

#[test]
fn validator_and_field_table() {
    assert_eq!(FORMAT_VERSION, "1");
    assert!(is_valid_index(&full_index()));
    let mut v = full_index();
    v.as_object_mut().unwrap().remove("repo");
    assert!(!is_valid_index(&v));
    assert!(is_valid_index(
        &json!({"engine_version": "1", "repo": "r", "branch": "", "commit": "", "ancestors": []})
    ));
    assert!(!is_valid_index(
        &json!({"engine_version": "1", "repo": "r", "branch": "main", "commit": "", "ancestors": []})
    ));
    let mut v = full_index();
    v["symbols"][0].as_object_mut().unwrap().remove("loc");
    assert!(!is_valid_index(&v));
    let names: Vec<&str> = fields().iter().map(|(k, _)| *k).collect();
    assert_eq!(
        names,
        [
            "index",
            "work-note",
            "session-note",
            "knowledge",
            "repo",
            "document"
        ]
    );
    let index = fields().iter().find(|(k, _)| *k == "index").unwrap().1;
    assert!(index
        .iter()
        .any(|f| f.name == "engine_version" && f.required));
    assert!(index.iter().any(|f| f.name == "files" && !f.required));
}
