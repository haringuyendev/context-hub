//! The prompt hook shows a feature the prompt names by a plain word (`sửa phần queries`): the hub decides the prompt
//! names it, and the hook keeps it as it keeps a code with digits.
mod common;

use common::{context_of, git, prompt, TestHub};
use serde_json::{json, Value};
use std::time::Duration;

fn gzip(bytes: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(bytes).unwrap();
    gz.finish().unwrap()
}

/// A hub with the repo `search-app` submitted: `src/queries` and `src/orders`, two files each that call each other.
fn hub_with_features() -> TestHub {
    let mut h = TestHub::new();
    let repo = h.tmp();
    for (dir, a, b) in [("queries", "search", "rank"), ("orders", "place", "price")] {
        std::fs::create_dir_all(repo.join(format!("src/{dir}"))).unwrap();
        std::fs::write(
            repo.join(format!("src/{dir}/{a}.ts")),
            format!("import {{ {b} }} from './{b}';\nexport function {a}(q: string) {{ return {b}(q); }}\n"),
        )
        .unwrap();
        std::fs::write(
            repo.join(format!("src/{dir}/{b}.ts")),
            format!("export function {b}(q: string) {{ return q.length; }}\n"),
        )
        .unwrap();
    }
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "t@example.com"]);
    git(&repo, &["config", "user.name", "T"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "feat: search"]);
    let index = ctxhub_index::build::build_index(&ctxhub_index::build::BuildOptions {
        repo: repo.clone(),
        full: true,
        graph_json: None,
    })
    .unwrap();
    assert!(
        index.features.iter().any(|f| f.code == "queries"),
        "{:?}",
        index.features
    );
    let mut index: Value = serde_json::to_value(index).unwrap();
    index["repo"] = json!("search-app");
    let res = ctxhub_index::http::post_form(
        &format!("{}/api/submit", h.url()),
        &[
            ("kind", "code-index"),
            ("project", "example"),
            ("summary", "Tóm tắt"),
        ],
        (
            "index",
            "index.json.gz",
            &gzip(index.to_string().as_bytes()),
        ),
        &h.token,
        Duration::from_secs(30),
    )
    .unwrap();
    assert_eq!(res.status, 200, "{:?}", res.body);
    h
}

#[test]
fn a_feature_named_by_a_plain_word_reaches_the_prompt_block() {
    let mut h = hub_with_features();
    let root = h.make_repo(Some(common::ORIGIN));
    let out = h
        .run_hook(&prompt(&root, "sửa phần queries cho nhanh hơn", "sess-a"))
        .stdout;
    let block = context_of(&out).unwrap_or_default();
    assert!(block.contains("[feature] queries"), "{block}");
}

#[test]
fn a_prompt_that_names_two_features_by_plain_words_gets_both() {
    let mut h = hub_with_features();
    let root = h.make_repo(Some(common::ORIGIN));
    let out = h
        .run_hook(&prompt(&root, "how do orders and queries relate", "sess-b"))
        .stdout;
    let block = context_of(&out).unwrap_or_default();
    assert!(
        block.contains("[feature] queries") && block.contains("[feature] orders"),
        "{block}"
    );
}
