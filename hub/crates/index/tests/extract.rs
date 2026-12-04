//! Port of tests/engine-extract.test.ts
use ctxhub_core::config::{load_repo_config, CtxhubConfig};
use ctxhub_index::conventions::{
    extract_endpoints, extract_entities, extract_handlers, extract_migration, extract_report,
    extract_services, extract_test,
};
use ctxhub_index::csharp::parse_csharp;
use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/mini-his")
}

fn cfg() -> CtxhubConfig {
    load_repo_config(&fixture()).unwrap()
}

fn read(rel: &str) -> String {
    let p = fixture().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

const CONTROLLER: &str = "HIS.API/Controllers/M02/M02F00720Controller.cs";
const COMMANDS: &str = "HIS.Server/Features/Command/M02/M02F00720Commands.cs";
const SERVICE: &str = "HIS.Server/Service/M02/M02F00720Service.cs";
const ENTITY: &str = "HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs";
const MIGRATION: &str = "Migrations/20260617_M02_AddFrequencyToPrescription.sql";

fn parse(rel: &str) -> ctxhub_index::csharp::CsFile {
    parse_csharp(rel, &read(rel))
}

#[test]
fn endpoint_post_cuprescription_sends_the_command() {
    let cfg = cfg();
    let f = parse(CONTROLLER);
    let eps = extract_endpoints(CONTROLLER, &f.symbols, &f.raw_calls, &cfg);
    assert_eq!(eps.len(), 2);
    assert_eq!(eps[1].verb, "GET");
    assert_eq!(eps[1].route, "api/M02F00720/GetPrescription");
    assert_eq!(
        eps[1].sends.as_deref(),
        Some("M02F00720Commands.GetPrescription")
    );
    assert_eq!(eps[0].verb, "POST");
    assert_eq!(eps[0].route, "api/M02F00720/CUPrescription");
    assert_eq!(eps[0].controller, "M02F00720Controller");
    assert_eq!(eps[0].method, "CUPrescription");
    assert_eq!(
        eps[0].sends.as_deref(),
        Some("M02F00720Commands.CUPrescription")
    );
    assert_eq!(eps[0].feature, ""); // the feature comes from the cluster of the file, set when the index is assembled (tests/features.rs)
    assert_eq!(eps[0].loc.file, CONTROLLER);
    assert_eq!(eps[0].loc.line, 18);
    assert!(eps[0].loc.end_line.is_some());
}

#[test]
fn endpoint_file_outside_controllers_yields_nothing() {
    let f = parse(CONTROLLER);
    assert!(extract_endpoints(
        "HIS.Server/Other/M02F00720Controller.cs",
        &f.symbols,
        &f.raw_calls,
        &cfg()
    )
    .is_empty());
}

#[test]
fn endpoint_route_joining_verbs_qualified_attributes_no_http_attribute() {
    let src = r#"
[Route("api/[controller]")]
public class M05F00001Controller : ControllerBase {
  [Microsoft.AspNetCore.Mvc.HttpGetAttribute]
  public IActionResult List() { return Ok(); }
  [HttpDelete("/v2/remove")]
  public IActionResult Remove() { return Ok(); }
  [HttpPut("~/root/put")]
  public IActionResult Put() { return Ok(); }
  public IActionResult Helper() { return Ok(); }
}"#;
    let file = "HIS.API/Controllers/M05/M05F00001Controller.cs";
    let f = parse_csharp(file, src);
    let eps = extract_endpoints(file, &f.symbols, &f.raw_calls, &cfg());
    let got: Vec<(&str, &str, &str)> = eps
        .iter()
        .map(|e| (e.verb.as_str(), e.route.as_str(), e.method.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("GET", "api/M05F00001", "List"),
            ("DELETE", "v2/remove", "Remove"),
            ("PUT", "root/put", "Put")
        ]
    );
    assert!(eps[0].sends.is_none());
}

#[test]
fn endpoint_controller_without_a_feature_code_in_its_file_name_is_extracted_too() {
    let src =
        r#"[Route("api/x")] public class XController { [HttpGet] public int A() { return 1; } }"#;
    let file = "HIS.API/Controllers/XController.cs";
    let f = parse_csharp(file, src);
    // no file name pattern gates extraction any more
    let eps = extract_endpoints(file, &f.symbols, &f.raw_calls, &cfg());
    assert_eq!(
        eps.iter().map(|e| e.route.as_str()).collect::<Vec<_>>(),
        ["api/x"]
    );
}

#[test]
fn handlers_requests_paired_with_their_handle_bodies() {
    let cfg = cfg();
    let f = parse(COMMANDS);
    let hs = extract_handlers(COMMANDS, &f.symbols, &cfg);
    assert_eq!(
        hs.iter().map(|h| h.request.as_str()).collect::<Vec<_>>(),
        vec!["CUPrescription", "GetPrescription"]
    );
    assert_eq!(hs[0].request, "CUPrescription");
    assert_eq!(hs[0].handler, "CUPrescriptionHandler");
    assert_eq!(hs[0].kind, "command");
    assert_eq!(hs[0].feature, ""); // the feature comes from the cluster of the file, set when the index is assembled (tests/features.rs)
    let body = hs[0].body.as_deref().unwrap();
    assert!(body.contains("_service.Save"));
    assert!(!body.is_empty());
    assert!(extract_handlers("HIS.Server/Other/M02F00720Commands.cs", &f.symbols, &cfg).is_empty());
}

#[test]
fn handlers_features_query_is_a_query() {
    let file = "HIS.Server/Features/Query/M02/M02F00730Queries.cs";
    let src = "public static class M02F00730Queries {
    public record Find(long Id);
    public class FindHandler { public int Handle(Find q) { return 1; } }
  }";
    let f = parse_csharp(file, src);
    let hs = extract_handlers(file, &f.symbols, &cfg());
    assert_eq!(hs.len(), 1);
    assert_eq!(hs[0].request, "Find");
    assert_eq!(hs[0].handler, "FindHandler");
    assert_eq!(hs[0].kind, "query");
    assert_eq!(hs[0].feature, ""); // the feature comes from the cluster of the file, set when the index is assembled (tests/features.rs)
}

#[test]
fn service_interface_deps_public_methods_module() {
    let cfg = cfg();
    let f = parse(SERVICE);
    let svcs = extract_services(SERVICE, &f.symbols, &cfg);
    assert_eq!(svcs.len(), 1);
    assert_eq!(svcs[0].class, "M02F00720Service");
    assert_eq!(svcs[0].interface.as_deref(), Some("IM02F00720Service"));
    assert_eq!(svcs[0].deps, vec!["HIS_DBContext"]);
    assert_eq!(svcs[0].methods, vec!["Save"]);
    assert_eq!(svcs[0].module, "M02");
    assert_eq!(svcs[0].feature, None); // the feature comes from the cluster of the file, set when the index is assembled (tests/features.rs)
    assert!(extract_services("HIS.Server/Other/M02F00720Service.cs", &f.symbols, &cfg).is_empty());
}

#[test]
fn service_generic_deps_and_several_constructor_parameters() {
    let file = "HIS.Server/Service/M03/M03F00001Service.cs";
    let src = "public class M03F00001Service : BaseService, IM03F00001Service {
    public M03F00001Service(HIS_DBContext db, ILogger<M03F00001Service> log, Dictionary<string, int> map = null) { }
    public void A() { }
    private void B() { }
  }";
    let f = parse_csharp(file, src);
    let svcs = extract_services(file, &f.symbols, &cfg());
    assert_eq!(
        svcs[0].deps,
        vec![
            "HIS_DBContext",
            "ILogger<M03F00001Service>",
            "Dictionary<string, int>"
        ]
    );
    assert_eq!(svcs[0].interface.as_deref(), Some("IM03F00001Service"));
    assert_eq!(svcs[0].methods, vec!["A"]);
}

#[test]
fn entity_table_and_public_props() {
    let cfg = cfg();
    let f = parse(ENTITY);
    let es = extract_entities(ENTITY, &f.symbols, &cfg);
    assert_eq!(es[0].table, "M02_Prescription");
    assert_eq!(es[0].module, "M02");
    let props: Vec<(&str, &str)> = es[0]
        .props
        .iter()
        .map(|p| (p.name.as_str(), p.ty.as_str()))
        .collect();
    assert!(props.contains(&("Frequency", "string?")));
    assert!(props.contains(&("PrescriptionID", "long")));
    assert!(extract_entities("HIS.Core/Other/M02_Prescription.cs", &f.symbols, &cfg).is_empty());
}

#[test]
fn migration_date_module_statements() {
    let m = extract_migration(MIGRATION, &read(MIGRATION), &cfg());
    assert_eq!(m.date, "20260617");
    assert_eq!(m.module.as_deref(), Some("M02"));
    assert!(m.feature.is_none());
    assert_eq!(m.name, "M02_AddFrequencyToPrescription");
    assert!(m.statements[0].starts_with("ALTER TABLE"));
    assert_eq!(m.statements.len(), 1);
    assert_eq!(
        (m.loc.file.as_str(), m.loc.line, m.loc.end_line),
        (MIGRATION, 1, None)
    );
}

#[test]
fn migration_module_statements_200_char_cut() {
    let file = "Migrations/20260701_M02F00720_Seed.sql";
    let long = format!("insert into T values ('{}')", "x".repeat(300));
    let m = extract_migration(
        file,
        &format!("  create table T (id int);\nGO\n{long}\nselect 1;\n"),
        &cfg(),
    );
    assert_eq!(m.feature, None); // the feature comes from the cluster of the file, set when the index is assembled (tests/features.rs)
                                 // the module is the short token after the date (`M02` of `20260617_M02_...`), not cut out of a feature code
    assert_eq!(m.module, None);
    assert_eq!(m.statements.len(), 2);
    assert_eq!(m.statements[0], "create table T (id int);");
    assert_eq!(m.statements[1].chars().count(), 200);
}

#[test]
fn report_and_test_file() {
    let cfg = cfg();
    let r = extract_report("REPORT/R04R90001.repx");
    assert_eq!(
        (r.code.as_str(), r.file.as_str()),
        ("R04R90001", "REPORT/R04R90001.repx")
    );
    let t = extract_test("HIS.Tests/M02/PrescriptionTests.cs", &cfg);
    assert_eq!(
        (t.file.as_str(), t.module.as_str(), t.feature.as_deref()),
        ("HIS.Tests/M02/PrescriptionTests.cs", "M02", None)
    );
    // a test file joins the feature it links to when the index is assembled, not by its name
    assert_eq!(
        extract_test("HIS.Tests/M02/M02F00720Tests.cs", &cfg).feature,
        None
    );
}
