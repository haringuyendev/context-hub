mod hubtest;

use flate2::{write::GzEncoder, Compression};
use serde_json::{json, Value};
use std::{fs, path::Path};

fn write_index(path: &Path, graph: Value) {
    let mut encoder = GzEncoder::new(fs::File::create(path).unwrap(), Compression::fast());
    serde_json::to_writer(
        &mut encoder,
        &json!({
            "engine_version": "test", "repo": "sample", "branch": "main", "commit": "snapshot",
            "discovery_graph": graph
        }),
    )
    .unwrap();
    encoder.finish().unwrap();
}

fn fixture(path: &Path) {
    write_index(
        path,
        json!({
            "version": 1, "producer": "graphify-v1", "hub_threshold": 20,
            "nodes": [
                {"id":"a","label":"Entry","file":"src/entry.rs","line":10,"community":0},
                {"id":"b","label":"Store","file":"src/store.rs","line":20,"community":1},
                {"id":"c","label":"Store","file":"tests/store.rs","line":30,"community":1},
                {"id":"d","label":"Relay","community":1},
                {"id":"e","label":"</script><script>globalThis.injected=1</script>","community":2}
            ],
            "edges": [
                {"src":"a","dst":"d","relation":"calls"},
                {"src":"d","dst":"b","relation":"calls"},
                {"src":"a","dst":"b","relation":"invokes","confidence":"INFERRED"},
                {"src":"b","dst":"c","relation":"tests"},
                {"src":"c","dst":"d","relation":"calls"},
                {"src":"d","dst":"c","relation":"uses"}
            ],
            "communities": [
                {"id":0,"label":"API","cohesion":1,"node_count":1},
                {"id":1,"label":"Persistence","cohesion":1,"node_count":3},
                {"id":2,"label":"Isolated","cohesion":0,"node_count":1}
            ]
        }),
    );
}

fn graph(index: &Path, args: &[&str]) -> hubtest::Out {
    let mut argv = vec!["index", "graph"];
    argv.extend_from_slice(args);
    argv.extend(["--index", index.to_str().unwrap()]);
    hubtest::ctxhub(&argv, None, &[])
}

#[test]
fn path_uses_the_shortest_directed_route_and_keeps_edge_evidence() {
    let tmp = tempfile::tempdir().unwrap();
    let index = tmp.path().join("index.json.gz");
    fixture(&index);

    let path = graph(&index, &["path", "--from", "Entry", "--to", "b"]);
    assert_eq!(path.code, 0, "{}", path.stderr);
    assert!(path.stdout.contains("1 hop"));
    assert!(path.stdout.contains("invokes · INFERRED"));
    assert!(path.stdout.contains("src/store.rs:20"));
    assert!(!path.stdout.contains("Relay"));

    let reverse = graph(&index, &["path", "--from", "b", "--to", "a"]);
    assert_eq!(reverse.code, 1);
    assert!(reverse.stderr.contains("no path"));
    let weak = graph(
        &index,
        &["path", "--from", "b", "--to", "a", "--undirected"],
    );
    assert_eq!(weak.code, 0, "{}", weak.stderr);
    assert!(weak.stdout.contains("<-- invokes"));

    let isolated = graph(&index, &["path", "--from", "d", "--to", "e"]);
    assert_eq!(isolated.code, 1);
    assert!(isolated.stderr.contains("no path"));
    let same = graph(&index, &["path", "--from", "a", "--to", "a"]);
    assert_eq!(same.code, 0);
    assert!(same.stdout.contains("0 hops"));
}

#[test]
fn explain_rejects_ambiguous_names_and_reports_both_edge_directions() {
    let tmp = tempfile::tempdir().unwrap();
    let index = tmp.path().join("index.json.gz");
    fixture(&index);

    let ambiguous = graph(&index, &["explain", "--symbol", "Store"]);
    assert_eq!(ambiguous.code, 1);
    assert!(ambiguous.stderr.contains("ambiguous"));
    assert!(ambiguous.stderr.contains("src/store.rs:20"));
    assert!(ambiguous.stderr.contains("tests/store.rs:30"));

    let exact = graph(&index, &["explain", "--symbol", "b"]);
    assert_eq!(exact.code, 0);
    assert!(exact.stdout.contains("Persistence"));
    assert!(exact.stdout.contains("<-- invokes"));
    assert!(exact.stdout.contains("--> tests"));
}

#[test]
fn export_is_self_contained_literal_and_cannot_replace_an_existing_file() {
    let tmp = tempfile::tempdir().unwrap();
    let index = tmp.path().join("index.json.gz");
    let html = tmp.path().join("graph.html");
    fixture(&index);
    let original = fs::read(&index).unwrap();

    let export = graph(&index, &["export", "--out", html.to_str().unwrap()]);
    assert_eq!(export.code, 0, "{}", export.stderr);
    let page = fs::read_to_string(&html).unwrap();
    assert!(page.contains(r#"id="graph-data""#));
    assert!(page.contains(r"\u003c/script>"));
    assert!(!page.contains("<script>globalThis.injected"));
    assert!(!page.contains("<script src="));
    assert_eq!(fs::read(&index).unwrap(), original);
    assert_eq!(
        graph(&index, &["export", "--out", html.to_str().unwrap()]).code,
        1
    );
    assert_eq!(fs::read_to_string(&html).unwrap(), page);
    assert_eq!(
        graph(&index, &["export", "--out", index.to_str().unwrap()]).code,
        1
    );
    assert_eq!(fs::read(&index).unwrap(), original);

    let report = graph(&index, &["report"]);
    assert_eq!(report.code, 0);
    assert!(report.stdout.contains("snapshot"));
    assert!(report.stdout.contains("Persistence"));
    assert!(report.stdout.contains("Most connected symbols"));
    assert!(report.stdout.contains("Cross-community relationships"));
}

#[test]
fn missing_discovery_graph_suggests_reindexing() {
    let tmp = tempfile::tempdir().unwrap();
    let index = tmp.path().join("index.json.gz");
    write_index(&index, Value::Null);
    let report = graph(&index, &["report"]);
    assert_eq!(report.code, 1);
    assert!(report.stderr.contains("run ctxhub index run"));
}

#[test]
fn graphify_import_preserves_original_direction_for_path_queries() {
    let tmp = tempfile::tempdir().unwrap();
    let index = tmp.path().join("index.json.gz");
    let raw = json!({
        "directed": false,
        "nodes": [{"id":"caller"},{"id":"callee"}],
        "links": [{
            "source":"callee","target":"caller","_src":"caller","_tgt":"callee",
            "relation":"calls","confidence":"EXTRACTED"
        }]
    });
    let normalized = ctxhub_index::discovery::normalize_graphify_json(&raw).unwrap();
    write_index(&index, serde_json::to_value(normalized).unwrap());
    let result = graph(&index, &["path", "--from", "caller", "--to", "callee"]);
    assert_eq!(result.code, 0, "{}", result.stderr);
    assert!(result.stdout.contains("calls · EXTRACTED"));
}

#[test]
fn export_force_replaces_an_earlier_export_but_never_the_index() {
    let tmp = tempfile::tempdir().unwrap();
    let index = tmp.path().join("index.json.gz");
    let html = tmp.path().join("graph.html");
    fixture(&index);
    let original = fs::read(&index).unwrap();
    fs::write(&html, "old export").unwrap();

    let forced = graph(&index, &["export", "--force"]);
    assert_eq!(forced.code, 0, "{}", forced.stderr);
    assert!(fs::read_to_string(&html)
        .unwrap()
        .contains(r#"id="graph-data""#));

    let onto_index = graph(
        &index,
        &["export", "--force", "--out", index.to_str().unwrap()],
    );
    assert_eq!(onto_index.code, 1);
    assert!(onto_index.stderr.contains("index"), "{}", onto_index.stderr);
    assert_eq!(fs::read(&index).unwrap(), original);
}

#[test]
fn report_keeps_names_readable_and_ranks_links_between_communities() {
    let tmp = tempfile::tempdir().unwrap();
    let index = tmp.path().join("index.json.gz");
    fixture(&index);

    let report = graph(&index, &["report"]);
    assert_eq!(report.code, 0, "{}", report.stderr);
    let out = report.stdout;
    assert!(out.contains("src/store.rs:20"), "{out}");
    assert!(!out.contains(r"\."), "{out}");
    assert!(
        out.contains("`API` → `Persistence` · 2 relationships"),
        "{out}"
    );
}

#[test]
fn report_code_spans_survive_backticks_in_names() {
    let tmp = tempfile::tempdir().unwrap();
    let index = tmp.path().join("index.json.gz");
    write_index(
        &index,
        json!({
            "version": 1, "producer": "graphify-v1", "hub_threshold": 20,
            "nodes": [
                {"id":"x","label":"run `cmd`","community":0},
                {"id":"y","label":"y","community":0}
            ],
            "edges": [{"src":"x","dst":"y","relation":"calls"}],
            "communities": [{"id":0,"label":"A","cohesion":1,"node_count":2}]
        }),
    );
    let report = graph(&index, &["report"]);
    assert_eq!(report.code, 0, "{}", report.stderr);
    assert!(
        report.stdout.contains("`` run `cmd` [id: x] ``"),
        "{}",
        report.stdout
    );
}
