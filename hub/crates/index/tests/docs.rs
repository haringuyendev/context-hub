//! Port of tests/engine-docs.test.ts
use ctxhub_core::format::{Loc, Symbol};
use ctxhub_index::csharp::parse_csharp;
use ctxhub_index::docs::{chunk_markdown, chunk_markdown_in, first_summary_comment};
use std::path::PathBuf;

fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/mini-his")
}

/// The feature code the hub knows for the fixture (a chunk names a feature through the hub's vocabulary).
fn known() -> Vec<(String, String)> {
    vec![("M02F00720".to_string(), "M02F00720".to_string())]
}

#[test]
fn chunk_markdown_without_a_vocabulary_tags_no_feature() {
    let file = "docs/specs/M02F00720-spec.md";
    assert!(chunk_markdown(file, &read(file))
        .iter()
        .all(|c| c.features.is_empty()));
}

fn read(rel: &str) -> String {
    let p = fixture().join(rel);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

const CONTROLLER: &str = "HIS.API/Controllers/M02/M02F00720Controller.cs";

fn words(n: usize, from: usize) -> String {
    (0..n)
        .map(|i| format!("w{}", from + i))
        .collect::<Vec<_>>()
        .join(" ")
}

fn class_at(line: u32) -> Vec<Symbol> {
    vec![Symbol {
        id: String::new(),
        kind: "class".into(),
        name: "A".into(),
        container: None,
        signature: String::new(),
        body: None,
        attributes: vec![],
        attr_args: None,
        feature: None,
        module: None,
        loc: Loc {
            file: "a.cs".into(),
            line,
            end_line: None,
        },
    }]
}

#[test]
fn chunk_markdown_on_the_spec_fixture_heading_chunks_features_1_based_loc() {
    let file = "docs/specs/M02F00720-spec.md";
    let chunks = chunk_markdown_in(file, &read(file), &known());
    assert!(chunks.len() >= 2);
    assert_eq!(
        chunks
            .iter()
            .map(|c| c.heading.as_str())
            .collect::<Vec<_>>(),
        vec!["Tổng quan", "Quy tắc nghiệp vụ"]
    );
    assert!(chunks[0].features.contains(&"M02F00720".to_string()));
    assert_eq!(
        chunks[0].loc,
        Loc {
            file: file.into(),
            line: 5,
            end_line: Some(5)
        }
    );
    assert_eq!(
        chunks[1].text,
        "Tần suất dùng thuốc (Frequency) là tuỳ chọn."
    );
    assert!(chunks[1].features.is_empty());
}

#[test]
fn text_before_any_heading_has_heading_empty_and_empty_body_chunks_are_dropped() {
    let chunks = chunk_markdown("a.md", "intro\n\n# Rỗng\n\n## B\nbody");
    let got: Vec<(&str, &str)> = chunks
        .iter()
        .map(|c| (c.heading.as_str(), c.text.as_str()))
        .collect();
    assert_eq!(got, vec![("", "intro"), ("B", "body")]);
}

#[test]
fn no_headings_2000_words_pieces_of_at_most_800_words_split_at_paragraphs() {
    let text = [words(700, 0), words(700, 700), words(600, 1400)].join("\n\n");
    let chunks = chunk_markdown("a.md", &text);
    assert!(chunks.len() >= 3);
    for c in &chunks {
        assert_eq!(c.heading, "");
        assert!(c.text.split_whitespace().count() <= 800);
    }
    assert_eq!(
        chunks[1].loc,
        Loc {
            file: "a.md".into(),
            line: 3,
            end_line: Some(3)
        }
    );
}

#[test]
fn a_single_2000_word_paragraph_is_split_at_the_800th_word() {
    let chunks = chunk_markdown("a.md", &words(2000, 0));
    assert_eq!(
        chunks
            .iter()
            .map(|c| c.text.split_whitespace().count())
            .collect::<Vec<_>>(),
        vec![800, 800, 400]
    );
    assert!(chunks[1].text.starts_with("w800 "));
}

#[test]
fn headings_inside_fenced_code_blocks_are_ignored() {
    let md = "# Real\n```sh\n# not a heading\n```\n~~~\n## nor this\n~~~\nM02F00720 tail";
    let chunks = chunk_markdown_in("a.md", md, &known());
    assert_eq!(chunks.len(), 1);
    assert_eq!(chunks[0].heading, "Real");
    assert!(chunks[0].text.contains("# not a heading"));
    assert_eq!(chunks[0].features, vec!["M02F00720"]);
    assert_eq!(
        chunks[0].loc,
        Loc {
            file: "a.md".into(),
            line: 2,
            end_line: Some(8)
        }
    );
}

#[test]
fn first_summary_comment_reads_the_summary_above_the_controller_class_skipping_attributes() {
    let source = read(CONTROLLER);
    let f = parse_csharp(CONTROLLER, &source);
    assert_eq!(
        first_summary_comment(&source, &f.symbols).as_deref(),
        Some("Chỉ định thuốc")
    );
}

#[test]
fn first_summary_comment_multi_line_tags_stripped_blank_line_ends_search_missing_is_none() {
    let multi = "/// <summary>\n/// Chỉ <c>định</c>\n///   thuốc\n/// </summary>\n[Route(\"x\")]\npublic class A {}";
    assert_eq!(
        first_summary_comment(multi, &class_at(6)).as_deref(),
        Some("Chỉ định thuốc")
    );
    assert_eq!(
        first_summary_comment(
            "/// <summary>X</summary>\n\npublic class A {}",
            &class_at(3)
        ),
        None
    );
    assert_eq!(
        first_summary_comment("public class A {}", &class_at(1)),
        None
    );
    assert_eq!(first_summary_comment("public class A {}", &[]), None);
}
