//! Port of tests/engine-calls.test.ts
use ctxhub_core::format::{Call, Loc, Symbol};
use ctxhub_index::calls::resolve_calls;
use ctxhub_index::csharp::{parse_csharp, CsFile, RawCall};
use std::path::PathBuf;

const CONTROLLER: &str = "HIS.API/Controllers/M02/M02F00720Controller.cs";
const COMMANDS: &str = "HIS.Server/Features/Command/M02/M02F00720Commands.cs";

fn read(rel: &str) -> String {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../tests/fixtures/mini-his")
        .join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

fn method(file: &str, container: &str, name: &str) -> Symbol {
    Symbol {
        id: format!("{file}#{container}.{name}"),
        kind: "method".into(),
        name: name.into(),
        container: Some(container.into()),
        signature: name.into(),
        body: None,
        attributes: vec![],
        attr_args: None,
        feature: None,
        module: None,
        loc: Loc {
            file: file.into(),
            line: 1,
            end_line: None,
        },
    }
}

fn raw(from: &str, callee: &str) -> RawCall {
    RawCall {
        from: from.into(),
        callee: callee.into(),
        receiver: None,
        receiver_type: None,
        arg0_type: None,
        loc: Loc {
            file: "x.cs".into(),
            line: 1,
            end_line: None,
        },
    }
}

fn edge(from: &str, to: &str) -> Call {
    Call {
        from: from.into(),
        to: to.into(),
        resolution: "by-name".into(),
    }
}

fn file(symbols: Vec<Symbol>, raw_calls: Vec<RawCall>) -> CsFile {
    CsFile {
        symbols,
        raw_calls,
        ..CsFile::default()
    }
}

#[test]
fn fixture_controller_method_calls_the_request_record_send_creates_no_edge() {
    let parsed: Vec<CsFile> = [CONTROLLER, COMMANDS]
        .iter()
        .map(|f| parse_csharp(f, &read(f)))
        .collect();
    let calls = resolve_calls(&parsed);

    let from = format!("{CONTROLLER}#M02F00720Controller.CUPrescription");
    let to = parsed
        .iter()
        .flat_map(|p| &p.symbols)
        .find(|s| s.name == "CUPrescription" && s.container.as_deref() == Some("M02F00720Commands"))
        .unwrap()
        .id
        .clone();
    assert!(calls.contains(&edge(&from, &to)));
    assert!(parsed
        .iter()
        .flat_map(|p| &p.raw_calls)
        .any(|c| c.callee == "Send"));
    assert!(!calls.iter().any(|c| c.to.ends_with(".Send")));
}

#[test]
fn validate_in_6_files_is_ambiguous_no_edge() {
    let mut symbols: Vec<Symbol> = (1..=6)
        .map(|i| method(&format!("f{i}.cs"), "V", "Validate"))
        .collect();
    let caller = method("caller.cs", "C", "Run");
    symbols.push(caller.clone());
    assert_eq!(
        resolve_calls(&[file(symbols, vec![raw(&caller.id, "Validate")])]),
        vec![]
    );
}

#[test]
fn five_or_fewer_repo_wide_candidates_give_edges_same_file_wins() {
    let mut symbols: Vec<Symbol> = (1..=3)
        .map(|i| method(&format!("f{i}.cs"), "V", "Validate"))
        .collect();
    let caller = method("caller.cs", "C", "Run");
    symbols.push(caller.clone());
    assert_eq!(
        resolve_calls(&[file(symbols.clone(), vec![raw(&caller.id, "Validate")])]).len(),
        3
    );

    let local = method("caller.cs", "C", "Validate");
    symbols.push(local.clone());
    let calls = resolve_calls(&[file(symbols, vec![raw(&caller.id, "Validate")])]);
    assert_eq!(calls, vec![edge(&caller.id, &local.id)]);
}

#[test]
fn ia_b_falls_back_to_class_a_b_by_naming_convention() {
    let save = method("svc.cs", "M02F00720Service", "Save");
    let caller = method("c.cs", "C", "Run");
    let calls = resolve_calls(&[file(
        vec![save.clone(), caller.clone()],
        vec![raw(&caller.id, "IM02F00720Service.Save")],
    )]);
    assert_eq!(calls, vec![edge(&caller.id, &save.id)]);
}

#[test]
fn no_self_edge_deduped_sorted_by_from_then_to() {
    let recursive = method("a.cs", "A", "Go");
    assert_eq!(
        resolve_calls(&[file(
            vec![recursive.clone()],
            vec![raw(&recursive.id, "Go")]
        )]),
        vec![]
    );

    let x = method("x.cs", "X", "Go");
    let y = method("y.cs", "Y", "Go");
    let z = method("z.cs", "Z", "Run");
    let calls = resolve_calls(&[file(
        vec![z.clone(), y.clone(), x.clone()],
        vec![raw(&z.id, "Go"), raw(&z.id, "Go")],
    )]);
    assert_eq!(calls, vec![edge(&z.id, &x.id), edge(&z.id, &y.id)]);
}
