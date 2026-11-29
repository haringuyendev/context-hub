//! Port of tests/engine-graph-resolve.test.ts
use ctxhub_core::format::{GEdge, GSymbol, GUnresolved, Loc};
use ctxhub_index::csharp::RawCall;
use ctxhub_index::lang::for_path;
use ctxhub_index::resolve::{resolve, resolve_edges, ParsedFiles, ResolveInput};
use ctxhub_index::tags::extract;
use ctxhub_index::typescript::TsImport;
use std::collections::HashMap;
use std::time::Instant;

/// `sym("a.cs", "Ns", "A.run", "method")` -> id `a.cs#A.run`, name `run`, qualified `A.run`.
fn sym(file: &str, module: &str, qualified: &str, kind: &str) -> GSymbol {
    let name = qualified.rsplit('.').next().unwrap();
    GSymbol {
        id: format!("{file}#{qualified}"),
        kind: kind.to_string(),
        name: name.to_string(),
        qualified: qualified.to_string(),
        file: file.to_string(),
        line: 1,
        end_line: 1,
        summary: None,
        module: module.to_string(),
    }
}

struct Call {
    from: &'static str,
    callee: &'static str,
    receiver: Option<&'static str>,
    receiver_type: Option<&'static str>,
}

fn call(from: &'static str, callee: &'static str) -> Call {
    Call {
        from,
        callee,
        receiver: None,
        receiver_type: None,
    }
}

fn recv(from: &'static str, callee: &'static str, receiver: &'static str) -> Call {
    Call {
        receiver: Some(receiver),
        ..call(from, callee)
    }
}

fn typed(
    from: &'static str,
    callee: &'static str,
    receiver: &'static str,
    ty: &'static str,
) -> Call {
    Call {
        receiver_type: Some(ty),
        ..recv(from, callee, receiver)
    }
}

fn raw(c: &Call) -> RawCall {
    RawCall {
        from: c.from.to_string(),
        callee: c.callee.to_string(),
        receiver: c.receiver.map(str::to_string),
        receiver_type: c.receiver_type.map(str::to_string),
        arg0_type: None,
        loc: Loc {
            file: c.from.split('#').next().unwrap().to_string(),
            line: 1,
            end_line: None,
        },
    }
}

#[derive(Default)]
struct Extra {
    imports: Vec<TsImport>,
    usings: HashMap<String, Vec<String>>,
    supertypes: HashMap<String, Vec<String>>,
}

fn run(symbols: Vec<GSymbol>, calls: &[Call], extra: Extra) -> (Vec<GEdge>, Vec<GUnresolved>) {
    resolve_edges(&ResolveInput {
        symbols,
        raw_calls: calls.iter().map(raw).collect(),
        imports: extra.imports,
        usings: extra.usings,
        supertypes: extra.supertypes,
        ..ResolveInput::default()
    })
}

fn edge(src: &str, dst: &str, confidence: &str, reason: &str) -> GEdge {
    GEdge {
        src: src.to_string(),
        dst: dst.to_string(),
        kind: "calls".to_string(),
        confidence: confidence.to_string(),
        reason: reason.to_string(),
    }
}

fn unresolved(symbol: &str, cause: &str, count: u32) -> GUnresolved {
    GUnresolved {
        symbol: symbol.to_string(),
        cause: cause.to_string(),
        count,
    }
}

fn import(file: &str, spec: &str, names: &[&str]) -> TsImport {
    TsImport {
        file: file.to_string(),
        spec: spec.to_string(),
        names: names.iter().map(|s| s.to_string()).collect(),
        ..TsImport::default()
    }
}

fn dst_reason(edges: &[GEdge]) -> Vec<(&str, &str)> {
    edges
        .iter()
        .map(|e| (e.dst.as_str(), e.reason.as_str()))
        .collect()
}

/// 3 s as in the TS test; a debug build runs this code several times slower, so it gets three times as long.
fn budget_ms() -> u128 {
    if cfg!(debug_assertions) {
        9000
    } else {
        3000
    }
}

fn supers(pairs: &[(String, &str)]) -> HashMap<String, Vec<String>> {
    pairs
        .iter()
        .map(|(k, v)| (k.clone(), vec![v.to_string()]))
        .collect()
}

#[test]
fn a_call_to_a_method_of_the_same_class_resolves_as_same_class() {
    let symbols = || {
        vec![
            sym("a.cs", "Ns", "A", "class"),
            sym("a.cs", "Ns", "A.Run", "method"),
            sym("a.cs", "Ns", "A.Save", "method"),
        ]
    };
    let (edges, unres) = run(symbols(), &[call("a.cs#A.Run", "Save")], Extra::default());
    assert_eq!(
        edges,
        vec![edge("a.cs#A.Run", "a.cs#A.Save", "high", "same-class")]
    );
    assert_eq!(unres, vec![]);
    let (me, _) = run(
        symbols(),
        &[recv("a.cs#A.Run", "Save", "this")],
        Extra::default(),
    );
    assert_eq!(
        me.iter().map(|e| e.reason.as_str()).collect::<Vec<_>>(),
        vec!["same-class"]
    );
}

#[test]
fn a_call_to_a_function_of_the_same_file_resolves_as_same_file() {
    let symbols = vec![
        sym("a.ts", "src", "main", "function"),
        sym("a.ts", "src", "helper", "function"),
        sym("b.ts", "src", "helper", "function"),
    ];
    let (edges, _) = run(symbols, &[call("a.ts#main", "helper")], Extra::default());
    assert_eq!(
        edges,
        vec![edge("a.ts#main", "a.ts#helper", "high", "same-file")]
    );
}

#[test]
fn a_call_on_a_parameter_of_a_known_type_resolves_as_receiver_type() {
    let symbols = vec![
        sym("a.cs", "Ns", "A", "class"),
        sym("a.cs", "Ns", "A.Run", "method"),
        sym("repo.cs", "Ns.Data", "Repo", "class"),
        sym("repo.cs", "Ns.Data", "Repo.Save", "method"),
    ];
    let (edges, _) = run(
        symbols,
        &[typed("a.cs#A.Run", "Save", "repo", "Repo")],
        Extra::default(),
    );
    assert_eq!(
        edges,
        vec![edge(
            "a.cs#A.Run",
            "repo.cs#Repo.Save",
            "high",
            "receiver-type"
        )]
    );
}

#[test]
fn an_imported_function_resolves_as_import_resolved() {
    let symbols = || {
        vec![
            sym("src/api/client.ts", "src/api", "send", "function"),
            sym(
                "src/services/order-service.ts",
                "src/services",
                "summarize",
                "function",
            ),
            sym("src/other/x.ts", "src/other", "summarize", "function"),
            sym(
                "src/services/order-service.ts",
                "src/services",
                "OrderService",
                "class",
            ),
            sym(
                "src/services/order-service.ts",
                "src/services",
                "OrderService.list",
                "method",
            ),
            sym("src/other/x.ts", "src/other", "Other.list", "method"),
        ]
    };
    let imports = vec![import(
        "src/api/client.ts",
        "@/services/order-service",
        &["summarize", "orderService"],
    )];
    let (edges, _) = run(
        symbols(),
        &[
            call("src/api/client.ts#send", "summarize"),
            recv("src/api/client.ts#send", "list", "orderService"),
        ],
        Extra {
            imports,
            ..Extra::default()
        },
    );
    assert_eq!(
        edges,
        vec![
            edge(
                "src/api/client.ts#send",
                "src/services/order-service.ts#summarize",
                "high",
                "import-resolved"
            ),
            edge(
                "src/api/client.ts#send",
                "src/services/order-service.ts#OrderService.list",
                "high",
                "import-resolved"
            ),
        ]
    );
    let relative = vec![import("src/api/client.ts", "../other/x", &["summarize"])];
    let (rel, _) = run(
        symbols(),
        &[call("src/api/client.ts#send", "summarize")],
        Extra {
            imports: relative,
            ..Extra::default()
        },
    );
    assert_eq!(
        rel.iter().map(|e| e.dst.as_str()).collect::<Vec<_>>(),
        vec!["src/other/x.ts#summarize"]
    );
}

#[test]
fn a_type_visible_through_using_resolves_as_using_visible() {
    let symbols = vec![
        sym("a.cs", "App", "A", "class"),
        sym("a.cs", "App", "A.Run", "method"),
        sym("h1.cs", "Lib.One", "Helper", "class"),
        sym("h1.cs", "Lib.One", "Helper.Format", "method"),
        sym("h2.cs", "Lib.Two", "Helper", "class"),
        sym("h2.cs", "Lib.Two", "Helper.Format", "method"),
    ];
    let usings = HashMap::from([("a.cs".to_string(), vec!["Lib.Two".to_string()])]);
    let (edges, _) = run(
        symbols,
        &[recv("a.cs#A.Run", "Format", "Helper")],
        Extra {
            usings,
            ..Extra::default()
        },
    );
    assert_eq!(
        edges,
        vec![edge(
            "a.cs#A.Run",
            "h2.cs#Helper.Format",
            "high",
            "using-visible"
        )]
    );
}

#[test]
fn a_call_on_an_interface_fans_out_to_its_implementations_at_most_32() {
    let mut symbols = vec![
        sym("a.cs", "Ns", "A", "class"),
        sym("a.cs", "Ns", "A.Run", "method"),
        sym("i.cs", "Ns", "IRepo", "interface"),
        sym("i.cs", "Ns", "IRepo.Save", "method"),
    ];
    let mut pairs = Vec::new();
    for i in 0..40 {
        symbols.push(sym(&format!("r{i}.cs"), "Ns", &format!("Repo{i}"), "class"));
        symbols.push(sym(
            &format!("r{i}.cs"),
            "Ns",
            &format!("Repo{i}.Save"),
            "method",
        ));
        pairs.push((format!("r{i}.cs#Repo{i}"), "IRepo"));
    }
    let (edges, _) = run(
        symbols,
        &[typed("a.cs#A.Run", "Save", "_repo", "IRepo")],
        Extra {
            supertypes: supers(&pairs),
            ..Extra::default()
        },
    );
    assert_eq!(
        edges[0],
        edge("a.cs#A.Run", "i.cs#IRepo.Save", "high", "receiver-type")
    );
    let fan: Vec<&GEdge> = edges
        .iter()
        .filter(|e| e.reason == "interface-fanout")
        .collect();
    assert_eq!(fan.len(), 32);
    assert!(fan.iter().all(|e| {
        e.confidence == "high"
            && e.dst.starts_with('r')
            && e.dst.ends_with(".Save")
            && e.dst.contains(".cs#Repo")
    }));
}

#[test]
fn a_unique_name_with_no_other_evidence_becomes_a_low_confidence_guess() {
    let symbols = vec![
        sym("a.cs", "Ns", "A.Run", "method"),
        sym("b.cs", "Other", "B.Compute", "method"),
    ];
    let (edges, _) = run(symbols, &[call("a.cs#A.Run", "Compute")], Extra::default());
    assert_eq!(
        edges,
        vec![edge(
            "a.cs#A.Run",
            "b.cs#B.Compute",
            "low",
            "name-unique-guess"
        )]
    );
}

#[test]
fn an_unknown_receiver_adds_to_unresolved_and_adds_no_edge() {
    let symbols = vec![
        sym("a.cs", "Ns", "A.Run", "method"),
        sym("b.cs", "Ns", "B.Compute", "method"),
    ];
    let (edges, unres) = run(
        symbols,
        &[
            recv("a.cs#A.Run", "Compute", "thing"),
            recv("a.cs#A.Run", "Compute", "other"),
            recv("a.cs#A.Run", "Compute", "make()"),
            typed("a.cs#A.Run", "Send", "_http", "HttpClient"),
        ],
        Extra::default(),
    );
    assert_eq!(edges, vec![]);
    assert_eq!(
        unres,
        vec![
            unresolved("a.cs#A.Run", "unknown-receiver", 2),
            unresolved("a.cs#A.Run", "dynamic", 1),
            unresolved("a.cs#A.Run", "external", 1)
        ]
    );
}

#[test]
fn two_methods_with_the_same_name_in_different_classes_are_not_confused() {
    let symbols = vec![
        sym("ab.cs", "Ns", "A", "class"),
        sym("ab.cs", "Ns", "A.Run", "method"),
        sym("ab.cs", "Ns", "A.Save", "method"),
        sym("ab.cs", "Ns", "B", "class"),
        sym("ab.cs", "Ns", "B.Save", "method"),
    ];
    let (edges, _) = run(
        symbols,
        &[
            call("ab.cs#A.Run", "Save"),
            typed("ab.cs#A.Run", "Save", "b", "B"),
        ],
        Extra::default(),
    );
    assert_eq!(
        dst_reason(&edges),
        vec![
            ("ab.cs#A.Save", "same-class"),
            ("ab.cs#B.Save", "receiver-type")
        ]
    );
}

#[test]
fn base_calls_go_to_the_supertype_and_inherited_members_resolve_through_supertypes() {
    let symbols = vec![
        sym("p.cs", "Ns", "Parent", "class"),
        sym("p.cs", "Ns", "Parent.Save", "method"),
        sym("p.cs", "Ns", "Parent.Log", "method"),
        sym("c.cs", "Ns", "Child", "class"),
        sym("c.cs", "Ns", "Child.Save", "method"),
        sym("o.cs", "Ns", "Other.Log", "method"),
    ];
    let supertypes = supers(&[("c.cs#Child".to_string(), "Parent")]);
    let (edges, _) = run(
        symbols,
        &[
            recv("c.cs#Child.Save", "Save", "base"),
            recv("c.cs#Child.Save", "Log", "this"),
            call("c.cs#Child.Save", "Log"),
        ],
        Extra {
            supertypes,
            ..Extra::default()
        },
    );
    assert_eq!(
        edges
            .iter()
            .map(|e| (e.dst.as_str(), e.confidence.as_str()))
            .collect::<Vec<_>>(),
        vec![("p.cs#Parent.Save", "high"), ("p.cs#Parent.Log", "high")]
    );
    assert!(!edges.iter().any(|e| e.src == e.dst));
}

#[test]
fn a_supertype_cycle_ends_as_external() {
    let symbols = vec![
        sym("a.cs", "Ns", "A", "class"),
        sym("b.cs", "Ns", "B", "class"),
        sym("x.cs", "Ns", "X.Run", "method"),
    ];
    let supertypes = supers(&[("a.cs#A".to_string(), "B"), ("b.cs#B".to_string(), "A")]);
    let (edges, unres) = run(
        symbols,
        &[typed("x.cs#X.Run", "Missing", "a", "A")],
        Extra {
            supertypes,
            ..Extra::default()
        },
    );
    assert_eq!(edges, vec![]);
    assert_eq!(unres, vec![unresolved("x.cs#X.Run", "external", 1)]);
}

#[test]
fn imports_follow_re_export_chains_through_barrels() {
    let symbols = vec![
        sym("src/app.ts", "src", "main", "function"),
        sym("src/lib/x.ts", "src/lib", "a", "function"),
        sym("src/lib/y.ts", "src/lib", "b", "function"),
        sym("src/lib/index.ts", "src/lib", "unused", "function"),
        sym("src/z.ts", "src", "b", "function"),
    ];
    let imports = vec![
        import("src/app.ts", "./lib", &["a", "b"]),
        import("src/lib/index.ts", "./x", &["a"]),
        import("src/lib/index.ts", "./more", &["*"]),
        import("src/lib/more.ts", "./y", &["*"]),
        import("src/lib/more.ts", "./index", &["*"]),
    ];
    let (edges, _) = run(
        symbols,
        &[call("src/app.ts#main", "a"), call("src/app.ts#main", "b")],
        Extra {
            imports,
            ..Extra::default()
        },
    );
    assert_eq!(
        dst_reason(&edges),
        vec![
            ("src/lib/x.ts#a", "import-resolved"),
            ("src/lib/y.ts#b", "import-resolved")
        ]
    );
}

#[test]
fn the_guess_tier_never_makes_a_self_edge() {
    let (edges, _) = run(
        vec![sym("a.ts", "src", "loop", "function")],
        &[call("a.ts#loop", "loop")],
        Extra::default(),
    );
    assert_eq!(edges, vec![]);
}

#[test]
fn a_large_input_resolves_quickly() {
    let mut symbols = Vec::new();
    let mut pairs = Vec::new();
    let mut imports = Vec::new();
    for i in 0..5000 {
        let f = format!("src/m{i}.ts");
        symbols.push(sym(&f, "src", &format!("C{i}"), "class"));
        symbols.push(sym(&f, "src", &format!("C{i}.run"), "method"));
        symbols.push(sym(&f, "src", &format!("f{i}"), "function"));
        symbols.push(sym(&f, "src", &format!("x{i}"), "function"));
        if i < 50 {
            symbols.push(sym(&f, "src", &format!("I{i}"), "interface"));
            symbols.push(sym(&f, "src", &format!("I{i}.run"), "method"));
        }
        pairs.push((
            format!("{f}#C{i}"),
            Box::leak(format!("I{}", i % 50).into_boxed_str()) as &str,
        ));
        imports.push(import(
            &f,
            &format!("./m{}", (i + 1) % 5000),
            &[&format!("f{}", (i + 1) % 5000)],
        ));
    }
    let mut calls = Vec::new();
    for i in 0..50000usize {
        let k = i % 5000;
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        let from = leak(format!("src/m{k}.ts#C{k}.run"));
        calls.push(match i % 3 {
            0 => call(from, leak(format!("f{}", (k + 1) % 5000))),
            1 => typed(from, "run", "x", leak(format!("I{}", k % 50))),
            _ => recv(from, "nothing", "y"),
        });
    }
    let t0 = Instant::now();
    let (edges, _) = run(
        symbols,
        &calls,
        Extra {
            imports,
            supertypes: supers(&pairs),
            ..Extra::default()
        },
    );
    assert!(t0.elapsed().as_millis() < budget_ms(), "{:?}", t0.elapsed());
    assert!(!edges.is_empty());
}

#[test]
fn a_renamed_re_export_through_a_barrel_resolves_to_the_source_name() {
    let symbols = vec![
        sym("src/app.ts", "src", "main", "function"),
        sym("src/lib/x.ts", "src/lib", "b", "function"),
    ];
    let mut barrel = import("src/lib/index.ts", "./x", &["b"]);
    barrel.aliases = Some([("c".to_string(), "b".to_string())].into());
    let imports = vec![import("src/app.ts", "./lib", &["c"]), barrel];
    let (edges, _) = run(
        symbols,
        &[call("src/app.ts#main", "c")],
        Extra {
            imports,
            ..Extra::default()
        },
    );
    assert_eq!(
        dst_reason(&edges),
        vec![("src/lib/x.ts#b", "import-resolved")]
    );
}

#[test]
fn an_interface_name_shared_by_two_namespaces_fans_out_only_within_the_visible_one() {
    let build = || {
        let mut symbols = vec![
            sym("a.cs", "App", "A", "class"),
            sym("a.cs", "App", "A.Run", "method"),
        ];
        let mut pairs = Vec::new();
        for ns in ["One", "Two"] {
            symbols.push(sym(&format!("{ns}/i.cs"), ns, "IRepository", "interface"));
            symbols.push(sym(&format!("{ns}/i.cs"), ns, "IRepository.Save", "method"));
            symbols.push(sym(&format!("{ns}/r.cs"), ns, "Repo", "class"));
            symbols.push(sym(&format!("{ns}/r.cs"), ns, "Repo.Save", "method"));
            pairs.push((format!("{ns}/r.cs#Repo"), "IRepository"));
        }
        (symbols, supers(&pairs))
    };
    let c = [typed("a.cs#A.Run", "Save", "_r", "IRepository")];
    let (symbols, supertypes) = build();
    let usings = HashMap::from([("a.cs".to_string(), vec!["Two".to_string()])]);
    let (seen, _) = run(
        symbols,
        &c,
        Extra {
            supertypes,
            usings,
            ..Extra::default()
        },
    );
    assert_eq!(
        dst_reason(&seen),
        vec![
            ("Two/i.cs#IRepository.Save", "receiver-type"),
            ("Two/r.cs#Repo.Save", "interface-fanout")
        ]
    );
    let (symbols, supertypes) = build();
    let (blind, unres) = run(
        symbols,
        &c,
        Extra {
            supertypes,
            ..Extra::default()
        },
    );
    assert_eq!(blind, vec![]);
    assert_eq!(unres, vec![unresolved("a.cs#A.Run", "unknown-receiver", 1)]);
}

#[test]
fn hundred_same_named_interfaces_with_32_implementations_each_resolve_fast_and_only_within_the_visible_namespace(
) {
    let mut symbols = vec![
        sym("app.cs", "App", "A", "class"),
        sym("app.cs", "App", "A.Run", "method"),
    ];
    let mut pairs = Vec::new();
    for n in 0..100 {
        let ns = format!("Ns{n}");
        symbols.push(sym(&format!("{ns}/i.cs"), &ns, "IRepository", "interface"));
        symbols.push(sym(
            &format!("{ns}/i.cs"),
            &ns,
            "IRepository.Save",
            "method",
        ));
        for k in 0..32 {
            let f = format!("{ns}/r{k}.cs");
            symbols.push(sym(&f, &ns, &format!("Repo{k}"), "class"));
            symbols.push(sym(&f, &ns, &format!("Repo{k}.Save"), "method"));
            pairs.push((format!("{f}#Repo{k}"), "IRepository"));
        }
    }
    let calls: Vec<Call> = (0..50000)
        .map(|i| {
            typed(
                "app.cs#A.Run",
                "Save",
                Box::leak(format!("r{i}").into_boxed_str()),
                "IRepository",
            )
        })
        .collect();
    let usings = HashMap::from([("app.cs".to_string(), vec!["Ns7".to_string()])]);
    let t0 = Instant::now();
    let (edges, _) = run(
        symbols,
        &calls,
        Extra {
            supertypes: supers(&pairs),
            usings,
            ..Extra::default()
        },
    );
    assert!(t0.elapsed().as_millis() < budget_ms(), "{:?}", t0.elapsed());
    assert_eq!(edges.len(), 33);
    assert!(edges.iter().all(|e| e.dst.starts_with("Ns7/")));
}

#[test]
fn a_qualified_type_name_matches_on_a_namespace_boundary_so_ns_irepo_is_not_other_ns_irepo() {
    let symbols = vec![
        sym("app.cs", "App", "A", "class"),
        sym("app.cs", "App", "A.Run", "method"),
        sym("ns.cs", "Ns", "IRepo", "interface"),
        sym("ns.cs", "Ns", "IRepo.Save", "method"),
        sym("other.cs", "OtherNs", "IRepo", "interface"),
        sym("other.cs", "OtherNs", "IRepo.Save", "method"),
    ];
    let (edges, _) = run(
        symbols,
        &[typed("app.cs#A.Run", "Save", "r", "Ns.IRepo")],
        Extra::default(),
    );
    assert_eq!(
        edges,
        vec![edge(
            "app.cs#A.Run",
            "ns.cs#IRepo.Save",
            "high",
            "receiver-type"
        )]
    );
}

#[test]
fn resolve_python_import_and_call() {
    let python = |path: &str, src: &str| {
        (
            path.to_string(),
            extract(for_path(path).unwrap(), path, src.as_bytes()).unwrap(),
        )
    };
    let files = ParsedFiles {
        generic: vec![
            python("pkg/util.py", "def helper():\n    return 1\n"),
            python(
                "pkg/main.py",
                "from pkg.util import helper\n\n\ndef run():\n    return helper()\n",
            ),
        ],
        ..ParsedFiles::default()
    };
    let (edges, unres) = resolve(&files);
    assert_eq!(
        edges,
        vec![edge(
            "pkg/main.py#run",
            "pkg/util.py#helper",
            "high",
            "import-resolved"
        )]
    );
    assert_eq!(unres, vec![]);
}
