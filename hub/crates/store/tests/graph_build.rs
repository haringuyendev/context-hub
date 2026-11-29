//! Port of tests/engine-graph-build.test.ts, the store side: what an index with and without the graph field becomes in the unified
//! graph. The build, incremental-rebuild and secret-redaction cases are the index crate's (tests/build.rs, graph_*.rs).
mod common;

use common::{count, ingest, mini_his, mini_ts, store_with_projects, strings, submission};
use ctxhub_store::ingest::ingest_index;

const CONTROLLER: &str = "HIS.API/Controllers/M02/M02F00720Controller.cs";
const SAVE: &str = "HIS.Server/Service/M02/M02F00720Service.cs#M02F00720Service.Save";

#[test]
fn mini_his_flow_ends_at_the_entity_through_the_mediatr_hop() {
    let s = store_with_projects(&[(1, "his")]);
    ingest(&s, 1, &mini_his());
    let handler = format!("{CONTROLLER}#M02F00720Controller.CUPrescription");
    let flow = strings(
        &s,
        &format!("SELECT json_extract(attrs, '$.terminal') FROM node WHERE kind = 'flow' AND json_extract(attrs, '$.entry') = '{handler}' AND json_extract(attrs, '$.kind') = 'data'"),
    );
    assert_eq!(flow, [SAVE]);
    // the terminal step writes M02_Prescription
    let writes = strings(
        &s,
        "SELECT a.key FROM edge e JOIN node a ON a.id = e.src JOIN node b ON b.id = e.dst
         WHERE e.kind = 'uses_entity' AND b.kind = 'entity' AND b.name = 'M02_Prescription'",
    );
    assert!(writes.contains(&SAVE.to_string()), "{writes:?}");
    // the flow's step edges keep their order and end at the terminal symbol
    let steps = strings(
        &s,
        &format!(
            "SELECT b.key FROM edge e JOIN node f ON f.id = e.src JOIN node b ON b.id = e.dst
             WHERE e.kind = 'step' AND f.kind = 'flow' AND json_extract(f.attrs, '$.entry') = '{handler}' AND json_extract(f.attrs, '$.kind') = 'data'
             ORDER BY e.weight"
        ),
    );
    assert_eq!(steps.first(), Some(&handler));
    assert_eq!(steps.last().map(String::as_str), Some(SAVE));
}

#[test]
fn mini_ts_graph_becomes_typescript_nodes() {
    let s = store_with_projects(&[(1, "p")]);
    ingest(&s, 1, &mini_ts());
    assert!(
        count(
            &s,
            "SELECT count(*) FROM node WHERE kind = 'file' AND lang = 'typescript'"
        ) >= 6
    );
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node WHERE kind = 'symbol' AND name = 'OrderService'"
        ),
        1
    );
    assert!(count(&s, "SELECT count(*) FROM node WHERE kind = 'route'") > 0);
    assert!(count(&s, "SELECT count(*) FROM edge WHERE kind = 'calls'") > 0);
    assert!(count(&s, "SELECT count(*) FROM node WHERE kind = 'contract' AND json_extract(attrs, '$.role') = 'consumer'") > 0);
}

#[test]
fn an_index_without_the_graph_field_still_ingests() {
    let s = store_with_projects(&[(1, "his")]);
    let mut old = mini_his();
    let json = serde_json::to_value(&old).unwrap();
    assert!(json.get("graph").is_some());
    old.graph = None;
    assert!(serde_json::to_value(&old).unwrap().get("graph").is_none());
    let id = submission(&s, 1, &old);
    let report = ingest_index(&s, 1, id, &old).unwrap();
    assert!(report.nodes > 0);
    assert_eq!(
        count(
            &s,
            "SELECT count(*) FROM node WHERE kind IN ('route', 'flow', 'contract')"
        ),
        0
    );
}
