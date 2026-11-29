//! Port of tests/engine-typescript.test.ts
//! Cases about the wasm parser's init order (parseTypeScript before initTypeScript, C# after TypeScript)
//! have no Rust counterpart: parse_ts and parse_csharp each build their own parser.
use ctxhub_core::format::{Loc, Warning};
use ctxhub_index::typescript::{parse_ts, TsFile, TsImport};
use std::collections::BTreeMap;
use std::path::PathBuf;

fn read(rel: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures/mini-ts")
        .join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn parse_fixture(file: &str) -> TsFile {
    parse_ts(file, &read(file))
}

fn loc(file: &str, line: u32) -> Loc {
    Loc {
        file: file.to_string(),
        line,
        end_line: None,
    }
}

fn imp(
    file: &str,
    spec: &str,
    names: &[&str],
    default: Option<&str>,
    aliases: &[(&str, &str)],
) -> TsImport {
    TsImport {
        file: file.to_string(),
        spec: spec.to_string(),
        names: names.iter().map(|s| s.to_string()).collect(),
        default: default.map(str::to_string),
        aliases: (!aliases.is_empty()).then(|| {
            aliases
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<BTreeMap<_, _>>()
        }),
    }
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

/// (receiver, receiver_type) of every raw call, with its callee.
fn call_types(f: &TsFile) -> Vec<(String, Option<String>, Option<String>)> {
    f.raw_calls
        .iter()
        .map(|c| {
            (
                c.callee.clone(),
                c.receiver.clone(),
                c.receiver_type.clone(),
            )
        })
        .collect()
}

fn ct(
    callee: &str,
    receiver: Option<&str>,
    ty: Option<&str>,
) -> (String, Option<String>, Option<String>) {
    (
        callee.to_string(),
        receiver.map(str::to_string),
        ty.map(str::to_string),
    )
}

#[test]
fn parses_classes_functions_arrow_functions_assigned_to_const_and_methods_with_their_line_ranges() {
    let file = "src/services/order-service.ts";
    let r = parse_fixture(file);
    assert_eq!(r.warning, None);
    let brief: Vec<(String, String, u32, Option<u32>)> = r
        .symbols
        .iter()
        .map(|s| (s.id.clone(), s.kind.clone(), s.loc.line, s.loc.end_line))
        .collect();
    let want = |name: &str, kind: &str, a: u32, b: u32| {
        (format!("{file}#{name}"), kind.to_string(), a, Some(b))
    };
    assert_eq!(
        brief,
        vec![
            want("OrderService", "class", 3, 15),
            want("OrderService.list", "method", 6, 8),
            want("OrderService.create", "method", 10, 14),
            want("totalQty", "function", 19, 19),
            want("summarize", "function", 21, 23),
        ]
    );
    let list = r.symbols.iter().find(|s| s.name == "list").unwrap();
    assert_eq!(list.container.as_deref(), Some("OrderService"));
    assert_eq!(list.signature, "list(): Order[]");
    let summarize = r.symbols.iter().find(|s| s.name == "summarize").unwrap();
    assert_eq!(
        summarize.signature,
        "export function summarize(orders: Order[]): string"
    );
}

#[test]
fn keeps_decorators_as_attributes_with_their_first_string_argument() {
    let r = parse_fixture("src/nest/orders.controller.ts");
    let controller = r.symbols.iter().find(|s| s.kind == "class").unwrap();
    assert_eq!(controller.attributes, strs(&["Controller"]));
    assert_eq!(
        controller.attr_args,
        Some(BTreeMap::from([(
            "Controller".to_string(),
            "orders".to_string()
        )]))
    );
    assert_eq!(
        r.symbols
            .iter()
            .find(|s| s.name == "findAll")
            .unwrap()
            .attributes,
        strs(&["Get"])
    );
    assert_eq!(
        r.symbols
            .iter()
            .find(|s| s.name == "create")
            .unwrap()
            .attributes,
        strs(&["Post"])
    );
}

#[test]
fn records_imports_with_names_default_and_path_alias() {
    let route = parse_fixture("src/routes/orders.ts");
    assert_eq!(
        route.imports,
        vec![
            imp("src/routes/orders.ts", "express", &["Router"], None, &[]),
            imp(
                "src/routes/orders.ts",
                "@/services/order-service",
                &["orderService"],
                None,
                &[]
            ),
        ]
    );
    let server = parse_fixture("src/server.ts");
    assert_eq!(
        server.imports[0],
        imp("src/server.ts", "express", &[], Some("express"), &[])
    );
    let mixed = parse_ts(
        "a.ts",
        "import React, { useState as useS } from \"react\";\nimport * as path from \"node:path\";\nimport \"./side\";\n",
    );
    assert_eq!(
        mixed.imports,
        vec![
            imp("a.ts", "react", &["useState"], Some("React"), &[]),
            imp("a.ts", "node:path", &["*"], None, &[]),
            imp("a.ts", "./side", &[], None, &[]),
        ]
    );
}

#[test]
fn records_exports() {
    let r = parse_fixture("src/services/order-service.ts");
    assert_eq!(
        r.exports,
        strs(&[
            "Order",
            "OrderService",
            "orderService",
            "totalQty",
            "summarize"
        ])
    );
    let other = parse_ts(
        "b.ts",
        "const a = 1;\nconst b = 2;\nexport { a, b as c };\nexport default function () {}\n",
    );
    assert_eq!(other.exports, strs(&["a", "c", "default"]));
}

#[test]
fn records_raw_calls_with_the_calling_symbol() {
    let file = "src/api/his-client.ts";
    let r = parse_fixture(file);
    let from = format!("{file}#sendPrescription");
    let pairs = |f: &TsFile| {
        f.raw_calls
            .iter()
            .map(|c| (c.from.clone(), c.callee.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        pairs(&r),
        vec![
            (from.clone(), "summarize".to_string()),
            (from.clone(), "fetch".to_string()),
            (from, "stringify".to_string())
        ]
    );
    assert_eq!(r.raw_calls[0].loc, loc(file, 7));

    let ctl = "src/nest/orders.controller.ts";
    assert_eq!(
        pairs(&parse_fixture(ctl)),
        vec![
            (
                format!("{ctl}#OrdersController.findAll"),
                "list".to_string()
            ),
            (
                format!("{ctl}#OrdersController.create"),
                "create".to_string()
            )
        ]
    );
    let made = parse_ts("c.ts", "export function f() { return new Foo.Bar(); }\n");
    assert_eq!(
        made.raw_calls
            .iter()
            .map(|c| c.callee.as_str())
            .collect::<Vec<_>>(),
        vec!["Foo.Bar"]
    );
}

#[test]
fn a_tsx_file_parses() {
    let src = [
        "import { useState } from \"react\";",
        "",
        "export function Counter({ start }: { start: number }) {",
        "  const [n, setN] = useState(start);",
        "  return <button onClick={() => setN(n + 1)}>{n}</button>;",
        "}",
        "",
        "export const Label = () => <span>hi</span>;",
        "",
    ]
    .join("\n");
    let r = parse_ts("src/ui/Counter.tsx", &src);
    assert_eq!(r.warning, None);
    assert_eq!(
        r.symbols
            .iter()
            .map(|s| (s.name.as_str(), s.kind.as_str()))
            .collect::<Vec<_>>(),
        vec![("Counter", "function"), ("Label", "function")]
    );
    assert_eq!(
        r.raw_calls
            .iter()
            .map(|c| c.callee.as_str())
            .collect::<Vec<_>>(),
        vec!["useState", "setN"]
    );
    // the same source is not valid as plain TypeScript
    assert_eq!(
        parse_ts("src/ui/Counter.ts", &src).warning,
        Some(Warning {
            file: "src/ui/Counter.ts".to_string(),
            reason: "parse_error".to_string()
        })
    );
}

#[test]
fn a_file_with_a_syntax_error_yields_a_warning_and_the_symbols_it_could_read() {
    let file = "src/broken.ts";
    let r = parse_fixture(file);
    assert_eq!(
        r.warning,
        Some(Warning {
            file: file.to_string(),
            reason: "parse_error".to_string()
        })
    );
    assert!(r.symbols.iter().any(|s| s.name == "fine"));
}

#[test]
fn a_file_over_the_size_limit_yields_a_too_large_warning() {
    let big = format!("export const x = \"{}\";\n", "a".repeat(600 * 1024));
    assert_eq!(
        parse_ts("big.ts", &big),
        TsFile {
            warning: Some(Warning {
                file: "big.ts".to_string(),
                reason: "too_large".to_string()
            }),
            ..TsFile::default()
        }
    );
}

#[test]
fn no_symbol_carries_a_body() {
    for file in [
        "src/services/order-service.ts",
        "src/nest/orders.controller.ts",
        "src/routes/orders.ts",
        "app/api/patients/route.ts",
    ] {
        for s in parse_fixture(file).symbols {
            assert!(s.body.is_none(), "{}", s.id);
        }
    }
}

#[test]
fn ts_and_js_paths_walk_the_same_way_as_the_ts_walk_case() {
    use ctxhub_index::walk::is_indexable;
    let files = [
        ("src/a.ts", true),
        ("src/b.tsx", true),
        ("src/types.d.ts", false),
        ("src/readme.md", true),
        ("node_modules/pkg/index.ts", false),
        ("packages/web/node_modules/x.ts", false),
        ("dist/out.ts", false),
        ("packages/web/dist/out.tsx", false),
        (".next/server/page.ts", false),
        ("app/page.tsx", true),
    ];
    for (f, want) in files {
        assert_eq!(is_indexable(f), want, "{f}");
    }
}

#[test]
fn raw_calls_carry_the_receiver_and_the_type_read_from_parameters_locals_and_constructor_properties(
) {
    let ctl = "src/nest/orders.controller.ts";
    let calls = parse_fixture(ctl).raw_calls;
    let list = calls.iter().find(|c| c.callee == "list").unwrap();
    assert_eq!(list.receiver.as_deref(), Some("this.orders"));
    assert_eq!(list.receiver_type.as_deref(), Some("OrderService"));

    let src = [
        "class C {",
        "  repo: Repo;",
        "  run(a: Alpha, b?: Box<Item>) {",
        "    a.go();",
        "    b.open();",
        "    this.repo.save();",
        "    const s: Store = make();",
        "    s.put();",
        "    const h = new Helper();",
        "    h.help();",
        "    this.local();",
        "    unknown.thing();",
        "    res.status(201).json();",
        "  }",
        "}",
    ]
    .join("\n");
    assert_eq!(
        call_types(&parse_ts("c.ts", &src)),
        vec![
            ct("go", Some("a"), Some("Alpha")),
            ct("open", Some("b"), Some("Box")),
            ct("save", Some("this.repo"), Some("Repo")),
            ct("make", None, None),
            ct("put", Some("s"), Some("Store")),
            ct("Helper", None, None),
            ct("help", Some("h"), Some("Helper")),
            ct("local", Some("this"), None),
            ct("thing", Some("unknown"), None),
            ct("json", Some("res.status(201)"), None),
            ct("status", Some("res"), None),
        ]
    );
}

#[test]
fn module_level_calls_are_recorded_under_a_synthetic_module_symbol() {
    let file = "src/server.ts";
    let r = parse_fixture(file);
    let id = format!("{file}#<module>");
    let module = r.symbols.iter().find(|s| s.id == id).unwrap();
    assert_eq!(
        (module.kind.as_str(), module.name.as_str()),
        ("function", "<module>")
    );
    assert_eq!(r.symbols.iter().filter(|s| s.name == "<module>").count(), 1);
    let from_module: Vec<(String, Option<String>)> = r
        .raw_calls
        .iter()
        .filter(|c| c.from == id)
        .map(|c| (c.callee.clone(), c.receiver.clone()))
        .collect();
    let want = |c: &str, r: &str| (c.to_string(), Some(r.to_string()));
    assert_eq!(
        from_module,
        vec![
            want("use", "app"),
            want("json", "express"),
            want("use", "app"),
            want("get", "app")
        ]
    );
    // a file with no module-level call gets no <module> symbol
    assert!(!parse_fixture("src/services/order-service.ts")
        .symbols
        .iter()
        .any(|s| s.name == "<module>"));
}

#[test]
fn an_inline_express_handlers_call_to_order_service_reaches_the_service_as_a_raw_call_from_the_handler_symbol(
) {
    let file = "src/routes/orders.ts";
    let r = parse_fixture(file);
    let get_id = format!("{file}#<module>.get /:6");
    let post_id = format!("{file}#<module>.post /:10");
    let get = r.symbols.iter().find(|s| s.id == get_id).unwrap();
    assert_eq!(get.kind, "function");
    assert_eq!(
        get.loc,
        Loc {
            file: file.to_string(),
            line: 6,
            end_line: Some(8)
        }
    );
    assert_eq!(
        r.symbols.iter().find(|s| s.id == post_id).unwrap().kind,
        "function"
    );
    assert!(r.raw_calls.iter().any(|c| {
        c.from == get_id
            && c.callee == "list"
            && c.receiver.as_deref() == Some("orderService")
            && c.receiver_type.is_none()
            && c.loc == loc(file, 7)
    }));
    let create = r
        .raw_calls
        .iter()
        .find(|c| c.from == post_id && c.callee == "create")
        .unwrap();
    assert_eq!(create.receiver.as_deref(), Some("orderService"));
    let module_calls: Vec<&str> = r
        .raw_calls
        .iter()
        .filter(|c| c.from == format!("{file}#<module>"))
        .map(|c| c.callee.as_str())
        .collect();
    assert_eq!(module_calls, vec!["get", "post"]);
}

#[test]
fn re_exports_are_recorded_as_imports_so_barrels_can_be_followed() {
    let src = "export { a, b as c } from \"./x\";\nexport * from \"./y\";\nexport { d };\n";
    let r = parse_ts("src/index.ts", src);
    assert_eq!(
        r.imports,
        vec![
            imp("src/index.ts", "./x", &["a", "b"], None, &[("c", "b")]),
            imp("src/index.ts", "./y", &["*"], None, &[])
        ]
    );
    assert_eq!(r.exports, strs(&["a", "c", "d"]));
}

#[test]
fn optional_chaining_is_stripped_from_receivers() {
    let src = "export function f(a: Alpha) { a?.go(); a?.b?.c(); }\n";
    assert_eq!(
        call_types(&parse_ts("o.ts", src)),
        vec![
            ct("go", Some("a"), Some("Alpha")),
            ct("c", Some("a.b"), None)
        ]
    );
}
