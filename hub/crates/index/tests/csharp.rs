//! Port of tests/engine-csharp.test.ts
use ctxhub_core::format::{Loc, Warning};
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

fn loc(file: &str, line: u32) -> Loc {
    Loc {
        file: file.to_string(),
        line,
        end_line: None,
    }
}

fn triples(f: &CsFile) -> Vec<(String, Option<String>, Option<String>)> {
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

fn t(
    callee: &str,
    receiver: Option<&str>,
    ty: Option<&str>,
) -> (String, Option<String>, Option<String>) {
    (
        callee.to_string(),
        receiver.map(String::from),
        ty.map(String::from),
    )
}

#[test]
fn controller_class_attributes_method_attributes_and_body_raw_calls() {
    let f = parse_csharp(CONTROLLER, &read(CONTROLLER));
    assert!(f.warning.is_none());

    let cls = f
        .symbols
        .iter()
        .find(|s| s.kind == "class" && s.name == "M02F00720Controller")
        .unwrap();
    assert_eq!(cls.id, format!("{CONTROLLER}#M02F00720Controller"));
    assert_eq!(cls.container, None);
    assert!(cls.attributes.contains(&"Route".to_string()));
    assert!(cls.attributes.contains(&"ApiController".to_string()));
    assert_eq!(
        cls.attr_args.as_ref().unwrap().get("Route").unwrap(),
        "api/[controller]"
    );
    assert_eq!(
        cls.loc,
        Loc {
            file: CONTROLLER.to_string(),
            line: 7,
            end_line: Some(31)
        }
    );

    let m = f
        .symbols
        .iter()
        .find(|s| s.kind == "method" && s.name == "CUPrescription")
        .unwrap();
    assert_eq!(
        m.id,
        format!("{CONTROLLER}#M02F00720Controller.CUPrescription")
    );
    assert_eq!(m.container.as_deref(), Some("M02F00720Controller"));
    assert!(m.attributes.contains(&"HttpPost".to_string()));
    assert_eq!(
        m.attr_args.as_ref().unwrap().get("HttpPost").unwrap(),
        "CUPrescription"
    );
    assert!(m.body.as_ref().unwrap().contains("_mediator.Send"));
    assert_eq!(
        m.signature,
        "public async Task<IActionResult> CUPrescription([FromBody] PrescriptionRequest request)"
    );
    assert_eq!(m.loc.line, 18);

    let ctor = f.symbols.iter().find(|s| s.kind == "ctor").unwrap();
    assert_eq!(
        ctor.id,
        format!("{CONTROLLER}#M02F00720Controller.M02F00720Controller")
    );
    assert!(ctor.body.as_ref().unwrap().contains("_mediator = mediator"));
    assert_eq!(cls.body, None);

    let has = |callee: &str| {
        f.raw_calls
            .iter()
            .any(|c| c.from == m.id && c.callee == callee && c.loc == loc(CONTROLLER, 21))
    };
    assert!(has("M02F00720Commands.CUPrescription"));
    assert!(has("Send"));
}

#[test]
fn nested_types_use_the_dotted_chain_of_enclosing_types_as_container() {
    let f = parse_csharp(COMMANDS, &read(COMMANDS));
    let rec = f
        .symbols
        .iter()
        .find(|s| s.name == "CUPrescription")
        .unwrap();
    assert_eq!(rec.kind, "class");
    assert_eq!(rec.container.as_deref(), Some("M02F00720Commands"));
    assert_eq!(
        rec.id,
        format!("{COMMANDS}#M02F00720Commands.CUPrescription")
    );

    let handle = f
        .symbols
        .iter()
        .find(|s| {
            s.name == "Handle"
                && s.container
                    .as_deref()
                    .is_some_and(|c| c.ends_with("CUPrescriptionHandler"))
        })
        .unwrap();
    assert_eq!(
        handle.container.as_deref(),
        Some("M02F00720Commands.CUPrescriptionHandler")
    );
    assert_eq!(
        handle.id,
        format!("{COMMANDS}#M02F00720Commands.CUPrescriptionHandler.Handle")
    );
    assert!(f
        .raw_calls
        .iter()
        .any(|c| c.from == handle.id && c.callee == "Save" && c.loc == loc(COMMANDS, 22)));
}

#[test]
fn interface_is_emitted_with_kind_interface() {
    let file = "HIS.Server/Service/M02/M02F00720Service.cs";
    let f = parse_csharp(file, &read(file));
    assert_eq!(
        f.symbols
            .iter()
            .find(|s| s.name == "IM02F00720Service")
            .unwrap()
            .kind,
        "interface"
    );
    let containers: Vec<_> = f
        .symbols
        .iter()
        .filter(|s| s.name == "Save")
        .map(|s| s.container.clone().unwrap())
        .collect();
    assert_eq!(containers, ["IM02F00720Service", "M02F00720Service"]);
}

#[test]
fn entity_properties_are_emitted_with_kind_property() {
    let file = "HIS.Core/EntityFramework/Entity/M02/M02_Prescription.cs";
    let f = parse_csharp(file, &read(file));
    let prop = f
        .symbols
        .iter()
        .find(|s| s.kind == "property" && s.name == "Frequency")
        .unwrap();
    assert_eq!(prop.container.as_deref(), Some("M02_Prescription"));
    assert_eq!(prop.id, format!("{file}#M02_Prescription.Frequency"));
    assert_eq!(prop.signature, "public string? Frequency { get; set; }");
    assert_eq!(prop.body, None);
    assert!(prop.attributes.is_empty());
    assert_eq!(
        prop.loc,
        Loc {
            file: file.to_string(),
            line: 8,
            end_line: Some(8)
        }
    );
    let names: Vec<_> = f
        .symbols
        .iter()
        .filter(|s| s.kind == "property")
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(
        names,
        ["PrescriptionID", "PatientID", "CreatedAt", "Frequency"]
    );
}

#[test]
fn property_signatures_drop_accessor_bodies_initializers_and_expression_bodies() {
    let src = "class P\n{\n    public string Full { get { return a + b; } private set { a = value; } }\n    public List<X> Xs { get; set; } = new List<X>();\n    public int Count => Xs.Count;\n}";
    let f = parse_csharp("P.cs", src);
    let sig = |name: &str| {
        f.symbols
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.signature.clone())
    };
    assert_eq!(
        sig("Full").as_deref(),
        Some("public string Full { get; private set; }")
    );
    assert_eq!(
        sig("Xs").as_deref(),
        Some("public List<X> Xs { get; set; }")
    );
    assert_eq!(sig("Count").as_deref(), Some("public int Count { get; }"));
}

#[test]
fn broken_source_yields_parse_error_and_no_symbols() {
    let r = parse_csharp("Broken.cs", "class {");
    assert!(r.symbols.is_empty());
    assert_eq!(
        r.warning,
        Some(Warning {
            file: "Broken.cs".into(),
            reason: "parse_error".into()
        })
    );
}

#[test]
fn source_over_512kb_yields_too_large() {
    let r = parse_csharp("Big.cs", &format!("//{}", "x".repeat(512 * 1024)));
    assert!(r.symbols.is_empty());
    assert_eq!(
        r.warning,
        Some(Warning {
            file: "Big.cs".into(),
            reason: "too_large".into()
        })
    );
}

#[test]
fn raw_calls_carry_the_receiver_and_its_type_from_fields_parameters_and_locals() {
    let c = parse_csharp(CONTROLLER, &read(CONTROLLER));
    let send = c
        .raw_calls
        .iter()
        .find(|c| c.callee == "Send" && c.loc.line == 21)
        .unwrap();
    assert_eq!(send.receiver.as_deref(), Some("_mediator"));
    assert_eq!(send.receiver_type.as_deref(), Some("IMediator"));
    let created = c
        .raw_calls
        .iter()
        .find(|c| c.callee == "M02F00720Commands.CUPrescription")
        .unwrap();
    assert_eq!(created.receiver, None);

    let cmd = parse_csharp(COMMANDS, &read(COMMANDS));
    let save: &RawCall = cmd.raw_calls.iter().find(|c| c.callee == "Save").unwrap();
    assert_eq!(save.receiver.as_deref(), Some("_service"));
    assert_eq!(save.receiver_type.as_deref(), Some("IM02F00720Service"));

    let src = [
        "class A {",
        "  void Run(Repo repo, List<Item> items) {",
        "    repo.Save();",
        "    var h = new Helper();",
        "    h.Go();",
        "    Store s = Make();",
        "    s.Put();",
        "    this.Local();",
        "    Util.Format();",
        "    items.Add(null);",
        "  }",
        "}",
    ]
    .join("\n");
    assert_eq!(
        triples(&parse_csharp("a.cs", &src)),
        vec![
            t("Save", Some("repo"), Some("Repo")),
            t("Helper", None, None),
            t("Go", Some("h"), Some("Helper")),
            t("Make", None, None),
            t("Put", Some("s"), Some("Store")),
            t("Local", Some("this"), None),
            t("Format", Some("Util"), None),
            t("Add", Some("items"), Some("List")),
        ]
    );
}

#[test]
fn a_null_conditional_call_keeps_its_callee_and_receiver() {
    let src = "class A { void R(Repo a) { a?.Foo(); a?.B.Go(); } }";
    assert_eq!(
        triples(&parse_csharp("a.cs", src)),
        vec![
            t("Foo", Some("a"), Some("Repo")),
            t("Go", Some("a.B"), None)
        ]
    );
}

#[test]
fn usings_and_namespace_are_collected() {
    let f = parse_csharp(CONTROLLER, &read(CONTROLLER));
    assert_eq!(f.usings, ["MediatR", "Microsoft.AspNetCore.Mvc"]);
    assert_eq!(f.namespace.as_deref(), Some("HIS.API.Controllers.M02"));
}
