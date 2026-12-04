//! Features of a whole index: clusters of the code graph for any language, and every record on the feature of its file.
//! No feature pattern is configured in any fixture.
mod common;

use common::{commit_all, copy_dir, fixtures, init_repo};
use ctxhub_core::format::IndexJson;
use ctxhub_index::build::{build_index, BuildOptions};
use std::path::Path;

fn index_of(fixture: &str) -> (tempfile::TempDir, IndexJson) {
    let dir = tempfile::tempdir().unwrap();
    copy_dir(&fixtures().join(fixture), dir.path());
    init_repo(dir.path(), "main");
    commit_all(dir.path(), "chore: import");
    let index = build(dir.path());
    (dir, index)
}

fn build(root: &Path) -> IndexJson {
    common::clear_workdir();
    build_index(&BuildOptions {
        repo: root.to_path_buf(),
        full: true,
        graph_json: None,
    })
    .unwrap()
}

fn codes(index: &IndexJson) -> Vec<&str> {
    index.features.iter().map(|f| f.code.as_str()).collect()
}

#[test]
fn his_server_files_named_by_one_code_form_that_feature_and_every_record_carries_it() {
    let (_dir, index) = index_of("mini-his");
    // a controller alone is still the feature its file name codes
    assert_eq!(
        codes(&index),
        ["IAMF40030", "M02F00720"],
        "{:?}",
        index.features
    );
    let f = &index.features[1];
    assert_eq!(f.module, "m02");
    // the name comes from the catalog table row whose cell is the code
    assert_eq!(
        f.name.as_deref(),
        Some("Chỉ định thuốc, dịch truyền, y lệnh")
    );
    for file in [
        "HIS.API/Controllers/M02/M02F00720Controller.cs",
        "HIS.Server/Service/M02/M02F00720Service.cs",
        "HIS.Server/Features/Command/M02/M02F00720Commands.cs",
    ] {
        assert!(
            f.files.iter().any(|x| x == file),
            "{file} not in {:?}",
            f.files
        );
    }
    let in_feature = |file: &str| f.files.iter().any(|x| x == file);
    for e in &index.endpoints {
        let want = if in_feature(&e.loc.file) {
            "M02F00720"
        } else {
            "IAMF40030"
        };
        assert_eq!(e.feature, want, "{e:?}");
    }
    assert!(index.endpoints.iter().any(|e| e.feature == "M02F00720"));
    for h in &index.handlers {
        assert_eq!(in_feature(&h.loc.file), h.feature == "M02F00720", "{h:?}");
    }
    for s in &index.services {
        assert_eq!(
            in_feature(&s.loc.file),
            s.feature.as_deref() == Some("M02F00720"),
            "{s:?}"
        );
    }
    for s in &index.symbols {
        assert_eq!(
            in_feature(&s.loc.file),
            s.feature.as_deref() == Some("M02F00720"),
            "{s:?}"
        );
    }
    assert!(
        index
            .commits
            .iter()
            .all(|c| c.features.contains(&"M02F00720".to_string())),
        "{:?}",
        index.commits
    );
    // the test of M02 sits in no code folder of its own: it joins the feature its folder is named by
    assert!(
        f.files
            .iter()
            .any(|x| x == "HIS.Tests/M02/PrescriptionTests.cs"),
        "{:?}",
        f.files
    );
    // the spec names the code: its chunks carry the feature
    assert!(index
        .docs
        .iter()
        .any(|d| d.file == "docs/specs/M02F00720-spec.md" && d.features == ["M02F00720"]));
}

#[test]
fn a_typescript_repo_gets_features_named_by_its_files_and_folders() {
    let (_dir, index) = index_of("mini-ts");
    assert!(codes(&index).contains(&"orders"), "{:?}", index.features);
    let orders = index.features.iter().find(|f| f.code == "orders").unwrap();
    assert!(orders
        .files
        .iter()
        .any(|f| f == "src/nest/orders.controller.ts"));
    assert!(index
        .endpoints
        .iter()
        .filter(|e| orders.files.contains(&e.loc.file))
        .all(|e| e.feature == "orders"));
}

#[test]
fn python_java_and_rust_repos_get_features_from_the_same_graph() {
    for (fixture, code) in [
        ("langs/python-django", "items"),
        ("langs/java-spring", "shop"),
    ] {
        let (_dir, index) = index_of(fixture);
        assert_eq!(codes(&index), [code], "{fixture}: {:?}", index.features);
        assert!(
            index
                .symbols
                .iter()
                .all(|s| s.feature.as_deref() == Some(code)),
            "{fixture}"
        );
    }
    let (_dir, index) = index_of("langs/rust-axum");
    assert_eq!(index.features.len(), 1, "{:?}", index.features);
}

#[test]
fn indexing_the_same_repo_twice_gives_the_same_features() {
    for fixture in ["mini-his", "mini-ts", "langs/python-django"] {
        let (dir, first) = index_of(fixture);
        let again = build(dir.path());
        assert_eq!(first.features, again.features, "{fixture}");
        let of = |i: &IndexJson| {
            i.symbols
                .iter()
                .map(|s| (s.id.clone(), s.feature.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(of(&first), of(&again), "{fixture}");
    }
}

/// Writes `files` into a fresh git repo and indexes it.
fn index_files(files: &[(String, String)]) -> (tempfile::TempDir, IndexJson) {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let p = dir.path().join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    init_repo(dir.path(), "main");
    commit_all(dir.path(), "chore: import");
    let index = build(dir.path());
    (dir, index)
}

const ENTITIES: [&str; 3] = ["Order", "Patient", "Invoice"];

#[test]
fn a_layered_go_app_gets_one_feature_per_entity_across_its_layer_folders() {
    let mut files = vec![("go.mod".to_string(), "module app\n\ngo 1.22\n".to_string())];
    for e in ENTITIES {
        let l = e.to_lowercase();
        files.push((format!("handlers/{l}.go"), format!(
            "package handlers\n\nimport \"app/services\"\n\ntype {e}Handler struct {{ svc *services.{e}Service }}\n\nfunc (h *{e}Handler) Get{e}(id string) {{ h.svc.Process{e}(id) }}\n")));
        files.push((format!("services/{l}.go"), format!(
            "package services\n\nimport \"app/repos\"\n\ntype {e}Service struct {{ repo *repos.{e}Repo }}\n\nfunc (s *{e}Service) Process{e}(id string) {{ s.repo.Load{e}(id) }}\n")));
        files.push((format!("repos/{l}.go"), format!(
            "package repos\n\ntype {e}Repo struct {{}}\n\nfunc (r *{e}Repo) Load{e}(id string) {{}}\n")));
    }
    let (_dir, index) = index_files(&files);
    assert_eq!(
        codes(&index),
        ["invoice", "order", "patient"],
        "{:?}",
        index.features
    );
}

#[test]
fn a_layered_java_app_gets_one_feature_per_entity_across_its_layer_folders() {
    let mut files = Vec::new();
    let base = "src/main/java/com/acme/app";
    for e in ENTITIES {
        let v = e.to_lowercase();
        files.push((format!("{base}/handlers/{e}Handler.java"), format!(
            "package com.acme.app.handlers;\n\nimport com.acme.app.services.{e}Service;\n\npublic class {e}Handler {{\n  private final {e}Service svc;\n  public {e}Handler({e}Service svc) {{ this.svc = svc; }}\n  public void get{e}(String id) {{ svc.process{e}(id); }}\n}}\n")));
        files.push((format!("{base}/services/{e}Service.java"), format!(
            "package com.acme.app.services;\n\nimport com.acme.app.repos.{e}Repo;\n\npublic class {e}Service {{\n  private final {e}Repo repo;\n  public {e}Service({e}Repo repo) {{ this.repo = repo; }}\n  public void process{e}(String id) {{ repo.load{e}(id); }}\n}}\n")));
        files.push((format!("{base}/repos/{e}Repo.java"), format!(
            "package com.acme.app.repos;\n\npublic class {e}Repo {{\n  public void load{e}(String {v}Id) {{ }}\n}}\n")));
    }
    let (_dir, index) = index_files(&files);
    assert_eq!(
        codes(&index),
        ["invoice", "order", "patient"],
        "{:?}",
        index.features
    );
}

#[test]
fn test_files_of_any_language_are_listed_with_the_feature_of_their_file() {
    let (dir, _) = index_of("mini-ts");
    let test = dir.path().join("src/nest/tests");
    std::fs::create_dir_all(&test).unwrap();
    std::fs::write(
        test.join("orders.controller.spec.ts"),
        "import { OrdersController } from '../orders.controller';\nexport function check() { return new OrdersController(); }\n",
    )
    .unwrap();
    commit_all(dir.path(), "test: orders");
    let index = build(dir.path());
    let t = index
        .tests
        .iter()
        .find(|t| t.file == "src/nest/tests/orders.controller.spec.ts")
        .unwrap_or_else(|| panic!("{:?}", index.tests));
    let feature = t.feature.as_deref().expect("a feature");
    let f = index.features.iter().find(|f| f.code == feature).unwrap();
    assert!(f.files.iter().any(|x| x == &t.file), "{f:?}");
}

const CSPROJ: &str = "<Project Sdk=\"Microsoft.NET.Sdk\">\n</Project>\n";

#[test]
fn a_his_server_solution_with_a_csproj_per_project_keeps_its_work_code_features() {
    let (dir, _) = index_of("mini-his");
    for p in ["HIS.API", "HIS.Core", "HIS.Server", "HIS.Tests"] {
        std::fs::write(dir.path().join(p).join(format!("{p}.csproj")), CSPROJ).unwrap();
    }
    commit_all(dir.path(), "chore: project files");
    let index = build(dir.path());
    assert_eq!(
        codes(&index),
        ["IAMF40030", "M02F00720"],
        "{:?}",
        index.features
    );
    let f = &index.features[1];
    for file in [
        "HIS.API/Controllers/M02/M02F00720Controller.cs",
        "HIS.Server/Service/M02/M02F00720Service.cs",
        "HIS.Server/Features/Command/M02/M02F00720Commands.cs",
        "HIS.Tests/M02/PrescriptionTests.cs",
    ] {
        assert!(
            f.files.iter().any(|x| x == file),
            "{file} not in {:?}",
            f.files
        );
    }
    assert!(
        index.endpoints.iter().any(|e| e.feature == "M02F00720"),
        "{:?}",
        index.endpoints
    );
    // the commit that only added project files touches no feature; the import commit keeps the code
    let import = index
        .commits
        .iter()
        .find(|c| c.message.starts_with("chore: import"))
        .unwrap();
    assert!(
        import.features.contains(&"M02F00720".to_string()),
        "{import:?}"
    );
}

#[test]
fn a_csharp_solution_of_several_projects_keeps_controllers_and_tests_in_their_features() {
    let mut files = vec![
        (
            "src/Shop.Api/Shop.Api.csproj".to_string(),
            CSPROJ.to_string(),
        ),
        (
            "src/Shop.Core/Shop.Core.csproj".to_string(),
            CSPROJ.to_string(),
        ),
        (
            "tests/Shop.Tests/Shop.Tests.csproj".to_string(),
            CSPROJ.to_string(),
        ),
    ];
    for e in ["Order", "Payment", "User"] {
        let lower = e.to_lowercase();
        files.push((
            format!("src/Shop.Api/Controllers/{e}sController.cs"),
            format!(
                "using Microsoft.AspNetCore.Mvc;\nusing Shop.Core.{e}s;\nnamespace Shop.Api.Controllers;\n[ApiController]\n[Route(\"api/{lower}s\")]\npublic class {e}sController : ControllerBase\n{{\n    private readonly I{e}Service _service;\n    public {e}sController(I{e}Service service) {{ _service = service; }}\n    [HttpPost]\n    public async Task<IActionResult> Create([FromBody] {e} item) {{ await _service.SaveAsync(item); return Ok(); }}\n    [HttpGet(\"{{id}}\")]\n    public async Task<IActionResult> Get(long id) {{ return Ok(await _service.FindAsync(id)); }}\n}}\n"
            ),
        ));
        files.push((
            format!("src/Shop.Core/{e}s/I{e}Service.cs"),
            format!("namespace Shop.Core.{e}s;\npublic interface I{e}Service\n{{\n    Task SaveAsync({e} item);\n    Task<{e}> FindAsync(long id);\n}}\n"),
        ));
        files.push((
            format!("src/Shop.Core/{e}s/{e}Service.cs"),
            format!("namespace Shop.Core.{e}s;\npublic class {e}Service : I{e}Service\n{{\n    private readonly I{e}Repository _repo;\n    public {e}Service(I{e}Repository repo) {{ _repo = repo; }}\n    public Task SaveAsync({e} item) => _repo.SaveAsync(item);\n    public Task<{e}> FindAsync(long id) => _repo.FindAsync(id);\n}}\n"),
        ));
        files.push((
            format!("src/Shop.Core/{e}s/I{e}Repository.cs"),
            format!("namespace Shop.Core.{e}s;\npublic interface I{e}Repository\n{{\n    Task SaveAsync({e} item);\n    Task<{e}> FindAsync(long id);\n}}\n"),
        ));
        files.push((
            format!("src/Shop.Core/{e}s/{e}.cs"),
            format!("namespace Shop.Core.{e}s;\npublic class {e}\n{{\n    public long Id {{ get; set; }}\n}}\n"),
        ));
        files.push((
            format!("tests/Shop.Tests/{e}ServiceTests.cs"),
            format!("using Shop.Core.{e}s;\nnamespace Shop.Tests;\npublic class {e}ServiceTests\n{{\n    [Fact]\n    public async Task Saves()\n    {{\n        var service = new {e}Service(null);\n        await service.SaveAsync(new {e}());\n    }}\n}}\n"),
        ));
    }
    let (_dir, index) = index_files(&files);
    for e in ["Order", "Payment", "User"] {
        let feature_of = |file: &str| {
            index
                .features
                .iter()
                .find(|f| f.files.iter().any(|x| x == file))
                .map(|f| f.code.clone())
                .unwrap_or_else(|| panic!("{file} in no feature: {:?}", index.features))
        };
        let service = feature_of(&format!("src/Shop.Core/{e}s/{e}Service.cs"));
        assert_eq!(
            feature_of(&format!("src/Shop.Api/Controllers/{e}sController.cs")),
            service
        );
        assert_eq!(
            feature_of(&format!("tests/Shop.Tests/{e}ServiceTests.cs")),
            service
        );
        // the routes sit in the controller, so on the hub they carry the feature of the service
        let routes = &index.graph.as_ref().unwrap().routes;
        let controller = format!("src/Shop.Api/Controllers/{e}sController.cs#");
        assert!(
            routes.iter().any(|r| r.handler.starts_with(&controller)),
            "{routes:?}"
        );
    }
}

#[test]
fn a_react_app_of_pages_and_components_gets_one_feature_per_screen() {
    let mut files = vec![(
        "src/App.tsx".to_string(),
        "import { CartPage } from './pages/CartPage';\nimport { ProfilePage } from './pages/ProfilePage';\nimport { ReceiptPage } from './pages/ReceiptPage';\nexport function App() { return <div><CartPage /><ProfilePage /><ReceiptPage /></div>; }\n".to_string(),
    )];
    for s in ["Cart", "Profile", "Receipt"] {
        files.push((
            format!("src/pages/{s}Page.tsx"),
            format!("import {{ {s}List }} from '../components/{s}List';\nimport {{ {s}Summary }} from '../components/{s}Summary';\nexport function {s}Page() {{ return <main><{s}List /><{s}Summary total={{1}} /></main>; }}\n"),
        ));
        files.push((
            format!("src/components/{s}List.tsx"),
            format!("import {{ {s}Row }} from './{s}Row';\nexport function {s}List() {{ return <ul><{s}Row /></ul>; }}\n"),
        ));
        files.push((
            format!("src/components/{s}Row.tsx"),
            format!("export function {s}Row() {{ return <li>{s}</li>; }}\n"),
        ));
        files.push((
            format!("src/components/{s}Summary.tsx"),
            format!("export function {s}Summary(p: {{ total: number }}) {{ return <p>{{p.total}}</p>; }}\n"),
        ));
    }
    let (_dir, index) = index_files(&files);
    for s in ["Cart", "Profile", "Receipt"] {
        let feature_of = |file: &str| {
            index
                .features
                .iter()
                .find(|f| f.files.iter().any(|x| x == file))
                .map(|f| f.code.clone())
                .unwrap_or_else(|| panic!("{file} in no feature: {:?}", index.features))
        };
        let page = feature_of(&format!("src/pages/{s}Page.tsx"));
        for c in ["List", "Row", "Summary"] {
            assert_eq!(
                feature_of(&format!("src/components/{s}{c}.tsx")),
                page,
                "{:?}",
                index.features
            );
        }
    }
}
